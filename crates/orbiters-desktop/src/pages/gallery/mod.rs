//! Photos & captures: local pictures, captures and the authenticated shared feed in one date-ordered gallery, grouped
//! by the instance they were taken in. Cards look like Visited worlds' and Capture files' and grow into the picture
//! window ([`sharing::Dialog`]) that shares them; the instance a group was taken in opens in a popover. Cards are
//! selected (Ctrl/Shift-click, their check, a rubber band) and dragged out of the window into other apps
//! ([`super::gallery_select`]). Each group is laid out as the picker over the gallery says ([`super::gallery_layout`]:
//! rows by default, the website's masonry, or the grid of cards), pictures keeping their shape in the first two; a
//! VRChat multi-layer picture is one card ([`super::gallery_layers`]). The member's Orbiters assets' pictures join in
//! (My assets, [`assets`]); every card has a menu of what can be done with it (a right press, [`card_menu`]).
#[path = "../gallery_folders.rs"]
mod folders;
#[path = "../gallery_assets.rs"]
mod assets;
#[path = "../gallery_devices.rs"]
mod devices;

mod actions;
mod grid;
mod instance;
pub(crate) mod live;
mod fetched;
mod view;
#[cfg(test)]
#[path = "gallery_tests.rs"]
mod tests;

pub use grid::TILE_RADIUS;
pub(crate) use grid::paint_play_badge;
#[cfg(test)]
pub(crate) use grid::video_play_badge;
#[cfg(test)]
pub(crate) use instance::join_available;
pub(super) use instance::{merge_instance_roster, resolve_person_picture, PersonPicture};
pub use view::show;

use actions::*;
use grid::*;
use instance::*;

use super::reconstruct_again::{self as again, Offer};
use super::{
    gallery_layout as arrangement,
    sharing::{self, Dialog},
    Cx, Job,
};
use crate::controller::shared_inbox as controller_inbox;
use crate::controller::shares::{self as controller, Entry};
use egui::emath::GuiRounding as _;
use egui::{pos2, vec2, Align2, Color32, CornerRadius, CursorIcon, Id, Order, Rect, Sense, TextureHandle, Ui, UiBuilder};
use orbiters_core::{
    account::Server,
    settings::GalleryLayout,
    shares::{Feed, Query},
    vrchat_log::WorldState,
};
use orbiters_i18n::{mark, tr, tr_ctx, tr_n};
use orbiters_ui::{
    anim::{self, ease, Spring},
    feedback, icons, logo,
    paint::{self, Gradient},
    theme::{self, weight, Txt},
    widgets::{self, Button, SegOption, Size, Tone, Variant},
};
use std::collections::HashMap;

#[cfg(test)]
thread_local! {
    /// Tests: every request of the feed the page built on this thread (review B01: what a search sends).
    pub(crate) static FEED_ASKED: std::cell::RefCell<Vec<Query>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Tests (review B01): the requests of the feed the gallery's own search path builds over the snapshots `snaps` in turn (as
/// they would come: the other devices' pictures there, then gone…), `typed` typed in the search field at the first one.
#[cfg(test)]
pub(crate) fn search_requests(snaps: &[&crate::state::Snapshot], typed: &str) -> Vec<Query> {
    FEED_ASKED.with(|q| q.borrow_mut().clear());
    let ctx = egui::Context::default();
    let ctl: crate::backend::Ctl = std::sync::Arc::new(crate::backend::Local::new(crate::controller::Controller::new(orbiters_core::settings::Settings::default())));
    let mut state = State::default();
    for (n, snap) in snaps.iter().enumerate() {
        let mut toasts = orbiters_ui::toast::Toasts::default();
        let cx = Cx { ctl: &ctl, snap, toasts: &mut toasts, entered: 0.0, visit: 1, windowed: true, gpu: None, top: 0.0, go: None };
        if n == 0 {
            follow_lists(&mut state, &ctx, &cx, Server::Development);
            state.query = typed.into();
            state.typed(-10.0);
        }
        follow_lists(&mut state, &ctx, &cx, Server::Development);
    }
    FEED_ASKED.with(|q| q.borrow().clone())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    Mine,
    #[default]
    All,
    /// Only 3D captures: this computer's, those on Orbiters and those shared with the member, no picture and no video.
    Captures,
    Shared,
    /// The galleries of the member's communities ([`super::community`]).
    Communities,
    /// The pictures of the Orbiters assets the member made or holds a licence to ([`assets`]).
    Assets,
}
impl Filter {
    fn value(self) -> &'static str {
        match self {
            Self::Mine => "mine",
            Self::All | Self::Captures | Self::Communities | Self::Assets => "all",
            Self::Shared => "shared",
        }
    }

    /// What Orbiters is asked for: its captures alone, or everything.
    fn kind(self) -> Option<orbiters_core::shares::Kind> {
        (self == Self::Captures).then_some(orbiters_core::shares::Kind::Capture)
    }

    /// Whether `e` shows under it, as far as what it is goes.
    fn shows(self, e: &Entry) -> bool {
        self != Self::Captures || !e.is_picture() && !e.is_video()
    }

    /// Whether the communities' pictures show.
    fn communities(self) -> bool {
        matches!(self, Self::All | Self::Communities)
    }

    /// Whether the assets' pictures show.
    fn assets(self) -> bool {
        matches!(self, Self::All | Self::Assets)
    }

    /// Whether this computer's items and the sharing feed show (neither Communities nor My assets alone).
    fn own(self) -> bool {
        !matches!(self, Self::Communities | Self::Assets)
    }
}

/// The instance popover of a group: what it was, who was there, and joining it again while it is open.
struct Instance {
    entry: Entry,
    /// People in the instance as `(user_id, display_name)` so profile pictures load by id or name.
    roster: Vec<(Option<String>, String)>,
    /// The group's Instance button (the popover grows out of it).
    anchor: Rect,
    serial: u64,
    closing: bool,
}

#[derive(Default)]
pub struct State {
    /// The text searched for at the last frame ([`super::new_search`]).
    searched: Option<String>,
    folders: folders::State,
    requests: super::requests::State,
    hash_job: Job<std::collections::HashMap<std::path::PathBuf, String>>,
    hash_asked: std::collections::HashSet<std::path::PathBuf>,
    shown_key: Option<(Filter, String)>,
    shown: Vec<Entry>,
    key: Option<(u64, u64, std::path::PathBuf, bool, String, u64)>,
    /// Who the account is, for the key above (not how its check with Orbiters goes).
    account: crate::pages::AccountFollow,
    /// This computer's entries being made, with the revision of what they are made from beyond the pictures, taken
    /// (and when) before any of it was read.
    /// This computer's entries, with the remote side read for the owner asked for (`ForAccount`: dropped when another).
    local_job: Job<super::ForAccount<(std::time::Instant, u64, Vec<Entry>)>>,
    locals: Vec<Entry>,
    /// The revision `locals` was made from, and when it was taken ([`list_is_stale`]).
    listed: Option<(std::time::Instant, u64)>,
    /// The visit history and the upload records at these files, no picture read (tests).
    #[cfg(test)]
    sources: Option<(std::path::PathBuf, Option<std::path::PathBuf>)>,
    feed: Feed,
    /// A page of the feed, and the item announced as shared with the member when it was asked with it ([`Feed::refresh`]).
    feed_job: Job<super::ForAccount<Result<(Feed, Announced), anyhow::Error>>>,
    asked: Option<(Filter, String)>,
    /// The newest grant the member held when the feed was last asked (controller/shared_inbox.rs): a newer one reads its
    /// first page again.
    inbox_latest: Option<u64>,
    /// The page on its way is that first page read again for this newest grant: it joins what shows ([`Feed::refresh`]),
    /// and only once it did is that grant taken as shown (`inbox_latest`).
    refreshing: Option<u64>,
    /// The first page asked for afresh (a visit, another filter) with this newest grant: it is shown once it landed with its
    /// announced item.
    fresh: Option<u64>,
    /// After a read again that failed, the next waits until then (`anim::time`).
    refresh_retry_at: f64,
    query: String,
    filter: Filter,
    query_changed: f64,
    error: Option<String>,
    pictures: Option<crate::worlds::Pictures>,
    /// The cards of 3D captures drawn live, while VR is not running ([`live`]).
    live: Option<live::Live>,
    /// The captures of Orbiters whose 3D view is here.
    fetched: fetched::Fetched,
    infos: Option<crate::worlds::Infos>,
    kept_faces: KeptFaces<TextureHandle>,
    kept_faces_scope: Option<crate::controller::vrchat_data::Scope>,
    instance_fixture_world: Option<TextureHandle>,
    instance_fixture_people: HashMap<String, TextureHandle>,
    pub dialog: Option<Dialog>,
    pub video_viewer: Option<super::video_viewer::VideoViewer>,
    instance: Option<Instance>,
    fixture: bool,
    /// Videos open without sound (screenshots of real videos, on a computer someone uses): [`State::stage_silent_videos`].
    silent_videos: bool,
    roster_job: Job<Vec<(Option<String>, String)>>,
    instance_job: Job<Result<Option<bool>, String>>,
    instance_scope: Option<crate::controller::vrchat_data::Scope>,
    instance_checked: bool,
    instance_alive: Option<bool>,
    instance_error: Option<String>,
    /// Each card's picture as last drawn (by entry key): windows open out of it and close back into it.
    cards: HashMap<String, Rect>,
    /// The open window came out of a card of the grid (it rides on the window's way and lands back there; a window
    /// opened elsewhere, from a request, keeps to its own origin).
    from_card: bool,
    /// A picture a card of N4N0's answers asked for (batch 1129 I): its key, what to do with it, and since when it waits for
    /// this computer's list to have it.
    n4n0_asked: Option<(String, PictureAsk, f64)>,
    /// Each group's Instance button as last drawn (by its first entry's key).
    instance_buttons: HashMap<String, Rect>,
    serial: u64,
    /// The first group's instance popover opens once drawn (screenshots).
    stage_instance: bool,
    /// Screenshots of the gallery itself: this computer's items cut to the fixture's two.
    fixture_locals: bool,
    /// Screenshots (`gallery-server-only`): captures on Orbiters only, none on this computer, their pictures read as the
    /// app reads them (from the server `ORBITERS_PUBLIC_API` names).
    fixture_server_only: bool,
    /// The cards chosen, a rubber band and a drag out of the window.
    select: super::gallery_select::Selection,
    /// The galleries of the member's communities and their windows (an asset's picture opens in their window too).
    community: super::community::State,
    /// The member's Orbiters assets and their pictures.
    assets: assets::State,
    /// The pictures of the member's other devices (stream P, experimental): [`devices`].
    devices: devices::State,
    /// Searches stay on this computer: what is typed is never sent to Orbiters' feed (the other devices' pictures can show,
    /// whose worlds and people are personal: review B01). The feed's pages are then filtered here.
    local_search: bool,
    /// The other devices' pictures were in this gallery during this session: searches stay here for the rest of it, whatever
    /// happens to them (review B01: sticky, fail closed).
    devices_seen: bool,
    /// The text in the search field was typed while searches stayed here: it is never sent, even once they no longer do (only
    /// text typed anew where searches are sent is).
    query_local: bool,
    /// A picture from Orbiters saved from a card's menu (Download).
    download_job: Job<anyhow::Result<std::path::PathBuf>>,
    /// Pictures and videos on their way to the bin (Delete in a card's menu).
    delete_job: Job<anyhow::Result<()>>,
    /// How the groups are laid out: chosen here at once, saved in the settings (`photos_layout`), followed when the
    /// settings change elsewhere.
    layout: GalleryLayout,
    layout_saved: Option<GalleryLayout>,
    /// How large the cards are (the slider beside the layout picker, batch 1215): as it is dragged, followed when the
    /// settings change elsewhere, kept in the settings (`photos_card_size`) when let go. `None`: the layout's own size.
    card_size: Option<f32>,
    card_size_saved: Option<f32>,
    /// The shape of each picture the listing gave no size for, once its thumbnail is decoded (by entry key).
    aspects: Shapes,
    /// The revision of `shown`: another one each time the list is made.
    entries_rev: u64,
    /// Where the list's groups and pictures are, made again when what they come from changed.
    places: Option<arrangement::Places>,
    /// How many times they were.
    places_made: u64,
    /// The topmost picture in view, its place in the list and the [`arrangement::Places`] it has it in.
    scroll_anchor: Option<(String, f32, u64)>,
    scroll_offset: f32,
    /// How high what stands under the last card was (a note that something could not be loaded, the next page's row), with what is held of it.
    under_cards: f32,
    layout_width: f32,
    local_dirty: bool,
    /// How many of the feed's are someone else's.
    shared_count: usize,
    /// Where the open window's item was last found in the list.
    dialog_at: usize,
    /// Where the list's top left was on screen at the last frame (its places are counted from there).
    list_base: egui::Pos2,
    /// Screenshots: made-up local pictures added to this computer's (several shapes, a multi-layer picture).
    fixture_extra: Vec<Entry>,
    /// Screenshots: the made-up pictures alone, none of this computer's.
    fixture_only_extra: bool,
    /// The photo editor on a picture from Orbiters (Edit in a card's menu), over the page while it is open.
    editor: Option<super::editor::Editor>,
    /// Export… of a 3D capture of this computer (its card's menu), over the page ([`super::splat_export`]).
    export: Option<super::splat_export::Export>,
    /// Reconstruct again's question from a card's menu, over the page ([`super::reconstruct_again`]).
    again: Option<again::Ask>,
    /// The capture element's height at the last frame (REQUEST21 5).
    capture_h: f32,
    /// A capture the capture element asked to open: its card's window at the next frame, or, not among the cards, its
    /// detail in Capture files (for the page around: [`State::take_review`]).
    review: Option<String>,
    review_elsewhere: Option<std::path::PathBuf>,
    /// Two-step fresh-press confirmation when deleting from a card's context menu.
    delete_confirm: Option<PendingDelete>,
    /// The uploads being deleted from Orbiters (a `capture_shares` job).
    deleting: Option<String>,
    /// Newly recorded video to scroll to and highlight in the gallery (batch 1220 item 2).
    focus_video: Option<FocusVideo>,
    #[cfg(test)]
    deleter: Option<std::sync::Arc<dyn Fn(&std::path::Path) -> anyhow::Result<()> + Send + Sync>>,
}

struct FocusVideo {
    key: String,
    since: f64,
    scroll_pending: bool,
    lit_since: Option<f64>,
    #[cfg(test)]
    scrolled_count: usize,
}

/// How long a newly focused video card keeps its highlight glow.
const FOCUS_HIGHLIGHT_FOR: f64 = 4.0;

fn same_entry_path(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let norm = |s: &str| {
        let s = s.strip_prefix(r"\\?\").unwrap_or(s);
        let s = s.replace('/', "\\");
        if cfg!(windows) { s.to_ascii_lowercase() } else { s }
    };
    norm(a) == norm(b)
}

fn focus_highlight_strength(age: f64) -> f32 {
    if age < 0.0 || age >= FOCUS_HIGHLIGHT_FOR {
        return 0.0;
    }
    let enter = (age / 0.15).min(1.0) as f32;
    let fade = ((FOCUS_HIGHLIGHT_FOR - age) / 0.8).clamp(0.0, 1.0) as f32;
    let pulse = 0.78 + 0.22 * (age as f32 * 4.5).cos();
    (enter * fade * pulse).clamp(0.0, 1.0)
}

/// What a card's Delete asks about.
struct PendingDelete {
    /// Each with the other files it is made of (a multi-layer picture's layers).
    items: Vec<(controller::Local, Vec<std::path::PathBuf>)>,
    /// The first one's: said when it is the only one.
    name: String,
    /// The member's own uploads among them, by card: what is only there too.
    online: Vec<Entry>,
    /// Those go from Orbiters too (the switch, when something of this computer goes; else it is what is asked).
    also: bool,
    cancel_rect: Option<Rect>,
    confirm_rect: Option<Rect>,
}
/// Screenshots: an agent's captures of 2026-11-15 as Orbiters lists them once their folders here were deleted
/// (L-no-thumbnails): two worlds, private uploads and one public per world, each with its picture on Orbiters.
fn server_only_feed(template: &orbiters_core::shares::Item) -> Vec<orbiters_core::shares::Item> {
    use orbiters_core::shares;
    let worlds = [("wrld_6f3c1a8e-2b1d-4c55-9f00-3a5e8d7c1b21", "Paper Theater"), ("wrld_0a9d7e2c-5f4b-4e1a-8c3d-7b6a5f4e3d21", "Robin's Little Pizzeria 2.0")]; // i18n: not shown (VRChat world names: data, never translated)
    let made = [(66, 0, true, "2026-11-10T18:27:33.000Z"), (65, 0, false, "2026-11-10T18:26:56.000Z"), (61, 1, true, "2026-11-10T18:24:21.000Z"), (62, 1, false, "2026-11-10T18:24:40.000Z"), (64, 1, false, "2026-11-10T18:23:08.000Z"), (63, 1, false, "2026-11-10T18:22:47.000Z")];
    made.into_iter()
        .map(|(id, world, public, taken)| {
            let mut item = template.clone();
            item.kind = shares::Kind::Capture;
            item.id = id;
            item.mine = true;
            item.public = public;
            item.grants.clear();
            item.picture = None;
            item.world = shares::World { id: worlds[world].0.into(), name: worlds[world].1.into(), thumbnail_url: None };
            item.taken_at = Some(taken.into());
            item.created_at = taken.into();
            item.instance_id = Some(format!("{}~hidden(usr_c3e5a7b9-4d6f-4b8c-8e2a-3c4d5e6f7081)~region(eu)", 30000 + world * 7));
            item.source_key = None;
            let mut capture = item.capture.clone().unwrap_or_default();
            capture.picture_url = Some(format!("/captures/capture/{id}/file?part=picture"));
            item.capture = Some(capture);
            item
        })
        .collect()
}

impl State {
    /// The search field changed (typed): its text takes the scope searches have now, for good (B01).
    fn typed(&mut self, now: f64) {
        self.query_changed = now;
        self.query_local = self.local_search;
    }

    /// What a request of the feed carries of the search: nothing while searches stay on this computer.
    fn sent_query(&self) -> String {
        if self.local_search || self.query_local {
            String::new()
        } else {
            self.query.trim().to_owned()
        }
    }

    pub fn stage_folders(&mut self) { self.folders.stage(); }
    /// The folders' fixture with the popover closed, for a scenario that opens it with a click.
    pub fn stage_folders_closed(&mut self) { self.folders.stage_closed(); }
    /// Where Manage folders was drawn, and whether its popover is open.
    pub fn folders_button(&self) -> Option<Rect> { self.folders.button() }
    pub fn folders_open(&self) -> bool { self.folders.is_open() }

    pub fn busy(&self) -> bool {
        self.busy_now()
    }

    /// A window, dialog or editor of the page is open (it would be lost if the window closed: `crate::window_rest`).
    pub fn holds(&self) -> bool {
        self.dialog.is_some()
            || self.editor.is_some()
            || self.export.is_some()
            || self.again.is_some()
            || self.instance.is_some()
            || self.community.is_open()
            || self.requests.open
            || self.requests.is_out()
    }

    /// A window of the page is in front of its cards. One on its way back leaves them their presses ([`orbiters_ui::front::window`]).
    fn in_front(&self) -> bool {
        self.dialog.as_ref().is_some_and(|d| !d.closing())
            || self.video_viewer.as_ref().is_some_and(|v| !v.closing())
            || self.instance.as_ref().is_some_and(|i| !i.closing)
            || self.community.in_front()
    }

    /// The photo editor is open: what was done in it is not saved yet.
    pub fn editing(&self) -> bool {
        self.editor.is_some()
    }

    /// The window open on an item.
    pub fn window(&mut self) -> Option<&mut Dialog> {
        self.dialog.as_mut()
    }

    /// The window open on an item holds a 3D view.
    pub fn window_view(&self) -> bool {
        self.dialog.as_ref().is_some_and(Dialog::has_view)
    }

    /// Whether the gallery holds decoded picture caches or worker threads safe to shed while unseen.
    pub fn has_unseen_cache(&self) -> bool {
        !self.fixture
            && !self.holds()
            && self.video_viewer.is_none()
            && (self.pictures.is_some() || self.live.is_some() || !self.kept_faces.is_empty() || !self.shown.is_empty())
    }

    /// Releases the gallery's picture loader (its textures and 3 worker threads) and cached face textures while unseen
    /// or backgrounded; on-disk QOI thumbnails reload seamlessly when the user returns.
    pub fn let_go_of_unseen_cache(&mut self) -> bool {
        if !self.has_unseen_cache() {
            return false;
        }
        let mut shed = self.pictures.take().is_some();
        shed |= self.live.take().is_some();
        if !self.kept_faces.is_empty() {
            self.kept_faces.clear();
            shed = true;
        }
        // The list as the filter shows it: a second copy of the library's, made again in the page's first frame back.
        shed |= !self.shown.is_empty();
        self.shown = Vec::new();
        self.shown_key = None;
        self.cards.clear();
        self.cards.shrink_to_fit();
        self.instance_buttons.clear();
        self.instance_buttons.shrink_to_fit();
        shed
    }

    /// How the live cards go (screenshots).
    pub fn live_cards(&self) -> live::Going {
        self.live.as_ref().map(live::Live::state).unwrap_or_default()
    }

    /// Where each live card is, where its camera is turned to and how far it may (screenshots).
    pub fn live_poses(&self) -> Vec<(String, egui::Rect, [f32; 2], [f32; 4])> {
        self.live.as_ref().map(live::Live::poses).unwrap_or_default()
    }

    fn busy_now(&self) -> bool {
        self.requests.busy()
            || self.hash_job.running()
            || self.local_job.running()
            || self.feed_job.running()
            || self.pictures.as_ref().is_some_and(|p| p.loading())
            || self.dialog.as_ref().is_some_and(Dialog::loading)
            || self.community.busy()
            || self.assets.busy()
            || self.download_job.running()
            || self.delete_job.running()
    }

    /// Screenshots: the member's assets from the fixture (`gallery-assets…`), My assets chosen unless the name ends in
    /// `-all`.
    pub fn stage_assets(&mut self, name: &str, sessions_dir: &std::path::Path) {
        self.assets.stage(sessions_dir);
        if !name.ends_with("-all") {
            self.filter = Filter::Assets;
        }
        self.shown_key = None;
    }

    /// Screenshots: the open asset picture window (the community picture window), the `n`th asset picture's.
    pub fn open_asset(&mut self, ctx: &egui::Context, n: usize) {
        let keys: Vec<String> = self.shown.iter().filter(|e| assets::owns(&e.key)).map(|e| e.key.clone()).collect();
        let Some(key) = keys.get(n).cloned() else { return };
        let origin = self.cards.get(&key).copied().unwrap_or(Rect::from_min_size(pos2(300.0, 300.0), vec2(320.0, 180.0)));
        if let Some((list, about, index, stand_ins)) = self.assets.window(&keys, &key, false) {
            self.community.open_pictures(ctx, list, about, index, origin, stand_ins);
        }
    }

    /// Screenshots: the middle of the `n`th card, where a pointer would press it.
    pub fn stage_card_centre(&self, n: usize) -> Option<egui::Pos2> {
        self.shown.get(n).and_then(|e| self.cards.get(&e.key)).map(|r| r.center())
    }

    /// Screenshots: a card's menu opened as a right press on the `n`th card would (at its middle).
    pub fn stage_menu(&mut self, ctx: &egui::Context, n: usize) {
        if let Some(e) = self.shown.get(n) {
            let id = Id::unique(("gallery-card", &e.key));
            let at = self.cards.get(&e.key).map_or(pos2(400.0, 400.0), |r| r.center());
            // As `popup::context_menu` keeps an open menu: its point and its open flag.
            let menu = id.with(("context-menu", "card-menu"));
            ctx.data_mut(|d| {
                d.insert_temp(menu.with("at"), at);
                d.insert_temp(menu.with("popup-open"), true);
            });
        }
    }

    /// Screenshots: the first 3D capture's menu.
    pub fn stage_capture_menu(&mut self, ctx: &egui::Context) {
        if let Some(n) = self.shown.iter().position(|e| matches!(e.local, Some(controller::Local::Session(_)))) {
            self.stage_menu(ctx, n);
        }
    }

    /// Screenshots: what Delete asks about the first upload that is only on Orbiters.
    pub fn stage_delete_online(&mut self) {
        if let Some(e) = self.shown.iter().find(|e| e.local.is_none() && actions::uploaded(e)) {
            self.delete_confirm = Some(PendingDelete { items: Vec::new(), name: e.world_name.clone(), online: vec![e.clone()], also: true, cancel_rect: None, confirm_rect: None });
        }
    }

    /// Screenshots: what Delete asks about the first `n` pictures, or the first 3D capture (nothing is ever pressed there).
    pub fn stage_delete(&mut self, n: usize, capture: bool) {
        let mut these = self.shown.iter().filter(|e| matches!((&e.local, capture), (Some(controller::Local::Session(_)), true) | (Some(controller::Local::Picture(_)), false))).peekable();
        let world = these.peek().map(|e| e.world_name.clone()).unwrap_or_default();
        let items: Vec<_> = these.take(n).filter_map(|e| Some((e.local.clone()?, Vec::new()))).collect();
        let Some((first, _)) = items.first() else { return };
        let online = self.shown.iter().filter(|e| capture && actions::uploaded(e)).take(1).cloned().collect();
        let name = if capture { world } else { first.path().file_stem().unwrap_or_default().to_string_lossy().into_owned() };
        self.delete_confirm = Some(PendingDelete { items, name, online, also: false, cancel_rect: None, confirm_rect: None });
    }

    /// Screenshots: the first `n` cards lifted, the drag waiting for `waiting` of them from Orbiters.
    pub fn stage_wait(&mut self, n: usize, waiting: usize) {
        let keys: Vec<String> = self.shown.iter().take(n).map(|e| e.key.clone()).collect();
        self.select.stage_wait(keys, waiting);
    }

    /// Screenshots: the communities' galleries from the fixture (`gallery-community…`), Communities chosen unless the
    /// name ends in `-all`.
    pub fn stage_community(&mut self, name: &str, sessions_dir: &std::path::Path) {
        self.community.stage(name, sessions_dir);
        if !name.ends_with("-all") {
            self.filter = Filter::Communities;
        }
        self.shown_key = None;
    }

    pub fn community_mut(&mut self) -> &mut super::community::State {
        &mut self.community
    }

    /// Screenshots: the first event gallery's event, opened as if its heading was pressed, from where the list has that
    /// heading, in view or not (only those in view are drawn).
    pub fn open_community_event(&mut self, ctx: &egui::Context) {
        let heading = self.community.event_gallery().and_then(|gallery| {
            let places = self.places.as_ref()?;
            let group = places.groups.iter().find(|g| self.shown.get(g.entries.start).is_some_and(|e| super::community::gallery_id(e) == Some(gallery)))?;
            Some(group.heading(places.key.width).translate(self.list_base.to_vec2()))
        });
        self.community.open_event(ctx, heading);
    }

    /// The entries the page shows (screenshots open their windows).
    pub fn shown(&self) -> &[Entry] {
        &self.shown
    }
    /// The fixture's local items: two of this computer's captures, as if taken in the feed's first instance.
    fn stage_locals(&mut self) {
        if self.feed.items.is_empty() {
            return;
        }
        // The made-up ones of an earlier staging are not this computer's: kept among the two, they would come twice.
        self.locals.retain(|e| !self.fixture_extra.iter().any(|x| x.key == e.key));
        self.locals.truncate(if self.fixture_only_extra { 0 } else { 2 });
        for (n, e) in self.locals.iter_mut().enumerate() {
            e.world_id = self.feed.items[0].world.id.clone();
            e.world_name = self.feed.items[0].world.name.clone();
            e.instance = self.feed.items[0].instance_id.clone();
            e.taken = controller::unix("2026-10-28T21:30:00Z") - n as u64 * 300;
        }
        self.locals.extend(self.fixture_extra.iter().cloned());
        self.shown_key = None;
    }

    /// Screenshots: the pictures of made-up other devices (stream P), their thumbnails in `thumbs`.
    pub fn stage_devices(&mut self, tiles: Vec<crate::device_pictures::TileOut>, view: crate::devices::PicturesView, thumbs: std::collections::HashSet<String>) {
        self.devices.stage(tiles, view, thumbs);
        self.shown_key = None;
    }

    /// Screenshots: made-up local pictures beside this computer's (written by the screenshot code), as if taken in the
    /// feed's first instance.
    pub fn stage_extra(&mut self, mut entries: Vec<Entry>) {
        if let Some(first) = self.feed.items.first() {
            for e in &mut entries {
                e.world_id = first.world.id.clone();
                e.world_name = first.world.name.clone();
                e.instance = first.instance_id.clone();
            }
        }
        self.fixture_extra = entries;
        self.fixture_locals = true;
        self.stage_locals();
    }

    /// Screenshots: the made-up pictures alone (none of this computer's beside them).
    pub fn stage_made_up_only(&mut self) {
        self.fixture_only_extra = true;
        self.stage_locals();
    }

    /// Screenshots: as if this was typed in the search field.
    pub fn stage_query(&mut self, query: &str) {
        self.query = query.into();
        self.shown_key = None;
    }

    /// Screenshots: the groups laid out so.
    pub fn stage_layout(&mut self, layout: GalleryLayout) {
        self.layout = layout;
    }

    /// Screenshots: the cards at this size (the slider's value).
    pub fn stage_card_size(&mut self, size: f32) {
        self.card_size = Some(arrangement::size_of(size));
    }

    /// Screenshots: in the open window, a multi-layer picture's layer chosen (None: the picture), then these layers'
    /// eyes pressed.
    pub fn stage_layer(&mut self, choice: Option<usize>, eyes: &[usize]) {
        if let Some(d) = self.dialog.as_mut() {
            d.choose_layer(choice);
            for i in eyes {
                d.layers.toggle(*i);
            }
        }
    }

    pub fn stage(&mut self, ctx: &egui::Context, name: &str) {
        self.requests.stage(name);
        self.shown_key = None;
        self.fixture = true;
        self.feed_job = Job::default();
        self.feed = serde_json::from_str(include_str!("../../../../orbiters-core/tests/fixtures/captures.json")).unwrap();
        self.fixture_locals = name.starts_with("gallery-");
        if self.fixture_locals {
            self.stage_locals();
        }
        self.fixture_server_only = name == "gallery-server-only" || name == "gallery-unlisted-world";
        if self.fixture_server_only {
            self.feed.items = server_only_feed(&self.feed.items[0]);
        }
        // Mac round 2: a world Orbiters does not list comes named by its id (as production sent it): its group is not.
        if name == "gallery-unlisted-world" {
            for item in self.feed.items.iter_mut().filter(|i| i.world.id.starts_with("wrld_0a9d")) {
                item.world.name = item.world.id.clone();
            }
        }
        if name == "gallery-public" {
            self.feed.items[0].public = true;
        }
        if name.starts_with("gallery-instance") {
            // Opened on the first group's button once it is drawn.
            self.stage_instance = true;
            self.instance_alive = match name {
                "gallery-instance-live" => Some(true),
                "gallery-instance-closed" => Some(false),
                _ => None,
            };
            self.instance_error = (name == "gallery-instance-error").then(|| "VRChat is busy. Please try again shortly.".into());
        }
        if name == "gallery-empty" {
            self.query = "No matching world".into();
        }
        if name == "gallery-mine" {
            self.filter = Filter::Mine;
        }
        if name.starts_with("gallery-3d") {
            self.filter = Filter::Captures;
            if name == "gallery-3d-empty" {
                self.feed.items.retain(|i| i.kind == orbiters_core::shares::Kind::Picture);
                self.locals.clear();
            }
        }
        if name == "gallery-shared" || name == "gallery-delivery-unlinked" {
            self.filter = Filter::Shared;
        }
        if name == "gallery-delivery-unlinked" {
            // Nothing can be shared with an account no VRChat account is linked to.
            self.feed.items.retain(|i| i.mine);
        }
        if name == "gallery-search" {
            self.query = "Midnight".into();
        }
        if [
            "gallery-owner",
            "gallery-public",
            "gallery-grantee",
            "gallery-friends",
            "gallery-friends-error",
            "gallery-friends-search",
            "gallery-friends-there",
            "gallery-explicit",
            "gallery-error",
            "gallery-picture",
            "gallery-progress",
            "gallery-request",
            "gallery-done",
            "gallery-copy-link",
            "gallery-copy-link-offer",
            "gallery-edited",
            "gallery-updating",
            "gallery-update-replacing",
            "gallery-updated",
            "gallery-update-failed",
            "gallery-reconstructed",
            "gallery-again-shared",
            "gallery-delivery",
        ]
        .contains(&name)
            || name.starts_with("gallery-download-")
        {
            let mut item = self.feed.items[usize::from(matches!(name, "gallery-grantee" | "gallery-picture" | "gallery-request"))].clone();
            if name == "gallery-delivery" {
                // One friend at each step of a share (invented names).
                let grant = |id: u64, name: &str, delivered: bool, seen: bool| orbiters_core::shares::Grant {
                    id,
                    vrchat_user_id: format!("usr_00000000-0000-4000-8000-00000000000{id}"),
                    display_name: Some(name.into()),
                    granted_by: 57,
                    created_at: "2026-11-28T21:05:00Z".into(),
                    delivered_at: Some(delivered.then(|| "2026-11-28T21:05:40Z".into())),
                    seen_at: Some(seen.then(|| "2026-11-28T21:09:00Z".into())),
                    ..Default::default()
                };
                item.grants = vec![grant(1, "Robin", true, true), grant(2, "Kim", true, false), grant(3, "Sam", false, false), grant(4, "Lee", false, false)]; // i18n: not shown (invented names of a screenshot fixture)
            }
            if name == "gallery-download-tall" {
                item.picture = Some(orbiters_core::shares::Picture { width: 900, height: 1600, ..item.picture.unwrap_or_default() });
            }
            let mut entry = controller::remote_entry(item);
            if let Some(p) = self.locals.iter().find(|e| e.picture.is_some()).and_then(|e| e.picture.clone()) {
                entry.picture = Some(p);
            }
            let mut d = Dialog::new(ctx, entry, false);
            d.fixture(match name {
                "gallery-request" => "friends",
                "gallery-copy-link-offer" | "gallery-delivery" => "owner",
                _ => name.trim_start_matches("gallery-"),
            });
            self.dialog = Some(d);
        }
    }

    /// The viewer of a video of this page, as every way to it opens it (its card, its menu, N4N0's ask, the copy just saved, a neighbour).
    fn open_video(&self, ctx: &egui::Context, entry: Entry, edit_open: bool) -> super::video_viewer::VideoViewer {
        let name = self.devices.video_name(&entry.key);
        let mut viewer = if self.silent_videos {
            super::video_viewer::VideoViewer::open_silent(ctx, entry, edit_open)
        } else {
            super::video_viewer::VideoViewer::open(ctx, entry, edit_open)
        };
        if let Some(name) = name {
            viewer.device_title(name);
        }
        viewer
    }

    /// Screenshots of real videos: they play without sound from now on (the real player, no output device).
    pub fn stage_silent_videos(&mut self) {
        self.silent_videos = true;
    }

    /// Opens the window of the `n`th card as if it was clicked (screenshots).
    pub fn open_card(&mut self, ctx: &egui::Context, n: usize) {
        let Some(e) = self.shown.get(n).cloned() else { return };
        let origin = self.cards.get(&e.key).copied().unwrap_or(Rect::from_min_size(pos2(264.0, 260.0), vec2(317.0, 178.0)));
        if e.is_video() {
            self.dialog = None;
            let viewer = if self.fixture {
                let name = self.devices.video_name(&e.key);
                let mut viewer = super::video_viewer::VideoViewer::staged(ctx, e, false, orbiters_core::video::FramingGuide::None);
                if let Some(name) = name {
                    viewer.device_title(name);
                }
                viewer
            } else {
                self.open_video(ctx, e, false)
            };
            self.video_viewer = Some(viewer.from(origin, picture_radius(self.layout)));
            self.from_card = true;
            return;
        }
        self.dialog = Some(Dialog::new(ctx, e, false).from(origin, picture_radius(self.layout)));
        self.from_card = true;
    }

    /// Opens a staged in-app video viewer over Photos & captures (screenshots).
    pub fn stage_video_viewer(&mut self, ctx: &egui::Context, edit_open: bool, guide: orbiters_core::video::FramingGuide) {
        self.fixture = true;
        self.dialog = None;
        let entry = Entry {
            key: "fixture-video.mp4".into(),
            world_id: "wrld_00000000-0000-4000-8000-000000000001".into(),
            world_name: "Twilight Observatory".into(), // i18n: not shown (invented world name of a screenshot fixture)
            taken: 1_765_300_000,
            instance: Some("12345".into()),
            source_key: None,
            people: vec!["Robin".into(), "Kim".into(), "Sam".into()], // i18n: not shown (invented names of a screenshot fixture)
            local: Some(controller::Local::Video {
                path: std::path::PathBuf::from("2026-12-09 Twilight Observatory.mp4"),
                duration_s: 24.0,
                notes: "Sunset view from the balcony".into(), // i18n: not shown (sample note in a screenshot fixture)
                favorite: true,
            }),
            remote: None,
            content: Default::default(),
            ready: true,
            no_keyframes: false,
            picture_mode: None,
            no_depth: false,
            trimmed: false,
            result: None,
            improved: false,
            picture: None,
            size: Some([1920, 1080]),
            layers: Vec::new(),
            edits: None,
            uploaded_edits: None,
        };
        self.video_viewer = Some(super::video_viewer::VideoViewer::staged(ctx, entry, edit_open, guide));
        self.from_card = false;
    }

    /// Where the card with this key was drawn last (screenshots click it).
    pub fn card_at(&self, key: &str) -> Option<Rect> {
        self.cards.get(key).copied()
    }

    /// Opens the window of the card with this key, as if it was clicked (screenshots).
    pub fn open_key(&mut self, ctx: &egui::Context, key: &str) {
        if let Some(n) = self.shown.iter().position(|e| e.key == key) {
            self.open_card(ctx, n);
        }
    }

    /// Opens the window of the member's `item` on Orbiters, from wherever it was shown: this computer's own copy of it when it has one.
    pub fn open_item(&mut self, ctx: &egui::Context, item: orbiters_core::shares::Item) {
        let here = self.shown.iter().chain(&self.locals).find(|e| e.remote.as_ref().is_some_and(|r| r.key() == item.key())).cloned();
        self.video_viewer = None;
        self.dialog = Some(Dialog::new(ctx, here.unwrap_or_else(|| controller::remote_entry(item)), false));
        self.from_card = false;
    }

    /// A capture the capture element asked to open that is not among the cards: the page around opens its detail.
    pub fn take_review(&mut self) -> Option<std::path::PathBuf> {
        self.review_elsewhere.take()
    }

    /// What a card of N4N0's answers asked of the picture at `path`: done once this computer's list has it (the same window,
    /// Share to … and Copy as its card's own), or said to be gone.
    pub fn ask_picture(&mut self, path: &std::path::Path, ask: PictureAsk, now: f64) {
        self.n4n0_asked = Some((path.to_string_lossy().into_owned(), ask, now));
    }

    /// Scrolls Photos & captures directly to the video at `path` and highlights its card.
    /// Works both when switching from another tab and when already on Photos & captures.
    pub fn focus_video(&mut self, path: &std::path::Path, now: f64) {
        self.dialog = None;
        self.video_viewer = None;
        self.instance = None;
        self.delete_confirm = None;
        if !matches!(self.filter, Filter::All | Filter::Mine) {
            self.filter = Filter::All;
        }
        if !self.query.is_empty() {
            self.query.clear();
        }
        self.scroll_anchor = None;
        if !self.fixture {
            self.local_dirty = true;
        }
        self.shown_key = None;
        self.focus_video = Some(FocusVideo {
            key: path.to_string_lossy().into_owned(),
            since: now,
            scroll_pending: true,
            lit_since: None,
            #[cfg(test)]
            scrolled_count: 0,
        });
    }

    /// Stages a highlighted video card for deterministic screenshots.
    pub fn stage_focus_video(&mut self, path: &std::path::Path, now: f64) {
        self.focus_video(path, now);
        if let Some(f) = self.focus_video.as_mut() {
            f.lit_since = Some(now - 0.15);
        }
    }

    /// Key of the currently focused/highlighted video card, if any.
    #[cfg(test)]
    pub fn focused_video_key(&self) -> Option<&str> {
        self.focus_video.as_ref().map(|f| f.key.as_str())
    }

    #[cfg(test)]
    pub fn focus_video_scrolled(&self) -> usize {
        self.focus_video.as_ref().map_or(0, |f| f.scrolled_count)
    }

    /// Opens `entry`'s window on its friends to choose ("Share to …" beside VRChat's camera, REQUEST13).
    pub fn open_share_to(&mut self, ctx: &egui::Context, entry: Entry) {
        self.dialog = Some(Dialog::new(ctx, entry, true));
        self.from_card = false;
    }

    /// Starts closing the open window (screenshots).
    pub fn close_window(&mut self) {
        if let Some(d) = self.dialog.as_mut() {
            d.close();
        }
    }

    /// Goes to the next (1) or previous (-1) item in the open window (screenshots).
    pub fn step_window(&mut self, step: i64) {
        if let Some(d) = self.dialog.as_mut() {
            d.step = Some(step);
        }
    }

    /// The first `n` cards selected (screenshots).
    pub fn stage_select(&mut self, n: usize) {
        let keys: Vec<String> = self.shown.iter().take(n).map(|e| e.key.clone()).collect();
        self.select.stage(keys);
    }

    /// The selection lifted as a drag out of the window starts, and its drag image written to `image` (screenshots).
    pub fn stage_lift(&mut self, image: Option<&std::path::Path>) {
        let carried: Vec<Entry> = self.shown.iter().filter(|e| self.select.has(&e.key)).cloned().collect();
        self.select.stage_carry(&carried, image);
    }

    /// The open window's picture lifted by a drag out of it, as if Windows had it (or still `waiting` for it from
    /// Orbiters, the bar saying so over the window) (screenshots).
    pub fn stage_window_lift(&mut self, waiting: bool) {
        let shown = match self.dialog.as_ref() {
            Some(d) => Some(d.entry.clone()),
            None => self.community.window_key().and_then(|k| self.shown.iter().find(|e| e.key == k).cloned()),
        };
        if let Some(e) = shown {
            self.select.stage_window_carry(&e, waiting);
        }
    }

    /// What the last drag copied, said by the bar (screenshots).
    pub fn stage_copied(&mut self, ctx: &egui::Context, text: &str) {
        self.select.stage_said(ctx, text);
    }

    /// Screenshots: a picture of Orbiters being saved, this far, or why it was not.
    pub fn stage_saving(&mut self, ctx: &egui::Context, how: anyhow::Result<orbiters_core::transfer::Reading>) {
        let entry = self.shown.first().cloned();
        match how {
            Ok(r) => self.select.stage_going(r),
            Err(e) => self.select.not_saved(ctx, &e, entry),
        }
    }

    /// Screenshots: the open window's Copy just pressed, the bar saying so over it (the clipboard is not written).
    pub fn stage_window_copied(&mut self, ctx: &egui::Context) {
        let what = self.dialog.as_ref().map(|d| if d.entry.is_picture() { tr_n("a picture", "{count} pictures", 1) } else { tr_n("a 3D capture", "{count} 3D captures", 1) });
        if let Some(what) = what {
            self.select.stage_said_from_window(ctx, &tr!("Copied {what} to the clipboard", what = what));
        }
    }

    /// Screenshots: the open window's picture menu, as a right press on its picture opens it.
    pub fn stage_window_menu(&mut self, ctx: &egui::Context) {
        if let Some(d) = self.dialog.as_ref() {
            d.stage_picture_menu(ctx);
        }
    }

    /// Copy public link was just pressed in the open window (screenshots).
    pub fn stage_copied_link(&mut self, ctx: &egui::Context) {
        if let Some(d) = self.dialog.as_mut() {
            d.stage_copied(ctx);
        }
    }

    /// Opens the requests window out of its button (screenshots).
    pub fn open_requests(&mut self) {
        self.requests.open = true;
    }

    /// Provides deterministic world and profile textures for the Instance popover (screenshots).
    pub fn stage_instance_pictures(&mut self, world: TextureHandle, people: Vec<(String, TextureHandle)>) {
        self.instance_fixture_world = Some(world);
        self.instance_fixture_people = people.into_iter().collect();
    }

    /// Closes the instance popover back into its button (screenshots).
    pub fn close_instance(&mut self) {
        self.stage_instance = false;
        if let Some(i) = self.instance.as_mut() {
            i.closing = true;
        }
    }

    /// Closes the requests window back into its button (screenshots).
    pub fn close_requests(&mut self) {
        self.requests.open = false;
    }

    /// The account changed (another name, another environment, a sign-in refused): nothing of the old one stays on
    /// screen or arrives later. Its feed and what is on its way, the remote side of this computer's entries, the open
    /// picture and its editor, the decoded pictures, the communities' and the assets' lists and their windows, the
    /// selection. An editor of a picture of this computer stays (it holds the person's own work, nothing of the account).
    fn forget_account(&mut self) {
        self.feed_job = Job::default();
        self.hash_job = Job::default();
        self.feed = Feed::default();
        self.asked = None;
        self.inbox_latest = None;
        self.refreshing = None;
        self.refresh_retry_at = 0.0;
        self.fresh = None;
        self.shown_key = None;
        for entry in &mut self.locals {
            entry.remote = None;
        }
        self.dialog = None;
        if self.editor.as_ref().is_some_and(|e| e.is_remote()) {
            self.editor = None;
        }
        self.pictures = None;
        self.hash_asked.clear();
        self.community.forget_account();
        self.assets.forget_account();
        self.select.forget_account();
        self.instance = None;
        self.devices.clear();
    }

    fn observe_context(&mut self, key: (u64, u64, std::path::PathBuf, bool, String, u64)) {
        if self.key.as_ref().is_none_or(|k| k.1 != key.1 || k.3 != key.3 || k.4 != key.4) {
            self.asked = None;
        }
        self.local_dirty = false;
        self.key = Some(key);
    }

    /// The feed's next page (`more`) or its first, with the item `announced` as shared with the member read on its own (the
    /// first page may not hold it: Orbiters lists by when a picture was taken, not by when it was shared).
    fn fetch(&mut self, ctx: &egui::Context, server: Server, more: bool, announced: Option<(orbiters_core::shares::Kind, u64)>) {
        if more {
            self.refreshing = None;
            self.fresh = None;
        }
        let announced = announced.filter(|_| !more && self.filter != Filter::Mine);
        let q = Query {
            filter: self.filter.value().into(),
            q: self.sent_query(),
            cursor: if more { self.feed.next.clone() } else { None },
            limit: 24,
            kind: self.filter.kind(),
            ..Default::default()
        };
        self.error = None;
        #[cfg(test)]
        FEED_ASKED.with(|a| a.borrow_mut().push(q.clone()));
        let owner = self.account.owner().cloned().unwrap_or_default();
        let member = crate::member::reading(server);
        self.feed_job = super::job_for(ctx, &owner, move || {
            let (api, token) = member.ok_or_else(|| orbiters_core::app_log::fault("not signed in", None, tr("Sign in to Orbiters in Settings first.")))?.api(); // i18n: not shown (the log)
            let page = api.captures(&token, &q)?;
            let item = match announced {
                None => Announced::None,
                Some((kind, id)) => match api.capture_item(&token, kind, id) {
                    Ok(item) if !item.mine => Announced::Found(item),
                    Ok(_) => Announced::Gone,
                    Err(e) if gone(&e) => Announced::Gone,
                    Err(_) => Announced::Failed,
                },
            };
            Ok((page, item))
        });
    }
}

/// Keeps this computer's pictures and captures as the list shows them: made again, on a worker, when what they are made
/// from changed (the folders' watch says so: pictures found, a capture's folder, the visits, the upload records), when
/// the app says its library did, on a visit, another account or environment, or a copy the editor saved; and taken in
/// when they land. What the person does on the page (a selection, a search, where the list is scrolled) is not
/// touched.
fn follow_locals(state: &mut State, ui: &Ui, cx: &Cx, server: Server) {
    let ctx = ui.ctx();
    if !state.fixture {
        let (listing_changed, _images_changed) = state.folders.tick(ui, cx);
        if listing_changed {
            state.local_dirty = true;
        }
        // Progressive discoveries keep existing decoded pictures visible.
    }
    let development = cx.snap.settings.development;
    let seen = state.account.see(&cx.snap.account, development);
    // Another account (or environment, or a sign-in refused): everything of the old one goes NOW, whatever the scan of
    // this computer's folders is doing (it went only once that scan ended, and an open remote picture, its editor or a
    // community's window stayed meanwhile).
    if seen.changed {
        state.forget_account();
    }
    // A list made for another owner (asked before the change, landing after it) is dropped and made again: its remote
    // side, its sharing and associations are the old account's (night4, verify2).
    let landed = state.local_job.take().map(|r| r.take_for(state.account.owner()));
    if let Some(None) = landed {
        state.local_dirty = true;
    }
    if let Some(Some((made, revision, entries))) = landed {
        state.locals = entries;
        state.listed = Some((made, revision));
        state.shown_key = None;
        // Screenshots: this computer's items, as the fixture has them, whenever they land.
        if state.fixture_locals {
            state.stage_locals();
        }
    }
    // What the list is made from changed outside the app since the list was made (a capture's folder, the visits, an
    // upload record): made again. Not while one is being made: what it was made from is known when it lands.
    if !state.local_job.running() && list_is_stale(state.folders.local_seen(), state.listed) {
        state.local_dirty = true;
    }
    let (account, answered) = (seen.owner.account.clone(), seen.answered);
    // The editor's saves too: a copy saved beside its original shows at once.
    let key = (
        cx.ctl.library_version(),
        cx.visit,
        cx.snap.settings.sessions_dir.clone(),
        development,
        // Who the account is, not how its check goes: offline, the check comes and goes every minute.
        account,
        crate::pages::editor::saved(),
    );
    if answered {
        // Orbiters answers again (it could not be reached, a sign-in was renewed): the feed is asked again; nothing
        // that shows is put away.
        state.asked = None;
    }
    if (state.local_dirty || state.key.as_ref() != Some(&key)) && !state.local_job.running() {
        let changed_account = state.key.as_ref().is_some_and(|k| k.3 != key.3 || k.4 != key.4);
        state.observe_context(key);
        let dir = cx.snap.settings.sessions_dir.clone();
        let folders = cx.snap.settings.picture_folders.clone();
        let videos_dir = cx.snap.settings.video.dir.clone();
        #[cfg(not(test))]
        let sources: Option<(std::path::PathBuf, Option<std::path::PathBuf>)> = None;
        #[cfg(test)]
        let sources = state.sources.clone();
        let owner = seen.owner.clone();
        state.local_job = super::job_for(ctx, &owner, move || {
            // The revision first, then the list: a change in between is in the list or not, and a later look, which
            // sees it, differs from this revision either way.
            let made = std::time::Instant::now();
            let mut revision = controller::LocalRevision::default();
            match sources {
                Some((history, records)) => {
                    let revision = revision.look_at(&dir, &history, records.as_deref());
                    (made, revision, controller::local_entries_at(&dir, Default::default(), &history, records.as_deref()))
                }
                None => {
                    let base = revision.look(&dir, server);
                    let rev = if orbiters_video::can_play() {
                        base ^ crate::controller::video_rec::folder_revision(&videos_dir).rotate_left(13)
                    } else {
                        base
                    };
                    (made, rev, controller::local_entries_with_folders_and_videos(&dir, server, &folders, &videos_dir))
                }
            }
        });
        if changed_account {
            // (Everything of the old account went when it changed: `forget_account`. The list is made again here.)
            state.shown_key = None;
        }
    }
}

/// Whether what [`prepare`] asked for is in: the list the page's first frame shows (`App::ready_first_page`).
pub fn prepared(state: &State) -> bool {
    state.listed.is_some()
}

/// What the page shows on its first frame, read before it (`App::prepare`).
pub fn prepare(ui: &Ui, cx: &Cx, state: &mut State) {
    let server = if cx.snap.settings.development { Server::Development } else { Server::Production };
    follow_locals(state, ui, cx, server);
    follow_lists(state, ui.ctx(), cx, server);
}

/// Keeps what Orbiters lists as the page shows it: the communities' galleries and the member's assets, and the feed,
/// asked again when what is asked for changed.
fn follow_lists(state: &mut State, ctx: &egui::Context, cx: &Cx, server: Server) {
    // Screenshots read Orbiters' galleries and assets only from their fixtures (staged on their own).
    if state.community.poll(ctx, cx, state.filter.communities() && !state.fixture) {
        state.shown_key = None;
    }
    if state.assets.poll(ctx, cx, state.filter.assets() && !state.fixture) {
        state.shown_key = None;
    }
    // The other devices' pictures can show, may show (the switch is on, their view not there yet), or showed in this session:
    // what is typed stays on this computer (review B01: fail closed, and sticky).
    if cx.snap.devices.pictures.is_some() {
        state.devices_seen = true;
    }
    state.local_search = state.devices_seen || cx.snap.devices.pictures.is_some() || (cx.snap.devices.offered == Some(true) && cx.snap.settings.devices.sync);
    if state.fixture || !state.filter.own() || anim::time(ctx) - state.query_changed <= 0.3 {
        return;
    }
    let query = state.sent_query();
    let (latest, announced) = (cx.snap.shared_inbox.latest, cx.snap.shared_inbox.latest_item);
    if state.asked.as_ref().is_none_or(|(filter, asked)| *filter != state.filter || *asked != query) {
        state.asked = Some((state.filter, query.clone()));
        state.feed = Feed::default();
        state.shown_key = None;
        state.refreshing = None;
        state.inbox_latest = None;
        state.fresh = Some(latest);
        state.fetch(ctx, server, false, announced);
    } else if state.filter != Filter::Mine
        && state.inbox_latest != Some(latest)
        && !state.feed_job.running()
        && anim::time(ctx) >= state.refresh_retry_at
    {
        // Something was shared with the member, or taken back, since (controller/shared_inbox.rs): the first page and the
        // announced item are read again and join what shows ([`Feed::refresh`]); nothing is put away meanwhile, and where
        // the list is scrolled stays (its anchor). The grant counts as shown once that read landed.
        state.refreshing = Some(latest);
        state.fetch(ctx, server, false, announced);
    }
}

/// Whether the list is out of date: the watch saw (`looked`: when its look began, and the revision it saw) another
/// revision than the one the list was made from (`listed`: when that was taken, and what it was), in a look begun after
/// that one was taken. A look begun before says nothing: the list is the newer of the two, and the next look tells.
/// With no look yet, or no list, there is nothing to compare.
fn list_is_stale(looked: Option<(std::time::Instant, u64)>, listed: Option<(std::time::Instant, u64)>) -> bool {
    matches!((looked, listed), (Some((looked, seen)), Some((made, from))) if looked > made && seen != from)
}

/// Whether the row under the heading goes on two rows (the filters above; the layout picker, Requests and the search
/// under them): under 920 points of head, or when the last filter's words would reach the picker. Only something
/// really overlapping stacks it: the filters' track's own end (4 points of its edge and 14 of the last segment's
/// padding) may touch the picker, as English did at ~1225 wide for months (night3, verifier point 7: that size had
/// moved to two rows and its first picture 48 points down).
fn row_stacks(head_w: f32, filters_w: f32, requests_w: f32) -> bool {
    let last_words_end = filters_w - (4.0 + 14.0);
    head_w < 920.0 || head_w < last_words_end + arrangement::PICKER_W + 8.0 + arrangement::SIZER_W + 12.0 + requests_w + 12.0 + 260.0
}

/// The filters over the gallery.
/// `unseen`: what was shared with the member and not opened yet, counted on Shared with me.
fn filter_options(unseen: Option<&str>) -> [SegOption<'_, Filter>; 6] {
    let shared = SegOption::new(Filter::Shared, tr("Shared with me"));
    let shared = match unseen {
        Some(count) => shared.badge(count).hint(tr("Shared with you and not opened yet")),
        None => shared,
    };
    [
        SegOption::new(Filter::All, tr("All")),
        SegOption::new(Filter::Mine, tr("Mine")),
        SegOption::new(Filter::Captures, tr_ctx("gallery filter", "3D")).hint(tr("Only 3D captures, without the pictures")),
        shared,
        SegOption::new(Filter::Communities, tr("Communities")).hint(tr("Pictures of your communities' galleries and their events")),
        SegOption::new(Filter::Assets, tr("My assets")).hint(tr("Pictures of the avatars and other assets you made or own on Orbiters")),
    ]
}

/// The item announced as shared with the member, as its own read went (the first page may not hold it: Orbiters lists by
/// when a picture was taken, not by when it was shared).
#[derive(Debug)]
pub(super) enum Announced {
    /// None announced.
    None,
    Found(orbiters_core::shares::Item),
    /// Taken back, or not this member's to see, for good (403, 404, 410): nothing to wait for.
    Gone,
    /// Not read this time (a timeout, a server error): the grant stays to be shown, and is read again.
    Failed,
}

/// The shared items' reads again in the background, failing for a while ([`crate::controller::streak::Quiet::warns`]).
static SHARED_READ_AGAIN: crate::controller::streak::Quiet = crate::controller::streak::Quiet::new("the shared items could not be read again"); // i18n: not shown (the log)

/// Whether `e` is Orbiters saying the item is not there for this member, for good.
fn gone(e: &anyhow::Error) -> bool {
    e.downcast_ref::<orbiters_core::account::ApiError>().is_some_and(|a| matches!(a.status, 403 | 404 | 410))
}

/// A page of the feed landed (`now`: `anim::time`): the first page read again joins what shows, a first page asked afresh
/// is the list, any other page is appended. The newest grant they were read for counts as shown only once its announced
/// item is in the list (or gone for good); else, and when the read failed, it is read again after [`REFRESH_RETRY`].
fn land_feed(state: &mut State, r: Result<(Feed, Announced), anyhow::Error>, now: f64) {
    match r {
        Ok((page, announced)) => {
            SHARED_READ_AGAIN.answered();
            let failed = matches!(announced, Announced::Failed);
            let item = match announced {
                Announced::Found(item) => Some(item),
                _ => None,
            };
            let read_for = match state.refreshing.take() {
                Some(latest) => {
                    state.feed.refresh(page, item);
                    Some(latest)
                }
                None => {
                    state.feed.append(page);
                    if let Some(item) = item {
                        state.feed.include(item);
                    }
                    state.fresh.take()
                }
            };
            if let Some(latest) = read_for {
                if failed {
                    state.refresh_retry_at = now + REFRESH_RETRY;
                } else {
                    state.inbox_latest = Some(latest);
                }
            }
            state.shown_key = None;
        }
        // A page read again in the background that fails changes nothing that shows; it is tried again in a while.
        Err(e) if state.refreshing.take().is_some() => {
            state.refresh_retry_at = now + REFRESH_RETRY;
            // Signed out of Orbiters meanwhile, offline, a timeout, Orbiters restarting: a state, read again later
            // (production 12-12..12-13: "not signed in" 19 times as warnings). A warning once that lasted, or for anything else.
            let signed_out = orbiters_core::app_log::fault_of(&e).is_some_and(|f| f.what == "not signed in"); // i18n: not shown (a log's fault)
            if !signed_out && SHARED_READ_AGAIN.warns(&e) {
                log_warn!("the shared items could not be read again: {e:#}", e = e); // i18n: not shown (a log's line)
            } else {
                log_info!("the shared items could not be read again: {e:#}", e = e); // i18n: not shown (a log's line)
            }
        }
        Err(e) => {
            // (Shown, with Try again; the background read again waits its pause meanwhile.)
            state.fresh = None;
            state.refresh_retry_at = now + REFRESH_RETRY;
            state.error = Some(e.to_string());
        }
    }
}

/// How long a failed read again of the feed waits before the next (seconds).
const REFRESH_RETRY: f64 = 30.0;

/// What Shared with me counts: nothing at 0.
fn unseen_badge(unseen: u32) -> Option<String> {
    match unseen {
        0 => None,
        1..=99 => Some(unseen.to_string()),
        _ => Some("99+".into()),
    }
}

/// The Requests button beside the search.
fn requests_button() -> Button<'static> {
    Button::new(tr("Requests")).icon(icons::TRAY).hint(tr("People asking to share what you shared with them, and what you asked"))
}

/// `true` opens the existing capture-management surface (reconstruction, storage, import).
/// The gallery, the capture element at the top of its list (`capture`, `projects`: REQUEST21 5). Whether Manage captures
/// was pressed.
/// What a card of N4N0's answers asks of a picture ([`State::ask_picture`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PictureAsk {
    Open,
    Share,
    Copy,
}

/// How long an asked picture waits for this computer's list (it is read as the page opens).
const ASKED_FOR: f64 = 8.0;

/// The picture a card of N4N0's answers asked for, once the list has it: its window, its Share to …, or Copy, as from its
/// own card; gone from the library, the bar says so.
fn asked_picture(state: &mut State, ctx: &egui::Context, now: f64) {
    let Some((key, ask, since)) = state.n4n0_asked.clone() else { return };
    match state.locals.iter().find(|e| e.key == key).cloned() {
        Some(entry) => {
            state.n4n0_asked = None;
            match ask {
                PictureAsk::Open if entry.is_video() => {
                    state.dialog = None;
                    let card = state.cards.get(&entry.key).copied();
                    let viewer = state.open_video(ctx, entry, false);
                    state.from_card = card.is_some();
                    state.video_viewer = Some(match card {
                        Some(r) => viewer.from(r, picture_radius(state.layout)),
                        None => viewer,
                    });
                }
                PictureAsk::Open => {
                    state.video_viewer = None;
                    state.dialog = Some(Dialog::new(ctx, entry, false));
                    state.from_card = false;
                }
                PictureAsk::Share => state.open_share_to(ctx, entry),
                PictureAsk::Copy => state.select.copy_from_window(ctx, &entry, &state.shown),
            }
        }
        None if now - since > ASKED_FOR => {
            state.n4n0_asked = None;
            state.select.say(ctx, tr("This picture is no longer in Photos & captures."));
        }
        None => ctx.request_repaint_after(std::time::Duration::from_millis(200)),
    }
}

