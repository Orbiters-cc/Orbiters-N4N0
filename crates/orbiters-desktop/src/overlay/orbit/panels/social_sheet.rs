//! Social in the overlay (batch 1201 D; one chat screen since batch 1202, Enzo: "Fuse those two screens [the separate Message page and
//! the Social window] to make it look closer to what we have in the desktop window"). The window's Social tab (`crate::pages::social`)
//! made for a laser and a mouse: the people on the left as ONE list that scrolls (N4N0 first, the people in your instance, then every
//! friend in the window's friends column's sections and order, a search over it: [`Listing`]), the open one on the right as a chat: its head with compact Boop,
//! Invite, Request and Instances, what passed between you as bubbles filling the rest (`controller/social.rs`), scrolling on its own
//! (never one inside the other), and the composer at the foot: what a message goes with, the field, the microphone and Send. Typing
//! never leaves the screen: the computer's keyboard types in the field (the service hands its keys over, as Worlds' search has them),
//! and in a headset the page's own keys come up under the conversation.
//!
//! Two lists scroll on one page: the sheet's one scroll ([`Facts::gallery_scroll`]) belongs to the list the pointer is over, the other
//! keeps its place here ([`SocialFacts::list_scroll`], [`SocialFacts::talk_from_end`]); they change hands only at rest ([`SocialList`]).
//!
//! The quick menu's row over Now playing ([`wing_items`]): N4N0 and friends' faces, More, and one slim field "Ask N4N0 / Message
//! friend" with the microphone inside its right end (the owner's mockup). All tools' Social tile ([`tile_items`]) is live: friends
//! online by their faces, how many are online and in joinable instances, the newest boop or invite. Faces are the people's real
//! pictures ([`super::super::faces`]), their initial while one loads.

use super::*;
use crate::pages::launcher::list as column;
use crate::state::Snapshot;
use orbiters_core::launcher::{Friend, InviteKind, LauncherState, Presence, Source, Whereabouts};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use orbiters_core::social::{Kind, Way};
use orbiters_n4n0_core::menu::{FieldCursor, KeyboardLayout};

pub const TITLE: &str = mark("Social");
pub const OPEN_WHY: &str = mark("Your friends and N4N0: boop, invite, ask for an invite with a message, see where people were.");
pub const TILE_LINE: &str = mark("Message friends and N4N0");

/// A message to a friend rides on one of VRChat's saved messages: 64 characters (`orbiters_core::social`).
pub const MESSAGE_MOST: usize = 64;
/// What N4N0 is asked in one go, at most.
pub const ASK_MOST: usize = 500;


const LIST_X: f32 = 12.0;
const LIST_W: f32 = 290.0;
const LIST_TOP: f32 = 8.0;
const LIST_BOTTOM: f32 = 568.0;
const ROW_H: f32 = 58.0;
const ROW_GAP: f32 = 6.0;
/// The search over the people (batch 1202 round 5, Enzo: "Put a search bar on the top left of this window"), and where the people's
/// list starts under it.
const FIND_H: f32 = 44.0;
/// Under the search, its "only friends with N4N0" box (batch 1213): a quiet row, laser-sized.
const ONLY_H: f32 = 34.0;
const PEOPLE_TOP: f32 = LIST_TOP + FIND_H + 4.0 + ONLY_H + 4.0;
/// A section's header in the list (the window's friends column's: in the game, on the website, offline; a favourite group's).
const SECTION_H: f32 = 34.0;
/// "Want to play with you" grid header and one row (4 circular profile pics) in the People list (batch 1211).
const PLAY_HEAD_H: f32 = 30.0;
const PLAY_ROW_H: f32 = 82.0;
const PLAY_COLS: usize = 4;
/// "Want to play with you" pill right under the 5 circular head buttons (batch 1211).
const PLAY_BTN_TOP: f32 = HEAD_TOP + HEAD_H + 6.0;
const PLAY_BTN_H: f32 = 40.0;
const PLAY_BTN_W: f32 = 244.0;
/// The list's foot: friends still being read, nobody found, signed out.
const FOOT_H: f32 = 64.0;
/// The most lines the words in place of an empty list take: nothing is under them, so they are never cut short (batch 1332: German was).
const FOOT_ROWS: usize = 6;
/// The rows a turn hands to the painter: the ones within this much of the view, the view taken by steps of [`WINDOW_STEP`] (so the
/// facts change once a step while scrolling, not every pixel).
const WINDOW_MARGIN: f32 = 640.0;
const WINDOW_STEP: f32 = 512.0;
/// The people's list's scroll bar, between it and the conversation.
pub const LIST_BAR_X: f32 = LIST_X + LIST_W + 2.0;
const PANE_X: f32 = 344.0;
const PANE_R: f32 = 1012.0;
/// The conversation's right edge: its scroll bar takes the page's.
const TALK_R: f32 = 986.0;
const HEAD_TOP: f32 = 10.0;
const HEAD_H: f32 = 52.0;
/// Compressed friend-only presence heatmap strip under a friend's head (batch 1211).
const STRIP_TOP: f32 = 66.0;
const TALK_TOP: f32 = 74.0;
const TALK_BOTTOM: f32 = 480.0;
const STATUS_Y: f32 = 492.0;
const BAR_TOP: f32 = 506.0;
const BAR_H: f32 = 58.0;
const BUTTON_H: f32 = 44.0;
const KEY_H: f32 = 46.0;
const KEY_GAP: f32 = 6.0;
const KEYS_TOP: f32 = TALK_BOTTOM - 5.0 * KEY_H - 4.0 * KEY_GAP;
/// The ground the page's keys lie on, and where what is over them ends.
const KEYS_GROUND: Rect = Rect { min: Pos2 { x: PANE_X - 8.0, y: KEYS_TOP - 8.0 }, max: Pos2 { x: PANE_R + 8.0, y: TALK_BOTTOM + 8.0 } };
pub(super) const OVER_KEYS: f32 = KEYS_TOP - 14.0;
/// The chip of a picture joined to the message, over the composer.
const ATTACHED_TOP: f32 = BAR_TOP - 4.0 - 46.0;

/// Whose conversation, as a press names it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SocialKey {
    #[default]
    N4n0,
    Room,
    /// A person, by [`share_sheet::person_key`] of their VRChat id.
    Person(u64),
}

/// Which of the page's two lists has the sheet's scroll now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SocialList {
    #[default]
    People,
    Talk,
}

/// Where a face's picture is: its address (may be empty) and whose it is (a `usr_…` id; empty: none to read).
pub type Face = (String, String);

/// A row of the list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SocialRow {
    pub key: SocialKey,
    pub name: String,
    pub line: String,
    pub world: Option<u64>,
    /// Their status's colour (none: no dot).
    pub dot: Option<Color32>,
    pub lit: bool,
    pub face: Face,
    /// Its top in the list (0: the list's top, scrolled or not).
    pub top: f32,
    /// A section's header, not a person: how many it holds, and whether it is a favourite group's inside the favourites. Its words are
    /// [`SocialRow::name`]; it is not pressed.
    pub header: Option<(usize, bool)>,
}

/// What the people's list ends with, under its last row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ListFoot {
    #[default]
    None,
    /// The friends are being read from VRChat: more come.
    Reading,
    /// The search finds nobody.
    Nobody,
    SignedOut,
    /// Signed in, read, and no friend at all.
    Empty,
    /// Only friends with N4N0 asked for, and none of them has it (batch 1213); or who has it is not known (not signed in to Orbiters with this VRChat account).
    NoneWithN4n0,
    /// The same where Orbiters takes verified links alone: a friend who linked theirs may have it all the same.
    NoneVerified,
    N4n0Unknown,
    /// "Let my VRChat friends find me" is off, or this account's link is not one Orbiters answers for: who has it is not known here.
    N4n0CodesOff,
    N4n0Unverified,
}

/// "Want to play with you" button state for the currently open eligible friend.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlayButtonFacts {
    /// 0.0 = off, 1.0 = lit (first 7 days), 0.0..1.0 = fading over next 30 days.
    pub brightness: f32,
    pub busy: bool,
}

/// One profile-picture tile in the "Want to play with you" grid above the friend list.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayGridTile {
    pub key: SocialKey,
    pub id: String,
    pub name: String,
    pub face: Face,
    pub dot: Option<Color32>,
    pub brightness: f32,
    /// Top of its grid row in the People list (0 = top of list).
    pub top: f32,
    /// Column 0..PLAY_COLS in that row.
    pub col: usize,
}

/// One entry of the people's list.
#[derive(Clone, Debug)]
enum Entry {
    N4n0,
    Room,
    PlayHead { count: usize },
    PlayRow(Vec<(String, i64)>),
    Header { section: column::Section, name: String, count: usize },
    /// A friend, by their index in [`LauncherState::friends`].
    Person(usize),
}

impl Entry {
    fn height(&self) -> f32 {
        match self {
            Entry::Header { .. } => SECTION_H,
            Entry::PlayHead { .. } => PLAY_HEAD_H,
            Entry::PlayRow(_) => PLAY_ROW_H,
            _ => ROW_H + ROW_GAP,
        }
    }
}

/// Cached windowed slice of built `SocialRow`s inside `Laid`, reused across pure scroll ticks within one `WINDOW_STEP`.
struct LaidWindow {
    step_bits: u32,
    open: SocialKey,
    room_len: usize,
    language: orbiters_i18n::Language,
    play_now: i64,
    rows: Arc<Vec<SocialRow>>,
    play_head: Option<(f32, usize)>,
    play_grid: Vec<PlayGridTile>,
}

/// The list laid for one friends list, search and room.
struct Laid {
    launcher: Arc<LauncherState>,
    query: String,
    room: bool,
    play_sig: u64,
    /// The friends kept, when only those with N4N0 are: their ids' digest.
    only_sig: Option<u64>,
    /// Each entry with its top.
    entries: Vec<(Entry, f32)>,
    /// Where the entries end, and how many friends they hold.
    end: f32,
    people: usize,
    /// Each friend's index by their key.
    keys: HashMap<u64, usize>,
    /// Cached built window for the active scroll step (zero-copy `Arc` clone across scroll frames).
    window: Option<LaidWindow>,
}

impl Laid {
    fn new(
        launcher: Arc<LauncherState>,
        query: String,
        room: bool,
        play_sig: u64,
        play_active: Vec<(String, i64)>,
        keys: HashMap<u64, usize>,
        only: Option<(&std::collections::BTreeSet<String>, u64)>,
    ) -> Self {
        let mut laid: Vec<Entry> = Vec::new();
        // N4N0 and the room while nothing is searched; then "Want to play with you" grid (when non-empty),
        // then the window's own sections, in its order, nothing folded — all one single scrolling list.
        if query.is_empty() {
            laid.push(Entry::N4n0);
            if room {
                laid.push(Entry::Room);
            }
        }
        if !play_active.is_empty() {
            laid.push(Entry::PlayHead { count: play_active.len() });
            for chunk in play_active.chunks(PLAY_COLS) {
                laid.push(Entry::PlayRow(chunk.to_vec()));
            }
        }
        let keep = |f: &Friend| only.is_none_or(|(ids, _)| ids.contains(&f.id));
        for row in column::rows_kept(&launcher, &query, &HashSet::new(), &keep) {
            match row {
                column::Row::Header { section, name, count, .. } => laid.push(Entry::Header { section, name, count }),
                column::Row::Person { friend, .. } => laid.push(Entry::Person(friend)),
                _ => {}
            }
        }
        let people = laid.iter().filter(|e| matches!(e, Entry::Person(_))).count();
        let mut y = 0.0;
        let entries = laid
            .into_iter()
            .map(|e| {
                let top = y;
                y += e.height();
                (e, top)
            })
            .collect();
        Laid { launcher, query, room, play_sig, only_sig: only.map(|o| o.1), entries, end: y, people, keys, window: None }
    }
}

/// Social's people as the window's friends column orders them ([`column::rows`]: favourites in the game, in the game, on the website,
/// offline), found by its search ([`column::matches`]) over every friend the list holds, read or not yet shown. Laid once for each new
/// friends list or search and kept between turns: a turn takes only the rows near the view from it, so a list of thousands is never
/// copied, measured or painted whole on the overlay's turn. The copies of a [`SocialState`] share it.
#[derive(Clone, Default)]
pub struct Listing {
    laid: Arc<Mutex<Option<Laid>>>,
    preview: Arc<Mutex<Option<Preview>>>,
}

/// The six friends beside the Quick Menu and the eight on All tools. Keep only the
/// displayed names and face addresses, not another copy of a past conversation or world.
struct Preview {
    launcher: std::sync::Weak<LauncherState>,
    recent: Vec<(String, i64)>,
    world: std::sync::Weak<orbiters_core::vrchat_log::WorldState>,
    running: bool,
    services: Arc<orbiters_core::service_accounts::List>,
    wing: Arc<Vec<(SocialKey, String, Face)>>,
    tile: Arc<SocialTile>,
}

impl PartialEq for Listing {
    /// What is kept to save work: never what tells two states apart.
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl std::fmt::Debug for Listing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Listing") // i18n: not shown (a debug name)
    }
}

impl Listing {
    /// Reuse the index of the currently displayed roster. On a replacement snapshot
    /// the first press may precede layout, so resolve against the new roster then.
    pub fn person(&self, snap: &Snapshot, key: u64) -> Option<String> {
        if let Some(laid) = self.laid.locked().as_ref().filter(|l| Arc::ptr_eq(&l.launcher, &snap.launcher.arc())) {
            if let Some(&i) = laid.keys.get(&key) {
                return Some(laid.launcher.friends[i].id.clone());
            }
        }
        person_of(snap, key)
    }

    /// `see` reads the list for `snap`'s friends, `query`, the room, and active play intents, laid again only when one changed.
    fn with<R>(&self, snap: &Snapshot, query: &str, room: bool, now: i64, only: bool, see: impl FnOnce(&mut Laid) -> R) -> R {
        let launcher = snap.launcher.arc();
        let kept = only.then(|| with_n4n0(snap));
        let only_sig = kept.as_ref().map(|ids| {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            ids.hash(&mut h);
            h.finish()
        });
        let query_trimmed = query.trim();
        let query_lower = if query_trimmed.is_empty() {
            std::borrow::Cow::Borrowed("")
        } else {
            std::borrow::Cow::Owned(query_trimmed.to_lowercase())
        };
        let (play_active, play_sig) = if snap.social.play_intents.received.is_empty() {
            (Vec::new(), 0u64)
        } else {
            let active: Vec<(String, i64)> = snap
                .social
                .play_intents
                .received
                .iter()
                .filter(|p| orbiters_core::social::play_intent_brightness(p.set_at, now) > 0.0)
                .filter(|p| launcher.friend(&p.vrchat_id).is_some_and(|f| column::matches(f, &query_lower)))
                .map(|p| (p.vrchat_id.clone(), p.set_at))
                .collect();
            let sig = if active.is_empty() {
                0u64
            } else {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                for (id, set_at) in &active {
                    id.hash(&mut h);
                    set_at.hash(&mut h);
                }
                h.finish()
            };
            (active, sig)
        };
        let mut held = self.laid.locked();
        let fresh = held.as_ref().is_some_and(|l| Arc::ptr_eq(&l.launcher, &launcher) && l.query == *query_lower && l.room == room && l.play_sig == play_sig && l.only_sig == only_sig);
        if !fresh {
            let keys = match held.take() {
                Some(l) if Arc::ptr_eq(&l.launcher, &launcher) => l.keys,
                _ => launcher.friends.iter().enumerate().map(|(i, f)| (share_sheet::person_key(&f.id), i)).collect(),
            };
            *held = Some(Laid::new(launcher, query_lower.into_owned(), room, play_sig, play_active, keys, kept.as_ref().zip(only_sig)));
        }
        see(held.as_mut().expect("laid just now"))
    }
}

/// The friends every N4N0 feature works with (batch 1213): they run Orbiters - N4N0 signed in to Orbiters with their VRChat account linked, as Orbiters
/// answers for "Want to play with you" (`PlayIntents::eligible`) and for Orbiters messages (`Orbiters::reachable`). Service accounts are never among them.
pub fn with_n4n0(snap: &Snapshot) -> std::collections::BTreeSet<String> {
    let social = &snap.social;
    let play = social.play_intents.open.then_some(&social.play_intents.eligible).into_iter().flatten();
    let messages = social.orbiters.open.then_some(&social.orbiters.reachable).into_iter().flatten();
    play.chain(messages).filter(|id| !orbiters_core::service_accounts::is_service(id)).cloned().collect()
}

/// Whether the friends list shows only those with N4N0: as pressed, else as the settings keep it.
pub fn only_with_n4n0(snap: &Snapshot, state: &SocialState) -> bool {
    state.with_n4n0.unwrap_or(snap.settings.orbit.friends_with_n4n0)
}

/// A section's words, as the window's friends column says them.
fn section_words(section: column::Section, name: &str) -> String {
    use column::Section;
    match section {
        Section::Favourites => tr_ctx("friends section", "Favourites").to_string(),
        Section::FavouriteGroup => name.to_string(),
        Section::OtherFavourites => tr_ctx("favourite group", "Other").to_string(),
        Section::InGame => tr_ctx("friends section", "In game").to_string(),
        Section::Website => tr_ctx("friends section", "On the website").to_string(),
        Section::Offline => tr_ctx("friends section", "Offline").to_string(),
        Section::Service => tr_ctx("friends section", "Service accounts").to_string(),
    }
}

/// The first friend `query` finds, in the list's order (what Enter opens).
pub fn first_found(snap: &Snapshot, query: &str) -> Option<SocialKey> {
    column::rows(&snap.launcher, query, &HashSet::new()).into_iter().find_map(|r| match r {
        column::Row::Person { friend, .. } => snap.launcher.friends.get(friend).map(|f| SocialKey::Person(share_sheet::person_key(&f.id))),
        _ => None,
    })
}

/// One line of the open conversation.
#[derive(Clone, Debug, PartialEq)]
pub struct SocialLine {
    pub out: bool,
    /// Said by the app (an alert, a note): centred, small.
    pub system: bool,
    pub icon: &'static str,
    pub words: String,
    pub quote: String,
    pub when: String,
    /// What its report came to, under it ([`pages::message_actions`]'s words): the words, and whether it failed.
    pub ack: Option<(String, bool)>,
}

/// A message pressed (batch 1202 round 2): a line of a friend's conversation, or a line of N4N0's (by its index), Copy and
/// Report… offered for it over the composer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SocialSel {
    Line(usize),
    Answer(usize),
}

/// The report of a message, as the overlay shows it before anything is sent (the window's dialog, `pages::message_actions`):
/// the message, the reason picked, whether its surrounding messages go too.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReportView {
    pub text: String,
    pub from_name: String,
    /// Came through VRChat (Orbiters cannot act on a VRChat account; their profile's own report is VRChat's).
    pub vrchat: bool,
    pub reasons: Vec<(&'static str, &'static str)>,
    pub reason: Option<usize>,
    pub include: bool,
    /// How many surrounding messages there are to include.
    pub around: usize,
}

/// The message a selection names, as `pages::message_actions` reports and copies it: a friend's entry (the 80 newest shown),
/// or an N4N0 line. `None` for what cannot be (a friend alert, a line gone).
pub fn message_of(snap: &Snapshot, open: SocialKey, sel: SocialSel) -> Option<crate::parts::social::Message> {
    use crate::parts::social::{answer_id, Message};
    use crate::parts::social::{Party, ReportKind, ReportLine};
    match (open, sel) {
        (SocialKey::Person(k), SocialSel::Line(i)) => {
            let id = person_of(snap, k)?;
            let name = friend(snap, &id).map(|f| f.name.clone()).or_else(|| snap.social.names.get(&id).cloned()).unwrap_or_default();
            let thread = snap.social.threads.get(&id)?;
            let at = thread.len().saturating_sub(80) + i;
            let e = thread.get(at)?;
            let text_of = |e: &orbiters_core::social::Entry| match &e.kind {
                Kind::Invite { message, .. } | Kind::Request { message, .. } => message.clone(),
                Kind::Message { text } => text.clone(),
                _ => String::new(),
            };
            let kind = match &e.kind {
                Kind::Invite { .. } => ReportKind::Invite,
                Kind::Request { .. } => ReportKind::Request,
                Kind::Boop { .. } => ReportKind::Boop,
                Kind::Message { .. } => ReportKind::Orbiters,
                Kind::Alert { .. } => return None,
            };
            let around = thread
                .iter()
                .enumerate()
                .filter(|(n, x)| *n != at && n.abs_diff(at) <= 3 && !text_of(x).is_empty())
                .map(|(_, x)| ReportLine { from: if x.way == Way::Out { Party::You } else { Party::Them }, text: text_of(x), at: x.at })
                .collect();
            Some(Message { key: e.id.clone(), kind, from: id, from_name: name, text: text_of(e), at: e.at, around, own: e.way == Way::Out })
        }
        (SocialKey::N4n0, SocialSel::Answer(i)) => {
            use orbiters_n4n0::status::N4n0Who;
            let lines = &snap.n4n0.lines;
            let line = lines.get(i)?;
            if !matches!(line.who, N4n0Who::You | N4n0Who::N4n0) {
                return None;
            }
            let around = lines
                .iter()
                .enumerate()
                .filter(|(n, l)| *n != i && n.abs_diff(i) <= 3 && matches!(l.who, N4n0Who::You | N4n0Who::N4n0))
                .map(|(_, l)| ReportLine { from: if l.who == N4n0Who::You { Party::You } else { Party::N4n0 }, text: l.text.clone(), at: (l.at_ms / 1000) as i64 })
                .collect();
            Some(Message { key: answer_id(line.at_ms), kind: ReportKind::Answer, from: answer_id(line.at_ms), from_name: "N4N0".into(), text: line.text.clone(), at: (line.at_ms / 1000) as i64, around, own: line.who == N4n0Who::You })
        }
        _ => None,
    }
}

/// What a report's state says under its message (the window's words), and whether it failed.
fn ack_of(snap: &Snapshot, key: &str) -> Option<(String, bool)> {
    use crate::parts::social::ReportState;
    Some(match snap.social.reports.get(key)? {
        ReportState::Sending => (tr("Reporting…").to_string(), false),
        ReportState::Sent | ReportState::AlreadySent => (tr("Reported to Orbiters").to_string(), false),
        ReportState::Failed(why) => (tr!("Report not sent: {why}", why = why), true),
    })
}

/// All tools' Social tile: what is live now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SocialTile {
    pub signed_in: bool,
    pub online: usize,
    /// Online in an instance others can join (a world shown, not a private one).
    pub joinable: usize,
    /// The newest boop, invite or invite request waiting: who, what it says, whose conversation it opens.
    pub unread: Option<(String, SocialKey)>,
    /// Friends online, the ones with you and talked with first.
    pub faces: Vec<(SocialKey, String, Face)>,
}

/// What the page draws.
#[derive(Clone, Debug, Default)]
pub struct SocialFacts {
    /// Whose faces the widgets of an arranged All tools need ([`super::all_tools`]).
    pub on_widgets: Vec<(SocialKey, Face)>,
    /// The list's rows near its view only ([`Listing`]), each at its [`SocialRow::top`].
    pub rows: Arc<Vec<SocialRow>>,
    /// How tall the whole list is, where its rows end (its foot under them), and its foot.
    pub list_h: f32,
    pub list_end: f32,
    pub foot: ListFoot,
    /// The list shows only the friends with N4N0 (batch 1213).
    pub with_n4n0: bool,
    /// What the search holds, its caret, and whether the keys type in it now (else in the composer's field).
    pub search: String,
    pub search_cursor: FieldCursor,
    pub finding: bool,
    pub open: SocialKey,
    /// The open one's name and line, and their face.
    pub head: (String, String),
    pub head_world: Option<u64>,
    pub head_face: Face,
    pub lines: Vec<SocialLine>,
    /// Their instances instead of the conversation.
    pub instances: bool,
    /// Instances: the world, its line, together.
    pub visits: Vec<(String, String, bool)>,
    pub visits_note: String,
    /// Under them: the videos seen together (the world, when).
    pub videos: Vec<(String, String)>,
    /// The people of your instance (the Room's page): their keys and names, whether each is a friend, their face.
    pub people: Vec<(u64, String, bool, Face)>,
    pub friend: bool,
    pub can_boop: bool,
    pub can_invite: bool,
    pub can_request: bool,
    /// The composer can send now (for a friend: signed in, and in an instance for an invite; for N4N0: its assistant is on).
    pub can_write: bool,
    /// Signed in on another of the member's computers: what goes to a person goes from there.
    pub elsewhere: Option<&'static str>,
    /// What a message goes with: an invite (else an invite request, or an Orbiters message when [`Self::orbiters`]).
    pub with_invite: bool,
    /// The open friend can get Orbiters messages (batch 1204): what is written goes through Orbiters unless it goes with
    /// an invite.
    pub orbiters: bool,
    /// Why the open friend cannot be called (Enzo, 2026-12-04): Orbiters answered who can get an N4N0 call and they are not
    /// among them (nor reachable by Orbiters messages, which also says they run N4N0 signed in). Call stays in its place,
    /// greyed out, and says this when pointed at or pressed. `None` when they can, or while that is not known.
    pub call_no: Option<String>,
    /// A send under way to the open one.
    pub busy: bool,
    /// The last send's outcome, for the open one: sent or not, what to say.
    pub said: Option<(bool, String)>,
    /// The quick menu's faces: N4N0's first, then the people.
    pub wing: Arc<Vec<(SocialKey, String, Face)>>,
    pub tile: Arc<SocialTile>,
    /// What is typed, its caret, and whether the field takes keys now.
    pub draft: String,
    pub draft_cursor: FieldCursor,
    pub typing: bool,
    /// The page's own keys show (a headset, while typing).
    pub keys: bool,
    pub keyboard: KeyboardLayout,
    /// The microphone: listening for the field (a friend's), N4N0 listening (its own conversation), whether it can.
    pub dictating: bool,
    pub listening: bool,
    pub can_dictate: bool,
    /// Which list has the sheet's scroll, where the people's list is while it has not, how far from its newest the conversation
    /// is while it has not.
    pub scroll_on: SocialList,
    pub list_scroll: f32,
    pub talk_from_end: f32,
    /// The pictures of the faces ready for the part being painted: whose, its texture, its size.
    pub pictures: Vec<(SocialKey, egui::TextureId, [usize; 2])>,
    /// A picture can be joined to the message now; the picture joined (its name, its thumbnail once loaded).
    pub can_attach: bool,
    pub attached: Option<String>,
    /// The attached picture's texture and pixel dimensions, when read (rounded to follow the pill frame).
    pub attached_picture: Option<(egui::TextureId, [usize; 2])>,
    /// N4N0's assistant, on or off, where N4N0 is on: its switch on N4N0's conversation (out of All tools with Ask N4N0's tile).
    pub assistant: Option<bool>,
    /// The message pressed: Copy, and Report… where Orbiters takes reports and it is not yours or reported already.
    pub selected: Option<SocialSel>,
    pub can_report: bool,
    /// N4N0's lines' reports' states, as its conversation's lines go.
    pub answer_acks: Vec<Option<(String, bool)>>,
    /// The report being written.
    pub report: Option<ReportView>,
    /// "Copied" shows for a moment.
    pub copied: bool,
    /// Presence heatmap + common presence for the open friend (batch 1211).
    pub heatmap: Option<orbiters_core::presence_history::PresenceHeatmap>,
    /// Whether the compressed heatmap strip under the head is expanded in place.
    pub heatmap_expanded: bool,
    /// Active heatmap period selection.
    pub heatmap_period: orbiters_core::presence_history::Period,
    /// Cell currently pointed at in the expanded heatmap `(is_overlap, day, hour)`.
    pub heatmap_hover: Option<(bool, u8, u8)>,
    /// Local `(weekday 0=Mon..6=Sun, hour 0..23)` for highlighting the current weekday and hour axis labels.
    pub heatmap_now: Option<(u8, u8)>,
    /// "Want to play with you" button state for the currently selected friend (`None` if not eligible).
    pub play_intent: Option<PlayButtonFacts>,
    /// "Want to play with you" grid header position & count in the People list (if visible).
    pub play_head: Option<(f32, usize)>,
    /// Profile-picture tiles of the "Want to play with you" grid near the viewport.
    pub play_grid: Vec<PlayGridTile>,
    /// Modest quantized animation step (`0..24`, 8 Hz) ONLY while Social sheet is open with an active glow.
    pub play_phase: u8,
    pub play_reduce_motion: bool,
    /// Screenshots: tile index forced into hovered state so its top-right `×` & tooltip show.
    pub play_hover: Option<usize>,
}

impl PartialEq for SocialFacts {
    fn eq(&self, other: &Self) -> bool {
        (Arc::ptr_eq(&self.rows, &other.rows) || self.rows == other.rows)
            && self.list_h == other.list_h
            && self.list_end == other.list_end
            && self.foot == other.foot
            && self.with_n4n0 == other.with_n4n0
            && self.search == other.search
            && self.search_cursor == other.search_cursor
            && self.finding == other.finding
            && self.open == other.open
            && self.head == other.head
            && self.head_world == other.head_world
            && self.head_face == other.head_face
            && self.lines == other.lines
            && self.instances == other.instances
            && self.visits == other.visits
            && self.visits_note == other.visits_note
            && self.videos == other.videos
            && self.people == other.people
            && self.friend == other.friend
            && self.can_boop == other.can_boop
            && self.can_invite == other.can_invite
            && self.can_request == other.can_request
            && self.can_write == other.can_write
            && self.elsewhere == other.elsewhere
            && self.with_invite == other.with_invite
            && self.orbiters == other.orbiters
            && self.call_no == other.call_no
            && self.busy == other.busy
            && self.said == other.said
            && (Arc::ptr_eq(&self.wing, &other.wing) || self.wing == other.wing)
            && (Arc::ptr_eq(&self.tile, &other.tile) || self.tile == other.tile)
            && self.draft == other.draft
            && self.draft_cursor == other.draft_cursor
            && self.typing == other.typing
            && self.keys == other.keys
            && self.keyboard == other.keyboard
            && self.dictating == other.dictating
            && self.listening == other.listening
            && self.can_dictate == other.can_dictate
            && self.scroll_on == other.scroll_on
            && self.list_scroll == other.list_scroll
            && self.talk_from_end == other.talk_from_end
            && self.pictures == other.pictures
            && self.can_attach == other.can_attach
            && self.attached == other.attached
            && self.attached_picture == other.attached_picture
            && self.assistant == other.assistant
            && self.selected == other.selected
            && self.can_report == other.can_report
            && self.answer_acks == other.answer_acks
            && self.report == other.report
            && self.copied == other.copied
            && self.heatmap == other.heatmap
            && self.heatmap_expanded == other.heatmap_expanded
            && self.heatmap_period == other.heatmap_period
            && self.heatmap_hover == other.heatmap_hover
            && self.heatmap_now == other.heatmap_now
            && self.play_intent == other.play_intent
            && self.play_head == other.play_head
            && self.play_grid == other.play_grid
            && self.play_phase == other.play_phase
            && self.play_reduce_motion == other.play_reduce_motion
            && self.play_hover == other.play_hover
    }
}

/// What the overlay keeps of the page between frames.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SocialState {
    pub open: SocialKey,
    pub instances: bool,
    pub with_invite: bool,
    /// A send under way: to whom (their id), when, the list's notice at the press.
    pub sending: Option<(String, std::time::Instant, i64, Option<orbiters_core::launcher::Notice>)>,
    /// The last outcome: to whom, sent or not, what to say, when.
    pub said: Option<(String, bool, String, std::time::Instant)>,
    pub draft: String,
    pub draft_cursor: FieldCursor,
    pub typing: bool,
    /// The search over the people, its caret, and whether what is typed goes there (while [`SocialState::typing`]).
    pub search: String,
    pub search_cursor: FieldCursor,
    pub finding: bool,
    /// The people's list as laid for the search (kept between turns).
    pub listing: Listing,
    /// Listening for the field since then (N4N0's dictation).
    pub dictating: Option<std::time::Instant>,
    pub scroll_on: SocialList,
    pub list_scroll: f32,
    pub talk_from_end: f32,
    /// The picture joined to the message (VRChat Plus): its file and name.
    pub attached: Option<(std::path::PathBuf, String)>,
    /// The message pressed, the report being written (its reason, whether the surrounding messages go), when Copy was pressed.
    pub selected: Option<SocialSel>,
    pub report: Option<(Option<usize>, bool)>,
    pub copied_at: Option<std::time::Instant>,
    /// Presence heatmap state on the overlay's Social sheet (batch 1211).
    pub heatmap_expanded: bool,
    pub heatmap_period: orbiters_core::presence_history::Period,
    pub heatmap_hover: Option<(bool, u8, u8)>,
    /// The activity shown when another period was chosen, shown as loading in its place until the new one is read: the page keeps its height, and so its
    /// scroll (batch 1213: it shrank to a loading line, then grew back, and the conversation's "keep the newest in view" took it to the bottom).
    pub heatmap_held: Option<orbiters_core::presence_history::PresenceHeatmap>,
    /// "Only friends with N4N0" as pressed, until the settings say it back (batch 1213).
    pub with_n4n0: Option<bool>,
}

fn me(snap: &Snapshot) -> Option<&str> {
    match &snap.launcher.source {
        Source::SignedIn { user_id, .. } if !user_id.is_empty() => Some(user_id),
        Source::Database { account, .. } if !account.is_empty() => Some(account),
        _ => None,
    }
}

pub fn signed_in(snap: &Snapshot) -> Option<&str> {
    match &snap.launcher.source {
        Source::SignedIn { user_id, .. } if !user_id.is_empty() => Some(user_id),
        _ => None,
    }
}

/// The people of your instance (VRChat's log), you left out.
pub fn room(snap: &Snapshot) -> Vec<(String, String)> {
    let w = &snap.vrchat.world;
    if !(snap.vrchat.running && w.in_world) {
        return Vec::new();
    }
    let me = me(snap);
    let local = w.local_player.as_deref();
    w.players.iter().filter(|(id, n)| orbiters_core::vrchat_accounts::is_user_id(id) && Some(id.as_str()) != me && Some(n.as_str()) != local).map(|(id, n)| (id.clone(), n.clone())).collect()
}

/// The people the list shows after N4N0 and the room, in order: friends in your instance, the ones you talked with lately
/// (newest first), friends in the game, the rest of those you talked with.
pub fn people<'a>(snap: &'a Snapshot) -> Vec<String> {
    let room: HashSet<String> = room(snap).into_iter().map(|(id, _)| id).collect();
    let friends = &snap.launcher.friends;
    let recent = &snap.social.recent;
    let known: HashSet<&str> = if recent.is_empty() { HashSet::new() } else { friends.iter().map(|f| f.id.as_str()).collect() };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut push = |id: &'a str| {
        if seen.insert(id) {
            out.push(id.to_string());
        }
    };
    for f in friends.iter().filter(|f| room.contains(&f.id)) {
        push(&f.id);
    }
    for (id, _) in recent.iter().take(12) {
        if known.contains(id.as_str()) {
            push(id);
        }
    }
    let mut online: Vec<&Friend> = friends.iter().filter(|f| f.presence == Presence::InGame && !orbiters_core::service_accounts::is_service(&f.id)).collect();
    online.sort_by_cached_key(|f| orbiters_i18n::sort_key(&f.name));
    for f in online {
        push(&f.id);
    }
    for (id, _) in recent.iter().skip(12) {
        if known.contains(id.as_str()) {
            push(id);
        }
    }
    out
}

/// The id of the person a key names, among those the page can show: a friend (the list holds them all), or someone in your instance.
pub fn person_of(snap: &Snapshot, key: u64) -> Option<String> {
    snap.launcher.friends.iter().find(|f| share_sheet::person_key(&f.id) == key).map(|f| f.id.clone())
        .or_else(|| room(snap).into_iter().find(|(id, _)| share_sheet::person_key(id) == key).map(|(id, _)| id))
}

pub fn friend<'a>(snap: &'a Snapshot, id: &str) -> Option<&'a Friend> {
    snap.launcher.friends.iter().find(|f| f.id == id)
}

pub fn face_of(snap: &Snapshot, id: &str) -> Face {
    (friend(snap, id).map(|f| f.look.icon.clone()).unwrap_or_default(), id.to_string())
}

pub fn status_dot(f: &Friend) -> Option<Color32> {
    if f.presence == Presence::Offline {
        return None;
    }
    Some(crate::shared_marks::status_color(f.status))
}

pub fn world_key(f: &Friend) -> Option<u64> {
    crate::shared_marks::friend_world(f).map(|p| share_sheet::person_key(&p.world_id))
}

/// Resolve the displayed world again on release. A move, sign-out or
/// change to a private location cancels the link.
pub fn world_of<'a>(snap: &'a Snapshot, state: &SocialState, key: u64, world: u64) -> Option<&'a orbiters_core::launcher::Place> {
    let person = state.listing.person(snap, key)?;
    let place = crate::shared_marks::friend_world(friend(snap, &person)?)?;
    (share_sheet::person_key(&place.world_id) == world).then_some(place)
}

pub fn where_words(f: &Friend) -> String {
    match (&f.presence, &f.whereabouts) {
        (Presence::Offline, _) => tr("Offline").into(),
        (_, Whereabouts::World(p)) if !p.world_name.is_empty() => p.world_name.clone(),
        (_, Whereabouts::Private) => tr("In a private instance").into(),
        (Presence::Website, _) => tr("On the website").into(),
        _ => crate::shared_marks::status_name(f.status).into(),
    }
}

fn ago(at: i64, now: i64) -> String {
    orbiters_ui::format::relative_time(at.max(0) as u64, now.max(0) as u64)
}

/// All tools' tile: friends online and in joinable instances, the newest waiting boop or invite, faces of the ones online.
fn tile(snap: &Snapshot, people: &[String]) -> SocialTile {
    let friends = &snap.launcher.friends;
    // Service accounts (batch 1205) never count as online.
    let online: Vec<&Friend> = friends.iter().filter(|f| f.presence == Presence::InGame && !orbiters_core::service_accounts::is_service(&f.id)).collect();
    let joinable = online.iter().filter(|f| matches!(&f.whereabouts, Whereabouts::World(p) if !p.world_id.is_empty())).count();
    let faces = people
        .iter()
        .filter_map(|id| friend(snap, id))
        .filter(|f| f.presence == Presence::InGame && !orbiters_core::service_accounts::is_service(&f.id))
        .take(8)
        .map(|f| (SocialKey::Person(share_sheet::person_key(&f.id)), f.name.clone(), (f.look.icon.clone(), f.id.clone())))
        .collect();
    SocialTile { signed_in: signed_in(snap).is_some(), online: online.len(), joinable, unread: None, faces }
}

/// Unread words follow the language and clock even if the friends have not changed.
fn unread(snap: &Snapshot, now: i64) -> Option<(String, SocialKey)> {
    if snap.launcher.boops.is_empty() && snap.launcher.invites.is_empty() {
        return None;
    }
    let mut unread: Vec<(i64, String, String)> = snap.launcher.boops.iter().map(|b| (b.received_at, b.from_id.clone(), tr!("{name} booped you", name = b.from_name))).collect();
    unread.extend(snap.launcher.invites.iter().map(|i| {
        let words = match i.kind {
            InviteKind::Invite => tr!("{name} invited you", name = i.from_name),
            InviteKind::Request => tr!("{name} asked you for an invite", name = i.from_name),
        };
        (i.received_at, i.from_id.clone(), words)
    }));
    unread.into_iter().max_by_key(|u| u.0).map(|(at, from, words)| (format!("{words} · {}", ago(at, now)), SocialKey::Person(share_sheet::person_key(&from))))
}

/// Only the wing and tile are visible outside Social. The list, conversation, search,
/// heatmap and play intents are still evaluated on every turn of the open page.
pub fn preview(snap: &Snapshot, state: &SocialState, now: i64) -> SocialFacts {
    let launcher = Arc::downgrade(&snap.launcher.arc());
    let recent = &snap.social.recent;
    let world = Arc::downgrade(&snap.vrchat.world.arc());
    let running = snap.vrchat.running;
    let services = orbiters_core::service_accounts::current();
    let (wing, mut tile) = {
        let mut held = state.listing.preview.locked();
        let fresh = held.as_ref().is_some_and(|p| {
            p.launcher.ptr_eq(&launcher) && p.recent == *recent && p.world.ptr_eq(&world)
                && p.running == running && p.services == services
        });
        if !fresh {
            let people = people(snap);
            let wing: Arc<Vec<_>> = Arc::new(
                std::iter::once((SocialKey::N4n0, "N4N0".to_string(), Face::default()))
                    .chain(people.iter().take(6).map(|id| (SocialKey::Person(share_sheet::person_key(id)), friend(snap, id).map_or_else(|| id.clone(), |f| f.name.clone()), face_of(snap, id))))
                    .collect(),
            );
            *held = Some(Preview { launcher, recent: recent.clone(), world, running, services, wing, tile: Arc::new(tile(snap, &people)) });
        }
        let p = held.as_ref().expect("preview built above");
        (p.wing.clone(), p.tile.clone())
    };
    let next_unread = unread(snap, now);
    if tile.unread != next_unread {
        Arc::make_mut(&mut tile).unread = next_unread;
    }
    SocialFacts { wing, tile, ..Default::default() }
}

/// The page's facts, from the snapshot and what the overlay keeps. `desktop`: the mouse and the computer's keyboard (no keys on the page).
/// `list_at`: how far the people's list is scrolled now (the rows near it are the ones given).
#[allow(clippy::too_many_arguments)]
pub fn facts(snap: &Snapshot, state: &SocialState, now: i64, desktop: bool, keyboard: KeyboardLayout, assistant_now: bool, list_at: f32) -> SocialFacts {
    let room = room(snap);
    let searching = !state.search.trim().is_empty();
    let only = only_with_n4n0(snap, state);
    let (rows, play_head, play_grid, list_h, list_end, foot, open_friend) = state.listing.with(snap, &state.search, !room.is_empty(), now, only, |laid| {
        let foot = if laid.launcher.loading {
            ListFoot::Reading
        } else if only && laid.people == 0 && !laid.launcher.friends.is_empty() {
            // Honest about why the list is empty: none has N4N0, or who has it is not known here.
            use crate::with_n4n0::{Known, Mine};
            match crate::with_n4n0::of_all(snap) {
                None if snap.vrchat_link.friends_on_claim => ListFoot::NoneWithN4n0,
                None => ListFoot::NoneVerified,
                Some(Known::Mine(Mine::CodesOff)) => ListFoot::N4n0CodesOff,
                Some(Known::Mine(Mine::Unverified)) => ListFoot::N4n0Unverified,
                Some(Known::Reading) if snap.vrchat_link.read => ListFoot::Reading,
                Some(_) => ListFoot::N4n0Unknown,
            }
        } else if searching && laid.people == 0 {
            ListFoot::Nobody
        } else if laid.launcher.friends.is_empty() && signed_in(snap).is_none() {
            ListFoot::SignedOut
        } else if laid.launcher.friends.is_empty() {
            ListFoot::Empty
        } else {
            ListFoot::None
        };
        let list_h = laid.end + if foot == ListFoot::None { 0.0 } else { FOOT_H } + 14.0;
        let view = LIST_BOTTOM - PEOPLE_TOP;
        let at = list_at.clamp(0.0, (list_h - view).max(0.0));
        let step = (at / WINDOW_STEP).floor() * WINDOW_STEP;
        let step_bits = step.to_bits();
        let language = orbiters_i18n::language();
        let play_now = if laid.play_sig != 0 { now } else { 0 };
        let open_friend = match state.open {
            SocialKey::Person(k) => laid.keys.get(&k).copied(),
            _ => None,
        };
        if let Some(hit) = laid.window.as_ref().filter(|w| {
            w.step_bits == step_bits && w.open == state.open && w.room_len == room.len() && w.language == language && w.play_now == play_now
        }) {
            return (hit.rows.clone(), hit.play_head, hit.play_grid.clone(), list_h, laid.end, foot, open_friend);
        }
        let (from, to) = (step - WINDOW_MARGIN, step + WINDOW_STEP + view + WINDOW_MARGIN);
        let first = laid.entries.partition_point(|(e, top)| top + e.height() <= from);
        let mut rows: Vec<SocialRow> = Vec::new();
        let mut play_head: Option<(f32, usize)> = None;
        let mut play_grid: Vec<PlayGridTile> = Vec::new();
        for (e, top) in laid.entries[first..].iter().take_while(|(_, top)| *top < to) {
            let top = *top;
            match e {
                Entry::N4n0 => rows.push(SocialRow { key: SocialKey::N4n0, name: "N4N0".into(), line: tr("Your assistant").into(), lit: state.open == SocialKey::N4n0, top, ..Default::default() }),
                Entry::Room => rows.push(SocialRow {
                    key: SocialKey::Room,
                    name: tr("In your instance").into(),
                    line: orbiters_i18n::fill(&orbiters_i18n::tr_n("{count} person", "{count} people", room.len() as u64), &[("count", &room.len())]),
                    lit: state.open == SocialKey::Room,
                    top,
                    ..Default::default()
                }),
                Entry::PlayHead { count } => {
                    play_head = Some((top, *count));
                }
                Entry::PlayRow(items) => {
                    for (col, (id, set_at)) in items.iter().enumerate() {
                        let Some(fr) = laid.launcher.friend(id) else { continue };
                        let brightness = orbiters_core::social::play_intent_brightness(*set_at, now);
                        if brightness <= 0.0 {
                            continue;
                        }
                        play_grid.push(PlayGridTile {
                            key: SocialKey::Person(share_sheet::person_key(&fr.id)),
                            id: fr.id.clone(),
                            name: fr.name.clone(),
                            face: (fr.look.icon.clone(), fr.id.clone()),
                            dot: status_dot(fr),
                            brightness,
                            top,
                            col,
                        });
                    }
                }
                Entry::Header { section, name, count } => rows.push(SocialRow { name: section_words(*section, name), header: Some((*count, section.nested())), top, ..Default::default() }),
                Entry::Person(i) => {
                    let f = &laid.launcher.friends[*i];
                    let key = SocialKey::Person(share_sheet::person_key(&f.id));
                    rows.push(SocialRow { key, name: f.name.clone(), line: where_words(f), world: world_key(f), dot: status_dot(f), lit: key == state.open, face: (f.look.icon.clone(), f.id.clone()), top, header: None });
                }
            }
        }
        let rows = Arc::new(rows);
        laid.window = Some(LaidWindow { step_bits, open: state.open, room_len: room.len(), language, play_now, rows: rows.clone(), play_head, play_grid: play_grid.clone() });
        (rows, play_head, play_grid, list_h, laid.end, foot, open_friend)
    });
    let open_friend = open_friend.and_then(|i| snap.launcher.friends.get(i));
    let open_id = match state.open {
        SocialKey::Person(k) => open_friend.map(|f| f.id.clone()).or_else(|| room.iter().map(|(id, _)| id).find(|id| share_sheet::person_key(id) == k).cloned()),
        _ => None,
    };
    // As the switch was last pressed, before the settings say it back (`Panels::assistant_now`).
    let assistant = snap.settings.n4n0.enabled && assistant_now;
    let mut f = SocialFacts {
        rows,
        list_h,
        list_end,
        foot,
        with_n4n0: only,
        search: state.search.clone(),
        search_cursor: state.search_cursor,
        finding: state.typing && state.finding,
        open: state.open,
        instances: state.instances,
        with_invite: state.with_invite,
        draft: state.draft.clone(),
        draft_cursor: state.draft_cursor,
        typing: state.typing,
        keys: state.typing && !desktop,
        keyboard,
        dictating: state.dictating.is_some(),
        listening: snap.n4n0.listening,
        scroll_on: state.scroll_on,
        list_scroll: state.list_scroll,
        talk_from_end: state.talk_from_end,
        attached: state.attached.as_ref().map(|(_, name)| name.clone()),
        heatmap_expanded: state.heatmap_expanded,
        heatmap_period: state.heatmap_period,
        heatmap_hover: state.heatmap_hover,
        heatmap_now: (now > 0 && matches!(state.open, SocialKey::Person(_))).then(|| crate::presence_heatmap_ui::local_day_hour(now)).flatten(),
        play_head,
        play_grid,
        play_reduce_motion: snap.settings.reduce_motion,
        ..preview(snap, state, now)
    };
    let inside = crate::controller::social::own_instance(snap).is_some();
    let signed = signed_in(snap).is_some() && !snap.launcher.elsewhere;
    f.elsewhere = snap.launcher.elsewhere.then(|| snap.launcher.elsewhere_why());
    match state.open {
        SocialKey::N4n0 => {
            f.assistant = snap.settings.n4n0.enabled.then_some(assistant_now);
            f.head = ("N4N0".into(), tr("Ask by voice or by typing").into());
            f.can_write = assistant;
            f.can_dictate = assistant;
        }
        SocialKey::Room => {
            let world = snap.vrchat.world.world_name.clone().unwrap_or_default();
            f.head = (if world.is_empty() { tr("In your instance").to_string() } else { world }, orbiters_i18n::fill(&orbiters_i18n::tr_n("{count} person", "{count} people", room.len() as u64), &[("count", &room.len())]));
            f.people = room.iter().map(|(id, n)| (share_sheet::person_key(id), friend(snap, id).map_or_else(|| n.clone(), |f| f.name.clone()), snap.launcher.is_friend(id), face_of(snap, id))).collect();
        }
        SocialKey::Person(_) => {
            let id = open_id.clone().unwrap_or_default();
            let fr = open_friend;
            let name = fr.map(|f| f.name.clone()).or_else(|| room.iter().find(|(i, _)| *i == id).map(|(_, n)| n.clone())).or_else(|| snap.social.names.get(&id).cloned()).unwrap_or_default();
            f.head = (name.clone(), fr.map_or_else(|| if snap.launcher.is_friend(&id) { tr("Friend") } else { tr("Not in your friends list") }.to_string(), where_words));
            f.head_world = fr.and_then(world_key);
            f.head_face = (fr.map(|f| f.look.icon.clone()).unwrap_or_default(), id.clone());
            f.friend = fr.is_some();
            if f.friend {
                f.heatmap = shown_heatmap(snap.social.overlay_period(&id, state.heatmap_period), state, &id);
            }
            f.can_boop = f.friend && signed;
            f.can_request = f.friend && signed;
            f.can_invite = f.friend && signed && inside;
            f.orbiters = f.friend && orbiters_to(snap, &id);
            if f.friend && snap.social.play_intents.is_eligible(&id) {
                let brightness = snap.social.play_intents.sent_to(&id, now).map_or(0.0, |(_, b)| b);
                let busy = snap.social.play_intents.busy.as_deref() == Some(id.as_str());
                f.play_intent = Some(PlayButtonFacts { brightness, busy });
            }
            f.call_no = if f.friend && orbiters_core::service_accounts::is_service(&id) {
                // An organisation's or a bot's VRChat account (batch 1205): never offered a call.
                Some(tr!("{name} is a service account: it cannot be called", name = name))
            } else {
                (f.friend && call_refused(snap, &id, &name)).then(|| tr(crate::with_n4n0::NO_CALL).to_string())
            };
            f.can_write = f.friend && ((signed && (!state.with_invite || inside)) || (f.orbiters && !state.with_invite));
            f.can_dictate = f.friend && assistant;
            // A picture with an invite or a request (Enzo, 2026-12-02): uses the shared invite_picture rule.
            let send_kind = if f.orbiters && !state.with_invite {
                crate::controller::invite_picture::SendKind::OrbitersMessage
            } else if state.with_invite {
                crate::controller::invite_picture::SendKind::Invite
            } else {
                crate::controller::invite_picture::SendKind::Request
            };
            let plus = snap.launcher.me.as_ref().is_some_and(|me| me.look.supporter);
            f.can_attach = f.friend && signed && crate::controller::invite_picture::can_attach_picture(send_kind, plus, f.orbiters).is_ok();
            f.busy = state.sending.as_ref().is_some_and(|s| s.0 == id);
            f.said = state.said.as_ref().filter(|s| s.0 == id && s.3.elapsed() < std::time::Duration::from_secs(8)).map(|s| (s.1, s.2.clone()));
            // The expanded activity view replaces the conversation and the history.
            // Avoid formatting times and constructing hidden rows on every switch.
            if !state.heatmap_expanded || !f.friend || state.instances {
                let thread = snap.social.threads.get(&id).map(Vec::as_slice).unwrap_or_default();
                f.lines = thread
                    .iter()
                    .rev()
                    .take(80)
                    .rev()
                    .map(|e| {
                        let out = e.way == Way::Out;
                        let (icon, words, quote) = match &e.kind {
                            Kind::Boop { .. } if out => (icons::HAND_WAVING, tr!("You booped {name}", name = name), String::new()),
                            Kind::Boop { .. } => (icons::HAND_WAVING, tr!("{name} booped you", name = name), String::new()),
                            Kind::Invite { world, message, .. } => {
                                let world = if world.is_empty() { tr("a world").to_string() } else { world.clone() };
                                (icons::PAPER_PLANE_TILT, if out { tr!("You invited {name} to {world}", name = name, world = world) } else { tr!("{name} invited you to {world}", name = name, world = world) }, message.clone())
                            }
                            Kind::Request { message, .. } if out => (icons::ENVELOPE_SIMPLE, tr!("You asked {name} for an invite", name = name), message.clone()),
                            Kind::Request { message, .. } => (icons::ENVELOPE_SIMPLE, tr!("{name} asked you for an invite", name = name), message.clone()),
                            Kind::Alert { text } => (icons::BELL, text.clone(), String::new()),
                            // An Orbiters message (batch 1204): its text alone, no icon (what VRChat carried has one).
                            Kind::Message { text } => ("", text.clone(), String::new()),
                        };
                        SocialLine { out, system: matches!(e.kind, Kind::Alert { .. }), icon, words, quote, when: ago(e.at, now), ack: ack_of(snap, &e.id) }
                    })
                    .collect();
                // Orbiters messages on their way or not sent (batch 1204), after what passed (Retry and Discard are the window's).
                for p in snap.social.orbiters.pending.iter().filter(|p| p.to == id) {
                    let (when, ack) = match &p.failed {
                        None => (tr("Sending…").to_string(), None),
                        Some(why) => (tr("Not sent").to_string(), Some((why.clone(), true))),
                    };
                    f.lines.push(SocialLine { out: true, system: false, icon: "", words: p.text.clone(), quote: String::new(), when, ack });
                }
                if let Some(h) = snap.social.history.as_ref().filter(|h| h.person == id) {
                    f.visits = h
                        .visits
                        .iter()
                        .take(30)
                        .map(|v| {
                            let world = if v.place.world_name.is_empty() { tr("A world").to_string() } else { v.place.world_name.clone() };
                            let mut line = format!("{} · {}", ago(v.at, now), crate::shared_marks::access_name(v.place.access));
                            if v.together {
                                line = format!("{line} · {}", tr("with you"));
                            }
                            (world, line, v.together)
                        })
                        .collect();
                    f.videos = h
                        .videos
                        .iter()
                        .take(12)
                        .map(|v| {
                            let title = orbiters_core::video_history::youtube_id(&v.url).map_or_else(|| v.url.clone(), |id| format!("YouTube · {id}")); // i18n: not shown (a brand and a video's id)
                            (title, format!("{} · {}", v.world, ago(v.at, now)))
                        })
                        .collect();
                    f.visits_note = if h.loading {
                        tr("Reading VRCX's and VRCNext's logs…").into()
                    } else if h.visits.is_empty() {
                        tr!("No instance of {name}'s is known yet. Orbiters notes where your friends go from now on; VRCX or VRCNext on this computer add what they saw before.", name = name)
                    } else {
                        tr("The newest. The window's Social tab has them all.").into()
                    };
                } else {
                    f.visits_note = tr("Reading…").into();
                }
            }
        }
    }
    if f.open == SocialKey::N4n0 {
        f.answer_acks = snap.n4n0.lines.iter().map(|l| ack_of(snap, &crate::parts::social::answer_id(l.at_ms))).collect();
    }
    f.copied = state.copied_at.is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(1600));
    if let Some(m) = state.selected.and_then(|sel| message_of(snap, state.open, sel)) {
        f.selected = state.selected;
        f.can_report = crate::parts::social::can_report(snap, &m);
        if let (Some((reason, include)), true) = (state.report, f.can_report) {
            let reasons = crate::parts::social::reasons(m.kind);
            f.report = Some(ReportView {
                text: if m.kind == crate::parts::social::ReportKind::Boop && m.text.is_empty() { tr("A boop").to_string() } else { m.text.clone() },
                from_name: m.from_name.clone(),
                vrchat: m.kind.vrchat(),
                reason: reason.filter(|r| *r < reasons.len()),
                reasons,
                include: include && !m.around.is_empty(),
                around: m.around.len(),
            });
        }
    }
    f
}

/// How many characters the field takes for the open conversation.
pub fn most_typed(f: &SocialFacts) -> usize {
    if f.open == SocialKey::N4n0 {
        ASK_MOST
    } else if f.orbiters && !f.with_invite {
        crate::parts::social::ORBITERS_TEXT_MAX
    } else {
        MESSAGE_MOST
    }
}

/// Whether Orbiters said `name` (the friend `id`) cannot get an N4N0 call now: a real "no" only, never while calls do not
/// know (not linked here, not asked yet), and not for a friend Orbiters messages reach (they run N4N0 signed in to Orbiters:
/// a renamed friend whose link still has the old name is not greyed out for it).
pub fn call_refused(snap: &Snapshot, id: &str, name: &str) -> bool {
    snap.n4n0.calls.callable(name) == Some(false) && !orbiters_to(snap, id)
}

/// Whether `id` can get Orbiters messages now (batch 1204: both run N4N0 signed in to Orbiters).
pub fn orbiters_to(snap: &Snapshot, id: &str) -> bool {
    snap.social.orbiters.open && snap.social.orbiters.reachable.contains(id)
}

/// The open conversation has a composer: N4N0's, and a friend's while showing what passed between you.
pub fn composer(f: &SocialFacts) -> bool {
    match f.open {
        SocialKey::N4n0 => true,
        SocialKey::Person(_) => f.friend,
        SocialKey::Room => false,
    }
}

/// Where the conversation's list ends: over the composer, over the page's keys while they show, or at the page's foot.
pub fn talk_bottom(f: &SocialFacts) -> f32 {
    if f.keys {
        OVER_KEYS
    } else if !composer(f) {
        LIST_BOTTOM
    } else if f.attached.is_some() || f.selected.is_some() {
        // A picture's chip, or a message's Copy and Report…, over the composer.
        ATTACHED_TOP - 8.0
    } else {
        TALK_BOTTOM
    }
}

/// The open friend's activity for the period chosen: Orbiters' once read; while it is read, the one shown before marked as loading, so that what is
/// laid under it stays where it was.
fn shown_heatmap(
    published: Option<&orbiters_core::presence_history::PresenceHeatmap>,
    state: &SocialState,
    id: &str,
) -> Option<orbiters_core::presence_history::PresenceHeatmap> {
    let read = published.filter(|h| h.person == id && h.period == state.heatmap_period);
    if let Some(h) = read.filter(|h| !h.loading) {
        return Some(h.clone());
    }
    match state.heatmap_held.as_ref().filter(|h| h.person == id) {
        Some(held) => Some(orbiters_core::presence_history::PresenceHeatmap { period: state.heatmap_period, loading: true, ..held.clone() }),
        None => read.cloned(),
    }
}

/// Whether a friend's presence heatmap strip / expanded panel applies to the current Social view.
pub fn has_heatmap(f: &SocialFacts) -> bool {
    matches!(f.open, SocialKey::Person(_)) && f.friend && f.report.is_none() && !f.instances
}

/// Top of the activity strip: under the friend's "Want to play with you" row when they have it, else right under the head.
fn strip_top(f: &SocialFacts) -> f32 {
    if f.play_intent.is_some() {
        PLAY_BTN_TOP + PLAY_BTN_H + 6.0
    } else {
        STRIP_TOP
    }
}

/// Top edge of the scrollable right-pane content. Under the head come the friend's actions ("Want to play with you"
/// under the five head buttons), then their activity (the compressed strip, or the expanded heatmaps scrolling with
/// the conversation), then the conversation.
fn pane_top(f: &SocialFacts) -> f32 {
    // Collapsed, the activity lies in the head's row (batch 1213): no row of its own.
    if has_heatmap(f) && f.heatmap_expanded {
        strip_top(f)
    } else if f.play_intent.is_some() {
        PLAY_BTN_TOP + PLAY_BTN_H + 10.0
    } else {
        TALK_TOP
    }
}

/// The name's room the collapsed activity leaves it in the head, at least (or the whole name when shorter).
const HEAD_NAME_KEEPS: f32 = 170.0;
/// The collapsed activity in the head: its grid's cells, gap, the padding before it and the caret's room after it.
const HEAD_CELL_MOST: f32 = 6.0;
const HEAD_CELL_LEAST: f32 = 3.2;
const HEAD_CELL_GAP: f32 = 1.4;
const HEAD_STRIP_PAD: f32 = 10.0;
const HEAD_STRIP_CARET: f32 = 34.0;

/// How wide the collapsed activity is with `columns` of hours `cell` wide.
fn head_strip_width(columns: usize, cell: f32) -> f32 {
    HEAD_STRIP_PAD + columns as f32 * (cell + HEAD_CELL_GAP) - HEAD_CELL_GAP + 8.0 + HEAD_STRIP_CARET
}

/// The friend's collapsed activity, in the head's row between their name and line and the head's buttons (batch 1213, the owner: "squish the
/// compressed view of the friend activity on the top part of the window between the name and the action buttons"): its place, how many columns of hours its
/// grid shows (24, or 12 of two hours each where a day's 24 do not fit, or none: its caret alone) and how wide a cell is. The name keeps its room first; the
/// grid's cells shrink, then pair up, then go, before the name or a button would be crowded.
pub fn head_strip(facts: &Facts) -> Option<(Rect, usize, f32)> {
    let f = &facts.social;
    if !has_heatmap(f) || f.heatmap_expanded {
        return None;
    }
    head_activity(facts)
}

/// Collapse, while the activity is expanded: where the collapsed activity was, at least as wide (batch 1216 [12], the owner: "make the collapse
/// button go at the same place as the compressed activity graph"), so that a second press where the first one was folds it again. It was at the
/// far end of the periods' row, in the scroll.
pub fn head_collapse(facts: &Facts) -> Option<Rect> {
    let f = &facts.social;
    if !(has_heatmap(f) && f.heatmap_expanded) {
        return None;
    }
    let (strip, _, _) = head_activity(facts)?;
    let wide = (measure(tr("Collapse"), &look::font(14.0, weight::SEMIBOLD)) + 44.0).ceil().clamp(96.0, 152.0).max(strip.width());
    Some(r(strip.right() - wide, strip.top(), wide, strip.height()))
}

/// [`head_strip`]'s place, folded or not: the head's buttons keep the same places either way.
fn head_activity(facts: &Facts) -> Option<(Rect, usize, f32)> {
    let f = &facts.social;
    if !has_heatmap(f) {
        return None;
    }
    let right = head_buttons(facts).first().map_or(PANE_R, |(_, _, r)| r.left()) - 10.0;
    let x = PANE_X + 62.0;
    let words = measure(&f.head.0, &look::font(22.0, weight::BOLD)).max(measure(&f.head.1, &look::font(14.5, weight::MEDIUM)));
    let left = x + words.min(HEAD_NAME_KEEPS).ceil() + 14.0;
    let room = right - left;
    let top = HEAD_TOP + (HEAD_H - BUTTON_H) / 2.0;
    let fitted = |columns: usize| {
        let cell = ((room - head_strip_width(columns, 0.0)) / columns as f32).min(HEAD_CELL_MOST);
        (cell >= HEAD_CELL_LEAST).then_some(cell)
    };
    let (columns, cell) = match (fitted(24), fitted(12)) {
        (Some(cell), _) => (24, cell),
        (None, Some(cell)) => (12, cell),
        _ => (0, 0.0),
    };
    let width = if columns == 0 { BUTTON_H } else { head_strip_width(columns, cell).ceil() };
    // At the buttons' end of the room: the name's side stays open.
    Some((r(right - width, top, width, BUTTON_H), columns, cell))
}

/// Geometry of the expanded heatmap view inside the single right-pane scroll.
struct ExpandedGeom {
    period_track: Rect,
    periods: [(orbiters_core::presence_history::Period, Rect); 6],
    facts_y: f32,
    short_y: Option<f32>,
    friend_grid: Rect,
    friend_axis_y: f32,
    friend_readout: Rect,
    overlap_head_y: f32,
    overlap_bar: Option<Rect>,
    overlap_headline_y: f32,
    overlap_summary_y: Option<f32>,
    overlap_grid: Option<Rect>,
    overlap_axis_y: Option<f32>,
    overlap_readout: Option<Rect>,
    footer_y: Option<f32>,
    total_h: f32,
}

const OV_HM_LABEL_W: f32 = 40.0;
const OV_HM_GAP: f32 = 3.0;
const OV_HM_HEAD_H: f32 = 50.0;
const OV_HM_AXIS_H: f32 = 18.0;
const OV_HM_READOUT_H: f32 = 22.0;

fn expanded_geom(f: &SocialFacts, offset: f32) -> ExpandedGeom {
    use crate::presence_heatmap_ui as ui_hm;
    use orbiters_core::presence_history::Period;

    let top = pane_top(f) + 4.0 - offset;
    let w = TALK_R - PANE_X;

    // Row 0: "Activity" title on the left, one segmented period control on the right (Collapse is in the head: [`head_collapse`]).
    let title_w = measure(tr("Activity"), &look::font(18.0, weight::BOLD));

    // Measure the 6 period segments inside one pill track (44 px high segments, laser-sized).
    let seg_font = look::font(13.5, weight::BOLD);
    let pad_x = 12.0;
    let mut seg_ws: [f32; 6] = Period::ALL.map(|per| (measure(ui_hm::period_short(per), &seg_font) + pad_x * 2.0).max(48.0));
    let max_track_w = (TALK_R - (PANE_X + title_w + 12.0)).max(240.0);
    let natural_track = seg_ws.iter().sum::<f32>() + 8.0;
    if natural_track > max_track_w {
        let less = (natural_track - max_track_w).min(6.0 * 2.0 * (pad_x - 5.0)) / 6.0;
        for sw in &mut seg_ws {
            *sw = (*sw - less).max(28.0);
        }
        let inner_sum: f32 = seg_ws.iter().sum();
        if inner_sum + 8.0 > max_track_w {
            let k = ((max_track_w - 8.0).max(120.0) / inner_sum).min(1.0);
            for sw in &mut seg_ws {
                *sw *= k;
            }
        }
    }
    let track_w = seg_ws.iter().sum::<f32>() + 8.0;
    let period_track = r(TALK_R - track_w, top, track_w, OV_HM_HEAD_H);
    let mut sx = period_track.left() + 4.0;
    let mut periods = [(Period::Days7, Rect::NOTHING); 6];
    for (i, per) in Period::ALL.into_iter().enumerate() {
        let sw = seg_ws[i];
        periods[i] = (per, r(sx, period_track.top() + (OV_HM_HEAD_H - BUTTON_H) * 0.5, sw, BUTTON_H));
        sx += sw;
    }

    // Laid out as what it holds, read or still loading: the activity held while another period is read keeps its place (`shown_heatmap`).
    let hm = f.heatmap.as_ref();
    let has_data = hm.is_some_and(|h| h.session_count > 0);
    let has_owner = hm.is_some_and(|h| h.session_count > 0 && h.has_owner_data);
    let has_overlap = has_owner && hm.is_some_and(|h| !h.overlap.is_empty());
    let has_short = hm.is_some_and(|h| h.session_count > 0 && h.partial_history && h.collecting_since.is_some());
    let has_footer = hm.is_some_and(|h| h.session_count > 0 && !ui_hm::coverage_note(h).is_empty());

    let (_, grid_h, _) = ui_hm::grid_metrics(w, OV_HM_LABEL_W, OV_HM_GAP);

    let mut y = top + OV_HM_HEAD_H + 8.0;
    let facts_y = y;
    y += 20.0;

    let short_y = if has_short {
        let sy = y;
        y += 18.0;
        Some(sy)
    } else {
        None
    };

    y += 10.0;
    let friend_grid = r(PANE_X, y, w, grid_h);
    y += grid_h;
    let friend_axis_y = y;
    y += OV_HM_AXIS_H;
    let friend_readout = r(PANE_X, y, w, OV_HM_READOUT_H);
    y += OV_HM_READOUT_H;

    // Common presence section, separated by spacing only (no hairline rule).
    y += 22.0;
    let overlap_head_y = y;
    y += 28.0;
    let overlap_bar = if has_owner {
        y += 6.0;
        let bar = r(PANE_X, y, w, 6.0);
        y += 6.0 + 8.0;
        Some(bar)
    } else {
        y += 4.0;
        None
    };
    let overlap_headline_y = y;
    y += 20.0;
    let overlap_summary_y = if has_owner {
        let sy = y;
        y += 18.0;
        Some(sy)
    } else {
        None
    };

    let (overlap_grid, overlap_axis_y, overlap_readout) = if has_overlap {
        y += 12.0;
        let og = r(PANE_X, y, w, grid_h);
        y += grid_h;
        let oay = y;
        y += OV_HM_AXIS_H;
        let or = r(PANE_X, y, w, OV_HM_READOUT_H);
        y += OV_HM_READOUT_H;
        (Some(og), Some(oay), Some(or))
    } else {
        (None, None, None)
    };

    let footer_y = if has_footer {
        y += 10.0;
        let fy = y + 9.0;
        y += 20.0;
        Some(fy)
    } else {
        None
    };

    let total_h = if !has_data {
        168.0
    } else {
        (y + 12.0) - (top - 4.0)
    };

    ExpandedGeom {
        period_track,
        periods,
        facts_y,
        short_y,
        friend_grid,
        friend_axis_y,
        friend_readout,
        overlap_head_y,
        overlap_bar,
        overlap_headline_y,
        overlap_summary_y,
        overlap_grid,
        overlap_axis_y,
        overlap_readout,
        footer_y,
        total_h,
    }
}

/// Hit-tests `p` against the expanded heatmap's 7×24 grids, returning `(is_overlap, day, hour)` for hover tooltips.
pub fn heatmap_cell_at(facts: &Facts, p: Pos2) -> Option<(bool, u8, u8)> {
    let f = &facts.social;
    if !(has_heatmap(f) && f.heatmap_expanded) {
        return None;
    }
    let _hm = f.heatmap.as_ref().filter(|h| !h.loading && h.session_count > 0)?;
    if !talk_view(f).contains(p) {
        return None;
    }
    let geom = expanded_geom(f, talk_offset(facts));
    let hit_grid = |grid: Rect| -> Option<(u8, u8)> {
        let (cell, _, _) = crate::presence_heatmap_ui::grid_metrics(grid.width(), OV_HM_LABEL_W, OV_HM_GAP);
        let left = grid.left() + OV_HM_LABEL_W;
        if p.x < left || p.x > grid.right() || p.y < grid.top() || p.y > grid.bottom() {
            return None;
        }
        let step = cell + OV_HM_GAP;
        let col = ((p.x - left) / step).floor() as i32;
        let row = ((p.y - grid.top()) / step).floor() as i32;
        if (0..24).contains(&col) && (0..7).contains(&row) {
            Some((row as u8, col as u8))
        } else {
            None
        }
    };
    if let Some((d, h)) = hit_grid(geom.friend_grid) {
        return Some((false, d, h));
    }
    if let Some(ov) = geom.overlap_grid {
        if let Some((d, h)) = hit_grid(ov) {
            return Some((true, d, h));
        }
    }
    None
}

fn talk_view(f: &SocialFacts) -> Rect {
    Rect::from_min_max(pos2(PANE_X - 6.0, pane_top(f)), pos2(PANE_R + 6.0, talk_bottom(f)))
}

fn list_view() -> Rect {
    Rect::from_min_max(pos2(LIST_X - 4.0, PEOPLE_TOP), pos2(LIST_X + LIST_W + 4.0, LIST_BOTTOM))
}

/// The search over the people, and its clear button inside its right end.
fn find_rect() -> Rect {
    r(LIST_X, LIST_TOP, LIST_W, FIND_H)
}

fn find_clear_rect() -> Rect {
    r(LIST_X + LIST_W - FIND_H, LIST_TOP, FIND_H, FIND_H)
}

/// "Only friends with N4N0", under the search: its whole row takes the press, its box and words at its start.
fn only_rect() -> Rect {
    r(LIST_X, LIST_TOP + FIND_H + 4.0, LIST_W, ONLY_H)
}

/// The end of `s` that fits in `room` (the caret's side), and how wide it is.
fn tail_fit(p: &Painter, s: &str, font: &FontId, room: f32) -> (String, f32) {
    let mut shown = s.to_string();
    while shown.chars().count() > 1 && p.layout_no_wrap(shown.clone(), font.clone(), look::label()).size().x > room {
        shown = shown.chars().skip(1).collect();
    }
    let wide = p.layout_no_wrap(shown.clone(), font.clone(), look::label()).size().x;
    (shown, wide)
}

/// A line's height in the conversation, its time under its bubble.
fn line_height(l: &SocialLine) -> f32 {
    if l.system {
        26.0
    } else if l.quote.trim().is_empty() {
        40.0 + 22.0
    } else {
        58.0 + 22.0
    }
}

/// Where each line's bubble lies, `offset` scrolled (none for a friend alert): what a press selects and what is drawn.
fn bubble_rects(f: &SocialFacts, offset: f32) -> Vec<Option<Rect>> {
    let most = (TALK_R - PANE_X) * 0.78;
    let mut y = pane_top(f) + 4.0 - offset;
    f.lines
        .iter()
        .map(|l| {
            let h = line_height(l);
            let top = y;
            y += h;
            (!l.system).then(|| {
                let wide = measure(&l.words, &look::font(15.5, weight::MEDIUM)).max(if l.quote.trim().is_empty() { 0.0 } else { measure(&format!("“{}”", l.quote.trim()), &look::font(14.0, weight::MEDIUM)) });
                let bw = (wide + 58.0).min(most).max(120.0);
                r(if l.out { TALK_R - bw } else { PANE_X }, top, bw, h - 22.0)
            })
        })
        .collect()
}

const VISIT_H: f32 = 52.0;
const VIDEO_H: f32 = 40.0;

/// How tall what the conversation's list holds is, from its top.
fn talk_height(f: &SocialFacts) -> f32 {
    match f.open {
        SocialKey::Room => f.people.len() as f32 * (ROW_H + ROW_GAP),
        _ if has_heatmap(f) && f.heatmap_expanded => expanded_geom(f, 0.0).total_h,
        _ if f.instances || (matches!(f.open, SocialKey::Person(_)) && !f.friend) => {
            let videos = if f.videos.is_empty() { 0.0 } else { 26.0 + f.videos.len() as f32 * (VIDEO_H + 6.0) };
            f.visits.len() as f32 * (VISIT_H + 6.0) + 12.0 + videos + 60.0
        }
        _ => 4.0 + f.lines.iter().map(line_height).sum::<f32>(),
    }
}

/// How far the conversation scrolls: N4N0's is the old Ask page's conversation (or its log of what it did).
pub fn talk_max(facts: &Facts) -> f32 {
    let f = &facts.social;
    if f.open == SocialKey::N4n0 {
        return super::n4n0_talk_max(facts);
    }
    (talk_height(f) - (talk_bottom(f) - pane_top(f))).max(0.0)
}

/// How far the people's list scrolls: the whole list, not only the rows given.
pub fn list_max(f: &SocialFacts) -> f32 {
    (f.list_h - (LIST_BOTTOM - PEOPLE_TOP)).max(0.0)
}

/// How far the people's list is scrolled now.
pub fn list_offset(facts: &Facts) -> f32 {
    let f = &facts.social;
    if f.scroll_on == SocialList::People {
        facts.gallery_scroll
    } else {
        f.list_scroll.clamp(0.0, list_max(f))
    }
}

/// How far the conversation is scrolled now (its top: 0; its newest at the foot: [`talk_max`]).
pub fn talk_offset(facts: &Facts) -> f32 {
    let f = &facts.social;
    if f.scroll_on == SocialList::Talk {
        facts.gallery_scroll
    } else {
        (talk_max(facts) - f.talk_from_end).clamp(0.0, talk_max(facts))
    }
}

/// The list a pointer at `p` scrolls.
pub fn list_at(p: Pos2) -> SocialList {
    if p.x < PANE_X - 4.0 {
        SocialList::People
    } else {
        SocialList::Talk
    }
}

/// The sheet's scroll for the list that has it: how far it goes, where its view starts and how long it is, where its bar is.
pub fn scroll_span(facts: &Facts) -> (f32, f32, f32, f32) {
    let f = &facts.social;
    let top = pane_top(f);
    let bottom = if f.open == SocialKey::N4n0 { super::talk_bottom(facts).min(talk_bottom(f)) } else { talk_bottom(f) };
    match f.scroll_on {
        SocialList::People => (list_max(f), PEOPLE_TOP, LIST_BOTTOM - PEOPLE_TOP, LIST_BAR_X),
        SocialList::Talk => (talk_max(facts), top, bottom - top, 1024.0 - 34.0),
    }
}

fn row_rect(row: &SocialRow, offset: f32) -> Rect {
    r(LIST_X, PEOPLE_TOP + row.top - offset, LIST_W, if row.header.is_some() { SECTION_H } else { ROW_H })
}

fn play_tile_rect(tile: &PlayGridTile, offset: f32) -> Rect {
    let gap = 6.0;
    let w = (LIST_W - (PLAY_COLS as f32 - 1.0) * gap) / PLAY_COLS as f32;
    let x = LIST_X + tile.col as f32 * (w + gap);
    r(x, PEOPLE_TOP + tile.top - offset + 2.0, w, PLAY_ROW_H - 4.0)
}

fn play_tile_avatar(rect: Rect) -> (Pos2, f32) {
    let radius = 23.0;
    (pos2(rect.center().x, rect.top() + radius + 7.0), radius)
}

fn play_button_rect() -> Rect {
    r(PANE_R - PLAY_BTN_W, PLAY_BTN_TOP, PLAY_BTN_W, PLAY_BTN_H)
}

fn play_stop_rect() -> Rect {
    let btn = play_button_rect();
    let d = 34.0;
    Rect::from_center_size(pos2(btn.left() - 8.0 - d * 0.5, btn.center().y), vec2(d, d))
}

fn person_rect(i: usize, offset: f32) -> Rect {
    r(PANE_X, TALK_TOP + i as f32 * (ROW_H + ROW_GAP) - offset, TALK_R - PANE_X, ROW_H)
}

/// What shows of an item in a list's view, when enough of it does to be pressed.
fn shown_in(rect: Rect, view: Rect) -> Option<Rect> {
    let seen = rect.intersect(view);
    (seen.height() >= (rect.height() * 0.5).min(30.0) && seen.width() > 0.0).then_some(seen)
}

/// The buttons of the open conversation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SocialButton {
    Boop,
    Invite,
    Request,
    Instances,
    Conversation,
    /// N4N0's assistant's switch, on or off now.
    Assistant(bool),
    /// N4N0's: what it did (its log, with how many) or the conversation again; a new conversation.
    Log(bool, usize),
    /// N4N0's calls' page.
    Call,
    NewTalk,
}

impl SocialButton {
    fn words(self) -> (&'static str, String) {
        let (icon, words): (&'static str, &str) = match self {
            SocialButton::Log(true, _) => (icons::CHAT_TEARDROP_TEXT, tr("Conversation")),
            SocialButton::Log(false, n) => return (icons::LIST, tr!("Actions ({count})", count = n)),
            SocialButton::NewTalk => (icons::PLUS, tr("New conversation")),
            SocialButton::Call => (icons::PHONE, tr_ctx("voice call", "Call")),
            SocialButton::Boop => (icons::HAND_WAVING, tr("Boop")),
            SocialButton::Invite => (icons::PAPER_PLANE_TILT, tr("Invite")),
            SocialButton::Request => (icons::ENVELOPE_SIMPLE, tr_ctx("request invite, short", "Request")),
            SocialButton::Instances => (icons::CLOCK_COUNTER_CLOCKWISE, tr("Instances")),
            SocialButton::Conversation => (icons::CHAT_CIRCLE_TEXT, tr_ctx("social", "Conversation")),
            SocialButton::Assistant(true) => (icons::POWER, tr("Assistant on")),
            SocialButton::Assistant(false) => (icons::POWER, tr("Assistant off")),
        };
        (icon, words.to_string())
    }
}

/// The head's buttons, from its right end: as pills with their words, or as round icons where the words do not leave the name room.
fn head_buttons(facts: &Facts) -> Vec<(Action, SocialButton, Rect)> {
    let f = &facts.social;
    let busy = f.busy;
    let on = |can: bool, a: Action| if can && !busy { a } else { Action::Idle };
    let list: Vec<(Action, SocialButton)> = match f.open {
        SocialKey::N4n0 => {
            let mut out: Vec<(Action, SocialButton)> = f.assistant.map(|on| (Action::AssistantSwitch, SocialButton::Assistant(on))).into_iter().collect();
            // What N4N0 did, a press away from the conversation (REQUEST20 6), and starting over: the old Ask page's.
            if !facts.talk_log.is_empty() {
                out.push((Action::TalkActions, SocialButton::Log(facts.talk_actions, facts.talk_log.len())));
            }
            if !facts.talk_lines.is_empty() {
                out.push((Action::NewConversation, SocialButton::NewTalk));
            }
            out
        }
        SocialKey::Person(_) if f.friend => vec![
            (on(f.can_boop, Action::SocialBoop), SocialButton::Boop),
            (on(f.can_invite, Action::SocialInvite), SocialButton::Invite),
            (on(f.can_request, Action::SocialRequest), SocialButton::Request),
            (Action::SocialInstances(!f.instances), if f.instances { SocialButton::Conversation } else { SocialButton::Instances }),
        ]
        .into_iter()
        // N4N0's calls (batch 1202 round 3: Call was in N4N0's older menu alone): its page, from a friend's conversation.
        .chain((facts.can_call || facts.calls_soon).then_some((Action::Page(Target::Call), SocialButton::Call)))
        .collect(),
        _ => Vec::new(),
    };
    let font = look::font(14.0, weight::SEMIBOLD);
    let gap = 6.0;
    let worded: f32 = list.iter().map(|(_, b)| measure(&b.words().1, &font) + 50.0).sum::<f32>() + gap * list.len().saturating_sub(1) as f32;
    // With their words where the name keeps at least this much (the window's Social has them so), and the collapsed activity its room beside it; round icons
    // otherwise.
    // Expanded too: Collapse takes the activity's place, and the buttons stay where they were (batch 1216 [12]).
    let activity = if has_heatmap(f) { head_strip_width(24, HEAD_CELL_LEAST) + 10.0 } else { 0.0 };
    let words = worded <= (PANE_R - PANE_X) - 236.0 - activity;
    let mut x = PANE_R;
    let mut out: Vec<(Action, SocialButton, Rect)> = list
        .into_iter()
        .rev()
        .map(|(a, b)| {
            let w = if words { (measure(&b.words().1, &font) + 50.0).ceil() } else { BUTTON_H };
            x -= w;
            let rect = r(x, HEAD_TOP + (HEAD_H - BUTTON_H) / 2.0, w, BUTTON_H);
            x -= gap;
            (a, b, rect)
        })
        .collect();
    out.reverse();
    out
}

/// Where the head's name may run to: its buttons, or the collapsed activity before them.
fn head_name_end(facts: &Facts) -> f32 {
    if let Some((strip, _, _)) = head_strip(facts) {
        return strip.left() - 12.0;
    }
    if let Some(collapse) = head_collapse(facts) {
        return collapse.left() - 12.0;
    }
    head_buttons(facts).first().map_or(PANE_R, |(_, _, r)| r.left() - 12.0)
}

/// The composer's parts: what a message goes with and a picture (a friend's), the field, the microphone, Send.
fn composer_rects(f: &SocialFacts) -> (Option<[Rect; 3]>, Rect, Rect, Rect) {
    let y = BAR_TOP + (BAR_H - BUTTON_H) / 2.0;
    // As wide as its word needs: "Отправить" is longer than what 116 points hold.
    let send_w = (measure(tr_ctx("social", "Send"), &look::font(15.5, weight::BOLD)) + 50.0).clamp(116.0, 160.0);
    let send = r(PANE_R - 7.0 - send_w, y, send_w, BUTTON_H);
    // N4N0's: the old Ask page's large microphone, first and wide (a laser finds it at once); a friend's: dictation, beside Send.
    let mic = if f.open == SocialKey::N4n0 { r(PANE_X + 7.0, y - 2.0, 236.0, BUTTON_H + 4.0) } else { r(send.left() - 6.0 - BUTTON_H, y, BUTTON_H, BUTTON_H) };
    let kind = matches!(f.open, SocialKey::Person(_)).then(|| {
        let font = look::font(14.0, weight::SEMIBOLD);
        let a = (measure(tr_ctx("request invite, short", "Request"), &font) + 52.0).clamp(96.0, 150.0);
        let b = (measure(tr("Invite"), &font) + 52.0).clamp(88.0, 150.0);
        let invite = r(PANE_X + 7.0 + a + 4.0, y, b, BUTTON_H);
        [r(PANE_X + 7.0, y, a, BUTTON_H), invite, r(invite.right() + 6.0, y, BUTTON_H, BUTTON_H)]
    });
    let (field_left, field_right) = match kind {
        Some(k) => (k[2].right() + 4.0, mic.left() - 4.0),
        None if f.open == SocialKey::N4n0 => (mic.right() + 8.0, send.left() - 8.0),
        None => (PANE_X + 7.0, mic.left() - 4.0),
    };
    let field = Rect::from_min_max(pos2(field_left, y), pos2(field_right, y + BUTTON_H));
    (kind, field, mic, send)
}

/// The row of the message pressed, at the composer's right over it: Copy, Report…, and its ×.
fn act_rects() -> (Rect, Rect, Rect) {
    let close = r(PANE_R - BUTTON_H, ATTACHED_TOP + 1.0, BUTTON_H, BUTTON_H);
    let report = r(close.left() - 8.0 - 140.0, ATTACHED_TOP + 1.0, 140.0, BUTTON_H);
    let copy = r(report.left() - 8.0 - 120.0, ATTACHED_TOP + 1.0, 120.0, BUTTON_H);
    (copy, report, close)
}

const REPORT_REASONS_TOP: f32 = 214.0;

/// The report's parts: its reasons three a row, Include the surrounding messages, Cancel and Send report.
fn report_items(view: &ReportView) -> Vec<Item> {
    let mut out = Vec::new();
    let w = ((PANE_R - PANE_X) - 2.0 * 8.0) / 3.0;
    for (i, _) in view.reasons.iter().enumerate() {
        let (row, col) = ((i / 3) as f32, (i % 3) as f32);
        out.push(Item { action: Action::SocialReason(i), rect: r(PANE_X + col * (w + 8.0), REPORT_REASONS_TOP + row * (BUTTON_H + 8.0), w, BUTTON_H), look: Look::SocialReasonPill(i) });
    }
    if view.around > 0 {
        out.push(Item { action: Action::SocialInclude, rect: r(PANE_X, REPORT_REASONS_TOP + 2.0 * (BUTTON_H + 8.0) + 6.0, PANE_R - PANE_X, BUTTON_H), look: Look::SocialIncludeToggle });
    }
    let y = BAR_TOP + (BAR_H - BUTTON_H) / 2.0;
    out.push(Item { action: if view.reason.is_some() { Action::SocialReportSend } else { Action::Idle }, rect: r(PANE_R - 200.0, y, 200.0, BUTTON_H), look: Look::SocialReportButton(true) });
    out.push(Item { action: Action::SocialReportCancel, rect: r(PANE_R - 200.0 - 10.0 - 150.0, y, 150.0, BUTTON_H), look: Look::SocialReportButton(false) });
    out
}

/// The friend's collapsed activity in the head's row ([`head_strip`]): a pill with their week's grid (two hours a cell where the row is short) and the caret
/// that opens it all below; its words are its caption's, pointed at.
fn draw_heatmap_strip(p: &Painter, rect: Rect, facts: &Facts, hovered: bool, pressed: bool) {
    use crate::presence_heatmap_ui as ui_hm;
    use orbiters_core::presence_history::DAYS;
    let f = &facts.social;
    let (columns, cell) = head_strip(facts).map_or((0, 0.0), |(_, c, w)| (c, w));
    let bg = if pressed {
        look::tile_down()
    } else if hovered {
        look::tile_hover()
    } else {
        look::tile()
    };
    let round = look::radius(rect.height() / 2.0);
    p.tile_filled(rect, round, bg);
    let caret = if columns == 0 { rect.center() } else { pos2(rect.right() - HEAD_STRIP_CARET / 2.0 - 2.0, rect.center().y) };
    widgets::icon(p, caret, icons::CARET_DOWN, 15.0, if hovered { look::label() } else { look::muted() });
    if columns == 0 {
        return;
    }
    let gap = HEAD_CELL_GAP;
    let cell_h = ((rect.height() - 12.0 - gap * (DAYS - 1) as f32) / DAYS as f32).min(cell.max(3.0));
    let grid_h = cell_h * DAYS as f32 + gap * (DAYS - 1) as f32;
    let left = rect.left() + HEAD_STRIP_PAD;
    let top = rect.center().y - grid_h / 2.0;
    let Some(grid) = f.heatmap.as_ref().filter(|h| !h.loading && h.session_count > 0).map(|h| &h.friend) else {
        // Read, or nothing yet: the grid's place, quiet.
        let width = columns as f32 * (cell + gap) - gap;
        p.rect_filled(Rect::from_min_size(pos2(left, rect.center().y - 1.0), vec2(width, 2.0)), 1.0, theme::white(0.08));
        return;
    };
    let hours = 24 / columns;
    for day in 0..DAYS as u8 {
        let cy = top + day as f32 * (cell_h + gap);
        for column in 0..columns {
            // Two hours a cell: the busier of the two.
            let hour = (0..hours).map(|k| (column * hours + k) as u8).max_by_key(|h| if grid.is_observed(day, *h) { grid.intensity_at(day, *h) as i32 } else { -1 }).unwrap_or(0);
            if let Some(fill) = ui_hm::cell_fill(grid, day, hour, false, true) {
                let cx = left + column as f32 * (cell + gap);
                p.rect_filled(Rect::from_min_size(pos2(cx, cy), vec2(cell, cell_h)), egui::CornerRadius::same(1), fill);
            }
        }
    }
}

/// Full expanded presence + common-presence view inside the single right-pane scroll, sitting directly on the sheet.
fn draw_expanded_heatmap(clip: &Painter, p: &Painter, facts: &Facts, offset: f32) {
    use crate::presence_heatmap_ui as ui_hm;
    use orbiters_core::presence_history::{DAYS, HOURS};

    let f = &facts.social;
    let geom = expanded_geom(f, offset);
    let top = pane_top(f) + 4.0 - offset;
    let w = TALK_R - PANE_X;

    // Line 1: "Activity" title on the left, segmented period track (its segments and Collapse are drawn via draw_item).
    let title_font = look::font(18.0, weight::BOLD);
    clip.text(pos2(PANE_X, top + OV_HM_HEAD_H * 0.5), Align2::LEFT_CENTER, tr("Activity"), title_font, look::label());
    draw_segmented_track(clip, geom.period_track);

    let Some(hm) = f.heatmap.as_ref() else {
        clip.text(pos2(PANE_X, top + OV_HM_HEAD_H + 26.0), Align2::LEFT_CENTER, tr("Loading…"), look::font(14.5, weight::MEDIUM), look::muted());
        return;
    };
    if hm.loading {
        clip.text(pos2(PANE_X, top + OV_HM_HEAD_H + 26.0), Align2::LEFT_CENTER, tr("Loading…"), look::font(14.5, weight::MEDIUM), look::muted());
        return;
    }
    if hm.session_count == 0 {
        let font = look::font(15.0, weight::SEMIBOLD);
        clip.text(
            pos2(PANE_X, top + OV_HM_HEAD_H + 24.0),
            Align2::LEFT_CENTER,
            fit(p, tr("No online activity recorded in this period yet."), &font, w),
            font,
            look::label(),
        );
        let sub = if let Some(since) = hm.collecting_since {
            orbiters_i18n::tr!("Collecting since {date}. VRCX, VRCX-0, and VRCNext history are read automatically when installed.", date = ui_hm::fmt_date(since))
        } else {
            tr("Orbiters records when friends come online from now on, and reads VRCX, VRCX-0, or VRCNext history automatically when installed.").to_string()
        };
        let mut job = egui::text::LayoutJob::simple(sub, look::font(13.0, weight::MEDIUM), look::muted(), w);
        job.wrap.max_rows = 3;
        clip.galley(pos2(PANE_X, top + OV_HM_HEAD_H + 42.0), p.layout_job(job), look::muted());
        return;
    }

    // Line 2: plain text in muted colour with values in normal colour; recency weighting appended inline.
    let muted_fmt = egui::text::TextFormat {
        font_id: look::font(13.0, weight::MEDIUM),
        color: theme::fg_3(),
        valign: egui::Align::Center,
        ..Default::default()
    };
    let value_fmt = egui::text::TextFormat {
        font_id: look::font(13.0, weight::SEMIBOLD),
        color: look::label(),
        valign: egui::Align::Center,
        ..Default::default()
    };
    let facts_galley = p.layout_job(ui_hm::facts_line_job(hm, muted_fmt.clone(), value_fmt.clone(), w));
    let fy = geom.facts_y + (20.0 - facts_galley.size().y) * 0.5;
    clip.galley(pos2(PANE_X, fy), facts_galley, theme::fg_3());

    // Short-history notice: one plain muted line under Line 2, no coloured banner.
    if let (Some(sy), Some(since)) = (geom.short_y, hm.collecting_since) {
        let line = orbiters_i18n::tr!("Collecting since {date}", date = ui_hm::fmt_date(since));
        let sfont = look::font(12.0, weight::MEDIUM);
        clip.text(pos2(PANE_X, sy + 9.0), Align2::LEFT_CENTER, fit(p, &line, &sfont, w), sfont, theme::fg_3());
    }

    // Helper to draw a square 7×24 grid + sparse 00/06/12/18 hour axis.
    let now_dh = f.heatmap_now;
    let draw_grid = |grid_rect: Rect, axis_y: f32, overlap: bool| {
        let grid = if overlap { &hm.overlap } else { &hm.friend };
        let (cell_side, _, cell_r) = ui_hm::grid_metrics(grid_rect.width(), OV_HM_LABEL_W, OV_HM_GAP);
        let corner = look::radius(cell_r);
        let left = grid_rect.left() + OV_HM_LABEL_W;
        let mut hovered_rect = None;

        let dot_r = ui_hm::unknown_dot_radius(cell_side);
        let dot_col = ui_hm::unknown_dot_color(true);
        for day in 0..DAYS as u8 {
            let cy = grid_rect.top() + day as f32 * (cell_side + OV_HM_GAP);
            let is_today = now_dh.is_some_and(|(d, _)| d == day);
            let day_font = look::font(11.5, if is_today { weight::SEMIBOLD } else { weight::MEDIUM });
            let day_col = if is_today { look::label() } else { theme::fg_3() };
            clip.text(pos2(left - 8.0, cy + cell_side * 0.5), Align2::RIGHT_CENTER, ui_hm::day_short(day), day_font, day_col);
            for hour in 0..HOURS as u8 {
                let cx = left + hour as f32 * (cell_side + OV_HM_GAP);
                let cell = r(cx, cy, cell_side, cell_side);
                match ui_hm::cell_fill(grid, day, hour, overlap, true) {
                    Some(fill) => {
                        clip.rect_filled(cell, corner, fill);
                    }
                    None => {
                        clip.circle_filled(cell.center(), dot_r, dot_col);
                    }
                }
                if f.heatmap_hover == Some((overlap, day, hour)) {
                    hovered_rect = Some(cell);
                }
            }
        }
        if let Some(cell) = hovered_rect {
            clip.rect_stroke(cell.expand(0.5), corner, Stroke::new(1.5, look::label()), egui::StrokeKind::Outside);
        }

        // Hour axis ticks below grid: 00, 06, 12, 18 only; current 6-hour bucket in normal text colour.
        let current_bucket = now_dh.map(|(_, h)| (h / 6) * 6);
        let ay = axis_y + OV_HM_AXIS_H * 0.5 + 1.0;
        for h in ui_hm::AXIS_HOURS {
            let x = left + h as f32 * (cell_side + OV_HM_GAP);
            let is_now = current_bucket == Some(h);
            let axis_font = look::font(11.0, if is_now { weight::SEMIBOLD } else { weight::MEDIUM });
            let axis_col = if is_now { look::label() } else { theme::fg_3() };
            clip.text(pos2(x, ay), Align2::LEFT_CENTER, ui_hm::fmt_hour(h), axis_font, axis_col);
        }
    };

    // Legend row under the grid, right-aligned; aimed cell readout sits frameless on the left only while hovering.
    let kz = ui_hm::known_zero_fill(true);
    let draw_legend_and_readout = |row: Rect, overlap: bool| {
        let leg_font = look::font(11.0, weight::MEDIUM);
        let cy = row.center().y;
        let sw_side = 10.0;
        let sw_gap = 3.0;
        let sw_r = look::radius(sw_side * 0.25);

        let more = ui_hm::legend_more();
        let more_w = p.layout_no_wrap(more.to_string(), leg_font.clone(), theme::fg_3()).size().x;
        let mut lx = row.right() - more_w;
        clip.text(pos2(lx, cy), Align2::LEFT_CENTER, more, leg_font.clone(), theme::fg_3());
        lx -= 6.0;

        for (idx, &lvl) in ui_hm::LEGEND_LEVELS.iter().rev().enumerate() {
            if idx > 0 {
                lx -= sw_gap;
            }
            lx -= sw_side;
            let fill = if overlap { ui_hm::overlap_color(lvl, kz) } else { ui_hm::friend_color(lvl, kz) };
            clip.rect_filled(r(lx, cy - sw_side * 0.5, sw_side, sw_side), sw_r, fill);
        }

        let less = ui_hm::legend_less();
        let less_w = p.layout_no_wrap(less.to_string(), leg_font.clone(), theme::fg_3()).size().x;
        lx -= 6.0 + less_w;
        clip.text(pos2(lx, cy), Align2::LEFT_CENTER, less, leg_font.clone(), theme::fg_3());

        lx -= 14.0;
        let nd_str = tr("No data");
        let nd_w = p.layout_no_wrap(nd_str.to_string(), leg_font.clone(), theme::fg_3()).size().x;
        lx -= nd_w;
        clip.text(pos2(lx, cy), Align2::LEFT_CENTER, nd_str, leg_font, theme::fg_3());
        lx -= 5.0 + sw_side;
        let unk = r(lx, cy - sw_side * 0.5, sw_side, sw_side);
        clip.circle_filled(unk.center(), ui_hm::unknown_dot_radius(sw_side), ui_hm::unknown_dot_color(true));

        if let Some((ov, d, h)) = f.heatmap_hover.filter(|(ov, _, _)| *ov == overlap) {
            let readout = ui_hm::cell_tooltip(hm, ov, d, h);
            let ro_font = look::font(11.5, weight::SEMIBOLD);
            let max_w = (lx - row.left() - 10.0).max(60.0);
            clip.text(pos2(row.left(), cy), Align2::LEFT_CENTER, fit(p, &readout, &ro_font, max_w), ro_font, look::label());
        }
    };

    draw_grid(geom.friend_grid, geom.friend_axis_y, false);
    draw_legend_and_readout(geom.friend_readout, false);

    // Common presence section: separated by spacing only (no hairline rule).
    let ov_cy = geom.overlap_head_y + 14.0;
    let ov_title_font = look::font(18.0, weight::BOLD);
    clip.text(pos2(PANE_X, ov_cy), Align2::LEFT_CENTER, tr("Common presence"), ov_title_font, look::label());
    if hm.has_owner_data {
        let pct_font = look::font(22.0, weight::BOLD);
        let pct_s = format!("{}%", hm.overlap_percent);
        let pct_col = if hm.overlap_percent > 0 { ui_hm::OVERLAP_ACCENT } else { theme::fg_3() };
        clip.text(pos2(TALK_R, ov_cy), Align2::RIGHT_CENTER, pct_s, pct_font, pct_col);
        if let Some(bar) = geom.overlap_bar {
            let bar_r = look::radius(bar.height() * 0.5);
            clip.rect_filled(bar, bar_r, kz);
            if hm.overlap_percent > 0 {
                let fill_w = (bar.width() * hm.overlap_percent as f32 / 100.0).max(bar.height()).min(bar.width());
                clip.rect_filled(r(bar.left(), bar.top(), fill_w, bar.height()), bar_r, ui_hm::OVERLAP_ACCENT);
            }
        }
    }

    let ov_head_font = look::font(13.0, weight::MEDIUM);
    clip.text(
        pos2(PANE_X, geom.overlap_headline_y + 10.0),
        Align2::LEFT_CENTER,
        fit(p, &ui_hm::overlap_headline(hm), &ov_head_font, w),
        ov_head_font,
        theme::fg_3(),
    );
    if let Some(sy) = geom.overlap_summary_y {
        let ov_muted = egui::text::TextFormat {
            font_id: look::font(12.5, weight::MEDIUM),
            color: theme::fg_3(),
            valign: egui::Align::Center,
            ..Default::default()
        };
        let ov_val = egui::text::TextFormat {
            font_id: look::font(12.5, weight::SEMIBOLD),
            color: look::label(),
            valign: egui::Align::Center,
            ..Default::default()
        };
        if let Some(job) = ui_hm::overlap_summary_job(hm, ov_muted, ov_val, w) {
            let g = p.layout_job(job);
            clip.galley(pos2(PANE_X, sy + (18.0 - g.size().y) * 0.5), g, theme::fg_3());
        }
    }

    if let (Some(ov_rect), Some(ov_axis_y), Some(ov_readout)) = (geom.overlap_grid, geom.overlap_axis_y, geom.overlap_readout) {
        draw_grid(ov_rect, ov_axis_y, true);
        draw_legend_and_readout(ov_readout, true);
    }

    if let Some(footer_y) = geom.footer_y {
        let note = ui_hm::coverage_note(hm);
        if !note.is_empty() {
            let note_font = look::font(12.0, weight::MEDIUM);
            widgets::icon(clip, pos2(PANE_X + 7.0, footer_y), icons::INFO, 13.0, theme::fg_3());
            clip.text(pos2(PANE_X + 20.0, footer_y), Align2::LEFT_CENTER, fit(p, &note, &note_font, w - 22.0), note_font, theme::fg_3());
        }
    }
}

/// The report's page under its items: what is sent, said plainly.
fn draw_report(p: &Painter, view: &ReportView) {
    let font = look::font(20.0, weight::BOLD);
    p.text(pos2(PANE_X, TALK_TOP + 12.0), Align2::LEFT_CENTER, tr("Report this message"), font, look::label());
    let sub = if view.vrchat { tr("To Orbiters' trust and safety team") } else { tr("Feedback on N4N0's assistant, to Orbiters' team") };
    let font = look::font(13.5, weight::MEDIUM);
    p.text(pos2(PANE_X, TALK_TOP + 34.0), Align2::LEFT_CENTER, fit(p, sub, &font, PANE_R - PANE_X), font, look::muted());
    let caption = |y: f32, words: &str| {
        let font = look::font(13.0, weight::BOLD);
        p.text(pos2(PANE_X, y), Align2::LEFT_CENTER, words.to_uppercase(), font, look::muted());
    };
    caption(TALK_TOP + 62.0, tr("The message"));
    let quote = r(PANE_X, TALK_TOP + 72.0, PANE_R - PANE_X, 52.0);
    p.tile_filled(quote, look::radius(12.0), look::tile());
    let mut job = egui::text::LayoutJob::simple(format!("{} · {}", view.from_name, view.text), look::font(14.5, weight::MEDIUM), look::label(), quote.width() - 24.0);
    job.wrap.max_rows = 2;
    p.galley(quote.min + vec2(12.0, 8.0), p.layout_job(job), look::label());
    caption(REPORT_REASONS_TOP - 12.0, tr("Why"));
    // What goes, and what Orbiters can do with it.
    let mut y = REPORT_REASONS_TOP + 2.0 * (BUTTON_H + 8.0) + if view.around > 0 { BUTTON_H + 16.0 } else { 6.0 };
    let note = |y: f32, words: &str, colour: Color32| -> f32 {
        let mut job = egui::text::LayoutJob::simple(words.to_string(), look::font(12.5, weight::MEDIUM), colour, PANE_R - PANE_X);
        job.wrap.max_rows = 3;
        let g = p.layout_job(job);
        let h = g.size().y;
        p.galley(pos2(PANE_X, y), g, colour);
        y + h + 6.0
    };
    if view.vrchat {
        y = note(y, tr("This came through VRChat: Orbiters cannot act on a VRChat account. Your report still helps keep Orbiters safe. To report the account itself, use Report on their profile in VRChat or on VRChat's website."), look::muted());
    }
    let sent = if view.include {
        tr("Sent to Orbiters: the message, who sent it and when, the surrounding messages above, the reason and your note, with your Orbiters account. Nothing else.")
    } else {
        tr("Sent to Orbiters: the message, who sent it and when, the reason and your note, with your Orbiters account. Nothing else.")
    };
    y = note(y, sent, look::muted());
    note(y, tr("By sending, you confirm this report is accurate and made in good faith."), theme::fg_4());
}

/// The chip of the picture joined: its thumbnail, its name, its ×; a press takes it off.
fn attached_rect() -> Rect {
    r(PANE_X + 8.0, ATTACHED_TOP, 300.0, 46.0)
}

/// The page's keys while typing in a headset: digits, three rows of letters, then the space bar, Backspace and Done.
fn keys(layout: KeyboardLayout) -> Vec<(Action, Rect, Look)> {
    let rows: [&str; 4] = match layout {
        KeyboardLayout::Qwerty => ["1234567890", "qwertyuiop", "asdfghjkl'", "zxcvbnm,.?"],
        KeyboardLayout::Azerty => ["1234567890", "azertyuiop", "qsdfghjklm", "wxcvbn',.?"],
    };
    let w = ((PANE_R - PANE_X) - 9.0 * KEY_GAP) / 10.0;
    let mut out = Vec::new();
    for (n, row) in rows.iter().enumerate() {
        let y = KEYS_TOP + n as f32 * (KEY_H + KEY_GAP);
        for (i, c) in row.chars().enumerate() {
            out.push((Action::SocialType(c), r(PANE_X + i as f32 * (w + KEY_GAP), y, w, KEY_H), Look::SocialKeyCap(c)));
        }
    }
    let y = KEYS_TOP + 4.0 * (KEY_H + KEY_GAP);
    let at = |from: f32, units: f32| r(PANE_X + from * (w + KEY_GAP), y, units * w + (units - 1.0) * KEY_GAP, KEY_H);
    out.push((Action::SocialType('!'), at(0.0, 1.0), Look::SocialKeyCap('!')));
    out.push((Action::SocialType(' '), at(1.0, 5.0), Look::SocialKeyCap(' ')));
    out.push((Action::SocialType('-'), at(6.0, 1.0), Look::SocialKeyCap('-')));
    out.push((Action::SocialBackspace, at(7.0, 2.0), Look::SocialKeyCap('\u{8}')));
    out.push((Action::SocialKeysAway, at(9.0, 1.0), Look::SocialKeyCap('\u{1b}')));
    out
}

/// What can be pressed: the people of the list in view, the head's buttons, what the conversation's list shows that can be pressed,
/// the composer and, while typing in a headset, the keys.
pub fn items(facts: &Facts) -> Vec<Item> {
    let f = &facts.social;
    let mut out = vec![
        Item { action: Action::SocialFind, rect: find_rect(), look: Look::SocialFind },
        Item { action: Action::SocialWithN4n0, rect: only_rect(), look: Look::SocialWithN4n0 },
    ];
    // Inside the field, at its right end: after it, so a press there clears.
    if !f.search.is_empty() {
        out.push(Item { action: Action::SocialFindClear, rect: find_clear_rect(), look: Look::SocialFindClear });
    }
    let offset = list_offset(facts);
    for (i, tile) in f.play_grid.iter().enumerate() {
        let rect = play_tile_rect(tile, offset);
        if let Some(seen) = shown_in(rect, list_view()) {
            out.push(Item { action: Action::SocialPick(tile.key), rect: seen, look: Look::SocialPlayTile(i) });
            let (c, rad) = play_tile_avatar(rect);
            let x_rect = crate::play_intent_ui::dismiss_cross_rect(c, rad).expand(2.0);
            if x_rect.intersects(list_view()) {
                if let SocialKey::Person(k) = tile.key {
                    out.push(Item { action: Action::SocialPlayIntentDismiss(k), rect: x_rect.intersect(list_view()), look: Look::SocialPlayDismiss(i) });
                }
            }
        }
    }
    for (i, row) in f.rows.iter().enumerate().filter(|(_, row)| row.header.is_none()) {
        if let Some(rect) = shown_in(row_rect(row, offset), list_view()) {
            out.push(Item { action: Action::SocialPick(row.key), rect, look: Look::SocialRow(i) });
        }
    }
    if let (true, SocialKey::Person(key), Some(world)) = (facts.talk_worlds && f.report.is_none(), f.open, f.head_world) {
        let x = PANE_X + 62.0;
        let width = measure(&f.head.1, &look::font(14.5, weight::MEDIUM)).min(head_name_end(facts) - x);
        if width > 0.0 {
            out.push(Item { action: Action::SocialWorld(key, world), rect: r(x, HEAD_TOP + 27.0, width, 24.0), look: Look::SocialWorld });
        }
    }
    for (action, button, rect) in head_buttons(facts) {
        out.push(Item { action, rect, look: Look::SocialButton(button) });
    }
    if let Some(pi) = &f.play_intent {
        let act = if pi.busy { Action::Idle } else { Action::SocialPlayIntentSet };
        out.push(Item { action: act, rect: play_button_rect(), look: Look::SocialPlayButton });
        if pi.brightness > 0.0 {
            let stop_act = if pi.busy { Action::Idle } else { Action::SocialPlayIntentStop };
            out.push(Item { action: stop_act, rect: play_stop_rect(), look: Look::SocialPlayStop });
        }
    }
    // N4N0's conversation: the old Ask page's question, Retry and the cards' buttons.
    if f.open == SocialKey::N4n0 {
        out.extend(super::talk_items(facts));
    }
    if f.open == SocialKey::Room {
        let offset = talk_offset(facts);
        for (i, (key, ..)) in f.people.iter().enumerate() {
            if let Some(rect) = shown_in(person_rect(i, offset), talk_view(f)) {
                out.push(Item { action: Action::SocialPick(SocialKey::Person(*key)), rect, look: Look::SocialPerson(i) });
            }
        }
    }
    // The report being written takes the conversation's place: its reasons, the surrounding messages, Send report and Cancel.
    if let Some(view) = &f.report {
        out.extend(report_items(view));
        return out;
    }
    // Friend presence heatmap: compressed strip under the head (collapsed), or period + collapse buttons inside the single scroll (expanded).
    if has_heatmap(f) {
        if f.heatmap_expanded {
            let geom = expanded_geom(f, talk_offset(facts));
            let view = talk_view(f);
            // In the head, where the collapsed activity was: it stays while the activity scrolls.
            if let Some(rect) = head_collapse(facts) {
                out.push(Item { action: Action::SocialHeatmapToggle, rect, look: Look::SocialHeatmapCollapse });
            }
            for (period, prect) in geom.periods {
                if let Some(rect) = shown_in(prect, view) {
                    out.push(Item { action: Action::SocialHeatmapPeriod(period), rect, look: Look::SocialHeatmapPeriod(period) });
                }
            }
        } else {
            if let Some((rect, _, _)) = head_strip(facts) {
                out.push(Item { action: Action::SocialHeatmapToggle, rect, look: Look::SocialHeatmapStrip });
            }
        }
    }
    // A press on a bubble selects it (Copy, Report… over the composer); a drag still scrolls.
    if matches!(f.open, SocialKey::Person(_)) && f.friend && !f.instances && !f.heatmap_expanded {
        let offset = talk_offset(facts);
        for (n, b) in bubble_rects(f, offset).into_iter().enumerate() {
            if let Some(rect) = b.and_then(|b| shown_in(b, talk_view(f))) {
                out.push(Item { action: Action::SocialSelect(SocialSel::Line(n)), rect, look: Look::SocialBubble(n) });
            }
        }
    }
    if f.selected.is_some() && !f.keys {
        let (copy, report, close) = act_rects();
        out.push(Item { action: Action::SocialCopy, rect: copy, look: Look::SocialAct(0) });
        out.push(Item { action: if f.can_report { Action::SocialReport } else { Action::Idle }, rect: report, look: Look::SocialAct(1) });
        out.push(Item { action: Action::SocialDeselect, rect: close, look: Look::SocialAct(2) });
    }
    if composer(f) {
        let (kind, field, mic, send) = composer_rects(f);
        if let Some([request, invite, picture]) = kind {
            let idle = f.busy;
            out.push(Item { action: if idle { Action::Idle } else { Action::SocialWith(false) }, rect: request, look: Look::SocialWith(false) });
            out.push(Item { action: if idle || !f.can_invite { Action::Idle } else { Action::SocialWith(true) }, rect: invite, look: Look::SocialWith(true) });
            // Pressable while it cannot too (it does nothing then): pointed at, its caption says why ([`caption`]).
            out.push(Item { action: if idle { Action::Idle } else { Action::SocialAttach }, rect: picture, look: Look::SocialAttach });
            if f.attached.is_some() && !f.keys {
                out.push(Item { action: Action::SocialDetach, rect: attached_rect(), look: Look::SocialAttached });
            }
        }
        out.push(Item { action: if f.can_write || f.typing { Action::SocialWrite } else { Action::Idle }, rect: field, look: Look::SocialField });
        // N4N0's: the old page's button, whatever its state (it turns the assistant on, signs in, tries again: `Panels::act`).
        if f.open == SocialKey::N4n0 {
            out.push(Item { action: Action::TalkToggle, rect: mic, look: Look::TalkButton });
        } else {
            out.push(Item { action: if f.can_dictate && !f.busy { Action::SocialMic } else { Action::Idle }, rect: mic, look: Look::SocialMic });
        }
        let can_send = f.can_write && !f.busy && (!f.draft.trim().is_empty() || (f.attached.is_some() && f.open != SocialKey::N4n0));
        out.push(Item { action: if can_send { Action::SocialSend } else { Action::Idle }, rect: send, look: Look::SocialSend });
    }
    // In a headset, the keys type in the composer's field, or in the search (over a room's page too).
    if f.keys {
        out.extend(keys(f.keyboard).into_iter().map(|(action, rect, look)| Item { action, rect, look }));
    }
    out
}

/// A face: their picture when ready ([`SocialFacts::pictures`]), else their initial on their colour; N4N0's own face; the room's people.
pub(super) fn face(p: &Painter, c: Pos2, radius: f32, key: SocialKey, name: &str, pictures: &[(SocialKey, egui::TextureId, [usize; 2])]) {
    match key {
        SocialKey::N4n0 => crate::shared_marks::n4n0_face(p, c, radius),
        SocialKey::Room => {
            p.circle_filled(c, radius, look::tile_hover());
            widgets::icon(p, c, icons::USERS_THREE, radius, look::label());
        }
        SocialKey::Person(_) => match pictures.iter().find(|(k, ..)| *k == key) {
            Some((_, texture, size)) => {
                let rect = Rect::from_center_size(c, Vec2::splat(radius * 2.0));
                let ia = size[0] as f32 / (size[1] as f32).max(1.0);
                let (w, h) = if ia > 1.0 { (1.0 / ia, 1.0) } else { (1.0, ia) };
                p.circle_filled(c, radius, look::tile_hover());
                orbiters_ui::paint::circle_texture(p, rect, *texture, Rect::from_center_size(pos2(0.5, 0.5), vec2(w, h)), Color32::WHITE);
            }
            None => {
                p.circle_filled(c, radius, widgets::name_color(name));
                let initial: String = name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_default();
                p.text(c, Align2::CENTER_CENTER, initial, look::font(radius * 0.95, weight::BOLD), Color32::WHITE);
            }
        },
    }
}

pub(super) fn dot(p: &Painter, c: Pos2, radius: f32, colour: Color32, ground: Color32) {
    p.circle_filled(c, radius + 1.8, ground);
    p.circle_filled(c, radius, colour);
}

/// The page under its items: the open one's head, its lines or its instances or its room, the composer's bar and what the last send
/// came to, the list's notes.
pub fn draw_page(p: &Painter, facts: &Facts) {
    let f = &facts.social;
    // The keys lie on a ground of their own: what is said ends over it, and nothing shows between them (batch 1235: they lay on
    // N4N0's words).
    if f.keys {
        p.tile_filled(KEYS_GROUND, look::radius(18.0), look::header());
    }
    // The sections' headers (the window's friends column's), "Want to play with you" header, then the list's foot.
    let offset = list_offset(facts);
    let list = p.with_clip_rect(list_view());
    if let Some((head_top, count)) = f.play_head {
        let rect = r(LIST_X, PEOPLE_TOP + head_top - offset, LIST_W, PLAY_HEAD_H);
        if rect.intersects(list_view()) {
            let y = rect.center().y + 1.0;
            widgets::icon_fill(&list, pos2(rect.left() + 12.0, y), icons::GAME_CONTROLLER, 13.5, look::accent());
            let font = look::font(13.5, weight::SEMIBOLD);
            let count_s = count.to_string();
            let cw = p.layout_no_wrap(count_s.clone(), font.clone(), look::muted()).size().x;
            list.text(pos2(rect.right() - 8.0, y), Align2::RIGHT_CENTER, count_s, font.clone(), look::muted());
            let words = tr(crate::play_intent_ui::SECTION_TITLE);
            list.text(pos2(rect.left() + 26.0, y), Align2::LEFT_CENTER, fit(p, words, &font, rect.width() - 40.0 - cw), font, look::label());
        }
    }
    for row in f.rows.iter() {
        let Some((count, nested)) = row.header else { continue };
        let rect = row_rect(row, offset);
        if !rect.intersects(list_view()) {
            continue;
        }
        let y = rect.bottom() - 11.0;
        let x = rect.left() + if nested { 18.0 } else { 8.0 };
        let font = look::font(13.0, weight::SEMIBOLD);
        let count = count.to_string();
        let count_galley = cached_galley(&list, &count, &font, look::muted());
        let wide = count_galley.size().x;
        let count_pos = Align2::RIGHT_CENTER.anchor_size(pos2(rect.right() - 8.0, y), count_galley.size()).min;
        list.galley(count_pos, count_galley, look::muted());
        if nested {
            paint_fit(&list, pos2(x, y), Align2::LEFT_CENTER, &row.name, look::font(14.0, weight::SEMIBOLD), rect.right() - 20.0 - wide - x, look::label());
        } else {
            let upper = row.name.to_uppercase();
            paint_fit(&list, pos2(x, y), Align2::LEFT_CENTER, &upper, look::font(13.0, weight::BOLD), rect.right() - 20.0 - wide - x, look::muted());
        }
    }
    let foot = match f.foot {
        ListFoot::None => None,
        ListFoot::Reading => Some((Some(icons::CIRCLE_NOTCH), tr("Reading your friends…").to_string())),
        ListFoot::Nobody => Some((Some(icons::MAGNIFYING_GLASS), tr!("Nobody matches “{text}”", text = f.search.trim()))),
        ListFoot::SignedOut => Some((None, tr("Sign in to VRChat in Orbiters to see your friends here.").to_string())),
        ListFoot::Empty => Some((None, tr("No friends yet").to_string())),
        ListFoot::NoneWithN4n0 | ListFoot::NoneVerified if !f.search.trim().is_empty() => Some((Some(icons::MAGNIFYING_GLASS), tr!("No friend with N4N0 matches “{text}”", text = f.search.trim()))),
        ListFoot::NoneWithN4n0 => Some((None, tr("None of your friends has N4N0 with their VRChat account linked yet.").to_string())),
        ListFoot::NoneVerified => Some((None, tr(crate::with_n4n0::LIST_NONE_VERIFIED).to_string())),
        ListFoot::N4n0Unknown => Some((None, tr("Sign in to Orbiters with this VRChat account linked to see which friends have N4N0.").to_string())),
        ListFoot::N4n0CodesOff => Some((None, tr(crate::with_n4n0::LIST_CODES_OFF).to_string())),
        ListFoot::N4n0Unverified => Some((None, tr(crate::with_n4n0::LIST_UNVERIFIED).to_string())),
    };
    if let Some((icon, words)) = foot {
        let y = PEOPLE_TOP + f.list_end - offset + 12.0;
        let mut x = LIST_X + 8.0;
        if let Some(icon) = icon {
            widgets::icon(&list, pos2(x + 10.0, y + 10.0), icon, 18.0, look::muted());
            x += 30.0;
        }
        let mut job = egui::text::LayoutJob::simple(words, look::font(14.5, weight::MEDIUM), look::muted(), LIST_X + LIST_W - 8.0 - x);
        job.halign = egui::Align::LEFT;
        job.wrap.max_rows = FOOT_ROWS;
        list.galley(pos2(x, y), p.layout_job(job), look::muted());
    }
    // The head: face, name, where they are.
    let (name, line) = &f.head;
    face(p, pos2(PANE_X + 26.0, HEAD_TOP + HEAD_H / 2.0), 25.0, f.open, name, &f.pictures);
    let x = PANE_X + 62.0;
    let end = head_name_end(facts);
    let font = look::font(22.0, weight::BOLD);
    paint_fit(p, pos2(x, HEAD_TOP + 15.0), Align2::LEFT_CENTER, name, font, end - x, look::label());
    let font = look::font(14.5, weight::MEDIUM);
    let ink = if facts.talk_worlds && f.head_world.is_some() && f.report.is_none() { look::accent() } else { look::muted() };
    paint_fit(p, pos2(x, HEAD_TOP + 39.0), Align2::LEFT_CENTER, line, font, end - x, ink);
    if let Some(report) = &f.report {
        draw_report(p, report);
        return;
    }
    let view = talk_view(f);
    let clip = p.with_clip_rect(view);
    let offset = talk_offset(facts);
    if composer(f) {
        let bar = r(PANE_X, BAR_TOP, PANE_R - PANE_X, BAR_H);
        p.tile_filled(bar, look::radius(BAR_H / 2.0), look::tile());
        // What the last send came to, Sending…, Listening…, and how much more fits.
        let font = look::font(13.5, weight::SEMIBOLD);
        let (words, colour) = if f.copied {
            (tr("Copied").to_string(), theme::OK)
        } else if let Some((ok, words)) = &f.said {
            (words.clone(), if *ok { theme::OK } else { theme::WARN })
        } else if f.busy {
            (tr("Sending…").to_string(), look::accent())
        } else if f.dictating || (f.open == SocialKey::N4n0 && matches!(facts.talk, TalkNow::Listening(_))) {
            (tr("Listening…").to_string(), look::accent())
        } else if f.typing && !f.finding && facts.desktop {
            (tr("Type on your keyboard · Enter sends · Esc stops").to_string(), look::muted())
        } else if f.open == SocialKey::N4n0 && super::talk_bottom(facts) >= super::TALK_FOOT {
            // (Under a question, Doing or Retry the line is theirs.)
            (super::talk_hint(facts), look::muted())
        } else {
            (String::new(), look::muted())
        };
        if !words.is_empty() {
            paint_fit(p, pos2(PANE_X + 16.0, STATUS_Y), Align2::LEFT_CENTER, &words, font.clone(), 520.0, colour);
        }
        if (f.typing && !f.finding) || !f.draft.is_empty() {
            let count = format!("{}/{}", f.draft.chars().count(), most_typed(f));
            p.text(pos2(PANE_R - 16.0, STATUS_Y), Align2::RIGHT_CENTER, count, font, look::muted());
        }
    }
    if f.open == SocialKey::N4n0 {
        super::draw_conversation(p, facts);
        return;
    }
    if f.open == SocialKey::Room {
        if f.people.is_empty() {
            text(p, pos2((PANE_X + PANE_R) / 2.0, 300.0), Align2::CENTER_CENTER, tr("Nobody else is here"), 18.0, weight::MEDIUM, look::muted());
        }
        return;
    }
    if has_heatmap(f) && f.heatmap_expanded {
        draw_expanded_heatmap(&clip, p, facts, offset);
        return;
    }
    if f.instances || (matches!(f.open, SocialKey::Person(_)) && !f.friend) {
        let mut y = pane_top(f) - offset;
        for (world, line, together) in &f.visits {
            let row = r(PANE_X, y, TALK_R - PANE_X, VISIT_H);
            clip.tile_filled(row, look::radius(12.0), look::tile());
            widgets::icon(&clip, pos2(row.left() + 24.0, row.center().y), icons::GLOBE_HEMISPHERE_WEST, 20.0, if *together { look::accent() } else { look::muted() });
            let font = look::font(16.5, weight::SEMIBOLD);
            clip.text(pos2(row.left() + 48.0, row.center().y - 9.0), Align2::LEFT_CENTER, fit(p, world, &font, row.width() - 64.0), font, look::label());
            let font = look::font(13.5, weight::MEDIUM);
            clip.text(pos2(row.left() + 48.0, row.center().y + 11.0), Align2::LEFT_CENTER, fit(p, line, &font, row.width() - 64.0), font, if *together { look::accent() } else { look::muted() });
            y += VISIT_H + 6.0;
        }
        y += 12.0;
        if !f.videos.is_empty() {
            let font = look::font(14.0, weight::BOLD);
            clip.text(pos2(PANE_X, y + 8.0), Align2::LEFT_CENTER, tr("Videos seen together").to_uppercase(), font, look::muted());
            y += 26.0;
            for (title, line) in &f.videos {
                let row = r(PANE_X, y, TALK_R - PANE_X, VIDEO_H);
                clip.tile_filled(row, look::radius(10.0), look::tile());
                widgets::icon(&clip, pos2(row.left() + 20.0, row.center().y), icons::FILM_STRIP, 16.0, look::muted());
                let font = look::font(14.5, weight::SEMIBOLD);
                clip.text(pos2(row.left() + 40.0, row.center().y), Align2::LEFT_CENTER, fit(p, title, &font, (row.width() - 60.0) * 0.55), font, look::label());
                let font = look::font(13.0, weight::MEDIUM);
                clip.text(pos2(row.right() - 14.0, row.center().y), Align2::RIGHT_CENTER, fit(p, line, &font, (row.width() - 60.0) * 0.42), font, look::muted());
                y += VIDEO_H + 6.0;
            }
        }
        let mut job = egui::text::LayoutJob::simple(f.visits_note.clone(), look::font(14.5, weight::MEDIUM), look::muted(), TALK_R - PANE_X);
        job.halign = egui::Align::LEFT;
        clip.galley(pos2(PANE_X, y), p.layout_job(job), look::muted());
        return;
    }
    if f.lines.is_empty() {
        let words = tr("Nothing yet. Boop them, or write a message below: it goes with an invite request, or an invite into your instance.");
        let mut job = egui::text::LayoutJob::simple(words.to_string(), look::font(16.0, weight::MEDIUM), look::muted(), 520.0);
        job.halign = egui::Align::Center;
        let galley = p.layout_job(job);
        let at = pos2((PANE_X + PANE_R) / 2.0, (pane_top(f) + talk_bottom(f)) / 2.0 - galley.size().y / 2.0);
        clip.galley(at, galley, look::muted());
        return;
    }
    // Oldest at the top, newest at the foot: the list starts at its foot ([`talk_max`]).
    let mut y = pane_top(f) + 4.0 - offset;
    let most = (TALK_R - PANE_X) * 0.78;
    let rects = bubble_rects(f, offset);
    for (n, l) in f.lines.iter().enumerate() {
        let h = line_height(l);
        if y + h < pane_top(f) || y > view.bottom() {
            y += h;
            continue;
        }
        if l.system {
            let s = format!("{} · {}", l.words, l.when);
            let font = look::font(13.5, weight::MEDIUM);
            clip.text(pos2((PANE_X + TALK_R) / 2.0, y + h / 2.0), Align2::CENTER_CENTER, fit(p, &s, &font, TALK_R - PANE_X), font, look::muted());
            y += h;
            continue;
        }
        let words_font = look::font(15.5, weight::MEDIUM);
        let quote_font = look::font(14.0, weight::MEDIUM);
        let words = fit(p, &l.words, &words_font, most - 58.0);
        let quote = (!l.quote.trim().is_empty()).then(|| fit(p, &format!("“{}”", l.quote.trim()), &quote_font, most - 58.0));
        let Some(b) = rects.get(n).copied().flatten() else { y += h; continue };
        clip.tile_filled(b, look::radius(16.0), if l.out { theme::alpha(look::accent(), 0.22) } else { look::tile() });
        if f.selected == Some(SocialSel::Line(n)) {
            clip.tile_stroke(b, look::radius(16.0), Stroke::new(2.0, look::accent()), egui::StrokeKind::Inside);
        }
        // An Orbiters message has no icon: its text starts where the icon would be.
        let x = if l.icon.is_empty() { b.left() + 18.0 } else { b.left() + 40.0 };
        if !l.icon.is_empty() {
            widgets::icon(&clip, pos2(b.left() + 21.0, b.top() + 20.0), l.icon, 16.0, if l.out { look::accent() } else { look::muted() });
        }
        clip.text(pos2(x, b.top() + 20.0), Align2::LEFT_CENTER, words, words_font, look::label());
        if let Some(q) = quote {
            clip.text(pos2(x, b.top() + 40.0), Align2::LEFT_CENTER, q, quote_font, look::muted());
        }
        // Its time under it, at its side (as the window's Social has it).
        // Omit the detached footer timestamp when its bubble has scrolled completely above the top clip edge,
        // so no half-sliced orphan timestamp peeks out from beneath the heatmap strip.
        if b.bottom() > pane_top(f) + 2.0 {
            let when_font = look::font(12.0, weight::MEDIUM);
            let (at, align) = if l.out { (pos2(b.right() - 6.0, b.bottom() + 9.0), Align2::RIGHT_CENTER) } else { (pos2(b.left() + 6.0, b.bottom() + 9.0), Align2::LEFT_CENTER) };
            let (words, colour) = match &l.ack {
                Some((ack, warn)) => (format!("{} · {ack}", l.when), if *warn { theme::WARN } else { look::muted() }),
                None => (l.when.clone(), look::muted()),
            };
            clip.text(at, align, fit(p, &words, &when_font, most), when_font, colour);
        }
        y += h;
    }
}

/// One of the page's items.
pub fn draw_item(p: &Painter, item: &Item, facts: &Facts, hovered: bool, pressed: bool) {
    let f = &facts.social;
    let idle = item.action == Action::Idle;
    let fill = |lit: bool| if lit || pressed { look::tile_down() } else if hovered { look::tile_hover() } else { look::tile() };
    match item.look {
        Look::SocialWorld => {
            if hovered || pressed {
                p.line_segment([item.rect.left_bottom(), item.rect.right_bottom()], (1.5, look::accent()));
            }
        }
        Look::SocialRow(i) => {
            let Some(row) = f.rows.get(i) else { return };
            let rect = row_rect(row, list_offset(facts));
            let p = p.with_clip_rect(list_view());
            p.tile_filled(rect, look::radius(14.0), fill(row.lit));
            if row.lit {
                p.tile_filled(r(rect.left(), rect.center().y - 12.0, 3.0, 24.0), look::radius(1.5), look::accent());
            }
            let c = pos2(rect.left() + 31.0, rect.center().y);
            face(&p, c, 20.0, row.key, &row.name, &f.pictures);
            if let Some(colour) = row.dot {
                dot(&p, c + vec2(14.5, 14.5), 4.5, colour, if row.lit { look::tile_down() } else { look::tile() });
            }
            let x = rect.left() + 61.0;
            let font = look::font(16.0, weight::SEMIBOLD);
            paint_fit(&p, pos2(x, rect.center().y - 9.0), Align2::LEFT_CENTER, &row.name, font, rect.right() - x - 8.0, look::label());
            let font = look::font(13.0, weight::MEDIUM);
            paint_fit(&p, pos2(x, rect.center().y + 11.0), Align2::LEFT_CENTER, &row.line, font, rect.right() - x - 8.0, look::muted());
        }
        Look::SocialPerson(i) => {
            let Some((key, name, is_friend, _)) = f.people.get(i) else { return };
            let rect = person_rect(i, talk_offset(facts));
            let p = p.with_clip_rect(talk_view(f));
            p.tile_filled(rect, look::radius(14.0), fill(false));
            face(&p, pos2(rect.left() + 31.0, rect.center().y), 20.0, SocialKey::Person(*key), name, &f.pictures);
            let font = look::font(16.0, weight::SEMIBOLD);
            paint_fit(&p, pos2(rect.left() + 61.0, rect.center().y - 9.0), Align2::LEFT_CENTER, name, font, rect.width() - 100.0, look::label());
            let font = look::font(13.0, weight::MEDIUM);
            let line = if *is_friend { tr("Friend") } else { tr("Not in your friends list") };
            p.text(pos2(rect.left() + 61.0, rect.center().y + 11.0), Align2::LEFT_CENTER, line.to_string(), font, look::muted());
            widgets::icon(&p, pos2(rect.right() - 24.0, rect.center().y), icons::CARET_RIGHT, 18.0, look::muted());
        }
        Look::SocialButton(which) => {
            let rect = item.rect;
            let (icon, words) = which.words();
            // Call for a friend who cannot get an N4N0 call: greyed out as the others are, still pointed at and pressed for why.
            let idle = idle || (which == SocialButton::Call && f.call_no.is_some());
            let lit = matches!(which, SocialButton::Conversation | SocialButton::Assistant(true) | SocialButton::Log(true, _));
            let ink = if idle { theme::alpha(look::muted(), 0.45) } else { look::label() };
            p.tile_filled(rect, look::radius(rect.height() / 2.0), if idle { look::tile() } else { fill(lit) });
            if rect.width() <= BUTTON_H + 1.0 {
                widgets::icon(p, rect.center(), icon, 20.0, ink);
                return;
            }
            let font = look::font(14.0, weight::SEMIBOLD);
            let galley = fit_galley(p, &words, &font, rect.width() - 44.0, ink);
            let wide = galley.size().x;
            let start = rect.center().x - (wide + 26.0) / 2.0;
            widgets::icon(p, pos2(start + 9.0, rect.center().y), icon, 18.0, ink);
            let pos = Align2::LEFT_CENTER.anchor_size(pos2(start + 26.0, rect.center().y), galley.size()).min;
            p.galley(pos, galley, ink);
        }
        Look::SocialWith(invite) => {
            let rect = item.rect;
            let on = f.with_invite == invite;
            let (icon, words) = if invite {
                (icons::PAPER_PLANE_TILT, tr("Invite"))
            } else if f.orbiters {
                (icons::CHAT_TEARDROP_TEXT, tr_ctx("Orbiters message, short", "Message"))
            } else {
                (icons::ENVELOPE_SIMPLE, tr_ctx("request invite, short", "Request"))
            };
            let ink = if idle && !on { theme::alpha(look::muted(), 0.45) } else if on { look::label() } else { look::muted() };
            if on {
                p.tile_filled(rect.shrink(2.0), look::radius(rect.height() / 2.0), look::tile_down());
            } else if hovered && !idle {
                p.tile_filled(rect.shrink(2.0), look::radius(rect.height() / 2.0), look::tile_hover());
            }
            let font = look::font(14.0, weight::SEMIBOLD);
            let galley = fit_galley(p, words, &font, rect.width() - 40.0, ink);
            let wide = galley.size().x;
            let start = rect.center().x - (wide + 22.0) / 2.0;
            widgets::icon(p, pos2(start + 8.0, rect.center().y), icon, 16.0, ink);
            let pos = Align2::LEFT_CENTER.anchor_size(pos2(start + 22.0, rect.center().y), galley.size()).min;
            p.galley(pos, galley, ink);
        }
        Look::SocialField => {
            let rect = item.rect;
            let writing = f.typing && !f.finding;
            if writing {
                p.tile_filled(rect, look::radius(rect.height() / 2.0), look::tile_down());
                p.tile_stroke(rect, look::radius(rect.height() / 2.0), Stroke::new(1.5, theme::alpha(look::accent(), 0.7)), egui::StrokeKind::Inside);
            } else if hovered && !idle {
                p.tile_filled(rect, look::radius(rect.height() / 2.0), look::tile_hover());
            }
            let font = look::font(16.0, weight::MEDIUM);
            let room = rect.width() - 34.0;
            let x = rect.left() + 16.0;
            let hint = match f.open {
                SocialKey::N4n0 if !f.can_write => tr("N4N0's assistant is off").to_string(),
                SocialKey::N4n0 => tr("Ask N4N0 anything…").to_string(),
                _ if !f.can_write && f.elsewhere.is_some() => f.elsewhere.unwrap_or_default().to_string(),
                _ if !f.can_write && f.with_invite => tr("Join an instance to invite them").to_string(),
                _ if !f.can_write => tr("Sign in to VRChat to message them").to_string(),
                _ => tr!("Message {name}…", name = f.head.0),
            };
            draw_field_text(p, x, rect.center().y, room, &f.draft, &hint, f.draft_cursor, font, look::label(), look::muted(), look::label(), writing);
        }
        // The search over the people (round 5): the desktop column's hint, what is typed with its caret while it takes the keys.
        Look::SocialFind => {
            let rect = item.rect;
            let radius = look::radius(rect.height() / 2.0);
            p.tile_filled(rect, radius, if f.finding { look::tile_down() } else if hovered { look::tile_hover() } else { look::tile() });
            if f.finding {
                p.tile_stroke(rect, radius, Stroke::new(1.5, theme::alpha(look::accent(), 0.7)), egui::StrokeKind::Inside);
            }
            widgets::icon(p, pos2(rect.left() + 22.0, rect.center().y), icons::MAGNIFYING_GLASS, 18.0, if f.finding { look::label() } else { look::muted() });
            let x = rect.left() + 40.0;
            let room = rect.right() - x - if f.search.is_empty() { 14.0 } else { FIND_H + 4.0 };
            let font = look::font(15.0, weight::MEDIUM);
            draw_field_text(p, x, rect.center().y, room, &f.search, tr("Search friends, worlds, notes"), f.search_cursor, font, look::label(), look::muted(), look::label(), f.finding);
        }
        Look::SocialWithN4n0 => {
            // Quiet: a small box and its words, no surface of its own (it filters, it is not a place to go).
            let rect = item.rect;
            let on = f.with_n4n0;
            let side = 18.0;
            let tick = Rect::from_min_size(pos2(rect.left() + 8.0, rect.center().y - side / 2.0), Vec2::splat(side));
            let round = look::radius(5.0);
            if on {
                p.tile_filled(tick, round, if pressed { theme::mix(look::accent(), Color32::BLACK, 0.2) } else { look::accent() });
                widgets::icon(p, tick.center(), icons::CHECK, 13.0, look::on_accent());
            } else {
                p.tile_filled(tick, round, if pressed { look::tile_down() } else if hovered { look::tile_hover() } else { look::tile() });
                p.tile_stroke(tick, round, Stroke::new(1.5, if hovered { look::label() } else { theme::fg_4() }), egui::StrokeKind::Inside);
            }
            let font = look::font(13.5, weight::MEDIUM);
            let ink = if on || hovered { look::label() } else { look::muted() };
            let x = tick.right() + 9.0;
            paint_fit(p, pos2(x, rect.center().y), Align2::LEFT_CENTER, tr("Only friends with N4N0"), font, rect.right() - x - 6.0, ink);
        }
        Look::SocialFindClear => {
            let rect = item.rect;
            if hovered || pressed {
                p.circle_filled(rect.center(), rect.height() / 2.0 - 5.0, if pressed { look::tile_hover() } else { theme::alpha(look::tile_hover(), 0.8) });
            }
            widgets::icon(p, rect.center(), icons::X, 17.0, look::label());
        }
        Look::SocialMic => {
            let rect = item.rect;
            let live = f.dictating || (f.open == SocialKey::N4n0 && f.listening);
            if live {
                p.circle_filled(rect.center(), rect.height() / 2.0, theme::alpha(look::accent(), 0.25));
            } else if hovered && !idle {
                p.circle_filled(rect.center(), rect.height() / 2.0, look::tile_hover());
            }
            let ink = if live { look::accent() } else if idle { theme::alpha(look::muted(), 0.45) } else { look::label() };
            widgets::icon(p, rect.center(), icons::MICROPHONE, 22.0, ink);
        }
        Look::SocialSend => {
            let rect = item.rect;
            let (fill, ink) = if idle {
                (look::tile_hover(), theme::alpha(look::muted(), 0.6))
            } else {
                (if pressed { theme::mix(look::accent(), Color32::BLACK, 0.25) } else if hovered { theme::mix(look::accent(), Color32::WHITE, 0.15) } else { look::accent() }, look::on_accent())
            };
            p.tile_filled(rect, look::radius(rect.height() / 2.0), fill);
            let font = look::font(15.5, weight::BOLD);
            let galley = fit_galley(p, tr_ctx("social", "Send"), &font, rect.width() - 46.0, ink);
            let wide = galley.size().x;
            let start = rect.center().x - (wide + 26.0) / 2.0;
            widgets::icon(p, pos2(start + 9.0, rect.center().y), icons::PAPER_PLANE_TILT, 18.0, ink);
            let pos = Align2::LEFT_CENTER.anchor_size(pos2(start + 26.0, rect.center().y), galley.size()).min;
            p.galley(pos, galley, ink);
        }
        Look::SocialAttach => {
            let rect = item.rect;
            if hovered && !idle {
                p.circle_filled(rect.center(), rect.height() / 2.0, look::tile_hover());
            }
            let ink = if f.attached.is_some() { look::accent() } else if idle || !f.can_attach { theme::alpha(look::muted(), 0.45) } else { look::label() };
            widgets::icon(p, rect.center(), icons::IMAGE, 21.0, ink);
        }
        Look::SocialAttached => {
            let rect = item.rect;
            p.tile_filled(rect, look::radius(rect.height() / 2.0), if hovered { look::tile_hover() } else { look::tile_down() });
            let thumb = r(rect.left() + 5.0, rect.top() + 5.0, rect.height() - 10.0, rect.height() - 10.0);
            let thumb_r = look::radius(thumb.height() / 2.0);
            match f.attached_picture {
                Some((t, size)) => {
                    look::tile_texture(p, thumb, thumb_r, t, cover_uv(thumb, size), Color32::WHITE);
                }
                None => {
                    p.tile_filled(thumb, thumb_r, look::tile());
                    widgets::icon(p, thumb.center(), icons::IMAGE, 18.0, look::muted());
                }
            }
            let font = look::font(14.0, weight::SEMIBOLD);
            let name = f.attached.clone().unwrap_or_default();
            p.text(pos2(thumb.right() + 10.0, rect.center().y), Align2::LEFT_CENTER, fit(p, &name, &font, rect.width() - thumb.width() - 60.0), font, look::label());
            widgets::icon(p, pos2(rect.right() - 22.0, rect.center().y), icons::X, 16.0, look::label());
        }
        // A bubble's press area: drawn with its bubble.
        Look::SocialBubble(_) => {}
        Look::SocialAct(which) => {
            let rect = item.rect;
            p.tile_filled(rect, look::radius(rect.height() / 2.0), if idle { look::tile() } else { fill(false) });
            let ink = if idle { theme::alpha(look::muted(), 0.45) } else if which == 1 { theme::WARN } else { look::label() };
            let (icon, words) = match which {
                0 if f.copied => (icons::CHECK, tr("Copied")),
                0 => (icons::COPY, tr("Copy")),
                1 => (icons::SHIELD_WARNING, tr("Report…")),
                _ => (icons::X, ""),
            };
            if words.is_empty() {
                widgets::icon(p, rect.center(), icon, 18.0, ink);
                return;
            }
            let font = look::font(14.0, weight::SEMIBOLD);
            let galley = fit_galley(p, words, &font, rect.width() - 44.0, ink);
            let wide = galley.size().x;
            let start = rect.center().x - (wide + 24.0) / 2.0;
            widgets::icon(p, pos2(start + 8.0, rect.center().y), icon, 16.0, ink);
            let pos = Align2::LEFT_CENTER.anchor_size(pos2(start + 24.0, rect.center().y), galley.size()).min;
            p.galley(pos, galley, ink);
        }
        Look::SocialReasonPill(i) => {
            let Some(view) = &f.report else { return };
            let rect = item.rect;
            let on = view.reason == Some(i);
            p.tile_filled(rect, look::radius(rect.height() / 2.0), if on { theme::alpha(theme::WARN, 0.28) } else { fill(false) });
            if on {
                p.tile_stroke(rect, look::radius(rect.height() / 2.0), Stroke::new(2.0, theme::WARN), egui::StrokeKind::Inside);
            }
            let font = look::font(14.5, weight::SEMIBOLD);
            let words = view.reasons.get(i).map_or("", |r| r.1);
            p.text(rect.center(), Align2::CENTER_CENTER, fit(p, words, &font, rect.width() - 20.0), font, look::label());
        }
        Look::SocialIncludeToggle => {
            let Some(view) = &f.report else { return };
            let rect = item.rect;
            p.tile_filled(rect, look::radius(12.0), fill(false));
            let c = pos2(rect.left() + 24.0, rect.center().y);
            p.tile_filled(Rect::from_center_size(c, vec2(22.0, 22.0)), look::radius(6.0), if view.include { look::accent() } else { look::tile_down() });
            if view.include {
                widgets::icon(p, c, icons::CHECK, 16.0, look::on_accent());
            }
            let font = look::font(15.0, weight::SEMIBOLD);
            p.text(pos2(rect.left() + 46.0, rect.center().y), Align2::LEFT_CENTER, fit(p, tr("Include the surrounding messages"), &font, rect.width() - 60.0), font, look::label());
        }
        Look::SocialReportButton(send) => {
            let rect = item.rect;
            let (fill_c, ink) = match (send, idle) {
                (true, true) => (look::tile_hover(), theme::alpha(look::muted(), 0.6)),
                (true, false) => (if hovered || pressed { theme::mix(theme::WARN, Color32::WHITE, 0.12) } else { theme::WARN }, Color32::BLACK),
                (false, _) => (fill(false), look::label()),
            };
            p.tile_filled(rect, look::radius(rect.height() / 2.0), fill_c);
            let words = if send { tr("Send report") } else { tr("Cancel") };
            let font = look::font(15.0, weight::BOLD);
            p.text(rect.center(), Align2::CENTER_CENTER, fit(p, words, &font, rect.width() - 20.0), font, ink);
        }
        Look::SocialHeatmapStrip => draw_heatmap_strip(p, item.rect, facts, hovered, pressed),
        Look::SocialHeatmapCollapse => {
            let rect = item.rect;
            p.tile_filled(rect, look::radius(rect.height() / 2.0), fill(false));
            let font = look::font(14.0, weight::SEMIBOLD);
            let words = fit(p, tr("Collapse"), &font, rect.width() - 42.0);
            let wide = p.layout_no_wrap(words.clone(), font.clone(), look::label()).size().x;
            let start = rect.center().x - (wide + 22.0) / 2.0;
            widgets::icon(p, pos2(start + 8.0, rect.center().y), icons::CARET_UP, 16.0, look::label());
            p.text(pos2(start + 22.0, rect.center().y), Align2::LEFT_CENTER, words, font, look::label());
        }
        Look::SocialHeatmapPeriod(period) => {
            let geom = expanded_geom(f, talk_offset(facts));
            let Some((_, rect)) = geom.periods.into_iter().find(|(per, _)| *per == period) else { return };
            let p = p.with_clip_rect(talk_view(f));
            let active = f.heatmap_period == period;
            let font = look::font(13.5, if active { weight::BOLD } else { weight::SEMIBOLD });
            draw_segmented_option(&p, rect, crate::presence_heatmap_ui::period_short(period), font, active, hovered || pressed);
        }
        Look::SocialKeyCap(c) => {
            let rect = item.rect;
            p.tile_filled(rect, look::radius(10.0), fill(false));
            match c {
                '\u{8}' => widgets::icon(p, rect.center(), icons::BACKSPACE, 22.0, look::label()),
                '\u{1b}' => widgets::icon(p, rect.center(), icons::CARET_DOWN, 22.0, look::label()),
                ' ' => {}
                c => {
                    let shown: String = if f.finding {
                        c.to_string()
                    } else if f.draft.is_empty() || f.draft.ends_with(['.', '!', '?']) || f.draft.ends_with(". ") || f.draft.ends_with("! ") || f.draft.ends_with("? ") { c.to_uppercase().collect() } else { c.to_string() };
                    p.text(rect.center(), Align2::CENTER_CENTER, shown, look::font(20.0, weight::SEMIBOLD), look::label());
                }
            }
        }
        Look::SocialPlayButton => {
            let Some(pi) = &f.play_intent else { return };
            let phase = crate::play_intent_ui::phase_from_step(f.play_phase, f.play_reduce_motion);
            crate::play_intent_ui::paint_button(
                p,
                item.rect,
                pi.brightness,
                phase,
                hovered,
                pressed,
                pi.busy,
                look::font(14.0, weight::SEMIBOLD),
                16.0,
            );
        }
        Look::SocialPlayStop => {
            let rect = item.rect;
            let bg = if pressed {
                theme::DANGER
            } else if hovered {
                theme::alpha(theme::DANGER, 0.28)
            } else {
                look::tile()
            };
            let fg = if pressed { Color32::WHITE } else if hovered { theme::DANGER } else { look::muted() };
            p.circle_filled(rect.center(), rect.width() * 0.5, bg);
            p.circle_stroke(rect.center(), rect.width() * 0.5, Stroke::new(1.0, theme::white(if hovered { 0.25 } else { 0.10 })));
            widgets::icon(p, rect.center(), icons::X, 15.0, fg);
        }
        Look::SocialPlayTile(i) => {
            let Some(tile) = f.play_grid.get(i) else { return };
            let rect = play_tile_rect(tile, list_offset(facts));
            let p = p.with_clip_rect(list_view());
            let forced = f.play_hover == Some(i);
            let show_hover = hovered || forced;
            if show_hover || pressed {
                p.tile_filled(rect, look::radius(12.0), if pressed { look::tile_down() } else { look::tile_hover() });
            }
            let (c, rad) = play_tile_avatar(rect);
            let phase = crate::play_intent_ui::phase_from_step(f.play_phase, f.play_reduce_motion);
            crate::play_intent_ui::paint_avatar_bloom(&p, c, rad, tile.brightness, phase, show_hover);
            // Faded avatar according to the 7d full + 30d linear fade curve.
            let tint = crate::play_intent_ui::avatar_tint(tile.brightness);
            match f.pictures.iter().find(|(k, ..)| *k == tile.key) {
                Some((_, texture, size)) => {
                    let av_rect = Rect::from_center_size(c, Vec2::splat(rad * 2.0));
                    let ia = size[0] as f32 / (size[1] as f32).max(1.0);
                    let (w, h) = if ia > 1.0 { (1.0 / ia, 1.0) } else { (1.0, ia) };
                    p.circle_filled(c, rad, look::tile_hover());
                    orbiters_ui::paint::circle_texture(&p, av_rect, *texture, Rect::from_center_size(pos2(0.5, 0.5), vec2(w, h)), tint);
                }
                None => {
                    let a = (0.25 + 0.75 * tile.brightness).clamp(0.0, 1.0);
                    p.circle_filled(c, rad, theme::alpha(widgets::name_color(&tile.name), a));
                    let initial: String = tile.name.chars().find(|ch| ch.is_alphanumeric()).map(|ch| ch.to_uppercase().collect()).unwrap_or_default();
                    p.text(c, Align2::CENTER_CENTER, initial, look::font(rad * 0.95, weight::BOLD), theme::alpha(Color32::WHITE, a));
                }
            }
            if let Some(colour) = tile.dot {
                dot(&p, c + vec2(rad * 0.68, rad * 0.68), 4.2, colour, look::tile());
            }
            let font = look::font(11.5, weight::MEDIUM);
            let name_a = (0.42 + 0.58 * tile.brightness).clamp(0.0, 1.0);
            let name_col = theme::alpha(if show_hover { look::label() } else { look::muted() }, name_a);
            p.text(pos2(rect.center().x, c.y + rad + 12.0), Align2::CENTER_CENTER, fit(&p, &tile.name, &font, rect.width() - 4.0), font, name_col);
            // Hovering the profile picture reveals the top-right dismiss `×`.
            if show_hover {
                let x_rect = crate::play_intent_ui::dismiss_cross_rect(c, rad);
                crate::play_intent_ui::paint_dismiss_cross(&p, x_rect, forced, false);
            }
        }
        Look::SocialPlayDismiss(i) => {
            let Some(tile) = f.play_grid.get(i) else { return };
            let forced = f.play_hover == Some(i);
            if !(hovered || pressed || forced) {
                return;
            }
            let rect = play_tile_rect(tile, list_offset(facts));
            let (c, rad) = play_tile_avatar(rect);
            let x_rect = crate::play_intent_ui::dismiss_cross_rect(c, rad);
            let clip = p.with_clip_rect(list_view());
            crate::play_intent_ui::paint_dismiss_cross(&clip, x_rect, hovered || forced, pressed);
        }
        _ => {}
    }
}

/// Paints floating tooltips above all sheet items (so neighboring tiles never paint over them).
pub fn draw_overlay(p: &Painter, facts: &Facts, hovered: Option<&Item>) {
    let f = &facts.social;
    let hover_idx = match hovered.map(|it| &it.look) {
        Some(Look::SocialPlayDismiss(i)) => Some(*i),
        _ => f.play_hover,
    };
    let Some(i) = hover_idx else { return };
    let Some(tile) = f.play_grid.get(i) else { return };
    let rect = play_tile_rect(tile, list_offset(facts));
    if !rect.intersects(list_view()) {
        return;
    }
    let (c, rad) = play_tile_avatar(rect);
    let x_rect = crate::play_intent_ui::dismiss_cross_rect(c, rad);
    let tip = tr(crate::play_intent_ui::DISMISS_TOOLTIP);
    let font = look::font(12.5, weight::MEDIUM);
    let tw = (p.layout_no_wrap(tip.to_string(), font.clone(), look::label()).size().x + 18.0).min(276.0);
    let tx = (x_rect.center().x - tw * 0.25).clamp(list_view().left() + 4.0, PANE_R - tw - 8.0);
    let ty = (rect.top() - 30.0).max(LIST_TOP + 2.0);
    let tip_rect = r(tx, ty, tw, 26.0);
    p.tile_filled(tip_rect, look::radius(8.0), theme::ink_950());
    p.tile_stroke(tip_rect, look::radius(8.0), Stroke::new(1.0, theme::white(0.24)), egui::StrokeKind::Inside);
    p.text(tip_rect.center(), Align2::CENTER_CENTER, fit(p, tip, &font, tw - 12.0), font, look::label());
}

/// A key's letter as it goes in: a capital at the start of the message and of a sentence.
pub fn typed(draft: &str, c: char) -> String {
    let trimmed = draft.trim_end();
    let start = trimmed.is_empty() || trimmed.ends_with(['.', '!', '?']);
    if start && c.is_alphabetic() && (draft.is_empty() || draft.ends_with(' ')) {
        c.to_uppercase().collect()
    } else {
        c.to_string()
    }
}

/// Whether a sentence starts at the caret: the headset's keyboard that stands apart writes a capital there by itself.
pub fn starts_a_sentence(text: &str, cursor: FieldCursor) -> bool {
    let before: String = text.chars().take(cursor.index(text)).collect();
    let said = before.trim_end();
    said.is_empty() || said.len() < before.len() && said.ends_with(['.', '!', '?', '。', '！', '？'])
}

/// What the caption says of the page's parts.
pub fn caption(action: Action, facts: &Facts) -> Option<(String, String)> {
    let f = &facts.social;
    let name = f.head.0.clone();
    Some(match action {
        Action::Social => (tr(TITLE).into(), tr(OPEN_WHY).into()),
        Action::SocialPick(SocialKey::N4n0) => ("N4N0".into(), tr("Your assistant: ask it anything.").into()),
        Action::SocialPick(SocialKey::Room) => (tr("In your instance").into(), tr("Who is here, and where you met them before.").into()),
        Action::SocialWorld(..) => (tr("Worlds in 3D").into(), String::new()),
        Action::SocialPick(_) => (tr("Open their conversation").into(), String::new()),
        Action::SocialBoop => (tr("Boop").into(), tr!("A boop for {name}, through VRChat.", name = name)),
        Action::SocialInvite => (tr("Invite").into(), tr!("Invites {name} into your instance.", name = name)),
        Action::SocialRequest => (tr("Invite request").into(), tr!("Asks {name} for an invite.", name = name)),
        Action::SocialFind => (tr("Search friends, worlds, notes").into(), String::new()),
        Action::SocialWithN4n0 => (
            tr("Only friends with N4N0").into(),
            tr("Friends who run Orbiters - N4N0 with their VRChat account linked: every N4N0 feature works with them.").into(),
        ),
        Action::SocialFindClear => (tr("Clear the search").into(), String::new()),
        Action::SocialWrite => (tr("Write").into(), tr("Type here: what you write goes with an invite or an invite request (64 characters), or to N4N0.").into()),
        Action::SocialSend => (tr_ctx("social", "Send").into(), String::new()),
        Action::SocialMic => (tr("Speak your message").into(), tr("N4N0 listens and writes what you say in the field.").into()),
        Action::SocialInstances(_) => (tr("Instances").into(), tr!("Where {name} was, from what this computer saw.", name = name)),
        Action::SocialWith(_) => (tr("What a message goes with").into(), tr("An invite request, or an invite into your instance.").into()),
        Action::SocialAttach if !f.can_attach => (tr("Join a picture").into(), tr("For VRChat Plus members, with an invite or an invite request.").into()),
        Action::SocialAttach => (tr("Join a picture").into(), tr("One of your pictures goes with the invite or the request.").into()),
        Action::SocialDetach => (tr("Take the picture off").into(), String::new()),
        Action::SocialSelect(_) => (tr("Copy").into(), tr("Press a message to copy it, or report it to Orbiters.").into()),
        Action::SocialReport => (tr("Report…").into(), tr("To Orbiters' trust and safety team").into()),
        Action::SocialHeatmapToggle => (
            tr("Activity").into(),
            if f.heatmap_expanded {
                tr("Collapse the activity heatmap.").into()
            } else {
                tr("Expand to see full activity and common presence.").into()
            },
        ),
        Action::SocialHeatmapPeriod(period) => (
            crate::presence_heatmap_ui::period_long(period).into(),
            tr("Switch the activity heatmap time range.").into(),
        ),
        _ => return None,
    })
}

/// The quick menu's row over Now playing, in its own `w` x `h` (the owner's mockup): N4N0's face, a line, friends' faces as many as fit,
/// More; under them one slim field with the microphone inside its right end.
pub fn wing_items(w: f32, h: f32, facts: &Facts) -> Vec<Item> {
    let mut out = Vec::new();
    // The field holds the row's middle (on the desktop that is where Windows must find something of ours under the pointer); slim all the same.
    let d = (h * 0.44).floor();
    let gap = 3.0;
    let fits = (((w - d * 2.0 - 9.0 + gap) / (d + gap)).floor().max(0.0)) as usize;
    // N4N0 at the left, More at the right, the friends spread evenly between them: no hole before More (Enzo marked one).
    let people = facts.social.wing.len().saturating_sub(1).min(fits);
    let (from, to) = (d + 9.0, w - d - gap);
    // Even air round each (as many gaps as faces and one): no hole, whatever fits.
    let air = if people > 0 { ((to - from - people as f32 * d) / (people + 1) as f32).max(0.0) } else { 0.0 };
    for (i, (key, ..)) in facts.social.wing.iter().enumerate().take(1 + people) {
        let x = if i == 0 { 0.0 } else { from + air + (i - 1) as f32 * (d + air) };
        out.push(Item { action: Action::SocialOpen(*key), rect: r(x, 0.0, d, d), look: Look::WingSocialFace(i) });
    }
    out.push(Item { action: Action::Social, rect: r(w - d, 0.0, d, d), look: Look::WingSocialMore });
    let top = d + 2.0;
    let field_h = (h * 0.455).floor();
    out.push(Item { action: Action::SocialWrite, rect: r(0.0, top, w, field_h), look: Look::WingSocialField });
    // Inside the field, at its right end: last, so a press there is the microphone's.
    out.push(Item { action: Action::Talk, rect: r(w - field_h - 2.0, top, field_h + 2.0, field_h), look: Look::WingSocialMic });
    out
}

/// One part of the quick menu's row.
pub fn draw_wing(p: &Painter, item: &Item, facts: &Facts, hovered: bool, pressed: bool) {
    let rect = item.rect;
    let fill = if pressed { look::tile_down() } else if hovered { look::tile_hover() } else { look::tile() };
    match item.look {
        Look::WingSocialFace(i) => {
            let Some((key, name, _)) = facts.social.wing.get(i) else { return };
            face(p, rect.center(), rect.width() / 2.0 * if hovered { 1.0 } else { 0.94 }, *key, name, &facts.social.pictures);
            if i == 0 && facts.social.wing.len() > 1 {
                let x = rect.right() + 6.0;
                p.line_segment([pos2(x, rect.top() + 6.0), pos2(x, rect.bottom() - 6.0)], Stroke::new(1.5, Color32::from_white_alpha(40)));
            }
        }
        Look::WingSocialMore => {
            p.circle_filled(rect.center(), rect.width() / 2.0, fill);
            widgets::icon(p, rect.center(), icons::DOTS_THREE, rect.width() * 0.5, look::label());
        }
        Look::WingSocialField => {
            p.tile_filled(rect, look::radius(rect.height() / 2.0), fill);
            // Its words whole, smaller where the wing is narrow; the microphone's room kept at its end.
            let room = rect.width() - rect.height() * 1.5;
            let (words, font) = fitted(p, tr("Ask N4N0 / Message friend"), (rect.height() * 0.44).min(13.0), weight::MEDIUM, room, 8.0);
            p.text(pos2(rect.left() + rect.height() * 0.45, rect.center().y), Align2::LEFT_CENTER, words, font, look::muted());
        }
        Look::WingSocialMic => {
            if hovered || pressed {
                p.circle_filled(rect.center(), rect.height() / 2.0 - 2.0, if pressed { look::tile_down() } else { look::tile_hover() });
            }
            widgets::icon(p, rect.center(), icons::MICROPHONE, rect.height() * 0.52, look::label());
        }
        _ => {}
    }
}

/// All tools' Social tile in `tile` (two columns by the accessories' rows): the tile itself, and the faces of friends online on it, each
/// opening that friend's conversation. With a boop or an invite waiting, the tile opens on that person's conversation.
pub fn tile_items(tile: Rect, facts: &Facts) -> Vec<Item> {
    let t = &facts.social.tile;
    let action = t.unread.as_ref().map_or(Action::Social, |(_, key)| Action::SocialOpen(*key));
    let mut out = vec![Item { action, rect: tile, look: Look::SocialLive }];
    let (d, y) = tile_faces(tile);
    let step = d + 10.0;
    let n = (((tile.width() - 28.0 + 10.0) / step).floor().max(0.0) as usize).min(t.faces.len());
    for (i, (key, ..)) in t.faces.iter().enumerate().take(n) {
        out.push(Item { action: Action::SocialOpen(*key), rect: r(tile.left() + 14.0 + i as f32 * step, y, d, d + 18.0), look: Look::SocialLiveFace(i) });
    }
    out
}

/// The faces' size and top on the tile.
fn tile_faces(tile: Rect) -> (f32, f32) {
    let d = ((tile.height() - 110.0).clamp(30.0, 50.0)).floor();
    (d, tile.top() + 52.0)
}

/// The tile under its faces: its name, how many are online, the newest waiting.
pub fn draw_tile(p: &Painter, item: &Item, facts: &Facts, hovered: bool, pressed: bool) {
    let t = &facts.social.tile;
    let rect = item.rect;
    match item.look {
        Look::SocialLive => {
            // As All tools' other tiles: its colour in its ground, its edge lit when pointed at.
            let tint = tool_tint(Action::Social);
            let radius = look::radius(look::ROW_RADIUS);
            p.tile_filled(rect, radius, look::tonal(tint, look::tone(hovered, pressed)));
            if hovered {
                p.tile_stroke(rect.shrink(1.0), radius, Stroke::new(2.0, look::bright(tint)), egui::StrokeKind::Middle);
            }
            let badge = r(rect.left() + 14.0, rect.top() + 12.0, 32.0, 32.0);
            p.tile_filled(badge, look::radius(10.0), theme::alpha(tint, 0.2));
            widgets::icon(p, badge.center(), icons::CHAT_CIRCLE_TEXT, 20.0, tint);
            let font = look::font(19.0, weight::BOLD);
            p.text(pos2(badge.right() + 10.0, badge.center().y), Align2::LEFT_CENTER, fit(p, tr(TITLE), &font, 140.0), font, look::label());
            let font = look::font(13.5, weight::SEMIBOLD);
            let count = if t.signed_in { tr!("{n} online", n = t.online) } else { String::new() };
            p.text(pos2(rect.right() - 14.0, badge.center().y), Align2::RIGHT_CENTER, fit(p, &count, &font, rect.width() - 200.0), font, look::muted());
            if t.faces.is_empty() {
                let words = if !t.signed_in { tr("Sign in to VRChat in Orbiters to see your friends") } else { tr("No friend online right now: message N4N0, or see where people were") };
                let mut job = egui::text::LayoutJob::simple(words.to_string(), look::font(14.5, weight::MEDIUM), look::muted(), rect.width() - 28.0);
                job.wrap.max_rows = 2;
                p.galley(pos2(rect.left() + 14.0, rect.top() + 58.0), p.layout_job(job), look::muted());
            }
            // The foot: the newest waiting, else who can be joined.
            let foot = rect.bottom() - 18.0;
            let font = look::font(14.0, weight::SEMIBOLD);
            match &t.unread {
                Some((words, _)) => {
                    widgets::icon(p, pos2(rect.left() + 22.0, foot), icons::BELL, 16.0, tint);
                    p.text(pos2(rect.left() + 38.0, foot), Align2::LEFT_CENTER, fit(p, words, &font, rect.width() - 52.0), font, tint);
                }
                None if t.signed_in && t.online > 0 => {
                    let words = tr!("{n} in joinable instances", n = t.joinable);
                    p.text(pos2(rect.left() + 14.0, foot), Align2::LEFT_CENTER, fit(p, &words, &font, rect.width() - 28.0), font, look::muted());
                }
                None => {}
            }
        }
        Look::SocialLiveFace(i) => {
            let Some((key, name, _)) = t.faces.get(i) else { return };
            let d = rect.width();
            let c = pos2(rect.center().x, rect.top() + d / 2.0);
            face(p, c, d / 2.0 * if hovered { 1.04 } else { 1.0 }, *key, name, &facts.social.pictures);
            let font = look::font(11.5, weight::SEMIBOLD);
            let first = name.split_whitespace().next().unwrap_or(name);
            p.text(pos2(c.x, rect.top() + d + 9.0), Align2::CENTER_CENTER, fit(p, first, &font, d + 8.0), font, if hovered { look::label() } else { look::muted() });
        }
        _ => {}
    }
}

/// Every face the page, the row and the tile may show: whose, where its picture is. What the overlay hands to [`super::super::faces`].
pub fn faces_wanted(f: &SocialFacts, sheet: bool, wing: bool, tile: bool) -> Vec<(SocialKey, Face)> {
    let mut out: Vec<(SocialKey, Face)> = Vec::new();
    let mut add = |key: SocialKey, face: &Face| {
        if matches!(key, SocialKey::Person(_)) && !face.1.is_empty() && !out.iter().any(|(k, _)| *k == key) {
            out.push((key, face.clone()));
        }
    };
    if sheet {
        add(f.open, &f.head_face);
        for tile in &f.play_grid {
            add(tile.key, &tile.face);
        }
        for row in f.rows.iter() {
            add(row.key, &row.face);
        }
        for (key, _, _, face) in &f.people {
            add(SocialKey::Person(*key), face);
        }
    }
    if wing {
        for (key, _, face) in f.wing.iter() {
            add(*key, face);
        }
    }
    if tile {
        for (key, _, face) in &f.tile.faces {
            add(*key, face);
        }
        for (key, face) in &f.on_widgets {
            add(*key, face);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_core::launcher::{LauncherState, Place, Status};

    const ME: &str = "usr_cccccccc-cccc-cccc-cccc-cccccccccccc";

    fn snap(friends: usize, online: usize) -> Snapshot {
        let mut s = Snapshot::new(Default::default());
        let mut l = LauncherState { source: Source::SignedIn { user_id: ME.into(), name: "Me".into() }, ..Default::default() };
        for i in 0..friends {
            let presence = if i < online { Presence::InGame } else { Presence::Offline };
            let whereabouts = if i < online && i % 2 == 0 { Whereabouts::World(Place { world_id: format!("wrld_{i}"), world_name: format!("World {i}"), world_picture: String::new(), instance_id: String::new(), access: orbiters_core::vrchat_api::InstanceAccess::Public, region: String::new() }) } else { Whereabouts::Private };
            let mut f = Friend { id: format!("usr_00000000-0000-4000-8000-{i:012}"), name: format!("Friend {i:02}"), presence, whereabouts, status: Status::Active, ..Default::default() };
            f.look.icon = format!("https://example.invalid/face-{i}.png");
            l.friends.push(f);
        }
        // Sectioned as the launcher sections what VRChat answers (in the game, on the website, offline).
        orbiters_core::launcher_feed::regroup(&mut l, &[]);
        s.launcher.set(l);
        s
    }

    /// `n` made-up friends, the first `in_game` in the game, the next `website` on the website, the rest offline: a list as long as
    /// VRChat's longest, sectioned as the launcher does.
    fn crowd(n: usize, in_game: usize, website: usize) -> Snapshot {
        let mut s = Snapshot::new(Default::default());
        let mut l = LauncherState { source: Source::SignedIn { user_id: ME.into(), name: "Me".into() }, ..Default::default() };
        for i in 0..n {
            let (presence, whereabouts) = if i < in_game {
                (Presence::InGame, Whereabouts::World(Place { world_id: format!("wrld_{i}"), world_name: format!("Sample World {}", i % 7), world_picture: String::new(), instance_id: String::new(), access: orbiters_core::vrchat_api::InstanceAccess::Public, region: String::new() }))
            } else if i < in_game + website {
                (Presence::Website, Whereabouts::Website)
            } else {
                (Presence::Offline, Whereabouts::Offline)
            };
            let mut f = Friend { id: format!("usr_00000000-0000-4000-8000-{i:012}"), name: format!("Sample {i:04}"), presence, whereabouts, status: Status::Active, ..Default::default() };
            f.look.icon = format!("https://example.invalid/face-{i}.png");
            l.friends.push(f);
        }
        orbiters_core::launcher_feed::regroup(&mut l, &[]);
        s.launcher.set(l);
        s
    }

    fn of(s: &Snapshot, state: &SocialState) -> Facts {
        at(s, state, 0.0)
    }

    /// The facts with the people's list scrolled to `scroll`.
    fn at(s: &Snapshot, state: &SocialState, scroll: f32) -> Facts {
        Facts { sheet: Some(Sheet::Social), gallery_scroll: scroll, social: facts(s, state, 0, true, KeyboardLayout::Qwerty, true, scroll), ..Facts::default() }
    }

    fn names(f: &Facts) -> Vec<String> {
        f.social.rows.iter().map(|r| if r.header.is_some() { format!("# {}", r.name) } else { r.name.clone() }).collect()
    }

    /// One list that scrolls: N4N0 first, then every friend in the window's sections (in the game, then offline here); what shows of it
    /// is laid, and nothing past the page.
    #[test]
    fn the_people_are_one_list_that_scrolls() {
        let s = snap(30, 20);
        let f = of(&s, &SocialState::default());
        assert_eq!(f.social.rows[0].key, SocialKey::N4n0);
        assert!(f.social.rows[0].lit, "N4N0's open when nothing else is");
        assert_eq!(f.social.rows[1].header, Some((20, false)), "the window's first section, in the game, with its count");
        assert!(list_max(&f.social) > 0.0, "more than fit: it scrolls");
        let laid = items(&f);
        let rows: Vec<&Item> = laid.iter().filter(|i| matches!(i.look, Look::SocialRow(_))).collect();
        assert!(rows.len() < 31 && rows.len() >= 7, "only what shows: {}", rows.len());
        assert!(laid.iter().all(|i| i.rect.bottom() <= 576.0 && i.rect.right() <= 1024.0 && i.rect.top() >= 0.0), "on the page");
        assert!(rows.iter().all(|i| i.rect.top() >= PEOPLE_TOP - 0.1), "under the search");
        // Scrolled to its end, the last friend offline shows, pressable.
        let end = at(&s, &SocialState::default(), list_max(&f.social));
        let last = end.social.rows.iter().rposition(|r| r.header.is_none()).unwrap();
        assert_eq!(end.social.rows[last].name, "Friend 29");
        assert!(items(&end).iter().any(|i| i.look == Look::SocialRow(last) && i.action == Action::SocialPick(end.social.rows[last].key)));
        // Laser-sized.
        assert!(laid.iter().filter(|i| matches!(i.look, Look::SocialButton(_) | Look::SocialSend | Look::SocialMic | Look::SocialField | Look::SocialFind)).all(|i| i.rect.height() >= 44.0));
    }

    /// Round 5 (Enzo: "sort the list of friends by online / on website / offline, like on the desktop window"): the overlay's list is the
    /// window's friends column's own rows, its sections and its order (`pages::launcher::list::rows`), nothing folded; talking with someone
    /// lately no longer lifts them out of their section (his picture had an offline friend between two on the website).
    #[test]
    fn the_list_is_the_window_s_sections_in_its_order() {
        let mut s = crowd(9, 3, 3);
        let mut social = (*s.social).clone();
        let offline = s.launcher.friends[8].id.clone();
        social.recent = vec![(offline, 10)];
        s.social.set(social);
        let f = of(&s, &SocialState::default());
        let column: Vec<String> = crate::pages::launcher::list::rows(&s.launcher, "", &HashSet::new())
            .into_iter()
            .map(|r| match r {
                crate::pages::launcher::list::Row::Header { section, name, .. } => format!("# {}", section_words(section, &name)),
                crate::pages::launcher::list::Row::Person { friend, .. } => s.launcher.friends[friend].name.clone(),
                _ => String::new(),
            })
            .collect();
        let shown = names(&f);
        assert_eq!(shown[0], "N4N0");
        assert_eq!(shown[1..].to_vec(), column, "the window's rows, in its order");
        assert_eq!(shown.iter().filter(|n| n.starts_with("# ")).cloned().collect::<Vec<_>>(), vec!["# In game", "# On the website", "# Offline"]);
        let website = shown.iter().position(|n| n == "# On the website").unwrap();
        let off = shown.iter().position(|n| n == "# Offline").unwrap();
        assert!(shown[website + 1..off].iter().all(|n| ["Sample 0003", "Sample 0004", "Sample 0005"].contains(&n.as_str())), "nobody offline among the website's: {shown:?}");
        assert_eq!(shown.last().unwrap(), "Sample 0008", "talked with lately, still offline, still in its place");
        // Headers are not pressed; the people are, by their key; the rows say where each is.
        let laid = items(&f);
        assert!(laid.iter().all(|i| !matches!(i.look, Look::SocialRow(n) if f.social.rows[n].header.is_some())));
        let web = &f.social.rows[website + 1];
        assert_eq!(web.line, "On the website");
        assert!(web.dot.is_some() && f.social.rows[off + 1].dot.is_none() && f.social.rows[off + 1].line == "Offline");
    }

    /// The search (round 5): over every friend the list holds, however far down (the window's search: name, status, world, note), the
    /// sections kept, N4N0 and the room out of the way; nobody found says so; a friend found far down opens, the head says who.
    #[test]
    fn the_search_finds_every_friend_and_says_when_nobody() {
        let s = crowd(3000, 200, 300);
        let state = SocialState { search: "  SAMPLE 2999 ".into(), ..Default::default() };
        let f = of(&s, &state);
        assert_eq!(names(&f), vec!["# Offline".to_string(), "Sample 2999".into()], "found at the very end of a long list, in its section");
        assert_eq!(f.social.foot, ListFoot::None);
        let laid = items(&f);
        assert!(laid.iter().any(|i| i.action == Action::SocialFind && i.look == Look::SocialFind));
        let clear = laid.iter().find(|i| i.action == Action::SocialFindClear).expect("a search to clear");
        assert!(find_rect().contains_rect(clear.rect), "inside the field");
        assert_eq!(hit(&laid, clear.rect.center()).map(|n| laid[n].action), Some(Action::SocialFindClear), "a press there clears");
        let key = f.social.rows[1].key;
        assert_eq!(first_found(&s, &state.search), Some(key), "Enter opens them");
        let open = of(&s, &SocialState { open: key, ..state.clone() });
        assert_eq!(open.social.head.0, "Sample 2999");
        assert!(open.social.friend && open.social.rows[1].lit);
        // By the world they are in, as the window finds them.
        let world = of(&s, &SocialState { search: "sample world 3".into(), ..Default::default() });
        assert!(world.social.rows.iter().filter(|r| r.header.is_none()).count() >= 20 && world.social.rows[0].header.is_some());
        // Nobody: no row, and the foot says what was looked for.
        let none = of(&s, &SocialState { search: "zz top".into(), ..Default::default() });
        assert!(none.social.rows.is_empty());
        assert_eq!(none.social.foot, ListFoot::Nobody);
        assert!(!items(&none).iter().any(|i| matches!(i.look, Look::SocialRow(_))));
        // Nothing typed: no clear button, N4N0 first again.
        let back = of(&s, &SocialState::default());
        assert!(!items(&back).iter().any(|i| i.action == Action::SocialFindClear));
        assert_eq!(back.social.rows[0].key, SocialKey::N4n0);
    }

    /// The whole list scrolls (round 5: "an infinite scroll so we can go through the whole friend list"): one list, its height the whole
    /// list's, and a turn hands the painter only the rows near the view, with no hole wherever it is scrolled; faces are asked for those
    /// rows only.
    #[test]
    fn a_long_list_hands_only_the_rows_near_the_view() {
        let s = crowd(5000, 400, 600);
        let state = SocialState::default();
        let f = of(&s, &state);
        let view = LIST_BOTTOM - PEOPLE_TOP;
        assert!(list_max(&f.social) > 5000.0 * (ROW_H + ROW_GAP) - view, "the whole list scrolls: {}", list_max(&f.social));
        let mut at_scroll = 0.0;
        while at_scroll <= list_max(&f.social) {
            let g = at(&s, &state, at_scroll);
            let rows = &g.social.rows;
            assert!(rows.len() < 60, "only near the view: {} at {at_scroll}", rows.len());
            let first = rows.first().unwrap();
            let last = rows.last().unwrap();
            assert!(first.top <= at_scroll && last.top + ROW_H >= (at_scroll + view).min(g.social.list_end - SECTION_H), "the view covered at {at_scroll}: {}..{}", first.top, last.top);
            assert!(rows.windows(2).all(|w| w[0].top < w[1].top), "in order");
            let wanted = faces_wanted(&g.social, true, false, false);
            assert!(wanted.len() <= rows.len() && !wanted.is_empty(), "faces near the view only: {}", wanted.len());
            at_scroll += 7919.0;
        }
        // At its end: the last friend, then nothing more to read.
        let end = at(&s, &state, list_max(&f.social));
        assert_eq!(end.social.rows.last().unwrap().name, "Sample 4999");
        assert!(items(&end).iter().any(|i| i.action == Action::SocialPick(end.social.rows.last().unwrap().key)));
        // A turn scrolled a little within its step hands the same rows (nothing changes for the painter).
        assert_eq!(at(&s, &state, 1030.0).social.rows, at(&s, &state, 1100.0).social.rows);
    }

    /// While VRChat's friends are still being read, the list's foot says so (more come), under what is known.
    #[test]
    fn friends_still_read_show_at_the_foot() {
        let mut s = crowd(40, 10, 0);
        let mut l = (*s.launcher).clone();
        l.loading = true;
        s.launcher.set(l);
        let f = of(&s, &SocialState::default());
        assert_eq!(f.social.foot, ListFoot::Reading);
        assert!(f.social.list_h >= f.social.list_end + FOOT_H);
        let out = of(&snap(0, 0), &SocialState::default());
        assert_eq!(out.social.foot, ListFoot::Empty);
        let mut signed_out = snap(0, 0);
        let mut l = (*signed_out.launcher).clone();
        l.source = Source::Nothing;
        signed_out.launcher.set(l);
        assert_eq!(of(&signed_out, &SocialState::default()).social.foot, ListFoot::SignedOut);
    }

    /// Typing in the search: in a headset the page's keys come up (over a room's page too) and type it as it is; the composer's field is
    /// not the one lit; on the desktop no keys show.
    #[test]
    fn the_search_types_with_the_page_s_keys_in_a_headset() {
        let s = crowd(20, 5, 5);
        let state = SocialState { typing: true, finding: true, search: "sam".into(), ..Default::default() };
        let headset = Facts { social: facts(&s, &state, 0, false, KeyboardLayout::Qwerty, true, 0.0), ..of(&s, &state) };
        assert!(headset.social.finding && headset.social.keys);
        let laid = items(&headset);
        assert!(laid.iter().filter(|i| matches!(i.action, Action::SocialType(_))).count() >= 40);
        let room = Facts { social: facts(&s, &SocialState { open: SocialKey::Room, ..state.clone() }, 0, false, KeyboardLayout::Qwerty, true, 0.0), ..headset.clone() };
        assert!(items(&room).iter().any(|i| matches!(i.action, Action::SocialType(_))), "keys over a room's page");
        let desktop = of(&s, &state);
        assert!(desktop.social.finding && !desktop.social.keys);
        assert!(!items(&desktop).iter().any(|i| matches!(i.action, Action::SocialType(_))));
        // Writing a message: the search is not what takes the keys.
        let writing = of(&s, &SocialState { typing: true, ..Default::default() });
        assert!(!writing.social.finding);
    }

    /// The two lists keep their own places: the conversation's scroll is the sheet's only while the pointer is over it.
    #[test]
    fn the_conversation_scrolls_apart_from_the_people() {
        let mut s = snap(3, 3);
        let id = s.launcher.friends[1].id.clone();
        let mut social = (*s.social).clone();
        social.threads.insert(id.clone(), (0..30).map(|n| orbiters_core::social::Entry { id: format!("not_{n}"), at: n, way: if n % 2 == 0 { Way::In } else { Way::Out }, kind: Kind::Boop { emoji: None } }).collect());
        s.social.set(social);
        let key = SocialKey::Person(share_sheet::person_key(&id));
        let state = SocialState { open: key, ..Default::default() };
        let f = of(&s, &state);
        assert!(talk_max(&f) > 0.0, "thirty boops do not fit");
        assert_eq!(talk_offset(&f), talk_max(&f), "it opens on the newest");
        assert_eq!(list_offset(&Facts { gallery_scroll: 120.0, ..f.clone() }), 120.0, "the sheet's scroll is the people's");
        let talking = of(&s, &SocialState { scroll_on: SocialList::Talk, list_scroll: 40.0, ..state.clone() });
        assert_eq!(list_offset(&Facts { gallery_scroll: 7.0, ..talking.clone() }), 0.0, "the people's own place, clamped to what scrolls");
        assert_eq!(talk_offset(&Facts { gallery_scroll: 7.0, ..talking }), 7.0);
        assert_eq!(list_at(pos2(100.0, 300.0)), SocialList::People);
        assert_eq!(list_at(pos2(700.0, 300.0)), SocialList::Talk);
    }

    #[test]
    fn a_friend_s_head_says_what_can_go_now_and_the_composer_sits_at_the_foot() {
        let mut s = snap(3, 3);
        let id = s.launcher.friends[1].id.clone();
        let key = SocialKey::Person(share_sheet::person_key(&id));
        let f = of(&s, &SocialState { open: key, ..Default::default() });
        assert_eq!(f.social.head.0, "Friend 01");
        assert!(f.social.can_boop && f.social.can_request && !f.social.can_invite, "no instance: no invite");
        let laid = items(&f);
        assert!(laid.iter().any(|i| i.action == Action::SocialBoop));
        assert!(!laid.iter().any(|i| i.action == Action::SocialInvite), "greyed, not pressable");
        let field = laid.iter().find(|i| i.look == Look::SocialField).expect("the field");
        assert!(field.rect.top() > 480.0, "at the foot");
        assert!(laid.iter().all(|i| i.look != Look::SocialSend || i.action == Action::Idle), "nothing typed: Send waits");
        let typed = of(&s, &SocialState { open: key, draft: "See you there".into(), typing: true, ..Default::default() });
        assert!(items(&typed).iter().any(|i| i.action == Action::SocialSend));
        // No separate Write page: the field is Write, and in a headset the keys come on the same page.
        let headset = Facts { social: facts(&s, &SocialState { open: key, typing: true, ..Default::default() }, 0, false, KeyboardLayout::Qwerty, true, 0.0), ..f.clone() };
        let keys: Vec<Item> = items(&headset).into_iter().filter(|i| matches!(i.action, Action::SocialType(_))).collect();
        assert!(keys.len() >= 40, "every letter: {}", keys.len());
        assert!(keys.iter().all(|k| k.rect.left() >= PANE_X - 0.1 && k.rect.bottom() <= BAR_TOP && k.rect.height() >= 44.0));
        // Signed out of VRChat: nothing goes.
        let mut l = (*s.launcher).clone();
        l.source = Source::Nothing;
        s.launcher.set(l);
        let f = of(&s, &SocialState { open: key, ..Default::default() });
        assert!(!f.social.can_boop && !f.social.can_write);
        assert!(!f.social.tile.signed_in);
    }

    #[test]
    fn unchanged_social_turns_do_not_allocate_for_each_online_friend() {
        let small = crowd(1000, 20, 0);
        let large = crowd(1000, 1000, 0);
        let allocations = |s: &Snapshot| {
            let state = SocialState::default();
            let first = of(s, &state);
            let mut next = None;
            let made = crate::test_alloc::count(|| next = Some(of(s, &state)));
            assert_eq!(next.unwrap().social, first.social);
            made
        };
        let (few, many) = (allocations(&small), allocations(&large));
        // Both views have enough online friends to fill the wing, tile and visible list.
        assert!(many <= few + 32, "unchanged page allocated {few} times with 20 online and {many} with 1000");
    }

    #[test]
    fn the_same_wing_tracks_room_recents_sign_in_and_service_changes() {
        use orbiters_core::service_accounts;
        let mut s = snap(20, 15);
        let state = SocialState::default();
        let id = |i: usize| format!("usr_00000000-0000-4000-8000-{i:012}");
        let ids = |s: &Snapshot| of(s, &state).social.wing.iter().skip(1).map(|(_, _, face)| face.1.clone()).collect::<Vec<_>>();
        let first = ids(&s);
        assert_eq!(first, (0..6).map(id).collect::<Vec<_>>());
        s.social.recent = vec![(id(18), 3), (id(9), 2), (id(9), 1)];
        assert_eq!(ids(&s), [18, 9, 0, 1, 2, 3].map(id));
        s.vrchat.running = true;
        s.vrchat.world.in_world = true;
        s.vrchat.world.players.insert(id(8), "Here".into());
        assert_eq!(ids(&s), [8, 18, 9, 0, 1, 2].map(id));
        let tile = of(&s, &state).social.tile;
        assert_eq!(tile.faces.iter().map(|(_, _, face)| face.1.clone()).collect::<Vec<_>>(), [8, 9, 0, 1, 2, 3, 4, 5].map(id));
        s.vrchat.running = false;
        assert_eq!(ids(&s), [18, 9, 0, 1, 2, 3].map(id));
        service_accounts::set([(id(0), "Service".to_string())].into_iter().collect());
        assert_eq!(ids(&s), [18, 9, 1, 2, 3, 4].map(id));
        assert_eq!(of(&s, &state).social.tile.online, 14);
        service_accounts::reset();
        assert_eq!(ids(&s), [18, 9, 0, 1, 2, 3].map(id));
        s.launcher.source = Source::default();
        assert!(!of(&s, &state).social.tile.signed_in);
        s.launcher.friends.clear();
        assert!(ids(&s).is_empty());
    }

    #[test]
    fn only_a_visible_location_links_to_its_world_and_a_move_cancels_the_press() {
        let mut s = snap(3, 2);
        let key = share_sheet::person_key(&s.launcher.friends[0].id);
        let state = SocialState { open: SocialKey::Person(key), ..Default::default() };
        let facts = Facts { talk_worlds: true, ..of(&s, &state) };
        let buttons = items(&facts);
        let links: Vec<_> = buttons.iter().filter(|i| i.look == Look::SocialWorld).collect();
        assert_eq!(links.len(), 1, "only the chat header world link is clickable; friend list rows stay clean row targets");
        for item in links {
            let Action::SocialWorld(person, world) = item.action else { panic!() };
            assert_eq!(world_of(&s, &state, person, world).unwrap().world_id, "wrld_0");
            assert!(item.rect.left() >= PANE_X, "clickable world link lives in the right chat header pane");
            assert_eq!(buttons[super::super::hit(&buttons, item.rect.center()).unwrap()].action, item.action);
        }
        let world = world_key(&s.launcher.friends[0]).unwrap();
        s.launcher.friends[0].whereabouts = Whereabouts::Private;
        assert!(world_of(&s, &state, key, world).is_none());
        assert!(!items(&Facts { talk_worlds: true, ..of(&s, &state) }).iter().any(|i| i.look == Look::SocialWorld));
    }

    #[test]
    fn activity_reuses_the_roster_and_tracks_recent_changes() {
        let mut s = snap(100, 8);
        let id = s.launcher.friends[99].id.clone();
        let key = share_sheet::person_key(&id);
        let state = SocialState { open: SocialKey::Person(key), heatmap_expanded: true, ..Default::default() };
        let initial = of(&s, &state);
        assert_eq!(state.listing.person(&s, key), Some(id.clone()));
        let first = state.listing.preview.locked().as_ref().unwrap().wing.as_ptr();
        s.social.heatmap_overlay = Some(orbiters_core::presence_history::sample_heatmap(&id, state.heatmap_period, 1_800_000_000));
        let next = of(&s, &state);
        assert!(next.social.heatmap.is_some());
        assert_eq!(initial.social.wing, next.social.wing);
        assert_eq!(first, state.listing.preview.locked().as_ref().unwrap().wing.as_ptr());
        s.social.recent.push((id.clone(), 1));
        assert_eq!(of(&s, &state).social.wing[1].0, SocialKey::Person(key));
        s.launcher.friends.pop();
        assert_eq!(state.listing.person(&s, key), None);
    }

    #[test]
    fn only_the_social_sheet_builds_the_conversation_but_the_faces_stay_live() {
        let mut s = snap(12, 9);
        let mut panels = super::super::super::Panels::new(Arc::new(crate::screenshot::Still), 2.0, false);
        panels.social.draft = "still here".to_string();
        for desktop in [false, true] {
            panels.facts.desktop = desktop;
            panels.facts.sheet = Some(Sheet::Social);
            let opened = panels.facts_of(&s).social;
            assert!(!opened.rows.is_empty());
            assert_eq!(opened.draft, "still here");
            for other in [None, Some(Sheet::Settings), Some(Sheet::All)] {
                panels.facts.sheet = other;
                let visible = panels.facts_of(&s).social;
                assert_eq!(visible.wing, opened.wing);
                assert_eq!(visible.tile, opened.tile);
                assert!(visible.rows.is_empty() && visible.draft.is_empty());
            }
            s.launcher.boops.push(orbiters_core::launcher::Boop {
                id: "not_1".into(), from_id: "usr_00000000-0000-4000-8000-000000000003".into(),
                from_name: "Friend 03".into(), from_icon: String::new(), emoji: None, received_at: 20,
            });
            assert!(panels.facts_of(&s).social.tile.unread.is_some());
            let preview = |now| facts(&s, &panels.social, now, desktop, KeyboardLayout::Qwerty, true, 0.0).tile;
            assert_ne!(preview(21).unread, preview(5000).unread);
            s.launcher.boops.clear();
            assert_eq!(panels.facts_of(&s).social.tile, opened.tile);
        }
    }

    #[test]
    fn the_quick_menu_row_has_n4n0_faces_one_slim_field_and_the_microphone_inside_it() {
        let s = snap(10, 10);
        let f = of(&s, &SocialState::default());
        assert_eq!(f.social.wing[0].0, SocialKey::N4n0);
        let laid = wing_items(162.0, 66.0, &f);
        let faces = laid.iter().filter(|i| matches!(i.look, Look::WingSocialFace(_))).count();
        assert!(faces >= 4, "N4N0 and three friends at least: {faces}");
        let field = laid.iter().find(|i| i.look == Look::WingSocialField).unwrap().rect;
        let mic = laid.iter().find(|i| i.look == Look::WingSocialMic).unwrap().rect;
        assert!(field.contains_rect(mic.shrink(1.0)) || (mic.left() >= field.left() && mic.right() <= field.right() + 0.5 && mic.top() >= field.top()), "the microphone is inside the field");
        assert!(field.height() < 34.0, "slim: {}", field.height());
        assert!(laid.iter().all(|i| i.rect.right() <= 162.0 + 0.1 && i.rect.bottom() <= 66.0 + 0.1));
        assert_eq!(hit(&laid, mic.center()).map(|n| laid[n].action), Some(Action::Talk), "a press on it is the microphone's");
    }

    /// All tools' tile is live: how many are online and joinable, their faces opening their conversations, the newest boop first.
    #[test]
    fn the_social_tile_shows_who_is_online_and_what_waits() {
        let mut s = snap(12, 5);
        let f = of(&s, &SocialState::default());
        assert_eq!((f.social.tile.online, f.social.tile.joinable), (5, 3));
        let laid = tile_items(r(0.0, 0.0, 380.0, 176.0), &f);
        assert!(matches!(laid[0].look, Look::SocialLive));
        let faces: Vec<&Item> = laid.iter().filter(|i| matches!(i.look, Look::SocialLiveFace(_))).collect();
        assert_eq!(faces.len(), 5);
        assert!(faces.iter().all(|i| matches!(i.action, Action::SocialOpen(SocialKey::Person(_))) && i.rect.height() >= 44.0));
        let mut l = (*s.launcher).clone();
        l.boops.push(orbiters_core::launcher::Boop { id: "not_1".into(), from_id: l.friends[3].id.clone(), from_name: "Friend 03".into(), from_icon: String::new(), emoji: None, received_at: 0 });
        s.launcher.set(l);
        let f = of(&s, &SocialState::default());
        let (words, key) = f.social.tile.unread.clone().expect("the boop");
        assert!(words.contains("Friend 03"));
        assert_eq!(tile_items(r(0.0, 0.0, 380.0, 176.0), &f)[0].action, Action::SocialOpen(key), "the tile opens on them");
        // Nobody online: no face, and it says so.
        let f = of(&snap(4, 0), &SocialState::default());
        assert!(f.social.tile.faces.is_empty() && f.social.tile.signed_in);
    }

    /// Round 2: a friend's message pressed offers Copy and, where Orbiters takes reports and it is theirs, Report…; the report shows the
    /// window's reasons and sends what was confirmed (`message_actions::confirmed`); yours and an alert are never reported.
    #[test]
    fn a_message_pressed_is_copied_and_reported_only_where_it_can_be() {
        use crate::parts::social::{ReportKind, ReportState};
        let mut s = snap(3, 3);
        let id = s.launcher.friends[1].id.clone();
        let key = SocialKey::Person(share_sheet::person_key(&id));
        let mut social = (*s.social).clone();
        let entry = |n: usize, way: Way, kind: Kind| orbiters_core::social::Entry { id: format!("not_{n}"), at: n as i64, way, kind };
        social.threads.insert(
            id.clone(),
            vec![
                entry(0, Way::In, Kind::Request { message: "Can I join?".into(), photo: None }),
                entry(1, Way::Out, Kind::Invite { world: "W".into(), location: String::new(), message: "Sure".into(), photo: None }),
                entry(2, Way::In, Kind::Alert { text: "Online".into() }),
            ],
        );
        s.social.set(social.clone());
        let at = |s: &Snapshot, sel| of(s, &SocialState { open: key, selected: Some(sel), ..Default::default() });
        // Reports not open: Copy only.
        let f = at(&s, SocialSel::Line(0));
        assert!(f.social.selected.is_some() && !f.social.can_report);
        assert!(items(&f).iter().any(|i| i.action == Action::SocialCopy) && !items(&f).iter().any(|i| i.action == Action::SocialReport));
        social.reports_open = Some(true);
        s.social.set(social.clone());
        let f = at(&s, SocialSel::Line(0));
        assert!(f.social.can_report, "theirs, reports open");
        assert!(items(&f).iter().any(|i| i.action == Action::SocialReport));
        assert!(!at(&s, SocialSel::Line(1)).social.can_report, "yours: copied, never reported");
        assert!(at(&s, SocialSel::Line(2)).social.selected.is_none(), "an alert is no message");
        let m = message_of(&s, key, SocialSel::Line(0)).unwrap();
        assert_eq!((m.kind, m.key.as_str(), m.text.as_str(), m.around.len()), (ReportKind::Request, "not_0", "Can I join?", 1));
        // The report: the window's reasons, Send only with one picked, Include only with messages around.
        let f = of(&s, &SocialState { open: key, selected: Some(SocialSel::Line(0)), report: Some((None, false)), ..Default::default() });
        let view = f.social.report.clone().expect("the report");
        assert_eq!(view.reasons, crate::parts::social::reasons(ReportKind::Request));
        assert!(view.vrchat);
        let laid = items(&f);
        assert!(laid.iter().any(|i| i.look == Look::SocialReportButton(true) && i.action == Action::Idle), "no reason yet");
        assert!(laid.iter().any(|i| i.action == Action::SocialInclude));
        assert!(!laid.iter().any(|i| i.look == Look::SocialField), "the report takes the composer's place");
        let f = of(&s, &SocialState { open: key, selected: Some(SocialSel::Line(0)), report: Some((Some(1), true)), ..Default::default() });
        assert!(items(&f).iter().any(|i| i.action == Action::SocialReportSend));
        let sent = crate::parts::social::confirmed(&m, view.reasons[1].0, "", true);
        assert_eq!((sent.reason.as_str(), sent.context.len()), (view.reasons[1].0, 1));
        // Reported: said under the bubble, and not offered again.
        social.reports.insert("not_0".into(), ReportState::Sent);
        s.social.set(social);
        let f = at(&s, SocialSel::Line(0));
        assert!(!f.social.can_report);
        assert_eq!(f.social.lines[0].ack.as_ref().map(|a| a.1), Some(false));
    }

    /// An answer of N4N0's is reported as feedback on the assistant; the person's own line is copied only.
    #[test]
    fn n4n0_s_answers_are_reported_as_feedback() {
        use orbiters_n4n0::status::{N4n0Line, N4n0Who};
        let mut s = snap(1, 1);
        let line = |who, text: &str, at_ms| N4n0Line { who, text: text.into(), at_ms, streaming: false, refs: Vec::new() };
        s.n4n0.lines.set(vec![line(N4n0Who::You, "who's online?", 1000), line(N4n0Who::N4n0, "Friend 00 is.", 2000)]);
        let mut social = (*s.social).clone();
        social.reports_open = Some(true);
        s.social.set(social);
        let m = message_of(&s, SocialKey::N4n0, SocialSel::Answer(1)).unwrap();
        assert_eq!((m.kind, m.key.as_str(), m.own), (crate::parts::social::ReportKind::Answer, "answer-2000", false));
        assert!(of(&s, &SocialState { selected: Some(SocialSel::Answer(1)), ..Default::default() }).social.can_report);
        assert!(!of(&s, &SocialState { selected: Some(SocialSel::Answer(0)), ..Default::default() }).social.can_report);
        assert!(!of(&s, &SocialState { selected: Some(SocialSel::Answer(0)), report: Some((None, false)), ..Default::default() }).social.report.is_some());
    }

    /// A picture goes with VRChat Plus only: the button is offered to a friend's conversation, and lit for a Plus account.
    #[test]
    fn a_picture_needs_vrchat_plus() {
        let mut s = snap(2, 2);
        let key = SocialKey::Person(share_sheet::person_key(&s.launcher.friends[0].id));
        let f = of(&s, &SocialState { open: key, ..Default::default() });
        assert!(!f.social.can_attach);
        assert!(items(&f).iter().any(|i| i.look == Look::SocialAttach && i.action == Action::SocialAttach), "pressed, it says why");
        let mut l = (*s.launcher).clone();
        let mut me = Friend { id: ME.into(), name: "Me".into(), ..Default::default() };
        me.look.supporter = true;
        l.me = Some(me);
        s.launcher.set(l);
        assert!(of(&s, &SocialState { open: key, ..Default::default() }).social.can_attach);
        // With one joined, Send goes with no words.
        let f = of(&s, &SocialState { open: key, attached: Some(("C:/x.png".into(), "x".into())), ..Default::default() });
        assert!(items(&f).iter().any(|i| i.action == Action::SocialSend));
    }

    #[test]
    fn a_capital_starts_the_message_and_each_sentence() {
        assert_eq!(typed("", 's'), "S");
        assert_eq!(typed("See you", ' '), " ");
        assert_eq!(typed("See you ", 't'), "t");
        assert_eq!(typed("Done. ", 'n'), "N");
        assert_eq!(typed("Done.", 'n'), "n", "no space yet: a decimal or an address");
    }

    #[test]
    fn a_sentence_starts_where_the_caret_is() {
        let end = FieldCursor::default();
        assert!(starts_a_sentence("", end) && starts_a_sentence("Done. ", end) && starts_a_sentence("Really?  ", end));
        assert!(!starts_a_sentence("See you ", end) && !starts_a_sentence("Se", end));
        assert!(!starts_a_sentence("Done.", end), "no space yet: a decimal or an address");
        // Where the caret is, not where the text ends.
        let mut moved = FieldCursor::default();
        let mut text = "Hi".to_string();
        for _ in 0..2 {
            let _ = moved.apply(&mut text, 64, false, &orbiters_n4n0_core::menu::KeyInput::Left, || None, |_| {});
        }
        assert!(starts_a_sentence(&text, moved));
    }

    /// Batch 1332: why the list with "has N4N0" is empty was cut after three lines in German. (A line keeps a third of its width free at most.)
    #[test]
    fn why_the_list_is_empty_is_whole_in_every_language() {
        let room = (LIST_W - 16.0) * 0.66 * FOOT_ROWS as f32;
        for language in orbiters_i18n::Language::ALL {
            orbiters_i18n::in_language(language, || {
                for words in [crate::with_n4n0::LIST_CODES_OFF, crate::with_n4n0::LIST_UNVERIFIED, crate::with_n4n0::LIST_NONE_VERIFIED] {
                    let wide = super::super::measure(tr(words), &look::font(14.5, weight::MEDIUM));
                    assert!(wide <= room, "{language:?}: {wide:.0} of {room:.0}: {}", tr(words));
                }
            });
        }
    }

    /// Batch 1331: it was cut with "…" in the band, in every language but one: a sentence short enough for its one line.
    #[test]
    fn why_a_call_is_closed_is_whole_on_its_line_in_every_language() {
        let room = Zone::SheetHint.units().width() - 28.0;
        for language in orbiters_i18n::Language::ALL {
            orbiters_i18n::in_language(language, || {
                let said = format!("{}: {}", tr("Call"), tr(crate::with_n4n0::NO_CALL));
                let wide = super::super::measure(&said, &look::font(13.5, weight::MEDIUM));
                assert!(wide <= room, "{language:?}: {wide:.0} of {room:.0}: {said}");
            });
        }
    }

    /// Enzo, 2026-12-04: "The call button should be grayed out when the user doesn't have Orbiters N4N0 and logged in on it".
    /// Orbiters' calls answer says who can be called; Call is greyed out in its place (nothing in the head moves), says why
    /// when pointed at, and is as it was while that answer has not come (or calls are not linked here). A friend Orbiters
    /// messages reach runs N4N0 signed in: never greyed out.
    #[test]
    fn call_is_greyed_out_in_place_for_a_friend_orbiters_cannot_ring_and_only_then() {
        use crate::state::{CallContact, CallLink, CallsStatus};
        let base = snap(3, 3);
        let id = base.launcher.friends[1].id.clone();
        let key = SocialKey::Person(share_sheet::person_key(&id));
        let state = SocialState { open: key, ..Default::default() };
        let with = |link: CallLink, known: bool, names: &[&str]| {
            let mut s = base.clone();
            let contacts = names.iter().enumerate().map(|(i, n)| CallContact { id: format!("c_{i}"), name: n.to_string() }).collect();
            s.n4n0.calls.set(CallsStatus { link, contacts, contacts_known: known, ..Default::default() });
            s
        };
        let linked = || CallLink::Linked { account: ME.into() };
        let shown = |s: &Snapshot| Facts { can_call: true, ..of(s, &state) };
        let call = |f: &Facts| items(f).into_iter().find(|i| i.look == Look::SocialButton(SocialButton::Call)).expect("Call stays in the head");
        // Not known: calls not linked here, or Orbiters not asked yet: as it always was.
        for s in [with(CallLink::SignedOut, false, &[]), with(linked(), false, &[])] {
            let f = shown(&s);
            assert_eq!(f.social.call_no, None);
            assert_eq!(call(&f).action, Action::Page(Target::Call));
        }
        let unknown = call(&shown(&with(linked(), false, &[]))).rect;
        // On Orbiters' list (named as VRChat shows them): as it always was.
        let yes = shown(&with(linked(), true, &["Pixel Fox", "friend 01"]));
        assert_eq!(yes.social.call_no, None);
        // Not on it, or nobody: greyed out, in the same place, and why.
        for names in [&["Pixel Fox"][..], &[]] {
            let f = shown(&with(linked(), true, names));
            assert_eq!(f.social.call_no.as_deref(), Some("Both of you need N4N0 open and a linked VRChat account."));
            let button = call(&f);
            assert_eq!(button.rect, unknown, "nothing in the head moves");
            assert_eq!(super::super::caption(button.action, &f), Some(("Call".to_string(), "Both of you need N4N0 open and a linked VRChat account.".to_string())));
        }
        // Outside the Social sheet, Call (All tools) says what it always said.
        let elsewhere = Facts { sheet: Some(Sheet::All), ..shown(&with(linked(), true, &[])) };
        assert_eq!(super::super::caption(Action::Page(Target::Call), &elsewhere).map(|c| c.1), Some(tr("Talk with a friend, wherever they are in VRChat.").to_string()));
        // Orbiters messages reach them: they run N4N0 signed in, so Call is not greyed out for them (a renamed friend).
        let mut s = with(linked(), true, &["Pixel Fox"]);
        let mut social = (*s.social).clone();
        social.orbiters.open = true;
        social.orbiters.reachable.insert(id.clone());
        s.social.set(social);
        assert_eq!(shown(&s).social.call_no, None);
    }

    /// Batch 1205: a service account (Orbiters' own, built in) is never offered Call, whatever Orbiters' calls answer, and
    /// is not among the faces and counts of friends online.
    #[test]
    fn a_service_account_is_never_offered_a_call() {
        orbiters_core::service_accounts::reset();
        let mut s = snap(3, 3);
        let bot = orbiters_core::service_accounts::BUILT_IN[0].0.to_string();
        let mut l = (*s.launcher).clone();
        l.friends[1].id = bot.clone();
        orbiters_core::launcher_feed::regroup(&mut l, &[]);
        s.launcher.set(l);
        let state = SocialState { open: SocialKey::Person(share_sheet::person_key(&bot)), ..Default::default() };
        let f = Facts { can_call: true, ..of(&s, &state) };
        assert_eq!(f.social.call_no.as_deref(), Some("Friend 01 is a service account: it cannot be called"));
        assert!(!f.social.orbiters, "no Orbiters messages either");
        assert!(!people(&s).contains(&bot), "not among the friends online");
    }

    #[test]
    fn a_friend_has_a_compressed_heatmap_strip_that_expands_in_place() {
        let mut s = snap(3, 2);
        let id = s.launcher.friends[0].id.clone();
        let key = SocialKey::Person(share_sheet::person_key(&id));
        let now = 1_795_000_000;
        let sample = orbiters_core::presence_history::sample_heatmap(&id, orbiters_core::presence_history::Period::Days90, now);
        {
            let mut social = (*s.social).clone();
            social.heatmap_overlay = Some(sample);
            s.social.set(social);
        }
        // Collapsed: compressed strip in the head's row (batch 1213), laser-sized, no period pills yet.
        let collapsed = of(&s, &SocialState { open: key, ..Default::default() });
        let laid = items(&collapsed);
        let strip = laid.iter().find(|i| i.look == Look::SocialHeatmapStrip).expect("compressed heatmap strip in the head");
        assert_eq!(strip.action, Action::SocialHeatmapToggle);
        assert!(strip.rect.top() >= HEAD_TOP && strip.rect.bottom() <= HEAD_TOP + HEAD_H && strip.rect.height() >= 44.0);
        assert!(!laid.iter().any(|i| matches!(i.look, Look::SocialHeatmapPeriod(_))));

        // Expanded: in-place single scroll with collapse button, all 6 period pills, and cell hover hit-testing.
        let expanded = Facts {
            gallery_scroll: 0.0,
            ..of(
                &s,
                &SocialState {
                    open: key,
                    heatmap_expanded: true,
                    scroll_on: SocialList::Talk,
                    ..Default::default()
                },
            )
        };
        assert!(talk_max(&expanded) > 0.0, "expanded heatmap scrolls in the single right-pane scroll");
        let exp_items = items(&expanded);
        assert!(!exp_items.iter().any(|i| i.look == Look::SocialHeatmapStrip));
        assert!(exp_items.iter().any(|i| i.look == Look::SocialHeatmapCollapse && i.action == Action::SocialHeatmapToggle && i.rect.height() >= 44.0));
        let periods: Vec<_> = exp_items.iter().filter(|i| matches!(i.look, Look::SocialHeatmapPeriod(_))).collect();
        assert_eq!(periods.len(), 6, "all 6 period buttons present");
        assert!(periods.iter().all(|i| i.rect.height() >= 44.0), "laser-sized period buttons");

        // Cell hit-testing hits friend grid cell at top scroll and overlap grid cell when scrolled down.
        let geom = expanded_geom(&expanded.social, 0.0);
        for (_, prect) in geom.periods {
            assert!(geom.period_track.contains_rect(prect), "each period segment sits inside the single segmented track");
        }
        let friend_probe = pos2(geom.friend_grid.left() + OV_HM_LABEL_W + 6.0, geom.friend_grid.top() + 6.0);
        assert_eq!(heatmap_cell_at(&expanded, friend_probe), Some((false, 0, 0)));

        let scrolled = Facts { gallery_scroll: 260.0, ..expanded };
        let geom_s = expanded_geom(&scrolled.social, 260.0);
        let ov_rect = geom_s.overlap_grid.expect("overlap grid present");
        let ov_probe = pos2(ov_rect.left() + OV_HM_LABEL_W + 6.0, ov_rect.top() + 6.0);
        assert_eq!(heatmap_cell_at(&scrolled, ov_probe), Some((true, 0, 0)));

        // N4N0 conversation never shows the friend heatmap strip.
        let n4n0 = of(&s, &SocialState::default());
        assert!(!items(&n4n0).iter().any(|i| matches!(i.look, Look::SocialHeatmapStrip | Look::SocialHeatmapCollapse)));
    }

    #[test]
    fn collapsed_conversation_fits_unclipped_below_strip_and_hover_readout_never_intersects_chart_or_scrollbar() {
        let mut s = snap(3, 2);
        let id = s.launcher.friends[0].id.clone();
        let key = SocialKey::Person(share_sheet::person_key(&id));
        let now = 1_795_000_000;
        let sample = orbiters_core::presence_history::sample_heatmap(&id, orbiters_core::presence_history::Period::Days90, now);
        {
            let mut social = (*s.social).clone();
            social.heatmap_overlay = Some(sample);
            // 5-line sample conversation (1 alert + 4 quoted invite/request messages).
            social.threads.insert(
                id.clone(),
                vec![
                    orbiters_core::social::Entry { id: "a".into(), at: now - 18000, way: Way::In, kind: Kind::Alert { text: "Nova is online".into() } },
                    orbiters_core::social::Entry { id: "b".into(), at: now - 14400, way: Way::Out, kind: Kind::Request { message: "Room for one more?".into(), photo: None } },
                    orbiters_core::social::Entry { id: "c".into(), at: now - 10800, way: Way::In, kind: Kind::Invite { world: "Rooftop Lounge".into(), location: String::new(), message: "Come, sunset in 5".into(), photo: None } },
                    orbiters_core::social::Entry { id: "d".into(), at: now - 2400, way: Way::In, kind: Kind::Request { message: "Can I join you?".into(), photo: None } },
                    orbiters_core::social::Entry { id: "e".into(), at: now - 300, way: Way::Out, kind: Kind::Invite { world: "Sample Plaza".into(), location: String::new(), message: "Sure, see you there!".into(), photo: None } },
                ],
            );
            s.social.set(social);
        }

        // 1. Collapsed strip: first and last lines sit completely inside talk_view below the strip.
        let collapsed = of(&s, &SocialState { open: key, ..Default::default() });
        let strip = head_strip(&collapsed).expect("the activity in the head").0;
        let view = talk_view(&collapsed.social);
        assert!(view.top() > strip.bottom(), "conversation viewport starts strictly below strip");
        let offset = talk_offset(&collapsed);
        let first_top = pane_top(&collapsed.social) + 4.0 - offset;
        let last_bottom = first_top + collapsed.social.lines.iter().map(line_height).sum::<f32>();
        assert!(first_top >= view.top(), "first line ({first_top}) must not clip under strip ({})", view.top());
        assert!(last_bottom <= view.bottom(), "last line ({last_bottom}) must not clip above composer ({})", view.bottom());

        // 2. Expanded: hover the last column (hour 23) on both grids; stationary readout under each grid never intersects chart or scrollbar.
        let expanded = Facts {
            gallery_scroll: 0.0,
            ..of(&s, &SocialState { open: key, heatmap_expanded: true, scroll_on: SocialList::Talk, ..Default::default() })
        };
        let (_, _, _, scrollbar_x) = scroll_span(&expanded);
        let geom = expanded_geom(&expanded.social, 0.0);
        let last_col_friend = pos2(geom.friend_grid.right() - 4.0, geom.friend_grid.center().y);
        assert_eq!(heatmap_cell_at(&expanded, last_col_friend).map(|(ov, _, h)| (ov, h)), Some((false, 23)));
        assert!(!geom.friend_readout.intersects(geom.friend_grid), "friend readout must not intersect friend grid");
        assert!(geom.friend_readout.top() > geom.friend_grid.bottom(), "friend readout/legend sits below friend grid");
        assert!(geom.friend_readout.right() <= TALK_R && geom.friend_readout.right() < scrollbar_x, "friend readout clears scrollbar");
        let ov_grid0 = geom.overlap_grid.expect("overlap grid at rest");
        assert!(ov_grid0.top() >= TALK_BOTTOM, "overlap grid ({}) must not slice across the bottom edge ({TALK_BOTTOM}) at scroll=0", ov_grid0.top());

        let scrolled = Facts { gallery_scroll: 260.0, ..expanded };
        let geom_s = expanded_geom(&scrolled.social, 260.0);
        let ov_grid = geom_s.overlap_grid.expect("overlap grid");
        let ov_readout = geom_s.overlap_readout.expect("overlap readout");
        let last_col_ov = pos2(ov_grid.right() - 4.0, ov_grid.center().y);
        assert_eq!(heatmap_cell_at(&scrolled, last_col_ov).map(|(ov, _, h)| (ov, h)), Some((true, 23)));
        assert!(!ov_readout.intersects(ov_grid), "overlap readout must not intersect overlap grid");
        assert!(ov_readout.top() > ov_grid.bottom(), "overlap readout/legend sits below overlap grid");
        assert!(ov_readout.right() <= TALK_R && ov_readout.right() < scrollbar_x, "overlap readout clears scrollbar");
    }

    #[test]
    fn attached_thumbnail_cover_uv_preserves_aspect_without_stretching() {
        let sq = Rect::from_min_size(pos2(0.0, 0.0), vec2(36.0, 36.0));
        let wide = cover_uv(sq, [1920, 1080]);
        assert!((wide.height() - 1.0).abs() < 1e-4 && (wide.width() - 1080.0 / 1920.0).abs() < 1e-4);
        assert!((wide.center().x - 0.5).abs() < 1e-4);
        let tall = cover_uv(sq, [1080, 1920]);
        assert!((tall.width() - 1.0).abs() < 1e-4 && (tall.height() - 1080.0 / 1920.0).abs() < 1e-4);
        assert!((tall.center().y - 0.5).abs() < 1e-4);
        assert_eq!(cover_uv(sq, [100, 100]), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)));
    }

    /// The owner, nightly.48: "squish the compressed view of the friend activity on the top part of the window between the name and the action buttons". The
    /// collapsed activity lies in the head's row, after the name and its line and before the buttons, clear of both; it takes no row of its own; pressed, it
    /// opens the whole activity below. A long name keeps its room: the grid's cells shrink, pair up into two hours, then go, before the name is cut short.
    #[test]
    fn the_collapsed_activity_lies_in_the_head_between_the_name_and_the_buttons() {
        let now = 1_795_000_000;
        for (name, can_call) in [("Friend 00", false), ("Friend 00", true), ("A friend with a very long display name indeed", true), ("友達のとても長い名前の人です", true)] {
            let mut s = snap(3, 2);
            let id = s.launcher.friends[0].id.clone();
            {
                let mut l = (*s.launcher).clone();
                l.friends[0].name = name.into();
                s.launcher.set(l);
                let mut social = (*s.social).clone();
                social.heatmap_overlay = Some(orbiters_core::presence_history::sample_heatmap(&id, orbiters_core::presence_history::Period::Days90, now));
                s.social.set(social);
            }
            let key = SocialKey::Person(share_sheet::person_key(&id));
            let facts = Facts { can_call, ..of(&s, &SocialState { open: key, ..Default::default() }) };
            let (strip, columns, cell) = head_strip(&facts).expect("the activity in the head");
            let first = head_buttons(&facts).first().map(|b| b.2).expect("its buttons");
            let words = measure(&facts.social.head.0, &look::font(22.0, weight::BOLD)).max(measure(&facts.social.head.1, &look::font(14.5, weight::MEDIUM)));
            let name_x = PANE_X + 62.0;
            assert!(strip.left() >= name_x + words.min(HEAD_NAME_KEEPS) + 12.0, "{name}: the name keeps its room ({strip:?})");
            assert!(strip.right() <= first.left() - 8.0, "{name}: clear of the buttons ({strip:?}, {first:?})");
            assert!(strip.top() >= HEAD_TOP && strip.bottom() <= HEAD_TOP + HEAD_H, "{name}: in the head's row");
            assert!(head_name_end(&facts) <= strip.left() - 10.0, "{name}: the name ends before it");
            assert!(columns == 0 || (cell >= HEAD_CELL_LEAST && cell <= HEAD_CELL_MOST), "{name}: {columns} columns of {cell}");
            assert!(matches!(columns, 0 | 12 | 24));
            // No row of its own: the conversation starts under the head.
            assert_eq!(pane_top(&facts.social), TALK_TOP, "{name}");
            let laid = items(&facts);
            let item = laid.iter().find(|i| i.look == Look::SocialHeatmapStrip).expect("pressable");
            assert_eq!((item.action, item.rect), (Action::SocialHeatmapToggle, strip));
        }
        // A short name has the whole day's grid.
        let s = snap(3, 2);
        let id = s.launcher.friends[0].id.clone();
        let mut s = s;
        let mut social = (*s.social).clone();
        social.heatmap_overlay = Some(orbiters_core::presence_history::sample_heatmap(&id, orbiters_core::presence_history::Period::Days90, now));
        s.social.set(social);
        let facts = of(&s, &SocialState { open: SocialKey::Person(share_sheet::person_key(&id)), ..Default::default() });
        assert_eq!(head_strip(&facts).map(|h| h.1), Some(24));
        // Opened, it is no longer in the head.
        let open = of(&s, &SocialState { open: SocialKey::Person(share_sheet::person_key(&id)), heatmap_expanded: true, ..Default::default() });
        assert!(head_strip(&open).is_none());
    }

    /// Batch 1216 [12] (the owner's picture: Collapse at the far end of the periods' row, an arrow to where the collapsed activity lies in the head):
    /// expanded, Collapse is where the collapsed activity was, covering all of it, so a second press where the first was folds it again; the head's
    /// buttons do not move between the two states, and the periods keep their row. In every language, short and long names, with and without Call.
    #[test]
    fn collapse_is_where_the_collapsed_activity_was() {
        let now = 1_795_000_000;
        for language in orbiters_i18n::Language::ALL {
            orbiters_i18n::in_language(language, || {
                for (name, can_call) in [("Friend 00", false), ("Friend 00", true), ("A friend with a very long display name indeed", true)] {
                    let mut s = snap(3, 2);
                    let id = s.launcher.friends[0].id.clone();
                    {
                        let mut l = (*s.launcher).clone();
                        l.friends[0].name = name.into();
                        s.launcher.set(l);
                        let mut social = (*s.social).clone();
                        social.heatmap_overlay = Some(orbiters_core::presence_history::sample_heatmap(&id, orbiters_core::presence_history::Period::Days90, now));
                        s.social.set(social);
                    }
                    let key = SocialKey::Person(share_sheet::person_key(&id));
                    let folded = Facts { can_call, ..of(&s, &SocialState { open: key, ..Default::default() }) };
                    let open = Facts { can_call, gallery_scroll: 0.0, ..of(&s, &SocialState { open: key, heatmap_expanded: true, scroll_on: SocialList::Talk, ..Default::default() }) };
                    let said = format!("{language:?}, {name}, call {can_call}");
                    let strip = items(&folded).into_iter().find(|i| i.look == Look::SocialHeatmapStrip).expect("the collapsed activity").rect;
                    let laid = items(&open);
                    let collapse = laid.iter().find(|i| i.look == Look::SocialHeatmapCollapse).expect("Collapse");
                    assert_eq!(collapse.action, Action::SocialHeatmapToggle);
                    assert!(collapse.rect.contains_rect(strip), "{said}: Collapse {:?} covers the strip {strip:?}", collapse.rect);
                    assert!(collapse.rect.top() >= HEAD_TOP && collapse.rect.bottom() <= HEAD_TOP + HEAD_H, "{said}: in the head's row");
                    let buttons = |f: &Facts| head_buttons(f).into_iter().map(|b| b.2).collect::<Vec<_>>();
                    assert_eq!(buttons(&folded), buttons(&open), "{said}: the head's buttons stay");
                    assert!(collapse.rect.right() <= buttons(&open)[0].left() - 8.0, "{said}: clear of the buttons");
                    assert!(head_name_end(&open) <= collapse.rect.left() - 10.0, "{said}: the name ends before it");
                    // The periods keep their row, under the head, and nothing lies on Collapse.
                    let periods: Vec<Rect> = laid.iter().filter(|i| matches!(i.look, Look::SocialHeatmapPeriod(_))).map(|i| i.rect).collect();
                    assert_eq!(periods.len(), 6, "{said}");
                    assert!(periods.iter().all(|p| p.top() >= HEAD_TOP + HEAD_H && p.right() <= TALK_R + 0.5), "{said}: {periods:?}");
                    assert!(laid.iter().filter(|i| i.look != Look::SocialHeatmapCollapse).all(|i| !i.rect.intersects(collapse.rect.shrink(1.0))), "{said}: something lies on Collapse");
                }
            });
        }
    }

    /// The owner, nightly.48: "in the friendlist, add a small checkbox to only include people with Orbiters N4N0 and logged in with associated vrchat
    /// account". A small box under the search keeps the friends Orbiters says run N4N0 with their VRChat account linked ("Want to play with you"'s eligible
    /// friends, and those Orbiters messages reach), each section counting them alone; the settings keep the choice; with nobody kept, one honest line says why.
    #[test]
    fn only_friends_with_n4n0_keeps_those_orbiters_says_have_it() {
        let mut s = snap(4, 4);
        let ids: Vec<String> = s.launcher.friends.iter().map(|f| f.id.clone()).collect();
        let names = |f: &Facts| f.social.rows.iter().filter(|r| r.header.is_none() && matches!(r.key, SocialKey::Person(_))).map(|r| r.name.clone()).collect::<Vec<_>>();
        let headers = |f: &Facts| f.social.rows.iter().filter_map(|r| r.header.map(|h| h.0)).collect::<Vec<_>>();
        // Off: everyone, and its box is there, unticked.
        let all = of(&s, &SocialState::default());
        assert_eq!(names(&all).len(), 4);
        assert!(!all.social.with_n4n0);
        let laid = items(&all);
        let only = laid.iter().find(|i| i.look == Look::SocialWithN4n0).expect("the box under the search");
        assert_eq!(only.action, Action::SocialWithN4n0);
        assert!(only.rect.top() >= find_rect().bottom() && only.rect.bottom() <= PEOPLE_TOP && only.rect.height() >= 30.0, "{:?}", only.rect);
        assert!(laid.iter().filter(|i| matches!(i.look, Look::SocialRow(_))).all(|i| i.rect.top() >= PEOPLE_TOP - 0.1), "the list under it");
        // Not signed in to Orbiters with this VRChat account: who has N4N0 is not known, and it says so.
        let on = SocialState { with_n4n0: Some(true), ..Default::default() };
        let unknown = of(&s, &on);
        assert!(names(&unknown).is_empty());
        assert_eq!(unknown.social.foot, ListFoot::N4n0Unknown);
        // Known, and nobody has it.
        let mut social = (*s.social).clone();
        social.play_intents.open = true;
        s.social.set(social.clone());
        assert_eq!(of(&s, &on).social.foot, ListFoot::NoneVerified, "a friend who linked theirs may have it: only verified links are answered for");
        s.vrchat_link.friends_on_claim = true;
        assert_eq!(of(&s, &on).social.foot, ListFoot::NoneWithN4n0);
        // One eligible for "Want to play with you", another reached by Orbiters messages: those two, counted alone.
        social.play_intents.eligible.insert(ids[1].clone());
        social.orbiters.open = true;
        social.orbiters.reachable.insert(ids[3].clone());
        s.social.set(social);
        let kept = of(&s, &on);
        assert_eq!(names(&kept), vec!["Friend 01".to_string(), "Friend 03".to_string()]);
        assert_eq!(headers(&kept).iter().sum::<usize>(), 2, "{:?}", headers(&kept));
        assert_eq!(kept.social.foot, ListFoot::None);
        assert!(kept.social.with_n4n0);
        // The search looks among them alone.
        let searched = of(&s, &SocialState { search: "Friend 00".into(), ..on.clone() });
        assert!(names(&searched).is_empty());
        assert_eq!(searched.social.foot, ListFoot::NoneWithN4n0);
        // Remembered: the settings' choice when nothing is pressed.
        let mut settings = s.settings.clone();
        settings.orbit.friends_with_n4n0 = true;
        s.settings = settings;
        assert_eq!(names(&of(&s, &SocialState::default())).len(), 2);
        assert_eq!(names(&of(&s, &SocialState { with_n4n0: Some(false), ..Default::default() })).len(), 4);
    }
}

/// Center-crop UV rect so a texture of pixel dimensions `size` fills `rect` without distortion.
fn cover_uv(rect: Rect, size: [usize; 2]) -> Rect {
    let (w, h) = (size[0] as f32, size[1] as f32);
    if w <= 0.0 || h <= 0.0 || rect.width() <= 0.0 || rect.height() <= 0.0 {
        return Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    }
    let img_ar = w / h;
    let box_ar = rect.width() / rect.height();
    if img_ar > box_ar {
        let keep = box_ar / img_ar;
        let pad = (1.0 - keep) * 0.5;
        Rect::from_min_max(pos2(pad, 0.0), pos2(1.0 - pad, 1.0))
    } else {
        let keep = img_ar / box_ar;
        let pad = (1.0 - keep) * 0.5;
        Rect::from_min_max(pos2(0.0, pad), pos2(1.0, 1.0 - pad))
    }
}
