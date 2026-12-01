//! With a computer of the test's own ([`Fake`]): no Unity is started, read or ended, and no real folder is touched.
use super::*;

/// Editors as a test sets them, and the processes it was asked to end.
#[derive(Default)]
struct Fake {
    editors: Mutex<Vec<Editor>>,
    looks: Mutex<HashMap<u32, Look>>,
    ended: Mutex<Vec<u32>>,
}

impl Fake {
    fn with(pid: u32, project: &Path, face: Face) -> Self {
        let fake = Fake::default();
        fake.put(pid, project, face);
        fake
    }
    fn put(&self, pid: u32, project: &Path, face: Face) {
        held(&self.editors).push(Editor { pid, project: project.to_path_buf(), title: None, asking: false });
        held(&self.looks).insert(pid, Look { face: Some(face), cpu_ms: Some(1000), io: Some(0), log: Some(10), log_path: Some(PathBuf::from("Editor.log")) });
    }
    fn set(&self, pid: u32, f: impl FnOnce(&mut Look)) {
        f(held(&self.looks).get_mut(&pid).unwrap());
    }
    fn ended(&self) -> Vec<u32> {
        held(&self.ended).clone()
    }
}

impl System for Fake {
    fn editors(&self) -> Vec<Editor> {
        held(&self.editors).clone()
    }
    fn locked(&self, _: &Path) -> bool {
        false
    }
    fn look(&self, pid: u32, _: &[Editor]) -> Look {
        held(&self.looks).get(&pid).cloned().unwrap_or_default()
    }
    fn end_tree(&self, pid: u32) -> anyhow::Result<()> {
        held(&self.ended).push(pid);
        held(&self.editors).retain(|e| e.pid != pid);
        Ok(())
    }
}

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

/// The owner's case: on the splash, 0 % CPU, no log line. Stuck after 90 s of it, not before; a log that is not its own needs 180 s.
#[test]
fn a_silent_splash_is_stuck_after_its_time_and_not_before() {
    let (o, fake, t0) = (Openings::default(), Fake::with(10, &project(), Face::Splash), Instant::now());
    let seen = looks(&o, &fake, t0, 0, 200, |_, _| {});
    assert!(seen.iter().take_while(|(s, _)| *s < 90).all(|(_, v)| *v == Verdict::Opening { pid: 10, asking: false }), "{seen:?}");
    assert_eq!(first_stuck(&seen), Some(90));
    assert_eq!(seen.last().unwrap().1, Verdict::Stuck { pid: 10, again: false, log: Some(PathBuf::from("Editor.log")) });

    let (o, fake) = (Openings::default(), Fake::with(10, &project(), Face::Splash));
    fake.set(10, |l| l.log = None);
    assert_eq!(first_stuck(&looks(&o, &fake, t0, 0, 400, |_, _| {})), Some(180), "several editors share Editor.log");
}

/// A slow honest opening: the compiler under the editor burning CPU, an import reading assets, a log line now and then, each keeps
/// it from being stuck, and the silence counts again from its end.
#[test]
fn an_opening_that_works_is_never_stuck() {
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
        // It stops working at 600 s: stuck 90 s later.
        let seen = looks(&o, &fake, t0, 600, 800, |_, _| {});
        assert_eq!(first_stuck(&seen), Some(690), "{what}: {seen:?}");
    }
    // A splash that only repaints (a little CPU, Unity Hub's pipe) is silent all the same.
    let (o, fake) = (Openings::default(), Fake::with(10, &project(), Face::Splash));
    let seen = looks(&o, &fake, t0, 0, 120, |f, s| f.set(10, |l| (l.cpu_ms, l.io) = (Some(1000 + s * 10), Some(s * 1000))));
    assert_eq!(first_stuck(&seen), Some(90));
}

/// Unity asking the person (Safe Mode, another version, a licence) is waiting for them, never stuck however long; an editor
/// whose window is up is open; a computer that cannot tell (the Mac, Linux) or a CPU that cannot be read never says stuck.
#[test]
fn a_question_an_open_editor_and_what_cannot_be_told_are_never_stuck() {
    let t0 = Instant::now();
    for (face, want) in [(Face::Asking, Verdict::Opening { pid: 10, asking: true }), (Face::Open, Verdict::Open { pid: 10 }), (Face::Unknown, Verdict::Open { pid: 10 })] {
        let (o, fake) = (Openings::default(), Fake::with(10, &project(), face));
        let seen = looks(&o, &fake, t0, 0, 1200, |_, _| {});
        assert!(seen.iter().all(|(_, v)| *v == want), "{face:?}: {seen:?}");
    }
    let (o, fake) = (Openings::default(), Fake::with(10, &project(), Face::Splash));
    fake.set(10, |l| l.cpu_ms = None);
    assert_eq!(first_stuck(&looks(&o, &fake, t0, 0, 1200, |_, _| {})), None);
    // A question that comes and goes starts the silence again.
    let (o, fake) = (Openings::default(), Fake::with(10, &project(), Face::Splash));
    let seen = looks(&o, &fake, t0, 0, 200, |f, s| f.set(10, |l| l.face = Some(if s == 60 { Face::Asking } else { Face::Splash })));
    assert_eq!(first_stuck(&seen), Some(155));
    // No editor: closed. Another project's editor is not this one's.
    let fake = Fake::with(11, Path::new("/Projects/Other"), Face::Splash);
    assert_eq!(Openings::default().see(&fake, &fake.editors(), &project(), t0), Verdict::Closed);
}

/// What the windows of an editor say, from their classes and titles (read only on Windows).
#[test]
fn the_splash_the_editor_window_and_a_question_are_told_apart() {
    let w = |list: &[(&str, &str)]| list.iter().map(|(c, t)| (c.to_string(), t.to_string())).collect::<Vec<_>>();
    use crate::editor::face_of_windows as face;
    assert_eq!(face(&w(&[])), Face::Splash, "nothing yet");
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

/// Opened by this app and stuck: closed (that editor alone, by its number) and opened again by itself, said once. Stuck again on
/// the next start: left for the person, with its log, and nothing more is ended.
#[test]
fn the_automatic_fix_is_made_once_then_left_to_the_person() {
    let (o, fake, t0) = (Openings::default(), Fake::with(10, &project(), Face::Splash), Instant::now());
    // Another project's editor, stuck too: never ended for this one.
    let other = PathBuf::from("/Projects/Other");
    fake.put(20, &other, Face::Splash);
    o.launched(&project(), 10);
    let at = |s: u64| t0 + Duration::from_secs(s);
    for s in (0..90).step_by(5) {
        assert_eq!(o.after_launch(&fake, &project(), "N4N0 sample avatar", 10, at(s)), Next::Watch, "{s}");
    }
    assert_eq!(o.after_launch(&fake, &project(), "N4N0 sample avatar", 10, at(90)), Next::Reopen);
    assert_eq!(fake.ended(), [10]);
    let notices = o.notices();
    assert_eq!(notices.len(), 1);
    assert!(notices[0].words.contains("N4N0 sample avatar") && notices[0].project == project(), "{notices:?}");
    assert!(o.notices().is_empty(), "said once");

    // The next start, stuck as well.
    fake.put(11, &project(), Face::Splash);
    o.launched(&project(), 11);
    for s in (100..300).step_by(5) {
        let next = o.after_launch(&fake, &project(), "N4N0 sample avatar", 11, at(s));
        assert_ne!(next, Next::Reopen, "{s}: no loop");
        if next == Next::Done {
            break;
        }
    }
    assert_eq!(fake.ended(), [10], "nothing more ended");
    assert!(o.notices().is_empty());
    assert!(matches!(o.see(&fake, &fake.editors(), &project(), at(400)), Verdict::Stuck { pid: 11, again: true, log: Some(_) }));
    // A new press of Open (not a fix) is a new opening: its first start is fixed by itself again.
    o.launched(&project(), 11);
    assert!(matches!(o.see(&fake, &fake.editors(), &project(), at(405)), Verdict::Stuck { again: false, .. }));
}

/// An editor this app did not start (Unity Hub's) is never closed by itself: the panel shows it stuck, and its button closes it.
#[test]
fn an_editor_started_elsewhere_is_only_closed_by_the_person() {
    let (o, fake, t0) = (Openings::default(), Fake::with(10, &project(), Face::Splash), Instant::now());
    assert_eq!(o.after_launch(&fake, &project(), "N4N0 sample avatar", 10, t0), Next::Done);
    let seen = looks(&o, &fake, t0, 0, 120, |_, _| {});
    assert!(fake.ended().is_empty());
    assert!(matches!(seen.last().unwrap().1, Verdict::Stuck { pid: 10, again: false, .. }));
    o.end_stuck(&fake, &project(), 10, Duration::from_secs(1), &|_| {}).unwrap();
    assert_eq!(fake.ended(), [10]);
    // The project opened again by that press is the second try: stuck once more, it is not closed by itself.
    fake.put(12, &project(), Face::Splash);
    o.launched(&project(), 12);
    let seen = looks(&o, &fake, t0, 200, 400, |_, _| {});
    assert!(matches!(seen.last().unwrap().1, Verdict::Stuck { pid: 12, again: true, .. }));
}

/// Only an editor still on its splash, of that project, under that number, is ended: never one whose window is up (it may have
/// unsaved work), nor another project's.
#[test]
fn an_open_editor_or_another_projects_is_never_ended() {
    let fake = Fake::with(10, &project(), Face::Open);
    fake.put(20, Path::new("/Projects/Other"), Face::Splash);
    let o = Openings::default();
    assert!(o.end_stuck(&fake, &project(), 10, Duration::from_secs(1), &|_| {}).is_err(), "its window is up");
    assert!(o.end_stuck(&fake, &project(), 20, Duration::from_secs(1), &|_| {}).is_err(), "another project's");
    fake.set(10, |l| l.face = Some(Face::Asking));
    assert!(o.end_stuck(&fake, &project(), 10, Duration::from_secs(1), &|_| {}).is_err(), "asking the person");
    assert!(fake.ended().is_empty());
}

fn block<T>(f: impl std::future::Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap().block_on(f)
}

/// A package change while Unity opens the project waits, says so, and runs once Unity's window is up; in a project already open,
/// or with no Unity, it goes at once.
#[test]
fn a_change_waits_while_unity_opens_then_runs() {
    let o = Arc::new(Openings::default());
    let fake = Arc::new(Fake::with(10, &project(), Face::Splash));
    let waiting = {
        let (o, fake) = (o.clone(), fake.clone());
        std::thread::spawn(move || block(o.clear_of_opening(&*fake, &project(), Duration::from_secs(60))))
    };
    let began = Instant::now();
    while o.waiting(&project()) != Some(Waiting::ForUnity) {
        assert!(began.elapsed() < Duration::from_secs(10), "the wait is shown");
        std::thread::sleep(Duration::from_millis(10));
    }
    std::thread::sleep(Duration::from_millis(1500));
    assert!(!waiting.is_finished(), "still waiting while the splash shows");
    fake.set(10, |l| l.face = Some(Face::Open));
    waiting.join().unwrap().unwrap();
    assert_eq!(o.waiting(&project()), None, "no wait left behind");

    // Open already, or closed: at once, nothing shown.
    for fake in [Fake::with(10, &project(), Face::Open), Fake::default(), Fake::with(10, &project(), Face::Unknown)] {
        let began = Instant::now();
        block(o.clear_of_opening(&fake, &project(), Duration::from_secs(60))).unwrap();
        assert!(began.elapsed() < Duration::from_millis(500));
    }
    // The editor gone (closed, or ended by Close Unity and open again): the change goes on.
    let fake = Arc::new(Fake::with(10, &project(), Face::Splash));
    let waiting = {
        let (o, fake) = (o.clone(), fake.clone());
        std::thread::spawn(move || block(o.clear_of_opening(&*fake, &project(), Duration::from_secs(60))))
    };
    std::thread::sleep(Duration::from_millis(300));
    fake.end_tree(10).unwrap();
    waiting.join().unwrap().unwrap();
}

/// Cancel ends the wait, and the change is not made; so does a wait that lasts too long.
#[test]
fn a_waiting_change_can_be_cancelled() {
    let o = Arc::new(Openings::default());
    let fake = Arc::new(Fake::with(10, &project(), Face::Splash));
    let waiting = {
        let (o, fake) = (o.clone(), fake.clone());
        std::thread::spawn(move || block(o.clear_of_opening(&*fake, &project(), Duration::from_secs(60))))
    };
    while o.waiting(&project()).is_none() {
        std::thread::sleep(Duration::from_millis(10));
    }
    o.cancel(&project());
    let said = waiting.join().unwrap().unwrap_err().to_string();
    assert!(said.contains("not changed"), "{said}");
    assert_eq!(o.waiting(&project()), None);
    let said = block(o.clear_of_opening(&*fake, &project(), Duration::from_millis(10))).unwrap_err().to_string();
    assert!(said.contains("still opening"), "{said}");
}

/// Open in Unity pressed while a package change of the project holds its gate waits for it, says so, and goes on once it ended;
/// cancelled, Unity is not opened. A change waits for an Open that holds the gate the same way. Other projects are not held.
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
        std::thread::spawn(move || o.wait_for_change(&root, &project(), Duration::from_secs(60), Duration::from_millis(20)))
    };
    while o.waiting(&project()) != Some(Waiting::ForChange) {
        std::thread::sleep(Duration::from_millis(10));
    }
    std::thread::sleep(Duration::from_millis(200));
    assert!(!open.is_finished());
    drop(change);
    open.join().unwrap().unwrap();
    assert_eq!(o.waiting(&project()), None);

    // Cancelled.
    let change = try_gate(&root, &project()).unwrap().expect("free");
    let open = {
        let (o, root) = (o.clone(), root.clone());
        std::thread::spawn(move || o.wait_for_change(&root, &project(), Duration::from_secs(60), Duration::from_millis(20)))
    };
    while o.waiting(&project()).is_none() {
        std::thread::sleep(Duration::from_millis(10));
    }
    o.cancel(&project());
    assert!(open.join().unwrap().unwrap_err().to_string().contains("Unity was not opened"));
    drop(change);

    // A change behind an Open starting Unity.
    let opening = try_gate(&root, &project()).unwrap().expect("free");
    let next = {
        let (o, root) = (o.clone(), root.clone());
        std::thread::spawn(move || block(o.gate_for_change(&root, &project(), Duration::from_secs(60))).map(|_| ()))
    };
    std::thread::sleep(Duration::from_millis(400));
    assert!(!next.is_finished());
    drop(opening);
    next.join().unwrap().unwrap();
}
