//! The running computer.
//!
//! [`LiveSystem::read_only`] can only read and ask questions. Only
//! [`LiveSystem::physical`] can change devices; it is created for a switch the
//! user or a calling program has just confirmed, and nowhere else.

use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

use crate::discovery::SystemRoot;
use crate::shared::system::{Query, Reply, System, Wait, Written};

/// Programs that only report state.
const QUESTIONS: [&str; 8] = [
    "busctl",
    "journalctl",
    "loginctl",
    "qdbus6",
    "systemctl",
    "virsh",
    "wayland-info",
    "wpctl",
];
const ANSWER_LIMIT: Duration = Duration::from_secs(30);
const OUTPUT_LIMIT: Duration = Duration::from_secs(5);

pub struct LiveSystem {
    root: SystemRoot,
    may_change: bool,
    /// Programs from `start` that have not been ended.
    running: Vec<std::process::Child>,
}

impl LiveSystem {
    pub fn read_only() -> Self {
        Self {
            root: SystemRoot::live(),
            may_change: false,
            running: Vec::new(),
        }
    }

    pub fn physical() -> Self {
        // Ctrl+C or a closed terminal must not stop a switch half-way.
        for signal in [libc::SIGINT, libc::SIGHUP, libc::SIGTERM] {
            // SAFETY: ignoring a signal installs no handler code.
            unsafe { libc::signal(signal, libc::SIG_IGN) };
        }
        Self {
            root: SystemRoot::live(),
            may_change: true,
            running: Vec::new(),
        }
    }
}

impl System for LiveSystem {
    fn root(&self) -> &SystemRoot {
        &self.root
    }

    fn write(&mut self, path: &str, value: &str, wait: Wait) -> Written {
        if !self.may_change {
            return Written::Failed("this is a read-only check".into());
        }
        crate::shared::system::write_and_poll(&self.root.path(path), value, wait)
    }

    fn run(&mut self, query: &Query) -> Result<Reply, String> {
        // systemctl can also stop services, which is not a question.
        let question = QUESTIONS.contains(&query.program.as_str())
            && (query.program != "systemctl" || query.args.first().is_some_and(|a| a == "show"));
        if !self.may_change && !question {
            return Err(format!(
                "{} is not allowed in a read-only check",
                query.program
            ));
        }
        ask(query)
    }

    fn start(&mut self, query: &Query) -> Result<u32, String> {
        use std::os::unix::process::CommandExt;
        if !self.may_change {
            return Err("this is a read-only check".into());
        }
        let mut command = prepare(query);
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0);
        // This process ignores the signals that `end` relies on, and a program
        // inherits that.
        // SAFETY: signal() is allowed between fork and exec.
        unsafe {
            command.pre_exec(|| {
                for signal in [libc::SIGINT, libc::SIGHUP, libc::SIGTERM] {
                    libc::signal(signal, libc::SIG_DFL);
                }
                Ok(())
            });
        }
        let child = command
            .spawn()
            .map_err(|e| format!("{} could not start: {e}", query.program))?;
        let id = child.id();
        self.running.push(child);
        Ok(id)
    }

    fn end(&mut self, id: u32) {
        let Some(index) = self.running.iter().position(|c| c.id() == id) else {
            return;
        };
        let mut child = self.running.swap_remove(index);
        if let Ok(None) = child.try_wait() {
            // SAFETY: the child has not been waited for, so its PID is still its own.
            unsafe { libc::kill(id as libc::pid_t, libc::SIGTERM) };
        }
        let deadline = Instant::now() + Duration::from_secs(3);
        while matches!(child.try_wait(), Ok(None)) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn pause(&mut self, time: Duration) {
        std::thread::sleep(time);
    }
}

/// The program of a query, as the person it names.
fn prepare(query: &Query) -> Command {
    let mut command = match &query.user {
        Some(user) if own_uid() != Some(user.uid) => {
            let mut c = Command::new("sudo");
            c.args(["-n", "-u", &user.name, "env"]);
            c.args(query.env.iter().map(|(k, v)| format!("{k}={v}")));
            c.arg(&query.program);
            c
        }
        _ => {
            let mut c = Command::new(&query.program);
            c.envs(query.env.iter().map(|(k, v)| (k, v)));
            c
        }
    };
    // Output is parsed, so it must not be translated.
    command.args(&query.args).env("LC_ALL", "C.UTF-8");
    command
}

fn ask(query: &Query) -> Result<Reply, String> {
    let mut child = prepare(query)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("could not start: {e}"))?;

    // Read in the background: a full pipe would otherwise stall the program.
    let stdout = collect(child.stdout.take());
    let stderr = collect(child.stderr.take());
    let deadline = Instant::now() + ANSWER_LIMIT;
    loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(status) => {
                // A program left behind in the background can keep the output open.
                let text = |t: Receiver<String>| {
                    t.recv_timeout(OUTPUT_LIMIT)
                        .map_err(|_| "its output never ended".to_string())
                };
                return Ok(Reply {
                    ok: status.success(),
                    stdout: text(stdout)?,
                    stderr: text(stderr)?,
                });
            }
            None if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            None => {
                // Safe for a question. Programs that touch drivers are left alone.
                if QUESTIONS.contains(&query.program.as_str()) {
                    let _ = child.kill();
                }
                return Err(format!(
                    "no answer after {} seconds",
                    ANSWER_LIMIT.as_secs()
                ));
            }
        }
    }
}

fn collect(pipe: Option<impl Read + Send + 'static>) -> Receiver<String> {
    let (send, receive) = channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = pipe.read_to_end(&mut bytes);
        }
        let _ = send.send(String::from_utf8_lossy(&bytes).into_owned());
    });
    receive
}

fn own_uid() -> Option<u32> {
    std::fs::metadata("/proc/self").ok().map(|m| m.uid())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_left_in_the_background_cannot_block_forever() {
        let start = Instant::now();
        // Missing output must not look like an empty answer.
        assert!(ask(&Query::new("sh", &["-c", "sleep 20 & echo done"])).is_err());
        assert!(start.elapsed() < Duration::from_secs(15));
    }

    #[test]
    fn a_read_only_system_cannot_change_anything() {
        let mut system = LiveSystem::read_only();
        let wait = Wait {
            every: Duration::ZERO,
            limit: Duration::ZERO,
        };
        // A path that could not matter even if the guard were broken.
        let path = std::env::temp_dir().join("dynamicgpu-must-not-exist");
        let result = system.write(path.to_str().unwrap(), "x", wait);
        assert!(matches!(result, Written::Failed(_)) && !path.exists());
        for program in ["modprobe", "nvidia-smi", "nvidia-modprobe", "sh"] {
            assert!(system.run(&Query::new(program, &["--version"])).is_err());
        }
        let stop = Query::new("systemctl", &["stop", "dynamicgpu-must-not-exist.service"]);
        assert!(system.run(&stop).is_err() && system.start(&stop).is_err());
    }

    #[test]
    fn a_started_program_ends_when_asked_although_signals_are_ignored() {
        let mut system = LiveSystem::physical();
        let id = system
            .start(&Query::new("timeout", &["30", "sleep", "30"]))
            .unwrap();
        let alive = |id| std::path::Path::new(&format!("/proc/{id}")).exists();
        assert!(alive(id));
        let start = Instant::now();
        system.end(id);
        assert!(!alive(id) && start.elapsed() < Duration::from_secs(2));
        // Unknown programs are left alone.
        system.end(1);
    }
}
