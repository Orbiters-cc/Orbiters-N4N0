//! Explore groups in 3D (batch 1233, row 26), driven by the pointer as a person drives it.
use super::super::super::{explore as page, stage, State};
use super::*;
use crate::pages::graph3d::gpu::Canvas;
use egui::PointerButton;
use crate::backend::Ctl;
use crate::controller::vrchat_data::Scope;
use crate::pages::Cx;
use crate::state::Snapshot;
use egui::{Event, Modifiers, RawInput};
use orbiters_core::group_explore::crowd;
use std::sync::Arc;

const SIZE: Vec2 = Vec2::new(1200.0, 900.0);

struct Window {
    ctx: egui::Context,
    state: State,
    snap: Snapshot,
    ctl: Ctl,
    t: f64,
    toasts: orbiters_ui::toast::Toasts,
}

impl Window {
    fn new(solid: bool) -> Self {
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        let snap = crate::screenshot::b1233_groups_3d::signed_in(&crate::screenshot::idle_snapshot(&Default::default(), &[]));
        let mut state = State::default();
        stage::scope(&mut state, Scope::of(&snap));
        let input = crowd(60, 900);
        if solid {
            stage::explore_3d(&ctx, &mut state, input, View::Friends, None, None);
        } else {
            stage::explore(&ctx, &mut state, input, View::Friends, None, None);
        }
        let mut w = Self { ctx, state, snap, ctl: Arc::new(crate::screenshot::Still), t: 0.0, toasts: Default::default() };
        w.rest(3.0);
        w
    }
    /// A frame with `events`; whether another is asked for at once.
    fn frame(&mut self, events: Vec<Event>) -> bool {
        self.t += 1.0 / 60.0;
        let mut raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)), time: Some(self.t), focused: true, events, ..Default::default() };
        raw.viewports.entry(egui::ViewportId::ROOT).or_default().focused = Some(true);
        let Self { ctx, state, snap, ctl, toasts, .. } = self;
        let mut out = ctx.run_ui(raw, |ui| {
            anim::set_live(ui.ctx(), true);
            let mut cx = Cx { ctl, snap, toasts, entered: 0.0, visit: 1, windowed: true, gpu: None, top: 0.0, go: None };
            page::show(ui, &mut cx, state);
        });
        out.textures_delta.clear();
        out.viewport_output.get(&egui::ViewportId::ROOT).is_some_and(|v| v.repaint_delay.is_zero())
    }
    fn rest(&mut self, seconds: f64) {
        for _ in 0..(seconds * 60.0) as usize {
            self.frame(Vec::new());
        }
    }
    fn explore(&mut self) -> &mut Explore {
        self.state.explore.as_mut().unwrap()
    }
    fn camera(&mut self) -> Camera {
        self.explore().space.rig.camera.unwrap()
    }
    fn press(&mut self, at: Pos2) {
        self.frame(vec![Event::PointerMoved(at)]);
        self.frame(vec![button(at, true)]);
        self.frame(vec![button(at, false)]);
    }
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }
}

#[test]
fn a_drag_turns_it_and_it_runs_out_then_nothing_is_drawn() {
    let mut w = Window::new(true);
    assert!(!w.frame(Vec::new()), "still: no frame is asked for");
    let before = w.camera();
    let at = pos2(600.0, 500.0);
    w.frame(vec![Event::PointerMoved(at)]);
    w.frame(vec![button(at, true)]);
    for k in 1..=12 {
        w.frame(vec![Event::PointerMoved(at + vec2(12.0 * k as f32, 0.0))]);
    }
    let held = w.camera();
    assert!((held.yaw - before.yaw).abs() > 0.4 && held.at == before.at, "it turns about where it is looked at: {before:?} {held:?}");
    w.frame(vec![button(at + vec2(144.0, 0.0), false)]);
    w.frame(vec![Event::PointerGone]);
    let let_go = w.camera().yaw;
    w.rest(0.3);
    assert!((w.camera().yaw - let_go) * (held.yaw - before.yaw) > 0.0 && (w.camera().yaw - let_go).abs() > 0.05, "it runs on");
    w.rest(3.0);
    let stopped = w.camera();
    assert!(!w.frame(Vec::new()), "stopped: no frame is asked for");
    assert_eq!(w.camera(), stopped);
    // Held still before it is let go: it stays where it was put.
    w.frame(vec![Event::PointerMoved(at)]);
    w.frame(vec![button(at, true)]);
    for k in 1..=6 {
        w.frame(vec![Event::PointerMoved(at - vec2(12.0 * k as f32, 0.0))]);
    }
    w.rest(0.5);
    let put = w.camera();
    w.frame(vec![button(at - vec2(72.0, 0.0), false)]);
    w.rest(0.5);
    assert!((w.camera().yaw - put.yaw).abs() < 0.01);
}

#[test]
fn a_press_chooses_the_group_it_is_on_and_comes_close_to_it() {
    let mut w = Window::new(true);
    // The largest group, where it is seen.
    let stage = w.explore().space.stage.unwrap();
    let camera = w.camera();
    let e = w.explore();
    let s = e.shown.as_ref().unwrap();
    let eye = camera.eye(stage.size());
    let seen: Vec<(usize, Vec2, f32, f32)> = (0..s.graph.nodes.len()).filter_map(|i| eye.see(s.pos3[i]).map(|(at, z)| (i, at, z, BALL * gx::radius(s.graph.nodes[i].weight, s.max) * eye.focal / z))).collect();
    // One nothing stands before.
    let one = seen.iter().filter(|a| a.3 > 3.0 && stage.shrink(60.0).contains(stage.min + a.1) && !seen.iter().any(|b| b.2 < a.2 && (b.1 - a.1).length() < b.3 + 2.0)).max_by(|a, b| a.3.total_cmp(&b.3)).unwrap();
    let (i, at) = (one.0, stage.min + one.1);
    let id = s.input.groups[s.graph.nodes[i].group as usize].id.clone();
    let place = s.pos3[i];
    w.press(at);
    assert_eq!(w.explore().selected.as_deref(), Some(id.as_str()));
    w.frame(vec![Event::PointerGone]);
    w.rest(2.0);
    // It and the groups closest to it fill the stage, itself well inside.
    let (c, stage) = (w.camera(), w.explore().space.stage.unwrap());
    assert!(c.dist < camera.dist, "nearer: {} from {}", c.dist, camera.dist);
    let (at, _) = c.eye(stage.size()).see(place).unwrap();
    assert!(Rect::from_min_size(Pos2::ZERO, stage.size()).shrink(30.0).contains(at.to_pos2()), "{at:?} in {stage:?}");
    assert!(!w.frame(Vec::new()), "still again");
    // On nothing: none is chosen, as in 2D.
    let (stage, eye) = (w.explore().space.stage.unwrap(), c.eye(w.explore().space.stage.unwrap().size()));
    let s = w.explore().shown.as_ref().unwrap();
    let balls: Vec<(Vec2, f32)> = (0..s.graph.nodes.len()).filter_map(|i| eye.see(s.pos3[i]).map(|(at, z)| (at, BALL * gx::radius(s.graph.nodes[i].weight, s.max) * eye.focal / z))).collect();
    let spots = (0..40).flat_map(|y| (0..40).map(move |x| vec2(x as f32, y as f32) / 40.0 * stage.size() * 0.8 + vec2(12.0, 12.0)));
    let empty = spots.into_iter().find(|at| balls.iter().all(|(b, r)| (*at - *b).length() > r + 8.0)).unwrap();
    w.press(stage.min + empty);
    assert_eq!(w.explore().selected, None);
}

#[test]
fn the_wheel_goes_nearer_to_what_is_under_the_pointer() {
    let mut w = Window::new(true);
    let stage = w.explore().space.stage.unwrap();
    let at = stage.center() + vec2(180.0, -90.0);
    let c = w.camera();
    let under = |c: Camera| { let e = c.eye(stage.size()); let v = at - stage.center(); along(along(c.at, e.right, v.x * c.dist / e.focal), e.up, -v.y * c.dist / e.focal) };
    let was = under(c);
    w.frame(vec![Event::PointerMoved(at)]);
    w.frame(vec![Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, 200.0), phase: egui::TouchPhase::Move, modifiers: Modifiers::NONE, source: egui::MouseWheelSource::Wheel }]);
    w.rest(2.0);
    let now = w.camera();
    assert!(now.dist < c.dist * 0.75, "{} from {}", now.dist, c.dist);
    assert!(sub(under(now), was).iter().all(|v| v.abs() < 1.0), "what was under the pointer moved: {was:?} {:?}", under(now));
}

#[test]
fn the_choice_is_said_to_the_settings_and_read_from_them() {
    let mut w = Window::new(false);
    assert!(!w.explore().solid() && w.explore().shown.as_ref().unwrap().pos3.is_empty(), "2D lays nothing out in space");
    let flat = w.explore().shown.as_ref().unwrap().pos.clone();
    // 3D pressed beside the views.
    w.explore().staged = false;
    let mut at = None;
    widgets::watch_controls();
    w.frame(Vec::new());
    if let Some((r, _)) = widgets::control(&w.ctx, tr("3D")) {
        at = Some(r.center());
    }
    w.press(at.expect("3D is drawn"));
    let start = std::time::Instant::now();
    while !w.explore().has_places() && start.elapsed().as_secs() < 60 {
        w.frame(Vec::new());
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(w.explore().solid() && w.explore().has_places());
    let said = crate::screenshot::STILL_PATCHES.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    assert!(said.contains(&serde_json::json!({ "groups_graph_3d": true })), "remembered: {said:?}");
    assert_eq!(w.explore().shown.as_ref().unwrap().pos, flat, "the 2D graph's places are kept for going back");
    // Another opening takes what the settings say.
    w.snap.settings.groups_graph_3d = true;
    w.state.explore = Some(Explore { asked: Some(f64::MAX), staged: true, ..Default::default() });
    w.frame(Vec::new());
    assert!(w.explore().solid());
    let patched = serde_json::from_value::<orbiters_core::settings::Settings>(serde_json::json!({ "groups_graph_3d": true })).unwrap();
    assert!(patched.groups_graph_3d && !orbiters_core::settings::Settings::default().groups_graph_3d);
}

#[test]
fn places_are_kept_for_the_next_opening() {
    let folder = std::env::temp_dir().join(format!("orbiters-explore-3d-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    assert!(kept(&folder, View::Friends).is_empty());
    let places = HashMap::from([("grp_a".to_string(), [1.5, -2.25, 3.0]), ("grp_b".to_string(), [0.1, 0.2, 0.3])]);
    keep(&folder, View::Friends, places.clone());
    assert_eq!(kept(&folder, View::Friends), places);
    assert!(kept(&folder, View::Time).is_empty(), "each view its own");
    std::fs::write(file(&folder, View::Friends), b"{\"layout\":0,\"places\":{\"grp_a\":[1,2,3]}}").unwrap();
    assert!(kept(&folder, View::Friends).is_empty(), "another layout's places are not these");
    let _ = std::fs::remove_dir_all(&folder);
}

/// The marks draw on both of this computer's GPUs, compiled as a release build compiles them, a near ball over a far one.
#[test]
fn the_marks_draw_on_every_gpu_of_the_window() {
    for adapter in orbiters_ui::offscreen::Offscreen::every_window_gpu() {
        let name = adapter.get_info().name;
        let mut gpu = orbiters_ui::offscreen::Offscreen::on(adapter).unwrap();
        let ctx = egui::Context::default();
        let ball = |r: f32, color: [u8; 4]| Mark { a: [50.0, 50.0], b: [0.0; 2], size: [r, 1.0], color: [color, [0, 0, 0, 255]], kind: gpu::BALL, ..Default::default() };
        let line = Mark { a: [0.0, 90.0], b: [100.0, 90.0], size: [3.0, 3.0], color: [[0, 0, 255, 255]; 2], kind: gpu::LINK, ..Default::default() };
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(100.0, 100.0))), ..Default::default() };
        let image = gpu.frame(&ctx, raw, |ui| {
            let corner = Mark { a: [0.0, 0.0], size: [16.0, 0.0], color: [[255, 255, 255, 255]; 2], kind: gpu::FLAT, ..Default::default() };
            let marks = vec![line, ball(30.0, [255, 0, 0, 255]), ball(12.0, [0, 255, 0, 255]), corner];
            Canvas::new(ui.ctx(), None, 1).draw(ui.painter(), ui.max_rect(), 24.0, 0.0, marks);
        }, true).unwrap().unwrap();
        let at = |x: usize, y: usize| { let c = image.pixels[y * image.width() + x]; [c.r(), c.g(), c.b()] };
        assert!(at(50, 50)[1] > 150 && at(50, 50)[0] < 90, "{name}: the near one is over the far one: {:?}", at(50, 50));
        assert!(at(70, 50)[0] > 100 && at(70, 50)[1] < 90, "{name}: {:?}", at(70, 50));
        assert!(at(20, 90)[2] > 200, "{name}: {:?}", at(20, 90));
        // A mark in the frame's corner stays inside it.
        assert!(at(1, 1)[0] < 40 && at(9, 9)[0] > 200, "{name}: {:?} {:?}", at(1, 1), at(9, 9));
    }
}
