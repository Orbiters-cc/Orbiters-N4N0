//! The overlay's Avatar state sheet (`Page::States` on `Sheet::Menu`): saves and restores an avatar's current
//! appearance (clothes, body modifications, toggles, sliders) in one click, and shows which locomotion system was
//! recognised on the worn avatar.
//!
//! Drawn with the overlay's own `look::*` surfaces (matching every other sheet in both Modern and Retro looks) while
//! keeping `Menu::press` as the single source of truth for saving, applying, default marks and paging.

use super::*;
use orbiters_i18n::tr_n;
use orbiters_n4n0_core::menu::{Menu, Page, StateRow, Target, STATES_PER_PAGE};

/// Exact owner-requested empty-state guidance shown whenever the worn avatar has no saved state yet.
pub const EMPTY_DESCRIPTION: &str =
    mark("You can save the current state of your avatar (clothes, body modifications, etc.) and get back to it in one click");

/// The add-on's name as people know it, without its version (`locomotion-systems.json` ids and names).
fn addon_name(id_or_name: &str) -> &str {
    let s = id_or_name.to_ascii_lowercase();
    if s.starts_with("gogoloco") || s.starts_with("gogo loco") {
        "GoGo Loco" // i18n: not shown (a product's name)
    } else if s.starts_with("locofix") || s.starts_with("wetcat") {
        "WetCat's Locomotion" // i18n: not shown (a product's name)
    } else if s.starts_with("nirvash") {
        "Nirvash's Lay/Sitting" // i18n: not shown (a product's name)
    } else {
        id_or_name
    }
}

/// The line under "Keep sitting / laying state across avatar switch", the same on the overlay's sheet, the window's
/// Avatar state page and Settings: whether the worn avatar can keep its pose, in words for someone who does not know
/// the add-ons, and `true` when it can.
pub(crate) fn locomotion_line(locomotion: Option<&crate::state::LocomotionView>, avatar_known: bool) -> (String, bool) {
    match locomotion {
        Some(loco) => {
            let mut names = vec![addon_name(&loco.system_id).to_string()];
            for other in &loco.secondary_systems {
                let other = addon_name(other).to_string();
                if !names.contains(&other) {
                    names.push(other);
                }
            }
            (orbiters_i18n::tr!("This avatar can keep its pose ({addons})", addons = names.join(", ")), true)
        }
        None if avatar_known => (tr("This avatar has no sitting or lying add-on N4N0 knows").to_string(), false),
        None => (tr("VRChat's avatar is not known yet").to_string(), false),
    }
}

/// Sentinel hover/press indices for the Avatar state sheet, disjoint from `history_sheet` (`usize::MAX..=usize::MAX-3`)
/// and from `menu::layout` element indices (`0..128`).
const SAVE_HIT: usize = usize::MAX - 64;
const PREV_HIT: usize = usize::MAX - 63;
const NEXT_HIT: usize = usize::MAX - 62;
const ROW_HIT_BASE: usize = usize::MAX - 60;
const APPLY_HIT_BASE: usize = usize::MAX - 54;
const DEFAULT_HIT_BASE: usize = usize::MAX - 48;
/// Sentinel hit index for the "Keep sitting / laying state across avatar switch" toggle card.
pub const KEEP_POSE_HIT: usize = usize::MAX - 40;

/// Top bar pagination controls (matching `flows::the_saved_looks_page_opens_and_answers_every_row_in_both_looks`).
const PREV_RECT: Rect = Rect { min: Pos2 { x: 808.0, y: 24.0 }, max: Pos2 { x: 864.0, y: 80.0 } };
const NEXT_RECT: Rect = Rect { min: Pos2 { x: 936.0, y: 24.0 }, max: Pos2 { x: 992.0, y: 80.0 } };

/// Primary save button inside the empty-state card.
const EMPTY_SAVE_RECT: Rect = Rect { min: Pos2 { x: 342.0, y: 358.0 }, max: Pos2 { x: 682.0, y: 414.0 } };

/// Bottom locomotion strip (`y = 486..566`, leaving 10px margin below the 5th row and above the sheet edge).
pub const FOOTER_RECT: Rect = Rect { min: Pos2 { x: 32.0, y: 486.0 }, max: Pos2 { x: 992.0, y: 566.0 } };

/// Whether `menu` is currently showing the Avatar state sheet.
pub fn on_states(menu: &Menu) -> bool {
    menu.page == Page::States
}

fn total_pages(menu: &Menu) -> usize {
    menu.states.len().div_ceil(STATES_PER_PAGE).max(1)
}

fn header_save_rect(menu: &Menu) -> Rect {
    if total_pages(menu) > 1 {
        r(516.0, 24.0, 276.0, 56.0)
    } else {
        r(716.0, 24.0, 276.0, 56.0)
    }
}

fn row_rect(i: usize) -> Rect {
    r(32.0, 92.0 + i as f32 * 78.0, 960.0, 72.0)
}

fn apply_rect(i: usize) -> Rect {
    let row = row_rect(i);
    r(820.0, row.top() + 12.0, 156.0, 48.0)
}

fn default_rect(i: usize) -> Rect {
    let row = row_rect(i);
    r(656.0, row.top() + 12.0, 148.0, 48.0)
}

fn can_prev(menu: &Menu) -> bool {
    total_pages(menu) > 1 && menu.state_page > 0
}

fn can_next(menu: &Menu) -> bool {
    total_pages(menu) > 1 && (menu.state_page + 1) * STATES_PER_PAGE < menu.states.len()
}

/// What is at `p` on the Avatar state sheet (`1024 x 576` logical coordinates).
pub fn menu_hit(menu: &Menu, p: Pos2) -> Option<usize> {
    if !on_states(menu) {
        return None;
    }
    if FOOTER_RECT.contains(p) {
        return Some(KEEP_POSE_HIT);
    }
    if menu.states.is_empty() {
        if menu.states_ready && EMPTY_SAVE_RECT.contains(p) {
            return Some(SAVE_HIT);
        }
        return None;
    }
    if menu.states_ready && header_save_rect(menu).contains(p) {
        return Some(SAVE_HIT);
    }
    if can_prev(menu) && PREV_RECT.contains(p) {
        return Some(PREV_HIT);
    }
    if can_next(menu) && NEXT_RECT.contains(p) {
        return Some(NEXT_HIT);
    }
    for (i, state) in menu.page_states().iter().enumerate() {
        if state.default && default_rect(i).contains(p) {
            return Some(DEFAULT_HIT_BASE + i);
        }
        if apply_rect(i).contains(p) {
            return Some(APPLY_HIT_BASE + i);
        }
        if row_rect(i).contains(p) {
            return Some(ROW_HIT_BASE + i);
        }
    }
    None
}

/// Maps a sentinel hit index from [`menu_hit`] to the `Menu` target to press.
pub fn hit_target(menu: &Menu, hit: usize) -> Option<Target> {
    if !on_states(menu) {
        return None;
    }
    match hit {
        SAVE_HIT if menu.states_ready => Some(Target::StateSave),
        PREV_HIT if can_prev(menu) => Some(Target::Previous),
        NEXT_HIT if can_next(menu) => Some(Target::Next),
        h if (ROW_HIT_BASE..ROW_HIT_BASE + STATES_PER_PAGE).contains(&h) => {
            let i = h - ROW_HIT_BASE;
            (i < menu.page_states().len()).then_some(Target::StateApply(i as u8))
        }
        h if (APPLY_HIT_BASE..APPLY_HIT_BASE + STATES_PER_PAGE).contains(&h) => {
            let i = h - APPLY_HIT_BASE;
            (i < menu.page_states().len()).then_some(Target::StateApply(i as u8))
        }
        h if (DEFAULT_HIT_BASE..DEFAULT_HIT_BASE + STATES_PER_PAGE).contains(&h) => {
            let i = h - DEFAULT_HIT_BASE;
            menu.page_states().get(i).is_some_and(|s| s.default).then_some(Target::StateMark(i as u8))
        }
        _ => None,
    }
}

fn plain_state_meta(state: &StateRow) -> &'static str {
    if state.id.is_empty() {
        return tr("Saving…");
    }
    match (state.pose, state.size) {
        (true, true) => tr("Outfits, toggles, pose and size"),
        (true, false) => tr("Outfits, toggles and pose"),
        (false, true) => tr("Outfits, toggles and size"),
        (false, false) => tr("Outfits and toggles"),
    }
}

/// Paints the Avatar state sheet (`1024 x 576`).
pub fn draw(
    p: &Painter,
    menu: &Menu,
    locomotion: Option<&(String, bool)>,
    keep_pose: bool,
    hover: Option<usize>,
    pressed: Option<usize>,
) {
    let page = Rect::from_min_size(pos2(0.0, 0.0), vec2(1024.0, 576.0));
    if !page_ground(p) {
        p.rect_filled(page, 0.0, look::opaque());
    }

    draw_header(p, menu, hover, pressed);

    if menu.states.is_empty() {
        draw_empty(p, menu, hover, pressed);
    } else {
        draw_rows(p, menu, hover, pressed);
    }

    draw_keep_pose_bar(
        p,
        menu,
        locomotion,
        keep_pose,
        hover == Some(KEEP_POSE_HIT),
        pressed == Some(KEEP_POSE_HIT),
    );
}

fn draw_header(p: &Painter, menu: &Menu, hover: Option<usize>, pressed: Option<usize>) {
    let pages = total_pages(menu);
    let right_limit = if menu.states.is_empty() {
        992.0
    } else if pages > 1 {
        header_save_rect(menu).left() - 16.0
    } else if menu.states_ready {
        header_save_rect(menu).left() - 16.0
    } else {
        992.0
    };
    let room = (right_limit - 32.0).max(160.0);

    let sub: Option<(String, Color32)> = if let Some(notice) = &menu.notice {
        Some((notice.clone(), look::accent()))
    } else if !menu.states_ready {
        let note = if menu.states_note.trim().is_empty() {
            tr("VRChat's avatar is not known yet").to_string()
        } else {
            menu.states_note.clone()
        };
        Some((note, look::muted()))
    } else if !menu.states.is_empty() {
        Some((
            tr_n("{count} saved state", "{count} saved states", menu.states.len() as u64),
            look::muted(),
        ))
    } else {
        None
    };

    if let Some((sub_text, sub_color)) = sub {
        let title_font = look::font(22.0, weight::BOLD);
        p.text(pos2(32.0, 38.0), Align2::LEFT_CENTER, fit(p, tr("Saved states"), &title_font, room), title_font, look::label());
        let sub_font = look::font(15.0, weight::MEDIUM);
        p.text(pos2(32.0, 64.0), Align2::LEFT_CENTER, fit(p, &sub_text, &sub_font, room), sub_font, sub_color);
    } else {
        let title_font = look::font(24.0, weight::BOLD);
        p.text(pos2(32.0, 52.0), Align2::LEFT_CENTER, fit(p, tr("Saved states"), &title_font, room), title_font, look::label());
    }

    if !menu.states.is_empty() {
        if menu.states_ready {
            draw_accent_button(
                p,
                header_save_rect(menu),
                icons::PLUS,
                tr("Save current state"),
                hover == Some(SAVE_HIT),
                pressed == Some(SAVE_HIT),
                true,
            );
        }
        if pages > 1 {
            draw_round_nav(p, PREV_RECT, icons::CARET_LEFT, can_prev(menu), hover == Some(PREV_HIT), pressed == Some(PREV_HIT));
            let label = format!("{}/{}", menu.state_page + 1, pages);
            text(p, pos2(900.0, 52.0), Align2::CENTER_CENTER, &label, 16.0, weight::SEMIBOLD, look::muted());
            draw_round_nav(p, NEXT_RECT, icons::CARET_RIGHT, can_next(menu), hover == Some(NEXT_HIT), pressed == Some(NEXT_HIT));
        }
    }
}

fn draw_empty(p: &Painter, menu: &Menu, hover: Option<usize>, pressed: Option<usize>) {
    let card = r(32.0, 92.0, 960.0, 384.0);
    let radius = look::radius(look::CARD_RADIUS);
    p.tile_filled(card, radius, look::tile());
    p.tile_stroke(card.shrink(0.5), radius, Stroke::new(1.0, Color32::from_white_alpha(20)), egui::StrokeKind::Inside);

    let cx = card.center().x;
    let badge = Rect::from_center_size(pos2(cx, 174.0), vec2(60.0, 60.0));
    p.tile_filled(badge, look::radius(16.0), theme::alpha(look::accent(), 0.14));
    widgets::icon(p, badge.center(), icons::BOOKMARKS_SIMPLE, 30.0, look::accent());

    let heading = if menu.states_ready {
        tr("No saved state for this avatar yet")
    } else {
        tr("VRChat's avatar is not known yet")
    };
    text(p, pos2(cx, 232.0), Align2::CENTER_CENTER, heading, 22.0, weight::BOLD, look::label());

    let mut job = egui::text::LayoutJob::simple(
        tr(EMPTY_DESCRIPTION).to_string(),
        look::font(16.5, weight::MEDIUM),
        look::muted(),
        680.0,
    );
    job.halign = egui::Align::Center;
    let galley = p.layout_job(job);
    p.galley(pos2(cx, 260.0), galley, look::muted());

    if menu.states_ready {
        draw_accent_button(
            p,
            EMPTY_SAVE_RECT,
            icons::FLOPPY_DISK,
            tr("Save current state"),
            hover == Some(SAVE_HIT),
            pressed == Some(SAVE_HIT),
            true,
        );
    } else {
        let hint = if !menu.states_note.trim().is_empty() && menu.states_note != tr("VRChat's avatar is not known yet") {
            menu.states_note.as_str()
        } else {
            tr("Start VRChat with OSC on to save states for the avatar you wear.")
        };
        let font = look::font(15.0, weight::MEDIUM);
        p.text(pos2(cx, 386.0), Align2::CENTER_CENTER, fit(p, hint, &font, 860.0), font, look::muted());
    }
}

fn draw_rows(p: &Painter, menu: &Menu, hover: Option<usize>, pressed: Option<usize>) {
    for (i, state) in menu.page_states().iter().enumerate() {
        let rect = row_rect(i);
        let a_rect = apply_rect(i);
        let d_rect = default_rect(i);
        let row_hit = ROW_HIT_BASE + i;
        let apply_hit = APPLY_HIT_BASE + i;
        let default_hit = DEFAULT_HIT_BASE + i;

        let row_hovered = hover == Some(row_hit) || hover == Some(apply_hit) || hover == Some(default_hit);
        let row_pressed = pressed == Some(row_hit);
        let radius = look::radius(look::ROW_RADIUS);
        let fill = if row_pressed {
            look::tile_down()
        } else if row_hovered {
            look::tile_hover()
        } else {
            look::tile()
        };
        p.tile_filled(rect, radius, fill);
        p.tile_stroke(
            rect.shrink(0.5),
            radius,
            Stroke::new(if row_hovered { 1.5 } else { 1.0 }, if row_hovered { look::accent() } else { Color32::from_white_alpha(20) }),
            egui::StrokeKind::Inside,
        );

        // Leading icon chip: star in accent when Default, bookmark otherwise.
        let chip = Rect::from_min_size(pos2(rect.left() + 16.0, rect.center().y - 20.0), vec2(40.0, 40.0));
        if state.default {
            p.tile_filled(chip, look::radius(12.0), look::accent_soft());
            widgets::icon(p, chip.center(), icons::STAR, 20.0, look::accent());
        } else {
            p.tile_filled(chip, look::radius(12.0), Color32::from_white_alpha(12));
            widgets::icon(p, chip.center(), icons::BOOKMARKS_SIMPLE, 20.0, look::muted());
        }

        let text_left = chip.right() + 16.0;
        let text_right = if state.default { d_rect.left() - 16.0 } else { a_rect.left() - 16.0 };
        let room = (text_right - text_left).max(120.0);
        let name_font = look::font(19.0, weight::BOLD);
        p.text(pos2(text_left, rect.top() + 24.0), Align2::LEFT_CENTER, fit(p, &state.name, &name_font, room), name_font, look::label());
        let meta_font = look::font(14.5, weight::MEDIUM);
        p.text(pos2(text_left, rect.top() + 50.0), Align2::LEFT_CENTER, fit(p, plain_state_meta(state), &meta_font, room), meta_font, look::muted());

        if state.default {
            let d_hovered = hover == Some(default_hit);
            let d_pressed = pressed == Some(default_hit);
            let d_fill = if d_pressed {
                theme::mix(look::accent_soft(), look::accent(), 0.25)
            } else if d_hovered {
                theme::mix(look::accent_soft(), Color32::WHITE, 0.08)
            } else {
                look::accent_soft()
            };
            let d_radius = look::radius(d_rect.height() / 2.0);
            p.tile_filled(d_rect, d_radius, d_fill);
            p.tile_stroke(d_rect.shrink(0.75), d_radius, Stroke::new(1.5, theme::alpha(look::accent(), 0.55)), egui::StrokeKind::Inside);
            let (words, font) = fitted(p, tr("Default"), 15.5, weight::SEMIBOLD, d_rect.width() - 48.0, 12.5);
            let tw = p.layout_no_wrap(words.clone(), font.clone(), look::accent()).size().x;
            let start = d_rect.center().x - (tw + 22.0) / 2.0;
            widgets::icon(p, pos2(start + 8.0, d_rect.center().y), icons::STAR, 16.0, look::accent());
            p.text(pos2(start + 22.0, d_rect.center().y), Align2::LEFT_CENTER, words, font, look::accent());
        }

        let enabled = !state.id.is_empty();
        draw_accent_button(
            p,
            a_rect,
            icons::ARROW_COUNTER_CLOCKWISE,
            tr("Apply"),
            hover == Some(apply_hit),
            pressed == Some(apply_hit),
            enabled,
        );
    }
}

fn draw_keep_pose_bar(
    p: &Painter,
    menu: &Menu,
    locomotion: Option<&(String, bool)>,
    keep_pose: bool,
    hovered: bool,
    pressed: bool,
) {
    let rect = FOOTER_RECT;
    let radius = look::radius(look::ROW_RADIUS);
    let fill = if pressed {
        look::tile_down()
    } else if hovered {
        look::tile_hover()
    } else {
        look::tile()
    };
    p.tile_filled(rect, radius, fill);
    p.tile_stroke(
        rect.shrink(0.5),
        radius,
        Stroke::new(if hovered { 1.5 } else { 1.0 }, if hovered { look::accent() } else { Color32::from_white_alpha(20) }),
        egui::StrokeKind::Inside,
    );

    // Pill toggle switch at the right edge of the card.
    let switch = Rect::from_min_size(pos2(rect.right() - 22.0 - 54.0, rect.center().y - 15.0), vec2(54.0, 30.0));
    let track_fill = if keep_pose {
        look::solid(look::accent(), look::tone(hovered, pressed))
    } else if pressed {
        look::tile_down()
    } else if hovered {
        Color32::from_white_alpha(72)
    } else {
        Color32::from_white_alpha(46)
    };
    p.rect_filled(switch, switch.height() / 2.0, track_fill);
    let knob_x = if keep_pose { switch.right() - 15.0 } else { switch.left() + 15.0 };
    p.circle_filled(pos2(knob_x, switch.center().y), 11.0, Color32::WHITE);

    let text_room = (switch.left() - 20.0 - (rect.left() + 22.0)).max(200.0);
    let label_font = look::font(17.5, weight::SEMIBOLD);
    p.text(
        pos2(rect.left() + 22.0, rect.top() + 26.0),
        Align2::LEFT_CENTER,
        fit(p, tr("Keep sitting / laying state across avatar switch"), &label_font, text_room),
        label_font,
        look::label(),
    );

    let (line, found) = match locomotion {
        Some((s, found)) => (s.as_str(), *found),
        None if menu.states_ready => (tr("This avatar has no sitting or lying add-on N4N0 knows"), false),
        None => (tr("VRChat's avatar is not known yet"), false),
    };
    let dot_color = if found { look::accent() } else { look::muted() };
    p.circle_filled(pos2(rect.left() + 27.0, rect.top() + 54.0), 4.5, dot_color);
    let sub_font = look::font(14.5, weight::MEDIUM);
    let color = if found { look::label() } else { look::muted() };
    p.text(
        pos2(rect.left() + 42.0, rect.top() + 54.0),
        Align2::LEFT_CENTER,
        fit(p, line, &sub_font, text_room - 20.0),
        sub_font,
        color,
    );
}

fn draw_accent_button(p: &Painter, rect: Rect, icon: &str, label: &str, hovered: bool, pressed: bool, enabled: bool) {
    let radius = look::radius(rect.height() / 2.0);
    let (fill, ink) = if enabled {
        let tone = look::tone(hovered, pressed);
        (look::solid(look::accent(), tone), look::on(look::accent()))
    } else {
        (look::tile_hover(), look::muted())
    };
    p.tile_filled(rect, radius, fill);
    let (words, font) = fitted(p, label, 16.5, weight::BOLD, rect.width() - 56.0, 12.5);
    let tw = p.layout_no_wrap(words.clone(), font.clone(), ink).size().x;
    let icon_gap = 24.0;
    let start = rect.center().x - (tw + icon_gap) / 2.0;
    widgets::icon(p, pos2(start + 9.0, rect.center().y), icon, 19.0, ink);
    p.text(pos2(start + icon_gap, rect.center().y), Align2::LEFT_CENTER, words, font, ink);
}

fn draw_round_nav(p: &Painter, rect: Rect, icon: &str, enabled: bool, hovered: bool, pressed: bool) {
    let fill = if !enabled {
        Color32::from_white_alpha(8)
    } else if pressed {
        look::tile_down()
    } else if hovered {
        look::tile_hover()
    } else {
        look::tile()
    };
    p.circle_filled(rect.center(), rect.width() / 2.0, fill);
    p.circle_stroke(
        rect.center(),
        rect.width() / 2.0 - 0.75,
        Stroke::new(1.0, Color32::from_white_alpha(if !enabled { 12 } else if hovered { 110 } else { 40 })),
    );
    widgets::icon(p, rect.center(), icon, 22.0, if enabled { look::label() } else { look::muted() });
}
