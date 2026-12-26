//! What was ever written goes on doing the same: the samples of every kind of flow (`samples/flows`), each with what it must do in a
//! made-up world and a made-up time. docs/automation-format.md says how to add a block.

use super::super::walk::{Next, Walk};
use super::super::*;
use super::*;
use super::read;
use crate::routes::midi::{Moved, What};
use orbiters_core::launcher::{Friend, Presence, Whereabouts};
use std::collections::{BTreeSet, HashMap};

const ME: &str = "usr_00000000-0000-4000-8000-0000000000aa";
/// Monday 1 March 2027, noon.
const NOON: i64 = 1_803_902_400;
const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/samples/flows");

fn samples() -> Vec<(u32, Vec<Value>)> {
    (1..=KIND)
        .map(|k| {
            let text = std::fs::read_to_string(format!("{DIR}/kind-{k}.json")).unwrap_or_else(|e| panic!("the samples of kind {k}: {e}"));
            (k, serde_json::from_str(&text).expect("samples are JSON"))
        })
        .collect()
}

fn person(v: &Value) -> Person {
    Person::new(v[0].as_str().unwrap(), v[1].as_str().unwrap())
}

fn read_as<T: serde::de::DeserializeOwned>(v: &Value) -> T {
    serde_json::from_value(v.clone()).unwrap_or_else(|e| panic!("{e}: {v}"))
}

/// The friend `who` as `how` says: `[presence, status, status text]`.
fn friend(who: &Person, how: &Value) -> Friend {
    let presence = match how[0].as_str() {
        Some("in_game") => Presence::InGame,
        _ => Presence::Offline,
    };
    Friend { id: who.id.clone(), name: who.name.clone(), presence, whereabouts: Whereabouts::Private, status: read_as(&how[1]), status_text: how[2].as_str().unwrap_or_default().into(), favourite_groups: vec!["group_0".into()], ..Default::default() }
}

/// What `sample`'s flow does: each step with its second, the texts filled in, and whom it is about. None: nothing starts it.
fn does(flow: &Flow, sample: &Value) -> Option<Vec<Value>> {
    let (when, now) = (&sample["when"], &sample["now"]);
    let flows = [flow.clone()];
    let mut e = Engine::default();
    e.account(Some(ME));
    let known: Known<'_> = &|_| Some(true);
    let kira = person(&json!(["usr_00000000-0000-4000-8000-0000000000b1", "Kira"]));
    let press = |cause| vec![Run::new(flow.id, NOON, Vec::new(), cause)];
    let runs = match when["is"].as_str().unwrap() {
        "friend" => {
            e.look(&flows, &[friend(&kira, &when["from"])], None, NOON - 60);
            e.look(&flows, &[friend(&kira, &when["to"])], None, NOON)
        }
        "request" => e.request(&flows, "not_1", &kira, true, NOON),
        "invited" => e.invited(&flows, "not_1", &kira, true, "The Great Pug", NOON),
        "clock" => {
            e.clock(&flows, NOON - 1, &|_| 0);
            e.clock(&flows, NOON, &|_| 0).0
        }
        "room" => {
            // Someone comes, goes, or the person goes to another world.
            let people = |v: &Value| v.as_array().unwrap().iter().map(person).collect::<Vec<_>>();
            for (n, at) in ["from", "to"].iter().enumerate() {
                let here = people(&when[at][1]);
                let runs = e.room(&flows, Some(Spot { location: when[at][0].as_str().unwrap(), people: &here }), known, NOON - 60 + 60 * n as i64);
                if n == 1 && !runs.is_empty() {
                    return Some(run(flow, runs[0].clone(), now));
                }
            }
            // Who comes and goes is told once it is sure.
            (1..60).find_map(|s| Some(e.left(&flows, known, NOON + s)).filter(|r| !r.is_empty())).unwrap_or_default()
        }
        "status" => {
            e.status(&flows, Some(read_as(&when["from"])), NOON - 60);
            e.status(&flows, Some(read_as(&when["to"])), NOON)
        }
        "parameter" => {
            let name = when["name"].as_str().unwrap();
            assert!(e.listens(&flows, NOON - 90));
            e.parameter(&flows, name, when["from"].as_i64().unwrap(), NOON - 60);
            e.parameter(&flows, name, when["to"].as_i64().unwrap(), NOON)
        }
        "midi" => {
            let what = What::Control(when["control"].as_u64().unwrap() as u8);
            assert_eq!(e.devices(&flows, NOON - 90).len(), 1);
            e.moved(&flows, "Pads", Moved { channel: 1, what, value: when["from"].as_u64().unwrap() as u16 }, NOON - 60);
            e.moved(&flows, "Pads", Moved { channel: 1, what, value: when["to"].as_u64().unwrap() as u16 }, NOON)
        }
        "osc" => {
            let (port, address) = (when["port"].as_u64().map(|p| p as u16), when["address"].as_str().unwrap());
            let values = |v: &Value| v.as_array().unwrap().iter().map(osc_value).collect::<Vec<_>>();
            assert_eq!(e.hears(&flows, NOON - 90).len(), 1);
            e.heard(&flows, port, address, &values(&when["from"]), NOON - 60);
            e.heard(&flows, port, address, &values(&when["to"]), NOON)
        }
        "felt" => {
            let felt = crate::senses::Felt { feel: serde_json::from_value(when["feel"].clone()).unwrap(), value: when["value"].as_i64() };
            assert_eq!(e.feels(&flows, NOON - 90), [felt.feel.clone()]);
            e.felt(&flows, &felt, NOON)
        }
        "press" => press(Cause::Press),
        "asked" => press(Cause::Asked { request: "r".into(), until: NOON + 60, status: when.get("status").filter(|s| !s.is_null()).map(read_as) }),
        is => panic!("{is}"),
    };
    runs.first().map(|r| run(flow, r.clone(), now))
}

fn osc_value(v: &Value) -> rosc::OscType {
    match v {
        Value::Bool(on) => rosc::OscType::Bool(*on),
        Value::Number(n) if n.is_i64() => rosc::OscType::Int(n.as_i64().unwrap() as i32),
        Value::Number(n) => rosc::OscType::Float(n.as_f64().unwrap() as f32),
        v => rosc::OscType::String(v.as_str().unwrap().into()),
    }
}

/// The made-up world at `at`, `now` saying what is otherwise than nothing.
fn moment(now: &Value, at: i64) -> Moment {
    let pair = |k: &str| now.get(k).map(person);
    let people = now.get("people").and_then(Value::as_array).map(|p| p.iter().map(person).collect::<Vec<_>>());
    let here = Here { now: at, my_status: now.get("my_status").map(read_as), room: people.map(|people| automations::Room { people }).ok_or(Why::PeopleUnknown) };
    let mut around = Around { world: pair("world"), access: now.get("access").map(read_as), avatar: pair("avatar"), my_text: now.get("my_text").and_then(Value::as_str).map(str::to_string), ..Default::default() };
    if let Some(them) = now.get("them") {
        around.them = Some(HashMap::from([(
            "usr_00000000-0000-4000-8000-0000000000b1".to_string(),
            They { groups: them.get("groups").map(read_as), status: them.get("status").map(read_as), text: them["text"].as_str().unwrap_or_default().into(), with_me: them["with_me"].as_bool() },
        )]));
    }
    // What came last, and from which second on: `[port, address, value, second]`.
    for last in now.get("osc").and_then(Value::as_array).into_iter().flatten().filter(|l| at - NOON >= l[3].as_i64().unwrap()) {
        let key = (last[0].as_u64().map(|p| p as u16), last[1].as_str().unwrap().to_string());
        around.osc.insert(key, osc::Arg::of(&osc_value(&last[2])).unwrap());
    }
    // What it feels, whether it is so, and from which second on.
    for felt in now.get("felt").and_then(Value::as_array).into_iter().flatten().filter(|f| at - NOON >= f[2].as_i64().unwrap()) {
        around.felt.insert(serde_json::from_value(felt[0].clone()).unwrap(), felt[1].as_bool().unwrap());
    }
    for (name, on) in now.get("switches").and_then(Value::as_object).into_iter().flatten() {
        if (on[0].as_i64().unwrap()..on[1].as_i64().unwrap()).contains(&(at - NOON)) {
            around.switches.insert(name.clone());
        }
    }
    Moment::new(here, now["playing"].as_bool().unwrap_or(true), around, &|_| 0)
}

fn run(flow: &Flow, mut run: Run, now: &Value) -> Vec<Value> {
    let facts = Facts { time: "12:00".into(), world: "The Great Pug".into(), people: Some(3), avatar: "Rex".into(), access: "Friends".into(), friends: "Kira".into(), status: "Join me".into(), text: "karaoke".into() };
    let (verdict, people) = flow.judge(&run.people, &moment(now, run.at));
    match verdict {
        Verdict::Act => run.people = people,
        Verdict::No(why) if !flow.otherwise.is_empty() => run.otherwise = Some(why),
        _ => return Vec::new(),
    }
    let steps = flow.steps_of(&run).to_vec();
    let (mut walk, mut at, mut who, mut out) = (Walk::default(), NOON, run.people.clone(), Vec::new());
    while out.len() < 40 {
        match walk.next(&steps, &mut who, at, |checks, people| Flow::holds(checks, people, &moment(now, at))) {
            Next::End => break,
            Next::Rest { until } => at = until,
            Next::Do { list, at: n, .. } => {
                match &list[n] {
                    Step::Wait { seconds } => at += i64::from(*seconds),
                    Step::Until { check, minutes } => {
                        let end = at + i64::from(*minutes) * 60;
                        while at < end && Flow::come(check, &who, &moment(now, at)).is_err() {
                            at += 1;
                        }
                        if at >= end {
                            out.push(json!([at - NOON, "left"]));
                            break;
                        }
                    }
                    step => {
                        let mut step = step.clone();
                        if let Step::Tell { text } = &mut step {
                            *text = Flow::told(text, &run, &facts);
                        }
                        let names: Vec<&str> = who.iter().map(|p| p.name.as_str()).collect();
                        out.push(json!([at - NOON, step, names]));
                    }
                }
                walk.done();
            }
        }
    }
    out
}

/// Every sample of every kind is read and does what it did when it was released. A sample is never changed to suit the program: a block
/// that is to do something else is a new version of it. (`ORBITERS_NEW_SAMPLES=1`, with this test alone, writes what the samples without
/// `does` do.)
#[test]
fn what_was_ever_written_does_what_it_did() {
    let new = std::env::var_os("ORBITERS_NEW_SAMPLES").is_some();
    for (kind, mut all) in samples() {
        for sample in &mut all {
            let name = sample["name"].as_str().unwrap().to_string();
            let flow = read(&sample["flow"].to_string()).unwrap_or_else(|| panic!("{kind} {name} is read"));
            assert!(!flow.later(), "{name}: {flow:?}");
            assert_eq!(flow.valid(), Ok(()), "{name}");
            assert_eq!((flow.kind, flow.needs()), (kind, kind), "{name}");
            let does = does(&flow, sample).map_or(Value::Null, Value::Array);
            assert_eq!(does.is_null(), sample.get("starts") == Some(&json!(false)), "{name}: a sample that starts nothing says so");
            if new && sample.get("does").is_none() {
                sample["does"] = does;
                continue;
            }
            assert_eq!(does, sample["does"], "kind {kind}, {name}: it does something else than when it was released");
        }
        if new {
            let text = format!("[\n{}\n]\n", all.iter().map(|s| format!("  {s}")).collect::<Vec<_>>().join(",\n"));
            std::fs::write(format!("{DIR}/kind-{kind}.json"), text).unwrap();
        }
    }
}

/// Each block of each version has a sample, of the kind that first had it.
#[test]
fn every_block_has_a_sample() {
    let mut found = BTreeSet::new();
    for (kind, all) in samples() {
        for sample in all {
            for part in ["start", "only_if", "steps", "otherwise"] {
                blocks_in(&sample["flow"][part], &mut |sort, raw| {
                    found.insert((sort, raw[sort.tag()].as_str().unwrap().to_string(), raw.as_object().and_then(version).unwrap(), kind));
                });
            }
        }
    }
    let missing: Vec<_> = BLOCKS.iter().filter(|(sort, name, v, kind)| !found.contains(&(*sort, name.to_string(), u64::from(*v), *kind))).collect();
    assert!(missing.is_empty(), "no sample of {missing:?}");
    assert!(RELEASED.iter().enumerate().all(|(i, r)| r.0 as usize == i + 1));
}

/// An older flow is brought forward one kind at a time, and then holds every value there is: nothing is left to a default of today.
#[test]
fn an_older_flow_brought_forward_leaves_nothing_out() {
    for (kind, all) in samples() {
        for sample in all {
            let mut value = sample["flow"].clone();
            for from in 1..=KIND {
                forward(from, &mut value);
                let read: Flow = serde_json::from_value(value.clone()).unwrap();
                assert!(!read.later(), "{kind}: {value}");
            }
            let flow = read(&value.to_string()).unwrap();
            assert_eq!(serde_json::to_value(&flow).unwrap(), value, "{}", sample["name"]);
            assert_eq!(Some(flow), read(&sample["flow"].to_string()), "{}", sample["name"]);
        }
    }
}

/// A block of a later version is kept as it came, wherever it stands; the flow is shown, says so, and never runs.
#[test]
fn what_is_not_known_is_kept_and_never_run() {
    let flow = |start: Value, only_if: Value, steps: Value| {
        json!({ "kind": 6, "id": 7, "account": ME, "name": "It", "start": start, "only_if": only_if, "steps": steps, "otherwise": [], "on": true, "since": 1, "until": null, "once": false, "rest": 0, "by": "me", "made_at": 1, "stopped": false, "ran": 0, "last": null })
    };
    let press = json!({ "on": "press", "v": 1 });
    let tell = json!({ "do": "tell", "v": 1, "text": "" });
    for (name, f) in [
        ("a start", flow(json!({ "on": "osc", "v": 1, "address": "/x" }), json!([]), json!([tell]))),
        ("a step", flow(press.clone(), json!([]), json!([tell, { "do": "sing", "v": 1, "song": { "b": 2, "a": [1, null] } }]))),
        ("a later version of a step", flow(press.clone(), json!([]), json!([{ "do": "tell", "v": 2, "text": "" }]))),
        ("a field", flow(press.clone(), json!([]), json!([{ "do": "tell", "v": 1, "text": "", "loud": true }]))),
        ("a value", flow(press.clone(), json!([]), json!([{ "do": "sound", "v": 1, "sound": "gong" }]))),
        ("a check", flow(press.clone(), json!([{ "if": "raining", "v": 1 }]), json!([tell]))),
        ("a check joined by or", flow(press.clone(), json!([{ "if": "playing", "v": 1 }, { "or": { "if": "raining", "v": 3 } }]), json!([tell]))),
        ("one in a repeat", flow(press.clone(), json!([]), json!([{ "do": "loop", "v": 1, "how": { "how": "times", "times": 2 }, "steps": [{ "do": "sing", "v": 1 }] }]))),
        ("a repeat of another kind", flow(press.clone(), json!([]), json!([{ "do": "loop", "v": 1, "how": { "how": "each", "of": "friends" }, "steps": [tell] }]))),
    ] {
        let read_back = read(&f.to_string()).unwrap_or_else(|| panic!("{name} is read"));
        assert!(read_back.later() && !read_back.known() && !read_back.live(5) && read_back.valid().is_err(), "{name}");
        assert_eq!(serde_json::to_value(&read_back).unwrap(), f, "{name} is written back as it came");
        assert!(!read_back.sentence().is_empty());
        assert!(uses(&read_back).values().any(Option::is_none), "{name}");
        assert_eq!(super::super::read(&[(7, f.to_string())]), (vec![], vec![(7, "It".to_string())]), "{name}");
    }
    // Something of the flow itself that is not known: kept aside whole.
    let mut f = flow(press, json!([]), json!([tell]));
    assert!(read(&f.to_string()).is_some_and(|f| f.known()));
    f["only_on"] = json!("holidays");
    assert!(read(&f.to_string()).is_none());
}

/// Whatever is in a file, reading it ends, and what was read can be written.
#[test]
fn nothing_written_stops_the_program() {
    let whole = |n: usize| {
        let (open, close) = (r#"{"do":"loop","v":1,"how":{"how":"times","times":1},"steps":["#.repeat(n), "]}".repeat(n));
        format!(r#"{{"kind":6,"id":1,"account":"","start":{{"on":"press"}},"steps":[{open}{{"do":"picture"}}{close}],"on":false}}"#)
    };
    assert!(read(&whole(5)).is_some_and(|f| f.valid().is_ok()));
    assert!(read(&whole(12)).is_some_and(|f| !f.later() && f.valid().is_err()));
    assert!(read(&whole(40)).is_none() && read(&whole(4_000)).is_none(), "deeper than anything is");
    assert!(read(&"[".repeat(400_000)).is_none() && read(&" ".repeat(WRITTEN_MOST + 1)).is_none());
    // Every sample with one thing of it changed.
    let odd = [Value::Null, json!(-1), json!(1e300), json!(""), json!([]), json!({}), json!([[]]), json!({ "do": "tell" }), json!(u64::MAX)];
    fn count(v: &Value) -> usize {
        1 + match v { Value::Array(a) => a.iter().map(count).sum(), Value::Object(o) => o.values().map(count).sum(), _ => 0 }
    }
    fn change(v: &mut Value, n: &mut usize, to: &Value) {
        if *n == 0 {
            *v = to.clone();
        }
        *n = n.wrapping_sub(1);
        match v {
            Value::Array(a) => a.iter_mut().for_each(|v| if *n < usize::MAX / 2 { change(v, n, to) }),
            Value::Object(o) => o.values_mut().for_each(|v| if *n < usize::MAX / 2 { change(v, n, to) }),
            _ => {}
        }
    }
    let mut tried = 0;
    for (kind, all) in samples() {
        for sample in all {
            for n in 0..count(&sample["flow"]) {
                let (mut f, mut at) = (sample["flow"].clone(), n);
                change(&mut f, &mut at, &odd[(tried + kind as usize) % odd.len()]);
                tried += 1;
                if let Some(flow) = read(&f.to_string()) {
                    let _ = (flow.valid(), flow.sentence(), uses(&flow), flow.needs());
                    assert_eq!(read(&serde_json::to_string(&flow).unwrap()).as_ref(), Some(&flow));
                }
            }
        }
    }
    assert!(tried > 500, "{tried}");
}
