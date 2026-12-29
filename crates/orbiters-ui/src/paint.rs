//! Painting helpers egui lacks: anti-aliased gradient fills of convex shapes, squircles, arcs, dashed circles and
//! shadows. Colours interpolate in gamma space like CSS, so the web design's gradients carry over.

use crate::looks::{self, Corners};
use egui::{pos2, vec2, Color32, Mesh, Painter, Pos2, Rect, Shape, Vec2};
use std::f32::consts::TAU;

/// Colour at `t` (0..1) along gradient stops (positions ascending).
pub fn sample(stops: &[(f32, Color32)], t: f32) -> Color32 {
    let Some(first) = stops.first() else { return Color32::TRANSPARENT };
    if t <= first.0 {
        return first.1;
    }
    for w in stops.windows(2) {
        let ((a, ca), (b, cb)) = (w[0], w[1]);
        if t <= b {
            return ca.lerp_to_gamma(cb, (t - a) / (b - a).max(1e-6));
        }
    }
    stops[stops.len() - 1].1
}

/// A linear gradient between two points.
#[derive(Clone, Debug)]
pub struct Gradient {
    pub start: Pos2,
    pub end: Pos2,
    pub stops: Vec<(f32, Color32)>,
}

impl Gradient {
    pub fn new(start: Pos2, end: Pos2, stops: &[(f32, Color32)]) -> Self {
        Self { start, end, stops: stops.to_vec() }
    }

    pub fn horizontal(rect: Rect, stops: &[(f32, Color32)]) -> Self {
        Self::new(rect.left_center(), rect.right_center(), stops)
    }

    pub fn vertical(rect: Rect, stops: &[(f32, Color32)]) -> Self {
        Self::new(rect.center_top(), rect.center_bottom(), stops)
    }

    fn t(&self, p: Pos2) -> f32 {
        let d = self.end - self.start;
        (p - self.start).dot(d) / d.length_sq().max(1e-6)
    }

    pub fn color(&self, p: Pos2) -> Color32 {
        sample(&self.stops, self.t(p))
    }
}

fn feather(painter: &Painter) -> f32 {
    1.0 / painter.ctx().pixels_per_point()
}

/// Outline of a rounded rectangle, clockwise on screen, starting at the top-left corner's arc.
pub fn rounded_rect_points(rect: Rect, radius: f32) -> Vec<Pos2> {
    rounded_rect_points_corners(rect, [radius; 4])
}

/// Outline of a rectangle with its own radius per corner (top-left, top-right, bottom-right, bottom-left), in the corners of
/// now ([`looks::corners`]): quarter circles unless they are cut.
pub fn rounded_rect_points_corners(rect: Rect, radii: [f32; 4]) -> Vec<Pos2> {
    match looks::corners() {
        Corners::Squircle | Corners::Rounded => circular_points_corners(rect, radii),
        cut => looks::outline(rect, radii, cut),
    }
}

pub(crate) fn circular_points_corners(rect: Rect, radii: [f32; 4]) -> Vec<Pos2> {
    let limit = (rect.width() * 0.5).min(rect.height() * 0.5).max(0.0);
    let r = radii.map(|r| r.clamp(0.0, limit));
    let mut pts = Vec::with_capacity(4 * 12);
    let corners = [
        (pos2(rect.left() + r[0], rect.top() + r[0]), 180.0f32, r[0]),
        (pos2(rect.right() - r[1], rect.top() + r[1]), 270.0, r[1]),
        (pos2(rect.right() - r[2], rect.bottom() - r[2]), 0.0, r[2]),
        (pos2(rect.left() + r[3], rect.bottom() - r[3]), 90.0, r[3]),
    ];
    for (c, start, r) in corners {
        if r < 0.5 {
            pts.push(c);
            continue;
        }
        let steps = ((r * 0.6).ceil() as usize).clamp(3, 16);
        for i in 0..=steps {
            let a = (start + 90.0 * i as f32 / steps as f32).to_radians();
            pts.push(c + vec2(a.cos(), a.sin()) * r);
        }
    }
    without_repeats(pts)
}

/// Corners that meet (a radius of half the side) end where the next begins: a point repeated (or a hundredth of a point
/// away, from rounding) makes a stroke's join shoot hundreds of points out of the shape.
fn without_repeats(mut pts: Vec<Pos2>) -> Vec<Pos2> {
    const CLOSE: f32 = 0.25 * 0.25;
    pts.dedup_by(|a, b| (*a - *b).length_sq() < CLOSE);
    if pts.len() > 1 && (pts[0] - pts[pts.len() - 1]).length_sq() < CLOSE {
        pts.pop();
    }
    pts
}

/// Precomputed unit-radius superellipse corner offsets `(sign(cos)*sqrt(|cos|), sign(sin)*sqrt(|sin|))`
/// for all 4 corners (starting at 180°, 270°, 0°, 90°) and every step count `8..=24`.
/// Bit-exact with the per-point trig formula while removing all `sin`/`cos`/`sqrt` calls from painting.
fn squircle_corner_arc(corner: usize, steps: usize) -> &'static [Vec2] {
    use std::sync::OnceLock;
    static TABLE: OnceLock<[[Vec<Vec2>; 17]; 4]> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        let root = |v: f32| v.signum() * v.abs().sqrt();
        let starts = [180.0f32, 270.0, 0.0, 90.0];
        std::array::from_fn(|c| {
            let start = starts[c];
            std::array::from_fn(|idx| {
                let s = idx + 8;
                (0..=s)
                    .map(|i| {
                        let a = (start + 90.0 * i as f32 / s as f32).to_radians();
                        vec2(root(a.cos()), root(a.sin()))
                    })
                    .collect()
            })
        })
    });
    &table[corner][steps - 8]
}

/// Outline of a rectangle with squircle corners, as the website's `corner-shape: squircle` (a superellipse of
/// exponent 4): corner `r` is where the curve leaves each edge, like `border-radius` with that shape. A squircle
/// looks about half as round as a circular corner of the same radius (see [`crate::theme::squircle`]). With other corners
/// chosen ([`looks::corners`]) it is the shape those give a radius half as large.
pub fn squircle_points_corners(rect: Rect, radii: [f32; 4]) -> Vec<Pos2> {
    match looks::corners() {
        Corners::Squircle => superellipse_points_corners(rect, radii),
        other => looks::outline(rect, radii.map(|r| r * 0.5), other),
    }
}

pub(crate) fn superellipse_points_corners(rect: Rect, radii: [f32; 4]) -> Vec<Pos2> {
    let limit = (rect.width() * 0.5).min(rect.height() * 0.5).max(0.0);
    let r = radii.map(|r| r.clamp(0.0, limit));
    let mut pts = Vec::with_capacity(4 * 25);
    let corners = [
        (pos2(rect.left() + r[0], rect.top() + r[0]), r[0]),
        (pos2(rect.right() - r[1], rect.top() + r[1]), r[1]),
        (pos2(rect.right() - r[2], rect.bottom() - r[2]), r[2]),
        (pos2(rect.left() + r[3], rect.bottom() - r[3]), r[3]),
    ];
    for (ci, (c, r)) in corners.into_iter().enumerate() {
        if r < 0.5 {
            pts.push(c);
            continue;
        }
        let steps = ((r * 0.5).ceil() as usize).clamp(8, 24);
        for &u in squircle_corner_arc(ci, steps) {
            pts.push(c + u * r);
        }
    }
    without_repeats(pts)
}

pub fn squircle_points(rect: Rect, radius: f32) -> Vec<Pos2> {
    squircle_points_corners(rect, [radius; 4])
}

/// The part of a rounded shape's outline (`outline` with `radii`, as [`squircle_points_corners`] takes them) between the
/// heights `top` and `bottom`: a band that follows the shape's own corners, convex as the shape is.
///
/// A band rounded on its own (`squircle_points_corners` of the band's rect) is not that: its radii are limited to half its
/// height, so a thin band at a panel's foot gets much squarer corners than the panel's and paints past its outline (the
/// friend profile's foot fade, b1216/shell [8], owner's picture of the activity card's corners).
pub fn squircle_band_points(outline: Rect, radii: [f32; 4], top: f32, bottom: f32) -> Vec<Pos2> {
    let pts = squircle_points_corners(outline, radii);
    let pts = clip_convex(&pts, |p| p.y >= top, |a, b| cross_at_y(a, b, top));
    let pts = clip_convex(&pts, |p| p.y <= bottom, |a, b| cross_at_y(a, b, bottom));
    without_repeats(pts)
}

/// Where the segment `a`-`b` crosses the height `y`.
fn cross_at_y(a: Pos2, b: Pos2, y: f32) -> Pos2 {
    let t = if (b.y - a.y).abs() < f32::EPSILON { 0.0 } else { (y - a.y) / (b.y - a.y) };
    pos2(a.x + (b.x - a.x) * t, y)
}

/// A convex polygon cut by one half-plane (`inside`), `cross` giving where an edge leaves or enters it.
fn clip_convex(pts: &[Pos2], inside: impl Fn(Pos2) -> bool, cross: impl Fn(Pos2, Pos2) -> Pos2) -> Vec<Pos2> {
    let mut out = Vec::with_capacity(pts.len() + 2);
    for (i, &a) in pts.iter().enumerate() {
        let b = pts[(i + 1) % pts.len()];
        match (inside(a), inside(b)) {
            (true, true) => out.push(b),
            (true, false) => out.push(cross(a, b)),
            (false, true) => {
                out.push(cross(a, b));
                out.push(b);
            }
            (false, false) => {}
        }
    }
    out
}

/// A rectangle with squircle corners, filled.
pub fn fill_squircle(painter: &Painter, rect: Rect, radius: f32, color: Color32) {
    if looks::boxed() {
        // (A box: what it gets is said once, where the pass ends.)
        painter.rect_filled(rect, crate::theme::radius(radius * 0.5), color);
        return;
    }
    let at = painter.add(Shape::mesh(squircle_mesh(rect, radius, color, feather(painter))));
    crate::surface::filled(painter, at, rect, radius * 0.5, color);
}

/// The corner radius for a shape `inner` inside a squircle frame, for the two outlines to run side by side: the corner
/// that leaves the same centre as the frame's. `frame_radius` as given to [`fill_squircle`] (it is limited there to half
/// the frame's shorter side, and so here); the gap is the one above and below `inner`, its sides being free to sit anywhere
/// along a row (a segmented control's middle choice).
pub fn nested_radius(frame: Rect, frame_radius: f32, inner: Rect) -> f32 {
    let limit = (frame.width() * 0.5).min(frame.height() * 0.5).max(0.0);
    let gap = (inner.top() - frame.top()).min(frame.bottom() - inner.bottom()).max(0.0);
    match looks::corners() {
        Corners::Squircle => (frame_radius.min(limit) - gap).max(0.0),
        // (Given as a squircle's all along: twice a quarter circle's. A cut's line is nearer the corner by less than the gap; a
        // notch goes in as far.)
        Corners::Rounded => (frame_radius.min(limit * 2.0) - 2.0 * gap).max(0.0),
        Corners::Bevel => (frame_radius - 2.0 * gap * (2.0 - std::f32::consts::SQRT_2)).max(0.0),
        // (Steps run beside each other as arcs do.)
        Corners::Rabbet if crate::cells::pixels() => (frame_radius - 2.0 * gap).max(0.0),
        Corners::Rabbet | Corners::Sharp => frame_radius,
    }
}

/// A highlight inside a squircle frame (a segmented control's chosen half): the same corner shape as the frame's and
/// concentric with it. A circular corner inside a squircle one never follows it, whatever its radius.
pub fn fill_nested_squircle(painter: &Painter, frame: Rect, frame_radius: f32, inner: Rect, color: Color32) {
    fill_squircle(painter, inner, nested_radius(frame, frame_radius, inner), color);
}

/// Rounds what a scroll area inside a squircle frame cuts off. egui clips to rectangles only, so a list scrolled in a
/// rounded frame is cut square; this paints over the four corners of `inner` (the rectangle the content is clipped to)
/// what is outside the frame's shape nested in it ([`nested_radius`]), in `color`, which has to be the frame's fill. Call
/// it after the content, before anything meant to float over it.
pub fn round_clipped_corners(painter: &Painter, frame: Rect, frame_radius: f32, inner: Rect, color: Color32) {
    painter.add(Shape::mesh(clipped_corners_mesh(inner, nested_radius(frame, frame_radius, inner), color, feather(painter) * 0.5)));
}

/// How far the masks of [`clipped_corners_mesh`] reach past `inner`'s sides: content's anti-aliased edge lies half a pixel
/// over its rectangle, and would show beside a mask ending right on it.
const MASK_BLEED: f32 = 1.0;

/// The four corner masks of [`round_clipped_corners`], each a fan from the square corner to the curve (with the frame's
/// fill on the square corner's side), anti-aliased along the curve only: their other edges lie on the frame's own fill.
fn clipped_corners_mesh(inner: Rect, radius: f32, color: Color32, f: f32) -> Mesh {
    let limit = (inner.width() * 0.5).min(inner.height() * 0.5).max(0.0);
    let shape = looks::corners();
    let r = if shape == Corners::Squircle { radius.clamp(0.0, limit) } else { looks::reach(shape, (radius * 0.5).max(0.0), limit) };
    let mut mesh = Mesh::default();
    if r < 0.5 {
        return mesh;
    }
    let corners = [
        (inner.left_top(), pos2(inner.left() + r, inner.top() + r), vec2(-1.0, -1.0)),
        (inner.right_top(), pos2(inner.right() - r, inner.top() + r), vec2(1.0, -1.0)),
        (inner.right_bottom(), pos2(inner.right() - r, inner.bottom() - r), vec2(1.0, 1.0)),
        (inner.left_bottom(), pos2(inner.left() + r, inner.bottom() - r), vec2(-1.0, 1.0)),
    ];
    for (ci, (hub, centre, out)) in corners.into_iter().enumerate() {
        // The curve as `squircle_points_corners` draws it, so that it is the frame's shape and not a likeness of it.
        let curve: Vec<Pos2> = match shape {
            Corners::Squircle => squircle_corner_arc(ci, ((r * 0.5).ceil() as usize).clamp(8, 24)).iter().map(|&u| centre + u * r).collect(),
            Corners::Rounded => {
                let steps = ((r * 0.6).ceil() as usize).clamp(3, 16);
                (0..=steps).map(|i| centre + Vec2::angled((180.0 + 90.0 * (ci as f32 + i as f32 / steps as f32)).to_radians()) * r).collect()
            }
            cut => looks::corner_curve(cut, ci, hub, -out, r),
        };
        let steps = curve.len() - 1;
        let base = mesh.vertices.len() as u32;
        mesh.colored_vertex(hub, color);
        // The rim the fan goes round: from beside the square corner out along one of its sides, the curve, and back along
        // the other side. Each side bleeds outwards, stopping short of the square corner itself, which is as far as the
        // frame's own curve leaves room for.
        let (first, last) = (curve[0], curve[steps]);
        let side_a = if (first.x - hub.x).abs() < (first.y - hub.y).abs() { vec2(out.x, 0.0) } else { vec2(0.0, out.y) };
        let side_b = out - side_a;
        mesh.colored_vertex(hub + (side_a - side_b) * MASK_BLEED, color);
        mesh.colored_vertex(first + side_a * MASK_BLEED, color);
        // The curve's vertices: filled on the corner's side, transparent a feather into what shows.
        let rim_curve = mesh.vertices.len() as u32;
        for i in 0..=steps {
            let (before, after) = (curve[i.saturating_sub(1)], curve[(i + 1).min(steps)]);
            let tangent = (after - before).normalized();
            let mut normal = vec2(tangent.y, -tangent.x);
            if normal.dot(hub - curve[i]) < 0.0 {
                normal = -normal;
            }
            mesh.colored_vertex(curve[i] + normal * f, color);
            mesh.colored_vertex(curve[i] - normal * f, Color32::TRANSPARENT);
        }
        mesh.colored_vertex(last + side_b * MASK_BLEED, color);
        mesh.colored_vertex(hub + (side_b - side_a) * MASK_BLEED, color);
        // The fan.
        let after_curve = rim_curve + 2 * (steps as u32 + 1);
        let rim: Vec<u32> = [base + 1, base + 2].into_iter().chain((0..=steps as u32).map(|i| rim_curve + 2 * i)).chain([after_curve, after_curve + 1]).collect();
        for pair in rim.windows(2) {
            mesh.add_triangle(base, pair[0], pair[1]);
        }
        // The feather.
        for i in 0..steps as u32 {
            let (a, a_out, b, b_out) = (rim_curve + 2 * i, rim_curve + 2 * i + 1, rim_curve + 2 * i + 2, rim_curve + 2 * i + 3);
            mesh.add_triangle(a, a_out, b_out);
            mesh.add_triangle(a, b_out, b);
        }
    }
    mesh
}

/// The fill of [`fill_squircle`] as a mesh (for shapes set later with `Painter::set`); `feather` in points.
pub fn squircle_mesh(rect: Rect, radius: f32, color: Color32, feather: f32) -> Mesh {
    convex_mesh(&squircle_points(rect, radius), |_| color, feather * 0.5)
}

/// A squircle outline drawn inside `rect`.
pub fn stroke_squircle(painter: &Painter, rect: Rect, radius: f32, stroke: egui::Stroke) {
    if looks::boxed() {
        painter.rect_stroke(rect, crate::theme::radius(radius * 0.5), stroke, egui::StrokeKind::Inside);
        return;
    }
    let inner = rect.shrink(stroke.width * 0.5);
    painter.add(Shape::closed_line(squircle_points(inner, (radius - stroke.width * 0.5).max(0.0)), stroke));
}

/// A texture (its `uv` part) in a rectangle with squircle corners, anti-aliased at the edge.
pub fn squircle_texture(painter: &Painter, rect: Rect, radii: [f32; 4], texture: egui::TextureId, uv: Rect, tint: Color32) {
    texture_in(painter, &squircle_points_corners(rect, radii), rect, texture, uv, tint);
}

/// A texture (its `uv` part) in the circle inscribed in `rect` (people's pictures), anti-aliased at the edge.
pub fn circle_texture(painter: &Painter, rect: Rect, texture: egui::TextureId, uv: Rect, tint: Color32) {
    let (c, r) = (rect.center(), rect.width().min(rect.height()) * 0.5);
    if crate::cells::pixels() && crate::retro::cuts_faces() {
        let square = Rect::from_center_size(c, Vec2::splat(r * 2.0));
        texture_in(painter, &looks::outline(square, [r; 4], Corners::Rabbet), rect, texture, uv, tint);
        return;
    }
    if crate::retro::cuts_round() {
        let square = Rect::from_center_size(c, Vec2::splat(r * 2.0));
        texture_in(painter, &crate::retro::cut_points(square, [crate::retro::round_cut(r); 4]), rect, texture, uv, tint);
        return;
    }
    let steps = ((r * 1.2).ceil() as usize).clamp(16, 64);
    let points: Vec<Pos2> = (0..steps).map(|i| c + Vec2::angled(std::f32::consts::TAU * i as f32 / steps as f32) * r).collect();
    texture_in(painter, &points, rect, texture, uv, tint);
}

/// A texture (its `uv` part, spread over `rect`) inside a convex outline that runs clockwise on screen.
pub fn texture_in(painter: &Painter, points: &[Pos2], rect: Rect, texture: egui::TextureId, uv: Rect, tint: Color32) {
    if points.len() >= 3 {
        painter.add(Shape::mesh(texture_mesh(points, rect, texture, uv, tint, feather(painter) * 0.5)));
    }
}

/// [`texture_in`] with a tint of its own at each point of the outline (it runs on from there to the middle's).
pub fn texture_faded(painter: &Painter, points: &[Pos2], rect: Rect, texture: egui::TextureId, uv: Rect, tint: impl Fn(Pos2) -> Color32) {
    if points.len() < 3 {
        return;
    }
    let mut mesh = texture_mesh(points, rect, texture, uv, Color32::WHITE, feather(painter) * 0.5);
    for v in mesh.vertices.iter_mut().filter(|v| v.color != Color32::TRANSPARENT) {
        v.color = tint(v.pos);
    }
    painter.add(Shape::mesh(mesh));
}

/// The way a [`texture_graded`]'s tint changes.
#[derive(Clone, Copy, PartialEq)]
pub enum Along {
    Across,
    Down,
}

/// [`texture_in`] with a tint that changes `along` one way: straight between the heights (or widths) `stops`. The outline may reach
/// beyond `rect`: the tint is to be nothing there.
#[allow(clippy::too_many_arguments)]
pub fn texture_graded(painter: &Painter, points: &[Pos2], rect: Rect, texture: egui::TextureId, uv: Rect, along: Along, stops: &[f32], tint: impl Fn(Pos2) -> Color32) {
    if points.len() < 3 {
        return;
    }
    let mut mesh = texture_mesh(points, rect, texture, uv, Color32::WHITE, feather(painter) * 0.5);
    for stop in stops {
        split(&mut mesh, along, *stop);
    }
    for v in &mut mesh.vertices {
        v.color = tint(v.pos).gamma_multiply(f32::from(v.color.a()) / 255.0);
    }
    painter.add(Shape::mesh(mesh));
}

/// Cuts the triangles that lie on both sides of the line at `at`: the picture stays the same.
fn split(mesh: &mut Mesh, along: Along, at: f32) {
    let side = |p: Pos2| if along == Along::Down { p.y - at } else { p.x - at };
    let indices = std::mem::take(&mut mesh.indices);
    for t in indices.chunks_exact(3) {
        let d = [t[0], t[1], t[2]].map(|i| side(mesh.vertices[i as usize].pos));
        if d.iter().all(|d| *d >= 0.0) || d.iter().all(|d| *d <= 0.0) {
            mesh.indices.extend_from_slice(t);
            continue;
        }
        let (mut over, mut under) = (Vec::with_capacity(4), Vec::with_capacity(4));
        for k in 0..3 {
            let (i, j) = (t[k], t[(k + 1) % 3]);
            let (a, b) = (d[k], d[(k + 1) % 3]);
            if a >= 0.0 {
                over.push(i);
            }
            if a <= 0.0 {
                under.push(i);
            }
            if a * b < 0.0 {
                let (p, q, s) = (mesh.vertices[i as usize], mesh.vertices[j as usize], a / (a - b));
                let v = egui::epaint::Vertex { pos: p.pos + (q.pos - p.pos) * s, uv: p.uv + (q.uv - p.uv) * s, color: crate::theme::mix(p.color, q.color, s) };
                let n = mesh.vertices.len() as u32;
                mesh.vertices.push(v);
                over.push(n);
                under.push(n);
            }
        }
        for part in [over, under] {
            for k in 1..part.len().saturating_sub(1) {
                mesh.indices.extend_from_slice(&[part[0], part[k], part[k + 1]]);
            }
        }
    }
}

/// [`texture_in`]'s mesh, `f` points of feather on each side of the edge.
pub(crate) fn texture_mesh(points: &[Pos2], rect: Rect, texture: egui::TextureId, uv: Rect, tint: Color32, f: f32) -> Mesh {
    let n = points.len();
    let uv_at = |p: Pos2| {
        let t = (p - rect.min) / rect.size().max(Vec2::splat(1e-3));
        pos2(uv.min.x + t.x * uv.width(), uv.min.y + t.y * uv.height())
    };
    let mut mesh = Mesh::with_texture(texture);
    mesh.vertices.reserve(1 + 2 * n);
    mesh.indices.reserve(9 * n);
    let push = |mesh: &mut Mesh, p: Pos2, c: Color32| mesh.vertices.push(egui::epaint::Vertex { pos: p, uv: uv_at(p), color: c });
    let centroid = (points.iter().fold(Vec2::ZERO, |a, p| a + p.to_vec2()) / n as f32).to_pos2();
    push(&mut mesh, centroid, tint);
    for i in 0..n {
        let (prev, p, next) = (points[(i + n - 1) % n], points[i], points[(i + 1) % n]);
        let (e1, e2) = ((p - prev).normalized(), (next - p).normalized());
        // Clockwise on screen (y down): (-e.y, e.x) points inside.
        let inward = (vec2(-e1.y, e1.x) + vec2(-e2.y, e2.x)).normalized();
        push(&mut mesh, p + inward * f, tint);
        push(&mut mesh, p - inward * f, Color32::TRANSPARENT);
    }
    for i in 0..n as u32 {
        let j = (i + 1) % n as u32;
        let (ii, io, ji, jo) = (1 + 2 * i, 2 + 2 * i, 1 + 2 * j, 2 + 2 * j);
        mesh.indices.extend_from_slice(&[0, ii, ji, ii, io, jo, ii, jo, ji]);
    }
    mesh
}

/// Fills a convex polygon, colouring each vertex with `color_at` and feathering the edge by one pixel.
pub fn fill_convex(painter: &Painter, points: &[Pos2], color_at: impl Fn(Pos2) -> Color32) {
    if points.len() < 3 {
        return;
    }
    painter.add(Shape::mesh(convex_mesh(points, color_at, feather(painter) * 0.5)));
}

/// The anti-aliased fill of a convex polygon, `f` points of feather on each side of the edge.
pub fn convex_mesh(points: &[Pos2], color_at: impl Fn(Pos2) -> Color32, f: f32) -> Mesh {
    let n = points.len();
    if n < 3 {
        return Mesh::default();
    }
    // Orientation decides which side of each edge is outside.
    let area: f32 = (0..n).map(|i| points[i].to_vec2().x * points[(i + 1) % n].y - points[(i + 1) % n].x * points[i].y).sum();
    let sign = if area >= 0.0 { 1.0 } else { -1.0 };
    let mut mesh = Mesh::default();
    mesh.vertices.reserve(1 + 2 * n);
    mesh.indices.reserve(9 * n);
    let centroid = points.iter().fold(Vec2::ZERO, |a, p| a + p.to_vec2()) / n as f32;
    mesh.colored_vertex(centroid.to_pos2(), color_at(centroid.to_pos2()));
    for i in 0..n {
        let prev = points[(i + n - 1) % n];
        let next = points[(i + 1) % n];
        let p = points[i];
        let e1 = (p - prev).normalized();
        let e2 = (next - p).normalized();
        let n1 = vec2(e1.y, -e1.x) * sign;
        let n2 = vec2(e2.y, -e2.x) * sign;
        let normal = (n1 + n2).normalized();
        let c = color_at(p);
        mesh.colored_vertex(p - normal * f, c);
        mesh.colored_vertex(p + normal * f, Color32::TRANSPARENT);
    }
    for i in 0..n as u32 {
        let j = (i + 1) % n as u32;
        let (ii, io, ji, jo) = (1 + 2 * i, 2 + 2 * i, 1 + 2 * j, 2 + 2 * j);
        mesh.indices.extend_from_slice(&[0, ii, ji, ii, io, jo, ii, jo, ji]);
    }
    mesh
}

/// The part of a convex polygon where `keep` is not negative (of a gradient: every piece between two of its stops, exactly affine
/// in colour). `keep` must be linear.
pub fn clip_half(points: &[Pos2], keep: impl Fn(Pos2) -> f32) -> Vec<Pos2> {
    let mut out = Vec::with_capacity(points.len() + 2);
    for i in 0..points.len() {
        let a = points[i];
        let b = points[(i + 1) % points.len()];
        let (da, db) = (keep(a), keep(b));
        if da >= 0.0 {
            out.push(a);
        }
        if (da >= 0.0) != (db >= 0.0) {
            out.push(a + (b - a) * (da / (da - db)));
        }
    }
    out
}

/// Fills a convex polygon with a multi-stop linear gradient (exact between stops), anti-aliased.
pub fn fill_gradient(painter: &Painter, points: &[Pos2], g: &Gradient) {
    if crate::retro::on() && g.stops.iter().all(|s| s.1.a() > 200) {
        // Flat; a veil over a picture stays one.
        let middle = sample(&g.stops, 0.5);
        fill_convex(painter, points, |_| middle);
        return;
    }
    if crate::cells::on() && g.stops.len() > 1 && g.stops.iter().all(|s| s.1.a() > 200) {
        // Dithered from its first colour to its last, as far as it is from the one to the other in between; a veil under words is not.
        let (d, last) = (g.end - g.start, g.stops[g.stops.len() - 1]);
        let (from, long) = (g.stops[0].0, (last.0 - g.stops[0].0).max(1e-3));
        let share = |p: Pos2| (((p - g.start).dot(d) / d.length_sq().max(1e-6) - from) / long).clamp(0.0, 1.0);
        crate::cells::gradient(painter, points, [g.stops[0].1, last.1], share);
        return;
    }
    let inner: Vec<f32> = g.stops.iter().map(|s| s.0).filter(|t| *t > 0.0 && *t < 1.0).collect();
    if inner.is_empty() {
        fill_convex(painter, points, |p| g.color(p));
        return;
    }
    // Interior pieces without feathering, then one feathered outline on top.
    let mut bounds = vec![f32::NEG_INFINITY];
    bounds.extend(inner);
    bounds.push(f32::INFINITY);
    let d = g.end - g.start;
    let len2 = d.length_sq().max(1e-6);
    let t_of = |p: Pos2| (p - g.start).dot(d) / len2;
    let mut mesh = Mesh::default();
    let parts = looks::convex_parts(points);
    for (part, w) in parts.iter().flat_map(|part| bounds.windows(2).map(move |w| (part, w))) {
        let (lo, hi) = (w[0], w[1]);
        let piece = clip_half(&clip_half(part, |p| t_of(p) - lo), |p| hi - t_of(p));
        if piece.len() < 3 {
            continue;
        }
        let base = mesh.vertices.len() as u32;
        for p in &piece {
            mesh.colored_vertex(*p, g.color(*p));
        }
        for k in 1..piece.len() as u32 - 1 {
            mesh.add_triangle(base, base + k, base + k + 1);
        }
    }
    painter.add(Shape::mesh(mesh));
    outline_feather(painter, points, |p| g.color(p));
}

/// A one-pixel anti-aliasing band around a convex polygon (for meshes painted without feathering).
fn outline_feather(painter: &Painter, points: &[Pos2], color_at: impl Fn(Pos2) -> Color32) {
    let f = feather(painter);
    let n = points.len();
    let area: f32 = (0..n).map(|i| points[i].x * points[(i + 1) % n].y - points[(i + 1) % n].x * points[i].y).sum();
    let sign = if area >= 0.0 { 1.0 } else { -1.0 };
    let mut mesh = Mesh::default();
    for i in 0..n {
        let prev = points[(i + n - 1) % n];
        let next = points[(i + 1) % n];
        let p = points[i];
        let e1 = (p - prev).normalized();
        let e2 = (next - p).normalized();
        let normal = (vec2(e1.y, -e1.x) * sign + vec2(e2.y, -e2.x) * sign).normalized();
        mesh.colored_vertex(p, color_at(p));
        mesh.colored_vertex(p + normal * f, Color32::TRANSPARENT);
    }
    for i in 0..n as u32 {
        let j = (i + 1) % n as u32;
        mesh.add_triangle(2 * i, 2 * i + 1, 2 * j + 1);
        mesh.add_triangle(2 * i, 2 * j + 1, 2 * j);
    }
    painter.add(Shape::mesh(mesh));
}

/// CSS-like box shadow of a rounded rectangle: a gaussian fall-off reaching `blur` points past its edge, made of rings
/// of the shape grown and shrunk. egui's blurred rectangles crease on shapes thinner than their blur (a hard line along
/// the middle, streaks under the corners: a tooltip's shadow); here a thin shape's shadow is the blurred box across its
/// narrower side, lighter in the middle and smooth through it.
pub fn shadow(painter: &Painter, rect: Rect, radius: f32, offset: Vec2, blur: f32, spread: f32, color: Color32) {
    if crate::is_optimized() {
        return;
    }
    let r = rect.translate(offset).expand(spread);
    if !r.is_finite() || r.width() <= 0.0 || r.height() <= 0.0 || color.a() == 0 || crate::retro::on() {
        return;
    }
    if crate::cells::on() {
        crate::cells::shadow(painter, rect, color);
        return;
    }
    painter.add(Shape::mesh(shadow_mesh(r, looks::shadow_radius(radius) + spread.max(0.0), blur, color)));
}

/// Rings of [`shadow`], from inside the shape (or its middle line) to `blur` outside it.
const SHADOW_RINGS: usize = 12;
/// Points on each ring's quarter circles.
const SHADOW_ARC: usize = 7;

fn shadow_mesh(r: Rect, radius: f32, blur: f32, color: Color32) -> Mesh {
    let blur = blur.max(0.5);
    let half = 0.5 * r.width().min(r.height());
    // The blurred box across the narrower side at a signed distance `d` from the edge (outside positive), the kernel a
    // gaussian of sigma blur / 2 cut at ±blur.
    let edge = normal_cdf(-2.0);
    let kernel = |u: f32| ((normal_cdf(2.0 * u / blur) - edge) / (1.0 - 2.0 * edge)).clamp(0.0, 1.0);
    let value = |d: f32| (kernel(-d) - kernel(-2.0 * half - d)).clamp(0.0, 1.0);
    let inner = (-blur).max(-half);
    let n = 4 * (SHADOW_ARC + 1);
    let mut mesh = Mesh::default();
    for k in 0..SHADOW_RINGS {
        let d = inner + (blur - inner) * k as f32 / (SHADOW_RINGS - 1) as f32;
        let ring = r.expand(d);
        let cr = (radius + d).clamp(0.0, (0.5 * ring.width().min(ring.height())).max(0.0));
        let c = color.gamma_multiply(value(d));
        // Corners clockwise from the bottom right, each a quarter circle (one point when sharp).
        let centres = [
            pos2(ring.right() - cr, ring.bottom() - cr),
            pos2(ring.left() + cr, ring.bottom() - cr),
            pos2(ring.left() + cr, ring.top() + cr),
            pos2(ring.right() - cr, ring.top() + cr),
        ];
        for (q, centre) in centres.iter().enumerate() {
            for j in 0..=SHADOW_ARC {
                let a = (q as f32 + j as f32 / SHADOW_ARC as f32) * TAU / 4.0;
                mesh.colored_vertex(*centre + Vec2::angled(a) * cr, c);
            }
        }
    }
    for k in 0..SHADOW_RINGS as u32 - 1 {
        let (a, b) = (k * n as u32, (k + 1) * n as u32);
        for i in 0..n as u32 {
            let j = (i + 1) % n as u32;
            mesh.add_triangle(a + i, b + i, b + j);
            mesh.add_triangle(a + i, b + j, a + j);
        }
    }
    // The innermost ring filled (a line, no area, on shapes thinner than twice the blur).
    let centre = mesh.vertices.len() as u32;
    mesh.colored_vertex(r.center(), color.gamma_multiply(value(inner)));
    for i in 0..n as u32 {
        mesh.add_triangle(centre, i, (i + 1) % n as u32);
    }
    mesh
}

/// The standard normal distribution's cumulative function (Abramowitz and Stegun 7.1.26, within 1.5e-7).
fn normal_cdf(x: f32) -> f32 {
    let z = x.abs() / std::f32::consts::SQRT_2;
    let t = 1.0 / (1.0 + 0.327_591_1 * z);
    let poly = t * (0.254_829_6 + t * (-0.284_496_74 + t * (1.421_413_7 + t * (-1.453_152 + t * 1.061_405_4))));
    let erf = 1.0 - poly * (-z * z).exp();
    0.5 * (1.0 + if x >= 0.0 { erf } else { -erf })
}

/// A stroked arc with round caps. Angles in radians, 0 = 3 o'clock, positive = clockwise on screen.
pub fn arc(painter: &Painter, center: Pos2, radius: f32, start: f32, sweep: f32, width: f32, color: Color32) {
    arc_colored(painter, center, radius, start, sweep, width, |_| color);
}

/// A stroked arc whose colour comes from its position (for gradient strokes), round caps, anti-aliased.
pub fn arc_colored(painter: &Painter, center: Pos2, radius: f32, start: f32, sweep: f32, width: f32, color_at: impl Fn(Pos2) -> Color32) {
    if sweep.abs() < 1e-4 || width <= 0.0 {
        return;
    }
    if crate::retro::cuts_round() {
        // Its ring is a cut square there ([`ring`]): it runs along that.
        crate::retro::along_box(painter, center, radius, start, sweep, egui::Stroke::new(width, color_at(center)));
        return;
    }
    let f = feather(painter);
    let half = width * 0.5;
    let segs = ((sweep.abs() * radius / 3.0).ceil() as usize).clamp(4, 256);
    let mut mesh = Mesh::default();
    for i in 0..=segs {
        let a = start + sweep * i as f32 / segs as f32;
        let dir = Vec2::angled(a);
        let p = center + dir * radius;
        let c = color_at(p);
        // outer feather, outer, inner, inner feather
        mesh.colored_vertex(center + dir * (radius + half + f * 0.5), Color32::TRANSPARENT);
        mesh.colored_vertex(center + dir * (radius + half - f * 0.5), c);
        mesh.colored_vertex(center + dir * (radius - half + f * 0.5).max(0.0), c);
        mesh.colored_vertex(center + dir * (radius - half - f * 0.5).max(0.0), Color32::TRANSPARENT);
    }
    for i in 0..segs as u32 {
        let a = 4 * i;
        let b = a + 4;
        for k in 0..3 {
            mesh.add_triangle(a + k, b + k, b + k + 1);
            mesh.add_triangle(a + k, b + k + 1, a + k + 1);
        }
    }
    painter.add(Shape::mesh(mesh));
    // Round caps.
    for a in [start, start + sweep] {
        let p = center + Vec2::angled(a) * radius;
        painter.circle_filled(p, half, color_at(p));
    }
}

/// A dashed circle (`pattern` = dash and gap lengths in points), turned by `rotation` radians.
pub fn dashed_circle(painter: &Painter, center: Pos2, radius: f32, pattern: [f32; 2], width: f32, color: Color32, rotation: f32) {
    let [dash, gap] = pattern;
    let circumference = TAU * radius;
    // No pattern (or no circle) would ask for endless dashes: a plain ring then.
    let period = dash + gap;
    if period.is_nan() || period <= 0.0 || !circumference.is_finite() {
        ring(painter, center, radius, width, color);
        return;
    }
    let count = ((circumference / period).floor().max(1.0) as usize).min(4096);
    let step = TAU / count as f32;
    let dash_angle = step * dash / (dash + gap);
    for i in 0..count {
        let a = rotation + step * i as f32;
        let p0 = center + Vec2::angled(a) * radius;
        let p1 = center + Vec2::angled(a + dash_angle) * radius;
        painter.line_segment([p0, p1], egui::Stroke::new(width, color));
    }
}

/// A thin circle outline, anti-aliased by egui.
pub fn ring(painter: &Painter, center: Pos2, radius: f32, width: f32, color: Color32) {
    painter.circle_stroke(center, radius, egui::Stroke::new(width, color));
}

/// `mesh` cut to the convex polygon `shape` (any winding): each triangle clipped to it, colours carried along its edges.
/// What is painted inside a rounded panel (a light in its corner) stays inside its rounded corners, where a clip rectangle
/// would let it show square past them (batch 1215: the event form's live preview).
pub fn clip_mesh_to_convex(mesh: &Mesh, shape: &[Pos2]) -> Mesh {
    let mut out = Mesh::default();
    let n = shape.len();
    if n < 3 {
        return out;
    }
    let parts = looks::convex_parts(shape);
    if parts.len() > 1 {
        parts.iter().for_each(|part| out.append(clip_mesh_to_convex(mesh, part)));
        return out;
    }
    let area: f32 = (0..n).map(|i| shape[i].x * shape[(i + 1) % n].y - shape[(i + 1) % n].x * shape[i].y).sum();
    let sign = if area >= 0.0 { 1.0 } else { -1.0 };
    let lerp = |a: Color32, b: Color32, t: f32| {
        let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round().clamp(0.0, 255.0) as u8;
        Color32::from_rgba_premultiplied(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()), m(a.a(), b.a()))
    };
    for tri in mesh.indices.chunks_exact(3) {
        let mut poly: Vec<(Pos2, Color32)> = tri.iter().map(|&i| (mesh.vertices[i as usize].pos, mesh.vertices[i as usize].color)).collect();
        for e in 0..n {
            if poly.len() < 3 {
                break;
            }
            let (a, b) = (shape[e], shape[(e + 1) % n]);
            let side = |p: Pos2| sign * ((b - a).x * (p - a).y - (b - a).y * (p - a).x);
            let mut next = Vec::with_capacity(poly.len() + 2);
            for k in 0..poly.len() {
                let (p, pc) = poly[k];
                let (q, qc) = poly[(k + 1) % poly.len()];
                let (dp, dq) = (side(p), side(q));
                if dp >= 0.0 {
                    next.push((p, pc));
                }
                if (dp >= 0.0) != (dq >= 0.0) {
                    let t = dp / (dp - dq);
                    next.push((p + (q - p) * t, lerp(pc, qc, t)));
                }
            }
            poly = next;
        }
        if poly.len() < 3 {
            continue;
        }
        let base = out.vertices.len() as u32;
        for (p, c) in &poly {
            out.colored_vertex(*p, *c);
        }
        for k in 1..poly.len() as u32 - 1 {
            out.add_triangle(base, base + k, base + k + 1);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How far the highlight's outline runs from the frame's, around their top-left corners.
    fn gaps(frame: Rect, frame_r: f32, inner: Rect, inner_points: &[Pos2]) -> (f32, f32) {
        let outer = squircle_points(frame, frame_r);
        let corner = |p: &&Pos2| p.x < inner.left() + nested_radius(frame, frame_r, inner) && p.y < inner.top() + nested_radius(frame, frame_r, inner);
        let distances: Vec<f32> = inner_points.iter().filter(corner).map(|p| outer.iter().map(|q| p.distance(*q)).fold(f32::MAX, f32::min)).collect();
        assert!(distances.len() > 4);
        (distances.iter().copied().fold(f32::MAX, f32::min), distances.iter().copied().fold(0.0, f32::max))
    }

    #[test]
    fn a_nested_highlight_follows_its_frames_corner() {
        // The preview window's light switch: frame 38 high, highlight inset by 4.
        let frame = Rect::from_min_size(pos2(100.0, 50.0), vec2(240.0, 38.0));
        let r = crate::theme::squircle(19.0);
        let inner = Rect::from_min_size(pos2(104.0, 54.0), vec2(116.0, 30.0));
        assert_eq!(nested_radius(frame, r, inner), 15.0);
        let (near, far) = gaps(frame, r, inner, &squircle_points(inner, nested_radius(frame, r, inner)));
        assert!(near >= 3.5 && far <= 5.5, "the gap stays about 4 all the way round the corner: {near}..{far}");
        // What it was: a circular corner, which pinches the gap at the corner's start and opens it at the diagonal.
        let (old_near, old_far) = gaps(frame, r, inner, &rounded_rect_points(inner, 15.0));
        assert!(old_far - old_near > far - near + 1.0, "circle {old_near}..{old_far}, squircle {near}..{far}");
        // A frame's radius past half its height counts for what is drawn; a square frame leaves nothing to follow.
        assert_eq!(nested_radius(frame, 500.0, inner), 15.0);
        assert_eq!(nested_radius(frame, 2.0, inner), 0.0);
    }

    #[test]
    fn shadows_fall_off_smoothly_even_on_shapes_thinner_than_their_blur() {
        let black = Color32::from_black_alpha(200);
        for (rect, radius, blur) in [
            (Rect::from_min_size(pos2(10.0, 10.0), vec2(120.0, 28.0)), 14.0, 40.0),
            (Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 400.0)), 24.0, 48.0),
            (Rect::from_min_size(pos2(5.0, 5.0), vec2(3.0, 3.0)), 0.0, 20.0),
        ] {
            let mesh = shadow_mesh(rect, radius, blur, black);
            assert!(mesh.vertices.iter().all(|v| v.pos.is_finite() && rect.expand(blur + 0.01).contains(v.pos)));
            assert!(mesh.vertices.iter().all(|v| v.color.a() <= 200));
            assert!(mesh.indices.iter().all(|&i| (i as usize) < mesh.vertices.len()));
            // Nothing at its outer edge; the middle darkest.
            let outer = &mesh.vertices[(SHADOW_RINGS - 1) * 4 * (SHADOW_ARC + 1)..SHADOW_RINGS * 4 * (SHADOW_ARC + 1)];
            assert!(outer.iter().all(|v| v.color.a() == 0));
            let centre = mesh.vertices.last().unwrap().color.a();
            assert!(mesh.vertices.iter().all(|v| v.color.a() <= centre));
        }
        // A large shape is fully dark inside, a thin one lighter (its blurred box).
        assert_eq!(shadow_mesh(Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 400.0)), 24.0, 48.0, black).vertices.last().unwrap().color.a(), 200);
        let thin = shadow_mesh(Rect::from_min_size(pos2(0.0, 0.0), vec2(120.0, 28.0)), 14.0, 40.0, black).vertices.last().unwrap().color.a();
        assert!(thin > 60 && thin < 180, "{thin}");
        assert!((normal_cdf(0.0) - 0.5).abs() < 1e-6 && (normal_cdf(1.96) - 0.975).abs() < 1e-3 && (normal_cdf(-1.96) - 0.025).abs() < 1e-3);
    }

    /// How opaque a mesh of plain triangles is at `p` (the most of any triangle over it).
    fn coverage(mesh: &Mesh, p: Pos2) -> u8 {
        let mut most = 0.0f32;
        for t in mesh.indices.chunks(3) {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| mesh.vertices[i as usize]);
            let d = (b.pos - a.pos).x * (c.pos - a.pos).y - (b.pos - a.pos).y * (c.pos - a.pos).x;
            if d.abs() < 1e-6 {
                continue;
            }
            let u = ((p - a.pos).x * (c.pos - a.pos).y - (p - a.pos).y * (c.pos - a.pos).x) / d;
            let v = ((b.pos - a.pos).x * (p - a.pos).y - (b.pos - a.pos).y * (p - a.pos).x) / d;
            if u >= -1e-4 && v >= -1e-4 && u + v <= 1.0 + 1e-4 {
                most = most.max(a.color.a() as f32 * (1.0 - u - v) + b.color.a() as f32 * u + c.color.a() as f32 * v);
            }
        }
        most.round() as u8
    }

    /// Outside (above 1), on (1) or inside (below 1) a squircle of radius `r` in `rect`, `p` being in one of its corners.
    fn squircle_side(rect: Rect, r: f32, p: Pos2) -> f32 {
        let centre = pos2(p.x.clamp(rect.left() + r, rect.right() - r), p.y.clamp(rect.top() + r, rect.bottom() - r));
        ((p.x - centre.x).abs() / r).powi(4) + ((p.y - centre.y).abs() / r).powi(4)
    }

    /// The side panel's list: a frame of squircle radius 48, the list clipped 8 points inside it (14 on the right, where
    /// its scroll bar runs).
    #[test]
    fn corner_masks_cover_exactly_what_the_frames_shape_leaves_out_and_stay_inside_the_frame() {
        let frame = Rect::from_min_size(pos2(100.0, 50.0), vec2(400.0, 600.0));
        let inner = Rect::from_min_max(frame.min + vec2(8.0, 8.0), frame.max - vec2(14.0, 8.0));
        let r = nested_radius(frame, 48.0, inner);
        assert_eq!(r, 40.0);
        let mesh = clipped_corners_mesh(inner, r, Color32::RED, 0.5);
        // No part of a mask shows outside the frame, whatever is behind it there.
        for v in &mesh.vertices {
            if v.color.a() > 0 {
                assert!(squircle_side(frame, 48.0, v.pos) <= 1.0, "{:?} is outside the frame", v.pos);
            }
        }
        let (mut covered, mut open) = (0, 0);
        let mut y = inner.top() + 0.25;
        while y < inner.bottom() {
            let mut x = inner.left() + 0.25;
            while x < inner.right() {
                let p = pos2(x, y);
                let side = squircle_side(inner, r, p);
                // Clear of the feather: well outside the shape or inside it.
                if side > 1.15 {
                    assert_eq!(coverage(&mesh, p), 255, "content shows at {p:?} outside the frame's shape ({side})");
                    covered += 1;
                } else if side < 0.85 {
                    assert_eq!(coverage(&mesh, p), 0, "a mask covers content at {p:?} ({side})");
                    open += 1;
                }
                x += 1.0;
            }
            y += if y - inner.top() > 60.0 && inner.bottom() - y > 60.0 { 20.0 } else { 1.0 };
        }
        assert!(covered > 100 && open > 1000, "{covered} {open}");
        // A hair beside the list's left edge too: a card's soft edge lies there.
        let beside = pos2(inner.left() - 0.5, inner.bottom() - 10.0);
        assert_eq!(coverage(&mesh, beside), 255);
    }

    #[test]
    fn a_clip_as_far_inside_as_the_frames_radius_has_no_mask() {
        let frame = Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 600.0));
        let inner = frame.shrink(48.0);
        assert!(clipped_corners_mesh(inner, nested_radius(frame, 48.0, inner), Color32::RED, 0.5).vertices.is_empty());
    }

    #[test]
    fn outlines_with_meeting_corners_repeat_no_point() {
        // A 64-point high bar with corners of half its height (the Visited worlds selection bar).
        let rect = Rect::from_min_size(pos2(437.0, 732.0), vec2(640.0, 64.0));
        for pts in [squircle_points(rect.shrink(0.5), 43.5), rounded_rect_points(rect, 40.0)] {
            for (i, p) in pts.iter().enumerate() {
                let next = pts[(i + 1) % pts.len()];
                assert!((*p - next).length() >= 0.25, "point {i} repeats");
                assert!(rect.expand(0.01).contains(*p));
            }
            // Its stroke stays on the shape.
            let mut mesh = Mesh::default();
            let mut tess = egui::epaint::Tessellator::new(1.0, egui::epaint::TessellationOptions::default(), [1, 1], vec![]);
            tess.tessellate_shape(Shape::closed_line(pts, egui::Stroke::new(1.0, Color32::WHITE)), &mut mesh);
            assert!(mesh.vertices.iter().all(|v| rect.expand(2.0).contains(v.pos)));
        }
    }

    /// Batch 1215: nothing of a mesh clipped to a rounded rectangle lies in its cut corners; inside, it is whole.
    #[test]
    fn a_mesh_clipped_to_a_rounded_rectangle_stays_out_of_its_corners() {
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 300.0));
        let shape = rounded_rect_points(rect, 24.0);
        // A fan lit at the top right corner, as the preview's light.
        let mut mesh = Mesh::default();
        mesh.colored_vertex(rect.right_top(), Color32::WHITE);
        for k in 0..=48 {
            let a = TAU * k as f32 / 48.0;
            mesh.colored_vertex(rect.right_top() + vec2(a.cos(), a.sin()) * 200.0, Color32::TRANSPARENT);
        }
        for k in 0..48u32 {
            mesh.add_triangle(0, 1 + k, 2 + k);
        }
        let cut = clip_mesh_to_convex(&mesh, &shape);
        assert!(!cut.vertices.is_empty());
        let corner = pos2(rect.right() - 24.0, rect.top() + 24.0);
        for v in &cut.vertices {
            assert!(rect.expand(0.01).contains(v.pos), "{:?}", v.pos);
            // In the corner's square, only on or inside its arc.
            if v.pos.x > corner.x && v.pos.y < corner.y {
                assert!((v.pos - corner).length() <= 24.0 + 0.01, "{:?} is past the rounded corner", v.pos);
            }
        }
        // The light still fills the panel near the corner, at a point well inside it.
        let probe = pos2(rect.right() - 40.0, rect.top() + 40.0);
        let covered = cut.indices.chunks_exact(3).any(|t| {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| cut.vertices[i as usize].pos);
            let s = |p: Pos2, q: Pos2| (q - p).x * (probe - p).y - (q - p).y * (probe - p).x;
            let (d1, d2, d3) = (s(a, b), s(b, c), s(c, a));
            !((d1 < 0.0 || d2 < 0.0 || d3 < 0.0) && (d1 > 0.0 || d2 > 0.0 || d3 > 0.0))
        });
        assert!(covered, "inside, still lit");
    }

    /// b1216/shell [8]: a band at a panel's foot follows the panel's corners, never wider than the panel at any height
    /// (a band rounded on its own was, by its clamped radius: square-ish corners past the panel's outline).
    #[test]
    fn a_band_follows_the_corners_of_the_shape_it_is_cut_from() {
        let panel = Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 700.0));
        let radii = [48.0; 4];
        let band = squircle_band_points(panel, radii, 672.0, 700.0);
        assert!(band.iter().all(|p| p.y >= 672.0 - 1e-3 && p.y <= 700.0 + 1e-3), "inside the band's heights");
        let outline = squircle_points_corners(panel, radii);
        // At each height of the band, its left edge is not left of the panel's.
        let left_at = |pts: &[Pos2], y: f32| -> f32 {
            let n = pts.len();
            (0..n).filter_map(|i| {
                let (a, b) = (pts[i], pts[(i + 1) % n]);
                ((a.y - y) * (b.y - y) <= 0.0 && (a.y - b.y).abs() > 1e-6).then(|| a.x + (b.x - a.x) * (y - a.y) / (b.y - a.y))
            }).fold(f32::INFINITY, f32::min)
        };
        for y in [673.0, 680.0, 690.0, 699.0] {
            assert!(left_at(&band, y) >= left_at(&outline, y) - 0.05, "at {y}: band {} panel {}", left_at(&band, y), left_at(&outline, y));
        }
        // What the old way painted: the band rounded on its own reaches further out near the bottom.
        let alone = squircle_points_corners(Rect::from_min_max(pos2(0.0, 672.0), pos2(600.0, 700.0)), radii);
        assert!(left_at(&alone, 695.0) < left_at(&outline, 695.0) - 2.0, "the clamped band was the defect");
    }
}
