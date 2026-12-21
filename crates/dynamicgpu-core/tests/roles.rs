//! Role suggestion, confirmation and storage on simulated computers.

mod common;

use common::*;
use dynamicgpu_core::hardware::Inventory;
use dynamicgpu_core::roles::{choose, suggest, RoleStore, SavedRoles, Suggestion};

/// `(host, primary)` addresses, or `None` if nothing is suggested.
fn suggested(inv: &Inventory) -> Option<(String, String)> {
    match suggest(inv) {
        Suggestion::Suggested { roles, .. } => {
            Some((roles.host.address().into(), roles.primary.address().into()))
        }
        _ => None,
    }
}

fn pair(host: &str, primary: &str) -> Option<(String, String)> {
    Some((host.into(), primary.into()))
}

fn save(inv: &Inventory, host: &str, primary: &str) -> SavedRoles {
    SavedRoles::confirmed(choose(inv, host, primary).unwrap(), "2026-12-20".into())
}

#[test]
fn integrated_gpu_is_the_host() {
    assert_eq!(
        suggested(&inventory(&reference())),
        pair("0000:00:02.0", "0000:02:00.0")
    );
    let amd = Machine::amd()
        .amd_igpu()
        .amd_card("0000:00:01.1", 1, 30)
        .inventory();
    assert_eq!(suggested(&amd), pair("0000:c5:00.0", "0000:03:00.0"));
}

#[test]
fn integrated_gpu_stays_host_even_if_the_screen_is_on_the_card() {
    let inv = Machine::intel()
        .intel_igpu("i915")
        .nvidia("0000:00:01.0", "01", 12)
        .screen("0000:01:00.0", "DP-1")
        .inventory();
    assert_eq!(suggested(&inv), pair("0000:00:02.0", "0000:01:00.0"));
}

#[test]
fn two_discrete_gpus_follow_the_screen_not_the_vendor() {
    let pc = || {
        Machine::intel()
            .amd_card("0000:00:01.0", 1, 30)
            .nvidia("0000:00:06.0", "07", 12)
    };
    let amd_screen = pc().screen("0000:03:00.0", "DP-1").inventory();
    assert_eq!(suggested(&amd_screen), pair("0000:03:00.0", "0000:07:00.0"));
    let nvidia_screen = pc().screen("0000:07:00.0", "DP-1").inventory();
    assert_eq!(
        suggested(&nvidia_screen),
        pair("0000:07:00.0", "0000:03:00.0")
    );

    let both = pc()
        .screen("0000:03:00.0", "DP-1")
        .screen("0000:07:00.0", "DP-1")
        .inventory();
    assert!(matches!(suggest(&both), Suggestion::Ambiguous { .. }));
    assert!(matches!(
        suggest(&pc().inventory()),
        Suggestion::Ambiguous { .. }
    ));
}

#[test]
fn unclear_gpu_type_asks_the_user() {
    // An older AMD card has no on-card bridge to prove it is discrete.
    let inv = Machine::intel()
        .intel_igpu("i915")
        .bridge(&["0000:00:01.0"], 0x8086, 60)
        .function(
            &["0000:00:01.0", "0000:01:00.0"],
            (0x1002, 0x67df),
            VGA,
            "amdgpu",
            12,
        )
        .inventory();
    assert!(matches!(suggest(&inv), Suggestion::Ambiguous { .. }));
    assert!(choose(&inv, "0000:00:02.0", "0000:01:00.0").is_ok());
}

#[test]
fn anything_but_two_gpus_is_out_of_scope() {
    let one = Machine::intel().intel_igpu("i915").inventory();
    let three = Machine::intel()
        .intel_igpu("i915")
        .nvidia("0000:00:01.0", "01", 12)
        .nvidia("0000:00:06.0", "07", 14)
        .inventory();
    for inv in [one, three] {
        assert!(matches!(suggest(&inv), Suggestion::Unsupported { .. }));
    }
}

#[test]
fn bad_choices_are_refused() {
    let inv = inventory(&reference());
    assert!(
        choose(&inv, "0000:02:00.0", "0000:00:02.0").is_err(),
        "integrated primary"
    );
    assert!(
        choose(&inv, "0000:02:00.0", "0000:02:00.0").is_err(),
        "same GPU twice"
    );
    assert!(
        choose(&inv, "0000:00:02.0", "0000:09:00.0").is_err(),
        "no such GPU"
    );
    assert!(
        choose(&inv, "00:02.0", "02:00.0").is_ok(),
        "short addresses work"
    );
}

#[test]
fn roles_survive_new_bus_and_card_numbers() {
    let before = Machine::intel()
        .intel_igpu("i915")
        .nvidia("0000:00:01.0", "01", 12)
        .inventory();
    let saved = save(&before, "0000:00:02.0", "0000:01:00.0");
    // Same slot, but a new bus number, IOMMU group and card order.
    let after = Machine::intel()
        .nvidia("0000:00:01.0", "05", 17)
        .intel_igpu("i915")
        .inventory();
    assert_ne!(
        before.gpu("0000:00:02.0").unwrap().display.card,
        after.gpu("0000:00:02.0").unwrap().display.card
    );
    let roles = saved.resolve(&after).unwrap();
    assert_eq!(roles.primary.address(), "0000:05:00.0");
    assert_eq!(roles.host.address(), "0000:00:02.0");
}

#[test]
fn identical_cards_are_told_apart_by_slot() {
    let pc = |first: &str, second: &str| {
        Machine::intel()
            .nvidia("0000:00:01.0", first, 12)
            .nvidia("0000:00:06.0", second, 14)
            .inventory()
    };
    let saved = save(&pc("01", "02"), "0000:01:00.0", "0000:02:00.0");
    let swapped = pc("02", "01");
    let roles = saved.resolve(&swapped).unwrap();
    assert_eq!(roles.host.address(), "0000:02:00.0");
    assert_eq!(roles.primary.address(), "0000:01:00.0");
}

#[test]
fn changed_hardware_needs_a_new_confirmation() {
    let nvidia = Machine::intel()
        .intel_igpu("i915")
        .nvidia("0000:00:01.0", "01", 12);
    let saved = save(&nvidia.inventory(), "0000:00:02.0", "0000:01:00.0");
    let moved = Machine::intel()
        .intel_igpu("i915")
        .nvidia("0000:00:06.0", "01", 12);
    let replaced = Machine::intel()
        .intel_igpu("i915")
        .amd_card("0000:00:01.0", 1, 30);
    let added = nvidia.nvidia("0000:00:06.0", "07", 14);
    for pc in [moved, replaced, added] {
        assert!(saved.resolve(&pc.inventory()).is_err());
    }
}

#[test]
fn store_round_trip_and_damage() {
    let dir = temp_dir("roles");
    let store = RoleStore::new(&dir);
    assert!(store.load().unwrap().is_none());

    let saved = save(&inventory(&reference()), "0000:00:02.0", "0000:02:00.0");
    store.save(&saved).unwrap();
    assert_eq!(store.load().unwrap(), Some(saved.clone()));
    let text = std::fs::read_to_string(store.path()).unwrap();
    assert!(
        !text.contains("0000:02:00.0") && !text.contains("card0"),
        "{text}"
    );

    std::fs::write(store.path(), "{ damaged").unwrap();
    assert!(store.load().is_err());
    let future = SavedRoles {
        version: 99,
        ..saved
    };
    std::fs::write(store.path(), serde_json::to_string(&future).unwrap()).unwrap();
    assert!(store.load().is_err());
    std::fs::remove_dir_all(dir).unwrap();
}
