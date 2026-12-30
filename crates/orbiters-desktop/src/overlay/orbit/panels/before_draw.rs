//! Our own wheel, where VRChat's would stand, and the row under the page of our own Quick Menu ([`crate::overlay::orbit::before`]).

use super::*;
use crate::overlay::orbit::before::{Page, Pick, Shown};
use crate::overlay::orbit::zones::{self, Zone};
use egui::{pos2, vec2, Align2, Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2};
use orbiters_i18n::{mark, tr};
use orbiters_ui::theme::{self, weight};
use orbiters_ui::{icons, widgets};

/// In hundredths of VRChat's wheel's radius: the middle, where the thumb rests, the band what is chosen stands on, and where it stands.
const HUB: f32 = 31.0;
const FROM: f32 = 36.0;
const TO: f32 = 97.0;
const STANDS: f32 = 67.0;

pub const MIRROR: &str = mark("Mirror");
/// What there is to calibrate: opens the choice ([`super::ways_sheet`]).
pub const CALIBRATE: &str = mark("Calibrate trackers");
/// The avatar's own: nothing of the trackers' space moves.
pub const FIT: &str = mark("Fit my avatar");
/// What YouTube is good for before there is a world with a player.
pub const FIND_A_VIDEO: &str = mark("Find a video and copy its link");
/// While the trackers are lined up ([`crate::overlay::worn::lining_up`]).
pub const STAND_STRAIGHT: &str = mark("Stand straight, line up with your avatar, then pull both triggers.");

pub fn name(pick: Pick) -> &'static str {
    match pick {
        Pick::Mirror => tr(MIRROR),
        Pick::Calibrate => tr(FIT),
        Pick::Trackers => tr(CALIBRATE),
        Pick::VrSettings => tr(crate::vr_space::TITLE),
        Pick::Options => tr("Options"),
        Pick::Back => tr("Back"),
    }
}

pub fn icon(pick: Pick) -> &'static str {
    match pick {
        Pick::Mirror => icons::FLIP_HORIZONTAL,
        Pick::Calibrate => icons::PERSON_ARMS_SPREAD,
        Pick::Trackers => icons::CROSSHAIR,
        Pick::VrSettings => icons::VIRTUAL_REALITY,
        Pick::Options => icons::GEAR_SIX,
        Pick::Back => icons::ARROW_LEFT,
    }
}

pub fn tint(pick: Pick) -> Color32 {
    match pick {
        Pick::Mirror => theme::CYAN,
        Pick::Calibrate | Pick::Trackers => theme::VIOLET,
        Pick::VrSettings => tool_tint(Action::Page(Target::Tracking)),
        Pick::Options | Pick::Back => look::accent(),
    }
}

/// The mirror is open, or the page of it is the one there is.
pub fn on(pick: Pick, facts: &Facts) -> bool {
    let (vr, choosing) = (facts.sheet == Some(Sheet::Tracking), facts.space.page == SpacePage::Ways);
    match pick {
        Pick::Mirror => facts.before.is_some_and(|shown| shown.worn.mirror),
        Pick::Trackers => vr && choosing,
        Pick::VrSettings => vr && !choosing,
        _ => false,
    }
}

/// The side tile and the strip's fifth, where Fast walk is in VRChat (there is nobody to walk before it): the mirror, or with no avatar worn to see
/// in it, Public Avatars, where one is found.
pub fn side(shown: &Shown) -> (Action, &'static str, &'static str) {
    if shown.worn.mirrors() {
        (Action::Before(Pick::Mirror), icon(Pick::Mirror), name(Pick::Mirror))
    } else {
        (Action::PublicAvatars, icons::PERSON_ARMS_SPREAD, tr(crate::public_avatars::TITLE))
    }
}

/// What a press on it asks.
fn asks(pick: Pick) -> Action {
    if pick == Pick::VrSettings { Action::Page(Target::Tracking) } else { Action::Before(pick) }
}

/// The row's words' size, and what a button is wider than its words.
const ROW_FONT: f32 = 14.0;
const ROW_ROUND: f32 = 58.0;

/// The buttons of a row `w` wide: each as wide as the other while the widest one's words let them, else each as its own words want.
pub fn row_widths(picks: &[Pick], w: f32, gap: f32) -> Vec<f32> {
    let room = w - gap * (picks.len() - 1) as f32;
    let want: Vec<f32> = picks.iter().map(|p| measure(name(*p), &look::font(ROW_FONT, weight::SEMIBOLD)) + ROW_ROUND).collect();
    let each = want.iter().fold(158.0f32, |a, b| a.max(*b));
    if each * picks.len() as f32 <= room {
        return vec![each; picks.len()];
    }
    let less = (room / want.iter().sum::<f32>()).min(1.0);
    want.iter().map(|w| w * less).collect()
}

pub fn items(zone: Zone, w: f32, h: f32, facts: &Facts) -> Vec<Item> {
    let Some(shown) = facts.before else { return Vec::new() };
    if zone == Zone::WheelMenu {
        let side = if shown.page == Page::First { 58.0 } else { 46.0 };
        let stands = |at: f32| Rect::from_center_size(pos2(w / 2.0, h / 2.0) + zones::polar(STANDS, at), Vec2::splat(side));
        return shown.page.picks(&shown.worn).into_iter().map(|(at, pick)| Item { action: asks(pick), rect: stands(at), look: Look::BeforePlace(pick) }).collect();
    }
    // The row, together in the middle.
    let (picks, gap) = (shown.row(), 8.0);
    let widths = row_widths(&picks, w, gap);
    let mut x = (w - widths.iter().sum::<f32>() - gap * (picks.len() - 1) as f32) / 2.0;
    picks
        .into_iter()
        .zip(widths)
        .map(|(pick, wide)| {
            let rect = Rect::from_min_size(pos2(x, 0.0), vec2(wide, h));
            x += wide + gap;
            Item { action: asks(pick), rect, look: Look::BeforeButton(pick) }
        })
        .collect()
}

/// The wheel's own ground: a disc as large as VRChat's, its empty places and its middle.
pub fn ground(p: &Painter, size: Vec2, facts: &Facts) {
    let Some(shown) = facts.before else { return };
    let c = pos2(size.x / 2.0, size.y / 2.0);
    p.circle_filled(c, 100.0, look::opaque());
    let picks = shown.page.picks(&shown.worn);
    for place in 0..shown.page.places() {
        let at = place as f32 * shown.page.wide();
        if !picks.iter().any(|(a, _)| (a - at).abs() < 1.0) {
            band(p, c, at, shown.page.wide(), theme::alpha(look::cell_far(), 0.45));
        }
    }
    p.circle_stroke(c, 99.25, Stroke::new(1.5, if look::retro() { crate::overlay::orbit::retro::LINE } else { Color32::from_white_alpha(38) }));
    p.circle_filled(c, HUB, look::cell_near());
    p.circle_stroke(c, HUB, Stroke::new(1.0, Color32::from_white_alpha(26)));
    // Which way the thumb has it, on the middle's edge.
    if let Some((at, pick)) = shown.lit.and_then(|lit| picks.iter().find(|(_, pick)| *pick == lit)) {
        arc(p, c, HUB, at - 24.0, at + 24.0, 3.5, tint(*pick));
    }
}

/// A place of the wheel, with a gap of the ring's own to its neighbours.
fn band(p: &Painter, c: Pos2, at: f32, wide: f32, color: Color32) {
    let half = wide / 2.0 - 1.6;
    arc(p, c, (FROM + TO) / 2.0, at - half, at + half, TO - FROM, color);
}

fn arc(p: &Painter, c: Pos2, radius: f32, from: f32, to: f32, wide: f32, color: Color32) {
    let steps = ((to - from) / 2.0).ceil().max(2.0) as usize;
    let line: Vec<Pos2> = (0..=steps).map(|i| c + zones::polar(radius, from + (to - from) * i as f32 / steps as f32)).collect();
    p.add(Shape::line(line, Stroke::new(wide, color)));
}

/// The first page's words, where nothing makes them smaller, and what they have where the band is narrow, under a picture.
const FIRST_TEXT: f32 = 11.5;
const NARROW: f32 = 46.0;
/// Words over their picture begin this far above the wheel's middle.
const WORDS_UNDER: f32 = 90.0;

/// Straight up the band is narrow at its foot and wide at its edge. A longer name stands there, over its picture, in one line this large (as the
/// ring's own at the top does); `None` where the picture is over the words.
fn over_the_picture(pick: Pick, at: f32, large: bool) -> Option<f32> {
    let words = measure(name(pick), &look::font(FIRST_TEXT, weight::SEMIBOLD));
    (large && at < 1.0 && words > NARROW).then(|| FIRST_TEXT * (words_room(FIRST_TEXT) / words).min(1.0))
}

/// How wide the band is at the foot of a line of `font` there.
fn words_room(font: f32) -> f32 {
    2.0 * (WORDS_UNDER - 1.4 * font) * (Page::First.wide() / 2.0 - 1.6).to_radians().tan() - 5.0
}

/// One thing on the wheel. The wheel's middle is that of the part it is drawn on, `size` units large.
pub fn place(p: &Painter, rect: Rect, pick: Pick, facts: &Facts, hovered: bool, pressed: bool) {
    let Some(shown) = facts.before else { return };
    let half = zones::Zone::WheelMenu.units().size() / 2.0;
    let c = half.to_pos2();
    let wide = shown.page.wide();
    let Some(at) = shown.page.picks(&shown.worn).into_iter().find(|(_, k)| *k == pick).map(|(at, _)| at) else { return };
    let (tint, lit, on) = (tint(pick), hovered || shown.lit == Some(pick), on(pick, facts));
    let fill = if on { look::solid(tint, look::tone(lit, pressed)) } else { theme::mix(look::cell_near(), tint, if pressed { 0.66 } else if lit { 0.5 } else if look::retro() { 0.0 } else { 0.18 }) };
    band(p, c, at, wide, fill);
    if lit {
        let half = wide / 2.0 - 1.6;
        arc(p, c, TO - 1.0, at - half, at + half, 2.5, if on { theme::mix(tint, Color32::WHITE, 0.65) } else { look::bright(tint) });
    }
    let ink = if on { look::on(tint) } else if lit { Color32::WHITE } else { theme::mix(tint, Color32::WHITE, 0.3) };
    let words = if on { look::on(tint) } else { look::label() };
    let large = shown.page == Page::First;
    let (glyph, font) = if large { (27.0, FIRST_TEXT) } else { (21.0, 9.5) };
    if let Some(font) = over_the_picture(pick, at, large) {
        let galley = p.layout_no_wrap(name(pick).to_string(), look::font(font, weight::SEMIBOLD), words);
        let (top, high) = (c.y - WORDS_UNDER, galley.size().y);
        p.galley(pos2(c.x - galley.size().x / 2.0, top), galley, words);
        widgets::icon(p, pos2(c.x, top + high + 3.0 + glyph / 2.0), icon(pick), glyph, ink);
        return;
    }
    // Its longest word fits where its place is narrowest, low on the wheel's side.
    let wide = |size: f32| name(pick).split_whitespace().map(|w| p.layout_no_wrap(w.to_string(), look::font(size, weight::SEMIBOLD), words).size().x).fold(0.0, f32::max);
    let font = font * (if large { NARROW } else { 35.0 } / wide(font).max(1.0)).clamp(0.7, 1.0);
    let mut job = egui::text::LayoutJob::simple(name(pick).to_string(), look::font(font, weight::SEMIBOLD), words, rect.width() + 4.0);
    job.wrap.max_rows = 2;
    job.wrap.overflow_character = Some('\u{2026}');
    job.halign = egui::Align::Center;
    let galley = p.layout_job(job);
    let top = rect.center().y - (glyph + 3.0 + galley.size().y) / 2.0;
    widgets::icon(p, pos2(rect.center().x, top + glyph / 2.0), icon(pick), glyph, ink);
    p.galley(pos2(rect.center().x, top + glyph + 3.0), galley, words);
}

/// Free words before the eyes, on a ground as large as they are: the first line large, the others smaller under it.
pub fn sentences(p: &Painter, size: Vec2, lines: &[String]) {
    let rect = Rect::from_min_size(Pos2::ZERO, size);
    let job = |text: &str, font: f32, ink: Color32| {
        let mut job = egui::text::LayoutJob::simple(text.to_string(), look::font(font, weight::SEMIBOLD), ink, size.x - 48.0);
        job.halign = egui::Align::Center;
        p.layout_job(job)
    };
    // Each in two rows at most, as large as that lets it be.
    let laid = |(i, text): (usize, &String)| {
        let (fonts, ink) = if i == 0 { ([21.0, 19.0, 17.0], look::label()) } else { ([17.0, 16.0, 15.0], theme::mix(look::label(), look::opaque(), 0.18)) };
        fonts.map(|f| job(text, f, ink)).into_iter().reduce(|a, b| if a.rows.len() <= 2 { a } else { b }).map(|g| (g, ink))
    };
    let all: Vec<_> = lines.iter().enumerate().filter_map(laid).collect();
    const GAP: f32 = 5.0;
    let tall = all.iter().map(|(g, _)| g.size().y).sum::<f32>() + GAP * all.len().saturating_sub(1) as f32;
    let wide = all.iter().map(|(g, _)| g.size().x).fold(0.0, f32::max);
    if all.is_empty() {
        return;
    }
    let ground = Rect::from_center_size(rect.center(), (vec2(wide, tall) + vec2(48.0, 26.0)).min(size));
    p.tile_filled(ground, look::radius(20.0), look::opaque());
    let mut y = rect.center().y - tall / 2.0;
    for (galley, ink) in all {
        let high = galley.size().y;
        p.galley(pos2(rect.center().x, y), galley, ink);
        y += high + GAP;
    }
}

/// A button of the row under the page.
pub fn button(p: &Painter, rect: Rect, pick: Pick, facts: &Facts, hovered: bool, pressed: bool) {
    let (tint, on, tone) = (tint(pick), on(pick, facts), look::tone(hovered, pressed));
    let radius = look::radius(rect.height() / 2.0);
    // Nothing lies under it but the room: its colour on the pages' own ground.
    p.tile_filled(rect, radius, look::opaque());
    p.tile_filled(rect, radius, if on { look::solid(tint, tone) } else { look::tonal(tint, tone) });
    if hovered {
        p.tile_stroke(rect.shrink(1.0), radius, Stroke::new(2.0, if on { theme::mix(tint, Color32::WHITE, 0.65) } else { look::bright(tint) }), egui::StrokeKind::Middle);
    }
    let (ink, words) = if on { (look::on(tint), look::on(tint)) } else { (look::bright(tint), look::label()) };
    let (label, font) = fitted(p, name(pick), ROW_FONT, weight::SEMIBOLD, rect.width() - 50.0, 10.0);
    let wide = p.layout_no_wrap(label.clone(), font.clone(), words).size().x;
    let from = rect.center().x - (wide + 26.0) / 2.0;
    widgets::icon(p, pos2(from + 9.0, rect.center().y), icon(pick), 19.0, ink);
    p.text(pos2(from + 26.0, rect.center().y), Align2::LEFT_CENTER, label, font, words);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::orbit::before::Worn;

    /// The name straight up on our wheel stays on its own ground: "VR settings" ran over both edges where the band is narrow, in most languages.
    #[test]
    fn the_name_at_the_wheel_s_top_stays_on_its_ground_in_every_language() {
        for language in orbiters_i18n::Language::ALL {
            orbiters_i18n::in_language(language, || {
                for pick in [Pick::VrSettings, Pick::Options] {
                    let wide = |font: f32| measure(name(pick), &look::font(font, weight::SEMIBOLD));
                    let Some(font) = over_the_picture(pick, 0.0, true) else {
                        assert!(wide(FIRST_TEXT) <= NARROW);
                        continue;
                    };
                    assert!(font >= 9.0, "{language:?}: {} at {font}", name(pick));
                    let half = wide(font) / 2.0;
                    assert!(half <= words_room(font) / 2.0, "{language:?}: {}", name(pick));
                    assert!(half.hypot(WORDS_UNDER) <= TO + 2.0, "{language:?}: {} at the band's round edge", name(pick));
                }
            });
        }
        assert_eq!(over_the_picture(Pick::VrSettings, 120.0, true), None);
    }

    /// One line whatever the language: no button's words are cut or smaller than a headset reads, and all of it within the row.
    #[test]
    fn the_row_stays_one_line_in_every_language() {
        for language in orbiters_i18n::Language::ALL {
            orbiters_i18n::in_language(language, || {
                for (trackers, ways) in [(true, true), (true, false), (false, false)] {
                    let facts = Facts { before: Some(Shown { worn: Worn { avatar: true, trackers, ..Default::default() }, row: true, ways, ..Default::default() }), ..Default::default() };
                    let size = Zone::QmBefore.units().size();
                    let row = items(Zone::QmBefore, size.x, size.y, &facts);
                    assert_eq!(row.len(), if trackers { 3 } else { 2 });
                    assert_eq!(row.last().map(|i| i.action), Some(Action::Page(Target::Tracking)), "the VR settings, right of the others");
                    for (i, item) in row.iter().enumerate() {
                        let Look::BeforeButton(pick) = item.look else { panic!("{item:?}") };
                        let words = measure(name(pick), &look::font(12.0, weight::SEMIBOLD));
                        assert!(words <= item.rect.width() - 50.0, "{language:?}: {} is cut in {:?}", name(pick), item.rect);
                        assert!(item.rect.left() >= 0.0 && item.rect.right() <= size.x && item.rect.height() == size.y, "{language:?}: {item:?}");
                        assert!(row.get(i + 1).is_none_or(|next| next.rect.left() >= item.rect.right() + 6.0));
                    }
                }
            });
        }
    }
}
