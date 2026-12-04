//! The app's side of its add-on, the VRChat bridge, which an agent drives VRChat through: a program of its own, which this
//! repository does not hold and no installer carries. What the two say to each other is `orbiters_addon`'s; what the add-on may
//! do is the host's (`controller/addon_host/`), whoever asks and however. Here:
//!
//! - [`manager`]: whether this account may have it, fetching, checking and installing it, running it, and what Settings shows.
//! - [`door`]: the address agents' clients are given, its token, what each client has of them.
//! - [`fetch`], [`store`], [`run`]: the server's routes, what is on this computer, the program.
//!
//! Without it (none installed, not for this account, off) the app does everything a person does by hand, and a client added
//! before is told it is not installed.

pub mod door;
pub mod fetch;
pub mod manager;
pub mod run;
pub mod store;

pub use orbiters_addon::{front_door, host, shown};

use host::Standing;
use shown::Command;
use std::time::Duration;

/// How often the server is asked again whether the account has it, while it says yes.
pub const ASK_EVERY: Duration = Duration::from_secs(5 * 60);
/// How long the last yes counts when the server cannot be reached: "not reachable with no recent proof" means no.
pub const PROOF_LASTS: Duration = Duration::from_secs(30 * 60);

/// What keeps the add-on, for the app.
pub trait Manages: Send + Sync {
    /// What Settings asked, under the app's word on it all at the time. When this returns from a Pause or a Stop, nothing the
    /// add-on sent is down.
    fn command(&self, command: Command, word: Standing);
    /// The app quits: everything the add-on holds is let go, while OSC still works, and it ends.
    fn shutdown(&self);
}
