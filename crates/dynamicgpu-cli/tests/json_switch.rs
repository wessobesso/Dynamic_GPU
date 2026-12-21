//! The JSON switch interface of the real binary, in the cases that stop before
//! DynamicGPU looks at any hardware. Everything after that is tested on
//! simulated computers in `dynamicgpu-core/tests/automation.rs`.

use std::process::{Command, Output};

use serde_json::Value;

fn dynamicgpu(args: &[&str]) -> Output {
    // Never the real state directory, even for commands that would not use it.
    let state = std::env::temp_dir().join(format!("dynamicgpu-json-cli-{}", std::process::id()));
    Command::new(env!("CARGO_BIN_EXE_dynamicgpu"))
        .args(args)
        .arg("--state-dir")
        .arg(&state)
        .output()
        .unwrap()
}

/// Standard output holds exactly one JSON object, and nothing goes to standard error.
#[track_caller]
fn json(output: &Output) -> Value {
    let text = String::from_utf8(output.stdout.clone()).unwrap();
    let value: Value = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}: {text}"));
    assert!(
        output.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(value["schema"], "dynamicgpu.switch.v1");
    assert_eq!(
        Some(value["exit_code"].as_i64().unwrap() as i32),
        output.status.code()
    );
    value
}

#[test]
fn a_missing_authorization_is_refused_in_json() {
    for command in ["switch-to-vm", "switch-to-host"] {
        let output = dynamicgpu(&[command, "--json"]);
        assert_eq!(output.status.code(), Some(3));
        let value = json(&output);
        assert_eq!(value["operation"], command);
        assert_eq!(value["result"], "unauthorized");
        assert_eq!(value["authorization"]["state"], "missing");
        assert_eq!(value["started"], false);
    }
}

#[test]
fn an_invalid_authorization_is_refused_in_json() {
    for authorization in ["yes", "switch-to-host:0000:01:00.0", "switch-to-vm:1:00.0"] {
        let output = dynamicgpu(&["switch-to-vm", "--json", "--authorize", authorization]);
        assert_eq!(output.status.code(), Some(3), "{authorization}");
        assert_eq!(json(&output)["authorization"]["state"], "invalid");
    }
}

#[test]
fn a_wrong_command_line_is_answered_in_json() {
    let output = dynamicgpu(&["switch-to-host", "--json", "--bogus"]);
    assert_eq!(output.status.code(), Some(2));
    let value = json(&output);
    assert_eq!(value["result"], "usage");
    assert_eq!(value["operation"], "switch-to-host");
    assert!(value["error"]["message"]
        .as_str()
        .unwrap()
        .contains("--bogus"));
}

/// Without `--json` nothing changes for people.
#[test]
fn the_terminal_interface_is_unchanged() {
    let output = dynamicgpu(&["switch-to-vm", "--authorize", "switch-to-vm:0000:01:00.0"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("--json"));

    let output = Command::new(env!("CARGO_BIN_EXE_dynamicgpu"))
        .args(["switch-to-vm", "--json", "--help"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&output.stdout).contains("--authorize"));
}

/// A normal build refuses every switch, also an authorized one, before it looks.
#[cfg(not(feature = "physical-switching"))]
#[test]
fn a_normal_build_refuses_in_json() {
    let output = dynamicgpu(&[
        "switch-to-vm",
        "--json",
        "--authorize",
        "switch-to-vm:0000:01:00.0",
    ]);
    assert_eq!(output.status.code(), Some(1));
    let value = json(&output);
    assert_eq!(value["result"], "refused");
    assert_eq!(value["error"]["code"], "not_available");
    assert_eq!(value["started"], false);

    // The terminal command refuses as before, before it asks anything.
    let output = dynamicgpu(&["switch-to-vm"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("This build cannot change devices"));
}
