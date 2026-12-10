//! Shared notification design for social events (batch 1211):
//! - **Group photo announcement** ([`GroupPhotoCard`]): larger, high-visibility card with group icon, group name,
//!   author, announcement text (without `[Group photo]`), primary **"Invite me"** button, and full-height `×` dismiss.
//! - **"Want to play with you"** ([`WantToPlayCard`]): sleek card at the bottom center of the VR view (and the usual
//!   notification corner on desktop) with friend avatar, title, one-line context, primary **"Invite"** / **"Open in Social"**
//!   button, and full-height `×` dismiss.
//! - **Author auto-invite status bar** ([`auto_invite_bar`]): compact pill with a **Stop** button shown while the poster's
//!   15-minute group-member auto-invite window is running.
//!
//! Both cards share the exact same frameless, semi-transparent Orbiters surface ([`paint_shell`]) as
//! [`crate::world_notice`] and [`crate::avatar_gun_ui`]: no window frame in VR, readable at ~1° text height in a headset,
//! laser-friendly hit targets, and keyboard shortcuts (Left Alt + 1 / 2) on desktop overlays.

use crate::backend::Ctl;
use crate::controller::social_notice::{INVITE_SENT_SELF, REQUEST_SENT};
use crate::parts::social_notice::{AutoInviteStatus, GroupPhotoCard, InviteAction, SocialNoticeCommand, WantToPlayAction, WantToPlayCard};
use crate::world_notice::{self, FADE_IN_MS, FADE_OUT_MS, GROUND, POINTED_EVERY, WINDOW_GROUND};
use egui::{pos2, vec2, Align2, Color32, Context, Id, Order, Painter, Pos2, Rect, Sense, TextureId, Vec2};
use orbiters_i18n::{mark, tr};
use orbiters_ui::icons;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets;

pub const GROUP_PHOTO_BADGE: &str = mark("Group photo");
pub const INVITE_ME: &str = mark("Invite me");
pub const REQUESTING: &str = mark("Sending…");
pub const INVITE_ACTION: &str = mark("Invite");
pub const INVITE_SENT: &str = mark("Invite sent");
pub const OPEN_IN_SOCIAL: &str = mark("Open in Social");
pub const WANT_TO_PLAY_FALLBACK: &str = mark("Open Social to invite or join");
pub const STOP_AUTO_INVITE: &str = mark("Stop");

const DARKER: f32 = 0.14;
/// Right-end dismiss strip width (in card units): ~4 cm in VR for effortless laser hits.
pub const CLOSE_W: f32 = 48.0;

// --- Group photo announcement geometry (intentionally larger than ordinary notices) ---
pub const GROUP_CARD: Vec2 = vec2(420.0, 140.0);
const GROUP_PAD: f32 = 18.0;
const GROUP_THUMB: f32 = 68.0;
const GROUP_WORDS_X: f32 = GROUP_PAD + GROUP_THUMB + 14.0;
const GROUP_PILL_Y: f32 = 98.0;
const GROUP_PILL_H: f32 = 28.0;

pub const GROUP_VR_S: f32 = 2.2;
pub const GROUP_VR_PX: [u32; 2] = [924, 308];
pub const GROUP_VR_WIDTH_M: f32 = 0.34;
/// Bottom-center in VR: 0.62 m ahead, 0.17 m below gaze, centered horizontally (`right = 0.0`).
pub const GROUP_VR_SPOT: (f32, f32, f32) = (0.62, 0.17, 0.0);

// --- "Want to play with you" geometry ---
pub const PLAY_CARD: Vec2 = vec2(396.0, 108.0);
const PLAY_PAD: f32 = 18.0;
const PLAY_AVATAR: f32 = 58.0;
const PLAY_WORDS_X: f32 = PLAY_PAD + PLAY_AVATAR + 14.0;
const PLAY_PILL_Y: f32 = 68.0;
const PLAY_PILL_H: f32 = 26.0;

pub const PLAY_VR_S: f32 = 2.2;
pub const PLAY_VR_PX: [u32; 2] = [872, 238];
pub const PLAY_VR_WIDTH_M: f32 = 0.30;
/// Bottom-center of the VR view (owner: "a notification showing at the center bottom of the screen").
pub const PLAY_VR_SPOT: (f32, f32, f32) = (0.62, 0.19, 0.0);

/// Interactive parts shared by both social notification cards.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Primary,
    Close,
}

fn group_primary_rect(card: &GroupPhotoCard) -> Rect {
    let max_w = GROUP_CARD.x - CLOSE_W - 10.0 - GROUP_WORDS_X;
    let w = if matches!(card.action, InviteAction::Idle | InviteAction::Working) { 148.0_f32.min(max_w) } else { max_w };
    Rect::from_min_size(pos2(GROUP_WORDS_X, GROUP_PILL_Y), vec2(w, GROUP_PILL_H))
}

fn group_close_rect() -> Rect {
    Rect::from_min_max(pos2(GROUP_CARD.x - CLOSE_W, 0.0), GROUP_CARD.to_pos2())
}

fn play_primary_rect(card: &WantToPlayCard) -> Rect {
    let max_w = PLAY_CARD.x - CLOSE_W - 10.0 - PLAY_WORDS_X;
    let w = match card.action {
        WantToPlayAction::Idle if card.can_invite => 124.0_f32.min(max_w),
        WantToPlayAction::Idle => 160.0_f32.min(max_w),
        WantToPlayAction::Sending => 144.0_f32.min(max_w),
        WantToPlayAction::Invited | WantToPlayAction::Failed { .. } => max_w,
    };
    Rect::from_min_size(pos2(PLAY_WORDS_X, PLAY_PILL_Y), vec2(w, PLAY_PILL_H))
}

fn play_close_rect() -> Rect {
    Rect::from_min_max(pos2(PLAY_CARD.x - CLOSE_W, 0.0), PLAY_CARD.to_pos2())
}

pub fn group_part_at(card: &GroupPhotoCard, p: Pos2) -> Option<Part> {
    if !Rect::from_min_size(Pos2::ZERO, GROUP_CARD).contains(p) {
        return None;
    }
    if group_close_rect().contains(p) {
        return Some(Part::Close);
    }
    if card.pressable() && group_primary_rect(card).expand(6.0).contains(p) {
        return Some(Part::Primary);
    }
    None
}

pub fn group_part_at_uv(card: &GroupPhotoCard, uv: [f32; 2]) -> Option<Part> {
    group_part_at(card, pos2(uv[0] * GROUP_CARD.x, uv[1] * GROUP_CARD.y))
}

pub fn play_part_at(card: &WantToPlayCard, p: Pos2) -> Option<Part> {
    if !Rect::from_min_size(Pos2::ZERO, PLAY_CARD).contains(p) {
        return None;
    }
    if play_close_rect().contains(p) {
        return Some(Part::Close);
    }
    if card.pressable() && play_primary_rect(card).expand(6.0).contains(p) {
        return Some(Part::Primary);
    }
    None
}

pub fn play_part_at_uv(card: &WantToPlayCard, uv: [f32; 2]) -> Option<Part> {
    play_part_at(card, pos2(uv[0] * PLAY_CARD.x, uv[1] * PLAY_CARD.y))
}

pub fn group_keyed(card: &GroupPhotoCard) -> Vec<(Part, Rect)> {
    let mut out = Vec::new();
    if card.pressable() {
        out.push((Part::Primary, group_primary_rect(card)));
    }
    out.push((Part::Close, group_close_rect()));
    out
}

pub fn play_keyed(card: &WantToPlayCard) -> Vec<(Part, Rect)> {
    let mut out = Vec::new();
    if card.pressable() {
        out.push((Part::Primary, play_primary_rect(card)));
    }
    out.push((Part::Close, play_close_rect()));
    out
}

pub fn opacity_of(until_ms: u64, for_ms: u64, now_ms: u64) -> f32 {
    let came = until_ms.saturating_sub(for_ms);
    let since = now_ms.saturating_sub(came) as f32 / FADE_IN_MS as f32;
    let left = until_ms.saturating_sub(now_ms) as f32 / FADE_OUT_MS as f32;
    since.min(left).clamp(0.0, 1.0)
}

fn still_for_ms(until_ms: u64, for_ms: u64, now_ms: u64) -> u64 {
    let o = opacity_of(until_ms, for_ms, now_ms);
    if o > 0.0 && o < 1.0 {
        return 0;
    }
    until_ms.saturating_sub(now_ms).saturating_sub(FADE_OUT_MS)
}

// --- Shared visual grammar (frameless, semi-transparent, integrated with Orbiters accent) ---

fn paint_shell(p: &Painter, at: Pos2, size: Vec2, s: f32, ground: f32, hovered: bool) {
    let rect = Rect::from_min_size(at, size * s);
    let g = if hovered { (ground + DARKER).min(0.96) } else { ground };
    widgets::frame(p, rect, theme::CARD_RADIUS * s, theme::alpha(theme::ink_950(), g));
    // Subtle inset left accent ribbon — identifies Orbiters social alerts cleanly with zero window frame.
    let ribbon = Rect::from_min_max(at + vec2(6.0, 24.0) * s, at + vec2(9.0, size.y - 24.0) * s);
    p.rect_filled(ribbon, 1.5 * s, theme::alpha(theme::accent(), 0.90));
}

fn paint_close(p: &Painter, at: Pos2, size: Vec2, s: f32, lit: bool) {
    let left = size.x - CLOSE_W;
    let zone = Rect::from_min_max(at + vec2(left, 0.0) * s, at + size * s);
    p.line_segment([at + vec2(left, 20.0) * s, at + vec2(left, size.y - 20.0) * s], egui::Stroke::new(1.0 * s, theme::white(0.12)));
    if lit {
        p.circle_filled(zone.center(), 15.0 * s, theme::white(0.16));
    }
    widgets::icon(p, zone.center(), icons::X, 15.0 * s, if lit { theme::fg() } else { theme::fg_2() });
}

#[derive(Clone, Copy)]
enum PillLook {
    Primary,
    Busy,
    Ok,
    Warn,
}

fn paint_pill(p: &Painter, rect: Rect, words: &str, glyph: &str, look: PillLook, lit: bool, s: f32) {
    let (fill, ink, icon_ink) = match (look, lit) {
        (PillLook::Primary, false) => (theme::accent(), theme::ink_950(), theme::ink_950()),
        (PillLook::Primary, true) => (theme::mix(theme::accent(), theme::fg(), 0.25), theme::ink_950(), theme::ink_950()),
        (PillLook::Busy, _) => (theme::white(0.10), theme::fg(), theme::accent()),
        (PillLook::Ok, _) => (theme::alpha(theme::accent(), 0.20), theme::fg(), theme::accent()),
        (PillLook::Warn, false) => (theme::alpha(theme::WARN, 0.22), theme::fg(), theme::WARN),
        (PillLook::Warn, true) => (theme::alpha(theme::WARN, 0.34), theme::fg(), theme::WARN),
    };
    p.rect_filled(rect, rect.height() / 2.0, fill);
    if !matches!(look, PillLook::Primary) {
        let stroke = match look {
            PillLook::Ok => theme::alpha(theme::accent(), 0.45),
            PillLook::Warn => theme::alpha(theme::WARN, 0.55),
            _ => theme::white(0.18),
        };
        p.rect_stroke(rect, rect.height() / 2.0, egui::Stroke::new(1.0 * s, stroke), egui::StrokeKind::Inside);
    }
    let icon_size = 13.5 * s;
    let gap = 6.0 * s;
    let pad_x = 12.0 * s;
    let icon_block = icon_size + gap;
    let max_text_w = (rect.width() - pad_x * 2.0 - icon_block).max(16.0 * s);
    let size = crate::mismatch::fitting(p, words, &[12.5 * s, 12.0 * s, 11.5 * s, 11.0 * s, 10.5 * s], max_text_w);
    let txt = Txt::new(words, size).weight(weight::SEMIBOLD).color(ink);
    let galley = p.layout_job(txt.job_truncated(max_text_w));
    let text_w = galley.size().x.min(max_text_w);
    let total_w = icon_block + text_w;
    let start_x = rect.center().x - total_w * 0.5;
    let icon_center = pos2(start_x + icon_size * 0.5, rect.center().y);
    match look {
        PillLook::Busy => orbiters_ui::feedback::spinner(p, icon_center, 5.5 * s, 1.5 * s, icon_ink),
        _ => widgets::icon(p, icon_center, glyph, icon_size, icon_ink),
    }
    let text_rect = Align2::LEFT_CENTER.anchor_size(pos2(start_x + icon_block, rect.center().y), galley.size());
    p.galley(text_rect.min, galley, ink);
}

fn paint_wrapped(p: &Painter, at: Pos2, text: &str, sizes: &[f32], width: f32, rows: usize, strong: bool, color: Color32) -> f32 {
    let job_at = |size: f32| {
        let mut txt = Txt::new(text, size).color(color).line_height(size * 1.24);
        if strong {
            txt = txt.weight(weight::SEMIBOLD);
        }
        let mut job = txt.job(width);
        job.wrap.max_rows = rows;
        job.wrap.overflow_character = Some('\u{2026}');
        job
    };
    let fits = |size: f32| {
        let mut job = job_at(size);
        job.wrap.max_rows = usize::MAX;
        p.layout_job(job).rows.len() <= rows
    };
    let size = sizes.iter().copied().find(|&z| fits(z)).unwrap_or(*sizes.last().unwrap_or(&12.0));
    let galley = p.layout_job(job_at(size));
    let high = galley.size().y;
    p.galley(at, galley, color);
    high
}

/// Paints the larger **Group photo announcement** notification card.
pub fn paint_group_photo(p: &Painter, at: Pos2, s: f32, ground: f32, card: &GroupPhotoCard, picture: Option<TextureId>, hover: Option<Part>) {
    let u = |x: f32, y: f32| at + vec2(x, y) * s;
    let ur = |r: Rect| Rect::from_min_max(u(r.min.x, r.min.y), u(r.max.x, r.max.y));
    paint_shell(p, at, GROUP_CARD, s, ground, hover.is_some());

    // Group icon (squircle) + small camera badge so it always reads as a group photo announcement.
    let thumb = Rect::from_min_size(u(GROUP_PAD, GROUP_PAD), Vec2::splat(GROUP_THUMB) * s);
    let thumb_r = theme::squircle(theme::TILE_RADIUS * s);
    let radii = [thumb_r; 4];
    if let Some(id) = picture {
        orbiters_ui::paint::squircle_texture(p, thumb, radii, id, crate::avatar_gun_ui::cover_uv(thumb.size(), 1.0), Color32::WHITE);
        // Subtle camera corner badge over the group icon.
        let badge_c = thumb.right_bottom() - vec2(4.0, 4.0) * s;
        p.circle_filled(badge_c, 12.0 * s, theme::alpha(theme::ink_950(), 0.92));
        p.circle_filled(badge_c, 10.0 * s, theme::accent());
        widgets::icon(p, badge_c, icons::CAMERA, 12.0 * s, theme::ink_950());
    } else {
        widgets::frame(p, thumb, theme::TILE_RADIUS * s, theme::alpha(theme::accent(), 0.16));
        orbiters_ui::paint::stroke_squircle(p, thumb, thumb_r, egui::Stroke::new(1.2 * s, theme::alpha(theme::accent(), 0.45)));
        widgets::icon(p, thumb.center(), icons::CAMERA, 30.0 * s, theme::accent());
    }

    let right_x = GROUP_CARD.x - CLOSE_W - 10.0;
    let col_w = (right_x - GROUP_WORDS_X) * s;

    // Header row: group name + soft "Group photo" tag pill on the right.
    let badge_text = tr(GROUP_PHOTO_BADGE);
    let badge_font = 10.5 * s;
    let badge_txt = Txt::new(badge_text, badge_font).weight(weight::SEMIBOLD).color(theme::accent());
    let badge_w = p.layout_job(badge_txt.job(f32::INFINITY)).size().x + 16.0 * s;
    let show_badge = badge_w < col_w * 0.45;
    let name_room = if show_badge { col_w - badge_w - 8.0 * s } else { col_w };
    let heading = if !card.group_name.is_empty() {
        card.group_name.as_str()
    } else if !card.title.is_empty() {
        card.title.as_str()
    } else {
        tr(GROUP_PHOTO_BADGE)
    };
    let h_size = crate::mismatch::fitting(p, heading, &[15.5 * s, 14.5 * s, 13.5 * s, 12.5 * s], name_room);
    widgets::text_truncated(p, u(GROUP_WORDS_X, 24.0), Align2::LEFT_CENTER, &Txt::new(heading, h_size).weight(weight::SEMIBOLD).color(theme::fg()), name_room + 2.0 * s);

    if show_badge {
        let badge_rect = Rect::from_min_size(pos2(u(right_x, 0.0).x - badge_w, u(0.0, 15.0).y), vec2(badge_w, 18.0 * s));
        p.rect_filled(badge_rect, 9.0 * s, theme::alpha(theme::accent(), 0.18));
        widgets::text(p, badge_rect.center(), Align2::CENTER_CENTER, &badge_txt);
    }

    // Second line: author (and post title when it adds info beyond the group name).
    let meta = match (!card.title.is_empty() && card.title != card.group_name, !card.author_name.is_empty()) {
        (true, true) => orbiters_i18n::tr!("{title} · by {author}", title = card.title.as_str(), author = card.author_name.as_str()),
        (false, true) => orbiters_i18n::tr!("By {author}", author = card.author_name.as_str()),
        (true, false) => card.title.clone(),
        (false, false) => String::new(),
    };
    let body_top = if !meta.is_empty() {
        widgets::text_truncated(p, u(GROUP_WORDS_X, 42.0), Align2::LEFT_CENTER, &Txt::new(&meta, 11.5 * s).weight(weight::MEDIUM).color(theme::fg_2()), col_w);
        53.0
    } else {
        40.0
    };

    // Announcement body (without the `[Group photo]` marker), up to 2 crisp lines.
    if !card.message.is_empty() {
        paint_wrapped(p, u(GROUP_WORDS_X, body_top), &card.message, &[13.0 * s, 12.5 * s, 12.0 * s], col_w, 2, false, theme::fg());
    }

    // Primary button: "Invite me" (or live status after click).
    let pill_rect = ur(group_primary_rect(card));
    let lit = hover == Some(Part::Primary);
    match &card.action {
        InviteAction::Idle => paint_pill(p, pill_rect, tr(INVITE_ME), icons::PAPER_PLANE_TILT, PillLook::Primary, lit, s),
        InviteAction::Working => paint_pill(p, pill_rect, tr(REQUESTING), icons::CIRCLE_NOTCH, PillLook::Busy, false, s),
        InviteAction::Joined { label } => {
            let text = if label.is_empty() { tr(INVITE_SENT_SELF) } else { label.as_str() };
            paint_pill(p, pill_rect, text, icons::CHECK_CIRCLE, PillLook::Ok, false, s);
        }
        InviteAction::Requested => paint_pill(p, pill_rect, tr(REQUEST_SENT), icons::CHECK_CIRCLE, PillLook::Ok, false, s),
        InviteAction::Failed { reason } => paint_pill(p, pill_rect, reason, icons::WARNING_CIRCLE, PillLook::Warn, lit, s),
    }

    paint_close(p, at, GROUP_CARD, s, hover == Some(Part::Close));
}

/// Paints the **"Want to play with you"** notification card (bottom-center in VR, corner on desktop).
pub fn paint_want_to_play(p: &Painter, at: Pos2, s: f32, ground: f32, card: &WantToPlayCard, picture: Option<TextureId>, hover: Option<Part>) {
    let u = |x: f32, y: f32| at + vec2(x, y) * s;
    let ur = |r: Rect| Rect::from_min_max(u(r.min.x, r.min.y), u(r.max.x, r.max.y));
    paint_shell(p, at, PLAY_CARD, s, ground, hover.is_some());

    // Circular avatar with soft blooming accent ring.
    let avatar_center = u(PLAY_PAD + PLAY_AVATAR * 0.5, PLAY_CARD.y * 0.5);
    let avatar_rect = Rect::from_center_size(avatar_center, Vec2::splat(PLAY_AVATAR) * s);
    // Soft bloom halo behind the circle.
    p.circle_filled(avatar_center, (PLAY_AVATAR * 0.5 + 5.0) * s, theme::alpha(theme::accent(), 0.14));
    if let Some(id) = picture {
        orbiters_ui::paint::circle_texture(p, avatar_rect, id, crate::avatar_gun_ui::cover_uv(avatar_rect.size(), 1.0), Color32::WHITE);
    } else {
        p.circle_filled(avatar_center, PLAY_AVATAR * 0.5 * s, theme::alpha(theme::accent(), 0.18));
        widgets::icon_fill(p, avatar_center, icons::GAME_CONTROLLER, 24.0 * s, theme::accent());
    }
    orbiters_ui::paint::ring(p, avatar_center, (PLAY_AVATAR * 0.5 + 1.0) * s, 1.8 * s, theme::alpha(theme::accent(), 0.85));

    let right_x = PLAY_CARD.x - CLOSE_W - 10.0;
    let col_w = (right_x - PLAY_WORDS_X) * s;

    let title = orbiters_i18n::tr!("{name} wants to play with you", name = card.from_name.as_str());
    let title_h = paint_wrapped(p, u(PLAY_WORDS_X, 15.0), &title, &[14.0 * s, 13.5 * s, 13.0 * s, 12.5 * s, 12.0 * s], col_w, 2, true, theme::fg()) / s;
    let sub_top = 15.0 + title_h + 4.0;
    if sub_top + 12.0 <= PLAY_PILL_Y - 2.0 {
        let line = if !card.subtitle.is_empty() { card.subtitle.as_str() } else { tr(WANT_TO_PLAY_FALLBACK) };
        widgets::text_truncated(p, u(PLAY_WORDS_X, sub_top + 6.0), Align2::LEFT_CENTER, &Txt::new(line, 12.0 * s).color(theme::fg_2()), col_w);
    }

    let pill_rect = ur(play_primary_rect(card));
    let lit = hover == Some(Part::Primary);
    match &card.action {
        WantToPlayAction::Idle => {
            if card.can_invite {
                paint_pill(p, pill_rect, tr(INVITE_ACTION), icons::PAPER_PLANE_TILT, PillLook::Primary, lit, s);
            } else {
                paint_pill(p, pill_rect, tr(OPEN_IN_SOCIAL), icons::USERS_THREE, PillLook::Primary, lit, s);
            }
        }
        WantToPlayAction::Sending => paint_pill(p, pill_rect, tr(REQUESTING), icons::CIRCLE_NOTCH, PillLook::Busy, false, s),
        WantToPlayAction::Invited => paint_pill(p, pill_rect, tr(INVITE_SENT), icons::CHECK_CIRCLE, PillLook::Ok, false, s),
        WantToPlayAction::Failed { reason } => paint_pill(p, pill_rect, reason, icons::WARNING_CIRCLE, PillLook::Warn, lit, s),
    }

    paint_close(p, at, PLAY_CARD, s, hover == Some(Part::Close));
}

struct ArtSlot {
    url: String,
    version: u32,
    image: Option<std::sync::Arc<egui::ColorImage>>,
}

static OVERLAY_ART: std::sync::OnceLock<std::sync::Mutex<ArtSlot>> = std::sync::OnceLock::new();

fn overlay_art() -> &'static std::sync::Mutex<ArtSlot> {
    OVERLAY_ART.get_or_init(|| std::sync::Mutex::new(ArtSlot { url: String::new(), version: 0, image: None }))
}

/// Begins a non-blocking background fetch for a social notice's group icon or friend avatar (at most one kept in memory).
pub fn prime_art(url: &str, user: Option<&str>, backend: &Ctl, snap: &crate::state::Snapshot) {
    if cfg!(test) || url.is_empty() {
        return;
    }
    let version = {
        use orbiters_core::locks::Locked as _;
        let mut slot = overlay_art().locked();
        if slot.url == url {
            return;
        }
        slot.url = url.to_string();
        slot.image = None;
        slot.version = slot.version.wrapping_add(1).max(1);
        slot.version
    };
    let url = url.to_string();
    let user = user.map(str::to_string);
    let backend = backend.clone();
    let scope = crate::controller::vrchat_data::Scope::of(snap);
    let _ = std::thread::Builder::new().name("social-notice-art".into()).spawn(move || { // i18n: not shown (thread name)
        use orbiters_core::locks::Locked as _;
        let url_store = url.clone();
        let deliver = std::sync::Arc::new(move |img: Option<egui::ColorImage>| {
            let Some(img) = img else { return };
            let mut slot = overlay_art().locked();
            if slot.url == url_store {
                slot.version = version.wrapping_add(1).max(1);
                slot.image = Some(std::sync::Arc::new(img));
            }
        });
        let via = Some(crate::worlds::profile_fetch(&backend, &scope));
        let later = deliver.clone();
        let interim = deliver.clone();
        let account = scope.account();
        if let Some(found) = crate::worlds::profile_pictures::Profiles::of(account.as_ref()).load(
            &url,
            user.as_deref(),
            via,
            move |old| interim(Some(old)),
            Box::new(move |img| later(img)),
        ) {
            deliver(Some(found));
        }
    });
}

fn art_version(url: &str) -> u32 {
    if url.is_empty() {
        return 0;
    }
    use orbiters_core::locks::Locked as _;
    let slot = overlay_art().locked();
    if slot.url == url && slot.image.is_some() { slot.version } else { 0 }
}

fn art_texture(ctx: &Context, url: &str) -> Option<TextureId> {
    if url.is_empty() {
        return None;
    }
    let (ver, img) = {
        use orbiters_core::locks::Locked as _;
        let slot = overlay_art().locked();
        if slot.url != url {
            return None;
        }
        (slot.version, slot.image.clone()?)
    };
    let key = Id::unique("social-notice-overlay-art");
    ctx.data_mut(|d| {
        if let Some((cached_url, cached_ver, handle)) = d.get_temp::<(String, u32, egui::TextureHandle)>(key) {
            if cached_url == url && cached_ver == ver {
                return Some(handle.id());
            }
        }
        let handle = ctx.load_texture("social-notice-art", (*img).clone(), egui::TextureOptions::LINEAR);
        let id = handle.id();
        d.insert_temp(key, (url.to_string(), ver, handle));
        Some(id)
    })
}

pub fn paint_group_photo_vr(p: &Painter, card: &GroupPhotoCard, hover: Option<Part>) {
    let pic = art_texture(p.ctx(), &card.group_icon);
    paint_group_photo(p, Pos2::ZERO, GROUP_VR_S, GROUND, card, pic, hover);
}

pub fn paint_want_to_play_vr(p: &Painter, card: &WantToPlayCard, hover: Option<Part>) {
    let pic = art_texture(p.ctx(), &card.from_icon);
    paint_want_to_play(p, Pos2::ZERO, PLAY_VR_S, GROUND, card, pic, hover);
}

pub fn group_look(card: &GroupPhotoCard) -> u64 {
    crate::overlay::floating::prompt::look_of((card.id, &card.group_name, &card.title, &card.message, &card.author_name, art_version(&card.group_icon), format!("{:?}", card.action)))
}

pub fn play_look(card: &WantToPlayCard) -> u64 {
    crate::overlay::floating::prompt::look_of((card.id, &card.from_name, &card.subtitle, card.can_invite, art_version(&card.from_icon), format!("{:?}", card.action)))
}

// --- Desktop window rendering (bottom-right stack) ---

const WINDOW_S: f32 = 1.05;
const MARGIN: f32 = 20.0;

/// Draws active group photo & want-to-play cards (and the poster's auto-invite bar when active) in the desktop window's
/// bottom-right corner stack, returning the total vertical height consumed so higher cards can stack cleanly.
/// Also returns `Some(friend_id)` when the user clicked "Open in Social" on a want-to-play card.
pub fn window(
    ctx: &Context,
    ctl: &Ctl,
    group_photo: Option<&GroupPhotoCard>,
    group_picture: Option<TextureId>,
    want_to_play: Option<&WantToPlayCard>,
    play_picture: Option<TextureId>,
    auto_invite: Option<&AutoInviteStatus>,
    mut lift: f32,
) -> (f32, Option<String>) {
    let now = crate::controller::unix_ms();
    let screen = ctx.content_rect();
    let mut open_social: Option<String> = None;
    let start_lift = lift;

    // The Group page shows its own card for it: the pill is for every other page, never both at once.
    let banner_shown = ctx.data(|d| d.get_temp::<u64>(banner_drawn_id())).is_some_and(|pass| pass + 1 >= ctx.cumulative_pass_nr());
    if let Some(status) = auto_invite.filter(|s| s.active(now) && !banner_shown) {
        let h = auto_invite_window_pill(ctx, ctl, status, screen, lift, now);
        lift += h + 10.0;
    }

    if let Some(card) = want_to_play.filter(|c| c.up(now)) {
        let size = PLAY_CARD * WINDOW_S;
        let rect = Rect::from_min_size(pos2(screen.right() - MARGIN - size.x, screen.bottom() - MARGIN - size.y - lift), size);
        let id = Id::unique(("orbiters-want-to-play-card", card.id));
        let shown = opacity_of(card.until_ms, card.for_ms, now);
        orbiters_ui::front::area(ctx, id, Order::Foreground, false).fixed_pos(screen.min).interactable(true).show(ctx, |ui| {
            let mut p = ui.painter().clone();
            p.multiply_opacity(shown);
            let resp = ui.interact(rect, id.with("card"), Sense::click());
            let part = |at: Option<Pos2>| at.and_then(|h| play_part_at(card, ((h - rect.min) / WINDOW_S).to_pos2()));
            let hover = part(resp.hover_pos());
            if hover.is_some() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let said = Id::unique(("orbiters-want-to-play-pointed", card.id));
            let mut last = ctx.data(|d| d.get_temp::<std::time::Instant>(said));
            if world_notice::pointed_due(&mut last, resp.hovered(), std::time::Instant::now()) {
                ctl.social_notice(SocialNoticeCommand::PointedWantToPlay { id: card.id });
            }
            ctx.data_mut(|d| {
                if let Some(at) = last { d.insert_temp(said, at); } else { d.remove::<std::time::Instant>(said); }
            });
            if resp.hovered() {
                ctx.request_repaint_after(POINTED_EVERY);
            }
            paint_want_to_play(&p, rect.min, WINDOW_S, WINDOW_GROUND, card, play_picture, hover);
            if resp.clicked() {
                match part(resp.interact_pointer_pos()) {
                    Some(Part::Close) => ctl.social_notice(SocialNoticeCommand::DismissWantToPlay { id: card.id }),
                    Some(Part::Primary) => {
                        if card.can_invite {
                            ctl.social_notice(SocialNoticeCommand::WantToPlayAct { id: card.id });
                        } else {
                            open_social = Some(card.from_id.clone());
                            ctl.social_notice(SocialNoticeCommand::DismissWantToPlay { id: card.id });
                        }
                    }
                    None => {
                        // Clicking the card body outside the cross opens that friend in Social on desktop.
                        open_social = Some(card.from_id.clone());
                    }
                }
            }
        });
        match still_for_ms(card.until_ms, card.for_ms, now) {
            0 => ctx.request_repaint_after(std::time::Duration::from_millis(16)),
            ms => ctx.request_repaint_after(std::time::Duration::from_millis(ms.min(5_000))),
        }
        lift += size.y + 12.0;
    }

    if let Some(card) = group_photo.filter(|c| c.up(now)) {
        let size = GROUP_CARD * WINDOW_S;
        let rect = Rect::from_min_size(pos2(screen.right() - MARGIN - size.x, screen.bottom() - MARGIN - size.y - lift), size);
        let id = Id::unique(("orbiters-group-photo-card", card.id));
        let shown = opacity_of(card.until_ms, card.for_ms, now);
        orbiters_ui::front::area(ctx, id, Order::Foreground, false).fixed_pos(screen.min).interactable(true).show(ctx, |ui| {
            let mut p = ui.painter().clone();
            p.multiply_opacity(shown);
            let resp = ui.interact(rect, id.with("card"), Sense::click());
            let part = |at: Option<Pos2>| at.and_then(|h| group_part_at(card, ((h - rect.min) / WINDOW_S).to_pos2()));
            let hover = part(resp.hover_pos());
            if hover.is_some() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let said = Id::unique(("orbiters-group-photo-pointed", card.id));
            let mut last = ctx.data(|d| d.get_temp::<std::time::Instant>(said));
            if world_notice::pointed_due(&mut last, resp.hovered(), std::time::Instant::now()) {
                ctl.social_notice(SocialNoticeCommand::PointedGroupPhoto { id: card.id });
            }
            ctx.data_mut(|d| {
                if let Some(at) = last { d.insert_temp(said, at); } else { d.remove::<std::time::Instant>(said); }
            });
            if resp.hovered() {
                ctx.request_repaint_after(POINTED_EVERY);
            }
            paint_group_photo(&p, rect.min, WINDOW_S, WINDOW_GROUND, card, group_picture, hover);
            if resp.clicked() {
                match part(resp.interact_pointer_pos()) {
                    Some(Part::Close) => ctl.social_notice(SocialNoticeCommand::DismissGroupPhoto { id: card.id }),
                    Some(Part::Primary) => ctl.social_notice(SocialNoticeCommand::GroupPhotoInviteMe { id: card.id }),
                    None => {}
                }
            }
        });
        match still_for_ms(card.until_ms, card.for_ms, now) {
            0 => ctx.request_repaint_after(std::time::Duration::from_millis(16)),
            ms => ctx.request_repaint_after(std::time::Duration::from_millis(ms.min(5_000))),
        }
        lift += size.y + 12.0;
    }

    (lift - start_lift, open_social)
}

/// Compact floating pill in the desktop window while the poster's 15-minute auto-invite session is active.
fn banner_drawn_id() -> Id {
    Id::unique("orbiters-auto-invite-banner-drawn")
}

fn auto_invite_window_pill(ctx: &Context, ctl: &Ctl, status: &AutoInviteStatus, screen: Rect, lift: f32, now_ms: u64) -> f32 {
    // As wide as its words and Stop need (never cut), within the window.
    let words = if status.sent_count > 0 {
        orbiters_i18n::tr!("Auto-inviting {group} · {mins}m · {sent} sent", group = status.group_name.as_str(), mins = status.minutes_left(now_ms), sent = status.sent_count)
    } else {
        orbiters_i18n::tr!("Auto-inviting {group} · {mins}m left", group = status.group_name.as_str(), mins = status.minutes_left(now_ms))
    };
    let text_w = ctx.layer_painter(egui::LayerId::background()).layout_job(Txt::new(&words, 12.5).weight(weight::MEDIUM).job(f32::INFINITY)).size().x;
    let size = vec2((34.0 + text_w + 10.0 + 96.0 + 8.0).clamp(300.0, (screen.width() - 2.0 * MARGIN).max(300.0)), 48.0);
    let rect = Rect::from_min_size(pos2(screen.right() - MARGIN - size.x, screen.bottom() - MARGIN - size.y - lift), size);
    let id = Id::unique("orbiters-auto-invite-pill");
    orbiters_ui::front::area(ctx, id, Order::Foreground, false).fixed_pos(rect.min).interactable(true).show(ctx, |ui| {
        ui.set_min_size(size);
        let p = ui.painter().clone();
        widgets::frame(&p, rect, theme::TILE_RADIUS, theme::alpha(theme::ink_950(), WINDOW_GROUND));
        orbiters_ui::paint::stroke_squircle(&p, rect, theme::squircle(theme::TILE_RADIUS), theme::hairline());
        widgets::status_dot(&p, pos2(rect.left() + 18.0, rect.center().y), widgets::Tone::Ok, true);
        let mins = status.minutes_left(now_ms);
        let label = if status.sent_count > 0 {
            orbiters_i18n::tr!("Auto-inviting {group} · {mins}m · {sent} sent", group = status.group_name.as_str(), mins = mins, sent = status.sent_count)
        } else {
            orbiters_i18n::tr!("Auto-inviting {group} · {mins}m left", group = status.group_name.as_str(), mins = mins)
        };
        let stop = widgets::Button::new(tr(STOP_AUTO_INVITE))
            .icon(icons::X)
            .variant(widgets::Variant::Danger)
            .size(widgets::Size::Sm)
            .id_salt("auto-invite-pill-stop");
        let stop_w = stop.desired_width(ui);
        let stop_rect = Rect::from_min_size(pos2(rect.right() - stop_w - 8.0, rect.center().y - 16.0), vec2(stop_w, 32.0));
        let text_w = (stop_rect.left() - (rect.left() + 34.0) - 10.0).max(40.0);
        widgets::text_truncated(&p, pos2(rect.left() + 34.0, rect.center().y), Align2::LEFT_CENTER, &Txt::new(&label, 12.5).weight(weight::MEDIUM).color(theme::fg()), text_w);
        if widgets::activated(&stop.show_at(ui, stop_rect)) {
            ctl.social_notice(SocialNoticeCommand::StopAutoInvite);
        }
    });
    ctx.request_repaint_after(std::time::Duration::from_secs(15));
    size.y
}

/// Inline running-activity card drawn on the Group page while the 15-minute auto-invite session is active.
pub fn auto_invite_banner(ui: &mut egui::Ui, ctl: &Ctl, status: &AutoInviteStatus) {
    let now_ms = crate::controller::unix_ms();
    if !status.active(now_ms) {
        return;
    }
    let pass = ui.ctx().cumulative_pass_nr();
    ui.ctx().data_mut(|d| d.insert_temp(banner_drawn_id(), pass));
    let mins = status.minutes_left(now_ms);
    let title = orbiters_i18n::tr!("Auto-inviting {group} members", group = status.group_name.as_str());
    let detail = if status.sent_count > 0 {
        orbiters_i18n::tr!("{mins} min left · {sent} invited", mins = mins, sent = status.sent_count)
    } else {
        orbiters_i18n::tr!("{mins} min left · Answering invite requests from members", mins = mins)
    };
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, 92.0), Sense::hover());
    let p = ui.painter().clone();
    widgets::card(&p, rect, theme::CARD_RADIUS);

    let x = rect.left() + 22.0;
    let stop = widgets::Button::new(tr(STOP_AUTO_INVITE))
        .icon(icons::X)
        .variant(widgets::Variant::Danger)
        .size(widgets::Size::Md)
        .id_salt("auto-invite-stop");
    let stop_w = stop.desired_width(ui);
    let stop_r = Rect::from_min_size(pos2(rect.right() - 22.0 - stop_w, rect.top() + 18.0), vec2(stop_w, 40.0));
    let text_x = x + 18.0;
    let text_room = (stop_r.left() - text_x - 16.0).max(80.0);

    widgets::status_dot(&p, pos2(x + 5.0, rect.top() + 28.0), widgets::Tone::Ok, true);
    widgets::text_truncated(&p, pos2(text_x, rect.top() + 28.0), Align2::LEFT_CENTER, &Txt::new(&title, 15.5).weight(weight::SEMIBOLD).color(theme::fg()), text_room);
    widgets::text_truncated(&p, pos2(text_x, rect.top() + 50.0), Align2::LEFT_CENTER, &Txt::new(&detail, 12.5).color(theme::fg_2()), text_room);

    let remaining = (status.until_ms.saturating_sub(now_ms) as f32 / crate::controller::social_notice::AUTO_INVITE_MS as f32).clamp(0.0, 1.0);
    let track = Rect::from_min_size(pos2(x, rect.bottom() - 18.0), vec2((rect.width() - 44.0).max(80.0), 5.0));
    p.rect_filled(track, theme::radius(2.5), theme::white(0.07));
    p.rect_filled(Rect::from_min_size(track.min, vec2((track.width() * remaining).max(5.0), 5.0)), theme::radius(2.5), theme::OK);

    if widgets::activated(&stop.show_at(ui, stop_r)) {
        ctl.social_notice(SocialNoticeCommand::StopAutoInvite);
    }
    ui.ctx().request_repaint_after(std::time::Duration::from_secs(15));
}

// --- Desktop overlay integration (`desk_notice::Shown`) ---

#[cfg(windows)]
impl crate::overlay::orbit::desk_notice::Shown for GroupPhotoCard {
    type Part = Part;
    fn id(&self) -> u64 {
        self.id
    }
    fn up(&self, now_ms: u64) -> bool {
        GroupPhotoCard::up(self, now_ms)
    }
    fn size(&self) -> Vec2 {
        GROUP_CARD
    }
    fn part_at(&self, p: Pos2) -> Option<Part> {
        group_part_at(self, p)
    }
    fn look(&self, _now_ms: u64) -> u64 {
        group_look(self)
    }
    fn paint(&self, p: &Painter, zoom: f32, hover: Option<Part>, _now_ms: u64) {
        let pic = art_texture(p.ctx(), &self.group_icon);
        paint_group_photo(p, Pos2::ZERO, zoom, GROUND, self, pic, hover);
    }
    fn press(&self, backend: &Ctl, part: Part) {
        match part {
            Part::Primary => backend.social_notice(SocialNoticeCommand::GroupPhotoInviteMe { id: self.id }),
            Part::Close => backend.social_notice(SocialNoticeCommand::DismissGroupPhoto { id: self.id }),
        }
    }
    fn held(&self, backend: &Ctl) {
        backend.social_notice(SocialNoticeCommand::HeldGroupPhoto { id: self.id });
    }
    fn pointed(&self, backend: &Ctl) {
        backend.social_notice(SocialNoticeCommand::PointedGroupPhoto { id: self.id });
    }
    fn goes_on_press(&self, part: Part) -> bool {
        part == Part::Close
    }
    fn opacity(&self, now_ms: u64) -> f32 {
        opacity_of(self.until_ms, self.for_ms, now_ms)
    }
    fn keyed(&self) -> Vec<(Part, Rect)> {
        group_keyed(self)
    }
}

#[cfg(windows)]
impl crate::overlay::orbit::desk_notice::Shown for WantToPlayCard {
    type Part = Part;
    fn id(&self) -> u64 {
        self.id
    }
    fn up(&self, now_ms: u64) -> bool {
        WantToPlayCard::up(self, now_ms)
    }
    fn size(&self) -> Vec2 {
        PLAY_CARD
    }
    fn part_at(&self, p: Pos2) -> Option<Part> {
        play_part_at(self, p)
    }
    fn look(&self, _now_ms: u64) -> u64 {
        play_look(self)
    }
    fn paint(&self, p: &Painter, zoom: f32, hover: Option<Part>, _now_ms: u64) {
        let pic = art_texture(p.ctx(), &self.from_icon);
        paint_want_to_play(p, Pos2::ZERO, zoom, GROUND, self, pic, hover);
    }
    fn press(&self, backend: &Ctl, part: Part) {
        match part {
            Part::Primary => {
                if self.can_invite {
                    backend.social_notice(SocialNoticeCommand::WantToPlayAct { id: self.id });
                } else {
                    backend.show_page(&format!("social-user:{}", self.from_id)); // i18n: not shown (route id)
                    backend.social_notice(SocialNoticeCommand::DismissWantToPlay { id: self.id });
                }
            }
            Part::Close => backend.social_notice(SocialNoticeCommand::DismissWantToPlay { id: self.id }),
        }
    }
    fn held(&self, backend: &Ctl) {
        backend.social_notice(SocialNoticeCommand::HeldWantToPlay { id: self.id });
    }
    fn pointed(&self, backend: &Ctl) {
        backend.social_notice(SocialNoticeCommand::PointedWantToPlay { id: self.id });
    }
    fn goes_on_press(&self, part: Part) -> bool {
        part == Part::Close || !self.can_invite
    }
    fn opacity(&self, now_ms: u64) -> f32 {
        opacity_of(self.until_ms, self.for_ms, now_ms)
    }
    fn keyed(&self) -> Vec<(Part, Rect)> {
        play_keyed(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_group() -> GroupPhotoCard {
        GroupPhotoCard {
            id: 1,
            notification_id: "not_gp_1".into(),
            group_id: "grp_00000000-0000-4000-8000-0000000000aa".into(),
            group_name: "Orbiters Crew".into(),
            group_icon: String::new(),
            title: "Saturday Group Picture".into(),
            message: "Gather at the central plaza fountain in 5 minutes!".into(),
            author_id: "usr_00000000-0000-4000-8000-000000000002".into(),
            author_name: "Nova".into(),
            until_ms: 100_000,
            for_ms: 45_000,
            action: InviteAction::Idle,
        }
    }

    fn sample_play(can_invite: bool) -> WantToPlayCard {
        WantToPlayCard {
            id: 2,
            from_id: "usr_00000000-0000-4000-8000-000000000003".into(),
            from_name: "Kite".into(),
            from_icon: String::new(),
            subtitle: "In Starlight Rooftop".into(),
            can_invite,
            action: WantToPlayAction::Idle,
            until_ms: 100_000,
            for_ms: 15_000,
        }
    }

    #[test]
    fn both_cards_hit_test_cleanly_and_fit_vr_comfort_zone() {
        let g = sample_group();
        assert_eq!(group_part_at(&g, group_primary_rect(&g).center()), Some(Part::Primary));
        assert_eq!(group_part_at(&g, group_close_rect().center()), Some(Part::Close));
        assert_eq!(group_part_at_uv(&g, [0.98, 0.5]), Some(Part::Close));
        // Group photo card is substantially larger than world_notice.
        assert!(GROUP_CARD.x > crate::world_notice::CARD.x * 1.3);
        assert!(GROUP_CARD.y > crate::world_notice::CARD.y * 1.8);
        assert!((GROUP_VR_PX[0] as f32 - GROUP_CARD.x * GROUP_VR_S).abs() <= 1.0);
        assert!((GROUP_VR_PX[1] as f32 - GROUP_CARD.y * GROUP_VR_S).abs() <= 1.0);
        // Bottom-center in VR (`right == 0.0`) and far edge < 28 deg.
        assert_eq!(GROUP_VR_SPOT.2, 0.0);
        assert_eq!(PLAY_VR_SPOT.2, 0.0);
        let play_h = PLAY_VR_WIDTH_M * PLAY_CARD.y / PLAY_CARD.x;
        let far_y = ((PLAY_VR_SPOT.1 + play_h / 2.0) / PLAY_VR_SPOT.0).atan().to_degrees();
        assert!(far_y < 28.0, "play far_y={far_y}");

        let w = sample_play(true);
        assert_eq!(play_part_at(&w, play_primary_rect(&w).center()), Some(Part::Primary));
        assert_eq!(play_part_at(&w, play_close_rect().center()), Some(Part::Close));
        assert_eq!(play_part_at_uv(&w, [0.98, 0.5]), Some(Part::Close));
        let w_open = sample_play(false);
        assert_eq!(play_part_at(&w_open, play_primary_rect(&w_open).center()), Some(Part::Primary));
        assert!(play_primary_rect(&w_open).right() < play_close_rect().left());
    }

    #[test]
    fn both_cards_paint_in_every_language() {
        for language in orbiters_i18n::Language::TRANSLATED {
            orbiters_i18n::in_language(language, || {
                let mut cg = crate::overlay::Canvas::new(GROUP_VR_PX[0], GROUP_VR_PX[1]);
                let g = sample_group();
                for _ in 0..2 {
                    cg.paint(0.0, |p| paint_group_photo_vr(p, &g, Some(Part::Primary)));
                }
                assert!(cg.pixels().iter().any(|&b| b != 0), "{language:?}: group photo painted");

                let mut cp = crate::overlay::Canvas::new(PLAY_VR_PX[0], PLAY_VR_PX[1]);
                let w = sample_play(true);
                for _ in 0..2 {
                    cp.paint(0.0, |p| paint_want_to_play_vr(p, &w, Some(Part::Primary)));
                }
                assert!(cp.pixels().iter().any(|&b| b != 0), "{language:?}: want to play painted");
            });
        }
    }
}
