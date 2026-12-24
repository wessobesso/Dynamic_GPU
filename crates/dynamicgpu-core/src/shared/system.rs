//! The only way switching code can affect or question the computer.

use std::time::Duration;

use std::{
    os::unix::process::CommandExt,
    path::Path,
    process::{Command, Stdio},
    time::Instant,
};

use crate::discovery::SystemRoot;

/// How often to look at a kernel write, and when to give up on it.
#[derive(Debug, Clone, Copy)]
pub struct Wait {
    pub every: Duration,
    pub limit: Duration,
}

/// How a kernel write ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Written {
    Done,
    Failed(String),
    /// Still inside the kernel at the deadline. It must never be killed or
    /// repeated: only a reboot clears it.
    Hung,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    pub name: String,
    pub uid: u32,
}

/// A program to run. `user` runs it in that person's desktop session.
#[derive(Debug, Clone, Default)]
pub struct Query {
    pub program: String,
    pub args: Vec<String>,
    pub user: Option<User>,
    pub env: Vec<(String, String)>,
}

impl Query {
    pub fn new(program: &str, args: &[&str]) -> Self {
        Self {
            program: program.into(),
            args: args.iter().map(|a| a.to_string()).collect(),
            ..Self::default()
        }
    }

    pub fn as_user(mut self, user: &User, env: &[(&str, &str)]) -> Self {
        self.user = Some(user.clone());
        self.env = env
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        self
    }
}

#[derive(Debug, Clone)]
pub struct Reply {
    pub ok: bool,
    pub stdout: String,
    pub stderr: String,
}

pub trait System {
    /// Where to read state from.
    fn root(&self) -> &SystemRoot;
    /// Write one value to a kernel file.
    fn write(&mut self, path: &str, value: &str, wait: Wait) -> Written;
    /// Run a program. `Err` means it could not start or did not finish.
    fn run(&mut self, query: &Query) -> Result<Reply, String>;
    /// Start a program that has to keep running for a while. [`System::end`]
    /// ends it; it must also end by itself, in case DynamicGPU dies.
    fn start(&mut self, query: &Query) -> Result<u32, String>;
    /// Ask a program from [`System::start`] to stop, and wait for it.
    fn end(&mut self, id: u32);
    fn pause(&mut self, time: Duration);
}

/// Write from a separate process, so a write stuck in the kernel cannot take
/// DynamicGPU down with it. The process is left alone if it does not finish.
pub(crate) fn write_and_poll(path: &Path, value: &str, wait: Wait) -> Written {
    let child = Command::new("/bin/sh")
        .args(["-c", "printf '%s\\n' \"$1\" >\"$2\"", "sh", value])
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn();
    let mut child = match child {
        Ok(child) => child,
        Err(e) => return Written::Failed(format!("the writer could not start: {e}")),
    };
    let deadline = Instant::now() + wait.limit;
    loop {
        std::thread::sleep(wait.every);
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Written::Done,
            Ok(Some(status)) => {
                return Written::Failed(format!("the kernel refused the write ({status})"))
            }
            Ok(None) if Instant::now() < deadline => {}
            // An unknown writer state is treated like a stuck one.
            Ok(None) | Err(_) => return Written::Hung,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const QUICK: Wait = Wait {
        every: Duration::from_millis(20),
        limit: Duration::from_millis(300),
    };

    #[test]
    fn writer_reports_success_failure_and_hang() {
        let dir = std::env::temp_dir().join(format!("dynamicgpu-writer-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let file = dir.join("value");
        assert_eq!(write_and_poll(&file, "vfio-pci", QUICK), Written::Done);
        assert_eq!(fs::read_to_string(&file).unwrap(), "vfio-pci\n");
        assert!(matches!(
            write_and_poll(&dir.join("missing/value"), "x", QUICK),
            Written::Failed(_)
        ));

        // A pipe nobody reads blocks its writer, like a driver that never lets go.
        let pipe = dir.join("pipe");
        assert!(Command::new("mkfifo")
            .arg(&pipe)
            .status()
            .unwrap()
            .success());
        assert_eq!(write_and_poll(&pipe, "0000:01:00.0", QUICK), Written::Hung);
        // The writer was not killed: reading the pipe still receives its value.
        assert_eq!(fs::read_to_string(&pipe).unwrap(), "0000:01:00.0\n");
        fs::remove_dir_all(dir).unwrap();
    }
}
