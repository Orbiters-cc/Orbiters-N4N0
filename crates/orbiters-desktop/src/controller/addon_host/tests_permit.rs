//! Leave is taken as an effect happens: every effect there is, with everything it stands on taken away between its being asked
//! for and its being done (verify2-r24).

use super::permit::{is_that_instance, seat_here, Permit};
use super::tests::*;
use super::*;
use crate::roster::Driver;
use orbiters_core::settings::{Photo3dLength, PictureMode};
use orbiters_core::world_feedback::Origin;

/// Everything an effect could need, ready: a session with a game up in its own private instance, a picture recorded and bound,
/// the person's word for every kind of thing.
struct Rig {
    b: Bench,
    a: Session,
    game: GameHandle,
    capture: CaptureHandle,
    dir: PathBuf,
    /// Where its game would take OSC: nobody's VRChat.
    _osc: std::net::UdpSocket,
    /// What of the direct ones was done.
    done: Arc<Mutex<Vec<&'static str>>>,
}

const PID: u32 = 41;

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
        b.core.inner.lock().unwrap().captures[0].game = Some(game.clone());
        // Its folder bound, as the worker begins; the camera is lent meanwhile.
        b.lend_for(&game, Some(5));
        let dir = b.worker_started(5, "2026-11-23_10-00-00_Mine");
        b.idle();
        b.give_back();
        for class in Class::ALL {
            b.core.allow(class);
        }
        Self { b, a, game, capture, dir, _osc: osc, done: Arc::default() }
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

    fn media(&self, path: &Path, capture: bool) -> MediaHandle {
        let handle = MediaHandle::issue();
        let mut inner = self.b.core.inner.lock().unwrap();
        let epoch = inner.epoch;
        inner.media.push(Media { handle: handle.clone(), session: self.a.id(), epoch, world: WORLD.into(), world_name: "A World".into(), path: path.into(), capture });
        handle
    }

    fn until(&self, what: &str, done: impl Fn() -> bool) {
        let limit = Instant::now() + Duration::from_secs(10);
        while !done() {
            assert!(Instant::now() < limit, "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Bench {
    fn lend_for(&self, game: &GameHandle, serial: Option<u64>) {
        let mark = self.ctl.sides.marks().into_iter().find(|m| m.pid == Some(PID)).expect("its game is up");
        let id = self.ctl.lend_camera(&mark, Default::default(), Some(true), Duration::from_secs(100)).expect("not lent");
        self.core.inner.lock().unwrap().loan = Some(Loan { id, game: game.clone(), serial });
    }

    fn give_back(&self) {
        if let Some(loan) = self.core.inner.lock().unwrap().loan.take() {
            self.ctl.return_camera(loan.id);
        }
    }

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
        use orbiters_core::protocol::WorkerCommand;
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
                let member = r.b.ctl.member_key(r.b.ctl.identity_epoch()).unwrap();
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

/// One effect: what makes it, what shows that it was made, and what it stands on.
struct Case {
    name: &'static str,
    ready: fn(&Rig),
    ask: fn(&Rig),
    made: fn(&Rig) -> usize,
    /// What it does not stand on.
    not: &'static [Gone],
}

use Gone::*;
/// What has nothing to do with a game's place, its camera or the person's choice of it.
const NO_GAME: &[Gone] = &[Private, LoanBack, Chosen];

fn cases() -> Vec<Case> {
    fn none(_: &Rig) {}
    vec![
        Case { name: "instance", ready: none, ask: |r| drop(r.a.create_private_instance(WORLD, "eu")), made: |r| r.count("make_instance"), not: &[Ownership, Private, LoanBack, Chosen] },
        Case { name: "reserve", ready: none, ask: |r| r.direct("reserve", &What::Reserve { own: Some(&r.game) }), made: |r| r.count("reserve"), not: &[Word, Private, LoanBack, Chosen] },
        Case {
            name: "start",
            ready: |r| drop(r.b.core.inner.lock().unwrap().accounts.insert((r.ticket(), 2), (USR.into(), "Someone".into()))),
            ask: |r| drop(r.a.start_game(None, &Start { to: To::Own { world: WORLD.into(), instance: format!("3~private({USR})~region(eu)") }, ..beside(2) })),
            made: |r| r.count("spawn"),
            not: &[Word, Private, LoanBack, Chosen],
        },
        Case {
            name: "resume",
            ready: |r| r.a.release_game(&r.game).unwrap(),
            ask: |r| drop(r.a.resume_game(1)),
            made: |r| r.count("bind"),
            not: &[Word, Private, LoanBack, Chosen],
        },
        Case { name: "lend", ready: |r| r.b.followed(), ask: |r| drop(r.a.start_capture(&r.game, Photo3dLength::Quick, PictureMode::World)), made: |r| r.count("lend"), not: &[Word, LoanBack] },
        Case { name: "record", ready: |r| r.b.followed(), ask: |r| drop(r.a.start_capture(&r.game, Photo3dLength::Quick, PictureMode::World)), made: |r| r.b.started_recordings(), not: &[Word] },
        Case { name: "recording", ready: |r| r.b.followed(), ask: |r| drop(r.a.start_capture(&r.game, Photo3dLength::Quick, PictureMode::World)), made: |r| r.b.started_recordings(), not: &[Word] },
        Case {
            name: "go_on",
            ready: |r| r.recording(),
            ask: |r| {
                if r.b.core.may_go_on(5) {
                    r.done.lock().unwrap().push("go_on");
                }
            },
            // (A recording whose entry is gone is the person's, which always may: its handle's going is another's test.)
            made: |r| r.count("go_on"),
            not: &[Word],
        },
        Case { name: "place", ready: |r| r.b.lend_for(&r.game, None), ask: |r| drop(r.a.camera_placed(&r.game, [1.0; 6])), made: |r| r.count("place"), not: &[Word] },
        Case {
            name: "environment",
            ready: |r| {
                assert_eq!(r.a.set_environment(true).err(), Some(Refusal::AskedPerson(Class::Environment)));
                r.yes();
            },
            ask: |r| drop(r.a.set_environment(true)),
            made: |r| r.count("environment"),
            not: &[Ownership, Private, LoanBack, Chosen],
        },
        Case { name: "publish", ready: none, ask: |r| drop(r.a.publish(&r.capture, true)), made: |r| r.count("publish"), not: NO_GAME },
        Case {
            name: "publishing",
            ready: none,
            ask: |r| {
                drop(r.a.publish(&r.capture, true));
                // Sent, dropped, or held back by the person's pause.
                r.until("the queue went over it", || !r.b.core.pacer.busy() || r.b.core.is_held());
                std::thread::sleep(Duration::from_millis(30));
            },
            made: |r| r.b.published.lock().unwrap().len(),
            not: NO_GAME,
        },
        Case {
            name: "delete",
            ready: |r| drop(r.b.ctl.reconstruction_failures.lock().unwrap().insert(r.dir.clone(), "no".into())),
            ask: |r| drop(r.a.free_capture(&r.capture, true)),
            made: |r| r.count("delete"),
            not: NO_GAME,
        },
        Case { name: "label", ready: none, ask: |r| drop(r.a.label(WORLD, "mirror", true, None)), made: |r| r.count("label"), not: &[Ownership, Private, LoanBack, Chosen] },
        Case {
            name: "send_label",
            ready: none,
            ask: |r| {
                let t = r.ticket();
                if r.b.ctl.addon_label_leave(Origin { session: t.session, epoch: t.epoch }, WORLD).is_ok() {
                    r.done.lock().unwrap().push("send_label");
                }
            },
            made: |r| r.count("send_label"),
            not: &[Ownership, Private, LoanBack, Chosen],
        },
        Case { name: "refresh", ready: none, ask: |r| drop(r.a.labels(WORLD, true)), made: |r| r.count("refresh"), not: &[Word, Ownership, Private, LoanBack, Chosen] },
        Case { name: "share", ready: |r| r.b.shelf.world(std::slice::from_ref(&r.dir), &[]), ask: share, made: |r| r.count("share"), not: NO_GAME },
        Case {
            name: "sharing",
            ready: |r| r.b.shelf.world(std::slice::from_ref(&r.dir), &[]),
            ask: |r| {
                share(r);
                let shared = std::mem::take(&mut *r.b.outside.shared.lock().unwrap());
                if shared.iter().any(|(to, ..)| to.worth_it().is_ok()) {
                    r.done.lock().unwrap().push("sharing");
                }
            },
            made: |r| r.count("sharing"),
            not: NO_GAME,
        },
        Case { name: "projects", ready: none, ask: |r| r.a.projects_changed(), made: |r| r.count("projects"), not: &[Word, Ownership, Private, LoanBack, Chosen] },
        // What gives back, or ends, stands on whose it is alone.
        Case { name: "stop_capture", ready: |r| r.recording(), ask: |r| drop(r.a.stop_capture(&r.capture)), made: |r| r.count("stop_recording"), not: &[Pause, Switch, NoGrant, Word, Private, LoanBack, Chosen] },
        Case {
            name: "close_game",
            ready: |r| r.b.core.inner.lock().unwrap().games[0].launch = Some(1),
            ask: |r| r.direct("close_game", &What::CloseGame { game: &r.game }),
            made: |r| r.count("close_game"),
            not: &[Pause, Switch, NoGrant, Word, Private, LoanBack, Chosen],
        },
        Case {
            name: "release_game",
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
            ready: none,
            ask: |r| {
                let lease = r.lease();
                r.direct("abandon_start", &What::AbandonStart { lease: &lease });
            },
            made: |r| r.count("abandon_start"),
            not: &[Pause, Switch, NoGrant, Word, Private, LoanBack, Chosen],
        },
    ]
}

fn share(r: &Rig) {
    let media = r.media(&r.dir, true);
    drop(r.a.share_media(&[media]));
}

/// Every effect there is has its line above: one added without it fails.
#[test]
fn every_effect_is_in_the_table() {
    let named: Vec<&str> = cases().iter().map(|c| c.name).collect();
    assert_eq!(named, What::NAMES);
}

/// Every effect, made: then again, with each thing it stands on taken away between its being asked for and its being done. It
/// is not done. What it does not stand on changes nothing.
#[test]
fn an_effect_does_not_happen_once_anything_it_stands_on_is_gone() {
    for case in cases() {
        {
            let r = Rig::new(&format!("made-{}", case.name));
            (case.ready)(&r);
            let before = (case.made)(&r);
            (case.ask)(&r);
            assert_eq!((case.made)(&r), before + 1, "{}: made when nothing is taken away", case.name);
            r.b.ctl.update(|s| s.capture.state = CaptureState::Idle);
        }
        for gone in ALL {
            let r = Arc::new(Rig::new(&format!("{}-{gone:?}", case.name)));
            (case.ready)(&r);
            let before = (case.made)(&r);
            let taken = Arc::new(AtomicBool::new(false));
            let hook: Arc<dyn Fn(&str) + Send + Sync> = {
                let (weak, taken, name) = (Arc::downgrade(&r), taken.clone(), case.name);
                Arc::new(move |at: &str| {
                    if at == name && !taken.swap(true, Ordering::SeqCst) {
                        if let Some(r) = weak.upgrade() {
                            gone.take(&r);
                        }
                    }
                })
            };
            *r.b.core.between.lock().unwrap() = Some(hook);
            (case.ask)(&r);
            assert!(taken.load(Ordering::SeqCst), "{}: never judged", case.name);
            let expected = if case.not.contains(&gone) { before + 1 } else { before };
            assert_eq!((case.made)(&r), expected, "{}, {gone:?} gone in between", case.name);
            *r.b.core.between.lock().unwrap() = None;
            r.b.ctl.update(|s| s.capture.state = CaptureState::Idle);
        }
    }
}

/// Whoever takes something away waits for the effect under way, and finds nothing added afterwards: the person's Pause, the
/// session's end, another member's sign-in.
#[test]
fn what_is_taken_away_waits_for_the_effect_under_way() {
    for (how, take) in [
        ("pause", (|b: &Bench, _: u64| drop(b.core.command(Command::Pause))) as fn(&Bench, u64)),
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
    let outside = include_str!("outside.rs");
    let start = outside.find("pub(super) trait Outside").unwrap();
    let body = &outside[start..start + outside[start..].find("/// How long the program may take").unwrap()];
    let mut effects = 0;
    for line in body.lines().map(str::trim).filter(|l| l.starts_with("fn ")) {
        effects += 1;
        assert!(["_: &Permit", "permit: &Permit", "sending: Sending", "back: &TakingBack"].iter().any(|leave| line.contains(leave)), "{line}");
    }
    assert!(effects > 15);
    // What does something, called by name, nowhere else in the host.
    let sources = [("mod.rs", include_str!("mod.rs")), ("session.rs", include_str!("session.rs")), ("permit.rs", permit), ("games.rs", include_str!("games.rs")), ("consent.rs", include_str!("consent.rs")), ("receipts.rs", include_str!("receipts.rs"))];
    let does = [
        ".create_private_instance(world", "run_for(", ".reserve(mac.library", ".start_beside(", ".start(args", ".start(&args", "start_launch_reserved", ".lend_camera(", ".return_camera(l", ".camera_placed(pid", "s.development =",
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
    for said in ["VRChat_0.png", "VRChat_3.png", "2 more", "A World"] {
        assert!(asked.about.contains(said), "{said}: {asked:?}");
    }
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
    let member = r.b.ctl.member_key(r.b.ctl.identity_epoch()).unwrap();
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
    let born = { r.b.core.receipts.lock().unwrap().started(&r.b.ctl.member_key(r.b.ctl.identity_epoch()).unwrap(), r.b.ctl.identity_epoch(), 1).unwrap().born };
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
    assert!(r.b.core.receipts.lock().unwrap().started(&r.b.ctl.member_key(r.b.ctl.identity_epoch()).unwrap(), r.b.ctl.identity_epoch(), 1).is_none());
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
    assert_eq!(r.a.authority().allowed, true);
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
    assert_eq!(*r.b.published.lock().unwrap(), [r.dir.clone()]);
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
    assert!(made.iter().filter(|m| !matches!(m, Err(Refusal::Vrchat(_)))).all(|m| matches!(m, Err(Refusal::TooSoon(_)))), "{made:?}");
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
    let log = b.log("engine", &["--no-vr".into(), link.clone()], &[]);
    b.log("other", &["--no-vr".into()], &[format!("[Behaviour] Joining {WORLD}:9~region(eu)")]);
    game.look_shared(&dir, true);
    assert_eq!(game.arrived_as_started(), None, "up, and nowhere yet");
    let append = |lines: &[String]| {
        let mut f = std::fs::OpenOptions::new().append(true).open(&log).unwrap();
        for l in lines {
            std::io::Write::write_all(&mut f, format!("2026.11.23 10:00:00 Debug      -  {l}\n").as_bytes()).unwrap();
        }
    };
    let arrives = |instance: &str| vec![format!("[Behaviour] Joining {WORLD}:{instance}"), "[Behaviour] Joining or Creating Room: A World".into(), "[Behaviour] Initialized PlayerAPI \"Someone\" is local".into()];
    append(&arrives(&format!("7~private({USR})~region(eu)"))[..2]);
    game.look_shared(&dir, true);
    assert_eq!(game.arrived_as_started(), None, "between worlds");
    append(&arrives(&format!("7~private({USR})~region(eu)"))[2..]);
    game.look_shared(&dir, true);
    assert_eq!(game.arrived_as_started().as_deref(), Some(WORLD));
    append(&arrives("9~region(eu)"));
    game.look_shared(&dir, true);
    assert_eq!(game.arrived_as_started(), None, "elsewhere");
    append(&arrives(&format!("7~private({USR})~region(eu)")));
    game.look_shared(&dir, true);
    assert!(game.arrived_as_started().is_some());
    // Cut, or another file at its path: what it said counts no more.
    let text = std::fs::read(&log).unwrap();
    std::fs::write(&log, &text[..200]).unwrap();
    game.look_shared(&dir, true);
    assert_eq!(game.arrived_as_started(), None);
    // Ended, or its picture gone.
    let mut ended = Game::new(1, 1, Seat::Shared { profile: None });
    ended.link = Some(link);
    ended.launch = Some(2);
    std::fs::write(&log, &text).unwrap();
    ended.look_shared(&dir, true);
    ended.look_shared(&dir, false);
    assert_eq!(ended.arrived_as_started(), None);
}
