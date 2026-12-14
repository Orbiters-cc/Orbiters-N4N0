//! "No 3D picture of this world yet" (REQUEST13, [`crate::controller::explorer`]): on arriving in a world that has no
//! public 3D picture on Orbiters, once per world, a short invitation with one action, "Take a 3D picture" (N4N0's own
//! flow: it waits for VRChat's camera and says so).
//!
//! Request20 (Enzo, 2026-11-22: "a bit more discrete, like on the bottom right side with a more transparent background
//! and a close button"): one small card, the same face everywhere ([`paint_card`]): its words on one line, the action
//! as a small pill under them, a cross at its right end. Over the game its ground is see-through (a third of what is
//! behind shows; on N4N0's own window, over the page's words, nearly whole) and it has no frame, as nothing floating has
//! one. A press on the card is "Take a 3D picture"; a press on the cross closes
//! it, and that world is never told again for this account (the controller keeps it with the worlds told). It fades in,
//! stays [`crate::controller::explorer::NOTICE_MS`], and fades out by itself; frames are asked for only while it fades.
//! - On N4N0's window: in its bottom right corner, over "Talk with N4N0?" when both are up ([`window`]).
//! - In a headset: before the eyes, low and to the right of where they looked when it came ([`VR_SPOT`], the band of
//!   [`crate::overlay::floating::prompt`]), pressed with a laser; never over a menu, our panel or SteamVR's dashboard.
//! - In desktop mode: in the bottom right corner of VRChat's window ([`crate::overlay::orbit::desk_notice`]).
//! Settings › Orbiters account turns these notices off, and so does the card's own "Don't show again" (batch 1215, Enzo: 'add a
//! button "don't show again"'): a quiet row of its own under its action, apart from the cross (which closes this one card). Pressed,
//! the switch goes off at once and the card says for a moment where to turn it back on ([`paint_said`]).
//!
//! Pointed at (the window's pointer, a laser in a headset, the mouse over VRChat's window), its time starts again (batch 1201 B,
//! Enzo: "it doesn't disappear while he was about to click on it"): each surface says so at most every [`POINTED_EVERY`]
//! ([`pointed_due`], [`Command::NoticePointed`]).

use crate::backend::Ctl;
use crate::controller::explorer::{Command, WorldNotice, DONT_SHOW, DONT_SHOW_WHY, EARNED_ONE, NOTICE_EARNS, NOTICE_TITLE, NOTICE_WHY, NOT_NOW, OFF_DONE, OFF_WHERE, TAKE};
use crate::controller::notice_switch::{Switch, SwitchState};
use egui::{pos2, vec2, Align2, Context, Id, Order, Painter, Pos2, Rect, Sense, Vec2};
use orbiters_i18n::tr;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets;
use orbiters_ui::icons;

/// What a picture here earns, when the server said it, else the plain invitation: the window's card says it on hover.
pub fn why(notice: &WorldNotice) -> &'static str {
    why_of(notice.earns == Some(1.0))
}

fn why_of(earns_one: bool) -> &'static str {
    if earns_one {
        tr(NOTICE_EARNS)
    } else {
        tr(NOTICE_WHY)
    }
}

/// The card's frame in its units (points on the window, scaled for a headset and VRChat's window): its words and its action. A
/// friend alert ([`crate::friend_watch_ui`]) is this size.
pub const CARD: Vec2 = vec2(288.0, 66.0);
/// The world notice: under its action, its "Don't show again" row (batch 1215).
pub const CARD_TALL: Vec2 = vec2(288.0, 96.0);
/// With its avatar switch too (batch 1129 D): the switch alone on the row under the action, "Don't show again" under it.
pub const CARD_TALLER: Vec2 = vec2(288.0, 126.0);
/// Where the switch's row starts, and how high a row is.
const SWITCH_TOP: f32 = 62.0;
const ROW: f32 = 30.0;

/// Where the "Don't show again" row starts: under the switch's when the card has one.
fn off_top(tall: bool) -> f32 {
    if tall {
        SWITCH_TOP + ROW
    } else {
        SWITCH_TOP
    }
}

/// The card's size with its switch (`tall`) or without.
pub fn card_of(tall: bool) -> Vec2 {
    if tall {
        CARD_TALLER
    } else {
        CARD_TALL
    }
}

/// The card's size for `notice`.
pub fn size(notice: &WorldNotice) -> Vec2 {
    card_of(notice.switch.is_some())
}
const RADIUS: f32 = 16.0;
const PAD: f32 = 14.0;
/// The cross's part: the card's right end, its whole height (in a headset 4 x 5 cm, a laser's easy target).
pub const CLOSE_W: f32 = 52.0;
/// How much of its ground is dark: a third of what is behind shows through (it was 94 % to 96 %). White words on it keep
/// more than 5:1 over a white world (the ground then reads as a mid grey) and far more over a dark one.
pub const GROUND: f32 = 0.66;
/// On N4N0's own window it lies over the page's own words: there its ground is nearly whole, so they do not show through.
pub const WINDOW_GROUND: f32 = 0.92;
/// Under a laser or the pointer, a little darker.
const DARKER: f32 = 0.14;
/// How long it takes to come and to go.
pub const FADE_IN_MS: u64 = 300;
pub const FADE_OUT_MS: u64 = 900;

/// How often a surface says the card is still pointed at: its time starts again each time, well before it could start to fade.
pub const POINTED_EVERY: std::time::Duration = std::time::Duration::from_secs(1);

/// Whether a surface should say now that the card is pointed at (`pointed`): at once when the pointing starts, then every
/// [`POINTED_EVERY`] while it lasts; `last` is when it last said so, forgotten once nothing points at it.
pub fn pointed_due(last: &mut Option<std::time::Instant>, pointed: bool, now: std::time::Instant) -> bool {
    if !pointed {
        *last = None;
        return false;
    }
    if last.is_some_and(|at| now.duration_since(at) < POINTED_EVERY) {
        return false;
    }
    *last = Some(now);
    true
}

/// The two parts of the card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    /// The card: "Take a 3D picture".
    Take,
    /// Its cross: closed, that world never told again.
    Close,
    /// Its avatar switch: the avatar it names put on.
    Switch,
    /// "Don't show again" (batch 1215): these cards off for every world.
    Off,
}

/// Its parts that take a press, in reading order, the cross last, each with where its button starts (desktop keys, batch 1203):
/// "Take a 3D picture", the avatar switch while it can be pressed, the cross.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn keyed(switch: Option<&Switch>) -> Vec<(Part, Rect)> {
    let card = card_of(switch.is_some());
    let pill = |top: f32| Rect::from_min_size(pos2(PAD - 3.0, top), vec2(130.0, 22.0));
    let mut out = vec![(Part::Take, pill(35.0))];
    if switch.is_some_and(Switch::pressable) {
        out.push((Part::Switch, pill(SWITCH_TOP + 3.0)));
    }
    out.push((Part::Off, pill(off_top(switch.is_some()) + 3.0)));
    out.push((Part::Close, Rect::from_min_max(pos2(card.x - CLOSE_W, 0.0), card.to_pos2())));
    out
}

/// [`keyed`] for `notice`: once "Don't show again" was pressed, only its cross.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn keyed_of(notice: &WorldNotice) -> Vec<(Part, Rect)> {
    let mut out = keyed(notice.switch.as_ref());
    if notice.off {
        out.retain(|(part, _)| *part == Part::Close);
    }
    out
}

/// The part of `notice` at `p` (its units from its top left): once "Don't show again" was pressed, the whole card closes it.
pub fn part_of(notice: &WorldNotice, p: Pos2) -> Option<Part> {
    let part = part_at_in(p, notice.switch.is_some())?;
    Some(if notice.off { Part::Close } else { part })
}

/// [`part_of`] at `uv` (0 to 1 from the top left).
pub fn part_of_uv(notice: &WorldNotice, uv: [f32; 2]) -> Option<Part> {
    let card = size(notice);
    part_of(notice, pos2(uv[0] * card.x, uv[1] * card.y))
}

/// The part at `p`, in the card's units from its top left.
#[cfg_attr(not(test), allow(dead_code))]
pub fn part_at(p: Pos2) -> Option<Part> {
    part_at_in(p, false)
}

/// [`part_at`] on the card with its switch (`tall`): its third row, left of the cross, is the switch.
pub fn part_at_in(p: Pos2, tall: bool) -> Option<Part> {
    let card = card_of(tall);
    if !Rect::from_min_size(Pos2::ZERO, card).contains(p) {
        return None;
    }
    Some(if p.x >= card.x - CLOSE_W {
        Part::Close
    } else if p.y >= off_top(tall) {
        Part::Off
    } else if tall && p.y >= SWITCH_TOP {
        Part::Switch
    } else {
        Part::Take
    })
}

/// The part at `uv` (0 to 1 from the top left, as a laser hits a picture of the card alone).
#[cfg_attr(not(test), allow(dead_code))]
pub fn part_at_uv(uv: [f32; 2]) -> Option<Part> {
    part_at_uv_in(uv, false)
}

/// [`part_at_uv`] on the card with its switch (`tall`).
#[cfg_attr(not(test), allow(dead_code))]
pub fn part_at_uv_in(uv: [f32; 2], tall: bool) -> Option<Part> {
    let card = card_of(tall);
    part_at_in(pos2(uv[0] * card.x, uv[1] * card.y), tall)
}

/// How much of it shows at `now_ms`: it fades in after it came (or came back from behind a menu), and out over the end
/// of its time.
pub fn opacity(notice: &WorldNotice, now_ms: u64) -> f32 {
    let came = notice.until_ms.saturating_sub(notice.for_ms);
    let since = now_ms.saturating_sub(came) as f32 / FADE_IN_MS as f32;
    let left = notice.until_ms.saturating_sub(now_ms) as f32 / FADE_OUT_MS as f32;
    since.min(left).clamp(0.0, 1.0)
}

/// How long it stays as it is from `now_ms` (no frame needed meanwhile): none while it fades.
pub fn still_for_ms(notice: &WorldNotice, now_ms: u64) -> u64 {
    let o = opacity(notice, now_ms);
    if o > 0.0 && o < 1.0 {
        return 0;
    }
    notice.until_ms.saturating_sub(now_ms).saturating_sub(FADE_OUT_MS)
}

/// The card's face at `at` (its top left), `s` pixels a unit: its words on one line, "Take a 3D picture" as a pill under
/// them (and "+1 Explorer point" beside it when a picture here earns one, or "+1" where that does not fit), the cross at
/// its right end. `ground`: how dark its ground is ([`GROUND`] over a game, [`WINDOW_GROUND`] on N4N0's window); `hover`:
/// the part under a laser or the pointer.
pub fn paint_card(p: &Painter, at: Pos2, s: f32, ground: f32, earns_one: bool, hover: Option<Part>) {
    paint_card_with(p, at, s, ground, earns_one, None, hover);
}

/// [`paint_card`] with its avatar switch, when it has one (batch 1129 D): the taller card, the switch alone on its third row
/// as a quiet outlined pill (the action stays the accent's), its words saying which avatar.
pub fn paint_card_with(p: &Painter, at: Pos2, s: f32, ground: f32, earns_one: bool, switch: Option<&Switch>, hover: Option<Part>) {
    let u = |x: f32, y: f32| at + vec2(x, y) * s;
    let card_size = card_of(switch.is_some());
    let card = Rect::from_min_size(at, card_size * s);
    let ground = if hover.is_some() { (ground + DARKER).min(0.96) } else { ground };
    p.rect_filled(card, RADIUS * s, theme::alpha(theme::ink_950(), ground));
    let close_left = CARD.x - CLOSE_W;
    let room = (close_left - 6.0 - PAD) * s;
    let title = tr(NOTICE_TITLE);
    let size = crate::mismatch::fitting(p, title, &[13.5 * s, 13.0 * s, 12.5 * s, 12.0 * s, 11.5 * s], room);
    widgets::text_truncated(p, u(PAD, 21.0), Align2::LEFT_CENTER, &Txt::new(title, size).weight(weight::SEMIBOLD).color(theme::fg()), room + 2.0 * s);
    // The action, a small pill under the words.
    let take = tr(TAKE);
    let lead = 11.0 * s + 13.0 * s + 5.0 * s;
    let words_room = room - lead - 11.0 * s;
    let tsize = crate::mismatch::fitting(p, take, &[12.0 * s, 11.5 * s, 11.0 * s, 10.5 * s], words_room);
    let words_w = p.layout_no_wrap(take.to_string(), egui::FontId::proportional(tsize), theme::ink_950()).size().x.min(words_room);
    let pill = Rect::from_min_size(u(PAD - 3.0, 35.0), vec2(lead + words_w + 11.0 * s, 22.0 * s));
    let lit = hover == Some(Part::Take);
    p.rect_filled(pill, pill.height() / 2.0, if lit { theme::mix(theme::accent(), theme::fg(), 0.25) } else { theme::accent() });
    widgets::icon(p, pos2(pill.left() + 11.0 * s + 6.5 * s, pill.center().y), icons::CUBE, 13.0 * s, theme::ink_950());
    widgets::text_truncated(p, pos2(pill.left() + lead, pill.center().y), Align2::LEFT_CENTER, &Txt::new(take, tsize).weight(weight::SEMIBOLD).color(theme::ink_950()), words_room + 2.0 * s);
    if earns_one {
        let from = pill.right() + 8.0 * s;
        let left = u(close_left - 12.0, 0.0).x - from;
        let whole = tr(EARNED_ONE);
        let fits = |t: &str, size: f32| p.layout_no_wrap(t.to_string(), egui::FontId::proportional(size), theme::fg()).size().x <= left;
        let said = [11.5 * s, 11.0 * s, 10.5 * s].into_iter().find(|&z| fits(whole, z)).map(|z| (whole, z)).or_else(|| fits("+1", 12.0 * s).then_some(("+1", 12.0 * s)));
        if let Some((t, z)) = said {
            widgets::text(p, pos2(from, pill.center().y), Align2::LEFT_CENTER, &Txt::new(t, z).weight(weight::SEMIBOLD).color(theme::fg()));
        }
    }
    if let Some(sw) = switch {
        paint_switch(p, u(PAD - 3.0, SWITCH_TOP + 3.0), s, room, sw, hover == Some(Part::Switch));
    }
    paint_off(p, u(PAD - 3.0, off_top(switch.is_some()) + 3.0), s, room, hover == Some(Part::Off));
    paint_cross(p, card, close_left, s, hover);
}

/// The cross at the right end of `card` (from `close_left` in its units), its part the whole height.
fn paint_cross(p: &Painter, card: Rect, close_left: f32, s: f32, hover: Option<Part>) {
    let u = |x: f32, y: f32| card.min + vec2(x, y) * s;
    let card_size = card.size() / s;
    let zone = Rect::from_min_max(u(close_left, 0.0), card.max);
    p.line_segment([u(close_left, 17.0), u(close_left, card_size.y - 17.0)], egui::Stroke::new(1.0 * s, theme::white(0.12)));
    let on_close = hover == Some(Part::Close);
    if on_close {
        p.circle_filled(zone.center(), 15.0 * s, theme::white(0.16));
    }
    widgets::icon(p, zone.center(), icons::X, 15.0 * s, if on_close { theme::fg() } else { theme::fg_2() });
}

/// The switch's pill from `at` (its top left), at most `room` wide: a person's icon and its words on a faint ground with a thin
/// edge, lit under the pointer; while VRChat is asked, a turning ring; failed, its words in the warning's colour.
fn paint_switch(p: &Painter, at: Pos2, s: f32, room: f32, sw: &Switch, lit: bool) {
    let words = sw.label();
    let lead = 11.0 * s + 13.0 * s + 5.0 * s;
    let words_room = room - lead - 11.0 * s;
    let size = crate::mismatch::fitting(p, &words, &[11.5 * s, 11.0 * s, 10.5 * s, 10.0 * s], words_room);
    let words_w = p.layout_no_wrap(words.clone(), egui::FontId::proportional(size), theme::fg()).size().x.min(words_room);
    let pill = Rect::from_min_size(at, vec2(lead + words_w + 11.0 * s, 22.0 * s));
    let failed = matches!(sw.state, SwitchState::Failed { .. });
    let live = sw.pressable();
    p.rect_filled(pill, pill.height() / 2.0, theme::white(if live && lit { 0.16 } else { 0.08 }));
    p.rect_stroke(pill, pill.height() / 2.0, egui::Stroke::new(1.0 * s, theme::white(if live && lit { 0.34 } else { 0.18 })), egui::StrokeKind::Inside);
    let icon_at = pos2(pill.left() + 11.0 * s + 6.5 * s, pill.center().y);
    let ink = if failed { theme::WARN } else { theme::fg() };
    match sw.state {
        SwitchState::Switching => orbiters_ui::feedback::spinner(p, icon_at, 5.0 * s, 1.4 * s, theme::fg_2()),
        SwitchState::Failed { .. } => widgets::icon(p, icon_at, icons::WARNING_CIRCLE, 13.0 * s, ink),
        SwitchState::Offered => widgets::icon(p, icon_at, icons::PERSON, 13.0 * s, ink),
    }
    widgets::text_truncated(p, pos2(pill.left() + lead, pill.center().y), Align2::LEFT_CENTER, &Txt::new(&words, size).weight(weight::SEMIBOLD).color(ink), words_room + 2.0 * s);
}

/// "Don't show again" from `at` (its top left), at most `room` wide (batch 1215): a quiet ghost button, an eye struck through and
/// its words in the second ink on a faint ground, lit under the pointer. Nothing like the cross (its own words, its own row, the
/// card's left), nor like the action (the accent's pill).
fn paint_off(p: &Painter, at: Pos2, s: f32, room: f32, lit: bool) {
    let words = tr(DONT_SHOW);
    let lead = 11.0 * s + 12.0 * s + 5.0 * s;
    let words_room = room - lead - 11.0 * s;
    let size = crate::mismatch::fitting(p, words, &[11.5 * s, 11.0 * s, 10.5 * s, 10.0 * s], words_room);
    let words_w = p.layout_no_wrap(words.to_string(), egui::FontId::proportional(size), theme::fg()).size().x.min(words_room);
    let pill = Rect::from_min_size(at, vec2(lead + words_w + 11.0 * s, 22.0 * s));
    p.rect_filled(pill, pill.height() / 2.0, theme::white(if lit { 0.15 } else { 0.06 }));
    let ink = if lit { theme::fg() } else { theme::fg_2() };
    widgets::icon(p, pos2(pill.left() + 11.0 * s + 6.0 * s, pill.center().y), icons::EYE_SLASH, 12.0 * s, ink);
    widgets::text_truncated(p, pos2(pill.left() + lead, pill.center().y), Align2::LEFT_CENTER, &Txt::new(words, size).weight(weight::MEDIUM).color(ink), words_room + 2.0 * s);
}

/// The card once "Don't show again" was pressed (batch 1215), at the size it had (`tall`): an eye struck through and "You won't
/// see these cards again", under them where to turn them back on, the cross at its right end. A press anywhere on it closes it.
pub fn paint_said(p: &Painter, at: Pos2, s: f32, ground: f32, tall: bool, hover: Option<Part>) {
    let u = |x: f32, y: f32| at + vec2(x, y) * s;
    let card = Rect::from_min_size(at, card_of(tall) * s);
    let ground = if hover.is_some() { (ground + DARKER).min(0.96) } else { ground };
    p.rect_filled(card, RADIUS * s, theme::alpha(theme::ink_950(), ground));
    let close_left = CARD.x - CLOSE_W;
    let room = (close_left - 6.0 - PAD) * s;
    widgets::icon(p, u(PAD + 7.0, 21.0), icons::EYE_SLASH, 14.0 * s, theme::accent());
    let title_from = 7.0 * s + 7.0 * s + 7.0 * s;
    let title = tr(OFF_DONE);
    let size = crate::mismatch::fitting(p, title, &[13.0 * s, 12.5 * s, 12.0 * s, 11.5 * s], room - title_from);
    widgets::text_truncated(p, u(PAD, 21.0) + vec2(title_from, 0.0), Align2::LEFT_CENTER, &Txt::new(title, size).weight(weight::SEMIBOLD).color(theme::fg()), room - title_from + 2.0 * s);
    let mut job = Txt::new(tr(OFF_WHERE), 11.5 * s).color(theme::fg_2()).job(room);
    job.wrap.max_rows = if tall { 5 } else { 3 };
    let galley = p.layout_job(job);
    p.galley(u(PAD, 34.0), galley, theme::fg_2());
    paint_cross(p, card, close_left, s, hover);
}

/// The card `notice` shows now at `at`, `s` pixels a unit: the invitation, or what "Don't show again" says once pressed.
pub fn paint_notice(p: &Painter, at: Pos2, s: f32, ground: f32, notice: &WorldNotice, hover: Option<Part>) {
    if notice.off {
        paint_said(p, at, s, ground, notice.switch.is_some(), hover);
    } else {
        paint_card_with(p, at, s, ground, notice.earns == Some(1.0), notice.switch.as_ref(), hover);
    }
}

/// On the window: its size in points, and how far from the window's edges.
const WINDOW_S: f32 = 1.1;
const MARGIN: f32 = 20.0;

/// The window's card while a notice is up, in its bottom right corner. `lift`: how much of the corner the cards under it
/// take ("Talk with N4N0?", a friend's offer to look at a 3D picture together), their gaps included. Only its own
/// rectangle takes the pointer.
pub fn window(ctx: &Context, ctl: &Ctl, notice: Option<&WorldNotice>, lift: f32) {
    let now = crate::controller::explorer::now_ms();
    let Some(notice) = notice.filter(|n| n.up(now)) else { return };
    let screen = ctx.content_rect();
    let size = self::size(notice) * WINDOW_S;
    let rect = Rect::from_min_size(pos2(screen.right() - MARGIN - size.x, screen.bottom() - MARGIN - size.y - lift), size);
    let id = Id::unique(("orbiters-world-notice", notice.id));
    let shown = opacity(notice, now);
    orbiters_ui::front::area(ctx, id, Order::Foreground, false).fixed_pos(screen.min).interactable(true).show(ctx, |ui| {
        let mut p = ui.painter().clone();
        p.multiply_opacity(shown);
        let card = ui.interact(rect, id.with("card"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let part = |at: Option<Pos2>| at.and_then(|h| part_of(notice, ((h - rect.min) / WINDOW_S).to_pos2()));
        let hover = part(card.hover_pos());
        // Pointed at: its time starts again (batch 1201 B).
        let said = Id::new(("orbiters-world-notice-pointed", notice.id));
        let mut last = ctx.data(|d| d.get_temp::<std::time::Instant>(said));
        if pointed_due(&mut last, hover.is_some(), std::time::Instant::now()) {
            ctl.explorer(Command::NoticePointed { id: notice.id });
        }
        ctx.data_mut(|d| {
            if let Some(at) = last {
                d.insert_temp(said, at);
            } else {
                d.remove::<std::time::Instant>(said);
            }
        });
        if hover.is_some() {
            // A pointer resting still moves nothing: a frame comes to say it again.
            ctx.request_repaint_after(POINTED_EVERY);
        }
        let card = match (hover, notice.switch.as_ref()) {
            _ if notice.off => card,
            (Some(Part::Close), _) => card.on_hover_text(tr(NOT_NOW)),
            (Some(Part::Off), _) => card.on_hover_text(tr(DONT_SHOW_WHY)),
            (Some(Part::Switch), Some(sw)) => card.on_hover_text(sw.hint()),
            _ => card.on_hover_text(why(notice)),
        };
        paint_notice(&p, rect.min, WINDOW_S, WINDOW_GROUND, notice, hover);
        if card.clicked() {
            if let Some(command) = command(notice, part(card.interact_pointer_pos())) {
                ctl.explorer(command);
            }
        }
    });
    // Frames only while it fades; else the next is when its fade out starts.
    match still_for_ms(notice, now) {
        0 => ctx.request_repaint_after(std::time::Duration::from_millis(16)),
        ms => ctx.request_repaint_after(std::time::Duration::from_millis(ms)),
    }
}

/// What a press on `part` of `notice` asks (the switch only while it takes one).
pub fn command(notice: &WorldNotice, part: Option<Part>) -> Option<Command> {
    Some(match part {
        Some(Part::Close) => Command::NoticeDismiss { id: notice.id },
        _ if notice.off => Command::NoticeDismiss { id: notice.id },
        Some(Part::Off) => Command::NoticeOff { id: notice.id },
        Some(Part::Switch) if notice.switch.as_ref().is_some_and(Switch::pressable) => Command::NoticeSwitch { id: notice.id },
        Some(Part::Switch) => return None,
        _ => Command::NoticeTake { id: notice.id },
    })
}

/// In a headset: pixels a unit of its picture, the picture's size (the card alone, so a laser's place on it is a place on
/// the card), its width in the play space, and where it is put: `distance` ahead of the eyes, `below` their line and
/// `right` of it, in metres. Its words are about 1° high there, as VRChat's own small labels.
pub const VR_S: f32 = 2.2;
/// [`CARD`]'s picture (a friend alert's).
pub const VR_PX: [u32; 2] = [634, 146];
/// The world notice's ([`CARD_TALL`]), and with its switch ([`CARD_TALLER`]).
pub const VR_TALL_PX: [u32; 2] = [634, 211];
pub const VR_TALLER_PX: [u32; 2] = [634, 277];
pub const VR_WIDTH_M: f32 = 0.22;
pub struct Spot {
    pub distance: f32,
    pub below: f32,
    pub right: f32,
}
/// Where the cards that share its place go (a friend alert, the avatar gun's notices, a picture just taken): about 17° right and
/// 19° down.
pub const VR_SPOT: Spot = Spot { distance: 0.62, below: 0.21, right: 0.19 };
/// Where the world notice goes, on arriving in a world (batch 1215, Enzo: "put the 3D picture pop up lower when entering a world"):
/// about 32° down and 16° right. At [`VR_SPOT`] it came 19° under the eyes' level, measured from level whatever the head's pitch,
/// which is where the eyes rest when a world opens (people look a little down, at the spawn and the floor ahead): it sat in what
/// they looked at. Here its top edge is 29° down, under that, still before the chest (not the floor: 0.36 m under the eyes) and
/// facing them, its words still about a degree high at the 0.70 m it lies from them.
pub const VR_ARRIVAL_SPOT: Spot = Spot { distance: 0.58, below: 0.36, right: 0.17 };

/// The headset's picture of `notice`, whatever it shows now ([`paint_notice`] at [`VR_S`]).
pub fn paint_vr_notice(p: &Painter, notice: &WorldNotice, hover: Option<Part>) {
    paint_notice(p, Pos2::ZERO, VR_S, GROUND, notice, hover);
}

/// The headset's picture: the card at [`VR_S`]. `hover`: the part a laser is on.
pub fn paint_vr(p: &Painter, earns_one: bool, hover: Option<Part>) {
    paint_card(p, Pos2::ZERO, VR_S, GROUND, earns_one, hover);
}

/// [`paint_vr`] with its switch (the taller picture, [`VR_TALL_PX`]).
pub fn paint_vr_with(p: &Painter, earns_one: bool, switch: Option<&Switch>, hover: Option<Part>) {
    paint_card_with(p, Pos2::ZERO, VR_S, GROUND, earns_one, switch, hover);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notice(until_ms: u64, for_ms: u64) -> WorldNotice {
        WorldNotice { id: 1, world_id: "wrld_x".into(), world_name: String::new(), earns: Some(1.0), until_ms, for_ms, switch: None, off: false }
    }

    /// Batch 1201 B: a surface says the card is pointed at once when the pointing starts, then once a second while it lasts,
    /// and starts again at once after the pointer left.
    #[test]
    fn pointing_is_said_at_once_then_once_a_second() {
        let t0 = std::time::Instant::now();
        let at = |ms: u64| t0 + std::time::Duration::from_millis(ms);
        let mut last = None;
        assert!(!pointed_due(&mut last, false, at(0)));
        assert!(pointed_due(&mut last, true, at(0)), "at once");
        assert!(!pointed_due(&mut last, true, at(16)) && !pointed_due(&mut last, true, at(999)));
        assert!(pointed_due(&mut last, true, at(1_000)), "a second later");
        assert!(!pointed_due(&mut last, false, at(1_100)) && last.is_none(), "left");
        assert!(pointed_due(&mut last, true, at(1_200)), "back on it: at once");
        // Said well before its fade out could start, whatever its time left.
        assert!(POINTED_EVERY.as_millis() as u64 + FADE_OUT_MS < crate::controller::explorer::NOTICE_MS);
    }

    #[test]
    fn its_words_are_in_every_language() {
        for language in orbiters_i18n::Language::TRANSLATED {
            for words in [NOTICE_TITLE, NOTICE_WHY, NOTICE_EARNS, TAKE, EARNED_ONE, NOT_NOW, DONT_SHOW, DONT_SHOW_WHY, OFF_DONE, OFF_WHERE] {
                let said = orbiters_i18n::in_language(language, || tr(words).to_string());
                assert!(said != words, "{language:?}: {words}");
            }
        }
    }

    #[test]
    fn it_says_the_point_only_when_the_server_said_a_picture_here_earns_one() {
        let mut n = notice(10, 10);
        orbiters_i18n::in_language(orbiters_i18n::Language::En, || {
            assert_eq!(why(&n), NOTICE_EARNS);
            n.earns = None;
            assert_eq!(why(&n), NOTICE_WHY);
            n.earns = Some(0.5);
            assert_eq!(why(&n), NOTICE_WHY, "a world with none earns 1 (ranks may be used by unshared ones): no promise of less");
        });
    }

    /// Request20: the cross is the card's right end, its whole height; anywhere else on the card takes a 3D picture;
    /// off the card, nothing (what is behind it gets the press).
    #[test]
    fn the_cross_is_the_right_end_and_the_rest_takes_a_picture() {
        assert_eq!(part_at(pos2(20.0, 20.0)), Some(Part::Take));
        assert_eq!(part_at(pos2(CARD.x - CLOSE_W - 1.0, SWITCH_TOP - 2.0)), Some(Part::Take));
        // Batch 1215: its last row, left of the cross, is "Don't show again"; the cross's part is still the whole height beside it.
        assert_eq!(part_at(pos2(20.0, CARD_TALL.y - 4.0)), Some(Part::Off));
        assert_eq!(part_at(pos2(CARD.x - CLOSE_W + 1.0, CARD_TALL.y - 1.0)), Some(Part::Close));
        assert_eq!(part_at(pos2(CARD.x - CLOSE_W + 1.0, 1.0)), Some(Part::Close));
        assert_eq!(part_at(pos2(CARD.x - 1.0, CARD_TALL.y - 1.0)), Some(Part::Close));
        assert_eq!(part_at(pos2(CARD.x + 1.0, 10.0)), None);
        assert_eq!(part_at(pos2(10.0, -1.0)), None);
        assert_eq!(part_at_uv([0.98, 0.5]), Some(Part::Close));
        assert_eq!(part_at_uv([0.3, 0.4]), Some(Part::Take));
        assert_eq!(part_at_uv([0.3, 0.9]), Some(Part::Off));
        // Its rows' keys lie on their parts, the switch's too.
        for tall in [false, true] {
            let switch = tall.then(|| Switch { avatar_id: "avtr_x".into(), name: None, state: crate::controller::notice_switch::SwitchState::Offered });
            for (part, r) in keyed(switch.as_ref()) {
                assert_eq!(part_at_in(r.center(), tall), Some(part), "tall {tall}");
            }
        }
        // In a headset its picture is the card alone, and the cross is a laser's size there.
        assert!((VR_PX[0] as f32 - CARD.x * VR_S).abs() < 1.0 && (VR_PX[1] as f32 - CARD.y * VR_S).abs() < 1.0);
        let metres = VR_WIDTH_M / CARD.x;
        assert!(CLOSE_W * metres >= 0.039 && CARD.y * metres >= 0.05, "{} x {} m", CLOSE_W * metres, CARD.y * metres);
        // Its title about a degree high where it is put.
        let title_m = 13.5 * metres;
        let degrees = (title_m / VR_SPOT.distance).atan().to_degrees();
        assert!((0.85..1.3).contains(&degrees), "{degrees}°");
    }

    /// Request20: it fades in, stays, fades out over the end of its time and is gone after it; frames are needed only while
    /// it fades. Its time is the controller's 12 s.
    #[test]
    fn it_goes_by_itself_after_its_time_with_a_fade() {
        use crate::controller::explorer::NOTICE_MS;
        assert_eq!(NOTICE_MS, 12_000);
        let came = 1_000_000;
        let n = notice(came + NOTICE_MS, NOTICE_MS);
        assert_eq!(opacity(&n, came), 0.0);
        assert!((opacity(&n, came + FADE_IN_MS / 2) - 0.5).abs() < 0.01);
        assert_eq!(opacity(&n, came + FADE_IN_MS), 1.0);
        assert_eq!(opacity(&n, came + 6_000), 1.0);
        assert!((opacity(&n, came + NOTICE_MS - FADE_OUT_MS / 2) - 0.5).abs() < 0.01);
        assert_eq!(opacity(&n, came + NOTICE_MS), 0.0);
        assert!(n.up(came + NOTICE_MS - 1) && !n.up(came + NOTICE_MS));
        // No frame while it stands still: the next is when its fade out starts.
        assert_eq!(still_for_ms(&n, came + 2_000), NOTICE_MS - 2_000 - FADE_OUT_MS);
        assert_eq!(still_for_ms(&n, came + 100), 0, "fading in");
        assert_eq!(still_for_ms(&n, came + NOTICE_MS - 300), 0, "fading out");
    }

    #[test]
    fn its_face_paints_in_every_language_and_fits() {
        for language in orbiters_i18n::Language::TRANSLATED {
            let mut canvas = crate::overlay::Canvas::new(VR_TALL_PX[0], VR_TALL_PX[1]);
            orbiters_i18n::in_language(language, || {
                for hover in [None, Some(Part::Take), Some(Part::Close), Some(Part::Off)] {
                    for _ in 0..2 {
                        canvas.paint(0.0, |p| paint_vr(p, true, hover));
                    }
                }
                let said = WorldNotice { off: true, ..notice(10, 10) };
                for _ in 0..2 {
                    canvas.paint(0.0, |p| paint_vr_notice(p, &said, None));
                }
            });
            assert!(canvas.pixels().iter().any(|&b| b != 0), "{language:?}: painted");
        }
    }

    /// Batch 1215: once "Don't show again" was pressed the card says so, whole at once, for its few seconds and no more (pointing at it
    /// keeps it no longer), and a press anywhere on it closes it; before, its own row asks to turn these cards off, and its cross
    /// only closes it.
    #[test]
    fn dont_show_again_says_where_to_turn_them_back_on_then_goes() {
        use crate::controller::explorer::OFF_SAID_MS;
        let came = 1_000_000;
        let mut n = notice(came + crate::controller::explorer::NOTICE_MS, crate::controller::explorer::NOTICE_MS);
        assert_eq!(command(&n, Some(Part::Off)), Some(Command::NoticeOff { id: 1 }));
        assert_eq!(command(&n, Some(Part::Close)), Some(Command::NoticeDismiss { id: 1 }), "its cross: this card only");
        let pressed = came + 4_000;
        n.turned_off(pressed);
        assert!(n.off && n.up(pressed + OFF_SAID_MS - 1) && !n.up(pressed + OFF_SAID_MS));
        assert_eq!(opacity(&n, pressed), 1.0, "whole at once");
        assert!(!n.pointed(pressed + 1_000), "pointing at it keeps it no longer");
        for part in [Part::Take, Part::Off, Part::Close] {
            assert_eq!(command(&n, Some(part)), Some(Command::NoticeDismiss { id: 1 }), "{part:?}");
        }
        assert_eq!(part_of(&n, pos2(20.0, 20.0)), Some(Part::Close));
        assert_eq!(keyed_of(&n).len(), 1);
    }

    /// Batch 1215 (Enzo: "put the 3D picture pop up lower when entering a world"): it comes lower than the place it shared with
    /// the other cards, under where the eyes rest, and still to the right.
    #[test]
    fn on_arriving_it_comes_lower_than_before() {
        let deg = |s: &Spot| (s.below / s.distance).atan().to_degrees();
        assert!(deg(&VR_ARRIVAL_SPOT) > deg(&VR_SPOT) + 10.0, "{} vs {}", deg(&VR_ARRIVAL_SPOT), deg(&VR_SPOT));
        assert!(VR_ARRIVAL_SPOT.right > 0.1);
        let half = VR_WIDTH_M * CARD_TALL.y / CARD_TALL.x / 2.0;
        assert!(((VR_ARRIVAL_SPOT.below - half) / VR_ARRIVAL_SPOT.distance).atan().to_degrees() >= 25.0, "its top edge under where the eyes rest");
        assert!((VR_TALL_PX[1] as f32 - CARD_TALL.y * VR_S).abs() < 1.0 && (VR_TALLER_PX[1] as f32 - CARD_TALLER.y * VR_S).abs() < 1.0);
    }
}
