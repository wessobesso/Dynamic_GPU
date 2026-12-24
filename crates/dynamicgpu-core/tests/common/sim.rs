//! A simulated computer that reacts to a switch the way Linux is expected to.
//!
//! For NVIDIA, the expectations come from the logs of the verified scripts. For
//! AMD and Intel, they come from the kernel source and public reports only. A switch that
//! passes here has proven its logic, not the behaviour of a driver or GPU.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::time::Duration;

use dynamicgpu_core::capture::Fixture;
use dynamicgpu_core::discovery::SystemRoot;
use dynamicgpu_core::hardware::{Inventory, Relation, Vendor};
use dynamicgpu_core::roles::{choose, suggest, RoleStore, Roles, SavedRoles, Suggestion};
use dynamicgpu_core::selection::Registry;
use dynamicgpu_core::shared::system::{Query, Reply, System, Wait, Written};
use dynamicgpu_core::switching::{switch, Direction, Report, Request};

use super::{inventory, Machine, Replay};

pub const KWIN: u32 = 1002;
pub const XWAYLAND: u32 = 1139;
const PLASMA: u32 = 1200;
const WIREPLUMBER: u32 = 1300;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    /// The kernel returns an error and changes nothing.
    Refused,
    /// The kernel returns an error, but the change happened.
    ErrorAfterChange,
    /// The kernel reports success, but nothing changed.
    Ignored,
    /// The write never returns.
    Hangs,
    /// DynamicGPU itself dies before the write.
    Crash,
}

type Event = Box<dyn FnOnce(&mut Sim)>;

pub struct Sim {
    /// Kept only so the directory outlives the simulation.
    _replay: Replay,
    root: SystemRoot,
    fixture: Fixture,
    pub gpu: String,
    pub companions: Vec<String>,
    pub host: String,
    original: BTreeMap<String, (String, String)>,
    allowed: BTreeSet<String>,
    pub state: PathBuf,

    /// Every change requested, in order: writes, and programs that affect drivers.
    pub ops: Vec<String>,
    pub limits: BTreeMap<String, Duration>,
    /// Every program run, including plain questions.
    pub asked: Vec<String>,
    pub hung: bool,

    /// Fault for the n-th change, counted from zero.
    pub fault_at: BTreeMap<usize, Fault>,
    /// Fault for every change with this name.
    pub fault_on: BTreeMap<String, Fault>,
    /// Make the n-th program fail, counted from zero.
    pub fail_question: Option<usize>,
    /// Something else that happens just after a named change.
    pub after: BTreeMap<String, Event>,

    pub kernel_log: Vec<String>,
    pub replies: BTreeMap<String, Result<Reply, String>>,
    pub sink: String,
    pub kwin_card: String,
    pub kwin_started_with: String,
    pub render_vendor: String,
    pub renderer: String,
    pub running_vm: Option<String>,
    /// Seconds before the display device appears after the GPU driver attaches.
    pub display_delay: u32,
    display_due: Option<u32>,

    /// A sleep request was accepted and is on its way.
    pub falling_asleep: bool,
    /// The sleep service was started without asking logind.
    pub sleep_service: &'static str,

    /// Driver services that run, by unit, each with a process that has the GPU open.
    pub services: BTreeMap<String, u32>,
    /// `systemctl stop` or `start` of these fails.
    pub stubborn_service: bool,
    /// WirePlumber opens the GPU's audio whenever it is on its Linux driver.
    pub watches_sound: bool,
    /// WirePlumber ignores a reservation.
    pub stubborn_sound: bool,
    /// Reservations in force.
    pub reserved: BTreeSet<u32>,

    vendor: Vendor,
    /// AMD and Intel: how often the GPU has been started, which changes its card number.
    starts: u32,
    /// AMD and Intel: a reset brings a dead GPU back.
    pub reset_works: bool,
    /// AMD and Intel: programs whose GPU was pulled away while they were using it.
    pub cut_off: Vec<String>,
    /// AMD and Intel: the GPU reports a fault this many seconds after starting.
    pub self_test_fails_in: Option<u32>,
    self_test_due: Option<u32>,
    /// Intel: the GPU's firmware is damaged, so its driver starts without a display.
    pub broken_firmware: bool,
    /// Intel: how often the audio driver still says "not yet".
    pub audio_not_ready: u32,
}

/// The reference computer.
pub fn reference_sim() -> Sim {
    Sim::new(super::reference())
}

/// An Intel computer with an NVIDIA GPU made of the given extra functions.
pub fn custom(bus: &str, functions: &[(u32, &str)]) -> Sim {
    let port = "0000:00:1c.4";
    let gpu = format!("0000:{bus}:00.0");
    let mut m = Machine::intel()
        .intel_igpu("xe")
        .screen("0000:00:02.0", "HDMI-A-2")
        .bridge(&[port], 0x8086, 70)
        .function(&[port, &gpu], (0x10de, 0x2684), super::VGA, "nvidia", 33)
        .function(
            &["0000:00:1f.3"],
            (0x8086, 0x7a50),
            super::AUDIO,
            "snd_hda_intel",
            9,
        );
    for (i, (class, driver)) in functions.iter().enumerate() {
        let address = format!("0000:{bus}:00.{}", i + 1);
        m = m.function(&[port, &address], (0x10de, 0x22ba), *class, driver, 33);
    }
    Sim::new(m.fixture().clone())
}

impl Sim {
    pub fn new(mut fixture: Fixture) -> Self {
        let before = inventory(&fixture);
        let roles = settle(&before);
        let (host, primary) = (roles.host, roles.primary);
        let (vendor, host_vendor) = (primary.vendor, host.vendor);
        let gpu = primary.address().to_string();
        let companions: Vec<String> = primary
            .related
            .iter()
            .filter(|d| matches!(d.relation, Relation::SameDevice | Relation::SameCard))
            .map(|d| d.address.clone())
            .collect();

        let mut file = |p: &str, t: &str| {
            fixture.files.insert(p.into(), t.into());
        };
        file("/proc/cmdline", "BOOT_IMAGE=/vmlinuz-linux rw quiet");
        file("/proc/sys/kernel/random/boot_id", "boot-1");
        file("/run/systemd/.keep", "");
        match before.cpu.vendor {
            Vendor::Amd => file("/sys/class/iommu/ivhd0/.keep", ""),
            _ => file("/sys/class/iommu/dmar0/.keep", ""),
        }
        if vendor == Vendor::Nvidia || host_vendor == Vendor::Nvidia {
            for (path, number) in [
                ("/dev/nvidia0", "195:0"),
                ("/dev/nvidiactl", "195:255"),
                ("/dev/nvidia-modeset", "195:254"),
            ] {
                file(path, number);
            }
            let address = match vendor {
                Vendor::Nvidia => gpu.as_str(),
                _ => host.address(),
            };
            file(
                &format!("/proc/driver/nvidia/gpus/{address}/information"),
                "Model: \t\t NVIDIA Test GPU\nVideo BIOS: \t 98.06.2a.40.bc\nDevice Minor: \t 0\n",
            );
        }
        if vendor == Vendor::Amd || host_vendor == Vendor::Amd {
            file("/dev/kfd", "234:0");
        }
        let host_card = host.display.card.clone().unwrap();
        let host_render = host.display.render_node.clone().unwrap();
        let host_numbers = [
            before_number(&fixture, &format!("/dev/dri/{host_card}")),
            before_number(&fixture, &host_render),
        ];

        let mut link = |p: String, t: String| {
            fixture.links.insert(p, t);
        };
        link(
            "/dev/dri/intel-card".into(),
            format!("/dev/dri/{host_card}"),
        );
        link("/dev/dri/intel-render".into(), host_render.clone());
        let card = primary.display.card.clone().unwrap();
        let render = primary.display.render_node.clone().unwrap();
        link(
            format!("/dev/dri/by-path/pci-{gpu}-card"),
            format!("/dev/dri/{card}"),
        );
        link(format!("/dev/dri/by-path/pci-{gpu}-render"), render);

        let mut original = BTreeMap::new();
        let drivers = std::iter::once((gpu.clone(), primary.pci.driver.clone())).chain(
            primary
                .related
                .iter()
                .filter(|d| matches!(d.relation, Relation::SameDevice | Relation::SameCard))
                .map(|d| (d.address.clone(), d.driver.clone())),
        );
        for (i, (address, driver)) in drivers.enumerate() {
            let driver = driver.unwrap();
            let dir = fixture.links[&format!("/sys/bus/pci/devices/{address}")].clone();
            // One "auto" and one "on", so restoring the wrong device's value shows.
            let power = if i % 2 == 0 { "auto" } else { "on" };
            fixture
                .files
                .insert(format!("{dir}/power/control"), power.into());
            fixture
                .files
                .insert(format!("{dir}/driver_override"), "(null)".into());
            fixture
                .files
                .insert(format!("{dir}/config"), "live config space".into());
            if driver == "amdgpu" {
                fixture
                    .files
                    .insert(format!("{dir}/mem_info_vram_total"), "17163091968".into());
            }
            if driver == "snd_hda_intel" {
                fixture
                    .files
                    .insert(format!("{dir}/sound/card0/controlC0/dev"), "116:2".into());
            }
            original.insert(address, (driver, power.to_string()));
        }

        let processes = [
            (1, 0, "systemd", vec![]),
            (KWIN, 1000, "kwin_wayland", host_numbers.to_vec()),
            (XWAYLAND, 1000, "Xwayland", vec![host_numbers[1].clone()]),
            (PLASMA, 1000, "plasmashell", vec![host_numbers[1].clone()]),
        ];
        for (pid, uid, name, open) in processes {
            for (name, text) in process_files(pid, uid, name, &open) {
                fixture.files.insert(name, text);
            }
        }

        let replay = Replay::new(&fixture);
        let root = replay.root();
        let state = root.path("/var/lib/dynamicgpu");
        let after = dynamicgpu_core::hardware::discover(&root).unwrap();
        let roles = settle(&after);
        RoleStore::new(&state)
            .save(&SavedRoles::confirmed(roles, "2026-12-20".into()))
            .unwrap();
        let allowed = original.keys().cloned().collect();
        let sound = after_sound(&fixture, &companions);
        Self {
            root,
            _replay: replay,
            gpu,
            companions,
            host: roles.host.address().into(),
            original,
            allowed,
            state,
            ops: Vec::new(),
            limits: BTreeMap::new(),
            asked: Vec::new(),
            hung: false,
            fault_at: BTreeMap::new(),
            fault_on: BTreeMap::new(),
            fail_question: None,
            after: BTreeMap::new(),
            kernel_log: vec!["kernel: Linux version 7.3.9-arch1-1".into()],
            replies: BTreeMap::new(),
            sink: format!("alsa_output.pci-{}.analog-stereo", sound.replace(':', "_")),
            kwin_card: "/dev/dri/intel-card".into(),
            kwin_started_with: "/dev/dri/intel-card".into(),
            render_vendor: match host_vendor {
                Vendor::Nvidia => "NVIDIA Corporation".into(),
                other => other.to_string(),
            },
            renderer: match host_vendor {
                Vendor::Amd => "AMD Radeon Graphics (radeonsi, test, ACO, DRM 3.64)".into(),
                Vendor::Nvidia => "NVIDIA Test GPU/PCIe/SSE2".into(),
                _ => "Mesa Intel(R) Graphics (ARL)".into(),
            },
            running_vm: None,
            display_delay: 1,
            display_due: None,
            falling_asleep: false,
            sleep_service: "inactive",
            services: BTreeMap::new(),
            stubborn_service: false,
            watches_sound: false,
            stubborn_sound: false,
            reserved: BTreeSet::new(),
            vendor,
            starts: 0,
            reset_works: true,
            cut_off: Vec::new(),
            self_test_fails_in: None,
            self_test_due: None,
            broken_firmware: false,
            audio_not_ready: 0,
            fixture,
        }
    }

    // ------------------------------------------------------------ running

    pub fn run(&mut self, direction: Direction) -> Report {
        self.request(direction, true, false)
    }

    pub fn check(&mut self, direction: Direction) -> Report {
        self.request(direction, true, true)
    }

    pub fn request(&mut self, direction: Direction, trial: bool, check_only: bool) -> Report {
        let state = self.state.clone();
        let registry = usable_registry();
        let request = Request {
            direction,
            registry: &registry,
            state_dir: &state,
            trial,
            check_only,
            echo: false,
            authorized_gpu: None,
        };
        switch(self, &request)
    }

    /// Where DynamicGPU keeps its roles, record and lock on this computer.
    pub fn state_dir(&self) -> &Path {
        &self.state
    }

    pub fn saved_position(&self) -> Option<String> {
        let text = fs::read_to_string(self.state.join("switch.json")).ok()?;
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        Some(value["position"].as_str().unwrap().to_string())
    }

    // ------------------------------------------------------------ looking

    pub fn driver(&self, address: &str) -> Option<String> {
        let link = self.device(address).join("driver");
        Some(fs::read_link(link).ok()?.file_name()?.to_str()?.to_string())
    }

    pub fn value(&self, address: &str, name: &str) -> String {
        fs::read_to_string(self.device(address).join(name))
            .unwrap()
            .trim()
            .to_string()
    }

    pub fn functions(&self) -> Vec<String> {
        self.original.keys().cloned().collect()
    }

    /// Problems with the claim "everything is back on Linux", read straight from
    /// the simulated kernel and not through DynamicGPU's own verifier.
    pub fn not_on_host(&self) -> Vec<String> {
        let mut wrong = self.desktop_damage();
        for (address, (driver, power)) in &self.original {
            let now = self.driver(address);
            if now.as_deref() != Some(driver) {
                wrong.push(format!("{address} driver {now:?}"));
            }
            let now = self.value(address, "power/control");
            if now != *power {
                wrong.push(format!("{address} power {now}"));
            }
            let now = self.value(address, "driver_override");
            if now != "(null)" && now != *driver {
                wrong.push(format!("{address} override {now}"));
            }
        }
        if !self.display_present() {
            wrong.push("no display device".into());
        }
        wrong
    }

    pub fn not_on_vfio(&self) -> Vec<String> {
        let mut wrong = self.desktop_damage();
        for address in self.original.keys() {
            if self.driver(address).as_deref() != Some("vfio-pci") {
                wrong.push(format!("{address} driver {:?}", self.driver(address)));
            }
        }
        if self.display_present() {
            wrong.push("display device still present".into());
        }
        wrong
    }

    /// The host GPU and desktop must look the same as at the start.
    pub fn desktop_damage(&self) -> Vec<String> {
        let mut wrong = Vec::new();
        let dir = &self.fixture.links[&format!("/sys/bus/pci/devices/{}", self.host)];
        for (path, text) in &self.fixture.files {
            let watched = path.starts_with(&format!("{dir}/"))
                || path.starts_with(&format!("/proc/{KWIN}/"))
                || path.starts_with(&format!("/proc/{XWAYLAND}/"));
            if watched && fs::read_to_string(self.root.path(path)).ok().as_ref() != Some(text) {
                wrong.push(format!("{path} changed"));
            }
        }
        if self.driver(&self.host).as_deref() != Some(self.driver_in_fixture(&self.host)) {
            wrong.push("host GPU driver changed".into());
        }
        wrong
    }

    fn driver_in_fixture(&self, address: &str) -> &str {
        let dir = &self.fixture.links[&format!("/sys/bus/pci/devices/{address}")];
        self.fixture.links[&format!("{dir}/driver")]
            .rsplit('/')
            .next()
            .unwrap()
    }

    fn display_present(&self) -> bool {
        self.root
            .path(&format!("/dev/dri/by-path/pci-{}-card", self.gpu))
            .exists()
    }

    fn device(&self, address: &str) -> PathBuf {
        self.root.path(&format!("/sys/bus/pci/devices/{address}"))
    }

    // ------------------------------------------------------------ world events

    pub fn path(&self, path: &str) -> PathBuf {
        self.root.path(path)
    }

    pub fn put(&mut self, path: &str, text: &str) {
        let path = self.root.path(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    pub fn start_process(&mut self, pid: u32, name: &str, open: &[&str]) {
        let open: Vec<String> = open.iter().map(|s| s.to_string()).collect();
        for (path, text) in process_files(pid, 1000, name, &open) {
            self.put(&path, &text);
        }
    }

    /// A background service of the GPU driver, with the GPU open.
    pub fn start_service(&mut self, unit: &str, pid: u32) {
        let node = self.node_number("card");
        self.start_process(pid, unit.trim_end_matches(".service"), &["195:0", &node]);
        self.put(
            &format!("/proc/{pid}/cgroup"),
            &format!("0::/system.slice/{unit}"),
        );
        self.services.insert(unit.into(), pid);
    }

    /// WirePlumber, as on every Plasma desktop.
    pub fn start_wireplumber(&mut self) {
        self.watches_sound = true;
        self.update_wireplumber();
    }

    /// What WirePlumber does when a card or a reservation comes or goes.
    fn update_wireplumber(&mut self) {
        if !self.watches_sound {
            return;
        }
        let card = self.companions.iter().any(|c| {
            let control = self.device(c).join("sound/card0/controlC0/dev");
            control.exists()
        });
        let _ = fs::remove_dir_all(self.root.path(&format!("/proc/{WIREPLUMBER}")));
        match card && (self.reserved.is_empty() || self.stubborn_sound) {
            true => self.start_process(WIREPLUMBER, "wireplumber", &["116:2"]),
            false => self.start_process(WIREPLUMBER, "wireplumber", &[]),
        }
    }

    pub fn end_process(&mut self, pid: u32) {
        fs::remove_dir_all(self.root.path(&format!("/proc/{pid}"))).unwrap();
    }

    /// The device stops answering, as after a failed reset.
    pub fn kill_device(&mut self, address: &str) {
        fs::write(self.device(address).join("config"), [0xff; 64]).unwrap();
    }

    fn is_dead(&self, address: &str) -> bool {
        fs::read(self.device(address).join("config")).unwrap()[0] == 0xff
    }

    /// Detach a device outside DynamicGPU.
    pub fn lose_driver(&mut self, address: &str) {
        fs::remove_file(self.device(address).join("driver")).unwrap();
    }

    /// What logind and systemd-sleep decide: every settings file, by name, last wins.
    pub fn may_sleep(&self, way: &str) -> bool {
        let mut files = BTreeMap::new();
        for dir in ["/run/systemd/sleep.conf.d", "/etc/systemd/sleep.conf.d"] {
            for e in fs::read_dir(self.root.path(dir))
                .into_iter()
                .flatten()
                .flatten()
            {
                let name = e.file_name().into_string().unwrap();
                if name.ends_with(".conf") {
                    files.insert(name, fs::read_to_string(e.path()).unwrap());
                }
            }
        }
        let setting = |s: &str| {
            let all = files.values().flat_map(|t| t.lines());
            let last = all
                .filter_map(|l| l.strip_prefix(s)?.strip_prefix('='))
                .next_back();
            last != Some("no")
        };
        setting(way)
    }

    /// Any kind of sleep would be accepted now.
    pub fn may_sleep_somehow(&self) -> bool {
        let ways = [
            "AllowSuspend",
            "AllowHibernation",
            "AllowHybridSleep",
            "AllowSuspendThenHibernate",
        ];
        ways.iter().any(|w| self.may_sleep(w))
    }

    /// Everything a restart clears: /run, forced drivers and stuck writes.
    pub fn restart(&mut self) {
        self.put("/proc/sys/kernel/random/boot_id", "boot-2");
        let _ = fs::remove_dir_all(self.root.path("/run/systemd/sleep.conf.d"));
        for (address, (driver, power)) in self.original.clone() {
            self.put(
                &format!("/sys/bus/pci/devices/{address}/driver_override"),
                "(null)",
            );
            if self.driver(&address).as_deref() != Some(&driver) {
                let _ = fs::remove_file(self.device(&address).join("driver"));
                let directory = self.root.path(&format!("/sys/bus/pci/drivers/{driver}"));
                symlink(directory, self.device(&address).join("driver")).unwrap();
            }
            self.put(&power_of(&address), &power);
        }
        self.set_display(true);
        self.update_vfio_nodes();
        self.hung = false;
        self.fault_at.clear();
        self.fault_on.clear();
        self.ops.clear();
    }

    // ------------------------------------------------------------ kernel model

    fn detach(&mut self, driver: &str, address: &str) -> bool {
        if self.driver(address).as_deref() != Some(driver) {
            return false;
        }
        if matches!(driver, "amdgpu" | "xe" | "i915") {
            self.cut_off = self.gpu_users();
        }
        if matches!(driver, "xe" | "i915") {
            for c in self.companions.clone() {
                assert_ne!(
                    self.driver(&c).as_deref(),
                    Some("snd_hda_intel"),
                    "the audio driver still needs the GPU driver"
                );
            }
        }
        fs::remove_file(self.device(address).join("driver")).unwrap();
        match driver {
            "nvidia" => self.set_display(false),
            "amdgpu" | "xe" | "i915" => {
                self.set_display(false);
                let _ = fs::remove_file(self.device(address).join("mem_info_vram_total"));
                self.put(&power_of(address), "on");
            }
            "vfio-pci" => self.put(&power_of(address), "on"),
            "snd_hda_intel" => {
                let _ = fs::remove_dir_all(self.device(address).join("sound"));
            }
            _ => {}
        }
        self.update_vfio_nodes();
        true
    }

    fn attach(&mut self, driver: &str, address: &str) -> bool {
        let forced = self.value(address, "driver_override");
        let native = self.driver_in_fixture(address).to_string();
        let accepts = if forced == "(null)" {
            native == driver
        } else {
            forced == driver
        };
        let directory = self.root.path(&format!("/sys/bus/pci/drivers/{driver}"));
        if !accepts || self.driver(address).is_some() || !directory.is_dir() {
            return false;
        }
        assert!(
            !matches!(driver, "amdgpu" | "xe" | "i915") || !self.is_dead(address),
            "{driver} was started on a dead GPU, which can freeze the computer"
        );
        if driver == "snd_hda_intel" && self.vendor == Vendor::Intel {
            let gpu = self.gpu.clone();
            let ready = self.driver(&gpu).is_some_and(|d| d != "vfio-pci");
            if !ready || self.audio_not_ready > 0 {
                self.audio_not_ready = self.audio_not_ready.saturating_sub(1);
                return false;
            }
        }
        symlink(directory, self.device(address).join("driver")).unwrap();
        match driver {
            "amdgpu" => {
                self.starts += 1;
                self.kernel_log.push(format!(
                    "kernel: amdgpu 0000:00:00.0: amdgpu: GPU reset succeeded, {address} ring gfx uses VM inv eng 0"
                ));
                let memory = format!("/sys/bus/pci/devices/{address}/mem_info_vram_total");
                self.put(&memory, "17163091968");
                self.put(&power_of(address), "auto");
                self.self_test_due = self.self_test_fails_in;
                match self.display_delay {
                    0 => self.set_display(true),
                    n => self.display_due = Some(n),
                }
            }
            "xe" | "i915" => {
                self.starts += 1;
                self.kernel_log.push(format!(
                    "kernel: {driver} {address}: [drm] Using GuC firmware from bmg_guc_70.bin"
                ));
                self.put(&power_of(address), "auto");
                self.self_test_due = self.self_test_fails_in;
                if self.broken_firmware {
                    let path = format!("/sys/bus/pci/devices/{address}/survivability_mode");
                    self.put(&path, "Boot");
                    return true;
                }
                match self.display_delay {
                    0 => self.set_display(true),
                    n => self.display_due = Some(n),
                }
            }
            // The kernel turns power saving on for every device VFIO takes.
            "vfio-pci" => self.put(&power_of(address), "auto"),
            "nvidia" => {
                self.kernel_log
                    .push("kernel: NVRM: GPU ready NV_ERR_INVALID_DATA".into());
                match self.display_delay {
                    0 => self.set_display(true),
                    n => self.display_due = Some(n),
                }
            }
            "snd_hda_intel" => {
                let path = format!("/sys/bus/pci/devices/{address}/sound/card0/controlC0/dev");
                self.put(&path, "116:2");
            }
            _ => {}
        }
        self.update_vfio_nodes();
        true
    }

    /// Create or remove everything the GPU driver publishes for the GPU.
    fn set_display(&mut self, present: bool) {
        let dir = self.fixture.links[&format!("/sys/bus/pci/devices/{}", self.gpu)].clone();
        let drm = format!("{dir}/drm");
        let info = format!("/proc/driver/nvidia/gpus/{}", self.gpu);
        let nodes: Vec<String> = self
            .fixture
            .links
            .iter()
            .filter(|(p, t)| p.starts_with("/sys/class/drm/") && t.starts_with(&drm))
            .map(|(p, _)| format!("/dev/dri/{}", p.rsplit('/').next().unwrap()))
            .collect();
        let by_path = format!("/dev/dri/by-path/pci-{}-", self.gpu);
        let ours = |p: &str, t: &str| {
            p.starts_with(&drm) || p.starts_with(&by_path) || t.starts_with(&drm)
        };
        let files: Vec<(String, String)> = self
            .fixture
            .files
            .iter()
            .filter(|(p, _)| p.starts_with(&drm) || p.starts_with(&info) || nodes.contains(p))
            .map(|(p, t)| (p.clone(), t.clone()))
            .collect();
        let links: Vec<(String, String)> = self
            .fixture
            .links
            .iter()
            .filter(|(p, t)| ours(p, t))
            .map(|(p, t)| (p.clone(), t.clone()))
            .collect();
        // amdgpu and xe get new card numbers each time, because old ones may be in use.
        let starts = match self.vendor {
            Vendor::Amd | Vendor::Intel => self.starts,
            _ => 0,
        };
        let names: Vec<String> = nodes
            .iter()
            .filter_map(|n| n.strip_prefix("/dev/dri/"))
            .filter(|n| !n.contains('-'))
            .map(String::from)
            .collect();
        let renumber = |text: &str, shift: u32| {
            names.iter().fold(text.to_string(), |text, name| {
                let digits = name.trim_start_matches(|c: char| c.is_alphabetic());
                let number: u32 = digits.parse().unwrap();
                let stem = name.strip_suffix(digits).unwrap();
                let text = text.replace(name.as_str(), &format!("{stem}{}", number + shift));
                if text == format!("226:{number}") {
                    format!("226:{}", number + shift)
                } else {
                    text
                }
            })
        };
        let shift = 10 * starts;
        let files = files
            .into_iter()
            .map(|(p, t)| (renumber(&p, shift), renumber(&t, shift)))
            .collect::<Vec<_>>();
        let links = links
            .into_iter()
            .map(|(p, t)| (renumber(&p, shift), renumber(&t, shift)))
            .collect::<Vec<_>>();
        if present {
            for (path, text) in files {
                self.put(&path, &text);
            }
            for (path, target) in links {
                let path = self.root.path(&path);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                let _ = fs::remove_file(&path);
                symlink(self.root.path(&target), path).unwrap();
            }
        } else {
            self.display_due = None;
            for (path, _) in links.into_iter().chain(files) {
                let _ = fs::remove_file(self.root.path(&path));
            }
            let _ = fs::remove_dir_all(self.root.path(&drm));
        }
    }

    fn update_vfio_nodes(&mut self) {
        let mut groups: BTreeMap<String, bool> = BTreeMap::new();
        for address in self.original.keys() {
            let group = fs::read_link(self.device(address).join("iommu_group")).unwrap();
            let group = group.file_name().unwrap().to_str().unwrap().to_string();
            *groups.entry(group).or_default() |=
                self.driver(address).as_deref() == Some("vfio-pci");
        }
        for (group, present) in groups {
            let path = format!("/dev/vfio/{group}");
            if present {
                self.put(&path, &format!("511:{group}"));
            } else {
                let _ = fs::remove_file(self.root.path(&path));
            }
        }
    }

    /// Programs using the GPU itself. Only the NVIDIA driver waits for them.
    fn gpu_users(&self) -> Vec<String> {
        let inventory = dynamicgpu_core::hardware::discover(&self.root).unwrap();
        let gpu = inventory.gpu(&self.gpu).unwrap();
        gpu.usage.users.iter().map(|u| u.name.clone()).collect()
    }

    /// Device number of the primary GPU's card or render node right now.
    pub fn node_number(&self, kind: &str) -> String {
        let path = format!("/dev/dri/by-path/pci-{}-{kind}", self.gpu);
        fs::read_to_string(self.root.path(&path)).unwrap()
    }

    /// A process that has the GPU open makes the NVIDIA driver wait for ever.
    fn gpu_open(&self) -> bool {
        let processes = fs::read_dir(self.root.path("/proc")).unwrap().flatten();
        processes
            .filter_map(|p| fs::read_dir(p.path().join("fd")).ok())
            .flatten()
            .flatten()
            .any(|fd| fs::read_to_string(fd.path()).is_ok_and(|n| n.starts_with("195:")))
    }

    /// The kernel waits until every open sound device is closed.
    fn sound_open(&self) -> bool {
        let processes = fs::read_dir(self.root.path("/proc")).unwrap().flatten();
        processes
            .filter_map(|p| fs::read_dir(p.path().join("fd")).ok())
            .flatten()
            .flatten()
            .any(|fd| fs::read_to_string(fd.path()).is_ok_and(|n| n == "116:2"))
    }

    fn next_fault(&mut self, name: &str) -> Option<Fault> {
        let index = self.ops.len();
        assert!(!self.hung, "{name}: something was changed after a hang");
        self.ops.push(name.into());
        self.fault_on
            .get(name)
            .or_else(|| self.fault_at.get(&index))
            .copied()
    }

    fn finish(&mut self, name: &str) {
        if let Some(event) = self.after.remove(name) {
            event(self);
        }
    }

    fn change(&mut self, path: &str, value: &str) -> bool {
        if let Some((driver, action)) = path
            .strip_prefix("/sys/bus/pci/drivers/")
            .and_then(|p| p.split_once('/'))
        {
            return match action {
                "unbind" => self.detach(driver, value),
                "bind" => self.attach(driver, value),
                _ => unreachable!(),
            };
        }
        if let Some(address) = path
            .strip_prefix("/sys/bus/pci/devices/")
            .and_then(|p| p.strip_suffix("/reset"))
        {
            assert_eq!(
                self.driver(address),
                None,
                "reset while a driver is attached"
            );
            if self.reset_works {
                fs::write(self.device(address).join("config"), "live config space").unwrap();
            }
            return true;
        }
        self.put(path, value);
        true
    }

    fn answer(&mut self, query: &Query) -> Result<Reply, String> {
        let args: Vec<&str> = query.args.iter().map(String::as_str).collect();
        if let Some(reply) = self.replies.get(&query.program) {
            return reply.clone();
        }
        let user = query.user.as_ref().map(|u| u.uid);
        match query.program.as_str() {
            "loginctl" if args[0] == "list-sessions" => {
                yes("2 1000 tester seat0 895 user tty2 no -\n3 1000 tester - 901 manager - no -\n")
            }
            "loginctl" if args.contains(&"Type") => yes("wayland\n"),
            "loginctl" if args[1] == "2" => {
                yes("Name=tester\nUser=1000\nSeat=seat0\nClass=user\nActive=yes\n")
            }
            "loginctl" => yes("Name=tester\nUser=1000\nSeat=\nClass=manager\nActive=yes\n"),
            "qdbus6" => {
                assert_eq!(user, Some(1000));
                yes(&format!(
                    "KWIN_DRM_DEVICES={}\nKWIN_RENDER_NODES=/dev/dri/intel-render\nOpenGL vendor string: {}\nOpenGL renderer string: {}\n",
                    self.kwin_card, self.render_vendor, self.renderer
                ))
            }
            "wayland-info" => {
                assert!(query.env.contains(&("WAYLAND_DISPLAY".into(), "wayland-7".into())));
                let card = self.root.resolve(&self.root.path(&self.kwin_card)).unwrap();
                yes(&format!("interface: 'wp_drm_lease_device_v1'\n\tpath: {}\n", card.display()))
            }
            "wpctl" => {
                assert_eq!(user, Some(1000));
                yes(&format!("id 40, type PipeWire:Interface:Node\n  * node.name = \"{}\"\n", self.sink))
            }
            "busctl" if args[0] == "get-property" => yes(&format!("b {}\n", self.falling_asleep)),
            "busctl" => {
                let way = match *args.last().unwrap() {
                    "CanSuspend" => "AllowSuspend",
                    "CanHibernate" => "AllowHibernation",
                    "CanHybridSleep" => "AllowHybridSleep",
                    "CanSuspendThenHibernate" => "AllowSuspendThenHibernate",
                    other => panic!("unexpected question {other}"),
                };
                yes(if self.may_sleep(way) { "s \"yes\"\n" } else { "s \"no\"\n" })
            }
            "systemctl" if args[0] != "show" => {
                let unit = args[1].to_string();
                self.ops.push(format!("systemctl {} {unit}", args[0]));
                assert_eq!(args.len(), 2);
                assert!(self.services.contains_key(&unit), "{unit} must not be touched");
                assert_eq!(
                    self.driver(&self.gpu).as_deref(),
                    Some("nvidia"),
                    "{unit} needs the GPU's driver"
                );
                if self.stubborn_service {
                    return failed("Job failed.");
                }
                let pid = self.services[&unit];
                match args[0] {
                    "stop" => self.end_process(pid),
                    "start" => self.start_service(&unit, pid),
                    other => panic!("unexpected {other}"),
                }
                yes("")
            }
            "systemctl" => yes(&format!("{}\n\ninactive\n\ninactive\n\nfailed\n", self.sleep_service)),
            "virsh" => yes(&format!("{}\n", self.running_vm.clone().unwrap_or_default())),
            "journalctl" if args.contains(&"-n0") => {
                yes(&format!("-- cursor: {}\n", self.kernel_log.len()))
            }
            "journalctl" if args.contains(&"-k") => {
                let from = args
                    .iter()
                    .find_map(|a| a.strip_prefix("--after-cursor="))
                    .map_or(0, |c| c.parse().unwrap());
                yes(&self.kernel_log[from..].join("\n"))
            }
            "journalctl" => yes(&format!(
                "Dec 18 10:01:00 pc kwin_wayland[{KWIN}]: KWIN environment variables: \"KWIN_DISABLE_VULKAN=1\" \"KWIN_DRM_DEVICES={}\"\n",
                self.kwin_started_with
            )),
            "modprobe" => {
                if args == ["vfio-pci"] {
                    self.put("/sys/bus/pci/drivers/vfio-pci/.keep", "");
                }
                yes("")
            }
            "nvidia-modprobe" => yes(""),
            "nvidia-smi" => {
                if self.driver(&self.gpu).as_deref() == Some("nvidia") && self.display_present() {
                    yes("GPU 0: NVIDIA Test GPU\n")
                } else {
                    Ok(Reply { ok: false, stdout: "No devices were found\n".into(), stderr: String::new() })
                }
            }
            other => panic!("unexpected program {other}"),
        }
    }
}

impl System for Sim {
    fn root(&self) -> &SystemRoot {
        &self.root
    }

    fn write(&mut self, path: &str, value: &str, wait: Wait) -> Written {
        // The safety rules, checked on every single write.
        let name = if let Some(rest) = path.strip_prefix("/sys/bus/pci/drivers/") {
            let (driver, action) = rest.split_once('/').unwrap();
            assert!(
                matches!(action, "bind" | "unbind"),
                "unexpected write to {path}"
            );
            assert!(
                self.allowed.contains(value),
                "{path}: {value} must not be touched"
            );
            format!("{action} {value} {driver}")
        } else {
            let rest = path
                .strip_prefix("/sys/bus/pci/devices/")
                .expect("a PCI path");
            let (address, name) = rest.split_once('/').unwrap();
            assert!(
                matches!(name, "driver_override" | "power/control")
                    || (name == "reset" && self.vendor != Vendor::Nvidia),
                "unexpected write to {path}"
            );
            assert!(
                self.allowed.contains(address),
                "{address} must not be touched"
            );
            format!("{name} {address} {value}")
        };
        assert!(
            !self.may_sleep_somehow(),
            "{name}: the computer could sleep now"
        );
        self.limits.insert(name.clone(), wait.limit);
        let mut fault = self.next_fault(&name);
        if name.starts_with("unbind") && name.ends_with(" nvidia") && self.gpu_open() {
            fault = Some(Fault::Hangs);
        }
        if name.starts_with("unbind") && name.ends_with(" snd_hda_intel") && self.sound_open() {
            fault = Some(Fault::Hangs);
        }
        let result = match fault {
            None if self.change(path, value) => Written::Done,
            None => Written::Failed("No such device".into()),
            Some(Fault::Refused) => Written::Failed("Input/output error".into()),
            Some(Fault::ErrorAfterChange) => {
                self.change(path, value);
                Written::Failed("Input/output error".into())
            }
            Some(Fault::Ignored) => Written::Done,
            Some(Fault::Hangs) => {
                self.hung = true;
                Written::Hung
            }
            Some(Fault::Crash) => panic!("simulated crash"),
        };
        self.update_wireplumber();
        self.finish(&name);
        result
    }

    fn run(&mut self, query: &Query) -> Result<Reply, String> {
        let name = format!("{} {}", query.program, query.args.join(" "));
        let index = self.asked.len();
        self.asked.push(name.clone());
        if matches!(query.program.as_str(), "modprobe" | "nvidia-modprobe") {
            self.ops.push(name.clone());
            assert!(!self.hung, "{name}: run after a hang");
        }
        if self.fail_question == Some(index) {
            return Err("simulated failure".into());
        }
        let reply = self.answer(query);
        self.finish(&name);
        reply
    }

    fn start(&mut self, query: &Query) -> Result<u32, String> {
        let name = format!("{} {}", query.program, query.args.join(" "));
        self.asked.push(name.clone());
        assert_eq!(query.program, "timeout", "it must end by itself");
        assert!(name.contains("pw-reserve -r -n Audio0 "), "{name}");
        assert_eq!(query.user.as_ref().map(|u| u.uid), Some(1000));
        if self.fail_question == Some(self.asked.len() - 1) {
            return Err("simulated failure".into());
        }
        let id = 9000 + self.asked.len() as u32;
        self.reserved.insert(id);
        self.update_wireplumber();
        Ok(id)
    }

    fn end(&mut self, id: u32) {
        assert!(self.reserved.remove(&id), "{id} was not started");
        self.update_wireplumber();
    }

    fn pause(&mut self, time: Duration) {
        if let Some(left) = self.self_test_due {
            let left = left.saturating_sub(time.as_secs() as u32);
            self.self_test_due = Some(left).filter(|n| *n > 0);
            if left == 0 {
                let line = match self.vendor {
                    Vendor::Intel => format!(
                        "kernel: xe {}: [drm] CRITICAL: Device declared wedged!",
                        self.gpu
                    ),
                    _ => format!("kernel: amdgpu {}: ib ring test failed (-110).", self.gpu),
                };
                self.kernel_log.push(line);
            }
        }
        if let Some(left) = self.display_due {
            self.display_due = Some(left - 1).filter(|n| *n > 0);
            if left == 1 {
                self.set_display(true);
            }
        }
    }
}

fn power_of(address: &str) -> String {
    format!("/sys/bus/pci/devices/{address}/power/control")
}

/// The current registry, with the simulated parts switched on.
pub fn usable_registry() -> Registry {
    Registry::current()
}

pub fn failed(text: &str) -> Result<Reply, String> {
    Ok(Reply {
        ok: false,
        stdout: String::new(),
        stderr: text.into(),
    })
}

pub fn yes(text: &str) -> Result<Reply, String> {
    Ok(Reply {
        ok: true,
        stdout: text.into(),
        stderr: String::new(),
    })
}

fn process_files(pid: u32, uid: u32, name: &str, open: &[String]) -> Vec<(String, String)> {
    let dir = format!("/proc/{pid}");
    let mut files = vec![
        (format!("{dir}/comm"), name.to_string()),
        (
            format!("{dir}/status"),
            format!("Name:\t{name}\nUid:\t{uid}\t{uid}\t{uid}\t{uid}\n"),
        ),
        (
            format!("{dir}/stat"),
            format!(
                "{pid} ({name}) S 1 1 1 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 {} 0 0",
                pid * 10
            ),
        ),
        (
            format!("{dir}/environ"),
            "LANG=C\0WAYLAND_DISPLAY=wayland-7\0".into(),
        ),
        (format!("{dir}/maps"), String::new()),
        (format!("{dir}/fd/0"), "/dev/null".into()),
    ];
    for (i, number) in open.iter().enumerate() {
        files.push((format!("{dir}/fd/{}", i + 3), number.clone()));
    }
    files
}

/// The suggested roles or, where DynamicGPU has to ask, the obvious answer.
fn settle(inventory: &Inventory) -> Roles<'_> {
    if let Suggestion::Suggested { roles, .. } = suggest(inventory) {
        return roles;
    }
    let [a, b] = inventory.gpus.as_slice() else {
        panic!("not two GPUs")
    };
    let (host, primary) = match a.display.active().is_empty() {
        true => (b, a),
        false => (a, b),
    };
    choose(inventory, host.address(), primary.address()).unwrap()
}

fn before_number(fixture: &Fixture, path: &str) -> String {
    fixture.files[path].clone()
}

/// An audio device that does not belong to the moving GPU.
fn after_sound(fixture: &Fixture, companions: &[String]) -> String {
    fixture
        .links
        .iter()
        .filter_map(|(p, t)| {
            let address = p.strip_suffix("/driver")?.rsplit('/').next()?;
            (t.ends_with("/snd_hda_intel") && !companions.iter().any(|c| c == address))
                .then(|| address.to_string())
        })
        .next()
        .expect("host sound device")
}
