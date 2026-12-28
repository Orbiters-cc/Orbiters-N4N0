//! Explore groups (b1215/groups): from Home's Groups section, a graph of VRChat groups in Home's place, as the website's
//! presence graph draws its servers (`/admin`, Discord servers), in N4N0's own look.
//!
//! - **Friends' groups**: a node a group a friend shows, as large as how many friends are in it; the person's own groups
//!   are rings, the ones new to them filled, so those stand out. A link is the friends two groups share; the colours are
//!   the communities the links make (`orbiters_core::group_explore::communities`).
//! - **Time spent**: the groups whose instances the person spent time in (this computer's history), as large as the time.
//! - A press on a node opens its details on the right: what it is, which friends are in it, the time spent, and Join or
//!   Request to join as VRChat allows.
//!
//! - **2D or 3D** (batch 1233, row 26): the same graph in the plane or in space ([`space`]), as chosen beside the views and
//!   remembered (`Settings::groups_graph_3d`).
//!
//! - **Where the groups stand** (batch 1260): by the friends they share, or in steps of their size, their last post or the time spent,
//!   as chosen over the graph and remembered (`group_explore::placement`). The dots glide from one to the other.
//! - A dot large enough has its group's picture on it.
//!
//! The graph is what the service kept (`controller::groups::explore`): the friends read so far, said so ("237 of 1,104
//! friends read"). It is built and settled on a thread of its own, eased into place once, and then still: nothing is drawn
//! again until something changes or the person moves it.
mod space;

use super::{failure_text, Kind, State};
use crate::controller::groups::{Failure, Reply, Request};
use crate::pages::Cx;
use egui::{pos2, vec2, Align2, Color32, CursorIcon, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use crate::pages::graph3d::gpu::{self, Canvas, Mark};
use crate::worlds::Picture;
use orbiters_core::group_explore::placement::{self, Cluster, Placement, Step};
use orbiters_core::group_explore::{self as gx, Found, Graph, Input, View};
use orbiters_i18n::{mark, tr};
use orbiters_ui::anim;
use orbiters_ui::icons;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::{paint, popup, widgets};
use std::collections::HashMap;
use std::sync::{mpsc, Arc};

/// The graph's input is asked again this often while the page shows (the crawl adds friends): nothing is drawn when it did
/// not change.
const ASK_AGAIN: f64 = 30.0;
/// While the crawl reads, asked this often: its words, its bar and its last steps come with each answer (b1216/shell [9]).
const ASK_WHILE_READING: f64 = 10.0;
/// The graph is built again at most this often while the crawl adds friends: it eases into place each time.
const REBUILD_EVERY: f64 = 30.0;
/// The crawl's last steps shown: on the empty card, and over the graph's corner.
const STEPS_SHOWN: usize = 5;
const STEPS_OVER_GRAPH: usize = 3;
/// The ease from the last positions to the new ones.
const EASE: f64 = 0.45;
/// From one placement to another: far for many dots, so slower.
const GLIDE: f64 = 0.95;
/// A dot of this radius (points) has room for its group's picture, and so many do at once: the largest.
const PICTURE_FROM: f32 = 8.0;
const PICTURES: usize = 160;
const PANE_W: f32 = 340.0;
const MIN_ZOOM: f32 = 0.08;
const MAX_ZOOM: f32 = 6.0;
/// The website's eight community colours (its dark and light steps), then "other".
const DARK: [Color32; 8] = [rgb(0x39, 0x87, 0xe5), rgb(0xd9, 0x59, 0x26), rgb(0x19, 0x9e, 0x70), rgb(0xc9, 0x85, 0x00), rgb(0xd5, 0x51, 0x81), rgb(0x00, 0x83, 0x00), rgb(0x90, 0x85, 0xe9), rgb(0xe6, 0x67, 0x67)];
const LIGHT: [Color32; 8] = [rgb(0x2a, 0x78, 0xd6), rgb(0xeb, 0x68, 0x34), rgb(0x1b, 0xaf, 0x7a), rgb(0xed, 0xa1, 0x00), rgb(0xe8, 0x7b, 0xa4), rgb(0x00, 0x83, 0x00), rgb(0x4a, 0x3a, 0xa7), rgb(0xe3, 0x49, 0x48)];

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

fn dark_look() -> bool {
    let c = theme::ink_950();
    (c.r() as u32 + c.g() as u32 + c.b() as u32) < 384
}

pub(in crate::pages) fn community_color(c: u32) -> Color32 {
    let set = if dark_look() { &DARK } else { &LIGHT };
    set.get(c as usize).copied().unwrap_or_else(|| if dark_look() { rgb(0x6f, 0x6e, 0x68) } else { rgb(0xa3, 0xa2, 0x9b) })
}

/// A graph settled for one view, with what it was built from.
struct Shown {
    input: Arc<Input>,
    graph: Graph,
    /// Places in the plane and in space: empty until that one was shown.
    pos: Vec<[f32; 2]>,
    pos3: Vec<gx::space::P3>,
    /// The same by the friends the groups share, whatever placement is on show; and the steps of the one that is.
    home: Vec<[f32; 2]>,
    home3: Vec<gx::space::P3>,
    steps: Vec<Cluster>,
    /// In space: what of it is what.
    solid: space::Body,
    /// Each node's neighbours (node indexes).
    near: Vec<Vec<u32>>,
    max: f32,
    /// The radius over which a node's label always shows (the 15 largest).
    label_floor: f32,
    /// Where each node was before the last rebuild, and when the ease began.
    from: Option<(Vec<[f32; 2]>, f64)>,
    from3: Option<(Vec<gx::space::P3>, f64)>,
    /// How long that ease takes.
    ease: f64,
}

/// How far an ease that takes `seconds` is, `since` it began: out of its place softly and into the new one.
fn eased(now: f64, since: f64, seconds: f64) -> f32 {
    let t = ((now - since) / seconds).clamp(0.0, 1.0) as f32;
    if seconds > EASE { t * t * t * (t * (t * 6.0 - 15.0) + 10.0) } else { 1.0 - (1.0 - t).powi(4) }
}

impl Shown {
    fn place(&self, i: usize, now: f64) -> [f32; 2] {
        let to = self.pos[i];
        match self.from.as_ref().map(|(from, at)| (from[i], eased(now, *at, self.ease))) {
            Some((from, t)) if t < 1.0 => [from[0] + (to[0] - from[0]) * t, from[1] + (to[1] - from[1]) * t],
            _ => to,
        }
    }
    fn place3(&self, i: usize, now: f64) -> gx::space::P3 {
        let to = self.pos3[i];
        match self.from3.as_ref().map(|(from, at)| (from[i], eased(now, *at, self.ease))) {
            Some((from, t)) if t < 1.0 => [0, 1, 2].map(|k| from[k] + (to[k] - from[k]) * t),
            _ => to,
        }
    }
    fn moves(&self, now: f64, solid: bool) -> bool {
        let since = if solid { self.from3.as_ref().map(|f| f.1) } else { self.from.as_ref().map(|f| f.1) };
        since.is_some_and(|at| now - at < self.ease)
    }
    /// The groups take their places of `by`.
    fn stand(&mut self, by: Placement) {
        self.steps = placement::clusters(&self.input, &self.graph, by, crate::controller::unix_ms() as i64 / 1000);
        if by == Placement::Shared {
            (self.pos, self.pos3) = (self.home.clone(), self.home3.clone());
            self.solid = space::Body::of(&self.graph, &self.pos3);
        } else {
            let (flat, deep) = placement::places(&self.graph, &self.steps);
            self.pos = if self.home.is_empty() { Vec::new() } else { flat };
            self.pos3 = if self.home3.is_empty() { Vec::new() } else { deep };
            self.solid = space::Body::placed(&self.graph, &self.pos3);
        }
    }
}

struct Built {
    serial: u64,
    view: View,
    input: Arc<Input>,
    graph: Graph,
    pos: Vec<[f32; 2]>,
    pos3: Vec<gx::space::P3>,
}

/// What the details pane knows of a group.
enum Detail {
    Reading,
    Ready(Box<Found>),
    Failed(Failure),
}

pub(crate) struct Explore {
    pub view: View,
    input: Option<Arc<Input>>,
    asked: Option<f64>,
    failed: Option<Failure>,
    shown: Option<Shown>,
    building: Option<(u64, mpsc::Receiver<Built>)>,
    serial: u64,
    /// The graph's point at the stage's centre, and points per graph unit.
    center: Vec2,
    zoom: f32,
    fitted: bool,
    /// The selected group's id (it survives a rebuild).
    pub selected: Option<String>,
    hover: Option<usize>,
    focus: Option<u32>,
    details: HashMap<String, Detail>,
    joining: Option<String>,
    said: Option<String>,
    /// The screenshot review: made up, built at once, nothing asked. Said so on the page.
    staged: bool,
    /// In 3D; `None` until the settings were read.
    solid: Option<bool>,
    space: space::Space,
    /// Where the groups stand; `None` until the settings were read.
    by: Option<Placement>,
    /// The 2D view it glides from, and since when, once the placement changed.
    view_from: Option<(Vec2, f32, f64)>,
    /// The groups' pictures, once one is to show.
    canvas: Option<Canvas>,
    /// The account's folder, where the 3D graph's places are kept between openings.
    folder: Option<std::path::PathBuf>,
    /// The input changed since the graph was built, and when it was built last (the crawl adds friends every few seconds).
    stale: bool,
    rebuilt: f64,
}

impl Default for Explore {
    fn default() -> Self {
        Self { view: View::Friends, input: None, asked: None, failed: None, shown: None, building: None, serial: 0, center: Vec2::ZERO, zoom: 1.0, fitted: false, selected: None, hover: None, focus: None, details: HashMap::new(), joining: None, said: None, staged: false, solid: None, space: Default::default(), by: None, view_from: None, canvas: None, folder: None, stale: false, rebuilt: f64::NEG_INFINITY }
    }
}

impl Explore {
    /// Answers of the service for this page.
    pub(super) fn answer(&mut self, ctx: &egui::Context, kind: Kind, reply: Reply) {
        match (kind, reply) {
            (Kind::Explore, Reply::Explore(input)) => {
                self.failed = None;
                // What the crawl says comes with every answer; the graph is built again only when what it is of changed
                // (b1216/shell: the "next in" seconds alone rebuilt and re-settled it at every ask).
                if self.input.as_deref().is_none_or(|old| !same_graph(old, &input)) {
                    self.stale = true;
                }
                self.input = Some(Arc::new(*input));
                self.rebuild_if_due(ctx);
            }
            (Kind::Explore, Reply::Failed(f)) => self.failed = Some(f),
            (Kind::ExploreGroup(id), Reply::Found(found)) => {
                self.details.insert(id, Detail::Ready(found));
            }
            (Kind::ExploreGroup(id), Reply::Failed(f)) => {
                self.details.insert(id, Detail::Failed(f));
            }
            (Kind::Join(id), Reply::Joined { status, .. }) => {
                self.joining = None;
                if let Some(Detail::Ready(found)) = self.details.get_mut(&id) {
                    found.membership = status.clone();
                }
                let requested = status == "requested"; // i18n: not shown (VRChat's state)
                self.said = Some(if requested { tr("Your request to join was sent.").to_string() } else { tr("You joined the group.").to_string() });
            }
            (Kind::Join(_), Reply::Failed(f)) => {
                self.joining = None;
                self.said = Some(failure_text(f));
            }
            _ => {}
        }
    }

    /// Builds the graph again when its input changed: at once while nothing (or an empty graph) shows, otherwise at most
    /// every [`REBUILD_EVERY`].
    fn rebuild_if_due(&mut self, ctx: &egui::Context) {
        if !self.stale {
            return;
        }
        let now = anim::time(ctx);
        let empty = self.shown.as_ref().is_none_or(|s| s.graph.nodes.is_empty());
        if empty || self.staged || now - self.rebuilt >= REBUILD_EVERY {
            self.rebuild(ctx);
        } else {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(REBUILD_EVERY - (now - self.rebuilt)));
        }
    }

    /// Builds the graph of the view on a thread of its own (at once when staged).
    fn rebuild(&mut self, ctx: &egui::Context) {
        let Some(input) = self.input.clone() else { return };
        self.stale = false;
        self.rebuilt = anim::time(ctx);
        self.serial += 1;
        let (serial, view) = (self.serial, self.view);
        // The same groups keep their places.
        let start: HashMap<u32, [f32; 2]> = match &self.shown {
            Some(s) if s.graph.view == view => {
                let by_id: HashMap<&str, u32> = input.groups.iter().enumerate().map(|(i, g)| (g.id.as_str(), i as u32)).collect();
                s.graph.nodes.iter().zip(&s.home).filter_map(|(n, p)| by_id.get(s.input.groups[n.group as usize].id.as_str()).map(|i| (*i, *p))).collect()
            }
            _ => HashMap::new(),
        };
        let solid = self.solid();
        // In space the same, and from the last opening when it was not shown yet.
        let mut start3: HashMap<String, gx::space::P3> = match &self.shown {
            Some(s) if solid && s.graph.view == view => s.graph.nodes.iter().zip(&s.home3).map(|(n, p)| (s.input.groups[n.group as usize].id.clone(), *p)).collect(),
            _ => HashMap::new(),
        };
        let folder = self.folder.clone();
        let work = move || {
            let graph = gx::build(&input, view);
            if !solid {
                let pos = gx::layout(&graph, &start);
                return Built { serial, view, input, graph, pos, pos3: Vec::new() };
            }
            if let Some(folder) = folder.as_deref().filter(|_| start3.is_empty()) {
                start3 = space::kept(folder, view);
            }
            let by_index: HashMap<u32, gx::space::P3> = graph.nodes.iter().filter_map(|n| Some((n.group, *start3.get(&input.groups[n.group as usize].id)?))).collect();
            let pos3 = gx::space::layout(&graph, &by_index);
            if let Some(folder) = folder.as_deref().filter(|_| by_index.len() < graph.nodes.len()) {
                space::keep(folder, view, graph.nodes.iter().zip(&pos3).map(|(n, p)| (input.groups[n.group as usize].id.clone(), *p)).collect());
            }
            Built { serial, view, input, graph, pos: Vec::new(), pos3 }
        };
        if self.staged {
            let built = work();
            self.take_built(ctx, built);
            return;
        }
        let (tx, rx) = mpsc::channel();
        let ctx2 = ctx.clone();
        let working = crate::pages::Working::begin();
        let _ = std::thread::Builder::new().name("groups-graph".into()).spawn(move || {
            let _working = working;
            let _ = tx.send(work());
            ctx2.request_repaint();
        });
        self.building = Some((serial, rx));
    }

    fn solid(&self) -> bool {
        self.solid == Some(true)
    }

    /// Whether the graph on show has places in the space asked for.
    fn has_places(&self) -> bool {
        self.shown.as_ref().is_some_and(|s| if self.solid() { s.home3.len() } else { s.home.len() } == s.graph.nodes.len())
    }

    fn take_built(&mut self, ctx: &egui::Context, mut b: Built) {
        if b.serial != self.serial || b.view != self.view {
            return;
        }
        // The other space's places of the very same graph are kept: going back and forth lays nothing out again.
        if let Some(s) = self.shown.as_mut().filter(|s| s.graph.view == b.view && Arc::ptr_eq(&s.input, &b.input)) {
            if b.pos.is_empty() { b.pos = s.home.clone() } else { b.pos3 = s.home3.clone() }
        }
        let n = b.graph.nodes.len();
        let mut near = vec![Vec::new(); n];
        for l in &b.graph.links {
            near[l.a as usize].push(l.b);
            near[l.b as usize].push(l.a);
        }
        let max = b.graph.nodes.iter().map(|x| x.weight).fold(0.0f32, f32::max);
        let mut radii: Vec<f32> = b.graph.nodes.iter().map(|x| gx::radius(x.weight, max)).collect();
        radii.sort_by(|a, b| b.total_cmp(a));
        let label_floor = radii.get(14.min(radii.len().saturating_sub(1))).copied().unwrap_or(0.0);
        let refit = self.shown.as_ref().is_none_or(|s| s.graph.view != b.view);
        let was = self.shown.take().filter(|s| s.graph.view == b.view && !self.staged && anim::is_live(ctx));
        let mut shown = Shown { input: b.input, graph: b.graph, pos: Vec::new(), pos3: Vec::new(), home: b.pos, home3: b.pos3, steps: Vec::new(), solid: space::Body::of(&Graph::default(), &[]), near, max, label_floor, from: None, from3: None, ease: EASE };
        shown.stand(self.by());
        // From where the same groups were, when the graph was on show already.
        if let Some(s) = was {
            let now = anim::time(ctx);
            let before: HashMap<&str, usize> = s.graph.nodes.iter().enumerate().map(|(i, node)| (s.input.groups[node.group as usize].id.as_str(), i)).collect();
            let of = |k: usize| before.get(shown.input.groups[shown.graph.nodes[k].group as usize].id.as_str()).copied();
            let from = (!s.pos.is_empty() && !shown.pos.is_empty()).then(|| (shown.pos.iter().enumerate().map(|(k, p)| of(k).map_or(*p, |i| s.place(i, now))).collect(), now));
            let from3 = (!s.pos3.is_empty() && !shown.pos3.is_empty()).then(|| (shown.pos3.iter().enumerate().map(|(k, p)| of(k).map_or(*p, |i| s.place3(i, now))).collect(), now));
            (shown.from, shown.from3) = (from, from3);
        }
        self.shown = Some(shown);
        self.hover = None;
        if refit {
            self.fitted = false;
            self.focus = None;
        }
        ctx.request_repaint();
    }

    fn by(&self) -> Placement {
        self.by.unwrap_or_default()
    }

    /// The groups go to their places of `by`, from where they are.
    pub(super) fn arrange(&mut self, ctx: &egui::Context, by: Placement) {
        self.by = Some(by);
        let (now, live) = (anim::time(ctx), anim::is_live(ctx));
        self.view_from = (live && self.fitted).then_some((self.center, self.zoom, now));
        self.fitted = false;
        self.focus = None;
        if let Some(s) = &mut self.shown {
            let from: Vec<_> = (0..s.pos.len()).map(|i| s.place(i, now)).collect();
            let from3: Vec<_> = (0..s.pos3.len()).map(|i| s.place3(i, now)).collect();
            s.stand(by);
            s.ease = GLIDE;
            (s.from, s.from3) = (live.then_some((from, now)), live.then_some((from3, now)));
        }
        ctx.request_repaint();
    }

    /// Pictures of the page, the bench: made-up ones.
    pub(super) fn stand_in_pictures(&mut self, ctx: &egui::Context, of: crate::worlds::StandIn) {
        self.canvas.get_or_insert_with(|| Canvas::new(ctx, None, 1024)).stand_in(of);
    }

    fn fit(&mut self, stage: Rect, keep: impl Fn(&gx::Node) -> bool) {
        let Some(s) = &self.shown else { return };
        let mut b = Rect::NOTHING;
        for (node, p) in s.graph.nodes.iter().zip(&s.pos).filter(|(n, _)| keep(n)) {
            let r = gx::radius(node.weight, s.max);
            b = b.union(Rect::from_center_size(pos2(p[0], p[1]), Vec2::splat(r * 2.0)));
        }
        if !b.is_positive() {
            return;
        }
        self.center = b.center().to_vec2();
        self.zoom = (0.9 * (stage.width() / b.width().max(1.0)).min(stage.height() / b.height().max(1.0))).clamp(MIN_ZOOM, MAX_ZOOM);
    }
}

/// A group's small picture, as the canvas asks for it.
fn picture_of(scope: &crate::controller::vrchat_data::Scope, url: &str) -> Picture {
    Picture::Profile { scope: scope.clone(), url: url.to_string(), user: None }
}

/// The pictures of the dots that have room for one (their radius at least [`PICTURE_FROM`]), the largest first.
fn pictured(s: &Shown, scope: &crate::controller::vrchat_data::Scope, dots: impl Iterator<Item = (usize, f32)>) -> Vec<(usize, Picture)> {
    let icon = |i: usize| s.input.groups[s.graph.nodes[i].group as usize].icon_url.as_str();
    let mut large: Vec<(usize, f32)> = dots.filter(|(i, r)| *r >= PICTURE_FROM && !icon(*i).is_empty()).collect();
    large.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    large.truncate(PICTURES);
    large.into_iter().map(|(i, _)| (i, picture_of(scope, icon(i)))).collect()
}

/// The page's entry from Home's section.
pub(super) fn open(state: &mut State) {
    state.end_flow();
    state.explore = Some(Explore::default());
}

/// The screenshot review's graph: made up (said so on the page), built at once.
pub(super) fn stage(ctx: &egui::Context, state: &mut State, input: Input, view: View, selected: Option<&str>, found: Option<Found>, solid: bool) {
    let mut e = Explore { staged: true, solid: Some(solid), view, asked: Some(f64::MAX), ..Default::default() };
    e.answer(ctx, Kind::Explore, Reply::Explore(Box::new(input)));
    e.selected = selected.map(str::to_string);
    if let (Some(id), Some(f)) = (selected, found) {
        e.details.insert(id.to_string(), Detail::Ready(Box::new(f)));
    }
    state.staged = true;
    state.explore = Some(e);
}

/// Whether two inputs make the same graph (what the crawl says aside).
fn same_graph(a: &Input, b: &Input) -> bool {
    a.groups == b.groups && a.friends == b.friends && a.mine == b.mine && a.time == b.time
}

/// Seconds as hours and minutes, short.
fn duration(seconds: i64) -> String {
    let m = (seconds / 60).max(1);
    if m < 60 {
        orbiters_i18n::tr!("{minutes} min", minutes = m)
    } else {
        orbiters_i18n::tr!("{hours} h", hours = orbiters_i18n::grouped((m as f64 / 60.0).round() as u64))
    }
}

pub(in crate::pages) fn thousands(n: usize) -> String {
    orbiters_i18n::grouped(n as u64)
}

pub(super) fn show(ui: &mut Ui, cx: &mut Cx, state: &mut State) {
    let ctx = ui.ctx().clone();
    let Some(mut e) = state.explore.take() else { return };
    let Some(scope) = state.scope.clone() else {
        state.explore = Some(e);
        return;
    };
    let now = anim::time(&ctx);
    if e.solid.is_none() {
        e.solid = Some(cx.snap.settings.groups_graph_3d);
        e.folder = folder(&scope);
    }
    if e.by.is_none() {
        e.by = Some(cx.snap.settings.groups_graph_placement);
    }
    // Asked when opened and again now and then while it shows (what the crawl added since).
    let again = if e.input.as_ref().is_some_and(|i| i.crawl.busy()) { ASK_WHILE_READING } else { ASK_AGAIN };
    if !e.staged && !state.held && e.asked.is_none_or(|at| now - at >= again) && !state.jobs.running(&Kind::Explore) {
        e.asked = Some(now);
        state.jobs.ask(&ctx, cx.ctl, &scope, Kind::Explore, Request::Explore);
    }
    if !e.staged {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(again));
    }
    e.rebuild_if_due(&ctx);
    if let Some((serial, rx)) = &e.building {
        if let Ok(b) = rx.try_recv() {
            let _ = serial;
            e.building = None;
            e.take_built(&ctx, b);
        }
    }
    let full = ui.max_rect();
    let area = Rect::from_min_max(pos2(full.left() + 32.0, full.top() + cx.top + 8.0), pos2(full.right() - 24.0, full.bottom() - 24.0));
    let p = ui.painter().clone();
    let mut back = false;
    // Back, the title and the view.
    if widgets::Button::new(tr("Home")).icon(icons::ARROW_LEFT).variant(widgets::Variant::Ghost).size(widgets::Size::Sm).id_salt("explore-back").show_at(ui, Rect::from_min_size(area.min, vec2(96.0, 32.0))).clicked() {
        back = true;
    }
    let title_y = area.top() + 56.0;
    widgets::text(&p, pos2(area.left(), title_y), Align2::LEFT_CENTER, &Txt::new(orbiters_ui::retro::caps(tr("Explore groups")), 26.0).weight(weight::SEMIBOLD).tracking(-0.01));
    let options = [widgets::SegOption::new(View::Friends, tr("Friends' groups")), widgets::SegOption::new(View::Time, tr("Time spent"))];
    let seg_w = widgets::segmented_width(ui, &options, false);
    let seg = Rect::from_min_size(pos2(area.right() - seg_w, title_y - 20.0), vec2(seg_w, 40.0));
    let mut view = e.view;
    let changed = ui.scope_builder(egui::UiBuilder::new().max_rect(seg), |ui| widgets::segmented(ui, "explore-view", &mut view, &options, false)).inner;
    if changed && view != e.view {
        e.view = view;
        e.selected = None;
        e.rebuild(&ctx);
    }
    // In the plane or in space, remembered.
    let options = [widgets::SegOption::new(false, tr("2D")), widgets::SegOption::new(true, tr("3D"))];
    let seg_w = widgets::segmented_width(ui, &options, false);
    let seg = Rect::from_min_size(pos2(seg.left() - 12.0 - seg_w, title_y - 20.0), vec2(seg_w, 40.0));
    let mut solid = e.solid();
    if ui.scope_builder(egui::UiBuilder::new().max_rect(seg), |ui| widgets::segmented(ui, "explore-space", &mut solid, &options, false)).inner && solid != e.solid() {
        e.solid = Some(solid);
        e.fitted = false;
        if !e.staged {
            cx.ctl.patch_settings(serde_json::json!({ "groups_graph_3d": solid }));
        }
        if !e.has_places() {
            e.rebuild(&ctx);
        }
    }
    // Where the groups stand, remembered.
    let items: Vec<popup::Item> = Placement::ALL.iter().map(|b| popup::Item::new(placement_name(*b))).collect();
    let wide = Placement::ALL.iter().map(|b| widgets::text_size(ui, &Txt::new(placement_name(*b), 13.0).weight(weight::MEDIUM)).x).fold(0.0f32, f32::max) + 52.0;
    let room = seg.left() - 12.0 - area.left() - widgets::text_size(ui, &Txt::new(orbiters_ui::retro::caps(tr("Explore groups")), 26.0).weight(weight::SEMIBOLD)).x - 24.0;
    // (Beside the title where there is room for it, else at the right of the line under it.)
    let at = if room >= wide { Rect::from_min_size(pos2(seg.left() - 12.0 - wide, title_y - 18.0), vec2(wide, 36.0)) } else { Rect::from_min_size(pos2(area.right() - wide, title_y + 26.0), vec2(wide, 32.0)) };
    let by = e.by();
    if let Some(k) = popup::dropdown(ui, "explore-placement", at, placement_name(by), &items, Placement::ALL.iter().position(|b| *b == by), true) {
        let chosen = Placement::ALL[k];
        if chosen != by {
            e.arrange(&ctx, chosen);
            if !e.staged {
                cx.ctl.patch_settings(serde_json::json!({ "groups_graph_placement": chosen }));
            }
        }
    }
    let line_w = if room >= wide { area.width() } else { area.width() - wide - 16.0 };
    // What the graph is of, and how far the crawl is.
    let line = status_line(&e);
    widgets::text_truncated(&p, pos2(area.left(), title_y + 32.0), Align2::LEFT_CENTER, &Txt::new(line, 13.0).color(theme::fg_3()), line_w);
    // The communities, a chip each (the largest first), and the key to rings and fills.
    let chips_top = title_y + 52.0;
    let chips_h = legend(ui, &mut e, Rect::from_min_size(pos2(area.left(), chips_top), vec2(area.width(), 30.0)));
    let body = Rect::from_min_max(pos2(area.left(), chips_top + chips_h + 12.0), area.max);
    let pane = e.selected.is_some() && e.shown.is_some();
    let stage = if pane { Rect::from_min_max(body.min, pos2(body.right() - PANE_W - 16.0, body.bottom())) } else { body };
    graph(ui, cx, &mut e, &scope, stage, now);
    // How far the crawl is, over the graph's corner while it reads (the empty card says it in its middle).
    if e.view == View::Friends && e.shown.as_ref().is_some_and(|s| !s.graph.nodes.is_empty()) {
        if let Some(input) = e.input.clone().filter(|i| i.crawl.busy()) {
            let w = (stage.width() - 96.0).min(380.0);
            let h = crawl_height(&input, STEPS_OVER_GRAPH);
            let block = Rect::from_min_size(pos2(stage.left() + 32.0, stage.bottom() - 30.0 - h), vec2(w, h));
            // A plate under it, so the words read over the nodes (a window's card: no VR frame rule applies here).
            let plate = block.expand2(vec2(16.0, 13.0));
            let p = ui.painter_at(stage);
            let pane = orbiters_ui::glass::pane_over(&p, egui::Id::unique("explore-crawl-glass"), plate, 14.0, theme::alpha(theme::surface_strong(), 0.95));
            pane.outline(&p, plate, theme::squircle(14.0));
            let _words = theme::wear(&pane.tokens());
            // The plate takes the pointer: no drag of the graph or node hover through it.
            ui.interact(plate, egui::Id::new("explore-crawl-plate"), Sense::hover());
            crawl_block(ui, cx, &input, block, STEPS_OVER_GRAPH);
        }
    }
    if pane {
        let rect = Rect::from_min_max(pos2(stage.right() + 16.0, body.top()), body.max);
        details(ui, cx, state, &mut e, &scope, rect);
    }
    if back || (ui.input(|i| i.key_pressed(egui::Key::Escape)) && e.selected.is_none()) {
        state.explore = None;
        return;
    }
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        e.selected = None;
    }
    state.explore = Some(e);
}

fn status_line(e: &Explore) -> String {
    let Some(input) = &e.input else { return tr("Reading what this computer keeps…").to_string() };
    let p = input.progress;
    let mut parts = Vec::new();
    if e.staged {
        parts.push(tr("Made-up groups for this picture").to_string());
    }
    match e.view {
        View::Friends => {
            if p.friends > 0 && p.read >= p.friends {
                parts.push(orbiters_i18n::tr!("All {total} friends read", total = thousands(p.friends)));
            } else {
                parts.push(orbiters_i18n::tr!("{read} of {total} friends read", read = thousands(p.read), total = thousands(p.friends)));
            }
            if p.hidden > 0 {
                parts.push(orbiters_i18n::tr!("{n} show no groups", n = thousands(p.hidden)));
            }
        }
        View::Time => {
            let total: i64 = input.time.iter().map(|(_, s)| s).sum();
            parts.push(orbiters_i18n::tr!("{time} in {n} groups' instances, from this computer's history", time = duration(total), n = thousands(input.time.len())));
        }
    }
    if let Some(s) = &e.shown {
        parts.push(orbiters_i18n::tr!("{n} groups", n = thousands(s.graph.nodes.len())));
        if s.graph.left_out > 0 {
            parts.push(orbiters_i18n::tr!("{n} smaller ones left out", n = thousands(s.graph.left_out)));
        }
    }
    parts.join(" · ")
}

/// The communities' chips and the key; the height used.
fn legend(ui: &mut Ui, e: &mut Explore, row: Rect) -> f32 {
    let Some(s) = &e.shown else { return 0.0 };
    let p = ui.painter().clone();
    // The key: a ring is a group the person is in, a fill one new to them.
    let mut x = row.left();
    let cy = row.center().y;
    if s.graph.view == View::Friends {
        p.circle_filled(pos2(x + 6.0, cy), 5.0, community_color(0));
        x += 16.0;
        x = widgets::text(&p, pos2(x, cy), Align2::LEFT_CENTER, &Txt::new(tr("New to you"), 12.5).color(theme::fg_2())).right() + 14.0;
        p.circle_stroke(pos2(x + 6.0, cy), 4.5, Stroke::new(2.0, community_color(0)));
        x += 16.0;
        x = widgets::text(&p, pos2(x, cy), Align2::LEFT_CENTER, &Txt::new(tr("Your groups"), 12.5).color(theme::fg_2())).right() + 22.0;
    }
    let mut pressed = None;
    for (i, c) in s.graph.communities.iter().enumerate().take(6).filter(|(_, c)| c.size > 1) {
        let top = &s.input.groups[s.graph.nodes[c.top as usize].group as usize];
        let name = if top.name.is_empty() { tr("Unnamed group").to_string() } else { top.name.clone() };
        let label = format!("{name}  {}", thousands(c.size));
        let w = (widgets::text_size(ui, &Txt::new(&label, 12.5).weight(weight::SEMIBOLD)).x + 34.0).min(220.0);
        if x + w > row.right() {
            break;
        }
        let rect = Rect::from_min_size(pos2(x, row.top()), vec2(w, 28.0));
        let resp = ui.interact(rect, ui.scope_id().with(("explore-community", i)), Sense::click());
        let on = e.focus == Some(i as u32);
        let fill = if on { theme::alpha(theme::accent(), 0.2) } else if resp.hovered() { theme::alpha(theme::fg_3(), 0.24) } else { theme::alpha(theme::fg_3(), 0.14) };
        p.rect_filled(rect, 14.0, orbiters_ui::retro::chosen(fill, f32::from(on)));
        p.circle_filled(pos2(rect.left() + 14.0, rect.center().y), 5.0, community_color(i as u32));
        widgets::text_truncated(&p, pos2(rect.left() + 26.0, rect.center().y), Align2::LEFT_CENTER, &Txt::new(&label, 12.5).weight(weight::SEMIBOLD).color(theme::fg_2()), w - 34.0);
        if resp.clicked() {
            pressed = Some(i as u32);
        }
        resp.on_hover_cursor(CursorIcon::PointingHand);
        x = rect.right() + 6.0;
    }
    if let Some(c) = pressed {
        e.focus = if e.focus == Some(c) { None } else { Some(c) };
        e.selected = None;
        // (In another placement they are all over it: only brought out.)
        if e.by() == Placement::Shared {
            e.fitted = false;
        }
    }
    30.0
}

/// A placement's name.
fn placement_name(by: Placement) -> &'static str {
    match by {
        Placement::Shared => tr("By friends in common"),
        Placement::Size => tr("By size"),
        Placement::LastPost => tr("By last post"),
        Placement::TimeSpent => tr("By time spent"),
    }
}

/// What the groups of a step have in common.
fn step_name(step: Step) -> String {
    let n = |v: u32| thousands(v as usize);
    match step {
        Step::Members(0, to) => orbiters_i18n::tr!("Under {n} members", n = n(to)),
        Step::Members(from, 0) => orbiters_i18n::tr!("{n} members or more", n = n(from)),
        Step::Members(from, to) => orbiters_i18n::tr!("{from} to {to} members", from = n(from), to = n(to - 1)),
        Step::PostedWithin(0) => tr("Posted over a year ago").to_string(),
        Step::PostedWithin(7) => tr("Posted this week").to_string(),
        Step::PostedWithin(365) => tr("Posted this year").to_string(),
        Step::PostedWithin(days) => orbiters_i18n::tr!("Posted in the last {n} days", n = days),
        Step::NeverPosted => tr("No post").to_string(),
        Step::Hours(0, to) => orbiters_i18n::tr!("Under {n} h there", n = n(to)),
        Step::Hours(from, 0) => orbiters_i18n::tr!("Over {n} h there", n = n(from)),
        Step::Hours(from, to) => orbiters_i18n::tr!("{from} to {to} h there", from = n(from), to = n(to)),
        Step::NeverThere => tr("No time there, as far as this computer knows").to_string(),
        Step::Unknown => tr("Not known yet").to_string(),
    }
}

/// A step's name and how many groups it has, over its disc or ball whose top is at `top`; where it is drawn.
fn step_label(ui: &Ui, p: &egui::Painter, stage: Rect, top: Pos2, c: &Cluster) -> Option<Rect> {
    let name = step_name(c.step);
    let count = thousands(c.nodes.len());
    let (a, b) = (Txt::new(&name, 13.0).weight(weight::SEMIBOLD), Txt::new(&count, 12.5).color(theme::fg_3()));
    let (wa, wb) = (widgets::text_size(ui, &a).x.min(330.0), widgets::text_size(ui, &b).x);
    let r = Rect::from_center_size(top - vec2(0.0, 18.0), vec2(wa + wb + 26.0, 24.0));
    // At the stage's edge it stays whole while its groups are on it.
    let inside = stage.shrink(8.0);
    if !inside.expand(40.0).intersects(r) || r.width() > inside.width() {
        return None;
    }
    let r = r.translate(vec2((inside.left() - r.left()).max(0.0) + (inside.right() - r.right()).min(0.0), (inside.top() - r.top()).max(0.0)));
    p.rect_filled(r, 12.0, theme::alpha(theme::ink_950(), 0.7));
    widgets::text_truncated(p, pos2(r.left() + 10.0, r.center().y), Align2::LEFT_CENTER, &a, wa);
    widgets::text(p, pos2(r.right() - 10.0, r.center().y), Align2::RIGHT_CENTER, &b);
    Some(r)
}

fn graph(ui: &mut Ui, cx: &mut Cx, e: &mut Explore, scope: &crate::controller::vrchat_data::Scope, stage: Rect, now: f64) {
    let p = ui.painter_at(stage);
    let pane = orbiters_ui::surface::pane(&p, stage, theme::CARD_RADIUS, theme::surface());
    // (Its line comes last, over what reaches its edge.)
    let line = |p: &egui::Painter| pane.outline(p, stage, theme::squircle(theme::CARD_RADIUS));
    let _words = theme::wear(&pane.tokens());
    let empty = e.shown.as_ref().is_some_and(|s| s.graph.nodes.is_empty());
    let Some(_) = e.shown.as_ref().filter(|_| empty || e.has_places()) else {
        let text = match (&e.failed, &e.input) {
            (Some(f), _) => failure_text(*f),
            (None, None) => tr("Reading what this computer keeps…").to_string(),
            (None, Some(_)) if e.building.is_some() => tr("Arranging the groups…").to_string(),
            _ => tr("Arranging the groups…").to_string(),
        };
        widgets::text(&p, stage.center(), Align2::CENTER_CENTER, &Txt::new(text, 14.0).color(theme::fg_3()));
        line(&p);
        return;
    };
    // Nothing read yet while the crawl works: what it does, how far it is and its last steps, in the card's middle
    // (b1216/shell [9]: "0 of 223 friends read" over an empty card looked dead).
    if empty && e.view == View::Friends {
        if let Some(input) = e.input.clone().filter(|i| i.crawl.busy()) {
            let w = (stage.width() - 80.0).min(460.0);
            let h = 34.0 + crawl_height(&input, STEPS_SHOWN);
            let block = Rect::from_center_size(stage.center(), vec2(w, h));
            widgets::text(&p, pos2(block.left(), block.top() + 10.0), Align2::LEFT_CENTER, &Txt::new(tr("Reading your friends' groups"), 16.0).weight(weight::SEMIBOLD));
            crawl_block(ui, cx, &input, Rect::from_min_max(pos2(block.left(), block.top() + 34.0), block.max), STEPS_SHOWN);
            line(&p);
            return;
        }
    }
    if empty {
        let text = match e.view {
            View::Friends => tr("No friend's groups are read yet. N4N0 reads them slowly, a friend every few seconds, while it runs: the graph grows here."),
            View::Time => tr("This computer's history has no time in a group's instance yet."),
        };
        let galley = ui.painter().layout(text.to_string(), theme::font(14.0, weight::REGULAR), theme::fg_3(), (stage.width() - 80.0).min(520.0));
        p.galley(stage.center() - galley.size() / 2.0, galley, theme::fg_3());
        line(&p);
        return;
    }
    if e.solid() {
        space::show(ui, cx, e, scope, stage, now);
        line(&p);
        return;
    }
    if !e.fitted {
        let focus = e.focus;
        e.fit(stage.shrink(24.0), |n| focus.is_none_or(|c| n.community == c));
        e.fitted = true;
    }
    // Pan by dragging, zoom with the wheel about the pointer.
    let resp = ui.interact(stage, ui.scope_id().with("explore-graph"), Sense::click_and_drag());
    let pointer = resp.hover_pos();
    let scrolls = pointer.is_some() && ui.input(|i| (i.smooth_scroll_delta.y + i.zoom_delta().ln() * 200.0).abs() > 0.01);
    // The view glides with the dots, and is the person's as soon as they move it.
    let (to, scale) = (e.center, e.zoom);
    let glide = e.view_from.map(|(center, zoom, at)| (center, zoom, eased(now, at, GLIDE))).filter(|g| g.2 < 1.0);
    if let Some((center, zoom, t)) = glide {
        (e.center, e.zoom) = (center + (to - center) * t, (zoom.ln() + (scale.ln() - zoom.ln()) * t).exp());
        ui.ctx().request_repaint();
    }
    if resp.dragged() || scrolls {
        e.view_from = None;
    }
    if resp.dragged() {
        e.center -= resp.drag_delta() / e.zoom;
    }
    if let Some(at) = pointer {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y + i.zoom_delta().ln() * 200.0);
        if scroll.abs() > 0.01 {
            let before = e.center + (at - stage.center()) / e.zoom;
            e.zoom = (e.zoom * (scroll * 0.0025).exp()).clamp(MIN_ZOOM, MAX_ZOOM);
            e.center = before - (at - stage.center()) / e.zoom;
        }
    }
    let (center, zoom) = (e.center, e.zoom);
    match (glide, e.view_from) {
        (Some(_), Some(_)) => (e.center, e.zoom) = (to, scale),
        (None, Some(_)) => e.view_from = None,
        _ => {}
    }
    let s = e.shown.as_ref().unwrap();
    // Eased into place once after a rebuild or in another placement, then still.
    let pos: Vec<Pos2> = (0..s.pos.len()).map(|i| { let q = s.place(i, now); stage.center() + (vec2(q[0], q[1]) - center) * zoom }).collect();
    if s.moves(now, false) {
        ui.ctx().request_repaint();
    }
    let dots: Vec<(usize, f32)> = (0..pos.len()).map(|i| (i, (gx::radius(s.graph.nodes[i].weight, s.max) * zoom).max(1.6))).filter(|(i, r)| stage.expand(*r).contains(pos[*i])).collect();
    let live = anim::is_live(ui.ctx());
    let wanted = pictured(s, scope, dots.into_iter());
    let canvas = e.canvas.get_or_insert_with(|| Canvas::new(ui.ctx(), Some(cx.ctl.clone()), 1024));
    let (faces, coming) = canvas.faces(now, live, &wanted);
    if coming {
        ui.ctx().request_repaint();
    }
    let radius = |i: usize| (gx::radius(s.graph.nodes[i].weight, s.max) * zoom).max(1.6);
    // The node under the pointer.
    let hit = pointer.and_then(|at| {
        pos.iter().enumerate().filter(|(i, q)| q.distance(at) <= radius(*i) + 5.0).min_by(|a, b| a.1.distance(at).total_cmp(&b.1.distance(at))).map(|(i, _)| i)
    });
    e.hover = hit;
    if hit.is_some() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let selected = e.selected.as_deref().and_then(|id| s.graph.nodes.iter().position(|n| s.input.groups[n.group as usize].id == id));
    let anchor = hit.or(selected);
    let near: Option<&Vec<u32>> = anchor.map(|a| &s.near[a]);
    let lit = |i: usize| match (anchor, near) {
        (Some(a), Some(n)) => i == a || n.contains(&(i as u32)),
        _ => e.focus.is_none_or(|c| s.graph.nodes[i].community == c),
    };
    // The marks: the links under the dots, each dot its picture on it.
    let mut marks: Vec<Mark> = Vec::with_capacity(s.graph.links.len() + pos.len() + 1);
    let ink = theme::fg_3();
    let at = |i: usize| -> [f32; 2] { (pos[i] - stage.min).into() };
    // (By another measure than the friends they share, links would only cross it.)
    let placed = e.by() != Placement::Shared;
    for l in &s.graph.links {
        let (a, b) = (l.a as usize, l.b as usize);
        let on = match anchor {
            Some(x) => a == x || b == x,
            None => lit(a) && lit(b),
        };
        if (placed && (anchor.is_none() || !on)) || !stage.intersects(Rect::from_two_pos(pos[a], pos[b])) {
            continue;
        }
        let same = s.graph.nodes[a].community == s.graph.nodes[b].community;
        let alpha = if on { if anchor.is_some() { 0.75 } else if same { 0.32 } else { 0.14 } } else { 0.04 };
        let color = theme::alpha(if same { community_color(s.graph.nodes[a].community) } else { ink }, alpha).to_array();
        let half = if anchor.is_some() && on { 0.8 } else { 0.4 };
        marks.push(Mark { a: at(a), b: at(b), size: [half; 2], color: [color; 2], kind: gpu::LINK, ..Default::default() });
    }
    let ground = theme::surface();
    for (i, node) in s.graph.nodes.iter().enumerate() {
        let r = radius(i);
        if !stage.expand(r).contains(pos[i]) {
            continue;
        }
        let a = if lit(i) { 1.0 } else { 0.14 };
        let color = [theme::alpha(community_color(node.community), a).to_array(), theme::alpha(ground, a).to_array()];
        // The person's own: a ring, so what is new to them stands out.
        let kind = if node.mine && s.graph.view == View::Friends { gpu::FLAT_RING } else { gpu::FLAT };
        marks.push(Mark { a: at(i), size: [r, 1.2], color, kind, face: faces.get(&i).copied().unwrap_or_default(), ..Default::default() });
        if Some(i) == selected {
            marks.push(Mark { a: at(i), size: [r + 4.75, 2.5], color: [theme::fg().to_array(); 2], kind: gpu::HALO, ..Default::default() });
        }
    }
    if let Some(canvas) = &e.canvas {
        canvas.draw(&p, stage, theme::CARD_RADIUS, 0.0, marks);
    }
    line(&p);
    // Labels, largest first, never over one already drawn.
    let mut order: Vec<usize> = (0..s.graph.nodes.len()).filter(|i| stage.contains(pos[*i])).collect();
    order.sort_by(|a, b| (Some(*b) == anchor).cmp(&(Some(*a) == anchor)).then(s.graph.nodes[*b].weight.total_cmp(&s.graph.nodes[*a].weight)));
    let mut placed: Vec<Rect> = s
        .steps
        .iter()
        .filter_map(|c| step_label(ui, &p, stage, stage.center() + (vec2(c.centre[0], c.centre[1] - c.radius) - center) * zoom, c))
        .collect();
    for i in order.into_iter().take(400) {
        let show = Some(i) == anchor
            || match near {
                Some(n) => n.len() <= 24 && n.contains(&(i as u32)),
                None => (gx::radius(s.graph.nodes[i].weight, s.max) >= s.label_floor || zoom > 2.2) && lit(i),
            };
        if !show {
            continue;
        }
        let g = &s.input.groups[s.graph.nodes[i].group as usize];
        let name = if g.name.is_empty() { tr("Unnamed group").to_string() } else { g.name.clone() };
        let txt = Txt::new(&name, 12.0).weight(weight::SEMIBOLD).color(theme::fg());
        let size = widgets::text_size(ui, &txt);
        let w = size.x.min(180.0);
        let box_ = Rect::from_min_size(pos2(pos[i].x - w / 2.0 - 4.0, pos[i].y + radius(i) + 3.0), vec2(w + 8.0, size.y + 2.0));
        if placed.iter().any(|b| b.intersects(box_)) {
            continue;
        }
        placed.push(box_);
        p.rect_filled(box_, 6.0, theme::alpha(ground, 0.78));
        widgets::text_truncated(&p, box_.center(), Align2::CENTER_CENTER, &txt, w);
    }
    // The hovered node's tip: its name and weight.
    if let (Some(i), Some(at)) = (hit, pointer) {
        if Some(i) != selected {
            tip(ui, &p, stage, at, s, i);
        }
    }
    let press = resp.clicked().then_some(hit);
    let (zoom_by, fit) = zoom_row(ui, stage);
    if let Some(f) = zoom_by {
        e.zoom = (e.zoom * f).clamp(MIN_ZOOM, MAX_ZOOM);
    }
    if fit {
        e.focus = None;
        e.fitted = false;
        ui.ctx().request_repaint();
    }
    if let Some(hit) = press {
        let s = e.shown.as_ref().unwrap();
        e.selected = hit.map(|i| s.input.groups[s.graph.nodes[i].group as usize].id.clone());
        e.said = None;
    }
}

fn name_of(s: &Shown, i: usize) -> String {
    let g = &s.input.groups[s.graph.nodes[i].group as usize];
    if g.name.is_empty() { tr("Unnamed group").to_string() } else { g.name.clone() }
}

/// The pointed at group's tip: its name and weight.
fn tip(ui: &Ui, p: &egui::Painter, stage: Rect, at: Pos2, s: &Shown, i: usize) {
    let node = &s.graph.nodes[i];
    let sub = match s.graph.view {
        View::Friends => orbiters_i18n::tr!("{n} of your friends", n = node.friends.len()),
        View::Time => duration(node.seconds),
    };
    let name = name_of(s, i);
    let a = Txt::new(&name, 12.5).weight(weight::SEMIBOLD);
    let b = Txt::new(&sub, 12.0).color(theme::fg_3());
    let w = widgets::text_size(ui, &a).x.max(widgets::text_size(ui, &b).x).min(240.0) + 20.0;
    let mut tip = Rect::from_min_size(at + vec2(12.0, 12.0), vec2(w, 44.0));
    if tip.right() > stage.right() - 8.0 {
        tip = tip.translate(vec2(-w - 24.0, 0.0));
    }
    if tip.bottom() > stage.bottom() - 8.0 {
        tip = tip.translate(vec2(0.0, -68.0));
    }
    p.rect_filled(tip, 12.0, theme::alpha(theme::ink_800(), 0.96));
    widgets::text_truncated(&p, pos2(tip.left() + 10.0, tip.top() + 14.0), Align2::LEFT_CENTER, &a, w - 20.0);
    widgets::text_truncated(&p, pos2(tip.left() + 10.0, tip.top() + 31.0), Align2::LEFT_CENTER, &b, w - 20.0);
}

/// Where the zoom's buttons stand.
pub(in crate::pages) fn zoom_place(stage: Rect) -> Rect {
    Rect::from_min_size(pos2(stage.right() - 12.0 - 3.0 * 36.0 - 12.0, stage.bottom() - 48.0), vec2(3.0 * 36.0 + 12.0, 36.0))
}

/// Zoom in, out and Show all, in the stage's corner: how much nearer, and whether all is to show.
pub(in crate::pages) fn zoom_row(ui: &mut Ui, stage: Rect) -> (Option<f32>, bool) {
    let mut zoom_by = None;
    let mut fit = false;
    let row = zoom_place(stage);
    for (k, (glyph, label)) in [(icons::PLUS, mark("Zoom in")), (icons::MINUS, mark("Zoom out")), (icons::CORNERS_OUT, mark("Show all"))].into_iter().enumerate() {
        let r = Rect::from_min_size(pos2(row.left() + k as f32 * 42.0, row.top()), vec2(36.0, 36.0));
        if widgets::IconButton::new(glyph, label).backdrop(theme::ink_800()).id_salt(("explore-zoom", k)).show_at(ui, r).clicked() {
            match k {
                0 => zoom_by = Some(1.4),
                1 => zoom_by = Some(1.0 / 1.4),
                _ => fit = true,
            }
        }
    }
    (zoom_by, fit)
}

/// The account's own folder here, when it has one and what is read may be kept in it.
fn folder(scope: &crate::controller::vrchat_data::Scope) -> Option<std::path::PathBuf> {
    let (root, account) = (super::kept_root(), scope.account().filter(|_| scope.keeps())?);
    orbiters_core::vrchat_store::there(&root, &account).then(|| account.dir(&root))
}

/// The selected group's details, Join, and the groups closest to it.
fn details(ui: &mut Ui, cx: &mut Cx, state: &mut State, e: &mut Explore, scope: &crate::controller::vrchat_data::Scope, rect: Rect) {
    let ctx = ui.ctx().clone();
    let Some(id) = e.selected.clone() else { return };
    let Some(s) = e.shown.as_ref() else { return };
    let Some(ni) = s.graph.nodes.iter().position(|n| s.input.groups[n.group as usize].id == id) else {
        e.selected = None;
        return;
    };
    let node = s.graph.nodes[ni].clone();
    let seen = s.input.groups[node.group as usize].clone();
    if !e.details.contains_key(&id) && !e.staged {
        e.details.insert(id.clone(), Detail::Reading);
        state.jobs.ask(&ctx, cx.ctl, scope, Kind::ExploreGroup(id.clone()), Request::ExploreGroup { group: id.clone() });
    }
    let found = match e.details.get(&id) {
        Some(Detail::Ready(f)) => Some((**f).clone()),
        _ => None,
    };
    let p = ui.painter_at(rect);
    let pane = orbiters_ui::surface::pane(&p, rect, theme::CARD_RADIUS, theme::surface());
    pane.outline(&p, rect, theme::squircle(theme::CARD_RADIUS));
    let _words = theme::wear(&pane.tokens());
    let inner = rect.shrink(18.0);
    let mut y = inner.top();
    // Close.
    if widgets::IconButton::new(icons::X, mark("Close")).size(32.0, 15.0).id_salt("explore-close").show_at(ui, Rect::from_min_size(pos2(inner.right() - 32.0, y - 4.0), vec2(32.0, 32.0))).clicked() {
        e.selected = None;
        return;
    }
    // The icon, the name, the code.
    let icon = Rect::from_min_size(pos2(inner.left(), y), vec2(56.0, 56.0));
    let icon_url = found.as_ref().map_or(seen.icon_url.clone(), |f| f.icon_url.clone());
    let name = found.as_ref().map(|f| f.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| if seen.name.is_empty() { tr("Unnamed group").to_string() } else { seen.name.clone() });
    match (!icon_url.is_empty()).then(|| state.picture(&ctx, cx.ctl, scope, &icon_url)).flatten() {
        Some(t) => paint::circle_texture(&p, icon, t.id(), crate::pages::launcher::cover_uv(t.size_vec2(), icon.size()), Color32::WHITE),
        None => widgets::avatar(&p, icon, None, &name),
    }
    let tx = icon.right() + 14.0;
    let tw = inner.right() - 36.0 - tx;
    let name_galley = ui.painter().layout(name.clone(), theme::font(17.0, weight::SEMIBOLD), theme::fg(), tw);
    let name_h = name_galley.size().y.min(46.0);
    p.galley(pos2(tx, y + 2.0), name_galley, theme::fg());
    let code = super::short_code(found.as_ref().map_or(&seen.short_code, |f| &f.short_code), found.as_ref().map_or(&seen.discriminator, |f| &f.discriminator));
    let mut sub = Vec::new();
    if !code.is_empty() {
        sub.push(code);
    }
    if let Some(n) = found.as_ref().and_then(|f| f.member_count).or(seen.member_count) {
        sub.push(orbiters_i18n::tr!("{n} members", n = thousands(n as usize)));
    }
    if let Some(n) = found.as_ref().and_then(|f| f.online_count) {
        sub.push(orbiters_i18n::tr!("{n} online", n = thousands(n as usize)));
    }
    widgets::text_truncated(&p, pos2(tx, y + 8.0 + name_h), Align2::LEFT_TOP, &Txt::new(sub.join(" · "), 12.5).color(theme::fg_3()), tw + 30.0);
    y = icon.bottom().max(y + name_h + 28.0) + 16.0;
    // Join, as VRChat allows it.
    let (label, enabled, glyph) = join_words(found.as_ref(), e.joining.as_deref() == Some(id.as_str()), node.mine);
    let blocked = state.blocked().filter(|_| enabled);
    let b = super::acting(widgets::Button::new(&label).icon(glyph).variant(if enabled { widgets::Variant::Primary } else { widgets::Variant::Secondary }), enabled, blocked).id_salt("explore-join");
    let bw = b.desired_width(ui).min(inner.width());
    if b.width(bw).show_at(ui, Rect::from_min_size(pos2(inner.left(), y), vec2(bw, 40.0))).clicked() && enabled && blocked.is_none() && !e.staged {
        e.joining = Some(id.clone());
        e.said = None;
        state.jobs.ask(&ctx, cx.ctl, scope, Kind::Join(id.clone()), Request::Join { group: id.clone() });
    }
    let web = widgets::Button::new(tr("Open on vrchat.com")).icon(icons::ARROW_SQUARE_OUT).variant(widgets::Variant::Ghost).size(widgets::Size::Sm).id_salt("explore-web");
    let ww = web.desired_width(ui);
    if bw + 8.0 + ww <= inner.width() && web.width(ww).show_at(ui, Rect::from_min_size(pos2(inner.left() + bw + 8.0, y + 4.0), vec2(ww, 32.0))).clicked() {
        if let Some(url) = orbiters_core::groups::web_page(&id) {
            let r = crate::controller::open_url(&url);
            cx.run(&ctx, r);
        }
    }
    y += 50.0;
    if let Some(said) = &e.said {
        let g = ui.painter().layout(said.clone(), theme::font(12.5, weight::REGULAR), theme::fg_2(), inner.width());
        let h = g.size().y;
        p.galley(pos2(inner.left(), y), g, theme::fg_2());
        y += h + 10.0;
    }
    if let Some(Detail::Failed(f)) = e.details.get(&id) {
        let g = ui.painter().layout(failure_text(*f), theme::font(12.5, weight::REGULAR), theme::WARN, inner.width());
        let h = g.size().y;
        p.galley(pos2(inner.left(), y), g, theme::WARN);
        y += h + 10.0;
    }
    // Friends in it, time spent.
    let mut facts = Vec::new();
    if !node.friends.is_empty() {
        facts.push(orbiters_i18n::tr!("{n} of your friends are in it", n = node.friends.len()));
    }
    if node.seconds > 0 {
        facts.push(orbiters_i18n::tr!("You spent {time} in its instances", time = duration(node.seconds)));
    }
    for f in facts {
        widgets::text_truncated(&p, pos2(inner.left(), y + 8.0), Align2::LEFT_CENTER, &Txt::new(f, 13.0).weight(weight::MEDIUM).color(theme::fg_2()), inner.width());
        y += 22.0;
    }
    // Their names, as chips (the friends list's names; the first ones).
    if !node.friends.is_empty() {
        y += 4.0;
        let names: HashMap<&str, &str> = cx.snap.launcher.friends.iter().map(|f| (f.id.as_str(), f.name.as_str())).collect();
        let mut x = inner.left();
        let mut rows = 0;
        let mut shown = 0;
        for fi in &node.friends {
            let Some((fid, _)) = s.input.friends.get(*fi as usize) else { continue };
            let Some(n) = names.get(fid.as_str()).filter(|n| !n.is_empty()) else { continue };
            let w = (widgets::text_size(ui, &Txt::new(*n, 12.0)).x + 18.0).min(inner.width());
            if x + w > inner.right() {
                rows += 1;
                x = inner.left();
                if rows == 3 {
                    break;
                }
            }
            let r = Rect::from_min_size(pos2(x, y + rows as f32 * 28.0), vec2(w, 24.0));
            p.rect_filled(r, 12.0, theme::alpha(theme::fg_3(), 0.16));
            widgets::text_truncated(&p, r.center(), Align2::CENTER_CENTER, &Txt::new(*n, 12.0).color(theme::fg_2()), w - 14.0);
            x = r.right() + 6.0;
            shown += 1;
        }
        let left = node.friends.len().saturating_sub(shown);
        if left > 0 && shown > 0 {
            let more = orbiters_i18n::tr!("and {n} more", n = left);
            let w = widgets::text_size(ui, &Txt::new(&more, 12.0)).x;
            if x + w > inner.right() && rows < 2 {
                rows += 1;
                x = inner.left();
            }
            widgets::text(&p, pos2(x + 2.0, y + rows as f32 * 28.0 + 12.0), Align2::LEFT_CENTER, &Txt::new(more, 12.0).color(theme::fg_3()));
        }
        if shown > 0 {
            y += (rows + 1) as f32 * 28.0 + 6.0;
        }
    }
    // What it says of itself.
    if let Some(f) = found.as_ref().filter(|f| !f.description.trim().is_empty()) {
        y += 6.0;
        let room = (inner.bottom() - y - 120.0).max(40.0);
        let mut job = Txt::new(f.description.trim(), 13.0).color(theme::fg_2()).job(inner.width());
        job.wrap.max_rows = ((room / 18.0) as usize).clamp(2, 9);
        let g = ui.painter().layout_job(job);
        let h = g.size().y;
        p.galley(pos2(inner.left(), y), g, theme::fg_2());
        y += h + 12.0;
    } else if matches!(e.details.get(&id), Some(Detail::Reading)) {
        widgets::text(&p, pos2(inner.left(), y + 8.0), Align2::LEFT_CENTER, &Txt::new(tr("Reading…"), 13.0).color(theme::fg_3()));
        y += 28.0;
    }
    // The groups closest to it (the most friends shared).
    let mut links: Vec<(u32, u32)> = s.graph.links.iter().filter_map(|l| if l.a as usize == ni { Some((l.b, l.shared)) } else if l.b as usize == ni { Some((l.a, l.shared)) } else { None }).collect();
    links.sort_by(|a, b| b.1.cmp(&a.1));
    let mut pick = None;
    if !links.is_empty() && y + 60.0 < inner.bottom() {
        y += 4.0;
        widgets::text(&p, pos2(inner.left(), y + 8.0), Align2::LEFT_CENTER, &Txt::new(tr("Closest groups"), 12.5).weight(weight::SEMIBOLD).color(theme::fg_3()));
        y += 24.0;
        let mut x = inner.left();
        for (k, (other, shared)) in links.iter().take(8).enumerate() {
            let g = &s.input.groups[s.graph.nodes[*other as usize].group as usize];
            let label = format!("{}  {shared}", if g.name.is_empty() { tr("Unnamed group").to_string() } else { g.name.clone() });
            let w = (widgets::text_size(ui, &Txt::new(&label, 12.0)).x + 30.0).min(inner.width());
            if x + w > inner.right() {
                x = inner.left();
                y += 30.0;
            }
            if y + 26.0 > inner.bottom() {
                break;
            }
            let r = Rect::from_min_size(pos2(x, y), vec2(w, 26.0));
            let resp = ui.interact(r, ui.scope_id().with(("explore-closest", k)), Sense::click());
            p.rect_filled(r, 13.0, theme::alpha(theme::fg_3(), if resp.hovered() { 0.28 } else { 0.16 }));
            p.circle_filled(pos2(r.left() + 12.0, r.center().y), 4.5, community_color(s.graph.nodes[*other as usize].community));
            widgets::text_truncated(&p, pos2(r.left() + 22.0, r.center().y), Align2::LEFT_CENTER, &Txt::new(&label, 12.0).color(theme::fg_2()), w - 28.0);
            if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                pick = Some(g.id.clone());
            }
            x = r.right() + 6.0;
        }
    }
    // Where it comes from, said once at the foot.
    let foot = p.layout(tr("From what VRChat shows your account; kept on this computer only.").to_string(), theme::font(11.5, weight::REGULAR), theme::fg_4(), inner.width());
    p.galley(pos2(inner.left(), inner.bottom() - 6.0 - foot.size().y), foot, theme::fg_4());
    if let Some(g) = pick {
        e.selected = Some(g);
        e.said = None;
    }
}

/// Join's words: what VRChat allows the account in this group.
pub(super) fn join_words(found: Option<&Found>, joining: bool, mine: bool) -> (String, bool, &'static str) {
    let w = |s: &str, on: bool, g: &'static str| (s.to_string(), on, g);
    if joining {
        return w(tr("Joining…"), false, icons::HOURGLASS_MEDIUM);
    }
    let Some(f) = found else {
        return if mine { w(tr("You're a member"), false, icons::CHECK) } else { w(tr("Reading…"), false, icons::HOURGLASS_MEDIUM) };
    };
    match f.membership.as_str() {
        "member" => w(tr("You're a member"), false, icons::CHECK), // i18n: not shown (VRChat's states)
        "requested" => w(tr("Request sent"), false, icons::CHECK), // i18n: not shown (VRChat's states)
        "banned" | "userblocked" => w(tr("You can't join this group"), false, icons::X), // i18n: not shown (VRChat's states)
        "invited" => w(tr("Accept the invite"), true, icons::PLUS), // i18n: not shown (VRChat's states)
        _ => match f.join_state.as_str() {
            "open" => w(tr("Join"), true, icons::PLUS), // i18n: not shown (VRChat's states)
            "request" => w(tr("Request to join"), true, icons::PLUS), // i18n: not shown (VRChat's states)
            "invite" => w(tr("Invite only"), false, icons::X), // i18n: not shown (VRChat's states)
            _ => w(tr("Closed to new members"), false, icons::X),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(membership: &str, join: &str) -> Found {
        Found { membership: membership.into(), join_state: join.into(), ..Default::default() }
    }

    #[test]
    fn join_offers_what_vrchat_allows() {
        assert_eq!(join_words(Some(&found("", "open")), false, false).1, true); // i18n: not shown (VRChat's states)
        assert_eq!(join_words(Some(&found("inactive", "request")), false, false).0, tr("Request to join")); // i18n: not shown (VRChat's states)
        assert!(!join_words(Some(&found("", "invite")), false, false).1); // i18n: not shown (VRChat's states)
        assert!(!join_words(Some(&found("", "closed")), false, false).1); // i18n: not shown (VRChat's states)
        assert!(!join_words(Some(&found("member", "open")), false, false).1); // i18n: not shown (VRChat's states)
        assert!(!join_words(Some(&found("requested", "request")), false, false).1); // i18n: not shown (VRChat's states)
        assert!(join_words(Some(&found("invited", "invite")), false, false).1); // i18n: not shown (VRChat's states)
        assert!(!join_words(None, false, false).1, "nothing offered before VRChat said how one joins");
        assert!(!join_words(Some(&found("", "open")), true, false).1, "one press at a time"); // i18n: not shown (VRChat's states)
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// What the crawl does (b1216/shell [9], owner: "I would like to have more feedbacks on what is happening with a loading bar
// and / or some logging of what it's doing exactly"): the service's own state, never a guess of the window's.

/// The crawl block's height with `steps` of its last steps at most.
fn crawl_height(input: &Input, steps: usize) -> f32 {
    let shown = input.crawl.steps.len().min(steps) as f32;
    let button = if signed_out(&input.crawl) { 44.0 } else { 0.0 };
    6.0 + 22.0 + 24.0 + button + if shown > 0.0 { 10.0 + shown * 19.0 } else { 0.0 }
}

pub(in crate::pages) fn signed_out(c: &gx::Crawl) -> bool {
    matches!(c.doing, gx::Doing::SignedOut | gx::Doing::Paused(gx::Pause::Session))
}

/// Seconds until the crawl looks again, by this computer's clock (the service's `next_at` is on the same clock).
pub(in crate::pages) fn seconds_to(next_at: i64) -> i64 {
    if next_at <= 0 {
        return 0;
    }
    (next_at - crate::controller::unix_ms() as i64 / 1000).max(0)
}

/// A wait in words: "12 s", "14 min", "2 h".
pub(in crate::pages) fn wait_words(seconds: i64) -> String {
    if seconds < 60 {
        orbiters_i18n::tr!("{seconds} s", seconds = seconds.max(1))
    } else {
        duration(seconds)
    }
}

/// What the crawl does now, in words.
pub(crate) fn doing_words(c: &gx::Crawl, next_in: i64) -> String {
    use gx::{Doing, Pause};
    let wait = wait_words(next_in);
    match c.doing {
        Doing::Off => String::new(),
        Doing::Starting => tr("Starting: the first friend is read in a moment").to_string(),
        Doing::Friends if next_in <= 0 => tr("Reading the next friend…").to_string(),
        Doing::Friends => orbiters_i18n::tr!("Next friend in {wait}", wait = wait),
        Doing::Paused(Pause::RateLimited) => orbiters_i18n::tr!("VRChat asked to slow down: reading again in {wait}", wait = wait),
        Doing::Paused(Pause::Unavailable) => orbiters_i18n::tr!("VRChat's servers are having trouble: trying again in {wait}", wait = wait),
        Doing::Paused(Pause::Offline) => orbiters_i18n::tr!("No connection to VRChat: trying again in {wait}", wait = wait),
        Doing::Paused(Pause::Busy | Pause::Error) => orbiters_i18n::tr!("VRChat gave an error: trying again in {wait}", wait = wait),
        Doing::Paused(Pause::Session) | Doing::SignedOut => tr("Not signed in to VRChat in N4N0: sign in to go on").to_string(),
        Doing::Naming => tr("Every friend read: naming the groups of your time spent").to_string(),
        Doing::Done => tr("Every friend read").to_string(),
    }
}

/// One of the crawl's steps, in words.
pub(crate) fn step_words(did: &gx::Did) -> String {
    use gx::{Did, Pause};
    let who = |w: &str| if w.is_empty() { tr("A friend").to_string() } else { w.to_string() };
    match did {
        Did::Read { who: w, groups } => orbiters_i18n::tr_n("{who}: {count} group", "{who}: {count} groups", u64::from(*groups)).replace("{who}", &who(w)),
        Did::Hidden { who: w } => orbiters_i18n::tr!("{who}: groups not shown, tried again in two days", who = who(w)),
        Did::Paused(Pause::RateLimited) => tr("VRChat asked to slow down").to_string(),
        Did::Paused(Pause::Unavailable) => tr("VRChat's servers had trouble").to_string(),
        Did::Paused(Pause::Session) => tr("VRChat's sign-in was not usable").to_string(),
        Did::Paused(Pause::Offline) => tr("No connection to VRChat").to_string(),
        Did::Paused(Pause::Busy) => tr("The connection to VRChat was busy: tried again").to_string(),
        Did::Paused(Pause::Error) => tr("VRChat gave an error").to_string(),
        Did::Named { group } if group.is_empty() => tr("A group without a name").to_string(),
        Did::Named { group } => orbiters_i18n::tr!("Named “{group}”", group = group),
    }
}

/// "84 of 223 friends read · about 28 min left".
pub(crate) fn progress_words(input: &Input, next_in: i64) -> String {
    let p = input.progress;
    let mut words = orbiters_i18n::tr!("{read} of {total} friends read", read = thousands(p.read), total = thousands(p.friends));
    let left = gx::time_left(p, next_in, &gx::BUDGET);
    if left > 0 && !signed_out(&input.crawl) {
        words = format!("{words} · {}", orbiters_i18n::tr!("about {time} left", time = wait_words(left)));
    }
    words
}

/// The crawl's bar, how far it is, what it does now and its last `steps` (newest first), in `rect`.
fn crawl_block(ui: &mut Ui, cx: &mut Cx, input: &Input, rect: Rect, steps: usize) {
    let c = &input.crawl;
    let next_in = seconds_to(c.next_at);
    // The countdown goes on between two answers.
    if next_in > 0 {
        ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
    }
    let p = ui.painter().clone();
    let p_ = input.progress;
    let track = Rect::from_min_size(pos2(rect.left(), rect.top() + 4.0), vec2(rect.width(), 6.0));
    p.rect_filled(track, theme::radius(3.0), theme::white(0.08));
    let done = if p_.friends == 0 { 0.0 } else { (p_.read as f32 / p_.friends as f32).clamp(0.0, 1.0) };
    if done > 0.0 {
        p.rect_filled(Rect::from_min_size(track.min, vec2((track.width() * done).max(6.0), track.height())), theme::radius(3.0), theme::accent());
    }
    let mut y = track.bottom() + 15.0;
    widgets::text_truncated(&p, pos2(rect.left(), y), Align2::LEFT_CENTER, &Txt::new(progress_words(input, next_in), 13.0).color(theme::fg_2()), rect.width());
    y += 24.0;
    // What it does now: a live dot while it reads, the warning colour while it is stopped.
    let live = !matches!(c.doing, gx::Doing::Paused(_) | gx::Doing::SignedOut);
    widgets::status_dot(&p, pos2(rect.left() + 5.0, y), if live { widgets::Tone::Ok } else { widgets::Tone::Warn }, live);
    widgets::text_truncated(&p, pos2(rect.left() + 18.0, y), Align2::LEFT_CENTER, &Txt::new(doing_words(c, next_in), 13.0).weight(weight::MEDIUM).color(theme::fg()), rect.width() - 18.0);
    if signed_out(c) {
        let b = widgets::Button::new(tr("Sign in to VRChat")).icon(icons::SIGN_IN).variant(widgets::Variant::Primary).size(widgets::Size::Sm).id_salt("explore-sign-in");
        let w = b.desired_width(ui);
        if widgets::activated(&b.show_at(ui, Rect::from_min_size(pos2(rect.left(), y + 16.0), vec2(w, 32.0)))) {
            cx.go = Some(crate::pages::Go::VrchatAccount);
        }
        y += 44.0;
    }
    y += 10.0;
    for step in c.steps.iter().rev().take(steps) {
        y += 19.0;
        let at = crate::words::local_clock(step.at.max(0) as u64);
        let t = widgets::text(&p, pos2(rect.left(), y - 9.5), Align2::LEFT_CENTER, &Txt::new(at, 12.0).color(theme::fg_4()));
        widgets::text_truncated(&p, pos2(t.right() + 10.0, y - 9.5), Align2::LEFT_CENTER, &Txt::new(step_words(&step.what), 12.0).color(theme::fg_3()), rect.right() - t.right() - 10.0);
    }
}
