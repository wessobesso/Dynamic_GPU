//! What a switch is doing, kept on disk so a crash cannot hide it.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::device::DeviceGroup;
use super::system::System;
use crate::discovery::{sysfs, SystemRoot};
use crate::error::{Error, Result};

const VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Position {
    Host,
    /// Also what is left behind if DynamicGPU dies part-way.
    Moving,
    Vm,
    /// A switch ended somewhere unexpected. A person has to look at it.
    NeedsAttention,
    /// A kernel write is stuck.
    RebootRequired,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    pub version: u32,
    /// Kernel state does not survive a reboot, so neither does this record.
    pub boot_id: String,
    pub position: Position,
    /// The last milestone reached.
    pub milestone: String,
    pub devices: DeviceGroup,
    /// Driver services to start again once the GPU is back on Linux.
    #[serde(default)]
    pub paused: Vec<String>,
    pub updated_at: String,
}

pub fn boot_id(root: &SystemRoot) -> Option<String> {
    sysfs::read_optional(root.path("/proc/sys/kernel/random/boot_id"))
}

#[derive(Debug, Clone)]
pub struct StateStore {
    dir: PathBuf,
}

impl StateStore {
    pub fn new(dir: impl AsRef<Path>) -> Self {
        Self {
            dir: dir.as_ref().to_path_buf(),
        }
    }

    fn path(&self) -> PathBuf {
        self.dir.join("switch.json")
    }

    /// The record for this boot. One from an earlier boot no longer applies.
    pub fn load(&self, root: &SystemRoot) -> Result<Option<State>> {
        let path = self.path();
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(Error::io(&path, e)),
        };
        let state: State =
            serde_json::from_str(&text).map_err(|e| Error::parse(&path, e.to_string()))?;
        if state.version != VERSION {
            return Err(Error::parse(&path, "unsupported version"));
        }
        Ok(Some(state).filter(|s| Some(&s.boot_id) == boot_id(root).as_ref()))
    }

    pub fn save(&self, state: &State) -> Result<()> {
        write_json(&self.path(), state)
    }

    /// Held until dropped. Two switches can never overlap.
    pub fn lock(&self) -> Result<File> {
        fs::create_dir_all(&self.dir).map_err(|e| Error::io(&self.dir, e))?;
        let path = self.dir.join("lock");
        let file = File::create(&path).map_err(|e| Error::io(&path, e))?;
        file.try_lock()
            .map_err(|_| Error::Message("Another DynamicGPU command is already running.".into()))?;
        Ok(file)
    }

    /// Held until dropped: no switch is running, and none can start meanwhile.
    /// Needs only read access, so any user can take it. `None` if no switch
    /// has ever run.
    pub fn hold_shared(&self) -> Result<Option<File>> {
        let path = self.dir.join("lock");
        let file = match File::open(&path) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(Error::io(&path, e)),
        };
        match file.try_lock_shared() {
            Ok(()) => Ok(Some(file)),
            Err(std::fs::TryLockError::WouldBlock) => Err(Error::Message(
                "A switch is running right now. Wait for it to finish.".into(),
            )),
            Err(std::fs::TryLockError::Error(e)) => Err(Error::io(&path, e)),
        }
    }

    /// True while another DynamicGPU process is switching. Creates nothing.
    pub fn busy(&self) -> bool {
        File::open(self.dir.join("lock"))
            .is_ok_and(|f| matches!(f.try_lock_shared(), Err(std::fs::TryLockError::WouldBlock)))
    }

    /// Log files, oldest first.
    pub fn logs(&self) -> Vec<PathBuf> {
        let dir = self.dir.join("logs");
        let mut names = sysfs::list_dir_names(&dir).unwrap_or_default();
        names.sort();
        names.iter().map(|n| dir.join(n)).collect()
    }

    pub fn open_log(&self) -> Result<(PathBuf, File)> {
        let dir = self.dir.join("logs");
        fs::create_dir_all(&dir).map_err(|e| Error::io(&dir, e))?;
        let path = dir.join(format!("{}.log", crate::timestamp()));
        let file = File::options()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|e| Error::io(&path, e))?;
        Ok((path, file))
    }
}

/// Replace a file through a temporary one, so an interruption keeps the old version.
pub fn write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(dir).map_err(|e| Error::io(dir, e))?;
    let text = serde_json::to_string_pretty(value).map_err(|e| Error::Message(e.to_string()))?;
    let temporary = path.with_extension("json.new");
    let write = || -> std::io::Result<()> {
        let mut file = File::create(&temporary)?;
        file.write_all(text.as_bytes())?;
        file.write_all(b"\n")?;
        file.sync_all()?;
        fs::rename(&temporary, path)?;
        File::open(dir)?.sync_all()
    };
    write().map_err(|e| Error::io(path, e))
}

/// One switch in progress: the computer, the log and the saved state.
pub struct Run<'a> {
    pub system: &'a mut dyn System,
    store: &'a StateStore,
    state: State,
    log: Option<File>,
    lines: Vec<String>,
    echo: bool,
}

impl<'a> Run<'a> {
    pub fn new(
        system: &'a mut dyn System,
        store: &'a StateStore,
        boot_id: String,
        devices: DeviceGroup,
        log: Option<File>,
        echo: bool,
    ) -> Self {
        let state = State {
            version: VERSION,
            boot_id,
            position: Position::Moving,
            milestone: "start".into(),
            devices,
            paused: Vec::new(),
            updated_at: crate::timestamp(),
        };
        Self {
            system,
            store,
            state,
            log,
            lines: Vec::new(),
            echo,
        }
    }

    /// Never fails: a closed terminal or full disk must not interrupt a switch.
    pub fn log(&mut self, line: impl Into<String>) {
        let line = line.into();
        if let Some(file) = &mut self.log {
            let _ = writeln!(file, "{} {line}", crate::timestamp());
            let _ = file.sync_data();
        }
        if self.echo {
            let _ = writeln!(std::io::stdout(), "{line}");
        }
        self.lines.push(line);
    }

    /// Record progress before going on.
    pub fn milestone(&mut self, name: &str) -> Result<()> {
        self.state.milestone = name.into();
        self.log(format!("== {name}"));
        self.store_state()
    }

    /// Like [`Run::milestone`], once stopping would be worse than a missing record.
    pub fn passed(&mut self, name: &str) {
        if let Err(e) = self.milestone(name) {
            self.log(format!("Warning: progress could not be saved: {e}"));
        }
    }

    /// Services stopped for this move, by this run or the one before it.
    pub fn paused(&mut self) -> &mut Vec<String> {
        &mut self.state.paused
    }

    pub fn settle(&mut self, position: Position) -> Result<()> {
        self.state.position = position;
        self.store_state()
    }

    fn store_state(&mut self) -> Result<()> {
        self.state.updated_at = crate::timestamp();
        self.store.save(&self.state)
    }

    pub fn into_lines(self) -> Vec<String> {
        self.lines
    }
}
