use super::engine::{changed, Engine, Out, Source, Template};
use super::*;
use rosc::{OscMessage, OscType};
use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};

fn port(port: u16) -> From {
    From::Port { port, others: false, only: None }
}

fn route(id: u64, from: From, only: &str, to: Place, path: &str) -> Route {
    let mut r = Route { id, on: true, only: only.into(), ..Route::new(from, to) };
    r.to[0].path = path.into();
    r
}

fn to(p: u16) -> Place {
    Place::Port { port: p }
}

fn says(addr: &str, v: impl Into<OscType>) -> OscMessage {
    OscMessage { addr: addr.into(), args: vec![v.into()] }
}

const ME: Ipv4Addr = Ipv4Addr::LOCALHOST;

fn engine(routes: &[Route]) -> Engine {
    let mut e = Engine::default();
    e.run(routes, &Here::new(), 0);
    e
}

/// What one message makes, as `(address, values)`.
fn one(e: &mut Engine, source: Source, m: OscMessage, now: u64) -> Vec<(String, Vec<OscType>)> {
    let mut out = Vec::new();
    e.take(&source, ME, &[m], now, &mut out);
    out.into_iter().map(|o| (o.message.addr, o.message.args)).collect()
}

#[test]
fn a_pattern_takes_what_it_says_and_meets_what_it_could_be() {
    let takes = |p: &str, t: &str| Glob::new(p).takes(t).map(|v| v.join("|"));
    assert_eq!(takes("/a/b", "/a/b"), Some(String::new()));
    assert_eq!(takes("/a/b", "/a/bc"), None);
    assert_eq!(takes("*", "/a/b"), Some("/a/b".into()));
    assert_eq!(takes("/face/*", "/face/eye/left"), Some("eye/left".into()));
    assert_eq!(takes("/face/*/x", "/face/eye/x"), Some("eye".into()));
    assert_eq!(takes("/face/*/x", "/face/x"), None);
    assert_eq!(takes("/*/of/*", "/a/of/b/of/c"), Some("a|b/of/c".into()));
    assert_eq!(takes("/face/*", "/Face/x"), None, "as VRChat: case counts");
    let meets = |a: &str, b: &str| {
        assert_eq!(Glob::new(a).meets(&Glob::new(b)), Glob::new(b).meets(&Glob::new(a)), "{a} {b}");
        Glob::new(a).meets(&Glob::new(b))
    };
    for (a, b, both) in [("/a", "/a", true), ("/a", "/b", false), ("*", "/b", true), ("/a/*", "/*/b", true), ("/a/*", "/b/*", false), ("/a*c", "/ab", false), ("/a*c", "/a*bc", true), ("/x/*/y", "/x/y", false), ("*", "*", true)] {
        assert_eq!(meets(a, b), both, "{a} {b}");
    }
}

#[test]
fn a_message_goes_on_under_the_name_asked_for() {
    let mut r = route(1, From::Avatar, "FaceTracking/*", to(9010), "/face/*");
    r.change = Change { scale: Some(Scale { from: [0.0, 1.0], to: [0.0, 255.0] }), send_as: As::Whole, ..Change::default() };
    let mut e = engine(&[r]);
    assert_eq!(one(&mut e, Source::Avatar, says("/avatar/parameters/FaceTracking/JawOpen", 0.42f32), 1), [("/face/JawOpen".to_string(), vec![OscType::Int(107)])]);
    assert!(one(&mut e, Source::Avatar, says("/avatar/parameters/Hat", true), 2).is_empty(), "not asked for");
    assert!(one(&mut e, Source::Port(9001), says("/avatar/parameters/FaceTracking/JawOpen", 0.42f32), 3).is_empty(), "from elsewhere");
    assert!(e.takes_avatar("/avatar/parameters/FaceTracking/X") && !e.takes_avatar("/avatar/parameters/Hat"));

    // To the avatar, a name is a parameter; with a slash first, an address of VRChat's.
    let mut e = engine(&[route(1, port(9020), "music/level", Place::Avatar, "AudioLevel"), route(2, port(9020), "/say", Place::Avatar, "/chatbox/input")]);
    assert_eq!(one(&mut e, Source::Port(9020), says("/music/level", 0.5f32), 1)[0].0, "/avatar/parameters/AudioLevel");
    assert_eq!(one(&mut e, Source::Port(9020), says("/say", "hi".to_string()), 1)[0].0, "/chatbox/input");
    // As it came, every kind of value with it.
    let mut e = engine(&[route(1, port(9020), "", to(9010), "")]);
    let m = OscMessage { addr: "/x".into(), args: vec![OscType::Blob(vec![1, 2]), OscType::Nil, OscType::Long(5), OscType::String("é".into())] };
    assert_eq!(one(&mut e, Source::Port(9020), m.clone(), 1), [(m.addr, m.args)]);
}

#[test]
fn parts_and_values_move_between_the_address_and_what_is_sent() {
    let of = |path: &str, came: OscMessage| {
        let mut e = engine(&[route(1, port(9020), "", to(9010), path)]);
        one(&mut e, Source::Port(9020), came, 1).pop()
    };
    let m = || OscMessage { addr: "/cue/7/fire".into(), args: vec![OscType::Float(0.5), OscType::Int(3)] };
    assert_eq!(of("/go/%2", m()).unwrap().0, "/go/7");
    assert_eq!(of("/go/%4/%5", m()).unwrap().0, "/go/0.5/3", "past its parts, its values");
    assert_eq!(of("/go/%%1", m()).unwrap().0, "/go/%1");
    assert_eq!(of("/go/%6", m()), None, "it has no sixth");
    assert_eq!(of("/go=%2,on,0.25", m()).unwrap(), ("/go".into(), vec![OscType::Int(7), OscType::String("on".into()), OscType::Float(0.25)]));
    let t = Template::new(&To { place: to(1), path: "/a=1".into() });
    assert!(format!("{t:?}").contains("values: Some"));
}

#[test]
fn a_value_is_scaled_bounded_and_made_what_is_asked() {
    let c = |c: Change, v: OscType| changed(&c, &v);
    let scale = Change { scale: Some(Scale { from: [0.0, 1.0], to: [1.0, -1.0] }), ..Change::default() };
    assert_eq!(c(scale, OscType::Float(0.25)), Some(OscType::Float(0.5)));
    assert_eq!(c(scale, OscType::Bool(true)), Some(OscType::Float(-1.0)));
    assert_eq!(c(scale, OscType::Int(1)), Some(OscType::Int(-1)), "still whole");
    assert_eq!(c(scale, OscType::String("x".into())), None);
    assert_eq!(c(scale, OscType::Float(f32::NAN)), None);
    let flat = Change { scale: Some(Scale { from: [1.0, 1.0], to: [3.0, 9.0] }), ..Change::default() };
    assert_eq!(c(flat, OscType::Float(7.0)), Some(OscType::Float(3.0)));
    let kept = Change { least: Some(-1.0), most: Some(1.0), ..Change::default() };
    assert_eq!(c(kept, OscType::Float(4.0)), Some(OscType::Float(1.0)));
    assert_eq!(c(kept, OscType::Float(-4.0)), Some(OscType::Float(-1.0)));
    assert_eq!(c(kept, OscType::Float(0.3)), Some(OscType::Float(0.3)));
    let a = |send_as| Change { send_as, ..Change::default() };
    assert_eq!(c(a(As::OnOff), OscType::Float(0.6)), Some(OscType::Bool(true)));
    assert_eq!(c(a(As::Whole), OscType::Float(1e30)), Some(OscType::Int(i32::MAX)));
    assert_eq!(c(a(As::Decimal), OscType::Bool(true)), Some(OscType::Float(1.0)));
}

#[test]
fn only_when_it_changes_sends_a_value_once_a_place() {
    let mut r = route(1, port(9020), "", to(9010), "");
    r.change.changed = true;
    r.to.push(To { place: to(9011), path: "/other".into() });
    let mut e = engine(&[r]);
    assert_eq!(one(&mut e, Source::Port(9020), says("/x", 1.0f32), 0).len(), 2);
    assert_eq!(one(&mut e, Source::Port(9020), says("/x", 1.0f32), 5_000).len(), 0);
    assert_eq!(one(&mut e, Source::Port(9020), says("/x", 2.0f32), 5_001).len(), 2);
    assert_eq!(one(&mut e, Source::Port(9020), says("/x", 1.0f32), 5_002).len(), 2);
}

#[test]
fn a_muted_route_shows_and_sends_nothing() {
    let mut r = route(1, port(9020), "", to(9010), "/y");
    r.muted = true;
    let mut e = engine(&[r]);
    e.watched = true;
    assert!(one(&mut e, Source::Port(9020), says("/x", 1.0f32), 1).is_empty());
    let live = &e.live(1)[0];
    assert_eq!((live.count, live.values[0].came.as_str(), live.values[0].to.as_str()), (1, "1", "/y"));
}

#[test]
fn other_devices_are_heard_only_when_asked_and_only_the_one_named() {
    let far = Ipv4Addr::new(192, 168, 1, 5);
    let from = |others, only| From::Port { port: 9020, others, only };
    for (f, near_is, far_is, other_is) in [(from(false, None), 1, 0, 0), (from(false, Some(far)), 1, 0, 0), (from(true, None), 1, 1, 1), (from(true, Some(far)), 1, 1, 0)] {
        let mut e = engine(&[route(1, f, "", to(9010), "")]);
        let mut n = |ip| {
            let mut out = Vec::new();
            e.take(&Source::Port(9020), ip, &[says("/x", 1.0f32)], 1, &mut out);
            out.len()
        };
        assert_eq!((n(ME), n(far), n(Ipv4Addr::new(192, 168, 1, 6))), (near_is, far_is, other_is));
    }
}

/// Which of them run, as `check` says.
fn runs(routes: &[Route], first: &[u64]) -> Vec<bool> {
    check(routes, &Here { own: Some(5555), mine: vec![Ipv4Addr::new(192, 168, 1, 2)], ..Here::new() }, first).iter().map(Result::is_ok).collect()
}

#[test]
fn a_route_back_to_its_own_source_never_runs() {
    let own = Place::Device { ip: Ipv4Addr::new(192, 168, 1, 2), port: 9020 };
    for r in [
        route(1, From::Avatar, "", Place::Avatar, ""),
        route(1, From::Avatar, "Hat", Place::Avatar, "Hat"),
        route(1, From::Avatar, "Hat*", Place::Avatar, "Hat/*"),
        route(1, From::Avatar, "/avatar/parameters/A*", Place::Avatar, "/avatar/parameters/%3"),
        // VRChat's own ports are the avatar by another name.
        route(1, port(VRCHAT_SENDS_TO), "", to(9000), ""),
        route(1, From::Avatar, "", to(9000), ""),
        route(1, port(9020), "", to(9020), ""),
        route(1, port(9020), "/a/*", to(9020), "/a/b=1"),
        route(1, port(9020), "", Place::Device { ip: Ipv4Addr::LOCALHOST, port: 9020 }, ""),
        route(1, port(9020), "", own, ""),
    ] {
        assert_eq!(check(&[r.clone()], &Here { mine: vec![Ipv4Addr::new(192, 168, 1, 2)], ..Here::new() }, &[]), [Err(No::Circle { with: vec![] })], "{r:?}");
        let off = Route { on: false, ..r };
        assert!(!runs(&[off], &[])[0], "said before it is turned on");
    }
    // Another name is another thing.
    assert_eq!(runs(&[route(1, From::Avatar, "Hat", Place::Avatar, "Hood")], &[]), [true]);
    assert_eq!(runs(&[route(1, port(9020), "/a", to(9020), "/b")], &[]), [true]);
}

#[test]
fn routes_that_would_go_in_a_circle_together_do_not_all_run() {
    let ring = |n: u64| route(n, port(9100 + n as u16), "", to(9100 + (n % 3 + 1) as u16), "");
    let three = [ring(1), ring(2), ring(3)];
    assert_eq!(runs(&three, &[]), [true, true, false]);
    assert_eq!(runs(&three, &[2, 3]), [false, true, true], "those that run go on");
    let names = check(&three, &Here::new(), &[]).pop().unwrap().unwrap_err();
    assert_eq!(names, No::Circle { with: vec!["Port 9101 to port 9102".into(), "Port 9102 to port 9103".into()] });
    // One of them off, or taking another address, and there is none.
    let mut off = three.clone();
    off[0].on = false;
    assert_eq!(runs(&off, &[]), [false, true, true], "and the one off is told so");
    let mut other = three.clone();
    other[1].only = "/a".into();
    other[1].to[0].path = "/b".into();
    other[2].only = "/a".into();
    assert_eq!(runs(&other, &[]), [true, true, true]);
    // Through the avatar: it says what is written to it.
    let through = [route(1, port(9020), "", Place::Avatar, "Hat"), route(2, From::Avatar, "H*", to(9020), "")];
    assert_eq!(runs(&through, &[]), [true, false]);
    let past = [through[0].clone(), route(2, From::Avatar, "Hood", to(9020), "")];
    assert_eq!(runs(&past, &[]), [true, true]);
}

#[test]
fn what_cannot_run_says_why() {
    let here = Here { own: Some(5555), ..Here::new() };
    let no = |r: Route| check(&[r], &here, &[]).pop().unwrap().unwrap_err();
    assert_eq!(no(route(1, port(9000), "", to(9010), "")), No::VrchatsPort { port: 9000 });
    assert_eq!(no(route(1, port(9020), "", to(5555), "")), No::OwnPort { port: 5555 });
    assert_eq!(no(route(1, port(0), "", to(9010), "")), No::Unfinished);
    assert_eq!(no(route(1, port(9020), "", to(0), "")), No::Unfinished);
    let ip = Ipv4Addr::new(8, 8, 8, 8);
    assert_eq!(no(route(1, port(9020), "", Place::Device { ip, port: 9 }, "")), No::Far { ip });
    assert_eq!(no(Route { kind: KIND + 1, ..route(1, port(9020), "", to(9010), "") }), No::Newer);
    assert_eq!(check(&[route(1, port(9020), "", Place::Device { ip: Ipv4Addr::new(10, 0, 0, 7), port: 9 }, "")], &here, &[]), [Ok(())]);
}

/// Programs outside: what each port they listen on sends back, and where, after how long.
struct World<'a> {
    engine: Engine,
    now: u64,
    /// On their way to a source of ours: when, where, what.
    coming: VecDeque<(u64, Source, OscMessage)>,
    #[allow(clippy::type_complexity)]
    outside: Box<dyn FnMut(&Out, &mut Vec<(Source, OscMessage)>) + 'a>,
    delay: u64,
    sent: Vec<(u64, Out)>,
}

impl World<'_> {
    fn new<'a>(routes: &[Route], delay: u64, outside: impl FnMut(&Out, &mut Vec<(Source, OscMessage)>) + 'a) -> World<'a> {
        World { engine: engine(routes), now: 0, coming: VecDeque::new(), outside: Box::new(outside), delay, sent: Vec::new() }
    }

    fn went(&mut self, out: Vec<Out>) {
        for o in out {
            let mut back = Vec::new();
            (self.outside)(&o, &mut back);
            self.coming.extend(back.into_iter().map(|(s, m)| (self.now + self.delay, s, m)));
            self.sent.push((self.now, o));
        }
    }

    /// `ms` more, with what `source` says at each.
    fn runs(&mut self, ms: u64, mut source: impl FnMut(u64) -> Vec<(Source, OscMessage)>) {
        for _ in 0..ms {
            self.now += 1;
            let mut due: Vec<(Source, OscMessage)> = source(self.now);
            while self.coming.front().is_some_and(|c| c.0 <= self.now) {
                due.extend(self.coming.pop_front().map(|c| (c.1, c.2)));
            }
            let mut out = Vec::new();
            for (s, m) in due {
                self.engine.take(&s, ME, &[m], self.now, &mut out);
            }
            self.engine.late(self.now, &mut out);
            self.went(out);
        }
    }

    fn sent_between(&self, a: u64, b: u64) -> usize {
        self.sent.iter().filter(|(at, _)| (a..b).contains(at)).count()
    }
}

/// Two programs that send back what they get, whatever their names and speeds: found and stopped, and never a flood meanwhile.
#[test]
fn a_circle_through_other_programs_is_found_and_stopped() {
    type Back = fn(&Out, &mut Vec<(Source, OscMessage)>);
    let same: Back = |o, back| back.push((Source::Port(9020), o.message.clone()));
    let renamed: Back = |o, back| back.push((Source::Port(9020), OscMessage { addr: "/in/1".into(), args: o.message.args.clone() }));
    let twice: Back = |o, back| back.extend([(Source::Port(9020), o.message.clone()), (Source::Port(9020), o.message.clone())]);
    let mut invert = route(1, port(9020), "/in/*", to(9010), "/out/*");
    invert.change.scale = Some(Scale { from: [0.0, 1.0], to: [1.0, 0.0] });
    for (what, r, back) in [("same", route(1, port(9020), "", to(9010), ""), same), ("renamed", route(1, port(9020), "/in/*", to(9010), "/out/*"), renamed), ("twice", route(1, port(9020), "", to(9010), ""), twice), ("inverted", invert, renamed)] {
        for delay in [1, 16, 90] {
            let mut w = World::new(&[r.clone()], delay, back);
            w.runs(60_000, |now| if now == 1 { vec![(Source::Port(9020), says("/in/1", 0.25f32))] } else { vec![] });
            assert_eq!(w.engine.circled(), [1], "{what}, {delay} ms");
            assert_eq!(w.sent_between(w.now - 10_000, w.now), 0, "{what}, {delay} ms: silent since");
            let most = (0..60).map(|s| w.sent_between(s * 1_000, s * 1_000 + 1_000)).max().unwrap();
            assert!(most <= 1_250, "{what}, {delay} ms: {most} in a second");
        }
    }
}

/// A program told what the avatar says that writes it back, as one connected straight to VRChat does: VRChat takes it at its next frame
/// and says it again. The route goes on, nothing of it is kept back for long, and it is no more than VRChat says.
#[test]
fn a_program_that_writes_back_to_the_avatar_is_left_alone() {
    const PARAMETERS: usize = 20;
    for fps in [17, 38, 90] {
        // It writes what it was told, or another value every time.
        for switches in [false, true] {
            let what = format!("{fps} fps, switches: {switches}");
            let written: RefCell<BTreeMap<String, OscType>> = RefCell::default();
            let mut w = World::new(&[route(1, From::Avatar, "", to(9010), "")], 1, |o, _| {
                let value = match o.message.args[0] {
                    OscType::Float(f) if switches => OscType::Float(1.0 - f),
                    ref v => v.clone(),
                };
                written.borrow_mut().insert(o.message.addr.clone(), value);
            });
            w.runs(20_000, |now| {
                if now == 1 {
                    return (0..PARAMETERS).map(|n| (Source::Avatar, says(&format!("/avatar/parameters/{n}"), 0.25f32))).collect();
                }
                if now * fps / 1_000 == (now - 1) * fps / 1_000 {
                    return vec![];
                }
                std::mem::take(&mut *written.borrow_mut()).into_iter().map(|(addr, v)| (Source::Avatar, OscMessage { addr, args: vec![v] })).collect()
            });
            assert!(w.engine.circled().is_empty(), "{what}");
            let most = (1..20).map(|s| w.sent_between(s * 1_000, s * 1_000 + 1_000)).max().unwrap();
            assert!(most <= PARAMETERS * (fps as usize + 1), "{what}: {most} in a second");
            let one: Vec<u64> = w.sent.iter().filter(|(_, o)| o.message.addr.ends_with("/7")).map(|(at, _)| *at).chain([w.now]).collect();
            let silence = one.windows(2).map(|p| p[1] - p[0]).max().unwrap();
            assert!(silence <= 1_000 / fps + 2 + if switches { 0 } else { engine::REPEATS }, "{what}: {silence} ms of silence");
            // What the person does goes at once.
            w.runs(1, |_| vec![(Source::Avatar, says("/avatar/parameters/7", 0.9f32))]);
            assert!(w.sent.iter().any(|(at, o)| *at == w.now && o.message.args == [OscType::Float(0.9)]), "{what}");
        }
    }
}

/// Kept on by the person: a circle as fast as its programs answer goes on, a few messages a second of it, and what is new goes at once.
#[test]
fn a_route_kept_on_is_neither_stopped_nor_tried() {
    let r = route(1, port(9020), "", to(9010), "");
    let kept = Route { stays_on: true, ..r.clone() };
    let first = |now: u64| -> Vec<(Source, OscMessage)> { if now == 1 { (0..32).map(|n| (Source::Port(9020), says(&format!("/x/{n}"), 0.5f32))).collect() } else { vec![] } };
    for delay in [1, 16, 90] {
        let mut w = World::new(&[kept.clone()], delay, |o, back| back.push((Source::Port(9020), o.message.clone())));
        w.runs(20_000, first);
        assert!(w.engine.circled().is_empty(), "{delay} ms");
        for s in 10..20 {
            let a_second = w.sent_between(s * 1_000, s * 1_000 + 1_000);
            assert!((9 * 32..=11 * 32).contains(&a_second), "{delay} ms: {a_second} in a second");
        }
        w.runs(1, |_| vec![(Source::Port(9020), says("/x/7", 0.6f32))]);
        assert!(w.sent.iter().any(|(at, o)| *at == w.now && o.message.args == [OscType::Float(0.6)]), "{delay} ms");
    }
    // Kept on in the middle of a try: what was held back goes, and it is not stopped later either.
    let mut w = World::new(&[r], 16, |o, back| back.push((Source::Port(9020), o.message.clone())));
    w.runs(700, first);
    assert_eq!(w.sent_between(650, 701), 0, "it is being tried");
    w.engine.run(&[kept], &Here::new(), w.now);
    w.runs(1, |_| vec![]);
    assert_eq!(w.sent_between(701, 702), 32);
    w.runs(20_000, |_| vec![]);
    assert!(w.engine.circled().is_empty() && w.sent_between(w.now - 1_000, w.now) >= 9 * 32);
}

/// A program that changes what it sends back every time cannot be told from a real one; it is bounded.
#[test]
fn what_cannot_be_told_from_a_circle_is_bounded() {
    let mut n = 0;
    // Every message comes back as two, each under a new value: without a bound, twice as many each millisecond.
    let mut w = World::new(&[route(1, port(9020), "", Place::Avatar, "Hat")], 1, |_, back| {
        for _ in 0..2 {
            n += 1;
            back.push((Source::Port(9020), says("/x", n)));
        }
    });
    w.runs(10_000, |now| if now == 1 { vec![(Source::Port(9020), says("/x", 0))] } else { vec![] });
    let a_second = w.sent_between(5_000, 6_000);
    assert!((100..=205).contains(&a_second), "{a_second} to one parameter in a second");
    // Under a new address every time: the route's own bound.
    let mut n = 0;
    let mut w = World::new(&[route(1, port(9020), "", to(9010), "")], 1, |_, back| {
        for _ in 0..2 {
            n += 1;
            back.push((Source::Port(9020), says(&format!("/x/{n}"), n)));
        }
    });
    w.runs(3_000, |now| if now == 1 { vec![(Source::Port(9020), says("/x", 0))] } else { vec![] });
    let a_second = w.sent_between(2_000, 3_000);
    assert!(a_second <= 10_100, "{a_second} of one route in a second");
}

/// A value held still, resent all the time, is what a circle looks like: it is tried and goes on, and nothing of it is lost.
#[test]
fn a_program_that_repeats_itself_is_not_taken_for_a_circle() {
    let mut w = World::new(&[route(1, port(9020), "", to(9010), "")], 1, |_, _| {});
    w.runs(120_000, |now| if now % 16 == 0 { vec![(Source::Port(9020), says("/x", 0.5f32))] } else { vec![] });
    assert!(w.engine.circled().is_empty());
    let most = w.sent.windows(2).map(|p| p[1].0 - p[0].0).max().unwrap();
    assert!(most <= 420, "the longest silence: {most} ms");
    // It changes in the middle of a try: that goes at once.
    let mut w = World::new(&[route(1, port(9020), "", to(9010), "")], 1, |_, _| {});
    w.runs(16 * 33, |now| if now % 16 == 0 { vec![(Source::Port(9020), says("/x", 0.5f32))] } else { vec![] });
    let before = w.sent.len();
    w.runs(1, |_| vec![(Source::Port(9020), says("/x", 0.6f32))]);
    assert_eq!(w.sent.len(), before + 1);
    // One that stops at the worst moment is no circle either, and its last value went.
    let mut w = World::new(&[route(1, port(9020), "", to(9010), "")], 1, |_, _| {});
    w.runs(20_000, |now| if now % 16 == 0 && now < 16 * 32 { vec![(Source::Port(9020), says("/x", 0.5f32))] } else { vec![] });
    assert!(w.engine.circled().is_empty());
}

/// A face at 90 pictures a second: every value goes, at once, in order.
#[test]
fn moving_values_go_through_untouched() {
    let mut w = World::new(&[route(1, port(9020), "", Place::Avatar, "")], 1, |o, back| back.push((Source::Avatar, o.message.clone())));
    let mut asked = 0;
    w.runs(30_000, |now| {
        if now % 11 != 0 {
            return vec![];
        }
        (0..40)
            .map(|n| {
                asked += 1;
                (Source::Port(9020), says(&format!("/avatar/parameters/v2/{n}"), ((now * 7 + n * 13) % 1_000) as f32 / 1_000.0))
            })
            .collect()
    });
    assert_eq!(w.sent.len(), asked);
    assert!(w.sent.iter().all(|(at, _)| at % 11 == 0), "in the same millisecond");
    assert!(w.engine.circled().is_empty());
}

#[test]
fn a_parameter_is_not_given_what_it_has_again_and_again() {
    let mut e = engine(&[route(1, port(9020), "", Place::Avatar, "Hat")]);
    let mut late = Vec::new();
    assert_eq!(one(&mut e, Source::Port(9020), says("/x", 1.0f32), 0).len(), 1);
    assert_eq!(one(&mut e, Source::Port(9020), says("/x", 1.0f32), 10).len(), 0);
    assert_eq!(e.late(20, &mut late), Some(980));
    // Another value does not wait behind it.
    assert_eq!(one(&mut e, Source::Port(9020), says("/x", 0.0f32), 30).len(), 1);
    assert_eq!((e.late(40, &mut late), late.len()), (None, 0), "what waited is older");
    // It goes in the end: something else may have changed it meanwhile.
    assert_eq!(one(&mut e, Source::Port(9020), says("/x", 0.0f32), 50).len(), 0);
    e.late(1_031, &mut late);
    assert_eq!(late.len(), 1);
    // VRChat says another program changed it, or another avatar is worn: at once.
    e.take(&Source::Avatar, ME, &[says("/avatar/parameters/Hat", 1.0f32)], 1_040, &mut Vec::new());
    assert_eq!(one(&mut e, Source::Port(9020), says("/x", 0.0f32), 1_050).len(), 1);
    e.avatar_changed();
    assert_eq!(one(&mut e, Source::Port(9020), says("/x", 0.0f32), 1_060).len(), 1);
}

#[test]
fn a_press_and_its_release_both_go_and_too_many_keep_the_last() {
    let mut e = engine(&[route(1, port(9020), "", Place::Avatar, "/input/Jump")]);
    assert_eq!(one(&mut e, Source::Port(9020), says("/x", 1), 5).len() + one(&mut e, Source::Port(9020), says("/x", 0), 5).len(), 2);
    let mut went = 0;
    for n in 0..500 {
        went += one(&mut e, Source::Port(9020), says("/x", n), 6).len();
    }
    assert!(went <= 40);
    let mut late = Vec::new();
    let next = e.late(6, &mut late).unwrap();
    assert!(late.is_empty() && next <= 6);
    e.late(6 + next, &mut late);
    assert_eq!(late[0].message.args, [OscType::Int(499)], "the newest");
}

#[test]
fn a_change_of_the_routes_keeps_what_others_know_and_drops_what_waited_for_one_that_went() {
    let [a, b] = [route(1, port(9020), "", Place::Avatar, "A"), route(2, port(9021), "", Place::Avatar, "B")];
    let mut e = engine(&[a.clone(), b.clone()]);
    for p in [9020, 9021] {
        one(&mut e, Source::Port(p), says("/x", 1.0f32), 1);
        one(&mut e, Source::Port(p), says("/x", 1.0f32), 2);
    }
    e.run(&[a], &Here::new(), 3);
    let mut late = Vec::new();
    e.late(2_000, &mut late);
    assert_eq!(late.iter().map(|o| o.message.addr.as_str()).collect::<Vec<_>>(), ["/avatar/parameters/A"]);
    assert_eq!(e.live(3)[0].count, 2, "its count goes on");
}

#[test]
fn what_is_shown_is_what_goes_and_only_while_someone_looks() {
    let mut r = route(1, From::Avatar, "Face/*", to(9010), "/f/*");
    r.change.scale = Some(Scale { from: [0.0, 1.0], to: [0.0, 10.0] });
    let mut e = engine(&[r]);
    one(&mut e, Source::Avatar, says("/avatar/parameters/Face/A", 0.5f32), 1);
    assert!(e.live(1)[0].values.is_empty() && e.live(1)[0].count == 1);
    e.watched = true;
    for n in 0..60 {
        one(&mut e, Source::Avatar, says(&format!("/avatar/parameters/Face/{n}"), 0.5f32), 2 + n);
    }
    let live = &e.live(100)[0];
    assert_eq!((live.values.len(), live.more, live.rate), (engine::SHOWN, 20, 61));
    assert_eq!(live.values[0], engine::Value { address: "/avatar/parameters/Face/0".into(), came: "0.5".into(), to: "/f/0".into(), went: "5".into() });
    assert_eq!(e.live(5_000)[0].rate, 0, "quiet since");
}

#[test]
fn a_route_reads_back_as_it_was_and_an_older_one_too() {
    let mut r = route(3, From::Port { port: 9020, others: true, only: Some(Ipv4Addr::new(10, 0, 0, 7)) }, "/a/*", Place::Avatar, "B");
    r.change = Change { scale: Some(Scale { from: [0.0, 1.0], to: [0.0, 2.0] }), least: Some(0.0), most: None, changed: true, send_as: As::Whole };
    r.stays_on = true;
    assert_eq!(serde_json::from_str::<Route>(&serde_json::to_string(&r).unwrap()).unwrap(), r);
    let bare = r#"{"id":1,"on":true,"from":"Avatar","to":[{"place":{"Port":{"port":9010}}}]}"#;
    let r: Route = serde_json::from_str(bare).unwrap();
    assert_eq!((r.pattern().as_str(), r.title().as_str()), ("/avatar/*", "My avatar to port 9010"));
    assert!(!r.stays_on && Route { from: port(1), ..r }.stops_itself(), "as before it could be kept on");
}

/// Made up, in the shape OSCRouter saves.
const FILE: &str = "sACNIP,,,\nMute,0,0\n\
\"Level, music\",,9020,/music/*,0,1,127.0.0.1,9000,/avatar/parameters/%2,0,255,,,0,0,1,1,\n\
Tablet,192.168.1.40,9021,,,,,9022,/back,-1,1,,,0,0,1,0,\n\
Far,,9023,,,,8.8.8.8,9024,,,,,,0,0,1,1,\n\
Club,,9025,,,,239.1.1.1,9026,,,,,,0,0,1,1,\n\
Pads,,1,,,,127.0.0.1,9026,,,,,,4,0,1,1,\n\
Clever,,9027,,,,,9028,,,,\"send(\"\"/x\"\", 1)\",,0,0,1,1,\n\
Wire,,9029,,,,10.0.0.9,9030,,,,,,0,0,1,1,\n\
,,9031,/a*[bc],,,,9032,,,,\n\
,,0,,,,,9034,,,,\n\
Desk,0,0,10.0.0.9,9030\n";

#[test]
fn an_oscrouter_file_brings_what_fits_switched_off_and_names_the_rest() {
    use super::bring::{Devices, Left};
    let read = |text: &str, next, room| bring::read(text, next, room, &Devices::default());
    let b = read(FILE, 7, MOST).unwrap();
    assert_eq!(b.routes.len(), 3);
    let [music, tablet] = [&b.routes[0], &b.routes[1]];
    assert_eq!((music.id, music.name.as_str(), music.on, music.muted), (7, "Level, music", false, false));
    assert_eq!((&music.from, &music.to[0].place, music.change.scale), (&port(9020), &Place::Avatar, Some(Scale { from: [0.0, 1.0], to: [0.0, 255.0] })));
    let mut e = engine(&[Route { on: true, ..music.clone() }]);
    assert_eq!(one(&mut e, Source::Port(9020), says("/music/Bass", 0.5f32), 1), [("/avatar/parameters/Bass".to_string(), vec![OscType::Float(127.5)])]);
    let ip = Ipv4Addr::new(192, 168, 1, 40);
    assert_eq!((&tablet.from, &tablet.to[0].place, tablet.muted), (&From::Port { port: 9021, others: false, only: Some(ip) }, &Place::Device { ip, port: 9022 }, true), "back to who sent it");
    assert_eq!((tablet.change.least, tablet.change.most), (Some(-1.0), Some(1.0)));
    assert_eq!(b.closed, ["Tablet"]);
    // A connection it called.
    let wire = &b.routes[2];
    assert_eq!(wire.to[0].place, Place::Wire(Wire { to: Some(Ipv4Addr::new(10, 0, 0, 9)), port: 9030, slip: false, others: false }));
    assert_eq!((music.kind, wire.kind), (1, 2), "an older version runs what it knows");
    let left: Vec<(&str, Left)> = b.left.iter().map(|(n, w)| (n.as_str(), *w)).collect();
    assert_eq!(left, [("Far", Left::Address), ("Club", Left::Group), ("Pads", Left::Device), ("Clever", Left::Script), ("9031 → 9032", Left::Pattern), ("0 → 9034", Left::NoPort)]);
    assert_eq!(read(FILE, 1, 1).unwrap().left[0], ("Tablet".to_string(), Left::Full));
    assert!(read("a,b,c\nhello", 1, 9).is_none() && read("", 1, 9).is_none() && read(&"\"".repeat(9_999), 1, 9).is_none());
}

/// Switches of a face, on and off all the time, and two that always say the same: none waits longer than a try's first moment.
#[test]
fn switches_that_change_all_the_time_are_not_kept_back() {
    let mut w = World::new(&[route(1, port(9020), "", Place::Avatar, "")], 1, |_, _| {});
    let mut seed = 1u32;
    let mut value = [false; 30];
    let mut asked: Vec<(u64, String, bool)> = Vec::new();
    w.runs(12_000, |now| {
        if now % 11 != 0 {
            return vec![];
        }
        let mut out = Vec::new();
        for n in 0..30 {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let change = (seed >> 16) % 8 == 0;
            value[n] = if n == 29 { value[28] } else { value[n] ^ change };
            let addr = format!("/avatar/parameters/bit{n}");
            if n == 29 || change {
                asked.push((now, addr.clone(), value[n]));
            }
            out.push((Source::Port(9020), says(&addr, value[n])));
        }
        out
    });
    assert!(w.engine.circled().is_empty());
    let mut longest = 0;
    let mut slow = 0;
    for (at, addr, v) in &asked {
        let last = w.sent.iter().rev().find(|(t, o)| t <= at && o.message.addr == *addr);
        if last.is_some_and(|(_, o)| o.message.args == [OscType::Bool(*v)]) {
            continue;
        }
        let went = w.sent.iter().find(|(t, o)| t > at && o.message.addr == *addr).map_or(w.now, |(t, _)| *t);
        longest = longest.max(went - at);
        slow += 1;
    }
    // A try's first moment (100 ms), then the next message or the one after.
    assert!(longest <= 100 + 2 * 11 && slow <= 60, "{slow} of {} late, by {longest} ms at most", asked.len());
}

/// Made up: pads, lights both ways, connections, and what has no place.
const STAGE: &str = "Pad to hat,,1,/midi,,,,9000,/avatar/parameters/Hat=%4,,,,,4,0,1,1,\n\
To the lights,,9020,/level,0,1,,4,/offset/12,0,255,,,0,2,1,1,\n\
Dimmer,,7,,,,,9000,/avatar/parameters/Glow=%31,,,,,3,0,1,1,\n\
Whole,,7,,,,,8,,,,,,3,2,1,1,\n\
Mixer,,7,,,,,9040,/rgb=%1;%2,,,,,2,0,1,1,\n\
Led,,9020,/led,,,,0,/midi=144;%2,,,,,0,4,1,1,\n\
Cue,,9020,,,,,0,/msc/1/1/go,,,,,0,4,1,1,\n\
Tracker,,9020,,,,,9050,,,,,,1,0,1,1,\n\
Rank,,9020,,,,,4,/offset/1/priority/50,,,,,0,2,1,1,\n\
Caller,,9060,/go,,,,9010,,,,,,0,0,1,1,\n\
Server,1,1,192.168.1.2,9060\n";

#[test]
fn an_oscrouter_file_of_pads_lights_and_connections_comes_over_where_it_has_a_place() {
    use super::bring::{Devices, Left};
    let d = Devices { ins: vec!["Keys".into(), "Pads".into()], outs: vec!["Pads".into()] };
    let b = bring::read(STAGE, 1, MOST, &d).unwrap();
    let left: Vec<(&str, Left)> = b.left.iter().map(|(n, w)| (n.as_str(), *w)).collect();
    assert_eq!(left, [("Mixer", Left::Lights), ("Cue", Left::NotOsc), ("Tracker", Left::NotOsc), ("Rank", Left::Lights)]);
    assert_eq!(b.closed, ["To the lights", "Dimmer", "Whole", "Caller"], "nothing hears or speaks to the network by itself");
    let of = |name: &str| b.routes.iter().find(|r| r.name == name).unwrap();
    let on = |name: &str| engine(&[Route { on: true, ..of(name).clone() }]);
    assert_eq!(of("Pad to hat").from, From::Midi { name: "Pads".into() });
    // `%4`: past its one part, the third byte.
    let raw = midi::as_osc([0x90, 60, 100]).pop().unwrap();
    assert_eq!(one(&mut on("Pad to hat"), Source::Midi("Pads".into()), raw, 1), [("/avatar/parameters/Hat".to_string(), vec![OscType::Int(100)])]);
    assert_eq!(of("To the lights").to[0].place, Place::Lights { how: How::Sacn, universe: 4, to: Reach::Here });
    assert_eq!(one(&mut on("To the lights"), Source::Port(9020), says("/level", 0.5f32), 1), [("/dmx/4/12".to_string(), vec![OscType::Int(128)])]);
    let mut dimmer = on("Dimmer");
    assert_eq!(one(&mut dimmer, Source::Lights(How::ArtNet, 7), says("/dmx/7/31", 9), 1), [("/avatar/parameters/Glow".to_string(), vec![OscType::Int(9)])]);
    assert!(one(&mut dimmer, Source::Lights(How::ArtNet, 7), says("/dmx/7/3", 9), 2).is_empty(), "another channel");
    assert_eq!(one(&mut on("Whole"), Source::Lights(How::ArtNet, 7), says("/dmx/7/31", 9), 1), [("/dmx/8/31".to_string(), vec![OscType::Int(9)])]);
    assert_eq!(of("Led").to[0].place, Place::Midi { name: "Pads".into() });
    assert_eq!(of("Caller").from, From::Wire(Wire { to: None, port: 9060, slip: true, others: false }));
    for r in &b.routes {
        assert_eq!(check(&[Route { on: true, ..r.clone() }], &Here::new(), &[]), [Ok(())], "{}", r.title());
    }
    let none = bring::read(STAGE, 1, MOST, &Devices::default()).unwrap();
    assert!(none.left.contains(&("Pad to hat".to_string(), Left::Device)));
}

fn pads() -> From {
    From::Midi { name: "Pads".into() }
}

fn lights(universe: u16, to: Reach) -> Place {
    Place::Lights { how: How::Sacn, universe, to }
}

fn wire(to: Option<[u8; 4]>, port: u16) -> Wire {
    Wire { to: to.map(Ipv4Addr::from), port, slip: false, others: false }
}

#[test]
fn a_knob_reaches_the_avatar_and_the_avatar_a_light_and_a_pad() {
    let mut knob = route(1, pads(), "/midi/1/control/7", Place::Avatar, "Glow");
    knob.change = Change { scale: Some(Scale { from: [0.0, 127.0], to: [0.0, 1.0] }), send_as: As::Decimal, ..Change::default() };
    let mut e = engine(&[knob.clone(), Route { id: 2, only: String::new(), to: vec![To { place: to(9010), path: String::new() }], change: Change::default(), ..knob }]);
    let from = |name: &str| Source::Midi(name.into());
    let mut take = |s: Source, bytes: [u8; 3], now| {
        let mut out = Vec::new();
        e.take(&s, ME, &midi::as_osc(bytes), now, &mut out);
        out.into_iter().map(|o| (o.message.addr, o.message.args)).collect::<Vec<_>>()
    };
    assert_eq!(take(from("Pads"), [0xb0, 7, 127], 1), [("/avatar/parameters/Glow".to_string(), vec![OscType::Float(1.0)]), ("/midi/1/control/7".to_string(), vec![OscType::Int(127)])], "its bytes only to who asks for them");
    assert_eq!(take(from("Pads"), [0xb1, 7, 127], 2).len(), 1, "another channel");
    assert!(take(from("Keys"), [0xb0, 7, 127], 3).is_empty(), "another device");

    let mut to_light = route(1, From::Avatar, "Glow", lights(1, Reach::Here), "5");
    to_light.change = Change { scale: Some(Scale { from: [0.0, 1.0], to: [0.0, 255.0] }), ..Change::default() };
    let to_pad = route(2, From::Avatar, "Hat", Place::Midi { name: "Pads".into() }, "1/note/36");
    let mut e = engine(&[to_light, to_pad]);
    assert_eq!(one(&mut e, Source::Avatar, says("/avatar/parameters/Glow", 0.5f32), 1), [("/dmx/1/5".to_string(), vec![OscType::Int(128)])]);
    assert_eq!(one(&mut e, Source::Avatar, says("/avatar/parameters/Hat", true), 1), [("/midi/1/note/36".to_string(), vec![OscType::Int(127)])]);
    assert!(one(&mut e, Source::Avatar, says("/avatar/parameters/Hat", "x".to_string()), 2).is_empty(), "no value a pad can hold");
}

#[test]
fn channels_and_connections_are_heard_from_where_the_person_said() {
    let far = Ipv4Addr::new(192, 168, 1, 5);
    let n = |from: From, source: Source, sender: Ipv4Addr| {
        let mut out = Vec::new();
        engine(&[route(1, from, "", to(9010), "")]).take(&source, sender, &[says("/dmx/1/3", 1)], 1, &mut out);
        out.len()
    };
    let l = |others| From::Lights { how: How::Sacn, universe: 1, others };
    let at = || Source::Lights(How::Sacn, 1);
    assert_eq!((n(l(false), at(), ME), n(l(false), at(), far), n(l(true), at(), far), n(l(true), Source::Lights(How::ArtNet, 1), ME)), (1, 0, 1, 0));
    let (waits, calls) = (wire(None, 9100), wire(Some([192, 168, 1, 5]), 9100));
    let line = |w: Wire| Source::Wire(w.line(&Here::new()));
    assert_eq!((n(From::Wire(waits), line(waits), far), n(From::Wire(Wire { others: true, ..waits }), line(waits), far), n(From::Wire(calls), line(calls), far)), (0, 1, 1));
    let taken = lights_taken(&[route(1, l(false), "", to(1), ""), route(2, From::Lights { how: How::ArtNet, universe: 0, others: false }, "12", to(1), "")]);
    assert_eq!(taken.iter().map(|(h, u, c)| (*h, *u, c.iter().filter(|c| **c).count())).collect::<Vec<_>>(), [(How::Sacn, 1, 512), (How::ArtNet, 0, 1)]);
    assert!(taken[1].2[11]);
}

#[test]
fn what_a_device_a_light_or_a_connection_lacks_is_said() {
    let no = |r: Route| check(&[r], &Here { own: Some(5555), ..Here::new() }, &[]).pop().unwrap();
    let pad = |path: &str| route(1, From::Avatar, "Hat", Place::Midi { name: "Pads".into() }, path);
    assert_eq!(no(route(1, From::Midi { name: String::new() }, "", to(1), "")), Err(No::NoDevice));
    assert_eq!(no(route(1, From::Avatar, "", Place::Midi { name: String::new() }, "1/note/1")), Err(No::NoDevice));
    assert_eq!((no(pad("")), no(pad("1/note")), no(pad("1/note/200"))), (Err(No::NoNote), Err(No::NoNote), Err(No::NoNote)));
    assert_eq!((no(pad("1/note/20")), no(pad("1/note/%3")), no(pad("/midi=144,20,1"))), (Ok(()), Ok(()), Ok(())));
    assert_eq!(no(route(1, port(9020), "", Place::Midi { name: "Pads".into() }, "")), Ok(()), "a program may name them");
    let light = |universe, path: &str, to| route(1, From::Avatar, "Hat", lights(universe, to), path);
    assert_eq!((no(light(1, "", Reach::Here)), no(light(1, "513", Reach::Here)), no(light(1, "512", Reach::All))), (Err(No::NoChannel), Err(No::NoChannel), Ok(())));
    assert_eq!(no(light(0, "1", Reach::Here)), Err(No::NoUniverse { how: How::Sacn }));
    let ip = Ipv4Addr::new(8, 8, 8, 8);
    assert_eq!(no(light(1, "1", Reach::Device(ip))), Err(No::Far { ip }));
    assert_eq!(no(route(1, From::Avatar, "", Place::Wire(wire(Some([8, 8, 8, 8]), 9100)), "")), Err(No::Far { ip }));
    assert_eq!(no(route(1, From::Avatar, "", Place::Wire(wire(None, 0)), "")), Err(No::Unfinished));
    assert_eq!(no(route(1, From::Wire(wire(None, 9100)), "", to(9100), "")), Ok(()), "a connection's port is not a datagram's");
}

#[test]
fn lights_and_connections_go_in_no_circle_either() {
    let l = From::Lights { how: How::Sacn, universe: 1, others: false };
    let circle = |r: Route| matches!(check(&[r], &Here { mine: vec![Ipv4Addr::new(192, 168, 1, 2)], ..Here::new() }, &[])[0], Err(No::Circle { .. }));
    assert!(circle(route(1, l.clone(), "", lights(1, Reach::Here), "")) && circle(route(1, l.clone(), "3", lights(1, Reach::All), "4")));
    assert!(circle(route(1, l.clone(), "", lights(1, Reach::Device(Ipv4Addr::new(192, 168, 1, 2))), "")), "by this computer's own address");
    assert!(!circle(route(1, l.clone(), "", lights(2, Reach::Here), "")) && !circle(route(1, l, "", lights(1, Reach::Device(Ipv4Addr::new(192, 168, 1, 9))), "")));
    assert!(circle(route(1, From::Wire(wire(None, 9100)), "", Place::Wire(wire(Some([127, 0, 0, 1]), 9100)), "")));
    assert!(!circle(route(1, From::Wire(wire(None, 9100)), "/a", Place::Wire(wire(None, 9100)), "/b")), "an answer on the same connection");
    // A light may show on the pad that was pressed; a device that says it back is found as any other is.
    let r = route(1, pads(), "", Place::Midi { name: "Pads".into() }, "");
    assert!(!circle(r.clone()));
    let mut w = World::new(&[r], 2, |o, back| back.push((Source::Midi("Pads".into()), o.message.clone())));
    w.runs(30_000, |now| if now == 1 { vec![(Source::Midi("Pads".into()), says("/midi/1/note/60", 100))] } else { vec![] });
    assert_eq!(w.engine.circled(), [1]);
}

#[test]
fn an_older_version_runs_what_it_knows_and_keeps_the_rest() {
    let old = route(1, port(9020), "", Place::Device { ip: Ipv4Addr::new(10, 0, 0, 7), port: 9 }, "");
    assert_eq!(old.needs(), 1);
    for r in [route(1, pads(), "", to(1), ""), route(1, From::Avatar, "", lights(1, Reach::Device(ME)), "1"), route(1, From::Wire(wire(None, 1)), "", to(1), "")] {
        assert_eq!(r.needs(), 2);
        assert_eq!(serde_json::from_str::<Route>(&serde_json::to_string(&r).unwrap()).unwrap(), r);
    }
}
