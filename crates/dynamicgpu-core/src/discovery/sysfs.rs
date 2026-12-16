use std::fs;
use std::path::{Path, PathBuf};

use crate::error::{Error, Result};

pub fn read_to_string(path: impl AsRef<Path>) -> Result<String> {
    let path = path.as_ref();
    fs::read_to_string(path)
        .map(|s| s.trim().to_string())
        .map_err(|e| Error::io(path, e))
}

pub fn read_optional(path: impl AsRef<Path>) -> Option<String> {
    read_to_string(path).ok().filter(|s| !s.is_empty())
}

pub fn read_u16_hex(path: impl AsRef<Path>) -> Result<u16> {
    let path = path.as_ref();
    let raw = read_to_string(path)?;
    let cleaned = raw.trim().trim_start_matches("0x");
    u16::from_str_radix(cleaned, 16).map_err(|e| Error::parse(path, e.to_string()))
}

pub fn read_u32_hex(path: impl AsRef<Path>) -> Result<u32> {
    let path = path.as_ref();
    let raw = read_to_string(path)?;
    let cleaned = raw.trim().trim_start_matches("0x");
    u32::from_str_radix(cleaned, 16).map_err(|e| Error::parse(path, e.to_string()))
}

pub fn read_u8_hex(path: impl AsRef<Path>) -> Result<u8> {
    let path = path.as_ref();
    let raw = read_to_string(path)?;
    let cleaned = raw.trim().trim_start_matches("0x");
    u8::from_str_radix(cleaned, 16).map_err(|e| Error::parse(path, e.to_string()))
}

pub fn symlink_target_name(path: impl AsRef<Path>) -> Option<String> {
    let path = path.as_ref();
    let target = fs::read_link(path).ok()?;
    target
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
}

pub fn path_exists(path: impl AsRef<Path>) -> bool {
    path.as_ref().exists()
}

pub fn list_dir_names(path: impl AsRef<Path>) -> Result<Vec<String>> {
    let path = path.as_ref();
    let mut names = Vec::new();
    let entries = fs::read_dir(path).map_err(|e| Error::io(path, e))?;
    for entry in entries {
        let entry = entry.map_err(|e| Error::io(path, e))?;
        names.push(entry.file_name().to_string_lossy().into_owned());
    }
    names.sort();
    Ok(names)
}

pub fn pci_device_path(addr: &str) -> PathBuf {
    PathBuf::from("/sys/bus/pci/devices").join(addr)
}
