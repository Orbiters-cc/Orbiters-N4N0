//! The 3D view in its capture's window, in the place of the capture's picture (batch 1233, row 17: "View in 3D" and the window that opens on a
//! 3D capture are one). The window shows the picture at once; the splats are drawn from the camera that took that very picture, with its
//! framing and its tilt ([`views::pictured`]), and fade in over it, so that nothing jumps; the tilt goes once they are there. Then the view is
//! moved through in the window, or over the whole of it ([`Viewer::chrome`]), and the modes that need the room (Edit in 3D, Select splats, the
//! photo editor) take it and give it back.
//!
//! The splats are drawn unseen into their texture, and that texture is painted as the picture is: squircle corners, cropped to cover, faded.
//! While the window's picture changes its size the texture keeps its own and the camera's field of view follows the frame, so that the framing
//! moves with it.

use super::*;
use crate::pages::gallery::live::turned;
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::blur::Textures;
use orbiters_ui::{feedback, paint};

/// How long the picture's tilt takes to go, seconds.
const UPRIGHT: f64 = 0.9;

/// The splats' texture as the window's painter knows it; it goes with the view.
struct Native {
    id: egui::TextureId,
    textures: Textures,
    /// The target it shows ([`Presented::serial`]).
    serial: u64,
}

impl Drop for Native {
    fn drop(&mut self) {
        self.textures.write().free_texture(&self.id);
    }
}

/// Every view fades in on a spring of its own.
static VIEWS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

#[derive(Default)]
pub(super) struct State {
    /// Told apart from every other view (0: not shown in a window yet).
    serial: u64,
    /// It took the picture's place, the window at rest.
    taken: bool,
    native: Option<Native>,
    /// The size the splats are drawn at, kept while the window's picture is on its way to another.
    size: Option<(u32, u32)>,
    /// The tilt of the picture's camera (its up), and since when it goes.
    up: Option<([f32; 3], Option<f64>)>,
    /// The window closes: where the view was as it started to, its up, and how open the window was. It goes from there to where the card's is.
    leaving: Option<(Orbit, [f32; 3], f32)>,
    /// How far it has given way to the card's view under it, closing on frames that come too late to follow the window ([`Viewer::show_in`]).
    gone: f32,
    /// Opened again on its way back: which view asked of the integrated GPU has to be there before it takes the card's place again, and whether
    /// it does by now ([`coming_back`]).
    awaited: Option<u64>,
    back: bool,
    /// Moved by the person: the hint has done its work.
    touched: bool,
    /// How the far and the poorly seen show is open.
    display: bool,
    corners: [f32; 4],
}

impl State {
    /// The corners of what it is drawn in (none over the whole window).
    pub(super) fn corners(&self) -> [f32; 4] {
        self.corners
    }
}

/// Where and how the window shows the view.
pub(crate) struct Within<'a> {
    pub gpu: &'a Handles,
    /// The picture's frame now, and where it comes to rest.
    pub picture: Rect,
    pub settled: Rect,
    pub radii: [f32; 4],
    /// The shape (width over height) of the picture shown until the splats are there.
    pub shape: f32,
    /// How much of the view shows: closing, the card's comes back over it.
    pub open: f32,
    /// How open the window is, 0 to 1.
    pub way: f32,
    /// Where the camera of the card's own live view is, and what it turns about ([`turned`]).
    pub card: Option<([f32; 2], f32)>,
    /// It takes the pointer and the keys (not while the window closes).
    pub live: bool,
}

/// The vertical field of view to draw a texture of shape `texture` with, for a frame of shape `frame` covered by it to show what a picture of
/// shape `picture` and field of view `fov_y` shows covering that frame: the same middle at the same scale, whatever shape each has.
pub(in crate::pages) fn framing(fov_y: f32, picture: f32, frame: f32, texture: f32) -> f32 {
    let half = (0.5 * views::usable_fov(fov_y)).tan();
    // A frame wider than the picture cuts it at the top and the bottom.
    let shown = half * (picture / frame.max(1e-3)).min(1.0);
    2.0 * (shown / (texture / frame.max(1e-3)).min(1.0)).atan()
}

/// The window's way open where a closing view is where its card's is: the splats start to fade over the card's own view there ([`Within::open`]).
const HANDED: f32 = 0.35;

/// Between two views, `k` of the way (0 to 1), the shorter way round.
fn between(a: Orbit, b: Orbit, k: f32) -> Orbit {
    use std::f32::consts::{PI, TAU};
    let mix = |x: f32, y: f32| x + (y - x) * k;
    Orbit {
        pivot: std::array::from_fn(|i| mix(a.pivot[i], b.pivot[i])),
        yaw: a.yaw + ((b.yaw - a.yaw + PI).rem_euclid(TAU) - PI) * k,
        pitch: mix(a.pitch, b.pitch),
        distance: mix(a.distance.max(1e-3).ln(), b.distance.max(1e-3).ln()).exp(),
        fov_y: mix(a.fov_y, b.fov_y),
    }
}

/// How far a view is on its way back to its card's, with the window's own movement: it was `from` open when it started to close, and is `way`
/// open now.
fn handed(from: f32, way: f32) -> f32 {
    ((from - way) / (from - HANDED).max(1e-3)).clamp(0.0, 1.0)
}

/// A closing view and its up, on the way from where they were as the window started to close, that much open, to their card's.
fn homeward((from, from_up, open): (Orbit, [f32; 3], f32), (to, to_up): (Orbit, [f32; 3]), way: f32) -> (Orbit, [f32; 3]) {
    let k = handed(open, way);
    (between(from, to, k), normalize(std::array::from_fn(|i| from_up[i] + (to_up[i] - from_up[i]) * k)))
}

/// How far a view opened again on its way back has given way to its card's, `dt` seconds on, and whether it is coming back: whole behind the
/// card's until a frame of where it is now is `there`, as the one from before it closed would show again, then jump.
fn coming_back(gone: f32, back: bool, there: bool, dt: f32) -> (f32, bool) {
    let back = back || there && gone > 0.97;
    (if back { (gone - 6.0 * dt).max(0.0) } else { (gone + 12.0 * dt).min(1.0) }, back)
}

/// The camera's up at `k` (0 to 1) of the way from the picture's to upright.
fn upright(up: [f32; 3], k: f32) -> [f32; 3] {
    let k = k.clamp(0.0, 1.0);
    let k = k * k * (3.0 - 2.0 * k);
    normalize([up[0] * (1.0 - k), up[1] * (1.0 - k) + k, up[2] * (1.0 - k)])
}

/// A point rect on the pixel grid: the splats' pixels land on the screen's.
pub(crate) fn on_pixels(r: Rect, ppp: f32) -> Rect {
    let s = |v: f32| (v * ppp).round() / ppp;
    Rect::from_min_max(pos2(s(r.left()), s(r.top())), pos2(s(r.right()), s(r.bottom())))
}

impl Viewer {
    /// A mode of the view needs the whole window: Edit in 3D (or it opens once the splats are there), Select splats, the photo editor.
    pub fn needs_room(&self) -> bool {
        self.editor.is_some() || self.select.on() || self.edit3d.opens()
    }

    /// Leaves whatever of it has the whole window.
    pub fn give_back_room(&mut self, ctx: &egui::Context) {
        self.editor = None;
        self.edit3d.close();
        if let Some(e) = self.loaded.as_mut().and_then(|l| l.edits.as_mut()) {
            e.lamps_kept();
        }
        if self.select.on() {
            self.leave_select(ctx);
        }
    }

    /// Edit in 3D, opened now or once the splats are there.
    pub fn edit_in_3d(&mut self) {
        self.edit3d.enter_once_loaded();
    }

    /// Its Export dialog is open.
    pub fn exporting(&self) -> bool {
        self.export.is_some()
    }

    /// It draws a first picture still sharpening.
    pub fn first(&self) -> bool {
        self.loaded.as_ref().is_some_and(|l| l.first)
    }

    /// The splats show in the window (screenshots wait for them).
    pub fn shows_inside(&self) -> bool {
        self.inside.native.is_some()
    }

    /// Where it looks, how many frames were drawn and why one could not be (screenshots follow a closing window's).
    pub(crate) fn looks(&self) -> String {
        let (drawn, error) = match self.loaded.as_ref().map(|l| &l.source) {
            Some(Source::Window(r)) => {
                // (locked once: twice in one expression waits for itself for ever)
                let r = r.locked();
                (r.drawn, r.error.clone())
            }
            _ => (super::super::splat_worker::DRAWN.load(std::sync::atomic::Ordering::Relaxed), self.error.clone()),
        };
        let at = self.orbit.map(|o| (o.yaw.to_degrees(), o.pitch.to_degrees(), o.distance, o.fov_y.to_degrees()));
        format!("{at:.1?}, {drawn} drawn, {error:?}") // i18n: not shown (the screenshot tool)
    }

    /// Goes to the next recorded view (`step` 1) or the one before (-1).
    pub(super) fn step_view(&mut self, step: i64) {
        let Some(l) = self.loaded.as_ref().filter(|l| !l.views.is_empty()) else { return };
        self.view = (self.view as i64 + step).rem_euclid(l.views.len() as i64) as usize;
        self.orbit = Some(Orbit::from_view(&l.views[self.view], l.depth));
        self.inside.up = None;
    }

    /// Back to the recorded view it is on.
    pub(super) fn to_recorded(&mut self) {
        self.step_view(0);
    }

    /// The view where the picture's camera stood, framed and tilted as the picture is.
    fn start_as_pictured(&mut self) {
        let Some(l) = self.loaded.as_ref() else { return };
        let Some(p) = l.pictured else { return };
        let v = l.views[p.index];
        self.view = p.index;
        self.orbit = Some(Orbit::from_view(&View { forward: p.forward, fov_y: p.fov_y, ..v }, l.depth));
        self.inside.up = Some((p.up, None));
    }

    /// Where the card's live view is, seen from the picture's camera: the view it closes to, and its up.
    fn on_the_card(&self, card: Option<([f32; 2], f32)>) -> Option<(Orbit, [f32; 3])> {
        let l = self.loaded.as_ref()?;
        let p = l.pictured?;
        let v = l.views[p.index];
        let (pose, depth) = card.unwrap_or(([0.0; 2], l.depth));
        let (position, forward) = turned(v.position, p.forward, p.up, depth, pose);
        Some((Orbit::from_view(&View { position, forward, fov_y: p.fov_y, ..v }, depth), p.up))
    }

    /// Draws the splats in the window's picture, moved by `resp` (the picture's own response, which senses clicks and drags); how much of the
    /// picture they cover, 0 to 1.
    pub(crate) fn show_in(&mut self, ui: &Ui, resp: &egui::Response, w: &Within<'_>, integrated: bool) -> f32 {
        let ctx = ui.ctx().clone();
        let was = self.loaded.is_some();
        self.tend(&ctx, integrated);
        if !was && self.loaded.is_some() {
            self.start_as_pictured();
        }
        self.inside.corners = w.radii;
        if self.inside.serial == 0 {
            self.inside.serial = VIEWS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        let now = ctx.input(|i| i.time);
        let ppp = ctx.pixels_per_point();
        let moving = (w.picture.min - w.settled.min).abs().max_elem() > 0.5 || (w.picture.max - w.settled.max).abs().max_elem() > 0.5;
        let p = ui.painter().clone();
        if w.live {
            // Opened again on its way back: it goes on from where it is.
            if self.inside.leaving.take().is_some() {
                self.inside.awaited = self.loaded.as_ref().and_then(|l| match &l.source {
                    Source::Integrated(worker) => Some(worker.asked()),
                    Source::Window(_) => None,
                });
                self.moved = now;
            }
            let mut steered = false;
            if let Some(orbit) = self.orbit.as_mut() {
                let before = *orbit;
                let typing = ctx.memory(|m| m.focused().is_some());
                steer(ui, resp, orbit, w.picture, ((w.picture.height() * ppp) as u32).max(16), false, !typing);
                steered = *orbit != before;
            }
            if steered {
                self.moved = now;
                self.inside.touched = true;
                if let Some((_, since)) = self.inside.up.as_mut() {
                    since.get_or_insert(now);
                }
            }
            if resp.double_clicked() {
                self.to_recorded();
                self.moved = now;
            }
        }
        // Whole frames of it are there: the texture painted follows the target drawn into.
        let ready = self.follow_target(w.gpu);
        self.inside.taken |= ready && !moving;
        let seen = anim::toggle(&ctx, Id::unique(("splats-inside", self.inside.serial)), self.inside.taken, Spring::SOFT).clamp(0.0, 1.0);
        if let (Some(mut orbit), true) = (self.orbit, self.loaded.is_some()) {
            if seen > 0.99 && w.live {
                if let Some((_, since)) = self.inside.up.as_mut() {
                    since.get_or_insert(now);
                }
            }
            let mut up = match self.inside.up {
                Some((up, since)) => {
                    let k = since.map_or(0.0, |s| ((now - s) / UPRIGHT) as f32);
                    if since.is_some() {
                        ctx.request_repaint();
                    }
                    if k >= 1.0 {
                        self.inside.up = None;
                    }
                    upright(up, k)
                }
                None => [0.0, 1.0, 0.0],
            };
            if let Some(to) = self.on_the_card(w.card).filter(|_| !w.live) {
                let from = *self.inside.leaving.get_or_insert((orbit, up, w.way.max(HANDED + 0.05)));
                (orbit, up) = homeward(from, to, w.way);
                // The integrated GPU's frames come a few of the window's later, the window lands within as many: it turns into the card's own view
                // on its way back instead of holding the old one until it lands.
                if self.loaded.as_ref().is_some_and(|l| l.source.integrated()) {
                    self.inside.back = false;
                    self.inside.gone = self.inside.gone.max(orbiters_ui::viewer::smoothstep(0.0, 1.0, handed(from.2, w.way)));
                }
                self.orbit = Some(orbit);
                self.inside.up = Some((up, None));
                self.moved = now;
            }
            let settled = (((w.settled.width() * ppp).round() as u32).max(16), ((w.settled.height() * ppp).round() as u32).max(16));
            let size = if moving { self.inside.size.unwrap_or(settled) } else { settled };
            self.inside.size = Some(size);
            let slow = self.integrated || self.loaded.as_ref().is_some_and(|l| l.source.integrated());
            let size = if slow && now - self.moved < SHARP_AFTER {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(SHARP_AFTER - (now - self.moved)));
                within(size.0, size.1, MOVING_PIXELS)
            } else {
                size
            };
            let frame = w.picture.width() / w.picture.height().max(1.0);
            let fov_y = framing(orbit.fov_y, w.shape, frame, size.0 as f32 / size.1 as f32);
            let f = orbit.forward();
            let eye = std::array::from_fn(|k| orbit.pivot[k] - f[k] * orbit.distance);
            let camera = Camera::look(eye, f, up, fov_y, size.0, size.1);
            if let Some(e) = self.draw_splats(&ctx, &p, w.picture, camera, true) {
                self.inside_problem(ui, &p, w.picture, &tr!("This view could not be drawn: {e}", e = e));
            }
            if !ready || seen < 1.0 {
                ctx.request_repaint();
            }
        }
        if let Some(e) = self.error.clone() {
            self.inside_problem(ui, &p, w.picture, &tr!("The splats could not be shown: {e}", e = e));
        }
        if w.live && self.inside.gone > 0.0 {
            // Opened again on its way back: the card's view goes on until a frame of where it is now is there.
            let there = match (self.inside.awaited, self.loaded.as_ref().map(|l| &l.source)) {
                (Some(n), Some(Source::Integrated(worker))) => worker.shown().of() >= n,
                _ => true,
            };
            (self.inside.gone, self.inside.back) = coming_back(self.inside.gone, self.inside.back, there, ctx.input(|i| i.stable_dt).min(0.05));
            ctx.request_repaint();
        }
        let alpha = seen * w.open * (1.0 - self.inside.gone);
        if let (Some(n), true) = (&self.inside.native, alpha > 0.001) {
            let t = self.inside.size.map_or(1.0, |(w, h)| w as f32 / h.max(1) as f32);
            let frame = w.picture.width() / w.picture.height().max(1.0);
            // A pixel or less of difference is rounding: the texture is shown as it is.
            let (u, v) = if (t / frame - 1.0).abs() < 0.004 { (1.0, 1.0) } else if frame > t { (1.0, t / frame) } else { (frame / t, 1.0) };
            let uv = Rect::from_center_size(pos2(0.5, 0.5), vec2(u, v));
            paint::squircle_texture(&p, w.picture, w.radii.map(theme::squircle), n.id, uv, Color32::WHITE.gamma_multiply(alpha));
        }
        alpha
    }

    /// The window's texture follows the splats' newest target once whole frames are in it; whether one is there to paint.
    fn follow_target(&mut self, gpu: &Handles) -> bool {
        let newest = self.loaded.as_ref().and_then(|l| match &l.source {
            Source::Window(renderer) => {
                let r = renderer.locked();
                r.target.as_ref().filter(|_| r.drawn >= INCOMING_FRAMES).map(|t| (t.view.clone(), t.serial))
            }
            Source::Integrated(worker) => worker.shown().target(),
        });
        if let Some((view, serial)) = newest {
            match self.inside.native.as_mut() {
                Some(n) if n.serial == serial => {}
                Some(n) => {
                    n.textures.write().update_egui_texture_from_wgpu_texture(&gpu.device, &view, wgpu::FilterMode::Linear, n.id);
                    n.serial = serial;
                }
                None => {
                    let id = gpu.textures.write().register_native_texture(&gpu.device, &view, wgpu::FilterMode::Linear);
                    self.inside.native = Some(Native { id, textures: gpu.textures.clone(), serial });
                }
            }
        }
        self.inside.native.is_some()
    }

    /// Why the splats are not there, over the picture.
    fn inside_problem(&self, ui: &Ui, p: &egui::Painter, picture: Rect, text: &str) {
        let t = Txt::new(text, 12.5).color(theme::DANGER);
        let tw = widgets::text_size(ui, &t).x.min(picture.width() - 80.0);
        let r = Rect::from_center_size(picture.center(), vec2(tw + 36.0, 40.0));
        p.rect_filled(r, theme::radius(20.0), theme::black(0.72));
        widgets::text_truncated(p, r.center(), Align2::CENTER_CENTER, &t, tw);
    }

    /// The view's own controls over the window's picture: what it is, Save this view and Select splats at the top left (up to `right`, where the
    /// window's own start), its recorded views at the bottom left (the window's own row there starts at `row_left`), how the far and the
    /// poorly seen show, and how to move until the person did.
    pub(crate) fn window_controls(&mut self, ui: &mut Ui, picture: Rect, right: f32, row_left: f32) {
        let ctx = ui.ctx().clone();
        let p = ui.painter().clone();
        let first = self.first();
        let sub = match &self.loaded {
            Some(_) if first => sharpening_line(self.run, self.unfinished),
            Some(l) => match l.edits.as_ref().map(|e| e.hidden() + e.deleted()).filter(|n| *n > 0) {
                Some(removed) => tr!("{kept} of {count} splats", kept = format::integer((l.splats - removed) as f64), count = format::integer(l.splats as f64)),
                None => tr!("{count} splats", count = format::integer(l.splats as f64)),
            },
            None if self.error.is_some() => tr("3D view").into(),
            None => tr("Loading the splats…").into(),
        };
        let title_t = Txt::new(tr("3D capture"), 13.0).weight(weight::SEMIBOLD);
        let sub_t = Txt::new(sub, 11.0).color(if first && !self.unfinished { theme::accent() } else { theme::fg_3() });
        let actions = match &self.loaded {
            None => [false; 4],
            Some(_) if first => [false; 4],
            Some(l) => [true, false, l.edits.is_some(), false],
        };
        let kept = actions.iter().filter(|a| **a).count() as f32 * 50.0 + 10.0;
        let title_w = (widgets::text_size(ui, &title_t).x.max(widgets::text_size(ui, &sub_t).x) + 58.0).min((right - picture.left() - 16.0 - kept).max(120.0));
        let title_r = Rect::from_min_size(picture.min + vec2(16.0, 10.0), vec2(title_w, 44.0));
        p.rect_filled(title_r, theme::radius(22.0), theme::black(0.55));
        if self.loaded.is_none() && self.error.is_none() {
            feedback::spinner(&p, pos2(title_r.left() + 22.0, title_r.center().y), 6.5, 1.8, theme::accent());
        } else {
            widgets::icon(&p, pos2(title_r.left() + 22.0, title_r.center().y), icons::CUBE, 16.0, theme::accent());
        }
        widgets::text_truncated(&p, pos2(title_r.left() + 38.0, title_r.center().y - 7.0), Align2::LEFT_CENTER, &title_t, title_w - 54.0);
        widgets::text_truncated(&p, pos2(title_r.left() + 38.0, title_r.center().y + 9.0), Align2::LEFT_CENTER, &sub_t, title_w - 54.0);
        if self.loaded.is_none() {
            return;
        }
        if !first {
            self.save_view(ui, &p, picture, title_r, right, actions);
        }
        self.problem_chip(ui, &p, picture, title_r);

        // Its recorded views, and what shows of the splats, at the bottom left: on the window's own row where both fit, else over it.
        let Some(l) = self.loaded.as_ref() else { return };
        let (views, far, seen) = (l.views.len(), l.far, l.seen);
        let steps = views > 1;
        let steps_w = if steps { 2.0 * STEP_W + STEP_LABEL_W + 8.0 } else { 0.0 };
        let left_w = steps_w + 36.0 + if seen { 8.0 + 36.0 } else { 0.0 };
        let shares_row = picture.left() + 16.0 + left_w + 12.0 <= row_left;
        let bottom = picture.bottom() - 16.0 - if shares_row { 0.0 } else { 42.0 };
        let mut x = picture.left() + 16.0;
        if steps {
            let r = Rect::from_min_size(pos2(x, bottom - 36.0), vec2(2.0 * STEP_W + STEP_LABEL_W, 36.0));
            p.rect_filled(r, theme::radius(18.0), theme::black(0.55));
            let label = Txt::new(tr!("View {n} of {total}", n = self.view + 1, total = views), 12.0).color(theme::fg_2());
            widgets::text_truncated(&p, r.center(), Align2::CENTER_CENTER, &label, STEP_LABEL_W);
            let prev = Rect::from_min_size(r.min, vec2(STEP_W, 36.0));
            let next = Rect::from_min_size(pos2(r.right() - STEP_W, r.top()), vec2(STEP_W, 36.0));
            let mut step = None;
            if IconButton::new(icons::CARET_LEFT, mark("The view before")).size(36.0, 14.0).id_salt("inside-view-before").show_at(ui, prev).clicked() {
                step = Some(-1);
            }
            if IconButton::new(icons::CARET_RIGHT, mark("The next view")).size(36.0, 14.0).id_salt("inside-view-next").show_at(ui, next).clicked() {
                step = Some(1);
            }
            if let Some(step) = step {
                self.step_view(step);
            }
            x = r.right() + 8.0;
        }
        let at = |x: f32| Rect::from_min_size(pos2(x, bottom - 36.0), vec2(36.0, 36.0));
        if IconButton::new(icons::ARROW_COUNTER_CLOCKWISE, mark("Recorded view")).size(36.0, 15.0).backdrop(theme::black(0.55)).id_salt("inside-recorded").show_at(ui, at(x)).clicked() {
            self.to_recorded();
        }
        x += 44.0;
        if seen {
            let on = self.inside.display;
            let back = orbiters_ui::retro::chosen(if on { theme::alpha(theme::accent(), 0.35) } else { theme::black(0.55) }, f32::from(on));
            if IconButton::new(icons::EYE, mark("What is far away or poorly seen")).size(36.0, 16.0).backdrop(back).id_salt("inside-display").show_at(ui, at(x)).clicked() {
                self.inside.display = !on;
            }
        }
        let above = bottom - 36.0;
        if seen && self.inside.display {
            // The same two controls as over the whole window, above the rows.
            self.controls(ui, &p, picture, Rect::from_min_max(pos2(picture.right(), above), picture.max), far);
        } else {
            // How to move, until the person moved.
            let k = anim::toggle(&ctx, Id::unique(("inside-hint", self.inside.serial)), !self.inside.touched, Spring::SOFT).clamp(0.0, 1.0);
            if k > 0.01 {
                let t = Txt::new(move_hint(), 11.5).color(theme::fg_2());
                let tw = widgets::text_size(ui, &t).x;
                if tw + 28.0 + 32.0 <= picture.width() {
                    let mut p = p.clone();
                    p.multiply_opacity(k);
                    let r = Rect::from_center_size(pos2(picture.center().x, above.min(picture.bottom() - 58.0) - 10.0 - 15.0), vec2(tw + 28.0, 30.0));
                    p.rect_filled(r, theme::radius(15.0), theme::black(0.55));
                    widgets::text(&p, r.center(), Align2::CENTER_CENTER, &t);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A closing view goes the shorter way round, starts where it was and is where its card's is before the window lands.
    #[test]
    fn a_closing_view_comes_back_to_its_card() {
        let o = |yaw: f32, distance: f32| Orbit { pivot: [0.0; 3], yaw, pitch: 0.1, distance, fov_y: 1.0 };
        let (a, b) = (o(3.0, 1.0), o(-3.0, 4.0));
        assert_eq!(between(a, b, 0.0), a);
        let half = between(a, b, 0.5);
        assert!((half.yaw - std::f32::consts::PI).abs() < 1e-3 && (half.distance - 2.0).abs() < 1e-3, "{half:?}");
        assert!((between(a, b, 1.0).forward()[0] - b.forward()[0]).abs() < 1e-4);
        assert_eq!((handed(1.0, 1.0), handed(1.0, HANDED), handed(1.0, 0.0)), (0.0, 1.0, 1.0));
        assert_eq!(handed(HANDED + 0.05, 0.2), 1.0, "closed as it opens");
    }

    /// Opened again while it closes on the integrated GPU's late frames, however far it was and whenever the first new one comes: the old frame
    /// only goes, the new one takes its place while next to nothing of it shows, and then comes in with no step.
    #[test]
    fn a_view_opened_again_waits_for_its_own_frame() {
        for (from, late) in [(0.1f32, 9), (0.4, 7), (0.7, 6), (0.95, 3), (1.0, 40)] {
            let (mut gone, mut back) = (from, false);
            for i in 0..80 {
                let was = gone;
                (gone, back) = coming_back(gone, back, i >= late, 1.0 / 60.0);
                assert!((gone - was).abs() < 0.21, "from {from}, frame {i}: {was} to {gone}");
                assert!(i >= late || gone >= was, "the old frame came back: from {from}, frame {i}");
                assert!(i != late || was > 0.97, "from {from}: {was} as the new frame came");
            }
            assert_eq!((gone, back), (0.0, true), "from {from}");
        }
    }

    /// From far away in the window, over the frames its window takes to close at 60 a second: the view never turns by more of its way than the
    /// window moves of its own, and is its card's, lens and tilt too, from before the splats fade over the card to the end.
    #[test]
    fn a_view_far_away_closes_with_its_window_into_its_card_s() {
        use orbiters_ui::{anim::Spring, morph};
        let ctx = egui::Context::default();
        let far = (Orbit { pivot: [4.0, 1.0, -2.0], yaw: 2.6, pitch: 0.7, distance: 9.0, fov_y: 1.2 }, [0.0, 1.0, 0.0], 1.0);
        let card = (Orbit { pivot: [0.0, 1.0, 1.0], yaw: -0.2, pitch: -0.1, distance: 1.5, fov_y: 0.6 }, normalize([0.2, 1.0, 0.0]));
        let angle = |a: Orbit, b: Orbit| a.forward().iter().zip(b.forward()).map(|(a, b)| a * b).sum::<f32>().clamp(-1.0, 1.0).acos();
        let whole = angle(far.0, card.0);
        let (mut last, mut way, mut turning, mut landed) = (far.0, 1.0, 0, false);
        for i in 0..240 {
            let mut t = 0.0;
            let input = egui::RawInput { time: Some(f64::from(i) / 60.0), ..Default::default() };
            ctx.run_ui(input, |ui| t = morph::travel(ui.ctx(), Id::unique("closing"), i < 120, Spring::EXPAND).t).textures_delta.clear();
            if i < 120 {
                // Opening, and at rest.
                continue;
            }
            let (now, up) = homeward(far, card, t);
            let (step, moved) = (angle(last, now), (way - t).max(0.0) / (1.0 - HANDED));
            assert!(step <= whole * moved * 1.6 + 1e-3 && step < 0.4 * whole, "frame {i}: {step} of {whole} while the window moved {moved}");
            turning += usize::from(step > 1e-3);
            if t <= HANDED {
                landed = true;
                assert!(angle(now, card.0) < 1e-3 && (now.distance - card.0.distance).abs() < 1e-3 && (now.fov_y - card.0.fov_y).abs() < 1e-4, "{now:?}");
                assert!((0..3).all(|k| (now.pivot[k] - card.0.pivot[k]).abs() < 1e-3 && (up[k] - card.1[k]).abs() < 1e-3), "{now:?} {up:?}");
            }
            (last, way) = (now, t);
        }
        assert!(landed && turning >= 4, "{turning} frames of turning");
    }

    /// What a frame of shape `frame` covered by a texture of shape `texture` drawn at `fov` shows of the world: half its height, half its width.
    fn shown(fov: f32, frame: f32, texture: f32) -> (f32, f32) {
        let h = (0.5 * fov).tan();
        // Covering: cut at the top and the bottom in a wider frame, else at the sides.
        if frame > texture { (h * texture / frame, h * texture) } else { (h, h * frame) }
    }

    /// The splats take the picture's place without a jump, and keep the framing while the window's picture changes its shape: whatever the
    /// frame's and the texture's, the frame shows what the picture covering it would.
    #[test]
    fn the_splats_frame_what_the_picture_covering_the_frame_shows() {
        let (fov, picture) = (50f32.to_radians(), 1.85);
        for frame in [0.8f32, 1.2, 1.6, 1.85, 2.4, 3.1] {
            let want = shown(fov, frame, picture);
            for texture in [0.7f32, 1.3, 1.85, 2.2, 3.4] {
                let got = shown(framing(fov, picture, frame, texture), frame, texture);
                assert!((got.0 - want.0).abs() < 1e-4 && (got.1 - want.1).abs() < 1e-4, "{frame} {texture}: {got:?} {want:?}");
            }
        }
    }

    /// The picture's tilt goes slowly, from its own to upright, and is gone at the end.
    #[test]
    fn a_tilted_picture_is_put_upright() {
        let up = normalize([0.3, 0.95, 0.0]);
        assert!((upright(up, 0.0)[0] - up[0]).abs() < 1e-5);
        assert!((upright(up, 1.0)[1] - 1.0).abs() < 1e-5);
        let mut last = up[0];
        for i in 1..=10 {
            let x = upright(up, i as f32 / 10.0)[0];
            assert!(x <= last + 1e-6 && last - x < 0.1, "{x} {last}");
            last = x;
        }
    }

    #[test]
    fn a_frame_lands_on_the_screen_s_pixels() {
        let r = on_pixels(Rect::from_min_max(pos2(10.3, 20.7), pos2(511.2, 300.1)), 1.5);
        for v in [r.left(), r.top(), r.right(), r.bottom()] {
            assert!((v * 1.5 - (v * 1.5).round()).abs() < 1e-3, "{v}");
        }
    }
}
