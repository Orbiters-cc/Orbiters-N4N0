//! N4N0 as a VRChat launcher, on the desktop Home page (REQUEST10): the friends list in the right column (or a rail
//! of pictures on a narrow window, which opens it as a drawer), the two Play buttons and a received invite's card at
//! the top of Home, a person's profile in a modal, request an invite and boop on the row and in the modal.
//!
//! The page reads the contract's [`LauncherState`] (`orbiters_core::launcher`, filled by the controller) and sends its
//! [`Action`]s through [`crate::backend::Ctl::launcher`]; a press shows at once, before the service answers. Pictures
//! are textures handed in by URL ([`State::provide_picture`]); the page lists the ones it would draw
//! ([`State::wanted_pictures`]).

mod behind;
mod graph;
pub(crate) mod decor;
pub mod destinations;
pub(crate) mod hero;
pub mod list;
pub mod mine;
pub mod mac_vr;
mod modal;
pub(crate) mod options;
mod person_card;
mod person_groups;
pub mod points;
pub mod explorer_window;
pub mod previous;
mod row;
pub mod selection;
pub(crate) mod tool_uninstall;
pub(crate) mod vr_start;
pub mod states;
mod together;
mod visit;
mod ways;
pub(in crate::pages) mod world;

use orbiters_core::app_log::OrLog as _;
pub use hero::hero;
pub use mine::card as mine_card;
pub use options::show as options_dialog;

use super::Cx;
use orbiters_core::social::shared::SharedVisit;
use egui::{pos2, vec2, Align2, Color32, Id, Key, LayerId, Order, Pos2, Rect, Sense, Ui, UiBuilder};
use list::Row;
use orbiters_core::launcher::{Action, Friend, InstanceAccess, LauncherState, Presence, Rank, Status, Whereabouts};
use orbiters_core::launcher_reading::Coming;
use orbiters_i18n::{tr, tr_ctx};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::icons;
use orbiters_ui::theme::{self, Txt};
use orbiters_ui::{paint, widgets};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// The right column's width, and the page width under which it becomes the rail.
const COLUMN_MIN: f32 = 300.0;
const COLUMN_MAX: f32 = 372.0;
const COLUMN_FROM: f32 = 900.0;
/// The rail's width on a narrow window.
const RAIL_W: f32 = 64.0;
/// Room between the column and the page, and around the column.
pub const GAP: f32 = 16.0;
/// The column's fill: rows fade their banners into it.
pub fn column_fill() -> Color32 {
    theme::ink_900()
}

/// What the page beside Home's content shows at a width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Side {
    /// The full list, this wide.
    Column(f32),
    /// Pictures only; the list opens over the page.
    Rail,
}

/// The right side at a page `width`.
pub fn side(width: f32) -> Side {
    if width >= COLUMN_FROM {
        Side::Column((width * 0.3).clamp(COLUMN_MIN, COLUMN_MAX))
    } else {
        Side::Rail
    }
}

impl Side {
    pub fn width(self) -> f32 {
        match self {
            Side::Column(w) => w,
            Side::Rail => RAIL_W,
        }
    }
}

fn profile_account(data: &LauncherState) -> Option<&str> {
    match &data.source {
        orbiters_core::launcher::Source::SignedIn { user_id, .. } => Some(user_id),
        orbiters_core::launcher::Source::Database { account, .. } => Some(account),
        _ => None,
    }
}

/// The profile shown in the modal, the row it opened from, and since when (its opening and closing move).
struct Modal {
    /// A person who is not on the friend list (met in a room): the name they were shown with. No friend action; what VRChat
    /// says of them, once read ([`Action::OpenPerson`]).
    met_name: Option<String>,
    /// Their groups (batch 1239).
    groups: person_groups::Section,
    /// What moves of what they wear.
    worn: decor::Players,
    account: Option<String>,
    shared: Option<super::Job<Result<Arc<Vec<SharedVisit>>, ()>>>,
    sample_shared: Option<together::Shown>,
    /// The instance shared with them that is looked at, in place of what is read about them (batch 1260).
    visit: Option<visit::View>,
    id: String,
    from: Rect,
    opened: f64,
    closing: Option<f64>,
    /// What the window is made of in this frame.
    pane: orbiters_ui::glass::Pane,
    /// Selected presence heatmap period (defaults to 3 months weighted).
    heatmap_period: orbiters_core::presence_history::Period,
    /// Last `(person_id, period)` requested from the service for this modal.
    heatmap_asked: Option<(String, orbiters_core::presence_history::Period)>,
    /// When it was asked, until its answer was on show (the window's timing of a heatmap, in the app's log).
    heatmap_asked_at: Option<std::time::Instant>,
}

#[cfg(test)]
thread_local!(static ROSTER_IDS_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) });

/// The list holds its order for this long after the pointer last moved over it (seconds): a pointer left there is no press to come.
const STILL: f64 = 8.0;

/// How long "Dismiss all"'s Undo shows (seconds of the page's clock; the service takes it back for a little longer).
pub(in crate::pages) const UNDO_SHOWN: f64 = 6.0;

pub struct State {
    pub(in crate::pages) data: Arc<LauncherState>,
    /// Friends are still coming in, page by page ([`crate::state::Snapshot::friends_coming`]): `data` has those who are in, over the
    /// list there was. How many there are, and who is none, is not known yet.
    coming: bool,
    /// What `data` was made of meanwhile, and what was made.
    #[allow(clippy::type_complexity)]
    merged: Option<(Arc<LauncherState>, Arc<Option<Coming>>, Arc<LauncherState>)>,
    friend_ids: std::cell::RefCell<Option<(Arc<LauncherState>, HashSet<String>)>>,
    query: String,
    /// Sections closed by the person, kept between runs.
    folded: HashSet<String>,
    folded_read: bool,
    /// The rows for the data, the search and the folds they were made from.
    rows: Vec<Row>,
    keys: Vec<String>,
    tops: Vec<f32>,
    /// The data the rows were made for (held, so that its address is never handed to a newer state), the search, the folds.
    made_for: Option<(Arc<LauncherState>, String, u64, u64)>,
    /// The friends' bios, for the search, and those the rows were made with.
    bios: Arc<orbiters_core::friend_bios::Bios>,
    bios_for: Arc<orbiters_core::friend_bios::Bios>,
    /// Batch 1260: since when the pointer has not moved over the list (none: it is elsewhere). While someone is about to press a
    /// row ([`STILL`]), who stands where stays; `waiting`: the list has moved on meanwhile and is shown so after.
    pointing: Option<f64>,
    waiting: bool,
    folds: u64,
    /// The row at the list's top and how far into it, kept across refreshes.
    anchor: Option<(String, f32)>,
    /// Where the list began on screen when the anchor was the row under the pointer (while friends come in): it stays under it
    /// also when what is above the list goes.
    pointed: Option<f32>,
    /// What this page asked and when (its clock): shown at once.
    requested: HashMap<String, f64>,
    booped: HashMap<String, (f64, Option<String>)>,
    /// Invites, requests and boops put away here.
    dismissed: HashSet<String>,
    /// The boops "Dismiss all" just put away and when (the page's clock): their Undo shows at the list's top for [`UNDO_SHOWN`]
    /// (batch 1203); the count shown now, for the rows.
    undo: Option<(Vec<String>, f64)>,
    undo_shown: Option<usize>,
    modal: Option<Modal>,
    /// What the friends list is drawn on in this frame.
    column: orbiters_ui::glass::Pane,
    /// Where the list was drawn last and how far it was scrolled (the friends' graph takes its pictures from there), and that graph.
    listed: Option<(Rect, f32)>,
    graph: graph::FriendsGraph,
    /// The list over the page on a narrow window, and since when.
    drawer: Option<f64>,
    /// Tests: whose picture each row of the Notifications list or of Automation drew, and whether there was one.
    #[cfg(test)]
    pub(crate) row_faces: Vec<(String, bool)>,
    pictures: HashMap<String, egui::TextureHandle>,
    /// People whose kept picture was looked for and is not there (looked for again with new data).
    no_kept_face: HashSet<String>,
    /// The sizes of pictures on this computer shown here (they name their thumbnails), read once.
    local_sizes: HashMap<std::path::PathBuf, u64>,
    wanted: Vec<String>,
    /// A fixed clock (pictures of the page).
    now_fixed: Option<i64>,
    /// Where pictures not handed in are loaded (VRChat's pictures read with the signed-in session, through the service),
    /// and the session they are read with: set by [`State::wire`].
    loader: Option<crate::worlds::Pictures>,
    scope: Option<crate::controller::vrchat_data::Scope>,
    ctx: Option<egui::Context>,
    /// Data handed in from outside (pictures of the page): the snapshot's is then left alone.
    staged: bool,
    /// The VRChat profile the person chose for the next Play, and a new one they added here (REQUEST15 7a).
    chosen_profile: Option<u32>,
    added_profile: Option<u32>,
    /// The VRChat account the sign-in says is signed in now (`None` inside: none), once the page is wired to the service:
    /// the own-profile card shows only while it is the launcher's account too (REQUEST15 second pass, blocker 3).
    login: Option<Option<String>>,
    /// The list on show is the one last on show here, of the account whose saved session is being restored (REQUEST28): it
    /// shows whole, and nothing of it is pressed into VRChat before VRChat says who is signed in.
    held: bool,
    /// The account's own profile card (REQUEST15 7b), and the picture lists it asked for in this run.
    pub mine: mine::Mine,
    mine_listed: Vec<orbiters_core::launcher::PictureKind>,
    /// Whose picture each address is (REQUEST17: one kept per person, the one before shown until a new one arrived),
    /// for the data it was made from.
    owners: HashMap<String, String>,
    owners_for: Option<Arc<LauncherState>>,
    /// The data and session the whole list's pictures were last handed to the background for, and what was handed.
    warmed_for: Option<(Arc<LauncherState>, crate::controller::vrchat_data::Scope)>,
    warmed: u64,
    /// Where VRChat starts into, above the Play buttons (REQUEST20 2).
    pub places: destinations::Places,
    /// The guide to VRChat in a headset on a Mac.
    pub vr: mac_vr::Guide,
    /// VRChat's launch options' dialog while it is out (batch 1129 E1), and the last one's number.
    options: Option<options::Open>,
    options_serial: u64,
    /// Social (batch 1201 D): a press on a row picks that person's conversation instead of opening their profile; the one
    /// picked, until the page takes it; the one whose conversation shows (lit).
    pub(in crate::pages) picking: bool,
    pub(in crate::pages) picked: Option<String>,
    pub(in crate::pages) selected: Option<String>,
    /// Stand-in presence heatmap for screenshots of the profile modal.
    stand_in_heatmap: Option<orbiters_core::presence_history::PresenceHeatmap>,
    /// Animated pictures for the screenshots, by their address.
    stand_in_worn: Option<Arc<HashMap<String, Vec<u8>>>>,
    /// Screenshots: friend id forced into hover state in the "Want to play with you" grid so the top-right `×` & tooltip show.
    pub(in crate::pages) play_hover: Option<String>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            data: Arc::new(LauncherState::default()),
            coming: false,
            merged: None,
            friend_ids: Default::default(),
            query: String::new(),
            folded: HashSet::new(),
            folded_read: false,
            rows: Vec::new(),
            keys: Vec::new(),
            tops: vec![0.0],
            made_for: None,
            bios: Default::default(),
            bios_for: Default::default(),
            pointing: None,
            waiting: false,
            folds: 0,
            anchor: None,
            pointed: None,
            requested: HashMap::new(),
            booped: HashMap::new(),
            dismissed: HashSet::new(),
            undo: None,
            undo_shown: None,
            modal: None,
            column: Default::default(),
            drawer: None,
            listed: None,
            graph: Default::default(),
            #[cfg(test)]
            row_faces: Vec::new(),
            pictures: HashMap::new(),
            no_kept_face: HashSet::new(),
            local_sizes: HashMap::new(),
            wanted: Vec::new(),
            now_fixed: None,
            loader: None,
            scope: None,
            ctx: None,
            staged: false,
            chosen_profile: None,
            added_profile: None,
            login: None,
            held: false,
            mine: mine::Mine::default(),
            mine_listed: Vec::new(),
            owners: HashMap::new(),
            owners_for: None,
            warmed_for: None,
            warmed: 0,
            places: destinations::Places::default(),
            vr: Default::default(),
            options: None,
            options_serial: 0,
            picking: false,
            picked: None,
            selected: None,
            stand_in_heatmap: None,
            stand_in_worn: None,
            play_hover: None,
        }
    }
}

impl State {
    /// A friends-only instance checks its owner's membership against the current roster.
    fn has_friend(&self, id: &str) -> bool {
        let mut ids = self.friend_ids.borrow_mut();
        if ids.as_ref().is_none_or(|(from, _)| !Arc::ptr_eq(from, &self.data)) {
            #[cfg(test)]
            ROSTER_IDS_READ.with(|count| count.set(count.get() + self.data.friends.len()));
            *ids = Some((self.data.clone(), self.data.everyone().map(|friend| friend.id.clone()).collect()));
        }
        ids.as_ref().is_some_and(|(_, ids)| ids.contains(id))
    }

    /// What the controller knows now (the page keeps where the person was in the list).
    pub fn set_data(&mut self, data: Arc<LauncherState>) {
        self.no_kept_face.clear();
        *self.friend_ids.get_mut() = None;
        self.data = data;
        self.staged = true;
    }

    /// Each frame, before Home draws: the controller's state (the same `Arc` while nothing changed) and the loader of
    /// the pictures it names.
    pub fn wire(&mut self, ctx: &egui::Context, cx: &Cx) {
        if !self.staged {
            self.take_list(cx.snap);
        }
        if self.loader.is_none() {
            self.loader = Some(crate::worlds::Pictures::with_backend(ctx, Some(cx.ctl.clone())));
            self.ctx = Some(ctx.clone());
        }
        let scope = crate::controller::vrchat_data::Scope::of(cx.snap);
        // Another account (or nobody's): nothing of the one before stays in this window's memory.
        if self.scope.as_ref().is_some_and(|s| s.account().is_some() && s.account() != scope.account()) {
            crate::worlds::at_once::account_is(scope.account().as_ref());
        }
        self.scope = Some(scope);
        // The service's sign-in, against the service's list; data handed in for pictures of the page is its own.
        if !self.staged {
            // Only the account VRChat verified counts (verify-r21 Major 2): a name shown while connecting is not proof
            // of whose list this is.
            let login = &cx.snap.vrchat_login;
            self.held = held(&self.data, login);
            // (A list kept from before is the service's word of whose it is, for the very member and account being restored.)
            let kept = match &self.data.source {
                orbiters_core::launcher::Source::SignedIn { user_id, .. } if self.held => Some(user_id.clone()),
                _ => None,
            };
            self.login = Some(login.user.as_ref().map(|u| u.id.clone()).or(kept));
        }
        self.mask_if_stale();
        self.warm_pictures();
    }

    /// The list as the service has it, with the friends who are in so far over it while it is still being read.
    pub(in crate::pages) fn take_list(&mut self, snap: &crate::state::Snapshot) {
        self.bios = snap.friend_bios.arc();
        let list = snap.launcher.arc();
        let coming = snap.friends_coming.arc();
        let same = self.merged.as_ref().is_some_and(|(l, c, _)| Arc::ptr_eq(l, &list) && Arc::ptr_eq(c, &coming));
        if !same {
            self.merged = coming.as_ref().as_ref().and_then(|c| c.over(&list)).map(|merged| (list.clone(), coming.clone(), Arc::new(merged)));
        }
        self.coming = self.merged.is_some();
        let data = self.merged.as_ref().map_or(list, |(.., merged)| merged.clone());
        if !Arc::ptr_eq(&data, &self.data) {
            self.no_kept_face.clear();
            *self.friend_ids.get_mut() = None;
            self.data = data;
            // Someone opened by their name alone while their page was still to come: a friend like the others.
            if let Some(m) = self.modal.as_mut().filter(|m| m.met_name.is_some()) {
                if self.data.friends.iter().any(|f| f.id == m.id) {
                    m.met_name = None;
                }
            }
            self.take_back_failed();
        }
    }

    /// Whether friends are still coming in: who is not in the list may be one.
    pub(in crate::pages) fn coming(&self) -> bool {
        self.coming
    }

    /// How many are in the game, on the website and altogether, as every count of the page gives them; none while friends are still
    /// coming in: any number would be wrong.
    fn numbers(&self) -> Option<(usize, usize, usize)> {
        (!self.coming).then(|| list::counts(&self.data))
    }

    /// Whether `id`'s place among the friends is known: where they are now, or that they are no friend. Else their page is still to
    /// come, and what is shown of them (if anything) is from before.
    fn knows(&self, id: &str) -> bool {
        self.merged.as_ref().is_none_or(|(_, coming, _)| coming.as_ref().as_ref().is_some_and(|c| c.knows(id)))
    }

    /// What is said of `id`, who has no row in the list: a friend nobody here can name yet is one all the same; and while friends
    /// are still coming in, only that.
    pub(in crate::pages) fn not_listed(&self, id: &str) -> &'static str {
        if self.data.is_friend(id) {
            tr("Friend")
        } else if self.coming {
            tr("Reading your friends…")
        } else {
            tr("Not in your friends list")
        }
    }

    /// The people's pictures of the data, each address with whose it is: the account's own, invites and boops, then
    /// the friends in the order the sectioned list shows them (favourites in the game by their groups, in the game, on
    /// the website, offline: every section open), then anyone in none, each once. The background asks them in this order,
    /// so what the list shows first comes first (the rows on screen are asked before all of them). A person's picture is the one
    /// their row shows; an invite's or a boop's other picture of someone on the list is nobody's (kept by its address:
    /// one picture a person, two would replace each other at every look).
    fn people_pictures(data: &LauncherState) -> Vec<(String, Option<String>)> {
        let icons: HashMap<&str, &str> = data.friends.iter().chain(data.me.iter()).map(|f| (f.id.as_str(), f.look.icon.as_str())).collect();
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        let mut add = |url: &str, user: &str| {
            let user = if icons.get(user).is_none_or(|icon| *icon == url) { user } else { "" };
            if url.starts_with("https://") && seen.insert((url.to_string(), user.to_string())) {
                out.push((url.to_string(), (!user.is_empty()).then(|| user.to_string())));
            }
        };
        if let Some(me) = &data.me {
            add(&me.look.icon, &me.id);
        }
        for i in &data.invites {
            add(&i.from_icon, &i.from_id);
        }
        for b in &data.boops {
            add(&b.from_icon, &b.from_id);
        }
        for row in list::rows(data, "", &HashSet::new()) {
            if let Row::Person { friend, .. } = row {
                if let Some(f) = data.friends.get(friend) {
                    add(&f.look.icon, &f.id);
                }
            }
        }
        for f in &data.friends {
            add(&f.look.icon, &f.id);
        }
        out
    }

    /// The whole list's pictures to the background (REQUEST17), when the list or the session changed: kept ones are
    /// shown at once from then on, missing ones come from VRCX's or VRCNext's copies or, slowly, from VRChat.
    fn warm_pictures(&mut self) {
        let (Some(_), Some(scope)) = (self.loader.as_ref(), self.scope.clone()) else { return };
        if self.stale() || self.warmed_for.as_ref().is_some_and(|(d, s)| Arc::ptr_eq(d, &self.data) && *s == scope) {
            return;
        }
        self.warmed_for = Some((self.data.clone(), scope.clone()));
        let items = Self::people_pictures(&self.data);
        let hash = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (&scope, &items).hash(&mut h);
            h.finish()
        };
        if hash != self.warmed && !items.is_empty() {
            self.warmed = hash;
            if let Some(loader) = self.loader.as_mut() {
                loader.warm_profiles(&scope, items);
            }
            // Who has no picture address at all (their row shows the letter whatever the cache does), for the log.
            let without: Vec<String> = self.data.friends.iter().filter(|f| f.look.icon.is_empty()).map(|f| crate::worlds::profile_pictures::who(Some(&f.id))).collect();
            if !without.is_empty() {
                let shown: Vec<&str> = without.iter().take(40).map(String::as_str).collect();
                crate::worlds::profile_pictures::note(&format!("{} of {} friends have no picture address: {}", without.len(), self.data.friends.len(), shown.join(" "))); // i18n: not shown (a log line)
            }
        }
    }

    /// Whose picture `url` is, in the data on show.
    fn owner_of(&mut self, url: &str) -> Option<String> {
        if !self.owners_for.as_ref().is_some_and(|d| Arc::ptr_eq(d, &self.data)) {
            self.owners = Self::people_pictures(&self.data).into_iter().rev().filter_map(|(u, user)| Some((u, user?))).collect();
            self.owners_for = Some(self.data.clone());
        }
        self.owners.get(url).cloned()
    }

    /// Whether the list on show is the one last on show, of the account whose session is being restored.
    pub fn held(&self) -> bool {
        self.held
    }

    /// Whether the list on show is a VRChat account's that is no longer the one signed in (signed out, or another account
    /// signed in), before the service's next look replaces it (REQUEST15 third pass, blocker 2): nothing of it is shown,
    /// pressed, opened or loaded meanwhile.
    pub fn stale(&self) -> bool {
        match (&self.data.source, &self.login) {
            (orbiters_core::launcher::Source::SignedIn { user_id, .. }, Some(login)) => login.as_deref() != Some(user_id.as_str()),
            _ => false,
        }
    }

    /// The same frame the list goes stale: its profile window and its drawer close, what was asked for it is dropped.
    fn mask_if_stale(&mut self) {
        if self.stale() || self.modal.as_ref().is_some_and(|m| m.account.as_deref() != profile_account(&self.data)) {
            self.modal = None;
            self.graph = Default::default();
            self.drawer = None;
            self.wanted.clear();
        }
    }

    /// Pictures of the page: the VRChat account signed in now (`None`: signed out), against the list handed in.
    pub fn stand_in_login(&mut self, account: Option<String>) {
        self.login = Some(account);
        self.mask_if_stale();
    }

    /// A picture by its URL, once loaded.
    pub fn provide_picture(&mut self, url: &str, texture: egui::TextureHandle) {
        self.pictures.insert(url.to_string(), texture);
    }

    /// Whether the friends/launcher pane holds decoded pictures or its background loader that can be shed while unseen.
    pub fn has_unseen_cache(&self) -> bool {
        !self.holds() && (self.loader.is_some() || self.pictures.keys().any(|k| k.starts_with("kept-face:")))
    }

    /// Releases the background picture loader (and its 3 worker threads) plus cached kept-face textures; disk cache
    /// re-hydrates them seamlessly when Home or Social is viewed again.
    pub fn release_pictures(&mut self) -> bool {
        if !self.has_unseen_cache() {
            return false;
        }
        let mut shed = self.loader.take().is_some();
        let before = self.pictures.len();
        self.pictures.retain(|k, _| !k.starts_with("kept-face:"));
        if self.pictures.len() < before {
            self.pictures.shrink_to_fit();
            shed = true;
        }
        self.no_kept_face.clear();
        self.no_kept_face.shrink_to_fit();
        shed
    }

    /// The pictures the last frame would have drawn and did not have (the controller loads them).
    #[allow(dead_code)]
    pub fn wanted_pictures(&self) -> &[String] {
        &self.wanted
    }

    /// Pictures of the page: whether pictures asked of the loader are still being read.
    pub fn stand_in_pictures_loading(&self) -> bool {
        self.loader.as_ref().is_some_and(|l| l.loading())
    }

    /// Pictures of the page: what the search finds in bios.
    pub fn stand_in_bios(&mut self, bios: orbiters_core::friend_bios::Bios) {
        self.bios = Arc::new(bios);
    }

    /// Pictures of the page: a fixed clock, the search typed.
    pub fn stand_in(&mut self, now: i64, query: &str) {
        self.now_fixed = Some(now);
        self.query = query.to_string();
        self.folded_read = true;
    }

    /// Pictures of the page: a boop sent at `clock` (its animation), a request, something put away.
    pub fn stand_in_boop(&mut self, to: &str, clock: f64, emoji: Option<String>) {
        self.note(clock, &Action::Boop { to: to.into(), emoji });
    }

    pub fn stand_in_request(&mut self, to: &str, clock: f64) {
        self.note(clock, &Action::RequestInvite { to: to.into() });
    }

    pub fn stand_in_dismiss(&mut self, id: &str) {
        self.dismissed.insert(id.to_string());
    }

    /// Pictures of the page: "Dismiss all" just put `count` boops away (its Undo showing, whatever the picture's clock).
    pub fn stand_in_undone(&mut self, count: usize) {
        self.undo = Some(((0..count).map(|i| format!("not_undone_{i}")).collect(), f64::INFINITY));
    }

    /// Pictures of the page: these sections folded (never saved).
    pub fn stand_in_folded(&mut self, sections: &[&str]) {
        self.folded = sections.iter().map(|s| s.to_string()).collect();
        self.folds += 1;
    }

    /// Pictures of the page: the VRChat profile chosen for the next Play.
    pub fn stand_in_profile(&mut self, profile: u32) {
        self.chosen_profile = Some(profile);
    }

    /// Screenshots: `id`'s VRChat profile read, with these links in its bio (Social shows them by the name).
    pub fn stand_in_profile_links(&mut self, id: &str, links: Vec<String>) {
        let mut data = (*self.data).clone();
        if let Some(friend) = data.friends.iter().find(|f| f.id == id).cloned() {
            data.profile = Some(orbiters_core::launcher::Profile { friend, links, ..Default::default() });
        }
        self.set_data(Arc::new(data));
    }

    /// Screenshots: force-hover a tile in the "Want to play with you" grid so its top-right `×` & tooltip show.
    pub fn stand_in_play_hover(&mut self, id: Option<&str>) {
        self.play_hover = id.map(str::to_string);
    }

    /// The list's data (tests).
    #[cfg(test)]
    pub fn data_for_tests(&self) -> Arc<LauncherState> {
        self.data.clone()
    }

    /// The profile window open, whose (tests).
    #[cfg(test)]
    pub fn modal_open(&self) -> Option<&str> {
        self.modal.as_ref().filter(|m| m.closing.is_none()).map(|m| m.id.as_str())
    }

    /// Opens a person's profile as if their row was pressed at `from`.
    pub fn open_profile(&mut self, ctx: &egui::Context, id: &str, from: Rect) {
        self.modal = Some(Modal {
            met_name: None,
            groups: Default::default(),
            worn: Default::default(),
            account: profile_account(&self.data).map(str::to_owned),
            id: id.to_string(),
            from,
            opened: anim::time(ctx),
            closing: None,
            heatmap_period: orbiters_core::presence_history::Period::default(),
            heatmap_asked: None,
            heatmap_asked_at: None,
            pane: orbiters_ui::glass::Pane::default(),
            shared: None,
            sample_shared: None,
            visit: None,
        });
    }

    /// Someone's window, from anywhere they are shown by their id and `name`: a friend's or the account's own whole, anyone
    /// else's by what VRChat says of them (with a session to ask it; a copy's says what this computer knows).
    pub(in crate::pages) fn open_person(&mut self, ctx: &egui::Context, cx: &mut Cx, id: &str, name: &str, from: Rect) {
        let clock = anim::time(ctx);
        if self.data.me.iter().chain(&self.data.friends).any(|f| f.id == id) {
            self.open_profile(ctx, id, from);
            self.act(cx, clock, Action::OpenProfile { id: id.into() });
        } else {
            self.open_met_profile(ctx, id, name, from);
            if modal::reads_people(self) {
                self.act(cx, clock, Action::OpenPerson { id: id.into(), name: name.into() });
            }
        }
    }

    pub(crate) fn open_met_profile(&mut self, ctx: &egui::Context, id: &str, name: &str, from: Rect) {
        self.open_profile(ctx, id, from);
        if let Some(modal) = &mut self.modal {
            modal.met_name = Some(name.to_string());
        }
    }

    /// A read belongs to one open profile, including when a stranger was picked from the room.
    /// This does not replace the conversation's independent history or an overlay subscription.
    fn shared_visits(&mut self, ctx: &egui::Context) -> together::Shown {
        use together::Shown;
        let Some(modal) = self.modal.as_mut() else { return Shown::Loading };
        if let Some(sample) = &modal.sample_shared {
            return sample.clone();
        }
        let Some(account) = modal.account.as_ref() else { return Shown::Visits(Arc::default()) };
        if cfg!(test) || self.now_fixed.is_some() || !orbiters_core::vrchat_accounts::is_user_id(account) {
            return Shown::Visits(Arc::default());
        }
        let job = modal.shared.get_or_insert_with(|| {
            let person = modal.id.clone();
            let account = account.clone();
            super::Job::spawn(ctx, move || {
                orbiters_core::social::shared::read(&account, &person).map(Arc::new).map_err(|e| {
                    orbiters_core::log_warn!("social: reading shared visits failed ({e})", e = e); // i18n: not shown
                })
            })
        });
        if let Some(result) = job.poll() {
            match result {
                Ok(visits) => Shown::Visits(visits.clone()),
                Err(()) => Shown::Failed,
            }
        } else if job.running() {
            Shown::Loading
        } else {
            Shown::Failed
        }
    }

    pub fn stand_in_shared(&mut self, visits: Vec<SharedVisit>) {
        if let Some(m) = self.modal.as_mut() {
            m.sample_shared = Some(together::Shown::Visits(Arc::new(visits)));
        }
    }

    pub fn stand_in_shared_read(&mut self, failed: bool) {
        if let Some(m) = self.modal.as_mut() {
            m.sample_shared = Some(if failed { together::Shown::Failed } else { together::Shown::Loading });
        }
    }

    /// Shows this instance shared with them, inside their profile.
    fn open_visit(&mut self, visit: SharedVisit, clock: f64) {
        if let Some(m) = self.modal.as_mut() {
            m.visit = Some(visit::View::new(visit, clock));
        }
    }

    /// Screenshots: an instance shared with them, and who was there.
    pub fn stand_in_visit(&mut self, visit: SharedVisit, people: Vec<orbiters_core::social::shared::Present>, clock: f64) {
        if let Some(m) = self.modal.as_mut() {
            m.visit = Some(visit::View::new(visit, clock).with(people));
        }
    }

    fn open_shared(&mut self, cx: &mut Cx, v: &SharedVisit) {
        if let Some(m) = self.modal.as_ref().filter(|m| m.met_name.is_none()) {
            self.act(cx, m.opened, Action::CloseProfile);
            cx.ctl.social(crate::controller::social::Command::ClosePresence { surface: crate::ipc::PresenceSurface::Desktop });
        }
        self.modal = None;
        self.drawer = None;
        cx.go = Some(super::Go::Shared {
            world_id: v.place.world_id.clone(),
            instance: v.place.instance_id.clone(),
            name: v.place.world_name.clone(),
            at: v.start.max(0) as u64,
            end: v.end.map(|t| t.max(0) as u64),
        });
    }

    fn requested_at(&self, cx: &Cx, id: &str) -> Option<i64> {
        let orbiters_core::launcher::Source::SignedIn { user_id, .. } = &self.data.source else { return None };
        cx.snap.social.requested_at(user_id, id, self.now())
    }

    /// Screenshots: supplies a deterministic presence heatmap for the profile modal.
    pub fn stand_in_heatmap(&mut self, heatmap: orbiters_core::presence_history::PresenceHeatmap) {
        if let Some(m) = self.modal.as_mut() {
            m.heatmap_period = heatmap.period;
        }
        self.stand_in_heatmap = Some(heatmap);
    }

    /// Opens the list over the page (the rail's button).
    pub fn open_drawer(&mut self, ctx: &egui::Context) {
        self.drawer = Some(anim::time(ctx));
    }

    pub(in crate::pages) fn now(&self) -> i64 {
        self.now_fixed.unwrap_or_else(|| {
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
        })
    }

    /// A place chosen on a card of N4N0's chat (batch 1129 I): Where takes it at its next frame, as a row of the previous
    /// instances (a new instance of the world when `new`).
    pub fn choose_from_n4n0(&mut self, visit: previous::Visit, new: bool) {
        self.places.from_n4n0 = Some((visit, new));
        self.places.bring();
    }

    /// An instance of a group's event chosen in its window (batch 1215): Where takes it at its next frame, as a friend's
    /// instance chosen with Select is.
    pub fn choose_from_event(&mut self, visit: previous::Visit, title: String, picture: Option<String>) {
        self.places.from_event = Some((visit, selection::Origin::Event { title, picture }));
        self.places.bring();
    }

    /// Whether there is anything to show: what the controller read, or VRChat to start. Until then (a Mac, the
    /// service not yet started) Home is as it was.
    pub fn shown(&self) -> bool {
        let d = &self.data;
        !matches!(d.source, orbiters_core::launcher::Source::Nothing) || d.possible.play || d.game != orbiters_core::launcher::Game::NotRunning
    }

    /// Screenshots: VRChat's launch options open over Home (out of the Play heading's place), on the profile chosen, with
    /// `extra` typed in its extra arguments.
    pub(crate) fn stand_in_options(&mut self, extra: Option<&str>) {
        options::stand_in(self, extra);
    }

    /// Home is left, for another page or as a headset's game begins.
    pub fn left(&mut self) {
        self.vr.left();
    }

    /// A friend's profile (or another of its windows) is open, or the account's own is being changed
    /// (`crate::window_rest`).
    pub fn holds(&self) -> bool {
        self.modal.is_some() || self.graph_up() || self.mine.editing.is_some() || self.places.previous.is_up() || self.vr.is_up() || self.options.is_some()
    }

    /// A boop or request the service could not send: its "Sent" (shown at the press) is taken back; the toast says why.
    fn take_back_failed(&mut self) {
        if let Some(orbiters_core::launcher::Notice::Failed { to, action, .. }) = &self.data.notice {
            match action {
                orbiters_core::launcher::SentKind::Boop => {
                    self.booped.remove(to);
                }
                orbiters_core::launcher::SentKind::RequestInvite => {
                    self.requested.remove(to);
                }
                _ => {}
            }
        }
    }

    /// Whether a note about someone can be written now: VRChat keeps it for the account whose list this is, signed in here.
    pub(in crate::pages) fn writes_notes(&self) -> bool {
        !super::in_dashboard() && states::live(&self.data) == states::Live::SignedIn && !self.data.elsewhere && !self.held && !self.stale()
    }

    /// The boop's state for `friend` (the boop choice, batch 1215): as the profile's own boop button says it.
    pub(in crate::pages) fn boop_reach(&self, friend: &orbiters_core::launcher::Friend, clock: f64) -> states::Reach {
        states::boop(&self.data, friend, self.booped.get(&friend.id).map(|b| b.0), clock, self.now())
    }

    /// Sends `action` and shows it at once.
    pub(in crate::pages) fn act(&mut self, cx: &Cx, clock: f64, action: Action) {
        self.press(clock, action, |a| cx.ctl.launcher(a));
    }

    /// Sends `action` bound to `account`, whatever list is on show: the service does it for that account signed in, and for
    /// no other.
    fn act_for(&mut self, cx: &Cx, clock: f64, account: String, action: Action) {
        self.note(clock, &action);
        if !cx.ctl.launcher(Action::As { account, action: Box::new(action.clone()) }) {
            self.unnote(&action);
        }
    }

    /// [`Self::act`] with the sending given: shows the press, sends it bound to the account on show, and takes the
    /// press back when it never reached the service.
    fn press(&mut self, clock: f64, action: Action, send: impl FnOnce(Action) -> bool) {
        // A list whose account is gone takes no press of its own; the Play buttons and the profile chips, which are
        // this computer's and not the list's, still start VRChat (sent bound to no account: nothing of the old list goes).
        if self.stale() || self.held {
            // A held list's "Try again" asks Orbiters and VRChat for the session again: it reaches nobody (batch 1129 B: the
            // list waiting for Orbiters had no way out).
            if local_play(&action) || (self.held && !self.stale() && action == Action::Refresh) {
                send(action);
            }
            return;
        }
        self.note(clock, &action);
        if !send(self.as_shown(action.clone())) {
            // Never reached the service: nothing went, so nothing says it did.
            self.unnote(&action);
        }
    }

    /// Tests: a button of Home pressed on the list of `snap`, as this window shows it. Whether anything was sent.
    #[cfg(test)]
    pub(crate) fn press_for_tests(snap: &crate::state::Snapshot, action: Action, send: impl FnOnce(Action) -> bool) -> bool {
        let login = &snap.vrchat_login;
        let mut home = State { data: snap.launcher.arc(), login: Some(login.user.as_ref().map(|u| u.id.clone())), held: held(&snap.launcher, login), ..Default::default() };
        let mut sent = false;
        home.press(0.0, action, |a| {
            sent = send(a);
            sent
        });
        sent
    }

    /// The action bound to the VRChat account whose list is on show: the service sends nothing with another one.
    fn as_shown(&self, action: Action) -> Action {
        match &self.data.source {
            orbiters_core::launcher::Source::SignedIn { user_id, .. } if !user_id.is_empty() => Action::As { account: user_id.clone(), action: Box::new(action) },
            // Stream V round 2: VRCX's / VRCNext's followed copy: its places (an invite, a friend's instance) and their
            // dismissal go bound to its account, so that they go only while that copy is the one on show.
            orbiters_core::launcher::Source::Database { following: true, account, .. }
                if !account.is_empty()
                    && matches!(
                        action,
                        Action::AcceptInvite { .. } | Action::AcceptInviteOn { .. } | Action::AcceptInviteRunning { .. } | Action::PlayAt { .. } | Action::JoinRunning { .. } | Action::Play { destination: Some(_), .. } | Action::Dismiss { .. } | Action::DismissBoops { .. } | Action::UndoDismiss { .. }
                    ) =>
            {
                Action::As { account: account.clone(), action: Box::new(action) }
            }
            _ => action,
        }
    }

    /// Takes back what [`Self::note`] showed for `action`.
    fn unnote(&mut self, action: &Action) {
        match action {
            Action::RequestInvite { to } => {
                self.requested.remove(to);
            }
            Action::Boop { to, .. } => {
                self.booped.remove(to);
            }
            Action::Dismiss { id } => {
                self.dismissed.remove(id);
            }
            Action::DismissBoops { ids } => {
                for id in ids {
                    self.dismissed.remove(id);
                }
                self.undo = None;
            }
            _ => {}
        }
    }

    /// What a press shows before the service answers.
    fn note(&mut self, clock: f64, action: &Action) {
        match action {
            Action::RequestInvite { to } => {
                self.requested.insert(to.clone(), clock);
            }
            Action::Boop { to, emoji } => {
                self.booped.insert(to.clone(), (clock, emoji.clone()));
            }
            Action::Dismiss { id } => {
                self.dismissed.insert(id.clone());
            }
            Action::DismissBoops { ids } => {
                self.dismissed.extend(ids.iter().cloned());
                self.undo = Some((ids.clone(), clock));
            }
            Action::UndoDismiss { ids } => {
                for id in ids {
                    self.dismissed.remove(id);
                }
                self.undo = None;
            }
            _ => {}
        }
    }

    /// How many "Dismiss all" just put away while its Undo still shows at `clock` (batch 1203).
    pub(in crate::pages) fn undo_count(&mut self, clock: f64) -> Option<usize> {
        if self.undo.as_ref().is_some_and(|(_, at)| clock - at > UNDO_SHOWN) {
            self.undo = None;
        }
        self.undo.as_ref().map(|(ids, _)| ids.len())
    }

    /// The boops of the received rows listed now (the search applied): what "Dismiss all" puts away.
    pub(in crate::pages) fn listed_boops(&self) -> Vec<String> {
        list::received(&self.data, &self.dismissed, &self.query).into_iter().filter(|(_, boop)| *boop).map(|(id, _)| id).collect()
    }

    /// "Dismiss all"'s Undo pressed: those boops back.
    pub(in crate::pages) fn undo_ids(&self) -> Vec<String> {
        self.undo.as_ref().map(|(ids, _)| ids.clone()).unwrap_or_default()
    }

    /// How many people are at `place`: in your own instance as VRChat's log has them, else as VRChat said it lately; none when
    /// neither does. At least one: the friend there.
    pub(super) fn people_at(&self, snap: &crate::state::Snapshot, place: &orbiters_core::launcher::Place) -> Option<u32> {
        let at = format!("{}:{}", place.world_id, place.instance_id);
        let own = crate::controller::social::own_instance(snap).is_some_and(|own| own == at).then(|| snap.vrchat.world.players.len() as u32);
        own.filter(|n| *n > 1).or_else(|| self.data.people.get(&at).copied()).filter(|n| *n > 0)
    }

    /// The picture of the account last seen on a VRChat profile: the one signed in here, a linked one or a friend, known by the
    /// id VRChat's log gives while it runs, else by its name (one account has a name at a time).
    pub(super) fn profile_face(&mut self, snap: &crate::state::Snapshot, p: &orbiters_core::launcher::GameProfile) -> Option<egui::TextureHandle> {
        let id = snap.vrchat.runs.iter().find(|r| r.profile_known && r.profile == p.profile).and_then(|r| r.account_id.clone());
        let name = p.account.as_deref().unwrap_or_default();
        if name.is_empty() && id.is_none() {
            return None;
        }
        let is = |i: &str, n: &str| id.as_deref().map_or(n == name, |id| id == i);
        let data = self.data.clone();
        let known = data.me.iter().chain(&data.friends).find(|f| is(&f.id, &f.name)).map(|f| (f.look.icon.clone(), f.id.clone()));
        let linked = || snap.vrchat_link.accounts.iter().find(|a| is(&a.vrchat_id, &a.display_name)).map(|a| (a.image_url.clone(), a.vrchat_id.clone()));
        let (url, user) = known.or_else(linked).or_else(|| Some((String::new(), id.clone()?)))?;
        self.face(&url, &user)
    }

    pub(in crate::pages) fn picture(&mut self, url: &str) -> Option<egui::TextureHandle> {
        // Nothing of a list whose account is gone is asked for (a picture would be read with the session of now).
        if url.is_empty() || self.stale() {
            return None;
        }
        if let Some(found) = self.pictures.get(url) {
            return Some(found.clone());
        }
        // Loaded on its own threads (three, newest first, kept small on this computer): never waits here.
        let user = if url.starts_with("https://") { self.owner_of(url) } else { None };
        if let (Some(loader), Some(scope), Some(ctx)) = (self.loader.as_mut(), self.scope.as_ref(), self.ctx.as_ref()) {
            if url.starts_with("https://") {
                if let Some(t) = loader.get(ctx, &crate::worlds::Picture::Profile { scope: scope.clone(), url: url.to_string(), user }) {
                    return Some(t);
                }
            }
        }
        if !self.wanted.iter().any(|w| w == url) {
            self.wanted.push(url.to_string());
        }
        None
    }

    /// A profile's large picture at `url` ([`crate::worlds::Picture::Wide`]), and until it is here the small one of the lists
    /// when that is on hand (nothing is asked for it).
    fn wide_picture(&mut self, url: &str) -> Option<egui::TextureHandle> {
        if url.is_empty() || self.stale() {
            return None;
        }
        if let Some(found) = self.pictures.get(url) {
            return Some(found.clone());
        }
        if !url.starts_with("https://") {
            return self.picture(url);
        }
        let user = self.owner_of(url);
        let (loader, scope, ctx) = (self.loader.as_mut()?, self.scope.clone()?, self.ctx.as_ref()?);
        loader.get(ctx, &crate::worlds::Picture::Wide { scope: scope.clone(), url: url.to_string() }).or_else(|| match loader.look(&crate::worlds::Picture::Profile { scope, url: url.to_string(), user }) {
            crate::worlds::Look::Ready(t) => Some(t),
            _ => None,
        })
    }

    /// A picture on this computer (one chosen to send with a message, the copy of one sent), at most `width` wide, once read
    /// on the loader's threads; screenshots hand theirs in by its path ([`State::provide_picture`]).
    pub(in crate::pages) fn local_picture(&mut self, path: &std::path::Path, width: u32) -> Option<egui::TextureHandle> {
        if let Some(found) = self.pictures.get(path.to_string_lossy().as_ref()) {
            return Some(found.clone());
        }
        let size = *self.local_sizes.entry(path.to_path_buf()).or_insert_with(|| std::fs::metadata(path).map_or(0, |m| m.len()));
        if size == 0 {
            return None;
        }
        let (Some(loader), Some(ctx)) = (self.loader.as_mut(), self.ctx.as_ref()) else { return None };
        loader.get(ctx, &crate::worlds::Picture::Shot { path: path.to_path_buf(), size, width })
    }

    /// A person's face: the picture at `url` (live, kept, VRCX's or VRCNext's copy, asked of VRChat), and meanwhile, or
    /// when there is no address or nothing can be had at it now, the picture of theirs N4N0 kept before (owner feedback
    /// on 0.3.13-dev.12: "it should have kept all the profile pics it loaded from previous sessions ... and show them now
    /// as fallback"). The letter only when neither exists.
    pub(in crate::pages) fn face(&mut self, url: &str, user: &str) -> Option<egui::TextureHandle> {
        self.picture(url).or_else(|| self.kept_face(user))
    }

    /// The picture of `user` kept on this computer (by their id: the last one N4N0 showed of them), from the account's own
    /// folder: the signed-in one's, or, on VRCX's / VRCNext's copy with no session, that account's folder here.
    fn kept_face(&mut self, user: &str) -> Option<egui::TextureHandle> {
        if !orbiters_core::vrchat_accounts::is_user_id(user) || self.no_kept_face.contains(user) {
            return None;
        }
        let key = format!("kept-face:{user}");
        if let Some(t) = self.pictures.get(&key) {
            return Some(t.clone());
        }
        let ctx = self.ctx.clone()?;
        let copy = match &self.data.source {
            orbiters_core::launcher::Source::Database { account, .. } => Some(account.clone()),
            _ => None,
        };
        let found = crate::worlds::profile_pictures::kept_of(self.scope.as_ref().and_then(|s| s.account()), copy.as_deref(), user);
        let Some(image) = found else {
            self.no_kept_face.insert(user.to_string());
            return None;
        };
        let texture = ctx.load_texture(key.clone(), image, egui::TextureOptions::LINEAR);
        self.pictures.insert(key, texture.clone());
        Some(texture)
    }

    fn fold(&mut self, group: &str) {
        if !self.folded.remove(group) {
            self.folded.insert(group.to_string());
        }
        self.folds += 1;
        save_folded(&self.folded);
    }

    /// Whether the pointer is over the list and about to be used, told where it is (`over`), whether it moved, and when.
    fn point(&mut self, over: bool, moved: bool, clock: f64) -> bool {
        self.pointing = match self.pointing.filter(|_| over) {
            Some(since) if !moved => Some(since),
            _ => over.then_some(clock),
        };
        // (While friends come in, the row under the pointer is kept under it instead: nobody is where they will be yet.)
        self.pointing.is_some_and(|since| clock - since < STILL) && !self.coming
    }

    /// The rows again when the data, the search or a fold changed; the row at the top stays where it was. `hold`: someone is about
    /// to press a row, so new data moves nobody now ([`State::point`]).
    fn refresh_rows(&mut self, play_received: &[crate::parts::social::PlayIntent], hold: bool) -> Option<f32> {
        if !self.folded_read {
            self.folded_read = true;
            self.folded = load_folded();
        }
        // What was put away (its received rows go) + active "Want to play with you" intents, whatever order the set gives them in.
        let mut put_away = self.dismissed.iter().fold(self.dismissed.len() as u64 ^ (self.undo_shown.map_or(0, |n| n as u64 + 1) << 40), |sum, id| {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            id.hash(&mut h);
            sum.wrapping_add(h.finish())
        });
        {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            for p in play_received {
                p.vrchat_id.hash(&mut h);
                p.set_at.hash(&mut h);
            }
            put_away ^= h.finish().rotate_left(17);
        }
        // (Of the bios, a list with no search says nothing.)
        let same_bios = self.query.trim().is_empty() || Arc::ptr_eq(&self.bios, &self.bios_for);
        // Whether only what VRChat says changed: nothing the person did.
        let same_asked = self.made_for.as_ref().is_some_and(|(_, query, folds, away)| *query == self.query && *folds == self.folds && *away == put_away);
        let released = self.waiting && !hold;
        if same_asked && same_bios && !released && self.made_for.as_ref().is_some_and(|(data, ..)| Arc::ptr_eq(data, &self.data)) {
            return None;
        }
        let same_search = self.made_for.as_ref().is_some_and(|m| m.1 == self.query);
        let before = self.made_for.replace((self.data.clone(), self.query.clone(), self.folds, put_away));
        self.bios_for = self.bios.clone();
        let now = self.now();
        let mut rows = list::play_intent_rows(&self.data, play_received, &self.query, now);
        rows.extend(list::with_received(&self.data, &self.query, &self.folded, &self.dismissed, &self.bios));
        let mut rows = list::together(rows, &self.data);
        // "Dismiss all" just pressed: its Undo at the list's top (batch 1203).
        if let Some(count) = self.undo_shown {
            rows.insert(0, list::Row::Undone { count });
        }
        let keys: Vec<String> = rows.iter().map(|r| r.key(&self.data)).collect();
        self.waiting = false;
        if hold && same_asked && keys != self.keys {
            if let Some(carried) = before.and_then(|b| list::carried(&self.rows, &b.0, &self.data)) {
                self.rows = carried;
                self.waiting = true;
                return None;
            }
        }
        (self.rows, self.keys) = (rows, keys);
        self.tops = list::tops(&self.rows);
        // A new search starts at the top; new data keeps the row in view.
        if !same_search {
            return Some(0.0);
        }
        // (Someone who went to another section is followed there only while their place is not known yet.)
        self.anchor.as_ref().and_then(|a| list::anchored(&self.keys, &self.tops, a, self.pointed.is_some() && self.coming))
    }
}

fn folded_file() -> Option<std::path::PathBuf> {
    orbiters_core::paths::roots().map(|r| r.config.join("launcher-folded.json"))
}

fn load_folded() -> HashSet<String> {
    folded_from(folded_file().and_then(|f| std::fs::read(f).ok()))
}

/// The sections folded, from what was saved: never saved, Offline starts folded as VRCNext's does (REQUEST20 3), so the
/// list opens on who is there; once the person folded or opened anything, what they chose.
fn folded_from(saved: Option<Vec<u8>>) -> HashSet<String> {
    match saved {
        Some(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
        None => [list::OFFLINE.to_string()].into(),
    }
}

fn save_folded(folded: &HashSet<String>) {
    if let (Some(file), Ok(json)) = (folded_file(), serde_json::to_vec(folded)) {
        std::fs::write(file, json).or_log("a file could not be written");
    }
}

// --- What every part draws the same way ---

// Drawn the same way by the overlay's panels too: below both (`layers`).
pub use crate::shared_marks::{access_name, status_color, status_name};

/// A trust rank's colour on the name, softened to sit with the rest.
pub fn rank_color(rank: Rank) -> Color32 {
    let c = match rank {
        Rank::Visitor => theme::fg_2(),
        Rank::NewUser => Color32::from_rgb(0x5a, 0x9b, 0xff),
        Rank::User => Color32::from_rgb(0x4c, 0xd9, 0x7b),
        Rank::KnownUser => Color32::from_rgb(0xff, 0x96, 0x5c),
        Rank::TrustedUser => Color32::from_rgb(0xb3, 0x86, 0xff),
    };
    theme::mix(theme::fg(), c, 0.8)
}

pub fn rank_name(rank: Rank) -> &'static str {
    match rank {
        Rank::Visitor => tr("Visitor"),
        Rank::NewUser => tr("New user"),
        Rank::User => tr("User"),
        Rank::KnownUser => tr("Known user"),
        Rank::TrustedUser => tr("Trusted user"),
    }
}


pub fn access_icon(access: InstanceAccess) -> &'static str {
    match access {
        InstanceAccess::Public | InstanceAccess::GroupPublic => icons::GLOBE,
        InstanceAccess::FriendsPlus | InstanceAccess::Friends => icons::USERS,
        InstanceAccess::GroupPlus | InstanceAccess::Group => icons::USERS_THREE,
        InstanceAccess::InvitePlus | InstanceAccess::Invite | InstanceAccess::Unknown => icons::LOCK_SIMPLE,
    }
}

/// `us`, `use`, `eu`, `jp` as a short tag.
pub fn region_tag(region: &str) -> String {
    match region {
        "us" => "US W".into(),
        "use" => "US E".into(),
        other => other.to_uppercase(),
    }
}

/// Where someone is, in a line: the world and its instance, or what is said instead.
pub fn where_line(friend: &Friend) -> Option<(&'static str, String)> {
    match &friend.whereabouts {
        Whereabouts::World(place) => {
            let world = if place.world_name.is_empty() { tr("A world").to_string() } else { place.world_name.clone() };
            Some((access_icon(place.access), world))
        }
        Whereabouts::Private => Some((icons::LOCK_SIMPLE, tr("In a private instance").into())),
        Whereabouts::Traveling => Some((icons::PAPER_PLANE_TILT, tr("Traveling…").into())),
        Whereabouts::Website => Some((icons::GLOBE_HEMISPHERE_WEST, tr("On the website").into())),
        Whereabouts::Offline | Whereabouts::Unknown => None,
    }
}

/// The part of a texture of `size` that covers a rect of `target` (centred, cropped).
pub fn cover_uv(size: egui::Vec2, target: egui::Vec2) -> Rect {
    let (ia, ta) = (size.x / size.y.max(1.0), target.x / target.y.max(1.0));
    let (w, h) = if ta > ia { (1.0, ia / ta) } else { (ta / ia, 1.0) };
    Rect::from_center_size(pos2(0.5, 0.5), vec2(w, h))
}

/// A person's round picture with their status dot at its foot (hollow while they are on the website), ringed by
/// `ring` so it reads over anything.
pub fn person_picture(p: &egui::Painter, rect: Rect, picture: Option<&egui::TextureHandle>, frame: Option<&egui::TextureHandle>, friend: &Friend, ring: Color32) {
    orbiters_ui::retro::face(frame.is_some(), || widgets::avatar(p, rect, picture, &friend.name));
    // Their icon frame (a VRChat decoration) around it.
    if let Some(frame) = frame {
        let around = rect.expand(rect.width() * 0.16);
        p.image(frame.id(), around, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    }
    let r = (rect.width() * 0.15).clamp(4.0, 9.0);
    let c = rect.right_bottom() - vec2(r * 0.95, r * 0.95);
    // In Retro the mark itself says the status, cut out of the picture: on a ring of its own colour it could not be seen.
    let (r, ring) = if orbiters_ui::retro::on() && ring == status_color(friend.status) { (r.min(7.5), theme::ink_900()) } else { (r, ring) };
    p.circle_filled(c, r + 2.5, ring);
    presence_dot(p, c, r, friend);
}

/// Someone's status as a dot: full in the game, a ring on the website or offline.
pub(in crate::pages) fn presence_dot(p: &egui::Painter, c: Pos2, r: f32, friend: &Friend) {
    let color = status_color(friend.status);
    match friend.presence {
        Presence::Website => {
            p.circle_stroke(c, r - 1.0, egui::Stroke::new(2.2, color));
        }
        Presence::Offline => {
            p.circle_stroke(c, r - 1.0, egui::Stroke::new(2.0, theme::fg_4()));
        }
        Presence::InGame => {
            p.circle_filled(c, r, color);
        }
    }
}

/// Who a row of the Notifications list or of the Automation tab is about, in the square `rect`: one person as the friends
/// list shows them (their picture from the same places, their initial until it is there or when there is none), several as
/// two pictures one over the other, the second counting the rest past two; nobody in particular, `glyph`. `on`: the row acts
/// (else it is dimmed as its words are).
pub(in crate::pages) fn people_picture(p: &egui::Painter, rect: Rect, state: &mut State, people: &[(&str, &str)], glyph: &str, on: bool) {
    let mut p = p.clone();
    if !on {
        p.multiply_opacity(0.55);
    }
    let ring = theme::ink_800();
    let data = state.data.clone();
    let mut one = |p: &egui::Painter, r: Rect, (id, name): (&str, &str), dot: bool| {
        let friend = data.friends.iter().find(|f| f.id == id);
        let picture = state.face(friend.map_or("", |f| f.look.icon.as_str()), id);
        #[cfg(test)]
        state.row_faces.push((id.to_string(), picture.is_some()));
        match friend.filter(|_| dot) {
            Some(friend) => person_picture(p, r, picture.as_ref(), None, friend, ring),
            None => widgets::avatar(p, r, picture.as_ref(), friend.map_or(name, |f| f.name.as_str())),
        }
    };
    match people {
        [] => {
            p.circle_filled(rect.center(), rect.width() * 0.5, theme::white(0.06));
            widgets::icon(&p, rect.center(), glyph, rect.width() * 0.45, theme::fg_3());
        }
        [person] => one(&p, rect, *person, true),
        [first, second, rest @ ..] => {
            let side = egui::Vec2::splat(rect.width() * 0.66);
            let (back, front) = (Rect::from_min_size(rect.min, side), Rect::from_min_size(rect.max - side, side));
            one(&p, back, *first, false);
            p.circle_filled(front.center(), side.x * 0.5 + 2.0, ring);
            if rest.is_empty() {
                one(&p, front, *second, false);
            } else {
                p.circle_filled(front.center(), side.x * 0.5, theme::white(0.12));
                widgets::text(&p, front.center(), Align2::CENTER_CENTER, &Txt::new(format!("+{}", rest.len() + 1), side.x * 0.4).weight(theme::weight::SEMIBOLD).color(theme::fg_2()));
            }
        }
    }
}

/// A banner behind `rect`, fading into `fill` towards its left (`from`: where it starts to show, 0..1).
/// A `fill` that hides nothing ([`orbiters_ui::glass::Pane::hiding`]): the picture itself thins out instead.
pub fn banner(p: &egui::Painter, rect: Rect, radius: f32, texture: &egui::TextureHandle, fill: Color32, from: f32, strength: f32) {
    let uv = cover_uv(texture.size_vec2(), rect.size());
    let points = outline(rect, radius);
    let shows = |at: Pos2| {
        let t = ((at.x - rect.left()) / rect.width().max(1.0) - from) / (1.0 - from).max(0.01);
        // (Under words all of one colour a picture keeps back.)
        let most = if orbiters_ui::retro::on() { 0.36 } else { 0.62 };
        most * anim::ease::in_out(t.clamp(0.0, 1.0))
    };
    if fill == Color32::TRANSPARENT {
        paint::texture_faded(p, &points, rect, texture.id(), uv, |at| theme::white(strength * shows(at)));
        return;
    }
    paint::texture_in(p, &points, rect, texture.id(), uv, theme::white(strength));
    // Opaque at the left, a veil at the right so the text stays readable.
    paint::fill_convex(p, &points, |at| theme::alpha(fill, 1.0 - shows(at)));
}

/// Where a nameplate's picture of the size `picture` lies on `plate`, and which part of it: as VRChat draws it, as high as the plate, at
/// its right end, in its own proportions; one wider than the plate shows its right end.
pub(super) fn nameplate_at(picture: egui::Vec2, plate: Rect) -> (Rect, Rect) {
    let whole = plate.height() * picture.x / picture.y.max(1.0);
    let w = whole.min(plate.width());
    let part = (w / whole.max(0.001)).clamp(0.0, 1.0);
    (Rect::from_min_max(pos2(plate.right() - w, plate.top()), plate.max), Rect::from_min_max(pos2(1.0 - part, 0.0), pos2(1.0, 1.0)))
}

/// A person's nameplate behind their row, thinning out to its left under their words. (As a banner, over the whole row, it showed a part
/// of it, enlarged.)
pub(super) fn nameplate_picture(p: &egui::Painter, plate: Rect, radius: f32, texture: &egui::TextureHandle, strength: f32) {
    let (at, uv) = nameplate_at(texture.size_vec2(), plate);
    let most = if orbiters_ui::retro::on() { 0.36 } else { 0.72 };
    let fades = at.width() * 0.8;
    let shows = |x: f32| most * anim::ease::in_out(((x - at.left()) / fades.max(1.0)).clamp(0.0, 1.0));
    let stops: [f32; 6] = std::array::from_fn(|i| at.left() + fades * i as f32 / 5.0);
    paint::texture_graded(p, &outline(plate, radius), at, texture.id(), uv, paint::Along::Across, &stops, |q| theme::white(strength * shows(q.x)));
}

/// What a picture behind a row is cut to: the row's own shape.
fn outline(rect: Rect, radius: f32) -> Vec<Pos2> {
    orbiters_ui::retro::card_outline(rect, radius).unwrap_or_else(|| paint::squircle_points(rect, radius))
}

/// What is behind a person's row or head: their nameplate, else their banner, else their banner's colour as a soft
/// wash, fading into `fill` towards the left from `from`.
#[allow(clippy::too_many_arguments)]
pub(super) fn backdrop(p: &egui::Painter, rect: Rect, radius: f32, state: &mut State, look: &orbiters_core::launcher::Look, fill: Color32, from: f32, strength: f32) {
    if let Some(texture) = state.picture(&look.nameplate) {
        nameplate_picture(p, rect, radius, &texture, strength);
    } else if let Some(texture) = state.picture(&look.banner) {
        banner(p, rect, radius, &texture, fill, from, strength);
    } else if let Some([r, g, b]) = look.banner_colour {
        let c = Color32::from_rgb(r, g, b);
        paint::fill_convex(p, &outline(rect, radius), |at| {
            let t = (((at.x - rect.left()) / rect.width().max(1.0) - from) / (1.0 - from).max(0.01)).clamp(0.0, 1.0);
            theme::alpha(c, 0.42 * strength * anim::ease::in_out(t))
        });
    } else {
        return;
    }
    // (It covered the row's line: the rows with one looked unlike those without.)
    orbiters_ui::retro::over_card(p, rect, radius);
}

/// When the list was last live: the time today, the day before that.
fn as_of(at: i64, now: i64) -> String {
    let at = time::OffsetDateTime::from_unix_timestamp(at).unwrap_or(time::OffsetDateTime::UNIX_EPOCH);
    let offset = time::UtcOffset::local_offset_at(at).unwrap_or(time::UtcOffset::UTC);
    let (local, today) = (at.to_offset(offset), time::OffsetDateTime::from_unix_timestamp(now).unwrap_or(at).to_offset(offset).date());
    if local.date() == today { format!("{:02}:{:02}", local.hour(), local.minute()) } else { format!("{:04}-{:02}-{:02}", local.year(), u8::from(local.month()), local.day()) }
}

/// Whether `data` is the list last on show, kept on this computer, of the very account (and Orbiters member) whose saved
/// session is being restored: both as the service verified them. Also that account's list read in this run while its session
/// waits for Orbiters, which the service says is behind (batch 1129 B: it was put away as "Signed out of VRChat").
fn held(data: &LauncherState, login: &crate::controller::vrchat_login::Status) -> bool {
    let orbiters_core::launcher::Source::SignedIn { user_id, .. } = &data.source else { return false };
    let connecting = login.user.is_none() && login.presence() == crate::controller::vrchat_login::Presence::Connecting;
    let same = match (&data.verified_for, &login.verified_for) {
        (Some(a), Some(b)) => a.member == b.member && a.user == b.user && a.user.as_deref() == Some(user_id.as_str()),
        _ => false,
    };
    connecting && (data.kept.is_some() || data.behind.is_some()) && same && login.known.as_ref().is_some_and(|u| u.id == *user_id)
}

/// A press that needs nothing of the account's list: Play with no destination, Play on a profile, a Mac's Obelisk, and
/// Where's places of this computer's own history (a list's invite or room is never one: [`destinations::Suggestion::local`]).
fn local_play(action: &Action) -> bool {
    matches!(action, Action::Play { destination: None, .. } | Action::PlayOn { .. } | Action::PlayAt { .. } | Action::OpenEngine | Action::LookVr | Action::VrJob(_) | Action::StopVrStart | Action::CloseForVr | Action::InstallEngine { .. })
}

/// The column (or the rail) beside Home's content, at `rect`.
/// Home and Social both show the friends column (owner, 2026-12-03: "when I switch between the two, this element just
/// slightly moves up or down to accommodate the N4N0 element above it and doesn't completely disappear and reappear"). It
/// is drawn in a Ui of its own scope, so its scroll and what it holds are one across pages and visits. On a switch between
/// two pages that both show it (it was drawn the pass before), it takes back the page's slide and fade and its top edge
/// springs to `column`'s, at the page transition's pace; shown after a page without it, it comes in with its page, as before.
/// The Ui to draw it in, and the rect it has now.
pub fn steady_column(ui: &mut Ui, visit: u64, column: Rect) -> (Ui, Rect) {
    let ctx = ui.ctx().clone();
    let pass = ctx.cumulative_pass_nr();
    let key = Id::unique("launcher-steady-column");
    // (pass drawn last, the page visit it was drawn for, its spring's generation, whether this visit carries it over)
    let (last, was_visit, generation, steady) = ctx.data(|d| d.get_temp::<(u64, u64, u64, bool)>(key)).unwrap_or((u64::MAX, u64::MAX, 0, false));
    let (generation, steady) = if visit == was_visit {
        (generation, steady)
    } else {
        // (A pass or two between the pages may draw neither: a switch's own frame, a pass egui discards.)
        let carried = last != u64::MAX && last + 3 >= pass;
        (if carried { generation } else { generation + 1 }, carried)
    };
    ctx.data_mut(|d| d.insert_temp(key, (pass, visit, generation, steady)));
    let top = anim::spring_from(&ctx, key.with(generation), [column.top()], [column.top()], Spring::SOFT)[0];
    let mut rect = Rect::from_min_max(pos2(column.left(), top), column.max);
    let motion = super::page_motion(&ctx);
    if steady {
        rect = rect.translate(-motion.shift);
    }
    let mut child = ui.new_child(UiBuilder::new().id(Id::unique("launcher-steady-column-ui")).max_rect(rect));
    // Drawn at what the page is drawn in, not at the page's fade (which is nothing at a switch's first frame: owner's video,
    // 2026-12-04, the column gone for a frame).
    if steady {
        child.set_opacity(motion.base);
    }
    (child, rect)
}

/// Whether the column shown for `visit` was carried over from the page before ([`steady_column`]).
fn carried_over(ctx: &egui::Context, visit: u64) -> bool {
    ctx.data(|d| d.get_temp::<(u64, u64, u64, bool)>(Id::unique("launcher-steady-column"))).is_some_and(|(_, v, _, steady)| v == visit && steady)
}

pub fn side_panel(ui: &mut Ui, cx: &mut Cx, state: &mut State, rect: Rect, side: Side) {
    state.wanted.clear();
    if state.stale() {
        return row::put_away(ui, state, rect, side);
    }
    match side {
        Side::Column(_) => column(ui, cx, state, rect, None),
        Side::Rail => row::rail(ui, cx, state, rect),
    }
}

/// Whether someone's window is up (Escape is its own).
/// The profile window alone, over a page without the friends list (a world's page).
pub(in crate::pages) fn person_over(ui: &mut Ui, cx: &mut Cx, state: &mut State, page: Rect) {
    if !state.stale() {
        let clock = anim::time(ui.ctx());
        modal::show(ui, cx, state, page, clock);
    }
}

pub(in crate::pages) fn window_up(ctx: &egui::Context) -> bool {
    modal::covers(ctx)
}

/// What floats over the page: the drawer of a narrow window, then the profile modal. Call after everything else.
pub fn over_page(ui: &mut Ui, cx: &mut Cx, state: &mut State, page: Rect) {
    if state.stale() {
        return;
    }
    let ctx = ui.ctx().clone();
    let clock = anim::time(&ctx);
    if let Some(since) = state.drawer {
        let open = anim::spring_from(&ctx, Id::unique(("launcher-drawer", since.to_bits())), [0.0], [1.0], Spring::EXPAND)[0];
        let layer = LayerId::new(Order::Middle, Id::unique("launcher-drawer-layer"));
        orbiters_ui::front::layer(&ctx, layer, true);
        let mut over = ui.new_child(UiBuilder::new().max_rect(page).layer_id(layer));
        let scrim = over.interact(page, Id::unique("launcher-drawer-scrim"), Sense::click());
        let behind = orbiters_ui::glass::page(over.painter(), Id::unique("launcher-drawer-glass"), ctx.content_rect(), theme::black(0.45 * open.clamp(0.0, 1.0)), open);
        let w = COLUMN_MAX.min(page.width() - 48.0);
        let at = Rect::from_min_size(pos2(page.right() - GAP - w + (1.0 - open) * (w + GAP), page.top() + cx.top + 8.0), vec2(w, page.height() - cx.top - 8.0 - GAP));
        let mut panel = over.new_child(UiBuilder::new().max_rect(at));
        paint::shadow(panel.painter(), at, 18.0, vec2(0.0, 16.0), 40.0, -6.0, theme::black(0.5));
        column(&mut panel, cx, state, at, Some(behind));
        let escape = state.modal.is_none() && !state.graph_up() && ctx.input(|i| i.key_pressed(Key::Escape));
        if (scrim.clicked() && !at.contains(ctx.pointer_interact_pos().unwrap_or(Pos2::ZERO))) || escape {
            state.drawer = None;
        }
    }
    graph::window(ui, cx, state, page);
    modal::show(ui, cx, state, page, clock);
    // Where's previous instances (REQUEST21 7).
    previous::sheet(ui, cx, state, page);
}

/// The friends list: the account, search, counts, what needs the sign-in, received boops and requests, then the
/// sections. `over`: a drawer over that page (a close button in its head).
fn column(ui: &mut Ui, cx: &mut Cx, state: &mut State, rect: Rect, over: Option<orbiters_ui::glass::Page>) {
    let drawer = over.is_some();
    let ctx = ui.ctx().clone();
    let clock = anim::time(&ctx);
    // Carried over from the page before (Home and Social): it stays as it was, no entrance of its own.
    let (alpha, dy) = if !drawer && carried_over(&ctx, cx.visit) { (1.0, 0.0) } else { widgets::entrance(ui, Id::unique(("launcher-column", cx.visit)), cx.entered, 1) };
    let rect = rect.translate(vec2(0.0, dy * 0.5));
    let mut ui = ui.new_child(UiBuilder::new().max_rect(rect).id_salt("launcher-column"));
    ui.multiply_opacity(alpha);
    ui.set_clip_rect(rect.expand(2.0).intersect(ui.clip_rect()));
    state.column = match over {
        Some(page) => page.panel(ui.painter(), rect, theme::CARD_RADIUS, column_fill(), 1.0),
        None => orbiters_ui::surface::pane(ui.painter(), rect, theme::CARD_RADIUS, column_fill()),
    };
    state.column.outline(ui.painter(), rect, theme::squircle(theme::CARD_RADIUS));
    let _words = theme::wear(&state.column.tokens());

    let inner = rect.shrink2(vec2(10.0, 10.0));
    let mut y = inner.top();
    // The account itself.
    let me_h = 60.0;
    row::me(&mut ui, cx, state, Rect::from_min_size(pos2(inner.left(), y), vec2(inner.width(), me_h)), drawer, clock);
    y += me_h + 8.0;
    // Search.
    {
        let field = Rect::from_min_size(pos2(inner.left() + 2.0, y), vec2(inner.width() - 4.0, 40.0));
        let mut child = ui.new_child(UiBuilder::new().max_rect(field));
        let hint = tr("Search names, worlds, notes, bios");
        widgets::search_field_clearable(&mut child, "launcher-search", &mut state.query, hint, field.width());
        y += 40.0 + 10.0;
    }
    // Counts, and the graph of who knows whom.
    {
        let numbers = state.numbers();
        // A copy knows nobody's presence now: only how many. While friends are coming in no number is known (the line under this
        // one says they are being read).
        let mut parts: Vec<(bool, String)> = Vec::new();
        if let Some((in_game, web, _)) = numbers.filter(|_| states::live(&state.data) == states::Live::SignedIn) {
            parts.push((true, orbiters_i18n::tr!("{n} in game", n = in_game)));
            parts.push((false, orbiters_i18n::tr!("{n} on the website", n = web)));
        }
        // The list last on show, not read again yet: as of when, quietly, where the count is (no spinner over what is there).
        // One that does not follow VRChat for longer says so plainly below, with its date (batch 1129 B).
        let total = match state.data.kept.filter(|_| !state.data.behind.as_ref().is_some_and(|b| b.loud())) {
            Some(at) => orbiters_i18n::tr!("as of {when}", when = as_of(at, state.now())),
            None => numbers.map_or_else(String::new, |(.., all)| orbiters_i18n::tr!("{n} friends", n = all)),
        };
        let words = |text: &str| widgets::text_size(&ui, &Txt::new(text, 12.0)).x;
        let button = graph::width(&ui, state);
        let (left, right) = (inner.left() + 8.0, inner.right() - 8.0);
        let head: f32 = parts.iter().map(|(_, t)| 13.0 + words(t) + 14.0).sum();
        // All in one line where there is room; else how many there are goes to a line of its own with the button.
        let two = button.is_some_and(|b| head + words(&total) + 10.0 + b > right - left);
        let mut x = left;
        let cy = y + 8.0;
        let p = ui.painter().clone();
        for (filled, text) in parts {
            if filled {
                p.circle_filled(pos2(x + 4.0, cy), 4.0, theme::OK);
            } else {
                p.circle_stroke(pos2(x + 4.0, cy), 3.3, egui::Stroke::new(1.6, theme::OK));
            }
            x = widgets::text(&p, pos2(x + 13.0, cy), Align2::LEFT_CENTER, &Txt::new(text, 12.0).color(theme::fg_2())).right() + 14.0;
        }
        let total = Txt::new(total, 12.0).color(theme::fg_3());
        if two {
            y += 24.0;
            widgets::text(&p, pos2(left, y + 8.0), Align2::LEFT_CENTER, &total);
        } else {
            widgets::text(&p, pos2(right - button.map_or(0.0, |b| b + 6.0), cy), Align2::RIGHT_CENTER, &total);
        }
        if let Some(w) = button {
            graph::button(&mut ui, state, cx.visit, pos2(right + 4.0, y + 8.0), w);
        }
        y += 16.0 + 10.0;
    }
    // How a signed-in account's list follows VRChat when it does not; else the one line about what needs the sign-in.
    y = match behind::note(&mut ui, cx, state, inner, y, clock) {
        Some(y) => y,
        None => row::sign_in_note(&mut ui, cx, state, inner, y),
    };
    // Boops and requests received are the list's first rows: one list, one scroll (REQUEST18 1).

    let list_rect = Rect::from_min_max(pos2(rect.left() + 4.0, y), pos2(rect.right() - 4.0, rect.bottom() - 6.0));
    if list_rect.height() > 20.0 {
        // A thin line where the list scrolls under the head.
        ui.painter().hline(inner.x_range(), y - 1.0, egui::Stroke::new(1.0, theme::white(0.05)));
        row::list(&mut ui, cx, state, list_rect, clock);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// While someone is about to press a row, what VRChat says moves nobody; it does once the pointer is gone, or has not moved for
    /// a while. What the person asks for (a search) is done at once.
    #[test]
    fn the_order_waits_while_the_pointer_is_over_the_list() {
        let names = |s: &State| s.rows.iter().filter_map(|r| if let list::Row::Person { friend, .. } = r { Some(s.data.friends[*friend].name.clone()) } else { None }).collect::<Vec<_>>();
        let mut state = State { folded_read: true, ..Default::default() };
        let first = orbiters_core::launcher::sample();
        state.set_data(Arc::new(first.clone()));
        let hold = state.point(true, true, 10.0);
        state.refresh_rows(&[], hold);
        let shown = names(&state);
        // Someone goes offline.
        let mut next = first.clone();
        next.friends[0].presence = Presence::Offline;
        next.friends[0].whereabouts = Whereabouts::Offline;
        for g in &mut next.groups {
            g.members.retain(|m| *m != first.friends[0].id);
            if g.kind == orbiters_core::launcher::GroupKind::Offline {
                g.members.push(first.friends[0].id.clone());
            }
        }
        state.set_data(Arc::new(next));
        let hold = state.point(true, false, 12.0);
        assert!(hold);
        state.refresh_rows(&[], hold);
        assert_eq!((names(&state), state.waiting), (shown.clone(), true), "nobody moves under the pointer");
        assert_eq!(state.data.friends[0].presence, Presence::Offline, "the row itself says it");
        // A search typed meanwhile: its own rows at once.
        state.query = "nova".into();
        state.refresh_rows(&[], true);
        assert_eq!(names(&state), ["Nova Sample"]);
        state.query.clear();
        state.refresh_rows(&[], true);
        assert_ne!(names(&state), shown);
        // Left alone for a while, or the pointer gone: no holding.
        assert!(!state.point(true, false, 12.0 + STILL) && !state.point(false, true, 13.0));
    }

    #[test]
    fn friend_only_destinations_reuse_the_published_roster() {
        let mut state = State::default();
        state.places.showing = true;
        state.places.desk.set_asker(selection::Asker { account: Some("usr_self".into()), profile: Some(0) });
        let n = 1500;
        let roster = (0..n).map(|i| Friend { id: format!("usr_friend_{i}"), ..Default::default() }).collect();
        state.set_data(Arc::new(LauncherState { friends: roster, ..Default::default() }));
        let friend = Friend {
            presence: Presence::InGame,
            whereabouts: Whereabouts::World(orbiters_core::launcher::Place {
                world_id: "wrld_00000000-0000-4000-8000-000000000001".into(),
                world_name: "Sample world".into(),
                world_picture: String::new(),
                instance_id: "5~friends(usr_friend_1499)~region(eu)".into(),
                access: InstanceAccess::Friends,
                region: "eu".into(),
            }),
            ..Default::default()
        };
        assert!(previous::friend_selectable(&state, &friend).is_some());
        ROSTER_IDS_READ.with(|count| count.set(0));
        for _ in 0..60 {
            assert!(previous::friend_selectable(&state, &friend).is_some());
        }
        let visited = ROSTER_IDS_READ.with(std::cell::Cell::get);
        println!("Friend roster ID visits for 60 visible-row checks: {visited}");
        assert_eq!(visited, 0);
        state.set_data(Arc::new(LauncherState::default()));
        assert!(previous::friend_selectable(&state, &friend).is_none());
    }

    /// Friends coming in page by page (10WH): over the list there was, each as they are now; whoever is not in yet stays, no number
    /// is given, and nobody is said to be no friend, until the whole list is there.
    #[test]
    fn friends_still_coming_in_claim_no_number_and_nobody_missing() {
        use orbiters_core::launcher::Source;
        let me = Source::SignedIn { user_id: "usr_me".into(), name: "Me".into() };
        let friend = |id: &str, presence: Presence| Friend { id: id.into(), name: id.into(), presence, ..Default::default() };
        let mut snap = crate::state::Snapshot::new(Default::default());
        *snap.launcher = LauncherState { source: me.clone(), kept: Some(1), friends: vec![friend("usr_a", Presence::Offline), friend("usr_b", Presence::Offline)], ..Default::default() };
        let mut state = State::default();
        state.take_list(&snap);
        assert!(!state.coming() && Arc::ptr_eq(&state.data, &snap.launcher.arc()), "the list itself, not a copy");
        *snap.friends_coming = Some(Coming { user_id: "usr_me".into(), friends: vec![friend("usr_a", Presence::InGame), friend("usr_c", Presence::InGame)], ..Default::default() });
        state.take_list(&snap);
        let presence = |state: &State, id: &str| state.data.friends.iter().find(|f| f.id == id).map(|f| f.presence);
        assert_eq!((presence(&state, "usr_a"), presence(&state, "usr_b"), presence(&state, "usr_c")), (Some(Presence::InGame), Some(Presence::Offline), Some(Presence::InGame)));
        assert!(state.coming() && state.data.loading);
        assert_eq!(state.numbers(), None, "no count of the page has a number to give");
        assert_eq!(state.not_listed("usr_new"), tr("Reading your friends…"));
        // Drawn again with nothing new: the same rows, nothing made again.
        let shown = state.data.clone();
        state.take_list(&snap);
        assert!(Arc::ptr_eq(&shown, &state.data));
        // Someone opened by their name alone while their page was still to come is a friend once it is in.
        let ctx = egui::Context::default();
        state.open_met_profile(&ctx, "usr_d", "D", Rect::NOTHING);
        snap.friends_coming.as_mut().unwrap().friends.push(friend("usr_d", Presence::Website));
        state.take_list(&snap);
        assert!(state.modal.as_ref().is_some_and(|m| m.met_name.is_none()));
        // The whole list: its own numbers again.
        *snap.launcher = LauncherState { source: me, friends: vec![friend("usr_a", Presence::InGame)], ..Default::default() };
        *snap.friends_coming = None;
        state.take_list(&snap);
        assert!(!state.coming() && state.data.friends.len() == 1);
        assert_eq!(state.numbers(), Some((1, 0, 1)));
        assert_eq!(state.not_listed("usr_new"), tr("Not in your friends list"));
        // Another account's list is never mixed with them.
        *snap.friends_coming = Some(Coming { user_id: "usr_other".into(), friends: vec![friend("usr_z", Presence::InGame)], ..Default::default() });
        state.take_list(&snap);
        assert!(!state.coming() && state.data.friends.len() == 1);
    }

    /// Play waits for VRChat's word on a friend's instance while the rest of the list is read: a friend known to have moved, gone
    /// offline or been lost takes it with them, whatever VRChat then says of that instance; one whose page is still to come, or who
    /// is only known to be in the game, does not.
    #[test]
    fn play_never_goes_where_a_friend_is_known_to_be_no_more() {
        use orbiters_core::launcher::{Place, Source};
        const X: &str = "usr_00000000-0000-4000-8000-000000000004";
        let place = |n: u32| Place {
            world_id: format!("wrld_00000000-0000-4000-8000-{n:012}"),
            world_name: String::new(),
            world_picture: String::new(),
            instance_id: format!("{n}~hidden({X})~region(eu)"),
            access: InstanceAccess::FriendsPlus,
            region: "eu".into(),
        };
        let at = |n: u32| Friend { id: X.into(), name: "X".into(), presence: Presence::InGame, whereabouts: Whereabouts::World(place(n)), ..Default::default() };
        let coming = |friends: Vec<Friend>, gone: Vec<String>| Coming { user_id: "usr_me".into(), friends, gone, ..Default::default() };
        let offline = Friend { presence: Presence::Offline, whereabouts: Whereabouts::Offline, ..at(1) };
        let somewhere = Friend { whereabouts: Whereabouts::Unknown, only_listed: true, ..at(1) };
        for (what, then, goes) in [
            ("moved", coming(vec![at(2)], vec![]), false),
            ("offline", coming(vec![offline], vec![]), false),
            ("lost", coming(vec![], vec![X.into()]), false),
            ("still there", coming(vec![at(1)], vec![]), true),
            ("not in yet", coming(vec![], vec![]), true),
            ("in the game, not said where", coming(vec![somewhere], vec![]), true),
        ] {
            let mut snap = crate::state::Snapshot::new(Default::default());
            *snap.launcher = LauncherState { source: Source::SignedIn { user_id: "usr_me".into(), name: "Me".into() }, kept: Some(1), friends: vec![at(1)], ..Default::default() };
            *snap.friends_coming = Some(coming(vec![at(1)], vec![]));
            let mut state = State::default();
            state.take_list(&snap);
            let visit = previous::Visit { world_id: place(1).world_id, instance: place(1).instance_id, name: String::new(), at: 0 };
            let desk = &mut state.places.desk;
            desk.set_asker(selection::Asker { account: Some("usr_me".into()), profile: Some(0) });
            desk.choose(selection::Destination::Instance { key: visit.key(), visit }, selection::Origin::Friend { id: X.into(), name: "X".into(), picture: None });
            let now = std::time::Instant::now();
            let ticket = desk.check(Some(orbiters_core::launcher::LaunchMode::Vr), now).expect("VRChat is asked");
            *snap.friends_coming = Some(then);
            state.take_list(&snap);
            previous::friend_left(&mut state, 0.0);
            ticket.answer(Some(true), now);
            let went = state.places.desk.take(now).iter().any(|o| matches!(o, selection::Outcome::Launch { .. }));
            assert_eq!(went, goes, "{what}");
        }
    }

    #[test]
    fn a_narrow_page_gets_the_rail_and_a_wide_one_the_column() {
        assert_eq!(side(668.0), Side::Rail);
        assert_eq!(side(1048.0), Side::Column(COLUMN_MIN.max(1048.0 * 0.3)));
        assert_eq!(side(2400.0), Side::Column(COLUMN_MAX));
        // The default window (1280 points, the sidebar's 232 off) has the column and three feature tiles' room (Home's
        // margins 32 and 20, tiles of 210 at least, 16 apart).
        let Side::Column(w) = side(1048.0) else { panic!() };
        assert!(1048.0 - GAP - w - 52.0 >= 3.0 * 210.0 + 2.0 * 16.0);
    }

    #[test]
    fn a_press_shows_at_once() {
        let mut state = State { data: Arc::new(orbiters_core::launcher::sample()), ..Default::default() };
        let to = state.data.friends[0].id.clone();
        state.note(3.0, &Action::RequestInvite { to: to.clone() });
        state.note(3.5, &Action::Boop { to: to.clone(), emoji: Some("sample_1".into()) });
        state.note(3.6, &Action::Dismiss { id: "not_1".into() });
        let friend = state.data.friends[0].clone();
        assert_eq!(states::request(&state.data, &friend, state.requested.get(&to).copied(), 4.0, 0), states::Reach::Sent);
        assert_eq!(states::boop(&state.data, &friend, state.booped.get(&to).map(|b| b.0), 4.0, 0), states::Reach::Sent);
        assert!(state.dismissed.contains("not_1"));
    }

    #[test]
    fn a_press_that_never_reached_the_service_does_not_say_sent_and_one_that_did_names_its_account() {
        let mut data = orbiters_core::launcher::sample();
        data.source = orbiters_core::launcher::Source::SignedIn { user_id: "usr_a".into(), name: String::new() };
        let mut state = State { data: Arc::new(data), ..Default::default() };
        let to = state.data.friends[0].id.clone();
        state.press(3.0, Action::Boop { to: to.clone(), emoji: None }, |_| false);
        assert!(!state.booped.contains_key(&to), "the link was closed: no Sent");
        let mut sent = None;
        state.press(3.0, Action::RequestInvite { to: to.clone() }, |a| {
            sent = Some(a);
            true
        });
        assert!(state.requested.contains_key(&to));
        assert_eq!(sent, Some(Action::As { account: "usr_a".into(), action: Box::new(Action::RequestInvite { to }) }), "bound to the list's account");
    }

    #[test]
    fn a_list_whose_account_signed_out_is_put_away_on_the_same_frame() {
        let mut data = orbiters_core::launcher::sample();
        data.source = orbiters_core::launcher::Source::SignedIn { user_id: "usr_a".into(), name: String::new() };
        let friend = data.friends[0].clone();
        let mut state = State { data: Arc::new(data), login: Some(Some("usr_a".into())), ..Default::default() };
        assert!(!state.stale());
        state.modal = Some(Modal {
            met_name: None,
            groups: Default::default(),
            worn: Default::default(),
            account: Some("usr_a".into()),
            id: friend.id.clone(),
            from: Rect::NOTHING,
            opened: 0.0,
            closing: None,
            heatmap_period: orbiters_core::presence_history::Period::default(),
            heatmap_asked: None,
            heatmap_asked_at: None,
            pane: orbiters_ui::glass::Pane::default(),
            shared: None,
            sample_shared: None,
            visit: None,
        });
        state.drawer = Some(0.0);
        // Signed out: the service has not looked again yet, A's list is still the data.
        state.login = Some(None);
        assert!(state.stale());
        state.mask_if_stale();
        assert!(state.modal.is_none() && state.drawer.is_none(), "A's profile window (and its note) closes at once");
        let mut sent = Vec::new();
        state.press(1.0, Action::Dismiss { id: "not_boop_a".into() }, |a| {
            sent.push(a);
            true
        });
        state.press(1.0, Action::OpenProfile { id: friend.id.clone() }, |a| {
            sent.push(a);
            true
        });
        assert!(sent.is_empty() && state.dismissed.is_empty(), "no press of the old list goes");
        // The Play buttons and the profile chips are this computer's: they still start VRChat, bound to no account.
        let place = orbiters_core::launcher::Place {
            world_id: "wrld_00000000-0000-4000-8000-000000000001".into(),
            world_name: String::new(),
            world_picture: String::new(),
            instance_id: "1".into(),
            access: orbiters_core::launcher::InstanceAccess::Public,
            region: String::new(),
        };
        for action in [
            Action::Play { mode: orbiters_core::launcher::LaunchMode::Vr, destination: None },
            Action::PlayOn { mode: orbiters_core::launcher::LaunchMode::Desktop, profile: 1 },
            Action::Play { mode: orbiters_core::launcher::LaunchMode::Vr, destination: Some(place) },
        ] {
            state.press(1.0, action, |a| {
                sent.push(a);
                true
            });
        }
        assert_eq!(
            sent,
            [Action::Play { mode: orbiters_core::launcher::LaunchMode::Vr, destination: None }, Action::PlayOn { mode: orbiters_core::launcher::LaunchMode::Desktop, profile: 1 }],
            "a destination of the old list (a friend's room) does not go"
        );
        assert!(state.picture("https://api.vrchat.cloud/api/1/file/file_x/1/file").is_none() && state.wanted.is_empty(), "no picture of it is asked for");
        // Another account signed in, the old list still there: the same.
        state.login = Some(Some("usr_b".into()));
        assert!(state.stale());
        // Unwired (pictures of the page, tests) or a local copy: never stale.
        state.login = None;
        assert!(!state.stale());
    }

    /// REQUEST28: the list last on show is shown while that very account's session is being restored, and nothing else of
    /// it: no press of it goes to VRChat, and any doubt of whose it is puts it away.
    #[test]
    fn a_list_kept_from_before_shows_for_its_own_account_only_and_takes_no_press() {
        use crate::controller::vrchat_login::Status as Login;
        use orbiters_core::launcher::{Source, VerifiedFor};
        let of = |member: &str, user: &str| Some(VerifiedFor { epoch: 1, member: member.into(), user: Some(user.into()) });
        let known = |id: &str| Some(orbiters_core::vrchat_api::User { id: id.into(), ..Default::default() });
        let mut data = orbiters_core::launcher::sample();
        data.source = Source::SignedIn { user_id: "usr_a".into(), name: String::new() };
        (data.kept, data.verified_for) = (Some(5), of("m", "usr_a"));
        let login = Login { restoring: true, known: known("usr_a"), verified_for: of("m", "usr_a"), ..Login::default() };
        assert!(held(&data, &login));
        assert!(held(&data, &Login { restoring: false, waiting: true, ..login.clone() }));
        let not = [
            (data.clone(), Login { verified_for: of("other", "usr_a"), ..login.clone() }),
            (data.clone(), Login { verified_for: of("m", "usr_b"), known: known("usr_b"), ..login.clone() }),
            (data.clone(), Login { verified_for: None, ..login.clone() }),
            (data.clone(), Login { known: None, ..login.clone() }),
            (data.clone(), Login { restoring: false, ..login.clone() }),
            (data.clone(), Login { user: known("usr_a"), allowed: true, ..login.clone() }),
            (LauncherState { kept: None, ..data.clone() }, login.clone()),
            (LauncherState { verified_for: None, ..data.clone() }, login.clone()),
            (LauncherState { source: Source::Nothing, ..data.clone() }, login.clone()),
        ];
        assert!(not.iter().all(|(d, l)| !held(d, l)));
        let mut state = State { data: Arc::new(data), login: Some(Some("usr_a".into())), held: true, ..Default::default() };
        assert!(!state.stale() && !list::rows(&state.data, "", &HashSet::new()).is_empty());
        let to = state.data.friends[0].id.clone();
        let mut sent = Vec::new();
        for action in [Action::Boop { to: to.clone(), emoji: None }, Action::RequestInvite { to: to.clone() }, Action::Dismiss { id: "not_1".into() }, Action::OpenProfile { id: to.clone() }, Action::Refresh] {
            state.press(1.0, action, |a| {
                sent.push(a);
                true
            });
        }
        // Its Try again alone goes, bound to no account: it asks Orbiters and VRChat for the session again (batch 1129 B).
        assert_eq!(sent, [Action::Refresh]);
        assert!(state.booped.is_empty() && state.requested.is_empty() && state.dismissed.is_empty());
        // What this computer does alone still goes.
        let play = Action::PlayOn { mode: orbiters_core::launcher::LaunchMode::Vr, profile: 0 };
        state.press(1.0, play.clone(), |a| {
            sent.push(a);
            true
        });
        assert_eq!(sent, [Action::Refresh, play]);
    }

    #[test]
    fn offline_starts_folded_and_then_what_the_person_chose_is_kept() {
        assert_eq!(folded_from(None), [list::OFFLINE.to_string()].into());
        assert!(folded_from(Some(b"[]".to_vec())).is_empty(), "opened once: stays open");
        assert_eq!(folded_from(Some(br#"["group_0","website"]"#.to_vec())), ["group_0".to_string(), "website".to_string()].into());
    }

    #[test]
    fn home_stays_as_it_was_until_there_is_something_to_show() {
        let mut state = State::default();
        assert!(!state.shown());
        let mut data = LauncherState::default();
        data.possible.play = true;
        state.set_data(Arc::new(data));
        assert!(state.shown(), "VRChat to start, nobody signed in: the list says how to sign in");
    }

    /// Batch 1201 D round 4 (owner, 2026-12-03: the friends column "just slightly moves up or down to accommodate the N4N0
    /// element above it and doesn't completely disappear and reappear"). Home then Social: one Ui scope (its scroll and
    /// state), the page's slide and fade taken back, its top springing from Home's place to Social's. After a page without
    /// it, it comes in with its page at its place.
    #[test]
    fn the_column_carries_over_a_switch_between_its_pages_and_comes_in_with_any_other() {
        use crate::pages::PageMotion;
        let ctx = egui::Context::default();
        let mut time = 0.0;
        let column = |top: f32| Rect::from_min_max(pos2(700.0, top), pos2(980.0, 780.0));
        let mut run = |visit: u64, top: f32, motion: PageMotion, draw: bool| -> Option<(Rect, f32, Id)> {
            time += 1.0 / 60.0;
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 800.0))), time: Some(time), ..Default::default() };
            let mut out = None;
            let mut output = ctx.run_ui(input, |ui| {
                crate::pages::set_page_motion(ui.ctx(), motion);
                if draw {
                    // As the window draws a page: its own Ui, salted by its visit, sliding and fading.
                    let mut page = ui.new_child(UiBuilder::new().id_salt(("page", visit)));
                    page.multiply_opacity(motion.opacity);
                    let (child, rect) = steady_column(&mut page, visit, column(top).translate(motion.shift));
                    out = Some((rect, child.opacity(), child.id()));
                }
            });
            // Nothing paints these frames.
            output.textures_delta.clear();
            out
        };
        let rest = PageMotion::default();
        let entering = PageMotion { shift: vec2(24.0, 0.0), opacity: 0.0, base: 1.0 };
        // Home, settled.
        let mut home = None;
        for _ in 0..40 {
            home = run(1, 48.0, rest, true);
        }
        let (home_rect, _, home_id) = home.unwrap();
        assert_eq!(home_rect.top(), 48.0);
        // Social's first frame: where Home had it, not slid in, not faded, the same Ui scope.
        let (r, opacity, id) = run(2, 180.0, entering, true).unwrap();
        assert!((r.top() - 48.0).abs() < 8.0, "it starts from Home's place: {}", r.top());
        assert_eq!(r.left(), 700.0, "the page's slide is taken back");
        assert_eq!(opacity, 1.0, "the page's fade is taken back");
        assert_eq!(id, home_id, "one Ui scope across the pages: its scroll and state carry over");
        // Then it settles at Social's place.
        let mut last = None;
        for _ in 0..60 {
            last = run(2, 180.0, rest, true);
        }
        assert!((last.unwrap().0.top() - 180.0).abs() < 0.5);
        // A page without it (Settings) for a while, then Home: it comes in with Home at Home's place.
        for _ in 0..5 {
            run(3, 0.0, rest, false);
        }
        let (r, opacity, _) = run(4, 48.0, entering, true).unwrap();
        assert_eq!((r.top(), r.left()), (48.0, 724.0), "no spring from where it was before; it slides in with its page");
        assert!(opacity < 0.1, "it fades in with its page");
    }
}

/// A link over just the painted location. The rest of the friend's row keeps
/// its profile / conversation action, and the Join and Select pills stay separate.
pub(super) fn world_link(ui: &mut egui::Ui, cx: &mut super::Cx, friend: &Friend, rect: egui::Rect, salt: &str) -> bool {
    let Some(place) = crate::shared_marks::friend_world(friend).filter(|_| rect.is_positive()) else { return false };
    let id = egui::Id::unique(("friend-world", salt, &friend.id, &place.world_id));
    let hit = ui.interact(rect.expand2(egui::vec2(2.0, 2.0)), id, egui::Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(orbiters_i18n::tr("Open world details"));
    if hit.hovered() {
        ui.painter().line_segment([rect.left_bottom(), rect.right_bottom()], (1.0, orbiters_ui::theme::accent()));
    }
    if hit.clicked() {
        cx.go = Some(super::Go::FriendWorld { id: place.world_id.clone(), name: place.world_name.clone() });
    }
    hit.clicked()
}
