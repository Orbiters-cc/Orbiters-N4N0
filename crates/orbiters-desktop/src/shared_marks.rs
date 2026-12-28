//! What the window's pages and the overlay's panels draw the same way, below both (`layers`: overlay and pages stand side by
//! side and use neither): a VRChat status's colour and name, an instance's kind, N4N0's little face. Moved here unchanged
//! from Home's launcher and the chat bar, which re-export them.

use egui::{vec2, Color32, Painter, Pos2, Rect};
use orbiters_core::launcher::{InstanceAccess, Status};
use orbiters_i18n::tr_ctx;
use orbiters_ui::theme;

/// Only the world the friend is actually showing. Never follow a stale location
/// on an offline record or infer a destination from status text.
pub fn friend_world(friend: &orbiters_core::launcher::Friend) -> Option<&orbiters_core::launcher::Place> {
    use orbiters_core::launcher::{Presence, Whereabouts};
    match (&friend.presence, &friend.whereabouts) {
        (Presence::InGame, Whereabouts::World(place)) if !place.world_id.trim().is_empty() && !place.world_name.trim().is_empty() => Some(place),
        _ => None,
    }
}

/// A status's colour (VRChat's meaning, Orbiters' shades). Online is green whatever the accent: a white one said nothing.
pub fn status_color(status: Status) -> Color32 {
    match status {
        Status::JoinMe => theme::BLUE,
        Status::Active => theme::OK,
        Status::AskMe => theme::WARN,
        Status::Busy => theme::DANGER,
        Status::Offline => theme::fg_4(),
    }
}

pub fn status_name(status: Status) -> &'static str {
    match status {
        Status::JoinMe => tr_ctx("vrchat status", "Join me"),
        Status::Active => tr_ctx("vrchat status", "Online"),
        Status::AskMe => tr_ctx("vrchat status", "Ask me"),
        Status::Busy => tr_ctx("vrchat status", "Busy"),
        Status::Offline => tr_ctx("vrchat status", "Offline"),
    }
}

/// An instance's kind, as VRChat names them.
pub fn access_name(access: InstanceAccess) -> &'static str {
    match access {
        InstanceAccess::Public => tr_ctx("instance", "Public"),
        InstanceAccess::FriendsPlus => tr_ctx("instance", "Friends+"),
        InstanceAccess::Friends => tr_ctx("instance", "Friends"),
        InstanceAccess::InvitePlus => tr_ctx("instance", "Invite+"),
        InstanceAccess::Invite => tr_ctx("instance", "Invite"),
        InstanceAccess::GroupPublic => tr_ctx("instance", "Group public"),
        InstanceAccess::GroupPlus => tr_ctx("instance", "Group+"),
        InstanceAccess::Group => tr_ctx("instance", "Group"),
        InstanceAccess::Unknown => "",
    }
}

/// N4N0's little face: a green disc with two eyes.
pub fn n4n0_face(p: &Painter, center: Pos2, radius: f32) {
    p.circle_filled(center, radius, theme::accent());
    let k = radius / 11.0;
    for dx in [-3.6f32, 3.6] {
        p.rect_filled(Rect::from_center_size(center + vec2(dx * k, -0.5 * k), vec2(2.4 * k, 5.0 * k)), theme::radius(1.2 * k), theme::on_accent());
    }
}

#[cfg(test)]
mod status_tests {
    use super::*;
    use orbiters_ui::look::{Look, Tint};

    /// Batch 1260: with a white accent the friends online had white dots.
    #[test]
    fn online_is_the_same_green_whatever_the_accent() {
        for accent in [Color32::WHITE, Color32::from_rgb(0xff, 0xab, 0x76), theme::base::ACCENT] {
            theme::in_look(&Look { tint: Tint::Zinc, accent }, || {
                assert_eq!(status_color(Status::Active), theme::OK);
                let all = [Status::JoinMe, Status::Active, Status::AskMe, Status::Busy].map(status_color);
                assert!((1..4).all(|i| !all[..i].contains(&all[i])), "each status has a colour of its own");
            });
        }
    }
}
