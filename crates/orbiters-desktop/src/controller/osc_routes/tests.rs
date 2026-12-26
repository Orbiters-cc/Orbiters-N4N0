//! The routes between made-up programs over loopback: nothing of VRChat's, nothing of the person's files.

use super::runner::{Door, Running, World as Asks};
use super::*;
use crate::roster::UdpHeld;
use orbiters_core::osc::{messages_in, OscEvent, OscValue, RECORD_PARAMETER};
use orbiters_core::settings::Settings;
use crate::controller::midi::tests::Made;
use orbiters_n4n0_core::routes::lights::{self, CHANNELS};
use orbiters_n4n0_core::routes::wire::{packed, Cutter, Wire};
use orbiters_n4n0_core::routes::{Change, No, Reach, To};
use rosc::{OscMessage, OscPacket, OscType};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream, UdpSocket};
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

/// A port nobody holds now, below those the system hands out by itself: another test that asks for any port is never given this one
/// between two uses of it here.
fn free_port(free: impl Fn(u16) -> bool) -> u16 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let own = u64::from(std::process::id()) * 97;
    let tried = || 20_000 + ((own + NEXT.fetch_add(1, Ordering::Relaxed)) % 12_000) as u16;
    std::iter::repeat_with(tried).take(12_000).find(|&port| free(port)).unwrap()
}

fn unheld() -> u16 {
    free_port(|port| UdpSocket::bind((Ipv4Addr::LOCALHOST, port)).is_ok())
}

/// Our sockets on `port` are closed by now. A busy Windows may still refuse the port for a moment after that; one that is held stays
/// refused.
fn is_let_go(port: u16) {
    let since = Instant::now();
    assert!(within(5_000, || UdpSocket::bind((Ipv4Addr::LOCALHOST, port)).is_ok()), "port {port} is still held");
    println!("port {port} was free after {:?}", since.elapsed());
}

/// The same for a connection: Windows keeps ranges for itself that a datagram's port may be in.
fn unheld_tcp() -> u16 {
    free_port(|port| TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_ok())
}

fn port(port: u16) -> From {
    From::Port { port, others: false, only: None }
}

fn to(port: u16) -> Place {
    Place::Port { port }
}

fn made(from: From, only: &str, place: Place, path: &str) -> Route {
    Route { only: only.into(), on: true, to: vec![To { place: place.clone(), path: path.into() }], ..Route::new(from, place) }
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
    {
        let mut rt = ctl.osc_routes.rt.locked();
        rt.file = Some(dir.join("osc-routes.json"));
        // Never the lights' own ports: a lighting program of this computer's may be there.
        rt.lights = [unheld(), unheld()];
    }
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
        let held: Vec<UdpHeld> = held.into_iter().map(|(port, pid)| UdpHeld { at: Ipv4Addr::UNSPECIFIED, port, pid }).collect(); // network: not a socket (a port another program is said to hold)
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
    is_let_go(listens);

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

#[cfg(any(windows, target_os = "macos"))]
#[test]
fn the_system_says_who_holds_a_port() {
    let p = program();
    let held = crate::roster::udp_held();
    let me = held.iter().find(|h| h.port == p.port && h.pid == std::process::id()).unwrap();
    assert_eq!(me.at, Ipv4Addr::LOCALHOST);
    let name = crate::roster::program_name(std::process::id()).unwrap();
    assert!(name.starts_with("orbiters") && !name.ends_with(".exe"), "{name}");
    assert!(crate::roster::program_name(u32::MAX - 3).is_none());
    let waits = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = waits.local_addr().unwrap().port();
    assert!(crate::roster::tcp_held().iter().any(|h| (h.at, h.port, h.pid) == (Ipv4Addr::LOCALHOST, port, std::process::id())));
}

/// Another program's connection port, listened on everywhere: macOS would let the route in beside it and give it that program's calls.
/// The program is a stand-in (a list of ours): one that really listened everywhere would have macOS ask about it.
#[cfg(target_os = "macos")]
#[test]
fn a_mac_leaves_a_connection_port_to_the_program_that_has_it() {
    let k = kit("tcp-held");
    let port = unheld_tcp();
    let mut other = std::process::Command::new("/bin/sleep").arg("30").spawn().unwrap();
    let pid = other.id();
    k.ctl.osc_routes.rt.locked().held_tcp = Arc::new(move || vec![UdpHeld { at: Ipv4Addr::UNSPECIFIED, port, pid }]); // network: not a socket (as above)
    let id = k.save(made(From::Wire(Wire { to: None, port, slip: false, others: false }), "", to(unheld()), ""));
    let state = k.state(id);
    other.kill().unwrap();
    other.wait().unwrap();
    assert!(matches!(&state, State::Taken { port: p, program: Some(name), .. } if *p == port && name == "sleep"), "{state:?}");
}

/// The port offered is one the system lets a route have, whatever the list of ports held says.
#[cfg(target_os = "macos")]
#[test]
fn a_mac_offers_a_port_that_can_be_listened_on() {
    let k = kit("offered");
    let there = program();
    k.ctl.osc_routes.rt.locked().held_by = Arc::new(Vec::new);
    let free = k.ctl.osc_routes.rt.locked().free(&[], there.port - 1).unwrap();
    assert!(free > there.port, "{free} is held");
    assert!(UdpSocket::bind((Ipv4Addr::LOCALHOST, free)).is_ok());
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
    let mut running = Running::start(Arc::new(Vrchat(vrchat.port)), [unheld(), unheld()]).unwrap();
    running.open(Door::Osc(listens), false).unwrap();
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

/// A pad of a device goes to a program, a value of a program's to a device; the device gone is said, and its route runs again once it is
/// back.
#[test]
fn a_midi_device_is_heard_and_told_while_a_route_uses_it() {
    let k = kit("midi");
    let devices = Made::new(&["Pads"], &["Lamps"]);
    k.ctl.midi.stand_in(devices.clone());
    let (a, b, listens) = (program(), program(), unheld());
    assert_eq!(devices.listed.load(Ordering::Relaxed), 0, "nothing looks for a device");
    let mut r = made_route("Pads", "/midi/1/control/7", to(b.port), "/dim");
    r.change.scale = Some(routes::Scale { from: [0.0, 127.0], to: [0.0, 1.0] });
    let id = k.save(r);
    assert_eq!(k.state(id), State::Runs { beside: None });
    assert_eq!(devices.opened(), ["Pads"]);
    assert!(devices.says("Pads", [0xb0, 7, 127]) && devices.says("Pads", [0xb0, 8, 1]));
    let got = b.hears(5_000);
    assert_eq!((got[0].addr.as_str(), &got[0].args[..]), ("/dim", &[OscType::Float(1.0)][..]));
    assert!(b.hears(200).is_empty(), "the other knob is nobody's");

    let out = k.save(made(port(listens), "/pad", Place::Midi { name: "Lamps".into() }, "/midi/2/note/36"));
    assert!(k.state(out).runs());
    a.says(listens, "/pad", 100.0);
    assert!(within(5_000, || *devices.told.locked() == [("Lamps".to_string(), [0x91, 36, 100])]));

    devices.ins.locked().clear();
    k.ctl.osc_routes_look();
    assert_eq!(k.state(id), State::Device { name: "Pads".into(), held: false });
    assert!(k.state(out).runs(), "the others go on");
    devices.ins.locked().push("Pads".into());
    devices.held.locked().push("Pads".into());
    k.ctl.osc_routes_look();
    assert_eq!(k.state(id), State::Device { name: "Pads".into(), held: true });
    devices.held.locked().clear();
    k.ctl.osc_routes_look();
    assert!(k.state(id).runs());
    k.ctl.osc_routes_command(Command::On { id, on: false });
    assert!(devices.opened().is_empty(), "closed with its last route");
}

fn made_route(device: &str, only: &str, place: Place, path: &str) -> Route {
    made(From::Midi { name: device.into() }, only, place, path)
}

/// While a window waits for a pad every device is heard, and no longer.
#[test]
fn the_pad_pressed_is_told_to_the_window_that_waits() {
    let k = kit("learns");
    let made = Made::new(&["Pads", "Keys"], &[]);
    k.ctl.midi.stand_in(made.clone());
    let moved = || k.ctl.view().osc_routes.devices.clone().and_then(|d| d.moved);
    k.ctl.osc_routes_command(Command::Devices);
    assert_eq!(k.ctl.view().osc_routes.devices.as_ref().unwrap().ins, ["Pads", "Keys"]);
    assert!(made.opened().is_empty(), "their names open nothing");
    k.ctl.osc_routes_command(Command::Learn(true));
    assert_eq!(made.opened(), ["Keys", "Pads"]);
    made.says("Keys", [0x80, 1, 0]);
    made.says("Keys", [0x90, 5, 80]);
    assert!(within(5_000, || moved().is_some_and(|(name, m, _)| name == "Keys" && m.what == routes::midi::What::Note(5))));
    k.ctl.osc_routes_command(Command::Learn(false));
    assert!(made.opened().is_empty());
}

/// Universes of both kinds, there and back: heard on the channels a route takes, sent whole, and their end said.
#[test]
fn a_universe_of_lights_is_heard_and_sent() {
    for how in lights::How::ALL {
        let k = kit(how.name());
        let (a, b, listens) = (program(), program(), unheld());
        let (heard, sent) = (unheld(), program());
        let ports = |p: u16| match how { lights::How::ArtNet => [p, 1], lights::How::Sacn => [1, p] };
        k.ctl.osc_routes.rt.locked().lights = ports(heard);
        let first = *how.universes().start();
        let id = k.save(made(From::Lights { how, universe: first, others: false }, &lights::address(first, 3), to(b.port), "/lamp"));
        assert!(k.state(id).runs(), "{how:?} {:?}", k.state(id));
        let mut levels = [0u8; CHANNELS];
        levels[2] = 200;
        a.socket.send_to(&lights::write(how, first, 1, &[7; 16], false, &levels), (Ipv4Addr::LOCALHOST, heard)).unwrap();
        let got = b.hears(5_000);
        assert_eq!((got[0].addr.as_str(), &got[0].args[..]), ("/lamp", &[OscType::Int(200)][..]), "{how:?}");
        k.ctl.osc_routes_command(Command::On { id, on: false });
        is_let_go(heard);

        k.ctl.osc_routes.rt.locked().lights = ports(sent.port);
        let out = k.save(made(port(listens), "/dim", Place::Lights { how, universe: first, to: Reach::Here }, &lights::address(first, 512)));
        assert!(k.state(out).runs());
        a.says(listens, "/dim", 90.0);
        sent.socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut buf = [0u8; 2_048];
        let n = sent.socket.recv(&mut buf).unwrap();
        let frame = lights::read(how, &buf[..n]).unwrap();
        assert_eq!((frame.universe, frame.levels[511], frame.levels.iter().filter(|l| **l != 0).count()), (first, 90, 1));
        let n = sent.socket.recv(&mut buf).unwrap();
        assert_eq!(lights::read(how, &buf[..n]).unwrap().levels[511], 90, "said again while nothing changes");
    }
}

/// A connection of each kind, in both framings; one that is not answered waits, and is there once the other side is.
#[test]
fn a_connection_carries_messages_both_ways() {
    for slip in [false, true] {
        let k = kit(if slip { "tcp-slip" } else { "tcp" });
        let (a, b, listens, waits) = (program(), program(), unheld(), unheld_tcp());
        // One waits for calls: what comes goes to a program, and what a program says goes to whoever called.
        let server = Wire { to: None, port: waits, slip, others: false };
        let id = k.save(made(From::Wire(server), "/x", to(b.port), "/y"));
        assert!(k.state(id).runs(), "{:?}", k.state(id));
        let back = k.save(made(port(listens), "/z", Place::Wire(server), "/z"));
        assert!(k.state(back).runs(), "{:?}", k.state(back));
        let mut caller = TcpStream::connect((Ipv4Addr::LOCALHOST, waits)).unwrap();
        caller.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        caller.write_all(&packed(&bytes("/x", 0.5), slip)).unwrap();
        assert_eq!(b.hears(5_000)[0].addr, "/y");
        assert!(within(5_000, || {
            a.says(listens, "/z", 1.0);
            let mut buf = [0u8; 512];
            caller.set_read_timeout(Some(Duration::from_millis(200))).unwrap();
            let Ok(n) = caller.read(&mut buf) else { return false };
            let mut heard = Vec::new();
            Cutter::default().take(&buf[..n], |p| heard.extend(messages_in(p))).unwrap();
            heard.first().is_some_and(|m| m.addr == "/z")
        }));

        // One that calls: the other side comes later.
        let there = unheld_tcp();
        let calls = k.save(made(port(listens), "/call", Place::Wire(Wire { to: Some(Ipv4Addr::LOCALHOST), port: there, slip, others: false }), "/called"));
        assert!(k.state(calls).runs());
        k.ctl.osc_routes_command(Command::Watch);
        let live = |f: fn(&orbiters_n4n0_core::routes::engine::Live) -> bool| within(5_000, || {
            k.ctl.osc_routes_command(Command::Watch);
            k.ctl.view().osc_routes_live.iter().find(|l| l.id == calls).is_some_and(f)
        });
        assert!(live(|l| l.waits), "nobody answers yet");
        let answers = TcpListener::bind((Ipv4Addr::LOCALHOST, there)).unwrap();
        let mut other = answers.accept().unwrap().0;
        assert!(live(|l| !l.waits));
        a.says(listens, "/call", 3.0);
        other.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut buf = [0u8; 512];
        let n = other.read(&mut buf).unwrap();
        assert_eq!(buf[..n], packed(&bytes("/called", 3.0), slip));

        // Off, nobody is let in any more.
        for id in [id, back, calls] {
            k.ctl.osc_routes_command(Command::On { id, on: false });
        }
        assert!(k.ctl.osc_routes.rt.locked().running.is_none());
        assert!(TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, waits)), Duration::from_millis(500)).is_err());
    }
}

/// Connected to, the port of another program's is said; none of it is opened.
#[test]
fn a_connections_port_that_is_taken_is_said() {
    let k = kit("tcp-taken");
    let theirs = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = theirs.local_addr().unwrap().port();
    let b = program();
    let id = k.save(made(From::Wire(Wire { to: None, port, slip: false, others: false }), "", to(b.port), ""));
    assert!(matches!(k.state(id), State::Taken { port: p, .. } if p == port), "{:?}", k.state(id));
    assert!(k.ctl.osc_routes.rt.locked().running.is_none());
    drop(theirs);
    k.ctl.osc_routes_look();
    assert!(k.state(id).runs(), "{:?}", k.state(id));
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

/// Developer: the same on a Mac, at 1,000 messages a second from one port to another (`-- --ignored --nocapture osc_routes_cost_on_a_mac`):
/// the processor time of this process without the two programs that send and hear, whose threads count their own.
#[cfg(target_os = "macos")]
#[test]
#[ignore]
fn osc_routes_cost_on_a_mac() {
    fn spent(of: libc::clockid_t) -> f64 {
        let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        // SAFETY: a clock of this process read into a variable of ours.
        unsafe { libc::clock_gettime(of, &mut t) };
        t.tv_sec as f64 * 1_000.0 + t.tv_nsec as f64 / 1_000_000.0
    }
    let k = kit("cost");
    let (a, b, listens) = (program(), program(), unheld());
    let (got, theirs) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
    let (hears, n, t) = (b.socket.try_clone().unwrap(), got.clone(), theirs.clone());
    std::thread::spawn(move || {
        let mut buf = [0u8; 2_048];
        loop {
            if hears.recv_from(&mut buf).is_ok() {
                n.fetch_add(1, Ordering::Relaxed);
                t.store((spent(libc::CLOCK_THREAD_CPUTIME_ID) * 1_000.0) as u64, Ordering::Relaxed);
            }
        }
    });
    let run = |what: &str, to: Option<u16>| {
        std::thread::sleep(Duration::from_millis(500));
        got.store(0, Ordering::Relaxed);
        let all = || (spent(libc::CLOCK_PROCESS_CPUTIME_ID), spent(libc::CLOCK_THREAD_CPUTIME_ID), theirs.load(Ordering::Relaxed) as f64 / 1_000.0);
        let (before, began) = (all(), Instant::now());
        for turn in 0..500u64 {
            for n in 0..20 {
                if let Some(to) = to {
                    a.says(to, &format!("/avatar/parameters/v2/Face{n}"), (turn * 20 + n) as f32 / 10_000.0);
                }
            }
            std::thread::sleep((began + Duration::from_millis((turn + 1) * 20)).saturating_duration_since(Instant::now()));
        }
        let ms = began.elapsed().as_secs_f64() * 1_000.0;
        std::thread::sleep(Duration::from_millis(200));
        let after = all();
        let ours = (after.0 - before.0) - (after.1 - before.1) - (after.2 - before.2);
        println!("{what}: {:.2} % of a core; {} of 10000 arrived in {ms:.0} ms", ours / ms * 100.0, got.load(Ordering::Relaxed));
    };
    run("nothing sent", None);
    run("a program alone", Some(b.port));
    let id = k.save(made(port(listens), "/avatar/parameters/*", to(b.port), "/face/*"));
    assert!(k.state(id).runs());
    run("a route, the page closed", Some(listens));
    k.ctl.osc_routes_command(Command::Watch);
    k.ctl.osc_routes.watched_until.store(super::super::unix_ms() + 12_000, Ordering::Release);
    run("the same on show", Some(listens));
}
