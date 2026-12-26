//! OSC in flows: what starts one, once; what a check holds by; what goes out.

use super::super::*;
use super::*;

const ME: &str = "usr_00000000-0000-4000-8000-0000000000aa";

fn port(n: &str) -> Ear {
    Ear::Port { port: Person::new(n, "Lamp"), others: false }
}

fn on(id: u64, from: Ear, address: &str, is: Heard) -> Flow {
    Flow { id, account: ME.into(), on: true, ..Flow::new(Start::Osc { from, address: address.into(), is }, vec![Step::Tell { text: String::new() }]) }
}

fn number(is: Goes) -> Heard {
    Heard::Number { is }
}

fn engine(flows: &[Flow]) -> Engine {
    let mut e = Engine::default();
    e.account(Some(ME));
    e.hears(flows, 0);
    e
}

fn ids(runs: Vec<Run>) -> Vec<u64> {
    runs.iter().map(|r| r.flow).collect()
}

#[test]
fn a_message_starts_the_flows_that_wait_for_it() {
    let flows = [
        on(1, port("9010"), "/lamp/*", Heard::Any),
        on(2, port("9010"), "/lamp/level", number(Goes::Above { than: 500 })),
        on(3, port("9010"), "/lamp/on", number(Goes::On)),
        on(4, port("9010"), "/lamp/name", Heard::Text { text: "Kitchen".into() }),
        on(5, port("9011"), "/lamp/on", number(Goes::On)),
        on(6, Ear::Avatar, "/lamp/on", number(Goes::On)),
        on(7, port("9010"), "/lamp/level", number(Goes::Changes)),
    ];
    let mut e = engine(&flows);
    let mut heard = |port, address: &str, value: OscType, at| ids(e.heard(&flows, port, address, &[value], at));
    // Each address by itself; a stream of messages once.
    assert_eq!(heard(Some(9010), "/lamp/on", OscType::Bool(true), 10), [1, 3]);
    assert_eq!(heard(Some(9010), "/lamp/on", OscType::Bool(true), 10), [0u64; 0]);
    assert_eq!(heard(Some(9010), "/lamp/on", OscType::Int(0), 11), [0u64; 0]);
    assert_eq!(heard(Some(9010), "/lamp/on", OscType::Float(1.0), 12), [3], "a press each time, however fast");
    assert_eq!(heard(Some(9010), "/lamp/on", OscType::Float(1.0), 20), [1], "after a pause it is another message");
    assert_eq!(heard(Some(9011), "/lamp/on", OscType::Bool(true), 20), [5]);
    assert_eq!(heard(None, "/lamp/on", OscType::Bool(true), 20), [6]);
    assert_eq!(heard(Some(9010), "/door", OscType::Bool(true), 20), [0u64; 0]);
    // From which side the first came is not known; then once at each crossing.
    assert_eq!(heard(Some(9010), "/lamp/level", OscType::Float(0.7), 30), [1]);
    assert_eq!(heard(Some(9010), "/lamp/level", OscType::Float(0.2), 40), [1, 7]);
    assert_eq!(heard(Some(9010), "/lamp/level", OscType::Float(0.6), 50), [1, 2, 7]);
    // Around the limit it trembles.
    for (n, v) in [0.501, 0.499, 0.502, 0.4985, 0.51].into_iter().enumerate() {
        assert_eq!(heard(Some(9010), "/lamp/level", OscType::Float(v), 51 + n as i64), [0u64; 0], "{v}");
    }
    assert_eq!(heard(Some(9010), "/lamp/level", OscType::Float(0.3), 56), [0u64; 0]);
    assert_eq!(heard(Some(9010), "/lamp/level", OscType::Float(0.8), 57), [2]);
    // A text, when it comes to it.
    assert_eq!(heard(Some(9010), "/lamp/name", OscType::String("Hall".into()), 60), [1]);
    assert_eq!(heard(Some(9010), "/lamp/name", OscType::String("Kitchen ".into()), 61), [4]);
    assert_eq!(heard(Some(9010), "/lamp/name", OscType::String("Kitchen".into()), 62), [0u64; 0]);
}

/// A sender that repeats the same value all the time is no stream of changes: the one change among them starts it.
#[test]
fn a_change_among_repeated_values_is_seen() {
    let flows = [on(1, port("9010"), "/a", number(Goes::Changes))];
    let mut e = engine(&flows);
    for t in 0..100 {
        assert!(e.heard(&flows, Some(9010), "/a", &[OscType::Int(1)], t / 10).is_empty());
    }
    assert_eq!(e.heard(&flows, Some(9010), "/a", &[OscType::Int(2)], 10).len(), 1);
}

#[test]
fn only_what_is_asked_for_is_heard_and_kept() {
    let check = |from: Ear, address: &str| Check::More(More::Osc { from, address: address.into(), is: number(Goes::On), not: false });
    let mut other = on(2, port("9010"), "/lamp/*", Heard::Any);
    other.start = Start::Press;
    other.only_if = vec![check(port("9012"), "/door")];
    let flows = [on(1, port("9010"), "/lamp/*", Heard::Any), on(3, port("9010"), "/lamp/*", number(Goes::On)), other];
    let mut e = Engine::default();
    e.account(Some(ME));
    assert!(e.at_rest() && e.heard(&flows, Some(9010), "/lamp/on", &[], 1).is_empty(), "nothing is heard before it is asked for");
    let wants: Vec<(Option<u16>, String)> = e.hears(&flows, 1).iter().map(|w| (w.port, w.only.clone())).collect();
    assert_eq!(wants, [(Some(9010), "/lamp/*".to_string()), (Some(9012), "/door".to_string())], "each once");
    assert!(e.last_heard(&flows[2]).is_empty());
    e.heard(&flows, Some(9012), "/door", &[OscType::Int(1)], 2);
    let last = e.last_heard(&flows[2]);
    let holds = |from: &Ear, address: &str, is: &Heard, not| holds(&last, from, address, is, not);
    assert_eq!(holds(&port("9012"), "/door", &number(Goes::On), false), Ok(()));
    assert_eq!(holds(&port("9012"), "/door", &number(Goes::On), true), Err(Why::Osc { address: "/door".into(), is: "1".into() }));
    assert_eq!(holds(&port("9012"), "/gate", &number(Goes::On), true), Err(Why::OscUnknown { address: "/gate".into() }), "nothing came: neither so nor not so");
    // No address without end is kept.
    for n in 0..2_000 {
        e.heard(&flows, Some(9010), &format!("/lamp/{n}"), &[], 3);
    }
    assert!(e.osc.kept.len() <= KEPT_MOST);
    assert!(e.hears(&[], 4).is_empty() && e.at_rest() && e.osc.kept.is_empty());
}

#[test]
fn what_a_flow_sends_starts_others_and_never_itself() {
    let flows = [on(1, port("9010"), "/a", Heard::Any), on(2, port("9010"), "/a", Heard::Any)];
    let mut e = engine(&flows);
    e.makes(&Run::new(1, 5, Vec::new(), Cause::Press), made("/a"), 5);
    let runs = e.heard(&flows, Some(9010), "/a", &[], 5);
    assert_eq!((runs.len(), runs[0].flow, runs[0].chain.clone()), (1, 2, vec![1]));
    assert_eq!(made("/avatar/parameters/VF12_Hat"), Made::Parameter("Hat".into()));
}

#[test]
fn what_an_avatar_says_while_it_loads_starts_nothing() {
    let flows = [on(1, Ear::Avatar, "/avatar/parameters/*", number(Goes::On))];
    let mut e = engine(&flows);
    e.avatar_loads(100);
    assert!(e.heard(&flows, None, "/avatar/parameters/Hat", &[OscType::Bool(true)], 101).is_empty());
    assert!(e.heard(&flows, None, "/avatar/parameters/Tail", &[OscType::Bool(true)], 112).is_empty(), "late, and still how it is");
    e.heard(&flows, None, "/avatar/parameters/Hat", &[OscType::Bool(false)], 113);
    assert_eq!(e.heard(&flows, None, "/avatar/parameters/Hat", &[OscType::Bool(true)], 114).len(), 1);
}

#[test]
fn what_came_goes_on_in_the_steps_after_it() {
    let run = Run::new(1, 0, Vec::new(), Cause::Osc { address: "/a".into(), values: vec![Arg::Decimal { to: 500 }, Arg::Text { to: "x {value}".into() }] });
    let sent = sends(&[Arg::Whole { to: 3 }, Arg::Came, Arg::Text { to: "is {value}".into() }], &run).unwrap();
    assert_eq!(sent, [OscType::Int(3), OscType::Float(0.5), OscType::String("x {value}".into()), OscType::String("is 0.5".into())], "what came is never read again");
    assert_eq!(sends(&[Arg::Came], &Run::new(1, 0, Vec::new(), Cause::Press)), None);
    let knob = Run::new(1, 0, Vec::new(), Cause::Parameter { name: "Glow".into(), to: 250 });
    assert_eq!(sends(&[Arg::Came], &knob), Some(vec![OscType::Float(0.25)]));
    assert_eq!(Flow::told("It is {value}", &knob, &Facts::default()), "It is 0.25");
}

#[test]
fn a_flow_with_osc_is_checked_before_it_is_kept() {
    let sends = |id: &str, address: &str| Step::Osc { to: Mouth::Program { program: Person::new(id, "") }, address: address.into(), values: vec![Arg::Whole { to: 1 }] };
    let ok = |start: Start, step: Step| Flow::new(start, vec![step]).valid().is_ok();
    let heard = |n: &str, address: &str| Start::Osc { from: port(n), address: address.into(), is: Heard::Any };
    assert!(ok(heard("9010", "/a/*"), sends("9011", "/a/b")));
    assert!(!ok(heard("9010", "/a/*"), sends("9010", "/a/b")), "to itself");
    assert!(ok(heard("9010", "/a/*"), sends("9010", "/c")));
    assert!(ok(heard("9010", "/a/*"), sends("192.168.1.20:9010", "/a/b")));
    for bad in ["", "0", "70000", "8.8.8.8:9000", "lamp", "[::1]:9000"] {
        assert!(!ok(Start::Press, sends(bad, "/a")), "{bad}");
    }
    for bad in ["", "a", "/", "/a b", "/a/*"] {
        assert!(!ok(Start::Press, sends("9010", bad)), "{bad}");
    }
    assert!(!ok(heard("", "/a"), Step::Sound { sound: Sound::Boop }) && !ok(heard("9010", ""), Step::Sound { sound: Sound::Boop }));
    let sends_it = |start| Flow::new(start, vec![Step::Osc { to: Mouth::Avatar, address: "/a".into(), values: vec![Arg::Came] }]);
    assert!(sends_it(Start::Press).valid().is_err() && sends_it(heard("9010", "/b")).valid().is_ok());
    let f = sends_it(heard("9010", "/b"));
    assert_eq!((f.needs(), plain(&f.sentence())), (7, "When /b comes from Lamp, send /a what came to VRChat".to_string()));
    let kept = serde_json::to_string(&f).unwrap();
    assert_eq!(form::read(&kept).unwrap(), f);
}

/// A parameter: the first change is seen, a dial's steps are near what was chosen, and another upload changes nothing.
#[test]
fn the_avatars_parameters_are_known_by_what_they_are() {
    let start = |id, name: &str, is| Flow { id, account: ME.into(), on: true, ..Flow::new(Start::Parameter { name: name.into(), is }, vec![Step::Tell { text: String::new() }]) };
    let flows = [start(1, "VF3_Glow", Goes::Above { than: 500 }), start(2, "Glow", Goes::Equal { to: 200 })];
    let mut e = engine(&flows);
    e.listens(&flows, 0);
    assert!(e.asks_parameters() && e.listens_to("VF88_Glow"));
    e.said([("VF88_Glow", 100), ("Hat", 1_000)]);
    assert!(!e.asks_parameters());
    assert_eq!(ids(e.parameter(&flows, "VF88_Glow", 700, 10)), [1], "the first change");
    assert_eq!(ids(e.parameter(&flows, "VF88_Glow", 498, 11)), [0u64; 0]);
    assert_eq!(ids(e.parameter(&flows, "VF88_Glow", 503, 12)), [0u64; 0], "it trembles");
    assert_eq!(ids(e.parameter(&flows, "VF88_Glow", 202, 13)), [2], "51 of a dial's 255");
    e.avatar_loads(100);
    assert!(e.parameter(&flows, "VF9_Glow", 200, 110).is_empty(), "an avatar slow to say how it is");
    assert_eq!([plain_name("VF1_A_B"), plain_name("VF_A"), plain_name("VF1_"), plain_name("VFX1_A")], ["A_B", "VF_A", "VF1_", "VFX1_A"]);
}
