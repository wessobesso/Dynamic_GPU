//! Ask everything that can give the GPU up politely to do so, before the first
//! change, and undo that afterwards.
//!
//! Two kinds of process keep an idle GPU open for good reasons. Services of its
//! driver, such as `nvidia-powerd`, are stopped and started again later.
//! WirePlumber keeps the control device of the GPU's audio open; it gives a card
//! up when another program reserves it through the desktop's
//! `org.freedesktop.ReserveDevice1` interface, and takes it back afterwards.
//! Neither touches the GPU's drivers. Everything else is never asked: its user
//! has to close it.

use std::time::Duration;

use super::checks::{expect_unused, find_gpu};
use super::device::{file, refuse, DeviceGroup, Step};
use super::record::Run;
use super::system::{Query, User};
use crate::discovery::{sysfs, SystemRoot};
use crate::hardware::Holder;

const LOOK_EVERY: Duration = Duration::from_millis(250);
const LOOKS: u32 = 20;
/// Longer than a switch needs the audio card, and an end to the reservation if
/// DynamicGPU dies.
const RESERVE_SECONDS: &str = "60";
/// WirePlumber reserves cards at -20, and other sound servers up to 20.
const PRIORITY: &str = "1000";

/// Reservations in force. They end with [`end_reservations`].
#[derive(Default)]
pub struct Reservations(Vec<u32>);

/// Free the GPU. On an error nothing on the GPU was changed, but the caller has
/// to call [`end_reservations`] and [`start_services`], as after success.
pub fn let_go(
    run: &mut Run<'_>,
    devices: &DeviceGroup,
    user: &User,
    held: &mut Reservations,
) -> Step {
    let root = run.system.root().clone();
    let users = find_gpu(&root, devices)?.usage.users;

    let services = users.iter().filter(|u| u.holder == Holder::Service);
    for unit in services.filter_map(|u| u.unit.clone()) {
        if run.paused().contains(&unit) {
            continue;
        }
        run.log(format!("Pausing {unit} while the GPU is away"));
        run.paused().push(unit.clone());
        match run.system.run(&Query::new("systemctl", &["stop", &unit])) {
            Ok(reply) if reply.ok => {}
            Ok(reply) => {
                return refuse(format!("{unit} did not stop: {}", reply.stderr.trim()));
            }
            Err(why) => return refuse(format!("{unit} did not stop: {why}")),
        }
    }

    if users.iter().any(|u| u.holder == Holder::Sound) {
        let runtime = format!("/run/user/{}", user.uid);
        let bus = format!("unix:path={runtime}/bus");
        for card in sound_cards(&root, devices) {
            run.log(format!(
                "Asking the sound server to let go of the GPU's audio ({card})"
            ));
            // Short options: pw-reserve 1.6.12 refuses its own "--appname".
            let reserve = Query::new(
                "timeout",
                &[
                    RESERVE_SECONDS,
                    "pw-reserve",
                    "-r",
                    "-n",
                    &card,
                    "-p",
                    PRIORITY,
                    "-a",
                    "DynamicGPU",
                ],
            )
            .as_user(
                user,
                &[
                    ("XDG_RUNTIME_DIR", &runtime),
                    ("DBUS_SESSION_BUS_ADDRESS", &bus),
                ],
            );
            match run.system.start(&reserve) {
                Ok(id) => held.0.push(id),
                Err(why) => {
                    return refuse(format!("The GPU's audio could not be reserved: {why}"));
                }
            }
        }
    }

    for _ in 0..LOOKS {
        if expect_unused(&root, devices).is_ok() {
            run.log("Nothing uses the GPU any more.");
            return Ok(());
        }
        run.system.pause(LOOK_EVERY);
    }
    expect_unused(&root, devices)
}

/// The sound server may have the card again, if it still exists.
pub fn end_reservations(run: &mut Run<'_>, held: Reservations) {
    for id in held.0 {
        run.system.end(id);
    }
}

/// Start the paused services. Only while the GPU is with Linux. Returns what
/// went wrong; the GPU works without them.
pub fn start_services(run: &mut Run<'_>) -> Vec<String> {
    let mut wrong = Vec::new();
    for unit in std::mem::take(run.paused()) {
        run.log(format!("Starting {unit} again"));
        let why = match run.system.run(&Query::new("systemctl", &["start", &unit])) {
            Ok(reply) if reply.ok => continue,
            Ok(reply) => reply.stderr.trim().to_string(),
            Err(why) => why,
        };
        wrong.push(format!(
            "{unit} did not start again: {why}. Run: sudo systemctl start {unit}"
        ));
    }
    for line in &wrong {
        run.log(line.clone());
    }
    wrong
}

/// `sound/card0` below a device that moves is reserved as `Audio0`.
fn sound_cards(root: &SystemRoot, devices: &DeviceGroup) -> Vec<String> {
    devices
        .all()
        .flat_map(|d| {
            sysfs::list_dir_names(root.path(&file(d.address(), "sound"))).unwrap_or_default()
        })
        .filter_map(|name| Some(format!("Audio{}", name.strip_prefix("card")?)))
        .collect()
}
