//! VRChat's own avatar card around the thumbnail being made (batch 1234), as My Avatar shows it in Unity
//! (`VrcAvatarCard.cs` and `vrc-avatar-card.uss` of the Orbiters Toolkit, measured on the game at 1:1): the picture is judged
//! where it will be seen, cropped to the card's strip, under its badges and over the avatar's name and maker.
//!
//! Every measure below is the reference's, in its own units: the stage is [`STAGE_H`] high and the whole is scaled to the room.
//! The colours are VRChat's, whatever the app's look.

use egui::epaint::text::VariationCoords;
use egui::text::{LayoutJob, TextFormat};
use egui::{pos2, vec2, Align, Color32, FontId, Galley, Painter, Pos2, Rect, Stroke, TextureHandle, Ui, Vec2};
use orbiters_core::avatar_search::Rank;
use orbiters_i18n::tr;
use orbiters_ui::{feedback, fonts, paint, theme};
use std::sync::Arc;

/// The menu's backdrop behind the card, and the card in it.
const STAGE_H: f32 = 270.0;
const CARD: Vec2 = vec2(228.0, 234.0);
const MARGIN: f32 = 8.0;
const PAD: f32 = 4.0;
/// The picture's strip: a 4:3 picture as wide as it, cut above and below.
const MEDIA: Vec2 = vec2(220.0, 127.0);
const BADGE: f32 = 25.0;
const TITLE_LINE: f32 = 26.0;
const TITLE_LEAST: f32 = 39.0;

const BACKDROP: Color32 = Color32::from_rgb(0x0c, 0x0e, 0x14);
const FRAME: Color32 = Color32::from_rgb(0x2e, 0x32, 0x3e);
const BODY_TOP: Color32 = Color32::from_rgb(0x21, 0x24, 0x2d);
const EMPTY: Color32 = Color32::from_rgb(0x1a, 0x1a, 0x1a);
const NAME: Color32 = Color32::from_rgb(0xba, 0xba, 0xba);
const AUTHOR: Color32 = Color32::from_rgb(0x55, 0x82, 0x8a);
const LIVE: Color32 = Color32::from_rgb(0x00, 0xda, 0x6d);

fn tint(r: u8, g: u8, b: u8, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, (a * 255.0).round() as u8)
}

/// Where the card's parts are in a stage on screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Places {
    /// Screen points for one of the reference's.
    pub scale: f32,
    pub card: Rect,
    /// The strip of the picture that VRChat shows.
    pub media: Rect,
    /// The whole 4:3 picture, the part over and under [`Self::media`] cut: what a drag, the text and the focus dot go by.
    pub picture: Rect,
}

pub(super) fn places(stage: Rect) -> Places {
    let scale = stage.height() / STAGE_H;
    let card = Rect::from_center_size(stage.center(), CARD * scale);
    let media = Rect::from_min_size(card.min + Vec2::splat(PAD * scale), MEDIA * scale);
    let picture = Rect::from_center_size(media.center(), vec2(media.width(), media.width() * 0.75));
    Places { scale, card, media, picture }
}

/// Whose card it is.
#[derive(Clone, Debug, Default)]
pub(super) struct About {
    pub name: String,
    /// Whoever uploaded it, as VRChat names them; empty: the person themselves, not signed in.
    pub author: String,
    pub android: bool,
    pub rank: Option<Rank>,
}

/// The picture on it.
#[derive(Clone, Copy)]
pub(super) enum Shown<'a> {
    /// None yet.
    Waiting,
    Live(&'a TextureHandle),
    /// A picture picked from the computer.
    Picked(&'a TextureHandle),
}

/// The menu's backdrop with the card in the middle of it and the ones beside it, faint, cut by its edges.
pub(super) fn show(ui: &Ui, stage: Rect, about: &About, shown: Shown<'_>) -> Places {
    // (VRChat's card, not one of ours.)
    orbiters_ui::surface::drawing(ui.painter(), stage);
    let at = places(stage);
    let s = at.scale;
    let p = ui.painter();
    // (VRChat's card, as it will be there: in the retro theme too.)
    orbiters_ui::retro::keep(p, stage);
    paint::fill_convex(p, &paint::rounded_rect_points(stage, 16.0), |_| BACKDROP);
    let inside = p.with_clip_rect(stage.shrink(1.0).intersect(p.clip_rect()));
    for side in [-1.0, 1.0] {
        neighbour(&inside, at.card.translate(vec2(side * (CARD.x + 2.0 * MARGIN) * s, 0.0)), s);
    }
    p.rect_stroke(stage, theme::radius(16.0), Stroke::new(1.0, tint(255, 255, 255, 0.05)), egui::StrokeKind::Inside);

    paint::fill_convex(p, &paint::rounded_rect_points(at.card, 10.0 * s), |_| FRAME);
    let strip = paint::rounded_rect_points_corners(at.media, [7.0 * s, 7.0 * s, 0.0, 0.0]);
    paint::fill_convex(p, &strip, |_| EMPTY);
    match shown {
        Shown::Live(t) | Shown::Picked(t) => paint::texture_in(p, &strip, at.media, t.id(), strip_of(t.size_vec2()), Color32::WHITE),
        Shown::Waiting => {
            feedback::shimmer(&p.with_clip_rect(at.media.intersect(p.clip_rect())), at.media, 0.0);
            feedback::spinner(p, at.media.center(), 12.0, 2.5, theme::accent());
        }
    }
    corner(ui, at, shown);
    badges(p, at, about);
    body(ui, at, about);
    at
}

/// The part of a picture of `size` the strip shows: a picture is made 4:3 as it is uploaded, then cut to the strip.
fn strip_of(size: Vec2) -> Rect {
    let (kept, strip) = (cover(size, vec2(4.0, 3.0)), cover(vec2(4.0, 3.0), MEDIA));
    Rect::from_center_size(kept.center(), kept.size() * strip.size())
}

/// The part of a picture of `size` that fills `room`, its middle (`ScaleAndCrop`).
fn cover(size: Vec2, room: Vec2) -> Rect {
    let (pic, want) = (size.x.max(1.0) / size.y.max(1.0), room.x / room.y);
    let part = if pic > want { vec2(want / pic, 1.0) } else { vec2(1.0, pic / want) };
    Rect::from_center_size(pos2(0.5, 0.5), part)
}

/// The shapes of a card beside it, no content: `opacity: .32`, which Unity gives each part on its own.
fn neighbour(p: &Painter, card: Rect, s: f32) {
    let faint = |c: Color32| c.gamma_multiply(0.32);
    paint::fill_convex(p, &paint::rounded_rect_points(card, 10.0 * s), |_| faint(FRAME));
    let media = Rect::from_min_size(card.min + Vec2::splat(PAD * s), MEDIA * s);
    paint::fill_convex(p, &paint::rounded_rect_points_corners(media, [7.0 * s, 7.0 * s, 0.0, 0.0]), |_| faint(Color32::from_rgb(0x24, 0x28, 0x33)));
    let body = Rect::from_min_max(media.left_bottom(), pos2(media.right(), card.bottom()));
    gradient(p, body, s, faint(BODY_TOP), faint(FRAME));
    // The title's bar, as high as a line of it with its margins, then the maker's.
    let title_h = TITLE_LINE + 14.0;
    let text_h = title_h + 9.0 + 10.0 + 2.0;
    let top = body.top() + (body.height() / s - 5.0 - text_h) / 2.0 * s;
    let left = body.left() + 9.0 * s;
    let bar = |y: f32, w: f32, h: f32, c: Color32| {
        let r = Rect::from_min_size(pos2(left, top + y * s), vec2(w, h) * s);
        paint::fill_convex(p, &paint::rounded_rect_points(r, (6.0_f32).min(h / 2.0) * s), |_| faint(c));
    };
    bar(7.0, 132.0, TITLE_LINE, Color32::from_rgb(0x4a, 0x4f, 0x5c));
    bar(title_h + 9.0, 84.0, 10.0, Color32::from_rgb(0x3c, 0x5a, 0x60));
}

/// The card's body, darker at the top; its bottom corners stay inside the card's.
fn gradient(p: &Painter, r: Rect, s: f32, top: Color32, bottom: Color32) {
    let shape = paint::rounded_rect_points_corners(r, [0.0, 0.0, 6.0 * s, 6.0 * s]);
    paint::fill_gradient(p, &shape, &paint::Gradient::vertical(r, &[(0.0, top), (1.0, bottom)]));
}

/// LIVE (or what else is to be said of the picture) at the strip's left corner.
fn corner(ui: &Ui, at: Places, shown: Shown<'_>) {
    let s = at.scale;
    let (said, color) = match shown {
        Shown::Live(_) => (tr("LIVE"), LIVE),
        Shown::Picked(_) => (tr("Picked image"), Color32::WHITE),
        Shown::Waiting => return,
    };
    let g = text(ui, said, 9.0 * s, 17.0, color, f32::INFINITY);
    let pill = Rect::from_min_size(at.media.min + vec2(6.0, 5.0) * s, vec2(g.size().x + 15.2 * s, 18.0 * s));
    let p = ui.painter();
    paint::fill_convex(p, &paint::rounded_rect_points(pill, 9.0 * s), |_| tint(10, 12, 16, 0.7));
    p.galley(pos2(pill.center().x - g.size().x / 2.0, pill.center().y - g.size().y / 2.0), g, color);
}

/// The optical size the name is cut at: Unity's letters are a little wider there than on the other lines.
const NAME_CUT: f32 = 14.5;

fn body(ui: &Ui, at: Places, about: &About) {
    let s = at.scale;
    let p = ui.painter();
    let body = Rect::from_min_max(at.media.left_bottom(), pos2(at.media.right(), at.card.bottom()));
    gradient(p, body, s, BODY_TOP, FRAME);
    let width = body.width() - 19.0 * s;
    let size = 19.0 * s;
    let measure = |t: &str| text(ui, t, size, NAME_CUT, NAME, f32::INFINITY).size().x;
    let (one, two) = title_lines(&about.name, width, measure);
    let title_h = (TITLE_LINE * if two.is_empty() { 1.0 } else { 2.0 }).max(TITLE_LEAST);
    let text_h = title_h + 7.0 + 20.0;
    let top = body.top() + (body.height() / s - 5.0 - text_h) / 2.0 * s;
    let left = body.left() + 9.0 * s;
    let line = |t: &str, y: f32, h: f32, size: f32, cut: f32, color: Color32| {
        if t.is_empty() {
            return;
        }
        let g = text(ui, t, size, cut, color, width);
        p.galley(pos2(left, top + (y + h / 2.0) * s - g.size().y / 2.0), g, color);
    };
    line(&one, 0.0, TITLE_LINE, size, NAME_CUT, NAME);
    line(&two, TITLE_LINE, TITLE_LINE, size, NAME_CUT, NAME);
    let by = if about.author.is_empty() { tr("By: you").to_string() } else { orbiters_i18n::tr!("By: {name}", name = about.author) };
    line(&by, title_h + 7.0, 20.0, 15.0 * s, 17.0, AUTHOR);
}

/// A name on up to two lines broken between words, the second cut with an ellipsis, as VRChat's card does.
fn title_lines(name: &str, width: f32, measure: impl Fn(&str) -> f32) -> (String, String) {
    let words: Vec<&str> = name.split_whitespace().collect();
    let mut first = String::new();
    let mut next = 0;
    for word in &words {
        let candidate = if first.is_empty() { (*word).to_string() } else { format!("{first} {word}") };
        if !first.is_empty() && measure(&candidate) > width {
            break;
        }
        first = candidate;
        next += 1;
    }
    let mut rest = words[next..].join(" ");
    if !rest.is_empty() && measure(&rest) > width {
        while rest.chars().count() > 1 && measure(&format!("{rest}…")) > width {
            rest.pop();
            rest.truncate(rest.trim_end().len());
        }
        rest.push('…');
    }
    (first, rest)
}

/// One line in Inter, the letters of the card in Unity (its bold is Inter's semibold; the optical size gives the same widths); cut with an ellipsis at `width`.
fn text(ui: &Ui, t: &str, size: f32, cut: f32, color: Color32, width: f32) -> Arc<Galley> {
    let format = TextFormat {
        font_id: FontId::new(size, fonts::inter()),
        coords: VariationCoords::new([(b"wght", 600.0), (b"opsz", cut)]),
        color,
        valign: Align::Center,
        ..Default::default()
    };
    // Unity sets Latin letters without kerning: each in a section of its own.
    let mut job = LayoutJob::default();
    if t.chars().all(|c| c < '\u{250}' || c == '…') {
        for c in t.chars() {
            job.append(c.encode_utf8(&mut [0; 4]), 0.0, format.clone());
        }
    } else {
        job.append(t, 0.0, format);
    }
    job.wrap.max_width = width;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    ui.painter().layout_job(job)
}

/// Windows, Android when VRChat has a build for it, then VRChat's warning for a Poor or Very Poor avatar.
fn badges(p: &Painter, at: Places, about: &About) {
    let s = at.scale;
    let warn = about.rank.filter(|r| matches!(r, Rank::Poor | Rank::VeryPoor));
    let mut right = at.media.right() - 6.0 * s;
    let y = at.media.top() + (2.0 + BADGE / 2.0) * s;
    let mut place = || {
        let c = pos2(right - BADGE / 2.0 * s, y);
        right -= (BADGE + 2.0) * s;
        c
    };
    if let Some(rank) = warn {
        warning(p, place(), s, if rank == Rank::VeryPoor { tint(224, 82, 58, 0.6) } else { tint(236, 146, 44, 0.6) });
    }
    if about.android {
        android(p, place(), s);
    }
    windows(p, place(), s);
}

const R: f32 = BADGE / 2.0;

fn ink() -> Color32 {
    tint(38, 38, 38, 0.92)
}

/// A circle's outline `width` thick, half on each side of `radius` (egui's stands outside it).
fn circle(p: &Painter, c: Pos2, radius: f32, width: f32, s: f32, color: Color32) {
    p.circle_stroke(c, (radius - width * 0.5) * s, Stroke::new(width * s, color));
}

fn ring(p: &Painter, c: Pos2, s: f32, color: Color32) {
    circle(p, c, R - 1.0, 2.0, s, color);
}

fn block(p: &Painter, r: Rect, color: Color32) {
    paint::fill_convex(p, &[r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()], |_| color);
}

fn windows(p: &Painter, c: Pos2, s: f32) {
    let color = tint(8, 147, 237, 0.6);
    ring(p, c, s, color);
    let (pane, gap) = (R * 0.38, R * 0.08);
    let start = -pane - gap * 0.5;
    for y in 0..2 {
        for x in 0..2 {
            let min = c + vec2(start + x as f32 * (pane + gap), start + y as f32 * (pane + gap)) * s;
            block(p, Rect::from_min_size(min, Vec2::splat(pane * s)), color);
        }
    }
}

fn android(p: &Painter, c: Pos2, s: f32) {
    let color = tint(30, 180, 88, 0.6);
    ring(p, c, s, color);
    let head = c + vec2(0.0, R * 0.28 * s);
    let dome = R * 0.56 * s;
    let half: Vec<Pos2> = (0..=24).map(|i| head + Vec2::angled(std::f32::consts::PI * (1.0 + i as f32 / 24.0)) * dome).collect();
    paint::fill_convex(p, &half, |_| color);
    for side in [-1.0, 1.0] {
        p.line_segment([head + vec2(side * dome * 0.5, -dome * 0.78), head + vec2(side * dome * 0.78, -dome * 1.18)], Stroke::new(1.2 * s, color));
        p.circle_filled(head + vec2(side * dome * 0.42, -dome * 0.42), R * 0.07 * s, ink());
    }
}

fn warning(p: &Painter, c: Pos2, s: f32, color: Color32) {
    ring(p, c, s, color);
    circle(p, c, R - 2.5, 1.0, s, ink());
    p.circle_filled(c, (R - 3.0) * s, color);
    let bar = R * 0.2;
    block(p, Rect::from_min_size(c + vec2(-bar * 0.5, -R * 0.52) * s, vec2(bar, R * 0.62) * s), ink());
    p.circle_filled(c + vec2(0.0, R * 0.38 * s), bar * 0.62 * s, ink());
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The card stands in the middle of the stage at the reference's shapes, and the picture keeps its whole 4:3 around the strip shown.
    #[test]
    fn the_card_keeps_the_references_shapes_at_every_size() {
        for h in [150.0, 270.0, 390.0] {
            let stage = Rect::from_min_size(pos2(20.0, 30.0), vec2(500.0, h));
            let at = places(stage);
            assert!(stage.contains_rect(at.card), "{h}");
            assert!((at.card.width() / at.card.height() - 228.0 / 234.0).abs() < 1e-3);
            assert!((at.media.width() / at.media.height() - 220.0 / 127.0).abs() < 1e-3);
            assert!((at.picture.width() / at.picture.height() - 4.0 / 3.0).abs() < 1e-3);
            assert!((at.picture.center() - at.media.center()).length() < 1e-3 && (at.picture.width() - at.media.width()).abs() < 1e-3);
        }
        // A 4:3 picture fills the strip's width and loses the same above and below.
        let uv = cover(vec2(1200.0, 900.0), MEDIA);
        assert!((uv.width() - 1.0).abs() < 1e-3 && (uv.height() - 127.0 / 165.0).abs() < 1e-3 && (uv.center().y - 0.5).abs() < 1e-6);
        assert!((strip_of(vec2(1200.0, 900.0)).size() - uv.size()).length() < 1e-3);
        // A wide picture picked from the computer loses its sides first, as it does when it is uploaded.
        let wide = strip_of(vec2(1600.0, 900.0));
        assert!((wide.width() - 0.75).abs() < 1e-3 && (wide.height() - 127.0 / 165.0).abs() < 1e-3);
    }

    #[test]
    fn a_name_takes_up_to_two_lines_between_words_then_an_ellipsis() {
        let w = |t: &str| t.chars().count() as f32;
        assert_eq!(title_lines("Fox", 10.0, w), ("Fox".into(), String::new()));
        assert_eq!(title_lines("Fox  of the north", 10.0, w), ("Fox of the".into(), "north".into()));
        assert_eq!(title_lines("Fox of the northern winds", 10.0, w), ("Fox of the".into(), "northern…".into()));
        assert_eq!(title_lines("", 10.0, w), (String::new(), String::new()));
    }
}
