//! Every CPU, host GPU and primary GPU vendor combination, switched both ways.
//! Simulated only: this proves that the right parts are chosen and work together.

mod common;

use common::sim::*;
use common::{Machine, AUDIO};
use dynamicgpu_core::hardware::Vendor::{self, Amd, Intel, Nvidia};
use dynamicgpu_core::switching::{Direction::*, Outcome};

/// Add a card and return the address of its GPU.
fn card(m: Machine, vendor: Vendor, port: &str, bus: u8, group: u32) -> (Machine, String) {
    match vendor {
        Nvidia => (
            m.nvidia(port, &format!("{bus:02x}"), group),
            format!("0000:{bus:02x}:00.0"),
        ),
        Amd => (
            m.amd_card(port, bus, group),
            format!("0000:{:02x}:00.0", bus + 2),
        ),
        _ => (
            m.arc_card(port, bus, group),
            format!("0000:{:02x}:00.0", bus + 2),
        ),
    }
}

fn round_trips(name: &str, machine: &Machine, gpu: &str, allowed: bool) {
    let mut sim = Sim::new(machine.fixture().clone());
    assert_eq!(sim.gpu, gpu, "{name}");
    if !allowed {
        assert_eq!(sim.run(ToVm).outcome, Outcome::Refused, "{name}");
        assert_eq!(sim.check(ToVm).outcome, Outcome::Refused, "{name}");
        assert!(sim.ops.is_empty(), "{name}");
        return;
    }
    for _ in 0..2 {
        let report = sim.run(ToVm);
        assert_eq!(report.outcome, Outcome::Completed, "{name}: {report:#?}");
        assert_eq!(sim.not_on_vfio(), [""; 0], "{name}");
        let report = sim.run(ToHost);
        assert_eq!(report.outcome, Outcome::Completed, "{name}: {report:#?}");
        assert_eq!(sim.not_on_host(), [""; 0], "{name}");
        assert_eq!(sim.cut_off, [""; 0], "{name}");
    }
}

#[test]
fn every_vendor_combination() {
    let mut count = 0;
    for cpu in [Intel, Amd] {
        let base = || {
            match cpu {
                Intel => Machine::intel(),
                _ => Machine::amd(),
            }
            .function(
                &["0000:00:1f.3"],
                (0x8086, 0x7a50),
                AUDIO,
                "snd_hda_intel",
                9,
            )
        };
        for primary in [Intel, Amd, Nvidia] {
            // A discrete host card, on a higher and on a lower bus than the primary.
            for host in [Intel, Amd, Nvidia] {
                for (host_bus, bus) in [(0x80, 0x10), (0x10, 0x80)] {
                    let name = format!("{cpu} CPU, {host} card, {primary} at bus {bus:x}");
                    let (m, screen) = card(base(), host, "0000:00:01.0", host_bus, 40);
                    let m = m.screen(&screen, "DP-1");
                    let (m, gpu) = card(m, primary, "0000:00:06.0", bus, 60);
                    round_trips(&name, &m, &gpu, (host, primary) != (Nvidia, Nvidia));
                    count += 1;
                }
            }
            // An integrated host GPU, which has the CPU's vendor.
            let m = match cpu {
                Intel => base().intel_igpu("xe").screen("0000:00:02.0", "eDP-1"),
                _ => base().amd_igpu().screen("0000:c5:00.0", "eDP-1"),
            };
            let (m, gpu) = card(m, primary, "0000:00:06.0", 0x10, 60);
            round_trips(
                &format!("{cpu} CPU, integrated host, {primary}"),
                &m,
                &gpu,
                true,
            );
            count += 1;
        }
    }
    assert_eq!(count, 42);
}
