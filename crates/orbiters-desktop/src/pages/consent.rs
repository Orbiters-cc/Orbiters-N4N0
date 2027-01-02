//! What N4N0 says about what it sends by itself (batch 1302): a card at the foot of the page, over nothing that matters, until it is answered. One
//! a start at most, in this order (Enzo, 2026-12-30: as little friction as possible):
//!
//! 1. [`Card::Start`]: the usage statistics and the error reports, a checked box each. Nothing of either is sent before "Got it", which saves the
//!    boxes as they stand; what was noted until then waited on this computer, and goes or is deleted with it. "Refuse all" unchecks both and leaves
//!    the card up. Who answered the notices of before is not asked again (`settings::OLD_NOTICES_COUNT`), nor is who turned off all it asks about.
//! 2. [`Card::World`]: that private 3D captures show in VRChat, once one could. It is on; nothing is told to Orbiters before this was on screen
//!    ([`SEEN`]).
//!
//! Escape puts a card away for this start and answers nothing. Settings › Privacy has a switch for each.

use crate::backend::Ctl;
use crate::state::Snapshot;
use egui::{pos2, vec2, Id, Key, Order, Rect, Sense, Ui};
use orbiters_core::settings::{DiagnosticsSettings, UsageSettings};
use orbiters_i18n::{mark, tr, tr_ctx};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::icons;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, Size, Variant};
use std::sync::Arc;

const TITLE: &str = mark("Help make the beta better");
const BODY: &str = mark("Nothing is sent before you press \"Got it\". What is checked then goes to Orbiters, with what was noted until now; the rest is deleted. You can change it at any time in Settings.");
const STATISTICS: &str = mark("Usage statistics: which pages and buttons you use, and how the app performs");
const ERRORS: &str = mark("Error reports: the app's errors and crashes");
/// Enzo's own words.
const WITHOUT_ERRORS: &str = mark("If you have bugs or issues, I might not be able to investigate it");
const WORLD_TITLE: &str = mark("Private 3D captures show in VRChat");
const WORLD: &str = mark("While one is available, a public list that anyone can read contains your VRChat name and the world you are in, up to 30 minutes after the last update.");

/// What Settings › Privacy says of the switches (and the first card, unfolded).
pub const WORLD_SETTING: &str = mark("Show private 3D captures in VRChat");
pub const WORLD_DETAIL: &str = mark("While one is available, a public list that anyone can read contains your VRChat name and the world you are in, up to 30 minutes after the last update. Orbiters gets codes of the world, the instance and your VRChat account, not their names, and deletes them within 24 hours. Hand players, avatar drops and the avatar gun have their own switches: they send a code of your instance even with this off.");
pub const FRIENDS_SETTING: &str = mark("Let my VRChat friends find me");
pub const FRIENDS_DETAIL: &str = mark("For messages, \"Want to play\", shared views and calls. Orbiters compares codes of your friend list with theirs. Turned off, all four stop on this computer, and Orbiters is asked at once to delete the codes this computer sent. Each of your computers has its own switch.");
const STATISTICS_DETAIL: &str = mark("Their names, in what order and when, which animation your avatar has on Home, with this version of the app; and every few seconds how much processor, graphics card and memory the app, VRChat and the whole computer use, VRChat's frame rate in VR, and the basic hardware (processor and graphics card models, memory size, headset and its refresh rate). When you are signed in, it is linked to your Orbiters account and deleted with it, after 25 months at the latest. Only the Orbiters team sees it, to make the app easier and lighter; it is never shared publicly. Never what you type or say, pictures, links, worlds or people.");
pub const ERRORS_SETTING: &str = mark("Send diagnostics to Orbiters");
pub const ERRORS_DETAIL: &str = mark("The app's errors and warnings, crashes, the log lines just before each, a few milestones (a sign-in, an update, a capture finished or failed), the app's version, your system and, in VR, the models of your headset and controllers and how the headset is connected (never a serial number). People's and worlds' names, links, folders, IDs, keys and passwords are removed before anything is sent. When you are signed in, it is linked to your Orbiters account. Only the Orbiters team sees it, to fix problems. Turned off, nothing more is sent and what was waiting is deleted.");

/// The setting "Open Settings" goes to.
const WORLD_TARGET: &str = "privacy.world-sharing";

/// At most this wide: wide and low, so that it lies under a page's first rows rather than over them.
const WIDTH: f32 = 700.0;
/// The notice counts as seen after this long on screen, in seconds, in the window that has the focus.
const SEEN: f64 = 2.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Card {
    /// The statistics and the error reports.
    Start,
    World,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    Statistics,
    Errors,
}

/// What the person pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Press {
    GotIt,
    RefuseAll,
    Settings,
}

/// The cards of one window.
#[derive(Default)]
pub struct Consent {
    /// The card of this start, once one came up: there is no other.
    card: Option<Card>,
    /// Escape: not again on this start.
    away: bool,
    /// Answered here (the service's settings say so a moment later).
    done: bool,
    /// The boxes of the first card, from when it comes up.
    boxes: Option<[bool; 2]>,
    /// Since when the notice is on screen in the focused window.
    since: Option<f64>,
    /// That it was seen is said.
    told: bool,
}

/// What the first card asks about: what nobody answered yet, unless all of it is turned off already.
fn rows(s: &Snapshot) -> Vec<Row> {
    let (usage, errors) = (&s.settings.usage, &s.settings.diagnostics);
    let open = [(Row::Statistics, usage.answered(), usage.enabled), (Row::Errors, errors.answered(), errors.enabled)];
    if !open.iter().any(|(_, answered, on)| !answered && *on) {
        return Vec::new();
    }
    open.into_iter().filter(|(_, answered, _)| !answered).map(|(row, ..)| row).collect()
}

impl Consent {
    fn asks(&self, card: Card, s: &Snapshot) -> bool {
        !self.done
            && match card {
                Card::Start => !rows(s).is_empty(),
                // (Up, it stays until it is answered, though it was seen.)
                Card::World => s.settings.world_sharing && (self.card == Some(Card::World) || s.private_captures && !s.settings.consent.world_told),
            }
    }

    /// The card to show now: this start's, else the first whose moment it is.
    fn due(&self, s: &Snapshot) -> Option<Card> {
        if self.away {
            return None;
        }
        match self.card {
            Some(card) => Some(card).filter(|c| self.asks(*c, s)),
            None => [Card::Start, Card::World].into_iter().find(|c| self.asks(*c, s)),
        }
    }

    /// Whether a card is up.
    pub fn up(&self) -> bool {
        self.card.is_some() && !self.away && !self.done
    }

    /// Whether a card is up or about to be: what else comes by itself waits for it.
    pub fn first(&self, s: &Snapshot) -> bool {
        self.due(s).is_some()
    }

    /// Shows the card that is due in `page` (the page's area, right of the sidebar). `hold`: none comes up now (another dialog is up).
    /// The setting to open, when that was pressed.
    #[must_use]
    pub fn show(&mut self, ui: &mut Ui, page: Rect, s: &Snapshot, ctl: &Ctl, hold: bool) -> Option<&'static str> {
        let card = self.due(s)?;
        if self.card.is_none() {
            // Not while VRChat starts, or somebody is in VR: it comes up after. One that is up stays.
            let starting = s.vrchat.running && !s.vrchat.world.in_world;
            let in_vr = s.vrchat.running && s.steamvr.headset_in_use == Some(true);
            if hold || starting || in_vr {
                return None;
            }
            self.card = Some(card);
        }
        let ctx = ui.ctx().clone();
        let press = match card {
            Card::Start => {
                let boxes = self.boxes.get_or_insert([s.settings.usage.enabled, s.settings.diagnostics.enabled]);
                start(ui, page, &rows(s), boxes)
            }
            Card::World => {
                let (now, focused) = ctx.input(|i| (i.time, i.viewport().focused.unwrap_or(true)));
                self.seen(now, focused, ctl);
                if !self.told {
                    ctx.request_repaint_after_secs(0.5);
                }
                world(ui, page)
            }
        };
        if let Some(press) = press {
            return self.pressed(card, press, s, ctl);
        }
        if ctx.input(|i| i.key_pressed(Key::Escape)) && !hold {
            self.away = true;
        }
        None
    }

    /// The notice is on screen at `now`: seen after [`SEEN`], and then where the person is may be told.
    fn seen(&mut self, now: f64, focused: bool, ctl: &Ctl) {
        if !focused {
            self.since = None;
            return;
        }
        if now - *self.since.get_or_insert(now) >= SEEN {
            self.tell(ctl);
        }
    }

    fn tell(&mut self, ctl: &Ctl) {
        if !std::mem::replace(&mut self.told, true) {
            ctl.patch_settings(serde_json::json!({ "consent": { "world_told": true } }));
        }
    }

    fn pressed(&mut self, card: Card, press: Press, s: &Snapshot, ctl: &Ctl) -> Option<&'static str> {
        match (card, press) {
            (Card::Start, Press::RefuseAll) => self.boxes = Some([false; 2]),
            (Card::Start, _) => {
                let [usage, errors] = self.boxes.unwrap_or_default();
                let mut patch = serde_json::Map::new();
                for row in rows(s) {
                    match row {
                        Row::Statistics => patch.insert("usage".into(), serde_json::json!(UsageSettings::answer(usage))),
                        Row::Errors => patch.insert("diagnostics".into(), serde_json::json!(DiagnosticsSettings::answer(errors))),
                    };
                }
                ctl.patch_settings(patch.into());
                self.done = true;
            }
            (Card::World, _) => {
                self.tell(ctl);
                self.done = true;
            }
        }
        (press == Press::Settings).then_some(WORLD_TARGET)
    }
}

pub fn card_id(card: Card) -> Id {
    Id::unique("orbiters-consent").with(card as u8)
}

const PAD: f32 = 20.0;
const BUTTONS: f32 = 32.0;
/// A row's box, and from its left to the row's name.
const BOX: f32 = 20.0;
const NAME: f32 = 30.0;

type Laid = Arc<egui::Galley>;

fn lay(ui: &Ui, text: &str, size: f32, line: f32, color: egui::Color32, bold: bool, width: f32) -> Laid {
    let txt = Txt::new(text, size).color(color).line_height(line);
    ui.painter().layout_job(if bold { txt.weight(weight::SEMIBOLD) } else { txt }.job(width))
}

/// How wide the text of a card in `page` is.
fn text_width(page: Rect) -> f32 {
    (page.width() - 48.0).clamp(320.0, WIDTH) - PAD * 2.0 - 40.0
}

/// A card `height` high (its text's) at `page`'s foot from its left, growing upwards; `draw` gets where its text starts.
fn frame<R>(ui: &mut Ui, page: Rect, card: Card, height: f32, draw: impl FnOnce(&mut Ui, egui::Pos2) -> R) -> R {
    let ctx = ui.ctx().clone();
    let id = card_id(card);
    let enter = anim::spring_from(&ctx, id.with("enter"), [0.0], [1.0], Spring::SOFT)[0];
    let size = vec2(text_width(page) + PAD * 2.0 + 40.0, height + PAD * 2.0);
    let rect = Rect::from_min_size(pos2(page.left() + 24.0, page.bottom() - 24.0 - size.y), size).translate(vec2(0.0, 30.0 * (1.0 - enter)));
    // The page under it keeps its wheel and its keys; N4N0's chat alone stands aside.
    orbiters_ui::front::hold(&ctx, id);
    let shown = orbiters_ui::front::area(&ctx, id, Order::Foreground, false).fixed_pos(rect.min).interactable(true).show(&ctx, |ui| {
        ui.multiply_opacity(enter.clamp(0.0, 1.0));
        // The card itself takes the pointer: nothing under it is pressed through it. (The pointer alone: Tab passes it by.)
        ui.interact(rect, id.with("card"), Sense::CLICK);
        let p = ui.painter().clone();
        widgets::panel(&p, rect, 18.0);
        let chip = Rect::from_min_size(rect.min + vec2(PAD, PAD), vec2(28.0, 28.0));
        p.rect_filled(chip, theme::radius(9.0), theme::alpha(theme::accent(), 0.16));
        widgets::icon(&p, chip.center(), icons::SHIELD_CHECK, 16.0, theme::accent());
        draw(ui, pos2(chip.right() + 12.0, rect.top() + PAD))
    });
    shown.inner
}

/// The buttons of a card from `at`, the first the one that agrees.
fn buttons<const N: usize>(ui: &mut Ui, at: egui::Pos2, buttons: [(&'static str, Press); N]) -> (Option<Press>, egui::Response) {
    let (mut x, mut press, mut first) = (at.x, None, None);
    for (n, (label, what)) in buttons.into_iter().enumerate() {
        let button = Button::new(label).variant(if n == 0 { Variant::Primary } else { Variant::Secondary }).size(Size::Sm).id_salt(("consent", n));
        let w = button.desired_width(ui);
        let resp = button.show_at(ui, Rect::from_min_size(pos2(x, at.y), vec2(w, BUTTONS)));
        if resp.clicked() {
            press = Some(what);
        }
        x += w + 8.0;
        first.get_or_insert(resp);
    }
    (press, first.expect("a card has a button"))
}

/// A box with a check, and its name beside it: `hit` is both.
fn check(ui: &mut Ui, id: Id, hit: Rect, name: &Laid, label: &'static str, on: &mut bool) -> egui::Response {
    let resp = ui.interact(hit, id, Sense::click());
    widgets::note_control(ui.ctx(), label, hit, true);
    if widgets::activated(&resp) {
        *on = !*on;
        widgets::note_press(label);
    }
    let checked = *on;
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::CheckBox, true, checked, label));
    let k = anim::toggle(ui.ctx(), id.with("k"), checked, Spring::SNAPPY).clamp(0.0, 1.0);
    let at = Rect::from_center_size(pos2(hit.left() + BOX / 2.0, hit.center().y), vec2(BOX, BOX));
    let p = ui.painter();
    p.rect_filled(at, theme::radius(6.0), theme::mix(theme::ink_600(), theme::accent(), k));
    p.rect_stroke(at, theme::radius(6.0), egui::Stroke::new(1.0, theme::white(if resp.hovered() { 0.4 } else { 0.24 } * (1.0 - k))), egui::StrokeKind::Inside);
    widgets::icon(p, at.center(), icons::CHECK, 14.0, theme::alpha(theme::on_accent(), k));
    p.galley(pos2(hit.left() + NAME, hit.center().y - name.size().y / 2.0), name.clone(), theme::fg());
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The statistics and the error reports, those of `rows`, with `boxes` as the person left them.
fn start(ui: &mut Ui, page: Rect, rows: &[Row], boxes: &mut [bool; 2]) -> Option<Press> {
    const BETWEEN: f32 = 6.0;
    let ctx = ui.ctx().clone();
    let id = card_id(Card::Start);
    let width = text_width(page);
    let title = lay(ui, tr(TITLE), 14.0, 20.0, theme::fg(), true, width);
    let body = lay(ui, tr(BODY), 12.5, 18.0, theme::fg_2(), false, width);
    let without = (rows.contains(&Row::Errors) && !boxes[1]).then(|| lay(ui, tr(WITHOUT_ERRORS), 12.5, 18.0, theme::fg(), false, width));
    let open_id = |row: Row| id.with(("open", row as u8));
    struct Line {
        row: Row,
        label: &'static str,
        name: Laid,
        what: &'static str,
        what_w: f32,
        detail: Option<Laid>,
        height: f32,
    }
    let lines: Vec<Line> = rows
        .iter()
        .map(|&row| {
            let (label, detail) = match row {
                Row::Statistics => (tr(STATISTICS), tr(STATISTICS_DETAIL)),
                Row::Errors => (tr(ERRORS), tr(ERRORS_DETAIL)),
            };
            let open = ctx.data(|d| d.get_temp::<bool>(open_id(row))).unwrap_or(false);
            // As wide as the longer of its two words: nothing moves as it is unfolded.
            let wide = |label: &'static str| Button::new(label).variant(Variant::Ghost).size(Size::Sm).desired_width(ui);
            let what_w = wide(tr("What is sent?")).max(wide(tr("Hide details")));
            let name = lay(ui, label, 13.0, 18.0, theme::fg(), false, width - NAME - what_w - 12.0);
            let detail = open.then(|| lay(ui, detail, 12.0, 17.0, theme::fg_3(), false, width - NAME));
            let height = name.size().y.max(BUTTONS);
            Line { row, label, name, what: if open { tr("Hide details") } else { tr("What is sent?") }, what_w, detail, height }
        })
        .collect();
    let under = |g: &Option<Laid>, gap: f32| g.as_ref().map_or(0.0, |g| gap + g.size().y);
    let height = title.size().y + 6.0 + body.size().y + 8.0 + lines.iter().map(|l| l.height + under(&l.detail, 4.0) + BETWEEN).sum::<f32>() + under(&without, 4.0) + 12.0 + BUTTONS;
    frame(ui, page, Card::Start, height, |ui, at| {
        let (p, x, mut y) = (ui.painter().clone(), at.x, at.y);
        p.galley(pos2(x, y), title.clone(), theme::fg());
        y += title.size().y + 6.0;
        p.galley(pos2(x, y), body.clone(), theme::fg_2());
        y += body.size().y + 8.0;
        let mut first = None;
        for line in &lines {
            let hit = Rect::from_min_size(pos2(x, y), vec2(NAME + line.name.size().x, line.height));
            let resp = check(ui, id.with(("box", line.row as u8)), hit, &line.name, line.label, &mut boxes[line.row as usize]);
            first.get_or_insert(resp);
            let what = Button::new(line.what).variant(Variant::Ghost).size(Size::Sm).id_salt(("consent-what", line.row as u8));
            let at = Rect::from_center_size(pos2(x + width - line.what_w / 2.0, y + line.height / 2.0), vec2(line.what_w, BUTTONS));
            if what.width(line.what_w).show_at(ui, at).clicked() {
                ctx.data_mut(|d| d.insert_temp(open_id(line.row), line.detail.is_none()));
            }
            y += line.height;
            if let Some(detail) = &line.detail {
                p.galley(pos2(x + NAME, y + 4.0), detail.clone(), theme::fg_3());
                y += 4.0 + detail.size().y;
            }
            y += BETWEEN;
        }
        if let Some(without) = &without {
            p.galley(pos2(x, y + 4.0), without.clone(), theme::fg());
            y += 4.0 + without.size().y;
        }
        if let Some(first) = &first {
            first_to_tab(&ctx, first);
        }
        buttons(ui, pos2(x, y + 12.0), [(tr_ctx("notice", "Got it"), Press::GotIt), (tr("Refuse all"), Press::RefuseAll)]).0
    })
}

/// That private 3D captures show in VRChat, and where that is turned off.
fn world(ui: &mut Ui, page: Rect) -> Option<Press> {
    let width = text_width(page);
    let title = lay(ui, tr(WORLD_TITLE), 14.0, 20.0, theme::fg(), true, width);
    let body = lay(ui, tr(WORLD), 12.5, 18.0, theme::fg_2(), false, width);
    let height = title.size().y + 6.0 + body.size().y + 14.0 + BUTTONS;
    let ctx = ui.ctx().clone();
    frame(ui, page, Card::World, height, |ui, at| {
        ui.painter().galley(at, title.clone(), theme::fg());
        let y = at.y + title.size().y + 6.0;
        ui.painter().galley(pos2(at.x, y), body.clone(), theme::fg_2());
        let (press, first) = buttons(ui, pos2(at.x, y + body.size().y + 14.0), [(tr_ctx("notice", "Got it"), Press::GotIt), (tr("Open Settings"), Press::Settings)]);
        first_to_tab(&ctx, &first);
        press
    })
}

/// A card holds no page, whose controls all come before its own: while nothing has the keyboard, Tab comes to its `first` control
/// all the same. Call it in every frame.
fn first_to_tab(ctx: &egui::Context, first: &egui::Response) {
    let key = first.id.with("first-to-tab");
    let free = ctx.data(|d| d.get_temp::<bool>(key)).unwrap_or(false);
    if free && ctx.input(|i| i.key_pressed(Key::Tab) && !i.modifiers.any()) {
        first.request_focus();
    }
    let free = ctx.memory(|m| m.focused().is_none());
    ctx.data_mut(|d| d.insert_temp(key, free));
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_core::settings::Settings;

    /// A window on `s` in which the card due is up, and what it saves reaches `s`.
    struct Window {
        s: Snapshot,
        consent: Consent,
        backend: Arc<crate::pages::capture::tests::Recorder>,
    }

    impl Window {
        fn new(s: Snapshot) -> Self {
            let mut consent = Consent::default();
            consent.card = consent.due(&s);
            consent.boxes = Some([s.settings.usage.enabled, s.settings.diagnostics.enabled]);
            Self { s, consent, backend: Default::default() }
        }

        fn ctl(&self) -> Ctl {
            self.backend.clone()
        }

        fn press(&mut self, press: Press) -> Option<&'static str> {
            let to = self.consent.pressed(self.consent.card.unwrap(), press, &self.s, &self.ctl());
            self.saved();
            to
        }

        fn saved(&mut self) {
            for said in self.backend.said.lock().unwrap().drain(..) {
                self.s.settings = self.s.settings.patched(&serde_json::from_str(said.strip_prefix("settings ").unwrap()).unwrap()).0.into();
            }
        }
    }

    fn new_person() -> Snapshot {
        let mut s = Snapshot::new(Settings::default());
        s.private_captures = true;
        s
    }

    #[test]
    fn got_it_saves_the_boxes_as_they_stand_and_refuse_all_waits_for_it() {
        for (refuse, on) in [(false, true), (true, false)] {
            let mut w = Window::new(new_person());
            assert_eq!((w.consent.card, rows(&w.s)), (Some(Card::Start), vec![Row::Statistics, Row::Errors]));
            if refuse {
                w.press(Press::RefuseAll);
                assert!(w.consent.up() && !w.s.settings.usage.answered(), "nothing saved, the card still up");
            }
            w.press(Press::GotIt);
            assert_eq!((w.s.settings.usage.on(), w.s.settings.diagnostics.on()), (on, on));
            assert_eq!(w.consent.due(&w.s), None, "one card a start");
            assert_eq!(Window::new(w.s).consent.card, Some(Card::World), "the next start");
        }
    }

    #[test]
    fn only_what_nobody_answered_is_asked_and_what_was_turned_off_is_unchecked() {
        let mut s = Snapshot::new(Settings::default());
        s.settings.usage = UsageSettings { chosen: false, ..UsageSettings::answer(true) };
        // The notice of the statistics closed, the one of the reports not seen yet.
        let mut w = Window::new(s.clone());
        assert_eq!(rows(&w.s), [Row::Errors]);
        w.press(Press::RefuseAll);
        w.press(Press::GotIt);
        assert!(w.s.settings.usage.on() && !w.s.settings.diagnostics.on() && w.s.settings.diagnostics.answered(), "the statistics as they were");
        // Both closed: no card.
        s.settings.diagnostics.told = true;
        assert_eq!(Window::new(s).consent.card, None);
        // One turned off in Settings before any notice was closed.
        let mut s = Snapshot::new(Settings::default());
        s.settings.usage.enabled = false;
        let mut w = Window::new(s.clone());
        assert_eq!((rows(&w.s).len(), w.consent.boxes), (2, Some([false, true])));
        w.press(Press::GotIt);
        assert!(!w.s.settings.usage.on() && w.s.settings.diagnostics.on());
        // All it would ask about turned off: no card.
        s.settings.diagnostics.enabled = false;
        assert_eq!(Window::new(s).consent.card, None);
    }

    #[test]
    fn where_the_person_is_waits_for_the_notice_on_screen() {
        let mut s = new_person();
        (s.settings.usage, s.settings.diagnostics) = (UsageSettings::answer(true), DiagnosticsSettings::answer(true));
        let mut w = Window::new(s.clone());
        assert_eq!(w.consent.card, Some(Card::World));
        let ctl = w.ctl();
        for (now, focused, told) in [(0.0, true, false), (1.9, true, false), (2.5, false, false), (3.0, true, false), (5.1, true, true)] {
            w.consent.seen(now, focused, &ctl);
            w.saved();
            assert_eq!(w.s.settings.world_sharing_on(), told, "{now}");
        }
        assert_eq!(w.consent.due(&w.s), Some(Card::World), "it stays up until it is answered");
        assert_eq!(w.press(Press::Settings), Some(WORLD_TARGET));
        assert_eq!((w.consent.due(&w.s), Window::new(w.s).consent.card), (None, None), "once");
        // Turned off already, or nothing to show: no notice.
        let mut off = s.clone();
        off.settings.world_sharing = false;
        assert_eq!(Window::new(off).consent.card, None);
        s.private_captures = false;
        assert_eq!(Window::new(s).consent.card, None);
    }
}
