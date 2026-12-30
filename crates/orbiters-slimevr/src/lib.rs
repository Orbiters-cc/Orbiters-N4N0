//! SlimeVR's server as N4N0's quiet child. N4N0 starts it without a window, in a folder of its own, and speaks to it over its local
//! socket as a driver would: the headset and the hands go in, the finished body comes back ([`Link`]). What it knows of the person's
//! trackers is read from and written to its folder only while it does not run ([`folder`]).
//!
//! The rest of N4N0 sees `orbiters-trackers`: none of SlimeVR's own types leaves this crate. Its messages are read as the version below
//! has them, and no other is spoken to: one that is open already is the person's, and is left alone ([`NoStart::AlreadyOpen`]).

mod child;
pub mod folder;
mod link;
pub mod parts;
mod server;
mod wire;

pub use link::{Body, Ended, Event, Link, Reset, Sensor, Step};
pub use server::{open_already, NoStart, Server, Setup};

/// The one version of the server this speaks to.
pub const MADE_FOR: &str = "v22.0.0-rc.7";
