//! The links the camera read (`Zone::CameraLinkList`, batch 1215): each as it was read, with what opens under it, for the person to
//! pick one. Over the camera's top edge in a headset (where its page then opens, a QR code's way), right of the panel on a screen.
//! Orbiters' own card, as the framing picker's: squircle rows, theme tokens, nothing round it but its card.

use super::look::Tiles as _;
use super::{fit, look, Action, Facts, Item, Look};
use egui::{pos2, vec2, Align2, Color32, Painter, Rect, Stroke};
use crate::controller::camera_tools::Fate;
use orbiters_i18n::{mark, tr};
use orbiters_n4n0_core::links::ReadLink;
use orbiters_ui::theme::{self, weight};
use orbiters_ui::{icons, widgets};

pub const TITLE: &str = mark("Links in view");
pub const PICK: &str = mark("Pick one to open it.");
/// The same list for a picture's codes (batch 1237), and what is said under it of the picture.
pub const PICTURE_TITLE: &str = mark("QR code in your picture");
pub const KEEP: &str = mark("Keep the picture");

/// What the note says of the picture's way.
pub fn fate_words(fate: Fate) -> &'static str {
    match fate {
        Fate::Going | Fate::Moving => mark("This picture goes to the Recycle Bin in a moment."),
        Fate::Kept => mark("The picture stays in your folder."),
        Fate::InTheBin => mark("The picture is in the Recycle Bin."),
        Fate::Stays => mark("The picture could not go to the Recycle Bin: it stays in your folder."),
    }
}

/// The place over the camera in a headset (410 wide): four rows and the head, from the camera's top edge up.
pub const VR_TALL: f32 = 300.0;
/// Its size right of the panel on a screen.
pub const DESK_SIZE: [f32; 2] = [198.0, 330.0];

const PAD: f32 = 12.0;
const HEAD: f32 = 44.0;
const GAP: f32 = 6.0;
const CLOSE: f32 = 26.0;
/// The note of the picture: beside its button where there is room, over it where not.
fn note_tall(wide: bool) -> f32 {
    if wide { 34.0 } else { 62.0 }
}

fn row_tall(wide: bool) -> f32 {
    if wide { 52.0 } else { 62.0 }
}

/// The links shown now.
pub fn links(facts: &Facts) -> &[ReadLink] {
    match &facts.camera.links {
        super::CameraLinks::Found(found) => found,
        _ => &[],
    }
}

/// The card's place in a part `w` x `h`: as tall as its rows, against the camera (its foot in a headset, its top on a screen).
fn card(w: f32, h: f32, rows: usize, note: bool, desktop: bool) -> Rect {
    let wide = w >= 320.0;
    let tall = (PAD + HEAD + rows as f32 * (row_tall(wide) + GAP) - GAP + PAD + if note { note_tall(wide) + GAP } else { 0.0 }).min(h);
    if desktop { Rect::from_min_size(pos2(0.0, 0.0), vec2(w, tall)) } else { Rect::from_min_size(pos2(0.0, h - tall), vec2(w, tall)) }
}

/// The items of the links' card in a part `w` x `h` units.
pub fn picker_items(w: f32, h: f32, facts: &Facts) -> Vec<Item> {
    let found = links(facts);
    if found.is_empty() {
        return Vec::new();
    }
    let wide = w >= 320.0;
    let picture = facts.camera.picture;
    let card = card(w, h, found.len(), picture.is_some(), facts.desktop);
    let mut out = vec![Item { action: Action::Idle, rect: card, look: Look::LinksCard }];
    out.push(Item { action: Action::CameraLinksClose, rect: Rect::from_min_size(pos2(card.right() - PAD - CLOSE, card.top() + PAD), vec2(CLOSE, CLOSE)), look: Look::Close });
    for (i, _) in found.iter().enumerate() {
        let top = card.top() + PAD + HEAD + i as f32 * (row_tall(wide) + GAP);
        out.push(Item { action: Action::CameraLinkOpen(i), rect: Rect::from_min_size(pos2(card.left() + PAD, top), vec2(card.width() - 2.0 * PAD, row_tall(wide))), look: Look::LinkRow(i) });
    }
    if let Some(picture) = picture {
        let note = Rect::from_min_max(pos2(card.left() + PAD, card.bottom() - PAD - note_tall(wide)), pos2(card.right() - PAD, card.bottom() - PAD));
        // The words take the button's place once there is nothing left to choose.
        let keep = match (picture.fate == Fate::Going, wide) {
            (false, _) => None,
            (true, true) => Some(Rect::from_min_max(pos2(note.right() - KEEP_WIDE, note.top() + 2.0), pos2(note.right(), note.bottom() - 2.0))),
            (true, false) => Some(Rect::from_min_max(pos2(note.left(), note.bottom() - 28.0), note.right_bottom())),
        };
        let words = match keep {
            Some(keep) if wide => Rect::from_min_max(note.min, pos2(keep.left() - 10.0, note.bottom())),
            Some(keep) => Rect::from_min_max(note.min, pos2(note.right(), keep.top() - 4.0)),
            None => note,
        };
        out.push(Item { action: Action::Idle, rect: words, look: Look::LinksPicture });
        out.extend(keep.map(|rect| Item { action: Action::CameraPictureKeep, rect, look: Look::PictureKeep }));
    }
    out
}

const KEEP_WIDE: f32 = 150.0;

/// Where the picture goes, on two lines at most.
pub fn draw_picture(p: &Painter, rect: Rect, facts: &Facts) {
    let Some(picture) = facts.camera.picture else { return };
    let font = look::font(11.0, weight::REGULAR);
    let mut job = egui::text::LayoutJob::simple(tr(fate_words(picture.fate)).to_string(), font, look::muted(), rect.width());
    job.wrap.max_rows = 2;
    let words = p.layout_job(job);
    p.galley(pos2(rect.left(), rect.center().y - words.size().y / 2.0), words, look::muted());
}

pub fn draw_keep(p: &Painter, rect: Rect, hovered: bool, pressed: bool) {
    let fill = if pressed { look::tile_down() } else if hovered { theme::mix(look::tile(), look::accent(), 0.3) } else { look::tile() };
    p.tile_filled(rect, look::radius(look::TILE_RADIUS), fill);
    let font = look::font(12.0, weight::SEMIBOLD);
    p.text(rect.center(), Align2::CENTER_CENTER, fit(p, tr(KEEP), &font, rect.width() - 12.0), font, look::label());
}

/// The card and its head: the title, and what to do.
pub fn draw_card(p: &Painter, rect: Rect, facts: &Facts) {
    let round = look::radius(look::CARD_RADIUS);
    p.tile_filled(rect, round, look::opaque());
    p.tile_stroke(rect.shrink(0.5), round, Stroke::new(1.0, Color32::from_white_alpha(26)), egui::StrokeKind::Middle);
    let room = rect.width() - 2.0 * PAD - CLOSE - 6.0;
    let title = look::font(14.0, weight::BOLD);
    p.text(pos2(rect.left() + PAD, rect.top() + PAD + 9.0), Align2::LEFT_CENTER, fit(p, tr(if facts.camera.picture.is_some() { PICTURE_TITLE } else { TITLE }), &title, room), title, look::label());
    let hint = look::font(11.0, weight::REGULAR);
    p.text(pos2(rect.left() + PAD, rect.top() + PAD + 27.0), Align2::LEFT_CENTER, fit(p, tr(PICK), &hint, room), hint, look::muted());
}

/// A link's row: what was read, in full on up to two lines (the end elided past them); what opens under it when it differs (the
/// `https://` put before an address written without it); the open sign at its end.
pub fn draw_row(p: &Painter, rect: Rect, link: Option<&ReadLink>, hovered: bool, pressed: bool) {
    let Some(link) = link else { return };
    let round = look::radius(look::TILE_RADIUS);
    let accent = look::accent();
    let fill = if pressed { look::tile_down() } else if hovered { theme::mix(look::tile(), accent, 0.22) } else { look::tile() };
    p.tile_filled(rect, round, fill);
    if hovered {
        p.tile_stroke(rect.shrink(0.5), round, Stroke::new(1.2, accent), egui::StrokeKind::Inside);
    }
    let icon_x = rect.left() + 16.0;
    widgets::icon(p, pos2(icon_x, rect.center().y), icons::LINK_SIMPLE, 16.0, if hovered { Color32::WHITE } else { look::muted() });
    widgets::icon(p, pos2(rect.right() - 15.0, rect.center().y), icons::ARROW_SQUARE_OUT, 14.0, if hovered { Color32::WHITE } else { look::muted() });
    let left = icon_x + 14.0;
    let room = rect.right() - 30.0 - left;
    let read_font = look::font(13.0, weight::SEMIBOLD);
    // The address under it only when it is more than the read text with "https://" before it (the caption names it in full anyway).
    let opens = (!same_address(&link.read, &link.url)).then(|| link.url.as_str());
    // What was read, whole: broken anywhere (an address has no spaces), two lines at most.
    let lines = broken(p, link.shown(), &read_font, room, 2);
    let small = look::font(10.5, weight::REGULAR);
    let line_h = 16.0;
    let block = lines.len() as f32 * line_h + if opens.is_some() { 14.0 } else { 0.0 };
    let mut y = rect.center().y - block / 2.0 + line_h / 2.0;
    for line in lines {
        p.text(pos2(left, y), Align2::LEFT_CENTER, line, read_font.clone(), look::label());
        y += line_h;
    }
    if let Some(opens) = opens {
        p.text(pos2(left, y - 1.0), Align2::LEFT_CENTER, fit(p, opens, &small, room), small, theme::alpha(look::label(), 0.6));
    }
}

/// Whether `url` is what was `read`, give or take the "https://" added and a last "/".
fn same_address(read: &str, url: &str) -> bool {
    let bare = |s: &str| s.trim_end_matches('/').to_string();
    let url = bare(url);
    let read = bare(read);
    url == read || url.strip_prefix("https://") == Some(read.as_str())
}

/// `text` in lines of at most `room` wide, broken between any two letters, `most` lines: the last ends with "…" when it does not fit.
fn broken(p: &Painter, text: &str, font: &egui::FontId, room: f32, most: usize) -> Vec<String> {
    let wide = |s: &str| p.layout_no_wrap(s.to_string(), font.clone(), Color32::WHITE).size().x;
    let mut lines = Vec::new();
    let mut rest: &str = text;
    while !rest.is_empty() && lines.len() < most {
        if lines.len() + 1 == most || wide(rest) <= room {
            lines.push(fit(p, rest, font, room));
            break;
        }
        let mut end = rest.len();
        while end > 1 && wide(&rest[..end]) > room {
            end = rest[..end].char_indices().last().map_or(0, |(i, _)| i);
        }
        let end = end.max(rest.chars().next().map_or(1, char::len_utf8));
        lines.push(rest[..end].to_string());
        rest = &rest[end..];
    }
    lines
}

#[cfg(test)]
mod tests {
    /// Batch 1215: a row shows the address under the read text only when it says more than "https://" before it.
    #[test]
    fn the_address_shows_under_the_read_text_only_when_it_differs_beyond_the_scheme() {
        assert!(super::same_address("discord.gg/abc", "https://discord.gg/abc"));
        assert!(super::same_address("https://orbiters.cc/", "https://orbiters.cc"));
        assert!(!super::same_address("Discord.gg/abc", "https://discord.gg/abc"), "a changed letter is shown");
        assert!(!super::same_address("http://example.com", "https://example.com"));
    }
}
