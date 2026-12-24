//! Implementation selection on simulated computers.

mod common;

use common::*;
use dynamicgpu_core::hardware::{Inventory, Vendor};
use dynamicgpu_core::roles::{choose, suggest, SavedRoles, Suggestion};
use dynamicgpu_core::selection::{select, Registry, Selection, Status, VerifiedSetup};
use Vendor::{Amd, Intel, Nvidia};

fn confirmed(inv: &Inventory) -> SavedRoles {
    let Suggestion::Suggested { roles, .. } = suggest(inv) else {
        panic!("no suggestion")
    };
    SavedRoles::confirmed(roles, "2026-12-20".into())
}

fn matched(s: &Selection) -> Vec<Option<Vendor>> {
    s.matches.iter().map(|m| m.implementation).collect()
}

/// A registry as it might look later: everything written, and the reference
/// machine verified with the Rust code.
fn future_registry() -> Registry {
    let mut r = Registry::current();
    for i in &mut r.implementations {
        i.available = true;
    }
    let verified: Vec<VerifiedSetup> = r
        .verified
        .iter()
        .map(|v| VerifiedSetup {
            rust: true,
            ..v.clone()
        })
        .collect();
    r.verified = verified;
    r
}

/// Pretend a replay is a real computer, only to reach the final gate.
fn as_if_physical(mut inv: Inventory) -> Inventory {
    inv.physical = true;
    inv
}

#[test]
fn every_target_combination_selects_its_own_parts() {
    let igpu = |m: Machine, a: &str| m.screen(a, "eDP-1");
    let i = || igpu(Machine::intel().intel_igpu("i915"), "0000:00:02.0");
    let a = || igpu(Machine::amd().amd_igpu(), "0000:c5:00.0");
    let port = "0000:00:01.0";
    let cases = [
        (
            "1 Intel, Intel iGPU, NVIDIA",
            i().nvidia(port, "01", 12),
            [Intel, Intel, Nvidia],
        ),
        (
            "2 AMD, AMD iGPU, NVIDIA",
            a().nvidia(port, "01", 12),
            [Amd, Amd, Nvidia],
        ),
        (
            "3 Intel, Intel iGPU, AMD",
            i().amd_card(port, 1, 30),
            [Intel, Intel, Amd],
        ),
        (
            "4 AMD, AMD iGPU, AMD",
            a().amd_card(port, 1, 30),
            [Amd, Amd, Amd],
        ),
        (
            "5 Intel, Intel iGPU, Arc",
            i().arc_card(port, 1, 30),
            [Intel, Intel, Intel],
        ),
        (
            "6 AMD, AMD iGPU, Arc",
            a().arc_card(port, 1, 30),
            [Amd, Amd, Intel],
        ),
        (
            "7a Intel, AMD card, NVIDIA",
            Machine::intel()
                .amd_card("0000:00:06.0", 7, 30)
                .screen("0000:09:00.0", "DP-1")
                .nvidia(port, "01", 12),
            [Intel, Amd, Nvidia],
        ),
        (
            "7c AMD, NVIDIA card, Arc",
            Machine::amd()
                .nvidia("0000:00:06.0", "07", 14)
                .screen("0000:07:00.0", "DP-1")
                .arc_card(port, 1, 30),
            [Amd, Nvidia, Intel],
        ),
        (
            "8a AMD, NVIDIA card, AMD",
            Machine::amd()
                .nvidia("0000:00:06.0", "07", 14)
                .screen("0000:07:00.0", "DP-1")
                .amd_card(port, 1, 30),
            [Amd, Nvidia, Amd],
        ),
        (
            "8b AMD, AMD card, identical AMD",
            Machine::amd()
                .amd_card("0000:00:06.0", 7, 40)
                .screen("0000:09:00.0", "DP-1")
                .amd_card(port, 1, 30),
            [Amd, Amd, Amd],
        ),
    ];
    for (name, machine, expected) in cases {
        let inv = machine.inventory();
        let saved = confirmed(&inv);

        let now = select(&inv, Some(&saved), &Registry::current());
        assert_eq!(matched(&now), expected.map(Some), "{name}");
        // Only NVIDIA switching has ever moved a real GPU.
        let expected_status = match expected[2] {
            Nvidia => Status::Unverified,
            _ => Status::Experimental,
        };
        assert_eq!(now.status, expected_status, "{name}: {:?}", now.reasons);
        assert_eq!(now.permits(false), expected[2] == Nvidia, "{name}");
        assert!(now.permits(true), "{name}");
        let says = |s: &Selection, t: &str| s.reasons.iter().any(|r| r.contains(t));
        assert_eq!(says(&now, "is not supported yet"), expected[2] != Nvidia);
        // Parts that were only simulated are named, also next to tested ones.
        assert_eq!(says(&now, "with this CPU vendor"), expected[0] != Intel);
        assert_eq!(
            says(&now, "with this host GPU vendor"),
            expected[1] != Intel
        );

        let later = select(&as_if_physical(inv), Some(&saved), &future_registry());
        assert_eq!(later.status, expected_status, "{name}: {:?}", later.reasons);
    }
}

/// The registry claims exactly what docs/VERIFICATION.md records.
#[test]
fn the_registry_claims_only_what_was_tested_on_real_hardware() {
    use dynamicgpu_core::selection::Part;
    let registry = Registry::current();
    let tested: Vec<_> = (registry.implementations.iter())
        .filter(|i| !i.simulated)
        .map(|i| (i.part, i.vendor))
        .collect();
    let expected = [
        (Part::Platform, Intel),
        (Part::Host, Intel),
        (Part::Switching, Nvidia),
    ];
    assert_eq!(tested, expected);
    assert!(!registry.is_experimental(Nvidia));
    assert!(registry.is_experimental(Amd) && registry.is_experimental(Intel));
    // One round trip without a VM is not the full test.
    assert!(registry.verified.iter().all(|v| !v.rust));

    let inv = as_if_physical(inventory(&reference()));
    let s = select(&inv, Some(&confirmed(&inv)), &registry);
    assert_eq!(s.status, Status::Unverified);
    assert!(s.verified_with_scripts && s.changes.is_empty());
    assert!(s.permits(false));
    // A trial opens nothing but untested code.
    let unconfirmed = select(&inv, None, &registry);
    assert_eq!(unconfirmed.status, Status::RolesUnconfirmed);
    assert!(!unconfirmed.permits(true));
}

#[test]
fn only_a_verified_physical_confirmed_setup_passes() {
    let replay = inventory(&reference());
    let saved = confirmed(&replay);
    let registry = future_registry();

    let simulated = select(&replay, Some(&saved), &registry);
    assert_eq!(simulated.status, Status::Unverified);

    let physical = as_if_physical(replay);
    let unconfirmed = select(&physical, None, &registry);
    assert_eq!(unconfirmed.status, Status::RolesUnconfirmed);

    let ok = select(&physical, Some(&saved), &registry);
    assert_eq!(ok.status, Status::Verified, "{:?}", ok.reasons);
    assert!(ok.permits(false));
}

#[test]
fn script_verification_does_not_count_for_rust() {
    let mut registry = future_registry();
    registry.verified[0].rust = false;
    let inv = as_if_physical(inventory(&reference()));
    let s = select(&inv, Some(&confirmed(&inv)), &registry);
    assert_eq!(s.status, Status::Unverified);
    assert!(s.verified_with_scripts);
}

#[test]
fn every_update_requires_revalidation() {
    let base = as_if_physical(inventory(&reference()));
    let saved = confirmed(&base);
    type Edit = fn(&mut Inventory);
    let edits: [(&str, Edit); 6] = [
        ("kernel", |i| {
            i.machine.kernel = Some("7.4.0-arch1-1".into())
        }),
        ("system firmware", |i| {
            i.machine.firmware_version = Some("Q6CN80WW".into())
        }),
        ("primary GPU driver", |i| {
            i.driver_versions.insert("nvidia".into(), "625.10".into());
        }),
        ("primary GPU video BIOS", |i| {
            i.gpus.iter_mut().for_each(|g| g.video_bios = None)
        }),
        ("host GPU firmware package", |i| {
            i.firmware_packages
                .insert("linux-firmware-intel".into(), "20270101-1".into());
        }),
        ("primary GPU firmware package", |i| {
            i.firmware_packages
                .insert("linux-firmware-nvidia".into(), "20270101-1".into());
        }),
    ];
    for (item, edit) in edits {
        let mut inv = base.clone();
        edit(&mut inv);
        let s = select(&inv, Some(&saved), &future_registry());
        assert_eq!(
            s.status,
            Status::RevalidationRequired,
            "{item}: {:?}",
            s.reasons
        );
        let changed: Vec<_> = s.changes.iter().map(|c| c.item.as_str()).collect();
        assert_eq!(changed, [item]);
        assert!(s.status != Status::Verified);
    }
}

#[test]
fn same_parts_in_another_computer_are_unverified() {
    let mut inv = as_if_physical(inventory(&reference()));
    inv.machine.product = Some("Another Laptop".into());
    let s = select(&inv, Some(&confirmed(&inv)), &future_registry());
    assert_eq!(s.status, Status::Unverified);
}

#[test]
fn known_problems_are_refused() {
    let amd = |kernel: &str| {
        Machine::amd()
            .amd_igpu()
            .screen("0000:c5:00.0", "eDP-1")
            .amd_card("0000:00:01.1", 1, 30)
            .with(|m| {
                m.file("/proc/sys/kernel/osrelease", kernel);
            })
            .inventory()
    };
    let status = |inv: &Inventory| select(inv, Some(&confirmed(inv)), &Registry::current()).status;
    let usable = status(&amd("7.3.9-arch1-1"));
    assert_ne!(usable, Status::Unsupported);
    for (first, middle, last, before, after) in [
        ("6.6.122", "6.6.125", "6.6.129", "6.6.121", "6.6.130"),
        ("6.12.67", "6.12.70", "6.12.76", "6.12.66", "6.12.100"),
        ("6.18.7", "6.18.12", "6.18.16", "6.18.6", "6.18.80"),
        ("6.19.0", "6.19.3", "6.19.9", "6.18.69", "6.19.10"),
    ] {
        for bad in [first, middle, last] {
            let kernel = format!("{bad}-arch1-1");
            assert_eq!(status(&amd(&kernel)), Status::Unsupported, "{bad}");
        }
        for good in [before, after] {
            assert_eq!(status(&amd(&format!("{good}-zen1"))), usable, "{good}");
        }
    }

    // An RX 5700 XT needs vendor-reset, and Linux must actually prefer it.
    let navi10 = |methods: &str| {
        let (slot, up) = ("0000:00:01.1", "0000:01:00.0");
        let (down, gpu) = ("0000:02:00.0", "0000:03:00.0");
        Machine::amd()
            .amd_igpu()
            .screen("0000:c5:00.0", "eDP-1")
            .bridge(&[slot], 0x1022, 80)
            .bridge(&[slot, up], 0x1002, 81)
            .bridge(&[slot, up, down], 0x1002, 82)
            .function(&[slot, up, down, gpu], (0x1002, 0x731f), VGA, "amdgpu", 30)
            .with(|m| {
                let dir = m.fixture().links[&format!("/sys/bus/pci/devices/{gpu}")].clone();
                m.file(&format!("{dir}/reset_method"), methods);
            })
            .inventory()
    };
    for methods in ["", "bus", "pm bus", "bus device_specific"] {
        assert_eq!(status(&navi10(methods)), Status::Unsupported, "{methods}");
    }
    assert_eq!(status(&navi10("device_specific bus")), usable);

    let rtx = Machine::intel()
        .intel_igpu("i915")
        .function(
            &["0000:00:01.0", "0000:01:00.0"],
            (0x10de, 0x2b85),
            VGA,
            "nvidia",
            12,
        )
        .inventory();
    assert_eq!(status(&rtx), Status::Unsupported);
}

#[test]
fn fixable_problems_are_explained() {
    let reasons = |m: Machine| {
        let inv = m.inventory();
        let s = select(&inv, Some(&confirmed(&inv)), &future_registry());
        assert_eq!(s.status, Status::ActionNeeded, "{:?}", s.reasons);
        s.reasons.join("\n")
    };
    let port = "0000:00:01.0";

    let intel = Machine::intel()
        .without_iommu()
        .intel_igpu("i915")
        .screen("0000:00:02.0", "eDP-1");
    assert!(reasons(intel.nvidia(port, "01", 12)).contains("intel_iommu=on"));
    let amd = Machine::amd()
        .without_iommu()
        .amd_igpu()
        .screen("0000:c5:00.0", "eDP-1");
    let amd = reasons(amd.nvidia(port, "01", 12));
    assert!(amd.contains("AMD-Vi") && !amd.contains("intel_iommu"));

    let on_card = Machine::intel()
        .intel_igpu("i915")
        .nvidia(port, "01", 12)
        .screen("0000:01:00.0", "DP-1");
    assert!(reasons(on_card).contains("primary GPU is driving a screen (card1-DP-1)"));

    let nouveau = Machine::intel()
        .intel_igpu("i915")
        .screen("0000:00:02.0", "eDP-1")
        .function(
            &[port, "0000:01:00.0"],
            (0x10de, 0x2d59),
            VGA,
            "nouveau",
            12,
        );
    assert!(reasons(nouveau).contains("nouveau driver; DynamicGPU needs nvidia"));
}

#[test]
fn shared_iommu_group_is_refused() {
    let inv = Machine::intel()
        .intel_igpu("i915")
        .nvidia("0000:00:01.0", "01", 12)
        .function(
            &["0000:00:1d.0", "0000:05:00.0"],
            (0x144d, 0xa80a),
            NVME,
            "nvme",
            12,
        )
        .inventory();
    let s = select(&inv, Some(&confirmed(&inv)), &future_registry());
    assert_eq!(s.status, Status::Unsupported);
    assert!(s.reasons[0].contains("NVMe storage"));
}

#[test]
fn ambiguous_roles_select_nothing_for_the_gpus() {
    let inv = Machine::intel()
        .nvidia("0000:00:01.0", "01", 12)
        .amd_card("0000:00:06.0", 7, 30)
        .inventory();
    let s = select(&inv, None, &future_registry());
    assert_eq!(s.status, Status::RolesUnclear);
    assert_eq!(matched(&s), [Some(Intel)]);

    let saved = SavedRoles::confirmed(
        choose(&inv, "0000:09:00.0", "0000:01:00.0").unwrap(),
        "2026-12-20".into(),
    );
    let s = select(&inv, Some(&saved), &future_registry());
    assert_eq!(matched(&s), [Some(Intel), Some(Amd), Some(Nvidia)]);
}

#[test]
fn gpu_on_vfio_uses_the_remembered_driver() {
    let pc = |driver: &str| {
        Machine::intel()
            .intel_igpu("i915")
            .screen("0000:00:02.0", "eDP-1")
            .bridge(&["0000:00:01.0"], 0x8086, 60)
            .function(
                &["0000:00:01.0", "0000:01:00.0"],
                (0x10de, 0x2d59),
                VGA,
                driver,
                12,
            )
            .inventory()
    };
    let saved = confirmed(&pc("nvidia"));
    let away = pc("vfio-pci");
    let s = select(&away, Some(&saved), &future_registry());
    assert_eq!(s.status, Status::Unverified, "{:?}", s.reasons);
    let s = select(&away, None, &future_registry());
    assert_eq!(s.status, Status::ActionNeeded);
}

/// Their driver shares one control device, so the desktop looks like a GPU user.
#[test]
fn two_nvidia_gpus_are_refused() {
    let inv = Machine::intel()
        .nvidia("0000:00:06.0", "07", 14)
        .screen("0000:07:00.0", "DP-1")
        .nvidia("0000:00:01.0", "01", 12)
        .inventory();
    let s = select(
        &as_if_physical(inv.clone()),
        Some(&confirmed(&inv)),
        &future_registry(),
    );
    assert_eq!(s.status, Status::Unsupported);
    assert!(s.reasons[0].contains("Two NVIDIA GPUs"));
}

#[test]
fn intel_dg1_is_refused() {
    let card = |id| {
        let (slot, up, down) = ("0000:00:06.0", "0000:01:00.0", "0000:02:01.0");
        let inv = Machine::intel()
            .intel_igpu("xe")
            .screen("0000:00:02.0", "eDP-1")
            .bridge(&[slot], 0x8086, 80)
            .bridge(&[slot, up], 0x8086, 81)
            .bridge(&[slot, up, down], 0x8086, 82)
            .function(
                &[slot, up, down, "0000:03:00.0"],
                (0x8086, id),
                VGA,
                "i915",
                30,
            )
            .inventory();
        select(&inv, Some(&confirmed(&inv)), &future_registry()).status
    };
    assert_eq!(card(0x4905), Status::Unsupported);
    assert_eq!(card(0x56a0), Status::Experimental);
}
