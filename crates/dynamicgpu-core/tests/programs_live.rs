//! How the running kernel shows processes to the tracking of `dynamicgpu run`.
//!
//! Starts real processes, so it takes no lock (see `libvirt_script.rs`). Only
//! your own processes are read, which needs no root.

use std::fs;
use std::process::{Child, Command};
use std::thread::sleep;
use std::time::{Duration, Instant};

use dynamicgpu_core::discovery::SystemRoot;
use dynamicgpu_core::shared::programs::{inspect, Seen, MARKER};

const GPU: &str = "0000:99:00.0";

fn state(pid: u32) -> Option<String> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    stat.rsplit_once(')')?
        .1
        .split_whitespace()
        .next()
        .map(String::from)
}

fn start(script: &str, marked: bool) -> Child {
    let mut command = Command::new("sh");
    command.args(["-c", script]);
    if marked {
        command.env(MARKER, GPU);
    }
    let child = command.spawn().unwrap();
    // For a moment after spawn() returns, the kernel still shows the memory of
    // this test, and then a program without arguments or environment.
    let file = |name| fs::read(format!("/proc/{}/{name}", child.id()));
    let own = fs::read("/proc/self/cmdline").unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while let Ok(environment) = file("environ") {
        let started = file("cmdline").is_ok_and(|c| !c.is_empty() && c != own);
        if started && !environment.is_empty() {
            break;
        }
        assert!(Instant::now() < deadline, "the program did not start");
        sleep(Duration::from_millis(1));
    }
    child
}

#[test]
fn a_zombie_is_gone_not_unreadable() {
    // Not waited for, so it stays a zombie after it exits.
    let mut child = start("exit 0", true);
    let pid = child.id();
    let deadline = Instant::now() + Duration::from_secs(5);
    while state(pid).as_deref() != Some("Z") {
        assert!(Instant::now() < deadline, "no zombie");
        sleep(Duration::from_millis(10));
    }
    // Reading its environment fails with "no such process", even for root.
    let error = fs::read(format!("/proc/{pid}/environ")).unwrap_err();
    assert_eq!(error.raw_os_error(), Some(3), "{error}");
    assert_eq!(inspect(&SystemRoot::live(), pid, GPU), Seen::Gone);
    child.wait().unwrap();
}

#[test]
fn running_processes_are_read() {
    let root = SystemRoot::live();
    // The second command keeps the shell from turning into sleep, a new start.
    let mut marked = start("sleep 1; true", true);
    let mut plain = start("sleep 1; true", false);
    assert_eq!(inspect(&root, marked.id(), GPU), Seen::Marked);
    assert_eq!(inspect(&root, plain.id(), GPU), Seen::Unmarked);
    assert_eq!(inspect(&root, marked.id(), "0000:98:00.0"), Seen::Unmarked);
    for child in [&mut marked, &mut plain] {
        child.kill().unwrap();
        child.wait().unwrap();
    }
    // Reaped: the process no longer exists.
    assert_eq!(inspect(&root, marked.id(), GPU), Seen::Gone);
}
