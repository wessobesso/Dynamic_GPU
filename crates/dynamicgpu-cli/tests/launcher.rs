//! `./dynamicgpu`, run in a fake project folder with fake tools.
//!
//! Nothing real is built or installed: cargo, pacman and sudo are small
//! scripts that only write down how they were called.

use std::fs::{self, File};
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, SystemTime};

const PROGRAM: &str = "target/release/dynamicgpu";
/// The parts of Arch's own pacman.conf that matter here.
const ARCH_CONF: &str = "[options]\n#RootDir     = /\n#DBPath      = /var/lib/pacman/\nHoldPkg     = pacman glibc\nCheckSpace\n\n[core]\nInclude = /etc/pacman.d/mirrorlist\n";

struct Folder {
    /// Writing a program while another thread starts one fails with "Text file busy".
    _serial: MutexGuard<'static, ()>,
    dir: PathBuf,
    uid: u32,
    os: &'static str,
    /// What the fake pacman does: "ok", "partial", "fail" (target not
    /// found) or "404" (outdated lists).
    pacman: &'static str,
    sudo_denies: bool,
    /// "" builds, "1" fails, "silent" claims success but writes nothing.
    build_fails: &'static str,
}

struct Run {
    code: i32,
    out: String,
    log: String,
}

fn write(path: &Path, text: &str, mode: u32) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

fn age(path: &Path, seconds_ago: u64) {
    let when = SystemTime::now() - Duration::from_secs(seconds_ago);
    File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(when)
        .unwrap();
}

fn fake_program(mode: &str) -> String {
    format!("#!/bin/sh\ncase \"$1\" in --version) echo \"dynamicgpu 0.1.0 ({mode} build)\" ;; *) echo \"STARTED $0 $* [launcher: ${{DYNAMICGPU_LAUNCHER-unset}}]\" ;; esac\n")
}

impl Folder {
    /// A project folder with only `tools` among cargo, cc, pacman, sudo and
    /// rustup ("rustup" alone has no toolchain, as after installing it).
    fn new(tools: &[&str]) -> Self {
        static SERIAL: Mutex<()> = Mutex::new(());
        let serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let n = COUNT.fetch_add(1, Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("dynamicgpu-launcher-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../dynamicgpu");
        write(
            &dir.join("dynamicgpu"),
            &fs::read_to_string(script).unwrap(),
            0o755,
        );
        for file in [
            "Cargo.toml",
            "Cargo.lock",
            "crates/a.rs",
            "host/desktop/a",
            "host/libvirt/a",
        ] {
            write(&dir.join(file), "", 0o644);
            age(&dir.join(file), 3600);
        }
        let bin = dir.join("bin");
        fs::create_dir_all(&bin).unwrap();
        for real in [
            "sh", "dirname", "find", "head", "cut", "tr", "cat", "mktemp", "tee", "grep", "rm",
        ] {
            let path = ["/usr/bin", "/bin"]
                .iter()
                .map(|d| Path::new(d).join(real))
                .find(|p| p.exists());
            symlink(path.unwrap(), bin.join(real)).unwrap();
        }
        write(&bin.join("id"), "#!/bin/sh\necho \"$FAKE_UID\"\n", 0o755);
        // pacman's files in a fake system: Arch's pacman.conf, and package
        // lists updated just now.
        write(&dir.join("sys/etc/pacman.conf"), ARCH_CONF, 0o644);
        write(
            &dir.join("sys/etc/pacman.d/mirrorlist"),
            "Server = https://mirror/\n",
            0o644,
        );
        write(&dir.join("sys/var/lib/pacman/sync/core.db"), "", 0o644);
        let folder = Self {
            _serial: serial,
            dir,
            uid: 1000,
            os: "ID=cachyos\nID_LIKE=arch\nPRETTY_NAME=\"CachyOS\"\n",
            pacman: "ok",
            sudo_denies: false,
            build_fails: "",
        };
        // What the fake pacman "installs".
        for tool in ["cargo", "cc"] {
            folder.add_tool(tool);
            fs::rename(bin.join(tool), bin.join(format!("{tool}-template"))).unwrap();
        }
        for tool in tools {
            folder.add_tool(tool);
        }
        folder
    }

    fn add_tool(&self, tool: &str) {
        let bin = self.dir.join("bin");
        let log = "echo \"$(basename \"$0\") $*\" >> \"$LOG\"\n";
        let body = match tool {
            "cargo" => format!(
                "[ \"$1\" = --version ] && {{ echo 'cargo 1.92.0'; exit 0; }}\n{log}[ \"$FAIL_BUILD\" = silent ] && exit 0\n[ -n \"$FAIL_BUILD\" ] && exit 101\nmkdir -p target/release\ncat > {PROGRAM} <<'X'\n{}X\nchmod 755 {PROGRAM}\n",
                fake_program("normal")
            ),
            "pacman" => format!(
                "{log}case \"$PACMAN\" in\n  ok) for t in cargo cc; do cp \"$BIN/$t-template\" \"$BIN/$t\"; done ;;\n  partial) cp \"$BIN/cargo-template\" \"$BIN/cargo\" ;;\n  404) echo \"error: failed retrieving file 'rust.pkg.tar.zst' from mirror : The requested URL returned error: 404\" >&2; exit 1 ;;\n  *) echo 'error: target not found: rust' >&2; exit 1 ;;\nesac\n"
            ),
            // rustup's cargo without a toolchain.
            "rustup" => {
                write(
                    &bin.join("cargo"),
                    "#!/bin/sh\necho 'error: rustup could not choose a version of cargo to run' >&2\nexit 1\n",
                    0o755,
                );
                log.to_string()
            }
            "sudo" => format!("{log}[ -n \"$SUDO_DENIES\" ] && {{ echo 'sudo: a password is required' >&2; exit 1; }}\nexec \"$@\"\n"),
            _ => log.to_string(),
        };
        write(&bin.join(tool), &format!("#!/bin/sh\n{body}"), 0o755);
        symlink("/usr/bin/basename", bin.join("basename")).ok();
        symlink("/usr/bin/cp", bin.join("cp")).ok();
        symlink("/usr/bin/mkdir", bin.join("mkdir")).ok();
        symlink("/usr/bin/chmod", bin.join("chmod")).ok();
    }

    fn build(&self, mode: &str, seconds_ago: u64) {
        let path = self.dir.join(PROGRAM);
        write(&path, &fake_program(mode), 0o755);
        age(&path, seconds_ago);
    }

    fn mode(&self) -> String {
        fs::read_to_string(self.dir.join(PROGRAM)).unwrap_or_default()
    }

    fn run(&self, input: &str) -> Run {
        let bin = self.dir.join("bin");
        for tool in ["basename", "cp", "mkdir", "chmod"] {
            let _ = symlink(Path::new("/usr/bin").join(tool), bin.join(tool));
        }
        write(&self.dir.join("os-release"), self.os, 0o644);
        let log = self.dir.join("log");
        let mut child = Command::new(self.dir.join("dynamicgpu"))
            .env_clear()
            .env("PATH", &bin)
            .env("BIN", &bin)
            .env("LOG", &log)
            .env("FAKE_UID", self.uid.to_string())
            .env("PACMAN", self.pacman)
            .env("SUDO_DENIES", if self.sudo_denies { "1" } else { "" })
            .env("FAIL_BUILD", self.build_fails)
            .env("DYNAMICGPU_OS_RELEASE", self.dir.join("os-release"))
            .env("DYNAMICGPU_PACKAGED", self.dir.join("usr-bin-dynamicgpu"))
            .env("DYNAMICGPU_SYSROOT", self.dir.join("sys"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        use std::io::Write;
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        let out = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
        let log_text = fs::read_to_string(&log).unwrap_or_default();
        let _ = fs::remove_file(&log);
        Run {
            code: output.status.code().unwrap_or(-1),
            out: out.into_owned(),
            log: log_text,
        }
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn started(run: &Run) -> bool {
    run.code == 0 && run.out.contains(&format!("{PROGRAM} menu"))
}

#[test]
fn an_up_to_date_build_starts_without_building() {
    let folder = Folder::new(&["cargo", "cc"]);
    folder.build("normal", 0);
    for _ in 0..3 {
        let run = folder.run("");
        assert!(started(&run), "{}", run.out);
        assert_eq!(run.log, "");
    }
}

/// The menu's first-launch screen tells the user to start it again with
/// sudo, as they started it, if saving the GPU roles needs root.
#[test]
fn the_menu_learns_how_it_was_started() {
    let launcher =
        |folder: &Folder| format!("[launcher: {}]", folder.dir.join("dynamicgpu").display());
    {
        let folder = Folder::new(&["cargo", "cc"]);
        folder.build("normal", 0);
        let run = folder.run("");
        assert!(
            started(&run) && run.out.contains(&launcher(&folder)),
            "{}",
            run.out
        );
    }
    // One folder at a time: each holds the lock that keeps tests apart.
    let folder = Folder::new(&[]);
    write(
        &folder.dir.join("usr-bin-dynamicgpu"),
        &fake_program("normal"),
        0o755,
    );
    let run = folder.run("");
    assert!(run.out.contains("usr-bin-dynamicgpu menu"), "{}", run.out);
    assert!(run.out.contains(&launcher(&folder)), "{}", run.out);
}

#[test]
fn an_old_normal_build_is_rebuilt_once_as_a_normal_build() {
    let folder = Folder::new(&["cargo", "cc"]);
    folder.build("normal", 7200);
    let run = folder.run("");
    assert!(started(&run), "{}", run.out);
    assert_eq!(
        run.log,
        "cargo build --release --quiet --package dynamicgpu-cli\n"
    );
    assert!(!run.log.contains("features"));
    // The next launch finds it up to date.
    assert_eq!(folder.run("").log, "");
}

#[test]
fn a_hardware_test_build_is_never_rebuilt_or_replaced() {
    for (uid, seconds_ago) in [(1000, 7200), (1000, 0), (0, 7200)] {
        let mut folder = Folder::new(&["cargo", "cc", "pacman", "sudo"]);
        folder.uid = uid;
        folder.build("hardware test", seconds_ago);
        let before = folder.mode();
        let run = folder.run("");
        assert!(started(&run), "{}", run.out);
        assert_eq!(run.log, "", "{uid} {seconds_ago}");
        assert_eq!(folder.mode(), before);
        if seconds_ago > 0 {
            assert!(run.out.contains("older than the code"), "{}", run.out);
        }
    }
}

/// Without root the menu can only look, and the launcher says so first.
#[test]
fn without_sudo_the_launcher_explains_what_needs_root() {
    let mut folder = Folder::new(&["cargo", "cc"]);
    folder.build("normal", 0);
    let run = folder.run("");
    assert!(started(&run), "{}", run.out);
    let hint = format!(
        "Confirming the GPU roles and switching need root: sudo {}",
        folder.dir.join("dynamicgpu").display()
    );
    assert!(
        run.out.contains("started without sudo") && run.out.contains(&hint),
        "{}",
        run.out
    );
    folder.uid = 0;
    let run = folder.run("");
    assert!(
        started(&run) && !run.out.contains("without sudo"),
        "{}",
        run.out
    );
}

#[test]
fn root_never_builds() {
    let mut folder = Folder::new(&["cargo", "cc"]);
    folder.uid = 0;
    let run = folder.run("");
    assert_eq!(run.code, 1);
    assert!(run.out.contains("never compiled as root"), "{}", run.out);
    let launcher = folder.dir.join("dynamicgpu");
    for line in [
        format!("Build it once without sudo:  {}", launcher.display()),
        format!("Then start it again with:    sudo {}", launcher.display()),
    ] {
        assert!(run.out.contains(&line), "{}", run.out);
    }
    folder.build("normal", 7200);
    let run = folder.run("");
    assert!(
        started(&run) && run.out.contains("older than the code"),
        "{}",
        run.out
    );
    assert_eq!(run.log, "");
}

#[test]
fn without_build_tools_an_existing_build_or_the_package_is_used() {
    let folder = Folder::new(&[]);
    folder.build("normal", 7200);
    let run = folder.run("");
    assert!(
        started(&run) && run.out.contains("build tools are missing"),
        "{}",
        run.out
    );

    drop(folder);
    let folder = Folder::new(&[]);
    write(
        &folder.dir.join("usr-bin-dynamicgpu"),
        &fake_program("normal"),
        0o755,
    );
    let run = folder.run("");
    assert!(
        run.code == 0 && run.out.contains("usr-bin-dynamicgpu menu"),
        "{}",
        run.out
    );
    assert!(!run.out.contains("Initial Setup"));
}

#[test]
fn the_setup_screen_names_what_is_missing() {
    for (tools, missing, present) in [
        (
            &["pacman", "sudo"][..],
            &["cargo (package rust)", "cc (package gcc)"][..],
            &[][..],
        ),
        (
            &["pacman", "sudo", "cargo"][..],
            &["cc (package gcc)"][..],
            &["cargo (package rust)"][..],
        ),
    ] {
        let folder = Folder::new(tools);
        let run = folder.run("3\n");
        assert_eq!(run.code, 0);
        assert!(
            run.out.contains("DynamicGPU - Initial Setup"),
            "{}",
            run.out
        );
        for m in missing {
            assert!(run.out.contains(&format!("[x] {m}")), "{m} {}", run.out);
        }
        for p in present {
            assert!(!run.out.contains(p), "{p} {}", run.out);
        }
        assert!(run
            .out
            .contains("1. Install missing dependencies\n2. Show installation commands\n3. Exit"));
        assert_eq!(run.log, "");
    }
}

#[test]
fn commands_invalid_choices_and_declining_install_nothing() {
    let folder = Folder::new(&["pacman", "sudo"]);
    let run = folder.run("2\n");
    assert!(
        run.out.contains("sudo pacman -S --needed rust gcc"),
        "{}",
        run.out
    );
    let run = folder.run("9\nx\n3\n");
    assert_eq!(
        run.out.matches("Please type 1, 2 or 3.").count(),
        2,
        "{}",
        run.out
    );
    for answer in ["no\n", "\n", "YES\n", ""] {
        let run = folder.run(&format!("1\n{answer}"));
        assert_ne!(run.code, 0);
        assert!(
            run.out.contains("rust gcc") && run.out.contains("Type \"yes\""),
            "{}",
            run.out
        );
        assert_eq!(run.log, "", "{answer:?}");
    }
    // The input ended.
    assert_eq!(folder.run("").log, "");
}

#[test]
fn installing_then_building_then_starting() {
    let folder = Folder::new(&["pacman", "sudo"]);
    let run = folder.run("1\nyes\n");
    assert!(started(&run), "{}", run.out);
    assert_eq!(
        run.log,
        "sudo pacman -S --needed rust gcc\npacman -S --needed rust gcc\ncargo build --release --quiet --package dynamicgpu-cli\n"
    );
    assert!(run.out.contains("The build tools are installed."));
    // Repeated launches skip all of this.
    let run = folder.run("");
    assert!(started(&run) && run.log.is_empty(), "{}", run.out);
}

#[test]
fn failed_partial_and_denied_installs_are_reported() {
    for case in ["fail", "partial", "denied"] {
        let mut folder = Folder::new(&["pacman", "sudo"]);
        match case {
            "denied" => folder.sudo_denies = true,
            other => folder.pacman = if other == "fail" { "fail" } else { "partial" },
        }
        let cause = match case {
            "fail" => Some("  - pacman does not know a package."),
            "denied" => Some("  - Permission was denied."),
            _ => None,
        };
        let run = folder.run("1\nyes\n");
        assert_eq!(run.code, 1, "{case}");
        assert!(run.out.contains("Still missing:"), "{case} {}", run.out);
        assert!(
            run.out.contains("Install by hand: sudo pacman -S --needed"),
            "{case}"
        );
        assert!(!run.log.contains("cargo build"), "{case}");
        if case == "partial" {
            assert!(run.out.contains("Still missing: gcc\n"), "{}", run.out);
        } else {
            assert!(
                run.out
                    .contains("The installation failed (pacman ended with status 1)."),
                "{case} {}",
                run.out
            );
        }
        // The cause, if pacman named one; otherwise the general hint.
        if let Some(cause) = cause {
            assert!(run.out.contains(cause), "{case} {}", run.out);
        }
        let hint = run.out.contains("If pacman cannot find a package");
        assert_eq!(hint, cause.is_none(), "{case} {}", run.out);
    }
}

#[test]
fn without_pacman_or_sudo_only_instructions_are_given() {
    for (tools, why) in [
        (&["sudo"][..], "pacman was not found"),
        (&["pacman"][..], "this needs root, and sudo is missing"),
    ] {
        let folder = Folder::new(tools);
        let run = folder.run("1\n");
        assert_eq!(run.code, 1);
        assert!(
            run.out.contains(&format!("(not possible: {why})")),
            "{}",
            run.out
        );
        assert!(
            run.out.contains("Run as root: pacman -S --needed rust gcc"),
            "{}",
            run.out
        );
        assert_eq!(run.log, "");
    }
}

#[test]
fn other_distributions_are_refused() {
    let mut folder = Folder::new(&["pacman", "sudo"]);
    folder.os = "ID=ubuntu\nID_LIKE=debian\n";
    let run = folder.run("1\nyes\n");
    assert_eq!(run.code, 1);
    assert!(
        run.out.contains("only Arch-based distributions"),
        "{}",
        run.out
    );
    assert_eq!(run.log, "");
}

#[test]
fn a_failed_build_is_reported() {
    let mut folder = Folder::new(&["cargo", "cc"]);
    for how in ["1", "silent"] {
        folder.build_fails = how;
        let run = folder.run("");
        assert_eq!(run.code, 1, "{how}");
        assert!(run.out.contains("The build failed."), "{}", run.out);
        assert!(!run.out.contains("STARTED"));
    }
}

#[test]
fn a_package_needs_no_build_tools() {
    for tools in [&[][..], &["rustup", "cc"][..], &["cc"][..]] {
        let folder = Folder::new(tools);
        write(
            &folder.dir.join("usr-bin-dynamicgpu"),
            &fake_program("normal"),
            0o755,
        );
        let run = folder.run("");
        assert!(
            run.code == 0 && run.out.contains("usr-bin-dynamicgpu menu"),
            "{}",
            run.out
        );
        assert!(
            run.out.contains("Using the installed package")
                && run.out.contains("needs no build tools"),
            "{}",
            run.out
        );
        assert!(!run.out.contains("Initial Setup"));
        assert_eq!(run.log, "", "{tools:?}");
    }
}

#[test]
fn rustup_without_a_toolchain_is_left_to_the_user() {
    let folder = Folder::new(&["rustup", "cc", "pacman", "sudo"]);
    let run = folder.run("1\nyes\n");
    assert_eq!(run.code, 1);
    assert!(
        run.out
            .contains("rustup has no Rust toolchain yet.\nRun: rustup default stable"),
        "{}",
        run.out
    );
    // The rust package conflicts with rustup, so it is not offered.
    assert!(!run.out.contains("package rust"), "{}", run.out);
    assert!(!run.out.contains("Also needed"), "{}", run.out);
    assert_eq!(run.log, "");

    // A missing gcc is still named.
    drop(folder);
    let folder = Folder::new(&["rustup", "pacman", "sudo"]);
    let run = folder.run("");
    assert!(
        run.out.contains("Also needed: sudo pacman -S --needed gcc"),
        "{}",
        run.out
    );
    assert_eq!(run.log, "");
}

#[test]
fn without_package_lists_or_with_a_lock_pacman_is_not_run() {
    let folder = Folder::new(&["pacman", "sudo"]);
    fs::remove_dir_all(folder.dir.join("sys/var/lib/pacman/sync")).unwrap();
    let run = folder.run("1\n");
    assert_eq!(run.code, 1);
    assert!(
        run.out
            .contains("(not possible: pacman has no package lists yet)"),
        "{}",
        run.out
    );
    assert!(
        run.out
            .contains("Update the system first: sudo pacman -Syu"),
        "{}",
        run.out
    );
    assert_eq!(run.log, "");

    write(
        &folder.dir.join("sys/var/lib/pacman/sync/core.db"),
        "",
        0o644,
    );
    write(&folder.dir.join("sys/var/lib/pacman/db.lck"), "", 0o644);
    let run = folder.run("2\n");
    assert!(
        run.out.contains("only then remove it: sudo rm"),
        "{}",
        run.out
    );
    let run = folder.run("1\n");
    assert!(
        run.out
            .contains("(not possible: another pacman is running)"),
        "{}",
        run.out
    );
    assert_eq!(run.log, "");
}

#[test]
fn old_package_lists_are_mentioned_and_never_updated() {
    let mut folder = Folder::new(&["pacman", "sudo"]);
    age(
        &folder.dir.join("sys/var/lib/pacman/sync/core.db"),
        30 * 86_400,
    );
    folder.pacman = "404";
    let run = folder.run("1\nyes\n");
    assert_eq!(run.code, 1);
    let note = run
        .out
        .find("package lists are more than a week old")
        .unwrap();
    assert!(note < run.out.find("Type \"yes\"").unwrap(), "{}", run.out);
    assert!(
        run.out.contains("returned error: 404") && run.out.contains("  - A download failed."),
        "{}",
        run.out
    );
    // Only the build tools, never a system upgrade.
    assert_eq!(
        run.log,
        "sudo pacman -S --needed rust gcc\npacman -S --needed rust gcc\n"
    );
}

#[test]
fn a_hardware_test_build_is_kept_even_without_build_tools() {
    for tools in [&[][..], &["rustup"][..]] {
        let folder = Folder::new(tools);
        folder.build("hardware test", 7200);
        let before = folder.mode();
        let run = folder.run("");
        assert!(started(&run), "{}", run.out);
        assert_eq!(folder.mode(), before);
        assert_eq!(run.log, "");
    }
}

impl Folder {
    fn conf(&self, text: &str) {
        write(&self.dir.join("sys/etc/pacman.conf"), text, 0o644);
    }
}

#[test]
fn pacman_files_are_found_through_pacman_conf() {
    let folder = Folder::new(&["pacman", "sudo"]);
    // Lists and lock only where DBPath points; the default place has lists.
    folder
        .conf("[options]\n  DBPath = /srv/pacdb/  \n#DBPath = /wrong/\n[core]\nDBPath = /wrong/\n");
    write(
        &folder.dir.join("sys/srv/pacdb/local/ALPM_DB_VERSION"),
        "9",
        0o644,
    );
    let run = folder.run("1\n");
    assert!(
        run.out
            .contains("(not possible: pacman has no package lists yet)"),
        "{}",
        run.out
    );
    write(&folder.dir.join("sys/srv/pacdb/sync/core.db"), "", 0o644);
    write(&folder.dir.join("sys/srv/pacdb/db.lck"), "", 0o644);
    let run = folder.run("2\n");
    assert!(
        run.out.contains("(/srv/pacdb/db.lck exists)"),
        "{}",
        run.out
    );
    assert!(run.out.contains("sudo rm /srv/pacdb/db.lck"), "{}", run.out);
    fs::remove_file(folder.dir.join("sys/srv/pacdb/db.lck")).unwrap();

    // RootDir moves the default; an Include before any section is followed,
    // and its section stays in effect.
    for conf in [
        "[options]\nRootDir = /mnt/arch/\n",
        "Include = /etc/pacman.d/opts.conf\nDBPath = /wrong/\n",
    ] {
        write(
            &folder.dir.join("sys/etc/pacman.d/opts.conf"),
            "[options]\nDBPath = /mnt/arch/var/lib/pacman/\n",
            0o644,
        );
        write(
            &folder.dir.join("sys/mnt/arch/var/lib/pacman/sync/core.db"),
            "",
            0o644,
        );
        write(
            &folder.dir.join("sys/mnt/arch/var/lib/pacman/db.lck"),
            "",
            0o644,
        );
        folder.conf(conf);
        let run = folder.run("1\n");
        assert!(
            run.out
                .contains("(not possible: another pacman is running)"),
            "{conf} {}",
            run.out
        );
        assert!(
            run.out.contains("sudo rm /mnt/arch/var/lib/pacman/db.lck"),
            "{conf} {}",
            run.out
        );
    }
    assert_eq!(folder.run("").log, "");
}

#[test]
fn a_pacman_conf_pacman_would_refuse_is_not_called_missing_lists() {
    for (conf, why) in [
        (
            "[options\nDBPath = /srv/x/\n",
            "line 1: a setting outside any section",
        ),
        ("[options]\nDBPath =\n", "line 2: DBPath has no value"),
        ("[options]\nDBPath = pacdb/\n", "a relative path"),
        (
            "[options]\nInclude = /etc/pacman.d/none-*.conf\n",
            "none-*.conf cannot be read",
        ),
        ("[options]\nInclude = /etc/loop.conf\n", "too deeply"),
        (
            "[options]\nDBPath = /srv/nothing/\n",
            "/srv/nothing/ cannot be reached",
        ),
        (
            "[options]\nDBPath = /srv/x/ # mine\n",
            "/srv/x/ # mine cannot be reached",
        ),
    ] {
        let folder = Folder::new(&["pacman", "sudo"]);
        write(
            &folder.dir.join("sys/etc/loop.conf"),
            "Include = /etc/loop.conf\n",
            0o644,
        );
        folder.conf(conf);
        // Installing is still offered and pacman reports problems itself.
        let run = folder.run("1\nyes\n");
        assert!(
            run.out.contains("Could not check pacman's package lists: "),
            "{conf} {}",
            run.out
        );
        assert!(run.out.contains(why), "{conf} {}", run.out);
        assert!(!run.out.contains("no package lists"), "{conf} {}", run.out);
        assert!(started(&run), "{conf} {}", run.out);
    }
    // No pacman.conf at all.
    let folder = Folder::new(&["pacman", "sudo"]);
    fs::remove_file(folder.dir.join("sys/etc/pacman.conf")).unwrap();
    let run = folder.run("2\n");
    assert!(
        run.out.contains("/etc/pacman.conf cannot be read"),
        "{}",
        run.out
    );
}

#[test]
fn unreadable_package_lists_are_not_called_missing() {
    if fs::metadata("/proc/self").is_ok_and(|m| std::os::unix::fs::MetadataExt::uid(&m) == 0) {
        return; // root reads everything
    }
    let folder = Folder::new(&["pacman", "sudo"]);
    let sync = folder.dir.join("sys/var/lib/pacman/sync");
    fs::set_permissions(&sync, fs::Permissions::from_mode(0o000)).unwrap();
    let run = folder.run("2\n");
    fs::set_permissions(&sync, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(
        run.out.contains(
            "Could not check pacman's package lists: /var/lib/pacman/sync cannot be read"
        ),
        "{}",
        run.out
    );
    assert!(!run.out.contains("no package lists"), "{}", run.out);
}

/// Every pacman file the launcher looks at is under the fake system in tests.
#[test]
fn the_launcher_reads_pacman_files_only_through_the_system_root() {
    let script =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../dynamicgpu")).unwrap();
    for (n, line) in script.lines().enumerate() {
        let code = line.split(" #").next().unwrap();
        for file in ["/etc/pacman", "/var/lib/pacman"] {
            if code.trim_start().starts_with('#') || !code.contains(file) {
                continue;
            }
            // Only as a value: the default DBPath, which is then read as "$sysroot$db".
            assert!(
                code.contains("\"$sysroot") || code.contains("db=") || code.contains("db=\""),
                "line {}: {line}",
                n + 1
            );
        }
    }
}

/// pacman is started in exactly two places, both after a typed "yes": the
/// menu's installer and the launcher's. No test starts it, and the launcher
/// tests run with only fake tools on PATH.
#[test]
fn only_the_two_installers_start_pacman() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut sources = Vec::new();
    let mut stack = vec![repo.join("crates")];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                sources.push(path);
            }
        }
    }
    let mut starts = Vec::new();
    for path in &sources {
        let text = fs::read_to_string(path).unwrap();
        for (n, line) in text.lines().enumerate() {
            let code = line.trim();
            if code.contains("Command::new(\"pacman\")") || code.contains(".arg(\"pacman\")") {
                starts.push(format!(
                    "{}:{}",
                    path.strip_prefix(&repo).unwrap().display(),
                    n + 1
                ));
            }
            // Tests never start the real program (fake systems may name its files).
            if path.to_string_lossy().contains("/tests/") && !path.ends_with("launcher.rs") {
                assert!(!code.contains("\"pacman\""), "{}:{}", path.display(), n + 1);
            }
        }
    }
    assert_eq!(starts.len(), 2, "{starts:?}");
    assert!(
        starts
            .iter()
            .all(|s| s.starts_with("crates/dynamicgpu-cli/src/menu_cli.rs")),
        "{starts:?}"
    );

    let script = fs::read_to_string(repo.join("dynamicgpu")).unwrap();
    let runs: Vec<&str> = (script.lines())
        .map(|l| l.trim_start().trim_start_matches("{ ").trim_start())
        .filter(|l| l.starts_with("pacman ") || l.starts_with("sudo pacman "))
        .collect();
    assert_eq!(runs.len(), 1, "{runs:?}");
    assert!(
        runs[0].starts_with("sudo pacman -S --needed $(packages)"),
        "{runs:?}"
    );
    let function = &script[..script.find(runs[0]).unwrap()];
    assert!(
        function.rfind("install_tools() {") > function.rfind("\n}"),
        "not inside install_tools"
    );
}
