//! Where discovery reads from: the running system, or a directory laid out like one.

use std::fs;
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::{Path, PathBuf};

/// A `(major, minor)` character device number.
pub type DeviceNumber = (u32, u32);

#[derive(Debug, Clone)]
pub struct SystemRoot {
    base: PathBuf,
    live: bool,
}

impl SystemRoot {
    pub fn live() -> Self {
        Self {
            base: PathBuf::from("/"),
            live: true,
        }
    }

    /// Use a directory tree as the system. Device nodes in it are plain files
    /// containing `major:minor`, because tests cannot create real ones.
    pub fn simulated(base: impl AsRef<Path>) -> std::io::Result<Self> {
        Ok(Self {
            base: base.as_ref().canonicalize()?,
            live: false,
        })
    }

    pub fn is_live(&self) -> bool {
        self.live
    }

    /// Map an absolute system path into this root.
    pub fn path(&self, absolute: &str) -> PathBuf {
        self.base.join(absolute.trim_start_matches('/'))
    }

    /// Resolve links and return the result as an absolute system path.
    pub fn resolve(&self, path: &Path) -> Option<PathBuf> {
        let real = path.canonicalize().ok()?;
        let relative = real.strip_prefix(&self.base).ok()?;
        Some(Path::new("/").join(relative))
    }

    /// Character device number behind a path, without opening the device.
    pub fn device_number(&self, path: &Path) -> Option<DeviceNumber> {
        if self.live {
            let meta = fs::metadata(path).ok()?;
            if !meta.file_type().is_char_device() {
                return None;
            }
            Some(split_device_number(meta.rdev()))
        } else {
            parse_device_number(&fs::read_to_string(path).ok()?)
        }
    }
}

/// Parse the `major:minor` form used by sysfs `dev` files.
pub fn parse_device_number(text: &str) -> Option<DeviceNumber> {
    let (major, minor) = text.trim().split_once(':')?;
    Some((major.parse().ok()?, minor.parse().ok()?))
}

fn split_device_number(rdev: u64) -> DeviceNumber {
    let major = ((rdev >> 8) & 0xfff) | ((rdev >> 32) & !0xfff);
    let minor = (rdev & 0xff) | ((rdev >> 12) & !0xff);
    (major as u32, minor as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_numbers() {
        assert_eq!(parse_device_number("226:129\n"), Some((226, 129)));
        assert_eq!(parse_device_number("socket:[12]"), None);
        // makedev(195, 255) and a minor above 8 bits.
        assert_eq!(split_device_number(0xc3ff), (195, 255));
        assert_eq!(split_device_number(0x0010_e200), (226, 256));
    }

    #[test]
    fn live_null_device() {
        let root = SystemRoot::live();
        assert_eq!(root.device_number(Path::new("/dev/null")), Some((1, 3)));
        assert_eq!(root.device_number(Path::new("/etc/passwd")), None);
    }
}
