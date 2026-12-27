//! Batch 1246, the Automation page with nobody signed in to VRChat: `b1246-auto-out` (the playground), `-out-list`, `-out-empty`, `-through` (VRChat
//! used through another computer, the list), and the same flows signed in: `b1246-auto-in`, `-in-list`. The playground is as it opens.

use super::*;
use orbiters_n4n0_core::flows::{Check, Clock, Flow, Last, Sound, Start, Step, Went, Who};
use orbiters_n4n0_core::watches::When;

const SCENES: [&str; 6] = ["b1246-auto-out", "b1246-auto-out-list", "b1246-auto-out-empty", "b1246-auto-through", "b1246-auto-in", "b1246-auto-in-list"];

fn flows(s: &Snapshot) -> Vec<Flow> {
    let now = crate::controller::unix_ms() as i64 / 1000;
    let account = s.automations.account.clone().unwrap_or_default();
    let kept = |id: u64, start: Start, steps: Vec<Step>| Flow { id, account: account.clone(), on: true, since: now - 86_400, made_at: now - 86_400, ..Flow::new(start, steps) };
    let friend = Start::Friend { who: Who::Favourites, when: When::Online, contains: None };
    vec![
        Flow { ran: 14, last: Some(Last { at: now - 2_400, went: Went::Done }), ..kept(1, friend, vec![Step::Tell { text: String::new() }, Step::Sound { sound: Sound::Play }]) },
        Flow { only_if: vec![Check::Clock(Clock::Playing)], ..kept(2, Start::Every { minutes: 60 }, vec![Step::Tell { text: "Time for a break".into() }]) }, // i18n: not shown (a made-up flow's words)
        kept(3, Start::At { minute: 23 * 60, days: vec![0, 1, 2, 3, 4] }, vec![Step::Status { status: orbiters_core::launcher::Status::AskMe }]),
        kept(4, Start::World, vec![Step::Wait { seconds: 300 }, Step::Picture]),
        kept(5, Start::Press, vec![Step::Invite]),
    ]
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let Some(empty) = scenarios.iter().find(|s| s.name == "b1237-automation-empty").map(|s| s.snapshot.clone()) else { return };
    for name in SCENES {
        let mut snapshot = empty.clone();
        if name != "b1246-auto-out-empty" {
            snapshot.automations.flows = flows(&empty);
        }
        if !name.contains("-in") {
            snapshot.launcher.source = Default::default();
            snapshot.launcher.me = None;
            snapshot.vrchat_login.user = None;
            // (Asked and answered for this Orbiters account: nobody. Else it would still be connecting.)
            if let Some(v) = &mut snapshot.vrchat_login.verified_for {
                v.user = None;
            }
            snapshot.automations.others = 2;
        }
        if name == "b1246-auto-through" {
            snapshot.vrchat_login.through = Some(crate::controller::vrchat_login::Through { device: "studio".into(), name: "Studio PC".into(), live: true, acts: Default::default() });
        }
        scenarios.push(Scenario { name, page: Page::Automation, snapshot, frames: 130, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
    }
}

/// No store is read, no device of this computer's asked.
pub(super) fn before(ctl: &crate::controller::Controller, sc: &Scenario) {
    if !SCENES.contains(&sc.name) {
        return;
    }
    if let Some(v) = sc.snapshot.vrchat_login.verified_for.as_ref() {
        ctl.stand_in_vrchat_member(&v.member);
    }
    ctl.automations_stand_in(sc.snapshot.automations.account.as_deref().unwrap_or_default());
    ctl.midi_stand_in(&[], &[]);
}

pub(super) fn stage(ctx: &egui::Context, app: &mut App, sc: &Scenario, f: u32) {
    if f == 0 && SCENES.contains(&sc.name) {
        super::launcher::stand_in(ctx, app, (*sc.snapshot.launcher).clone());
    }
    if f == 1 && (sc.name.ends_with("-list") || sc.name == "b1246-auto-through" || sc.name == "b1246-auto-out-empty") {
        app.automation_mut().show_list();
    }
}
