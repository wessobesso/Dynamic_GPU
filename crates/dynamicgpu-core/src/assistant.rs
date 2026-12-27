//! Guided setup: write DynamicGPU's own files and make sure they take effect.
//!
//! The first launch, choice 3 of the menu and `setup install` all come here. Each
//! change is explained first and happens only after the user typed "yes".

use std::io::{self, BufRead, Write};
use std::path::Path;

use crate::discovery::SystemRoot;
use crate::hardware::{discover, Gpu};
use crate::offload::apps;
use crate::roles::RoleStore;
use crate::selection::Registry;
use crate::setup::{self, Account, Level, Pending, Renewal};

/// What the guided setup needs from the outside world. Tests pretend.
pub trait Helper {
    /// Whose desktop is being set up.
    fn account(&self) -> Option<Account>;
    /// Why system files cannot be written from here, if they cannot.
    fn cannot_write(&self) -> Option<String>;
    /// Apply the new udev rule to the host GPU, without a restart.
    fn name_host_gpu(&mut self, host: &Gpu) -> Result<(), String>;
    fn restart_service(&mut self, unit: &str) -> Result<(), String>;
    /// Make new settings for programs count from the next program on.
    fn reach_programs(&mut self, account: &Account, primary: &Gpu) -> Result<(), String>;
}

/// How the last part of the first launch ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shown {
    /// There was nothing to do, so nothing was said.
    Nothing,
    Something,
    /// Set up. Only this is left, so there is no point in opening the menu.
    OnlyNeeds(Renewal),
}

pub struct Assistant<'a, H: Helper + ?Sized> {
    pub root: &'a SystemRoot,
    pub state_dir: &'a Path,
    pub helper: &'a mut H,
    pub input: &'a mut dyn BufRead,
    pub out: &'a mut dyn Write,
}

impl<H: Helper + ?Sized> Assistant<'_, H> {
    /// The last part of the first launch. Says nothing if there is nothing to
    /// do or nothing it could do; the menu shows what is wrong.
    pub fn first_launch(&mut self) -> io::Result<Shown> {
        if self.helper.cannot_write().is_some() || !self.has_work() {
            return Ok(Shown::Nothing);
        }
        writeln!(self.out, "DynamicGPU - Initial Setup: system settings\n")?;
        Ok(match self.work()? {
            (_, Some(renewal)) => Shown::OnlyNeeds(renewal),
            _ => Shown::Something,
        })
    }

    fn has_work(&self) -> bool {
        let Some(account) = self.helper.account() else {
            return false;
        };
        let Ok(inventory) = discover(self.root) else {
            return false;
        };
        let saved = RoleStore::new(self.state_dir).load().ok().flatten();
        let Some(roles) = saved.as_ref().and_then(|s| s.resolve(&inventory).ok()) else {
            return false;
        };
        // The settings only serve switching, so they are not offered for a GPU
        // that DynamicGPU does not support yet. Choice 3 still writes them.
        if Registry::current().is_experimental(roles.primary.vendor) {
            return false;
        }
        let wanted = matches!(
            setup::pending(self.root, roles, &account, self.state_dir),
            Pending::Install(_) | Pending::Update(_)
        ) && !setup::lacks_only_programs(self.root, roles, &account, self.state_dir);
        wanted || setup::libvirt_unaware(self.root).is_some()
    }

    /// Whether everything DynamicGPU could do here is done.
    pub fn run(&mut self) -> io::Result<bool> {
        Ok(self.work()?.0)
    }

    /// Whether that is done, and what finishes it if nothing else is wrong.
    fn work(&mut self) -> io::Result<(bool, Option<Renewal>)> {
        let inventory = match discover(self.root) {
            Ok(inventory) => inventory,
            Err(e) => return self.stop(&format!("The GPUs could not be read: {e}")),
        };
        let saved = RoleStore::new(self.state_dir).load().ok().flatten();
        let Some(roles) = saved.as_ref().and_then(|s| s.resolve(&inventory).ok()) else {
            return self.stop("The GPU roles are not confirmed. Start sudo dynamicgpu again to confirm the GPU roles first.");
        };
        let Some(account) = self.helper.account() else {
            return self.stop("It is unclear whose desktop to set up. Start DynamicGPU with sudo from the account that uses the desktop.");
        };
        let mut done = true;
        match setup::pending(self.root, roles, &account, self.state_dir) {
            Pending::Cannot(why) => return self.stop(&why),
            Pending::Nothing => writeln!(self.out, "DynamicGPU's settings are in place.")?,
            work @ (Pending::Install(_) | Pending::Update(_)) => {
                let (files, update) = match work {
                    Pending::Update(files) => (files, true),
                    Pending::Install(files) => (files, false),
                    _ => unreachable!("matched above"),
                };
                match update {
                    true if setup::lacks_only_programs(
                        self.root,
                        roles,
                        &account,
                        self.state_dir,
                    ) =>
                    {
                        writeln!(
                            self.out,
                            "Switching is set up. DynamicGPU can also let the programs you open use the primary\nGPU while Linux has it. The desktop stays on the host GPU. Programs that use the GPU\nhave to be closed before a switch."
                        )?
                    }
                    true => writeln!(
                        self.out,
                        "DynamicGPU's settings are out of date or incomplete. It can replace its own files.\nFiles you have edited, and files from elsewhere, are never touched."
                    )?,
                    false => writeln!(
                        self.out,
                        "KDE opens every GPU it finds, so without these settings the primary GPU cannot\nleave Linux. DynamicGPU can add them now. No GPU is switched."
                    )?,
                }
                writeln!(self.out, "\nFor {}, it writes:", account.name)?;
                for f in &files {
                    writeln!(self.out, "  {}\n    {}", f.path, purpose(f))?;
                }
                writeln!(self.out, "To read them first: dynamicgpu setup show")?;
                if let Some(why) = self.helper.cannot_write() {
                    return self.stop(&why);
                }
                if !self.agrees("write them")? {
                    writeln!(
                        self.out,
                        "Nothing was written. Choice 3 in the menu offers this again."
                    )?;
                    return Ok((false, None));
                }
                if let Err(e) = setup::install(self.root, roles, &account, self.state_dir) {
                    return self.stop(&format!("{e}\nTo try again, choose 3 in the menu."));
                }
                writeln!(self.out, "Written.")?;
                if files.iter().any(|f| f.path.ends_with(".rules")) {
                    if let Err(why) = self.helper.name_host_gpu(roles.host) {
                        writeln!(
                            self.out,
                            "The new name of the host GPU could not be applied right away: {why}"
                        )?;
                    }
                }
                if files.iter().any(|f| f.path == apps::RULE_PATH) {
                    match self.helper.reach_programs(&account, roles.primary) {
                        Ok(()) => writeln!(self.out, "Programs you open from now on use the primary GPU while Linux has it. Programs\nthat are open already do not change.")?,
                        Err(why) => writeln!(self.out, "Programs use the primary GPU only after a restart: {why}")?,
                    }
                }
            }
        }
        if let Some(unit) = setup::libvirt_unaware(self.root) {
            done = self.wake_libvirt(unit)?;
        }

        // Written is not the same as working, so look at the computer again.
        let items = match discover(self.root) {
            Ok(now) => {
                let roles = saved.as_ref().and_then(|s| s.resolve(&now).ok());
                setup::check(self.root, &now, roles, Some(&account), self.state_dir)
            }
            Err(e) => return self.stop(&format!("The result could not be checked: {e}")),
        };
        let left: Vec<_> = (items.iter())
            .filter(|i| i.level == Level::Problem)
            .collect();
        let renewal = left.iter().filter_map(|i| i.renewal).max();
        let by_hand: Vec<_> = left.iter().filter(|i| i.renewal.is_none()).collect();
        if left.is_empty() {
            writeln!(
                self.out,
                "\nSetup is complete. Checked: nothing else needs setting up."
            )?;
        }
        if !by_hand.is_empty() {
            writeln!(self.out, "\nStill to do:")?;
            for item in &by_hand {
                writeln!(self.out, "  - {}", item.text)?;
            }
        }
        match renewal {
            Some(renewal) if by_hand.is_empty() => {
                writeln!(self.out, "\n{}", renewal.explain())?;
                Ok((done, done.then_some(renewal)))
            }
            Some(renewal) => {
                writeln!(self.out, "  - After that, {}.", renewal.action())?;
                Ok((done, None))
            }
            None => Ok((done, None)),
        }
    }

    /// libvirt reads the list of hooks only when it starts.
    fn wake_libvirt(&mut self, unit: &str) -> io::Result<bool> {
        writeln!(
            self.out,
            "\nlibvirt has been running since before DynamicGPU's check for VMs was added, so it\ndoes not use the check yet. It has to be restarted once ({unit})."
        )?;
        let by_hand = format!("sudo systemctl restart {unit}");
        if setup::vm_is_running(self.root) {
            writeln!(
                self.out,
                "A VM is running, so this is left to you. After shutting it down, run: {by_hand}"
            )?;
            return Ok(false);
        }
        if let Some(why) = self.helper.cannot_write() {
            writeln!(self.out, "{why} Or run: {by_hand}")?;
            return Ok(false);
        }
        if !self.agrees("restart libvirt")? {
            writeln!(self.out, "libvirt was not restarted. Later, run: {by_hand}")?;
            return Ok(false);
        }
        if let Err(why) = self.helper.restart_service(unit) {
            writeln!(self.out, "libvirt did not restart: {why}")?;
            return Ok(false);
        }
        writeln!(self.out, "libvirt was restarted.")?;
        Ok(true)
    }

    fn stop(&mut self, why: &str) -> io::Result<(bool, Option<Renewal>)> {
        writeln!(self.out, "Not set up: {why}")?;
        Ok((false, None))
    }

    fn agrees(&mut self, to: &str) -> io::Result<bool> {
        write!(self.out, "\nType \"yes\" to {to}: ")?;
        self.out.flush()?;
        let mut answer = String::new();
        self.input.read_line(&mut answer)?;
        if !answer.ends_with('\n') {
            writeln!(self.out)?;
        }
        Ok(answer.trim() == "yes")
    }
}

fn purpose(f: &setup::OwnFile) -> &'static str {
    if f.path.ends_with(apps::UNIT_NAME) {
        return "lets programs use the primary GPU while Linux has it";
    }
    if f.path == apps::RULE_PATH {
        return "tells programs when the primary GPU leaves and returns";
    }
    if f.path.ends_with(".env") {
        return "graphics settings for programs";
    }
    match (f.owner.is_some(), f.program) {
        (true, _) => "starts the desktop on the host GPU only",
        (_, true) => "makes libvirt refuse a VM whose GPU has not been moved",
        _ => "gives the host GPU a fixed name",
    }
}
