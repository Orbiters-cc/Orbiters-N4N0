//! One Orbiters account, several apps that work as one (`contracts/Docs/n4n0-devices.md`).
//!
//! Each install is a **device** known by its Ed25519 key ([`keys::DeviceKey`]; the same 32 bytes are its iroh endpoint id). The
//! member's devices share a **sync key** made by the first one and sealed to every approved device ([`keys::KeyRing`]); the
//! server keeps only those sealed copies and items encrypted under keys derived from it ([`crypt`]), so it reads none of it.
//! [`api::Client`] speaks the server's `/n4n0/devices` routes over any [`api::Transport`]; [`replica::Replica`] is a device's
//! copy of the mailbox, caught up from a cursor; [`merge`] holds the rules (sets grow, tombstones win, registers are
//! last-writer-wins by the [`hlc::Hlc`]); [`link`] is where stream L's addressing info is published and read.
//!
//! Nothing here knows a window, a platform or a file: the desktop keeps the key and the replica in its own sealed files, a phone
//! will in its own.

pub mod api;
pub mod crypt;
#[cfg(any(test, feature = "fake"))]
pub mod fake;
pub mod hlc;
pub mod ids;
pub mod keys;
pub mod link;
pub mod merge;
pub mod pairing;
pub mod replica;

pub use ids::DeviceId;
pub use keys::{DeviceKey, KeyRing};

/// The member's approved devices: whom a link may admit (`orbiters-link`'s peer admission).
pub trait Peers: Send + Sync {
    fn approved(&self) -> Vec<DeviceId>;
}
