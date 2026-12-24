use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::{Subcommand, ValueEnum};
use dynamicgpu_core::reset::discovery::discover_reset_capabilities;
use dynamicgpu_core::reset::executor::{execute_flr_test, ExecuteRequest};
use dynamicgpu_core::reset::preflight::run_preflight;
use dynamicgpu_core::reset::report::{
    first_flr_succeeded, generate_flr_plan, next_flr_index, plan_text, summary_text,
    write_baseline, write_flr_result, write_json, write_phase2_summary,
};
use dynamicgpu_core::reset::resources::{
    analyze_dependencies, investigate_resource_usage, resource_usage_text,
};
use dynamicgpu_core::reset::verification::verify_current_state;
use dynamicgpu_core::reset::{flr_confirmation_token, DEFAULT_AUDIO_PCI, DEFAULT_GPU_PCI};

#[derive(Subcommand, Debug)]
pub enum ResetCommands {
    /// Read-only reset method discovery
    Capabilities {
        #[arg(long)]
        json: Option<PathBuf>,
    },
    /// Read-only safety checks before any reset
    Preflight {
        #[arg(long)]
        json: Option<PathBuf>,
    },
    /// Generate the FLR plan, or execute one confirmed FLR cycle
    Test {
        /// Reset method. Only `flr` can be executed.
        #[arg(long, default_value = "flr")]
        method: String,
        /// Explicit confirmation token, e.g. RESET-FLR-0000:02:00.0
        #[arg(long)]
        confirm: Option<String>,
        /// Number of cycles. Values > 1 require a prior successful first FLR test.
        #[arg(long, default_value_t = 1)]
        cycles: u32,
        /// Write the generated plan JSON even when not executing
        #[arg(long)]
        plan_out: Option<PathBuf>,
    },
    /// Read-only post-reset / current-state verification
    Verify {
        #[arg(long)]
        json: Option<PathBuf>,
    },
    /// Write Phase 2 summary reports
    Report {
        #[arg(long, value_enum, default_value_t = ReportFormat::Text)]
        format: ReportFormat,
    },
    /// Read-only NVIDIA resource and dependency investigation
    Resources,
}

#[derive(Clone, Debug, ValueEnum)]
pub enum ReportFormat {
    Text,
    Json,
}

pub fn run(cmd: ResetCommands) -> Result<()> {
    // These diagnostics were written for one laptop and use its addresses.
    // Another computer may have an NVIDIA GPU at the same address.
    let is =
        |path: &str, want: &str| fs::read_to_string(path).is_ok_and(|text| text.trim() == want);
    let gpu = format!("/sys/bus/pci/devices/{DEFAULT_GPU_PCI}");
    if !is("/sys/class/dmi/id/product_name", "83NX")
        || !is(&format!("{gpu}/vendor"), "0x10de")
        || !is(&format!("{gpu}/device"), "0x2d59")
    {
        anyhow::bail!("These diagnostics only work on the reference laptop. Use: dynamicgpu check");
    }
    match cmd {
        ResetCommands::Capabilities { json } => cmd_capabilities(json),
        ResetCommands::Preflight { json } => cmd_preflight(json),
        ResetCommands::Test {
            method,
            confirm,
            cycles,
            plan_out,
        } => cmd_test(method, confirm, cycles, plan_out),
        ResetCommands::Verify { json } => cmd_verify(json),
        ResetCommands::Report { format } => cmd_report(format),
        ResetCommands::Resources => cmd_resources(),
    }
}

fn cmd_capabilities(json: Option<PathBuf>) -> Result<()> {
    let report = discover_reset_capabilities(DEFAULT_GPU_PCI, DEFAULT_AUDIO_PCI)
        .context("reset capability discovery failed")?;
    println!("DynamicGPU reset capabilities (read-only)");
    println!(
        "GPU {} [{}] driver={}",
        report.gpu_pci,
        report.gpu_vendor_device,
        report.gpu_driver.as_deref().unwrap_or("none")
    );
    println!(
        "Audio {} driver={}",
        report.audio_pci,
        report.audio_driver.as_deref().unwrap_or("none")
    );
    println!(
        "GPU reset node: {}  methods: {}",
        report.gpu_reset_node,
        report.gpu_reset_methods.join(", ")
    );
    println!(
        "FLR advertised: {}  bus advertised: {}",
        report.flr_advertised, report.bus_advertised
    );
    println!(
        "Original reset_method: {}",
        report.original_reset_method.as_deref().unwrap_or("(none)")
    );
    println!(
        "Parent bridge: {} methods={}",
        report.parent_bridge.as_deref().unwrap_or("unknown"),
        report.parent_bridge_reset_methods.join(", ")
    );
    println!(
        "Devices on GPU bus: {}",
        report.devices_on_gpu_bus.join(", ")
    );
    println!(
        "IOMMU group {}: {}",
        report
            .iommu_group
            .map(|g| g.to_string())
            .unwrap_or_else(|| "(none)".into()),
        report.iommu_members.join(", ")
    );
    println!();
    println!("Bus-reset safety (not executable):");
    for finding in &report.bus_reset_safety.findings {
        println!("  - {finding}");
    }
    println!(
        "  blocked: {}",
        report.bus_reset_safety.execution_blocked_reason
    );
    if let Some(path) = json {
        write_json(&path, &report)?;
        eprintln!("JSON written to {}", path.display());
    }
    Ok(())
}

fn cmd_preflight(json: Option<PathBuf>) -> Result<()> {
    let report = run_preflight(DEFAULT_GPU_PCI, DEFAULT_AUDIO_PCI).context("preflight failed")?;
    let _ = write_baseline();
    println!("DynamicGPU reset preflight (read-only)");
    println!("Passed: {}", report.passed);
    println!(
        "GPU driver={}  audio driver={}",
        report.gpu.driver.as_deref().unwrap_or("none"),
        report.audio.driver.as_deref().unwrap_or("none")
    );
    println!(
        "DRM card={} render={}",
        report.drm_card.as_deref().unwrap_or("none"),
        report.drm_render_node.as_deref().unwrap_or("none")
    );
    println!("GPU driving display: {}", report.gpu_driving_display);
    println!("Root: {}", report.privilege_root);
    if report.gpu_processes.is_empty() {
        println!("GPU processes: none detected");
    } else {
        println!("GPU processes:");
        for p in &report.gpu_processes {
            println!(
                "  pid={} comm={} source={} devices={}",
                p.pid,
                p.comm,
                p.source,
                p.devices.join(",")
            );
        }
    }
    if !report.blockers.is_empty() {
        println!("Blockers:");
        for b in &report.blockers {
            println!("  - {b}");
        }
    }
    if !report.warnings.is_empty() {
        println!("Warnings:");
        for w in &report.warnings {
            println!("  - {w}");
        }
    }
    println!("Baseline written to reports/phase2/baseline.json");
    if let Some(path) = json {
        write_json(&path, &report)?;
        eprintln!("JSON written to {}", path.display());
    }
    if !report.passed {
        std::process::exit(3);
    }
    Ok(())
}

fn cmd_test(
    method: String,
    confirm: Option<String>,
    cycles: u32,
    plan_out: Option<PathBuf>,
) -> Result<()> {
    if method == "bus" {
        let caps = discover_reset_capabilities(DEFAULT_GPU_PCI, DEFAULT_AUDIO_PCI)?;
        println!("Bus reset is not executable in Phase 2.");
        println!("{}", caps.bus_reset_safety.execution_blocked_reason);
        for finding in &caps.bus_reset_safety.findings {
            println!("  - {finding}");
        }
        write_json(
            "reports/phase2/bus-reset-safety.json",
            &caps.bus_reset_safety,
        )?;
        std::process::exit(2);
    }
    if method != "flr" {
        anyhow::bail!("unsupported reset method '{method}'; Phase 2 accepts only flr");
    }

    let plan = generate_flr_plan(DEFAULT_GPU_PCI, DEFAULT_AUDIO_PCI)?;
    print!("{}", plan_text(&plan));
    let plan_path = plan_out.unwrap_or_else(|| PathBuf::from("reports/phase2/flr-plan.json"));
    write_json(&plan_path, &plan)?;
    eprintln!("Plan written to {}", plan_path.display());

    if confirm.is_none() {
        println!();
        println!("No hardware operation was performed.");
        println!(
            "To execute one FLR cycle after preflight passes: sudo dynamicgpu reset test --method flr --confirm {}",
            flr_confirmation_token(DEFAULT_GPU_PCI)
        );
        return Ok(());
    }

    if cycles == 0 {
        anyhow::bail!("--cycles must be at least 1");
    }
    if cycles > 1 && !first_flr_succeeded() {
        anyhow::bail!(
            "repeated FLR cycles are allowed only after flr-test-01 succeeds; run a single confirmed cycle first"
        );
    }
    if cycles > 3 {
        anyhow::bail!(
            "Phase 2 allows at most 3 cycles in one invocation after the first successful test"
        );
    }

    // Never at the same time as a switch, and only while Linux has the GPU.
    #[cfg(feature = "reset-diagnostics")]
    let _lock = {
        use dynamicgpu_core::shared::record::{Position, StateStore};
        let store = StateStore::new(dynamicgpu_core::roles::DEFAULT_STATE_DIR);
        let lock = store.lock()?;
        let root = dynamicgpu_core::discovery::SystemRoot::live();
        if !matches!(
            store.load(&root)?.map(|s| s.position),
            None | Some(Position::Host)
        ) {
            anyhow::bail!("The GPU is not with Linux. See: dynamicgpu status");
        }
        lock
    };

    let first_index = next_flr_index();
    for n in 0..cycles {
        let index = first_index + n;
        if n > 0 && !first_flr_succeeded() {
            anyhow::bail!("stopping repeated cycles because the first FLR test has not succeeded");
        }
        let result = execute_flr_test(ExecuteRequest {
            gpu_pci: DEFAULT_GPU_PCI.into(),
            audio_pci: DEFAULT_AUDIO_PCI.into(),
            method: "flr".into(),
            confirm: confirm.clone(),
            cycle_index: index,
        })?;
        if !result.executed {
            println!("Cycle not executed.");
            if let Some(reason) = &result.refused_reason {
                println!("  {reason}");
            }
            std::process::exit(4);
        }
        let path = write_flr_result(&result)?;
        println!(
            "Cycle {} executed={} success={} report={}",
            index,
            result.executed,
            result.success,
            path.display()
        );
        if let Some(reason) = &result.refused_reason {
            println!("  {reason}");
        }
        if !result.success {
            let _ = write_phase2_summary();
            std::process::exit(4);
        }
    }
    let _ = write_phase2_summary();
    Ok(())
}

fn cmd_verify(json: Option<PathBuf>) -> Result<()> {
    let report =
        verify_current_state(DEFAULT_GPU_PCI, DEFAULT_AUDIO_PCI, None).context("verify failed")?;
    println!("DynamicGPU reset verify (read-only)");
    println!("PCIe device accessible: {}", report.pcie_device_accessible);
    println!("PCI IDs match: {}", report.pci_ids_match);
    println!("NVIDIA driver bound: {}", report.nvidia_driver_bound);
    println!("nvidia-smi lists GPU: {}", report.nvidia_smi_lists_gpu);
    println!(
        "NVIDIA driver initialized: {}",
        report.nvidia_driver_initialized
    );
    println!("GPU memory accessible: {}", report.gpu_memory_accessible);
    println!("Telemetry readable: {}", report.telemetry_readable);
    println!("GSP initialized: {}", report.gsp_initialized);
    println!(
        "WPR2 independently verified: {}",
        report.wpr2_cleared_independently_verified
    );
    println!("Audio bound: {}", report.audio_bound);
    println!("Overall operational: {}", report.overall_operational);
    for note in &report.wpr2_verification_notes {
        println!("  note: {note}");
    }
    if report.kernel_logs.has_relevant_failures() {
        println!("Kernel log failures detected:");
        for line in report
            .kernel_logs
            .wpr2_messages
            .iter()
            .chain(report.kernel_logs.gsp_init_failures.iter())
            .chain(report.kernel_logs.gpu_init_errors.iter())
        {
            println!("  {line}");
        }
    }
    if let Some(path) = json {
        write_json(&path, &report)?;
        eprintln!("JSON written to {}", path.display());
    }
    Ok(())
}

fn cmd_resources() -> Result<()> {
    let usage = investigate_resource_usage().context("resource investigation failed")?;
    let analysis = analyze_dependencies(&usage);
    write_json("reports/phase2/resource-usage.json", &usage)?;
    write_json("reports/phase2/dependency-analysis.json", &analysis)?;
    let text = resource_usage_text(&usage, &analysis);
    fs::write("reports/phase2/resource-usage.txt", &text)
        .context("failed to write resource-usage.txt")?;
    print!("{text}");
    eprintln!(
        "Wrote reports/phase2/resource-usage.json, resource-usage.txt, dependency-analysis.json"
    );
    Ok(())
}

fn cmd_report(format: ReportFormat) -> Result<()> {
    fs::create_dir_all("reports/phase2").ok();
    let _ = write_baseline();
    let summary = write_phase2_summary()?;
    match format {
        ReportFormat::Text => print!("{}", summary_text(&summary)),
        ReportFormat::Json => println!("{}", serde_json::to_string_pretty(&summary)?),
    }
    eprintln!("Wrote reports/phase2/phase2-summary.json and phase2-summary.txt");
    Ok(())
}
