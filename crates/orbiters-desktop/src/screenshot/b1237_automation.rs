//! Batch 1237, the Automation page (appended to the scenario list), signed in as `b1215-automation` is:
//! - `b1237-automation-empty`, `-list`, `-wrong`: nothing yet; flows, a rule and alerts in one list; one that failed, one that turned itself off,
//!   one of a newer version and two questions that wait;
//! - `b1237-editor-new`, `-who`, `-does`, `-check`, `-time`, `-words`, `-whole`, `-ran`, `-tried`: the editor from its first question to what a flow did;
//! - `b1237-automation-home`, `-tools`: Home's tile and the card in All tools.
//!
//! `--only b1237-morphs`: what happens at three presses (the editor opening, a start chosen, a block opened and another folded), eight pictures of each,
//! then the same with Reduce motion.

use super::*;
use crate::automations_view::{Ask, Tried};
use orbiters_core::launcher::Status;
use orbiters_n4n0_core::automations::{Condition, Person, SetBy, Why};
use orbiters_n4n0_core::flows::{Check, Clock, Flow, Last, Ran, Sound, Start, Step, Went, Who};
use orbiters_n4n0_core::watches::When;

const EDITOR: [&str; 9] = ["b1237-editor-new", "b1237-editor-who", "b1237-editor-does", "b1237-editor-check", "b1237-editor-time", "b1237-editor-words", "b1237-editor-whole", "b1237-editor-ran", "b1237-editor-tried"];

fn scene(name: &'static str, page: Page, snapshot: crate::state::Snapshot) -> Scenario {
    Scenario { name, page, snapshot, frames: 130, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None }
}

fn now() -> i64 {
    crate::controller::unix_ms() as i64 / 1000
}

fn people(s: &crate::state::Snapshot) -> Vec<Person> {
    s.launcher.friends.iter().map(|f| Person::new(&f.id, &f.name)).collect()
}

fn tell() -> Step {
    Step::Tell { text: String::new() }
}

fn named(p: &[&Person]) -> Who {
    Who::People { people: p.iter().map(|p| (*p).clone()).collect() }
}

fn kept(s: &crate::state::Snapshot, id: u64, start: Start, steps: Vec<Step>) -> Flow {
    Flow { id, account: s.automations.account.clone().unwrap_or_default(), on: true, since: now() - 86_400, made_at: now() - 86_400, ..Flow::new(start, steps) }
}

fn friend(who: Who, when: When) -> Start {
    Start::Friend { who, when, contains: None }
}

/// The flows of a person who uses them.
fn some(s: &crate::state::Snapshot) -> Vec<Flow> {
    let p = people(s);
    vec![
        Flow { ran: 14, last: Some(Last { at: now() - 2_400, went: Went::Done }), ..kept(s, 1, friend(Who::Favourites, When::Online), vec![tell(), Step::Sound { sound: Sound::Play }]) },
        Flow {
            only_if: vec![Check::There(Condition::MyStatus { any_of: vec![Status::JoinMe, Status::Active] }), Check::There(Condition::FewerThan { players: 12 }), Check::Clock(Clock::Between { from: 18 * 60, to: 60 })],
            ..kept(s, 2, Start::InviteRequest { who: named(&[&p[0], &p[1], &p[2]]) }, vec![Step::Invite, tell()])
        },
        kept(s, 3, Start::At { minute: 23 * 60, days: vec![0, 1, 2, 3, 4] }, vec![Step::Status { status: Status::AskMe }]),
        Flow { on: false, by: SetBy::Assistant, ..kept(s, 4, friend(named(&[&p[4]]), When::WithMe), vec![Step::Sound { sound: Sound::Boop }]) },
    ]
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let like = |name: &str| scenarios.iter().find(|s| s.name == name).map(|s| s.snapshot.clone());
    let (Some(old), Some(mut empty)) = (like("b1215-automation"), like("b1215-automation-empty")) else { return };
    empty.automations.account = old.automations.account.clone();
    let mut list = old.clone();
    list.social_notice.auto_invite = None;
    list.automations.flows = some(&list);
    let mut wrong = list.clone();
    let p = people(&wrong);
    wrong.automations.rules.clear();
    wrong.friend_watch.watches.truncate(1);
    wrong.automations.flows[1].last = Some(Last { at: now() - 300, went: Went::Failed { step: 0, text: "VRChat says: you can only invite friends you have not muted.".into() } });
    wrong.automations.flows[3] = Flow { on: false, stopped: true, ..kept(&wrong, 4, friend(named(&[&p[4]]), When::Any), vec![Step::Sound { sound: Sound::Boop }]) };
    wrong.automations.newer = vec![(9, String::new())];
    wrong.automations.asks = vec![Ask { id: 1, flow: 5, people: vec![p[3].clone()], until: now() + 95 }, Ask { id: 2, flow: 5, people: vec![p[5].clone(), p[6].clone()], until: now() + 110 }];
    let mut ran = list.clone();
    let line = |n: i64, went: Went| Ran { key: format!("r{n}"), at: now() - n * 1_700, flow: 2, people: vec![p[(n % 3) as usize].clone()], went };
    ran.automations.ran = vec![line(1, Went::Done), line(2, Went::NotRun { why: Why::Status { is: Status::Busy } }), line(3, Went::Done), line(4, Went::Failed { step: 0, text: "VRChat did not answer".into() }), line(5, Went::Unanswered)];
    let mut tried = list.clone();
    tried.automations.tried = Some(Tried { token: 1, at: now(), with: Some(p[0].clone()), would_not: Some(Why::Status { is: Status::Busy }) });
    scenarios.push(scene("b1237-automation-empty", Page::Automation, empty.clone()));
    scenarios.push(scene("b1237-automation-list", Page::Automation, list.clone()));
    scenarios.push(scene("b1237-automation-wrong", Page::Automation, wrong));
    for name in EDITOR {
        let s = match name {
            "b1237-editor-ran" => &ran,
            "b1237-editor-tried" => &tried,
            _ => &list,
        };
        scenarios.push(scene(name, Page::Automation, s.clone()));
    }
    scenarios.push(scene("b1237-automation-home", Page::Home, list.clone()));
    scenarios.push(scene("b1237-automation-tools", Page::Home, empty));
}

/// Before the scene's state is handed to its service: signed in as the scene says, no store read.
pub(super) fn before(ctl: &crate::controller::Controller, sc: &Scenario) {
    if !sc.name.starts_with("b1237-") {
        return;
    }
    if let Some(v) = sc.snapshot.vrchat_login.verified_for.as_ref() {
        ctl.stand_in_vrchat_member(&v.member);
    }
    if let Some(account) = sc.snapshot.automations.account.as_ref() {
        ctl.automations_stand_in(account);
    }
}

pub(super) fn stage(ctx: &egui::Context, app: &mut App, sc: &Scenario, f: u32) {
    if !sc.name.starts_with("b1237-") {
        return;
    }
    if f == 0 {
        super::launcher::stand_in(ctx, app, (*sc.snapshot.launcher).clone());
        if sc.name == "b1237-automation-tools" {
            app.home_mut().open_all_tools();
        }
    }
    // Tried once the window stands, as a person can.
    if f == 85 && sc.name == "b1237-editor-tried" {
        app.automation_mut().editor().expect("open").stage_tried(1);
    }
    if f != 45 || !EDITOR.contains(&sc.name) {
        return;
    }
    let s = &sc.snapshot;
    let p = people(s);
    let flows = some(s);
    let at = Rect::from_center_size(pos2(700.0, 260.0), vec2(600.0, 72.0));
    let state = app.automation_mut();
    let new = |start: Start, steps: Vec<Step>| Flow::new(start, steps);
    match sc.name {
        "b1237-editor-new" => {
            state.stage(at, None);
        }
        "b1237-editor-who" => state.stage(at, Some(new(friend(named(&[&p[0], &p[3]]), When::Online), vec![tell()]))).stage(None, false),
        "b1237-editor-does" => state.stage(at, Some(new(friend(Who::Favourites, When::JoinMe), vec![]))).stage(Some((false, 0)), true),
        "b1237-editor-check" => state.stage(at, Some(flows[1].clone())).stage(Some((true, 0)), false),
        "b1237-editor-time" => state.stage(at, Some(flows[2].clone())).stage(None, false),
        "b1237-editor-words" => state.stage(at, Some(new(friend(Who::Favourites, When::Online), vec![Step::Tell { text: "{friend} is on, time to play!".into() }]))).stage(Some((false, 0)), false),
        // Few blocks, so that what it did is in sight.
        "b1237-editor-ran" => {
            let mut flow = flows[1].clone();
            (flow.only_if, flow.steps) = (Vec::new(), vec![Step::Invite]);
            state.stage(at, Some(flow));
        }
        _ => {
            state.stage(at, Some(flows[1].clone()));
        }
    }
}

/// How many pictures of each movement, and the frames (60 a second) between them.
const SHOTS: usize = 8;
const APART: usize = 4;

/// `--only b1237-morphs`: see the top.
pub(super) fn morphs(gpu: &mut Offscreen, out: &Path, settings: &Settings, scale: f32, size: Vec2, list: crate::state::Snapshot) -> anyhow::Result<()> {
    for reduced in [false, true] {
        let ctl = Controller::new(Settings { reduce_motion: reduced, ..settings.clone() });
        let sc = scene("b1237-morphs", Page::Automation, list.clone());
        before(&ctl, &sc);
        let mut shown = list.clone();
        shown.settings.reduce_motion = reduced;
        ctl.set_snapshot(shown);
        let mut run = Run::new(gpu, std::sync::Arc::new(Local::new(ctl.clone())), scale);
        run.size = size;
        run.pace = Duration::ZERO;
        super::launcher::stand_in(&run.ctx, &mut run.app, (*list.launcher).clone());
        run.app.set_page(Page::Automation, 0.0);
        run.stepped = Some(run.time());
        let tag = if reduced { "reduced" } else { "motion" };
        let mut film = |run: &mut Run<'_>, name: &str, act: &dyn Fn(&mut App, f64)| -> anyhow::Result<()> {
            for _ in 0..70 {
                run.frame(Vec::new(), false)?;
            }
            let t = run.time();
            act(&mut run.app, t);
            for i in 0..SHOTS * APART {
                let image = run.frame(Vec::new(), i % APART == 0)?;
                if let Some(image) = image {
                    let path = out.join(format!("b1237-morph-{tag}-{name}-{}.png", i / APART + 1));
                    save_png(&path, &image)?;
                    println!("{}", path.display());
                }
            }
            Ok(())
        };
        let at = Rect::from_center_size(pos2(size.x * 0.56, 300.0), vec2(size.x * 0.6, 72.0));
        film(&mut run, "1-opens", &|app, _| {
            app.automation_mut().stage(at, None);
        })?;
        let online = friend(Who::Favourites, When::Online);
        film(&mut run, "2-chosen", &|app, t| app.automation_mut().editor().expect("open").stage_start(online.clone(), t))?;
        film(&mut run, "3-does", &|app, t| app.automation_mut().editor().expect("open").stage_step(tell(), t))?;
        film(&mut run, "4-block", &|app, _| app.automation_mut().editor().expect("open").stage(None, false))?;
    }
    Ok(())
}
