//! What pressing the N4N0 mark in the sidebar opens (batch 1261, owner: "clicking on the logo in the top left corner of the app will
//! open a grid with all the other variants we kept"): its animations, each playing itself once as the grid opens and answering the
//! pointer as the mark does. One press chooses, and it stays open to try another. Settings, Appearance opens the same grid.

use super::appearance::choice;
use super::grown::Grown;
use crate::backend::Backend;
use egui::{pos2, vec2, Align2, Context, EventFilter, Id, Key, Modifiers, Rect, Response, Sense, Ui};
use orbiters_core::appearance::AppearanceSettings;
use orbiters_i18n::{mark, tr};
use orbiters_ui::n4n0_logo::{self, Duo, Now, Player};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets;

/// The setting's name, the grid's title and the mark's hint.
pub const TITLE: &str = mark("Logo animation");
pub const ABOUT: &str = mark("How the N4N0 logo appears when the window opens, and what it does under the pointer.");

/// What the settings' registry knows the cells by.
const KEY: &str = "logo-animation";
const COLUMNS: usize = 2;
const CELL: egui::Vec2 = vec2(136.0, 124.0);
const GAP: f32 = 14.0;
/// The mark in a cell.
const MARK: f32 = 64.0;
const HEAD: f32 = 34.0;
/// The grid's edge to what it holds, on both sides ([`Grown`]).
const PADS: f32 = 40.0;
/// The first opening plays once the grid is there, and each a little after the one before (seconds).
const FIRST: f64 = 0.14;
const EACH: f64 = 0.2;

/// The one the settings have.
pub fn chosen(a: &AppearanceSettings) -> Duo {
    Duo::from_id(a.logo().id())
}

/// The grid is asked for by a control elsewhere: where it is, and what has the keys again after it.
#[derive(Clone, Copy)]
struct Asked {
    anchor: Rect,
    by: Id,
}

fn asked_id() -> Id {
    Id::unique("logo-menu-asked")
}

/// The control `resp` was pressed: the grid grows out of it.
pub fn ask(resp: &Response) {
    resp.ctx.data_mut(|d| d.insert_temp(asked_id(), Asked { anchor: resp.rect, by: resp.id }));
    resp.ctx.request_repaint();
}

#[derive(Default)]
pub struct LogoMenu {
    open: Option<Open>,
    /// Chosen here, over what the settings had then: shown at once, before they are heard back.
    picked: Option<(Duo, Duo)>,
}

struct Open {
    grown: Grown,
    marks: [Player; Duo::ALL.len()],
    since: Option<f64>,
    /// What opened it with a key: it gets the keys back.
    by: Option<Id>,
    /// The chosen one is still to be given the keys.
    enters: bool,
}

impl LogoMenu {
    /// The control `resp` was pressed: the grid grows out of it, or goes back.
    pub fn pressed(&mut self, resp: &Response) {
        self.open_from(&resp.ctx, resp.rect, resp.id);
    }

    fn open_from(&mut self, ctx: &Context, anchor: Rect, by: Id) {
        if let Some(open) = self.open.as_mut().filter(|o| o.grown.is_open()) {
            return open.grown.close();
        }
        let by_key = ctx.input(|i| !i.pointer.any_pressed() && !i.pointer.any_released());
        let mut marks: [Player; Duo::ALL.len()] = Default::default();
        marks.iter_mut().for_each(Player::open);
        let width = COLUMNS as f32 * (CELL.x + GAP) - GAP + PADS;
        let rows = Duo::ALL.len().div_ceil(COLUMNS) as f32;
        let grown = Grown::new(Id::unique("logo-menu"), anchor, width, HEAD + rows * (CELL.y + GAP) - GAP + PADS);
        self.open = Some(Open { grown, marks, since: None, by: by_key.then_some(by), enters: by_key });
    }

    pub fn is_open(&self) -> bool {
        self.open.as_ref().is_some_and(|o| o.grown.is_open())
    }

    /// The animation the mark has: the settings', or the one just chosen here.
    pub fn duo(&mut self, a: &AppearanceSettings) -> Duo {
        let has = chosen(a);
        self.picked = self.picked.filter(|(_, over)| *over == has);
        self.picked.map_or(has, |(duo, _)| duo)
    }

    /// Draws the grid while it is there. `still`: less motion. Whether another was chosen, or the same again: the mark then shows it.
    pub fn show(&mut self, ctx: &Context, ctl: &dyn Backend, a: &AppearanceSettings, still: bool) -> bool {
        if let Some(asked) = ctx.data(|d| d.get_temp::<Asked>(asked_id())) {
            ctx.data_mut(|d| d.remove::<Asked>(asked_id()));
            self.open_from(ctx, asked.anchor, asked.by);
        }
        let duo = self.duo(a);
        let Some(open) = self.open.as_mut() else { return false };
        let now = ctx.input(|i| i.time);
        let since = *open.since.get_or_insert(now);
        let live = open.grown.is_open();
        let mut pressed = None;
        let (marks, enters) = (&mut open.marks, std::mem::take(&mut open.enters));
        let there = open.grown.show(ctx, false, |ui| pressed = content(ui, marks, duo, Told { still, live, enters, played: now - since }));
        if !there {
            let by = open.by;
            self.open = None;
            if let Some(by) = by {
                ctx.memory_mut(|m| m.request_focus(by));
            }
        }
        let Some(pressed) = pressed else { return false };
        if pressed != duo {
            self.picked = Some((pressed, chosen(a)));
            ctl.patch_settings(serde_json::json!({ "appearance": { "logo": pressed.id() } }));
        }
        true
    }
}

#[derive(Clone, Copy)]
struct Told {
    still: bool,
    live: bool,
    enters: bool,
    /// Since the grid opened (seconds).
    played: f64,
}

fn content(ui: &mut Ui, marks: &mut [Player], duo: Duo, told: Told) -> Option<Duo> {
    let ctx = ui.ctx().clone();
    let rows = Duo::ALL.len().div_ceil(COLUMNS) as f32;
    let width = COLUMNS as f32 * (CELL.x + GAP) - GAP;
    let (area, _) = ui.allocate_exact_size(vec2(width, HEAD + rows * (CELL.y + GAP) - GAP), Sense::hover());
    widgets::text(ui.painter(), pos2(area.left(), area.top() + 9.0), Align2::LEFT_CENTER, &Txt::new(tr(TITLE), 14.5).weight(weight::SEMIBOLD));
    let mut pressed = None;
    let mut cells = Vec::with_capacity(Duo::ALL.len());
    for (i, of) in Duo::ALL.into_iter().enumerate() {
        let at = area.min + vec2((i % COLUMNS) as f32 * (CELL.x + GAP), HEAD + (i / COLUMNS) as f32 * (CELL.y + GAP));
        let r = Rect::from_min_size(at, CELL);
        ui.painter().rect_filled(r, theme::radius(14.0), theme::white(0.04));
        let (resp, picked) = choice(ui, KEY, i, r, 14.0, of == duo, of.name());
        widgets::note_control(&ctx, of.name(), r, true);
        // (The one that is chosen already shows itself again.)
        if picked || of == duo && widgets::pressed(&resp) {
            pressed = Some(of);
        }
        let turn = FIRST + i as f64 * EACH;
        let waits = told.played < turn;
        if waits && !told.still {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(turn - told.played));
        }
        // (Whole pixels: what is as sharp as the mark in the sidebar.)
        let ppp = ctx.pixels_per_point();
        let size = n4n0_logo::size_for_width(MARK);
        let corner = pos2(r.center().x - size.x * 0.5, r.top() + 57.0 - size.y * 0.5);
        let mark = Rect::from_min_size(pos2((corner.x * ppp).round() / ppp, (corner.y * ppp).round() / ppp), size);
        let over = resp.hover_pos().filter(|_| told.live);
        marks[i].show(&ui.painter().with_clip_rect(r.intersect(ui.clip_rect())), mark, of, Now { over, still: told.still, waits });
        let ink = if of == duo { theme::fg() } else { theme::fg_2() };
        widgets::text(ui.painter(), pos2(r.center().x, r.bottom() - 17.0), Align2::CENTER_CENTER, &Txt::new(of.name(), 12.5).weight(weight::MEDIUM).color(ink));
        cells.push(resp);
    }
    if told.enters {
        if let Some(i) = Duo::ALL.iter().position(|d| *d == duo) {
            cells[i].request_focus();
        }
    }
    // The arrows go from one to the next and choose it, as in any group of which one is chosen.
    let Some(at) = cells.iter().position(Response::has_focus) else { return pressed };
    ui.memory_mut(|m| m.set_focus_lock_filter(cells[at].id, EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() }));
    let step = |i: &mut egui::InputState| {
        let mut to = at as isize;
        for (key, by) in [(Key::ArrowRight, 1), (Key::ArrowLeft, -1), (Key::ArrowDown, COLUMNS as isize), (Key::ArrowUp, -(COLUMNS as isize))] {
            if i.consume_key(Modifiers::NONE, key) {
                to += by;
            }
        }
        to.rem_euclid(Duo::ALL.len() as isize) as usize
    };
    let to = ui.input_mut(step);
    if to != at {
        cells[to].request_focus();
        marks[to].open();
        ctx.request_repaint();
        pressed = Some(Duo::ALL[to]);
    }
    pressed
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, PointerButton, Pos2, RawInput};
    use orbiters_core::appearance::LogoAnimation;

    /// The settings know them by the same ids as the painter does.
    #[test]
    fn the_settings_and_the_painter_know_the_same_ones() {
        for logo in [LogoAnimation::Departures, LogoAnimation::CityBlock, LogoAnimation::InOneGo, LogoAnimation::Typed] {
            assert_eq!(chosen(&AppearanceSettings { logo: Some(logo), ..Default::default() }).id(), logo.id());
        }
        assert_eq!(chosen(&AppearanceSettings::default()), Duo::Typed);
        for duo in Duo::ALL {
            assert!(serde_json::from_value::<LogoAnimation>(duo.id().into()).is_ok(), "{duo:?}");
        }
    }

    const LOGO: Rect = Rect { min: pos2(24.0, 60.0), max: pos2(180.0, 92.0) };

    struct Bench {
        ctx: Context,
        menu: LogoMenu,
        a: AppearanceSettings,
        time: f64,
        shown: Vec<Duo>,
        still: bool,
        delay: std::time::Duration,
    }

    impl Bench {
        fn new() -> Self {
            let ctx = Context::default();
            orbiters_ui::install(&ctx);
            widgets::watch_controls();
            Self { ctx, menu: LogoMenu::default(), a: AppearanceSettings::default(), time: 0.0, shown: Vec::new(), still: false, delay: Default::default() }
        }

        fn frame(&mut self, events: Vec<Event>) {
            self.time += 1.0 / 60.0;
            let input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 820.0))), time: Some(self.time), events, ..Default::default() };
            let (menu, a, shown, still) = (&mut self.menu, &self.a, &mut self.shown, self.still);
            let mut out = self.ctx.run_ui(input, |ui| {
                let resp = ui.interact(LOGO, Id::unique("test-logo"), Sense::click());
                if widgets::activated(&resp) {
                    menu.pressed(&resp);
                }
                if menu.show(ui.ctx(), &crate::screenshot::Still, a, still) {
                    shown.push(menu.duo(a));
                }
            });
            out.textures_delta.clear();
            self.delay = out.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
        }

        fn press(&mut self, at: Pos2) {
            let button = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            self.frame(vec![Event::PointerMoved(at)]);
            self.frame(vec![button(true)]);
            self.frame(vec![button(false)]);
        }

        fn key(&mut self, key: Key) {
            for pressed in [true, false] {
                self.frame(vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE }]);
            }
        }

        fn pass(&mut self, seconds: f32) {
            (0..(seconds * 60.0) as usize).for_each(|_| self.frame(Vec::new()));
        }

        fn cell(&self, duo: Duo) -> Pos2 {
            widgets::control(&self.ctx, duo.name()).unwrap_or_else(|| panic!("{duo:?} is not drawn")).0.center()
        }

        fn kept(&self) -> Vec<serde_json::Value> {
            let all = crate::screenshot::STILL_PATCHES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            all.iter().filter_map(|p| p["appearance"].get("logo").cloned()).collect()
        }
    }

    /// Pressing the mark opens the grid; pressing one chooses it, at once and for good, and the grid stays; Escape, a press elsewhere
    /// and the mark again close it. (One test: what is kept is told to one list.)
    #[test]
    fn the_grid_chooses_keeps_and_closes() {
        let mut b = Bench::new();
        b.press(LOGO.center());
        assert!(b.menu.is_open());
        b.pass(0.6);
        let before = b.kept().len();
        b.press(b.cell(Duo::CityBlock));
        assert_eq!(b.shown, [Duo::CityBlock], "chosen once, and the mark shows it at once");
        assert_eq!(b.kept()[before..], [serde_json::json!("city_block")]);
        assert!(b.menu.is_open(), "another can be tried");
        // The settings are heard back; pressed again it only shows itself.
        b.a.logo = Some(LogoAnimation::CityBlock);
        b.pass(0.2);
        b.press(b.cell(Duo::CityBlock));
        assert_eq!((b.shown.len(), b.kept().len()), (2, before + 1));
        // Changed elsewhere (another of the person's computers): that is what shows.
        b.a.logo = Some(LogoAnimation::Departures);
        assert_eq!(b.menu.duo(&b.a), Duo::Departures);

        b.key(Key::Escape);
        assert!(!b.menu.is_open(), "Escape");
        b.pass(1.0);
        assert!(b.menu.open.is_none(), "gone");
        for elsewhere in [pos2(900.0, 700.0), LOGO.center()] {
            b.press(LOGO.center());
            b.pass(0.5);
            assert!(b.menu.is_open());
            b.press(elsewhere);
            assert!(!b.menu.is_open(), "a press at {elsewhere:?}");
            b.pass(1.0);
        }

        // With the keys: opened on the one chosen, the arrows choose, and what opened it has the keys again.
        let logo = Id::unique("test-logo");
        b.ctx.memory_mut(|m| m.request_focus(logo));
        b.frame(Vec::new());
        b.key(Key::Enter);
        assert!(b.menu.is_open());
        b.pass(0.3);
        let before = b.kept().len();
        b.key(Key::ArrowLeft);
        assert_eq!(b.kept()[before..], [serde_json::json!("typed")], "left of Departures");
        b.a.logo = Some(LogoAnimation::Typed);
        b.pass(0.1);
        b.key(Key::ArrowDown);
        assert_eq!(b.kept()[before + 1..], [serde_json::json!("city_block")]);
        b.key(Key::Escape);
        b.pass(1.0);
        assert!(b.menu.open.is_none());
        assert_eq!(b.ctx.memory(|m| m.focused()), Some(logo));
    }

    /// Asked for by the row in Settings, it opens out of that row's button. Its openings played, the grid asks for no frame; with less motion
    /// none of them moves.
    #[test]
    fn it_opens_for_settings_and_comes_to_rest() {
        for still in [false, true] {
            let mut b = Bench::new();
            b.still = still;
            b.frame(Vec::new());
            b.ctx.data_mut(|d| d.insert_temp(asked_id(), Asked { anchor: LOGO, by: Id::unique("a-button") }));
            b.pass(0.5);
            assert!(b.menu.is_open());
            assert_eq!(b.menu.open.as_ref().unwrap().marks.iter().any(Player::is_playing), !still);
            b.pass(3.5);
            assert!(!b.menu.open.as_ref().unwrap().marks.iter().any(Player::is_playing));
            assert!(b.delay > std::time::Duration::from_millis(200), "still asks for frames: {:?}", b.delay);
        }
    }
}
