//! `status`, `discover`, `roles`, `check`, `capture`, `logs` and the switch commands.
//!
//! Only `change` and `change_json` can change a device, and only as root, after
//! an explicit "yes" or authorization.

use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use clap::{Args, Subcommand};
use dynamicgpu_core::capture;
use dynamicgpu_core::discovery::SystemRoot;
use dynamicgpu_core::hardware::{self, Gpu, GpuKind, Inventory, Relation};
use dynamicgpu_core::live::LiveSystem;
use dynamicgpu_core::role_setup::{self, Confirmation};
use dynamicgpu_core::roles::{self, RoleStore, Suggestion, DEFAULT_STATE_DIR};
use dynamicgpu_core::selection::{self, Part, Registry, Selection, Status};
use dynamicgpu_core::shared::record::{Position, StateStore};
use dynamicgpu_core::sleep;
use dynamicgpu_core::status::{self, Owner, Role};
use dynamicgpu_core::switching::automation::{self, Permit, Response};
use dynamicgpu_core::switching::{switch, Direction, Outcome, Request};

use crate::menu_cli::is_root;

const NEEDS_ROOT: &str = "Moving a GPU needs root.";

#[derive(Subcommand, Debug)]
pub enum RolesCommand {
    /// Show the suggested and saved GPU roles
    Show,
    /// Review the GPU roles and save them after you type "yes"
    Confirm {
        /// PCI address of the GPU that keeps the Linux desktop
        #[arg(long, requires = "primary")]
        host: Option<String>,
        /// PCI address of the GPU that moves to the VM
        #[arg(long, requires = "host")]
        primary: Option<String>,
    },
    /// Delete the saved GPU roles, which blocks switching
    Forget,
}

#[derive(Subcommand, Debug)]
pub enum SleepCommand {
    /// Show whether sleep is blocked and why. Changes nothing
    Show,
    /// Block sleep while the GPU is away from Linux, if the block is missing
    Block,
    /// Remove a leftover block. Refused unless the GPU is verifiably with Linux
    Allow,
}

pub fn discover() -> Result<Inventory> {
    hardware::discover(&SystemRoot::live()).context("hardware discovery failed")
}

pub fn cmd_discover(json: bool) -> Result<()> {
    let inventory = discover()?;
    if json {
        println!("{}", serde_json::to_string_pretty(&inventory)?);
        return Ok(());
    }
    let text = |v: &Option<String>| v.clone().unwrap_or_else(|| "unknown".into());
    let m = &inventory.machine;
    println!("Computer:  {} {}", text(&m.vendor), text(&m.version));
    println!("Firmware:  {}", text(&m.firmware_version));
    println!("System:    {}, kernel {}", text(&m.os), text(&m.kernel));
    println!(
        "CPU:       {} ({})",
        text(&inventory.cpu.model),
        inventory.cpu.vendor
    );
    println!(
        "IOMMU:     {}",
        if inventory.iommu.active {
            format!("active, {} groups", inventory.iommu.groups.len())
        } else {
            "not active".into()
        }
    );
    for gpu in &inventory.gpus {
        println!();
        print_gpu(gpu);
    }
    if inventory.gpus.is_empty() {
        println!("\nNo Intel, AMD or NVIDIA GPU found.");
    }
    for other in &inventory.other_displays {
        println!("\nIgnored display device: {other}");
    }
    for note in &inventory.notes {
        println!("\nNote: {note}");
    }
    Ok(())
}

fn print_gpu(gpu: &Gpu) {
    let kind = match gpu.kind {
        GpuKind::Integrated => "integrated",
        GpuKind::Discrete => "discrete",
        GpuKind::Unknown => "unknown type",
    };
    println!("{}", gpu.name());
    println!("  Address:   {}", gpu.address());
    println!("  Type:      {kind} ({})", gpu.kind_reason);
    println!(
        "  Driver:    {}",
        gpu.pci.driver.as_deref().unwrap_or("none")
    );
    println!(
        "  IOMMU:     {}",
        gpu.pci
            .iommu_group
            .map_or("no group".into(), |g| format!("group {g}"))
    );
    println!(
        "  Resets:    {}",
        if gpu.reset_methods.is_empty() {
            "none offered".into()
        } else {
            format!("{} (offered, not tested)", gpu.reset_methods.join(", "))
        }
    );
    let active = gpu.display.active();
    println!(
        "  Screens:   {}",
        if active.is_empty() {
            "none active".into()
        } else {
            active
                .iter()
                .map(|c| c.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        }
    );
    for d in &gpu.related {
        println!(
            "  Related:   {} {} ({}, {})",
            d.address,
            d.kind,
            d.driver.as_deref().unwrap_or("no driver"),
            match d.relation {
                Relation::SameDevice => "part of this GPU",
                Relation::SameCard => "on the same card",
                Relation::SharedIommuGroup => "unrelated, shares an IOMMU group",
                Relation::LinkedElsewhere => "separate device that depends on this GPU",
            }
        );
    }
    for problem in &gpu.isolation_problems {
        println!("  Cannot move: {problem}");
    }
    for user in &gpu.usage.users {
        println!(
            "  In use by: {} (PID {}) via {}",
            user.name,
            user.pid,
            user.nodes.join(", ")
        );
    }
    if !gpu.usage.complete {
        println!(
            "  Usage:     incomplete; {} processes could not be inspected without root",
            gpu.usage.uninspected
        );
    } else if gpu.usage.users.is_empty() {
        println!("  Usage:     no process is using it");
    }
}

pub fn cmd_roles(command: Option<RolesCommand>, state_dir: &Path) -> Result<()> {
    let inventory = discover()?;
    let store = RoleStore::new(state_dir);
    match command.unwrap_or(RolesCommand::Show) {
        RolesCommand::Show => show_roles(&inventory, &store),
        RolesCommand::Forget => {
            let root = SystemRoot::live();
            role_setup::may_change(&root, state_dir).map_err(anyhow::Error::msg)?;
            let forgotten = match store.path().exists() {
                true => role_setup::forget(&root, state_dir).map_err(anyhow::Error::msg)?,
                false => false,
            };
            match forgotten {
                true => println!("The saved GPU roles were deleted."),
                false => println!("No roles were saved."),
            }
            Ok(())
        }
        RolesCommand::Confirm { host, primary } => {
            let root = SystemRoot::live();
            role_setup::may_change(&root, state_dir).map_err(anyhow::Error::msg)?;
            let roles = match host.zip(primary) {
                Some((host, primary)) => roles::choose(&inventory, &host, &primary)?,
                None => match roles::suggest(&inventory) {
                    Suggestion::Suggested { roles, reason } => {
                        println!("Suggested because {reason}.\n");
                        roles
                    }
                    Suggestion::Ambiguous { reason } => bail!(
                        "{reason}\nChoose with: dynamicgpu roles confirm --host <address> --primary <address>"
                    ),
                    Suggestion::Unsupported { reason } => bail!(reason),
                },
            };
            let (stdin, stdout) = (std::io::stdin(), std::io::stdout());
            let mut out = stdout.lock();
            role_setup::write_roles(&mut out, roles)?;
            match role_setup::confirm(&root, state_dir, roles, &mut stdin.lock(), &mut out)? {
                Confirmation::Saved(_) | Confirmation::Declined => Ok(()),
                Confirmation::Failed(why) => bail!(why),
            }
        }
    }
}

pub fn cmd_status(json: bool, state_dir: &Path) -> Result<()> {
    let status = status::read(&SystemRoot::live(), state_dir)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&status)?);
    } else {
        print_status(&status);
    }
    Ok(())
}

fn print_status(s: &status::Status) {
    for gpu in &s.gpus {
        let role = match gpu.role {
            Role::Host => "Host GPU",
            Role::Primary => "Primary GPU",
            Role::Unconfirmed => "GPU (role not confirmed)",
        };
        let owner = match gpu.owner {
            Owner::Linux => "Linux",
            Owner::Vfio => "VFIO, ready for a VM",
            Owner::Vm => "a VM, through VFIO",
            Owner::Mixed => "split between Linux and VFIO",
            Owner::Nobody => "nobody; it has no usable driver",
        };
        println!("{role}: {}", gpu.name);
        println!("  Owner:   {owner}");
        for (address, kind, driver) in &gpu.drivers {
            let driver = driver.as_deref().unwrap_or("no driver");
            println!("  Device:  {address} {kind} ({driver})");
        }
        if gpu.role != Role::Host {
            for user in &gpu.users {
                println!(
                    "  In use:  {} (PID {}): {}",
                    user.name,
                    user.pid,
                    match gpu.owner {
                        Owner::Linux => user.holder.note(),
                        _ => "through VFIO",
                    }
                );
            }
            if !gpu.usage_complete {
                println!("  In use:  not fully known; run as root to see every program");
            }
        }
        if gpu.role == Role::Primary {
            for program in &s.started.programs {
                println!(
                    "  Started: {} (PID {}), with dynamicgpu run",
                    program.name, program.pid
                );
            }
        }
        println!();
    }
    let recorded = match s.recorded {
        _ if s.switching_now => "running now",
        None => "none since the computer started",
        Some(Position::Host) => "the GPU is with Linux",
        Some(Position::Vm) => "the GPU is on the VM side",
        Some(Position::Moving) => "interrupted",
        Some(Position::NeedsAttention) => "ended with a problem",
        Some(Position::RebootRequired) => "a driver got stuck",
    };
    println!("Last switch: {recorded}");
    println!("Sleep:       {}", sleep_line(&s.sleep));
    if let (true, Some(step)) = (s.problem, &s.milestone) {
        println!("Last step:   {step}");
    }
    if let Some(log) = &s.last_log {
        println!("Log:         {}", log.display());
    }
    if !s.advice.is_empty() {
        println!("\n{}", if s.problem { "What to do:" } else { "Next:" });
        for line in &s.advice {
            println!("  - {line}");
        }
    }
}

fn sleep_line(s: &status::Sleep) -> String {
    match (s.blocked, s.reason) {
        (true, Some(why)) => format!("blocked, because {why}"),
        (true, None) => "blocked, but no longer needed".into(),
        (false, Some(why)) => format!("NOT BLOCKED, although {why}"),
        (false, None) => "allowed (the GPU is with Linux; blocked while it is away)".into(),
    }
}

pub fn cmd_sleep(command: Option<SleepCommand>, state_dir: &Path) -> Result<()> {
    match command.unwrap_or(SleepCommand::Show) {
        SleepCommand::Show => {
            let status = status::read(&SystemRoot::live(), state_dir)?;
            println!("Sleep: {}", sleep_line(&status.sleep));
        }
        SleepCommand::Block => {
            sleep::block(&mut LiveSystem::read_only(), state_dir).map_err(anyhow::Error::msg)?;
            println!("Sleep is blocked until the GPU is back on Linux or the computer restarts.");
        }
        SleepCommand::Allow => {
            sleep::allow(&SystemRoot::live(), state_dir).map_err(anyhow::Error::msg)?;
            println!("The GPU is with Linux. Sleep is allowed.");
        }
    }
    Ok(())
}

pub fn cmd_logs(list: bool, state_dir: &Path) -> Result<()> {
    let logs = StateStore::new(state_dir).logs();
    if list {
        for path in &logs {
            println!("{}", path.display());
        }
    }
    match logs.last() {
        None => println!("There are no switch logs yet."),
        Some(path) if !list => {
            println!("{}\n", path.display());
            let text = std::fs::read_to_string(path)
                .with_context(|| format!("could not read {}", path.display()))?;
            print!("{text}");
        }
        Some(_) => {}
    }
    Ok(())
}

fn show_roles(inventory: &Inventory, store: &RoleStore) -> Result<()> {
    match store.load() {
        Ok(Some(saved)) => match saved.resolve(inventory) {
            Ok(roles) => {
                println!("Confirmed on {}:", saved.confirmed_at);
                role_setup::write_roles(&mut std::io::stdout(), roles)?;
                return Ok(());
            }
            Err(reason) => println!("{reason}\n"),
        },
        Ok(None) => println!("No roles have been confirmed yet.\n"),
        Err(e) => println!("The saved roles cannot be used: {e}\n"),
    }
    match roles::suggest(inventory) {
        Suggestion::Suggested { roles, reason } => {
            println!("Suggested because {reason}:");
            role_setup::write_roles(&mut std::io::stdout(), roles)?;
            println!("\nTo accept: sudo dynamicgpu roles confirm");
        }
        Suggestion::Ambiguous { reason } => {
            println!("{reason}");
            for gpu in &inventory.gpus {
                println!("  {}  {}", gpu.address(), gpu.name());
            }
            println!(
                "\nTo choose: sudo dynamicgpu roles confirm --host <address> --primary <address>"
            );
        }
        Suggestion::Unsupported { reason } => println!("{reason}"),
    }
    Ok(())
}

pub fn cmd_check(json: bool, state_dir: &Path) -> Result<()> {
    let inventory = discover()?;
    let saved = match RoleStore::new(state_dir).load() {
        Ok(saved) => saved,
        Err(e) => {
            eprintln!("The saved roles cannot be used: {e}\n");
            None
        }
    };
    let result = selection::select(&inventory, saved.as_ref(), &Registry::current());
    if json {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else {
        print_selection(&inventory, &result);
    }
    Ok(())
}

fn print_selection(inventory: &Inventory, s: &Selection) {
    let name = |address: &Option<String>| {
        address
            .as_deref()
            .and_then(|a| inventory.gpu(a))
            .map_or("undecided".to_string(), Gpu::name)
    };
    let confirmed = if s.roles_confirmed {
        "confirmed"
    } else {
        "not confirmed"
    };
    println!("Host GPU:     {}", name(&s.host));
    println!("Primary GPU:  {}", name(&s.primary));
    println!("Roles:        {confirmed}\n");
    println!("Implementations that fit this computer:");
    for m in &s.matches {
        let part = match m.part {
            Part::Platform => "Platform: ",
            Part::Host => "Host GPU: ",
            Part::Switching => "Switching:",
        };
        match (m.implementation, m.available) {
            (None, _) => println!("  {part} none"),
            (Some(v), true) => println!("  {part} {v}"),
            (Some(v), false) if m.simulated => println!("  {part} {v} (simulated only)"),
            (Some(v), false) => println!("  {part} {v} (not written yet)"),
        }
    }
    let status = match s.status {
        Status::Unsupported => "not supported",
        Status::RolesUnclear => "GPU roles are unclear",
        Status::NotImplemented => "not ready for real hardware yet",
        Status::ActionNeeded => "something needs changing first",
        Status::RolesUnconfirmed => "waiting for you to confirm the GPU roles",
        Status::RevalidationRequired => "must be verified again",
        Status::Experimental => "this GPU vendor is not supported yet",
        Status::Unverified => "not verified on this hardware",
        Status::Verified => "verified",
    };
    println!("\nStatus:       {status}");
    println!(
        "Switching:    {}",
        match s.status {
            Status::Verified => "allowed",
            Status::Unverified | Status::RevalidationRequired =>
                "allowed, but not verified on this exact hardware",
            Status::Experimental => "not supported yet (testing only: --trial)",
            _ => "blocked",
        }
    );
    if !s.reasons.is_empty() {
        println!("\nReasons:");
        for reason in &s.reasons {
            println!("  - {reason}");
        }
    }
    if s.verified_with_scripts {
        println!("\nThis hardware was verified with the older switching scripts.");
        if s.changes.is_empty() {
            println!("Kernel, driver and firmware versions are the same as then.");
        }
    }
    if !s.changes.is_empty() {
        println!("Changed since verification:");
        for c in &s.changes {
            println!(
                "  - {}: {} -> {}",
                c.item,
                c.verified,
                c.current.as_deref().unwrap_or("cannot be read now")
            );
        }
    }
}

pub fn cmd_capture(output: PathBuf, description: String) -> Result<()> {
    let root = SystemRoot::live();
    let inventory = discover()?;
    let fixture = capture::capture(&root, &inventory, &description)?;
    let mut file = std::fs::File::create_new(&output)
        .with_context(|| format!("could not create {}", output.display()))?;
    writeln!(file, "{}", serde_json::to_string_pretty(&fixture)?)?;
    println!(
        "Saved to {}. Serial numbers, the GPU UUID, the hostname and running processes are left out.",
        output.display()
    );
    println!("Read it before sharing it.");
    Ok(())
}

#[derive(Args, Debug)]
pub struct SwitchArgs {
    /// Run every check, then stop. Changes nothing
    #[arg(long)]
    check: bool,
    /// Test GPUs that are not supported yet (AMD, Intel), at your own risk
    #[arg(long)]
    trial: bool,
    /// Use another location. Only for --check
    #[arg(long, default_value = DEFAULT_STATE_DIR)]
    state_dir: PathBuf,
    /// For programs: never ask, and print one JSON object for every outcome
    #[arg(long)]
    pub json: bool,
    /// With --json: allow the switch of this GPU without a terminal, as
    /// <command>:<primary GPU address>, e.g. switch-to-vm:0000:01:00.0
    #[arg(long, value_name = "AUTHORIZATION", requires = "json")]
    authorize: Option<String>,
}

/// The interface for programs: no questions, and only JSON on standard output.
pub fn cmd_switch_json(direction: Direction, args: &SwitchArgs) -> ! {
    // The response reports a panic itself; nothing else may reach the terminal.
    std::panic::set_hook(Box::new(|_| {}));
    let registry = Registry::current();
    let request = Request {
        direction,
        registry: &registry,
        state_dir: &args.state_dir,
        trial: args.trial,
        check_only: args.check,
        echo: false,
        authorized_gpu: None,
    };
    let permit = automation::permit(direction, args.check, args.authorize.as_deref());
    let response = match (&permit, args.check) {
        // A refused permit, or a check: neither can change anything.
        (Permit::Refused(..), _) | (_, true) => {
            automation::run(&mut LiveSystem::read_only(), &request, &permit)
        }
        _ => change_json(&request, &permit),
    };
    println!("{}", response.to_json());
    std::process::exit(response.exit_code);
}

fn change_json(request: &Request<'_>, permit: &Permit) -> Response {
    // The lock lives there, so another location could allow two switches at once.
    if request.state_dir != Path::new(DEFAULT_STATE_DIR) {
        return Response::usage(
            request.direction,
            "--state-dir can only be used with --check.",
        );
    }
    if !is_root() {
        return Response::refused(
            request.direction,
            request.trial,
            permit,
            "needs_root",
            NEEDS_ROOT,
        );
    }
    let _awake = match StayAwake::start() {
        Ok(awake) => awake,
        Err(e) => {
            return Response::refused(
                request.direction,
                request.trial,
                permit,
                "system",
                e.to_string(),
            )
        }
    };
    automation::run(&mut LiveSystem::physical(), request, permit)
}

pub fn cmd_switch(direction: Direction, args: &SwitchArgs) -> Result<()> {
    if args.json {
        cmd_switch_json(direction, args);
    }
    let request = Request {
        direction,
        registry: &Registry::current(),
        state_dir: &args.state_dir,
        trial: args.trial,
        check_only: args.check,
        echo: true,
        authorized_gpu: None,
    };
    let report = if args.check {
        switch(&mut LiveSystem::read_only(), &request)
    } else {
        change(&request)?
    };
    match report.outcome {
        Outcome::Ready => println!("Every check passed. Nothing was changed."),
        Outcome::Completed => {
            println!("Done.");
            for note in &report.reasons {
                println!("Note: {note}");
            }
        }
        other => {
            let headline = match other {
                Outcome::RolledBack => "The switch failed. The GPU is back on Linux.",
                Outcome::NeedsAttention => "The switch failed and the GPU needs attention.",
                Outcome::RebootRequired => "A driver is stuck. Restart the computer.",
                _ => "Not started. The GPU was not changed.",
            };
            bail!(
                "{headline}\n  {}\nFor help: dynamicgpu status",
                report.reasons.join("\n  ")
            );
        }
    }
    Ok(())
}

fn change(request: &Request<'_>) -> Result<dynamicgpu_core::switching::Report> {
    // The lock lives there, so another location could allow two switches at once.
    if request.state_dir != Path::new(DEFAULT_STATE_DIR) {
        bail!("--state-dir can only be used with --check.");
    }
    if !is_root() {
        bail!("{NEEDS_ROOT} Start the same command with sudo.");
    }
    if request.direction == Direction::ToVm {
        let saved = RoleStore::new(request.state_dir).load()?;
        let selection = selection::select(&discover()?, saved.as_ref(), request.registry);
        match selection.status {
            Status::Verified => {}
            Status::Experimental if request.trial => println!(
                "NOT SUPPORTED YET: DynamicGPU has never moved a GPU of this vendor on real\n\
                 hardware. It may freeze the computer. Continue only to help testing."
            ),
            // Refused below, with the reason, before anything is changed.
            _ if !selection.permits(request.trial) => {
                return Ok(switch(&mut LiveSystem::read_only(), request))
            }
            _ => println!("This exact hardware and software has not been verified."),
        }
    }
    println!("This will move the primary GPU to another driver. Save your work first.");
    print!("Type \"yes\" to continue: ");
    std::io::stdout().flush()?;
    let mut answer = String::new();
    std::io::BufRead::read_line(&mut std::io::stdin().lock(), &mut answer)?;
    if answer.trim() != "yes" {
        bail!("Nothing was changed.");
    }
    let _awake = StayAwake::start()?;
    Ok(switch(&mut LiveSystem::physical(), request))
}

/// Keeps the computer from sleeping or shutting down part-way through a switch.
///
/// `cat` waits on a pipe from this process. Should DynamicGPU die, the pipe closes
/// and the computer can be restarted, which is then the way out.
pub(crate) struct StayAwake(std::process::Child);

impl StayAwake {
    pub(crate) fn start() -> Result<Self> {
        use std::os::unix::process::CommandExt;
        use std::process::{Command, Stdio};
        let mut child = Command::new("systemd-inhibit")
            .args(["--what=sleep:shutdown", "--mode=block", "--who=DynamicGPU"])
            .args(["--why=A GPU is being moved", "cat"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            // Its own group, so that Ctrl+C does not reach it.
            .process_group(0)
            .spawn()
            .context("systemd-inhibit could not start")?;
        std::thread::sleep(std::time::Duration::from_millis(500));
        match child.try_wait() {
            Ok(None) => Ok(Self(child)),
            _ => bail!("The computer could not be kept awake. Nothing was changed."),
        }
    }
}

impl Drop for StayAwake {
    fn drop(&mut self) {
        drop(self.0.stdin.take());
        let _ = self.0.wait();
    }
}
