//! Installation, removal and status on simulated computers.

mod common;

use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::PathBuf;

use common::sim::*;
use common::{Machine, Replay, AUDIO};
use dynamicgpu_core::assistant::{Assistant, Helper, Shown};
use dynamicgpu_core::discovery::SystemRoot;
use dynamicgpu_core::hardware::{discover, Gpu, Inventory};
use dynamicgpu_core::readiness::{self, Verdict};
use dynamicgpu_core::roles::{suggest, RoleStore, Roles, SavedRoles, Suggestion};
use dynamicgpu_core::setup::{self, Account, Item, Level, Pending};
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
                "timeout",
                "udevadm",
                "plasmashell",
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
                "pw-reserve",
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
fn setup_is_offered_once_and_only_where_nothing_is_set_up() {
    let offered = |pc: &Pc| {
        let inventory = discover(&pc.root).unwrap();
        let roles = roles(&inventory);
        match setup::pending(&pc.root, roles, &pc.account, &pc.state) {
            Pending::Install(files) => Some(files.len()),
            Pending::Update(_) => panic!("nothing is out of date"),
            _ => None,
        }
    };
    let fresh = pc(machine());
    assert_eq!(offered(&fresh), Some(2));
    assert!(fresh.text(RULE).is_none(), "an offer writes nothing");
    fresh.install().unwrap();
    assert_eq!(offered(&fresh), None);

    // Somebody else's file, or root's own desktop, is not DynamicGPU's to change.
    let taken = pc(machine().with(|m| {
        m.file(SESSION, "mine");
    }));
    assert_eq!(offered(&taken), None);
    let mut root = pc(machine());
    root.account.uid = 0;
    assert_eq!(offered(&root), None);
}

#[test]
fn a_session_from_before_the_setup_is_noticed() {
    let mut machine = machine().process(1, "systemd", &[], "");
    machine = machine.with(|m| {
        m.file("/dev/dri/host-card", "226:0");
    });
    let inventory = discover(&Replay::new(machine.fixture()).root()).unwrap();
    let card = roles(&inventory).primary.display.card.clone().unwrap();
    let node = machine.fixture().files[&format!("/dev/dri/{card}")].clone();
    let old = pc(machine.process(50, "Xwayland", &[&node], ""));
    assert!(setup::tie_desktop(&old.root).contains("setup install"));
    old.install().unwrap();
    assert!(
        old.problems()[0].contains("Log out and back in"),
        "{:?}",
        old.problems()
    );
    assert!(setup::tie_desktop(&old.root).contains("started without them"));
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

// ---------------------------------------------------------------- updates

fn pending(pc: &Pc) -> Pending {
    let inventory = discover(&pc.root).unwrap();
    setup::pending(&pc.root, roles(&inventory), &pc.account, &pc.state)
}

fn put(pc: &Pc, path: &str, text: &str) {
    let path = pc.root.path(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// Make an installed file look as if an older version had written it.
fn age(pc: &Pc, path: &str) {
    let record = pc.state.join("setup.json");
    let mut json: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&record).unwrap()).unwrap();
    for f in json["files"].as_array_mut().unwrap() {
        if f["path"] == path {
            f["text"] = "from an older version".into();
        }
    }
    fs::write(&record, json.to_string()).unwrap();
    put(pc, path, "from an older version");
}

#[test]
fn an_upgrade_replaces_only_dynamicgpus_own_files() {
    let pc = pc(machine());
    let before = pc.tree();
    pc.install().unwrap();
    let current = pc.text(SESSION).unwrap();
    assert_eq!(pending(&pc), Pending::Nothing);

    age(&pc, SESSION);
    assert!(matches!(pending(&pc), Pending::Update(_)));
    assert!(pc.problems()[0].contains("Choose 3 in the menu"));
    assert_eq!(pc.install().unwrap(), [RULE, SESSION]);
    assert_eq!(pc.text(SESSION).unwrap(), current);

    // An edited file is the user's now, also while another one is out of date.
    age(&pc, RULE);
    put(&pc, SESSION, "edited");
    assert!(pc.install().unwrap_err().contains("changed after"));
    assert_eq!(pc.text(SESSION).unwrap(), "edited");
    assert_eq!(pc.text(RULE).unwrap(), "from an older version");

    // After an update, removal still leaves nothing behind.
    put(&pc, SESSION, &current);
    pc.install().unwrap();
    setup::remove(&pc.root, &pc.state).unwrap();
    let lock = pc.state.join("lock");
    let left: Vec<_> = (pc.tree().into_iter())
        .filter(|p| !before.contains(p) && !lock.starts_with(p))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn libvirt_installed_later_is_an_update() {
    let pc = pc(machine());
    pc.install().unwrap();
    put(&pc, "/usr/bin/virsh", "");
    put(&pc, "/usr/bin/dynamicgpu", "");
    assert!(matches!(pending(&pc), Pending::Update(f) if f.len() == 3));

    // If the new file cannot be written, the old ones are put back.
    put(&pc, "/etc/libvirt/hooks", "a file");
    let why = pc.install().unwrap_err();
    assert!(why.contains("previous files were put back"), "{why}");
    assert!(pc.text(RULE).is_some() && pc.text(SESSION).is_some());
    fs::remove_file(pc.root.path("/etc/libvirt/hooks")).unwrap();

    assert_eq!(pc.install().unwrap(), [RULE, SESSION, GUARD]);
    assert_eq!(pending(&pc), Pending::Nothing);
}

#[test]
fn another_accounts_settings_are_not_taken_over() {
    let mut pc = pc(machine());
    pc.install().unwrap();
    pc.account.home = "/home/other".into();
    assert!(pc.install().unwrap_err().contains("another account"));
    assert!(pc.text(SESSION).is_some());
}

// ---------------------------------------------------------------- active, not only installed

/// /proc/stat of a computer that started this many seconds ago.
fn booted(seconds: u64) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    format!("cpu 1 2 3\nbtime {}\n", now.unwrap().as_secs() - seconds)
}

/// A process with an owner, a start time and an environment.
fn process(pc: &Pc, pid: u32, name: &str, uid: u32, started: u64, environment: &str) {
    let dir = format!("/proc/{pid}");
    put(pc, &format!("{dir}/comm"), name);
    put(
        pc,
        &format!("{dir}/status"),
        &format!("Uid:\t{uid}\t{uid}\t{uid}\t{uid}\n"),
    );
    let stat = format!("{pid} ({name}) S 1 1 1 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 {started} 0 0");
    put(pc, &format!("{dir}/stat"), &stat);
    put(pc, &format!("{dir}/environ"), environment);
    put(pc, &format!("{dir}/maps"), "");
    put(pc, &format!("{dir}/fd/0"), "/dev/null");
}

#[test]
fn a_libvirt_that_does_not_know_the_check_is_a_problem() {
    let pc = pc(machine());
    put(&pc, "/usr/bin/virsh", "");
    put(&pc, "/usr/bin/dynamicgpu", "");
    pc.install().unwrap();
    put(&pc, "/dev/dri/host-card", "226:0");
    put(&pc, "/proc/stat", &booted(1000));

    for (name, unit) in [
        ("libvirtd", "libvirtd.service"),
        ("virtqemud", "virtqemud.service"),
    ] {
        // Started 990 seconds before the file was written.
        process(&pc, 900, name, 0, 1000, "");
        assert_eq!(setup::libvirt_unaware(&pc.root), Some(unit));
        assert!(pc.problems()[0].contains(unit), "{:?}", pc.problems());
        // Started after it.
        process(&pc, 900, name, 0, 100_500, "");
        assert_eq!(setup::libvirt_unaware(&pc.root), None);
        assert_eq!(pc.problems(), [""; 0]);
    }
    // Started on demand later: it will read the hooks then.
    fs::remove_dir_all(pc.root.path("/proc/900")).unwrap();
    assert_eq!(setup::libvirt_unaware(&pc.root), None);
}

#[test]
fn installed_settings_count_only_when_the_session_uses_them() {
    let pc = pc(machine());
    pc.install().unwrap();
    let uid = pc.account.uid;
    let active = "LANG=C\0KWIN_DRM_DEVICES=/dev/dri/host-card\0";

    put(&pc, "/dev/dri/host-card", "226:1");
    assert!(pc.problems()[0].contains("names another GPU"));
    put(&pc, "/dev/dri/host-card", "226:0");
    // Nobody is logged in: not a problem, but not confirmed either.
    let notes = |pc: &Pc| {
        pc.check()
            .iter()
            .any(|i| i.level == Level::Note && i.text.contains("no Plasma session"))
    };
    assert!(pc.problems().is_empty() && notes(&pc));

    process(&pc, 60, "plasmashell", uid, 5, "LANG=C\0");
    process(&pc, 61, "wireplumber", uid, 5, "");
    assert!(
        pc.problems()[0].contains("Log out and back in"),
        "{:?}",
        pc.problems()
    );
    process(&pc, 60, "plasmashell", uid, 5, active);
    assert!(
        pc.problems().is_empty() && !notes(&pc),
        "{:?}",
        pc.problems()
    );

    // Sound has to be served by PipeWire's session manager.
    fs::remove_dir_all(pc.root.path("/proc/61")).unwrap();
    assert!(pc.problems()[0].contains("WirePlumber is not running"));
    process(&pc, 61, "pulseaudio", uid, 5, "");
    assert!(pc.problems()[0].contains("install pipewire-pulse"));
}

#[test]
fn missing_graphics_drivers_name_their_package() {
    let pc = pc(machine());
    fs::remove_file(pc.root.path("/usr/share/vulkan/icd.d/intel_icd.json")).unwrap();
    let vulkan = |i: &Item| i.level == Level::Note && i.text.contains("package vulkan-intel");
    assert!(pc.check().iter().any(vulkan));
    fs::remove_file(pc.root.path("/usr/share/glvnd/egl_vendor.d/50_mesa.json")).unwrap();
    assert!(pc.problems()[0].contains("package mesa"));
    assert!(matches!(pending(&pc), Pending::Cannot(why) if why.contains("package mesa")));
}

#[test]
fn the_desktop_user_is_found_without_sudo() {
    let pc = pc(machine());
    assert_eq!(Account::desktop_uid(&pc.root), None);
    process(&pc, 60, "plasmashell", 1000, 5, "");
    assert_eq!(Account::desktop_uid(&pc.root), Some(1000));
    // Two desktops: nobody is guessed.
    process(&pc, 61, "plasmashell", 1001, 5, "");
    assert_eq!(Account::desktop_uid(&pc.root), None);
    let found = Account::parse("ann:x:1000:985:Ann:/home/ann:/bin/zsh\n").unwrap();
    assert_eq!(
        (found.uid, found.gid, found.home.as_str()),
        (1000, 985, "/home/ann")
    );
    assert_eq!(Account::parse("broken"), None);
}

// ---------------------------------------------------------------- the guided setup

struct Pretend<'a> {
    pc: &'a Pc,
    root: bool,
    account: bool,
    restarted: Vec<String>,
}

impl Helper for Pretend<'_> {
    fn account(&self) -> Option<Account> {
        self.account.then(|| self.pc.account.clone())
    }
    fn cannot_write(&self) -> Option<String> {
        (!self.root).then(|| "this needs root.".into())
    }
    fn name_host_gpu(&mut self, _: &Gpu) -> Result<(), String> {
        put(self.pc, "/dev/dri/host-card", "226:0");
        Ok(())
    }
    fn restart_service(&mut self, unit: &str) -> Result<(), String> {
        self.restarted.push(unit.into());
        process(self.pc, 900, "libvirtd", 0, 100_500, "");
        Ok(())
    }
    fn reach_programs(&mut self, account: &Account, primary: &Gpu) -> Result<(), String> {
        self.restarted
            .push(format!("{} {}", account.name, primary.address()));
        Ok(())
    }
}

fn pretend(pc: &Pc) -> Pretend<'_> {
    Pretend {
        pc,
        root: true,
        account: true,
        restarted: Vec::new(),
    }
}

/// `first` runs it as part of the first launch.
fn guide(helper: &mut Pretend<'_>, input: &str, first: bool) -> (bool, String) {
    let (shown, done, out) = guided(helper, input, first);
    (done || shown != Shown::Nothing, out)
}

/// How the first launch ended, or whether `run` did everything, and the text.
fn guided(helper: &mut Pretend<'_>, input: &str, first: bool) -> (Shown, bool, String) {
    let pc = helper.pc;
    let mut out = Vec::new();
    let mut assistant = Assistant {
        root: &pc.root,
        state_dir: &pc.state,
        helper,
        input: &mut input.as_bytes(),
        out: &mut out,
    };
    let (shown, done) = match first {
        true => (assistant.first_launch().unwrap(), false),
        false => (Shown::Nothing, assistant.run().unwrap()),
    };
    (shown, done, String::from_utf8(out).unwrap())
}

fn confirm_roles(pc: &Pc) {
    let inventory = discover(&pc.root).unwrap();
    let saved = SavedRoles::confirmed(roles(&inventory), "2026-12-24".into());
    fs::create_dir_all(&pc.state).unwrap();
    RoleStore::new(&pc.state).save(&saved).unwrap();
}

/// From a fresh installation to a computer that only needs one new login.
#[test]
fn a_fresh_computer_is_set_up_by_answering_yes() {
    let pc = pc(machine());
    put(&pc, "/usr/bin/virsh", "");
    put(&pc, "/usr/bin/dynamicgpu", "");
    put(&pc, "/proc/stat", &booted(1000));
    process(&pc, 900, "libvirtd", 0, 1, "");
    process(&pc, 60, "plasmashell", pc.account.uid, 5, "LANG=C\0");
    process(&pc, 61, "wireplumber", pc.account.uid, 5, "");
    let ready = |pc: &Pc| {
        let account = Some(&pc.account);
        let now = readiness::read(&pc.root, &pc.state, &usable_registry(), account).unwrap();
        now.verdict
    };

    // Without confirmed roles nothing is offered.
    let mut helper = pretend(&pc);
    assert_eq!(guide(&mut helper, "yes\n", true), (false, String::new()));
    assert!(guide(&mut helper, "yes\n", false)
        .1
        .contains("confirm the GPU roles first"));
    confirm_roles(&pc);
    assert_eq!(ready(&pc), Verdict::Blocked);

    // Every change has its own question, and "no" is respected.
    let before = pc.tree();
    for answer in ["no\n", "\n", "", "YES\n"] {
        let (_, out) = guide(&mut helper, answer, true);
        assert!(
            out.contains(RULE) && out.contains(SESSION) && out.contains(GUARD),
            "{out}"
        );
        assert!(out.contains("Nothing was written."), "{out}");
    }
    assert_eq!(pc.tree(), before);

    let (_, out) = guide(&mut helper, "yes\nno\n", true);
    assert!(
        out.contains("Written.") && out.contains("libvirt was not restarted"),
        "{out}"
    );
    assert!(helper.restarted.is_empty());
    // Asked again, and only about what is left.
    let (shown, _, out) = guided(&mut helper, "yes\n", true);
    // The user hears why, when and what next, and need not open the menu.
    assert_eq!(shown, Shown::OnlyNeeds(setup::Renewal::LogOut));
    for part in ["ONE STEP LEFT: log out", "Why: ", "When: ", "Then: "] {
        assert!(out.contains(part), "{part} {out}");
    }
    assert!(
        out.contains("settings are in place") && !out.contains("it writes"),
        "{out}"
    );
    assert_eq!(helper.restarted, ["libvirtd.service"]);
    // Installed, but the old session is still running: not ready.
    assert!(!out.contains("Setup is complete"), "{out}");
    assert_eq!(ready(&pc), Verdict::Blocked);

    process(
        &pc,
        60,
        "plasmashell",
        pc.account.uid,
        9,
        "KWIN_DRM_DEVICES=/dev/dri/host-card\0",
    );
    assert_eq!(ready(&pc), Verdict::Unverified);
    assert_eq!(guide(&mut helper, "", true), (false, String::new()));
    let (done, out) = guide(&mut helper, "", false);
    assert!(
        done && out.contains("nothing else needs setting up"),
        "{out}"
    );
}

#[test]
fn the_guided_setup_explains_what_it_cannot_do() {
    let pc = pc(machine());
    confirm_roles(&pc);
    let before = pc.tree();
    let mut nobody = pretend(&pc);
    nobody.account = false;
    assert!(guide(&mut nobody, "yes\n", false)
        .1
        .contains("whose desktop"));
    let mut user = pretend(&pc);
    user.root = false;
    let (done, out) = guide(&mut user, "yes\n", false);
    assert!(
        !done && out.contains("needs root") && !out.contains("Type"),
        "{out}"
    );
    assert_eq!(guide(&mut user, "yes\n", true), (false, String::new()));
    assert_eq!(pc.tree(), before);

    // libvirt is never restarted under a running VM.
    put(&pc, "/usr/bin/virsh", "");
    put(&pc, "/usr/bin/dynamicgpu", "");
    put(&pc, "/proc/stat", &booted(1000));
    process(&pc, 900, "libvirtd", 0, 1, "");
    process(&pc, 901, "qemu-system-x86", 0, 1, "");
    let mut root = pretend(&pc);
    let (done, out) = guide(&mut root, "yes\nyes\n", false);
    assert!(!done && out.contains("A VM is running"), "{out}");
    assert!(root.restarted.is_empty());
}

/// A computer with nothing but the base system: every gap is a named problem.
#[test]
fn a_bare_system_is_blocked_and_every_gap_is_named() {
    let bare = pc(Machine::intel()
        .intel_igpu("xe")
        .screen("0000:00:02.0", "eDP-1")
        .nvidia("0000:00:01.0", "01", 12)
        .with(|m| {
            m.file("/etc/os-release", "ID=arch");
        }));
    let result = readiness::read(
        &bare.root,
        &bare.state,
        &usable_registry(),
        Some(&bare.account),
    )
    .unwrap();
    assert_eq!(result.verdict, Verdict::Blocked);
    for r in
        dynamicgpu_core::requirements::requirements(Some(dynamicgpu_core::hardware::Vendor::Nvidia))
    {
        use dynamicgpu_core::requirements::Need;
        let named = result.items.iter().any(|i| {
            i.level == Level::Problem && i.text.contains(&format!("{} is missing", r.name))
        });
        let required = matches!(r.need, Need::Install | Need::Manual(_));
        assert_eq!(named, required, "{}", r.name);
    }
}

#[test]
fn a_restart_is_explained_and_other_problems_come_first() {
    let pc = pc(machine());
    confirm_roles(&pc);
    struct NoUdev<'a>(Pretend<'a>);
    impl Helper for NoUdev<'_> {
        fn account(&self) -> Option<Account> {
            self.0.account()
        }
        fn cannot_write(&self) -> Option<String> {
            None
        }
        fn name_host_gpu(&mut self, _: &Gpu) -> Result<(), String> {
            Err("no udev".into())
        }
        fn restart_service(&mut self, _: &str) -> Result<(), String> {
            unreachable!()
        }
        fn reach_programs(&mut self, _: &Account, _: &Gpu) -> Result<(), String> {
            unreachable!()
        }
    }
    let run = |input: &str| {
        let mut out = Vec::new();
        let shown = Assistant {
            root: &pc.root,
            state_dir: &pc.state,
            helper: &mut NoUdev(pretend(&pc)),
            input: &mut input.as_bytes(),
            out: &mut out,
        }
        .first_launch()
        .unwrap();
        (shown, String::from_utf8(out).unwrap())
    };
    // Something the user has to do: named, with the restart after it.
    fs::remove_file(pc.root.path("/usr/bin/timeout")).unwrap();
    let (shown, out) = run("yes\n");
    assert_eq!(shown, Shown::Something);
    let (first, last) = (
        out.find("timeout is missing"),
        out.find("After that, restart"),
    );
    assert!(first.is_some() && first < last, "{out}");
    let blocked = |pc: &Pc| {
        readiness::read(&pc.root, &pc.state, &usable_registry(), Some(&pc.account)).unwrap()
    };
    assert_eq!(blocked(&pc).only_needs(), None);

    put(&pc, "/usr/bin/timeout", "");
    setup::remove(&pc.root, &pc.state).unwrap();
    let (shown, out) = run("yes\n");
    assert_eq!(shown, Shown::OnlyNeeds(setup::Renewal::Restart));
    assert!(
        out.contains("ONE STEP LEFT: restart the computer once"),
        "{out}"
    );
    let now = blocked(&pc);
    assert_eq!(now.verdict, Verdict::Blocked);
    assert_eq!(now.only_needs(), Some(setup::Renewal::Restart));
    // The next launch does not ask again.
    assert_eq!(run("").0, Shown::Nothing);
}

/// No settings are offered for a GPU DynamicGPU does not support yet, but
/// somebody who wants to help testing can still ask for them.
#[test]
fn unsupported_vendors_are_not_set_up_by_themselves() {
    use dynamicgpu_core::selection::{select, Registry};
    use dynamicgpu_core::welcome;
    let say = |pc: &Pc| {
        let inventory = discover(&pc.root).unwrap();
        let saved = RoleStore::new(&pc.state).load().unwrap();
        let mut out = Vec::new();
        let selection = select(&inventory, saved.as_ref(), &Registry::current());
        welcome::compatibility(&mut out, &selection).unwrap();
        String::from_utf8(out).unwrap()
    };
    let amd = pc(Machine::intel()
        .intel_igpu("i915")
        .screen("0000:00:02.0", "eDP-1")
        .amd_card("0000:00:01.0", 1, 30)
        .with(|m| {
            m.file("/etc/os-release", "ID=arch");
            m.file("/usr/share/glvnd/egl_vendor.d/50_mesa.json", "{}");
        }));
    confirm_roles(&amd);
    let (shown, _, out) = guided(&mut pretend(&amd), "yes\n", true);
    assert_eq!((shown, out.as_str()), (Shown::Nothing, ""));
    assert!(say(&amd).starts_with("NOT SUPPORTED YET"), "{}", say(&amd));
    let read = |pc: &Pc| {
        readiness::read(&pc.root, &pc.state, &usable_registry(), Some(&pc.account)).unwrap()
    };
    assert_ne!(read(&amd).verdict, Verdict::Ready);
    assert!(guide(&mut pretend(&amd), "yes\n", false)
        .1
        .contains("Written."));

    let nvidia = pc(machine());
    assert!(say(&nvidia).contains("not settled yet"));
    confirm_roles(&nvidia);
    let text = say(&nvidia);
    assert!(text.starts_with("Supported, but not verified"), "{text}");
}

// ---------------------------------------------------------------- programs

const APPS: &str = "/etc/dynamicgpu";
const APPS_RULE: &str = "/etc/udev/rules.d/99-dynamicgpu-apps.rules";
const APPS_UNIT: &str = "/home/tester/.config/systemd/user/app-.service.d/50-dynamicgpu-apps.conf";
const APPS_LINK: &str = "/run/dynamicgpu/apps.env";

fn with_nvidia_files() -> Machine {
    machine().with(|m| {
        m.file("/usr/share/glvnd/egl_vendor.d/10_nvidia.json", "");
        m.file("/usr/share/vulkan/icd.d/nvidia_icd.json", "");
    })
}

#[test]
fn programs_get_the_primary_gpu_and_the_desktop_does_not() {
    let pc = pc(with_nvidia_files());
    let written = pc.install().unwrap();
    assert_eq!(written[..3], [RULE, SESSION, APPS_UNIT]);
    assert_eq!(written.last().unwrap(), APPS_RULE);

    // The desktop's own settings are as strict as before.
    let session = pc.text(SESSION).unwrap();
    assert!(!session.contains("nvidia") && session.contains("KWIN_DRM_DEVICES"));

    let primary = pc.text(&format!("{APPS}/primary.env")).unwrap();
    assert!(primary.contains("10_nvidia.json:/usr/share/glvnd/egl_vendor.d/50_mesa.json"));
    assert!(primary.contains("nvidia_icd.json:/usr/share/vulkan/icd.d/intel_icd.json"));
    assert!(primary.contains("__GLX_VENDOR_LIBRARY_NAME=nvidia"));
    let host = pc.text(&format!("{APPS}/host.env")).unwrap();
    assert!(!host.contains("nvidia") && host.contains("__GLX_VENDOR_LIBRARY_NAME=mesa"));
    // Login programs and the switch's own windows must not block a switch.
    for name in [
        "autostart",
        "app/dynamicgpu",
        "app/io.github.wessobesso.Veyron",
        "app/brave-browser",
    ] {
        assert_eq!(pc.text(&format!("{APPS}/{name}.env")).unwrap(), host);
    }
    assert!(pc.text(APPS_RULE).unwrap().contains("/0000:01:00.0/drm/"));

    let own = fs::metadata("/proc/self").unwrap();
    let unit = fs::metadata(pc.root.path(APPS_UNIT)).unwrap();
    assert_eq!(unit.uid(), own.uid());

    put(&pc, APPS_LINK, "");
    setup::remove(&pc.root, &pc.state).unwrap();
    assert!(!pc.root.path(APPS_LINK).exists());
    for path in [APPS, APPS_RULE, "/home/tester/.config/systemd"] {
        assert!(!pc.root.path(path).exists(), "{path}");
    }
}

#[test]
fn the_check_says_which_gpu_programs_get() {
    let pc = pc(with_nvidia_files());
    pc.install().unwrap();
    let says = |text: &str| pc.check().iter().any(|i| i.text.contains(text));
    assert!(says("after the next restart"));
    let link = pc.root.path(APPS_LINK);
    fs::create_dir_all(link.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(format!("{APPS}/primary.env"), &link).unwrap();
    assert!(says("use the primary GPU."));
    fs::remove_file(&link).unwrap();
    std::os::unix::fs::symlink(format!("{APPS}/host.env"), &link).unwrap();
    assert!(says("use the host GPU until"));
}

#[test]
fn an_older_installation_is_offered_the_settings_for_programs() {
    let pc = pc(machine());
    pc.install().unwrap();
    put(&pc, "/usr/share/glvnd/egl_vendor.d/10_nvidia.json", "");
    put(&pc, "/usr/share/vulkan/icd.d/nvidia_icd.json", "");
    let inventory = discover(&pc.root).unwrap();
    RoleStore::new(&pc.state)
        .save(&SavedRoles::confirmed(roles(&inventory), "now".into()))
        .unwrap();
    let mut helper = pretend(&pc);
    // Never by itself, only to somebody who asks for the setup.
    assert_eq!(guide(&mut helper, "yes\n", true).1, "");
    assert!(pc.text(APPS_UNIT).is_none());
    let (_, out) = guide(&mut helper, "no\n", false);
    assert!(out.contains("Switching is set up.") && pc.text(APPS_UNIT).is_none());
    let (_, out) = guide(&mut helper, "yes\n", false);
    assert!(out.contains("Programs you open from now on"), "{out}");
    assert_eq!(helper.restarted, ["tester 0000:01:00.0"]);
    assert!(pc.text(APPS_UNIT).is_some());
}
