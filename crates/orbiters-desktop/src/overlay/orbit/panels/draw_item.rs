//! Per-item painter dispatch for every [`Look`] variant.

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

pub(super) fn is_selected(item: &Item, facts: &Facts) -> bool {
    match (facts.sheet, item.action) {
        // A 3D picture waiting for VRChat's camera stays in sight on what calls it off.
        (_, Action::Pictures) if facts.picture_wait.is_some() => true,
        // Fast walk's tile is lit while it is on.
        (_, Action::FastWalk) => facts.fast_walk,
        (_, Action::Before(pick)) => facts.before.is_some() && before_draw::on(pick, facts),
        (Some(Sheet::Worlds), Action::Worlds) | (Some(Sheet::All), Action::All) | (Some(Sheet::Pictures), Action::Pictures) => true,
        (Some(Sheet::Menu), Action::Page(Target::YouTube)) => facts.sheet_title == "YouTube",
        (Some(Sheet::Instances), Action::Page(Target::Instances)) | (Some(Sheet::Results | Sheet::VideoHistory), Action::Page(Target::YouTube)) => true,
        _ => false,
    }
}

pub(super) fn draw(p: &Painter, zone: Zone, item: &Item, facts: &Facts, hovered: bool, pressed: bool) {
    let rect = item.rect;
    if matches!(zone, Zone::CameraShare | Zone::CameraShareDesk | Zone::CameraChooser) {
        if let Some(view) = facts.camera.share.as_ref() {
            share_sheet::draw(p, item, view, hovered, pressed);
        }
        if item.look != Look::Close {
            return;
        }
    }
    if zone == Zone::QmShare {
        if let Some(tile) = facts.share_here.as_ref() {
            share_here::draw(p, item, tile, hovered, pressed);
        }
        return;
    }
    let shape = shaped(zone, rect);
    match item.look {
        Look::Blank => {}
        Look::BeforePlace(pick) => before_draw::place(p, rect, pick, facts, hovered, pressed),
        Look::BeforeButton(pick) => before_draw::button(p, rect, pick, facts, hovered, pressed),
        Look::FavoriteVeil | Look::FavoriteCard | Look::FavoriteList(_) | Look::FavoriteRemove => paint_favorite(p, item.look, rect, facts, hovered, pressed),
        // Drawn above ([`share_sheet::draw`]).
        Look::ShareSlot(_) | Look::ShareDismiss | Look::ShareSee | Look::ShareMake(_) | Look::ShareQuestion | Look::ShareCancel | Look::ShareYes | Look::ShareHere | Look::ShareHereAsk | Look::ShareHereNo | Look::ShareHereYes | Look::ShareHereClose | Look::ChooserBack | Look::ChooserRow(_) | Look::ChooserArrow(_) | Look::ChooserSend => {}
        Look::Cell { icon, label, badge: has_badge } => {
            let (ring, center) = shape.ring.expect("a cell is on a ring");
            let waiting = zone == Zone::WheelPictures && facts.picture_wait.is_some();
            let tint = cell_tint(if waiting { Action::Pictures } else { item.action });
            let parent = facts.bloomed == Some(zone) && !hovered;
            // In its tool's colour at rest too, quietly (batch 1208): the ring is found by its colours before its names are read.
            ring_fill(p, ring, center, if pressed { 1.0 } else if hovered { 0.8 } else if waiting || parent { 0.5 } else if look::retro() { 0.0 } else { 0.3 }, tint);
            ring_rim(p, ring, center, hovered || waiting || parent, tint);
            let label = if waiting { tr("Waiting for the camera") } else { label };
            // Its icon upright toward the wheel, its name bent along its outer edge.
            let (at, size) = cell_icon(ring, center);
            widgets::icon(p, at, icon, size, if hovered && !waiting { Color32::WHITE } else { part_ink(if waiting { Action::Pictures } else { item.action }) });
            if has_badge {
                corner_badge(p, at, size);
            }
            curved(p, center, ring.outer - 11.5, ring.middle(), label, CELL_WORDS, weight::BOLD, look::label(), true);
            if zone.blooms().is_some_and(|group| facts.before.is_none() || group != zones::Group::Pictures) {
                bloom_mark(p, ring, center);
            }
            if facts.key_caps {
                digit(p, zone, ring, center);
            }
        }
        Look::Tile { icon, label, badge: has_badge } => {
            let selected = is_selected(item, facts);
            let hue = tool_tint(item.action);
            let mut ink = part_ink(item.action);
            let mut name_ink = look::label();
            if look::retro() {
                tile_back(p, rect, hovered, pressed, selected);
            } else {
                // Each tile in its tool's colour, at rest too (batch 1208: colourful, never greyer): deeper under the pointer with its colour round it, and
                // the colour itself, whole, when its page is the one open: which tile is on reads from across the room.
                let (radius, tone) = (look::radius(look::TILE_RADIUS), look::tone(hovered, pressed));
                // What has no colour of its own is lit in the accent.
                let lit = cell_tint(item.action);
                if selected {
                    p.tile_filled(rect, radius, look::solid(lit, tone));
                    (ink, name_ink) = (look::on(lit), look::on(lit));
                } else {
                    p.tile_filled(rect, radius, look::tonal(hue, tone));
                }
                if hovered {
                    p.tile_stroke(rect.shrink(1.0), radius, Stroke::new(2.0, if selected { theme::mix(lit, Color32::WHITE, 0.65) } else { look::bright(lit) }), egui::StrokeKind::Middle);
                }
            }
            let size = (rect.height() * 0.42).clamp(18.0, 32.0);
            let top = rect.center().y - (size + 3.0 + 11.0) / 2.0;
            let at = pos2(tile_icon_x(rect, size, item.action, facts), top + size / 2.0);
            widgets::icon(p, at, icon, size, ink);
            if has_badge {
                badge(p, at, size, look::accent(), look::on_accent());
            }
            let font_size = {
                // In a headset at most 1.3 times VRChat's own labels beside it (round 19's judges).
                let mut s = if facts.desktop { 11.0 } else { 10.5 };
                while s > 8.5 && p.layout_no_wrap(label.to_string(), look::font(s, weight::BOLD), Color32::WHITE).size().x > rect.width() - 6.0 {
                    s -= 0.5;
                }
                s
            };
            let words = look::font(font_size, weight::SEMIBOLD);
            p.text(pos2(rect.center().x, top + size + 3.0 + 5.5), Align2::CENTER_CENTER, label, words, name_ink);
        }
        Look::Hero { icon, label, line, badge: has_badge, tint } => {
            let radius = look::radius(look::CARD_RADIUS);
            p.tile_filled(rect, radius, look::tonal(tint, look::tone(hovered, pressed)));
            if hovered {
                p.tile_stroke(rect.shrink(1.0), radius, Stroke::new(2.0, look::bright(tint)), egui::StrokeKind::Middle);
            }
            // Its name beside its icon, and under them what it holds: real pictures and places wherever there are any.
            let chip = Rect::from_min_size(rect.min + vec2(14.0, 12.0), Vec2::splat(46.0));
            // Its mark on its colour itself, as the window's cards have their chips, only whole: the one saturated thing on the card, found before its name is read.
            if look::retro() {
                p.tile_filled(chip, look::radius(13.0), theme::alpha(tint, 0.22));
                widgets::icon(p, chip.center(), icon, 28.0, tint);
            } else {
                p.tile_filled(chip, look::radius(13.0), tint);
                widgets::icon(p, chip.center(), icon, 28.0, look::on(tint));
            }
            if has_badge {
                badge(p, chip.center(), 34.0, look::accent(), look::on_accent());
            }
            let font = look::font(25.0, weight::BOLD);
            let room = rect.right() - chip.right() - 22.0;
            // Whose it is, where that is not plain: it is not what plays on this computer.
            if item.action == Action::Page(Target::YouTube) && facts.world_video.is_some() {
                p.text(pos2(chip.right() + 12.0, chip.center().y - 11.0), Align2::LEFT_CENTER, fit(p, label, &font, room), font, look::label());
                let font = look::font(15.0, weight::MEDIUM);
                p.text(pos2(chip.right() + 12.0, chip.center().y + 15.0), Align2::LEFT_CENTER, fit(p, tr("This world's player"), &font, room), font, look::label());
            } else {
                // (Smaller rather than cut, where somebody made the tile small.)
                let (label, font) = fitted(p, label, 25.0, weight::BOLD, room, 15.0);
                p.text(pos2(chip.right() + 12.0, chip.center().y), Align2::LEFT_CENTER, label, font, look::label());
            }
            let body = hero_body_rect(rect);
            hero_body(p, body, item.action, line, facts);
        }
        Look::Small { icon, label, tint } => {
            // Call while calls are not open to this account: greyed out, its line saying "Coming soon" (it still takes a
            // press, which says why).
            let soon = item.action == Action::Page(Target::Call) && facts.calls_soon;
            let tint = if soon { theme::fg_4() } else { tint };
            let name_ink = if soon { theme::mix(look::muted(), Color32::WHITE, 0.35) } else { Color32::WHITE };
            let on = (item.action == Action::FastWalk && facts.fast_walk)
                || (facts.corner.armed == Some(item.action));
            // Ask N4N0's: room left for the assistant's switch on its corner, and grey while the assistant is off.
            let switch_room = if item.action == Action::Talk && facts.n4n0 { assistant_switch_rect(rect).width() + 2.0 } else { 0.0 };
            let tint = if item.action == Action::Talk && facts.n4n0 && facts.assistant_off { theme::fg_4() } else { tint };
            let radius = look::radius(look::ROW_RADIUS);
            p.tile_filled(rect, radius, look::tonal(tint, look::tone(hovered, pressed)));
            if hovered || on {
                p.tile_stroke(rect.shrink(1.0), radius, Stroke::new(2.0, look::bright(tint)), egui::StrokeKind::Middle);
            }
            // On its own colour's surface its mark is that colour lifted: the same hue, readable there.
            let tint = if look::retro() { tint } else { look::bright(tint) };
            // Three rows of them (a headset's thirteen, with Translation): too low for an icon over a name, so its icon
            // before its name, on one line.
            if rect.height() < 70.0 {
                widgets::icon(p, pos2(rect.left() + 22.0, rect.center().y), icon, 24.0, tint);
                let shown = if soon { tr!("{tool} · Coming soon", tool = label) } else { corner_tile_name(item.action, label, facts) };
                let room = rect.width() - 48.0 - switch_room;
                let (label, font) = fitted(p, &shown, 16.5, weight::BOLD, room, 12.5);
                if label != shown {
                    // (Russian beside the assistant's switch: whole on two lines rather than cut on one.)
                    let mut job = egui::text::LayoutJob::simple(shown, look::font(14.0, weight::BOLD), name_ink, room);
                    (job.wrap.max_rows, job.wrap.overflow_character) = (2, Some('\u{2026}'));
                    let two = p.layout_job(job);
                    p.galley(pos2(rect.left() + 40.0, rect.center().y - two.size().y / 2.0), two, name_ink);
                    return;
                }
                p.text(pos2(rect.left() + 40.0, rect.center().y), Align2::LEFT_CENTER, label, font, name_ink);
                return;
            }
            // Many of them, in a headset: its icon over its name.
            if rect.width() < 200.0 {
                widgets::icon(p, pos2(rect.center().x, rect.top() + 28.0), icon, 30.0, tint);
                let label = corner_tile_name(item.action, label, facts);
                let (name, font) = fitted(p, &label, 16.5, weight::BOLD, rect.width() - 14.0, 13.5);
                if soon {
                    // Its name, and under it what it is waiting for.
                    p.text(pos2(rect.center().x, rect.bottom() - 32.0), Align2::CENTER_CENTER, name, font, name_ink);
                    let (line, font) = fitted(p, tr(orbiters_n4n0_core::menu::CALLS_SOON), 13.5, weight::SEMIBOLD, rect.width() - 14.0, 11.0);
                    p.text(pos2(rect.center().x, rect.bottom() - 13.0), Align2::CENTER_CENTER, line, font, Color32::WHITE);
                } else {
                    p.text(pos2(rect.center().x, rect.bottom() - 21.0), Align2::CENTER_CENTER, name, font, name_ink);
                }
                return;
            }
            let chip = Rect::from_min_size(pos2(rect.left() + 12.0, rect.top() + 12.0), Vec2::splat(40.0));
            p.tile_filled(chip, look::radius(12.0), theme::alpha(tint, 0.2));
            widgets::icon(p, chip.center(), icon, 25.0, tint);
            let x = chip.right() + 10.0;
            let room = rect.right() - x - 10.0 - switch_room;
            // What it does in a few words; the whole of it is in the caption when pointed.
            // Ask N4N0's says whether its assistant is off even beside its switch.
            let least = if switch_room > 0.0 { 90.0 } else { 140.0 };
            let said = tile_line(item.action, facts).or_else(|| caption(item.action, facts).map(|c| c.1)).filter(|_| room >= least);
            // Its name whole, as large as it fits from 21.5 down to 16 (the retro look's French ran out at 21.5: "AVIS SUR LE M…").
            let (label, font) = fitted(p, label, 21.5, weight::BOLD, room, 16.0);
            match said {
                Some(said) => {
                    p.text(pos2(x, rect.top() + 22.0), Align2::LEFT_CENTER, label, font, name_ink);
                    // Smaller than its name and quieter, and never past the tile's foot (Enzo, 2026-11-10: at the name's size it ran over the tile and was cut). As many
                    // whole lines as the tile holds, by what they measure. Not under 12 px at 1280 x 720 either (round 18's judges), which the taller rows make room for.
                    let top = rect.top() + 34.0;
                    // "Coming soon" reads at once over the greyed tile.
                    let ink = if soon { Color32::WHITE } else { theme::mix(look::muted(), Color32::WHITE, 0.55) };
                    let lines = |rows: usize| {
                        let mut job = egui::text::LayoutJob::simple(said.clone(), look::font(17.5, weight::MEDIUM), ink, room);
                        job.wrap.max_rows = rows;
                        job.wrap.overflow_character = Some('\u{2026}');
                        p.layout_job(job)
                    };
                    let two = lines(2);
                    let galley = if top + two.size().y <= rect.bottom() - 2.0 { two } else { lines(1) };
                    p.galley(pos2(x, top), galley, ink);
                }
                None => {
                    p.text(pos2(x, chip.center().y), Align2::LEFT_CENTER, label, font, name_ink);
                }
            }
        }
        Look::MicTile(which) => mic_sheet::draw_tile(p, rect, facts, which, hovered, pressed),
        Look::MicsOpen => {
            p.tile_filled(rect, look::radius(14.0), if hovered { look::tile_hover() } else { look::tile() });
            widgets::icon(p, pos2(rect.left() + 30.0, rect.center().y), icons::MICROPHONE, 24.0, look::label());
            // Smaller rather than cut where a language's words are longer (batch 1227 D round 4: "Booster de …" in French).
            let (words, font) = fitted(p, tr("Microphones"), 19.0, weight::SEMIBOLD, rect.width() - 100.0, 15.0);
            p.text(pos2(rect.left() + 56.0, rect.center().y), Align2::LEFT_CENTER, words, font, look::label());
            widgets::icon(p, pos2(rect.right() - 28.0, rect.center().y), icons::CARET_RIGHT, 22.0, look::label());
        }
        Look::CalibrationAsk { ask } => {
            // As the sheet's other buttons: a quiet tile, its icon and its words. The check recording, or the timings on: in the accent, saying
            // so (pressed again, it stops). Three share a line, so their words take two lines where one is too short, rather than being cut.
            let recording = match ask {
                CalibrationAsk::Check => facts.calibration_check,
                CalibrationAsk::LineUp => false,
                CalibrationAsk::Timings => facts.splat_timings,
            };
            let fill = match (recording, hovered) {
                (true, true) => theme::mix(look::accent(), Color32::WHITE, 0.12),
                (true, false) => look::accent(),
                (false, true) => look::tile_hover(),
                (false, false) => look::tile(),
            };
            p.tile_filled(rect, look::radius(14.0), fill);
            let ink = if recording { look::on_accent() } else { look::label() };
            let (icon, words) = match ask {
                CalibrationAsk::LineUp => (icons::FRAME_CORNERS, tr("Line up camera tools")),
                CalibrationAsk::Check if recording => (icons::SQUARE, tr("Recording now")),
                CalibrationAsk::Check => (icons::RECORD, tr_ctx("calibration button", "Calibration check")),
                CalibrationAsk::Timings if recording => (icons::CHECK, tr("Timings on")),
                CalibrationAsk::Timings => (icons::CHART_LINE, tr("3D picture timings")),
            };
            widgets::icon(p, pos2(rect.left() + 20.0, rect.center().y), icon, 18.0, ink);
            let words = calibration_words(p, words, rect.width() - 44.0, rect.height() - 6.0, ink);
            p.galley(pos2(rect.left() + 34.0, rect.center().y - words.size().y / 2.0), words, ink);
        }
        Look::BoosterOpen => {
            p.tile_filled(rect, look::radius(14.0), if hovered { look::tile_hover() } else { look::tile() });
            widgets::icon(p, pos2(rect.left() + 30.0, rect.center().y), icons::GAUGE, 24.0, look::label());
            // Smaller rather than cut where a language's words are longer (batch 1227 D round 4: "Booster de …" in French).
            let (words, font) = fitted(p, tr_ctx("settings link", "FPS booster"), 19.0, weight::SEMIBOLD, rect.width() - 100.0, 15.0);
            p.text(pos2(rect.left() + 56.0, rect.center().y), Align2::LEFT_CENTER, words, font, look::label());
            widgets::icon(p, pos2(rect.right() - 28.0, rect.center().y), icons::CARET_RIGHT, 22.0, look::label());
        }
        Look::PlayingLink { copy } => {
            // Two buttons of one weight (round 12's judges: Drop link was a small dimmed pill): Copy link in the accent, Drop link outlined. Without a link card Drop
            // link says why when pointed or pressed, rather than looking dead.
            // Enzo (F3): where the avatar cannot drop a card, Drop link is greyed: no fill, a faint edge, its words dim, and nothing gives under a press; pointed at, the
            // caption says why and what to do.
            // While the avatar is not known yet it is drawn as it is (batch 1129 D).
            if !copy && !facts.can_drop_playing && facts.drop_why != DropWhy::NoAvatarYet {
                let radius = look::radius(rect.height() / 2.0);
                p.tile_stroke(rect, radius, Stroke::new(1.5, Color32::from_white_alpha(if hovered { 60 } else { 34 })), egui::StrokeKind::Inside);
                let ink = theme::fg_3();
                widgets::icon(p, pos2(rect.left() + 21.0, rect.center().y), icons::PROHIBIT, 17.0, theme::fg_4());
                let (words, font) = fitted(p, tr("Drop link"), 15.0, weight::SEMIBOLD, rect.width() - 48.0, 12.5);
                p.text(pos2(rect.left() + 36.0, rect.center().y), Align2::LEFT_CENTER, words, font, ink);
                return;
            }
            let drawn = if pressed { rect.shrink(1.5) } else { rect };
            let radius = look::radius(drawn.height() / 2.0);
            let (fill, ink) = if copy { (look::accent(), look::on_accent()) } else { (if hovered { look::tile_hover() } else { look::tile() }, look::label()) };
            p.tile_filled(drawn, radius, if copy && hovered { theme::mix(fill, Color32::WHITE, 0.12) } else { fill });
            if !copy {
                p.tile_stroke(drawn, radius, Stroke::new(1.5, Color32::from_white_alpha(if hovered { 140 } else { 80 })), egui::StrokeKind::Inside);
            }
            let words = match (copy, facts.playing_link_copied) {
                (true, true) => tr_ctx("tile", "Link copied"),
                (true, false) => tr("Copy link"),
                (false, _) => tr("Drop link"),
            };
            widgets::icon(p, pos2(drawn.left() + 21.0, drawn.center().y), if copy { icons::LINK_SIMPLE } else { icons::HAND_GRABBING }, 18.0, ink);
            let (words, font) = fitted(p, words, 15.0, weight::SEMIBOLD, drawn.width() - 48.0, 12.5);
            p.text(pos2(drawn.left() + 36.0, drawn.center().y), Align2::LEFT_CENTER, words, font, ink);
        }
        Look::NowPlaying => {
            let tint = theme::VIOLET;
            let radius = look::radius(look::CARD_RADIUS);
            p.tile_filled(rect, radius, look::tonal(tint, look::Tone::Rest));
            // Its picture a square, as large as leaves its row of controls whole.
            let side = playing_words_left(rect) - rect.left() - 24.0;
            let art = Rect::from_min_size(pos2(rect.left() + 12.0, rect.center().y - side / 2.0), Vec2::splat(side));
            match (facts.art, &facts.music) {
                (Some(id), Some(_)) => {
                    keep_colour(p, art);
                    p.add(RectShape::filled(art, look::radius(12.0), Color32::WHITE).with_texture(id, cover_uv(art.size())));
                }
                _ => {
                    p.tile_filled(art, look::radius(12.0), theme::alpha(tint, 0.22));
                    widgets::icon(p, art.center(), icons::MUSIC_NOTES, side * 0.4, tint);
                }
            }
            let x = playing_words_left(rect);
            let room = rect.right() - x - 14.0;
            // Whose it is, readable: tiny purple words were what read least (round 14's judges). At 12 px at 1280 x 720 (round 19's).
            let font = look::font(17.5, weight::SEMIBOLD);
            let buttons = 0.0;
            // Where it comes from on the line over it, apart from what it is (round 16's judges): "Juan Branco on Twitter" over what he said.
            let (from, what) = facts.music.as_ref().map_or((None, String::new()), |(title, _)| split_source(title, &facts.music_by));
            let head = match &from {
                Some(from) => format!("{} \u{b7} {from}", tr("Now playing on this computer")),
                None => tr("Now playing on this computer").to_string(),
            };
            p.text(pos2(x, rect.top() + 20.0), Align2::LEFT_CENTER, fit(p, &head, &font, room - buttons - 8.0), font, theme::mix(tint, Color32::WHITE, 0.6));
            match &facts.music {
                Some(_) => {
                    // The whole title, on two lines where it needs them (round 14's judges: cut on its own line), under the volume's row.
                    // Centred between its source and the timeline's row: no gap under a title of one line (round 17's judges).
                    let title = song_lines(p, &what, look::font(17.5, weight::BOLD), room, 2);
                    let high = title.size().y;
                    p.galley(pos2(x, rect.top() + 36.0 + (50.0 - high).max(0.0) / 2.0), title, look::label());
                }
                None => {
                    let font = look::font(23.0, weight::BOLD);
                    p.text(pos2(x, rect.top() + 52.0), Align2::LEFT_CENTER, tr("Nothing yet"), font, look::muted());
                    // On two lines where a language needs them, rather than cut.
                    let job = egui::text::LayoutJob::simple(tr("What your computer plays shows here, with its controls.").to_string(), look::font(15.0, weight::MEDIUM), look::muted(), room);
                    let galley = p.layout_job(job);
                    p.galley(pos2(x, rect.top() + 69.0), galley, look::muted());
                }
            }
            // The level between its minus and its plus.
            if let Some((percent, muted)) = facts.volume {
                let bar = volume_bar(rect);
                p.tile_filled(bar, look::radius(3.5), Color32::from_white_alpha(70));
                let level = if muted { 0.0 } else { percent as f32 / 100.0 };
                p.tile_filled(Rect::from_min_size(bar.min, vec2(bar.width() * level, 7.0)), look::radius(3.5), look::label());
                p.circle_filled(pos2(bar.left() + bar.width() * level, bar.center().y), 8.0, look::label());
            } else if facts.volume_unfound {
                // In the volume's place, quiet: the app playing has no sound to set (Enzo, 2026-11-16: never the whole computer's in its place).
                let right = rect.right() - 16.0;
                let left = right - VOLUME_CLUSTER + 14.0;
                let y = rect.top() + VOLUME_ROW;
                widgets::icon(p, pos2(left + 10.0, y), icons::SPEAKER_X, 18.0, look::muted());
                let font = look::font(14.0, weight::MEDIUM);
                p.text(pos2(left + 26.0, y), Align2::LEFT_CENTER, fit(p, tr("App's sound not found"), &font, right - left - 26.0), font, look::muted());
            }
        }
        Look::Picture(mode) => picture_button(p, zone, shape, rect, mode, facts, hovered, pressed),
        Look::SetHead => {
            let name = facts.gallery_set.as_deref().unwrap_or_default();
            let count = facts.recent.len();
            // What it is and how many: the way back is the sheet's own Back, one place (round 13's judges counted three).
            widgets::icon(p, pos2(rect.left() + 16.0, rect.center().y), icons::STACK, 18.0, look::muted());
            let font = look::font(19.0, weight::BOLD);
            let shown = fit(p, name, &font, rect.width() * 0.7);
            let wide = p.layout_no_wrap(shown.clone(), font.clone(), look::label()).size().x;
            p.text(pos2(rect.left() + 36.0, rect.center().y), Align2::LEFT_CENTER, shown, font, Color32::WHITE);
            let small = look::font(15.0, weight::MEDIUM);
            let kind = facts.recent.first().map_or(RecentKind::Capture, |r| r.kind);
            p.text(pos2(rect.left() + 48.0 + wide, rect.center().y), Align2::LEFT_CENTER, how_many(kind, count), small, look::muted());
        }
        Look::ConnectVrchat => {
            let fill = if pressed { theme::mix(look::accent(), Color32::BLACK, 0.25) } else if hovered { theme::mix(look::accent(), Color32::WHITE, 0.15) } else { look::accent() };
            p.tile_filled(rect, look::radius(rect.height() / 2.0), fill);
            let font = look::font(17.0, weight::BOLD);
            let words = fit(p, tr("Connect VRChat"), &font, rect.width() - 56.0);
            let wide = p.layout_no_wrap(words.clone(), font.clone(), look::on_accent()).size().x;
            let left = rect.center().x - (wide + 28.0) / 2.0;
            widgets::icon(p, pos2(left + 10.0, rect.center().y), icons::SIGN_IN, 19.0, look::on_accent());
            p.text(pos2(left + 28.0, rect.center().y), Align2::LEFT_CENTER, words, font, look::on_accent());
        }
        Look::AddKit => {
            // A quiet line at the end of what the row does, a link at its end: nothing on it shouts, the pictures under it lead.
            if hovered || pressed {
                p.tile_filled(rect, look::radius(rect.height() / 2.0), if pressed { look::tile_down() } else { look::tile_hover() });
            }
            widgets::icon(p, pos2(rect.left() + 18.0, rect.center().y), icons::LOCK_SIMPLE, 16.0, look::muted());
            let link_font = look::font(15.5, weight::SEMIBOLD);
            let link = format!("{} \u{203a}", tr("Add N4N0"));
            let wide = p.layout_no_wrap(link.clone(), link_font.clone(), look::label()).size().x;
            p.text(pos2(rect.right() - 12.0, rect.center().y), Align2::RIGHT_CENTER, link, link_font, if hovered { Color32::WHITE } else { look::label() });
            let font = look::font(17.5, weight::MEDIUM);
            let room = rect.width() - wide - 56.0;
            p.text(pos2(rect.left() + 34.0, rect.center().y), Align2::LEFT_CENTER, fit(p, tr("For 3D pictures, add the capture kit"), &font, room), font, look::label());
        }
        Look::Record => {
            // On the Pictures sheet: a recording starts beside VRChat's camera alone (Enzo, F15). This says how, and is the recording's Stop while it runs.
            let live = stop_shown(facts);
            let can_stop = live && !facts.rec_stopping;
            let (hovered, pressed) = (hovered && can_stop, pressed && can_stop);
            let tint = theme::REC;
            p.tile_filled(rect, look::radius(rect.height() / 2.0), if pressed { theme::mix(look::tile(), tint, 0.5) } else if hovered { theme::mix(look::tile(), tint, 0.4) } else if live { theme::mix(look::tile(), tint, 0.3) } else { theme::alpha(look::tile(), 0.7) });
            if hovered {
                p.tile_stroke(rect.shrink(1.0), look::radius(rect.height() / 2.0), Stroke::new(1.5, tint), egui::StrokeKind::Middle);
            }
            let at = pos2(rect.left() + 26.0, rect.center().y);
            if live {
                p.tile_filled(Rect::from_center_size(at, Vec2::splat(15.0)), look::radius(3.0), Color32::WHITE);
            } else {
                p.circle_filled(at, 8.5, theme::mix(tint, look::tile(), 0.35));
            }
            let room = rect.width() - 56.0;
            if live {
                let font = look::font(15.5, weight::SEMIBOLD);
                // Its clock, and at its end what a press does.
                let words = if facts.rec_stopping || facts.rec_starting { stop_words(facts) } else { clock(facts.recording_seconds.unwrap_or(0)) };
                p.text(pos2(rect.left() + 48.0, rect.center().y), Align2::LEFT_CENTER, fit(p, &words, &font, room - 90.0), font, look::label());
                if !facts.rec_stopping {
                    p.text(pos2(rect.right() - 16.0, rect.center().y), Align2::RIGHT_CENTER, tr_ctx("stop recording", "Stop"), look::font(15.5, weight::BOLD), Color32::WHITE);
                }
            } else {
                let (big, small) = (look::font(14.5, weight::SEMIBOLD), look::font(12.0, weight::MEDIUM));
                p.text(pos2(rect.left() + 48.0, rect.center().y - 8.0), Align2::LEFT_CENTER, fit(p, tr("Manual 3D pic"), &big, room), big, look::label());
                p.text(pos2(rect.left() + 48.0, rect.center().y + 9.0), Align2::LEFT_CENTER, fit(p, tr("Beside VRChat's camera"), &small, room), small, look::muted());
            }
        }
        Look::Stop => {
            // Red, as recording is everywhere in Orbiters; the clock, and the word that says what a press does.
            let stopping = facts.rec_stopping;
            let (hovered, pressed) = (hovered && !stopping, pressed && !stopping);
            let tint = theme::REC;
            let fill = if stopping { theme::mix(look::tile(), tint, 0.25) } else if pressed { theme::mix(tint, Color32::BLACK, 0.25) } else if hovered { theme::mix(tint, Color32::WHITE, 0.1) } else { theme::mix(look::tile(), tint, 0.72) };
            let round = look::radius(rect.height() / 2.0);
            p.tile_filled(rect, round, fill);
            if hovered {
                p.tile_stroke(rect.shrink(1.0), round, Stroke::new(1.5, Color32::from_white_alpha(150)), egui::StrokeKind::Middle);
            }
            let high = rect.height();
            let (square, small, big) = stop_parts(high);
            let at = pos2(rect.left() + high * 0.5, rect.center().y);
            let (square, at) = if rect.width() <= high + 1.0 { (square * 0.9, rect.center()) } else { (square, at) };
            if stopping {
                widgets::icon(p, at, icons::CIRCLE_NOTCH, square + 4.0, look::muted());
            } else {
                p.tile_filled(Rect::from_center_size(at, Vec2::splat(square)), look::radius(2.5), Color32::WHITE);
            }
            let from = rect.left() + high * 0.5 + square / 2.0 + 8.0;
            // Narrow: as round as the close, its square alone (what a press does is said when pointed at); else the word that says it, where it fits, else the clock.
            // What it says now, beside its Stop: the clock, or Starting, Stopping (a pill made for the longest of them, as the head's, has room for any).
            let now_said = if stopping { tr("Stopping…").to_string() } else if facts.rec_starting { tr("Starting…").to_string() } else { clock(facts.recording_seconds.unwrap_or(0)) };
            let worded = from + measure(&now_said, &small) + 14.0 + if stopping { 0.0 } else { measure(tr_ctx("stop recording", "Stop"), &big) } + high * 0.42 <= rect.right() + 0.5;
            if !worded {
                if rect.width() <= high + 1.0 {
                    return;
                }
                if !stopping && !facts.rec_starting {
                    let word = tr_ctx("stop recording", "Stop");
                    if from + measure(word, &big) + 10.0 <= rect.right() {
                        p.text(pos2(from, rect.center().y), Align2::LEFT_CENTER, word, big, Color32::WHITE);
                    } else {
                        p.text(pos2(from, rect.center().y), Align2::LEFT_CENTER, clock(facts.recording_seconds.unwrap_or(0)), small, Color32::WHITE);
                    }
                }
                return;
            }
            if stopping || facts.rec_starting {
                let words = if stopping { tr("Stopping…") } else { tr("Starting…") };
                let room = rect.right() - from - 10.0 - if stopping { 0.0 } else { 40.0 };
                p.text(pos2(from, rect.center().y), Align2::LEFT_CENTER, fit(p, words, &small, room), small, if stopping { look::muted() } else { look::label() });
            } else {
                p.text(pos2(from, rect.center().y), Align2::LEFT_CENTER, clock(facts.recording_seconds.unwrap_or(0)), small, Color32::WHITE);
            }
            if !stopping {
                let word = tr_ctx("stop recording", "Stop");
                p.text(pos2(rect.right() - high * 0.42, rect.center().y), Align2::RIGHT_CENTER, word, big, Color32::WHITE);
            }
        }
        Look::CameraPicture(mode) => {
            let (icon, label) = if mode == PhotoMode::People { (icons::USERS, tr("3D of people")) } else { (icons::GLOBE_HEMISPHERE_WEST, tr("3D of world")) };
            let tint = if mode == PhotoMode::People { theme::VIOLET } else { look::accent() };
            // Greyed where the worn avatar has no capture kit: what is missing is said under the tiles, and when pointed at.
            let off = facts.no_kit;
            let mine = facts.picture_mode == Some(mode);
            let counting = facts.countdown.filter(|_| mine);
            let flying = facts.picture_flying && mine;
            camera_tile_back(p, rect, hovered, pressed, (counting.is_some() || flying).then_some(tint), off);
            // With its length beside it ([`length_chip`]), the icon stands left of the middle.
            let face = if off { rect } else { Rect::from_min_max(rect.min, pos2(rect.right() - (rect.right() - length_chip(rect).left()) * 0.9, rect.bottom())) };
            let at = pos2(face.center().x, rect.center().y - 9.0);
            match counting {
                Some(seconds) => text(p, at, Align2::CENTER_CENTER, &seconds.to_string(), 22.0, weight::BOLD, Color32::WHITE),
                None => widgets::icon(p, at, icon, 24.0, if off { theme::fg_4() } else { tint }),
            }
            camera_label(p, rect, label, if off { theme::fg_4() } else { look::label() });
            if off {
                widgets::icon(p, rect.right_top() + vec2(-11.0, 11.0), icons::LOCK_SIMPLE, 11.0, look::muted());
            }
        }
        Look::CameraLength(mode) => {
            let tint = if mode == PhotoMode::People { theme::VIOLET } else { look::accent() };
            let chip = rect.shrink2(vec2(3.0, 5.0));
            let round = look::radius(chip.height() / 2.0);
            p.tile_filled(chip, round, theme::mix(look::tile(), tint, if pressed { 0.5 } else if hovered { 0.38 } else { 0.22 }));
            p.tile_stroke(chip, round, Stroke::new(if hovered { 1.5 } else { 1.0 }, theme::alpha(tint, if hovered { 0.95 } else { 0.6 })), egui::StrokeKind::Inside);
            // Its seconds, and three marks for 1, 4 and 8 s with this one lit: it goes round them.
            let words = format!("{} s", length_seconds(facts.length));
            text(p, pos2(chip.center().x, chip.center().y - 3.0), Align2::CENTER_CENTER, &words, 12.0, weight::BOLD, Color32::WHITE);
            let lit = LENGTHS.iter().position(|l| *l == facts.length).unwrap_or(1);
            for k in 0..LENGTHS.len() {
                let at = pos2(chip.center().x + (k as f32 - 1.0) * 6.0, chip.bottom() - 4.5);
                p.circle_filled(at, if k == lit { 2.0 } else { 1.4 }, if k == lit { Color32::WHITE } else { theme::alpha(Color32::WHITE, 0.35) });
            }
        }
        Look::CameraTimer => {
            // A chip as the lengths' (no tile: it is the 3D tiles' setting), lit while it counts.
            let tint = look::accent();
            let on = facts.timer > 0;
            let chip = rect.shrink2(vec2(3.0, 3.0));
            let round = look::radius(chip.height() / 2.0);
            let fill = if facts.countdown.is_some() { 0.5 } else if pressed { 0.45 } else if hovered { 0.32 } else if on { 0.2 } else { 0.0 };
            p.tile_filled(chip, round, theme::mix(look::tile(), tint, fill));
            p.tile_stroke(chip, round, Stroke::new(if hovered { 1.5 } else { 1.0 }, theme::alpha(if on { tint } else { Color32::WHITE }, if hovered { 0.95 } else if on { 0.6 } else { 0.25 })), egui::StrokeKind::Inside);
            let words = if on { format!("{} s", facts.timer) } else { tr_ctx("timer", "Off").to_string() };
            let font = look::font(12.0, weight::BOLD);
            let wide = measure(&words, &font) + 18.0;
            let left = chip.center().x - wide / 2.0;
            let y = chip.center().y - 2.5;
            widgets::icon(p, pos2(left + 7.0, y), icons::TIMER, 13.0, if on { Color32::WHITE } else { look::muted() });
            p.text(pos2(left + 18.0, y), Align2::LEFT_CENTER, words, font, if on { Color32::WHITE } else { look::label() });
            // Four marks for off, 3, 5 and 10 s, this one lit: it goes round them.
            let lit = orbiters_n4n0_core::menu::TIMERS.iter().position(|t| *t == facts.timer).unwrap_or(0);
            for k in 0..orbiters_n4n0_core::menu::TIMERS.len() {
                let at = pos2(chip.center().x + (k as f32 - 1.5) * 6.0, chip.bottom() - 4.5);
                p.circle_filled(at, if k == lit { 2.0 } else { 1.4 }, if k == lit { Color32::WHITE } else { theme::alpha(Color32::WHITE, 0.35) });
            }
        }
        Look::CameraCount => {
            // Floating over the camera's top edge with nothing round it: white, held off any background by a soft dark edge.
            let (words, size) = match facts.countdown {
                Some(seconds) => (seconds.to_string(), rect.height() * 0.78),
                None => (tr("Hold still").to_string(), rect.height() * 0.24),
            };
            let font = look::font(size, weight::BOLD);
            let fitted = fit(p, &words, &font, rect.width());
            let at = rect.center();
            for (dx, dy) in [(-2.0, 0.0), (2.0, 0.0), (0.0, -2.0), (0.0, 2.0), (0.0, 3.0)] {
                p.text(at + vec2(dx, dy), Align2::CENTER_CENTER, &fitted, font.clone(), theme::alpha(Color32::BLACK, 0.45));
            }
            p.text(at, Align2::CENTER_CENTER, fitted, font, Color32::WHITE);
        }
        Look::CameraRecord => {
            let tint = theme::REC;
            let live = stop_shown(facts);
            let dim = facts.rec_stopping || (!live && facts.capture_busy);
            camera_tile_back(p, rect, hovered && !dim, pressed && !dim, live.then_some(tint), dim);
            if live {
                let top = rect.center().y - 9.0;
                if facts.rec_stopping || facts.rec_starting {
                    // Starting or stopping: what it is doing as its name, a sign of it over that (a spinner while it saves, its square while it starts: a press stops it).
                    if facts.rec_stopping {
                        widgets::icon(p, pos2(rect.center().x, top), icons::CIRCLE_NOTCH, 20.0, look::muted());
                    } else {
                        p.tile_filled(Rect::from_center_size(pos2(rect.center().x, top), Vec2::splat(14.0)), look::radius(2.5), Color32::WHITE);
                    }
                    camera_label(p, rect, if facts.rec_stopping { tr("Stopping…") } else { tr("Starting…") }, if dim { look::muted() } else { look::label() });
                } else {
                    // What a press does now is Stop: a square, the clock beside it over its name.
                    let words = clock(facts.recording_seconds.unwrap_or(0));
                    let font = look::font(13.0, weight::BOLD);
                    let wide = p.layout_no_wrap(words.clone(), font.clone(), Color32::WHITE).size().x;
                    let from = rect.center().x - (wide + 18.0) / 2.0;
                    p.tile_filled(Rect::from_center_size(pos2(from + 5.5, top), Vec2::splat(11.0)), look::radius(2.0), Color32::WHITE);
                    p.text(pos2(from + 18.0, top), Align2::LEFT_CENTER, words, font, Color32::WHITE);
                    camera_label(p, rect, tr_ctx("stop recording", "Stop"), look::label());
                }
            } else {
                let at = pos2(rect.center().x, rect.center().y - 9.0);
                p.circle_stroke(at, 10.5, Stroke::new(2.0, if dim { theme::fg_4() } else { theme::alpha(tint, 0.6) }));
                p.circle_filled(at, 6.5, if dim { theme::fg_4() } else { tint });
                camera_label(p, rect, tr("Manual 3D pic"), if dim { theme::fg_4() } else { look::label() });
            }
        }
        Look::CameraVideo | Look::CameraFirstPerson => {
            use crate::state::VideoRecState;
            let tint = theme::REC;
            let first_person = item.look == Look::CameraFirstPerson;
            let state = facts.camera.video_of(first_person);
            let live = state != VideoRecState::Idle;
            let other = facts.camera.other_video(first_person).is_some();
            let dim = other || state == VideoRecState::Stopping;
            camera_tile_back(p, rect, hovered && !dim, pressed && !dim, live.then_some(tint), dim);
            let top = rect.center().y - 9.0;
            match state {
                VideoRecState::Recording => {
                    let words = clock(facts.camera.video_seconds as u32);
                    let font = look::font(13.0, weight::BOLD);
                    let wide = p.layout_no_wrap(words.clone(), font.clone(), Color32::WHITE).size().x;
                    // (Clear of the microphone in Video's corner.)
                    let aside = if !first_person && facts.camera.mic.is_some() { 7.0 } else { 0.0 };
                    let from = rect.center().x - (wide + 18.0) / 2.0 - aside;
                    p.tile_filled(Rect::from_center_size(pos2(from + 5.5, top), Vec2::splat(11.0)), look::radius(2.0), Color32::WHITE);
                    p.text(pos2(from + 18.0, top), Align2::LEFT_CENTER, words, font, Color32::WHITE);
                    camera_label(p, rect, if facts.camera.video_mic() { tr("Mic on") } else { tr_ctx("stop recording", "Stop") }, look::label());
                }
                VideoRecState::Starting => {
                    p.tile_filled(Rect::from_center_size(pos2(rect.center().x, top), Vec2::splat(14.0)), look::radius(2.5), Color32::WHITE);
                    camera_label(p, rect, if facts.camera.video_mic() { tr("Mic on") } else { tr("Starting…") }, look::label());
                }
                VideoRecState::Stopping => {
                    widgets::icon(p, pos2(rect.center().x, top), icons::CIRCLE_NOTCH, 20.0, look::muted());
                    camera_label(p, rect, tr("Stopping…"), look::muted());
                }
                VideoRecState::Idle => {
                    let (icon, name) = if first_person { (icons::VIDEO_CAMERA, tr(camera_cluster::FIRST_PERSON)) } else { (icons::FILM_STRIP, tr("Video")) };
                    widgets::icon(p, pos2(rect.center().x, top), icon, 22.0, if other { theme::fg_4() } else { theme::mix(tint, Color32::WHITE, 0.2) });
                    camera_label(p, rect, name, if other { theme::fg_4() } else { look::label() });
                }
            }
        }
        Look::CameraFraming => {
            let tint = look::accent();
            let on = facts.camera.framing.is_active() || facts.camera.framing_open;
            let chip = rect.shrink2(vec2(3.0, 3.0));
            let round = look::radius(chip.height() / 2.0);
            let fill = if pressed { 0.45 } else if hovered { 0.32 } else if on { 0.22 } else { 0.0 };
            p.tile_filled(chip, round, theme::mix(look::tile(), tint, fill));
            p.tile_stroke(chip, round, Stroke::new(if hovered { 1.5 } else { 1.0 }, theme::alpha(if on { tint } else { Color32::WHITE }, if hovered { 0.95 } else if on { 0.65 } else { 0.25 })), egui::StrokeKind::Inside);
            let words = facts.camera.framing.ratio_label().map(str::to_string).unwrap_or_else(|| tr(framing_picker::FRAMING).to_string());
            let font = look::font(11.5, weight::BOLD);
            let fitted = fit(p, &words, &font, (chip.width() - 28.0).max(20.0));
            let wide = measure(&fitted, &font) + 18.0;
            let left = chip.center().x - wide / 2.0;
            let y = chip.center().y;
            widgets::icon(p, pos2(left + 7.0, y), icons::CROP, 13.0, if on { Color32::WHITE } else { look::muted() });
            p.text(pos2(left + 18.0, y), Align2::LEFT_CENTER, fitted, font, if on { Color32::WHITE } else { look::label() });
        }
        Look::CameraGuide => {
            let aspect = if facts.camera.aspect > 0.1 { facts.camera.aspect } else { 16.0 / 9.0 };
            framing_picker::draw_guide(p, rect, facts.camera.framing, aspect);
        }
        Look::FramingCard => framing_picker::draw_card(p, rect),
        Look::FramingNone => framing_picker::draw_none(p, rect, !facts.camera.framing.is_active(), hovered, pressed),
        Look::FramingChoice(guide) => framing_picker::draw_choice(p, rect, guide, facts.camera.framing == guide, hovered, pressed),
        Look::FramingCropToggle => framing_picker::draw_crop_toggle(p, rect, facts.camera.crop_to_guide, facts.camera.framing.is_active(), hovered, pressed),
        Look::CameraOrb(_) | Look::CameraArc(_) | Look::CameraChip(_) => camera_cluster::draw(p, item, facts, hovered, pressed),
        Look::CameraLinks => draw_links_tile(p, rect, &facts.camera.links, hovered, pressed),
        Look::LinksCard => links_picker::draw_card(p, rect, facts),
        Look::LinksPicture => links_picker::draw_picture(p, rect, facts),
        Look::PictureKeep => links_picker::draw_keep(p, rect, hovered, pressed),
        Look::LinkRow(i) => links_picker::draw_row(p, rect, links_picker::links(facts).get(i), hovered, pressed),
        Look::CameraQr => {
            let looking = facts.camera.qr != CameraQr::Off;
            let tint = if matches!(facts.camera.qr, CameraQr::NoPicture(_)) { theme::WARN } else { theme::INDIGO };
            camera_tile_back(p, rect, hovered, pressed, looking.then_some(tint), false);
            let label = if facts.camera.qr_takes_a_picture() { tr("Take a picture") } else if looking { tr_ctx("stop looking for a code", "Stop") } else { tr("QR code") };
            camera_tile_face(p, rect, Some(icons::QR_CODE), "", label, if looking { Color32::WHITE } else { theme::mix(tint, Color32::WHITE, 0.3) }, false);
        }
        Look::CameraTranslate => {
            // The page's On button's stages on the tile (batch 1205: it said Stop while nothing was ever read); pressed, it still stops.
            let tile = crate::translate_words::camera_tile(&facts.translate);
            let on = facts.translate.camera;
            let tint = if tile.tone == crate::translate_words::OnTone::Problem { theme::WARN } else { theme::INDIGO };
            camera_tile_back(p, rect, hovered, pressed, on.then_some(tint), false);
            let icon = match tile.tone {
                crate::translate_words::OnTone::Busy => icons::CIRCLE_NOTCH,
                crate::translate_words::OnTone::Problem => icons::WARNING,
                _ => icons::TRANSLATE,
            };
            camera_tile_face(p, rect, Some(icon), "", &tile.word, if on { Color32::WHITE } else { theme::mix(tint, Color32::WHITE, 0.3) }, false);
        }
        Look::CameraKit(kit) => {
            // As the other tiles of the column (icon over its name), in the accent: the ways to take 3D pictures, beside the locked ones.
            let tint = look::accent();
            let (icon, label, off) = match kit {
                Kit::Demo => match &facts.camera.demo {
                    Some(DemoSwitch::Busy) => (icons::CIRCLE_NOTCH, tr("Switching avatar…"), true),
                    Some(DemoSwitch::Failed(_)) => (icons::ARROW_CLOCKWISE, tr("Try again"), false),
                    Some(_) => (icons::PERSON_ARMS_SPREAD, tr(WEAR_THE_DEMO_AVATAR), false),
                    None => (icons::PERSON_ARMS_SPREAD, tr(WEAR_THE_DEMO_AVATAR), true),
                },
                Kit::Add => (icons::N4N0_MARK, tr(ADD_N4N0_TO_MY_AVATAR), false),
            };
            camera_tile_back(p, rect, hovered && !off, pressed && !off, None, off);
            kit_tile_face(p, rect, icon, label, if off { theme::fg_4() } else { theme::mix(tint, Color32::WHITE, 0.3) }, if off { theme::fg_4() } else { look::label() });
        }
        Look::CameraLineUp => {
            // Offered: a quiet tile's pill, as the page's own buttons are, never louder than the camera. Under way: Done, in the accent.
            let on = facts.camera.line_up == LineUp::On;
            let round = look::radius(rect.height() / 2.0);
            let tint = look::accent();
            let fill = match (on, pressed, hovered) {
                (true, true, _) => theme::mix(tint, Color32::BLACK, 0.2),
                (true, false, true) => theme::mix(tint, Color32::WHITE, 0.12),
                (true, false, false) => tint,
                (false, true, _) => look::tile_down(),
                (false, false, true) => look::tile_hover(),
                (false, false, false) => look::tile(),
            };
            p.tile_filled(rect, round, fill);
            if hovered && !on {
                p.tile_stroke(rect.shrink(0.75), round, Stroke::new(1.5, tint), egui::StrokeKind::Middle);
            }
            let ink = if on { look::on_accent() } else { look::label() };
            // Not under way: the icon alone, round (what it does is said in the caption when pointed at).
            if !on {
                widgets::icon(p, rect.center(), icons::FRAME_CORNERS, 17.0, ink);
                return;
            }
            let (icon, words) = (icons::CHECK, tr("Done"));
            let font = look::font(13.0, weight::BOLD);
            let words = fit(p, words, &font, rect.width() - 40.0);
            let wide = p.layout_no_wrap(words.clone(), font.clone(), ink).size().x + 22.0;
            let from = rect.center().x - wide / 2.0;
            widgets::icon(p, pos2(from + 8.0, rect.center().y), icon, 16.0, ink);
            p.text(pos2(from + 22.0, rect.center().y), Align2::LEFT_CENTER, words, font, ink);
        }
        Look::CameraLineUpReset => {
            // Quiet beside Done, as a page's second button is.
            let round = look::radius(rect.height() / 2.0);
            p.tile_filled(rect, round, if pressed { look::tile_down() } else if hovered { look::tile_hover() } else { look::tile() });
            if hovered {
                p.tile_stroke(rect.shrink(0.75), round, Stroke::new(1.5, look::accent()), egui::StrokeKind::Middle);
            }
            let font = look::font(13.0, weight::SEMIBOLD);
            let (said, icon) = (tr("Reset"), icons::ARROW_COUNTER_CLOCKWISE);
            let words = fit(p, said, &font, rect.width() - 40.0);
            let wide = p.layout_no_wrap(words.clone(), font.clone(), look::label()).size().x + 22.0;
            let from = rect.center().x - wide / 2.0;
            widgets::icon(p, pos2(from + 8.0, rect.center().y), icon, 16.0, look::label());
            p.text(pos2(from + 22.0, rect.center().y), Align2::LEFT_CENTER, words, font, look::label());
        }
        Look::Pattern => crate::overlay::orbit::camera_reposition::paint_markers(p, rect),
        Look::LineUp => {
            // The scanning corners' shape in the accent, a round handle on each: they are what is dragged, and a corner resizes. Nothing over the
            // picture itself, which is what they are lined up with.
            let tint = look::accent();
            let arm = 36.0;
            // In by the handles' size, so that none is cut by the part's edge.
            let r = rect.shrink(8.0);
            for (corner, (dx, dy)) in [(r.left_top(), (1.0, 1.0)), (r.right_top(), (-1.0, 1.0)), (r.left_bottom(), (1.0, -1.0)), (r.right_bottom(), (-1.0, -1.0))] {
                let points = vec![corner + vec2(0.0, dy * arm), corner, corner + vec2(dx * arm, 0.0)];
                p.add(egui::Shape::line(points.clone(), Stroke::new(8.0, Color32::from_black_alpha(110))));
                p.add(egui::Shape::line(points, Stroke::new(5.0, tint)));
                p.circle_filled(corner, 7.5, Color32::from_black_alpha(110));
                p.circle_filled(corner, 5.5, tint);
            }
        }
        Look::Scan => {
            // Four corners just off the camera's picture: it is looking for a code, and nothing lies over what it sees. A dark edge under each keeps it on a bright world.
            let tint = if matches!(facts.camera.qr, CameraQr::NoPicture(_)) { theme::WARN } else { theme::mix(theme::INDIGO, Color32::WHITE, 0.25) };
            let arm = 30.0;
            let r = rect.shrink(2.5);
            for (corner, (dx, dy)) in [(r.left_top(), (1.0, 1.0)), (r.right_top(), (-1.0, 1.0)), (r.left_bottom(), (1.0, -1.0)), (r.right_bottom(), (-1.0, -1.0))] {
                let points = vec![corner + vec2(0.0, dy * arm), corner, corner + vec2(dx * arm, 0.0)];
                p.add(egui::Shape::line(points.clone(), Stroke::new(7.0, Color32::from_black_alpha(110))));
                p.add(egui::Shape::line(points, Stroke::new(4.0, tint)));
            }
        }
        Look::WebTitle => {
            let Some(web) = &facts.camera.web else { return };
            let round = look::radius(rect.height() / 2.0);
            p.tile_filled(rect, round, look::panel());
            let (icon, ink) = match web.state {
                WebState::Loading => (icons::CIRCLE_NOTCH, look::muted()),
                // Shown while the rest of it still loads: the turning mark says so.
                WebState::Shown if web.busy => (icons::CIRCLE_NOTCH, theme::mix(theme::INDIGO, Color32::WHITE, 0.3)),
                WebState::Shown => (icons::GLOBE, theme::mix(theme::INDIGO, Color32::WHITE, 0.3)),
                WebState::Slow | WebState::Failed(_) => (icons::WARNING, theme::WARN),
            };
            widgets::icon(p, pos2(rect.left() + 18.0, rect.center().y), icon, 16.0, ink);
            let name = if web.title.trim().is_empty() { web_host(&web.url) } else { web.title.clone() };
            let font = look::font(13.5, weight::SEMIBOLD);
            p.text(pos2(rect.left() + 34.0, rect.center().y), Align2::LEFT_CENTER, fit(p, &name, &font, rect.width() - 46.0), font, look::label());
        }
        Look::WebButton { icon, label } => {
            let round = look::radius(rect.height() / 2.0);
            p.tile_filled(rect, round, if pressed { look::tile_down() } else if hovered { look::tile_hover() } else { look::tile() });
            if hovered {
                p.tile_stroke(rect.shrink(0.75), round, Stroke::new(1.5, look::accent()), egui::StrokeKind::Middle);
            }
            let font = look::font(13.0, weight::SEMIBOLD);
            let words = fit(p, label, &font, rect.width() - 42.0);
            let wide = p.layout_no_wrap(words.clone(), font.clone(), look::label()).size().x + 24.0;
            let from = rect.center().x - wide / 2.0;
            widgets::icon(p, pos2(from + 8.0, rect.center().y), icon, 16.0, look::label());
            p.text(pos2(from + 24.0, rect.center().y), Align2::LEFT_CENTER, words, font, look::label());
        }
        Look::Web => {
            let Some(web) = &facts.camera.web else { return };
            let round = look::radius(look::RADIUS);
            match (&web.state, web.picture) {
                (WebState::Shown, Some(id)) => {
                    p.add(egui::epaint::RectShape::filled(rect, round, Color32::WHITE).with_texture(id, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))));
                }
                (WebState::Slow, _) => {
                    p.tile_filled(rect, round, look::opaque());
                    let c = rect.center();
                    widgets::icon(p, c - vec2(0.0, 46.0), icons::CLOCK, 40.0, look::muted());
                    text(p, c, Align2::CENTER_CENTER, &fit(p, tr("This page is slow to open"), &look::font(17.0, weight::BOLD), rect.width() - 40.0), 17.0, weight::BOLD, look::label());
                    wrapped_center(p, c + vec2(0.0, 26.0), tr("It is still trying. Try again, or open it in your computer's browser."), rect.width() - 60.0);
                    let small = look::font(12.5, weight::MEDIUM);
                    p.text(c + vec2(0.0, 78.0), Align2::CENTER_CENTER, fit(p, &web_host(&web.url), &small, rect.width() - 40.0), small, look::muted());
                }
                (WebState::Failed(_), _) => {
                    p.tile_filled(rect, round, look::opaque());
                    let c = rect.center();
                    widgets::icon(p, c - vec2(0.0, 46.0), icons::WARNING_CIRCLE, 40.0, theme::WARN);
                    text(p, c, Align2::CENTER_CENTER, &fit(p, tr("This page could not open"), &look::font(17.0, weight::BOLD), rect.width() - 40.0), 17.0, weight::BOLD, look::label());
                    // What the engine says is for the log: here, plain words.
                    wrapped_center(p, c + vec2(0.0, 26.0), tr("The site did not answer, or the link no longer works."), rect.width() - 60.0);
                    wrapped_center(p, c + vec2(0.0, 70.0), tr("Open in browser shows it on your computer."), rect.width() - 60.0);
                }
                _ => {
                    p.tile_filled(rect, round, look::opaque());
                    let c = rect.center();
                    widgets::icon(p, c - vec2(0.0, 30.0), icons::CIRCLE_NOTCH, 34.0, look::muted());
                    text(p, c + vec2(0.0, 12.0), Align2::CENTER_CENTER, tr("Opening the page…"), 16.0, weight::SEMIBOLD, look::label());
                    let small = look::font(12.5, weight::MEDIUM);
                    p.text(c + vec2(0.0, 36.0), Align2::CENTER_CENTER, fit(p, &web_host(&web.url), &small, rect.width() - 40.0), small, look::muted());
                }
            }
        }
        Look::Video(i) => {
            let Some(video) = facts.videos.get(i) else { return };
            let clip = p.with_clip_rect(Rect::from_min_max(pos2(0.0, RESULTS_TOP), pos2(1024.0, 576.0)));
            let radii = [theme::squircle(14.0); 4];
            let picture = Rect::from_min_size(rect.min + vec2(0.0, (rect.height() - RESULT_PICTURE * 9.0 / 16.0) / 2.0), vec2(RESULT_PICTURE, RESULT_PICTURE * 9.0 / 16.0));
            match video.picture {
                Some(id) => squircle_picture(&clip, picture, radii, id, cover_uv(picture.size()), if pressed { Color32::from_gray(200) } else { Color32::WHITE }),
                None => {
                    orbiters_ui::paint::fill_convex(&clip, &orbiters_ui::paint::squircle_points_corners(picture, radii), |_| theme::ink_750());
                    widgets::icon(&clip, picture.center(), icons::YOUTUBE_LOGO, 40.0, look::muted());
                }
            }
            if hovered {
                clip.tile_stroke(picture.shrink(1.0), look::radius(14.0), Stroke::new(2.0, look::accent()), egui::StrokeKind::Middle);
            }
            if let Some(duration) = &video.duration {
                let font = look::font(14.0, weight::SEMIBOLD);
                let wide = clip.layout_no_wrap(duration.clone(), font.clone(), Color32::WHITE).size().x;
                let chip = Rect::from_min_size(picture.right_bottom() - vec2(wide + 20.0, 32.0), vec2(wide + 12.0, 24.0));
                clip.tile_filled(chip, look::radius(6.0), Color32::from_black_alpha(190));
                clip.text(chip.center(), Align2::CENTER_CENTER, duration, font, look::label());
            }
            // Two lines: results for one search look alike, and their words are what tells them apart.
            // Three lines, always: results for one search are told apart by their words (round 12's judges still found them cut at two).
            // Its words have the row's width up to its actions: the title on two lines, its channel under it, both centred on the picture.
            let left = picture.right() + 16.0;
            let room = rect.right() - RESULT_ACTION_W - 20.0 - left;
            let mut job = egui::text::LayoutJob::simple(video.title.clone(), look::font(18.0, weight::BOLD), look::label(), room);
            job.wrap.max_rows = 2;
            job.wrap.overflow_character = Some('\u{2026}');
            let title = clip.layout_job(job);
            let high = title.size().y;
            let top = rect.center().y - (high + 26.0) / 2.0;
            clip.galley(pos2(left, top), title, look::label());
            let font = look::font(15.5, weight::MEDIUM);
            clip.text(pos2(left, top + high + 14.0), Align2::LEFT_CENTER, fit(&clip, &video.channel, &font, room), font, Color32::from_gray(200));
            // A line between rows, as a list has.
            clip.line_segment([pos2(rect.left(), rect.bottom() + 6.0), pos2(rect.right(), rect.bottom() + 6.0)], Stroke::new(1.0, Color32::from_white_alpha(18)));
        }
        Look::VideoCopy(i) => {
            let clip = p.with_clip_rect(Rect::from_min_max(pos2(0.0, RESULTS_TOP), pos2(1024.0, 576.0)));
            // The green accent one (request 27), and quieter in a list of many (round 15's judges: a column of solid green buttons): green words on a soft green,
            // an outline of it. Solid when pointed at, and once copied it says so.
            let copied = facts.video_copied == Some(i);
            let radius = look::radius(rect.height() / 2.0);
            if copied || pressed || hovered {
                let fill = if copied { theme::mix(look::accent(), Color32::WHITE, 0.6) } else if pressed { theme::mix(look::accent(), Color32::BLACK, 0.25) } else { look::accent() };
                clip.tile_filled(rect, radius, fill);
                let (words, font) = fitted(p, if copied { tr("Copied") } else { tr("Copy link") }, 16.0, weight::BOLD, rect.width() - 24.0, 13.5);
                clip.text(rect.center(), Align2::CENTER_CENTER, words, font, look::on_accent());
            } else {
                // At rest in the accent, deep, as every row's own action is (docs/overlay-design.md, "Buttons"): one shape, no outline.
                if look::retro() {
                    clip.tile_filled(rect, radius, theme::alpha(look::accent(), 0.16));
                    clip.tile_stroke(rect.shrink(0.75), radius, Stroke::new(1.5, look::accent()), egui::StrokeKind::Middle);
                } else {
                    clip.tile_filled(rect, radius, look::tonal(look::accent(), look::Tone::Rest));
                }
                let (words, font) = fitted(p, tr("Copy link"), 16.0, weight::BOLD, rect.width() - 24.0, 13.5);
                clip.text(rect.center(), Align2::CENTER_CENTER, words, font, if look::retro() { theme::mix(look::accent(), Color32::WHITE, 0.25) } else { look::bright(look::accent()) });
            }
        }
        Look::Timeline => {
            let Some((at, of)) = facts.music_times.filter(|t| t.1 > 0) else { return };
            let done = (at as f32 / of as f32).clamp(0.0, 1.0);
            let tall = if (hovered || pressed) && facts.can_seek { 16.0 } else { 12.0 };
            let lane = timeline_bar(rect);
            let bar = Rect::from_center_size(lane.center(), vec2(lane.width(), tall));
            p.tile_filled(bar, look::radius(tall / 2.0), Color32::from_white_alpha(36));
            p.tile_filled(Rect::from_min_size(bar.min, vec2(bar.width() * done, tall)), look::radius(tall / 2.0), theme::VIOLET);
            if facts.can_seek {
                p.circle_filled(pos2(bar.left() + bar.width() * done, bar.center().y), if hovered || pressed { 15.0 } else { 12.0 }, look::label());
            }
            text(p, pos2(rect.right(), bar.center().y), Align2::RIGHT_CENTER, &format!("{} / {}", minutes(at), minutes(of)), 19.0, weight::SEMIBOLD, look::label());
        }
        Look::ScrollBar => {
            let Some(sheet) = facts.sheet else { return };
            let Some((top, track, knob)) = scroll_bar(sheet, facts) else { return };
            let max = max_scroll(sheet, facts);
            // Past an end its knob is squeezed against that end, as far as the list has gone.
            let past = (-facts.gallery_scroll).max(facts.gallery_scroll - max).max(0.0);
            let knob = (knob - past * 0.6).max(14.0);
            let y = top + (track - knob) * (facts.gallery_scroll / max).clamp(0.0, 1.0);
            let (width, alpha) = if hovered || pressed { (16.0, 200) } else { (12.0, 120) };
            p.tile_filled(Rect::from_min_size(pos2(rect.center().x - width / 2.0, y), vec2(width, knob)), look::radius(width / 2.0), Color32::from_white_alpha(alpha));
        }
        Look::SmallView => {
            let radius = look::radius(rect.height() / 2.0);
            p.tile_filled(rect, radius, if hovered { look::tile_hover() } else { look::tile() });
            // As wide as its longer words ([`head`]); cut only should a font not be the one measured.
            let font = head_pill_font(facts);
            let words = if facts.view_small { tr("Around you") } else { tr_ctx("view", "Small") };
            p.text(rect.center(), Align2::CENTER_CENTER, fit(p, words, &font, rect.width() - HEAD_PILL_PAD), font, look::label());
        }
        Look::HideView => {
            let radius = look::radius(rect.height() / 2.0);
            p.tile_filled(rect, radius, if hovered { look::accent_soft() } else { look::tile() });
            p.tile_stroke(rect, radius, Stroke::new(1.5, look::accent()), egui::StrokeKind::Inside);
            let font = head_pill_font(facts);
            p.text(rect.center(), Align2::CENTER_CENTER, fit(p, tr("Hide 3D"), &font, rect.width() - HEAD_PILL_PAD), font, look::accent());
        }
        Look::VideoDrop => {
            let clip = p.with_clip_rect(Rect::from_min_max(pos2(0.0, RESULTS_TOP), pos2(1024.0, 576.0)));
            // Greyed where the avatar is known not to drop a card, as History's (batch 1129 D): pointed at, the caption says why.
            draw_round_action(&clip, rect, icons::HAND_DEPOSIT, false, !facts.drop_why.greyed(), hovered, pressed, tr("Drop in world"));
        }
        Look::VideoPlay(_) => {
            let clip = p.with_clip_rect(Rect::from_min_max(pos2(0.0, RESULTS_TOP), pos2(1024.0, 576.0)));
            draw_play_action(&clip, rect, facts, hovered, pressed);
        }
        Look::HistoryButton => history_sheet::draw_round_button(p, rect, hovered, pressed),
        Look::AvatarGunTile(_) | Look::AvatarGunRetry | Look::AvatarGunConnect => avatar_gun_sheet::draw_item(p, item, facts, hovered, pressed),
        Look::StatusButton(_) => status_sheet::draw_item(p, item, hovered, pressed),
        Look::FootprintOff(_) => footprint_sheet::draw_item(p, item, hovered, pressed),
        Look::FootprintView(view) => footprint_sheet::draw_tab(p, rect, view, facts.footprint.view == view, hovered),
        Look::ProblemWhat(_) | Look::ProblemField | Look::ProblemMic | Look::ProblemPicture | Look::ProblemSend | Look::ProblemAgain | Look::ProblemKey(_) => problem_sheet::draw_item(p, item, facts, hovered, pressed),
        Look::PublicAvatarTile(_) | Look::PublicAvatarField | Look::PublicAvatarChip | Look::PublicAvatarKey | Look::PublicAvatarButton => public_avatars_sheet::draw_item(p, item, facts, hovered, pressed),
        Look::SocialRow(_) | Look::SocialWorld | Look::SocialPerson(_) | Look::SocialButton(_) | Look::SocialWith(_) | Look::SocialField | Look::SocialFind | Look::SocialFindClear | Look::SocialMic | Look::SocialSend | Look::SocialAttach | Look::SocialAttached | Look::SocialKeyCap(_) | Look::SocialBubble(_) | Look::SocialAct(_) | Look::SocialReasonPill(_) | Look::SocialIncludeToggle | Look::SocialReportButton(_) | Look::SocialHeatmapStrip | Look::SocialHeatmapCollapse | Look::SocialHeatmapPeriod(_) | Look::SocialWithN4n0 | Look::SocialPlayButton | Look::SocialPlayStop | Look::SocialPlayTile(_) | Look::SocialPlayDismiss(_) => {
            social_sheet::draw_item(p, item, facts, hovered, pressed)
        }
        Look::SocialLive | Look::SocialLiveFace(_) => social_sheet::draw_tile(p, item, facts, hovered, pressed),
        Look::WingSocialFace(_) | Look::WingSocialMore | Look::WingSocialField | Look::WingSocialMic => social_sheet::draw_wing(p, item, facts, hovered, pressed),
        Look::HistoryBack | Look::HistoryRow(_) | Look::HistoryCopy(_) | Look::HistoryDrop(_) | Look::HistoryPlay(_) => history_sheet::draw_item(p, item, facts, hovered, pressed),
        Look::Back => {
            // What was searched, as a field: it can be changed from here.
            let radius = look::radius(rect.height() / 2.0);
            p.tile_filled(rect, radius, if hovered { look::tile_hover() } else { look::tile() });
            p.tile_stroke(rect.shrink(0.5), radius, Stroke::new(1.0, Color32::from_white_alpha(if hovered { 110 } else { 44 })), egui::StrokeKind::Inside);
            widgets::icon(p, pos2(rect.left() + 24.0, rect.center().y), icons::MAGNIFYING_GLASS, 21.0, look::label());
            let font = look::font(18.0, weight::SEMIBOLD);
            let shown = fit(p, &facts.videos_for, &font, rect.width() - 170.0);
            p.text(pos2(rect.left() + 46.0, rect.center().y), Align2::LEFT_CENTER, shown, font, look::label());
            p.text(pos2(rect.right() - 18.0, rect.center().y), Align2::RIGHT_CENTER, tr("Search again"), look::font(15.0, weight::SEMIBOLD), if hovered { look::accent() } else { look::label() });
            // What the two buttons on every result are for, said once, beside the search (round 15's judges).
            // Large enough to read beside the buttons it explains (the round 16 pre-check found it about 9 px).
            let font = look::font(17.5, weight::SEMIBOLD);
            let x = rect.right() + 16.0;
            let room = 1000.0 - x;
            let second_line = facts.offers_hand_player() || facts.drop_why.visible();
            let y = if second_line { rect.center().y - 10.0 } else { rect.center().y };
            p.text(pos2(x, y), Align2::LEFT_CENTER, fit(p, tr("Copy link: for the world's player"), &font, room), font.clone(), theme::mix(look::accent(), Color32::WHITE, 0.3));
            // The second line follows the buttons shown: Drop is hidden without N4N0, and the hand player then says why it is greyed.
            let second = if !facts.offers_hand_player() {
                tr("Drop in world: a card anyone can grab")
            } else if facts.player_why.greyed() {
                facts.player_why.name()
            } else if !facts.drop_why.visible() || matches!(facts.pointed, Some(Action::VideoPlay(_))) {
                if facts.player_why == crate::hand_player::PlayerWhy::Can { tr("Hand player: plays it on your avatar") } else { tr(crate::hand_player::place::PLAY_ON_DESKTOP) }
            } else {
                tr("Drop in world: a card anyone can grab")
            };
            if second_line {
                p.text(pos2(x, rect.center().y + 11.0), Align2::LEFT_CENTER, fit(p, second, &font, room), font, look::label());
            }
        }
        Look::TalkCard(i, j) => {
            let cited = facts.talk_refs.get(i).and_then(|r| r.get(j));
            let Some((label, glyph, can)) = cited.and_then(|c| talk_card_act(c, facts)) else { return };
            // An Invite me pressed here or on the instances' chips: how it goes, on it (batch 1201 A).
            let invite = match cited {
                Some(orbiters_n4n0::cited::Cited::Instance { location, .. }) => facts.invite_chip.as_ref().filter(|(at, _)| at == location).map(|(_, state)| *state),
                _ => None,
            };
            let (label, glyph, fill, ink) = match invite {
                Some(InviteChip::Asking) => (tr("Sending…"), icons::PAPER_PLANE_TILT, theme::mix(look::opaque(), look::accent(), 0.3), look::label()),
                Some(InviteChip::Sent) => (tr("Invited"), icons::CHECK_CIRCLE, look::accent(), look::on_accent()),
                Some(InviteChip::Failed) => (tr("Not sent"), icons::WARNING_CIRCLE, theme::mix(look::opaque(), theme::DANGER, 0.3), look::label()),
                None => {
                    let fill = if !can { look::tile() } else if pressed { theme::mix(look::accent(), Color32::BLACK, 0.2) } else if hovered { look::tile_hover() } else { theme::mix(look::tile(), look::accent(), 0.35) };
                    (label, glyph, fill, if can { look::label() } else { look::muted() })
                }
            };
            p.tile_filled(rect, look::radius(rect.height() / 2.0), fill);
            let (words, font) = fitted(p, label, 17.0, weight::SEMIBOLD, rect.width() - 56.0, 13.0);
            let wide = p.layout_no_wrap(words.clone(), font.clone(), ink).size().x;
            let left = rect.center().x - (wide + 28.0) / 2.0;
            if invite == Some(InviteChip::Asking) {
                orbiters_ui::feedback::spinner(p, pos2(left + 9.0, rect.center().y), 7.5, 2.2, look::accent());
            } else {
                widgets::icon(p, pos2(left + 9.0, rect.center().y), glyph, 18.0, ink);
            }
            p.text(pos2(left + 28.0, rect.center().y), Align2::LEFT_CENTER, words, font, ink);
        }
        Look::RetryTurn => {
            let (label, can) = facts.talk_retry.as_ref().map(|(_, l, c)| (l.as_str(), *c)).unwrap_or(("", false));
            let fill = if !can { look::tile() } else if pressed { theme::mix(look::accent(), Color32::BLACK, 0.2) } else { look::accent() };
            p.tile_filled(rect, look::radius(rect.height() / 2.0), fill);
            if can && hovered && !pressed {
                p.tile_stroke(rect, look::radius(rect.height() / 2.0), Stroke::new(2.0, Color32::from_white_alpha(120)), egui::StrokeKind::Inside);
            }
            let ink = if can { look::on_accent() } else { look::muted() };
            let (words, font) = fitted(p, label, 17.0, weight::SEMIBOLD, rect.width() - 60.0, 13.0);
            let wide = p.layout_no_wrap(words.clone(), font.clone(), ink).size().x;
            let left = rect.center().x - (wide + 28.0) / 2.0;
            widgets::icon(p, pos2(left + 9.0, rect.center().y), icons::ARROW_CLOCKWISE, 18.0, ink);
            p.text(pos2(left + 28.0, rect.center().y), Align2::LEFT_CENTER, words, font, ink);
        }
        Look::AskAnswer(yes) => {
            let fill = if yes { if pressed { theme::mix(look::accent(), Color32::BLACK, 0.2) } else { look::accent() } } else if hovered { look::tile_hover() } else { look::tile() };
            p.tile_filled(rect, look::radius(rect.height() / 2.0), fill);
            if yes && hovered && !pressed {
                p.tile_stroke(rect, look::radius(rect.height() / 2.0), Stroke::new(2.0, Color32::from_white_alpha(120)), egui::StrokeKind::Inside);
            }
            let (glyph, words, ink) = if yes { (icons::CHECK, tr("Yes, do it"), look::on_accent()) } else { (icons::X, tr("No, leave it"), look::label()) };
            let (words, font) = fitted(p, words, 16.0, weight::SEMIBOLD, rect.width() - 52.0, 13.0);
            let wide = p.layout_no_wrap(words.clone(), font.clone(), ink).size().x;
            let left = rect.center().x - (wide + 26.0) / 2.0;
            widgets::icon(p, pos2(left + 9.0, rect.center().y), glyph, 18.0, ink);
            p.text(pos2(left + 26.0, rect.center().y), Align2::LEFT_CENTER, words, font, ink);
        }
        Look::TalkMic => {
            // The way out of the line it stands on ([`super::talk_silent_rect`]): in the accent, for a laser.
            let fill = if pressed { theme::mix(look::accent(), Color32::BLACK, 0.2) } else { look::accent() };
            p.tile_filled(rect, look::radius(rect.height() / 2.0), fill);
            if hovered && !pressed {
                p.tile_stroke(rect, look::radius(rect.height() / 2.0), Stroke::new(2.0, Color32::from_white_alpha(120)), egui::StrokeKind::Inside);
            }
            let words = if facts.talk_hears.is_some() { tr("Use that one") } else { tr("Choose a microphone") };
            let (words, font) = fitted(p, words, 16.0, weight::SEMIBOLD, rect.width() - 24.0, 12.0);
            p.text(rect.center(), Align2::CENTER_CENTER, words, font, look::on_accent());
        }
        Look::TalkButton => {
            // Ask N4N0's page's large microphone (batch 1202: the composer's prominent control on N4N0's conversation in Social): its
            // state in words beside it, green while it hears you, a press or a hold as before ([`Action::TalkToggle`]).
            let rest = if pressed { look::tile_down() } else if hovered { look::tile_hover() } else { look::tile() };
            let (fill, ink, first, second): (Color32, Color32, &str, &str) = match facts.talk {
                TalkNow::Ready => (theme::mix(rest, look::accent(), 0.16), look::label(), tr("Press to talk"), tr("Press again when you are done")),
                TalkNow::GettingReady(why) => (rest, look::label(), tr("Getting ready"), tr(why)),
                TalkNow::Waiting => (rest, look::accent(), tr("Listening for you"), tr("Just start talking")),
                TalkNow::Silent => (rest, theme::WARN, tr("Nothing heard yet"), if facts.talk_auto { tr("It listens all the same") } else { tr("Press when you are done") }),
                TalkNow::Unheard => (rest, theme::WARN, tr("Nothing was heard"), tr("Press to talk again")),
                TalkNow::Listening(_) if facts.talk_auto => (look::accent(), look::on_accent(), tr("I hear you"), tr("It stops when you do")),
                TalkNow::Listening(_) => (look::accent(), look::on_accent(), tr("Listening"), tr("Press when you are done")),
                TalkNow::Finalizing => (theme::mix(look::tile(), look::accent(), 0.35), look::label(), tr("Heard you"), tr("Reading what you said")),
                TalkNow::Loading => (theme::mix(look::tile(), look::accent(), 0.35), look::label(), tr("Heard you"), tr("Loading its speech recognition")),
                TalkNow::Thinking => (look::tile(), look::label(), tr("Thinking"), tr("N4N0 answers on the right")),
                TalkNow::Paused => (look::tile(), look::label(), tr("N4N0 is answering"), tr("Then it listens again")),
                TalkNow::SignIn => (rest, look::label(), tr("Sign in to Orbiters"), tr("N4N0 answers as your account")),
                TalkNow::Failed => (rest, theme::WARN, tr("The microphone stopped"), tr("Press to try again")),
                TalkNow::Off(why) => (look::tile(), theme::fg_4(), tr("Not available"), tr(why)),
                TalkNow::AssistantOff => (rest, look::muted(), tr("Assistant off"), tr("Press to turn it on")),
            };
            let radius = look::radius(rect.height() / 2.0);
            if let TalkNow::Listening(level) = facts.talk {
                p.tile_filled(rect.expand(3.0 + level.clamp(0.0, 1.0) * 6.0), look::radius(rect.height() / 2.0 + 6.0), theme::alpha(look::accent(), 0.22));
            }
            p.tile_filled(rect, radius, fill);
            match facts.talk {
                TalkNow::Ready | TalkNow::SignIn | TalkNow::Failed | TalkNow::AssistantOff | TalkNow::Unheard => {
                    p.tile_stroke(rect, radius, Stroke::new(2.0, Color32::from_white_alpha(if hovered { 110 } else { 54 })), egui::StrokeKind::Inside);
                }
                TalkNow::Waiting => {
                    p.tile_stroke(rect, radius, Stroke::new(2.5, look::accent()), egui::StrokeKind::Inside);
                }
                TalkNow::Silent => {
                    p.tile_stroke(rect, radius, Stroke::new(2.5, theme::WARN), egui::StrokeKind::Inside);
                }
                _ => {}
            }
            let glyph = match facts.talk {
                TalkNow::GettingReady(_) => icons::HOURGLASS_MEDIUM,
                TalkNow::Silent | TalkNow::Unheard => icons::MICROPHONE_SLASH,
                TalkNow::Thinking | TalkNow::Paused => icons::CHAT_TEARDROP_TEXT,
                TalkNow::SignIn => icons::SIGN_IN,
                TalkNow::Failed => icons::WARNING,
                _ => icons::MICROPHONE,
            };
            let c = pos2(rect.left() + rect.height() / 2.0 + 2.0, rect.center().y);
            widgets::icon(p, c, glyph, rect.height() * 0.5, ink);
            if facts.talk == TalkNow::AssistantOff {
                p.line_segment([c + vec2(-9.0, -9.0), c + vec2(9.0, 9.0)], Stroke::new(2.5, ink));
            }
            let x = rect.left() + rect.height() + 6.0;
            let mut room = rect.right() - x - 12.0;
            // Open, its level moves with the voice: five bars at the end, flat dots while nothing comes.
            let level = match facts.talk {
                TalkNow::Listening(level) => Some(level.clamp(0.0, 1.0)),
                TalkNow::Waiting | TalkNow::Silent => Some(0.0),
                _ => None,
            };
            if let Some(level) = level {
                for (i, part) in [0.5f32, 0.8, 1.0, 0.7, 0.45].into_iter().enumerate() {
                    let high = 5.0 + (rect.height() - 22.0) * (level * part * 1.25).min(1.0);
                    let at = pos2(rect.right() - 16.0 - (4 - i) as f32 * 7.0, rect.center().y);
                    p.tile_filled(Rect::from_center_size(at, vec2(4.5, high)), look::radius(2.25), ink);
                }
                room -= 38.0;
            }
            let (first, big) = fitted(p, first, 15.5, weight::BOLD, room, 11.5);
            p.text(pos2(x, rect.center().y - 8.0), Align2::LEFT_CENTER, first, big, ink);
            let (second, small) = fitted(p, second, 12.0, weight::MEDIUM, room, 9.5);
            let quiet = if matches!(facts.talk, TalkNow::Listening(_)) { ink } else { look::muted() };
            p.text(pos2(x, rect.center().y + 10.0), Align2::LEFT_CENTER, second, small, quiet);
        }
        Look::Heading(name) => {
            text(p, pos2(rect.left() + 2.0, rect.center().y), Align2::LEFT_CENTER, name, 16.0, weight::BOLD, look::label());
        }
        Look::HeadTab { icon, label, on, named, size } => {
            // One look on every page (Enzo, 2026-11-13): lit, the tool's colour under it and round it; pointed at, the hover's; else the head's band alone.
            let radius = look::radius(rect.height() / 2.0);
            let mut tint = part_ink(item.action);
            let mut name_ink = if on { Color32::WHITE } else { look::label() };
            if look::retro() {
                if on {
                    p.tile_filled(rect, radius, theme::alpha(tool_tint(item.action), 0.3));
                    p.tile_stroke(rect.shrink(0.5), radius, Stroke::new(1.0, theme::alpha(tint, 0.8)), egui::StrokeKind::Inside);
                } else if hovered || pressed {
                    p.tile_filled(rect, radius, look::tile_hover());
                }
            } else if let Some((pill, hue)) = facts.tab_slide.map(|slide| slide.now()) {
                // The pill is on its way (the head drew it): what lies under it is written on it, the others as they are.
                if pill.contains(rect.center()) {
                    (tint, name_ink) = (look::on(hue), look::on(hue));
                } else if hovered || pressed {
                    p.tile_filled(rect, radius, look::tonal(tool_tint(item.action), look::tone(hovered, pressed)));
                }
            } else if on {
                // The page that is open: its tab is its colour, whole, as the tile that opened it is beside the Quick Menu.
                let lit = cell_tint(item.action);
                p.tile_filled(rect, radius, look::solid(lit, look::tone(hovered, pressed)));
                (tint, name_ink) = (look::on(lit), look::on(lit));
            } else if hovered || pressed {
                p.tile_filled(rect, radius, look::tonal(tool_tint(item.action), look::tone(hovered, pressed)));
            }
            if named {
                widgets::icon(p, pos2(rect.left() + TAB_LEAD / 2.0 + 1.0, rect.center().y), icon, 16.0, tint);
                let font = head_tab_font(size, on);
                p.text(pos2(rect.left() + TAB_LEAD, rect.center().y), Align2::LEFT_CENTER, fit(p, label, &font, rect.width() - TAB_LEAD - 4.0), font, name_ink);
            } else {
                widgets::icon(p, rect.center(), icon, 18.0, tint);
            }
        }
        Look::Choice { icon, label, on } => {
            let radius = look::radius(14.0);
            p.tile_filled(rect, radius, if on { look::accent() } else if pressed { look::tile_down() } else if hovered { look::tile_hover() } else { look::tile() });
            let ink = if on { look::on_accent() } else { look::label() };
            let font = look::font(19.0, weight::SEMIBOLD);
            let wide = p.layout_no_wrap(label.to_string(), font.clone(), ink).size().x;
            let left = rect.center().x - (wide + 34.0) / 2.0;
            widgets::icon(p, pos2(left + 12.0, rect.center().y), icon, 24.0, ink);
            p.text(pos2(left + 34.0, rect.center().y), Align2::LEFT_CENTER, label, font, ink);
        }
        Look::Segment { icon, label, on } => settings_sheet::draw_segment(p, rect, icon, label, on, hovered, pressed),
        Look::SpaceChoice { label, on } => space_buttons::draw_choice(p, rect, label, on, hovered, pressed),
        Look::SpaceButton { icon, label, main } => space_sheet::draw_button(p, rect, icon, label, main, hovered, pressed),
        Look::SpaceWay(which) => ways_sheet::draw_way(p, rect, &crate::vr_space::ways()[which], hovered, pressed),
        Look::SpaceFit => ways_sheet::draw_fit(p, rect, hovered, pressed),
        Look::SpaceSwitch(on) => space_sheet::draw_switch(p, rect, on, hovered, pressed),
        Look::SmoothingBar(which) => draw_smoothing_bar(p, rect, which, facts, hovered),
        Look::BoosterCell(level) => draw_booster_cell(p, rect, level, facts, hovered, pressed),
        Look::SoundName => draw_stepper_name(p, rect, icons::SPEAKER_HIGH, sound_name(facts)),
        Look::LanguageName => draw_stepper_name(p, rect, icons::GLOBE, &language_name(facts)),
        Look::PageSizeName => draw_stepper_name(p, rect, icons::ARROWS_OUT, &format!("{:.0} %", facts.orbit.page_size(facts.desktop) * 100.0)), // i18n: not shown (a number)
        Look::TranslateTarget => draw_target(p, rect, facts),
        Look::TranslateOn => translate_sheet::draw_on(p, rect, facts, hovered, pressed),
        Look::Swatch(i) => {
            COLOURS.with(|l| l.borrow_mut().push(rect));
            let [red, green, blue] = SWATCHES[i];
            let chosen = if facts.orbit.theme == MenuLook::Retro { facts.orbit.retro_color } else { facts.orbit.accent };
            let radius = rect.width() / 2.0 - if hovered { 2.0 } else { 5.0 };
            p.circle_filled(rect.center(), radius, Color32::from_rgb(red, green, blue));
            if chosen == SWATCHES[i] {
                p.circle_stroke(rect.center(), rect.width() / 2.0 - 1.0, Stroke::new(3.0, Color32::WHITE));
            }
        }
        Look::ClosingChoice { effect, on } => closing_sheet::draw_choice(p, rect, effect, on, facts, hovered, pressed),
        Look::FireSwatch(i) => closing_sheet::draw_swatch(p, rect, i, facts, hovered),
        Look::ClosingOpen => closing_sheet::draw_open(p, rect, hovered, pressed),
        Look::HueBar => {
            COLOURS.with(|l| l.borrow_mut().push(rect.expand(3.0)));
            const STEPS: usize = 36;
            for n in 0..STEPS {
                let [red, green, blue] = hue_color(n as f32 / STEPS as f32);
                let x = rect.left() + rect.width() * n as f32 / STEPS as f32;
                p.rect_filled(Rect::from_min_size(pos2(x, rect.top()), vec2(rect.width() / STEPS as f32 + 0.6, rect.height())), 0.0, Color32::from_rgb(red, green, blue));
            }
            p.rect_stroke(rect, 0.0, Stroke::new(if hovered { 3.0 } else { 1.0 }, Color32::from_white_alpha(if hovered { 255 } else { 70 })), egui::StrokeKind::Outside);
        }
        Look::VisitHead => {
            // What the rows offer, as large as what is in them; what each column is, on each row over it (round 10's judges found these small and loose).
            // Up to Connect VRChat when it shows (REQUEST20 4); how the last invite went is in the sheet's head.
            let room = if facts.invite_vrchat { CONNECT_VRCHAT.left() - 16.0 - 26.0 } else { 1024.0 - 52.0 };
            let font = look::font(19.0, weight::SEMIBOLD);
            p.text(pos2(26.0, 20.0), Align2::LEFT_CENTER, fit(p, tr("A world: its page. Invite me: your last visit, or an earlier time."), &font, room), font, look::label());

        }
        Look::VisitStar(i) => {
            let p = &p.with_clip_rect(Rect::from_min_max(pos2(0.0, VISIT_HEAD), pos2(1024.0, 576.0)));
            let Some(visit) = facts.worlds_visited.get(i) else { return };
            // As the invites beside it: a round edge on the sheet's ground; filled amber when the world is a favorite.
            let live = matches!(visit.star, VisitStar::On(_) | VisitStar::Off);
            let radius = look::radius(rect.height() / 2.0);
            let fill = if live && pressed { theme::mix(look::opaque(), look::accent(), 0.35) } else if live && hovered { look::tile_hover() } else { look::opaque() };
            p.tile_filled(rect, radius, fill);
            p.tile_stroke(rect, radius, Stroke::new(1.5, if live && hovered { look::accent() } else { theme::ink_600() }), egui::StrokeKind::Inside);
            match &visit.star {
                VisitStar::On(_) => widgets::icon_fill(p, rect.center(), icons::STAR, 24.0, theme::WARN),
                VisitStar::Off => widgets::icon(p, rect.center(), icons::STAR, 24.0, look::label()),
                VisitStar::Busy => orbiters_ui::feedback::spinner(p, rect.center(), 9.0, 2.4, look::muted()),
                _ => widgets::icon(p, rect.center(), icons::STAR, 24.0, look::muted()),
            }
        }
        Look::HereNow => {
            let clip = p.with_clip_rect(Rect::from_min_max(pos2(0.0, VISIT_HEAD), pos2(1024.0, 576.0)));
            clip.circle_filled(pos2(rect.left() + 18.0, rect.center().y), 5.0, look::accent());
            clip.text(pos2(rect.left() + 32.0, rect.center().y), Align2::LEFT_CENTER, tr("You are here"), look::font(16.5, weight::SEMIBOLD), look::label());
        }
        Look::Visit(i) => {
            let p = &p.with_clip_rect(Rect::from_min_max(pos2(0.0, VISIT_HEAD), pos2(1024.0, 576.0)));
            let Some(visit) = facts.worlds_visited.get(i) else { return };
            // It opens the world's page: pointed at, it lights as any tile does.
            tile_back(p, rect, hovered, pressed, false);
            // The world itself across its row, fading out under what is to read.
            if let Some(id) = visit.picture {
                let points = orbiters_ui::paint::squircle_points_corners(rect, [theme::squircle(look::TILE_RADIUS); 4]);
                // A small part of its picture spread across the row: its colours, and nothing that could be read.
                let spread = Rect::from_center_size(pos2(0.5, 0.5), vec2(0.05, 0.05));
                squircle_picture(p, rect, [theme::squircle(look::TILE_RADIUS); 4], id, spread, Color32::from_gray(70));
                orbiters_ui::paint::fill_gradient(p, &points, &orbiters_ui::paint::Gradient::horizontal(rect, &[(0.0, theme::alpha(look::tile(), 0.6)), (0.5, theme::alpha(look::tile(), 0.9)), (1.0, theme::alpha(look::tile(), 0.96))]));
            }
            let picture = Rect::from_min_size(rect.min + vec2(6.0, 6.0), vec2((rect.height() - 12.0) * 16.0 / 9.0, rect.height() - 12.0));
            match visit.picture {
                Some(id) => {
                    keep_colour(p, picture);
                    p.add(RectShape::filled(picture, look::radius(5.0), Color32::WHITE).with_texture(id, cover_uv(picture.size())));
                }
                None => {
                    p.tile_filled(picture, look::radius(5.0), look::header());
                    widgets::icon(p, picture.center(), icons::GLOBE_HEMISPHERE_WEST, 30.0, look::muted());
                }
            }
            let x = picture.right() + 16.0;
            // The buttons lie on its right: the words stop short of them.
            let shown = visit.earlier.len().min(EARLIER_SHOWN);
            let earlier_from = rect.right() - 12.0 - INVITE_WIDTH - 8.0 - shown as f32 * (EARLIER_WIDTH + 6.0);
            let star = if visit.star == VisitStar::None { 0.0 } else { VISIT_STAR + 8.0 };
            let room = earlier_from - star - x - 10.0;
            let font = look::font(20.0, weight::BOLD);
            // Its name, then what pressing it does: the world's page (F10). The mark stays with the name, however long it is.
            let name = fit(p, &visit.name, &font, room - 30.0);
            let wide = p.layout_no_wrap(name.clone(), font.clone(), look::label()).size().x;
            p.text(pos2(x, rect.center().y - 14.0), Align2::LEFT_CENTER, name, font, look::label());
            widgets::icon(p, pos2(x + wide + 17.0, rect.center().y - 14.0), icons::INFO, 22.0, if hovered { look::accent() } else { look::label() });
            let font = look::font(16.0, weight::MEDIUM);
            p.text(pos2(x, rect.center().y + 14.0), Align2::LEFT_CENTER, fit(p, &visit.line, &font, room), font, look::muted());
            // Over its earlier visits' times, on the row: what they are (round 10's judges found it small and loose over the list).
            if shown > 0 {
                let right = rect.right() - 12.0 - INVITE_WIDTH - 8.0;
                let top = rect.top() + (rect.height() - 50.0) / 2.0 + 5.0;
                p.text(pos2((earlier_from + right - 6.0) / 2.0, top - 9.0), Align2::CENTER_CENTER, tr("Earlier visits"), look::font(17.5, weight::SEMIBOLD), theme::mix(look::muted(), Color32::WHITE, 0.35));
            }
        }
        Look::Chip { group, visit } => {
            let p = &p.with_clip_rect(Rect::from_min_max(pos2(0.0, VISIT_HEAD), pos2(1024.0, 576.0)));
            let primary = visit == 0;
            let words = if primary {
                tr("Invite me").to_string()
            } else {
                facts.worlds_visited.get(group).and_then(|v| v.earlier.get(visit - 1)).map_or(String::new(), |e| e.1.clone())
            };
            // What it did shows on it, at once: from the press, not when the answer comes.
            let visit_place = facts.worlds_visited.get(group).and_then(|v| if primary { Some(v.location.as_str()) } else { v.earlier.get(visit - 1).map(|e| e.0.as_str()) });
            let state = facts.invite_chip.as_ref().filter(|(at, _)| Some(at.as_str()) == visit_place).map(|(_, state)| *state);
            let radius = look::radius(rect.height() / 2.0);
            let (fill, ink, edge, words): (Color32, Color32, Color32, String) = match state {
                Some(InviteChip::Asking) => (theme::mix(look::opaque(), look::accent(), 0.3), look::label(), look::accent(), tr("Sending…").to_string()),
                Some(InviteChip::Sent) => (look::accent(), look::on_accent(), look::accent(), tr("Invited").to_string()),
                Some(InviteChip::Failed) => (theme::mix(look::opaque(), theme::DANGER, 0.3), look::label(), theme::DANGER, tr("Not sent").to_string()),
                // Only the first on offer is solid: a list of them would shout. Invited, solid, then says at once what it did.
                // Round 8's judges: a first one solid said something nobody could read. All rest alike; what is pointed at lights.
                None if false => (if pressed { theme::mix(look::accent(), Color32::BLACK, 0.25) } else if hovered { theme::mix(look::accent(), Color32::WHITE, 0.15) } else { look::accent() }, look::on_accent(), look::accent(), words),
                None if primary && look::retro() => (if pressed { theme::mix(look::opaque(), look::accent(), 0.5) } else if hovered { theme::mix(look::opaque(), look::accent(), 0.3) } else { look::opaque() }, look::label(), look::accent(), words),
                None if look::retro() => (if pressed { theme::mix(look::opaque(), look::accent(), 0.35) } else if hovered { look::tile_hover() } else { look::opaque() }, look::label(), if hovered { look::accent() } else { theme::ink_600() }, words),
                // A row's own action, on every row of a list: in the accent, deep (tonal), not the accent itself, which down a whole list would shout
                // (docs/overlay-design.md, "Buttons"). Pointed, its ring.
                None if primary => {
                    let fill = look::tonal(look::accent(), look::tone(hovered, pressed));
                    (fill, look::bright(look::accent()), if hovered { look::bright(look::accent()) } else { fill }, words)
                }
                None => {
                    let fill = if pressed { look::tile_down() } else if hovered { look::tile_hover() } else { look::header() };
                    (fill, look::label(), if hovered { look::accent() } else { fill }, words)
                }
            };
            p.tile_filled(rect, radius, fill);
            p.tile_stroke(rect, radius, Stroke::new(1.5, edge), egui::StrokeKind::Inside);
            // Why this one is solid: it is where the person was last.
            if primary && state.is_none() && facts.worlds_visited.iter().position(|v| !v.here) == Some(group) {
                p.text(pos2(rect.center().x, rect.top() - 9.0), Align2::CENTER_CENTER, tr("Last visit"), look::font(17.5, weight::SEMIBOLD), theme::mix(look::muted(), Color32::WHITE, 0.35));
            }
            let font = look::font(if primary { 18.0 } else { 16.5 }, if primary { weight::BOLD } else { weight::SEMIBOLD });
            if state == Some(InviteChip::Asking) {
                // Busy until VRChat answers (batch 1201 A): a turning spinner before the words.
                let r = (rect.height() * 0.2).clamp(6.0, 9.0);
                orbiters_ui::feedback::spinner(p, pos2(rect.left() + 12.0 + r, rect.center().y), r, 2.2, look::accent());
                let text_left = rect.left() + 12.0 + 2.0 * r + 8.0;
                p.text(pos2((text_left + rect.right() - 6.0) * 0.5, rect.center().y), Align2::CENTER_CENTER, fit(p, &words, &font, rect.right() - 6.0 - text_left), font, ink);
            } else {
                p.text(rect.center(), Align2::CENTER_CENTER, fit(p, &words, &font, rect.width() - 12.0), font, ink);
            }
            // A time says what it does, on it.
            if hovered && !primary && state.is_none() {
                let said = tr!("Invite to {time}", time = words);
                let font = look::font(15.5, weight::SEMIBOLD);
                let wide = p.layout_no_wrap(said.clone(), font.clone(), look::on_accent()).size().x + 22.0;
                let tip = Rect::from_center_size(pos2(rect.center().x, rect.top() - 18.0), vec2(wide, 28.0));
                p.tile_filled(tip, look::radius(14.0), look::accent());
                p.text(tip.center(), Align2::CENTER_CENTER, said, font, look::on_accent());
            }
        }
        Look::Playing => {
            let none = facts.music.is_none();
            let (name, playing) = facts.music.clone().unwrap_or_default();
            let glyph = if playing { icons::PAUSE } else if none { icons::MUSIC_NOTES } else { icons::PLAY };
            if let Some((ring, center)) = shape.ring {
                let tint = cell_tint(Action::Page(Target::Music));
                ring_fill(p, ring, center, if pressed { 1.0 } else if hovered && !none { 0.8 } else { 0.0 }, tint);
                ring_rim(p, ring, center, hovered, tint);
                let ink = if none { look::muted() } else { look::label() };
                // A plain play or pause, of the size, weight and colouring of the other cells' icons: its picture and the song are for when it is pointed at.
                let (at, size) = cell_icon(ring, center);
                widgets::icon(p, at, glyph, size * 0.78, if none { look::muted() } else if hovered { Color32::WHITE } else { part_ink(Action::Page(Target::Music)) });
                curved(p, center, ring.outer - 11.5, ring.middle(), tr("Now playing"), CELL_WORDS, weight::BOLD, ink, true);
                if !none {
                    bloom_mark(p, ring, center);
                }
                if facts.key_caps {
                    digit(p, zone, ring, center);
                }
            } else {
                tile_back(p, rect, hovered && !none, pressed && !none, false);
                let side = rect.height() - 12.0;
                let art = Rect::from_min_size(rect.min + vec2(6.0, 6.0), Vec2::splat(side));
                if let (Some(id), false) = (facts.art, none) {
                    keep_colour(p, art);
                    p.add(RectShape::filled(art, look::radius(4.0), Color32::WHITE).with_texture(id, cover_uv(art.size())));
                } else {
                    p.tile_filled(art, look::radius(4.0), look::header());
                }
                // Its play or pause plain on the picture, on a disc of its own; beside it what plays, and what a press does.
                if !none {
                    p.circle_filled(art.center(), side * 0.36, Color32::from_black_alpha(190));
                }
                widgets::icon(p, art.center(), glyph, side * 0.42, if none { look::muted() } else { look::label() });
                let x = art.right() + 7.0;
                // Clear of its link chip, when it has one.
                let chip = playing_link_chip(rect, facts).map_or(0.0, |c| rect.right() - c.left() + 2.0);
                let room = rect.right() - x - 5.0 - chip;
                let font = look::font(10.5, weight::BOLD);
                if none {
                    p.text(pos2(x, rect.center().y), Align2::LEFT_CENTER, fit(p, tr("Nothing playing"), &font, room), font, look::muted());
                } else {
                    // The song on up to two lines, and always under it a line of its own for what a press does, whatever the song's length (round 14's
                    // judges: the action must not depend on the title).
                    // Beside the link's chip (batch 1201 C) the line of what a press does goes when it would be cut: the play or pause on the picture says it.
                    let action_font = look::font(10.5, weight::SEMIBOLD);
                    let action = if playing { tr_ctx("tile", "Press to pause") } else { tr_ctx("tile", "Press to play") };
                    let action_fits = chip == 0.0 || measure(action, &action_font) <= room;
                    let title = song_lines(p, &name, font, room, if action_fits { 2 } else { 3 });
                    let high = title.size().y;
                    let top = rect.center().y - (high + if action_fits { 13.0 } else { 0.0 }) / 2.0;
                    p.galley(pos2(x, top), title, look::label());
                    if action_fits {
                        p.text(pos2(x, top + high + 7.0), Align2::LEFT_CENTER, fit(p, action, &action_font, room), action_font, theme::mix(theme::VIOLET, Color32::WHITE, 0.55));
                    }
                }
            }
        }
        Look::QuitConfirm => quit_expand::draw_confirm(p, rect, facts, hovered, pressed),
        Look::QuitCancel => quit_expand::draw_cancel(p, rect, hovered, pressed),
        Look::QuitStage(stage) => quit_expand::draw_stage(p, rect, stage, facts, hovered, pressed),
        Look::Update => draw_update(p, rect, facts, hovered, pressed),
        Look::QuitPill => {
            let armed = facts.corner.armed == Some(Action::QuitAll);
            let radius = look::radius(rect.height() / 2.0);
            let red = theme::DANGER;
            p.tile_filled(rect, radius, if armed { red } else if hovered { theme::mix(look::tile(), red, 0.3) } else { theme::mix(look::tile(), red, 0.14) });
            p.tile_stroke(rect.shrink(0.75), radius, Stroke::new(1.5, red), egui::StrokeKind::Middle);
            // A round button with its power sign alone where the head has no room for its words.
            if rect.width() <= rect.height() + 1.0 {
                widgets::icon(p, rect.center(), icons::POWER, 17.0, if armed { Color32::WHITE } else { red });
                return;
            }
            let font = head_pill_font(facts);
            let lead = pos2(rect.left() + HEAD_PILL_PAD + 8.0, rect.center().y);
            widgets::icon(p, lead, icons::POWER, 15.0, if armed { Color32::WHITE } else { red });
            let words = corner_tile_name(Action::QuitAll, tr("Quit everything"), facts);
            p.text(pos2(lead.x + 14.0, rect.center().y), Align2::LEFT_CENTER, words, font, look::label());
        }
        Look::ServicePill | Look::MemoryPill => {
            let radius = look::radius(rect.height() / 2.0);
            p.tile_filled(rect, radius, if hovered { look::tile_hover() } else { look::tile() });
            let font = head_pill_font(facts);
            let lead = pos2(rect.left() + HEAD_PILL_PAD + 8.0, rect.center().y);
            let words = if matches!(item.look, Look::ServicePill) {
                let tone = crate::appearance::service_tone(facts.corner.service);
                p.circle_filled(lead, 4.5, tone.color());
                facts.corner.service.says().to_string()
            } else {
                widgets::icon(p, lead, icons::CPU, 15.0, look::muted());
                usage_words(facts.corner.cpu_percent.unwrap_or(0.0), facts.corner.gpu_percent)
            };
            p.text(pos2(lead.x + 14.0, rect.center().y), Align2::LEFT_CENTER, words, font, look::label());
        }
        Look::VideoMic => {
            if let Some(mic) = facts.camera.mic.or(facts.corner.record.and_then(|r| r.mic)) {
                camera_draw::draw_mic_chip(p, rect, mic, hovered, pressed);
            }
        }
        Look::RecordPill => {
            let pill = facts.corner.record.unwrap_or_default();
            let radius = look::radius(rect.height() / 2.0);
            p.tile_filled(rect, radius, if pressed { look::tile_down() } else if hovered { look::tile_hover() } else { look::tile() });
            let red = theme::REC;
            if pill.recording {
                // Its Stop's square, then the time it has recorded.
                let font = head_pill_font(facts);
                let lead = pos2(rect.left() + HEAD_PILL_PAD + 8.0, rect.center().y);
                p.rect_filled(Rect::from_center_size(lead, vec2(10.0, 10.0)), 2.5, red);
                p.text(pos2(lead.x + 14.0, rect.center().y), Align2::LEFT_CENTER, clock(pill.seconds as u32), font, look::label());
            } else {
                // A record button: a red dot in a ring, as a camera's.
                p.circle_stroke(rect.center(), rect.height() * 0.27, Stroke::new(1.6, if hovered { look::label() } else { look::muted() }));
                p.circle_filled(rect.center(), rect.height() * 0.17, red);
            }
        }
        Look::ProblemPill => {
            let radius = look::radius(rect.height() / 2.0);
            let ink = if facts.sheet == Some(Sheet::Problem) {
                p.tile_filled(rect, radius, look::solid(look::accent(), look::tone(hovered, pressed)));
                look::on(look::accent())
            } else {
                p.tile_filled(rect, radius, if pressed { look::tile_down() } else if hovered { look::tile_hover() } else { look::tile() });
                look::label()
            };
            widgets::icon(p, rect.center(), icons::BUG, 16.0, ink);
        }
        Look::FreeSpacePill { compact } => {
            let active = facts.sheet == Some(Sheet::FreeSpace);
            let radius = look::radius(rect.height() / 2.0);
            let ink = if active {
                if look::retro() {
                    p.tile_filled(rect, radius, theme::alpha(look::accent(), 0.3));
                    p.tile_stroke(rect.shrink(0.5), radius, Stroke::new(1.0, theme::alpha(look::accent(), 0.8)), egui::StrokeKind::Inside);
                    look::label()
                } else {
                    p.tile_filled(rect, radius, look::solid(look::accent(), look::tone(hovered, pressed)));
                    look::on(look::accent())
                }
            } else {
                p.tile_filled(rect, radius, if pressed { look::tile_down() } else if hovered { look::tile_hover() } else { look::tile() });
                look::label()
            };
            let words = (!compact).then(|| free_space_chip_words(facts.free_space_bytes)).flatten();
            if let Some(words) = words {
                let font = head_pill_font(facts);
                let lead = pos2(rect.left() + HEAD_PILL_PAD + 8.0, rect.center().y);
                widgets::icon(p, lead, icons::BROOM, 15.0, ink);
                p.text(pos2(lead.x + 14.0, rect.center().y), Align2::LEFT_CENTER, words, font, ink);
            } else {
                widgets::icon(p, rect.center(), icons::BROOM, 15.0, ink);
            }
        }
        Look::PlayingChip => {
            let drawn = if pressed { rect.shrink(1.5) } else { rect };
            let fill = if facts.playing_link_copied { look::accent() } else if hovered { look::tile_hover() } else { theme::mix(look::tile(), Color32::BLACK, 0.25) };
            p.circle_filled(drawn.center(), drawn.width() / 2.0, fill);
            if hovered {
                p.circle_stroke(drawn.center(), drawn.width() / 2.0 - 0.75, Stroke::new(1.5, Color32::WHITE));
            }
            // What a press does, a copy (batch 1213: YouTube's mark read as "open YouTube"); a tick once it is copied.
            let (glyph, ink) = if facts.playing_link_copied { (icons::CHECK, look::on_accent()) } else { (PLAYING_CHIP_GLYPH, look::label()) };
            widgets::icon(p, drawn.center(), glyph, drawn.width() * 0.56, ink);
        }
        Look::WalkBack => {
            let drawn = rect.shrink(if pressed { 3.5 } else { 2.0 });
            p.circle_filled(drawn.center(), drawn.width() / 2.0, if hovered { look::accent() } else { theme::mix(look::tile(), Color32::BLACK, 0.35) });
            if hovered {
                p.circle_stroke(drawn.center(), drawn.width() / 2.0 - 0.75, Stroke::new(1.5, Color32::WHITE));
            }
            widgets::icon(p, drawn.center(), icons::ARROW_COUNTER_CLOCKWISE, drawn.width() * 0.6, if hovered { look::on_accent() } else { look::label() });
        }
        Look::Transport(glyph) => {
            if let Some((ring, center)) = shape.ring {
                let tint = cell_tint(Action::Page(Target::Music));
                ring_fill(p, ring, center, if pressed { 1.0 } else if hovered { 0.8 } else { 0.0 }, tint);
                ring_rim(p, ring, center, hovered, tint);
                let (at, size) = cell_icon(ring, center);
                widgets::icon(p, at, glyph, size * 0.8, Color32::WHITE);
            } else {
                p.circle_filled(rect.center(), rect.width() / 2.0, if hovered { look::tile_hover() } else { look::tile() });
                widgets::icon(p, rect.center(), glyph, rect.width() * 0.5, look::label());
            }
        }
        Look::Talk => {
            // Placed and sized as its neighbours' (Look::Tile): its icon and name in the middle, the switch on its corner never moves them (Enzo, 2026-11-16).
            let listening = matches!(facts.talk, TalkNow::Listening(_) | TalkNow::Waiting);
            // Never lit while it only gets ready, nor while nothing comes from the microphone (batch 1235).
            let unheard = matches!(facts.talk, TalkNow::Silent | TalkNow::Unheard);
            // Switched off by the person: still a tile of the row, its microphone grey and struck through, said in words.
            let off = facts.n4n0 && facts.assistant_off;
            let ink = if listening { look::accent() } else if !facts.n4n0 || off { theme::fg_4() } else { part_ink(Action::Talk) };
            // As its neighbours ([`Look::Tile`]): in its colour at rest, the colour itself while it listens, plain while the assistant is off.
            let lit = listening && !look::retro();
            let ink = if lit { look::on(look::accent()) } else if unheard && facts.n4n0 && !off { theme::WARN } else { ink };
            if look::retro() {
                tile_back(p, rect, hovered, pressed, listening);
            } else {
                let (radius, tone) = (look::radius(look::TILE_RADIUS), look::tone(hovered, pressed));
                let plain = !facts.n4n0 || off;
                p.tile_filled(rect, radius, if lit { look::solid(look::accent(), tone) } else if plain { look::tonal(theme::fg_4(), tone) } else { look::tonal(look::accent(), tone) });
                if hovered {
                    p.tile_stroke(rect.shrink(1.0), radius, Stroke::new(2.0, if lit { theme::mix(look::accent(), Color32::WHITE, 0.65) } else if plain { look::accent() } else { look::bright(look::accent()) }), egui::StrokeKind::Middle);
                }
            }
            let size = (rect.height() * 0.42).clamp(18.0, 32.0);
            let top = rect.center().y - (size + 3.0 + 11.0) / 2.0;
            let at = pos2(rect.center().x, top + size / 2.0);
            let glyph = match facts.talk {
                TalkNow::GettingReady(_) => icons::HOURGLASS_MEDIUM,
                TalkNow::Silent | TalkNow::Unheard => icons::MICROPHONE_SLASH,
                _ => icons::MICROPHONE,
            };
            widgets::icon(p, at, glyph, size, ink);
            if off {
                // Struck through as the icon's own strokes are drawn, with a gap of the tile's colour on each side so that it reads as one mark.
                let arm = size * 0.34;
                let line = [at + vec2(-arm, -arm), at + vec2(arm, arm)];
                p.line_segment(line, Stroke::new(size * 0.16, look::tile()));
                p.line_segment(line, Stroke::new(size * 0.075, ink));
            }
            // Its name as the neighbours' are: the same size, smaller only as far as a language needs; "Assistant off" whole wherever it fits at the least size.
            let label = match facts.talk {
                _ if off => tr_ctx("tile", "Assistant off"),
                _ if !facts.n4n0 => tr_ctx("tile", "Ask N4N0"),
                TalkNow::Listening(_) | TalkNow::Waiting => tr("Listening"),
                TalkNow::GettingReady(_) => tr("Getting ready"),
                TalkNow::Silent | TalkNow::Unheard => tr_ctx("tile", "Hears nothing"),
                TalkNow::Finalizing | TalkNow::Loading | TalkNow::Thinking => tr("Thinking"),
                _ => tr_ctx("tile", "Ask N4N0"),
            };
            let fits = |s: f32, l: &str| p.layout_no_wrap(l.to_string(), look::font(s, weight::BOLD), Color32::WHITE).size().x <= rect.width() - 6.0;
            let label = if off && !fits(8.5, label) { tr_ctx("assistant", "Off") } else { label };
            let mut font_size = if facts.desktop { 11.0 } else { 10.5 };
            while font_size > 8.5 && !fits(font_size, label) {
                font_size -= 0.5;
            }
            let words = look::font(font_size, weight::SEMIBOLD);
            let tone = if lit { ink } else if listening { look::accent() } else if off { look::muted() } else if facts.n4n0 { look::label() } else { theme::fg_4() };
            p.text(pos2(rect.center().x, top + size + 3.0 + 5.5), Align2::CENTER_CENTER, label, words, tone);
        }
        Look::AssistantSwitch(tile) => assistant_mark(p, rect, tile, !facts.assistant_off, hovered, pressed),
        Look::PlayingSmall => {
            tile_back(p, rect, hovered, pressed, false);
            let playing = facts.music.as_ref().is_some_and(|m| m.1);
            // Its play or pause, and what would play: the one tile that means nothing without its name.
            let side = rect.height() - 12.0;
            let art = Rect::from_min_size(rect.min + vec2(6.0, 6.0), Vec2::splat(side));
            match facts.art {
                Some(id) => {
                    keep_colour(p, art);
                    p.add(RectShape::filled(art, look::radius(5.0), Color32::from_gray(140)).with_texture(id, cover_uv(art.size())));
                }
                None => {
                    p.tile_filled(art, look::radius(5.0), look::header());
                }
            }
            // Its play or pause as large as the strip's other icons (round 14's judges found it much smaller), on a disc that fills its picture.
            let glyph = (rect.height() * 0.42).clamp(18.0, 32.0);
            p.circle_filled(art.center(), (side * 0.5).max(glyph * 0.85), Color32::from_black_alpha(190));
            widgets::icon(p, art.center(), if playing { icons::PAUSE } else { icons::PLAY }, glyph, look::label());
            let x = art.right() + 6.0;
            let room = rect.right() - x - 4.0;
            let font = look::font(10.0, weight::BOLD);
            let name = facts.music.as_ref().map_or("", |m| m.0.as_str());
            // As on the wing: the song on up to two lines, what a press does always on its own line.
            let title = song_lines(p, name, font, room, 2);
            let high = title.size().y;
            let top = rect.center().y - (high + 12.0) / 2.0;
            p.galley(pos2(x, top), title, look::label());
            p.text(pos2(x, top + high + 6.5), Align2::LEFT_CENTER, if playing { tr_ctx("tile", "Press to pause") } else { tr_ctx("tile", "Press to play") }, look::font(9.5, weight::SEMIBOLD), theme::mix(theme::VIOLET, Color32::WHITE, 0.55));
        }
        Look::PeekWord => {
            // Where the head's button was, alone while VRChat's own menus are reached: its eye where the button's was, at its right end, what it does before it.
            let radius = look::radius(rect.height() / 2.0);
            p.tile_filled(rect, radius, if pressed { look::tile_down() } else if hovered { look::tile_hover() } else { look::panel() });
            p.tile_stroke(rect.shrink(0.5), radius, Stroke::new(1.0, Color32::from_white_alpha(if hovered { 120 } else { 54 })), egui::StrokeKind::Inside);
            let (icon, words) = if facts.peek || facts.hidden { (icons::EYE, tr("Show Orbiters")) } else { (icons::EYE_SLASH, tr("Hide Orbiters")) };
            let eye = pos2(rect.right() - rect.height() / 2.0, rect.center().y);
            widgets::icon(p, eye, icon, rect.height() * 0.5, look::label());
            let font = head_pill_font(facts);
            let room = eye.x - rect.height() * 0.4 - rect.left() - HEAD_PILL_PAD;
            if room > 20.0 {
                p.text(pos2(eye.x - rect.height() * 0.4, rect.center().y), Align2::RIGHT_CENTER, fit(p, words, &font, room), font, look::label());
            }
        }
        Look::HeadPeek => {
            p.circle_filled(rect.center(), rect.width() / 2.0, if pressed { look::tile_down() } else if hovered { look::tile_hover() } else { look::tile() });
            widgets::icon(p, rect.center(), icons::EYE_SLASH, rect.width() * 0.5, look::label());
        }
        Look::HeadDo { does, named } => {
            let off = item.action == Action::Idle;
            let main = does == ArrangeDo::Done;
            let fill = if main { look::solid(look::accent(), look::tone(hovered, pressed)) } else if off { look::tile() } else if pressed { look::tile_down() } else if hovered { look::tile_hover() } else { look::tile() };
            let ink = if main { look::on(look::accent()) } else if off { theme::alpha(look::muted(), 0.55) } else { look::label() };
            p.tile_filled(rect, look::radius(rect.height() / 2.0), fill);
            if !named {
                widgets::icon(p, rect.center(), does.icon(), rect.height() * 0.5, ink);
                return;
            }
            let font = head_pill_font(facts);
            let x = rect.left() + HEAD_PILL_PAD;
            widgets::icon(p, pos2(x + 9.0, rect.center().y), does.icon(), 19.0, ink);
            p.text(pos2(x + 26.0, rect.center().y), Align2::LEFT_CENTER, does.words(), font, ink);
        }
        Look::Widget(piece) => widget_draw::draw(p, piece, rect, facts, hovered, pressed),
        Look::HeadArrange => {
            p.circle_filled(rect.center(), rect.width() / 2.0, if pressed { look::tile_down() } else if hovered { look::tile_hover() } else { look::tile() });
            widgets::icon(p, rect.center(), icons::PENCIL_SIMPLE, rect.width() * 0.5, look::label());
        }
        Look::FreeSpaceTab(_)
        | Look::FreeSpaceButton(_)
        | Look::FreeSpaceRow(_)
        | Look::FreeSpaceCapturesToggle
        | Look::FreeSpaceAge(_)
        | Look::FreeSpaceCapture(_)
        | Look::FreeSpaceFolder(_) => {}
        Look::HideWord if zone == Zone::WheelHide && facts.hidden => draw_wheel_show(p, rect, hovered, pressed),
        Look::HideWord => {
            // In a headset the wheel's Hide is the right end of its one head: the caption's ground, a line between them, round at its right.
            if zone == Zone::WheelHide && !facts.desktop && !facts.hidden {
                let r = (rect.height() / 2.0) as u8;
                p.tile_filled(rect, egui::CornerRadius { nw: 0, sw: 0, ne: r, se: r }, if pressed { look::tile_down() } else if hovered { look::tile_hover() } else { look::panel() });
                p.line_segment([pos2(rect.left() + 0.5, rect.top() + 9.0), pos2(rect.left() + 0.5, rect.bottom() - 9.0)], Stroke::new(1.0, Color32::from_white_alpha(46)));
                let font = look::font(14.0, weight::SEMIBOLD);
                let words = tr("Hide");
                let wide = p.layout_no_wrap(words.to_string(), font.clone(), look::label()).size().x;
                let left = rect.center().x - (wide + 24.0) / 2.0 - 2.0;
                widgets::icon(p, pos2(left + 9.0, rect.center().y), icons::EYE_SLASH, 18.0, look::label());
                p.text(pos2(left + 24.0, rect.center().y), Align2::LEFT_CENTER, words, font, look::label());
                return;
            }
            // A real pill: it presses, and it says what goes, or what comes back.
            let radius = look::radius(rect.height() / 2.0);
            p.tile_filled(rect, radius, if pressed { look::tile_down() } else if hovered { look::tile_hover() } else { look::tile() });
            p.tile_stroke(rect.shrink(0.5), radius, Stroke::new(1.0, Color32::from_white_alpha(if hovered { 120 } else { 54 })), egui::StrokeKind::Inside);
            let words = match (zone == Zone::WheelHide, facts.hidden) {
                (true, false) => tr("Hide ring"),
                (false, false) => tr("Hide tiles"),
                (_, true) => tr("Show Orbiters"),
            };
            // The wing's whole name pill: its mark at its start, what it does in the rest.
            let mut rect = rect;
            if zone == Zone::WingName && rect.width() > HIDE_TILES + 1.0 {
                widgets::icon(p, pos2(rect.left() + 19.0, rect.center().y), icons::N4N0_MARK, 16.0, look::label());
                p.line_segment([pos2(rect.left() + 36.0, rect.top() + 8.0), pos2(rect.left() + 36.0, rect.bottom() - 8.0)], Stroke::new(1.0, Color32::from_white_alpha(40)));
                rect.min.x += 36.0;
            }
            let (words, font) = super::fitted(p, words, 13.0, weight::SEMIBOLD, rect.width() - 22.0 - 16.0, 9.0);
            let wide = p.layout_no_wrap(words.clone(), font.clone(), look::label()).size().x;
            let left = rect.center().x - (wide + 22.0) / 2.0;
            widgets::icon(p, pos2(left + 8.0, rect.center().y), if facts.hidden { icons::EYE } else { icons::EYE_SLASH }, 16.0, look::label());
            p.text(pos2(left + 22.0, rect.center().y), Align2::LEFT_CENTER, words, font, look::label());
        }
        Look::HeadBack => {
            p.circle_filled(rect.center(), rect.width() / 2.0, if pressed { look::tile_down() } else if hovered { look::tile_hover() } else { look::tile() });
            widgets::icon(p, rect.center(), icons::ARROW_LEFT, rect.width() * 0.6, look::label());
        }
        Look::Close => {
            p.circle_filled(rect.center(), rect.width() / 2.0, if hovered { look::tile_hover() } else { look::tile() });
            widgets::icon(p, rect.center(), icons::X, rect.width() * 0.55, look::label());
        }
        Look::Caption => draw_caption(p, zone, rect, facts),
        Look::Capture(n) => draw_capture(p, rect, n, facts, hovered, pressed),
        Look::TileAct(n, act) => draw_tile_act(p, rect, n, act, facts, hovered, pressed),
        Look::BigPicture(n) => draw_big_picture(p, rect, n, facts),
        Look::PlayButton => {
            let playing = facts.music.as_ref().is_some_and(|m| m.1);
            let fill = if pressed { theme::mix(theme::VIOLET, Color32::BLACK, 0.2) } else if hovered { theme::mix(theme::VIOLET, Color32::WHITE, 0.12) } else { theme::mix(look::tile(), theme::VIOLET, 0.55) };
            p.tile_filled(rect, look::radius(rect.height() / 2.0), fill);
            let words = if playing { tr_ctx("media", "Pause") } else { tr_ctx("media", "Play") };
            let font = look::font(17.0, weight::BOLD);
            if rect.width() < 80.0 {
                widgets::icon(p, rect.center(), if playing { icons::PAUSE } else { icons::PLAY }, 24.0, Color32::WHITE);
                return;
            }
            let wide = p.layout_no_wrap(words.to_string(), font.clone(), Color32::WHITE).size().x + 30.0;
            let from = rect.center().x - wide / 2.0;
            widgets::icon(p, pos2(from + 10.0, rect.center().y), if playing { icons::PAUSE } else { icons::PLAY }, 20.0, Color32::WHITE);
            p.text(pos2(from + 30.0, rect.center().y), Align2::LEFT_CENTER, words, font, Color32::WHITE);
        }
        Look::ClipView => draw_clip_view(p, rect, facts, hovered),
        Look::ClipPlay => {
            let fill = if pressed { theme::mix(theme::VIOLET, Color32::BLACK, 0.2) } else if hovered { theme::mix(theme::VIOLET, Color32::WHITE, 0.12) } else { theme::mix(look::tile(), theme::VIOLET, 0.55) };
            p.tile_filled(rect, look::radius(rect.height() / 2.0), fill);
            let (words, font) = fitted(p, clip_play_words(facts), 17.0, weight::BOLD, rect.width() - 50.0, 13.0);
            let wide = p.layout_no_wrap(words.clone(), font.clone(), Color32::WHITE).size().x + 30.0;
            let from = rect.center().x - wide / 2.0;
            widgets::icon(p, pos2(from + 10.0, rect.center().y), clip_play_glyph(facts), 20.0, Color32::WHITE);
            p.text(pos2(from + 30.0, rect.center().y), Align2::LEFT_CENTER, words, font, Color32::WHITE);
        }
        Look::ClipSeek => {
            let Some(clip) = &facts.clip else { return };
            let done = if clip.duration > 0.0 { (clip.position / clip.duration).clamp(0.0, 1.0) as f32 } else { 0.0 };
            draw_clip_bar(p, rect, done, hovered || pressed);
            let time = format!("{} / {}", minutes(clip.position.max(0.0) as u32), minutes(clip.duration.max(0.0) as u32));
            text(p, pos2(rect.right() + CLIP_TIME_W, rect.center().y), Align2::RIGHT_CENTER, &time, 18.0, weight::SEMIBOLD, look::label());
            // A file with no sound: said where its volume would be, greyed.
            if !clip.sound {
                let left = rect.right() + CLIP_TIME_W + 12.0 + 52.0;
                widgets::icon(p, pos2(left - 26.0, rect.center().y), icons::SPEAKER_X, 24.0, look::muted());
                let font = look::font(16.0, weight::MEDIUM);
                p.text(pos2(left, rect.center().y), Align2::LEFT_CENTER, fit(p, tr("No sound"), &font, CLIP_VOLUME_W), font, look::muted());
            }
        }
        Look::ClipVolume => {
            let Some(clip) = &facts.clip else { return };
            draw_clip_bar(p, rect, clip.volume.clamp(0.0, 1.0), hovered || pressed);
            let glyph = if clip.volume <= 0.0 { icons::SPEAKER_X } else if clip.volume < 0.5 { icons::SPEAKER_LOW } else { icons::SPEAKER_HIGH };
            widgets::icon(p, pos2(rect.left() - 26.0, rect.center().y), glyph, 24.0, look::label());
        }
        Look::FullView => {
            // As the Orbiters window's viewer has it: a round button in the view's corner, two arrows out (or in, to come back).
            let fill = if pressed { theme::alpha(theme::ink_900(), 0.95) } else if hovered { theme::alpha(theme::ink_750(), 0.95) } else { theme::alpha(theme::ink_900(), 0.78) };
            p.circle_filled(rect.center(), rect.width() / 2.0, fill);
            p.circle_stroke(rect.center(), rect.width() / 2.0, Stroke::new(1.0, Color32::from_white_alpha(if hovered { 110 } else { 50 })));
            widgets::icon(p, rect.center(), if facts.view_full { icons::CORNERS_IN } else { icons::CORNERS_OUT }, 22.0, look::label());
        }
        Look::SeeInApp | Look::ShareOpened => {
            // The page's one accent button is Share: what it shows is in 3D here already.
            let share = item.look == Look::ShareOpened;
            let (fill, ink) = if share {
                (if pressed { theme::mix(look::accent(), Color32::BLACK, 0.2) } else if hovered { theme::mix(look::accent(), Color32::WHITE, 0.12) } else { look::accent() }, look::on_accent())
            } else {
                (if pressed { look::tile_down() } else if hovered { look::tile_hover() } else { look::tile() }, look::label())
            };
            p.tile_filled(rect, look::radius(rect.height() / 2.0), fill);
            let (label, glyph) = if share { (tr("Share"), icons::PAPER_PLANE_TILT) } else { (tr("Open in Orbiters"), icons::CUBE) };
            let (words, font) = fitted(p, label, 17.0, weight::BOLD, rect.width() - 58.0, 13.0);
            let wide = p.layout_no_wrap(words.clone(), font.clone(), ink).size().x + 30.0;
            let from = rect.center().x - wide / 2.0;
            widgets::icon(p, pos2(from + 11.0, rect.center().y), glyph, 21.0, ink);
            p.text(pos2(from + 30.0, rect.center().y), Align2::LEFT_CENTER, words, font, ink);
        }
        Look::Step(after) => {
            p.circle_filled(rect.center(), rect.width() / 2.0, if hovered { theme::ink_750() } else { theme::alpha(theme::ink_900(), 0.88) });
            p.circle_stroke(rect.center(), rect.width() / 2.0, Stroke::new(1.5, Color32::from_white_alpha(70)));
            widgets::icon(p, rect.center(), if after { icons::CARET_RIGHT } else { icons::CARET_LEFT }, 26.0, look::label());
        }
        Look::Filter(filter) => {
            let on = facts.gallery_filter == filter;
            let words = if filter == GalleryFilter::All { tr_ctx("gallery filter", "All") } else { tr("Only 3D") };
            draw_segmented_option(p, rect, words, look::font(15.0, weight::SEMIBOLD), on, hovered);
        }
    }
}

/// An Advanced calibration button's words in `width`: one line at the sheet's size where they fit, else up to two lines, smaller down to
/// 11.5 px, never a word broken or cut (batch 1229: three buttons share the line, French and Spanish are longer). Japanese, written
/// without spaces, breaks between any two characters, as it is read.
pub(super) fn calibration_words(p: &Painter, s: &str, width: f32, high: f32, ink: Color32) -> std::sync::Arc<egui::Galley> {
    let mut at = 15.0;
    loop {
        let font = look::font(at, weight::SEMIBOLD);
        let words_fit = unbroken_words(s).all(|w| p.layout_no_wrap(w.to_string(), font.clone(), ink).size().x <= width);
        let galley = p.layout(s.to_string(), font, ink, width);
        if (words_fit && galley.rows.len() <= 2 && galley.size().y <= high) || at - 0.5 < 11.5 {
            return galley;
        }
        at -= 0.5;
    }
}

/// The words a line may not break inside: those between spaces, but none in Japanese (any character there may end a line).
pub(super) fn unbroken_words(s: &str) -> impl Iterator<Item = &str> {
    s.split_whitespace().filter(|w| !w.chars().any(|c| c >= '\u{3000}'))
}
