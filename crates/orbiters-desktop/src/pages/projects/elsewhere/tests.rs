use super::fixtures::{row, rows, DEVICES};
use super::words::{self, Act, Around, Said, Tone};
use super::*;
use crate::state::Snapshot as AppState;
use egui::{pos2, vec2, Event, PointerButton, RawInput, Rect};
use orbiters_project_sync::{Counts, Exclusions};

thread_local! {
    /// The sharp pictures it asked for.
    pub(super) static WANTED: std::cell::RefCell<Vec<Vec<[u8; 32]>>> = const { std::cell::RefCell::new(Vec::new()) };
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
    let local = projects.iter().filter_map(|r| Some((r.key.id.clone(), r.destination.clone()?))).collect();
    Snapshot { projects, local, holders: holders.iter().map(|(id, who)| (id.to_string(), who.iter().map(|w| w.to_string()).collect())).collect(), ..Default::default() }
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
    assert_eq!(said.acts.iter().map(|a| a.act.clone()).collect::<Vec<_>>(), [Act::Get]);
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
    assert_eq!((own.kind, other.kind), (LinkKind::Same, LinkKind::Sibling));
    let say = |l: &Link| words::said(&l.row, &Around { sibling: l.kind == LinkKind::Sibling, ..around("Desk PC", true) });
    assert!(say(own).words.contains("Mine (conflict)") && say(own).words.starts_with("This one is yours"));
    assert!(say(other).words.contains("“Mine”"));
    assert!(say(own).acts.iter().any(|a| a.act == Act::Show("/P/Mine (conflict)".into())));
    assert!(say(other).acts.iter().any(|a| a.act == Act::Show("/P/Mine".into())));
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
    Around { device, this: "this", here, twin: None, sibling: false, later: false, playing: false, unity: false, paused: false }
}

fn confirm() -> RowState {
    let count = |removed, replaced, files| Counts { removed, replaced, files };
    RowState::Confirm { revision: [3; 32], removed: 30, replaced: 4, files: 60, assets: count(3, 1, 20), settings: count(1, 0, 4), packages: count(26, 3, 36) }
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
        confirm(),
        RowState::BringingBack { bytes: 0, total: 0 },
        RowState::BringingBack { bytes: 1, total: 4 },
    ];
    use Reason::*;
    states.extend(
        [
            Missing, UnityOpen, Changed, Name, Collision, Link, Package, Restore, Registration, SizeUnknown, SpaceUnknown, NoSpace, TooLarge, Invalid, Disk, Offline, Paused, Recovery, BackupFull,
            Update, PackageConflict, Busy, SavedBeside, UnsupportedVolume,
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
            // Two versions of one project: three decisions, and a look at the other one.
            let most = if state == RowState::Conflict { 4 } else { 2 };
            assert!(!said.title.is_empty() && said.acts.len() <= most, "{state:?} {said:?}");
            assert!(!said.title.contains('{') && !said.words.contains('{'), "{said:?}");
            if said.tone == Tone::Asks {
                // (or it is asked on the other computer, which it names)
                assert!(!said.acts.is_empty() || said.words.contains("Desk PC") && said.words.contains("by itself"), "{state:?} asks and offers nothing");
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
        words::said(&row, &around("Desk PC", true)).acts.into_iter().filter_map(|a| a.act.command(row.key.clone())).collect::<Vec<_>>()
    };
    let key = || Key { device: "desk".into(), id: "p".into() };
    assert_eq!(acts(RowState::Conflict), [Command::UseLocal(key()), Command::UseRemote(key()), Command::KeepBoth(key())]);
    assert_eq!(acts(RowState::RestoreChoice), [Command::TakeCurrent(key()), Command::PublishRestored(key())]);
    assert_eq!(acts(confirm()), [Command::Approve(key(), [3; 32])], "\"Not now\" sends nothing");
    assert_eq!(acts(RowState::Error(Reason::Recovery)), [Command::Rescue(key())]);
    assert_eq!(acts(RowState::Error(Reason::Restore)), [Command::Get(key())]);
}

/// The person's own files are said before the packages, and only what a change takes away.
#[test]
fn a_big_change_says_assets_first_and_packages_apart() {
    let said = |state| words::said(&Row { state, destination: Some("/P/Mine".into()), ..row("p", "desk", "Mine") }, &around("Desk PC", true)).words;
    let both = said(confirm());
    assert!(both.starts_with("Assets and settings: 4 removed, 1 replaced, out of 24 files.\nPackages: 26 removed, 3 replaced, out of 36 files.\n"), "{both}");
    let RowState::Confirm { revision, removed, replaced, files, packages, .. } = confirm() else { unreachable!() };
    let only = said(RowState::Confirm { revision, removed, replaced, files, assets: Counts::default(), settings: Counts::default(), packages });
    assert!(only.starts_with("Packages: "), "{only}");
}

/// What is still tried for a project that is not here can be stopped, whatever stands in its way.
#[test]
fn a_waiting_error_can_be_stopped() {
    for reason in [Reason::UnityOpen, Reason::Busy, Reason::Changed, Reason::Offline, Reason::NoSpace, Reason::Invalid] {
        let row = Row { state: RowState::Error(reason), requested: true, ..row("p", "desk", "Mine") };
        assert!(words::said(&row, &around("Desk PC", false)).acts.iter().any(|c| c.act == Act::Stop), "{reason:?}");
        let here = Row { destination: Some("/P/Mine".into()), ..row };
        assert!(!words::said(&here, &around("Desk PC", true)).acts.iter().any(|c| c.act == Act::Stop), "{reason:?}: here, the switch does it");
    }
}

/// Of several computers, one that is on and has the project comes before one that was stopped or failed; the one it was asked
/// from stays while it is tried.
#[test]
fn a_stopped_or_failed_computer_comes_after_one_that_has_it() {
    let first = |a: Row| merge(&snapshot(vec![Row { modified: 99, ..a }, row("p", "laptop", "Mine")], &[]), &[], "this", &[]).remote[0].row.key.device.clone();
    for state in [RowState::Stopped, RowState::Error(Reason::Invalid), RowState::Error(Reason::Missing), RowState::Error(Reason::NoSpace)] {
        assert_eq!(first(Row { state: state.clone(), requested: true, ..row("p", "desk", "Mine") }), "laptop", "{state:?}");
    }
    assert_eq!(first(Row { online: false, ..row("p", "desk", "Mine") }), "laptop");
    for state in [RowState::Waiting, RowState::Error(Reason::UnityOpen), RowState::Error(Reason::Busy)] {
        assert_eq!(first(Row { state: state.clone(), requested: true, ..row("p", "desk", "Mine") }), "desk", "{state:?}");
    }
}

/// Get it here is off, with why, without a known size, a known free space, or enough of it.
#[test]
fn no_copy_starts_without_its_size_and_its_room() {
    let sized = Row { bytes: Some(4_000), required_bytes: Some(5_000), free_bytes: Some(5_000), ..row("p", "desk", "Mine") };
    assert_eq!(words::refused(&sized, false), None);
    assert!(words::refused(&Row { free_bytes: Some(4_999), ..sized.clone() }, false).unwrap().contains("Not enough space"));
    assert!(words::refused(&Row { free_bytes: None, ..sized.clone() }, false).is_some());
    assert!(words::refused(&Row { free_bytes: None, ..sized.clone() }, true).is_none(), "nothing is read while VRChat runs: the service looks before it starts");
    assert!(words::refused(&Row { required_bytes: None, ..sized.clone() }, false).is_some());
    assert!(words::refused(&Row { bytes: None, ..sized }, true).is_some());
}

/// A project that several computers changed is one question: one of the versions for all of them, the computers that have the
/// same version named together, or all of them apart.
#[test]
fn one_decision_for_every_computer() {
    let there = |device: &str, beside: &str| Row { destination: Some("/P/Mine".into()), conflict: Some(beside.into()), state: RowState::Conflict, ..row("p", device, "Mine") };
    let (desk, laptop, cabin) = (there("desk", "/P/Two"), there("laptop", "/P/Two"), there("cabin", "/P/Three"));
    let said = words::conflict(&[(&desk, "Desk PC"), (&laptop, "Travel laptop"), (&cabin, "Cabin PC")], &around("Desk PC", true));
    let sent = |c: &words::Choice| c.keys.iter().filter_map(|k| c.act.command(k.clone())).collect::<Vec<_>>();
    assert_eq!(said.acts.iter().filter(|c| c.act == Act::UseRemote).count(), 2, "two other versions");
    assert_eq!(sent(&said.acts[0]), [Command::UseLocal(desk.key.clone())]);
    assert_eq!(sent(&said.acts[1]), [Command::UseRemote(desk.key.clone())]);
    assert!(said.acts[1].label.contains("Desk PC, Travel laptop"), "{}", said.acts[1].label);
    assert_eq!(sent(&said.acts[2]), [Command::UseRemote(cabin.key.clone())]);
    assert_eq!(sent(&said.acts[3]), [Command::KeepBoth(desk.key.clone()), Command::KeepBoth(laptop.key.clone()), Command::KeepBoth(cabin.key.clone())]);
    assert!(said.acts[..4].iter().all(|c| !c.why.is_empty()), "each says what becomes of the others");
}

/// A folder with the same files as a project of another computer is that project's one card, and joining the two is one press.
#[test]
fn the_same_files_are_joined_not_copied() {
    let twin = Row { matching: vec!["/P/Mine".into()], ..row("p", "desk", "Mine") };
    let lists = merge(&snapshot(vec![twin.clone()], &[("p", &["desk"])]), &[local("Mine")], "this", &[]);
    assert!(lists.remote.is_empty());
    let link = &lists.links[Path::new("/P/Mine")][0];
    assert_eq!(link.kind, LinkKind::Twin);
    let path = Path::new("/P/Mine");
    let said = words::said(&link.row, &Around { twin: Some(path), ..around("Desk PC", true) });
    assert_eq!(said.acts.iter().map(|c| c.act.clone()).collect::<Vec<_>>(), [Act::Reconnect(path.into())]);
    // Where it is not found here, it is a card to get.
    assert_eq!(ids(&merge(&snapshot(vec![twin], &[("p", &["desk"])]), &[], "this", &[])), ["p"]);
}

/// Turned off there, the switch here would do nothing: it says where to turn it on.
#[test]
fn what_the_other_computer_turned_off_is_turned_on_there() {
    let off = |who: &[&str]| words::said(&Row { state: RowState::Stopped, paused_by: who.iter().map(|w| w.to_string()).collect(), ..row("p", "desk", "Mine") }, &around("Desk PC", true));
    assert!(off(&["this"]).switch && !off(&["this"]).words.contains("Desk PC"));
    assert!(off(&["this", "desk"]).switch && off(&["this", "desk"]).words.contains("Desk PC"));
    assert!(!off(&["desk"]).switch && off(&["desk"]).title.contains("Desk PC"));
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
    visit: u64,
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
        let mut h = Self { ctx, state, toasts: Default::default(), ctl: Arc::new(crate::screenshot::Still), snap, frame: 0, size: vec2(1280.0, 800.0), visit: 1 };
        sent();
        h.frames(90);
        h
    }
    fn run(&mut self, events: Vec<Event>) {
        let input = RawInput { time: Some(f64::from(self.frame) / 60.0), screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), self.size)), events, ..Default::default() };
        self.frame += 1;
        let (state, toasts, ctl, snap, visit) = (&mut self.state, &mut self.toasts, &self.ctl, &self.snap, self.visit);
        let mut output = self.ctx.run_ui(input, |ui| {
            let mut cx = Cx { ctl, snap, toasts, entered: 0.0, visit, windowed: true, gpu: None, top: 0.0, go: None };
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
    assert_eq!(h.state.elsewhere.shown("", false).0.len(), 2);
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
    h.snap.devices.projects.as_mut().unwrap().local.insert("festival".into(), path.clone());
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
    let found = |h: &Harness, query: &str, hidden| {
        let (among, late) = h.state.elsewhere.shown(query, hidden);
        among.len() + late.len()
    };
    assert_eq!(found(&h, "", true), 3);
    assert_eq!(found(&h, "winter", false), 1);
    assert_eq!(found(&h, "experiments", false), 0, "hidden there");
}

/// While the projects found on the computer are in view under the cards, what arrives goes under them; at the next visit it is
/// among the cards.
#[test]
fn what_is_read_under_the_cards_does_not_move() {
    let mut h = Harness::new("projects-elsewhere");
    let all = h.snap.devices.projects.take();
    h.size = vec2(1280.0, 1400.0);
    // Past the first second, when nothing is being read yet.
    h.frames(120);
    assert!(h.state.found_in_view);
    let places = |h: &Harness| h.state.row_places.iter().filter(|(p, _)| !p.starts_with("elsewhere:") && !p.to_string_lossy().starts_with("elsewhere:")).cloned().collect::<Vec<_>>();
    let before = places(&h);
    assert_eq!(before.len(), 7);
    h.snap.devices.projects = all;
    h.frames(60);
    assert_eq!(places(&h), before);
    assert_eq!(h.state.elsewhere.shown("", false).1.len(), 2);
    h.visit += 1;
    h.frames(60);
    assert_eq!(h.state.elsewhere.shown("", false).0.len(), 2);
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

/// A card has the small picture at once and keeps it while there is no other; the sharp one is asked for only of a computer that is
/// on, not over and over and not during a game, and takes the small one's place when it came.
#[test]
fn the_sharp_picture_takes_the_place_of_the_small_one() {
    let mut h = Harness::new("projects-elsewhere-small");
    let later = |h: &mut Harness, seconds: u32| {
        h.frame += seconds * 60;
        h.frames(5);
    };
    let wide = |h: &mut Harness, id: &str| {
        let cover = h.state.elsewhere.remote(id).unwrap().cover;
        h.state.elsewhere.picture(&h.ctx.clone(), cover).unwrap().size()[0]
    };
    let wanted = || WANTED.with(|w| std::mem::take(&mut *w.borrow_mut()));
    let name = |h: &Harness, id: &str| orbiters_project_sync::pictures::name(&h.snap.devices.projects.as_ref().unwrap().projects.iter().find(|p| p.key.id == id).unwrap().cover_jpeg);
    assert_eq!(wide(&mut h, "festival"), 96);
    assert_eq!(wanted(), [vec![name(&h, "festival")]], "the other's computer is off");
    later(&mut h, 17);
    assert!(wanted().is_empty());
    later(&mut h, 5);
    assert_eq!(wanted().len(), 1, "asked again after a while");
    h.snap.vrchat.running = true;
    later(&mut h, 25);
    assert!(wanted().is_empty(), "a game runs");
    h.snap.vrchat.running = false;
    fixtures::sharp_came();
    h.frames(5);
    assert_eq!(wide(&mut h, "festival"), 96, "nothing said that one came");
    h.snap.devices.project_pictures += 1;
    h.frames(5);
    assert_eq!((wide(&mut h, "festival"), wide(&mut h, "cabin")), (480, 480));
    wanted();
    later(&mut h, 25);
    assert!(wanted().is_empty());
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

/// "Not now" only puts the question off: nothing is sent, following stays on, and it can still be answered.
#[test]
fn not_now_puts_a_big_change_off() {
    let mut h = Harness::new("projects-elsewhere-big");
    h.press("elsewhere-follow-0-1");
    assert!(sent().is_empty());
    h.frames(30);
    assert!(h.has("elsewhere-follow-0-switch"));
    h.press("elsewhere-follow-0-0");
    assert!(matches!(&sent()[..], [Command::Approve(..)]));
    // A later change asks again.
    let main = |h: &mut Harness, state| h.snap.devices.projects.as_mut().unwrap().projects[0].state = state;
    main(&mut h, RowState::Following);
    h.frames(5);
    assert!(h.state.elsewhere.later.is_empty());
}

/// Lasting news has a close of its own.
#[test]
fn news_is_put_away() {
    for name in ["beside", "brought-back", "rescued", "ended"] {
        let mut h = Harness::new(&format!("projects-elsewhere-{name}"));
        h.size = vec2(1280.0, 1400.0);
        h.frames(30);
        h.press("elsewhere-follow-0-kept0-close");
        assert_eq!(sent(), [Command::Dismiss(Key { device: "desk".into(), id: "main".into() })], "{name}");
    }
}

/// A line that comes while the project's panel is open waits for its next opening, and an update that begins changes no height.
#[test]
fn an_open_panel_does_not_move() {
    let mut h = Harness::new("projects-elsewhere-same");
    let height = |h: &Harness| h.state.anchors["elsewhere-follow-0"].height();
    let before = height(&h);
    let all = h.snap.devices.projects.clone();
    h.snap.devices.projects.as_mut().unwrap().projects[0].state = RowState::Copying { bytes: 1, total: 4 };
    h.frames(30);
    assert_eq!(height(&h), before);
    h.snap.devices.projects = None;
    h.frames(60);
    h.state.anchors.clear();
    h.snap.devices.projects = all;
    h.frames(60);
    assert!(!h.has("elsewhere-follow-0"));
    let path = h.state.selected.clone().unwrap();
    let other = h.state.scan.projects[1].path.clone();
    let ctx = h.ctx.clone();
    h.state.open(&ctx, other);
    h.frames(5);
    h.state.open(&ctx, path);
    h.frames(5);
    assert!(h.has("elsewhere-follow-0"));
}
