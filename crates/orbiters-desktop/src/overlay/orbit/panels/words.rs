//! Captions, status wording, text layout, ring masks, and sheet corner cuts.

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::overlay::orbit::zones::{self, Ring, Zone};
#[allow(unused_imports)]
use super::look::Tiles as _;
#[allow(unused_imports)]
use egui::epaint::{Mesh, RectShape, Vertex, WHITE_UV};
#[allow(unused_imports)]
use egui::{pos2, vec2, Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, TextureId, Vec2};
#[allow(unused_imports)]
use orbiters_core::settings::{MenuLook, OrbitLayout, OrbitSettings, VrMotion};
#[allow(unused_imports)]
use orbiters_i18n::{mark, tr, tr_ctx, tr_latin};
#[allow(unused_imports)]
use orbiters_n4n0_core::menu::{PhotoMode, Target};
#[allow(unused_imports)]
use orbiters_ui::theme::{self, weight};
#[allow(unused_imports)]
use orbiters_ui::{icons, widgets};
#[allow(unused_imports)]
use std::path::PathBuf;

/// The words about what is pointed at, or what to do first, in a pill as wide as they are. Nothing to say: nothing shows.
/// The chip's text size on the menus, in their units: about the "3D" badge on Worlds in 3D, which reads in a headset.
pub const BETA_SIZE: f32 = 10.5;
/// The row the chip takes over the wing's name pill, in a headset.
pub const BETA_ROW: f32 = 22.0;

/// The word on the chip: Beta in the language now, in capitals where the language has them.
pub(super) fn beta_word() -> String {
    tr_ctx("chip", "Beta").to_uppercase()
}

/// How wide the beta's chip is at text size `size`.
pub fn beta_chip_width(p: &Painter, size: f32) -> f32 {
    p.layout_no_wrap(beta_word(), look::font(size, weight::BOLD), Color32::WHITE).size().x + size * 1.3
}

/// The chip that says this is a beta (Enzo, 2026-11-15): the accent's colour on a tint of it, its left end at `left_center`. Its width.
pub fn beta_chip(p: &Painter, left_center: Pos2, size: f32) -> f32 {
    status_chip(p, left_center, size, &beta_word(), look::accent())
}

/// A chip like the beta's, of `colour`, saying `words`: its left end at `left_center`. Its width.
pub(super) fn status_chip(p: &Painter, left_center: Pos2, size: f32, words: &str, colour: Color32) -> f32 {
    let galley = p.layout_no_wrap(words.to_string(), look::font(size, weight::BOLD), colour);
    let w = galley.size().x + size * 1.3;
    let h = size + 9.0;
    let chip = Rect::from_min_size(pos2(left_center.x, left_center.y - h / 2.0), vec2(w, h));
    p.tile_filled(chip, look::radius(h / 2.0), theme::mix(look::opaque(), colour, 0.2));
    p.galley(chip.center() - galley.size() / 2.0, galley, colour);
    w
}

/// Where the beta's row over the wing may lay its chips, left to right, in the caption's `rect`: clear of Quit everything
/// ([`Zone::QmQuit`]) where it shows, at the row's right end on the left hand and at its left end on the right hand.
pub(super) fn beta_row_span(rect: Rect, facts: &Facts) -> (f32, f32) {
    let quit = if quit_shown(facts) { crate::overlay::orbit::zones::QM_QUIT + 6.0 } else { 0.0 };
    if facts.wing_on_the_left {
        (rect.left() + 2.0 + quit, rect.right() - 2.0)
    } else {
        (rect.left() + 2.0, rect.right() - 2.0 - quit)
    }
}

pub(super) fn draw_caption(p: &Painter, zone: Zone, rect: Rect, facts: &Facts) {
    // While Quit everything's expanded card sits over the wing's top, suppress QmCaption so no overlapping tooltip or BETA chip fights it.
    if zone == Zone::QmCaption && quit_shown(facts) && quit_expand::expanded(facts) {
        return;
    }
    // Over the wing in a headset, a row of its own for the beta's chip, over the left end of the name pill (its Hide): the words go above it.
    let mut rect = rect;
    if zone == Zone::QmCaption && !facts.hidden && !facts.strip_caption && !(facts.desktop && !facts.vr_close) {
        let row = rect.bottom() - BETA_ROW / 2.0;
        // Quit everything ends the row at the wing's outer end: its right on the left hand, its left on the right hand, where the chips
        // start after it.
        let (start, end) = beta_row_span(rect, facts);
        let beta = beta_chip(p, pos2(start, row), BETA_SIZE);
        // What runs right after it (batch 1216 [11]), where it fits whole before Quit everything.
        if let Some((words, colour)) = running_chip(facts) {
            let at = start + beta + 6.0;
            let (words, font) = fitted(p, &words, BETA_SIZE, weight::BOLD, end - at - BETA_SIZE * 1.3, 8.0);
            status_chip(p, pos2(at, row), font.size, &words, colour);
        }
        rect.max.y -= BETA_ROW;
    }
    // The update button between them, on a screen in the name's own row.
    if zone == Zone::QmCaption && !facts.strip_caption && update_shown(facts) {
        rect.max.y -= update_row(facts);
    }
    // Under the camera's tiles: its own words ([`camera_words`]), on the tiles' side.
    if zone == Zone::CameraCaption {
        if let Some((first, second)) = camera_words(facts) {
            // In a headset the words are their own level label under the camera ([`super::vr`]): centred on it.
            let side = if facts.desktop { Some(facts.camera.on_the_right) } else { None };
            draw_camera_words(p, rect, &first, &second, side);
        }
        return;
    }
    let on_the_wheel = zone == Zone::WheelCaption;
    // On a desktop's wheel what is pointed at is said in the disc in its middle, nearer than any caption.
    // And on a sheet with its band up, in that: one place says it.
    // On a desktop's wheel what is pointed at is said here, over the ring: a disc over VRChat's wheel hid all of it (round 13's judges). The disc is there only while a 3D
    // picture waits.
    let disc = on_the_wheel && facts.digits && facts.picture_wait.is_some();
    let pointed = facts.pointed.filter(|_| !disc && !(facts.hint_band && facts.sheet.is_some()));
    let words = caption_words(zone, facts, pointed);
    if disc && facts.pointed.is_some() && words.is_none() {
        return;
    }
    // On the wheel, whose it is, whatever it has to say.
    let words = if on_the_wheel { words.or_else(|| Some(("Orbiters".to_string(), String::new()))) } else { words };
    // On a screen nothing else says whose the wing is while nothing is pointed at: its name and the chip alone.
    if words.is_none() && zone == Zone::QmCaption && facts.desktop && !facts.vr_close && !facts.strip_caption && !facts.hidden {
        if !update_shown(facts) {
            draw_wing_name(p, rect);
        }
        return;
    }
    let Some((first, second)) = words else { return };
    // What plays's own picture beside its words, where it is what is pointed at.
    let on_the_wing = zone == Zone::QmCaption && !facts.strip_caption;
    if let (Some(Action::PlayPause), Some(id), false) = (pointed, facts.art, on_the_wing) {
        draw_words_with_art(p, rect, &first, &second, id, false);
        return;
    }
    if on_the_wing {
        draw_words_left(p, rect, &first, &second, facts.desktop && !facts.vr_close, if pointed == Some(Action::Update) { UPDATE_ROWS } else { 3 });
        return;
    }
    // Under the strip of a narrow window, one line: two were squeezed against the window's foot (round 13's judges).
    if zone == Zone::QmCaption && facts.strip_caption && !second.is_empty() {
        if pointed == Some(Action::Update) {
            draw_update_words(p, rect, &first, &second);
            return;
        }
        draw_words_marked(p, rect, &format!("{first}: {second}"), "", false);
        return;
    }
    // In a headset the wheel has one head over the ring's top, on its axis: this, and Hide at its right end (round 19's judges: two stacked pills).
    if on_the_wheel && !facts.desktop {
        draw_wheel_head(p, rect, &first, &second, facts.before.is_none());
        return;
    }
    draw_words_marked(p, rect, &first, &second, on_the_wheel);
}

/// What a caption of the wheel or the Quick Menu says: what cannot wait, what is pointed at, OSC off where no camera tools nor sheet head say it
/// ([`super::osc_line_in`]: under the wheel, batch 1227 D, as VRChat's camera and its OSC switch are both in the wheel VRChat shows under it, and in the Quick Menu's
/// wing, round 7, the owner: "show the OSC-off line outside the camera tools too"), and only then how to use it: that hint shows for a menu's first openings, and hid the
/// line whole (the real session of 2026-12-21).
pub(super) fn caption_words(zone: Zone, facts: &Facts, pointed: Option<Action>) -> Option<(String, String)> {
    said_now(facts)
        .or_else(|| pointed.and_then(|a| caption(a, facts)))
        // (Neither VRChat's switch nor how to use its menus means anything before it is there.)
        .or_else(|| osc_caption(zone, facts).filter(|_| facts.before.is_none()))
        .or_else(|| facts.hint.filter(|_| facts.before.is_none()).map(|(a, b)| (tr(a).to_string(), tr(b).to_string())))
}

/// The OSC-off line a caption says when it has nothing else to say ([`super::osc_line_in`]): the wheel's and the Quick Menu's wing's, in
/// its short form (the steps, whole in the wing's few lines: the long one was cut there); none under the camera tools ([`camera_words`]
/// has the long one) nor anywhere while the camera tools or a sheet's head say it.
pub(super) fn osc_caption(zone: Zone, facts: &Facts) -> Option<(String, String)> {
    let off = facts.camera.osc_off.filter(|_| super::osc_line_in(facts) == Some(super::OscLineIn::Caption))?;
    matches!(zone, Zone::WheelCaption | Zone::QmCaption).then(|| super::osc_off_short(off))
}

/// How a waiting picture is called off, from what is up now.
pub(super) fn wait_off(facts: &Facts) -> &'static str {
    match facts.sheet {
        Some(Sheet::Pictures) => tr("Press its button again to call it off"),
        Some(_) => tr("Media calls it off"),
        None if facts.digits => tr("Press 6 again to call it off"),
        None => tr("Press Media again to call it off"),
    }
}

/// What goes before anything else the caption would say: what stopped a 3D picture, or what one waits for.
pub(super) fn said_now(facts: &Facts) -> Option<(String, String)> {
    facts.note.clone().or_else(|| facts.picture_wait.map(|wait| wait_words(wait, facts.picture_mode, wait_off(facts)))).or_else(|| facts.n4n0_says.clone().map(|said| ("N4N0".to_string(), said)))
}

/// What a 3D picture's timer says while it counts: of people, the pose to take (Enzo 2026-12-03: "so the user can take a pose").
pub fn countdown_words(seconds: u32, mode: Option<PhotoMode>) -> (String, String) {
    let then = if mode == Some(PhotoMode::People) { tr("Take your pose and hold it until the camera stops.") } else { tr("VRChat's camera then flies around by itself.") };
    (tr!("3D picture in {seconds}", seconds = seconds), then.into())
}

/// What a 3D picture says as the camera flies: of people, hold the pose.
pub fn flying_words(mode: Option<PhotoMode>) -> (String, String) {
    let then = if mode == Some(PhotoMode::People) { tr("Hold your pose: the camera is flying around you.") } else { tr("The camera is flying. Stay where you are for a moment.") };
    (tr("3D picture in progress").into(), then.into())
}

/// What a sheet's head says of what is going on.
pub(super) fn status_now(facts: &Facts) -> Option<(String, String)> {
    if let Some(seconds) = facts.countdown {
        return Some(countdown_words(seconds, facts.picture_mode));
    }
    if facts.picture_flying {
        return Some(flying_words(facts.picture_mode));
    }
    said_now(facts)
        .or_else(|| facts.invite_said.clone().map(|said| (sheet_name(&facts.sheet_title).to_string(), said)))
        .or_else(|| facts.view_said.clone().filter(|_| facts.sheet == Some(Sheet::Pictures)))
        // OSC off, last (batch 1227 round 7): the head's one line, in its short form (the head's second line is one line, never cut), where no
        // camera tools are drawn to say it.
        .or_else(|| facts.camera.osc_off.filter(|_| super::osc_line_in(facts) == Some(super::OscLineIn::Sheet)).map(super::osc_off_short))
}

/// What a 3D picture waits for, in the caption's two lines: which picture, the steps, and how to call it off where this is said.
pub fn wait_words(wait: orbiters_n4n0::status::PhotoWait, mode: Option<PhotoMode>, off: &str) -> (String, String) {
    match wait {
        // One whole sentence for each picture: the picture's name does not go in front of a fixed part in every language.
        orbiters_n4n0::status::PhotoWait::Camera => {
            let first = if mode == Some(PhotoMode::People) { tr("3D picture of people: waiting for the camera") } else { tr("3D picture of this world: waiting for the camera") };
            (first.to_string(), tr!("Esc, the camera tab, then Stream Camera  \u{b7}  {off}", off = off))
        }
        orbiters_n4n0::status::PhotoWait::Move => (tr("Move VRChat's camera a little").into(), tr("The 3D picture starts as soon as Orbiters sees where it is.").into()),
    }
}

/// The wheel's head in a headset: all of its part, round at its left where Hide ends it at its right (`hides`; over our own wheel it is alone, and
/// round at both), its mark and then its words from the left.
pub(super) fn draw_wheel_head(p: &Painter, rect: Rect, first: &str, second: &str, hides: bool) {
    let r = (rect.height() / 2.0) as u8;
    let right = if hides { 0 } else { r };
    p.tile_filled(rect, egui::CornerRadius { nw: r, sw: r, ne: right, se: right }, look::panel());
    widgets::icon(p, pos2(rect.left() + 26.0, rect.center().y), icons::N4N0_MARK, 20.0, look::label());
    // The beta's chip right after the mark: whose the ring is and what it is, whatever the head says.
    let chip = beta_chip(p, pos2(rect.left() + 44.0, rect.center().y), BETA_SIZE + 0.5);
    let (big, small) = (look::font(15.0, weight::BOLD), look::font(13.0, weight::MEDIUM));
    let x = rect.left() + 44.0 + chip + 10.0;
    let room = rect.right() - x - 10.0;
    if second.is_empty() {
        // At rest its name alone, in the middle of its part.
        p.text(pos2((x + rect.right()) / 2.0 - 8.0, rect.center().y), Align2::CENTER_CENTER, fit(p, first, &big, room), big, look::label());
        return;
    }
    // What a cell does whole, on two lines where one does not hold it: the head is no wider than the ring it lies over.
    let mut job = egui::text::LayoutJob::simple(second.to_string(), small, look::muted(), room);
    job.wrap.max_rows = 2;
    job.wrap.overflow_character = Some('\u{2026}');
    let said = p.layout_job(job);
    let high = 19.0 + said.size().y;
    let top = rect.center().y - high / 2.0;
    p.text(pos2(x, top + 9.0), Align2::LEFT_CENTER, fit(p, first, &big, room), big, look::label());
    p.galley(pos2(x, top + 19.0), said, look::muted());
}

/// Two lines in a pill as wide as they are.
pub fn draw_words(p: &Painter, rect: Rect, first: &str, second: &str) {
    draw_words_marked(p, rect, first, second, false);
}

/// How high the wing's caption may be, in the menu's units: its card at its tallest (the name's row, two lines of what it is, three of what it says, its padding)
/// in every language, with a little room. The zone is this high ([`crate::overlay::orbit::zones::Zone::units`]); the test
/// `tests::the_wings_caption_shows_whole_in_every_language` measures the card against it.
pub const WING_WORDS_HIGH: f32 = 142.0;

/// The name's row over a named caption (mark, "Orbiters", the beta's chip and the line under them).
pub(super) const WING_NAME_ROW: f32 = 26.0;

/// The wing's caption laid out `room` wide: what it is (up to two lines), what it says (up to `rows`) and the card's height. Where the card would be higher than
/// `high` (a panel smaller than its zone), what it says gives up lines first, then what it is: the card stays whole, its rounded top and padding inside its panel.
pub fn words_left_layout(p: &Painter, room: f32, high: f32, first: &str, second: &str, named: bool, rows: usize) -> (std::sync::Arc<egui::Galley>, std::sync::Arc<egui::Galley>, f32) {
    let lines = |words: &str, font: FontId, ink: Color32, rows: usize| {
        let mut job = egui::text::LayoutJob::simple(words.to_string(), font, ink, room);
        job.wrap.max_rows = rows;
        job.wrap.overflow_character = Some('\u{2026}');
        p.layout_job(job)
    };
    let head = if named { WING_NAME_ROW } else { 0.0 };
    let (mut big_rows, mut small_rows) = (2, rows);
    loop {
        // At 13 px and more on a 1280 x 720 screen (round 15's judges found it smaller).
        let (big, small) = (lines(first, look::font(15.0, weight::BOLD), look::label(), big_rows), lines(second, look::font(13.5, weight::MEDIUM), look::muted(), small_rows));
        let card = head + big.size().y + if second.is_empty() { 0.0 } else { small.size().y + 2.0 } + 14.0;
        if card <= high || (big_rows, small_rows) == (1, 1) {
            return (big, small, card.min(high));
        }
        if small_rows > 1 && !second.is_empty() {
            small_rows -= 1;
        } else {
            (big_rows, small_rows) = (1, 1);
        }
    }
}

/// Its words on the wing: as wide as the wing is, right over its name, as high as they take.
/// `named`: the wing's own name over what it says, in one box (on a screen, where no pill of its own is under it).
pub(super) fn draw_words_left(p: &Painter, rect: Rect, first: &str, second: &str, named: bool, rows: usize) {
    let (big, small, high) = words_left_layout(p, rect.width() - 20.0, rect.height(), first, second, named, rows);
    let head = if named { WING_NAME_ROW } else { 0.0 };
    let pill = Rect::from_min_max(pos2(rect.left(), rect.bottom() - high), rect.max);
    p.tile_filled(pill, look::radius(12.0), look::panel());
    if named {
        widgets::icon(p, pill.min + vec2(18.0, 16.0), icons::N4N0_MARK, 16.0, look::label());
        // "Orbiters" beside N4N0's mark, as the wheel's head has it: with the beta's chip, "Orbiters N4N0" is wider than the wing.
        let name = p.text(pill.min + vec2(32.0, 16.0), Align2::LEFT_CENTER, "Orbiters", look::font(13.5, weight::SEMIBOLD), look::label());
        beta_chip(p, pos2(name.right() + 8.0, pill.top() + 16.0), BETA_SIZE);
        p.line_segment([pill.min + vec2(10.0, 29.0), pos2(pill.right() - 10.0, pill.top() + 29.0)], Stroke::new(1.0, Color32::from_white_alpha(28)));
    }
    let below = big.size().y;
    p.galley(pill.min + vec2(10.0, 7.0 + head), big, look::label());
    if !second.is_empty() {
        p.galley(pill.min + vec2(10.0, 9.0 + head + below), small, look::muted());
    }
}

/// The wing's name and the beta's chip on a pill of their own at the foot of `rect`, where the caption's head would be.
pub(super) fn draw_wing_name(p: &Painter, rect: Rect) {
    let font = look::font(13.5, weight::SEMIBOLD);
    let name = p.layout_no_wrap("Orbiters".to_string(), font.clone(), look::label()).size().x;
    let pill = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 32.0), pos2((rect.left() + 32.0 + name + 8.0 + beta_chip_width(p, BETA_SIZE) + 10.0).min(rect.right()), rect.bottom()));
    p.tile_filled(pill, look::radius(12.0), look::panel());
    widgets::icon(p, pos2(pill.left() + 18.0, pill.center().y), icons::N4N0_MARK, 16.0, look::label());
    let name = p.text(pos2(pill.left() + 32.0, pill.center().y), Align2::LEFT_CENTER, "Orbiters", font, look::label());
    beta_chip(p, pos2(name.right() + 8.0, pill.center().y), BETA_SIZE);
}

/// The update button ([`crate::update_offer`]), as the window's beside its name: green and filled once it can be pressed, a tint of it with
/// its ring while it downloads and with its icon while it waits or restarts; a warning in the warning's tone. Nothing of it moves by itself.
pub(super) fn draw_update(p: &Painter, rect: Rect, facts: &Facts, hovered: bool, pressed: bool) {
    use crate::update_offer::Kind;
    let Some(offer) = facts.update.as_ref() else { return };
    let live = offer.kind == Kind::Ready;
    let warns = offer.warns() || offer.kind == Kind::SetupBlocked;
    let (tone, on_tone) = if warns { (theme::WARN, theme::ink_950()) } else if look::retro() { (look::accent(), look::on_accent()) } else { (theme::accent(), theme::on_accent()) };
    // In the strip's first column, under N4N0's mark.
    let narrow = rect.width() < 60.0;
    let pill = if narrow { Rect::from_center_size(pos2(rect.center().x + 1.0, rect.bottom() - 9.0), vec2(34.0, 19.0)) } else { update_pill(rect, facts) };
    let armed = facts.corner.armed == Some(Action::Update);
    let fill = if live {
        theme::mix(tone, if pressed { Color32::BLACK } else { Color32::WHITE }, if pressed { 0.15 } else if hovered { 0.18 } else { 0.0 })
    } else {
        theme::mix(look::opaque(), tone, if hovered { 0.22 } else { 0.14 })
    };
    let radius = look::radius(pill.height() / 2.0);
    p.tile_filled(pill, radius, fill);
    if warns || armed {
        p.tile_stroke(pill.shrink(0.75), radius, Stroke::new(1.5, if armed { look::label() } else { theme::mix(look::opaque(), tone, 0.75) }), egui::StrokeKind::Inside);
    }
    let ink = if live { on_tone } else { tone };
    let icon = |at: Pos2, size: f32| match offer.kind {
        Kind::Downloading => {
            orbiters_ui::paint::ring(p, at, size * 0.42, 2.0, theme::mix(look::opaque(), tone, 0.4));
            orbiters_ui::paint::arc(p, at, size * 0.42, -std::f32::consts::FRAC_PI_2, std::f32::consts::TAU * offer.fraction.unwrap_or(0.0), 2.0, tone);
        }
        Kind::Restarting => widgets::icon(p, at, icons::CIRCLE_NOTCH, size, ink),
        Kind::Waiting => widgets::icon(p, at, icons::CLOCK, size, ink),
        Kind::Ready => widgets::icon(p, at, icons::DOWNLOAD_SIMPLE, size, ink),
        Kind::SetupBlocked | Kind::PartBlocked | Kind::DownloadFailed | Kind::ToMove => widgets::icon(p, at, icons::WARNING, size, ink),
    };
    if narrow {
        icon(pill.center(), 14.0);
        return;
    }
    // Its icon and its word together in the middle; a word too long for the row beside its icon gives up a little size first.
    let (words, font) = update_words(p, pill, offer);
    const LEAD: f32 = UPDATE_LEAD;
    let said = p.layout_no_wrap(words, font, ink);
    let left = pill.center().x - (LEAD + said.size().x) / 2.0;
    icon(pos2(left + 8.0, pill.center().y), 16.0);
    p.galley(pos2(left + LEAD, pill.center().y - said.size().y / 2.0), said, ink);
}

/// How many lines the button's words may take on the wing ([`super::UPDATE_WORDS_MORE`]).
pub const UPDATE_ROWS: usize = 7;

/// The strip's words for the button, on as many lines as their place holds: what a press does is said whole.
fn draw_update_words(p: &Painter, rect: Rect, first: &str, second: &str) {
    let said = update_words_in_strip(p, rect.size(), first, second);
    let pill = Rect::from_center_size(rect.center(), said.size() + vec2(24.0, 8.0));
    p.tile_filled(pill, look::radius(12.0), look::panel());
    p.galley(pill.min + vec2(12.0, 4.0), said, look::label());
}

pub fn update_words_in_strip(p: &Painter, size: Vec2, first: &str, second: &str) -> std::sync::Arc<egui::Galley> {
    let between = if first.ends_with(['?', '？']) { " " } else { ": " };
    let mut at = 13.0;
    loop {
        let font = look::font(at, weight::SEMIBOLD);
        let row = p.layout_no_wrap("N".into(), font.clone(), look::label()).size().y; // i18n: not shown (a line's height)
        let mut job = egui::text::LayoutJob::simple(format!("{first}{between}{second}"), font, look::label(), size.x - 24.0);
        job.wrap.max_rows = (((size.y - 8.0) / row).floor() as usize).max(1);
        job.wrap.overflow_character = Some('\u{2026}');
        let said = p.layout_job(job);
        if !said.elided || at <= 10.0 {
            return said;
        }
        at -= 0.5;
    }
}

/// From the start of the button's icon to its word.
const UPDATE_LEAD: f32 = 21.0;

/// The button itself on its row.
pub fn update_pill(row: Rect, facts: &Facts) -> Rect {
    // (A hair inside its part: its rounded edge is soft, and would be cut at the part's own.)
    Rect::from_min_max(pos2(row.left() + if on_a_screen(facts) { UPDATE_MARK } else { 0.0 }, row.top()), row.max).shrink(1.0)
}

fn update_words(p: &Painter, pill: Rect, offer: &crate::update_offer::Offer) -> (String, FontId) {
    fitted(p, offer.label, 14.0, weight::SEMIBOLD, pill.width() - UPDATE_LEAD - 18.0, 9.0)
}

#[cfg(test)]
pub fn update_words_cut(p: &Painter, pill: Rect, offer: &crate::update_offer::Offer) -> bool {
    update_words(p, pill, offer).0 != offer.label
}

/// The same, with what plays's picture at its start.
pub(super) fn draw_words_with_art(p: &Painter, rect: Rect, first: &str, second: &str, art: TextureId, from_left: bool) {
    let (big, small) = (look::font(13.0, weight::BOLD), look::font(11.5, weight::MEDIUM));
    let room = rect.width() - 66.0;
    let (first, second) = (fit(p, first, &big, room), fit(p, second, &small, room));
    let wide = |s: &str, f: &FontId| p.layout_no_wrap(s.to_string(), f.clone(), Color32::WHITE).size().x;
    let width = wide(&first, &big).max(wide(&second, &small)) + 66.0;
    let left = if from_left { rect.left() } else { rect.center().x - width / 2.0 };
    let pill = Rect::from_min_size(pos2(left, rect.bottom() - 46.0), vec2(width, 46.0));
    p.tile_filled(pill, look::radius(12.0), look::panel());
    let picture = Rect::from_min_size(pill.min + vec2(6.0, 6.0), Vec2::splat(34.0));
    keep_colour(p, picture);
    p.add(RectShape::filled(picture, look::radius(6.0), Color32::WHITE).with_texture(art, cover_uv(picture.size())));
    p.text(pos2(pill.left() + 50.0, pill.top() + 15.0), Align2::LEFT_CENTER, first, big, look::label());
    p.text(pos2(pill.left() + 50.0, pill.top() + 31.0), Align2::LEFT_CENTER, second, small, look::muted());
}

/// [`draw_words`], with Orbiters' mark in front when `mark`: what is on the wheel does not otherwise say whose it is.
pub(super) fn draw_words_marked(p: &Painter, rect: Rect, first: &str, second: &str, mark: bool) {
    draw_words_marked_to(p, rect, first, second, mark, false);
}

/// The same, its pill against `rect`'s right edge when `right`, else in its middle.
pub(super) fn draw_words_marked_to(p: &Painter, rect: Rect, first: &str, second: &str, mark: bool, right: bool) {
    // Its second line as readable as its first nearly: at 11 it came out at 9 pixels on a 1080p screen.
    let big = look::font(14.0, weight::BOLD);
    let small = look::font(12.5, weight::MEDIUM);
    let room = rect.width() - 24.0;
    let first = fit(p, first, &big, room);
    let second = fit(p, second, &small, room);
    let width = p.layout_no_wrap(first.clone(), big.clone(), Color32::WHITE).size().x.max(p.layout_no_wrap(second.clone(), small.clone(), Color32::WHITE).size().x) + 24.0;
    let height = if second.is_empty() { 30.0 } else { rect.height() - 8.0 };
    // The mark, and the beta's chip after it (Enzo, 2026-11-15).
    let chip = if mark { beta_chip_width(p, BETA_SIZE) + 6.0 } else { 0.0 };
    let lead = if mark { 22.0 + chip } else { 0.0 };
    let size = vec2(width + lead, height);
    let pill = if right { Rect::from_center_size(pos2(rect.right() - size.x / 2.0, rect.center().y), size) } else { Rect::from_center_size(rect.center(), size) };
    p.tile_filled(pill, look::radius(look::RADIUS + 2.0), look::panel());
    let shift = vec2(lead / 2.0, 0.0);
    if mark {
        widgets::icon(p, pill.left_center() + vec2(16.0, 0.0), icons::N4N0_MARK, if second.is_empty() { 15.0 } else { 16.0 }, look::label());
        beta_chip(p, pill.left_center() + vec2(30.0, 0.0), BETA_SIZE);
    }
    if second.is_empty() {
        p.text(pill.center() + shift, Align2::CENTER_CENTER, first, big, look::label());
        return;
    }
    p.text(pill.center() + shift - vec2(0.0, 9.0), Align2::CENTER_CENTER, first, big, look::label());
    p.text(pill.center() + shift + vec2(0.0, 9.0), Align2::CENTER_CENTER, second, small, look::muted());
}

/// The part of a 16:9 thumbnail that fills a box of this shape without stretching it.
pub(super) fn cover_uv(size: Vec2) -> Rect {
    cover_uv_of(size, 16.0 / 9.0)
}

/// The part of a picture of this shape that fills a box of this size.
pub(super) fn cover_uv_of(size: Vec2, picture_aspect: f32) -> Rect {
    let box_aspect = size.x / size.y.max(1.0);
    if box_aspect > picture_aspect {
        let v = picture_aspect / box_aspect;
        Rect::from_min_max(pos2(0.0, (1.0 - v) / 2.0), pos2(1.0, (1.0 + v) / 2.0))
    } else {
        let u = box_aspect / picture_aspect;
        Rect::from_min_max(pos2((1.0 - u) / 2.0, 0.0), pos2((1.0 + u) / 2.0, 1.0))
    }
}

/// A cell's shape as one byte a pixel (0 to 255), for a picture of `px` pixels at `pixels_per_unit`, the cell's bounds at its corner: worked out once per size and multiplied
/// into each picture, so that painting costs what it cost.
pub fn cell_mask(ring: Ring, px: [u32; 2], pixels_per_unit: f32) -> Vec<u8> {
    let min = ring.bounds().min.to_vec2();
    let soft = 1.0 / pixels_per_unit;
    let mut out = Vec::with_capacity(px[0] as usize * px[1] as usize);
    for y in 0..px[1] {
        for x in 0..px[0] {
            let p = vec2(x as f32 + 0.5, y as f32 + 0.5) * soft + min;
            out.push((ring.coverage(p, soft) * 255.0 + 0.5) as u8);
        }
    }
    out
}

/// How much of the pixel at `x`, `y` (in a page's pixels, `zoom` a unit) lies inside the sheet it is on: the sheet's back reaches a little under the page's foot, and its
/// corners are [`look::sheet_radius`]. Only its foot's corners reach the page.
pub(in crate::overlay::orbit) fn on_the_sheet(x: f32, y: f32, zoom: f32) -> f32 {
    let foot = 576.0 + (Zone::SheetBack.units().max.y - Zone::Takeover.units().max.y) / PAGE_TO_SHEET;
    let (u, v) = (x / zoom, y / zoom);
    // The retro look's corners are cut straight across, as it draws the sheet's ground ([`crate::overlay::orbit::retro::SHEET_CUT`]).
    if look::retro() {
        let cut = crate::overlay::orbit::retro::SHEET_CUT / PAGE_TO_SHEET;
        let along = u.min(1024.0 - u) + (foot - v);
        return (((along - cut) / std::f32::consts::SQRT_2) * zoom - 0.25).clamp(0.0, 1.0).min(if v <= foot { 1.0 } else { 0.0 });
    }
    let radius = look::sheet_radius() / PAGE_TO_SHEET;
    let cx = u.clamp(radius, 1024.0 - radius);
    let cy = v.min(foot - radius);
    if v <= foot - radius || (cx - u).abs() < f32::EPSILON {
        return if v <= foot { 1.0 } else { 0.0 };
    }
    let off = ((u - cx).powi(2) + (v - cy).powi(2)).sqrt();
    // A quarter of a pixel inside the arc, as egui's own edge of the back lies.
    ((radius - off) * zoom - 0.25).clamp(0.0, 1.0)
}

/// A page's picture cut to its sheet's corners, in the part `within` of it, whatever drew the page (native, a world's, N4N0's own; either look): one silhouette for the
/// sheet and its page (Enzo's IMG6: a square page on a rounded frame).
pub fn cut_page_corners(rgba: &mut [u8], size: [u32; 2], within: [u32; 4]) {
    let [w, h] = size;
    let zoom = w as f32 / 1024.0;
    let reach = ((look::sheet_radius().max(crate::overlay::orbit::retro::SHEET_CUT) / PAGE_TO_SHEET) * zoom).ceil() as u32 + 1;
    let x0 = within[0];
    let x1 = within[2].min(w);
    let left_end = x1.min(reach);
    let right_start = x0.max(w.saturating_sub(reach)).max(left_end);
    for y in within[1].max(h.saturating_sub(reach))..within[3].min(h) {
        let mut cut_px = |x: u32| {
            let m = on_the_sheet(x as f32 + 0.5, y as f32 + 0.5, zoom);
            if m >= 1.0 {
                return;
            }
            let i = (y * w + x) as usize * 4;
            for v in &mut rgba[i..i + 4] {
                *v = (*v as f32 * m).round() as u8;
            }
        };
        for x in x0..left_end {
            cut_px(x);
        }
        for x in right_start..x1 {
            cut_px(x);
        }
    }
}

/// `mask` multiplied into the part `within` (x0, y0, x1, y1) of premultiplied `rgba`.
pub fn apply_mask(rgba: &mut [u8], mask: &[u8], size: [u32; 2], within: [u32; 4]) {
    let [w, h] = size;
    for y in within[1]..within[3].min(h) {
        for x in within[0]..within[2].min(w) {
            let i = (y * w + x) as usize;
            let m = mask[i] as u32;
            if m == 255 {
                continue;
            }
            for v in &mut rgba[i * 4..i * 4 + 4] {
                *v = (*v as u32 * m / 255) as u8;
            }
        }
    }
}

/// Under N4N0's conversation, over its composer (batch 1202, from the old Ask page's button): how it listens, and what a press does
/// when it is not plain, or the word that wakes it. Each case is one sentence of the catalog (second Mac pass, 2026-12-21): pieces
/// joined here left Japanese with a lone 「ボタンで」 ("by the button") over the talk button, its verb in another widget.
pub(in crate::overlay::orbit) fn talk_hint(facts: &Facts) -> String {
    match facts.talk {
        TalkNow::SignIn if facts.talk_signing_in => return tr("Finish in your browser, on your computer").to_string(),
        TalkNow::SignIn => return tr("Press: your browser opens on your computer").to_string(),
        TalkNow::AssistantOff => return tr("Nothing listens, nothing is sent").to_string(),
        TalkNow::Off(_) => return facts.wake_word.as_ref().map(|word| tr!("You can also say \u{201c}{word}\u{201d}", word = word)).unwrap_or_default(),
        _ => {}
    }
    // The two ways to talk, each said whole: who starts, and who stops (batch 1235: "the auto listening and press to talk feature is
    // very confusing").
    match (facts.talk_auto, facts.wake_word.as_deref()) {
        (true, _) => tr("Hands-free: just talk, N4N0 hears when you start and stop").to_string(),
        (false, Some(word)) => tr!("By the button: press, talk, press again. Or say \u{201c}{word}\u{201d}", word = word),
        (false, None) => tr("By the button: press, talk, press again").to_string(),
    }
}
