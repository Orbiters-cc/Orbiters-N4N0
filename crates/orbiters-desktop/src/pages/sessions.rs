//! Sessions page: the library as cards with thumbnails. A card morphs into the session's detail; raw captures
//! from Mixer's simulator are imported from a popover.

use super::storage::{self, Pending, Popover, PopoverAction, TrimDialog};
use super::{Cx, Job};
use crate::controller::{self, RawCaptureSummary};
use crate::state::ReconstructionJob;
use egui::{pos2, vec2, Align2, Color32, ColorImage, CornerRadius, CursorIcon, Id, Order, Rect, Sense, TextureHandle, TextureOptions, Ui, UiBuilder};
use orbiters_core::bundle::{self, SessionSummary};
use orbiters_contracts::manifest::StorageQuality;
use orbiters_core::reconstruction::{self, Report, Stage};
use orbiters_i18n::{fill, mark, tr, tr_ctx, tr_n};
use orbiters_ui::anim::{self, ease, Spring};
use orbiters_ui::paint::{self, Gradient};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, IconButton, SegOption, Variant};
use orbiters_ui::shared::{self, Side};
use orbiters_ui::{format, icons, logo, morph, toast, trail};
use std::collections::HashMap;
use std::path::PathBuf;

enum Thumb {
    Loading(Job<Option<ColorImage>>),
    Ready(TextureHandle),
    Missing,
}

/// A session's picture as the grid keeps it.
struct Kept {
    thumb: Thumb,
    /// The session's manifest time when it was read: a session written since gets its picture again.
    modified: u64,
    /// How often its pictures had been drawn again then (splats::drawn), and the newer one on its way: the one there stays until it is.
    drawn: u64,
    again: Option<Job<Option<ColorImage>>>,
    /// When a card last drew it (egui's clock), to let go of the oldest first.
    used: f64,
}

/// Session pictures kept as textures (about half a megabyte each): those last on screen. Others load again from
/// disk as they scroll back into view.
const KEEP_THUMBS: usize = 64;

struct Detail {
    dir: PathBuf,
    /// The card's rect when it was opened (the morph starts there).
    origin: Rect,
    serial: u64,
    closing: bool,
    trail: Job<Vec<[f32; 3]>>,
    confirm_trash: bool,
    /// Reconstruct again's question, over the detail ([`super::reconstruct_again`]).
    again: Option<super::reconstruct_again::Ask>,
    /// "Keep only the 3D view" asks first, over the detail.
    trim: Option<TrimDialog>,
    view: View,
    /// The reconstruction's preview, keyed by the report's creation time (a new run replaces it).
    preview: Option<(String, Thumb)>,
    /// A reconstruction of this session was running last frame.
    reconstructing: bool,
    /// What can be asked about its wearer (orbiters_core::picture::wearer_row), read once per result.
    wearer_row: Option<Option<orbiters_core::picture::WearerRow>>,
    /// Opened before the list came (from the menus around VRChat): its view is chosen once the list says whether it has a 3D view.
    view_waits: bool,
    /// How high the lines that say where its 3D view is made are, as the last frame laid them out.
    where_h: f32,
}

/// What the area under the stats shows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Path,
    Splats,
}

/// What a card with a picture and the page or window it opens both show ([`orbiters_ui::shared`]): the card is it.
pub(super) const PICTURE: &str = "picture";
pub(super) const LOGO: &str = "logo";
/// What makes the words over the picture readable.
pub(super) const SHADE: &str = "shade";
pub(super) const NAME: &str = "name";

/// The picture of such a card, or of what it opens, its `corners` as for quarter circles.
pub(super) fn shared_picture(side: &mut impl Side, p: &egui::Painter, rect: Rect, corners: [f32; 4], tex: Option<&TextureHandle>, zoom: f32) {
    match tex {
        Some(t) => side.shares_picture(PICTURE, p, rect, shared::Picture::new(t.id(), t.size_vec2(), shared::Fit::Cover, corners).zoom(zoom)),
        None => {
            side.shares_wash(PICTURE, p, rect, shared::Wash::new(corners, |_| theme::ink_750()));
            side.shares(LOGO, p, |p| {
                let at = Rect::from_center_size(rect.center(), logo::size_for_width(40.0));
                logo::paint(p, at, logo::Look::default());
                at
            });
        }
    }
}

/// [`shared_picture`] under its shade, from the top (0) to the bottom (1).
fn shared_thumb(side: &mut impl Side, p: &egui::Painter, rect: Rect, corners: [f32; 4], tex: Option<&TextureHandle>, zoom: f32, shade: &[(f32, Color32)]) {
    shared_picture(side, p, rect, corners, tex, zoom);
    side.shares_wash(SHADE, p, rect, shared::Wash::down(corners, shade));
}

struct Import {
    serial: u64,
    /// Shrinking back into its button (dropped once it landed).
    closing: bool,
    raws: Job<Vec<RawCaptureSummary>>,
}

#[derive(Default)]
pub struct State {
    /// The text searched for at the last frame ([`super::new_search`]).
    searched: Option<String>,
    gallery: super::gallery::State,
    manage: bool,
    loaded: Option<(u64, PathBuf, u64)>,
    list: Job<Vec<SessionSummary>>,
    sessions: Option<Vec<SessionSummary>>,
    query: String,
    /// The sessions the search shows (indices into `sessions`), for the search it was worked out for: again only
    /// when the list or the search changes, not every frame.
    shown: Option<(String, Vec<usize>)>,
    thumbs: HashMap<PathBuf, Kept>,
    detail: Option<Detail>,
    /// The 3D view of a session's splats, over everything (the detail waits under it).
    viewer: Option<super::splats::Viewer>,
    import: Option<Import>,
    /// The storage popover under "Free up space".
    storage: Option<Popover>,
    /// Clean-ups asked and shown as done already ([`Pending`]).
    pending: Pending,
    serial: u64,
    /// Export… of the open detail's capture ([`super::splat_export`]), over it.
    export: Option<super::splat_export::Export>,
}

impl State {
    pub fn stage_gallery(&mut self, ctx: &egui::Context, name: &str) {
        self.gallery.stage(ctx, name);
    }
    /// Opens the gallery on `path`, scrolling directly to the video and highlighting it.
    pub fn focus_video(&mut self, path: &std::path::Path, now: f64) {
        self.manage = false;
        self.gallery.focus_video(path, now);
    }
    /// Photos & captures (screenshots open its windows).
    pub fn gallery_mut(&mut self) -> &mut super::gallery::State {
        &mut self.gallery
    }
    /// Opens the detail of the first session as if its card was clicked (screenshots).
    pub fn open_first(&mut self, ctx: &egui::Context, origin: Rect) {
        if let Some(s) = self.sessions.as_ref().and_then(|l| l.first()) {
            let dir = s.dir.clone();
            self.open(ctx, dir, origin);
        }
    }

    /// Opens the detail of the session in `dir` (the GPU bench).
    pub fn open_session(&mut self, ctx: &egui::Context, dir: PathBuf, origin: Rect) {
        self.open(ctx, dir, origin);
    }

    /// Whether the list is there (screenshots, the bench). A list that lands here shows what a clean-up asked here
    /// still has to do as done; what the service is done with is settled by the page ([`State::take_list`]).
    pub fn loaded(&mut self) -> bool {
        if let Some(mut list) = self.list.take() {
            self.pending.apply(&mut list);
            self.set_sessions(list);
        }
        self.sessions.is_some()
    }

    /// Takes in a list that landed, with what a clean-up asked here became (`job`: the service's clean-up). Every
    /// list goes through here on the page: one taken without it left a finished clean-up unsettled, and the library
    /// was read again and again.
    fn take_list(&mut self, job: Option<&crate::state::CleanupJob>, now: f64) {
        if let Some(mut list) = self.list.take() {
            self.pending.on_list(&mut list, job, now);
            self.set_sessions(list);
        }
    }

    /// Whether something is still being read (the list, pictures, what a clean-up would delete): the screenshots
    /// wait for it.
    pub fn busy(&self) -> bool {
        self.busy_now()
    }

    /// A window, dialog, viewer or editor of the page is open (`crate::window_rest`).
    pub fn holds(&self) -> bool {
        self.gallery.holds() || self.detail.is_some() || self.viewer.is_some() || self.storage.is_some() || self.export.is_some()
    }

    /// The photo editor is open.
    pub fn editing(&self) -> bool {
        self.gallery.editing()
    }

    /// Whether Photos & captures (the gallery or capture thumbnails) holds decoded GPU textures safe to release.
    pub fn has_unseen_cache(&self) -> bool {
        (!self.thumbs.is_empty() && self.detail.is_none()) || self.gallery.has_unseen_cache()
    }

    /// Releases decoded capture thumbnails and gallery picture caches when away from Photos & captures or backgrounded.
    pub fn let_go_of_unseen_cache(&mut self) -> bool {
        let mut shed = false;
        if self.detail.is_none() && !self.thumbs.is_empty() {
            self.thumbs.clear();
            self.thumbs.shrink_to_fit();
            shed = true;
        }
        shed |= self.gallery.let_go_of_unseen_cache();
        shed
    }

    fn busy_now(&self) -> bool {
        self.gallery.busy()
            || self.list.running()
            || self.thumbs.values().any(|k| matches!(k.thumb, Thumb::Loading(_)))
            || self.detail.as_ref().and_then(|d| d.trim.as_ref()).is_some_and(TrimDialog::loading)
    }

    /// Opens the storage popover, on its confirmation when `confirming` (screenshots).
    /// Back to the gallery: Capture files, a capture's detail, the storage popover and the 3D viewer are left.
    pub fn to_gallery(&mut self) {
        self.manage = false;
        self.detail = None;
        self.storage = None;
        self.viewer = None;
    }

    pub fn open_storage(&mut self, confirming: bool) {
        self.serial += 1;
        self.storage = Some(if confirming { Popover::confirming(self.serial) } else { Popover::new(self.serial) });
    }

    /// Asks the open detail's "Keep only the 3D view" (screenshots).
    pub fn open_trim(&mut self, ctx: &egui::Context) {
        self.serial += 1;
        let serial = self.serial;
        if let Some(d) = self.detail.as_mut() {
            d.trim = Some(TrimDialog::new(ctx, d.dir.clone(), serial));
        }
    }

    /// Opens the detail of the first session matching `pick` (screenshots).
    pub fn open_where(&mut self, ctx: &egui::Context, origin: Rect, pick: impl Fn(&SessionSummary) -> bool) {
        if let Some(dir) = self.sessions.as_ref().and_then(|l| l.iter().find(|s| pick(s))).map(|s| s.dir.clone()) {
            self.open(ctx, dir, origin);
        }
    }

    /// Frees space as the person asked: the service deletes, and the library shows it done at once.
    fn clean_up(&mut self, cx: &Cx, trim: Vec<PathBuf>, delete: Vec<PathBuf>, now: f64) {
        self.pending.ask(&trim, &delete, now);
        if let Some(l) = self.sessions.as_mut() {
            self.pending.apply(l);
        }
        let list = self.sessions.take().unwrap_or_default();
        self.set_sessions(list);
        cx.ctl.clean_up(trim, delete);
    }

    /// Reads the list again unless it was read for `key` (the library's version, the folder, the page's visit). The page's first
    /// frame and Manage captures both asked: entering Manage read the whole folder a second time beside the first reading, which
    /// ran to its end for nothing (PAGES-UI-15).
    fn read_list_for(&mut self, ctx: &egui::Context, key: (u64, PathBuf, u64)) {
        if self.loaded.as_ref() == Some(&key) {
            return;
        }
        if self.loaded.as_ref().is_some_and(|k| k.1 != key.1) {
            // Another folder: none of these pictures belong to it.
            self.thumbs.clear();
        }
        let dir = key.1.clone();
        self.loaded = Some(key);
        self.list = Job::spawn(ctx, move || crate::worlds::sessions(&dir));
    }

    /// A new list: the pictures of sessions that went away (trashed, moved) go with them.
    fn set_sessions(&mut self, list: Vec<SessionSummary>) {
        self.thumbs.retain(|dir, _| list.iter().any(|s| &s.dir == dir));
        self.sessions = Some(list);
        self.shown = None;
    }

    fn open(&mut self, ctx: &egui::Context, dir: PathBuf, origin: Rect) {
        self.serial += 1;
        let reconstructed = self.sessions.as_ref().and_then(|l| l.iter().find(|s| s.dir == dir)).is_some_and(|s| s.reconstruction.is_some());
        let d = dir.clone();
        self.detail = Some(Detail {
            dir,
            origin,
            serial: self.serial,
            closing: false,
            trail: Job::spawn(ctx, move || controller::session_trail(&d).unwrap_or_default()),
            confirm_trash: false,
            again: None,
            trim: None,
            view: if reconstructed { View::Splats } else { View::Path },
            preview: None,
            reconstructing: false,
            wearer_row: None,
            view_waits: self.sessions.is_none(),
            where_h: 0.0,
        });
    }
}

pub(super) fn title(s: &SessionSummary) -> String {
    s.manifest.world.as_ref().and_then(|w| w.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| {
        if s.manifest.capture.source_name.is_empty() {
            tr("Session").into()
        } else {
            s.manifest.capture.source_name.clone()
        }
    })
}

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Whether what [`prepare`] asked for is in (`App::ready_first_page`).
pub fn prepared(state: &State) -> bool {
    if state.manage { state.sessions.is_some() } else { super::gallery::prepared(&state.gallery) }
}

/// What the page shows on its first frame, read before it (`App::prepare`).
pub fn prepare(ui: &Ui, cx: &Cx, state: &mut State) {
    if state.sessions.is_none() && !state.list.running() {
        state.read_list_for(ui.ctx(), (cx.ctl.library_version(), cx.snap.settings.sessions_dir.clone(), cx.visit));
    }
    if !state.manage {
        super::gallery::prepare(ui, cx, &mut state.gallery);
    }
}

/// Photos & captures: its gallery, the capture element at its top (REQUEST21 5: the Capture tab's content, `capture`,
/// with the capture kit's avatar picker of Unity projects, `projects`); or its capture files.
pub fn show(ui: &mut Ui, cx: &mut Cx, state: &mut State, capture: &mut super::capture::State, projects: &mut super::projects::State) {
    if state.sessions.is_none() && !state.list.running() {
        state.read_list_for(ui.ctx(), (cx.ctl.library_version(), cx.snap.settings.sessions_dir.clone(), cx.visit));
    }
    state.take_list(cx.snap.cleanup.as_ref(), anim::time(ui.ctx()));
    if !state.manage && state.detail.is_none() && state.storage.is_none() && state.viewer.is_none() {
        state.manage = super::gallery::show(ui, cx, &mut state.gallery, capture, projects);
        // A capture that is not among the gallery's cards (still being read): its detail, in Capture files.
        if let Some(dir) = state.gallery.take_review() {
            let ctx = ui.ctx().clone();
            let middle = ui.max_rect().center();
            state.open_session(&ctx, dir, Rect::from_center_size(middle, vec2(300.0, 200.0)));
        }
        super::projects::modals(ui, cx, projects);
        return;
    }
    show_library(ui, cx, state);
    // Back to Photos & captures, where the heading's caption would be (as a world's page goes back to its list).
    let back = Button::new(tr("Photos & captures")).icon(icons::ARROW_LEFT).variant(Variant::Ghost).size(widgets::Size::Sm);
    let r = Rect::from_min_size(pos2(ui.max_rect().left() + super::PAD_X - 14.0, ui.max_rect().top() + cx.top - 1.0), vec2(back.desired_width(ui), 30.0));
    if back.id_salt("back-to-gallery").show_at(ui, r).clicked() {
        state.manage = false;
        state.detail = None;
        state.storage = None;
        state.viewer = None;
    }
}

fn show_library(ui: &mut Ui, cx: &mut Cx, state: &mut State) {
    let ctx = ui.ctx().clone();
    let page = ui.max_rect();

    // Reload when the library changes, the folder changes, or the page is entered again (sizes come from the
    // window's library cache: only sessions written since are walked again).
    state.read_list_for(&ctx, (cx.ctl.library_version(), cx.snap.settings.sessions_dir.clone(), cx.visit));
    let now = anim::time(&ctx);
    state.take_list(cx.snap.cleanup.as_ref(), now);
    // The service is done with a clean-up asked here (or turned it down): the library, read again, says how it went.
    if state.pending.settled(cx.snap.cleanup.as_ref(), now) && !state.list.running() {
        state.loaded = None;
        ctx.request_repaint();
    } else if let Some(left) = state.pending.due_in(now) {
        super::frame_in(&ctx, left);
    }

    // Heading and actions, fixed above the grid (drawn after it, over the cards scrolled up under them).
    // Starts below the back button to Photos & captures (`cx.top - 1.0`, 30 pt tall).
    let head = Rect::from_min_size(pos2(page.left() + super::PAD_X, page.top() + cx.top + 34.0), vec2(page.width() - super::PAD_X * 2.0, super::HEADING_H));
    let actions_y = head.bottom() - 40.0;
    let folder_r = Rect::from_min_size(pos2(head.right() - 36.0, actions_y + 2.0), vec2(36.0, 36.0));
    let import_btn = Button::new(tr("Import raw capture")).icon(icons::DOWNLOAD_SIMPLE);
    let import_w = import_btn.desired_width(ui);
    let import_r = Rect::from_min_size(pos2(folder_r.left() - 8.0 - import_w, actions_y), vec2(import_w, 40.0));
    // What the library takes and freeing it; while the service deletes, how far it got (one width for both).
    let freeing = cx.snap.cleanup.as_ref().map(|j| tr!("Freeing… {percent}%", percent = format!("{:.0}", j.fraction() * 100.0)));
    let space_label = freeing.as_deref().unwrap_or(tr("Free up space"));
    let space_w = Button::new(tr("Free up space")).icon(icons::BROOM).desired_width(ui).max(Button::new(&tr!("Freeing… {percent}%", percent = 100)).icon(icons::BROOM).desired_width(ui));
    let space_r = Rect::from_min_size(pos2(import_r.left() - 8.0 - space_w, actions_y), vec2(space_w, 40.0));
    let search_r = Rect::from_min_size(pos2(space_r.left() - 8.0 - 224.0, actions_y), vec2(224.0, 40.0));

    // The grid rests below the heading and scrolls on under it and the title bar.
    let grid_top = head.bottom() + 20.0;
    let grid_rect = Rect::from_min_max(page.min, page.max);
    let below_head = Rect::from_min_max(pos2(page.left(), grid_top), page.max);
    let grid_from = orbiters_ui::blur::next_shape(ui);
    let mut gu = ui.new_child(UiBuilder::new().max_rect(grid_rect).id_salt("sessions-grid"));
    let q = state.query.trim().to_lowercase();
    if state.shown.as_ref().is_none_or(|(asked, _)| *asked != q) {
        let shown = state
            .sessions
            .as_ref()
            .map(|l| {
                let find = orbiters_core::search::Query::new(&q);
                let matches = |s: &SessionSummary| find.matches(&title(s)) || (!q.is_empty() && s.dir.to_string_lossy().to_lowercase().contains(&q));
                l.iter().enumerate().filter(|(_, s)| matches(s)).map(|(i, _)| i).collect()
            })
            .unwrap_or_default();
        state.shown = Some((q.clone(), shown));
    }
    let filtered: &[usize] = state.shown.as_ref().map(|(_, v)| v.as_slice()).unwrap_or_default();
    let sessions = state.sessions.as_deref().unwrap_or_default();
    let mut clicked: Option<(PathBuf, Rect)> = None;
    let mut scroll = egui::ScrollArea::vertical().id_salt("sessions");
    if super::new_search(&mut state.searched, &q) {
        scroll = scroll.vertical_scroll_offset(0.0);
    }
    let scrolled = scroll.auto_shrink([false, false]).scroll_bar_rect(below_head).show(&mut gu, |ui| {
        egui::Frame::NONE.inner_margin(egui::Margin { left: 32, right: 32, top: 0, bottom: 32 }).show(ui, |ui| {
            ui.add_space(grid_top - grid_rect.top());
            let w = ui.available_width();
            if state.sessions.is_some() && filtered.is_empty() {
                empty_state(ui, cx, !q.is_empty(), below_head.height() * 0.6);
                return;
            }
            let cols = (((w + 16.0) / (270.0 + 16.0)).floor() as usize).max(1);
            let card_w = (w - 16.0 * (cols - 1) as f32) / cols as f32;
            let card_h = card_w * 9.0 / 16.0 + 96.0;
            let count = if state.sessions.is_none() { 6 } else { filtered.len() };
            let rows = count.div_ceil(cols);
            let (area, _) = ui.allocate_exact_size(vec2(w, rows as f32 * (card_h + 16.0) - 16.0), Sense::hover());
            for i in 0..count {
                let r = Rect::from_min_size(
                    pos2(area.left() + (i % cols) as f32 * (card_w + 16.0), area.top() + (i / cols) as f32 * (card_h + 16.0)),
                    vec2(card_w, card_h),
                );
                if !ui.is_rect_visible(r) {
                    continue;
                }
                match filtered.get(i).and_then(|&k| sessions.get(k)) {
                    Some(s) => {
                        let tex = thumbnail(&ctx, &mut state.thumbs, s, now);
                        if session_card(ui, cx, i, s, r, tex.as_ref()) {
                            clicked = Some((s.dir.clone(), r));
                        }
                    }
                    None => shimmer_card(ui, r),
                }
            }
        });
    }).state.clamped_offset().y;
    super::under_top(&gu, cx, "sessions", grid_from, grid_top, scrolled);

    let total: u64 = state.sessions.as_ref().map(|l| l.iter().map(|s| s.size_bytes).sum()).unwrap_or(0);
    let sub = match &state.sessions {
        Some(l) => fill(&tr_n("{count} session · {size}", "{count} sessions · {size}", l.len() as u64), &[("size", &format::bytes(total as f64))]),
        None => tr("Loading…").into(),
    };
    let (head_r, head_a) = super::entering(ui, cx, 0, head);
    {
        let mut hu = ui.new_child(UiBuilder::new().max_rect(head_r).id_salt("sessions-head"));
        hu.multiply_opacity(head_a);
        super::heading(&hu, head_r, tr("Capture files"), Some(&sub));
    }
    {
        let mut su = ui.new_child(UiBuilder::new().max_rect(search_r).id_salt("sessions-search"));
        widgets::search_field(&mut su, "sessions-search", &mut state.query, tr("Search worlds"), 224.0);
    }
    let space =
        Button::new(space_label).icon(icons::BROOM).width(space_w).id_salt("free-up-space").hint(tr("What the captures and 3D pictures take, and freeing it"));
    if space.show_at(ui, space_r).clicked() {
        if let Some(i) = state.import.as_mut() {
            i.closing = true;
        }
        // Pressed again: it closes, or opens again from where it is while it closes.
        match state.storage.as_mut() {
            Some(p) => p.closing = !p.closing,
            None => {
                state.serial += 1;
                state.storage = Some(Popover::new(state.serial));
            }
        }
    }
    if import_btn.show_at(ui, import_r).clicked() {
        if let Some(p) = state.storage.as_mut() {
            p.closing = true;
        }
        if let Some(i) = state.import.as_mut() {
            i.closing = !i.closing;
        } else {
            state.serial += 1;
            let dir = cx.snap.settings.raw_captures_dir.clone();
            state.import = Some(Import { serial: state.serial, closing: false, raws: Job::spawn(&ctx, move || controller::list_raw_captures(&dir)) });
        }
    }
    if IconButton::new(icons::FOLDER_OPEN, mark("Open the captures folder")).show_at(ui, folder_r).clicked() {
        let r = controller::open_path(&cx.snap.settings.sessions_dir);
        cx.run(&ctx, r);
    }

    if let Some((dir, origin)) = clicked {
        state.open(&ctx, dir, origin);
    }

    if state.import.is_some() {
        import_popover(&ctx, cx, state, import_r);
    }
    if let Some(popover) = state.storage.as_mut() {
        let overview = storage::overview(state.sessions.as_deref().unwrap_or_default(), cx.snap);
        match storage::popover(&ctx, cx.snap, popover, &overview, space_r) {
            Some(PopoverAction::Close) => popover.closing = true,
            Some(PopoverAction::Gone) => state.storage = None,
            Some(PopoverAction::CleanUp { trim, delete }) => state.clean_up(cx, trim, delete, now),
            None => {}
        }
    }
    if let Some(v) = state.viewer.as_mut() {
        v.follow_run(cx.snap);
        let integrated = super::splats::on_integrated(cx);
        let window = ctx.content_rect();
        let rect = Rect::from_min_max(pos2(window.left(), window.top() + crate::pages::TITLE_H), window.max);
        let mut open = true;
        orbiters_ui::front::area(&ctx, Id::unique(("splat-viewer-area", &v.session)), Order::Foreground, true).fixed_pos(rect.min).show(&ctx, |ui| {
            ui.set_min_size(rect.size());
            open = v.show(ui, rect, integrated);
        });
        if !open {
            state.viewer = None;
        }
    } else if state.detail.is_some() {
        detail(&ctx, cx, state, page);
    }
    if let Some(e) = state.export.as_mut() {
        if !e.show(&ctx) {
            state.export = None;
        }
    }
    trim_thumbs(&mut state.thumbs, now);
}

impl State {
    /// A 3D view of `session` opened as its 3D view button opens one (tests of what a page leaves behind).
    #[cfg(test)]
    pub fn open_view_of(&mut self, ctx: &egui::Context, gpu: &crate::gpu::Handles, session: &std::path::Path) {
        self.viewer = Some(super::splats::Viewer::open(ctx, gpu, session, "test".into(), false));
    }

    /// The 3D view is open (on this page or left behind on it), or a capture's window holds its own.
    pub fn has_view(&self) -> bool {
        self.viewer.is_some() || self.gallery.window_view()
    }

    /// The 3D view, left unseen on this page while the window shows another, closes when nothing of it would be lost
    /// ([`super::splats::Viewer::closes_unseen`]); its capture's detail stays, where 3D view opens it again. What it held
    /// comes back: about 440 MB of commit and 250 MB of graphics memory for a capture of 1.2 million splats (batch 1130 O,
    /// `--gpu-bench tour`). Whether it closed.
    pub fn let_go_of_unseen_view(&mut self) -> bool {
        if self.viewer.as_ref().is_some_and(|v| v.closes_unseen()) {
            self.viewer = None;
            return true;
        }
        // The one in a capture's window: the window opens it again when it shows.
        self.gallery.window().is_some_and(|d| d.let_go_of_view())
    }

    /// Whether the 3D view shows its splats (screenshots).
    pub fn viewer_loaded(&self) -> bool {
        self.viewer.as_ref().is_some_and(|v| v.loaded())
    }

    /// The 3D view open (screenshots stage Edit in 3D in it).
    pub fn viewer_mut(&mut self) -> Option<&mut super::splats::Viewer> {
        self.viewer.as_mut()
    }

    /// Closes the 3D view (screenshots).
    pub fn close_viewer(&mut self) {
        self.viewer = None;
    }

    /// Export's dialog is open (screenshots).
    pub fn exporting(&self) -> bool {
        self.export.is_some()
    }

    /// The session whose detail is open (screenshots).
    pub fn open_dir(&self) -> Option<PathBuf> {
        self.detail.as_ref().map(|d| d.dir.clone())
    }

    /// When the reconstruction the library shows for `dir` was made, if it has one (screenshots).
    pub fn reconstruction_of(&self, dir: &std::path::Path) -> Option<String> {
        self.sessions.as_ref()?.iter().find(|s| s.dir == dir)?.reconstruction.as_ref().map(|r| r.created_utc.clone())
    }

    /// Opens the 3D view of the open detail's session (screenshots, the GPU bench), its splats on the integrated GPU
    /// with `integrated`.
    pub fn open_viewer(&mut self, ctx: &egui::Context, gpu: &crate::gpu::Handles, integrated: bool) {
        let Some(s) = self.detail.as_ref().and_then(|d| self.sessions.as_ref()?.iter().find(|s| s.dir == d.dir)) else { return };
        self.viewer = Some(super::splats::Viewer::open(ctx, gpu, &s.dir, title(s), integrated));
    }
}

fn thumbnail(ctx: &egui::Context, thumbs: &mut HashMap<PathBuf, Kept>, s: &SessionSummary, now: f64) -> Option<TextureHandle> {
    if !s.has_thumbnail {
        return None;
    }
    if thumbs.get(&s.dir).is_some_and(|k| k.modified != s.modified) {
        thumbs.remove(&s.dir);
    }
    let read = || {
        let dir = s.dir.clone();
        Job::spawn(ctx, move || bundle::read_thumbnail(&dir).map(|(w, h, rgba)| ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba)))
    };
    let drawn = super::splats::drawn(&s.dir);
    let kept = thumbs.entry(s.dir.clone()).or_insert_with(|| Kept { thumb: Thumb::Loading(read()), modified: s.modified, drawn, again: None, used: now });
    kept.used = now;
    if kept.drawn != drawn {
        (kept.drawn, kept.again) = (drawn, Some(read()));
    }
    if let Some(image) = kept.again.as_mut().and_then(|j| j.take()) {
        kept.again = None;
        if let Some(image) = image {
            kept.thumb = Thumb::Ready(ctx.load_texture(format!("session-thumb-{}", s.dir.display()), image, TextureOptions::LINEAR));
        }
    }
    if let Thumb::Loading(job) = &mut kept.thumb {
        if let Some(result) = job.take() {
            kept.thumb = match result {
                Some(image) => Thumb::Ready(ctx.load_texture(format!("session-thumb-{}", s.dir.display()), image, TextureOptions::LINEAR)),
                None => Thumb::Missing,
            };
        }
    }
    match &kept.thumb {
        Thumb::Ready(t) => Some(t.clone()),
        _ => None,
    }
}

/// Lets go of the pictures drawn longest ago beyond [`KEEP_THUMBS`] (their textures are freed with them).
fn trim_thumbs(thumbs: &mut HashMap<PathBuf, Kept>, now: f64) {
    let ready = |k: &Kept| matches!(k.thumb, Thumb::Ready(_));
    let count = thumbs.values().filter(|k| ready(k)).count();
    if count <= KEEP_THUMBS {
        return;
    }
    let mut old: Vec<(f64, PathBuf)> = thumbs.iter().filter(|(_, k)| ready(k) && k.used < now).map(|(dir, k)| (k.used, dir.clone())).collect();
    old.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, dir) in old.into_iter().take(count - KEEP_THUMBS) {
        thumbs.remove(&dir);
    }
}

/// The reconstruction's preview render as a texture (loaded off the interface thread, at most 960 px wide).
fn preview(ctx: &egui::Context, d: &mut Detail, s: &SessionSummary) -> Option<TextureHandle> {
    // Read again when a picture is drawn again without the splats its edits removed (splats::pictures).
    let key = format!("{}#{}", s.reconstruction.as_ref()?.created_utc, super::splats::pictures());
    if d.preview.as_ref().is_none_or(|(k, _)| *k != key) {
        let dir = s.dir.clone();
        let job = Job::spawn(ctx, move || {
            let (w, h, rgba) = reconstruction::read_preview(&dir)?;
            let f = w.div_ceil(960).max(1) as usize;
            let (w, h) = (w as usize, h as usize);
            if w == 0 || h == 0 || rgba.len() < w * h * 4 {
                return None;
            }
            // Every pixel counts, the last row and column of blocks included when `f` does not divide the size.
            let (sw, sh) = (w.div_ceil(f), h.div_ceil(f));
            let mut small = vec![0u8; sw * sh * 4];
            for y in 0..sh {
                let (y0, y1) = (y * f, ((y + 1) * f).min(h));
                for x in 0..sw {
                    let (x0, x1) = (x * f, ((x + 1) * f).min(w));
                    let mut acc = [0u32; 4];
                    for yy in y0..y1 {
                        let row = (yy * w + x0) * 4;
                        for px in rgba[row..row + (x1 - x0) * 4].as_chunks::<4>().0 {
                            for c in 0..4 {
                                acc[c] += px[c] as u32;
                            }
                        }
                    }
                    let n = ((x1 - x0) * (y1 - y0)) as u32;
                    for c in 0..4 {
                        small[(y * sw + x) * 4 + c] = (acc[c] / n) as u8;
                    }
                }
            }
            Some(ColorImage::from_rgba_unmultiplied([sw, sh], &small))
        });
        d.preview = Some((key, Thumb::Loading(job)));
    }
    let (_, entry) = d.preview.as_mut()?;
    if let Thumb::Loading(job) = entry {
        if let Some(result) = job.take() {
            *entry = match result {
                Some(image) => Thumb::Ready(ctx.load_texture(format!("splats-preview-{}", s.dir.display()), image, TextureOptions::LINEAR)),
                None => Thumb::Missing,
            };
        }
    }
    match entry {
        Thumb::Ready(t) => Some(t.clone()),
        _ => None,
    }
}

pub(super) fn stage_label(stage: Stage) -> &'static str {
    match stage {
        Stage::Loading => tr("Reading frames"),
        Stage::Seeding => tr("Seeding splats from depth"),
        Stage::Training => tr("Training splats"),
        Stage::Saving => tr("Saving"),
    }
}

pub(crate) use crate::state::overall_progress;

/// The one on show was put off to the end of VR, from VR (batch 1235).
fn waits_for_vr(snap: &crate::state::Snapshot) -> bool {
    snap.steamvr.running && snap.reconstruction.as_ref().is_some_and(|j| snap.chosen_when(&j.session_dir) == Some(crate::state::MakeWhen::AfterVr))
}

/// Another computer was to make the one on show for the game's sake, and did not (batch 1236).
fn waits_for_game(snap: &crate::state::Snapshot) -> bool {
    snap.playing_here() && snap.reconstruction.as_ref().is_some_and(|j| snap.chosen_when(&j.session_dir) == Some(crate::state::MakeWhen::AfterGame))
}

/// The one on show is made for another of the person's computers and is not to go on while they play here (batch 1239): in VR, in whatever it
/// is, or beside VRChat on a screen.
fn lent_waits(snap: &crate::state::Snapshot) -> bool {
    let beside = snap.settings.devices.accept_during_play && snap.settings.reconstruct_while_playing != orbiters_core::settings::WhilePlaying::AfterVrchat;
    !beside && snap.playing(false) && snap.reconstruction.as_ref().is_some_and(|j| snap.lent(&j.session_dir).is_some())
}

/// Why a paused reconstruction waits and when it goes on, as a sentence.
pub(crate) fn pause_why(snap: &crate::state::Snapshot) -> &'static str {
    if snap.is_capturing() {
        tr("A capture needs the graphics card. It continues when the capture ends.")
    } else if waits_for_vr(snap) {
        tr("You chose to make it once you leave VR. It continues then, or once the headset has been off a minute.")
    } else if lent_waits(snap) && snap.steamvr.running {
        tr("It continues once you leave VR, or once the headset has been off a minute.")
    } else if snap.vrchat.running && snap.settings.reconstruct_while_playing == orbiters_core::settings::WhilePlaying::AfterVrchat || waits_for_game(snap) || lent_waits(snap) {
        tr("VRChat is running. It continues once VRChat closes or the headset has been off a minute.")
    } else {
        tr("It continues in a moment.")
    }
}

/// [`pause_why`] in the few words a card's badge has room for.
pub(crate) fn pause_short(snap: &crate::state::Snapshot) -> &'static str {
    if snap.is_capturing() {
        tr("continues after the capture")
    } else if waits_for_vr(snap) || lent_waits(snap) && snap.steamvr.running {
        tr("continues once you leave VR")
    } else if snap.vrchat.running && snap.settings.reconstruct_while_playing == orbiters_core::settings::WhilePlaying::AfterVrchat || waits_for_game(snap) || lent_waits(snap) {
        tr("continues when VRChat closes")
    } else {
        tr("continues in a moment")
    }
}

/// What a card's badge says of a run on show.
pub(crate) fn job_badge(j: &ReconstructionJob, snap: &crate::state::Snapshot) -> (String, Color32) {
    if let Some(away) = snap.away(&j.session_dir) {
        (away.short(), if j.paused { theme::fg_2() } else { theme::accent() })
    } else if j.paused {
        (tr!("Paused {percent}% · {reason}", percent = format!("{:.0}", overall_progress(j) * 100.0), reason = pause_short(snap)), theme::fg_2())
    } else if j.improve {
        (tr!("Improving {percent}%", percent = format!("{:.0}", overall_progress(j) * 100.0)), theme::accent())
    } else if j.first {
        // Its first picture opens already: what is left makes it sharper (batch 1231).
        (tr!("Sharpening {percent}%", percent = format!("{:.0}", overall_progress(j) * 100.0)), theme::accent())
    } else {
        (tr!("Reconstructing {percent}%", percent = format!("{:.0}", overall_progress(j) * 100.0)), theme::accent())
    }
}

/// The colour of a run's progress bar: an accent while it moves, quiet while it waits.
pub(crate) fn job_bar(j: &ReconstructionJob) -> Color32 {
    if j.paused {
        theme::fg_3()
    } else {
        theme::accent()
    }
}

/// The reconstruction: its preview (a render of a keyframe it never trained on) with its scores, or the run's
/// progress over the previous result.
fn splats_view(ui: &Ui, rect: Rect, tex: Option<&TextureHandle>, report: Option<&Report>, job: Option<&ReconstructionJob>, away: Option<&crate::made_on::Away>, why: &str) {
    let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    widgets::frame(&p, rect, theme::TILE_RADIUS, theme::surface_soft());
    if let Some(t) = tex {
        let size = t.size_vec2();
        let uv = cover_uv(rect, size.x / size.y.max(1.0), 1.0);
        let tint = if job.is_some() { theme::white(0.25) } else { Color32::WHITE };
        paint::squircle_texture(&p, rect, [theme::squircle(theme::TILE_RADIUS); 4], t.id(), uv, tint);
    }
    if let Some(j) = job {
        let c = rect.center();
        let elsewhere = away.map(|a| a.short());
        let title = if let Some(words) = &elsewhere {
            words
        } else if j.paused {
            tr("Paused")
        } else if j.resuming {
            tr("Continuing from where it paused")
        } else {
            stage_label(j.stage)
        };
        widgets::text(&p, pos2(c.x, c.y - 26.0), Align2::CENTER_CENTER, &Txt::new(title, 15.0).weight(weight::SEMIBOLD));
        let bar = Rect::from_center_size(c, vec2((rect.width() * 0.6).min(360.0), 6.0));
        let f = anim::spring_from(ui.ctx(), Id::unique(("splats-progress", &j.session_dir)), [0.0], [overall_progress(j)], Spring::SOFT)[0].clamp(0.0, 1.0);
        p.rect_filled(bar, theme::radius(3.0), theme::white(0.08));
        if f > 0.001 {
            p.rect_filled(Rect::from_min_size(bar.min, vec2((bar.width() * f).max(6.0), 6.0)), theme::radius(3.0), job_bar(j));
        }
        let detail = if let Some(away) = away {
            away.sentence()
        } else if j.paused {
            let percent = format!("{:.0}", overall_progress(j) * 100.0);
            if j.gaussians > 0 {
                tr!("{percent}% · {count} splats, kept", percent = percent, count = format::integer(j.gaussians as f64))
            } else {
                tr!("{percent}%, kept", percent = percent)
            }
        } else if j.stage == Stage::Training && j.iteration > 0 {
            // A list of facts, each its own text: the order and the dots between them are the same in every language.
            let left = j.seconds as f64 / j.iteration as f64 * j.iterations.saturating_sub(j.iteration) as f64;
            let mut facts = vec![tr!("{count} splats", count = format::integer(j.gaussians as f64))];
            if let Some(q) = j.psnr {
                facts.push(tr!("{quality} dB", quality = format!("{q:.1}")));
            }
            facts.push(tr!("{time} left", time = format::duration(left)));
            if j.integrated {
                facts.push(tr("on the integrated GPU").to_string());
            }
            facts.join(" · ")
        } else {
            format!("{:.0}%", overall_progress(j) * 100.0)
        };
        widgets::text(&p, pos2(c.x, c.y + 24.0), Align2::CENTER_CENTER, &Txt::new(detail, 12.0).color(theme::fg_3()));
        if j.paused && away.is_none() {
            widgets::text(&p, pos2(c.x, c.y + 44.0), Align2::CENTER_CENTER, &Txt::new(why, 12.0).color(theme::fg_2()));
        }
        return;
    }
    let Some(r) = report else { return };
    let mut facts = vec![tr!("{count} splats", count = format::integer(r.gaussians as f64))];
    if let Some(q) = r.psnr_held_out {
        facts.push(tr!("{quality} dB", quality = format!("{q:.1}")));
    }
    if let Some(m) = r.improved {
        facts.push(tr!("improved, {before} dB before", before = format!("{:.1}", m.before)));
    }
    facts.push(format::duration(r.seconds as f64));
    let line = facts.join(" · ");
    let bottom = rect.bottom() - 12.0 - 22.0;
    let taken = badge(&p, ui, pos2(rect.right() - 12.0, bottom), &line, theme::black(0.55), theme::fg_2(), true);
    // Beside it where there is room for both, else above.
    let label = tr("A view it never trained on");
    let wide = widgets::text_size(ui, &Txt::new(label, 10.5).weight(weight::SEMIBOLD).tracking(0.025)).x + 20.0;
    let up = if wide + taken + 32.0 > rect.width() { 28.0 } else { 0.0 };
    badge(&p, ui, pos2(rect.left() + 12.0, bottom - up), label, theme::black(0.55), theme::fg_2(), false);
}

/// UV rect that covers `target` with an image of `image_aspect`, zoomed by `zoom` around the centre.
pub(super) fn cover_uv(target: Rect, image_aspect: f32, zoom: f32) -> Rect {
    let ta = target.width() / target.height().max(1.0);
    let (mut w, mut h) = if ta > image_aspect { (1.0, image_aspect / ta) } else { (ta / image_aspect, 1.0) };
    w /= zoom;
    h /= zoom;
    Rect::from_center_size(pos2(0.5, 0.5), vec2(w, h))
}

pub(super) fn thumb_shape(painter: &egui::Painter, rect: Rect, radius: CornerRadius, tex: Option<&TextureHandle>, zoom: f32) {
    match tex {
        Some(t) => {
            let size = t.size_vec2();
            let uv = cover_uv(rect, size.x / size.y.max(1.0), zoom);
            let radii = [radius.nw, radius.ne, radius.se, radius.sw].map(|r| theme::squircle(r as f32));
            paint::squircle_texture(painter, rect, radii, t.id(), uv, Color32::WHITE);
        }
        None => {
            let pts = paint::squircle_points_corners(rect, [radius.nw, radius.ne, radius.se, radius.sw].map(|r| theme::squircle(r as f32)));
            paint::fill_convex(painter, &pts, |_| theme::ink_750());
            let lr = Rect::from_center_size(rect.center(), logo::size_for_width(40.0));
            logo::paint(painter, lr, logo::Look::default());
        }
    }
}

/// One card; returns true when clicked.
fn session_card(ui: &mut Ui, cx: &Cx, i: usize, s: &SessionSummary, rect: Rect, tex: Option<&TextureHandle>) -> bool {
    let ctx = ui.ctx().clone();
    let id = Id::unique(("session-card", &s.dir));
    let resp = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    // Entrance: up and in, 35 ms apart.
    let delay = 0.05 + i.min(12) as f64 * 0.035;
    let elapsed = anim::time(&ctx) - cx.entered;
    if elapsed < delay {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(delay - elapsed));
    }
    let enter = anim::spring_from(&ctx, id.with(("enter", cx.visit)), [0.0], [if elapsed >= delay { 1.0 } else { 0.0 }], Spring::SOFT)[0];
    let hover = anim::toggle(&ctx, id.with("hover"), resp.hovered(), Spring::SOFT);
    let press = anim::toggle(&ctx, id.with("press"), resp.is_pointer_button_down_on(), Spring::SNAPPY);
    let scale = (0.97 + 0.03 * enter) * (1.0 - 0.03 * press) * morph::bounce(&ctx, rect);
    let r = Rect::from_center_size(rect.center() + vec2(0.0, 20.0 * (1.0 - enter) - 4.0 * hover), rect.size() * scale);
    let mut p = ui.painter().clone();
    p.multiply_opacity(enter.clamp(0.0, 1.0));

    // The detail is this card, grown: while it is out, its place is empty.
    let mut taking = shared::source(&p, id, None, rect);
    taking.ground(&p, shared::Ground { rect: r, radius: theme::CARD_RADIUS, fill: theme::surface(), round: false }, |p| widgets::frame(p, r, theme::CARD_RADIUS, theme::surface()));
    let thumb = Rect::from_min_size(r.min, vec2(r.width(), r.width() * 9.0 / 16.0));
    let shade = [(0.0, Color32::TRANSPARENT), (0.55, theme::alpha(theme::ink_950(), 0.1)), (1.0, theme::alpha(theme::ink_950(), 0.9))];
    shared_thumb(&mut taking, &p, thumb, [20.0, 20.0, 0.0, 0.0], tex, 1.0 + 0.06 * ease::out_cubic(hover), &shade);
    let w =
        badge(&p, ui, pos2(thumb.left() + 12.0, thumb.top() + 12.0), &format::duration(s.manifest.stats.duration_s), theme::black(0.55), theme::fg_2(), false);
    let job = cx.snap.run_of(&s.dir);
    let job = job.as_ref();
    let cleaning = cx.snap.cleanup.as_ref().is_some_and(|j| j.of(&s.dir).is_some());
    let splats = match job {
        Some(j) => Some(job_badge(j, cx.snap)),
        None if cx.snap.reconstruct_queue.contains(&s.dir) => Some((tr("Waiting to reconstruct").to_string(), theme::fg_2())),
        None if cleaning => Some((tr("Freeing space").to_string(), theme::fg_2())),
        None => s.reconstruction.as_ref().map(|_| (tr("Splats").to_string(), theme::accent())),
    };
    if let Some((label, color)) = splats {
        badge(&p, ui, pos2(thumb.left() + 12.0 + w + 6.0, thumb.top() + 12.0), &label, theme::black(0.55), color, false);
    }
    if s.has_no_keyframes() {
        // Frames came, none with a camera pose: this cannot become a 3D view, whatever else it holds.
        badge(&p, ui, pos2(thumb.right() - 12.0, thumb.top() + 12.0), tr("No keyframes"), theme::alpha(theme::DANGER, 0.2), theme::DANGER, true);
    } else if s.manifest.consent.own_world {
        badge(&p, ui, pos2(thumb.right() - 12.0, thumb.top() + 12.0), tr("Own world"), theme::alpha(theme::OK, 0.2), theme::OK, true);
    } else if let Some(picture) = &s.picture {
        // What the 3D picture is of.
        let (label, tint) = match picture.mode {
            orbiters_core::settings::PictureMode::People => (tr("People"), theme::VIOLET),
            orbiters_core::settings::PictureMode::World => (tr("World"), theme::accent()),
        };
        badge(&p, ui, pos2(thumb.right() - 12.0, thumb.top() + 12.0), label, theme::black(0.55), tint, true);
    }

    let x = r.left() + 16.0;
    taking.text(NAME, &p, pos2(x, thumb.bottom() + 22.0), Align2::LEFT_CENTER, &Txt::new(title(s), 15.0).weight(weight::SEMIBOLD), r.width() - 32.0);
    widgets::text(&p, pos2(x, thumb.bottom() + 42.0), Align2::LEFT_CENTER, &Txt::new(crate::pages::ago(ui.ctx(), s.modified, now_secs()), 12.0).color(theme::fg_3()));
    let st = &s.manifest.stats;
    let mut px = x;
    let py = thumb.bottom() + 68.0;
    // A session reduced to its 3D view has no frames left to count.
    let pills = if s.trimmed && s.reconstruction.is_some() {
        vec![(Some(icons::CUBE_FOCUS), tr("3D view only").to_string()), (None, format::bytes(s.size_bytes as f64))]
    } else {
        vec![
            (Some(icons::STACK), format::integer(st.frames as f64)),
            (Some(icons::CUBE), format::integer(st.keyframes as f64)),
            (Some(icons::CPU), format::integer(st.depth_frames as f64)),
            (None, format::bytes(s.size_bytes as f64)),
        ]
    };
    for (glyph, label) in pills {
        px += widgets::pill_at(&p, ui, pos2(px, py), glyph, &label) + 6.0;
    }
    taking.done(&p);
    resp.clicked()
}

/// A small label on a picture; returns its width.
pub(super) fn badge(p: &egui::Painter, ui: &Ui, at: egui::Pos2, label: &str, bg: Color32, fg: Color32, right: bool) -> f32 {
    let t = Txt::new(label, 10.5).weight(weight::SEMIBOLD).tracking(0.025).color(fg);
    let s = widgets::text_size(ui, &t);
    let w = s.x + 20.0;
    let r = if right { Rect::from_min_size(pos2(at.x - w, at.y), vec2(w, 22.0)) } else { Rect::from_min_size(at, vec2(w, 22.0)) };
    p.rect_filled(r, theme::radius(11.0), bg);
    widgets::text(p, r.center(), Align2::CENTER_CENTER, &t);
    w
}

pub(super) fn shimmer_card(ui: &Ui, rect: Rect) {
    let p = ui.painter();
    widgets::frame(p, rect, theme::CARD_RADIUS, theme::surface());
    let t = anim::clock(ui.ctx(), 30.0);
    let k = ease::out_expo(((t % 1.6) / 1.6) as f32);
    let band =
        Rect::from_center_size(pos2(rect.left() - rect.width() * 0.5 + k * rect.width() * 2.0, rect.center().y), vec2(rect.width() * 0.6, rect.height()));
    let clip = p.with_clip_rect(rect.intersect(p.clip_rect()));
    let g = Gradient::horizontal(band, &[(0.2, Color32::TRANSPARENT), (0.5, theme::white(0.06)), (0.8, Color32::TRANSPARENT)]);
    paint::fill_gradient(&clip, &paint::rounded_rect_points(band, 0.0), &g);
}

fn empty_state(ui: &mut Ui, cx: &Cx, searching: bool, height: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height.max(240.0)), Sense::hover());
    let (rect, alpha) = super::entering(ui, cx, 1, rect);
    let mut p = ui.painter().clone();
    p.multiply_opacity(alpha);
    let t = anim::clock(ui.ctx(), 30.0);
    let bob = -8.0 * ease::in_out(ease::mirror(t, 2.0));
    let lr = Rect::from_center_size(rect.center() + vec2(0.0, -44.0 + bob), logo::size_for_width(70.0));
    logo::paint(&p, lr, logo::Look::default());
    let (title, text) = if searching {
        (tr("No session matches"), tr("Try another world name."))
    } else {
        (tr("No sessions yet"), tr("Record in VRChat from the capture bar of Photos & captures, or import a raw capture from Mixer's simulator."))
    };
    widgets::text(&p, rect.center() + vec2(0.0, 18.0), Align2::CENTER_CENTER, &Txt::new(title, 17.0).weight(weight::SEMIBOLD));
    let g = p.layout_job({
        let mut job = Txt::new(text, 13.0).color(theme::fg_3()).line_height(20.0).job(380.0);
        job.halign = egui::Align::Center;
        job
    });
    p.galley(pos2(rect.center().x, rect.center().y + 34.0), g, theme::fg_3());
}

fn import_popover(ctx: &egui::Context, cx: &mut Cx, state: &mut State, anchor: Rect) {
    let Some(import) = state.import.as_mut() else { return };
    let id = Id::unique(("import-popover", import.serial));
    let closing = import.closing;
    let width = 420.0;
    let raws = import.raws.poll().cloned();
    let rows = raws.as_ref().map(|r| r.len().max(1)).unwrap_or(1);
    let list_h = (rows as f32 * 58.0).min(320.0);
    let h = 8.0 + 62.0 + list_h + 8.0;
    let base = Rect::from_min_size(pos2(anchor.right() - width, anchor.bottom() + 8.0), vec2(width, h));
    // Grows from its top-right corner, and back into it.
    let pop = orbiters_ui::popup::popover(ctx, id, anchor, base, !closing);
    if pop.gone {
        state.import = None;
        return;
    }
    let rect = pop.rect;
    let busy = cx.snap.capture.state != crate::state::CaptureState::Idle;
    let mut close = false;
    let mut start: Option<RawCaptureSummary> = None;
    let area = orbiters_ui::front::area(ctx, id, Order::Foreground, !closing).fixed_pos(rect.min).interactable(!closing).show(ctx, |ui| {
        ui.set_min_size(rect.size());
        ui.multiply_opacity(pop.opacity);
        if closing {
            ui.disable();
        }
        let p = ui.painter().clone();
        widgets::panel(&p, rect, 16.0);
        widgets::text(&p, pos2(rect.left() + 20.0, rect.top() + 26.0), Align2::LEFT_CENTER, &Txt::new(tr("Raw captures"), 13.5).weight(weight::SEMIBOLD));
        widgets::text_truncated(
            &p,
            pos2(rect.left() + 20.0, rect.top() + 46.0),
            Align2::LEFT_CENTER,
            &Txt::new(tr("Frames from Mixer's capture simulator, replayed through the Spout decoder."), 12.0).color(theme::fg_3()),
            width - 40.0,
        );
        let list = Rect::from_min_size(pos2(rect.left() + 8.0, rect.top() + 70.0), vec2(width - 16.0, list_h));
        match &raws {
            None => {
                let r = Rect::from_min_size(list.min + vec2(8.0, 4.0), vec2(list.width() - 16.0, 50.0));
                shimmer_card(ui, r);
            }
            Some(raws) if raws.is_empty() => {
                widgets::text(&p, list.center(), Align2::CENTER_CENTER, &Txt::new(tr("No raw captures in the raw captures folder yet."), 12.5).color(theme::fg_4()));
            }
            Some(raws) => {
                let mut lu = ui.new_child(UiBuilder::new().max_rect(list).id_salt("raws"));
                egui::ScrollArea::vertical().max_height(list_h).show(&mut lu, |ui| {
                    for r in raws {
                        let (row, resp) = ui.allocate_exact_size(vec2(list.width(), 56.0), if busy { Sense::hover() } else { Sense::click() });
                        let hover = anim::toggle(ctx, Id::unique(("raw-hover", &r.dir)), resp.hovered() && !busy, Spring::SNAPPY);
                        let mut p = ui.painter().clone();
                        if busy {
                            p.multiply_opacity(0.5);
                        }
                        p.rect_filled(row, theme::radius(12.0), theme::white(0.06 * hover));
                        let tile = Rect::from_min_size(pos2(row.left() + 12.0, row.center().y - 18.0), vec2(36.0, 36.0));
                        p.rect_filled(tile, theme::radius(10.0), theme::alpha(theme::accent(), 0.12));
                        widgets::icon(&p, tile.center(), icons::DOWNLOAD_SIMPLE, 16.0, theme::accent());
                        let x = tile.right() + 12.0;
                        widgets::text_truncated(
                            &p,
                            pos2(x, row.center().y - 9.0),
                            Align2::LEFT_CENTER,
                            &Txt::new(&r.name, 13.0).weight(weight::MEDIUM),
                            row.right() - x - 12.0,
                        );
                        // Facts, each its own text, with the same dots between them in every language.
                        let mut facts = vec![tr!("{count} frames", count = r.frames), format!("{}×{}", r.width, r.height)];
                        if r.depth_every > 0 {
                            facts.push(tr!("depth every {n}", n = r.depth_every));
                        }
                        if r.has_ground_truth {
                            facts.push(tr("ground truth").to_string());
                        }
                        let info = facts.join(" · ");
                        widgets::text_truncated(
                            &p,
                            pos2(x, row.center().y + 10.0),
                            Align2::LEFT_CENTER,
                            &Txt::new(info, 11.5).color(theme::fg_3()),
                            row.right() - x - 12.0,
                        );
                        if resp.clicked() {
                            start = Some(r.clone());
                        }
                        if !busy {
                            resp.on_hover_cursor(CursorIcon::PointingHand);
                        }
                    }
                });
            }
        }
    });
    if area.response.clicked_elsewhere() && !ctx.input(|i| i.pointer.interact_pos().is_some_and(|p| anchor.contains(p))) {
        close = true;
    }
    if let Some(r) = start {
        cx.ctl.import_raw_capture(r.dir.clone());
        cx.toasts.push(ctx, toast::Kind::Info, tr!("Importing {name}…", name = r.name));
        close = true;
    }
    if close {
        if let Some(i) = state.import.as_mut() {
            i.closing = true;
        }
    }
}

/// The detail's right column, what it is and what can be done with it, and the six facts on top of it.
const SIDE_W: f32 = 300.0;
const INFO_H: f32 = 16.0 * 2.0 + 6.0 * 22.0;
/// The detail's picture: its height, and the least that still holds the name and the close button.
const HEAD: f32 = 260.0;
const HEAD_LEAST: f32 = 84.0;

/// The detail's height on a page `page` high, and its picture's, when `body` is what the two columns under it need: everything stands
/// inside the panel. It grows with its columns; on a low window the picture gives way first, then the space around the panel.
fn detail_shape(page: f32, body: f32) -> (f32, f32) {
    let rest = body + 48.0;
    let height = (HEAD + rest).max(640.0).min(page - 64.0).max((HEAD_LEAST + rest).min(page - 24.0));
    (height, (height - rest).clamp(HEAD_LEAST, HEAD))
}

/// The four numbers of the detail: side by side where each one's words fit its tile, else two and two.
struct Stats {
    across: usize,
}

impl Stats {
    /// For a column `width` wide, each tile needing `tile`.
    fn of(width: f32, tile: f32) -> Self {
        Self { across: if tile <= (width - 36.0) / 4.0 { 4 } else { 2 } }
    }

    fn height(&self) -> f32 {
        if self.across == 4 { 78.0 } else { 78.0 * 2.0 + 12.0 }
    }

    /// The least height of the 3D view's picture under them.
    fn map_h(&self) -> f32 {
        if self.across == 4 { 238.0 } else { 188.0 }
    }

    fn tile(&self, column: Rect, i: usize) -> Rect {
        let w = (column.width() - 12.0 * (self.across - 1) as f32) / self.across as f32;
        let (x, y) = ((i % self.across) as f32, (i / self.across) as f32);
        Rect::from_min_size(column.min + vec2(x * (w + 12.0), y * 90.0), vec2(w, 78.0))
    }
}

fn detail(ctx: &egui::Context, cx: &mut Cx, state: &mut State, page: Rect) {
    let Some(d) = state.detail.as_mut() else { return };
    // A capture asked for before the list has come (from the menus around VRChat, a window just opened) waits for it: dropping it opened the page and not the capture.
    let Some(list) = state.sessions.as_ref() else { return };
    let Some(session) = list.iter().find(|s| s.dir == d.dir).cloned() else {
        state.detail = None;
        return;
    };
    // Asked for as "See it in 3D": its 3D view, where it has one.
    if std::mem::take(&mut d.view_waits) && session.reconstruction.is_some() {
        d.view = View::Splats;
    }
    let tex = match state.thumbs.get_mut(&d.dir) {
        Some(kept) => {
            // In use as long as the detail shows it, wherever the grid is scrolled.
            kept.used = anim::time(ctx);
            match &kept.thumb {
                Thumb::Ready(t) => Some(t.clone()),
                _ => None,
            }
        }
        None => None,
    };
    let id = Id::unique(("session-detail", d.serial));
    let target_w = (page.width() - 64.0).min(980.0);
    // What stands under the picture says how high the detail is: its two columns are laid out before it is drawn.
    let ruler = ctx.layer_painter(egui::LayerId::background());
    let made = cx.snap.run_of(&session.dir);
    let job = made.as_ref();
    if d.reconstructing && job.is_none() {
        // A new result: what can be asked about its wearer may have changed.
        d.wearer_row = None;
    }
    let offer = super::reconstruct_again::offer(&super::reconstruct_again::Facts::of_session(&session), cx.snap);
    // With or without the wearer (orbiters_core::picture::wearer_row), once there is a result to redo.
    let wearer = match offer {
        super::reconstruct_again::Offer::Start { .. } => *d.wearer_row.get_or_insert_with(|| orbiters_core::picture::wearer_row(&session.dir)),
        _ => None,
    };
    // What was done about the wearer, and a world that gave no depth, in their own words.
    let lines = session.reconstruction.as_ref().map(|r| [orbiters_core::picture::wearer_line(r), orbiters_core::picture::depth_line(r)]).unwrap_or_default();
    let lines: Vec<_> = lines.into_iter().flatten().map(|l| ruler.layout_job(Txt::new(l, 12.0).color(theme::fg_3()).line_height(17.0).job(SIDE_W - 8.0))).collect();
    // Made on another of the person's computers: a row that says which, and where one can be made, the lines that say so.
    let info_h = INFO_H + if session.reconstruction.as_ref().is_some_and(|r| r.computer.is_some()) { 22.0 } else { 0.0 };
    let side_h = info_h + 12.0 + d.where_h + 52.0 * (2.0 + wearer.is_some() as u8 as f32) + lines.iter().map(|l| l.size().y + 12.0).sum::<f32>() + 40.0;
    let stat_names = [tr("Duration"), tr("Frames"), tr("Keyframes"), tr_ctx("stat tile", "Depth frames")];
    let numbers = &session.manifest.stats;
    let decoded = tr!("{percent} decoded", percent = format::percent(numbers.strip_ok as f64, numbers.frames.max(1) as f64));
    // A name stands after its icon, what is said under a number from the tile's own edge (mini_stat).
    let width_of = |t: Txt| ruler.layout_job(t.job(f32::INFINITY)).size().x;
    let widest = stat_names.iter().map(|n| 32.0 + width_of(Txt::caps(n)) + 10.0).fold(24.0 + width_of(Txt::new(decoded.as_str(), 11.0)), f32::max);
    let stats = Stats::of(target_w - 48.0 - SIDE_W - 20.0, widest);
    let (target_h, head) = detail_shape(page.height(), side_h.max(stats.height() + 16.0 + stats.map_h()));
    // A run that starts or ends while it is open takes a row away or brings one: the detail follows, never jumps.
    let [target_h, head] = anim::spring_from(ctx, id.with("shape"), [target_h, head], [target_h, head], Spring::SNAPPY);
    let target = Rect::from_center_size(page.center(), vec2(target_w, target_h));
    // It is the card, on its way to its place and size and back; its picture and its name go with it.
    let frame = shared::window(ctx, id.with("window"), d.origin, None, target, 28.0, !d.closing);
    let rect = frame.rect;
    let mut close = false;
    let mut trash = false;
    let mut trim = false;
    let mut asked = false;
    let mut open_folder = false;
    let mut open_viewer = false;
    let mut open_export: Option<Rect> = None;
    let serial = state.serial + 1;
    // Escape and clicks outside go to the dialog first, when one asks (this frame closes it, not the detail).
    let asking = d.trim.is_some() || state.export.is_some() || d.again.is_some();

    // The whole window dims, sidebar and title bar included; a click anywhere but the title bar (which still moves,
    // minimises and closes the window) closes the detail.
    let window = ctx.content_rect();
    let catcher = Rect::from_min_max(pos2(window.left(), window.top() + crate::pages::TITLE_H), window.max);
    // While it closes, the page takes presses again.
    orbiters_ui::front::area(ctx, id, Order::Foreground, !d.closing).fixed_pos(catcher.min).interactable(!d.closing).show(ctx, |ui| {
        let (_, backdrop) = ui.allocate_exact_size(catcher.size(), Sense::click());
        if backdrop.clicked() && !rect.contains(backdrop.interact_pointer_pos().unwrap_or_default()) && !asking {
            close = true;
        }
        let page_p = ui.painter().with_clip_rect(window);
        let behind = orbiters_ui::glass::page(&page_p, id.with("glass"), window, theme::alpha(theme::ink_950(), 0.7 * frame.dim), frame.dim);
        let pane = frame.paint(&page_p, behind, theme::surface_strong(), None);
        let _words = theme::wear(&pane.tokens());
        // Laid out where it lands, moved with its middle.
        let at = target.translate(frame.shift);
        let mut cp = ui.painter().with_clip_rect(rect);
        cp.multiply_opacity(frame.content);
        let mut flight = frame.flight();
        flight.begin(ctx, cp.layer_id());
        let thumb = Rect::from_min_size(at.min, vec2(at.width(), head));
        let shade = [(0.0, Color32::TRANSPARENT), (0.6, theme::alpha(theme::ink_750(), 0.2)), (1.0, theme::ink_750())];
        shared_thumb(&mut flight, &cp, thumb, [28.0, 28.0, 0.0, 0.0], tex.as_ref(), 1.0, &shade);
        flight.text(
            NAME,
            &cp,
            pos2(thumb.left() + 24.0, thumb.bottom() - 40.0),
            Align2::LEFT_CENTER,
            &Txt::new(title(&session), 26.0).weight(weight::SEMIBOLD).tracking(-0.015),
            thumb.width() - 48.0,
        );
        let ident = session.manifest.world.as_ref().and_then(|w| w.id.clone()).unwrap_or_else(|| session.dir.display().to_string());
        widgets::text_truncated(
            &cp,
            pos2(thumb.left() + 24.0, thumb.bottom() - 16.0),
            Align2::LEFT_CENTER,
            &Txt::new(ident, 11.5).mono().color(theme::fg_3()),
            thumb.width() - 48.0,
        );

        let mut cu = ui.new_child(UiBuilder::new().max_rect(at).id_salt(("detail-body", d.serial)));
        cu.set_clip_rect(rect.intersect(ui.clip_rect()));
        cu.multiply_opacity(frame.content);
        let close_r = Rect::from_min_size(pos2(thumb.right() - 16.0 - 36.0, thumb.top() + 16.0), vec2(36.0, 36.0));
        if IconButton::new(icons::X, mark("Close")).size(36.0, 18.0).backdrop(theme::black(0.4)).show_at(&mut cu, close_r).clicked() {
            close = true;
        }

        // Body: stats and the path on the left, details and actions on the right.
        let body = Rect::from_min_max(pos2(at.left() + 24.0, thumb.bottom() + 24.0), pos2(at.right() - 24.0, at.bottom() - 24.0));
        let main = Rect::from_min_max(body.min, pos2(body.right() - SIDE_W - 20.0, body.bottom()));
        let side = Rect::from_min_max(pos2(main.right() + 20.0, body.top()), body.max);
        let st = &session.manifest.stats;
        let minis = [
            (icons::CLOCK, format::duration(st.duration_s), None),
            (
                icons::STACK,
                format::integer(st.frames as f64),
                Some(decoded),
            ),
            (icons::CUBE, format::integer(st.keyframes as f64), None),
            (icons::CPU, format::integer(st.depth_frames as f64), None),
        ];
        for (i, ((glyph, value, sub), label)) in minis.iter().zip(stat_names).enumerate() {
            mini_stat(&cp, stats.tile(main, i), glyph, label, value, sub.as_deref(), false);
        }
        let map = Rect::from_min_max(pos2(main.left(), main.top() + stats.height() + 16.0), main.max);
        // A run of this session starting brings its progress up.
        if job.is_some() && !d.reconstructing {
            d.view = View::Splats;
        }
        d.reconstructing = job.is_some();
        let splats = job.is_some() || session.reconstruction.is_some();
        if !splats {
            d.view = View::Path;
        }
        match d.view {
            View::Path => {
                let points = d.trail.poll().cloned().unwrap_or_default();
                trail::show(
                    &cu,
                    map,
                    id.with("trail"),
                    &trail::Trail {
                        points: &points,
                        heading: None,
                        live: false,
                        empty_text: if d.trail.running() { tr("Reading the camera path…") } else { tr("No camera path in this session") },
                    },
                );
            }
            View::Splats => {
                let tex = preview(ctx, d, &session);
                splats_view(&cu, map, tex.as_ref(), session.reconstruction.as_ref(), job, cx.snap.away(&session.dir).as_ref(), pause_why(cx.snap));
                // Its first picture opens too while it sharpens (batch 1231).
                let first = session.reconstruction.is_none() && job.is_some_and(|j| j.first);
                if ((session.reconstruction.is_some() && job.is_none()) || first) && cx.gpu.is_some() {
                    let r = Rect::from_min_size(pos2(map.left() + 10.0, map.top() + 12.0), vec2(124.0, 36.0));
                    if Button::new(tr("View in 3D"))
                        .icon(icons::CUBE_FOCUS)
                        .variant(Variant::Glass)
                        .size(widgets::Size::Sm)
                        .width(r.width())
                        .show_at(&mut cu, r)
                        .clicked()
                    {
                        open_viewer = true;
                    }
                }
            }
        }
        if splats {
            let bar = Rect::from_min_max(pos2(map.left() + 10.0, map.top() + 10.0), pos2(map.right() - 10.0, map.top() + 50.0));
            let mut bu = cu.new_child(UiBuilder::new().max_rect(bar).layout(egui::Layout::right_to_left(egui::Align::Min)).id_salt("view-switch"));
            let options = [SegOption::new(View::Path, tr("Path")), SegOption::new(View::Splats, tr("Splats"))];
            // Over the picture its track lets a bright one through, and the other view's name is not readable: dark under it, as
            // the button beside it.
            if d.view == View::Splats {
                let track = Rect::from_min_max(pos2(bar.right() - widgets::segmented_width(&bu, &options, true).min(bar.width()), bar.top()), pos2(bar.right(), bar.top() + 36.0));
                bu.painter().rect_filled(track, theme::radius(18.0), theme::ink_900());
            }
            widgets::segmented(&mut bu, "view", &mut d.view, &options, true);
        }

        let c = &session.manifest.capture;
        let mut rows = vec![
            (tr("Captured"), super::local_time(&session.manifest.created_utc)),
            (tr("Source"), if c.source_name.is_empty() { c.source.clone() } else { c.source_name.clone() }),
            (tr("Resolution"), if c.width > 0 { format!("{}×{}", c.width, c.height) } else { "–".into() }),
            (
                tr("Quality"),
                match c.quality {
                    StorageQuality::Lossless => tr("lossless").to_string(),
                    StorageQuality::High => tr("high").to_string(),
                    StorageQuality::Compact => tr("compact").to_string(),
                },
            ),
            (tr("Size"), format::bytes(session.size_bytes as f64)),
            (tr("Format"), tr!("session v{version} · contracts {contracts}", version = session.manifest.version, contracts = session.manifest.contracts_version)),
        ];
        // Made on another of the person's computers: which.
        rows.extend(session.reconstruction.as_ref().and_then(|r| r.computer.clone()).map(|computer| (tr("3D view made on"), computer)));
        let info = Rect::from_min_size(side.min, vec2(side.width(), info_h));
        widgets::card(&cp, info, 16.0);
        for (i, (k, v)) in rows.iter().enumerate() {
            let y = info.top() + 16.0 + 11.0 + i as f32 * 22.0;
            widgets::text(&cp, pos2(info.left() + 16.0, y), Align2::LEFT_CENTER, &Txt::new(*k, 12.5).color(theme::fg_3()));
            widgets::text_truncated(&cp, pos2(info.right() - 16.0, y), Align2::RIGHT_CENTER, &Txt::new(v, 12.5), info.width() - 132.0);
        }
        let mut y = info.bottom() + 12.0;
        let full = |y: f32| Rect::from_min_size(pos2(side.left(), y), vec2(side.width(), 40.0));
        // Reduced to its 3D view (or being): nothing left to reconstruct from.
        let cleaning = cx.snap.cleanup.as_ref().and_then(|j| j.of(&session.dir));
        let view_only = session.reconstruction.is_some() && (session.trimmed || cleaning == Some(false));
        let queued = cx.snap.reconstruct_queue.contains(&session.dir);
        let recording = cx.snap.capture.state != crate::state::CaptureState::Idle && cx.snap.capture.session_dir.as_ref() == Some(&session.dir);
        if view_only && job.is_none() && !queued {
            storage::view_only(&cp, full(y), cleaning.is_some());
        } else {
            use super::reconstruct_again::{self as again, Offer};
            match offer {
                Offer::Running { .. } => {
                    if Button::new(offer.label()).icon(icons::X).width(side.width()).show_at(&mut cu, full(y)).clicked() {
                        cx.ctl.stop_reconstruction();
                    }
                }
                Offer::Paused { why, .. } => {
                    if Button::new(offer.label()).icon(icons::X).variant(Variant::Secondary).hint(why).width(side.width()).show_at(&mut cu, full(y)).clicked() {
                        cx.ctl.stop_reconstruction();
                    }
                }
                Offer::Away { .. } => {
                    if Button::new(offer.label()).icon(icons::X).variant(Variant::Secondary).width(side.width()).show_at(&mut cu, full(y)).clicked() {
                        cx.ctl.unqueue_reconstruction(session.dir.clone());
                    }
                }
                Offer::Waiting { hint } => {
                    if Button::new(offer.label()).icon(icons::X).variant(Variant::Secondary).hint(hint).width(side.width()).show_at(&mut cu, full(y)).clicked() {
                        cx.ctl.unqueue_reconstruction(session.dir.clone());
                    }
                }
                Offer::Start { again: replaces } | Offer::Blocked { again: replaces, .. } => {
                    let blocked = match offer {
                        Offer::Blocked { reason, .. } => Some(reason),
                        _ => None,
                    };
                    let mut b = Button::new(offer.label())
                        .icon(icons::MAGIC_WAND)
                        .variant(if replaces { Variant::Secondary } else { Variant::Primary })
                        .enabled(blocked.is_none())
                        .width(side.width());
                    if let Some(h) = blocked.or(again::note(session.manifest.stats.depth_frames == 0)) {
                        b = b.hint(h);
                    }
                    if b.show_at(&mut cu, full(y)).clicked() && blocked.is_none() {
                        // What a finished run takes is asked first; the run shows in Splats once it goes.
                        d.again = again::press(ctx, cx, &session.dir, &title(&session), None, full(y));
                        d.view = View::Splats;
                    }
                }
            }
        }
        y += 52.0;
        // Where its first 3D view is made, on one line, with the other ways.
        d.where_h = 0.0;
        if session.reconstruction.is_none() && !view_only {
            let mut wu = cu.new_child(UiBuilder::new().max_rect(Rect::from_min_max(pos2(side.left() + 4.0, y - 4.0), side.max)).id_salt("made-where"));
            if super::reconstruct_again::where_row(&mut wu, cx, &session.dir, offer) {
                d.where_h = wu.min_rect().bottom() + 12.0 - y;
                y += d.where_h;
            }
        }
        if let Some(row) = wearer {
            let b = Button::new(row.label()).icon(if row.takes_out() { icons::USER_MINUS } else { icons::USER_PLUS }).variant(Variant::Ghost).width(side.width()).id_salt("wearer-row").hint(if row.takes_out() {
                tr("A new 3D view with the avatar you wore taken out: what stood behind it comes from other frames, where they saw it. Anyone touching your avatar comes out with it")
            } else {
                tr("A new 3D view with the avatar you wore left in it")
            });
            if b.show_at(&mut cu, full(y)).clicked() {
                match (orbiters_core::picture::WearerChoice { take_out: row.takes_out() }).save(&session.dir) {
                    Ok(()) => {
                        d.again = super::reconstruct_again::press(ctx, cx, &session.dir, &title(&session), None, full(y));
                        d.view = View::Splats;
                        d.wearer_row = None;
                    }
                    Err(e) => {
                        cx.run(ctx, Err(e));
                    }
                }
            }
            y += 52.0;
        }
        for line in lines {
            let h = line.size().y;
            cu.painter().galley(pos2(side.left() + 4.0, y), line, theme::fg_3());
            y += h + 12.0;
        }
        // Send to Mixer, and beside it Export… (what its 3D view shows, as a file for other tools).
        let ready = session.reconstruction.is_some() && job.is_none();
        let mut export = Button::new(tr("Export…")).icon(icons::UPLOAD_SIMPLE).enabled(ready).id_salt("detail-export");
        export = export.hint(if session.reconstruction.is_none() {
            tr("Reconstruct first: the file holds its splats")
        } else {
            tr("Saves what its 3D view shows as an SPZ, GLB or PLY file, for a VRChat splat world, Unity, SuperSplat, Cesium or Blender")
        });
        let export_w = export.desired_width(&cu);
        let send_r = Rect::from_min_size(pos2(side.left(), y), vec2(side.width() - 8.0 - export_w, 40.0));
        let export_r = Rect::from_min_max(pos2(send_r.right() + 8.0, y), pos2(side.right(), y + 40.0));
        let mut send = Button::new(tr("Send to Mixer")).icon(icons::SPARKLE).enabled(ready).width(send_r.width());
        if session.reconstruction.is_none() {
            send = send.hint(tr("Reconstruct first: Mixer gets the splats"));
        }
        if send.show_at(&mut cu, send_r).clicked() {
            cx.ctl.send_to_mixer(session.dir.clone(), title(&session));
        }
        if export.width(export_r.width()).show_at(&mut cu, export_r).clicked() && ready {
            open_export = Some(export_r);
        }
        y += 52.0;
        let bin = Rect::from_min_size(pos2(side.right() - 40.0, y), vec2(40.0, 40.0));
        // Its capture files can go, its 3D view staying (when nothing else needs them now).
        let can_trim = session.reconstruction.is_some() && session.capture_bytes > 0 && !view_only && job.is_none() && !queued && !recording;
        if d.confirm_trash {
            let w = 104.0;
            let r = Rect::from_min_size(pos2(side.right() - w, y), vec2(w, 40.0));
            let k = anim::spring_from(ctx, id.with("confirm"), [0.9], [1.0], Spring::SNAPPY)[0];
            let mut bu = cu.new_child(UiBuilder::new().max_rect(side).id_salt("confirm"));
            bu.multiply_opacity(((k - 0.9) * 10.0).clamp(0.0, 1.0));
            let cancel = Rect::from_min_size(pos2(side.left(), y), vec2(side.width() - w - 8.0, 40.0));
            if Button::new(tr("Cancel")).variant(Variant::Ghost).width(cancel.width()).id_salt("trash-cancel").show_at(&mut bu, cancel).clicked() {
                d.confirm_trash = false;
            }
            if Button::new(tr("Confirm"))
                .icon(icons::TRASH)
                .variant(Variant::Danger)
                .width(w)
                .confirm_at(&mut bu, Rect::from_center_size(r.center(), r.size() * k))
            {
                trash = true;
            }
        } else {
            if can_trim {
                let keep = Rect::from_min_size(pos2(side.left(), y), vec2(side.width() - 96.0, 40.0));
                let hint = tr!("Deletes its capture files ({size}) for good; the splats stay", size = format::bytes(session.capture_bytes as f64));
                if Button::new(tr("Keep only the 3D view")).icon(icons::BROOM).width(keep.width()).hint(&hint).show_at(&mut cu, keep).clicked() {
                    d.trim = Some(TrimDialog::new(ctx, session.dir.clone(), serial));
                    asked = true;
                }
                let folder = Rect::from_min_size(pos2(bin.left() - 48.0, y), vec2(40.0, 40.0));
                if IconButton::new(icons::FOLDER_OPEN, mark("Open folder")).size(40.0, 17.0).show_at(&mut cu, folder).clicked() {
                    open_folder = true;
                }
            } else {
                let open_r = Rect::from_min_size(pos2(side.left(), y), vec2(side.width() - 48.0, 40.0));
                if Button::new(tr("Open folder")).icon(icons::FOLDER_OPEN).width(open_r.width()).show_at(&mut cu, open_r).clicked() {
                    open_folder = true;
                }
            }
            if widgets::activated_fresh(&IconButton::new(icons::TRASH, mark("Move to the recycle bin")).size(40.0, 17.0).danger().show_at(&mut cu, bin)) {
                d.confirm_trash = true;
            }
        }
        shared::Flight::end(ctx, cp.layer_id());
        frame.finish(&page_p);
        // Asked before anything goes, over the whole detail.
        if let Some(dialog) = d.trim.as_mut() {
            match storage::trim_dialog(ui, dialog, rect, session.capture_bytes) {
                Some(true) => {
                    trim = true;
                    d.trim = None;
                }
                Some(false) => d.trim = None,
                None => {}
            }
        }
    });
    if let Some(a) = d.again.as_mut() {
        if !a.show(ctx, cx) {
            d.again = None;
        }
    }
    if frame.closed {
        // (Drawn once more on its card, which draws itself from the next frame on.)
        state.detail = None;
        return;
    }
    if asked {
        // A dialog of its own each time (its entrance plays again).
        state.serial = serial;
    }
    if trim {
        state.clean_up(cx, vec![session.dir.clone()], Vec::new(), anim::time(ctx));
    }
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) && !asking && !trim {
        close = true;
    }
    if let Some(origin) = open_export {
        state.export = Some(super::splat_export::Export::open(ctx, &session.dir, &title(&session), origin));
    }
    if open_viewer {
        if let Some(gpu) = cx.gpu {
            let integrated = super::splats::on_integrated(cx);
            state.viewer = Some(super::splats::Viewer::open(ctx, gpu, &session.dir, title(&session), integrated));
        }
    }
    if open_folder {
        let r = controller::open_path(&session.dir);
        cx.run(ctx, r);
    }
    if trash {
        // Gone at once; the library reload brings it back if the recycle bin refused it.
        cx.ctl.trash_session(session.dir.clone());
        if let Some(l) = state.sessions.as_mut() {
            l.retain(|s| s.dir != session.dir);
        }
        state.thumbs.remove(&session.dir);
        state.shown = None;
        state.detail = None;
        return;
    }
    if close {
        if let Some(d) = state.detail.as_mut() {
            d.closing = true;
        }
    }
}

/// Whether one of a row's labels does not fit beside its icon in a box `width` wide: the whole row then has plain ones, without icons.
pub(super) fn minis_tight<'a>(p: &egui::Painter, width: f32, mut labels: impl Iterator<Item = &'a str>) -> bool {
    labels.any(|label| p.layout_job(Txt::caps(label).job(f32::INFINITY)).size().x > width - 32.0 - 10.0)
}

pub(super) fn mini_stat(p: &egui::Painter, r: Rect, glyph: &str, label: &str, value: &str, sub: Option<&str>, tight: bool) {
    widgets::frame(p, r, 16.0, theme::surface_soft());
    if tight {
        widgets::text_truncated(p, pos2(r.left() + 12.0, r.top() + 20.0), Align2::LEFT_CENTER, &Txt::new(label, 10.5).color(theme::fg_3()), r.width() - 16.0);
    } else {
        widgets::icon(p, pos2(r.left() + 19.0, r.top() + 20.0), glyph, 14.0, theme::fg_4());
        widgets::text(p, pos2(r.left() + 32.0, r.top() + 20.0), Align2::LEFT_CENTER, &Txt::caps(label));
    }
    widgets::text_truncated(p, pos2(r.left() + 12.0, r.top() + 44.0), Align2::LEFT_CENTER, &Txt::new(value, 18.0).weight(weight::SEMIBOLD), r.width() - 24.0);
    if let Some(sub) = sub {
        widgets::text_truncated(p, pos2(r.left() + 12.0, r.top() + 64.0), Align2::LEFT_CENTER, &Txt::new(sub, 11.0).color(theme::fg_3()), r.width() - 24.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A lent run says what it waits for: the end of VR with or without VRChat, or VRChat on a screen; nothing of the kind while it may go on
    /// beside play, and a run of the person's own is not held by VR without VRChat.
    #[test]
    fn a_paused_lent_run_says_what_it_waits_for() {
        use crate::made_on::made_up;
        let dir = std::path::PathBuf::from("C:/Lent/in-studio");
        let says = |vrchat: bool, vr: bool, beside: bool, lent: bool| {
            let mut s = crate::state::Snapshot::new(Default::default());
            made_up::with_helpers(&mut s);
            if lent {
                made_up::job(&mut s, &dir, true, orbiters_device_reconstruct::State::Paused, 400);
            }
            (s.vrchat.running, s.steamvr.running) = (vrchat, vr);
            s.settings.devices.accept_during_play = beside;
            s.settings.reconstruct_while_playing = orbiters_core::settings::WhilePlaying::GraphicsCard;
            let mut job = crate::state::ReconstructionJob::new(dir.clone(), false);
            job.paused = true;
            s.reconstruction = Some(job);
            (pause_why(&s), pause_short(&s))
        };
        let vr = ("It continues once you leave VR, or once the headset has been off a minute.", "continues once you leave VR");
        let game = ("VRChat is running. It continues once VRChat closes or the headset has been off a minute.", "continues when VRChat closes");
        let soon = ("It continues in a moment.", "continues in a moment");
        assert_eq!(says(false, true, false, true), vr);
        assert_eq!(says(true, true, false, true), vr);
        assert_eq!(says(true, false, false, true), game);
        assert_eq!(says(false, false, false, true), soon);
        assert_eq!(says(false, true, true, true), soon);
        assert_eq!(says(false, true, false, false), soon);
    }

    /// The last row of buttons hung over the detail's lower edge once the column had a row more (batch 1236).
    #[test]
    fn the_details_columns_stand_inside_it_at_every_height() {
        for page in (656..1500).step_by(7).map(|h| h as f32) {
            for body in (332..=500).step_by(4).map(|h| h as f32) {
                let (height, head) = detail_shape(page, body);
                assert!(height - head - 48.0 >= body - 0.01, "page {page}, columns {body}: {height}, picture {head}");
                assert!(height <= page - 24.0 && (HEAD_LEAST..=HEAD).contains(&head), "page {page}, columns {body}: {height}, picture {head}");
            }
        }
        assert_eq!(detail_shape(900.0, 332.0), (640.0, 260.0), "as it was where it all fits");
    }

    /// A name longer than its tile ran into the next one in a narrow window.
    #[test]
    fn the_details_numbers_go_two_and_two_when_a_name_does_not_fit() {
        for width in [366.0f32, 380.0, 612.0] {
            for name in [30.0f32, 60.0, 90.0, 120.0] {
                let s = Stats::of(width, 32.0 + name + 10.0);
                let column = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 400.0));
                let tiles: Vec<Rect> = (0..4).map(|i| s.tile(column, i)).collect();
                for (i, t) in tiles.iter().enumerate() {
                    assert!(32.0 + name <= t.width() && column.expand(0.01).contains_rect(*t) && t.bottom() <= s.height() + 0.01, "{width} {name} {t:?}");
                    assert!(tiles[i + 1..].iter().all(|o| !o.shrink(0.1).intersects(*t)));
                }
            }
        }
        assert_eq!(Stats::of(612.0, 132.0).across, 4, "a wide window keeps them side by side");
    }

    /// Night PAGES-UI-C2: a list that lands after a finished clean-up settles it, wherever the page takes it in: the
    /// page took it before the library could, the clean-up stayed "settled but unanswered", and the folder was read
    /// again at every frame.
    #[test]
    fn a_list_after_a_finished_clean_up_settles_it() {
        let ctx = egui::Context::default();
        let mut state = State::default();
        state.pending.ask(&[], &[PathBuf::from("Z:/orbiters-test/gone")], 0.0);
        assert!(state.pending.settled(None, 100.0), "done by the service: the library is read again");
        state.list = Job::spawn(&ctx, Vec::new);
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while state.sessions.is_none() {
            assert!(std::time::Instant::now() < until);
            state.take_list(None, 100.0);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(!state.pending.settled(None, 100.0), "that reading answered it: not read again");
        assert!(state.pending.is_empty());
    }

    /// PAGES-UI-15: the list read at the page's first frame is the one Manage captures shows, when nothing changed since; it is
    /// read again for a new version of the library, another folder or another visit.
    #[test]
    fn manage_captures_does_not_read_the_list_a_second_time() {
        let ctx = egui::Context::default();
        let mut state = State::default();
        let dir = std::env::temp_dir().join("orbiters-test-no-sessions-here");
        state.read_list_for(&ctx, (1, dir.clone(), 1));
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while state.sessions.is_none() {
            assert!(std::time::Instant::now() < until);
            state.take_list(None, 0.0);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        state.read_list_for(&ctx, (1, dir.clone(), 1));
        assert!(!state.list.running(), "the same library, folder and visit: not read again");
        for key in [(2, dir.clone(), 1), (2, dir.join("other"), 1), (2, dir.join("other"), 2)] {
            state.read_list_for(&ctx, key.clone());
            assert!(state.list.running(), "{key:?}: read again");
            state.read_list_for(&ctx, key);
        }
    }
}
