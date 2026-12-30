//! The worn avatar on Home (batch 1252), its place on the page: the free column between the side menu and Home's content
//! ([`place`]), its name over its head ([`called`]), "Change animation" under its feet ([`controls`]), and the gallery of the
//! animations at its right, over the content ([`gallery`]). The character itself is `crate::home_character`'s.
//!
//! The content moves aside only once the character is there, with a short move, and back when it goes: until then, and wherever
//! the content would have too little room, Home is as it is without one.

use super::super::Cx;
use super::bar::{self, Part};
use super::clothes;
use super::counted;
use super::own::{self, Kind};
use super::still_line;
use crate::home_character::view::{Ground, Lane};
use crate::home_character::Host;
use egui::{pos2, vec2, Align2, Color32, CursorIcon, Id, Key, Modifiers, Order, Rect, Sense, Ui};
use orbiters_character::ANIMATIONS;
use orbiters_i18n::{mark, tr};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{Button, Size, Variant};
use orbiters_ui::{icons, paint, widgets};

/// The lane at the page height it was drawn for, and that height.
const LANE_W: f32 = 239.0;
const DRAWN_AT: f32 = 846.0;
/// How far under the side menu's right edge the lane begins (the menu's own margin there is free).
const UNDER_MENU: f32 = 16.0;
/// From the ground to the window's foot: the bar stands there, and what an animation adds under it.
const UNDER_FEET: f32 = 98.0;
/// From where it stands to the bar: its toes come forward, and so lower.
const TOES: f32 = 17.0;
const SWITCH_ROW: f32 = 34.0;
/// The avatar's name stands over its ears, which go this much of its height over the head, and never nearer to the page's top.
const EARS: f32 = 0.11;
const UNDER_TOP: f32 = 14.0;
/// The character's height, of the page's.
const TALL: f32 = 0.74;
/// The content's margin without a character.
const MARGIN: f32 = 32.0;
/// The narrowest Home's content gets beside it, and the lowest page it stands on.
const CONTENT_MIN: f32 = 430.0;
const PAGE_MIN_H: f32 = 540.0;

pub const CHANGE: &str = mark("Change animation");
/// The bar's short words, and what its switch does in full.
const ANIMATION: &str = mark("Animation");
const DESKTOP: &str = mark("Desktop");
pub const DESKTOP_SAYS: &str = mark("Let your avatar out on your desktop");
/// Said where it is let out, and in its menu there: what it does beside a game.
pub const BESIDE_A_GAME: &str = mark("While a game runs, it stays on the taskbar and leaves your windows and mouse alone.");
/// It can go out on the desktop here (`crate::buddy`).
const ON_DESKTOP: bool = cfg!(windows);
pub const EACH_TIME: &str = mark("A different one each time N4N0 opens");
pub const TITLE: &str = mark("How your avatar shows up");
/// Why it does not move, where that is wanted so: said where one chooses how it moves.
pub const STILL_WINDOWS: &str = mark("Your avatar stands still because Windows' animation effects are off.");
pub const STILL_HERE: &str = mark("Your avatar stands still because Reduce motion is on in Settings.");
pub const RESTS: &str = mark("Resting while VRChat runs");
pub const WORN: &str = mark("In your headset");
pub const AWAY: &str = mark("Out on your desktop");
/// The tip of what waits for it to be home.
pub const OUT_RESTS: &str = mark("Bring your avatar home to change this.");
pub const FELL: &str = mark("An error brought your avatar back home.");
pub const FORCE: &str = mark("Force show");
pub const FORCE_SAYS: &str = mark("Shows your avatar here while VRChat runs too. It takes a little of your graphics card.");

/// An animation's name.
pub fn name(id: &str) -> &'static str {
    match id {
        "five-more-minutes" => tr("Five more minutes"),
        "nose-boop" => tr("Nose boop"),
        "too-cool" => tr("Too cool"),
        "window-seat" => tr("Window seat"),
        "stroll-in" => tr("Stroll in"),
        "arcane-summon" => tr("Arcane summon"),
        "glitch-warp" => tr("Glitch warp"),
        "best-friend" => tr("Best friend"),
        "hello-in-there" => tr("Hello in there"),
        "rainy-day" => tr("Rainy day"),
        "first-sip" => tr("First sip"),
        "eyes-on-phone" => tr("Eyes on the phone"),
        "snow-nose" => tr("Snow on the nose"),
        "pond-angler" => tr("Gone fishing"),
        "cloud-nap" => tr("Cloud nap"),
        "magic-hat" => tr("Magic hat"),
        "broom-ride" => tr("Broom ride"),
        "fresh-bread" => tr("Frenchy"),
        "red-dot" => tr("Red dot"),
        "bit-crooked" => tr("Bit crooked"),
        _ => tr("Headphones on"),
    }
}

fn glyph(id: &str) -> &'static str {
    match id {
        "five-more-minutes" => icons::MOON_STARS,
        "nose-boop" => icons::HAND_POINTING,
        "too-cool" => icons::SUNGLASSES,
        "window-seat" => icons::ARMCHAIR,
        "stroll-in" => icons::FOOTPRINTS,
        "arcane-summon" => icons::MAGIC_WAND,
        "glitch-warp" => icons::LIGHTNING,
        "best-friend" => icons::HEART,
        "hello-in-there" => icons::HAND_WAVING,
        "rainy-day" => icons::DROP,
        "first-sip" => icons::COFFEE,
        "eyes-on-phone" => icons::DEVICE_MOBILE,
        "snow-nose" => icons::SNOWFLAKE,
        "pond-angler" => icons::FISH,
        "cloud-nap" => icons::CLOUD,
        "magic-hat" => icons::RABBIT,
        "broom-ride" => icons::BROOM,
        "fresh-bread" => icons::BREAD,
        "red-dot" => icons::RECORD,
        "bit-crooked" => icons::RULER,
        _ => icons::HEADPHONES,
    }
}

/// Where the character stands on a page, and what Home makes of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub lane: Lane,
    /// How much further right the content begins.
    pub aside: f32,
    /// The friends column is its rail: beside the lane, the whole one would leave the content too little room.
    pub rail: bool,
}

impl Place {
    /// A little higher, so that one more row stands under its feet.
    pub fn over_switch(self) -> Self {
        self.raised(SWITCH_ROW)
    }
    /// `by` higher, its head where it was.
    pub fn raised(mut self, by: f32) -> Self {
        self.lane.floor -= by;
        self.lane.height -= by;
        self
    }
}

/// The place on `page` (Home's, from the side menu to the window's right edge), beside the friends (`friends`: they show); `None`
/// where Home's content would get too narrow, or the page is too low to stand on.
pub fn place(page: Rect, friends: bool) -> Option<Place> {
    use super::super::launcher::{side, Side, GAP};
    if page.height() < PAGE_MIN_H {
        return None;
    }
    // Taller, the character is larger, and its lane wider.
    let width = LANE_W * (page.height() / DRAWN_AT).clamp(0.78, 1.3);
    let left = page.left() - UNDER_MENU;
    let content = left + width;
    let room = |right: Side| page.right() - GAP - right.width() - 20.0 - content;
    let (rail, wide) = match (friends, side(page.width())) {
        (false, _) => (false, page.right() - MARGIN - content),
        (true, whole) if room(whole) >= CONTENT_MIN => (whole == Side::Rail, room(whole)),
        (true, _) => (true, room(Side::Rail)),
    };
    if wide < CONTENT_MIN {
        return None;
    }
    let floor = page.bottom() - UNDER_FEET;
    Some(Place { lane: Lane { left, right: content, floor, height: page.height() * TALL }, aside: content - page.left() - MARGIN, rail })
}

/// How far the content has moved aside for the character (0 to 1), this frame: at once on a visit, with a short move while Home
/// is looked at.
pub fn moved(ctx: &egui::Context, visit: u64, here: bool) -> f32 {
    anim::toggle(ctx, Id::unique(("home-lane", visit)), here, Spring::SOFT).clamp(0.0, 1.0)
}

/// What the window's background looks like, for the light on the character.
pub fn ground(_cx: &crate::state::Snapshot) -> Ground {
    Ground::default()
}

fn gallery_id() -> Id {
    Id::unique("home-animations")
}

/// The gallery is open (a look at the interface with it open).
pub fn open(ctx: &egui::Context, on: bool) {
    ctx.data_mut(|d| d.insert_temp(gallery_id(), on));
}

fn is_open(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(gallery_id())).unwrap_or(false)
}

/// What stands under its feet to press.
pub struct Buttons {
    pub change: Rect,
    /// Under the bar, where the animation that plays has something a person can make theirs.
    pub own: Option<(Kind, Rect)>,
    /// Where there is something to take off.
    pub clothes: Option<Rect>,
    /// Where all of it ends.
    pub bottom: f32,
}

/// A button under the bar. Whether it was pressed.
fn chip(ui: &Ui, rect: Rect, id: &str, glyph: &str, words: &Txt, on: bool) -> (egui::Response, bool) {
    let ctx = ui.ctx();
    let p = ui.painter();
    let resp = ui.interact(rect, Id::unique(id), Sense::click());
    let hover = anim::toggle(ctx, resp.id.with("hover"), resp.hovered() || resp.has_focus() || on, Spring::SNAPPY).clamp(0.0, 1.0);
    let r = Rect::from_center_size(rect.center(), rect.size() * orbiters_ui::morph::bounce(ctx, rect));
    let ink = theme::mix(theme::fg_2(), theme::fg(), hover);
    p.rect_filled(r, theme::radius(12.0), theme::mix(theme::alpha(theme::control(), 0.82), theme::ink_600(), hover));
    widgets::icon(p, pos2(r.left() + 16.0, r.center().y), glyph, 13.5, ink);
    widgets::text_truncated(p, pos2(r.left() + 28.0, r.center().y), Align2::LEFT_CENTER, &words.clone().color(ink), r.width() - 38.0);
    let pressed = widgets::activated(&resp);
    (resp.on_hover_cursor(CursorIcon::PointingHand), pressed)
}

/// Over it (`card`: its picture stands there instead): what the avatar is called. `top`: where the page's title bar ends.
pub fn called(ui: &mut Ui, lane: Lane, top: f32, card: bool, name: &str, shown: f32) {
    let name = name.trim();
    if name.is_empty() {
        return;
    }
    let left = lane.left.max(ui.clip_rect().left()) + 4.0;
    let most = lane.right - 4.0 - left;
    let title = Txt::new(name, 14.5).weight(weight::SEMIBOLD);
    let wide = widgets::text_size(ui, &title).x.min(most);
    let over = if card { portrait_at(lane).top() - 20.0 } else { lane.floor - lane.height * (1.0 + EARS) - 12.0 };
    let at = pos2(((lane.left + lane.right) * 0.5).max(left + wide * 0.5), over.max(top + UNDER_TOP));
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_center_size(at, vec2(wide, 20.0))).id_salt("home-figure-name"));
    ui.multiply_opacity(shown);
    let p = ui.painter();
    // It stands on whatever the background is: a soft shadow under it, no box.
    if !orbiters_ui::retro::on() {
        paint::shadow(p, Rect::from_center_size(at, vec2(wide, 10.0)), 5.0, egui::Vec2::ZERO, 16.0, 2.0, theme::black(0.55));
    }
    widgets::text_truncated(p, at, Align2::CENTER_CENTER, &title, most);
}

/// Under its feet: the bar ([`bar`]) with the other animations, the switch that lets it out on the desktop (Windows) and what it
/// wears; and where the animation shows something a person can make theirs (a drawing, a model), the button for that under it.
pub fn controls(ui: &mut Ui, cx: &Cx, host: &mut Host, own: &mut own::State, wears: &mut clothes::State, lane: Lane, shown: f32) -> Buttons {
    let ctx = ui.ctx().clone();
    let kind = Kind::of(host.playing(&cx.snap.settings.home)).filter(|_| !host.is_out());
    let mid = (lane.left + lane.right) * 0.5;
    // (The lane begins under the side menu; what stands here does not.)
    let left = lane.left.max(ui.clip_rect().left()) + 4.0;
    let most = lane.right - 4.0 - left;
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(pos2(left, lane.floor), vec2(most, UNDER_FEET))).id_salt("home-figure"));
    ui.multiply_opacity(shown);
    let (out, away) = (cx.snap.settings.home.on_desktop, host.is_out());
    let mut parts = vec![Part { id: "home-change-animation", glyph: icons::FILM_STRIP, word: tr(ANIMATION), says: tr(CHANGE), open: is_open(&ctx), switch: None, on: !away, rests: tr(OUT_RESTS) }];
    // (A stand-in stays at home.)
    if ON_DESKTOP && !host.is_blank() {
        parts.push(Part { id: "home-on-desktop", glyph: icons::DESKTOP, word: tr(DESKTOP), says: tr(DESKTOP_SAYS), open: false, switch: Some(out), on: true, rests: "" });
    }
    // (Its bar stays as it is while it is away.)
    if if away { host.could_be_dressed() } else { clothes::offers(host) } {
        parts.push(Part { id: "home-clothes-button", glyph: icons::T_SHIRT, word: tr(clothes::BUTTON), says: tr(clothes::SAYS), open: wears.is_open(), switch: None, on: !away, rests: tr(OUT_RESTS) });
    }
    let (whole, drawn) = bar::show(&mut ui, pos2(mid, lane.floor + TOES), left, most, &parts);
    let part = |id: &str| parts.iter().zip(&drawn).find(|(part, _)| part.id == id).map(|(_, drawn)| drawn);
    let change = part("home-change-animation").map_or(whole, |d| d.rect);
    if part("home-change-animation").is_some_and(|d| d.pressed) {
        open(&ctx, !is_open(&ctx));
    }
    if let Some(d) = part("home-on-desktop").filter(|_| !out) {
        let mouse = ctx.pointer_latest_pos().is_some_and(|m| d.rect.expand(NEARBY).contains(m));
        host.may_go(&ctx, cx.ctl, mouse || d.resp.has_focus());
        // (Under what it does; while it is out, over the bar.)
        d.resp.clone().on_hover_text(tr(BESIDE_A_GAME));
    }
    if part("home-on-desktop").is_some_and(|d| d.pressed) {
        cx.ctl.patch_settings(serde_json::json!({ "home": { "on_desktop": !out } }));
    }
    if part("home-clothes-button").is_some_and(|d| d.pressed) {
        if wears.is_open() {
            wears.close(host);
        } else {
            open(&ctx, false);
            own.close(host);
            wears.open();
        }
    }
    let add = kind.map(|kind| {
        let (word, full) = kind.words();
        let words = Txt::new(word, 12.0).weight(weight::MEDIUM);
        let wide = (widgets::text_size(&ui, &words).x + 42.0).min(most);
        let rect = Rect::from_min_size(pos2((whole.center().x - wide * 0.5).max(left), whole.bottom() + 5.0), vec2(wide, 24.0));
        widgets::note_control(&ctx, full, rect, true);
        let (resp, pressed) = chip(&ui, rect, "home-own-choice", kind.glyph(), &words, own.is_open());
        if pressed && own.is_open() {
            own.close(host);
        } else if pressed {
            own.open(kind, host);
        }
        if !own.is_open() {
            resp.on_hover_text(full);
        }
        (kind, rect)
    });
    let bottom = add.map_or(whole, |a| a.1).bottom();
    Buttons { change, own: add, clothes: part("home-clothes-button").map(|d| d.rect), bottom }
}

/// The mouse is by a part of the bar within so much of it.
const NEARBY: f32 = 28.0;

/// Its empty place, while it is out on the desktop: who is, and where, over where it stood; and `more` of that, small.
pub fn away(ui: &mut Ui, lane: Lane, name: &str, words: &str, more: &str, shown: f32) {
    let left = lane.left.max(ui.clip_rect().left()) + 4.0;
    let (mid, most) = ((left + lane.right - 4.0) * 0.5, lane.right - 4.0 - left);
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(pos2(left, lane.floor - 160.0), pos2(lane.right - 4.0, lane.floor))).id_salt("home-figure-away"));
    ui.multiply_opacity(shown);
    let p = ui.painter();
    let name = Some(name.trim()).filter(|n| !n.is_empty()).map(|n| Txt::new(n, 14.5).weight(weight::SEMIBOLD));
    let mut job = egui::text::LayoutJob::single_section(words.into(), Txt::new(words, 12.5).weight(weight::MEDIUM).format());
    job.wrap = egui::text::TextWrapping { max_width: most, max_rows: 2, ..Default::default() };
    job.halign = egui::Align::Center;
    let said = p.layout_job(job);
    let mut job = egui::text::LayoutJob::single_section(more.into(), Txt::new(more, 11.0).format());
    job.wrap = egui::text::TextWrapping { max_width: most, max_rows: 4, ..Default::default() };
    job.halign = egui::Align::Center;
    let more = (!more.is_empty()).then(|| p.layout_job(job));
    let under = more.as_ref().map_or(0.0, |m| m.size().y + 5.0);
    let top = lane.floor - 14.0 - under - said.size().y;
    if !orbiters_ui::retro::on() {
        let wide = said.size().x.max(more.as_ref().map_or(0.0, |m| m.size().x)).max(name.as_ref().map_or(0.0, |n| widgets::text_size(&ui, n).x)).min(most);
        let high = if name.is_some() { 24.0 } else { 0.0 };
        paint::shadow(p, Rect::from_min_max(pos2(mid - wide * 0.5, top - high + 4.0), pos2(mid + wide * 0.5, top + said.size().y + under - 2.0)), 6.0, egui::Vec2::ZERO, 16.0, 2.0, theme::black(0.5));
    }
    if let Some(more) = more {
        p.galley(pos2(mid, top + said.size().y + 5.0), more, theme::fg_2());
    }
    p.galley(pos2(mid, top), said, theme::fg_2());
    if let Some(name) = name {
        widgets::text_truncated(p, pos2(mid, top - 13.0), Align2::CENTER_CENTER, &name, most);
    }
}

fn portrait_at(lane: Lane) -> Rect {
    let mid = (lane.left + lane.right) * 0.5;
    let wide = (lane.right - lane.left - 44.0).clamp(96.0, 220.0);
    Rect::from_center_size(pos2(mid + UNDER_MENU * 0.5, lane.floor - lane.height * 0.5), vec2(wide, (wide * 0.75).round()))
}

/// The avatar's picture in its place, while it cannot stand there itself: a card where its chest would be. Answers where it ends.
pub fn portrait(ui: &mut Ui, lane: Lane, picture: &egui::TextureHandle, shown: f32) -> f32 {
    let rect = portrait_at(lane);
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt("home-figure-card"));
    ui.multiply_opacity(shown);
    let (p, round) = (ui.painter(), theme::squircle(18.0));
    widgets::panel(p, rect.expand(6.0), 24.0);
    paint::squircle_texture(p, rect, [round; 4], picture.id(), super::super::launcher::cover_uv(picture.size_vec2(), rect.size()), Color32::WHITE);
    rect.bottom() + 6.0
}

/// Close under it (`under`: where that ends), or under the feet of the picture of the figure: why it does not move. With what can be
/// pressed about it: whether it was. And where all of it ends.
pub fn waits(ui: &mut Ui, lane: Lane, under: Option<f32>, words: &str, press: Option<widgets::Button>, shown: f32) -> (bool, f32) {
    let left = lane.left.max(ui.clip_rect().left()) + 4.0;
    // (Its button stands further down.)
    let top = under.map_or(lane.floor + 2.0, |y| y + 8.0);
    let rect = Rect::from_min_max(pos2(left, top), pos2(lane.right - 4.0, top + if press.is_some() { 88.0 } else { 48.0 }));
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt("home-figure-waits"));
    ui.multiply_opacity(shown);
    let p = ui.painter();
    let mut job = egui::text::LayoutJob::single_section(words.into(), Txt::new(words, 12.5).weight(weight::MEDIUM).format());
    job.wrap = egui::text::TextWrapping { max_width: rect.width(), max_rows: 2, ..Default::default() };
    job.halign = egui::Align::Center;
    let galley = p.layout_job(job);
    let mid = (rect.left() + rect.right()) * 0.5;
    let at = pos2(mid, under.map_or(lane.floor + 24.0 - galley.size().y * 0.5, |_| top));
    let end = at.y + galley.size().y;
    if !orbiters_ui::retro::on() && !words.is_empty() {
        paint::shadow(p, Rect::from_center_size(at + vec2(0.0, galley.size().y * 0.5), vec2(galley.size().x, galley.size().y - 4.0)), 6.0, egui::Vec2::ZERO, 16.0, 2.0, theme::black(0.5));
    }
    p.galley(at, galley, theme::fg_2());
    let Some(b) = press else { return (false, end) };
    let wide = b.desired_width(&ui).min(rect.width());
    let at = Rect::from_min_size(pos2(mid - wide * 0.5, end + 8.0), vec2(wide, 28.0));
    (b.show_at(&mut ui, at).clicked(), at.bottom())
}

/// While a game runs, under everything else of it (from `top`): the switch that has it stand there all the same.
pub fn force(ui: &mut Ui, cx: &Cx, lane: Lane, top: f32, shown: f32) {
    const GAP: f32 = 8.0;
    let left = lane.left.max(ui.clip_rect().left()) + 4.0;
    let words = Txt::new(tr(FORCE), 12.5).weight(weight::MEDIUM).color(theme::fg_2());
    let said = widgets::text_size(ui, &words).x.min(lane.right - 4.0 - left - 48.0 - GAP);
    let wide = said + GAP + 48.0;
    let row = Rect::from_min_size(pos2(((lane.left + lane.right - wide) * 0.5).max(left), top), vec2(wide, 28.0));
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(row).id_salt("home-figure-force"));
    ui.multiply_opacity(shown);
    let p = ui.painter();
    if !orbiters_ui::retro::on() {
        paint::shadow(p, Rect::from_center_size(pos2(row.left() + said * 0.5, row.center().y), vec2(said, 12.0)), 6.0, egui::Vec2::ZERO, 16.0, 2.0, theme::black(0.5));
    }
    widgets::text_truncated(p, pos2(row.left(), row.center().y), Align2::LEFT_CENTER, &words, said);
    widgets::note_control(ui.ctx(), tr(FORCE), row, true);
    ui.interact(row, Id::unique("home-force-says"), Sense::hover()).on_hover_text(tr(FORCE_SAYS));
    let mut on = cx.snap.settings.home.force_show;
    let mut switch = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(pos2(row.right() - 48.0, row.top()), vec2(48.0, 28.0))));
    if widgets::toggle(&mut switch, "home-force-show", &mut on) {
        cx.ctl.patch_settings(serde_json::json!({ "home": { "force_show": on } }));
    }
}

const PAD: f32 = 20.0;
const CARD_GAP: f32 = 12.0;
/// A card is never narrower, nor needs to be wider: its picture is a figure's.
const CARD_MIN_W: f32 = 112.0;
const CARD_MAX_W: f32 = 200.0;
const HEAD: f32 = 40.0;
const FOOT: f32 = 48.0;
/// A line of a name, and what is round the names under the pictures.
const LINE_H: f32 = 17.0;
const NAME: f32 = 14.0;
/// Of a card's pictures, `home_character::stills::SIZE`.
const TALLER: f32 = 1.25;

/// The gallery's cards in a panel: how many side by side, one's size, and how much of all of them shows at once.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Cards {
    cols: usize,
    card: egui::Vec2,
    all: f32,
    shows: f32,
}

impl Cards {
    fn new(cols: usize, wide: f32, lines: usize, room: f32) -> Self {
        let card = vec2(wide.floor(), (wide * TALLER).floor() + NAME + lines.clamp(1, 2) as f32 * LINE_H);
        let rows = ANIMATIONS.len().div_ceil(cols) as f32;
        let all = rows * card.y + CARD_GAP * (rows - 1.0);
        Self { cols, card, all, shows: all.min(room) }
    }
    /// The whole panel's height with them.
    fn height(&self) -> f32 {
        2.0 * PAD + HEAD + FOOT + self.shows
    }
    fn width(&self) -> f32 {
        2.0 * PAD + self.cols as f32 * (self.card.x + CARD_GAP) - CARD_GAP
    }
}

/// The cards in a panel at most `width` wide on a page `height` tall; `lines`: how many lines the longest of their names takes in a
/// width. The largest with which all of them show at once; where there is too little room for that, as many side by side as there
/// can be, and they scroll.
fn cards(width: f32, height: f32, lines: impl Fn(f32) -> usize) -> Cards {
    let room = height - 2.0 * PAD - HEAD - FOOT;
    let wide = |cols: usize| ((width - 2.0 * PAD + CARD_GAP) / cols as f32 - CARD_GAP).min(CARD_MAX_W);
    let lines = |wide: f32| lines(wide - 14.0).clamp(1, 2);
    let most = (2..=8).take_while(|c| wide(*c) >= CARD_MIN_W).last().unwrap_or(2);
    // (Never one alone in the last row. Of two as wide the one with fewer beside each other.)
    let all_at_once = (4..=most).rev().filter(|c| ANIMATIONS.len() % c != 1).filter_map(|cols| {
        let rows = ANIMATIONS.len().div_ceil(cols) as f32;
        let tall = ((room - CARD_GAP * (rows - 1.0)) / rows).floor();
        let fits = |lines: usize| wide(cols).min((tall - NAME - lines as f32 * LINE_H) / TALLER);
        // A narrower one may fold a name that a wider one does not.
        let one = fits(1);
        let (w, n) = if lines(one) == 1 { (one, 1) } else { (fits(2), 2) };
        (w >= CARD_MIN_W).then(|| Cards::new(cols, w, n, room))
    });
    all_at_once.max_by(|a, b| a.card.x.total_cmp(&b.card.x)).unwrap_or_else(|| Cards::new(most, wide(most), lines(wide(most)), room))
}

/// A name under its picture, in the middle of `width`, folded into two lines where it has to be: between words, for which a long one
/// is written a little smaller.
fn folded(p: &egui::Painter, name: &str, width: f32) -> std::sync::Arc<egui::Galley> {
    let write = |text: &str, size: f32| Txt::new(text, size).weight(weight::SEMIBOLD).tracking(-0.01);
    let longest = |size: f32| name.split_whitespace().map(|w| p.layout_job(egui::text::LayoutJob::single_section(w.into(), write(w, size).format())).size().x).fold(0.0, f32::max);
    let size = [13.0, 12.0, 11.0].into_iter().find(|s| longest(*s) <= width).unwrap_or(10.5);
    let txt = write(name, size);
    let mut job = egui::text::LayoutJob::single_section(txt.text.clone(), txt.format());
    job.wrap = egui::text::TextWrapping { max_width: width, max_rows: 2, ..Default::default() };
    job.halign = egui::Align::Center;
    p.layout_job(job)
}

/// The background as it was seen, and its part behind the character as a texture.
type Behind = (std::sync::Arc<orbiters_ui::surroundings::Picture>, egui::TextureHandle);

/// The window's background where the character stands, a few pixels large, as the ground its pictures stand on.
fn behind(ctx: &egui::Context, lane: Lane) -> Option<egui::TextureHandle> {
    let seen = orbiters_ui::surroundings::seen(ctx).filter(|p| p.width > 1 && p.height > 1 && p.pixels.len() == p.width * p.height)?;
    let id = gallery_id().with("behind");
    let kept: Option<Behind> = ctx.data(|d| d.get_temp(id));
    if let Some((_, texture)) = kept.as_ref().filter(|k| std::sync::Arc::ptr_eq(&k.0, &seen)) {
        return Some(texture.clone());
    }
    let [x0, y0, x1, y1] = seen.area;
    let across = |x: f32| (((x - x0) / (x1 - x0).max(1.0) * seen.width as f32) as usize).min(seen.width - 1);
    let down = |y: f32| (((y - y0) / (y1 - y0).max(1.0) * seen.height as f32) as usize).min(seen.height - 1);
    let (left, right, top, bottom) = (across(lane.left), across(lane.right), down(lane.floor - lane.height), down(lane.floor));
    let size = [right.max(left) - left + 1, bottom.max(top) - top + 1];
    let pixels = (top..top + size[1]).flat_map(|y| (left..left + size[0]).map(move |x| (x, y))).map(|(x, y)| {
        let [r, g, b, _] = seen.pixels[y * seen.width + x];
        Color32::from_rgb(r, g, b)
    });
    let image = egui::ColorImage::new(size, pixels.collect());
    let texture = match kept {
        Some((_, mut t)) => {
            t.set(image, egui::TextureOptions::LINEAR);
            t
        }
        None => ctx.load_texture("home-stills-ground", image, egui::TextureOptions::LINEAR),
    };
    ctx.data_mut(|d| d.insert_temp::<Behind>(id, (seen, texture.clone())));
    Some(texture)
}

/// Why the avatar stands still, or could, under the gallery's title, folded where it has to be.
fn why_still(p: &egui::Painter, words: &str, width: f32) -> std::sync::Arc<egui::Galley> {
    let txt = Txt::new(words, 13.0).color(theme::fg_2());
    let mut job = egui::text::LayoutJob::single_section(txt.text.clone(), txt.format());
    job.wrap = egui::text::TextWrapping { max_width: width, max_rows: 3, ..Default::default() };
    p.layout_job(job)
}

/// The card the arrow keys go to from `at`, `cols` side by side.
fn step(at: usize, cols: usize, key: Key) -> usize {
    let n = ANIMATIONS.len();
    match key {
        Key::ArrowLeft => (at + n - 1) % n,
        Key::ArrowRight => (at + 1) % n,
        Key::ArrowUp if at >= cols => at - cols,
        Key::ArrowDown if at + cols < n => at + cols,
        _ => at,
    }
}

/// The animations at the character's right, over the content, while they are open: a press plays one on the character at
/// once, and it stays chosen; the arrow keys go through them; a press outside or Escape closes them.
pub fn gallery(ui: &Ui, cx: &Cx, host: &mut Host, page: Rect, lane: Lane, anchor: Rect) {
    let ctx = ui.ctx().clone();
    let on = is_open(&ctx);
    let id = gallery_id();
    let area = Rect::from_min_max(pos2(lane.right, page.top() + cx.top), page.max);
    // (Its names are laid out for its height only while it shows.)
    let up = on || ctx.data(|d| d.get_temp::<bool>(id.with("up"))).unwrap_or(false);
    let grid = |under: f32| cards(area.width() - 16.0, area.height() - 24.0 - under, |w| if !up { 1 } else { ANIMATIONS.iter().map(|a| folded(ui.painter(), name(a.id), w).rows.len()).max().unwrap_or(1) });
    // Why it stands still, with the button that has it play; or that it would, with the one that has it stand still again.
    let facts = still_line::facts(&ctx, cx.snap);
    let holds = facts.holds(&cx.snap.settings.home);
    let why = holds.map(still_line::Why::sentence).or(facts.first().map(still_line::Why::line)).filter(|_| up).map(tr);
    // (How high its line is hangs from how wide the cards are, and they from the height left to them.)
    let (mut under, mut fits) = (0.0, grid(0.0));
    for why in why.iter().cycle().take(if why.is_some() { 2 } else { 0 }) {
        under = why_still(ui.painter(), why, fits.width() - 2.0 * PAD - 4.0).size().y + 44.0;
        fits = grid(under);
    }
    let grid = fits;
    let (cols, width, height) = (grid.cols, grid.width(), grid.height() + under);
    let base = Rect::from_min_size(pos2(area.left(), (area.center().y - height * 0.5).max(area.top() + 8.0).round()), vec2(width, height));
    let pop = orbiters_ui::popup::popover(&ctx, id, anchor, base, on);
    let gone = !on && (pop.gone || pop.opacity < 0.02);
    if up == gone {
        ctx.data_mut(|d| d.insert_temp(id.with("up"), !gone));
    }
    if gone {
        ctx.data_mut(|d| {
            d.remove_temp::<usize>(id.with("seen"));
            d.remove::<Behind>(id.with("behind"));
        });
        host.drop_pictures();
        return;
    }
    host.picture_all(&ctx, &look(cx));
    let ground = behind(&ctx, lane);
    let settings = &cx.snap.settings.home;
    let playing = host.playing(settings).to_string();
    let at = ANIMATIONS.iter().position(|a| a.id == playing).unwrap_or(0);
    let mut chosen = None;
    let mut each_time = settings.different_each_time;
    let mut close = false;
    // The content behind steps back; the character stays in its light.
    let sheer = !orbiters_ui::retro::on() && matches!(orbiters_ui::looks::now().frames, orbiters_ui::looks::Fill::Glass | orbiters_ui::looks::Fill::Translucent);
    let dim = orbiters_ui::front::area(&ctx, id.with("dim"), Order::Foreground, false).fixed_pos(area.min).interactable(false).show(&ctx, |ui| {
        ui.multiply_opacity(pop.opacity);
        let edge = 56.0;
        let whole = Rect::from_min_max(pos2(area.left() - edge * 0.5, page.top()), page.max);
        ui.set_clip_rect(whole);
        // (Where windows are of glass or translucent, the page is still seen through this one.)
        let dark = if orbiters_ui::retro::on() { 0.8 } else if sheer { 0.34 } else { 0.55 };
        paint::fill_convex(ui.painter(), &[whole.left_top(), pos2(whole.left() + edge, whole.top()), pos2(whole.left() + edge, whole.bottom()), whole.left_bottom()], |p| theme::black(dark * ((p.x - whole.left()) / edge).clamp(0.0, 1.0)));
        ui.painter().rect_filled(Rect::from_min_max(pos2(whole.left() + edge, whole.top()), whole.max), 0.0, theme::black(dark));
    });
    let _ = dim;
    let rect = pop.rect;
    let shown = orbiters_ui::front::area(&ctx, id.with("panel"), Order::Foreground, on).fixed_pos(rect.min).show(&ctx, |ui| {
        ui.set_min_size(rect.size());
        ui.multiply_opacity(pop.opacity);
        ui.interact(rect, id.with("ground"), Sense::click());
        // The same surface as every other window's.
        paint::shadow(ui.painter(), rect, 22.0, vec2(0.0, 18.0), 40.0, -10.0, theme::black(0.5 * pop.opacity));
        let pane = orbiters_ui::glass::pane_over(ui.painter(), id.with("glass"), rect, 22.0, theme::surface_strong());
        pane.outline(ui.painter(), rect, theme::squircle(22.0));
        let _words = theme::wear(&pane.tokens());
        let inner = rect.shrink(PAD);
        let p = ui.painter().clone();
        widgets::text_truncated(&p, pos2(inner.left() + 2.0, inner.top() + 12.0), Align2::LEFT_CENTER, &Txt::new(tr(TITLE), 17.0).weight(weight::SEMIBOLD).tracking(-0.01), inner.width() - 44.0);
        if widgets::activated(&widgets::IconButton::new(icons::X, mark("Close")).size(30.0, 13.0).id_salt("home-animations-close").show_at(ui, Rect::from_center_size(pos2(inner.right() - 13.0, inner.top() + 12.0), vec2(30.0, 30.0)))) {
            close = true;
        }
        if let Some(why) = why {
            let line = why_still(&p, why, inner.width() - 4.0);
            let (at, tall) = (pos2(inner.left() + 2.0, inner.top() + HEAD - 6.0), line.size().y);
            p.galley(at, line, theme::fg_2());
            let button = Button::new(tr(if holds.is_some() { still_line::ANYWAY } else { still_line::STAND })).variant(Variant::Secondary).size(Size::Sm).id_salt("home-animations-anyway");
            let wide = button.desired_width(ui).min(inner.width() - 4.0);
            if widgets::activated(&button.show_at(ui, Rect::from_min_size(at + vec2(0.0, tall + 6.0), vec2(wide, 28.0)))) {
                still_line::set_anyway(cx, &facts, holds.is_some());
                ctx.request_repaint();
            }
        }
        let top = inner.top() + HEAD + under;
        // A little room round them: the chosen one's ring lies outside its card.
        let list = Rect::from_min_size(pos2(inner.left(), top), vec2(inner.width(), grid.shows)).expand(4.0);
        // What plays is seen when the gallery opens and when the arrow keys go to another.
        let seen: Option<usize> = ctx.data(|d| d.get_temp(id.with("seen")));
        let mut rows = ui.new_child(egui::UiBuilder::new().max_rect(list).id_salt("animations"));
        egui::ScrollArea::vertical().id_salt("animations").auto_shrink([false, false]).max_height(list.height()).show(&mut rows, |ui| {
            let (whole, _) = ui.allocate_exact_size(vec2(list.width(), grid.all + 8.0), Sense::hover());
            for (i, a) in ANIMATIONS.iter().enumerate() {
                let r = Rect::from_min_size(whole.min + vec2(4.0 + (i % cols) as f32 * (grid.card.x + CARD_GAP), 4.0 + (i / cols) as f32 * (grid.card.y + CARD_GAP)), grid.card);
                if i == at && seen != Some(at) {
                    ui.scroll_to_rect(r.expand(4.0), None);
                }
                if card(ui, r, a.id, i == at, host.picture(a.id), ground.as_ref().map(egui::TextureHandle::id)) {
                    chosen = Some(i);
                }
            }
        });
        if seen != Some(at) {
            ctx.data_mut(|d| d.insert_temp(id.with("seen"), at));
        }
        // "A different one each time": the switch, and its words, which press it too.
        let line = Rect::from_min_max(pos2(inner.left(), inner.bottom() - 30.0), inner.max);
        let mut row = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(line.min, vec2(48.0, 28.0))).id_salt("each-time"));
        widgets::toggle(&mut row, "home-each-time", &mut each_time);
        let txt = Txt::new(tr(EACH_TIME), 13.0).color(theme::fg_2());
        let words = Rect::from_min_size(pos2(line.left() + 60.0, line.top()), vec2(widgets::text_size(ui, &txt).x.min(line.width() - 60.0), 28.0));
        widgets::text_truncated(&p, words.left_center(), Align2::LEFT_CENTER, &txt, words.width());
        if ui.interact(words, id.with("each-time-words"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand).clicked() {
            each_time = !each_time;
        }
    });
    if on {
        let key = [Key::ArrowLeft, Key::ArrowRight, Key::ArrowUp, Key::ArrowDown].into_iter().find(|k| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, *k)));
        if let Some(to) = key.map(|k| step(at, cols, k)).filter(|to| *to != at) {
            chosen = Some(to);
        }
        close |= ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        close |= ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !shown.response.rect.contains(p) && !anchor.contains(p)));
    }
    if close {
        open(&ctx, false);
    }
    if let Some(i) = chosen {
        host.play(ANIMATIONS[i].id);
        counted::picked(cx.snap, ANIMATIONS[i].id);
        if settings.animation != ANIMATIONS[i].id || !settings.animation_chosen {
            cx.ctl.patch_settings(serde_json::json!({ "home": { "animation": ANIMATIONS[i].id, "animation_chosen": true } }));
        }
        ctx.request_repaint();
    }
    if each_time != settings.different_each_time {
        cx.ctl.patch_settings(serde_json::json!({ "home": { "different_each_time": each_time } }));
        ctx.request_repaint();
    }
}

/// What of the window's look its light depends on.
fn look(cx: &Cx) -> String {
    let own = serde_json::to_string(&cx.snap.settings.appearance).unwrap_or_default();
    format!("{own} {}", orbiters_ui::retro::on())
}

/// One animation's card: the avatar in it (until there is a picture, what stands for it) before the window's background, and its
/// name. Whether it was pressed.
fn card(ui: &mut Ui, rect: Rect, id: &str, playing: bool, picture: Option<egui::TextureId>, ground: Option<egui::TextureId>) -> bool {
    const RADIUS: f32 = 16.0;
    let ctx = ui.ctx().clone();
    let name = name(id);
    let resp = ui.interact(rect, Id::unique(("home-animation", id)), Sense::click());
    if !ui.is_rect_visible(rect.expand(4.0)) {
        return widgets::activated(&resp);
    }
    widgets::note_control(&ctx, name, rect, true);
    let hover = anim::toggle(&ctx, resp.id.with("hover"), resp.hovered(), Spring::SNAPPY).clamp(0.0, 1.0);
    let ring = anim::toggle(&ctx, resp.id.with("playing"), playing, Spring::SNAPPY);
    let there = anim::toggle(&ctx, resp.id.with("there"), picture.is_some(), Spring::SNAPPY).clamp(0.0, 1.0);
    let p = ui.painter().clone();
    widgets::frame(&p, rect, RADIUS, theme::mix(theme::surface_soft(), theme::surface_strong(), 0.35 + 0.4 * hover));
    let pic = Rect::from_min_size(rect.min, vec2(rect.width(), (rect.width() * TALLER).floor()));
    // (Clockwise from the top left.)
    let round = theme::squircle(RADIUS);
    let shape = paint::squircle_points_corners(pic, [round, round, 0.0, 0.0]);
    let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    match ground {
        Some(t) => paint::texture_in(&p, &shape, pic, t, whole, theme::mix(Color32::from_gray(225), Color32::WHITE, hover)),
        None => paint::fill_convex(&p, &shape, |_| theme::ink_800()),
    }
    if let Some(t) = picture {
        paint::texture_in(&p, &shape, pic, t, whole, theme::alpha(Color32::WHITE, there));
    }
    if there < 1.0 {
        widgets::icon(&p, pic.center(), glyph(id), 34.0, theme::alpha(theme::fg_2(), 1.0 - there));
    }
    if ring > 0.01 {
        let at = pos2(rect.right() - 16.0, rect.top() + 16.0);
        p.circle_filled(at, 10.0 * ring, theme::accent());
        widgets::icon(&p, at, icons::CHECK, 12.0 * ring, theme::on_accent());
    }
    let galley = folded(&p, name, rect.width() - 14.0);
    p.galley(pos2(rect.center().x, (pic.bottom() + rect.bottom() - galley.size().y) * 0.5), galley, theme::mix(theme::fg_2(), theme::fg(), hover.max(ring.clamp(0.0, 1.0))));
    if ring > 0.01 {
        paint::stroke_squircle(&p, rect.expand(3.0), theme::squircle(RADIUS + 3.0), egui::Stroke::new(2.0, theme::alpha(theme::accent(), ring)));
    } else if hover > 0.01 {
        paint::stroke_squircle(&p, rect, theme::squircle(RADIUS), egui::Stroke::new(1.0, theme::white(0.08 * hover)));
    }
    let pressed = widgets::activated(&resp);
    resp.on_hover_cursor(CursorIcon::PointingHand);
    pressed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::launcher::{side, Side};

    fn page(w: f32, h: f32) -> Rect {
        Rect::from_min_max(pos2(232.0, 0.0), pos2(w, h))
    }

    /// The window as it opens has the lane between the side menu and the content, as wide as it was drawn, the friends whole; the
    /// smallest one has it with the friends' rail; where the content would get too narrow, or the page is too low, none.
    #[test]
    fn a_lane_where_the_content_keeps_its_room() {
        let at = place(page(1280.0, 820.0), true).unwrap();
        assert_eq!((at.lane.left, at.rail), (216.0, false));
        assert!((at.lane.right - at.lane.left - 231.7).abs() < 0.5, "{at:?}");
        assert_eq!(at.lane.floor, 820.0 - UNDER_FEET);
        assert!((page(1280.0, 820.0).left() + MARGIN + at.aside - at.lane.right).abs() < 0.01, "the content begins where the lane ends");
        assert!(matches!(side(1048.0), Side::Column(w) if (w - 314.4).abs() < 0.01));
        let least = place(page(1040.0, 700.0), true).unwrap();
        assert!(least.rail && least.lane.right < 420.0, "{least:?}");
        // Between them the friends' rail comes before the content gets too narrow.
        for w in (1040..2600).step_by(20) {
            for h in [700.0, 820.0, 1000.0, 1400.0] {
                let page = page(w as f32, h);
                let Some(at) = place(page, true) else {
                    assert!(w < 1200, "{w}x{h}");
                    continue;
                };
                let friends = if at.rail { Side::Rail } else { side(page.width()) };
                let content = page.right() - 16.0 - friends.width() - 20.0 - at.lane.right;
                assert!(content >= CONTENT_MIN - 0.01, "{w}x{h}: {content}");
                assert!(at.lane.height < at.lane.floor - 40.0, "the head stays under the title bar at {w}x{h}");
            }
        }
        // The interface larger: the window is a smaller one.
        assert_eq!(place(page(1040.0 / 1.25, 700.0 / 1.25), true), None);
        assert_eq!(place(page(1280.0, 500.0), true), None);
        // Without the friends (nobody signed in anywhere), the content has their room.
        assert!(place(page(1040.0, 700.0), false).is_some_and(|at| !at.rail));
    }

    #[test]
    fn a_long_name_is_never_broken_in_a_word() {
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            for (name, lines) in [("Wolkenschläfchen", 1), ("Snow on the nose", 2), ("Cloud nap", 1)] {
                let g = folded(ui.painter(), name, 98.0);
                let words: Vec<String> = g.rows.iter().map(|r| r.text().trim().to_string()).collect();
                assert_eq!((words.join(" ").as_str(), words.len()), (name, lines), "{words:?}");
            }
        });
        output.textures_delta.clear();
    }

    /// The gallery's cards fit the panel at every size it is shown at, all at once where there is room, and the arrow keys go
    /// through all of them.
    #[test]
    fn the_gallery_fits_and_the_arrows_go_through_it() {
        for (w, h, cols, whole) in [(430.0, 480.0, 3, false), (604.0, 660.0, 4, false), (816.0, 780.0, 6, false), (1300.0, 1000.0, 7, true), (1300.0, 1300.0, 6, true)] {
            for lines in 1..=2 {
                let grid = cards(w, h, |_| lines);
                assert_eq!((grid.cols, grid.shows == grid.all), (cols, whole), "{w}x{h}: {grid:?}");
                assert!(grid.card.x >= CARD_MIN_W && grid.height() <= h && grid.width() <= w, "{w}x{h}: {grid:?}");
                assert_ne!(whole && ANIMATIONS.len() % grid.cols == 1, true, "one alone in the last row");
                // More than a row shows, and that there is more below.
                assert!(grid.shows > 1.2 * grid.card.y, "{w}x{h}: {grid:?}");
            }
        }
        assert_eq!((step(0, 4, Key::ArrowRight), step(0, 4, Key::ArrowLeft), step(1, 4, Key::ArrowDown), step(5, 4, Key::ArrowUp), step(6, 4, Key::ArrowDown)), (1, ANIMATIONS.len() - 1, 5, 1, 10));
        let all: std::collections::HashSet<_> = ANIMATIONS.iter().map(|a| name(a.id)).collect();
        assert_eq!(all.len(), ANIMATIONS.len());
    }
}
