//! What DynamicGPU needs from the system, and the first-launch setup screen.
//!
//! Checking only looks for files, so it is cheap enough for every launch.
//! Packages are installed only after the user types "yes", through pacman, and
//! never GPU drivers, kernel options, the initramfs, services or VMs.

use std::io::{self, BufRead, Write};

use crate::discovery::{sysfs, SystemRoot};
use crate::hardware::{Inventory, Vendor};
use crate::selection::iommu_advice;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Need {
    /// Required, and safe for DynamicGPU to install.
    Install,
    /// Required, but part of the system, the desktop or a GPU driver.
    Manual(&'static str),
    /// Only for the feature named here.
    Optional(&'static str),
    /// Required only by the operation named here, which refuses without it.
    /// Not part of the first launch.
    Operation(&'static str),
    /// Makes the diagnostic named here more complete. Never required.
    Diagnostic(&'static str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Requirement {
    /// The file that proves it is installed.
    pub path: &'static str,
    pub name: &'static str,
    pub package: &'static str,
    pub why: &'static str,
    pub need: Need,
}

const SYSTEMD: Need =
    Need::Manual("systemd must be the init system, as on every Arch-based system.");
const PLASMA: Need = Need::Manual("DynamicGPU needs KDE Plasma on Wayland.");
const NVIDIA: Need = Need::Manual(
    "It is part of the NVIDIA driver. Install the driver as your distribution describes; on Arch Linux that is nvidia-open for the linux kernel, or nvidia-open-dkms for other kernels.",
);
pub const VMS: Need = Need::Optional("virtual machines");
/// The hidden `reset` diagnostics, written for the reference laptop only.
const RESET: &str = "the reset diagnostics (reference laptop only)";

const fn req(
    path: &'static str,
    name: &'static str,
    package: &'static str,
    why: &'static str,
    need: Need,
) -> Requirement {
    Requirement {
        path,
        name,
        package,
        why,
        need,
    }
}

/// Every runtime requirement: the one list that `setup`, the first launch,
/// the `reset` diagnostics, the PKGBUILD and INSTALL.md follow (tests compare
/// them). Build tools are the launcher's and the PKGBUILD's business.
pub const ALL: [Requirement; 24] = [
    req(
        "/usr/bin/modprobe",
        "modprobe",
        "kmod",
        "loads the VFIO driver",
        Need::Install,
    ),
    req(
        "/usr/bin/sudo",
        "sudo",
        "sudo",
        "asks the desktop questions as the desktop user",
        Need::Install,
    ),
    req(
        "/usr/bin/qdbus6",
        "qdbus6",
        "qt6-tools",
        "asks KWin which GPU draws the screens",
        Need::Install,
    ),
    req(
        "/usr/bin/wayland-info",
        "wayland-info",
        "wayland-utils",
        "confirms that the desktop still works",
        Need::Install,
    ),
    req(
        "/usr/bin/wpctl",
        "wpctl",
        "wireplumber",
        "checks that sound survives a switch",
        Need::Install,
    ),
    req(
        "/usr/bin/pw-reserve",
        "pw-reserve",
        "pipewire",
        "asks the sound server to let go of the GPU's audio",
        Need::Install,
    ),
    req(
        "/usr/bin/timeout",
        "timeout",
        "coreutils",
        "ends the reservation of the GPU's audio in every case",
        Need::Install,
    ),
    req(
        "/usr/bin/udevadm",
        "udevadm",
        "systemd",
        "gives the host GPU its fixed name",
        SYSTEMD,
    ),
    req(
        "/usr/bin/busctl",
        "busctl",
        "systemd",
        "blocks sleep while the GPU is away",
        SYSTEMD,
    ),
    req(
        "/usr/bin/systemctl",
        "systemctl",
        "systemd",
        "notices a sleep that has begun",
        SYSTEMD,
    ),
    req(
        "/usr/bin/systemd-inhibit",
        "systemd-inhibit",
        "systemd",
        "keeps the computer on during a switch",
        SYSTEMD,
    ),
    req(
        "/usr/bin/journalctl",
        "journalctl",
        "systemd",
        "reads kernel messages after each step",
        SYSTEMD,
    ),
    req(
        "/usr/bin/loginctl",
        "loginctl",
        "systemd",
        "finds the desktop session",
        SYSTEMD,
    ),
    req(
        "/usr/bin/kwin_wayland",
        "kwin_wayland",
        "kwin",
        "the desktop that stays on the host GPU",
        PLASMA,
    ),
    req(
        "/usr/bin/plasmashell",
        "plasmashell",
        "plasma-workspace",
        "the desktop session that has to survive a switch",
        PLASMA,
    ),
    req(
        "/usr/bin/nvidia-smi",
        "nvidia-smi",
        "nvidia-utils",
        "asks the NVIDIA driver whether the GPU is free",
        NVIDIA,
    ),
    req(
        "/usr/bin/nvidia-modprobe",
        "nvidia-modprobe",
        "nvidia-utils",
        "prepares the NVIDIA driver on return",
        NVIDIA,
    ),
    req(
        "/usr/bin/virsh",
        "virsh",
        "libvirt",
        "manages VMs, and lets libvirt check a VM before it starts",
        VMS,
    ),
    req(
        "/usr/bin/qemu-system-x86_64",
        "qemu-system-x86_64",
        "qemu-desktop",
        "runs VMs",
        VMS,
    ),
    req(
        "/usr/share/edk2/x64/OVMF_CODE.4m.fd",
        "OVMF",
        "edk2-ovmf",
        "UEFI firmware for VMs",
        VMS,
    ),
    req(
        "/usr/share/hwdata/pci.ids",
        "pci.ids",
        "hwdata",
        "shows GPU model names",
        Need::Optional("GPU names"),
    ),
    req(
        "/usr/bin/pgrep",
        "pgrep",
        "procps-ng",
        "looks for QEMU processes before a reset test",
        Need::Operation(RESET),
    ),
    req(
        "/usr/bin/fuser",
        "fuser",
        "psmisc",
        "lists processes that hold the GPU open",
        Need::Diagnostic(RESET),
    ),
    req(
        "/usr/bin/dmesg",
        "dmesg",
        "util-linux",
        "reads kernel messages when journalctl cannot",
        Need::Diagnostic(RESET),
    ),
];

/// One entry of [`ALL`], by name.
pub fn find(name: &str) -> Option<Requirement> {
    ALL.into_iter().find(|r| r.name == name)
}

/// "pgrep (package procps-ng) is missing: looks for QEMU processes ..."
pub fn missing_text(r: &Requirement) -> String {
    format!(
        "{} (package {}) is missing: it {}",
        r.name, r.package, r.why
    )
}

/// What this computer needs. NVIDIA's tools only matter for an NVIDIA primary GPU.
pub fn requirements(primary: Option<Vendor>) -> Vec<Requirement> {
    let nvidia = primary == Some(Vendor::Nvidia);
    ALL.into_iter()
        .filter(|r| nvidia || r.package != "nvidia-utils")
        .collect()
}

pub fn present(root: &SystemRoot, r: &Requirement) -> bool {
    root.path(r.path).exists()
}

/// pacman's package lists (`sync/*.db` in pacman's database folder).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lists {
    /// There are none, so pacman cannot find any package.
    Missing,
    /// Last updated this many days ago: mirrors may no longer have the
    /// versions they name.
    Old(u64),
    Recent,
    /// They could not be looked at, for this reason. Not the same as missing:
    /// installing is still offered, and pacman reports problems itself.
    Unknown(String),
}

/// Lists older than this are mentioned before installing.
const OLD_DAYS: u64 = 7;
/// The only fix DynamicGPU suggests for old lists. It never runs it: a full
/// upgrade is the user's decision, and updating the lists alone (-Sy) can
/// leave a partly upgraded system.
pub const UPGRADE: &str = "sudo pacman -Syu";

/// pacman's settings, where pacman reads them unless told otherwise.
pub const PACMAN_CONF: &str = "/etc/pacman.conf";
/// pacman's database folder when pacman.conf sets neither DBPath nor RootDir.
pub const DEFAULT_DB: &str = "/var/lib/pacman/";

/// pacman's database folder, from pacman.conf, read the way pacman's own
/// parser reads it (src/common/ini.c and src/pacman/conf.c), without running
/// pacman:
/// - A line is a comment only if it starts with `#`; there are no comments
///   after a setting. Spaces around names and values do not count.
/// - `[name]` starts a section. Only `[options]` counts, and the first
///   DBPath or RootDir wins. `DBPath` without `=` is ignored, as by pacman.
/// - `Include` works anywhere, shares the current section with the included
///   file, and fails if nothing can be read, as in pacman. `*` and `?` in the
///   file name are followed; other patterns are not guessed at.
/// - Without DBPath it is `var/lib/pacman/` under RootDir, or else
///   /var/lib/pacman/.
///
/// `Err` says why it cannot be known: a pacman.conf pacman would refuse, or
/// a relative path, which would depend on where pacman is started.
pub fn pacman_db(root: &SystemRoot) -> Result<String, String> {
    let conf = root.path(PACMAN_CONF);
    let mut options = Vec::new();
    read_conf(root, &conf, &mut None, 0, &mut options)?;
    let first = |key: &str| {
        options
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.clone())
    };
    let db = match (first("DBPath"), first("RootDir")) {
        (Some(db), _) => db,
        (None, Some(rootdir)) => format!("{}/var/lib/pacman/", rootdir.trim_end_matches('/')),
        (None, None) => DEFAULT_DB.into(),
    };
    if !db.starts_with('/') {
        return Err(format!(
            "pacman.conf sets the database folder to \"{db}\", a relative path, so it depends on where pacman is started"
        ));
    }
    Ok(db)
}

/// Reads one file of pacman.conf; `section` is shared with included files.
fn read_conf(
    root: &SystemRoot,
    file: &std::path::Path,
    section: &mut Option<String>,
    depth: usize,
    out: &mut Vec<(String, String)>,
) -> Result<(), String> {
    let shown = file.display();
    let text = std::fs::read_to_string(file).map_err(|e| format!("{shown} cannot be read: {e}"))?;
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        let at = || format!("{shown}, line {}", n + 1);
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.len() >= 2 && line.starts_with('[') && line.ends_with(']') {
            *section = Some(line[1..line.len() - 1].to_string());
            continue;
        }
        let (key, value) = match line.split_once('=') {
            Some((k, v)) => (k.trim(), Some(v.trim())),
            None => (line, None),
        };
        if key == "Include" {
            let Some(pattern) = value else {
                return Err(format!("{}: Include needs a value", at()));
            };
            if depth >= 10 {
                return Err("pacman.conf includes files too deeply".into());
            }
            for path in matching(root, pattern).map_err(|why| format!("{}: {why}", at()))? {
                read_conf(root, &path, section, depth + 1, out)?;
            }
            continue;
        }
        let Some(current) = section.as_deref() else {
            return Err(format!("{}: a setting outside any section", at()));
        };
        if current != "options" || !matches!(key, "DBPath" | "RootDir") {
            continue;
        }
        match value {
            None => {}
            Some("") => return Err(format!("{}: {key} has no value", at())),
            Some(value) => out.push((key.to_string(), value.to_string())),
        }
    }
    Ok(())
}

/// The files an Include names, sorted, like glob(3) with GLOB_NOCHECK: a
/// pattern that matches nothing names itself, and so cannot be read.
fn matching(root: &SystemRoot, pattern: &str) -> Result<Vec<std::path::PathBuf>, String> {
    let (dir, name) = pattern.rsplit_once('/').unwrap_or(("", pattern));
    if !pattern.starts_with('/') {
        return Err(format!("Include {pattern} is a relative path"));
    }
    if dir.contains(['*', '?', '[']) || name.contains('[') {
        return Err(format!(
            "Include {pattern} uses a pattern DynamicGPU does not follow"
        ));
    }
    let unreadable = || format!("{pattern} cannot be read");
    if !name.contains(['*', '?']) {
        let path = root.path(pattern);
        return if path.is_file() {
            Ok(vec![path])
        } else {
            Err(unreadable())
        };
    }
    fn fits(name: &[u8], pattern: &[u8]) -> bool {
        match (pattern.first(), name.first()) {
            (None, None) => true,
            (Some(b'*'), _) => {
                fits(name, &pattern[1..]) || (!name.is_empty() && fits(&name[1..], pattern))
            }
            (Some(b'?'), Some(_)) => fits(&name[1..], &pattern[1..]),
            (Some(p), Some(c)) if p == c => fits(&name[1..], &pattern[1..]),
            _ => false,
        }
    }
    let mut files: Vec<_> = std::fs::read_dir(root.path(dir))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .filter(|e| fits(e.file_name().to_string_lossy().as_bytes(), name.as_bytes()))
        .map(|e| e.path())
        .collect();
    if files.is_empty() {
        return Err(unreadable());
    }
    files.sort();
    // pacman reads a matching folder as an empty file.
    files.retain(|p| p.is_file());
    Ok(files)
}

fn join(db: &str, name: &str) -> String {
    format!("{}/{name}", db.trim_end_matches('/'))
}

fn lists(root: &SystemRoot, db: &Result<String, String>) -> Lists {
    let db = match db {
        Ok(db) => db,
        Err(why) => return Lists::Unknown(why.clone()),
    };
    match std::fs::metadata(root.path(db)) {
        Ok(m) if m.is_dir() => {}
        Ok(_) => return Lists::Unknown(format!("pacman's database {db} is not a folder")),
        Err(e) => return Lists::Unknown(format!("pacman's database {db} cannot be reached: {e}")),
    }
    let sync = join(db, "sync");
    let entries = match std::fs::read_dir(root.path(&sync)) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Lists::Missing,
        Err(e) => return Lists::Unknown(format!("{sync} cannot be read: {e}")),
    };
    let newest = entries
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".db"))
        .filter_map(|e| e.metadata().ok()?.modified().ok())
        .max();
    match newest {
        None => Lists::Missing,
        Some(time) => {
            let days = time.elapsed().map_or(0, |d| d.as_secs() / 86_400);
            if days > OLD_DAYS {
                Lists::Old(days)
            } else {
                Lists::Recent
            }
        }
    }
}

/// What usually went wrong, from pacman's error output. Each line ends with
/// what to do by hand; DynamicGPU does none of it itself.
pub fn explain(errors: &str) -> Vec<String> {
    let has = |words: &[&str]| words.iter().any(|w| errors.contains(w));
    let mut why = Vec::new();
    if has(&["target not found", "database file for"]) {
        why.push(format!("pacman does not know a package. Its package lists are probably outdated or missing. Update the system, then try again: {UPGRADE}"));
    }
    if has(&["failed retrieving file", "error 404", "returned error: 404"]) {
        why.push(format!("A download failed. Usually the package lists are outdated, so the mirrors no longer have those versions: {UPGRADE}. Otherwise check the internet connection and /etc/pacman.d/mirrorlist."));
    } else if has(&[
        "Could not resolve host",
        "could not resolve host",
        "Connection timed out",
    ]) {
        why.push("pacman could not reach the mirrors. Check the internet connection.".into());
    }
    if has(&["unable to lock database"]) {
        why.push("Another pacman is running. Wait for it to finish. If none is running, an interrupted one left the lock file pacman named above behind; only then remove it.".into());
    }
    if has(&[
        "signature from",
        "PGP signature",
        "unknown trust",
        "keyring",
    ]) {
        why.push("The package signing keys are outdated. On Arch Linux: sudo pacman -Sy archlinux-keyring && sudo pacman -Su. Arch-based distributions may have their own keyring package too.".into());
    }
    if has(&["conflicting files", "exists in filesystem"]) {
        why.push("Files from elsewhere are in the way. pacman listed them above; decide by hand what to do with them.".into());
    } else if has(&[
        "are in conflict",
        "unresolvable package conflicts",
        "could not satisfy dependencies",
    ]) {
        why.push("A package conflicts with an installed one. pacman named them above; decide by hand which to keep.".into());
    }
    if has(&["not enough free disk space"]) {
        why.push("There is not enough free disk space.".into());
    }
    if has(&[
        "a password is required",
        "incorrect password",
        "is not in the sudoers file",
        "not allowed to execute",
        "you cannot perform this operation unless you are root",
    ]) {
        why.push("Permission was denied. Run the command below as root, or ask the computer's administrator.".into());
    }
    why
}

#[derive(Debug, Clone)]
pub struct Check {
    /// PRETTY_NAME from os-release, or "unknown".
    pub distribution: String,
    pub arch: bool,
    pub pacman: bool,
    /// pacman's database folder, if pacman.conf could be read.
    pub db: Option<String>,
    pub lists: Lists,
    /// pacman's lock file exists: another pacman runs, or one was interrupted.
    pub locked: bool,
    /// Required, and DynamicGPU may install them.
    pub missing: Vec<Requirement>,
    /// Required, but only the user can set them up.
    pub manual: Vec<String>,
    pub optional: Vec<Requirement>,
}

impl Check {
    pub fn packages(&self) -> Vec<&'static str> {
        let mut packages: Vec<_> = self.missing.iter().map(|r| r.package).collect();
        packages.dedup();
        packages
    }
}

pub fn check(root: &SystemRoot, inventory: Option<&Inventory>, primary: Option<Vendor>) -> Check {
    let release = sysfs::read_optional(root.path("/etc/os-release")).unwrap_or_default();
    let field = |key: &str| {
        release.lines().find_map(|l| {
            Some(
                l.strip_prefix(key)?
                    .strip_prefix('=')?
                    .trim_matches('"')
                    .to_string(),
            )
        })
    };
    let arch = [field("ID"), field("ID_LIKE")]
        .iter()
        .flatten()
        .any(|v| v.split_whitespace().any(|w| w == "arch"));
    let db = pacman_db(root);
    let mut check = Check {
        distribution: field("PRETTY_NAME")
            .or(field("ID"))
            .unwrap_or("unknown".into()),
        arch,
        pacman: root.path("/usr/bin/pacman").exists(),
        lists: lists(root, &db),
        locked: (db.as_ref()).is_ok_and(|db| root.path(&join(db, "db.lck")).exists()),
        db: db.ok(),
        missing: Vec::new(),
        manual: Vec::new(),
        optional: Vec::new(),
    };
    for r in requirements(primary)
        .into_iter()
        .filter(|r| !present(root, r))
    {
        match r.need {
            Need::Install => check.missing.push(r),
            Need::Manual(how) => {
                let line = format!("{} ({}) is missing: {}. {how}", r.name, r.package, r.why);
                if !check
                    .manual
                    .iter()
                    .any(|m| m.ends_with(how) && r.package == "systemd")
                {
                    check.manual.push(line);
                }
            }
            Need::Optional(_) => check.optional.push(r),
            // Asked for by the operations that use them, not at launch.
            Need::Operation(_) | Need::Diagnostic(_) => {}
        }
    }
    // Parts of the system that no package can add.
    if !root.path("/run/systemd/system").is_dir() {
        check
            .manual
            .push("systemd is not running as the init system.".into());
    }
    if let Some(inventory) = inventory {
        if !inventory.iommu.active {
            check.manual.push(iommu_advice(inventory.cpu.vendor));
        }
        if crate::setup::vfio_available(root, inventory) == Some(false) {
            check.manual.push("The VFIO modules for the running kernel are missing. If the kernel was just updated, restart the computer.".into());
        }
    }
    check
}

// ---------------------------------------------------------------- setup screen

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Privilege {
    Root,
    Sudo,
    /// Neither root nor sudo: packages cannot be installed from here.
    None,
}

/// Why pacman did not finish.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failed {
    /// "pacman ended with exit status: 1."
    pub reason: String,
    /// What pacman wrote to its error output, to find the cause.
    pub errors: String,
}

/// Installs packages. The live version runs pacman; tests pretend.
pub trait Installer {
    fn privilege(&self) -> Privilege;
    /// Runs pacman in the terminal, so that it can show and ask for itself.
    fn install(&mut self, packages: &[&str]) -> Result<(), Failed>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    OpenMenu,
    Exit,
}

pub struct Setup<'a> {
    pub root: &'a SystemRoot,
    pub inventory: Option<&'a Inventory>,
    pub primary: Option<Vendor>,
    pub installer: &'a mut dyn Installer,
    pub input: &'a mut dyn BufRead,
    pub out: &'a mut dyn Write,
}

impl Setup<'_> {
    pub fn run(&mut self) -> io::Result<Next> {
        let mut notice = None;
        loop {
            let now = check(self.root, self.inventory, self.primary);
            if !now.arch {
                writeln!(self.out, "DynamicGPU - Initial Setup\n")?;
                writeln!(
                    self.out,
                    "This is {}. DynamicGPU supports only Arch-based distributions.",
                    now.distribution
                )?;
                writeln!(self.out, "Nothing was changed.")?;
                return Ok(Next::Exit);
            }
            if now.missing.is_empty() {
                if !now.manual.is_empty() {
                    writeln!(self.out, "DynamicGPU - Before you switch\n")?;
                    self.manual(&now)?;
                    writeln!(
                        self.out,
                        "\nThe menu works, but switching will be refused until these are fixed."
                    )?;
                    if !self.pause("open DynamicGPU")? {
                        return Ok(Next::Exit);
                    }
                }
                return Ok(Next::OpenMenu);
            }
            self.screen(&now)?;
            if let Some(text) = notice.take() {
                writeln!(self.out, "\n{text}")?;
            }
            write!(self.out, "\nSelection: ")?;
            self.out.flush()?;
            let Some(choice) = self.line()? else {
                return writeln!(self.out).map(|()| Next::Exit);
            };
            writeln!(self.out)?;
            match choice.as_str() {
                "1" => {
                    if !self.install(&now)? {
                        return Ok(Next::Exit);
                    }
                }
                "2" => {
                    self.commands(&now)?;
                    if !self.pause("return")? {
                        return Ok(Next::Exit);
                    }
                }
                "3" => return Ok(Next::Exit),
                _ => notice = Some("Please type 1, 2 or 3."),
            }
        }
    }

    fn screen(&mut self, now: &Check) -> io::Result<()> {
        writeln!(self.out, "DynamicGPU - Initial Setup\n")?;
        writeln!(
            self.out,
            "Some required dependencies are missing.\n\nMissing:"
        )?;
        for r in &now.missing {
            writeln!(
                self.out,
                "  [x] {} (package {}): {}",
                r.name, r.package, r.why
            )?;
        }
        if !now.manual.is_empty() {
            writeln!(self.out)?;
            self.manual(now)?;
        }
        self.optional(now)?;
        writeln!(self.out, "\nWould you like DynamicGPU to install them?\n")?;
        let install = match self.cannot_install(now) {
            None => "1. Install missing dependencies".to_string(),
            Some(why) => format!("1. Install missing dependencies (not possible: {why})"),
        };
        writeln!(
            self.out,
            "{install}\n2. Show installation commands\n3. Exit"
        )
    }

    fn manual(&mut self, now: &Check) -> io::Result<()> {
        writeln!(
            self.out,
            "Needs manual setup (DynamicGPU will not change this):"
        )?;
        for line in &now.manual {
            writeln!(self.out, "  [x] {line}")?;
        }
        Ok(())
    }

    fn optional(&mut self, now: &Check) -> io::Result<()> {
        if now.optional.is_empty() {
            return Ok(());
        }
        writeln!(self.out, "\nOptional, not installed (not needed to start):")?;
        for r in &now.optional {
            if let Need::Optional(feature) = r.need {
                writeln!(
                    self.out,
                    "  [ ] {} (package {}): for {feature}",
                    r.name, r.package
                )?;
            }
        }
        Ok(())
    }

    fn cannot_install(&self, now: &Check) -> Option<&'static str> {
        if !now.pacman {
            return Some("pacman was not found");
        }
        if now.lists == Lists::Missing {
            return Some("pacman has no package lists yet");
        }
        if now.locked {
            return Some("another pacman is running");
        }
        match self.installer.privilege() {
            Privilege::None => Some("this needs root, and sudo is missing"),
            _ => None,
        }
    }

    fn command(&self, packages: &[&str]) -> String {
        let pacman = format!("pacman -S --needed {}", packages.join(" "));
        match self.installer.privilege() {
            Privilege::Root => pacman,
            Privilege::Sudo => format!("sudo {pacman}"),
            Privilege::None => format!("su -c '{pacman}'"),
        }
    }

    fn commands(&mut self, now: &Check) -> io::Result<()> {
        writeln!(
            self.out,
            "To install what is missing, run:\n  {}",
            self.command(&now.packages())
        )?;
        let optional: Vec<&str> = now.optional.iter().map(|r| r.package).collect();
        if !optional.is_empty() {
            writeln!(
                self.out,
                "\nOptional, only if you want those features:\n  {}",
                self.command(&optional)
            )?;
        }
        self.pacman_state(now)?;
        if !now.manual.is_empty() {
            writeln!(
                self.out,
                "\nThe items under \"Needs manual setup\" are not packages DynamicGPU installs."
            )?;
        }
        Ok(())
    }

    /// What has to happen before pacman can install anything.
    fn pacman_state(&mut self, now: &Check) -> io::Result<()> {
        match &now.lists {
            Lists::Missing if now.pacman => writeln!(
                self.out,
                "\npacman has no package lists, so it cannot find any package. Update the system first: {UPGRADE}"
            )?,
            Lists::Old(days) => writeln!(
                self.out,
                "\npacman's package lists were last updated {days} days ago. If installing fails, update the system first: {UPGRADE}"
            )?,
            Lists::Unknown(why) if now.pacman => writeln!(
                self.out,
                "\nCould not check pacman's package lists: {why}. pacman reports problems itself."
            )?,
            _ => {}
        }
        if let (true, Some(db)) = (now.locked, &now.db) {
            let lock = join(db, "db.lck");
            writeln!(
                self.out,
                "\nAnother pacman is running ({lock} exists). Wait for it to finish. If none is running, an interrupted one left the file behind; only then remove it: sudo rm {lock}"
            )?;
        }
        Ok(())
    }

    /// `false` if the input ended.
    fn install(&mut self, now: &Check) -> io::Result<bool> {
        if let Some(why) = self.cannot_install(now) {
            writeln!(self.out, "Cannot install from here: {why}.")?;
            self.commands(now)?;
            return self.pause("return");
        }
        let packages = now.packages();
        writeln!(self.out, "These packages will be installed with pacman:")?;
        for package in &packages {
            let why: Vec<&str> = now
                .missing
                .iter()
                .filter(|r| r.package == *package)
                .map(|r| r.why)
                .collect();
            writeln!(self.out, "  {package}: {}", why.join("; "))?;
        }
        writeln!(self.out, "\nCommand: {}", self.command(&packages))?;
        writeln!(
            self.out,
            "Nothing else is installed or changed. pacman shows its own summary first."
        )?;
        self.pacman_state(now)?;
        write!(self.out, "Type \"yes\" to continue: ")?;
        self.out.flush()?;
        if self.line()?.as_deref() != Some("yes") {
            writeln!(self.out, "Cancelled. Nothing was installed.")?;
            return self.pause("return");
        }
        self.out.flush()?;
        let result = self.installer.install(&packages);
        let mut explained = false;
        if let Err(failed) = &result {
            writeln!(self.out, "\nThe installation failed: {}", failed.reason)?;
            for why in explain(&failed.errors) {
                writeln!(self.out, "  - {why}")?;
                explained = true;
            }
        }

        // Do not trust pacman's answer: look again.
        writeln!(self.out, "\nChecking again:")?;
        let after = check(self.root, self.inventory, self.primary);
        for r in &now.missing {
            let mark = if present(self.root, r) { "ok" } else { "x " };
            writeln!(self.out, "  [{mark}] {} ({})", r.name, r.package)?;
        }
        if after.missing.is_empty() {
            writeln!(self.out, "\nEverything required is installed.")?;
            return self.pause("continue");
        }
        writeln!(
            self.out,
            "\nStill missing. To install by hand, run:\n  {}",
            self.command(&after.packages())
        )?;
        if !explained {
            writeln!(
                self.out,
                "If pacman cannot find a package, update the system first: {UPGRADE}"
            )?;
        }
        self.pause("return")
    }

    /// `false` if the input ended.
    fn pause(&mut self, what: &str) -> io::Result<bool> {
        write!(self.out, "\nPress Enter to {what}.")?;
        self.out.flush()?;
        let more = self.line()?.is_some();
        writeln!(self.out)?;
        Ok(more)
    }

    fn line(&mut self) -> io::Result<Option<String>> {
        let mut line = String::new();
        match self.input.read_line(&mut line)? {
            0 => Ok(None),
            _ => Ok(Some(line.trim().to_string())),
        }
    }
}
