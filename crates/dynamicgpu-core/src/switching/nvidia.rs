//! Move an NVIDIA GPU between Linux and VFIO.
//!
//! A port of `reports/r0/_run_nvidia_to_vfio_once.sh` and
//! `_run_vfio_to_nvidia_once.sh`, with the stricter final checks of
//! `_run_nvidia_vfio_cycle_once.sh`. The order of every change comes from those
//! scripts. Differences are listed in `docs/NVIDIA_SWITCHING.md`.

use std::time::Duration;

use crate::discovery::sysfs;
use crate::hardware::{self, Vendor};
use crate::host::HostGpu;
use crate::shared::checks::{
    display_link, expect_driver, expect_releasable, expect_unused, log_since, mark_log,
    no_claimed_ids, no_crash, no_usb_devices, no_vm_running, stop_after_crash, LogMark,
};
use crate::shared::device::{
    bind, driver_of, fail, file, force_driver, force_host_driver, forced_driver, keep_awake,
    refuse, restore_power, unbind, DeviceGroup, Step, Stop, BIND_WAIT, VFIO,
};
use crate::shared::record::Run;
use crate::shared::system::{Query, Wait};

const DRIVER: &str = "nvidia";
/// The NVIDIA driver starts the GPU while attaching, which takes longer.
const START_WAIT: Wait = Wait {
    every: Duration::from_secs(1),
    limit: Duration::from_secs(30),
};
const DISPLAY_TRIES: u32 = 30;
/// Kernel messages that mean the GPU did not come back properly.
const FATAL_MESSAGES: [&str; 2] = ["wpr2", "rminitadapter"];

// ---------------------------------------------------------------- to the VM

/// Everything that must be true before the GPU leaves Linux. Changes nothing.
pub fn check_to_vm(run: &mut Run<'_>, devices: &DeviceGroup, host: &mut dyn HostGpu) -> Step {
    let root = run.system.root().clone();
    let kernel_line = sysfs::read_optional(root.path("/proc/cmdline")).unwrap_or_default();
    if kernel_line.contains("dynamicgpu.mode=vm") {
        return refuse("This computer was started in VM mode, which keeps the GPU from Linux.");
    }
    host.check_startup(run.system)?;
    if devices.gpu.host_driver() != DRIVER {
        return refuse(format!(
            "The GPU uses {}, not {DRIVER}.",
            devices.gpu.host_driver()
        ));
    }
    for device in devices.all() {
        expect_driver(&root, device, device.host_driver())?;
        no_usb_devices(&root, device)?;
    }
    no_vm_running(run)?;
    expect_releasable(&root, devices)?;
    host.check_audio(run.system)?;
    for device in devices.all() {
        match forced_driver(&root, device) {
            Some(d) if d != device.host_driver() => {
                return refuse(format!(
                    "{} is reserved for the {d} driver.",
                    device.address()
                ));
            }
            _ => {}
        }
    }
    no_claimed_ids(run, Vendor::Nvidia, None)?;
    host.check_desktop(run.system)?;
    // VFIO resets the GPU when a VM opens and leaves it. Listed is not proven.
    let resets = sysfs::read_optional(root.path(&file(devices.gpu.address(), "reset_method")));
    run.log(match resets.filter(|r| !r.is_empty()) {
        Some(methods) => format!("Reset: Linux offers {methods} for this GPU."),
        None => "Caution: Linux offers no reset for this GPU, so it may not come back from a VM in a clean state.".into(),
    });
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
    for device in devices.all() {
        force_driver(run, device, VFIO)?;
    }
    for device in devices.all() {
        keep_awake(run, device)?;
    }
    run.passed("devices reserved for VFIO");

    // Companions first: the audio function depends on the GPU.
    for device in &devices.companions {
        unbind(run, device, device.host_driver())?;
        host.check_audio(run.system)?;
        bind(run, device, VFIO, BIND_WAIT)?;
    }
    run.passed("companion functions on VFIO");
    host.check_desktop(run.system)?;

    // Something may have opened the GPU since the first check. Detaching a GPU
    // that is in use can block forever, so look once more.
    expect_unused(&run.system.root().clone(), devices)?;
    unbind(run, &devices.gpu, DRIVER)?;
    no_crash(run, mark)?;
    run.passed("GPU detached from Linux");
    bind(run, &devices.gpu, VFIO, BIND_WAIT)?;
    run.passed("GPU on VFIO");

    let root = run.system.root().clone();
    for device in devices.all() {
        expect_driver(&root, device, VFIO)?;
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
    for device in devices.all() {
        force_host_driver(run, device)?;
    }
    for device in devices.all() {
        // The scripts go on if this fails: the device still moves, only less surely awake.
        match keep_awake(run, device) {
            Err(Stop::Failed(why)) => run.log(format!("Warning: {why}")),
            other => other?,
        }
    }
    for device in devices.companions.iter().chain([&devices.gpu]) {
        // Only a rollback can find a device that is already detached.
        if driver_of(run.system.root(), device.address()).is_some() {
            unbind(run, device, VFIO)?;
        }
    }
    run.passed("devices detached from VFIO");
    attach_to_linux(run, devices, mark)?;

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
    nvidia_smi(run, &[])?;
    let root = run.system.root().clone();
    for kind in ["card", "render"] {
        if !root.path(&display_link(devices, kind)).exists() {
            return fail(format!("The GPU has no {kind} device."));
        }
    }
    no_fatal_messages(run, mark)
}

/// GPU first, then its companions, which need a running GPU.
fn attach_to_linux(run: &mut Run<'_>, devices: &DeviceGroup, mark: &LogMark) -> Step {
    let gpu = &devices.gpu;
    bind(run, gpu, DRIVER, START_WAIT)?;
    let link = display_link(devices, "card");
    for _ in 0..DISPLAY_TRIES {
        if run.system.root().path(&link).exists() {
            break;
        }
        run.system.pause(Duration::from_secs(1));
    }
    if !run.system.root().path(&link).exists() {
        return fail("The GPU's display device did not appear.");
    }
    // Creates device nodes if they are missing. Failure shows up in nvidia-smi.
    let info = hardware::nvidia_info(run.system.root(), gpu.address());
    let minor = info.get("Device Minor").map_or("0", String::as_str);
    let _ = run.system.run(&Query::new(
        "nvidia-modprobe",
        &[&format!("-c{minor}"), "-u"],
    ));
    nvidia_smi(run, &["-L"])?;
    run.passed("GPU back on Linux");

    for device in &devices.companions {
        match bind(run, device, device.host_driver(), BIND_WAIT) {
            Err(Stop::Failed(why)) => {
                no_crash(run, mark)?;
                run.log(format!("{why} Trying once more."));
                bind(run, device, device.host_driver(), BIND_WAIT)?;
            }
            // Never write again after a hang.
            other => other?,
        }
    }
    run.passed("companion functions back on Linux");
    Ok(())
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

/// The GPU never left, so only the companions need to return.
fn reattach_companions(run: &mut Run<'_>, devices: &DeviceGroup) -> Step {
    let root = run.system.root().clone();
    for device in &devices.companions {
        force_host_driver(run, device)?;
        if driver_of(&root, device.address()).as_deref() == Some(VFIO) {
            unbind(run, device, VFIO)?;
        }
        if driver_of(&root, device.address()).is_none() {
            bind(run, device, device.host_driver(), BIND_WAIT)?;
        }
        restore_power(run, device)?;
    }
    restore_power(run, &devices.gpu)?;
    force_host_driver(run, &devices.gpu)
}

// ---------------------------------------------------------------- checks

fn no_fatal_messages(run: &mut Run<'_>, mark: &LogMark) -> Step {
    let text = log_since(run, mark)?;
    let bad = text.lines().find(|line| {
        let line = line.to_lowercase();
        FATAL_MESSAGES.iter().any(|m| line.contains(m))
            || line
                .split_once("nvrm:")
                .is_some_and(|(_, rest)| rest.contains("xid"))
    });
    match bad {
        Some(line) => fail(format!("The NVIDIA driver reported an error: {line}")),
        None => Ok(()),
    }
}

fn nvidia_smi(run: &mut Run<'_>, args: &[&str]) -> Step {
    match run.system.run(&Query::new("nvidia-smi", args)) {
        Ok(reply) if reply.ok && !reply.stdout.trim().is_empty() => Ok(()),
        Ok(reply) => fail(format!(
            "nvidia-smi failed: {}{}",
            reply.stdout.trim(),
            reply.stderr.trim()
        )),
        Err(why) => fail(format!("nvidia-smi did not answer: {why}")),
    }
}
