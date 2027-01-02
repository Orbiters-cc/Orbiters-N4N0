//! Fingers on the real menu and its keyboard (batch 1332), against the stand-in runtime: what each touch presses is read where it does something.
use super::*;
use crate::overlay::floating::screen::stand_in;
use crate::overlay::orbit::keyboard;
use orbiters_core::locks::Locked;

const KEY: &str = "cc.orbiters.test.fingers";

/// The menu standing before the person, and their two fingertips.
struct Touching<'a> {
    orbit: OrbitVr,
    overlay: &'a vr::Overlay<'a>,
    steamvr: &'a vr::Client,
    presenter: Presenter,
    snap: Arc<Snapshot>,
    backend: Ctl,
    actions: Actions,
    clicks: usize,
    /// The worlds on the Instances page, where the service has told none.
    visits: Vec<orbiters_n4n0_core::menu::InstanceRow>,
}

impl Touching<'_> {
    fn turn(&mut self, tips: [Option<V3>; 2]) {
        self.actions.tips_for_tests = Some(tips);
        if !self.visits.is_empty() {
            self.orbit.panels.stage.host.menu.set_instances(self.visits.clone(), true, "");
        }
        let turn = self.orbit.update(Cx {
            overlay: self.overlay, steamvr: self.steamvr, presenter: &mut self.presenter, snap: &self.snap, backend: &self.backend, actions: &mut self.actions,
            input_read: true, pads: &mut None, dashboard: false, elsewhere: false, in_game: true, before: None, mirror: None,
            frame: 1.0 / 72.0, game_frame: Some(1.0 / 24.0), world_status: Default::default(), prediction: 0.0, vsync: None,
        });
        self.clicks += turn.clicked as usize;
    }

    fn until(&mut self, what: &str, done: impl Fn(&OrbitVr) -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        while !done(&self.orbit) {
            assert!(Instant::now() < end, "{what}");
            self.turn([None; 2]);
            std::thread::sleep(Duration::from_millis(4));
        }
    }

    /// Each hand's finger from `from` to `to` in front of `quad` (metres, below zero past the face) at `uv`, `turns` turns long.
    fn go(&mut self, hands: [Option<(Quad, [f32; 2], [f32; 2])>; 2], [from, to]: [f32; 2], turns: usize) {
        for n in 1..=turns {
            let t = n as f32 / turns as f32;
            self.turn(hands.map(|h| h.map(|(quad, a, b)| {
                let at = quad.point(0.0, [0, 1].map(|i| a[i] + (b[i] - a[i]) * t));
                let out = space::axis(&quad.transform, 2);
                std::array::from_fn(|i| at[i] + out[i] * (from + (to - from) * t))
            })));
        }
    }

    fn part(&self, zone: Zone) -> Quad {
        self.orbit.faces_for_tests.iter().find(|f| f.key == Touched::Part(zone)).unwrap_or_else(|| panic!("{zone:?} is there to be touched: {:?}", self.orbit.faces_for_tests)).quad
    }

    /// A control of the menu's: its part, and where on it.
    fn control(&self, which: impl Fn(Zone, &super::super::Action) -> bool) -> Option<(Zone, [f32; 2])> {
        self.orbit.panels.all().filter(|p| p.shown).find_map(|p| {
            let item = p.items.iter().find(|i| which(p.zone, &i.action))?;
            Some((p.zone, [item.rect.center().x / p.logical.x, item.rect.center().y / p.logical.y]))
        })
    }

    fn key(&self, c: char) -> (Quad, [f32; 2], [f32; 2]) {
        let keys = keyboard::keys(self.orbit.panels.stage.host.menu.layout, false, orbiters_i18n::language());
        let rect = keys.iter().find(|(k, _)| *k == keyboard::Key::Char(c)).unwrap().1;
        let uv = [rect.center().x / keyboard::SIZE[0], rect.center().y / keyboard::SIZE[1]];
        (self.orbit.keyboard.typed.at().unwrap(), uv, uv)
    }
}

fn with(run: impl FnOnce(&mut Touching<'_>)) {
    let _one = stand_in::ONE_TEST.locked();
    let steamvr = vr::Client::connect_stand_in().unwrap();
    let overlay = steamvr.overlay().unwrap();
    let backend: Ctl = Arc::new(crate::screenshot::Still);
    let mut snap = crate::screenshot::idle_snapshot(&Default::default(), &[]);
    (snap.steamvr.running, snap.steamvr.overlay, snap.vrchat.running, snap.vrchat.world.in_world) = (true, true, true, true);
    let mut t = Touching {
        orbit: OrbitVr::new(&overlay, KEY, backend.clone()).unwrap(),
        overlay: &overlay,
        steamvr: &steamvr,
        presenter: Presenter { gpu: None, adapter: None, retry: None, refusals: 0 },
        snap: Arc::new(snap),
        backend,
        actions: Actions::unavailable_for_tests(),
        clicks: 0,
        visits: Vec::new(),
    };
    t.orbit.ask_standalone(super::super::standalone::Ask::Open);
    t.until("the menu never came up", |o| o.last_shown && !o.faces_for_tests.is_empty() && o.panels.all().filter(|p| p.shown).all(|p| p.painted && p.appear.settled()));
    run(&mut t);
}

/// A tile pressed with a finger does what it does for a laser, once, on the way back out; the hand that holds the menu, a hand from behind and one that only
/// comes near press nothing.
#[test]
fn a_finger_presses_a_tile_of_the_menu() {
    with(|t| {
        let tile = |zone: Zone, action: &super::super::Action| !Zone::CAMERA.contains(&zone) && *action == super::super::Action::Problem;
        let (zone, uv) = t.control(tile).or_else(|| t.control(|zone, action| !Zone::CAMERA.contains(&zone) && !matches!(action, super::super::Action::Idle))).expect("something to press");
        let at = (t.part(zone), uv, uv);
        // Near, and away again.
        t.go([None, Some(at)], [0.2, 0.01], 12);
        assert!(t.orbit.panels.all().any(|p| p.zone == zone && p.hover.is_some()), "it shows the finger that comes near");
        t.go([None, Some(at)], [0.01, 0.2], 12);
        assert_eq!(t.clicks, 0, "near is no press");
        // From behind, out through the face, and away.
        t.go([None, Some(at)], [-0.2, 0.2], 24);
        assert_eq!(t.clicks, 0, "a hand from behind");
        // Holding the menu.
        let hand = Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 1.0], [0.0, 0.0, 1.0, 0.0]] };
        let head = vr::stand_in::controls().poses.locked()[0];
        assert!(t.orbit.standalone.grip([true, false], [true, false], [Some(hand), None], &head).is_some());
        assert_eq!(t.orbit.standalone.held(), Some(0));
        t.orbit.grip_was = [true, false];
        t.actions.grips_for_tests = [true, false];
        t.go([None, Some(at)], [0.1, -0.02], 8);
        t.go([None, Some(at)], [-0.02, 0.1], 8);
        assert_eq!(t.clicks, 0, "no press while a hand moves it");
        t.actions.grips_for_tests = [false; 2];
        t.until("it was let go", |o| o.standalone.held().is_none());
        t.until("it stands", |o| !o.faces_for_tests.is_empty());
        // And the press.
        let at = (t.part(zone), uv, uv);
        t.go([None, Some(at)], [0.1, -0.02], 8);
        t.go([None, Some(at)], [-0.02, -0.03], 4);
        t.go([None, Some(at)], [-0.03, 0.1], 8);
        assert_eq!(t.clicks, 1, "one touch presses once");
    });
}

/// Two fingers type a word, each on its own keys, the second down before the first is back out.
#[test]
fn two_fingers_type_on_the_keyboard() {
    with(|t| {
        let mut out = super::super::Pressed::default();
        let snap = t.snap.clone();
        t.orbit.panels.act(super::super::Action::Problem, &snap, &mut out);
        t.until("its page", |o| o.panels.takeover.is_some());
        t.orbit.panels.act(super::super::Action::ProblemField, &snap, &mut out);
        t.until("the keyboard never came up", |o| o.keyboard.takes());
        let word = "orbiters typed with two fingers".replace(' ', "");
        let mut last: Option<(usize, (Quad, [f32; 2], [f32; 2]))> = None;
        for c in word.chars() {
            let at = t.key(c);
            let hand = last.map_or((at.1[0] > 0.5) as usize, |(was, _)| 1 - was);
            // (A finger over the key it goes to, then in: 1 cm past it, as the other comes out.)
            let hands = |lifts: bool| std::array::from_fn(|h| if h == hand { Some(at) } else { last.filter(|_| lifts).map(|(_, at)| at) });
            t.go(hands(false), [0.03, 0.01], 3);
            for n in 1..=5 {
                let (down, up) = (0.01 - 0.02 * n as f32 / 5.0, -0.01 + 0.04 * n as f32 / 5.0);
                let tip = |(quad, uv, _): (Quad, [f32; 2], [f32; 2]), by: f32| {
                    let (at, out) = (quad.point(0.0, uv), space::axis(&quad.transform, 2));
                    Some(std::array::from_fn(|i| at[i] + out[i] * by))
                };
                t.turn(std::array::from_fn(|h| if h == hand { tip(at, down) } else { last.and_then(|(_, was)| tip(was, up)) }));
            }
            last = Some((hand, at));
        }
        t.go([None; 2], [0.1, 0.1], 2);
        assert_eq!(t.orbit.panels.problem.words.to_lowercase(), word);
    });
}

/// A finger that goes in and along a page drags its list, and presses none of what it went over.
#[test]
fn a_finger_drags_a_page_s_list() {
    use super::super::panels::Sheet;
    with(|t| {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        t.visits = (0..24).map(|i| orbiters_n4n0_core::menu::InstanceRow { location: format!("wrld_00000000-0000-4000-8000-{i:012}:1234{i}~region(eu)"), world: format!("World {i}"), at: now - i * 3600 }).collect();
        let snap = t.snap.clone();
        t.orbit.panels.act(super::super::Action::Page(orbiters_n4n0_core::menu::Target::Instances), &snap, &mut super::super::Pressed::default());
        t.until("its page", |o| {
            let page = o.panels.takeover.as_ref();
            o.panels.facts.sheet == Some(Sheet::Instances)
                && o.panels.facts.worlds_visited.len() == 24
                && page.is_some_and(|p| p.items.iter().filter(|i| matches!(i.action, super::super::Action::WorldInfo(_))).count() > 3)
                && o.panels.all().filter(|p| p.shown).all(|p| p.painted && p.appear.settled())
                && o.faces_for_tests.iter().any(|f| f.key == Touched::Part(Zone::Takeover))
        });
        let page = t.part(Zone::Takeover);
        let before = t.orbit.panels.facts.gallery_scroll;
        // (On a row, where the laser's press would open its world.)
        t.go([None, Some((page, [0.3, 0.7], [0.3, 0.7]))], [0.05, -0.01], 6);
        assert!(t.orbit.panels.drag.is_some(), "the list is held: {:?} on {:?}", t.orbit.fingers.map(|f| f.at()), t.orbit.panels.facts.sheet);
        t.go([None, Some((page, [0.3, 0.7], [0.3, 0.25]))], [-0.01, -0.02], 20);
        t.go([None, Some((page, [0.3, 0.25], [0.3, 0.25]))], [-0.02, 0.1], 6);
        let after = t.orbit.panels.facts.gallery_scroll;
        assert!(after > before + 20.0, "{before} to {after}");
        assert_eq!(t.orbit.panels.facts.sheet, Some(Sheet::Instances), "nothing it went over was pressed");
    });
}

/// The owner, 2027-01-01: "For the world fixed menu, make it possible to resize it by grabbing the two ends". A hand that comes to an end sees its bar; both grip
/// and pull apart: all of it is larger, about the same middle, and stays so once they let go.
#[test]
fn both_hands_at_its_ends_pull_the_menu_larger() {
    with(|t| {
        let controls = vr::stand_in::controls();
        let was = *controls.poses.locked();
        let bars = || controls.overlays().iter().filter(|(key, up, _)| *up && key.starts_with(KEY) && key.contains(".end.")).count();
        let ends = |t: &Touching<'_>| t.orbit.faces_for_tests.iter().filter(|f| f.key != Touched::Keys).fold((f32::MAX, f32::MIN), |(l, r), f| {
            let x = space::position(&f.quad.transform)[0];
            (l.min(x - f.quad.width / 2.0), r.max(x + f.quad.width / 2.0))
        });
        let (left, right) = ends(t);
        let middle = [(left + right) / 2.0, space::position(&t.orbit.standalone.frame().unwrap())[1], space::position(&t.orbit.standalone.frame().unwrap())[2]];
        let wide = |t: &Touching<'_>| t.orbit.faces_for_tests.iter().map(|f| f.quad.width).fold(0.0, f32::max);
        let before = wide(t);
        let hands = |apart: f32| {
            let mut poses = controls.poses.locked();
            for (h, x) in [(1, left - apart), (2, right + apart)] {
                poses[h] = space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [x, middle[1], middle[2] + 0.02]);
            }
        };
        t.go([None; 2], [0.0; 2], 3);
        assert_eq!(bars(), 0, "no hand is near");
        hands(0.02);
        for _ in 0..30 {
            t.turn([None; 2]);
            std::thread::sleep(Duration::from_millis(4));
        }
        assert_eq!(bars(), 2, "each hand sees the end it can take");
        t.actions.grips_for_tests = [true; 2];
        t.turn([None; 2]);
        assert!(t.orbit.standalone.in_both());
        let wider = (right - left + 0.04) * 0.25;
        for n in 1..=40 {
            hands(0.02 + wider * n as f32 / 40.0);
            t.turn([None; 2]);
        }
        t.turn([None; 2]);
        let size = t.orbit.standalone.size();
        assert!((size - 1.5).abs() < 0.02, "{size}");
        t.actions.grips_for_tests = [false; 2];
        t.turn([None; 2]);
        t.turn([None; 2]);
        assert!(t.orbit.standalone.held().is_none() && t.orbit.standalone.size() == size);
        assert!((wide(t) / before - 1.5).abs() < 0.03, "{} from {before}", wide(t));
        let (l, r) = ends(t);
        assert!(((l + r) / 2.0 - middle[0]).abs() < 0.01 && (r - l - 1.5 * (right - left)).abs() < 0.03, "about the middle between its ends: {left} to {right}, now {l} to {r}");
        assert_eq!(t.orbit.stand_size[1], Some(size), "the settings are told");
        *controls.poses.locked() = was;
    });
}
