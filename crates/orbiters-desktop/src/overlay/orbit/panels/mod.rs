//! What each part holds, in its own units (around the wheel a hundredth of its radius, around the Quick Menu its unit: a pixel of a 1280 x 720 window either way), so that the
//! desktop's windows and the headset's overlays draw and hit the same things. [`items`] says where everything is and [`paint`] draws it: nothing else decides a place, so what
//! the pointer hits is what is drawn.
//!
//! **Orbiters' own look** ([`look`], Enzo: "the UI shouldn't look exactly the same as the VRChat UI, that could even be a problem [...] it should just not look too much out of place [...]
//! Ideally it would fit the Orbiters design system and look a bit more modern than the VRChat default UI"): its filled surfaces with no outlines, its radii and line icons, its mint for
//! what is pointed at, chosen or under way, its mark where it speaks for itself. What it takes from VRChat is scale, placement, density and a cool dark temperature, so that it sits
//! well beside it without being taken for a part of it.
//!
//! **For someone who has never heard of any of this:** each thing says what it does in its own words, and [`caption`] says in a sentence what is pointed at, near it. What
//! cannot work here is not offered ([`Facts`]' `can_*`): no dead pages.

use orbiters_core::locks::*;
use super::zones::{self, Ring, Zone};
use look::Tiles as _;
use egui::epaint::{Mesh, RectShape, Vertex, WHITE_UV};
use egui::{pos2, vec2, Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, TextureId, Vec2};
use orbiters_i18n::{mark, tr, tr_ctx};
use orbiters_n4n0_core::menu::{PhotoMode, Target};
use orbiters_ui::theme::{self, weight};
use orbiters_ui::{icons, widgets};
use orbiters_core::settings::{MenuLook, OrbitLayout, OrbitSettings, VrMotion};
use std::path::PathBuf;

pub mod before_draw;
pub mod all_tools;
mod widget_draw;
pub(super) use widget_draw::PAST;
mod booster_sheet;
pub mod share_sheet;
pub mod share_here;
pub mod camera_cluster;
pub mod framing_picker;
pub mod links_picker;
pub mod history_sheet;
pub mod states_sheet;
pub mod quit_expand;
pub mod avatar_gun_sheet;
pub mod footprint_sheet;
pub mod problem_sheet;
pub mod status_sheet;
pub mod free_space_sheet;
pub use free_space_sheet::{FreeSpaceBtn, FreeSpaceFacts, FreeSpaceTab};
pub mod social_sheet;
pub use social_sheet::{SocialButton, SocialFacts, SocialKey, SocialList, SocialSel, SocialState};
pub use avatar_gun_sheet::GunFacts;
pub mod public_avatars_sheet;
pub use history_sheet::HistoryFacts;
pub use share_sheet::{ChooserRow, ChooserView, MakeAway, MakeView, ShareView};
pub use booster_sheet::{booster_level_at, BoosterFacts, BoosterPick};
use booster_sheet::{booster_caption, booster_items, draw_booster, draw_booster_cell};
mod settings_sheet;
pub mod closing_sheet;
pub use closing_sheet::ClosingFacts;
mod mic_sheet;
pub mod say;
pub use mic_sheet::{loops_back, picked as mic_picked, MicTile, MicUse};
use mic_sheet::{draw_mics, mic_items};
mod space_buttons;
mod space_sheet;
mod avatar_sheet;
mod ways_sheet;
mod where_sheet;
pub use space_sheet::{SpaceFacts, SpacePage, SpacePick};
mod tracking_sheet;
pub use tracking_sheet::{smoothing_at, Smoothed};
mod translate_sheet;
pub use translate_sheet::{memory_line, on_button, orbiters_notice_both, small_model_advice, status_words, target_after, target_name, watch as watch_translation, world_words, OnButton, OnTone, TranslateFacts, TranslatePick, TARGETS};
use translate_sheet::{draw_target, draw_translate, translate_caption, translate_items};
use tracking_sheet::{draw_smoothing_bar, draw_tracking, tracking_caption, tracking_items};
use settings_sheet::{draw_settings, draw_stepper_name, hue_color, language_name, settings_items, settings_caption, sound_name};
pub use settings_sheet::{hue_at, language_after};
#[cfg(test)]
use settings_sheet::hue_bar;


pub mod look;
mod types;
pub use types::*;
mod layout;
pub use layout::*;
mod caption;
pub use caption::*;
mod draw_item;
use draw_item::*;
mod camera_draw;
pub use camera_draw::*;
mod gallery_draw;
pub use gallery_draw::*;
mod words;
pub use words::*;

/// What the gallery's filter takes of its top row, from the buttons on: it is another kind of thing, set apart with a line and a word, in a track of its own.
/// Wide enough for the longest word (Russian, French) with the line clear of it and of the buttons.
const FILTER_ROOM: f32 = 280.0;

/// The filter's track.
fn filter_track() -> Rect {
    Rect::from_min_max(pos2(1024.0 - 24.0 - 164.0, 8.0), pos2(1024.0 - 24.0, GALLERY_TOP - 8.0))
}

/// The word before the filter's track, and its size.
fn filter_word() -> (&'static str, f32) {
    (tr_ctx("gallery filter", "Show"), 17.5)
}

/// Where the filter's word ends, and the line that sets it apart: before the word, however long it is in this language.
fn filter_marks(p: &Painter) -> (f32, f32) {
    let (word, size) = filter_word();
    let end = filter_track().left() - 10.0;
    // The retro look paints it in capitals.
    let wide = |s: &str| cached_galley(p, s, &look::font(size, weight::MEDIUM), look::muted()).size().x;
    (end, end - if look::retro() { wide(&word.to_uppercase()) } else { wide(word) } - 12.0)
}

/// A picture, rounded: it is a picture for the retro look as well.
fn squircle_picture(p: &Painter, rect: Rect, radii: [f32; 4], id: TextureId, uv: Rect, tint: Color32) {
    keep_colour(p, rect);
    orbiters_ui::paint::squircle_texture(p, rect, look::picture_radii(radii), id, uv, tint);
}

/// Same as [`squircle_picture`] reusing already-computed squircle outline `points` (avoids recomputing
/// the squircle curve twice per gallery tile).
pub(super) fn squircle_picture_points(p: &Painter, rect: Rect, points: &[Pos2], radii: [f32; 4], id: TextureId, uv: Rect, tint: Color32) {
    if look::retro() || points.len() < 3 {
        squircle_picture(p, rect, radii, id, uv, tint);
        return;
    }
    keep_colour(p, rect);
    let mut mesh = Mesh::with_texture(id);
    let w = rect.width().max(1e-6);
    let h = rect.height().max(1e-6);
    let uv_w = uv.width();
    let uv_h = uv.height();
    let uv_at = |pt: Pos2| pos2(uv.min.x + ((pt.x - rect.min.x) / w) * uv_w, uv.min.y + ((pt.y - rect.min.y) / h) * uv_h);
    let c = rect.center();
    mesh.vertices.reserve(points.len() + 1);
    mesh.indices.reserve(points.len() * 3);
    mesh.vertices.push(Vertex { pos: c, uv: uv_at(c), color: tint });
    for &pt in points {
        mesh.vertices.push(Vertex { pos: pt, uv: uv_at(pt), color: tint });
    }
    let n = points.len() as u32;
    for i in 0..n {
        mesh.indices.push(0);
        mesh.indices.push(1 + i);
        mesh.indices.push(1 + (i + 1) % n);
    }
    p.add(Shape::mesh(mesh));
}

thread_local! {
    /// What was painted as pictures since the last part was taken, in the points it was painted in.
    static PICTURES: std::cell::RefCell<Vec<Rect>> = const { std::cell::RefCell::new(Vec::new()) };
    /// What keeps its colours in any look: the colours to choose from, which would not be otherwise.
    static COLOURS: std::cell::RefCell<Vec<Rect>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Says that a picture lies here, as far as `p` shows it.
pub fn keep_colour(p: &Painter, rect: Rect) {
    let rect = rect.intersect(p.clip_rect());
    if rect.is_positive() {
        // A canvas whose frames are not taken (N4N0's own menu, say) must not fill this up.
        PICTURES.with(|l| {
            let mut list = l.borrow_mut();
            if list.len() < 256 {
                list.push(rect);
            }
        });
    }
}

/// A frame that changed nothing is not finished: what it said about its pictures must not reach the next part's.
pub fn forget_pictures() {
    PICTURES.with(|l| l.borrow_mut().clear());
    COLOURS.with(|l| l.borrow_mut().clear());
}

/// What the frame just painted keeps of its colours, where its look would change them: none in a look that changes none.
pub fn kept_colours() -> Vec<Rect> {
    let Some((_, pictures)) = captured_finish_style() else { return Vec::new() };
    let mut out = if pictures { PICTURES.with(|l| l.borrow().clone()) } else { Vec::new() };
    COLOURS.with(|l| out.extend_from_slice(&l.borrow()));
    out
}

/// How luminance maps to the retro look's one colour: from nearly black through the colour to nearly white, as a phosphor does.
pub fn retro_ramp(color: [u8; 3]) -> Vec<[u8; 3]> {
    let mix = |a: f32, b: f32, t: f32| (a + (b - a) * t).round().clamp(0.0, 255.0) as u8;
    (0..256)
        .map(|i| {
            let l = i as f32 / 255.0;
            let mut out = [0u8; 3];
            for (c, slot) in out.iter_mut().enumerate() {
                let (dark, full, light) = (color[c] as f32 * 0.06, color[c] as f32, color[c] as f32 + (255.0 - color[c] as f32) * 0.72);
                // A curve at the dark end: the ground of a page stays nearly black, as on a phosphor screen.
                *slot = if l < 0.55 { mix(dark, full, (l / 0.55).powf(1.7)) } else { mix(full, light, (l - 0.55) / 0.45) };
            }
            out
        })
        .collect()
}

/// `pixels` (premultiplied RGBA) in `ramp`, in the region `changed` of a picture `width` across; their transparency stays.
pub fn in_ramp(pixels: &mut [u8], width: u32, changed: [u32; 4], ramp: &[[u8; 3]]) {
    for y in changed[1]..changed[3] {
        let (a, b) = (((y * width + changed[0]) * 4) as usize, ((y * width + changed[2]) * 4) as usize);
        let Some(row) = pixels.get_mut(a..b) else { return };
        for pixel in row.chunks_exact_mut(4) {
            let alpha = pixel[3] as u32;
            if alpha == 0 {
                continue;
            }
            let luma = (54 * pixel[0] as u32 + 183 * pixel[1] as u32 + 19 * pixel[2] as u32) >> 8;
            if alpha == 255 {
                let shade = ramp[luma.min(255) as usize];
                pixel[0] = shade[0];
                pixel[1] = shade[1];
                pixel[2] = shade[2];
            } else {
                let shade = ramp[(luma * 255 / alpha).min(255) as usize];
                for c in 0..3 {
                    pixel[c] = (shade[c] as u32 * alpha / 255) as u8;
                }
            }
        }
    }
}

/// Consumes the frame's preserved-colour rectangles and returns `(ramp, keep_rects)` for the GPU post-pass
/// when Retro look is active (`None` in Modern look, still draining the thread-local lists).
#[cfg(windows)]
pub(super) fn take_finish_for_gpu() -> Option<(std::sync::Arc<Vec<[u8; 3]>>, Vec<Rect>)> {
    let pictures = PICTURES.with(|l| std::mem::take(&mut *l.borrow_mut()));
    let colours = COLOURS.with(|l| std::mem::take(&mut *l.borrow_mut()));
    let (ramp, keep_pics) = captured_finish_style()?;
    let mut rects = if keep_pics { pictures } else { Vec::new() };
    rects.extend(colours);
    Some((ramp, rects))
}

/// Whether the current render style applies a retro finish pass after painting.
pub(super) fn style_has_finish() -> bool {
    captured_finish_style().is_some()
}

/// What the look chosen does to what was just painted: `out` holds it from `from`. With the retro look, in its one colour, but for its pictures if they keep theirs.
pub fn finish_picture(out: &mut [u8], from: &[u8], px: [u32; 2], zoom: f32, changed: [u32; 4]) {
    let pictures = PICTURES.with(|l| std::mem::take(&mut *l.borrow_mut()));
    let colours = COLOURS.with(|l| std::mem::take(&mut *l.borrow_mut()));
    let style = captured_finish_style();
    let Some((ramp, keep)) = style else { return };
    let changed = [changed[0], changed[1], changed[2].min(px[0]), changed[3].min(px[1])];
    #[cfg(test)]
    if FINISH_GATE.get().is_some() { FINISH_GATE.set(Some(Some(style_now(|s| s.try_lock().is_ok())))); }
    in_ramp(out, px[0], changed, &ramp);
    let keeping = if keep { pictures } else { Vec::new() };
    for rect in keeping.into_iter().chain(colours) {
        let (x0, x1) = (((rect.left() * zoom) as u32).max(changed[0]), ((rect.right() * zoom).ceil() as u32).min(changed[2]));
        for y in ((rect.top() * zoom) as u32).max(changed[1])..((rect.bottom() * zoom).ceil() as u32).min(changed[3]) {
            if x0 < x1 {
                let (a, b) = (((y * px[0] + x0) * 4) as usize, ((y * px[0] + x1) * 4) as usize);
                out[a..b].copy_from_slice(&from[a..b]);
            }
        }
    }
}

/// The retro look's ramp and whether pictures keep their colours: none with the modern look.
type Finish = std::sync::Mutex<Option<(std::sync::Arc<Vec<[u8; 3]>>, bool)>>;
/// The app's, one for the process as [`look::chosen`] is; in tests each test's thread has its own, for the same reason.
#[cfg(not(test))]
static STYLE: Finish = std::sync::Mutex::new(None);
#[cfg(not(test))]
fn style_now<T>(f: impl FnOnce(&Finish) -> T) -> T {
    f(&STYLE)
}
#[cfg(test)]
thread_local! {
    static STYLE: Finish = const { std::sync::Mutex::new(None) };
}
#[cfg(test)]
fn style_now<T>(f: impl FnOnce(&Finish) -> T) -> T {
    STYLE.with(f)
}

#[derive(Clone)]
struct RenderStyle { settings: OrbitSettings, finish: Option<(std::sync::Arc<Vec<[u8; 3]>>, bool)> }
thread_local! { static RENDER_STYLE: std::cell::RefCell<Option<RenderStyle>> = const { std::cell::RefCell::new(None) }; }
fn render_settings() -> Option<OrbitSettings> { RENDER_STYLE.with(|s| s.borrow().as_ref().map(|s| s.settings)) }
fn captured_finish_style() -> Option<(std::sync::Arc<Vec<[u8; 3]>>, bool)> {
    if let Some(style) = RENDER_STYLE.with(|s| s.borrow().clone()) { return style.finish; }
    style_now(|s| s.locked().clone())
}
/// A job's complete immutable look, scoped to its rendering thread. No shared guard spans pixel work.
pub(crate) fn with_render_style<T>(settings: OrbitSettings, draw: impl FnOnce() -> T) -> T {
    let finish = (settings.theme == MenuLook::Retro).then(|| (std::sync::Arc::new(retro_ramp(settings.retro_color)), settings.retro_pictures));
    let prior = RENDER_STYLE.with(|s| s.replace(Some(RenderStyle { settings, finish })));
    struct Restore(Option<RenderStyle>);
    impl Drop for Restore { fn drop(&mut self) { RENDER_STYLE.with(|s| { s.replace(self.0.take()); }); } }
    let _restore = Restore(prior);
    orbiters_ui::with_optimized(settings.rendering.is_optimized(), draw)
}

/// Takes what is chosen in Settings as how the parts look from now on.
pub fn set_style(o: &OrbitSettings) {
    let opt = o.rendering.is_optimized();
    #[cfg(not(test))]
    orbiters_ui::set_optimized(opt);
    super::ground::set_optimized(opt);
    super::ground::set_best(o.rendering.is_best());
    let retro = o.theme == MenuLook::Retro;
    look::choose(o.accent, retro, !o.retro_pictures);
    let finish = retro.then(|| (std::sync::Arc::new(retro_ramp(o.retro_color)), o.retro_pictures));
    style_now(|s| *s.locked() = finish);
}

/// How high a sheet's head is, above its page.
pub const SHEET_HEAD: f32 = 44.0;
/// How many of a sheet's units one of its page's is: the page is N4N0's 1024 across, the sheet 704.
pub const PAGE_TO_SHEET: f32 = 704.0 / 1024.0;
/// The corners of a capture's hole in the sheet's back, in its units: the page's own hole's ([`super::super::worlds::panel::HOLE_RADIUS`]), so that the two are one shape.
const HOLE_RADIUS: f32 = super::super::worlds::panel::HOLE_RADIUS * PAGE_TO_SHEET;

/// How wide a list's scroll bar takes the pointer: 2 degrees at arm's length in the headset.
const SCROLL_BAR_GRAB: f32 = 34.0;

/// How many of a world's earlier visits its row has, and how wide each is.
const EARLIER_SHOWN: usize = 3;
const EARLIER_WIDTH: f32 = 100.0;
const INVITE_WIDTH: f32 = 136.0;

/// Where the gallery starts on its page, under its three buttons.
pub const GALLERY_TOP: f32 = 62.0;

/// The nearest thing to show after tile `n`, or before. A capture shows here on a screen, as a picture does; in a headset it shows around the person, so it is stepped over.
pub fn picture_beside(facts: &Facts, n: usize, after: bool) -> Option<usize> {
    let desktop = facts.desktop;
    let is_picture = |r: &Recent| r.kind == RecentKind::Picture || (desktop && r.kind == RecentKind::Capture);
    if after {
        facts.recent.get(n + 1..)?.iter().position(is_picture).map(|i| n + 1 + i)
    } else {
        facts.recent.get(..n)?.iter().rposition(is_picture)
    }
}

/// The gallery as the app's own Photos & captures lays it out, in the layout chosen there: each capture's place from the gallery's top, and its height. All 16:9 as the thumbnails are, so
/// that nothing moves as pictures arrive.
fn gallery_rects(facts: &Facts) -> (&[Rect], f32) {
    (&facts.recent.0.rects, facts.recent.0.height)
}


/// Where YouTube's results start on their page, under the search they are of.
const RESULTS_TOP: f32 = 60.0;

/// YouTube's results' grid: columns, a tile's width and height, and where the first lies.
fn video_grid() -> (usize, f32, f32, f32) {
    // One result a row, the whole width: its picture, a wide title, its actions at the row's end (round 15's judges: similar titles squeezed beside large pictures;
    // mockup-astra-1, mockup-sol-2).
    (1, 1024.0 - 48.0, RESULT_HIGH, RESULTS_TOP + 4.0)
}

/// A result's actions (YouTube's results and History): one toolbar at the row's end, in order of weight (batch 1214, Enzo: not three
/// buttons piled up). Copy link, the row's own action, is the filled pill at the end, wide enough for "Copier le lien"; before it, round,
/// Play on hand player (the accent's ring) and Drop in world (quiet), each named over it when pointed at.
pub(crate) const COPY_W: f32 = 148.0;
pub(crate) const ACTION_TALL: f32 = 44.0;
pub(crate) const ACTION_GAP: f32 = 10.0;
/// The toolbar's whole width, kept whatever it holds: titles end at the same place on every row.
pub(crate) const RESULT_ACTION_W: f32 = COPY_W + 2.0 * (ACTION_TALL + ACTION_GAP);

/// A row's toolbar, from its end: Copy link, then Play on hand player and Drop in world when they are offered.
pub(crate) fn toolbar(row: Rect, play: bool, drop: bool) -> [Option<Rect>; 3] {
    let top = row.center().y - ACTION_TALL / 2.0;
    let copy = r(row.right() - COPY_W, top, COPY_W, ACTION_TALL);
    let mut x = copy.left();
    let mut next = |on: bool| {
        on.then(|| {
            x -= ACTION_GAP + ACTION_TALL;
            r(x, top, ACTION_TALL, ACTION_TALL)
        })
    };
    let play = next(play);
    let drop = next(drop);
    [Some(copy), play, drop]
}

/// A round action of a row's toolbar: `glyph` in the accent with the accent's ring (`ring`: the row's second action), or quiet; greyed
/// when it `can` not; pointed at, its `name` over it, as a label of its own.
pub(crate) fn draw_round_action(clip: &Painter, rect: Rect, glyph: &str, ring: bool, can: bool, hovered: bool, pressed: bool, name: &str) {
    let c = rect.center();
    let radius = rect.width() / 2.0;
    let fill = if !can {
        look::tile()
    } else if pressed {
        look::tile_down()
    } else if hovered && ring {
        theme::alpha(look::accent(), 0.22)
    } else if hovered {
        look::tile_hover()
    } else {
        look::tile()
    };
    clip.circle_filled(c, radius, fill);
    let edge = if !can {
        Stroke::new(1.0, Color32::from_white_alpha(20))
    } else if ring {
        Stroke::new(1.5, theme::alpha(look::accent(), if hovered { 1.0 } else { 0.7 }))
    } else {
        Stroke::new(1.0, Color32::from_white_alpha(if hovered { 90 } else { 46 }))
    };
    clip.circle_stroke(c, radius - 0.75, edge);
    let ink = if !can { theme::alpha(look::label(), 0.35) } else if ring { look::bright(look::accent()) } else { look::label() };
    widgets::icon(clip, c, glyph, 21.0, ink);
    if hovered {
        // Its name over it, on a dark label of its own, kept inside the sheet.
        let font = look::font(14.0, weight::SEMIBOLD);
        let wide = clip.layout_no_wrap(name.to_string(), font.clone(), Color32::WHITE).size().x;
        let w = wide + 20.0;
        let x = (c.x - w / 2.0).clamp(12.0, 1012.0 - w);
        let tag = Rect::from_min_size(pos2(x, rect.top() - 34.0), vec2(w, 28.0));
        clip.tile_filled(tag, look::radius(8.0), Color32::from_black_alpha(225));
        clip.text(tag.center(), Align2::CENTER_CENTER, name, font, look::label());
    }
}

/// A result's height, and its picture's width beside its words.
const RESULT_HIGH: f32 = 116.0;
const RESULT_PICTURE: f32 = 184.0;

/// Which of YouTube's results show, scrolled this far: what fetches their pictures, and the next ones.
pub fn videos_shown(scroll: f32) -> std::ops::Range<usize> {
    let (columns, _, height, top) = video_grid();
    let row = (((scroll - top) / (height + 12.0)).floor().max(0.0)) as usize;
    // As many rows as the sheet shows at this height, and the next.
    let rows = (576.0 / (height + 12.0)).ceil() as usize + 1;
    (row * columns)..((row + rows) * columns)
}

/// Where the conversation is on the talking sheet, and how wide.
// N4N0's conversation in Social's right pane (batch 1202), above its composer.
const TALK_LEFT: f32 = 344.0;
const TALK_TOP: f32 = 74.0;
const TALK_WIDTH: f32 = 1012.0 - TALK_LEFT - 26.0;
/// Where it ends: the composer's bar is under it.
pub(super) const TALK_FOOT: f32 = 498.0;
/// The "doing" line above where Ask N4N0's page ends (REQUEST20 6).
const TALK_DOING_HEIGHT: f32 = 40.0;
/// A row of the action log.
const TALK_LOG_ROW: f32 = 64.0;

/// The most room the words of a question have on Ask N4N0's page, its head (48) and its foot with Yes and No (72) aside.
const TALK_QUESTION_ROOM: f32 = TALK_FOOT - 4.0 - TALK_TOP - 48.0 - 72.0;
/// The fonts a question is written in, and a line's height in each: the first it fits in.
const TALK_QUESTION_FONTS: [(f32, f32); 3] = [(17.0, 23.0), (14.0, 19.0), (12.0, 16.5)];

/// How wide `c` is at most, against the font's size (there is no painter to measure with, and it must not be wider).
fn at_most_wide(c: char) -> f32 {
    match c {
        ' ' => 0.5,
        'i' | 'j' | 'l' | 't' | 'f' | 'r' | 'I' | '.' | ',' | ':' | ';' | '\'' | '"' | '!' | '|' | '(' | ')' | '[' | ']' | '-' | '/' => 0.55,
        'm' | 'w' | 'M' | 'W' | '@' | '%' => 1.0,
        '!'..='~' => if c.is_ascii_uppercase() { 0.85 } else { 0.66 },
        '\u{A0}'..='\u{52F}' => if c.is_lowercase() { 0.85 } else { 1.05 },
        // CJK, kana, hangul and full-width forms are a square.
        '\u{1100}'..='\u{11FF}' | '\u{2E80}'..='\u{9FFF}' | '\u{AC00}'..='\u{D7AF}' | '\u{F900}'..='\u{FAFF}' | '\u{FF00}'..='\u{FFEF}' => 1.05,
        '\u{2010}'..='\u{2027}' => 1.05,
        // Anything else may be as wide as several.
        _ => 3.0,
    }
}

/// The lines `text` takes at most in `width` at font `size`, broken between words.
fn lines_at_most(text: &str, width: f32, size: f32) -> f32 {
    let mut lines = 0.0;
    for paragraph in text.split('\n') {
        let (mut at, mut rows) = (0.0f32, 1.0f32);
        for word in paragraph.split_inclusive(' ') {
            let w: f32 = word.chars().map(at_most_wide).sum::<f32>() * size;
            if at > 0.0 && at + w > width {
                rows += 1.0;
                at = 0.0;
            }
            if w > width {
                // Broken where it does not fit: a little over.
                rows += (w / width * 1.1).ceil();
                at = width;
            } else {
                at += w;
            }
        }
        lines += rows;
    }
    lines
}

/// The font a question is written in whole on Ask N4N0's page and the height its words take; `None` when it does not fit.
fn talk_question_font(question: &str) -> Option<(f32, f32)> {
    talk_question_font_in(question, TALK_QUESTION_ROOM)
}

fn talk_question_font_in(question: &str, room: f32) -> Option<(f32, f32)> {
    TALK_QUESTION_FONTS.into_iter().find_map(|(size, line)| {
        let height = lines_at_most(question, TALK_WIDTH - 36.0, size) * line;
        (height <= room).then_some((size, height))
    })
}

/// The room a question's words have over the page's keys: its card has no head there.
const TALK_QUESTION_ROOM_OVER_KEYS: f32 = 64.0;

/// Whether `question` is read whole over the page's keys. One that is not takes their place until it is answered: what does not
/// show whole is not answered ([`talk_question_fits`]).
pub fn talk_question_fits_over_keys(question: &str) -> bool {
    talk_question_font_in(question, TALK_QUESTION_ROOM_OVER_KEYS).is_some()
}

/// Where the foot of N4N0's conversation is: over the composer, or over the page's keys while they show (batch 1235: they lay on its
/// words).
pub(super) fn talk_foot(facts: &Facts) -> f32 {
    if facts.social.keys { social_sheet::OVER_KEYS } else { TALK_FOOT }
}

/// Whether Ask N4N0's page shows all of `question`: what it does not show whole is not answered there (verify4-r21 P6).
pub fn talk_question_fits(question: &str) -> bool {
    talk_question_font(question).is_some()
}

/// The question card at the foot of Ask N4N0's page: as tall as its question needs.
fn talk_question_card(facts: &Facts) -> Rect {
    if facts.social.keys {
        let words = facts.talk_question.as_deref().and_then(|q| talk_question_font_in(q, TALK_QUESTION_ROOM_OVER_KEYS)).map_or(TALK_QUESTION_ROOM_OVER_KEYS, |(_, h)| h);
        let height = 12.0 + words + 60.0;
        return Rect::from_min_size(pos2(TALK_LEFT, talk_foot(facts) - height), vec2(TALK_WIDTH, height));
    }
    let words = facts.talk_question.as_deref().map_or(23.0, |q| talk_question_font(q).map_or(TALK_QUESTION_ROOM, |(_, h)| h));
    let height = 48.0 + words + 72.0;
    Rect::from_min_size(pos2(TALK_LEFT, TALK_FOOT - 4.0 - height), vec2(TALK_WIDTH, height))
}

/// Retry at the foot of Ask N4N0's page: its failure has its line above.
const TALK_RETRY_WIDTH: f32 = 300.0;
const TALK_RETRY_HEIGHT: f32 = 48.0;

/// The last turn's failure, when its Retry shows: a question or what is being done comes first.
fn talk_retry(facts: &Facts) -> Option<&(u64, String, bool)> {
    facts.talk_retry.as_ref().filter(|_| facts.talk_question.is_none() && facts.talk_doing.is_none() && talk_silent_rect(facts).is_none())
}

fn talk_retry_rect(facts: &Facts) -> Rect {
    Rect::from_min_size(pos2(TALK_LEFT, talk_foot(facts) - TALK_RETRY_HEIGHT), vec2(TALK_RETRY_WIDTH, TALK_RETRY_HEIGHT))
}

/// "N4N0 hears nothing from …", with its way out, at the foot of the conversation (batch 1235); a question or what is being done
/// comes first.
const TALK_SILENT_HEIGHT: f32 = 60.0;

pub(super) fn talk_silent_rect(facts: &Facts) -> Option<Rect> {
    let silent = matches!(facts.talk, TalkNow::Silent | TalkNow::Unheard) && facts.talk_question.is_none() && facts.talk_doing.is_none();
    silent.then(|| Rect::from_min_size(pos2(TALK_LEFT, talk_foot(facts) - TALK_SILENT_HEIGHT), vec2(TALK_WIDTH, TALK_SILENT_HEIGHT)))
}

fn talk_silent_button(strip: Rect) -> Rect {
    Rect::from_min_size(pos2(strip.right() - 8.0 - 220.0, strip.center().y - 22.0), vec2(220.0, 44.0))
}

/// Where the conversation (or the log) ends: above the question, or the line of what is being done, over the composer.
pub(super) fn talk_bottom(facts: &Facts) -> f32 {
    let end = if facts.talk_question.is_some() {
        talk_question_card(facts).top() - 8.0
    } else if facts.talk_doing.is_some() {
        talk_foot(facts) - TALK_DOING_HEIGHT - 8.0
    } else if let Some(strip) = talk_silent_rect(facts) {
        strip.top() - 8.0
    } else if talk_retry(facts).is_some() {
        talk_retry_rect(facts).top() - 8.0
    } else if facts.social.selected.is_some() && !facts.social.keys {
        // The row of the line pressed (Copy, Report…) over the composer.
        TALK_FOOT - 50.0
    } else {
        talk_foot(facts)
    };
    end.max(TALK_TOP)
}

/// What a line's report came to (`pages::message_actions`), under it: its height there.
fn talk_ack_height(facts: &Facts, i: usize) -> f32 {
    if facts.social.answer_acks.get(i).is_some_and(|a| a.is_some()) { 16.0 } else { 0.0 }
}

/// What N4N0's conversation in Social lays of the old Ask page (batch 1202: Enzo, "Merge the old assistant chat page of the overlay with
/// the new assistant chat section in the socials page"): its question's Yes and No, Retry for a failed turn, and the buttons of the cards
/// under the answers where they show (the conversation scrolls with [`social_sheet::talk_offset`]; the log has none). Its large
/// microphone is the composer's, New conversation and Actions are in the conversation's head ([`social_sheet`]).
pub(super) fn talk_items(facts: &Facts) -> Vec<Item> {
    let mut out = Vec::new();
    // Its question, answered with a press as well as by voice.
    if facts.talk_question.is_some() && facts.talk_question_id.is_some() {
        let card = talk_question_card(facts);
        let y = card.bottom() - 44.0 - if facts.social.keys { 8.0 } else { 14.0 };
        out.push(Item { action: Action::AskAnswer(true), rect: r(card.right() - 16.0 - 170.0, y, 170.0, 44.0), look: Look::AskAnswer(true) });
        out.push(Item { action: Action::AskAnswer(false), rect: r(card.right() - 16.0 - 170.0 - 12.0 - 170.0, y, 170.0, 44.0), look: Look::AskAnswer(false) });
    }
    if let Some(strip) = talk_silent_rect(facts) {
        out.push(Item { action: Action::TalkMic, rect: talk_silent_button(strip), look: Look::TalkMic });
    }
    if let Some((_, _, can)) = talk_retry(facts) {
        let action = if *can { Action::RetryTurn } else { Action::Idle };
        out.push(Item { action, rect: talk_retry_rect(facts), look: Look::RetryTurn });
    }
    if !facts.talk_actions {
        let mut y = TALK_TOP - social_sheet::talk_offset(facts);
        // A line pressed is selected (Copy, Report… for an answer): its row, under its cards' buttons.
        let area = Rect::from_min_max(pos2(TALK_LEFT, TALK_TOP), pos2(TALK_LEFT + TALK_WIDTH, talk_bottom(facts)));
        let mut rows_y = y;
        for i in 0..facts.talk_lines.len() {
            let text = facts.talk_lines.get(i).map_or("", |(_, t)| t.as_str());
            let row = Rect::from_min_size(pos2(TALK_LEFT, rows_y), vec2(TALK_WIDTH, talk_line_height(text) - 10.0)).intersect(area);
            if row.height() >= 24.0 {
                out.push(Item { action: Action::SocialSelect(SocialSel::Answer(i)), rect: row, look: Look::SocialBubble(i) });
            }
            rows_y += talk_entry_height(facts, i);
        }
        for i in 0..facts.talk_lines.len() {
            for (j, cited) in talk_cards(facts, i).iter().enumerate() {
                let card = talk_card_rect(facts, i, j, y);
                let button = Rect::from_center_size(pos2(card.right() - 12.0 - TALK_CARD_BUTTON.x / 2.0, card.center().y), TALK_CARD_BUTTON);
                if talk_card_act(cited, facts).is_some() && button.top() >= TALK_TOP && button.bottom() <= talk_bottom(facts) {
                    out.push(Item { action: Action::TalkCard(i, j), rect: button, look: Look::TalkCard(i, j) });
                }
            }
            y += talk_entry_height(facts, i);
        }
    }
    out
}

/// How far N4N0's conversation scrolls: the conversation with its cards and what is being heard, or the log of what it did.
pub(super) fn n4n0_talk_max(facts: &Facts) -> f32 {
    if facts.talk_actions {
        (TALK_TOP + facts.talk_log.len() as f32 * (TALK_LOG_ROW + 8.0) + 8.0 - talk_bottom(facts)).max(0.0)
    } else {
        (TALK_TOP + (0..facts.talk_lines.len()).map(|i| talk_entry_height(facts, i)).sum::<f32>() + facts.talk_heard.as_deref().map_or(0.0, talk_line_height) + 8.0 - talk_bottom(facts)).max(0.0)
    }
}

/// A card under an answer on Ask N4N0's page (batch 1129 I): its height, the space above it, its button's size.
const TALK_CARD_H: f32 = 76.0;
const TALK_CARD_GAP: f32 = 8.0;
const TALK_CARD_BUTTON: Vec2 = Vec2 { x: 176.0, y: 52.0 };

/// What a card's button does in VR (where it makes sense here: Go there, Invite me, Profile, Wear), its icon, and whether it
/// can be pressed now; none for what is the window's alone (a folder, a picture's file, a project).
pub fn talk_card_act(cited: &orbiters_n4n0::cited::Cited, facts: &Facts) -> Option<(&'static str, &'static str, bool)> {
    use orbiters_n4n0::cited::Cited;
    Some(match cited {
        Cited::World { .. } => (tr("Go there"), icons::PLAY, facts.talk_worlds),
        Cited::Instance { .. } => (tr("Invite me"), icons::PAPER_PLANE_TILT, true),
        Cited::User { .. } => (tr("Profile"), icons::USER, facts.talk_account.is_some()),
        Cited::Avatar { .. } => (tr("Wear"), icons::PERSON, facts.talk_account.is_some()),
        _ => return None,
    })
}

/// The cards under line `i`, and its whole height with them.
fn talk_cards(facts: &Facts, i: usize) -> &[orbiters_n4n0::cited::Cited] {
    facts.talk_refs.get(i).map_or(&[], Vec::as_slice)
}

fn talk_entry_height(facts: &Facts, i: usize) -> f32 {
    let text = facts.talk_lines.get(i).map_or("", |(_, t)| t.as_str());
    talk_line_height(text) + talk_ack_height(facts, i) + talk_cards(facts, i).len() as f32 * (TALK_CARD_H + TALK_CARD_GAP)
}

/// The card `j` under line `i` that starts at `y` (its bubble's top).
fn talk_card_rect(facts: &Facts, i: usize, j: usize, y: f32) -> Rect {
    let text = facts.talk_lines.get(i).map_or("", |(_, t)| t.as_str());
    let top = y + talk_line_height(text) + talk_ack_height(facts, i) - 6.0 + j as f32 * (TALK_CARD_H + TALK_CARD_GAP);
    Rect::from_min_size(pos2(TALK_LEFT, top), vec2(TALK_WIDTH * 0.86, TALK_CARD_H))
}

/// A line's height: as good as can be told with no painter to measure it with, and a little over.
fn talk_line_height(text: &str) -> f32 {
    let per_line = ((TALK_WIDTH * 0.86 - 28.0) / 9.0).max(10.0);
    let lines = (text.chars().count() as f32 / per_line).ceil().max(1.0);
    lines * 24.0 + 26.0 + 10.0
}

/// The Instances sheet's rows.
/// What stays over the rows as they scroll: one line on what they offer, and over their columns what those are.
const VISIT_HEAD: f32 = 40.0;
/// A star's list (batch 1206): as wide as this, a row this high for each favorite list, a gap between them, its head over them.
const FAVORITE_W: f32 = 360.0;
const FAVORITE_ROW: f32 = 48.0;
const FAVORITE_GAP: f32 = 6.0;
const FAVORITE_HEAD: f32 = 44.0;
const FAVORITE_PAD: f32 = 12.0;

/// The list a star at `star` opened (batch 1206): the page under it dimmed and pressed to close it, then its card beside the star, under it or over
/// it where it fits, with the person's favorite lists (a full one dim, saying so) or, for a world in the favorites, the way out. Never a scroll: the rows
/// get lower when they are many, as VRChat gives at most a few lists.
pub fn favorite_items(facts: &Facts, star: Rect) -> Vec<Item> {
    let Some(visit) = facts.favorite_choosing.and_then(|i| facts.worlds_visited.get(i)) else { return Vec::new() };
    let rows = match visit.star {
        VisitStar::On(_) => 1,
        _ => facts.favorite_lists.len().max(1),
    };
    let room = 576.0 - VISIT_HEAD - 16.0 - FAVORITE_HEAD - FAVORITE_PAD * 2.0;
    let row = ((room + FAVORITE_GAP) / rows as f32 - FAVORITE_GAP).min(FAVORITE_ROW);
    let high = FAVORITE_HEAD + FAVORITE_PAD * 2.0 + rows as f32 * (row + FAVORITE_GAP) - FAVORITE_GAP;
    let left = (star.right() - FAVORITE_W).clamp(24.0, 1024.0 - 24.0 - FAVORITE_W);
    let below = star.bottom() + 8.0;
    let top = if below + high <= 576.0 - 8.0 { below } else { (star.top() - 8.0 - high).max(VISIT_HEAD + 8.0) };
    let card = r(left, top, FAVORITE_W, high);
    let mut out = vec![
        Item { action: Action::FavoriteAway, rect: r(0.0, VISIT_HEAD, 1024.0, 576.0 - VISIT_HEAD), look: Look::FavoriteVeil },
        Item { action: Action::Idle, rect: card, look: Look::FavoriteCard },
    ];
    let first = top + FAVORITE_PAD + FAVORITE_HEAD;
    let at = |n: usize| r(left + FAVORITE_PAD, first + n as f32 * (row + FAVORITE_GAP), FAVORITE_W - FAVORITE_PAD * 2.0, row);
    match visit.star {
        VisitStar::On(_) => out.push(Item { action: Action::FavoriteRemove, rect: at(0), look: Look::FavoriteRemove }),
        _ => out.extend((0..facts.favorite_lists.len()).map(|n| Item { action: Action::FavoriteList(n), rect: at(n), look: Look::FavoriteList(n) })),
    }
    out
}

/// A star's list's parts ([`favorite_items`]).
fn paint_favorite(p: &Painter, look: Look, rect: Rect, facts: &Facts, hovered: bool, pressed: bool) {
    let visit = facts.favorite_choosing.and_then(|i| facts.worlds_visited.get(i));
    match look {
        Look::FavoriteVeil => {
            p.rect_filled(rect, 0.0, Color32::from_black_alpha(110));
        }
        Look::FavoriteCard => {
            // On the page, of the page's own ground: no frame, a shadow under it.
            let radius = look::radius(18.0);
            p.tile_filled(rect.translate(vec2(0.0, 6.0)).expand(2.0), radius, Color32::from_black_alpha(70));
            p.tile_filled(rect, radius, look::opaque());
            let font = look::font(16.5, weight::SEMIBOLD);
            let title = match visit.map(|v| &v.star) {
                Some(VisitStar::On(list)) => tr!("In your favorites: {list}", list = list),
                _ => tr("Add to a favorite list").to_string(),
            };
            let at = pos2(rect.left() + FAVORITE_PAD + 30.0, rect.top() + FAVORITE_PAD + FAVORITE_HEAD / 2.0 - 2.0);
            widgets::icon_fill(p, pos2(rect.left() + FAVORITE_PAD + 11.0, at.y), icons::STAR, 20.0, theme::WARN);
            p.text(at, Align2::LEFT_CENTER, fit(p, &title, &font, rect.width() - FAVORITE_PAD * 2.0 - 30.0), font, look::label());
            if facts.favorite_lists.is_empty() && !matches!(visit.map(|v| &v.star), Some(VisitStar::On(_))) {
                let font = look::font(14.0, weight::MEDIUM);
                let words = tr(crate::controller::world_favorites::NO_GROUP);
                p.text(pos2(rect.left() + FAVORITE_PAD, rect.top() + FAVORITE_PAD + FAVORITE_HEAD + 24.0), Align2::LEFT_CENTER, fit(p, words, &font, rect.width() - FAVORITE_PAD * 2.0), font, look::muted());
            }
        }
        Look::FavoriteList(n) => {
            let Some(list) = facts.favorite_lists.get(n) else { return };
            let full = list.full();
            let radius = look::radius(rect.height() / 2.0);
            let fill = if full { theme::alpha(look::tile(), 0.55) } else if pressed { look::tile_down() } else if hovered { look::tile_hover() } else { look::tile() };
            p.tile_filled(rect, radius, fill);
            if hovered && !full {
                p.tile_stroke(rect, radius, Stroke::new(1.5, look::accent()), egui::StrokeKind::Inside);
            }
            let ink = if full { theme::alpha(look::muted(), 0.6) } else { look::label() };
            let count = if full { tr_ctx("favorite list", "Full").to_string() } else { format!("{} / {}", list.held, orbiters_core::vrchat_api::WORLD_GROUP_MOST) };
            let small = look::font(14.0, weight::MEDIUM);
            let count_w = measure(&count, &small);
            p.text(pos2(rect.right() - 18.0, rect.center().y), Align2::RIGHT_CENTER, &count, small, if full { ink } else { look::muted() });
            let font = look::font(16.0, weight::SEMIBOLD);
            p.text(pos2(rect.left() + 18.0, rect.center().y), Align2::LEFT_CENTER, fit(p, &list.name, &font, rect.width() - 54.0 - count_w), font, ink);
        }
        Look::FavoriteRemove => {
            let radius = look::radius(rect.height() / 2.0);
            p.tile_filled(rect, radius, if pressed { theme::alpha(theme::DANGER, 0.45) } else if hovered { theme::alpha(theme::DANGER, 0.30) } else { look::tile() });
            let font = look::font(16.0, weight::SEMIBOLD);
            let list = match visit.map(|v| &v.star) { Some(VisitStar::On(list)) => list.clone(), _ => String::new() };
            let words = tr!("Remove from {list}", list = list);
            widgets::icon(p, pos2(rect.left() + 24.0, rect.center().y), icons::X, 18.0, look::label());
            p.text(pos2(rect.left() + 44.0, rect.center().y), Align2::LEFT_CENTER, fit(p, &words, &font, rect.width() - 60.0), font, look::label());
        }
        _ => {}
    }
}
/// A world's star on the Instances sheet: as wide as it is tall, a laser's size.
const VISIT_STAR: f32 = 50.0;
/// Connect VRChat at the end of Previous instances' head.
const CONNECT_VRCHAT: Rect = Rect { min: Pos2 { x: 1024.0 - 24.0 - 236.0, y: 2.0 }, max: Pos2 { x: 1024.0 - 24.0, y: 38.0 } };
const VISIT_TOP: f32 = 44.0;
const VISIT_HEIGHT: f32 = 90.0;
const VISIT_GAP: f32 = 8.0;

/// Which rows of the Instances sheet show, scrolled this far, for what fetches their pictures.
pub fn visits_shown(scroll: f32) -> std::ops::Range<usize> {
    let first = ((scroll - VISIT_TOP) / (VISIT_HEIGHT + VISIT_GAP)).floor().max(0.0) as usize;
    first..first + (576.0 / (VISIT_HEIGHT + VISIT_GAP)).ceil() as usize + 1
}

/// Where a list comes to rest near `to`, its first row whole: a row's top, or its very end.
pub fn snap_scroll(sheet: Sheet, facts: &Facts, to: f32) -> f32 {
    let max = max_scroll(sheet, facts);
    // (every page's list's rule, Worlds' own too: [`crate::overlay::list_scroll::rest_on`])
    let nearest = |tops: &mut dyn Iterator<Item = f32>| crate::overlay::list_scroll::rest_on(to, max, tops);
    if to >= max - 1.0 {
        return max.max(0.0);
    }
    match sheet {
        Sheet::Pictures => nearest(&mut gallery_rects(facts).0.iter().map(|r| r.top())),
        Sheet::Instances => nearest(&mut (0..facts.worlds_visited.len()).map(|i| i as f32 * (VISIT_HEIGHT + VISIT_GAP))),
        Sheet::Results => {
            let (_, _, height, _) = video_grid();
            nearest(&mut (0..facts.videos.len()).map(|i| i as f32 * (height + 12.0)))
        }
        Sheet::VideoHistory => nearest(&mut history_sheet::row_tops(facts)),
        Sheet::AvatarGun => nearest(&mut avatar_gun_sheet::row_tops(&facts.avatar_gun).into_iter()),
        Sheet::PublicAvatars => nearest(&mut public_avatars_sheet::row_tops(&facts.public_avatars).into_iter()),
        Sheet::FreeSpace => nearest(&mut free_space_sheet::row_tops(facts).into_iter()),
        Sheet::All => nearest(&mut (0..64).map(|row| row as f32 * (all_tools::CELL.y + all_tools::GAP))),
        _ => to,
    }
}

/// How far a sheet's list scrolls.
pub fn max_scroll(sheet: Sheet, facts: &Facts) -> f32 {
    match sheet {
        // A picture shown large leaves where the list was alone.
        Sheet::Pictures if facts.opened.is_some() => 0.0,
        Sheet::Pictures => (GALLERY_TOP + gallery_rects(facts).1 + 12.0 - 576.0).max(0.0),
        Sheet::Instances => (VISIT_TOP + facts.worlds_visited.len() as f32 * (VISIT_HEIGHT + VISIT_GAP) + 4.0 - 576.0).max(0.0),
        Sheet::Results => {
            let (columns, _, height, top) = video_grid();
            (top + facts.videos.len().div_ceil(columns) as f32 * (height + 12.0) + 8.0 - 576.0).max(0.0)
        }
        Sheet::VideoHistory => history_sheet::max_scroll(facts),
        Sheet::AvatarGun => avatar_gun_sheet::max_scroll(&facts.avatar_gun),
        Sheet::PublicAvatars => public_avatars_sheet::max_scroll(&facts.public_avatars),
        Sheet::Social => social_sheet::scroll_span(facts).0,
        Sheet::FreeSpace => free_space_sheet::max_scroll(facts),
        Sheet::All => all_tools::max_scroll(facts),
        _ => 0.0,
    }
}

/// Whether a sheet's list scrolls by [`Facts::gallery_scroll`] (whether or not it is long enough to): what a trackpad stretches past its ends.
pub fn scrolls(sheet: Sheet) -> bool {
    matches!(sheet, Sheet::Pictures | Sheet::Instances | Sheet::Results | Sheet::VideoHistory | Sheet::AvatarGun | Sheet::PublicAvatars | Sheet::Social | Sheet::FreeSpace)
}

/// How long a sheet's list shows, in its page's units: what its give past an end is measured against (Apple's rubber band: the view's length).
pub fn list_length(sheet: Sheet, facts: &Facts) -> f32 {
    let top = match sheet {
        Sheet::Pictures => GALLERY_TOP,
        Sheet::Instances => VISIT_TOP,
        Sheet::Results => RESULTS_TOP,
        Sheet::VideoHistory => history_sheet::TOP,
        Sheet::AvatarGun => avatar_gun_sheet::TOP,
        Sheet::PublicAvatars => public_avatars_sheet::TOP,
        Sheet::Social => return social_sheet::scroll_span(facts).2.max(100.0),
        Sheet::FreeSpace => return (free_space_sheet::BODY_BOTTOM - free_space_sheet::BODY_TOP).max(100.0),
        _ => 0.0,
    };
    (576.0 - top).max(100.0)
}

/// The scroll bar of a sheet's list, when it has one: where its track starts, how long it is, how long its knob is.
pub fn scroll_bar(sheet: Sheet, facts: &Facts) -> Option<(f32, f32, f32)> {
    let max = max_scroll(sheet, facts);
    if sheet == Sheet::Social {
        let (_, top, track, _) = social_sheet::scroll_span(facts);
        return (max > 0.0).then(|| (top, track, (track * track / (track + max)).max(48.0)));
    }
    if sheet == Sheet::FreeSpace {
        let top = free_space_sheet::BODY_TOP;
        let track = free_space_sheet::BODY_BOTTOM - top;
        return (max > 0.0).then(|| (top, track, (track * track / (track + max)).max(48.0)));
    }
    (max > 0.0).then(|| {
        let top = match sheet {
            Sheet::Pictures => GALLERY_TOP,
            Sheet::Results => RESULTS_TOP,
            Sheet::VideoHistory => history_sheet::TOP,
            Sheet::AvatarGun => avatar_gun_sheet::TOP,
            Sheet::PublicAvatars => public_avatars_sheet::TOP,
            _ => 8.0,
        };
        let track = 576.0 - top - 8.0;
        (top, track, (track * track / (track + max)).max(48.0))
    })
}

/// Where the list goes with the scroll bar's knob held at `y`.
pub fn scroll_from_bar(sheet: Sheet, facts: &Facts, y: f32) -> f32 {
    scroll_bar(sheet, facts).map_or(0.0, |(top, track, knob)| ((y - top - knob / 2.0) / (track - knob).max(1.0)).clamp(0.0, 1.0) * max_scroll(sheet, facts))
}

/// The same of the page as it is now: an arranged All tools longer than its page is one list, all of it but what has a drag of its own and what plays' buttons.
pub fn may_drag(sheet: Sheet, look: &Look, facts: &Facts) -> bool {
    if sheet == Sheet::All {
        return max_scroll(sheet, facts) > 0.0 && !matches!(look, Look::Timeline | Look::Transport(_) | Look::PlayButton | Look::Blank | Look::ScrollBar);
    }
    scrolls_with_a_drag(sheet, look)
}

/// Whether a press on this is the start of a drag as much as a press: what lies in a list that scrolls. It only acts if let go without moving.
pub fn scrolls_with_a_drag(sheet: Sheet, look: &Look) -> bool {
    (sheet == Sheet::Social
        && matches!(
            look,
            Look::SocialRow(_)
                | Look::SocialWorld
                | Look::SocialPerson(_)
                | Look::SocialBubble(_)
                | Look::SocialHeatmapCollapse
                | Look::SocialHeatmapPeriod(_)
                | Look::SocialPlayTile(_)
                | Look::SocialPlayDismiss(_)
        ))
        || matches!(sheet, Sheet::Pictures | Sheet::Instances | Sheet::Results | Sheet::VideoHistory | Sheet::AvatarGun | Sheet::PublicAvatars | Sheet::FreeSpace)
        && matches!(look, Look::Capture(_) | Look::Visit(_) | Look::Chip { .. } | Look::VisitStar(_) | Look::Video(_) | Look::VideoDrop | Look::VideoCopy(_) | Look::VideoPlay(_) | Look::HistoryRow(_) | Look::HistoryCopy(_) | Look::HistoryDrop(_) | Look::HistoryPlay(_) | Look::AvatarGunTile(_) | Look::PublicAvatarTile(_) | Look::FreeSpaceRow(_) | Look::FreeSpaceCapturesToggle | Look::FreeSpaceAge(_) | Look::FreeSpaceCapture(_) | Look::FreeSpaceFolder(_))
}

/// Where what plays's timeline lies on its panel, tall enough for a laser to find.
fn timeline_rect(panel: Rect, volume: bool) -> Rect {
    let x = playing_words_left(panel);
    // Under a title of two lines, over the row of controls.
    Rect::from_min_max(pos2(x, panel.top() + 86.0), pos2(panel.right() - 14.0 - if volume { VOLUME_CLUSTER } else { 0.0 }, panel.top() + 120.0))
}

/// How far along what plays the pointer at `x` is, 0 to 1: `None` where there is no timeline to press.
pub fn timeline_fraction(facts: &Facts, x: f32) -> Option<f32> {
    let rect = sheet_items(Sheet::All, facts).into_iter().find(|i| matches!(i.look, Look::Timeline))?.rect;
    let bar = timeline_bar(rect);
    Some(((x - bar.left()) / bar.width().max(1.0)).clamp(0.0, 1.0))
}

/// The bar in a timeline's place: its time takes the end of it.
fn timeline_bar(rect: Rect) -> Rect {
    Rect::from_min_max(rect.min, pos2(rect.right() - 142.0, rect.bottom()))
}

/// A title as it should read, whatever a video's page separates its parts with.
pub fn clean_title(title: &str) -> String {
    title.split(['\\', '|']).map(str::trim).filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" \u{b7} ")
}

/// `seconds` as a clock's digits.
fn minutes(seconds: u32) -> String {
    // Hours as hours: eight of them read "480:12" (round 18's judges).
    if seconds >= 3600 {
        return format!("{}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60);
    }
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// What plays, on up to `rows` lines of `room`, cut only past them.
fn song_lines(p: &Painter, name: &str, font: FontId, room: f32, rows: usize) -> std::sync::Arc<egui::Galley> {
    let lay = |text: String| {
        let mut job = egui::text::LayoutJob::simple(text, font.clone(), look::label(), room);
        job.wrap.max_rows = rows;
        job.wrap.overflow_character = Some('\u{2026}');
        p.layout_job(job)
    };
    if p.layout(name.to_string(), font.clone(), look::label(), room).rows.len() <= rows {
        return lay(name.to_string());
    }
    // Too long: it ends at a word, with "…", not in the middle of one (round 15's pre-check read "PARTICIP...").
    words_that_fit(name, |text| p.layout(text.to_string(), font.clone(), look::label(), room).rows.len() <= rows).map_or_else(|| lay(name.to_string()), lay)
}

/// The most of `name`'s first words that, followed by "…", `fits`; none when not even its first word does.
fn words_that_fit(name: &str, fits: impl Fn(&str) -> bool) -> Option<String> {
    let words: Vec<&str> = name.split_whitespace().collect();
    (1..words.len()).rev().map(|n| format!("{}\u{2026}", words[..n].join(" "))).find(|text| fits(text))
}

/// A name on one line if it fits, else on two broken between words: the most of its first words that fit, then the rest. Never inside a word.
pub fn name_lines(name: &str, fits: impl Fn(&str) -> bool) -> (String, Option<String>) {
    if fits(name) {
        return (name.to_string(), None);
    }
    let words: Vec<&str> = name.split(' ').collect();
    for n in (1..words.len()).rev() {
        let first = words[..n].join(" ");
        if fits(&first) {
            return (first, Some(words[n..].join(" ")));
        }
    }
    (name.to_string(), None)
}

/// What plays split into where it comes from and what it is: who made it where it is known, else "Someone on Twitter: what he said" taken apart.
pub fn split_source(title: &str, by: &str) -> (Option<String>, String) {
    if !by.trim().is_empty() {
        return (Some(by.trim().to_string()), title.to_string());
    }
    if let Some(i) = title.find(": ") {
        let (from, rest) = (title[..i].trim(), title[i + 2..].trim());
        if from.contains(" on ") && from.chars().count() <= 48 && !rest.is_empty() {
            return (Some(from.to_string()), rest.trim_matches(['"', '\u{201c}', '\u{201d}']).to_string());
        }
    }
    (None, title.to_string())
}

/// What Call's caption says under its name, and the note a press on it shows, while calls are not open to this account
/// (short: a headset's head has less room).
pub const CALLS_SOON_WHY: &str = mark("Calls aren't open for your account yet.");

/// What an accessory of All tools does, in a few words for its tile: its caption says the whole of it.
fn tile_line(action: Action, facts: &Facts) -> Option<String> {
    let line = match action {
        Action::Talk if facts.n4n0 && facts.assistant_off => tr("Assistant off: nothing listens"),
        Action::Talk => tr("Your assistant, by voice"),
        Action::Page(Target::States) => tr("Your avatar's state and pose"),
        Action::Page(Target::Light) => tr("N4N0 as a light that follows you"),
        // On: lit, and it says how to turn it off (batch 1203: a friend could not tell it was on, nor how to stop it).
        Action::FastWalk if facts.fast_walk => tr("On: press to turn it off"),
        Action::FastWalk => tr("Walk faster than VRChat lets you."),
        Action::Page(Target::Tracking) if facts.mac_headset => tr("Around the wheel, the Quick Menu, or on your wrist"),
        Action::Page(Target::Tracking) => tr("Steadier tracking, your space"),
        Action::Page(Target::Call) if facts.calls_soon => tr(orbiters_n4n0_core::menu::CALLS_SOON),
        Action::Page(Target::Call) => tr("Talk with a friend, anywhere"),
        Action::Page(Target::WorldFeedback) => tr("Like, label, comment"),
        Action::Page(Target::Qr) => tr("Open a link shown in the world"),
        Action::Page(Target::Suggest) => tr("Tell the Orbiters team"),
        Action::Booster => tr("More frames, only what helps"),
        Action::AvatarGun => tr(avatar_gun_sheet::TILE_LINE),
        Action::PublicAvatars => tr(public_avatars_sheet::TILE_LINE),
        Action::Social => tr(social_sheet::TILE_LINE),
        Action::Translate => tr("Signs and chat in your language"),
        Action::Settings => tr("These menus' look and sound"),
        Action::QuitAll => return corner_tile_line(action, facts),
        _ => return None,
    };
    Some(line.to_string())
}

/// The name on Clean VRChat cache's and Quit everything's tiles: what the second press does while they wait for it, what runs while it
/// runs (a tile of one line has no room for a line under its name); any other tile's own name.
pub fn corner_tile_name(action: Action, label: &str, facts: &Facts) -> String {
    let c = &facts.corner;
    match action {
        Action::QuitAll if c.armed == Some(action) => tr_ctx("tile", "Press again").to_string(),
        Action::QuitAll if c.quit == crate::controller::quit_all::State::Starting => tr("Quitting VR…").to_string(),
        Action::QuitAll if c.quit == crate::controller::quit_all::State::ClosingVrchat => tr("Closing VRChat…").to_string(),
        Action::QuitAll if c.quit == crate::controller::quit_all::State::ClosingVirtualDesktop => tr("Closing Virtual Desktop…").to_string(),
        Action::QuitAll if c.quit == crate::controller::quit_all::State::ClosingSteamVr => tr("Closing SteamVR…").to_string(),
        _ => label.to_string(),
    }
}

/// The line under Clean VRChat cache and Quit everything: what a press does now, the second press said plainly.
pub fn corner_tile_line(action: Action, facts: &Facts) -> Option<String> {
    let c = &facts.corner;
    let armed = c.armed == Some(action);
    let line = match action {
        Action::QuitAll => match c.quit {
            crate::controller::quit_all::State::Starting => tr("Press to cancel").to_string(),
            crate::controller::quit_all::State::ClosingVrchat => tr("Closing VRChat…").to_string(),
            crate::controller::quit_all::State::ClosingVirtualDesktop => tr("Closing Virtual Desktop…").to_string(),
            crate::controller::quit_all::State::ClosingSteamVr => tr("Closing SteamVR…").to_string(),
            _ if armed => quit_expand::armed_line(facts),
            _ => c.quit_said.clone().unwrap_or_else(|| tr("Choose what to close").to_string()),
        },
        _ => return None,
    };
    Some(line)
}

/// Copy link and Drop link: as wide as the languages' words for them need at the least size that reads (French and Spanish ran out at 138).
const PLAYING_LINK_W: f32 = 150.0;
/// Where Now playing's row of controls lies, from its foot.
const PLAYING_ROW: f32 = 26.0;
/// Play and pause, with its word.
const PLAY_W: f32 = 118.0;
/// Where the volume's row lies in Now playing, from its top.
// On the timeline's row, at its end: the source has the line over the title to itself (round 17's judges read "Juan Bran…").
const VOLUME_ROW: f32 = 103.0;
/// How much of the timeline's row the volume takes, at its end.
const VOLUME_CLUSTER: f32 = 206.0;
/// Its buttons' size: the row ends over the title, which wraps to two lines under it.
const VOLUME_BUTTON: f32 = 36.0;
/// What lies between its minus and its plus.
const VOLUME_TRACK: f32 = 78.0;
const PLAYING_LINK_H: f32 = 42.0;

/// Where the volume's level lies between its minus and its plus: its thumb (8 across its middle) stays clear of both at 0 and at 100 (IMG1: on the minus).
fn volume_bar(panel: Rect) -> Rect {
    volume_bar_in(volume_grab(panel))
}

/// The level's own room inside where it is grabbed.
const VOLUME_INSET: f32 = 8.0 + 5.0;

/// Where the volume's level is grabbed: all between its minus and its plus, as tall as they are.
fn volume_grab(panel: Rect) -> Rect {
    let right = panel.right() - 16.0;
    let (minus_right, plus_left) = (right - VOLUME_BUTTON - VOLUME_TRACK, right - VOLUME_BUTTON);
    Rect::from_min_max(pos2(minus_right, panel.top() + VOLUME_ROW - VOLUME_BUTTON / 2.0), pos2(plus_left, panel.top() + VOLUME_ROW + VOLUME_BUTTON / 2.0))
}

fn volume_bar_in(grab: Rect) -> Rect {
    Rect::from_min_max(pos2(grab.left() + VOLUME_INSET, grab.center().y - 3.5), pos2(grab.right() - VOLUME_INSET, grab.center().y + 3.5))
}

/// The volume (0 to 100) where the pointer is at `x` along Now playing's level, as [`timeline_fraction`] is for what plays; none without a
/// level to set.
pub fn volume_at(facts: &Facts, x: f32) -> Option<u8> {
    let rect = sheet_items(Sheet::All, facts).into_iter().find(|i| i.action == Action::VolumeBar)?.rect;
    let bar = volume_bar_in(rect);
    Some((((x - bar.left()) / bar.width().max(1.0)).clamp(0.0, 1.0) * 100.0).round() as u8)
}

/// Where Now playing's words and controls start, after its picture: the picture as high as the panel where that leaves the row of controls its room (previous, play, next,
/// Drop link and Copy link, none over another), and smaller where the panel is narrower.
fn playing_words_left(panel: Rect) -> f32 {
    panel.left() + panel.height().min(panel.width() - PLAYING_CONTROLS - play_w(panel)).max(96.0)
}

/// Now playing's row of controls without play and pause.
const PLAYING_CONTROLS: f32 = 56.0 + 44.0 + 14.0 + PLAYING_LINK_W * 2.0 + 6.0 + 12.0;

/// Play and pause: with its word, or by its sign alone where the row has no room for that (somebody made its widget narrower).
fn play_w(panel: Rect) -> f32 {
    if panel.width() - PLAYING_CONTROLS - PLAY_W < 96.0 { 60.0 } else { PLAY_W }
}

fn now_playing_controls(panel: Rect, facts: &Facts) -> Vec<Item> {
    let mut out = Vec::new();
    let x = playing_words_left(panel);
    // One row under the timeline: previous, play, next, then Drop link and Copy link (round 15's judges, mockup-opus-1). Each large enough for a laser.
    let y = panel.bottom() - PLAYING_ROW;
    let play = play_w(panel);
    let at = |x: f32, side: f32| Rect::from_center_size(pos2(x + side / 2.0, y), Vec2::splat(side));
    if facts.music.is_some() {
        // Real buttons, 44 tall, play and pause saying which it is (round 16's judges found small circles).
        out.push(Item { action: Action::Previous, rect: at(x, 44.0), look: Look::Transport(icons::SKIP_BACK) });
        out.push(Item { action: Action::PlayPause, rect: Rect::from_center_size(pos2(x + 50.0 + play / 2.0, y), vec2(play, 44.0)), look: Look::PlayButton });
        out.push(Item { action: Action::Next, rect: at(x + 56.0 + play, 44.0), look: Look::Transport(icons::SKIP_FORWARD) });
    }
    if facts.music_times.is_some_and(|t| t.1 > 0) {
        out.push(Item { action: if facts.can_seek { Action::Timeline } else { Action::Idle }, rect: timeline_rect(panel, facts.volume.is_some() || facts.volume_unfound), look: Look::Timeline });
    }
    // In its corner, off what it says: its link once it is known, and what puts it in the world once it is copied.
    if facts.can_copy_playing {
        // In the row of what says what this is, over the title: the title has the panel's width to itself (round 10's judges found it cut by them).
        // On its row of controls, beside its play and pause: whose link it is cannot be mistaken (round 13's judges saw them under YouTube's tile).
        let copy = Rect::from_min_size(pos2(panel.right() - 12.0 - PLAYING_LINK_W, y - PLAYING_LINK_H / 2.0), vec2(PLAYING_LINK_W, PLAYING_LINK_H));
        out.push(Item { action: Action::PlayingLink(Target::CopyPlaying), rect: copy, look: Look::PlayingLink { copy: true } });
        // Drop link is hidden completely when the worn avatar does not have N4N0 installed.
        if facts.drop_why.visible() {
            out.push(Item { action: Action::PlayingLink(Target::DropPlaying), rect: copy.translate(vec2(-PLAYING_LINK_W - 6.0, 0.0)), look: Look::PlayingLink { copy: false } });
        }
    }
    if let Some((_, muted)) = facts.volume {
        // In its head's corner, where the link's buttons were.
        let right = panel.right() - 16.0;
        let top = |x: f32, side: f32| Rect::from_center_size(pos2(x + side / 2.0, panel.top() + VOLUME_ROW), Vec2::splat(side));
        let b = VOLUME_BUTTON;
        out.push(Item { action: Action::Volume(true), rect: top(right - b, b), look: Look::Transport(icons::PLUS) });
        out.push(Item { action: Action::Volume(false), rect: top(right - b - VOLUME_TRACK - b, b), look: Look::Transport(icons::MINUS) });
        out.push(Item { action: Action::Mute, rect: top(right - b - VOLUME_TRACK - b - 44.0, b), look: Look::Transport(if muted { icons::SPEAKER_X } else { icons::SPEAKER_HIGH }) });
        // Its level, grabbed and dragged as the timeline is (drawn with the card).
        out.push(Item { action: Action::VolumeBar, rect: volume_grab(panel), look: Look::Blank });
    }
    out
}

/// Each tool's colour on All tools, from the app's own palette, so that the eye finds a tool by its colour and its icon before reading (Enzo: "very gray and hard to parse"). Those
/// next to each other differ.
fn tool_tint(action: Action) -> Color32 {
    match action {
        // Their own green, whatever accent was chosen in Settings (batch 1213: Worlds in 3D and Fast walk turned the accent's colour, as if chosen).
        Action::Worlds | Action::Talk | Action::FastWalk => theme::OK,
        Action::Page(Target::Instances) | Action::Page(Target::Call) | Action::Page(Target::Tracking) => theme::BLUE,
        Action::Page(Target::YouTube) | Action::Page(Target::WorldFeedback) => theme::DANGER,
        Action::Page(Target::Music) => theme::VIOLET,
        Action::Pictures => theme::WARN,
        Action::Page(Target::Qr) => theme::INDIGO,
        Action::Page(Target::States) => theme::PURPLE,
        Action::Page(Target::Light) | Action::Page(Target::Suggest) => theme::WARN,
        Action::QuitAll => theme::DANGER,
        Action::Social => theme::INDIGO,
        // The accessories have colours of their own too (batch 1208: All tools' small tiles were grey beside its cards).
        Action::PublicAvatars => theme::PURPLE,
        Action::Translate => theme::CYAN,
        Action::Before(pick) => before_draw::tint(pick),
        Action::CameraVideo | Action::CameraFirstPerson => theme::REC,
        _ => theme::mark(),
    }
}

/// Where a large tile of All tools (at `rect`) holds what it holds, under its name.
fn hero_body_rect(rect: Rect) -> Rect {
    Rect::from_min_max(pos2(rect.left() + 14.0, rect.top() + 12.0 + 46.0 + 8.0), rect.max - vec2(14.0, 12.0))
}

/// YouTube's search at the foot of what its card holds, as large as a button is.
fn search_in(body: Rect) -> Rect {
    let foot = 30.0f32.min(body.height() * 0.4);
    Rect::from_min_max(pos2(body.left(), body.bottom() - foot), body.max)
}

/// YouTube's search on its card at `rect`.
#[cfg(test)]
fn hero_search(rect: Rect) -> Rect {
    search_in(hero_body_rect(rect))
}

/// A Japanese line's phrases: each ends with the hiragana that closes it, so none is broken inside a word.
fn phrases(text: &str) -> Vec<&str> {
    let hiragana = |c: char| ('\u{3041}'..='\u{309f}').contains(&c);
    let (mut out, mut from, mut last) = (Vec::new(), 0, None);
    for (i, c) in text.char_indices() {
        if last.is_some_and(hiragana) && !hiragana(c) && !"\u{3001}\u{3002}\u{30fc}".contains(c) {
            out.push(&text[from..i]);
            from = i;
        }
        last = Some(c);
    }
    out.push(&text[from..]);
    out
}

/// `text` with its lines ended between its phrases, as many on each as fit; none: it is not of such phrases, or one is wider than a line.
fn lines_between_phrases(text: &str, fits: impl Fn(&str) -> bool) -> Option<String> {
    let all = phrases(text);
    if all.len() < 2 {
        return None;
    }
    let mut lines: Vec<String> = Vec::new();
    for phrase in all {
        match lines.last_mut() {
            Some(line) if fits(&format!("{line}{phrase}")) => line.push_str(phrase),
            _ if fits(phrase) => lines.push(phrase.to_string()),
            _ => return None,
        }
    }
    Some(lines.join("\n"))
}

/// What a large tile of All tools holds under its name.
fn hero_body(p: &Painter, body: Rect, action: Action, line: &str, facts: &Facts) {
    let words = |p: &Painter, at: Pos2, text: &str, rows: usize, width: f32| {
        // (Smaller rather than cut, where somebody made the tile small.)
        let laid = |text: String, size: f32| {
            let mut job = egui::text::LayoutJob::simple(text, look::font(size, weight::MEDIUM), look::muted(), width);
            job.wrap.max_rows = rows;
            job.wrap.overflow_character = Some('\u{2026}');
            p.layout_job(job)
        };
        let sizes = || (0..=9).map(|i| 17.5 - 0.5 * i as f32);
        // (Japanese ends its lines between its phrases, where that fits.)
        let between = |size: f32| {
            let fits = |s: &str| p.layout_no_wrap(s.to_string(), look::font(size, weight::MEDIUM), look::muted()).size().x <= width;
            lines_between_phrases(text, fits).map(|text| laid(text, size)).filter(|g| !g.elided)
        };
        let galley = sizes().find_map(between).or_else(|| sizes().map(|size| laid(text.to_string(), size)).find(|g| !g.elided)).unwrap_or_else(|| laid(text.to_string(), 13.0));
        p.galley(at, galley, look::muted());
    };
    let radii = [theme::squircle(10.0); 4];
    match action {
        Action::Worlds if !facts.hero_captures.is_empty() => {
            // The captures fill their card, side by side, each saying its world (round 18's judges: three small pictures in a half-empty card). Each is cut to its
            // tile about its middle, never stretched.
            let _ = line;
            // (As many as keep a width a name has room in: fewer where somebody made the tile small.)
            let gap = 8.0;
            let most = (((body.width() + gap) / 118.0).floor().max(1.0) as usize).min(3);
            let captures = &facts.hero_captures[..facts.hero_captures.len().min(most)];
            let n = captures.len() as f32;
            let w = (body.width() - gap * (n - 1.0)) / n;
            for (i, id) in captures.iter().enumerate() {
                let tile = Rect::from_min_size(pos2(body.left() + i as f32 * (w + gap), body.top()), vec2(w, body.height()));
                squircle_picture(p, tile, radii, *id, cover_uv(tile.size()), Color32::WHITE);
                let Some(name) = facts.hero_capture_names.get(i).filter(|n| !n.is_empty()) else { continue };
                // Its world's name on its foot, on a shade of its own: whole, on two lines where one does not hold it.
                let mut job = egui::text::LayoutJob::simple(name.clone(), look::font(17.5, weight::SEMIBOLD), Color32::WHITE, tile.width() - 18.0);
                job.wrap.max_rows = 2;
                job.wrap.overflow_character = Some('\u{2026}');
                let galley = p.layout_job(job);
                let foot = Rect::from_min_max(pos2(tile.left(), tile.bottom() - galley.size().y - 10.0), tile.max);
                p.tile_filled(foot, egui::CornerRadius { nw: 0, ne: 0, sw: 10, se: 10 }, theme::black(0.62));
                p.galley(pos2(foot.left() + 9.0, foot.top() + 5.0), galley, Color32::WHITE);
            }
        }
        Action::Page(Target::Instances) if !facts.worlds_visited.is_empty() => {
            // The last places, up to three, each with when, the one you are in marked. Every name at one size, one a screen reads (12 px at 1280 x 720), a long one on
            // two lines broken between words, when at its row's end (round 18's judges: two sizes in one card, and a long name at about 9 px). As many as end inside the card.
            let font = look::font(17.5, weight::SEMIBOLD);
            let small = look::font(17.5, weight::MEDIUM);
            let line = p.layout_no_wrap("Ag".to_string(), font.clone(), look::label()).size().y; // i18n: not shown (measures a line's height)
            let (thumb, between) = (vec2(34.0, 25.0), 3.0);
            let mut y = body.top();
            for visit in facts.worlds_visited.iter().take(3) {
                let (when, ink) = if visit.here { (tr("You are here").to_string(), look::accent()) } else { (visit.line.split(" \u{b7} ").next().unwrap_or_default().to_string(), look::muted()) };
                // (A narrow tile has its names alone, the one you are in marked by its colour.)
                let narrow = body.width() < 230.0;
                let (when, name_ink) = if narrow { (String::new(), if visit.here { ink } else { look::label() }) } else { (when, look::label()) };
                let when_wide = if narrow { 0.0 } else { p.layout_no_wrap(when.clone(), small.clone(), ink).size().x };
                let x = body.left() + thumb.x + 10.0;
                let room = body.right() - x - when_wide - 10.0;
                let fits = |t: &str| p.layout_no_wrap(t.to_string(), font.clone(), look::label()).size().x <= room;
                let (first, rest) = name_lines(&visit.name, fits);
                let lines = if rest.is_some() { 2.0 } else { 1.0 };
                let high = (line * lines).max(thumb.y);
                if y + high > body.bottom() + 1.0 {
                    break;
                }
                let tile = Rect::from_min_size(pos2(body.left(), y + (high - thumb.y) / 2.0), thumb);
                match visit.picture {
                    Some(id) => squircle_picture(p, tile, [theme::squircle(7.0); 4], id, cover_uv(tile.size()), Color32::WHITE),
                    None => {
                        p.tile_filled(tile, look::radius(7.0), look::header());
                        widgets::icon(p, tile.center(), icons::GLOBE, thumb.y * 0.6, look::muted());
                    }
                }
                let top = y + (high - line * lines) / 2.0;
                p.text(pos2(x, top + line / 2.0), Align2::LEFT_CENTER, fit(p, &first, &font, room), font.clone(), name_ink);
                if let Some(rest) = rest {
                    p.text(pos2(x, top + line * 1.5), Align2::LEFT_CENTER, fit(p, &rest, &font, room), font.clone(), name_ink);
                }
                p.text(pos2(body.right(), y + high / 2.0), Align2::RIGHT_CENTER, when, small.clone(), ink);
                y += high + between;
            }
        }
        Action::Pictures if facts.hero_picture.is_some() => {
            let height = body.height() - 26.0;
            let tile = Rect::from_min_size(body.min, vec2(body.width(), height.max(30.0)));
            if let Some(id) = facts.hero_picture {
                squircle_picture(p, tile, radii, id, cover_uv(tile.size()), Color32::WHITE);
            }
            let (line, font) = fitted(p, line, 15.5, weight::MEDIUM, body.width(), 11.0);
            p.text(pos2(body.left(), body.bottom() - 9.0), Align2::LEFT_CENTER, line, font, look::muted());
        }
        Action::Page(Target::YouTube) => {
            // What is in this world's player, as itself where its picture is known; and at its foot where this leads, as large as a button is.
            let search = search_in(body);
            // The card's one action: its colour itself, its words in what reads on it.
            let on_search = if look::retro() { look::label() } else { look::on(tool_tint(action)) };
            p.tile_filled(search, look::radius(search.height() / 2.0), if look::retro() { theme::mix(look::tile(), tool_tint(action), 0.6) } else { tool_tint(action) });
            // Its icon and its words as one group inside the pill: where the whole of "Search YouTube" does not fit (French's "Rechercher sur YouTube" ran out of both
            // ends, IMG1), "Search" alone, as the card says YouTube over it.
            let room = search.width() - 28.0 - 24.0;
            let wide_at = |words: &str, size: f32| p.layout_no_wrap(words.to_string(), look::font(size, weight::SEMIBOLD), look::label()).size().x;
            let words = if wide_at(tr("Search YouTube"), 15.5) <= room { tr("Search YouTube") } else { tr("Search") };
            let (words, font) = fitted(p, words, 18.0, weight::SEMIBOLD, room, 15.5);
            let wide = p.layout_no_wrap(words.clone(), font.clone(), look::label()).size().x;
            let left = search.center().x - (wide + 28.0) / 2.0;
            widgets::icon(p, pos2(left + 10.0, search.center().y), icons::MAGNIFYING_GLASS, 20.0, on_search);
            p.text(pos2(left + 28.0, search.center().y), Align2::LEFT_CENTER, words, font, on_search);
            let room = Rect::from_min_max(body.min, pos2(body.right(), search.top() - 6.0));
            // As many lines as the room above the pill holds, by what a line measures: three of 21 ran into the pill (IMG1, "ce monde").
            let line_high = p.layout_no_wrap("Ag".to_string(), look::font(18.0, weight::SEMIBOLD), look::label()).size().y; // i18n: not shown (measures a line's height)
            let rows_in = |height: f32| ((height / line_high).floor() as usize).max(1);
            let lines = |p: &Painter, at: Pos2, words: &str, size: f32, w: f32, ink: Color32, rows: usize| -> f32 {
                let mut job = egui::text::LayoutJob::simple(words.to_string(), look::font(size, w), ink, room.width() - 20.0);
                job.wrap.max_rows = rows;
                job.wrap.overflow_character = Some('\u{2026}');
                let galley = p.layout_job(job);
                let high = galley.size().y;
                p.galley(at, galley, ink);
                high
            };
            match (&facts.world_video, facts.world_video_picture) {
                (Some(title), Some(id)) => {
                    // Its picture small, its title beside it, never printed over it (round 15's judges).
                    // Small, so its title has two lines of room beside it (round 16's judges).
                    let picture = Rect::from_min_size(pos2(room.left(), room.center().y - 20.0), vec2(70.0, 40.0));
                    squircle_picture(p, picture, [theme::squircle(7.0); 4], id, cover_uv(picture.size()), Color32::WHITE);
                    let words = Rect::from_min_max(pos2(picture.right() + 9.0, room.top()), room.max);
                    let mut job = egui::text::LayoutJob::simple(title.clone(), look::font(15.5, weight::SEMIBOLD), look::label(), words.width());
                    job.wrap.max_rows = 2;
                    job.wrap.overflow_character = Some('\u{2026}');
                    let galley = p.layout_job(job);
                    p.galley(pos2(words.left(), room.center().y - galley.size().y / 2.0), galley, look::label());
                }
                (Some(title), None) => {
                    lines(p, room.min, title, 18.0, weight::SEMIBOLD, look::label(), rows_in(room.height()));
                }
                (None, _) => {
                    // Whole, at the largest size at which it is (French's three lines at 18 ran into the pill), and no smaller than 16.
                    let whole_at = |text: &str, size: f32| {
                        let job = egui::text::LayoutJob::simple(text.to_string(), look::font(size, weight::SEMIBOLD), look::label(), room.width() - 20.0);
                        p.layout_job(job).size().y <= room.height()
                    };
                    let sizes = [18.0, 17.5, 17.0, 16.5, 16.0, 15.0, 14.0, 13.0];
                    // (Japanese ends its lines between its phrases, where that fits.)
                    let between = |size: f32| {
                        let fits = |s: &str| p.layout_no_wrap(s.to_string(), look::font(size, weight::SEMIBOLD), look::label()).size().x <= room.width() - 20.0;
                        lines_between_phrases(line, fits).filter(|text| whole_at(text, size)).map(|text| (text, size))
                    };
                    let (line, size) = sizes.into_iter().find_map(between).unwrap_or_else(|| (line.to_string(), sizes.into_iter().find(|s| whole_at(line, *s)).unwrap_or(13.0)));
                    let high = p.layout_no_wrap("Ag".to_string(), look::font(size, weight::SEMIBOLD), look::label()).size().y; // i18n: not shown (measures a line's height)
                    lines(p, room.min, &line, size, weight::SEMIBOLD, look::label(), ((room.height() / high).floor() as usize).max(1));
                }
            }
        }
        _ => {
            let rows = (body.height() / 22.0).floor().max(1.0) as usize;
            words(p, body.min, line, rows, body.width());
        }
    }
}

/// A sheet's title in the language now. It is kept in English while the sheet is open. Two are words that mean something else on their own: "Call" as a button is to call, and as a page it is the call.
fn sheet_name(title: &str) -> &str {
    match title {
        "Call" => tr_ctx("voice call", title), // i18n: not shown
        "Light" => tr_ctx("lamp", title), // i18n: not shown
        _ => tr(title),
    }
}

/// How to use a sheet, which its head does not say: for the band under VRChat's tab row while nothing is pointed at.
fn sheet_how(facts: &Facts) -> Option<String> {
    Some(match facts.sheet? {
        Sheet::Worlds => tr("Press a world for its details. Scroll for more.").to_string(),
        // A capture open in 3D: how to look around it, which is all there is to say while it fills the sheet.
        Sheet::Pictures if facts.opened.is_some() && facts.clip.is_some() => tr("Press the picture to pause or play. Back returns to Media.").to_string(),
        Sheet::Pictures if facts.opened.is_some_and(|n| turns_on_the_sheet(facts, n)) => how_to_look(facts, facts.opened?)?.to_string(),
        Sheet::Pictures => match &facts.gallery_set {
            Some(name) => tr!("{name}, every capture of it. Back shows all your pictures.", name = name),
            None => tr("A tile with a number opens to the captures it stands for.").to_string(),
        },
        Sheet::Instances => tr("Press a time to be invited back to that visit.").to_string(),
        Sheet::Results => tr("Drop in world puts a card there that anyone can take.").to_string(),
        Sheet::VideoHistory => tr("Press a video to copy its link, for the world's player.").to_string(),
        Sheet::AvatarGun => tr(avatar_gun_sheet::HOW).to_string(),
        Sheet::PublicAvatars => tr(public_avatars_sheet::HOW).to_string(),
        Sheet::Social => tr("Press someone on the left, then write at the foot.").to_string(),
        Sheet::All => tr("Point at a tile to read what it does.").to_string(),
        Sheet::Closing if !facts.closing.still => tr(crate::closing_look::HOW).to_string(),
        _ => return None,
    })
}

/// What a sheet is for, in a few words.
fn sheet_says(facts: &Facts) -> &'static str {
    match facts.sheet {
        Some(Sheet::Worlds) => tr("Search any world. See the ones captured in 3D."),
        Some(Sheet::Pictures) => tr("Your pictures and 3D captures."),
        Some(Sheet::Instances) => tr("Where you were lately. Go back with an invite."),
        Some(Sheet::Results) if !facts.offers_hand_player() || facts.player_why.greyed() => tr("Copy a link for the world's player."),
        Some(Sheet::Results) if facts.player_why != crate::hand_player::PlayerWhy::Can => tr(crate::hand_player::place::RESULTS_ON_DESKTOP),
        Some(Sheet::Results) => tr("Copy a link for the world's player, play it on your avatar, or drop it in the world."),
        Some(Sheet::VideoHistory) => tr(history_sheet::OPEN_WHY),
        Some(Sheet::AvatarGun) => tr(avatar_gun_sheet::OPEN_WHY),
        Some(Sheet::PublicAvatars) => tr(public_avatars_sheet::OPEN_WHY),
        Some(Sheet::Social) => tr(social_sheet::OPEN_WHY),
        Some(Sheet::Settings) => tr("How these menus lie, move, sound and look."),
        Some(Sheet::Closing) => tr(if facts.closing.still { crate::closing_look::STILL } else { crate::closing_look::WHY }),
        Some(Sheet::Tracking) if facts.space.page == SpacePage::Shows => tr(crate::where_shown::TITLE),
        Some(Sheet::Tracking) if facts.space.page == SpacePage::Avatar => tr(avatar_sheet::TITLE),
        Some(Sheet::Tracking) => tr("Trackers, headset and space"),
        Some(Sheet::Mics) => tr("Speak: the one that moves is the one hearing you."),
        Some(Sheet::Booster) => tr("Spend what helps your frames. Shows what it really gains."),
        Some(Sheet::Translate) => tr("Signs and chat in your language, where they are."),
        Some(Sheet::ServiceStatus) => tr(status_sheet::OPEN_WHY),
        Some(Sheet::Footprint) => tr(footprint_sheet::OPEN_WHY),
        Some(Sheet::Problem) => tr(problem_sheet::OPEN_WHY),
        Some(Sheet::FreeSpace) => tr(free_space_sheet::OPEN_WHY),
        Some(Sheet::All) => tr("Everything Orbiters can do from here."),
        Some(Sheet::Launcher) => tr("Start VRChat, see your friends, and set up your headset."),
        Some(Sheet::Arrange) => tr(super::arrange_tools::WHY),
        _ => tr("Orbiters, beside VRChat's menu."),
    }
}

/// The icon and colour of what a sheet is.
fn sheet_mark(facts: &Facts) -> (&'static str, Color32) {
    match facts.sheet {
        Some(Sheet::Worlds) => (icons::GLOBE_HEMISPHERE_WEST, tool_tint(Action::Worlds)),
        Some(Sheet::Pictures) => (icons::IMAGES, tool_tint(Action::Pictures)),
        Some(Sheet::Instances) => (icons::CLOCK, tool_tint(Action::Page(Target::Instances))),
        Some(Sheet::Results | Sheet::VideoHistory) => (icons::YOUTUBE_LOGO, tool_tint(Action::Page(Target::YouTube))),
        Some(Sheet::Settings) => (icons::GEAR_SIX, look::label()),
        Some(Sheet::Closing) => (icons::SPARKLE, look::label()),
        Some(Sheet::Launcher) => (icons::HOUSE, look::label()),
        Some(Sheet::Arrange) => (icons::PENCIL_SIMPLE, theme::INDIGO),
        Some(Sheet::Mics) => (icons::MICROPHONE, look::label()),
        Some(Sheet::Tracking) => (icons::VIRTUAL_REALITY, tool_tint(Action::Page(Target::Tracking))),
        Some(Sheet::Booster) => (icons::GAUGE, look::label()),
        Some(Sheet::AvatarGun) => (icons::CROSSHAIR, look::label()),
        Some(Sheet::PublicAvatars) => (icons::PERSON_ARMS_SPREAD, look::label()),
        Some(Sheet::Social) => (icons::CHAT_CIRCLE_TEXT, look::label()),
        Some(Sheet::Translate) => (icons::GLOBE, look::label()),
        Some(Sheet::ServiceStatus) => (icons::CHART_LINE, crate::appearance::service_tone(facts.status.health).color()),
        Some(Sheet::Footprint) => (icons::CPU, look::label()),
        Some(Sheet::Problem) => (icons::BUG, look::label()),
        Some(Sheet::FreeSpace) => (icons::BROOM, theme::BLUE),
        // A colour of its own too, as every sheet's head has (round 11's judges found it the only grey one): indigo, which no large tile of it has.
        Some(Sheet::All) => (icons::SQUARES_FOUR, theme::INDIGO),
        Some(Sheet::Menu) if facts.sheet_title == "YouTube" => (icons::YOUTUBE_LOGO, tool_tint(Action::Page(Target::YouTube))),
        _ => (icons::N4N0_MARK, look::label()),
    }
}


#[derive(Clone, PartialEq, Eq)]
struct GalleyBucketKey {
    size_bits: u32,
    family: egui::FontFamily,
    /// `u32::MAX` means unbounded (`layout_no_wrap`), otherwise `(width.max(0.0) * 10.0).round() as u32`.
    width_q: u32,
    /// `0` = single-line no-wrap/ellipsis, `> 0` = wrapped (`max_rows | (break_anywhere << 7)`), `overflow` bit in high byte.
    wrap_flags: u16,
}

#[derive(Default)]
struct GalleyCache {
    active: bool,
    ctx_id: usize,
    lang: Option<orbiters_i18n::Language>,
    face_gen: u32,
    atlas_size: [usize; 2],
    ppp_bits: u32,
    total: usize,
    /// Small list of font/width buckets (typically 8–20): linear scan avoids cloning `FontFamily` (`Arc<str>`) on hits.
    buckets: Vec<(GalleyBucketKey, std::collections::HashMap<String, std::sync::Arc<egui::Galley>>)>,
}

impl GalleyCache {
    #[inline]
    fn get(&self, font: &FontId, width_q: u32, wrap_flags: u16, s: &str) -> Option<std::sync::Arc<egui::Galley>> {
        if !self.active {
            return None;
        }
        let size_bits = font.size.to_bits();
        for (k, m) in &self.buckets {
            if k.size_bits == size_bits && k.width_q == width_q && k.wrap_flags == wrap_flags && k.family == font.family {
                return m.get(s).cloned();
            }
        }
        None
    }

    fn insert(&mut self, p: &Painter, font: &FontId, width_q: u32, wrap_flags: u16, s: &str, galley: std::sync::Arc<egui::Galley>) {
        if !self.active {
            return;
        }
        let after = p.ctx().fonts(|f| f.font_image_size());
        if after != self.atlas_size {
            self.buckets.clear();
            self.total = 0;
            self.atlas_size = after;
        }
        if self.total >= 2048 {
            self.buckets.clear();
            self.total = 0;
        }
        let size_bits = font.size.to_bits();
        for (k, m) in &mut self.buckets {
            if k.size_bits == size_bits && k.width_q == width_q && k.wrap_flags == wrap_flags && k.family == font.family {
                if m.insert(s.to_string(), galley).is_none() {
                    self.total += 1;
                }
                return;
            }
        }
        let mut m = std::collections::HashMap::with_capacity(32);
        m.insert(s.to_string(), galley);
        self.buckets.push((
            GalleyBucketKey { size_bits, family: font.family.clone(), width_q, wrap_flags },
            m,
        ));
        self.total += 1;
    }
}

thread_local! {
    static GALLEY_CACHE: std::cell::RefCell<GalleyCache> = std::cell::RefCell::new(GalleyCache::default());
}

pub(crate) struct GalleyFrame(bool);

impl GalleyFrame {
    pub(crate) fn enter(p: &Painter) -> Self {
        let ctx_id = std::sync::Arc::as_ptr(&p.ctx().tex_manager()) as usize;
        let lang = orbiters_i18n::language();
        let face_gen = orbiters_ui::faces::generation();
        let atlas_size = p.ctx().fonts(|f| f.font_image_size());
        let ppp_bits = p.pixels_per_point().to_bits();
        let prev = GALLEY_CACHE.with(|cell| {
            let mut c = cell.borrow_mut();
            let was = c.active;
            if c.ctx_id != ctx_id || c.lang != Some(lang) || c.face_gen != face_gen || c.atlas_size != atlas_size || c.ppp_bits != ppp_bits {
                c.buckets.clear();
                c.total = 0;
                c.ctx_id = ctx_id;
                c.lang = Some(lang);
                c.face_gen = face_gen;
                c.atlas_size = atlas_size;
                c.ppp_bits = ppp_bits;
            }
            c.active = true;
            was
        });
        Self(prev)
    }
}

impl Drop for GalleyFrame {
    fn drop(&mut self) {
        GALLEY_CACHE.with(|cell| {
            cell.borrow_mut().active = self.0;
        });
    }
}

/// Returns a cached single-line `Galley` for `(s, font)` laid out with `Color32::PLACEHOLDER`
/// (zero shaping & zero allocation on cache hit; caller supplies the real color to `p.galley`).
pub(crate) fn cached_galley(p: &Painter, s: &str, font: &FontId, _color: Color32) -> std::sync::Arc<egui::Galley> {
    if let Some(g) = GALLEY_CACHE.with(|cell| cell.borrow().get(font, u32::MAX, 0, s)) {
        return g;
    }
    let galley = p.layout_no_wrap(s.to_string(), font.clone(), Color32::PLACEHOLDER);
    GALLEY_CACHE.with(|cell| cell.borrow_mut().insert(p, font, u32::MAX, 0, s, galley.clone()));
    galley
}

/// Returns a cached wrapped `Galley` with configurable overflow character (ellipsis or plain clip).
pub(crate) fn cached_wrapped_galley_opts(
    p: &Painter,
    s: &str,
    font: &FontId,
    width: f32,
    max_rows: usize,
    break_anywhere: bool,
    overflow: Option<char>,
) -> std::sync::Arc<egui::Galley> {
    let width_q = (width.max(0.0) * 10.0).round().min((u32::MAX - 1) as f32) as u32;
    let wrap_flags = (max_rows.clamp(1, 127) as u16)
        | (u16::from(break_anywhere) << 7)
        | (u16::from(overflow.is_some()) << 8);
    if let Some(g) = GALLEY_CACHE.with(|cell| cell.borrow().get(font, width_q, wrap_flags, s)) {
        return g;
    }
    let mut job = egui::text::LayoutJob::simple(s.to_string(), font.clone(), Color32::PLACEHOLDER, width);
    job.wrap.max_rows = max_rows;
    job.wrap.break_anywhere = break_anywhere;
    job.wrap.overflow_character = overflow;
    let galley = p.layout_job(job);
    GALLEY_CACHE.with(|cell| cell.borrow_mut().insert(p, font, width_q, wrap_flags, s, galley.clone()));
    galley
}

/// Returns a cached wrapped `Galley` with ellipsis overflow for multi-line card titles (e.g. Video History).
pub(crate) fn cached_wrapped_galley(
    p: &Painter,
    s: &str,
    font: &FontId,
    _color: Color32,
    width: f32,
    max_rows: usize,
    break_anywhere: bool,
) -> std::sync::Arc<egui::Galley> {
    cached_wrapped_galley_opts(p, s, font, width, max_rows, break_anywhere, Some('\u{2026}'))
}

fn text(p: &Painter, at: Pos2, align: Align2, s: &str, size: f32, w: f32, c: Color32) {
    let font = look::font(size, w);
    let galley = cached_galley(p, s, &font, c);
    let rect = align.anchor_size(at, galley.size());
    p.galley(rect.min, galley, c);
}

/// Draws a single-line text field's contents (or placeholder `hint`), whole-field selection highlight (Ctrl+A),
/// and a vertically centered caret at `cursor` when `active`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_field_text(
    p: &Painter,
    x: f32,
    center_y: f32,
    room: f32,
    text: &str,
    hint: &str,
    cursor: orbiters_n4n0_core::menu::FieldCursor,
    font: FontId,
    ink: Color32,
    hint_ink: Color32,
    caret_ink: Color32,
    active: bool,
) {
    let half = (font.size * 0.58).max(10.0);
    let draw_caret = |cx: f32| {
        p.rect_filled(Rect::from_min_max(pos2(cx, center_y - half), pos2(cx + 2.0, center_y + half)), look::radius(1.0), caret_ink);
    };
    if text.is_empty() {
        if !hint.is_empty() {
            paint_fit(p, pos2(x, center_y), Align2::LEFT_CENTER, hint, font, room, hint_ink);
        }
        if active {
            draw_caret(x - 1.0);
        }
        return;
    }
    let chars: Vec<char> = text.chars().collect();
    let caret_idx = cursor.index(text);
    let measure = |s: &str| p.layout_no_wrap(s.to_string(), font.clone(), ink).size().x;
    // Choose a slice of `chars` that keeps `caret_idx` visible within `room`.
    let (mut start, mut end) = (0usize, chars.len());
    if measure(text) > room {
        // Keep everything up to `caret_idx`, trimming from the left first.
        end = caret_idx.max(1).min(chars.len());
        while start < caret_idx {
            let slice: String = chars[start..end].iter().collect();
            if measure(&slice) <= room {
                break;
            }
            start += 1;
        }
        // Extend to the right as much as fits when the caret is not at the end.
        while end < chars.len() {
            let slice: String = chars[start..=end].iter().collect();
            if measure(&slice) > room {
                break;
            }
            end += 1;
        }
    }
    let shown: String = chars[start..end].iter().collect();
    let shown_w = measure(&shown);
    if active && cursor.all && shown_w > 0.0 {
        let sel = Rect::from_min_max(pos2(x - 2.0, center_y - half - 2.0), pos2(x + shown_w + 2.0, center_y + half + 2.0));
        p.rect_filled(sel, look::radius(4.0), theme::alpha(look::accent(), 0.30));
    }
    p.text(pos2(x, center_y), Align2::LEFT_CENTER, &shown, font.clone(), ink);
    if active && !cursor.all {
        let rel = caret_idx.saturating_sub(start).min(end - start);
        let prefix: String = chars[start..start + rel].iter().collect();
        let px = if prefix.is_empty() { 0.0 } else { measure(&prefix) + 1.0 };
        draw_caret(x + px);
    }
}

/// `s` cut with an ellipsis so that it fits `width`, returning the laid-out galley directly (one text layout pass, cached across scroll frames).
pub(crate) fn fit_galley(p: &Painter, s: &str, font: &FontId, width: f32, _color: Color32) -> std::sync::Arc<egui::Galley> {
    let width_q = (width.max(0.0) * 10.0).round().min((u32::MAX - 1) as f32) as u32;
    if let Some(g) = GALLEY_CACHE.with(|cell| cell.borrow().get(font, width_q, 0, s)) {
        return g;
    }
    let full = cached_galley(p, s, font, Color32::PLACEHOLDER);
    let result = if full.size().x <= width {
        full
    } else {
        let chars: Vec<char> = s.chars().collect();
        if chars.is_empty() {
            cached_galley(p, "", font, Color32::PLACEHOLDER)
        } else {
            let (mut lo, mut hi) = (0usize, chars.len());
            let mut best: Option<std::sync::Arc<egui::Galley>> = None;
            let mut buf = String::with_capacity(s.len() + 3);
            while lo < hi {
                let mid = lo + (hi - lo) / 2;
                buf.clear();
                buf.extend(&chars[..mid]);
                buf.push('…');
                let g = p.layout_no_wrap(buf.clone(), font.clone(), Color32::PLACEHOLDER);
                if g.size().x <= width {
                    best = Some(g);
                    lo = mid + 1;
                } else {
                    hi = mid;
                }
            }
            best.unwrap_or_else(|| cached_galley(p, "", font, Color32::PLACEHOLDER))
        }
    };
    GALLEY_CACHE.with(|cell| cell.borrow_mut().insert(p, font, width_q, 0, s, result.clone()));
    result
}

/// Paints `s` truncated with an ellipsis to `width` in a single layout pass (identical output to `p.text(..., fit(...))`).
#[inline]
pub(crate) fn paint_fit(p: &Painter, pos: Pos2, align: Align2, s: &str, font: FontId, width: f32, color: Color32) -> Rect {
    let galley = fit_galley(p, s, &font, width, color);
    let rect = align.anchor_size(pos, galley.size());
    p.galley(rect.min, galley, color);
    rect
}

/// `s` cut with an ellipsis so that it fits `width`.
pub(crate) fn fit(p: &Painter, s: &str, font: &FontId, width: f32) -> String {
    let wide = |t: &str| p.layout_no_wrap(t.to_string(), font.clone(), Color32::WHITE).size().x;
    if wide(s) <= width {
        return s.to_string();
    }
    let chars: Vec<char> = s.chars().collect();
    let (mut lo, mut hi) = (0usize, chars.len());
    let mut best = String::new();
    let mut buf = String::with_capacity(s.len() + 3);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        buf.clear();
        buf.extend(&chars[..mid]);
        buf.push('…');
        if wide(&buf) <= width {
            best.clear();
            best.push_str(&buf);
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    best
}

/// Lays out `s` at `size` (shrinking down to `least` in 0.5pt steps, truncating only below `least`) in a single
/// pass with `color` and paints it directly.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_fitted(p: &Painter, pos: Pos2, align: Align2, s: &str, size: f32, weight: f32, width: f32, least: f32, color: Color32) -> Rect {
    let mut at = size;
    loop {
        let font = look::font(at, weight);
        let galley = cached_galley(p, s, &font, color);
        if galley.size().x <= width {
            let rect = align.anchor_size(pos, galley.size());
            p.galley(rect.min, galley, color);
            return rect;
        }
        if at - 0.5 < least {
            let galley = fit_galley(p, s, &font, width, color);
            let rect = align.anchor_size(pos, galley.size());
            p.galley(rect.min, galley, color);
            return rect;
        }
        at -= 0.5;
    }
}

/// `s` at `size` where it fits `width`; else as large as it fits, down to `least` and no smaller (smaller does not read in a headset), and cut with an ellipsis only past
/// that, as a last guard.
/// "Play on hand player" on a YouTube result or a History row (batch 1214): a quiet tile with the accent's play sign; greyed with
/// a no-entry sign on an avatar known without a hand player (pointed at, the caption says how to add it). `clip`: the list's.
/// Play on hand player in a row's toolbar: a screen playing, in the accent's ring; greyed on an avatar known without N4N0, its label then
/// saying why.
pub(crate) fn draw_play_action(clip: &Painter, rect: Rect, facts: &Facts, hovered: bool, pressed: bool) {
    let can = !facts.player_why.greyed();
    let name = facts.player_why.name();
    draw_round_action(clip, rect, icons::MONITOR_PLAY, true, can, hovered, pressed, name);
}

pub(crate) fn fitted(p: &Painter, s: &str, size: f32, weight: f32, width: f32, least: f32) -> (String, FontId) {
    let mut at = size;
    loop {
        let font = look::font(at, weight);
        if p.layout_no_wrap(s.to_string(), font.clone(), Color32::WHITE).size().x <= width || at - 0.5 < least {
            return (fit(p, s, &font, width), font);
        }
        at -= 0.5;
    }
}

/// A label in VRChat's manner: bold, with a soft dark edge, readable on anything behind it.
fn bold(p: &Painter, at: Pos2, align: Align2, s: &str, size: f32, c: Color32) {
    p.text(at + vec2(0.0, 1.0), align, s, look::font(size, weight::BOLD), Color32::from_black_alpha(140));
    p.text(at, align, s, look::font(size, weight::BOLD), c);
}

/// A little "3D" on an icon's corner.
fn badge(p: &Painter, icon_at: Pos2, icon_size: f32, fill: Color32, ink: Color32) {
    let b = Rect::from_center_size(icon_at + vec2(icon_size * 0.58, -icon_size * 0.36), vec2(20.0, 13.0));
    p.tile_filled(b, look::radius(4.0), fill);
    text(p, b.center(), Align2::CENTER_CENTER, "3D", 9.0, weight::BOLD, ink);
}

/// The time in a recording's or a countdown's form.
fn clock(seconds: u32) -> String {
    // Hours as hours: eight of them read "480:12" (round 18's judges).
    if seconds >= 3600 {
        return format!("{}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60);
    }
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}

/// The shape something is drawn into: a rectangle, or a cell of a ring (where to centre, how wide it is there, and where the wheel's centre lies from the panel's corner).
#[derive(Clone, Copy)]
struct Shaped {
    at: Pos2,
    room: f32,
    height: f32,
    ring: Option<(Ring, Pos2)>,
}

fn shaped(zone: Zone, rect: Rect) -> Shaped {
    match zone.ring() {
        Some(ring) => {
            let center = (-ring.bounds().min.to_vec2()).to_pos2();
            Shaped { at: center + ring.anchor(), room: ring.room(), height: ring.outer - ring.inner, ring: Some((ring, center)) }
        }
        None => Shaped { at: rect.center(), room: rect.width() - 8.0, height: rect.height(), ring: None },
    }
}

/// How dark VRChat's wheel goes while Alt points at Orbiters' ring: its lit slice reads as dulled, not as chosen.
// Lighter than at first: VRChat's cells stay recognisable under it, ours the only coloured one (round 16's judges).
const WHEEL_STEPPED_BACK: u8 = 150;

/// A cell of the ring: Orbiters' tile surface, as the wing's tiles and the sheets have it, nearly flat. Lit, it takes its own tool's colour: VRChat's wheel is
/// dark teal segments with a teal rim, and a mint lit cell on a dark rim read as a second VRChat ring (round 14's judges). `lift` is how lit.
fn ring_fill(p: &Painter, ring: Ring, center: Pos2, lift: f32, tint: Color32) {
    // Lit, a gradient of its colour, deep toward the wheel and fading outward (round 15's judges: not a flat solid fill).
    // Its own colour truly, toward the wheel (round 16's judges: Pictures read brown, not amber).
    let (near, far) = (theme::mix(look::cell_near(), tint, lift * 0.62), theme::mix(look::cell_far(), tint, lift * 0.22));
    ring_mesh(p, ring, center, near, far);
    // A dark gutter along its inner edge, between it and VRChat's wheel.
    if !look::retro() {
        let line: Vec<Pos2> = (0..=16).map(|i| center + zones::polar(ring.inner + 1.5, ring.from + 1.5 + (ring.to - ring.from - 3.0) * i as f32 / 16.0)).collect();
        p.add(Shape::line(line, Stroke::new(3.0, Color32::from_black_alpha(150))));
    }
}

fn ring_mesh(p: &Painter, ring: Ring, center: Pos2, near: Color32, far: Color32) {
    let mut mesh = Mesh::default();
    let (a0, a1) = (ring.from - 2.0, ring.to + 2.0);
    let (steps_a, steps_r) = (((a1 - a0) / 3.0) as u32 + 1, 6u32);
    for i in 0..=steps_a {
        for j in 0..=steps_r {
            let t = j as f32 / steps_r as f32;
            let radius = ring.inner - 2.0 + (ring.outer - ring.inner + 4.0) * t;
            let angle = a0 + (a1 - a0) * i as f32 / steps_a as f32;
            mesh.vertices.push(Vertex { pos: center + zones::polar(radius, angle), uv: WHITE_UV, color: theme::mix(near, far, t) });
        }
    }
    let row = steps_r + 1;
    for i in 0..steps_a {
        for j in 0..steps_r {
            let (a, b, c, d) = (i * row + j, i * row + j + 1, (i + 1) * row + j, (i + 1) * row + j + 1);
            mesh.indices.extend_from_slice(&[a, b, c, b, d, c]);
        }
    }
    p.add(Shape::mesh(mesh));
}

/// The accent along a cell's outer edge, under the pointer.
fn ring_rim(p: &Painter, ring: Ring, center: Pos2, on: bool, tint: Color32) {
    if !on && look::retro() {
        // Line work: all round every cell, as round anything of the retro menu's that can be pressed.
        cell_edge(p, ring, center, 1.5, super::retro::LINE);
        return;
    }
    if !on {
        // At rest a hairline all round it, as the tiles have: no coloured rim, which VRChat's wheel has.
        cell_edge(p, ring, center, 1.0, Color32::from_white_alpha(26));
        return;
    }
    // All the way round it, in its own colour, with a soft glow of it: which cell it is cannot be in doubt, whatever VRChat lights near it.
    cell_edge(p, ring, center, 7.0, theme::alpha(tint, 0.22));
    cell_edge(p, ring, center, 2.5, tint);
}

/// An arc along a cell's outer edge, for what is under way: `fraction` of the way across it.
fn progress_arc(p: &Painter, ring: Ring, center: Pos2, fraction: f32, color: Color32) {
    let radius = ring.outer - 4.5;
    let (from, span) = (ring.from + 2.0, (ring.to - ring.from - 4.0) * fraction.clamp(0.0, 1.0));
    let steps = 24;
    if span > 0.0 {
        p.add(Shape::line((0..=steps).map(|i| center + zones::polar(radius, from + span * i as f32 / steps as f32)).collect::<Vec<Pos2>>(), Stroke::new(3.0, color)));
    }
}

/// A line round a cell, a little inside its edge.
fn cell_edge(p: &Painter, ring: Ring, center: Pos2, width: f32, color: Color32) {
    let inset = width / 2.0;
    let (r0, r1) = (ring.inner + inset, ring.outer - inset);
    let steps = 16;
    let at = |r: f32, t: f32| center + zones::polar(r, ring.from + (ring.to - ring.from) * t);
    let mut line: Vec<Pos2> = (0..=steps).map(|i| at(r1, i as f32 / steps as f32)).collect();
    line.extend((0..=steps).rev().map(|i| at(r0, i as f32 / steps as f32)));
    p.add(Shape::closed_line(line, Stroke::new(width, color)));
}

/// Draws a part (in units, its corner at the painter's origin): its fill and everything on it.
pub fn paint(p: &Painter, zone: Zone, size: Vec2, facts: &Facts, hover: Option<usize>, pressed: Option<usize>) {
    let items = items(zone, size, facts);
    paint_with_items(p, zone, size, facts, &items, hover, pressed);
}

/// Same as [`paint`] reusing precomputed `items` so callers do not compute [`items`] twice per frame.
pub fn paint_with_items(p: &Painter, zone: Zone, size: Vec2, facts: &Facts, items: &[Item], hover: Option<usize>, pressed: Option<usize>) {
    #[cfg(windows)]
    if zone == Zone::SheetBack && super::paint_bench::take_font_fixture(p.ctx()) {
        // Untimed benchmark pictures only. Latest-only jobs skip transient headings, so
        // uncontrolled atlas histories are different inputs to an exact pixel comparison.
        // Allocate the fixture's header glyphs in a fixed order, without adding shapes.
        let mut words: String = (' '..='~').chain("…".chars()).collect();
        for (_, _, label) in HEAD_TOOLS { words.push_str(tr_ctx("tile", label)); }
        let mut labels: Vec<&str> = HEAD_TOOLS.iter().map(|t| tr_ctx("tile", t.2)).collect();
        labels.extend(["Settings", "VR settings", "Microphones", "Boost FPS", "Avatar state", "All tools", "Instances", "Media", "Worlds", "Ask N4N0", "YouTube"].map(sheet_name)); // i18n: not shown (benchmark glyph corpus)
        for (size, weight) in [(13.5, weight::MEDIUM), (13.5, weight::BOLD), (15.5, weight::SEMIBOLD), (15.5, weight::BOLD), (18.0, weight::SEMIBOLD), (14.5, weight::BOLD), (12.5, weight::MEDIUM), (12.0, weight::SEMIBOLD), (13.5, weight::SEMIBOLD)] {
            let _ = p.layout_no_wrap(words.clone(), look::font(size, weight), Color32::WHITE);
            // Glyph keys also include subpixel shaping bins: allocate each real label at
            // its own origin, not just its characters in the concatenated corpus.
            for label in &labels { let _ = p.layout_no_wrap((*label).into(), look::font(size, weight), Color32::WHITE); }
        }
        for size in [16.5, 17.0, 18.0, 19.8, 21.0, 21.6] {
            for glyph in HEAD_TOOLS.iter().map(|t| t.1).chain([icons::ARROW_LEFT, icons::X, icons::EYE, icons::EYE_SLASH, icons::SQUARE, icons::GEAR_SIX, icons::PLAY, icons::PAUSE, icons::SKIP_BACK, icons::SKIP_FORWARD]) {
                let _ = p.layout_no_wrap(glyph.into(), FontId::new(size, orbiters_ui::fonts::icons()), Color32::WHITE);
            }
        }
    }
    let _galley_frame = GalleyFrame::enter(p);
    let panel = Rect::from_min_size(pos2(0.0, 0.0), size);
    if zone == Zone::QmQuit && quit_shown(facts) && quit_expand::expanded(facts) && quit_expand::is_grown(size) {
        quit_expand::backing(p, size.x, size.y, facts);
    }
    if facts.desktop && zone.on_the_wing_backing() && !facts.hidden {
        wing_backing(p, zone, panel);
    }
    match zone {
        Zone::WheelMenu => before_draw::ground(p, size, facts),
        Zone::WheelVeil => {
            // Over VRChat's wheel while the ring is what is pointed at: smoked, and what is pointed at lies in it, right beside where the eyes are.
            let c = panel.center();
            // While a 3D picture waits: opaque, and it says what waits; VRChat's icons would show behind the words.
            if facts.picture_wait.is_some() {
                p.circle_filled(c, size.x / 2.0, Color32::from_rgb(11, 13, 16));
                draw_hub(p, c, size.x, facts);
                return;
            }
            // Pointing with Alt: VRChat's wheel stepped back, still in view, its lit slice dulled under it; what is pointed at is said over the ring.
            p.circle_filled(c, size.x / 2.0, Color32::from_black_alpha(WHEEL_STEPPED_BACK));
            return;
        }
        // Hidden, only the way back shows.
        Zone::WingName if facts.hidden => {}
        // On a screen the wing's name heads its caption: one label for one group (round 11's judges).
        Zone::WingName if facts.desktop && !facts.vr_close => {}
        // In a headset with no page up, the Hide pill is the whole of it and holds the mark (`Look::HideWord`), whatever runs.
        Zone::WingName if facts.vr_close && facts.sheet.is_none() => {}
        Zone::WingName => {
            // The name on a pill of its own; what runs is said in the beta chip's row over it ([`draw_caption`]).
            p.tile_filled(panel, look::radius(size.y / 2.0), look::panel());
            widgets::icon(p, pos2(19.0, size.y / 2.0), icons::N4N0_MARK, 16.0, look::label());
            text(p, pos2(32.0, size.y / 2.0), Align2::LEFT_CENTER, "Orbiters N4N0", 13.0, weight::SEMIBOLD, look::label());
        }
        Zone::QmStrip => {
            p.tile_filled(panel, look::radius(look::RADIUS), look::panel());
            top_light(p, panel);
            // The mark over the beta's chip, in the strip's first column.
            widgets::icon(p, pos2(24.0, size.y / 2.0 - 9.0), icons::N4N0_MARK, 18.0, look::label());
            // (The update button is there while there is one: [`strip`].)
            if facts.update.is_none() {
                let chip = beta_chip_width(p, BETA_SIZE - 2.0);
                beta_chip(p, pos2(24.0 - chip / 2.0, size.y / 2.0 + 12.0), BETA_SIZE - 2.0);
            }
        }
        // Beside the button on a screen, N4N0's mark where the wing's name has it.
        Zone::QmUpdate if on_a_screen(facts) && update_shown(facts) => {
            let ground = Rect::from_min_size(Pos2::ZERO, Vec2::splat(size.y));
            p.tile_filled(ground, look::radius(12.0), look::panel());
            widgets::icon(p, ground.center() + vec2(2.0, 0.0), icons::N4N0_MARK, 16.0, look::label());
        }
        Zone::SheetHint => {
            // Over VRChat's tooltip for what the sheet hides, where one appears.
            p.tile_filled(panel, look::radius(panel.height() / 2.0), look::opaque());
            // What is pointed at; else how to use the sheet, which its head does not say (round 11's judges: the band said again what the head did).
            let words = match (facts.pointed.and_then(|a| caption(a, facts)), sheet_how(facts)) {
                (Some((first, second)), _) => format!("{first}: {second}"),
                (None, Some(how)) => how,
                (None, None) => format!("{}: {}", sheet_name(&facts.sheet_title), sheet_says(facts)),
            };
            let font = look::font(13.5, weight::MEDIUM);
            p.text(panel.center(), Align2::CENTER_CENTER, fit(p, &words, &font, panel.width() - 28.0), font, look::label());
        }
        Zone::SheetBack => {
            // One silhouette for every sheet, whatever its page and its look: its head's top corners and its foot's are this one radius, and the page on it is cut to it
            // ([`page_mask`]). Enzo's IMG6: rounded here, square there.
            let radius = look::sheet_radius();
            // Its ground is the window's background, where one is chosen: one picture across its head and its page ([`super::ground`]).
            let part = Rect::from_min_size(Pos2::ZERO, vec2(super::ground::SHEET.x, super::ground::SHEET.x * panel.height() / panel.width().max(1.0)));
            match facts.sheet_hole {
                Some(hole) => {
                    if !super::ground::paint_around(p, panel, radius, hole, HOLE_RADIUS, part) {
                        super::super::worlds::panel::fill_around(p, panel, radius, hole, HOLE_RADIUS, look::opaque());
                    }
                }
                None => {
                    if !super::ground::paint(p, panel, theme::radius(radius), part) {
                        p.rect_filled(panel, theme::radius(radius), look::opaque());
                    }
                }
            }
            // Its head has the colour of what it is, as on All tools.
            let (glyph, tint) = sheet_mark(facts);
            let round = radius as u8;
            // Each sheet's head has its tool's colour, as All tools has it: the eye finds a tool by it, there and here. What has none of its own has the accent, not a grey.
            let band = if tint == theme::mark() { look::accent() } else { tint };
            let head_band = Rect::from_min_max(panel.min, pos2(panel.right(), panel.top() + SHEET_HEAD));
            let head_fill = theme::mix(theme::alpha(tint, 0.11), band, 0.16);
            if look::retro() {
                // Its top corners cut as the retro look cuts the sheet's ground under it: one outline.
                let points = super::retro::cut_corners(head_band, egui::CornerRadius { nw: 1, ne: 1, sw: 0, se: 0 }, super::retro::SHEET_CUT);
                p.add(Shape::convex_polygon(points, head_fill, Stroke::NONE));
            } else if super::ground::paint_frosted(p, head_band, egui::CornerRadius { nw: round, ne: round, sw: 0, se: 0 }, Rect::from_min_size(Pos2::ZERO, vec2(super::ground::SHEET.x, SHEET_HEAD * super::ground::SHEET.x / panel.width().max(1.0))), super::ground::FROST_DARK) {
                // Best look (batch 1213): the head with its tabs on dark frosted glass of the background, in its tool's colour.
                p.rect_filled(head_band, egui::CornerRadius { nw: round, ne: round, sw: 0, se: 0 }, head_fill);
            } else {
                // The pattern runs under the head too, and under the tabs' small names it was as strong as under the page (review of 2b8b3f69: in the
                // default look its dots competed with "Worlds" to "Ask"). There it is taken most of the way to its own mean, in the one shape that
                // already washes the head: still the page's ground going on, and something calm to read on. Nothing more is painted for it.
                let calm = theme::alpha(super::ground::mean(), 1.0 - look::HEAD_PATTERN);
                p.rect_filled(head_band, egui::CornerRadius { nw: round, ne: round, sw: 0, se: 0 }, look::over(calm, head_fill));
            }
            p.rect_filled(Rect::from_min_size(pos2(panel.left(), panel.top() + SHEET_HEAD - 2.0), vec2(panel.width(), 2.0)), 0.0, theme::alpha(band, 0.55));
            top_light(p, panel);
            // The lit tab's pill on its way from the tab lit before: once, under every tab, each of which has the pill's ink while it lies under it.
            if let Some(slide) = facts.tab_slide.filter(|_| !look::retro()) {
                let (pill, hue) = slide.now();
                p.tile_filled(pill, look::radius(pill.height() / 2.0), hue);
            }
            // The lit tab says which page this is. All tools, which has no tabs, says its name; so does every page while its tabs are icons, when no status takes
            // that room (the same on every page: [`head_condensed`]).
            let head = head(facts, size.x);
            let mut x = head.title_x;
            // Beside the tabs only whole: the lit tab already names the page.
            let whole = measure(sheet_name(&facts.sheet_title), &head_title_font()) + 28.0 <= head.end - x;
            let titled = head.tabs.is_empty() || (head_condensed(facts) && status_now(facts).is_none() && whole);
            if titled && head.end - x >= 28.0 + 40.0 {
                widgets::icon(p, pos2(x + 10.0, 22.0), glyph, 21.0, tint);
                x += 28.0;
                let font = head_title_font();
                let title = fit(p, sheet_name(&facts.sheet_title), &font, (head.end - x).max(0.0));
                let wide = p.layout_no_wrap(title.clone(), font.clone(), Color32::WHITE).size().x;
                p.text(pos2(x, 22.0), Align2::LEFT_CENTER, title, font, look::label());
                x += wide;
            }
            // Well clear of them, in a column of its own.
            let from = x + 12.0;
            // Never under All tools' corner (batch 1205: the tile pointed at was said under its pills).
            let end = said_end(facts, &head);
            // The head is where this sheet says what is going on: nothing lies over or under it.
            if let Some((first, second)) = status_now(facts) {
                let room = end - from;
                let big = look::font(14.5, weight::BOLD);
                let small = look::font(12.5, weight::MEDIUM);
                p.text(pos2(from, if second.is_empty() { 22.0 } else { 13.0 }), Align2::LEFT_CENTER, fit(p, &first, &big, room), big, look::accent());
                p.text(pos2(from, 31.0), Align2::LEFT_CENTER, fit(p, &second, &small, room), small, look::label());
            // What is pointed at is said in one place: where the band under the tabs is up, there.
            } else if let Some((first, second)) = facts.pointed.filter(|_| !facts.hint_band && end - from >= 80.0 && matches!(facts.sheet, Some(Sheet::All | Sheet::Pictures))).and_then(|a| caption(a, facts)) {
                // What a small tile does, which it does not say itself.
                let room = end - from;
                let big = look::font(14.5, weight::BOLD);
                let small = look::font(12.5, weight::MEDIUM);
                p.text(pos2(from, 13.0), Align2::LEFT_CENTER, fit(p, &first, &big, room), big, look::label());
                p.text(pos2(from, 31.0), Align2::LEFT_CENTER, fit(p, &second, &small, room), small, look::muted());
            } else if let (Some((name, playing)), Some(right)) = (facts.music.as_ref(), head.transport) {
                // What plays, before its buttons, in what the tabs leave.
                let font = look::font(12.0, weight::SEMIBOLD);
                let right = right - 8.0;
                let name = fit(p, name, &font, (right - from).max(0.0));
                if !name.is_empty() && right - from >= 60.0 {
                    p.text(pos2(right, 22.0), Align2::RIGHT_CENTER, name, font, if *playing { look::label() } else { look::muted() });
                }
            }
        }
        _ => {}
    }
    for (i, item) in items.iter().enumerate() {
        // The wing at full strength, solid, beside a sheet as anywhere: faded, the world showed through it (round 13's judges, all four).
        draw(p, zone, item, facts, hover == Some(i), pressed == Some(i));
    }
    // A list goes on under its foot: it fades there, and is not cut.
    if zone == Zone::Takeover && facts.opened.is_none() {
        if let Some(sheet) = facts.sheet.filter(|s| matches!(s, Sheet::Pictures | Sheet::Instances | Sheet::Results | Sheet::VideoHistory | Sheet::AvatarGun)) {
            if facts.gallery_scroll < max_scroll(sheet, facts) - 1.0 {
                let foot = Rect::from_min_max(pos2(0.0, 576.0 - 56.0), pos2(1024.0 - SCROLL_BAR_GRAB, 576.0));
                orbiters_ui::paint::fill_gradient(p, &[foot.left_top(), foot.right_top(), foot.right_bottom(), foot.left_bottom()], &orbiters_ui::paint::Gradient::vertical(foot, &[(0.0, Color32::TRANSPARENT), (1.0, super::ground::mean())]));
            }
        }
    }
}

/// Draws a sheet's page (in N4N0's page's units): native to these menus, in VRChat's manner.
/// A sheet's page on its part of the sheet's ground: the same picture goes on under the head, without a seam. False where the look has
/// no background (or is the retro one): the caller fills its page.
pub fn page_ground(p: &Painter) -> bool {
    page_ground_shaped(p, 0.0, None)
}

/// The same with the page's corners rounded and, where a capture standing small is seen through the page, a hole left for it (and its corners' radius).
pub fn page_ground_shaped(p: &Painter, radius: f32, hole: Option<(Rect, f32)>) -> bool {
    let page = Rect::from_min_size(pos2(0.0, 0.0), vec2(1024.0, 576.0));
    let part = Rect::from_min_size(pos2(0.0, SHEET_HEAD), page.size() * PAGE_TO_SHEET);
    match hole {
        Some((hole, hole_radius)) => super::ground::paint_around(p, page, radius, hole, hole_radius, part),
        None => super::ground::paint(p, page, egui::CornerRadius::same(radius as u8), part),
    }
}

/// One of N4N0's pages as a sheet shows it in Orbiters' own look: on the sheet's ground where there is one, on its card where not.
pub fn menu_page(p: &Painter, view: &crate::overlay::menu_ui::View) {
    menu_page_for(p, view, false, true);
}

/// [`menu_page`], hiding the on-screen keyboard on desktop (`hide_keyboard`) and showing focus/caret only while `field_focused`.
pub fn menu_page_for(p: &Painter, view: &crate::overlay::menu_ui::View, hide_keyboard: bool, field_focused: bool) {
    if page_ground(p) {
        crate::overlay::menu_ui::draw_on_ground_for(p, Pos2::ZERO, view, hide_keyboard, field_focused);
    } else {
        crate::overlay::menu_ui::draw_for(p, Pos2::ZERO, view, hide_keyboard, field_focused);
    }
}

pub fn paint_sheet(p: &Painter, sheet: Sheet, facts: &Facts, hover: Option<usize>, pressed: Option<usize>) {
    let items = sheet_items(sheet, facts);
    paint_sheet_with_items(p, sheet, facts, &items, hover, pressed);
}

/// Same as [`paint_sheet`] reusing precomputed `items` so callers do not compute [`sheet_items`] twice per frame.
pub fn paint_sheet_with_items(p: &Painter, sheet: Sheet, facts: &Facts, items: &[Item], hover: Option<usize>, pressed: Option<usize>) {
    #[cfg(windows)]
    if let Some(corpus) = super::paint_bench::take_page_fonts(p.ctx()) {
        for title in &corpus.0 { let _ = p.layout_no_wrap(title.clone(), look::font(19.0, weight::BOLD), Color32::WHITE); }
        for date in &corpus.1 { let _ = p.layout_no_wrap(date.clone(), look::font(15.0, weight::MEDIUM), Color32::WHITE); }
    }
    let _galley_frame = GalleyFrame::enter(p);
    let page = Rect::from_min_size(pos2(0.0, 0.0), vec2(1024.0, 576.0));
    // Home brings its own background with it.
    if let (Sheet::Launcher | Sheet::Arrange, Some(picture)) = (sheet, facts.launcher) {
        p.image(picture, page, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        return;
    }
    // Best look (batch 1213): All tools lies on dark frosted glass of the background.
    let frosted = sheet == Sheet::All && super::ground::paint_frosted(p, page, egui::CornerRadius::ZERO, Rect::from_min_size(pos2(0.0, SHEET_HEAD), page.size() * PAGE_TO_SHEET), super::ground::FROST_PAGE_DARK);
    // Clear where a capture is drawn straight to the screen under the page.
    let clear = gallery_draw::shows_through(sheet, facts).map(|hole| (hole, gallery_draw::STAGE_ROUND));
    if frosted || page_ground_shaped(p, 0.0, clear) {
    } else if let Some((hole, round)) = clear {
        super::super::worlds::panel::fill_around(p, page, 0.0, hole, round, look::opaque());
    } else {
        // Crisp 2-triangle unfeathered opaque backdrop (saves 8 off-screen fringe triangles on CPU
        // and guarantees exact opaque coverage at pixel centers 0.5..w-0.5 on GPU single-pass).
        let fill = look::opaque();
        let mut mesh = Mesh::default();
        mesh.vertices.extend_from_slice(&[
            Vertex { pos: page.left_top(), uv: WHITE_UV, color: fill },
            Vertex { pos: page.right_top(), uv: WHITE_UV, color: fill },
            Vertex { pos: page.right_bottom(), uv: WHITE_UV, color: fill },
            Vertex { pos: page.left_bottom(), uv: WHITE_UV, color: fill },
        ]);
        mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
        p.add(Shape::mesh(mesh));
    }
    if sheet == Sheet::Pictures && facts.opened.is_none() && facts.gallery_set.is_none() && !facts.social_picking {
        let track = filter_track();
        draw_segmented_track(p, track);
        let (word, size) = filter_word();
        let (end, line) = filter_marks(p);
        text(p, pos2(end, track.center().y), Align2::RIGHT_CENTER, word, size, weight::MEDIUM, look::muted());
        p.line_segment([pos2(line, track.top() + 6.0), pos2(line, track.bottom() - 6.0)], Stroke::new(1.5, Color32::from_white_alpha(44)));
    }
    if sheet == Sheet::Settings {
        draw_settings(p, facts);
    }
    if sheet == Sheet::Mics {
        draw_mics(p, facts);
    }
    if sheet == Sheet::ServiceStatus {
        status_sheet::draw_page(p, facts);
    }
    if sheet == Sheet::Footprint {
        footprint_sheet::draw_page(p, facts);
    }
    if sheet == Sheet::Problem {
        problem_sheet::draw_page(p, facts);
    }
    if sheet == Sheet::FreeSpace {
        free_space_sheet::draw_page(p, facts, hover, pressed);
    }
    if sheet == Sheet::Tracking {
        match facts.space.page {
            SpacePage::Cards => space_sheet::draw_page(p, facts),
            SpacePage::Strengths => draw_tracking(p, facts),
            SpacePage::Buttons => space_buttons::draw_page(p, facts),
            SpacePage::Ways => ways_sheet::draw_page(p, facts),
            SpacePage::Avatar => avatar_sheet::draw_page(p, facts),
            SpacePage::Shows => where_sheet::draw_page(p, facts),
        }
    }
    if sheet == Sheet::Booster {
        draw_booster(p, facts);
    }
    if sheet == Sheet::Closing {
        closing_sheet::draw_page(p, facts);
    }
    if sheet == Sheet::Translate {
        draw_translate(p, facts);
    }
    if sheet == Sheet::VideoHistory {
        history_sheet::draw_page(p, facts);
    }
    if sheet == Sheet::AvatarGun {
        avatar_gun_sheet::draw_page(p, facts);
    }
    if sheet == Sheet::PublicAvatars {
        public_avatars_sheet::draw_page(p, facts);
    }
    if sheet == Sheet::Social {
        social_sheet::draw_page(p, facts);
    }
    if sheet == Sheet::Instances && facts.worlds_visited.is_empty() {
        widgets::icon(p, page.center() - vec2(0.0, 30.0), icons::CLOCK, 54.0, look::muted());
        text(p, page.center() + vec2(0.0, 24.0), Align2::CENTER_CENTER, tr("Nowhere yet"), 22.0, weight::BOLD, look::label());
        text(p, page.center() + vec2(0.0, 54.0), Align2::CENTER_CENTER, tr("The worlds you visit show here, to go back to."), 16.0, weight::MEDIUM, look::muted());
    }
    if sheet == Sheet::Pictures && facts.recent.is_empty() {
        widgets::icon(p, pos2(512.0, 300.0), if facts.social_picking { icons::IMAGES } else { icons::CUBE }, 54.0, look::muted());
        let (first, second) = match (facts.gallery_reading, facts.social_picking, facts.gallery_filter) {
            (true, _, _) => (tr("Reading your pictures"), tr("They show here in a moment.")),
            (false, true, _) => (tr("No pictures to send yet"), tr("Your VRChat pictures show here. A 3D picture can't go with an invite.")),
            (false, false, GalleryFilter::All) => (tr("Nothing here yet"), tr("VRChat's pictures and your 3D captures show here.")),
            (false, false, GalleryFilter::Captures) => (tr("No captures yet"), tr("Your 3D pictures and recordings show here.")),
        };
        text(p, pos2(512.0, 354.0), Align2::CENTER_CENTER, first, 22.0, weight::BOLD, look::label());
        text(p, pos2(512.0, 384.0), Align2::CENTER_CENTER, second, 16.0, weight::MEDIUM, look::muted());
    }
    for (i, item) in items.iter().enumerate() {
        draw(p, Zone::Takeover, item, facts, hover == Some(i), pressed == Some(i));
    }
    if sheet == Sheet::Social {
        social_sheet::draw_overlay(p, facts, hover.and_then(|i| items.get(i)));
    }
}

/// The foot of Ask N4N0's page (REQUEST20 6): what N4N0 asks to do, with Yes and No (the items), or what it is doing now.
fn draw_talk_foot(p: &Painter, facts: &Facts) {
    if let Some(question) = &facts.talk_question {
        let card = talk_question_card(facts);
        p.tile_filled(card, look::radius(look::CARD_RADIUS), theme::mix(look::tile(), look::accent(), 0.10));
        p.tile_stroke(card, look::radius(look::CARD_RADIUS), Stroke::new(1.5, theme::alpha(look::accent(), 0.55)), egui::StrokeKind::Inside);
        // Over the page's keys its words come first, without a head.
        let over_keys = facts.social.keys;
        let (words_top, under) = if over_keys { (10.0, 56.0) } else { (46.0, 66.0) };
        if !over_keys {
            widgets::icon(p, pos2(card.left() + 28.0, card.top() + 28.0), icons::CHAT_TEARDROP_TEXT, 24.0, look::accent());
            text(p, pos2(card.left() + 50.0, card.top() + 28.0), Align2::LEFT_CENTER, tr("N4N0 asks"), 18.0, weight::BOLD, look::label());
        }
        // As large as it fits; were a glyph wider than said, smaller rather than cut.
        let room = card.height() - words_top - 2.0 - under;
        let mut size = talk_question_font_in(question, if over_keys { TALK_QUESTION_ROOM_OVER_KEYS } else { TALK_QUESTION_ROOM }).map_or(12.0, |(size, _)| size);
        let mut galley = p.layout(question.clone(), look::font(size, weight::MEDIUM), look::label(), card.width() - 36.0);
        while galley.size().y > room && size > 8.0 {
            size -= 1.0;
            galley = p.layout(question.clone(), look::font(size, weight::MEDIUM), look::label(), card.width() - 36.0);
        }
        let shown = p.with_clip_rect(Rect::from_min_max(card.min + vec2(18.0, words_top - 2.0), pos2(card.right() - 18.0, card.bottom() - under)));
        shown.galley(card.min + vec2(18.0, words_top), galley, look::label());
        let hint = look::font(15.0, weight::MEDIUM);
        let words = if facts.talk_question_id.is_some() { tr("Or say yes or no") } else { "" };
        p.text(pos2(card.left() + 18.0, card.bottom() - if over_keys { 30.0 } else { 36.0 }), Align2::LEFT_CENTER, fit(p, words, &hint, card.width() - 36.0 - 2.0 * 170.0 - 12.0 - 12.0), hint, look::muted());
    } else if let Some(doing) = &facts.talk_doing {
        let strip = Rect::from_min_size(pos2(TALK_LEFT, talk_foot(facts) - TALK_DOING_HEIGHT), vec2(TALK_WIDTH, TALK_DOING_HEIGHT));
        p.tile_filled(strip, look::radius(strip.height() / 2.0), look::tile());
        p.circle_filled(pos2(strip.left() + 22.0, strip.center().y), 6.0, look::accent());
        let font = look::font(16.5, weight::SEMIBOLD);
        let words = tr!("Doing: {what}", what = doing);
        p.text(pos2(strip.left() + 38.0, strip.center().y), Align2::LEFT_CENTER, fit(p, &words, &font, strip.width() - 52.0), font, look::label());
    } else if let Some(strip) = talk_silent_rect(facts) {
        p.tile_filled(strip, look::radius(look::ROW_RADIUS), theme::mix(look::tile(), theme::WARN, 0.10));
        widgets::icon(p, pos2(strip.left() + 28.0, strip.center().y), icons::MICROPHONE_SLASH, 26.0, theme::WARN);
        let left = strip.left() + 54.0;
        let room = talk_silent_button(strip).left() - 12.0 - left;
        let first = if facts.talk == TalkNow::Silent { tr!("N4N0 hears nothing from {microphone}", microphone = facts.talk_mic) } else { tr!("Nothing was heard from {microphone}", microphone = facts.talk_mic) };
        let second = match &facts.talk_hears {
            Some((_, name)) => tr!("Sound comes in on {microphone}", microphone = name),
            None => tr("Speak a little louder, or choose another.").to_string(),
        };
        let (first, font) = fitted(p, &first, 16.0, weight::SEMIBOLD, room, 12.0);
        p.text(pos2(left, strip.center().y - 11.0), Align2::LEFT_CENTER, first, font, look::label());
        let (second, font) = fitted(p, &second, 14.0, weight::MEDIUM, room, 11.5);
        p.text(pos2(left, strip.center().y + 12.0), Align2::LEFT_CENTER, second, font, if facts.talk_hears.is_some() { look::accent() } else { look::muted() });
    }
}

/// What N4N0 did (REQUEST20 6): a row a line of the log, newest first, each with how it went.
fn draw_talk_log(p: &Painter, facts: &Facts) {
    let area = Rect::from_min_max(pos2(TALK_LEFT, TALK_TOP), pos2(TALK_LEFT + TALK_WIDTH + 4.0, talk_bottom(facts)));
    let clip = p.with_clip_rect(area);
    let mut y = TALK_TOP - social_sheet::talk_offset(facts);
    for row in &facts.talk_log {
        if y + TALK_LOG_ROW >= TALK_TOP && y <= area.bottom() {
            let rect = Rect::from_min_size(pos2(TALK_LEFT, y), vec2(TALK_WIDTH, TALK_LOG_ROW));
            clip.tile_filled(rect, look::radius(look::TILE_RADIUS), look::tile());
            let (glyph, ink) = match row.tone {
                TalkTone::Done => (icons::CHECK, look::accent()),
                TalkTone::Waiting => (icons::CLOCK, theme::mix(look::label(), look::accent(), 0.35)),
                TalkTone::Wrong => (icons::WARNING_CIRCLE, theme::WARN),
                TalkTone::Declined => (icons::X, look::muted()),
            };
            widgets::icon(&clip, pos2(rect.left() + 28.0, rect.center().y), glyph, 24.0, ink);
            let chip_font = look::font(14.5, weight::SEMIBOLD);
            let chip_w = clip.layout_no_wrap(row.outcome.clone(), chip_font.clone(), ink).size().x.min(170.0) + 24.0;
            let chip = Rect::from_min_size(pos2(rect.right() - 14.0 - chip_w, rect.center().y - 15.0), vec2(chip_w, 30.0));
            clip.tile_filled(chip, look::radius(15.0), theme::alpha(ink, 0.16));
            clip.text(chip.center(), Align2::CENTER_CENTER, fit(&clip, &row.outcome, &chip_font, chip_w - 16.0), chip_font, ink);
            let room = chip.left() - rect.left() - 70.0;
            let font = look::font(17.0, weight::SEMIBOLD);
            clip.text(pos2(rect.left() + 54.0, rect.top() + 22.0), Align2::LEFT_CENTER, fit(&clip, &row.said, &font, room), font, look::label());
            let small = look::font(14.0, weight::MEDIUM);
            clip.text(pos2(rect.left() + 54.0, rect.top() + 45.0), Align2::LEFT_CENTER, fit(&clip, &row.detail, &small, room), small, look::muted());
        }
        y += TALK_LOG_ROW + 8.0;
    }
}

/// The conversation with N4N0, newest at the foot, the person's lines to the right: in Social's right pane since batch 1202.
pub(super) fn draw_conversation(p: &Painter, facts: &Facts) {
    if facts.talk_actions {
        text(p, pos2(TALK_LEFT + 2.0, TALK_TOP + 12.0), Align2::LEFT_CENTER, tr("What N4N0 did"), 17.0, weight::BOLD, look::muted());
    }
    draw_talk_foot(p, facts);
    if facts.talk_actions {
        draw_talk_log(p, facts);
        return;
    }
    let area = Rect::from_min_max(pos2(TALK_LEFT, TALK_TOP), pos2(TALK_LEFT + TALK_WIDTH + 4.0, talk_bottom(facts)));
    if facts.talk_lines.is_empty() && facts.talk_heard.is_none() && facts.talk_question.is_none() {
        let (first, second) = match facts.talk {
            TalkNow::SignIn => (tr("Sign in first"), tr("N4N0 answers as your Orbiters account: sign in, then talk.")),
            TalkNow::GettingReady(why) => (tr("One moment"), tr(why)),
            TalkNow::Waiting | TalkNow::Listening(_) | TalkNow::Silent if facts.talk_auto => (tr("Go ahead"), tr("N4N0 hears when you start talking, and when you stop.")),
            TalkNow::Listening(_) | TalkNow::Silent => (tr("Go ahead"), tr("N4N0 is listening. Press the button again when you are done.")),
            TalkNow::AssistantOff => (tr("The assistant is off"), tr("Turn it on with the microphone, or Assistant off at the top.")),
            _ => (tr("Nothing said yet"), tr("Press the button, and ask N4N0 anything.")),
        };
        text(p, pos2(TALK_LEFT + 2.0, TALK_TOP + 22.0), Align2::LEFT_CENTER, first, 27.0, weight::BOLD, look::label());
        let font = look::font(18.5, weight::MEDIUM);
        paint_fit(p, pos2(TALK_LEFT + 2.0, TALK_TOP + 58.0), Align2::LEFT_CENTER, second, font, TALK_WIDTH - 4.0, look::label());
        // What it can do for real, in words that work, in the menu's language (the panel's fonts have Japanese: `tr_latin` is for VRChat's own panel).
        // Only what works now ([`say`]), and as many as show whole over what is at the foot.
        let row = |i: usize| Rect::from_min_size(pos2(TALK_LEFT, TALK_TOP + 134.0 + i as f32 * 70.0), vec2(TALK_WIDTH, 62.0));
        let shown = facts.sayable.iter().enumerate().take_while(|(i, _)| row(*i).bottom() <= area.bottom()).count();
        if shown > 0 {
            text(p, pos2(TALK_LEFT + 2.0, TALK_TOP + 112.0), Align2::LEFT_CENTER, tr("You could say"), 16.5, weight::MEDIUM, look::muted());
        }
        for (i, said) in facts.sayable.iter().take(shown).enumerate() {
            let row = row(i);
            p.tile_filled(row, look::radius(look::ROW_RADIUS), look::tile());
            widgets::icon(p, pos2(row.left() + 32.0, row.center().y), said.icon(), 26.0, look::muted());
            let font = look::font(20.0, weight::SEMIBOLD);
            paint_fit(p, pos2(row.left() + 60.0, row.center().y), Align2::LEFT_CENTER, said.words(), font, row.width() - 72.0, look::label());
        }
        return;
    }
    let clip = p.with_clip_rect(area);
    let mut y = TALK_TOP - social_sheet::talk_offset(facts);
    for (i, (person, line)) in facts.talk_lines.iter().enumerate() {
        let height = talk_entry_height(facts, i);
        if y + height >= TALK_TOP && y <= area.bottom() {
            let wide = TALK_WIDTH * 0.86;
            let galley = clip.layout(line.clone(), look::font(17.0, weight::MEDIUM), look::label(), wide - 28.0);
            let size = galley.size() + vec2(28.0, 20.0);
            let x = if *person { TALK_LEFT + TALK_WIDTH - size.x } else { TALK_LEFT };
            let bubble = Rect::from_min_size(pos2(x, y), size);
            clip.tile_filled(bubble, look::radius(14.0), if *person { theme::mix(look::tile(), look::accent(), 0.22) } else { look::tile() });
            if facts.social.selected == Some(SocialSel::Answer(i)) {
                clip.tile_stroke(bubble, look::radius(14.0), Stroke::new(2.0, look::accent()), egui::StrokeKind::Inside);
            }
            clip.galley(bubble.min + vec2(14.0, 10.0), galley, look::label());
            if let Some(Some((ack, warn))) = facts.social.answer_acks.get(i) {
                let font = look::font(12.0, weight::MEDIUM);
                let (at, align) = if *person { (pos2(bubble.right() - 4.0, bubble.bottom() + 12.0), Align2::RIGHT_CENTER) } else { (pos2(bubble.left() + 4.0, bubble.bottom() + 12.0), Align2::LEFT_CENTER) };
                clip.text(at, align, fit(&clip, ack, &font, TALK_WIDTH), font, if *warn { theme::WARN } else { look::muted() });
            }
            for (j, cited) in talk_cards(facts, i).iter().enumerate() {
                draw_talk_card(&clip, facts, cited, talk_card_rect(facts, i, j, y));
            }
        }
        y += height;
    }
    // What is being said, as it is heard: the person's side, outlined and fainter, replaced as more comes (F23).
    if let Some(heard) = &facts.talk_heard {
        let line = if heard.trim().is_empty() { "…".to_string() } else { format!("{}…", heard.trim()) };
        let wide = TALK_WIDTH * 0.86;
        let galley = clip.layout(line, look::font(17.0, weight::MEDIUM), look::muted(), wide - 28.0);
        let size = galley.size() + vec2(28.0, 20.0);
        let bubble = Rect::from_min_size(pos2(TALK_LEFT + TALK_WIDTH - size.x, y), size);
        clip.tile_stroke(bubble, look::radius(14.0), Stroke::new(1.5, theme::alpha(look::accent(), 0.7)), egui::StrokeKind::Inside);
        clip.galley(bubble.min + vec2(14.0, 10.0), galley, look::muted());
    }
}

/// A card under an answer (batch 1129 I): what it is and a line of it, read only; its button is an item ([`Look::TalkCard`]).
fn draw_talk_card(p: &Painter, facts: &Facts, cited: &orbiters_n4n0::cited::Cited, card: Rect) {
    use orbiters_n4n0::cited::Cited;
    p.tile_filled(card, look::radius(14.0), theme::mix(look::tile(), Color32::BLACK, 0.25));
    let (glyph, kind) = match cited {
        Cited::World { .. } => (icons::GLOBE_HEMISPHERE_WEST, tr("World")),
        Cited::Instance { .. } => (icons::USERS, tr("Instance")),
        Cited::User { .. } => (icons::USER, tr("VRChat friend")),
        Cited::Capture { .. } => (icons::CUBE, tr("3D picture")),
        Cited::Video { .. } => (icons::FILM_STRIP, tr("Video")),
        Cited::Avatar { .. } => (icons::PERSON, tr("Avatar")),
        Cited::Picture { .. } => (icons::IMAGE, tr("Picture")),
        Cited::Project { .. } => (icons::CUBE, "Unity"),
    };
    let disc = pos2(card.left() + 34.0, card.center().y);
    p.circle_filled(disc, 22.0, Color32::from_white_alpha(14));
    widgets::icon(p, disc, glyph, 22.0, look::muted());
    let room = card.width() - 64.0 - if talk_card_act(cited, facts).is_some() { TALK_CARD_BUTTON.x + 24.0 } else { 12.0 };
    let name = look::font(18.0, weight::SEMIBOLD);
    p.text(pos2(card.left() + 66.0, card.center().y - 11.0), Align2::LEFT_CENTER, fit(p, cited.name(), &name, room), name, look::label());
    let small = look::font(14.5, weight::MEDIUM);
    p.text(pos2(card.left() + 66.0, card.center().y + 13.0), Align2::LEFT_CENTER, fit(p, kind, &small, room), small, look::muted());
}

/// A tile: filled, no edge, lighter under the pointer. Under the pointer or chosen it has the accent's edge, as a cell of the ring has: solid accent is for one thing only, the
/// picture under way.
fn tile_back(p: &Painter, rect: Rect, hovered: bool, pressed: bool, selected: bool) {
    let fill = if pressed {
        look::tile_down()
    } else if hovered || selected {
        look::tile_hover()
    } else {
        look::tile()
    };
    p.tile_filled(rect, look::radius(look::TILE_RADIUS), fill);
    // Flat, as the window's cards are (batch 1208): its surface tells it from the ground, with no line along its top and none round it. Two shapes fewer a tile.
    if hovered || selected {
        let width = if selected { 2.0 } else { 1.5 };
        p.tile_stroke(rect.shrink(width / 2.0), look::radius(look::TILE_RADIUS), Stroke::new(width, look::accent()), egui::StrokeKind::Middle);
    }
}

/// On a screen, this tile's part of the wing's one backing: solid, rounded at the wing's own corners only, so that the tiles side by side make one plate.
fn wing_backing(p: &Painter, zone: Zone, panel: Rect) {
    // The plate's corners run beside its corner tiles': the tiles' own squircle, wider by the backing round them (as `orbiters_ui::paint::nested_radius` has it
    // for a shape inside a frame; a tile's corner is kept in whole units), top left first and clockwise.
    let round = theme::squircle(f32::from(theme::radius(look::TILE_RADIUS).nw)) + zones::WING_BLEED;
    let radii = match zone {
        Zone::WingWorlds => [round, 0.0, 0.0, 0.0],
        Zone::WingYouTube => [0.0, round, 0.0, 0.0],
        Zone::WingPlaying => [0.0, 0.0, round, round],
        _ => [0.0; 4],
    };
    if look::retro() || radii == [0.0; 4] {
        p.rect_filled(panel, 0.0, look::opaque());
    } else {
        orbiters_ui::paint::fill_convex(p, &orbiters_ui::paint::squircle_points_corners(panel, radii), |_| look::opaque());
    }
}

/// A surface's top edge catches the light: a hairline that makes it read as an object on any world.
fn top_light(p: &Painter, panel: Rect) {
    let inset = look::RADIUS;
    p.line_segment([pos2(panel.left() + inset, panel.top() + 0.5), pos2(panel.right() - inset, panel.top() + 0.5)], Stroke::new(1.0, Color32::from_white_alpha(26)));
}

/// A small mark at a cell's outer edge: something more comes out of it.
fn bloom_mark(p: &Painter, ring: Ring, center: Pos2) {
    // Past the cell's name, near its clockwise end: nothing to read lies there.
    let middle = ring.to - (ring.to - ring.from) * 0.07;
    let tip = center + zones::polar(ring.outer - 1.5, middle);
    let base = ring.outer - 5.5;
    let side = 1.8 * 100.0 / ring.outer;
    let points = vec![tip, center + zones::polar(base, middle - side), center + zones::polar(base, middle + side)];
    p.add(Shape::convex_polygon(points, look::muted(), Stroke::NONE));
}

/// Where each letter of a line goes along a ring (Enzo: the text should "follow the curvature and direction of the edge"): for each letter's middle along the line, in `centers`, the
/// degrees it lies at and how far it turns, in radians. On the top half the line runs clockwise with its tops outward; on the bottom half it runs the other way with its tops inward:
/// always left to right, as far as can be from upside down.
fn arc_places(centers: &[f32], total: f32, radius: f32, middle: f32) -> Vec<(f32, f32)> {
    let top = zones::polar(1.0, middle).y <= 0.001;
    centers
        .iter()
        .map(|x| {
            let along = ((x - total / 2.0) / radius).to_degrees();
            if top {
                (middle + along, (middle + along).to_radians())
            } else {
                (middle - along, (middle - along - 180.0).to_radians())
            }
        })
        .collect()
}

/// What the wheel's "Show Orbiters" says, and how large, in the wheel's units: as long as the words need, never more than [`zones::WHEEL_SHOW`] (the longest of
/// its five languages fits at the first size; a smaller one is there for anything longer, then words cut with an ellipsis rather than out of the band).
pub(crate) fn wheel_show_text(p: &Painter) -> (String, f32, f32) {
    let ring = zones::WHEEL_SHOW;
    let radius = (ring.inner + ring.outer) / 2.0;
    let most = radius * (ring.to - ring.from).to_radians() - WHEEL_SHOW_ENDS;
    let words = tr("Show Orbiters");
    for size in [12.0, 11.0, 10.0] {
        let wide = p.layout_no_wrap(words.to_string(), look::font(size, weight::SEMIBOLD), Color32::WHITE).size().x;
        if wide + size + WHEEL_SHOW_GAP <= most {
            return (words.to_string(), size, wide + size + WHEEL_SHOW_GAP);
        }
    }
    let font = look::font(10.0, weight::SEMIBOLD);
    let cut = fit(p, words, &font, most - 10.0 - WHEEL_SHOW_GAP);
    let wide = p.layout_no_wrap(cut.clone(), font, Color32::WHITE).size().x;
    (cut, 10.0, wide + 10.0 + WHEEL_SHOW_GAP)
}
/// Between the eye and the words of the wheel's Show, and its round ends' room beyond them, in the wheel's units.
const WHEEL_SHOW_GAP: f32 = 5.0;
const WHEEL_SHOW_ENDS: f32 = 26.0;

/// The wheel's "Show Orbiters" while its ring is hidden (batch 1213): a short band bent along the top of VRChat's wheel, just off its rim as the ring's cells
/// are, round at both ends, with the eye and the words along it. The same ground, ink and eye as its Hide, which says "Hide" with the eye struck through.
fn draw_wheel_show(p: &Painter, rect: Rect, hovered: bool, pressed: bool) {
    let ring = zones::WHEEL_SHOW;
    let bounds = ring.bounds();
    let scale = rect.width() / bounds.width();
    let center = rect.min + (-bounds.min.to_vec2()) * scale;
    let (inner, outer) = (ring.inner * scale, ring.outer * scale);
    let radius = (inner + outer) / 2.0;
    let half_depth = (outer - inner) / 2.0;
    let (words, size, content) = wheel_show_text(p);
    // Its length along the band's middle, its round ends included, as an angle either side of the top.
    let half = (((content * scale + WHEEL_SHOW_ENDS * scale) / radius).to_degrees() / 2.0).min(ring.to);
    let cap = (half_depth / radius).to_degrees();
    let fill = if pressed { look::tile_down() } else if hovered { look::tile_hover() } else { look::panel() };
    // The straight of it (bent), then its round ends.
    let mut mesh = Mesh::default();
    let steps = 24u32;
    for i in 0..=steps {
        let angle = -half + cap + 2.0 * (half - cap) * i as f32 / steps as f32;
        for r in [inner, outer] {
            mesh.vertices.push(Vertex { pos: center + zones::polar(r, angle), uv: WHITE_UV, color: fill });
        }
    }
    for i in 0..steps {
        let (a, b, c, d) = (2 * i, 2 * i + 1, 2 * i + 2, 2 * i + 3);
        mesh.indices.extend_from_slice(&[a, b, c, b, d, c]);
    }
    p.add(Shape::mesh(mesh));
    for end in [-half + cap, half - cap] {
        p.circle_filled(center + zones::polar(radius, end), half_depth, fill);
    }
    // Its outline as the pills have it.
    let steps = 32;
    let along = |r: f32, t: f32| center + zones::polar(r, -half + cap + (2.0 * (half - cap)) * t);
    let mut line: Vec<Pos2> = (0..=steps).map(|i| along(outer, i as f32 / steps as f32)).collect();
    let right = center + zones::polar(radius, half - cap);
    let out_dir = zones::polar(1.0, half - cap);
    line.extend((1..steps / 2).map(|i| right + egui::emath::Rot2::from_angle(std::f32::consts::PI * i as f32 / (steps / 2) as f32) * out_dir * half_depth));
    line.extend((0..=steps).rev().map(|i| along(inner, i as f32 / steps as f32)));
    let left = center + zones::polar(radius, -half + cap);
    let in_dir = -zones::polar(1.0, -half + cap);
    line.extend((1..steps / 2).map(|i| left + egui::emath::Rot2::from_angle(std::f32::consts::PI * i as f32 / (steps / 2) as f32) * in_dir * half_depth));
    p.add(Shape::closed_line(line, Stroke::new(1.0, Color32::from_white_alpha(if hovered { 120 } else { 54 }))));
    // The eye first, then the words, along the band's middle, upright to the wheel.
    let font = look::font(size * scale, weight::SEMIBOLD);
    let eye = FontId::new(size * 1.25 * scale, orbiters_ui::fonts::icons());
    let ink = look::label();
    let mut glyphs: Vec<(String, FontId, f32)> = vec![(icons::EYE.to_string(), eye.clone(), size * scale / 2.0)];
    let start = size * scale + WHEEL_SHOW_GAP * scale;
    let letters: Vec<char> = words.chars().collect();
    let wide = |t: String| p.layout_no_wrap(t, font.clone(), Color32::WHITE).size().x;
    let edges: Vec<f32> = (0..=letters.len()).map(|i| wide(letters[..i].iter().collect())).collect();
    for (i, letter) in letters.iter().enumerate() {
        glyphs.push((letter.to_string(), font.clone(), start + (edges[i] + edges[i + 1]) / 2.0));
    }
    let total = start + edges.last().copied().unwrap_or(0.0);
    let centers: Vec<f32> = glyphs.iter().map(|g| g.2).collect();
    for ((glyph, font, _), (degrees, turn)) in glyphs.into_iter().zip(arc_places(&centers, total, radius, 0.0)) {
        if glyph.trim().is_empty() {
            continue;
        }
        let galley = p.layout_no_wrap(glyph, font, ink);
        let half = galley.size() / 2.0;
        let (sin, cos) = turn.sin_cos();
        let corner = center + zones::polar(radius, degrees) - vec2(half.x * cos - half.y * sin, half.x * sin + half.y * cos);
        p.add(egui::epaint::TextShape::new(corner, galley, ink).with_angle(turn));
    }
}

/// A line of words bent along a ring, centred on the angle `middle`, its letters' middles at `radius`.
#[allow(clippy::too_many_arguments)]
fn curved(p: &Painter, center: Pos2, radius: f32, middle: f32, s: &str, size: f32, w: f32, color: Color32, shadow: bool) {
    let font = look::font(size, w);
    let wide = |t: String| p.layout_no_wrap(t, font.clone(), Color32::WHITE).size().x;
    let letters: Vec<char> = s.chars().collect();
    // Measured as a whole up to each letter, so that what fits closer stays closer.
    let edges: Vec<f32> = (0..=letters.len()).map(|i| wide(letters[..i].iter().collect())).collect();
    let centers: Vec<f32> = edges.windows(2).map(|e| (e[0] + e[1]) / 2.0).collect();
    let total = edges.last().copied().unwrap_or(0.0);
    for (letter, (degrees, turn)) in letters.iter().zip(arc_places(&centers, total, radius, middle)) {
        if letter.is_whitespace() {
            continue;
        }
        let galley = p.layout_no_wrap(letter.to_string(), font.clone(), color);
        let half = galley.size() / 2.0;
        let (sin, cos) = turn.sin_cos();
        let corner = center + zones::polar(radius, degrees) - vec2(half.x * cos - half.y * sin, half.x * sin + half.y * cos);
        if shadow {
            let dark = p.layout_no_wrap(letter.to_string(), font.clone(), Color32::from_black_alpha(140));
            p.add(egui::epaint::TextShape::new(corner + vec2(0.0, 1.0), dark, Color32::from_black_alpha(140)).with_angle(turn));
        }
        p.add(egui::epaint::TextShape::new(corner, galley, color).with_angle(turn));
    }
}

/// What the disc over VRChat's wheel says: the tool pointed at, with its colour and in a line what it does; what a 3D picture waits for; or only whose it is.
fn draw_hub(p: &Painter, c: Pos2, across: f32, facts: &Facts) {
    let wrapped = |p: &Painter, top: f32, words: &str, size: f32, w: f32, ink: Color32, rows: usize, room: f32| -> f32 {
        let mut job = egui::text::LayoutJob::simple(words.to_string(), look::font(size, w), ink, room);
        job.wrap.max_rows = rows;
        job.wrap.overflow_character = Some('\u{2026}');
        job.halign = egui::Align::Center;
        let galley = p.layout_job(job);
        let high = galley.size().y;
        p.galley(pos2(c.x, top), galley, ink);
        high
    };
    let room = across * 0.74;
    if let (Some(wait), None) = (facts.picture_wait, facts.pointed) {
        let _ = wait;
        widgets::icon(p, c - vec2(0.0, 32.0), icons::CAMERA, 34.0, theme::mix(tool_tint(Action::Pictures), Color32::WHITE, 0.3));
        let of = if facts.picture_mode == Some(PhotoMode::People) { tr("3D picture of people") } else { tr("3D picture of this world") };
        let high = wrapped(p, c.y - 6.0, of, 14.0, weight::BOLD, Color32::WHITE, 2, room);
        wrapped(p, c.y - 2.0 + high, tr("waits for the camera"), 12.0, weight::MEDIUM, look::label(), 1, room);
        return;
    }
    let Some((first, second)) = facts.pointed.and_then(|a| caption(a, facts)) else {
        // Whose it is, and no more.
        widgets::icon(p, c, icons::N4N0_MARK, 40.0, Color32::from_white_alpha(60));
        return;
    };
    let action = facts.pointed.unwrap_or(Action::Idle);
    if let (Action::PlayPause, Some(id)) = (action, facts.art) {
        let art = Rect::from_center_size(c - vec2(0.0, 44.0), Vec2::splat(52.0));
        keep_colour(p, art);
        p.add(RectShape::filled(art, look::radius(8.0), Color32::WHITE).with_texture(id, cover_uv(art.size())));
    } else if let Some(icon) = hub_icon(action) {
        widgets::icon(p, c - vec2(0.0, 44.0), icon, 40.0, part_ink(action));
    }
    let high = wrapped(p, c.y - 14.0, &first, 15.0, weight::BOLD, Color32::WHITE, 2, room);
    wrapped(p, c.y - 11.0 + high, &second, 11.5, weight::MEDIUM, look::label(), if high > 24.0 { 2 } else { 3 }, room);
}

/// The icon of what the disc says.
fn hub_icon(action: Action) -> Option<&'static str> {
    Some(match action {
        Action::Worlds => icons::GLOBE_HEMISPHERE_WEST,
        Action::Page(Target::YouTube) => icons::YOUTUBE_LOGO,
        Action::Page(Target::Instances) => icons::CLOCK,
        Action::Pictures => icons::IMAGES,
        Action::All => icons::SQUARES_FOUR,
        Action::PlayPause => icons::MUSIC_NOTES,
        Action::Previous => icons::SKIP_BACK,
        Action::Next => icons::SKIP_FORWARD,
        Action::Picture(PhotoMode::People) => icons::USERS,
        Action::Picture(PhotoMode::World) => icons::IMAGE,
        Action::Record | Action::StopRecording => icons::RECORD,
        _ => return None,
    })
}

/// How large a cell's name is.
const CELL_WORDS: f32 = 13.5;

/// Where a cell's icon lies on its axis, and how large: between the key at its inner edge and its name at its outer.
fn cell_icon(ring: Ring, center: Pos2) -> (Pos2, f32) {
    (center + zones::polar(ring.inner + 30.0, ring.middle()), 32.0)
}

/// 3D, on an icon's lower corner: the name lies the other way.
fn corner_badge(p: &Painter, icon_at: Pos2, icon_size: f32) {
    let b = Rect::from_center_size(icon_at + vec2(icon_size * 0.46, icon_size * 0.26), vec2(23.0, 15.0));
    p.tile_filled(b.expand(1.5), look::radius(5.5), look::cell_far());
    p.tile_filled(b, look::radius(4.5), look::accent());
    text(p, b.center(), Align2::CENTER_CENTER, "3D", 10.0, weight::BOLD, look::on_accent());
}

/// The colour of a part's icon: its tool's, from All tools, the eye finds it by; the name stays white.
/// What a lit cell of the ring takes on: its own tool's colour; the accent for what has none, and in the retro look.
fn cell_tint(action: Action) -> Color32 {
    let tint = tool_tint(action);
    if look::retro() || tint == theme::mark() { look::accent() } else { tint }
}

fn part_ink(action: Action) -> Color32 {
    theme::mix(tool_tint(action), Color32::WHITE, 0.3)
}

/// The number key that picks a cell, quiet, on its axis at the cell's inner edge: always in the same place, the first thing past the wheel.
fn digit(p: &Painter, zone: Zone, ring: Ring, center: Pos2) {
    let Some(n) = key_of(zone) else { return };
    let at = center + zones::polar(ring.inner + 9.5, ring.middle());
    let cap = Rect::from_center_size(at, Vec2::splat(15.0));
    p.tile_stroke(cap, look::radius(4.0), Stroke::new(1.0, Color32::from_white_alpha(70)), egui::StrokeKind::Inside);
    text(p, at, Align2::CENTER_CENTER, n, 11.0, weight::SEMIBOLD, Color32::from_white_alpha(190));
}

/// The key that picks a part of the wheel.
pub fn key_of(zone: Zone) -> Option<&'static str> {
    Some(match zone {
        Zone::WheelWorlds => "1",
        Zone::WheelYouTube => "2",
        Zone::WheelPlaying => "3",
        Zone::WheelAll => "4",
        Zone::WheelInstances => "5",
        Zone::WheelPictures => "6",
        Zone::BloomPeople => "7",
        Zone::BloomWorld => "8",
        _ => return None,
    })
}


#[cfg(test)]
thread_local! {
    /// Armed by a test: whether the style's lock was free where the pixel work of [`finish_picture`] begins, noted there.
    static FINISH_GATE: std::cell::Cell<Option<Option<bool>>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_extra;

/// The OSC-off line's places for the flows' tests (batch 1227 round 7).
#[cfg(test)]
pub(crate) fn osc_caption_for_test(zone: Zone, facts: &Facts) -> Option<(String, String)> {
    words::osc_caption(zone, facts)
}

/// What the caption of `zone` says whole, nothing pointed at.
#[cfg(test)]
pub(crate) fn caption_words_for_test(zone: Zone, facts: &Facts) -> Option<(String, String)> {
    words::caption_words(zone, facts, None)
}

#[cfg(test)]
pub(crate) fn status_now_for_test(facts: &Facts) -> Option<(String, String)> {
    words::status_now(facts)
}
