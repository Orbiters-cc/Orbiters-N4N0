//! `controller::social`'s part of the state (moved here unchanged: the state is below the service, `layers`).

use orbiters_core::social::{Entry, Read, SeenVideo, Visit};
use orbiters_i18n::tr;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// What the Social tab and the overlay's Social window read.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Status {
    /// The VRChat account it is of.
    pub account: Option<String>,
    /// Invite requests still awaiting an answer, keyed by VRChat user id.
    #[serde(default)]
    pub requested: BTreeMap<String, i64>,
    /// Each person's newest entries, oldest first.
    pub threads: BTreeMap<String, Vec<Entry>>,
    /// The people with an entry, the newest conversation first, and its time.
    pub recent: Vec<(String, i64)>,
    /// Names of people met who are not in the friends list.
    pub names: BTreeMap<String, String>,
    /// The instances history asked for.
    pub history: Option<History>,
    /// Whether Orbiters takes reports of messages from this member (`GET /n4n0/message-reports`, behind its gate): the app
    /// offers Report only on `Some(true)` (batch 1201 D round 3).
    #[serde(default)]
    pub reports_open: Option<bool>,
    /// The reports of this run, by the reported message's key: what each bubble says of it.
    #[serde(default)]
    pub reports: BTreeMap<String, ReportState>,
    /// Orbiters messages for the account on show (batch 1204, contracts `Docs/n4n0-messages.md`).
    #[serde(default)]
    pub orbiters: Orbiters,
    /// Each person's Orbiters messages the person has not seen yet.
    #[serde(default)]
    pub unread: BTreeMap<String, usize>,
    /// Presence heatmap and common presence for the desktop profile modal (batch 1211).
    #[serde(default)]
    pub heatmap_desktop: Option<orbiters_core::presence_history::PresenceHeatmap>,
    /// Presence heatmap and common presence for the overlay's Social sheet (batch 1211).
    #[serde(default)]
    pub heatmap_overlay: Option<orbiters_core::presence_history::PresenceHeatmap>,
    /// The other five periods, from this same read of the open friend's history.
    /// Dropped with the overlay subscription, never stored on disk.
    pub overlay_periods: Vec<orbiters_core::presence_history::PresenceHeatmap>,
    /// "Want to play with you" signals for the account on show (batch 1211).
    #[serde(default)]
    pub play_intents: PlayIntents,
}

impl Status {
    /// Unix time of a successful request still worth showing. This is informational only.
    pub fn requested_at(&self, account: &str, person: &str, now: i64) -> Option<i64> {
        if self.account.as_deref() != Some(account) {
            return None;
        }
        self.requested.get(person).copied().filter(|at| (0..orbiters_core::social::REQUEST_REMINDER_SECS).contains(&now.saturating_sub(*at)))
    }

    pub fn overlay_period(&self, person: &str, period: orbiters_core::presence_history::Period) -> Option<&orbiters_core::presence_history::PresenceHeatmap> {
        let first = self.heatmap_overlay.as_ref().filter(|h| h.person == person)?;
        if first.period == period {
            return Some(first);
        }
        self.overlay_periods.iter().find(|h| h.person == person && h.period == period && h.computed_at == first.computed_at)
    }

    pub fn heatmap(&self, surface: crate::ipc::PresenceSurface) -> Option<&orbiters_core::presence_history::PresenceHeatmap> {
        match surface {
            crate::ipc::PresenceSurface::Desktop => self.heatmap_desktop.as_ref(),
            crate::ipc::PresenceSurface::Overlay => self.heatmap_overlay.as_ref(),
        }
    }

    pub fn heatmap_mut(&mut self, surface: crate::ipc::PresenceSurface) -> &mut Option<orbiters_core::presence_history::PresenceHeatmap> {
        match surface {
            crate::ipc::PresenceSurface::Desktop => &mut self.heatmap_desktop,
            crate::ipc::PresenceSurface::Overlay => &mut self.heatmap_overlay,
        }
    }
}

/// One active "Want to play with you" signal (sent or received).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayIntent {
    /// The friend's VRChat user id (`usr_…`).
    pub vrchat_id: String,
    /// Unix seconds when it was last activated/refreshed (determines the 7d full + 30d fade curve).
    pub set_at: i64,
    /// Received: who it is as their notice says it, for when the friends list does not have them (it is still coming in). Empty when
    /// nobody here can name them.
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub icon: String,
}

impl PlayIntent {
    pub fn of(vrchat_id: impl Into<String>, set_at: i64) -> Self {
        Self { vrchat_id: vrchat_id.into(), set_at, ..Default::default() }
    }
}

/// "Want to play with you" state for the current VRChat account (`controller::social_messages`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayIntents {
    /// Signed in to Orbiters with a linked VRChat account Orbiters takes for it (proven, or claimed where that is enough), and it answered.
    pub open: bool,
    /// Friends who want to play with you (not dismissed, not expired), newest first.
    pub received: Vec<PlayIntent>,
    /// Friends you clicked "Want to play with you" for (not expired), newest first.
    pub sent: Vec<PlayIntent>,
    /// Mutual VRChat friends who have Orbiters - N4N0 with an Orbiters account and a linked VRChat account Orbiters takes for it.
    pub eligible: std::collections::BTreeSet<String>,
    /// Friend id currently in flight (set/stop/dismiss), if any.
    pub busy: Option<String>,
    /// Short error from the last action, if any.
    pub error: Option<String>,
}

impl PlayIntents {
    /// Whether the "Want to play with you" button should be shown for `vrchat_id`.
    /// Only true when Orbiters named them ([`Self::eligible`]) and the friend is not a service account.
    pub fn is_eligible(&self, vrchat_id: &str) -> bool {
        self.open && !orbiters_core::service_accounts::is_service(vrchat_id) && self.eligible.contains(vrchat_id)
    }

    /// The active sent intent toward `vrchat_id` at `now` (if any, brightness > 0).
    pub fn sent_to(&self, vrchat_id: &str, now: i64) -> Option<(&PlayIntent, f32)> {
        self.sent.iter().find(|p| p.vrchat_id == vrchat_id).and_then(|p| {
            let b = orbiters_core::social::play_intent_brightness(p.set_at, now);
            (b > 0.0).then_some((p, b))
        })
    }

    /// Active received intents at `now` (brightness > 0), keeping newest-first order.
    pub fn active_received(&self, now: i64) -> Vec<(&PlayIntent, f32)> {
        self.received
            .iter()
            .filter_map(|p| {
                let b = orbiters_core::social::play_intent_brightness(p.set_at, now);
                (b > 0.0).then_some((p, b))
            })
            .collect()
    }
}

/// Where Orbiters messages stand (`controller::social_messages`). Nothing of them shows while `open` is false.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Orbiters {
    /// Orbiters carries them for this member (its gate answered), Orbiters - N4N0 is signed in and its VRChat account is known.
    pub open: bool,
    /// The friends (VRChat ids) who can get them now: they run Orbiters - N4N0 signed in to Orbiters too.
    pub reachable: std::collections::BTreeSet<String>,
    /// Messages on their way, or not sent (with why), oldest first.
    pub pending: Vec<Pending>,
    /// The people muted on this computer.
    pub muted: std::collections::BTreeSet<String>,
    /// Why messages cannot go out now although Orbiters carries them (this VRChat account is not linked…), in the person's language.
    pub problem: Option<String>,
}

/// A message the person sent that Orbiters has not taken yet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pending {
    /// The message's own id (the same on a retry, so it is never sent twice).
    pub op: String,
    /// Their VRChat id.
    pub to: String,
    pub text: String,
    /// Unix seconds.
    pub at: i64,
    /// Not sent: why. `None`: on its way.
    pub failed: Option<String>,
}

/// The most characters of an Orbiters message (the contract's `text_max`).
pub const ORBITERS_TEXT_MAX: usize = 1000;

/// What kind of message a report is about (contracts `Docs/n4n0-message-reports.md`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReportKind {
    /// A VRChat invite's message, from a VRChat user.
    Invite,
    /// A VRChat invite request's message.
    Request,
    /// A VRChat boop.
    Boop,
    /// An answer of N4N0's assistant.
    Answer,
    /// An Orbiters message (batch 1204), from a member of Orbiters.
    Orbiters,
}

impl ReportKind {
    /// Whether it came through VRChat (Orbiters cannot act on a VRChat account).
    pub fn vrchat(self) -> bool {
        !matches!(self, ReportKind::Answer | ReportKind::Orbiters)
    }
}

/// Who wrote a line of a report's surrounding messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Party {
    Them,
    You,
    N4n0,
}

/// One surrounding message a report includes (only when the person ticked it).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportLine {
    pub from: Party,
    pub text: String,
    /// Unix seconds.
    pub at: i64,
}

/// A report as the person confirmed it: exactly what goes to Orbiters.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageReport {
    /// The message's key in the app: its bubble shows the report's state.
    pub key: String,
    pub kind: ReportKind,
    /// Who sent it: their VRChat id (`usr_…`), or the answer's id (`answer-<ms>`).
    pub from: String,
    pub text: String,
    /// Unix seconds.
    pub at: i64,
    pub context: Vec<ReportLine>,
    /// One of the server's reasons for its kind.
    pub reason: String,
    pub note: String,
}

/// Where a report stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReportState {
    Sending,
    /// Orbiters filed it (a new case).
    Sent,
    /// Orbiters already had this person's report of this message.
    AlreadySent,
    /// Not sent: why, in the person's language.
    Failed(String),
}

/// Someone's instances history, newest first.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct History {
    pub person: String,
    pub visits: Vec<Visit>,
    /// Which apps' logs were read.
    pub read: Read,
    /// The videos seen together, newest first (what the app saw in the room, and the video history's plays matched to the
    /// visits together).
    #[serde(default)]
    pub videos: Vec<SeenVideo>,
    /// Still being read.
    pub loading: bool,
}

/// A message that can be copied and reported, as its conversation shows it: in the window (`pages::message_actions`) and on the overlay's Social sheet alike.
#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    /// Its key in the app (a VRChat notification's id, `answer-<ms>`…): its report's state is kept under it.
    pub key: String,
    pub kind: ReportKind,
    /// Who sent it: their VRChat id, or the answer's id (`answer-<ms>`).
    pub from: String,
    /// Their name, as shown.
    pub from_name: String,
    pub text: String,
    /// Unix seconds.
    pub at: i64,
    /// The messages around it in its conversation (a few each side), sent only if the person includes them.
    pub around: Vec<ReportLine>,
    /// The person's own message: copied, never reported (nobody reports themselves).
    pub own: bool,
}

/// The id an answer of N4N0's goes by (the app is not given the server's turn id; staff find the turn by member and time).
pub fn answer_id(at_ms: u64) -> String {
    format!("answer-{at_ms}")
}

/// Report is offered: Orbiters takes reports from this member, it is not the person's own message, and not reported yet.
pub fn can_report(snap: &crate::state::Snapshot, m: &Message) -> bool {
    !m.own && snap.social.reports_open == Some(true) && !matches!(snap.social.reports.get(&m.key), Some(ReportState::Sending | ReportState::Sent | ReportState::AlreadySent))
}

/// The reasons offered for a kind of message, as the server takes them, with their words.
pub fn reasons(kind: ReportKind) -> Vec<(&'static str, &'static str)> {
    if kind == ReportKind::Answer {
        vec![
            ("assistant_feedback", tr("Wrong or unhelpful")),
            ("harassment", tr("Offensive")),
            ("personal_data", tr("Personal data")),
            ("illegal_content", tr("Illegal content")),
            ("other", tr("Something else")),
        ]
    } else {
        vec![
            ("harassment", tr("Harassment or threats")),
            ("scam", tr("Scam")),
            ("spam", tr("Spam")),
            ("personal_data", tr("Personal data")),
            ("illegal_content", tr("Illegal content")),
            ("other", tr("Something else")),
        ]
    }
}

/// What the person confirmed, as it is sent.
pub fn confirmed(m: &Message, reason: &str, note: &str, include: bool) -> MessageReport {
    MessageReport {
        key: m.key.clone(),
        kind: m.kind,
        from: m.from.clone(),
        text: m.text.clone(),
        at: m.at,
        context: if include { m.around.clone() } else { Vec::new() },
        reason: reason.to_string(),
        note: note.trim().chars().take(NOTE_MAX).collect(),
    }
}

/// The note's most characters (the server's).
pub const NOTE_MAX: usize = 1000;
