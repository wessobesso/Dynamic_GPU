//! `dynamicgpu run` and the programs it starts, on simulated computers.
//!
//! Nothing here renders anything. Real rendering is checked by hand, as
//! recorded in docs/OFFLOAD.md.

mod common;

use std::collections::BTreeMap;
use std::fs;

use common::sim::*;
use common::{Machine, AUDIO};
use dynamicgpu_core::offload::{prepare, Launch};
use dynamicgpu_core::shared::programs::{started_on, MARKER};
use dynamicgpu_core::shared::record::StateStore;
use dynamicgpu_core::shared::system::System;
use dynamicgpu_core::status;
use dynamicgpu_core::switching::{
    Direction::{ToHost, ToVm},
    Outcome, Report,
};

const GPU: &str = "0000:02:00.0";

#[track_caller]
fn expect(report: &Report, outcome: Outcome) {
    assert_eq!(report.outcome, outcome, "{report:#?}");
}

fn launch(sim: &Sim) -> Result<Launch, String> {
    prepare(sim.root(), sim.state_dir())
}

#[track_caller]
fn refused(sim: &Sim, why: &str) {
    match launch(sim) {
        Ok(launch) => panic!("started on {}", launch.gpu),
        Err(reason) => assert!(reason.contains(why), "{reason}"),
    }
}

/// A process started by `dynamicgpu run`, or by one of its programs.
fn start_marked(sim: &mut Sim, pid: u32, name: &str, gpu: &str) {
    sim.start_process(pid, name, &[]);
    sim.put(
        &format!("/proc/{pid}/environ"),
        &format!("LANG=C\0{MARKER}={gpu}\0__NV_PRIME_RENDER_OFFLOAD=1\0"),
    );
}

#[track_caller]
fn switch_refused(sim: &mut Sim, why: &str) {
    let before = sim.ops.len();
    let report = sim.run(ToVm);
    expect(&report, Outcome::Refused);
    assert!(
        report.reasons.join(" ").contains(why),
        "{:?}",
        report.reasons
    );
    // Refused before anything was loaded or changed.
    assert_eq!(sim.ops[before..], [] as [String; 0]);
}

// ---------------------------------------------------------------- the launcher

#[test]
fn nvidia_gpu_with_linux_gets_prime_offload() {
    let sim = reference_sim();
    let launch = launch(&sim).unwrap();
    assert_eq!(launch.gpu, GPU);
    assert_eq!(launch.vendor, "NVIDIA");
    let set: BTreeMap<_, _> = launch.set.iter().cloned().collect();
    assert_eq!(set["__NV_PRIME_RENDER_OFFLOAD"], "1");
    assert_eq!(set["__GLX_VENDOR_LIBRARY_NAME"], "nvidia");
    assert_eq!(set["__VK_LAYER_NV_optimus"], "NVIDIA_only");
    assert_eq!(set[MARKER], GPU);
    for limit in [
        "VK_DRIVER_FILES",
        "VK_ICD_FILENAMES",
        "__EGL_VENDOR_LIBRARY_FILENAMES",
        "DISABLE_LAYER_NV_OPTIMUS_1",
    ] {
        assert!(launch.remove.contains(&limit.to_string()), "{limit}");
    }
    // KWin's own settings are never touched.
    for kwin in ["KWIN_DRM_DEVICES", "KWIN_RENDER_NODES"] {
        assert!(!launch.remove.iter().any(|n| n == kwin));
        assert!(!set.contains_key(kwin));
    }
}

#[test]
fn refused_while_the_vm_side_has_the_gpu() {
    let mut sim = reference_sim();
    expect(&sim.run(ToVm), Outcome::Completed);
    refused(&sim, "with the VM side");
    expect(&sim.run(ToHost), Outcome::Completed);
    assert_eq!(launch(&sim).unwrap().gpu, GPU);
}

#[test]
fn refused_when_vfio_has_the_gpu_without_a_record() {
    let mut sim = reference_sim();
    expect(&sim.run(ToVm), Outcome::Completed);
    // The record is gone, as after deleting it by hand, but VFIO still has the GPU.
    fs::remove_file(sim.state_dir().join("switch.json")).unwrap();
    refused(&sim, "with the VM side");
}

#[test]
fn refused_after_an_unfinished_switch() {
    let mut sim = reference_sim();
    expect(&sim.run(ToVm), Outcome::Completed);
    expect(&sim.run(ToHost), Outcome::Completed);
    let path = sim.state_dir().join("switch.json");
    let text = fs::read_to_string(&path).unwrap();
    fs::write(&path, text.replace("\"host\"", "\"moving\"")).unwrap();
    refused(&sim, "did not finish cleanly");
}

#[test]
fn refused_without_confirmed_roles() {
    let sim = reference_sim();
    let empty = sim.state_dir().join("elsewhere");
    let reason = prepare(sim.root(), &empty).unwrap_err();
    assert!(reason.contains("not been confirmed"), "{reason}");
}

#[test]
fn vendors_without_tested_settings_are_refused() {
    let amd = Machine::amd()
        .amd_igpu()
        .screen("0000:c5:00.0", "eDP-1")
        .amd_card("0000:00:01.1", 3, 30);
    let intel = Machine::intel()
        .intel_igpu("xe")
        .screen("0000:00:02.0", "eDP-1")
        .function(
            &["0000:00:1f.3"],
            (0x8086, 0x7a50),
            AUDIO,
            "snd_hda_intel",
            9,
        )
        .arc_card("0000:00:06.0", 3, 30);
    for (machine, vendor) in [(amd, "an AMD"), (intel, "an Intel")] {
        let sim = Sim::new(machine.fixture().clone());
        refused(
            &sim,
            &format!("cannot start programs on {vendor} primary GPU"),
        );
    }
}

// ---------------------------------------------------------------- tracking

#[test]
fn started_programs_and_their_children_block_the_switch() {
    let mut sim = reference_sim();
    start_marked(&mut sim, 4000, "GravityMark.x64", GPU);
    start_marked(&mut sim, 4001, "helper", GPU);
    switch_refused(&mut sim, "GravityMark.x64 (PID 4000), helper (PID 4001)");
    // A check-only request says the same.
    let report = sim.check(ToVm);
    expect(&report, Outcome::Refused);
    assert!(report.reasons[0].contains("dynamicgpu run"));

    // The program crashes; its child lives on and still renders.
    sim.end_process(4000);
    switch_refused(
        &mut sim,
        "still running: helper (PID 4001). Close them first.",
    );
    sim.end_process(4001);
    expect(&sim.run(ToVm), Outcome::Completed);
}

#[test]
fn unrelated_programs_are_not_mistaken_for_started_ones() {
    let mut sim = reference_sim();
    // Ordinary programs, one with the PRIME settings typed in by hand.
    sim.start_process(4100, "firefox", &[]);
    sim.start_process(4101, "glxgears", &[]);
    sim.put("/proc/4101/environ", "__NV_PRIME_RENDER_OFFLOAD=1\0");
    // The mark inside another value, and the mark for another GPU.
    sim.start_process(4102, "sh", &[]);
    sim.put(
        "/proc/4102/environ",
        &format!("NOTE={MARKER}={GPU}\0{MARKER}={GPU}x\0"),
    );
    start_marked(&mut sim, 4103, "vkcube", "0000:09:00.0");
    let search = started_on(sim.root(), GPU);
    assert_eq!(search.programs, []);
    assert!(search.complete);
    expect(&sim.run(ToVm), Outcome::Completed);
}

#[test]
fn a_process_that_cannot_be_inspected_blocks_the_switch() {
    let mut sim = reference_sim();
    sim.start_process(4200, "secret", &[]);
    let environ = System::root(&sim).path("/proc/4200/environ");
    fs::remove_file(&environ).unwrap();
    // Reading it fails, but not because the process has gone.
    fs::create_dir(&environ).unwrap();
    switch_refused(&mut sim, "could not be inspected");
}

#[test]
fn status_lists_started_programs() {
    let mut sim = reference_sim();
    start_marked(&mut sim, 4300, "furmark", GPU);
    let state = sim.state_dir().to_path_buf();
    let now = status::read(sim.root(), &state).unwrap();
    assert_eq!(now.started.programs.len(), 1);
    assert_eq!(now.started.programs[0].name, "furmark");
    sim.end_process(4300);
    let now = status::read(sim.root(), &state).unwrap();
    assert_eq!(now.started.programs, []);
}

// ---------------------------------------------------------------- the lock

#[test]
fn launching_and_switching_exclude_each_other() {
    let sim = reference_sim();
    let store = StateStore::new(sim.state_dir().join("locks"));
    // No switch has ever run: nothing to wait for.
    assert!(store.hold_shared().unwrap().is_none());

    let switching = store.lock().unwrap();
    let error = store.hold_shared().unwrap_err().to_string();
    assert!(error.contains("A switch is running"), "{error}");
    drop(switching);

    let launching = store.hold_shared().unwrap().unwrap();
    // Two launches at once are fine; a switch waits for both.
    let other = store.hold_shared().unwrap().unwrap();
    assert!(store.lock().is_err());
    drop((launching, other));
    assert!(store.lock().is_ok());
}
