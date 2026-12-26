//! What a picture the interface shows is read from ([`crate::worlds::Pictures`] reads it): the service names them too, in the
//! gallery's entries (`controller::shares`).

use std::path::PathBuf;

/// A picture to show.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Picture {
    /// A VRChat person's picture (`user`: theirs, a `usr_…` id, when known), read through the service with the session of
    /// `scope`, kept small on this computer and completed from VRCX's and VRCNext's copies ([`crate::worlds::profile_pictures`]).
    Profile { scope: crate::controller::vrchat_data::Scope, url: String, user: Option<String> },
    /// The large picture of a VRChat person's profile (their banner, their avatar's picture), read with the session of
    /// `scope` and kept on this computer as a group's banner is ([`crate::worlds::at_once::wide`] shows the same one).
    Wide { scope: crate::controller::vrchat_data::Scope, url: String },
    /// A protected sharing-contract picture, fetched with the current environment's account on a loader thread.
    Capture { development: bool, id: u64, large: bool },
    /// A 3D capture's own picture on Orbiters (its item's `capture.pictureUrl`, which names its revision), its thumbnail
    /// unless `large`: what the card of a capture that is on Orbiters only shows (its folder on this computer deleted,
    /// or never here). Read with the account when signed in, and kept on this computer once read
    /// ([`crate::worlds::capture_view_file`]): deleting a capture's local files never takes its card's picture away.
    CaptureView { development: bool, id: u64, url: String, large: bool },
    /// A screenshot, at most `width` wide.
    Shot { path: PathBuf, size: u64, width: u32 },
    /// A layer of a multi-layer picture ([`crate::worlds::Layer`]), at most `width` wide, with its transparency.
    Layer { path: PathBuf, width: u32 },
    /// A session's thumbnail.
    Session(PathBuf),
    /// A world's picture on VRChat (as Orbiters lists it): its thumbnail, or the full picture when `large`.
    Remote { world_id: String, url: String, large: bool },
    /// The picture of the world VRChat will start in, at the address VRChat gave for it (a friend's place, an invite's):
    /// read with the session of `scope`, at the size given, and kept on this computer as [`Picture::Remote`] is.
    World { scope: crate::controller::vrchat_data::Scope, world_id: String, url: String },
    /// A world's thumbnail only if it is already kept on this computer: never fetched (verify-r21 Major 6).
    RemoteKept { world_id: String, url: String },
    /// An avatar's thumbnail at the address VRChat gave for it (the avatar gun's picker, its cards): kept on this computer
    /// once read, read through the service with the session of `scope` (no cookie leaves it), as [`Picture::World`] is.
    Avatar { scope: crate::controller::vrchat_data::Scope, avatar_id: String, url: String },
    /// An event's cover on Orbiters, read with the account's credential when signed in (members-only covers need it);
    /// `revision`: its card's [`orbiters_core::community::Card::banner_revision`] (a server that names it).
    EventCover { development: bool, id: String, revision: Option<String> },
    /// Another picture a few pixels wide, to draw large and soft as its light (behind an event, its window).
    Glow(Box<Picture>),
    /// A picture of a community gallery on Orbiters: its preview, or the full picture when `large` (kept in memory).
    /// `id` is its placement (0: a picture that is not a gallery's, such as an author's); an empty `url` or one that
    /// does not load (Discord's links expire) is renewed by Orbiters with the member's credential. `asset`: the asset
    /// whose showcase gallery it is in (0: a community gallery's), where its link is renewed.
    Gallery { development: bool, asset: u64, id: u64, url: String, large: bool },
}
