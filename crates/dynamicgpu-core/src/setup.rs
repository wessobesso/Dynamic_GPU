//! Check what DynamicGPU needs from the system, and manage its own files.
//!
//! Checking changes nothing. Installing writes only the files listed by
//! [`plan`], keeps a record of them, and never replaces a file it did not write.
//! Boot options and packages are explained, never changed.

use std::fs::{self, File};
use std::io::Write;
use std::os::unix::fs::{lchown, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::discovery::{sysfs, SystemRoot};
use crate::error::{Error, Result};
use crate::hardware::{Holder, Inventory, Vendor};
use crate::host::plasma::{find_process, setting_of};
use crate::offload::apps;
use crate::requirements::{present, requirements, Need, VMS};
use crate::roles::Roles;
use crate::selection::iommu_advice;
use crate::shared::record::{write_json, StateStore};

const RULE: &str = include_str!("../../../host/desktop/99-dynamicgpu-host-gpu.rules");
const SESSION: &str = include_str!("../../../host/desktop/50-dynamicgpu-host-gpu.sh");
const RULE_PATH: &str = "/etc/udev/rules.d/99-dynamicgpu-host-gpu.rules";
const SESSION_DIR: &str = ".config/plasma-workspace/env";
const SESSION_NAME: &str = "50-dynamicgpu-host-gpu.sh";
/// libvirt runs every program in this directory before it starts a VM.
const GUARD: &str = include_str!("../../../host/libvirt/50-dynamicgpu");
const GUARD_PATH: &str = "/etc/libvirt/hooks/qemu.d/50-dynamicgpu";
const MANIFEST: &str = "setup.json";
/// The name the udev rule gives to the host GPU's display device.
pub const HOST_CARD: &str = "/dev/dri/host-card";
const FIX: &str = "Choose 3 in the menu, or run: sudo dynamicgpu setup install";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Ok,
    /// Worth knowing, but does not stop a switch.
    Note,
    /// Has to be fixed before switching can work.
    Problem,
}

#[derive(Debug, Clone, Serialize)]
pub struct Item {
    pub level: Level,
    pub text: String,
    /// The problem goes away by itself after this.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub renewal: Option<Renewal>,
}

/// What makes finished settings take effect. The greater one includes the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Renewal {
    LogOut,
    Restart,
}

impl Renewal {
    pub fn action(self) -> &'static str {
        match self {
            Self::LogOut => "log out and back in once",
            Self::Restart => "restart the computer once",
        }
    }

    /// Why, when, and what comes after it.
    pub fn explain(self) -> &'static str {
        match self {
            Self::LogOut => {
                "ONE STEP LEFT: log out and back in once.\n  \
                 Why:   KDE chooses its GPU at login. This session started before the new settings.\n  \
                 When:  whenever it suits you. Save your work first. Until then everything keeps\n         \
                 working as before; only moving the GPU is refused.\n  \
                 Then:  open DynamicGPU again. It remembers this setup and checks the result."
            }
            Self::Restart => {
                "ONE STEP LEFT: restart the computer once.\n  \
                 Why:   Linux applies these changes only while it starts.\n  \
                 When:  whenever it suits you. Save your work first. Until then everything keeps\n         \
                 working as before; only moving the GPU is refused.\n  \
                 Then:  log in as usual and open DynamicGPU again. It remembers this setup and\n         \
                 checks the result."
            }
        }
    }
}

struct List(Vec<Item>);

impl List {
    fn add(&mut self, level: Level, text: String) {
        self.0.push(Item {
            level,
            text,
            renewal: None,
        });
    }

    fn renew(&mut self, renewal: Renewal, text: String) {
        self.0.push(Item {
            level: Level::Problem,
            text,
            renewal: Some(renewal),
        });
    }
}

/// The person whose desktop is being set up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub name: String,
    pub uid: u32,
    pub gid: u32,
    pub home: String,
}

impl Account {
    pub fn find(root: &SystemRoot, name: &str) -> Option<Self> {
        let text = fs::read_to_string(root.path("/etc/passwd")).ok()?;
        text.lines()
            .filter_map(Self::parse)
            .find(|a| a.name == name)
    }

    /// One line of /etc/passwd, or of `getent passwd`, which also knows accounts
    /// that are kept elsewhere.
    pub fn parse(line: &str) -> Option<Self> {
        let f: Vec<&str> = line.trim().split(':').collect();
        (f.len() >= 7).then(|| {
            Some(Self {
                name: f[0].into(),
                uid: f[2].parse().ok()?,
                gid: f[3].parse().ok()?,
                home: f[5].into(),
            })
        })?
    }

    /// The user ID behind the running Plasma desktop, if there is exactly one.
    /// For a root shell that does not say who started it.
    pub fn desktop_uid(root: &SystemRoot) -> Option<u32> {
        let mut uids: Vec<u32> = sysfs::list_dir_names(root.path("/proc"))
            .ok()?
            .iter()
            .filter(|n| n.parse::<u32>().is_ok())
            .filter_map(|pid| {
                let dir = root.path(&format!("/proc/{pid}"));
                (sysfs::read_optional(dir.join("comm"))? == "plasmashell").then_some(())?;
                let status = sysfs::read_optional(dir.join("status"))?;
                let line = status.lines().find_map(|l| l.strip_prefix("Uid:"))?;
                line.split_whitespace().next()?.parse().ok()
            })
            .collect();
        uids.sort_unstable();
        uids.dedup();
        match uids[..] {
            [uid] if uid != 0 => Some(uid),
            _ => None,
        }
    }
}

/// A file DynamicGPU wants to write, or has written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnFile {
    pub path: String,
    pub text: String,
    /// User and group, if not root.
    pub owner: Option<(u32, u32)>,
    #[serde(default)]
    pub program: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Manifest {
    files: Vec<OwnFile>,
    /// Directories that did not exist before, outermost first.
    directories: Vec<String>,
}

// ---------------------------------------------------------------- checking

/// Everything that can be judged without root or a running desktop. The desktop
/// itself is judged by `switch-to-vm --check`.
pub fn check(
    root: &SystemRoot,
    inventory: &Inventory,
    roles: Option<Roles<'_>>,
    account: Option<&Account>,
    state_dir: &Path,
) -> Vec<Item> {
    let mut items = List(Vec::new());
    use Level::{Note, Ok, Problem};

    match is_arch(root) {
        true => items.add(Ok, "This is an Arch-based system.".into()),
        false => items.add(Problem, "Only Arch-based systems are supported.".into()),
    }

    // Isolation and boot options.
    match inventory.iommu.active {
        true => items.add(Ok, "The IOMMU is isolating devices.".into()),
        false => items.add(Problem, iommu_advice(inventory.cpu.vendor)),
    }
    let options = sysfs::read_optional(root.path("/proc/cmdline")).unwrap_or_default();
    if options.contains("pcie_acs_override") {
        items.add(Problem, "The kernel option pcie_acs_override hides which devices are really isolated. Remove it.".into());
    }
    if options.contains("dynamicgpu.mode=vm") {
        items.add(
            Problem,
            "The computer was started in VM mode (dynamicgpu.mode=vm). Use the normal boot entry."
                .into(),
        );
    }
    if options.contains("vfio-pci.ids=") || options.contains("vfio_pci.ids=") {
        items.add(Problem, "The kernel option vfio-pci.ids gives GPUs to VFIO at boot. DynamicGPU has to start with the GPU on Linux. Remove it.".into());
    }
    for (path, line) in modprobe_lines(root) {
        let words: Vec<&str> = line.split_whitespace().collect();
        if matches!(words[..], ["options", "vfio-pci" | "vfio_pci", ..]) && line.contains("ids=") {
            items.add(Problem, format!("{path} gives devices to VFIO by model: \"{line}\". Remove that line and rebuild the initramfs."));
        }
        let drivers = roles.map_or(&[][..], |r| r.primary.vendor.native_drivers());
        if let ["blacklist", module] = words[..] {
            if drivers.contains(&module) {
                items.add(
                    Problem,
                    format!(
                        "{path} stops Linux from using the {module} driver. Remove \"{line}\"."
                    ),
                );
            }
        }
    }

    // Modules and programs.
    match vfio_available(root, inventory) {
        Some(true) => items.add(Ok, "The VFIO modules match the running kernel.".into()),
        Some(false) => items.renew(Renewal::Restart, "The VFIO modules for the running kernel are missing. If the kernel was just updated, restart the computer.".into()),
        None => items.add(Note, "The running kernel's modules could not be checked.".into()),
    }
    // The same list as the first-launch screen.
    let needed = requirements(roles.map(|r| r.primary.vendor));
    let installed = |name: &str| root.path(&format!("/usr/bin/{name}")).exists();
    let missing: Vec<_> = (needed.iter())
        .filter(|r| matches!(r.need, Need::Install | Need::Manual(_)) && !present(root, r))
        .collect();
    for r in &missing {
        let what = format!("{} is missing.", r.name);
        items.add(
            Problem,
            match r.need {
                Need::Manual(why) => format!("{what} Its package is {}. {why}", r.package),
                _ => format!("{what} Install the package {}.", r.package),
            },
        );
    }
    if missing.is_empty() {
        items.add(Ok, "Every program DynamicGPU uses is installed.".into());
    }
    let mut for_vms: Vec<&str> = (needed.iter())
        .filter(|r| r.need == VMS && !present(root, r))
        .map(|r| r.package)
        .collect();
    for_vms.dedup();
    if !for_vms.is_empty() {
        items.add(
            Note,
            format!(
                "Not installed, needed only for a VM: {}.",
                for_vms.join(", ")
            ),
        );
    }

    // Things that would take or hold the primary GPU.
    if let Some(roles) = roles {
        let persistence = "/etc/systemd/system/multi-user.target.wants/nvidia-persistenced.service";
        if roles.primary.vendor == Vendor::Nvidia
            && root.path(persistence).symlink_metadata().is_ok()
        {
            items.add(
                Note,
                "nvidia-persistenced is enabled and keeps the GPU open. DynamicGPU pauses it while the GPU is away."
                    .into(),
            );
        }
    }
    if root.path("/etc/libvirt/hooks/qemu").exists() {
        items.add(Note, "There is a libvirt hook (/etc/libvirt/hooks/qemu). It must not bind or unbind GPUs itself.".into());
    }
    if let Some(guard) = guard_file(root) {
        let path = root.path(&guard.path);
        let read = fs::read_to_string(&path);
        let hidden = matches!(&read, Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied);
        let text = read.ok();
        let runs = path.metadata().is_ok_and(|m| m.mode() & 0o111 != 0);
        match text {
            None if hidden => items.add(Note, "Whether libvirt checks VMs can only be seen with root.".into()),
            None => items.add(Problem, format!("Nothing stops libvirt from starting a VM before the GPU has moved, which can freeze the computer. {FIX}")),
            Some(t) if t != guard.text || !runs => items.add(Problem, format!("{} is out of date, was changed or cannot run. {FIX}", guard.path)),
            Some(_) if !installed("dynamicgpu") => items.add(Problem, "libvirt can only check VMs if DynamicGPU is installed as a package (/usr/bin/dynamicgpu).".into()),
            // The file alone proves nothing: libvirt has to know about it.
            Some(_) => match libvirt_unaware(root) {
                Some(unit) => items.add(Problem, format!("libvirt was started before DynamicGPU's check was added, so it does not use it yet. {unit} has to be restarted once. {FIX}")),
                None => items.add(Ok, "libvirt refuses to start a VM whose GPU has not been moved.".into()),
            },
        }
        items.add(
            Note,
            "In the VM's definition, set managed='no' for the GPU and its audio device.".into(),
        );
    }

    // Our own files.
    let Some(roles) = roles else {
        items.add(
            Problem,
            "The GPU roles are not decided. See: dynamicgpu roles".into(),
        );
        return items.0;
    };
    let Some(account) = account else {
        items.add(
            Problem,
            "The desktop settings were not checked, because it is unclear whose desktop this is. Start DynamicGPU with sudo from the account that uses the desktop.".into(),
        );
        return items.0;
    };
    let files = match desktop_files(root, roles, account) {
        Result::Ok(files) => files,
        Err(e) => {
            items.add(Problem, e.to_string());
            return items.0;
        }
    };
    let state = |f: &OwnFile| fs::read_to_string(root.path(&f.path)).ok();
    let present = files.iter().filter(|f| state(f).is_some()).count();
    let exact = files.iter().all(|f| state(f).as_ref() == Some(&f.text));
    let others = other_desktop_settings(root, account);
    if exact {
        // Installed is not the same as active, so look at the result.
        let named = root.device_number(&root.path(HOST_CARD));
        let card = (roles.host.display.card.as_ref())
            .and_then(|c| root.device_number(&root.path(&format!("/dev/dri/{c}"))));
        if named.is_none() {
            items.renew(
                Renewal::Restart,
                format!("The desktop settings are installed, but the name {HOST_CARD} does not exist yet. Restart the computer."),
            );
        } else if card.is_some() && named != card {
            items.renew(
                Renewal::Restart,
                format!("{HOST_CARD} names another GPU than the host GPU. Restart the computer."),
            );
        } else if desktop_holds(roles) || session_uses_host(root, account.uid) == Some(false) {
            items.renew(
                Renewal::LogOut,
                "The desktop settings are installed, but this session started without them. Log out and back in, once."
                    .into(),
            );
        } else if session_uses_host(root, account.uid) == Some(true) {
            items.add(Ok, "The running desktop uses the host GPU.".into());
        } else {
            items.add(
                Note,
                format!("The desktop is set to use the host GPU, but {} has no Plasma session running to confirm it.", account.name),
            );
        }
    } else if present > 0 {
        let what = "DynamicGPU's desktop files are incomplete, changed, or meant for other GPUs.";
        match pending(root, roles, account, state_dir) {
            Pending::Cannot(why) => items.add(Problem, format!("{what} {why}")),
            _ => items.add(Problem, format!("{what} {FIX}")),
        }
    } else if let Some(path) = others.first() {
        items.add(Ok, format!("The desktop is set up by {path}. switch-to-vm --check tests whether it uses the host GPU."));
    } else {
        items.add(
            Problem,
            format!("The desktop is not tied to the host GPU yet. {FIX}"),
        );
    }
    let programs = app_files(root, roles, account);
    if exact && !programs.is_empty() {
        let installed = programs.iter().all(|f| state(f).as_ref() == Some(&f.text));
        match (installed, apps::on_primary(root)) {
            (false, _) => items.add(Note, format!("Programs stay on the host GPU unless they are started with dynamicgpu run. {FIX}")),
            (true, Some(true)) => items.add(Ok, "Programs opened from the desktop use the primary GPU.".into()),
            (true, Some(false)) => items.add(Ok, "Programs opened from the desktop use the host GPU until the primary GPU is back.".into()),
            (true, None) => items.add(Note, "Programs opened from the desktop will use the primary GPU after the next restart.".into()),
        }
    }
    // Without its Vulkan driver, Vulkan programs would pick the primary GPU.
    let (_, _, icd, package) = graphics(roles.host.vendor);
    if icd_file(root, icd).is_none() {
        items.add(
            Note,
            format!("The host GPU has no Vulkan driver, so Vulkan programs may open the primary GPU. Install the package {package}."),
        );
    }
    // Sound, as far as a running session shows it.
    if session_uses_host(root, account.uid).is_some() {
        let runs = |name: &str| find_process(root, name, account.uid).is_some();
        if runs("pulseaudio") {
            items.add(Problem, "The desktop's sound server is PulseAudio. DynamicGPU needs PipeWire: install pipewire-pulse, which replaces it, then log out and back in.".into());
        } else if !runs("wireplumber") {
            items.add(Problem, "WirePlumber is not running, so sound cannot be checked during a switch. Start it as the desktop user: systemctl --user enable --now wireplumber".into());
        }
    }
    if load_manifest(state_dir).is_err() {
        items.add(
            Problem,
            "The record of installed files cannot be read.".into(),
        );
    }
    items.0
}

/// Without root this sees Xwayland at least, which follows KWin.
fn desktop_holds(roles: Roles<'_>) -> bool {
    let users = &roles.primary.usage.users;
    users.iter().any(|u| u.holder == Holder::Desktop)
}

/// Did this person's running Plasma session start with DynamicGPU's settings?
/// `None` if there is no session, or it cannot be read.
fn session_uses_host(root: &SystemRoot, uid: u32) -> Option<bool> {
    let shell = find_process(root, "plasmashell", uid)?;
    // Unreadable is not the same as unset. The session's scripts run before
    // both KWin and the shell, so the shell's environment shows them too.
    fs::read(root.path(&format!("/proc/{}/environ", shell.pid))).ok()?;
    Some(setting_of(root, shell.pid, "KWIN_DRM_DEVICES").as_deref() == Some(HOST_CARD))
}

/// libvirt looks for hooks only when its daemon starts. Names the service if it
/// has been running since before DynamicGPU's check was added.
pub fn libvirt_unaware(root: &SystemRoot) -> Option<&'static str> {
    // Linux reports process start times in these units everywhere.
    const TICKS: u64 = 100;
    let added = root.path(GUARD_PATH).metadata().ok()?.ctime();
    let stat = fs::read_to_string(root.path("/proc/stat")).ok()?;
    let boot: i64 = (stat.lines())
        .find_map(|l| l.strip_prefix("btime "))?
        .trim()
        .parse()
        .ok()?;
    [
        ("libvirtd", "libvirtd.service"),
        ("virtqemud", "virtqemud.service"),
    ]
    .into_iter()
    .find_map(|(name, unit)| {
        let started = boot + (find_process(root, name, 0)?.started / TICKS) as i64;
        (started + 1 < added).then_some(unit)
    })
}

/// Any QEMU process, whoever started it.
pub fn vm_is_running(root: &SystemRoot) -> bool {
    let processes = sysfs::list_dir_names(root.path("/proc")).unwrap_or_default();
    processes.iter().any(|pid| {
        sysfs::read_optional(root.path(&format!("/proc/{pid}/comm")))
            .is_some_and(|name| name.starts_with("qemu-system"))
    })
}

/// What an installation would do now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pending {
    /// Everything is there and current, or somebody chose another way.
    Nothing,
    Install(Vec<OwnFile>),
    /// DynamicGPU's own, unedited files are replaced: a new version, another
    /// GPU, or libvirt was added since.
    Update(Vec<OwnFile>),
    Cannot(String),
}

/// Compare the files on the computer with the ones it needs. Writes nothing.
pub fn pending(
    root: &SystemRoot,
    roles: Roles<'_>,
    account: &Account,
    state_dir: &Path,
) -> Pending {
    let cannot = |why: &str| Pending::Cannot(why.into());
    if !is_arch(root) {
        return cannot("Only Arch-based systems are supported.");
    }
    if account.uid == 0 {
        return cannot("Run this with sudo from the account that uses the desktop.");
    }
    let manifest = match load_manifest(state_dir) {
        Ok(manifest) => manifest,
        Err(e) => {
            return Pending::Cannot(format!("The record of installed files is unusable: {e}"))
        }
    };
    let files = match plan(root, roles, account) {
        Ok(files) => files,
        Err(e) => return Pending::Cannot(e.to_string()),
    };
    let old = manifest.as_ref().map_or(&[][..], |m| &m.files);
    let there = |f: &OwnFile| root.path(&f.path).symlink_metadata().is_ok();
    if let Some(f) = old.iter().find(|f| there(f) && !unedited(root, f)) {
        return Pending::Cannot(format!(
            "{} was changed after DynamicGPU wrote it, so it is left alone. To get DynamicGPU's version, move yours away and run: sudo dynamicgpu setup install",
            f.path
        ));
    }
    let desktop = |files: &[OwnFile]| files.iter().find(|f| f.owner.is_some()).cloned();
    if let (Some(a), Some(b)) = (desktop(old), desktop(&files)) {
        if a.path != b.path {
            return Pending::Cannot(format!(
                "The desktop settings belong to another account ({}). Remove them first: sudo dynamicgpu setup remove",
                a.path
            ));
        }
    }
    let foreign = |f: &&OwnFile| there(f) && !old.iter().any(|o| o.path == f.path);
    if let Some(f) = files.iter().find(foreign) {
        return Pending::Cannot(format!(
            "{} already exists and was not written by DynamicGPU. Nothing was changed.",
            f.path
        ));
    }
    let current = |f: &OwnFile| {
        let runs = root.path(&f.path).metadata().map(|m| m.mode() & 0o111 != 0);
        old.contains(f) && there(f) && (!f.program || runs.unwrap_or(false))
    };
    match manifest {
        _ if files.len() == old.len() && files.iter().all(current) => Pending::Nothing,
        Some(_) => Pending::Update(files),
        None => Pending::Install(files),
    }
}

/// The setup is complete except for the settings for programs, as after an upgrade
/// from a version without them. Switching works without them, so they are offered
/// only to somebody who asks for the setup.
pub fn lacks_only_programs(
    root: &SystemRoot,
    roles: Roles<'_>,
    account: &Account,
    state_dir: &Path,
) -> bool {
    let (Ok(Some(old)), Ok(new)) = (load_manifest(state_dir), plan(root, roles, account)) else {
        return false;
    };
    let (programs, rest): (Vec<_>, Vec<_>) = new.iter().partition(|f| apps::is_ours(&f.path));
    !programs.is_empty()
        && rest.len() == old.files.len()
        && rest
            .iter()
            .all(|f| old.files.contains(f) && unedited(root, f))
}

/// Still exactly what DynamicGPU wrote, and not a link to something else.
fn unedited(root: &SystemRoot, f: &OwnFile) -> bool {
    let path = root.path(&f.path);
    path.symlink_metadata().is_ok_and(|m| m.is_file())
        && fs::read_to_string(&path).is_ok_and(|text| text == f.text)
}

/// What to do about a desktop that also has the primary GPU open.
pub fn tie_desktop(root: &SystemRoot) -> &'static str {
    match root.path(RULE_PATH).exists() {
        true => "DynamicGPU's desktop settings are installed, but this session started without them. Log out and back in; if that does not help, see: dynamicgpu setup",
        false => "To tie the desktop to the host GPU, once: choose 3 in the menu or run sudo dynamicgpu setup install, then log out and back in. After that, switching needs neither.",
    }
}

fn is_arch(root: &SystemRoot) -> bool {
    let text = sysfs::read_optional(root.path("/etc/os-release")).unwrap_or_default();
    text.lines().any(|l| {
        l.strip_prefix("ID=")
            .or(l.strip_prefix("ID_LIKE="))
            .is_some_and(|v| v.trim_matches('"').split_whitespace().any(|w| w == "arch"))
    })
}

/// `None` if there is nothing to judge by.
pub(crate) fn vfio_available(root: &SystemRoot, inventory: &Inventory) -> Option<bool> {
    let dir = format!("/usr/lib/modules/{}", inventory.machine.kernel.as_ref()?);
    if !root.path("/usr/lib/modules").is_dir() {
        return None;
    }
    let listed = ["modules.dep", "modules.builtin"]
        .iter()
        .filter_map(|f| fs::read_to_string(root.path(&format!("{dir}/{f}"))).ok())
        .any(|text| text.contains("/vfio-pci.ko"));
    Some(listed)
}

fn modprobe_lines(root: &SystemRoot) -> Vec<(String, String)> {
    let mut found = Vec::new();
    for dir in ["/etc/modprobe.d", "/usr/lib/modprobe.d"] {
        for name in sysfs::list_dir_names(root.path(dir)).unwrap_or_default() {
            let path = format!("{dir}/{name}");
            let text = fs::read_to_string(root.path(&path)).unwrap_or_default();
            found.extend(
                text.lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty() && !l.starts_with('#'))
                    .map(|l| (path.clone(), l.to_string())),
            );
        }
    }
    found
}

/// Other settings that already choose KWin's GPU.
fn other_desktop_settings(root: &SystemRoot, account: &Account) -> Vec<String> {
    let home = &account.home;
    [
        format!("{home}/{SESSION_DIR}"),
        format!("{home}/.config/environment.d"),
        "/etc/xdg/plasma-workspace/env".into(),
        "/etc/environment.d".into(),
    ]
    .iter()
    .flat_map(|dir| {
        let names = sysfs::list_dir_names(root.path(dir)).unwrap_or_default();
        names.into_iter().map(move |n| format!("{dir}/{n}"))
    })
    .chain(["/etc/environment".into()])
    .filter(|p| *p != format!("{home}/{SESSION_DIR}/{SESSION_NAME}"))
    .filter(|p| fs::read_to_string(root.path(p)).is_ok_and(|t| t.contains("KWIN_DRM_DEVICES")))
    .collect()
}

// ---------------------------------------------------------------- our own files

/// The exact files an installation would write. Writes nothing.
pub fn plan(root: &SystemRoot, roles: Roles<'_>, account: &Account) -> Result<Vec<OwnFile>> {
    // Two scripts choosing the desktop's GPU would conflict.
    let mut files = match other_desktop_settings(root, account).is_empty() {
        true => {
            let mut files = desktop_files(root, roles, account)?;
            files.extend(app_files(root, roles, account));
            files
        }
        false => Vec::new(),
    };
    files.extend(guard_file(root));
    Ok(files)
}

/// Only needed where libvirt is installed.
fn guard_file(root: &SystemRoot) -> Option<OwnFile> {
    root.path("/usr/bin/virsh").exists().then(|| OwnFile {
        path: GUARD_PATH.into(),
        text: GUARD.into(),
        owner: None,
        program: true,
    })
}

fn desktop_files(root: &SystemRoot, roles: Roles<'_>, account: &Account) -> Result<Vec<OwnFile>> {
    if roles.host.vendor == Vendor::Other {
        return Err(Error::Message("The host GPU is not supported.".into()));
    }
    let (egl, package, vulkan, _) = graphics(roles.host.vendor);
    let egl = format!("/usr/share/glvnd/egl_vendor.d/{egl}");
    if !root.path(&egl).exists() {
        return Err(Error::Message(format!(
            "The host GPU's OpenGL driver is missing ({egl}). Install the package {package}."
        )));
    }
    let icd = icd_file(root, vulkan);

    let rule = RULE
        .replace("@HOST_BDF@", roles.host.address())
        .replace(
            "@HOST_VENDOR@",
            &format!("{:#06x}", roles.host.pci.vendor_id),
        )
        .replace(
            "@HOST_DEVICE@",
            &format!("{:#06x}", roles.host.pci.device_id),
        );
    let session: String = SESSION
        .replace("@EGL_VENDOR@", &egl)
        .lines()
        // Without a Vulkan driver there is nothing to point at.
        .filter(|l| icd.is_some() || !l.contains("@VULKAN_DRIVER@"))
        .map(|l| l.replace("@VULKAN_DRIVER@", icd.as_deref().unwrap_or_default()) + "\n")
        .collect();
    Ok(vec![
        OwnFile {
            path: RULE_PATH.into(),
            text: rule,
            owner: None,
            program: false,
        },
        OwnFile {
            path: format!("{}/{SESSION_DIR}/{SESSION_NAME}", account.home),
            text: session,
            owner: Some((account.uid, account.gid)),
            program: false,
        },
    ])
}

/// So that programs use the primary GPU while Linux has it.
fn app_files(root: &SystemRoot, roles: Roles<'_>, account: &Account) -> Vec<OwnFile> {
    let (egl, _, vulkan, _) = graphics(roles.host.vendor);
    let egl = format!("/usr/share/glvnd/egl_vendor.d/{egl}");
    let icd = icd_file(root, vulkan);
    apps::files(root, roles, &egl, icd.as_deref())
        .into_iter()
        .map(|f| OwnFile {
            path: match f.in_home {
                true => format!("{}/{}", account.home, f.path),
                false => f.path,
            },
            text: f.text,
            owner: f.in_home.then_some((account.uid, account.gid)),
            program: false,
        })
        .collect()
}

/// OpenGL vendor file and its package, Vulkan driver name and its package.
fn graphics(host: Vendor) -> (&'static str, &'static str, &'static str, &'static str) {
    match host {
        Vendor::Nvidia => (
            "10_nvidia.json",
            "nvidia-utils",
            "nvidia_icd",
            "nvidia-utils",
        ),
        Vendor::Amd => ("50_mesa.json", "mesa", "radeon_icd", "vulkan-radeon"),
        _ => ("50_mesa.json", "mesa", "intel_icd", "vulkan-intel"),
    }
}

fn icd_file(root: &SystemRoot, name: &str) -> Option<String> {
    [format!("{name}.json"), format!("{name}.x86_64.json")]
        .into_iter()
        .map(|n| format!("/usr/share/vulkan/icd.d/{n}"))
        .find(|p| root.path(p).exists())
}

fn manifest_path(state_dir: &Path) -> PathBuf {
    state_dir.join(MANIFEST)
}

fn load_manifest(state_dir: &Path) -> Result<Option<Manifest>> {
    let path = manifest_path(state_dir);
    match fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text)
            .map(Some)
            .map_err(|e| Error::parse(&path, e.to_string())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Error::io(&path, e)),
    }
}

/// Write the planned files, or bring DynamicGPU's own ones up to date. Call only
/// after the user has agreed to them.
pub fn install(
    root: &SystemRoot,
    roles: Roles<'_>,
    account: &Account,
    state_dir: &Path,
) -> Result<Vec<String>> {
    match pending(root, roles, account, state_dir) {
        Pending::Cannot(why) => return Err(Error::Message(why)),
        Pending::Nothing if load_manifest(state_dir)?.is_some() => {
            return Err(Error::Message(
                "DynamicGPU's files are already installed and current.".into(),
            ))
        }
        Pending::Nothing => {
            return Err(Error::Message(format!(
                "Nothing to install: {} already chooses the desktop's GPU.",
                other_desktop_settings(root, account).join(", ")
            )))
        }
        Pending::Install(_) | Pending::Update(_) => {}
    }
    let _lock = StateStore::new(state_dir).lock()?;
    // Again under the lock.
    let old = load_manifest(state_dir)?;
    let files = match pending(root, roles, account, state_dir) {
        Pending::Install(files) | Pending::Update(files) => files,
        _ => return Err(Error::Message("Another installation was faster.".into())),
    };
    if old.is_some() {
        undo(root, state_dir)?;
    }
    write_all(root, files, state_dir).map_err(|e| match old {
        None => e,
        Some(old) => Error::Message(match write_all(root, old.files, state_dir) {
            Ok(_) => format!("{e} The previous files were put back."),
            Err(_) => format!(
                "{e} The previous files could not be put back; run: sudo dynamicgpu setup install"
            ),
        }),
    })
}

/// The caller holds the lock, and none of the files exist.
fn write_all(root: &SystemRoot, files: Vec<OwnFile>, state_dir: &Path) -> Result<Vec<String>> {
    let mut manifest = Manifest {
        files,
        ..Manifest::default()
    };
    for f in &manifest.files {
        let missing: Vec<String> = Path::new(&f.path)
            .ancestors()
            .skip(1)
            .map(|d| d.to_string_lossy().into_owned())
            .take_while(|d| !root.path(d).exists())
            .collect();
        manifest.directories.extend(missing.into_iter().rev());
    }
    // Saved first, so an interrupted installation can still be removed.
    write_json(&manifest_path(state_dir), &manifest)?;
    for f in &manifest.files {
        if let Err(e) = write_own(root, f, &manifest.directories) {
            return Err(Error::Message(match undo(root, state_dir) {
                Ok(r) if !r.kept.is_empty() => {
                    format!("{e}. These files were left behind: {}", r.kept.join(", "))
                }
                Ok(_) => format!("{e}. Everything was undone."),
                Err(undo) => format!("{e}. Undoing it also failed: {undo}"),
            }));
        }
    }
    Ok(manifest.files.into_iter().map(|f| f.path).collect())
}

fn write_own(root: &SystemRoot, f: &OwnFile, new_directories: &[String]) -> Result<()> {
    let path = root.path(&f.path);
    let failed = |e| Error::io(&path, e);
    for dir in new_directories
        .iter()
        .filter(|d| f.path.starts_with(&format!("{d}/")))
    {
        let dir = root.path(dir);
        if !dir.exists() {
            fs::create_dir(&dir).map_err(|e| Error::io(&dir, e))?;
            if let Some((uid, gid)) = f.owner {
                lchown(&dir, Some(uid), Some(gid)).map_err(|e| Error::io(&dir, e))?;
            }
        }
    }
    // Never follows a link and never replaces a file.
    let mut file = File::options()
        .write(true)
        .create_new(true)
        .mode(if f.program { 0o755 } else { 0o644 })
        .open(&path)
        .map_err(failed)?;
    let finish = file.write_all(f.text.as_bytes()).and_then(|()| {
        if let Some((uid, gid)) = f.owner {
            std::os::unix::fs::fchown(&file, Some(uid), Some(gid))?;
        }
        file.sync_all()
    });
    // Half a file would look like somebody else's, and would never be removed.
    finish
        .inspect_err(|_| drop(fs::remove_file(&path)))
        .map_err(failed)
}

#[derive(Debug, Clone, Default)]
pub struct Removed {
    pub files: Vec<String>,
    /// Changed since installation, so they were left alone.
    pub kept: Vec<String>,
}

/// Undo [`install`]. Files somebody has edited are kept and reported.
pub fn remove(root: &SystemRoot, state_dir: &Path) -> Result<Removed> {
    if load_manifest(state_dir)?.is_none() {
        return undo(root, state_dir);
    }
    let _lock = StateStore::new(state_dir).lock()?;
    let removed = undo(root, state_dir)?;
    apps::forget(root);
    Ok(removed)
}

/// The caller holds the lock.
fn undo(root: &SystemRoot, state_dir: &Path) -> Result<Removed> {
    let Some(manifest) = load_manifest(state_dir)? else {
        return Err(Error::Message(
            "DynamicGPU has not installed any files.".into(),
        ));
    };
    let mut result = Removed::default();
    for f in &manifest.files {
        let path = root.path(&f.path);
        let is_file = path.symlink_metadata().is_ok_and(|m| m.is_file());
        match fs::read_to_string(&path) {
            Ok(text) if is_file && text == f.text => {
                fs::remove_file(&path).map_err(|e| Error::io(&path, e))?;
                result.files.push(f.path.clone());
            }
            // Also when a directory on the way there is missing.
            _ if path.symlink_metadata().is_err() => {}
            _ => result.kept.push(f.path.clone()),
        }
    }
    for dir in manifest.directories.iter().rev() {
        // Fails harmlessly if something else lives there now.
        let _ = fs::remove_dir(root.path(dir));
    }
    let path = manifest_path(state_dir);
    fs::remove_file(&path).map_err(|e| Error::io(&path, e))?;
    Ok(result)
}
