//! Programs opened from the desktop use the primary GPU while Linux has it.
//!
//! Plasma starts each program as its own systemd unit, `app-<name>@<id>.service`.
//! One systemd settings file covers them all and reads [`LINK`] at each start. A
//! udev rule points the link at the primary GPU's settings while its render device
//! exists, and at the host GPU's settings otherwise. The desktop itself has other
//! unit names, so nothing here can reach KWin.
//!
//! Both files set the same names, because a program can also inherit settings from
//! one that was started before the GPU moved.

use std::fs;
use std::os::unix::fs::symlink;

use super::{offload_for, Offload};
use crate::discovery::SystemRoot;
use crate::hardware::Vendor;
use crate::roles::Roles;

const UNIT: &str = include_str!("../../../../host/desktop/50-dynamicgpu-apps.conf");
const RULE: &str = include_str!("../../../../host/desktop/99-dynamicgpu-apps.rules");
/// In the person's home directory.
pub const UNIT_NAME: &str = ".config/systemd/user/app-.service.d/50-dynamicgpu-apps.conf";
pub const RULE_PATH: &str = "/etc/udev/rules.d/99-dynamicgpu-apps.rules";
const DIR: &str = "/etc/dynamicgpu";
const PRIMARY: &str = "/etc/dynamicgpu/primary.env";
const HOST: &str = "/etc/dynamicgpu/host.env";
/// The settings that programs get now.
pub const LINK: &str = "/run/dynamicgpu/apps.env";
/// Always on the host GPU: programs started at login, and the windows that a switch
/// is started from, which would otherwise block it themselves. Brave draws on the
/// desktop's GPU on Wayland whatever it is told, but would keep the primary GPU open.
const STAY: [&str; 4] = [
    "autostart",
    "app/dynamicgpu",
    "app/io.github.wessobesso.Veyron",
    "app/brave-browser",
];

/// One file for the setup to write.
pub struct File {
    pub path: String,
    pub text: String,
    /// `path` is below the person's home directory.
    pub in_home: bool,
}

/// Nothing if the primary GPU's vendor or the drivers do not allow it. `egl` and
/// `vulkan` are the host GPU's driver files.
pub fn files(root: &SystemRoot, roles: Roles<'_>, egl: &str, vulkan: Option<&str>) -> Vec<File> {
    let Some(offload) = offload_for(roles.primary.vendor) else {
        return Vec::new();
    };
    // PRIME offload cannot tell two GPUs of the same driver apart.
    if roles.host.vendor == Vendor::Nvidia
        || ![offload.egl, offload.vulkan]
            .iter()
            .all(|p| root.path(p).exists())
    {
        return Vec::new();
    }
    let file = |path: &str, text: String| File {
        path: path.into(),
        text,
        in_home: false,
    };
    let host = settings(egl.into(), vulkan.map(String::from), offload.unset);
    // The host GPU stays listed, for programs that let you choose.
    let vulkan = [Some(offload.vulkan), vulkan].into_iter().flatten();
    let primary = settings(
        format!("{}:{egl}", offload.egl),
        Some(vulkan.collect::<Vec<_>>().join(":")),
        offload.set,
    );
    let mut files = vec![
        File {
            path: UNIT_NAME.into(),
            text: UNIT.into(),
            in_home: true,
        },
        file(PRIMARY, primary),
        file(HOST, host.clone()),
    ];
    files.extend(STAY.map(|name| file(&format!("{DIR}/{name}.env"), host.clone())));
    // Last, so that the files it points to are there first.
    files.push(file(RULE_PATH, rule(roles.primary.address(), offload)));
    files
}

fn settings(egl: String, vulkan: Option<String>, more: &[(&str, &str)]) -> String {
    let vulkan = vulkan.map(|v| format!("VK_DRIVER_FILES={v}\n"));
    let more: String = more.iter().map(|(n, v)| format!("{n}={v}\n")).collect();
    format!(
        "# Written by \"dynamicgpu setup install\". See docs/OFFLOAD.md.\n__EGL_VENDOR_LIBRARY_FILENAMES={egl}\n{}{more}",
        vulkan.unwrap_or_default()
    )
}

fn rule(address: &str, offload: &Offload) -> String {
    RULE.replace("@PRIMARY_BDF@", address)
        .replace("@DRIVER@", offload.drivers[0])
        .replace("@PRIMARY_ENV@", PRIMARY)
        .replace("@HOST_ENV@", HOST)
        .replace("@LINK@", LINK)
}

/// Whether a path is one of [`files`].
pub fn is_ours(path: &str) -> bool {
    path == RULE_PATH || path.starts_with(&format!("{DIR}/")) || path.ends_with(UNIT_NAME)
}

/// Whether programs opened now get the primary GPU. `None` before the udev rule
/// has run for the first time.
pub fn on_primary(root: &SystemRoot) -> Option<bool> {
    let target = fs::read_link(root.path(LINK)).ok()?;
    Some(target.as_os_str() == PRIMARY)
}

/// Before the GPU leaves: programs opened during the switch must not open it.
/// Says whether [`resume`] has anything to undo.
pub(crate) fn hold_back(root: &SystemRoot) -> std::io::Result<bool> {
    if on_primary(root) != Some(true) {
        return Ok(false);
    }
    point(root, HOST).map(|()| true)
}

/// The GPU did not leave after all, so udev has nothing to report.
pub(crate) fn resume(root: &SystemRoot) -> std::io::Result<()> {
    point(root, PRIMARY)
}

fn point(root: &SystemRoot, target: &str) -> std::io::Result<()> {
    let new = root.path(&format!("{LINK}.new"));
    let _ = fs::remove_file(&new);
    symlink(target, &new)?;
    fs::rename(&new, root.path(LINK))
}

/// After the files were removed.
pub(crate) fn forget(root: &SystemRoot) {
    let _ = fs::remove_file(root.path(LINK));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::offload::nvidia::NVIDIA;

    #[test]
    fn both_files_set_the_same_names() {
        let names = |s: &[(&'static str, &str)]| s.iter().map(|(n, _)| *n).collect::<Vec<_>>();
        assert_eq!(names(NVIDIA.set), names(NVIDIA.unset));
    }

    #[test]
    fn nothing_in_the_rule_is_left_open() {
        let rule = rule("0000:02:00.0", &NVIDIA);
        assert!(!rule.contains('@'), "{rule}");
        assert!(rule.contains("*/0000:02:00.0/drm/*") && rule.contains("DRIVERS==\"nvidia\""));
    }

    /// The desktop's units are called plasma-*.service.
    #[test]
    fn only_programs_are_reached() {
        assert!(UNIT_NAME.contains("/app-.service.d/"));
        assert!(!UNIT.contains("KWIN_"));
    }
}
