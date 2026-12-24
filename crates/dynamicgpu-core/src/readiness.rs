//! One answer to "is this computer ready?", for the menu and `setup`.
//!
//! It joins what [`setup::check`] finds on the system with what [`select`] knows
//! about the hardware. It only reads. The last word always belongs to the check
//! that runs before every switch.

use std::path::Path;

use crate::discovery::SystemRoot;
use crate::error::Result;
use crate::hardware::discover;
use crate::roles::{suggest, RoleStore, Suggestion};
use crate::selection::{select, Registry, Status};
use crate::setup::{self, Account, Item, Level, Renewal};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Set up, and this exact hardware and software has been verified.
    Ready,
    /// Set up and able to switch, but this exact combination is not verified.
    Unverified,
    /// Set up, but this GPU vendor has only been simulated so far.
    Experimental,
    /// Something has to be fixed first.
    Blocked,
}

impl Verdict {
    pub fn describe(self) -> &'static str {
        match self {
            Self::Ready => "READY: set up, and verified on this hardware.",
            Self::Unverified => {
                "READY, HARDWARE NOT VERIFIED: everything is set up. Every switch still starts with\n\
                 its own checks. This exact hardware and software has not been fully verified, so save\n\
                 your work first."
            }
            Self::Experimental => {
                "NOT SUPPORTED YET: moving this vendor's GPUs has never been tested on real hardware.\n\
                 DynamicGPU does not do it unless you ask for a trial, at your own risk."
            }
            Self::Blocked => "BLOCKED: switching will be refused until the problems above are fixed.",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Readiness {
    pub verdict: Verdict,
    pub items: Vec<Item>,
    pub roles_confirmed: bool,
}

impl Readiness {
    /// What finishes the setup, if nothing else is left to do.
    pub fn only_needs(&self) -> Option<Renewal> {
        let mut problems = self.items.iter().filter(|i| i.level == Level::Problem);
        let all: Option<Vec<Renewal>> = problems.by_ref().map(|i| i.renewal).collect();
        all?.into_iter().max()
    }

    pub fn problems(&self) -> usize {
        let bad = |i: &&Item| i.level == Level::Problem;
        self.items.iter().filter(bad).count()
    }
}

pub fn read(
    root: &SystemRoot,
    state_dir: &Path,
    registry: &Registry,
    account: Option<&Account>,
) -> Result<Readiness> {
    let inventory = discover(root)?;
    let saved = RoleStore::new(state_dir).load()?;
    let confirmed = saved.as_ref().and_then(|s| s.resolve(&inventory).ok());
    let roles = confirmed.or_else(|| match suggest(&inventory) {
        Suggestion::Suggested { roles, .. } => Some(roles),
        _ => None,
    });
    let mut items = setup::check(root, &inventory, roles, account, state_dir);

    let selection = select(&inventory, saved.as_ref(), registry);
    let level = match selection.permits(true) {
        true => Level::Note,
        false => Level::Problem,
    };
    for text in selection.reasons {
        if !items.iter().any(|i| i.text == text) {
            items.push(Item {
                level,
                text,
                renewal: None,
            });
        }
    }
    let blocked = items.iter().any(|i| i.level == Level::Problem);
    Ok(Readiness {
        verdict: match selection.status {
            _ if blocked => Verdict::Blocked,
            Status::Verified => Verdict::Ready,
            Status::Experimental => Verdict::Experimental,
            _ => Verdict::Unverified,
        },
        items,
        roles_confirmed: confirmed.is_some(),
    })
}
