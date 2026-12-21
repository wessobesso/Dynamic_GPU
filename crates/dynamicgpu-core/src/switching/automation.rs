//! Switching for programs: authorization, and one JSON response for every outcome.
//!
//! A person confirms a switch by typing "yes" after seeing the GPU roles. A
//! program confirms it with an authorization in the command line instead:
//! the operation and the address of the primary GPU it expects to move, such
//! as `switch-to-vm:0000:02:00.0`. The address is compared with the confirmed
//! primary GPU under the switch lock. Everything else is the same switch: the
//! same checks, trial rule, verification, rollback and record.
//!
//! The authorization is a deliberate confirmation, not a security boundary.
//! Only root can switch, so whoever may run this as root may switch anyway.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;

use serde::Serialize;

use super::{switch_traced, Cause, Direction, Outcome, Report, Request, Trace, Verification};
use crate::selection::Status as Support;
use crate::shared::record::Position;
use crate::shared::system::System;
use crate::status::{self, Owner, Role, Status};

/// Names this response format. A new incompatible format gets a new name.
pub const SCHEMA: &str = "dynamicgpu.switch.v1";

/// Exit codes of the JSON interface.
pub mod exit {
    /// Completed, or every check passed (`--check`).
    pub const OK: i32 = 0;
    /// Refused. The GPU was not changed.
    pub const REFUSED: i32 = 1;
    /// The command line could not be understood. Nothing was looked at.
    pub const USAGE: i32 = 2;
    /// The authorization is missing or invalid. Nothing was looked at.
    pub const UNAUTHORIZED: i32 = 3;
    /// The switch failed, and the GPU is back on Linux, verified.
    pub const ROLLED_BACK: i32 = 4;
    /// The switch failed, and the GPU needs attention.
    pub const NEEDS_ATTENTION: i32 = 5;
    /// A driver is stuck. Restart the computer.
    pub const REBOOT_REQUIRED: i32 = 6;
    /// DynamicGPU stopped part-way. The GPU's state is unknown.
    pub const INTERRUPTED: i32 = 7;
}

impl Direction {
    /// The command that requests it.
    pub fn command(self) -> &'static str {
        match self {
            Self::ToVm => "switch-to-vm",
            Self::ToHost => "switch-to-host",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthorizationState {
    /// Accepted. The GPU it names is the confirmed primary GPU.
    Accepted,
    /// A check changes nothing and needs none.
    NotRequired,
    Missing,
    /// Not of the form `<operation>:<PCI address>`, or for the other operation.
    Invalid,
    /// It names another GPU than the confirmed primary GPU.
    Mismatch,
    /// Valid in form, but the switch stopped before the GPU could be compared,
    /// for example because the roles are not confirmed.
    NotChecked,
}

#[derive(Debug, Clone, Serialize)]
pub struct Authorization {
    pub state: AuthorizationState,
    pub accepted: bool,
    /// The address it names, if it could be read.
    pub gpu: Option<String>,
    pub message: Option<String>,
}

/// What the caller asked for, before anything is looked at.
#[derive(Debug, Clone)]
pub enum Permit {
    /// The address of the primary GPU that may move.
    Gpu(String),
    /// A check, without an authorization.
    CheckOnly,
    Refused(AuthorizationState, String),
}

/// Read an authorization. Looks at nothing else.
pub fn permit(direction: Direction, check_only: bool, given: Option<&str>) -> Permit {
    let Some(given) = given else {
        return match check_only {
            true => Permit::CheckOnly,
            false => Permit::Refused(
                AuthorizationState::Missing,
                format!(
                    "A switch without a terminal needs --authorize {}:<primary GPU address>.",
                    direction.command()
                ),
            ),
        };
    };
    let invalid = |why: String| Permit::Refused(AuthorizationState::Invalid, why);
    let Some((operation, gpu)) = given.split_once(':') else {
        return invalid(format!(
            "The authorization must look like {}:0000:01:00.0.",
            direction.command()
        ));
    };
    if operation != direction.command() {
        return invalid(format!(
            "The authorization is for \"{operation}\", but {} was requested.",
            direction.command()
        ));
    }
    match is_pci_address(gpu) {
        true => Permit::Gpu(gpu.to_ascii_lowercase()),
        false => invalid(format!("\"{gpu}\" is not a PCI address like 0000:01:00.0.")),
    }
}

/// `domain:bus:device.function`, as Linux writes it. Domains may be wider than
/// four digits.
fn is_pci_address(text: &str) -> bool {
    let hex = |s: &str, min: usize, max: usize| {
        (min..=max).contains(&s.len()) && s.chars().all(|c| c.is_ascii_hexdigit())
    };
    let parts: Vec<&str> = text.split(':').collect();
    let [domain, bus, slot] = parts[..] else {
        return false;
    };
    let Some((device, function)) = slot.split_once('.') else {
        return false;
    };
    hex(domain, 4, 8)
        && hex(bus, 2, 2)
        && hex(device, 2, 2)
        && u8::from_str_radix(device, 16).is_ok_and(|d| d < 32)
        && matches!(function, "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SwitchResult {
    /// Every check passed and nothing was changed (`--check`).
    Ready,
    Completed,
    /// The GPU was not changed.
    Refused,
    /// Refused because of the authorization. Nothing was looked at.
    Unauthorized,
    /// The command line could not be understood.
    Usage,
    RolledBack,
    NeedsAttention,
    RebootRequired,
    /// DynamicGPU stopped part-way. The record shows where.
    Interrupted,
}

#[derive(Debug, Clone, Serialize)]
pub struct Problem {
    /// Stable, for programs: see [`Cause`], plus `authorization`, `usage`,
    /// `interrupted` and `record_mismatch`.
    pub code: String,
    /// The first reason, for people.
    pub message: String,
    /// Every reason, for people.
    pub details: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Rollback {
    pub attempted: bool,
    /// `None` if none was attempted.
    pub succeeded: Option<bool>,
    pub problems: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct VerificationResult {
    /// The result was checked by a fresh look at the hardware.
    pub performed: bool,
    /// `None` if it was not performed.
    pub passed: Option<bool>,
    pub problems: Vec<String>,
}

/// Who has the primary GPU after the command, read afresh.
#[derive(Debug, Clone, Serialize)]
pub struct Assignment {
    /// The confirmed primary GPU. `None` if the roles are not confirmed.
    pub gpu: Option<String>,
    pub owner: Option<Owner>,
    /// Every moved device, its kind and its driver.
    pub drivers: Vec<(String, String, Option<String>)>,
}

/// DynamicGPU's persistent record after the command.
#[derive(Debug, Clone, Serialize)]
pub struct Record {
    pub position: Option<Position>,
    pub milestone: Option<String>,
    /// Another DynamicGPU command holds the lock now.
    pub switching_now: bool,
}

/// The single JSON object printed by a switch command in JSON mode.
#[derive(Debug, Clone, Serialize)]
pub struct Response {
    pub schema: &'static str,
    pub operation: &'static str,
    pub check_only: bool,
    pub trial: bool,
    pub authorization: Authorization,
    pub result: SwitchResult,
    /// DynamicGPU passed the point after which it may change the GPU.
    pub started: bool,
    /// Completed and recorded, or every check passed for `--check`.
    pub succeeded: bool,
    pub exit_code: i32,
    pub error: Option<Problem>,
    pub verification: VerificationResult,
    pub rollback: Rollback,
    /// The hardware status that decided whether a switch may start.
    pub hardware_status: Option<Support>,
    pub assignment: Option<Assignment>,
    pub record: Option<Record>,
    /// The full `dynamicgpu status --json`, read after the command.
    pub status: Option<Status>,
    /// Why `status` could not be read.
    pub status_error: Option<String>,
    pub log_file: Option<PathBuf>,
    /// Advice for people, from DynamicGPU's status.
    pub advice: Vec<String>,
}

impl Response {
    /// Stopped before anything was looked at.
    pub fn stopped(
        direction: Direction,
        check_only: bool,
        trial: bool,
        authorization: Authorization,
        result: SwitchResult,
        problem: Problem,
    ) -> Self {
        let mut response = Self {
            schema: SCHEMA,
            operation: direction.command(),
            check_only,
            trial,
            authorization,
            result,
            started: false,
            succeeded: false,
            exit_code: 0,
            error: Some(problem),
            verification: VerificationResult {
                performed: false,
                passed: None,
                problems: Vec::new(),
            },
            rollback: Rollback {
                attempted: false,
                succeeded: None,
                problems: Vec::new(),
            },
            hardware_status: None,
            assignment: None,
            record: None,
            status: None,
            status_error: None,
            log_file: None,
            advice: Vec::new(),
        };
        response.exit_code = response.code();
        response
    }

    /// Refused before a switch was attempted, for example because this build
    /// cannot change devices. The authorization was valid in form.
    pub fn refused(
        direction: Direction,
        trial: bool,
        permit: &Permit,
        cause: &str,
        message: impl Into<String>,
    ) -> Self {
        let message = message.into();
        Self::stopped(
            direction,
            false,
            trial,
            authorization(permit, None, false),
            SwitchResult::Refused,
            Problem {
                code: cause.into(),
                message: message.clone(),
                details: vec![message],
            },
        )
    }

    /// The command line could not be understood.
    pub fn usage(direction: Direction, message: impl Into<String>) -> Self {
        let message = message.into();
        Self::stopped(
            direction,
            false,
            false,
            Authorization {
                state: AuthorizationState::NotChecked,
                accepted: false,
                gpu: None,
                message: None,
            },
            SwitchResult::Usage,
            Problem {
                code: "usage".into(),
                message: message.clone(),
                details: vec![message],
            },
        )
    }

    fn code(&self) -> i32 {
        match self.result {
            SwitchResult::Ready => exit::OK,
            SwitchResult::Completed if self.succeeded => exit::OK,
            // Moved and verified, but the record disagrees: a person must look.
            SwitchResult::Completed => exit::NEEDS_ATTENTION,
            SwitchResult::Refused => exit::REFUSED,
            SwitchResult::Usage => exit::USAGE,
            SwitchResult::Unauthorized => exit::UNAUTHORIZED,
            SwitchResult::RolledBack => exit::ROLLED_BACK,
            SwitchResult::NeedsAttention => exit::NEEDS_ATTENTION,
            SwitchResult::RebootRequired => exit::REBOOT_REQUIRED,
            SwitchResult::Interrupted => exit::INTERRUPTED,
        }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_else(|e| {
            // Every field is plain data, so this cannot happen. Still valid JSON.
            format!(
                "{{\"schema\":\"{SCHEMA}\",\"result\":\"interrupted\",\"exit_code\":{},\"error\":{{\"code\":\"interrupted\",\"message\":{:?}}}}}",
                exit::INTERRUPTED,
                e.to_string()
            )
        })
    }
}

fn authorization(permit: &Permit, cause: Option<Cause>, compared: bool) -> Authorization {
    match permit {
        Permit::CheckOnly => Authorization {
            state: AuthorizationState::NotRequired,
            accepted: false,
            gpu: None,
            message: None,
        },
        Permit::Refused(state, why) => Authorization {
            state: *state,
            accepted: false,
            gpu: None,
            message: Some(why.clone()),
        },
        Permit::Gpu(gpu) => {
            let (state, message) = match (cause, compared) {
                (Some(Cause::AuthorizationMismatch), _) => (
                    AuthorizationState::Mismatch,
                    Some("It names another GPU than the confirmed primary GPU.".to_string()),
                ),
                (_, true) => (AuthorizationState::Accepted, None),
                (_, false) => (
                    AuthorizationState::NotChecked,
                    Some("DynamicGPU stopped before the GPU could be compared.".to_string()),
                ),
            };
            Authorization {
                accepted: state == AuthorizationState::Accepted,
                state,
                gpu: Some(gpu.clone()),
                message,
            }
        }
    }
}

/// Run, or only check, a switch for a program. Always returns a response.
///
/// `request.authorized_gpu` is set from the permit. A refused permit returns at
/// once, without looking at anything.
pub fn run(system: &mut dyn System, request: &Request<'_>, permit: &Permit) -> Response {
    let direction = request.direction;
    if let Permit::Refused(state, why) = permit {
        return Response::stopped(
            direction,
            request.check_only,
            request.trial,
            authorization(permit, None, false),
            SwitchResult::Unauthorized,
            Problem {
                code: "authorization".into(),
                message: why.clone(),
                details: vec![format!("{state:?}: {why}")],
            },
        );
    }
    let gpu = match permit {
        Permit::Gpu(gpu) => Some(gpu.as_str()),
        _ => None,
    };
    let request = Request {
        direction,
        registry: request.registry,
        state_dir: request.state_dir,
        trial: request.trial,
        check_only: request.check_only,
        // Standard output carries only the response.
        echo: false,
        authorized_gpu: gpu,
    };

    let mut trace = Trace::default();
    let attempt = catch_unwind(AssertUnwindSafe(|| {
        switch_traced(&mut *system, &request, &mut trace)
    }));
    let report = match attempt {
        Ok(report) => Ok(report),
        Err(panic) => Err(panic
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| panic.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "unknown error".into())),
    };

    // Read afresh after the lock is released, as `dynamicgpu status` would.
    let (status, status_error) = match status::read(system.root(), request.state_dir) {
        Ok(status) => (Some(status), None),
        Err(e) => (None, Some(e.to_string())),
    };
    respond(&request, permit, report, &trace, status, status_error)
}

fn respond(
    request: &Request<'_>,
    permit: &Permit,
    report: std::result::Result<Report, String>,
    trace: &Trace,
    status: Option<Status>,
    status_error: Option<String>,
) -> Response {
    let (result, mut error, cause) = match &report {
        Err(panic) => (
            SwitchResult::Interrupted,
            Some(Problem {
                code: "interrupted".into(),
                message: "DynamicGPU stopped part-way. The record shows where; see status.".into(),
                details: vec![format!("Internal error: {panic}")],
            }),
            None,
        ),
        Ok(report) => {
            let result = match report.outcome {
                // Found under the lock, but still an authorization problem.
                Outcome::Refused if report.cause == Some(Cause::AuthorizationMismatch) => {
                    SwitchResult::Unauthorized
                }
                Outcome::Ready => SwitchResult::Ready,
                Outcome::Completed => SwitchResult::Completed,
                Outcome::Refused => SwitchResult::Refused,
                Outcome::RolledBack => SwitchResult::RolledBack,
                Outcome::NeedsAttention => SwitchResult::NeedsAttention,
                Outcome::RebootRequired => SwitchResult::RebootRequired,
            };
            let error = report.cause.map(|cause| Problem {
                code: cause_code(cause).into(),
                message: report.reasons.first().cloned().unwrap_or_default(),
                details: report.reasons.clone(),
            });
            (result, error, report.cause)
        }
    };

    let record = status.as_ref().map(|s| Record {
        position: s.recorded,
        milestone: s.milestone.clone(),
        switching_now: s.switching_now,
    });
    let assignment = status.as_ref().map(|s| {
        let primary = s.gpus.iter().find(|g| g.role == Role::Primary);
        Assignment {
            gpu: primary.map(|g| g.address.clone()),
            owner: primary.map(|g| g.owner),
            drivers: primary.map(|g| g.drivers.clone()).unwrap_or_default(),
        }
    });

    // Success is the outcome and the persistent record agreeing.
    let wanted = match request.direction {
        Direction::ToVm => Position::Vm,
        Direction::ToHost => Position::Host,
    };
    let succeeded = match result {
        SwitchResult::Ready => true,
        SwitchResult::Completed => {
            let recorded = record.as_ref().and_then(|r| r.position);
            let agrees = recorded == Some(wanted);
            if !agrees {
                error = Some(Problem {
                    code: "record_mismatch".into(),
                    message: format!(
                        "The GPU was moved and verified, but DynamicGPU's record shows {recorded:?}. Check: dynamicgpu status"
                    ),
                    details: report
                        .as_ref()
                        .map(|r| r.reasons.clone())
                        .unwrap_or_default(),
                });
            }
            agrees
        }
        _ => false,
    };

    let verification = match &trace.verification {
        Some(Verification { passed, problems }) => VerificationResult {
            performed: true,
            passed: Some(*passed),
            problems: problems.clone(),
        },
        None => VerificationResult {
            performed: false,
            passed: None,
            problems: Vec::new(),
        },
    };
    let rollback = match &trace.rollback {
        None => Rollback {
            attempted: false,
            succeeded: None,
            problems: Vec::new(),
        },
        Some(seen) => Rollback {
            attempted: true,
            succeeded: Some(result == SwitchResult::RolledBack),
            problems: seen
                .as_ref()
                .map(|v| v.problems.clone())
                .unwrap_or_default(),
        },
    };

    let mut response = Response {
        schema: SCHEMA,
        operation: request.direction.command(),
        check_only: request.check_only,
        trial: request.trial,
        authorization: authorization(permit, cause, trace.authorized),
        result,
        started: trace.started,
        succeeded,
        exit_code: 0,
        error,
        verification,
        rollback,
        hardware_status: trace.selection,
        assignment,
        record,
        advice: status
            .as_ref()
            .map(|s| s.advice.clone())
            .unwrap_or_default(),
        status,
        status_error,
        log_file: trace.log_file.clone(),
    };
    response.exit_code = response.code();
    response
}

fn cause_code(cause: Cause) -> &'static str {
    match cause {
        Cause::Busy => "busy",
        Cause::RolesUnconfirmed => "roles_unconfirmed",
        Cause::AuthorizationMismatch => "authorization",
        Cause::NotAllowed => "not_allowed",
        Cause::NotAvailable => "not_available",
        Cause::WrongPosition => "wrong_position",
        Cause::Unfinished => "unfinished",
        Cause::Preflight => "preflight",
        Cause::System => "system",
        Cause::SwitchFailed => "switch_failed",
        Cause::DriverStuck => "driver_stuck",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authorizations_are_read_strictly() {
        let gpu = |p: Permit| match p {
            Permit::Gpu(gpu) => Ok(gpu),
            Permit::Refused(state, _) => Err(state),
            Permit::CheckOnly => Err(AuthorizationState::NotRequired),
        };
        use AuthorizationState::*;
        let to_vm = |text| gpu(permit(Direction::ToVm, false, text));
        assert_eq!(
            to_vm(Some("switch-to-vm:0000:02:00.0")),
            Ok("0000:02:00.0".into())
        );
        assert_eq!(
            to_vm(Some("switch-to-vm:0000:C5:00.0")),
            Ok("0000:c5:00.0".into())
        );
        assert_eq!(
            to_vm(Some("switch-to-vm:10000:e2:00.0")),
            Ok("10000:e2:00.0".into())
        );
        assert_eq!(to_vm(None), Err(Missing));
        for bad in [
            "",
            "yes",
            "switch-to-host:0000:02:00.0",
            "switch-to-vm",
            "switch-to-vm:",
            "switch-to-vm:02:00.0",
            "switch-to-vm:0000:02:00.8",
            "switch-to-vm:0000:02:20.0",
            "switch-to-vm:0000:2:00.0",
            "switch-to-vm:0000:02:00.0 ",
            "Switch-To-VM:0000:02:00.0",
        ] {
            assert_eq!(to_vm(Some(bad)), Err(Invalid), "{bad:?}");
        }
        assert_eq!(
            gpu(permit(
                Direction::ToHost,
                false,
                Some("switch-to-host:0000:02:00.0")
            )),
            Ok("0000:02:00.0".into())
        );
        assert_eq!(gpu(permit(Direction::ToHost, true, None)), Err(NotRequired));
    }

    /// A switch that the record does not confirm is never a success.
    #[test]
    fn success_needs_the_record() {
        let registry = crate::selection::Registry::current();
        let dir = std::path::Path::new("/nonexistent");
        let request = Request {
            direction: Direction::ToVm,
            registry: &registry,
            state_dir: dir,
            trial: false,
            check_only: false,
            echo: false,
            authorized_gpu: Some("0000:02:00.0"),
        };
        let report = Report {
            outcome: Outcome::Completed,
            reasons: Vec::new(),
            log: Vec::new(),
            cause: None,
            trace: Trace::default(),
        };
        let permit = Permit::Gpu("0000:02:00.0".into());
        let response = respond(
            &request,
            &permit,
            Ok(report),
            &Trace::default(),
            None,
            Some("gone".into()),
        );
        assert_eq!(response.result, SwitchResult::Completed);
        assert!(!response.succeeded);
        assert_eq!(response.exit_code, exit::NEEDS_ATTENTION);
        assert_eq!(response.error.unwrap().code, "record_mismatch");
    }

    #[test]
    fn exit_codes_follow_the_result() {
        let usage = Response::usage(Direction::ToVm, "unexpected argument");
        assert_eq!(usage.exit_code, exit::USAGE);
        let json: serde_json::Value = serde_json::from_str(&usage.to_json()).unwrap();
        assert_eq!(json["schema"], SCHEMA);
        assert_eq!(json["result"], "usage");
        assert_eq!(json["started"], false);
    }
}
