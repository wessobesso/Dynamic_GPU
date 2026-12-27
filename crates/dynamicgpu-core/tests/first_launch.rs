//! The first-launch screen: confirming the GPU roles before the menu opens.
//!
//! It must show what was found, explain the roles, save them only after
//! "yes", and never touch a device.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::sim::*;
use common::*;
use dynamicgpu_core::discovery::SystemRoot;
use dynamicgpu_core::hardware::Inventory;
use dynamicgpu_core::menu::{Backend, Menu};
use dynamicgpu_core::requirements::Next;
use dynamicgpu_core::role_setup::FirstLaunch;
use dynamicgpu_core::roles::RoleStore;
use dynamicgpu_core::shared::record::StateStore;
use dynamicgpu_core::shared::system::System;
use dynamicgpu_core::switching::{switch, Direction, Outcome, Report, Request};

const RESTART: &str = "sudo ./dynamicgpu";
const BY_HAND: &str = "sudo dynamicgpu roles confirm --host <address> --primary <address>";
const ASKS: &str = "Type \"yes\" to save";

/// A simulated computer and an empty folder for DynamicGPU's state.
struct Pc {
    replay: Replay,
    state: PathBuf,
}

impl Pc {
    fn new(machine: Machine) -> Self {
        let replay = Replay::new(machine.fixture());
        let state = replay.root().path("/var/lib/dynamicgpu");
        Self { replay, state }
    }

    fn launch(&self, input: &str) -> (Next, String) {
        launch(&self.replay.root(), &self.state, None, input)
    }

    /// `(host, primary)` addresses, if roles are saved.
    fn saved(&self) -> Option<(String, String)> {
        let saved = RoleStore::new(&self.state).load().unwrap()?;
        Some((
            saved.host.identity.topology,
            saved.primary.identity.topology,
        ))
    }
}

fn launch(
    root: &SystemRoot,
    state: &Path,
    cannot_save: Option<&str>,
    input: &str,
) -> (Next, String) {
    let mut out = Vec::new();
    let next = FirstLaunch {
        root,
        state_dir: state,
        cannot_save: cannot_save.map(String::from),
        restart: RESTART,
        choose_by_hand: BY_HAND,
        input: &mut input.as_bytes(),
        out: &mut out,
    }
    .run()
    .unwrap();
    (next, String::from_utf8(out).unwrap())
}

/// An integrated Intel GPU with the screen, and an NVIDIA card.
fn laptop() -> Machine {
    Machine::intel()
        .intel_igpu("xe")
        .screen("0000:00:02.0", "eDP-1")
        .nvidia("0000:00:01.0", "01", 12)
}

const IGPU: &str = "0000:00:02.0";
const CARD: &str = "0000:01:00.0";

fn topology(inventory: &Inventory, address: &str) -> String {
    inventory.gpu(address).unwrap().pci.topology.clone()
}

fn expected(machine: &Machine, host: &str, primary: &str) -> Option<(String, String)> {
    let inv = machine.inventory();
    Some((topology(&inv, host), topology(&inv, primary)))
}

#[test]
fn first_launch_shows_the_gpus_and_explains_the_suggested_roles() {
    let pc = Pc::new(laptop());
    let (next, out) = pc.launch("");
    assert_eq!(next, Next::Exit, "{out}");
    for text in [
        "Initial Setup",
        "have not been confirmed yet",
        "Detected GPUs:",
        "1. ",
        IGPU,
        CARD,
        "integrated, driver xe, drives",
        "discrete, driver nvidia, no screen in use",
        "Suggested, because one GPU is integrated and the other is discrete",
        "Host GPU:",
        "(keeps the Linux desktop)",
        "(moves to the VM)",
        "The host GPU stays with Linux",
        "The primary GPU moves to the VM only when you choose to switch",
        "No GPU is switched, unbound or reset now.",
        ASKS,
    ] {
        assert!(out.contains(text), "missing {text:?}:\n{out}");
    }
    let host_line = out.lines().find(|l| l.contains("Host GPU:")).unwrap();
    assert!(host_line.contains(IGPU), "{out}");
    let primary_line = out.lines().find(|l| l.contains("Primary GPU:")).unwrap();
    assert!(primary_line.contains(CARD), "{out}");
    // No answer is no confirmation.
    assert_eq!(pc.saved(), None);
    assert!(out.contains("Nothing was saved"), "{out}");
}

#[test]
fn typing_yes_saves_the_suggested_roles_and_opens_the_menu() {
    let pc = Pc::new(laptop());
    let (next, out) = pc.launch("yes\n");
    assert_eq!(next, Next::OpenMenu, "{out}");
    assert!(
        out.contains("Saved to ") && out.contains("roles.json"),
        "{out}"
    );
    assert!(out.contains("The roles are confirmed"), "{out}");
    assert_eq!(pc.saved(), expected(&laptop(), IGPU, CARD));
}

#[test]
fn declining_saves_nothing_and_explains_what_is_needed() {
    for answer in ["no\n", "y\n", "YES\n", "\n", "save\n"] {
        let pc = Pc::new(laptop());
        let (next, out) = pc.launch(answer);
        assert_eq!(next, Next::Exit, "{answer:?} {out}");
        assert_eq!(pc.saved(), None, "{answer:?}");
        assert!(out.contains("Nothing was saved."), "{out}");
        assert!(out.contains("Nothing was changed."), "{out}");
        assert!(
            out.contains("DynamicGPU cannot move a GPU until you confirm"),
            "{out}"
        );
        assert!(
            out.contains("Start DynamicGPU again when you are ready"),
            "{out}"
        );
        assert!(out.contains(BY_HAND), "{out}");
        assert!(!out.contains("The roles are confirmed"), "{out}");
    }
}

#[test]
fn confirmed_roles_open_the_menu_without_asking() {
    let pc = Pc::new(laptop());
    assert_eq!(pc.launch("yes\n").0, Next::OpenMenu);
    let saved = fs::read_to_string(RoleStore::new(&pc.state).path()).unwrap();
    // Even "no" on the input is never read.
    let (next, out) = pc.launch("no\n");
    assert_eq!(next, Next::OpenMenu);
    assert_eq!(out, "");
    assert_eq!(
        fs::read_to_string(RoleStore::new(&pc.state).path()).unwrap(),
        saved
    );
}

#[test]
fn without_permission_the_roles_are_shown_but_not_saved() {
    let pc = Pc::new(laptop());
    let why = "/var/lib/dynamicgpu belongs to root.";
    let (next, out) = launch(&pc.replay.root(), &pc.state, Some(why), "yes\n");
    assert_eq!(next, Next::Exit, "{out}");
    assert_eq!(pc.saved(), None);
    assert!(!pc.state.exists(), "nothing was created");
    assert!(out.contains(CARD) && out.contains("Primary GPU:"), "{out}");
    assert!(
        out.contains(&format!("Saving the roles needs root: {why}")),
        "{out}"
    );
    assert!(out.contains(&format!("\n  {RESTART}")), "{out}");
    assert!(
        !out.contains(ASKS),
        "no question that cannot be acted on: {out}"
    );
}

#[test]
fn a_failed_save_is_reported_and_saves_nothing() {
    let pc = Pc::new(laptop());
    // A folder takes the place of roles.json, so it cannot be written.
    let roles = RoleStore::new(&pc.state).path().to_path_buf();
    fs::create_dir_all(&roles).unwrap();
    let (next, out) = pc.launch("yes\n");
    assert_eq!(next, Next::Exit, "{out}");
    assert!(out.contains(ASKS), "{out}");
    assert!(
        out.contains("The roles were not saved: the roles could not be saved"),
        "{out}"
    );
    assert!(out.contains("Nothing was changed."), "{out}");
    assert!(!out.contains("The roles are confirmed"), "{out}");
    assert!(roles.is_dir());
}

#[test]
fn anything_but_two_gpus_is_explained_and_never_saved() {
    let one = Machine::intel().intel_igpu("i915");
    let three = Machine::intel()
        .intel_igpu("i915")
        .nvidia("0000:00:01.0", "01", 12)
        .nvidia("0000:00:06.0", "07", 14);
    let two_integrated = Machine::amd().amd_igpu().intel_igpu("i915");
    for (machine, reason) in [
        (one, "this computer has 1."),
        (three, "this computer has 3."),
        (two_integrated, "Both GPUs are integrated"),
    ] {
        let pc = Pc::new(machine);
        let (next, out) = pc.launch("yes\n1\nyes\n");
        assert_eq!(next, Next::Exit, "{out}");
        assert!(out.contains(reason), "{out}");
        assert!(
            out.contains("works only on computers with exactly two GPUs"),
            "{out}"
        );
        assert!(out.contains("Nothing was changed."), "{out}");
        assert!(!out.contains(ASKS) && !out.contains("Which GPU"), "{out}");
        assert_eq!(pc.saved(), None);
    }
}

/// Two discrete cards and no screen on either: DynamicGPU will not guess.
fn two_cards() -> Machine {
    Machine::intel()
        .amd_card("0000:00:01.0", 1, 30)
        .nvidia("0000:00:06.0", "07", 12)
}

#[test]
fn ambiguous_roles_are_chosen_by_the_user_then_confirmed() {
    let pc = Pc::new(two_cards());
    let inv = two_cards().inventory();
    let (first, second) = (inv.gpus[0].address(), inv.gpus[1].address());
    let (next, out) = pc.launch("3\nabc\n2\nyes\n");
    assert_eq!(next, Next::OpenMenu, "{out}");
    assert!(out.contains("neither is driving a screen"), "{out}");
    assert!(out.contains("DynamicGPU will not guess"), "{out}");
    assert_eq!(out.matches("Please type 1 or 2.").count(), 2, "{out}");
    assert!(out.contains("You chose:"), "{out}");
    assert!(!out.contains("Suggested"), "{out}");
    assert_eq!(pc.saved(), expected(&two_cards(), first, second));

    let pc = Pc::new(two_cards());
    let (next, out) = pc.launch("1\nyes\n");
    assert_eq!(next, Next::OpenMenu, "{out}");
    assert_eq!(pc.saved(), expected(&two_cards(), second, first));
}

#[test]
fn ambiguous_roles_can_be_left_unchosen_or_unconfirmed() {
    for input in ["", "\n", "2\nno\n", "2\n"] {
        let pc = Pc::new(two_cards());
        let (next, out) = pc.launch(input);
        assert_eq!(next, Next::Exit, "{input:?} {out}");
        assert!(
            out.contains("DynamicGPU cannot move a GPU until you confirm"),
            "{out}"
        );
        assert_eq!(pc.saved(), None, "{input:?}");
    }
}

#[test]
fn an_integrated_gpu_cannot_be_chosen_to_move() {
    // An older AMD card has no on-card bridge to prove it is discrete.
    let machine = || {
        Machine::intel()
            .intel_igpu("i915")
            .bridge(&["0000:00:01.0"], 0x8086, 60)
            .function(
                &["0000:00:01.0", "0000:01:00.0"],
                (0x1002, 0x67df),
                VGA,
                "amdgpu",
                12,
            )
    };
    let pc = Pc::new(machine());
    let inv = machine().inventory();
    let igpu = inv.gpus.iter().position(|g| g.address() == IGPU).unwrap() + 1;
    let card = 3 - igpu;
    let (next, out) = pc.launch(&format!("{igpu}\n{card}\nyes\n"));
    assert_eq!(next, Next::OpenMenu, "{out}");
    assert!(out.contains("integrated or discrete: unclear"), "{out}");
    assert!(
        out.contains("is integrated, so it cannot be the primary GPU"),
        "{out}"
    );
    assert_eq!(pc.saved(), expected(&machine(), IGPU, CARD));
}

#[test]
fn roles_for_other_hardware_are_confirmed_again() {
    let pc = Pc::new(laptop());
    assert_eq!(pc.launch("yes\n").0, Next::OpenMenu);
    let other = Pc::new(two_cards());
    fs::create_dir_all(&other.state).unwrap();
    fs::copy(
        RoleStore::new(&pc.state).path(),
        RoleStore::new(&other.state).path(),
    )
    .unwrap();
    let (next, out) = other.launch("");
    assert_eq!(next, Next::Exit);
    assert!(out.contains("is missing or has moved"), "{out}");
    assert!(out.contains("Which GPU should move"), "{out}");

    let damaged = Pc::new(laptop());
    fs::create_dir_all(&damaged.state).unwrap();
    fs::write(RoleStore::new(&damaged.state).path(), "{").unwrap();
    let (next, out) = damaged.launch("yes\n");
    assert_eq!(next, Next::OpenMenu, "{out}");
    assert!(out.contains("The saved GPU roles cannot be read"), "{out}");
    assert_eq!(damaged.saved(), expected(&laptop(), IGPU, CARD));
}

struct Test<'a> {
    sim: &'a mut Sim,
}

impl dynamicgpu_core::assistant::Helper for Test<'_> {
    fn account(&self) -> Option<dynamicgpu_core::setup::Account> {
        None
    }
    fn cannot_write(&self) -> Option<String> {
        None
    }
    fn name_host_gpu(
        &mut self,
        _: &dynamicgpu_core::hardware::Gpu,
    ) -> std::result::Result<(), String> {
        panic!("nothing was written")
    }
    fn restart_service(&mut self, unit: &str) -> std::result::Result<(), String> {
        panic!("{unit} is not DynamicGPU's to restart here")
    }
    fn reach_programs(
        &mut self,
        _: &dynamicgpu_core::setup::Account,
        _: &dynamicgpu_core::hardware::Gpu,
    ) -> std::result::Result<(), String> {
        Ok(())
    }
}

impl Backend for Test<'_> {
    fn root(&self) -> SystemRoot {
        System::root(self.sim).clone()
    }
    fn cannot_change(&self) -> Option<String> {
        None
    }
    fn switch(&mut self, request: &Request<'_>) -> Report {
        switch(self.sim, request)
    }
}

fn unconfirmed_nvidia() -> Sim {
    let sim = custom("01", &[(AUDIO, "snd_hda_intel")]);
    RoleStore::new(&sim.state).forget().unwrap();
    sim
}

#[test]
fn after_confirming_the_menu_shows_the_confirmed_gpu_and_nothing_was_touched() {
    let mut sim = unconfirmed_nvidia();
    let root = System::root(&sim).clone();
    let (next, out) = launch(&root, &sim.state.clone(), None, "yes\n");
    assert_eq!(next, Next::OpenMenu, "{out}");
    assert!(
        sim.ops.is_empty(),
        "confirming changed a device: {:?}",
        sim.ops
    );

    let (registry, state) = (usable_registry(), sim.state.clone());
    let mut menu_out = Vec::new();
    Menu {
        backend: &mut Test { sim: &mut sim },
        registry: &registry,
        state_dir: &state,
        input: &mut "6\n".as_bytes(),
        out: &mut menu_out,
        clear: false,
    }
    .run()
    .unwrap();
    let menu = String::from_utf8(menu_out).unwrap();
    assert!(
        menu.contains(&format!("PCI address:  {}", sim.gpu)),
        "{menu}"
    );
    assert!(!menu.contains("not confirmed"), "{menu}");
    assert!(menu.contains("6. Exit"), "{menu}");
    assert!(sim.ops.is_empty(), "{:?}", sim.ops);
}

#[test]
fn roles_are_not_changed_during_a_switch_or_while_the_gpu_is_away() {
    // A switch is running.
    let sim = unconfirmed_nvidia();
    let root = System::root(&sim).clone();
    let lock = StateStore::new(&sim.state).lock().unwrap();
    let (next, out) = launch(&root, &sim.state, None, "yes\n");
    drop(lock);
    assert_eq!(next, Next::Exit, "{out}");
    assert!(
        out.contains("The roles cannot be confirmed now: A switch is running"),
        "{out}"
    );
    assert!(!out.contains(ASKS), "{out}");
    assert!(RoleStore::new(&sim.state).load().unwrap().is_none());

    // The GPU is with the VM: the way back needs the roles it left with.
    let mut sim = custom("01", &[(AUDIO, "snd_hda_intel")]);
    let report = sim.request(Direction::ToVm, true, false);
    assert_eq!(report.outcome, Outcome::Completed, "{:?}", report.reasons);
    RoleStore::new(&sim.state).forget().unwrap();
    let ops = sim.ops.len();
    let root = System::root(&sim).clone();
    let (next, out) = launch(&root, &sim.state, None, "yes\n");
    assert_eq!(next, Next::Exit, "{out}");
    assert!(
        out.contains("The GPU is on the VM side. Return it to Linux first."),
        "{out}"
    );
    assert!(RoleStore::new(&sim.state).load().unwrap().is_none());
    assert_eq!(sim.ops.len(), ops, "nothing more was changed");
}
