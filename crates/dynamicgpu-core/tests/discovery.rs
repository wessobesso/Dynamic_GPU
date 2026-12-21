//! Discovery against simulated computers, plus a replay of a real one.

mod common;

use common::*;
use dynamicgpu_core::hardware::{GpuKind, Relation, Vendor};

#[test]
fn replayed_reference_machine() {
    let inv = inventory(&reference());
    assert!(!inv.physical, "a replay is not a hardware test");
    assert_eq!(inv.cpu.vendor, Vendor::Intel);
    assert!(inv.iommu.active);
    assert_eq!(inv.gpus.len(), 2);

    let intel = inv.gpu("0000:00:02.0").unwrap();
    assert_eq!(
        (intel.vendor, intel.kind),
        (Vendor::Intel, GpuKind::Integrated)
    );
    assert_eq!(intel.pci.driver.as_deref(), Some("i915"));
    assert_eq!(intel.display.active()[0].name, "card1-eDP-1");

    let nvidia = inv.gpu("0000:02:00.0").unwrap();
    assert_eq!(
        (nvidia.vendor, nvidia.kind),
        (Vendor::Nvidia, GpuKind::Discrete)
    );
    assert_eq!(nvidia.pci.iommu_group, Some(12));
    assert_eq!(nvidia.reset_methods, ["flr", "bus"]);
    assert_eq!(nvidia.related.len(), 1);
    assert_eq!(nvidia.related[0].address, "0000:02:00.1");
    assert!(nvidia.isolation_problems.is_empty());
    // Processes are never captured, so usage must not look like "unused".
    assert!(!nvidia.usage.complete);
}

#[test]
fn reference_snapshot_is_redacted() {
    for private in [
        "GPU UUID", "GPU-", "serial", "hostname", "cmdline", "/home/",
    ] {
        assert!(!REFERENCE.contains(private), "{private}");
    }
}

#[test]
fn amd_igpu_is_not_mistaken_for_discrete() {
    let inv = Machine::amd()
        .amd_igpu()
        .nvidia("0000:00:01.1", "01", 12)
        .inventory();
    assert_eq!(inv.cpu.vendor, Vendor::Amd);
    assert_eq!(inv.gpu("0000:c5:00.0").unwrap().kind, GpuKind::Integrated);
}

#[test]
fn amd_card_includes_every_function() {
    let inv = Machine::intel()
        .intel_igpu("i915")
        .amd_card("0000:00:01.0", 1, 30)
        .inventory();
    let gpu = inv.gpu("0000:03:00.0").unwrap();
    assert_eq!(gpu.kind, GpuKind::Discrete);
    let related: Vec<_> = gpu.related.iter().map(|d| d.address.as_str()).collect();
    assert_eq!(related, ["0000:03:00.1", "0000:03:00.2"]);
    assert!(gpu.isolation_problems.is_empty());
}

#[test]
fn arc_audio_is_found_on_its_separate_bus() {
    let inv = Machine::amd()
        .amd_igpu()
        .arc_card("0000:00:01.1", 1, 30)
        .inventory();
    let gpu = inv.gpu("0000:03:00.0").unwrap();
    assert_eq!(gpu.kind, GpuKind::Discrete);
    assert_eq!(gpu.related.len(), 1);
    assert_eq!(gpu.related[0].address, "0000:04:00.0");
    assert_eq!(gpu.related[0].relation, Relation::SameCard);
    assert_ne!(gpu.related[0].iommu_group, gpu.pci.iommu_group);
}

#[test]
fn unrelated_device_in_the_group_is_a_problem() {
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
    let gpu = inv.gpu("0000:01:00.0").unwrap();
    assert_eq!(gpu.isolation_problems.len(), 1);
    assert!(gpu.isolation_problems[0].contains("0000:05:00.0 (NVMe storage)"));
}

#[test]
fn unrelated_device_sharing_only_the_audio_group_is_a_problem() {
    let inv = Machine::amd()
        .amd_igpu()
        .arc_card("0000:00:01.1", 1, 30)
        .function(
            &["0000:00:1d.0", "0000:09:00.0"],
            (0x144d, 0xa80a),
            NVME,
            "nvme",
            31,
        )
        .inventory();
    assert_eq!(inv.gpu("0000:03:00.0").unwrap().isolation_problems.len(), 1);
}

#[test]
fn bridges_in_the_group_are_fine() {
    let inv = Machine::intel()
        .intel_igpu("i915")
        .bridge(&["0000:00:01.0"], 0x8086, 12)
        .function(
            &["0000:00:01.0", "0000:01:00.0"],
            (0x10de, 0x2d59),
            VGA,
            "nvidia",
            12,
        )
        .inventory();
    assert!(inv
        .gpu("0000:01:00.0")
        .unwrap()
        .isolation_problems
        .is_empty());
}

#[test]
fn virtual_functions_and_management_displays_are_not_gpus() {
    let inv = Machine::intel()
        .intel_igpu("xe")
        .function(&["0000:00:02.1"], (0x8086, 0x7d67), VGA, "", 1)
        .with(|m| {
            m.link(
                "/sys/devices/pci0000:00/0000:00:02.1/physfn",
                "/sys/devices/pci0000:00/0000:00:02.0",
            );
        })
        .nvidia("0000:00:01.0", "01", 12)
        .function(
            &["0000:00:1c.0", "0000:07:00.0"],
            (0x1a03, 0x2000),
            VGA,
            "ast",
            40,
        )
        .inventory();
    assert_eq!(inv.gpus.len(), 2);
    assert_eq!(inv.other_displays, ["0000:07:00.0 [1a03:2000]"]);
}

#[test]
fn wide_pci_domain_is_readable() {
    let inv = Machine::intel()
        .intel_igpu("i915")
        .nvidia("0000:00:01.0", "01", 12)
        .function(&["10000:e0:06.0"], (0x8086, 0x09ab), NVME, "nvme", 41)
        .inventory();
    assert!(inv.notes.is_empty(), "{:?}", inv.notes);
    assert!(inv
        .iommu
        .groups
        .iter()
        .any(|g| g.devices == ["10000:e0:06.0"]));
}

#[test]
fn usage_is_matched_by_device_number_per_gpu() {
    let inv = Machine::amd()
        .amd_igpu()
        .amd_card("0000:00:01.1", 1, 30)
        .process(1, "systemd", &[], "")
        .process(500, "any-compositor", &["226:0", "226:128"], "")
        .process(600, "game", &["226:129"], "")
        .process(
            700,
            "mapped-only",
            &[],
            "7f00-7f01 rw-s 0 00:06 9 /dev/dri/renderD129 (deleted)",
        )
        .inventory();
    let names = |a: &str| -> Vec<String> {
        inv.gpu(a)
            .unwrap()
            .usage
            .users
            .iter()
            .map(|u| u.name.clone())
            .collect()
    };
    // Both GPUs use amdgpu, and must still be told apart.
    assert_eq!(names("0000:c5:00.0"), ["any-compositor"]);
    assert_eq!(names("0000:03:00.0"), ["game", "mapped-only"]);
    assert!(inv.gpus.iter().all(|g| g.usage.complete));
}

#[test]
fn usage_covers_nvidia_vfio_and_audio_nodes() {
    let audio = "/sys/devices/pci0000:00/0000:00:01.0/0000:01:00.1/sound/card0/controlC0/dev";
    let inv = Machine::intel()
        .intel_igpu("i915")
        .nvidia("0000:00:01.0", "01", 12)
        .with(|m| {
            m.file(audio, "116:7")
                .file(
                    "/proc/driver/nvidia/gpus/0000:01:00.0/information",
                    "Device Minor: 3",
                )
                .file("/dev/nvidia3", "195:3")
                .file("/dev/nvidia0", "195:0")
                .file("/dev/vfio/12", "240:0");
        })
        .process(1, "systemd", &[], "")
        .process(10, "compute", &["195:3"], "")
        .process(11, "mixer", &["116:7"], "")
        .process(12, "qemu", &["240:0"], "")
        .process(13, "other-nvidia", &["195:0"], "")
        .inventory();
    let users = &inv.gpu("0000:01:00.0").unwrap().usage.users;
    let names: Vec<_> = users.iter().map(|u| u.name.as_str()).collect();
    assert_eq!(names, ["compute", "mixer", "qemu"]);
}

#[test]
fn hidden_processes_make_usage_incomplete() {
    let inv = Machine::intel()
        .intel_igpu("i915")
        .nvidia("0000:00:01.0", "01", 12)
        .process(900, "mine", &[], "")
        .inventory();
    let usage = &inv.gpu("0000:01:00.0").unwrap().usage;
    assert!(usage.users.is_empty() && !usage.complete);
}

#[test]
fn missing_iommu_is_reported() {
    let inv = Machine::intel()
        .without_iommu()
        .intel_igpu("i915")
        .nvidia("0000:00:01.0", "01", 12)
        .inventory();
    assert!(!inv.iommu.active);
    assert!(!inv
        .gpu("0000:01:00.0")
        .unwrap()
        .isolation_problems
        .is_empty());
}
