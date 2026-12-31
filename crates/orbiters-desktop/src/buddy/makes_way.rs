//! What is said where the avatar stood as it makes way for a computer under heavy load: what Home says where it stands for its picture
//! while VRChat runs, with the same switch to see it all the same. It stays for a few seconds, longer while the pointer is on it, and goes
//! by itself. A game under it loses neither the front nor the keyboard, and nothing is asked of the pointer: the window is told.

use super::popup::{display, Heard, Painter, Popup, AROUND};
use crate::backend::Ctl;
use crate::controller::buddy::makes_way;
use crate::pages::home::figure;
use crate::state::Snapshot;
use egui::{pos2, vec2, Align2, CursorIcon, Id, Rect, Sense, Ui, Vec2};
use orbiters_core::app_log::OrLog as _;
use orbiters_i18n::tr;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::RECT;

const PAD: Vec2 = vec2(18.0, 13.0);
/// The widest its sentence gets before it goes on under itself, and the switch with its words.
const MOST: f32 = 280.0;
const ROW: f32 = 28.0;
const GAP: f32 = 8.0;
const SWITCH: f32 = 48.0;
/// So long it is there, and so long after the pointer left it.
const STAYS: Duration = Duration::from_secs(8);
const LEFT_FOR: Duration = Duration::from_millis(2500);
/// Pressed, it shows what became of it, and goes.
const PRESSED_FOR: Duration = Duration::from_millis(900);
/// It comes and goes softly.
const FADES: f32 = 0.18;

/// The sentence and the switch in a panel at `at`: its size, and whether the switch was pressed.
fn show(ui: &mut Ui, at: egui::Pos2, words: &str, on: bool) -> (Vec2, bool) {
    let mut job = egui::text::LayoutJob::single_section(words.into(), Txt::new(words, 13.5).weight(weight::MEDIUM).format());
    job.wrap = egui::text::TextWrapping { max_width: MOST, max_rows: 3, ..Default::default() };
    job.halign = egui::Align::Center;
    let said = ui.painter().layout_job(job);
    let force = Txt::new(tr(figure::FORCE), 13.0).weight(weight::MEDIUM).color(theme::fg_2());
    let force_w = widgets::text_size(ui, &force).x.min(MOST - GAP - SWITCH);
    let row_w = force_w + GAP + SWITCH;
    let size = vec2(said.size().x.max(row_w), said.size().y + 7.0 + ROW) + 2.0 * PAD;
    let whole = Rect::from_min_size(at, size);
    widgets::panel(ui.painter(), whole, 18.0);
    let mid = whole.center().x;
    let under = whole.top() + PAD.y + said.size().y + 7.0;
    ui.painter().galley(pos2(mid, whole.top() + PAD.y), said, theme::fg());
    let row = Rect::from_min_size(pos2(mid - row_w * 0.5, under), vec2(row_w, ROW));
    widgets::text_truncated(ui.painter(), row.left_center(), Align2::LEFT_CENTER, &force, force_w);
    // (All of the row is its switch.)
    let line = ui.interact(row.expand2(vec2(8.0, 4.0)), Id::unique("buddy-force-row"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    let mut now = on;
    let mut switch = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(pos2(row.right() - SWITCH, row.top()), vec2(SWITCH, ROW))));
    (size, widgets::toggle(&mut switch, "buddy-force", &mut now) || line.clicked())
}

/// Where a panel this large goes: over the place `feet`, its middle there, all of it on the display.
fn placed(feet: [i32; 2], size: [i32; 2], area: RECT) -> [i32; 2] {
    let x = (feet[0] - size[0] / 2).min(area.right - size[0]).max(area.left);
    [x, (feet[1] - size[1]).min(area.bottom - size[1]).max(area.top)]
}

/// How it goes on: whether it is on its way out, and since when.
#[derive(Default)]
struct Course {
    pressed: Option<Instant>,
    over: Option<Instant>,
    goes: bool,
}

impl Course {
    /// `why`: the avatar still makes way, or does not any more for the person's own press.
    fn follow(&mut self, begun: Instant, now: Instant, over: bool, why: bool) -> bool {
        if over {
            self.over = Some(now);
        }
        let since = |t: Instant| now.saturating_duration_since(t);
        self.goes |= match self.pressed {
            Some(p) => since(p) >= PRESSED_FOR,
            None => !why || !over && since(begun) >= STAYS && self.over.is_none_or(|o| since(o) >= LEFT_FOR),
        };
        self.goes
    }
}

static OPEN: AtomicBool = AtomicBool::new(false);

/// Says it over the place where its feet were, unless it is said there already.
pub fn say(feet: [i32; 2], ctl: Ctl) {
    let due = |s: &Snapshot| makes_way(s) && !s.steamvr.running;
    if !due(&ctl.view()) || OPEN.swap(true, Ordering::AcqRel) {
        return;
    }
    super::aside("buddy-makes-way", move || {
        run(feet, &ctl, due).or_log("the avatar's word on the desktop ended"); // i18n: not shown (the log)
        OPEN.store(false, Ordering::Release);
    });
}

fn run(feet: [i32; 2], ctl: &Ctl, due: impl Fn(&Snapshot) -> bool) -> anyhow::Result<()> {
    let (area, scale) = display(feet);
    let snap = ctl.view();
    let mut painter = Painter::new(&snap.settings, scale);
    let words = tr(figure::resting(&snap));
    let at = pos2(AROUND, AROUND);
    // As large as its words need.
    let (size, _) = painter.frame(Heard::default(), |ui| show(ui, at, words, false)).said;
    let px = [size.x + 2.0 * AROUND, size.y + 2.0 * AROUND].map(|n| (n * scale).ceil() as i32);
    let around = (AROUND * scale) as i32;
    let corner = placed(feet, [px[0] - 2 * around, px[1] - 2 * around], area).map(|n| n - around);
    painter.resize(px);
    let mut popup = Popup::open(px, corner)?;
    let (begun, mut last, mut next) = (Instant::now(), Instant::now(), Instant::now());
    let (mut course, mut shown, mut was) = (Course::default(), 0.0f32, None);
    let panel = Rect::from_min_size(at * scale, size * scale);
    loop {
        popup.pump();
        let hover = Popup::hover();
        let heard = Heard { at: hover, ..Heard::take() };
        let snap = ctl.view();
        let now = Instant::now();
        let goes = course.follow(begun, now, hover.is_some_and(|q| panel.contains(q)), due(&snap)) || !snap.settings.home.on_desktop;
        course.goes |= goes;
        let to = if goes { 0.0 } else { 1.0 };
        let step = (now - last).as_secs_f32().min(0.05) / FADES;
        let moves = shown != to;
        shown = if to > shown { (shown + step).min(to) } else { (shown - step).max(to) };
        last = now;
        if goes && shown <= 0.0 {
            return Ok(());
        }
        let on = snap.settings.home.force_show || course.pressed.is_some();
        if moves || heard.any() || was != Some((on, hover)) || now >= next {
            was = Some((on, hover));
            let made = painter.frame(heard, |ui| show(ui, at, words, on).1);
            popup.show(painter.pixels(), made.hand, shown);
            next = Instant::now() + made.again.min(Duration::from_secs(60));
            if made.said && course.pressed.is_none() && !goes {
                course.pressed = Some(now);
                ctl.patch_settings(serde_json::json!({ "home": { "force_show": true } }));
            }
        }
        std::thread::sleep(Duration::from_millis(if moves || hover.is_some() || course.pressed.is_some() { 12 } else { 40 }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What it says as its window shows it, for whoever looks at it: `ORBITERS_MENU_LOOK` names a folder (`ORBITERS_LANGUAGE` the
    /// language). Opens nothing.
    #[test]
    #[ignore = "a look, not a check"]
    fn a_look_at_it() {
        let folder = std::path::PathBuf::from(std::env::var_os("ORBITERS_MENU_LOOK").expect("a folder"));
        crate::language::follow(&Default::default());
        for (name, words, on) in [("busy", figure::BUSY, false), ("vrchat", figure::RESTS, false), ("pressed", figure::BUSY, true)] {
            let scale = 2.0;
            let mut painter = Painter::new(&Default::default(), scale);
            let at = pos2(AROUND, AROUND);
            let (size, _) = painter.frame(Heard::default(), |ui| show(ui, at, tr(words), on)).said;
            let px = [size.x + 2.0 * AROUND, size.y + 2.0 * AROUND].map(|n| (n * scale).ceil() as i32);
            painter.resize(px);
            for _ in 0..30 {
                painter.frame(Heard::default(), |ui| show(ui, at, tr(words), on));
                std::thread::sleep(Duration::from_millis(16));
            }
            // Over something as bright as a page and as dark as a game, side by side.
            let half = px[0] / 2;
            let over = |k: usize, c: u8, clear: u8| (u32::from(c) + u32::from(if (k as i32 % px[0]) < half { [58u8, 82, 110] } else { [236, 238, 242] }[0]) * u32::from(255 - clear) / 255).min(255) as u8;
            let flat: Vec<u8> = painter.pixels().as_chunks::<4>().0.iter().enumerate().flat_map(|(k, p)| [over(k, p[0], p[3]), over(k, p[1], p[3]), over(k, p[2], p[3]), 255]).collect();
            image::save_buffer(folder.join(format!("makes-way-{name}-{}.png", orbiters_i18n::language().tag())), &flat, px[0] as u32, px[1] as u32, image::ColorType::Rgba8).expect("written");
        }
    }

    /// Over the place where it stood, and on the display whatever corner that was in.
    #[test]
    fn it_is_said_where_it_stood() {
        let area = RECT { left: 0, top: 0, right: 1920, bottom: 1040 };
        assert_eq!(placed([600, 1040], [300, 90], area), [450, 950]);
        assert_eq!(placed([1900, 1040], [300, 90], area), [1620, 950]);
        assert_eq!(placed([10, 40], [300, 90], area), [0, 0]);
        assert_eq!(placed([600, 2000], [300, 90], area), [450, 950]);
    }

    /// Eight seconds, longer under the pointer; gone at once when there is nothing to make way for; pressed, it shows that for a moment.
    #[test]
    fn it_goes_by_itself() {
        let t = Instant::now();
        let at = |ms: u64| t + Duration::from_millis(ms);
        let mut c = Course::default();
        assert!(!c.follow(t, at(7_900), false, true) && c.follow(t, at(8_000), false, true));
        assert!(c.follow(t, at(8_010), true, true), "on its way it does not turn back");
        let mut read = Course::default();
        assert!(!read.follow(t, at(7_000), true, true) && !read.follow(t, at(20_000), true, true) && !read.follow(t, at(22_400), false, true));
        assert!(read.follow(t, at(22_500), false, true));
        assert!(Course::default().follow(t, at(500), false, false));
        let mut pressed = Course { pressed: Some(at(3_000)), ..Course::default() };
        assert!(!pressed.follow(t, at(3_800), false, false) && pressed.follow(t, at(3_900), false, false));
    }
}
