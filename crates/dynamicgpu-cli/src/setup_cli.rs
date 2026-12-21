//! `setup`: check the system, and install or remove DynamicGPU's own files.

use std::io::{BufRead, Write};
use std::path::Path;

use anyhow::{bail, Context, Result};
use clap::Subcommand;
use dynamicgpu_core::discovery::SystemRoot;
use dynamicgpu_core::hardware::Inventory;
use dynamicgpu_core::roles::{self, RoleStore, Roles, Suggestion};
use dynamicgpu_core::setup::{self, Account, Level};
use dynamicgpu_core::shared::record::{Position, StateStore};

use crate::hardware_cli::discover;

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
}

pub fn cmd_setup(command: Option<SetupCommand>, state_dir: &Path) -> Result<()> {
    let root = SystemRoot::live();
    if let Some(SetupCommand::Remove) = command {
        return remove(&root, state_dir);
    }
    let inventory = discover()?;
    let saved = RoleStore::new(state_dir).load()?;
    let confirmed = saved.as_ref().and_then(|s| s.resolve(&inventory).ok());
    let account = account(&root);
    match command.unwrap_or(SetupCommand::Check) {
        SetupCommand::Remove => unreachable!("handled above"),
        SetupCommand::Check => {
            let roles = confirmed.or_else(|| suggested(&inventory));
            let items = setup::check(&root, &inventory, roles, account.as_ref(), state_dir);
            for item in &items {
                let mark = match item.level {
                    Level::Ok => "ok     ",
                    Level::Note => "note   ",
                    Level::Problem => "PROBLEM",
                };
                println!("{mark}  {}", item.text);
            }
            let problems = items.iter().filter(|i| i.level == Level::Problem).count();
            println!();
            if confirmed.is_none() {
                println!(
                    "The GPU roles are only suggested. Start DynamicGPU to confirm them: sudo ./dynamicgpu in the project folder, or sudo dynamicgpu menu"
                );
            }
            match problems {
                0 => println!(
                    "The configuration is ready. Next: sudo dynamicgpu switch-to-vm --check"
                ),
                n => println!("Problems to fix: {n}. Nothing was changed."),
            }
            Ok(())
        }
        SetupCommand::Show => {
            let roles = confirmed
                .or_else(|| suggested(&inventory))
                .context("the GPU roles are not decided; see: dynamicgpu roles")?;
            let account = account.context("run this from the account that uses the desktop")?;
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
            let roles =
                confirmed.context("confirm the GPU roles first: start sudo ./dynamicgpu in the project folder, or sudo dynamicgpu menu")?;
            let account =
                account.context("run this with sudo from the account that uses the desktop")?;
            println!("These files will be written for {}:", account.name);
            for f in setup::plan(&root, roles, &account)? {
                println!("  {}", f.path);
            }
            println!("To read them first: dynamicgpu setup show");
            print!("\nType \"yes\" to write them: ");
            std::io::stdout().flush()?;
            let mut answer = String::new();
            std::io::stdin().lock().read_line(&mut answer)?;
            if answer.trim() != "yes" {
                println!("Nothing was written.");
                return Ok(());
            }
            setup::install(&root, roles, &account, state_dir)?;
            println!("Done. Restart the computer, then run: dynamicgpu setup");
            Ok(())
        }
    }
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
    for path in &removed.files {
        println!("Deleted {path}");
    }
    for path in &removed.kept {
        println!("Kept {path}, because it was changed after installation. Delete it yourself if you no longer need it.");
    }
    println!("Restart the computer to finish.");
    Ok(())
}

fn suggested(inventory: &Inventory) -> Option<Roles<'_>> {
    match roles::suggest(inventory) {
        Suggestion::Suggested { roles, .. } => Some(roles),
        _ => None,
    }
}

/// The person behind `sudo`, or the current user.
fn account(root: &SystemRoot) -> Option<Account> {
    ["SUDO_USER", "USER"]
        .iter()
        .filter_map(|v| std::env::var(v).ok())
        .find(|name| !name.is_empty() && name != "root")
        .and_then(|name| Account::find(root, &name))
}
