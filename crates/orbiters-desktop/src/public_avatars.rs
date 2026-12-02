//! Public Avatars (batch 1201 E, `docs/public-avatars.md`): the gallery's lists, as the window's page (Home, N4N0's
//! features) and the menus' sheet (All tools) show them. Three lists, each asked through the service on a thread of its
//! own and shown as it arrives:
//!
//! - **Found**, while something is searched: what the avatar databases this app may ask found (the service's one searcher,
//!   `orbiters_core::avatar_search`), then the featured and favourite avatars already read whose names match, each once.
//! - **Featured on VRChat**: VRChat's featured public avatars, page after page (the personal VRChat session).
//! - **Your favorites**: the public avatars of the account's avatar favourite lists (the avatar gun's requests).
//!
//! An avatar pressed is the one the side pane shows; VRChat is then asked whether it is public right now and for its builds
//! (one it says is not is taken out of every list, and the service hides it from searches). Equip is the service's
//! (controller/public_avatars.rs). The platform and rank filters keep what every list shows. Nothing is asked while no page
//! shows the gallery.

use crate::backend::Ctl;
use crate::controller::vrchat_data::{ListError, Request, Response, Scope};
use crate::state::Snapshot;
use egui::Color32;
use orbiters_core::avatar_search::{Filters, Found, Platform, PublicAvatar, Rank, Said, Searcher, QUERY_MIN};
use orbiters_i18n::{mark, tr, tr_ctx};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// A search is asked once the typing paused this long.
pub const TYPING_PAUSE: Duration = Duration::from_millis(450);

pub const TITLE: &str = mark("Public Avatars");
pub const SUB: &str = mark("Find a public avatar and wear it in VRChat");
pub const SEARCH_HINT: &str = mark("Search public avatars");
pub const FOUND: &str = mark("Found");
pub const FEATURED: &str = mark("Featured on VRChat");
pub const FAVORITES: &str = mark("Your favorites");
pub const EQUIP: &str = mark("Equip");
pub const EQUIPPING: &str = mark("Equipping…");
pub const WEARING: &str = mark("Wearing");
pub const MORE: &str = mark("Show more");
pub const RETRY: &str = mark("Try again");
pub const ANY_PLATFORM: &str = mark("All platforms");
pub const ANY_RANK: &str = mark("Any rank");
pub const SIGN_IN_LISTS: &str = mark("Sign in to VRChat in Orbiters - N4N0 to see VRChat's featured avatars and your favorites, and to equip.");
pub const GATED_LISTS: &str = mark("VRChat sign-in isn't available for your Orbiters account right now: featured avatars, favorites and Equip need it.");
pub const NOTHING_FOUND: &str = mark("No public avatar found by that name.");
pub const TYPE_MORE: &str = mark("Type at least two letters.");
pub const NO_DATABASE: &str = mark("Searching every public avatar needs an avatar database, and none is connected in this version yet. Names from VRChat's featured avatars and your favorites are searched meanwhile.");
pub const EMPTY_FAVORITES: &str = mark("No public avatar in your favorites yet.");
pub const FILTERED_OUT: &str = mark("Nothing here matches the filters.");
pub const PICK_ONE: &str = mark("Pick an avatar to see it here and equip it.");
pub const NOT_PUBLIC: &str = mark("VRChat says this avatar isn't public anymore.");
pub const CHECKING: &str = mark("Checking with VRChat…");
pub const FROM: &str = mark("From {source}");
pub const BY: &str = mark("by {author}");

/// Which list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Found,
    Featured,
    Favorites,
}

impl Kind {
    pub fn title(self) -> &'static str {
        tr(match self {
            Kind::Found => FOUND,
            Kind::Featured => FEATURED,
            Kind::Favorites => FAVORITES,
        })
    }
}

/// How a list stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Load {
    Loading,
    /// Read; a next page may be asked for (Show more).
    Ready { more: bool },
    /// Could not be read: in words, with Try again.
    Failed(String),
    /// Not asked, and why, in words (no VRChat sign-in, too few letters).
    Off(String),
}

/// A list as the pages show it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub kind: Kind,
    pub avatars: Vec<PublicAvatar>,
    pub load: Load,
    /// A line said above the list (no database connected yet), if any.
    pub note: Option<String>,
}

/// The avatar the side pane shows, as VRChat said it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Checked {
    Checking,
    /// Public, with what VRChat says of it.
    Public(PublicAvatar),
    NotPublic,
    /// VRChat could not be asked (no sign-in, a failure): the database's word stands.
    Unknown,
}

enum Came {
    Found { query: String, page: usize, result: Result<Found, String> },
    Featured { page: usize, result: Result<(Vec<PublicAvatar>, bool), String> },
    Favorites(Result<Vec<PublicAvatar>, String>),
    Checked { id: String, result: Checked },
}

/// The gallery's lists, read through the service for one VRChat account.
pub struct Gallery {
    /// What is typed, since when, and what was last searched.
    query: String,
    typed_at: Option<Instant>,
    searched: String,
    pub filters: Filters,
    found: Section,
    found_page: usize,
    featured: Section,
    featured_page: usize,
    favorites: Section,
    selected: Option<String>,
    checked: HashMap<String, Checked>,
    hidden: HashSet<String>,
    scope: Option<Scope>,
    tx: mpsc::Sender<Came>,
    rx: mpsc::Receiver<Came>,
    /// Requests on their way (the pages show a loading state, and look again).
    waiting: usize,
    /// Made-up lists (tests, screenshots): nothing is asked.
    stand_in: bool,
}

impl Default for Gallery {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        let section = |kind| Section { kind, avatars: Vec::new(), load: Load::Loading, note: None };
        Self {
            query: String::new(),
            typed_at: None,
            searched: String::new(),
            filters: Filters::default(),
            found: section(Kind::Found),
            found_page: 0,
            featured: section(Kind::Featured),
            featured_page: 0,
            favorites: section(Kind::Favorites),
            selected: None,
            checked: HashMap::new(),
            hidden: HashSet::new(),
            scope: None,
            tx,
            rx,
            waiting: 0,
            stand_in: false,
        }
    }
}

/// A list's answer from the service, in words when it failed.
fn listed(r: crate::controller::vrchat_data::Result) -> Result<Response, String> {
    match r {
        Ok(Response::ListError(e)) => Err(crate::avatar_gun_picker::failure(&e)),
        Ok(other) => Ok(other),
        Err(e) => Err(e),
    }
}

fn something_else() -> String {
    tr("The app's service answered something else.").to_string()
}

impl Gallery {
    /// Made-up lists for tests and the screenshot review: nothing is asked.
    pub fn stand_in(&mut self, query: &str, found: Option<Section>, featured: Section, favorites: Section, selected: Option<(&str, Checked)>) {
        self.stand_in = true;
        self.query = query.to_string();
        self.searched = query.trim().to_string();
        self.typed_at = None;
        if let Some(found) = found {
            self.found = found;
        }
        self.featured = featured;
        self.favorites = favorites;
        self.checked.clear();
        self.selected = selected.as_ref().map(|(id, _)| id.to_string());
        if let Some((id, checked)) = selected {
            self.checked.insert(id.to_string(), checked);
        }
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    /// The words typed changed (the search is asked once the typing pauses).
    pub fn set_query(&mut self, text: &str) {
        let text: String = text.chars().take(orbiters_core::avatar_search::QUERY_MAX).collect();
        if text != self.query {
            self.query = text;
            self.typed_at = Some(Instant::now());
        }
    }

    /// Searched now (Enter, the keyboard's Search).
    pub fn search_now(&mut self) {
        self.typed_at = Some(Instant::now() - TYPING_PAUSE);
    }

    /// Something is searched: the found list shows first, alone.
    pub fn searching(&self) -> bool {
        !self.searched.is_empty()
    }

    /// When the typing pause ends, if one is under way (the pages ask for a frame then).
    pub fn wake_at(&self) -> Option<Instant> {
        self.typed_at.map(|t| t + TYPING_PAUSE)
    }

    /// A request is on its way.
    pub fn loading(&self) -> bool {
        self.waiting > 0
    }

    /// The lists shown, in order: the found list while searching, else featured then favourites; each kept to the filters.
    pub fn sections(&self) -> Vec<Section> {
        let keep = |s: &Section| Section { avatars: s.avatars.iter().filter(|a| !self.hidden.contains(&a.id) && self.filters.keeps(a)).cloned().collect(), ..s.clone() };
        if self.searching() {
            vec![keep(&self.found)]
        } else {
            vec![keep(&self.featured), keep(&self.favorites)]
        }
    }

    /// Some list has avatars the filters took out (said where it is empty).
    pub fn filtered(&self, kind: Kind) -> bool {
        let s = match kind {
            Kind::Found => &self.found,
            Kind::Featured => &self.featured,
            Kind::Favorites => &self.favorites,
        };
        s.avatars.iter().any(|a| !self.hidden.contains(&a.id)) && s.avatars.iter().all(|a| self.hidden.contains(&a.id) || !self.filters.keeps(a))
    }

    pub fn selected_id(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    /// The avatar the side pane shows, as listed and as VRChat said it.
    pub fn selected(&self) -> Option<(PublicAvatar, Checked)> {
        let id = self.selected.as_deref()?;
        let listed = [&self.found, &self.featured, &self.favorites].into_iter().flat_map(|s| s.avatars.iter()).find(|a| a.id == id).cloned();
        let checked = self.checked.get(id).cloned().unwrap_or(Checked::Unknown);
        let avatar = match (&checked, listed) {
            // VRChat's word on its builds and author, the database's on the rest where VRChat says nothing.
            (Checked::Public(v), Some(l)) => PublicAvatar {
                author: if v.author.is_empty() { l.author.clone() } else { v.author.clone() },
                description: if v.description.is_empty() { l.description.clone() } else { v.description.clone() },
                thumbnail: if v.thumbnail.is_empty() { l.thumbnail.clone() } else { v.thumbnail.clone() },
                platforms: if v.platforms.known() { v.platforms } else { l.platforms },
                performance: if v.platforms.known() { v.performance } else { l.performance },
                source: l.source,
                ..v.clone()
            },
            (Checked::Public(v), None) => v.clone(),
            (_, Some(l)) => l,
            (_, None) => return None,
        };
        Some((avatar, checked))
    }

    /// An avatar pressed: the side pane shows it, and VRChat is asked about it (signed in).
    pub fn select(&mut self, id: &str, backend: Option<&Ctl>, snap: &Snapshot) {
        self.selected = Some(id.to_string());
        if self.stand_in || matches!(self.checked.get(id), Some(Checked::Public(_) | Checked::NotPublic | Checked::Checking)) {
            return;
        }
        let scope = Scope::of(snap);
        let Some(backend) = backend.filter(|_| scope.signed_in()) else {
            self.checked.insert(id.to_string(), Checked::Unknown);
            return;
        };
        self.checked.insert(id.to_string(), Checked::Checking);
        self.ask(backend, scope, Request::PublicAvatar { id: id.to_string() }, {
            let id = id.to_string();
            move |r| Came::Checked {
                id,
                result: match r {
                    Ok(Response::PublicAvatar(Some(a))) => Checked::Public(a),
                    Ok(Response::PublicAvatar(None)) => Checked::NotPublic,
                    _ => Checked::Unknown,
                },
            }
        });
    }

    /// Show more of the list `kind` (its next page).
    pub fn more(&mut self, kind: Kind, backend: Option<&Ctl>, snap: &Snapshot) {
        let Some(backend) = backend.filter(|_| !self.stand_in) else { return };
        let scope = Scope::of(snap);
        match kind {
            Kind::Found if self.found.load == (Load::Ready { more: true }) => {
                self.found.load = Load::Loading;
                self.found_page += 1;
                self.ask_found(backend, scope);
            }
            Kind::Featured if self.featured.load == (Load::Ready { more: true }) => {
                self.featured.load = Load::Loading;
                self.featured_page += 1;
                self.ask_featured(backend, scope);
            }
            _ => {}
        }
    }

    /// Asked again from the start (Try again).
    pub fn again(&mut self) {
        if !self.stand_in {
            self.scope = None;
            if !self.searched.is_empty() {
                self.searched.clear();
                self.typed_at = Some(Instant::now() - TYPING_PAUSE);
            }
        }
    }

    fn ask(&mut self, backend: &Ctl, scope: Scope, request: Request, came: impl FnOnce(crate::controller::vrchat_data::Result) -> Came + Send + 'static) {
        self.waiting += 1;
        let (backend, tx) = (backend.clone(), self.tx.clone());
        std::thread::Builder::new()
            .name("public-avatars".into())
            .spawn(move || {
                let _ = tx.send(came(backend.vrchat_data(scope, request)));
            })
            .ok();
    }

    fn ask_found(&mut self, backend: &Ctl, scope: Scope) {
        let (query, page) = (self.searched.clone(), self.found_page);
        self.ask(backend, scope, Request::PublicAvatarSearch { query: query.clone(), page }, move |r| Came::Found {
            query,
            page,
            result: match listed(r) {
                Ok(Response::PublicAvatars(found)) => Ok(found),
                Ok(_) => Err(something_else()),
                Err(e) => Err(e),
            },
        });
    }

    fn ask_featured(&mut self, backend: &Ctl, scope: Scope) {
        let page = self.featured_page;
        self.ask(backend, scope, Request::FeaturedAvatars { page }, move |r| Came::Featured {
            page,
            result: match listed(r) {
                Ok(Response::PublicAvatarPage { avatars, more }) => Ok((avatars, more)),
                Ok(_) => Err(something_else()),
                Err(e) => Err(e),
            },
        });
    }

    fn ask_favorites(&mut self, backend: &Ctl, scope: Scope) {
        self.waiting += 1;
        let (backend, tx) = (backend.clone(), self.tx.clone());
        std::thread::Builder::new()
            .name("public-avatars".into())
            .spawn(move || {
                let _ = tx.send(Came::Favorites(read_favorites(&backend, &scope)));
            })
            .ok();
    }

    /// While a page shows the gallery: asks for the lists of the VRChat account signed in now (again when another is), the
    /// search once the typing paused, and takes what came. Whether what shows changed.
    pub fn follow(&mut self, backend: Option<&Ctl>, snap: &Snapshot) -> bool {
        let mut changed = false;
        loop {
            match self.rx.try_recv() {
                Ok(came) => {
                    self.waiting = self.waiting.saturating_sub(1);
                    self.take(came);
                    changed = true;
                }
                Err(_) => break,
            }
        }
        if self.stand_in {
            return changed;
        }
        let scope = Scope::of(snap);
        if self.scope.as_ref() != Some(&scope) && (backend.is_some() || !scope.signed_in()) {
            // Another account (or Try again): the lists start over.
            self.scope = Some(scope.clone());
            self.featured_page = 0;
            self.checked.clear();
            changed = true;
            if let Some(backend) = backend.filter(|_| scope.signed_in()) {
                self.featured = Section { kind: Kind::Featured, avatars: Vec::new(), load: Load::Loading, note: None };
                self.favorites = Section { kind: Kind::Favorites, avatars: Vec::new(), load: Load::Loading, note: None };
                self.ask_featured(backend, scope.clone());
                self.ask_favorites(backend, scope.clone());
            } else {
                let why = tr(if snap.vrchat_login.allowed { SIGN_IN_LISTS } else { GATED_LISTS }).to_string();
                self.featured = Section { kind: Kind::Featured, avatars: Vec::new(), load: Load::Off(why.clone()), note: None };
                self.favorites = Section { kind: Kind::Favorites, avatars: Vec::new(), load: Load::Off(why), note: None };
            }
            // What was searched is asked again for this account too.
            if !self.searched.is_empty() {
                self.typed_at.get_or_insert(Instant::now() - TYPING_PAUSE);
                self.searched.clear();
            }
        }
        if self.typed_at.is_some_and(|t| t.elapsed() >= TYPING_PAUSE) {
            let Some(backend) = backend else {
                // Words too few say so even with nothing to ask.
                if Searcher::query(&self.query).chars().count() < QUERY_MIN && !self.query.trim().is_empty() {
                    self.typed_at = None;
                    self.searched = Searcher::query(&self.query);
                    self.found = Section { kind: Kind::Found, avatars: Vec::new(), load: Load::Off(tr(TYPE_MORE).into()), note: None };
                    changed = true;
                }
                return changed;
            };
            self.typed_at = None;
            let words = Searcher::query(&self.query);
            if words != self.searched {
                self.searched = words.clone();
                self.found_page = 0;
                changed = true;
                if words.is_empty() {
                    self.found = Section { kind: Kind::Found, avatars: Vec::new(), load: Load::Ready { more: false }, note: None };
                } else if words.chars().count() < QUERY_MIN {
                    self.found = Section { kind: Kind::Found, avatars: Vec::new(), load: Load::Off(tr(TYPE_MORE).into()), note: None };
                } else {
                    self.found = Section { kind: Kind::Found, avatars: self.matching(&words), load: Load::Loading, note: None };
                    self.ask_found(backend, scope);
                }
            }
        }
        changed
    }

    /// The featured and favourite avatars already read whose names (or authors) match `words`.
    fn matching(&self, words: &str) -> Vec<PublicAvatar> {
        let q = orbiters_core::search::Query::new(words);
        let mut seen = HashSet::new();
        self.featured.avatars.iter().chain(&self.favorites.avatars).filter(|a| q.matches_any([a.name.as_str(), a.author.as_str()]) && seen.insert(a.id.clone())).cloned().collect()
    }

    fn take(&mut self, came: Came) {
        match came {
            Came::Found { query, page, result } => {
                if query != self.searched || page != self.found_page {
                    return;
                }
                match result {
                    Ok(found) => {
                        let mut avatars = if page == 0 { self.matching(&query) } else { std::mem::take(&mut self.found.avatars) };
                        // The databases' answers first, then names matched here that they did not have.
                        let mut kept: Vec<PublicAvatar> = Vec::new();
                        let mut seen = HashSet::new();
                        if page > 0 {
                            for a in avatars.drain(..) {
                                if seen.insert(a.id.clone()) {
                                    kept.push(a);
                                }
                            }
                        }
                        for a in found.avatars.iter().cloned().chain(avatars) {
                            if seen.insert(a.id.clone()) {
                                kept.push(a);
                            }
                        }
                        let connected = found.searchable();
                        let failed = found.sources.iter().find_map(|s| match &s.said {
                            Said::Failed(why) => Some(why.clone()),
                            Said::Busy { seconds } => Some(orbiters_i18n::fill(tr(mark("{name} asks to slow down. Try again in {seconds} s.")), &[("name", &s.name), ("seconds", seconds)])),
                            Said::Refused => Some(orbiters_i18n::fill(tr(mark("{name} refused this app's search.")), &[("name", &s.name)])),
                            _ => None,
                        });
                        self.found.note = if !connected { Some(tr(NO_DATABASE).into()) } else { failed.filter(|_| found.avatars.is_empty()) };
                        self.found.avatars = kept;
                        self.found.load = Load::Ready { more: found.more };
                    }
                    Err(e) => self.found.load = Load::Failed(e),
                }
            }
            Came::Featured { page, result } => {
                if page != self.featured_page {
                    return;
                }
                match result {
                    Ok((avatars, more)) => {
                        let seen: HashSet<String> = self.featured.avatars.iter().map(|a| a.id.clone()).collect();
                        self.featured.avatars.extend(avatars.into_iter().filter(|a| !seen.contains(&a.id)));
                        self.featured.load = Load::Ready { more };
                    }
                    Err(e) => self.featured.load = Load::Failed(e),
                }
            }
            Came::Favorites(result) => match result {
                Ok(avatars) => {
                    self.favorites.note = avatars.is_empty().then(|| tr(EMPTY_FAVORITES).to_string());
                    self.favorites.avatars = avatars;
                    self.favorites.load = Load::Ready { more: false };
                }
                Err(e) => self.favorites.load = Load::Failed(e),
            },
            Came::Checked { id, result } => {
                if result == Checked::NotPublic {
                    self.hidden.insert(id.clone());
                }
                self.checked.insert(id, result);
            }
        }
    }

    /// The avatar VRChat said is not public (the side pane says so until another is picked).
    pub fn hidden(&self, id: &str) -> bool {
        self.hidden.contains(id)
    }
}

/// What Equip shows for the avatar picked, in the window and the menus alike.
#[derive(Clone, Debug, PartialEq)]
pub struct EquipView {
    pub label: &'static str,
    pub glyph: &'static str,
    /// It can be pressed.
    pub enabled: bool,
    /// No button: the avatar cannot be worn (VRChat says it is not public).
    pub hidden: bool,
    /// A line under it: what happened or what to do; whether it is a warning.
    pub line: Option<(String, bool)>,
    /// Sign in to VRChat is offered beside the line.
    pub sign_in: bool,
}

/// Equip for avatar `id` as VRChat said it (`checked`), the app's state `snap` and the avatar worn.
pub fn equip_view(snap: &Snapshot, id: &str, checked: &Checked, worn: Option<&str>) -> EquipView {
    use crate::controller::public_avatars::{ready, EquipState};
    use orbiters_ui::icons;
    if *checked == Checked::NotPublic {
        return EquipView { label: tr(EQUIP), glyph: icons::PERSON_ARMS_SPREAD, enabled: false, hidden: true, line: Some((tr(NOT_PUBLIC).into(), true)), sign_in: false };
    }
    let state = snap.public_avatars.equip.as_ref().filter(|e| e.id == id).map(|e| e.state.clone());
    let wearing = worn == Some(id) || state == Some(EquipState::Worn);
    let ready = ready(snap);
    let (label, glyph, enabled) = match (&state, wearing) {
        (_, true) => (tr(WEARING), icons::CHECK_CIRCLE, false),
        (Some(EquipState::Busy), _) => (tr(EQUIPPING), icons::CIRCLE_NOTCH, false),
        _ => (tr(EQUIP), icons::PERSON_ARMS_SPREAD, ready.is_ok() && *checked != Checked::Checking),
    };
    let (line, sign_in) = match (&state, &ready) {
        (Some(EquipState::Failed(why)), _) => (Some((why.says(), true)), why.signs_in()),
        // Under way, or done: nothing more to say.
        (Some(EquipState::Busy), _) => (None, false),
        _ if wearing => (None, false),
        (_, Err(why)) => (Some((why.says(), false)), why.signs_in()),
        _ if *checked == Checked::Checking => (Some((tr(CHECKING).into(), false)), false),
        _ => (None, false),
    };
    EquipView { label, glyph, enabled, hidden: false, line, sign_in }
}

/// On a thread: every avatar favourite list of the account, its public avatars each once, in VRChat's order.
fn read_favorites(backend: &Ctl, scope: &Scope) -> Result<Vec<PublicAvatar>, String> {
    let groups = match listed(backend.vrchat_data(scope.clone(), Request::AvatarFavoriteGroups))? {
        Response::AvatarGroups(groups) => groups,
        _ => return Err(something_else()),
    };
    let mut out: Vec<PublicAvatar> = Vec::new();
    let mut seen = HashSet::new();
    for (tag, _) in groups {
        match backend.vrchat_data(scope.clone(), Request::AvatarFavorites { group: tag }) {
            Ok(Response::AvatarList(list)) => out.extend(list.iter().filter_map(PublicAvatar::from_vrchat).filter(|a| seen.insert(a.id.clone()))),
            // A rate limit holds the rest: what was read shows.
            Ok(Response::ListError(ListError::RateLimited { .. })) => break,
            Ok(Response::ListError(e)) if out.is_empty() => return Err(crate::avatar_gun_picker::failure(&e)),
            _ => {}
        }
    }
    Ok(out)
}

/// Made-up avatars for tests and the screenshot review (invented names, VRChat's picture addresses).
pub fn sample(names: &[&str], first: usize) -> Vec<PublicAvatar> {
    use orbiters_core::avatar_search::{Performance, Platforms, Rank};
    let ranks = [Rank::Excellent, Rank::Good, Rank::Medium, Rank::Poor, Rank::VeryPoor];
    names
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let n = first + i;
            PublicAvatar {
                id: format!("avtr_00000000-0000-4000-8000-{n:012}"),
                name: name.to_string(),
                author: ["Maker Of Foxes", "Pixel Tailor", "Moss & Stone", "Studio Nebula"][n % 4].into(), // i18n: not shown (made-up authors)
                author_id: format!("usr_00000000-0000-4000-8000-{:012}", 900 + n % 4),
                description: "A made-up avatar for the screenshot review: soft colours, a scarf, and big ears that move.".into(), // i18n: not shown (made-up description)
                thumbnail: String::new(),
                platforms: Platforms { pc: true, android: n % 3 != 2, ios: n % 4 == 0 },
                performance: Performance { pc: Some(ranks[n % 5]), android: (n % 3 != 2).then(|| ranks[(n + 2) % 5]), ios: (n % 4 == 0).then(|| ranks[(n + 1) % 5]) },
                source: if n % 2 == 0 { "VRChat".into() } else { "avtr.icu".into() }, // i18n: not shown (a source's name)
            }
        })
        .collect()
}

/// A platform's name, the same in every language.
pub fn platform_name(p: Platform) -> &'static str {
    match p {
        Platform::Pc => "PC",           // i18n: not shown (a platform's name)
        Platform::Android => "Android", // i18n: not shown (a platform's name)
        Platform::Ios => "iOS",         // i18n: not shown (a platform's name)
    }
}

/// VRChat's word for a rank.
pub fn rank_name(r: Rank) -> &'static str {
    match r {
        Rank::Excellent => tr_ctx("performance rank", "Excellent"),
        Rank::Good => tr_ctx("performance rank", "Good"),
        Rank::Medium => tr_ctx("performance rank", "Medium"),
        Rank::Poor => tr_ctx("performance rank", "Poor"),
        Rank::VeryPoor => tr_ctx("performance rank", "Very Poor"),
    }
}

/// A rank's colour, as VRChat's ranks read: green to red.
pub fn rank_colour(r: Rank) -> Color32 {
    match r {
        Rank::Excellent => Color32::from_rgb(0x4a, 0xde, 0x80),
        Rank::Good => Color32::from_rgb(0x86, 0xd9, 0x5f),
        Rank::Medium => Color32::from_rgb(0xfa, 0xcc, 0x15),
        Rank::Poor => Color32::from_rgb(0xfb, 0x92, 0x3c),
        Rank::VeryPoor => Color32::from_rgb(0xf8, 0x71, 0x71),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_core::avatar_search::{Platform, Rank, Source};

    fn gallery() -> Gallery {
        let mut g = Gallery::default();
        g.featured = Section { kind: Kind::Featured, avatars: sample(&["Neon Fox", "Paper Robot", "Mossy Golem"], 0), load: Load::Ready { more: true }, note: None };
        // Neon Fox is both featured and a favourite: one avatar, one id.
        let both = g.featured.avatars[0].clone();
        g.favorites = Section { kind: Kind::Favorites, avatars: vec![sample(&["Glass Cat"], 10).remove(0), both], load: Load::Ready { more: false }, note: None };
        g
    }

    /// Searching shows the found list alone: the databases' answers first, then featured and favourite names that match,
    /// each once; an answer to words no longer searched changes nothing.
    #[test]
    fn a_search_lists_the_databases_first_then_the_names_known_here() {
        let mut g = gallery();
        g.searched = "fox".into();
        g.found = Section { kind: Kind::Found, avatars: g.matching("fox"), load: Load::Loading, note: None };
        assert_eq!(g.found.avatars.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["Neon Fox"]);
        let db = sample(&["Paper Fox", "Neon Fox"], 10);
        let mut same = db.clone();
        same[1].id = g.featured.avatars[0].id.clone();
        g.take(Came::Found { query: "cat".into(), page: 0, result: Ok(Found { avatars: sample(&["Cat"], 50), more: false, sources: vec![] }) });
        assert_eq!(g.found.load, Load::Loading, "an answer to other words changes nothing");
        let sources = vec![Source { id: "avtr-icu".into(), name: "avtr.icu".into(), said: Said::Answered(2) }];
        g.take(Came::Found { query: "fox".into(), page: 0, result: Ok(Found { avatars: same, more: true, sources }) });
        let names: Vec<_> = g.sections()[0].avatars.iter().map(|a| a.name.clone()).collect();
        assert_eq!(names, ["Paper Fox", "Neon Fox"], "each once, the database's first");
        assert_eq!(g.found.load, Load::Ready { more: true });
        assert!(g.found.note.is_none());
        assert_eq!(g.sections().len(), 1, "searching: the found list alone");
    }

    /// With no database this app may ask, a search says so and still finds the names known here.
    #[test]
    fn without_a_database_a_search_says_so_and_finds_names_known_here() {
        let mut g = gallery();
        g.searched = "glass".into();
        let sources = vec![Source { id: "avtr-icu".into(), name: "avtr.icu".into(), said: Said::NoContact }, Source { id: "avtrdb".into(), name: "avtrDB".into(), said: Said::NotAgreed }];
        g.take(Came::Found { query: "glass".into(), page: 0, result: Ok(Found { avatars: vec![], more: false, sources }) });
        assert_eq!(g.found.avatars.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["Glass Cat"]);
        assert_eq!(g.found.note.as_deref(), Some(tr(NO_DATABASE)));
    }

    /// The filters keep what every list shows, and an empty list says the filters took everything.
    #[test]
    fn filters_keep_every_list() {
        let mut g = gallery();
        assert_eq!(g.sections().iter().map(|s| s.avatars.len()).collect::<Vec<_>>(), [3, 2]);
        g.filters = Filters { platform: Some(Platform::Ios), at_least: None };
        let shown = g.sections();
        assert!(shown.iter().flat_map(|s| &s.avatars).all(|a| a.platforms.ios));
        g.filters = Filters { platform: Some(Platform::Pc), at_least: Some(Rank::Excellent) };
        assert!(g.sections()[1].avatars.iter().all(|a| a.performance.pc == Some(Rank::Excellent)));
        g.filters = Filters { platform: Some(Platform::Ios), at_least: Some(Rank::Excellent) };
        assert!(g.filtered(Kind::Favorites) || !g.sections()[1].avatars.is_empty());
    }

    /// An avatar VRChat says is not public leaves every list; one it says is public shows VRChat's builds.
    #[test]
    fn what_vrchat_says_of_the_avatar_picked_is_what_shows() {
        let mut g = gallery();
        let id = g.featured.avatars[1].id.clone();
        g.selected = Some(id.clone());
        g.checked.insert(id.clone(), Checked::Checking);
        let (a, c) = g.selected().unwrap();
        assert_eq!((a.name.as_str(), c), ("Paper Robot", Checked::Checking));
        let mut vrchat = a.clone();
        vrchat.platforms = orbiters_core::avatar_search::Platforms { pc: true, android: false, ios: false };
        vrchat.author = String::new();
        g.take(Came::Checked { id: id.clone(), result: Checked::Public(vrchat) });
        let (a, _) = g.selected().unwrap();
        assert!(a.platforms.pc && !a.platforms.android && !a.author.is_empty(), "VRChat's builds, the list's author where VRChat says none");
        g.take(Came::Checked { id: id.clone(), result: Checked::NotPublic });
        assert!(g.hidden(&id) && !g.sections()[0].avatars.iter().any(|a| a.id == id));
    }

    /// Signed out: nothing is asked, and both lists say what to do.
    #[test]
    fn signed_out_the_lists_say_what_to_do() {
        let mut g = Gallery::default();
        let snap = Snapshot::new(Default::default());
        assert!(g.follow(None, &snap));
        assert!(matches!(g.sections()[0].load, Load::Off(_)) && matches!(g.sections()[1].load, Load::Off(_)));
        assert!(!g.loading());
        g.set_query("f");
        g.search_now();
        g.follow(None, &snap);
        assert_eq!(g.sections()[0].load, Load::Off(tr(TYPE_MORE).into()), "one letter asks nothing");
    }

    /// Equip says what to do before the press, what is under way, what happened, and is never offered for an avatar VRChat
    /// says is not public.
    #[test]
    fn equip_says_what_to_do_and_what_happened() {
        use crate::controller::public_avatars::{Equip, EquipState, Why};
        let id = "avtr_00000000-0000-4000-8000-000000000001";
        let mut snap = Snapshot::new(Default::default());
        snap.vrchat_login.allowed = true;
        let signed_out = equip_view(&snap, id, &Checked::Unknown, None);
        assert!(!signed_out.enabled && signed_out.sign_in && signed_out.line.is_some());
        snap.vrchat_login.user = Some(serde_json::from_value(serde_json::json!({"id": "usr_test", "displayName": "Tester"})).unwrap());
        snap.vrchat.running = true;
        snap.vrchat.world.local_player = Some("Tester".into());
        snap.vrchat.world.players.insert("usr_test".into(), "Tester".into());
        let ready = equip_view(&snap, id, &Checked::Unknown, None);
        assert!(ready.enabled && ready.line.is_none() && ready.label == tr(EQUIP));
        assert!(!equip_view(&snap, id, &Checked::Checking, None).enabled, "not while VRChat is asked");
        assert!(equip_view(&snap, id, &Checked::NotPublic, None).hidden);
        snap.public_avatars.equip = Some(Equip { id: id.into(), name: "A".into(), state: EquipState::Busy, serial: 1 });
        let busy = equip_view(&snap, id, &Checked::Unknown, None);
        assert!(!busy.enabled && busy.label == tr(EQUIPPING) && busy.line.is_none());
        assert!(equip_view(&snap, "avtr_00000000-0000-4000-8000-000000000002", &Checked::Unknown, None).enabled, "another avatar's press is not this one's");
        snap.public_avatars.equip.as_mut().unwrap().state = EquipState::Failed(Why::DidNotFollow);
        let failed = equip_view(&snap, id, &Checked::Unknown, None);
        assert!(failed.enabled && failed.line.as_ref().is_some_and(|(_, warn)| *warn));
        assert_eq!(equip_view(&snap, id, &Checked::Unknown, Some(id)).label, tr(WEARING));
    }

    #[test]
    fn its_words_are_in_every_language() {
        for language in orbiters_i18n::Language::TRANSLATED {
            for words in [TITLE, SUB, SEARCH_HINT, FOUND, FEATURED, FAVORITES, EQUIP, WEARING, NO_DATABASE, SIGN_IN_LISTS, PICK_ONE, NOT_PUBLIC] {
                let said = orbiters_i18n::in_language(language, || tr(words).to_string());
                assert!(said != words, "{language:?}: {words}");
            }
        }
    }
}
