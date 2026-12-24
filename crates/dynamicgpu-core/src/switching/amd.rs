//! Move an AMD GPU between Linux and VFIO.
//!
//! Written for `amdgpu` from the kernel source and public reports, not adapted
//! from the NVIDIA sequence. It has never run on real hardware. The reasons for
//! each step and their sources are in `docs/AMD_SWITCHING.md`.

use std::time::Duration;

use crate::discovery::{sysfs, SystemRoot};
use crate::hardware::Vendor;
use crate::host::HostGpu;
use crate::shared::checks::{
    display_link, expect_driver, expect_releasable, expect_unused, log_since, mark_log,
    no_claimed_ids, no_crash, no_usb_devices, no_vm_running, responds, stop_after_crash, LogMark,
};
use crate::shared::device::{
    bind, driver_of, fail, file, force_driver, force_host_driver, forced_driver, keep_awake,
    refuse, reset_detached, restore_power, unbind, unbind_within, DeviceGroup, Moved, Step, Stop,
    BIND_WAIT, VFIO,
};
use crate::shared::record::Run;
use crate::shared::system::Wait;

const DRIVER: &str = "amdgpu";
/// Starting can include a full GPU reset, loading firmware and three retries
/// five seconds apart.
const START_WAIT: Wait = Wait {
    every: Duration::from_secs(1),
    limit: Duration::from_secs(60),
};
const DISPLAY_TRIES: u32 = 30;
/// `amdgpu` tests its engines two seconds after it starts and only logs the result.
const SELF_TEST: Duration = Duration::from_secs(5);

/// Resets that act on this GPU alone and leave it able to start again.
/// "bus" and "pm" are reported to leave some AMD GPUs unusable.
const SAFE_RESETS: [&str; 2] = ["device_specific", "flr"];

/// Messages that mean a GPU is not healthy, in lower case.
const FATAL_MESSAGES: [&str; 9] = [
    "fatal error during gpu init",
    "probe with driver amdgpu failed",
    "asic reset on init failed",
    "asic reset failed",
    "hw_init of ip block",
    "gpu post error",
    "ib ring test failed",
    "lost from bus",
    "device inaccessible",
];

/// RX 9000 models, for which failed returns from a VM have been reported.
const RDNA4: [&str; 3] = ["0x7550", "0x7551", "0x7590"];

// ---------------------------------------------------------------- to the VM

/// Everything that must be true before the GPU leaves Linux. Changes nothing.
pub fn check_to_vm(run: &mut Run<'_>, devices: &DeviceGroup, host: &mut dyn HostGpu) -> Step {
    let root = run.system.root().clone();
    let gpu = &devices.gpu;
    let kernel_line = sysfs::read_optional(root.path("/proc/cmdline")).unwrap_or_default();
    if kernel_line.contains("dynamicgpu.mode=vm") {
        return refuse("This computer was started in VM mode, which keeps the GPU from Linux.");
    }
    if gpu.host_driver() != DRIVER {
        return refuse(format!("The GPU uses {}, not {DRIVER}.", gpu.host_driver()));
    }
    for device in devices.all() {
        expect_driver(&root, device, device.host_driver())?;
        match forced_driver(&root, device) {
            Some(d) if d != device.host_driver() => {
                return refuse(format!(
                    "{} is reserved for the {d} driver.",
                    device.address()
                ));
            }
            _ => {}
        }
        no_usb_devices(&root, device)?;
    }
    if root.path(&file(gpu.address(), "xgmi_hive_info")).exists() {
        return refuse("This GPU is linked to another GPU and cannot move alone.");
    }
    if read(&root, gpu, "sriov_numvfs").is_some_and(|n| n != "0") {
        return refuse("This GPU is split into virtual functions.");
    }

    host.check_startup(run.system)?;
    no_vm_running(run)?;
    expect_releasable(&root, devices)?;
    no_claimed_ids(run, Vendor::Amd, None)?;
    host.check_audio(run.system)?;
    host.check_desktop(run.system)?;

    run.log(match safe_reset(&root, gpu) {
        Some(method) => format!("Reset: the GPU can be reset on its own ({method})."),
        None => "Reset: only the whole card can be reset, by VFIO when a VM ends.".into(),
    });
    if read(&root, gpu, "device").is_some_and(|id| RDNA4.contains(&id.as_str())) {
        run.log(
            "Caution: some owners of this GPU generation report that it does not always come back after a VM.",
        );
    }
    run.log("All checks passed. Nothing has been changed yet.");
    Ok(())
}

/// Hand the GPU to VFIO. On any error, the caller decides whether to [`recover`].
pub fn to_vm(
    run: &mut Run<'_>,
    devices: &DeviceGroup,
    host: &mut dyn HostGpu,
    mark: &LogMark,
) -> Step {
    let result = hand_over(run, devices, host, mark);
    stop_after_crash(run, mark, result)
}

fn hand_over(
    run: &mut Run<'_>,
    devices: &DeviceGroup,
    host: &mut dyn HostGpu,
    mark: &LogMark,
) -> Step {
    let gpu = &devices.gpu;
    // Awake first. An idle AMD GPU may be powered off, and the audio and USB
    // functions take part in that decision.
    for device in devices.all() {
        keep_awake(run, device)?;
    }
    for device in devices.all() {
        force_driver(run, device, VFIO)?;
    }
    run.passed("devices awake and reserved for VFIO");

    // The other functions depend on the GPU, so they leave first, last one first.
    // Nothing goes to VFIO yet: until the GPU itself leaves, undoing this is easy.
    for device in devices.companions.iter().rev() {
        unbind(run, device, device.host_driver())?;
        host.check_audio(run.system)?;
    }
    run.passed("companion functions detached from Linux");
    host.check_desktop(run.system)?;

    // amdgpu does not wait for programs that have the GPU open. It pulls the
    // GPU away from them, so there must be none.
    expect_unused(&run.system.root().clone(), devices)?;
    // It can take as long as starting, because amdgpu stops every engine.
    unbind_within(run, gpu, DRIVER, START_WAIT)?;
    no_crash(run, mark)?;
    run.passed("GPU detached from Linux");

    // VFIO allows power saving as soon as it attaches. Some AMD GPUs do not wake
    // up from that, so it is switched off again each time.
    for device in devices.all() {
        bind(run, device, VFIO, BIND_WAIT)?;
        keep_awake(run, device)?;
    }
    run.passed("every function on VFIO");

    let root = run.system.root().clone();
    for device in devices.all() {
        expect_driver(&root, device, VFIO)?;
        if !responds(&root, device) {
            return fail(format!("{} has stopped responding.", device.address()));
        }
    }
    for group in &devices.iommu_groups {
        if !root.path(&format!("/dev/vfio/{group}")).exists() {
            return fail(format!("VFIO did not create /dev/vfio/{group}."));
        }
    }
    expect_unused(&root, devices)?;
    if root.path(&display_link(devices, "card")).exists() {
        return fail("The GPU still has a Linux display device.");
    }
    no_fatal_messages(run, devices, mark)?;
    host.check_audio(run.system)?;
    host.check_desktop(run.system)
}

// ---------------------------------------------------------------- back to Linux

/// Everything that must be true before taking the GPU back. Changes nothing.
pub fn check_to_host(
    run: &mut Run<'_>,
    devices: &DeviceGroup,
    host: &mut dyn HostGpu,
) -> Step<LogMark> {
    let root = run.system.root().clone();
    for device in devices.all() {
        expect_driver(&root, device, VFIO)?;
    }
    no_vm_running(run)?;
    expect_unused(&root, devices)?;
    // Starting amdgpu on a GPU that is gone can freeze the computer.
    if !responds(&root, &devices.gpu) && safe_reset(&root, &devices.gpu).is_none() {
        return refuse(
            "The GPU stopped responding after the VM. Linux keeps working without it. Shut the computer down fully to recover it.",
        );
    }
    host.check_desktop(run.system)?;
    host.check_audio(run.system)?;
    mark_log(run)
}

/// Return the GPU to Linux.
pub fn to_host(
    run: &mut Run<'_>,
    devices: &DeviceGroup,
    host: &mut dyn HostGpu,
    mark: &LogMark,
) -> Step {
    let result = take_back(run, devices, host, mark);
    stop_after_crash(run, mark, result)
}

fn take_back(
    run: &mut Run<'_>,
    devices: &DeviceGroup,
    host: &mut dyn HostGpu,
    mark: &LogMark,
) -> Step {
    let gpu = &devices.gpu;
    for device in devices.all() {
        force_host_driver(run, device)?;
    }
    for device in devices.companions.iter().rev().chain([gpu]) {
        // Only a rollback can find a device that is already detached.
        if driver_of(run.system.root(), device.address()).is_some() {
            unbind(run, device, VFIO)?;
        }
    }
    run.passed("devices detached from VFIO");

    start_gpu(run, gpu, mark)?;
    // amdgpu also allows power saving as it starts. Stay awake until it is checked.
    keep_awake(run, gpu)?;
    check_gpu(run, devices, mark)?;
    run.passed("GPU back on Linux");

    // After the GPU: amdgpu expects to be running when its audio driver starts.
    for device in &devices.companions {
        match bind(run, device, device.host_driver(), BIND_WAIT) {
            Err(Stop::Failed(why)) => {
                no_crash(run, mark)?;
                run.log(format!("{why} Trying once more."));
                bind(run, device, device.host_driver(), BIND_WAIT)?;
            }
            other => other?,
        }
    }
    run.passed("companion functions back on Linux");

    for device in devices.all() {
        restore_power(run, device)?;
        // The host driver stays forced, so VFIO cannot claim the device later.
        if forced_driver(run.system.root(), device).as_deref() != Some(device.host_driver()) {
            return fail(format!("{} lost its driver setting.", device.address()));
        }
    }
    run.passed("original settings restored");

    host.check_desktop(run.system)?;
    host.check_audio(run.system)?;
    no_fatal_messages(run, devices, mark)
}

/// Attach `amdgpu`, which resets the GPU itself if a VM left it running.
fn start_gpu(run: &mut Run<'_>, gpu: &Moved, mark: &LogMark) -> Step {
    if !responds(run.system.root(), gpu) {
        run.log("The GPU is not responding.");
        reset(run, gpu)?;
    }
    let why = match bind(run, gpu, DRIVER, START_WAIT) {
        Err(Stop::Failed(why)) => why,
        other => return other,
    };
    no_crash(run, mark)?;
    if driver_of(run.system.root(), gpu.address()).is_some() {
        return fail(why);
    }
    // One reset and one more try. Anything beyond that needs a person.
    run.log(why);
    reset(run, gpu)?;
    bind(run, gpu, DRIVER, START_WAIT)
}

/// Reset a detached GPU, but only by a method that cannot make it worse.
fn reset(run: &mut Run<'_>, gpu: &Moved) -> Step {
    let root = run.system.root().clone();
    let address = gpu.address();
    let Some(method) = safe_reset(&root, gpu) else {
        return fail(format!(
            "{address} did not start, and Linux offers no safe way to reset it. Shut the computer down fully to recover it."
        ));
    };
    run.log(format!("Resetting {address} ({method})"));
    reset_detached(run, gpu)
}

/// There is no separate tool to ask, so judge the GPU by what its driver reports.
fn check_gpu(run: &mut Run<'_>, devices: &DeviceGroup, mark: &LogMark) -> Step {
    let root = run.system.root().clone();
    let ready = |kind| root.path(&display_link(devices, kind)).exists();
    for _ in 0..DISPLAY_TRIES {
        if ready("card") && ready("render") {
            break;
        }
        run.system.pause(Duration::from_secs(1));
    }
    for kind in ["card", "render"] {
        if !ready(kind) {
            return fail(format!("The GPU's {kind} device did not appear."));
        }
    }
    run.system.pause(SELF_TEST);
    let memory = read(&root, &devices.gpu, "mem_info_vram_total").and_then(|v| v.parse().ok());
    if memory.unwrap_or(0u64) == 0 {
        return fail("The GPU started without its video memory.");
    }
    no_fatal_messages(run, devices, mark)
}

// ---------------------------------------------------------------- rollback

/// Undo a failed [`to_vm`]. Never call this after [`Stop::Hung`].
pub fn recover(
    run: &mut Run<'_>,
    devices: &DeviceGroup,
    host: &mut dyn HostGpu,
    mark: &LogMark,
) -> Step {
    let root = run.system.root().clone();
    if driver_of(&root, devices.gpu.address()).as_deref() != Some(DRIVER) {
        // The GPU has left Linux: take the normal way back.
        no_vm_running(run)?;
        expect_unused(&root, devices)?;
        return to_host(run, devices, host, mark);
    }
    let result = reattach_companions(run, devices);
    stop_after_crash(run, mark, result)
}

/// The GPU never left, so only the other functions need to return.
fn reattach_companions(run: &mut Run<'_>, devices: &DeviceGroup) -> Step {
    let root = run.system.root().clone();
    for device in devices.all() {
        force_host_driver(run, device)?;
    }
    for device in &devices.companions {
        if driver_of(&root, device.address()).is_none() {
            bind(run, device, device.host_driver(), BIND_WAIT)?;
        }
    }
    for device in devices.all() {
        restore_power(run, device)?;
    }
    Ok(())
}

// ---------------------------------------------------------------- checks

fn read(root: &SystemRoot, device: &Moved, name: &str) -> Option<String> {
    sysfs::read_optional(root.path(&file(device.address(), name)))
}

/// The method Linux would use, if it is one that can be trusted here.
fn safe_reset(root: &SystemRoot, gpu: &Moved) -> Option<String> {
    let methods = read(root, gpu, "reset_method")?;
    let first = methods.split_whitespace().next()?;
    SAFE_RESETS.contains(&first).then(|| first.to_string())
}

/// Look for trouble with any AMD GPU. With two, the host GPU matters even more.
fn no_fatal_messages(run: &mut Run<'_>, devices: &DeviceGroup, mark: &LogMark) -> Step {
    let text = log_since(run, mark)?;
    let bad = text.lines().find(|line| {
        let lower = line.to_lowercase();
        let ours = lower.contains(DRIVER) || devices.all().any(|d| lower.contains(d.address()));
        ours && FATAL_MESSAGES.iter().any(|m| lower.contains(m))
    });
    match bad {
        Some(line) => fail(format!("The kernel reported a GPU error: {line}")),
        None => Ok(()),
    }
}
