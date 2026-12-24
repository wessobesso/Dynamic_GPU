//! Checks that are the same for every primary GPU vendor.

use std::fs::File;
use std::io::Read;

use super::device::{driver_of, fail, file, refuse, DeviceGroup, Moved, Step, Stop};
use super::programs;
use super::record::Run;
use super::system::Query;
use crate::discovery::{sysfs, SystemRoot};
use crate::hardware::{self, Gpu, GpuUsage, GpuUser, Holder, Vendor};
use crate::setup::{tie_desktop, vm_is_running};

/// Messages that mean the kernel itself is damaged and nothing may be written.
const CRASH_MESSAGES: [&str; 5] = [
    "BUG: ",
    "kernel BUG at",
    "Oops",
    "general protection fault",
    "blocked for more than",
];

/// Where the kernel log stood before anything changed.
pub struct LogMark(String);

/// Load VFIO. Still before any change to the GPU.
pub fn load_vfio(run: &mut Run<'_>, vendor: Vendor) -> Step<LogMark> {
    let mark = mark_log(run)?;
    for module in ["vfio", "vfio_iommu_type1", "vfio-pci"] {
        match run.system.run(&Query::new("modprobe", &[module])) {
            Ok(reply) if reply.ok => {}
            Ok(reply) => {
                return refuse(format!("Loading {module} failed: {}", reply.stderr.trim()));
            }
            Err(why) => return refuse(format!("Loading {module} failed: {why}")),
        }
    }
    if !run
        .system
        .root()
        .path("/sys/bus/pci/drivers/vfio-pci")
        .is_dir()
    {
        return refuse("The vfio-pci driver is not available.");
    }
    // A leftover rule could make VFIO claim devices by itself.
    no_claimed_ids(run, vendor, Some(&mark))?;
    Ok(mark)
}

pub fn expect_driver(root: &SystemRoot, device: &Moved, want: &str) -> Step {
    match driver_of(root, device.address()) {
        Some(d) if d == want => Ok(()),
        now => fail(format!(
            "{} ({}) should be on {want} but has {}.",
            device.address(),
            device.kind(),
            now.as_deref().unwrap_or("no driver")
        )),
    }
}

pub fn display_link(devices: &DeviceGroup, kind: &str) -> String {
    format!("/dev/dri/by-path/pci-{}-{kind}", devices.gpu.address())
}

pub(super) fn find_gpu(root: &SystemRoot, devices: &DeviceGroup) -> Step<Gpu> {
    let inventory = hardware::discover(root)
        .or_else(|e| fail(format!("The hardware could not be read: {e}")))?;
    match inventory.gpu(devices.gpu.address()) {
        Some(gpu) => Ok(gpu.clone()),
        None => fail("The primary GPU has disappeared."),
    }
}

/// Nothing may have the GPU, its companions or their VFIO group open.
pub fn expect_unused(root: &SystemRoot, devices: &DeviceGroup) -> Step {
    let usage = find_gpu(root, devices)?.usage;
    let users: Vec<&GpuUser> = usage.users.iter().collect();
    judge_users(root, &usage, &users)
}

/// Like [`expect_unused`], but leaves out what [`super::release`] can ask to let
/// go. Only for checks before that; nothing may be detached on its word.
pub fn expect_releasable(root: &SystemRoot, devices: &DeviceGroup) -> Step {
    let usage = find_gpu(root, devices)?.usage;
    let users: Vec<&GpuUser> = (usage.users.iter())
        .filter(|u| !u.holder.lets_go())
        .collect();
    judge_users(root, &usage, &users)
}

fn judge_users(root: &SystemRoot, usage: &GpuUsage, users: &[&GpuUser]) -> Step {
    if !users.is_empty() {
        let names: Vec<String> = users
            .iter()
            .map(|u| format!("{} (PID {}, {})", u.name, u.pid, u.nodes.join(", ")))
            .collect();
        let mut text = format!("The GPU is in use by {}.", names.join("; "));
        if users.iter().any(|u| u.holder == Holder::Desktop) {
            text += &format!(" The desktop itself has it open. {}", tie_desktop(root));
        }
        if users.iter().any(|u| u.holder == Holder::Program) {
            text += " Close the programs first.";
        }
        return fail(text);
    }
    if !usage.complete {
        return fail(
            "Some processes could not be inspected, so the GPU may be in use. Root is needed.",
        );
    }
    Ok(())
}

/// Programs started on the GPU with `dynamicgpu run` must have exited, also
/// those that have not opened it yet. [`expect_unused`] catches the rest.
pub fn no_started_programs(root: &SystemRoot, devices: &DeviceGroup) -> Step {
    let search = programs::started_on(root, devices.gpu.address());
    if !search.programs.is_empty() {
        return refuse(format!(
            "Programs started with dynamicgpu run are still running: {}. Close them first.",
            search.names()
        ));
    }
    if !search.complete {
        let which = match search.uninspected.is_empty() {
            // Only a hidden process list leaves nothing to name.
            true => String::new(),
            false => {
                let shown = search.uninspected.len().min(5);
                let more = match search.uninspected.len() - shown {
                    0 => String::new(),
                    n => format!(" and {n} more"),
                };
                let names = programs::list(&search.uninspected[..shown]);
                format!(" ({names}{more})")
            }
        };
        return refuse(format!(
            "Some processes could not be inspected{which}, so programs started with dynamicgpu run may still be running. Root is needed."
        ));
    }
    Ok(())
}

pub fn no_vm_running(run: &mut Run<'_>) -> Step {
    let root = run.system.root();
    if vm_is_running(root) {
        return fail("A virtual machine is running.");
    }
    let list = Query::new("virsh", &["-c", "qemu:///system", "list", "--name"]);
    match run.system.run(&list) {
        Ok(reply) if reply.ok => {
            if let Some(name) = reply.stdout.lines().map(str::trim).find(|l| !l.is_empty()) {
                return fail(format!("The virtual machine {name} is running."));
            }
        }
        // Not everyone uses libvirt, and QEMU itself was ruled out above.
        _ => run.log("libvirt did not answer; no QEMU process is running."),
    }
    Ok(())
}

fn kernel_log(run: &mut Run<'_>, extra: &[&str]) -> Step<String> {
    let args = [&["-b", "-k", "--no-pager"], extra].concat();
    match run.system.run(&Query::new("journalctl", &args)) {
        Ok(reply) if reply.ok => Ok(reply.stdout),
        Ok(reply) => fail(format!(
            "The kernel log could not be read: {}",
            reply.stderr.trim()
        )),
        Err(why) => fail(format!("The kernel log could not be read: {why}")),
    }
}

pub fn mark_log(run: &mut Run<'_>) -> Step<LogMark> {
    let text = kernel_log(run, &["-n0", "--show-cursor"])?;
    match text.lines().find_map(|l| l.strip_prefix("-- cursor: ")) {
        Some(cursor) => Ok(LogMark(cursor.trim().into())),
        None => refuse("The kernel log has no position to compare against."),
    }
}

pub fn log_since(run: &mut Run<'_>, mark: &LogMark) -> Step<String> {
    kernel_log(run, &[&format!("--after-cursor={}", mark.0)])
}

/// VFIO must not have been told to claim this vendor's devices by model number.
/// With two identical GPUs, such a rule would take the host GPU as well.
pub fn no_claimed_ids(run: &mut Run<'_>, vendor: Vendor, since: Option<&LogMark>) -> Step {
    let text = match since {
        Some(mark) => log_since(run, mark)?,
        None => kernel_log(run, &[])?,
    };
    let id = match vendor {
        Vendor::Nvidia => "10de",
        Vendor::Amd => "1002",
        Vendor::Intel => "8086",
        Vendor::Other => return refuse("This GPU vendor is not supported."),
    };
    if text.contains(&format!("vfio_pci: add [{id}:")) {
        return refuse(format!(
            "VFIO has been told to claim {vendor} devices by model during this boot."
        ));
    }
    Ok(())
}

/// A PCI device that is gone answers every read with ones. Linux remembers the
/// IDs shown elsewhere, so this has to ask the device itself.
pub fn responds(root: &SystemRoot, device: &Moved) -> bool {
    let mut id = [0xff; 4];
    let read = File::open(root.path(&file(device.address(), "config")))
        .and_then(|mut f| f.read_exact(&mut id));
    read.is_ok() && id != [0xff; 4]
}

/// Some cards have a USB-C port. Moving it would cut off a disk or keyboard.
pub fn no_usb_devices(root: &SystemRoot, device: &Moved) -> Step {
    let dir = root.path(&file(device.address(), ""));
    let names = |path| sysfs::list_dir_names(path).unwrap_or_default();
    for hub in names(dir.clone()).iter().filter(|n| n.starts_with("usb")) {
        // "1-2" is a device on port 2. "1-0:1.0" belongs to the port itself.
        let attached = names(dir.join(hub)).into_iter().find(|n| {
            n.split_once('-').is_some_and(|(bus, port)| {
                bus.parse::<u32>().is_ok() && port.parse::<u32>().is_ok()
            })
        });
        if let Some(name) = attached {
            let product = sysfs::read_optional(dir.join(hub).join(&name).join("product"));
            return refuse(format!(
                "Unplug {} from the graphics card's USB-C port first.",
                product.unwrap_or(format!("USB device {name}"))
            ));
        }
    }
    Ok(())
}

pub fn no_crash(run: &mut Run<'_>, mark: &LogMark) -> Step {
    let Ok(text) = log_since(run, mark) else {
        return Err(Stop::Hung(
            "The kernel log cannot be read, so it is unknown whether the driver crashed.".into(),
        ));
    };
    match text
        .lines()
        .find(|line| CRASH_MESSAGES.iter().any(|m| line.contains(m)))
    {
        Some(line) => Err(Stop::Hung(format!("The kernel has crashed: {line}"))),
        None => Ok(()),
    }
}

/// A driver that crashes ends the write with an ordinary error, but leaves locks
/// behind. Treat that like a hang, so nothing more is written.
pub fn stop_after_crash(run: &mut Run<'_>, mark: &LogMark, result: Step) -> Step {
    match result {
        Err(Stop::Failed(why)) => match no_crash(run, mark) {
            Err(Stop::Hung(crash)) => Err(Stop::Hung(format!("{why} {crash}"))),
            _ => Err(Stop::Failed(why)),
        },
        other => other,
    }
}
