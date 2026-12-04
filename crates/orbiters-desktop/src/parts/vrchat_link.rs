//! `controller::vrchat_link`'s part of the state (b1203): the VRChat accounts linked to the Orbiters member signed in, the
//! offer to link the account played on this computer, and what a surface asks of it (below the service: `layers`).

pub use orbiters_core::vrchat_links::Linked;
use serde::{Deserialize, Serialize};

/// The VRChat account played here, not linked yet: Home's section and, once per account, the popup ask about it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offer {
    pub vrchat_id: String,
    pub display_name: String,
    /// The app holds a signed-in VRChat session of this very account: Yes also proves it.
    pub session: bool,
    /// Its popup is up (the first time this account is offered to this member on this computer).
    pub popup: bool,
}

/// What the last press did, said where it was pressed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Said {
    /// Linked; `proven` when this app's VRChat session proved it too.
    Linked { name: String, proven: bool },
    /// Linked to another Orbiters account: never taken by a claim. Signing in to VRChat here with it proves it.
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
    /// Orbiters refused the credential (expired, signed out everywhere).
    SignedOut,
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
    pub offer: Option<Offer>,
    /// The account of the app's own VRChat session, not linked and not the one offered: Settings links it on a press
    /// (never Home, never a popup).
    #[serde(default)]
    pub session_offer: Option<Offer>,
    /// The VRChat account of the app's own VRChat session (Settings' Confirm on a claimed account).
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

impl Status {
    /// Whether `vrchat_id` can be proven by this app now (its session is that account, the link is only a claim).
    pub fn can_confirm(&self, vrchat_id: &str) -> bool {
        self.session.as_deref().is_some_and(|s| s.eq_ignore_ascii_case(vrchat_id)) && self.accounts.iter().any(|a| a.vrchat_id.eq_ignore_ascii_case(vrchat_id) && !a.proven)
    }
}

/// What a surface asks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ask {
    /// Yes: link the account offered (and prove it with this app's session of it, when there is one).
    Link { vrchat_id: String },
    /// Settings' explicit Link of the account this app's VRChat session is signed in to (claimed, and proven by it).
    LinkSession { vrchat_id: String },
    /// Not now: the section goes until the app starts again.
    NotNow { vrchat_id: String },
    /// Don't ask again for this account (on this computer, for this member).
    Never { vrchat_id: String },
    /// The popup closed (its cross, Escape): the section stays.
    PopupClosed { vrchat_id: String },
    /// Prove a claimed account with this app's VRChat session of it (Settings).
    Confirm { vrchat_id: String },
    Unlink { vrchat_id: String },
    /// "Report a problem with this link": a case for Orbiters staff (b1203 r3).
    Report { vrchat_id: String },
    Primary { vrchat_id: String },
    /// Read the list again (Settings opened).
    Refresh,
}
