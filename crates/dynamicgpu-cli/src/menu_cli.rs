//! `dynamicgpu menu`: the numbered menu that `./dynamicgpu` opens.

use std::io::{self, IsTerminal, Read, Write};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use anyhow::Result;
use dynamicgpu_core::discovery::SystemRoot;
use dynamicgpu_core::hardware;
use dynamicgpu_core::live::LiveSystem;
use dynamicgpu_core::menu::{Backend, Menu};
use dynamicgpu_core::requirements::{Failed, Installer, Next, Privilege, Setup};
use dynamicgpu_core::roles::DEFAULT_STATE_DIR;
use dynamicgpu_core::roles::{self, RoleStore, Suggestion};
use dynamicgpu_core::selection::Registry;
use dynamicgpu_core::switching::{switch, Report, Request};

struct Live<'a> {
    state_dir: &'a Path,
}

impl Backend for Live<'_> {
    fn root(&self) -> SystemRoot {
        SystemRoot::live()
    }

    fn cannot_change(&self) -> Option<String> {
        if !cfg!(feature = "physical-switching") {
            return Some(
                "this build cannot change devices: switching has only been tested in simulation."
                    .into(),
            );
        }
        // The lock lives there, so another location could allow two switches at once.
        if self.state_dir != Path::new(DEFAULT_STATE_DIR) {
            return Some("--state-dir can only be used to look.".into());
        }
        match is_root() {
            true => None,
            false => Some("changing a GPU needs root. Start it with: sudo ./dynamicgpu".into()),
        }
    }

    fn switch(&mut self, request: &Request<'_>) -> Report {
        if request.check_only {
            return switch(&mut LiveSystem::read_only(), request);
        }
        change(request)
    }
}

#[cfg(not(feature = "physical-switching"))]
fn change(request: &Request<'_>) -> Report {
    // cannot_change() stops the menu before this. Still, never change anything.
    switch(&mut LiveSystem::read_only(), request)
}

#[cfg(feature = "physical-switching")]
fn change(request: &Request<'_>) -> Report {
    use dynamicgpu_core::switching::Outcome;
    match crate::hardware_cli::StayAwake::start() {
        Ok(_awake) => switch(&mut LiveSystem::physical(), request),
        Err(e) => Report {
            outcome: Outcome::Refused,
            reasons: vec![e.to_string()],
            log: Vec::new(),
        },
    }
}

fn is_root() -> bool {
    std::fs::metadata("/proc/self").is_ok_and(|m| m.uid() == 0)
}

struct Pacman;

impl Installer for Pacman {
    fn privilege(&self) -> Privilege {
        match (is_root(), Path::new("/usr/bin/sudo").exists()) {
            (true, _) => Privilege::Root,
            (false, true) => Privilege::Sudo,
            (false, false) => Privilege::None,
        }
    }

    fn install(&mut self, packages: &[&str]) -> std::result::Result<(), Failed> {
        let mut command = match self.privilege() {
            Privilege::Root => std::process::Command::new("pacman"),
            _ => {
                let mut c = std::process::Command::new("sudo");
                c.arg("pacman");
                c
            }
        };
        // No --noconfirm: pacman shows the whole transaction and asks itself.
        command.args(["-S", "--needed"]).args(packages);
        let failed = |reason: String, errors: Vec<u8>| Failed {
            reason,
            errors: String::from_utf8_lossy(&errors).into_owned(),
        };
        let mut child = (command.stderr(std::process::Stdio::piped()).spawn())
            .map_err(|e| failed(format!("pacman could not start: {e}."), Vec::new()))?;
        // Pass pacman's errors on as they come, and keep them to find the cause.
        let mut errors = Vec::new();
        if let Some(mut pipe) = child.stderr.take() {
            let mut screen = io::stderr();
            let mut chunk = [0u8; 4096];
            while let Ok(n @ 1..) = pipe.read(&mut chunk) {
                let _ = screen.write_all(&chunk[..n]);
                errors.extend_from_slice(&chunk[..n]);
            }
        }
        match child.wait() {
            Ok(s) if s.success() => Ok(()),
            Ok(s) => Err(failed(format!("pacman ended with {s}."), errors)),
            Err(e) => Err(failed(format!("pacman did not finish: {e}."), errors)),
        }
    }
}

/// Look for missing requirements first, and help to install them.
fn setup(state_dir: &Path) -> Result<Next> {
    let root = SystemRoot::live();
    let inventory = hardware::discover(&root).ok();
    let saved = RoleStore::new(state_dir).load().ok().flatten();
    let primary = inventory.as_ref().and_then(|i| {
        let confirmed = saved.as_ref().and_then(|s| s.resolve(i).ok());
        match (confirmed, roles::suggest(i)) {
            (Some(r), _) | (None, Suggestion::Suggested { roles: r, .. }) => Some(r.primary.vendor),
            _ => None,
        }
    });
    let (stdin, stdout) = (io::stdin(), io::stdout());
    let next = Setup {
        root: &root,
        inventory: inventory.as_ref(),
        primary,
        installer: &mut Pacman,
        input: &mut stdin.lock(),
        out: &mut stdout.lock(),
    }
    .run()?;
    Ok(next)
}

pub fn cmd_menu(state_dir: &Path) -> Result<()> {
    if setup(state_dir)? == Next::Exit {
        return Ok(());
    }
    let registry = Registry::current();
    let (stdin, stdout) = (io::stdin(), io::stdout());
    let clear = stdout.is_terminal();
    let mut menu = Menu {
        backend: &mut Live { state_dir },
        registry: &registry,
        state_dir,
        input: &mut stdin.lock(),
        out: &mut stdout.lock(),
        clear,
    };
    menu.run()?;
    Ok(())
}
