//! Who has each GPU right now, and what to do next. Reads only.

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::discovery::SystemRoot;
use crate::error::Result;
use crate::hardware::{self, Gpu, GpuUser, Relation};
use crate::roles::RoleStore;
use crate::shared::device::VFIO;
use crate::shared::programs::{self, Search};
use crate::shared::record::{Position, StateStore};
use crate::sleep;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Owner {
    Linux,
    /// Reserved for a VM, but nothing is using it.
    Vfio,
    /// A program, normally a VM, has it open through VFIO.
    Vm,
    /// Its functions are split between owners.
    Mixed,
    Nobody,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Host,
    Primary,
    Unconfirmed,
}

#[derive(Debug, Clone, Serialize)]
pub struct GpuStatus {
    pub address: String,
    pub name: String,
    pub role: Role,
    pub owner: Owner,
    /// Every part of the card and its driver.
    pub drivers: Vec<(String, String, Option<String>)>,
    pub users: Vec<GpuUser>,
    pub usage_complete: bool,
}

/// Whether the computer may suspend or hibernate, as far as DynamicGPU decides.
#[derive(Debug, Clone, Serialize)]
pub struct Sleep {
    pub blocked: bool,
    /// Why it has to be blocked now. `None` if the GPU is safely with Linux.
    pub reason: Option<&'static str>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Status {
    pub gpus: Vec<GpuStatus>,
    /// A switch is running at this moment.
    pub switching_now: bool,
    /// What DynamicGPU last recorded during this boot.
    pub recorded: Option<Position>,
    pub milestone: Option<String>,
    pub sleep: Sleep,
    /// Something is wrong, and `advice` says what to do about it.
    pub problem: bool,
    pub advice: Vec<String>,
    pub last_log: Option<PathBuf>,
    /// Programs started on the primary GPU with `dynamicgpu run`.
    pub started: Search,
}

pub fn read(root: &SystemRoot, state_dir: &Path) -> Result<Status> {
    let inventory = hardware::discover(root)?;
    let store = StateStore::new(state_dir);
    let switching_now = store.busy();
    let mut advice = Vec::new();
    let mut problem = false;

    let saved = RoleStore::new(state_dir).load().unwrap_or_else(|e| {
        problem = true;
        advice.push(format!(
            "The saved GPU roles cannot be read ({e}). Start DynamicGPU to confirm them again: sudo ./dynamicgpu in the project folder, or sudo dynamicgpu menu"
        ));
        None
    });
    let roles = saved.as_ref().map(|s| s.resolve(&inventory));
    let gpus: Vec<GpuStatus> = inventory
        .gpus
        .iter()
        .map(|g| {
            let role = match &roles {
                Some(Ok(r)) if r.host.address() == g.address() => Role::Host,
                Some(Ok(r)) if r.primary.address() == g.address() => Role::Primary,
                _ => Role::Unconfirmed,
            };
            describe(g, role)
        })
        .collect();
    match &roles {
        Some(Err(why)) => {
            problem = true;
            advice.push(why.clone());
        }
        None if advice.is_empty() => {
            advice.push("Start DynamicGPU to confirm the GPU roles: sudo ./dynamicgpu in the project folder, or sudo dynamicgpu menu".into());
        }
        _ => {}
    }

    let started = match &roles {
        Some(Ok(r)) => programs::started_on(root, r.primary.address()),
        _ => Search::default(),
    };

    let record = store.load(root).unwrap_or_else(|e| {
        problem = true;
        advice.push(format!(
            "The switch record cannot be read ({e}). Restart the computer before switching."
        ));
        None
    });
    let owner = gpus
        .iter()
        .find(|g| g.role == Role::Primary)
        .map(|g| g.owner);
    let position = record.as_ref().map(|r| r.position);
    let sleep = Sleep {
        blocked: sleep::is_blocked(root),
        reason: match position {
            _ if switching_now => Some("a switch is running"),
            Some(Position::Moving) => Some("a switch was interrupted; a restart clears this"),
            Some(Position::NeedsAttention) => {
                Some("the last switch did not finish cleanly; a restart clears this")
            }
            Some(Position::RebootRequired) => Some("a GPU driver is stuck; a restart clears this"),
            Some(Position::Vm) => Some("the primary GPU is on the VM side"),
            _ if gpus
                .iter()
                .any(|g| matches!(g.owner, Owner::Vfio | Owner::Vm | Owner::Mixed)) =>
            {
                Some("a GPU is on VFIO")
            }
            _ => None,
        },
    };
    let mut warn = |text: &str| {
        problem = true;
        advice.push(text.into());
    };
    match (record.as_ref().map(|r| r.position), owner) {
        _ if switching_now => advice.push("A switch is running. Wait for it to finish.".into()),
        (Some(Position::RebootRequired), _) => warn(
            "A GPU driver is stuck. Save your work and restart the computer. Do not retry, and do not stop the stuck process.",
        ),
        (Some(Position::Moving), _) => {
            warn("A switch was interrupted part-way. Read the log, then restart the computer.");
        }
        (Some(Position::NeedsAttention), _) => warn(
            "The last switch did not finish cleanly. Read the log, then restart the computer. If the GPU is still missing, shut down fully and start again.",
        ),
        (Some(Position::Vm), Some(Owner::Linux))
        | (Some(Position::Host), Some(Owner::Vfio | Owner::Vm)) => warn(
            "Something other than DynamicGPU has moved the GPU since the last switch, for example libvirt. Restart the computer to return to a known state.",
        ),
        (_, Some(Owner::Mixed | Owner::Nobody)) => warn(
            "The primary GPU is not completely with Linux or with VFIO. Restart the computer.",
        ),
        (None, Some(Owner::Vfio | Owner::Vm)) => warn(
            "VFIO took the GPU without DynamicGPU. Look for vfio-pci.ids in the kernel options and /etc/modprobe.d, then restart the computer.",
        ),
        (Some(Position::Vm), Some(Owner::Vm)) => {
            advice.push("To return the GPU, shut the VM down first.".into());
        }
        (Some(Position::Vm), Some(Owner::Vfio)) => {
            advice.push("The GPU is ready for a VM, or to return: switch-to-host".into());
        }
        _ => {}
    }
    match (sleep.blocked, sleep.reason) {
        (false, Some(_)) if !switching_now => {
            problem = true;
            advice.push("Do not let the computer sleep: nothing prevents it, and the GPU is not safely with Linux. Run: sudo dynamicgpu sleep block".into());
        }
        (true, None) => advice.push(
            "Sleep is still blocked, although the GPU is with Linux. Run: sudo dynamicgpu sleep allow".into(),
        ),
        _ => {}
    }

    Ok(Status {
        gpus,
        switching_now,
        recorded: record.as_ref().map(|r| r.position),
        milestone: record.map(|r| r.milestone),
        sleep,
        problem,
        advice,
        last_log: store.logs().pop(),
        started,
    })
}

fn describe(gpu: &Gpu, role: Role) -> GpuStatus {
    GpuStatus {
        address: gpu.address().into(),
        name: gpu.name(),
        role,
        owner: owner(gpu),
        drivers: parts(gpu),
        users: gpu.usage.users.clone(),
        usage_complete: gpu.usage.complete,
    }
}

/// Every part of the card: address, kind and driver.
fn parts(gpu: &Gpu) -> Vec<(String, String, Option<String>)> {
    let mut drivers = vec![(
        gpu.address().to_string(),
        "GPU".to_string(),
        gpu.pci.driver.clone(),
    )];
    drivers.extend(
        gpu.related
            .iter()
            .filter(|d| matches!(d.relation, Relation::SameDevice | Relation::SameCard))
            .map(|d| (d.address.clone(), d.kind.clone(), d.driver.clone())),
    );
    drivers
}

pub(crate) fn owner(gpu: &Gpu) -> Owner {
    let drivers = parts(gpu);
    let on_vfio = drivers
        .iter()
        .filter(|(_, _, d)| d.as_deref() == Some(VFIO))
        .count();
    let native = gpu.vendor.native_drivers();
    if on_vfio == drivers.len() {
        match gpu.usage.users.is_empty() {
            true => Owner::Vfio,
            false => Owner::Vm,
        }
    } else if on_vfio > 0 {
        Owner::Mixed
    } else if gpu
        .pci
        .driver
        .as_deref()
        .is_some_and(|d| native.contains(&d))
    {
        Owner::Linux
    } else {
        Owner::Nobody
    }
}
