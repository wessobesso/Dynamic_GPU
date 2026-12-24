//! The interface for programs (`--json --authorize`), on simulated computers.
//!
//! Each test reads the response the way a program would: as JSON. Nothing here
//! touches a real device, and passing proves nothing about one.

mod common;

use common::sim::*;
use dynamicgpu_core::selection::Registry;
use dynamicgpu_core::shared::record::StateStore;
use dynamicgpu_core::shared::system::System;
use dynamicgpu_core::switching::automation::{self, exit, permit, Response};
use dynamicgpu_core::switching::Direction::{self, ToHost, ToVm};
use serde_json::Value;

const GPU: &str = "0000:02:00.0";

fn authorization(direction: Direction) -> String {
    format!("{}:{GPU}", direction.command())
}

/// Run as a program would, and return the parsed response and its exit code.
fn call(
    sim: &mut Sim,
    direction: Direction,
    authorize: Option<&str>,
    trial: bool,
    check_only: bool,
) -> (Value, i32) {
    call_with(
        sim,
        &usable_registry(),
        direction,
        authorize,
        trial,
        check_only,
    )
}

fn call_with(
    sim: &mut Sim,
    registry: &Registry,
    direction: Direction,
    authorize: Option<&str>,
    trial: bool,
    check_only: bool,
) -> (Value, i32) {
    let response = respond(sim, registry, direction, authorize, trial, check_only);
    let json: Value = serde_json::from_str(&response.to_json()).expect("valid JSON");
    assert_eq!(json["exit_code"], response.exit_code);
    (json, response.exit_code)
}

fn respond(
    sim: &mut Sim,
    registry: &Registry,
    direction: Direction,
    authorize: Option<&str>,
    trial: bool,
    check_only: bool,
) -> Response {
    let state = sim.state.clone();
    let request = dynamicgpu_core::switching::Request {
        direction,
        registry,
        state_dir: &state,
        trial,
        check_only,
        echo: false,
        authorized_gpu: None,
    };
    let permit = permit(direction, check_only, authorize);
    automation::run(sim, &request, &permit)
}

/// A switch, authorized, as a trial, because no Rust module is verified yet.
fn switch(sim: &mut Sim, direction: Direction) -> (Value, i32) {
    call(sim, direction, Some(&authorization(direction)), true, false)
}

#[track_caller]
fn unchanged(sim: &Sim, before: usize) {
    let changed: Vec<_> = sim.ops[before..]
        .iter()
        .filter(|o| !o.starts_with("modprobe"))
        .collect();
    assert!(changed.is_empty(), "{changed:?}");
}

#[track_caller]
fn error_code(json: &Value) -> &str {
    json["error"]["code"].as_str().unwrap_or("none")
}

// ---------------------------------------------------------------- success

#[test]
fn an_authorized_switch_reports_everything_a_program_needs() {
    let mut sim = reference_sim();
    let (json, code) = switch(&mut sim, ToVm);
    assert_eq!(code, exit::OK, "{json:#}");
    assert_eq!(json["schema"], "dynamicgpu.switch.v1");
    assert_eq!(json["operation"], "switch-to-vm");
    assert_eq!(json["result"], "completed");
    assert_eq!(json["succeeded"], true);
    assert_eq!(json["started"], true);
    assert_eq!(json["trial"], true);
    assert_eq!(json["authorization"]["state"], "accepted");
    assert_eq!(json["authorization"]["accepted"], true);
    assert_eq!(json["authorization"]["gpu"], GPU);
    assert_eq!(json["error"], Value::Null);
    assert_eq!(json["verification"]["performed"], true);
    assert_eq!(json["verification"]["passed"], true);
    assert_eq!(json["rollback"]["attempted"], false);
    assert_eq!(json["hardware_status"], "unverified");
    assert_eq!(json["record"]["position"], "vm");
    assert_eq!(json["record"]["switching_now"], false);
    assert_eq!(json["assignment"]["gpu"], GPU);
    assert_eq!(json["assignment"]["owner"], "vfio");
    assert!(json["assignment"]["drivers"]
        .as_array()
        .unwrap()
        .iter()
        .all(|d| d[2] == "vfio-pci"));
    assert_eq!(json["status"]["recorded"], "vm");
    assert!(json["log_file"].as_str().unwrap().ends_with(".log"));
    assert_eq!(sim.not_on_vfio(), [""; 0]);

    let (json, code) = switch(&mut sim, ToHost);
    assert_eq!(code, exit::OK, "{json:#}");
    assert_eq!(json["operation"], "switch-to-host");
    assert_eq!(json["result"], "completed");
    assert_eq!(json["record"]["position"], "host");
    assert_eq!(json["assignment"]["owner"], "linux");
    assert_eq!(sim.not_on_host(), [""; 0]);
}

/// The response has the same fields for every outcome and both directions.
#[test]
fn every_response_has_the_same_shape() {
    let fields = |json: &Value| -> Vec<String> {
        let mut keys: Vec<String> = json.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        keys
    };
    let mut sim = reference_sim();
    let (completed, _) = switch(&mut sim, ToVm);
    let (refused, _) = switch(&mut sim, ToVm);
    let (returned, _) = switch(&mut sim, ToHost);
    let (missing, _) = call(&mut sim, ToHost, None, false, false);
    let (checked, _) = call(&mut sim, ToVm, None, false, true);
    let usage = serde_json::from_str::<Value>(
        &Response::usage(ToVm, "unexpected argument '--bogus'").to_json(),
    )
    .unwrap();
    for other in [&refused, &returned, &missing, &checked, &usage] {
        assert_eq!(fields(other), fields(&completed));
    }
}

#[test]
fn a_check_needs_no_authorization_and_changes_nothing() {
    let mut sim = reference_sim();
    let (json, code) = call(&mut sim, ToVm, None, false, true);
    assert_eq!(code, exit::OK, "{json:#}");
    assert_eq!(json["result"], "ready");
    assert_eq!(json["succeeded"], true);
    assert_eq!(json["started"], false);
    assert_eq!(json["check_only"], true);
    assert_eq!(json["authorization"]["state"], "not_required");
    assert!(sim.ops.is_empty());
    assert!(sim.saved_position().is_none());
    assert!(!sim.state.join("logs").exists());

    // An authorization given to a check is checked too, so a program can test it.
    let (json, code) = call(
        &mut sim,
        ToVm,
        Some("switch-to-vm:0000:03:00.0"),
        false,
        true,
    );
    assert_eq!(code, exit::UNAUTHORIZED, "{json:#}");
    assert_eq!(json["authorization"]["state"], "mismatch");
    assert!(sim.ops.is_empty());
}

// ---------------------------------------------------------------- authorization

#[test]
fn a_switch_without_authorization_looks_at_nothing() {
    for direction in [ToVm, ToHost] {
        let mut sim = reference_sim();
        let (json, code) = call(&mut sim, direction, None, true, false);
        assert_eq!(code, exit::UNAUTHORIZED, "{json:#}");
        assert_eq!(json["result"], "unauthorized");
        assert_eq!(json["authorization"]["state"], "missing");
        assert_eq!(json["authorization"]["accepted"], false);
        assert_eq!(json["started"], false);
        assert_eq!(json["succeeded"], false);
        assert_eq!(error_code(&json), "authorization");
        assert!(json["authorization"]["message"]
            .as_str()
            .unwrap()
            .contains("--authorize"));
        assert!(sim.ops.is_empty() && sim.asked.is_empty());
        assert!(sim.saved_position().is_none());
        assert_eq!(json["status"], Value::Null);
    }
}

#[test]
fn an_invalid_authorization_looks_at_nothing() {
    for bad in [
        "yes",
        "switch-to-host:0000:02:00.0",
        "switch-to-vm:02:00.0",
        "switch-to-vm:0000:02:00.0;rm",
        "",
    ] {
        let mut sim = reference_sim();
        let (json, code) = call(&mut sim, ToVm, Some(bad), true, false);
        assert_eq!(code, exit::UNAUTHORIZED, "{bad:?}: {json:#}");
        assert_eq!(json["authorization"]["state"], "invalid");
        assert!(sim.ops.is_empty() && sim.asked.is_empty(), "{bad:?}");
    }
}

#[test]
fn an_authorization_for_another_gpu_is_refused_under_the_lock() {
    let mut sim = reference_sim();
    let before = sim.ops.len();
    let (json, code) = call(
        &mut sim,
        ToVm,
        Some("switch-to-vm:0000:03:00.0"),
        true,
        false,
    );
    assert_eq!(code, exit::UNAUTHORIZED, "{json:#}");
    assert_eq!(json["result"], "unauthorized");
    assert_eq!(json["authorization"]["state"], "mismatch");
    assert!(json["error"]["message"]
        .as_str()
        .unwrap()
        .contains("confirmed primary GPU is 0000:02:00.0"));
    unchanged(&sim, before);
    assert!(sim.saved_position().is_none());
    // The response still says where the GPU is.
    assert_eq!(json["assignment"]["owner"], "linux");
}

// ---------------------------------------------------------------- refusals

#[test]
fn unconfirmed_roles_are_refused() {
    for direction in [ToVm, ToHost] {
        let mut sim = reference_sim();
        sim.state = sim.state.with_file_name("no-roles-here");
        let (json, code) = call(
            &mut sim,
            direction,
            Some(&authorization(direction)),
            true,
            false,
        );
        assert_eq!(code, exit::REFUSED, "{json:#}");
        assert_eq!(json["result"], "refused");
        assert_eq!(error_code(&json), "roles_unconfirmed");
        // The GPU could not be compared with confirmed roles.
        assert_eq!(json["authorization"]["state"], "not_checked");
        assert_eq!(json["assignment"]["gpu"], Value::Null);
        assert!(sim.ops.is_empty());
    }
}

#[test]
fn unsupported_hardware_is_refused() {
    let mut fixture = common::reference();
    let dir = fixture.links["/sys/bus/pci/devices/0000:02:00.0"].clone();
    // An RTX 5090, whose firmware is reported to hang the host.
    fixture
        .files
        .insert(format!("{dir}/device"), "0x2b85".into());
    let mut sim = Sim::new(fixture);
    let (json, code) = switch(&mut sim, ToVm);
    assert_eq!(code, exit::REFUSED, "{json:#}");
    assert_eq!(error_code(&json), "not_allowed");
    assert_eq!(json["hardware_status"], "unsupported");
    assert!(json["error"]["message"]
        .as_str()
        .unwrap()
        .contains("firmware defect"));
    assert!(sim.ops.is_empty());

    let (json, code) = call(&mut sim, ToVm, None, false, true);
    assert_eq!(code, exit::REFUSED, "{json:#}");
    assert_eq!(error_code(&json), "not_allowed");
}

/// The trial rule is the same as for people: only GPUs that are not supported
/// yet need `--trial`, and the caller can see why.
#[test]
fn only_unsupported_vendors_need_a_trial() {
    let mut sim = reference_sim();
    let (json, code) = call(&mut sim, ToVm, Some(&authorization(ToVm)), false, false);
    assert_eq!(code, exit::OK, "{json:#}");
    assert_eq!(json["hardware_status"], "unverified");

    let machine = common::Machine::intel()
        .intel_igpu("i915")
        .screen("0000:00:02.0", "eDP-1")
        .function(
            &["0000:00:1f.3"],
            (0x8086, 0x7a50),
            0x040300,
            "snd_hda_intel",
            9,
        )
        .amd_card("0000:00:01.0", 1, 30);
    let mut sim = Sim::new(machine.fixture().clone());
    let gpu = {
        let inventory = dynamicgpu_core::hardware::discover(System::root(&sim)).unwrap();
        let card = inventory
            .gpus
            .iter()
            .find(|g| g.address() != "0000:00:02.0");
        card.unwrap().address().to_string()
    };
    let authorization = format!("switch-to-vm:{gpu}");
    let (json, code) = call(&mut sim, ToVm, Some(&authorization), false, false);
    assert_eq!(code, exit::REFUSED, "{json:#}");
    assert_eq!(error_code(&json), "not_allowed");
    assert_eq!(json["hardware_status"], "experimental");
    assert_eq!(json["authorization"]["state"], "accepted");
    assert!(json["error"]["message"]
        .as_str()
        .unwrap()
        .contains("--trial"));
    assert!(sim.ops.is_empty());
    let (json, code) = call(&mut sim, ToVm, Some(&authorization), true, false);
    assert_eq!(code, exit::OK, "{json:#}");
}

#[test]
fn a_failed_preflight_check_is_refused() {
    let mut sim = reference_sim();
    sim.running_vm = Some("windows".into());
    let before = sim.ops.len();
    let (json, code) = switch(&mut sim, ToVm);
    assert_eq!(code, exit::REFUSED, "{json:#}");
    assert_eq!(error_code(&json), "preflight");
    assert_eq!(json["started"], false);
    assert_eq!(json["verification"]["performed"], false);
    unchanged(&sim, before);
    assert_eq!(json["record"]["position"], Value::Null);

    // A program that uses the GPU.
    let mut sim = reference_sim();
    sim.start_process(5000, "game", &["195:0"]);
    let (json, code) = switch(&mut sim, ToVm);
    assert_eq!(code, exit::REFUSED, "{json:#}");
    assert_eq!(error_code(&json), "preflight");
    assert!(json["error"]["message"]
        .as_str()
        .unwrap()
        .contains("in use by game"));
}

#[test]
fn switches_must_alternate() {
    let mut sim = reference_sim();
    let (json, code) = switch(&mut sim, ToHost);
    assert_eq!(code, exit::REFUSED);
    assert_eq!(error_code(&json), "wrong_position");
    switch(&mut sim, ToVm);
    let (json, code) = switch(&mut sim, ToVm);
    assert_eq!(code, exit::REFUSED);
    assert_eq!(error_code(&json), "wrong_position");
    assert_eq!(json["record"]["position"], "vm");
}

#[test]
fn a_switch_is_refused_while_another_runs() {
    let mut sim = reference_sim();
    let lock = StateStore::new(&sim.state).lock().unwrap();
    for (direction, check_only) in [(ToVm, false), (ToVm, true)] {
        let (json, code) = call(
            &mut sim,
            direction,
            Some(&authorization(direction)),
            true,
            check_only,
        );
        assert_eq!(code, exit::REFUSED, "{json:#}");
        assert_eq!(error_code(&json), "busy");
        assert_eq!(json["record"]["switching_now"], true);
        assert!(sim.ops.is_empty());
    }
    drop(lock);
    assert_eq!(switch(&mut sim, ToVm).1, exit::OK);
}

// ---------------------------------------------------------------- failures

#[test]
fn a_failed_switch_that_rolls_back_says_so() {
    let mut sim = reference_sim();
    sim.fault_on
        .insert("bind 0000:02:00.0 vfio-pci".into(), Fault::Refused);
    let (json, code) = switch(&mut sim, ToVm);
    assert_eq!(code, exit::ROLLED_BACK, "{json:#}");
    assert_eq!(json["result"], "rolled_back");
    assert_eq!(json["started"], true);
    assert_eq!(json["succeeded"], false);
    assert_eq!(error_code(&json), "switch_failed");
    assert_eq!(json["rollback"]["attempted"], true);
    assert_eq!(json["rollback"]["succeeded"], true);
    assert_eq!(json["rollback"]["problems"], Value::Array(Vec::new()));
    assert_eq!(json["record"]["position"], "host");
    assert_eq!(json["assignment"]["owner"], "linux");
    assert_eq!(sim.not_on_host(), [""; 0]);
}

#[test]
fn a_failed_rollback_needs_attention() {
    // A failure on the way, and another one on the way back.
    let mut found = false;
    for first in 3..11 {
        for second in first + 1..first + 14 {
            let mut sim = reference_sim();
            sim.fault_at.insert(first, Fault::Refused);
            sim.fault_at.insert(second, Fault::Refused);
            let (json, code) = switch(&mut sim, ToVm);
            match json["result"].as_str().unwrap() {
                "rolled_back" => assert_eq!(code, exit::ROLLED_BACK),
                "needs_attention" => {
                    found = true;
                    assert_eq!(code, exit::NEEDS_ATTENTION, "{json:#}");
                    assert_eq!(json["rollback"]["attempted"], true);
                    assert_eq!(json["rollback"]["succeeded"], false);
                    assert_eq!(json["record"]["position"], "needs_attention");
                    assert!(json["advice"].as_array().is_some_and(|a| !a.is_empty()));
                    // Nothing more until a person has looked.
                    let (again, code) = switch(&mut sim, ToHost);
                    assert_eq!(code, exit::REFUSED);
                    assert_eq!(error_code(&again), "unfinished");
                }
                other => panic!("{first}/{second}: {other}"),
            }
        }
    }
    assert!(found);
}

#[test]
fn a_failed_verification_is_reported() {
    let mut sim = reference_sim();
    switch(&mut sim, ToVm);
    // Every check inside the sequence has already passed by now.
    sim.after.insert(
        "nvidia-smi ".into(),
        Box::new(|s| s.lose_driver("0000:02:00.1")),
    );
    let (json, code) = switch(&mut sim, ToHost);
    assert_eq!(code, exit::NEEDS_ATTENTION, "{json:#}");
    assert_eq!(json["result"], "needs_attention");
    assert_eq!(json["verification"]["performed"], true);
    assert_eq!(json["verification"]["passed"], false);
    assert!(json["verification"]["problems"][0]
        .as_str()
        .unwrap()
        .contains("no driver"));
    assert_eq!(json["record"]["position"], "needs_attention");
}

#[test]
fn a_stuck_driver_requires_a_restart() {
    let mut sim = reference_sim();
    sim.fault_on
        .insert("unbind 0000:02:00.0 nvidia".into(), Fault::Hangs);
    let (json, code) = switch(&mut sim, ToVm);
    assert_eq!(code, exit::REBOOT_REQUIRED, "{json:#}");
    assert_eq!(json["result"], "reboot_required");
    assert_eq!(error_code(&json), "driver_stuck");
    assert_eq!(json["record"]["position"], "reboot_required");
}

#[test]
fn an_interrupted_switch_is_reported_now_and_later() {
    let mut sim = reference_sim();
    sim.fault_on
        .insert("unbind 0000:02:00.0 nvidia".into(), Fault::Crash);
    let (json, code) = switch(&mut sim, ToVm);
    assert_eq!(code, exit::INTERRUPTED, "{json:#}");
    assert_eq!(json["result"], "interrupted");
    assert_eq!(json["started"], true);
    assert_eq!(json["succeeded"], false);
    assert_eq!(error_code(&json), "interrupted");
    assert_eq!(json["record"]["position"], "moving");
    // The lock was released when DynamicGPU stopped.
    assert_eq!(json["record"]["switching_now"], false);

    // A process that was killed outright cannot answer; the next call says it.
    for direction in [ToVm, ToHost] {
        let (json, code) = switch(&mut sim, direction);
        assert_eq!(code, exit::REFUSED, "{json:#}");
        assert_eq!(error_code(&json), "unfinished");
        assert!(json["error"]["message"]
            .as_str()
            .unwrap()
            .contains("interrupted"));
    }
}

/// The interactive path keeps working unchanged next to the JSON one.
#[test]
fn people_and_programs_share_the_record() {
    let mut sim = reference_sim();
    let report = sim.run(ToVm);
    assert_eq!(
        report.outcome,
        dynamicgpu_core::switching::Outcome::Completed
    );
    let (json, code) = switch(&mut sim, ToHost);
    assert_eq!(code, exit::OK, "{json:#}");
}
