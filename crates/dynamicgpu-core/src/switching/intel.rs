//! Move an Intel discrete GPU between Linux and VFIO.
//!
//! Written for `xe` and `i915` from the kernel source and public reports. It has
//! never run on real hardware. The reasons for each step and their sources are
//! in `docs/INTEL_SWITCHING.md`.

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

/// Arc Alchemist works with either driver. The GPU returns to the one it came from.
const DRIVERS: [&str; 2] = ["xe", "i915"];
/// Leaving can include the driver's own reset, which waits up to three seconds
/// in each of three stages. Starting loads several firmware images.
const GPU_WAIT: Wait = Wait {
    every: Duration::from_secs(1),
    limit: Duration::from_secs(60),
};
const DISPLAY_TRIES: u32 = 30;
/// Part of the firmware is loaded in the background after the driver has attached.
const SETTLE: Duration = Duration::from_secs(5);
const AUDIO_RETRY: Duration = Duration::from_secs(2);

/// The only reset used. A whole-link reset ("bus") is reported to crash the
/// computer with one Arc card.
const SAFE_RESET: &str = "flr";

/// Messages that mean a GPU is not healthy, in lower case.
const FATAL_MESSAGES: [&str; 15] = [
    "driver loading failed for device",
    "probe with driver xe failed",
    "probe with driver i915 failed",
    "device initialization failed",
    "device declared wedged",
    "declaring it wedged",
    "guc init failed",
    "load failed: status",
    "failed to reset chip",
    "flr-prepare wait for ready failed",
    "wait completion failed",
    "boot mode enabled",
    "failed to enable boot mode",
    "firmware flash required",
    "device inaccessible",
];

// ---------------------------------------------------------------- to the VM

/// Everything that must be true before the GPU leaves Linux. Changes nothing.
pub fn check_to_vm(run: &mut Run<'_>, devices: &DeviceGroup, host: &mut dyn HostGpu) -> Step {
    let root = run.system.root().clone();
    let gpu = &devices.gpu;
    let kernel_line = sysfs::read_optional(root.path("/proc/cmdline")).unwrap_or_default();
    if kernel_line.contains("dynamicgpu.mode=vm") {
        return refuse("This computer was started in VM mode, which keeps the GPU from Linux.");
    }
    if !DRIVERS.contains(&gpu.host_driver()) {
        return refuse(format!(
            "The GPU uses {}, not {}.",
            gpu.host_driver(),
            DRIVERS.join(" or ")
        ));
    }
    for device in devices.all() {
        expect_driver(&root, device, device.host_driver())?;
        if let Some(d) = forced_driver(&root, device).filter(|d| d != device.host_driver()) {
            return refuse(format!(
                "{} is reserved for the {d} driver.",
                device.address()
            ));
        }
        no_usb_devices(&root, device)?;
    }
    not_in_recovery_mode(&root, gpu)?;
    if read(&root, gpu, "sriov_numvfs").is_some_and(|n| n != "0") {
        return refuse("This GPU is split into virtual functions.");
    }

    host.check_startup(run.system)?;
    no_vm_running(run)?;
    expect_releasable(&root, devices)?;
    // Such a rule would also match an Intel host GPU and parts of the mainboard.
    no_claimed_ids(run, Vendor::Intel, None)?;
    host.check_audio(run.system)?;
    host.check_desktop(run.system)?;

    run.log(match can_reset(&root, gpu) {
        true => "Reset: the GPU can be reset on its own (flr).",
        false => "Reset: Linux offers no reset that can be trusted for this GPU.",
    });
    if read(&root, gpu, "device").is_some_and(|id| id.starts_with("0xe2")) {
        run.log(
            "Caution: one owner of this GPU generation reports errors on the Linux side after forcing a VM off. Shut Windows down normally.",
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
    for device in devices.all() {
        keep_awake(run, device)?;
    }
    for device in devices.all() {
        force_driver(run, device, VFIO)?;
    }
    run.passed("devices awake and reserved for VFIO");

    // The audio driver calls into the GPU driver, so it has to let go first.
    for device in devices.companions.iter().rev() {
        unbind(run, device, device.host_driver())?;
        host.check_audio(run.system)?;
    }
    run.passed("audio detached from Linux");
    host.check_desktop(run.system)?;

    // Like amdgpu, xe and i915 pull the GPU away from programs that have it open.
    expect_unused(&run.system.root().clone(), devices)?;
    unbind_within(run, gpu, gpu.host_driver(), GPU_WAIT)?;
    no_crash(run, mark)?;
    // The driver may have reset the GPU on its way out. Look before VFIO gets it.
    if !responds(run.system.root(), gpu) {
        return fail(format!(
            "{} has stopped responding after its driver let go.",
            gpu.address()
        ));
    }
    run.passed("GPU detached from Linux");

    // VFIO allows power saving as soon as it attaches, so it is switched off again.
    for device in devices.all() {
        bind(run, device, VFIO, BIND_WAIT)?;
        keep_awake(run, device)?;
    }
    run.passed("GPU and audio on VFIO");

    let root = run.system.root().clone();
    for device in devices.all() {
        expect_driver(&root, device, VFIO)?;
        if !responds(&root, device) {
            return fail(format!("{} has stopped responding.", device.address()));
        }
    }
    // GPU and audio are separate devices, normally in two groups. Both are needed.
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
    if !responds(&root, &devices.gpu) && !can_reset(&root, &devices.gpu) {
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
    // The driver also allows power saving as it starts. Stay awake until checked.
    keep_awake(run, gpu)?;
    check_gpu(run, devices, mark)?;
    run.passed("GPU back on Linux");

    // After the GPU: the audio driver refuses to start until the GPU driver is
    // ready, and may be a moment early.
    for device in &devices.companions {
        match bind(run, device, device.host_driver(), BIND_WAIT) {
            Err(Stop::Failed(why)) => {
                no_crash(run, mark)?;
                run.log(format!("{why} Trying once more."));
                run.system.pause(AUDIO_RETRY);
                // Linux keeps its own list of devices to retry, and may have won.
                let now = driver_of(run.system.root(), device.address());
                if now.as_deref() != Some(device.host_driver()) {
                    bind(run, device, device.host_driver(), BIND_WAIT)?;
                }
            }
            other => other?,
        }
    }
    run.passed("audio back on Linux");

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

/// Unlike `amdgpu`, these drivers do not reset a GPU that a VM left running.
fn start_gpu(run: &mut Run<'_>, gpu: &Moved, mark: &LogMark) -> Step {
    if !responds(run.system.root(), gpu) {
        run.log("The GPU is not responding.");
        reset(run, gpu)?;
    }
    let why = match bind(run, gpu, gpu.host_driver(), GPU_WAIT) {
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
    bind(run, gpu, gpu.host_driver(), GPU_WAIT)
}

fn reset(run: &mut Run<'_>, gpu: &Moved) -> Step {
    let address = gpu.address();
    if !can_reset(run.system.root(), gpu) {
        return fail(format!(
            "{address} did not start, and Linux offers no safe way to reset it. Shut the computer down fully to recover it."
        ));
    }
    run.log(format!("Resetting {address} ({SAFE_RESET})"));
    reset_detached(run, gpu)
}

fn check_gpu(run: &mut Run<'_>, devices: &DeviceGroup, mark: &LogMark) -> Step {
    let root = run.system.root().clone();
    let ready = |kind| root.path(&display_link(devices, kind)).exists();
    for _ in 0..DISPLAY_TRIES {
        not_in_recovery_mode(&root, &devices.gpu)?;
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
    run.system.pause(SETTLE);
    not_in_recovery_mode(&root, &devices.gpu)?;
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
    let gpu = &devices.gpu;
    if driver_of(&root, gpu.address()).as_deref() != Some(gpu.host_driver()) {
        // The GPU has left Linux: take the normal way back.
        no_vm_running(run)?;
        expect_unused(&root, devices)?;
        return to_host(run, devices, host, mark);
    }
    let result = reattach_audio(run, devices);
    stop_after_crash(run, mark, result)
}

/// The GPU never left, so only its audio device needs to return.
fn reattach_audio(run: &mut Run<'_>, devices: &DeviceGroup) -> Step {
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

fn can_reset(root: &SystemRoot, gpu: &Moved) -> bool {
    read(root, gpu, "reset_method").is_some_and(|m| m.split_whitespace().next() == Some(SAFE_RESET))
}

/// When the GPU's own firmware is damaged, `xe` still attaches and reports
/// success, but offers only a way to repair the firmware.
fn not_in_recovery_mode(root: &SystemRoot, gpu: &Moved) -> Step {
    if root
        .path(&file(gpu.address(), "survivability_mode"))
        .exists()
    {
        return fail(
            "The GPU is in firmware recovery mode. Its firmware has to be repaired; see the kernel log.",
        );
    }
    Ok(())
}

/// Look for trouble with any Intel GPU. An Intel host GPU logs under the same names.
fn no_fatal_messages(run: &mut Run<'_>, devices: &DeviceGroup, mark: &LogMark) -> Step {
    let text = log_since(run, mark)?;
    let bad = text.lines().find(|line| {
        let lower = line.to_lowercase();
        let ours = DRIVERS.iter().any(|d| lower.contains(&format!(": {d} ")))
            || devices.all().any(|d| lower.contains(d.address()));
        ours && FATAL_MESSAGES.iter().any(|m| lower.contains(m))
    });
    match bad {
        Some(line) => fail(format!("The kernel reported a GPU error: {line}")),
        None => Ok(()),
    }
}
