//! Public Avatars (batch 1201 E, `docs/public-avatars.md`): the service's side of the gallery the window's Home and the
//! menus' All tools open. It asks the avatar databases ([`orbiters_core::avatar_search`], one searcher for the app, so the
//! window and the menus share its pacing and what it keeps) and VRChat's featured avatars, and it puts an avatar on when the
//! person presses Equip, and only then: VRChat is asked first whether the avatar is public (one VRChat no longer lists as
//! public is hidden from every search from then on), then the avatar is put on the way the app always does
//! ([`Controller::avatar_gun_wear`]: VRChat's API with the person's sign-in, held as done once VRChat names it, OSC's
//! `/avatar/change` if VRChat did not follow). Nothing is sent from the account but that one selection.
//!
//! With nobody signed in to VRChat here and VRChat playing, OSC's `/avatar/change` is the only way ([`Route::Osc`]): nothing is
//! asked of VRChat's API, so nothing is known of the avatar beforehand, and VRChat not following says nothing of it either.

use super::{Controller, Shared};
use orbiters_core::avatar_search::Searcher;
use orbiters_core::locks::*;
use orbiters_core::vrchat_source::Source;
use orbiters_i18n::{mark, tr};
use serde::{Deserialize, Serialize};
use std::sync::{Mutex, OnceLock};

/// A press of the gallery (defined beside the link that carries it: `layers`).
pub use crate::ipc::PublicAvatarsCommand as Command;

/// What the state carries of it, defined below the service (`layers`), the same here.
pub use crate::parts::public_avatars::{Status, Pressed, Equip, EquipState, Favorites, FavoriteSaid, FavoriteGroup, Star, Route, Why, Worn, SIGN_IN, GATED, NOT_RUNNING, NOT_LOADED, OTHER_ACCOUNT, CAPTURING, NOT_PUBLIC, DID_NOT_FOLLOW, NOT_ALLOWED, NO_PC_BUILD};

/// How Equip goes now, else why it cannot: VRChat's sign-in here; VRChat not running (the account's avatar is chosen for
/// its next start, batch 1216 [14]), or running with that very account (its own log says who plays); no 3D picture being
/// taken. With no sign-in here, VRChat playing: over OSC alone, unless that is off.
pub fn route(snap: &crate::state::Snapshot) -> Result<Route, Why> {
    let w = &snap.vrchat.world;
    let playing = w.local_player.as_ref().and_then(|me| w.players.iter().find(|(_, n)| *n == me).map(|(id, _)| id));
    let capturing = snap.is_capturing() || snap.capture.state == crate::state::CaptureState::Stopping;
    let Some(user) = snap.vrchat_login.user.as_ref().filter(|_| snap.vrchat_login.allowed) else {
        return if !snap.vrchat.running {
            Err(if snap.vrchat_login.allowed { Why::SignIn } else { Why::Gated })
        } else if playing.is_none() {
            Err(Why::NotLoaded)
        } else if capturing {
            Err(Why::Capturing)
        } else {
            crate::osc_off::osc_off_of(snap).map_or(Ok(Route::Osc), |off| Err(Why::OscOff(off)))
        };
    };
    if snap.vrchat_login.acting_user().is_none() {
        return Err(if snap.vrchat_login.through.as_ref().is_some_and(|t| t.acts == super::vrchat_login::Acts::Unknown) { Why::Checking } else { Why::Elsewhere });
    }
    if !snap.vrchat.running {
        return Ok(Route::Closed);
    }
    let Some(playing) = playing else { return Err(Why::NotLoaded) };
    if *playing != user.id {
        return Err(Why::OtherAccount);
    }
    if capturing {
        return Err(Why::Capturing);
    }
    Ok(Route::InGame)
}

/// Whether Equip can be pressed now, else why not ([`route`]).
pub fn ready(snap: &crate::state::Snapshot) -> Result<(), Why> {
    route(snap).map(drop)
}

/// The VRChat account Equip is for, by name, when this computer uses several VRChat profiles (`docs/vrchat-accounts.md`:
/// a nonzero profile on Home's choice, or one that runs); else none, and nothing names it.
pub fn account_named(snap: &crate::state::Snapshot) -> Option<String> {
    let user = snap.vrchat_login.user.as_ref()?;
    let running = snap.vrchat.runs.iter().filter(|r| r.profile_known).map(|r| r.profile);
    orbiters_core::vrchat_launch::several(snap.settings.launch.profiles.keys().copied(), running).then(|| user.display_name.clone()).filter(|n| !n.trim().is_empty())
}

/// Why, from what VRChat answered.
fn why_of(e: &anyhow::Error) -> Why {
    use orbiters_core::vrchat_api::Error;
    log_info!("public avatars: {e:#}", e = e); // i18n: not shown (a log's line)
    match e.downcast_ref::<Error>() {
        Some(Error::RateLimited(wait)) => Why::RateLimited { seconds: wait.as_secs().max(1) },
        Some(Error::Unauthorized | Error::Disabled) => Why::SignIn,
        Some(Error::NotThrough) => Why::Elsewhere,
        Some(Error::NotFound) => Why::NotAllowed,
        Some(Error::Refused(_, m)) if !m.trim().is_empty() => Why::Failed(m.clone()),
        _ => Why::Failed(e.to_string()),
    }
}

/// [`why_of`] a press of Equip. A failure of no known kind is a report, with VRChat's own kind of error in it (60084 said "another failure, on
/// the line before"); no answer in time, the connection's or VRChat's, is said to the person and is none.
fn not_equipped(e: &anyhow::Error) -> Why {
    let why = why_of(e);
    if matches!(why, Why::Failed(_)) && !super::streak::vrchat_unanswered(e) {
        log_warn!("public avatars: not equipped: {e:#}", e = e); // i18n: not shown (a log's line)
    }
    why
}

/// The app's one searcher of the avatar databases.
pub(crate) fn searcher() -> &'static Mutex<Searcher> {
    static SEARCHER: OnceLock<Mutex<Searcher>> = OnceLock::new();
    SEARCHER.get_or_init(|| {
        #[cfg(test)]
        {
            // Tests reach no database: a searcher with no contact asks none.
            Mutex::new(Searcher::new(std::sync::Arc::new(Unreachable), None, false))
        }
        #[cfg(not(test))]
        {
            Mutex::new(Searcher::default())
        }
    })
}

/// How long an avatar's details are kept (its record, its builds' sizes).
const DETAILS_KEEP: std::time::Duration = std::time::Duration::from_secs(1800);

/// One avatar's details: VRChat's record now (`/avatars/{id}`), and what VRChat measured of each current build's file
/// (`/analysis/{file}/{version}`: sizes, counts), each asked at the client's pace; kept half an hour. None: not public, or
/// gone. A build whose measure cannot be had keeps its sizes unknown.
pub(super) fn details(source: &orbiters_core::vrchat_source::Source, id: &str) -> anyhow::Result<Option<orbiters_core::avatar_search::Details>> {
    use orbiters_core::avatar_search::Details;
    type Kept = std::collections::HashMap<String, (std::time::Instant, Option<Details>)>;
    static KEPT: OnceLock<Mutex<Kept>> = OnceLock::new();
    let kept = KEPT.get_or_init(Default::default);
    if let Some((at, d)) = kept.locked().get(id) {
        if at.elapsed() < DETAILS_KEEP {
            return Ok(d.clone());
        }
    }
    let details = match source.avatar_now(id)? {
        Some(a) => Details::from_vrchat(&a),
        None => None,
    };
    let details = details.map(|mut d| {
        let current: Vec<usize> = d.builds.iter().enumerate().filter(|(_, b)| b.variant != "security").map(|(i, _)| i).collect();
        let mut seen = Vec::new();
        for i in current {
            let b = &d.builds[i];
            if seen.contains(&(b.platform, b.variant.clone())) {
                continue;
            }
            seen.push((b.platform, b.variant.clone()));
            let Some((file, version)) = b.file.clone() else { continue };
            match source.file_analysis(&file, version) {
                Ok(Some(a)) => d.measured(i, &a),
                Ok(None) => {}
                // A rate limit: the rest stay unknown for now.
                Err(e) if matches!(e.downcast_ref::<orbiters_core::vrchat_api::Error>(), Some(orbiters_core::vrchat_api::Error::RateLimited(_))) => break,
                Err(_) => {}
            }
        }
        d
    });
    let mut kept = kept.locked();
    if kept.len() >= 256 {
        kept.clear();
    }
    kept.insert(id.to_string(), (std::time::Instant::now(), details.clone()));
    Ok(details)
}

/// VRChat said over OSC that `id` is worn now: N4N0's own record of the avatars worn (Public Avatars' "You wore"), on
/// this computer only. Written only when another avatar is worn.
pub(crate) fn remember_worn(id: &str) {
    static LAST: Mutex<Option<String>> = Mutex::new(None);
    {
        let mut last = LAST.locked();
        if last.as_deref() == Some(id) {
            return;
        }
        *last = Some(id.to_string());
    }
    if cfg!(test) {
        return;
    }
    let (id, now) = (id.to_string(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()));
    std::thread::Builder::new()
        .name("avatars-worn".into())
        .spawn(move || orbiters_core::avatar_history::remember(&orbiters_core::avatar_history::record_path(), &id, None, now))
        .ok();
}

#[cfg(test)]
struct Unreachable;
#[cfg(test)]
impl orbiters_core::avatar_search::Transport for Unreachable {
    fn get(&self, url: &str, _: &str) -> Result<orbiters_core::avatar_search::Answer, String> {
        panic!("a test asked an avatar database: {url}"); // i18n: not shown (a test's failure)
    }
}

impl Controller {
    pub fn public_avatars_command(self: &Shared, command: Command) {
        match command {
            Command::Equip { id, name } => self.public_avatar_equip(id, name, None),
            Command::Undo => {
                let back = self.view().public_avatars.equip.clone().filter(|e| matches!(e.state, EquipState::Worn | EquipState::Chosen) && e.undo_of.is_none());
                if let Some((e, previous)) = back.and_then(|e| e.previous.clone().map(|p| (e, p))) {
                    self.public_avatar_equip(previous.id, previous.name, Some(e.id));
                }
            }
            Command::Favorite { account, avatar, name, group, on } => self.avatar_favorite(account, avatar, name, group, on),
            Command::FavoritesRead { force } => self.avatar_favorites_read(force),
        }
    }

    /// Equip (or Undo, `undo_of` the avatar it goes back from): at once in the game that runs, else chosen for the account's
    /// next start; what happened is shown, with the avatar worn before when known.
    ///
    /// Pressed while another is on its way, this one takes its place: that one asks nothing more, and this one is asked for once it has
    /// ended, so that VRChat never has two of them at a time and the last one pressed is the one worn.
    pub(super) fn public_avatar_equip(self: &Shared, id: String, name: String, undo_of: Option<String>) {
        if !orbiters_core::contracts::avatar_gun::is_avatar_id(&id) {
            return;
        }
        let mut serial = 0;
        let mut go = None;
        self.update_if(|s| {
            serial = s.public_avatars.equip.as_ref().map_or(1, |e| e.serial + 1);
            let state = match route(s) {
                Ok(r) => {
                    go = Some(r);
                    EquipState::Busy
                }
                Err(why) => EquipState::Failed(why),
            };
            // In the game, the avatar worn now is what OSC last said; with the game closed, VRChat is asked below.
            let previous = match (go, undo_of.is_some()) {
                (Some(Route::InGame | Route::Osc), false) => s.n4n0.avatar_id.clone().filter(|w| *w != id).map(|w| Worn { name: String::new(), id: w }),
                _ => None,
            };
            s.public_avatars.equip = Some(Equip { id: id.clone(), name: name.clone(), state, serial, previous, undo_of: undo_of.clone(), account: account_named(s) });
            let user = s.vrchat_login.user.as_ref().filter(|_| go != Some(Route::Osc)).map(|u| u.id.clone());
            s.public_avatars.pressed = Some(Pressed { serial, user, game: s.n4n0.avatar_id.clone() });
            super::not_worn::taken_back(s);
            true
        });
        let Some(route) = go else {
            if let Some(EquipState::Failed(why)) = self.view().public_avatars.equip.as_ref().map(|e| &e.state) {
                log_info!("public avatars: not equipped, refused at the press: {why}", why = orbiters_core::app_log::Word(why.kind())); // i18n: not shown (a log's line)
            }
            self.not_worn_said(serial);
            return;
        };
        let ctl = self.clone();
        let account = self.view().vrchat_login.user.as_ref().filter(|_| route != Route::Osc).map(|u| u.id.clone());
        let by = account.clone();
        std::thread::Builder::new()
            .name("public-avatar-equip".into())
            .spawn(move || {
                let _turn = ctl.equip_turn.locked();
                if !ctl.equip_is_last(serial) {
                    return;
                }
                log_info!("public avatars: equipping {id} ({route:?}, the person's press)", id = id, route = route); // i18n: not shown (a log's line)
                let state = orbiters_core::vrchat_api::through::carry::pressed(|| match route {
                    Route::InGame => ctl.public_avatar_wear(&id, serial, account, undo_of.is_some()),
                    Route::Closed => ctl.public_avatar_choose(&id, serial, account, undo_of.is_some()),
                    Route::Osc => ctl.public_avatar_wear_by_osc(&id, serial),
                });
                if let EquipState::Failed(why) = &state {
                    // What VRChat does not allow or did not do is said to the person with what to do; a failure of no known kind was a
                    // report where it was met ([`not_equipped`]).
                    log_info!("public avatars: not equipped: {why}", why = orbiters_core::app_log::Word(why.kind())); // i18n: not shown (a log's line)
                }
                ctl.equip_learned(&id, &state);
                ctl.update_if(|s| {
                    // (Put on, it is what is worn, also where another was pressed since: should that one be refused, this one stands.)
                    let wears = by.as_ref().filter(|_| matches!(state, EquipState::Worn | EquipState::Chosen));
                    if let Some(user) = wears {
                        orbiters_core::vrchat_api::note_wears(user, &id);
                        ctl.wears_is_said();
                        s.public_avatars.wears = Some(crate::parts::public_avatars::Wears { user: Some(user.clone()), avatar: id.clone() });
                    }
                    let last = s.public_avatars.equip.as_mut().filter(|e| e.serial == serial);
                    let news = wears.is_some() || last.is_some();
                    if let Some(e) = last {
                        e.state = state.clone();
                    }
                    news
                });
                ctl.wears_kept();
                ctl.not_worn_said(serial);
            })
            .ok();
    }

    /// No other press came after this one.
    fn equip_is_last(&self, serial: u64) -> bool {
        self.view().public_avatars.equip.as_ref().is_some_and(|e| e.serial == serial)
    }

    /// What this press showed of the avatar, beside N4N0's record of those worn (Home's Wearing): VRChat said it can no longer be
    /// worn, or it was put on.
    fn equip_learned(&self, id: &str, state: &EquipState) {
        let gone = match state {
            EquipState::Failed(Why::NotPublic | Why::NotAllowed | Why::NoPcBuild) => true,
            EquipState::Worn | EquipState::Chosen => false,
            _ => return,
        };
        if cfg!(test) || !super::vrchat_data::Scope::of(&self.view()).keeps() {
            return;
        }
        use orbiters_core::avatar_history::{learn, record_path, Fact};
        learn(&record_path(), &[(id.to_string(), Fact { gone, ..Fact::default() })]);
    }

    /// The avatar `id` as VRChat says it: refused when neither public (hidden from every search from then on) nor the account
    /// `me`'s own upload (Home's Wearing), or with no PC build; an Undo (the account wore it) is not asked.
    fn public_avatar_check(&self, id: &str, undo: bool, me: Option<&str>) -> Result<(), Why> {
        if undo {
            return Ok(());
        }
        match self.vrchat_source().avatar_seen(id) {
            Ok(Some(a)) if a.public() || me.is_some_and(|me| me == a.author_id) => {
                let pc = orbiters_core::avatar_search::Details::from_vrchat(&a).map(|d| d.builds.iter().filter(|b| b.platform.is_some()).map(|b| b.platform).collect::<Vec<_>>());
                match pc {
                    Some(platforms) if !platforms.is_empty() && !platforms.contains(&Some(orbiters_core::avatar_search::Platform::Pc)) => Err(Why::NoPcBuild),
                    _ => Ok(()),
                }
            }
            Ok(_) => {
                searcher().locked().hide(id);
                Err(Why::NotPublic)
            }
            Err(e) => Err(not_equipped(&e)),
        }
    }

    /// On the equip's thread, VRChat not running: the avatar worn now read (what Undo puts back), then `id` chosen as the
    /// account's avatar (`PUT /avatars/{id}/select`, as VRChat's site's "Change Into Avatar"), while this press is the last
    /// one and the account the one it was made with. VRChat's answer says which it wears after.
    fn public_avatar_choose(self: &Shared, id: &str, serial: u64, account: Option<String>, undo: bool) -> EquipState {
        let source = self.vrchat_source();
        if !source.direct_available() {
            return EquipState::Failed(Why::SignIn);
        }
        if let Err(why) = self.public_avatar_check(id, undo, account.as_deref()) {
            return EquipState::Failed(why);
        }
        if !undo {
            // What it wore before, by name when VRChat says it (an avatar of its own may be private: its name stays unsaid).
            if let Ok(before) = source.worn_avatar() {
                let worn = (before != id).then(|| Worn { name: source.avatar_seen(&before).ok().flatten().map(|a| a.name.trim().to_string()).unwrap_or_default(), id: before });
                self.update_if(|s| {
                    let Some(e) = s.public_avatars.equip.as_mut().filter(|e| e.serial == serial) else { return false };
                    e.previous = worn.clone();
                    true
                });
            }
        }
        let still = || {
            let snap = self.view();
            snap.public_avatars.equip.as_ref().is_some_and(|e| e.serial == serial) && snap.vrchat_login.user.as_ref().map(|u| u.id.clone()) == account
        };
        if !still() {
            return EquipState::Failed(route(&self.view()).err().unwrap_or(Why::DidNotFollow));
        }
        match source.choose_avatar(id) {
            Ok(now) if now.is_empty() || now == id => {
                log_info!("public avatars: {id} chosen for the next start through VRChat's API", id = id); // i18n: not shown (a log's line)
                EquipState::Chosen
            }
            Ok(_) => EquipState::Failed(Why::DidNotFollow),
            Err(e) => EquipState::Failed(not_equipped(&e)),
        }
    }

    /// On the equip's thread, VRChat playing: VRChat asked whether `id` is public, then asked to put it on, while this
    /// press is the last one and the account is the one it was made with.
    fn public_avatar_wear(self: &Shared, id: &str, serial: u64, account: Option<String>, undo: bool) -> EquipState {
        let source = self.vrchat_source();
        if !source.direct_available() {
            return EquipState::Failed(Why::SignIn);
        }
        if let Err(why) = self.public_avatar_check(id, undo, account.as_deref()) {
            return EquipState::Failed(why);
        }
        // The avatar worn before, by name (VRChat's cache of a day answers it at once when it was seen).
        if let Some(before) = self.view().public_avatars.equip.as_ref().filter(|e| e.serial == serial).and_then(|e| e.previous.clone()) {
            if let Ok(Some(a)) = source.avatar_seen(&before.id) {
                self.update_if(|s| {
                    let Some(p) = s.public_avatars.equip.as_mut().filter(|e| e.serial == serial).and_then(|e| e.previous.as_mut()) else { return false };
                    p.name = a.name.trim().to_string();
                    true
                });
            }
        }
        let permitted = || {
            let snap = self.view();
            snap.public_avatars.equip.as_ref().is_some_and(|e| e.serial == serial) && snap.vrchat_login.user.as_ref().map(|u| u.id.clone()) == account && route(&snap) == Ok(Route::InGame)
        };
        let (since, started) = (orbiters_core::clock::now_ns(), std::time::Instant::now());
        if self.avatar_wear_until(id, permitted, || !self.equip_is_last(serial)) || self.avatar_comes_late(id, since, started, permitted) {
            EquipState::Worn
        } else if !permitted() {
            // What changed meanwhile says why.
            EquipState::Failed(ready(&self.view()).err().unwrap_or(Why::DidNotFollow))
        } else {
            EquipState::Failed(Why::DidNotFollow)
        }
    }

    /// On the equip's thread, VRChat playing and nobody signed in to VRChat here: `id` asked for over OSC alone, while this press is
    /// the last one. Nothing goes to VRChat's API, before or after.
    fn public_avatar_wear_by_osc(self: &Shared, id: &str, serial: u64) -> EquipState {
        let snap = self.view();
        if snap.public_avatars.equip.as_ref().is_none_or(|e| e.serial != serial) || !matches!(route(&snap), Ok(Route::Osc | Route::InGame)) {
            return EquipState::Failed(ready(&snap).err().unwrap_or(Why::DidNotFollow));
        }
        let asked = orbiters_core::clock::now_ns();
        if self.avatar_wear_by_osc(id, None, || !self.equip_is_last(serial)) {
            return EquipState::Worn;
        }
        let snap = self.view();
        EquipState::Failed(match ready(&snap) {
            // What changed meanwhile says why (VRChat closed, its OSC found off).
            Err(why) => why,
            Ok(()) => Why::NotFollowedByOsc { heard: self.vrchat_osc_on(asked), sign_in: snap.vrchat_login.allowed && snap.vrchat_login.user.is_none() },
        })
    }

    /// Whether VRChat's OSC is on for certain: it sent something since `since`, or its OSCQuery tree (on this computer) lists values,
    /// which it does not with OSC off ([`super::TreeLook`]). An empty tree may also be an avatar on its way: not certain.
    fn vrchat_osc_on(&self, since: u64) -> bool {
        let (heard, query) = self.with_osc(|o| (o.last_received_ns(), o.vrchat_query())).unwrap_or_default();
        heard.is_some_and(|at| at >= since)
            || query.is_some_and(|at| super::TreeLook::of(&orbiters_core::osc::vrchat_values(at, std::time::Duration::from_millis(400))) == super::TreeLook::Values)
    }
}

/// How long the avatar favourites read are shown without being read again (a Refresh reads them at once).
const FAVORITES_KEEP: std::time::Duration = std::time::Duration::from_secs(300);
/// When they were last read, and for whom.
static FAVORITES_READ: Mutex<Option<(std::time::Instant, String)>> = Mutex::new(None);
static FAVORITES_SAID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub const FAV_ADDED: &str = mark("Added to {group}");
pub const FAV_REMOVED: &str = mark("Removed from {group}");
pub const FAV_GONE: &str = mark("Not in your favorites any more");
pub const FAV_FULL: &str = mark("{group} is full. Pick another list, or make room in it in VRChat.");
pub const FAV_ALL_FULL: &str = mark("Your avatar favorite lists are full: make room in one in VRChat first.");
pub const FAV_LOCKED: &str = mark("{group} needs VRC+ again before it takes avatars.");
pub const FAV_SIGN_IN: &str = mark("Sign in to VRChat in Settings to keep avatars in your favorites.");
pub const FAV_NOT_ADDED: &str = mark("Not added to your favorites: {error}");
pub const FAV_NOT_REMOVED: &str = mark("Not removed from your favorites: {error}");

/// Why, in VRChat's words or ours: a session that ended says to sign in again; a rate limit says when to try again.
fn fav_said_of(e: &anyhow::Error) -> String {
    match why_of(e) {
        Why::SignIn => tr(FAV_SIGN_IN).to_string(),
        why => why_words(&why),
    }
}

/// A reason's words without "Couldn't equip it".
fn why_words(why: &Why) -> String {
    match why {
        Why::Failed(words) => words.clone(),
        why => why.says(),
    }
}

impl Controller {
    /// The signed-in VRChat account's id, when its session may be used here.
    fn avatar_favorites_user(&self) -> Option<String> {
        let view = self.view();
        view.vrchat_login.allowed.then(|| view.vrchat_login.user.as_ref().map(|u| u.id.clone())).flatten()
    }

    /// Public Avatars shows (`force`: the person's Refresh): the account's avatar favourites are read, unless they were
    /// within [`FAVORITES_KEEP`] or are being read. Nothing without the account's own session.
    pub fn avatar_favorites_read(self: &Shared, force: bool) {
        let Some(user) = self.avatar_favorites_user() else { return };
        let mut start = false;
        self.update_if(|s| {
            let f = &mut s.public_avatars.favorites;
            if f.user.as_deref() != Some(user.as_str()) {
                *f = Favorites { user: Some(user.clone()), ..Default::default() };
            }
            let fresh = FAVORITES_READ.locked().as_ref().is_some_and(|(at, who)| *who == user && at.elapsed() < FAVORITES_KEEP);
            if f.reading || (fresh && f.read && !force) {
                return false;
            }
            f.reading = true;
            start = true;
            true
        });
        if !start {
            return;
        }
        let ctl = self.clone();
        std::thread::Builder::new()
            .name("avatar-favorites".into())
            .spawn(move || {
                let _ = ctl.avatar_favorites_fetch(&user, &ctl.vrchat_source().for_account(&user));
                ctl.update(|s| {
                    if s.public_avatars.favorites.user.as_deref() == Some(user.as_str()) {
                        s.public_avatars.favorites.reading = false;
                    }
                });
            })
            .ok();
    }

    /// Reads the groups, the limits and the avatars in them for `user`, and shows them if `user` is still the one signed in.
    fn avatar_favorites_fetch(&self, user: &str, source: &Source) -> anyhow::Result<()> {
        let read = source.favorite_avatar_groups().and_then(|groups| Ok((groups, source.avatar_favorite_limits()?, source.avatar_favorites()?)));
        if self.avatar_favorites_user().as_deref() != Some(user) {
            anyhow::bail!("the account changed"); // i18n: not shown (a log's line)
        }
        const WHAT: &str = "avatar favorites"; // i18n: not shown (the log)
        match read {
            Ok((groups, limits, avatars)) => {
                self.vrchat_answered(WHAT);
                *FAVORITES_READ.locked() = Some((std::time::Instant::now(), user.to_string()));
                self.update(|s| {
                    let f = &mut s.public_avatars.favorites;
                    (f.groups, f.per_group, f.avatars, f.read, f.failed) = (crate::parts::public_avatars::favorite_groups(&groups, limits.groups), limits.per_group, avatars, true, None);
                });
                Ok(())
            }
            Err(e) => {
                if super::streak::vrchat_unanswered(&e) && !self.vrchat_silent(WHAT) {
                    log_info!("avatar favorites: not read: {e:#}", e = e); // i18n: not shown (a log's line)
                } else {
                    log_warn!("avatar favorites: not read: {e:#}", e = e); // i18n: not shown (a log's line)
                }
                let why = fav_said_of(&e);
                self.update(|s| s.public_avatars.favorites.failed = Some(why));
                Err(e)
            }
        }
    }

    /// The person's press on `avatar`'s star, shown for the VRChat account `account` (never done for another): `on` puts it in the group `group` (none chosen: the first with room), off
    /// takes it out of the group it is in. What VRChat holds is read first and after; what it did is said.
    fn avatar_favorite(self: &Shared, account: String, avatar: String, name: String, group: Option<String>, on: bool) {
        if !orbiters_core::contracts::avatar_gun::is_avatar_id(&avatar) {
            return;
        }
        let Some(user) = self.avatar_favorites_user() else {
            return self.avatar_favorite_said(&avatar, tr(FAV_SIGN_IN).to_string(), true);
        };
        if user != account {
            return self.avatar_favorite_said(&avatar, tr("Your VRChat account changed: try again.").to_string(), true);
        }
        let mut start = false;
        self.update(|s| {
            let f = &mut s.public_avatars.favorites;
            if f.user.as_deref() != Some(user.as_str()) {
                *f = Favorites { user: Some(user.clone()), ..Default::default() };
            }
            if f.busy.is_none() {
                f.busy = Some(avatar.clone());
                start = true;
            }
        });
        if !start {
            return;
        }
        let ctl = self.clone();
        std::thread::Builder::new()
            .name("avatar-favorite".into())
            .spawn(move || {
                log_info!("avatar favorites: {avatar} {what} (the person's press)", avatar = avatar, what = if on { "added" } else { "taken out" }); // i18n: not shown (a log's line)
                let words = orbiters_core::vrchat_api::through::carry::pressed(|| ctl.avatar_favorite_change(&user, &avatar, group, on));
                let _ = name;
                let still = ctl.avatar_favorites_user().as_deref() == Some(user.as_str());
                ctl.update(|s| s.public_avatars.favorites.busy = None);
                if still {
                    let (words, failed) = match words {
                        Ok(words) => (words, false),
                        Err(words) => (words, true),
                    };
                    ctl.avatar_favorite_said(&avatar, words, failed);
                }
            })
            .ok();
    }

    /// The change itself, on its own thread: what it did, or why not, in words.
    fn avatar_favorite_change(&self, user: &str, avatar: &str, group: Option<String>, on: bool) -> Result<String, String> {
        let failed = |e: &anyhow::Error| orbiters_i18n::fill(tr(if on { FAV_NOT_ADDED } else { FAV_NOT_REMOVED }), &[("error", &fav_said_of(e))]);
        // What VRChat holds now, first: a list read minutes ago may be out of date. Read and changed as one account, by one session.
        let source = self.vrchat_source().for_account(user);
        if let Err(e) = self.avatar_favorites_fetch(user, &source) {
            return Err(failed(&e));
        }
        let status = self.view().public_avatars.favorites.clone();
        if status.user.as_deref() != Some(user) {
            return Err(tr("Your VRChat account changed: try again.").to_string());
        }
        let here = status.avatars.iter().find(|f| f.avatar == avatar).cloned();
        let result = if on {
            if let Some(f) = here {
                // Already in (VRChat's own menu, another device): said as done.
                return Ok(orbiters_i18n::fill(tr(FAV_ADDED), &[("group", &status.group_name(&f.group))]));
            }
            let tag = match group.filter(|g| status.groups.iter().any(|x| x.tag == *g)) {
                Some(tag) if status.has_room(&tag) => tag,
                Some(tag) if !status.groups.iter().any(|g| g.tag == tag && g.usable) => return Err(orbiters_i18n::fill(tr(FAV_LOCKED), &[("group", &status.group_name(&tag))])),
                Some(tag) => return Err(orbiters_i18n::fill(tr(FAV_FULL), &[("group", &status.group_name(&tag))])),
                None => match status.first_with_room() {
                    Some(tag) => tag.to_string(),
                    None => return Err(tr(FAV_ALL_FULL).to_string()),
                },
            };
            source.add_avatar_favorite(avatar, &tag).map(|_| orbiters_i18n::fill(tr(FAV_ADDED), &[("group", &status.group_name(&tag))]))
        } else {
            let Some(f) = here else { return Ok(tr(FAV_GONE).to_string()) };
            source.remove_favorite(&f.id).map(|_| orbiters_i18n::fill(tr(FAV_REMOVED), &[("group", &status.group_name(&f.group))]))
        };
        // What VRChat holds after it, whatever it answered (an answer lost on the way, "you already have that favorited").
        let after = self.avatar_favorites_fetch(user, &self.vrchat_source().for_account(user)).is_ok().then(|| self.view().public_avatars.favorites.avatars.iter().find(|f| f.avatar == avatar).map(|f| f.group.clone()));
        match (result, after) {
            (Ok(words), _) => Ok(words),
            (Err(_), Some(now)) if now.is_some() == on => {
                let view = self.view();
                let name = now.map_or_else(String::new, |g| view.public_avatars.favorites.group_name(&g).to_string());
                Ok(orbiters_i18n::fill(tr(if on { FAV_ADDED } else { FAV_REMOVED }), &[("group", &name)]))
            }
            (Err(e), None) if matches!(e.downcast_ref::<orbiters_core::vrchat_api::Error>(), Some(orbiters_core::vrchat_api::Error::OutcomeUnknown | orbiters_core::vrchat_api::Error::InvalidResponse)) => Err(tr(super::world_favorites::NOT_KNOWN).to_string()),
            (Err(e), _) => Err(failed(&e)),
        }
    }

    fn avatar_favorite_said(&self, avatar: &str, words: String, failed: bool) {
        let id = FAVORITES_SAID.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        self.update(|s| s.public_avatars.favorites.said = Some(FavoriteSaid { id, avatar: avatar.to_string(), words, failed }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn playing() -> crate::state::Snapshot {
        let mut s = crate::state::Snapshot::new(Default::default());
        s.vrchat_login.allowed = true;
        s.vrchat_login.user = Some(serde_json::from_value(serde_json::json!({"id": "usr_test", "displayName": "Tester"})).unwrap());
        s.vrchat.running = true;
        s.vrchat.world.local_player = Some("Tester".into());
        s.vrchat.world.players.insert("usr_test".into(), "Tester".into());
        s
    }

    /// Signed in, Equip asks for VRChat playing with that very account, not while a 3D picture is taken; with the game closed it asks
    /// for the sign-in. Each refusal says what to do. (Signed out in the game: the test after.)
    #[test]
    fn equip_is_ready_only_with_the_account_that_plays() {
        assert_eq!(ready(&playing()), Ok(()));
        let mut s = playing();
        (s.vrchat_login.allowed, s.vrchat.running) = (false, false);
        assert_eq!(ready(&s), Err(Why::Gated));
        let mut s = playing();
        (s.vrchat_login.user, s.vrchat.running) = (None, false);
        assert_eq!(ready(&s), Err(Why::SignIn));
        let mut s = playing();
        s.vrchat.running = false;
        assert_eq!(route(&s), Ok(Route::Closed), "the game closed: chosen for its next start");
        assert_eq!(route(&playing()), Ok(Route::InGame));
        let mut s = playing();
        s.vrchat.world.local_player = None;
        assert_eq!(ready(&s), Err(Why::NotLoaded));
        let mut s = playing();
        s.vrchat_login.user.as_mut().unwrap().id = "usr_other".into();
        assert_eq!(ready(&s), Err(Why::OtherAccount));
        let mut s = playing();
        s.capture.state = crate::state::CaptureState::Recording;
        assert_eq!(ready(&s), Err(Why::Capturing));
        for why in [Why::Gated, Why::SignIn, Why::NotRunning, Why::NotLoaded, Why::OtherAccount, Why::Capturing, Why::NotPublic, Why::DidNotFollow, Why::NotAllowed, Why::NoPcBuild, Why::RateLimited { seconds: 4 }, Why::Failed("x".into())] {
            assert!(!why.says().is_empty());
        }
    }

    /// Nobody signed in to VRChat here, or not offered to this Orbiters account: in the game, over OSC alone; with the game closed the
    /// sign-in is asked for as before. OSC off is told as that.
    #[test]
    fn with_no_sign_in_the_game_is_asked_over_osc_alone() {
        use crate::osc_off::OscOff;
        for allowed in [true, false] {
            let out = |edit: &dyn Fn(&mut crate::state::Snapshot)| {
                let mut s = playing();
                (s.vrchat_login.allowed, s.vrchat_login.user) = (allowed, None);
                edit(&mut s);
                route(&s)
            };
            assert_eq!(out(&|_| {}), Ok(Route::Osc));
            assert_eq!(out(&|s| s.vrchat.running = false), Err(if allowed { Why::SignIn } else { Why::Gated }));
            assert_eq!(out(&|s| s.vrchat.world.local_player = None), Err(Why::NotLoaded));
            assert_eq!(out(&|s| s.capture.state = crate::state::CaptureState::Recording), Err(Why::Capturing));
            assert_eq!(out(&|s| s.settings.osc.enabled = false), Err(Why::OscOff(OscOff::Orbiters)));
            assert_eq!(out(&|s| s.osc.vrchat_silent = true), Err(Why::OscOff(OscOff::Vrchat)));
            assert_eq!(out(&|s| (s.osc.vrchat_silent, s.osc.vrchat_port_taken) = (true, Some(9000))), Err(Why::OscOff(OscOff::VrchatPortTaken(9000))));
        }
        // Signed in, none of it: VRChat's API is the way whatever OSC does, and another account's game stays refused.
        let mut s = playing();
        s.osc.vrchat_silent = true;
        assert_eq!(route(&s), Ok(Route::InGame));
        s.vrchat_login.user.as_mut().unwrap().id = "usr_other".into();
        assert_eq!(route(&s), Err(Why::OtherAccount));
        // Each reason in its own words: the favourites only where VRChat's OSC is known to be on, both where it is not known.
        let (on, maybe, off) = (Why::NotFollowedByOsc { heard: true, sign_in: true }, Why::NotFollowedByOsc { heard: false, sign_in: true }, Why::OscOff(OscOff::Vrchat));
        assert!(on.says().contains("favorites") && !on.says().contains("OSC"));
        assert!(maybe.says().contains("favorites") && maybe.says().contains("Options › OSC › Enabled"));
        assert!(!off.says().contains("favorites") && off.says().contains("Action Menu › Options › OSC › Enabled"));
        assert!(on.signs_in() && maybe.signs_in() && !off.signs_in());
        assert!(!Why::NotFollowedByOsc { heard: true, sign_in: false }.signs_in(), "not offered to this account: no button to it");
    }

    /// VRChat playing with nobody signed in here, on this computer alone: `follows` names the avatar it is asked for over OSC, as the
    /// game does. What reaches it, and what is asked of VRChat's API (a session is there, so a request would show).
    struct Game {
        ctl: Shared,
        api: Arc<Mutex<Vec<Sent>>>,
        asked: Arc<Mutex<Vec<String>>>,
        stop: Arc<std::sync::atomic::AtomicBool>,
        ears: Option<std::thread::JoinHandle<()>>,
    }
    impl Game {
        fn new(allowed: bool, follows: bool) -> Game {
            let fake = Fake::new(&[]);
            let (ctl, api) = signed_in(&fake);
            let vrchat = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
            vrchat.set_read_timeout(Some(std::time::Duration::from_millis(20))).unwrap();
            ctl.update(|s| {
                s.settings.osc.vrchat_port = vrchat.local_addr().unwrap().port();
                (s.vrchat_login.allowed, s.vrchat_login.user) = (allowed, None);
                let p = playing();
                (s.vrchat.running, s.vrchat.world) = (true, p.vrchat.world.clone());
                s.n4n0.avatar_id = Some(WORE.into());
            });
            ctl.start_osc_with(false);
            assert!(ctl.view().osc.listening);
            ctl.avatar_gun.lock().unwrap().change_wait = Some(std::time::Duration::from_millis(if follows { 5000 } else { 200 }));
            let (asked, stop) = (Arc::new(Mutex::new(Vec::new())), Arc::new(std::sync::atomic::AtomicBool::new(false)));
            let ears = {
                let (ctl, asked, stop) = (ctl.clone(), asked.clone(), stop.clone());
                std::thread::spawn(move || {
                    let mut buf = [0u8; 1024];
                    while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                        let Ok(n) = orbiters_core::osc::hear(&vrchat, &mut buf) else { continue };
                        let Ok((_, rosc::OscPacket::Message(m))) = rosc::decoder::decode_udp(&buf[..n]) else { continue };
                        let (true, Some(rosc::OscType::String(id))) = (m.addr == orbiters_core::osc::AVATAR_CHANGE, m.args.first()) else { continue };
                        asked.lock().unwrap().push(id.clone());
                        if follows {
                            ctl.osc_values.lock().unwrap().latest.record(m.addr.clone(), vec![orbiters_core::osc::OscValue::Text(id.clone())], orbiters_core::clock::now_ns());
                            ctl.update(|s| s.n4n0.avatar_id = Some(id.clone()));
                        }
                    }
                })
            };
            api.lock().unwrap().clear();
            Game { ctl, api, asked, stop, ears: Some(ears) }
        }
        fn press(&self, id: &str) -> Equip {
            self.ctl.public_avatars_command(Command::Equip { id: id.into(), name: "Paper Robot".into() });
            settled(&self.ctl)
        }
        fn asked(&self) -> Vec<String> {
            self.asked.lock().unwrap().clone()
        }
        fn nothing_of_the_api(&self) {
            let sent: Vec<String> = self.api.lock().unwrap().iter().map(|s| format!("{} {}", s.method, s.url)).collect();
            assert!(sent.is_empty(), "{sent:?}");
        }
    }
    impl Drop for Game {
        fn drop(&mut self) {
            self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
            let _ = self.ears.take().unwrap().join();
            self.ctl.shutdown();
        }
    }

    /// Signed out, in the game: the press goes over OSC, is done once VRChat names the avatar, and Undo puts back the one OSC last
    /// named. VRChat's API is asked nothing, though a session is there: neither the avatar's record nor its builds (one with no PC
    /// build, one no longer public go like any other).
    #[test]
    fn signed_out_a_press_goes_over_osc_and_asks_nothing_of_the_api() {
        for allowed in [true, false] {
            let g = Game::new(allowed, true);
            let e = g.press(PICKED);
            assert_eq!((e.state, e.previous), (EquipState::Worn, Some(Worn { id: WORE.into(), name: String::new() })), "allowed: {allowed}");
            g.ctl.public_avatars_command(Command::Undo);
            let e = settled(&g.ctl);
            assert_eq!((e.id.as_str(), e.state, e.undo_of.as_deref()), (WORE, EquipState::Worn, Some(PICKED)));
            assert_eq!(g.press(QUEST_ONLY).state, EquipState::Worn);
            assert_eq!(g.press(PRIVATE).state, EquipState::Worn);
            assert_eq!(g.asked(), [PICKED, WORE, QUEST_ONLY, PRIVATE]);
            g.nothing_of_the_api();
        }
    }

    /// VRChat did not follow: nothing is said of the avatar itself, and the favourites are the reason only when its OSC was heard.
    #[test]
    fn signed_out_what_vrchat_did_not_follow_is_told_by_what_is_known() {
        for allowed in [true, false] {
            let g = Game::new(allowed, false);
            assert_eq!(g.press(PICKED).state, EquipState::Failed(Why::NotFollowedByOsc { heard: false, sign_in: allowed }), "nothing heard");
            // Its OSC speaks while the change is waited for.
            let port = g.ctl.view().osc.port.unwrap();
            let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let speaks = {
                let done = done.clone();
                std::thread::spawn(move || {
                    let from = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
                    let packet = rosc::encoder::encode(&rosc::OscPacket::Message(rosc::OscMessage { addr: "/avatar/parameters/AFK".into(), args: vec![rosc::OscType::Bool(false)] })).unwrap();
                    while !done.load(std::sync::atomic::Ordering::Relaxed) {
                        let _ = from.send_to(&packet, ("127.0.0.1", port));
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                })
            };
            let state = g.press(PICKED).state;
            done.store(true, std::sync::atomic::Ordering::Relaxed);
            speaks.join().unwrap();
            assert_eq!(state, EquipState::Failed(Why::NotFollowedByOsc { heard: true, sign_in: allowed }));
            assert_eq!(g.asked(), [PICKED, PICKED]);
            assert!(!searcher().lock().unwrap().hidden(PICKED), "not hidden from any search");
            // Its OSC known to be off: said at once, and nothing is sent.
            g.ctl.update(|s| s.osc.vrchat_silent = true);
            assert_eq!(g.press(PICKED).state, EquipState::Failed(Why::OscOff(crate::osc_off::OscOff::Vrchat)));
            assert_eq!(g.asked().len(), 2);
            g.nothing_of_the_api();
        }
    }

    /// Signed in with the account that plays: VRChat's API is asked about the avatar and to put it on, before OSC, as ever.
    #[test]
    fn signed_in_the_game_is_still_asked_through_the_api_first() {
        let g = Game::new(true, true);
        g.ctl.update(|s| s.vrchat_login.user = playing().vrchat_login.user);
        g.ctl.avatar_gun.lock().unwrap().change_wait = Some(std::time::Duration::from_millis(300));
        assert_eq!(g.press(PRIVATE).state, EquipState::Failed(Why::NotPublic));
        assert!(g.asked().is_empty());
        g.press(PICKED);
        assert_eq!(writes(&g.api), [format!("PUT /avatars/{PICKED}/select")]);
    }

    /// A press that cannot go says why at once and sends nothing; so does one while another is under way, which it takes the place of.
    #[test]
    fn a_press_that_cannot_go_says_why_and_sends_nothing() {
        let ctl = crate::controller::Controller::new(orbiters_core::settings::Settings::default());
        ctl.public_avatars_command(Command::Equip { id: "avtr_00000000-0000-4000-8000-000000000001".into(), name: "Paper Fox".into() });
        let e = ctl.view().public_avatars.equip.clone().unwrap();
        assert_eq!((e.state, e.serial, e.name.as_str()), (EquipState::Failed(Why::Gated), 1, "Paper Fox"));
        ctl.public_avatars_command(Command::Equip { id: "not an avatar".into(), name: "x".into() });
        assert_eq!(ctl.view().public_avatars.equip.as_ref().map(|e| e.serial), Some(1), "an id that is no avatar's is never sent");
        ctl.update(|s| s.public_avatars.equip.as_mut().unwrap().state = EquipState::Busy);
        ctl.public_avatars_command(Command::Equip { id: "avtr_00000000-0000-4000-8000-000000000002".into(), name: "Other".into() });
        let e = ctl.view().public_avatars.equip.clone().unwrap();
        assert_eq!((e.name.as_str(), e.state, e.serial), ("Other", EquipState::Failed(Why::Gated), 2));
    }

    /// VRChat has not answered yet: the avatar pressed is drawn, and the one worn is still what is kept. Refused, the one worn is drawn.
    #[test]
    fn a_press_is_drawn_before_vrchat_answers_and_given_back_when_it_refuses() {
        use crate::parts::public_avatars::{drawn, worn_now, Wears};
        let answers = Arc::new(Mutex::new(()));
        let (ctl, _) = answered_when(&Fake::new(&[]), &answers);
        ctl.update(|s| s.public_avatars.wears = Some(Wears { user: Some("usr_test".into()), avatar: WORE.into() }));
        let both = || [drawn(&ctl.view()), worn_now(&ctl.view())].map(|a| a.unwrap_or_default().to_string());
        for (id, state, then) in [(PRIVATE, EquipState::Failed(Why::NotPublic), WORE), (PICKED, EquipState::Chosen, PICKED)] {
            let waits = answers.lock().unwrap();
            ctl.public_avatars_command(Command::Equip { id: id.into(), name: "Paper Robot".into() });
            assert_eq!(both(), [id, WORE]);
            drop(waits);
            assert_eq!(settled(&ctl).state, state);
            assert_eq!(both(), [then, then]);
        }
    }

    /// The avatar the app started with is pressed again, the game closed, after another was put on in the game: once VRChat said yes it
    /// stays the one worn. The record of those worn has the other one as its newest, and each look at the list used to put that back,
    /// each boop (as any answer of VRChat's) to show the chosen one again for a moment; the switch had never failed.
    #[test]
    fn an_avatar_chosen_stays_worn_through_boops_and_looks_at_the_list() {
        use crate::parts::public_avatars::{drawn, worn_now, Wears};
        use orbiters_core::launcher::{Friend, Source};
        const FRIEND: &str = "usr_00000000-0000-4000-8000-000000000002";
        for (me, game) in [("usr_00000000-0000-4000-8000-0000000b1316", true), ("usr_00000000-0000-4000-8000-0000000b1317", false)] {
            let (fake, ctl) = (Fake::new(&[]), crate::controller::Controller::new(orbiters_core::settings::Settings::default()));
            ctl.test_account_with_user("1");
            ctl.test_vrchat_for_member(Some(me), Arc::new(move |sent| if sent.url.ends_with("/boop") { Routed::Answer(200, serde_json::json!({})) } else { fake.answer(sent) }));
            let started = Wears { user: Some(me.into()), avatar: PICKED.into() };
            *ctl.wears_before.lock().unwrap() = Some((started.clone(), 100));
            ctl.update(|s| {
                s.public_avatars.wears = Some(started);
                s.launcher.friends = vec![Friend { id: FRIEND.into(), ..Default::default() }];
                s.launcher.source = Source::SignedIn { user_id: me.into(), name: String::new() };
            });
            if game {
                ctl.wears_in_game(WORE);
            }
            let look = || ctl.wears_by_history(Some(me), WORE.into(), 200);
            look();
            assert_eq!(worn_now(&ctl.view()), Some(WORE), "put on in the game since the start");
            ctl.public_avatars_command(Command::Equip { id: PICKED.into(), name: "Paper Robot".into() });
            assert_eq!(settled(&ctl).state, EquipState::Chosen);
            let mut seen = vec![];
            let mut now = |what: &str| seen.push((what.to_string(), [drawn(&ctl.view()), worn_now(&ctl.view())].map(|a| a == Some(PICKED))));
            now("VRChat said yes");
            look();
            now("the list looked at");
            let boop = orbiters_core::launcher::Action::Boop { to: FRIEND.into(), emoji: None };
            let sent = ctl.launcher_do(orbiters_core::launcher::Action::As { account: me.into(), action: Box::new(boop) });
            assert!(matches!(sent, Some(orbiters_core::launcher::Notice::Sent { .. })), "{sent:?}");
            now("a boop");
            look();
            now("the list looked at again");
            assert!(seen.iter().all(|(_, worn)| *worn == [true, true]), "{seen:?}");
        }
    }

    fn warned(ctl: &Shared) -> Option<crate::controller::avatar_gun::Card> {
        use crate::controller::avatar_gun::CardKind;
        ctl.view().avatar_gun.card.clone().filter(|c| matches!(c.kind, CardKind::NotWorn(_)))
    }

    /// The game did not follow: which avatar, why, what is worn still and Try again are said, whatever shows; the next press takes that
    /// away, and so does the game naming the avatar late. Where nothing would help there is no button.
    #[test]
    fn a_switch_that_failed_is_told_and_one_that_came_late_is_not() {
        use crate::controller::avatar_gun::{CardKind, Command as OnCard, Helps, NotWorn};
        let g = Game::new(true, false);
        g.ctl.update(|s| s.vrchat_login.user = playing().vrchat_login.user);
        assert_eq!(g.press(PICKED).state, EquipState::Failed(Why::DidNotFollow));
        assert!(until(|| warned(&g.ctl).is_some()));
        let card = warned(&g.ctl).unwrap();
        assert!(card.title().contains("Paper Robot") && card.up(crate::controller::unix_ms()), "{card:?}");
        assert_eq!(card.kind, CardKind::NotWorn(NotWorn { why: Why::DidNotFollow.says(), worn: "Copper Owl".into(), helps: Some(Helps::TryAgain) }));
        // Try again: the same one is asked for, and nothing says that it failed meanwhile.
        g.ctl.avatar_gun_command(OnCard::Main { card: card.id });
        let e = g.ctl.view().public_avatars.equip.clone().unwrap();
        assert_eq!((e.id.as_str(), e.serial, warned(&g.ctl)), (PICKED, 2, None));
        assert!(until(|| warned(&g.ctl).is_some()));
        // The game names it after all.
        g.ctl.wears_in_game(PICKED);
        assert_eq!((settled(&g.ctl).state, warned(&g.ctl)), (EquipState::Worn, None));
        g.press(PRIVATE);
        assert!(until(|| warned(&g.ctl).is_some()));
        assert!(matches!(warned(&g.ctl).unwrap().kind, CardKind::NotWorn(NotWorn { helps: None, .. })));
    }

    /// VRChat's web service said yes and the game is long to load it: that is waited for, and nothing says it failed. (Named in the
    /// game's log alone, OSC off, it is put on too.)
    #[test]
    fn an_avatar_long_to_load_is_waited_for() {
        let g = Game::new(true, false);
        g.ctl.update(|s| s.vrchat_login.user = playing().vrchat_login.user);
        g.ctl.avatar_gun.lock().unwrap().change_wait = Some(std::time::Duration::from_millis(400));
        g.ctl.public_avatars_command(Command::Equip { id: PICKED.into(), name: "Paper Robot".into() });
        // Asked for over the web, then over OSC, each with its wait over.
        assert!(until(|| g.asked() == [PICKED]));
        std::thread::sleep(std::time::Duration::from_millis(500));
        assert_eq!(g.ctl.view().public_avatars.equip.as_ref().unwrap().state, EquipState::Busy);
        g.ctl.update(|s| s.n4n0.avatar_id = Some(PICKED.into()));
        assert_eq!((settled(&g.ctl).state, warned(&g.ctl)), (EquipState::Worn, None));
    }

    /// Where the card cannot be: a shooter's question stays up and the window says it; no window and no game, the system says it.
    #[test]
    fn a_switch_that_failed_is_told_where_the_card_cannot_be() {
        use crate::controller::avatar_gun::{Card, CardKind, Hint};
        let g = Game::new(true, false);
        let ask = Card { id: 900, kind: CardKind::Ask, from: "Kite".into(), avatar_id: THIRD.into(), avatar: "Moss Fox".into(), thumbnail: String::new(), until_ms: u64::MAX, for_ms: 1, hint: Hint::None };
        g.ctl.update(|s| s.avatar_gun.card = Some(ask.clone()));
        g.ctl.take_notices();
        g.press(PICKED);
        assert!(until(|| g.ctl.take_notices().iter().any(|n| matches!(n, crate::controller::Notice::Toast { message, .. } if message.contains("Paper Robot")))));
        assert_eq!(g.ctl.view().avatar_gun.card, Some(ask));

        let (ctl, _) = signed_in(&Fake::new(&[]));
        ctl.public_avatars_command(Command::Equip { id: PRIVATE.into(), name: "Quiet Fox".into() });
        assert!(until(|| !crate::system_notice::take_shown_of("Quiet Fox").is_empty()));
        assert_eq!(warned(&ctl), None);
    }

    /// Another is pressed before VRChat has answered: it is drawn at once, VRChat is asked for it alone, and it is the one worn.
    #[test]
    fn the_last_one_pressed_wins() {
        let (answers, fake) = (Arc::new(Mutex::new(())), Fake::new(&[]));
        let (ctl, sent) = answered_when(&fake, &answers);
        let waits = answers.lock().unwrap();
        for id in [PICKED, WORE, THIRD] {
            ctl.public_avatars_command(Command::Equip { id: id.into(), name: "Paper Robot".into() });
            assert_eq!(crate::parts::public_avatars::drawn(&ctl.view()), Some(id));
        }
        drop(waits);
        let e = settled(&ctl);
        assert_eq!((e.id.as_str(), e.state), (THIRD, EquipState::Chosen));
        assert_eq!(*fake.worn.lock().unwrap(), THIRD);
        assert_eq!(writes(&sent), [format!("PUT /avatars/{THIRD}/select")]);
    }

    /// The same in the game, which was asked for the first one and is still loading it: nobody waits for that any longer.
    #[test]
    fn a_second_press_does_not_wait_for_the_first_ones_echo() {
        let g = Game::new(true, false);
        g.ctl.avatar_gun.lock().unwrap().change_wait = Some(std::time::Duration::from_secs(60));
        let press = |id: &str| g.ctl.public_avatars_command(Command::Equip { id: id.into(), name: "Paper Robot".into() });
        press(PICKED);
        assert!(until(|| g.asked() == [PICKED]));
        press(QUEST_ONLY);
        assert!(until(|| g.asked() == [PICKED, QUEST_ONLY]), "{:?}", g.asked());
        let said = vec![orbiters_core::osc::OscValue::Text(QUEST_ONLY.into())];
        g.ctl.osc_values.lock().unwrap().latest.record(orbiters_core::osc::AVATAR_CHANGE.into(), said, orbiters_core::clock::now_ns());
        let e = settled(&g.ctl);
        assert_eq!((e.id.as_str(), e.state), (QUEST_ONLY, EquipState::Worn));
    }

    use orbiters_core::vrchat_api::{Routed, Sent};
    use std::sync::Arc;

    const WORE: &str = "avtr_00000000-0000-4000-8000-000000000011";
    const PICKED: &str = "avtr_00000000-0000-4000-8000-000000000012";
    const PRIVATE: &str = "avtr_00000000-0000-4000-8000-000000000013";
    const QUEST_ONLY: &str = "avtr_00000000-0000-4000-8000-000000000014";
    const THIRD: &str = "avtr_00000000-0000-4000-8000-000000000015";

    /// VRChat as these tests have it (nothing reaches it): the account wears `worn`; two avatar lists of two places each,
    /// a third the account may no longer use (VRC+ ended); `held` changes with what is sent.
    struct Fake {
        worn: Mutex<String>,
        held: Mutex<Vec<(String, String, String)>>,
    }
    impl Fake {
        fn new(held: &[(&str, &str)]) -> Arc<Fake> {
            let held = held.iter().enumerate().map(|(n, (a, g))| (format!("fvrt_{n}"), a.to_string(), g.to_string())).collect();
            Arc::new(Fake { worn: Mutex::new(WORE.into()), held: Mutex::new(held) })
        }
        fn answer(&self, sent: &Sent) -> Routed {
            let url = sent.url.rsplit("/api/1").next().unwrap().to_string();
            let mut held = self.held.lock().unwrap();
            let me = |worn: &str| serde_json::json!({"id": "usr_test", "displayName": "Tester", "currentAvatar": worn});
            if let Some(id) = url.strip_prefix("/avatars/").and_then(|r| r.strip_suffix("/select")) {
                *self.worn.lock().unwrap() = id.to_string();
                return Routed::Answer(200, me(id));
            }
            if let Some(id) = url.strip_prefix("/avatars/") {
                let id = id.split('?').next().unwrap();
                let (status, platform) = match id {
                    PRIVATE => ("private", "standalonewindows"),
                    QUEST_ONLY => ("public", "android"),
                    _ => ("public", "standalonewindows"),
                };
                let name = if id == WORE { "Copper Owl" } else { "Paper Robot" }; // i18n: not shown (made-up avatars)
                return Routed::Answer(200, serde_json::json!({"id": id, "name": name, "releaseStatus": status, "unityPackages": [{"platform": platform, "variant": "standard", "assetUrl": "https://api.vrchat.cloud/api/1/file/file_00000000-0000-4000-8000-000000000001/1/file"}]}));
            }
            if url.starts_with("/favorite/groups") {
                return Routed::Answer(200, serde_json::json!([
                    {"name": "avatars1", "displayName": "Party", "type": "avatar"},
                    {"name": "avatars2", "displayName": "Cozy", "type": "avatar"},
                    {"name": "avatars3", "displayName": "Old VRC+", "type": "avatar"}
                ]));
            }
            if url.starts_with("/auth/user/favoritelimits") {
                return Routed::Answer(200, serde_json::json!({"maxFavoriteGroups": {"avatar": 2, "world": 4}, "maxFavoritesPerGroup": {"avatar": 2, "world": 100}}));
            }
            if url.starts_with("/favorites?type=avatar") {
                let offset: usize = url.rsplit_once("offset=").unwrap().1.parse().unwrap();
                let page: Vec<serde_json::Value> = held.iter().skip(offset).take(100).map(|(id, a, g)| serde_json::json!({"id": id, "type": "avatar", "favoriteId": a, "tags": [g]})).collect();
                return Routed::Answer(200, serde_json::Value::Array(page));
            }
            match sent.method.as_str() {
                "POST" => {
                    let body: serde_json::Value = serde_json::from_str(sent.body.as_deref().unwrap()).unwrap();
                    let id = format!("fvrt_new{}", held.len());
                    let (a, g) = (body["favoriteId"].as_str().unwrap().to_string(), body["tags"][0].as_str().unwrap().to_string());
                    held.push((id.clone(), a.clone(), g.clone()));
                    Routed::Answer(200, serde_json::json!({"id": id, "type": "avatar", "favoriteId": a, "tags": [g]}))
                }
                "DELETE" => {
                    let id = url.rsplit('/').next().unwrap().to_string();
                    held.retain(|(i, ..)| *i != id);
                    Routed::Answer(200, serde_json::json!({"success": {"message": "ok"}}))
                }
                _ => Routed::Answer(200, me(&self.worn.lock().unwrap())),
            }
        }
    }

    fn signed_in(fake: &Arc<Fake>) -> (Shared, Arc<Mutex<Vec<Sent>>>) {
        let ctl = crate::controller::Controller::new(orbiters_core::settings::Settings::default());
        let f = fake.clone();
        let sent = ctl.test_vrchat_routed(Arc::new(move |sent| f.answer(sent)));
        assert!(ctl.view().vrchat_login.user.is_some() && !ctl.view().vrchat.running);
        (ctl, sent)
    }

    /// The same, and VRChat answers nothing while `answers` is held.
    fn answered_when(fake: &Arc<Fake>, answers: &Arc<Mutex<()>>) -> (Shared, Arc<Mutex<Vec<Sent>>>) {
        let ctl = crate::controller::Controller::new(orbiters_core::settings::Settings::default());
        let (f, answers) = (fake.clone(), answers.clone());
        let sent = ctl.test_vrchat_routed(Arc::new(move |sent| {
            drop(answers.lock().unwrap());
            f.answer(sent)
        }));
        (ctl, sent)
    }

    fn until(what: impl Fn() -> bool) -> bool {
        let began = std::time::Instant::now();
        while began.elapsed() < std::time::Duration::from_secs(20) {
            if what() {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        false
    }

    fn writes(sent: &Arc<Mutex<Vec<Sent>>>) -> Vec<String> {
        sent.lock().unwrap().iter().filter(|s| s.method != "GET").map(|s| format!("{} {}", s.method, s.url.rsplit("/api/1").next().unwrap())).collect()
    }

    fn settled(ctl: &Shared) -> Equip {
        assert!(until(|| ctl.view().public_avatars.equip.as_ref().is_some_and(|e| e.state != EquipState::Busy)));
        ctl.view().public_avatars.equip.clone().unwrap()
    }

    /// Batch 1216 [14]: VRChat closed, Equip chooses the avatar for the account's next start (one `PUT …/select`), says
    /// what it put aside by name; Undo chooses that one again, and cannot be pressed twice.
    #[test]
    fn with_the_game_closed_equip_chooses_it_for_the_next_start_and_undo_puts_back() {
        let fake = Fake::new(&[]);
        let (ctl, sent) = signed_in(&fake);
        ctl.public_avatars_command(Command::Equip { id: PICKED.into(), name: "Paper Robot".into() });
        let e = settled(&ctl);
        assert_eq!(e.state, EquipState::Chosen);
        assert_eq!(e.previous, Some(Worn { id: WORE.into(), name: "Copper Owl".into() }));
        assert_eq!((e.undo_of, e.account), (None, None), "one VRChat account: not named");
        assert_eq!(writes(&sent), [format!("PUT /avatars/{PICKED}/select")]);
        assert_eq!(*fake.worn.lock().unwrap(), PICKED);
        ctl.public_avatars_command(Command::Undo);
        let e = settled(&ctl);
        assert_eq!((e.id.as_str(), e.state, e.undo_of.as_deref(), e.previous), (WORE, EquipState::Chosen, Some(PICKED), None));
        assert_eq!(*fake.worn.lock().unwrap(), WORE);
        ctl.public_avatars_command(Command::Undo);
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert_eq!(writes(&sent).len(), 2, "an Undo is not undone again");
    }

    /// An avatar no longer public, or with no PC build, is refused in plain words and nothing is chosen.
    #[test]
    fn an_avatar_that_cannot_be_worn_is_refused_before_anything_is_chosen() {
        let fake = Fake::new(&[]);
        let (ctl, sent) = signed_in(&fake);
        ctl.public_avatars_command(Command::Equip { id: PRIVATE.into(), name: "Gone".into() });
        assert_eq!(settled(&ctl).state, EquipState::Failed(Why::NotPublic));
        ctl.public_avatars_command(Command::Equip { id: QUEST_ONLY.into(), name: "Quest".into() });
        assert_eq!(settled(&ctl).state, EquipState::Failed(Why::NoPcBuild));
        assert!(writes(&sent).is_empty());
        assert_eq!(why_of(&orbiters_core::vrchat_api::Error::RateLimited(std::time::Duration::from_secs(30)).into()), Why::RateLimited { seconds: 30 });
        assert_eq!(why_of(&orbiters_core::vrchat_api::Error::NotFound.into()), Why::NotAllowed);
        assert!(Why::RateLimited { seconds: 30 }.says().contains("30"));
    }

    fn favorites(ctl: &Shared) -> Favorites {
        ctl.view().public_avatars.favorites.clone()
    }

    fn said(ctl: &Shared, after: u64) -> FavoriteSaid {
        assert!(until(|| favorites(ctl).said.as_ref().is_some_and(|s| s.id > after) && favorites(ctl).busy.is_none()));
        favorites(ctl).said.unwrap()
    }

    /// Batch 1216 [15]: the account's avatar favourites are read once (groups, limits, avatars: three asks, never one per
    /// avatar), then shown again from what was read; a Refresh reads again.
    #[test]
    fn avatar_favourites_are_read_once_with_their_lists_and_limits() {
        let fake = Fake::new(&[(PICKED, "avatars2")]);
        let (ctl, sent) = signed_in(&fake);
        let user = Some("usr_test");
        assert_eq!(favorites(&ctl).star(user, PICKED), Star::Unknown);
        ctl.public_avatars_command(Command::FavoritesRead { force: false });
        assert!(until(|| favorites(&ctl).read && !favorites(&ctl).reading));
        let f = favorites(&ctl);
        assert_eq!(f.star(user, PICKED), Star::On { group: "avatars2".into(), name: "Cozy".into() });
        assert_eq!(f.star(user, WORE), Star::Off);
        assert_eq!(f.groups.iter().map(|g| (g.tag.as_str(), g.name.as_str(), g.usable)).collect::<Vec<_>>(), [("avatars1", "Party", true), ("avatars2", "Cozy", true), ("avatars3", "Old VRC+", false)]);
        assert_eq!(f.per_group, 2);
        let asked = sent.lock().unwrap().len();
        ctl.public_avatars_command(Command::FavoritesRead { force: false });
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert_eq!(sent.lock().unwrap().len(), asked, "read a moment ago: nothing asked");
        ctl.public_avatars_command(Command::FavoritesRead { force: true });
        assert!(until(|| sent.lock().unwrap().len() > asked && !favorites(&ctl).reading));
        assert!(writes(&sent).is_empty(), "reading changes nothing");
    }

    /// Adding goes to the list asked for, a full list or one VRC+ no longer opens is refused before anything is sent and
    /// another is offered, no list chosen takes the first with room; removing takes it out of the list it is in.
    #[test]
    fn an_avatar_is_put_in_a_list_with_room_and_taken_out() {
        let fake = Fake::new(&[(WORE, "avatars1"), (PRIVATE, "avatars1")]);
        let (ctl, sent) = signed_in(&fake);
        let add = |group: Option<&str>| ctl.public_avatars_command(Command::Favorite { account: "usr_test".into(), avatar: PICKED.into(), name: "Paper Robot".into(), group: group.map(str::to_string), on: true });
        add(Some("avatars1"));
        let s = said(&ctl, 0);
        assert!(s.failed && s.words.contains("Party") && s.words.contains("full"), "{}", s.words);
        add(Some("avatars3"));
        let s = said(&ctl, s.id);
        assert!(s.failed && s.words.contains("VRC+"), "{}", s.words);
        assert!(writes(&sent).is_empty(), "refused before anything was sent");
        assert_eq!(favorites(&ctl).first_with_room(), Some("avatars2"));
        add(None);
        let s = said(&ctl, s.id);
        assert!(!s.failed && s.words.contains("Cozy"), "{}", s.words);
        assert_eq!(favorites(&ctl).star(Some("usr_test"), PICKED), Star::On { group: "avatars2".into(), name: "Cozy".into() });
        ctl.public_avatars_command(Command::Favorite { account: "usr_test".into(), avatar: PICKED.into(), name: "Paper Robot".into(), group: None, on: false });
        let s = said(&ctl, s.id);
        assert!(!s.failed && s.words.contains("Cozy"), "{}", s.words);
        assert_eq!(favorites(&ctl).star(Some("usr_test"), PICKED), Star::Off);
        let w = writes(&sent);
        assert_eq!(w.len(), 2, "{w:?}");
        assert!(w[0] == "POST /favorites" && w[1].starts_with("DELETE /favorites/fvrt_new"), "{w:?}");
    }

    /// Signed out of VRChat: a press says to sign in, and nothing is read or sent.
    #[test]
    fn signed_out_a_favourite_press_says_to_sign_in() {
        let ctl = crate::controller::Controller::new(orbiters_core::settings::Settings::default());
        ctl.public_avatars_command(Command::FavoritesRead { force: true });
        ctl.public_avatars_command(Command::Favorite { account: "usr_test".into(), avatar: PICKED.into(), name: "Paper Robot".into(), group: None, on: true });
        let s = favorites(&ctl).said.unwrap();
        assert!(s.failed && s.words == tr(FAV_SIGN_IN));
        assert!(!favorites(&ctl).reading);
    }

}
