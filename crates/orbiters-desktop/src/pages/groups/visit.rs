//! A group's page for an account that is not in it (batch 1239: opened from someone's profile): what the group says of
//! itself, and Join as VRChat allows it. Once the account is a member, the page itself is read in its place.

use super::explore::join_words;
use super::page::note;
use super::{failure_text, Kind, State};
use crate::controller::groups::{Failure, Reply, Request};
use crate::controller::vrchat_data::Scope;
use crate::pages::Cx;
use egui::Ui;
use orbiters_core::group_explore::Found;
use orbiters_core::groups::GroupCard;
use orbiters_i18n::tr;
use orbiters_ui::icons;
use orbiters_ui::theme::{self, Txt};
use orbiters_ui::widgets;

/// VRChat's word for an account that is in the group.
const MEMBER: &str = "member"; // i18n: not shown (VRChat's state)

#[derive(Default)]
pub(crate) struct Visit {
    asked: bool,
    found: Option<Found>,
    failed: Option<Failure>,
    joining: bool,
    said: Option<String>,
}

impl Visit {
    /// The answers of this page's own requests; whether the account is a member by them.
    pub(super) fn answer(&mut self, card: &mut GroupCard, kind: &Kind, reply: &Reply) -> bool {
        match (kind, reply) {
            (Kind::ExploreGroup(id), Reply::Found(found)) if *id == card.id => {
                let f = (**found).clone();
                *card = GroupCard { id: card.id.clone(), name: f.name.clone(), short_code: f.short_code.clone(), discriminator: f.discriminator.clone(), icon_url: f.icon_url.clone(), banner_url: f.banner_url.clone(), member_count: f.member_count, online_count: f.online_count, ..card.clone() };
                self.failed = None;
                let member = f.membership == MEMBER;
                self.found = Some(f);
                member
            }
            (Kind::ExploreGroup(id), Reply::Failed(f)) if *id == card.id => {
                self.failed = Some(*f);
                false
            }
            (Kind::Join(id), Reply::Joined { status, .. }) if *id == card.id => {
                self.joining = false;
                if let Some(found) = &mut self.found {
                    found.membership = status.clone();
                }
                self.said = (status != MEMBER).then(|| tr("Your request to join was sent.").to_string());
                status == MEMBER
            }
            (Kind::Join(id), Reply::Failed(f)) if *id == card.id => {
                self.joining = false;
                self.said = Some(failure_text(*f));
                false
            }
            _ => false,
        }
    }

    /// Made up for the screenshot review.
    pub(crate) fn staged(found: Found) -> Self {
        Self { asked: true, found: Some(found), ..Default::default() }
    }
}

/// Under the page's head.
pub(super) fn show(ui: &mut Ui, cx: &mut Cx, state: &mut State, scope: &Scope) {
    let ctx = ui.ctx().clone();
    let (staged, held, blocked) = (state.staged, state.held, state.blocked());
    let Some(open) = state.open.as_mut() else { return };
    let id = open.id.clone();
    let Some(visit) = open.visit.as_mut() else { return };
    if !visit.asked && !staged && !held {
        visit.asked = true;
        state.jobs.ask(&ctx, cx.ctl, scope, Kind::ExploreGroup(id.clone()), Request::ExploreGroup { group: id.clone() });
    }
    if let (Some(f), None) = (visit.failed, &visit.found) {
        note(ui, &failure_text(f), theme::WARN);
        if widgets::Button::new(tr("Try again")).icon(icons::ARROW_CLOCKWISE).id_salt("group-visit-retry").show(ui).clicked() {
            (visit.asked, visit.failed) = (false, None);
        }
        return;
    }
    let (label, enabled, glyph) = join_words(visit.found.as_ref(), visit.joining, false);
    let join = widgets::Button::new(&label).icon(glyph).variant(if enabled { widgets::Variant::Primary } else { widgets::Variant::Secondary });
    // (What joining takes is said whatever this computer may do; a member, or a group closed to all, says that alone.)
    let join = super::acting(join, enabled, blocked.filter(|_| enabled)).id_salt("group-visit-join");
    if widgets::activated(&join.show(ui)) && enabled && blocked.is_none() && !staged {
        visit.joining = true;
        visit.said = None;
        state.jobs.ask(&ctx, cx.ctl, scope, Kind::Join(id.clone()), Request::Join { group: id });
    }
    if let Some(said) = &visit.said {
        note(ui, said, theme::fg_2());
    }
    let words = visit.found.as_ref().map(|f| f.description.trim().to_string());
    match words {
        Some(words) if !words.is_empty() => super::page::card(ui, icons::USERS_THREE, tr("About this group"), |ui| {
            let w = ui.available_width();
            let g = ui.painter().layout_job(Txt::new(&words, 13.5).color(theme::fg_2()).line_height(20.0).job(w.min(760.0)));
            let (r, _) = ui.allocate_exact_size(egui::vec2(w, g.size().y), egui::Sense::hover());
            ui.painter().galley(r.min, g, theme::fg_2());
        }),
        Some(_) => {}
        None => super::page::skeleton(ui, 1, 300.0, 120.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Joining turns the visit into the page; a request to join does not; another group's answer is nobody's.
    #[test]
    fn a_visitor_who_joins_gets_the_page() {
        let mut card = GroupCard { id: "grp_a".into(), name: "As listed".into(), ..Default::default() };
        let mut v = Visit::default();
        let found = |membership: &str| Reply::Found(Box::new(Found { id: "grp_a".into(), name: "As read".into(), member_count: Some(9), membership: membership.into(), join_state: "request".into(), ..Default::default() })); // i18n: not shown (a test)
        assert!(!v.answer(&mut card, &Kind::ExploreGroup("grp_b".into()), &found(MEMBER)));
        assert_eq!(card.name, "As listed");
        assert!(!v.answer(&mut card, &Kind::ExploreGroup("grp_a".into()), &found("inactive")));
        assert_eq!((card.name.as_str(), card.member_count), ("As read", Some(9)));
        v.joining = true;
        assert!(!v.answer(&mut card, &Kind::Join("grp_a".into()), &Reply::Joined { group: "grp_a".into(), status: "requested".into() }));
        assert!(!v.joining && v.said.is_some());
        assert!(v.answer(&mut card, &Kind::Join("grp_a".into()), &Reply::Joined { group: "grp_a".into(), status: MEMBER.into() }));
        assert!(Visit::default().answer(&mut card, &Kind::ExploreGroup("grp_a".into()), &found(MEMBER)), "a member already");
    }
}
