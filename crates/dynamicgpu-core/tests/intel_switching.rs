//! Intel discrete GPU switching on simulated computers.
//!
//! No Intel discrete GPU has ever run this code. The simulation follows the
//! kernel source and public reports, so these tests prove the logic only.

#![allow(clippy::needless_range_loop)]

mod common;

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::time::Duration;

use common::sim::*;
use common::{Machine, AUDIO, NVME, VGA};
use dynamicgpu_core::switching::{
    Direction::{self, ToHost, ToVm},
    Outcome, Report,
};

const PORT: &str = "0000:00:06.0";
const GPU: &str = "0000:03:00.0";
/// Not function 1 of the GPU: a separate device, on another bus.
const AUD: &str = "0000:04:00.0";
const HOST: &str = "0000:00:02.0";

/// The sequence in `docs/INTEL_SWITCHING.md`.
const TO_VM: [&str; 13] = [
    "modprobe vfio",
    "modprobe vfio_iommu_type1",
    "modprobe vfio-pci",
    "power/control 0000:03:00.0 on",
    "power/control 0000:04:00.0 on",
    "driver_override 0000:03:00.0 vfio-pci",
    "driver_override 0000:04:00.0 vfio-pci",
    "unbind 0000:04:00.0 snd_hda_intel",
    "unbind 0000:03:00.0 xe",
    "bind 0000:03:00.0 vfio-pci",
    "power/control 0000:03:00.0 on",
    "bind 0000:04:00.0 vfio-pci",
    "power/control 0000:04:00.0 on",
];
const MODULES: usize = 3;

const TO_HOST: [&str; 9] = [
    "driver_override 0000:03:00.0 xe",
    "driver_override 0000:04:00.0 snd_hda_intel",
    "unbind 0000:04:00.0 vfio-pci",
    "unbind 0000:03:00.0 vfio-pci",
    "bind 0000:03:00.0 xe",
    "power/control 0000:03:00.0 on",
    "bind 0000:04:00.0 snd_hda_intel",
    "power/control 0000:03:00.0 auto",
    "power/control 0000:04:00.0 on",
];
const START: usize = 4;

// ---------------------------------------------------------------- computers

/// An Intel computer. Its mainboard sound is needed because the card's leaves.
fn intel_host(driver: &str) -> Machine {
    Machine::intel()
        .intel_igpu(driver)
        .screen(HOST, "eDP-1")
        .function(
            &["0000:00:1f.3"],
            (0x8086, 0x7a50),
            AUDIO,
            "snd_hda_intel",
            9,
        )
}

/// Both GPUs are Intel and both use `xe`.
fn arc_machine() -> Machine {
    intel_host("xe").arc_card(PORT, 1, 30)
}

fn arc_sim() -> Sim {
    Sim::new(arc_machine().fixture().clone())
}

fn with_reset(methods: &str) -> Sim {
    let machine = arc_machine().with(|m| {
        let dir = m.fixture().links[&format!("/sys/bus/pci/devices/{GPU}")].clone();
        m.file(&format!("{dir}/reset_method"), methods);
    });
    Sim::new(machine.fixture().clone())
}

fn on_vfio(mut sim: Sim) -> Sim {
    expect(&sim.run(ToVm), Outcome::Completed);
    sim.ops.clear();
    sim.asked.clear();
    sim
}

fn ready(direction: Direction) -> Sim {
    match direction {
        ToVm => arc_sim(),
        ToHost => on_vfio(arc_sim()),
    }
}

fn script(direction: Direction) -> &'static [&'static str] {
    match direction {
        ToVm => &TO_VM,
        ToHost => &TO_HOST,
    }
}

/// Every step that changes a device, in both directions.
fn device_steps() -> impl Iterator<Item = (Direction, usize)> {
    (MODULES..TO_VM.len())
        .map(|i| (ToVm, i))
        .chain((0..TO_HOST.len()).map(|i| (ToHost, i)))
}

#[track_caller]
fn expect(report: &Report, outcome: Outcome) {
    assert_eq!(report.outcome, outcome, "{report:#?}");
}

#[track_caller]
fn refused(sim: &mut Sim, direction: Direction, why: &str) {
    let before = sim.ops.len();
    let report = sim.run(direction);
    expect(&report, Outcome::Refused);
    assert!(
        report.reasons.join(" ").contains(why),
        "{:?}",
        report.reasons
    );
    assert!(sim.ops[before..].iter().all(|o| o.starts_with("modprobe")));
}

// ---------------------------------------------------------------- normal use

#[test]
fn both_directions_follow_the_documented_sequence() {
    let mut sim = arc_sim();
    for cycle in 0..3 {
        sim.ops.clear();
        expect(&sim.run(ToVm), Outcome::Completed);
        assert_eq!(sim.ops, TO_VM, "cycle {cycle}");
        assert_eq!(sim.not_on_vfio(), [""; 0]);
        for address in [GPU, AUD] {
            assert_eq!(sim.value(address, "power/control"), "on", "{address}");
        }
        sim.ops.clear();
        expect(&sim.run(ToHost), Outcome::Completed);
        assert_eq!(sim.ops, TO_HOST, "cycle {cycle}");
        assert_eq!(sim.not_on_host(), [""; 0]);
        assert_eq!(sim.driver(HOST).as_deref(), Some("xe"));
        assert_eq!(sim.cut_off, [""; 0]);
    }
}

#[test]
fn check_only_changes_nothing() {
    let mut sim = arc_sim();
    let report = sim.check(ToVm);
    expect(&report, Outcome::Ready);
    assert!(sim.ops.is_empty() && sim.saved_position().is_none());
    assert!(report.log.iter().any(|l| l.contains("forcing a VM off")));
    let mut sim = on_vfio(sim);
    expect(&sim.check(ToHost), Outcome::Ready);
    assert!(sim.ops.is_empty());
}

#[test]
fn the_gpu_driver_gets_enough_time() {
    let mut sim = on_vfio(arc_sim());
    expect(&sim.run(ToHost), Outcome::Completed);
    for op in ["unbind 0000:03:00.0 xe", "bind 0000:03:00.0 xe"] {
        assert_eq!(sim.limits[op], Duration::from_secs(60), "{op}");
    }
}

/// CPU vendor, host vendor, driver, addresses and audio layout all vary.
#[test]
fn many_layouts_complete_a_round_trip() {
    let alchemist = |m: Machine, driver: &str| {
        let (up, down, gpu) = ("0000:01:00.0", "0000:02:01.0", "0000:03:00.0");
        m.bridge(&[PORT], 0x8086, 80)
            .bridge(&[PORT, up], 0x8086, 81)
            .bridge(&[PORT, up, down], 0x8086, 82)
            .function(&[PORT, up, down, gpu], (0x8086, 0x56a0), VGA, driver, 30)
    };
    let amd = || Machine::amd().amd_igpu().screen("0000:c5:00.0", "eDP-1");
    let cases = [
        (
            "i915 host, xe card",
            intel_host("i915").arc_card(PORT, 1, 30),
            GPU,
            "xe",
            2,
        ),
        (
            "AMD computer",
            amd().arc_card(PORT, 0x40, 30),
            "0000:42:00.0",
            "xe",
            2,
        ),
        (
            "i915 for both",
            alchemist(intel_host("i915"), "i915"),
            GPU,
            "i915",
            1,
        ),
        (
            "i915 card, xe host",
            alchemist(intel_host("xe"), "i915"),
            GPU,
            "i915",
            1,
        ),
        (
            "NVIDIA host card",
            intel_host_without_gpu()
                .nvidia("0000:00:01.0", "81", 12)
                .screen("0000:81:00.0", "DP-1")
                .arc_card(PORT, 1, 30),
            GPU,
            "xe",
            2,
        ),
        (
            "two identical Arc cards",
            intel_host_without_gpu()
                .arc_card("0000:00:01.0", 0x80, 50)
                .screen("0000:82:00.0", "DP-1")
                .arc_card(PORT, 1, 30),
            GPU,
            "xe",
            2,
        ),
    ];
    for (name, machine, gpu, driver, parts) in cases {
        println!("{name}");
        let mut sim = Sim::new(machine.fixture().clone());
        assert_eq!(sim.gpu, gpu);
        assert_eq!(sim.functions().len(), parts);
        for _ in 0..2 {
            expect(&sim.run(ToVm), Outcome::Completed);
            assert_eq!(sim.not_on_vfio(), [""; 0]);
            expect(&sim.run(ToHost), Outcome::Completed);
            assert_eq!(sim.not_on_host(), [""; 0]);
            assert_eq!(sim.driver(gpu).as_deref(), Some(driver));
        }
    }
}

fn intel_host_without_gpu() -> Machine {
    Machine::intel().function(
        &["0000:00:1f.3"],
        (0x8086, 0x7a50),
        AUDIO,
        "snd_hda_intel",
        9,
    )
}

/// An NVIDIA desktop GPU also works with an AMD primary GPU.
#[test]
fn nvidia_host_with_an_amd_gpu() {
    let machine = Machine::amd()
        .nvidia("0000:00:01.0", "81", 12)
        .screen("0000:81:00.0", "DP-1")
        .amd_card(PORT, 1, 30)
        .function(
            &["0000:00:1f.3"],
            (0x1022, 0x15e3),
            AUDIO,
            "snd_hda_intel",
            9,
        );
    let mut sim = Sim::new(machine.fixture().clone());
    expect(&sim.run(ToVm), Outcome::Completed);
    expect(&sim.run(ToHost), Outcome::Completed);
    assert_eq!(sim.not_on_host(), [""; 0]);

    // Software rendering must not pass for the NVIDIA GPU.
    sim.renderer = "llvmpipe".into();
    refused(&mut sim, ToVm, "not the NVIDIA GPU");
}

// ---------------------------------------------------------------- refusals

#[test]
fn unsafe_starting_conditions_are_refused() {
    type Setup = fn(&mut Sim);
    let cases: [(&str, Setup, &str); 11] = [
        (
            "GPU open",
            |s| {
                let node = s.node_number("render");
                s.start_process(5000, "game", &[&node])
            },
            "in use by game",
        ),
        (
            "HDMI sound open",
            |s| s.start_process(5000, "wireplumber", &["116:2"]),
            "in use by wireplumber",
        ),
        (
            "firmware tool open",
            |s| {
                s.put(
                    "/sys/bus/pci/devices/0000:03:00.0/xe.mei-gscfi.1/mei/mei1/dev",
                    "240:1",
                );
                s.start_process(5000, "fwupd", &["240:1"])
            },
            "in use by fwupd",
        ),
        (
            "recovery mode",
            |s| {
                s.put(
                    "/sys/bus/pci/devices/0000:03:00.0/survivability_mode",
                    "Runtime",
                )
            },
            "firmware recovery mode",
        ),
        (
            "virtual functions",
            |s| s.put("/sys/bus/pci/devices/0000:03:00.0/sriov_numvfs", "2"),
            "virtual functions",
        ),
        (
            "VFIO rule by model",
            |s| {
                s.kernel_log
                    .push("kernel: vfio_pci: add [8086:e20b[ffffffff:ffffffff]]".into())
            },
            "claim Intel devices",
        ),
        (
            "sound through the card",
            |s| s.sink = "alsa_output.pci-0000_04_00.0.hdmi-stereo".into(),
            "through the primary GPU",
        ),
        (
            "KWin on the other Intel GPU",
            |s| s.kwin_card = "/dev/dri/card1".into(),
            "not the host GPU",
        ),
        (
            "fake isolation",
            |s| s.put("/proc/cmdline", "pcie_acs_override=downstream"),
            "pcie_acs_override",
        ),
        (
            "VM boot mode",
            |s| s.put("/proc/cmdline", "quiet dynamicgpu.mode=vm"),
            "VM mode",
        ),
        (
            "audio without driver",
            |s| s.lose_driver(AUD),
            "no Linux driver",
        ),
    ];
    for (name, setup, why) in cases {
        println!("{name}");
        let mut sim = arc_sim();
        setup(&mut sim);
        refused(&mut sim, ToVm, why);
        assert_eq!(sim.driver(GPU).as_deref(), Some("xe"), "{name}");
    }
}

/// A dock's bridges are Intel too, so its devices look like parts of the card.
#[test]
fn other_devices_behind_the_same_bridges_are_never_moved() {
    for (class, id, driver) in [
        (NVME, (0x144d, 0xa80a), "nvme"),
        (AUDIO, (0x1b21, 0x0001), "snd_hda_intel"),
        (common::USB, (0x8086, 0x15f0), "xhci_hcd"),
    ] {
        let extra = [PORT, "0000:01:00.0", "0000:02:04.0", "0000:04:00.1"];
        let machine = arc_machine().function(&extra, id, class, driver, 60);
        let mut sim = Sim::new(machine.fixture().clone());
        refused(&mut sim, ToVm, "unclear whether it belongs to the card");
        expect(&sim.check(ToVm), Outcome::Refused);
    }
}

#[test]
fn return_is_refused_while_a_vm_may_use_either_device() {
    let mut sim = on_vfio(arc_sim());
    for group in ["511:30", "511:31"] {
        sim.start_process(5000, "vmm", &[group]);
        refused(&mut sim, ToHost, "in use by vmm");
        sim.end_process(5000);
    }
    expect(&sim.run(ToHost), Outcome::Completed);
}

// ---------------------------------------------------------------- Intel behaviour

#[test]
fn damaged_firmware_is_not_mistaken_for_success() {
    for methods in ["flr", "bus"] {
        let mut sim = on_vfio(with_reset(methods));
        sim.broken_firmware = true;
        let report = sim.run(ToHost);
        expect(&report, Outcome::NeedsAttention);
        assert!(report.reasons[0].contains("firmware recovery mode"));
        // The driver attached, so there is nothing to reset or try again.
        assert_eq!(sim.ops.iter().filter(|o| *o == TO_HOST[START]).count(), 1);
        assert!(!sim.ops.iter().any(|o| o.starts_with("reset")));
    }
}

#[test]
fn audio_gets_a_second_chance_but_not_a_third() {
    let bind = TO_HOST[6];
    for (not_ready, outcome) in [(1, Outcome::Completed), (2, Outcome::NeedsAttention)] {
        let mut sim = on_vfio(arc_sim());
        sim.audio_not_ready = not_ready;
        expect(&sim.run(ToHost), outcome);
        assert_eq!(sim.ops.iter().filter(|o| *o == bind).count(), 2);
    }
}

#[test]
fn a_late_failure_is_caught() {
    let mut sim = on_vfio(arc_sim());
    sim.self_test_fails_in = Some(4);
    let report = sim.run(ToHost);
    expect(&report, Outcome::NeedsAttention);
    assert!(report.reasons[0].contains("declared wedged"));
}

#[test]
fn trouble_on_the_intel_host_gpu_is_noticed() {
    let line = "kernel: xe 0000:00:02.0: [drm] CRITICAL: Device declared wedged!";
    let mut sim = arc_sim();
    sim.after.insert(
        "bind 0000:03:00.0 vfio-pci".into(),
        Box::new(move |s| s.kernel_log.push(line.into())),
    );
    let report = sim.run(ToVm);
    assert_ne!(report.outcome, Outcome::Completed);
    assert!(report.reasons[0].contains(line));
}

// ---------------------------------------------------------------- reset

#[test]
fn only_a_trusted_reset_is_used_on_a_dead_gpu() {
    // The simulation panics if the driver is attached to a GPU that does not answer.
    for methods in ["", "bus", "pm", "bus flr", "device_specific"] {
        let mut sim = on_vfio(with_reset(methods));
        sim.kill_device(GPU);
        refused(&mut sim, ToHost, "stopped responding");
        assert_eq!(sim.desktop_damage(), [""; 0]);
    }
    let mut sim = on_vfio(with_reset("flr bus"));
    sim.kill_device(GPU);
    expect(&sim.run(ToHost), Outcome::Completed);
    assert_eq!(sim.not_on_host(), [""; 0]);

    let mut sim = on_vfio(with_reset("flr bus"));
    sim.kill_device(GPU);
    sim.reset_works = false;
    let report = sim.run(ToHost);
    expect(&report, Outcome::NeedsAttention);
    assert!(report.reasons[0].contains("still not responding"));
}

#[test]
fn a_failed_start_gets_one_reset_and_one_retry() {
    let starts = |s: &Sim| s.ops.iter().filter(|o| *o == TO_HOST[START]).count();
    let mut sim = on_vfio(with_reset("flr"));
    sim.fault_at.insert(START, Fault::Refused);
    expect(&sim.run(ToHost), Outcome::Completed);
    assert_eq!(starts(&sim), 2);

    let mut sim = on_vfio(with_reset("flr"));
    sim.fault_on.insert(TO_HOST[START].into(), Fault::Refused);
    expect(&sim.run(ToHost), Outcome::NeedsAttention);
    assert_eq!(starts(&sim), 2);

    let mut sim = on_vfio(with_reset("bus"));
    sim.fault_at.insert(START, Fault::Refused);
    let report = sim.run(ToHost);
    expect(&report, Outcome::NeedsAttention);
    assert!(report.reasons[0].contains("no safe way to reset"));
    assert_eq!(starts(&sim), 1);
}

/// The driver may reset the GPU as it leaves. VFIO must not get a dead one.
#[test]
fn a_gpu_that_dies_while_leaving_never_reaches_vfio() {
    let mut sim = arc_sim();
    sim.after
        .insert(TO_VM[8].into(), Box::new(|s| s.kill_device(GPU)));
    let report = sim.run(ToVm);
    expect(&report, Outcome::NeedsAttention);
    assert!(report.reasons[0].contains("after its driver let go"));
    assert!(!sim.ops.contains(&TO_VM[9].to_string()));
    assert_eq!(sim.desktop_damage(), [""; 0]);
}

// ---------------------------------------------------------------- failures

#[test]
fn any_failed_change_is_undone_or_reported() {
    for (direction, at) in device_steps() {
        for fault in [Fault::Refused, Fault::Ignored, Fault::ErrorAfterChange] {
            let mut sim = ready(direction);
            sim.fault_at.insert(at, fault);
            let outcome = sim.run(direction).outcome;
            let case = format!("{fault:?} at {}", script(direction)[at]);
            match (direction, outcome) {
                // Ignored writes of a value that was already there do no harm.
                (ToVm, Outcome::Completed) => {
                    assert_eq!(fault, Fault::Ignored, "{case}");
                    assert_eq!(sim.not_on_vfio(), [""; 0], "{case}");
                }
                (ToVm, Outcome::RolledBack) => {
                    assert_eq!(sim.not_on_host(), [""; 0], "{case}");
                    assert_eq!(sim.saved_position().unwrap(), "host");
                    expect(&sim.run(ToVm), Outcome::Completed);
                }
                (ToHost, Outcome::Completed) => assert_eq!(sim.not_on_host(), [""; 0], "{case}"),
                (ToHost, Outcome::NeedsAttention) => {
                    assert_eq!(sim.saved_position().unwrap(), "needs_attention", "{case}")
                }
                other => panic!("{case}: {other:?}"),
            }
            assert_eq!(sim.desktop_damage(), [""; 0], "{case}");
        }
    }
}

#[test]
fn a_hang_stops_everything() {
    for (direction, at) in device_steps() {
        let mut sim = ready(direction);
        sim.fault_at.insert(at, Fault::Hangs);
        expect(&sim.run(direction), Outcome::RebootRequired);
        assert_eq!(sim.ops.len(), at + 1);
        assert_eq!(sim.desktop_damage(), [""; 0]);
        sim.hung = false;
        refused(&mut sim, ToVm, "Restart the computer");
        refused(&mut sim, ToHost, "Restart the computer");
    }
}

#[test]
fn an_interruption_is_noticed_next_time() {
    for (direction, at) in device_steps() {
        let mut sim = ready(direction);
        sim.fault_at.insert(at, Fault::Crash);
        assert!(catch_unwind(AssertUnwindSafe(|| sim.run(direction))).is_err());
        refused(&mut sim, ToVm, "interrupted");
        refused(&mut sim, ToHost, "interrupted");
    }
}

#[test]
fn a_driver_crash_is_treated_like_a_hang() {
    for (direction, op) in [
        (ToVm, TO_VM[8]),
        (ToHost, TO_HOST[START]),
        (ToHost, TO_HOST[6]),
    ] {
        for fault in [None, Some(Fault::Refused), Some(Fault::ErrorAfterChange)] {
            if fault.is_none() && direction == ToHost {
                continue;
            }
            let mut sim = match direction {
                ToVm => with_reset("flr"),
                ToHost => on_vfio(with_reset("flr")),
            };
            if let Some(fault) = fault {
                sim.fault_on.insert(op.into(), fault);
            }
            sim.after.insert(
                op.into(),
                Box::new(|s| {
                    s.kernel_log
                        .push("kernel: BUG: unable to handle page fault for address".into())
                }),
            );
            expect(&sim.run(direction), Outcome::RebootRequired);
            let at = sim.ops.iter().position(|o| o == op).unwrap();
            assert_eq!(at + 1, sim.ops.len(), "nothing may follow a crash");
        }
    }
}

#[test]
fn a_failed_rollback_is_never_reported_as_safe() {
    for first in MODULES..TO_VM.len() {
        for second in first + 1..first + 14 {
            let mut sim = arc_sim();
            sim.fault_at.insert(first, Fault::Refused);
            sim.fault_at.insert(second, Fault::Refused);
            match sim.run(ToVm).outcome {
                Outcome::RolledBack => assert_eq!(sim.not_on_host(), [""; 0]),
                Outcome::NeedsAttention => {
                    refused(&mut sim, ToVm, "did not finish cleanly");
                }
                other => panic!("{first}/{second}: {other:?}"),
            }
            assert_eq!(sim.desktop_damage(), [""; 0]);
        }
    }
}

#[test]
fn any_unanswered_question_is_safe() {
    for direction in [ToVm, ToHost] {
        let mut plain = ready(direction);
        expect(&plain.run(direction), Outcome::Completed);
        for at in 0..plain.asked.len() {
            let question = &plain.asked[at];
            let mut sim = ready(direction);
            sim.fail_question = Some(at);
            let report = sim.run(direction);
            let case = format!("{direction:?} {at} {question}: {report:#?}");
            match report.outcome {
                Outcome::Completed => assert!(question.starts_with("virsh"), "{case}"),
                Outcome::Refused => {
                    assert!(sim.ops.iter().all(|o| o.starts_with("modprobe")), "{case}")
                }
                Outcome::RolledBack => assert_eq!(sim.not_on_host(), [""; 0], "{case}"),
                Outcome::NeedsAttention => assert!(direction == ToHost, "{case}"),
                Outcome::RebootRequired => assert!(question.contains("--after-cursor"), "{case}"),
                Outcome::Ready => panic!("{case}"),
            }
        }
    }
}

#[test]
fn no_program_is_ever_cut_off() {
    let mut sim = arc_sim();
    sim.after.insert(
        TO_VM[7].into(),
        Box::new(|s| {
            let node = s.node_number("render");
            s.start_process(5000, "game", &[&node])
        }),
    );
    expect(&sim.run(ToVm), Outcome::RolledBack);
    assert_eq!(sim.cut_off, [""; 0]);
    assert!(!sim.ops.contains(&TO_VM[8].to_string()));
    assert_eq!(sim.not_on_host(), [""; 0]);
}

#[test]
fn losing_the_desktop_stops_before_the_gpu_moves() {
    let mut sim = arc_sim();
    sim.after
        .insert(TO_VM[7].into(), Box::new(|s| s.end_process(KWIN)));
    let report = sim.run(ToVm);
    expect(&report, Outcome::RolledBack);
    assert!(report.reasons[0].contains("KWin has stopped"));
    assert!(!sim.ops.contains(&TO_VM[8].to_string()));
}
