//! Keep the computer awake while the primary GPU is away from Linux.
//!
//! The block is a systemd settings file in `/run`, not a running process. It
//! outlives a crash of DynamicGPU, and a restart clears it together with the
//! driver state it protects. logind reads it for every request, and so does the
//! program that finally puts the computer to sleep. The vendor modules know
//! nothing about it: `switching` sets it before the first change and removes it
//! only after the GPU's return has been verified.

use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use crate::discovery::SystemRoot;
use crate::hardware::{self, Inventory};
use crate::roles::{RoleStore, Roles};
use crate::shared::device::{DeviceGroup, Stop};
use crate::shared::record::{Position, State, StateStore};
use crate::shared::system::{Query, System};
use crate::status::{owner, Owner};
use crate::switching::verify::{verify, Expected};

const SYSTEMD: &str = "/run/systemd";
const DIR: &str = "/run/systemd/sleep.conf.d";
/// Settings are read in the order of their names, and the last one wins.
const NAME: &str = "zz-dynamicgpu.conf";
const TEXT: &str = "\
# Written by DynamicGPU: the primary GPU is away from Linux, or its return has
# not been verified. Sleeping now could crash the computer.
# See: dynamicgpu status. A restart also removes this file.
[Sleep]
AllowSuspend=no
AllowHibernation=no
AllowHybridSleep=no
AllowSuspendThenHibernate=no
";
/// logind's questions, one for each way to sleep.
const WAYS: [(&str, &str); 4] = [
    ("CanSuspend", "suspend"),
    ("CanHibernate", "hibernate"),
    ("CanHybridSleep", "hybrid sleep"),
    ("CanSuspendThenHibernate", "suspend, then hibernate"),
];
const SERVICES: [&str; 4] = [
    "systemd-suspend.service",
    "systemd-hibernate.service",
    "systemd-hybrid-sleep.service",
    "systemd-suspend-then-hibernate.service",
];

/// The block is in place and unchanged. [`hold`] also proves that it works.
pub fn is_blocked(root: &SystemRoot) -> bool {
    fs::read_to_string(root.path(&format!("{DIR}/{NAME}"))).is_ok_and(|t| t == TEXT)
}

/// Block sleep, and confirm it. Safe to repeat.
///
/// The order closes the race with a sleep request: one made before the file
/// existed shows up as a sleep in progress, and any later one is refused.
pub fn hold(system: &mut dyn System) -> Result<(), String> {
    write(system.root()).map_err(|e| format!("Sleep could not be blocked: {e}."))?;
    for (question, name) in WAYS {
        let answer = logind(system, "call", question)?;
        if !matches!(answer.as_str(), "s \"no\"" | "s \"na\"") {
            return Err(format!(
                "The computer could still sleep ({name}: {answer}). Another setting may override DynamicGPU's; see: systemd-analyze cat-config systemd/sleep.conf"
            ));
        }
    }
    not_falling_asleep(system)
}

/// Only a question, so a check can ask it too.
pub fn not_falling_asleep(system: &mut dyn System) -> Result<(), String> {
    let going = "The computer is going to sleep. Try again when it is awake.";
    match logind(system, "get-property", "PreparingForSleep")?.as_str() {
        "b false" => {}
        "b true" => return Err(going.into()),
        other => return Err(format!("logind gave an unexpected answer: {other}")),
    }
    // Somebody may have started the sleep service without asking logind.
    let args = [
        &["show", "--property=ActiveState", "--value"],
        &SERVICES[..],
    ]
    .concat();
    let answer = ask(system, Query::new("systemctl", &args))?;
    let states: Vec<&str> = answer.lines().filter(|l| !l.is_empty()).collect();
    if states.len() != SERVICES.len() {
        return Err("It is unknown whether the computer is going to sleep.".into());
    }
    match states.iter().all(|s| matches!(*s, "inactive" | "failed")) {
        true => Ok(()),
        false => Err(going.into()),
    }
}

/// Remove the block. Call only after the GPU's return to Linux was verified.
pub(crate) fn release(root: &SystemRoot) -> std::io::Result<()> {
    match fs::remove_file(root.path(&format!("{DIR}/{NAME}"))) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

fn write(root: &SystemRoot) -> std::io::Result<()> {
    if is_blocked(root) {
        return Ok(());
    }
    if !root.path(SYSTEMD).is_dir() {
        return Err(std::io::Error::other("this system does not use systemd"));
    }
    let dir = root.path(DIR);
    if !dir.is_dir() {
        fs::create_dir(&dir)?;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755))?;
    }
    // Complete before it gets the name that systemd reads.
    let temporary = dir.join("dynamicgpu.new");
    let mut file = File::create(&temporary)?;
    file.write_all(TEXT.as_bytes())?;
    file.set_permissions(fs::Permissions::from_mode(0o644))?;
    fs::rename(&temporary, dir.join(NAME))
}

fn logind(system: &mut dyn System, verb: &str, what: &str) -> Result<String, String> {
    let name = "org.freedesktop.login1";
    let args = [
        verb,
        name,
        "/org/freedesktop/login1",
        "org.freedesktop.login1.Manager",
        what,
    ];
    Ok(ask(system, Query::new("busctl", &args))?.trim().into())
}

fn ask(system: &mut dyn System, query: Query) -> Result<String, String> {
    let unknown = "It is unknown whether the computer can be kept awake:";
    match system.run(&query) {
        Ok(reply) if reply.ok => Ok(reply.stdout),
        Ok(reply) => Err(format!("{unknown} {}", reply.stderr.trim())),
        Err(why) => Err(format!("{unknown} {} {why}", query.program)),
    }
}

// ---------------------------------------------------------------- by hand

/// Put a missing block back, or add one after the older scripts moved the GPU.
pub fn block(system: &mut dyn System, state_dir: &Path) -> Result<(), String> {
    let (_lock, record, inventory) = look(system.root(), state_dir)?;
    let roles = RoleStore::new(state_dir)
        .load()
        .map_err(|e| e.to_string())?;
    let roles = roles.ok_or("The GPU roles have not been confirmed.")?;
    let home = owner(roles.resolve(&inventory)?.primary) == Owner::Linux;
    if home && record.is_none_or(|r| r.position == Position::Host) {
        return Err("The primary GPU is with Linux, so sleep does not need to be blocked.".into());
    }
    hold(system)
}

/// Remove a block that was left behind, but only if the GPU is verifiably home.
pub fn allow(root: &SystemRoot, state_dir: &Path) -> Result<(), String> {
    let (_lock, record, inventory) = look(root, state_dir)?;
    let devices = match record {
        Some(r) if r.position == Position::Vm => {
            return Err("The GPU is on the VM side. Return it first: sudo dynamicgpu switch-to-host".into())
        }
        Some(r) if r.position != Position::Host => {
            return Err("The last switch did not finish, so sleeping is not safe. Restart the computer; that also allows sleep again.".into())
        }
        other => other.map(|r| r.devices),
    };
    let roles = RoleStore::new(state_dir)
        .load()
        .map_err(|e| e.to_string())?;
    let roles = roles.ok_or("The GPU roles have not been confirmed.")?;
    let Roles { host, primary } = roles.resolve(&inventory)?;
    if owner(primary) != Owner::Linux {
        return Err("The primary GPU is not with Linux.".into());
    }
    let devices = match devices {
        Some(devices) => devices,
        None => DeviceGroup::approve(root, primary).map_err(|stop| match stop {
            Stop::Refused(why) | Stop::Failed(why) | Stop::Hung(why) => why,
        })?,
    };
    let host = (host.address(), host.pci.driver.as_deref());
    let wrong = verify(root, &devices, host, Expected::Host);
    if !wrong.is_empty() {
        return Err(format!(
            "The GPU's return could not be verified: {}",
            wrong.join(" ")
        ));
    }
    release(root).map_err(|e| format!("The block could not be removed: {e}."))
}

/// With the lock held, no switch can start in between.
fn look(root: &SystemRoot, state_dir: &Path) -> Result<(File, Option<State>, Inventory), String> {
    let store = StateStore::new(state_dir);
    let lock = store.lock().map_err(|e| e.to_string())?;
    let record = store.load(root).map_err(|e| e.to_string())?;
    let inventory = hardware::discover(root).map_err(|e| e.to_string())?;
    Ok((lock, record, inventory))
}
