//! `setup`: check the system, and install or remove DynamicGPU's own files.

use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{bail, Context, Result};
use clap::Subcommand;
use dynamicgpu_core::assistant::{Assistant, Helper, Shown};
use dynamicgpu_core::discovery::SystemRoot;
use dynamicgpu_core::hardware::{Gpu, Inventory};
use dynamicgpu_core::readiness;
use dynamicgpu_core::roles::{self, RoleStore, Roles, Suggestion};
use dynamicgpu_core::selection::Registry;
use dynamicgpu_core::setup::{self, Account, Level};
use dynamicgpu_core::shared::record::{Position, StateStore};

use crate::hardware_cli::discover;
use crate::menu_cli::{is_root, restart_command};

#[derive(Subcommand, Debug)]
pub enum SetupCommand {
    /// Show what is ready and what is missing. Changes nothing
    Check,
    /// Print the files an installation would write. Changes nothing
    Show,
    /// Write those files after you type "yes"
    Install,
    /// Delete the files DynamicGPU installed
    Remove,
    /// Used by pacman: may the package be removed now? Changes nothing
    #[command(hide = true)]
    MayRemove,
}

pub fn cmd_setup(command: Option<SetupCommand>, state_dir: &Path) -> Result<()> {
    let root = SystemRoot::live();
    match command.unwrap_or(SetupCommand::Check) {
        SetupCommand::Remove => remove(&root, state_dir),
        SetupCommand::MayRemove => may_remove(&root, state_dir),
        SetupCommand::Check => check(&root, state_dir),
        SetupCommand::Show => {
            let inventory = discover()?;
            let saved = RoleStore::new(state_dir).load()?;
            let roles = (saved.as_ref())
                .and_then(|s| s.resolve(&inventory).ok())
                .or_else(|| suggested(&inventory))
                .context("the GPU roles are not decided; see: dynamicgpu roles")?;
            let account =
                account(&root).context("run this from the account that uses the desktop")?;
            let files = setup::plan(&root, roles, &account)?;
            if files.is_empty() {
                println!("Nothing would be written: the desktop is already set up another way.");
            }
            for f in files {
                println!("==> {}\n{}", f.path, f.text);
            }
            Ok(())
        }
        SetupCommand::Install => {
            let (stdin, stdout) = (std::io::stdin(), std::io::stdout());
            let done = Assistant {
                root: &root,
                state_dir,
                helper: &mut LiveHelper { state_dir },
                input: &mut stdin.lock(),
                out: &mut stdout.lock(),
            }
            .run()?;
            match done {
                true => Ok(()),
                false => bail!("The setup is not complete. See above."),
            }
        }
    }
}

fn check(root: &SystemRoot, state_dir: &Path) -> Result<()> {
    let account = account(root);
    let result = readiness::read(root, state_dir, &Registry::current(), account.as_ref())?;
    for item in &result.items {
        let mark = match item.level {
            Level::Ok => "ok     ",
            Level::Note => "note   ",
            Level::Problem => "PROBLEM",
        };
        println!("{mark}  {}", item.text);
    }
    println!("\n{}", result.verdict.describe());
    if !result.roles_confirmed {
        println!("The GPU roles are only suggested. Start DynamicGPU to confirm them: dynamicgpu");
    }
    if result.problems() == 0 {
        println!("Next, every check of a real switch: sudo dynamicgpu switch-to-vm --check");
    }
    println!("Nothing was changed.");
    Ok(())
}

/// The real computer, for the guided setup.
pub(crate) struct LiveHelper<'a> {
    pub state_dir: &'a Path,
}

impl Helper for LiveHelper<'_> {
    fn account(&self) -> Option<Account> {
        account(&SystemRoot::live())
    }

    fn cannot_write(&self) -> Option<String> {
        if self.state_dir != Path::new(roles::DEFAULT_STATE_DIR) {
            return Some("--state-dir can only be used to look.".into());
        }
        (!is_root()).then(|| {
            format!(
                "this needs root. Start it with: {}",
                restart_command(self.state_dir)
            )
        })
    }

    /// A "change" event only repeats what udev knows about the device; the
    /// desktop keeps running.
    fn name_host_gpu(&mut self, host: &Gpu) -> Result<(), String> {
        quietly("udevadm", &["control", "--reload"])?;
        let card = host.display.card.as_ref().map(|c| format!("/dev/dri/{c}"));
        let nodes: Vec<String> = card
            .into_iter()
            .chain(host.display.render_node.clone())
            .collect();
        let mut args = vec!["trigger", "--action=change", "--settle"];
        args.extend(nodes.iter().map(String::as_str));
        quietly("udevadm", &args)?;
        for name in [setup::HOST_CARD, "/dev/dri/host-render"] {
            if !Path::new(name).exists() {
                return Err(format!("{name} did not appear"));
            }
        }
        Ok(())
    }

    fn restart_service(&mut self, unit: &str) -> Result<(), String> {
        quietly("systemctl", &["restart", unit])
    }

    /// The desktop keeps running: systemd only reads its settings again.
    fn reach_programs(&mut self, account: &Account, primary: &Gpu) -> Result<(), String> {
        if let Some(node) = &primary.display.render_node {
            let args = ["trigger", "--action=change", "--settle", node];
            quietly("udevadm", &args)?;
        }
        let machine = format!("--machine={}@.host", account.name);
        quietly("systemctl", &["--user", &machine, "daemon-reload"])
    }
}

fn quietly(program: &str, args: &[&str]) -> Result<(), String> {
    let output = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("{program} could not start: {e}"))?;
    match output.status.success() {
        true => Ok(()),
        false => Err(format!(
            "{program} {} failed: {}",
            args[0],
            String::from_utf8_lossy(&output.stderr).trim()
        )),
    }
}

/// The last part of the first launch: offer the files that keep the desktop off
/// the primary GPU. Without them no switch can work. Never blocks the menu.
pub fn first_launch(state_dir: &Path) -> Result<Shown> {
    let root = SystemRoot::live();
    let (stdin, stdout) = (std::io::stdin(), std::io::stdout());
    let shown = Assistant {
        root: &root,
        state_dir,
        helper: &mut LiveHelper { state_dir },
        input: &mut stdin.lock(),
        out: &mut stdout.lock(),
    }
    .first_launch()?;
    Ok(shown)
}

/// Asked by pacman before it removes the package: without DynamicGPU, a GPU that
/// is with the VM side could only come back through a restart.
fn may_remove(root: &SystemRoot, state_dir: &Path) -> Result<()> {
    let store = StateStore::new(state_dir);
    let position = store.load(root).ok().flatten().map(|s| s.position);
    if store.busy() || position == Some(Position::Vm) {
        bail!("The GPU is not with Linux. Return it first (choice 4 in DynamicGPU), or restart the computer. Then remove the package.");
    }
    Ok(())
}

fn remove(root: &SystemRoot, state_dir: &Path) -> Result<()> {
    let store = StateStore::new(state_dir);
    if store.busy() {
        bail!("A switch is running right now.");
    }
    if !matches!(
        store.load(root)?.map(|s| s.position),
        None | Some(Position::Host)
    ) {
        bail!("Return the GPU to Linux first. See: dynamicgpu status");
    }
    let removed = setup::remove(root, state_dir)?;
    // So that systemd forgets the settings for programs now. Without a running
    // session there is nothing to forget.
    if let Some(account) = account(root) {
        let machine = format!("--machine={}@.host", account.name);
        let _ = quietly("systemctl", &["--user", &machine, "daemon-reload"]);
    }
    for path in &removed.files {
        println!("Deleted {path}");
    }
    for path in &removed.kept {
        println!("Kept {path}, because it was changed after installation. Delete it yourself if you no longer need it.");
    }
    println!("Restart the computer when it suits you: until then, the running desktop and libvirt\nstill use what they read earlier.");
    Ok(())
}

fn suggested(inventory: &Inventory) -> Option<Roles<'_>> {
    match roles::suggest(inventory) {
        Suggestion::Suggested { roles, .. } => Some(roles),
        _ => None,
    }
}

/// The person behind `sudo`, or the current user, or else whoever runs the
/// desktop: a root shell from `su` names nobody.
fn account(root: &SystemRoot) -> Option<Account> {
    let named = ["SUDO_USER", "USER"]
        .iter()
        .filter_map(|v| std::env::var(v).ok())
        .find(|name| !name.is_empty() && name != "root");
    match named {
        Some(name) => Account::find(root, &name).or_else(|| getent(&name)),
        None => getent(&Account::desktop_uid(root)?.to_string()),
    }
}

/// Also finds accounts that are not in /etc/passwd, such as systemd-homed's.
fn getent(who: &str) -> Option<Account> {
    let output = Command::new("getent").args(["passwd", who]).output().ok()?;
    Account::parse(String::from_utf8_lossy(&output.stdout).lines().next()?)
}
