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
use dynamicgpu_core::role_setup::FirstLaunch;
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
            false => Some(format!(
                "changing a GPU needs root. Start it with: {}",
                restart_command(self.state_dir)
            )),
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
    use dynamicgpu_core::switching::Cause;
    match crate::hardware_cli::StayAwake::start() {
        Ok(_awake) => switch(&mut LiveSystem::physical(), request),
        Err(e) => Report::refused(Cause::System, e.to_string()),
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

/// Without confirmed roles, suggest them and save them once the user agrees.
fn first_launch(state_dir: &Path) -> Result<Next> {
    let root = SystemRoot::live();
    let restart = restart_command(state_dir);
    let choose_by_hand = format!(
        "sudo {} roles confirm --host <address> --primary <address>{}",
        program_name(),
        state_dir_arg(state_dir)
    );
    let (stdin, stdout) = (io::stdin(), io::stdout());
    let next = FirstLaunch {
        root: &root,
        state_dir,
        cannot_save: cannot_save(state_dir),
        restart: &restart,
        choose_by_hand: &choose_by_hand,
        input: &mut stdin.lock(),
        out: &mut stdout.lock(),
    }
    .run()?;
    Ok(next)
}

/// Saving needs root in the default location; a folder of the user's own does not.
fn cannot_save(state_dir: &Path) -> Option<String> {
    if is_root() || writable(state_dir) {
        return None;
    }
    Some(format!("{} belongs to root.", state_dir.display()))
}

/// Whether the folder, or the nearest one above it that exists, takes a new file.
fn writable(dir: &Path) -> bool {
    let Some(existing) = dir.ancestors().find(|p| p.is_dir()) else {
        return false;
    };
    let probe = existing.join(format!(".dynamicgpu-probe-{}", std::process::id()));
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(_) => std::fs::remove_file(&probe).is_ok(),
        Err(_) => false,
    }
}

/// How the user started DynamicGPU, with root: the launcher in the project
/// folder sets DYNAMICGPU_LAUNCHER to the path it was started by.
fn restart_command(state_dir: &Path) -> String {
    let launcher = std::env::var("DYNAMICGPU_LAUNCHER").ok();
    restart(launcher.as_deref(), &program_name(), state_dir)
}

fn restart(launcher: Option<&str>, program: &str, state_dir: &Path) -> String {
    let start = match launcher {
        Some(launcher) if !launcher.is_empty() => launcher.to_string(),
        _ => format!("{program} menu"),
    };
    format!("sudo {start}{}", state_dir_arg(state_dir))
}

/// "dynamicgpu" for the installed package, else the full path of this program.
fn program_name() -> String {
    match std::env::current_exe() {
        Ok(path) if path != Path::new("/usr/bin/dynamicgpu") => path.display().to_string(),
        _ => "dynamicgpu".into(),
    }
}

fn state_dir_arg(state_dir: &Path) -> String {
    match state_dir == Path::new(DEFAULT_STATE_DIR) {
        true => String::new(),
        false => format!(" --state-dir {}", state_dir.display()),
    }
}

pub fn cmd_menu(state_dir: &Path) -> Result<()> {
    if setup(state_dir)? == Next::Exit {
        return Ok(());
    }
    if first_launch(state_dir)? == Next::Exit {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_restart_hint_matches_how_dynamicgpu_was_started() {
        let default = Path::new(DEFAULT_STATE_DIR);
        assert_eq!(
            restart(Some("./dynamicgpu"), "x", default),
            "sudo ./dynamicgpu"
        );
        assert_eq!(restart(None, "dynamicgpu", default), "sudo dynamicgpu menu");
        assert_eq!(
            restart(Some(""), "dynamicgpu", default),
            "sudo dynamicgpu menu"
        );
        assert_eq!(
            restart(Some("./dynamicgpu"), "x", Path::new("/tmp/s")),
            "sudo ./dynamicgpu --state-dir /tmp/s"
        );
    }

    #[test]
    fn saving_is_possible_only_where_files_can_be_written() {
        let dir = std::env::temp_dir().join(format!("dynamicgpu-writable-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // A folder that does not exist yet counts as its nearest parent.
        assert!(writable(&dir.join("not/yet")));
        assert!(!dir.exists(), "the check creates nothing");
        std::fs::create_dir(&dir).unwrap();
        assert!(writable(&dir));
        assert_eq!(
            std::fs::read_dir(&dir).unwrap().count(),
            0,
            "the probe is removed"
        );
        std::fs::remove_dir(&dir).unwrap();
        if !is_root() {
            assert!(!writable(Path::new("/proc/dynamicgpu")));
            assert!(cannot_save(Path::new(DEFAULT_STATE_DIR)).is_some_and(|w| w.contains("root")));
        }
    }
}
