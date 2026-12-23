use super::fixtures::{row, rows, DEVICES, SCENES};
use super::words::{self, Act, Around, Said, Tone};
use super::*;
use crate::state::Snapshot as AppState;
use egui::{pos2, vec2, Event, PointerButton, RawInput, Rect};
use orbiters_project_sync::Exclusions;

thread_local! {
    /// What the presses of this thread's test sent to the service.
    pub(super) static SENT: std::cell::RefCell<Vec<Command>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn sent() -> Vec<Command> {
    SENT.with(|s| std::mem::take(&mut *s.borrow_mut()))
}

fn local(name: &str) -> Project {
    Project { path: PathBuf::from(format!("/P/{name}")), name: name.into(), registered: true, ..Default::default() }
}

fn snapshot(projects: Vec<Row>, holders: &[(&str, &[&str])]) -> Snapshot {
    Snapshot { projects, holders: holders.iter().map(|(id, who)| (id.to_string(), who.iter().map(|w| w.to_string()).collect())).collect(), ..Default::default() }
}

fn ids(lists: &Lists) -> Vec<&str> {
    lists.remote.iter().map(|r| r.id.as_str()).collect()
}

/// A project that is here and on two other computers is this computer's one card, with a line for each of them; one that is
/// only elsewhere is one card however many computers have it.
#[test]
fn a_project_is_one_card() {
    let here = |device: &str| Row { destination: Some("/P/Mine".into()), following: true, state: RowState::Following, ..row("mine", device, "Mine there") };
    let away = |device: &str, online| Row { online, ..row("theirs", device, "Theirs") };
    let made = snapshot(
        vec![here("desk"), here("laptop"), away("laptop", false), away("desk", true)],
        &[("mine", &["this", "desk", "laptop"]), ("theirs", &["desk", "laptop"])],
    );
    let lists = merge(&made, &[local("Mine"), local("Other")], "this", &[]);
    assert_eq!(ids(&lists), ["theirs"]);
    assert_eq!(lists.remote[0].devices, ["desk", "laptop"], "from the one that is on");
    let links = &lists.links[Path::new("/P/Mine")];
    assert_eq!(links.iter().map(|l| l.row.key.device.as_str()).collect::<Vec<_>>(), ["desk", "laptop"]);
    assert!(!lists.links.contains_key(Path::new("/P/Other")));
}

/// A project held here in a folder the scan has not named (renamed, or not looked at yet) is never offered as if it were not here;
/// one whose folder is gone from here is offered again; one gone from the only computer that had it is no card at all.
#[test]
fn what_is_here_is_never_offered_twice() {
    let moved = Row { destination: Some("/P/Before".into()), state: RowState::Stopped, ..row("moved", "desk", "Before") };
    let lost = Row { destination: Some("/P/Lost".into()), state: RowState::Error(Reason::Missing), ..row("lost", "desk", "Lost") };
    let gone = Row { state: RowState::Error(Reason::Missing), ..row("gone", "desk", "Gone") };
    let made = snapshot(vec![moved, lost, gone], &[("moved", &["this", "desk"]), ("lost", &["desk"]), ("gone", &[])]);
    let lists = merge(&made, &[local("After")], "this", &[]);
    assert_eq!(ids(&lists), ["lost"]);
    let said = words::said(&lists.remote[0].row, &around("Desk PC", false));
    assert_eq!(said.acts.iter().map(|a| a.2.clone()).collect::<Vec<_>>(), [Act::Get]);
}

/// The two versions of a project changed on both computers are two cards of this computer, each saying which it is.
#[test]
fn both_versions_say_which_is_which() {
    let both = Row { destination: Some("/P/Mine".into()), conflict: Some("/P/Mine (conflict)".into()), state: RowState::Conflict, ..row("mine", "desk", "Mine") };
    let made = snapshot(vec![both], &[("mine", &["this", "desk"])]);
    let lists = merge(&made, &[local("Mine"), local("Mine (conflict)")], "this", &[]);
    assert!(lists.remote.is_empty());
    let own = &lists.links[Path::new("/P/Mine")][0];
    let other = &lists.links[Path::new("/P/Mine (conflict)")][0];
    assert!(!own.sibling && other.sibling);
    let say = |l: &Link| words::said(&l.row, &Around { sibling: l.sibling, ..around("Desk PC", true) });
    assert!(say(own).words.contains("Mine (conflict)") && say(own).words.starts_with("This one is yours"));
    assert!(say(other).words.contains("“Mine”"));
    assert!(say(own).acts.iter().any(|a| a.2 == Act::Show("/P/Mine (conflict)".into())));
    assert!(say(other).acts.iter().any(|a| a.2 == Act::Show("/P/Mine".into())));
}

/// Cards that are on screen keep their places when newer ones arrive: those come after them.
#[test]
fn what_arrives_comes_after_what_is_there() {
    let one = |id: &str, modified| Row { modified, ..row(id, "desk", id) };
    let first = merge(&snapshot(vec![one("a", 5), one("b", 9)], &[]), &[], "this", &[]);
    assert_eq!(ids(&first), ["b", "a"], "the newest first");
    let order: Vec<String> = first.remote.iter().map(|r| r.id.clone()).collect();
    let later = merge(&snapshot(vec![one("a", 50), one("c", 99), one("b", 9), one("d", 98)], &[]), &[], "this", &order);
    assert_eq!(ids(&later), ["b", "a", "c", "d"]);
}

fn around(device: &str, here: bool) -> Around<'_> {
    Around { device, here, sibling: false, playing: false, unity: false, paused: false }
}

fn every_state() -> Vec<RowState> {
    let mut states = vec![
        RowState::Available,
        RowState::Waiting,
        RowState::Copying { bytes: 1, total: 4 },
        RowState::Restoring,
        RowState::Following,
        RowState::Stopped,
        RowState::Conflict,
        RowState::RestoreChoice,
        RowState::Confirm { revision: [3; 32], removed: 30, replaced: 4, files: 60 },
    ];
    use Reason::*;
    states.extend(
        [
            Missing, UnityOpen, Changed, Name, Collision, Link, Package, Restore, Registration, SizeUnknown, SpaceUnknown, NoSpace, TooLarge, Invalid, Disk, Offline, Paused, Recovery, BackupFull,
            Update, PackageConflict, Busy, SavedBeside,
        ]
        .map(RowState::Error),
    );
    states
}

/// No dead end: every state says something, with at most two actions; what waits for the person or went wrong has an action, or
/// says that it goes on by itself.
#[test]
fn every_state_has_a_way_on() {
    for here in [false, true] {
        for state in every_state() {
            let row = Row { state: state.clone(), destination: here.then(|| "/P/Mine".into()), conflict: here.then(|| "/P/Two".into()), ..row("p", "desk", "Mine") };
            let said: Said = words::said(&row, &around("Desk PC", here));
            assert!(!said.title.is_empty() && said.acts.len() <= 2, "{state:?} {said:?}");
            assert!(!said.title.contains('{') && !said.words.contains('{'), "{said:?}");
            if said.tone == Tone::Asks {
                assert!(!said.acts.is_empty(), "{state:?} asks and offers nothing");
            }
            if said.tone == Tone::Wrong {
                assert!(!said.acts.is_empty() || said.words.contains("by itself"), "{state:?} {said:?}");
            }
            let plain = format!("{} {}", said.title, said.words).to_lowercase();
            for word in ["sync", "revision", "manifest", "conflict", "peer", "hash"] {
                assert!(!plain.contains(word), "{state:?} says {word}: {plain}");
            }
        }
    }
}

/// The answers of each question are the engine's commands for it.
#[test]
fn the_answers_are_the_right_commands() {
    let acts = |state: RowState| {
        let row = Row { state, destination: Some("/P/Mine".into()), conflict: Some("/P/Two".into()), ..row("p", "desk", "Mine") };
        words::said(&row, &around("Desk PC", true)).acts.into_iter().filter_map(|a| a.2.command(row.key.clone())).collect::<Vec<_>>()
    };
    let key = || Key { device: "desk".into(), id: "p".into() };
    assert_eq!(acts(RowState::Conflict), [Command::KeepBoth(key())]);
    assert_eq!(acts(RowState::RestoreChoice), [Command::TakeCurrent(key()), Command::PublishRestored(key())]);
    assert_eq!(acts(RowState::Confirm { revision: [3; 32], removed: 1, replaced: 1, files: 2 }), [Command::Approve(key(), [3; 32]), Command::Stop(key())]);
    assert_eq!(acts(RowState::Error(Reason::SavedBeside)), [Command::Follow(key(), true)]);
    assert_eq!(acts(RowState::Error(Reason::Restore)), [Command::Get(key())]);
}

/// Get it here is off, with why, without a known size, a known free space, or enough of it.
#[test]
fn no_copy_starts_without_its_size_and_its_room() {
    let gb = 1024 * 1024 * 1024;
    let sized = Row { bytes: Some(4 * gb), ..row("p", "desk", "Mine") };
    assert_eq!(words::refused(&sized, Some(Some(5 * gb))), None);
    assert!(words::refused(&sized, Some(Some(5 * gb - 1))).unwrap().contains("Not enough space"));
    assert!(words::refused(&sized, Some(None)).is_some());
    assert!(words::refused(&sized, None).is_some());
    assert!(words::refused(&Row { bytes: None, ..sized }, Some(Some(900 * gb))).is_some());
}

/// What stays behind names only what the project has.
#[test]
fn only_what_is_there_stays_behind() {
    assert!(!words::stays(&Exclusions::default(), "Desk PC").contains("Desk PC"));
    let some = words::stays(&Exclusions { git: true, logs: true, ..Default::default() }, "Desk PC");
    assert!(some.contains("Git history, logs") && !some.contains("node_modules"), "{some}");
}

struct Harness {
    ctx: egui::Context,
    state: PageState,
    toasts: orbiters_ui::toast::Toasts,
    ctl: crate::backend::Ctl,
    snap: AppState,
    frame: u32,
    size: egui::Vec2,
}

impl Harness {
    fn new(name: &str) -> Self {
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        let mut state = PageState::default();
        state.stage(&ctx, name);
        let mut snap = AppState::new(orbiters_core::settings::Settings::default());
        snap.devices.devices = DEVICES.iter().map(|(id, name)| crate::devices::Shown { id: id.to_string(), name: name.to_string(), ..Default::default() }).collect();
        snap.devices.this_id = "this".into();
        snap.devices.projects = Some(rows(name));
        let mut h = Self { ctx, state, toasts: Default::default(), ctl: Arc::new(crate::screenshot::Still), snap, frame: 0, size: vec2(1280.0, 800.0) };
        sent();
        h.frames(90);
        h
    }
    fn run(&mut self, events: Vec<Event>) {
        let input = RawInput { time: Some(f64::from(self.frame) / 60.0), screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), self.size)), events, ..Default::default() };
        self.frame += 1;
        let (state, toasts, ctl, snap) = (&mut self.state, &mut self.toasts, &self.ctl, &self.snap);
        let mut output = self.ctx.run_ui(input, |ui| {
            let mut cx = Cx { ctl, snap, toasts, entered: 0.0, visit: 1, windowed: true, gpu: None, top: 0.0, go: None };
            crate::pages::projects::show(ui, &mut cx, state);
        });
        output.textures_delta.clear();
    }
    fn frames(&mut self, n: u32) {
        (0..n).for_each(|_| self.run(vec![]));
    }
    fn press(&mut self, anchor: &str) {
        let at = self.state.anchors.get(anchor).copied().unwrap_or_else(|| panic!("no {anchor}")).center();
        self.run(vec![Event::PointerMoved(at)]);
        for pressed in [true, false] {
            self.run(vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() }]);
        }
        self.frames(2);
    }
    fn has(&self, anchor: &str) -> bool {
        self.state.anchors.contains_key(anchor)
    }
}

/// A card of another computer opens its panel, whose one action gets it here; once it is here, the panel is the project's own.
#[test]
fn a_project_is_got_from_its_panel_and_stays_open() {
    let mut h = Harness::new("projects-elsewhere");
    assert_eq!(h.state.elsewhere.shown("", false).len(), 2);
    h.press("elsewhere-card-0");
    assert_eq!(h.state.elsewhere.selected.as_deref(), Some("festival"));
    assert!(h.state.selected.is_none());
    h.press("elsewhere-get");
    let key = Key { device: "desk".into(), id: "festival".into() };
    assert_eq!(sent(), [Command::Get(key.clone())]);
    h.press("elsewhere-get");
    assert!(sent().is_empty(), "one press, one copy");

    let projects = &mut h.snap.devices.projects.as_mut().unwrap().projects;
    projects.iter_mut().find(|p| p.key == key).unwrap().state = RowState::Copying { bytes: 1, total: 2 };
    h.frames(30);
    assert!(h.has("elsewhere-state"));
    h.press("elsewhere-state-0");
    assert_eq!(sent(), [Command::Stop(key.clone())]);

    let path = PathBuf::from("/P/Festival outfits");
    let row = h.snap.devices.projects.as_mut().unwrap().projects.iter_mut().find(|p| p.key == key).unwrap();
    (row.state, row.following, row.destination) = (RowState::Following, true, Some(path.clone()));
    h.state.scan.projects.push(Project { path: path.clone(), name: "Festival outfits".into(), registered: true, ..Default::default() });
    h.frames(30);
    assert_eq!(h.state.selected.as_ref(), Some(&path));
    assert!(h.state.elsewhere.selected.is_none() && h.state.elsewhere.remote("festival").is_none());
}

/// What this computer has stays where it is when the other computers' projects arrive, and they are searched, counted and hidden
/// as the page's own are.
#[test]
fn arriving_cards_move_nothing_of_this_computer() {
    let mut h = Harness::new("projects-elsewhere");
    let all = h.snap.devices.projects.take();
    h.frames(60);
    let cards = |h: &Harness| (0..3).map(|i| h.state.anchors[&format!("card-{i}")]).collect::<Vec<_>>();
    let before = cards(&h);
    assert!(h.state.elsewhere.lists.remote.is_empty());
    h.snap.devices.projects = all;
    h.frames(60);
    assert_eq!(cards(&h), before);
    assert_eq!(h.state.elsewhere.counts(), (2, 1));
    assert_eq!(h.state.elsewhere.shown("", true).len(), 3);
    assert_eq!(h.state.elsewhere.shown("winter", false).len(), 1);
    assert_eq!(h.state.elsewhere.shown("experiments", false).len(), 0, "hidden there");
}

/// Scrolled down to what comes after them, the row in view stays where it is on screen while cards arrive above it.
#[test]
fn the_row_in_view_stays_while_cards_arrive_above_it() {
    let mut h = Harness::new("projects-elsewhere");
    let all = h.snap.devices.projects.take();
    h.size = vec2(1000.0, 500.0);
    h.frames(60);
    h.state.scroll_gallery = Some(430.0);
    h.frames(30);
    h.state.scroll_gallery = None;
    h.frames(5);
    let (path, _) = h.state.scroll_anchor.clone().expect("a row in view");
    let at = |h: &Harness| h.state.row_places.iter().find(|(p, _)| *p == path).expect("still a row").1.top();
    let before = at(&h);
    h.snap.devices.projects = all;
    h.frames(5);
    assert!((at(&h) - before).abs() < 1.0, "{} then {}", before, at(&h));
}

/// The switch of a project that is here stops and starts keeping it the same.
#[test]
fn the_switch_follows_and_stops() {
    let key = Key { device: "desk".into(), id: "main".into() };
    let mut h = Harness::new("projects-elsewhere-same");
    h.press("elsewhere-follow-0-switch");
    assert_eq!(sent(), [Command::Follow(key.clone(), false)]);
    let mut h = Harness::new("projects-elsewhere-paused");
    h.press("elsewhere-follow-0-switch");
    assert_eq!(sent(), [Command::Follow(key, true)]);
}

/// Nothing of it without another computer, without sharing, or without the account's device sync.
#[test]
fn nothing_shows_without_another_computer() {
    let gone = |change: &dyn Fn(&mut AppState)| {
        let mut h = Harness::new("projects-elsewhere-same");
        assert!(h.has("elsewhere-follow-0"));
        change(&mut h.snap);
        h.frames(2);
        h.state.anchors.clear();
        h.frames(3);
        assert!(!h.state.anchors.keys().any(|k| k.starts_with("elsewhere")), "{:?}", h.state.anchors.keys().collect::<Vec<_>>());
        assert_eq!(h.state.elsewhere.counts(), (0, 0));
    };
    gone(&|s| s.devices.devices.clear());
    gone(&|s| s.devices.projects = None);
    gone(&|s| s.settings.devices.share_projects = false);
}

/// Every scene draws, wide and at the window's smallest size.
#[test]
fn every_scene_draws() {
    for name in SCENES {
        let mut h = Harness::new(name);
        h.size = vec2(1040.0, 700.0);
        h.frames(30);
    }
}
