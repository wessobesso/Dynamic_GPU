//! Run one switch from start to finish.
//!
//! This file decides whether a switch may start, keeps the record, and judges
//! the result. Each vendor module owns its own sequence.

mod amd;
mod intel;
mod nvidia;
pub mod verify;

use std::path::Path;

use crate::discovery::SystemRoot;
use crate::hardware::{self, Vendor};
use crate::host::{amd::AMD, intel::INTEL, nvidia::NVIDIA, plasma::PlasmaHost, HostGpu};
use crate::platform;
use crate::roles::{RoleStore, Roles};
use crate::selection::{select, Part, Registry, Selection, Status};
use crate::shared::checks::{expect_unused, load_vfio, no_vm_running, LogMark};
use crate::shared::device::{DeviceGroup, Step, Stop};
use crate::shared::record::{boot_id, Position, Run, StateStore};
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

#[derive(Debug, Clone)]
pub struct Report {
    pub outcome: Outcome,
    pub reasons: Vec<String>,
    pub log: Vec<String>,
}

pub struct Request<'a> {
    pub direction: Direction,
    pub registry: &'a Registry,
    pub state_dir: &'a Path,
    /// The user explicitly agreed to try hardware that has not been verified.
    pub trial: bool,
    /// Run every check, then stop. Changes nothing.
    pub check_only: bool,
    pub echo: bool,
}

/// Perform, or only check, a switch.
pub fn switch(system: &mut dyn System, request: &Request<'_>) -> Report {
    let mut log = Vec::new();
    let (outcome, reasons) = match attempt(system, request, &mut log) {
        Ok(result) => result,
        Err(why) => (Outcome::Refused, vec![why]),
    };
    Report {
        outcome,
        reasons,
        log,
    }
}

type Ending = (Outcome, Vec<String>);

fn attempt(
    system: &mut dyn System,
    request: &Request<'_>,
    lines: &mut Vec<String>,
) -> Result<Ending, String> {
    let root = system.root().clone();
    let store = StateStore::new(request.state_dir);
    let _lock = match request.check_only {
        true => None,
        false => Some(store.lock().map_err(|e| e.to_string())?),
    };

    if request.check_only && store.busy() {
        return Err("A switch is running right now.".into());
    }

    let inventory = hardware::discover(&root).map_err(|e| e.to_string())?;
    let saved = RoleStore::new(request.state_dir)
        .load()
        .map_err(|e| format!("The saved GPU roles cannot be used: {e}"))?
        .ok_or("The GPU roles have not been confirmed.")?;
    let roles = saved.resolve(&inventory)?;
    let boot = boot_id(&root).ok_or("This boot cannot be identified.")?;
    let record = store.load(&root).map_err(|e| e.to_string())?;

    let devices = match (request.direction, record) {
        (Direction::ToVm, record) => {
            match record.map(|r| r.position) {
                None | Some(Position::Host) => {}
                Some(Position::Vm) => return Err("The GPU is already with the VM side.".into()),
                Some(other) => return Err(unfinished(other)),
            }
            let selection = select(&inventory, Some(&saved), request.registry);
            match request.check_only {
                false => may_start(&selection, request.trial)?,
                // Hardware that is ruled out must not look ready.
                true if selection.status == Status::Unsupported => {
                    return Err(selection.reasons.join(" "))
                }
                true if !selection.switching_allowed() => {
                    lines.push("Apart from the checks below, switching is blocked because:".into());
                    lines.extend(selection.reasons.iter().map(|r| format!("  {r}")));
                }
                true => {}
            }
            DeviceGroup::approve(&root, roles.primary).map_err(explain)?
        }
        (Direction::ToHost, Some(record)) => {
            match record.position {
                Position::Vm => {}
                Position::Host => return Err("The GPU is already on Linux.".into()),
                other => return Err(unfinished(other)),
            }
            if record.devices.gpu.address() != roles.primary.address() {
                return Err("The GPU that was moved is not the confirmed primary GPU.".into());
            }
            // Version changes must not strand the GPU, so only the code has to exist.
            if !request.check_only {
                let s = select(&inventory, Some(&saved), request.registry);
                if let Some(m) = s.matches.iter().find(|m| !m.available) {
                    return Err(format!("The {:?} implementation is not available.", m.part));
                }
            }
            record.devices
        }
        (Direction::ToHost, None) => {
            return Err("DynamicGPU has not moved this GPU since the last start.".into())
        }
    };

    // Each part is chosen by its own vendor. A vendor without code is refused.
    match inventory.cpu.vendor {
        Vendor::Intel => platform::intel::check(&root, &inventory).map_err(explain)?,
        Vendor::Amd => platform::amd::check(&root, &inventory).map_err(explain)?,
        other => return Err(missing(Part::Platform, other)),
    }
    let maker = match roles.host.vendor {
        Vendor::Intel => &INTEL,
        Vendor::Amd => &AMD,
        Vendor::Nvidia => &NVIDIA,
        other => return Err(missing(Part::Host, other)),
    };
    let mut host = PlasmaHost::new(maker, roles, &devices).map_err(explain)?;
    let sequence = match roles.primary.vendor {
        Vendor::Nvidia => Sequence::Nvidia,
        Vendor::Amd => Sequence::Amd,
        Vendor::Intel => Sequence::Intel,
        other => return Err(missing(Part::Switching, other)),
    };

    let file = match request.check_only {
        true => None,
        false => {
            let (path, file) = store.open_log().map_err(|e| e.to_string())?;
            lines.push(format!("Log: {}", path.display()));
            Some(file)
        }
    };
    let mut run = Run::new(system, &store, boot, devices.clone(), file, request.echo);
    let mut job = Job {
        run: &mut run,
        root: &root,
        devices: &devices,
        roles,
        host: &mut host,
        sequence,
    };
    let ending = match (request.direction, request.check_only) {
        (Direction::ToVm, true) => job.only_check(Direction::ToVm),
        (Direction::ToHost, true) => job.only_check(Direction::ToHost),
        (Direction::ToVm, false) => job.hand_over(),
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
            Ok(()) => (Outcome::Ready, Vec::new()),
            Err(stop) => (Outcome::Refused, vec![explain(stop)]),
        }
    }

    fn hand_over(&mut self) -> Ending {
        let prepared = self
            .sequence
            .check_to_vm(self.run, self.devices, self.host)
            .and_then(|()| load_vfio(self.run, self.sequence.vendor()));
        let mark = match prepared {
            Ok(mark) => mark,
            Err(stop) => return (Outcome::Refused, vec![explain(stop)]),
        };
        // Before the first change, and without the vendor module's help.
        if let Err(why) = sleep::hold(self.run.system) {
            return self.refuse_untouched(why);
        }
        self.run
            .log("Sleep is blocked until the GPU is back on Linux.");
        // On disk before the first change, so a crash is always noticed.
        if let Err(e) = self.run.milestone("ready to move") {
            return self.refuse_untouched(format!("Progress cannot be saved: {e}"));
        }

        let moved = self
            .sequence
            .to_vm(self.run, self.devices, self.host, &mark)
            .and_then(|()| self.confirm(Expected::Vm))
            // The GPU must never stay with the VM side unprotected.
            .and_then(|()| sleep::hold(self.run.system).map_err(Stop::Failed));
        let failure = match moved {
            Ok(()) => return self.end(Position::Vm, Outcome::Completed, Vec::new()),
            Err(Stop::Hung(why)) => return self.hung(vec![why]),
            Err(stop) => explain(stop),
        };

        self.run.log(format!("Failed: {failure}"));
        self.run.passed("rolling back");
        let recovered = self
            .sequence
            .recover(self.run, self.devices, self.host, &mark)
            .and_then(|()| self.confirm(Expected::Host));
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
            return (Outcome::Refused, vec![why]);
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
            Err(stop) => return (Outcome::Refused, vec![explain(stop)]),
        };
        if let Err(e) = self.run.milestone("ready to return") {
            return (
                Outcome::Refused,
                vec![format!("Progress cannot be saved: {e}")],
            );
        }
        let moved = self
            .sequence
            .to_host(self.run, self.devices, self.host, &mark)
            .and_then(|()| self.confirm(Expected::Host));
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

    fn confirm(&mut self, expected: Expected) -> Result<(), Stop> {
        let host = (
            self.roles.host.address(),
            self.roles.host.pci.driver.as_deref(),
        );
        let wrong = verify(self.root, self.devices, host, expected);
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
            Ok(()) if position == Position::Host => reasons.extend(self.allow_sleep()),
            Ok(()) => {}
        }
        (outcome, reasons)
    }

    /// Nothing on the GPU was changed, but sleep may already be blocked.
    fn refuse_untouched(&mut self, why: String) -> Ending {
        let mut reasons = vec![why];
        match self.confirm(Expected::Host) {
            Ok(()) => reasons.extend(self.allow_sleep()),
            Err(stop) => reasons.push(format!("Sleep stays blocked: {}", explain(stop))),
        }
        (Outcome::Refused, reasons)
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

fn may_start(selection: &Selection, trial: bool) -> Result<(), String> {
    match selection.status {
        Status::Verified => Ok(()),
        // A supervised trial is also how changed software gets verified again.
        Status::Unverified | Status::RevalidationRequired if trial => Ok(()),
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
