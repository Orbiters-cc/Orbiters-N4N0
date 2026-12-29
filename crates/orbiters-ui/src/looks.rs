//! How things are drawn now, apart from their colours ([`crate::theme`]): the window's theme, the shape of corners, and what
//! elements and frames are made of (Settings, Appearance; batch 1247). One place, read by everything that draws:
//!
//! - **Corners**: [`crate::paint`]'s outlines, fills, strokes, pictures and masks ask [`corners`], so what is drawn with them
//!   follows by itself. egui's own rounded rectangles (`rect_filled(…, theme::radius(…), …)`, and its widgets') are given
//!   the shape when a pass ends ([`install`]), so a page needs to know nothing of it. What is round because it is a circle
//!   (a face, a dot, a knob) stays one, and so do small marks ([`SMALL`]), as on the website.
//! - **Frames** are drawn by [`crate::surface::Frame`], **elements** by [`crate::widgets::frame`] and what builds on it.
//!
//! It is the process's, set by the window alone ([`set`]): what draws elsewhere (the menus around VRChat's, N4N0's pages on
//! avatars, the setup) keeps [`Looks::ORBITERS`]' corners and surfaces. [`with`] says it for a thread, for a while (a
//! choice drawn as what it gives, tests). With what it is by default nothing is changed after a page has drawn it.

use crate::{paint, theme};
use egui::epaint::{RectShape, StrokeKind};
#[cfg(test)]
use egui::Mesh;
use egui::{vec2, Color32, Context, LayerId, Pos2, Rect, Shape, Stroke, Vec2};
use std::cell::Cell;
use std::sync::{Arc, Mutex, RwLock};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Theme {
    #[default]
    Normal,
    /// One colour on black, as N4N0's retro menu.
    Retro { color: Color32, pictures: bool },
    /// Big pixels or characters, in the person's own colours ([`crate::cells`]).
    Cells(Art),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Art {
    Pixels,
    Ascii,
}

/// The website's five (`data-creator-shape`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Corners {
    /// A quarter circle.
    Rounded,
    /// The website's `corner-shape: squircle`: what the pages are drawn with.
    #[default]
    Squircle,
    /// Cut straight.
    Bevel,
    /// A square notch.
    Rabbet,
    Sharp,
}

impl Corners {
    pub const ALL: [Corners; 5] = [Corners::Rounded, Corners::Squircle, Corners::Bevel, Corners::Rabbet, Corners::Sharp];
}

/// What a surface is made of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Fill {
    /// A dark wash, as the pages are drawn.
    #[default]
    Transparent,
    /// Nothing shines through.
    Plain,
    /// What is behind shines through, blurred: neither bent nor lit.
    Translucent,
    /// [`crate::glass`].
    Glass,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Looks {
    pub theme: Theme,
    pub corners: Corners,
    pub elements: Fill,
    pub frames: Fill,
}

impl Looks {
    /// What is drawn apart from the window (its own are the settings', each frame), and until it draws.
    pub const ORBITERS: Looks = Looks { theme: Theme::Normal, corners: Corners::Squircle, elements: Fill::Transparent, frames: Fill::Glass };

    /// What is drawn of what was chosen: the retro theme has corners and surfaces of its own.
    fn drawn(self) -> Self {
        match self.theme {
            Theme::Normal => self,
            Theme::Retro { .. } => Looks { corners: Corners::Bevel, elements: Fill::Transparent, frames: Fill::Transparent, ..self },
            // (A notch is what a stepped corner is made of: see [`reach`] and [`curve`].)
            Theme::Cells(art) => Looks { corners: if art == Art::Pixels { Corners::Rabbet } else { Corners::Sharp }, elements: Fill::Transparent, frames: Fill::Transparent, ..self },
        }
    }
}

impl Default for Looks {
    fn default() -> Self {
        Self::ORBITERS
    }
}

static NOW: RwLock<Looks> = RwLock::new(Looks::ORBITERS);

thread_local! {
    static HERE: Cell<Option<Looks>> = const { Cell::new(None) };
}

/// Whether what draws a box draws it as one of egui's rectangles, which is given its form where the pass ends: in every theme but the
/// usual one.
pub(crate) fn boxed() -> bool {
    now().theme != Theme::Normal
}

/// How things are drawn now.
pub fn now() -> Looks {
    HERE.with(Cell::get).unwrap_or_else(|| *NOW.read().unwrap_or_else(|e| e.into_inner()))
}

pub fn corners() -> Corners {
    now().corners
}

/// The process draws in `looks` from now on (the window, each frame). What was kept of something drawn is out of date when it
/// changes ([`theme::generation`]).
pub fn set(looks: Looks) {
    let looks = looks.drawn();
    if *NOW.read().unwrap_or_else(|e| e.into_inner()) != looks {
        *NOW.write().unwrap_or_else(|e| e.into_inner()) = looks;
        theme::changed();
    }
}

/// Runs `f` in `looks` on this thread alone.
pub fn with<R>(looks: Looks, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<Looks>);
    impl Drop for Restore {
        fn drop(&mut self) {
            HERE.with(|h| h.set(self.0));
        }
    }
    let _restore = Restore(HERE.with(|h| h.replace(Some(looks.drawn()))));
    f()
}

/// A round mark no taller than this (a dot, a count, a slider's track, a label's pill) stays round whatever the corners.
pub const SMALL: f32 = 20.0;

/// How far a corner of `radius` (as for a quarter circle) reaches along its sides in a shape whose shorter side is
/// `2 * limit`: a button's cut is in keeping with its height, a card's is the website's.
pub(crate) fn reach(corners: Corners, radius: f32, limit: f32) -> f32 {
    match corners {
        Corners::Rounded | Corners::Squircle => radius.min(limit),
        Corners::Bevel if crate::retro::on() => crate::retro::cut(radius, limit * 2.0),
        Corners::Bevel => radius.min(limit * 0.62),
        Corners::Rabbet if crate::cells::pixels() => crate::cells::reach(radius, limit),
        Corners::Rabbet => (radius * (2.0 / 3.0)).min(limit * 0.4),
        Corners::Sharp => 0.0,
    }
}

/// How a shader cuts what it draws to the outline of a frame of now ([`crate::widgets::frame`], [`crate::surface::pane`]) of `radius`,
/// `side` its shorter side: the shape of a corner (0 none, 1 a quarter circle, 2 the squircle of [`paint::superellipse_points`], 3
/// cut straight, 4 a notch) and how far it reaches along each side.
pub fn mask(radius: f32, side: f32) -> [f32; 2] {
    let (corners, limit) = (corners(), side * 0.5);
    match corners {
        Corners::Rounded => [1.0, reach(corners, radius, limit)],
        Corners::Squircle => [2.0, theme::squircle(radius).min(limit)],
        Corners::Bevel => [3.0, reach(corners, radius, limit)],
        Corners::Rabbet => [4.0, reach(corners, radius, limit)],
        Corners::Sharp => [0.0; 2],
    }
}

/// The radius of an outline `out` points around a shape of `radius` (as for a quarter circle), the same distance from it at its corners as
/// along its sides: a ring around a tile.
pub fn radius_around(radius: f32, out: f32) -> f32 {
    match corners() {
        Corners::Rounded | Corners::Squircle => radius + out,
        Corners::Bevel => radius + out * (2.0 - std::f32::consts::SQRT_2),
        Corners::Rabbet | Corners::Sharp => radius,
    }
}

/// The corners of `rect` in the shape `corners`, radii as for quarter circles, clockwise from the top left. Star-shaped about
/// its centre always, convex but for [`Corners::Rabbet`].
pub(crate) fn outline(rect: Rect, radii: [f32; 4], corners: Corners) -> Vec<Pos2> {
    if matches!(corners, Corners::Rounded) {
        return paint::circular_points_corners(rect, radii);
    }
    if matches!(corners, Corners::Squircle) {
        return paint::superellipse_points_corners(rect, radii.map(theme::squircle));
    }
    let limit = (rect.width() * 0.5).min(rect.height() * 0.5).max(0.0);
    let at = [(rect.left_top(), vec2(1.0, 1.0)), (rect.right_top(), vec2(-1.0, 1.0)), (rect.right_bottom(), vec2(-1.0, -1.0)), (rect.left_bottom(), vec2(1.0, -1.0))];
    let mut points = Vec::with_capacity(12);
    for (i, (corner, inward)) in at.into_iter().enumerate() {
        curve(corners, i, corner, inward, reach(corners, radii[i].max(0.0), limit), &mut points);
    }
    points
}

/// One corner of [`outline`], clockwise: straight cuts.
fn curve(corners: Corners, i: usize, corner: Pos2, inward: Vec2, r: f32, points: &mut Vec<Pos2>) {
    if r < 0.5 {
        points.push(corner);
        return;
    }
    if corners == Corners::Rabbet && crate::cells::pixels() {
        let steps = crate::cells::stairs(r);
        let at = |v: &Vec2| corner + *v * inward;
        if i % 2 == 0 { points.extend(steps.iter().map(at)) } else { points.extend(steps.iter().rev().map(at)) }
        return;
    }
    let (x, y) = (corner + vec2(inward.x * r, 0.0), corner + vec2(0.0, inward.y * r));
    // The top left is come to along the left side, the top right along the top one, and so on.
    let (first, last) = if i % 2 == 0 { (y, x) } else { (x, y) };
    points.push(first);
    if corners == Corners::Rabbet {
        points.push(corner + inward * r);
    }
    points.push(last);
}

/// The points of the corner `i` of a mask that rounds what is cut square ([`paint::round_clipped_corners`]).
pub(crate) fn corner_curve(corners: Corners, i: usize, corner: Pos2, inward: Vec2, r: f32) -> Vec<Pos2> {
    let mut points = Vec::new();
    curve(corners, i, corner, inward, r, &mut points);
    points
}

/// The radius of a shadow under a shape of `radius` in the corners of now.
pub(crate) fn shadow_radius(radius: f32) -> f32 {
    match corners() {
        Corners::Squircle | Corners::Rounded => radius,
        Corners::Bevel => radius * 0.8,
        Corners::Rabbet => radius * 0.6,
        Corners::Sharp => radius.min(2.0),
    }
}

/// The corner of a shape `gap` inside a frame of corner `outer` (both as a design names them, before [`crate::theme::squircle`]):
/// round the same centre, so that the gap is as wide at the corner as on the sides, and never less than half the frame's. A shape
/// far from the frame has a corner of its `own`, reached little by little from 1.25 to 2 times `outer`.
pub fn inner_radius(outer: f32, gap: f32, own: f32) -> f32 {
    let beside = (outer - gap).max(outer * 0.5);
    let far = ((gap - 1.25 * outer) / (0.75 * outer).max(f32::EPSILON)).clamp(0.0, 1.0);
    egui::lerp(beside..=own, far)
}

/// egui's rounded rectangles take the corners of now when a pass ends (once per context, before what copies its shapes).
pub fn install(ctx: &Context) {
    ctx.on_end_pass("orbiters-looks", Arc::new(|ui: &mut egui::Ui| finish(&ui.ctx().clone())));
}

/// What is drawn is given another look when the pass ends.
fn later() -> bool {
    !crate::retro::on() && (now().elements != Fill::Transparent || !matches!(corners(), Corners::Squircle | Corners::Rounded))
}

type Waiting = Arc<Mutex<Vec<Box<dyn FnOnce(&Context) + Send>>>>;

fn waiting(ctx: &Context) -> Waiting {
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Waiting>(egui::Id::unique("orbiters-looks-waiting")).clone())
}

/// Runs `f`, which draws what is drawn by now a second time (blurred, under a bar), once that has the look it is seen in: at once, or
/// when this pass ends.
pub(crate) fn once_drawn(ctx: &Context, f: impl FnOnce(&Context) + Send + 'static) {
    if later() || crate::turn::pending(ctx) {
        waiting(ctx).lock().unwrap_or_else(|e| e.into_inner()).push(Box::new(f));
    } else {
        f(ctx);
    }
}

fn finish(ctx: &Context) {
    dress(ctx);
    crate::turn::finish(ctx);
    let all = std::mem::take(&mut *waiting(ctx).lock().unwrap_or_else(|e| e.into_inner()));
    all.into_iter().for_each(|f| f(ctx));
}

fn dress(ctx: &Context) {
    crate::retro::finish(ctx);
    crate::cells::finish(ctx);
    if now().theme != Theme::Normal {
        return;
    }
    let mut layers: Vec<LayerId> = Vec::new();
    if later() {
        layers = ctx.memory(|m| m.layer_ids().collect());
        if !layers.contains(&LayerId::background()) {
            layers.push(LayerId::background());
        }
    }
    crate::surface::elements(ctx, &layers);
    // (Drawn as they are: egui's quarter circles are the usual look's, beside its squircles.)
    let corners = corners();
    if matches!(corners, Corners::Squircle | Corners::Rounded) {
        return;
    }
    let ppp = ctx.pixels_per_point();
    ctx.graphics_mut(|g| {
        for layer in layers {
            let Some(list) = g.get_mut(layer) else { continue };
            for i in 0..list.next_idx().0 {
                list.mutate_shape(egui::layers::ShapeIdx(i), |s| shape(&mut s.shape, corners, ppp));
            }
        }
    });
}

fn shape(s: &mut Shape, corners: Corners, ppp: f32) {
    match s {
        Shape::Vec(all) => all.iter_mut().for_each(|s| shape(s, corners, ppp)),
        Shape::Rect(r) => {
            if let Some(new) = cut(r, corners, ppp) {
                *s = new;
            }
        }
        _ => {}
    }
}

/// egui's rounded rectangle with the corners `corners`; `None` where it stays as it is (square already, a shadow, a circle, a
/// small round mark).
pub(crate) fn cut(r: &RectShape, corners: Corners, ppp: f32) -> Option<Shape> {
    let c = r.corner_radius;
    let radii = [c.nw, c.ne, c.se, c.sw].map(f32::from);
    let most = radii.into_iter().fold(0.0, f32::max);
    if most < 1.0 || r.blur_width > 0.0 {
        return None;
    }
    let (w, h) = (r.rect.width(), r.rect.height());
    let round = radii.into_iter().fold(f32::MAX, f32::min) >= w.min(h) * 0.5 - 1.0;
    if round && ((w - h).abs() < 1.0 || w.min(h) <= SMALL) && !crate::cells::on() {
        return None;
    }
    let rect = if r.round_to_pixels == Some(false) { r.rect } else { Rect::from_min_max(snapped(r.rect.min, ppp), snapped(r.rect.max, ppp)) };
    let turned = |mut points: Vec<Pos2>| {
        if r.angle != 0.0 {
            let turn = egui::emath::Rot2::from_angle(r.angle);
            points.iter_mut().for_each(|p| *p = rect.center() + turn * (*p - rect.center()));
        }
        points
    };
    let mut parts = Vec::with_capacity(2);
    let points = turned(outline(rect, radii, corners));
    match &r.brush {
        Some(b) => parts.push(Shape::mesh(paint::texture_mesh(&points, rect, b.fill_texture_id, b.uv, r.fill, 0.5 / ppp))),
        None if r.fill != Color32::TRANSPARENT => parts.push(Shape::mesh(paint::convex_mesh(&points, |_| r.fill, 0.5 / ppp))),
        None => {}
    }
    if r.stroke.width > 0.0 && r.stroke.color != Color32::TRANSPARENT {
        let out = match r.stroke_kind {
            StrokeKind::Inside => -0.5,
            StrokeKind::Middle => 0.0,
            StrokeKind::Outside => 0.5,
        } * r.stroke.width;
        parts.push(line(turned(outline(rect.expand(out), radii.map(|v| (v + out).max(0.0)), corners)), r.stroke));
    }
    Some(if parts.len() == 1 { parts.remove(0) } else { Shape::Vec(parts) })
}

fn line(points: Vec<Pos2>, stroke: Stroke) -> Shape {
    Shape::closed_line(points, stroke)
}

fn snapped(p: Pos2, ppp: f32) -> Pos2 {
    egui::pos2((p.x * ppp).round() / ppp, (p.y * ppp).round() / ppp)
}

/// Convex pieces of a shape that is star-shaped about its centre: itself, or a fan.
pub(crate) fn convex_parts(points: &[Pos2]) -> Vec<Vec<Pos2>> {
    let n = points.len();
    let turn = |i: usize| {
        let (a, b, c) = (points[i], points[(i + 1) % n], points[(i + 2) % n]);
        (b - a).x * (c - b).y - (b - a).y * (c - b).x
    };
    if n < 4 || !((0..n).any(|i| turn(i) > 1e-3) && (0..n).any(|i| turn(i) < -1e-3)) {
        return vec![points.to_vec()];
    }
    let centre = (points.iter().fold(Vec2::ZERO, |a, p| a + p.to_vec2()) / n as f32).to_pos2();
    (0..n).map(|i| vec![centre, points[i], points[(i + 1) % n]]).collect()
}

/// A mesh's area in square points (tests: what a shape covers, whichever way it was drawn).
#[cfg(test)]
fn covered(mesh: &Mesh) -> f32 {
    mesh.indices
        .chunks_exact(3)
        .filter(|t| t.iter().all(|i| mesh.vertices[*i as usize].color.a() > 0))
        .map(|t| {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| mesh.vertices[i as usize].pos);
            ((b - a).x * (c - a).y - (b - a).y * (c - a).x).abs() * 0.5
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, CornerRadius};

    const RECT: Rect = Rect { min: pos2(10.0, 20.0), max: pos2(210.0, 120.0) };

    /// A shape in a frame's corner: beside it, at half of it, and from there to its own without a jump.
    #[test]
    fn an_inner_corner_follows_its_frames() {
        for (gap, wanted) in [(0.0, 16.0), (6.0, 10.0), (8.0, 8.0), (14.0, 8.0), (20.0, 8.0), (32.0, 12.0), (90.0, 12.0)] {
            assert!((inner_radius(16.0, gap, 12.0) - wanted).abs() < 0.01, "{gap} inside: {}", inner_radius(16.0, gap, 12.0));
        }
        for i in 0..400 {
            let (a, b) = (inner_radius(16.0, i as f32 * 0.1, 12.0), inner_radius(16.0, (i + 1) as f32 * 0.1, 12.0));
            assert!((a - b).abs() < 0.11, "no jump at {}: {a} to {b}", i as f32 * 0.1);
        }
    }

    fn looks(corners: Corners) -> Looks {
        Looks { corners, ..Looks::ORBITERS }
    }

    fn drawn(corners: Corners, page: impl Fn(&egui::Painter)) -> Vec<Shape> {
        let ctx = Context::default();
        crate::install(&ctx);
        let mut out = with(looks(corners), || ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0))), ..Default::default() }, |ui| page(ui.painter())));
        out.textures_delta.clear();
        out.shapes.into_iter().map(|s| s.shape).collect()
    }

    /// Whatever draws a rounded thing (a helper of ours, egui's rectangle, a picture), the corner is the one chosen: as much of
    /// the box is covered; and the usual look changes nothing a page drew.
    #[test]
    fn every_way_of_drawing_a_corner_draws_the_one_chosen() {
        let box_ = RECT.area();
        // What four corners of 18 points leave out of the box.
        let missing = |c: Corners| match c {
            Corners::Rounded => 4.0 * 18.0f32.powi(2) * (1.0 - std::f32::consts::PI / 4.0),
            Corners::Squircle => 4.0 * 36.0f32.powi(2) * (1.0 - 0.927),
            Corners::Bevel => 4.0 * 18.0f32.powi(2) * 0.5,
            Corners::Rabbet => 4.0 * 12.0f32.powi(2),
            Corners::Sharp => 0.0,
        };
        for corners in [Corners::Rounded, Corners::Squircle, Corners::Bevel, Corners::Rabbet, Corners::Sharp] {
            let shapes = drawn(corners, |p| {
                crate::widgets::frame(p, RECT, 18.0, Color32::RED);
                paint::squircle_texture(p, RECT, [36.0; 4], egui::TextureId::default(), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::RED);
                p.rect_filled(RECT, theme::radius(18.0), Color32::RED);
            });
            assert_eq!(shapes.len(), 3);
            for s in &shapes {
                let area = match s {
                    Shape::Mesh(m) => covered(m),
                    Shape::Rect(r) => {
                        assert!(matches!(corners, Corners::Squircle | Corners::Rounded) && r.corner_radius == CornerRadius::same(18), "{corners:?}: egui's own only where it is right");
                        continue;
                    }
                    other => panic!("{other:?}"),
                };
                // (Half a pixel of the edge fades out.)
                assert!((box_ - area - missing(corners)).abs() < 330.0, "{corners:?}: {area} of {box_}, {} out", missing(corners));
            }
        }
        let same = |corners| drawn(corners, |p| drop(p.rect_filled(RECT, theme::radius(18.0), Color32::RED)));
        assert_eq!(format!("{:?}", same(Corners::Squircle)), format!("{:?}", drawn(Corners::default(), |p| drop(p.rect_filled(RECT, theme::radius(18.0), Color32::RED)))));
    }

    /// A face, a dot, a count and a slider's track stay round; a button that is a pill gets corners, and its line and picture too.
    #[test]
    fn circles_and_small_marks_stay_round_and_pills_do_not() {
        let button = Rect::from_min_size(pos2(5.0, 5.0), vec2(120.0, 36.0));
        for (rect, radius, stays) in [
            (Rect::from_min_size(pos2(5.0, 5.0), vec2(40.0, 40.0)), 20.0, true),
            (Rect::from_min_size(pos2(5.0, 5.0), vec2(26.0, 18.0)), 9.0, true),
            (Rect::from_min_size(pos2(5.0, 5.0), vec2(192.0, 6.0)), 3.0, true),
            (button, 18.0, false),
            (Rect::from_min_size(pos2(5.0, 5.0), vec2(40.0, 40.0)), 10.0, false),
        ] {
            let shapes = drawn(Corners::Sharp, |p| drop(p.rect_filled(rect, theme::radius(radius), Color32::RED)));
            assert_eq!(matches!(shapes[0], Shape::Rect(_)), stays, "{rect:?} at {radius}");
        }
        let shapes = drawn(Corners::Rabbet, |p| drop(p.rect(button, theme::radius(18.0), Color32::RED, Stroke::new(1.0, Color32::WHITE), StrokeKind::Inside)));
        let Shape::Vec(parts) = &shapes[0] else { panic!("{:?}", shapes[0]) };
        assert!(matches!(&parts[0], Shape::Mesh(_)) && matches!(&parts[1], Shape::Path(p) if p.points.len() == 12 && p.closed));
    }

    /// A gradient and a light cut to a notched shape cover that shape, not its hull.
    #[test]
    fn what_is_cut_to_a_notched_shape_stays_out_of_its_notches() {
        let points = outline(RECT, [18.0; 4], Corners::Rabbet);
        let parts = convex_parts(&points);
        assert_eq!(parts.len(), 12);
        let mut whole = Mesh::default();
        whole.add_colored_rect(RECT.expand(20.0), Color32::RED);
        let cut = paint::clip_mesh_to_convex(&whole, &points);
        assert!((covered(&cut) - (RECT.area() - 4.0 * 144.0)).abs() < 1.0, "{}", covered(&cut));
        assert_eq!(convex_parts(&outline(RECT, [18.0; 4], Corners::Bevel)).len(), 1);
    }

    #[test]
    fn the_retro_theme_has_its_own_corners_and_surfaces_and_a_thread_can_draw_in_others() {
        let retro = Looks { theme: Theme::Retro { color: Color32::GREEN, pictures: false }, corners: Corners::Sharp, elements: Fill::Glass, frames: Fill::Glass };
        with(retro, || {
            assert_eq!((now().corners, now().elements, now().frames), (Corners::Bevel, Fill::Transparent, Fill::Transparent));
            with(looks(Corners::Bevel), || assert_eq!(corners(), Corners::Bevel));
            assert_eq!(now().theme, retro.theme);
        });
        assert_eq!(now(), Looks::ORBITERS);
    }
}
