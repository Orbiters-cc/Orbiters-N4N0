//! Batch 1215, stream "auto" (appended to the scenario list):
//! - `b1215-automation`: the Automation tab with two auto-accept rules (one set by the person, timed, with conditions; one
//!   set by the assistant, paused), two friend alerts, the group photo's auto-invite running, and what the rules did;
//! - `b1215-automation-empty`: the tab with nothing set yet;
//! - `b1215-auto-accept`: Auto-Accept requests opened from a friend's menu, every condition switched on;
//! - `b1215-notify`: the tab's "Notify me when a friend…" with two friends and two states;
//! - `b1215-boop-picker`: "Boop…" on a friend: every emoji the account can send.

use super::{Page, Scenario};
use orbiters_core::launcher::{Friend, Status};
use orbiters_n4n0_core::automations::{Acted, Act, Condition, Outcome, Person, Rule, SetBy, Trigger, Why};
use orbiters_n4n0_core::watches::{Watch, When};

fn scene(name: &'static str, page: Page, snapshot: crate::state::Snapshot) -> Scenario {
    Scenario { name, page, snapshot, frames: 110, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None }
}

/// The sample list, signed in, and its friends as people.
fn signed_in(base: &crate::state::Snapshot) -> (crate::state::Snapshot, Vec<Person>) {
    let mut s = base.clone();
    // Through the slice, so the state handed out says the list changed (as `launcher::with_alerts` does).
    *s.launcher = orbiters_core::launcher::sample();
    // The emojis the service offers (`controller/launcher_emojis.rs`): VRChat's defaults, then three of the account's own.
    let mut emojis = orbiters_core::launcher_feed::boop_emojis();
    for (n, glyph) in ["🦊", "🌙", "🍓"].into_iter().enumerate() {
        emojis.push(orbiters_core::launcher::BoopEmoji { id: format!("file_00000000-0000-4000-8000-00000000000{n}@1"), picture: String::new(), glyph: glyph.into() });
    }
    s.launcher.boop_emojis = emojis;
    // Signed in to VRChat as the list's own account, verified for a made-up member whom the scene's service stands in as
    // signed in to Orbiters (`vrchat_kept::member`): otherwise the service blanks the list.
    let me = s.launcher.me.as_ref().map(|m| orbiters_core::vrchat_api::User { id: m.id.clone(), display_name: m.name.clone(), ..Default::default() });
    let verified_for = Some(orbiters_core::launcher::VerifiedFor { epoch: 1, member: "00000000000000000000000000000b29".into(), user: me.as_ref().map(|u| u.id.clone()) });
    s.vrchat_login = crate::controller::vrchat_login::Status { allowed: true, user: me, verified_for, ..Default::default() };
    let people = s.launcher.friends.iter().map(|f| Person::new(&f.id, &f.name)).collect();
    (s, people)
}

fn account(s: &crate::state::Snapshot) -> String {
    s.launcher.me.as_ref().map(|m| m.id.clone()).unwrap_or_default()
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let base = scenarios[0].snapshot.clone();
    let (mut s, people) = signed_in(&base);
    let me = account(&s);
    let now = crate::controller::unix_ms() as i64 / 1000;
    let rule = |id: u64, from: Vec<Person>, conditions: Vec<Condition>, until: Option<i64>, by: SetBy, paused: bool, last: Option<i64>, acted: u32| Rule {
        id,
        account: me.clone(),
        trigger: Trigger::InviteRequest { from },
        conditions,
        act: Act::InviteToMyInstance,
        until,
        by,
        made_at: now - 7_200,
        paused,
        last_acted: last,
        acted,
    };
    s.automations.account = Some(me.clone());
    s.automations.rules = vec![
        rule(
            1,
            vec![people[0].clone(), people[1].clone()],
            vec![Condition::MyStatus { any_of: vec![Status::JoinMe, Status::Active] }, Condition::FewerThan { players: 12 }, Condition::Absent { people: vec![people[3].clone()] }],
            Some(now + 3 * 3_600),
            SetBy::Me,
            false,
            Some(now - 1_500),
            3,
        ),
        rule(2, vec![people[2].clone()], vec![], None, SetBy::Assistant, true, None, 0),
    ];
    s.automations.history = vec![
        Acted { request: "not_1".into(), at: now - 1_500, rule: 1, from: people[0].clone(), outcome: Outcome::Invited },
        Acted { request: "not_2".into(), at: now - 2_400, rule: 1, from: people[1].clone(), outcome: Outcome::NotInvited { why: Why::Status { is: Status::Busy } } },
        Acted { request: "not_3".into(), at: now - 5_000, rule: 1, from: people[0].clone(), outcome: Outcome::NotInvited { why: Why::PeopleUnknown } },
    ];
    let watch = |id: u64, p: &Person, when: When, contains: Option<&str>, every: bool, by: SetBy, fired: u32, on: bool| Watch {
        by,
        id,
        account: me.clone(),
        friend: p.id.clone(),
        name: p.name.clone(),
        when,
        every,
        made_at: (now - 86_400) as u64,
        armed: true,
        fired,
        contains: contains.map(str::to_string),
        on,
    };
    s.friend_watch.watches = vec![watch(1, &people[1], When::Online, None, true, SetBy::Me, 4, true), watch(2, &people[4], When::JoinMe, Some("gaming"), false, SetBy::Assistant, 0, true)];
    s.social_notice.auto_invite = Some(crate::parts::social_notice::AutoInviteStatus { group_id: "grp_00000000-0000-4000-8000-000000000009".into(), group_name: "Café crew".into(), until_ms: crate::controller::unix_ms() + 9 * 60_000, sent_count: 2 });
    scenarios.push(scene("b1215-automation", Page::Automation, s));
    let (empty, _) = signed_in(&base);
    scenarios.push(scene("b1215-automation-empty", Page::Automation, empty));
    let (social, _) = signed_in(&base);
    scenarios.push(scene("b1215-auto-accept", Page::Automation, social.clone()));
    scenarios.push(scene("b1215-notify", Page::Automation, social.clone()));
    scenarios.push(scene("b1215-boop-picker", Page::Home, social));
}

/// Before the scene's state is handed to its service: its rules are the ones shown (no store is read).
pub(super) fn before(ctl: &crate::controller::Controller, sc: &Scenario) {
    if let Some(account) = (sc.name.starts_with("b1215-") || sc.name == "b1234-automation").then(|| sc.snapshot.automations.account.clone()).flatten() {
        ctl.automations_stand_in(&account);
    }
}

/// What a scene opens, at its frame.
pub(super) fn stage(app: &mut crate::app::App, ctx: &egui::Context, name: &str, f: u32) {
    if f != 45 {
        return;
    }
    let sample = orbiters_core::launcher::sample();
    let friend = |i: usize| -> Friend { sample.friends[i].clone() };
    let at = egui::Rect::from_center_size(egui::pos2(420.0, 300.0), egui::vec2(2.0, 2.0));
    match name {
        "b1215-auto-accept" => {
            crate::pages::auto_accept::open_for(ctx, &friend(0), at);
            crate::pages::auto_accept::stage(ctx, |e| {
                e.lasting = crate::pages::auto_accept::Lasting::Minutes(240);
                e.status_on = true;
                e.statuses = vec![Status::JoinMe, Status::Active];
                (e.more_on, e.more, e.fewer_on, e.fewer) = (true, 2, true, 12);
                e.with_on = true;
                e.with = vec![Person::new(&friend(1).id, &friend(1).name)];
                e.without_on = true;
                e.without = vec![Person::new(&friend(3).id, &friend(3).name)];
            });
        }
        "b1215-notify" => {
            app.automation_mut().stage_notify(at, vec![Person::new(&friend(0).id, &friend(0).name), Person::new(&friend(2).id, &friend(2).name)], vec![When::Online, When::JoinMe]);
        }
        "b1215-boop-picker" => crate::pages::boop_picker::open(ctx, &friend(0), egui::pos2(380.0, 260.0)),
        _ => {}
    }
}
