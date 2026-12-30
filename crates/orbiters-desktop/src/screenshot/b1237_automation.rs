//! Batch 1237, the Automation page (appended to the scenario list), signed in as `b1215-automation` is:
//! - `b1237-automation-empty`, `-list`, `-wrong`: nothing yet; flows, a rule and alerts in one list; one that failed, one that turned itself off,
//!   one of a newer version and two questions that wait;
//! - `b1237-editor-new`, `-who`, `-does`, `-check`, `-time`, `-words`, `-whole`, `-ran`, `-tried`: the editor from its first question to what a flow did;
//! - `b1237-automation-more`: what the second part starts by, one just deleted; `b1237-editor-checks`, `-anyone`, `-mine`, `-world`, `-avatar`, `-kind`,
//!   `-group`, `-press`: its blocks;
//! - `b1237-automation-third`: what the third part does; `b1237-editor-parameter`, `-sets`, `-switch`, `-state`, `-music`, `-otherwise`: its blocks;
//! - `b1237-vrcnext`, `-waits`, `-undo`, `-both`, `-strange`, `-listed`: the VRCNext tab closed, open with moves that wait, with what moved, with one that is
//!   on in both, with a file not known here; and the list of flows meanwhile;
//! - `b1237-osc`, `-first`, `-wrong`, `-brought`: the OSC tab with a route opened, with none yet, with what can go wrong, with a file just brought;
//!   `b1237-route-from`, `-devices`, `-change`, `-to`: a route's editor;
//! - `b1237-chatgpt`, `-first`, `-away`: the ChatGPT tab with flows it may press, with none yet, and out of reach with a question that waits;
//!   `b1237-asked`, `-kinds`, `-event`, `-idea`, `-update`: the editor's blocks for it;
//! - `b1237-automation-pads`: a pad's flow whose device is gone, and two questions; `b1237-editor-pad`, `-steps`, `-discord`, `-hook`, `-until`, `-bio`,
//!   `-bring`: the last blocks;
//! - `b1237-osc-more`: routes of a MIDI device, of lights and over a connection; `b1237-route-knob`, `-lights`, `-network`, `-universe`, `-wire`, `-note`:
//!   their ends in the editor;
//! - `b1237-automation-home`, `-tools`: Home's tile and the card in All tools; `b1247-automation-listens`: the microphone open for a flow's phrases.
//!
//! `--only b1237-morphs`: what happens at three presses (the editor opening, a start chosen, a block opened and another folded), eight pictures of each,
//! then the same with Reduce motion.

use super::*;
use crate::automations_view::{Ask, Choices, Moving, Ours, Own, Reads, Theirs, Tried, Vrcnext};
use orbiters_core::launcher::{InstanceAccess, Status};
use orbiters_i18n::{tr, tr_ctx};
use orbiters_n4n0_core::automations::{Condition, Person, SetBy, Why};
use orbiters_n4n0_core::flows::asked::{Event, Takes};
use orbiters_n4n0_core::flows::also::{Dial, Hook};
use orbiters_n4n0_core::routes::midi::What;
use orbiters_n4n0_core::flows::moves::{Hold, Stage, Way};
use orbiters_n4n0_core::flows::{Check, Clock, Flow, Goes, Kind, Last, More, Music, Parameter, Ran, Sound, Start, Step, Turn, Went, Who};
use orbiters_n4n0_core::watches::When;

const EDITOR: [&str; 30] = ["b1237-editor-pad", "b1237-editor-steps", "b1237-editor-discord", "b1237-editor-hook", "b1237-editor-until", "b1237-editor-bio", "b1237-editor-bring", "b1237-editor-parameter", "b1237-editor-sets", "b1237-editor-switch", "b1237-editor-state", "b1237-editor-music", "b1237-editor-otherwise", "b1237-editor-checks", "b1237-editor-anyone", "b1237-editor-mine", "b1237-editor-world", "b1237-editor-avatar", "b1237-editor-kind", "b1237-editor-group", "b1237-editor-press", "b1237-editor-new", "b1237-editor-who", "b1237-editor-does", "b1237-editor-check", "b1237-editor-time", "b1237-editor-words", "b1237-editor-whole", "b1237-editor-ran", "b1237-editor-tried"];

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

fn world(id: &str, name: &str) -> Person {
    Person::new(id, name)
}

/// What the third part adds: the avatar, the music, waits, switches, "or" and "otherwise".
fn third(s: &crate::state::Snapshot) -> Vec<Flow> {
    let party = |on| Check::More(More::Switch { name: "Party".into(), on });
    let sets = |name: &str, on: bool| Step::Parameter { name: name.into(), to: if on { 1_000 } else { 0 }, turn: true };
    vec![
        Flow {
            only_if: vec![Check::Clock(Clock::Between { from: 20 * 60, to: 120 }), party(true).joined(true)],
            otherwise: vec![Step::Sound { sound: Sound::Boop }],
            last: Some(Last { at: now() - 700, went: Went::Otherwise { why: Why::Switch { name: "Party".into(), on: false } } }),
            ran: 6,
            ..kept(s, 1, Start::Someone { who: Who::Favourites, comes: true }, vec![sets("Wave", true), Step::Wait { seconds: 5 }, sets("Wave", false)])
        },
        kept(s, 2, Start::Parameter { name: "MuteSelf".into(), is: Goes::On }, vec![Step::Music { music: Music::Play }]),
        Flow { rest: 3_600, ..kept(s, 3, Start::World, vec![Step::Wait { seconds: 300 }, Step::Picture]) },
        kept(s, 4, Start::At { minute: 23 * 60, days: Vec::new() }, vec![Step::Avatar { avatar: world("avtr_2", "Orbit") }, Step::Switch { name: "Party".into(), turn: Turn::Off }]),
    ]
}

/// What the second part adds: where the person is, who comes and goes, what they press.
fn more(s: &crate::state::Snapshot) -> Vec<Flow> {
    let p = people(s);
    let says = |text: &str| Step::Tell { text: text.into() };
    vec![
        Flow { rest: 900, last: Some(Last { at: now() - 5_400, went: Went::Done }), ran: 3, ..kept(s, 1, Start::Someone { who: named(&[&p[1]]), comes: false }, vec![tell()]) },
        Flow { only_if: vec![Check::More(More::Access { any_of: vec![InstanceAccess::Public, InstanceAccess::FriendsPlus] })], ..kept(s, 2, Start::World, vec![says("{people} people in {world}")]) },
        Flow { last: Some(Last { at: now() - 90, went: Went::Done }), ran: 21, ..kept(s, 3, Start::Press, vec![Step::Status { status: Status::Busy }, says("Do not disturb is on")]) },
        Flow { only_if: vec![Check::More(More::Favourite { group: None, not: true }), Check::More(More::Avatar { avatars: vec![world("avtr_1", "Rex of the Rooftops")], not: false })], ..kept(s, 4, Start::Invited { who: Who::Anyone }, vec![tell(), Step::Sound { sound: Sound::Play }]) },
        Flow { ran: 2, last: Some(Last { at: now() - 200_000, went: Went::Done }), ..kept(s, 5, Start::MyStatus { to: Some(Status::AskMe) }, vec![Step::Sound { sound: Sound::Notice }]) },
    ]
}

const VRCNEXT: [&str; 6] = ["b1237-vrcnext", "b1237-vrcnext-waits", "b1237-vrcnext-undo", "b1237-vrcnext-both", "b1237-vrcnext-strange", "b1237-vrcnext-listed"];

/// The flows of a person who has some in VRCNext too.
fn vrcnext(s: &crate::state::Snapshot, name: &str) -> crate::state::Snapshot {
    let mut s = s.clone();
    s.automations.rules.clear();
    s.friend_watch.watches.clear();
    let p = people(&s);
    let party = |turn| Step::Switch { name: "Party".into(), turn };
    s.automations.flows = vec![
        kept(&s, 1, friend(named(&[&p[0]]), When::WithMe), vec![tell()]),
        kept(&s, 2, Start::At { minute: 23 * 60, days: Vec::new() }, vec![Step::Status { status: Status::AskMe }, party(Turn::Off)]),
        kept(&s, 3, Start::Parameter { name: "Wave".into(), is: Goes::On }, vec![Step::Picture]),
        Flow { on: false, ..kept(&s, 4, Start::Press, vec![party(Turn::On)]) },
    ];
    let theirs = |id: &str, name: &str, flows: Vec<Flow>, not: &[&'static str]| Theirs { id: id.into(), name: name.into(), on: true, flows, not: not.iter().map(|n| tr(n).to_string()).collect(), asks: false, loose: false, shared: Vec::new() };
    let of = |start, steps| Flow::new(start, steps);
    let mut book = vec![
        theirs("flow_a", "Say hello", vec![of(Start::Someone { who: Who::Everyone, comes: true }, vec![Step::Tell { text: "{friend} is here".into() }])], &[]),
        Theirs { asks: true, ..theirs("flow_b", "Let them in", vec![of(Start::InviteRequest { who: Who::Favourites }, vec![Step::Invite])], &[]) },
        theirs("flow_c", "Movie night", vec![of(Start::World, vec![tell()]), of(Start::At { minute: 1_200, days: vec![4] }, vec![Step::Status { status: Status::JoinMe }])], &[]),
        theirs("flow_d", "Training", Vec::new(), &["Heart rate", "Turn a part of VRCNext on or off"]),
    ];
    let ours = |id, not: &[&'static str], shared: &[&str]| Ours { own: Own::Flow(id), not: not.iter().map(|n| tr(n).to_string()).collect(), full: None, shared: shared.iter().map(|n| n.to_string()).collect() };
    let moving = |id, way, stage, name: &str, ago, theirs: &str, ours: &[u64]| Moving { id, way, stage, name: name.into(), at: now() - ago, theirs: theirs.into(), ours: ours.to_vec(), hold: (stage == Stage::Waiting).then_some(Hold::Open) };
    let mut open = false;
    let mut file = Reads::Known;
    s.automations.moves = match name {
        "b1237-vrcnext-waits" | "b1237-vrcnext-listed" => {
            open = true;
            book.remove(1);
            vec![moving(1, Way::Here, Stage::Waiting, "Say hello", 20, "flow_a", &[]), moving(2, Way::There, Stage::Waiting, "", 5, "flow_x", &[1])]
        }
        "b1237-vrcnext-undo" => {
            book.truncate(1);
            vec![moving(1, Way::Here, Stage::Done, "Good night", 90, "flow_y", &[2]), moving(2, Way::There, Stage::Done, "Tell me when a world changes", 7_300, "flow_z", &[9])]
        }
        "b1237-vrcnext-both" => {
            s.automations.flows[1].on = false;
            book[0] = theirs("flow_a", "Good night", vec![Flow::new(Start::At { minute: 23 * 60, days: Vec::new() }, vec![Step::Status { status: Status::AskMe }, party(Turn::Off)])], &[]);
            vec![moving(1, Way::Here, Stage::Both, "Good night", 90, "flow_a", &[2])]
        }
        "b1237-vrcnext-strange" => {
            file = Reads::Strange;
            Vec::new()
        }
        _ => {
            book.remove(1);
            Vec::new()
        }
    };
    let mut ours = vec![ours(1, &[], &[]), ours(2, &[], &["Party"]), ours(3, &["Take a picture"], &[]), ours(4, &[], &["Party"])];
    if book.len() == 4 {
        ours.iter_mut().filter(|o| o.not.is_empty()).for_each(|o| o.full = Some(tr("VRCNext holds 4 flows: move or delete one there first").into()));
    }
    s.automations.vrcnext = Some(Vrcnext { file, open, theirs: book, ours });
    s
}

const OSC: [&str; 17] = ["b1237-osc-more", "b1237-route-knob", "b1237-route-lights", "b1237-route-network", "b1237-route-universe", "b1237-route-wire", "b1237-route-note", "b1237-osc", "b1237-osc-first", "b1237-osc-wrong", "b1237-osc-brought", "b1237-route-from", "b1237-route-devices", "b1237-route-change", "b1237-route-to", "b1237-osc-kept", "b1237-route-stops"];

const PADS: &str = "Launch Pads";

/// The routes of `name`'s scene, made up.
fn osc(list: &Snapshot, name: &str) -> Snapshot {
    use crate::osc_routes_view::{Brought, Devices, Shown, State};
    use orbiters_n4n0_core::routes::engine::{Live, Value};
    use orbiters_n4n0_core::routes::{bring::Left, midi, As, Change, From, How, No, Place, Reach, Route, Scale, To, Wire};
    let mut s = list.clone();
    let port = |port| From::Port { port, others: false, only: None };
    let runs = State::Runs { beside: None };
    let route = |id, name: &str, from, only: &str, to: Vec<(Place, &str)>| Route {
        id,
        name: name.into(),
        on: true,
        only: only.into(),
        to: to.into_iter().map(|(place, path)| To { place, path: path.into() }).collect(),
        ..Route::new(from, Place::Avatar)
    };
    let mut lights = route(1, "Face tracking to Stage Lights", From::Avatar, "FaceTracking/*", vec![(Place::Port { port: 9010 }, "/face/*")]);
    lights.change = Change { scale: Some(Scale { from: [0.0, 1.0], to: [0.0, 255.0] }), changed: true, send_as: As::Whole, ..Change::default() };
    let music = route(2, "Music level", port(9020), "/level", vec![(Place::Avatar, "AudioLevel")]);
    let pad = Route { on: false, ..route(3, "Pad knob 3", port(9021), "/knob/3", vec![(Place::Avatar, "Hue")]) };
    let shown = |route: Route, state: State| Shown { route, state };
    let value = |address: &str, came: &str, to: &str, went: &str| Value { address: format!("/avatar/parameters/FaceTracking/{address}"), came: came.into(), to: to.into(), went: went.into() };
    s.osc_routes_live = vec![
        Live { id: 1, count: 40_212, rate: 96, values: vec![value("JawOpen", "0.42", "/face/JawOpen", "107"), value("SmileLeft", "0.88", "/face/SmileLeft", "224"), value("SmileRight", "0.85", "/face/SmileRight", "217"), value("EyeLidLeft", "0.75", "/face/EyeLidLeft", "191")], more: 0, waits: false },
        Live { id: 2, count: 9_100, rate: 45, values: Vec::new(), more: 0, waits: false },
    ];
    s.osc_routes.routes = match name {
        "b1237-osc-first" => Vec::new(),
        "b1237-osc-more" | "b1237-route-knob" | "b1237-route-lights" | "b1237-route-network" | "b1237-route-universe" | "b1237-route-wire" | "b1237-route-note" => {
            let moved = midi::Moved { channel: 1, what: midi::What::Control(7), value: 64 };
            s.osc_routes.devices = Some(Devices { here: true, ins: vec![PADS.into()], outs: vec![PADS.into(), "Desk Synth".into()], moved: Some((PADS.into(), moved, 1)) });
            let scale = |a, b| Change { scale: Some(Scale { from: [0.0, a], to: [0.0, b] }), ..Change::default() };
            let knob = Route { change: scale(127.0, 1.0), ..route(1, "", From::Midi { name: PADS.into() }, "1/control/7", vec![(Place::Avatar, "Hue")]) };
            let lamp = Route { change: scale(1.0, 255.0), ..route(2, "Glow to the lamp", From::Avatar, "Glow", vec![(Place::Lights { how: How::Sacn, universe: 1, to: Reach::Here }, "12")]) };
            let desk = Route { change: scale(255.0, 1.0), ..route(3, "", From::Lights { how: How::ArtNet, universe: 1, others: false }, "4", vec![(Place::Avatar, "Glow")]) };
            let wire = Wire { to: Some(std::net::Ipv4Addr::LOCALHOST), port: 3032, slip: false, others: false };
            let console = route(4, "Console cues", From::Wire(wire), "/cue/*", vec![(Place::Port { port: 9010 }, "")]);
            let note = Route { change: scale(1.0, 127.0), ..route(5, "", From::Avatar, "Wave", vec![(Place::Midi { name: "Desk Synth".into() }, "1/note/60")]) };
            s.osc_routes_live = vec![
                Live { id: 1, count: 912, rate: 24, values: vec![Value { address: "/midi/1/control/7".into(), came: "64".into(), to: "/avatar/parameters/Hue".into(), went: "0.504".into() }], more: 0, waits: false },
                Live { id: 2, count: 3, rate: 0, values: Vec::new(), more: 0, waits: false },
                Live { id: 4, count: 0, rate: 0, values: Vec::new(), more: 0, waits: true },
            ];
            vec![shown(knob, runs.clone()), shown(lamp, runs.clone()), shown(desk, runs.clone()), shown(console, runs.clone()), shown(note, State::Device { name: "Desk Synth".into(), held: false })]
        }
        "b1237-osc-wrong" => {
            s.osc_routes.newer = vec![(9, String::new())];
            vec![
                shown(Route { name: String::new(), ..music.clone() }, State::Runs { beside: Some("LightDesk".into()) }),
                shown(route(4, "Tablet mixer", port(9001), "", vec![(Place::Avatar, "")]), State::Taken { port: 9001, program: Some("VRCMixer".into()), free: Some(9002) }),
                shown(route(5, "Knobs and back", port(9010), "", vec![(Place::Port { port: 9020 }, "")]), State::Not(No::Circle { with: vec!["Music level".into()] })),
                shown(Route { on: false, circled: true, ..route(6, "Synth", port(9030), "", vec![(Place::Port { port: 9031 }, "")]) }, State::Off),
                shown(Route { muted: true, ..route(7, "Two lamps", port(9040), "/dim", vec![(Place::Port { port: 9041 }, "/a/dim"), (Place::Device { ip: std::net::Ipv4Addr::new(192, 168, 1, 40), port: 7000 }, "/b/dim")]) }, runs.clone()),
            ]
        }
        // Kept on by the person, before and after.
        "b1237-osc-kept" | "b1237-route-stops" => {
            let synth = route(6, "Synth", port(9030), "", vec![(Place::Port { port: 9031 }, "")]);
            s.osc_routes_live.push(Live { id: 6, count: 700, rate: 10, values: Vec::new(), more: 0, waits: false });
            let stopped = Route { id: 8, name: "Mixer".into(), on: false, circled: true, ..synth.clone() };
            vec![shown(Route { stays_on: true, ..synth }, runs.clone()), shown(stopped, State::Off), shown(music, runs.clone())]
        }
        "b1237-route-to" => {
            lights.to.push(To { place: Place::Device { ip: std::net::Ipv4Addr::new(192, 168, 1, 40), port: 7000 }, path: "/show/*".into() });
            vec![shown(lights, runs.clone()), shown(music, runs.clone())]
        }
        _ => vec![shown(lights, runs.clone()), shown(music, runs.clone()), shown(pad, State::Off)],
    };
    if name == "b1237-osc-wrong" {
        s.osc_routes_live = vec![Live { id: 7, count: 300, rate: 12, values: Vec::new(), more: 0, waits: false }];
    }
    if name == "b1237-osc-brought" {
        s.osc_routes.brought = Some(Brought { added: 6, left: vec![("Desk pads".into(), Left::Script), ("Lasers".into(), Left::NotOsc)], closed: vec!["Tablet mixer".into()], problem: None });
    }
    s
}

const CHATGPT: [&str; 8] = ["b1237-chatgpt", "b1237-chatgpt-first", "b1237-chatgpt-away", "b1237-asked", "b1237-asked-kinds", "b1237-asked-event", "b1237-asked-idea", "b1237-asked-update"];

/// The flows ChatGPT may press in `name`'s scene, made up.
fn chatgpt(list: &Snapshot, name: &str) -> Snapshot {
    let mut s = list.clone();
    let p = people(&s);
    let asked = |name: &str, takes| Start::Asked { name: name.into(), takes };
    s.automations.chatgpt.allowed = true;
    s.automations.chatgpt.on = name != "b1237-chatgpt-first";
    s.automations.chatgpt.connected = name != "b1237-chatgpt-away";
    let board = |id: &str, name: &str| Person::new(id, name);
    s.automations.chatgpt.choices = Some(Choices {
        boards: vec![board("b1", "Event ideas"), board("b2", "Avatar wishes"), board("b3", "Rooftop crew")],
        commissions: vec![board("c1", "Winter coat for Orbit"), board("c2", "Portrait of Nova")],
        communities: vec![board("discord/1", "Rooftop crew"), board("discord/2", "Late Night Orbit"), board("vrchat/3", "Rooftop crew")],
    });
    if name != "b1237-chatgpt-first" {
        s.automations.flows.extend([
            Flow { ran: 9, last: Some(Last { at: now() - 400, went: Went::Done }), ..kept(&s, 11, asked("My status", Some(Takes::Status)), vec![Step::StatusAsked]) },
            Flow { ran: 2, last: Some(Last { at: now() - 9_000, went: Went::Unanswered }), ..kept(&s, 12, asked("Invite a friend", Some(Takes::Friend)), vec![Step::Invite]) },
            kept(&s, 13, asked("Good night", None), vec![Step::Status { status: Status::Busy }, Step::Music { music: Music::Pause }]),
            Flow { on: false, ..kept(&s, 14, asked("Movie night", None), vec![Step::Event { event: movie() }]) },
        ]);
    }
    if name == "b1237-chatgpt-away" {
        let (says, yes) = crate::controller::flows::question(&[&Step::Invite], &p[1..2]);
        s.automations.asks = vec![Ask { id: 1, flow: 12, says: tr!("ChatGPT asks: {question}", question = says), yes: yes.into(), people: p[1..2].to_vec(), until: now() + 48 }];
    }
    s
}

fn party() -> Hook {
    Hook { id: "123456789".into(), name: "Rooftop crew".into() }
}

fn dial(what: What) -> Dial {
    Dial { device: PADS.into(), channel: 1, what }
}

/// What the last part does.
fn fourth(s: &Snapshot) -> Vec<Flow> {
    let open = Check::There(Condition::MyStatus { any_of: vec![Status::JoinMe] });
    vec![
        kept(s, 1, Start::Midi { dial: dial(What::Note(36)), is: Goes::On }, vec![Step::Picture]),
        kept(s, 2, Start::World, vec![Step::Discord { hook: party(), text: "I am in Midnight Rooftop, come over!".into(), card: true }]),
        kept(s, 3, Start::At { minute: 60, days: Vec::new() }, vec![Step::StatusText { text: "Asleep".into() }, Step::Close]),
        kept(s, 4, Start::Press, vec![Step::Status { status: Status::JoinMe }, Step::Until { check: Box::new(open), minutes: 30 }, Step::Bring { people: people(s)[..2].to_vec() }]),
    ]
}

fn movie() -> Event {
    Event { title: "Movie night".into(), text: "A film on the roof, then we talk about it.".into(), world: world("wrld_00000000-0000-4000-8000-000000000001", "Midnight Rooftop"), day: Some(4), ..Event::new() }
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
    wrong.automations.asks = [(1, vec![p[3].clone()], 95), (2, vec![p[5].clone(), p[6].clone()], 110)].map(|(id, people, left)| Ask { id, flow: 5, says: crate::controller::flows::asks(&people), yes: tr_ctx("flow", "Invite").into(), people, until: now() + left }).into();
    let mut ran = list.clone();
    let line = |n: i64, went: Went| Ran { key: format!("r{n}"), at: now() - n * 1_700, flow: 2, people: vec![p[(n % 3) as usize].clone()], went };
    ran.automations.ran = vec![line(1, Went::Done), line(2, Went::NotRun { why: Why::Status { is: Status::Busy } }), line(3, Went::Done), line(4, Went::Failed { step: 0, text: "VRChat did not answer".into() }), line(5, Went::Unanswered)];
    let mut tried = list.clone();
    tried.automations.tried = Some(Tried { token: 1, at: now(), with: Some(p[0].clone()), would_not: Some(Why::Status { is: Status::Busy }) });
    scenarios.push(scene("b1237-automation-empty", Page::Automation, empty.clone()));
    scenarios.push(scene("b1237-automation-list", Page::Automation, list.clone()));
    scenarios.push(scene("b1237-automation-wrong", Page::Automation, wrong));
    // The microphone on the side bar's own row, open for a flow's phrases.
    let mut listens = list.clone();
    listens.n4n0.voice.phrases = true;
    listens.n4n0.voice.mic = Some("Made-up microphone".into());
    scenarios.push(scene("b1247-automation-listens", Page::Automation, listens));
    let mut second = list.clone();
    second.automations.rules.clear();
    second.friend_watch.watches.clear();
    second.automations.flows = more(&second);
    scenarios.push(scene("b1237-automation-more", Page::Automation, second));
    let mut last = list.clone();
    last.automations.rules.clear();
    last.friend_watch.watches.clear();
    last.automations.flows = third(&last);
    last.automations.switches = vec!["Party".into()];
    let is = |name: &str, kind, now, sets| Parameter { name: name.into(), kind, now, sets };
    last.automations.parameters = Some(vec![is("AFK", Kind::Switch, 0, false), is("Ears", Kind::Switch, 1_000, true), is("Glow", Kind::Number, 400, true), is("MuteSelf", Kind::Switch, 0, false), is("Outfit", Kind::Number, 2_000, true), is("Wave", Kind::Switch, 0, true)]);
    let state = |id: &str, name: &str| orbiters_n4n0::status::StateView { id: id.into(), name: name.into(), ..Default::default() };
    last.n4n0.states.avatars = vec![
        orbiters_n4n0::status::AvatarView { id: "avtr_1".into(), name: Some("Rex of the Rooftops".into()), worn: true, states: vec![state("s1", "Cosy"), state("s2", "On stage")] },
        orbiters_n4n0::status::AvatarView { id: "avtr_2".into(), name: Some("Orbit".into()), worn: false, states: vec![state("s3", "Lights off")] },
    ];
    scenarios.push(scene("b1237-automation-third", Page::Automation, last.clone()));
    let mut pads = list.clone();
    pads.automations.rules.clear();
    pads.friend_watch.watches.clear();
    pads.automations.flows = fourth(&pads);
    pads.automations.away = vec![crate::automations_view::Device { name: PADS.into(), held: false }];
    pads.automations.hooks = vec![party(), Hook { id: "223456789".into(), name: "Late Night Orbit".into() }];
    let ask = |id, flow: &Flow, step: &Step| {
        let (says, yes) = crate::controller::flows::question(&[step], &[]);
        Ask { id, flow: flow.id, says, yes: yes.into(), people: Vec::new(), until: now() + 100 }
    };
    let asked = &pads.automations.flows;
    pads.automations.asks = vec![ask(1, &asked[1], &asked[1].steps[0]), ask(2, &asked[2], &asked[2].steps[1])];
    scenarios.push(scene("b1237-automation-pads", Page::Automation, pads.clone()));
    for name in EDITOR {
        let s = match name {
            "b1237-editor-ran" => &ran,
            "b1237-editor-pad" | "b1237-editor-steps" | "b1237-editor-discord" | "b1237-editor-hook" | "b1237-editor-until" | "b1237-editor-bio" | "b1237-editor-bring" => &pads,
            "b1237-editor-tried" => &tried,
            "b1237-editor-parameter" | "b1237-editor-sets" | "b1237-editor-switch" | "b1237-editor-state" | "b1237-editor-music" | "b1237-editor-otherwise" => &last,
            _ => &list,
        };
        scenarios.push(scene(name, Page::Automation, s.clone()));
    }
    for name in VRCNEXT {
        scenarios.push(scene(name, Page::Automation, vrcnext(&list, name)));
    }
    for name in OSC {
        scenarios.push(scene(name, Page::Automation, osc(&list, name)));
    }
    for name in CHATGPT {
        scenarios.push(scene(name, Page::Automation, chatgpt(&list, name)));
    }
    scenarios.push(scene("b1237-automation-home", Page::Home, list.clone()));
    // How the routes are found while there is none.
    scenarios.push(scene("settings-osc-routes", Page::Settings, list.clone()));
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
    if CHATGPT.contains(&sc.name) {
        ctl.chatgpt_stand_in();
    }
    if let Some(account) = sc.snapshot.automations.account.as_ref() {
        ctl.automations_stand_in(account);
    }
    // No device of this computer's is asked, opened or shown.
    ctl.midi_stand_in(&[PADS], &[PADS, "Desk Synth"]);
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
    if f == 60 && sc.name == "b1237-automation-more" {
        let account = sc.snapshot.automations.account.clone().unwrap_or_default();
        let gone = Flow::new(Start::Friend { who: Who::Favourites, when: When::Online, contains: None }, vec![Step::Tell { text: String::new() }, Step::Sound { sound: Sound::Notice }]);
        app.automation_mut().stage_gone(&crate::controller::flows::title(&gone), &account);
    }
    if f == 0 && VRCNEXT.contains(&sc.name) && sc.name != "b1237-vrcnext-listed" {
        let tab = app.automation_mut().stage_vrcnext();
        // Its Move just pressed: another flow uses its switch.
        if sc.name == "b1237-vrcnext" {
            tab.stage(crate::pages::automation::vrcnext::Which::Ours(Own::Flow(2)));
        }
    }
    if f == 0 && OSC.contains(&sc.name) {
        app.automation_mut().show_osc().stage(1);
    }
    if f == 0 && CHATGPT.contains(&sc.name) {
        app.automation_mut().stage_chatgpt();
    }
    if f == 45 && CHATGPT.contains(&sc.name) {
        let at = Rect::from_center_size(pos2(700.0, 260.0), vec2(600.0, 72.0));
        let asked = |name: &str, takes| Start::Asked { name: name.into(), takes };
        let choices = sc.snapshot.automations.chatgpt.choices.clone().unwrap_or_default();
        let mut open = |flow: Option<Flow>, block, kinds| {
            let e = app.automation_mut().stage(at, flow);
            e.stage_lists((1..4).zip(["Midnight Rooftop", "The Great Pug", "Rest and Sleep"]).map(|(i, n)| world(&format!("wrld_00000000-0000-4000-8000-00000000000{i}"), n)).collect(), Vec::new());
            e.stage(block, kinds);
        };
        let does = Some((false, 0));
        match sc.name {
            "b1237-asked" => open(Some(Flow::new(asked("Invite a friend", Some(Takes::Friend)), vec![Step::Invite])), None, false),
            "b1237-asked-kinds" => open(Some(Flow::new(asked("Good night", None), Vec::new())), does, true),
            "b1237-asked-event" => open(Some(Flow::new(asked("Movie night", None), vec![Step::Event { event: movie() }])), does, false),
            "b1237-asked-idea" => open(Some(Flow::new(Start::Press, vec![Step::Idea { board: choices.boards[0].clone(), title: "A night of old arcade worlds".into(), text: String::new() }])), does, false),
            "b1237-asked-update" => open(Some(Flow::new(Start::Press, vec![Step::Update { commission: choices.commissions[0].clone(), text: "The sleeves are done, the hood is next.".into() }])), does, false),
            _ => {}
        }
        return;
    }
    if f == 45 && OSC.contains(&sc.name) {
        use crate::pages::automation::osc::Block;
        if sc.name == "b1237-route-stops" {
            let at = Rect::from_center_size(pos2(700.0, 260.0), vec2(600.0, 72.0));
            app.automation_mut().show_osc().stage_editor(at, Some(sc.snapshot.osc_routes.routes[0].route.clone())).stage_mine(Vec::new());
            return;
        }
        let block = match sc.name {
            "b1237-route-from" | "b1237-route-devices" => Block::From,
            "b1237-route-change" => Block::Change,
            "b1237-route-to" => Block::To(1),
            "b1237-route-knob" | "b1237-route-universe" | "b1237-route-wire" => Block::From,
            "b1237-route-lights" | "b1237-route-network" | "b1237-route-note" => Block::To(0),
            _ => return,
        };
        let at = match sc.name {
            "b1237-route-knob" => 0,
            "b1237-route-lights" | "b1237-route-network" => 1,
            "b1237-route-universe" => 2,
            "b1237-route-wire" => 3,
            "b1237-route-note" => 4,
            _ => usize::from(block == Block::From),
        };
        let route = sc.snapshot.osc_routes.routes[at].route.clone();
        let at = Rect::from_center_size(pos2(700.0, 260.0), vec2(600.0, 72.0));
        let e = app.automation_mut().show_osc().stage_editor(at, Some(route));
        e.stage_mine(vec![std::net::Ipv4Addr::new(192, 168, 1, 10)]);
        e.stage(block, matches!(sc.name, "b1237-route-devices" | "b1237-route-network"));
        return;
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
        "b1237-editor-checks" => {
            let e = state.stage(at, Some(new(Start::InviteRequest { who: Who::Favourites }, vec![tell()])));
            e.stage_add_check();
        }
        "b1237-editor-anyone" => state.stage(at, Some(new(Start::Someone { who: Who::Everyone, comes: false }, vec![tell()]))).stage(None, false),
        "b1237-editor-mine" => state.stage(at, Some(new(Start::MyStatus { to: Some(Status::Busy) }, vec![Step::Sound { sound: Sound::Notice }]))).stage(None, false),
        "b1237-editor-world" | "b1237-editor-avatar" | "b1237-editor-kind" | "b1237-editor-group" => {
            let check = match sc.name {
                "b1237-editor-world" => More::World { worlds: vec![world("wrld_1", "Midnight Rooftop"), world("wrld_2", "The Great Pug")], not: false },
                "b1237-editor-avatar" => More::Avatar { avatars: vec![world("avtr_1", "Rex of the Rooftops")], not: true },
                "b1237-editor-kind" => More::Access { any_of: vec![InstanceAccess::Public, InstanceAccess::GroupPublic] },
                _ => More::Favourite { group: Some(world("group_0", "best people")), not: false },
            };
            let flow = Flow { rest: 1_800, only_if: vec![Check::More(check)], ..new(Start::Someone { who: Who::Everyone, comes: true }, vec![tell()]) };
            let e = state.stage(at, Some(flow));
            let pick = |id: &str, name: &str| crate::avatar_gun_picker::Pick { id: id.into(), name: name.into(), thumbnail: String::new() };
            let worlds = ["Midnight Rooftop", "The Great Pug", "Murder 4", "Treehouse in the Shade", "Rest and Sleep", "Just B Club", "Ghost Club"];
            e.stage_lists(worlds.iter().enumerate().map(|(i, n)| world(&format!("wrld_{}", i + 1), n)).collect(), vec![pick("avtr_1", "Rex of the Rooftops"), pick("avtr_2", "Orbit"), pick("avtr_3", "Winter coat")]);
            e.stage(Some((true, 0)), false);
        }
        "b1237-editor-parameter" => state.stage(at, Some(new(Start::Parameter { name: "Glow".into(), is: Goes::Above { than: 500 } }, vec![tell()]))).stage(None, false),
        "b1237-editor-sets" => state.stage(at, Some(new(Start::World, vec![Step::Parameter { name: String::new(), to: 1_000, turn: true }, Step::Parameter { name: "Glow".into(), to: 500, turn: false }]))).stage(Some((false, 0)), false),
        "b1237-editor-switch" => state.stage(at, Some(new(Start::Press, vec![Step::Switch { name: "Party".into(), turn: Turn::Flip }]))).stage(Some((false, 0)), false),
        "b1237-editor-state" => state.stage(at, Some(new(Start::World, vec![Step::State { state: Person::default() }]))).stage(Some((false, 0)), false),
        "b1237-editor-music" => state.stage(at, Some(new(Start::World, vec![Step::Music { music: Music::Pause }, Step::Wait { seconds: 60 }, Step::Music { music: Music::Play }]))).stage(Some((false, 1)), false),
        "b1237-editor-pad" => state.stage(at, Some(new(Start::Midi { dial: dial(What::Control(7)), is: Goes::Above { than: 64_000 } }, vec![Step::Picture]))).stage(None, false),
        "b1237-editor-steps" => state.stage(at, Some(new(Start::World, vec![]))).stage(Some((false, 0)), true),
        "b1237-editor-discord" => state.stage(at, Some(fourth(s)[1].clone())).stage(Some((false, 0)), false),
        "b1237-editor-hook" => state.stage(at, Some(new(Start::World, vec![Step::Discord { hook: Hook::default(), text: String::new(), card: true }]))).stage(Some((false, 0)), false),
        "b1237-editor-until" => state.stage(at, Some(fourth(s)[3].clone())).stage(Some((false, 1)), false),
        "b1237-editor-bio" => state.stage(at, Some(new(Start::World, vec![Step::Home { world: None }, Step::Bio { text: "Night owl. Usually on a rooftop.".into() }]))).stage(Some((false, 1)), false),
        "b1237-editor-bring" => state.stage(at, Some(fourth(s)[3].clone())).stage(Some((false, 2)), false),
        "b1237-editor-otherwise" => {
            state.stage(at, Some(third(s)[0].clone()));
        }
        "b1237-editor-press" => {
            state.stage(at, Some(more(s)[2].clone()));
        }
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
        let film = |run: &mut Run<'_>, name: &str, act: &dyn Fn(&mut App, f64)| -> anyhow::Result<()> {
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
