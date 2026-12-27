//! Run one switch from start to finish.
//!
//! This file decides whether a switch may start, keeps the record, and judges
//! the result. Each vendor module owns its own sequence.

mod amd;
pub mod automation;
mod intel;
mod nvidia;
pub mod verify;

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::discovery::SystemRoot;
use crate::error::Error;
use crate::hardware::{self, Vendor};
use crate::host::{amd::AMD, intel::INTEL, nvidia::NVIDIA, plasma::PlasmaHost, HostGpu};
use crate::offload::apps;
use crate::platform;
use crate::roles::{RoleStore, Roles};
use crate::selection::{select, Part, Registry, Selection, Status};
use crate::shared::checks::{
    expect_unused, load_vfio, no_started_programs, no_vm_running, LogMark,
};
use crate::shared::device::{DeviceGroup, Step, Stop};
use crate::shared::record::{boot_id, Position, Run, StateStore};
use crate::shared::release::{self, Reservations};
use crate::shared::system::System;
use crate::sleep;

use verify::{verify, Expected};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    ToVm,
    ToHost,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Every check passed. Returned only by a check-only request.
    Ready,
    Completed,
    /// The GPU was not changed.
    Refused,
    /// The switch failed and the GPU is back on Linux, verified.
    RolledBack,
    NeedsAttention,
    RebootRequired,
}

/// Why a switch did not end as requested, for programs that call DynamicGPU.
///
/// The reasons stay the explanation for people; this only sorts them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Cause {
    /// Another DynamicGPU command holds the lock.
    Busy,
    /// The GPU roles are not confirmed, or no longer match the hardware.
    RolesUnconfirmed,
    /// The caller authorized another GPU than the confirmed primary GPU.
    AuthorizationMismatch,
    /// The hardware is not supported, not ready, or never tested and no trial was agreed to.
    NotAllowed,
    /// No implementation exists.
    NotAvailable,
    /// The GPU is already where it was asked to go, or was never moved.
    WrongPosition,
    /// An earlier switch was interrupted or did not finish cleanly.
    Unfinished,
    /// A check before the first change failed.
    Preflight,
    /// DynamicGPU could not read or save what it needs.
    System,
    /// The switch failed after it had started.
    SwitchFailed,
    /// A driver is stuck. Only a restart helps.
    DriverStuck,
}

/// A check of the result by a fresh look at the hardware.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Verification {
    pub passed: bool,
    /// Every difference found. Empty if it passed.
    pub problems: Vec<String>,
}

/// What happened along the way, beyond the outcome.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Trace {
    /// The last check before the first change passed, and the record says so.
    pub started: bool,
    /// The authorized GPU was compared with the confirmed primary GPU, and matched.
    pub authorized: bool,
    /// The check of the requested result.
    pub verification: Option<Verification>,
    /// A rollback was attempted. `None` inside means it stopped before its check.
    pub rollback: Option<Option<Verification>>,
    /// The hardware status that decided whether a switch may start.
    pub selection: Option<Status>,
    pub log_file: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct Report {
    pub outcome: Outcome,
    pub reasons: Vec<String>,
    pub log: Vec<String>,
    /// Set for every outcome except `Ready` and `Completed`.
    pub cause: Option<Cause>,
    pub trace: Trace,
}

impl Report {
    /// Refused before DynamicGPU looked at anything.
    pub fn refused(cause: Cause, reason: impl Into<String>) -> Self {
        Self {
            outcome: Outcome::Refused,
            reasons: vec![reason.into()],
            log: Vec::new(),
            cause: Some(cause),
            trace: Trace::default(),
        }
    }
}

pub struct Request<'a> {
    pub direction: Direction,
    pub registry: &'a Registry,
    pub state_dir: &'a Path,
    /// The user explicitly agreed to try code that has never moved a real GPU.
    pub trial: bool,
    /// Run every check, then stop. Changes nothing.
    pub check_only: bool,
    pub echo: bool,
    /// The address of the primary GPU that a calling program authorized. Checked
    /// under the lock, so the roles cannot change in between. `None` for people,
    /// who see the roles before they type "yes".
    pub authorized_gpu: Option<&'a str>,
}

/// Perform, or only check, a switch.
pub fn switch(system: &mut dyn System, request: &Request<'_>) -> Report {
    let mut trace = Trace::default();
    switch_traced(system, request, &mut trace)
}

/// Like [`switch`], with the trace kept outside, so that it survives a panic.
pub(crate) fn switch_traced(
    system: &mut dyn System,
    request: &Request<'_>,
    trace: &mut Trace,
) -> Report {
    let mut log = Vec::new();
    let (outcome, reasons, cause) = match attempt(system, request, &mut log, trace) {
        Ok((outcome, reasons, cause)) => (outcome, reasons, cause),
        Err((cause, why)) => (Outcome::Refused, vec![why], Some(cause)),
    };
    let cause = match outcome {
        Outcome::Ready | Outcome::Completed => None,
        Outcome::RolledBack | Outcome::NeedsAttention => Some(Cause::SwitchFailed),
        Outcome::RebootRequired => Some(Cause::DriverStuck),
        Outcome::Refused => cause.or(Some(Cause::Preflight)),
    };
    Report {
        outcome,
        reasons,
        log,
        cause,
        trace: trace.clone(),
    }
}

/// The outcome, its reasons, and for a refusal the cause.
type Ending = (Outcome, Vec<String>, Option<Cause>);
type Refusal = (Cause, String);

fn because(cause: Cause) -> impl FnOnce(String) -> Refusal {
    move |why| (cause, why)
}

fn attempt(
    system: &mut dyn System,
    request: &Request<'_>,
    lines: &mut Vec<String>,
    trace: &mut Trace,
) -> Result<Ending, Refusal> {
    let root = system.root().clone();
    let store = StateStore::new(request.state_dir);
    let _lock = match request.check_only {
        true => None,
        false => Some(store.lock().map_err(|e| match e {
            Error::Message(why) => (Cause::Busy, why),
            other => (Cause::System, other.to_string()),
        })?),
    };

    if request.check_only && store.busy() {
        return Err((Cause::Busy, "A switch is running right now.".into()));
    }

    let inventory = hardware::discover(&root).map_err(|e| (Cause::System, e.to_string()))?;
    let saved = RoleStore::new(request.state_dir)
        .load()
        .map_err(|e| {
            (
                Cause::RolesUnconfirmed,
                format!("The saved GPU roles cannot be used: {e}"),
            )
        })?
        .ok_or((
            Cause::RolesUnconfirmed,
            "The GPU roles have not been confirmed.".to_string(),
        ))?;
    let roles = saved
        .resolve(&inventory)
        .map_err(because(Cause::RolesUnconfirmed))?;
    if let Some(gpu) = request.authorized_gpu {
        if gpu != roles.primary.address() {
            return Err((
                Cause::AuthorizationMismatch,
                format!(
                    "The authorization is for {gpu}, but the confirmed primary GPU is {}.",
                    roles.primary.address()
                ),
            ));
        }
        trace.authorized = true;
    }
    let boot =
        boot_id(&root).ok_or((Cause::System, "This boot cannot be identified.".to_string()))?;
    let record = store
        .load(&root)
        .map_err(|e| (Cause::System, e.to_string()))?;

    // What the last switch stopped, this one has to start again.
    let paused = match (request.direction, &record) {
        (Direction::ToHost, Some(r)) => r.paused.clone(),
        _ => Vec::new(),
    };
    let devices = match (request.direction, record) {
        (Direction::ToVm, record) => {
            match record.map(|r| r.position) {
                None | Some(Position::Host) => {}
                Some(Position::Vm) => {
                    return Err((
                        Cause::WrongPosition,
                        "The GPU is already with the VM side.".into(),
                    ))
                }
                Some(other) => return Err((Cause::Unfinished, unfinished(other))),
            }
            let selection = select(&inventory, Some(&saved), request.registry);
            trace.selection = Some(selection.status);
            match request.check_only {
                false => {
                    may_start(&selection, request.trial).map_err(because(Cause::NotAllowed))?
                }
                // Hardware that is ruled out must not look ready.
                true if selection.status == Status::Unsupported => {
                    return Err((Cause::NotAllowed, selection.reasons.join(" ")))
                }
                true if selection.status != Status::Verified => {
                    lines.push("Apart from the checks below:".into());
                    lines.extend(selection.reasons.iter().map(|r| format!("  {r}")));
                }
                true => {}
            }
            let devices = DeviceGroup::approve(&root, roles.primary)
                .map_err(|stop| (Cause::Preflight, explain(stop)))?;
            // A real switch holds the lock here, so `dynamicgpu run` cannot
            // start another program until it is over.
            no_started_programs(&root, &devices)
                .map_err(|stop| (Cause::Preflight, explain(stop)))?;
            devices
        }
        (Direction::ToHost, Some(record)) => {
            match record.position {
                Position::Vm => {}
                Position::Host => {
                    return Err((Cause::WrongPosition, "The GPU is already on Linux.".into()))
                }
                other => return Err((Cause::Unfinished, unfinished(other))),
            }
            if record.devices.gpu.address() != roles.primary.address() {
                return Err((
                    Cause::RolesUnconfirmed,
                    "The GPU that was moved is not the confirmed primary GPU.".into(),
                ));
            }
            // Version changes must not strand the GPU, so only the code has to exist.
            if !request.check_only {
                let s = select(&inventory, Some(&saved), request.registry);
                trace.selection = Some(s.status);
                if let Some(m) = s.matches.iter().find(|m| !m.available) {
                    return Err((
                        Cause::NotAvailable,
                        format!("The {:?} implementation is not available.", m.part),
                    ));
                }
            }
            record.devices
        }
        (Direction::ToHost, None) => {
            return Err((
                Cause::WrongPosition,
                "DynamicGPU has not moved this GPU since the last start.".into(),
            ))
        }
    };

    // Each part is chosen by its own vendor. A vendor without code is refused.
    let preflight = |stop| (Cause::Preflight, explain(stop));
    match inventory.cpu.vendor {
        Vendor::Intel => platform::intel::check(&root, &inventory).map_err(preflight)?,
        Vendor::Amd => platform::amd::check(&root, &inventory).map_err(preflight)?,
        other => return Err((Cause::NotAvailable, missing(Part::Platform, other))),
    }
    let maker = match roles.host.vendor {
        Vendor::Intel => &INTEL,
        Vendor::Amd => &AMD,
        Vendor::Nvidia => &NVIDIA,
        other => return Err((Cause::NotAvailable, missing(Part::Host, other))),
    };
    let mut host = PlasmaHost::new(maker, roles, &devices).map_err(preflight)?;
    let sequence = match roles.primary.vendor {
        Vendor::Nvidia => Sequence::Nvidia,
        Vendor::Amd => Sequence::Amd,
        Vendor::Intel => Sequence::Intel,
        other => return Err((Cause::NotAvailable, missing(Part::Switching, other))),
    };

    let file = match request.check_only {
        true => None,
        false => {
            let (path, file) = store
                .open_log()
                .map_err(|e| (Cause::System, e.to_string()))?;
            lines.push(format!("Log: {}", path.display()));
            trace.log_file = Some(path);
            Some(file)
        }
    };
    let mut run = Run::new(system, &store, boot, devices.clone(), file, request.echo);
    *run.paused() = paused;
    let mut job = Job {
        run: &mut run,
        root: &root,
        devices: &devices,
        roles,
        host: &mut host,
        sequence,
        trace,
    };
    let ending = match (request.direction, request.check_only) {
        (Direction::ToVm, true) => job.only_check(Direction::ToVm),
        (Direction::ToHost, true) => job.only_check(Direction::ToHost),
        (Direction::ToVm, false) => {
            let held = apps::hold_back(&root);
            let ending = job.hand_over();
            // Otherwise the GPU has left, or its state is not certain.
            if matches!(ending.0, Outcome::Refused | Outcome::RolledBack) {
                programs_again(job.run, &root, held);
            }
            ending
        }
        (Direction::ToHost, false) => job.take_back(),
    };
    run.log(format!("Result: {:?}", ending.0));
    for reason in &ending.1 {
        run.log(format!("  {reason}"));
    }
    lines.extend(run.into_lines());
    Ok(ending)
}

/// The vendor module that owns the steps. Nothing is shared between them here.
#[derive(Clone, Copy)]
enum Sequence {
    Nvidia,
    Amd,
    Intel,
}

impl Sequence {
    fn vendor(self) -> Vendor {
        match self {
            Self::Nvidia => Vendor::Nvidia,
            Self::Amd => Vendor::Amd,
            Self::Intel => Vendor::Intel,
        }
    }

    fn check_to_vm(self, run: &mut Run<'_>, d: &DeviceGroup, host: &mut dyn HostGpu) -> Step {
        match self {
            Self::Nvidia => nvidia::check_to_vm(run, d, host),
            Self::Amd => amd::check_to_vm(run, d, host),
            Self::Intel => intel::check_to_vm(run, d, host),
        }
    }

    fn to_vm(
        self,
        run: &mut Run<'_>,
        d: &DeviceGroup,
        host: &mut dyn HostGpu,
        mark: &LogMark,
    ) -> Step {
        match self {
            Self::Nvidia => nvidia::to_vm(run, d, host, mark),
            Self::Amd => amd::to_vm(run, d, host, mark),
            Self::Intel => intel::to_vm(run, d, host, mark),
        }
    }

    fn check_to_host(
        self,
        run: &mut Run<'_>,
        d: &DeviceGroup,
        host: &mut dyn HostGpu,
    ) -> Step<LogMark> {
        match self {
            Self::Nvidia => nvidia::check_to_host(run, d, host),
            Self::Amd => amd::check_to_host(run, d, host),
            Self::Intel => intel::check_to_host(run, d, host),
        }
    }

    fn to_host(
        self,
        run: &mut Run<'_>,
        d: &DeviceGroup,
        host: &mut dyn HostGpu,
        mark: &LogMark,
    ) -> Step {
        match self {
            Self::Nvidia => nvidia::to_host(run, d, host, mark),
            Self::Amd => amd::to_host(run, d, host, mark),
            Self::Intel => intel::to_host(run, d, host, mark),
        }
    }

    fn recover(
        self,
        run: &mut Run<'_>,
        d: &DeviceGroup,
        host: &mut dyn HostGpu,
        mark: &LogMark,
    ) -> Step {
        match self {
            Self::Nvidia => nvidia::recover(run, d, host, mark),
            Self::Amd => amd::recover(run, d, host, mark),
            Self::Intel => intel::recover(run, d, host, mark),
        }
    }
}

struct Job<'a, 'r> {
    run: &'a mut Run<'r>,
    root: &'a SystemRoot,
    devices: &'a DeviceGroup,
    roles: Roles<'a>,
    host: &'a mut dyn HostGpu,
    sequence: Sequence,
    trace: &'a mut Trace,
}

/// What a fresh look at the hardware is for.
#[derive(Clone, Copy)]
enum Purpose {
    /// The requested result.
    Result,
    /// The way back after a failure.
    Rollback,
    /// Nothing was changed; only whether sleep may be allowed again.
    Untouched,
}

impl Job<'_, '_> {
    fn only_check(&mut self, direction: Direction) -> Ending {
        let result = match direction {
            Direction::ToVm => self.sequence.check_to_vm(self.run, self.devices, self.host),
            Direction::ToHost => self
                .sequence
                .check_to_host(self.run, self.devices, self.host)
                .map(|_| ()),
        };
        let result =
            result.and_then(|()| sleep::not_falling_asleep(self.run.system).map_err(Stop::Refused));
        match result {
            Ok(()) => (Outcome::Ready, Vec::new(), None),
            Err(stop) => (
                Outcome::Refused,
                vec![explain(stop)],
                Some(Cause::Preflight),
            ),
        }
    }

    fn hand_over(&mut self) -> Ending {
        let prepared = self
            .sequence
            .check_to_vm(self.run, self.devices, self.host)
            .and_then(|()| load_vfio(self.run, self.sequence.vendor()));
        let mark = match prepared {
            Ok(mark) => mark,
            Err(stop) => {
                return (
                    Outcome::Refused,
                    vec![explain(stop)],
                    Some(Cause::Preflight),
                )
            }
        };
        // Before the first change, and without the vendor module's help.
        if let Err(why) = sleep::hold(self.run.system) {
            return self.refuse_untouched(why, Cause::Preflight);
        }
        self.run
            .log("Sleep is blocked until the GPU is back on Linux.");
        // From here on the driver services and the sound server have let go, and
        // every way out has to undo that.
        let mut held = Reservations::default();
        let freed = self
            .host
            .user(self.run.system)
            .and_then(|user| release::let_go(self.run, self.devices, &user, &mut held));
        // On disk before the first change, so a crash is always noticed.
        let ready = match freed {
            Err(stop) => Err((explain(stop), Cause::Preflight)),
            Ok(()) => (self.run.milestone("ready to move"))
                .map_err(|e| (format!("Progress cannot be saved: {e}"), Cause::System)),
        };
        if let Err((why, cause)) = ready {
            release::end_reservations(self.run, held);
            let (outcome, mut reasons, cause) = self.refuse_untouched(why, cause);
            reasons.extend(release::start_services(self.run));
            return (outcome, reasons, cause);
        }
        self.trace.started = true;
        let ending = self.move_over(&mark);
        // The audio part is with VFIO now, or back where it was.
        release::end_reservations(self.run, held);
        ending
    }

    fn move_over(&mut self, mark: &LogMark) -> Ending {
        let moved = self
            .sequence
            .to_vm(self.run, self.devices, self.host, mark)
            .and_then(|()| self.confirm(Expected::Vm, Purpose::Result))
            // The GPU must never stay with the VM side unprotected.
            .and_then(|()| sleep::hold(self.run.system).map_err(Stop::Failed));
        let failure = match moved {
            Ok(()) => return self.end(Position::Vm, Outcome::Completed, Vec::new()),
            Err(Stop::Hung(why)) => return self.hung(vec![why]),
            Err(stop) => explain(stop),
        };

        self.run.log(format!("Failed: {failure}"));
        self.run.passed("rolling back");
        self.trace.rollback = Some(None);
        let recovered = self
            .sequence
            .recover(self.run, self.devices, self.host, mark)
            .and_then(|()| self.confirm(Expected::Host, Purpose::Rollback));
        match recovered {
            Ok(()) => self.end(Position::Host, Outcome::RolledBack, vec![failure]),
            Err(Stop::Hung(why)) => self.hung(vec![failure, why]),
            Err(stop) => {
                let reasons = vec![failure, format!("Rollback failed: {}", explain(stop))];
                self.end(Position::NeedsAttention, Outcome::NeedsAttention, reasons)
            }
        }
    }

    fn take_back(&mut self) -> Ending {
        // Normally still in place. This also notices if somebody removed it.
        if let Err(why) = sleep::hold(self.run.system) {
            return (Outcome::Refused, vec![why], Some(Cause::Preflight));
        }
        let mark = match self
            .sequence
            .check_to_host(self.run, self.devices, self.host)
            // Looking at the desktop takes seconds, and a VM may have started
            // meanwhile. Detaching a device that a VM holds never finishes.
            .and_then(|mark| {
                no_vm_running(self.run)?;
                expect_unused(self.root, self.devices)?;
                Ok(mark)
            }) {
            Ok(mark) => mark,
            Err(stop) => {
                return (
                    Outcome::Refused,
                    vec![explain(stop)],
                    Some(Cause::Preflight),
                )
            }
        };
        if let Err(e) = self.run.milestone("ready to return") {
            return (
                Outcome::Refused,
                vec![format!("Progress cannot be saved: {e}")],
                Some(Cause::System),
            );
        }
        self.trace.started = true;
        let moved = self
            .sequence
            .to_host(self.run, self.devices, self.host, &mark)
            .and_then(|()| self.confirm(Expected::Host, Purpose::Result));
        match moved {
            Ok(()) => self.end(Position::Host, Outcome::Completed, Vec::new()),
            Err(Stop::Hung(why)) => self.hung(vec![why]),
            // Going back to VFIO would not repair a GPU that Linux cannot start.
            Err(stop) => self.end(
                Position::NeedsAttention,
                Outcome::NeedsAttention,
                vec![explain(stop)],
            ),
        }
    }

    fn confirm(&mut self, expected: Expected, purpose: Purpose) -> Result<(), Stop> {
        let host = (
            self.roles.host.address(),
            self.roles.host.pci.driver.as_deref(),
        );
        let wrong = verify(self.root, self.devices, host, expected);
        let seen = Verification {
            passed: wrong.is_empty(),
            problems: wrong.clone(),
        };
        match purpose {
            Purpose::Result => self.trace.verification = Some(seen),
            Purpose::Rollback => self.trace.rollback = Some(Some(seen)),
            Purpose::Untouched => {}
        }
        if wrong.is_empty() {
            self.run
                .log("Result confirmed by a fresh look at the hardware.");
            return Ok(());
        }
        Err(Stop::Failed(wrong.join(" ")))
    }

    fn hung(&mut self, mut reasons: Vec<String>) -> Ending {
        reasons
            .push("Restart the computer. Do not retry, and do not stop the stuck process.".into());
        self.end(Position::RebootRequired, Outcome::RebootRequired, reasons)
    }

    /// `Position::Host` may only be passed after [`Job::confirm`] has agreed.
    fn end(&mut self, position: Position, outcome: Outcome, mut reasons: Vec<String>) -> Ending {
        match self.run.settle(position) {
            Err(e) => reasons.push(format!("The result could not be saved: {e}")),
            Ok(()) if position == Position::Host => {
                reasons.extend(self.allow_sleep());
                if !self.run.paused().is_empty() {
                    reasons.extend(release::start_services(self.run));
                    // Only forgets the services; the position is already saved.
                    if let Err(e) = self.run.settle(position) {
                        self.run
                            .log(format!("Warning: the record is outdated: {e}"));
                    }
                }
            }
            Ok(()) => {}
        }
        (outcome, reasons, None)
    }

    /// Nothing on the GPU was changed, but sleep may already be blocked.
    fn refuse_untouched(&mut self, why: String, cause: Cause) -> Ending {
        let mut reasons = vec![why];
        match self.confirm(Expected::Host, Purpose::Untouched) {
            Ok(()) => reasons.extend(self.allow_sleep()),
            Err(stop) => reasons.push(format!("Sleep stays blocked: {}", explain(stop))),
        }
        (Outcome::Refused, reasons, Some(cause))
    }

    /// Returns what went wrong, if anything.
    fn allow_sleep(&mut self) -> Option<String> {
        match sleep::release(self.root) {
            Ok(()) => {
                self.run.log("Sleep is allowed again.");
                None
            }
            Err(e) => Some(format!(
                "Sleep is still blocked: {e}. Run: sudo dynamicgpu sleep allow"
            )),
        }
    }
}

/// Only a convenience, so a failure is worth a line in the log and no more.
fn programs_again(run: &mut Run<'_>, root: &SystemRoot, held: std::io::Result<bool>) {
    let result = match held {
        Ok(true) => apps::resume(root),
        Ok(false) => Ok(()),
        Err(e) => Err(e),
    };
    if let Err(e) = result {
        run.log(format!(
            "Warning: the settings for programs could not be changed: {e}"
        ));
    }
}

fn may_start(selection: &Selection, trial: bool) -> Result<(), String> {
    match selection.status {
        _ if selection.permits(trial) => Ok(()),
        Status::Experimental => Err(format!(
            "{} To help testing it, at your own risk, add --trial.",
            selection.reasons.join(" ")
        )),
        _ => Err(selection.reasons.join(" ")),
    }
}

fn unfinished(position: Position) -> String {
    match position {
        Position::RebootRequired => "A GPU driver is stuck. Restart the computer.",
        Position::Moving => {
            "An earlier switch was interrupted. Check the log, then restart the computer."
        }
        _ => "An earlier switch did not finish cleanly. Check the log, then restart the computer.",
    }
    .into()
}

fn missing(part: Part, vendor: Vendor) -> String {
    format!("There is no {vendor} implementation for this part yet ({part:?}).")
}

fn explain(stop: Stop) -> String {
    match stop {
        Stop::Refused(why) | Stop::Failed(why) | Stop::Hung(why) => why,
    }
}
