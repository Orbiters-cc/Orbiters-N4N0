//! A world's instances with friends in them, on that world's page (batch 1260): which one, who is there, and the ways into it that
//! their profiles have.

use super::ways::Ways;
use super::{access_icon, access_name, list, region_tag, visit, Cx, State};
use egui::{pos2, vec2, Align2, Sense, Ui};
use orbiters_core::launcher::{Friend, Place};
use orbiters_i18n::tr;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::{anim, widgets};

/// The instances of `world` with friends in them now, the one with the most first.
pub(in crate::pages) fn friends_in(state: &State, world: &str) -> Vec<(Place, Vec<Friend>)> {
    // (Of an account that is gone, or not back yet, where its people are is not known.)
    if state.stale() || state.held() {
        return Vec::new();
    }
    list::in_world(&state.data, world).into_iter().map(|(place, who)| (place.clone(), who.into_iter().cloned().collect())).collect()
}

/// One of them: its kind and how many people are in it (`count`, where it is known), the ways in, and the friends there.
/// Returns whether it was chosen in Home's Where.
pub(in crate::pages) fn instance(ui: &mut Ui, cx: &mut Cx, state: &mut State, place: &Place, friends: &[Friend], count: Option<u32>) -> bool {
    let ctx = ui.ctx().clone();
    let clock = anim::time(&ctx);
    let back = ui.painter().add(egui::Shape::Noop);
    let mut chosen = false;
    let mut open = None;
    let width = ui.available_width();
    let frame = egui::Frame::NONE.inner_margin(egui::Margin::symmetric(12, 10)).show(ui, |ui| {
        ui.set_width((width - 24.0).max(160.0));
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
        let here = crate::controller::social::own_instance(cx.snap).is_some_and(|own| own == format!("{}:{}", place.world_id, place.instance_id));
        let p = ui.painter().clone();
        let mut right = r.right();
        if here {
            let t = widgets::text(&p, pos2(right, r.center().y), Align2::RIGHT_CENTER, &Txt::new(tr("You are here"), 13.0).weight(weight::SEMIBOLD).color(theme::accent()));
            right = t.left() - 10.0;
        } else if let Some((ways, friend)) = way_of(ui, state, friends, clock) {
            let w = ways.width();
            chosen = ways.show(ui, cx, state, friend, ["world-friends-select", "world-friends-request", "world-friends-join"], right, r.center().y, clock);
            right -= w;
        }
        widgets::icon(&p, pos2(r.left() + 8.0, r.center().y), access_icon(place.access), 14.0, theme::fg_2());
        let mut kind = access_name(place.access).to_string();
        if !place.region.is_empty() {
            kind = format!("{kind} · {}", region_tag(&place.region));
        }
        if let Some(n) = state.people_at(cx.snap, place).or(count).filter(|n| *n as usize >= friends.len()) {
            kind = format!("{kind} · {}", orbiters_i18n::tr_n("{count} person", "{count} people", n as u64));
        }
        widgets::text_truncated(&p, pos2(r.left() + 24.0, r.center().y), Align2::LEFT_CENTER, &Txt::new(kind, 13.5).weight(weight::MEDIUM), right - r.left() - 34.0);
        ui.horizontal_wrapped(|ui| {
            for f in friends {
                let resp = visit::person_chip(ui, state, &f.id, &f.name, &f.look.icon, Some(f), "world-friends-person");
                if widgets::activated(&resp) {
                    open = Some((f, resp.rect));
                }
            }
        });
    });
    widgets::frame_at(ui.painter(), back, frame.response.rect, 14.0, theme::white(0.035));
    if let Some((f, from)) = open {
        state.open_person(&ctx, cx, &f.id, &f.name, from);
    }
    chosen
}

/// The ways in through one of the friends there: the first who can be asked now, else the first.
fn way_of<'a>(ui: &Ui, state: &State, friends: &'a [Friend], clock: f64) -> Option<(Ways, &'a Friend)> {
    let mut first = None;
    for f in friends {
        let ways = Ways::of(ui, state, f, clock);
        if ways.open() {
            return Some((ways, f));
        }
        first.get_or_insert((ways, f));
    }
    first
}
