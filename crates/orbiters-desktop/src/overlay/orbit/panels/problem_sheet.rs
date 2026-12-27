//! "Report a problem" (batch 1235, "Add a bug button at the top of the overlay menu"): from the bug over every page, one press for what went wrong, a few
//! words if the person wants (spoken, or typed), the small picture of what showed when the bug was pressed, and Send ([`crate::problem_report`]).
//! The words' field lies over the place its keys come up in, so that what is written always shows.

use super::*;
use crate::problem_report::{Sending, What};
use orbiters_i18n::{mark, tr};
use orbiters_n4n0_core::menu::KeyboardLayout;

pub const TITLE: &str = mark("Report a problem");
pub const OPEN_WHY: &str = mark("Tell Orbiters what went wrong, with a picture of this moment.");

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProblemFacts {
    pub what: Option<What>,
    pub words: String,
    pub cursor: orbiters_n4n0_core::menu::FieldCursor,
    pub typing: bool,
    /// The page's own keys show: typing, in a headset.
    pub keys: bool,
    pub keyboard: KeyboardLayout,
    pub dictating: bool,
    pub can_dictate: bool,
    /// The picture goes with it.
    pub with_picture: bool,
    /// The picture, by its number and size; its texture is made as the page is painted.
    pub shot: Option<(u64, [usize; 2])>,
    pub picture: Option<egui::TextureId>,
    pub sending: Sending,
    pub signed_in: bool,
}

const X: f32 = 24.0;
const LEFT_W: f32 = 620.0;
const RIGHT_X: f32 = X + LEFT_W + 24.0;
const RIGHT_W: f32 = 1000.0 - RIGHT_X;
const HEAD_Y: f32 = 24.0;
const CHIPS_TOP: f32 = 46.0;
const CHIP_H: f32 = 56.0;
const CHIP_GAP: f32 = 10.0;
const FIELD_TOP: f32 = CHIPS_TOP + 3.0 * CHIP_H + 3.0 * CHIP_GAP + 8.0;
const FIELD_H: f32 = 58.0;
const KEY_H: f32 = 44.0;
const KEY_GAP: f32 = 6.0;
const KEYS_TOP: f32 = 564.0 - 5.0 * KEY_H - 4.0 * KEY_GAP;
const NOTES_TOP: f32 = FIELD_TOP + FIELD_H + 24.0;
const PICTURE_H: f32 = 236.0;
const SWITCH_TOP: f32 = CHIPS_TOP + PICTURE_H + 10.0;
const SWITCH_H: f32 = 48.0;
const SEND_H: f32 = 60.0;
const SEND_TOP: f32 = 564.0 - SEND_H;

fn chip_rect(i: usize) -> Rect {
    let w = (LEFT_W - CHIP_GAP) / 2.0;
    r(X + (i % 2) as f32 * (w + CHIP_GAP), CHIPS_TOP + (i / 2) as f32 * (CHIP_H + CHIP_GAP), w, CHIP_H)
}

fn field_rect() -> Rect {
    r(X, FIELD_TOP, LEFT_W, FIELD_H)
}

fn mic_rect() -> Rect {
    let f = field_rect();
    Rect::from_center_size(pos2(f.right() - FIELD_H / 2.0, f.center().y), Vec2::splat(FIELD_H - 10.0))
}

fn picture_rect() -> Rect {
    r(RIGHT_X, CHIPS_TOP, RIGHT_W, PICTURE_H)
}

fn switch_rect() -> Rect {
    r(RIGHT_X, SWITCH_TOP, RIGHT_W, SWITCH_H)
}

fn send_rect() -> Rect {
    r(RIGHT_X, SEND_TOP, RIGHT_W, SEND_H)
}

fn again_rect() -> Rect {
    r(512.0 - 170.0, 400.0, 340.0, 56.0)
}

/// Whether what the person wrote is gone to Orbiters, and the page says so in the form's place.
fn sent(f: &ProblemFacts) -> bool {
    matches!(f.sending, Sending::Sent { .. })
}

fn can_send(f: &ProblemFacts) -> bool {
    f.what.is_some() && f.sending != Sending::Sending
}

fn keys(layout: KeyboardLayout) -> Vec<(Action, Rect, char)> {
    let rows: [&str; 4] = match layout {
        KeyboardLayout::Qwerty => ["1234567890", "qwertyuiop", "asdfghjkl'", "zxcvbnm,.?"],
        KeyboardLayout::Azerty => ["1234567890", "azertyuiop", "qsdfghjklm", "wxcvbn',.?"],
    };
    let w = (LEFT_W - 9.0 * KEY_GAP) / 10.0;
    let mut out = Vec::new();
    for (n, row) in rows.iter().enumerate() {
        for (i, c) in row.chars().enumerate() {
            out.push((Action::ProblemType(c), r(X + i as f32 * (w + KEY_GAP), KEYS_TOP + n as f32 * (KEY_H + KEY_GAP), w, KEY_H), c));
        }
    }
    let at = |from: f32, units: f32| r(X + from * (w + KEY_GAP), KEYS_TOP + 4.0 * (KEY_H + KEY_GAP), units * w + (units - 1.0) * KEY_GAP, KEY_H);
    out.push((Action::ProblemType('!'), at(0.0, 1.0), '!'));
    out.push((Action::ProblemType(' '), at(1.0, 5.0), ' '));
    out.push((Action::ProblemType('-'), at(6.0, 1.0), '-'));
    out.push((Action::ProblemBackspace, at(7.0, 2.0), '\u{8}'));
    out.push((Action::ProblemKeysAway, at(9.0, 1.0), '\u{1b}'));
    out
}

pub(super) fn items(facts: &Facts) -> Vec<Item> {
    let f = &facts.problem;
    if sent(f) {
        return vec![Item { action: Action::ProblemAgain, rect: again_rect(), look: Look::ProblemAgain }];
    }
    let mut out: Vec<Item> = What::ALL.iter().enumerate().map(|(i, w)| Item { action: Action::ProblemWhat(*w), rect: chip_rect(i), look: Look::ProblemWhat(*w) }).collect();
    out.push(Item { action: Action::ProblemField, rect: field_rect(), look: Look::ProblemField });
    // Inside the field, at its right end: after it, so a press there listens.
    if f.can_dictate {
        out.push(Item { action: Action::ProblemMic, rect: mic_rect(), look: Look::ProblemMic });
    }
    if f.shot.is_some() {
        out.push(Item { action: Action::ProblemPicture, rect: switch_rect(), look: Look::ProblemPicture });
    }
    out.push(Item { action: if can_send(f) { Action::ProblemSend } else { Action::Idle }, rect: send_rect(), look: Look::ProblemSend });
    if f.keys {
        out.extend(keys(f.keyboard).into_iter().map(|(action, rect, c)| Item { action, rect, look: Look::ProblemKey(c) }));
    }
    out
}

fn fill(hovered: bool, pressed: bool) -> Color32 {
    if pressed { look::tile_down() } else if hovered { look::tile_hover() } else { look::tile() }
}

/// A line that wraps, from `y`; where the next one goes.
fn note(p: &Painter, x: f32, y: f32, width: f32, words: &str, size: f32, ink: Color32) -> f32 {
    let galley = p.layout_job(egui::text::LayoutJob::simple(words.to_string(), look::font(size, weight::MEDIUM), ink, width));
    let high = galley.size().y;
    p.galley(pos2(x, y), galley, ink);
    y + high + 8.0
}

pub(super) fn draw_item(p: &Painter, item: &Item, facts: &Facts, hovered: bool, pressed: bool) {
    let f = &facts.problem;
    let rect = item.rect;
    match item.look {
        Look::ProblemWhat(what) => {
            let on = f.what == Some(what);
            let radius = look::radius(look::ROW_RADIUS);
            let ink = if on {
                p.tile_filled(rect, radius, look::solid(look::accent(), look::tone(hovered, pressed)));
                look::on(look::accent())
            } else {
                p.tile_filled(rect, radius, fill(hovered, pressed));
                look::label()
            };
            let glyph = match what {
                What::HearsNot => icons::MICROPHONE_SLASH,
                What::Menu => icons::SQUARES_FOUR,
                What::Missing => icons::EYE_SLASH,
                What::Slow => icons::GAUGE,
                What::Closed => icons::POWER,
                What::Other => icons::DOTS_THREE,
            };
            widgets::icon(p, pos2(rect.left() + 30.0, rect.center().y), glyph, 24.0, ink);
            paint_fitted(p, pos2(rect.left() + 56.0, rect.center().y), Align2::LEFT_CENTER, tr(what.words()), 18.0, weight::SEMIBOLD, rect.width() - 68.0, 13.0, ink);
        }
        Look::ProblemField => {
            let radius = look::radius(rect.height() / 2.0);
            p.tile_filled(rect, radius, if f.typing { look::tile_down() } else { fill(hovered, pressed) });
            if f.typing || f.dictating {
                p.tile_stroke(rect, radius, Stroke::new(1.5, theme::alpha(look::accent(), 0.7)), egui::StrokeKind::Inside);
            }
            let hint = if f.dictating { tr("Listening… say what went wrong") } else { tr("Say more, if you want") };
            let room = rect.width() - 24.0 - if f.can_dictate { FIELD_H + 4.0 } else { 20.0 };
            draw_field_text(p, rect.left() + 24.0, rect.center().y, room, &f.words, hint, f.cursor, look::font(18.0, weight::MEDIUM), look::label(), look::muted(), look::label(), f.typing);
        }
        Look::ProblemMic => {
            let lit = f.dictating;
            let ink = if lit { look::on(look::accent()) } else { look::label() };
            if lit || hovered || pressed {
                p.circle_filled(rect.center(), rect.width() / 2.0, if lit { look::solid(look::accent(), look::tone(hovered, pressed)) } else { fill(hovered, pressed) });
            }
            widgets::icon(p, rect.center(), if lit { icons::SQUARE } else { icons::MICROPHONE }, 24.0, ink);
        }
        Look::ProblemPicture => {
            p.tile_filled(rect, look::radius(look::ROW_RADIUS), fill(hovered, pressed));
            paint_fitted(p, pos2(rect.left() + 18.0, rect.center().y), Align2::LEFT_CENTER, tr("Send this picture"), 17.0, weight::SEMIBOLD, rect.width() - 90.0, 12.0, look::label());
            let track = Rect::from_center_size(pos2(rect.right() - 40.0, rect.center().y), vec2(46.0, 26.0));
            p.rect_filled(track, 13.0, if f.with_picture { look::accent() } else { look::tile_down() });
            let x = if f.with_picture { track.right() - 13.0 } else { track.left() + 13.0 };
            p.circle_filled(pos2(x, track.center().y), 10.0, if f.with_picture { look::on(look::accent()) } else { look::label() });
        }
        Look::ProblemSend => {
            let radius = look::radius(rect.height() / 2.0);
            let (words, ink) = if f.sending == Sending::Sending {
                p.tile_filled(rect, radius, look::tile());
                (tr("Sending…"), look::label())
            } else if can_send(f) {
                p.tile_filled(rect, radius, look::solid(look::accent(), look::tone(hovered, pressed)));
                (tr("Send to Orbiters"), look::on(look::accent()))
            } else {
                p.tile_filled(rect, radius, look::tile());
                (tr("Choose what went wrong"), look::muted())
            };
            let (words, font) = fitted(p, words, 19.0, weight::SEMIBOLD, rect.width() - 80.0, 12.0);
            let wide = p.layout_no_wrap(words.clone(), font.clone(), ink).size().x;
            let icon = can_send(f);
            let start = rect.center().x - (wide + if icon { 32.0 } else { 0.0 }) / 2.0;
            if icon {
                widgets::icon(p, pos2(start + 11.0, rect.center().y), icons::PAPER_PLANE_TILT, 21.0, ink);
            }
            p.text(pos2(start + if icon { 32.0 } else { 0.0 }, rect.center().y), Align2::LEFT_CENTER, words, font, ink);
        }
        Look::ProblemAgain => {
            p.tile_filled(rect, look::radius(rect.height() / 2.0), fill(hovered, pressed));
            paint_fitted(p, rect.center(), Align2::CENTER_CENTER, tr("Report something else"), 18.0, weight::SEMIBOLD, rect.width() - 40.0, 12.0, look::label());
        }
        Look::ProblemKey(c) => {
            p.tile_filled(rect, look::radius(10.0), fill(hovered, pressed));
            match c {
                '\u{8}' => widgets::icon(p, rect.center(), icons::BACKSPACE, 22.0, look::label()),
                '\u{1b}' => widgets::icon(p, rect.center(), icons::CARET_DOWN, 22.0, look::label()),
                ' ' => {}
                c => {
                    let shown: String = if social_sheet::typed(&f.words, c).chars().next().is_some_and(char::is_uppercase) { c.to_uppercase().collect() } else { c.to_string() };
                    p.text(rect.center(), Align2::CENTER_CENTER, shown, look::font(20.0, weight::SEMIBOLD), look::label());
                }
            }
        }
        _ => {}
    }
}

/// What the page says of the report's way, over Send.
fn way(f: &ProblemFacts) -> Option<&'static str> {
    match f.sending {
        Sending::Unreached => Some(tr("Orbiters could not be reached. Nothing was sent: try again.")),
        Sending::Refused => Some(tr("Orbiters did not take it. Nothing was kept: try again later.")),
        _ => None,
    }
}

pub(super) fn draw_page(p: &Painter, facts: &Facts) {
    let f = &facts.problem;
    if let Sending::Sent { picture } = f.sending {
        let mid = 512.0;
        p.circle_filled(pos2(mid, 170.0), 44.0, look::accent());
        widgets::icon(p, pos2(mid, 170.0), icons::CHECK, 46.0, look::on(look::accent()));
        paint_fitted(p, pos2(mid, 256.0), Align2::CENTER_CENTER, tr("Sent. Thank you!"), 28.0, weight::BOLD, 800.0, 18.0, look::label());
        let line = match picture {
            Some(true) => tr("Orbiters has your report and its picture."),
            Some(false) => tr("Orbiters has your report. Its picture could not be kept."),
            None => tr("Orbiters has your report."),
        };
        paint_fitted(p, pos2(mid, 300.0), Align2::CENTER_CENTER, line, 17.0, weight::MEDIUM, 860.0, 12.0, look::muted());
        return;
    }
    text(p, pos2(X + 2.0, HEAD_Y), Align2::LEFT_CENTER, tr("What went wrong?"), 18.0, weight::SEMIBOLD, look::label());
    let frame = picture_rect();
    text(p, pos2(frame.left() + 2.0, HEAD_Y), Align2::LEFT_CENTER, tr("This moment"), 18.0, weight::SEMIBOLD, look::label());
    p.tile_filled(frame, look::radius(look::ROW_RADIUS), look::tile());
    match (f.picture, f.shot) {
        (Some(texture), Some((_, [w, h]))) => {
            // Whole, as large as it goes.
            let inner = frame.shrink(8.0);
            let k = (inner.width() / w.max(1) as f32).min(inner.height() / h.max(1) as f32);
            let at = Rect::from_center_size(inner.center(), vec2(w as f32 * k, h as f32 * k));
            let tint = if f.with_picture { Color32::WHITE } else { Color32::from_white_alpha(70) };
            p.add(egui::epaint::RectShape::filled(at, look::radius(12.0), tint).with_texture(texture, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))));
        }
        _ => {
            widgets::icon(p, frame.center() - vec2(0.0, 16.0), icons::IMAGES, 34.0, look::muted());
            paint_fitted(p, frame.center() + vec2(0.0, 20.0), Align2::CENTER_CENTER, tr("No picture of this moment"), 15.0, weight::MEDIUM, frame.width() - 24.0, 11.0, look::muted());
        }
    }
    let mut y = if f.shot.is_some() { SWITCH_TOP + SWITCH_H + 10.0 } else { SWITCH_TOP };
    if f.shot.is_some() {
        y = note(p, RIGHT_X + 2.0, y, RIGHT_W - 4.0, tr("Small on purpose: names in it can't be read."), 13.5, look::muted());
    }
    if let Some(line) = way(f) {
        note(p, RIGHT_X + 2.0, y, RIGHT_W - 4.0, line, 14.5, theme::WARN);
    }
    if !f.keys {
        let y = note(p, X + 2.0, NOTES_TOP, LEFT_W - 4.0, tr("Goes with it: N4N0's version, your system's version and the last lines N4N0 wrote about what it was doing, without names, folders or addresses."), 14.5, look::muted());
        let who = if f.signed_in { tr("Sent with your Orbiters account, so that we can answer you.") } else { tr("Sent without a name: you are not signed in to Orbiters.") };
        let y = note(p, X + 2.0, y, LEFT_W - 4.0, who, 14.5, look::muted());
        note(p, X + 2.0, y, LEFT_W - 4.0, tr("Nothing leaves this computer before you press Send."), 14.5, look::muted());
    }
}

pub(super) fn caption(action: Action, facts: &Facts) -> Option<(String, String)> {
    Some(match action {
        Action::Problem => (tr(TITLE).into(), tr(OPEN_WHY).into()),
        Action::ProblemMic if facts.problem.dictating => (tr("Stop listening").into(), String::new()),
        Action::ProblemMic => (tr("Say it").into(), tr("N4N0 listens and writes what you say in the field.").into()),
        Action::ProblemPicture => (tr("Send this picture").into(), tr("Small on purpose: names in it can't be read.").into()),
        Action::ProblemSend => (tr("Send to Orbiters").into(), tr("Nothing leaves this computer before you press Send.").into()),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(problem: ProblemFacts) -> Facts {
        Facts { sheet: Some(Sheet::Problem), problem, ..Default::default() }
    }

    /// Everything that can be pressed is on the page, clear of everything else, the keys up or not; only the microphone lies in its field.
    #[test]
    fn nothing_lies_over_anything_else_with_the_keys_up_or_not() {
        for keys in [false, true] {
            let facts = page(ProblemFacts { keys, typing: keys, can_dictate: true, shot: Some((1, [400, 400])), ..Default::default() });
            let items = items(&facts);
            for (i, a) in items.iter().enumerate() {
                assert!(Rect::from_min_size(Pos2::ZERO, vec2(1024.0, 576.0)).contains_rect(a.rect), "{:?} is on the page", a.look);
                for b in &items[i + 1..] {
                    if (a.look, b.look) != (Look::ProblemField, Look::ProblemMic) {
                        assert!(!a.rect.expand(1.0).intersects(b.rect), "{:?} and {:?}, keys {keys}", a.look, b.look);
                    }
                }
            }
        }
        assert!(field_rect().bottom() + 6.0 <= KEYS_TOP, "what is written shows over the keys");
    }

    /// Send waits for what went wrong, and once it is sent the form is no more there to be sent again.
    #[test]
    fn send_waits_for_what_went_wrong_and_goes_once() {
        let action = |f: ProblemFacts| items(&page(f)).iter().find(|i| i.look == Look::ProblemSend).map(|i| i.action);
        assert_eq!(action(ProblemFacts::default()), Some(Action::Idle));
        assert_eq!(action(ProblemFacts { what: Some(What::Slow), ..Default::default() }), Some(Action::ProblemSend));
        assert_eq!(action(ProblemFacts { what: Some(What::Slow), sending: Sending::Sending, ..Default::default() }), Some(Action::Idle));
        assert_eq!(action(ProblemFacts { what: Some(What::Slow), sending: Sending::Unreached, ..Default::default() }), Some(Action::ProblemSend), "again");
        assert_eq!(action(ProblemFacts { what: Some(What::Slow), sending: Sending::Sent { picture: None }, ..Default::default() }), None);
    }
}
