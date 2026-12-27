//! With a computer of the test's own ([`Fake`]): no Unity is started, read or ended, and no real folder is touched.
use super::fake::Fake;
use super::*;

fn project() -> PathBuf {
    PathBuf::from(if cfg!(windows) { r"Z:\Projects\N4N0 sample avatar" } else { "/Projects/N4N0 sample avatar" })
}

/// Looks every 5 s from `t0` up to `seconds`, the fake changed before each by `step`; the verdicts seen.
fn looks(o: &Openings, fake: &Fake, t0: Instant, from: u64, seconds: u64, step: impl Fn(&Fake, u64)) -> Vec<(u64, Verdict)> {
    (from..=seconds)
        .step_by(5)
        .map(|s| {
            step(fake, s);
            (s, o.see(fake, &fake.editors(), &project(), t0 + Duration::from_secs(s)))
        })
        .collect()
}

fn first_stuck(seen: &[(u64, Verdict)]) -> Option<u64> {
    seen.iter().find(|(_, v)| matches!(v, Verdict::Stuck { .. })).map(|(s, _)| *s)
}

/// The owner's case: on the splash, 0 % CPU, no log line. Looks stuck after 90 s of it, not before, naming the very process; a log
/// that is not its own needs 180 s.
#[test]
fn a_silent_splash_looks_stuck_after_its_time_and_not_before() {
    let (o, fake, t0) = (Openings::default(), Fake::with(10, &project(), Face::Splash), Instant::now());
    let seen = looks(&o, &fake, t0, 0, 200, |_, _| {});
    assert!(seen.iter().take_while(|(s, _)| *s < 90).all(|(_, v)| *v == Verdict::Opening { pid: 10, asking: false }), "{seen:?}");
    assert_eq!(first_stuck(&seen), Some(90));
    assert_eq!(seen.last().unwrap().1, Verdict::Stuck { who: fake.who(10), log: Some(PathBuf::from("Editor.log")) });

    let (o, fake) = (Openings::default(), Fake::with(10, &project(), Face::Splash));
    fake.set(10, |l| l.log = None);
    assert_eq!(first_stuck(&looks(&o, &fake, t0, 0, 400, |_, _| {})), Some(180), "several editors share Editor.log");
}

/// A slow honest opening: the compiler under the editor burning CPU, an import reading assets, a log line now and then, each keeps
/// it from looking stuck, and the silence counts again from its end.
#[test]
fn an_opening_that_works_never_looks_stuck() {
    let t0 = Instant::now();
    type Work = fn(&mut Look, u64);
    let works: [(&str, Work); 3] = [
        ("compiling", |l, s| l.cpu_ms = Some(1000 + s * 900)),
        ("importing", |l, s| l.io = Some(s * 5_000_000)),
        ("logging", |l, s| l.log = Some(10 + s / 60)),
    ];
    for (what, work) in works {
        let (o, fake) = (Openings::default(), Fake::with(10, &project(), Face::Splash));
        let seen = looks(&o, &fake, t0, 0, 600, |f, s| f.set(10, |l| work(l, s)));
        assert_eq!(first_stuck(&seen), None, "{what}: {seen:?}");
        let seen = looks(&o, &fake, t0, 600, 800, |_, _| {});
        assert_eq!(first_stuck(&seen), Some(690), "{what}: {seen:?}");
    }
    // A splash that only repaints (a little CPU, Unity Hub's pipe) is silent all the same.
    let (o, fake) = (Openings::default(), Fake::with(10, &project(), Face::Splash));
    let seen = looks(&o, &fake, t0, 0, 120, |f, s| f.set(10, |l| (l.cpu_ms, l.io) = (Some(1000 + s * 10), Some(s * 1000))));
    assert_eq!(first_stuck(&seen), Some(90));
}

/// REVIEW-2 F01: what cannot be read is never silence. No window at all (it used to count as a splash), a log of its own that cannot
/// be read (it used to read as size 0), disk or CPU counters missing, or a process that cannot be told apart from a later one under
/// its number: never "looks stuck", however long. Unity asking the person, an open editor, or a computer that cannot tell: never
/// either.
#[test]
fn what_cannot_be_read_never_looks_stuck() {
    let t0 = Instant::now();
    type Make = fn(&Fake);
    let cases: [(&str, Make); 5] = [
        ("no window at all", |f| f.set(10, |l| l.face = Some(Face::NoWindow))),
        ("its own log unreadable", |f| f.set(10, |l| (l.log, l.log_unreadable) = (None, true))),
        ("no disk counter", |f| f.set(10, |l| l.io = None)),
        ("no CPU counter", |f| f.set(10, |l| l.cpu_ms = None)),
        ("no identity", |f| _ = held(&f.identities).remove(&10)),
    ];
    for (what, make) in cases {
        let (o, fake) = (Openings::default(), Fake::with(10, &project(), Face::Splash));
        make(&fake);
        assert_eq!(first_stuck(&looks(&o, &fake, t0, 0, 1200, |_, _| {})), None, "{what}");
    }
    for (face, want) in [(Face::Asking, Verdict::Opening { pid: 10, asking: true }), (Face::NoWindow, Verdict::Opening { pid: 10, asking: false }), (Face::Open, Verdict::Open { pid: 10 }), (Face::Unknown, Verdict::Open { pid: 10 })] {
        let (o, fake) = (Openings::default(), Fake::with(10, &project(), face));
        let seen = looks(&o, &fake, t0, 0, 1200, |_, _| {});
        assert!(seen.iter().all(|(_, v)| *v == want), "{face:?}: {seen:?}");
    }
    // A question that comes and goes starts the silence again.
    let (o, fake) = (Openings::default(), Fake::with(10, &project(), Face::Splash));
    let seen = looks(&o, &fake, t0, 0, 200, |f, s| f.set(10, |l| l.face = Some(if s == 60 { Face::Asking } else { Face::Splash })));
    assert_eq!(first_stuck(&seen), Some(155));
    let fake = Fake::with(11, Path::new("/Projects/Other"), Face::Splash);
    assert_eq!(Openings::default().see(&fake, &fake.editors(), &project(), t0), Verdict::Closed);
}

/// What the windows of an editor say, from their classes and titles (read only on Windows): no window at all is no splash.
#[test]
fn the_splash_the_editor_window_and_a_question_are_told_apart() {
    let w = |list: &[(&str, &str)]| list.iter().map(|(c, t)| (c.to_string(), t.to_string())).collect::<Vec<_>>();
    use crate::editor::face_of_windows as face;
    assert_eq!(face(&w(&[])), Face::NoWindow, "nothing seen: no splash");
    assert_eq!(face(&w(&[("tooltips_class32", "")])), Face::NoWindow);
    assert_eq!(face(&w(&[("UnitySplashWindow", "")])), Face::Splash);
    assert_eq!(face(&w(&[("UnitySplashWindow", ""), ("Static", "")])), Face::Asking, "a window of its other than the splash");
    assert_eq!(face(&w(&[("UnitySplashWindow", ""), ("tooltips_class32", "")])), Face::Splash);
    assert_eq!(face(&w(&[("UnitySplashWindow", ""), ("#32770", "Enter Safe Mode?")])), Face::Asking);
    assert_eq!(face(&w(&[("UnityContainerWndClass", "N4N0 sample avatar - Main - Windows, Mac, Linux - Unity 2022.3.22f1 <DX11>")])), Face::Open);
    assert_eq!(face(&w(&[("SomeOtherClass", "Avatar - SampleScene - Windows, Mac, Linux - Unity 6000.0.58f2")])), Face::Open, "by its title");
    let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let log = if cfg!(windows) { r"C:\Logs\avatar.log" } else { "/Logs/avatar.log" };
    assert_eq!(crate::editor::own_log(&args(&["Unity", "-projectPath", "X", "-logFile", log])), Some(PathBuf::from(log)));
    assert_eq!(crate::editor::own_log(&args(&["Unity", "-logFile", "-"])), None, "its standard output");
    assert_eq!(crate::editor::own_log(&args(&["Unity", "-projectPath", "X"])), None);
}

/// REVIEW-2 F01: an editor that looks stuck is only shown. Looks, however many and however long, never end anything; only the
/// person's press ([`Openings::end_stuck`]) does, and only that process.
#[test]
fn looking_never_ends_an_editor() {
    let (o, fake, t0) = (Openings::default(), Fake::with(10, &project(), Face::Splash), Instant::now());
    fake.put(20, Path::new("/Projects/Other"), Face::Splash);
    let seen = looks(&o, &fake, t0, 0, 3600, |_, _| {});
    assert!(matches!(seen.last().unwrap().1, Verdict::Stuck { .. }));
    assert!(fake.ended().is_empty(), "nothing ended by looking");
    o.end_stuck(&fake, &project(), &fake.who(10), t0 + Duration::from_secs(3605), Duration::from_secs(1), &|_| {}).unwrap();
    assert_eq!(fake.ended(), [10], "that editor alone");
}

/// REVIEW-2 F01: at the press, everything is checked again. Another process that took the number (another start, another command
/// line), work or a log line since the last look, a window shown, or another project's editor: nothing is ended, and why is said.
#[test]
fn the_press_ends_only_the_very_process_still_stuck() {
    let t0 = Instant::now();
    let stuck = || {
        let (o, fake) = (Openings::default(), Fake::with(10, &project(), Face::Splash));
        let seen = looks(&o, &fake, t0, 0, 100, |_, _| {});
        let Verdict::Stuck { who, .. } = seen.last().unwrap().1.clone() else { panic!("{seen:?}") };
        (o, fake, who)
    };
    let press = |o: &Openings, fake: &Fake, who: &Identity| o.end_stuck(fake, &project(), who, t0 + Duration::from_secs(110), Duration::from_secs(1), &|_| {});

    let (o, fake, who) = stuck();
    held(&fake.identities).get_mut(&10).unwrap().started += 60;
    assert!(press(&o, &fake, &who).unwrap_err().to_string().contains("started again"), "the number reused");
    let (o, fake, who) = stuck();
    held(&fake.identities).get_mut(&10).unwrap().command.push("-batchmode".into());
    assert!(press(&o, &fake, &who).is_err(), "another command line");
    let (o, fake, who) = stuck();
    fake.set(10, |l| l.cpu_ms = Some(60_000));
    assert!(press(&o, &fake, &who).unwrap_err().to_string().contains("working again"), "it worked since");
    let (o, fake, who) = stuck();
    fake.set(10, |l| l.log = Some(11));
    assert!(press(&o, &fake, &who).is_err(), "it logged since");
    let (o, fake, who) = stuck();
    fake.set(10, |l| l.face = Some(Face::Open));
    assert!(press(&o, &fake, &who).is_err(), "its window is up: it may have unsaved work");
    let (o, fake, who) = stuck();
    fake.set(10, |l| l.face = Some(Face::Asking));
    assert!(press(&o, &fake, &who).is_err(), "asking the person");
    let (o, fake, who) = stuck();
    assert!(o.end_stuck(&fake, Path::new("/Projects/Other"), &who, t0 + Duration::from_secs(110), Duration::from_secs(1), &|_| {}).is_err(), "another project");
    assert!(fake.ended().is_empty());
    // Still the same and still silent: that one is ended.
    let (o, fake, who) = stuck();
    press(&o, &fake, &who).unwrap();
    assert_eq!(fake.ended(), [10]);
}

fn block<T>(f: impl std::future::Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap().block_on(f)
}

/// A package change while Unity opens the project waits, says so, and runs once Unity's window is up; in a project already open,
/// or with no Unity, it goes at once. No window at all counts as opening for this (a change waits rather than guess).
#[test]
fn a_change_waits_while_unity_opens_then_runs() {
    let o = Arc::new(Openings::default());
    for face in [Face::Splash, Face::NoWindow] {
        let fake = Arc::new(Fake::with(10, &project(), face));
        let waiting = {
            let (o, fake) = (o.clone(), fake.clone());
            std::thread::spawn(move || block(o.clear_of_opening_every(&*fake, &project(), &Request::new(), Duration::from_millis(10))))
        };
        let began = Instant::now();
        while o.waiting(&project()) != Some(Waiting::ForUnity) {
            assert!(began.elapsed() < Duration::from_secs(10), "the wait is shown");
            std::thread::sleep(Duration::from_millis(10));
        }
        // Long enough for many looks.
        std::thread::sleep(Duration::from_millis(200));
        assert!(!waiting.is_finished(), "{face:?}: still waiting");
        fake.set(10, |l| l.face = Some(Face::Open));
        waiting.join().unwrap().unwrap();
        assert_eq!(o.waiting(&project()), None, "no wait left behind");
    }
    for fake in [Fake::with(10, &project(), Face::Open), Fake::default(), Fake::with(10, &project(), Face::Unknown)] {
        let began = Instant::now();
        // Looked at once: the next look would be a minute later.
        block(o.clear_of_opening_every(&fake, &project(), &Request::new(), Duration::from_secs(60))).unwrap();
        assert!(began.elapsed() < Duration::from_secs(20));
    }
}

/// REVIEW-2 F03: two requests wait on one project at once (a change for Unity, an Open behind the change's gate): Cancel reaches
/// both (the second used to replace the first's cancel, which then could not be reached). Each ends, and nothing is left shown.
#[test]
fn cancel_reaches_every_wait_of_the_project() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("vcc");
    let o = Arc::new(Openings::default());
    let fake = Arc::new(Fake::with(10, &project(), Face::Splash));
    let change = {
        let (o, fake) = (o.clone(), fake.clone());
        std::thread::spawn(move || block(o.clear_of_opening(&*fake, &project(), &Request::new())))
    };
    while o.waiting(&project()).is_none() {
        std::thread::sleep(Duration::from_millis(10));
    }
    let gate = try_gate(&root, &project()).unwrap().expect("free");
    let open = {
        let (o, root) = (o.clone(), root.clone());
        std::thread::spawn(move || o.wait_for_change(&root, &project(), &Request::new(), Duration::from_millis(20)))
    };
    while held(&o.waits).get(&key(&project())).map_or(0, Vec::len) < 2 {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(o.waiting(&project()), Some(Waiting::ForUnity), "what the person can act on first");
    o.cancel(&project());
    assert!(open.join().unwrap().unwrap_err().to_string().contains("Unity was not opened"));
    assert!(change.join().unwrap().unwrap_err().to_string().contains("not changed"));
    assert_eq!(o.waiting(&project()), None);
    drop(gate);
}

/// REVIEW-2 F03: one deadline a request, looked at before what is waited for: a waiter that wakes after it does not go on, even if
/// what it waited for is over (it used to). A cancel set by its owner (a bridge job) ends it; a request already cancelled or out of
/// time is refused before it waits at all.
#[test]
fn a_request_has_one_deadline_and_one_cancel() {
    let o = Arc::new(Openings::default());
    let fake = Arc::new(Fake::with(10, &project(), Face::Splash));
    let request = Request { cancel: Arc::default(), deadline: Instant::now() + Duration::from_millis(300) };
    let waiting = {
        let (o, fake, request) = (o.clone(), fake.clone(), request.clone());
        std::thread::spawn(move || block(o.clear_of_opening(&*fake, &project(), &request)))
    };
    std::thread::sleep(Duration::from_millis(500));
    fake.set(10, |l| l.face = Some(Face::Open));
    assert!(waiting.join().unwrap().unwrap_err().to_string().contains("still opening"), "past its deadline when it woke");
    // The same request, in a later wait: still out of time, at once.
    assert!(block(o.clear_of_opening(&*fake, &project(), &request)).is_err());

    let fake = Arc::new(Fake::with(10, &project(), Face::Splash));
    let job = Arc::new(AtomicBool::new(false));
    let waiting = {
        let (o, fake, request) = (o.clone(), fake.clone(), Request::with_cancel(job.clone()));
        std::thread::spawn(move || block(o.clear_of_opening(&*fake, &project(), &request)))
    };
    while o.waiting(&project()).is_none() {
        std::thread::sleep(Duration::from_millis(10));
    }
    job.store(true, Ordering::Relaxed);
    assert!(waiting.join().unwrap().unwrap_err().to_string().contains("not changed"));
    assert!(Request::with_cancel(job).go_on(Waiting::ForUnity).is_err(), "cancelled before the change itself");
}

/// Open in Unity pressed while a package change of the project holds its gate waits for it, says so, and goes on once it ended. A
/// change waits for an Open that holds the gate the same way. Other projects are not held.
#[test]
fn open_waits_for_a_change_and_a_change_for_an_open() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("vcc");
    let o = Arc::new(Openings::default());
    let change = try_gate(&root, &project()).unwrap().expect("free");
    assert!(try_gate(&root, &project()).unwrap().is_none(), "held");
    assert!(try_gate(&root, Path::new("/Projects/Other")).unwrap().is_some(), "another project's");
    let open = {
        let (o, root) = (o.clone(), root.clone());
        std::thread::spawn(move || o.wait_for_change(&root, &project(), &Request::new(), Duration::from_millis(20)))
    };
    while o.waiting(&project()) != Some(Waiting::ForChange) {
        std::thread::sleep(Duration::from_millis(10));
    }
    std::thread::sleep(Duration::from_millis(200));
    assert!(!open.is_finished());
    drop(change);
    open.join().unwrap().unwrap();
    assert_eq!(o.waiting(&project()), None);

    let opening = try_gate(&root, &project()).unwrap().expect("free");
    let next = {
        let (o, root) = (o.clone(), root.clone());
        std::thread::spawn(move || block(o.gate_for_change(&root, &project(), &Request::new())).map(|_| ()))
    };
    std::thread::sleep(Duration::from_millis(400));
    assert!(!next.is_finished());
    drop(opening);
    next.join().unwrap().unwrap();
}
