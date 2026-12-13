//! Shared snapshot state and commands for rich social notifications (batch 1211):
//! - Group photo announcements (`[Group photo]` marker on VRChat `group.announcement` notifications),
//!   plus the poster's 15-minute opt-in auto-invite session;
//! - "Want to play with you" notifications received from Orbiters N4N0 friends.

use serde::{Deserialize, Serialize};

/// Shared notification state carried in [`crate::state::Snapshot`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SocialNoticeState {
    /// Active larger notification card for a received `[Group photo]` announcement.
    pub group_photo: Option<GroupPhotoCard>,
    /// Active notification card for a received "Want to play with you" ping.
    pub want_to_play: Option<WantToPlayCard>,
    /// Author's active 15-minute auto-invite session after posting a group photo announcement.
    pub auto_invite: Option<AutoInviteStatus>,
}

/// A received `[Group photo]` group announcement displayed as a larger notification card.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GroupPhotoCard {
    /// Local monotonic card id (for overlays, dismissal, pointing and holding).
    pub id: u64,
    /// VRChat notification id (`not_…`).
    pub notification_id: String,
    pub group_id: String,
    pub group_name: String,
    pub group_icon: String,
    pub title: String,
    /// Announcement message with the trailing `[Group photo]` marker removed.
    pub message: String,
    pub author_id: String,
    pub author_name: String,
    pub until_ms: u64,
    pub for_ms: u64,
    #[serde(default)]
    pub action: InviteAction,
}

impl GroupPhotoCard {
    pub fn up(&self, now_ms: u64) -> bool {
        self.until_ms > now_ms
    }

    pub fn pressable(&self) -> bool {
        matches!(self.action, InviteAction::Idle | InviteAction::Failed { .. })
    }
}

/// Progress/result of pressing "Invite me" on a [`GroupPhotoCard`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InviteAction {
    #[default]
    Idle,
    Working,
    /// Joined directly or self-invited without needing the author to act.
    Joined { label: String },
    /// Sent a `requestInvite` to the poster (whose N4N0 can answer automatically).
    Requested,
    /// Could not send automatically; pressable to retry.
    Failed { reason: String },
}

/// A received "Want to play with you" ping displayed at bottom-center in VR and in the corner on desktop.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WantToPlayCard {
    pub id: u64,
    pub from_id: String,
    pub from_name: String,
    pub from_icon: String,
    /// Short one-line context (for example the friend's current world when visible).
    pub subtitle: String,
    /// True when the recipient is currently in a VRChat instance they can invite the friend to directly.
    pub can_invite: bool,
    #[serde(default)]
    pub action: WantToPlayAction,
    pub until_ms: u64,
    pub for_ms: u64,
}

impl WantToPlayCard {
    pub fn up(&self, now_ms: u64) -> bool {
        self.until_ms > now_ms
    }

    pub fn pressable(&self) -> bool {
        matches!(self.action, WantToPlayAction::Idle | WantToPlayAction::Failed { .. })
    }
}

/// Progress/result of pressing the primary button on a [`WantToPlayCard`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WantToPlayAction {
    #[default]
    Idle,
    Sending,
    Invited,
    Failed { reason: String },
}

/// Active auto-invite status shown to the author of a group photo announcement (with a Stop button).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutoInviteStatus {
    pub group_id: String,
    pub group_name: String,
    pub until_ms: u64,
    pub sent_count: u32,
}

impl AutoInviteStatus {
    pub fn active(&self, now_ms: u64) -> bool {
        self.until_ms > now_ms
    }

    pub fn minutes_left(&self, now_ms: u64) -> u64 {
        self.until_ms.saturating_sub(now_ms).div_ceil(60_000)
    }
}

/// Commands from the window, VR overlay, or desktop overlay to the service.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SocialNoticeCommand {
    /// "Invite me" pressed on the group photo card.
    GroupPhotoInviteMe { id: u64 },
    DismissGroupPhoto { id: u64 },
    PointedGroupPhoto { id: u64 },
    HeldGroupPhoto { id: u64 },
    /// Author pressed Stop on the 15-minute auto-invite session.
    StopAutoInvite,
    /// Primary action pressed on the "Want to play with you" card (invites when `can_invite`, else opens Social).
    WantToPlayAct { id: u64 },
    DismissWantToPlay { id: u64 },
    PointedWantToPlay { id: u64 },
    HeldWantToPlay { id: u64 },
}
