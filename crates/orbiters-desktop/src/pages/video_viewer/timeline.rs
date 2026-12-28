//! The timeline of Trim & crop: over a ruler, the video's own frames in a strip, what is kept of it in a frame of the accent with a wide grip
//! at each end, outside what they keep so that they never cover its first and last frame. A grip is dragged, or moved by the keyboard once it
//! has the focus (an arrow a frame, with Shift a second, Home and End as far as it goes); what is kept slides as one when dragged by its
//! middle; a press anywhere shows that moment. The frames are read on a thread of their own, a few small ones, only while Trim & crop is open.

use super::format_precise_time;
use egui::{pos2, vec2, Align2, Color32, ColorImage, CursorIcon, EventFilter, Id, Key, Pos2, Rect, Response, Sense, Shape, Stroke, TextureHandle, TextureOptions, Ui};
use orbiters_i18n::tr;
use orbiters_ui::{
    anim::{self, Spring},
    feedback, icons, paint,
    theme::{self, weight, Txt},
    widgets,
};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Its whole height, and its parts': the times, the ruler, the strip.
pub const HEIGHT: f32 = HEAD + RULER + STRIP + 4.0;
const HEAD: f32 = 24.0;
const RULER: f32 = 20.0;
const STRIP: f32 = 48.0;
/// How wide a grip is; the strip leaves that much at each side.
const GRIP: f32 = 14.0;
/// How far past a grip a press still takes it.
const SLACK: f32 = 5.0;
/// The shortest that is kept.
pub const SHORTEST: f64 = 0.04;

/// What is kept of the video, where it is, how long it is (seconds), and how long a frame of it lasts.
#[derive(Clone, Copy, Debug)]
pub struct Times {
    pub start: f64,
    pub end: f64,
    pub now: f64,
    pub length: f64,
    pub frame: f64,
}

impl Times {
    fn shortest(&self) -> f64 {
        SHORTEST.min(self.length * 0.5)
    }

    fn whole(&self) -> bool {
        self.start <= 0.001 && self.end >= self.length - 0.001
    }

    fn start_at(&self, t: f64) -> f64 {
        t.clamp(0.0, (self.end - self.shortest()).max(0.0))
    }

    fn end_at(&self, t: f64) -> f64 {
        t.clamp((self.start + self.shortest()).min(self.length), self.length)
    }
}

/// What was done on it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Start(f64),
    End(f64),
    /// What is kept moved as one: where it starts now.
    Slide(f64),
    Seek(f64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Held {
    Start,
    End,
    Middle,
    Playhead,
}

#[derive(Default)]
pub struct Timeline {
    /// What is dragged, and how far from its own place it was taken (seconds).
    held: Option<(Held, f64)>,
    strip: Strip,
}

/// The frames of the strip.
#[derive(Default)]
struct Strip {
    cells: Vec<Option<TextureHandle>>,
    reading: Option<Reading>,
    asked: bool,
}

struct Reading {
    frames: Receiver<(usize, ColorImage)>,
    stop: Arc<AtomicBool>,
}

impl Drop for Reading {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

/// The strip's thread, told to stop: the video's file is free of it once [`StripLetGo::wait`] returns.
pub struct StripLetGo(Reading);

impl StripLetGo {
    pub fn wait(self, most: Duration) {
        let until = Instant::now() + most;
        // (Its thread holds the other end until it is done with the file.)
        while !matches!(self.0.frames.recv_timeout(until.saturating_duration_since(Instant::now())), Err(RecvTimeoutError::Disconnected | RecvTimeoutError::Timeout)) {}
    }
}

impl Timeline {
    /// Lets go of the video's file. The frames read so far stay; the others are read again when it shows next.
    pub fn let_go(&mut self) -> Option<StripLetGo> {
        let reading = self.strip.reading.take()?;
        self.strip.asked = false;
        reading.stop.store(true, Ordering::Release);
        Some(StripLetGo(reading))
    }

    /// Draws it in `rect` ([`HEIGHT`] high). `path`: the video whose frames it shows (none: `still`, a picture of it, in each cell).
    pub fn show(&mut self, ui: &mut Ui, rect: Rect, times: &Times, shape: f32, path: Option<&PathBuf>, still: Option<&TextureHandle>) -> Option<Act> {
        let ctx = ui.ctx().clone();
        let strip = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 2.0 - STRIP), pos2(rect.right(), rect.bottom() - 2.0));
        let inner = strip.shrink2(vec2(GRIP, 0.0));
        let x = |t: f64| inner.left() + inner.width() * (t / times.length).clamp(0.0, 1.0) as f32;
        let at = |x: f32| ((x - inner.left()) / inner.width().max(1.0)) as f64 * times.length;
        self.strip.follow(&ctx, inner, shape, times.length, path);

        let act = self.handle(ui, rect, strip, times, x, at);
        // Drawn where it is now, not where it was before this frame's drag.
        let mut now = *times;
        match act {
            Some(Act::Start(t)) => (now.start, now.now) = (t, t),
            Some(Act::End(t)) => (now.end, now.now) = (t, t),
            Some(Act::Slide(t)) => (now.start, now.end, now.now) = (t, t + times.end - times.start, t),
            Some(Act::Seek(t)) => now.now = t,
            None => {}
        }
        self.paint(ui, rect, strip, inner, &now, x, still);
        act
    }

    fn handle(&mut self, ui: &mut Ui, rect: Rect, strip: Rect, times: &Times, x: impl Fn(f64) -> f32, at: impl Fn(f32) -> f64) -> Option<Act> {
        let (sx, ex) = (x(times.start), x(times.end));
        // The ruler and the strip as one, the grips over them.
        let line = Rect::from_min_max(pos2(rect.left(), rect.top() + HEAD), strip.max);
        let all = ui.interact(line, Id::unique("video-viewer-scrubber"), Sense::click_and_drag());
        let mut act = None;
        for (held, name, hit) in [
            (Held::Start, "video-trim-start-handle", Rect::from_min_max(pos2(sx - GRIP - SLACK, strip.top() - 4.0), pos2(sx + SLACK.min((ex - sx) * 0.3), strip.bottom() + 4.0))),
            (Held::End, "video-trim-end-handle", Rect::from_min_max(pos2(ex - SLACK.min((ex - sx) * 0.3), strip.top() - 4.0), pos2(ex + GRIP + SLACK, strip.bottom() + 4.0))),
        ] {
            let resp = ui.interact(hit, Id::unique(name), Sense::click_and_drag()).on_hover_cursor(CursorIcon::ResizeHorizontal);
            let (own, name) = if held == Held::Start { (times.start, tr("Set start")) } else { (times.end, tr("Set end")) };
            resp.widget_info(|| egui::WidgetInfo::slider(true, own, name));
            if let Some(p) = resp.interact_pointer_pos().filter(|_| resp.is_pointer_button_down_on()) {
                let from = *self.held.get_or_insert((held, at(ui.input(|i| i.pointer.press_origin()).unwrap_or(p).x) - own));
                if from.0 == held && resp.dragged() {
                    let t = at(p.x) - from.1;
                    act = Some(if held == Held::Start { Act::Start(times.start_at(t)) } else { Act::End(times.end_at(t)) });
                }
            }
            if let Some(t) = by_key(ui, &resp, own, times) {
                act = Some(if held == Held::Start { Act::Start(times.start_at(t)) } else { Act::End(times.end_at(t)) });
            }
        }
        let px = x(times.now);
        let middle = |p: Pos2| p.y >= strip.top() && p.x > sx && p.x < ex && !times.whole() && (p.x - px).abs() > 6.0;
        if let Some(p) = all.interact_pointer_pos().filter(|_| all.is_pointer_button_down_on()) {
            let origin = ui.input(|i| i.pointer.press_origin()).unwrap_or(p);
            let (held, off) = *self.held.get_or_insert_with(|| if middle(origin) { (Held::Middle, at(origin.x) - times.start) } else { (Held::Playhead, 0.0) });
            act = match held {
                Held::Playhead => Some(Act::Seek(at(p.x).clamp(0.0, times.length))),
                // (A press that does not move shows that moment, below.)
                Held::Middle if ui.input(|i| i.pointer.is_decidedly_dragging()) => Some(Act::Slide((at(p.x) - off).clamp(0.0, (times.length - (times.end - times.start)).max(0.0)))),
                _ => act,
            };
        } else if all.clicked() {
            if let Some(p) = all.interact_pointer_pos() {
                act = Some(Act::Seek(at(p.x).clamp(0.0, times.length)));
            }
        }
        if ui.input(|i| !i.pointer.any_down()) {
            self.held = None;
        }
        let over = all.hover_pos().is_some_and(&middle);
        all.on_hover_cursor(match self.held {
            Some((Held::Middle, _)) => CursorIcon::Grabbing,
            None if over => CursorIcon::Grab,
            _ => CursorIcon::PointingHand,
        });
        act
    }

    #[allow(clippy::too_many_arguments)]
    fn paint(&self, ui: &Ui, rect: Rect, strip: Rect, inner: Rect, times: &Times, x: impl Fn(f64) -> f32, still: Option<&TextureHandle>) {
        let ctx = ui.ctx();
        let p = ui.painter();
        let accent = theme::accent();
        let holds = |h: Held| self.held.is_some_and(|(held, _)| held == h);
        let keyed = |name: &str| ctx.memory(|m| m.has_focus(Id::unique(name)));
        let lit = |name: &'static str, on: bool| anim::toggle(ctx, Id::unique(("video-trim-lit", name)), on, Spring::SNAPPY).clamp(0.0, 1.0);
        let start = lit("start", holds(Held::Start) || keyed("video-trim-start-handle"));
        let end = lit("end", holds(Held::End) || keyed("video-trim-end-handle"));
        let middle = lit("middle", holds(Held::Middle));

        // The times: what changes is written in the accent.
        let y = rect.top() + HEAD * 0.5 - 2.0;
        let word = |s: String, k: f32| Txt::new(s, 13.0).weight(weight::SEMIBOLD).color(theme::mix(theme::fg(), theme::accent(), k));
        let from = widgets::text(p, pos2(rect.left() + 1.0, y), Align2::LEFT_CENTER, &word(format_precise_time(times.start), start.max(middle)));
        widgets::icon(p, pos2(from.right() + 15.0, y), icons::ARROW_RIGHT, 13.0, theme::fg_4());
        widgets::text(p, pos2(from.right() + 30.0, y), Align2::LEFT_CENTER, &word(format_precise_time(times.end), end.max(middle)));
        let kept = widgets::text(p, pos2(rect.right() - 1.0, y), Align2::RIGHT_CENTER, &word(format_precise_time((times.end - times.start).max(0.0)), start.max(end)));
        widgets::icon(p, pos2(kept.left() - 14.0, y), icons::SCISSORS, 14.0, theme::fg_3());

        // The ruler.
        let ground = rect.top() + HEAD + RULER - 4.0;
        let (step, parts) = ticks(times.length, inner.width());
        let small = step / parts as f64;
        for i in 0..=(times.length / small + 1e-6) as usize {
            let t = i as f64 * small;
            let big = i % parts == 0;
            let tx = x(t);
            p.line_segment([pos2(tx, ground), pos2(tx, ground - if big { 5.0 } else { 3.0 })], Stroke::new(1.0, theme::white(if big { 0.34 } else { 0.16 })));
            if big {
                let t = Txt::new(tick(t, step), 10.5).color(theme::fg_4());
                let half = widgets::text_size(ui, &t).x * 0.5;
                widgets::text(p, pos2(tx.clamp(rect.left() + half, (rect.right() - half).max(rect.left() + half)), ground - 6.0), Align2::CENTER_BOTTOM, &t);
            }
        }

        // The strip: the frames, what is not kept greyed.
        let shape = paint::squircle_points(strip, theme::squircle(9.0));
        paint::fill_convex(p, &shape, |_| theme::mix(theme::control(), Color32::BLACK, 0.35));
        let count = self.strip.cells.len().max(1);
        let each = inner.width() / count as f32;
        for i in 0..count {
            let own = self.strip.cells.get(i).and_then(Option::as_ref);
            let shown = feedback::loaded(ctx, Id::unique(("video-trim-cell", i, count)), own.or(still).is_some());
            if let Some(tex) = own.or(still).filter(|_| shown > 0.0) {
                let cell = Rect::from_min_size(pos2(inner.left() + each * i as f32, inner.top()), vec2(each, inner.height()));
                p.image(tex.id(), cell, covering(cell, tex), Color32::WHITE.gamma_multiply(shown));
            }
        }
        let (sx, ex) = (x(times.start), x(times.end));
        let gone = theme::alpha(theme::mix(theme::surface_strong(), Color32::BLACK, 0.45), 0.74);
        for out in [Rect::from_min_max(strip.min, pos2(sx, strip.bottom())), Rect::from_min_max(pos2(ex, strip.top()), strip.max)] {
            within(p, out, &shape, gone);
        }
        if middle > 0.001 {
            p.rect_filled(Rect::from_min_max(pos2(sx, strip.top()), pos2(ex, strip.bottom())), 0.0, theme::alpha(accent, 0.22 * middle));
        }

        // The frame around what is kept, its grips outside it.
        let edge = |k: f32| theme::mix(accent, theme::accent_hover(), k);
        for y in [strip.top() - 1.0, strip.bottom() - 1.0] {
            p.rect_filled(Rect::from_min_max(pos2(sx - 0.5, y), pos2(ex + 0.5, y + 2.0)), 0.0, edge(middle));
        }
        for (k, left, corners) in [(start, true, [8.0, 0.0, 0.0, 8.0]), (end, false, [0.0, 8.0, 8.0, 0.0])] {
            let grip = Rect::from_min_max(pos2(if left { sx - GRIP } else { ex }, strip.top() - 1.0), pos2(if left { sx } else { ex + GRIP }, strip.bottom() + 1.0));
            feedback::fill_corners(p, grip, corners, edge(k));
            let line = Rect::from_center_size(grip.center(), vec2(2.5, 14.0 + 10.0 * k));
            p.rect_filled(line, theme::radius(1.25), theme::on_accent());
        }
        for (name, grip) in [("video-trim-start-handle", sx - GRIP * 0.5), ("video-trim-end-handle", ex + GRIP * 0.5)] {
            if keyed(name) {
                let around = Rect::from_center_size(pos2(grip, strip.center().y), vec2(GRIP + 6.0, STRIP + 8.0));
                p.rect_stroke(around, theme::radius(9.0), Stroke::new(1.5, theme::fg()), egui::StrokeKind::Inside);
            }
        }

        // The moment shown.
        let px = x(times.now);
        let line = Rect::from_center_size(pos2(px, strip.center().y), vec2(2.0, STRIP + 6.0));
        p.rect_filled(line.expand(1.0), theme::radius(2.0), theme::black(0.45));
        p.rect_filled(line, theme::radius(1.0), Color32::WHITE);
        p.circle_filled(pos2(px, line.top()), 4.5, theme::black(0.45));
        p.circle_filled(pos2(px, line.top()), 3.5, Color32::WHITE);
    }
}

/// Where the keys take a focused grip at `own`.
fn by_key(ui: &Ui, resp: &Response, own: f64, times: &Times) -> Option<f64> {
    if !resp.has_focus() {
        return None;
    }
    // (The arrows are its own while it has the focus: they do not walk on to the next control.)
    let filter = EventFilter { horizontal_arrows: true, ..Default::default() };
    ui.memory_mut(|m| m.set_focus_lock_filter(resp.id, filter));
    ui.input(|i| {
        let step = if i.modifiers.shift { 1.0 } else { times.frame };
        let by = i.num_presses(Key::ArrowRight) as f64 - i.num_presses(Key::ArrowLeft) as f64;
        if i.key_pressed(Key::Home) {
            Some(0.0)
        } else if i.key_pressed(Key::End) {
            Some(times.length)
        } else {
            (by != 0.0).then_some(own + by * step)
        }
    })
}

/// How far apart the ruler's times are written (seconds), and in how many parts its ticks divide that.
fn ticks(length: f64, width: f32) -> (f64, usize) {
    const STEPS: [(f64, usize); 15] =
        [(0.1, 2), (0.2, 4), (0.5, 5), (1.0, 5), (2.0, 4), (5.0, 5), (10.0, 5), (15.0, 3), (30.0, 6), (60.0, 6), (120.0, 4), (300.0, 5), (600.0, 5), (1800.0, 6), (3600.0, 6)];
    let each = |s: f64| s / length.max(0.001) * width as f64;
    STEPS.into_iter().find(|(s, _)| each(*s) >= 62.0).unwrap_or(((length / 4.0).ceil().max(3600.0), 4))
}

fn tick(t: f64, step: f64) -> String {
    if step >= 1.0 {
        return super::format_time(t);
    }
    let tenths = (t * 10.0).round() as u64;
    format!("{}:{:02}.{}", tenths / 600, tenths / 10 % 60, tenths % 10)
}

/// The convex `shape` in `color`, only where it is in `rect`: with the soft edge the picture under it has.
pub fn within(p: &egui::Painter, rect: Rect, shape: &[Pos2], color: Color32) {
    if rect.width() > 0.0 && rect.height() > 0.0 {
        // (Half of a soft edge is outside the shape.)
        let all = Rect::from_points(shape);
        let side = |at: f32, edge: f32, out: f32| if (at - edge).abs() < 0.01 { at + out } else { at };
        let seen = Rect::from_min_max(
            pos2(side(rect.left(), all.left(), -1.0), side(rect.top(), all.top(), -1.0)),
            pos2(side(rect.right(), all.right(), 1.0), side(rect.bottom(), all.bottom(), 1.0)),
        );
        p.with_clip_rect(seen.intersect(p.clip_rect())).add(Shape::convex_polygon(shape.to_vec(), color, Stroke::NONE));
    }
}

/// The part of `tex` that covers `cell` without stretching.
fn covering(cell: Rect, tex: &TextureHandle) -> Rect {
    let size = tex.size_vec2();
    let (c, t) = (cell.width() / cell.height().max(1.0), size.x / size.y.max(1.0));
    Rect::from_center_size(pos2(0.5, 0.5), if c > t { vec2(1.0, t / c) } else { vec2(c / t, 1.0) })
}

impl Strip {
    fn follow(&mut self, ctx: &egui::Context, inner: Rect, shape: f32, length: f64, path: Option<&PathBuf>) {
        if let Some(r) = &self.reading {
            loop {
                match r.frames.try_recv() {
                    Ok((i, image)) => {
                        if let Some(cell) = self.cells.get_mut(i) {
                            *cell = Some(ctx.load_texture(format!("video-trim-cell-{i}"), image, TextureOptions::LINEAR)); // i18n: not shown
                        }
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        self.reading = None;
                        break;
                    }
                }
            }
        }
        if self.cells.is_empty() {
            let wide = (inner.height() * shape.clamp(0.4, 2.4)).max(20.0);
            self.cells = vec![None; ((inner.width() / wide).round() as usize).clamp(5, 14)];
        }
        let Some(path) = path.filter(|_| !self.asked && length > 0.05 && self.cells.iter().any(Option::is_none)) else { return };
        self.asked = true;
        let (send, frames) = std::sync::mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        // (As many pixels as its cells show on a dense screen, no more.)
        let width = ((inner.height() * 2.0 * shape.max(0.3)) as u32).clamp(48, 320);
        let (path, count, stopped, ctx) = (path.clone(), self.cells.len(), stop.clone(), ctx.clone());
        orbiters_core::threads::start("video-strip", move || {
            // A video whose frames cannot be read has a plain strip: it trims as well.
            let _ = orbiters_video::frames_along(&path, count, width, |i, (w, h, rgba)| {
                let sent = rgba.len() == w as usize * h as usize * 4 && send.send((i, ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba))).is_ok();
                ctx.request_repaint();
                sent && !stopped.load(Ordering::Acquire)
            });
        });
        self.reading = Some(Reading { frames, stop });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, RawInput};

    const AT: Rect = Rect { min: Pos2 { x: 20.0, y: 20.0 }, max: Pos2 { x: 20.0 + 2.0 * GRIP + 600.0, y: 20.0 + HEIGHT } };

    struct Bench {
        ctx: egui::Context,
        line: Timeline,
        times: Times,
        clock: f64,
    }

    impl Bench {
        fn new(start: f64, end: f64) -> Self {
            let ctx = egui::Context::default();
            orbiters_ui::install(&ctx);
            let mut b = Self { ctx, line: Timeline::default(), times: Times { start, end, now: 0.0, length: 20.0, frame: 1.0 / 30.0 }, clock: 0.0 };
            b.pass(vec![]);
            b
        }

        fn pass(&mut self, events: Vec<Event>) {
            self.clock += 0.2;
            let input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900.0, 300.0))), time: Some(self.clock), events, ..Default::default() };
            let (line, times, mut act) = (&mut self.line, self.times, None);
            let mut out = self.ctx.run_ui(input, |ui| act = line.show(ui, AT, &times, 16.0 / 9.0, None, None));
            out.textures_delta.clear();
            match act {
                Some(Act::Start(t)) => self.times.start = t,
                Some(Act::End(t)) => self.times.end = t,
                Some(Act::Slide(t)) => (self.times.start, self.times.end) = (t, t + times.end - times.start),
                Some(Act::Seek(t)) => self.times.now = t,
                None => {}
            }
        }

        /// Pressed at one place, moved in two steps, let go. (30 points are a second.)
        fn drag(&mut self, from: Pos2, to: Pos2) {
            let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            self.pass(vec![Event::PointerMoved(from)]);
            self.pass(vec![button(from, true)]);
            self.pass(vec![Event::PointerMoved(from + (to - from) * 0.5)]);
            self.pass(vec![Event::PointerMoved(to)]);
            self.pass(vec![button(to, false)]);
            self.pass(vec![]);
        }

        fn key(&mut self, key: Key, modifiers: Modifiers) {
            self.pass(vec![Event::ModifiersChanged(modifiers), Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }]);
        }
    }

    fn x(t: f64) -> f32 {
        AT.left() + GRIP + 30.0 * t as f32
    }

    /// A grip taken anywhere on it moves by as much as the pointer does (never jumps to it), stops at the other one, and what is kept slides whole.
    #[test]
    fn grips_and_what_they_keep_move_as_far_as_the_pointer() {
        let near = |a: f64, b: f64| (a - b).abs() < 0.01;
        let y = AT.bottom() - 26.0;
        let mut b = Bench::new(5.0, 10.0);
        b.drag(pos2(x(5.0) - 11.0, y), pos2(x(5.0) - 11.0 + 60.0, y));
        assert!(near(b.times.start, 7.0) && near(b.times.end, 10.0), "{:?}", b.times);
        b.drag(pos2(x(10.0) + 9.0, y), pos2(x(2.0), y));
        assert!(near(b.times.end, 7.0 + SHORTEST) && near(b.times.start, 7.0), "{:?}", b.times);
        let mut b = Bench::new(5.0, 10.0);
        b.drag(pos2(x(8.0), y), pos2(x(11.0), y));
        assert!(near(b.times.start, 8.0) && near(b.times.end, 13.0), "{:?}", b.times);
        b.drag(pos2(x(9.0), y), pos2(x(40.0), y));
        assert!(near(b.times.start, 15.0) && near(b.times.end, 20.0), "kept whole at the end: {:?}", b.times);
        // A press alone, or a drag on the ruler, shows that moment and keeps what is kept.
        b.drag(pos2(x(16.0), y), pos2(x(16.0), y));
        assert!(near(b.times.now, 16.0) && near(b.times.start, 15.0), "{:?}", b.times);
        b.drag(pos2(x(16.0), AT.top() + HEAD + 6.0), pos2(x(3.0), AT.top() + HEAD + 6.0));
        assert!(near(b.times.now, 3.0) && near(b.times.start, 15.0), "{:?}", b.times);
    }

    #[test]
    fn a_focused_grip_moves_a_frame_by_the_arrows() {
        let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
        let mut b = Bench::new(5.0, 10.0);
        b.ctx.memory_mut(|m| m.request_focus(Id::unique("video-trim-start-handle")));
        b.pass(vec![]);
        b.pass(vec![]);
        b.key(Key::ArrowRight, Modifiers::NONE);
        b.key(Key::ArrowRight, Modifiers::NONE);
        assert!(near(b.times.start, 5.0 + 2.0 / 30.0), "{:?}", b.times);
        b.key(Key::ArrowLeft, Modifiers::SHIFT);
        assert!(near(b.times.start, 4.0 + 2.0 / 30.0), "{:?}", b.times);
        b.key(Key::Home, Modifiers::NONE);
        assert!(near(b.times.start, 0.0) && near(b.times.end, 10.0), "{:?}", b.times);
    }
}
