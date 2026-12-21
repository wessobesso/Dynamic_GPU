//! AMD switching on simulated computers.
//!
//! No AMD GPU has ever run this code. The simulation follows the kernel source
//! and public reports, so these tests prove the logic and nothing about a GPU.

#![allow(clippy::needless_range_loop)]

mod common;

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::time::Duration;

use common::sim::*;
use common::{Machine, AUDIO, USB, VGA};
use dynamicgpu_core::switching::{
    Direction::{self, ToHost, ToVm},
    Outcome, Report,
};

const PORT: &str = "0000:00:01.1";
const GPU: &str = "0000:03:00.0";
const AUD: &str = "0000:03:00.1";
const USBC: &str = "0000:03:00.2";
const HOST: &str = "0000:c5:00.0";

/// The sequence in `docs/AMD_SWITCHING.md`.
const TO_VM: [&str; 18] = [
    "modprobe vfio",
    "modprobe vfio_iommu_type1",
    "modprobe vfio-pci",
    "power/control 0000:03:00.0 on",
    "power/control 0000:03:00.1 on",
    "power/control 0000:03:00.2 on",
    "driver_override 0000:03:00.0 vfio-pci",
    "driver_override 0000:03:00.1 vfio-pci",
    "driver_override 0000:03:00.2 vfio-pci",
    "unbind 0000:03:00.2 xhci_hcd",
    "unbind 0000:03:00.1 snd_hda_intel",
    "unbind 0000:03:00.0 amdgpu",
    "bind 0000:03:00.0 vfio-pci",
    "power/control 0000:03:00.0 on",
    "bind 0000:03:00.1 vfio-pci",
    "power/control 0000:03:00.1 on",
    "bind 0000:03:00.2 vfio-pci",
    "power/control 0000:03:00.2 on",
];
const MODULES: usize = 3;

const TO_HOST: [&str; 13] = [
    "driver_override 0000:03:00.0 amdgpu",
    "driver_override 0000:03:00.1 snd_hda_intel",
    "driver_override 0000:03:00.2 xhci_hcd",
    "unbind 0000:03:00.2 vfio-pci",
    "unbind 0000:03:00.1 vfio-pci",
    "unbind 0000:03:00.0 vfio-pci",
    "bind 0000:03:00.0 amdgpu",
    "power/control 0000:03:00.0 on",
    "bind 0000:03:00.1 snd_hda_intel",
    "bind 0000:03:00.2 xhci_hcd",
    "power/control 0000:03:00.0 auto",
    "power/control 0000:03:00.1 on",
    "power/control 0000:03:00.2 auto",
];
const START: usize = 6;

// ---------------------------------------------------------------- computers

/// AMD processor and integrated GPU with an RX 9070: both GPUs use amdgpu.
fn amd_machine() -> Machine {
    Machine::amd()
        .amd_igpu()
        .screen(HOST, "eDP-1")
        .amd_card(PORT, 1, 30)
}

fn amd_sim() -> Sim {
    Sim::new(amd_machine().fixture().clone())
}

/// The same computer, whose GPU offers the given reset methods.
fn with_reset(methods: &str) -> Sim {
    let machine = amd_machine().with(|m| set(m, GPU, "reset_method", methods));
    Sim::new(machine.fixture().clone())
}

fn set(m: &mut Machine, address: &str, name: &str, value: &str) {
    let dir = m.fixture().links[&format!("/sys/bus/pci/devices/{address}")].clone();
    m.file(&format!("{dir}/{name}"), value);
}

fn on_vfio(mut sim: Sim) -> Sim {
    expect(&sim.run(ToVm), Outcome::Completed);
    sim.ops.clear();
    sim.asked.clear();
    sim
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
    assert_eq!(changes(&sim.ops[before..]), [""; 0]);
}

fn changes(ops: &[String]) -> Vec<&String> {
    ops.iter().filter(|o| !o.starts_with("modprobe")).collect()
}

// ---------------------------------------------------------------- normal use

#[test]
fn both_directions_follow_the_documented_sequence() {
    let mut sim = amd_sim();
    for cycle in 0..3 {
        sim.ops.clear();
        expect(&sim.run(ToVm), Outcome::Completed);
        assert_eq!(sim.ops, TO_VM, "cycle {cycle}");
        assert_eq!(sim.not_on_vfio(), [""; 0]);
        for address in [GPU, AUD, USBC] {
            assert_eq!(sim.value(address, "power/control"), "on", "{address}");
        }

        sim.ops.clear();
        expect(&sim.run(ToHost), Outcome::Completed);
        assert_eq!(sim.ops, TO_HOST, "cycle {cycle}");
        assert_eq!(sim.not_on_host(), [""; 0]);
        assert_eq!(sim.driver(HOST).as_deref(), Some("amdgpu"));
        assert_eq!(sim.cut_off, [""; 0]);
    }
}

#[test]
fn check_only_changes_nothing() {
    let mut sim = amd_sim();
    let report = sim.check(ToVm);
    expect(&report, Outcome::Ready);
    assert!(sim.ops.is_empty() && sim.saved_position().is_none());
    assert!(report
        .log
        .iter()
        .any(|l| l.contains("does not always come back")));
    let mut sim = on_vfio(sim);
    expect(&sim.check(ToHost), Outcome::Ready);
    assert!(sim.ops.is_empty());
}

#[test]
fn amdgpu_gets_enough_time() {
    let mut sim = on_vfio(amd_sim());
    expect(&sim.run(ToHost), Outcome::Completed);
    for op in ["unbind 0000:03:00.0 amdgpu", "bind 0000:03:00.0 amdgpu"] {
        assert_eq!(sim.limits[op], Duration::from_secs(60), "{op}");
    }
}

/// Addresses, functions, slots, groups and reset methods all differ by card.
#[test]
fn many_layouts_complete_a_round_trip() {
    let amd = || Machine::amd().amd_igpu().screen(HOST, "eDP-1");
    let intel = || {
        Machine::intel()
            .intel_igpu("i915")
            .screen("0000:00:02.0", "eDP-1")
            .function(
                &["0000:00:1f.3"],
                (0x8086, 0x7a50),
                AUDIO,
                "snd_hda_intel",
                9,
            )
    };
    let old = |m: Machine, gpu: &str, functions: &[(u16, u32, &str)]| {
        // Older cards sit directly on the slot and share one IOMMU group.
        let slot = gpu.strip_suffix('0').unwrap();
        let mut m = m.bridge(&[PORT], 0x1022, 80).function(
            &[PORT, gpu],
            (0x1002, 0x73ff),
            VGA,
            "amdgpu",
            30,
        );
        for (i, (id, class, driver)) in functions.iter().enumerate() {
            let address = format!("{slot}{}", i + 1);
            m = m.function(&[PORT, &address], (0x1002, *id), *class, driver, 30);
        }
        m
    };
    let sound = (0xab28, AUDIO, "snd_hda_intel");
    let cases = [
        ("AMD and AMD", amd().amd_card(PORT, 1, 30), GPU, 3),
        (
            "Intel and AMD",
            intel().amd_card("0000:00:06.0", 0x2a, 30),
            "0000:2c:00.0",
            3,
        ),
        (
            "GPU only",
            old(amd(), "0000:01:00.0", &[]),
            "0000:01:00.0",
            1,
        ),
        (
            "one IOMMU group",
            old(amd(), "0000:0b:00.0", &[sound]),
            "0000:0b:00.0",
            2,
        ),
        (
            "USB-C with its controller",
            old(
                amd(),
                "0000:0b:00.0",
                &[
                    sound,
                    (0x73a6, USB, "xhci_hcd"),
                    (0x73a4, 0x0c8000, "i2c-designware-pci"),
                ],
            ),
            "0000:0b:00.0",
            4,
        ),
        (
            "host GPU on a lower bus",
            Machine::amd()
                .amd_card("0000:00:02.1", 1, 40)
                .screen("0000:03:00.0", "DP-1")
                .amd_card("0000:00:01.1", 0xe0, 30),
            "0000:e2:00.0",
            3,
        ),
        (
            "identical cards, host on a higher bus",
            Machine::amd()
                .amd_card("0000:00:02.1", 0xe0, 40)
                .screen("0000:e2:00.0", "DP-1")
                .amd_card("0000:00:01.1", 1, 30),
            "0000:03:00.0",
            3,
        ),
    ];
    for (name, machine, gpu, functions) in cases {
        println!("{name}");
        let mut sim = Sim::new(machine.fixture().clone());
        assert_eq!(sim.gpu, gpu, "{name}");
        assert_eq!(sim.functions().len(), functions, "{name}");
        for _ in 0..2 {
            expect(&sim.run(ToVm), Outcome::Completed);
            assert_eq!(sim.not_on_vfio(), [""; 0], "{name}");
            expect(&sim.run(ToHost), Outcome::Completed);
            assert_eq!(sim.not_on_host(), [""; 0], "{name}");
        }
    }
}

/// The AMD platform and host parts also serve an NVIDIA primary GPU.
#[test]
fn amd_host_with_an_nvidia_gpu_uses_the_nvidia_sequence() {
    let machine = Machine::amd()
        .amd_igpu()
        .screen(HOST, "eDP-1")
        .nvidia(PORT, "01", 12);
    let mut sim = Sim::new(machine.fixture().clone());
    expect(&sim.run(ToVm), Outcome::Completed);
    assert_eq!(sim.ops[3], "driver_override 0000:01:00.0 vfio-pci");
    assert_eq!(sim.not_on_vfio(), [""; 0]);
    expect(&sim.run(ToHost), Outcome::Completed);
    assert_eq!(sim.not_on_host(), [""; 0]);
}

#[test]
fn a_new_card_number_after_returning_is_fine() {
    let mut sim = amd_sim();
    let before = sim.node_number("card");
    expect(&sim.run(ToVm), Outcome::Completed);
    expect(&sim.run(ToHost), Outcome::Completed);
    assert_ne!(sim.node_number("card"), before);
    // The new number is the one that counts for later checks.
    let now = sim.node_number("render");
    sim.start_process(5000, "game", &[&now]);
    refused(&mut sim, ToVm, "in use by game");
}

// ---------------------------------------------------------------- refusals

#[test]
fn unsafe_starting_conditions_are_refused() {
    type Setup = fn(&mut Sim);
    let cases: [(&str, Setup, &str); 17] = [
        (
            "GPU open",
            |s| {
                let node = s.node_number("render");
                s.start_process(5000, "game", &[&node])
            },
            "in use by game",
        ),
        (
            "compute program",
            |s| s.start_process(5000, "ollama", &["234:0"]),
            "/dev/kfd",
        ),
        (
            "HDMI sound open",
            |s| s.start_process(5000, "wireplumber", &["116:2"]),
            "in use by wireplumber",
        ),
        (
            "hidden process",
            |s| s.put("/proc/5000/comm", "secret"),
            "could not be inspected",
        ),
        (
            "QEMU",
            |s| s.start_process(5000, "qemu-system-x86", &[]),
            "virtual machine is running",
        ),
        (
            "VM boot mode",
            |s| s.put("/proc/cmdline", "quiet dynamicgpu.mode=vm"),
            "VM mode",
        ),
        (
            "fake isolation",
            |s| s.put("/proc/cmdline", "pcie_acs_override=downstream"),
            "pcie_acs_override",
        ),
        (
            "KWin on the other AMD GPU",
            |s| s.kwin_card = "/dev/dri/card1".into(),
            "not the host GPU",
        ),
        (
            "KWin not restricted",
            |s| s.kwin_card = String::new(),
            "no fixed GPU",
        ),
        (
            "KWin started on both",
            |s| s.kwin_started_with = "/dev/dri/card0:/dev/dri/card1".into(),
            "not the host GPU",
        ),
        (
            "software rendering",
            |s| s.renderer = "llvmpipe".into(),
            "not the AMD GPU",
        ),
        (
            "sound through the GPU",
            |s| s.sink = "alsa_output.pci-0000_03_00.1.hdmi-stereo".into(),
            "through the primary GPU",
        ),
        (
            // This would take the host GPU too, if it is the same model.
            "VFIO rule by model",
            |s| {
                s.kernel_log
                    .push("kernel: vfio_pci: add [1002:7550[ffffffff:ffffffff]]".into())
            },
            "claim AMD devices",
        ),
        (
            "USB disk on the card",
            |s| {
                let hub = "/sys/bus/pci/devices/0000:03:00.2/usb9";
                s.put(&format!("{hub}/9-0:1.0/bInterfaceClass"), "09");
                s.put(&format!("{hub}/9-1/product"), "Portable SSD")
            },
            "Unplug Portable SSD",
        ),
        (
            "linked GPUs",
            |s| {
                s.put(
                    "/sys/bus/pci/devices/0000:03:00.0/xgmi_hive_info/xgmi_hive_id",
                    "1",
                )
            },
            "linked to another GPU",
        ),
        (
            "virtual functions",
            |s| s.put("/sys/bus/pci/devices/0000:03:00.0/sriov_numvfs", "2"),
            "virtual functions",
        ),
        (
            "function without driver",
            |s| s.lose_driver(USBC),
            "no Linux driver",
        ),
    ];
    for (name, setup, why) in cases {
        println!("{name}");
        let mut sim = amd_sim();
        setup(&mut sim);
        refused(&mut sim, ToVm, why);
        assert_eq!(sim.driver(GPU).as_deref(), Some("amdgpu"), "{name}");
    }
    // An empty USB-C port is not a reason to refuse.
    let mut sim = amd_sim();
    let port = "/sys/bus/pci/devices/0000:03:00.2/usb9/9-0:1.0/bInterfaceClass";
    sim.put(port, "09");
    expect(&sim.run(ToVm), Outcome::Completed);
}

#[test]
fn a_program_on_the_host_gpu_is_not_a_reason_to_refuse() {
    let mut sim = amd_sim();
    sim.start_process(5000, "browser", &["226:128", "226:0"]);
    expect(&sim.run(ToVm), Outcome::Completed);
}

#[test]
fn return_is_refused_while_a_vm_may_use_the_gpu() {
    let mut sim = on_vfio(amd_sim());
    // Each function has its own group here. Holding any of them counts.
    for group in ["511:30", "511:31", "511:32"] {
        sim.start_process(5000, "vmm", &[group]);
        refused(&mut sim, ToHost, "in use by vmm");
        sim.end_process(5000);
    }
    expect(&sim.run(ToHost), Outcome::Completed);
}

// ---------------------------------------------------------------- reset

#[test]
fn a_dead_gpu_is_never_started() {
    // The simulation panics if amdgpu is attached to a GPU that does not answer.
    for methods in ["", "bus", "pm", "pm bus", "bus flr"] {
        let mut sim = on_vfio(with_reset(methods));
        sim.kill_device(GPU);
        refused(&mut sim, ToHost, "stopped responding");
        assert_eq!(sim.saved_position().unwrap(), "vm");
        assert_eq!(sim.desktop_damage(), [""; 0]);
    }
}

#[test]
fn a_dead_gpu_is_reset_when_that_is_safe() {
    for methods in ["device_specific", "flr bus", "device_specific pm bus"] {
        let mut sim = on_vfio(with_reset(methods));
        sim.kill_device(GPU);
        expect(&sim.run(ToHost), Outcome::Completed);
        assert_eq!(sim.not_on_host(), [""; 0]);
        let resets = sim.ops.iter().filter(|o| o.starts_with("reset")).count();
        assert_eq!(resets, 1);

        let mut sim = on_vfio(with_reset(methods));
        sim.kill_device(GPU);
        sim.reset_works = false;
        let report = sim.run(ToHost);
        expect(&report, Outcome::NeedsAttention);
        assert!(report.reasons[0].contains("still not responding"));
        assert_eq!(sim.driver(GPU), None);
    }
}

#[test]
fn a_failed_start_gets_one_reset_and_one_retry() {
    let starts = |s: &Sim| s.ops.iter().filter(|o| *o == TO_HOST[START]).count();

    let mut sim = on_vfio(with_reset("device_specific"));
    sim.fault_at.insert(START, Fault::Refused);
    expect(&sim.run(ToHost), Outcome::Completed);
    assert_eq!(starts(&sim), 2);
    assert_eq!(sim.not_on_host(), [""; 0]);

    let mut sim = on_vfio(with_reset("device_specific"));
    sim.fault_on.insert(TO_HOST[START].into(), Fault::Refused);
    expect(&sim.run(ToHost), Outcome::NeedsAttention);
    assert_eq!(starts(&sim), 2);

    // Without a safe reset there is no second try.
    for methods in ["", "bus", "pm bus"] {
        let mut sim = on_vfio(with_reset(methods));
        sim.fault_at.insert(START, Fault::Refused);
        let report = sim.run(ToHost);
        expect(&report, Outcome::NeedsAttention);
        assert!(report.reasons[0].contains("no safe way to reset"));
        assert_eq!(starts(&sim), 1);
        assert!(!sim.ops.iter().any(|o| o.starts_with("reset")));
    }
}

#[test]
fn a_failed_or_stuck_reset_is_reported() {
    for (fault, outcome) in [
        (Fault::Refused, Outcome::NeedsAttention),
        (Fault::Ignored, Outcome::NeedsAttention),
        (Fault::Hangs, Outcome::RebootRequired),
    ] {
        let mut sim = on_vfio(with_reset("flr"));
        sim.kill_device(GPU);
        sim.fault_on.insert("reset 0000:03:00.0 1".into(), fault);
        expect(&sim.run(ToHost), outcome);
        assert_eq!(sim.driver(GPU), None);
    }
}

#[test]
fn a_gpu_that_dies_on_the_way_to_vfio_is_noticed() {
    let mut sim = amd_sim();
    sim.after.insert(
        "bind 0000:03:00.0 vfio-pci".into(),
        Box::new(|s| s.kill_device(GPU)),
    );
    let report = sim.run(ToVm);
    expect(&report, Outcome::NeedsAttention);
    assert!(report.reasons[0].contains("stopped responding"));
    assert_eq!(sim.desktop_damage(), [""; 0]);
}

// ---------------------------------------------------------------- failures

#[test]
fn any_failed_change_rolls_back_to_linux() {
    for at in MODULES..TO_VM.len() {
        for fault in [Fault::Refused, Fault::Ignored, Fault::ErrorAfterChange] {
            let mut sim = amd_sim();
            sim.fault_at.insert(at, fault);
            let report = sim.run(ToVm);
            let case = format!("{fault:?} at {}", TO_VM[at]);
            if at == 4 && fault == Fault::Ignored {
                // It was already "on", so ignoring the write does no harm.
                expect(&report, Outcome::Completed);
                continue;
            }
            assert_eq!(report.outcome, Outcome::RolledBack, "{case}: {report:#?}");
            assert_eq!(sim.not_on_host(), [""; 0], "{case}");
            assert_eq!(sim.saved_position().unwrap(), "host", "{case}");
            expect(&sim.run(ToVm), Outcome::Completed);
        }
    }
}

#[test]
fn a_hang_stops_everything() {
    for direction in [ToVm, ToHost] {
        let script: &[&str] = if direction == ToVm { &TO_VM } else { &TO_HOST };
        for at in 0..script.len() {
            if script[at].contains("modprobe") {
                continue;
            }
            let mut sim = match direction {
                ToVm => amd_sim(),
                ToHost => on_vfio(amd_sim()),
            };
            sim.fault_at.insert(at, Fault::Hangs);
            // The simulation panics if anything is changed after the hang.
            expect(&sim.run(direction), Outcome::RebootRequired);
            assert_eq!(sim.ops.len(), at + 1);
            assert_eq!(sim.desktop_damage(), [""; 0]);
            sim.hung = false;
            refused(&mut sim, ToVm, "Restart the computer");
            refused(&mut sim, ToHost, "Restart the computer");
        }
    }
}

/// A crashed driver ends the write with an ordinary error but keeps its locks.
#[test]
fn a_driver_crash_is_treated_like_a_hang() {
    let crashes = [
        "kernel: BUG: kernel NULL pointer dereference, address: 0000000000000008",
        "kernel: Oops: general protection fault, probably for non-canonical address",
        "kernel: INFO: task sh:4242 blocked for more than 122 seconds.",
    ];
    for crash in crashes {
        for (direction, op) in [
            (ToVm, "unbind 0000:03:00.0 amdgpu"),
            (ToHost, "bind 0000:03:00.0 amdgpu"),
            (ToHost, "bind 0000:03:00.1 snd_hda_intel"),
        ] {
            for fault in [Fault::Refused, Fault::ErrorAfterChange] {
                let mut sim = match direction {
                    ToVm => with_reset("flr"),
                    ToHost => on_vfio(with_reset("flr")),
                };
                sim.fault_on.insert(op.into(), fault);
                sim.after.insert(
                    op.into(),
                    Box::new(move |s| s.kernel_log.push(crash.into())),
                );
                expect(&sim.run(direction), Outcome::RebootRequired);
                let at = sim.ops.iter().position(|o| o == op).unwrap();
                assert_eq!(at + 1, sim.ops.len(), "nothing may follow a crash");
            }
        }
    }
    // Even when the write itself reports success.
    let mut sim = amd_sim();
    sim.after.insert(
        "unbind 0000:03:00.0 amdgpu".into(),
        Box::new(move |s| s.kernel_log.push(crashes[0].into())),
    );
    expect(&sim.run(ToVm), Outcome::RebootRequired);
    assert_eq!(sim.ops.last().unwrap(), "unbind 0000:03:00.0 amdgpu");
}

#[test]
fn a_failed_rollback_is_never_reported_as_safe() {
    for first in MODULES..TO_VM.len() {
        for second in first + 1..first + 18 {
            let mut sim = amd_sim();
            sim.fault_at.insert(first, Fault::Refused);
            sim.fault_at.insert(second, Fault::Refused);
            match sim.run(ToVm).outcome {
                Outcome::RolledBack => assert_eq!(sim.not_on_host(), [""; 0]),
                Outcome::NeedsAttention => {
                    assert_eq!(sim.saved_position().unwrap(), "needs_attention");
                    refused(&mut sim, ToVm, "did not finish cleanly");
                }
                other => panic!("{first}/{second}: {other:?}"),
            }
            assert_eq!(sim.desktop_damage(), [""; 0]);
        }
    }
}

#[test]
fn a_failed_return_is_reported() {
    for at in 0..TO_HOST.len() {
        for fault in [Fault::Refused, Fault::Ignored, Fault::ErrorAfterChange] {
            let mut sim = on_vfio(amd_sim());
            sim.fault_at.insert(at, fault);
            match sim.run(ToHost).outcome {
                Outcome::Completed => assert_eq!(sim.not_on_host(), [""; 0]),
                Outcome::NeedsAttention => {
                    assert_eq!(sim.saved_position().unwrap(), "needs_attention")
                }
                other => panic!("{fault:?} at {at}: {other:?}"),
            }
            assert_eq!(sim.desktop_damage(), [""; 0]);
        }
    }
}

#[test]
fn any_unanswered_question_is_safe() {
    for direction in [ToVm, ToHost] {
        let fresh = || match direction {
            ToVm => amd_sim(),
            ToHost => on_vfio(amd_sim()),
        };
        let mut plain = fresh();
        expect(&plain.run(direction), Outcome::Completed);
        for at in 0..plain.asked.len() {
            let question = &plain.asked[at];
            let mut sim = fresh();
            sim.fail_question = Some(at);
            let report = sim.run(direction);
            let case = format!("{direction:?} {at} {question}: {report:#?}");
            match report.outcome {
                Outcome::Completed => assert!(question.starts_with("virsh"), "{case}"),
                Outcome::Refused => assert!(changes(&sim.ops).is_empty(), "{case}"),
                Outcome::RolledBack => {
                    assert!(direction == ToVm, "{case}");
                    assert_eq!(sim.not_on_host(), [""; 0], "{case}");
                }
                Outcome::NeedsAttention => assert!(direction == ToHost, "{case}"),
                // Right after amdgpu let go, not knowing means stopping.
                Outcome::RebootRequired => {
                    assert!(question.contains("--after-cursor"), "{case}")
                }
                Outcome::Ready => panic!("{case}"),
            }
        }
    }
}

#[test]
fn an_interruption_is_noticed_next_time() {
    for direction in [ToVm, ToHost] {
        let script: &[&str] = if direction == ToVm { &TO_VM } else { &TO_HOST };
        for at in 0..script.len() {
            if script[at].contains("modprobe") {
                continue;
            }
            let mut sim = match direction {
                ToVm => amd_sim(),
                ToHost => on_vfio(amd_sim()),
            };
            sim.fault_at.insert(at, Fault::Crash);
            assert!(catch_unwind(AssertUnwindSafe(|| sim.run(direction))).is_err());
            refused(&mut sim, ToVm, "interrupted");
            refused(&mut sim, ToHost, "interrupted");
        }
    }
}

// ---------------------------------------------------------------- surprises

#[test]
fn no_program_is_ever_cut_off() {
    let mut sim = amd_sim();
    sim.after.insert(
        "unbind 0000:03:00.1 snd_hda_intel".into(),
        Box::new(|s| {
            let node = s.node_number("render");
            s.start_process(5000, "game", &[&node])
        }),
    );
    expect(&sim.run(ToVm), Outcome::RolledBack);
    assert_eq!(sim.cut_off, [""; 0]);
    assert!(!sim.ops.contains(&"unbind 0000:03:00.0 amdgpu".to_string()));
    assert_eq!(sim.not_on_host(), [""; 0]);
}

#[test]
fn losing_the_desktop_stops_before_the_gpu_moves() {
    type Surprise = fn(&mut Sim);
    let cases: [(&str, Surprise); 3] = [
        ("KWin has stopped", |s| s.end_process(KWIN)),
        // Same driver and same renderer name, but the wrong GPU.
        ("not the host GPU", |s| {
            s.kwin_card = "/dev/dri/card1".into()
        }),
        ("kwin_wayland is using the primary GPU", |s| {
            let node = s.node_number("card");
            s.start_process(KWIN, "kwin_wayland", &["226:0", &node])
        }),
    ];
    for (why, surprise) in cases {
        let mut sim = amd_sim();
        sim.after.insert(
            "unbind 0000:03:00.1 snd_hda_intel".into(),
            Box::new(surprise),
        );
        let report = sim.run(ToVm);
        expect(&report, Outcome::RolledBack);
        assert!(report.reasons[0].contains(why), "{:?}", report.reasons);
        assert!(!sim.ops.contains(&"unbind 0000:03:00.0 amdgpu".to_string()));
    }
}

#[test]
fn trouble_on_the_host_gpu_is_noticed() {
    // Both GPUs log as "amdgpu". The host GPU's line has another address.
    let line = "kernel: amdgpu 0000:c5:00.0: ib ring test failed (-110).";
    let mut sim = on_vfio(amd_sim());
    sim.after.insert(
        "bind 0000:03:00.0 amdgpu".into(),
        Box::new(move |s| s.kernel_log.push(line.into())),
    );
    let report = sim.run(ToHost);
    expect(&report, Outcome::NeedsAttention);
    assert!(report.reasons[0].contains(line));
}

#[test]
fn a_late_self_test_failure_is_caught() {
    let mut sim = on_vfio(amd_sim());
    sim.self_test_fails_in = Some(4);
    let report = sim.run(ToHost);
    expect(&report, Outcome::NeedsAttention);
    assert!(report.reasons[0].contains("ib ring test failed"));
}

#[test]
fn a_gpu_without_memory_or_display_is_not_accepted() {
    let mut sim = on_vfio(amd_sim());
    sim.after.insert(
        "bind 0000:03:00.0 amdgpu".into(),
        Box::new(|s| s.put("/sys/bus/pci/devices/0000:03:00.0/mem_info_vram_total", "0")),
    );
    let report = sim.run(ToHost);
    expect(&report, Outcome::NeedsAttention);
    assert!(report.reasons[0].contains("without its video memory"));

    let mut sim = on_vfio(amd_sim());
    sim.display_delay = 60;
    let report = sim.run(ToHost);
    expect(&report, Outcome::NeedsAttention);
    assert!(report.reasons[0].contains("did not appear"));
}
