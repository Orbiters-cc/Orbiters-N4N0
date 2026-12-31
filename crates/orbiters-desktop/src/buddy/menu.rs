//! The menu of the avatar on the desktop: a right click on it. In the app's look and language, painted without the graphics card in a
//! window that never takes the keyboard; a click beside it, or Escape, closes it. It has a thread of its own, and ends with it: the
//! avatar goes on meanwhile.
//!
//! While a game runs it looks at no key, and not where the pointer is: its own window tells it what happens over it, and it closes by
//! itself once the pointer has left it.

use super::popup::{display, Heard, Painter, Popup, AROUND};
use crate::backend::Ctl;
use crate::pages::home::figure::BESIDE_A_GAME;
use egui::{pos2, vec2, Align2, CursorIcon, Id, Rect, Sense, Ui, Vec2};
use orbiters_buddy::windows::{Ask, Asker};
use orbiters_core::app_log::OrLog as _;
use orbiters_core::settings::HomeSettings;
use orbiters_i18n::{mark, tr};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::{icons, widgets};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::RECT;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE, VK_LBUTTON, VK_RBUTTON};

const GO_HOME: &str = mark("Go home");
const STAY: &str = mark("Stay here");
const JUMP: &str = mark("Jump for the pointer");
const PUSH: &str = mark("Push windows");
const PUSH_SAYS: &str = mark("Moves your windows a little now and then. They go back when it goes home.");
const ANNOY: &str = mark("Annoying mode");
const ANNOY_SAYS: &str = mark("Moves your windows and desktop icons around now and then. One press puts everything back.");
const ANNOY_WAITS: &str = mark("Waits: you may be in a call, or your screen may be shared or recorded.");
const PUT_BACK: &str = mark("Put everything back");
const SIZE: &str = mark("Size");

const WIDE: f32 = 272.0;
const PAD: f32 = 8.0;
const ROW: f32 = 38.0;
const INSET: f32 = 12.0;
/// What can do nothing now.
const FAINT: f32 = 0.42;
/// Beside a game: how long it stays after the pointer left it, and where none ever came.
const LEFT_FOR: Duration = Duration::from_millis(1200);
const WAITS_FOR: Duration = Duration::from_secs(8);

/// What it shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shows {
    pub size: usize,
    pub stays: bool,
    pub jumps: bool,
    pub pushes: bool,
    pub annoys: bool,
    /// It would, and waits for a better moment.
    pub waits: bool,
    /// Something it put elsewhere is not where it was.
    pub moved: bool,
    /// A game runs: what would move windows or go after the pointer does nothing meanwhile.
    pub game: bool,
}

/// What the avatar knows of itself as it is opened.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Now {
    pub stays: bool,
    pub moved: bool,
    pub waits: bool,
}

/// What was pressed in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pressed {
    Size(usize),
    Stay(bool),
    Jump(bool),
    Push(bool),
    Annoy(bool),
    PutBack,
    Home,
}

/// One line that does something: lit under the mouse.
fn line(ui: &Ui, rect: Rect, id: &str, glyph: &str, word: &str, says: &str) -> (bool, f32) {
    let resp = ui.interact(rect, Id::unique(id), Sense::click());
    let lit = anim::toggle(ui.ctx(), resp.id.with("hover"), resp.hovered(), Spring::SNAPPY).clamp(0.0, 1.0);
    let p = ui.painter();
    p.rect_filled(rect, theme::radius(10.0), theme::alpha(theme::fg(), 0.07 * lit));
    let ink = theme::mix(theme::fg_2(), theme::fg(), 0.5 + 0.5 * lit);
    let y = rect.top() + ROW * 0.5;
    widgets::icon(p, pos2(rect.left() + INSET + 7.0, y), glyph, 16.0, ink);
    widgets::text_truncated(p, pos2(rect.left() + INSET + 26.0, y), Align2::LEFT_CENTER, &Txt::new(word, 13.5).weight(weight::MEDIUM).color(ink), rect.width() - INSET - 26.0 - 8.0);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, says));
    (widgets::activated(&resp.on_hover_cursor(CursorIcon::PointingHand)), y)
}

/// A line with a switch at its end; what it does in full under it. `can`: it can be pressed.
#[allow(clippy::too_many_arguments)]
fn switch(ui: &mut Ui, rect: Rect, id: &'static str, glyph: &str, word: &str, says: Option<&str>, on: bool, can: bool) -> bool {
    let ink = |c: egui::Color32| if can { c } else { theme::alpha(c, FAINT) };
    let row = Rect::from_min_size(rect.min, vec2(rect.width() - 56.0, ROW));
    let p = ui.painter().clone();
    let y = row.center().y;
    widgets::icon(&p, pos2(row.left() + INSET + 7.0, y), glyph, 16.0, ink(theme::fg_2()));
    widgets::text_truncated(&p, pos2(row.left() + INSET + 26.0, y), Align2::LEFT_CENTER, &Txt::new(word, 13.5).weight(weight::MEDIUM).color(ink(theme::fg())), row.width() - INSET - 26.0);
    if let Some(says) = says {
        p.galley(pos2(row.left() + INSET + 26.0, row.bottom() - 6.0), small(ui, says), theme::fg_3());
    }
    let mut now = on;
    let at = Rect::from_center_size(pos2(rect.right() - INSET - 24.0, y), vec2(48.0, 28.0));
    let mut at = ui.new_child(egui::UiBuilder::new().max_rect(at).id_salt(id));
    if !can {
        at.multiply_opacity(FAINT);
        at.disable();
        widgets::toggle(&mut at, id, &mut now);
        return false;
    }
    // (All of the line is its switch.)
    let line = ui.interact(rect, Id::unique(id), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    widgets::toggle(&mut at, id, &mut now) || line.clicked()
}

fn small(ui: &Ui, says: &str) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::single_section(says.into(), Txt::new(says, 11.5).color(theme::fg_3()).format());
    job.wrap = egui::text::TextWrapping { max_width: WIDE - 2.0 * PAD - 2.0 * INSET - 26.0, max_rows: 4, ..Default::default() };
    ui.painter().layout_job(job)
}

/// The menu, its corner at `at`. Its size, and what was pressed.
pub fn show(ui: &mut Ui, at: egui::Pos2, s: &Shows) -> (Vec2, Option<Pressed>) {
    // (Why the three of them do nothing beside a game: said once, under the last.)
    let says = (!s.game).then(|| tr(PUSH_SAYS));
    let annoys = if s.game { tr(BESIDE_A_GAME) } else if s.annoys && s.waits { tr(ANNOY_WAITS) } else { tr(ANNOY_SAYS) };
    let more = says.map_or(0.0, |says| small(ui, says).size().y + 6.0);
    let more_annoys = small(ui, annoys).size().y + 6.0;
    let puts = s.moved && !s.game;
    let tall = 2.0 * PAD + 6.0 * ROW + more + more_annoys + if puts { ROW } else { 0.0 } + 13.0;
    let whole = Rect::from_min_size(at, vec2(WIDE, tall));
    widgets::panel(ui.painter(), whole, 18.0);
    let inner = whole.shrink(PAD);
    let mut pressed = None;
    let mut y = inner.top();
    let mut next = |h: f32| {
        y += h;
        Rect::from_min_size(pos2(inner.left(), y - h), vec2(inner.width(), h))
    };
    // How large: four of it, side by side.
    let row = next(ROW);
    let p = ui.painter().clone();
    widgets::icon(&p, pos2(row.left() + INSET + 7.0, row.center().y), icons::ARROWS_OUT, 16.0, theme::fg_2());
    widgets::text_truncated(&p, pos2(row.left() + INSET + 26.0, row.center().y), Align2::LEFT_CENTER, &Txt::new(tr(SIZE), 13.5).weight(weight::MEDIUM).color(theme::fg()), 84.0);
    for (k, px) in [12.0, 14.5, 17.5, 21.0].into_iter().enumerate() {
        let r = Rect::from_center_size(pos2(row.right() - INSET - 15.0 - (3 - k) as f32 * 33.0, row.center().y), vec2(30.0, 30.0));
        let resp = ui.interact(r, Id::unique(("buddy-size", k)), Sense::click());
        let lit = anim::toggle(ui.ctx(), resp.id.with("hover"), resp.hovered(), Spring::SNAPPY).clamp(0.0, 1.0);
        let on = anim::toggle(ui.ctx(), resp.id.with("on"), s.size == k, Spring::SOFT).clamp(0.0, 1.0);
        p.rect_filled(r, theme::radius(9.0), theme::mix(theme::alpha(theme::fg(), 0.08 * lit), theme::accent(), on));
        widgets::icon(&p, r.center(), icons::PERSON, px, theme::mix(theme::mix(theme::fg_2(), theme::fg(), lit), theme::on_accent(), on));
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, s.size == k, format!("{} {}", tr(SIZE), k + 1)));
        if widgets::activated(&resp.on_hover_cursor(CursorIcon::PointingHand)) {
            pressed = Some(Pressed::Size(k));
        }
    }
    let rect = next(ROW);
    if switch(ui, rect, "buddy-stay", icons::PAUSE, tr(STAY), None, s.stays, true) {
        pressed = Some(Pressed::Stay(!s.stays));
    }
    let rect = next(ROW);
    if switch(ui, rect, "buddy-jump", icons::HAND_GRABBING, tr(JUMP), None, s.jumps, !s.game) {
        pressed = Some(Pressed::Jump(!s.jumps));
    }
    let rect = next(ROW + more);
    if switch(ui, rect, "buddy-push", icons::ARROWS_OUT_CARDINAL, tr(PUSH), says, s.pushes, !s.game) {
        pressed = Some(Pressed::Push(!s.pushes));
    }
    let rect = next(ROW + more_annoys);
    if switch(ui, rect, "buddy-annoy", icons::SMILEY_WINK, tr(ANNOY), Some(annoys), s.annoys, !s.game) {
        pressed = Some(Pressed::Annoy(!s.annoys));
    }
    if puts {
        let rect = next(ROW);
        if line(ui, rect, "buddy-put-back", icons::ARROW_COUNTER_CLOCKWISE, tr(PUT_BACK), tr(PUT_BACK)).0 {
            pressed = Some(Pressed::PutBack);
        }
    }
    let rule = next(13.0);
    p.hline(rule.left() + INSET..=rule.right() - INSET, rule.center().y, theme::hairline());
    let rect = next(ROW);
    if line(ui, rect, "buddy-home", icons::HOUSE, tr(GO_HOME), tr(GO_HOME)).0 {
        pressed = Some(Pressed::Home);
    }
    (whole.size(), pressed)
}

/// Where a panel as large as `size` goes for a click at `at`: up and to the right of it, all of it on the display.
fn placed(at: [i32; 2], size: [i32; 2], area: RECT) -> [i32; 2] {
    let x = if at[0] + size[0] > area.right { at[0] - size[0] } else { at[0] };
    let y = if at[1] - size[1] < area.top { at[1] } else { at[1] - size[1] };
    [x.min(area.right - size[0]).max(area.left), y.min(area.bottom - size[1]).max(area.top)]
}

static OPEN: AtomicBool = AtomicBool::new(false);

/// Opens it for a right click at `at`, unless one is open.
pub fn open(at: [i32; 2], now: Now, ctl: Ctl, asker: Asker) {
    if OPEN.swap(true, Ordering::AcqRel) {
        return;
    }
    super::aside("buddy-menu", move || {
        run(at, now, &ctl, &asker).or_log("the avatar's menu ended"); // i18n: not shown (the log)
        OPEN.store(false, Ordering::Release);
    });
}

fn run(at: [i32; 2], Now { mut stays, mut moved, waits }: Now, ctl: &Ctl, asker: &Asker) -> anyhow::Result<()> {
    let (area, scale) = display(at);
    let mut painter = Painter::new(&ctl.view().settings, scale);
    let begun = Instant::now();
    let shows = |home: &HomeSettings, stays: bool, moved: bool, game: bool| Shows { size: home.desktop_size, stays, jumps: home.desktop_jumps, pushes: home.desktop_pushes, annoys: home.desktop_annoys, waits, moved, game };
    // As large as its words need.
    let snap = ctl.view();
    let now = shows(&snap.settings.home, stays, moved, snap.buddy.game);
    let (size, _) = painter.frame(Heard::default(), |ui| show(ui, pos2(AROUND, AROUND), &now)).said;
    let px = [size.x + 2.0 * AROUND, size.y + 2.0 * AROUND].map(|n| (n * scale).ceil() as i32);
    let around = (AROUND * scale) as i32;
    let corner = placed(at, [px[0] - 2 * around, px[1] - 2 * around], area).map(|n| n - around);
    painter.resize(px);
    let mut popup = Popup::open(px, corner)?;
    let (mut next, mut last) = (Instant::now(), None);
    // (The click that opened it may be down still.)
    let mut was_down = true;
    let mut over = None::<Instant>;
    loop {
        popup.pump();
        let heard = Heard::take();
        let snap = ctl.view();
        // Beside it, or Escape: gone. It has no keyboard: it looks at the keys, and takes none. (Beside a game not even that.)
        let game = snap.buddy.game;
        let at = if game { Popup::hover() } else { popup.cursor() };
        if at.is_some() {
            over = Some(Instant::now());
        }
        let left = game && over.map_or(begun.elapsed() > WAITS_FOR, |o| o.elapsed() > LEFT_FOR);
        let down = !game && [VK_LBUTTON, VK_RBUTTON].iter().any(|k| key(k.0));
        let beside = down && !was_down && at.is_none_or(|q| !Rect::from_min_size(pos2(AROUND, AROUND) * scale, size * scale).contains(q));
        was_down = down;
        if left || beside || !game && key(VK_ESCAPE.0) || !snap.settings.home.on_desktop || crate::controller::buddy::rests(&snap) {
            return Ok(());
        }
        let now = shows(&snap.settings.home, stays, moved, game);
        let heard = Heard { at, ..heard };
        if heard.any() || last != Some((now, heard.at)) || Instant::now() >= next {
            last = Some((now, heard.at));
            let made = painter.frame(heard, |ui| show(ui, pos2(AROUND, AROUND), &now).1);
            popup.show(painter.pixels(), made.hand, 1.0);
            next = Instant::now() + made.again.min(Duration::from_secs(60));
            let patch = |key: &str, to: serde_json::Value| ctl.patch_settings(serde_json::json!({ "home": { key: to } }));
            match made.said {
                None => {}
                Some(Pressed::Size(k)) => patch("desktop_size", k.into()),
                Some(Pressed::Jump(on)) => patch("desktop_jumps", on.into()),
                Some(Pressed::Push(on)) => patch("desktop_pushes", on.into()),
                Some(Pressed::Annoy(on)) => {
                    patch("desktop_annoys", on.into());
                    // (Off, it puts everything back by itself.)
                    moved &= on;
                }
                Some(Pressed::Stay(on)) => {
                    stays = on;
                    asker.ask(Ask::Stay(on));
                }
                Some(Pressed::PutBack) => {
                    asker.ask(Ask::PutBack);
                    return Ok(());
                }
                Some(Pressed::Home) => {
                    patch("on_desktop", false.into());
                    return Ok(());
                }
            }
        }
        std::thread::sleep(Duration::from_millis(12));
    }
}

fn key(k: u16) -> bool {
    // SAFETY: a question, nothing more.
    unsafe { GetAsyncKeyState(i32::from(k)) < 0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_ui::software::Software;

    /// The menu as its window shows it, over a plain ground, for whoever looks at it: `ORBITERS_MENU_LOOK` names a folder
    /// (`ORBITERS_LANGUAGE` the language). Opens nothing.
    #[test]
    #[ignore = "a look, not a check"]
    fn a_look_at_it() {
        let folder = std::path::PathBuf::from(std::env::var_os("ORBITERS_MENU_LOOK").expect("a folder"));
        crate::language::follow(&Default::default());
        for (name, dark, moved, game, waits) in [("dark", true, false, false, false), ("light", false, true, false, false), ("waits", true, true, false, true), ("game", true, false, true, false)] {
            let ctx = egui::Context::default();
            orbiters_ui::install(&ctx);
            let size = vec2(WIDE + 2.0 * AROUND, 500.0);
            let scale = 2.0;
            let mut painter = Software::new((size.x * scale) as u32, (size.y * scale) as u32);
            let shows = Shows { size: 1, stays: false, jumps: true, pushes: moved, annoys: moved || waits, waits, moved, game };
            for k in 0..40 {
                let mut raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)), time: Some(f64::from(k) * 0.05), ..Default::default() };
                raw.viewports.insert(egui::ViewportId::ROOT, egui::ViewportInfo { native_pixels_per_point: Some(scale), ..Default::default() });
                raw.events = vec![egui::Event::PointerMoved(pos2(100.0, 170.0))];
                let mut full = ctx.run_ui(raw, |ui| { show(ui, pos2(AROUND, AROUND), &shows); });
                painter.set_textures(&mut full.textures_delta);
                let made = ctx.tessellate(std::mem::take(&mut full.shapes), full.pixels_per_point);
                painter.paint(&made, full.pixels_per_point, if dark { egui::Color32::from_rgb(40, 60, 80) } else { egui::Color32::from_rgb(232, 236, 242) });
            }
            let (w, h) = painter.size();
            image::save_buffer(folder.join(format!("menu-{name}-{}.png", orbiters_i18n::language().tag())), painter.pixels(), w, h, image::ColorType::Rgba8).expect("written");
        }
    }

    /// All of it is on the display it was opened on, whatever corner that was in.
    #[test]
    fn it_opens_on_the_display() {
        let area = RECT { left: 0, top: 0, right: 1920, bottom: 1040 };
        assert_eq!(placed([600, 900], [272, 300], area), [600, 600]);
        assert_eq!(placed([1900, 900], [272, 300], area), [1628, 600]);
        assert_eq!(placed([600, 100], [272, 300], area), [600, 100]);
        assert_eq!(placed([5, 1060], [272, 300], area), [5, 740]);
        assert_eq!(placed([-400, 500], [272, 300], RECT { left: -1920, right: 0, ..area }), [-400, 200]);
    }
}
