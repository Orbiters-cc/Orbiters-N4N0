//! Batch 1239, the Automation page's playground. The scenes at rest (appended to the list): `b1239-play-empty`, `-simple`, `-loops`, `-many`.
//!
//! `--only b1239-film`: worked by a pointer, a frame at a time, a picture at each stop: a value's card, a block in the hand over a stack and
//! what it became, the palette searched and folded, a block about to be removed. `--only b1239-pace`: how long a frame takes with twenty
//! flows, at rest, while a stack is dragged and while the surface is. `--only b1239-live`: the page with the engine behind it and a store
//! of its own: a flow made by the pointer, run, stopped, and the program closed in the middle of a repeat.

use super::*;
use crate::automations_view::Running;
use egui::Key;
use orbiters_n4n0_core::automations::{Condition, Person, Why};
use crate::pages::automation::travel::found;
use orbiters_n4n0_core::flows::also::Hook;
use orbiters_n4n0_core::flows::document::{Document, Refused};
use orbiters_n4n0_core::flows::osc::{Arg, Ear, Heard, Mouth};
use orbiters_n4n0_core::flows::walk::How;
use orbiters_n4n0_core::flows::{Check, Clock, Flow, Goes, Last, More, Music, Sound, Start, Step, Turn, Went, Who};
use orbiters_n4n0_core::watches::When;

const SCENES: [&str; 9] = ["b1239-play-empty", "b1239-play-simple", "b1239-play-loops", "b1239-play-many", "b1239-file-out", "b1239-file-in", "b1239-play-osc", "b1239-osc-start", "b1239-osc-step"];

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
            name: "Waiting for Kira".into(),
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
    let mut hears = with(osc(&empty));
    hears.automations.deaf = vec![(9020, crate::osc_routes_view::State::Taken { port: 9020, program: Some("Mixer".into()), free: Some(9021) })];
    for (name, snapshot) in SCENES.into_iter().zip([empty.clone(), with(simple(&empty)), looping, many, with(simple(&empty)), with(simple(&empty)), hears.clone(), hears.clone(), hears]) {
        scenarios.push(scene(name, snapshot));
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
    if f == 40 && sc.name == "b1239-file-out" {
        app.automation_mut().files.out(origin, &travels(&sc.snapshot));
    }
    if f == 40 && sc.name.starts_with("b1239-osc-") {
        let all = osc(&sc.snapshot);
        let (n, block) = if sc.name == "b1239-osc-start" { (1, None) } else { (0, Some((false, 1))) };
        app.automation_mut().stage(origin, Some(all[n].clone())).stage(block, false);
    }
    if f == 40 && sc.name == "b1239-file-in" {
        let account = sc.snapshot.automations.account.clone().unwrap_or_default();
        let doc = Document::of(&[travels(&sc.snapshot), simple(&sc.snapshot).remove(2)], "Karaoke night", "en", "0.3.18").map(|d| d.0).map_err(|_| Refused::NotOne);
        app.automation_mut().files.stage(origin, vec![found("karaoke.automation".into(), doc, &account), found("holiday.automation".into(), Err(Refused::NotOne), &account)]);
    }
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
        hand.click(hand.at("I press Run")?.center())?;
        hand.click(hand.at("Then")?.center())?;
        hand.click(hand.at("Repeat a number of times")?.center())?;
        hand.picture("live-how-often")?;
        hand.key(Key::Escape)?;
        hand.click(hand.at("Put a block here")?.center())?;
        hand.click(hand.at("Turn a switch of mine")?.center())?;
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

/// `--only b1239-film` and `--only b1239-pace`: see the top.
pub(super) fn film(gpu: &mut Offscreen, out: &Path, settings: &Settings, scale: f32, size: Vec2, scenarios: &[Scenario], pace: bool) -> anyhow::Result<()> {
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
            ms.sort_by(f64::total_cmp);
            println!("{what}: {} frames, median {:.2} ms, 95 % under {:.2} ms, longest {:.2} ms", ms.len(), ms[ms.len() / 2], ms[ms.len() * 95 / 100], ms[ms.len() - 1]); // i18n: not shown (a tool's message)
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
        says("the surface dragged", hand.hold(still, still - vec2(500.0, 250.0), 300)?); // i18n: not shown (a tool's message)
        hand.button(still, false)?;
        return hand.picture("many");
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
    let from = hand.block(0, 1)?;
    let to = hand.at("Put a block here")?.center() + vec2(40.0, 0.0);
    hand.hold(from, to, 24)?;
    hand.rest(20)?;
    hand.picture("into")?;
    hand.button(to, false)?;
    hand.rest(60)?;
    hand.picture("inside")?;
    // Over the palette: away with it.
    let from = hand.block(1, 0)?;
    let to = hand.at("Take a picture").or_else(|_| hand.at("Then"))?.center();
    hand.hold(from, to, 24)?;
    hand.rest(20)?;
    hand.picture("away")?;
    hand.key(Key::Escape)?;
    hand.button(to, false)?;
    hand.rest(30)?;
    hand.click(hand.at("Show the blocks’ pictures alone")?.center())?;
    hand.picture("folded")
}
