//! Leave is taken as an effect happens: every effect there is, with everything it stands on taken away between its being asked
//! for and its being done (verify2-r24).

use super::games::Sight;
use super::outside::Outside;
use super::permit::{is_that_instance, seat_here, Permit};
use super::tests::*;
use super::*;
use crate::controller::shares::tests::{capture_at, stand_in, Seen as Requests};
use crate::controller::through::{Leave, Through};
use crate::roster::{Driver, VrchatRun};
use orbiters_core::protocol::{SourceSpec, WorkerCommand};
use orbiters_core::settings::{Photo3dLength, PictureMode};

/// Everything an effect could need, ready: a session with a game up in its own private instance, a picture recorded and bound,
/// the person's word for every kind of thing.
struct Rig {
    b: Bench,
    a: Session,
    game: GameHandle,
    capture: CaptureHandle,
    dir: PathBuf,
    /// Where its game takes OSC: nobody's VRChat.
    osc: std::net::UdpSocket,
    /// What of the direct ones was done.
    done: Arc<Mutex<Vec<&'static str>>>,
    /// What the stand-in Orbiters was asked.
    orbiters: Mutex<Option<Requests>>,
    lease: Mutex<Option<LeaseHandle>>,
}

impl Rig {
    fn new(name: &str) -> Self {
        let b = bench(name);
        b.ctl.update(|s| s.settings.consent_acknowledged = true);
        let a = b.core.open();
        let game = b.game(&a, 1, PID, oscquery());
        // Nothing a test sends reaches a VRChat: its game takes OSC here.
        let osc = std::net::UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        let port = osc.local_addr().unwrap().port();
        b.core.inner.lock().unwrap().games[0].osc = Some((port, port));
        let mark = b.ctl.sides.marks()[0].clone();
        b.ctl.sides.put(SideMark { osc_in: port, osc_out: port, ..mark });
        b.ctl.sides.set_roster(vec![run(PID, 1, port, Driver::Person)]);
        b.core.been_in(&b.ctl, WORLD);
        let capture = b.accepted(&a, 5);
        // Its folder bound, as the worker begins; the camera is lent meanwhile.
        b.records(&game, 5);
        let dir = b.worker_started(5, "2026-11-23_10-00-00_Mine");
        b.idle();
        b.give_back();
        for class in Class::ALL {
            b.core.allow(class);
        }
        Self { b, a, game, capture, dir, osc, done: Arc::default(), orbiters: Mutex::default(), lease: Mutex::default() }
    }

    fn ticket(&self) -> Ticket {
        Ticket { session: self.a.id(), epoch: self.b.ctl.identity_epoch() }
    }

    /// The person says yes to what waits.
    fn yes(&self) {
        for request in self.b.ctl.view().addon_consent.requests.clone() {
            self.b.core.command(Command::Answer { request: request.id, allow: true });
        }
    }

    fn count(&self, what: &'static str) -> usize {
        self.b.outside.times(what) + self.done.lock().unwrap().iter().filter(|d| **d == what).count()
    }

    /// `what` itself, judged and done by a stand-in.
    fn direct(&self, name: &'static str, what: &What<'_>) {
        let done = self.done.clone();
        let _ = self.b.core.effect(self.ticket(), what, None, |_| {
            done.lock().unwrap().push(name);
            Ok(())
        });
    }

    fn lease(&self) -> LeaseHandle {
        let handle = LeaseHandle::issue();
        let mut inner = self.b.core.inner.lock().unwrap();
        let epoch = inner.epoch;
        inner.leases.push(Lease { handle: handle.clone(), session: self.a.id(), epoch, token: 7, ends: Instant::now() + Duration::from_secs(60) });
        handle
    }

    /// The recording of its picture is under way, the camera lent for it.
    fn recording(&self) {
        self.b.lend_for(&self.game, Some(5));
        self.b.ctl.update(|s| s.capture.state = CaptureState::Recording);
    }

    /// Orbiters, from here: a stand-in that keeps what it was asked.
    fn orbiters(&self) {
        let item = || capture_at(3, 1);
        let (api, seen) = stand_in(vec![("GET", 200, item()), ("PUT", 200, item()), ("DELETE", 200, item()), ("POST", 200, r#"{"added":1,"skipped":0}"#.into())]);
        *self.b.outside.orbiters.lock().unwrap() = Some(api);
        *self.orbiters.lock().unwrap() = Some(seen);
    }

    /// What changed something there: each request that was sent, whole.
    fn writes(&self) -> usize {
        self.orbiters.lock().unwrap().as_ref().map_or(0, |seen| seen.lock().unwrap().iter().filter(|(request, _)| !request.starts_with("GET")).count())
    }

    /// The camera poses its game was sent.
    fn poses(&self) -> usize {
        self.osc.set_read_timeout(Some(Duration::from_millis(60))).unwrap();
        let mut bytes = [0u8; 1024];
        let mut poses = 0;
        while let Ok(n) = self.osc.recv(&mut bytes) {
            if let Ok((_, rosc::OscPacket::Message(m))) = rosc::decoder::decode_udp(&bytes[..n]) {
                poses += usize::from(m.addr == "/usercamera/Pose");
            }
        }
        poses
    }

    fn told(&self, is: impl Fn(&WorkerCommand) -> bool) -> usize {
        self.b.ctl.test_commands.lock().unwrap().as_ref().map_or(0, |c| c.iter().filter(|c| is(c)).count())
    }

    /// A VRChat picture of the person's, and their yes to its being shared.
    fn picture(&self) {
        let path = self.b.dir.join("shot.png");
        image::RgbaImage::new(2, 2).save(&path).unwrap();
        self.b.shelf.world(&[], std::slice::from_ref(&path));
        assert_eq!(share(self).err(), Some(Refusal::AskedPerson(Class::Pictures)));
        self.yes();
    }

    /// This computer is a Mac, as far as its starts go.
    fn mac(&self) {
        let _ = self.b.machine.mac.set(crate::controller::launcher::MacMachine::in_folder(&self.b.dir.join("mac")));
    }

    fn media(&self, path: &Path, capture: bool) -> MediaHandle {
        let handle = MediaHandle::issue();
        let mut inner = self.b.core.inner.lock().unwrap();
        let epoch = inner.epoch;
        inner.media.push(Media { handle: handle.clone(), session: self.a.id(), epoch, world: WORLD.into(), world_name: "A World".into(), path: path.into(), capture });
        handle
    }

    fn until(&self, what: &str, done: impl Fn() -> bool) {
        let limit = Instant::now() + Duration::from_secs(60);
        while !done() {
            assert!(Instant::now() < limit, "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Bench {
    /// The app follows its game, and a worker is there to be told.
    fn followed(&self) {
        // Its OSC, to where its game takes it, and nothing of a VRChat's driven by a picture.
        let port = self.ctl.sides.marks()[0].osc_in;
        self.ctl.update(|s| s.settings.osc.vrchat_port = port);
        self.ctl.start_osc_with(false);
        self.ctl.update(|s| {
            s.settings.osc.enabled = false;
            s.vrchat.running = true;
            s.vrchat.pid = Some(PID);
            s.vrchat.world.world_id = Some(WORLD.into());
            s.vrchat.world.in_world = true;
        });
    }

    fn started_recordings(&self) -> usize {
        self.ctl.test_commands.lock().unwrap().as_ref().map_or(0, |c| c.iter().filter(|c| matches!(c, WorkerCommand::Start(_))).count())
    }
}

/// What is taken away between an effect's being asked for and its being done. Raw, as it stands the moment before anybody
/// cleans up after it.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Gone {
    Identity,
    SessionOver,
    Pause,
    /// Off in Settings; the server's yes.
    Switch,
    NoGrant,
    /// The person's word for that kind of thing.
    Word,
    /// Whose it is, or that it is still it.
    Ownership,
    /// The game's being in a private instance of its own.
    Private,
    /// The camera lent.
    LoanBack,
    /// The person chose that VRChat.
    Chosen,
}

const ALL: [Gone; 10] = [Gone::Identity, Gone::SessionOver, Gone::Pause, Gone::Switch, Gone::NoGrant, Gone::Word, Gone::Ownership, Gone::Private, Gone::LoanBack, Gone::Chosen];

impl Gone {
    fn take(self, r: &Rig) {
        let core = &r.b.core;
        match self {
            Gone::Identity => r.b.ctl.sign_in_for_test("b"),
            Gone::SessionOver => core.inner.lock().unwrap().sessions.clear(),
            Gone::Pause => core.held.store(true, Ordering::SeqCst),
            Gone::Switch => r.b.ctl.update(|s| s.settings.experimental.vrchat_bridge = false),
            Gone::NoGrant => core.inner.lock().unwrap().grant.answered(&Ok(false), Instant::now()),
            Gone::Word => {
                let member = r.b.ctl.member_key_of(r.b.ctl.identity_epoch()).unwrap();
                let mut book = core.book.lock().unwrap();
                for class in Class::ALL {
                    book.permit(&member, class, false).unwrap();
                }
                book.forget(|_, _| false);
            }
            Gone::Ownership => {
                // Its handles are nobody's, and its folder is another.
                let mut inner = core.inner.lock().unwrap();
                inner.games.clear();
                inner.captures.clear();
                inner.media.clear();
                inner.leases.clear();
                inner.accounts.clear();
                drop(inner);
                core.receipts.lock().unwrap().start_over(1);
                core.receipts.lock().unwrap().gone(&r.dir);
            }
            Gone::Private => r.b.goes_to(PID, "77777~region(eu)"),
            Gone::LoanBack => {
                // Taken back, whoever still says they have it.
                let loan = core.inner.lock().unwrap().loan.as_ref().map(|l| l.id);
                loan.map(|id| r.b.ctl.return_camera(id));
            }
            Gone::Chosen => {
                r.b.ctl.sides.choose(Some(PID));
            }
        }
    }
}

/// Where something is taken away: right before the effect is judged where it is done here and now (its sink is then watched to
/// be reached under that very judgement: [`Watched`]); else as late as there is anything left to judge it by.
#[derive(Clone, Copy, PartialEq, Debug)]
enum At {
    /// As its judgement begins.
    Judged,
    /// Its turn came, it was prepared, the connection is made: the request's first byte is next.
    Wire,
    /// All of a recording's setup is done: the worker's Start is next.
    Worker,
}

/// One effect: what makes it, what shows at the very end of it that it was made, and what it stands on.
struct Case {
    name: &'static str,
    at: &'static [At],
    ready: fn(&Rig),
    ask: fn(&Rig),
    made: fn(&Rig) -> usize,
    /// What it does not stand on.
    not: &'static [Gone],
}

use At::*;
use Gone::*;
/// What has nothing to do with a game's place, its camera or the person's choice of it.
const NO_GAME: &[Gone] = &[Private, LoanBack, Chosen];

fn cases() -> Vec<Case> {
    fn none(_: &Rig) {}
    let here: &[At] = &[Judged];
    vec![
        Case { name: "instance", at: &[Wire], ready: none, ask: |r| drop(r.a.create_private_instance(WORLD, "eu")), made: |r| r.b.vrchat.lock().unwrap().iter().filter(|(method, _)| method == "POST").count(), not: &[Ownership, Private, LoanBack, Chosen] },
        Case {
            // (On a Mac alone, with one profile: the same effect, to the same sink.)
            name: "reserve",
            at: here,
            ready: none,
            ask: |r| {
                let mac = crate::controller::launcher::MacMachine::in_folder(&r.b.dir.join("mac"));
                let _ = r.b.core.effect(r.ticket(), &What::Reserve { own: Some(&r.game) }, None, |permit| r.b.outside.reserve(permit, &mac, None).map_err(|_| Refusal::NotHere));
            },
            made: |r| r.count("reserve"),
            not: &[Word, Private, LoanBack, Chosen],
        },
        Case {
            name: "start",
            at: here,
            ready: |r| drop(r.b.core.inner.lock().unwrap().accounts.insert((r.ticket(), 2), (USR.into(), "Someone".into()))),
            ask: |r| drop(r.a.start_game(None, &Start { to: To::Own { world: WORLD.into(), instance: format!("3~private({USR})~region(eu)") }, ..beside(2) })),
            made: |r| r.b.machine.started.lock().unwrap().len(),
            not: &[Word, Private, LoanBack, Chosen],
        },
        Case {
            name: "resume",
            at: here,
            ready: |r| r.a.release_game(&r.game).unwrap(),
            ask: |r| drop(r.a.resume_game(1)),
            made: |r| r.b.ctl.sides.marks().iter().filter(|m| m.pid == Some(PID)).count() * usize::from(r.count("bind") > 0),
            not: &[Word, Private, LoanBack, Chosen],
        },
        Case { name: "lend", at: here, ready: |r| r.b.followed(), ask: |r| drop(r.a.start_capture(&r.game, Photo3dLength::Quick, PictureMode::World)), made: |r| r.count("lend"), not: &[Word, LoanBack] },
        Case { name: "record", at: &[Judged, Worker], ready: |r| r.b.followed(), ask: |r| drop(r.a.start_capture(&r.game, Photo3dLength::Quick, PictureMode::World)), made: |r| r.b.started_recordings(), not: &[Word] },
        Case {
            name: "go_on",
            at: &[Worker],
            ready: |r| {
                r.b.followed();
                r.recording();
            },
            ask: |r| {
                let generation = r.b.ctl.stop_generation.load(Ordering::Acquire);
                let _ = r.b.ctl.start_segment(SourceSpec::Spout { name: "VRChat".into(), extra: Vec::new() }, false, false, generation, true);
            },
            made: |r| r.b.started_recordings(),
            not: &[Word],
        },
        Case { name: "place", at: here, ready: |r| r.b.followed(), ask: |r| drop(r.a.place_camera(&r.game, [1.0; 6])), made: |r| r.poses(), not: &[Word, LoanBack] },
        Case {
            name: "environment",
            at: here,
            ready: |r| {
                assert_eq!(r.a.set_environment(true).err(), Some(Refusal::AskedPerson(Class::Environment)));
                r.yes();
            },
            ask: |r| drop(r.a.set_environment(true)),
            made: |r| r.count("environment"),
            not: &[Ownership, Private, LoanBack, Chosen],
        },
        Case { name: "publish", at: here, ready: none, ask: |r| drop(r.a.publish(&r.capture, true)), made: |r| r.count("publish"), not: NO_GAME },
        Case {
            name: "publishing",
            at: &[Wire],
            ready: |r| r.orbiters(),
            ask: |r| {
                drop(r.a.publish(&r.capture, true));
                // Sent, dropped, or held back by the person's pause.
                r.until("the queue went over it", || !r.b.core.pacer.busy() || r.b.core.is_held());
                std::thread::sleep(Duration::from_millis(30));
            },
            made: |r| r.writes(),
            not: NO_GAME,
        },
        Case {
            name: "delete",
            at: here,
            ready: |r| {
                r.b.ctl.reconstruction_failures.lock().unwrap().insert(r.dir.clone(), "no".into());
                std::fs::write(r.dir.join(orbiters_core::contracts::manifest::MANIFEST_FILE), b"{}").unwrap();
            },
            ask: |r| drop(r.a.free_capture(&r.capture, true)),
            made: |r| usize::from(!r.dir.exists()),
            not: NO_GAME,
        },
        Case { name: "label", at: here, ready: none, ask: |r| drop(r.a.label(WORLD, "mirror", true, None)), made: |r| r.b.ctl.world_feedback.lock().unwrap().waiting(), not: &[Ownership, Private, LoanBack, Chosen] },
        Case {
            name: "send_label",
            at: &[Wire],
            ready: |r| {
                r.orbiters();
                r.a.label(WORLD, "mirror", true, None).unwrap();
            },
            ask: |r| {
                let api = r.b.outside.orbiters.lock().unwrap().clone().unwrap();
                r.b.ctl.send_first(&(api, "token".into()));
            },
            made: |r| r.writes(),
            not: &[Ownership, Private, LoanBack, Chosen],
        },
        Case { name: "refresh", at: here, ready: none, ask: |r| drop(r.a.labels(WORLD, true)), made: |r| r.count("refresh"), not: &[Word, Ownership, Private, LoanBack, Chosen] },
        Case {
            name: "share",
            at: here,
            ready: |r| {
                r.orbiters();
                r.picture();
            },
            ask: |r| drop(share(r)),
            made: |r| r.b.ctl.view().uploads.len(),
            not: NO_GAME,
        },
        Case {
            name: "sharing",
            at: &[Wire],
            ready: |r| {
                r.orbiters();
                r.picture();
            },
            ask: |r| {
                drop(share(r));
                r.until("sent, or not", || !r.b.ctl.view().uploads.iter().any(|u| u.running()));
            },
            made: |r| r.writes(),
            not: NO_GAME,
        },
        Case { name: "projects", at: here, ready: none, ask: |r| r.a.projects_changed(), made: |r| r.b.ctl.view().projects_changed as usize, not: &[Word, Ownership, Private, LoanBack, Chosen] },
        Case {
            name: "undo",
            at: &[Wire],
            ready: |r| r.orbiters(),
            ask: |r| {
                let undo = r.b.core.undo(r.ticket());
                let over = crate::controller::paced_publish::over;
                let leave = Leave::Asked { send: Arc::new(move || Err(over())), undo: Arc::new(move || undo().map_err(|_| over())), wire: r.b.core.wire() };
                let api = r.b.outside.orbiters.lock().unwrap().clone().unwrap();
                let _ = Through::new(api, "token".into(), leave).take_back(orbiters_core::shares::Kind::Capture, 3, Some(1));
            },
            made: |r| r.writes(),
            // It takes back what it put there: only that it is the same account's.
            not: &[SessionOver, Pause, Switch, NoGrant, Word, Ownership, Private, LoanBack, Chosen],
        },
        // What gives back, or ends, stands on whose it is alone.
        Case { name: "stop_capture", at: here, ready: |r| r.recording(), ask: |r| drop(r.a.stop_capture(&r.capture)), made: |r| r.told(|c| matches!(c, WorkerCommand::Stop)), not: &[Pause, Switch, NoGrant, Word, Private, LoanBack, Chosen] },
        Case {
            // (The program is asked on a Mac alone: the same request, to a sink of its own.)
            name: "close_game",
            at: &[Wire],
            ready: |r| r.b.core.inner.lock().unwrap().games[0].launch = Some(1),
            ask: |r| {
                let (ticket, game) = (r.ticket(), r.game.clone());
                let (handoff, _) = r.b.core.handoff(move |core| core.effect(ticket, &What::CloseGame { game: &game }, None, |permit| Ok(permit.sending())));
                let _ = r.b.outside.quit(handoff, Path::new(""), &[]);
            },
            made: |r| r.count("quit"),
            not: &[Pause, Switch, NoGrant, Word, Private, LoanBack, Chosen],
        },
        Case {
            name: "release_game",
            at: here,
            ready: none,
            ask: |r| {
                if r.a.release_game(&r.game).is_ok() {
                    r.done.lock().unwrap().push("release_game");
                }
            },
            made: |r| r.count("release_game"),
            not: &[Pause, Switch, NoGrant, Word, Private, LoanBack, Chosen],
        },
        Case {
            name: "abandon_start",
            at: here,
            ready: |r| {
                r.mac();
                let lease = r.lease();
                *r.lease.lock().unwrap() = Some(lease);
            },
            ask: |r| {
                let lease = r.lease.lock().unwrap().clone().unwrap();
                drop(r.a.abandon_start(&lease));
            },
            made: |r| r.count("unreserve"),
            not: &[Pause, Switch, NoGrant, Word, Private, LoanBack, Chosen],
        },
    ]
}

fn share(r: &Rig) -> Result<(), Refusal> {
    let media = r.media(&r.b.dir.join("shot.png"), false);
    r.a.share_media(&[media])
}

/// Every effect there is has its line above: one added without it fails.
#[test]
fn every_effect_is_in_the_table() {
    let named: Vec<&str> = cases().iter().map(|c| c.name).collect();
    assert_eq!(named, What::NAMES);
}

/// How often `case` was made with `gone` taken away `at` the last moment, and whether there was such a moment.
fn made(case: &Case, at: At, gone: Option<Gone>) -> (usize, bool) {
    let r = Arc::new(Rig::new(&format!("{}-{gone:?}", case.name)));
    (case.ready)(&r);
    let before = (case.made)(&r);
    let reached = Arc::new(AtomicBool::new(false));
    let take = {
        let (weak, reached) = (Arc::downgrade(&r), reached.clone());
        move || {
            if !reached.swap(true, Ordering::SeqCst) {
                if let (Some(r), Some(gone)) = (weak.upgrade(), gone) {
                    gone.take(&r);
                }
            }
        }
    };
    match at {
        Judged => {
            let name = case.name;
            *r.b.core.between.lock().unwrap() = Some(Arc::new(move |judged: &str| {
                if judged == name {
                    take();
                }
            }));
        }
        Wire => *r.b.core.wire.lock().unwrap() = Some(Arc::new(take)),
        Worker => *r.b.ctl.test_before_worker.lock().unwrap() = Some(Arc::new(take)),
    }
    (case.ask)(&r);
    let made = (case.made)(&r) - before;
    *r.b.core.between.lock().unwrap() = None;
    *r.b.core.wire.lock().unwrap() = None;
    *r.b.ctl.test_before_worker.lock().unwrap() = None;
    r.b.ctl.update(|s| s.capture.state = CaptureState::Idle);
    (made, reached.load(Ordering::SeqCst))
}

/// Every effect, made, as far as it goes before what is outside: then again, with each thing it stands on taken away at the
/// last moment there is. It is not done. What it does not stand on changes nothing.
///
/// verify3-r24 changed three of them and two of its changes went unseen here: the app's own `projects` no longer reached
/// (seen), VRChat's client no longer reached by an instance's request (unseen: a stand-in was in the place of all of
/// `outside::Real`), and a side game's camera pose no longer sent (unseen: nothing here got as far as a game). So what is
/// outside is `outside::Real` now, to the ends it has: VRChat's transport, Orbiters, a game's OSC port, the worker, the files.
#[test]
fn an_effect_does_not_happen_once_anything_it_stands_on_is_gone() {
    // All of it is gone through, whatever is found on the way.
    let mut wrong: Vec<String> = Vec::new();
    for case in cases() {
        for at in case.at {
            for gone in std::iter::once(None).chain(ALL.map(Some)) {
                // Made although it may not be is wrong, whenever. A computer too busy to answer its own loopback in half a second
                // starts nothing to judge, which proves nothing: tried again.
                let expected = usize::from(gone.is_none_or(|g| case.not.contains(&g)));
                let mut seen = (0, false);
                for _ in 0..3 {
                    seen = made(&case, *at, gone);
                    if seen.0 > expected || seen == (expected, true) {
                        break;
                    }
                }
                if seen != (expected, true) {
                    wrong.push(format!("{} ({at:?}), {gone:?} gone in between: made {} times, not {expected} (judged: {})", case.name, seen.0, seen.1));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Whoever takes something away waits for the effect under way, and finds nothing added afterwards: the person's Pause, the
/// session's end, another member's sign-in.
#[test]
fn what_is_taken_away_waits_for_the_effect_under_way() {
    for (how, take) in [
        ("pause", (|b: &Bench, _: u64| assert!(b.core.command(Command::Pause).is_some())) as fn(&Bench, u64)),
        ("the session's end", |b, session| b.core.close(session)),
        ("another member", |b, _| {
            b.ctl.sign_in_for_test("b");
            b.core.tick();
        }),
    ] {
        let r = Rig::new("barrier");
        let (under_way, order) = (std::sync::Barrier::new(2), Mutex::new(Vec::new()));
        std::thread::scope(|s| {
            s.spawn(|| {
                let done = r.b.core.effect(r.ticket(), &What::Projects, None, |_permit: &Permit| {
                    under_way.wait();
                    std::thread::sleep(Duration::from_millis(150));
                    order.lock().unwrap().push("effect");
                    Ok(())
                });
                assert_eq!(done, Ok(()));
            });
            under_way.wait();
            take(&r.b, r.a.id());
            order.lock().unwrap().push("taken");
        });
        assert_eq!(*order.lock().unwrap(), ["effect", "taken"], "{how}");
    }
}

/// The source: a permit is made in one place, everything outside takes one, and the host does nothing outside but there.
#[test]
fn nothing_is_done_outside_without_a_permit() {
    let permit = include_str!("permit.rs");
    assert_eq!(permit.matches("= Permit {").count(), 1, "one place makes a permit");
    for other in [include_str!("mod.rs"), include_str!("session.rs"), include_str!("outside.rs"), include_str!("games.rs")] {
        assert!(!other.contains("Permit {") && !other.contains("TakingBack("));
    }
    assert_eq!(include_str!("../through.rs").matches("Sending(())").count(), 2, "a permit's, and the person's own");
    // What is sent is judged by the host, as it goes, and by nobody else in its place.
    for other in [include_str!("mod.rs"), include_str!("session.rs"), include_str!("outside.rs"), include_str!("games.rs")] {
        assert!(!other.contains("Handoff::new("));
    }
    assert_eq!(permit.matches("Handoff::new(").count(), 1);
    let outside = include_str!("outside.rs");
    let start = outside.find("pub(super) trait Outside").unwrap();
    let body = &outside[start..start + outside[start..].find("/// How long the program may take").unwrap()];
    let mut effects = 0;
    for line in body.lines().map(str::trim).filter(|l| l.starts_with("fn ")) {
        effects += 1;
        assert!(["_: &Permit", "permit: &Permit", "handoff: Handoff", "back: &TakingBack"].iter().any(|leave| line.contains(leave)), "{line}");
    }
    assert!(effects > 15);
    // What does something, called by name, nowhere else in the host.
    let sources = [("mod.rs", include_str!("mod.rs")), ("session.rs", include_str!("session.rs")), ("permit.rs", permit), ("games.rs", include_str!("games.rs")), ("consent.rs", include_str!("consent.rs")), ("receipts.rs", include_str!("receipts.rs"))];
    let does = [
        ".create_private_instance(world", "run_for(", ".reserve(mac.library", ".start_beside(", ".start(args", ".start(&args", "start_launch_reserved", ".lend_camera(", ".return_camera(l", "ctl.place_camera(", "s.development =",
        ".pacer.add(", "pacer.add(", "delete_session(", "drop_recording(", ".label_from(", "world_feedback_ask(", ".upload_preview_as(", ".upload_pictures_as(", "projects_changed =", ".stop_capture(super", "play().unreserve", "keep_labels_from(",
        "share_as(", "replace_capture_files", "add_preview(", "add_pictures(",
    ];
    for (name, source) in sources {
        let code = source.split("#[cfg(test)]\nmod tests {").next().unwrap().split("#[cfg(test)]\r\nmod tests {").next().unwrap();
        for (i, line) in code.lines().enumerate() {
            let calls = does.iter().find(|d| line.contains(**d) && !line.trim_start().starts_with("//"));
            assert!(calls.is_none(), "{name}:{}: {} is outside.rs's to do", i + 1, line.trim());
        }
    }
}

// ---- verify2-r24's Blockers, as they were found ----

/// B1: a personal capture or picture of a world is not the add-on's to put in front of everyone: its own recordings are, of a
/// world a Unity project makes; the person's VRChat pictures only as they say yes to those very ones, each time.
#[test]
fn b1_only_its_own_captures_and_pictures_the_person_named_are_shared() {
    let r = Rig::new("b1");
    let persons = r.b.dir.join("captures").join("2026-01-01_00-00-00_Persons");
    std::fs::create_dir_all(&persons).unwrap();
    let pictures: Vec<PathBuf> = (0..6).map(|i| r.b.dir.join(format!("VRChat_{i}.png"))).collect();
    pictures.iter().for_each(|p| std::fs::write(p, p.display().to_string()).unwrap());
    r.b.shelf.world(&[persons.clone(), r.dir.clone()], &pictures);
    let media = r.a.world_media(WORLD).unwrap();
    assert_eq!(media.captures.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["2026-11-23_10-00-00_Mine"], "the person's own is not even listed");
    // A handle to it all the same (a world's list of before) is refused as it is used.
    let forged = r.media(&persons, true);
    assert_eq!(r.a.share_media(&[forged]).err(), Some(Refusal::NotYours));
    // Its own, with the person's standing word.
    r.a.share_media(std::slice::from_ref(&media.captures[0].handle)).unwrap();
    assert_eq!(r.b.outside.shared.lock().unwrap().iter().map(|(_, p, c)| (p.clone(), *c)).collect::<Vec<_>>(), [(vec![r.dir.clone()], true)]);
    // The person's pictures: asked each time, with their names, whatever is allowed once and for all.
    let all: Vec<MediaHandle> = media.newest.iter().map(|p| p.handle.clone()).collect();
    assert_eq!(r.a.share_media(&all).err(), Some(Refusal::AskedPerson(Class::Pictures)));
    let asked = r.b.ctl.view().addon_consent.requests[0].clone();
    assert!(asked.about.contains("A World") && asked.about.contains('6'), "{asked:?}");
    let names: Vec<&str> = asked.items.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(names, (0..6).map(|i| format!("VRChat_{i}.png")).collect::<Vec<_>>(), "every one");
    r.yes();
    // Another selection is another question; the one they said yes to goes, once.
    assert_eq!(r.a.share_media(&all[..2]).err(), Some(Refusal::AskedPerson(Class::Pictures)));
    r.a.share_media(&all).unwrap();
    assert_eq!(r.a.share_media(&all).err(), Some(Refusal::Publishing), "that answer is being used");
    // A world no Unity project here makes has nothing to share.
    r.b.shelf.projects.lock().unwrap().clear();
    assert_eq!(r.a.world_media(WORLD).unwrap().captures, vec![]);
    assert_eq!(r.a.share_media(&all[..1]).err(), Some(Refusal::NotYours));
}

/// B2: the host's own table has the recording before the worker is told anything, or there is none; the folder it gets is
/// bound and marked as it begins, or it is stopped; each split too, in the world its game is in then.
#[test]
fn b2_a_recording_without_its_record_is_not_made_and_does_not_go_on() {
    let r = Rig::new("b2");
    r.b.followed();
    // The record cannot be written any more: no picture.
    let file = r.b.dir.join("config").join("addon-records.json");
    let kept = std::fs::read(&file).unwrap();
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir_all(&file).unwrap();
    assert_eq!(r.a.start_capture(&r.game, Photo3dLength::Quick, PictureMode::World).err(), Some(Refusal::RecordsUnkept));
    assert_eq!((r.b.started_recordings(), r.b.ctl.sides.lent().is_some()), (0, false), "the worker was told nothing, and the camera went back");
    std::fs::remove_dir(&file).unwrap();
    std::fs::write(&file, &kept).unwrap();
    // Accepted: in the table at once, before the Start.
    let picture = r.a.start_capture(&r.game, Photo3dLength::Quick, PictureMode::World).unwrap();
    let serial = r.b.ctl.recording_number();
    assert_eq!(r.b.started_recordings(), 1);
    assert!(r.b.core.inner.lock().unwrap().captures.iter().any(|c| c.handle == picture && c.serial == serial && c.dirs.is_empty()));
    // The record goes bad as the worker begins: stopped, and nobody's but the person's.
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir_all(&file).unwrap();
    let lost = r.b.worker_started(serial, "2026-11-23_10-10-00_Lost");
    assert!(matches!(r.b.ctl.view().capture.state, CaptureState::Stopping), "{:?}", r.b.ctl.view().capture.state);
    assert!(!r.a.captures().iter().any(|c| c.dir == lost));
    r.b.idle();
}

/// B2: each split of a recording is judged: it goes on in the world its game is in then, and not out of a private instance.
#[test]
fn b2_every_split_is_bound_and_judged() {
    let r = Rig::new("b2s");
    r.recording();
    let second = r.b.worker_started(5, "2026-11-23_10-01-00_Second");
    assert!(r.b.ctl.is_capturing() && r.a.captures().iter().any(|c| c.dir == second));
    let member = r.b.ctl.member_key_of(r.b.ctl.identity_epoch()).unwrap();
    let of: Vec<_> = r.b.core.receipts.lock().unwrap().of(&member);
    assert!(of.iter().all(|p| p.recording == "r5" && p.world.as_ref().is_some_and(|(w, _)| w == WORLD)), "{of:?}");
    // Its game goes somewhere public: nothing is recorded there.
    r.b.goes_to(PID, "77777~region(eu)");
    assert!(!r.b.ctl.recording_may_go_on(5) && r.b.ctl.recording_may_go_on(6), "another's is the person's");
    r.b.worker_started(5, "2026-11-23_10-02-00_Third");
    assert!(matches!(r.b.ctl.view().capture.state, CaptureState::Stopping));
    r.b.idle();
    // As it is recorded, too, within a second.
    r.b.ctl.update(|s| s.capture.state = CaptureState::Recording);
    r.b.core.tick();
    assert!(!matches!(r.b.ctl.view().capture.state, CaptureState::Recording));
    r.b.idle();
}

/// B2: a folder put at a recorded one's path since is not it, whatever its dates.
#[test]
fn b2_a_replaced_folder_is_nobody_s() {
    let r = Rig::new("b2f");
    assert_eq!(r.a.published(&r.capture), Ok(PublishSeen::None));
    let aside = r.b.dir.join("aside");
    std::fs::rename(&r.dir, &aside).unwrap();
    std::fs::create_dir_all(&r.dir).unwrap();
    for e in std::fs::read_dir(&aside).unwrap().flatten() {
        std::fs::copy(e.path(), r.dir.join(e.file_name())).unwrap();
    }
    for refused in [r.a.publish(&r.capture, true).err(), r.a.free_capture(&r.capture, true).err(), r.a.capture_size(&r.capture).err(), r.a.published(&r.capture).err()] {
        assert_eq!(refused, Some(Refusal::NotACapture));
    }
    assert_eq!((r.a.captures(), r.a.capture(&r.capture).unwrap().dir), (vec![], None));
}

/// B5: a deletion here reaches no account: what its card needs is looked at here, and kept.
#[test]
fn b5_a_deletion_changes_nothing_anywhere_else() {
    let r = Rig::new("b5");
    r.b.ctl.reconstruction_failures.lock().unwrap().insert(r.dir.clone(), "no".into());
    r.b.shelf.card_needs.store(true, Ordering::Relaxed);
    assert_eq!(r.a.free_capture(&r.capture, true).err(), Some(Refusal::KeptFiles), "its card has no picture of its own");
    assert!(r.dir.is_dir());
    for source in [include_str!("session.rs"), include_str!("outside.rs"), include_str!("permit.rs")] {
        assert!(!source.contains("keep_pictures_on_orbiters"), "what updates captures of two accounts");
    }
    r.b.shelf.card_needs.store(false, Ordering::Relaxed);
    std::fs::write(r.dir.join(orbiters_core::contracts::manifest::MANIFEST_FILE), b"{}").unwrap();
    r.a.free_capture(&r.capture, true).unwrap();
    assert_eq!(*r.b.outside.calls.lock().unwrap().iter().filter(|c| !["spawn", "lend", "return_camera", "stop_recording"].contains(c)).collect::<Vec<_>>(), [&"delete"]);
}

/// B6: what is resumed is the very process that start became: not a later VRChat on that profile, nor one with another's log,
/// another member's, or an earlier identity's.
#[test]
fn b6_a_later_game_on_a_profile_is_not_resumed() {
    let r = Rig::new("b6");
    let args = r.b.machine.started.lock().unwrap().last().unwrap().clone();
    drop(std::mem::replace(&mut *r.b.core.inner.lock().unwrap(), Inner::new()).games);
    r.b.core.inner.lock().unwrap().epoch = r.b.ctl.identity_epoch();
    r.b.core.grant(true);
    for mark in r.b.ctl.sides.marks() {
        r.b.ctl.sides.remove(&mark.session);
    }
    let log = r.b.dir.join("logs").join(format!("output_log_{PID}.txt"));
    let text = std::fs::read(&log).unwrap();
    let a = r.b.core.open();
    // Another VRChat runs there since, with the same options; its log, with the first's name or its own.
    r.b.eyes.running.lock().unwrap().clear();
    r.b.eyes.running.lock().unwrap().push((77, now()));
    r.b.log("77", &args, &[]);
    assert_eq!(a.resume_game(1).err(), Some(Refusal::GameGone));
    // The same number, another process.
    *r.b.eyes.running.lock().unwrap() = vec![(PID, now() + 100)];
    assert_eq!(a.resume_game(1).err(), Some(Refusal::GameGone));
    // Its own process, its log replaced (with the same words).
    let born = { r.b.core.receipts.lock().unwrap().started(&r.b.ctl.member_key_of(r.b.ctl.identity_epoch()).unwrap(), r.b.ctl.identity_epoch(), 1).unwrap().born };
    *r.b.eyes.running.lock().unwrap() = vec![(PID, born)];
    let aside = r.b.dir.join("aside.txt");
    std::fs::rename(&log, &aside).unwrap();
    std::fs::write(&log, &text).unwrap();
    assert_eq!(a.resume_game(1).err(), Some(Refusal::GameGone));
    std::fs::remove_file(&log).unwrap();
    std::fs::rename(&aside, &log).unwrap();
    // Itself.
    let again = a.resume_game(1).unwrap();
    assert_eq!(a.game(&again).unwrap().pid, Some(PID));
    // Left again, and that process ends: what was recorded of it is over, whoever runs there next.
    r.b.eyes.running.lock().unwrap().clear();
    r.b.core.inner.lock().unwrap().games[0].look_again();
    assert_eq!(a.game(&again).unwrap().pid, None);
    assert!(r.b.core.receipts.lock().unwrap().started(&r.b.ctl.member_key_of(r.b.ctl.identity_epoch()).unwrap(), r.b.ctl.identity_epoch(), 1).is_none());
}

/// B6: an account is a start's destination only as this session saw it sign in there, under this identity.
#[test]
fn b6_a_destination_is_of_an_account_this_session_saw_sign_in() {
    let r = Rig::new("b6a");
    let own = || Start { to: To::Own { world: WORLD.into(), instance: format!("3~private({USR})~region(eu)") }, ..beside(1) };
    let ends = || {
        r.b.eyes.running.lock().unwrap().clear();
        for g in &mut r.b.core.inner.lock().unwrap().games {
            g.look_again();
        }
        r.b.core.tick();
        r.b.ctl.sides.set_roster(Vec::new());
    };
    ends();
    // Another session saw nobody sign in.
    let other = r.b.core.open();
    assert_eq!(other.start_game(None, &own()).err(), Some(Refusal::NotYours));
    r.a.start_game(None, &own()).unwrap();
    // Signed out in the next start: no longer.
    let args = r.b.machine.started.lock().unwrap().last().unwrap().clone();
    r.b.eyes.running.lock().unwrap().push((42, now()));
    r.b.log("42", &args, &["No cached credentials found".into()]);
    std::fs::remove_file(r.b.dir.join("logs").join(format!("output_log_{PID}.txt"))).unwrap();
    for g in &mut r.b.core.inner.lock().unwrap().games {
        g.look_again();
    }
    r.b.core.tick();
    assert!(r.b.core.inner.lock().unwrap().accounts.is_empty(), "seen signed out");
    ends();
    assert_eq!(r.a.start_game(None, &own()).err(), Some(Refusal::NotYours));
}

/// B7: a start that waited its turn is judged as it is made; a seat this computer does not start is refused before anything.
#[test]
fn b7_a_start_that_waited_is_not_made_after_a_pause_nor_on_a_seat_not_here() {
    let b = bench("b7");
    let a = b.core.open();
    std::thread::scope(|s| {
        let turn = b.core.starting.lock().unwrap();
        let waiting = s.spawn(|| a.start_game(None, &beside(1)));
        std::thread::sleep(Duration::from_millis(200));
        b.core.command(Command::Pause);
        drop(turn);
        assert_eq!(waiting.join().unwrap().err(), Some(Refusal::Paused));
    });
    assert!(b.machine.started.lock().unwrap().is_empty() && b.ctl.sides.marks().is_empty());
    b.core.command(Command::Resume);
    assert_eq!(a.start_game(None, &Start { seat: Seat::Shared { profile: None }, ..beside(1) }).err(), Some(Refusal::NotHere));
    // On a Mac: its shared start and no other, whatever is asked.
    for seat in [Seat::Main { profile: 0, vr: false }, Seat::Beside { profile: 1, vr: false }, Seat::Beside { profile: 1, vr: true }] {
        assert_eq!(seat_here(true, seat), Err(Refusal::NotHere), "{seat:?}");
        assert_eq!(seat_here(false, seat), Ok(()));
    }
    assert_eq!((seat_here(true, Seat::Shared { profile: None }), seat_here(false, Seat::Shared { profile: None })), (Ok(()), Err(Refusal::NotHere)));
    // What was reserved is good until its end, looked at or not.
    let handle = LeaseHandle::issue();
    let epoch = b.ctl.identity_epoch();
    b.core.inner.lock().unwrap().leases.push(Lease { handle: handle.clone(), session: a.id(), epoch, token: 3, ends: Instant::now() });
    assert_eq!(a.start_game(Some(handle), &beside(1)).err(), Some(Refusal::NotYours), "lapsed, and not swept yet");
    assert!(b.machine.started.lock().unwrap().is_empty());
}

/// B8: a game that travelled out of its private instance is neither lent the camera nor recorded in; nor one in another's.
#[test]
fn b8_nothing_is_recorded_outside_a_private_instance_of_its_own() {
    for (instance, private) in [
        (format!("1~private({USR})~region(eu)~nonce(x)"), true),
        ("77777~region(eu)".to_string(), false),
        (format!("1~private({USR})~canRequestInvite~region(eu)"), false),
        (format!("1~hidden({USR})~region(eu)"), false),
        ("1~private(usr_22222222-2222-4333-8444-555555555555)~region(eu)".to_string(), false),
    ] {
        let r = Rig::new("b8");
        r.b.followed();
        r.b.goes_to(PID, &instance);
        let lent = r.b.outside.times("lend");
        let taken = r.a.start_capture(&r.game, Photo3dLength::Quick, PictureMode::World);
        assert_eq!((taken.is_ok(), r.b.outside.times("lend") - lent), (private, usize::from(private)), "{instance}: {taken:?}");
        if !private {
            assert_eq!(taken.err(), Some(Refusal::NotPrivate));
            assert!(!r.a.state().busy);
        }
        r.b.ctl.update(|s| s.capture.state = CaptureState::Idle);
    }
    // One the app made, as a log writes it.
    let made = format!("7~private({USR})~region(eu)~nonce(x)");
    assert!(is_that_instance(&format!("7~private({USR})~region(eu)"), &made));
    assert!(!is_that_instance(&format!("8~private({USR})~region(eu)"), &made) && !is_that_instance(&format!("7~private({USR})~canRequestInvite~region(eu)"), &made) && !is_that_instance("7~region(eu)", &made));
    assert!(!is_that_instance("7", "7"), "an instance that is nobody's private one was not made");
}

// ---- verify2-r24's Majors ----

/// M1: turned off, its own game is only known to run; nothing of where it is, who is in it, or where it takes input. Nor of one
/// that is gone.
#[test]
fn m1_a_game_is_seen_only_while_it_may_be_and_while_it_is_there() {
    let r = Rig::new("m1");
    let seen = r.a.game(&r.game).unwrap();
    assert!(seen.osc.is_some() && seen.account.is_some() && seen.place.in_world);
    r.b.ctl.update(|s| s.settings.experimental.vrchat_bridge = false);
    let off = r.a.game(&r.game).unwrap();
    assert_eq!(off, GameSeen { profile: 1, pid: Some(PID), born: off.born, ..Default::default() });
    r.b.ctl.update(|s| s.settings.experimental.vrchat_bridge = true);
    r.b.eyes.running.lock().unwrap().clear();
    r.b.core.inner.lock().unwrap().games[0].look_again();
    let gone = r.a.game(&r.game).unwrap();
    assert_eq!((gone.pid, gone.osc, gone.account, gone.place.in_world), (None, None, None, false));
    assert!(r.a.authority().allowed);
    r.a.end();
    assert_eq!(r.a.authority(), Authority::default(), "over");
}

/// M2: what is paused refuses what only looked like reading, and ends the picture under way and the camera lent for it.
#[test]
fn m2_a_pause_ends_what_is_under_way() {
    let r = Rig::new("m2");
    r.recording();
    r.lease();
    r.b.core.command(Command::Pause);
    assert!(!matches!(r.b.ctl.view().capture.state, CaptureState::Recording) && r.b.ctl.sides.lent().is_none() && r.b.core.inner.lock().unwrap().leases.is_empty());
    assert_eq!(r.a.labels(WORLD, true).err(), Some(Refusal::Paused));
    assert!(r.a.labels(WORLD, false).is_ok());
    let before = r.b.ctl.view().projects_changed;
    r.a.projects_changed();
    assert_eq!(r.b.ctl.view().projects_changed, before);
    r.b.idle();
}

/// M3: those that run count, whoever still has a handle of theirs; a loan is over as its time is; the person's own start has
/// what was reserved.
#[test]
fn m3_deadlines_and_room_hold_whatever_is_let_go() {
    let r = Rig::new("m3");
    r.b.eyes.running.lock().unwrap().push((42, 7));
    r.b.core.inner.lock().unwrap().spawned.push((42, 7));
    r.a.release_game(&r.game).unwrap();
    r.b.ctl.sides.set_roster(Vec::new());
    assert_eq!(r.a.start_game(None, &beside(3)).err(), Some(Refusal::Full(2)), "two run, whoever holds them");
    r.b.eyes.running.lock().unwrap().retain(|(p, _)| *p != 42);
    assert!(r.a.start_game(None, &beside(3)).is_ok());
    // A loan, at its end and not looked at since.
    let mark = SideMark { session: "x".into(), profile: 7, osc_in: 9070, osc_out: 9071, pid: Some(7), log: None, query: None };
    r.b.ctl.sides.put(mark.clone());
    let id = r.b.ctl.lend_camera(&mark, Default::default(), None, Duration::ZERO).unwrap();
    assert!(!r.b.ctl.loan_is(id));
    r.b.ctl.end_lapsed_loan();
    r.lease();
    r.b.ctl.addon_yields_start();
    assert!(r.b.core.inner.lock().unwrap().leases.is_empty());
}

/// M4: what the person is told names the picture, when, and what becomes of it; a name somebody chose does not push it out.
#[test]
fn m4_a_question_says_exactly_what_and_what_comes_of_it() {
    let r = Rig::new("m4");
    for class in Class::ALL {
        r.b.core.command(Command::Permission { class, on: false });
    }
    assert_eq!(r.a.publish(&r.capture, true).err(), Some(Refusal::AskedPerson(Class::Publish)));
    let asked = r.b.ctl.view().addon_consent.requests[0].about.clone();
    let when = crate::pages::local_time_unix(orbiters_core::visited::now());
    assert!(asked.contains("A World") && asked.contains(when.split(", ").next().unwrap()) && asked.contains("for everyone") && asked.contains("Orbiters"), "{asked}");
    r.b.ctl.reconstruction_failures.lock().unwrap().insert(r.dir.clone(), "no".into());
    assert_eq!(r.a.free_capture(&r.capture, true).err(), Some(Refusal::AskedPerson(Class::Delete)));
    assert_eq!(r.a.set_environment(true).err(), Some(Refusal::AskedPerson(Class::Environment)));
    // No more than may wait: told so, and not that they were asked.
    std::fs::write(r.b.dir.join("x.png"), b"x").unwrap();
    r.b.shelf.world(&[], &[r.b.dir.join("x.png")]);
    let picture = r.media(&r.b.dir.join("x.png"), false);
    assert_eq!(r.a.share_media(&[picture]).err(), Some(Refusal::QuestionsFull));
    // Stop, and back on: nothing that was answered before stands.
    r.yes();
    r.b.core.command(Command::Stop);
    r.b.ctl.update(|s| s.settings.experimental.vrchat_bridge = true);
    r.b.core.grant(true);
    assert!(r.b.ctl.view().addon_consent.requests.is_empty());
    assert_eq!(r.a.publish(&r.capture, true).err(), Some(Refusal::AskedPerson(Class::Publish)), "asked anew");
    // Answered too late: told, then asked anew.
    r.yes();
    r.b.core.book.lock().unwrap().long_ago();
    assert_eq!(r.a.publish(&r.capture, true).err(), Some(Refusal::AnswerLapsed(Class::Publish)));
    assert_eq!(r.a.publish(&r.capture, true).err(), Some(Refusal::AskedPerson(Class::Publish)));
    // What came of it is written down.
    r.yes();
    r.a.publish(&r.capture, true).unwrap();
    r.until("published", || r.b.ctl.view().addon_consent.uses.first().is_some_and(|u| u.outcome == Outcome::Done));
    assert_eq!(*r.b.published.lock().unwrap(), std::slice::from_ref(&r.dir));
}

/// M8: two requests at once make one instance; one that came to nothing gives its turn back.
#[test]
fn m8_two_requests_at_once_make_one_instance() {
    let r = Rig::new("m8");
    r.b.core.command(Command::Permission { class: Class::Instances, on: false });
    for _ in 0..2 {
        assert_eq!(r.a.create_private_instance(WORLD, "eu").err(), Some(Refusal::NeedsPermission(Class::Instances)), "refused, its turn is not taken");
    }
    r.b.core.allow(Class::Instances);
    let made: Vec<_> = std::thread::scope(|s| [0; 8].map(|_| s.spawn(|| r.a.create_private_instance(WORLD, "eu"))).map(|t| t.join().unwrap()).to_vec());
    assert_eq!(r.b.outside.times("make_instance"), 1);
    assert_eq!(made.iter().filter(|m| matches!(m, Err(Refusal::TooSoon(_)))).count(), 7, "{made:?}");
}

/// M6: a Mac's shared start: the host itself reads the log of that launch (its own link in its arguments), as the very file it
/// was, and only an arrival where the start was to go counts; a log that is another, cut or lost, a game that ended or whose
/// picture is gone, says nothing.
#[test]
fn m6_a_shared_starts_arrival_is_the_host_s_own_to_see() {
    let b = bench("m6");
    let mut game = Game::new(1, 1, Seat::Shared { profile: None });
    let link = crate::controller::travel::link(WORLD, &format!("7~private({USR})~region(eu)"));
    game.link = Some(link.clone());
    game.launch = Some(1);
    let dir = b.dir.join("logs");
    // What is seen of it: its window, and more frames each time.
    let seen = |frames| Some(Sight { window: true, shown: Some((frames, true)) });
    let frames = std::cell::Cell::new(0);
    let look = |game: &mut Game| {
        frames.set(frames.get() + 10);
        game.look_shared(&dir, seen(frames.get()));
    };
    let log = b.log("engine", &["--no-vr".into(), link.clone()], &[]);
    b.log("other", &["--no-vr".into()], &[format!("[Behaviour] Joining {WORLD}:9~region(eu)")]);
    look(&mut game);
    assert_eq!(game.arrived_as_started(), None, "up, and nowhere yet");
    let append = |lines: &[String]| {
        let mut f = std::fs::OpenOptions::new().append(true).open(&log).unwrap();
        for l in lines {
            std::io::Write::write_all(&mut f, format!("2026.11.23 10:00:00 Debug      -  {l}\n").as_bytes()).unwrap();
        }
    };
    let arrives = |instance: &str| vec![format!("[Behaviour] Joining {WORLD}:{instance}"), "[Behaviour] Joining or Creating Room: A World".into(), "[Behaviour] Initialized PlayerAPI \"Someone\" is local".into()];
    append(&arrives(&format!("7~private({USR})~region(eu)"))[..2]);
    look(&mut game);
    assert_eq!(game.arrived_as_started(), None, "between worlds");
    append(&arrives(&format!("7~private({USR})~region(eu)"))[2..]);
    look(&mut game);
    assert_eq!(game.arrived_as_started().as_deref(), Some(WORLD));
    append(&arrives("9~region(eu)"));
    look(&mut game);
    assert_eq!(game.arrived_as_started(), None, "elsewhere");
    append(&arrives(&format!("7~private({USR})~region(eu)")));
    look(&mut game);
    assert!(game.arrived_as_started().is_some());
    // Cut, or another file at its path: what it said counts no more.
    let text = std::fs::read(&log).unwrap();
    std::fs::write(&log, &text[..200]).unwrap();
    look(&mut game);
    assert_eq!(game.arrived_as_started(), None);
    // Ended, or its picture gone.
    let mut ended = Game::new(1, 1, Seat::Shared { profile: None });
    ended.link = Some(link);
    ended.launch = Some(2);
    std::fs::write(&log, &text).unwrap();
    ended.look_shared(&dir, seen(1));
    ended.look_shared(&dir, seen(2));
    ended.look_shared(&dir, None);
    assert_eq!(ended.arrived_as_started(), None);
}

// ---- verify3-r24's own assertions, ported; each failed on a5881369 (request24/step1-fix3/before.txt) ----

/// B1: paused after the request was let and before VRChat is asked: VRChat is asked nothing.
#[test]
fn verify3_b1_claim_instance_pause_at_handoff() {
    let r = Rig::new("v3b1");
    let core = r.b.core.clone();
    *r.b.outside.at_send.lock().unwrap() = Some(Arc::new(move || assert!(core.command(Command::Pause).is_some())));
    assert_eq!(r.a.create_private_instance(WORLD, "eu").err(), Some(Refusal::Paused));
    assert!(r.b.core.is_held());
    assert!(r.b.vrchat.lock().unwrap().is_empty(), "made after Pause returned");
}

/// B1: another VRChat account signed in in the app since it was asked for makes nothing.
#[test]
fn verify3_b1_an_instance_is_made_by_the_account_it_was_asked_for() {
    let r = Rig::new("v3b1a");
    let ctl = r.b.ctl.clone();
    *r.b.outside.at_send.lock().unwrap() = Some(Arc::new(move || ctl.test_vrchat_user("usr_other")));
    assert!(r.a.create_private_instance(WORLD, "eu").is_err());
    assert!(r.b.vrchat.lock().unwrap().is_empty());
}

/// B2: a folder that was refused is no picture of the add-on's, whenever its worker begins.
#[test]
fn verify3_b2_a_folder_refused_continuation_never_becomes_shareable() {
    let r = Rig::new("v3b2");
    r.recording();
    r.b.goes_to(PID, "77777~region(eu)");
    assert!(!r.b.core.may_go_on(5));
    let refused = r.b.worker_started(5, "2026-11-23_10-02-00_Refused");
    assert!(!r.a.captures().iter().any(|c| c.dir == refused), "a segment refused is a capture of the add-on's");
    r.b.idle();
}

/// B2: the worker's answer is of the start it was sent: one to another start (the person's, begun since) is not the add-on's
/// recording's, whatever its number.
#[test]
fn b2_a_worker_s_answer_is_of_its_own_start() {
    let r = Rig::new("v3b2s");
    r.recording();
    let dir = r.b.dir.join("captures").join("2026-11-23_10-03-00_Others");
    std::fs::create_dir_all(&dir).unwrap();
    r.b.ctl.recording_worker_number.store(5, Ordering::Release);
    r.b.ctl.on_worker_event(crate::controller::WorkerEvent::Started { session_dir: dir.clone(), source: "x".into(), segment: 6 });
    assert!(!r.a.captures().iter().any(|c| c.dir == dir));
    r.b.idle();
}

/// B3: what is kept of where the camera is was sent: to its own game, on the app's route only while the app follows it; what
/// was not sent is not said to be.
#[test]
fn verify3_b3_a_pose_is_cached_only_once_it_was_sent() {
    let r = Rig::new("v3b3");
    // Not followed: to that game, and nothing is kept of it for the person's.
    r.a.place_camera(&r.game, [1.0; 6]).unwrap();
    assert_eq!((r.poses(), r.b.ctl.camera_pose()), (1, None));
    // Lent, with no OSC of the app's to send it on: refused, nothing kept.
    r.b.lend_for(&r.game, None);
    assert_eq!(r.a.place_camera(&r.game, [2.0; 6]).err(), Some(Refusal::NotFollowed));
    assert_eq!((r.poses(), r.b.ctl.camera_pose()), (0, None));
    // Lent, and sent: kept.
    r.b.followed();
    r.a.place_camera(&r.game, [3.0; 6]).unwrap();
    assert_eq!(r.poses(), 1);
    assert!(r.b.ctl.camera_pose().is_some());
    // While it records, the flight has it.
    r.b.give_back();
    r.recording();
    assert_eq!(r.a.place_camera(&r.game, [4.0; 6]).err(), Some(Refusal::NotFollowed));
    assert_eq!(r.poses(), 0);
    r.b.idle();
}

/// B3: what a recording changed of a camera goes back to that camera: not to the person's, once they took it back.
#[test]
fn b3_nothing_is_restored_on_a_camera_that_is_the_person_s_again() {
    let r = Rig::new("v3b3r");
    r.b.followed();
    r.recording();
    *r.b.ctl.recording_camera.lock().unwrap() = Some(r.b.ctl.camera_owner());
    let done = std::cell::Cell::new(0);
    assert!(r.b.ctl.on_recording_camera(|| done.set(done.get() + 1)));
    r.b.ctl.person_takes_camera();
    assert!(!r.b.ctl.on_recording_camera(|| done.set(done.get() + 1)));
    r.b.ctl.restore_osc(|_| {
        done.set(done.get() + 1);
        Ok(())
    });
    assert_eq!(done.get(), 1, "what is the person's is left alone");
    r.b.idle();
}

/// B4: Settings says paused when the host refuses, and only then; the key and Settings are one Pause.
#[test]
fn verify3_b4_paused_is_said_only_when_the_host_refuses() {
    use crate::addon::shown::{Paused, Status};
    let r = Rig::new("v3b4");
    r.b.ctl.show_addon(Status { paused: Some(Paused::Held), listening: true, ..Default::default() });
    assert!(!r.b.core.is_held() && r.b.ctl.view().bridge.paused.is_none(), "said to be paused, and its effects go on");
    // The key: the app's own Pause.
    assert!(r.a.pause_pressed().paused);
    assert!(r.b.core.is_held());
    r.b.ctl.show_addon(Status { paused: Some(Paused::Held), listening: true, ..Default::default() });
    assert_eq!(r.b.ctl.view().bridge.paused, Some(Paused::Held));
    assert_eq!(r.a.projects_changed(), ());
    assert_eq!(r.a.place_camera(&r.game, [1.0; 6]).err(), Some(Refusal::Paused));
    assert!(!r.a.pause_pressed().paused);
    assert_eq!(r.a.place_camera(&r.game, [1.0; 6]), Ok(()));
    // A session that is over presses nothing.
    let other = r.b.core.open();
    other.end();
    assert!(!other.pause_pressed().paused && !r.b.core.is_held());
}

/// B5: the person can tell every file they are asked about from any other.
#[test]
fn verify3_b5_person_can_identify_every_file_in_the_request() {
    let r = Rig::new("v3b5");
    let pictures: Vec<PathBuf> = (0..6).map(|i| r.b.dir.join(format!("shot_{i}.png"))).collect();
    pictures.iter().for_each(|p| std::fs::write(p, p.display().to_string()).unwrap());
    r.b.shelf.world(&[], &pictures);
    let all: Vec<MediaHandle> = r.a.world_media(WORLD).unwrap().newest.iter().map(|p| p.handle.clone()).collect();
    assert_eq!(r.a.share_media(&all).err(), Some(Refusal::AskedPerson(Class::Pictures)));
    let asked = r.b.ctl.view().addon_consent.requests[0].clone();
    for p in &pictures {
        let item = asked.items.iter().find(|i| p.file_name().unwrap().to_str() == Some(i.name.as_str()));
        assert!(item.is_some_and(|i| !i.folder.is_empty() && i.bytes > 0 && i.at > 0), "{}: {asked:?}", p.display());
    }
}

/// B5: more than the person can be shown is not asked about.
#[test]
fn b5_no_more_is_asked_about_than_is_shown() {
    let r = Rig::new("v3b5m");
    let pictures: Vec<PathBuf> = (0..41).map(|i| r.b.dir.join(format!("shot_{i}.png"))).collect();
    pictures.iter().for_each(|p| std::fs::write(p, p.display().to_string()).unwrap());
    r.b.shelf.world(&[], &pictures);
    let all: Vec<MediaHandle> = r.a.world_media(WORLD).unwrap().newest.iter().map(|p| p.handle.clone()).collect();
    assert_eq!(r.a.share_media(&all).err(), Some(Refusal::TooMany(40)));
    assert_eq!(r.a.share_media(&all[..40]).err(), Some(Refusal::AskedPerson(Class::Pictures)));
    assert_eq!(r.b.ctl.view().addon_consent.requests[0].items.len(), 40);
}

/// B5: the person's yes is to what those files held: another picture put at a path since is another question.
#[test]
fn verify3_b5_a_file_replaced_since_is_not_the_one_approved() {
    let r = Rig::new("v3b5r");
    let picture = r.b.dir.join("shot.png");
    std::fs::write(&picture, b"one").unwrap();
    r.b.shelf.world(&[], std::slice::from_ref(&picture));
    let all: Vec<MediaHandle> = r.a.world_media(WORLD).unwrap().newest.iter().map(|p| p.handle.clone()).collect();
    assert_eq!(r.a.share_media(&all).err(), Some(Refusal::AskedPerson(Class::Pictures)));
    r.yes();
    std::fs::write(&picture, b"another").unwrap();
    assert_eq!(r.a.share_media(&all).err(), Some(Refusal::AskedPerson(Class::Pictures)), "another picture went on that yes");
}

/// B5: nor does another picture go when it is put there after all was judged: what is sent is a copy that holds what was said
/// yes to, or nothing.
#[test]
fn b5_the_bytes_that_go_are_the_ones_approved() {
    let r = Rig::new("v3b5b");
    r.orbiters();
    r.picture();
    let path = r.b.dir.join("shot.png");
    // Judged, and changed before it is read to be sent.
    let hashes = vec![orbiters_core::visited::sha256_file(&path).unwrap()];
    image::RgbaImage::new(3, 3).save(&path).unwrap();
    let api = r.b.outside.orbiters.lock().unwrap().clone().unwrap();
    r.b.ctl.upload_pictures_as(Through::new(api, "token".into(), Leave::Person), WORLD.into(), "A World".into(), vec![path], Some(hashes)).unwrap();
    r.until("sent, or not", || !r.b.ctl.view().uploads.iter().any(|u| u.running()));
    assert_eq!(r.writes(), 0);
}

/// M1: what one label's own sending came to is that label's, and no other's of that world.
#[test]
fn verify3_m1_one_send_does_not_finish_later_labels_of_that_world() {
    let r = Rig::new("v3m1");
    r.orbiters();
    r.a.label(WORLD, "mirror", true, None).unwrap();
    // The second, while the first is on its way.
    let (core, ticket) = (Arc::downgrade(&r.b.core), r.ticket());
    *r.b.core.wire.lock().unwrap() = Some(Arc::new(move || {
        let another = Session::of(core.upgrade().unwrap(), ticket.session);
        another.label(WORLD, "pens", true, None).unwrap();
        std::mem::forget(another);
    }));
    let api = r.b.outside.orbiters.lock().unwrap().clone().unwrap();
    assert!(r.b.ctl.send_first(&(api, "token".into())));
    let done: Vec<_> = r.b.ctl.view().addon_consent.uses.iter().filter(|u| u.class == Class::Labels && u.outcome == Outcome::Done).map(|u| u.about.clone()).collect();
    assert!(done.len() == 1 && done[0].contains("mirror"), "{done:?}");
}

/// A label taken back has no words: they would be sent, and not shown.
#[test]
fn a_label_taken_back_has_no_words() {
    let r = Rig::new("v3words");
    assert_eq!(r.a.label(WORLD, "mirror", false, Some("because".into())).err(), Some(Refusal::NotOffered));
    assert_eq!(r.b.ctl.world_feedback.lock().unwrap().waiting(), 0);
    r.a.label(WORLD, "mirror", false, None).unwrap();
}

/// M2: reconstructions wait for a trip that may go on, and no longer.
#[test]
fn verify3_m2_claim_pause_releases_reconstruction_hold() {
    let r = Rig::new("v3m2");
    let held = || {
        r.b.core.hold(&r.b.ctl);
        r.b.ctl.reconstructions_held_until.lock().unwrap().is_some()
    };
    r.b.core.inner.lock().unwrap().accounts.insert((r.ticket(), 2), (USR.into(), "Someone".into()));
    assert!(!held());
    // To its home, to sign in: no trip.
    r.a.start_game(None, &beside(3)).unwrap();
    assert!(!held());
    r.b.ctl.sides.set_roster(Vec::new());
    for mark in r.b.ctl.sides.marks() {
        r.b.ctl.sides.remove(&mark.session);
    }
    r.b.core.inner.lock().unwrap().games.clear();
    r.a.start_game(None, &Start { to: To::Own { world: WORLD.into(), instance: format!("3~private({USR})~region(eu)") }, ..beside(2) }).unwrap();
    assert!(held(), "on its way");
    r.b.core.command(Command::Pause);
    assert!(!held());
    r.b.core.command(Command::Resume);
    assert!(held());
    r.b.core.command(Command::Stop);
    assert!(!held());
}

/// M3: an arrival its log alone tells of, with no window and no frames, is no visit; nor with one of the two.
#[test]
fn verify3_m3_an_arrival_nobody_could_see_is_not_a_visit() {
    let b = bench("v3m3");
    let mut game = Game::new(1, 1, Seat::Shared { profile: None });
    let link = crate::controller::travel::link(WORLD, &format!("7~private({USR})~region(eu)"));
    game.link = Some(link.clone());
    game.launch = Some(1);
    b.log("engine", &["--no-vr".into(), link], &[format!("[Behaviour] Joining {WORLD}:7~private({USR})~region(eu)"), "[Behaviour] Joining or Creating Room: A World".into(), "[Behaviour] Initialized PlayerAPI \"Someone\" is local".into()]);
    let dir = b.dir.join("logs");
    let look = |game: &mut Game, window, frames| {
        game.look_shared(&dir, Some(Sight { window, shown: frames }));
        game.arrived_as_started()
    };
    assert_eq!(look(&mut game, false, None), None, "by its log alone: no window, no frame");
    assert_eq!(look(&mut game, true, None), None, "a window alone");
    assert_eq!(look(&mut game, true, Some((5, true))), None, "a first count is no growth");
    assert_eq!(look(&mut game, true, Some((5, true))), None, "and it does not grow");
    assert_eq!(look(&mut game, false, Some((9, true))), None, "frames, and no window");
    assert_eq!(look(&mut game, true, Some((12, true))).as_deref(), Some(WORLD));
    // A count that was not whole is none.
    assert_eq!(look(&mut game, true, Some((20, false))), None);
    assert_eq!(look(&mut game, true, Some((30, true))), None, "once lost, it does not come back");
}

/// B6, as it is in the integrated bridge on main too (BRIDGE-BACKLOG.md, 5).
#[test]
#[ignore = "backlog: a deletion does not wait for the person's own upload of that capture (on main too)"]
fn verify3_b6_claim_no_delete_during_human_map_upload() {
    use crate::state::{UploadKind, UploadState, UploadStatus};
    let r = Rig::new("v3b6");
    r.b.ctl.reconstruction_failures.lock().unwrap().insert(r.dir.clone(), "no".into());
    let upload = UploadStatus { id: 1, world_id: WORLD.into(), world_name: "A World".into(), kind: UploadKind::Preview, state: UploadState::Preparing, sent: 0, total: 0, paths: vec![r.dir.clone()] };
    r.b.ctl.update(|s| s.uploads.push(upload.clone()));
    assert!(r.b.core.request(r.ticket(), &What::Delete { capture: &r.capture, everything: true }).is_err(), "it may be deleted while the person sends it");
}

/// B7, as it is in the integrated bridge on main too (BRIDGE-BACKLOG.md).
#[test]
#[ignore = "backlog: an unattended start beside a VRChat whose profile is not known yet (on main too)"]
fn verify3_b7_claim_wait_for_unidentified_personal_profile() {
    let b = bench("v3b7");
    let a = b.core.open();
    b.eyes.running.lock().unwrap().push((5, now()));
    b.ctl.sides.set_roster(vec![crate::roster::VrchatRun { profile_known: false, ..run(5, 0, 9000, Driver::Person) }]);
    assert!(a.start_game(None, &beside(1)).is_err(), "a VRChat whose profile is not known yet may be on it");
}

// ---- verify4-r24 ----

/// Major 2: what was recorded until its game was seen to have left its private instance is in the folder being written: that folder
/// is the person's, listed, published and deleted for nobody else, in this run and the next. The folders before it stay the add-on's.
#[test]
fn verify4_tail_recorded_after_its_game_left_is_the_person_s() {
    // Seen as it records, as it is split, and as a split's worker answers.
    for seen in [(|r: &Rig| r.b.core.tick()) as fn(&Rig), |r| assert!(!r.b.ctl.segment_may_start(5, 6)), |r| drop(r.b.worker_started(5, "2026-11-23_10-02-00_Third"))] {
        let r = Rig::new("v4tail");
        r.recording();
        let last = r.b.worker_started(5, "2026-11-23_10-01-00_Second");
        r.b.core.allow(Class::Publish);
        assert_eq!(r.a.captures().len(), 2);
        r.b.goes_to(PID, "77777~region(eu)");
        seen(&r);
        r.b.core.tick();
        r.b.idle();
        let listed: Vec<PathBuf> = r.a.captures().into_iter().map(|c| c.dir).collect();
        assert_eq!(listed, std::slice::from_ref(&r.dir), "the one it was writing is nobody's but the person's");
        // Its handle names what came before it, and never that folder.
        assert_eq!(r.a.capture(&r.capture).unwrap().dir, Some(r.dir.clone()));
        r.a.publish(&r.capture, true).unwrap();
        r.until("published", || !r.b.core.pacer.busy());
        assert_eq!(*r.b.published.lock().unwrap(), std::slice::from_ref(&r.dir));
        // The next run of the app neither.
        let again = r.b.another_run();
        again.grant(true);
        assert!(!again.open().captures().iter().any(|c| c.dir == last));
        // Back in its instance, that recording goes on no more.
        r.b.goes_to(PID, &format!("1~private({USR})~region(eu)"));
        assert!(!r.b.core.may_go_on(5));
    }
}

/// Major 2: of a recording of one folder nothing is left to publish; a game that ended was where it was let record until then.
#[test]
fn verify4_tail_of_one_folder_is_not_published_and_a_game_that_ended_keeps_its_picture() {
    let r = Rig::new("v4tail1");
    r.recording();
    r.b.goes_to(PID, "77777~region(eu)");
    r.b.core.tick();
    assert!(matches!(r.b.ctl.view().capture.state, CaptureState::Stopping), "{:?}", r.b.ctl.view().capture.state);
    r.b.idle();
    assert!(r.a.captures().is_empty());
    assert!(r.a.publish(&r.capture, true).is_err() && r.a.free_capture(&r.capture, true).is_err());
    assert!(r.dir.is_dir(), "the person has it");
    let r = Rig::new("v4tail2");
    r.recording();
    r.b.eyes.running.lock().unwrap().clear();
    r.b.core.inner.lock().unwrap().games[0].look_again();
    r.b.core.tick();
    r.b.idle();
    assert!(r.a.captures().iter().any(|c| c.dir == r.dir));
}

/// Minor 1: the older flight's poses, too, are sent on the camera the picture was started on: not on the person's, once taken back.
#[test]
fn verify4_the_blind_flight_goes_through_its_own_camera() {
    let source = include_str!("../burst.rs");
    let blind = &source[source.find("// Stopped during the opening turn").unwrap()..];
    let blind = &blind[..blind.find("ctl.stop_dolly()").unwrap()];
    let guards = blind.matches("ctl.on_recording_camera(").count();
    assert_eq!((blind.matches("ctl.place_rig(").count(), guards), (1, 2), "its poses and its dolly, each on its own camera");
}

/// Main's rule (R6), the host's now: on a Mac with several profiles no start of the add-on's is reserved or made, refused before
/// anything is; with the default profile alone, and again once the last other one is off Home's choice, it is as it always was.
#[test]
fn a_mac_s_start_is_refused_where_there_are_several_profiles() {
    let b = bench("several");
    let _ = b.machine.mac.set(crate::controller::launcher::MacMachine::in_folder(&b.dir.join("mac")));
    let a = b.core.open();
    let reserved = || a.reserve_start(None).err();
    assert_eq!(reserved(), None);
    let (instance, epoch) = (InstanceHandle::issue(), b.ctl.identity_epoch());
    b.core.inner.lock().unwrap().instances.push(Instance { handle: instance.clone(), session: a.id(), epoch, world: WORLD.into(), instance: format!("7~private({USR})~region(eu)"), made: Instant::now() });
    let shared = Start { seat: Seat::Shared { profile: None }, to: To::Made(instance), width: 1280, height: 720 };
    b.ctl.update_settings(|s| s.launch.profiles.extend([(0, "Sample Me".into()), (1, "Sample Alt".into())]));
    let spawned = b.outside.times("spawn");
    assert_eq!((reserved(), a.start_game(None, &shared).err()), (Some(Refusal::SeveralProfiles), Some(Refusal::SeveralProfiles)));
    assert_eq!((b.outside.times("spawn"), b.core.inner.lock().unwrap().leases.len()), (spawned, 1));
    b.ctl.launcher_do(orbiters_core::launcher::Action::ForgetProfile { profile: 1 });
    assert_eq!(reserved(), None);
}

// ---- BRG-3, and the orders the host's interface holds ----

/// BRG-3: a picture starts only while the app follows that very game, in the world the game is in: at each of the start's
/// steps, not once before them. Else nothing is sent to the worker, and the camera goes back.
#[test]
fn brg3_a_picture_does_not_start_while_the_app_is_in_another_world() {
    let elsewhere = |ctl: &Shared| ctl.update(|s| s.vrchat.world.world_id = Some("wrld_00000000-0000-4000-8000-000000000000".into()));
    // The same process, and a world the app has not followed it out of, or into: from the start, or seen by one of its steps.
    let taken = |step: u64| {
        let r = Rig::new("brg3");
        r.b.followed();
        let (at, after) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
        let (weak, counted, later) = (Arc::downgrade(&r.b.ctl), at.clone(), after.clone());
        *r.b.core.between.lock().unwrap() = Some(Arc::new(move |judged: &str| {
            later.fetch_add(u64::from(judged == "go_on"), Ordering::SeqCst);
            if judged == "record" && counted.fetch_add(1, Ordering::SeqCst) == step {
                if let Some(ctl) = weak.upgrade() {
                    elsewhere(&ctl);
                }
            }
        }));
        let taken = r.a.start_capture(&r.game, Photo3dLength::Quick, PictureMode::World);
        *r.b.core.between.lock().unwrap() = None;
        let seen = (taken.err(), r.b.started_recordings(), r.b.ctl.sides.lent().is_some());
        r.b.idle();
        (seen, at.load(Ordering::SeqCst), after.load(Ordering::SeqCst))
    };
    let (undisturbed, steps, after) = taken(u64::MAX);
    assert_eq!(undisturbed, (None, 1, true));
    assert!(steps >= 3 && after > 0, "waited for, asked for, accepted, and then what goes on: {steps}, {after}");
    for step in 0..steps {
        let (seen, judged, after) = taken(step);
        assert_eq!(seen, (Some(Refusal::NotFollowed), 0, false), "at judgement {step} of {steps}");
        // At that very one, and nothing after it (the first is the wait, which asks again).
        assert!((step == 0 || judged == step + 1) && after == 0, "at judgement {step} of {steps}: {judged}, {after}");
    }
    // Accepted, before anything of the camera or the avatar changes for it.
    let r = Rig::new("brg3-setup");
    r.b.followed();
    let (weak, at) = (Arc::downgrade(&r.b.ctl), AtomicBool::new(false));
    *r.b.core.between.lock().unwrap() = Some(Arc::new(move |judged: &str| {
        if let Some(ctl) = weak.upgrade().filter(|_| judged == "go_on" && !at.swap(true, Ordering::SeqCst)) {
            elsewhere(&ctl);
        }
    }));
    let taken = r.a.start_capture(&r.game, Photo3dLength::Quick, PictureMode::World);
    *r.b.core.between.lock().unwrap() = None;
    assert_eq!((taken.err(), r.b.started_recordings(), r.b.ctl.sides.lent().is_some()), (Some(Refusal::NotFollowed), 0, false), "before its setup");
    r.b.idle();
    // Right before the worker's start.
    let r = Rig::new("brg3-worker");
    r.b.followed();
    let weak = Arc::downgrade(&r.b.ctl);
    *r.b.ctl.test_before_worker.lock().unwrap() = Some(Arc::new(move || {
        if let Some(ctl) = weak.upgrade() {
            elsewhere(&ctl);
        }
    }));
    let _ = r.a.start_capture(&r.game, Photo3dLength::Quick, PictureMode::World);
    *r.b.ctl.test_before_worker.lock().unwrap() = None;
    assert_eq!(r.b.started_recordings(), 0, "right before the worker");
    r.b.idle();
}

/// BRG-3: the same for the main session's game, whose camera is not lent: the app follows it by itself, a little later.
#[test]
fn brg3_nor_one_of_the_main_game() {
    let b = bench("brg3-main");
    b.ctl.update(|s| s.settings.consent_acknowledged = true);
    let a = b.core.open();
    let instance = InstanceHandle::issue();
    let epoch = b.ctl.identity_epoch();
    let made = format!("7~private({USR})~region(eu)~nonce(x)");
    b.core.inner.lock().unwrap().instances.push(Instance { handle: instance.clone(), session: a.id(), epoch, world: WORLD.into(), instance: made.clone(), made: Instant::now() });
    let game = a.start_game(None, &Start { seat: Seat::Main { profile: 0, vr: false }, to: To::Made(instance), width: 1280, height: 720 }).unwrap();
    let args = b.machine.started.lock().unwrap().last().unwrap().clone();
    let log = b.log("mine", &args, &[format!("[Authentication - x] Preforming post login checks for Someone ({USR})"), format!("[Behaviour] Joining {WORLD}:{made}"), "[Behaviour] Joining or Creating Room: A World".into(), "[Behaviour] Initialized PlayerAPI \"Someone\" is local".into()]);
    b.eyes.running.lock().unwrap().push((7, now()));
    b.ctl.sides.set_roster(vec![VrchatRun { log: Some(log), account: Some((USR.into(), "Someone".into())), ..run(7, 0, 9000, Driver::Person) }]);
    b.core.inner.lock().unwrap().games[0].look_again();
    assert_eq!(a.game(&game).unwrap().pid, Some(7));
    // As the roster has it from then on.
    b.ctl.sides.set_roster(b.ctl.sides.roster().into_iter().map(|r| VrchatRun { driver: Driver::Main, ..r }).collect());
    assert_eq!(b.ctl.sides.target().map(|t| t.pid), Some(7));
    b.ctl.update(|s| {
        s.vrchat.running = true;
        s.vrchat.pid = Some(7);
        s.vrchat.world.world_id = Some("wrld_00000000-0000-4000-8000-000000000000".into());
        s.vrchat.world.in_world = true;
    });
    let pose = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0].map(orbiters_core::osc::OscValue::Float).to_vec();
    b.ctl.osc_values.lock().unwrap().latest.record(crate::controller::burst::POSE.to_string(), pose, crate::controller::clock::now_ns());
    let started = || (a.start_capture(&game, Photo3dLength::Quick, PictureMode::World).err(), b.started_recordings());
    assert_eq!(started(), (Some(Refusal::NotFollowed), 0), "the app is still in the world before");
    // BRG-9: followed, and nothing says its camera is open: that is what is said, and by what it is, not by its words.
    let game_s_own = std::net::UdpSocket::bind(("127.0.0.1", 0)).unwrap();
    let osc = game_s_own.local_addr().unwrap();
    b.ctl.update(|s| {
        s.vrchat.world.world_id = Some(WORLD.into());
        // Nothing a test sends reaches a VRChat.
        s.settings.osc.vrchat_port = osc.port();
    });
    b.ctl.start_osc_with(false);
    b.ctl.update(|s| s.settings.osc.enabled = false);
    assert_eq!(started(), (Some(Refusal::CameraClosed), 0));
    b.ctl.update(|s| s.vrchat.world.world_id = None);
    // Its camera is open, as its own service says and as it was heard.
    let query = ([127, 0, 0, 1], oscquery()).into();
    b.ctl.with_osc(|o| o.lend(Some((osc, query))));
    b.ctl.osc_values.lock().unwrap().camera_received = Some(true);
    b.ctl.update(|s| s.camera_open_said = Some(true));
    // Followed a little later, as it comes to be.
    std::thread::scope(|s| {
        let picture = s.spawn(|| a.start_capture(&game, Photo3dLength::Quick, PictureMode::World));
        std::thread::sleep(Duration::from_millis(300));
        b.ctl.update(|s| s.vrchat.world.world_id = Some(WORLD.into()));
        assert_eq!(picture.join().unwrap().err(), None);
    });
    assert_eq!(b.started_recordings(), 1);
    b.idle();
}

/// What the app's Pause is, the add-on's is: whichever of two commands reaches it last.
#[test]
fn a_pause_that_reaches_the_add_on_after_its_resume_does_not_hold_it() {
    #[derive(Default)]
    struct Late {
        resumed: AtomicBool,
        arrived: Mutex<Vec<(Command, Standing)>>,
    }
    impl crate::addon::Manages for Late {
        fn command(&self, command: Command, word: Standing) {
            if command == Command::Pause {
                // On its way while the person goes on.
                let until = Instant::now() + Duration::from_secs(5);
                while !self.resumed.load(Ordering::SeqCst) && Instant::now() < until {
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
            self.arrived.lock().unwrap().push((command, word));
            self.resumed.store(true, Ordering::SeqCst);
        }
        fn shutdown(&self) {}
    }
    let b = bench("order");
    let a = b.core.open();
    let late = Arc::new(Late::default());
    *b.ctl.addon.lock().unwrap() = Some(late.clone());
    std::thread::scope(|s| {
        s.spawn(|| b.ctl.bridge_command(Command::Pause));
        let until = Instant::now() + Duration::from_secs(5);
        while !b.core.is_held() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        // By its own key.
        assert!(!a.pause_pressed().paused);
    });
    let arrived = late.arrived.lock().unwrap().clone();
    assert_eq!(arrived.iter().map(|(c, _)| *c).collect::<Vec<_>>(), [Command::Resume, Command::Pause], "the other way round");
    assert!(arrived.iter().all(|(c, word)| word.paused == (*c == Command::Pause)), "each with the word it was asked under: {arrived:?}");
    let latest = arrived.iter().map(|(_, word)| *word).max_by_key(|w| w.revision).unwrap();
    assert_eq!((latest, b.core.is_held()), (a.authority().standing(), false), "the app goes on, and so does whoever goes by the latest");
    *b.ctl.addon.lock().unwrap() = None;
}

/// BRG-19 (its sibling): permissions that cannot be made out allow nothing, and stay as they were found beside what is kept next.
#[test]
fn brg19_permissions_that_cannot_be_made_out_are_not_lost() {
    let dir = folder("brg19-book");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("addon-permissions.json");
    let damaged = br#"{"members":{"m":{"allowed":["Pictures"#;
    std::fs::write(&file, damaged).unwrap();
    let mut book = consent::Book::at(Some(file.clone()));
    assert!(book.shown(Some("m")).allowed.is_empty());
    book.permit("m", Class::ALL[0], true).unwrap();
    assert!(std::fs::read(&file).unwrap() != damaged);
    assert!(std::fs::read_dir(&dir).unwrap().flatten().any(|e| std::fs::read(e.path()).is_ok_and(|b| b == damaged)));
    std::fs::remove_dir_all(dir).unwrap();
}

/// The app's word on the add-on's standing is numbered: each change has a later number, the same word the same one; and the
/// key's own answer is the word it made, whatever was said meanwhile.
#[test]
fn every_word_of_the_app_s_has_its_number_and_a_later_one_is_never_older() {
    let b = bench("word");
    let a = b.core.open();
    let first = a.authority();
    assert!(first.allowed && first.enabled && !first.paused && first.revision > 0);
    assert_eq!(a.authority(), first, "nothing changed");
    let mut last = first.revision;
    for (what, change, takes) in [
        ("Pause", (|b: &Bench| drop(b.core.command(Command::Pause))) as fn(&Bench), true),
        ("Resume", |b| drop(b.core.command(Command::Resume)), false),
        ("the server's no", |b| b.core.grant(false), true),
        ("the server's yes", |b| b.core.grant(true), false),
        ("off", |b| b.ctl.update(|s| s.settings.experimental.vrchat_bridge = false), true),
        ("on", |b| b.ctl.update(|s| s.settings.experimental.vrchat_bridge = true), false),
        ("another member", |b| b.ctl.sign_in_for_test("b"), true),
        ("signed out", |b| b.ctl.sign_in_for_test("a"), true),
    ] {
        let before = a.authority();
        change(&b);
        let now = a.authority();
        assert!(now.revision > last, "{what}: {now:?}");
        // What takes something back is the number below which nothing asked is done any more; what gives leaves it.
        assert_eq!(now.withdrawn, if takes { now.revision } else { before.withdrawn }, "{what}: {now:?}");
        last = now.revision;
    }
    // Pause pressed and pressed again, read and set by many at once: one order, and the last word is what is.
    let words: Mutex<Vec<Standing>> = Mutex::default();
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                for _ in 0..50 {
                    let word = a.pause_pressed();
                    let read = a.authority().standing();
                    assert!(read.revision >= word.revision, "read after it was made");
                    words.lock().unwrap().extend([word, read]);
                }
            });
        }
    });
    let mut words = words.into_inner().unwrap();
    words.sort_by_key(|w| w.revision);
    assert!(words.windows(2).all(|w| w[0].revision != w[1].revision || w[0].paused == w[1].paused), "one number, one word");
    let made: std::collections::BTreeMap<u64, bool> = words.iter().map(|w| (w.revision, w.paused)).collect();
    assert_eq!(made.len(), 200, "each press is a word");
    assert!(made.values().zip(made.values().skip(1)).all(|(one, next)| one != next), "and turns it");
    assert_eq!(*made.last_key_value().unwrap().1, b.core.is_held());
}

/// The camera's hand-off is in steps that are seen: its number is one picture's alone, and it is over when the camera goes back.
#[test]
fn a_camera_lease_is_lent_followed_recording_and_over() {
    let r = Rig::new("lease");
    let lease = || r.a.state().lent;
    assert_eq!(lease(), None);
    let seen: Arc<Mutex<Vec<CameraStage>>> = Arc::default();
    let (weak, seeing) = (Arc::downgrade(&r.b.ctl), seen.clone());
    // As each judgement of the start begins, where it stands; and the app follows the game a moment after it has the camera.
    let core = Arc::downgrade(&r.b.core);
    *r.b.core.between.lock().unwrap() = Some(Arc::new(move |judged: &str| {
        let (Some(ctl), Some(core)) = (weak.upgrade(), core.upgrade()) else { return };
        if judged == "record" {
            let stage = core.inner.lock().unwrap().loan.as_ref().map(|l| if l.followed { CameraStage::Followed } else { CameraStage::Lent });
            seeing.lock().unwrap().extend(stage);
            if seeing.lock().unwrap().len() == 2 {
                ctl.update(|s| s.vrchat.world.world_id = Some(WORLD.into()));
            }
        }
    }));
    r.b.followed();
    r.b.ctl.update(|s| s.vrchat.world.world_id = None);
    let picture = r.a.start_capture(&r.game, Photo3dLength::Quick, PictureMode::World).unwrap();
    *r.b.core.between.lock().unwrap() = None;
    let stages = seen.lock().unwrap().clone();
    let followed = stages.iter().position(|s| *s == CameraStage::Followed).expect("followed before it is recorded");
    assert!(followed >= 2 && stages[..followed].iter().all(|s| *s == CameraStage::Lent) && stages[followed..].iter().all(|s| *s == CameraStage::Followed), "{stages:?}");
    let first = lease().expect("lent");
    assert_eq!((&first.game, &first.stage), (&r.game, &CameraStage::Recording(picture)));
    r.b.idle();
    r.b.core.tick();
    assert_eq!(lease(), None, "the picture is saved: over");
    r.a.start_capture(&r.game, Photo3dLength::Quick, PictureMode::World).unwrap();
    assert!(lease().unwrap().number > first.number, "another picture's is another");
    r.b.idle();
}
