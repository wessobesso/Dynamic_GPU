//! Checks for a KDE Plasma Wayland desktop, the same for every host GPU vendor.
//!
//! GPUs are told apart by device number, never by vendor, because the host and
//! primary GPU may be the same model.

use std::fs;

use super::HostGpu;
use crate::discovery::{sysfs, SystemRoot};
use crate::hardware::{self, Inventory};
use crate::roles::Roles;
use crate::setup::tie_desktop;
use crate::shared::device::{driver_of, fail, DeviceGroup, Step, Stop};
use crate::shared::system::{Query, Reply, System, User};
use crate::types::PciAddress;

/// What differs between host GPU vendors.
pub struct Maker {
    pub name: &'static str,
    pub drivers: &'static [&'static str],
    /// Does KWin's OpenGL vendor and renderer belong to this maker?
    pub renders: fn(vendor: &str, renderer: &str) -> bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Process {
    pub(crate) pid: u32,
    /// Tells a process apart from a later one that reuses its PID.
    pub(crate) started: u64,
}

#[derive(Debug, Clone)]
struct Desktop {
    session: String,
    user: User,
    wayland_display: String,
    kwin: Process,
    xwayland: Option<Process>,
}

pub struct PlasmaHost {
    maker: &'static Maker,
    address: String,
    driver: String,
    card: String,
    render_node: String,
    /// Screens that were on at the start.
    screens: Vec<String>,
    primary: String,
    /// Addresses that sound must not come from.
    moving: Vec<String>,
    desktop: Option<Desktop>,
    /// PCI device behind the default sound output, if it has one.
    sound: Option<Option<(String, String)>>,
}

impl PlasmaHost {
    pub fn new(maker: &'static Maker, roles: Roles<'_>, devices: &DeviceGroup) -> Step<Self> {
        let host = roles.host;
        let driver = host.pci.driver.clone().unwrap_or_default();
        if !maker.drivers.contains(&driver.as_str()) {
            return fail(format!(
                "The {} host GPU uses {driver:?}, not {}.",
                maker.name,
                maker.drivers.join(" or ")
            ));
        }
        let (Some(card), Some(render_node)) = (&host.display.card, &host.display.render_node)
        else {
            return fail(format!(
                "The {} host GPU has no display device.",
                maker.name
            ));
        };
        let screens: Vec<String> = host
            .display
            .active()
            .iter()
            .map(|c| c.name.clone())
            .collect();
        if screens.is_empty() {
            return fail(format!(
                "The {} host GPU is not driving a screen.",
                maker.name
            ));
        }
        Ok(Self {
            maker,
            address: host.address().into(),
            driver,
            card: format!("/dev/dri/{card}"),
            render_node: render_node.clone(),
            screens,
            primary: roles.primary.address().into(),
            moving: devices.all().map(|d| d.address().to_string()).collect(),
            desktop: None,
            sound: None,
        })
    }

    fn desktop(&mut self, system: &mut dyn System) -> Step<Desktop> {
        if self.desktop.is_none() {
            self.desktop = Some(find_desktop(system)?);
        }
        Ok(self.desktop.clone().expect("just set"))
    }
}

impl HostGpu for PlasmaHost {
    fn user(&mut self, system: &mut dyn System) -> Step<User> {
        Ok(self.desktop(system)?.user)
    }

    fn check_startup(&mut self, system: &mut dyn System) -> Step {
        let pid = self.desktop(system)?.kwin.pid;
        let journal = ask(system, Query::new("journalctl", &["-b", "--no-pager"]))?;
        let marker = format!("kwin_wayland[{pid}]: KWIN environment variables");
        // The journal quotes each setting: "NAME=value". KWin writes nothing if it
        // has no settings, and old entries may be gone, so its own environment
        // decides then.
        let logged = journal.lines().find(|l| l.contains(&marker)).map(|line| {
            line.split('"')
                .find_map(|part| part.strip_prefix("KWIN_DRM_DEVICES="))
                .map(String::from)
        });
        let root = system.root();
        let devices = match logged {
            Some(devices) => devices,
            None => setting_of(root, pid, "KWIN_DRM_DEVICES"),
        };
        same_device(
            root,
            "KWin was started with",
            devices.as_deref(),
            &self.card,
        )
        .map_err(|stop| match stop {
            Stop::Failed(why) => Stop::Failed(format!("{why} {}", tie_desktop(root))),
            other => other,
        })
    }

    fn check_desktop(&mut self, system: &mut dyn System) -> Step {
        let desktop = self.desktop(system)?;
        let show = Query::new(
            "loginctl",
            &["show-session", &desktop.session, "-p", "Type", "--value"],
        );
        let kind = ask(system, show)?;
        if kind.trim() != "wayland" {
            return fail(format!(
                "The desktop session is {:?}, not Wayland.",
                kind.trim()
            ));
        }

        let root = system.root();
        if find_process(root, "kwin_wayland", desktop.user.uid) != Some(desktop.kwin.clone()) {
            return fail("KWin has stopped or restarted.");
        }
        if desktop.xwayland.is_some()
            && find_process(root, "Xwayland", desktop.user.uid) != desktop.xwayland
        {
            return fail("Xwayland has stopped or restarted.");
        }
        if find_process(root, "plasmashell", desktop.user.uid).is_none() {
            return fail("The Plasma shell is not running.");
        }

        let runtime = format!("/run/user/{}", desktop.user.uid);
        let bus = format!("unix:path={runtime}/bus");
        let support = ask(
            system,
            Query::new(
                "qdbus6",
                &["org.kde.KWin", "/KWin", "org.kde.KWin.supportInformation"],
            )
            .as_user(&desktop.user, &[("DBUS_SESSION_BUS_ADDRESS", &bus)]),
        )?;
        let field = |name: &str| support.lines().find_map(|l| l.trim().strip_prefix(name));
        same_device(
            system.root(),
            "KWin uses",
            field("KWIN_DRM_DEVICES="),
            &self.card,
        )?;
        same_device(
            system.root(),
            "KWin renders on",
            field("KWIN_RENDER_NODES="),
            &self.render_node,
        )?;
        let vendor = field("OpenGL vendor string:").map(str::trim);
        let renderer = field("OpenGL renderer string:").map(str::trim);
        if !(self.maker.renders)(vendor.unwrap_or_default(), renderer.unwrap_or_default()) {
            return fail(format!(
                "KWin is drawing with {renderer:?}, not the {} GPU.",
                self.maker.name
            ));
        }

        let leases = ask(
            system,
            Query::new("wayland-info", &["-i", "wp_drm_lease_device_v1"]).as_user(
                &desktop.user,
                &[
                    ("XDG_RUNTIME_DIR", &runtime),
                    ("WAYLAND_DISPLAY", &desktop.wayland_display),
                ],
            ),
        )?;
        let offered: Vec<&str> = leases
            .lines()
            .filter_map(|l| l.trim().strip_prefix("path: "))
            .collect();
        if offered.is_empty() {
            return fail("KWin does not offer any display device.");
        }
        for path in offered {
            same_device(system.root(), "KWin offers", Some(path), &self.card)?;
        }

        for screen in &self.screens {
            let path = format!("/sys/class/drm/{screen}/status");
            let status = sysfs::read_optional(system.root().path(&path));
            if status.as_deref() != Some("connected") {
                return fail(format!("The screen {screen} is no longer connected."));
            }
        }
        let driver = driver_of(system.root(), &self.address);
        if driver.as_deref() != Some(&self.driver) {
            return fail(format!("The host GPU driver changed to {driver:?}."));
        }

        // The decisive check: whatever the settings say, who has the GPU open?
        let inventory = look(system.root())?;
        let Some(primary) = inventory.gpu(&self.primary) else {
            return fail("The primary GPU has disappeared.");
        };
        let desktop_pids: Vec<u32> = std::iter::once(desktop.kwin.pid)
            .chain(desktop.xwayland.as_ref().map(|x| x.pid))
            .collect();
        if let Some(user) = primary
            .usage
            .users
            .iter()
            .find(|u| desktop_pids.contains(&u.pid))
        {
            return fail(format!(
                "{} is using the primary GPU through {}.",
                user.name,
                user.nodes.join(", ")
            ));
        }
        if !primary.usage.complete {
            return fail("Some processes could not be inspected. Root is needed.");
        }
        Ok(())
    }

    fn check_audio(&mut self, system: &mut dyn System) -> Step {
        let user = self.desktop(system)?.user;
        let runtime = format!("/run/user/{}", user.uid);
        let sink = ask(
            system,
            Query::new("wpctl", &["inspect", "@DEFAULT_AUDIO_SINK@"])
                .as_user(&user, &[("XDG_RUNTIME_DIR", &runtime)]),
        )?;
        let Some(name) = sink
            .lines()
            .find_map(|l| l.split_once("node.name = "))
            .map(|(_, v)| v.trim().trim_matches('"').to_string())
        else {
            return fail("There is no default sound output.");
        };
        if name == "auto_null" {
            return fail("There is no default sound output.");
        }
        let device = sound_device(&name);
        if let Some(address) = device.as_ref().filter(|a| self.moving.contains(a)) {
            return fail(format!(
                "Sound is playing through the primary GPU ({address})."
            ));
        }
        let root = system.root();
        let now = device.and_then(|a| driver_of(root, &a).map(|d| (a, d)));
        match self.sound.get_or_insert(now) {
            // The output may change during a switch, but its device must keep working.
            Some((address, driver)) if driver_of(root, address).as_ref() != Some(driver) => {
                fail(format!("The sound device {address} lost its driver."))
            }
            _ => Ok(()),
        }
    }
}

fn look(root: &SystemRoot) -> Step<Inventory> {
    hardware::discover(root).or_else(|e| fail(format!("The hardware could not be read: {e}")))
}

/// Run a question whose answer is required.
fn ask(system: &mut dyn System, query: Query) -> Step<String> {
    match system.run(&query) {
        Ok(Reply {
            ok: true, stdout, ..
        }) => Ok(stdout),
        Ok(reply) => fail(format!("{} failed: {}", query.program, reply.stderr.trim())),
        Err(why) => fail(format!("{} did not answer: {why}", query.program)),
    }
}

/// Every device in a colon-separated setting must be the expected one.
fn same_device(root: &SystemRoot, what: &str, setting: Option<&str>, want: &str) -> Step {
    let Some(setting) = setting.map(str::trim).filter(|s| !s.is_empty()) else {
        return fail(format!(
            "{what} no fixed GPU, so it may open the primary GPU."
        ));
    };
    let number = |path: &str| root.device_number(&root.path(path));
    let wanted = number(want);
    if wanted.is_none() || setting.split(':').any(|p| number(p) != wanted) {
        return fail(format!(
            "{what} {setting}, which is not the host GPU ({want})."
        ));
    }
    Ok(())
}

/// `alsa_output.pci-0000_80_1f.3.analog-stereo` plays through `0000:80:1f.3`.
fn sound_device(node: &str) -> Option<String> {
    let rest = node.split_once(".pci-")?.1;
    let end = rest.find('.')? + 2;
    Some(PciAddress::parse(&rest.get(..end)?.replace('_', ":"))?.as_sysfs())
}

fn find_desktop(system: &mut dyn System) -> Step<Desktop> {
    let sessions = ask(
        system,
        Query::new("loginctl", &["list-sessions", "--no-legend"]),
    )?;
    let ids: Vec<String> = sessions
        .lines()
        .filter_map(|l| l.split_whitespace().next())
        .map(String::from)
        .collect();
    for id in ids {
        let shown = ask(
            system,
            Query::new(
                "loginctl",
                &[
                    "show-session",
                    &id,
                    "-p",
                    "Name",
                    "-p",
                    "User",
                    "-p",
                    "Seat",
                    "-p",
                    "Class",
                    "-p",
                    "Active",
                ],
            ),
        )?;
        let field = |name: &str| {
            shown
                .lines()
                .filter_map(|l| l.split_once('='))
                .find(|(k, _)| *k == name)
                .map_or("", |(_, v)| v)
        };
        if field("Seat") != "seat0" || field("Class") != "user" || field("Active") != "yes" {
            continue;
        }
        let Ok(uid) = field("User").parse() else {
            continue;
        };
        let user = User {
            name: field("Name").into(),
            uid,
        };
        let root = system.root();
        let Some(kwin) = find_process(root, "kwin_wayland", uid) else {
            return fail("KWin is not running. Only KDE Plasma on Wayland is supported.");
        };
        let Some(shell) = find_process(root, "plasmashell", uid) else {
            return fail("The Plasma shell is not running.");
        };
        // Plasma is a client of the right compositor, so it knows the display name.
        let Some(wayland_display) = setting_of(root, shell.pid, "WAYLAND_DISPLAY") else {
            return fail("The desktop's Wayland display could not be found.");
        };
        return Ok(Desktop {
            session: id,
            xwayland: find_process(root, "Xwayland", uid),
            user,
            wayland_display,
            kwin,
        });
    }
    fail("Nobody is using the desktop on this computer's main seat.")
}

/// One setting from the environment a process was started with.
pub(crate) fn setting_of(root: &SystemRoot, pid: u32, name: &str) -> Option<String> {
    let environment = fs::read(root.path(&format!("/proc/{pid}/environ"))).ok()?;
    environment.split(|b| *b == 0).find_map(|e| {
        let value = std::str::from_utf8(e).ok()?.strip_prefix(name)?;
        value.strip_prefix('=').map(String::from)
    })
}

/// The oldest process with this name and owner. A desktop starts its own
/// compositor first; later ones are nested windows or tests.
pub(crate) fn find_process(root: &SystemRoot, name: &str, uid: u32) -> Option<Process> {
    sysfs::list_dir_names(root.path("/proc"))
        .ok()?
        .iter()
        .filter_map(|n| n.parse().ok())
        .filter_map(|pid: u32| {
            let dir = root.path(&format!("/proc/{pid}"));
            if sysfs::read_optional(dir.join("comm"))? != name {
                return None;
            }
            let status = sysfs::read_optional(dir.join("status"))?;
            let owner = status.lines().find_map(|l| l.strip_prefix("Uid:"))?;
            if owner.split_whitespace().next()?.parse() != Ok(uid) {
                return None;
            }
            // Field 22, counted after the name, which may itself contain spaces.
            let stat = sysfs::read_optional(dir.join("stat"))?;
            let started = stat
                .rsplit_once(')')?
                .1
                .split_whitespace()
                .nth(19)?
                .parse()
                .ok()?;
            Some(Process { pid, started })
        })
        .min_by_key(|p| (p.started, p.pid))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sound_device_from_node_name() {
        let of = |n| sound_device(n);
        assert_eq!(
            of("alsa_output.pci-0000_80_1f.3.analog-stereo").as_deref(),
            Some("0000:80:1f.3")
        );
        assert_eq!(
            of("alsa_output.pci-0000_02_00.1.hdmi-stereo").as_deref(),
            Some("0000:02:00.1")
        );
        assert_eq!(of("alsa_output.usb-Maker_Headset-00.analog-stereo"), None);
        assert_eq!(of("bluez_output.00_11_22_33_44_55.1"), None);
    }
}
