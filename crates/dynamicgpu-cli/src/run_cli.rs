//! `dynamicgpu run`: start one program on the primary GPU while Linux has it.

use std::ffi::OsString;
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{exit, Command};

use clap::Args;
use dynamicgpu_core::{
    discovery::SystemRoot, offload, roles::DEFAULT_STATE_DIR, shared::record::StateStore,
};

// The exit codes of env(1), so that the program's own codes stay recognisable.
const REFUSED: i32 = 125;
const CANNOT_RUN: i32 = 126;
const NOT_FOUND: i32 = 127;

#[derive(Args, Debug)]
pub struct RunArgs {
    /// Where the confirmed roles and the switch record are stored
    #[arg(long, default_value = DEFAULT_STATE_DIR)]
    state_dir: PathBuf,
    /// The program and its arguments, passed on unchanged
    #[arg(
        required = true,
        trailing_var_arg = true,
        allow_hyphen_values = true,
        value_name = "PROGRAM"
    )]
    command: Vec<OsString>,
}

/// Becomes the program, so its exit status and signals are its own. Returns
/// only if it cannot start.
pub fn cmd_run(args: RunArgs) -> ! {
    if std::fs::metadata("/proc/self").is_ok_and(|m| m.uid() == 0) {
        refuse("Start programs as yourself, not with sudo: a program run as root cannot use your desktop.");
    }
    // Released when the program starts, and not before: a switch that began in
    // between could not see it yet.
    let _no_switch = StateStore::new(&args.state_dir)
        .hold_shared()
        .unwrap_or_else(|e| refuse(&e.to_string()));
    let launch =
        offload::prepare(&SystemRoot::live(), &args.state_dir).unwrap_or_else(|why| refuse(&why));

    let (program, arguments) = args.command.split_first().expect("clap requires a program");
    let mut command = Command::new(program);
    command.args(arguments);
    launch.apply(&mut command);
    let error = command.exec();
    let code = match error.kind() {
        std::io::ErrorKind::NotFound => NOT_FOUND,
        _ => CANNOT_RUN,
    };
    eprintln!(
        "dynamicgpu run: {} could not be started: {error}",
        program.to_string_lossy()
    );
    exit(code)
}

fn refuse(why: &str) -> ! {
    eprintln!("dynamicgpu run: {why}");
    exit(REFUSED)
}
