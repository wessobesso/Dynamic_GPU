mod reset_cli;

use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use dynamicgpu_core::collect_report;

#[derive(Parser, Debug)]
#[command(
    name = "dynamicgpu",
    about = "DynamicGPU — GPU ownership and passthrough management",
    long_about = "Phase 1 discovery remains read-only.\n\
                  Phase 2 adds reset diagnostics. Hardware FLR requires explicit confirmation."
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Show current GPU ownership summary
    Status,
    /// Detailed hardware inspection (human-readable)
    Inspect {
        /// Also write JSON to this path
        #[arg(long)]
        json: Option<PathBuf>,
    },
    /// Full Phase 1 diagnostic report
    Diagnostics {
        /// Output format
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
        /// Write report to file (default: stdout)
        #[arg(long, short)]
        output: Option<PathBuf>,
    },
    /// Phase 2 reset diagnostics
    #[command(subcommand)]
    Reset(reset_cli::ResetCommands),
    /// Show project phase / capability info
    Config,
    /// Placeholder — Phase 3+
    #[command(hide = true)]
    Host,
    /// Placeholder — Phase 5+
    #[command(subcommand)]
    Vm(VmCommands),
    /// Placeholder — Phase 3+
    #[command(hide = true)]
    SwitchToHost,
    /// Placeholder — Phase 5+
    #[command(hide = true)]
    SwitchToVm,
    /// Placeholder — future logging subsystem
    #[command(hide = true)]
    Logs,
}

#[derive(Subcommand, Debug)]
enum VmCommands {
    Start,
    Stop,
}

#[derive(Clone, Debug, clap::ValueEnum)]
enum OutputFormat {
    Text,
    Json,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Commands::Status => cmd_status(),
        Commands::Inspect { json } => cmd_inspect(json),
        Commands::Diagnostics { format, output } => cmd_diagnostics(format, output),
        Commands::Reset(cmd) => reset_cli::run(cmd),
        Commands::Config => cmd_config(),
        Commands::Host
        | Commands::SwitchToHost
        | Commands::SwitchToVm
        | Commands::Logs
        | Commands::Vm(_) => {
            eprintln!(
                "This command is not available yet.\n\
                 Phase 2 covers reset diagnostics only; VFIO binding and VM switching come later."
            );
            std::process::exit(2);
        }
    }
}

fn cmd_status() -> Result<()> {
    let report = collect_report().context("failed to collect diagnostic report")?;
    println!("DynamicGPU status (Phase 1 discovery + Phase 2 reset diagnostics)");
    println!(
        "Host: {} | kernel {}",
        report.host.os_pretty_name.as_deref().unwrap_or("?"),
        report.host.kernel_release
    );
    println!(
        "IOMMU: {} | vfio-pci: {}",
        if report.host.iommu_enabled {
            "groups present"
        } else {
            "not present"
        },
        report.vfio_pci_available
    );
    println!();
    if report.gpu_targets.is_empty() {
        println!("No NVIDIA GPU targets found.");
    }
    for t in &report.gpu_targets {
        println!("GPU {} [{}]", t.address, t.vendor_device);
        println!(
            "  owner: {:?} | driver: {}",
            t.owner,
            t.driver.as_deref().unwrap_or("(unbound)")
        );
        println!(
            "  IOMMU group {} | reset: {}",
            t.iommu_group
                .map(|g| g.to_string())
                .unwrap_or_else(|| "(none)".into()),
            if t.reset_methods.is_empty() {
                "(none)".into()
            } else {
                t.reset_methods.join(", ")
            }
        );
        if let Some(audio) = &t.audio_function {
            println!(
                "  audio: {audio} ({})",
                t.audio_driver.as_deref().unwrap_or("unbound")
            );
        }
        println!("  DRM: {}", t.drm_card.as_deref().unwrap_or("(none)"));
    }
    println!();
    println!(
        "NVIDIA modules: {} | /dev/nvidia*: {}",
        if report.nvidia.loaded_modules.is_empty() {
            "(none)".into()
        } else {
            report.nvidia.loaded_modules.join(", ")
        },
        if report.nvidia.device_nodes_present.is_empty() {
            "absent"
        } else {
            "present"
        }
    );
    if !report.warnings.is_empty() {
        println!();
        println!("Warnings: {}", report.warnings.len());
        for w in report.warnings.iter().take(5) {
            println!("  ! {w}");
        }
        if report.warnings.len() > 5 {
            println!("  … (run `dynamicgpu diagnostics` for full list)");
        }
    }
    Ok(())
}

fn cmd_inspect(json: Option<PathBuf>) -> Result<()> {
    let report = collect_report().context("failed to collect diagnostic report")?;
    print!("{}", report.to_text());
    if let Some(path) = json {
        fs::write(&path, report.to_json_pretty()?)
            .with_context(|| format!("failed to write {}", path.display()))?;
        eprintln!("JSON written to {}", path.display());
    }
    Ok(())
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

fn cmd_config() -> Result<()> {
    println!("DynamicGPU configuration");
    println!("  phase:         2 — reset diagnostics");
    println!("  core crate:    dynamicgpu-core");
    println!("  discovery:     read-only (Phase 1 preserved)");
    println!("  reset inspect: read-only");
    println!("  reset test:    FLR only, confirmation + root + passing preflight required");
    println!("  bus reset:     not executable");
    println!("  VFIO/VM:       not implemented");
    println!();
    println!("CLI surface:");
    println!("  dynamicgpu status");
    println!("  dynamicgpu inspect");
    println!("  dynamicgpu diagnostics");
    println!("  dynamicgpu reset capabilities");
    println!("  dynamicgpu reset preflight");
    println!("  dynamicgpu reset test --method flr");
    println!("  dynamicgpu reset verify");
    println!("  dynamicgpu reset report");
    println!("  dynamicgpu reset resources");
    println!("  dynamicgpu config");
    Ok(())
}
