//! The card that tells news on the desktop, at the bottom right of the main screen (batch 1222 item 3; batch 1310: Enzo's choice of 27, "Half
//! card, half handle"): left the person, right one large press that does the obvious thing.
//!
//! This is what a card is and says, and what its press does: words and rules, nothing drawn. The controller pushes a [`DesktopNotice`] with
//! each piece of news ([`push`]); `crate::notify_card` shows it, asking here what to write ([`says_of`]) and which handle fits
//! ([`handle_of`]) for as long as it is up: a friend who "came online" a second ago is somewhere the next.
//!
//! - **One press, and only what can be done**: Join where the friend's instance takes the account without asking, else ask for an invite,
//!   else their page; Reply; Boop back; Invite. Where nothing fits there is no handle. It goes through the launcher's own actions
//!   (`controller::notify_press`), as the same press on Home does.
//! - **The rest of the card** opens the page the news is on, × puts it away.
//! - **One card for one thing**: friends whose same alert fires while it is up share it ([`joins`]), the same person's next news takes its
//!   card's place, and at most [`MAX_CARDS`] stand.
//! - A Mac shows the same news in its Notification Center instead ([`mac_says`]).

use crate::controller::notify_sounds::Cue;
use crate::controller::social::own_instance;
use crate::state::Snapshot;
use orbiters_core::launcher::{Action, Friend, Game, InviteKind, LaunchMode, Place, Presence, Rank, Source, Status, Whereabouts};
use orbiters_core::locks::*;
use orbiters_i18n::{fill, mark, tr, tr_ctx, tr_n};
use orbiters_n4n0_core::watches::When;
use orbiters_ui::icons;
#[cfg(not(target_os = "macos"))]
use std::sync::atomic::AtomicU32;
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(target_os = "macos")]
use std::sync::Arc;
use std::sync::{Condvar, Mutex, OnceLock};

/// How long a card stays (ms); it waits while it is pointed at.
pub const DEFAULT_DURATION_MS: u64 = 6_500;
/// Cards up at once, at most.
pub const MAX_CARDS: usize = 3;
/// Names said on a card of several, and faces shown, at most.
pub const NAMED: usize = 3;

/// What a card is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NotifyKind {
    Message,
    Boop,
    Invite,
    InviteRequest,
    FriendAlert,
    GroupPhoto,
    WantToPlay,
    SentInvite,
    SentRequest,
    /// An automation's words.
    Automation,
    /// What a press on a card asked for did not happen: why.
    Failed,
}

/// Somebody a card is about: their name as it was then (the friends list's is said while they are on it).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Person {
    pub id: String,
    pub name: String,
    /// Their picture's address, for somebody the friends list does not have.
    pub picture: String,
}

impl Person {
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self { id: id.into(), name: name.into(), picture: String::new() }
    }
}

/// A piece of news, as the controller tells it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesktopNotice {
    pub id: u64,
    pub cue: Cue,
    pub kind: NotifyKind,
    pub title: String,
    pub subtitle: String,
    /// The page a press on the card opens (`service::show_page`): `social-user:<id>`, `group:<id>`…
    pub route: String,
    pub duration_ms: u64,
    /// Whom it is about; none for the app's own and a group's.
    pub people: Vec<Person>,
    /// A friend alert's: what came to hold, with the words their status was to have.
    pub when: Option<(When, Option<String>)>,
    /// A group photo's or a "Wants to play"'s own number ([`crate::parts::social_notice`]), which its press names.
    pub number: Option<u64>,
    /// The Settings' sample: its handle is shown and does nothing to anybody.
    pub sample: bool,
}

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

impl DesktopNotice {
    pub fn new(cue: Cue, kind: NotifyKind, title: impl Into<String>, subtitle: impl Into<String>, route: impl Into<String>) -> Self {
        Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            cue,
            kind,
            title: title.into(),
            subtitle: subtitle.into(),
            route: route.into(),
            duration_ms: DEFAULT_DURATION_MS,
            people: Vec::new(),
            when: None,
            number: None,
            sample: false,
        }
    }

    pub fn of(mut self, person: Person) -> Self {
        self.people = vec![person];
        self
    }

    pub fn numbered(mut self, number: u64) -> Self {
        self.number = Some(number);
        self
    }

    /// A friend alert that fired.
    pub fn alert(friend: &str, name: &str, when: When, contains: Option<String>) -> Self {
        let mut n = Self::new(Cue::Other, NotifyKind::FriendAlert, name, happened(when, contains.as_deref()), social_user_route(friend)).of(Person::new(friend, name));
        n.when = Some((when, contains));
        n
    }

    /// Why what was asked for on a card did not happen.
    pub fn failed(why: &str, route: String) -> Self {
        Self::new(Cue::Other, NotifyKind::Failed, tr("That didn't work"), why, route)
    }
}

/// The sample a press on Play in Settings › Sounds shows: a made-up friend's.
pub fn preview_notice(cue: Cue) -> DesktopNotice {
    const FRIEND: &str = "Kite"; // i18n: not shown (a made-up name)
    let (kind, title, line, route) = match cue {
        Cue::Sent => (NotifyKind::SentInvite, tr("Invite sent").to_string(), tr!("Sent to {name}", name = FRIEND), "settings:voice.sounds-sent"),
        Cue::Message => (NotifyKind::Message, FRIEND.into(), tr(STR_NEW_MESSAGE).into(), "settings:voice.sounds-message"),
        Cue::Boop => (NotifyKind::Boop, FRIEND.into(), tr(STR_BOOPED_YOU).into(), "settings:voice.sounds-boop"),
        Cue::GroupPhoto => (NotifyKind::GroupPhoto, tr("Group photo").into(), tr(STR_GROUP_PHOTO_ANNOUNCEMENT).into(), "settings:voice.sounds-group-photo"),
        Cue::WantToPlay => (NotifyKind::WantToPlay, FRIEND.into(), tr(STR_WANTS_TO_PLAY).into(), "settings:voice.sounds-want-to-play"),
        Cue::Other => (NotifyKind::Invite, FRIEND.into(), tr(STR_SENT_INVITE).into(), "settings:voice.sounds-other"),
    };
    let notice = DesktopNotice { sample: true, ..DesktopNotice::new(cue, kind, title, line, route) };
    if cue == Cue::GroupPhoto { notice } else { notice.of(Person::new("", FRIEND)) }
}

// --- What it says ---

/// What came to hold of a friend, their name being beside it.
pub fn happened(when: When, contains: Option<&str>) -> String {
    let on = |status: &str| tr!("Now on {status}", status = status);
    let what: &str = match when {
        When::Online => tr("Came online"),
        When::Offline => tr("Went offline"),
        When::JoinMe => &on(tr_ctx("vrchat status", "Join me")),
        When::Active => &on(tr_ctx("vrchat status", "Online")),
        When::AskMe => &on(tr_ctx("vrchat status", "Ask me")),
        When::Busy => &on(tr_ctx("vrchat status", "Busy")),
        When::InWorld => tr("In a world now"),
        When::Public => tr("In a public world now"),
        When::WithMe => tr("In your world now"),
        When::Any if contains.is_some() => "",
        When::Any => tr("Changed their status"),
    };
    let words = contains.map(|words| tr!("Status says “{words}”", words = words));
    dotted([(!what.is_empty()).then(|| what.to_string()), words])
}

/// What there is of `parts`, one after the other.
fn dotted<const N: usize>(parts: [Option<String>; N]) -> String {
    parts.into_iter().flatten().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" · ")
}

/// "Kite", "Kite and Nova", "Kite, Nova and Juno", "Kite, Nova, Juno and 2 others".
pub fn named(names: &[&str]) -> String {
    let comma = tr(", ");
    match names {
        [] => String::new(),
        [only] => only.to_string(),
        many if many.len() > NAMED => {
            let others = many.len() - NAMED;
            fill(&tr_n("{names} and {count} other", "{names} and {count} others", others as u64), &[("names", &many[..NAMED].join(comma))])
        }
        [first @ .., last] => tr!("{names} and {last}", names = first.join(comma), last = last),
    }
}

/// Somebody's face on a card.
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    pub id: String,
    pub name: String,
    /// Their picture's address; empty: their initial.
    pub picture: String,
    /// Known now: their dot.
    pub status: Option<Status>,
}

/// Whose picture stands on the card.
#[derive(Clone, Debug, PartialEq)]
pub enum Faces {
    People(Vec<Face>),
    /// A group's picture and name.
    Group { picture: String, name: String },
    /// The app's own.
    N4n0,
}

/// What a card shows now.
#[derive(Clone, Debug, PartialEq)]
pub struct Says {
    pub title: String,
    pub line: String,
    /// Before the line.
    pub icon: &'static str,
    /// Lines of it before the card opens.
    pub lines: usize,
    /// The title is one person's name: in their rank's colour.
    pub rank: Option<Rank>,
    pub faces: Faces,
    pub handle: Option<Handle>,
}

/// Where a friend is, in words; none when it is not known or is nowhere.
fn whereabouts(f: &Friend) -> Option<String> {
    if f.presence != Presence::InGame {
        return None;
    }
    match &f.whereabouts {
        Whereabouts::World(p) => Some(p.world_name.clone()).filter(|n| !n.trim().is_empty()),
        Whereabouts::Private => Some(tr("In a private instance").into()),
        Whereabouts::Traveling => Some(tr("Traveling…").into()),
        _ => None,
    }
}

/// A list last on show before the account is back, or one nobody follows, says nothing of now.
fn live(s: &Snapshot) -> bool {
    s.launcher.kept.is_none() && !matches!(s.launcher.source, Source::Database { following: false, .. })
}

fn friends<'a>(n: &DesktopNotice, s: &'a Snapshot) -> Vec<Option<&'a Friend>> {
    n.people.iter().map(|p| s.launcher.friend(&p.id)).collect()
}

/// What `n` says as things are in `s`.
pub fn says_of(n: &DesktopNotice, s: &Snapshot, now: i64) -> Says {
    let known = friends(n, s);
    let (title, line) = match n.kind {
        NotifyKind::FriendAlert if n.when.is_some() && !n.people.is_empty() => alert_words(n, &known, live(s)),
        // (A group's name may come after its photo.)
        NotifyKind::GroupPhoto => {
            let named = s.social_notice.group_photo.as_ref().filter(|c| Some(c.id) == n.number && !c.group_name.is_empty()).map(|c| c.group_name.clone());
            (named.unwrap_or_else(|| n.title.clone()), n.subtitle.clone())
        }
        _ => (n.title.clone(), n.subtitle.clone()),
    };
    let faces = match n.kind {
        NotifyKind::Automation | NotifyKind::Failed => Faces::N4n0,
        NotifyKind::GroupPhoto => {
            let card = s.social_notice.group_photo.as_ref().filter(|c| Some(c.id) == n.number);
            Faces::Group { picture: card.map(|c| c.group_icon.clone()).unwrap_or_default(), name: title.clone() }
        }
        _ if n.people.is_empty() => Faces::N4n0,
        _ => Faces::People(n.people.iter().zip(&known).take(NAMED).map(|(p, f)| face(p, *f, s)).collect()),
    };
    let own_name = n.people.len() == 1 && !matches!(n.kind, NotifyKind::SentInvite | NotifyKind::SentRequest);
    Says {
        title: if title.trim().is_empty() { tr(STR_FRIEND).to_string() } else { title },
        line,
        icon: icon(n.kind),
        lines: if matches!(n.kind, NotifyKind::Message | NotifyKind::Automation | NotifyKind::Failed) { 2 } else { 1 },
        rank: known.first().copied().flatten().filter(|_| own_name).map(|f| f.look.rank),
        faces,
        handle: handle_of(n, s, now),
    }
}

fn face(p: &Person, f: Option<&Friend>, s: &Snapshot) -> Face {
    let theirs = || s.launcher.invites.iter().find(|i| i.from_id == p.id && !p.id.is_empty()).map(|i| i.from_icon.clone());
    Face {
        id: p.id.clone(),
        name: p.name.clone(),
        picture: f.map(|f| f.look.icon.clone()).filter(|u| !u.is_empty()).or_else(|| Some(p.picture.clone()).filter(|u| !u.is_empty())).or_else(theirs).unwrap_or_default(),
        status: f.filter(|_| live(s)).map(|f| if f.presence == Presence::Offline { Status::Offline } else { f.status }),
    }
}

/// A friend alert's title and line: whom, what happened, and where they are by now.
fn alert_words(n: &DesktopNotice, known: &[Option<&Friend>], live: bool) -> (String, String) {
    let names: Vec<&str> = n.people.iter().map(|p| p.name.as_str()).collect();
    let (when, contains) = n.when.clone().unwrap_or((When::Any, None));
    let what = happened(when, contains.as_deref());
    let title = named(&names);
    if !live || when == When::Offline {
        return (title, what);
    }
    let at: Vec<Option<String>> = known.iter().map(|f| f.and_then(whereabouts)).collect();
    if let [only] = &at[..] {
        // (Where they are is the news itself: said once, as what it is.)
        let place = only.clone().filter(|_| when != When::WithMe);
        return (title, dotted([Some(what), place]));
    }
    // Several: the world most of them share.
    let worlds: Vec<(&str, &str)> = known.iter().flatten().filter_map(|f| match &f.whereabouts {
        Whereabouts::World(p) if f.presence == Presence::InGame && !p.world_name.trim().is_empty() => Some((p.instance_id.as_str(), p.world_name.as_str())),
        _ => None,
    }).collect();
    let most = worlds.iter().map(|w| (worlds.iter().filter(|o| o.0 == w.0).count(), w.1)).max_by_key(|m| m.0).filter(|m| m.0 > 1);
    let shared = most.map(|(many, world)| if many == names.len() {
        tr!("All in {world}", world = world)
    } else {
        fill(&tr_n("{count} in {world}", "{count} in {world}", many as u64), &[("world", world)])
    });
    (title, dotted([Some(what), shared]))
}

fn icon(kind: NotifyKind) -> &'static str {
    match kind {
        NotifyKind::Message => icons::CHAT_CIRCLE_TEXT,
        NotifyKind::Boop => icons::HAND_WAVING,
        NotifyKind::Invite => icons::PAPER_PLANE_TILT,
        NotifyKind::InviteRequest => icons::ENVELOPE_SIMPLE,
        NotifyKind::FriendAlert => icons::BELL,
        NotifyKind::GroupPhoto => icons::CAMERA,
        NotifyKind::WantToPlay => icons::GAME_CONTROLLER,
        NotifyKind::SentInvite | NotifyKind::SentRequest => icons::CHECK_CIRCLE,
        NotifyKind::Automation => icons::MAGIC_WAND,
        NotifyKind::Failed => icons::WARNING_CIRCLE,
    }
}

// --- What its press does ---

/// What a press on the handle does (`controller::notify_press`).
#[derive(Clone, Debug, PartialEq)]
pub enum Does {
    /// Opens a page.
    Open(String),
    /// The launcher's own action; `then` once it went through (the request or the boop it answers is put away, as Home's row does).
    Launcher { action: Action, then: Option<Action> },
    /// A press on the group photo's or the "Wants to play" card.
    Notice(crate::parts::social_notice::SocialNoticeCommand),
    /// The Settings' sample.
    Nothing,
}

/// The one large press on the right of a card.
#[derive(Clone, Debug, PartialEq)]
pub struct Handle {
    pub label: &'static str,
    pub icon: &'static str,
    pub does: Does,
}

impl Handle {
    fn new(label: &'static str, icon: &'static str, does: Does) -> Option<Self> {
        Some(Self { label, icon, does })
    }
}

/// `action` as pressed on the list of the account on show.
fn bound(s: &Snapshot, action: Action) -> Action {
    match &s.launcher.source {
        Source::SignedIn { user_id, .. } if !user_id.is_empty() => Action::As { account: user_id.clone(), action: Box::new(action) },
        _ => action,
    }
}

/// VRChat can be started, or sent somewhere.
fn plays(s: &Snapshot) -> bool {
    s.launcher.possible.play && !matches!(s.launcher.game, Game::NotInstalled | Game::NoEngine)
}

fn runs(s: &Snapshot) -> bool {
    matches!(s.launcher.game, Game::Running(_) | Game::Starting(_))
}

/// Into `place` by the launcher's own ways: the VRChat that runs or starts is sent there, else one starts in it.
pub fn join_action(s: &Snapshot, place: Place) -> Action {
    match s.launcher.game {
        Game::Running(mode) | Game::Starting(mode) => Action::JoinRunning { mode, destination: place },
        _ => Action::Play { mode: s.settings.launch.mode_again(), destination: Some(place) },
    }
}

fn join(s: &Snapshot, place: Place) -> Option<Handle> {
    Handle::new(tr("Join"), icons::SIGN_IN, Does::Launcher { action: bound(s, join_action(s, place)), then: None })
}

fn profile(id: &str) -> Option<Handle> {
    if id.is_empty() {
        return None;
    }
    Handle::new(tr("Profile"), icons::USER_CIRCLE, Does::Open(social_user_route(id)))
}

/// The place `f` is in when it takes the account without asking and the account is not there already.
fn open_place(f: &Friend, s: &Snapshot) -> Option<Place> {
    let Whereabouts::World(place) = &f.whereabouts else { return None };
    let there = format!("{}:{}", place.world_id, place.instance_id);
    (plays(s) && live(s) && crate::controller::friend_watch::can_join(f, s) && own_instance(s).as_deref() != Some(there.as_str())).then(|| place.clone())
}

/// The handle of `n` as things are in `s` at `now` (seconds): only what the app can do then, or none.
pub fn handle_of(n: &DesktopNotice, s: &Snapshot, now: i64) -> Option<Handle> {
    use crate::parts::social_notice::SocialNoticeCommand;
    let reply = |does| Handle::new(tr_ctx("press", "Reply"), icons::CHAT_CIRCLE_TEXT, does);
    let boop = |does| Handle::new(tr("Boop back"), icons::HAND_WAVING, does);
    let invite = |does| Handle::new(tr_ctx("press", "Invite"), icons::USER_PLUS, does);
    let to_photo = |does| Handle::new(tr("Invite me"), icons::SIGN_IN, does);
    if n.sample {
        return match n.kind {
            NotifyKind::Message => reply(Does::Nothing),
            NotifyKind::Boop => boop(Does::Nothing),
            NotifyKind::Invite => Handle::new(tr("Join"), icons::SIGN_IN, Does::Nothing),
            NotifyKind::GroupPhoto => to_photo(Does::Nothing),
            NotifyKind::WantToPlay | NotifyKind::InviteRequest => invite(Does::Nothing),
            _ => None,
        };
    }
    let who = n.people.first().map_or("", |p| p.id.as_str());
    let friend = s.launcher.friend(who);
    match n.kind {
        NotifyKind::Message => reply(Does::Open(n.route.clone())),
        NotifyKind::Boop => {
            let ready = friend.is_some_and(|f| f.boop_ready_at.is_none_or(|at| at <= now));
            if !(s.launcher.possible.boop && ready) {
                return None;
            }
            // (The boop it answers goes from Home's list, as it does when it is answered there.)
            let answered = s.launcher.boops.iter().filter(|b| b.from_id == who).max_by_key(|b| b.received_at).map(|b| b.id.clone());
            let action = bound(s, Action::Boop { to: who.to_string(), emoji: None });
            boop(Does::Launcher { action, then: answered.map(|id| bound(s, Action::Dismiss { id })) })
        }
        NotifyKind::Invite => {
            let theirs = s.launcher.invites.iter().filter(|i| i.from_id == who && i.kind == InviteKind::Invite).max_by_key(|i| i.received_at);
            let id = theirs.filter(|_| plays(s) && live(s))?.id.clone();
            let action = match s.launcher.game {
                Game::Running(mode) | Game::Starting(mode) => Action::AcceptInviteRunning { invite: id, mode },
                _ => Action::AcceptInvite { invite: id, mode: mode_of(s) },
            };
            Handle::new(tr("Join"), icons::SIGN_IN, Does::Launcher { action: bound(s, action), then: None })
        }
        NotifyKind::InviteRequest => {
            if !(s.launcher.possible.invites && own_instance(s).is_some() && !who.is_empty()) {
                return None;
            }
            let answered = s.launcher.invites.iter().filter(|i| i.from_id == who && i.kind == InviteKind::Request).max_by_key(|i| i.received_at).map(|i| i.id.clone());
            let action = bound(s, Action::Invite { to: who.to_string(), message: None });
            invite(Does::Launcher { action, then: answered.map(|id| bound(s, Action::Dismiss { id })) })
        }
        NotifyKind::GroupPhoto => {
            let up = s.social_notice.group_photo.as_ref().filter(|c| Some(c.id) == n.number && c.pressable())?;
            to_photo(Does::Notice(SocialNoticeCommand::GroupPhotoInviteMe { id: up.id }))
        }
        NotifyKind::WantToPlay => {
            let up = s.social_notice.want_to_play.as_ref().filter(|c| Some(c.id) == n.number && c.pressable() && c.can_invite)?;
            invite(Does::Notice(SocialNoticeCommand::WantToPlayAct { id: up.id }))
        }
        NotifyKind::FriendAlert if n.people.len() > 1 => {
            // Several: to the place they share, when all of them are in it.
            let places: Vec<Place> = friends(n, s).into_iter().map(|f| open_place(f?, s)).collect::<Option<_>>()?;
            let first = places.first()?;
            places.iter().all(|p| (&p.world_id, &p.instance_id) == (&first.world_id, &first.instance_id)).then(|| join(s, first.clone()))?
        }
        NotifyKind::FriendAlert => {
            let f = friend.filter(|f| f.presence != Presence::Offline)?;
            if let Some(place) = open_place(f, s) {
                return join(s, place);
            }
            let there = matches!(&f.whereabouts, Whereabouts::World(p) if own_instance(s).as_deref() == Some(format!("{}:{}", p.world_id, p.instance_id).as_str()));
            if there {
                return None;
            }
            let asks = f.presence == Presence::InGame && live(s) && s.launcher.possible.request_invite && f.request_ready_at.is_none_or(|at| at <= now);
            if asks {
                let action = bound(s, Action::RequestInvite { to: f.id.clone() });
                return Handle::new(tr("Ask for an invite"), icons::ENVELOPE_SIMPLE, Does::Launcher { action, then: None });
            }
            profile(&f.id)
        }
        NotifyKind::SentInvite | NotifyKind::SentRequest | NotifyKind::Automation | NotifyKind::Failed => None,
    }
}

/// How VRChat starts for an invite: in the headset while SteamVR runs for it.
fn mode_of(s: &Snapshot) -> LaunchMode {
    if s.steamvr.running && !s.n4n0.desktop_mode { LaunchMode::Vr } else { LaunchMode::Desktop }
}

// --- One card for one thing ---

/// Whether `new` belongs on the card of `up`, and does so: another friend whose same alert fires, or the next news of the same person or
/// page. `up` is then what the card shows.
pub fn joins(up: &mut DesktopNotice, new: &DesktopNotice) -> bool {
    if up.sample != new.sample {
        return false;
    }
    let alerts = up.kind == NotifyKind::FriendAlert && new.kind == NotifyKind::FriendAlert && !up.people.is_empty() && !new.people.is_empty();
    if alerts {
        let same = up.when == new.when;
        if same {
            for p in &new.people {
                match up.people.iter_mut().find(|q| q.id == p.id) {
                    Some(known) => *known = p.clone(),
                    None => up.people.push(p.clone()),
                }
            }
            if up.people.len() > 1 {
                // Where their own rows are: no one conversation is the card's.
                up.route = FRIENDS.into();
            }
            return true;
        }
        // Another alert of the one person it is about: the newer one is what holds.
        if up.people.len() == 1 && new.people.len() == 1 && up.people[0].id == new.people[0].id {
            *up = DesktopNotice { id: up.id, ..new.clone() };
            return true;
        }
        return false;
    }
    if up.route == new.route && up.kind == new.kind {
        *up = DesktopNotice { id: up.id, ..new.clone() };
        return true;
    }
    false
}

/// The page with the friends list, where several people's news is.
pub const FRIENDS: &str = "page:Home"; // i18n: not shown (a page's name)

// --- Between the controller, which has the news, and the thread that shows it ---

struct Bus {
    queue: Mutex<Vec<DesktopNotice>>,
    wake: Condvar,
    /// The thread cards are up on (0: none), woken out of its messages when one more comes.
    #[cfg(not(target_os = "macos"))]
    showing: AtomicU32,
    #[cfg(test)]
    captured: Mutex<Vec<DesktopNotice>>,
}

static BUS: OnceLock<Bus> = OnceLock::new();

fn bus() -> &'static Bus {
    BUS.get_or_init(|| Bus {
        queue: Mutex::new(Vec::new()),
        wake: Condvar::new(),
        #[cfg(not(target_os = "macos"))]
        showing: AtomicU32::new(0),
        #[cfg(test)]
        captured: Mutex::new(Vec::new()),
    })
}

/// Emits a desktop notification card to the bottom-right popup host.
/// In unit tests, records the emitted payload for assertions without creating any OS window.
pub fn push(notice: DesktopNotice) {
    let b = bus();
    #[cfg(test)]
    {
        b.captured.locked().push(notice);
        return;
    }
    #[cfg(not(test))]
    {
        b.queue.locked().push(notice);
        b.wake.notify_all();
        #[cfg(windows)]
        wake_showing(b);
    }
}

#[cfg(all(windows, not(test)))]
fn wake_showing(b: &Bus) {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_APP};
    let thread = b.showing.load(Ordering::Acquire);
    if thread != 0 {
        // SAFETY: a message to a thread of ours; one that has just ended is refused, and the next wait takes the news.
        let _ = unsafe { PostThreadMessageW(thread, WM_APP, WPARAM(0), LPARAM(0)) };
    }
}

/// Waits until there is news, leaving it where it is.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn wait_for_news() {
    let b = bus();
    let mut q = b.queue.locked();
    while q.is_empty() {
        q = b.wake.wait_locked(q);
    }
}

/// The news that came, taken.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn take_news() -> Vec<DesktopNotice> {
    std::mem::take(&mut *bus().queue.locked())
}

/// Cards are up on `thread` from now on (0: no more).
#[cfg(not(target_os = "macos"))]
#[cfg_attr(not(windows), allow(dead_code))]
pub fn showing_on(thread: u32) {
    bus().showing.store(thread, Ordering::Release);
}

/// A look at the real windows: `notice` for the thread that shows them, which tests never start.
#[cfg(test)]
#[cfg_attr(not(windows), allow(dead_code))]
pub fn tell(notice: DesktopNotice) {
    bus().queue.locked().push(notice);
}

/// Tests: the cards told since the last call that are `mine`, taken: tests run side by side, each with its own names.
#[cfg(test)]
pub fn take_captured(mine: impl Fn(&DesktopNotice) -> bool) -> Vec<DesktopNotice> {
    bus().captured.locked().extract_if(.., |n| mine(n)).collect()
}

/// A Mac (batch 1221 UI pass): the same news in its Notification Center, as the app's own; a click opens the window on the news' page. No
/// card of ours is drawn over another app there.
#[cfg(target_os = "macos")]
pub fn start_mac(open_route: Arc<dyn Fn(String) + Send + Sync>) {
    if cfg!(test) {
        return;
    }
    crate::system_notice::route_clicks(open_route);
    let spawned = std::thread::Builder::new().name("desktop-notify".into()).spawn(mac_host); // i18n: not shown (thread name)
    if let Err(e) = spawned {
        log_warn!("desktop notify host: {e}", e = e); // i18n: not shown (log)
    }
}

/// What a Mac's Notification Center shows of `notice`: its title and line, or nothing. A friend alert is already the system's
/// own notification there (`controller::friend_watch`), and a confirmation of the person's own send stays in the window that
/// sent it: a Mac keeps every notification in its list, and "Invite sent" is not news.
#[cfg_attr(not(any(test, target_os = "macos")), allow(dead_code))]
pub fn mac_says(notice: &DesktopNotice) -> Option<(&str, &str)> {
    match notice.kind {
        NotifyKind::FriendAlert | NotifyKind::Automation | NotifyKind::SentInvite | NotifyKind::SentRequest | NotifyKind::Failed => None,
        NotifyKind::Message | NotifyKind::Boop | NotifyKind::Invite | NotifyKind::InviteRequest | NotifyKind::GroupPhoto | NotifyKind::WantToPlay => {
            Some((notice.title.as_str(), notice.subtitle.as_str()))
        }
    }
}

/// A Mac's host: each notice pushed, given to Notification Center quietly (its sound was the app's own, already played).
#[cfg(target_os = "macos")]
fn mac_host() {
    let b = bus();
    loop {
        let batch: Vec<DesktopNotice> = {
            let mut q = b.queue.locked();
            while q.is_empty() {
                q = b.wake.wait_locked(q);
            }
            q.drain(..).collect()
        };
        for notice in batch {
            if let Some((title, line)) = mac_says(&notice) {
                if let Err(e) = crate::system_notice::show_routed(title, line, &notice.route) {
                    orbiters_core::log_info!("desktop notify: the notification was not shown ({e})", e = e); // i18n: not shown (the log)
                }
            }
        }
    }
}

/// Route helper for a friend conversation in Social.
pub fn social_user_route(user_id: &str) -> String {
    if user_id.is_empty() {
        FRIENDS.into()
    } else {
        format!("social-user:{user_id}")
    }
}

/// Route helper for a VRChat group (opens Home › Groups, or that group if known).
pub fn group_route(group_id: &str) -> String {
    if group_id.is_empty() {
        "page:Groups".into()
    } else {
        format!("group:{group_id}")
    }
}

/// Translation markers kept in the i18n catalog for notification card copy.
pub const STR_FRIEND: &str = mark("Friend");
pub const STR_NEW_MESSAGE: &str = mark("New message");
pub const STR_SENT_PICTURE: &str = mark("Sent a picture");
pub const STR_BOOPED_YOU: &str = mark("Booped you");
pub const STR_SENT_INVITE: &str = mark("Sent you an invite");
pub const STR_REQUESTED_INVITE: &str = mark("Requested an invite");
pub const STR_FRIEND_ALERT: &str = mark("Friend alert");
pub const STR_INVITE_REQUEST_SENT: &str = mark("Invite request sent");
pub const STR_GROUP_PHOTO_ANNOUNCEMENT: &str = mark("Group photo announcement");
pub const STR_WANTS_TO_PLAY: &str = mark("Wants to play with you");

/// A card's press that did not go through, by its notice's own number: said on the card's place once it is known ([`crate::controller`]).
static PRESSED: Mutex<Vec<u64>> = Mutex::new(Vec::new());

/// The group photo's or the "Wants to play" card `number` was pressed on its desktop card.
pub fn pressed(number: u64) {
    let mut all = PRESSED.locked();
    all.push(number);
    let old = all.len().saturating_sub(8);
    all.drain(..old);
}

/// Whether it was, once.
pub fn was_pressed(number: u64) -> bool {
    let mut all = PRESSED.locked();
    let at = all.iter().position(|n| *n == number);
    at.map(|at| all.remove(at)).is_some()
}

#[cfg(test)]
#[path = "desktop_notify_tests.rs"]
mod tests;
