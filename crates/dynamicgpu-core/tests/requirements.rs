//! The first-launch setup screen, on fake system folders with a fake pacman.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use dynamicgpu_core::discovery::SystemRoot;
use dynamicgpu_core::hardware::Vendor;
use dynamicgpu_core::requirements::{
    check, explain, pacman_db, requirements, Failed, Installer, Lists, Need, Next, Privilege,
    Setup, ALL,
};

/// The parts of Arch's own pacman.conf that matter here.
const ARCH_CONF: &str = "#\n# /etc/pacman.conf\n#\n[options]\n#RootDir     = /\n#DBPath      = /var/lib/pacman/\nHoldPkg     = pacman glibc\nArchitecture = auto\nCheckSpace\n\n[core]\nInclude = /etc/pacman.d/mirrorlist\n\n[extra]\nInclude = /etc/pacman.d/mirrorlist\n";

struct System {
    dir: PathBuf,
    root: SystemRoot,
}

impl Drop for System {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

impl System {
    /// An Arch-based system with every requirement, optional ones included.
    fn complete() -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let n = COUNT.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("dynamicgpu-req-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let system = Self {
            root: SystemRoot::simulated(&dir).unwrap(),
            dir,
        };
        system.put("/etc/os-release", "NAME=\"EndeavourOS\"\nPRETTY_NAME=\"EndeavourOS\"\nID=\"endeavouros\"\nID_LIKE=\"arch\"\n");
        system.put("/usr/bin/pacman", "");
        system.put("/etc/pacman.conf", ARCH_CONF);
        system.put(
            "/etc/pacman.d/mirrorlist",
            "Server = https://mirror/$repo/os/$arch\n",
        );
        system.put("/var/lib/pacman/sync/core.db", "");
        system.put("/var/lib/pacman/sync/extra.db", "");
        system.put("/run/systemd/system/.keep", "");
        for r in requirements(Some(Vendor::Nvidia)) {
            system.put(r.path, "");
        }
        system
    }

    fn put(&self, path: &str, text: &str) {
        let path = self.root.path(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn remove(&self, path: &str) {
        fs::remove_file(self.root.path(path)).unwrap();
    }

    /// Makes pacman's package lists this many days old.
    fn lists_age(&self, days: u64) {
        let when = std::time::SystemTime::now() - std::time::Duration::from_secs(days * 86_400);
        for db in ["core.db", "extra.db"] {
            let path = self.root.path(&format!("/var/lib/pacman/sync/{db}"));
            fs::File::options()
                .write(true)
                .open(path)
                .unwrap()
                .set_modified(when)
                .unwrap();
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Result {
    Works,
    /// Only the first package arrives.
    Partly,
    /// Nothing arrives, and pacman writes this to its error output.
    Fails(&'static str),
}

const DENIED: Result = Result::Fails("sudo: a password is required\n");

struct Pacman<'a> {
    system: &'a System,
    privilege: Privilege,
    result: Result,
    calls: Vec<Vec<String>>,
}

impl Installer for Pacman<'_> {
    fn privilege(&self) -> Privilege {
        self.privilege
    }
    fn install(&mut self, packages: &[&str]) -> std::result::Result<(), Failed> {
        self.calls
            .push(packages.iter().map(|p| p.to_string()).collect());
        let failed = |errors: &str| Failed {
            reason: "pacman ended with exit status: 1.".into(),
            errors: errors.into(),
        };
        let arrive = match self.result {
            Result::Works => packages.len(),
            Result::Partly => 1,
            Result::Fails(errors) => return Err(failed(errors)),
        };
        for package in &packages[..arrive] {
            for r in requirements(Some(Vendor::Nvidia))
                .iter()
                .filter(|r| r.package == *package)
            {
                self.system.put(r.path, "");
            }
        }
        if arrive < packages.len() {
            return Err(failed(
                "error: failed to commit transaction (conflicting files)\n",
            ));
        }
        Ok(())
    }
}

fn pacman(system: &System) -> Pacman<'_> {
    Pacman {
        system,
        privilege: Privilege::Sudo,
        result: Result::Works,
        calls: Vec::new(),
    }
}

fn run(
    system: &System,
    installer: &mut Pacman<'_>,
    primary: Vendor,
    input: &str,
) -> (Next, String) {
    let mut out = Vec::new();
    let next = Setup {
        root: &system.root,
        inventory: None,
        primary: Some(primary),
        installer,
        input: &mut input.as_bytes(),
        out: &mut out,
    }
    .run()
    .unwrap();
    (next, String::from_utf8(out).unwrap())
}

#[test]
fn nothing_is_shown_when_everything_is_there() {
    let system = System::complete();
    let mut p = pacman(&system);
    for _ in 0..3 {
        assert_eq!(
            run(&system, &mut p, Vendor::Nvidia, ""),
            (Next::OpenMenu, String::new())
        );
    }
    assert!(p.calls.is_empty());
}

#[test]
fn missing_requirements_are_named_from_detection() {
    let system = System::complete();
    system.remove("/usr/bin/wpctl");
    let mut p = pacman(&system);
    let (next, out) = run(&system, &mut p, Vendor::Amd, "3\n");
    assert_eq!(next, Next::Exit);
    assert!(
        out.starts_with("DynamicGPU - Initial Setup\n\nSome required dependencies are missing."),
        "{out}"
    );
    assert!(
        out.contains("  [x] wpctl (package wireplumber): checks that sound survives a switch"),
        "{out}"
    );
    assert!(out.contains("1. Install missing dependencies\n2. Show installation commands\n3. Exit\n\nSelection: "), "{out}");
    assert_eq!(out.matches("[x]").count(), 1, "{out}");

    system.remove("/usr/bin/qdbus6");
    system.remove("/usr/bin/sudo");
    let (_, out) = run(&system, &mut p, Vendor::Amd, "2\n\n3\n");
    assert_eq!(out.matches("[x]").count() / 2, 3, "{out}");
    assert!(
        out.contains("sudo pacman -S --needed sudo qt6-tools wireplumber"),
        "{out}"
    );
    assert!(p.calls.is_empty());
}

#[test]
fn installing_verifies_every_package_and_opens_the_menu() {
    let system = System::complete();
    for path in [
        "/usr/bin/wpctl",
        "/usr/bin/wayland-info",
        "/usr/bin/modprobe",
    ] {
        system.remove(path);
    }
    let mut p = pacman(&system);
    let (next, out) = run(&system, &mut p, Vendor::Intel, "1\nyes\n\n");
    assert_eq!(next, Next::OpenMenu, "{out}");
    assert_eq!(p.calls, [vec!["kmod", "wayland-utils", "wireplumber"]]);
    assert!(
        out.contains("  wireplumber: checks that sound survives a switch"),
        "{out}"
    );
    assert!(out.contains("Command: sudo pacman -S --needed kmod wayland-utils wireplumber"));
    for name in [
        "modprobe (kmod)",
        "wayland-info (wayland-utils)",
        "wpctl (wireplumber)",
    ] {
        assert!(out.contains(&format!("[ok] {name}")), "{name} {out}");
    }
    assert!(out.contains("Everything required is installed."));
    // The next launch is quiet again.
    assert_eq!(run(&system, &mut p, Vendor::Intel, "").1, "");
    assert_eq!(p.calls.len(), 1);
}

#[test]
fn declining_installs_nothing() {
    let system = System::complete();
    system.remove("/usr/bin/wpctl");
    let mut p = pacman(&system);
    for answer in ["no\n\n3\n", "\n\n3\n", "YES\n\n3\n", ""] {
        let (next, out) = run(&system, &mut p, Vendor::Nvidia, &format!("1\n{answer}"));
        assert_eq!(next, Next::Exit);
        if !answer.is_empty() {
            assert!(out.contains("Cancelled. Nothing was installed."), "{out}");
        }
    }
    assert!(p.calls.is_empty());
    assert!(!system.root.path("/usr/bin/wpctl").exists());
}

#[test]
fn failed_partial_and_denied_installations_are_reported() {
    for result in [Result::Fails(""), Result::Partly, DENIED] {
        let system = System::complete();
        system.remove("/usr/bin/wpctl");
        system.remove("/usr/bin/qdbus6");
        let mut p = pacman(&system);
        p.result = result;
        let (next, out) = run(&system, &mut p, Vendor::Nvidia, "1\nyes\n\n3\n");
        assert_eq!(next, Next::Exit);
        assert!(out.contains("The installation failed:"), "{out}");
        assert!(out.contains("[x ] wpctl (wireplumber)"), "{out}");
        let left = if result == Result::Partly {
            "wireplumber"
        } else {
            "qt6-tools wireplumber"
        };
        let manual =
            format!("Still missing. To install by hand, run:\n  sudo pacman -S --needed {left}\n");
        assert!(out.contains(&manual), "{out}");
        match result {
            Result::Partly => assert!(out.contains("[ok] qdbus6 (qt6-tools)"), "{out}"),
            _ => assert!(out.contains("[x ] qdbus6 (qt6-tools)"), "{out}"),
        }
        if result == DENIED {
            assert!(out.contains("  - Permission was denied."), "{out}");
        }
        // The -Syu hint, unless the cause was found.
        let hint = out.contains("update the system first: sudo pacman -Syu");
        assert_eq!(hint, result == Result::Fails(""), "{out}");
        // Back on the setup screen afterwards.
        assert_eq!(out.matches("Selection: ").count(), 2, "{out}");
    }
}

#[test]
fn without_pacman_or_permission_only_instructions_are_given() {
    let system = System::complete();
    system.remove("/usr/bin/wpctl");
    system.remove("/usr/bin/pacman");
    let mut p = pacman(&system);
    let (_, out) = run(&system, &mut p, Vendor::Nvidia, "1\n\n3\n");
    assert!(
        out.contains("(not possible: pacman was not found)"),
        "{out}"
    );
    assert!(
        out.contains("Cannot install from here: pacman was not found."),
        "{out}"
    );

    system.put("/usr/bin/pacman", "");
    p.privilege = Privilege::None;
    let (_, out) = run(&system, &mut p, Vendor::Nvidia, "1\n\n3\n");
    assert!(
        out.contains("not possible: this needs root, and sudo is missing"),
        "{out}"
    );
    assert!(
        out.contains("su -c 'pacman -S --needed wireplumber'"),
        "{out}"
    );
    assert!(p.calls.is_empty());

    p.privilege = Privilege::Root;
    let (_, out) = run(&system, &mut p, Vendor::Nvidia, "2\n\n3\n");
    assert!(out.contains("\n  pacman -S --needed wireplumber"), "{out}");
}

#[test]
fn other_distributions_are_refused() {
    let system = System::complete();
    system.put(
        "/etc/os-release",
        "PRETTY_NAME=\"Fedora Linux 43\"\nID=fedora\n",
    );
    let mut p = pacman(&system);
    let (next, out) = run(&system, &mut p, Vendor::Nvidia, "1\nyes\n");
    assert_eq!(next, Next::Exit);
    assert!(
        out.contains("This is Fedora Linux 43. DynamicGPU supports only Arch-based"),
        "{out}"
    );
    assert!(p.calls.is_empty());
    for text in [
        "ID=arch\n",
        "ID=manjaro\nID_LIKE=\"arch\"\n",
        "ID=cachyos\nID_LIKE=\"arch endeavouros\"\n",
    ] {
        system.put("/etc/os-release", text);
        assert!(check(&system.root, None, None).arch, "{text}");
    }
}

#[test]
fn optional_packages_are_never_required_or_installed() {
    let system = System::complete();
    let optional: Vec<_> = requirements(Some(Vendor::Nvidia))
        .into_iter()
        .filter(|r| matches!(r.need, Need::Optional(_)))
        .collect();
    for r in &optional {
        system.remove(r.path);
    }
    let mut p = pacman(&system);
    assert_eq!(run(&system, &mut p, Vendor::Nvidia, "").0, Next::OpenMenu);

    system.remove("/usr/bin/wpctl");
    let (_, out) = run(&system, &mut p, Vendor::Nvidia, "2\n\n1\nyes\n\n");
    assert!(
        out.contains("[ ] virsh (package libvirt): for virtual machines"),
        "{out}"
    );
    assert!(out.contains("Optional, only if you want those features:\n  sudo pacman -S --needed libvirt qemu-desktop edk2-ovmf hwdata"), "{out}");
    assert_eq!(p.calls, [vec!["wireplumber"]]);
    assert!(optional.iter().all(|r| !system.root.path(r.path).exists()));
}

#[test]
fn drivers_and_the_system_are_explained_not_installed() {
    let system = System::complete();
    system.remove("/usr/bin/nvidia-smi");
    system.remove("/usr/bin/busctl");
    system.remove("/usr/bin/systemctl");
    fs::remove_dir_all(system.root.path("/run/systemd/system")).unwrap();
    let mut p = pacman(&system);
    // Only manual items: a short notice, then the menu.
    let (next, out) = run(&system, &mut p, Vendor::Nvidia, "\n");
    assert_eq!(next, Next::OpenMenu);
    assert!(
        out.contains("nvidia-smi (nvidia-utils) is missing"),
        "{out}"
    );
    assert!(out.contains("part of the NVIDIA driver"), "{out}");
    assert!(
        out.contains("systemd is not running as the init system."),
        "{out}"
    );
    assert_eq!(out.matches("(systemd) is missing").count(), 1, "{out}");
    assert!(out.contains("switching will be refused"), "{out}");
    assert_eq!(run(&system, &mut p, Vendor::Nvidia, "").0, Next::Exit);

    // Together with an installable package, only that one is installed.
    system.remove("/usr/bin/wpctl");
    let (_, out) = run(&system, &mut p, Vendor::Nvidia, "1\nyes\n\n\n");
    assert!(
        out.contains("Needs manual setup (DynamicGPU will not change this):"),
        "{out}"
    );
    assert_eq!(p.calls, [vec!["wireplumber"]]);
    assert!(!system.root.path("/usr/bin/nvidia-smi").exists());

    // NVIDIA's tools are not asked for when the primary GPU is not NVIDIA.
    let system = System::complete();
    system.remove("/usr/bin/nvidia-smi");
    assert_eq!(run(&system, &mut pacman(&system), Vendor::Amd, "").1, "");
}

#[test]
fn diagnostic_tools_are_not_part_of_the_first_launch() {
    let system = System::complete();
    let tools: Vec<_> = (ALL.iter())
        .filter(|r| matches!(r.need, Need::Operation(_) | Need::Diagnostic(_)))
        .collect();
    let names: Vec<_> = tools.iter().map(|r| (r.name, r.package)).collect();
    assert_eq!(
        names,
        [
            ("pgrep", "procps-ng"),
            ("fuser", "psmisc"),
            ("dmesg", "util-linux")
        ]
    );
    // pgrep guards an operation; the others only make reports more complete.
    assert!(matches!(tools[0].need, Need::Operation(_)));
    for r in &tools {
        let _ = fs::remove_file(system.root.path(r.path));
    }
    let mut p = pacman(&system);
    assert_eq!(
        run(&system, &mut p, Vendor::Nvidia, ""),
        (Next::OpenMenu, String::new())
    );
    let now = check(&system.root, None, Some(Vendor::Nvidia));
    assert!(now.missing.is_empty() && now.manual.is_empty() && now.optional.is_empty());
    assert!(p.calls.is_empty());
}

#[test]
fn without_package_lists_or_with_a_lock_nothing_is_run() {
    let system = System::complete();
    system.remove("/usr/bin/wpctl");
    let mut p = pacman(&system);

    fs::remove_dir_all(system.root.path("/var/lib/pacman/sync")).unwrap();
    assert_eq!(check(&system.root, None, None).lists, Lists::Missing);
    let (_, out) = run(&system, &mut p, Vendor::Nvidia, "1\n\n3\n");
    assert!(
        out.contains("(not possible: pacman has no package lists yet)"),
        "{out}"
    );
    assert!(
        out.contains("pacman has no package lists, so it cannot find any package. Update the system first: sudo pacman -Syu"),
        "{out}"
    );
    system.put("/var/lib/pacman/sync/core.db", "");

    system.put("/var/lib/pacman/db.lck", "");
    let (_, out) = run(&system, &mut p, Vendor::Nvidia, "1\n\n3\n");
    assert!(
        out.contains("(not possible: another pacman is running)"),
        "{out}"
    );
    assert!(
        out.contains("only then remove it: sudo rm /var/lib/pacman/db.lck"),
        "{out}"
    );
    assert!(p.calls.is_empty());

    // Once the other pacman is done, installing works.
    system.remove("/var/lib/pacman/db.lck");
    let (next, _) = run(&system, &mut p, Vendor::Nvidia, "1\nyes\n\n");
    assert_eq!((next, p.calls.len()), (Next::OpenMenu, 1));
}

#[test]
fn old_package_lists_are_mentioned_but_never_updated() {
    let system = System::complete();
    system.remove("/usr/bin/wpctl");
    system.lists_age(3);
    assert_eq!(check(&system.root, None, None).lists, Lists::Recent);
    system.lists_age(30);
    assert_eq!(check(&system.root, None, None).lists, Lists::Old(30));
    let mut p = pacman(&system);
    p.result = Result::Fails("error: failed retrieving file 'wireplumber-0.5.pkg.tar.zst' from mirror : The requested URL returned error: 404\n");
    let (_, out) = run(&system, &mut p, Vendor::Nvidia, "1\nyes\n\n3\n");
    assert!(
        out.contains("pacman's package lists were last updated 30 days ago. If installing fails, update the system first: sudo pacman -Syu"),
        "{out}"
    );
    assert!(
        out.contains("  - A download failed. Usually the package lists are outdated"),
        "{out}"
    );
    // Only the packages, never an upgrade.
    assert_eq!(p.calls, [vec!["wireplumber"]]);
}

#[test]
fn common_pacman_failures_are_explained() {
    for (errors, expected) in [
        ("error: target not found: qt6-tools\n", "pacman does not know a package"),
        ("error: database file for 'core' does not exist (use '-Sy')\n", "probably outdated or missing"),
        ("error: failed retrieving file 'a.pkg.tar.zst' from x : The requested URL returned error: 404\n", "A download failed"),
        ("error: failed retrieving file 'a' from x : Could not resolve host: x\n", "A download failed"),
        ("error: Could not resolve host: mirror\n", "could not reach the mirrors"),
        ("error: failed to init transaction (unable to lock database)\n", "Another pacman is running"),
        ("error: wireplumber: signature from \"X\" is unknown trust\n", "archlinux-keyring"),
        ("error: failed to commit transaction (conflicting files)\na: /usr/bin/wpctl exists in filesystem\n", "Files from elsewhere"),
        ("error: unresolvable package conflicts detected\n", "conflicts with an installed one"),
        ("error: Partition / too full: not enough free disk space\n", "not enough free disk space"),
        ("sudo: a password is required\n", "Permission was denied"),
        ("user is not in the sudoers file.\n", "Permission was denied"),
    ] {
        let why = explain(errors);
        assert_eq!(why.len(), 1, "{errors} {why:?}");
        assert!(why[0].contains(expected), "{errors} {why:?}");
    }
    // Answering no to pacman, or anything unknown, is not guessed at.
    assert!(explain("").is_empty());
    assert!(explain(":: Proceed with installation? [Y/n] n\n").is_empty());
}

/// The PKGBUILD and INSTALL.md follow the one list in requirements.rs.
#[test]
fn the_pkgbuild_and_the_install_guide_match_the_list() {
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let pkgbuild = fs::read_to_string(repo.join("packaging/arch/PKGBUILD")).unwrap();
    let field = |name: &str| -> Vec<String> {
        let start = pkgbuild.find(&format!("\n{name}=(")).unwrap() + name.len() + 3;
        let end = start + pkgbuild[start..].find(')').unwrap();
        (pkgbuild[start..end].split('\''))
            .skip(1)
            .step_by(2)
            .map(|p| p.split(':').next().unwrap().to_string())
            .collect()
    };
    let packages = |keep: fn(&Need) -> bool| -> Vec<String> {
        let mut list: Vec<String> = (ALL.iter())
            .filter(|r| keep(&r.need))
            .map(|r| r.package.to_string())
            .collect();
        list.sort();
        list.dedup();
        list
    };
    let sorted = |mut v: Vec<String>| {
        v.sort();
        v
    };
    // The program itself links only against these.
    let mut depends = packages(|n| matches!(n, Need::Install | Need::Manual(_)));
    depends.retain(|p| p != "nvidia-utils");
    depends.extend(["glibc".into(), "libgcc".into()]);
    assert_eq!(sorted(field("depends")), sorted(depends));
    let mut optional = packages(|n| matches!(n, Need::Optional(_)));
    optional.push("nvidia-utils".into());
    // For the entry in the application menu, not for the program.
    optional.push("konsole".into());
    assert_eq!(sorted(field("optdepends")), sorted(optional));
    // procps-ng, psmisc and util-linux belong to Arch's base group, which
    // every Arch system has, so the PKGBUILD does not name them.
    for p in packages(|n| matches!(n, Need::Operation(_) | Need::Diagnostic(_))) {
        assert!(!pkgbuild.contains(&p), "{p}");
    }
    assert_eq!(field("makedepends"), ["cargo"]);

    let guide = fs::read_to_string(repo.join("docs/INSTALL.md")).unwrap();
    for r in ALL {
        assert!(
            guide.contains(&format!("`{}`", r.package)),
            "{} is not in INSTALL.md",
            r.package
        );
    }
    for build in ["`rust`", "`gcc`"] {
        assert!(guide.contains(build));
    }
}

#[test]
fn the_database_is_where_pacman_conf_puts_it() {
    let system = System::complete();
    assert_eq!(pacman_db(&system.root), Ok("/var/lib/pacman/".into()));
    system.put("/etc/pacman.d/10-db.conf", "DBPath = /srv/pacman/db/\n");
    system.put("/etc/pacman.d/20-other.conf", "DBPath = /wrong/\n[extra]\n");
    system.put(
        "/etc/pacman.d/opts.conf",
        "[options]\nDBPath = /srv/pacman/db/\n",
    );
    system.put(
        "/etc/pacman.d/core.conf",
        "[core]\nServer = https://mirror/\n",
    );
    for (conf, db) in [
        // Whole-line comments, spaces, and settings outside [options] do not count.
        (
            "[options]\n  DBPath   =   /srv/pacman/db/  \n#DBPath = /wrong/\n   # DBPath = /wrong/\n[core]\nDBPath = /wrong/\n",
            "/srv/pacman/db/",
        ),
        // pacman has no comments after a setting: it is part of the value.
        ("[options]\nDBPath = /srv/pacman/db/ # mine\n", "/srv/pacman/db/ # mine"),
        // The first value wins, as in pacman.
        ("[options]\nDBPath=/srv/pacman/db\nDBPath=/wrong/\n", "/srv/pacman/db"),
        // DBPath without "=" is an unknown flag to pacman, so ignored.
        ("[options]\nDBPath\n", "/var/lib/pacman/"),
        // RootDir moves the default.
        ("[options]\nRootDir = /mnt/arch/\n", "/mnt/arch/var/lib/pacman/"),
        ("[options]\nRootDir = /mnt/arch\nDBPath = /srv/pacman/db/\n", "/srv/pacman/db/"),
        // Include, with wildcards, in sorted order.
        ("[options]\nInclude = /etc/pacman.d/*.conf\n[core]\nInclude = /etc/pacman.d/mirrorlist\n", "/srv/pacman/db/"),
        // Include works before any section, and the included file's section
        // stays in effect afterwards, as in pacman.
        ("Include = /etc/pacman.d/opts.conf\nDBPath = /wrong/\n", "/srv/pacman/db/"),
        ("[options]\nInclude = /etc/pacman.d/core.conf\nDBPath = /wrong/\n", "/var/lib/pacman/"),
        // "[]" is a (repository) section, not options.
        ("[]\nDBPath = /wrong/\n", "/var/lib/pacman/"),
    ] {
        system.put("/etc/pacman.conf", conf);
        assert_eq!(pacman_db(&system.root), Ok(db.into()), "{conf}");
    }

    // The lists and the lock are looked for there, and not at the default.
    system.put("/etc/pacman.conf", "[options]\nDBPath = /srv/pacman/db/\n");
    system.put("/srv/pacman/db/local/ALPM_DB_VERSION", "9");
    assert_eq!(check(&system.root, None, None).lists, Lists::Missing);
    system.put("/srv/pacman/db/sync/core.db", "");
    let now = check(&system.root, None, None);
    assert_eq!((now.lists, now.locked), (Lists::Recent, false));
    system.put("/srv/pacman/db/db.lck", "");
    assert!(check(&system.root, None, None).locked);
    system.remove("/var/lib/pacman/sync/core.db");
    system.remove("/var/lib/pacman/sync/extra.db");
    assert_eq!(check(&system.root, None, None).lists, Lists::Recent);

    system.remove("/usr/bin/wpctl");
    let mut p = pacman(&system);
    let (_, out) = run(&system, &mut p, Vendor::Nvidia, "2\n\n3\n");
    assert!(out.contains("(/srv/pacman/db/db.lck exists)"), "{out}");
    assert!(out.contains("sudo rm /srv/pacman/db/db.lck"), "{out}");
}

#[test]
fn a_database_that_cannot_be_known_is_not_called_missing() {
    let system = System::complete();
    system.remove("/usr/bin/wpctl");
    for (conf, why) in [
        // Not a section header, so a setting before any section.
        (
            "[options\nDBPath = /srv/x/\n",
            "a setting outside any section",
        ),
        (
            "DBPath = /srv/x/\n[options]\n",
            "a setting outside any section",
        ),
        ("[options]\nDBPath =\n", "DBPath has no value"),
        ("[options]\nDBPath = pacman/db/\n", "a relative path"),
        ("[options]\nInclude\n", "Include needs a value"),
        (
            "[options]\nInclude = /etc/pacman.d/missing.conf\n",
            "missing.conf cannot be read",
        ),
        (
            "[options]\nInclude = /etc/pacman.d/none-*.conf\n",
            "none-*.conf cannot be read",
        ),
        (
            "[options]\nInclude = pacman.d/x.conf\n",
            "is a relative path",
        ),
        (
            "[options]\nInclude = /etc/pacman.d/[ab].conf\n",
            "does not follow",
        ),
        ("[options]\nInclude = /etc/loop.conf\n", "too deeply"),
        (
            "[options]\nDBPath = /srv/nothing/\n",
            "/srv/nothing/ cannot be reached",
        ),
        (
            "[options]\nDBPath = /srv/pacman/db/ # mine\n",
            "cannot be reached",
        ),
        ("[options]\nDBPath = /etc/pacman.conf\n", "is not a folder"),
    ] {
        system.put("/etc/loop.conf", "Include = /etc/loop.conf\n");
        system.put("/etc/pacman.conf", conf);
        let now = check(&system.root, None, None);
        match &now.lists {
            Lists::Unknown(text) => assert!(text.contains(why), "{conf}: {text}"),
            other => panic!("{conf}: {other:?}"),
        }
        assert!(!now.locked);
        // Installing is still offered; pacman reports problems itself.
        let mut p = pacman(&system);
        let (next, out) = run(&system, &mut p, Vendor::Nvidia, "1\nyes\n\n");
        assert_eq!(next, Next::OpenMenu, "{conf}: {out}");
        assert!(
            out.contains("Could not check pacman's package lists"),
            "{out}"
        );
        assert!(!out.contains("no package lists"), "{out}");
        system.remove("/usr/bin/wpctl");
    }

    fs::remove_file(system.root.path("/etc/pacman.conf")).unwrap();
    assert!(
        matches!(check(&system.root, None, None).lists, Lists::Unknown(t) if t.contains("pacman.conf cannot be read"))
    );
}

#[test]
fn unreadable_package_lists_are_not_called_missing() {
    use std::os::unix::fs::PermissionsExt;
    if fs::metadata("/proc/self").is_ok_and(|m| std::os::unix::fs::MetadataExt::uid(&m) == 0) {
        return; // root reads everything
    }
    let system = System::complete();
    let sync = system.root.path("/var/lib/pacman/sync");
    fs::set_permissions(&sync, fs::Permissions::from_mode(0o000)).unwrap();
    let lists = check(&system.root, None, None).lists;
    fs::set_permissions(&sync, fs::Permissions::from_mode(0o755)).unwrap();
    match lists {
        Lists::Unknown(text) => assert!(
            text.contains("/var/lib/pacman/sync cannot be read"),
            "{text}"
        ),
        other => panic!("{other:?}"),
    }
}

/// The package installs README.md, CHANGELOG.md and docs/ in the repository's layout, so
/// every link in them must lead to a file inside that set.
#[test]
fn packaged_documentation_links_stay_inside_the_package() {
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let pkgbuild = fs::read_to_string(repo.join("packaging/arch/PKGBUILD")).unwrap();
    // The names inside "docs/{A,B}.md" and "docs/{A,B}_SWITCHING.md".
    let shipped_docs: Vec<std::path::PathBuf> = pkgbuild
        .split("docs/{")
        .skip(1)
        .flat_map(|part| {
            let (names, rest) = part.split_once('}').unwrap();
            let end = &rest[..rest.find(".md").unwrap()];
            let file = |n: &str| repo.join(format!("docs/{n}{end}.md"));
            names.split(',').map(file).collect::<Vec<_>>()
        })
        .collect();
    assert_eq!(shipped_docs.len(), 10, "{shipped_docs:?}");
    // The files beside docs/: README.md and CHANGELOG.md.
    let top: Vec<std::path::PathBuf> = pkgbuild
        .split_once("$pkgdir/usr/share/doc/dynamicgpu\" ")
        .unwrap()
        .1
        .lines()
        .next()
        .unwrap()
        .split_whitespace()
        .map(|name| repo.join(name))
        .collect();
    assert_eq!(top, [repo.join("README.md"), repo.join("CHANGELOG.md")]);

    fn markdown(dir: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                markdown(&path, found);
            } else if path.extension().is_some_and(|e| e == "md") {
                found.push(path);
            }
        }
    }
    let mut files = top.clone();
    markdown(&repo.join("docs"), &mut files);
    let shipped = |p: &std::path::Path| top.iter().chain(&shipped_docs).any(|d| d == p);
    let mut broken = Vec::new();
    for file in &files {
        let text = fs::read_to_string(file).unwrap();
        for part in text.split("](").skip(1) {
            let target = part.split(')').next().unwrap();
            let web = target
                .split_once(':')
                .is_some_and(|(scheme, _)| scheme.chars().all(|c| c.is_ascii_lowercase()));
            if web || target.starts_with('#') || target.contains(char::is_whitespace) {
                continue;
            }
            let target = target.trim_matches(|c| c == '<' || c == '>');
            let path = file
                .parent()
                .unwrap()
                .join(target.split('#').next().unwrap());
            let normal: std::path::PathBuf =
                path.components().fold(Default::default(), |mut p, c| {
                    match c {
                        std::path::Component::ParentDir => {
                            p.pop();
                        }
                        other => p.push(other),
                    }
                    p
                });
            // The archive is not shipped, so its own links only have to work.
            if !normal.exists() || (shipped(file) && !shipped(&normal)) {
                broken.push(format!("{}: {target}", file.display()));
            }
        }
    }
    assert!(broken.is_empty(), "{broken:#?}");
    assert!(files.len() > 60, "{}", files.len());
}

/// One package that contains everything, and nothing from the computer it was
/// written on.
#[test]
fn the_one_package_is_complete() {
    let packaging = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packaging");
    let read = |path: &str| fs::read_to_string(packaging.join(path)).unwrap();
    let recipes: Vec<_> = (fs::read_dir(&packaging).unwrap())
        .map(|e| e.unwrap().path().join("PKGBUILD"))
        .filter(|p| p.exists())
        .collect();
    assert_eq!(recipes.len(), 1, "{recipes:?}");
    let pkgbuild = read("arch/PKGBUILD");
    assert!(
        !pkgbuild.contains("--features"),
        "switching is always included"
    );

    let script = read("arch/dynamicgpu.install");
    assert!(script.contains("run: dynamicgpu\""), "how to start is said");
    // An upgrade must never run the cleanup.
    assert!(!script.contains("_upgrade()"));
    let hook = read("arch/dynamicgpu-remove.hook");
    assert!(hook.contains("\nOperation = Remove\n") && hook.contains("\nAbortOnFail"));
    let entry = read("dynamicgpu.desktop");
    assert!(entry.contains("\nTerminal=true\n"));
    for file in ["dynamicgpu.desktop", "dynamicgpu-remove.hook"] {
        assert!(pkgbuild.contains(file), "{file} is not installed");
    }
    for text in [&pkgbuild, &script, &hook, &entry] {
        assert!(
            !text.contains("/home/") && !text.contains("0000:0"),
            "{text}"
        );
    }
}
