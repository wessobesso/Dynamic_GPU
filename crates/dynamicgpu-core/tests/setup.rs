//! Installation, removal and status on simulated computers.

mod common;

use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::PathBuf;

use common::sim::*;
use common::{Machine, Replay, AUDIO};
use dynamicgpu_core::discovery::SystemRoot;
use dynamicgpu_core::hardware::{discover, Inventory};
use dynamicgpu_core::roles::{suggest, RoleStore, Roles, Suggestion};
use dynamicgpu_core::setup::{self, Account, Item, Level};
use dynamicgpu_core::shared::record::StateStore;
use dynamicgpu_core::status::{self, Owner, Role};
use dynamicgpu_core::switching::{Direction::*, Outcome};
use dynamicgpu_core::vm_guard::allow_start;

const RULE: &str = "/etc/udev/rules.d/99-dynamicgpu-host-gpu.rules";
const GUARD: &str = "/etc/libvirt/hooks/qemu.d/50-dynamicgpu";
const SESSION: &str = "/home/tester/.config/plasma-workspace/env/50-dynamicgpu-host-gpu.sh";

struct Pc {
    _replay: Replay,
    root: SystemRoot,
    state: PathBuf,
    account: Account,
}

/// An Arch computer with everything installed except DynamicGPU's own files.
fn machine() -> Machine {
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
        .nvidia("0000:00:01.0", "01", 12)
        .with(|m| {
            for program in [
                "sudo",
                "modprobe",
                "journalctl",
                "loginctl",
                "busctl",
                "systemctl",
                "systemd-inhibit",
                "kwin_wayland",
                "qdbus6",
                "wayland-info",
                "wpctl",
                "nvidia-smi",
                "nvidia-modprobe",
                "qemu-system-x86_64",
            ] {
                m.file(&format!("/usr/bin/{program}"), "");
            }
            m.file(
                "/etc/os-release",
                "PRETTY_NAME=\"CachyOS\"\nID=cachyos\nID_LIKE=arch",
            );
            m.file("/proc/cmdline", "quiet");
            m.file(
                "/usr/lib/modules/7.3.9-arch1-1/modules.dep",
                "kernel/drivers/vfio/pci/vfio-pci.ko.zst: kernel/drivers/vfio/vfio.ko.zst",
            );
            m.file("/usr/share/glvnd/egl_vendor.d/50_mesa.json", "");
            m.file("/usr/share/vulkan/icd.d/intel_icd.json", "");
            m.file("/home/tester/.config/kwinrc", "");
            m.file("/etc/udev/rules.d/10-other.rules", "");
        })
}

fn pc(machine: Machine) -> Pc {
    let replay = Replay::new(machine.fixture());
    let root = replay.root();
    let own = fs::metadata("/proc/self").unwrap();
    Pc {
        state: root.path("/var/lib/dynamicgpu"),
        root,
        _replay: replay,
        account: Account {
            name: "tester".into(),
            uid: own.uid(),
            gid: own.gid(),
            home: "/home/tester".into(),
        },
    }
}

fn roles(inventory: &Inventory) -> Roles<'_> {
    match suggest(inventory) {
        Suggestion::Suggested { roles, .. } => roles,
        _ => panic!("no suggestion"),
    }
}

impl Pc {
    fn check(&self) -> Vec<Item> {
        let inventory = discover(&self.root).unwrap();
        let account = Some(&self.account);
        setup::check(
            &self.root,
            &inventory,
            Some(roles(&inventory)),
            account,
            &self.state,
        )
    }
    fn problems(&self) -> Vec<String> {
        let bad = |i: &Item| i.level == Level::Problem;
        self.check()
            .into_iter()
            .filter(bad)
            .map(|i| i.text)
            .collect()
    }
    fn install(&self) -> Result<Vec<String>, String> {
        let inventory = discover(&self.root).unwrap();
        setup::install(&self.root, roles(&inventory), &self.account, &self.state)
            .map_err(|e| e.to_string())
    }
    fn text(&self, path: &str) -> Option<String> {
        fs::read_to_string(self.root.path(path)).ok()
    }
    /// Every path below the simulated root.
    fn tree(&self) -> Vec<PathBuf> {
        fn walk(dir: PathBuf, all: &mut Vec<PathBuf>) {
            for e in fs::read_dir(dir).unwrap().flatten() {
                all.push(e.path());
                if e.file_type().unwrap().is_dir() {
                    walk(e.path(), all);
                }
            }
        }
        let mut all = Vec::new();
        walk(self.root.path("/"), &mut all);
        all.sort();
        all
    }
}

#[test]
fn installing_and_removing_leaves_no_trace() {
    let pc = pc(machine());
    assert_eq!(pc.problems().len(), 1, "{:?}", pc.problems());
    let before = pc.tree();
    assert_eq!(pc.install().unwrap(), [RULE, SESSION]);

    let rule = pc.text(RULE).unwrap();
    // Address and model together: a shifted address must not name another GPU.
    let host = "KERNELS==\"0000:00:02.0\", ATTRS{vendor}==\"0x8086\", ATTRS{device}==\"0x7d67\"";
    assert!(
        rule.matches(host).count() == 2 && !rule.contains('@'),
        "{rule}"
    );
    let session = pc.text(SESSION).unwrap();
    assert!(session.contains("50_mesa.json") && session.contains("intel_icd.json"));
    assert!(!session.contains('@'));

    // The stable name appears only after a restart.
    assert!(pc.problems()[0].contains("Restart the computer"));
    fs::write(pc.root.path("/dev/dri/host-card"), "226:0").unwrap();
    assert_eq!(pc.problems(), [""; 0]);
    fs::remove_file(pc.root.path("/dev/dri/host-card")).unwrap();

    assert!(pc.install().unwrap_err().contains("already installed"));
    let removed = setup::remove(&pc.root, &pc.state).unwrap();
    assert_eq!(removed.files.len(), 2);
    let left: Vec<_> = pc
        .tree()
        .into_iter()
        .filter(|p| !before.contains(p))
        .collect();
    // Only the state directory remains, with its empty lock.
    let lock = pc.state.join("lock");
    assert!(left.iter().all(|p| lock.starts_with(p)), "{left:?}");
    assert!(setup::remove(&pc.root, &pc.state).is_err());
}

#[test]
fn files_of_other_people_are_never_replaced() {
    for path in [RULE, SESSION] {
        let pc = pc(machine().with(|m| {
            m.file(path, "mine");
        }));
        assert!(pc
            .install()
            .unwrap_err()
            .contains("not written by DynamicGPU"));
        assert_eq!(pc.text(path).unwrap(), "mine");
        assert!(setup::remove(&pc.root, &pc.state).is_err());
    }
    // The reference laptop's older setup does the same job under another name.
    let older = "/home/tester/.config/plasma-workspace/env/50-dynamicgpu-intel-compositor.sh";
    let pc = pc(machine().with(|m| {
        m.file(older, "export KWIN_DRM_DEVICES=/dev/dri/intel-card");
    }));
    assert_eq!(pc.problems(), [""; 0]);
    assert!(pc.install().unwrap_err().contains("already chooses"));
    assert!(pc.text(RULE).is_none());
    for elsewhere in [
        "/etc/environment",
        "/etc/environment.d/gpu.conf",
        "/etc/xdg/plasma-workspace/env/gpu.sh",
        "/home/tester/.config/environment.d/gpu.conf",
    ] {
        let pc = self::pc(machine().with(|m| {
            m.file(elsewhere, "KWIN_DRM_DEVICES=/dev/dri/card0");
        }));
        assert!(pc.install().unwrap_err().contains(elsewhere));
    }
}

#[test]
fn libvirt_is_guarded_wherever_it_is_installed() {
    let older = "/home/tester/.config/plasma-workspace/env/50-dynamicgpu-intel-compositor.sh";
    let libvirt = |other_settings: bool| {
        pc(machine().with(|m| {
            m.file("/usr/bin/virsh", "");
            m.file("/usr/bin/dynamicgpu", "");
            if other_settings {
                m.file(older, "export KWIN_DRM_DEVICES=/dev/dri/intel-card");
            }
        }))
    };
    let full = libvirt(false);
    assert_eq!(full.install().unwrap(), [RULE, SESSION, GUARD]);

    // Where the desktop is already set up, only the guard is added.
    let pc = libvirt(true);
    assert!(pc.problems()[0].contains("before the GPU has moved"));
    assert_eq!(pc.install().unwrap(), [GUARD]);
    assert_eq!(pc.problems(), [""; 0]);
    let mode = fs::metadata(pc.root.path(GUARD)).unwrap().mode();
    assert_eq!(mode & 0o777, 0o755);

    // A guard that cannot work is reported.
    fs::remove_file(pc.root.path("/usr/bin/dynamicgpu")).unwrap();
    assert!(pc.problems()[0].contains("installed as a package"));
    fs::set_permissions(pc.root.path(GUARD), fs::Permissions::from_mode(0o644)).unwrap();
    assert!(pc.problems()[0].contains("cannot run"));

    assert_eq!(setup::remove(&pc.root, &pc.state).unwrap().files, [GUARD]);
    assert!(!pc.root.path("/etc/libvirt").exists());
}

/// What libvirt sends for a VM with these PCI devices.
fn vm(devices: &[&str], managed: &str) -> String {
    let one = |a: &&str| {
        let (bus, slot, function) = (&a[5..7], &a[8..10], &a[11..]);
        format!(
            "<hostdev mode='subsystem' type='pci' managed='{managed}'><source><address domain='0x0000' bus='0x{bus}' slot='0x{slot}' function='0x{function}'/></source></hostdev>"
        )
    };
    let all: String = devices.iter().map(one).collect();
    format!("<domain type='kvm'><devices>{all}</devices></domain>")
}

#[test]
fn a_vm_starts_only_after_its_gpu_has_moved() {
    let amd = || Machine::amd().amd_igpu().screen("0000:c5:00.0", "eDP-1");
    for (machine, vendor) in [
        (machine(), "NVIDIA"),
        (amd().amd_card("0000:00:01.1", 1, 30), "AMD"),
        (amd().arc_card("0000:00:01.1", 1, 30), "Intel"),
    ] {
        let mut sim = Sim::new(machine.fixture().clone());
        let root = dynamicgpu_core::shared::system::System::root(&sim).clone();
        let state = sim.state.clone();
        let (gpu, audio, host) = (sim.gpu.clone(), sim.companions[0].clone(), sim.host.clone());
        let start = |devices: &[&str], managed| allow_start(&root, &state, &vm(devices, managed));

        for managed in ["yes", "no"] {
            // Asking for any part is enough: libvirt resets the whole card.
            for devices in [&[gpu.as_str(), &audio][..], &[&gpu], &[&audio]] {
                let why = start(devices, managed).unwrap_err();
                assert!(why.contains("switch-to-vm"), "{vendor}: {why}");
            }
        }
        // Other VMs are none of our business.
        assert_eq!(start(&[], "yes"), Ok(()));
        assert_eq!(start(&["0000:00:1f.3"], "yes"), Ok(()));

        assert_eq!(sim.run(ToVm).outcome, Outcome::Completed);
        assert_eq!(start(&[&gpu, &audio], "no"), Ok(()));
        assert_eq!(start(&[&gpu, &audio], "yes").is_ok(), vendor != "Intel");
        assert!(
            start(&[&gpu, &host], "no").is_err(),
            "the host GPU must stay"
        );

        // Not while a switch is running.
        let lock = StateStore::new(&state).lock().unwrap();
        assert!(start(&[&gpu], "no").unwrap_err().contains("right now"));
        drop(lock);

        assert_eq!(sim.run(ToHost).outcome, Outcome::Completed);
        assert!(start(&[&gpu, &audio], "no").is_err());

        assert_eq!(sim.run(ToVm).outcome, Outcome::Completed);
        sim.lose_driver(&audio);
        assert!(start(&[&gpu], "no").unwrap_err().contains("no driver"));
        let mut sim = Sim::new(machine.fixture().clone());
        let root = dynamicgpu_core::shared::system::System::root(&sim).clone();
        let state = sim.state.clone();
        let start = |devices: &[&str], managed| allow_start(&root, &state, &vm(devices, managed));

        // Nor when only a part has moved, or the last switch went wrong.
        sim.fault_on
            .insert(format!("unbind {gpu} vfio-pci"), Fault::Refused);
        assert_eq!(sim.run(ToVm).outcome, Outcome::Completed);
        assert_eq!(sim.run(ToHost).outcome, Outcome::NeedsAttention);
        assert!(start(&[&gpu], "no").unwrap_err().contains("did not finish"));
    }
}

#[test]
fn an_edited_file_survives_removal() {
    let pc = pc(machine());
    pc.install().unwrap();
    fs::write(pc.root.path(SESSION), "edited").unwrap();
    assert!(pc.problems()[0].contains("changed"));
    let removed = setup::remove(&pc.root, &pc.state).unwrap();
    assert_eq!(removed.kept, [SESSION]);
    assert_eq!(pc.text(SESSION).unwrap(), "edited");
    assert!(pc.text(RULE).is_none());
}

#[test]
fn a_failed_installation_is_undone() {
    // A file where a directory has to go makes the second write fail.
    let pc = pc(machine().with(|m| {
        m.file("/home/tester/.config/plasma-workspace", "a file");
    }));
    let why = pc.install().unwrap_err();
    assert!(why.contains("Everything was undone"), "{why}");
    assert!(pc.text(RULE).is_none());
    assert!(!pc.state.join("setup.json").exists());
}

#[test]
fn root_and_other_distributions_are_refused() {
    let mut a = pc(machine());
    a.account.uid = 0;
    assert!(a
        .install()
        .unwrap_err()
        .contains("account that uses the desktop"));
    let b = pc(machine().with(|m| {
        m.file("/etc/os-release", "ID=fedora\nPRETTY_NAME=\"not arch\"");
    }));
    assert!(b.install().unwrap_err().contains("Arch-based"));
    assert!(b.problems()[0].contains("Arch-based"));
}

#[test]
fn each_host_vendor_gets_its_own_graphics_files() {
    let amd = Machine::amd()
        .amd_igpu()
        .screen("0000:c5:00.0", "eDP-1")
        .amd_card("0000:00:01.1", 1, 30);
    let nvidia = Machine::intel()
        .nvidia("0000:00:01.0", "01", 12)
        .screen("0000:01:00.0", "DP-1")
        .amd_card("0000:00:06.0", 5, 30);
    for (m, egl, icd, address) in [
        (
            amd,
            "50_mesa.json",
            "radeon_icd.x86_64.json",
            "0000:c5:00.0",
        ),
        (nvidia, "10_nvidia.json", "nvidia_icd.json", "0000:01:00.0"),
    ] {
        let pc = pc(m.with(|m| {
            m.file(&format!("/usr/share/glvnd/egl_vendor.d/{egl}"), "");
            m.file(&format!("/usr/share/vulkan/icd.d/{icd}"), "");
        }));
        let inventory = discover(&pc.root).unwrap();
        let files = setup::plan(&pc.root, roles(&inventory), &pc.account).unwrap();
        assert!(files[0].text.contains(address));
        assert!(files[1].text.contains(egl) && files[1].text.contains(icd));
    }
    // Pointing at a driver that is not installed would break every Vulkan program.
    let pc = pc(machine());
    fs::remove_file(pc.root.path("/usr/share/vulkan/icd.d/intel_icd.json")).unwrap();
    let inventory = discover(&pc.root).unwrap();
    let files = setup::plan(&pc.root, roles(&inventory), &pc.account).unwrap();
    assert!(!files[1].text.contains("VK_DRIVER_FILES"));
    assert!(files[1].text.trim_end().ends_with("fi"));
}

#[test]
fn configuration_problems_are_found() {
    let cases = [
        ("/proc/cmdline", "vfio-pci.ids=10de:2d59", "vfio-pci.ids"),
        (
            "/proc/cmdline",
            "pcie_acs_override=downstream",
            "really isolated",
        ),
        ("/proc/cmdline", "dynamicgpu.mode=vm", "normal boot entry"),
        (
            "/etc/modprobe.d/vfio.conf",
            "# x\noptions vfio-pci ids=10de:2d59",
            "by model",
        ),
        (
            "/etc/modprobe.d/gpu.conf",
            "blacklist nvidia",
            "stops Linux from using",
        ),
        (
            "/proc/sys/kernel/osrelease",
            "7.3.8-arch1-1",
            "restart the computer",
        ),
        ("/etc/os-release", "ID=debian", "Arch-based"),
        (SESSION, "meant for another computer", "incomplete"),
    ];
    for (path, text, why) in cases {
        let found = pc(machine().with(|m| {
            m.file(path, text);
        }))
        .problems();
        assert!(found.iter().any(|p| p.contains(why)), "{why}: {found:?}");
    }
    let found = pc(Machine::intel()
        .without_iommu()
        .intel_igpu("xe")
        .screen("0000:00:02.0", "eDP-1")
        .nvidia("0000:00:01.0", "01", 12))
    .problems();
    assert!(
        found.iter().any(|p| p.contains("intel_iommu=on")),
        "{found:?}"
    );
    assert!(found.iter().any(|p| p.contains("qt6-tools")), "{found:?}");
}

/// Diagnostic tools and VM packages are never problems; VM packages are named
/// from the shared list, only those that are missing.
#[test]
fn only_required_programs_are_problems() {
    let pc = pc(machine());
    let items = pc.check();
    // (The one problem left is the files `setup install` adds.)
    assert_eq!(pc.problems().len(), 1, "{:?}", pc.problems());
    for tool in ["pgrep", "fuser", "dmesg", "procps", "psmisc", "util-linux"] {
        assert!(items.iter().all(|i| !i.text.contains(tool)), "{tool}");
    }
    let vms: Vec<_> = items
        .iter()
        .filter(|i| i.text.contains("only for a VM"))
        .map(|i| (i.level, i.text.as_str()))
        .collect();
    assert_eq!(
        vms,
        [(
            Level::Note,
            "Not installed, needed only for a VM: libvirt, edk2-ovmf."
        )]
    );
    assert!(items
        .iter()
        .any(|i| i.text == "Every program DynamicGPU uses is installed."));
}

// ---------------------------------------------------------------- status

fn primary(s: &status::Status) -> &status::GpuStatus {
    s.gpus.iter().find(|g| g.role == Role::Primary).unwrap()
}

#[test]
fn status_follows_the_gpu_and_the_vm() {
    for machine in [
        machine(),
        Machine::amd()
            .amd_igpu()
            .screen("0000:c5:00.0", "eDP-1")
            .amd_card("0000:00:01.1", 1, 30),
        Machine::amd()
            .amd_igpu()
            .screen("0000:c5:00.0", "eDP-1")
            .arc_card("0000:00:01.1", 1, 30),
    ] {
        let mut sim = Sim::new(machine.fixture().clone());
        let root = SystemRoot::clone(dynamicgpu_core::shared::system::System::root(&sim));
        let state = sim.state.clone();
        let read = || status::read(&root, &state).unwrap();
        assert_eq!(primary(&read()).owner, Owner::Linux);
        assert!(!read().problem);

        assert_eq!(sim.run(ToVm).outcome, Outcome::Completed);
        assert_eq!(primary(&read()).owner, Owner::Vfio);
        assert!(!read().problem && read().last_log.is_some());

        let group = root.path(&format!("/sys/bus/pci/devices/{}/iommu_group", sim.gpu));
        let group = fs::read_link(group).unwrap();
        let group = format!("511:{}", group.file_name().unwrap().to_str().unwrap());
        sim.start_process(5000, "qemu-system-x86", &[&group]);
        assert_eq!(primary(&read()).owner, Owner::Vm);
        assert!(read().advice[0].contains("shut the VM down"));
        sim.end_process(5000);

        // A driver change behind DynamicGPU's back, as libvirt could do.
        let companion = sim.companions[0].clone();
        sim.lose_driver(&companion);
        let now = read();
        assert!(
            now.problem && primary(&now).owner == Owner::Mixed,
            "{now:?}"
        );
    }
}

#[test]
fn status_explains_every_bad_ending() {
    for (fault, why) in [(Fault::Hangs, "do not stop"), (Fault::Crash, "interrupted")] {
        let mut sim = reference_sim();
        sim.fault_at.insert(5, fault);
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| sim.run(ToVm)));
        let root = dynamicgpu_core::shared::system::System::root(&sim).clone();
        let now = status::read(&root, &sim.state).unwrap();
        assert!(now.problem && now.advice[0].contains(why), "{now:?}");
    }
    // Roles that cannot be read are a problem, not a crash.
    let sim = reference_sim();
    fs::write(RoleStore::new(&sim.state).path(), "{").unwrap();
    let root = dynamicgpu_core::shared::system::System::root(&sim).clone();
    assert!(status::read(&root, &sim.state).unwrap().problem);
}

#[test]
fn a_running_switch_is_visible_to_others() {
    let mut sim = reference_sim();
    let root = dynamicgpu_core::shared::system::System::root(&sim).clone();
    let store = dynamicgpu_core::shared::record::StateStore::new(&sim.state);
    let lock = store.lock().unwrap();
    assert!(status::read(&root, &sim.state).unwrap().switching_now);
    let report = sim.check(ToVm);
    assert!(report.reasons[0].contains("running right now"));
    assert_eq!(sim.run(ToVm).outcome, Outcome::Refused);
    drop(lock);
    assert_eq!(sim.check(ToVm).outcome, Outcome::Ready);
}
