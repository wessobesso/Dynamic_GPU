//! Start one program on the primary GPU while Linux has it.
//!
//! The desktop file from `dynamicgpu setup` keeps KWin and every program on the
//! host GPU. [`prepare`] checks that Linux has the primary GPU, then works out
//! how one program can use it: the desktop's limits on programs are lifted, the
//! vendor's settings are added, and the program is marked so that a switch to
//! the VM waits for it ([`crate::shared::programs`]). KWin's own settings are
//! left alone, and nothing outside that one program changes. [`apps`] does the
//! same for every program opened from the desktop.
//!
//! One module per primary GPU vendor. A vendor without one is refused: its
//! settings are only added once they have been tried on real hardware.

pub mod apps;
pub mod nvidia;

use std::path::Path;
use std::process::Command;

use crate::discovery::SystemRoot;
use crate::hardware::{self, Vendor};
use crate::roles::RoleStore;
use crate::shared::programs::MARKER;
use crate::shared::record::{Position, StateStore};
use crate::status::{owner, Owner};

/// What a vendor's driver needs to render one program on its GPU.
pub struct Offload {
    pub name: &'static str,
    /// Linux drivers that can render for programs this way.
    pub drivers: &'static [&'static str],
    /// Settings that send the program's rendering to the GPU.
    pub set: &'static [(&'static str, &'static str)],
    /// The same names, with values that keep a program on the host GPU.
    pub unset: &'static [(&'static str, &'static str)],
    /// The driver's files for EGL and Vulkan.
    pub egl: &'static str,
    pub vulkan: &'static str,
    /// Inherited settings that would undo them, beyond [`DESKTOP_LIMITS`].
    pub remove: &'static [&'static str],
}

/// Settings that keep programs on the host GPU, as the desktop file passes them
/// to every program. `KWIN_DRM_DEVICES` and `KWIN_RENDER_NODES` are not here:
/// only KWin reads them, and they keep the desktop off the primary GPU.
pub const DESKTOP_LIMITS: [&str; 3] = [
    "VK_DRIVER_FILES",
    // The older name for the same Vulkan setting.
    "VK_ICD_FILENAMES",
    "__EGL_VENDOR_LIBRARY_FILENAMES",
];

fn offload_for(vendor: Vendor) -> Option<&'static Offload> {
    match vendor {
        Vendor::Nvidia => Some(&nvidia::NVIDIA),
        Vendor::Amd | Vendor::Intel | Vendor::Other => None,
    }
}

/// How to start a program on the primary GPU, now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    pub gpu: String,
    pub name: String,
    pub vendor: &'static str,
    /// Removed from the program's environment.
    pub remove: Vec<String>,
    /// Added to it, replacing inherited values. Includes the mark.
    pub set: Vec<(String, String)>,
}

impl Launch {
    /// Everything else in the environment is passed on unchanged.
    pub fn apply(&self, command: &mut Command) {
        for name in &self.remove {
            command.env_remove(name);
        }
        for (name, value) in &self.set {
            command.env(name, value);
        }
    }
}

/// Whether a program can be started on the primary GPU now, and how. Changes
/// nothing. Hold [`StateStore::hold_shared`] from before this until the
/// program has started, so that no switch can begin in between.
pub fn prepare(root: &SystemRoot, state_dir: &Path) -> Result<Launch, String> {
    // The saved files first: they answer most refusals without a hardware scan.
    let saved = RoleStore::new(state_dir)
        .load()
        .map_err(|e| format!("The saved GPU roles cannot be read: {e}"))?
        .ok_or("The GPU roles have not been confirmed. Start DynamicGPU first: sudo dynamicgpu")?;
    let record = StateStore::new(state_dir)
        .load(root)
        .map_err(|e| format!("The switch record cannot be read: {e}"))?;
    match record.map(|r| r.position) {
        None | Some(Position::Host) => {}
        Some(Position::Vm) => return Err(with_vm()),
        Some(Position::Moving | Position::NeedsAttention | Position::RebootRequired) => {
            return Err(
                "The last switch did not finish cleanly, so the primary GPU cannot be used. Run: dynamicgpu status"
                    .into(),
            )
        }
    }

    let inventory =
        hardware::discover(root).map_err(|e| format!("The hardware could not be read: {e}"))?;
    let roles = saved.resolve(&inventory)?;
    let gpu = roles.primary;
    match owner(gpu) {
        Owner::Linux => {}
        Owner::Vfio | Owner::Vm => return Err(with_vm()),
        Owner::Mixed | Owner::Nobody => {
            return Err(
                "The primary GPU is not completely with Linux. Run: dynamicgpu status".into(),
            )
        }
    }
    let offload = offload_for(gpu.vendor).ok_or(format!(
        "DynamicGPU cannot start programs on {} {} primary GPU yet.",
        article(gpu.vendor),
        gpu.vendor
    ))?;
    let driver = gpu.pci.driver.as_deref().unwrap_or("no driver");
    if !offload.drivers.contains(&driver) {
        return Err(format!(
            "The primary GPU uses {driver}, but programs can only be started on it with {}.",
            offload.drivers.join(" or ")
        ));
    }
    if gpu.display.render_node.is_none() {
        return Err("Linux has not made a render device for the primary GPU.".into());
    }

    let remove = DESKTOP_LIMITS
        .iter()
        .chain(offload.remove)
        .map(|n| n.to_string())
        .collect();
    let set = offload
        .set
        .iter()
        .map(|(n, v)| (n.to_string(), v.to_string()))
        .chain([(MARKER.to_string(), gpu.address().to_string())])
        .collect();
    Ok(Launch {
        gpu: gpu.address().into(),
        name: gpu.name(),
        vendor: offload.name,
        remove,
        set,
    })
}

fn with_vm() -> String {
    "The primary GPU is with the VM side. Return it first: sudo dynamicgpu switch-to-host".into()
}

fn article(vendor: Vendor) -> &'static str {
    match vendor {
        Vendor::Amd | Vendor::Intel => "an",
        _ => "a",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds the command only; nothing is started.
    #[test]
    fn only_the_listed_settings_change() {
        let launch = Launch {
            gpu: "0000:02:00.0".into(),
            name: "Test GPU".into(),
            vendor: "NVIDIA",
            remove: DESKTOP_LIMITS.iter().map(|n| n.to_string()).collect(),
            set: vec![
                ("__NV_PRIME_RENDER_OFFLOAD".into(), "1".into()),
                (MARKER.into(), "0000:02:00.0".into()),
            ],
        };
        let mut command = Command::new("true");
        launch.apply(&mut command);
        let changed: Vec<(String, Option<String>)> = command
            .get_envs()
            .map(|(n, v)| {
                let value = v.map(|v| v.to_string_lossy().into_owned());
                (n.to_string_lossy().into_owned(), value)
            })
            .collect();
        let expected = [
            ("DYNAMICGPU_OFFLOAD", Some("0000:02:00.0")),
            ("VK_DRIVER_FILES", None),
            ("VK_ICD_FILENAMES", None),
            ("__EGL_VENDOR_LIBRARY_FILENAMES", None),
            ("__NV_PRIME_RENDER_OFFLOAD", Some("1")),
        ];
        let expected: Vec<(String, Option<String>)> = expected
            .iter()
            .map(|(n, v)| (n.to_string(), v.map(String::from)))
            .collect();
        // Everything else, KWin's settings included, is inherited unchanged.
        assert_eq!(changed, expected);
    }
}
