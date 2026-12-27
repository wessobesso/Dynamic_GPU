//! NVIDIA switching on simulated computers.
//!
//! Nothing here touches a real device, and passing proves nothing about one.

#![allow(clippy::needless_range_loop)]

mod common;

use std::fs;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::time::Duration;

use common::sim::*;
use common::{AUDIO, USB};
use dynamicgpu_core::switching::{
    switch,
    Direction::{ToHost, ToVm},
    Outcome, Report, Request,
};

const GPU: &str = "0000:02:00.0";
const AUD: &str = "0000:02:00.1";

/// The changes made by `_run_nvidia_to_vfio_once.sh`, with their line numbers.
const SCRIPT_TO_VM: [&str; 11] = [
    "modprobe vfio",                         // 504
    "modprobe vfio_iommu_type1",             // 505
    "modprobe vfio-pci",                     // 506
    "driver_override 0000:02:00.0 vfio-pci", // 530
    "driver_override 0000:02:00.1 vfio-pci", // 531
    "power/control 0000:02:00.0 on",         // 534
    "power/control 0000:02:00.1 on",         // 535
    "unbind 0000:02:00.1 snd_hda_intel",     // 543
    "bind 0000:02:00.1 vfio-pci",            // 560
    "unbind 0000:02:00.0 nvidia",            // 584
    "bind 0000:02:00.0 vfio-pci",            // 593
];

/// The changes made by `_run_vfio_to_nvidia_once.sh`.
const SCRIPT_TO_HOST: [&str; 11] = [
    "driver_override 0000:02:00.0 nvidia",        // 429
    "driver_override 0000:02:00.1 snd_hda_intel", // 430
    "power/control 0000:02:00.0 on",              // 431
    "power/control 0000:02:00.1 on",              // 432
    "unbind 0000:02:00.1 vfio-pci",               // 434
    "unbind 0000:02:00.0 vfio-pci",               // 439
    "bind 0000:02:00.0 nvidia",                   // 444
    "nvidia-modprobe -c0 -u",                     // 454
    "bind 0000:02:00.1 snd_hda_intel",            // 459
    "power/control 0000:02:00.0 auto",            // 467
    "power/control 0000:02:00.1 on",              // 468, saved value
];

#[track_caller]
fn expect(report: &Report, outcome: Outcome) {
    assert_eq!(report.outcome, outcome, "{:#?}", report);
}

#[track_caller]
fn refused(sim: &mut Sim, direction: dynamicgpu_core::switching::Direction, why: &str) {
    let before = sim.ops.len();
    let report = sim.run(direction);
    expect(&report, Outcome::Refused);
    assert!(
        report.reasons.join(" ").contains(why),
        "{:?}",
        report.reasons
    );
    let changed: Vec<_> = sim.ops[before..]
        .iter()
        .filter(|o| !o.starts_with("modprobe"))
        .collect();
    assert!(changed.is_empty(), "{changed:?}");
}

/// A simulation already switched to the VM side, with its history cleared.
fn on_vfio() -> Sim {
    let mut sim = reference_sim();
    expect(&sim.run(ToVm), Outcome::Completed);
    sim.ops.clear();
    sim.asked.clear();
    sim
}

// ---------------------------------------------------------------- normal use

#[test]
fn both_directions_repeat_the_script_sequence() {
    let mut sim = reference_sim();
    for cycle in 0..3 {
        sim.ops.clear();
        expect(&sim.run(ToVm), Outcome::Completed);
        assert_eq!(sim.ops, SCRIPT_TO_VM, "cycle {cycle}");
        assert_eq!(sim.not_on_vfio(), [""; 0]);
        assert_eq!(sim.saved_position().unwrap(), "vm");

        sim.ops.clear();
        expect(&sim.run(ToHost), Outcome::Completed);
        assert_eq!(sim.ops, SCRIPT_TO_HOST, "cycle {cycle}");
        assert_eq!(sim.not_on_host(), [""; 0]);
        assert_eq!(sim.saved_position().unwrap(), "host");
    }
}

#[test]
fn waits_match_the_scripts() {
    let mut sim = on_vfio();
    expect(&sim.run(ToHost), Outcome::Completed);
    for (op, limit) in &sim.limits {
        if op.starts_with("bind") || op.starts_with("unbind") {
            let want = if op == "bind 0000:02:00.0 nvidia" {
                30
            } else {
                15
            };
            assert_eq!(*limit, Duration::from_secs(want), "{op}");
        }
    }
}

#[test]
fn check_only_changes_nothing() {
    let mut sim = reference_sim();
    expect(&sim.check(ToVm), Outcome::Ready);
    assert!(sim.ops.is_empty() && sim.saved_position().is_none());
    assert!(!sim.state.join("logs").exists());

    let mut sim = on_vfio();
    expect(&sim.check(ToHost), Outcome::Ready);
    assert!(sim.ops.is_empty());
}

/// Moved from the command-line tests, which would have scanned the real
/// process list: a check without confirmed roles refuses and creates nothing.
#[test]
fn a_check_without_confirmed_roles_creates_nothing() {
    for direction in [ToVm, ToHost] {
        let mut sim = reference_sim();
        sim.state = sim.state.with_file_name("no-roles-here");
        let report = sim.check(direction);
        expect(&report, Outcome::Refused);
        assert!(
            report
                .reasons
                .iter()
                .any(|r| r.contains("not been confirmed")),
            "{:?}",
            report.reasons
        );
        assert!(sim.ops.is_empty() && !sim.state.exists());
    }
}

#[test]
fn other_nvidia_layouts_and_the_xe_driver() {
    let layouts: [(&str, &[(u32, &str)]); 3] = [
        ("01", &[]),
        ("01", &[(AUDIO, "snd_hda_intel")]),
        (
            "41",
            &[
                (AUDIO, "snd_hda_intel"),
                (USB, "xhci_hcd"),
                (0x0c8000, "nvidia-gpu"),
            ],
        ),
    ];
    for (bus, functions) in layouts {
        let mut sim = custom(bus, functions);
        assert_eq!(sim.functions().len(), functions.len() + 1);
        expect(&sim.run(ToVm), Outcome::Completed);
        assert_eq!(sim.not_on_vfio(), [""; 0]);
        expect(&sim.run(ToHost), Outcome::Completed);
        assert_eq!(sim.not_on_host(), [""; 0]);
    }
}

// ---------------------------------------------------------------- refusals

#[test]
fn unverified_hardware_needs_no_trial_but_is_never_called_verified() {
    let mut sim = reference_sim();
    let report = sim.request(ToVm, false, false);
    expect(&report, Outcome::Completed);
    let status = dynamicgpu_core::selection::Status::Unverified;
    assert_eq!(report.trace.selection, Some(status));
}

#[test]
fn unsafe_starting_conditions_are_refused() {
    type Setup = fn(&mut Sim);
    let cases: [(&str, Setup, &str); 20] = [
        (
            "GPU open",
            |s| s.start_process(5000, "game", &["195:0"]),
            "in use by game",
        ),
        (
            "control node open",
            |s| s.start_process(5000, "ollama", &["195:255"]),
            "in use by ollama",
        ),
        (
            "HDMI sound open",
            |s| s.start_process(5000, "alsamixer", &["116:2"]),
            "in use by alsamixer",
        ),
        (
            "a program that only calls itself a driver service",
            |s| s.start_process(5000, "nvidia-powerd", &["195:0"]),
            "in use by nvidia-powerd",
        ),
        (
            "logind holds the GPU for KWin",
            |s| {
                s.start_process(5000, "systemd-logind", &["226:0"]);
                s.put(
                    "/proc/5000/cgroup",
                    "0::/system.slice/systemd-logind.service",
                );
            },
            "The desktop itself has it open. To tie the desktop to the host GPU",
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
            "libvirt VM",
            |s| s.running_vm = Some("win11".into()),
            "win11 is running",
        ),
        (
            "VM boot mode",
            |s| s.put("/proc/cmdline", "quiet dynamicgpu.mode=vm"),
            "VM mode",
        ),
        (
            "KWin started on both GPUs",
            |s| s.kwin_started_with = "/dev/dri/intel-card:/dev/dri/card0".into(),
            "not the host GPU",
        ),
        (
            "KWin on NVIDIA",
            |s| s.kwin_card = "/dev/dri/card0".into(),
            "not the host GPU",
        ),
        (
            "KWin not restricted",
            |s| s.kwin_card = String::new(),
            "no fixed GPU",
        ),
        (
            "NVIDIA rendering",
            |s| s.renderer = "NVIDIA GeForce".into(),
            "not the Intel GPU",
        ),
        (
            "KWin holds NVIDIA",
            |s| s.start_process(KWIN, "kwin_wayland", &["226:0"]),
            "kwin_wayland",
        ),
        (
            "sound through NVIDIA",
            |s| s.sink = "alsa_output.pci-0000_02_00.1.hdmi-stereo".into(),
            "through the primary GPU",
        ),
        (
            "no sound output",
            |s| {
                s.replies.insert("wpctl".into(), failed("none"));
            },
            "wpctl failed",
        ),
        (
            "leftover VFIO rule",
            |s| {
                s.kernel_log.push(
                    "kernel: vfio_pci: add [10de:2d59[ffffffff:ffffffff]] class 0x000000".into(),
                )
            },
            "claim NVIDIA devices",
        ),
        (
            "reserved for another driver",
            |s| {
                s.put(
                    "/sys/bus/pci/devices/0000:02:00.1/driver_override",
                    "pci-stub",
                )
            },
            "reserved for the pci-stub",
        ),
        (
            "no VT-d",
            |s| {
                std::fs::remove_dir_all(
                    dynamicgpu_core::shared::system::System::root(s).path("/sys/class/iommu"),
                )
                .unwrap();
            },
            "VT-d",
        ),
        (
            "companion without driver",
            |s| s.lose_driver(AUD),
            "no Linux driver",
        ),
    ];
    for (name, setup, why) in cases {
        println!("{name}");
        let mut sim = reference_sim();
        setup(&mut sim);
        refused(&mut sim, ToVm, why);
        assert_eq!(sim.driver(GPU).as_deref(), Some("nvidia"), "{name}");
        assert_ne!(sim.saved_position().as_deref(), Some("moving"), "{name}");
    }
}

#[test]
fn return_is_refused_while_a_vm_may_use_the_gpu() {
    let mut sim = on_vfio();
    sim.start_process(5000, "qemu-system-x86", &["511:12"]);
    refused(&mut sim, ToHost, "virtual machine is running");
    sim.end_process(5000);
    sim.start_process(5000, "vmm", &["511:12"]);
    refused(&mut sim, ToHost, "in use by vmm");
    sim.end_process(5000);
    expect(&sim.run(ToHost), Outcome::Completed);
}

#[test]
fn switches_must_alternate_and_never_overlap() {
    let mut sim = reference_sim();
    refused(&mut sim, ToHost, "has not moved this GPU");
    expect(&sim.run(ToVm), Outcome::Completed);
    refused(&mut sim, ToVm, "already with the VM");
    let lock = dynamicgpu_core::shared::record::StateStore::new(&sim.state)
        .lock()
        .unwrap();
    refused(&mut sim, ToHost, "already running");
    drop(lock);
    expect(&sim.run(ToHost), Outcome::Completed);
    refused(&mut sim, ToHost, "already on Linux");
}

#[test]
fn a_reboot_clears_the_old_record() {
    let mut sim = reference_sim();
    sim.fault_on
        .insert("unbind 0000:02:00.0 nvidia".into(), Fault::Hangs);
    expect(&sim.run(ToVm), Outcome::RebootRequired);
    // A fresh computer, with only the saved files carried over.
    let mut after = reference_sim();
    std::fs::copy(
        sim.state.join("switch.json"),
        after.state.join("switch.json"),
    )
    .unwrap();
    refused(&mut after, ToVm, "Restart the computer");
    after.put("/proc/sys/kernel/random/boot_id", "boot-2");
    expect(&after.run(ToVm), Outcome::Completed);
}

// ---------------------------------------------------------------- failures

/// Index of the first change to a device. Earlier ones only load modules.
const MODULES: usize = 3;

#[test]
fn any_failed_change_rolls_back_to_linux() {
    for at in 0..SCRIPT_TO_VM.len() {
        for fault in [Fault::Refused, Fault::Ignored, Fault::ErrorAfterChange] {
            if at < MODULES {
                continue;
            }
            let mut sim = reference_sim();
            sim.fault_at.insert(at, fault);
            let report = sim.run(ToVm);
            let case = format!("{fault:?} at {}", SCRIPT_TO_VM[at]);
            if fault == Fault::Ignored && SCRIPT_TO_VM[at] == "power/control 0000:02:00.1 on" {
                // It was already "on", so ignoring the write does no harm.
                expect(&report, Outcome::Completed);
                continue;
            }
            assert_eq!(report.outcome, Outcome::RolledBack, "{case}: {report:#?}");
            assert_eq!(sim.not_on_host(), [""; 0], "{case}");
            assert_eq!(sim.saved_position().unwrap(), "host", "{case}");
            // Nothing is left behind that stops the next attempt.
            expect(&sim.run(ToVm), Outcome::Completed);
        }
    }
}

#[test]
fn a_hang_stops_everything() {
    for (direction, count) in [(ToVm, SCRIPT_TO_VM.len()), (ToHost, SCRIPT_TO_HOST.len())] {
        for at in 0..count {
            let mut sim = if direction == ToVm {
                reference_sim()
            } else {
                on_vfio()
            };
            sim.fault_at.insert(at, Fault::Hangs);
            let script = if direction == ToVm {
                &SCRIPT_TO_VM
            } else {
                &SCRIPT_TO_HOST
            };
            if script[at].contains("modprobe") {
                continue;
            }
            // The simulation panics if anything is changed after the hang.
            let report = sim.run(direction);
            expect(&report, Outcome::RebootRequired);
            assert_eq!(sim.ops.len(), at + 1);
            assert_eq!(sim.saved_position().unwrap(), "reboot_required");
            assert_eq!(sim.desktop_damage(), [""; 0]);
            sim.hung = false;
            refused(&mut sim, ToVm, "Restart the computer");
            refused(&mut sim, ToHost, "Restart the computer");
        }
    }
}

#[test]
fn a_hang_during_rollback_stops_everything() {
    let mut sim = reference_sim();
    sim.fault_on
        .insert("bind 0000:02:00.0 vfio-pci".into(), Fault::Refused);
    sim.fault_on
        .insert("bind 0000:02:00.0 nvidia".into(), Fault::Hangs);
    expect(&sim.run(ToVm), Outcome::RebootRequired);
    assert_eq!(sim.ops.last().unwrap(), "bind 0000:02:00.0 nvidia");
}

#[test]
fn a_failed_rollback_is_never_reported_as_safe() {
    // Every later change fails as well, one at a time.
    for first in MODULES..SCRIPT_TO_VM.len() {
        for second in first + 1..first + 14 {
            let mut sim = reference_sim();
            sim.fault_at.insert(first, Fault::Refused);
            sim.fault_at.insert(second, Fault::Refused);
            let report = sim.run(ToVm);
            match report.outcome {
                Outcome::RolledBack => assert_eq!(sim.not_on_host(), [""; 0]),
                Outcome::NeedsAttention => {
                    assert_eq!(sim.saved_position().unwrap(), "needs_attention");
                    refused(&mut sim, ToVm, "did not finish cleanly");
                }
                other => panic!("{first}/{second}: {other:?}"),
            }
        }
    }
}

#[test]
fn a_failed_return_is_reported() {
    for at in 0..SCRIPT_TO_HOST.len() {
        for fault in [Fault::Refused, Fault::Ignored, Fault::ErrorAfterChange] {
            let mut sim = on_vfio();
            sim.fault_at.insert(at, fault);
            let report = sim.run(ToHost);
            match report.outcome {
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
fn companion_gets_one_retry_on_the_way_back() {
    let mut sim = on_vfio();
    sim.fault_at.insert(8, Fault::Refused);
    expect(&sim.run(ToHost), Outcome::Completed);
    let binds = sim.ops.iter().filter(|o| *o == SCRIPT_TO_HOST[8]).count();
    assert_eq!(binds, 2);

    let mut sim = on_vfio();
    sim.fault_on
        .insert(SCRIPT_TO_HOST[8].into(), Fault::Refused);
    expect(&sim.run(ToHost), Outcome::NeedsAttention);
}

/// Make every question fail in turn, at every point of both directions.
#[test]
fn any_unanswered_question_is_safe() {
    for direction in [ToVm, ToHost] {
        let fresh = || {
            if direction == ToVm {
                reference_sim()
            } else {
                on_vfio()
            }
        };
        let mut plain = fresh();
        expect(&plain.run(direction), Outcome::Completed);
        for at in 0..plain.asked.len() {
            let question = &plain.asked[at];
            let mut sim = fresh();
            sim.fail_question = Some(at);
            let report = sim.run(direction);
            let changed = sim.ops.iter().any(|o| !o.starts_with("modprobe"));
            let case = format!("{direction:?} {at} {question}: {report:#?}");
            match report.outcome {
                Outcome::Completed => assert!(
                    question.starts_with("virsh") || question.starts_with("nvidia-modprobe"),
                    "{case}"
                ),
                Outcome::Refused => assert!(!changed, "{case}"),
                Outcome::RolledBack => {
                    assert!(direction == ToVm, "{case}");
                    assert_eq!(sim.not_on_host(), [""; 0], "{case}");
                }
                Outcome::NeedsAttention => assert!(direction == ToHost, "{case}"),
                // Without the kernel log, a driver crash cannot be ruled out.
                Outcome::RebootRequired => {
                    assert!(question.contains("--after-cursor"), "{case}");
                    assert_eq!(sim.ops.last().unwrap(), "unbind 0000:02:00.0 nvidia");
                }
                _ => panic!("{case}"),
            }
        }
    }
}

#[test]
fn a_crash_is_noticed_next_time() {
    for at in MODULES..SCRIPT_TO_VM.len() {
        let mut sim = reference_sim();
        sim.fault_at.insert(at, Fault::Crash);
        assert!(catch_unwind(AssertUnwindSafe(|| sim.run(ToVm))).is_err());
        assert_eq!(sim.saved_position().unwrap(), "moving");
        refused(&mut sim, ToVm, "interrupted");
        refused(&mut sim, ToHost, "interrupted");
    }
}

// ---------------------------------------------------------------- surprises

#[test]
fn a_program_opening_the_gpu_mid_switch_prevents_the_hang() {
    let mut sim = reference_sim();
    sim.after.insert(
        "bind 0000:02:00.1 vfio-pci".into(),
        Box::new(|s| s.start_process(5000, "game", &["195:0"])),
    );
    let report = sim.run(ToVm);
    expect(&report, Outcome::RolledBack);
    assert!(!sim.ops.contains(&"unbind 0000:02:00.0 nvidia".to_string()));
    assert_eq!(sim.not_on_host(), [""; 0]);
}

#[test]
fn losing_the_desktop_or_sound_stops_before_the_gpu_moves() {
    type Surprise = fn(&mut Sim);
    let cases: [(&str, Surprise); 6] = [
        ("KWin has stopped or restarted", |s| {
            s.end_process(KWIN);
            s.start_process(6000, "kwin_wayland", &["226:1"]);
        }),
        ("kwin_wayland is using the primary GPU", |s| {
            s.start_process(KWIN, "kwin_wayland", &["226:1", "226:0"])
        }),
        ("KWin has stopped", |s| s.end_process(KWIN)),
        ("Xwayland has stopped", |s| s.end_process(XWAYLAND)),
        ("not the host GPU", |s| {
            s.kwin_card = "/dev/dri/card0".into()
        }),
        ("lost its driver", |s| s.lose_driver("0000:80:1f.3")),
    ];
    for (why, surprise) in cases {
        let mut sim = reference_sim();
        sim.after.insert(
            "unbind 0000:02:00.1 snd_hda_intel".into(),
            Box::new(surprise),
        );
        let report = sim.run(ToVm);
        expect(&report, Outcome::RolledBack);
        assert!(report.reasons[0].contains(why), "{:?}", report.reasons);
        assert!(!sim.ops.contains(&"unbind 0000:02:00.0 nvidia".to_string()));
        for address in [GPU, AUD] {
            assert_ne!(sim.driver(address).as_deref(), Some("vfio-pci"));
            assert!(sim.driver(address).is_some());
        }
    }
}

#[test]
fn a_gpu_that_returns_broken_is_reported() {
    for message in [
        "kernel: NVRM: RmInitAdapter failed! (0x62:0x40:2168)",
        "kernel: NVRM: Xid (PCI:0000:02:00): 79, GPU has fallen off the bus.",
        "kernel: NVRM: unexpected WPR2 already up, cannot proceed",
    ] {
        let mut sim = on_vfio();
        sim.after.insert(
            "bind 0000:02:00.0 nvidia".into(),
            Box::new(move |s| s.kernel_log.push(message.into())),
        );
        let report = sim.run(ToHost);
        expect(&report, Outcome::NeedsAttention);
        assert!(report.reasons[0].contains(message));
    }
    // Old messages do not count.
    let mut sim = on_vfio();
    sim.kernel_log
        .push("kernel: NVRM: Xid (PCI:0000:02:00): 31".into());
    expect(&sim.run(ToHost), Outcome::Completed);
}

#[test]
fn display_device_may_be_slow_but_not_missing() {
    let mut sim = on_vfio();
    sim.display_delay = 25;
    expect(&sim.run(ToHost), Outcome::Completed);
    let mut sim = on_vfio();
    sim.display_delay = 60;
    let report = sim.run(ToHost);
    expect(&report, Outcome::NeedsAttention);
    assert!(report.reasons[0].contains("did not appear"));
}

/// The final check must catch changes the sequence itself would not notice.
#[test]
fn verification_is_independent_of_the_sequence() {
    let mut sim = on_vfio();
    // Every check inside the sequence has already passed by now.
    sim.after
        .insert("nvidia-smi ".into(), Box::new(|s| s.lose_driver(AUD)));
    let report = sim.run(ToHost);
    expect(&report, Outcome::NeedsAttention);
    assert!(
        report.reasons[0].contains("but has no driver"),
        "{:?}",
        report.reasons
    );

    use dynamicgpu_core::hardware::discover;
    use dynamicgpu_core::shared::device::DeviceGroup;
    use dynamicgpu_core::shared::system::System;
    use dynamicgpu_core::switching::verify::{verify, Expected};
    let mut sim = reference_sim();
    let root = sim.root().clone();
    let inventory = discover(&root).unwrap();
    let devices = DeviceGroup::approve(&root, inventory.gpu(GPU).unwrap()).unwrap();
    let host = ("0000:00:02.0", Some("i915"));
    let look = |expected| verify(&root, &devices, host, expected);
    assert_eq!(look(Expected::Host), [""; 0]);
    assert!(look(Expected::Vm).len() >= 3);

    sim.run(ToVm);
    assert_eq!(look(Expected::Vm), [""; 0]);
    assert!(look(Expected::Host).len() >= 3);

    sim.start_process(5000, "vmm", &["511:12"]);
    assert!(look(Expected::Vm)[0].contains("in use"));
    sim.end_process(5000);
    sim.lose_driver(AUD);
    assert!(look(Expected::Vm)[0].contains("no driver"));
    sim.lose_driver("0000:00:02.0");
    assert!(look(Expected::Vm)[0].contains("host GPU driver"));
}

/// A check must not call hardware ready that is ruled out.
#[test]
fn check_only_refuses_ruled_out_hardware() {
    let mut fixture = common::reference();
    let dir = fixture.links["/sys/bus/pci/devices/0000:02:00.0"].clone();
    // An RTX 5090, whose firmware is reported to hang the host.
    fixture
        .files
        .insert(format!("{dir}/device"), "0x2b85".into());
    let report = Sim::new(fixture).check(ToVm);
    assert_eq!(report.outcome, Outcome::Refused);
    assert!(report.reasons[0].contains("firmware defect"));
}

// ---------------------------------------------------------------- found by the release audit

#[test]
fn a_driver_crash_is_treated_like_a_hang() {
    let crash = "kernel: BUG: kernel NULL pointer dereference, address: 0000000000000008";
    for (direction, op, faults) in [
        (
            ToVm,
            "unbind 0000:02:00.1 snd_hda_intel",
            &[Some(Fault::Refused)][..],
        ),
        // Also when the write itself reports success.
        (
            ToVm,
            "unbind 0000:02:00.0 nvidia",
            &[None, Some(Fault::ErrorAfterChange)],
        ),
        (ToHost, "bind 0000:02:00.0 nvidia", &[Some(Fault::Refused)]),
        (
            ToHost,
            "bind 0000:02:00.1 snd_hda_intel",
            &[Some(Fault::Refused)],
        ),
    ] {
        for fault in faults {
            let mut sim = match direction {
                ToVm => reference_sim(),
                ToHost => on_vfio(),
            };
            sim.fault_on.extend(fault.map(|f| (op.to_string(), f)));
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

#[test]
fn a_vm_that_starts_during_the_checks_keeps_its_gpu() {
    // The last question before the GPU would be taken from VFIO.
    let last = "journalctl -b -k --no-pager -n0 --show-cursor";
    type Start = fn(&mut Sim);
    let known_to_libvirt: Start = |s| s.running_vm = Some("windows".into());
    let only_a_process: Start = |s| s.start_process(5000, "other", &["511:12"]);
    for start in [known_to_libvirt, only_a_process] {
        let mut sim = on_vfio();
        sim.after.insert(last.into(), Box::new(start));
        expect(&sim.run(ToHost), Outcome::Refused);
        assert_eq!(sim.ops, [""; 0]);
        assert_eq!(sim.saved_position().unwrap(), "vm");
        assert_eq!(sim.not_on_vfio(), [""; 0]);
    }
}

#[test]
fn changed_software_does_not_need_a_trial() {
    let mut registry = usable_registry();
    registry.verified[0].rust = true;
    for trial in [false, true] {
        let mut sim = reference_sim();
        sim.put("/proc/sys/kernel/osrelease", "7.4.0-arch1-1");
        let state = sim.state.clone();
        let request = Request {
            direction: ToVm,
            registry: &registry,
            state_dir: &state,
            trial,
            check_only: false,
            echo: false,
            authorized_gpu: None,
        };
        let report = switch(&mut sim, &request);
        expect(&report, Outcome::Completed);
        assert_eq!(
            report.trace.selection,
            Some(dynamicgpu_core::selection::Status::RevalidationRequired)
        );
    }
}

// ------------------------------------------------- services and the sound server

const POWERD: &str = "nvidia-powerd.service";

/// A usual NVIDIA laptop: a driver service and WirePlumber have the GPU open.
fn busy_laptop() -> Sim {
    let mut sim = reference_sim();
    sim.start_service(POWERD, 700);
    sim.start_wireplumber();
    sim
}

/// The service runs again, and no reservation is left behind.
#[track_caller]
fn restored(sim: &Sim, case: &str) {
    let now = fs::read_to_string(sim.path("/proc/700/comm"));
    assert_eq!(now.as_deref().ok(), Some("nvidia-powerd"), "{case}");
    assert!(sim.reserved.is_empty(), "{case}");
}

#[test]
fn services_and_sound_let_go_first_and_come_back_last() {
    let mut sim = busy_laptop();
    expect(&sim.check(ToVm), Outcome::Ready);
    assert!(sim.ops.is_empty(), "a check stops nothing");
    restored(&sim, "after a check");
    for cycle in 0..3 {
        sim.ops.clear();
        expect(&sim.run(ToVm), Outcome::Completed);
        let mut want: Vec<&str> = SCRIPT_TO_VM.to_vec();
        want.insert(3, "systemctl stop nvidia-powerd.service");
        assert_eq!(sim.ops, want, "cycle {cycle}");
        assert_eq!(sim.not_on_vfio(), [""; 0]);
        assert!(sim.reserved.is_empty());

        // A new process returns the GPU, so the service comes from the record.
        sim.ops.clear();
        expect(&sim.run(ToHost), Outcome::Completed);
        let mut want: Vec<&str> = SCRIPT_TO_HOST.to_vec();
        want.push("systemctl start nvidia-powerd.service");
        assert_eq!(sim.ops, want, "cycle {cycle}");
        assert_eq!(sim.not_on_host(), [""; 0]);
        restored(&sim, "after a cycle");
    }
}

#[test]
fn whoever_does_not_let_go_stops_the_switch_before_any_change() {
    let mut sim = busy_laptop();
    sim.stubborn_sound = true;
    let report = sim.run(ToVm);
    expect(&report, Outcome::Refused);
    assert!(
        report.reasons[0].contains("in use by wireplumber"),
        "{report:#?}"
    );
    assert!(
        sim.ops.iter().all(|o| !o.contains("0000:")),
        "{:?}",
        sim.ops
    );
    restored(&sim, "stubborn sound");
    assert!(sim.may_sleep("AllowSuspend"));
    assert_ne!(sim.saved_position().as_deref(), Some("moving"));
    // Nothing is left over that would stop the next attempt.
    sim.stubborn_sound = false;
    expect(&sim.run(ToVm), Outcome::Completed);

    let mut sim = busy_laptop();
    sim.stubborn_service = true;
    let report = sim.run(ToVm);
    expect(&report, Outcome::Refused);
    assert!(report.reasons[0].contains("did not stop"), "{report:#?}");
    assert!(
        sim.ops.iter().all(|o| !o.contains("0000:")),
        "{:?}",
        sim.ops
    );
    assert!(sim.may_sleep("AllowSuspend") && sim.reserved.is_empty());
}

#[test]
fn a_rollback_also_restores_services_and_sound() {
    let steps = {
        let mut sim = busy_laptop();
        expect(&sim.run(ToVm), Outcome::Completed);
        sim.ops.len()
    };
    for step in 4..steps {
        let mut sim = busy_laptop();
        sim.fault_at.insert(step, Fault::Refused);
        let report = sim.run(ToVm);
        expect(&report, Outcome::RolledBack);
        assert_eq!(sim.not_on_host(), [""; 0], "step {step}");
        restored(&sim, &format!("step {step}"));
    }
}

#[test]
fn a_service_that_does_not_come_back_is_reported_but_the_gpu_is_home() {
    let mut sim = busy_laptop();
    expect(&sim.run(ToVm), Outcome::Completed);
    sim.stubborn_service = true;
    let report = sim.run(ToHost);
    expect(&report, Outcome::Completed);
    assert!(
        report.reasons[0].contains("sudo systemctl start nvidia-powerd.service"),
        "{report:#?}"
    );
    assert_eq!(sim.not_on_host(), [""; 0]);
}

#[test]
fn an_untied_desktop_gets_the_way_out() {
    // KWin logs nothing at all when it has no settings, as on a fresh system.
    let mut sim = reference_sim();
    sim.replies.insert("journalctl".into(), yes("unrelated\n"));
    let report = sim.check(ToVm);
    expect(&report, Outcome::Refused);
    assert!(
        report.reasons[0].contains("no fixed GPU")
            && report.reasons[0].contains("setup install, then log out"),
        "{report:#?}"
    );
    // Without a journal entry, KWin's own environment decides.
    let environment = "KWIN_DRM_DEVICES=/dev/dri/intel-card\0";
    sim.put(&format!("/proc/{KWIN}/environ"), environment);
    expect(&sim.check(ToVm), Outcome::Ready);
}

// ---------------------------------------------------------------- programs

/// Where a program opened at this moment would be sent.
fn sent_to(sim: &Sim) -> String {
    let target = fs::read_link(sim.path("/run/dynamicgpu/apps.env")).unwrap();
    target.file_name().unwrap().to_string_lossy().into_owned()
}

fn with_programs_on_primary() -> Sim {
    let sim = reference_sim();
    let link = sim.path("/run/dynamicgpu/apps.env");
    fs::create_dir_all(link.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink("/etc/dynamicgpu/primary.env", link).unwrap();
    sim
}

#[test]
fn programs_leave_before_the_gpu_and_come_back_if_it_stays() {
    let mut sim = with_programs_on_primary();
    expect(&sim.check(ToVm), Outcome::Ready);
    assert_eq!(sent_to(&sim), "primary.env");
    expect(&sim.run(ToVm), Outcome::Completed);
    assert_eq!(sent_to(&sim), "host.env");
    assert_eq!(sim.ops, SCRIPT_TO_VM);

    // Refused: the GPU never left.
    let mut sim = with_programs_on_primary();
    sim.start_process(4000, "game", &["195:0"]);
    expect(&sim.run(ToVm), Outcome::Refused);
    assert_eq!(sent_to(&sim), "primary.env");
}

#[test]
fn without_the_settings_for_programs_nothing_is_created() {
    let mut sim = reference_sim();
    expect(&sim.run(ToVm), Outcome::Completed);
    assert!(!sim.path("/run/dynamicgpu").exists());
}
