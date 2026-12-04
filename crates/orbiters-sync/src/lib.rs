//! One Orbiters account, several apps that work as one — protocol v2 (`contracts/Docs/n4n0-devices.md`, DESIGN-V2).
//!
//! Membership is a signed hash chain ([`log`]) each device verifies from its own head; keys are one per epoch, kept forever, sealed
//! to members at a verified position ([`keys`], [`wire::Envelope`]); mailbox items are authenticated and signed by their writer
//! ([`wire::Item`]); adding a device is a one-use, transcript-bound pairing ([`pairing`]); one [`engine::Engine`] per
//! (environment, member) holds all of a device's verified state and its durable outbox. [`server::Server`] is what a device asks
//! of the server: [`remote::Remote`] over HTTPS, [`mem::MemServer`] the honest reference (tests).
//!
//! Nothing here knows a window, a platform or a file.

pub mod enc;
pub mod engine;
pub mod ids;
pub mod keys;
pub mod lease;
pub mod link;
pub mod log;
#[cfg(any(test, feature = "fake"))]
pub mod mem;
pub mod merge;
pub mod pairing;
pub mod remote;
pub mod server;
pub mod wire;

pub use ids::DeviceId;
pub use keys::{DeviceKey, Ring};

/// The member's devices this device admits (`orbiters-link`): the roster from its verified head, nothing else.
pub trait Peers: Send + Sync {
    fn approved(&self) -> Vec<DeviceId>;
}
