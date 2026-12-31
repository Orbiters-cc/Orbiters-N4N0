//! Someone's row, their profile window and their place in the friends' graph, on the whole page, frame by frame: what these share is
//! drawn once in every frame and never jumps.
use crate::app::App;
use crate::screenshot::{b1233_groups_3d::signed_in, b1260_graph as scene, idle_snapshot};
use egui::epaint::ClippedShape;
use egui::{pos2, Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, TextureId, ViewportId};

/// Home with the made-up list of the graph's pictures.
struct Home {
    ctx: egui::Context,
    app: App,
    t: f64,
    name: String,
    id: String,
    face: TextureId,
}

/// Where someone's picture and their name were drawn in a frame, as many times as they were.
#[derive(Debug, Default)]
struct Seen {
    faces: Vec<Rect>,
    names: Vec<Rect>,
    /// The hint of the graph's button.
    hint: bool,
    /// Two things that can be pointed at have one name (egui says so in a debug build).
    twice: bool,
}

impl Home {
    fn new() -> Self {
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        orbiters_ui::widgets::watch_controls();
        let mut snapshot = signed_in(&idle_snapshot(&Default::default(), &[]));
        // (The first run's notices are closed: one that shows has the keyboard.)
        let told = &mut snapshot.settings;
        (told.usage.told, told.usage.told_perf, told.usage.told_account, told.diagnostics.told) = (true, true, true, true);
        let ctl = crate::controller::Controller::new(orbiters_core::settings::Settings::default());
        ctl.set_snapshot(snapshot.clone());
        let mut app = App::offline(std::sync::Arc::new(crate::backend::Local::new(ctl)));
        app.set_page(crate::pages::Page::Home, 0.0);
        scene::stage(&ctx, &mut app, "graph-button", &snapshot, 0);
        let friend = scene::list(1).friends.remove(0);
        let face = app.home_mut().launcher_mut().picture(&friend.look.icon).expect("their picture is there").id();
        let mut home = Self { ctx, app, t: 0.0, name: friend.name, id: friend.id, face };
        home.run(60, vec![]);
        home
    }

    fn frame(&mut self, events: Vec<Event>) -> Seen {
        self.t += 1.0 / 60.0;
        let mut raw = RawInput { screen_rect: Some(Rect::from_min_max(Pos2::ZERO, pos2(1280.0, 820.0))), time: Some(self.t), focused: true, events, ..Default::default() };
        raw.viewports.entry(ViewportId::ROOT).or_default().focused = Some(true);
        self.app.logic_offline(&self.ctx);
        let app = &mut self.app;
        let mut out = self.ctx.run_ui(raw, |ui| app.draw(ui));
        out.textures_delta.clear();
        let mut seen = Seen::default();
        for ClippedShape { shape, clip_rect, transform_after_tessellation: by } in &out.shapes {
            let mut look = |s: &Shape| {
                let at = *by * s.visual_bounding_rect();
                if !clip_rect.intersects(at) {
                    return;
                }
                match s {
                    Shape::Text(t) if t.galley.job.text == "Your friends in space, by whom they know" && t.opacity_factor > 0.0 => seen.hint = true, // i18n: not shown (looked for in what is drawn)
                    Shape::Text(t) if t.galley.job.text.contains("use of widget ID") => seen.twice = true,
                    Shape::Mesh(m) if m.texture_id == self.face && m.vertices.iter().any(|v| v.color.a() > 0) => seen.faces.push(at),
                    Shape::Text(t) if t.galley.job.text == self.name && t.opacity_factor > 0.0 => seen.names.push(at),
                    _ => {}
                }
            };
            match shape {
                Shape::Vec(all) => all.iter().for_each(&mut look),
                s => look(s),
            }
        }
        seen
    }

    fn run(&mut self, frames: usize, events: Vec<Event>) -> Vec<Seen> {
        let mut events = Some(events);
        (0..frames).map(|_| self.frame(events.take().unwrap_or_default())).collect()
    }

    fn row(&self) -> Rect {
        orbiters_ui::widgets::control(&self.ctx, &self.name).expect("their row is in view").0
    }

    /// The pointer comes to `at`, and once it has settled there it is pressed; what is drawn from the press on.
    fn press(&mut self, at: Pos2, frames: usize) -> Vec<Seen> {
        self.run(30, vec![Event::PointerMoved(at)]);
        let button = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        let mut seen = self.run(1, vec![button(true)]);
        seen.extend(self.run(frames, vec![button(false)]));
        seen
    }

    fn escape(&mut self, frames: usize) -> Vec<Seen> {
        let key = |pressed| Event::Key { key: Key::Escape, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
        self.run(frames, vec![key(true), key(false)])
    }

    fn open(&mut self) -> bool {
        self.app.home_mut().launcher_mut().modal.as_ref().is_some_and(|m| m.id == self.id && m.closing.is_none())
    }
}

fn near(a: Rect, b: Rect, by: f32) -> bool {
    (a.min - b.min).length() <= by && (a.max - b.max).length() <= by
}

/// Once in every frame, and never further from where it was than `most` points (its fastest frame: a seventh of the way, which is longest on
/// a Mac's Home); `what` it is.
fn once(what: &str, all: &[Seen], most: f32) {
    for (i, s) in all.iter().enumerate() {
        assert_eq!((s.faces.len(), s.names.len()), (1, 1), "{what}, frame {i}: {s:?}");
    }
    for (i, w) in all.windows(2).enumerate() {
        for (a, b) in [(w[0].faces[0], w[1].faces[0]), (w[0].names[0], w[1].names[0])] {
            assert!((a.center() - b.center()).length() < most && (a.height() - b.height()).abs() < most * 0.3, "{what}, frame {}: {a:?} to {b:?}", i + 1);
        }
    }
}

#[test]
fn a_row_is_the_window_that_opens_from_it_and_is_the_row_again() {
    let mut home = Home::new();
    let row = home.row();
    // (Pointed at: the frame before the press.)
    home.run(30, vec![Event::PointerMoved(row.center())]);
    let still = home.frame(vec![]);
    once("the row", std::slice::from_ref(&still), 1.0);

    let opening = home.press(row.center(), 90);
    assert!(home.open());
    once("opening", &opening, 135.0);
    assert!(near(opening[0].faces[0], still.faces[0], 0.05) && near(opening[0].names[0], still.names[0], 0.05), "the press moves nothing: {:?} {still:?}", opening[0]);
    let (last, rest) = (opening.last().unwrap(), home.frame(vec![]));
    assert!(near(last.faces[0], rest.faces[0], 0.05) && near(last.names[0], rest.names[0], 0.05), "it is at rest: {last:?} {rest:?}");
    assert!(rest.faces[0].width() > still.faces[0].width() * 1.5 && rest.names[0].height() > still.names[0].height(), "in the window: {rest:?}");

    let closing = home.escape(100);
    once("closing", &closing, 135.0);
    let after = home.frame(vec![]);
    for s in [closing.last().unwrap(), &after] {
        assert!(near(s.faces[0], still.faces[0], 0.05) && near(s.names[0], still.names[0], 0.05), "the row again: {s:?} {still:?}");
    }
    let state = home.app.home_mut().launcher_mut();
    assert!(state.modal.is_none() && state.leaving.is_none());
}

#[test]
fn a_window_on_its_way_back_turns_round_when_its_row_is_pressed() {
    let mut home = Home::new();
    let at = home.row().center();
    home.press(at, 90);
    let mut all = home.escape(8);
    let button = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    all.extend(home.run(1, vec![Event::PointerMoved(at), button(true)]));
    all.extend(home.run(90, vec![button(false)]));
    once("there and back", &all, 150.0);
    assert!(home.open(), "open again");
    // And closed before it was ever there.
    let mut all = home.escape(100);
    all.extend(home.press(at, 7));
    all.extend(home.escape(100));
    once("hardly open", &all, 150.0);
    assert!(!home.open());
}

/// Someone else's row pressed while a window goes back: theirs opens, and nothing of the two has the other's name.
#[test]
fn another_row_opens_while_a_window_goes_back() {
    let mut home = Home::new();
    let row = home.row();
    home.press(row.center(), 90);
    let mut all = home.escape(6);
    let others = scene::list(223).friends;
    let of = |name: &str| orbiters_ui::widgets::control(&home.ctx, name).map(|(r, _)| r).filter(|r| r.top() > row.bottom() && r.bottom() < 780.0);
    let (other, at) = others.iter().skip(1).find_map(|f| Some((f.id.clone(), of(&f.name)?.center()))).expect("another row in view");
    all.extend(home.run(4, vec![Event::PointerMoved(at)]));
    assert!(home.app.home_mut().launcher_mut().modal.is_some(), "the first is on its way still");
    let button = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    all.extend(home.run(1, vec![button(true)]));
    // (A row opens as it is let go.)
    all.extend(home.run(1, vec![button(false)]));
    assert!(home.app.home_mut().launcher_mut().leaving.is_some(), "both at once");
    all.extend(home.run(90, vec![]));
    assert!(home.app.home_mut().launcher_mut().modal.as_ref().is_some_and(|m| m.id == other && m.closing.is_none()));
    assert_eq!(all.iter().filter(|s| s.twice).count(), 0, "a name twice");
}

/// The window alone has the graph's button: the same Home in the headset, and in the menus beside VRChat, has none.
#[test]
fn only_the_window_s_home_has_the_graph() {
    let mut home = Home::new();
    let button = |home: &Home| orbiters_ui::widgets::control(&home.ctx, "Graph").is_some();
    assert!(button(&home));
    crate::pages::on_dashboard(false, || home.run(3, vec![]));
    assert!(!button(&home));
    home.run(3, vec![]);
    assert!(button(&home));
}

/// The graph on its way back lets the press through to the button it came from, which opens it again.
#[test]
fn the_graph_s_button_opens_it_again_while_it_closes() {
    let mut home = Home::new();
    let at = orbiters_ui::widgets::control(&home.ctx, "Graph").expect("its button is over the list").0.center();
    home.press(at, 60);
    assert!(home.app.home_mut().launcher_mut().graph_up());
    home.escape(4);
    assert!(!home.app.home_mut().launcher_mut().graph_up(), "it closes");
    let button = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    home.run(1, vec![button(true)]);
    home.run(60, vec![button(false)]);
    assert!(home.app.home_mut().launcher_mut().graph_up(), "open again");
}

/// The pointer rests on the graph's button, its hint there: pressed or by a key, the graph opens and the hint is gone with the next frame.
#[test]
fn the_graph_opens_and_its_button_s_hint_goes() {
    for by_key in [false, true] {
        let mut home = Home::new();
        let at = orbiters_ui::widgets::control(&home.ctx, "Graph").expect("its button is over the list").0.center();
        assert!(home.run(40, vec![Event::PointerMoved(at)]).last().is_some_and(|s| s.hint), "by a key {by_key}: its hint, after a moment");
        let on = |pressed| {
            if by_key {
                Event::Key { key: Key::Enter, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE }
            } else {
                Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }
            }
        };
        if by_key {
            let id = egui::Id::unique("launcher-graph");
            home.ctx.memory_mut(|m| m.request_focus(id));
            home.run(2, vec![]);
        }
        let focus = home.ctx.memory(|m| m.focused());
        home.run(1, vec![on(true)]);
        assert!(home.app.home_mut().launcher_mut().graph_up(), "by a key {by_key}: it opens (the keyboard was at {focus:?}, then {:?})", home.ctx.memory(|m| m.focused()));
        let after = home.run(90, vec![on(false)]);
        assert!(home.app.home_mut().launcher_mut().graph_up(), "by a key {by_key}: it is open");
        assert_eq!(after.iter().filter(|s| s.hint).count(), 0, "by a key {by_key}");
    }
}

#[test]
fn the_pictures_of_the_list_are_those_of_the_graph() {
    let mut home = Home::new();
    let still = home.frame(vec![]);
    let was = still.faces[0];
    let faces = |all: &[Seen]| -> Vec<Option<Rect>> {
        all.iter()
            .map(|s| {
                assert!(s.faces.len() < 2, "two of one picture: {s:?}");
                s.faces.first().copied()
            })
            .collect()
    };
    let steady = |what: &str, way: &[Option<Rect>]| {
        for w in way.windows(2) {
            if let [Some(a), Some(b)] = w {
                assert!((a.center() - b.center()).length() < 140.0 && (a.width() - b.width()).abs() < 30.0, "{what}: {a:?} to {b:?}");
            }
        }
    };
    scene::open(&home.ctx, &mut home.app, orbiters_core::friend_graph::made_up(223, 223, 9));
    let out = faces(&home.run(150, vec![]));
    steady("out", &out);
    assert!(near(out[0].expect("still in its row"), was, 0.05), "{:?} {was:?}", out[0]);
    // On its way it is seen, and once there it is the graph's own ball: the row's place is empty.
    assert!(out.iter().flatten().any(|r| (r.center() - was.center()).length() > 100.0), "it flies");
    assert!(out.last().unwrap().is_none(), "{:?}", out.last());
    let back = faces(&home.escape(150));
    steady("back", &back);
    assert!(back.iter().flatten().any(|r| (r.center() - was.center()).length() > 100.0), "it flies back");
    assert!(near(back.last().unwrap().expect("in its row again"), was, 0.05), "{:?} {was:?}", back.last());
    assert!(!home.app.home_mut().launcher_mut().graph_up());
}
