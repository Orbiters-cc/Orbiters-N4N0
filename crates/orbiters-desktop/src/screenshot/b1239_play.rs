//! Batch 1239, the Automation page's playground. The scenes at rest (appended to the list): `b1239-play-empty`, `-simple`, `-loops`, `-many`,
//! and of what a flow feels (`b1239-play-feels`, `b1239-feel-…`: a card each, one of them where frames are not counted).
//!
//! `--only b1239-film`: worked by a pointer, a frame at a time, a picture at each stop: a value's card, a block in the hand over a stack and
//! what it became, the palette searched and folded, a block about to be removed. `--only b1239-pace`: how long a frame takes with twenty
//! flows, at rest, while a stack is dragged and while the surface is. `--only b1239-live`: the page with the engine behind it and a store
//! of its own: a flow made by the pointer, run, stopped, and the program closed in the middle of a repeat. `--only b1239-film-mine`: blocks
//! chosen together, made one of the person's own, named, opened, put back and removed. `--only b1239-pads`: the blocks of a MIDI pad and of
//! closing VRChat, found in the palette and put together (in any `--language`).

use super::*;
use crate::automations_view::Running;
use egui::Key;
use orbiters_n4n0_core::automations::{Condition, Person, Why};
use crate::automations_view::{Came, Own};
use crate::controller::shared_inbox::Newest;
use crate::pages::automation::share::{Sharing, To};
use crate::pages::automation::travel::{found, found_there};
use crate::senses_view::Now;
use orbiters_core::automations_shared::{Access, Card, Creator, Item, Opening, Price, Version};
use orbiters_core::shares::Grant;
use orbiters_n4n0::status::LocomotionView;
use orbiters_n4n0_core::flows::also::Hook;
use orbiters_n4n0_core::flows::document::{Document, Refused};
use orbiters_n4n0_core::flows::mine::Mine;
use orbiters_n4n0_core::flows::osc::{Arg, Ear, Heard, Mouth};
use orbiters_n4n0_core::flows::walk::How;
use orbiters_n4n0_core::flows::{Check, Clock, Flow, Goes, Last, More, Music, Sound, Start, Step, Turn, Went, Who};
use orbiters_n4n0_core::locomotion::Catalog;
use orbiters_n4n0_core::senses::poses::Pose;
use orbiters_n4n0_core::senses::Feel;
use orbiters_n4n0_core::watches::When;

const SCENES: [&str; 27] = [
    "b1239-play-empty", "b1239-play-simple", "b1239-play-loops", "b1239-play-many", "b1239-file-out", "b1239-file-in",
    "b1239-play-osc", "b1239-osc-start", "b1239-osc-step",
    "b1239-share", "b1239-shared", "b1239-arrived", "b1239-look", "b1239-lists", "b1239-publish", "b1239-store", "b1239-store-one", "b1239-elsewhere",
    "b1239-mine", "b1239-mine-look",
    "b1239-play-feels", "b1239-feel-frames", "b1239-feel-refused", "b1239-feel-pose", "b1239-feel-said", "b1239-feel-check", "b1239-feel-look",
];

fn now() -> i64 {
    crate::controller::unix_ms() as i64 / 1000
}

fn kept(s: &Snapshot, id: u64, start: Start, steps: Vec<Step>) -> Flow {
    Flow { id, account: s.automations.account.clone().unwrap_or_default(), on: true, since: now() - 86_400, made_at: now() - 86_400, ..Flow::new(start, steps) }
}

fn tell(text: &str) -> Step {
    Step::Tell { text: text.into() }
}

fn online(who: Who) -> Start {
    Start::Friend { who, when: When::Online, contains: None }
}

fn simple(s: &Snapshot) -> Vec<Flow> {
    vec![
        Flow { ran: 14, last: Some(Last { at: now() - 2_400, went: Went::Done }), ..kept(s, 1, online(Who::Favourites), vec![tell(""), Step::Sound { sound: Sound::Play }]) },
        kept(s, 2, Start::At { minute: 23 * 60, days: vec![0, 1, 2, 3, 4] }, vec![Step::Status { status: orbiters_core::launcher::Status::AskMe }]),
        Flow { on: false, ..kept(s, 3, Start::World, vec![Step::Wait { seconds: 300 }, Step::Picture]) },
    ]
}

fn loops(s: &Snapshot) -> Vec<Flow> {
    let kira = s.launcher.friends.first().map(|f| Person::new(&f.id, &f.name)).unwrap_or_default();
    let there = |not| if not { Check::There(Condition::Absent { people: vec![kira.clone()] }) } else { Check::There(Condition::Present { people: vec![kira.clone()] }) };
    vec![
        Flow {
            name: format!("Waiting for {}", kira.name), // i18n: not shown (a made-up flow's name)
            ran: 3,
            last: Some(Last { at: now() - 86_000, went: Went::TimeUp { minutes: 30, why: None } }),
            ..kept(s, 1, online(Who::People { people: vec![kira.clone()] }), vec![
                Step::Loop { how: How::Until { checks: vec![there(false)], minutes: 30 }, steps: vec![tell("{friend} is on"), Step::Wait { seconds: 60 }] },
                Step::If { only_if: vec![Check::Clock(Clock::Between { from: 20 * 60, to: 120 })], steps: vec![Step::Music { music: Music::Play }], otherwise: vec![Step::Sound { sound: Sound::Boop }] },
            ])
        },
        Flow {
            only_if: vec![Check::More(More::Switch { name: "Party".into(), on: true })],
            last: Some(Last { at: now() - 700, went: Went::Otherwise { why: Why::Switch { name: "Party".into(), on: false } } }),
            otherwise: vec![Step::Sound { sound: Sound::Notice }],
            ..kept(s, 2, Start::Into { worlds: vec![Person::new("wrld_1", "Midnight Rooftop")], access: Vec::new() }, vec![
                Step::Loop { how: How::Times { times: 3 }, steps: vec![Step::Picture, Step::Wait { seconds: 10 }] },
                Step::Switch { name: "Party".into(), turn: Turn::Off },
            ])
        },
        Flow { on: false, ..kept(s, 3, Start::Press, vec![Step::Loop { how: How::While { checks: vec![there(true)], minutes: 10 }, steps: vec![Step::Sound { sound: Sound::Boop }, Step::Stop] }]) },
    ]
}

fn lamp(id: &str, name: &str) -> Ear {
    Ear::Port { port: Person::new(id, name), others: false }
}

fn osc(s: &Snapshot) -> Vec<Flow> {
    let desk = || Mouth::Program { program: Person::new("9011", "Lights") };
    let send = |to: Mouth, address: &str, values: Vec<Arg>| Step::Osc { to, address: address.into(), values };
    vec![
        Flow { ran: 6, last: Some(Last { at: now() - 300, went: Went::Done }), ..kept(s, 1, Start::Osc { from: lamp("9010", "Heart rate"), address: "/heart/bpm".into(), is: Heard::Number { is: Goes::Above { than: 120_000 } } }, vec![tell("{value} beats a minute"), send(desk(), "/lamp/level", vec![Arg::Decimal { to: 500 }, Arg::Text { to: "calm".into() }])]) },
        Flow {
            only_if: vec![Check::More(More::Osc { from: lamp("9010", "Heart rate"), address: "/heart/on".into(), is: Heard::Number { is: Goes::On }, not: false })],
            ..kept(s, 2, Start::Osc { from: lamp("9020", "Deck"), address: "/deck/*".into(), is: Heard::Any }, vec![send(desk(), "/copy", vec![Arg::Came]), send(Mouth::Avatar, "/avatar/parameters/Glow", vec![Arg::OnOff { to: true }])])
        },
    ]
}

/// What this computer, the connection, the avatar and the person's voice start; the last checks them too.
fn feels(s: &Snapshot) -> Vec<Flow> {
    let check = |feel, not| Check::More(More::of_feel(feel, not).expect("one that lasts"));
    let sits = |pose: &str| Feel::Pose { pose: Pose::One { pose: pose.into() } };
    vec![
        kept(s, 1, Start::of_feel(Feel::LOW), vec![tell("VRChat is down to {value}")]),
        kept(s, 2, Start::of_feel(sits("sit_crossed")), vec![Step::Music { music: Music::Play }]),
        kept(s, 3, Start::of_feel(Feel::Said { phrases: vec!["lights off".into(), "good night".into()], while_muted: false, without_vrchat: false }), vec![Step::Sound { sound: Sound::Boop }]),
        Flow { only_if: vec![check(Feel::SLOW, false), check(Feel::SILENT, true)], ..kept(s, 4, Start::Press, vec![tell("Slow, but it is there")]) },
    ]
}

/// VRChat runs, an avatar with poses is worn, and N4N0 hears.
fn felt(empty: &Snapshot, uncounted: bool) -> Snapshot {
    let mut s = empty.clone();
    s.automations.flows = feels(empty);
    s.vrchat.running = true;
    s.senses.now = Some(Now { fps: (!uncounted).then_some(42), ping: Some(64), uncounted });
    if let Some(system) = Catalog::shipped().system("gogoloco_1_8_6") {
        s.n4n0.states.locomotion = Some(LocomotionView { system_id: system.id.clone(), system_name: system.name.clone(), ..Default::default() });
    }
    let voice = &mut s.n4n0.voice;
    (voice.installed, voice.phrases, voice.recognizer_loaded, voice.mic) = (true, true, true, Some("Desk microphone".into())); // i18n: not shown (a made-up device's name)
    s
}

/// Two of the person's own, one in the other; two flows use the first, which lies open with a block in it that waits for Update.
fn own() -> (Mine, Mine) {
    let hello = Mine { id: "m1".into(), name: "Say hello".into(), steps: vec![Step::Sound { sound: Sound::Boop }, tell("{friend} is on")] }; // i18n: not shown (a made-up block's name)
    let steps = vec![hello.step(), Step::Loop { how: How::Times { times: 3 }, steps: vec![Step::Picture, Step::Wait { seconds: 10 }] }];
    (hello, Mine { id: "m2".into(), name: "The whole welcome".into(), steps }) // i18n: not shown (a made-up block's name)
}

fn owns(empty: &Snapshot) -> Snapshot {
    let (hello, welcome) = own();
    let mut s = empty.clone();
    s.automations.flows = vec![
        kept(empty, 1, online(Who::Favourites), vec![hello.step(), Step::Music { music: Music::Play }]),
        kept(empty, 2, Start::World, vec![Step::Wait { seconds: 60 }, welcome.step()]),
    ];
    let steps = [hello.steps.clone(), vec![Step::Wait { seconds: 5 }]].concat();
    s.automations.board = serde_json::to_string(&serde_json::json!({ "stacks": [
        { "of": Own::Flow(1), "at": [0, 0] },
        { "of": Own::Flow(2), "at": [0, 300] },
        { "at": [380, 0], "mine": "m1", "drawn": { "steps": steps, "name": hello.name } },
    ] })).ok();
    s.automations.mine = vec![hello, welcome];
    s
}

fn scene(name: &'static str, snapshot: Snapshot) -> Scenario {
    Scenario { name, page: Page::Automation, snapshot, frames: 130, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None }
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let Some(empty) = scenarios.iter().find(|s| s.name == "b1237-automation-empty").map(|s| s.snapshot.clone()) else { return };
    let with = |flows: Vec<Flow>| {
        let mut s = empty.clone();
        s.automations.flows = flows;
        s
    };
    let mut looping = with(loops(&empty));
    looping.automations.running = vec![Running { flow: 1, step: Some(2), rounds: vec![(0, 3)], until: Some(now() + 42) }];
    let many = (0..20u64).map(|i| {
        let mut all = if i % 2 == 0 { loops(&empty) } else { simple(&empty) };
        Flow { id: i + 1, ..all.swap_remove(i as usize % 3) }
    });
    let many = with(many.collect());
    // Those with others in them: a member of Orbiters is signed in, and one of the flows came from somebody.
    let mut others = with(simple(&empty));
    others.account.state = crate::state::AccountState::SignedIn { username: "Moss".into() };
    others.account.member = Some("production/42".into());
    others.automations.came = vec![Came { own: Own::Flow(1), made_at: 0, document: document_id(1), release: 2, at: 0, mine: false, asset: Some(41), by: "Pixel Fox".into(), was: Box::new(simple(&empty).swap_remove(0)) }];
    let mut arrived = others.clone();
    arrived.shared_inbox.automations.latest = 12;
    arrived.shared_inbox.automations.newest = Some(Newest { item: 9, by: "Pixel Fox".into(), title: "Karaoke night".into() });
    let mut hears = with(osc(&empty));
    hears.automations.deaf = vec![(9020, crate::osc_routes_view::State::Taken { port: 9020, program: Some("Mixer".into()), free: Some(9021) })];
    for (name, snapshot) in SCENES.into_iter().zip([empty.clone(), with(simple(&empty)), looping, many, with(simple(&empty)), with(simple(&empty)), hears.clone(), hears.clone(), hears]) {
        scenarios.push(scene(name, snapshot));
    }
    for name in &SCENES[9..] {
        scenarios.push(scene(name, match *name {
            "b1239-arrived" => arrived.clone(),
            "b1239-mine" => owns(&empty),
            _ if name.contains("-feel") => felt(&empty, *name == "b1239-feel-refused"),
            "b1239-elsewhere" => {
                let mut there = others.clone();
                there.vrchat_login.through = Some(crate::controller::vrchat_login::Through { device: "studio".into(), name: "Studio PC".into(), live: true, acts: Default::default() });
                there
            }
            _ => others.clone(),
        }));
    }
}

/// Signed in as the scene says, no store read, no device of this computer's asked.
pub(super) fn before(ctl: &crate::controller::Controller, sc: &Scenario) {
    if !SCENES.contains(&sc.name) {
        return;
    }
    if let Some(v) = sc.snapshot.vrchat_login.verified_for.as_ref() {
        ctl.stand_in_vrchat_member(&v.member);
    }
    if let Some(account) = sc.snapshot.automations.account.as_ref() {
        ctl.automations_stand_in(account);
    }
    ctl.midi_stand_in(&[], &[]);
}

pub(super) fn stage(ctx: &egui::Context, app: &mut App, sc: &Scenario, f: u32) {
    if f == 0 && SCENES.contains(&sc.name) {
        super::launcher::stand_in(ctx, app, (*sc.snapshot.launcher).clone());
    }
    // Once the page stands: the window of a flow on its way to a file, and of what a file holds.
    let origin = Rect::from_center_size(pos2(700.0, 380.0), vec2(40.0, 40.0));
    let to = match sc.name {
        "b1239-file-out" => Some(To::File),
        "b1239-share" | "b1239-shared" => Some(To::Friends),
        "b1239-publish" => Some(To::Store),
        _ => None,
    };
    if let Some(to) = to.filter(|_| f == 40) {
        let flow = if sc.name == "b1239-publish" { evening() } else { travels(&sc.snapshot) };
        let mut sharing = Sharing::new(1, origin, &flow, None, None, to).ok();
        if let Some(sharing) = sharing.as_mut() {
            let friends = &sc.snapshot.launcher.friends;
            if sc.name == "b1239-shared" {
                sharing.stage(shared_with(friends), &[]);
            } else if sc.name == "b1239-share" {
                sharing.stage(Item::default(), &friends.iter().take(2).map(|f| (f.id.as_str(), f.name.as_str())).collect::<Vec<_>>());
                sharing.stage_blank(0, "the singer");
            }
        }
        app.automation_mut().share = sharing;
    }
    if f == 40 && matches!(sc.name, "b1239-look" | "b1239-mine-look" | "b1239-feel-look") {
        let account = sc.snapshot.automations.account.clone().unwrap_or_default();
        let item = item(2, "Karaoke night", 3, "Pixel Fox");
        // One of the person's own in it is drawn with all it holds.
        let flow = if sc.name == "b1239-look" {
            travels(&sc.snapshot)
        } else if sc.name == "b1239-feel-look" {
            // A stranger's that hears more than expected.
            kept(&sc.snapshot, 1, Start::of_feel(Feel::Said { phrases: vec!["lights off".into()], while_muted: true, without_vrchat: true }), vec![Step::Sound { sound: Sound::Boop }])
        } else { kept(&sc.snapshot, 1, online(Who::Favourites), vec![own().1.step(), Step::Music { music: Music::Play }]) };
        let found = found_there(item, document(&flow, "Karaoke night", 2, 3).ok_or(Refused::NotOne), &account);
        app.automation_mut().files.stage(origin, vec![found]);
    }
    if f == 1 && sc.name == "b1239-lists" {
        let state = app.automation_mut();
        state.show_list();
        let mine = shared_with(&sc.snapshot.launcher.friends);
        state.shared.stage(vec![item(1, "Tell me who is on", 3, "Pixel Fox"), item(2, "Karaoke night", 1, "Kira")], vec![mine]);
    }
    if f == 1 && sc.name.starts_with("b1239-store") {
        let open = (sc.name == "b1239-store-one").then(|| cards(&sc.snapshot).swap_remove(1)).and_then(|c| Some((c, document(&evening(), "Movie night host", 2, 3)?)));
        app.automation_mut().stage_store().stage(cards(&sc.snapshot), open);
    }
    if f == 40 && sc.name.starts_with("b1239-osc-") {
        let all = osc(&sc.snapshot);
        let (n, block) = if sc.name == "b1239-osc-start" { (1, None) } else { (0, Some((false, 1))) };
        app.automation_mut().stage(origin, Some(all[n].clone())).stage(block, false);
    }
    if f == 40 && sc.name.starts_with("b1239-feel-") && sc.name != "b1239-feel-look" {
        let (n, block) = match sc.name { "b1239-feel-pose" => (1, None), "b1239-feel-said" => (2, None), "b1239-feel-check" => (3, Some((true, 1))), _ => (0, None) };
        app.automation_mut().stage(origin, Some(feels(&sc.snapshot).swap_remove(n))).stage(block, false);
    }
    if f == 40 && sc.name == "b1239-file-in" {
        let account = sc.snapshot.automations.account.clone().unwrap_or_default();
        let doc = Document::of(&[travels(&sc.snapshot), simple(&sc.snapshot).remove(2)], "Karaoke night", "en", "0.3.18").map(|d| d.0).map_err(|_| Refused::NotOne);
        app.automation_mut().files.stage(origin, vec![found("karaoke.automation".into(), doc, &account), found("holiday.automation".into(), Err(Refused::NotOne), &account)]);
    }
}

fn document_id(n: u64) -> String {
    format!("6f0f3c1e-3c52-4c55-9a53-{n:012}")
}

fn document(flow: &Flow, title: &str, n: u64, release: u64) -> Option<Document> {
    let mut doc = Document::of(std::slice::from_ref(flow), title, "en", "0.3.18").ok()?.0;
    (doc.id, doc.release, doc.description) = (Some(document_id(n)), release, "For the evenings I host: it opens the doors, and says when it is over.".into()); // i18n: not shown (a made-up member's words)
    Some(doc)
}

fn item(n: u64, title: &str, release: u64, by: &str) -> Item {
    let by = orbiters_core::shares::Person { name: by.into(), ..Default::default() };
    Item { id: n, document_id: document_id(n), release, title: title.into(), owner: by.clone(), from: Some(by), ..Default::default() }
}

/// One of the member's own: everyone has it, and three friends, one of whom opened it.
fn shared_with(friends: &[orbiters_core::launcher::Friend]) -> Item {
    let at = |yes: bool| Some(yes.then(|| "2026-12-26T18:00:00Z".to_string()));
    let grant = |(n, f): (usize, &orbiters_core::launcher::Friend)| Grant { id: n as u64 + 1, vrchat_user_id: f.id.clone(), display_name: Some(f.name.clone()), delivered_at: at(n < 2), seen_at: at(n < 1), ..Default::default() };
    Item { public: true, mine: true, grants: friends.iter().take(3).enumerate().map(grant).collect(), ..item(3, "Karaoke night", 2, "Moss") }
}

/// Of a member who hosts evenings: much of it is noticed by others.
fn evening() -> Flow {
    Flow {
        name: "Movie night host".into(), // i18n: not shown (a made-up flow's name)
        ..Flow::new(Start::At { minute: 20 * 60, days: vec![4, 5] }, vec![
            Step::Status { status: orbiters_core::launcher::Status::JoinMe },
            Step::Discord { hook: Hook { id: "1".into(), name: "Our little crew".into() }, text: "The film starts".into(), card: true },
            Step::Loop { how: How::Times { times: 3 }, steps: vec![Step::Wait { seconds: 1800 }, tell("Still room for more?")] },
            Step::Sound { sound: Sound::Play },
        ])
    }
}

fn cards(s: &Snapshot) -> Vec<Card> {
    let made = [("Tell me who is on", "Pixel Fox", 2u64, 212, 1_480), ("Movie night host", "Moss", 3, 96, 340), ("Quiet hours", "Kira", 1, 41, 122), ("A photo on the hour", "Lynx", 5, 18, 77), ("Avatar party lights", "Pixel Fox", 1, 7, 12), ("Greet whoever comes", "Kira", 2, 3, 9)];
    let flows = [simple(s).swap_remove(0), evening(), simple(s).swap_remove(1), simple(s).swap_remove(2), loops(s).swap_remove(1), loops(s).swap_remove(0)];
    made.into_iter().zip(flows).enumerate().map(|(n, ((name, by, release, likes, added), flow))| {
        let doc = document(&flow, name, n as u64 + 1, release).map(|d| d.write()).unwrap_or_default();
        let doc: serde_json::Value = serde_json::from_str(&doc).unwrap_or_default();
        let sold = n == 4;
        let first = &doc["flows"][0];
        let opening = (!sold).then(|| Opening { start: first["start"].clone(), steps: first["steps"].as_array().map(|a| a.iter().take(4).cloned().collect()).unwrap_or_default() });
        let mut uses: std::collections::BTreeMap<String, String> = serde_json::from_value(doc["uses"].clone()).unwrap_or_default();
        if n == 5 {
            uses.insert("step.from_tomorrow@1".into(), "0.4.2".into()); // i18n: not shown (a block's key)
        }
        let version = |v: u64, new: &str| Version { id: v, version: v, changelog: new.into(), document_id: document_id(n as u64 + 1), uses: uses.clone(), flows: 1, ..Default::default() };
        let releases = (1..=release).rev().map(|v| version(v, ["The first one", "Posts a picture with the message", "Asks before it posts"][v.min(3) as usize - 1])).collect::<Vec<_>>(); // i18n: not shown (a made-up member's words)
        Card {
            id: 40 + n as u64 + 1,
            name: name.into(),
            description: "For the evenings I host: it opens the doors, and says when it is over.".into(), // i18n: not shown (a made-up member's words)
            creator: Creator { id: 1, name: by.into() },
            price: sold.then(|| Price { cents: 300, currency: "USD".into(), free: false }),
            access: Access { state: if sold { "purchase" } else { "free" }.into(), scopes: if sold { Vec::new() } else { vec!["public".into()] } },
            like_count: likes,
            added,
            release: releases.first().cloned(),
            opening,
            releases,
            ..Default::default()
        }
    }).collect()
}

/// A flow with something of everything a file leaves out, or shows before it leaves.
fn travels(s: &Snapshot) -> Flow {
    let mut flow = loops(s).swap_remove(0);
    flow.steps.push(Step::Discord { hook: Hook { id: "1".into(), name: "Our little crew".into() }, text: "Kira is on, come and sing".into(), card: true });
    flow.steps.push(Step::Home { world: Some(Person::new("wrld_1", "Midnight Rooftop")) });
    flow
}

/// The page on its playground, worked a frame at a time.
struct Hand<'a, 'b> {
    run: &'a mut Run<'b>,
    out: &'a Path,
    n: usize,
}

impl Hand<'_, '_> {
    fn rest(&mut self, frames: usize) -> anyhow::Result<()> {
        (0..frames).try_for_each(|_| self.run.frame(Vec::new(), false).map(|_| ()))
    }

    fn picture(&mut self, name: &str) -> anyhow::Result<()> {
        self.n += 1;
        let path = self.out.join(format!("b1239-film-{}-{name}.png", self.n));
        if let Some(image) = self.run.frame(Vec::new(), true)? {
            save_png(&path, &image)?;
            println!("{}", path.display());
        }
        Ok(())
    }

    fn at(&self, label: &str) -> anyhow::Result<Rect> {
        widgets::control(&self.run.ctx, label).map(|c| c.0).with_context(|| format!("{label} is not on the page")) // i18n: not shown (a tool's message)
    }

    /// The left end of the block `n` of the stack `stack`, where none of its values is.
    fn block(&mut self, stack: usize, n: usize) -> anyhow::Result<Pos2> {
        let id = self.run.app.automation_mut().play.block_id(stack, n);
        let r = id.and_then(|id| self.run.ctx.read_response(id)).context("the block is not on the page")?.rect; // i18n: not shown (a tool's message)
        Ok(pos2(r.left() + 20.0, r.center().y))
    }

    fn button(&mut self, at: Pos2, pressed: bool) -> anyhow::Result<()> {
        self.run.frame(vec![Event::PointerMoved(at), Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() }], false).map(|_| ())
    }

    fn click(&mut self, at: Pos2) -> anyhow::Result<()> {
        self.rest(1)?;
        self.button(at, true)?;
        self.button(at, false)?;
        self.rest(50)
    }

    fn press(&mut self, at: Pos2, button: egui::PointerButton, modifiers: egui::Modifiers) -> anyhow::Result<()> {
        for pressed in [true, false] {
            self.run.frame(vec![Event::PointerMoved(at), Event::PointerButton { pos: at, button, pressed, modifiers }], false)?;
        }
        self.rest(50)
    }

    fn menu(&mut self, at: Pos2) -> anyhow::Result<()> {
        self.press(at, egui::PointerButton::Secondary, Default::default())
    }

    /// A block searched in the palette, then pressed.
    fn pick(&mut self, label: &str) -> anyhow::Result<()> {
        let modifiers = egui::Modifiers { ctrl: true, command: true, ..Default::default() };
        self.run.frame(vec![Event::Key { key: Key::F, physical_key: None, pressed: true, repeat: false, modifiers }], false)?;
        self.rest(20)?;
        self.run.frame(vec![Event::Text(label.into())], false)?;
        self.rest(20)?;
        self.click(self.at(label)?.center())
    }

    /// What is at `from` taken to `to` and held there; each frame's length, in milliseconds.
    fn hold(&mut self, from: Pos2, to: Pos2, frames: usize) -> anyhow::Result<Vec<f64>> {
        self.run.frame(vec![Event::PointerMoved(from)], false)?;
        self.button(from, true)?;
        let mut took = Vec::new();
        for i in 1..=frames {
            let begun = std::time::Instant::now();
            self.run.frame(vec![Event::PointerMoved(from + (to - from) * (i as f32 / frames as f32))], false)?;
            took.push(begun.elapsed().as_secs_f64() * 1e3);
        }
        Ok(took)
    }

    fn key(&mut self, key: Key) -> anyhow::Result<()> {
        for pressed in [true, false] {
            self.run.frame(vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Default::default() }], false)?;
        }
        self.rest(50)
    }
}

/// `--only b1239-live`: see the top. Nothing of it is seen, heard or sent: the flow turns a switch of its own.
pub(super) fn live(gpu: &mut Offscreen, out: &Path, settings: &Settings, scale: f32, size: Vec2, scenarios: &[Scenario]) -> anyhow::Result<()> {
    let sc = scenarios.iter().find(|s| s.name == "b1239-play-empty").context("the playground's scene")?;
    let store = out.join("b1239-live.sqlite3");
    let _ = std::fs::remove_file(&store);
    let mut n = 0;
    for again in [false, true] {
        let ctl = Controller::new(settings.clone());
        before(&ctl, sc);
        ctl.set_snapshot(sc.snapshot.clone());
        let account = sc.snapshot.automations.account.clone().unwrap_or_default();
        ctl.flows_live_stand_in(&account, &store).map_err(anyhow::Error::msg)?;
        let mut run = Run::new(gpu, std::sync::Arc::new(Local::new(ctl.clone())), scale);
        run.size = size;
        super::launcher::stand_in(&run.ctx, &mut run.app, (*sc.snapshot.launcher).clone());
        run.app.set_page(Page::Automation, 0.0);
        let mut hand = Hand { run: &mut run, out, n };
        hand.rest(90)?;
        if again {
            hand.picture("live-opened-again")?;
            let state = ctl.view().automations.clone();
            println!("opened again: {:?}, running {:?}", state.ran.iter().map(|r| &r.went).collect::<Vec<_>>(), state.running); // i18n: not shown (a tool's message)
            return Ok(());
        }
        hand.click(hand.at("When")?.center())?;
        hand.pick("I press Run")?;
        hand.click(hand.at("Then")?.center())?;
        hand.click(hand.at("Repeat a number of times")?.center())?;
        hand.picture("live-how-often")?;
        hand.key(Key::Escape)?;
        hand.click(hand.at("Put a block here")?.center())?;
        hand.pick("Turn a switch of mine")?;
        hand.run.frame(vec![Event::Text("Lamp".into())], false)?;
        hand.rest(20)?;
        hand.picture("live-name")?;
        hand.key(Key::Escape)?;
        hand.rest(90)?;
        hand.picture("live-made")?;
        let told = |what: &str| {
            let state = ctl.view().automations.clone();
            println!("{what}: {:?}, running {:?}, switches {:?}", state.ran.iter().map(|r| &r.went).collect::<Vec<_>>(), state.running, state.switches); // i18n: not shown (a tool's message)
        };
        told("made"); // i18n: not shown (a tool's message)
        hand.click(hand.at("Run")?.center())?;
        hand.picture("live-runs")?;
        told("runs"); // i18n: not shown (a tool's message)
        hand.rest(300)?;
        hand.picture("live-ran")?;
        told("ran"); // i18n: not shown (a tool's message)
        hand.click(hand.at("Run")?.center())?;
        hand.click(hand.at("Stop")?.center())?;
        hand.picture("live-stopped")?;
        told("stopped"); // i18n: not shown (a tool's message)
        hand.click(hand.at("Run")?.center())?;
        told("closed now"); // i18n: not shown (a tool's message)
        n = hand.n;
        drop(run);
        ctl.flows_live_closed();
    }
    Ok(())
}

/// `--only b1239-film-mine`: see the top.
fn film_mine(hand: &mut Hand) -> anyhow::Result<()> {
    let first = hand.block(0, 0)?;
    hand.click(first)?;
    let second = hand.block(0, 1)?;
    hand.press(second, egui::PointerButton::Primary, egui::Modifiers::SHIFT)?;
    hand.picture("mine-chosen")?;
    hand.menu(first)?;
    hand.picture("mine-menu")?;
    hand.click(hand.at("Make one block of these")?.center())?;
    hand.picture("mine-made")?;
    hand.key(Key::Escape)?;
    hand.click(hand.at("Then")?.center())?;
    hand.picture("mine-palette")?;
    let from = hand.block(0, 0)?;
    hand.menu(from)?;
    hand.click(hand.at("See its blocks")?.center())?;
    hand.picture("mine-open")?;
    let from = hand.at("Take a picture")?.center();
    hand.click(from)?;
    hand.key(Key::Escape)?;
    hand.picture("mine-changed")?;
    let from = hand.at("My block 1")?.center();
    hand.menu(from)?;
    hand.click(hand.at("Remove…")?.center())?;
    hand.picture("mine-asked")
}

/// `--only b1239-pads`: see the top. The device is made up.
pub(super) fn pads(gpu: &mut Offscreen, out: &Path, settings: &Settings, scale: f32, size: Vec2, scenarios: &[Scenario]) -> anyhow::Result<()> {
    let sc = scenarios.iter().find(|s| s.name == "b1239-play-empty").context("the playground's scene")?;
    let ctl = Controller::new(settings.clone());
    before(&ctl, sc);
    ctl.midi_stand_in(&["Launch Pads"], &[]);
    ctl.set_snapshot(sc.snapshot.clone());
    let store = out.join("b1239-pads.sqlite3");
    let _ = std::fs::remove_file(&store);
    ctl.flows_live_stand_in(&sc.snapshot.automations.account.clone().unwrap_or_default(), &store).map_err(anyhow::Error::msg)?;
    let mut run = Run::new(gpu, std::sync::Arc::new(Local::new(ctl.clone())), scale);
    run.size = size;
    super::launcher::stand_in(&run.ctx, &mut run.app, (*sc.snapshot.launcher).clone());
    run.app.set_page(Page::Automation, 0.0);
    let mut hand = Hand { run: &mut run, out, n: 0 };
    hand.rest(90)?;
    for (word, block, name) in [("MIDI", orbiters_i18n::tr("A MIDI pad or knob"), "midi"), ("VRChat", orbiters_i18n::tr("Close VRChat"), "close")] {
        let modifiers = egui::Modifiers { ctrl: true, command: true, ..Default::default() };
        hand.run.frame(vec![Event::Key { key: Key::F, physical_key: None, pressed: true, repeat: false, modifiers }], false)?;
        hand.rest(20)?;
        hand.run.frame(vec![Event::Text(word.into())], false)?;
        hand.rest(40)?;
        hand.picture(&format!("{name}-found"))?;
        hand.click(hand.at(block)?.center())?;
        hand.picture(&format!("{name}-put"))?;
        hand.key(Key::Escape)?;
        hand.rest(60)?;
    }
    hand.picture("pads-made")?;
    drop(run);
    ctl.flows_live_closed();
    Ok(())
}

/// `--only b1239-film` and `--only b1239-pace`: see the top.
pub(super) fn film(gpu: &mut Offscreen, out: &Path, settings: &Settings, scale: f32, size: Vec2, scenarios: &[Scenario], only: &str) -> anyhow::Result<()> {
    let pace = only == "b1239-pace";
    let sc = scenarios.iter().find(|s| s.name == if pace { "b1239-play-many" } else { "b1239-play-simple" }).context("the playground's scene")?;
    let ctl = Controller::new(settings.clone());
    before(&ctl, sc);
    ctl.set_snapshot(sc.snapshot.clone());
    let mut run = Run::new(gpu, std::sync::Arc::new(Local::new(ctl.clone())), scale);
    (run.size, run.pace) = (size, Duration::ZERO);
    super::launcher::stand_in(&run.ctx, &mut run.app, (*sc.snapshot.launcher).clone());
    run.app.set_page(Page::Automation, 0.0);
    run.stepped = Some(run.time());
    let mut hand = Hand { run: &mut run, out, n: 0 };
    hand.rest(120)?;
    if pace {
        let says = |what: &str, mut ms: Vec<f64>| {
            let longest = (0..ms.len()).max_by(|a, b| ms[*a].total_cmp(&ms[*b])).unwrap_or_default();
            ms.sort_by(f64::total_cmp);
            println!("{what}: {} frames, median {:.2} ms, 95 % under {:.2} ms, longest {:.2} ms (frame {longest})", ms.len(), ms[ms.len() / 2], ms[ms.len() * 95 / 100], ms[ms.len() - 1]); // i18n: not shown (a tool's message)
        };
        let still = size.to_pos2() - vec2(30.0, 120.0);
        says("at rest", hand.hold(still, still, 300)?); // i18n: not shown (a tool's message)
        hand.button(still, false)?;
        hand.rest(30)?;
        let from = hand.block(0, 0)?;
        says("a block dragged", hand.hold(from, from + vec2(420.0, 200.0), 300)?); // i18n: not shown (a tool's message)
        hand.key(Key::Escape)?;
        hand.button(from, false)?;
        hand.rest(30)?;
        says("a block dragged again", hand.hold(from, from + vec2(420.0, 200.0), 300)?); // i18n: not shown (a tool's message)
        hand.key(Key::Escape)?;
        hand.button(from, false)?;
        hand.rest(30)?;
        says("the surface dragged", hand.hold(still, still - vec2(500.0, 250.0), 300)?); // i18n: not shown (a tool's message)
        hand.button(still, false)?;
        return hand.picture("many");
    }
    if only == "b1239-film-mine" {
        return film_mine(&mut hand);
    }
    // A value's card.
    let step = hand.block(0, 1)?;
    hand.click(step)?;
    hand.key(Key::Enter)?;
    hand.picture("value")?;
    hand.key(Key::Escape)?;
    // From the palette, over the place between two steps, then let go.
    hand.click(hand.at("Then")?.center())?;
    let from = hand.at("Repeat a number of times")?.center();
    let to = hand.block(0, 1)? + vec2(60.0, 0.0);
    hand.hold(from, to, 24)?;
    hand.rest(20)?;
    hand.picture("held")?;
    hand.button(to, false)?;
    hand.rest(60)?;
    hand.picture("dropped")?;
    hand.key(Key::Escape)?;
    hand.picture("waits")?;
    // A step into the repeat.
    let from = hand.block(0, 2)?;
    let to = hand.at("Put a block here")?.center() + vec2(40.0, 0.0);
    hand.hold(from, to, 24)?;
    hand.rest(20)?;
    hand.picture("into")?;
    hand.button(to, false)?;
    hand.rest(60)?;
    hand.picture("inside")?;
    // Over the palette: away with it.
    let from = hand.block(1, 0)?;
    let to = hand.at("Repeat while…")?.center();
    hand.hold(from, to, 24)?;
    hand.rest(20)?;
    hand.picture("away")?;
    hand.key(Key::Escape)?;
    hand.button(to, false)?;
    hand.rest(30)?;
    hand.click(hand.at("Show the blocks’ pictures alone")?.center())?;
    hand.picture("folded")
}
