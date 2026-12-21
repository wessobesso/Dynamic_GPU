//! Programs started on the primary GPU with `dynamicgpu run`.
//!
//! The launcher puts [`MARKER`] into the program's environment. Every process
//! the program starts inherits it, so the whole family is found by reading
//! `/proc/<pid>/environ`, the environment a process was started with. Nothing
//! is written down: a program that has exited, or crashed, is simply no longer
//! found, and a reused process number carries a new environment.
//!
//! Unrelated programs never carry the mark, because only the launcher sets it.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::discovery::{sysfs, SystemRoot};

/// Set to the address of the GPU the program was started on.
pub const MARKER: &str = "DYNAMICGPU_OFFLOAD";

/// Linux's "no such process". Reading `environ` gives it, even as root, when
/// the thread behind `/proc/<pid>` has no memory left: a zombie, or a process
/// whose first thread has exited while others still run.
const ESRCH: i32 = 3;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Started {
    pub pid: u32,
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Search {
    pub programs: Vec<Started>,
    /// Every process could be inspected. Without root, only your own can.
    pub complete: bool,
    /// Processes whose environment could not be read.
    #[serde(default)]
    pub uninspected: Vec<Started>,
}

impl Search {
    /// "glxgears (PID 12), vkcube (PID 15)"
    pub fn names(&self) -> String {
        list(&self.programs)
    }
}

/// "glxgears (PID 12), vkcube (PID 15)"
pub fn list(processes: &[Started]) -> String {
    let names: Vec<String> = processes
        .iter()
        .map(|p| format!("{} (PID {})", p.name, p.pid))
        .collect();
    names.join(", ")
}

/// What one process turned out to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seen {
    /// Started with `dynamicgpu run` on this GPU, or by such a program.
    Marked,
    Unmarked,
    /// Exited, or a zombie: no memory and no open files, so it uses nothing.
    Gone,
    /// Its environment could not be read, so it might be marked.
    Unreadable,
}

/// Every running process started with `dynamicgpu run` on the GPU at `gpu`.
pub fn started_on(root: &SystemRoot, gpu: &str) -> Search {
    // The program asking is not one of them, even if it inherited the mark.
    let me = root.is_live().then(std::process::id);
    let pids: Vec<u32> = sysfs::list_dir_names(root.path("/proc"))
        .unwrap_or_default()
        .iter()
        .filter_map(|n| n.parse().ok())
        .collect();
    let mut search = Search::default();
    for &pid in pids.iter().filter(|&&pid| Some(pid) != me) {
        let found = || {
            let name = sysfs::read_optional(root.path(&format!("/proc/{pid}/comm")))
                .unwrap_or_else(|| "unknown".into());
            Started { pid, name }
        };
        match inspect(root, pid, gpu) {
            Seen::Marked => search.programs.push(found()),
            Seen::Unreadable => search.uninspected.push(found()),
            Seen::Unmarked | Seen::Gone => {}
        }
    }
    // With hidden processes (`hidepid`), even PID 1 is missing from the list.
    search.complete = search.uninspected.is_empty() && pids.contains(&1);
    search
}

/// Look at one process.
pub fn inspect(root: &SystemRoot, pid: u32, gpu: &str) -> Seen {
    inspect_with(root, pid, gpu, &|path| fs::read(path))
}

fn inspect_with(
    root: &SystemRoot,
    pid: u32,
    gpu: &str,
    read: &dyn Fn(&Path) -> io::Result<Vec<u8>>,
) -> Seen {
    let wanted = format!("{MARKER}={gpu}");
    let marked = |environment: Vec<u8>| match environment
        .split(|&b| b == 0)
        .any(|entry| entry == wanted.as_bytes())
    {
        true => Seen::Marked,
        false => Seen::Unmarked,
    };
    let dir = root.path(&format!("/proc/{pid}"));
    match read(&dir.join("environ")) {
        Ok(environment) => marked(environment),
        Err(e) if e.kind() == ErrorKind::NotFound => Seen::Gone,
        // The first thread has no memory. Any other thread that still runs
        // shares the process's memory, and with it the environment.
        Err(e) if e.raw_os_error() == Some(ESRCH) => {
            let threads = sysfs::list_dir_names(dir.join("task")).unwrap_or_default();
            for thread in threads {
                match read(&dir.join("task").join(thread).join("environ")) {
                    Ok(environment) => return marked(environment),
                    Err(e) if e.kind() == ErrorKind::NotFound => {}
                    Err(e) if e.raw_os_error() == Some(ESRCH) => {}
                    Err(_) => return Seen::Unreadable,
                }
            }
            // No thread with memory is left: a zombie, or it has just exited.
            Seen::Gone
        }
        Err(_) if !dir.exists() => Seen::Gone,
        Err(_) => Seen::Unreadable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    const GPU: &str = "0000:02:00.0";

    /// A process directory with the given threads. The answers stand for what
    /// reading each `environ` gives on the real system.
    fn process(threads: &[u32]) -> (std::path::PathBuf, SystemRoot) {
        // Tests run in parallel, so every directory gets its own name.
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let next = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("dynamicgpu-programs-{}-{next}", std::process::id()));
        for thread in threads {
            fs::create_dir_all(dir.join(format!("proc/7/task/{thread}"))).unwrap();
        }
        let root = SystemRoot::simulated(&dir).unwrap();
        (dir, root)
    }

    fn answer(text: &'static str) -> io::Result<Vec<u8>> {
        match text {
            "ESRCH" => Err(io::Error::from_raw_os_error(ESRCH)),
            "EACCES" => Err(io::Error::from(ErrorKind::PermissionDenied)),
            "ENOENT" => Err(io::Error::from(ErrorKind::NotFound)),
            environment => Ok(environment.as_bytes().to_vec()),
        }
    }

    fn seen(threads: &[u32], answers: &[(&str, &'static str)]) -> Seen {
        let (dir, root) = process(threads);
        let answers: BTreeMap<String, &'static str> = answers
            .iter()
            .map(|(path, text)| (root.path(path).display().to_string(), *text))
            .collect();
        let read = |path: &Path| answer(answers[&path.display().to_string()]);
        let result = inspect_with(&root, 7, GPU, &read);
        fs::remove_dir_all(dir).unwrap();
        result
    }

    #[test]
    fn a_zombie_uses_nothing() {
        // As found on Linux 7.3: environ gives ESRCH, for root as well.
        let result = seen(
            &[7],
            &[
                ("/proc/7/environ", "ESRCH"),
                ("/proc/7/task/7/environ", "ESRCH"),
            ],
        );
        assert_eq!(result, Seen::Gone);
    }

    #[test]
    fn threads_that_outlive_the_first_one_are_still_read() {
        let marked = format!("LANG=C\0{MARKER}={GPU}\0");
        let marked: &'static str = Box::leak(marked.into_boxed_str());
        let answers = [
            ("/proc/7/environ", "ESRCH"),
            ("/proc/7/task/7/environ", "ESRCH"),
            ("/proc/7/task/8/environ", marked),
        ];
        assert_eq!(seen(&[7, 8], &answers), Seen::Marked);
        let unmarked = [
            ("/proc/7/environ", "ESRCH"),
            ("/proc/7/task/7/environ", "ESRCH"),
            ("/proc/7/task/8/environ", "LANG=C\0"),
        ];
        assert_eq!(seen(&[7, 8], &unmarked), Seen::Unmarked);
    }

    #[test]
    fn other_errors_still_count_as_unreadable() {
        assert_eq!(
            seen(&[7], &[("/proc/7/environ", "EACCES")]),
            Seen::Unreadable
        );
        // A thread that cannot be read might be the marked one.
        let answers = [
            ("/proc/7/environ", "ESRCH"),
            ("/proc/7/task/7/environ", "ESRCH"),
            ("/proc/7/task/8/environ", "EACCES"),
        ];
        assert_eq!(seen(&[7, 8], &answers), Seen::Unreadable);
    }

    #[test]
    fn a_process_that_has_exited_is_gone() {
        assert_eq!(seen(&[7], &[("/proc/7/environ", "ENOENT")]), Seen::Gone);
    }
}
