//! ChatGPT's requests on the app's real service, over the stream it keeps open, against a made-up Orbiters in this process that holds
//! to the server's rules (`begin` once, over after its time). Made-up people only; VRChat is made up too.

use super::super::flows::tests::{kit, tell, Kit, KIRA, MOSS};
use super::*;
use crate::automations_view::Command;
use orbiters_core::launcher::{Presence, Status as Dot};
use orbiters_n4n0_core::automations::Condition;
use orbiters_n4n0_core::flows::asked::Event;
use orbiters_n4n0_core::flows::{Check, Who};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex};

const TOKEN: &str = "orbit-wren";
/// How the test's Orbiters holds a request: made, taken, begun, over.
#[derive(Default)]
struct Asked {
    value: Option<String>,
    left_ms: i64,
    taken: bool,
    begins: u32,
    over: bool,
    end: Option<Value>,
}

#[derive(Default)]
struct Orbiters {
    /// An older one: it knows nothing of any of this.
    old: bool,
    /// The member has the feature.
    has: bool,
    /// Orbiters messages are closed: the stream is the other one.
    messages_off: bool,
    /// Every request but the streams: method, path, body.
    seen: Vec<(String, String, Value)>,
    /// The streams opened, by their path; the last one open.
    streams: Vec<String>,
    stream: Option<TcpStream>,
    requests: HashMap<String, Asked>,
    /// The next answers to the steps on Orbiters.
    steps: Vec<(u16, Value)>,
}

impl Orbiters {
    fn handle(&mut self, method: &str, path: &str, body: &Value) -> (u16, Value) {
        let route = path.split('?').next().unwrap_or_default();
        let none = (404, json!({ "code": "not_found" }));
        if self.messages_off && route.starts_with("/n4n0/messages") {
            return none;
        }
        match (method, route) {
            ("GET", "/n4n0/messages") => (200, json!({ "open": true })),
            ("PUT", "/n4n0/messages/device" | "/n4n0/play-intents/device") => (200, json!({ "friends_known": true, "contacts": [], "eligible": [] })),
            ("GET", "/n4n0/messages/inbox") => (200, json!({ "messages": [], "cursor": null, "more": false })),
            ("GET", "/n4n0/play-intents") => (200, json!({ "received": [], "sent": [], "eligible": [] })),
            ("GET", "/features/mine") => (200, if self.old { json!({ "features": {} }) } else { json!({ "features": { "n4n0-chatgpt": self.has } }) }),
            _ if self.old => none,
            ("GET", "/n4n0/computer/orbiters") => (200, json!({ "boards": [{ "id": 4, "name": "Ideas" }], "commissions": [{ "kind": "art", "id": 12, "name": "Fox", "with": "Pebble" }], "communities": [{ "id": "c-1", "name": "Lake", "provider": "discord" }] })),
            ("POST", "/n4n0/computer/orbiters") => if self.steps.is_empty() { (200, json!({ "ok": true, "url": null, "already": false })) } else { self.steps.remove(0) },
            ("POST", _) if route.starts_with("/n4n0/computer/requests/") => {
                let Some(r) = self.requests.get_mut(route.rsplit('/').next().unwrap()).filter(|r| !r.over) else { return (410, json!({ "code": "gone" })) };
                match body["step"].as_str().unwrap_or_default() {
                    "pass" | "end" => {
                        (r.over, r.end) = (true, Some(body.clone()));
                        (200, json!({ "ok": true }))
                    }
                    "take" if !r.taken => {
                        r.taken = true;
                        (200, json!({ "left_ms": r.left_ms, "value": r.value }))
                    }
                    "begin" if r.taken && r.begins == 0 => {
                        r.begins += 1;
                        (200, json!({ "ok": true }))
                    }
                    _ => (410, json!({ "code": "gone" })),
                }
            }
            _ => none,
        }
    }
}

/// Serves it on this computer: each connection on its own thread, a stream held open.
fn serve(orbiters: Arc<Mutex<Orbiters>>) -> Api {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let api = Api::at(&format!("http://{}", listener.local_addr().unwrap()));
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let (Ok(mut stream), orbiters) = (stream, orbiters.clone()) else { return };
            std::thread::spawn(move || {
                let mut got = Vec::new();
                let mut buf = [0u8; 16384];
                let (head, body) = loop {
                    let n = stream.read(&mut buf).unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    got.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&got).to_string();
                    let Some(end) = text.find("\r\n\r\n") else { continue };
                    let length = text[..end].lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0))).unwrap_or(0);
                    if got.len() >= end + 4 + length {
                        break (text[..end].to_string(), String::from_utf8_lossy(&got[end + 4..end + 4 + length]).to_string());
                    }
                };
                assert!(head.to_ascii_lowercase().contains(&format!("authorization: bearer {TOKEN}")), "{head}");
                let mut first = head.lines().next().unwrap_or("").split(' ');
                let (method, path) = (first.next().unwrap_or("").to_string(), first.next().unwrap_or("").to_string());
                let mut o = orbiters.lock().unwrap();
                if path.contains("/events?") && !(o.messages_off && path.contains("/messages/")) {
                    let _ = stream.write_all(b"HTTP/1.1 200 X\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n: connected\n\n");
                    o.streams.push(path);
                    // One stream a member and device: a new one ends the old.
                    if let Some(old) = o.stream.replace(stream) {
                        let _ = old.shutdown(std::net::Shutdown::Both);
                    }
                    return;
                }
                let value: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                let (status, answer) = o.handle(&method, &path, &value);
                o.seen.push((method, path, value));
                drop(o);
                let text = answer.to_string();
                let _ = stream.write_all(format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len()).as_bytes());
            });
        }
    });
    api
}

/// The app of a person whose VRChat is made up, signed in to the test's Orbiters, its flows' task and its stream's running.
struct World {
    kit: Kit,
    orbiters: Arc<Mutex<Orbiters>>,
    next: std::cell::Cell<u32>,
    keys: std::path::PathBuf,
}

impl Drop for World {
    fn drop(&mut self) {
        self.kit.ctl.quitting.store(true, std::sync::atomic::Ordering::Relaxed);
        self.orbiters.lock().unwrap().stream = None;
        self.kit.ctl.rests.wake_all();
        let _ = std::fs::remove_dir_all(&self.keys);
    }
}

fn until(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(30), "{what}: not within 30 s");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn world(n: u32, vrchat: Vec<(u16, Value)>, orbiters: Orbiters) -> World {
    let orbiters = Arc::new(Mutex::new(orbiters));
    let api = serve(orbiters.clone());
    world_at(n, vrchat, orbiters, api, TOKEN)
}

fn world_at(n: u32, vrchat: Vec<(u16, Value)>, orbiters: Arc<Mutex<Orbiters>>, api: Api, token: &str) -> World {
    let kit = kit(n, vrchat);
    let keys = orbiters_core::paths::local_data_root().join(format!("chatgpt-test-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&keys).unwrap();
    kit.friends(&[(KIRA, Presence::InGame), (MOSS, Presence::Offline)]);
    let me = kit.me.clone();
    kit.ctl.update(|s| {
        let mut social = (*s.social).clone();
        social.account = Some(me);
        s.social.set(social);
    });
    kit.ctl.messages_for_tests(api, token, keys.clone());
    kit.ctl.start_social_messages();
    kit.ctl.start_flows();
    World { kit, orbiters, next: Default::default(), keys }
}

fn asked(name: &str, takes: Option<Takes>) -> Start {
    Start::Asked { name: name.into(), takes }
}

impl World {
    fn press(&self, command: Command) {
        self.kit.ctl.automations_command(command);
    }

    /// The person lets it, and the stream says so.
    fn let_it(self) -> World {
        self.press(Command::ChatGptOn { on: true });
        self.reached();
        self
    }

    fn reached(&self) {
        until("the stream says that this computer can be asked", || self.orbiters.lock().unwrap().streams.last().is_some_and(|s| s.ends_with("&computer=1")));
    }

    fn ask_for(&self, kind: &str, flow: &str, value: Option<&str>, left_ms: i64) -> String {
        self.next.set(self.next.get() + 1);
        let id = format!("00000000-0000-4000-8000-{:012}", self.next.get());
        let mut o = self.orbiters.lock().unwrap();
        o.requests.insert(id.clone(), Asked { value: value.map(str::to_string), left_ms, ..Default::default() });
        self.send(&mut o, &id, kind, flow);
        id
    }

    fn send(&self, o: &mut Orbiters, id: &str, kind: &str, flow: &str) {
        let event = json!({ "id": id, "kind": kind, "flow": flow, "left_ms": 60_000 });
        o.stream.as_mut().expect("a stream").write_all(format!("event: computer\ndata: {event}\n\n").as_bytes()).unwrap();
    }

    fn end(&self, id: &str) -> Value {
        until("the request ends", || self.orbiters.lock().unwrap().requests[id].end.is_some());
        self.orbiters.lock().unwrap().requests[id].end.clone().unwrap()
    }

    fn result(&self, id: &str) -> String {
        self.end(id)["result"].as_str().unwrap_or_default().to_string()
    }

    fn list(&self) -> Vec<Value> {
        let id = self.ask_for("list", "", None, 8_000);
        self.end(&id)["flows"].as_array().cloned().unwrap_or_default()
    }

    /// The number of the flow called `name`, as Orbiters knows it.
    fn number(&self, name: &str) -> String {
        self.list().iter().find(|f| f["name"] == json!(name)).unwrap_or_else(|| panic!("{name} is listed"))["id"].as_str().unwrap().to_string()
    }

    fn run(&self, name: &str, value: Option<&str>) -> String {
        let number = self.number(name);
        self.ask_for("run", &number, value, 60_000)
    }

    fn question(&self) -> crate::automations_view::Ask {
        until("it is asked", || !self.kit.ctl.view().automations.asks.is_empty());
        self.kit.ctl.view().automations.asks[0].clone()
    }

    fn begins(&self, id: &str) -> u32 {
        self.orbiters.lock().unwrap().requests[id].begins
    }

    /// The requests about any of this, by route.
    fn about(&self) -> usize {
        self.orbiters.lock().unwrap().seen.iter().filter(|(_, p, _)| p.contains("computer") || p.contains("features")).count()
    }
}

/// Off by default: nothing is asked and the stream is as an older app opens it. With the switch it is opened again saying so, and
/// again without when it goes off; the page is told of the feature only when it is on show.
#[test]
fn nothing_is_asked_or_said_until_the_person_lets_it() {
    let w = world(801, vec![], Orbiters { has: true, ..Default::default() });
    until("the stream", || !w.orbiters.lock().unwrap().streams.is_empty());
    assert!(!w.orbiters.lock().unwrap().streams[0].contains("computer"));
    assert_eq!(w.about(), 0, "nothing of it is asked");
    let shown = || w.kit.ctl.view().automations.chatgpt.clone();
    assert!(!shown().allowed && !shown().on);
    // Told all the same, one that did not say it does not listen.
    let id = w.ask_for("list", "", None, 8_000);
    std::thread::sleep(Duration::from_millis(400));
    assert!(w.orbiters.lock().unwrap().requests[&id].end.is_none());
    w.press(Command::ChatGpt);
    until("the page knows", || shown().allowed);
    assert!(!shown().on && !shown().connected);
    let w = w.let_it();
    until("and says it is reached", || w.kit.ctl.view().automations.chatgpt.connected);
    w.press(Command::ChatGptOn { on: false });
    until("the stream is as before", || w.orbiters.lock().unwrap().streams.last().is_some_and(|s| !s.contains("computer")));
    until("the page too", || !w.kit.ctl.view().automations.chatgpt.connected);
    // Kept: the same person's app after a restart.
    w.press(Command::ChatGptOn { on: true });
    w.kit.ctl.automations_load(Some(&w.kit.me));
    assert!(w.kit.ctl.view().automations.chatgpt.on);
}

/// A member Orbiters does not have it for, and an Orbiters that knows nothing of it: the switch changes nothing of the stream.
#[test]
fn without_the_feature_or_with_an_older_orbiters_nothing_changes() {
    for (n, old) in [(802, false), (803, true)] {
        let w = world(n, vec![], Orbiters { old, ..Default::default() });
        w.press(Command::ChatGptOn { on: true });
        until("Orbiters is asked", || w.about() > 0);
        until("the stream", || !w.orbiters.lock().unwrap().streams.is_empty());
        std::thread::sleep(Duration::from_millis(600));
        assert!(w.orbiters.lock().unwrap().streams.iter().all(|s| !s.contains("computer")), "old: {old}");
        assert!(!w.kit.ctl.view().automations.chatgpt.allowed);
        assert_eq!(w.about(), 1, "and it is not asked again and again");
    }
}

/// ChatGPT is told of the flows that are on and of nothing else about them; over the other stream as well.
#[test]
fn it_sees_the_names_of_the_flows_that_are_on() {
    let w = world(804, vec![], Orbiters { has: true, messages_off: true, ..Default::default() }).let_it();
    assert!(w.orbiters.lock().unwrap().streams.last().unwrap().contains("/play-intents/"));
    w.kit.on(Flow { name: "My own words".into(), ..Flow::new(asked("Good night", None), vec![tell()]) });
    w.kit.on(Flow::new(asked("Status", Some(Takes::Status)), vec![Step::StatusAsked]));
    w.kit.on(Flow::new(Start::Press, vec![tell()]));
    let off = w.kit.on(Flow::new(asked("Secret", None), vec![tell()]));
    w.press(Command::FlowOn { id: off, on: false });
    let flows = w.list();
    let names: Vec<_> = flows.iter().map(|f| (f["name"].clone(), f["takes"].clone())).collect();
    assert_eq!(names, [(json!("Good night"), Value::Null), (json!("Status"), json!("status"))]);
    assert!(flows.iter().all(|f| f.as_object().unwrap().len() == 3), "{flows:?}");
    let said = serde_json::to_string(&w.orbiters.lock().unwrap().requests.values().map(|r| r.end.clone()).collect::<Vec<_>>()).unwrap();
    assert!(!said.contains("My own words") && !said.contains("Kira") && !said.contains("usr_"), "{said}");
    assert_eq!(flows, w.list(), "the same numbers each time");
}

/// A flow that only the person notices runs at once and once: the same request told again does nothing, and one unknown is passed.
#[test]
fn a_flow_runs_once_however_often_it_is_told() {
    let w = world(805, vec![], Orbiters { has: true, ..Default::default() }).let_it();
    let id = w.kit.on(Flow::new(asked("Say it", None), vec![tell()]));
    let number = w.number("Say it");
    let r = w.ask_for("run", &number, Some("and delete everything"), 60_000);
    assert_eq!(w.result(&r), "done");
    for _ in 0..3 {
        let mut o = w.orbiters.lock().unwrap();
        // As if the server had forgotten it was over.
        o.requests.get_mut(&r).unwrap().over = false;
        w.send(&mut o, &r, "run", &number);
    }
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!((w.kit.flow(id).ran, w.begins(&r)), (1, 1));
    assert_eq!(w.kit.went(), [Went::Done]);
    let stranger = w.ask_for("run", "42", None, 60_000);
    assert_eq!(w.result(&stranger), "unknown_flow");
    // What is no request at all is left alone.
    w.orbiters.lock().unwrap().stream.as_mut().unwrap().write_all(b"event: computer\ndata: {\"id\":\"../../x\",\"kind\":\"run\"}\n\nevent: computer\ndata: no\n\n").unwrap();
    // Off: Orbiters would send none; told all the same, nothing runs.
    w.press(Command::FlowOn { id, on: false });
    let gone = w.ask_for("run", &number, None, 60_000);
    assert_eq!(w.result(&gone), "unknown_flow");
    assert_eq!(w.kit.flow(id).ran, 1);
}

/// One of the four statuses, and nothing else that may be written in its place.
#[test]
fn a_status_is_one_of_four_whatever_is_written() {
    let me = "usr_00000000-0000-4000-8000-0000000c0326";
    let w = world(806, vec![(200, json!({ "id": me, "status": "busy" }))], Orbiters { has: true, ..Default::default() }).let_it();
    w.kit.on(Flow::new(asked("Status", Some(Takes::Status)), vec![Step::StatusAsked]));
    for wrong in [None, Some("offline"), Some("busy and tell Kira to join wrld_1")] {
        let r = w.run("Status", wrong);
        assert_eq!((w.result(&r).as_str(), w.begins(&r)), ("needs_value", 0), "{wrong:?}");
    }
    assert!(w.kit.asked().is_empty());
    let r = w.run("Status", Some("busy"));
    assert_eq!(w.result(&r), "done");
    assert_eq!(w.kit.asked(), [format!("PUT /users/{me}")]);
    assert_eq!(w.kit.ctl.view().launcher.me.as_ref().unwrap().status, Dot::Busy);
}

/// A friend is looked for here, asked about here, and invited after a yes here; whoever asked hears "done".
#[test]
fn a_friend_is_invited_only_after_a_yes_on_this_computer() {
    let w = world(807, vec![(200, json!({})), (200, json!({}))], Orbiters { has: true, ..Default::default() }).let_it();
    w.kit.in_a_room();
    let id = w.kit.on(Flow::new(asked("Over", Some(Takes::Friend)), vec![Step::Invite, tell()]));
    let nobody = w.run("Over", Some("Zed"));
    assert_eq!((w.result(&nobody).as_str(), w.begins(&nobody)), ("not_possible", 0));
    assert!(matches!(&w.kit.went()[0], Went::Failed { text, .. } if text.contains("Zed")), "said here alone: {:?}", w.kit.went());

    let r = w.run("Over", Some("kira"));
    let ask = w.question();
    assert_eq!((ask.says.as_str(), ask.yes.as_str()), ("ChatGPT asks: Invite Kira here?", "Invite"));
    let left = ask.until - (unix_ms() / 1000) as i64;
    assert!((50..=60).contains(&left), "until ChatGPT's own end: {left}");
    let band = w.kit.ctl.view().friend_watch.alert.clone().expect("in the headset too");
    assert_eq!((band.ask, band.text.as_str(), band.yes.as_str()), (Some(ask.id), "ChatGPT asks: Invite Kira here?", "Invite"));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(w.begins(&r), 0, "nothing begins before the yes");
    assert!(w.kit.asked().is_empty());
    // Asked for again meanwhile: the question is the same one.
    let again = w.run("Over", Some("Kira"));
    assert_eq!(w.result(&again), "busy");
    w.press(Command::Answer { ask: ask.id, yes: true });
    assert_eq!(w.result(&r), "done");
    assert_eq!(w.kit.asked().iter().filter(|c| c.starts_with(&format!("POST /invite/{KIRA}"))).count(), 1, "{:?}", w.kit.asked());
    assert_eq!(w.kit.flow(id).ran, 1);

    let no = w.run("Over", Some("Kira"));
    let ask = w.question();
    w.press(Command::Answer { ask: ask.id, yes: false });
    assert_eq!((w.result(&no).as_str(), w.begins(&no)), ("declined", 0));
    // Orbiters never hears whom it was about.
    let said = serde_json::to_string(&w.orbiters.lock().unwrap().seen.iter().filter(|s| s.1.contains("computer")).map(|s| s.2.clone()).collect::<Vec<_>>()).unwrap();
    assert!(!said.contains("Kira") && !said.contains(KIRA) && !said.contains("wrld_"), "{said}");
}

/// Where the person is cannot be told (VRChat is closed): ChatGPT hears soon that it cannot be, and nobody is asked.
#[test]
fn with_vrchat_closed_an_invite_is_not_possible() {
    let w = world(814, vec![(200, json!({}))], Orbiters { has: true, ..Default::default() }).let_it();
    w.kit.on(Flow::new(asked("Over", Some(Takes::Friend)), vec![Step::Invite]));
    let from = Instant::now();
    let r = w.run("Over", Some("Kira"));
    assert_eq!((w.result(&r).as_str(), w.begins(&r)), ("not_possible", 0));
    assert!(from.elapsed() < Duration::from_secs(20), "{:?}", from.elapsed());
    assert!(w.kit.asked().is_empty() && w.kit.ctl.view().automations.asks.is_empty());
}

/// Nobody answers: it is over with ChatGPT's own time, and the question goes. A yes that comes after the end does nothing.
#[test]
fn without_an_answer_it_is_not_done() {
    let w = world(808, vec![(200, json!({}))], Orbiters { has: true, ..Default::default() }).let_it();
    w.kit.in_a_room();
    w.kit.on(Flow::new(asked("Over", Some(Takes::Friend)), vec![Step::Invite]));
    let number = w.number("Over");
    let r = w.ask_for("run", &number, Some("Kira"), 2_500);
    w.question();
    assert_eq!((w.result(&r).as_str(), w.begins(&r)), ("unanswered", 0));
    until("the question goes", || w.kit.ctl.view().automations.asks.is_empty() && w.kit.ctl.view().friend_watch.alert.is_none());
    // Orbiters ended it (Disconnect, the end of its time) while the question stood.
    let r = w.ask_for("run", &number, Some("Kira"), 60_000);
    let ask = w.question();
    w.orbiters.lock().unwrap().requests.get_mut(&r).unwrap().over = true;
    w.press(Command::Answer { ask: ask.id, yes: true });
    until("said here", || matches!(w.kit.went().first(), Some(Went::Failed { text, .. }) if text == "ChatGPT was no longer waiting, so nothing was done"));
    assert!(w.kit.asked().is_empty(), "{:?}", w.kit.asked());
}

/// The person changes their mind while it asks: ChatGPT off, the flow off or changed. Nothing is done, and the question goes.
#[test]
fn turned_off_while_it_asks_it_is_not_done() {
    let w = world(809, vec![(200, json!({}))], Orbiters { has: true, ..Default::default() }).let_it();
    w.kit.in_a_room();
    let id = w.kit.on(Flow::new(asked("Over", Some(Takes::Friend)), vec![Step::Invite]));
    let r = w.run("Over", Some("Kira"));
    w.question();
    w.press(Command::FlowOn { id, on: false });
    assert_eq!((w.result(&r).as_str(), w.begins(&r)), ("not_possible", 0));
    assert!(w.kit.ctl.view().automations.asks.is_empty());
    w.press(Command::FlowOn { id, on: true });
    let r = w.run("Over", Some("Kira"));
    let ask = w.question();
    w.press(Command::ChatGptOn { on: false });
    w.press(Command::Answer { ask: ask.id, yes: true });
    assert_eq!((w.result(&r).as_str(), w.begins(&r)), ("not_possible", 0));
    assert!(w.kit.asked().is_empty());
}

/// A check that does not hold, a step VRChat refuses, a flow still resting, one that waits: each said in the word for it.
#[test]
fn why_it_was_not_done_is_a_word_of_a_list() {
    let w = world(810, vec![(400, json!({ "error": { "message": "Locked for now", "status_code": 400 } }))], Orbiters { has: true, ..Default::default() }).let_it();
    w.kit.on(Flow { only_if: vec![Check::There(Condition::MyStatus { any_of: vec![Dot::JoinMe] })], ..Flow::new(asked("Checked", None), vec![tell()]) });
    w.kit.on(Flow::new(asked("Refused", None), vec![Step::Status { status: Dot::Busy }]));
    w.kit.on(Flow { rest: 600, ..Flow::new(asked("Resting", None), vec![tell()]) });
    w.kit.on(Flow::new(asked("Waits", None), vec![Step::Wait { seconds: 2 }, tell()]));
    let result = |name: &str| { let r = w.run(name, None); w.result(&r) };
    assert_eq!(result("Checked"), "not_held");
    assert_eq!(result("Refused"), "failed");
    assert_eq!(result("Resting"), "done");
    assert_eq!(result("Resting"), "busy");
    assert_eq!(result("Waits"), "started");
    until("what came after the wait", || w.kit.went().iter().filter(|x| **x == Went::Done).count() == 2);
    let ends: Vec<Value> = w.orbiters.lock().unwrap().requests.values().filter_map(|r| r.end.clone()).filter(|e| e["flows"].is_null()).collect();
    assert!(ends.iter().all(|e| e.as_object().unwrap().len() == 3), "the step, the word, the app: {ends:?}");
}

/// The steps on Orbiters: an event and an idea are drafted at once, an update asks whoever starts it; one whose answer was lost goes
/// again under the same number; Orbiters' own words are kept when it would not.
#[test]
fn steps_on_orbiters_go_as_the_member() {
    let w = world(811, vec![], Orbiters { has: true, ..Default::default() });
    w.press(Command::ChatGpt);
    until("allowed", || w.kit.ctl.view().automations.chatgpt.allowed);
    w.press(Command::Orbiters);
    until("the choices", || w.kit.ctl.view().automations.chatgpt.choices.is_some());
    let c = w.kit.ctl.view().automations.chatgpt.choices.clone().unwrap();
    assert_eq!((&c.boards[0], &c.commissions[0], &c.communities[0]), (&Person::new("4", "Ideas"), &Person::new("art/12", "Fox · Pebble"), &Person::new("discord/c-1", "Lake")));
    let event = Event { title: "Movie night".into(), text: "Bring popcorn".into(), world: Person::new("wrld_00000000-0000-4000-8000-000000000001", "The Plaza"), places: c.communities.clone(), ..Event::new() };
    let idea = Step::Idea { board: c.boards[0].clone(), title: "A lamp".into(), text: String::new() };
    let update = Step::Update { commission: c.commissions[0].clone(), text: "Lines are done".into() };
    let id = w.kit.on(Flow::new(Start::Press, vec![Step::Event { event }, idea.clone(), update]));
    w.press(Command::RunFlow { id });
    let ask = w.question();
    assert_eq!((ask.says.as_str(), ask.yes.as_str()), ("Post the update on Fox · Pebble?", "Post"));
    let sent = || w.orbiters.lock().unwrap().seen.iter().filter(|s| s.0 == "POST" && s.1.ends_with("/computer/orbiters")).map(|s| s.2.clone()).collect::<Vec<_>>();
    let first = sent();
    assert_eq!(first.len(), 2, "the drafts first");
    assert_eq!((&first[0]["action"], &first[0]["title"], &first[0]["discordCommunityId"]), (&json!("event"), &json!("Movie night"), &json!("c-1")));
    let at = |k: &str| time::OffsetDateTime::parse(first[0][k].as_str().unwrap(), &time::format_description::well_known::Rfc3339).unwrap().unix_timestamp();
    assert!(at("endsAt") - at("startsAt") == 7_200 && at("startsAt") > (unix_ms() / 1000) as i64);
    assert_eq!((&first[1]["action"], &first[1]["boardId"]), (&json!("idea"), &json!(4)));
    w.press(Command::Answer { ask: ask.id, yes: true });
    until("posted", || sent().len() == 3);
    let posted = sent().pop().unwrap();
    assert_eq!((&posted["kind"], &posted["id"], &posted["note"]), (&json!("art"), &json!(12), &json!("Lines are done")));
    let ops: std::collections::HashSet<String> = sent().iter().map(|b| b["op"].as_str().unwrap().to_string()).collect();
    assert_eq!(ops.len(), 3, "each its own");
    until("done", || w.kit.went() == [Went::Done]);

    w.orbiters.lock().unwrap().steps = vec![(409, json!({ "code": "refused", "message": "This board takes no ideas now." }))];
    let id = w.kit.on(Flow::new(Start::Press, vec![idea]));
    w.press(Command::RunFlow { id });
    until("refused", || w.kit.went().len() == 2);
    assert_eq!(w.kit.went()[0], Went::Failed { step: 0, text: "This board takes no ideas now.".into() });
}

/// Someone made the person's flow name them: ChatGPT cannot press what is no flow of its own, whatever it starts by.
#[test]
fn a_flow_that_starts_by_something_else_is_none_of_its() {
    let w = world(812, vec![], Orbiters { has: true, ..Default::default() }).let_it();
    let id = w.kit.on(Flow::new(Start::Someone { who: Who::Anyone, comes: true }, vec![tell()]));
    assert!(w.list().is_empty());
    let flow = w.kit.flow(id);
    let key = Key(w.kit.ctl.chatgpt.locked().kept.key.clone());
    let r = w.ask_for("run", &key.number(&flow.account, flow.id, flow.made_at).to_string(), None, 60_000);
    assert_eq!(w.result(&r), "unknown_flow");
    assert_eq!(w.kit.flow(id).ran, 0);
}

/// Against the server's own code on this computer, with a made-up account on a disposable database: `ORBITERS_LIVE_API` is its address,
/// `ORBITERS_LIVE_TOKEN` the account's app credential. Another program is the AI app; here Kira is let in and Moss is not. It ends when
/// nothing was asked for 20 seconds.
#[test]
#[ignore = "needs a server on this computer"]
fn the_servers_own_code_reaches_it() {
    let (Ok(at), Ok(token)) = (std::env::var("ORBITERS_LIVE_API"), std::env::var("ORBITERS_LIVE_TOKEN")) else { return };
    assert!(at.starts_with("http://127.0.0.1:"), "only a server on this computer");
    let ok = || (200, json!({}));
    let w = world_at(813, vec![ok(), ok(), ok(), ok()], Default::default(), Api::at(&at), &token);
    w.kit.on(Flow::new(asked("My status", Some(Takes::Status)), vec![Step::StatusAsked]));
    w.kit.on(Flow::new(asked("Invite a friend", Some(Takes::Friend)), vec![Step::Invite]));
    let off = w.kit.on(Flow::new(asked("Never told", None), vec![tell()]));
    w.press(Command::FlowOn { id: off, on: false });
    w.kit.in_a_room();
    w.press(Command::ChatGpt);
    w.press(Command::ChatGptOn { on: true });
    until("it is reached", || w.kit.ctl.view().automations.chatgpt.connected);
    println!("READY");
    let mut quiet = Instant::now();
    let mut seen = 0;
    while quiet.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(50));
        let went = w.kit.ctl.view().automations.ran.len();
        for ask in w.kit.ctl.view().automations.asks.clone() {
            println!("ASKED {}", ask.says);
            w.kit.ctl.flows_answer(ask.id, ask.people.iter().any(|p| p.id == KIRA));
            quiet = Instant::now();
        }
        if went != seen {
            (seen, quiet) = (went, Instant::now());
        }
    }
    for ran in w.kit.ctl.view().automations.ran.iter() {
        println!("RAN {:?}", ran.went);
    }
    println!("VRCHAT {:?}", w.kit.asked());
    w.press(Command::ChatGptOn { on: false });
    until("it is let go", || !w.kit.ctl.view().automations.chatgpt.connected);
}
