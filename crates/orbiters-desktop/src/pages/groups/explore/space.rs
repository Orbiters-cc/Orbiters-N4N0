//! Explore groups in 3D (batch 1233, row 26; owner: "make it possible to switch from a 2D graph (current) to a new 3D graph
//! view"): the same groups, colours, names and presses as the 2D graph, laid out in space
//! ([`orbiters_core::group_explore::space`]).
//!
//! - A drag turns the picture about the point it is looked at, a right drag (or Shift) moves it, the wheel goes nearer to
//!   what is under the pointer; let go, it runs out softly. A press chooses a group, which comes to the middle.
//! - What is far is smaller and fades into the card; balls are shaded; links are faint until a group is pointed at.
//! - Names: each coloured community on its ball (its largest group's, as on its chip), the largest groups, and those one has
//!   come close to; never two over each other, never of what is hidden behind something nearer.
//!
//! Nothing is drawn while nothing moves ([`Space::show`] asks for a frame only then).
use super::space_gpu::{self as gpu, Mark, Marks};
use super::{community_color, name_of, tip, zoom_place, zoom_row, Explore, Shown, EASE};
use eframe::egui_wgpu;
use egui::{pos2, vec2, Align2, CursorIcon, PointerButton, Pos2, Rect, Sense, Ui, Vec2};
use orbiters_core::app_log::OrLog as _;
use orbiters_core::group_explore::{self as gx, space::P3, View};
use orbiters_i18n::tr;
use orbiters_ui::anim;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets;
use std::collections::HashMap;
use std::path::Path;

/// How tall the view is seen (radians): narrow enough that balls at the sides stay round.
const FOV: f32 = 0.72;
const TURN: f32 = 0.0052;
/// How fast a turn, a move and a zoom run out once let go (a second).
const DRAG: f32 = 4.2;
const ZOOM_CATCH: f32 = 14.0;
const FLIGHT: f64 = 0.6;
const DIST: (f32, f32) = (60.0, 14_000.0);
/// A group's ball, times the size it has in 2D: small beside the room between them, so that links show.
const BALL: f32 = 0.56;
/// Names shown at once at most, and how quickly they come and go (a second).
const NAMES: usize = 12;
const NAME_FADE: f32 = 6.0;
/// How it may stand when it opens: a little from above. Of these and of every way round, the one from which its communities
/// hide the least of each other.
const OPENS: [f32; 4] = [0.12, 0.22, 0.32, 0.42];
/// The part of the stage's height and width what is framed takes.
const FRAMED: f32 = 0.84;
/// The groups closest to a chosen one that are framed with it.
const FRAMED_WITH: usize = 14;

fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn along(a: P3, d: P3, k: f32) -> P3 {
    [a[0] + d[0] * k, a[1] + d[1] * k, a[2] + d[2] * k]
}
fn dot(a: P3, b: P3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Where the picture is looked at from.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Camera {
    yaw: f32,
    pitch: f32,
    dist: f32,
    /// The point looked at, about which it turns.
    at: P3,
}

/// A camera's axes, worked out once a frame.
struct Eye {
    right: P3,
    up: P3,
    ahead: P3,
    from: P3,
    focal: f32,
    middle: Vec2,
}

impl Camera {
    fn eye(&self, stage: Vec2) -> Eye {
        let ((sy, cy), (sp, cp)) = (self.yaw.sin_cos(), self.pitch.sin_cos());
        let ahead = [-sy * cp, -sp, -cy * cp];
        Eye { right: [cy, 0.0, -sy], up: [-sy * sp, cp, -cy * sp], ahead, from: along(self.at, ahead, -self.dist), focal: 0.5 * stage.y / (0.5 * FOV).tan(), middle: stage * 0.5 }
    }
}

impl Eye {
    /// A place on the stage (points from its corner) and how far ahead it is; `None` behind the eye or right before it.
    fn see(&self, p: P3) -> Option<(Vec2, f32)> {
        let d = sub(p, self.from);
        let z = dot(d, self.ahead);
        (z > 12.0).then(|| (self.middle + vec2(dot(d, self.right), -dot(d, self.up)) * (self.focal / z), z))
    }
}

pub(super) struct Space {
    camera: Option<Camera>,
    /// Radians and points a second, once let go.
    spin: Vec2,
    slide: Vec2,
    /// How much nearer it still goes (the logarithm of the distance), and towards which point of the stage.
    nearer: f32,
    towards: Vec2,
    flight: Option<(Camera, Camera, f64)>,
    /// How much of each name shows, by [`Name::key`].
    names: HashMap<u32, f32>,
    /// The group flown to last.
    chosen: Option<String>,
    last: f64,
    /// The person turned it once: the words on how to are no longer needed.
    turned: bool,
    /// Where it was drawn last.
    #[cfg(test)]
    stage: Rect,
}

impl Default for Space {
    fn default() -> Self {
        Self { camera: None, spin: Vec2::ZERO, slide: Vec2::ZERO, nearer: 0.0, towards: Vec2::ZERO, flight: None, names: HashMap::new(), chosen: None, last: 0.0, turned: false, #[cfg(test)] stage: Rect::NOTHING }
    }
}

/// What of a graph in space is what, worked out once a layout.
pub(super) struct Body {
    /// On the belt around: what no shared friend joins to the rest.
    apart: Vec<bool>,
    /// How many links join two communities.
    across: usize,
    /// How far from its middle the picture goes, the belt aside.
    reach: f32,
    /// Each named community's middle and how far its groups are from it, by community: those of 12 groups or more.
    communities: Vec<(P3, f32)>,
    /// The turn it opens at.
    opens: (f32, f32),
}

impl Body {
    pub(super) fn of(graph: &gx::Graph, places: &[P3]) -> Self {
        if places.is_empty() {
            return Self { apart: Vec::new(), across: 0, reach: 1.0, communities: Vec::new(), opens: (0.0, OPENS[2]) };
        }
        let apart: Vec<bool> = gx::space::apart(graph).iter().map(Option::is_some).collect();
        let far = |p: P3| dot(p, p).sqrt();
        let reach = places.iter().zip(&apart).filter(|(_, a)| !**a).map(|(p, _)| far(*p)).fold(1.0f32, f32::max);
        let named = graph.communities.iter().take_while(|c| c.size >= 12).count();
        let mut communities = vec![([0.0f32; 3], 0.0f32); named];
        for (node, p) in graph.nodes.iter().zip(places) {
            if let Some(c) = communities.get_mut(node.community as usize) {
                c.0 = along(c.0, *p, 1.0 / graph.communities[node.community as usize].size as f32);
            }
        }
        for (node, p) in graph.nodes.iter().zip(places) {
            if let Some(c) = communities.get_mut(node.community as usize) {
                c.1 += far(sub(*p, c.0)) / graph.communities[node.community as usize].size as f32;
            }
        }
        // How much of the balls lies over each other, seen from there (they are far enough for size to say it without depth).
        let hides = |yaw: f32, pitch: f32| {
            let eye = Camera { yaw, pitch, dist: reach * 3.0, at: [0.0; 3] }.eye(Vec2::splat(1000.0));
            let seen: Vec<(Vec2, f32)> = communities.iter().take(8).filter_map(|(c, wide)| eye.see(*c).map(|(at, z)| (at, 1.4 * wide * eye.focal / z))).collect();
            let mut over = 0.0;
            for (k, a) in seen.iter().enumerate() {
                for b in &seen[k + 1..] {
                    over += (a.1 + b.1 - (a.0 - b.0).length()).max(0.0).powi(2);
                }
            }
            over
        };
        let turns = OPENS.into_iter().flat_map(|pitch| (0..48).map(move |k| (k as f32 * std::f32::consts::TAU / 48.0, pitch)));
        let opens = turns.map(|t| (hides(t.0, t.1), t)).min_by(|a, b| a.0.total_cmp(&b.0)).map_or((0.0, OPENS[2]), |(_, t)| t);
        let of = |i: u32| graph.nodes[i as usize].community;
        let across = graph.links.iter().filter(|l| of(l.a) != of(l.b)).count();
        Self { apart, across, reach, communities, opens }
    }
}

fn ease(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(4)
}

impl Space {
    /// The camera from which a community, or the whole picture but its belt, is in view, turned as it is. (A few outliers do
    /// not make the rest small.)
    fn whole(s: &Shown, turn: (f32, f32), stage: Vec2, community: Option<u32>) -> Option<Camera> {
        let kept: Vec<P3> = s.graph.nodes.iter().zip(&s.pos3).zip(&s.solid.apart).filter(|((n, _), apart)| community.map_or(!**apart, |c| n.community == c)).map(|((_, p), _)| *p).collect();
        Self::framed(&kept, turn, stage, 0.01)
    }

    /// The camera from which a group and those closest to it are in view, turned as it is.
    fn around(s: &Shown, i: usize, turn: (f32, f32), stage: Vec2) -> Option<Camera> {
        let at = s.pos3[i];
        // (Its links come the strongest first.)
        let mut near: Vec<P3> = s.near[i].iter().take(FRAMED_WITH).map(|j| s.pos3[*j as usize]).collect();
        // Room for its ball, and the group itself never at the edge.
        let own = 40.0;
        near.extend([[own, 0.0, 0.0], [-own, 0.0, 0.0], [0.0, own, 0.0], [0.0, -own, 0.0]].map(|d| along(at, d, 1.0)));
        Self::framed(&near, turn, stage, 0.0)
    }

    /// The camera from which `kept` fill the stage, but for the outermost `aside` of them on each side.
    fn framed(kept: &[P3], turn: (f32, f32), stage: Vec2, aside: f32) -> Option<Camera> {
        if kept.is_empty() {
            return None;
        }
        let n = kept.len() as f32;
        let mut camera = Camera { yaw: turn.0, pitch: turn.1, dist: 1.0, at: kept.iter().fold([0.0; 3], |a, p| along(a, *p, 1.0 / n)) };
        let nth = |mut v: Vec<f32>, q: f32| {
            v.sort_by(f32::total_cmp);
            v[((v.len() - 1) as f32 * q).round() as usize]
        };
        let half = (stage * 0.5 * FRAMED).max(Vec2::splat(20.0));
        for _ in 0..3 {
            let eye = camera.eye(stage);
            let seen: Vec<P3> = kept.iter().map(|p| { let d = sub(*p, camera.at); [dot(d, eye.right), dot(d, eye.up), dot(d, eye.ahead)] }).collect();
            // Its middle in the middle, then as near as its sides allow at the depth they are at.
            let mid = |k: usize| 0.5 * (nth(seen.iter().map(|p| p[k]).collect(), aside) + nth(seen.iter().map(|p| p[k]).collect(), 1.0 - aside));
            let (x, y) = (mid(0), mid(1));
            camera.dist = nth(seen.iter().map(|p| ((p[0] - x).abs() * eye.focal / half.x).max((p[1] - y).abs() * eye.focal / half.y) - p[2]).collect(), 1.0 - aside).clamp(DIST.0 * 2.0, DIST.1);
            camera.at = along(along(camera.at, eye.right, x), eye.up, y);
        }
        Some(camera)
    }

    fn fly(&mut self, ctx: &egui::Context, to: Camera, now: f64) {
        (self.spin, self.slide, self.nearer) = (Vec2::ZERO, Vec2::ZERO, 0.0);
        match self.camera.filter(|_| anim::is_live(ctx)) {
            Some(from) => self.flight = Some((from, to, now)),
            None => self.camera = Some(to),
        }
    }

    /// The camera at `now`, moved by the person and by what still runs out; whether it moves on.
    fn steer(&mut self, ui: &Ui, resp: &egui::Response, stage: Rect, now: f64) -> bool {
        let dt = (now - self.last).clamp(0.0, 0.05) as f32;
        self.last = now;
        let live = anim::is_live(ui.ctx());
        let Some(mut c) = self.camera else { return false };
        let shift = ui.input(|i| i.modifiers.shift);
        let turning = resp.dragged_by(PointerButton::Primary) && !shift;
        let moving = resp.dragged() && !turning;
        let scroll = if resp.hovered() { ui.input(|i| i.smooth_scroll_delta.y + i.zoom_delta().ln() * 200.0) } else { 0.0 };
        if turning || moving || scroll.abs() > 0.01 {
            self.flight = None;
        }
        if let Some((from, to, at)) = self.flight {
            let t = ((now - at) / FLIGHT).clamp(0.0, 1.0) as f32;
            let k = t * t * (3.0 - 2.0 * t);
            let mix = |a: f32, b: f32| a + (b - a) * k;
            c = Camera { yaw: mix(from.yaw, to.yaw), pitch: mix(from.pitch, to.pitch), dist: (mix(from.dist.ln(), to.dist.ln())).exp(), at: along(from.at, sub(to.at, from.at), k) };
            self.camera = Some(c);
            if t >= 1.0 {
                (self.camera, self.flight) = (Some(to), None);
            }
            return true;
        }
        // Pressed: it holds still, or follows the pointer.
        if resp.is_pointer_button_down_on() {
            (self.spin, self.slide) = (Vec2::ZERO, Vec2::ZERO);
        }
        let (mut turn, mut slide) = (Vec2::ZERO, Vec2::ZERO);
        if turning {
            turn = resp.drag_delta() * TURN;
            self.turned = true;
        } else if moving {
            slide = resp.drag_delta();
            self.turned = true;
        } else if resp.drag_stopped() && live {
            // (The pointer's own speed: held still before it is let go, nothing runs on.)
            let v = ui.input(|i| i.pointer.velocity());
            if resp.drag_stopped_by(PointerButton::Primary) && !shift { self.spin = v * TURN } else { self.slide = v }
        }
        if !turning && !moving {
            turn = self.spin * dt;
            slide = self.slide * dt;
            let k = (-DRAG * dt).exp();
            self.spin *= k;
            self.slide *= k;
            if self.spin.length() < 0.012 {
                self.spin = Vec2::ZERO;
            }
            if self.slide.length() < 3.0 {
                self.slide = Vec2::ZERO;
            }
        }
        c.yaw -= turn.x;
        c.pitch = (c.pitch + turn.y).clamp(-1.45, 1.45);
        let eye = c.eye(stage.size());
        let unit = c.dist / eye.focal;
        c.at = along(along(c.at, eye.right, -slide.x * unit), eye.up, slide.y * unit);
        if scroll.abs() > 0.01 {
            self.nearer += scroll * 0.0025;
            self.towards = resp.hover_pos().map_or(Vec2::ZERO, |p| p - stage.center());
        }
        if self.nearer != 0.0 {
            self.turned = true;
            let step = if !live || self.nearer.abs() < 0.002 { self.nearer } else { self.nearer * (1.0 - (-ZOOM_CATCH * dt).exp()) };
            self.nearer -= step;
            let was = c.dist;
            c.dist = (c.dist * (-step).exp()).clamp(DIST.0, DIST.1);
            // What is under the pointer stays under it.
            let k = (was - c.dist) / eye.focal;
            c.at = along(along(c.at, eye.right, self.towards.x * k), eye.up, -self.towards.y * k);
        }
        self.camera = Some(c);
        self.spin != Vec2::ZERO || self.slide != Vec2::ZERO || self.nearer != 0.0
    }
}

/// A node as it is seen this frame.
#[derive(Clone, Copy)]
struct Seen {
    at: Vec2,
    z: f32,
    r: f32,
    /// 0 near, 1 lost in the distance.
    far: f32,
}

pub(super) fn show(ui: &mut Ui, e: &mut Explore, stage: Rect, now: f64) {
    let ctx = ui.ctx().clone();
    let p = ui.painter_at(stage);
    let resp = ui.interact(stage, ui.scope_id().with("explore-graph-3d"), Sense::click_and_drag());
    let Explore { shown, space, focus, selected, hover, fitted, said, .. } = e;
    let Some(s) = shown.as_ref() else { return };
    let size = stage.size();
    #[cfg(test)]
    {
        space.stage = stage;
    }
    if !*fitted || space.camera.is_none() {
        *fitted = true;
        let first = space.camera.is_none();
        let turn = space.camera.map_or(s.solid.opens, |c| (c.yaw, c.pitch));
        if let Some(to) = Space::whole(s, turn, size, *focus) {
            if first {
                // It opens with a short turn into place: it says it is a space.
                space.camera = Some(Camera { yaw: to.yaw - 0.55, dist: to.dist * 1.25, ..to });
                space.chosen = None;
            }
            space.fly(&ctx, to, now);
        }
    }
    let index = |id: &str| s.graph.nodes.iter().position(|n| s.input.groups[n.group as usize].id == id);
    let chosen = selected.as_deref().and_then(index);
    // A group chosen (here, or in the details' closest groups) and those closest to it come to fill the stage.
    if space.chosen != *selected {
        space.chosen = selected.clone();
        if let (Some(i), Some(c)) = (chosen, space.camera) {
            if let Some(to) = Space::around(s, i, (c.yaw, c.pitch), size) {
                space.fly(&ctx, to, now);
            }
        }
    }
    let mut moves = space.steer(ui, &resp, stage, now);
    let Some(camera) = space.camera else { return };
    let eye = camera.eye(size);

    // Eased into place once after a rebuild, then still.
    let t = s.from3.as_ref().map_or(1.0, |(_, at)| ((now - at) / EASE).clamp(0.0, 1.0) as f32);
    moves |= t < 1.0;
    let place = |i: usize| match &s.from3 {
        Some((from, _)) if t < 1.0 => along(from[i], sub(s.pos3[i], from[i]), ease(t)),
        _ => s.pos3[i],
    };
    // The distance fades from the nearest of the picture to its farthest.
    let reach = s.solid.reach;
    let (near_z, far_z) = ((camera.dist - reach).max(0.0), camera.dist + reach);
    let far = |z: f32| {
        let k = ((z - near_z) / (far_z - near_z).max(1.0)).clamp(0.0, 1.0);
        0.70 * k * k * (3.0 - 2.0 * k)
    };
    let seen: Vec<Option<Seen>> = (0..s.graph.nodes.len())
        .map(|i| eye.see(place(i)).map(|(at, z)| Seen { at, z, r: (BALL * gx::radius(s.graph.nodes[i].weight, s.max) * eye.focal / z * if s.solid.apart[i] { 0.6 } else { 1.0 }).max(1.2), far: far(z) }))
        .collect();
    let inside = |v: &Seen| Rect::from_min_size(Pos2::ZERO, size).expand(v.r).contains(v.at.to_pos2());

    // The group under the pointer: the nearest one it is on, else the one it is closest to. None while the picture turns.
    let busy = resp.dragged() || space.flight.is_some() || space.spin.length() > 0.2;
    let pointer = resp.hover_pos().filter(|_| !busy);
    let hit = pointer.and_then(|at| {
        let at = at - stage.min;
        let on = |v: &Seen| (at - v.at).length() - v.r;
        let all = || seen.iter().enumerate().filter_map(|(i, v)| v.map(|v| (i, v)));
        // (What is dimmed lies behind the rest.)
        let dim = |i: usize| match chosen {
            Some(c) => i != c && !s.near[c].contains(&(i as u32)),
            None => focus.is_some_and(|c| s.graph.nodes[i].community != c),
        };
        let over = all().filter(|(_, v)| on(v) <= 0.0).min_by(|a, b| dim(a.0).cmp(&dim(b.0)).then(a.1.z.total_cmp(&b.1.z)));
        over.or_else(|| all().filter(|(_, v)| on(v) <= 5.0).min_by(|a, b| on(&a.1).total_cmp(&on(&b.1)))).map(|(i, _)| i)
    });
    *hover = hit;
    if hit.is_some() {
        ctx.set_cursor_icon(CursorIcon::PointingHand);
    } else if resp.dragged() {
        ctx.set_cursor_icon(CursorIcon::Grabbing);
    }
    let anchor = hit.or(chosen);
    let beside: Option<&Vec<u32>> = anchor.map(|a| &s.near[a]);
    let lit = |i: usize| match (anchor, beside) {
        (Some(a), Some(n)) => i == a || n.contains(&(i as u32)),
        _ => focus.is_none_or(|c| s.graph.nodes[i].community == c),
    };
    let lights: Vec<bool> = (0..seen.len()).map(lit).collect();

    // The marks, the farthest first.
    let ground = theme::mix(theme::ink_950(), theme::ink_850(), 0.92);
    let ink = theme::fg_3();
    // Those between communities are a haze when they are many: the more there are, the lighter each.
    let across = 0.12 * (400.0 / s.solid.across.max(400) as f32).sqrt();
    let mut marks: Vec<(f32, Mark)> = Vec::with_capacity(s.graph.links.len() + seen.len() + 1);
    let view = Rect::from_min_size(Pos2::ZERO, size);
    // What is dimmed never lies over what is lit.
    let behind = |lit: bool| if lit { 0.0 } else { 1e6 };
    for l in &s.graph.links {
        let (a, b) = (l.a as usize, l.b as usize);
        let (Some(va), Some(vb)) = (&seen[a], &seen[b]) else { continue };
        if !view.intersects(Rect::from_two_pos(va.at.to_pos2(), vb.at.to_pos2())) {
            continue;
        }
        let of_anchor = anchor.is_some_and(|x| a == x || b == x);
        let on = if anchor.is_some() { of_anchor } else { lights[a] && lights[b] };
        let same = s.graph.nodes[a].community == s.graph.nodes[b].community;
        if !on && !same {
            continue;
        }
        let strong = if of_anchor { 0.85 } else if !on { 0.02 } else if same { 0.24 } else { across };
        let color = if same { community_color(s.graph.nodes[a].community) } else { ink };
        let end = |v: &Seen| theme::alpha(color, strong * (1.0 - v.far * if of_anchor { 0.5 } else { 0.95 })).to_array();
        let wide = |v: &Seen| (if of_anchor { 1.0 } else { 0.5 }) * (camera.dist / v.z).clamp(0.6, 2.0);
        // At the middle of its length: over what is behind it, under what is before.
        marks.push((0.5 * (va.z + vb.z) + behind(on), Mark { a: va.at.into(), b: vb.at.into(), size: [wide(va), wide(vb)], color: [end(va), end(vb)], kind: gpu::LINK }));
    }
    for (i, v) in seen.iter().enumerate() {
        let Some(v) = v.as_ref().filter(|v| inside(v)) else { continue };
        let node = &s.graph.nodes[i];
        let lit = lights[i];
        // Flown through: what is right before the eye does not cover the rest.
        let clear = ((90.0 - v.r) / 30.0).clamp(0.0, 1.0);
        if clear == 0.0 {
            continue;
        }
        let show = if lit { clear } else { 0.16 * clear };
        // The belt stays in the background.
        let fade = if anchor.is_some() && lit { v.far * 0.5 } else if s.solid.apart[i] && *focus != Some(node.community) { 0.72 + 0.2 * v.far } else { v.far };
        let color = theme::alpha(theme::mix(community_color(node.community), ground, fade), show);
        let kind = if node.mine && s.graph.view == View::Friends { gpu::RING } else { gpu::BALL };
        let rim = (v.r * 0.16).clamp(0.6, 2.0);
        marks.push((v.z + behind(lit), Mark { a: v.at.into(), b: [0.0; 2], size: [v.r, rim], color: [color.to_array(), theme::alpha(ground, show * 0.9).to_array()], kind }));
        if Some(i) == chosen {
            marks.push((v.z - 0.01, Mark { a: v.at.into(), b: [0.0; 2], size: [v.r + 6.0, 2.5], color: [theme::fg().to_array(); 2], kind: gpu::HALO }));
        }
    }
    marks.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
    p.add(egui_wgpu::Callback::new_paint_callback(stage, Marks { marks: marks.into_iter().map(|(_, m)| m).collect(), size: [size.x, size.y] }));

    let look = Look { stage, eye: &eye, seen: &seen, lights: &lights, far: &far, anchor, tipped: hit.filter(|h| Some(*h) != chosen), focus: *focus };
    moves |= names(ui, &p, s, space, &look);

    if let (Some(i), Some(at)) = (hit, pointer) {
        if Some(i) != chosen {
            tip(ui, &p, stage, at, s, i);
        }
    }
    if !space.turned && focus.is_none() && chosen.is_none() && stage.width() > 560.0 && !s.input.crawl.busy() {
        widgets::text(&p, pos2(stage.left() + 20.0, stage.bottom() - 30.0), Align2::LEFT_CENTER, &Txt::new(tr("Drag to turn · right-drag to move · scroll to zoom"), 12.5).color(theme::fg_3()));
    }
    let (zoom_by, fit) = zoom_row(ui, stage);
    if let Some(f) = zoom_by {
        space.nearer += f.ln();
        space.towards = Vec2::ZERO;
        moves = true;
    }
    let press = resp.clicked().then_some(hit);
    if fit {
        *focus = None;
        *fitted = false;
        moves = true;
    }
    if let Some(hit) = press {
        *selected = hit.map(|i| s.input.groups[s.graph.nodes[i].group as usize].id.clone());
        *said = None;
        moves = true;
    }
    if moves {
        ctx.request_repaint();
    }
}

/// A frame as it is seen, for its names.
struct Look<'a> {
    stage: Rect,
    eye: &'a Eye,
    seen: &'a [Option<Seen>],
    lights: &'a [bool],
    far: &'a dyn Fn(f32) -> f32,
    anchor: Option<usize>,
    /// The one whose tip shows: its name is in it.
    tipped: Option<usize>,
    focus: Option<u32>,
}

/// A name that may show: whose, where, and before which others.
struct Name {
    /// The group's index, or a community's from the top down.
    key: u32,
    node: usize,
    at: Vec2,
    /// Below the ball by this much; a community's stands on its middle.
    below: Option<f32>,
    z: f32,
    far: f32,
    first: (bool, bool, bool),
}

/// The names; whether one still comes or goes.
fn names(ui: &Ui, p: &egui::Painter, s: &Shown, space: &mut Space, look: &Look) -> bool {
    let live = anim::is_live(ui.ctx());
    let dt = ui.input(|i| i.stable_dt).min(0.05);
    let within = look.stage.shrink(8.0);
    let beside: Option<&Vec<u32>> = look.anchor.map(|a| &s.near[a]);
    let was = |key: u32| space.names.get(&key).is_some_and(|a| *a > 0.5);
    let mut want: Vec<Name> = Vec::new();
    // The communities' own, while they are seen from outside and nothing is pointed at.
    let balls: Vec<Option<(Vec2, f32, f32)>> = s.solid.communities.iter().map(|(c, wide)| look.eye.see(*c).map(|(at, z)| (at, z, wide * look.eye.focal / z))).collect();
    let mut named = vec![false; s.graph.communities.len()];
    if look.anchor.is_none() {
        for (c, ball) in balls.iter().enumerate() {
            let Some((at, z, r)) = *ball else { continue };
            // (The grey ones have no colour to tell them by: only the eight that have.)
            let hidden = balls.iter().enumerate().any(|(o, b)| o != c && b.is_some_and(|(oat, oz, or)| oz < z && (oat - at).length() < 0.75 * or));
            if c >= 8 || look.focus.is_some_and(|f| f as usize != c) || r > 0.45 * look.stage.height() || hidden {
                continue;
            }
            named[c] = true;
            want.push(Name { key: u32::MAX - c as u32, node: s.graph.communities[c].top as usize, at, below: None, z, far: (look.far)(z), first: (false, true, was(u32::MAX - c as u32)) });
        }
    }
    for (i, v) in look.seen.iter().enumerate() {
        let Some(v) = v else { continue };
        let node = &s.graph.nodes[i];
        let show = match beside {
            _ if Some(i) == look.tipped => false,
            _ if Some(i) == look.anchor => true,
            Some(n) => n.len() <= 24 && n.contains(&(i as u32)),
            None => {
                let top = s.graph.communities[node.community as usize].top as usize == i;
                look.lights[i] && !(top && named[node.community as usize]) && (gx::radius(node.weight, s.max) >= s.label_floor || v.r >= 11.0 || (look.focus.is_some() && v.r >= 7.0))
            }
        };
        if show && v.r < 80.0 {
            want.push(Name { key: node.group, node: i, at: v.at, below: Some(v.r + 4.0), z: v.z, far: v.far, first: (Some(i) == look.anchor, false, was(node.group)) });
        }
    }
    // The one pointed at, the communities, those that show already (so that they do not take turns), then the largest.
    want.sort_by(|a, b| b.first.cmp(&a.first).then(s.graph.nodes[b.node].weight.total_cmp(&s.graph.nodes[a.node].weight)).then(a.node.cmp(&b.node)));
    let boxed = |n: &Name| {
        let size = widgets::text_size(ui, &Txt::new(name_of(s, n.node), text_size(n)).weight(weight::SEMIBOLD));
        let dot = if n.below.is_none() { 14.0 } else { 0.0 };
        let size = vec2(size.x.min(190.0) + 10.0 + dot, size.y + 3.0);
        let middle = look.stage.min + n.at;
        match n.below {
            Some(d) => Rect::from_min_size(middle + vec2(-size.x / 2.0, d), size),
            None => Rect::from_center_size(middle, size),
        }
    };
    let mut on: Vec<(Name, Rect)> = Vec::new();
    let buttons = zoom_place(look.stage).expand(4.0);
    for n in want.into_iter().take(200) {
        if on.len() >= NAMES {
            break;
        }
        let r = boxed(&n);
        if !within.contains_rect(r) || buttons.intersects(r) || on.iter().any(|(_, b)| b.expand(3.0).intersects(r)) {
            continue;
        }
        // Behind a nearer group: its name would be read as that one's.
        if n.below.is_some() && !n.first.0 && look.seen.iter().flatten().any(|o| o.z < n.z - 1.0 && (o.at - n.at).length() < o.r) {
            continue;
        }
        on.push((n, r));
    }
    // One that goes is drawn no more where it was: it fades only as it comes.
    let mut moves = false;
    let before = std::mem::take(&mut space.names);
    for (n, _) in &on {
        let a = before.get(&n.key).copied().unwrap_or(0.0);
        let a = if live { (a + NAME_FADE * dt).min(1.0) } else { 1.0 };
        moves |= a < 1.0;
        space.names.insert(n.key, a);
    }
    on.sort_by(|a, b| b.0.z.total_cmp(&a.0.z));
    let ground = theme::ink_950();
    for (n, r) in &on {
        let a = space.names[&n.key] * if n.first.0 { 1.0 } else { 1.0 - 0.55 * n.far };
        p.rect_filled(*r, 7.0, theme::alpha(ground, 0.66 * a));
        let mut words = *r;
        if n.below.is_none() {
            p.circle_filled(pos2(r.left() + 11.0, r.center().y), 4.5, theme::alpha(community_color(s.graph.nodes[n.node].community), a));
            words.min.x += 14.0;
        }
        let txt = Txt::new(name_of(s, n.node), text_size(n)).weight(weight::SEMIBOLD).color(theme::alpha(theme::fg(), a));
        widgets::text_truncated(p, words.center(), Align2::CENTER_CENTER, &txt, words.width() - 10.0);
    }
    moves
}

/// A name's size: near ones larger, in half points (each size is a font of its own); a community's above its groups'.
fn text_size(n: &Name) -> f32 {
    let size = if n.below.is_none() { 14.5 } else { 12.5 };
    ((size - 2.0 * n.far) * 2.0).round() / 2.0
}

// ---------------------------------------------------------------------------------------------------------------------
// Places kept between openings.

/// The version of the layout the places are of: another one is laid out anew.
const LAYOUT: u32 = 1;

#[derive(serde::Serialize, serde::Deserialize)]
struct Kept {
    layout: u32,
    places: HashMap<String, P3>,
}

fn file(folder: &Path, view: View) -> std::path::PathBuf {
    folder.join(if view == View::Time { "explore-3d-time.json" } else { "explore-3d-friends.json" }) // i18n: not shown (a file's name)
}

/// The places of the last opening, by group id. (On the layout's thread.)
pub(super) fn kept(folder: &Path, view: View) -> HashMap<String, P3> {
    let kept = std::fs::read(file(folder, view)).ok().and_then(|b| serde_json::from_slice::<Kept>(&b).ok());
    kept.filter(|k| k.layout == LAYOUT).map(|k| k.places).unwrap_or_default()
}

/// Kept in the account's own folder, which goes with it ([`orbiters_core::vrchat_store::forget`]).
pub(super) fn keep(folder: &Path, view: View, places: HashMap<String, P3>) {
    if let Ok(bytes) = serde_json::to_vec(&Kept { layout: LAYOUT, places }) {
        orbiters_core::write_atomic(&file(folder, view), &bytes).or_log("the 3D graph's places could not be kept");
    }
}

#[cfg(test)]
#[path = "space_tests.rs"]
mod tests;
