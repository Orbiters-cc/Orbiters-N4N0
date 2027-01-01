//! `controller::vrchat_link`'s part of the state (b1203): the VRChat accounts linked to the Orbiters member signed in, the
//! offer to link the account played on this computer, and what a surface asks of it (below the service: `layers`).

pub use orbiters_core::vrchat_links::Linked;
use serde::{Deserialize, Serialize};

/// The VRChat account played here, not linked yet: Home's section and, once per account, the popup ask about it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offer {
    pub vrchat_id: String,
    pub display_name: String,
    pub image_url: String,
    /// Another member holds the link. A claim cannot transfer it.
    pub elsewhere: bool,
    /// Its popup is up (the first time this account is offered to this member on this computer).
    pub popup: bool,
}

/// What the last press did, said where it was pressed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Said {
    /// Existing links retain their original standing.
    Linked { name: String, proven: bool },
    /// Linked to another Orbiters account: never taken by a claim.
    Elsewhere { name: String },
    Unlinked { name: String },
    /// "Report a problem with this link" went to Orbiters staff.
    Reported { name: String },
    /// Orbiters refused or could not be reached: its words.
    Failed { message: String },
}

/// Why the list of linked accounts could not be read (b1203: Enzo's card stayed on "Reading your linked accounts…" for
/// ever against a server without the route): each said in its own words, never a "Reading…" that stays.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Unread {
    /// This Orbiters server has no linked accounts yet (an older one: 404). Asked again every few minutes.
    NotOffered,
    /// Orbiters refused, in its own words.
    Refused { message: String },
    /// Orbiters could not be reached, or did not answer in time.
    Unreachable,
}

/// What every surface shows.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    /// Orbiters answered for the member signed in now.
    pub read: bool,
    /// The app may link at once (`vrchat-app-link`); Settings' list shows either way.
    pub open: bool,
    pub accounts: Vec<Linked>,
    pub max: usize,
    /// On this server a claimed account is enough for "has N4N0" and "Want to play with you" ([`Standing::Claimed`]).
    #[serde(default)]
    pub friends_on_claim: bool,
    pub offer: Option<Offer>,
    /// Nobody is signed in to Orbiters here: Yes opens that sign-in, and the account offered is linked when it is done (batch 1331).
    #[serde(default)]
    pub sign_in: bool,
    /// Manual action in Settings after dismissing the automatic offer.
    pub manual_offer: Option<Offer>,
    /// Current VRChat session, used by Projects for local ownership hints only.
    pub session: Option<String>,
    /// The account a press is under way for.
    pub busy: Option<String>,
    pub said: Option<Said>,
    /// The account `said` is about (Home's and Settings' "Report a problem with this link" after a press).
    #[serde(default)]
    pub about: Option<String>,
    /// Why the list is not read, once a read failed (none while the first read is under way, or after one succeeded).
    #[serde(default)]
    pub unread: Option<Unread>,
}

/// What the list of linked accounts says of one VRChat account. Orbiters takes what touches other people (messages, "Want to play with
/// you", calls, a 3D view looked at together) for a link alone, a proven one where it says so, and refuses it for any other account (403
/// `not_linked`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Standing {
    /// The first read is under way, or nobody is signed in.
    #[default]
    Reading,
    /// The list could not be read yet: only Orbiters' own answer to a request says it.
    Unknown,
    /// Not in the list, or a claim not proven yet.
    Unproven,
    /// A claim not proven, where Orbiters says one is enough between friends ("has N4N0", "Want to play with you", messages, calls, a 3D
    /// view looked at together): named like a proven one.
    Claimed,
    Proven,
}

impl Status {
    /// What the list says of `vrchat_id`.
    pub fn standing(&self, vrchat_id: &str) -> Standing {
        match self.accounts.iter().find(|a| a.vrchat_id.eq_ignore_ascii_case(vrchat_id)) {
            Some(account) if account.proven => Standing::Proven,
            Some(_) if self.friends_on_claim => Standing::Claimed,
            _ if self.read => Standing::Unproven,
            _ if self.unread.is_some() => Standing::Unknown,
            _ => Standing::Reading,
        }
    }
}

/// What a surface asks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ask {
    /// Yes: link the account offered.
    Link { vrchat_id: String },
    /// Not now: the section goes until the app starts again.
    NotNow { vrchat_id: String },
    /// Don't ask again for this account (on this computer, for this member).
    Never { vrchat_id: String },
    /// The popup closed (its cross, Escape): the section stays.
    PopupClosed { vrchat_id: String },
    Unlink { vrchat_id: String },
    /// "Report a problem with this link": a case for Orbiters staff (b1203 r3).
    Report { vrchat_id: String },
    Primary { vrchat_id: String },
    /// Read the list again (Settings opened).
    Refresh,
    /// The person is back at the window, or opened a page that shows it: read again while an account here is not proven yet (they may
    /// come from proving it on Orbiters), and not when it was read a moment ago.
    Look,
}
