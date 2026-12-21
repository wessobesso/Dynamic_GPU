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
use crate::hardware::{Inventory, Vendor};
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
        text.lines().find_map(|line| {
            let f: Vec<&str> = line.split(':').collect();
            (f.len() >= 7 && f[0] == name).then(|| {
                Some(Self {
                    name: name.into(),
                    uid: f[2].parse().ok()?,
                    gid: f[3].parse().ok()?,
                    home: f[5].into(),
                })
            })?
        })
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
    let mut items = Vec::new();
    let mut add = |level, text: String| items.push(Item { level, text });
    use Level::{Note, Ok, Problem};

    match is_arch(root) {
        true => add(Ok, "This is an Arch-based system.".into()),
        false => add(Problem, "Only Arch-based systems are supported.".into()),
    }

    // Isolation and boot options.
    match inventory.iommu.active {
        true => add(Ok, "The IOMMU is isolating devices.".into()),
        false => add(Problem, iommu_advice(inventory.cpu.vendor)),
    }
    let options = sysfs::read_optional(root.path("/proc/cmdline")).unwrap_or_default();
    if options.contains("pcie_acs_override") {
        add(Problem, "The kernel option pcie_acs_override hides which devices are really isolated. Remove it.".into());
    }
    if options.contains("dynamicgpu.mode=vm") {
        add(
            Problem,
            "The computer was started in VM mode (dynamicgpu.mode=vm). Use the normal boot entry."
                .into(),
        );
    }
    if options.contains("vfio-pci.ids=") || options.contains("vfio_pci.ids=") {
        add(Problem, "The kernel option vfio-pci.ids gives GPUs to VFIO at boot. DynamicGPU has to start with the GPU on Linux. Remove it.".into());
    }
    for (path, line) in modprobe_lines(root) {
        let words: Vec<&str> = line.split_whitespace().collect();
        if matches!(words[..], ["options", "vfio-pci" | "vfio_pci", ..]) && line.contains("ids=") {
            add(Problem, format!("{path} gives devices to VFIO by model: \"{line}\". Remove that line and rebuild the initramfs."));
        }
        let drivers = roles.map_or(&[][..], |r| r.primary.vendor.native_drivers());
        if let ["blacklist", module] = words[..] {
            if drivers.contains(&module) {
                add(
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
        Some(true) => add(Ok, "The VFIO modules match the running kernel.".into()),
        Some(false) => add(Problem, "The VFIO modules for the running kernel are missing. If the kernel was just updated, restart the computer.".into()),
        None => add(Note, "The running kernel's modules could not be checked.".into()),
    }
    // The same list as the first-launch screen.
    let needed = requirements(roles.map(|r| r.primary.vendor));
    let installed = |name: &str| root.path(&format!("/usr/bin/{name}")).exists();
    let missing: Vec<_> = (needed.iter())
        .filter(|r| matches!(r.need, Need::Install | Need::Manual(_)) && !present(root, r))
        .collect();
    for r in &missing {
        add(
            Problem,
            format!("{} is missing. Install the package {}.", r.name, r.package),
        );
    }
    if missing.is_empty() {
        add(Ok, "Every program DynamicGPU uses is installed.".into());
    }
    let mut for_vms: Vec<&str> = (needed.iter())
        .filter(|r| r.need == VMS && !present(root, r))
        .map(|r| r.package)
        .collect();
    for_vms.dedup();
    if !for_vms.is_empty() {
        add(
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
            add(
                Note,
                "nvidia-persistenced is enabled and may keep the GPU open, which blocks switching."
                    .into(),
            );
        }
    }
    if root.path("/etc/libvirt/hooks/qemu").exists() {
        add(Note, "There is a libvirt hook (/etc/libvirt/hooks/qemu). It must not bind or unbind GPUs itself.".into());
    }
    if let Some(guard) = guard_file(root) {
        let path = root.path(&guard.path);
        let text = fs::read_to_string(&path).ok();
        let runs = path.metadata().is_ok_and(|m| m.mode() & 0o111 != 0);
        match text {
            None => add(Problem, "Nothing stops libvirt from starting a VM before the GPU has moved, which can freeze the computer. Run: sudo dynamicgpu setup install".into()),
            Some(t) if t != guard.text || !runs => add(Problem, format!("{} was changed or cannot run. Run: sudo dynamicgpu setup remove, then setup install", guard.path)),
            Some(_) if !installed("dynamicgpu") => add(Problem, "libvirt can only check VMs if DynamicGPU is installed as a package (/usr/bin/dynamicgpu).".into()),
            Some(_) => add(Ok, "libvirt refuses to start a VM whose GPU has not been moved.".into()),
        }
        add(
            Note,
            "In the VM's definition, set managed='no' for the GPU and its audio device.".into(),
        );
    }

    // Our own files.
    let Some(roles) = roles else {
        add(
            Problem,
            "The GPU roles are not decided. See: dynamicgpu roles".into(),
        );
        return items;
    };
    let Some(account) = account else {
        add(
            Note,
            "The desktop settings were not checked, because the desktop user is unknown.".into(),
        );
        return items;
    };
    let files = match desktop_files(root, roles, account) {
        Result::Ok(files) => files,
        Err(e) => {
            add(Problem, e.to_string());
            return items;
        }
    };
    let state = |f: &OwnFile| fs::read_to_string(root.path(&f.path)).ok();
    let present = files.iter().filter(|f| state(f).is_some()).count();
    let exact = files.iter().all(|f| state(f).as_ref() == Some(&f.text));
    let others = other_desktop_settings(root, account);
    if exact {
        add(Ok, "The desktop is set to use the host GPU.".into());
        if !root.path("/dev/dri/host-card").exists() {
            add(
                Problem,
                "The name /dev/dri/host-card does not exist yet. Restart the computer.".into(),
            );
        }
    } else if present > 0 {
        add(Problem, "DynamicGPU's desktop files are incomplete, changed, or meant for other GPUs. Run: sudo dynamicgpu setup remove, then setup install".into());
    } else if let Some(path) = others.first() {
        add(Ok, format!("The desktop is set up by {path}. switch-to-vm --check tests whether it uses the host GPU."));
    } else {
        add(
            Problem,
            "The desktop is not tied to the host GPU yet. Run: sudo dynamicgpu setup install"
                .into(),
        );
    }
    if load_manifest(state_dir).is_err() {
        add(
            Problem,
            "The record of installed files cannot be read.".into(),
        );
    }
    items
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
        true => desktop_files(root, roles, account)?,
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
    let (egl, vulkan) = match roles.host.vendor {
        Vendor::Intel => ("50_mesa.json", "intel_icd"),
        Vendor::Amd => ("50_mesa.json", "radeon_icd"),
        Vendor::Nvidia => ("10_nvidia.json", "nvidia_icd"),
        Vendor::Other => return Err(Error::Message("The host GPU is not supported.".into())),
    };
    let egl = format!("/usr/share/glvnd/egl_vendor.d/{egl}");
    if !root.path(&egl).exists() {
        return Err(Error::Message(format!(
            "{egl} is missing. Install the host GPU's OpenGL driver first."
        )));
    }
    let icd_dir = "/usr/share/vulkan/icd.d";
    let icd = [format!("{vulkan}.json"), format!("{vulkan}.x86_64.json")]
        .into_iter()
        .map(|n| format!("{icd_dir}/{n}"))
        .find(|p| root.path(p).exists());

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

/// Write the planned files. Call only after the user has agreed to them.
pub fn install(
    root: &SystemRoot,
    roles: Roles<'_>,
    account: &Account,
    state_dir: &Path,
) -> Result<Vec<String>> {
    if !is_arch(root) {
        return Err(Error::Message(
            "Only Arch-based systems are supported.".into(),
        ));
    }
    if account.uid == 0 {
        return Err(Error::Message(
            "Run this with sudo from the account that uses the desktop.".into(),
        ));
    }
    if load_manifest(state_dir)?.is_some() {
        return Err(Error::Message(
            "DynamicGPU's files are already installed. Remove them first: sudo dynamicgpu setup remove".into(),
        ));
    }
    let files = plan(root, roles, account)?;
    if files.is_empty() {
        return Err(Error::Message(format!(
            "Nothing to install: {} already chooses the desktop's GPU.",
            other_desktop_settings(root, account).join(", ")
        )));
    }
    for f in &files {
        if root.path(&f.path).symlink_metadata().is_ok() {
            return Err(Error::Message(format!(
                "{} already exists and was not written by DynamicGPU. Nothing was changed.",
                f.path
            )));
        }
    }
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
    let _lock = StateStore::new(state_dir).lock()?;
    if load_manifest(state_dir)?.is_some() {
        return Err(Error::Message("Another installation was faster.".into()));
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
    undo(root, state_dir)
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
