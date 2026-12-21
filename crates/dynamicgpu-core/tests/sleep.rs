//! The computer must not sleep while the primary GPU is away from Linux.
//!
//! Simulated: logind's answers come from the settings files, as in its source.
//! In addition, `Sim::write` fails any test that changes a device while the
//! computer could sleep, so every switching test checks this as well.

mod common;

use std::fs;
use std::panic::{catch_unwind, AssertUnwindSafe};

use common::sim::*;
use common::{Machine, AUDIO};
use dynamicgpu_core::discovery::SystemRoot;
use dynamicgpu_core::shared::record::StateStore;
use dynamicgpu_core::shared::system::System;
use dynamicgpu_core::switching::{Direction, Direction::*, Outcome};
use dynamicgpu_core::vm_guard::allow_start;
use dynamicgpu_core::{sleep, status};

const BLOCK: &str = "/run/systemd/sleep.conf.d/zz-dynamicgpu.conf";

/// One computer for each primary GPU vendor.
fn vendors() -> Vec<Sim> {
    let pc = || {
        Machine::intel()
            .intel_igpu("xe")
            .screen("0000:00:02.0", "eDP-1")
            .function(
                &["0000:00:1f.3"],
                (0x8086, 0x7a50),
                AUDIO,
                "snd_hda_intel",
                9,
            )
    };
    let port = "0000:00:01.0";
    vec![
        Sim::new(pc().nvidia(port, "01", 12).fixture().clone()),
        Sim::new(pc().amd_card(port, 1, 30).fixture().clone()),
        Sim::new(pc().arc_card(port, 1, 30).fixture().clone()),
    ]
}

fn root(sim: &Sim) -> SystemRoot {
    System::root(sim).clone()
}

fn status(sim: &Sim) -> status::Status {
    status::read(&root(sim), &sim.state).unwrap()
}

fn unblock_by_force(sim: &Sim) {
    fs::remove_file(root(sim).path(BLOCK)).unwrap();
}

/// The same change can occur twice in one switch, so count the steps as well.
fn unblock_at(sim: &mut Sim, step: String, count: usize) {
    let again = step.clone();
    let event = move |s: &mut Sim| match s.ops.len() == count {
        true => unblock_by_force(s),
        false => unblock_at(s, again, count),
    };
    sim.after.insert(step, Box::new(event));
}

fn changes(sim: &Sim) -> usize {
    let programs = |o: &&String| o.contains("modprobe");
    sim.ops.len() - sim.ops.iter().filter(programs).count()
}

#[track_caller]
fn expect(sim: &mut Sim, direction: Direction, outcome: Outcome) {
    let report = sim.run(direction);
    assert_eq!(report.outcome, outcome, "{report:#?}");
}

#[test]
fn sleep_is_blocked_exactly_while_the_gpu_is_away() {
    for mut sim in vendors() {
        for _ in 0..2 {
            assert!(sim.may_sleep("AllowSuspend"));
            assert!(status(&sim).sleep.reason.is_none());
            expect(&mut sim, ToVm, Outcome::Completed);
            for way in [
                "AllowSuspend",
                "AllowHibernation",
                "AllowHybridSleep",
                "AllowSuspendThenHibernate",
            ] {
                assert!(!sim.may_sleep(way), "{way}");
            }
            let now = status(&sim);
            assert!(now.sleep.blocked && !now.problem);
            assert!(now.sleep.reason.unwrap().contains("VM side"));
            expect(&mut sim, ToHost, Outcome::Completed);
        }
        assert!(sim.may_sleep("AllowSuspend"));
        assert!(!status(&sim).sleep.blocked);
    }
}

#[test]
fn a_sleep_that_has_begun_prevents_the_switch() {
    type Begin = fn(&mut Sim);
    let begins: [Begin; 3] = [
        |s| s.falling_asleep = true,
        // Started directly, so logind does not know.
        |s| s.sleep_service = "activating",
        |s| s.sleep_service = "active",
    ];
    for begin in begins {
        for mut sim in vendors() {
            begin(&mut sim);
            assert_eq!(sim.check(ToVm).outcome, Outcome::Refused);
            let report = sim.run(ToVm);
            assert_eq!(report.outcome, Outcome::Refused);
            assert!(report.reasons[0].contains("going to sleep"), "{report:?}");
            assert_eq!(changes(&sim), 0);
            // After waking up, everything is as before.
            assert!(sim.may_sleep("AllowSuspend"));
        }
        // Requested at the last moment, just before sleep is blocked.
        for mut sim in vendors() {
            sim.after
                .insert("modprobe vfio-pci".into(), Box::new(begin));
            expect(&mut sim, ToVm, Outcome::Refused);
            assert_eq!(changes(&sim), 0);
            assert!(sim.may_sleep("AllowSuspend"));
        }
        // On the way back, the GPU stays where it is and stays protected.
        for mut sim in vendors() {
            expect(&mut sim, ToVm, Outcome::Completed);
            sim.ops.clear();
            begin(&mut sim);
            assert_eq!(sim.check(ToHost).outcome, Outcome::Refused);
            expect(&mut sim, ToHost, Outcome::Refused);
            assert!(sim.ops.is_empty() && !sim.may_sleep_somehow());
            assert_eq!(sim.saved_position().unwrap(), "vm");
        }
    }
}

/// Sleep may be allowed only if the GPU is proven to be home and recorded so.
#[track_caller]
fn consistent(sim: &Sim, outcome: Outcome, direction: Direction, case: &str) {
    let home = match outcome {
        Outcome::Completed => direction == ToHost,
        Outcome::RolledBack => true,
        Outcome::Refused => direction == ToVm,
        _ => false,
    };
    assert_eq!(sim.may_sleep_somehow(), home, "{case}");
    if home {
        assert_eq!(sim.not_on_host(), [""; 0], "{case}");
        assert!(status(sim).sleep.reason.is_none(), "{case}");
    } else {
        let now = status(sim);
        assert!(now.sleep.blocked && now.sleep.reason.is_some(), "{case}");
    }
}

#[test]
fn every_failure_leaves_sleep_in_the_right_state() {
    use Fault::{ErrorAfterChange, Hangs, Ignored, Refused};
    for (vendor, direction) in (0..3).flat_map(|v| [(v, ToVm), (v, ToHost)]) {
        let fresh = || {
            let mut sim = vendors().remove(vendor);
            if direction == ToHost {
                expect(&mut sim, ToVm, Outcome::Completed);
                sim.ops.clear();
            }
            sim
        };
        let mut plain = fresh();
        expect(&mut plain, direction, Outcome::Completed);
        let mut seen = Vec::new();
        for at in 0..plain.ops.len() {
            for fault in [Refused, ErrorAfterChange, Ignored, Hangs] {
                let mut sim = fresh();
                sim.fault_at.insert(at, fault);
                // A second fault, so that some rollbacks fail as well.
                sim.fault_at.insert(at + 3, Refused);
                let outcome = sim.run(direction).outcome;
                let case = format!("{vendor} {direction:?} {at} {fault:?} {outcome:?}");
                consistent(&sim, outcome, direction, &case);
                seen.push(outcome);
            }
        }
        assert!(seen.contains(&Outcome::RebootRequired));
        assert!(seen.contains(&Outcome::NeedsAttention));
        assert_eq!(seen.contains(&Outcome::RolledBack), direction == ToVm);
    }
}

#[test]
fn a_killed_dynamicgpu_leaves_the_block_until_a_restart() {
    for (vendor, direction) in (0..3).flat_map(|v| [(v, ToVm), (v, ToHost)]) {
        let mut plain = vendors().remove(vendor);
        expect(&mut plain, ToVm, Outcome::Completed);
        let first = plain.ops.iter().filter(|o| o.contains("modprobe")).count();
        for at in [first, first + 3, 6, 8] {
            let mut sim = vendors().remove(vendor);
            let mut at = at;
            if direction == ToHost {
                expect(&mut sim, ToVm, Outcome::Completed);
                sim.ops.clear();
                at -= first;
            }
            sim.fault_at.insert(at, Fault::Crash);
            assert!(catch_unwind(AssertUnwindSafe(|| sim.run(direction))).is_err());

            // The process is gone, its lock too, but not the block.
            assert!(!status(&sim).switching_now);
            assert!(!sim.may_sleep_somehow());
            let now = status(&sim);
            assert!(now.problem && now.sleep.reason.unwrap().contains("interrupted"));
            let why = sleep::allow(&root(&sim), &sim.state).unwrap_err();
            assert!(why.contains("Restart the computer"), "{why}");
            expect(&mut sim, direction, Outcome::Refused);
            assert!(!sim.may_sleep_somehow());

            // A restart clears everything, including the old record.
            sim.restart();
            assert!(sim.may_sleep("AllowSuspend"));
            let now = status(&sim);
            assert!(!now.problem && !now.sleep.blocked && now.sleep.reason.is_none());
            expect(&mut sim, ToVm, Outcome::Completed);
            assert!(!sim.may_sleep_somehow());
        }
    }
}

#[test]
fn a_restart_while_the_vm_has_the_gpu_is_clean() {
    for mut sim in vendors() {
        expect(&mut sim, ToVm, Outcome::Completed);
        sim.restart();
        assert!(sim.may_sleep("AllowSuspend") && !status(&sim).problem);
    }
}

#[test]
fn a_block_that_does_not_work_prevents_the_switch() {
    // The user's own setting comes later and wins.
    for mut sim in vendors() {
        sim.put(
            "/etc/systemd/sleep.conf.d/zzz.conf",
            "[Sleep]\nAllowHibernation=yes\n",
        );
        let report = sim.run(ToVm);
        assert_eq!(report.outcome, Outcome::Refused);
        assert!(report.reasons[0].contains("hibernate"), "{report:?}");
        assert_eq!(changes(&sim), 0);
        assert!(!root(&sim).path(BLOCK).exists());
    }
    // An earlier one does not matter.
    let mut sim = vendors().remove(0);
    sim.put(
        "/etc/systemd/sleep.conf.d/50-mine.conf",
        "[Sleep]\nAllowSuspend=yes\n",
    );
    expect(&mut sim, ToVm, Outcome::Completed);
    // No systemd, no protection, no switch.
    let mut sim = vendors().remove(0);
    fs::remove_dir_all(root(&sim).path("/run/systemd")).unwrap();
    let report = sim.run(ToVm);
    assert_eq!(report.outcome, Outcome::Refused);
    assert!(report.reasons[0].contains("does not use systemd"));
    assert_eq!(changes(&sim), 0);
}

#[test]
fn a_block_removed_by_somebody_is_noticed_and_repaired() {
    for mut sim in vendors() {
        // During the last step of a switch.
        expect(&mut sim, ToVm, Outcome::Completed);
        let (last, steps) = (sim.ops.last().unwrap().clone(), sim.ops.len());
        expect(&mut sim, ToHost, Outcome::Completed);
        sim.ops.clear();
        unblock_at(&mut sim, last, steps);
        expect(&mut sim, ToVm, Outcome::Completed);
        assert!(!sim.may_sleep_somehow());

        // Later, while the GPU is away.
        let state = sim.state.clone();
        let vm = {
            let (bus, slot) = (&sim.gpu[5..7], &sim.gpu[8..10]);
            format!("<hostdev type='pci' managed='no'><source><address bus='0x{bus}' slot='0x{slot}' function='0x0'/></source></hostdev>")
        };
        assert_eq!(allow_start(&root(&sim), &state, &vm), Ok(()));
        unblock_by_force(&sim);
        let now = status(&sim);
        assert!(now.problem && now.advice.iter().any(|a| a.contains("sleep block")));
        let why = allow_start(&root(&sim), &state, &vm).unwrap_err();
        assert!(why.contains("sleep block"), "{why}");
        sleep::block(&mut sim, &state).unwrap();
        assert!(!sim.may_sleep_somehow() && !status(&sim).problem);
        assert_eq!(allow_start(&root(&sim), &state, &vm), Ok(()));

        // The way back repairs it by itself.
        unblock_by_force(&sim);
        expect(&mut sim, ToHost, Outcome::Completed);
        assert!(sim.may_sleep("AllowSuspend"));
    }
}

#[test]
fn a_leftover_block_goes_only_when_the_gpu_is_home() {
    for mut sim in vendors() {
        let state = sim.state.clone();
        // Not needed, so it cannot be set by mistake.
        assert!(sleep::block(&mut sim, &state).is_err());
        assert!(sim.may_sleep("AllowSuspend"));

        // DynamicGPU died between blocking sleep and its first record.
        sleep::hold(&mut sim).unwrap();
        assert!(status(&sim)
            .advice
            .iter()
            .any(|a| a.contains("sleep allow")));
        sleep::allow(&root(&sim), &state).unwrap();
        assert!(sim.may_sleep("AllowSuspend"));

        expect(&mut sim, ToVm, Outcome::Completed);
        assert!(sleep::allow(&root(&sim), &state)
            .unwrap_err()
            .contains("VM side"));
        expect(&mut sim, ToHost, Outcome::Completed);

        // Recorded as home, but the hardware says otherwise.
        sleep::hold(&mut sim).unwrap();
        let companion = sim.companions[0].clone();
        sim.lose_driver(&companion);
        let why = sleep::allow(&root(&sim), &state).unwrap_err();
        assert!(why.contains("could not be verified"), "{why}");
        assert!(!sim.may_sleep_somehow());
    }
    // Moved by the older scripts, which leave no record.
    for mut sim in vendors() {
        let state = sim.state.clone();
        expect(&mut sim, ToVm, Outcome::Completed);
        fs::remove_file(state.join("switch.json")).unwrap();
        let why = sleep::allow(&root(&sim), &state).unwrap_err();
        assert!(why.contains("not with Linux"), "{why}");
        unblock_by_force(&sim);
        let now = status(&sim);
        assert!(now.problem && now.sleep.reason == Some("a GPU is on VFIO"));
        assert!(now.advice.iter().any(|a| a.contains("sleep block")));
        sleep::block(&mut sim, &state).unwrap();
        assert!(!sim.may_sleep_somehow());
    }
}

#[test]
fn repairs_wait_for_a_running_switch_and_checks_change_nothing() {
    for mut sim in vendors() {
        let state = sim.state.clone();
        assert_eq!(sim.check(ToVm).outcome, Outcome::Ready);
        assert!(!root(&sim).path("/run/systemd/sleep.conf.d").exists());

        expect(&mut sim, ToVm, Outcome::Completed);
        let lock = StateStore::new(&state).lock().unwrap();
        assert!(sleep::allow(&root(&sim), &state)
            .unwrap_err()
            .contains("running"));
        assert!(sleep::block(&mut sim, &state)
            .unwrap_err()
            .contains("running"));
        assert!(status(&sim)
            .sleep
            .reason
            .unwrap()
            .contains("switch is running"));
        drop(lock);
        unblock_by_force(&sim);
        assert_eq!(sim.check(ToHost).outcome, Outcome::Ready);
        assert!(!root(&sim).path(BLOCK).exists());
    }
}
