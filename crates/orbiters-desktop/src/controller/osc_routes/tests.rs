//! The routes between made-up programs over loopback: nothing of VRChat's, nothing of the person's files.

use super::runner::{Running, World as Asks};
use super::*;
use crate::roster::UdpHeld;
use orbiters_core::osc::{messages_in, OscEvent, OscValue, RECORD_PARAMETER};
use orbiters_core::settings::Settings;
use orbiters_n4n0_core::routes::{Change, No, To};
use rosc::{OscMessage, OscPacket, OscType};
use std::net::UdpSocket;
use std::time::Instant;

/// A made-up program: a socket of this computer's.
struct Program {
    socket: UdpSocket,
    port: u16,
}

fn program() -> Program {
    let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let port = socket.local_addr().unwrap().port();
    Program { socket, port }
}

fn bytes(address: &str, value: f32) -> Vec<u8> {
    rosc::encoder::encode(&OscPacket::Message(OscMessage { addr: address.into(), args: vec![OscType::Float(value)] })).unwrap()
}

impl Program {
    fn says(&self, to: u16, address: &str, value: f32) {
        self.socket.send_to(&bytes(address, value), (Ipv4Addr::LOCALHOST, to)).unwrap();
    }

    /// The messages of the next datagram; none within `ms`.
    fn hears(&self, ms: u64) -> Vec<OscMessage> {
        self.socket.set_read_timeout(Some(Duration::from_millis(ms))).unwrap();
        let mut buf = [0u8; 65_536];
        self.socket.recv_from(&mut buf).map(|(n, _)| messages_in(&buf[..n])).unwrap_or_default()
    }
}

/// A port nobody holds now.
fn unheld() -> u16 {
    program().port
}

fn port(port: u16) -> From {
    From::Port { port, others: false, only: None }
}

fn to(port: u16) -> Place {
    Place::Port { port }
}

fn made(from: From, only: &str, place: Place, path: &str) -> Route {
    Route { only: only.into(), on: true, to: vec![To { place, path: path.into() }], ..Route::new(from, place) }
}

/// An app whose routes are kept in a folder of the test's, and which asks no other program about its ports.
struct Kit {
    ctl: Shared,
    dir: PathBuf,
}

impl Drop for Kit {
    fn drop(&mut self) {
        self.ctl.osc_routes_end();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn kit(name: &str) -> Kit {
    let dir = std::env::temp_dir().join(format!("orbiters-osc-routes-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    Kit { ctl: app(&dir), dir }
}

fn app(dir: &std::path::Path) -> Shared {
    let ctl = Controller::new(Settings::default());
    ctl.osc_routes.rt.locked().file = Some(dir.join("osc-routes.json"));
    ctl
}

impl Kit {
    fn save(&self, route: Route) -> u64 {
        self.ctl.osc_routes_command(Command::Save { route: Box::new(route), token: 7 });
        self.ctl.view().osc_routes.saved.unwrap().id
    }

    fn state(&self, id: u64) -> State {
        self.ctl.view().osc_routes.routes.iter().find(|r| r.route.id == id).map(|r| r.state.clone()).unwrap()
    }

    fn held(&self, held: Vec<(u16, u32)>) {
        let held: Vec<UdpHeld> = held.into_iter().map(|(port, pid)| UdpHeld { at: Ipv4Addr::UNSPECIFIED, port, pid }).collect();
        self.ctl.osc_routes.rt.locked().held_by = Arc::new(move || held.clone());
    }
}

fn within(ms: u64, mut f: impl FnMut() -> bool) -> bool {
    let until = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < until {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    f()
}

#[test]
fn a_route_joins_two_programs_and_lets_its_port_go() {
    let k = kit("joins");
    let (a, b, listens) = (program(), program(), unheld());
    assert!(k.ctl.osc_routes.rt.locked().running.is_none(), "no route: no socket, no thread");
    assert!(!k.ctl.osc_routes.alive.load(Ordering::Relaxed) && !k.ctl.osc_routes.ears.load(Ordering::Relaxed));

    let mut r = made(port(listens), "/face/*", to(b.port), "/light/*");
    r.change = Change { scale: Some(routes::Scale { from: [0.0, 1.0], to: [0.0, 255.0] }), send_as: routes::As::Whole, ..Change::default() };
    let id = k.save(r);
    assert_eq!(k.state(id), State::Runs { beside: None });
    a.says(listens, "/other", 1.0);
    a.says(listens, "/face/jaw", 0.5);
    let got = b.hears(5_000);
    assert_eq!((got[0].addr.as_str(), &got[0].args[..]), ("/light/jaw", &[OscType::Int(128)][..]));

    // Muted, it hears and sends nothing; all of them muted, the same.
    k.ctl.osc_routes_command(Command::Mute { id, muted: true });
    a.says(listens, "/face/jaw", 0.6);
    assert!(b.hears(300).is_empty());
    k.ctl.osc_routes_command(Command::Mute { id, muted: false });
    k.ctl.osc_routes_command(Command::MuteAll(true));
    a.says(listens, "/face/jaw", 0.7);
    assert!(b.hears(300).is_empty());
    k.ctl.osc_routes_command(Command::MuteAll(false));
    a.says(listens, "/face/jaw", 1.0);
    assert_eq!(b.hears(5_000)[0].args, [OscType::Int(255)]);

    // Off: the port is anybody's again, and nothing is left running.
    k.ctl.osc_routes_command(Command::On { id, on: false });
    assert_eq!(k.state(id), State::Off);
    assert!(k.ctl.osc_routes.rt.locked().running.is_none());
    drop(UdpSocket::bind((Ipv4Addr::LOCALHOST, listens)).unwrap());

    // Removed and back, in its place.
    k.ctl.osc_routes_command(Command::Remove(id));
    assert!(k.ctl.view().osc_routes.routes.is_empty());
    k.ctl.osc_routes_command(Command::Back);
    assert_eq!(k.ctl.view().osc_routes.routes[0].route.id, id);
}

#[test]
fn a_taken_port_is_said_with_its_program_and_taken_once_it_is_let_go() {
    let k = kit("taken");
    let (a, b) = (program(), program());
    let listens = unheld();
    // The test's own process holds none for the app: another one's number, whose name nobody can tell.
    k.held(vec![(listens, u32::MAX - 3)]);
    let id = k.save(made(port(listens), "", to(b.port), ""));
    let State::Taken { port: said, program: None, free: Some(free) } = k.state(id) else { panic!("{:?}", k.state(id)) };
    assert_eq!(said, listens);
    assert!(free > listens);
    a.says(listens, "/x", 1.0);
    assert!(b.hears(200).is_empty(), "nothing is taken from the program that holds it");
    assert!(k.ctl.osc_routes.rt.locked().running.is_none(), "nothing runs for it");
    // Looked at again from time to time, it runs once the port is let go.
    k.ctl.osc_routes_look();
    assert!(matches!(k.state(id), State::Taken { .. }));
    k.held(vec![]);
    k.ctl.osc_routes_look();
    assert_eq!(k.state(id), State::Runs { beside: None });
    a.says(listens, "/x", 2.0);
    assert_eq!(b.hears(5_000)[0].args, [OscType::Float(2.0)]);
    // One that comes to the port afterwards may hear nothing: said.
    k.held(vec![(listens, u32::MAX - 3)]);
    k.ctl.osc_routes_look();
    assert!(matches!(k.state(id), State::Runs { beside: Some(_) }));
    k.held(vec![]);
    k.ctl.osc_routes_look();
    assert_eq!(k.state(id), State::Runs { beside: None });

    // One of ours holds it (the system refuses): the same words, without a name.
    let ours = program();
    let id = k.save(made(port(ours.port), "", to(b.port), ""));
    assert!(matches!(k.state(id), State::Taken { program: None, .. }), "{:?}", k.state(id));
}

#[cfg(windows)]
#[test]
fn the_system_says_who_holds_a_port() {
    let p = program();
    let held = crate::roster::udp_held();
    let me = held.iter().find(|h| h.port == p.port && h.pid == std::process::id()).unwrap();
    assert_eq!(me.at, Ipv4Addr::LOCALHOST);
    let name = crate::roster::program_name(std::process::id()).unwrap();
    assert!(name.starts_with("orbiters") && !name.ends_with(".exe"), "{name}");
    assert!(crate::roster::program_name(u32::MAX - 3).is_none());
}

/// A program that sends back all it is sent, as some do.
#[test]
fn a_circle_through_another_program_stops_and_is_said() {
    let k = kit("circle");
    let echo = program();
    let listens = unheld();
    let count = Arc::new(AtomicU64::new(0));
    let (n, socket) = (count.clone(), echo.socket.try_clone().unwrap());
    let ends = Arc::new(AtomicBool::new(false));
    let ended = ends.clone();
    let echoes = std::thread::spawn(move || {
        let mut buf = [0u8; 2_048];
        socket.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
        while !ended.load(Ordering::Relaxed) {
            if let Ok((len, _)) = socket.recv_from(&mut buf) {
                n.fetch_add(1, Ordering::Relaxed);
                let _ = socket.send_to(&buf[..len], (Ipv4Addr::LOCALHOST, listens));
            }
        }
    });
    let id = k.save(made(port(listens), "", to(echo.port), ""));
    let began = Instant::now();
    program().says(listens, "/knob", 0.5);
    let stopped = within(15_000, || k.state(id) == State::Off);
    let took = began.elapsed();
    ends.store(true, Ordering::Relaxed);
    echoes.join().unwrap();
    assert!(stopped, "still in a circle after {took:?}");
    let route = k.ctl.view().osc_routes.routes[0].route.clone();
    assert!(!route.on && route.circled);
    let sent = count.load(Ordering::Relaxed);
    println!("stopped after {took:?} and {sent} messages");
    assert!(sent as f32 <= 200.0 + took.as_secs_f32() * 1_100.0, "{sent} in {took:?}");
    // Turned on again it is no longer said.
    k.ctl.osc_routes_command(Command::On { id, on: true });
    assert!(!k.ctl.view().osc_routes.routes[0].route.circled);
}

/// Two routes that would send to each other: the second does not run, whatever is pressed.
#[test]
fn a_circle_among_the_routes_never_runs() {
    let k = kit("own-circle");
    let (one, two) = (unheld(), unheld());
    let first = k.save(made(port(one), "", to(two), ""));
    let second = k.save(made(port(two), "", to(one), ""));
    assert!(k.state(first).runs());
    assert!(matches!(k.state(second), State::Not(No::Circle { .. })), "{:?}", k.state(second));
    assert_eq!(k.ctl.osc_routes.rt.locked().runs, [first]);
}

#[test]
fn what_the_avatar_says_goes_on_and_n4n0_still_hears_it() {
    let k = kit("avatar");
    let b = program();
    let id = k.save(made(From::Avatar, "Face/*", to(b.port), "/face/*"));
    assert!(k.state(id).runs());
    let said = |name: &str, v: f32| k.ctl.on_osc_events(&mut vec![OscEvent::Parameter { name: name.into(), value: OscValue::Float(v) }], orbiters_core::clock::now_ns(), RECORD_PARAMETER);
    said("Hat", 1.0);
    said("Face/Jaw", 0.25);
    let got = b.hears(5_000);
    assert_eq!((got[0].addr.as_str(), &got[0].args[..]), ("/face/Jaw", &[OscType::Float(0.25)][..]));
    let kept = |name: &str| k.ctl.osc_values.locked().latest.first(&format!("/avatar/parameters/{name}"));
    assert_eq!((kept("Hat"), kept("Face/Jaw")), (Some(OscValue::Float(1.0)), Some(OscValue::Float(0.25))));

    // The routes busy or stuck: N4N0 hears all the same, at once.
    let stuck = k.ctl.osc_routes.rt.locked();
    let began = Instant::now();
    let tap = k.ctl.osc_routes.tap.locked().clone().unwrap();
    for n in 0..20_000 {
        tap.avatar(&[("/avatar/parameters/Face/Jaw".into(), vec![OscValue::Float(n as f32)])]);
    }
    assert!(began.elapsed() < Duration::from_secs(2), "{:?}", began.elapsed());
    drop(stuck);
}

/// To the avatar: what goes at once goes as one datagram, and only where VRChat is said to be.
#[test]
fn messages_for_the_avatar_go_together() {
    struct Vrchat(u16);
    impl Asks for Vrchat {
        fn vrchat(&self) -> Option<SocketAddr> {
            Some(SocketAddr::from((Ipv4Addr::LOCALHOST, self.0)))
        }
        fn circled(&self, _: Vec<u64>) {}
    }
    let (a, vrchat, listens) = (program(), program(), unheld());
    let mut running = Running::start(Arc::new(Vrchat(vrchat.port))).unwrap();
    running.open(listens, false).unwrap();
    let r = Route { id: 1, ..made(port(listens), "/face/*", Place::Avatar, "Face/*") };
    assert!(running.run(&[r], &Here::new()).is_none(), "nothing hears the avatar for it");
    let message = |n: i32| OscPacket::Message(OscMessage { addr: format!("/face/{n}"), args: vec![OscType::Int(n)] });
    let bundle = OscPacket::Bundle(rosc::OscBundle { timetag: (0, 1).into(), content: (0..100).map(message).collect() });
    a.socket.send_to(&rosc::encoder::encode(&bundle).unwrap(), (Ipv4Addr::LOCALHOST, listens)).unwrap();
    let (one, two) = (vrchat.hears(5_000), vrchat.hears(5_000));
    assert_eq!((one.len(), two.len()), (64, 36));
    assert_eq!(one[3].addr, "/avatar/parameters/Face/3");
    assert_eq!(two[35].args, [OscType::Int(99)]);
}

#[test]
fn routes_are_kept_and_those_of_a_newer_version_with_them() {
    let k = kit("kept");
    let mut mine = made(port(unheld()), "", to(unheld()), "");
    mine.name = "  Knobs ".into();
    mine.on = false;
    let id = k.save(mine);
    let file = k.dir.join("osc-routes.json");
    let mut kept: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    let newer = serde_json::json!({ "kind": 9, "id": 40, "name": "Pads", "from": { "Midi": 3 }, "on": true });
    kept["routes"].as_array_mut().unwrap().insert(0, newer.clone());
    std::fs::write(&file, kept.to_string()).unwrap();

    let again = app(&k.dir);
    again.osc_routes_start();
    let st = again.view().osc_routes.clone();
    assert_eq!(st.routes.len(), 1);
    assert_eq!((st.routes[0].route.id, st.routes[0].route.name.as_str()), (id, "Knobs"));
    assert_eq!(st.newer, [(40, "Pads".to_string())]);
    again.osc_routes_command(Command::MuteAll(true));
    let kept: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!((&kept["routes"][0], &kept["all_muted"]), (&newer, &true.into()));
    let k2 = Kit { ctl: again, dir: k.dir.clone() };
    assert_eq!(k2.save(made(port(unheld()), "", to(unheld()), "")), 41, "a number is never used twice");
    k2.ctl.osc_routes_command(Command::Remove(40));
    assert!(k2.ctl.view().osc_routes.newer.is_empty());

    // One that cannot be read is put aside before anything is written over it.
    std::fs::write(&file, "{ broken").unwrap();
    let again = app(&k.dir);
    again.osc_routes_start();
    assert!(again.view().osc_routes.problem.is_some());
    again.osc_routes_command(Command::MuteAll(false));
    assert_eq!(std::fs::read_to_string(k.dir.join("osc-routes.unread.json")).unwrap(), "{ broken");
    assert!(again.view().osc_routes.problem.is_none());
}

#[test]
fn a_file_of_oscrouters_arrives_switched_off() {
    let k = kit("brings");
    let file = k.dir.join("show.osc.txt");
    std::fs::write(&file, "Knob,,9020,/knob,0,1,127.0.0.1,9010,/dim,0,255,,,0,0,1,1,\nTablet,192.168.1.20,9021,/x,,,127.0.0.1,9000,/avatar/parameters/X,,,,,0,0,1,1,\nLamp,,9022,/x,,,,9011,/y,,,go(),,0,0,1,1,\n").unwrap();
    k.ctl.osc_routes_command(Command::Bring(file.to_string_lossy().into()));
    let st = k.ctl.view().osc_routes.clone();
    let brought = st.brought.unwrap();
    assert_eq!((brought.added, brought.left.len(), brought.closed), (2, 1, vec!["Tablet".to_string()]));
    assert!(st.routes.iter().all(|r| !r.route.on && r.state == State::Off));
    assert_eq!(st.routes[1].route.to[0].place, Place::Avatar);
    assert!(k.ctl.osc_routes.rt.locked().running.is_none());
    std::fs::write(&file, "nothing of the kind").unwrap();
    k.ctl.osc_routes_command(Command::Bring(file.to_string_lossy().into()));
    assert!(k.ctl.view().osc_routes.brought.as_ref().unwrap().problem.is_some());
    k.ctl.osc_routes_command(Command::BringSeen);
    assert!(k.ctl.view().osc_routes.brought.is_none());
    assert_eq!(k.ctl.view().osc_routes.routes.len(), 2);
}

/// The values are handed out while a window asks, and nothing is once it does not.
#[test]
fn values_are_handed_out_only_while_on_show() {
    let k = kit("shows");
    let (a, b, listens) = (program(), program(), unheld());
    k.save(made(port(listens), "", to(b.port), ""));
    a.says(listens, "/knob", 0.5);
    assert!(!b.hears(5_000).is_empty());
    assert!(k.ctl.view().osc_routes_live.is_empty(), "nobody looks");
    k.ctl.osc_routes_command(Command::Watch);
    assert!(within(5_000, || {
        a.says(listens, "/knob", 0.75);
        k.ctl.view().osc_routes_live.first().and_then(|l| l.values.first()).is_some_and(|v| v.address == "/knob" && v.went == "0.75")
    }));
    k.ctl.osc_routes.watched_until.store(0, Ordering::Release);
    assert!(within(5_000, || k.ctl.view().osc_routes_live.is_empty() && !k.ctl.osc_routes.shows.load(Ordering::Relaxed)));
    let published = k.ctl.publishes();
    for n in 0..200 {
        a.says(listens, "/knob", n as f32);
    }
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(k.ctl.publishes(), published, "nothing is handed out for messages nobody looks at");
}

/// Developer: what routes cost at a face tracker's pace, the page closed, then on show (`-- --ignored --nocapture osc_routes_cost`):
/// the processor's cycles, each thread's own, as Windows counts its time in steps of 15 ms.
#[cfg(windows)]
#[test]
#[ignore]
fn osc_routes_cost() {
    use crate::overlay::stand_in_bench::{thread_cycles, tsc_per_ms};
    let k = kit("cost");
    let (a, b, listens) = (program(), program(), unheld());
    let hears = b.socket.try_clone().unwrap();
    let got = Arc::new(AtomicU64::new(0));
    let n = got.clone();
    let (tells, told) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        tells.send(crate::threads::this_thread()).unwrap();
        let mut buf = [0u8; 2_048];
        loop {
            if hears.recv_from(&mut buf).is_ok() {
                n.fetch_add(1, Ordering::Relaxed);
            }
        }
    });
    let (me, other) = (crate::threads::this_thread(), told.recv().unwrap());
    let a_ms = tsc_per_ms();
    let names: Vec<String> = (0..40).map(|n| format!("/avatar/parameters/v2/Face{n}")).collect();
    let mut seed = 1u32;
    // 40 values 20 times a second: 800 messages a second, each a datagram of its own as VRCFaceTracking sends them.
    let mut run = |what: &str, to: u16, avatar: bool| {
        std::thread::sleep(Duration::from_millis(300));
        got.store(0, Ordering::Relaxed);
        let cycles = || thread_cycles(crate::threads::threads().keys().copied());
        let (before, began) = (cycles(), Instant::now());
        for turn in 0..200 {
            for name in &names {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                let v = (seed >> 8) as f32 / 16_777_216.0;
                if avatar {
                    k.ctl.on_osc_events(&mut vec![OscEvent::Parameter { name: name[19..].into(), value: OscValue::Float(v) }], orbiters_core::clock::now_ns(), RECORD_PARAMETER);
                } else {
                    a.says(to, name, v);
                }
            }
            std::thread::sleep((began + Duration::from_millis((turn + 1) * 50)).saturating_duration_since(Instant::now()));
        }
        let (after, ms) = (cycles(), began.elapsed().as_secs_f64() * 1_000.0);
        std::thread::sleep(Duration::from_millis(300));
        let spent = |id: &u32| (after.get(id).unwrap_or(&0) - before.get(id).unwrap_or(&0)) as f64 / a_ms / ms * 100.0;
        let ours: f64 = after.keys().filter(|id| **id != me && **id != other).map(spent).sum();
        println!("{what}: the routes {ours:.2} % of a core, who sends {:.2} %, who hears {:.2} %; {} of 8000 arrived", spent(&me), spent(&other), got.load(Ordering::Relaxed));
    };
    run("a program alone", unheld(), false);
    run("the avatar alone", 0, true);
    let id = k.save(made(port(listens), "/avatar/parameters/*", to(b.port), "/face/*"));
    run("a port's route, the page closed", listens, false);
    k.ctl.osc_routes_command(Command::Watch);
    k.ctl.osc_routes.watched_until.store(super::super::unix_ms() + 12_000, Ordering::Release);
    run("the same on show", listens, false);
    k.ctl.osc_routes_command(Command::Remove(id));
    k.save(made(From::Avatar, "v2/*", to(b.port), "/face/*"));
    run("the avatar's route", 0, true);
}
