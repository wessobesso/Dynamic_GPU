use std::fs;
use std::path::Path;

use crate::discovery::sysfs;
use crate::error::{Error, Result};
use crate::types::IommuGroup;

const IOMMU_GROUPS: &str = "/sys/kernel/iommu_groups";

/// Discover all IOMMU groups and their member devices.
pub fn discover_iommu_groups() -> Result<Vec<IommuGroup>> {
    if !Path::new(IOMMU_GROUPS).is_dir() {
        return Ok(Vec::new());
    }

    let mut groups = Vec::new();
    for name in sysfs::list_dir_names(IOMMU_GROUPS)? {
        let id: u32 = name
            .parse()
            .map_err(|e| Error::parse(format!("{IOMMU_GROUPS}/{name}"), format!("{e}")))?;
        let devices_path = Path::new(IOMMU_GROUPS).join(&name).join("devices");
        let mut devices = Vec::new();
        if devices_path.is_dir() {
            for entry in fs::read_dir(&devices_path).map_err(|e| Error::io(&devices_path, e))? {
                let entry = entry.map_err(|e| Error::io(&devices_path, e))?;
                devices.push(entry.file_name().to_string_lossy().into_owned());
            }
            devices.sort();
        }
        groups.push(IommuGroup { id, devices });
    }
    groups.sort_by_key(|g| g.id);
    Ok(groups)
}

/// Return true if any IOMMU groups are present (IOMMU translation active enough for grouping).
pub fn iommu_groups_present() -> bool {
    Path::new(IOMMU_GROUPS)
        .read_dir()
        .map(|mut d| d.next().is_some())
        .unwrap_or(false)
}
