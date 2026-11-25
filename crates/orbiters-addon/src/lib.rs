//! The app and its add-on, the VRChat bridge, which an agent drives VRChat through: everything they say to each other, and
//! nothing of how either works. The add-on is a program of its own, which this repository does not hold; the app starts the
//! one it verified (`orbiters-desktop`, `addon`) and speaks to it over [`wire`], and to nothing else.
//!
//! - [`host`]: what the app gives it ([`host::Host`]), with the rules the app keeps whoever asks.
//! - [`AddOn`] and [`shown`]: what the app asks of it, and what Settings shows of it.
//! - [`front_door`]: the address agents' clients are given, its token, what each client has of them, MCP's protocol.
//! - [`wire`]: the two over the pipes the app starts its add-on with, versioned ([`wire::PROTOCOL`]).

pub mod front_door;
pub mod host;
#[cfg(feature = "package")]
pub mod package;
pub mod shown;
pub mod wire;

use host::Standing;
use shown::Order;

/// The add-on as the app sees it, wherever it runs.
pub trait AddOn: Send + Sync {
    /// What the person asked of it, under the app's word on it all at the time ([`host::Authority::revision`]): one that comes
    /// after a later one changes nothing of that. When this returns from a Pause or a Stop, nothing the add-on sent is down, and
    /// it sends nothing more until it is told to go on.
    fn order(&self, order: Order, word: Standing);
    /// The app quits: everything it holds is let go, while OSC still works.
    fn shutdown(&self);
}
