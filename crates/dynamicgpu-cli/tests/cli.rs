//! The commands people type.

use std::io::Write;
use std::process::{Command, Output, Stdio};

/// The real program always reads the real computer. These tests therefore run
/// only commands that stop before hardware discovery, which would scan the
/// process list and the package database. What lies beyond is tested on
/// simulated computers in dynamicgpu-core.
fn dynamicgpu(args: &[&str]) -> Command {
    let stops_early = args.contains(&"--help")
        || args
            .first()
            .is_some_and(|a| ["vm-guard", "logs"].contains(a))
        // Refused because of the state folder, before anything is read. Never
        // run a switch command without it here: it would be a real one.
        || (args.first().is_some_and(|a| a.starts_with("switch-to"))
            && args.contains(&"--state-dir")
            && !args.contains(&"--check"))
        || (args.first() == Some(&"--version"))
        || (args.len() == 1 && ["vm", "host", "config", "inspect"].contains(&args[0]))
        // Without saved roles, run refuses before it looks at the hardware.
        || (args.first() == Some(&"run") && args.contains(&"--state-dir"))
        || args == ["run"];
    assert!(stops_early, "{args:?} would read the real computer");
    let mut command = Command::new(env!("CARGO_BIN_EXE_dynamicgpu"));
    command.args(args);
    command
}

fn run(args: &[&str]) -> Output {
    dynamicgpu(args).output().unwrap()
}

fn error(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn a_switch_needs_the_default_state_folder_and_is_part_of_every_build() {
    for command in ["switch-to-vm", "switch-to-host"] {
        for more in [&[][..], &["--trial"][..]] {
            let output = run(&[&[command, "--state-dir", "/nonexistent"], more].concat());
            assert!(!output.status.success());
            // The lock lives there, so another folder could allow two switches.
            assert!(error(&output).contains("only be used with --check"));
        }
        let help = String::from_utf8(run(&[command, "--help"]).stdout).unwrap();
        assert!(help.contains("not supported yet"), "{help}");
    }
    let version = String::from_utf8(run(&["--version"]).stdout).unwrap();
    assert_eq!(
        version.trim(),
        concat!("dynamicgpu ", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn every_advertised_command_has_help() {
    let help = String::from_utf8(run(&["--help"]).stdout).unwrap();
    for command in [
        "status",
        "discover",
        "roles",
        "check",
        "setup",
        "switch-to-vm",
        "switch-to-host",
        "menu",
        "sleep",
        "logs",
        "capture",
        "run",
    ] {
        assert!(help.contains(&format!("\n  {command} ")), "{command}");
        assert!(run(&[command, "--help"]).status.success(), "{command}");
    }
    for gone in ["vm", "host", "config", "inspect"] {
        assert!(!run(&[gone]).status.success(), "{gone}");
    }
}

#[test]
fn libvirt_gets_an_answer_for_every_vm() {
    for (definition, allowed) in [
        ("<domain><devices/></domain>", true),
        ("<hostdev type='pci'>unreadable</hostdev>", false),
    ] {
        let mut child = dynamicgpu(&["vm-guard"])
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        input.write_all(definition.as_bytes()).unwrap();
        drop(input);
        let output = child.wait_with_output().unwrap();
        assert_eq!(output.status.success(), allowed);
        assert_eq!(error(&output).is_empty(), allowed);
    }
}

/// The check itself is tested in dynamicgpu-core
/// (`a_check_without_confirmed_roles_creates_nothing`).
#[test]
fn logs_without_a_state_folder_create_nothing() {
    let dir = std::env::temp_dir().join(format!("dynamicgpu-cli-{}", std::process::id()));
    let output = run(&["logs", "--state-dir", dir.to_str().unwrap()]);
    assert!(String::from_utf8_lossy(&output.stdout).contains("no switch logs"));
    assert!(!dir.exists());
}

/// What happens with saved roles is tested in dynamicgpu-core (`offload.rs`).
#[test]
fn run_refuses_without_confirmed_roles_and_starts_nothing() {
    let dir = std::env::temp_dir().join(format!("dynamicgpu-cli-run-{}", std::process::id()));
    let marker = dir.with_extension("started");
    let script = format!("touch {}", marker.display());
    let output = run(&[
        "run",
        "--state-dir",
        dir.to_str().unwrap(),
        "--",
        "sh",
        "-c",
        &script,
    ]);
    assert_eq!(output.status.code(), Some(125));
    assert!(
        error(&output).contains("roles have not been confirmed"),
        "{}",
        error(&output)
    );
    assert!(!marker.exists());
    assert!(!dir.exists());
}

#[test]
fn run_needs_a_program() {
    let output = run(&["run"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(error(&output).contains("<PROGRAM>"));
}
