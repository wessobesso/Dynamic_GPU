//! What only somebody new to DynamicGPU sees: the overview of the setup, and
//! whether this computer is supported. Changes nothing.

use std::io::{self, Write};

use crate::selection::{Selection, Status};

pub const STEPS: usize = 4;

pub fn overview(out: &mut dyn Write) -> io::Result<()> {
    writeln!(
        out,
        "Welcome to DynamicGPU\n\n\
         DynamicGPU moves a graphics card between Linux and a virtual machine, without a\n\
         restart. Your desktop stays on the other GPU. This setup is needed only once:\n\n  \
         1. Requirements    find missing packages, and install them if you agree\n  \
         2. GPUs            find your GPUs and confirm which one moves\n  \
         3. Compatibility   say whether this computer is supported\n  \
         4. Settings        keep the desktop on one GPU, so that the other can move\n\n\
         Every change is explained first and needs your \"yes\". No GPU is moved during the\n\
         setup. You can stop at any time and continue later."
    )
}

pub fn step(out: &mut dyn Write, number: usize, name: &str) -> io::Result<()> {
    writeln!(out, "\n--- Step {number} of {STEPS}: {name} ---\n")
}

/// The answer to "does it work on this computer?", in plain words.
pub fn compatibility(out: &mut dyn Write, selection: &Selection) -> io::Result<()> {
    let headline = match selection.status {
        Status::Verified => "Supported: this exact hardware and software has been verified.",
        Status::Unverified | Status::RevalidationRequired => {
            "Supported, but not verified on this exact computer. DynamicGPU runs its safety\n\
             checks before every switch. Save your work before you try the first one."
        }
        Status::Experimental => {
            "NOT SUPPORTED YET. You can look around, but DynamicGPU will not move this GPU\n\
             unless you ask for a trial, at your own risk. No settings are changed for it."
        }
        Status::Unsupported => "NOT SUPPORTED: DynamicGPU cannot move a GPU on this computer.",
        Status::ActionNeeded => {
            "Something on this computer has to change before a GPU can move. The setup can\n\
             continue now; do this when it is finished."
        }
        _ => "The GPUs are not settled yet, so this cannot be answered.",
    };
    writeln!(out, "{headline}")?;
    for reason in &selection.reasons {
        writeln!(out, "  - {reason}")?;
    }
    Ok(())
}
