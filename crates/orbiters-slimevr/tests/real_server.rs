//! SlimeVR's real server with a made-up person: six Wi-Fi trackers, a headset and two controllers, all on 127.0.0.1, the server in a cage
//! (`cage/java.sh`). Under a minute. It is the check a new version of the server has to pass:
//!
//!     ORBITERS_SLIMEVR_JAVA=<runtime>/bin/java ORBITERS_SLIMEVR_JAR=<slimevr.jar> cargo test -p orbiters-slimevr --test real_server -- --ignored --nocapture
#![cfg(target_os = "macos")]

use orbiters_slimevr::{folder, open_already, Body, Event, Link, NoStart, Reset, Sensor, Server, Setup, Step};
use orbiters_trackers::{Part, Pose, Quat, State, Vec3};
use std::net::{TcpListener, UdpSocket};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
    Arc, Mutex,
};
use std::time::{Duration, Instant};

/// Not the trackers' own port, so that a real one that calls meanwhile finds nobody.
const PORT: u16 = 16969;
const WORN: [Part; 6] = [Part::Hip, Part::LeftUpperLeg, Part::RightUpperLeg, Part::LeftLowerLeg, Part::RightLowerLeg, Part::UpperChest];
const CHEST: usize = 5;

fn given(name: &str) -> PathBuf {
    std::env::var_os(name).unwrap_or_else(|| panic!("{name} is not set")).into()
}

/// Java in its cage, as a program to be given as Java.
fn caged_java(root: &Path) -> PathBuf {
    let cage = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cage");
    let (java, library) = (root.join("java"), root.join("loopback.dylib"));
    let made = std::process::Command::new("cc")
        .args(["-arch", "arm64", "-arch", "arm64e", "-dynamiclib", "-o"])
        .arg(&library)
        .arg(cage.join("loopback.c"))
        .status()
        .unwrap();
    assert!(made.success());
    let quoted = |p: &Path| format!("'{}'", p.display());
    let home = PathBuf::from(std::env::var_os("HOME").unwrap());
    let words = [&cage.join("java.sh"), root, &given("ORBITERS_SLIMEVR_JAVA"), &library].map(quoted).join(" ");
    std::fs::write(&java, format!("#!/bin/sh\nexport HOME_OF_PERSON={}\nexec /bin/sh {words} \"$@\"\n", quoted(&home))).unwrap();
    std::fs::set_permissions(&java, PermissionsExt::from_mode(0o755)).unwrap();
    java
}

fn wait<T>(what: &str, seconds: u64, mut look: impl FnMut() -> Option<T>) -> T {
    let from = Instant::now();
    loop {
        if let Some(found) = look() {
            println!("{:5.2} s  {what}", from.elapsed().as_secs_f32());
            return found;
        }
        assert!(from.elapsed().as_secs() < seconds, "{what}: not in {seconds} s");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// How many servers of this folder are there as processes: its port closes well before it has ended.
fn count(folder: &Path) -> usize {
    // (Java alone: the shell that keeps it has the same words behind its own.)
    let found = std::process::Command::new("pgrep").arg("-f").arg(format!("^[^ ]*/bin/java .*{}/tmp", folder.display())).output().unwrap();
    String::from_utf8_lossy(&found.stdout).lines().count()
}

/// What the made-up person does.
#[derive(Default)]
struct Person {
    gone: AtomicBool,
    chest_off: AtomicBool,
    /// Radians in f32 bits: the whole body to the left, the left thigh up.
    turned: AtomicU32,
    thigh: AtomicU32,
    /// The number of the tracker that is being tapped, from one.
    tapped: AtomicU32,
}

impl Person {
    fn turn(&self) -> f32 {
        f32::from_bits(self.turned.load(Relaxed))
    }
    fn set(what: &AtomicU32, v: f32) {
        what.store(v.to_bits(), Relaxed);
    }
}

/// One Wi-Fi tracker, as its firmware speaks. Each begins with an error of its own in direction, which the full reset has to find.
fn tracker(i: usize, person: Arc<Person>) {
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    socket.connect(("127.0.0.1", PORT)).unwrap();
    socket.set_read_timeout(Some(Duration::from_millis(4))).unwrap();
    let mut number = 0u64;
    let mut send = |kind: u32, body: &[u8]| {
        let _ = socket.send(&[&kind.to_be_bytes()[..], &number.to_be_bytes(), body].concat());
        number += 1;
    };
    let mut hello: Vec<u8> = [16u32, 8, 2, 0, 0, 0, 22].iter().flat_map(|v| v.to_be_bytes()).collect();
    hello.extend(b"\x050.7.0\x02\x00\x00\x00\x00");
    hello.push(i as u8 + 1);
    let (mut heard, mut called, mut told) = (None::<Instant>, None::<Instant>, None::<Instant>);
    let mut buffer = [0; 600];
    for tick in 0u64.. {
        if person.gone.load(Relaxed) {
            return;
        }
        if i == CHEST && person.chest_off.load(Relaxed) {
            heard = None;
            while socket.recv(&mut buffer).is_ok() {}
            continue;
        }
        let known = heard.is_some_and(|h| h.elapsed().as_secs() < 3);
        if let Ok(length) = socket.recv(&mut buffer) {
            heard = Some(Instant::now());
            match (buffer[0], buffer[3]) {
                // Its hello, answered: tell of the one sensor.
                (3, _) if !known => send(15, &[0, 1, 0, 8]),
                (_, 10) if length == 16 => send(10, &buffer[12..16]),
                _ => {}
            }
        }
        if !known {
            if called.is_none_or(|c| c.elapsed().as_secs() >= 1) {
                called = Some(Instant::now());
                send(3, &hello);
            }
            continue;
        }
        if told.is_none_or(|t| t.elapsed().as_secs() >= 1) {
            told = Some(Instant::now());
            send(12, &[3.9f32.to_be_bytes(), (0.5 + i as f32 / 20.0).to_be_bytes()].concat());
            send(19, &[255, (-50i8 - i as i8) as u8]);
        }
        let thigh = if i == 1 { f32::from_bits(person.thigh.load(Relaxed)) } else { 0.0 };
        // Worn on the front of the body, which is what the server takes for granted.
        let front = Quat::from_rotation_y(std::f32::consts::PI);
        // (Never quite still: the server passes on only what is another than before.)
        let still = Quat::from_rotation_x((tick % 2) as f32 * 2e-4);
        let turn = Quat::from_rotation_y(0.6 * i as f32 + person.turn()) * Quat::from_rotation_x(thigh) * front * still;
        let raw = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2) * turn;
        let jolt = if person.tapped.load(Relaxed) == i as u32 + 1 { 14.0 } else { 0.0 };
        send(4, &[&[0f32, jolt, (tick % 2) as f32 * 0.01].map(f32::to_be_bytes).concat()[..], &[0]].concat());
        send(17, &[&[0, 1][..], &raw.to_array().map(f32::to_be_bytes).concat(), &[3]].concat());
    }
}

#[derive(Default)]
struct Told {
    ready: bool,
    calling: Vec<String>,
    sensors: Vec<Sensor>,
    can_mount: bool,
    resets: Vec<(Reset, Step)>,
    bodies: Vec<Body>,
    taps: Vec<String>,
}
type Seen = Arc<Mutex<Told>>;

fn clock(from: Instant) -> impl Fn() -> i64 + Send + Copy {
    move || from.elapsed().as_nanos() as i64 + 1
}

fn connect(server: &mut Server, from: Instant) -> (Link, Seen) {
    let seen = Seen::default();
    let told = seen.clone();
    let link = server.connect(clock(from), move |event| {
        let mut told = told.lock().unwrap();
        match event {
            Event::Ready => told.ready = true,
            Event::Calling(c) => told.calling = c,
            Event::Sensors(s) => told.sensors = s,
            Event::CanReset { mounting, .. } => told.can_mount = mounting,
            Event::Reset { kind, step } => told.resets.push((kind, step)),
            Event::Body(b) => told.bodies.push(b),
            Event::Tapped(serial) => told.taps.push(serial),
            Event::Ended(why) => println!("         a link ended: {why:?}"),
        }
    });
    (link.unwrap(), seen)
}

/// The headset sways half a metre to each side, 1.6 m up; the hands are at the hips.
fn headset(at_ns: i64, turned: f32) -> (Pose, [Pose; 2]) {
    let x = (at_ns as f64 / 1e9 * 1.5).sin() as f32 * 0.5;
    let pose = |place| Pose { at_ns, place, turn: Quat::from_rotation_y(turned), speed: None };
    (pose(Vec3::new(x, 1.6, 0.0)), [-0.3, 0.3].map(|side| pose(Vec3::new(x + side, 1.0, -0.2))))
}

/// The bodies of the next while.
fn watch(seen: &Seen, ms: u64) -> Vec<Body> {
    seen.lock().unwrap().bodies.clear();
    std::thread::sleep(Duration::from_millis(ms));
    std::mem::take(&mut seen.lock().unwrap().bodies)
}

fn point(body: &Body, part: Part) -> Pose {
    let point = body.points.iter().find(|p| p.part == Some(part)).unwrap_or_else(|| panic!("no {part:?} in {body:?}"));
    point.pose.unwrap_or_else(|| panic!("{part:?} has no pose: {:?}", point.state))
}

fn near(what: &str, is: Vec3, should: Vec3, by: f32) {
    println!("         {what}: {is:.3}, expected {should:.3}");
    assert!(is.distance(should) < by, "{what}");
}

fn mean(all: impl Iterator<Item = Vec3>) -> Vec3 {
    let (sum, n) = all.fold((Vec3::ZERO, 0.0), |(s, n), v| (s + v, n + 1.0));
    sum / n
}

#[test]
#[ignore = "needs SlimeVR's server and a Java for it (the first lines say how)"]
fn a_made_up_person() {
    assert!(!open_already(), "a SlimeVR runs on this Mac: close it first");
    let root = tempfile::tempdir().unwrap();
    let root = root.path().canonicalize().unwrap();
    let setup = Setup { java: caged_java(&root), jar: given("ORBITERS_SLIMEVR_JAR"), folder: root.join("a"), port: PORT, receivers: false };
    let from = Instant::now();

    // Somebody's own SlimeVR is left alone.
    let theirs = TcpListener::bind("127.0.0.1:21110").unwrap();
    assert!(matches!(Server::start(&setup), Err(NoStart::AlreadyOpen)));
    assert!(!setup.folder.exists());
    drop(theirs);

    let mut server = Server::start(&setup).unwrap();
    println!("{:5.2} s  the server answers", from.elapsed().as_secs_f32());
    let (link, seen) = connect(&mut server, from);
    wait("the headset is taken", 5, || seen.lock().unwrap().ready.then_some(()));

    let person = Arc::new(Person::default());
    let link = Arc::new(Mutex::new(Some(link)));
    let mut threads: Vec<_> = (0..WORN.len())
        .map(|i| {
            let p = person.clone();
            std::thread::spawn(move || tracker(i, p))
        })
        .collect();
    threads.push({
        let (link, person) = (link.clone(), person.clone());
        std::thread::spawn(move || {
            while !person.gone.load(Relaxed) {
                let (head, hands) = headset(clock(from)(), person.turn());
                if let Some(link) = &*link.lock().unwrap() {
                    link.place(Some(&head), [Some(&hands[0]), Some(&hands[1])]);
                }
                std::thread::sleep(Duration::from_millis(11));
            }
        })
    });
    let with = |what: &dyn Fn(&Link) -> bool| assert!(what(link.lock().unwrap().as_ref().unwrap()));

    // New trackers: accepted, told where they are worn, by the order of their batteries.
    let calling = wait("six trackers call", 5, || Some(seen.lock().unwrap().calling.clone()).filter(|c| c.len() == 6));
    assert!(seen.lock().unwrap().sensors.is_empty(), "nobody is let in unasked");
    calling.iter().for_each(|c| with(&|l| l.accept(c)));
    let sensors = wait("they are in, with their batteries", 8, || {
        Some(seen.lock().unwrap().sensors.clone()).filter(|s| s.len() == 6 && s.iter().all(|s| s.tracker.battery.is_some()))
    });
    for (i, sensor) in sensors.iter().enumerate() {
        assert_eq!((sensor.tracker.serial.clone(), sensor.tracker.state), (format!("udp:02:00:00:00:00:0{}:0", i + 1), State::NotPlaced));
        assert!((sensor.tracker.battery.unwrap().share - (0.5 + i as f32 / 20.0)).abs() < 0.011, "{sensor:?}");
        with(&|l| l.assign(sensor, Some(WORN[i])));
    }
    let placed = |seen: &Seen| seen.lock().unwrap().sensors.iter().map(|s| s.tracker.part).eq(WORN.map(Some)).then_some(());
    wait("each knows where it is worn", 3, || placed(&seen));
    // Its name, and that its mounting was chosen by hand, stay when it is given another part.
    let chest = || seen.lock().unwrap().sensors[CHEST].clone();
    with(&|l| l.mount(&chest(), Quat::from_rotation_y(std::f32::consts::PI), true));
    wait("the chest's mounting holds", 3, || chest().mounting.by_hand.then_some(()));
    with(&|l| l.rename(&chest(), "Brust"));
    wait("it has a name", 3, || (chest().tracker.name.as_deref() == Some("Brust")).then_some(()));
    with(&|l| l.assign(&chest(), None));
    wait("it is worn nowhere", 3, || chest().tracker.part.is_none().then_some(()));
    with(&|l| l.assign(&chest(), Some(Part::UpperChest)));
    wait("and is back", 3, || placed(&seen));
    assert!(chest().mounting.by_hand && chest().tracker.name.is_some(), "{:?}", chest());
    with(&|l| l.mount(&chest(), Quat::from_rotation_y(std::f32::consts::PI), false));
    wait("nothing by hand any more", 3, || (!chest().mounting.by_hand).then_some(()));

    let reset = |seen: &Seen, kind, ms| {
        seen.lock().unwrap().resets.clear();
        with(&|l| l.reset(kind, &[], Duration::from_millis(ms)));
        wait(&format!("reset: {kind:?}"), 5, || seen.lock().unwrap().resets.contains(&(kind, Step::Done)).then_some(()));
    };
    reset(&seen, Reset::Full, 1200);
    assert!(matches!(seen.lock().unwrap().resets[0], (_, Step::Counting { of, .. }) if of.as_millis() == 1200));

    // The body hangs from the headset, straight down; its speeds are what its places say.
    let bodies = watch(&seen, 1000);
    println!("         {} bodies in a second", bodies.len());
    assert!(bodies.len() > 60);
    let last = bodies.last().unwrap();
    let mut parts: Vec<Part> = last.points.iter().filter_map(|p| p.part).collect();
    parts.sort();
    assert_eq!(parts, [Part::UpperChest, Part::Hip, Part::LeftKnee, Part::RightKnee, Part::LeftFoot, Part::RightFoot], "no sensor speaks for the elbows");
    let hip = point(last, Part::Hip);
    let (left, right) = (point(last, Part::LeftFoot).place, point(last, Part::RightFoot).place);
    // (Not under the hip: the server holds feet where they stand while the body sways.)
    assert!((0.1..0.4).contains(&(right.x - left.x)) && left.y < 0.2 && (0.6..1.1).contains(&hip.place.y), "{left} {right} {hip:?}");
    let under = |b: &Body| (point(b, Part::Hip).place.x - headset(point(b, Part::Hip).at_ns, 0.0).0.place.x).abs();
    let worst = bodies.iter().map(under).fold(0.0, f32::max);
    println!("         the hip is {worst:.3} m beside the headset at most, which moves 0.75 m/s at most");
    assert!(worst < 0.09);
    let (a, b) = (point(&bodies[bodies.len() / 2 - 20], Part::Hip), point(&bodies[bodies.len() / 2 + 20], Part::Hip));
    let between = mean(bodies[bodies.len() / 2 - 20..bodies.len() / 2 + 20].iter().map(|b| point(b, Part::Hip).speed.unwrap().linear));
    near("the hip's speed", between, (b.place - a.place) / ((b.at_ns - a.at_ns) as f32 / 1e9), 0.12);

    // A thigh goes up, then the whole body turns to the left, a radian a second.
    Person::set(&person.thigh, 1.2);
    std::thread::sleep(Duration::from_millis(500));
    let up = watch(&seen, 100).pop().unwrap();
    near("the knee is ahead of the hip", point(&up, Part::LeftKnee).place - point(&up, Part::RightKnee).place, Vec3::new(-0.2, 0.25, -0.36), 0.12);
    let start = Instant::now();
    let turning = std::thread::spawn({
        let person = person.clone();
        move || {
            while start.elapsed().as_secs_f32() < 1.57 {
                Person::set(&person.turned, start.elapsed().as_secs_f32());
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    });
    std::thread::sleep(Duration::from_millis(400));
    let bodies = watch(&seen, 800);
    near("the raised thigh turns", mean(bodies.iter().map(|b| point(b, Part::LeftKnee).speed.unwrap().angular)), Vec3::Y, 0.2);
    turning.join().unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let turned = watch(&seen, 100).pop().unwrap();
    near("a quarter to the left: ahead is", point(&turned, Part::Hip).turn * Vec3::NEG_Z, Vec3::NEG_X, 0.15);
    Person::set(&person.thigh, 0.0);
    Person::set(&person.turned, 0.0);

    // A mounting reset is done, not passed over (what it finds is only right with a real lean).
    wait("a mounting reset may be asked for", 3, || seen.lock().unwrap().can_mount.then_some(()));
    reset(&seen, Reset::Mounting, 0);
    reset(&seen, Reset::Full, 0);

    // The chest falls silent: lost, without a place, while the hip's own sensor still speaks for the hip. And it comes back.
    person.chest_off.store(true, Relaxed);
    let state = |part| seen.lock().unwrap().bodies.last().and_then(|b| b.points.iter().find(|p| p.part == Some(part)).map(|p| (p.state, p.pose.is_some())));
    wait("the chest is lost", 9, || (state(Part::UpperChest) == Some((State::Lost, false))).then_some(()));
    assert_eq!(state(Part::Hip), Some((State::Good, true)));
    person.chest_off.store(false, Relaxed);
    wait("and found", 5, || (state(Part::UpperChest) == Some((State::Good, true))).then_some(()));

    // One tap is felt once, and by the one that was tapped.
    with(&|l| l.listen_for_taps(true));
    std::thread::sleep(Duration::from_millis(700));
    person.tapped.store(4, Relaxed);
    std::thread::sleep(Duration::from_millis(60));
    person.tapped.store(0, Relaxed);
    wait("the tap is felt", 3, || (!seen.lock().unwrap().taps.is_empty()).then_some(()));
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(seen.lock().unwrap().taps, ["udp:02:00:00:00:00:04:0"]);
    with(&|l| l.listen_for_taps(false));

    // Ended a moment after a change: it is kept, and nothing is left behind.
    with(&|l| l.eyes(1.5));
    with(&|l| l.rename(&seen.lock().unwrap().sensors[0].clone(), "Hüfte"));
    assert!(server.runs() && count(&setup.folder) == 1);
    let stopping = Instant::now();
    server.stop();
    println!("{:5.2} s  ended, the last change's time in it", stopping.elapsed().as_secs_f32());
    assert!(count(&setup.folder) == 0 && !open_already());
    drop(UdpSocket::bind(("127.0.0.1", PORT)).expect("the trackers' port is free"));
    *link.lock().unwrap() = None;

    // The other computer: only the records reach it, and it knows them all.
    let records = folder::take(&setup.folder, &folder::Records::default()).unwrap();
    assert_eq!((records.trackers.len(), records.body.as_ref().and_then(|b| b.eyes)), (6, Some(1.5)), "{records:?}");
    assert!(records.trackers.iter().all(|t| t.accepted) && records.trackers[0].name.as_deref() == Some("Hüfte"), "{records:?}");
    let other = Setup { folder: root.join("b"), ..setup };
    folder::put(&other, &records, &[]).unwrap();
    // It is started by a program that is then killed: the server goes with it.
    let mut holder = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "a_program_that_is_killed"])
        .env("ORBITERS_SLIMEVR_HOLD", &other.folder)
        .env("ORBITERS_SLIMEVR_CAGED", &other.java)
        .spawn()
        .unwrap();
    let known = root.join("known");
    wait("the second one knows them unasked", 15, || known.exists().then_some(()));
    holder.kill().unwrap();
    holder.wait().unwrap();
    // N4N0 is started again at once, while that one is still on its way out.
    let mut server = Server::start(&other).unwrap();
    let (_link, seen) = connect(&mut server, from);
    wait("one started right after the kill has them all", 9, || {
        (placed(&seen) == Some(()) && seen.lock().unwrap().sensors.iter().all(|s| s.tracker.state == State::Good)).then_some(())
    });
    wait("it is the only one", 9, || (count(&other.folder) == 1).then_some(()));
    server.stop();
    assert_eq!(count(&other.folder), 0);
    person.gone.store(true, Relaxed);
    threads.into_iter().for_each(|t| t.join().unwrap());
}

#[test]
#[ignore = "part of a_made_up_person"]
fn a_program_that_is_killed() {
    let Some(folder) = std::env::var_os("ORBITERS_SLIMEVR_HOLD").map(PathBuf::from) else { return };
    let known = folder.with_file_name("known");
    let setup = Setup { java: given("ORBITERS_SLIMEVR_CAGED"), jar: given("ORBITERS_SLIMEVR_JAR"), folder, port: PORT, receivers: false };
    let mut server = Server::start(&setup).unwrap();
    let (_link, seen) = connect(&mut server, Instant::now());
    loop {
        std::thread::sleep(Duration::from_millis(20));
        let told = seen.lock().unwrap();
        if told.sensors.iter().map(|s| s.tracker.part).eq(WORN.map(Some))
            && told.sensors.iter().all(|s| s.tracker.state == State::Good)
            && told.calling.is_empty()
        {
            std::fs::write(&known, "").unwrap();
        }
    }
}
