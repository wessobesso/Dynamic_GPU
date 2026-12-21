mod hardware_cli;
mod menu_cli;
mod reset_cli;
mod run_cli;
mod setup_cli;

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use clap::{Args, Parser, Subcommand};
use dynamicgpu_core::{
    collect_report,
    discovery::SystemRoot,
    roles::DEFAULT_STATE_DIR,
    switching::{self, Direction},
    vm_guard,
};

/// The launcher reads this to tell the two builds apart.
const VERSION: &str = if cfg!(feature = "physical-switching") {
    concat!(env!("CARGO_PKG_VERSION"), " (hardware test build)")
} else {
    concat!(env!("CARGO_PKG_VERSION"), " (normal build)")
};

#[derive(Parser, Debug)]
#[command(
    name = "dynamicgpu",
    version = VERSION,
    about = "Move a discrete GPU between Linux and a virtual machine without a restart",
    after_help = "First use: sudo ./dynamicgpu in the project folder, or sudo dynamicgpu menu\n\
        with the installed package. It checks what is missing and asks you to\n\
        confirm which GPU stays with Linux and which one moves to the VM.\n\n\
        If something went wrong: dynamicgpu status"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Args, Debug)]
struct StateDir {
    /// Where the confirmed roles and the switch record are stored
    #[arg(long, default_value = DEFAULT_STATE_DIR)]
    state_dir: PathBuf,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Open the numbered menu (what ./dynamicgpu opens)
    Menu {
        #[command(flatten)]
        state: StateDir,
    },
    /// Show who has each GPU now, and what to do if something is wrong
    Status {
        #[arg(long)]
        json: bool,
        #[command(flatten)]
        state: StateDir,
    },
    /// Identify the CPU, GPUs, drivers and related devices
    Discover {
        #[arg(long)]
        json: bool,
    },
    /// Show, confirm or forget which GPU stays with Linux and which moves
    Roles {
        #[command(subcommand)]
        command: Option<hardware_cli::RolesCommand>,
        /// Where the confirmed roles are stored
        #[arg(long, global = true, default_value = DEFAULT_STATE_DIR)]
        state_dir: PathBuf,
    },
    /// Show which implementations fit this computer and what blocks switching
    Check {
        #[arg(long)]
        json: bool,
        #[command(flatten)]
        state: StateDir,
    },
    /// Check the system's configuration, or manage DynamicGPU's own files
    Setup {
        #[command(subcommand)]
        command: Option<setup_cli::SetupCommand>,
        #[arg(long, global = true, default_value = DEFAULT_STATE_DIR)]
        state_dir: PathBuf,
    },
    /// Hand the primary GPU to the VM side (normal builds can only check)
    SwitchToVm(hardware_cli::SwitchArgs),
    /// Return the primary GPU to Linux (normal builds can only check)
    SwitchToHost(hardware_cli::SwitchArgs),
    /// Start one program on the primary GPU while Linux has it
    #[command(after_help = "Example: dynamicgpu run -- vkcube\n\n\
        Run it as yourself, not with sudo. Exit codes: the program's own, or 125 if\n\
        DynamicGPU refused, 126 if the program could not run, 127 if it was not found.")]
    Run(run_cli::RunArgs),
    /// Show whether sleep is blocked, or repair the block by hand
    Sleep {
        #[command(subcommand)]
        command: Option<hardware_cli::SleepCommand>,
        #[arg(long, global = true, default_value = DEFAULT_STATE_DIR)]
        state_dir: PathBuf,
    },
    /// Show the log of the last switch
    Logs {
        /// List all logs instead
        #[arg(long)]
        list: bool,
        #[command(flatten)]
        state: StateDir,
    },
    /// Save a redacted hardware snapshot to a new file, for use in tests
    Capture {
        #[arg(long, short)]
        output: PathBuf,
        #[arg(long, default_value = "Hardware snapshot")]
        description: String,
    },
    /// Used by libvirt: may the VM on standard input start? Changes nothing
    #[command(hide = true)]
    VmGuard {
        #[command(flatten)]
        state: StateDir,
    },
    /// Detailed NVIDIA report from the first project phase
    #[command(hide = true)]
    Diagnostics {
        /// Output format
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
        /// Write report to file (default: stdout)
        #[arg(long, short)]
        output: Option<PathBuf>,
    },
    /// Reset diagnostics for the reference laptop only
    #[command(subcommand, hide = true)]
    Reset(reset_cli::ResetCommands),
}

#[derive(Clone, Debug, clap::ValueEnum)]
enum OutputFormat {
    Text,
    Json,
}

fn main() -> Result<()> {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => usage_error(error),
    };
    match cli.command {
        Commands::Menu { state } => menu_cli::cmd_menu(&state.state_dir),
        Commands::Status { json, state } => hardware_cli::cmd_status(json, &state.state_dir),
        Commands::Discover { json } => hardware_cli::cmd_discover(json),
        Commands::Roles { command, state_dir } => hardware_cli::cmd_roles(command, &state_dir),
        Commands::Check { json, state } => hardware_cli::cmd_check(json, &state.state_dir),
        Commands::Setup { command, state_dir } => setup_cli::cmd_setup(command, &state_dir),
        Commands::SwitchToVm(args) => hardware_cli::cmd_switch(Direction::ToVm, &args),
        Commands::SwitchToHost(args) => hardware_cli::cmd_switch(Direction::ToHost, &args),
        Commands::Run(args) => run_cli::cmd_run(args),
        Commands::Sleep { command, state_dir } => hardware_cli::cmd_sleep(command, &state_dir),
        Commands::Logs { list, state } => hardware_cli::cmd_logs(list, &state.state_dir),
        Commands::Capture {
            output,
            description,
        } => hardware_cli::cmd_capture(output, description),
        Commands::VmGuard { state } => cmd_vm_guard(&state.state_dir),
        Commands::Diagnostics { format, output } => cmd_diagnostics(format, output),
        Commands::Reset(cmd) => reset_cli::run(cmd),
    }
}

/// A switch command in JSON mode answers even a wrong command line in JSON.
fn usage_error(error: clap::Error) -> ! {
    use clap::error::ErrorKind;
    let args: Vec<String> = std::env::args().skip(1).collect();
    let direction = match args.first().map(String::as_str) {
        Some("switch-to-vm") => Some(Direction::ToVm),
        Some("switch-to-host") => Some(Direction::ToHost),
        _ => None,
    };
    let quiet = matches!(
        error.kind(),
        ErrorKind::DisplayHelp
            | ErrorKind::DisplayVersion
            | ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand
    );
    match direction {
        Some(direction) if !quiet && args.iter().any(|a| a == "--json") => {
            let text = error.render().to_string();
            let message = text
                .lines()
                .next()
                .unwrap_or("The command line could not be understood.")
                .trim_start_matches("error: ")
                .to_string();
            let response = switching::automation::Response::usage(direction, message);
            println!("{}", response.to_json());
            std::process::exit(response.exit_code);
        }
        _ => error.exit(),
    }
}

fn cmd_vm_guard(state_dir: &Path) -> Result<()> {
    let mut definition = String::new();
    std::io::stdin()
        .read_to_string(&mut definition)
        .context("the VM's definition could not be read")?;
    vm_guard::allow_start(&SystemRoot::live(), state_dir, &definition).map_err(anyhow::Error::msg)
}

fn cmd_diagnostics(format: OutputFormat, output: Option<PathBuf>) -> Result<()> {
    let report = collect_report().context("failed to collect diagnostic report")?;
    let body = match format {
        OutputFormat::Text => report.to_text(),
        OutputFormat::Json => report.to_json_pretty()?,
    };
    match output {
        Some(path) => {
            fs::write(&path, &body)
                .with_context(|| format!("failed to write {}", path.display()))?;
            eprintln!("Report written to {}", path.display());
        }
        None => print!("{body}"),
    }
    Ok(())
}
