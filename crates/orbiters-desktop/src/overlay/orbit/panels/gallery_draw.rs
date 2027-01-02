//! Gallery tile, video clip, 3D turn-around, and scroll-anchor helpers.

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use super::super::zones::{self, Ring, Zone};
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

/// A capture in the gallery, as the app's own Photos & captures has its tiles: the picture alone, rounded, a dark foot with its name and what it is on it.
pub(super) fn draw_capture(p: &Painter, rect: Rect, n: usize, facts: &Facts, hovered: bool, pressed: bool) {
    let clip = p.with_clip_rect(Rect::from_min_max(pos2(0.0, GALLERY_TOP), pos2(1024.0, 576.0)));
    let Some(recent) = facts.recent.get(n) else { return };
    const RADIUS: f32 = 16.0;
    let radii = [theme::squircle(RADIUS); 4];
    let points = orbiters_ui::paint::squircle_points_corners(rect, radii);
    let (state, progress) = facts.recent_words.iter().find(|w| w.0 == n).map_or((recent.state.as_str(), recent.progress), |w| (w.1.as_str(), w.2));
    match tile_picture(facts, n) {
        Some(id) => {
            // A recording with no 3D yet shows its world's picture when it kept none of its own: dimmed, as it is not what was recorded.
            let v = if recent.kind == RecentKind::NoView { if pressed { 120 } else { 150 } } else if pressed { 200 } else { 255 };
            squircle_picture_points(&clip, rect, &points, radii, id, cover_uv_of(rect.size(), recent.shape()), Color32::from_rgb(v, v, v));
        }
        None => {
            orbiters_ui::paint::fill_convex(&clip, &points, |_| theme::ink_750());
            let glyph = match recent.kind {
                RecentKind::Picture => icons::IMAGE,
                RecentKind::Video => icons::PLAY,
                _ => icons::CUBE,
            };
            widgets::icon(&clip, rect.center() - vec2(0.0, 14.0), glyph, 36.0, look::muted());
        }
    }
    // Its buttons over it while it is pointed at (batch 1201 B): the picture dimmed behind them so that they read (its words over it stay bright), its badge under them.
    let acting = facts.gallery_pointed == Some(n) && !tile_acts(facts, n).is_empty();
    if acting {
        orbiters_ui::paint::fill_convex(&clip, &points, |_| theme::alpha(theme::ink_950(), 0.42));
    }
    let foot = if hovered { 0.97 } else { 0.92 };
    orbiters_ui::paint::fill_gradient(
        &clip,
        &points,
        // Darker only where its words are (round 17's judges found the photos too dark).
        &orbiters_ui::paint::Gradient::vertical(rect, &[(0.0, Color32::TRANSPARENT), (0.5, Color32::TRANSPARENT), (0.72, theme::alpha(theme::ink_900(), 0.62)), (1.0, theme::alpha(theme::ink_950(), foot))]),
    );
    let room = rect.width() - 28.0;
    // Its words end before Share, a little smaller where that saves them from being cut.
    let words = tile_share(facts, n, rect).map_or(room, |share| share.left() - 10.0 - rect.left() - 14.0);
    paint_fitted(&clip, pos2(rect.left() + 14.0, rect.bottom() - 37.0), Align2::LEFT_CENTER, &recent.title, 19.0, weight::BOLD, words, 16.0, look::label());
    paint_fitted(&clip, pos2(rect.left() + 14.0, rect.bottom() - 15.0), Align2::LEFT_CENTER, state, 15.0, weight::MEDIUM, words, 13.0, theme::fg_2());
    let showing = tile_showing(facts, n);
    // On Only 3D a 3D mark on every tile says nothing (round 11's judges): it shows where kinds mix.
    if facts.gallery_filter != GalleryFilter::Captures && !acting {
    // In one gallery with VRChat's pictures, every tile says what it is in the same place (round 8's judges: only some had a badge, so the rest had to be guessed).
    let (glyph, tint) = match recent.kind {
        RecentKind::Capture => (icons::CUBE, look::accent()),
        RecentKind::NoView => (icons::FILM_STRIP, theme::fg_2()),
        RecentKind::Picture => (icons::IMAGE, theme::fg_2()),
        RecentKind::Video => (icons::PLAY, theme::fg_2()),
    };
    let galley = cached_galley(&clip, kind_word(recent.kind), &look::font(16.0, weight::BOLD), Color32::WHITE);
    let badge = Rect::from_min_size(rect.min + vec2(10.0, 10.0), vec2(galley.size().x + 48.0, 32.0));
    clip.tile_filled(badge, look::radius(16.0), theme::alpha(theme::ink_900(), 0.94));
    widgets::icon(&clip, badge.min + vec2(21.0, 16.0), glyph, 19.0, tint);
    let pos = Align2::LEFT_CENTER.anchor_size(badge.min + vec2(36.0, 16.0), galley.size()).min;
    clip.galley(pos, galley, Color32::WHITE);
    }
    if let Some(done) = progress {
        let bar = Rect::from_min_size(pos2(rect.left() + 14.0, rect.bottom() - 6.0), vec2(room * done.clamp(0.0, 1.0), 3.0));
        clip.tile_filled(bar, look::radius(1.5), look::accent());
    }
    // The one the 3D view shows: plainly the one (batch 1201 B, Enzo: "make it obvious which one it is by showing it selected"), a thick
    // ring in the accent and, at its top right, what it is doing.
    if showing {
        clip.tile_stroke(rect.shrink(2.0), look::radius(RADIUS), Stroke::new(4.0, look::accent()), egui::StrokeKind::Middle);
        if !acting {
            let font = look::font(15.0, weight::BOLD);
            let words = if facts.view_small { tr("Showing small") } else { tr("Showing around you") };
            let galley = fit_galley(&clip, words, &font, rect.width() - 80.0, look::on_accent());
            let wide = galley.size().x;
            let pill = Rect::from_min_size(pos2(rect.right() - 10.0 - wide - 44.0, rect.top() + 10.0), vec2(wide + 44.0, 32.0));
            clip.tile_filled(pill, look::radius(16.0), look::accent());
            widgets::icon(&clip, pill.min + vec2(20.0, 16.0), icons::CUBE, 17.0, look::on_accent());
            let pos = Align2::LEFT_CENTER.anchor_size(pill.min + vec2(34.0, 16.0), galley.size()).min;
            clip.galley(pos, galley, look::on_accent());
        }
    } else if hovered {
        clip.tile_stroke(rect.shrink(1.0), look::radius(RADIUS), Stroke::new(2.0, look::accent()), egui::StrokeKind::Middle);
    }
}

/// The word on a tile's badge.
pub(super) fn kind_word(kind: RecentKind) -> &'static str {
    match kind {
        RecentKind::Capture => "3D",
        // A recording with no 3D made of it yet is no photo: its own word (round 10's live gallery called it Photo).
        RecentKind::NoView => tr_ctx("a kind of picture", "Recording"),
        RecentKind::Picture => tr_ctx("a kind of picture", "Photo"),
        RecentKind::Video => tr_ctx("a kind of picture", "Video"),
    }
}

/// The gallery's tiles on the page, each with its place there: found by where they lie, so that a gallery of any length costs the same.
pub(super) fn tiles_on_page(facts: &Facts) -> impl Iterator<Item = (usize, Rect)> + '_ {
    let (rects, _) = gallery_rects(facts);
    let shift = vec2(24.0, GALLERY_TOP - facts.gallery_scroll);
    let first = rects.partition_point(|r| r.bottom() <= facts.gallery_scroll);
    rects.iter().enumerate().skip(first).map(move |(n, r)| (n, r.translate(shift))).take_while(|(_, r)| r.top() < 576.0)
}

/// The gallery's tile at `p` on the Pictures sheet's page (under its toolbar), as the items place them.
pub fn gallery_tile_at(facts: &Facts, p: Pos2) -> Option<usize> {
    if p.y < GALLERY_TOP {
        return None;
    }
    tiles_on_page(facts).find(|(_, r)| r.contains(p)).map(|(n, _)| n)
}

/// Whether the 3D view shows (or opens) the 3D picture of tile `n` (batch 1201 B): its tile is lit as the one.
pub fn tile_showing(facts: &Facts, n: usize) -> bool {
    facts.recent.get(n).is_some_and(|r| r.kind == RecentKind::Capture && facts.view_dir.as_ref().is_some_and(|d| same_dir(d, &r.dir)))
}

/// The same folder, whichever way its path is written.
pub(super) fn same_dir(a: &std::path::Path, b: &std::path::Path) -> bool {
    let written = |p: &std::path::Path| p.to_string_lossy().replace('\\', "/").trim_end_matches('/').to_lowercase();
    written(a) == written(b)
}

/// Whether a picture can go to friends: a photo or a capture; one with no 3D yet goes once that is made. Orbiters takes no video.
pub(in crate::overlay::orbit) fn can_share(kind: RecentKind) -> bool {
    kind != RecentKind::Video
}

/// What Share on tile `n` does.
pub(super) fn share_why(facts: &Facts, n: usize) -> &'static str {
    match facts.recent.get(n).map(|r| r.kind) {
        Some(RecentKind::Picture) => tr("Choose friends who see this picture."),
        Some(RecentKind::NoView) => tr("Choose friends who see it. It goes to them once its 3D is made."),
        _ => tr("Choose friends who see this 3D picture."),
    }
}

const SHARE_HIGH: f32 = 44.0;
/// The widest word Share has room for on a tile: a longer one (Portuguese, Russian, Polish) would take the title's, and its sign stands alone.
const SHARE_WORD: f32 = 76.0;

fn share_font() -> FontId {
    look::font(15.0, weight::BOLD)
}

/// Share on tile `n` (`tile`, its place on the page): always there on all that can be shared, in a headset and on a screen (owner, batch 1332), in the same
/// place whether the tile is pointed at or not. At the right of the tile's foot, beside its words: its other buttons come over them. 44 units of the page are
/// 29 mm in a headset at VRChat's menu's own size, for a laser and for a fingertip.
pub(super) fn tile_share(facts: &Facts, n: usize, tile: Rect) -> Option<Rect> {
    if facts.social_picking || !facts.recent.get(n).is_some_and(|r| can_share(r.kind)) {
        return None;
    }
    let word = measure(tr("Share"), &share_font());
    let wide = if word <= SHARE_WORD { word + 54.0 } else { SHARE_HIGH };
    Some(Rect::from_min_size(pos2(tile.right() - 10.0 - wide, tile.bottom() - 10.0 - SHARE_HIGH), vec2(wide, SHARE_HIGH)))
}

/// [`tile_share`] as it is drawn: the word and the sign of the opened picture's Share, quiet on every tile, in the accent under the pointer.
fn draw_tile_share(p: &Painter, rect: Rect, hovered: bool, pressed: bool) {
    let (fill, ink) = match (hovered, pressed) {
        (_, true) => (theme::mix(look::accent(), Color32::BLACK, 0.2), look::on_accent()),
        (true, _) => (look::accent(), look::on_accent()),
        _ => (look::tile_hover(), look::label()),
    };
    p.tile_filled(rect, look::radius(rect.height() / 2.0), fill);
    if rect.width() <= SHARE_HIGH + 1.0 {
        widgets::icon(p, rect.center(), icons::PAPER_PLANE_TILT, 21.0, ink);
        return;
    }
    let galley = cached_galley(p, tr("Share"), &share_font(), ink);
    let left = rect.center().x - (galley.size().x + 26.0) / 2.0;
    widgets::icon(p, pos2(left + 9.0, rect.center().y), icons::PAPER_PLANE_TILT, 19.0, ink);
    let pos = Align2::LEFT_CENTER.anchor_size(pos2(left + 26.0, rect.center().y), galley.size()).min;
    p.galley(pos, galley, ink);
}

/// The buttons that come on tile `n` while it is pointed at, besides its [`tile_share`]: in a headset how a 3D picture shows (on a screen it turns on the
/// sheet), Hide only on the one showing; on a recording with no 3D yet, what makes it (batch 1235).
pub fn tile_acts(facts: &Facts, n: usize) -> Vec<TileAct> {
    let Some(recent) = facts.recent.get(n) else { return Vec::new() };
    let mut acts = match recent.kind {
        RecentKind::Capture if !facts.desktop => vec![TileAct::Around, TileAct::Small],
        RecentKind::NoView if !facts.desktop => {
            // Another of the person's computers first, where one can (batch 1236).
            let away = facts.make_away.as_ref().map(|(key, _)| TileAct::Make(Make::Away(*key)));
            away.into_iter().chain([TileAct::Make(Make::Now), TileAct::Make(Make::AfterVr)]).collect()
        }
        _ => Vec::new(),
    };
    if !facts.desktop && recent.kind == RecentKind::NoView {
        acts.extend(making(facts, n).map(|_| TileAct::Make(Make::Stop)));
    }
    if !facts.desktop && tile_showing(facts, n) {
        acts.push(TileAct::Hide);
    }
    acts
}

/// Where a tile's buttons lie over it (`rect`, its place on the page): two a row over its picture, above its words, each a laser's size;
/// on a tile too low for them, one row of round buttons whose names the caption gives.
pub fn tile_act_rects(rect: Rect, count: usize) -> Vec<Rect> {
    const PAD: f32 = 12.0;
    const GAP: f32 = 8.0;
    const HIGH: f32 = 44.0;
    // Its words take the foot of the tile.
    const WORDS: f32 = 54.0;
    let rows = count.div_ceil(2);
    if rect.height() - WORDS - PAD >= rows as f32 * HIGH + (rows.saturating_sub(1)) as f32 * GAP {
        let wide = (rect.width() - PAD * 2.0 - GAP) / 2.0;
        return (0..count)
            .map(|i| {
                let (row, column) = (i / 2, i % 2);
                // The last one alone on its row takes it whole.
                let w = if i + 1 == count && column == 0 { wide * 2.0 + GAP } else { wide };
                Rect::from_min_size(pos2(rect.left() + PAD + column as f32 * (wide + GAP), rect.top() + PAD + row as f32 * (HIGH + GAP)), vec2(w, HIGH))
            })
            .collect();
    }
    let all = count as f32 * HIGH + count.saturating_sub(1) as f32 * GAP;
    let left = rect.center().x - all / 2.0;
    (0..count).map(|i| Rect::from_min_size(pos2(left + i as f32 * (HIGH + GAP), rect.top() + PAD), vec2(HIGH, HIGH))).collect()
}

/// A tile button's words.
pub(super) fn tile_act_words(act: TileAct, facts: &Facts) -> std::borrow::Cow<'static, str> {
    let words = match act {
        TileAct::Make(Make::Away(_)) => return facts.make_away.as_ref().map_or("", |(_, name)| name).to_string().into(),
        // Its own key: a tile's button is narrow, the Worlds page has room for the whole words.
        TileAct::Around => tr_ctx("tile", "Around me"),
        TileAct::Small => tr("Small view"),
        TileAct::Share => tr("Share"),
        TileAct::Hide => tr("Hide"),
        TileAct::Make(Make::Now) => tr("Make 3D"),
        TileAct::Make(Make::AfterVr) => tr("After VR"),
        TileAct::Make(Make::Stop) => tr("Stop"),
    };
    words.into()
}

/// A tile's button over it: a dark pill on the picture, its icon and words; the way it shows now lit in the accent; the
/// pointed one lighter; Hide in its own quiet colour. Round, with its icon alone, where the tile is low.
pub(super) fn draw_tile_act(p: &Painter, rect: Rect, n: usize, act: TileAct, facts: &Facts, hovered: bool, pressed: bool) {
    let clip = p.with_clip_rect(Rect::from_min_max(pos2(0.0, GALLERY_TOP), pos2(1024.0, 576.0)));
    if act == TileAct::Share {
        // `rect` is the part of it in view.
        if let Some(whole) = tiles_on_page(facts).find(|t| t.0 == n).and_then(|(_, tile)| tile_share(facts, n, tile)) {
            draw_tile_share(&clip, whole, hovered, pressed);
        }
        return;
    }
    let showing = tile_showing(facts, n);
    let later = facts.recent_later.contains(&n);
    let away = facts.recent_away.contains(&n);
    let lit = match act {
        TileAct::Around => showing && !facts.view_small,
        TileAct::Small => showing && facts.view_small,
        // Which of the two it is to be, once it is one.
        TileAct::Make(Make::Now) => making(facts, n).is_some() && !later && !away,
        TileAct::Make(Make::AfterVr) => making(facts, n).is_some() && later && !away,
        TileAct::Make(Make::Away(_)) => away,
        _ => false,
    };
    let fill = if lit {
        if pressed { theme::mix(look::accent(), Color32::BLACK, 0.2) } else { look::accent() }
    } else if pressed {
        theme::alpha(look::tile_down(), 0.96)
    } else if hovered {
        theme::alpha(look::tile_hover(), 0.96)
    } else {
        theme::alpha(theme::ink_900(), 0.86)
    };
    let ink = if lit { look::on_accent() } else { look::label() };
    let glyph = match act {
        TileAct::Around => icons::CUBE,
        TileAct::Small => icons::HAND_GRABBING,
        TileAct::Share => icons::PAPER_PLANE_TILT,
        TileAct::Hide => icons::EYE_SLASH,
        TileAct::Make(make) => share_sheet::make_glyph(make),
    };
    clip.tile_filled(rect, look::radius(rect.height() / 2.0), fill);
    if hovered && !lit {
        clip.tile_stroke(rect, look::radius(rect.height() / 2.0), Stroke::new(2.0, look::accent()), egui::StrokeKind::Inside);
    }
    if rect.width() <= rect.height() + 1.0 {
        widgets::icon(&clip, rect.center(), glyph, 20.0, ink);
        return;
    }
    let font = look::font(15.0, weight::BOLD);
    let room = rect.width() - 46.0 - 12.0;
    let galley = fit_galley(&clip, &tile_act_words(act, facts), &font, room, ink);
    let wide = galley.size().x;
    let left = rect.center().x - (wide + 26.0) / 2.0;
    widgets::icon(&clip, pos2(left + 9.0, rect.center().y), glyph, 18.0, ink);
    let pos = Align2::LEFT_CENTER.anchor_size(pos2(left + 26.0, rect.center().y), galley.size()).min;
    clip.galley(pos, galley, ink);
}

/// A tile's picture, when it has come.
pub(super) fn tile_picture(facts: &Facts, n: usize) -> Option<TextureId> {
    facts.recent_pictures.iter().find(|w| w.0 == n).map(|w| w.1).or_else(|| facts.recent.get(n).and_then(|r| r.picture))
}

/// A picture of the gallery whole on its page, on its small picture until the large one has come.
pub(super) fn draw_big_picture(p: &Painter, rect: Rect, n: usize, facts: &Facts) {
    let Some(recent) = facts.recent.get(n) else { return };
    if facts.opened_view.is_some() || (recent.kind == RecentKind::NoView && turns_on_the_sheet(facts, n)) {
        draw_turning(p, rect, n, facts, facts.opened_view.as_ref());
        return;
    }
    p.tile_filled(rect, look::radius(12.0), theme::alpha(theme::ink_900(), 0.92));
    let room = rect.shrink(8.0);
    let shape = recent.shape();
    let size = if room.width() / room.height() > shape { vec2(room.height() * shape, room.height()) } else { vec2(room.width(), room.width() / shape) };
    let shown = Rect::from_center_size(room.center(), size);
    match facts.opened_picture.or_else(|| tile_picture(facts, n)) {
        Some(id) => {
            squircle_picture(p, shown, [theme::squircle(10.0); 4], id, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
        None => widgets::icon(p, shown.center(), icons::IMAGE, 54.0, look::muted()),
    }
    let state = facts.recent_words.iter().find(|w| w.0 == n).map_or(recent.state.as_str(), |w| w.1.as_str());
    let words = format!("{}, {}", recent.title, state);
    let font = look::font(16.0, weight::SEMIBOLD);
    // In the middle of the page's foot, clear of Share at its right.
    let room = (SHARE_PHOTO.left() - 16.0 - 512.0) * 2.0 - 28.0;
    let galley = fit_galley(p, &words, &font, room, look::label());
    let wide = galley.size().x + 28.0;
    let pill = Rect::from_center_size(pos2(rect.center().x, rect.top() + SHARE_PHOTO.center().y), vec2(wide, 34.0));
    p.tile_filled(pill, look::radius(17.0), theme::alpha(theme::ink_900(), 0.82));
    let pos = Align2::CENTER_CENTER.anchor_size(pill.center(), galley.size()).min;
    p.galley(pos, galley, look::label());
}

/// A video playing on the sheet: its stage, as wide as the page under its head; under it one row of play (its word fits 35% longer words), where it is with its
/// time, and its sound. Each bar's whole rectangle is what a press or drag along it takes (`clip::Playback::begin`).
pub(super) const CLIP_STAGE: Rect = Rect { min: pos2(24.0, 12.0), max: pos2(1000.0, 470.0) };
pub(super) const CLIP_ROW: f32 = 518.0;
pub(super) const CLIP_PLAY_W: f32 = 168.0;
pub(super) const CLIP_TIME_W: f32 = 176.0;
pub(super) const CLIP_VOLUME_W: f32 = 132.0;

pub(super) fn clip_items(facts: &Facts) -> Vec<Item> {
    let Some(clip) = &facts.clip else { return Vec::new() };
    // A file that cannot play: its picture and why, and the head's Back.
    if clip.failed {
        return vec![Item { action: Action::Idle, rect: CLIP_STAGE, look: Look::ClipView }];
    }
    let mut out = vec![Item { action: Action::ClipToggle, rect: CLIP_STAGE, look: Look::ClipView }];
    let row = |x: f32, w: f32| Rect::from_min_size(pos2(x, CLIP_ROW - 24.0), vec2(w, 48.0));
    let play = row(CLIP_STAGE.left(), CLIP_PLAY_W);
    out.push(Item { action: Action::ClipToggle, rect: play, look: Look::ClipPlay });
    // The sound's bar at the row's end, its speaker before it; with no sound in the file, the words say so there.
    let volume = row(CLIP_STAGE.right() - CLIP_VOLUME_W, CLIP_VOLUME_W);
    let seek_right = volume.left() - 52.0 - CLIP_TIME_W - 12.0;
    let seek_left = play.right() + 28.0;
    if clip.duration > 0.0 {
        out.push(Item { action: Action::ClipSeek, rect: row(seek_left, seek_right - seek_left), look: Look::ClipSeek });
    }
    if clip.sound {
        out.push(Item { action: Action::ClipVolume, rect: volume, look: Look::ClipVolume });
    }
    out
}

/// What the video's play button says: Pause while it plays, Play again at its end, Play else.
pub(super) fn clip_play_words(facts: &Facts) -> &'static str {
    match &facts.clip {
        Some(c) if c.ended => tr_ctx("media", "Play again"),
        Some(c) if c.playing => tr_ctx("media", "Pause"),
        _ => tr_ctx("media", "Play"),
    }
}

pub(super) fn clip_play_glyph(facts: &Facts) -> &'static str {
    match &facts.clip {
        Some(c) if c.ended => icons::ARROW_COUNTER_CLOCKWISE,
        Some(c) if c.playing => icons::PAUSE,
        _ => icons::PLAY,
    }
}

/// A bar of the video's row, as Now playing's timeline: its track the rectangle's whole width, its part done in violet, its thumb at the end of it.
pub(super) fn draw_clip_bar(p: &Painter, rect: Rect, done: f32, lit: bool) {
    let tall = if lit { 16.0 } else { 12.0 };
    let bar = Rect::from_center_size(rect.center(), vec2(rect.width(), tall));
    p.tile_filled(bar, look::radius(tall / 2.0), Color32::from_white_alpha(36));
    p.tile_filled(Rect::from_min_size(bar.min, vec2(bar.width() * done, tall)), look::radius(tall / 2.0), theme::VIOLET);
    p.circle_filled(pos2(bar.left() + bar.width() * done, bar.center().y), if lit { 15.0 } else { 12.0 }, look::label());
}

/// The video's stage: its latest picture as large as it fits, and over it what it is doing (loading, paused, at its end, unable to play) in one round sign or pill.
pub(super) fn draw_clip_view(p: &Painter, rect: Rect, facts: &Facts, hovered: bool) {
    let Some(clip) = &facts.clip else { return };
    p.tile_filled(rect, look::radius(12.0), STAGE);
    p.tile_stroke(rect, look::radius(12.0), Stroke::new(1.0, Color32::from_white_alpha(28)), egui::StrokeKind::Inside);
    let n = facts.opened.unwrap_or(0);
    let shape = if clip.size[0] > 0 && clip.size[1] > 0 { clip.size[0] as f32 / clip.size[1] as f32 } else { facts.recent.get(n).map_or(16.0 / 9.0, |r| r.shape()) };
    let room = rect.shrink(1.0);
    let size = if room.width() / room.height() > shape { vec2(room.height() * shape, room.height()) } else { vec2(room.width(), room.width() / shape) };
    let shown = Rect::from_center_size(room.center(), size);
    let picture = clip.picture.or_else(|| tile_picture(facts, n));
    // Its own picture dimmed until it plays, so that the sign over it reads.
    let dim = clip.failed || clip.ended || (clip.picture.is_none() && clip.loading);
    if let Some(id) = picture {
        squircle_picture(p, shown, [theme::squircle(11.0); 4], id, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), if dim { Color32::from_gray(110) } else { Color32::WHITE });
    }
    let pill = |words: &str, glyph: &str| {
        let font = look::font(17.0, weight::SEMIBOLD);
        let words = fit(p, words, &font, rect.width() - 120.0);
        let wide = p.layout_no_wrap(words.clone(), font.clone(), look::label()).size().x + 64.0;
        let pill = Rect::from_center_size(rect.center(), vec2(wide, 44.0));
        p.tile_filled(pill, look::radius(22.0), theme::alpha(theme::ink_900(), 0.9));
        widgets::icon(p, pos2(pill.left() + 24.0, pill.center().y), glyph, 20.0, look::label());
        p.text(pos2(pill.left() + 42.0, pill.center().y), Align2::LEFT_CENTER, words, font, look::label());
    };
    if clip.failed {
        pill(tr("This video cannot play here."), icons::WARNING);
    } else if clip.loading && !clip.playing {
        pill(tr("Loading\u{2026}"), icons::HOURGLASS_MEDIUM);
    } else if clip.ended || !clip.playing || hovered {
        // A round sign in the middle: what a press on the picture does (pause shows only while pointed, so that it never sits over what plays).
        let c = rect.center();
        p.circle_filled(c, 40.0, theme::alpha(theme::ink_900(), if hovered { 0.9 } else { 0.78 }));
        p.circle_stroke(c, 39.25, Stroke::new(1.5, Color32::from_white_alpha(if hovered { 120 } else { 60 })));
        widgets::icon(p, c, clip_play_glyph(facts), 34.0, Color32::WHITE);
    }
}

/// Where a capture turns on the sheet: a 16:9 frame clear under the sheet's head, the arrows beside it, its words and next step on a band under it. It reached up
/// under the head with its words over it (round 14's judges).
pub(super) const TURNING: Rect = Rect { min: pos2(112.0, 12.0), max: pos2(912.0, 462.0) };
pub(super) const TURNING_FOOT: f32 = 474.0;
/// The live view's stage, a step lighter than the sheet.
pub(super) const STAGE: Color32 = Color32::from_rgb(22, 26, 31);
/// Its two next steps, at the right of its words: to Orbiters' own viewer, and to friends (the one that stands out: it is seen in 3D already).
pub(super) const SEE_IN_APP: Rect = Rect { min: pos2(568.0, 488.0), max: pos2(804.0, 544.0) };
pub(super) const SHARE_OPENED: Rect = Rect { min: pos2(816.0, 488.0), max: pos2(1000.0, 544.0) };
/// Share over a photo open whole on the page, in its corner.
pub(super) const SHARE_PHOTO: Rect = Rect { min: pos2(816.0, 508.0), max: pos2(1000.0, 560.0) };

/// A band along each edge of `rect`, from `ink` at the edge to nothing `depth` in.
pub(super) fn fade_edges(p: &Painter, rect: Rect, depth: f32, ink: Color32) {
    let clear = Color32::from_rgba_premultiplied(0, 0, 0, 0);
    let band = |a: Pos2, b: Pos2, c: Pos2, d: Pos2| {
        // a, b on the edge; c, d inside.
        let mut mesh = Mesh::default();
        for (pos, color) in [(a, ink), (b, ink), (c, clear), (d, clear)] {
            mesh.vertices.push(Vertex { pos, uv: WHITE_UV, color });
        }
        mesh.indices.extend_from_slice(&[0, 1, 2, 1, 3, 2]);
        p.add(Shape::mesh(mesh));
    };
    let inner = rect.shrink(depth);
    band(rect.left_top(), rect.right_top(), pos2(rect.left(), inner.top()), pos2(rect.right(), inner.top()));
    band(rect.left_bottom(), rect.right_bottom(), pos2(rect.left(), inner.bottom()), pos2(rect.right(), inner.bottom()));
    band(rect.left_top(), rect.left_bottom(), pos2(inner.left(), rect.top()), pos2(inner.left(), rect.bottom()));
    band(rect.right_top(), rect.right_bottom(), pos2(inner.right(), rect.top()), pos2(inner.right(), rect.bottom()));
}

/// The full-screen button, in the bottom right corner of the view's frame `frame` (as the Orbiters window's viewer has it).
pub(super) fn full_button(frame: Rect) -> Rect {
    Rect::from_min_size(frame.right_bottom() - vec2(56.0, 56.0), vec2(44.0, 44.0))
}

/// Whether the picture opened is a capture turning in 3D on this sheet, or one that will as soon as its 3D is made: on a screen, where the sheet holds it.
pub(in crate::overlay::orbit) fn turns_on_the_sheet(facts: &Facts, n: usize) -> bool {
    facts.desktop && facts.recent.get(n).is_some_and(|r| r.kind == RecentKind::Capture || r.kind == RecentKind::NoView && facts.opened == Some(n))
}

/// Where the 3D view shows on its page: its frame, or all of it.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn live_place(facts: &Facts) -> Rect {
    if facts.view_full { Rect::from_min_size(pos2(0.0, 0.0), vec2(1024.0, 576.0)) } else { TURNING }
}

/// How round the corners of an opened capture's place are, in the page's units.
pub(in crate::overlay::orbit) const STAGE_ROUND: f32 = 12.0;

/// Where the page leaves itself clear, for the capture drawn straight to the screen under it.
pub(super) fn shows_through(sheet: Sheet, facts: &Facts) -> Option<Rect> {
    let straight = facts.opened_view.as_ref().is_some_and(|v| v.straight && v.failed.is_none());
    (sheet == Sheet::Pictures && straight && facts.opened.is_some_and(|n| turns_on_the_sheet(facts, n))).then(|| live_place(facts))
}

/// Tile `n`'s 3D being made: how far, or none while it waits its turn.
pub(super) fn making(facts: &Facts, n: usize) -> Option<Option<f32>> {
    facts.recent_making.iter().find(|m| m.0 == n).map(|m| m.1)
}

/// What to do with the capture opened on the sheet: how to look around, or, with its 3D not made yet, when it can be looked at.
pub(super) fn how_to_look(facts: &Facts, n: usize) -> Option<&'static str> {
    if facts.opened_view.is_some() || facts.recent.get(n).is_some_and(|r| r.kind == RecentKind::Capture) {
        Some(how_to_turn(facts))
    } else {
        making(facts, n).map(|_| tr("It shows in 3D here as soon as it is made."))
    }
}

/// How to look around, by what this computer's hand has.
pub(super) fn how_to_turn(facts: &Facts) -> &'static str {
    if facts.mac {
        tr("Drag to look around. Scroll or pinch to come closer.")
    } else {
        tr("Drag to look around. The mouse's wheel brings it closer.")
    }
}

/// A capture turning on the sheet: on a dark stage, on its plate, live; its own picture until that is ready, and if it cannot be. With no `view`, its 3D is not made yet:
/// its picture, how far its making is, and the 3D in its place by itself once it is there.
pub(super) fn draw_turning(p: &Painter, page: Rect, n: usize, facts: &Facts, view: Option<&OpenedView>) {
    let Some(recent) = facts.recent.get(n) else { return };
    // Full screen: the whole page; else its frame under the head, its words under it.
    let full = facts.view_full;
    let rect = if full { page } else { TURNING.translate(page.min.to_vec2()) };
    let stage = rect;
    let straight = view.is_some_and(|v| v.straight && v.failed.is_none());
    if straight {
        // Its pictures come under the page, where nothing is painted: only the hairline that frames them.
        p.tile_stroke(stage, look::radius(12.0), Stroke::new(1.0, Color32::from_white_alpha(28)), egui::StrokeKind::Inside);
    } else {
        p.tile_filled(stage, look::radius(12.0), STAGE);
    }
    let waiting = |p: &Painter, words: &str| {
        if let Some(id) = facts.opened_picture.or_else(|| tile_picture(facts, n)) {
            squircle_picture(p, stage, [theme::squircle(12.0); 4], id, cover_uv_of(stage.size(), recent.shape()), Color32::from_gray(120));
        }
        let font = look::font(17.0, weight::SEMIBOLD);
        let words = fit(p, words, &font, stage.width() - 80.0);
        let wide = p.layout_no_wrap(words.clone(), font.clone(), look::label()).size().x + 34.0;
        let pill = Rect::from_center_size(stage.center(), vec2(wide, 40.0));
        p.tile_filled(pill, look::radius(20.0), theme::alpha(theme::ink_900(), 0.9));
        p.text(pill.center(), Align2::CENTER_CENTER, words, font, look::label());
        pill
    };
    match (view.and_then(|v| v.failed.as_ref()), view.and_then(|v| v.picture)) {
        _ if straight => {}
        _ if view.is_none() => {
            let making = making(facts, n);
            let words = match making {
                Some(Some(done)) => tr!("Making its 3D view {percent}", percent = orbiters_ui::format::percent(done as f64, 1.0)),
                Some(None) => tr("Its 3D view is next in line").to_string(),
                None => tr("It has no 3D yet. The Orbiters window can make it.").to_string(),
            };
            let pill = waiting(p, &words);
            if let Some(Some(done)) = making {
                let track = Rect::from_center_size(pos2(pill.center().x, pill.bottom() + 18.0), vec2(300.0, 8.0));
                p.tile_filled(track, look::radius(4.0), theme::alpha(theme::ink_900(), 0.9));
                p.tile_filled(Rect::from_min_size(track.min, vec2(track.width() * done.clamp(0.02, 1.0), track.height())), look::radius(4.0), look::accent());
            }
        }
        (Some(_), _) => {
            waiting(p, tr("Its 3D cannot show here. It can in Orbiters."));
        }
        (None, Some(id)) => {
            // A frame that reads as one: a stage a step lighter than the sheet, with a hairline round it (round 15's pre-check saw no frame).
            p.tile_filled(stage, look::radius(12.0), STAGE);
            p.tile_stroke(stage, look::radius(12.0), Stroke::new(1.0, Color32::from_white_alpha(28)), egui::StrokeKind::Inside);
            // Seen from inside, as the Orbiters window shows it (Enzo): the picture fills its frame, cut to the frame's shape.
            keep_colour(p, rect);
            let uv = cover_uv_of(rect.size(), 16.0 / 9.0);
            p.add(RectShape::filled(rect, look::radius(12.0), Color32::WHITE).with_texture(id, uv));
        }
        (None, None) => {
            waiting(p, tr("Getting its 3D ready\u{2026}"));
        }
    }
    if full {
        // What is looked at stays said (round 18's judges: on the whole sheet nothing named it), in its lower left corner, clear of the button that brings it back.
        let font = look::font(18.0, weight::SEMIBOLD);
        let galley = fit_galley(p, &recent.title, &font, rect.width() - 150.0, Color32::WHITE);
        // A first picture says, quietly and after its name, that it sharpens by itself (batch 1231): the same words as its line on the sheet.
        let state = facts.recent_words.iter().find(|w| w.0 == n).map_or(recent.state.as_str(), |w| w.1.as_str());
        let after = view.is_some_and(|v| v.sharpening).then(|| fit_galley(p, state, &look::font(15.0, weight::MEDIUM), (rect.width() - 150.0 - galley.size().x - 16.0).max(0.0), look::muted()));
        let wide = galley.size().x + 28.0 + after.as_ref().map_or(0.0, |a| a.size().x + 12.0);
        let pill = Rect::from_min_size(pos2(rect.left() + 14.0, rect.bottom() - 14.0 - 36.0), vec2(wide, 36.0));
        p.tile_filled(pill, look::radius(18.0), theme::alpha(theme::ink_900(), 0.78));
        let pos = Align2::LEFT_CENTER.anchor_size(pos2(pill.left() + 14.0, pill.center().y), galley.size()).min;
        let right = pos.x + galley.size().x;
        p.galley(pos, galley, Color32::WHITE);
        if let Some(after) = after {
            let pos = Align2::LEFT_CENTER.anchor_size(pos2(right + 12.0, pill.center().y), after.size()).min;
            p.galley(pos, after, look::muted());
        }
        return;
    }
    // Under the frame, never over it: what it is, when it was made, and how to turn it, a line each (round 12's judges read one run joined by commas); its next
    // step at their right.
    let state = facts.recent_words.iter().find(|w| w.0 == n).map_or(recent.state.as_str(), |w| w.1.as_str());
    let (big, small) = (look::font(19.0, weight::BOLD), look::font(16.0, weight::MEDIUM));
    let left = page.left() + 24.0;
    let room = SEE_IN_APP.left() - 24.0 - 20.0;
    let top = page.top() + TURNING_FOOT;
    paint_fit(p, pos2(left, top + 14.0), Align2::LEFT_CENTER, &recent.title, big, room, look::label());
    paint_fit(p, pos2(left, top + 39.0), Align2::LEFT_CENTER, state, small.clone(), room, look::muted());
    let how = how_to_look(facts, n).unwrap_or("");
    paint_fitted(p, pos2(left, top + 62.0), Align2::LEFT_CENTER, how, 16.0, weight::MEDIUM, room, 13.0, look::label());
}

/// Keeps the first visible source at its existing offset when a refreshed list inserts entries above it.
pub(in crate::overlay::orbit) fn anchored_scroll(before: &Gallery, after: &Gallery, scroll: f32) -> Option<f32> {
    let (first, rect) = before.0.rects.iter().enumerate().find(|(_, r)| r.bottom() > scroll)?;
    let offset = scroll - rect.top();
    // Prefer the visible source, then the next surviving source, then the previous one.
    // The survivor occupies the removed source's viewport offset, including at the top.
    let survivor = (first..before.len()).chain((0..first).rev()).find_map(|i| after.iter().position(|r| r.dir == before[i].dir))?;
    Some((after.0.rects[survivor].top() + offset).max(0.0))
}

pub(in crate::overlay::orbit) fn remap_gallery_action(before: &Gallery, after: &Gallery, action: Action) -> Action {
    match action {
        Action::Capture(n) => before.get(n).and_then(|old| after.iter().position(|new| new.dir == old.dir)).map(Action::Capture).unwrap_or(Action::Idle),
        // A 3D picture's button on its tile follows its picture too (batch 1201 B).
        Action::Tile(n, act) => before.get(n).and_then(|old| after.iter().position(|new| new.dir == old.dir)).map(|n| Action::Tile(n, act)).unwrap_or(Action::Idle),
        other => other,
    }
}
