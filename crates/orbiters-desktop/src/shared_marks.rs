//! What the window's pages and the overlay's panels draw the same way, below both (`layers`: overlay and pages stand side by
//! side and use neither): a VRChat status's colour and name, an instance's kind, N4N0's little face. Moved here unchanged
//! from Home's launcher and the chat bar, which re-export them.

use egui::{vec2, Color32, Painter, Pos2, Rect};
use orbiters_core::launcher::{InstanceAccess, Rank, Status};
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

/// A trust rank's colour on the name, softened to sit with the rest.
pub fn rank_color(rank: Rank) -> Color32 {
    let c = match rank {
        Rank::Visitor => theme::fg_2(),
        Rank::NewUser => Color32::from_rgb(0x5a, 0x9b, 0xff),
        Rank::User => Color32::from_rgb(0x4c, 0xd9, 0x7b),
        Rank::KnownUser => Color32::from_rgb(0xff, 0x96, 0x5c),
        Rank::TrustedUser => Color32::from_rgb(0xb3, 0x86, 0xff),
    };
    theme::mix(theme::fg(), c, 0.8)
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

/// N4N0's little face: a green disc with two eyes, that look a little towards the mouse ([`glance`]).
pub fn n4n0_face(p: &Painter, center: Pos2, radius: f32) {
    p.circle_filled(center, radius, theme::accent());
    let k = radius / 11.0;
    let look = glance(p.ctx(), center) * k;
    for dx in [-3.6f32, 3.6] {
        p.rect_filled(Rect::from_center_size(center + vec2(dx * k, -0.5 * k) + look, vec2(2.4 * k, 5.0 * k)), theme::radius(1.2 * k), theme::on_accent());
    }
}

/// How far the eyes go, on a face of radius 11.
const GLANCE: egui::Vec2 = vec2(2.2, 1.9);

/// Where the eyes of a face at `center` are from its middle, on a face of radius 11. All faces follow one spring on the mouse, so that they
/// turn and come back smoothly, and nothing is drawn once it rests; no mouse over the window, or motion reduced: straight ahead.
pub fn glance(ctx: &egui::Context, center: Pos2) -> egui::Vec2 {
    use orbiters_ui::anim::{self, Spring};
    let id = egui::Id::unique("n4n0-glance");
    let mouse = ctx.input(|i| i.pointer.latest_pos()).filter(|_| anim::is_live(ctx));
    // Away, it keeps the place it left from: only how much of it is looked at goes.
    let at = ctx.data_mut(|d| {
        let last = d.get_temp_mut_or_insert_with(id.with("at"), || mouse.unwrap_or(center));
        *last = mouse.unwrap_or(*last);
        *last
    });
    let all = if mouse.is_some() { 100.0 } else { 0.0 };
    let [x, y, share] = anim::spring_eps(ctx, id, [at.x, at.y, 0.0], [at.x, at.y, all], Spring::SOFT, 0.3);
    towards(center, egui::pos2(x, y)) * (share / 100.0).clamp(0.0, 1.0)
}

/// The eyes' whole way to `at`: a little for what is near, no more than [`GLANCE`] for what is far.
fn towards(center: Pos2, at: Pos2) -> egui::Vec2 {
    let way = at - center;
    let far = way.length();
    way / (far + 60.0) * GLANCE
}

#[cfg(test)]
mod glance_tests {
    use super::*;
    use egui::{pos2, Event, RawInput};

    #[test]
    fn eyes_turn_a_little_and_stay_on_the_face() {
        let c = pos2(100.0, 100.0);
        assert_eq!(towards(c, c), vec2(0.0, 0.0));
        let near = towards(c, pos2(110.0, 100.0));
        let far = towards(c, pos2(2_000.0, 100.0));
        assert!(0.0 < near.x && near.x < 0.5 && far.x > 2.0 && far.x <= GLANCE.x);
        assert!(towards(c, pos2(100.0, -900.0)).y < -1.5 && towards(c, pos2(-900.0, 100.0)).x < -1.8);
        // The outer corner of an eye, at its furthest, is still inside the disc.
        assert!(vec2(3.6 + 1.2 + GLANCE.x, 0.5 + 2.5).length() < 11.0 && vec2(3.6 + 1.2, 0.5 + 2.5 + GLANCE.y).length() < 11.0);
    }

    /// They follow smoothly, come back smoothly once the mouse left, and ask for no frame at rest. Motion reduced: they never move.
    #[test]
    fn eyes_follow_smoothly_and_rest_costs_nothing() {
        let c = pos2(20.0, 20.0);
        let ctx = egui::Context::default();
        let mut t = 0.0;
        // `for_s` seconds of frames; where the eyes were at each, and whether the last asked for another.
        let mut run = |events: Vec<Event>, for_s: f64, live: bool| {
            let mut seen = Vec::new();
            let mut again = false;
            let mut events = Some(events);
            for _ in 0..(for_s * 60.0) as usize {
                t += 1.0 / 60.0;
                let mut out = ctx.run_ui(RawInput { time: Some(t), events: events.take().unwrap_or_default(), ..Default::default() }, |ui| {
                    orbiters_ui::anim::set_live(ui.ctx(), live);
                    seen.push(glance(ui.ctx(), c));
                });
                out.textures_delta.clear();
                again = out.viewport_output.values().any(|v| v.repaint_delay.is_zero());
            }
            (seen, again)
        };
        let (seen, again) = run(vec![], 0.5, true);
        assert!(seen.iter().all(|s| s.length() == 0.0) && !again, "no mouse: straight ahead, at rest");
        let (seen, again) = run(vec![Event::PointerMoved(pos2(900.0, 20.0))], 2.0, true);
        assert!(seen[0].x < 0.4 && seen[20].x > seen[2].x && seen.last().unwrap().x > 1.9, "{seen:?}");
        assert!(!again, "the mouse is still: nothing more is drawn");
        let (seen, again) = run(vec![Event::PointerGone], 2.0, true);
        assert!(seen[0].x > 1.5 && seen.last().unwrap().length() == 0.0 && !again, "back, smoothly");
        let (seen, again) = run(vec![Event::PointerMoved(pos2(900.0, 20.0))], 0.5, false);
        assert!(seen.iter().all(|s| s.length() == 0.0) && !again, "motion reduced");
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
