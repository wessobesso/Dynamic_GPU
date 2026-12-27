//! The terminal menu, driven with typed input against simulated hardware.
//!
//! The menu must show the real state, refuse what does not fit it, and change
//! devices only through the switching engine after a typed confirmation.

mod common;

use std::fs;
use std::panic::{catch_unwind, AssertUnwindSafe};

use common::sim::*;
use common::{Machine, AUDIO};
use dynamicgpu_core::assistant::Helper;
use dynamicgpu_core::discovery::SystemRoot;
use dynamicgpu_core::hardware::{self, Gpu};
use dynamicgpu_core::menu::{Backend, Menu};
use dynamicgpu_core::roles::RoleStore;
use dynamicgpu_core::selection::{select, Status};
use dynamicgpu_core::setup::Account;
use dynamicgpu_core::shared::record::StateStore;
use dynamicgpu_core::shared::system::System;
use dynamicgpu_core::switching::{switch, Direction, Outcome, Report, Request};

struct Test<'a> {
    sim: &'a mut Sim,
    refuse: Option<&'static str>,
}

impl Helper for Test<'_> {
    fn account(&self) -> Option<Account> {
        None
    }
    fn cannot_write(&self) -> Option<String> {
        self.refuse.map(String::from)
    }
    fn name_host_gpu(&mut self, _: &Gpu) -> Result<(), String> {
        panic!("nothing was written")
    }
    fn restart_service(&mut self, unit: &str) -> Result<(), String> {
        panic!("{unit} is not DynamicGPU's to restart here")
    }
    fn reach_programs(
        &mut self,
        _: &dynamicgpu_core::setup::Account,
        _: &dynamicgpu_core::hardware::Gpu,
    ) -> Result<(), String> {
        Ok(())
    }
}

impl Backend for Test<'_> {
    fn root(&self) -> SystemRoot {
        System::root(self.sim).clone()
    }
    fn cannot_change(&self) -> Option<String> {
        self.refuse.map(String::from)
    }
    fn switch(&mut self, request: &Request<'_>) -> Report {
        switch(self.sim, request)
    }
}

/// Type `input` into the menu and return everything it printed.
fn type_in(sim: &mut Sim, input: &str) -> String {
    use_menu(sim, input, None)
}

fn use_menu(sim: &mut Sim, input: &str, refuse: Option<&'static str>) -> String {
    let (registry, state) = (usable_registry(), sim.state.clone());
    let mut out = Vec::new();
    Menu {
        backend: &mut Test { sim, refuse },
        registry: &registry,
        state_dir: &state,
        input: &mut input.as_bytes(),
        out: &mut out,
        clear: false,
    }
    .run()
    .unwrap();
    String::from_utf8(out).unwrap()
}

/// What the menu asks the user to type before moving a GPU to VFIO.
fn word(sim: &Sim) -> &'static str {
    let inventory = hardware::discover(System::root(sim)).unwrap();
    let saved = RoleStore::new(&sim.state).load().unwrap();
    match select(&inventory, saved.as_ref(), &usable_registry()).status {
        Status::Experimental => "trial",
        _ => "yes",
    }
}

fn to_vfio(sim: &mut Sim) -> String {
    let w = word(sim);
    type_in(sim, &format!("2\n{w}\n\n6\n"))
}

/// One computer for each primary GPU vendor, with its vendor's name.
fn vendors() -> Vec<(Sim, &'static str)> {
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
        (
            Sim::new(pc().nvidia(port, "01", 12).fixture().clone()),
            "NVIDIA",
        ),
        (
            Sim::new(pc().amd_card(port, 1, 30).fixture().clone()),
            "AMD",
        ),
        (
            Sim::new(pc().arc_card(port, 1, 30).fixture().clone()),
            "Intel",
        ),
    ]
}

fn nvidia() -> Sim {
    vendors().remove(0).0
}

fn changes(sim: &Sim) -> Vec<&String> {
    sim.ops.iter().filter(|o| !o.contains("modprobe")).collect()
}

#[test]
fn shows_the_real_state_for_each_vendor() {
    for (mut sim, vendor) in vendors() {
        let out = type_in(&mut sim, "6\n");
        assert!(
            out.contains(&format!("State:        Bound to {vendor} driver")),
            "{out}"
        );
        assert!(out.contains("Owner:        Linux\n"), "{out}");
        assert!(out.contains("Sleep:        allowed"), "{out}");
        for address in sim.functions() {
            assert!(out.contains(&address), "{address} {out}");
        }
        assert!(
            out.contains("6. Exit") && !out.contains("suggested"),
            "{out}"
        );
        assert!(sim.ops.is_empty());
    }
}

#[test]
fn moves_to_vfio_and_back_for_each_vendor() {
    for (mut sim, vendor) in vendors() {
        let out = to_vfio(&mut sim);
        assert!(
            out.contains("Target: ") && out.contains("which moves too"),
            "{out}"
        );
        assert!(
            out.contains("Done.\n") && out.contains("Now: Bound to VFIO\n"),
            "{out}"
        );
        assert!(out.contains("Log: "), "{out}");
        assert_eq!(sim.not_on_vfio(), [""; 0]);
        // The next screen shows it, and sleep stays blocked.
        let out = type_in(&mut sim, "5\n6\n");
        assert!(out.contains("State:        Bound to VFIO\n"), "{out}");
        assert!(out.contains("Owner:        VFIO, ready for a VM"), "{out}");
        assert!(out.contains("Sleep:        blocked, because"), "{out}");
        assert!(!sim.may_sleep_somehow());

        let out = type_in(&mut sim, "4\nyes\n\n6\n");
        assert!(out.contains("Done.\n"), "{out}");
        assert!(
            out.contains(&format!("Now: Bound to {vendor} driver")),
            "{out}"
        );
        assert!(!out.contains("not where it was asked"), "{out}");
        assert_eq!(sim.not_on_host(), [""; 0]);
        assert!(sim.may_sleep("AllowSuspend"));
    }
}

#[test]
fn invalid_input_changes_nothing() {
    let mut sim = nvidia();
    let out = type_in(&mut sim, "0\n7\nabc\n\n 2x\n-1\n6\n");
    assert_eq!(
        out.matches("Please type a number from 1 to 6.").count(),
        6,
        "{out}"
    );
    // The end of the input also closes the menu.
    for input in ["", "5\n", "1\n"] {
        type_in(&mut sim, input);
    }
    assert!(sim.ops.is_empty());
}

#[test]
fn checking_and_setting_up_never_move_the_gpu() {
    let mut sim = nvidia();
    let out = type_in(&mut sim, "1\n\n3\n\n6\n");
    // The real checks ran, although the simulated system lacks its packages.
    assert!(out.contains("ok       All of them passed."), "{out}");
    assert!(out.contains("PROBLEM  wpctl is missing"), "{out}");
    assert!(
        out.contains("BLOCKED: ") && !out.contains("READY: "),
        "{out}"
    );
    assert!(out.contains("Readiness:    BLOCKED by "), "{out}");
    assert!(out.contains("Not set up: It is unclear whose"), "{out}");
    assert!(sim.ops.is_empty(), "{:?}", sim.ops);

    // Without root the real checks would only seem to fail.
    let out = use_menu(&mut sim, "1\n\n6\n", Some("this needs root."));
    assert!(
        out.contains("INCOMPLETE: ") && !out.contains("All of them passed"),
        "{out}"
    );

    to_vfio(&mut sim);
    let before = sim.ops.len();
    let out = type_in(&mut sim, "1\n\n3\n\n6\n");
    assert!(out.contains("only while a confirmed primary GPU"), "{out}");
    assert!(!out.contains("Readiness:"), "{out}");
    assert_eq!(sim.ops.len(), before);
    assert_eq!(sim.not_on_vfio(), [""; 0]);
}

#[test]
fn a_failing_real_check_is_never_called_ready() {
    let mut sim = nvidia();
    sim.falling_asleep = true;
    let out = type_in(&mut sim, "1\n\n6\n");
    assert!(
        out.contains("PROBLEM  ") && out.contains("going to sleep"),
        "{out}"
    );
    assert!(!out.contains("All of them passed"), "{out}");
    assert!(out.contains("BLOCKED: "), "{out}");
    assert!(sim.ops.is_empty());
}

#[test]
fn requests_that_conflict_with_the_state_are_refused() {
    let mut sim = nvidia();
    let out = type_in(&mut sim, "4\n\n6\n");
    assert!(
        out.contains("Not started: the GPU is already with Linux."),
        "{out}"
    );
    assert!(sim.ops.is_empty());

    to_vfio(&mut sim);
    let before = sim.ops.len();
    let out = type_in(&mut sim, "2\n\n6\n");
    assert!(
        out.contains("Not started: the GPU is already on VFIO."),
        "{out}"
    );

    // A VM opens the GPU.
    let group = fs::read_link(
        System::root(&sim).path(&format!("/sys/bus/pci/devices/{}/iommu_group", sim.gpu)),
    )
    .unwrap();
    let node = format!("511:{}", group.file_name().unwrap().to_str().unwrap());
    sim.start_process(7000, "qemu-system-x86_64", &[&node]);
    let out = type_in(&mut sim, "4\n\n6\n");
    assert!(out.contains("Bound to VFIO, in use by a VM"), "{out}");
    assert!(out.contains("Shut the VM down first."), "{out}");
    assert_eq!(sim.ops.len(), before);
}

#[test]
fn nothing_changes_without_the_typed_confirmation() {
    let mut sim = nvidia();
    let w = word(&sim);
    for answer in ["no\n", "\n", "YES\n", "yess\n", " \n", ""] {
        let out = type_in(&mut sim, &format!("2\n{answer}\n6\n"));
        assert!(out.contains(&format!("Type \"{w}\" to continue")), "{out}");
        assert!(
            out.contains("Cancelled. Nothing was changed."),
            "{answer:?} {out}"
        );
    }
    assert!(sim.ops.is_empty() && sim.may_sleep("AllowSuspend"));
}

#[test]
fn without_root_nothing_runs() {
    let mut sim = nvidia();
    for why in [
        "changing a GPU needs root.",
        "--state-dir can only be used to look.",
    ] {
        let out = use_menu(&mut sim, "2\nyes\ntrial\n\n6\n", Some(why));
        assert!(out.contains("Target: ") && out.contains(why), "{out}");
        assert!(!out.contains("to continue"), "{out}");
        assert!(sim.ops.is_empty());
    }
}

#[test]
fn a_check_that_fails_stops_before_any_question() {
    let mut sim = nvidia();
    sim.falling_asleep = true;
    let out = to_vfio(&mut sim);
    assert!(
        out.contains("Not started. The GPU was not changed."),
        "{out}"
    );
    assert!(
        out.contains("going to sleep") && !out.contains("to continue"),
        "{out}"
    );
    assert!(sim.ops.is_empty());
}

#[test]
fn every_failure_is_reported_with_the_real_state() {
    use Fault::{ErrorAfterChange, Hangs, Ignored, Refused};
    for (index, direction) in [
        (0, Direction::ToVm),
        (1, Direction::ToVm),
        (2, Direction::ToHost),
    ] {
        let fresh = || {
            let mut sim = vendors().remove(index).0;
            if direction == Direction::ToHost {
                to_vfio(&mut sim);
                sim.ops.clear();
            }
            sim
        };
        let mut plain = fresh();
        assert_eq!(
            plain.request(direction, true, false).outcome,
            Outcome::Completed
        );
        let input = |sim: &Sim| match direction {
            Direction::ToVm => format!("2\n{}\n\n6\n", word(sim)),
            Direction::ToHost => "4\nyes\n\n6\n".into(),
        };
        for at in 0..plain.ops.len() {
            for fault in [Refused, ErrorAfterChange, Ignored, Hangs] {
                let mut sim = fresh();
                sim.fault_at.insert(at, fault);
                sim.fault_at.insert(at + 3, Refused);
                let typed = input(&sim);
                let out = type_in(&mut sim, &typed);
                let case = format!("{index} {direction:?} {at} {fault:?}\n{out}");
                assert!(out.contains("\nNow: "), "{case}");
                let reached = match direction {
                    Direction::ToVm => out.contains("Now: Bound to VFIO"),
                    Direction::ToHost => {
                        out.contains("Now: Bound to") && !out.contains("Now: Bound to VFIO")
                    }
                };
                assert_eq!(out.contains("not where it was asked"), !reached, "{case}");
                if out.contains("Done.") {
                    let wrong = match direction {
                        Direction::ToVm => sim.not_on_vfio(),
                        Direction::ToHost => sim.not_on_host(),
                    };
                    assert_eq!(wrong, [""; 0], "{case}");
                } else if out.contains("returned to Linux") {
                    assert_eq!(sim.not_on_host(), [""; 0], "{case}");
                    assert!(out.contains("Now: Bound to"), "{case}");
                } else {
                    let bad = ["needs attention", "driver is stuck", "Not started"];
                    assert!(bad.iter().any(|b| out.contains(b)), "{case}");
                }
                // After a failure that is not undone, the menu refuses both ways.
                if out.contains("needs attention") || out.contains("driver is stuck") {
                    let before = sim.ops.len();
                    let out = type_in(&mut sim, "2\n\n4\n\n6\n");
                    assert_eq!(
                        out.matches("Not started: the last switch did not finish")
                            .count(),
                        2,
                        "{case}\n{out}"
                    );
                    assert_eq!(sim.ops.len(), before, "{case}");
                }
            }
        }
    }
}

#[test]
fn an_interrupted_switch_is_shown_and_not_repaired() {
    for (direction, input) in [(Direction::ToVm, "2"), (Direction::ToHost, "4")] {
        let mut plain = nvidia();
        if direction == Direction::ToHost {
            to_vfio(&mut plain);
            plain.ops.clear();
        }
        assert_eq!(
            plain.request(direction, true, false).outcome,
            Outcome::Completed
        );
        // Kernel modules are only loaded, so start with the first real change.
        let first = plain
            .ops
            .iter()
            .take_while(|o| o.contains("modprobe"))
            .count();
        for at in [first, first + 3, plain.ops.len() - 1] {
            let mut sim = nvidia();
            if direction == Direction::ToHost {
                to_vfio(&mut sim);
                sim.ops.clear();
            }
            sim.fault_at.insert(at, Fault::Crash);
            let answer = if direction == Direction::ToVm {
                word(&sim)
            } else {
                "yes"
            };
            let typed = format!("{input}\n{answer}\n\n6\n");
            assert!(catch_unwind(AssertUnwindSafe(|| type_in(&mut sim, &typed))).is_err());

            let before = changes(&sim).len();
            let out = type_in(&mut sim, "5\n2\n\n4\n\n6\n");
            assert!(out.contains("Note: A switch was interrupted"), "{out}");
            assert!(out.contains("Sleep:        blocked, because a switch was interrupted"));
            assert_eq!(
                out.matches("will not repair this by itself").count(),
                2,
                "{out}"
            );
            assert_eq!(changes(&sim).len(), before);
        }
    }
}

#[test]
fn inconsistent_states_are_shown_and_refused() {
    // Audio lost its driver.
    let mut sim = nvidia();
    let audio = sim.companions[0].clone();
    sim.lose_driver(&audio);
    let out = type_in(&mut sim, "2\n\n4\n\n6\n");
    let line = format!("State:        Unknown or inconsistent: {audio} has no driver");
    assert!(out.contains(&line), "{out}");
    assert!(out.contains("Owner:        unclear"), "{out}");
    assert_eq!(
        out.matches("will not repair this by itself").count(),
        2,
        "{out}"
    );

    // And the GPU as well.
    let gpu = sim.gpu.clone();
    sim.lose_driver(&gpu);
    let out = type_in(&mut sim, "2\n\n4\n\n6\n");
    assert!(
        out.contains("State:        Unbound from all drivers"),
        "{out}"
    );
    assert_eq!(
        out.matches("will not repair this by itself").count(),
        2,
        "{out}"
    );
    assert!(sim.ops.is_empty());

    // Only the GPU.
    let mut sim = nvidia();
    let gpu = sim.gpu.clone();
    sim.lose_driver(&gpu);
    let out = type_in(&mut sim, "2\n\n6\n");
    assert!(
        out.contains("the GPU has no driver, but other functions do"),
        "{out}"
    );
    assert!(sim.ops.is_empty());

    // On VFIO, but not moved by DynamicGPU.
    let mut sim = nvidia();
    to_vfio(&mut sim);
    fs::remove_file(sim.state.join("switch.json")).unwrap();
    let before = sim.ops.len();
    let out = type_in(&mut sim, "4\n\n6\n");
    assert!(out.contains("DynamicGPU did not move this GPU"), "{out}");
    assert_eq!(sim.ops.len(), before);
}

#[test]
fn a_running_switch_blocks_the_menu() {
    let mut sim = nvidia();
    let lock = StateStore::new(&sim.state).lock().unwrap();
    let out = type_in(&mut sim, "2\n\n6\n");
    assert!(out.contains("A switch is running right now."), "{out}");
    assert!(
        out.contains("Not started: a switch is running right now."),
        "{out}"
    );
    drop(lock);
    assert!(sim.ops.is_empty());
}

#[test]
fn unconfirmed_roles_show_the_suggestion_but_change_nothing() {
    let mut sim = nvidia();
    RoleStore::new(&sim.state).forget().unwrap();
    let out = type_in(&mut sim, "2\nyes\ntrial\n\n6\n");
    assert!(out.contains("(suggested, not confirmed)"), "{out}");
    assert!(out.contains(&sim.gpu), "{out}");
    assert!(
        out.contains("Not started: the primary GPU is not confirmed."),
        "{out}"
    );
    assert!(sim.ops.is_empty());
}

#[test]
fn everything_that_has_the_gpu_open_is_explained() {
    let mut sim = nvidia();
    let out = type_in(&mut sim, "6\n");
    assert!(!out.contains("Open in:"), "{out}");

    let card = sim.node_number("card");
    sim.start_service("nvidia-powerd.service", 700);
    sim.start_process(701, "brave", &["195:0"]);
    sim.start_process(702, "brave", &["195:0"]);
    sim.start_process(703, "Xwayland", &[&card]);
    let out = type_in(&mut sim, "6\n");
    assert!(
        out.contains("Open in:      Xwayland (the desktop;")
            && out.contains("brave (close it")
            && out.contains("nvidia-powerd (a driver service; paused"),
        "{out}"
    );
    assert!(
        out.contains("Note: To tie the desktop to the host GPU"),
        "{out}"
    );

    let mut sim = nvidia();
    let out = use_menu(&mut sim, "6\n", Some("not in this build"));
    assert!(
        out.contains("Switching:    not possible: not in this build"),
        "{out}"
    );
}

/// NVIDIA is an ordinary switch with an honest note. AMD and Intel are clearly
/// marked, and a "yes" typed out of habit does not start them.
#[test]
fn unsupported_vendors_are_marked_and_need_a_trial() {
    for (mut sim, vendor) in vendors() {
        let supported = vendor == "NVIDIA";
        let out = type_in(&mut sim, "2\nyes\n\n6\n");
        assert_eq!(out.contains("NOT SUPPORTED YET"), !supported, "{out}");
        assert_eq!(out.contains("Type \"trial\""), !supported, "{out}");
        assert_eq!(out.contains("You can start the VM now"), supported, "{out}");
        assert_eq!(sim.not_on_vfio().is_empty(), supported, "{vendor}");
        if supported {
            assert!(out.contains("has not been verified"), "{out}");
        } else {
            assert!(out.contains("Cancelled"), "{out}");
            assert!(sim.ops.is_empty(), "{:?}", sim.ops);
        }
    }
}
