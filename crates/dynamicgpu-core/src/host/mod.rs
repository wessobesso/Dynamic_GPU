//! Keep the Linux desktop on the host GPU. One module per host GPU vendor.

pub mod amd;
pub mod intel;
pub mod nvidia;
pub mod plasma;

use crate::shared::device::Step;
use crate::shared::system::{System, User};

/// Checks made around every risky step. They read and ask; they never change anything.
///
/// The first desktop and audio checks record what "unchanged" means for the rest
/// of the switch.
pub trait HostGpu {
    /// The desktop was started on the host GPU only.
    fn check_startup(&mut self, system: &mut dyn System) -> Step;
    /// The desktop is alive, unchanged, and not touching the primary GPU.
    fn check_desktop(&mut self, system: &mut dyn System) -> Step;
    /// The person using the desktop.
    fn user(&mut self, system: &mut dyn System) -> Step<User>;
    /// The computer still has sound that does not depend on the primary GPU.
    fn check_audio(&mut self, system: &mut dyn System) -> Step;
}
