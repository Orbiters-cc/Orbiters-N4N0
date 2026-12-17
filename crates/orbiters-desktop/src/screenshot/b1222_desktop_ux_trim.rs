//! Batch 1222 desktop-ux-trim screenshot scenes (appended at the end of `scenarios`):
//! - `b1222-desktop-notify`: Bottom-right desktop notification card stack (Message, Boop, Group photo)
//!   rendered over a dark desktop corner above the taskbar;
//! - `b1222-video-trim`: Video viewer with the Trim panel open (no crop) showing the updated fast lossless copy.

use super::{Page, Scenario};
use crate::controller::notify_sounds::Cue;
use crate::desktop_notify::{self, DesktopNotice, NotifyKind, Part, Stack, CARD_W, FADE_IN_MS, MARGIN};
use egui::{pos2, Color32, Rect, Ui};
use orbiters_i18n::tr;

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let base = scenarios[0].snapshot.clone();
    for (name, page, frames) in [
        ("b1222-desktop-notify", Page::Home, 40),
        ("b1222-video-trim", Page::Sessions, 110),
    ] {
        scenarios.push(Scenario {
            name,
            page,
            snapshot: base.clone(),
            frames,
            splash: false,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        });
    }
}

pub(super) fn stage_gallery(ctx: &egui::Context, gallery: &mut crate::pages::gallery::State, name: &str, f: u32) {
    if name == "b1222-video-trim" && f == 70 {
        gallery.stage_video_viewer(ctx, true, orbiters_core::video::FramingGuide::None);
    }
}

/// Paints the bottom-right desktop notification card stack in the exact screen-corner layout above the taskbar.
pub(super) fn paint_overlay(ui: &mut Ui, name: &str) {
    if name != "b1222-desktop-notify" {
        return;
    }
    let screen = ui.ctx().content_rect();
    let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("b1222-desktop-notify-layer"));
    let p = ui.ctx().layer_painter(layer);

    // Subtle dark desktop wallpaper + taskbar strip at the bottom so the bottom-right placement is unmistakable.
    p.rect_filled(screen, 0.0, Color32::from_rgb(12, 14, 19));
    let taskbar_h = 44.0;
    let taskbar = Rect::from_min_max(pos2(screen.left(), screen.bottom() - taskbar_h), screen.max);
    p.rect_filled(taskbar, 0.0, Color32::from_rgb(20, 23, 30));
    p.line_segment(
        [taskbar.left_top(), taskbar.right_top()],
        egui::Stroke::new(1.0, Color32::from_white_alpha(18)),
    );

    let mut stack = Stack::default();
    stack.push(DesktopNotice::new(
        Cue::GroupPhoto,
        NotifyKind::GroupPhoto,
        "Orbiters Crew",
        tr(desktop_notify::STR_GROUP_PHOTO_ANNOUNCEMENT),
        desktop_notify::group_route("grp_demo"),
    ));
    stack.push(DesktopNotice::new(
        Cue::Boop,
        NotifyKind::Boop,
        "Nova",
        tr(desktop_notify::STR_BOOPED_YOU),
        desktop_notify::social_user_route("usr_nova"),
    ));
    stack.push(DesktopNotice::new(
        Cue::Message,
        NotifyKind::Message,
        "Kite",
        tr!("Invited you to {world}", world = "Starlight Rooftop"),
        desktop_notify::social_user_route("usr_kite"),
    ));
    stack.tick(FADE_IN_MS + 1_200, Some(stack.cards()[2].notice.id));

    let size = stack.canvas_size();
    let origin = pos2(
        screen.right() - MARGIN as f32 - CARD_W,
        taskbar.top() - MARGIN as f32 - size.y,
    );
    let hover_id = stack.cards()[2].notice.id;
    for (i, slot) in stack.cards().iter().enumerate() {
        let r = stack.card_rect(i);
        let h = (slot.notice.id == hover_id).then_some(Part::Body);
        desktop_notify::paint_card(&p, origin + r.min.to_vec2(), 1.0, slot, h);
    }
}
