//! The friends' graph (batch 1260, owner: "all the friend profile pics from the friend list will smoothly slide into a 3D graph that
//! represent the social distance / groups of the user's friends using the 'friend in common' data from vrchat").
//!
//! - The list's counts have a Graph button ([`button`]). A window grows over the page, the pictures fly from their rows to their places
//!   in it, one after the other from the top of the list, and back to them when it closes. A friend whose row is not in view comes from
//!   where the list hides it: its upper or lower edge, or the header they are folded under.
//! - Where each stands is [`orbiters_core::friend_graph`]'s. While the window is up it says so to the service every [`ASK`] seconds,
//!   which reads friends only then (`controller/friends_graph.rs`), and draws what is known; those who came in between ease to their
//!   places. The window says how far that is, and how many stand aside and why.
//! - A drag turns it, a right drag moves it, the wheel goes nearer; a press on someone opens their profile over it, a circle's chip
//!   brings it out. Escape, the close button and another page close it.
//!
//! Nothing is drawn while nothing moves.
use super::{Cx, State};
use crate::controller::groups::{Failure, Reply, Request};
use crate::pages::graph3d::gpu::{self, Canvas, Mark};
use crate::pages::graph3d::{along, dot, sub, Rig};
use crate::pages::groups::explore::{community_color, doing_words, seconds_to, signed_out, thousands, wait_words, zoom_place, zoom_row};
use crate::pages::Job;
use crate::worlds::Picture;
use egui::{pos2, vec2, Align2, Color32, CursorIcon, Id, Key, LayerId, Order, Pos2, Rect, Sense, Stroke, Ui, UiBuilder, Vec2};
use orbiters_core::friend_graph::{self as fg, Access, Input, Map, Standing};
use orbiters_core::group_explore::{self as gx, space::P3, Doing};
use orbiters_core::launcher::Action;
use orbiters_i18n::{mark, tr};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::{icons, widgets};
use std::collections::HashMap;
use std::sync::Arc;

/// The service hears this often that the graph is open, and says what it knows.
const ASK: f64 = 5.0;
/// Until the list is there to be placed, and what others know already has come.
const ASK_SOON: f64 = 1.0;
/// A picture's flight, how much later the last one starts than the first, and the same on the way back (seconds).
const FLIGHT: f64 = 0.95;
const AFTER: f64 = 0.45;
const BACK: f64 = 0.6;
const BACK_AFTER: f64 = 0.2;
/// From where a friend stood to where they stand now that more is known.
const EASE: f64 = 1.1;
/// A picture's size beside the room the layout keeps for it, and that of those who stand around.
const FACE: f32 = 0.74;
const AROUND: f32 = 8.5;
/// How it stands when it opens: a little from above.
const OPENS: (f32, f32) = (0.35, 0.34);
/// Names shown at once at most, and how quickly they come and go (a second).
const NAMES: usize = 16;
const NAME_FADE: f32 = 6.0;
const HEAD_H: f32 = 104.0;
const KEY_W: f32 = 330.0;

#[derive(Default)]
pub(super) struct FriendsGraph {
    up: Option<Up>,
}

/// Where a friend's picture is in the list: its middle, its radius, and whether it is on show there.
type Seat = (Pos2, f32, bool);

struct Up {
    opened: f64,
    /// Closing since, the pictures on their way back.
    closing: Option<f64>,
    /// The page visit it belongs to: another page closes it (pictures of the page: none does).
    visit: Option<u64>,
    /// What is known was handed in (pictures of the page, the bench): nothing is asked.
    staged: bool,
    asked: Option<f64>,
    asking: Job<Result<Input, Failure>>,
    /// What the service said last; why it could not.
    input: Option<Arc<Input>>,
    failed: bool,
    laying: Job<Laid>,
    shown: Option<Laid>,
    /// Where each stood when more came to be known, by id, and since when they move on.
    from: Option<(Vec<P3>, f64)>,
    /// By friend id; and since when they fly.
    seats: HashMap<String, Seat>,
    fly: Option<f64>,
    rig: Rig,
    fitted: bool,
    focus: Option<u32>,
    names: HashMap<u32, f32>,
    canvas: Option<Canvas>,
}

/// What is known, laid out.
struct Laid {
    input: Arc<Input>,
    map: Map,
    places: Vec<P3>,
    /// Each one's node, whom they are joined to in the picture, their size.
    node: Vec<Option<u32>>,
    near: Vec<Vec<u32>>,
    size: Vec<f32>,
    /// How far from the middle those among the others are.
    reach: f32,
    /// How many links there were when the whole was laid out anew, and whether everyone had been read.
    fresh: (usize, bool),
}

impl Laid {
    fn of(input: Arc<Input>, before: Option<(HashMap<String, P3>, (usize, bool))>) -> Self {
        let map = fg::map(&input);
        let links = map.graph.links.len();
        let done = input.progress.read >= input.progress.friends;
        // It grows about where it stands; laid out anew once twice as much is known, and at the end.
        let kept = before.filter(|(_, (was, at_end))| links < was.saturating_mul(2).max(24) && (!done || *at_end));
        let (start, fresh) = match kept {
            Some((places, fresh)) => (input.friends.iter().enumerate().filter_map(|(i, id)| Some((i as u32, *places.get(id)?))).filter(|(i, _)| map.standing[*i as usize] == Standing::Among).collect(), fresh),
            None => (HashMap::new(), (links, done)),
        };
        let places = fg::places(&map, &start);
        let n = input.friends.len();
        let max = map.graph.nodes.iter().map(|x| x.weight).fold(0.0f32, f32::max);
        let (mut node, mut near, mut size) = (vec![None; n], vec![Vec::new(); n], vec![AROUND; n]);
        for (k, x) in map.graph.nodes.iter().enumerate() {
            node[x.group as usize] = Some(k as u32);
            if map.standing[x.group as usize] == Standing::Among {
                size[x.group as usize] = FACE * gx::radius(x.weight, max);
            }
        }
        for l in &map.graph.links {
            let (a, b) = (map.graph.nodes[l.a as usize].group, map.graph.nodes[l.b as usize].group);
            near[a as usize].push(b);
            near[b as usize].push(a);
        }
        let reach = places.iter().zip(&map.standing).filter(|(_, s)| **s == Standing::Among).map(|(p, _)| dot(*p, *p).sqrt()).fold(60.0f32, f32::max);
        Self { input, map, places, node, near, size, reach, fresh }
    }

    fn community(&self, i: usize) -> Option<u32> {
        self.node[i].map(|k| self.map.graph.nodes[k as usize].community)
    }
    /// How a circle of friends is named: after the one who knows the most of the others.
    fn top(&self, community: usize) -> usize {
        self.map.graph.nodes[self.map.graph.communities[community].top as usize].group as usize
    }
}

/// Whether two answers make the same picture (what the reading says aside).
fn same(a: &Input, b: &Input) -> bool {
    a.friends == b.friends && a.common == b.common && a.refused == b.refused && a.progress.read == b.progress.read
}

fn soft(t: f64) -> f32 {
    let t = t.clamp(0.0, 1.0) as f32;
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

impl Up {
    fn new(clock: f64, visit: Option<u64>) -> Self {
        Self { opened: clock, closing: None, visit, staged: false, asked: None, asking: Job::default(), input: None, failed: false, laying: Job::default(), shown: None, from: None, seats: HashMap::new(), fly: None, rig: Rig::default(), fitted: false, focus: None, names: HashMap::new(), canvas: None }
    }

    /// How far the picture `turn` (0 the first to leave, 1 the last) is on its way from the list to its place.
    fn flown(&self, turn: f32, now: f64) -> f32 {
        let Some(since) = self.fly else { return 0.0 };
        let there = |at: f64| soft((at - since - AFTER * f64::from(turn)) / FLIGHT);
        match self.closing {
            None => there(now),
            Some(at) => there(at) * (1.0 - soft((now - at - BACK_AFTER * f64::from(turn)) / BACK)),
        }
    }

    fn place(&self, s: &Laid, i: usize, now: f64) -> P3 {
        let to = s.places[i];
        match &self.from {
            Some((from, at)) if now - at < EASE => along(from[i], sub(to, from[i]), soft((now - at) / EASE)),
            _ => to,
        }
    }

    /// The service's answer and the layout of it, off the window's thread.
    fn follow(&mut self, ctx: &egui::Context, cx: &Cx, scope: &crate::controller::vrchat_data::Scope, now: f64) {
        if let Some(answer) = self.asking.poll() {
            let answer = std::mem::replace(answer, Err(Failure::Busy));
            self.asking = Job::default();
            match answer {
                Ok(input) => (self.input, self.failed) = (Some(Arc::new(input)), false),
                Err(Failure::Busy) => {}
                Err(_) => self.failed = true,
            }
        }
        let wait = if self.input.as_ref().is_some_and(|i| !i.friends.is_empty() && !matches!(i.crawl.doing, Doing::Off | Doing::Starting)) { ASK } else { ASK_SOON };
        if !self.staged && self.closing.is_none() {
            if !self.asking.running() && self.asked.is_none_or(|at| now - at >= wait) {
                self.asked = Some(now);
                self.asking = ask(ctx, cx, scope, true);
            }
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait));
        }
        if self.laying.poll().is_some() {
            let laid = std::mem::take(&mut self.laying).take().expect("it came");
            self.take(ctx, laid, now);
        }
        let new = self.input.as_ref().filter(|i| !i.friends.is_empty() && self.shown.as_ref().is_none_or(|s| !same(i, &s.input)));
        if let Some(input) = new.filter(|_| !self.laying.running() && self.closing.is_none()) {
            let input = input.clone();
            let before = self.shown.as_ref().map(|s| (s.input.friends.iter().cloned().zip(s.places.iter().copied()).collect(), s.fresh));
            if self.staged {
                self.take(ctx, Laid::of(input, before), now);
            } else {
                self.laying = Job::spawn(ctx, move || Laid::of(input, before));
            }
        }
    }

    fn take(&mut self, ctx: &egui::Context, laid: Laid, now: f64) {
        if let Some(s) = self.shown.take().filter(|_| anim::is_live(ctx) && !self.staged) {
            let was: HashMap<&str, usize> = s.input.friends.iter().enumerate().map(|(i, id)| (id.as_str(), i)).collect();
            self.from = Some((laid.input.friends.iter().enumerate().map(|(i, id)| was.get(id.as_str()).map_or(laid.places[i], |k| self.place(&s, *k, now))).collect(), now));
        }
        // (Looked at by the person from where they chose, it stays there.)
        self.fitted &= self.rig.turned;
        self.shown = Some(laid);
    }

    fn close(&mut self, ctx: &egui::Context, cx: &Cx, scope: &crate::controller::vrchat_data::Scope, seats: HashMap<String, Seat>, now: f64) {
        if self.closing.is_none() {
            self.closing = Some(now);
            // (The list may have moved meanwhile.)
            self.seats = seats;
            if !self.staged {
                // What it says is no longer waited for.
                drop(ask(ctx, cx, scope, false));
            }
        }
    }
}

fn ask(ctx: &egui::Context, cx: &Cx, scope: &crate::controller::vrchat_data::Scope, open: bool) -> Job<Result<Input, Failure>> {
    let (ctl, scope) = (cx.ctl.clone(), scope.clone());
    Job::spawn(ctx, move || match ctl.groups(scope, Request::FriendGraph { open }) {
        Reply::FriendGraph(input) => Ok(*input),
        Reply::Failed(f) => Err(f),
        _ => Err(Failure::Busy),
    })
}

impl State {
    /// Whether the friends' graph is up.
    pub(super) fn graph_up(&self) -> bool {
        self.graph.up.as_ref().is_some_and(|u| u.closing.is_none())
    }

    fn open_graph(&mut self, ctx: &egui::Context, visit: Option<u64>) {
        let mut up = Up::new(anim::time(ctx), visit);
        up.seats = self.seats();
        self.graph.up = Some(up);
        ctx.request_repaint();
    }

    /// Pictures of the page, the bench: the graph up with what is known of the friends on show, whoever they are, `pictures` theirs.
    pub(crate) fn stand_in_graph(&mut self, ctx: &egui::Context, mut input: Input, pictures: crate::worlds::StandIn) {
        for (id, f) in input.friends.iter_mut().zip(&self.data.friends) {
            id.clone_from(&f.id);
        }
        let mut canvas = Canvas::new(ctx, None, input.friends.len());
        canvas.stand_in(pictures);
        self.open_graph(ctx, None);
        if let Some(up) = &mut self.graph.up {
            (up.staged, up.input, up.canvas) = (true, Some(Arc::new(input)), Some(canvas));
        }
    }

    /// The same: it closes.
    pub(crate) fn stand_in_graph_close(&mut self, ctx: &egui::Context) {
        let seats = self.seats();
        if let Some(up) = &mut self.graph.up {
            (up.closing, up.seats) = (Some(anim::time(ctx)), seats);
        }
    }

    /// Where each friend's picture is in the list now.
    fn seats(&self) -> HashMap<String, Seat> {
        let Some((list, offset)) = self.listed else { return HashMap::new() };
        let mut out = HashMap::new();
        let mut last = None;
        for (row, top) in self.rows.iter().zip(&self.tops) {
            let y = list.top() + top - offset + 0.5 * row.height();
            let on = (list.top()..=list.bottom()).contains(&y);
            let at = pos2(list.left() + 30.0, y.clamp(list.top(), list.bottom()));
            match row {
                super::list::Row::Person { friend, .. } => {
                    let Some(f) = self.data.friends.get(*friend) else { continue };
                    // (Someone is in a favourite group and in their section: the one in view.)
                    let seat = out.entry(f.id.clone()).or_insert((at, 20.0, on));
                    if on && !seat.2 {
                        *seat = (at, 20.0, on);
                    }
                }
                super::list::Row::Header { folded: true, .. } => last = Some(at),
                _ => {}
            }
        }
        let folded = last.unwrap_or(pos2(list.left() + 30.0, list.bottom()));
        for f in &self.data.friends {
            out.entry(f.id.clone()).or_insert((folded, 8.0, false));
        }
        out
    }
}

fn picture_of(scope: &crate::controller::vrchat_data::Scope, f: &orbiters_core::launcher::Friend) -> Option<Picture> {
    f.look.icon.starts_with("https://").then(|| Picture::Profile { scope: scope.clone(), url: f.look.icon.clone(), user: Some(f.id.clone()) })
}

/// The Graph button, its right end's middle at `right`; `None` when there is no one to ask it of.
pub(super) fn width(ui: &Ui, state: &State) -> Option<f32> {
    (super::states::live(&state.data) == super::states::Live::SignedIn && !state.data.friends.is_empty()).then(|| 32.0 + widgets::text_size(ui, &label()).x)
}

fn label() -> Txt {
    Txt::new(orbiters_i18n::tr_ctx("a button over the friends list: a graph of who knows whom", "Graph"), 12.0).weight(weight::SEMIBOLD)
}

pub(super) fn button(ui: &mut Ui, state: &mut State, visit: u64, right: Pos2, w: f32) {
    let r = Rect::from_min_size(pos2(right.x - w, right.y - 12.0), vec2(w, 24.0));
    let resp = ui.interact(r.expand2(vec2(0.0, 2.0)), Id::unique("launcher-graph"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tr("Your friends in space, by whom they know"));
    let words = label();
    widgets::note_control(ui.ctx(), &words.text, r, true);
    let hover = anim::toggle(ui.ctx(), resp.id.with("hover"), resp.hovered(), Spring::SNAPPY);
    let p = ui.painter();
    p.rect_filled(r, 12.0, theme::alpha(theme::accent(), 0.13 + 0.1 * hover));
    widgets::icon(p, pos2(r.left() + 14.0, r.center().y), icons::GRAPH, 13.0, theme::accent());
    widgets::text(p, pos2(r.left() + 23.0, r.center().y), Align2::LEFT_CENTER, &words.color(theme::fg()));
    if widgets::activated(&resp) {
        state.open_graph(ui.ctx(), Some(visit));
    }
}

/// Someone as they are seen this frame.
#[derive(Clone, Copy)]
struct Seen {
    at: Vec2,
    z: f32,
    r: f32,
    far: f32,
    /// How much of them is there (on their way from a row out of view).
    show: f32,
}

/// The graph over the page.
pub(super) fn window(ui: &mut Ui, cx: &mut Cx, state: &mut State, page: Rect) {
    let Some(mut up) = state.graph.up.take() else { return };
    let ctx = ui.ctx().clone();
    let now = anim::time(&ctx);
    let live = anim::is_live(&ctx);
    if up.visit.is_some_and(|v| v != cx.visit) {
        // Another page: it is gone, and nobody is asked for it any more.
        if let Some(scope) = state.scope.clone().filter(|_| !up.staged) {
            drop(ask(&ctx, cx, &scope, false));
        }
        return;
    }
    let landed = up.closing.is_some_and(|at| !live || up.fly.is_none() || now - at >= BACK + BACK_AFTER);
    let t = anim::spring_from(&ctx, Id::unique(("friends-graph-t", up.opened.to_bits())), [0.0], [if up.closing.is_some_and(|at| landed || now - at > 0.35) { 0.0 } else { 1.0 }], Spring::SOFT)[0].clamp(0.0, 1.0);
    if landed && (t < 0.03 || !live) {
        return;
    }
    let Some(scope) = state.scope.clone() else { return };
    up.follow(&ctx, cx, &scope, now);

    let layer = LayerId::new(Order::Middle, Id::unique("friends-graph-layer"));
    // (Opened from the drawer of a narrow window, it is over that.)
    if up.opened == now {
        ctx.move_to_top(layer);
    }
    orbiters_ui::front::layer(&ctx, layer, up.closing.is_none());
    let mut over = ui.new_child(UiBuilder::new().max_rect(page).layer_id(layer));
    let scrim = over.interact(page, Id::unique("friends-graph-scrim"), Sense::click());
    let behind = orbiters_ui::glass::page(over.painter(), Id::unique("friends-graph-glass"), ctx.content_rect(), theme::black(0.5 * t), t);
    let rect = Rect::from_min_max(pos2(page.left() + super::GAP, page.top() + cx.top + 4.0), pos2(page.right() - super::GAP, page.bottom() - super::GAP));
    let mut panel = over.new_child(UiBuilder::new().max_rect(rect).id_salt("friends-graph-panel"));
    panel.set_clip_rect(rect.intersect(ui.clip_rect()));
    panel.multiply_opacity(t);
    let pane = behind.panel(panel.painter(), rect, theme::CARD_RADIUS, theme::ink_900(), 1.0);
    let _words = theme::wear(&pane.tokens());

    let p = panel.painter().clone();
    let body = Rect::from_min_max(pos2(rect.left(), rect.top() + HEAD_H.min(rect.height() * 0.3)), rect.max);
    let resp = panel.interact(rect, Id::unique("friends-graph-stage"), Sense::click_and_drag());
    let pressed = if up.shown.is_some() { picture(&mut panel, cx, state, &mut up, &scope, &resp, rect, body, now) } else { None };

    // (Its line over what reaches its edge.)
    pane.outline(&p, rect, theme::squircle(theme::CARD_RADIUS));

    // The head: what it is, the circles found, close.
    let inner = rect.shrink2(vec2(22.0, 16.0));
    widgets::text(&p, pos2(inner.left(), inner.top() + 14.0), Align2::LEFT_CENTER, &Txt::new(orbiters_ui::retro::caps(tr("Who knows whom")), 20.0).weight(weight::SEMIBOLD).tracking(-0.01));
    widgets::text_truncated(&p, pos2(inner.left(), inner.top() + 38.0), Align2::LEFT_CENTER, &Txt::new(tr("Friends with many friends in common stand close together"), 12.5).color(theme::fg_3()), inner.width() - 60.0);
    let close_r = Rect::from_min_size(pos2(inner.right() - 32.0, inner.top() - 2.0), vec2(32.0, 32.0));
    let mut close = widgets::activated(&widgets::IconButton::new(icons::X, mark("Close")).size(32.0, 14.0).id_salt("friends-graph-close").show_at(&mut panel, close_r));
    chips(&mut panel, state, &mut up, Rect::from_min_size(pos2(inner.left(), inner.top() + 54.0), vec2(inner.width(), 28.0)));
    key(&mut panel, cx, &up, body);

    // (What is over it has Escape first.)
    let alone = state.modal.is_none() && !state.places.previous.is_up();
    if alone && ctx.input(|i| i.key_pressed(Key::Escape)) {
        if up.focus.is_some() { up.focus = None; up.fitted = false } else { close = true }
    }
    close |= scrim.clicked() && !rect.contains(ctx.pointer_interact_pos().unwrap_or(rect.center()));
    if close {
        up.close(&ctx, cx, &scope, state.seats(), now);
        ctx.request_repaint();
    }
    if up.closing.is_some() || t < 1.0 {
        ctx.request_repaint();
    }
    state.graph.up = Some(up);
    if let Some((id, from)) = pressed {
        state.open_profile(&ctx, &id, from);
        state.act(cx, now, Action::OpenProfile { id });
    }
}

/// The pictures and their links on `rect`, looked at through `body`; whose was pressed, and where they are.
#[allow(clippy::too_many_arguments)]
fn picture(ui: &mut Ui, cx: &Cx, state: &State, up: &mut Up, scope: &crate::controller::vrchat_data::Scope, resp: &egui::Response, rect: Rect, body: Rect, now: f64) -> Option<(String, Rect)> {
    let ctx = ui.ctx().clone();
    let live = anim::is_live(&ctx);
    let p = ui.painter().clone();
    let size = body.size();
    let s = up.shown.take()?;
    let n = s.input.friends.len();
    if up.fly.is_none() {
        up.fly = Some(if live && !up.seats.is_empty() { now } else { now - 60.0 });
    }
    if !up.fitted || up.rig.camera.is_none() {
        let first = up.rig.camera.is_none();
        up.fitted = true;
        let turn = up.rig.camera.map_or(OPENS, |c| (c.yaw, c.pitch));
        let kept: Vec<P3> = (0..n).filter(|i| up.focus.is_none_or(|c| s.community(*i) == Some(c))).map(|i| s.places[i]).collect();
        if let Some(to) = Rig::framed(&kept, turn, size, 0.0) {
            if first { up.rig.camera = Some(to) } else { up.rig.fly(&ctx, to, now) }
        }
    }
    let mut moves = up.rig.steer(ui, resp, body, now) || up.from.as_ref().is_some_and(|(_, at)| now - at < EASE);
    let camera = up.rig.camera?;
    let eye = camera.eye(size);
    let origin = body.min - rect.min;
    let far = |z: f32| {
        let k = ((z - (camera.dist - s.reach).max(0.0)) / (2.0 * s.reach)).clamp(0.0, 1.0);
        0.62 * k * k * (3.0 - 2.0 * k)
    };

    // In the order of the list from its top down: who leaves it first.
    let mut turn: Vec<(f32, usize)> = s.input.friends.iter().enumerate().map(|(i, id)| (up.seats.get(id).map_or(f32::MAX, |seat| seat.0.y), i)).collect();
    turn.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut leaves = vec![0.0f32; n];
    turn.iter().enumerate().for_each(|(k, (_, i))| leaves[*i] = k as f32 / n.max(2) as f32);
    let flying = up.closing.is_some() || up.fly.is_some_and(|at| now - at < FLIGHT + AFTER);
    moves |= flying;

    let seen: Vec<Option<Seen>> = (0..n)
        .map(|i| {
            let there = eye.see(up.place(&s, i, now)).map(|(at, z)| Seen { at: at + origin, z, r: (s.size[i] * eye.focal / z).max(1.5), far: far(z), show: 1.0 });
            let k = if flying { up.flown(leaves[i], now) } else { 1.0 };
            if k >= 1.0 {
                return there;
            }
            let (seat, r, on) = *up.seats.get(&s.input.friends[i])?;
            let to = there?;
            let from = seat - rect.min;
            // Out of the list in a curve, over all that stands already.
            let rise = (k * std::f32::consts::PI).sin() * 46.0 * if i % 2 == 0 { 1.0 } else { -0.55 };
            Some(Seen { at: from + (to.at - from) * k - vec2(0.0, rise), z: to.z - 1e5 * (1.0 - k), r: r + (to.r - r) * k, far: to.far * k, show: if on { 1.0 } else { (k * 3.0).min(1.0) } })
        })
        .collect();
    let view = Rect::from_min_size(Pos2::ZERO, rect.size());
    let inside = |v: &Seen| view.expand(v.r).contains(v.at.to_pos2());

    // Who is under the pointer: the nearest one it is on. Nobody while it turns or they fly.
    let busy = resp.dragged() || up.rig.busy() || flying;
    let hit = resp.hover_pos().filter(|_| !busy).and_then(|at| {
        let at = at - rect.min;
        let over = seen.iter().enumerate().filter_map(|(i, v)| v.map(|v| (i, v))).filter(|(i, v)| (at - v.at).length() <= v.r + 2.0 && up.focus.is_none_or(|c| s.community(*i) == Some(c)));
        over.min_by(|a, b| a.1.z.total_cmp(&b.1.z)).map(|(i, _)| i)
    });
    if hit.is_some() {
        ctx.set_cursor_icon(CursorIcon::PointingHand);
    } else if resp.dragged() {
        ctx.set_cursor_icon(CursorIcon::Grabbing);
    }
    let lit = |i: usize| match hit {
        Some(h) if s.near[h].is_empty() => i == h || up.focus.is_none(),
        Some(h) => i == h || s.near[h].contains(&(i as u32)),
        None => up.focus.is_none_or(|c| s.community(i) == Some(c)),
    };
    let lights: Vec<bool> = (0..n).map(lit).collect();

    // Their pictures: the largest first, for a list longer than there is room for.
    let friends: Vec<Option<&orbiters_core::launcher::Friend>> = {
        let by: HashMap<&str, &orbiters_core::launcher::Friend> = state.data.friends.iter().map(|f| (f.id.as_str(), f)).collect();
        s.input.friends.iter().map(|id| by.get(id.as_str()).copied()).collect()
    };
    let mut large: Vec<(usize, f32)> = seen.iter().enumerate().filter_map(|(i, v)| v.filter(|v| inside(v) && v.r >= 3.5).map(|v| (i, v.r))).collect();
    large.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    let wanted: Vec<(usize, Picture)> = large.iter().filter_map(|(i, _)| Some((*i, picture_of(scope, friends[*i]?)?))).collect();
    let canvas = up.canvas.get_or_insert_with(|| Canvas::new(&ctx, Some(cx.ctl.clone()), n));
    let (faces, coming) = canvas.faces(now, live, &wanted);
    moves |= coming;

    let ground = theme::mix(theme::ink_950(), theme::ink_850(), 0.92);
    let grey = theme::mix(theme::fg_4(), ground, 0.35);
    let tint = |i: usize| s.community(i).filter(|_| s.map.standing[i] == Standing::Among).map_or(grey, community_color);
    let behind = |lit: bool| if lit { 0.0 } else { 1e6 };
    let mut marks: Vec<(f32, Mark)> = Vec::with_capacity(n + s.map.graph.links.len() + 1);
    let shown = |i: usize| if flying { up.flown(leaves[i], now).powi(6) } else { 1.0 };
    for l in &s.map.graph.links {
        let (a, b) = (s.map.graph.nodes[l.a as usize].group as usize, s.map.graph.nodes[l.b as usize].group as usize);
        let (Some(va), Some(vb)) = (&seen[a], &seen[b]) else { continue };
        let of_hit = hit.is_some_and(|h| a == h || b == h);
        let on = if hit.is_some() { of_hit } else { lights[a] && lights[b] };
        let together = s.community(a) == s.community(b);
        if (hit.is_some() && !of_hit && !together) || !view.intersects(Rect::from_two_pos(va.at.to_pos2(), vb.at.to_pos2()).expand(1.0)) {
            continue;
        }
        let Some((from, to)) = gpu::between(va.at, va.r, vb.at, vb.r) else { continue };
        // (Close by there are few faces and long links: fainter, so that the faces are what one sees.)
        let near = (34.0 / va.r.max(vb.r)).clamp(0.3, 1.0);
        let strong = near * if of_hit { 0.9 } else if !on { 0.03 } else if together { 0.36 } else { 0.15 } * shown(a).min(shown(b));
        let color = if together { tint(a) } else { theme::fg_3() };
        let end = |v: &Seen| theme::alpha(color, strong * (1.0 - v.far)).to_array();
        let wide = |v: &Seen| (if of_hit { 1.1 } else { 0.6 }) * (camera.dist / v.z.max(1.0)).clamp(0.6, 2.0);
        marks.push((0.5 * (va.z + vb.z) + behind(on), Mark { a: from, b: to, size: [wide(va), wide(vb)], color: [end(va), end(vb)], kind: gpu::LINK, ..Default::default() }));
    }
    for (i, v) in seen.iter().enumerate() {
        let Some(v) = v.as_ref().filter(|v| inside(v)) else { continue };
        let clear = ((230.0 - v.r) / 60.0).clamp(0.0, 1.0);
        if clear == 0.0 {
            continue;
        }
        let aside = s.map.standing[i] != Standing::Among;
        let show = v.show * clear * if !lights[i] { 0.14 } else if aside && hit != Some(i) { 0.72 } else { 1.0 };
        let fade = v.far;
        let color = theme::alpha(theme::mix(tint(i), ground, fade), show);
        let face = faces.get(&i).map_or([0.0; 3], |f| [f[0], f[1], f[2] * (1.0 - 0.75 * fade)]);
        marks.push((v.z + behind(lights[i]), Mark { a: v.at.into(), size: [v.r, (v.r * 0.07).clamp(0.6, 2.0)], color: [color.to_array(), theme::alpha(ground, show * 0.9).to_array()], kind: gpu::BALL, face, ..Default::default() }));
        if hit == Some(i) {
            marks.push((v.z - 0.01, Mark { a: v.at.into(), size: [v.r + 5.0, 2.5], color: [theme::fg().to_array(); 2], kind: gpu::HALO, ..Default::default() }));
        }
    }
    marks.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
    if let Some(canvas) = &up.canvas {
        canvas.draw(&p, rect, theme::CARD_RADIUS, body.top() - rect.top(), marks.into_iter().map(|(_, m)| m).collect());
    }

    // Whoever has no picture (yet): their letter, unless someone nearer stands before it.
    let covered = |i: usize, v: &Seen| seen.iter().enumerate().any(|(k, o)| k != i && lights[k] && o.is_some_and(|o| o.z < v.z && (o.at - v.at).length() < o.r + v.r * 0.4));
    for (i, r) in large.iter().filter(|(i, r)| *r >= 7.0 && *r < 200.0 && lights[*i] && !faces.contains_key(i)) {
        let (Some(v), Some(f)) = (seen[*i].as_ref(), friends[*i]) else { continue };
        if covered(*i, v) {
            continue;
        }
        // (The retro theme has one colour: dark on a bright ball.)
        let ink = if orbiters_ui::retro::on() && s.map.standing[*i] == Standing::Among { theme::ink_950() } else { Color32::WHITE };
        let letter: String = f.name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_default();
        // (Each size is a font of its own.)
        let points = ((r * 0.9) / 2.0).round() * 2.0;
        widgets::text(&p, rect.min + v.at, Align2::CENTER_CENTER, &Txt::new(letter, points).weight(weight::BOLD).color(theme::alpha(ink, 0.92 * v.show * (1.0 - v.far))));
    }
    if !flying {
        moves |= names(ui, &p, &s, up, &friends, &seen, &lights, hit, rect, body);
        if let (Some(i), Some(at)) = (hit, resp.hover_pos()) {
            tip(ui, &p, rect, at, &s, i, friends[i].map_or("", |f| f.name.as_str()));
        }
    }

    let (nearer, all) = zoom_row(ui, body);
    if let Some(k) = nearer {
        up.rig.zoom(k);
        moves = true;
    }
    if all {
        (up.focus, up.fitted) = (None, false);
        moves = true;
    }
    if moves {
        ctx.request_repaint();
    }
    let pressed = hit.filter(|_| resp.clicked() && up.closing.is_none()).and_then(|i| Some((friends[i]?.id.clone(), Rect::from_center_size(rect.min + seen[i]?.at, Vec2::splat(2.0 * seen[i]?.r)))));
    up.shown = Some(s);
    pressed
}

/// The names of those who know the most, of those come close to and of those joined to whom is pointed at; whether one still comes.
#[allow(clippy::too_many_arguments)]
fn names(ui: &Ui, p: &egui::Painter, s: &Laid, up: &mut Up, friends: &[Option<&orbiters_core::launcher::Friend>], seen: &[Option<Seen>], lights: &[bool], hit: Option<usize>, rect: Rect, body: Rect) -> bool {
    let live = anim::is_live(ui.ctx());
    let dt = ui.input(|i| i.stable_dt).min(0.05);
    let was = |i: usize| up.names.get(&(i as u32)).is_some_and(|a| *a > 0.5);
    let tops: Vec<usize> = (0..s.map.graph.communities.len()).take_while(|c| s.map.graph.communities[*c].size >= 3).take(8).map(|c| s.top(c)).collect();
    let mut want: Vec<(bool, bool, u32, usize)> = seen
        .iter()
        .enumerate()
        .filter(|(i, v)| lights[*i] && hit != Some(*i) && v.is_some_and(|v| v.r < 200.0 && (tops.contains(i) || v.r >= 26.0 || hit.is_some() || (up.focus.is_some() && v.r >= 10.0))))
        .filter(|(i, _)| hit.is_none_or(|h| s.near[h].contains(&(*i as u32))))
        .map(|(i, _)| (tops.contains(&i), was(i), s.map.knows[i], i))
        .collect();
    want.sort_by(|a, b| (b.0, b.1, b.2).cmp(&(a.0, a.1, a.2)).then(a.3.cmp(&b.3)));
    let buttons = zoom_place(body).expand(4.0);
    let within = Rect::from_min_max(pos2(rect.left(), body.top()), rect.max).shrink(8.0);
    // (About where the words of whom is pointed at are.)
    let tipped = hit.and(ui.input(|i| i.pointer.hover_pos())).map(|at| Rect::from_min_size(at + vec2(12.0, 12.0), vec2(230.0, 50.0)));
    let mut on: Vec<(usize, Rect, f32)> = Vec::new();
    for (.., i) in want.into_iter().take(220) {
        if on.len() >= NAMES {
            break;
        }
        let (Some(v), Some(f)) = (seen[i], friends[i]) else { continue };
        let w = widgets::text_size(ui, &Txt::new(&f.name, 12.5).weight(weight::SEMIBOLD)).x.min(150.0) + 12.0;
        let r = Rect::from_min_size(rect.min + v.at + vec2(-w / 2.0, v.r + 4.0), vec2(w, 19.0));
        if !within.contains_rect(r) || buttons.intersects(r) || on.iter().any(|(_, b, _)| b.expand(2.0).intersects(r)) || seen.iter().flatten().any(|o| o.z < v.z - 1.0 && (o.at - v.at).length() < o.r) {
            continue;
        }
        if tipped.is_some_and(|t| t.intersects(r)) {
            continue;
        }
        on.push((i, r, v.far));
    }
    let before = std::mem::take(&mut up.names);
    let mut moves = false;
    for (i, r, far) in on {
        let a = before.get(&(i as u32)).copied().unwrap_or(0.0);
        let a = if live { (a + NAME_FADE * dt).min(1.0) } else { 1.0 };
        moves |= a < 1.0;
        up.names.insert(i as u32, a);
        let a = a * (1.0 - 0.5 * far);
        p.rect_filled(r, 7.0, theme::alpha(theme::ink_950(), 0.66 * a));
        let name = friends[i].map_or("", |f| f.name.as_str());
        widgets::text_truncated(p, r.center(), Align2::CENTER_CENTER, &Txt::new(name, 12.5).weight(weight::SEMIBOLD).color(theme::alpha(theme::fg(), a)), r.width() - 10.0);
    }
    moves
}

/// Whom the pointer is on, and what is known of them.
fn tip(ui: &Ui, p: &egui::Painter, stage: Rect, at: Pos2, s: &Laid, i: usize, name: &str) {
    let knows = |n: u32| orbiters_i18n::tr_n("Knows {count} of your friends", "Knows {count} of your friends", u64::from(n));
    let unshared = s.input.refused.contains(&(i as u32));
    let line = match s.map.standing[i] {
        Standing::Among | Standing::Aside if unshared => orbiters_i18n::tr_n("Named by {count} of your friends; shares nothing", "Named by {count} of your friends; shares nothing", u64::from(s.map.knows[i])),
        Standing::Among | Standing::Aside => knows(s.map.knows[i]),
        Standing::NoneInCommon => tr("No friend in common with you").to_string(),
        Standing::NotShared => tr("Does not share their friends in common").to_string(),
        Standing::NotAsked => tr("Not read yet").to_string(),
    };
    let a = Txt::new(name, 13.0).weight(weight::SEMIBOLD);
    let b = Txt::new(&line, 12.0).color(theme::fg_3());
    let w = widgets::text_size(ui, &a).x.max(widgets::text_size(ui, &b).x).min(300.0) + 22.0;
    let mut r = Rect::from_min_size(at + vec2(14.0, 14.0), vec2(w, 46.0));
    if r.right() > stage.right() - 8.0 {
        r = r.translate(vec2(-w - 28.0, 0.0));
    }
    if r.bottom() > stage.bottom() - 8.0 {
        r = r.translate(vec2(0.0, -74.0));
    }
    p.rect_filled(r, 12.0, theme::alpha(theme::ink_800(), 0.97));
    widgets::text_truncated(p, pos2(r.left() + 11.0, r.top() + 15.0), Align2::LEFT_CENTER, &a, w - 22.0);
    widgets::text_truncated(p, pos2(r.left() + 11.0, r.top() + 32.0), Align2::LEFT_CENTER, &b, w - 22.0);
}

/// The circles found, each by its colour, after the one who knows the most of it: a press brings one out.
fn chips(ui: &mut Ui, state: &State, up: &mut Up, row: Rect) {
    let Some(s) = &up.shown else { return };
    let p = ui.painter().clone();
    let mut x = row.left();
    let mut pressed = None;
    for (c, community) in s.map.graph.communities.iter().enumerate().take(8).take_while(|(_, c)| c.size >= 3) {
        let id = &s.input.friends[s.top(c)];
        if s.map.standing[s.top(c)] != Standing::Among {
            continue;
        }
        let Some(name) = state.data.friends.iter().find(|f| f.id == *id).map(|f| f.name.as_str()) else { continue };
        let label = format!("{}  {}", orbiters_i18n::tr!("Around {name}", name = name), thousands(community.size));
        let words = Txt::new(&label, 12.5).weight(weight::SEMIBOLD);
        let w = (widgets::text_size(ui, &words).x + 36.0).min(220.0);
        if x + w > row.right() {
            break;
        }
        let r = Rect::from_min_size(pos2(x, row.top()), vec2(w, 28.0));
        let resp = ui.interact(r, Id::unique(("friends-graph-circle", c)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        widgets::note_control(ui.ctx(), &label, r, true);
        let on = up.focus == Some(c as u32);
        let fill = if on { theme::alpha(theme::accent(), 0.2) } else { theme::alpha(theme::fg_3(), if resp.hovered() { 0.24 } else { 0.14 }) };
        p.rect_filled(r, 14.0, orbiters_ui::retro::chosen(fill, f32::from(on)));
        p.circle_filled(pos2(r.left() + 14.0, r.center().y), 5.0, community_color(c as u32));
        widgets::text_truncated(&p, pos2(r.left() + 26.0, r.center().y), Align2::LEFT_CENTER, &words.color(theme::fg_2()), w - 36.0);
        if widgets::activated(&resp) {
            pressed = Some(c as u32);
        }
        x = r.right() + 6.0;
    }
    if let Some(c) = pressed {
        up.focus = if up.focus == Some(c) { None } else { Some(c) };
        up.fitted = false;
    }
}

/// Who read what is drawn, beside N4N0 on this computer.
fn came_from(input: &Input) -> Option<String> {
    let names: Vec<&str> = input.from.iter().filter_map(|o| Some(match o {
        fg::Origin::Vrcx => "VRCX", // i18n: not shown (apps' names)
        fg::Origin::Vrcx0 => "VRCX-0", // i18n: not shown (apps' names)
        fg::Origin::Vrcx0Nanashi => "VRCX-0-Nanashi", // i18n: not shown (apps' names)
        fg::Origin::Vrcnext => "VRCNext", // i18n: not shown (apps' names)
        fg::Origin::N4n0 | fg::Origin::Another => return None,
    })).collect();
    let apps = (!names.is_empty()).then(|| orbiters_i18n::tr!("From {sources}", sources = names.join(", ")));
    let given = input.given.then(|| tr("From another of your computers").to_string());
    match (apps, given) {
        (Some(a), Some(g)) => Some(format!("{a} · {g}")),
        (a, g) => a.or(g),
    }
}

/// What is in the corner: how far the reading is, what it waits for, and how many stand where and why.
fn key(ui: &mut Ui, cx: &mut Cx, up: &Up, body: Rect) {
    let ctx = ui.ctx().clone();
    // What there is to say, the reading's own first.
    let mut said: Vec<(String, Option<widgets::Tone>)> = Vec::new();
    let mut progress = None;
    let mut sign_in = false;
    let input = up.input.as_deref();
    match input {
        _ if up.failed => said.push((tr("VRChat's sign-in is not usable now: nothing more is read").into(), Some(widgets::Tone::Warn))),
        None => said.push((tr("Reading your friends…").into(), Some(widgets::Tone::Ok))),
        Some(i) if i.friends.is_empty() => said.push((tr("Reading your friends…").into(), Some(widgets::Tone::Ok))),
        Some(i) if i.access == Access::OwnOff => said.push((tr("Your own VRChat account does not share its friends in common, so VRChat shows you nobody's. You can change that in VRChat's settings.").into(), Some(widgets::Tone::Warn))),
        Some(i) if i.access == Access::OlderThere => said.push((tr("VRChat goes through another of your devices, whose N4N0 cannot ask for this yet. Update N4N0 there.").into(), Some(widgets::Tone::Warn))),
        Some(i) if i.progress.read < i.progress.friends || !matches!(i.crawl.doing, Doing::Done) => {
            let next_in = if up.staged { 4 } else { seconds_to(i.crawl.next_at) };
            let p = i.progress;
            let mut words = if p.read < p.friends || i.old == 0 {
                orbiters_i18n::tr!("{read} of {total} friends read", read = thousands(p.read), total = thousands(p.friends))
            } else {
                orbiters_i18n::tr_n("All there, {count} from a while ago is read again", "All there, {count} from a while ago are read again", i.old as u64)
            };
            let left = gx::time_left(p, next_in, &fg::BUDGET);
            if left > 0 && !signed_out(&i.crawl) {
                words = format!("{words} · {}", orbiters_i18n::tr!("about {time} left", time = wait_words(left)));
            }
            progress = Some((ui.painter().layout_job(Txt::new(words, 12.5).weight(weight::SEMIBOLD).color(Color32::PLACEHOLDER).job(KEY_W.min(body.width() - 24.0) - 28.0)), p.read as f32 / p.friends.max(1) as f32));
            let live = !matches!(i.crawl.doing, Doing::Paused(_) | Doing::SignedOut);
            let doing = doing_words(&i.crawl, next_in);
            if !doing.is_empty() {
                said.push((doing, Some(if live { widgets::Tone::Ok } else { widgets::Tone::Warn })));
            }
            said.push((tr("It reads only while this is open. Only you see it, on your own computers.").into(), None));
            sign_in = signed_out(&i.crawl);
            if next_in > 0 && !up.staged {
                ctx.request_repaint_after(std::time::Duration::from_secs(1));
            }
        }
        _ => {}
    }
    said.extend(input.and_then(came_from).map(|words| (words, None)));
    let mut counts: Vec<(Standing, String)> = Vec::new();
    if let Some(s) = &up.shown {
        let n = |k: Standing| s.map.count(k);
        for (k, words) in [
            (Standing::Among, orbiters_i18n::tr_n("{count} among those they know", "{count} among those they know", n(Standing::Among) as u64)),
            (Standing::Aside, orbiters_i18n::tr_n("{count} knows only someone beside the rest", "{count} know only each other, beside the rest", n(Standing::Aside) as u64)),
            (Standing::NoneInCommon, orbiters_i18n::tr_n("{count} has no friend in common with you", "{count} have no friend in common with you", n(Standing::NoneInCommon) as u64)),
            (Standing::NotShared, orbiters_i18n::tr_n("{count} does not share theirs", "{count} do not share theirs", n(Standing::NotShared) as u64)),
            (Standing::NotAsked, orbiters_i18n::tr_n("{count} not read yet", "{count} not read yet", n(Standing::NotAsked) as u64)),
        ] {
            if n(k) > 0 {
                counts.push((k, words));
            }
        }
    }
    let w = KEY_W.min(body.width() - 24.0);
    let room = w - 28.0;
    let wrapped: Vec<(std::sync::Arc<egui::Galley>, Option<widgets::Tone>)> = said.into_iter().map(|(words, tone)| {
        // (Coloured where they are drawn: what can be read on the pane is known only then.)
        let txt = Txt::new(words, 12.5).color(Color32::PLACEHOLDER);
        (ui.painter().layout_job(txt.job(room - if tone.is_some() { 18.0 } else { 0.0 })), tone)
    }).collect();
    let h = 24.0 + progress.as_ref().map_or(0.0, |(words, _)| 17.0 + words.size().y) + wrapped.iter().map(|(g, _)| g.size().y + 7.0).sum::<f32>() + if sign_in { 40.0 } else { 0.0 } + if counts.is_empty() || (wrapped.is_empty() && progress.is_none()) { 0.0 } else { 8.0 } + 20.0 * counts.len() as f32 - 4.0;
    if h > body.height() - 20.0 {
        return;
    }
    let r = Rect::from_min_size(pos2(body.left() + 12.0, body.bottom() - 12.0 - h), vec2(w, h));
    let p = ui.painter().clone();
    let pane = orbiters_ui::glass::pane_over(&p, Id::unique("friends-graph-key"), r, 14.0, theme::alpha(theme::surface_strong(), 0.95));
    pane.outline(&p, r, theme::squircle(14.0));
    let _words = theme::wear(&pane.tokens());
    ui.interact(r, Id::unique("friends-graph-key-plate"), Sense::hover());
    let (x, mut y) = (r.left() + 14.0, r.top() + 12.0);
    if let Some((words, done)) = &progress {
        let track = Rect::from_min_size(pos2(x, y), vec2(room, 6.0));
        p.rect_filled(track, theme::radius(3.0), theme::white(0.08));
        if *done > 0.0 {
            p.rect_filled(Rect::from_min_size(track.min, vec2((room * done.min(1.0)).max(6.0), 6.0)), theme::radius(3.0), theme::accent());
        }
        p.galley(pos2(x, y + 10.0), words.clone(), theme::fg());
        y += 17.0 + words.size().y;
    }
    for (galley, tone) in &wrapped {
        let mut at = x;
        if let Some(tone) = tone {
            widgets::status_dot(&p, pos2(x + 5.0, y + 8.0), *tone, false);
            at += 18.0;
        }
        p.galley(pos2(at, y), galley.clone(), if tone.is_some() { theme::fg_2() } else { theme::fg_3() });
        y += galley.size().y + 7.0;
    }
    if sign_in {
        let b = widgets::Button::new(tr("Sign in to VRChat")).icon(icons::SIGN_IN).variant(widgets::Variant::Primary).size(widgets::Size::Sm).id_salt("friends-graph-sign-in");
        let bw = b.desired_width(ui);
        if widgets::activated(&b.show_at(ui, Rect::from_min_size(pos2(x, y), vec2(bw, 32.0)))) {
            cx.go = Some(crate::pages::Go::VrchatAccount);
        }
        y += 40.0;
    }
    if !counts.is_empty() && !(wrapped.is_empty() && progress.is_none()) {
        p.hline(x..=x + room, y, Stroke::new(1.0, theme::white(0.07)));
        y += 8.0;
    }
    for (k, words) in &counts {
        let c = pos2(x + 5.0, y + 8.0);
        match k {
            Standing::Among => { p.circle_filled(c, 4.5, theme::fg_2()); }
            Standing::Aside | Standing::NoneInCommon => { p.circle_filled(c, 4.0, theme::fg_4()); }
            Standing::NotShared => widgets::icon(&p, c, icons::LOCK_SIMPLE, 12.0, theme::fg_3()),
            Standing::NotAsked => { p.circle_stroke(c, 3.5, Stroke::new(1.5, theme::fg_4())); }
        };
        widgets::text_truncated(&p, pos2(x + 18.0, c.y), Align2::LEFT_CENTER, &Txt::new(words, 12.5).color(theme::fg_2()), room - 18.0);
        y += 20.0;
    }
}

#[cfg(test)]
mod tests {
    use crate::app::App;
    use crate::screenshot::{b1233_groups_3d::signed_in, b1260_graph as scene, idle_snapshot, launcher};
    use egui::{pos2, Event, Key, Modifiers, Pos2, RawInput, Rect, ViewportId};

    /// The pictures come to rest and ask for no frame of their own any more; Escape takes them back and leaves nothing of the window.
    #[test]
    fn it_comes_to_rest_and_escape_takes_it_back() {
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        let snapshot = signed_in(&idle_snapshot(&Default::default(), &[]));
        let ctl = crate::controller::Controller::new(orbiters_core::settings::Settings::default());
        ctl.set_snapshot(snapshot);
        let mut app = App::offline(std::sync::Arc::new(crate::backend::Local::new(ctl)));
        app.set_page(crate::pages::Page::Home, 0.0);
        launcher::stand_in(&ctx, &mut app, scene::list(40));
        let mut t = 0.0;
        // Whether another frame is asked for at once after `seconds`.
        let mut run = |app: &mut App, seconds: f64, events: Vec<Event>| {
            let (mut at_once, mut events) = (false, Some(events));
            for _ in 0..((seconds * 60.0) as usize).max(1) {
                t += 1.0 / 60.0;
                let mut raw = RawInput { screen_rect: Some(Rect::from_min_max(Pos2::ZERO, pos2(1280.0, 820.0))), time: Some(t), focused: true, events: events.take().unwrap_or_default(), ..Default::default() };
                raw.viewports.entry(ViewportId::ROOT).or_default().focused = Some(true);
                app.logic_offline(&ctx);
                let mut out = ctx.run_ui(raw, |ui| app.draw(ui));
                out.textures_delta.clear();
                at_once = out.viewport_output.get(&ViewportId::ROOT).is_some_and(|v| v.repaint_delay.is_zero());
            }
            at_once
        };
        run(&mut app, 1.0, vec![]);
        scene::open(&ctx, &mut app, orbiters_core::friend_graph::made_up(40, 40, 2));
        assert!(run(&mut app, 0.5, vec![]), "they fly");
        assert!(!run(&mut app, 5.0, vec![]), "nothing moves: {:?}", ctx.repaint_causes());
        assert!(app.home_mut().launcher_mut().graph_up());
        let escape = |pressed| Event::Key { key: Key::Escape, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
        run(&mut app, 0.1, vec![escape(true), escape(false)]);
        assert!(!app.home_mut().launcher_mut().graph_up());
        run(&mut app, 2.0, vec![]);
        assert!(app.home_mut().launcher_mut().graph.up.is_none());
    }
}
