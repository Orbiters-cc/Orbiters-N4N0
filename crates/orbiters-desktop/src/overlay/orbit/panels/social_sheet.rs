//! Social in the overlay (batch 1201 D, Enzo: "A new chat Social window will be available from the 'All tools' window and
//! contain all the features the 'Social' tab has"; "Being able to see the instances history on everyone in the room or any
//! friend from the overlay"). The window's Social tab (`crate::pages::social`) made for a laser: the conversations on the
//! left a page at a time (N4N0 pinned first, the people in your instance, then friends: here with you, online, the ones you
//! talked with), the one open on the right with what passed between you (`controller/social.rs`), Boop, Invite, Invite
//! request, Write (N4N0's own keyboard page, `Typing::Message`), and their instances. Nothing scrolls inside anything: the
//! list turns its pages, a conversation shows its newest lines.
//!
//! The quick menu's row over Now playing ([`wing_items`]): N4N0 and three people as faces, More, and a field "Ask N4N0 /
//! Message friend" that opens the keyboard for whoever is open, its microphone N4N0's Talk.

use super::*;
use crate::state::Snapshot;
use orbiters_core::launcher::{Friend, Presence, Source, Whereabouts};
use orbiters_core::social::{Kind, Way};

pub const TITLE: &str = mark("Social");
pub const OPEN_WHY: &str = mark("Your friends and N4N0: boop, invite, ask for an invite with a message, see where people were.");
pub const TILE_LINE: &str = mark("Message friends and N4N0");

const LIST_X: f32 = 16.0;
const LIST_W: f32 = 300.0;
const ROW_H: f32 = 56.0;
const ROW_GAP: f32 = 6.0;
/// Rows a page of the list holds.
pub const ROWS: usize = 8;
const PANE_X: f32 = 332.0;
const PANE_R: f32 = 1008.0;
const BUTTONS_Y: f32 = 88.0;
const BUTTON_H: f32 = 48.0;
const CONTENT_Y: f32 = 168.0;
const LINE_H: f32 = 50.0;
const BOTTOM: f32 = 566.0;

/// Whose conversation, as a press names it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SocialKey {
    #[default]
    N4n0,
    Room,
    /// A person, by [`share_sheet::person_key`] of their VRChat id.
    Person(u64),
}

/// A row of the list.
#[derive(Clone, Debug, PartialEq)]
pub struct SocialRow {
    pub key: SocialKey,
    pub name: String,
    pub line: String,
    /// Their status's colour (none: no dot).
    pub dot: Option<Color32>,
    pub lit: bool,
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
}

/// What the page draws.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SocialFacts {
    pub rows: Vec<SocialRow>,
    pub page: usize,
    pub pages: usize,
    pub open: SocialKey,
    /// The open one's name and line.
    pub head: (String, String),
    pub lines: Vec<SocialLine>,
    /// Their instances instead of the conversation.
    pub instances: bool,
    /// Instances: the world, its line, together.
    pub visits: Vec<(String, String, bool)>,
    pub visits_note: String,
    /// Under them: the videos seen together (the world, when).
    pub videos: Vec<(String, String)>,
    /// The people of your instance (the Room's page): their keys and names, and whether each is a friend.
    pub people: Vec<(u64, String, bool)>,
    pub friend: bool,
    pub can_boop: bool,
    pub can_invite: bool,
    pub can_request: bool,
    pub can_write: bool,
    /// What a message goes with: an invite (else an invite request).
    pub with_invite: bool,
    /// A send under way to the open one.
    pub busy: bool,
    /// The last send's outcome, for the open one: sent or not, what to say.
    pub said: Option<(bool, String)>,
    /// The quick menu's faces: N4N0's row first, then up to three people.
    pub wing: Vec<(SocialKey, String)>,
}

/// What the overlay keeps of the page between frames.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SocialState {
    pub open: SocialKey,
    pub page: usize,
    pub instances: bool,
    pub with_invite: bool,
    /// A send under way: to whom (their id), when, the list's notice at the press.
    pub sending: Option<(String, std::time::Instant, i64, Option<orbiters_core::launcher::Notice>)>,
    /// The last outcome: to whom, sent or not, what to say, when.
    pub said: Option<(String, bool, String, std::time::Instant)>,
}

fn me(snap: &Snapshot) -> Option<&str> {
    match &snap.launcher.source {
        Source::SignedIn { user_id, .. } if !user_id.is_empty() => Some(user_id),
        Source::Database { account, .. } if !account.is_empty() => Some(account),
        _ => None,
    }
}

fn signed_in(snap: &Snapshot) -> Option<&str> {
    match &snap.launcher.source {
        Source::SignedIn { user_id, .. } if !user_id.is_empty() => Some(user_id),
        _ => None,
    }
}

/// The people of your instance (VRChat's log), you left out.
fn room(snap: &Snapshot) -> Vec<(String, String)> {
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
pub fn people(snap: &Snapshot) -> Vec<String> {
    let room: Vec<String> = room(snap).into_iter().map(|(id, _)| id).collect();
    let friends = &snap.launcher.friends;
    let mut out: Vec<String> = Vec::new();
    let push = |id: &str, out: &mut Vec<String>| {
        if !out.iter().any(|o| o == id) {
            out.push(id.to_string());
        }
    };
    for f in friends.iter().filter(|f| room.contains(&f.id)) {
        push(&f.id, &mut out);
    }
    let recent: Vec<&str> = snap.social.recent.iter().map(|(p, _)| p.as_str()).collect();
    for id in recent.iter().take(12) {
        if friends.iter().any(|f| f.id == *id) {
            push(id, &mut out);
        }
    }
    let mut online: Vec<&Friend> = friends.iter().filter(|f| f.presence == Presence::InGame).collect();
    online.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    for f in online {
        push(&f.id, &mut out);
    }
    for id in recent.iter().skip(12) {
        if friends.iter().any(|f| f.id == *id) {
            push(id, &mut out);
        }
    }
    out
}

/// The id of the person a key names, among those the page can show.
pub fn person_of(snap: &Snapshot, key: u64) -> Option<String> {
    people(snap).into_iter().chain(room(snap).into_iter().map(|(id, _)| id)).find(|id| share_sheet::person_key(id) == key)
}

fn friend<'a>(snap: &'a Snapshot, id: &str) -> Option<&'a Friend> {
    snap.launcher.friends.iter().find(|f| f.id == id)
}

fn status_dot(f: &Friend) -> Option<Color32> {
    if f.presence == Presence::Offline {
        return None;
    }
    Some(crate::pages::launcher::status_color(f.status))
}

fn where_words(f: &Friend) -> String {
    match (&f.presence, &f.whereabouts) {
        (Presence::Offline, _) => tr("Offline").into(),
        (_, Whereabouts::World(p)) if !p.world_name.is_empty() => p.world_name.clone(),
        (_, Whereabouts::Private) => tr("In a private instance").into(),
        (Presence::Website, _) => tr("On the website").into(),
        _ => crate::pages::launcher::status_name(f.status).into(),
    }
}

fn ago(at: i64, now: i64) -> String {
    orbiters_ui::format::relative_time(at.max(0) as u64, now.max(0) as u64)
}

/// The page's facts, from the snapshot and what the overlay keeps.
pub fn facts(snap: &Snapshot, state: &SocialState, now: i64) -> SocialFacts {
    let room = room(snap);
    let people = people(snap);
    let mut keys: Vec<SocialKey> = vec![SocialKey::N4n0];
    if !room.is_empty() {
        keys.push(SocialKey::Room);
    }
    keys.extend(people.iter().map(|id| SocialKey::Person(share_sheet::person_key(id))));
    let pages = keys.len().div_ceil(ROWS).max(1);
    let page = state.page.min(pages - 1);
    let open_id = match state.open {
        SocialKey::Person(k) => person_of(snap, k),
        _ => None,
    };
    let rows = keys
        .iter()
        .skip(page * ROWS)
        .take(ROWS)
        .map(|key| {
            let (name, line, dot) = match key {
                SocialKey::N4n0 => ("N4N0".to_string(), tr("Your assistant").to_string(), None),
                SocialKey::Room => (tr("In your instance").to_string(), orbiters_i18n::fill(&orbiters_i18n::tr_n("{count} person", "{count} people", room.len() as u64), &[("count", &room.len())]), None),
                SocialKey::Person(k) => {
                    let id = people.iter().find(|id| share_sheet::person_key(id) == *k).cloned().unwrap_or_default();
                    match friend(snap, &id) {
                        Some(f) => (f.name.clone(), where_words(f), status_dot(f)),
                        None => (id.clone(), String::new(), None),
                    }
                }
            };
            SocialRow { key: *key, name, line, dot, lit: *key == state.open }
        })
        .collect();
    let mut f = SocialFacts { rows, page, pages, open: state.open, instances: state.instances, with_invite: state.with_invite, ..Default::default() };
    f.wing = std::iter::once((SocialKey::N4n0, "N4N0".to_string()))
        .chain(people.iter().take(3).map(|id| (SocialKey::Person(share_sheet::person_key(id)), friend(snap, id).map_or_else(|| id.clone(), |f| f.name.clone()))))
        .collect();
    let inside = crate::controller::social::own_instance(snap).is_some();
    let signed = signed_in(snap).is_some();
    match state.open {
        SocialKey::N4n0 => {
            f.head = ("N4N0".into(), tr("Ask anything, or hold Talk and speak").into());
            f.can_write = snap.settings.n4n0.enabled && snap.settings.n4n0.assistant;
            f.lines = snap
                .n4n0
                .lines
                .iter()
                .rev()
                .take(8)
                .rev()
                .map(|l| {
                    let you = l.who == orbiters_n4n0::status::N4n0Who::You;
                    let system = matches!(l.who, orbiters_n4n0::status::N4n0Who::Note | orbiters_n4n0::status::N4n0Who::Error);
                    SocialLine { out: you, system, icon: if you { icons::USER } else { icons::N4N0 }, words: l.text.clone(), quote: String::new(), when: ago((l.at_ms / 1000) as i64, now) }
                })
                .collect();
        }
        SocialKey::Room => {
            let world = snap.vrchat.world.world_name.clone().unwrap_or_default();
            f.head = (if world.is_empty() { tr("In your instance").to_string() } else { world }, orbiters_i18n::fill(&orbiters_i18n::tr_n("{count} person", "{count} people", room.len() as u64), &[("count", &room.len())]));
            f.people = room.iter().map(|(id, n)| (share_sheet::person_key(id), friend(snap, id).map_or_else(|| n.clone(), |f| f.name.clone()), friend(snap, id).is_some())).collect();
        }
        SocialKey::Person(_) => {
            let id = open_id.clone().unwrap_or_default();
            let fr = friend(snap, &id);
            let name = fr.map(|f| f.name.clone()).or_else(|| room.iter().find(|(i, _)| *i == id).map(|(_, n)| n.clone())).or_else(|| snap.social.names.get(&id).cloned()).unwrap_or_default();
            f.head = (name.clone(), fr.map_or_else(|| tr("Not in your friends list").to_string(), where_words));
            f.friend = fr.is_some();
            f.can_boop = f.friend && signed;
            f.can_request = f.friend && signed;
            f.can_invite = f.friend && signed && inside;
            f.can_write = f.friend && signed && (!state.with_invite || inside);
            f.busy = state.sending.as_ref().is_some_and(|s| s.0 == id);
            f.said = state.said.as_ref().filter(|s| s.0 == id && s.3.elapsed() < std::time::Duration::from_secs(8)).map(|s| (s.1, s.2.clone()));
            let thread = snap.social.threads.get(&id).cloned().unwrap_or_default();
            f.lines = thread
                .iter()
                .rev()
                .take(7)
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
                        Kind::Request { message } if out => (icons::ENVELOPE_SIMPLE, tr!("You asked {name} for an invite", name = name), message.clone()),
                        Kind::Request { message } => (icons::ENVELOPE_SIMPLE, tr!("{name} asked you for an invite", name = name), message.clone()),
                        Kind::Alert { text } => (icons::BELL, text.clone(), String::new()),
                    };
                    SocialLine { out, system: matches!(e.kind, Kind::Alert { .. }), icon, words, quote, when: ago(e.at, now) }
                })
                .collect();
            if let Some(h) = snap.social.history.as_ref().filter(|h| h.person == id) {
                f.visits = h
                    .visits
                    .iter()
                    .take(if h.videos.is_empty() { 6 } else { 4 })
                    .map(|v| {
                        let world = if v.place.world_name.is_empty() { tr("A world").to_string() } else { v.place.world_name.clone() };
                        let mut line = format!("{} · {}", ago(v.at, now), crate::pages::launcher::access_name(v.place.access));
                        if v.together {
                            line = format!("{line} · {}", tr("with you"));
                        }
                        (world, line, v.together)
                    })
                    .collect();
                f.videos = h
                    .videos
                    .iter()
                    .take(3)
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
    f
}

fn button_rects(n: usize) -> Vec<Rect> {
    let gap = 8.0;
    let w = ((PANE_R - PANE_X) - gap * (n.saturating_sub(1)) as f32) / n.max(1) as f32;
    (0..n).map(|i| r(PANE_X + i as f32 * (w + gap), BUTTONS_Y, w, BUTTON_H)).collect()
}

/// What can be pressed: the rows of the list's page, its two arrows, the open one's buttons, the people of the room.
pub fn items(facts: &Facts) -> Vec<Item> {
    let f = &facts.social;
    let mut out = Vec::new();
    for (i, row) in f.rows.iter().enumerate() {
        out.push(Item { action: Action::SocialPick(row.key), rect: r(LIST_X, 12.0 + i as f32 * (ROW_H + ROW_GAP), LIST_W, ROW_H), look: Look::SocialRow(i) });
    }
    if f.pages > 1 {
        let y = BOTTOM - 44.0;
        out.push(Item { action: if f.page > 0 { Action::SocialPage(false) } else { Action::Idle }, rect: r(LIST_X, y, LIST_W / 2.0 - 4.0, 44.0), look: Look::SocialPager(false) });
        out.push(Item { action: if f.page + 1 < f.pages { Action::SocialPage(true) } else { Action::Idle }, rect: r(LIST_X + LIST_W / 2.0 + 4.0, y, LIST_W / 2.0 - 4.0, 44.0), look: Look::SocialPager(true) });
    }
    match f.open {
        SocialKey::N4n0 => {
            let rects = button_rects(2);
            out.push(Item { action: if f.can_write { Action::SocialWrite } else { Action::Idle }, rect: rects[0], look: Look::SocialButton(SocialButton::Write) });
            out.push(Item { action: Action::Talk, rect: rects[1], look: Look::SocialButton(SocialButton::AskPage) });
        }
        SocialKey::Room => {
            for (i, (key, ..)) in f.people.iter().take(7).enumerate() {
                out.push(Item { action: Action::SocialPick(SocialKey::Person(*key)), rect: r(PANE_X, BUTTONS_Y + i as f32 * (ROW_H + ROW_GAP), PANE_R - PANE_X, ROW_H), look: Look::SocialPerson(i) });
            }
        }
        SocialKey::Person(_) if f.friend => {
            let rects = button_rects(5);
            let busy = f.busy;
            let on = |can: bool, a: Action| if can && !busy { a } else { Action::Idle };
            out.push(Item { action: on(f.can_boop, Action::SocialBoop), rect: rects[0], look: Look::SocialButton(SocialButton::Boop) });
            out.push(Item { action: on(f.can_invite, Action::SocialInvite), rect: rects[1], look: Look::SocialButton(SocialButton::Invite) });
            out.push(Item { action: on(f.can_request, Action::SocialRequest), rect: rects[2], look: Look::SocialButton(SocialButton::Request) });
            out.push(Item { action: on(f.can_write, Action::SocialWrite), rect: rects[3], look: Look::SocialButton(SocialButton::Write) });
            out.push(Item { action: Action::SocialInstances(!f.instances), rect: rects[4], look: Look::SocialButton(if f.instances { SocialButton::Conversation } else { SocialButton::Instances }) });
            if !f.instances {
                // What a message goes with: one press turns it.
                out.push(Item { action: Action::SocialWith(!f.with_invite), rect: r(PANE_R - 340.0, BUTTONS_Y + BUTTON_H + 8.0, 340.0, 30.0), look: Look::SocialWith });
            }
        }
        // Someone met who is no friend: their instances, nothing to send.
        SocialKey::Person(_) => {
            let rects = button_rects(1);
            out.push(Item { action: Action::SocialInstances(!f.instances), rect: rects[0], look: Look::SocialButton(if f.instances { SocialButton::Conversation } else { SocialButton::Instances }) });
        }
    }
    out
}

/// The buttons of the open conversation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SocialButton {
    Boop,
    Invite,
    Request,
    Write,
    Instances,
    Conversation,
    /// N4N0's own page (Ask N4N0).
    AskPage,
}

impl SocialButton {
    fn words(self) -> (&'static str, &'static str) {
        match self {
            SocialButton::Boop => (icons::HAND_WAVING, tr("Boop")),
            SocialButton::Invite => (icons::PAPER_PLANE_TILT, tr("Invite")),
            SocialButton::Request => (icons::ENVELOPE_SIMPLE, tr_ctx("request invite, short", "Request")),
            SocialButton::Write => (icons::KEYBOARD, tr("Write")),
            SocialButton::Instances => (icons::CLOCK_COUNTER_CLOCKWISE, tr("Instances")),
            SocialButton::Conversation => (icons::CHAT_CIRCLE_TEXT, tr_ctx("social", "Conversation")),
            SocialButton::AskPage => (icons::MICROPHONE, tr_ctx("tile", "Ask N4N0")),
        }
    }
}

fn face(p: &Painter, c: Pos2, radius: f32, key: SocialKey, name: &str) {
    match key {
        SocialKey::N4n0 => crate::chat_bar::panel::n4n0_face(p, c, radius),
        SocialKey::Room => {
            p.circle_filled(c, radius, look::TILE_HOVER);
            widgets::icon(p, c, icons::USERS_THREE, radius, look::label());
        }
        SocialKey::Person(_) => {
            p.circle_filled(c, radius, widgets::name_color(name));
            let initial: String = name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
            p.text(c, Align2::CENTER_CENTER, initial, look::font(radius * 0.95, weight::BOLD), Color32::WHITE);
        }
    }
}

/// The page under its items: the open one's head, its lines or its instances, what the last send came to.
pub fn draw_page(p: &Painter, facts: &Facts) {
    let f = &facts.social;
    let (name, line) = &f.head;
    face(p, pos2(PANE_X + 28.0, 44.0), 26.0, f.open, name);
    let x = PANE_X + 66.0;
    let font = look::font(22.0, weight::BOLD);
    p.text(pos2(x, 32.0), Align2::LEFT_CENTER, fit(p, name, &font, PANE_R - x), font, look::label());
    let font = look::font(15.0, weight::MEDIUM);
    p.text(pos2(x, 58.0), Align2::LEFT_CENTER, fit(p, line, &font, PANE_R - x), font, look::muted());
    if let Some((ok, words)) = &f.said {
        let font = look::font(14.5, weight::SEMIBOLD);
        p.text(pos2(PANE_X, BUTTONS_Y + BUTTON_H + 23.0), Align2::LEFT_CENTER, fit(p, words, &font, 380.0), font, if *ok { theme::OK } else { theme::WARN });
    } else if f.busy {
        let font = look::font(14.5, weight::SEMIBOLD);
        p.text(pos2(PANE_X, BUTTONS_Y + BUTTON_H + 23.0), Align2::LEFT_CENTER, tr("Sending…").to_string(), font, look::accent());
    }
    if f.open == SocialKey::Room {
        if f.people.is_empty() {
            text(p, pos2((PANE_X + PANE_R) / 2.0, 300.0), Align2::CENTER_CENTER, tr("Nobody else is here"), 18.0, weight::MEDIUM, look::muted());
        }
        return;
    }
    if f.instances {
        for (i, (world, line, together)) in f.visits.iter().enumerate() {
            let row = r(PANE_X, CONTENT_Y - 20.0 + i as f32 * 58.0, PANE_R - PANE_X, 52.0);
            p.rect_filled(row, look::radius(12.0), look::TILE);
            widgets::icon(p, pos2(row.left() + 24.0, row.center().y), icons::GLOBE_HEMISPHERE_WEST, 20.0, if *together { look::accent() } else { look::muted() });
            let font = look::font(16.5, weight::SEMIBOLD);
            p.text(pos2(row.left() + 48.0, row.center().y - 9.0), Align2::LEFT_CENTER, fit(p, world, &font, row.width() - 64.0), font, look::label());
            let font = look::font(13.5, weight::MEDIUM);
            p.text(pos2(row.left() + 48.0, row.center().y + 11.0), Align2::LEFT_CENTER, fit(p, line, &font, row.width() - 64.0), font, if *together { look::accent() } else { look::muted() });
        }
        let mut y = CONTENT_Y - 20.0 + f.visits.len() as f32 * 58.0 + 18.0;
        // Videos seen together, under the instances, as far as there is room.
        if !f.videos.is_empty() && y + 30.0 < BOTTOM - 40.0 {
            let font = look::font(14.0, weight::BOLD);
            p.text(pos2(PANE_X, y), Align2::LEFT_CENTER, tr("Videos seen together").to_uppercase(), font, look::muted());
            y += 16.0;
            for (title, line) in &f.videos {
                if y + 44.0 > BOTTOM - 30.0 {
                    break;
                }
                let row = r(PANE_X, y, PANE_R - PANE_X, 40.0);
                p.rect_filled(row, look::radius(10.0), look::TILE);
                widgets::icon(p, pos2(row.left() + 20.0, row.center().y), icons::FILM_STRIP, 16.0, look::muted());
                let font = look::font(14.5, weight::SEMIBOLD);
                p.text(pos2(row.left() + 40.0, row.center().y), Align2::LEFT_CENTER, fit(p, title, &font, (row.width() - 60.0) * 0.55), font, look::label());
                let font = look::font(13.0, weight::MEDIUM);
                p.text(pos2(row.right() - 14.0, row.center().y), Align2::RIGHT_CENTER, fit(p, line, &font, (row.width() - 60.0) * 0.42), font, look::muted());
                y += 46.0;
            }
            y += 8.0;
        }
        let mut job = egui::text::LayoutJob::simple(f.visits_note.clone(), look::font(14.5, weight::MEDIUM), look::muted(), PANE_R - PANE_X);
        job.halign = egui::Align::LEFT;
        p.galley(pos2(PANE_X, y), p.layout_job(job), look::muted());
        return;
    }
    if f.lines.is_empty() {
        let words = match f.open {
            SocialKey::N4n0 => tr("Press Write to ask N4N0 anything, or Ask N4N0 to talk."),
            _ if !f.friend => tr("Not in your friends list: their instances are under Instances."),
            _ => tr("Nothing yet. Boop them, or write a message: it goes with an invite request, or an invite into your instance."),
        };
        let mut job = egui::text::LayoutJob::simple(words.to_string(), look::font(16.0, weight::MEDIUM), look::muted(), 560.0);
        job.halign = egui::Align::Center;
        p.galley(pos2((PANE_X + PANE_R) / 2.0, 320.0), p.layout_job(job), look::muted());
        return;
    }
    // The newest at the foot, older ones up from it as far as they fit.
    let mut y = BOTTOM;
    for l in f.lines.iter().rev() {
        let h = if l.quote.trim().is_empty() { LINE_H - 14.0 } else { LINE_H };
        let top = y - h;
        if top < CONTENT_Y + 6.0 {
            break;
        }
        let words_font = look::font(15.5, weight::MEDIUM);
        if l.system {
            let s = format!("{} · {}", l.words, l.when);
            p.text(pos2((PANE_X + PANE_R) / 2.0, top + h / 2.0), Align2::CENTER_CENTER, fit(p, &s, &look::font(13.5, weight::MEDIUM), PANE_R - PANE_X), look::font(13.5, weight::MEDIUM), look::muted());
            y = top - 6.0;
            continue;
        }
        let most = (PANE_R - PANE_X) * 0.78;
        let words = fit(p, &l.words, &words_font, most - 60.0);
        let quote = (!l.quote.trim().is_empty()).then(|| fit(p, &format!("“{}”", l.quote.trim()), &look::font(14.0, weight::MEDIUM), most - 60.0));
        let wide = p.layout_no_wrap(words.clone(), words_font.clone(), look::label()).size().x.max(quote.as_ref().map_or(0.0, |q| p.layout_no_wrap(q.clone(), look::font(14.0, weight::MEDIUM), look::muted()).size().x));
        let bw = (wide + 60.0).min(most).max(140.0);
        let left = if l.out { PANE_R - bw } else { PANE_X };
        let b = r(left, top, bw, h - 4.0);
        p.rect_filled(b, look::radius(14.0), if l.out { theme::alpha(look::accent(), 0.22) } else { look::TILE });
        widgets::icon(p, pos2(b.left() + 20.0, b.top() + 17.0), l.icon, 16.0, if l.out { look::accent() } else { look::muted() });
        p.text(pos2(b.left() + 38.0, b.top() + 17.0), Align2::LEFT_CENTER, words, words_font, look::label());
        if let Some(q) = quote {
            p.text(pos2(b.left() + 38.0, b.top() + 37.0), Align2::LEFT_CENTER, q, look::font(14.0, weight::MEDIUM), look::muted());
        }
        let when_font = look::font(12.0, weight::MEDIUM);
        let at = if l.out { pos2(b.left() - 8.0, b.center().y) } else { pos2(b.right() + 8.0, b.center().y) };
        p.text(at, if l.out { Align2::RIGHT_CENTER } else { Align2::LEFT_CENTER }, l.when.clone(), when_font, look::muted());
        y = top - 6.0;
    }
}

/// One of the page's items.
pub fn draw_item(p: &Painter, item: &Item, facts: &Facts, hovered: bool, pressed: bool) {
    let f = &facts.social;
    let rect = item.rect;
    let idle = item.action == Action::Idle;
    match item.look {
        Look::SocialRow(i) => {
            let Some(row) = f.rows.get(i) else { return };
            let fill = if row.lit { look::TILE_DOWN } else if pressed { look::TILE_DOWN } else if hovered { look::TILE_HOVER } else { look::TILE };
            p.rect_filled(rect, look::radius(14.0), fill);
            if row.lit {
                p.rect_filled(r(rect.left(), rect.center().y - 12.0, 3.0, 24.0), look::radius(1.5), look::accent());
            }
            let c = pos2(rect.left() + 30.0, rect.center().y);
            face(p, c, 18.0, row.key, &row.name);
            if let Some(dot) = row.dot {
                p.circle_filled(c + vec2(13.0, 13.0), 5.5, look::TILE);
                p.circle_filled(c + vec2(13.0, 13.0), 4.0, dot);
            }
            let x = rect.left() + 58.0;
            let font = look::font(16.0, weight::SEMIBOLD);
            p.text(pos2(x, rect.center().y - 9.0), Align2::LEFT_CENTER, fit(p, &row.name, &font, rect.right() - x - 8.0), font, look::label());
            let font = look::font(13.0, weight::MEDIUM);
            p.text(pos2(x, rect.center().y + 11.0), Align2::LEFT_CENTER, fit(p, &row.line, &font, rect.right() - x - 8.0), font, look::muted());
        }
        Look::SocialPerson(i) => {
            let Some((key, name, is_friend)) = f.people.get(i) else { return };
            let fill = if pressed { look::TILE_DOWN } else if hovered { look::TILE_HOVER } else { look::TILE };
            p.rect_filled(rect, look::radius(14.0), fill);
            face(p, pos2(rect.left() + 30.0, rect.center().y), 18.0, SocialKey::Person(*key), name);
            let font = look::font(16.0, weight::SEMIBOLD);
            p.text(pos2(rect.left() + 58.0, rect.center().y - 9.0), Align2::LEFT_CENTER, fit(p, name, &font, rect.width() - 100.0), font, look::label());
            let font = look::font(13.0, weight::MEDIUM);
            let line = if *is_friend { tr("Friend") } else { tr("Not in your friends list") };
            p.text(pos2(rect.left() + 58.0, rect.center().y + 11.0), Align2::LEFT_CENTER, line.to_string(), font, look::muted());
            widgets::icon(p, pos2(rect.right() - 24.0, rect.center().y), icons::CARET_RIGHT, 18.0, look::muted());
        }
        Look::SocialPager(next) => {
            let fill = if idle { look::TILE } else if pressed { look::TILE_DOWN } else if hovered { look::TILE_HOVER } else { look::TILE };
            p.rect_filled(rect, look::radius(rect.height() / 2.0), fill);
            let ink = if idle { theme::alpha(look::muted(), 0.4) } else { look::label() };
            widgets::icon(p, rect.center(), if next { icons::CARET_DOWN } else { icons::CARET_UP }, 20.0, ink);
            if next {
                let font = look::font(12.5, weight::MEDIUM);
                p.text(pos2(rect.right() - 14.0, rect.center().y), Align2::RIGHT_CENTER, format!("{}/{}", f.page + 1, f.pages), font, look::muted());
            }
        }
        Look::SocialButton(which) => {
            let (icon, words) = which.words();
            let primary = matches!(which, SocialButton::Write);
            let (fill, ink) = if idle {
                (look::TILE, theme::alpha(look::muted(), 0.45))
            } else if primary {
                (if pressed { theme::mix(look::accent(), Color32::BLACK, 0.25) } else if hovered { theme::mix(look::accent(), Color32::WHITE, 0.15) } else { look::accent() }, look::on_accent())
            } else {
                (if pressed { look::TILE_DOWN } else if hovered { look::TILE_HOVER } else { look::TILE }, look::label())
            };
            p.rect_filled(rect, look::radius(rect.height() / 2.0), fill);
            let (words, font) = fitted(p, words, 16.0, weight::SEMIBOLD, rect.width() - 52.0, 12.0);
            let wide = p.layout_no_wrap(words.clone(), font.clone(), ink).size().x;
            let start = rect.center().x - (wide + 26.0) / 2.0;
            widgets::icon(p, pos2(start + 9.0, rect.center().y), icon, 18.0, ink);
            p.text(pos2(start + 26.0, rect.center().y), Align2::LEFT_CENTER, words, font, ink);
        }
        Look::SocialWith => {
            let words = if f.with_invite { tr("A message goes with an invite") } else { tr("A message goes with an invite request") };
            let fill = if pressed { look::TILE_DOWN } else if hovered { look::TILE_HOVER } else { look::TILE };
            p.rect_filled(rect, look::radius(rect.height() / 2.0), fill);
            let font = look::font(13.0, weight::MEDIUM);
            widgets::icon(p, pos2(rect.left() + 16.0, rect.center().y), icons::ARROWS_OUT, 14.0, look::muted());
            p.text(pos2(rect.left() + 30.0, rect.center().y), Align2::LEFT_CENTER, fit(p, words, &font, rect.width() - 40.0), font, look::label());
        }
        _ => {}
    }
}

/// What the caption says of the page's parts.
pub fn caption(action: Action, facts: &Facts) -> Option<(String, String)> {
    let f = &facts.social;
    let name = f.head.0.clone();
    Some(match action {
        Action::Social => (tr(TITLE).into(), tr(OPEN_WHY).into()),
        Action::SocialPick(SocialKey::N4n0) => ("N4N0".into(), tr("Your assistant: ask it anything.").into()),
        Action::SocialPick(SocialKey::Room) => (tr("In your instance").into(), tr("Who is here, and where you met them before.").into()),
        Action::SocialPick(_) => (tr("Open their conversation").into(), String::new()),
        Action::SocialBoop => (tr("Boop").into(), tr!("A boop for {name}, through VRChat.", name = name)),
        Action::SocialInvite => (tr("Invite").into(), tr!("Invites {name} into your instance.", name = name)),
        Action::SocialRequest => (tr("Invite request").into(), tr!("Asks {name} for an invite.", name = name)),
        Action::SocialWrite => (tr("Write").into(), tr("Opens the keyboard: what you type goes with an invite or an invite request (64 characters), or to N4N0.").into()),
        Action::SocialInstances(_) => (tr("Instances").into(), tr!("Where {name} was, from what this computer saw.", name = name)),
        Action::SocialWith(_) => (tr("What a message goes with").into(), tr("An invite request, or an invite into your instance.").into()),
        Action::SocialPage(_) => (tr("More people").into(), String::new()),
        _ => return None,
    })
}

/// The quick menu's row over Now playing: faces, More, the field and its microphone, in its own `w` x `h`.
pub fn wing_items(w: f32, h: f32, facts: &Facts) -> Vec<Item> {
    let mut out = Vec::new();
    let top = h * 0.44;
    let d = top - 4.0;
    let mut x = 2.0;
    for (i, (key, _)) in facts.social.wing.iter().enumerate() {
        if i == 1 {
            x += 8.0;
        }
        out.push(Item { action: Action::SocialOpen(*key), rect: r(x, 0.0, d, d), look: Look::WingSocialFace(i) });
        x += d + 4.0;
    }
    out.push(Item { action: Action::Social, rect: r(w - d - 2.0, 0.0, d, d), look: Look::WingSocialMore });
    let field_h = h - top;
    out.push(Item { action: Action::SocialWrite, rect: r(0.0, top, w - field_h - 4.0, field_h), look: Look::WingSocialField });
    out.push(Item { action: Action::Talk, rect: r(w - field_h, top, field_h, field_h), look: Look::WingSocialMic });
    out
}

/// One part of the quick menu's row.
pub fn draw_wing(p: &Painter, item: &Item, facts: &Facts, hovered: bool, pressed: bool) {
    let rect = item.rect;
    let fill = if pressed { look::TILE_DOWN } else if hovered { look::TILE_HOVER } else { look::TILE };
    match item.look {
        Look::WingSocialFace(i) => {
            let Some((key, name)) = facts.social.wing.get(i) else { return };
            face(p, rect.center(), rect.width() / 2.0 * if hovered { 1.0 } else { 0.94 }, *key, name);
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
            p.rect_filled(rect, look::radius(rect.height() / 2.0), fill);
            // Its words whole, smaller where the wing is narrow (the owner's mockup).
            let room = rect.width() - rect.height() * 0.7;
            let (words, font) = fitted(p, tr("Ask N4N0 / Message friend"), (rect.height() * 0.4).min(13.0), weight::MEDIUM, room, 8.0);
            p.text(pos2(rect.left() + rect.height() * 0.4, rect.center().y), Align2::LEFT_CENTER, words, font, look::muted());
        }
        Look::WingSocialMic => {
            p.circle_filled(rect.center(), rect.height() / 2.0, fill);
            widgets::icon(p, rect.center(), icons::MICROPHONE, rect.height() * 0.5, look::label());
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_core::launcher::{LauncherState, Status};

    const ME: &str = "usr_cccccccc-cccc-cccc-cccc-cccccccccccc";

    fn snap(friends: usize, online: usize) -> Snapshot {
        let mut s = Snapshot::new(Default::default());
        let mut l = LauncherState { source: Source::SignedIn { user_id: ME.into(), name: "Me".into() }, ..Default::default() };
        for i in 0..friends {
            let presence = if i < online { Presence::InGame } else { Presence::Offline };
            l.friends.push(Friend { id: format!("usr_00000000-0000-4000-8000-{i:012}"), name: format!("Friend {i:02}"), presence, status: Status::Active, ..Default::default() });
        }
        s.launcher.set(l);
        s
    }

    #[test]
    fn n4n0_comes_first_then_people_a_page_at_a_time() {
        let s = snap(30, 20);
        let f = facts(&s, &SocialState::default(), 0);
        assert_eq!(f.rows[0].key, SocialKey::N4n0);
        assert!(f.rows[0].lit, "N4N0's open when nothing else is");
        assert_eq!(f.rows.len(), ROWS);
        assert_eq!(f.pages, 21usize.div_ceil(ROWS), "N4N0 and the 20 online");
        let last = facts(&s, &SocialState { page: 99, ..Default::default() }, 0);
        assert_eq!(last.page, last.pages - 1, "a page past the end is the last");
        let facts_of = Facts { sheet: Some(Sheet::Social), social: f.clone(), ..Facts::default() };
        let laid = items(&facts_of);
        assert!(laid.iter().any(|i| i.action == Action::SocialPage(true)));
        assert!(laid.iter().all(|i| i.rect.bottom() <= 576.0 && i.rect.right() <= 1024.0), "on the page");
        // Laser-sized rows and buttons.
        assert!(laid.iter().filter(|i| matches!(i.look, Look::SocialRow(_) | Look::SocialButton(_))).all(|i| i.rect.height() >= 44.0));
    }

    #[test]
    fn a_friend_s_buttons_say_what_can_go_now() {
        let mut s = snap(3, 3);
        let id = s.launcher.friends[1].id.clone();
        let key = SocialKey::Person(share_sheet::person_key(&id));
        let f = facts(&s, &SocialState { open: key, ..Default::default() }, 0);
        assert_eq!(f.head.0, "Friend 01");
        assert!(f.can_boop && f.can_request && !f.can_invite, "no instance: no invite");
        let laid = items(&Facts { sheet: Some(Sheet::Social), social: f, ..Facts::default() });
        assert!(laid.iter().any(|i| i.action == Action::SocialBoop));
        assert!(!laid.iter().any(|i| i.action == Action::SocialInvite), "greyed, not pressable");
        // Signed out of VRChat: nothing goes.
        let mut l = (*s.launcher).clone();
        l.source = Source::Nothing;
        s.launcher.set(l);
        let f = facts(&s, &SocialState { open: key, ..Default::default() }, 0);
        assert!(!f.can_boop && !f.can_write);
    }

    #[test]
    fn the_quick_menu_row_has_n4n0_three_faces_the_field_and_talk() {
        let s = snap(10, 10);
        let f = facts(&s, &SocialState::default(), 0);
        assert_eq!(f.wing.len(), 4);
        assert_eq!(f.wing[0].0, SocialKey::N4n0);
        let laid = wing_items(162.0, 66.0, &Facts { social: f, ..Facts::default() });
        assert!(laid.iter().any(|i| i.action == Action::SocialWrite));
        assert!(laid.iter().any(|i| i.action == Action::Talk));
        assert!(laid.iter().all(|i| i.rect.right() <= 162.0 + 0.1 && i.rect.bottom() <= 66.0 + 0.1));
    }

    #[test]
    fn its_words_are_in_every_language() {
        for language in orbiters_i18n::Language::TRANSLATED {
            // ("Social" is "Social" in French, Spanish and Portuguese too.)
            for words in [OPEN_WHY, TILE_LINE] {
                let said = orbiters_i18n::in_language(language, || tr(words).to_string());
                assert!(said != words, "{language:?}: {words}");
            }
        }
    }
}
