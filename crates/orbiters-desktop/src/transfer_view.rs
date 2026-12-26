//! How far a download, a fetch from another computer or an upload is, said the same way everywhere:
//! "Downloading · 34% · 21 of 62 MB · about 20 s left". What may be said comes from the core's meter
//! ([`orbiters_core::transfer`]); here are its words, in each language's numbers and as long as there is room for, and the
//! one strip the window's pages draw it with. The menus draw the same words their own way.

use egui::{pos2, vec2, Align2, Id, Rect, Sense, Ui};
use orbiters_core::locks::*;
use orbiters_core::transfer::{Counter, Left, Meter, Motion, Reading, EVERY};
use orbiters_i18n::{tr, tr_ctx};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, Size, Variant};
use orbiters_ui::{anim, format, icons};
use std::sync::{Arc, Mutex};

/// What goes on: the word it is said with, and what follows once every byte is here. Both in the language now.
#[derive(Clone, Copy, Debug)]
pub struct Doing<'a> {
    pub now: &'a str,
    pub then: &'a str,
}

/// The reading of the transfer `id` with `done` bytes of `total` (0: not known) this frame. The next change that comes by
/// itself (it appears, it stands still) asks for its own frame; nothing else does.
pub fn follow(ctx: &egui::Context, id: Id, done: u64, total: u64) -> Reading {
    let meter = ctx.data_mut(|d| d.get_temp_mut_or_default::<Arc<Mutex<Meter>>>(id).clone());
    let now = ctx.input(|i| i.time);
    let mut meter = meter.locked();
    let reading = meter.look(now, done, total);
    if let Some(wait) = meter.next(now) {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait));
    }
    reading
}

/// What the thread that moves the bytes tells: written down at once, the window woken for it at most four times a second.
pub fn counting(ctx: &egui::Context, counter: Arc<Counter>) -> impl FnMut(u64, Option<u64>) + Send + 'static {
    let (ctx, mut woke) = (ctx.clone(), None::<std::time::Instant>);
    move |done, total| {
        counter.set(done, total);
        if total == Some(done) || woke.is_none_or(|t| t.elapsed().as_secs_f64() >= EVERY) {
            woke = Some(std::time::Instant::now());
            ctx.request_repaint();
        }
    }
}

/// A download only one surface waits for: it stops when that surface goes.
#[derive(Default)]
pub struct Arriving(pub Arc<Counter>);

impl Drop for Arriving {
    fn drop(&mut self) {
        self.0.stop();
    }
}

/// [`follow`] for what overlays and threads hold themselves.
#[derive(Clone, Debug)]
pub struct Followed {
    meter: Arc<Mutex<Meter>>,
    began: std::time::Instant,
}

impl Default for Followed {
    fn default() -> Self {
        Self { meter: Arc::default(), began: std::time::Instant::now() }
    }
}

impl Followed {
    pub fn look(&self, done: u64, total: u64) -> Reading {
        self.meter.locked().look(self.began.elapsed().as_secs_f64(), done, total)
    }
}

/// "34%", as the language writes it. None while the size is not known.
pub fn percent(r: &Reading) -> Option<String> {
    r.percent().map(format::whole_percent)
}

/// On a button: the share alone, or how much has come; `before` until there is something to say.
pub fn short(r: &Reading, before: &str) -> String {
    match percent(r) {
        Some(p) => p,
        None if r.done > 0 => format::bytes(r.done as f64),
        None => before.to_string(),
    }
}

/// "about 20 s left".
pub fn left(l: Left) -> String {
    match l {
        Left::Moments => tr("less than 5 s left").to_string(),
        Left::Seconds(n) => orbiters_i18n::tr!("about {seconds} s left", seconds = n),
        Left::Minutes(n) => orbiters_i18n::tr!("about {minutes} min left", minutes = n),
        Left::Hours(n) => orbiters_i18n::tr!("about {hours} h left", hours = n),
    }
}

/// "21 of 62 MB".
fn amount(r: &Reading) -> Option<String> {
    let (done, total) = format::bytes_of(r.done as f64, r.total? as f64);
    Some(fill_of(&done, &total))
}

fn fill_of(done: &str, total: &str) -> String {
    orbiters_i18n::fill(tr_ctx("size", "{done} of {total}"), &[("done", &done), ("total", &total)])
}

/// What may be said of it, the longest first: a surface takes the first that has room. The share and the time stay the
/// longest; the sizes go first, then the word (the bar beside it says as much).
pub fn lines(r: &Reading, doing: Doing) -> Vec<String> {
    let join = |parts: &[Option<String>]| parts.iter().flatten().cloned().collect::<Vec<_>>().join(" · ");
    let some = |s: &str| Some(s.to_string());
    let mut out = match r.motion {
        Motion::Whole => vec![doing.then.to_string()],
        Motion::Waiting => {
            let waits = some(tr("Waiting for the network…"));
            let came = amount(r).or_else(|| (r.done > 0).then(|| format::bytes(r.done as f64)));
            vec![join(&[waits.clone(), percent(r), came]), join(&[waits.clone(), percent(r)]), join(&[waits])]
        }
        Motion::Moving if r.total.is_none() && r.done == 0 => vec![format!("{}…", doing.now)],
        Motion::Moving if r.total.is_none() => {
            let came = format::bytes(r.done as f64);
            vec![join(&[some(doing.now), Some(orbiters_i18n::tr!("{size} so far", size = came))]), join(&[some(doing.now), Some(came.clone())]), came]
        }
        Motion::Moving => {
            let (share, time) = (percent(r), r.left.map(left));
            vec![join(&[some(doing.now), share.clone(), amount(r), time.clone()]), join(&[some(doing.now), share.clone(), time.clone()]), join(&[share, time])]
        }
    };
    out.dedup();
    out
}

/// The longest of [`lines`] within `room` by `width`; the shortest when none is.
pub fn fitting(r: &Reading, doing: Doing, room: f32, mut width: impl FnMut(&str) -> f32) -> String {
    let mut lines = lines(r, doing);
    let at = lines.iter().position(|l| width(l) <= room).unwrap_or(lines.len() - 1);
    lines.swap_remove(at)
}

/// A bar in `track`: filled to the share, a light running along it while no share is known, still and quiet while the line
/// stands. The share is set, not sprung: it moves four times a second at most, and nothing is drawn between.
pub fn bar(p: &egui::Painter, track: Rect, r: &Reading) {
    let round = theme::radius(track.height() * 0.5);
    let (tone, waits) = if r.motion == Motion::Waiting { (theme::fg_3(), true) } else { (theme::accent(), false) };
    p.rect_filled(track, round, theme::alpha(tone, 0.18));
    match r.part().filter(|_| r.motion != Motion::Whole) {
        Some(part) if part > 0.0 => {
            let w = (track.width() * part).max(track.height());
            p.rect_filled(Rect::from_min_size(track.min, vec2(w, track.height())), round, tone);
        }
        Some(_) => {}
        None if waits => {}
        None => {
            let k = ((anim::working(p.ctx()) * 0.8) % 1.0) as f32;
            let w = track.width() * 0.3;
            let run = Rect::from_min_size(pos2(track.left() - w + k * (track.width() + w), track.top()), vec2(w, track.height()));
            p.with_clip_rect(track.intersect(p.clip_rect())).rect_filled(run, round, tone);
        }
    }
}

/// The strip's height.
pub const STRIP_H: f32 = 44.0;

/// The width Cancel takes at the end of a strip `w` wide: its word, or where that leaves the line too little, a cross.
fn cancel_width(ui: &Ui, w: f32) -> f32 {
    if w < 420.0 {
        32.0
    } else {
        cancel_button().desired_width(ui)
    }
}

fn cancel_button() -> Button<'static> {
    Button::new(tr("Cancel")).variant(Variant::Ghost).size(Size::Sm).id_salt("transfer-cancel")
}

/// The line and its bar across the width of `ui`, with Cancel when it can be. True when Cancel was pressed.
pub fn strip(ui: &mut Ui, r: &Reading, doing: Doing, cancel: bool) -> bool {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, STRIP_H), Sense::hover());
    let p = ui.painter().clone();
    widgets::frame(&p, rect, 14.0, theme::alpha(theme::accent(), 0.07));
    // Once every byte is here there is nothing left to stop.
    let cancel = cancel && r.motion != Motion::Whole;
    let right = if cancel { rect.right() - 8.0 - cancel_width(ui, w) } else { rect.right() - 16.0 };
    let left = rect.left() + 16.0;
    let room = right - if cancel { 12.0 } else { 0.0 } - left;
    let txt = |s: &str| Txt::new(s, 12.5).weight(weight::MEDIUM);
    let line = fitting(r, doing, room, |s| widgets::text_size(ui, &txt(s)).x);
    widgets::text_truncated(&p, pos2(left, rect.top() + 17.0), Align2::LEFT_CENTER, &txt(&line), room);
    bar(&p, Rect::from_min_size(pos2(left, rect.bottom() - 14.0), vec2(room, 4.0)), r);
    if !cancel {
        return false;
    }
    let at = Rect::from_min_max(pos2(right, rect.center().y - 16.0), pos2(rect.right() - 8.0, rect.center().y + 16.0));
    let pressed = if w < 420.0 { widgets::IconButton::new(icons::X, tr("Cancel")).size(32.0, 14.0).show_at(ui, at) } else { cancel_button().show_at(ui, at) };
    widgets::activated(&pressed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_i18n::{in_language, Language};

    fn reading(done: u64, total: Option<u64>, left: Option<Left>, motion: Motion) -> Reading {
        Reading { done, total, left, motion, shows: true }
    }

    fn said(r: &Reading) -> String {
        lines(r, Doing { now: tr("Downloading"), then: tr("Opening…") }).remove(0)
    }

    #[test]
    fn the_line_says_where_it_is_and_how_long() {
        let r = reading(21_300_000, Some(62_000_000), Some(Left::Seconds(20)), Motion::Moving);
        let in_ = |l| in_language(l, || said(&r));
        assert_eq!(in_(Language::En), "Downloading · 34% · 21 of 62 MB · about 20 s left");
        assert_eq!(in_(Language::Fr), "Téléchargement · 34\u{a0}% · 21 sur 62\u{a0}Mo · environ 20\u{a0}s restantes");
        assert_eq!(in_(Language::De), "Wird geladen · 34\u{a0}% · 21 von 62 MB · noch etwa 20 s");
        assert_eq!(in_(Language::Ru), "Скачиваем · 34\u{a0}% · 21 из 62\u{a0}МБ · осталось около 20\u{a0}с");
        in_language(Language::En, || {
            assert_eq!(said(&reading(1_260_000, Some(3_000_000), Some(Left::Moments), Motion::Moving)), "Downloading · 42% · 1.3 of 3.0 MB · less than 5 s left");
            assert_eq!(said(&reading(900_000_000, Some(3_400_000_000), Some(Left::Minutes(2)), Motion::Moving)), "Downloading · 26% · 0.9 of 3.4 GB · about 2 min left");
            assert_eq!(said(&reading(21_300_000, None, None, Motion::Moving)), "Downloading · 21 MB so far");
            assert_eq!(said(&reading(0, None, None, Motion::Moving)), "Downloading…");
            assert_eq!(said(&reading(21_300_000, Some(62_000_000), None, Motion::Waiting)), "Waiting for the network… · 34% · 21 of 62 MB");
            assert_eq!(said(&reading(62_000_000, Some(62_000_000), None, Motion::Whole)), "Opening…");
            assert_eq!(short(&r, "View in 3D"), "34%");
            assert_eq!(short(&reading(0, None, None, Motion::Moving), "View in 3D"), "View in 3D");
        });
        in_language(Language::Fr, || assert!(said(&reading(1_260_000, Some(3_000_000), None, Motion::Moving)).contains("1,3 sur 3,0\u{a0}Mo")));
    }

    /// The share, the time and that the line stands have room in every language at the narrowest the strip gets (the
    /// details beside a picture, with Cancel), in the font it is drawn with.
    #[test]
    fn every_language_has_room_at_the_narrow_width() {
        let ctx = egui::Context::default();
        orbiters_ui::fonts::install(&ctx);
        for language in Language::ALL {
            in_language(language, || {
                let states = [
                    reading(1_234_000_000, Some(3_400_000_000), Some(Left::Minutes(45)), Motion::Moving),
                    reading(21_300_000, Some(62_000_000), Some(Left::Moments), Motion::Moving),
                    reading(21_300_000, Some(62_000_000), Some(Left::Hours(12)), Motion::Moving),
                    reading(21_300_000, Some(62_000_000), None, Motion::Waiting),
                    reading(21_300_000, None, None, Motion::Moving),
                    reading(62_000_000, Some(62_000_000), None, Motion::Whole),
                ];
                for r in states {
                    let mut out = ctx.run_ui(Default::default(), |ui| {
                        for w in [orbiters_ui::viewer::SIDE_W - 48.0, 620.0] {
                            let cancel = cancel_width(ui, w);
                            let room = w - 16.0 - 8.0 - cancel - 12.0;
                            let width = |s: &str| widgets::text_size(ui, &Txt::new(s, 12.5).weight(weight::MEDIUM)).x;
                            let doing = Doing { now: tr("Downloading"), then: tr("Opening…") };
                            let line = fitting(&r, doing, room, width);
                            assert!(width(&line) <= room, "{language:?} at {w}: {line:?} is cut");
                            if let (Some(l), Motion::Moving) = (r.left, r.motion) {
                                assert!(line.contains(&left(l)) && line.contains(&percent(&r).unwrap()), "{language:?}: {line:?}");
                            }
                            if w > 600.0 {
                                assert_eq!(line, lines(&r, doing)[0], "{language:?}: all of it has room in a wide window");
                            }
                        }
                    });
                    out.textures_delta.clear();
                }
            });
        }
    }

    /// Frames come for what changes alone: none are asked for once a line stands, and no more than its next change before.
    #[test]
    fn a_line_that_stands_asks_for_no_frame() {
        let ctx = egui::Context::default();
        let frame = |time: f64| {
            let mut out = ctx.run_ui(egui::RawInput { time: Some(time), ..Default::default() }, |ui| {
                let r = follow(ui.ctx(), Id::unique("a-transfer"), 21_000_000, 62_000_000);
                if r.shows {
                    strip(ui, &r, Doing { now: "Downloading", then: "Opening…" }, false);
                }
            });
            out.textures_delta.clear();
            out.viewport_output[&egui::ViewportId::ROOT].repaint_delay.as_secs_f64()
        };
        // (egui asks for a few of its own first.)
        for t in [0.0, 0.01, 0.02, 0.03, 0.04] {
            frame(t);
        }
        let first = frame(0.05);
        assert!((0.3..0.6).contains(&first), "it is looked at when it would show: {first}");
        for t in [0.6, 0.7, 0.8] {
            frame(t);
        }
        assert!(frame(0.9) > 1.5, "then when it would stand");
        for t in [3.1, 3.2, 3.3] {
            frame(t);
        }
        assert!(frame(3.4) > 1e6, "standing, nothing moves");
    }
}
