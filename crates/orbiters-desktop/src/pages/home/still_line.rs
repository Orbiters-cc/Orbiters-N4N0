//! The avatar on Home stands still: said in one line under its feet, with the way out beside it (batch 1292). People took it for broken,
//! and the reason was written only in the gallery of animations.
//!
//! Every reason it does not move as it should, and where that is said:
//! - the system asks for less motion (Windows' Animation effects, a Mac's Reduce motion), Reduce motion of N4N0's own, a battery being
//!   saved: here;
//! - a game runs, or the headset wears it: its picture stands there, with [`super::figure::RESTS`] or [`super::figure::WORN`] and the
//!   switch that shows it all the same;
//! - it is being read, comes from another computer, has no project here or cannot be read: its card says so ([`super::elsewhere_line`],
//!   [`super::wearing`]);
//! - on a battery, in a window behind another or left alone for a while it moves with half the pictures, evenly: nothing to say;
//! - the window is too small, the look is Optimized, or it is switched off in Settings: there is no avatar to say it under.

use super::super::{Cx, Go};
use super::figure;
use crate::home_character::view::Lane;
use crate::state::Snapshot;
use egui::{pos2, vec2, Id, Rect, Ui};
use orbiters_core::settings::{HomeSettings, StillBy};
use orbiters_i18n::{mark, tr};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, Size, Variant};
use orbiters_ui::{icons, paint};

pub const WINDOWS: &str = mark("Animations are off in Windows");
pub const MAC: &str = mark("Animations are reduced on this Mac");
pub const HERE: &str = mark("Animations are reduced in Settings");
pub const BATTERY: &str = mark("Animations pause to save your battery");
pub const ANYWAY: &str = mark("Play them here anyway");
pub const STAND: &str = mark("Stand still");
const WINDOWS_SETTINGS: &str = mark("Windows settings");
const MAC_SETTINGS: &str = mark("Mac settings");
const OUR_SETTINGS: &str = mark("Open Settings");
const NOT_OPENED: &str = mark("Those settings could not open.");
/// In the gallery of animations, as [`figure::STILL_WINDOWS`].
const STILL_MAC: &str = mark("Your avatar stands still because Reduce motion is on in macOS.");
const STILL_BATTERY: &str = mark("Your avatar stands still while your computer saves its battery.");

/// What keeps it still.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Here,
    Windows,
    Mac,
    Battery,
}

impl Why {
    pub fn line(self) -> &'static str {
        match self {
            Why::Here => HERE,
            Why::Windows => WINDOWS,
            Why::Mac => MAC,
            Why::Battery => BATTERY,
        }
    }
    /// The same as a sentence about the avatar, for the gallery.
    pub fn sentence(self) -> &'static str {
        match self {
            Why::Here => figure::STILL_HERE,
            Why::Windows => figure::STILL_WINDOWS,
            Why::Mac => STILL_MAC,
            Why::Battery => STILL_BATTERY,
        }
    }
    /// The button that leads to the switch itself; a battery is charged, not switched.
    fn settings(self) -> Option<&'static str> {
        match self {
            Why::Here => Some(OUR_SETTINGS),
            Why::Windows => Some(WINDOWS_SETTINGS),
            Why::Mac => Some(MAC_SETTINGS),
            Why::Battery => None,
        }
    }
    fn of(self, by: &StillBy) -> bool {
        match self {
            Why::Here => by.here,
            Why::Windows | Why::Mac => by.system,
            Why::Battery => by.battery,
        }
    }
    fn only(self) -> StillBy {
        StillBy { here: self == Why::Here, system: matches!(self, Why::Windows | Why::Mac), battery: self == Why::Battery }
    }
}

/// What asks for less motion right now, on which system.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Facts {
    pub by: StillBy,
    pub mac: bool,
}

impl Facts {
    /// The first of them, whatever the person chose since.
    pub fn first(&self) -> Option<Why> {
        [Why::Here, if self.mac { Why::Mac } else { Why::Windows }, Why::Battery].into_iter().find(|w| w.of(&self.by))
    }
    /// What keeps the avatar on Home still: the first the person did not wave aside for it.
    pub fn holds(&self, home: &HomeSettings) -> Option<Why> {
        let (by, not) = (self.by, home.moves_anyway);
        Facts { by: StillBy { here: by.here && !not.here, system: by.system && !not.system, battery: by.battery && !not.battery }, mac: self.mac }.first()
    }
}

fn staged_id() -> Id {
    Id::unique("home-still-facts")
}

/// These hold, whatever this computer asks for (the screenshot review).
pub fn stage(ctx: &egui::Context, facts: Facts) {
    ctx.data_mut(|d| d.insert_temp(staged_id(), facts));
}

pub fn facts(ctx: &egui::Context, snap: &Snapshot) -> Facts {
    ctx.data(|d| d.get_temp(staged_id())).unwrap_or_else(|| Facts {
        by: StillBy { here: snap.settings.reduce_motion, system: crate::appearance::system_reduces_motion(), battery: crate::power::now().1 },
        mac: cfg!(target_os = "macos"),
    })
}

/// How the avatar on Home may move ([`crate::home_character::view::Window`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moves {
    pub still: bool,
    pub paused: bool,
    pub sparing: bool,
}

/// `seen`: the window shows; `on_battery`: the computer runs on its battery.
pub fn moves(snap: &Snapshot, facts: &Facts, seen: bool, on_battery: bool) -> Moves {
    let why = facts.holds(&snap.settings.home);
    // (Wanted beside the game all the same: it moves with half the pictures.)
    let forced = snap.settings.home.force_show;
    Moves {
        still: matches!(why, Some(Why::Here | Why::Windows | Why::Mac)),
        paused: why == Some(Why::Battery) || !seen || (snap.vrchat.running && snap.steamvr.running && !forced),
        sparing: on_battery || (snap.vrchat.running && forced),
    }
}

/// The settings with which it moves although `facts` hold, or stands still again for them.
fn anyway(facts: &Facts, on: bool) -> serde_json::Value {
    serde_json::json!({ "home": { "moves_anyway": those(&facts.by, on) } })
}

/// The settings with which the line about `why` stays away.
fn away(why: Why) -> serde_json::Value {
    serde_json::json!({ "home": { "still_told": those(&why.only(), true) } })
}

fn those(by: &StillBy, on: bool) -> serde_json::Value {
    let of = [("here", by.here), ("system", by.system), ("battery", by.battery)];
    serde_json::Value::Object(of.into_iter().filter(|(_, holds)| *holds).map(|(name, _)| (name.to_string(), on.into())).collect())
}

/// Its animations play although less motion is asked for (`on`), or it stands still for it again.
pub fn set_anyway(cx: &Cx, facts: &Facts, on: bool) {
    cx.ctl.patch_settings(anyway(facts, on));
}

/// Over the line, between its rows, and its button to close it.
const TOP: f32 = 6.0;
const GAP: f32 = 5.0;
const CLOSE: f32 = 22.0;
const ROW: f32 = 28.0;

/// The line under the feet, as it comes and goes.
#[derive(Default)]
pub struct State {
    said: Option<Why>,
    /// How tall all of it is, and how much of that is there (0 to 1).
    height: f32,
    up: f32,
    live: bool,
    /// Where it begins and how wide it is: measured once, so that its rows fold as its height was counted.
    across: (f32, f32),
}

impl State {
    /// Once a frame, before the avatar is drawn: how much higher it stands for the line to have its place under it. `there`: it stands
    /// there itself, not its picture. `page`: where the page begins (the lane reaches under the side menu).
    pub fn follow(&mut self, ui: &Ui, snap: &Snapshot, lane: Lane, page: f32, there: bool) -> f32 {
        let home = &snap.settings.home;
        self.across = across(page, lane);
        let why = facts(ui.ctx(), snap).holds(home).filter(|w| there && !w.of(&home.still_told));
        if let Some(why) = why {
            self.said = Some(why);
            let wide = self.across.1;
            let rows = if one_row(ui, why, wide) || why.settings().is_none() { ROW } else { 2.0 * ROW + 2.0 };
            self.height = TOP + words(ui, why, wide).size().y + GAP + rows + 2.0;
        }
        self.live = why.is_some();
        self.up = anim::toggle(ui.ctx(), Id::unique("home-still-line"), self.live, Spring::SOFT).clamp(0.0, 1.0);
        if self.up < 0.004 {
            self.said = None;
        }
        self.lift()
    }

    pub fn lift(&self) -> f32 {
        if self.said.is_some() { (self.height * self.up).round() } else { 0.0 }
    }

    /// Under the feet in `lane` (raised by [`State::lift`]).
    pub fn show(&self, ui: &mut Ui, cx: &mut Cx, lane: Lane, shown: f32) {
        let Some(why) = self.said else { return };
        let ctx = ui.ctx().clone();
        let (left, wide) = self.across;
        let rect = Rect::from_min_size(pos2(left, lane.floor + TOP), vec2(wide, self.height - TOP));
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt("home-still-line"));
        ui.multiply_opacity(shown * self.up * self.up);
        let line = words(&ui, why, wide);
        let (said, mid) = (line.size(), left + wide * 0.5);
        let from = mid - (said.x + CLOSE) * 0.5;
        if !orbiters_ui::retro::on() {
            paint::shadow(ui.painter(), Rect::from_min_size(pos2(from, rect.top() + 2.0), vec2(said.x, said.y - 4.0)), 6.0, egui::Vec2::ZERO, 16.0, 2.0, theme::black(0.5));
        }
        ui.painter().galley(pos2(from + said.x * 0.5, rect.top()), line, theme::fg());
        let close = Rect::from_center_size(pos2(from + said.x + CLOSE * 0.5 + 2.0, rect.top() + 8.0), vec2(CLOSE, CLOSE));
        let closed = widgets::activated(&widgets::IconButton::new(icons::X, mark("Close")).size(CLOSE, 10.0).id_salt("home-still-close").show_at(&mut ui, close));
        let row = rect.top() + said.y + GAP;
        let (play, settings) = (play(), settings(why));
        let (play_w, settings_w) = (play.desired_width(&ui).min(wide), settings.as_ref().map(|b| b.desired_width(&ui).min(wide)));
        let beside = one_row(&ui, why, wide);
        // (Right under the avatar, as the button below them, wherever they fit there.)
        let start = |w: f32| ((lane.left + lane.right - w) * 0.5).clamp(left, (left + wide - w).max(left));
        let first = start(if beside { play_w + GAP + settings_w.unwrap_or(0.0) } else { play_w });
        let played = widgets::activated(&play.show_at(&mut ui, Rect::from_min_size(pos2(first, row), vec2(play_w, ROW))));
        let mut opened = false;
        if let Some((b, w)) = settings.zip(settings_w) {
            let at = if beside { pos2(first + play_w + GAP, row) } else { pos2(start(w), row + ROW + 2.0) };
            opened = widgets::activated(&b.show_at(&mut ui, Rect::from_min_size(at, vec2(w, ROW))));
        }
        // (While it goes, nothing of it is pressed any more.)
        if !self.live {
            return;
        }
        if closed {
            cx.ctl.patch_settings(away(why));
        } else if played {
            set_anyway(cx, &facts(&ctx, cx.snap), true);
        } else if opened && why == Why::Here {
            cx.go = Some(Go::Settings("app.reduce-motion"));
        } else if opened && !crate::controller::open_motion_settings() {
            cx.toasts.push(&ctx, orbiters_ui::toast::Kind::Error, tr(NOT_OPENED));
        }
        if closed || played {
            ctx.request_repaint();
        }
    }
}

/// Where the lane's part on the `page` begins, and how wide it is.
fn across(page: f32, lane: Lane) -> (f32, f32) {
    let left = lane.left.max(page) + 4.0;
    (left, (lane.right - 4.0 - left).max(80.0))
}

fn words(ui: &Ui, why: Why, wide: f32) -> std::sync::Arc<egui::Galley> {
    let txt = Txt::new(tr(why.line()), 12.5).weight(weight::MEDIUM);
    let mut job = egui::text::LayoutJob::single_section(txt.text.clone(), txt.format());
    job.wrap = egui::text::TextWrapping { max_width: wide - CLOSE - 2.0, max_rows: 2, ..Default::default() };
    job.halign = egui::Align::Center;
    ui.painter().layout_job(job)
}

fn play() -> Button<'static> {
    Button::new(tr(ANYWAY)).icon(icons::PLAY).variant(Variant::Secondary).size(Size::Sm).id_salt("home-still-play")
}

fn settings(why: Why) -> Option<Button<'static>> {
    why.settings().map(|words| Button::new(tr(words)).variant(Variant::Ghost).size(Size::Sm).id_salt("home-still-settings"))
}

/// Both buttons stand side by side.
fn one_row(ui: &Ui, why: Why, wide: f32) -> bool {
    settings(why).is_some_and(|b| play().desired_width(ui) + GAP + b.desired_width(ui) <= wide)
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_core::settings::Settings;

    fn by(here: bool, system: bool, battery: bool) -> Facts {
        Facts { by: StillBy { here, system, battery }, mac: false }
    }

    /// Windows' animation effects off, and nobody asked: it stands still, and says so. Pressed, it moves, and stays so; the wish of
    /// another switch, made later, holds again.
    #[test]
    fn it_stands_still_for_a_wish_until_the_person_says_otherwise() {
        let (mut snap, windows) = (Snapshot::new(Settings::default()), by(false, true, false));
        let moving = Moves { still: false, paused: false, sparing: false };
        assert_eq!((moves(&snap, &by(false, false, false), true, false), Facts::default().holds(&snap.settings.home)), (moving, None));
        assert_eq!((moves(&snap, &windows, true, false).still, windows.holds(&snap.settings.home)), (true, Some(Why::Windows)));
        assert_eq!(Facts { mac: true, ..windows }.first(), Some(Why::Mac));
        snap.settings = snap.settings.patched(&anyway(&windows, true)).0.into();
        assert_eq!(moves(&snap, &windows, true, false), moving);
        assert_eq!(windows.first(), Some(Why::Windows), "the gallery still knows of it");
        assert_eq!(by(true, true, false).holds(&snap.settings.home), Some(Why::Here));
        snap.settings = snap.settings.patched(&anyway(&windows, false)).0.into();
        assert!(moves(&snap, &windows, true, false).still);
        // All that hold are waved aside by one press.
        snap.settings = Settings::default().patched(&anyway(&by(true, true, true), true)).0.into();
        assert_eq!(moves(&snap, &by(true, true, true), true, false), moving);
    }

    #[test]
    fn a_battery_being_saved_pauses_it_and_a_game_beside_it_as_before() {
        let (mut snap, saving) = (Snapshot::new(Settings::default()), by(false, false, true));
        assert_eq!(moves(&snap, &saving, true, true), Moves { still: false, paused: true, sparing: true });
        snap.settings = snap.settings.patched(&anyway(&saving, true)).0.into();
        assert_eq!(moves(&snap, &saving, true, true), Moves { still: false, paused: false, sparing: true });
        assert!(moves(&snap, &saving, false, true).paused, "nobody sees it");
        (snap.vrchat.running, snap.steamvr.running) = (true, true);
        assert!(moves(&snap, &Facts::default(), true, false).paused);
    }

    /// The line takes its place only while there is a reason and an avatar; closed, it stays away for that reason alone.
    #[test]
    fn the_line_is_there_for_a_reason_and_stays_closed() {
        let lane = Lane { left: 216.0, right: 448.0, floor: 738.0, height: 600.0 };
        let lift = |snap: &Snapshot, facts: Facts, there: bool| {
            let ctx = egui::Context::default();
            orbiters_ui::install(&ctx);
            stage(&ctx, facts);
            anim::set_at_rest(&ctx, true);
            let mut lift = 0.0;
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| lift = State::default().follow(ui, snap, lane, 232.0, there));
            output.textures_delta.clear();
            lift
        };
        let mut snap = Snapshot::new(Settings::default());
        assert_eq!(lift(&snap, Facts::default(), true), 0.0);
        assert_eq!(lift(&snap, by(false, true, false), false), 0.0, "its picture stands there, which says why itself");
        let (windows, battery) = (lift(&snap, by(false, true, false), true), lift(&snap, by(false, false, true), true));
        assert!((60.0..=110.0).contains(&windows) && (40.0..windows).contains(&battery), "{windows} {battery}");
        snap.settings = snap.settings.patched(&away(Why::Windows)).0.into();
        assert_eq!(lift(&snap, by(false, true, false), true), 0.0);
        assert!(lift(&snap, by(false, false, true), true) > 0.0);
    }
}
