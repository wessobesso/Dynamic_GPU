//! Confirming the GPU roles: the one place that saves them.
//!
//! `dynamicgpu roles confirm` and the first screen of the menu both come here.
//! Nothing in this module touches a device: it reads the hardware and writes
//! only `roles.json`, and only after the user typed "yes".

use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

use crate::discovery::SystemRoot;
use crate::hardware::{self, Gpu, GpuKind, Inventory};
use crate::requirements::Next;
use crate::roles::{self, RoleStore, Roles, SavedRoles, Suggestion};
use crate::shared::record::{Position, StateStore};

/// Roles change only while the GPU is with Linux: the way back needs the
/// roles it left with.
pub fn may_change(root: &SystemRoot, state_dir: &Path) -> Result<(), String> {
    let store = StateStore::new(state_dir);
    if store.busy() {
        return Err("A switch is running right now.".into());
    }
    gpu_is_home(root, &store)
}

fn gpu_is_home(root: &SystemRoot, store: &StateStore) -> Result<(), String> {
    let state = store.load(root).map_err(|e| e.to_string())?;
    match state.map(|s| s.position) {
        None | Some(Position::Host) => Ok(()),
        Some(Position::Vm) => Err("The GPU is on the VM side. Return it to Linux first.".into()),
        Some(_) => Err("The last switch did not finish. See: dynamicgpu status".into()),
    }
}

/// Save roles the user has confirmed. A switch may have started while the
/// question waited for its answer, so this checks again under the lock.
pub fn save(root: &SystemRoot, state_dir: &Path, roles: Roles<'_>) -> Result<PathBuf, String> {
    let store = StateStore::new(state_dir);
    let _lock = store.lock().map_err(|e| {
        format!("the roles could not be changed; the default location needs root: {e}")
    })?;
    gpu_is_home(root, &store)?;
    let saved = SavedRoles::confirmed(roles, crate::timestamp());
    let roles_store = RoleStore::new(state_dir);
    roles_store.save(&saved).map_err(|e| {
        format!("the roles could not be saved; the default location needs root: {e}")
    })?;
    Ok(roles_store.path().to_path_buf())
}

/// Delete the saved roles, under the same lock and check as `save`. False if
/// there were none.
pub fn forget(root: &SystemRoot, state_dir: &Path) -> Result<bool, String> {
    let store = StateStore::new(state_dir);
    let _lock = store.lock().map_err(|e| {
        format!("the roles could not be changed; the default location needs root: {e}")
    })?;
    gpu_is_home(root, &store)?;
    RoleStore::new(state_dir)
        .forget()
        .map_err(|e| e.to_string())
}

pub fn write_roles(out: &mut dyn Write, roles: Roles<'_>) -> io::Result<()> {
    writeln!(
        out,
        "  Host GPU:     {} at {} (keeps the Linux desktop)",
        roles.host.name(),
        roles.host.address()
    )?;
    writeln!(
        out,
        "  Primary GPU:  {} at {} (moves to the VM)",
        roles.primary.name(),
        roles.primary.address()
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Confirmation {
    Saved(PathBuf),
    /// Anything but "yes", or no answer at all.
    Declined,
    /// "yes", but saving was refused or failed. Nothing was saved.
    Failed(String),
}

/// Ask for "yes", and save the roles only then. The caller shows them first.
pub fn confirm(
    root: &SystemRoot,
    state_dir: &Path,
    roles: Roles<'_>,
    input: &mut dyn BufRead,
    out: &mut dyn Write,
) -> io::Result<Confirmation> {
    write!(out, "\nIs this correct? Type \"yes\" to save: ")?;
    out.flush()?;
    if line(input)?.as_deref() != Some("yes") {
        writeln!(out, "\nNothing was saved.")?;
        return Ok(Confirmation::Declined);
    }
    Ok(match save(root, state_dir, roles) {
        Ok(path) => {
            writeln!(out, "Saved to {}.", path.display())?;
            Confirmation::Saved(path)
        }
        Err(why) => Confirmation::Failed(why),
    })
}

/// One line, trimmed. `None` at the end of the input.
fn line(input: &mut dyn BufRead) -> io::Result<Option<String>> {
    let mut line = String::new();
    match input.read_line(&mut line)? {
        0 => Ok(None),
        _ => Ok(Some(line.trim().to_string())),
    }
}

/// The screen shown before the menu while the roles are not confirmed.
///
/// It suggests roles, explains them and saves them only after "yes". It never
/// switches, unbinds or resets a GPU.
pub struct FirstLaunch<'a> {
    pub root: &'a SystemRoot,
    pub state_dir: &'a Path,
    /// Why the roles cannot be saved from here, if they cannot (no root).
    pub cannot_save: Option<String>,
    /// Starts DynamicGPU again with root: "sudo ./dynamicgpu".
    pub restart: &'a str,
    /// Chooses the roles by hand:
    /// "sudo dynamicgpu roles confirm --host <address> --primary <address>".
    pub choose_by_hand: &'a str,
    pub input: &'a mut dyn BufRead,
    pub out: &'a mut dyn Write,
}

const HEADER: &str = "DynamicGPU - Initial Setup: GPU roles\n";
const UNCHANGED: &str = "Nothing was changed.";

impl FirstLaunch<'_> {
    pub fn run(&mut self) -> io::Result<Next> {
        let inventory = match hardware::discover(self.root) {
            Ok(inventory) => inventory,
            Err(e) => {
                writeln!(self.out, "{HEADER}")?;
                writeln!(self.out, "The GPUs could not be read: {e}\n{UNCHANGED}")?;
                return Ok(Next::Exit);
            }
        };
        let why = match RoleStore::new(self.state_dir).load() {
            Ok(Some(saved)) => match saved.resolve(&inventory) {
                Ok(_) => return Ok(Next::OpenMenu),
                Err(reason) => reason,
            },
            Ok(None) => "The GPU roles have not been confirmed yet.".into(),
            Err(e) => format!("The saved GPU roles cannot be read ({e})."),
        };

        writeln!(self.out, "{HEADER}")?;
        writeln!(self.out, "{why}")?;
        writeln!(
            self.out,
            "DynamicGPU needs to know which GPU stays with Linux and which one moves to\n\
             the virtual machine. It suggests roles, but saves nothing until you agree.\n"
        )?;
        writeln!(self.out, "Detected GPUs:")?;
        for (n, gpu) in inventory.gpus.iter().enumerate() {
            writeln!(self.out, "  {}. {} at {}", n + 1, gpu.name(), gpu.address())?;
            writeln!(self.out, "     {}", details(gpu))?;
        }
        if inventory.gpus.is_empty() {
            writeln!(self.out, "  none")?;
        }
        writeln!(self.out)?;

        let roles = match roles::suggest(&inventory) {
            Suggestion::Unsupported { reason } => {
                writeln!(
                    self.out,
                    "{reason}\n\nDynamicGPU works only on computers with exactly two GPUs: one that stays\n\
                     with Linux, and a discrete one that moves to the VM. {UNCHANGED}"
                )?;
                return Ok(Next::Exit);
            }
            Suggestion::Ambiguous { reason } => {
                writeln!(
                    self.out,
                    "{reason}\nDynamicGPU will not guess which GPU moves."
                )?;
                match self.pick(&inventory)? {
                    Some(roles) => roles,
                    None => return self.declined(),
                }
            }
            Suggestion::Suggested { roles, reason } => {
                writeln!(self.out, "Suggested, because {reason}:")?;
                roles
            }
        };
        write_roles(self.out, roles)?;
        writeln!(
            self.out,
            "\nThe host GPU stays with Linux and keeps your desktop and screens at all times.\n\
             The primary GPU moves to the VM only when you choose to switch. While the VM\n\
             has it, Linux cannot use it.\n\n\
             Confirming only saves this choice. No GPU is switched, unbound or reset now."
        )?;

        if let Err(why) = may_change(self.root, self.state_dir) {
            writeln!(
                self.out,
                "\nThe roles cannot be confirmed now: {why}\n{UNCHANGED}"
            )?;
            return Ok(Next::Exit);
        }
        if let Some(why) = &self.cannot_save {
            writeln!(
                self.out,
                "\nSaving the roles needs root: {why}\n{UNCHANGED} Start DynamicGPU again with root, \
                 and it will ask again:\n  {}",
                self.restart
            )?;
            return Ok(Next::Exit);
        }
        match confirm(self.root, self.state_dir, roles, self.input, self.out)? {
            Confirmation::Saved(_) => {
                writeln!(self.out, "The roles are confirmed. Opening the menu.\n")?;
                Ok(Next::OpenMenu)
            }
            Confirmation::Declined => self.declined(),
            Confirmation::Failed(why) => {
                writeln!(self.out, "The roles were not saved: {why}\n{UNCHANGED}")?;
                Ok(Next::Exit)
            }
        }
    }

    /// Both GPUs are possible, so the user says which one moves.
    fn pick<'i>(&mut self, inventory: &'i Inventory) -> io::Result<Option<Roles<'i>>> {
        let [a, b] = inventory.gpus.as_slice() else {
            return Ok(None);
        };
        loop {
            write!(
                self.out,
                "\nWhich GPU should move to the VM? Type 1 or 2, or press Enter to exit: "
            )?;
            self.out.flush()?;
            let (primary, host) = match line(self.input)?.as_deref() {
                Some("1") => (a, b),
                Some("2") => (b, a),
                None | Some("") => {
                    writeln!(self.out)?;
                    return Ok(None);
                }
                Some(_) => {
                    writeln!(self.out, "Please type 1 or 2.")?;
                    continue;
                }
            };
            match roles::choose(inventory, host.address(), primary.address()) {
                Ok(roles) => {
                    writeln!(self.out, "\nYou chose:")?;
                    return Ok(Some(roles));
                }
                Err(e) => writeln!(self.out, "{e}")?,
            }
        }
    }

    fn declined(&mut self) -> io::Result<Next> {
        writeln!(
            self.out,
            "{UNCHANGED}\n\n\
             DynamicGPU cannot move a GPU until you confirm which GPU stays with Linux and\n\
             which one moves to the VM. Start DynamicGPU again when you are ready, and it\n\
             will ask again.\n\
             If the suggested roles are wrong, choose them yourself instead:\n  {}",
            self.choose_by_hand
        )?;
        Ok(Next::Exit)
    }
}

fn details(gpu: &Gpu) -> String {
    let kind = match gpu.kind {
        GpuKind::Integrated => "integrated",
        GpuKind::Discrete => "discrete",
        GpuKind::Unknown => "integrated or discrete: unclear",
    };
    let driver = gpu.pci.driver.as_deref().unwrap_or("no driver");
    let screens: Vec<&str> = (gpu.display.active().iter())
        .map(|c| c.name.as_str())
        .collect();
    let screens = match screens.as_slice() {
        [] => "no screen in use".to_string(),
        names => format!("drives {}", names.join(", ")),
    };
    format!("{kind}, driver {driver}, {screens}")
}
