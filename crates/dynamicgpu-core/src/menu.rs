//! A small numbered menu in the terminal.
//!
//! It only shows the state and calls `switching`, the same engine as
//! `switch-to-vm` and `switch-to-host`, with all of its checks. It never
//! changes a device itself.

use std::io::{self, BufRead, Write};
use std::path::Path;

use crate::discovery::SystemRoot;
use crate::hardware;
use crate::roles::{self, RoleStore, Suggestion};
use crate::selection::{select, Registry, Status as Support};
use crate::shared::record::Position;
use crate::status::{self, GpuStatus, Owner, Role, Status};
use crate::switching::{Direction, Outcome, Report, Request};

/// What the menu needs from the outside world.
pub trait Backend {
    fn root(&self) -> SystemRoot;
    /// Why devices cannot be changed here, if they cannot: the build, or no root.
    fn cannot_change(&self) -> Option<String>;
    /// Run, or only check, a switch.
    fn switch(&mut self, request: &Request<'_>) -> Report;
}

/// The primary GPU's real state, read from the drivers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GpuState {
    /// Bound to its own driver. Holds the vendor's name and the driver.
    Linux(&'static str, String),
    Vfio {
        in_use: bool,
    },
    Unbound,
    Inconsistent(String),
}

impl GpuState {
    pub fn describe(&self) -> String {
        match self {
            Self::Linux(vendor, driver) => format!("Bound to {vendor} driver ({driver})"),
            Self::Vfio { in_use: false } => "Bound to VFIO".into(),
            Self::Vfio { in_use: true } => "Bound to VFIO, in use by a VM".into(),
            Self::Unbound => "Unbound from all drivers".into(),
            Self::Inconsistent(why) => format!("Unknown or inconsistent: {why}"),
        }
    }

    fn owner(&self) -> &'static str {
        match self {
            Self::Linux(..) => "Linux",
            Self::Vfio { in_use: false } => "VFIO, ready for a VM",
            Self::Vfio { in_use: true } => "a VM, through VFIO",
            _ => "unclear: neither Linux nor VFIO",
        }
    }
}

/// Every function of the card counts, not only the GPU.
pub fn classify(gpu: &GpuStatus) -> GpuState {
    let drivers: Vec<Option<&str>> = gpu.drivers.iter().map(|d| d.2.as_deref()).collect();
    if drivers
        .iter()
        .all(|d| *d == Some(crate::shared::device::VFIO))
    {
        return GpuState::Vfio {
            in_use: gpu.owner == Owner::Vm,
        };
    }
    if drivers.iter().all(Option::is_none) {
        return GpuState::Unbound;
    }
    let missing: Vec<&str> = (gpu.drivers.iter())
        .filter(|d| d.2.is_none())
        .map(|d| d.0.as_str())
        .collect();
    match gpu.owner {
        Owner::Linux if missing.is_empty() => {
            let driver = drivers[0].unwrap_or_default();
            let vendor = match driver {
                "nvidia" => "NVIDIA",
                "amdgpu" => "AMD",
                _ => "Intel",
            };
            GpuState::Linux(vendor, driver.into())
        }
        Owner::Linux => GpuState::Inconsistent(format!("{} has no driver", missing.join(", "))),
        Owner::Mixed => GpuState::Inconsistent("split between VFIO and other drivers".into()),
        _ => match drivers[0] {
            Some(other) => {
                GpuState::Inconsistent(format!("on {other}, which DynamicGPU does not use"))
            }
            None => GpuState::Inconsistent("the GPU has no driver, but other functions do".into()),
        },
    }
}

const CHOICES: &str = "  1. Unbind GPU from current driver   (unavailable)
  2. Bind GPU to VFIO
  3. Unbind GPU from VFIO             (unavailable)
  4. Return GPU to host driver
  5. Refresh status
  6. Exit
";

pub struct Menu<'a> {
    pub backend: &'a mut dyn Backend,
    pub registry: &'a Registry,
    pub state_dir: &'a Path,
    pub input: &'a mut dyn BufRead,
    pub out: &'a mut dyn Write,
    /// Clear the terminal before each screen.
    pub clear: bool,
}

struct Snapshot {
    status: Result<Status, String>,
    /// The GPU that would move, as suggested, while the roles are not confirmed.
    suggested: Option<String>,
}

impl Snapshot {
    /// Only a confirmed primary GPU. Nothing is ever done to a suggested one.
    fn primary(&self) -> Option<&GpuStatus> {
        let status = self.status.as_ref().ok()?;
        status.gpus.iter().find(|g| g.role == Role::Primary)
    }

    fn shown(&self) -> Option<&GpuStatus> {
        let status = self.status.as_ref().ok()?;
        let suggested = |g: &&GpuStatus| Some(&g.address) == self.suggested.as_ref();
        self.primary()
            .or_else(|| status.gpus.iter().find(suggested))
    }

    fn state(&self) -> Option<GpuState> {
        self.primary().map(classify)
    }
}

impl Menu<'_> {
    pub fn run(&mut self) -> io::Result<()> {
        let mut notice = None;
        loop {
            let now = self.look();
            if self.clear {
                write!(self.out, "\x1b[2J\x1b[H")?;
            }
            self.show(&now)?;
            if let Some(text) = notice.take() {
                write!(self.out, "\n{text}\n")?;
            }
            write!(self.out, "\n{CHOICES}\nChoose 1-6: ")?;
            self.out.flush()?;
            let Some(line) = self.line()? else {
                return writeln!(self.out);
            };
            writeln!(self.out)?;
            match line.as_str() {
                "1" => self.unavailable("Use 2 to give the GPU to a VM.")?,
                "2" => self.switch(&now, Direction::ToVm)?,
                "3" => self.unavailable("Use 4 to return the GPU to Linux.")?,
                "4" => self.switch(&now, Direction::ToHost)?,
                "5" => continue,
                "6" => return Ok(()),
                _ => {
                    notice = Some("Please type a number from 1 to 6.");
                    continue;
                }
            }
            write!(self.out, "\nPress Enter to return to the menu.")?;
            self.out.flush()?;
            if self.line()?.is_none() {
                return writeln!(self.out);
            }
            writeln!(self.out)?;
        }
    }

    fn look(&mut self) -> Snapshot {
        let root = self.backend.root();
        let status = status::read(&root, self.state_dir).map_err(|e| e.to_string());
        let unconfirmed = status
            .as_ref()
            .is_ok_and(|s| s.gpus.iter().all(|g| g.role != Role::Primary));
        let suggested = match unconfirmed.then(|| hardware::discover(&root)) {
            Some(Ok(inventory)) => match roles::suggest(&inventory) {
                Suggestion::Suggested { roles, .. } => Some(roles.primary.address().to_string()),
                _ => None,
            },
            _ => None,
        };
        Snapshot { status, suggested }
    }

    fn show(&mut self, now: &Snapshot) -> io::Result<()> {
        writeln!(self.out, "DynamicGPU\n")?;
        let status = match &now.status {
            Ok(status) => status,
            Err(e) => return writeln!(self.out, "The GPUs could not be read: {e}"),
        };
        match now.shown() {
            Some(gpu) => {
                let state = classify(gpu);
                let confirmed = if now.primary().is_some() {
                    ""
                } else {
                    "  (suggested, not confirmed)"
                };
                let driver = |d: &Option<String>| d.clone().unwrap_or("none".into());
                writeln!(self.out, "GPU:          {}{confirmed}", gpu.name)?;
                writeln!(self.out, "PCI address:  {}", gpu.address)?;
                writeln!(self.out, "Driver:       {}", driver(&gpu.drivers[0].2))?;
                writeln!(self.out, "Owner:        {}", state.owner())?;
                writeln!(self.out, "State:        {}", state.describe())?;
                for (address, kind, d) in &gpu.drivers[1..] {
                    writeln!(self.out, "Also moves:   {kind} {address} ({})", driver(d))?;
                }
            }
            None => writeln!(self.out, "GPU:          not found or not confirmed")?,
        }
        let sleep = match (status.sleep.blocked, status.sleep.reason) {
            (true, Some(why)) => format!("blocked, because {why}"),
            (true, None) => "blocked, but no longer needed".into(),
            (false, Some(why)) => format!("NOT BLOCKED, although {why}"),
            (false, None) => "allowed".into(),
        };
        writeln!(self.out, "Sleep:        {sleep}")?;
        if status.switching_now {
            writeln!(self.out, "\nA switch is running right now.")?;
        }
        if status.problem || now.primary().is_none() {
            for line in &status.advice {
                writeln!(self.out, "Note: {line}")?;
            }
        }
        Ok(())
    }

    fn unavailable(&mut self, instead: &str) -> io::Result<()> {
        writeln!(
            self.out,
            "Unavailable: this would leave the GPU driverless. DynamicGPU never does\n\
             that on purpose; if anything goes wrong, it returns the GPU to a driver.\n\
             Nothing was changed. {instead}"
        )
    }

    fn switch(&mut self, now: &Snapshot, direction: Direction) -> io::Result<()> {
        if let Err(why) = conflict(now, direction) {
            return writeln!(self.out, "Not started: {why}\nNothing was changed.");
        }
        let gpu = now.primary().expect("checked by conflict()");
        let (goal, word) = match direction {
            Direction::ToVm => ("VFIO, for a VM", "yes"),
            Direction::ToHost => ("its Linux driver", "yes"),
        };
        writeln!(self.out, "Target: {} at {}", gpu.name, gpu.address)?;
        for (address, kind, _) in &gpu.drivers[1..] {
            writeln!(self.out, "        with {kind} {address}, which moves too")?;
        }
        writeln!(self.out, "Moves to: {goal}\n")?;
        if let Some(why) = self.backend.cannot_change() {
            return writeln!(self.out, "Not started: {why}\nNothing was changed.");
        }

        // Every check of the real switch, without changing anything.
        let report = self.call(direction, false, true);
        if report.outcome != Outcome::Ready {
            writeln!(self.out, "Not started. The GPU was not changed.")?;
            return self.reasons(&report);
        }
        let trial = direction == Direction::ToVm && self.needs_trial();
        let word = if trial {
            writeln!(
                self.out,
                "This hardware has not been verified with DynamicGPU yet."
            )?;
            "trial"
        } else {
            word
        };
        writeln!(self.out, "Every check passed. Save your work first.")?;
        write!(self.out, "Type \"{word}\" to continue: ")?;
        self.out.flush()?;
        if self.line()?.as_deref() != Some(word) {
            return writeln!(self.out, "Cancelled. Nothing was changed.");
        }

        writeln!(self.out, "Working. Do not turn off the computer.")?;
        let report = self.call(direction, trial, false);
        let headline = match report.outcome {
            Outcome::Completed => "Done.",
            Outcome::RolledBack => "The switch failed. The GPU was returned to Linux.",
            Outcome::NeedsAttention => "The switch failed and the GPU needs attention.",
            Outcome::RebootRequired => {
                "A driver is stuck. Save your work and restart the computer."
            }
            Outcome::Refused | Outcome::Ready => "Not started. The GPU was not changed.",
        };
        writeln!(self.out, "{headline}")?;
        self.reasons(&report)?;
        if let Some(log) = report.log.iter().find(|l| l.starts_with("Log: ")) {
            writeln!(self.out, "{log}")?;
        }
        self.confirm(direction)
    }

    /// Read the hardware again, without trusting the result of the switch.
    fn confirm(&mut self, direction: Direction) -> io::Result<()> {
        let after = self.look();
        let Some(state) = after.state() else {
            return writeln!(
                self.out,
                "Now: the GPU's state cannot be read. See: dynamicgpu status"
            );
        };
        writeln!(self.out, "Now: {}", state.describe())?;
        let reached = match direction {
            Direction::ToVm => matches!(state, GpuState::Vfio { .. }),
            Direction::ToHost => matches!(state, GpuState::Linux(..)),
        };
        if !reached {
            writeln!(self.out, "The GPU is not where it was asked to go.")?;
        }
        if matches!(state, GpuState::Unbound | GpuState::Inconsistent(_)) {
            writeln!(
                self.out,
                "Do not try again. Read the log, then restart the computer. See: dynamicgpu status"
            )?;
        }
        Ok(())
    }

    fn reasons(&mut self, report: &Report) -> io::Result<()> {
        for reason in &report.reasons {
            writeln!(self.out, "  {reason}")?;
        }
        Ok(())
    }

    fn call(&mut self, direction: Direction, trial: bool, check_only: bool) -> Report {
        let request = Request {
            direction,
            registry: self.registry,
            state_dir: self.state_dir,
            trial,
            check_only,
            echo: false,
            authorized_gpu: None,
        };
        self.backend.switch(&request)
    }

    /// The check passed, so only hardware that is allowed with care is left.
    fn needs_trial(&self) -> bool {
        let root = self.backend.root();
        let Ok(inventory) = hardware::discover(&root) else {
            return true;
        };
        let saved = RoleStore::new(self.state_dir).load().ok().flatten();
        let selection = select(&inventory, saved.as_ref(), self.registry);
        selection.status != Support::Verified
    }

    /// One line, trimmed. `None` at the end of the input.
    fn line(&mut self) -> io::Result<Option<String>> {
        let mut line = String::new();
        match self.input.read_line(&mut line)? {
            0 => Ok(None),
            _ => Ok(Some(line.trim().to_string())),
        }
    }
}

/// Requests that do not fit the GPU's real state are refused here, with a
/// plain reason. The engine checks all of this again.
fn conflict(now: &Snapshot, direction: Direction) -> Result<(), String> {
    let status = now
        .status
        .as_ref()
        .map_err(|e| format!("the GPUs could not be read: {e}"))?;
    let state = now.state().ok_or(
        "the primary GPU is not confirmed. Start DynamicGPU again to confirm the GPU roles.",
    )?;
    if status.switching_now {
        return Err("a switch is running right now.".into());
    }
    if let Some(Position::Moving | Position::NeedsAttention | Position::RebootRequired) =
        status.recorded
    {
        return Err("the last switch did not finish. DynamicGPU will not repair this by itself. Read the log, then restart the computer.".into());
    }
    match (direction, &state, status.recorded) {
        (_, GpuState::Unbound | GpuState::Inconsistent(_), _) => Err(format!(
            "the GPU is {}. DynamicGPU will not repair this by itself. Restart the computer.",
            state.describe().to_lowercase()
        )),
        (Direction::ToVm, GpuState::Linux(..), None | Some(Position::Host)) => Ok(()),
        (Direction::ToVm, GpuState::Vfio { .. }, _) => Err("the GPU is already on VFIO.".into()),
        (Direction::ToHost, GpuState::Linux(..), _) => Err("the GPU is already with Linux.".into()),
        (Direction::ToHost, GpuState::Vfio { in_use: true }, _) => {
            Err("a VM is using the GPU. Shut the VM down first.".into())
        }
        (Direction::ToHost, GpuState::Vfio { .. }, Some(Position::Vm)) => Ok(()),
        (Direction::ToHost, GpuState::Vfio { .. }, _) => Err(
            "DynamicGPU did not move this GPU, so it cannot return it safely. Restart the computer.".into(),
        ),
        _ => Err("DynamicGPU's record does not match the hardware. Restart the computer.".into()),
    }
}
