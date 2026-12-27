//! The worn avatar on Home (batch 1252), its place on the page: the free column between the side menu and Home's content
//! ([`place`]), the name of its animation and "Change animation" under its feet ([`controls`]), and the gallery of the eight
//! animations at its right, over the content ([`gallery`]). The character itself is `crate::home_character`'s.
//!
//! The content moves aside only once the character is there, with a short move, and back when it goes: until then, and wherever
//! the content would have too little room, Home is as it is without one.

use super::super::Cx;
use crate::home_character::view::{Ground, Lane};
use crate::home_character::Host;
use egui::{pos2, vec2, Align2, Color32, CursorIcon, Id, Key, Modifiers, Order, Rect, Sense, Ui};
use orbiters_character::ANIMATIONS;
use orbiters_i18n::{mark, tr, tr_ctx};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::{icons, paint, widgets};

/// The lane at the page height it was drawn for, and that height.
const LANE_W: f32 = 239.0;
const DRAWN_AT: f32 = 846.0;
/// How far under the side menu's right edge the lane begins (the menu's own margin there is free).
const UNDER_MENU: f32 = 16.0;
/// From the ground to the window's foot: the animation's name and its button stand there.
const UNDER_FEET: f32 = 56.0;
/// The character's height, of the page's.
const TALL: f32 = 0.765;
/// The content's margin without a character.
const MARGIN: f32 = 32.0;
/// The narrowest Home's content gets beside it, and the lowest page it stands on.
const CONTENT_MIN: f32 = 430.0;
const PAGE_MIN_H: f32 = 540.0;

pub const CHANGE: &str = mark("Change animation");
pub const EACH_TIME: &str = mark("A different one each time N4N0 opens");
pub const TITLE: &str = mark("How your avatar shows up");

/// An animation in the person's words: its name, and what happens in it.
pub fn words(id: &str) -> (&'static str, &'static str) {
    match id {
        "five-more-minutes" => (tr("Five more minutes"), tr("Asleep on its feet, until something wakes it.")),
        "nose-boop" => (tr("Nose boop"), tr("Comes up close and boops the screen.")),
        "too-cool" => (tr("Too cool"), tr("Sunglasses on, not impressed.")),
        "window-seat" => (tr("Window seat"), tr("Takes a seat and watches the world go by.")),
        "stroll-in" => (tr("Stroll in"), tr("Walks in, hands free, and waits for you.")),
        "arcane-summon" => (tr("Arcane summon"), tr("Rises out of a circle of light.")),
        "glitch-warp" => (tr("Glitch warp"), tr("Flickers in from somewhere else.")),
        _ => (tr("Headphones on"), tr("Puts its headphones on and lets the music in.")),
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

/// Under its feet: the animation's name, and the button that offers the others. Returns the button's place.
pub fn controls(ui: &mut Ui, cx: &Cx, host: &Host, lane: Lane, shown: f32) -> Rect {
    let ctx = ui.ctx().clone();
    let (name, _) = words(host.playing(&cx.snap.settings.home));
    let label = tr(CHANGE);
    let mid = (lane.left + lane.right) * 0.5;
    let most = lane.right - lane.left - 8.0;
    let txt = Txt::new(label, 12.5).weight(weight::MEDIUM);
    let wide = (widgets::text_size(ui, &txt).x + 42.0).min(most);
    let chip = Rect::from_center_size(pos2(mid, lane.floor + 39.0), vec2(wide, 26.0));
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(chip).id_salt("home-figure"));
    ui.multiply_opacity(shown);
    let p = ui.painter().clone();
    // The name stands on whatever the feet and the background are: a soft shadow under it, no box.
    let title = Txt::new(name, 14.5).weight(weight::SEMIBOLD);
    let at = pos2(mid, lane.floor + 12.0);
    if !orbiters_ui::retro::on() {
        let w = widgets::text_size(&ui, &title).x.min(most);
        paint::shadow(&p, Rect::from_center_size(at, vec2(w, 10.0)), 5.0, egui::Vec2::ZERO, 16.0, 2.0, theme::black(0.55));
    }
    widgets::text_truncated(&p, at, Align2::CENTER_CENTER, &title, most);
    let resp = ui.interact(chip, Id::unique("home-change-animation"), Sense::click());
    widgets::note_control(&ctx, label, chip, true);
    let hover = anim::toggle(&ctx, resp.id.with("hover"), resp.hovered() || is_open(&ctx), Spring::SNAPPY).clamp(0.0, 1.0);
    let r = Rect::from_center_size(chip.center(), chip.size() * orbiters_ui::morph::bounce(&ctx, chip));
    p.rect_filled(r, theme::radius(13.0), theme::mix(theme::alpha(theme::control(), 0.82), theme::ink_600(), hover));
    widgets::icon(&p, pos2(r.left() + 16.0, r.center().y), icons::FILM_STRIP, 13.5, theme::mix(theme::fg_2(), theme::fg(), hover));
    widgets::text_truncated(&p, pos2(r.left() + 28.0, r.center().y), Align2::LEFT_CENTER, &txt.color(theme::mix(theme::fg_2(), theme::fg(), hover)), r.width() - 40.0);
    if widgets::activated(&resp) {
        open(&ctx, !is_open(&ctx));
    }
    resp.on_hover_cursor(CursorIcon::PointingHand);
    chip
}

const PAD: f32 = 20.0;
const CARD_GAP: f32 = 12.0;
const CARD_MIN_W: f32 = 132.0;
const CARD_BODY: f32 = 76.0;
const HEAD: f32 = 40.0;
const FOOT: f32 = 48.0;

/// The gallery's cards in a panel `width` wide on a page `height` tall: how many side by side, one's width, its picture's height.
fn cards(width: f32, height: f32) -> (usize, f32, f32) {
    let inner = width - 2.0 * PAD;
    let cols = (((inner + CARD_GAP) / (CARD_MIN_W + CARD_GAP)).floor() as usize).clamp(2, 4);
    let w = (inner - CARD_GAP * (cols as f32 - 1.0)) / cols as f32;
    let rows = ANIMATIONS.len().div_ceil(cols) as f32;
    let room = (height - 2.0 * PAD - HEAD - FOOT - CARD_GAP * (rows - 1.0)) / rows - CARD_BODY;
    (cols, w, room.clamp(36.0, (w * 0.72).min(124.0)))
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

/// The eight animations at the character's right, over the content, while they are open: a press plays one on the character at
/// once, and it stays chosen; the arrow keys go through them; a press outside or Escape closes them.
pub fn gallery(ui: &Ui, cx: &Cx, host: &mut Host, page: Rect, lane: Lane, anchor: Rect) {
    let ctx = ui.ctx().clone();
    let on = is_open(&ctx);
    let id = gallery_id();
    let area = Rect::from_min_max(pos2(lane.right, page.top() + cx.top), page.max);
    let width = (area.width() - 16.0).min(820.0);
    let (cols, card_w, pic_h) = cards(width, area.height() - 24.0);
    let rows = ANIMATIONS.len().div_ceil(cols);
    let height = 2.0 * PAD + HEAD + FOOT + rows as f32 * (pic_h + CARD_BODY) + CARD_GAP * (rows as f32 - 1.0);
    let base = Rect::from_min_size(pos2(area.left(), (area.center().y - height * 0.5).max(area.top() + 8.0).round()), vec2(width, height));
    let pop = orbiters_ui::popup::popover(&ctx, id, anchor, base, on);
    if !on && (pop.gone || pop.opacity < 0.02) {
        return;
    }
    let settings = &cx.snap.settings.home;
    let playing = host.playing(settings).to_string();
    let at = ANIMATIONS.iter().position(|a| a.id == playing).unwrap_or(0);
    let mut chosen = None;
    let mut each_time = settings.different_each_time;
    let mut close = false;
    // The content behind steps back; the character stays in its light.
    let dim = orbiters_ui::front::area(&ctx, id.with("dim"), Order::Foreground, false).fixed_pos(area.min).interactable(false).show(&ctx, |ui| {
        ui.multiply_opacity(pop.opacity);
        let edge = 56.0;
        let whole = Rect::from_min_max(pos2(area.left() - edge * 0.5, page.top()), page.max);
        ui.set_clip_rect(whole);
        let dark = if orbiters_ui::retro::on() { 0.8 } else { 0.62 };
        paint::fill_convex(ui.painter(), &[whole.left_top(), pos2(whole.left() + edge, whole.top()), pos2(whole.left() + edge, whole.bottom()), whole.left_bottom()], |p| theme::black(dark * ((p.x - whole.left()) / edge).clamp(0.0, 1.0)));
        ui.painter().rect_filled(Rect::from_min_max(pos2(whole.left() + edge, whole.top()), whole.max), 0.0, theme::black(dark));
    });
    let _ = dim;
    let rect = pop.rect;
    let shown = orbiters_ui::front::area(&ctx, id.with("panel"), Order::Foreground, on).fixed_pos(rect.min).show(&ctx, |ui| {
        ui.set_min_size(rect.size());
        ui.multiply_opacity(pop.opacity);
        ui.interact(rect, id.with("ground"), Sense::click());
        widgets::panel(ui.painter(), rect, 22.0);
        let inner = rect.shrink(PAD);
        let p = ui.painter().clone();
        widgets::text_truncated(&p, pos2(inner.left() + 2.0, inner.top() + 12.0), Align2::LEFT_CENTER, &Txt::new(tr(TITLE), 17.0).weight(weight::SEMIBOLD).tracking(-0.01), inner.width() - 44.0);
        if widgets::activated(&widgets::IconButton::new(icons::X, mark("Close")).size(30.0, 13.0).id_salt("home-animations-close").show_at(ui, Rect::from_center_size(pos2(inner.right() - 13.0, inner.top() + 12.0), vec2(30.0, 30.0)))) {
            close = true;
        }
        let top = inner.top() + HEAD;
        for (i, a) in ANIMATIONS.iter().enumerate() {
            let r = Rect::from_min_size(pos2(inner.left() + (i % cols) as f32 * (card_w + CARD_GAP), top + (i / cols) as f32 * (pic_h + CARD_BODY + CARD_GAP)), vec2(card_w, pic_h + CARD_BODY));
            if card(ui, r, pic_h, a.id, i == at) {
                chosen = Some(i);
            }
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
        if settings.animation != ANIMATIONS[i].id {
            cx.ctl.patch_settings(serde_json::json!({ "home": { "animation": ANIMATIONS[i].id } }));
        }
        ctx.request_repaint();
    }
    if each_time != settings.different_each_time {
        cx.ctl.patch_settings(serde_json::json!({ "home": { "different_each_time": each_time } }));
        ctx.request_repaint();
    }
}

/// One animation's card: what it is drawn as, its name and its line. Whether it was pressed.
fn card(ui: &mut Ui, rect: Rect, pic_h: f32, id: &str, playing: bool) -> bool {
    const RADIUS: f32 = 16.0;
    let ctx = ui.ctx().clone();
    let (name, line) = words(id);
    let resp = ui.interact(rect, Id::unique(("home-animation", id)), Sense::click());
    widgets::note_control(&ctx, name, rect, true);
    let hover = anim::toggle(&ctx, resp.id.with("hover"), resp.hovered(), Spring::SNAPPY).clamp(0.0, 1.0);
    let ring = anim::toggle(&ctx, resp.id.with("playing"), playing, Spring::SNAPPY);
    let p = ui.painter().clone();
    widgets::frame(&p, rect, RADIUS, theme::mix(theme::surface_soft(), theme::surface_strong(), 0.35 + 0.4 * hover));
    let pic = Rect::from_min_size(rect.min, vec2(rect.width(), pic_h));
    let radii = [theme::squircle(RADIUS), theme::squircle(RADIUS), 0.0, 0.0];
    let c: Color32 = theme::mix(widgets::name_color(id), theme::accent(), ring.clamp(0.0, 1.0));
    paint::fill_convex(&p, &paint::squircle_points_corners(pic, radii), |at| {
        let t = ((at.x - pic.left()) / pic.width() + (at.y - pic.top()) / pic.height()) * 0.5;
        theme::mix(theme::alpha(c, 0.30 + 0.12 * hover), theme::ink_800(), t.clamp(0.0, 1.0))
    });
    widgets::icon(&p, pic.center(), glyph(id), (pic_h * 0.46).clamp(22.0, 44.0) * (1.0 + 0.06 * hover), theme::mix(theme::fg_2(), theme::fg(), hover.max(ring.clamp(0.0, 1.0))));
    if ring > 0.01 {
        let at = pos2(pic.right() - 16.0, pic.top() + 16.0);
        p.circle_filled(at, 10.0 * ring, theme::accent());
        widgets::icon(&p, at, icons::CHECK, 12.0 * ring, theme::on_accent());
    }
    let (x, room) = (rect.left() + 12.0, rect.width() - 24.0);
    widgets::text_truncated(&p, pos2(x, pic.bottom() + 18.0), Align2::LEFT_CENTER, &Txt::new(name, 13.5).weight(weight::SEMIBOLD).tracking(-0.01), room);
    let line_txt = Txt::new(line, 12.0).color(theme::fg_3());
    let mut job = egui::text::LayoutJob::single_section(line_txt.text.clone(), line_txt.format());
    job.wrap = egui::text::TextWrapping { max_width: room, max_rows: 2, ..Default::default() };
    p.galley(pos2(x, pic.bottom() + 32.0), p.layout_job(job), line_txt.color);
    if ring > 0.01 {
        paint::stroke_squircle(&p, rect.expand(3.0), theme::squircle(RADIUS + 3.0), egui::Stroke::new(2.0, theme::alpha(theme::accent(), ring)));
    } else if hover > 0.01 {
        paint::stroke_squircle(&p, rect, theme::squircle(RADIUS), egui::Stroke::new(1.0, theme::white(0.08 * hover)));
    }
    let pressed = widgets::activated(&resp);
    resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(line);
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
        assert_eq!(at.lane.floor, 764.0);
        assert!((page(1280.0, 820.0).left() + MARGIN + at.aside - at.lane.right).abs() < 0.01, "the content begins where the lane ends");
        assert_eq!(side(1048.0), Side::Column(314.4));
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
                assert!(content >= CONTENT_MIN, "{w}x{h}: {content}");
                assert!(at.lane.height < at.lane.floor - 40.0, "the head stays under the title bar at {w}x{h}");
            }
        }
        // The interface larger: the window is a smaller one.
        assert_eq!(place(page(1040.0 / 1.25, 700.0 / 1.25), true), None);
        assert_eq!(place(page(1280.0, 500.0), true), None);
        // Without the friends (nobody signed in anywhere), the content has their room.
        assert!(place(page(1040.0, 700.0), false).is_some_and(|at| !at.rail));
    }

    /// The gallery's cards fit the panel at every size it is shown at, and the arrow keys go through all of them.
    #[test]
    fn the_gallery_fits_and_the_arrows_go_through_it() {
        for (w, h) in [(510.0, 660.0), (610.0, 660.0), (820.0, 780.0), (820.0, 1000.0)] {
            let (cols, card, pic) = cards(w, h);
            let rows = ANIMATIONS.len().div_ceil(cols) as f32;
            assert!(card >= 120.0 && pic >= 36.0, "{w}: {card} {pic}");
            assert!(2.0 * PAD + HEAD + FOOT + rows * (pic + CARD_BODY) + CARD_GAP * (rows - 1.0) <= h, "{w}x{h}");
        }
        assert_eq!((step(0, 4, Key::ArrowRight), step(0, 4, Key::ArrowLeft), step(1, 4, Key::ArrowDown), step(5, 4, Key::ArrowUp), step(6, 4, Key::ArrowDown)), (1, 7, 5, 1, 6));
        let all: std::collections::HashSet<_> = ANIMATIONS.iter().map(|a| words(a.id).0).collect();
        assert_eq!(all.len(), ANIMATIONS.len());
        assert!(!tr_ctx("home", "Wearing").is_empty());
    }
}
