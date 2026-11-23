//! The app's side of its add-on, the VRChat bridge, which an agent drives VRChat through: everything the app and it say to
//! each other, and nothing of how it works. This folder is the one place where either names the other.
//!
//! - [`host`]: what the app gives it ([`host::Host`]), with the rules the app keeps whoever asks.
//! - [`AddOn`] and [`shown`]: what the app asks of it, and what Settings shows of it.
//! - [`front_door`]: the address agents' clients are given, its token, what each client has of them, the protocol.
//! - [`absent`]: what stands there when this build has no add-on (the cargo feature `bridge` off): the app does everything
//!   a person does by hand, and a client added before is told it is not installed.

pub mod absent;
pub mod front_door;
pub mod host;
pub mod shown;

use host::Host;
use shown::{Command, Status};
use std::sync::Arc;
use std::time::Duration;

/// Whether this build has the add-on.
pub const INCLUDED: bool = cfg!(feature = "bridge");
/// How often the server is asked again whether the account has it, while it says yes.
pub const ASK_EVERY: Duration = Duration::from_secs(5 * 60);
/// How long the last yes counts when the server cannot be reached: "not reachable with no recent proof" means no.
pub const PROOF_LASTS: Duration = Duration::from_secs(30 * 60);

/// The add-on as the app sees it.
pub trait AddOn: Send + Sync {
    /// What Settings asked.
    fn command(&self, command: Command);
    /// The app quits: everything it holds is let go, while OSC still works.
    fn shutdown(&self);
}

/// Where what Settings shows goes, each time it may have changed.
pub type Published = Box<dyn Fn(Status) + Send + Sync>;

/// Starts the add-on (the tray service: never the window's process, nor tests), or what stands in its place.
pub fn start(host: Arc<dyn Host>, published: Published) -> Option<Arc<dyn AddOn>> {
    #[cfg(feature = "bridge")]
    return crate::bridge::service::start(host, published);
    #[cfg(not(feature = "bridge"))]
    Some(absent::Absent::start(host, published))
}

/// The add-on's own ways to run this program (its helpers), when `argument` is one of them.
pub fn run_as(argument: Option<&str>, args: &[String]) -> Option<anyhow::Result<()>> {
    #[cfg(feature = "bridge")]
    return crate::bridge::service::run_as(argument, args);
    #[cfg(not(feature = "bridge"))]
    {
        let _ = (argument, args);
        None
    }
}

/// The arguments [`run_as`] takes: those that only check something, and the rest.
pub const HARNESS_ARGUMENTS: &[&str] = if INCLUDED { &["--bridge-lab"] } else { &[] };
#[cfg(test)]
pub const ARGUMENTS: &[&str] = if INCLUDED { &["--bridge-shot", "--bridge-guard"] } else { &[] };
