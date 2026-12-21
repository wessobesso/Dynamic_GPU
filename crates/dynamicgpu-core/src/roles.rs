//! Decide which GPU belongs to the host and which one moves to the VM.
//!
//! DynamicGPU only suggests. A role is in force once the user confirms it.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::hardware::{Gpu, GpuKind, Inventory, Vendor};
use crate::shared::record::write_json;

pub const DEFAULT_STATE_DIR: &str = "/var/lib/dynamicgpu";
const ROLES_FILE: &str = "roles.json";
const ROLES_VERSION: u32 = 1;

/// What identifies a GPU across reboots.
///
/// Bus and card numbers are left out because they can change. Two identical
/// cards differ only by `topology`, the slot path they are fitted in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GpuIdentity {
    pub vendor_id: u16,
    pub device_id: u16,
    pub subsystem: Option<(u16, u16)>,
    pub topology: String,
}

impl GpuIdentity {
    pub fn of(gpu: &Gpu) -> Self {
        Self {
            vendor_id: gpu.pci.vendor_id,
            device_id: gpu.pci.device_id,
            subsystem: gpu.pci.subsystem,
            topology: gpu.pci.topology.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedGpu {
    pub identity: GpuIdentity,
    /// For display only; never used for matching.
    pub name: String,
    /// The Linux driver seen when confirmed. Needed while the GPU is on VFIO.
    pub host_driver: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedRoles {
    pub version: u32,
    pub confirmed_at: String,
    pub host: SavedGpu,
    pub primary: SavedGpu,
}

/// Two GPUs from one inventory, with their roles.
#[derive(Debug, Clone, Copy)]
pub struct Roles<'a> {
    pub host: &'a Gpu,
    pub primary: &'a Gpu,
}

#[derive(Debug, Clone)]
pub enum Suggestion<'a> {
    Suggested {
        roles: Roles<'a>,
        reason: String,
    },
    /// Two usable GPUs, but the user has to say which is which.
    Ambiguous {
        reason: String,
    },
    /// Outside the two-GPU scope.
    Unsupported {
        reason: String,
    },
}

/// Suggest roles. Vendor never decides the outcome.
pub fn suggest(inventory: &Inventory) -> Suggestion<'_> {
    let [a, b] = match two_gpus(inventory) {
        Ok(pair) => pair,
        Err(reason) => return Suggestion::Unsupported { reason },
    };
    let suggested = |host, primary, reason: &str| Suggestion::Suggested {
        roles: Roles { host, primary },
        reason: reason.to_string(),
    };
    use GpuKind::{Discrete, Integrated};
    match (a.kind, b.kind) {
        (Integrated, Integrated) => Suggestion::Unsupported {
            reason: "Both GPUs are integrated. The primary GPU must be discrete.".into(),
        },
        (Integrated, Discrete) => {
            suggested(a, b, "one GPU is integrated and the other is discrete")
        }
        (Discrete, Integrated) => {
            suggested(b, a, "one GPU is integrated and the other is discrete")
        }
        (Discrete, Discrete) => {
            let a_active = !a.display.active().is_empty();
            let b_active = !b.display.active().is_empty();
            match (a_active, b_active) {
                (true, false) => suggested(a, b, "only the host GPU is driving a screen"),
                (false, true) => suggested(b, a, "only the host GPU is driving a screen"),
                _ => Suggestion::Ambiguous {
                    reason: if a_active {
                        "Both GPUs are discrete and both are driving a screen."
                    } else {
                        "Both GPUs are discrete and neither is driving a screen."
                    }
                    .into(),
                },
            }
        }
        _ => {
            let unclear = if a.kind == GpuKind::Unknown { a } else { b };
            Suggestion::Ambiguous {
                reason: format!(
                    "It is unclear whether {} at {} is integrated or discrete.",
                    unclear.name(),
                    unclear.address()
                ),
            }
        }
    }
}

/// Check roles the user picked by address.
pub fn choose<'a>(inventory: &'a Inventory, host: &str, primary: &str) -> Result<Roles<'a>> {
    two_gpus(inventory).map_err(Error::Message)?;
    let find = |address: &str| {
        inventory
            .gpu(address)
            .ok_or_else(|| Error::Message(format!("There is no supported GPU at {address}.")))
    };
    let roles = Roles {
        host: find(host)?,
        primary: find(primary)?,
    };
    if roles.host.address() == roles.primary.address() {
        return Err(Error::Message(
            "The host and primary roles need two different GPUs.".into(),
        ));
    }
    if roles.primary.kind == GpuKind::Integrated {
        return Err(Error::Message(format!(
            "{} is integrated, so it cannot be the primary GPU.",
            roles.primary.name()
        )));
    }
    Ok(roles)
}

fn two_gpus(inventory: &Inventory) -> std::result::Result<[&Gpu; 2], String> {
    match inventory.gpus.as_slice() {
        [a, b] => Ok([a, b]),
        other => Err(format!(
            "DynamicGPU needs exactly two Intel, AMD or NVIDIA GPUs; this computer has {}.",
            other.len()
        )),
    }
}

impl SavedRoles {
    /// Build a record. Call only after the user has confirmed these roles.
    pub fn confirmed(roles: Roles<'_>, confirmed_at: String) -> Self {
        let saved = |gpu: &Gpu| SavedGpu {
            identity: GpuIdentity::of(gpu),
            name: gpu.name(),
            host_driver: gpu.pci.driver.clone().filter(|d| {
                Vendor::from_pci(gpu.pci.vendor_id)
                    .native_drivers()
                    .contains(&d.as_str())
            }),
        };
        Self {
            version: ROLES_VERSION,
            confirmed_at,
            host: saved(roles.host),
            primary: saved(roles.primary),
        }
    }

    /// Find the saved GPUs in the current hardware, or say why they must be confirmed again.
    pub fn resolve<'a>(&self, inventory: &'a Inventory) -> std::result::Result<Roles<'a>, String> {
        two_gpus(inventory)?;
        let find = |role: &str, saved: &SavedGpu| {
            inventory
                .gpus
                .iter()
                .find(|g| GpuIdentity::of(g) == saved.identity)
                .ok_or_else(|| {
                    format!(
                        "The saved {role} GPU, {}, is missing or has moved. Confirm the roles again.",
                        saved.name
                    )
                })
        };
        let roles = Roles {
            host: find("host", &self.host)?,
            primary: find("primary", &self.primary)?,
        };
        if roles.host.address() == roles.primary.address() {
            return Err("The saved roles point to the same GPU. Confirm the roles again.".into());
        }
        Ok(roles)
    }
}

/// Saved role confirmation.
#[derive(Debug, Clone)]
pub struct RoleStore {
    path: PathBuf,
}

impl RoleStore {
    pub fn new(state_dir: impl AsRef<Path>) -> Self {
        Self {
            path: state_dir.as_ref().join(ROLES_FILE),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load(&self) -> Result<Option<SavedRoles>> {
        let text = match fs::read_to_string(&self.path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(Error::io(&self.path, e)),
        };
        let roles: SavedRoles =
            serde_json::from_str(&text).map_err(|e| Error::parse(&self.path, e.to_string()))?;
        if roles.version != ROLES_VERSION {
            return Err(Error::parse(
                &self.path,
                format!("unsupported version {}", roles.version),
            ));
        }
        Ok(Some(roles))
    }

    /// Delete the saved roles. False if there were none.
    pub fn forget(&self) -> Result<bool> {
        match fs::remove_file(&self.path) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(Error::io(&self.path, e)),
        }
    }

    /// Write through a temporary file, so an interrupted save keeps the old roles.
    pub fn save(&self, roles: &SavedRoles) -> Result<()> {
        write_json(&self.path, roles)
    }
}
