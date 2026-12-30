//! The sheet of settings, row by row, from All tools. All of what it says is translated (`orbiters-i18n/catalog/overlay-settings`): this is the file to copy for how text
//! is wrapped. Labels the items hold go through `tr` where the items are made, as they are made again for each picture.

use super::*;
use orbiters_i18n::{tr, tr_ctx, Language};

use orbiters_core::settings::MenuRendering;

// Batch 1213 (Enzo: "modernize the settings page in the overlay. Give it 2 columns and make it breath with better hierarchy"): grouped cards in two
// columns, as the window's Settings has them (a card's head: an icon on a soft tile of the accent, its title), every row its name and, where it
// helps, a short line after it, the control under them across the card. The page is always 1024 units wide (a narrower window shows it smaller,
// never narrower), so its two columns always fit; nothing here scrolls, everything is on the page at once (a test holds that for every case).

/// The page's margins, its columns and the gap between them.
const MARGIN_X: f32 = 20.0;
const COLUMN_GAP: f32 = 16.0;
const COLUMN_W: f32 = (1024.0 - MARGIN_X * 2.0 - COLUMN_GAP) / 2.0;
/// Inside a card: its sides, above its head, its head, under its head, under its last row.
const CARD_X: f32 = 18.0;
const CARD_TOP: f32 = 12.0;
const CARD_HEAD: f32 = 30.0;
const CARD_HEAD_GAP: f32 = 12.0;
const CARD_BOTTOM: f32 = 16.0;
/// What a card's head gives up, above and under it, and its bottom, where the page is full ([`laid`]).
const CARD_TIGHTER: f32 = 10.0;
/// Between two cards of a column.
const CARD_GAP: f32 = 14.0;
/// A row: its name's line, then its control, never under a laser's size (44).
const NAME_H: f32 = 20.0;
const NAME_GAP: f32 = 8.0;
/// What a name gives up of the air above its control where the page is full ([`laid`]).
const NAME_TIGHTER: f32 = 4.0;
const CONTROL_H: f32 = 44.0;
/// Between two rows, as much as the page has room for.
const ROW_GAP: f32 = 18.0;
const ROW_GAP_LEAST: f32 = 10.0;
/// The colour row's bar of every colour, under its swatches.
const BAR_GAP: f32 = 10.0;
const BAR_H: f32 = 40.0;
/// The way to the closing effects, in a card's head: a laser's size.
const EFFECTS_W: f32 = 224.0;
const EFFECTS_H: f32 = 40.0;
/// The page's height.
const PAGE_H: f32 = 576.0;
const PAGE_TOP_LEAST: f32 = 16.0;

/// A row of the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    Theme,
    /// The swatches and the bar of colours; with the retro look, also whether pictures keep their colours.
    Colour,
    Rendering,
    Layout,
    PageSize,
    Motion,
    Sound,
    /// Your microphones, and the FPS booster where SteamVR is: two ways to their own pages, side by side.
    Links,
    /// Advanced calibration, for power users (batch 1227 D round 3; owner, 2026-12-19: never needed in normal use): the calibration check, and
    /// lining the camera's tools up by hand.
    Calibration,
    Language,
}

/// A card: its icon, its title, the line after it, its rows. The language's card has its one control under its head, without a name of its own.
struct Card {
    icon: &'static str,
    title: &'static str,
    about: Option<&'static str>,
    rows: Vec<Row>,
}

/// Where a card lies, and each of its rows.
struct Placed {
    card: Card,
    rect: Rect,
    rows: Vec<(Row, Rect)>,
}

/// A row's width inside its card.
const ROW_W: f32 = COLUMN_W - CARD_X * 2.0;
/// Between a row's name and its short line, when that line has a line of its own.
const ABOUT_GAP: f32 = 2.0;

fn name_font() -> FontId {
    look::font(17.0, weight::SEMIBOLD)
}

fn about_font() -> FontId {
    look::font(14.0, weight::MEDIUM)
}

/// Whether a row's short line goes on lines of its own under its name: where it would not fit whole after the name, in the language now
/// (second Mac pass, 2026-12-21: pt-BR's "Otimizado economiza mais; Melhor visual adiciona fosco" was cut with "…"). It is wrapped there,
/// never cut, and the row grows by it.
fn about_under(row: Row, facts: &Facts) -> Option<&'static str> {
    let (name, about) = row_words(row, facts)?;
    let about = about?;
    (measure(name, &name_font()) + 10.0 + measure(about, &about_font()) > ROW_W).then_some(about)
}

/// What a row's name takes above its control: its line, and its short line's own lines when they are under it.
fn name_height(row: Row, facts: &Facts) -> f32 {
    NAME_H + NAME_GAP + about_under(row, facts).map_or(0.0, |about| ABOUT_GAP + measure_wrapped(about, &about_font(), ROW_W))
}

/// What a row's control takes: under its name, the whole row where it has none.
fn control_height(row: Row, facts: &Facts) -> f32 {
    match row {
        Row::Colour if facts.orbit.theme == MenuLook::Retro => CONTROL_H + BAR_GAP + BAR_H + BAR_GAP + CONTROL_H,
        Row::Colour => CONTROL_H + BAR_GAP + BAR_H,
        _ => CONTROL_H,
    }
}

fn is_named(row: Row) -> bool {
    !matches!(row, Row::Links | Row::Language)
}

/// The air of the page: between two rows, and how much of its other air is given up (0, none; 1, all that may be).
#[derive(Clone, Copy)]
struct Air {
    gap: f32,
    tight: f32,
}

fn row_height(row: Row, facts: &Facts, air: Air) -> f32 {
    let named = if is_named(row) { name_height(row, facts) - NAME_TIGHTER * air.tight } else { 0.0 };
    named + control_height(row, facts)
}

/// Above a card's first row: its top, its head, and the air under it.
fn card_head(air: Air) -> f32 {
    CARD_TOP + CARD_HEAD + CARD_HEAD_GAP - CARD_TIGHTER * 0.6 * air.tight
}

fn card_height(card: &Card, facts: &Facts, air: Air) -> f32 {
    let rows: f32 = card.rows.iter().map(|r| row_height(*r, facts, air)).sum();
    card_head(air) + rows + air.gap * card.rows.len().saturating_sub(1) as f32 + CARD_BOTTOM - CARD_TIGHTER * 0.4 * air.tight
}

/// The cards, in their columns: the look on the left (what is changed most), the menus and the headset on the right, the language under the shorter.
fn cards(facts: &Facts) -> [Vec<Card>; 2] {
    let look = Card { icon: icons::PALETTE, title: tr("Appearance"), about: None, rows: vec![Row::Theme, Row::Colour, Row::Rendering] };
    // On a Mac's screen none of a headset's, nor of Windows' sound and microphones.
    let mut menus = vec![Row::Layout, Row::PageSize];
    if !facts.mac {
        menus.extend([Row::Motion, Row::Sound, Row::Calibration, Row::Links]);
    }
    // How the tiles lie and follow is of what is round VRChat's menus: not asked where nothing is (batch 1304).
    menus.retain(|row| match row {
        Row::Layout => facts.orbit.around_quick_menu(),
        Row::Motion => facts.orbit.any(),
        _ => true,
    });
    // A Mac's card has no headset in it: named as the window's Settings names the same group (batch 1221 UI pass).
    let menus = if facts.mac {
        Card { icon: icons::STACK, title: tr("Around VRChat's menus"), about: None, rows: menus }
    } else {
        Card { icon: icons::VIRTUAL_REALITY, title: tr("Menus and headset"), about: None, rows: menus }
    };
    let language = Card { icon: icons::GLOBE, title: tr("Language"), about: Some(tr("Of Orbiters - N4N0 and your Orbiters account")), rows: vec![Row::Language] };
    let usual = Air { gap: ROW_GAP, tight: 0.0 };
    let (left, right) = (card_height(&look, facts, usual), card_height(&menus, facts, usual));
    if left <= right { [vec![look, language], vec![menus]] } else { [vec![look], vec![menus, language]] }
}

/// The page laid out: each card, each row. Rows close up a little where a column would not fit at their usual gap; where that is not enough
/// (a language whose short lines take lines of their own, in most fonts: pt-BR's and Spanish's right column, the retro look's left one), the
/// names and the cards' heads give up some of their air too. Nothing is left out and nothing scrolls.
fn laid(facts: &Facts) -> Vec<Placed> {
    let columns = cards(facts);
    let height = |column: &[Card], air: Air| column.iter().map(|c| card_height(c, facts, air)).sum::<f32>() + CARD_GAP * column.len().saturating_sub(1) as f32;
    let room = PAGE_H - PAGE_TOP_LEAST * 2.0;
    let gap = columns.iter().map(|column| {
        let gaps = column.iter().map(|c| c.rows.len().saturating_sub(1)).sum::<usize>().max(1) as f32;
        (ROW_GAP - (height(column, Air { gap: ROW_GAP, tight: 0.0 }) - room).max(0.0) / gaps).max(ROW_GAP_LEAST)
    }).fold(ROW_GAP, f32::min);
    // One measure for both columns: a name is as far from its control on either side.
    let tight = columns.iter().map(|column| {
        let (loose, tight) = (height(column, Air { gap, tight: 0.0 }), height(column, Air { gap, tight: 1.0 }));
        if loose <= room { 0.0 } else { ((loose - room) / (loose - tight)).min(1.0) }
    }).fold(0.0, f32::max);
    let air = Air { gap, tight };
    let tallest = columns.iter().map(|c| height(c, air)).fold(0.0, f32::max);
    // Both columns start on one line, the page's content in the middle of its height.
    let top = ((PAGE_H - tallest) / 2.0).max(PAGE_TOP_LEAST).round();
    let mut out = Vec::new();
    for (n, column) in columns.into_iter().enumerate() {
        let x = MARGIN_X + n as f32 * (COLUMN_W + COLUMN_GAP);
        let mut y = top;
        for card in column {
            let h = card_height(&card, facts, air);
            let mut row_y = y + card_head(air);
            let rows = card.rows.iter().map(|row| {
                let rect = r(x + CARD_X, row_y, COLUMN_W - CARD_X * 2.0, row_height(*row, facts, air));
                row_y += rect.height() + gap;
                (*row, rect)
            }).collect();
            out.push(Placed { rect: r(x, y, COLUMN_W, h), card, rows });
            y += h + CARD_GAP;
        }
    }
    out
}

/// Where a row's control lies: at the row's bottom, under its name (and its short line, where that has lines of its own), across the card.
fn control(row: Rect, kind: Row, facts: &Facts) -> Rect {
    Rect::from_min_size(pos2(row.left(), row.bottom() - control_height(kind, facts)), vec2(row.width(), CONTROL_H))
}

/// The bar of colours, wherever the colour's row is: the left column's, whose sides never move.
pub(super) fn hue_bar() -> Rect {
    hue_bar_of(&Facts::default())
}

fn hue_bar_of(facts: &Facts) -> Rect {
    let row = laid(facts).into_iter().flat_map(|p| p.rows).find(|(row, _)| *row == Row::Colour).map(|(_, rect)| rect).expect("the colour's row is always there");
    let swatches = control(row, Row::Colour, facts);
    Rect::from_min_size(pos2(swatches.left(), swatches.bottom() + BAR_GAP), vec2(swatches.width(), BAR_H))
}

/// The colour on the bar at `x` on the page.
pub fn hue_at(x: f32) -> [u8; 3] {
    let bar = hue_bar();
    hue_color(((x - bar.left()) / bar.width()).clamp(0.0, 1.0))
}

pub(super) fn hue_color(t: f32) -> [u8; 3] {
    egui::ecolor::Hsva::new(t, 0.8, 1.0, 1.0).to_srgb()
}

/// Two ways of one thing, side by side in one track: its two halves.
fn halves(track: Rect) -> [Rect; 2] {
    // Each half of the track is what a laser or the mouse presses, all of its height; its pill is drawn inside it ([`draw_segment`]).
    let middle = track.center().x;
    [Rect::from_min_max(track.min, pos2(middle - 0.5, track.bottom())), Rect::from_min_max(pos2(middle + 0.5, track.top()), track.max)]
}

/// Three ways of one thing, side by side in one track: its three thirds.
fn thirds(track: Rect) -> [Rect; 3] {
    let third = track.width() / 3.0;
    let a = track.left() + third;
    let b = track.left() + third * 2.0;
    [
        Rect::from_min_max(track.min, pos2(a - 0.5, track.bottom())),
        Rect::from_min_max(pos2(a + 0.5, track.top()), pos2(b - 0.5, track.bottom())),
        Rect::from_min_max(pos2(b + 0.5, track.top()), track.max),
    ]
}

pub(super) fn settings_items(facts: &Facts) -> Vec<Item> {
    let mut out = Vec::new();
    let o = &facts.orbit;
    let retro = o.theme == MenuLook::Retro;
    let two = |out: &mut Vec<Item>, track: Rect, first: (Pick, &'static str, &'static str, bool), second: (Pick, &'static str, &'static str, bool)| {
        for (half, (pick, icon, label, on)) in halves(track).into_iter().zip([first, second]) {
            out.push(Item { action: Action::Set(pick), rect: half, look: Look::Segment { icon, label, on } });
        }
    };
    let mut steppers = Vec::new();
    let mut colour = None;
    let mut links = None;
    for placed in laid(facts) {
        for (row, rect) in placed.rows {
            let at = control(rect, row, facts);
            match row {
                Row::Theme => two(&mut out, at, (Pick::Theme(MenuLook::Modern), icons::PALETTE, tr("Modern"), !retro), (Pick::Theme(MenuLook::Retro), icons::MONITOR_PLAY, tr("Retro"), retro)),
                Row::Rendering => {
                    let ways = [
                        (Pick::Rendering(MenuRendering::Optimized), icons::GAUGE, tr("Optimized"), o.rendering == MenuRendering::Optimized),
                        (Pick::Rendering(MenuRendering::Normal), icons::CIRCLE_HALF, tr_ctx("rendering", "Normal"), o.rendering == MenuRendering::Normal),
                        (Pick::Rendering(MenuRendering::BestLook), icons::MAGIC_WAND, tr("Best look"), o.rendering == MenuRendering::BestLook),
                    ];
                    for (slot, (pick, icon, label, on)) in thirds(at).into_iter().zip(ways) {
                        out.push(Item { action: Action::Set(pick), rect: slot, look: Look::Segment { icon, label, on } });
                    }
                }
                Row::Layout => {
                    let strip = o.layout == OrbitLayout::Strip;
                    two(&mut out, at, (Pick::Layout(OrbitLayout::Wing), icons::SQUARES_FOUR, tr("Beside the menu"), !strip), (Pick::Layout(OrbitLayout::Strip), icons::ARROW_DOWN, tr("Under the menu"), strip));
                }
                Row::Motion => {
                    let springy = o.vr_motion == VrMotion::Springy;
                    two(&mut out, at, (Pick::Motion(VrMotion::Springy), icons::SPARKLE, tr("Springy"), springy), (Pick::Motion(VrMotion::Matched), icons::HAND_GRABBING, tr("Rigid"), !springy));
                }
                Row::Colour => {
                    colour = Some(at);
                    if retro {
                        let pictures = Rect::from_min_size(pos2(at.left(), at.bottom() + BAR_GAP + BAR_H + BAR_GAP), at.size());
                        two(&mut out, pictures, (Pick::Pictures(false), icons::IMAGE, tr("Monochrome"), !o.retro_pictures), (Pick::Pictures(true), icons::IMAGES, tr("Pictures in colour"), o.retro_pictures));
                    }
                }
                Row::Calibration => {
                    // Three buttons, each a thing asked for, never a choice already made: the check (pressed again while it records, it stops),
                    // lining up, which begins where the camera's tools show next in the headset, and the window's 3D picture timings switch (batch
                    // 1229), lit while on, pressed again to stop. One line: the page has no room for another under them.
                    let w = (at.width() - 16.0) / 3.0;
                    let third = |k: f32| Rect::from_min_size(pos2(at.left() + k * (w + 8.0), at.top()), vec2(w, at.height()));
                    out.push(Item { action: Action::Set(Pick::CalibrationCheck(!facts.calibration_check)), rect: third(0.0), look: Look::CalibrationAsk { ask: CalibrationAsk::Check } });
                    out.push(Item { action: Action::Set(Pick::LineUpCamera), rect: third(1.0), look: Look::CalibrationAsk { ask: CalibrationAsk::LineUp } });
                    out.push(Item { action: Action::Set(Pick::SplatTimings(!facts.splat_timings)), rect: third(2.0), look: Look::CalibrationAsk { ask: CalibrationAsk::Timings } });
                }
                Row::PageSize => steppers.push((at, Pick::PageSize(false), Pick::PageSize(true), Look::PageSizeName)),
                Row::Sound => steppers.push((at, Pick::Sound(false), Pick::Sound(true), Look::SoundName)),
                Row::Language => steppers.push((at, Pick::Language(false), Pick::Language(true), Look::LanguageName)),
                Row::Links => links = Some(at),
            }
        }
    }
    if effects_offered(facts) {
        out.push(Item { action: Action::Closing, rect: effects_button(facts), look: Look::ClosingOpen });
    }
    for (at, before, after, name) in steppers {
        let step = CONTROL_H;
        out.push(Item { action: Action::Set(before), rect: Rect::from_min_size(at.min, vec2(step, step)), look: Look::Step(false) });
        out.push(Item { action: Action::Idle, rect: Rect::from_min_max(pos2(at.left() + step + 8.0, at.top()), pos2(at.right() - step - 8.0, at.bottom())), look: name });
        out.push(Item { action: Action::Set(after), rect: Rect::from_min_size(pos2(at.right() - step, at.top()), vec2(step, step)), look: Look::Step(true) });
    }
    if let Some(at) = links {
        if orbiters_core::here::HERE.steam_vr {
            let w = (at.width() - 10.0) / 2.0;
            out.push(Item { action: Action::Page(Target::Microphones), rect: Rect::from_min_size(at.min, vec2(w, at.height())), look: Look::MicsOpen });
            out.push(Item { action: Action::Booster, rect: Rect::from_min_size(pos2(at.right() - w, at.top()), vec2(w, at.height())), look: Look::BoosterOpen });
        } else {
            out.push(Item { action: Action::Page(Target::Microphones), rect: at, look: Look::MicsOpen });
        }
    }
    if let Some(at) = colour {
        let gap = (at.width() - CONTROL_H * SWATCHES.len() as f32) / (SWATCHES.len() - 1) as f32;
        for i in 0..SWATCHES.len() {
            out.push(Item { action: Action::Set(Pick::Swatch(i)), rect: Rect::from_min_size(pos2(at.left() + i as f32 * (CONTROL_H + gap), at.top()), vec2(CONTROL_H, CONTROL_H)), look: Look::Swatch(i) });
        }
        out.push(Item { action: Action::Set(Pick::Hue), rect: Rect::from_min_size(pos2(at.left(), at.bottom() + BAR_GAP), vec2(at.width(), BAR_H)), look: Look::HueBar });
    }
    out
}

/// Menus close with an effect in a headset, where this system draws them ([`crate::closing_look`]).
fn effects_offered(facts: &Facts) -> bool {
    crate::closing_look::DRAWN_HERE && !facts.mac && !facts.desktop
}

/// The way to the closing effects' page: at the end of Appearance's head, as the page has no room for a row more.
fn effects_button(facts: &Facts) -> Rect {
    let card = laid(facts).into_iter().find(|p| p.card.icon == icons::PALETTE).map(|p| p.rect).expect("Appearance is always there");
    let head = card.top() + CARD_TOP + CARD_HEAD / 2.0;
    Rect::from_min_max(pos2(card.right() - 10.0 - EFFECTS_W, head - EFFECTS_H / 2.0), pos2(card.right() - 10.0, head + EFFECTS_H / 2.0))
}

/// A row's name and, after it where it helps, a short line on it.
fn row_words(row: Row, facts: &Facts) -> Option<(&'static str, Option<&'static str>)> {
    let retro = facts.orbit.theme == MenuLook::Retro;
    Some(match row {
        Row::Theme => (tr("Theme"), None),
        Row::Colour => (tr("Colour"), Some(if retro { tr("The one colour of everything") } else { tr("The accent of every button") })),
        Row::Rendering => (tr("Rendering"), Some(tr("Optimized saves the most; Best look adds frost"))),
        Row::Layout => (tr("Layout"), Some(tr("Where the tiles lie on the Quick Menu"))),
        Row::PageSize => (tr("Page size"), Some(tr("All tools and the other pages"))),
        Row::Motion => (tr("Tiles in VR"), Some(tr("How they follow your hand"))),
        Row::Sound => (tr("Sound in VR"), Some(tr("The output Windows uses when SteamVR starts"))),
        Row::Calibration => (tr("Advanced calibration"), Some(if facts.calibration_check { tr("Recording: follow the card below") } else { tr("Not needed in normal use") })),
        Row::Links | Row::Language => return None,
    })
}

/// The cards, their heads, the rows' names and the tracks the two ways of a row lie in: all that is not pressed.
pub(super) fn draw_settings(p: &Painter, facts: &Facts) {
    let retro = look::retro();
    for placed in laid(facts) {
        let card = placed.rect;
        // The window's card: its surface, a hairline round it (over the background, where its edge would otherwise go).
        let fill = if retro { look::header() } else { theme::alpha(theme::ink_850(), 0.82) };
        p.tile_filled(card, look::radius(look::CARD_RADIUS), fill);
        p.tile_stroke(card, look::radius(look::CARD_RADIUS), Stroke::new(1.0, Color32::from_white_alpha(16)), egui::StrokeKind::Inside);
        // Its head: its icon on a soft tile of the accent, its title, and what it is about.
        let head = Rect::from_min_size(pos2(card.left() + CARD_X, card.top() + CARD_TOP), vec2(card.width() - CARD_X * 2.0, CARD_HEAD));
        let tile = Rect::from_min_size(pos2(head.left(), head.center().y - 15.0), vec2(30.0, 30.0));
        p.tile_filled(tile, look::radius(9.0), theme::alpha(look::accent(), 0.16));
        widgets::icon(p, tile.center(), placed.card.icon, 18.0, look::accent());
        let font = look::font(20.0, weight::BOLD);
        let x = tile.right() + 12.0;
        let room = if placed.card.icon == icons::PALETTE && effects_offered(facts) { effects_button(facts).left() - 8.0 } else { head.right() };
        let title = fit(p, placed.card.title, &font, room - x);
        let wide = p.layout_no_wrap(title.clone(), font.clone(), look::label()).size().x;
        p.text(pos2(x, head.center().y), Align2::LEFT_CENTER, title, font, look::label());
        if let Some(about) = placed.card.about {
            about_after(p, pos2(x + wide + 12.0, head.center().y + 1.0), about, head.right());
        }
        for (row, rect) in placed.rows {
            if let Some((name, about)) = row_words(row, facts) {
                let font = name_font();
                let y = rect.top() + NAME_H / 2.0;
                let name = fit(p, name, &font, rect.width());
                let wide = p.layout_no_wrap(name.clone(), font.clone(), look::label()).size().x;
                p.text(pos2(rect.left(), y), Align2::LEFT_CENTER, name, font, look::label());
                if let Some(under) = about_under(row, facts) {
                    let galley = p.layout(under.to_string(), about_font(), look::muted(), ROW_W);
                    p.galley(pos2(rect.left(), rect.top() + NAME_H + ABOUT_GAP), galley, look::muted());
                } else if let Some(about) = about {
                    about_after(p, pos2(rect.left() + wide + 10.0, y + 1.0), about, rect.right());
                }
            }
            let at = control(rect, row, facts);
            let track = |track: Rect| p.tile_filled(track, look::radius(16.0), look::tile());
            match row {
                Row::Theme | Row::Rendering | Row::Layout | Row::Motion => track(at),
                Row::Colour if facts.orbit.theme == MenuLook::Retro => track(Rect::from_min_size(pos2(at.left(), at.bottom() + BAR_GAP + BAR_H + BAR_GAP), at.size())),
                _ => {}
            }
        }
    }
}

/// The short line after a name, in the room left on its line, a little smaller before it is cut (the language card's, in the retro look's
/// wider letters): none rather than a word or two of it.
fn about_after(p: &Painter, at: Pos2, about: &str, right: f32) {
    let room = right - at.x;
    if room < 60.0 {
        return;
    }
    let mut size = 14.0;
    let mut font = about_font();
    while size > 12.0 && p.layout_no_wrap(about.to_string(), font.clone(), look::muted()).size().x > room {
        size -= 0.5;
        font = look::font(size, weight::MEDIUM);
    }
    let words = fit(p, about, &font, room);
    if words == about || words.chars().count() > 8 {
        p.text(at, Align2::LEFT_CENTER, words, font, look::muted());
    }
}

/// One of the two ways of a row, in its track: the one chosen in the accent, the other on the track, lit under the pointer.
pub(super) fn draw_segment(p: &Painter, rect: Rect, icon: &str, label: &str, on: bool, hovered: bool, pressed: bool) {
    // The pill inside its half of the track: the track's edge around it, a little air from the other half.
    let rect = rect.shrink2(vec2(2.0, 3.0));
    let radius = look::radius(13.0);
    if on {
        p.tile_filled(rect, radius, look::accent());
    } else if pressed {
        p.tile_filled(rect, radius, look::tile_down());
    } else if hovered {
        p.tile_filled(rect, radius, look::tile_hover());
    }
    let ink = if on { look::on_accent() } else { look::label() };
    let narrow = rect.width() < 170.0;
    let icon_size = if narrow { 17.0 } else { 20.0 };
    let icon_gap = if narrow { 23.0 } else { 30.0 };
    let pad = if narrow { 14.0 } else { 22.0 };
    let room = (rect.width() - icon_gap - pad).max(24.0);
    let mut size = if narrow { 15.5 } else { 17.0 };
    let mut font = look::font(size, weight::SEMIBOLD);
    while size > 13.0 && p.layout_no_wrap(label.to_string(), font.clone(), ink).size().x > room {
        size -= 0.5;
        font = look::font(size, weight::SEMIBOLD);
    }
    let words = fit(p, label, &font, room);
    let wide = p.layout_no_wrap(words.clone(), font.clone(), ink).size().x;
    let left = rect.center().x - (wide + icon_gap) / 2.0;
    widgets::icon(p, pos2(left + icon_size * 0.5, rect.center().y), icon, icon_size, ink);
    p.text(pos2(left + icon_gap, rect.center().y), Align2::LEFT_CENTER, words, font, ink);
}

/// The name in the row of the sound device, or of the language.
pub(super) fn draw_stepper_name(p: &Painter, rect: Rect, icon: &str, name: &str) {
    p.tile_filled(rect, look::radius(14.0), look::tile());
    widgets::icon(p, pos2(rect.left() + 30.0, rect.center().y), icon, 24.0, look::label());
    // A long name a little smaller before it is cut (a language with this computer's in brackets, a device's long name): down to 13, where
    // Spanish's "Igual que esta computadora (English)" is whole in the retro look's wider letters too (15 in the modern one).
    let room = rect.width() - 70.0;
    let mut size = 19.0;
    let mut font = look::font(size, weight::SEMIBOLD);
    if p.layout_no_wrap(name.to_string(), font.clone(), look::label()).size().x > room {
        size = 16.5;
        font = look::font(size, weight::SEMIBOLD);
        while size > 13.0 && p.layout_no_wrap(name.to_string(), font.clone(), look::label()).size().x > room {
            size -= 0.5;
            font = look::font(size, weight::SEMIBOLD);
        }
    }
    p.text(pos2(rect.left() + 56.0, rect.center().y), Align2::LEFT_CENTER, fit(p, name, &font, room), font, look::label());
}

pub(super) fn sound_name(facts: &Facts) -> &str {
    facts.vr_output.as_deref().unwrap_or(tr("Leave it as it is"))
}

/// The language chosen. A language is in its own name, whatever the language now.
pub(super) fn language_name(facts: &Facts) -> String {
    crate::language::name_of(facts.language_choice)
}

/// What this sheet's things do, where they are pointed at.
pub(super) fn settings_caption(action: Action) -> Option<(String, String)> {
    let (a, b) = match action {
        Action::Settings => (tr("Settings"), tr("These menus' layout, colours, motion, sound and language.")),
        Action::Set(Pick::Hue) => (tr("Any colour"), tr("Press on the bar, or drag along it.")),
        Action::Closing => (tr(crate::closing_look::TITLE), tr(crate::closing_look::WHY)),
        Action::Set(Pick::Closing(effect)) => (crate::closing_look::name(effect), crate::closing_look::says(effect)),
        Action::Set(Pick::FireSwatch(_)) => (tr(crate::closing_look::COLOUR), crate::closing_look::says(orbiters_core::settings::ClosingEffect::Fire)),
        Action::Set(Pick::Rendering(_)) => (tr("Rendering"), tr("Optimized uses the least memory and GPU. Normal keeps the usual look. Best look plays the background and frosts bars.")),
        Action::Set(Pick::Sound(_)) => (tr("Sound in VR"), tr("The output Windows uses when SteamVR starts.")),
        Action::Set(Pick::Language(_)) => (tr("Language"), tr("Saved to your Orbiters account, and used on the website too.")),
        Action::Set(Pick::CalibrationCheck(_)) => (tr("Calibration check"), tr("Two minutes of how well Orbiters' tools stay on VRChat's elements while you move. Numbers only, saved in Orbiters' logs; it turns itself off.")),
        Action::Set(Pick::SplatTimings(_)) => (tr("3D picture timings"), tr("Every ten seconds, what 3D pictures cost the graphics card, in Orbiters' logs. Numbers only; nothing leaves this computer.")),
        Action::Set(Pick::LineUpCamera) => (tr("Line up the camera tools"), tr("Drag the tools onto VRChat's camera in VR, from where they show next")),
        _ => return None,
    };
    Some((a.to_string(), b.to_string()))
}

/// The next place in the language picker, or the one before, round.
pub fn language_after(now: Option<Language>, after: bool) -> Option<Language> {
    let places = crate::language::choices();
    let at = places.iter().position(|p| *p == now).unwrap_or(0);
    let next = if after { (at + 1) % places.len() } else { (at + places.len() - 1) % places.len() };
    places[next]
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_i18n::in_language;

    /// Each place once, and back where it began, either way.
    #[test]
    fn the_language_picker_goes_round_every_language() {
        let mut seen = vec![None];
        let mut at = None;
        for _ in 0..Language::ALL.len() {
            at = language_after(at, true);
            assert!(!seen.contains(&at), "{at:?}");
            seen.push(at);
        }
        assert_eq!(language_after(at, true), None, "and round");
        assert_eq!(language_after(None, false), Language::ALL.last().copied(), "and backwards");
    }

    /// Nothing of this sheet is left in English, in any language: what the coverage test asks of the source, here of what is drawn.
    #[test]
    fn the_sheet_says_all_of_it_in_each_language() {
        let retro = OrbitSettings { theme: MenuLook::Retro, ..Default::default() };
        let facts = Facts { sheet: Some(Sheet::Settings), orbit: retro, ..Facts::default() };
        let labels = |facts: &Facts| settings_items(facts).iter().filter_map(|i| if let Look::Segment { label, .. } = i.look { Some(label.to_string()) } else { None }).collect::<Vec<_>>();
        let english = labels(&facts);
        assert_eq!(english.len(), 11, "{english:?}");
        let words = |facts: &Facts| laid(facts).iter().flat_map(|p| p.rows.iter().filter_map(|(row, _)| row_words(*row, facts)).flat_map(|(n, a)| [Some(n), a]).flatten().chain([p.card.title]).map(String::from).collect::<Vec<_>>()).collect::<Vec<_>>();
        let english_words = words(&facts);
        for language in Language::TRANSLATED {
            in_language(language, || {
                for label in labels(&facts) {
                    assert!(!english.contains(&label) || ["Retro", "Monochrome", "Normal", "Modern"].contains(&label.as_str()), "{label} in {language:?}");
                }
                for word in words(&facts) {
                    assert!(!english_words.contains(&word) || ["Layout", "Retro"].contains(&word.as_str()), "{word} in {language:?}");
                }
                let (name, about) = settings_caption(Action::Set(Pick::Language(true))).unwrap();
                assert_ne!(name, "Language");
                assert_ne!(about, "Saved to your Orbiters account, and used on the website too.");
                assert_ne!(sound_name(&facts), "Leave it as it is");
            });
        }
    }

    /// Enzo, batch 1213: two columns that breathe. In every case the page can be in (a Mac's screen or Windows', the modern look or the retro one with its
    /// pictures' row, either rendering), everything is on the page, nothing lies on anything else, both columns start on one line, their rows keep air between
    /// them, the cards of a column do not touch, and the two columns end within a row of each other where the page lets them.
    #[test]
    fn two_columns_of_cards_fit_the_page_and_breathe() {
        use orbiters_core::settings::MenuRendering;
        for mac in [false, true] {
            for theme in [MenuLook::Modern, MenuLook::Retro] {
                for rendering in [MenuRendering::Optimized, MenuRendering::Normal, MenuRendering::BestLook] {
                    let facts = Facts { sheet: Some(Sheet::Settings), mac, orbit: OrbitSettings { theme, rendering, ..Default::default() }, ..Facts::default() };
                    let items = settings_items(&facts);
                    for (n, a) in items.iter().enumerate() {
                        assert!(a.rect.top() >= PAGE_TOP_LEAST - 0.01 && a.rect.bottom() <= PAGE_H - PAGE_TOP_LEAST + 0.01 && a.rect.left() >= MARGIN_X && a.rect.right() <= 1024.0 - MARGIN_X, "{:?} at {:?}", a.look, a.rect);
                        assert!(items[n + 1..].iter().all(|b| !a.rect.intersects(b.rect)), "{:?} on another ({mac} {theme:?})", a.look);
                        assert!(a.rect.height() >= 40.0 && a.rect.width() >= 40.0, "a laser's size: {:?}", a.look);
                    }
                    let placed = laid(&facts);
                    let left: Vec<&Placed> = placed.iter().filter(|p| p.rect.left() < 500.0).collect();
                    let right: Vec<&Placed> = placed.iter().filter(|p| p.rect.left() > 500.0).collect();
                    assert!(!left.is_empty() && !right.is_empty(), "two columns");
                    assert_eq!(left[0].rect.top(), right[0].rect.top(), "one line");
                    for column in [&left, &right] {
                        for pair in column.windows(2) {
                            assert!(pair[1].rect.top() - pair[0].rect.bottom() >= CARD_GAP - 0.01);
                        }
                        for p in column.iter() {
                            assert!(p.rect.contains_rect(p.rows.last().unwrap().1), "its rows inside it");
                            for pair in p.rows.windows(2) {
                                assert!(pair[1].1.top() - pair[0].1.bottom() >= ROW_GAP_LEAST - 0.01, "air between rows");
                            }
                        }
                    }
                    let ends = [left.last().unwrap().rect.bottom(), right.last().unwrap().rect.bottom()];
                    assert!((ends[0] - ends[1]).abs() <= 120.0 || theme == MenuLook::Retro, "balanced: {ends:?} ({mac} {theme:?})");
                    let has = |pick: Pick| items.iter().any(|i| i.action == Action::Set(pick));
                    assert!(has(Pick::Rendering(MenuRendering::Optimized)) && has(Pick::Rendering(MenuRendering::Normal)) && has(Pick::Rendering(MenuRendering::BestLook)), "all three renderings");
                    assert_eq!(has(Pick::Pictures(true)), theme == MenuLook::Retro, "pictures' colours with the retro look alone");
                    assert_eq!(has(Pick::Motion(VrMotion::Matched)), !mac);
                    assert!(has(Pick::Language(true)) && has(Pick::PageSize(true)) && has(Pick::Swatch(7)) && has(Pick::Hue));
                    let lit = items.iter().filter(|i| matches!(i.look, Look::Segment { on: true, .. })).count();
                    let segments = items.iter().filter(|i| matches!(i.look, Look::Segment { .. })).count();
                    // Advanced calibration's two buttons where a headset's rows are (not on a Mac): asked for, never lit as a choice.
                    assert_eq!(items.iter().filter(|i| matches!(i.look, Look::CalibrationAsk { .. })).count(), if mac { 0 } else { 3 });
                    // Beside them, the 3D picture timings' switch (batch 1229), off by default: pressed, it turns on.
                    assert_eq!(has(Pick::SplatTimings(true)), !mac, "the timings' switch where a headset's rows are");
                    let expected_rows = if mac { if theme == MenuLook::Retro { 4 } else { 3 } } else if theme == MenuLook::Retro { 5 } else { 4 };
                    assert_eq!(lit, expected_rows, "one way of each row chosen");
                    assert_eq!(segments, expected_rows * 2 + 1, "two options per row except three for Rendering");
                }
            }
        }
    }

    /// `f` with the app's bundled font `id`, on a thread of its own: what is measured with is a thread's, and the font another test chose for
    /// the process does not reach it.
    fn in_font<R: Send + 'static>(id: &'static str, f: impl FnOnce() -> R + Send + 'static) -> R {
        std::thread::spawn(move || orbiters_ui::faces::in_face(id, f)).join().unwrap_or_else(|e| std::panic::resume_unwind(e))
    }

    /// Second Mac pass (2026-12-21): a row's short line that does not fit after its name goes whole on rows of its own, and the row grows by
    /// them; pt-BR's Rendering line ("Otimizado economiza mais; Melhor visual adiciona fosco") was cut with "…". English keeps its one line.
    #[test]
    fn a_short_line_too_long_for_its_name_s_line_gets_rows_of_its_own() {
        in_font(orbiters_ui::own_look::FONT, a_short_line_gets_rows);
    }

    fn a_short_line_gets_rows() {
        let rendering = |facts: &Facts| laid(facts).into_iter().flat_map(|p| p.rows).find(|(row, _)| *row == Row::Rendering).unwrap().1;
        for mac in [false, true] {
            let facts = Facts { sheet: Some(Sheet::Settings), mac, ..Facts::default() };
            let english = in_language(Language::En, || rendering(&facts));
            assert_eq!(english.height(), NAME_H + NAME_GAP + CONTROL_H, "English's line fits after its name");
            in_language(Language::PtBr, || {
                let (name, about) = row_words(Row::Rendering, &facts).unwrap();
                let row = rendering(&facts);
                let width = COLUMN_W - CARD_X * 2.0;
                assert!(measure(name, &look::font(17.0, weight::SEMIBOLD)) + 10.0 + measure(about.unwrap(), &look::font(14.0, weight::MEDIUM)) > width);
                assert!(row.height() > english.height(), "the row makes room for its line: {row:?}");
                assert!(measure(about.unwrap(), &look::font(14.0, weight::MEDIUM)) <= width * 2.0, "two rows hold it whole");
                // Still all on the page, nothing scrolled.
                assert!(laid(&facts).iter().all(|p| p.rect.bottom() <= PAGE_H), "{mac}");
            });
        }
    }

    /// The page in every font the app brings, every language and both looks. The app's own font is Nunito, not the one a test starts with: in it
    /// more of pt-BR's lines take rows of their own, and the last card ran off the bottom of the page (2026-12-22). Each font as [`in_font`] has it.
    #[test]
    fn everything_is_on_the_page_in_every_font_and_language() {
        let mut faces = vec![""];
        faces.extend(orbiters_ui::faces::BUNDLED.iter().map(|b| b.id));
        assert!(faces.contains(&orbiters_ui::own_look::FONT));
        let off: Vec<String> = faces.into_iter().flat_map(|face| {
            in_font(face, || {
                let mut off = Vec::new();
                for language in Language::ALL {
                    for theme in [MenuLook::Modern, MenuLook::Retro] {
                        look::set_retro_for_test(theme == MenuLook::Retro);
                        for (mac, calibration_check) in [(false, false), (false, true), (true, false)] {
                            let facts = Facts { sheet: Some(Sheet::Settings), mac, calibration_check, orbit: OrbitSettings { theme, ..Default::default() }, ..Facts::default() };
                            in_language(language, || {
                                let bottom = laid(&facts).iter().map(|p| p.rect.bottom()).fold(0.0, f32::max);
                                if bottom > PAGE_H - PAGE_TOP_LEAST + 0.01 {
                                    off.push(format!("{:?} {language:?} {theme:?} mac {mac} checking {calibration_check}: ends at {bottom}", orbiters_ui::faces::key()));
                                }
                            });
                        }
                    }
                }
                off
            })
        }).collect();
        assert!(off.is_empty(), "off the page of {PAGE_H}:\n{}", off.join("\n"));
    }

    /// The bar a colour is dragged along is where the page draws it, in every case: what `hue_at` reads is the bar's.
    #[test]
    fn the_bar_of_colours_is_where_it_is_drawn() {
        for mac in [false, true] {
            for theme in [MenuLook::Modern, MenuLook::Retro] {
                let facts = Facts { sheet: Some(Sheet::Settings), mac, orbit: OrbitSettings { theme, ..Default::default() }, ..Facts::default() };
                let bar = settings_items(&facts).into_iter().find(|i| i.look == Look::HueBar).unwrap().rect;
                assert_eq!(bar.x_range(), hue_bar().x_range());
                assert_eq!(hue_at(bar.left()), hue_color(0.0));
            }
        }
    }
}
