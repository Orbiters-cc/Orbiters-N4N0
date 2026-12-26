//! Photos, 3D captures and videos across one member's own devices (SPEC.md and SP.md, stream P).
//!
//! The owner's rule: **no personal picture, thumbnail included, ever goes through Orbiters' servers**. Everything here
//! travels on the direct link between the member's devices (`orbiters-link`): the index pages and the "have these ready"
//! requests are kinds that the link answers only on a direct path ([`orbiters_link::wire::Kind::direct_only`]), and the
//! bytes are blobs, which the link sends on a direct path only. What may ride the mailbox is a pointer ("device X has
//! index version N", [`Pointer`]): two numbers, encrypted by the mailbox like every item.
//!
//! - [`index`]: one device's index of its own pictures and 3D captures (id = BLAKE3 of the file; a capture's id is the
//!   BLAKE3 of its manifest), changes numbered by the device's own counter, served in bounded pages ([`wire`]).
//! - [`remote`]: what this device knows of the others' indexes, read incrementally and resumably, kept per device.
//! - [`holder`]: what this device serves: its index, thumbnails and 3D captures' file lists made on request.
//! - [`client`]: reading another device's index, getting thumbnails, originals and whole captures.
//! - [`place`]: where originals land (`Documents/Orbiters/From my devices/<device>`): never over a file, never in the
//!   person's own folders; thumbnails' byte cap (least recently seen out first).
//! - [`mirror`]: "Keep a copy of everything from my other devices here": its plan and its disk-space preflight.
//!
//! Nothing here knows Windows, a window or the app's folders: the desktop gives the folders, the scan and the thumbnail
//! maker; a phone can do the same later. No device's clock decides anything (DESIGN-V2 A16): the order of an index's
//! changes is its own device's counter; `taken` is shown, never compared between devices for a decision.

#[cfg(test)]
use orbiters_test_disk as _;

pub mod capture;
pub mod client;
pub mod db;
pub mod fsx;
pub mod hashes;
pub mod holder;
pub mod index;
pub mod mirror;
pub mod place;
pub mod remote;
#[cfg(feature = "app-thumbs")]
pub mod thumbnails;
pub mod tiles;
pub mod wire;

/// A picture's id: the BLAKE3 hash of its file (a 3D capture's: of its manifest, [`capture::capture_id`]).
pub type Id = [u8; 32];

pub use index::{Entry, Kind, LocalIndex};
pub use wire::Pointer;

/// The key an account link's store is sealed under, from that account's device key (itself kept sealed by the system):
/// "Start again" (a new device key) makes the old store unreadable, and it is emptied.
pub fn at_rest_key(device_secret: &[u8; 32]) -> [u8; 32] {
    blake3::derive_key("orbiters-pictures 2026-12-01 store key", device_secret)
}

/// Lower-case hex of a hash (file names, logs of counts; never a picture's own name in a log).
pub fn hex(id: &Id) -> String {
    id.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn from_hex(s: &str) -> Option<Id> {
    if s.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(s.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    #[test]
    fn hex_goes_both_ways() {
        let id = [0xa5; 32];
        assert_eq!(super::from_hex(&super::hex(&id)), Some(id));
        assert_eq!(super::from_hex("zz"), None);
    }
}
