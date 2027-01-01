//! The page and its editor worked as a person works them, a frame at a time: by the keyboard alone, and what is over what.
//! What it asks of the service is written down and reaches none.

use super::tests::{flow, signed_in, watch};
use super::*;
use crate::backend::Backend;
use crate::pages::capture::tests::Recorder;
use crate::state::Snapshot;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput};
use std::sync::Arc;

pub(super) struct Window {
    pub ctx: egui::Context,
    recorder: Arc<Recorder>,
    pub snap: Snapshot,
    pub state: State,
    pub launcher: crate::pages::launcher::State,
    toasts: orbiters_ui::toast::Toasts,
    time: f64,
    /// How long until the window would draw again by itself, as the last frame left it.
    pub rests_for: std::time::Duration,
    /// What the last frame wrote, and how far down.
    pub texts: Vec<(String, f32)>,
}

fn written(shape: &egui::Shape, into: &mut Vec<(String, f32)>) {
    match shape {
        egui::Shape::Vec(all) => all.iter().for_each(|s| written(s, into)),
        egui::Shape::Text(t) => into.push((t.galley.text().to_string(), t.pos.y)),
        _ => {}
    }
}

impl Window {
    pub fn new(snap: Snapshot) -> Self {
        Self::on(snap, Tab::Flows)
    }

    pub fn on(snap: Snapshot, tab: Tab) -> Self {
        widgets::watch_controls();
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        let mut w = Self { ctx, recorder: Arc::default(), snap, state: State { tab, ..Default::default() }, launcher: Default::default(), toasts: Default::default(), time: 0.0, rests_for: Default::default(), texts: Vec::new() };
        w.settle();
        // Whether this member has ChatGPT's tab is asked once a visit, whatever else is on the page.
        let said = w.said();
        assert_eq!(said.iter().filter(|s| *s == "ChatGpt").count(), 1, "{said:?}");
        w.recorder.said.lock().unwrap().extend(said.into_iter().filter(|s| s != "ChatGpt"));
        w
    }

    pub fn frame(&mut self, events: Vec<Event>) {
        self.time += 1.0 / 60.0;
        let input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0))), time: Some(self.time), events, ..Default::default() };
        let ctl: Arc<dyn Backend> = self.recorder.clone();
        let (snap, toasts, state, launcher) = (&self.snap, &mut self.toasts, &mut self.state, &mut self.launcher);
        let mut output = self.ctx.run_ui(input, |ui| {
            let mut cx = Cx { ctl: &ctl, snap, toasts: &mut *toasts, entered: 0.0, visit: 1, windowed: true, gpu: None, top: 0.0, go: None };
            show(ui, &mut cx, state, launcher);
        });
        output.textures_delta.clear();
        self.texts.clear();
        output.shapes.iter().for_each(|s| written(&s.shape, &mut self.texts));
        self.rests_for = output.viewport_output.get(&egui::ViewportId::ROOT).map_or(std::time::Duration::MAX, |v| v.repaint_delay);
    }

    pub fn settle(&mut self) {
        for _ in 0..70 {
            self.frame(Vec::new());
        }
    }

    /// It asks for no frame by itself once `what` stands; if it does, who asked is said.
    fn stands(&mut self, what: &str) {
        let rests = self.rests_for;
        if rests < std::time::Duration::from_secs(1) {
            // (Egui knows who asked for a frame in that frame.)
            self.frame(Vec::new());
            let who: Vec<_> = self.ctx.repaint_causes().iter().map(|c| format!("{}:{} {}", c.file, c.line, c.reason)).collect();
            panic!("{what}: {rests:?}, asked for by {who:?}");
        }
    }

    pub fn key(&mut self, key: Key) {
        for pressed in [true, false] {
            self.frame(vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE }]);
        }
        self.frame(Vec::new());
    }

    pub fn click(&mut self, at: Pos2) {
        for pressed in [true, false] {
            self.frame(vec![Event::PointerMoved(at), Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }]);
        }
        self.settle();
    }

    pub fn at(&self, label: &str) -> Rect {
        widgets::control(&self.ctx, label).unwrap_or_else(|| panic!("{label} is drawn")).0
    }

    /// Where the keyboard is.
    pub fn focus(&self) -> Option<Rect> {
        self.ctx.memory(|m| m.focused()).and_then(|id| self.ctx.read_response(id)).map(|r| r.rect)
    }

    pub fn is_on(&self, label: &str) -> bool {
        let to = self.at(label);
        self.focus().is_some_and(|r| (r.center() - to.center()).length() < 3.0)
    }

    /// Tab until the keyboard is on `label`.
    pub fn tab_to(&mut self, label: &str) {
        for _ in 0..80 {
            if self.is_on(label) {
                return;
            }
            self.key(Key::Tab);
        }
        panic!("Tab never comes to {label}; the keyboard is at {:?}, it is at {:?}", self.focus(), self.at(label));
    }

    pub fn said(&self) -> Vec<String> {
        std::mem::take(&mut *self.recorder.said.lock().unwrap())
    }
}

/// New flow, a start, what it does, then away: no pointer. What a key opens takes the keyboard, so the first answer needs no Tab.
#[test]
fn the_keyboard_alone_makes_a_flow() {
    let (snap, _) = signed_in();
    let mut w = Window::new(snap);
    w.tab_to("New flow");
    w.key(Key::Enter);
    w.settle();
    assert!(w.state.editor().is_some());
    assert!(w.said().is_empty(), "nothing is kept before it is whole");
    w.tab_to("Comes online");
    w.key(Key::Space);
    w.settle();
    let tell = if cfg!(target_os = "macos") { "Tell me" } else { "Tell me in VR" };
    assert!(w.is_on(tell), "what it does is asked next, the keyboard on its first answer: {:?}", w.focus());
    w.key(Key::Enter);
    w.settle();
    let said = w.said();
    assert_eq!(said.len(), 1, "kept once, by itself: {said:?}");
    assert!(said[0].starts_with("SaveFlow") && said[0].contains("on: true") && said[0].contains("Online"), "{said:?}");
    // Escape folds what is open, then closes the window; the keyboard is the page's again.
    for _ in 0..3 {
        w.key(Key::Escape);
        w.settle();
    }
    assert!(w.state.editor().is_none(), "closed");
    w.tab_to("New flow");
}

/// A row's own switch and the row itself, by key.
#[test]
fn a_row_is_switched_and_opened_by_key() {
    let (mut snap, me) = signed_in();
    snap.automations.account = Some(me.clone());
    snap.automations.flows = vec![flow(7, &me)];
    let title = flows::plain(&snap.automations.flows[0].sentence());
    let mut w = Window::new(snap);
    w.tab_to(&title);
    w.key(Key::Tab);
    w.key(Key::Space);
    assert_eq!(w.said(), ["FlowOn { id: 7, on: false }"]);
    w.tab_to(&title);
    w.key(Key::Enter);
    w.settle();
    assert_eq!(w.state.editor().map(|e| e.flow.id), Some(7));
    assert!(w.said().is_empty(), "opening it changes nothing");
}

/// The editor is over the page: what is under it takes neither a press nor the keyboard; a menu is over the editor, and Escape
/// takes the topmost away alone.
#[test]
fn what_is_over_takes_the_press_and_escape() {
    let (mut snap, me) = signed_in();
    snap.automations.account = Some(me.clone());
    snap.automations.flows = (1..=9).map(|id| flow(id, &me)).collect();
    snap.friend_watch.watches = vec![watch(&me, true)];
    let mut w = Window::new(snap);
    let new = w.at("New flow");
    w.state.stage(Rect::from_center_size(egui::pos2(640.0, 300.0), vec2(600.0, 72.0)), Some(flow(2, &me)));
    w.settle();
    // Tab goes round in the window over the page.
    for _ in 0..60 {
        w.key(Key::Tab);
        assert!(w.focus().is_none_or(|r| r != new), "the page under it has the keyboard");
    }
    // The menu of how long it runs.
    let runs = w.at("Until I turn it off");
    w.click(runs.center());
    assert!(popup::any_open(&w.ctx), "its menu is open");
    w.key(Key::Escape);
    w.settle();
    assert!(!popup::any_open(&w.ctx) && w.state.editor().is_some(), "Escape closed the menu alone");
    // A press beside the window closes it, and does nothing on what is there.
    w.click(egui::pos2(12.0, 780.0));
    assert!(w.state.editor().is_none());
    assert!(w.said().is_empty(), "nothing was changed: {:?}", w.said());
}

/// How a try went stands under a long flow, out of sight until it is there: it comes into view by itself.
#[test]
fn how_a_try_went_comes_into_view() {
    let (mut snap, me) = signed_in();
    snap.automations.account = Some(me.clone());
    snap.automations.tried = Some(crate::automations_view::Tried { token: 5, at: 1_700_000_000, with: None, would_not: None });
    let checks = (1..=5).map(|n| Check::There(Condition::MoreThan { players: n })).collect();
    let mut w = Window::new(snap);
    w.state.stage(Rect::from_center_size(egui::pos2(640.0, 300.0), vec2(600.0, 72.0)), Some(Flow { only_if: checks, ..flow(2, &me) }));
    w.settle();
    let runs = w.at("Until I turn it off");
    assert!(runs.top() > 760.0, "the end of the flow is out of sight: {runs:?}");
    w.state.editor().unwrap().stage_tried(5);
    w.settle();
    let now = w.at("Until I turn it off");
    assert!(now.bottom() < 690.0, "it came up with the words under it: {now:?}");
}

/// Nothing moves once it stands: the empty page, the list, and the editor on a flow each ask for no frame.
#[test]
fn the_page_rests_once_it_stands() {
    let (mut snap, me) = signed_in();
    let mut w = Window::new(snap.clone());
    w.settle();
    w.stands("empty");
    snap.automations.account = Some(me.clone());
    snap.automations.flows = vec![flow(1, &me), Flow { on: false, ..flow(2, &me) }];
    let mut w = Window::new(snap);
    w.settle();
    w.stands("the list");
    w.state.stage(Rect::from_center_size(egui::pos2(640.0, 300.0), vec2(600.0, 72.0)), Some(flow(2, &me)));
    w.settle();
    w.settle();
    w.stands("the editor");
}

/// Deleted by key: the keyboard is on its Undo, which puts the same one back; left alone it goes by itself, and takes no press then.
#[test]
fn what_was_deleted_can_be_undone_for_a_while() {
    let (mut snap, me) = signed_in();
    snap.automations.account = Some(me.clone());
    snap.automations.flows = vec![flow(7, &me)];
    let title = flows::plain(&snap.automations.flows[0].sentence());
    let mut w = Window::new(snap.clone());
    let delete = |w: &mut Window| {
        w.snap.automations.flows = snap.automations.flows.clone();
        w.settle();
        w.tab_to(&title);
        // Its switch, then its menu.
        w.key(Key::Tab);
        w.key(Key::Tab);
        w.key(Key::Enter);
        w.settle();
        w.tab_to("Delete");
        w.key(Key::Enter);
        // As the service answers.
        w.snap.automations.flows.clear();
        w.settle();
        assert_eq!(w.said(), ["RemoveFlow { id: 7 }"]);
    };
    delete(&mut w);
    assert!(w.is_on("Undo"), "{:?}", w.focus());
    w.key(Key::Enter);
    assert_eq!(w.said(), ["BackFlow { id: 7 }"]);
    w.settle();
    assert!(w.state.gone.is_none(), "it leaves once pressed");
    delete(&mut w);
    // The keyboard goes elsewhere, and so does it.
    w.key(Key::Tab);
    for _ in 0..60 * 12 {
        w.frame(Vec::new());
    }
    assert!(w.state.gone.is_none());
    assert!(w.said().is_empty());
    w.stands("the page");
}

/// "And if" is "Or if" a press later, and "Otherwise" asks what to do: by key, kept with Save as every change of a flow there already is.
#[test]
fn two_checks_may_be_either_and_otherwise_does_something() {
    let (mut snap, me) = signed_in();
    snap.automations.account = Some(me.clone());
    let both = Flow { only_if: vec![Check::Clock(Clock::Playing), Check::Clock(Clock::Days { days: vec![5] })], ..flow(4, &me) };
    let title = flows::plain(&both.sentence());
    snap.automations.flows = vec![both];
    let mut w = Window::new(snap);
    w.tab_to(&title);
    w.key(Key::Enter);
    w.settle();
    w.tab_to("And if");
    w.key(Key::Space);
    w.settle();
    assert!(w.is_on("Or if"), "the keyboard stays where it was");
    w.tab_to("Otherwise…");
    w.key(Key::Enter);
    w.settle();
    w.key(Key::Enter);
    w.settle();
    assert!(w.said().is_empty(), "nothing is kept before Save");
    w.tab_to("Save");
    w.key(Key::Enter);
    w.settle();
    let said = w.said();
    assert!(said.len() == 1 && said[0].contains("Or {") && said[0].contains("otherwise: [Tell"), "{said:?}");
}

/// A flow the person starts has Run where the others have their switch; it is not one that runs on its own.
#[test]
fn a_flow_started_by_hand_has_a_run_button() {
    let (mut snap, me) = signed_in();
    snap.automations.account = Some(me.clone());
    snap.automations.flows = vec![Flow { start: Start::Press, ..flow(3, &me) }];
    assert_eq!(on(&snap), 0);
    let mut w = Window::new(snap);
    w.tab_to("Run");
    w.key(Key::Enter);
    assert_eq!(w.said(), ["RunFlow { id: 3 }"]);
}

fn asked(id: u64, name: &str, account: &str) -> Flow {
    Flow { start: Start::Asked { name: name.into(), takes: None }, ..flow(id, account) }
}

/// Who Orbiters does not have it for sees nothing of it: no tab, and no word of it among what a flow starts by or does.
#[test]
fn without_it_the_page_says_nothing_of_chatgpt() {
    for allowed in [false, true] {
        let (mut snap, me) = signed_in();
        snap.automations.account = Some(me.clone());
        snap.automations.chatgpt.allowed = allowed;
        let mut w = Window::new(snap);
        assert_eq!(widgets::control(&w.ctx, "ChatGPT").is_some(), allowed);
        w.tab_to("New flow");
        w.key(Key::Enter);
        w.settle();
        assert_eq!(widgets::control(&w.ctx, "ChatGPT asks").is_some(), allowed);
        w.tab_to("Comes online");
        w.key(Key::Space);
        w.settle();
        assert_eq!(widgets::control(&w.ctx, "Draft an event").is_some(), allowed);
    }
}

/// The tab by key: the one switch, a flow's own switch, and one to start with, which is kept and turned on by a press alone.
#[test]
fn chatgpt_may_press_what_was_turned_on_by_a_press() {
    let (mut snap, me) = signed_in();
    snap.automations.account = Some(me.clone());
    snap.automations.chatgpt.allowed = true;
    let mut w = Window::new(snap.clone());
    w.tab_to("ChatGPT");
    w.key(Key::Space);
    w.settle();
    assert!(w.said().is_empty(), "looking at it turns nothing on");
    w.tab_to("Say good night");
    w.key(Key::Enter);
    w.settle();
    assert!(w.state.editor().is_some_and(|e| e.flow.start.asked() && !e.flow.on));
    assert!(w.said().is_empty(), "nothing is kept before the press");
    w.tab_to("Turn on");
    w.key(Key::Enter);
    w.settle();
    let said = w.said();
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].starts_with("SaveFlow") && said[0].contains("Good night") && said[0].contains("on: true"), "{said:?}");

    // With one there: it is not among those that run on their own, and its switch is its own.
    snap.automations.flows = vec![asked(3, "Good night", &me)];
    assert_eq!(on(&snap), 0);
    let title = flows::plain(&snap.automations.flows[0].sentence());
    let mut w = Window::new(snap);
    w.tab_to("ChatGPT");
    w.key(Key::Space);
    w.settle();
    w.tab_to(&title);
    w.key(Key::Tab);
    w.key(Key::Space);
    assert_eq!(w.said(), ["FlowOn { id: 3, on: false }"]);
}

fn with_vrcnext() -> (Snapshot, String) {
    use crate::automations_view::{Ours, Own, Reads, Theirs, Vrcnext};
    let (mut snap, me) = signed_in();
    snap.automations.account = Some(me.clone());
    snap.automations.flows = vec![flow(7, &me)];
    let theirs = |id: &str, not: Vec<String>, shared: Vec<String>| Theirs { id: id.into(), name: format!("Theirs {id}"), on: true, flows: if not.is_empty() { vec![flow(0, "")] } else { vec![] }, not, asks: false, loose: false, shared };
    let theirs = vec![theirs("a", vec![], vec!["Party".into()]), theirs("b", vec!["Heart rate".into()], vec![])];
    snap.automations.vrcnext = Some(Vrcnext { file: Reads::Known, open: false, theirs, ours: vec![Ours { own: Own::Flow(7), not: vec!["A block".into()], full: None, shared: vec![] }] });
    (snap, me)
}

/// Without VRCNext on this computer the page has no tabs. With it, the tab by key: what is there is asked for at once and again every few
/// seconds, only while the tab is on show; the one flow that fits has the one button, and as its switch is another's too, it asks first.
#[test]
fn the_vrcnext_tab_moves_what_fits_and_asks_first_when_a_switch_is_shared() {
    let (mut snap, _) = with_vrcnext();
    let there = snap.automations.vrcnext.take();
    let mut w = Window::new(snap.clone());
    assert!(widgets::control(&w.ctx, "VRCNext").is_none(), "no VRCNext, no tab");
    snap.automations.vrcnext = there;
    w = Window::new(snap);
    assert!(w.said().is_empty(), "nothing is asked for on the other tab");
    w.tab_to("VRCNext");
    w.key(Key::Space);
    w.settle();
    assert_eq!(w.said(), ["Vrcnext"]);
    assert!(w.rests_for <= std::time::Duration::from_secs(6), "it looks again: {:?}", w.rests_for);
    assert!(widgets::control(&w.ctx, "Move to VRCNext").is_none(), "what does not fit has no button");
    w.tab_to("Move to N4N0");
    w.key(Key::Enter);
    w.settle();
    assert!(w.said().is_empty(), "it asks first");
    w.tab_to("Move anyway");
    w.key(Key::Enter);
    w.settle();
    assert_eq!(w.said(), ["Bring { theirs: \"a\" }"]);
    for _ in 0..60 * 6 {
        w.frame(Vec::new());
    }
    assert!(w.said().contains(&"Vrcnext".to_string()));
    w.tab_to("List");
    w.key(Key::Space);
    w.said();
    for _ in 0..60 * 8 {
        w.frame(Vec::new());
    }
    assert!(w.said().is_empty(), "off show, nothing looks");
}

/// A move that waits is cancelled, one that is done is undone, and of one that is on in both the person says which stays. On the list of
/// flows, that one opens the question, not the editor. A file not known here has no button at all.
#[test]
fn a_move_is_cancelled_undone_and_chosen() {
    use crate::automations_view::{Moving, Reads};
    use orbiters_n4n0_core::flows::moves::{Hold, Stage, Way};
    let (mut snap, me) = with_vrcnext();
    let moving = |id, way, stage, theirs: &str, ours: Vec<u64>| Moving { id, way, stage, name: "It".into(), at: 0, theirs: theirs.into(), ours, hold: (stage == Stage::Waiting).then_some(Hold::Open) };
    snap.automations.moves = vec![moving(1, Way::Here, Stage::Waiting, "a", vec![]), moving(2, Way::There, Stage::Done, "gone", vec![3])];
    let mut w = Window::new(snap.clone());
    w.state.stage_vrcnext();
    w.settle();
    w.said();
    assert!(widgets::control(&w.ctx, "Move to N4N0").is_none(), "it moves already");
    w.tab_to("Cancel");
    w.key(Key::Enter);
    w.tab_to("Undo");
    w.key(Key::Enter);
    assert_eq!(w.said(), ["MoveStop { id: 1 }", "MoveBack { id: 2 }"]);

    snap.automations.flows = vec![Flow { on: false, ..flow(7, &me) }];
    snap.automations.moves = vec![moving(4, Way::Here, Stage::Both, "a", vec![7])];
    let title = flows::plain(&snap.automations.flows[0].sentence());
    let mut w = Window::new(snap.clone());
    w.tab_to(&title);
    w.key(Key::Enter);
    w.settle();
    assert!(w.state.editor().is_none());
    w.said();
    w.tab_to("The one in VRCNext");
    w.key(Key::Enter);
    assert_eq!(w.said(), ["MoveKeep { id: 4, way: There }"]);

    snap.automations.moves = vec![moving(2, Way::There, Stage::Done, "gone", vec![3])];
    snap.automations.vrcnext.as_mut().unwrap().file = Reads::Strange;
    let mut w = Window::new(snap);
    w.state.stage_vrcnext();
    w.settle();
    for label in ["Move to N4N0", "Move to VRCNext", "Undo"] {
        assert!(widgets::control(&w.ctx, label).is_none(), "{label}");
    }
}

fn shown(id: u64, state: crate::osc_routes_view::State) -> crate::osc_routes_view::Shown {
    use orbiters_n4n0_core::routes::{From, Place, Route};
    let route = Route { id, on: true, name: format!("Route {id}"), ..Route::new(From::Port { port: 9020, others: false, only: None }, Place::Avatar) };
    crate::osc_routes_view::Shown { route, state }
}

/// The page of someone with no route has no OSC tab; asked for, it is there, and by keyboard alone a route is made, whose tab then
/// stays, signed in to VRChat or not.
#[test]
fn a_route_is_made_and_its_tab_stays() {
    use crate::osc_routes_view::State as Goes;
    let (snap, _) = signed_in();
    let mut w = Window::new(snap.clone());
    assert!(widgets::control(&w.ctx, "OSC").is_none(), "the page is no busier");
    w.state.show_osc();
    w.settle();
    assert!(w.said().is_empty(), "nothing is watched where nothing runs");
    w.tab_to("New route");
    w.key(Key::Enter);
    w.settle();
    w.tab_to("route-port");
    w.frame(vec![Event::Text("9020".into())]);
    w.settle();
    w.tab_to("Turn on");
    w.key(Key::Enter);
    w.settle();
    let said = w.said();
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].starts_with("Save") && said[0].contains("port: 9020, others: false") && said[0].contains("on: true") && said[0].contains("place: Avatar"), "{said:?}");

    let mut snap = crate::state::Snapshot::new(orbiters_core::settings::Settings::default());
    snap.osc_routes.routes = vec![shown(3, Goes::Runs { beside: None })];
    let mut w = Window::new(snap);
    w.state.show_osc();
    w.settle();
    assert!(w.said().iter().all(|s| s == "Watch"), "its values are asked for while it shows");
    assert!(w.rests_for < std::time::Duration::from_secs(2));
}

/// A row opens in place, is muted, switched and deleted; a port that is taken has its way out beside it.
#[test]
fn a_route_s_row_does_what_it_says() {
    use crate::osc_routes_view::State as Goes;
    let (mut snap, _) = signed_in();
    snap.osc_routes.routes = vec![shown(3, Goes::Runs { beside: None }), shown(4, Goes::Taken { port: 9020, program: Some("Mixer".into()), free: Some(9021) })];
    let mut w = Window::new(snap);
    w.state.show_osc();
    w.settle();
    w.said();
    let said = |w: &Window| -> Vec<String> { w.said().into_iter().filter(|s| s != "Watch").collect() };
    w.tab_to("Mute");
    w.key(Key::Enter);
    w.tab_to("Use port 9021");
    w.key(Key::Enter);
    let all = said(&w);
    assert_eq!(all[0], "Mute { id: 3, muted: true }");
    assert!(all[1].starts_with("Save") && all[1].contains("port: 9021") && all[1].contains("id: 4"), "{all:?}");
    assert!(widgets::control(&w.ctx, "Port 9020").is_none());
    w.tab_to("Route 3");
    w.key(Key::Enter);
    w.settle();
    assert!(widgets::control(&w.ctx, "Port 9020").is_some(), "its blocks show");
    w.tab_to("Mute all");
    w.key(Key::Enter);
    assert_eq!(said(&w), ["MuteAll(true)"]);
}

/// A route that turned itself off is kept on from its row, or from its editor; one that takes what the avatar says never does, and has no
/// such switch.
#[test]
fn a_route_that_went_in_a_circle_is_kept_on() {
    use crate::osc_routes_view::State as Goes;
    use orbiters_n4n0_core::routes::{From, Route};
    let (mut snap, _) = signed_in();
    snap.osc_routes.routes = vec![shown(3, Goes::Off)];
    let route = &mut snap.osc_routes.routes[0].route;
    (route.on, route.circled) = (false, true);
    let route = route.clone();
    let mut w = Window::new(snap);
    w.state.show_osc();
    w.settle();
    w.said();
    w.tab_to("Keep it on");
    w.key(Key::Enter);
    assert_eq!(w.said(), ["KeepOn(3)"]);
    let edits = |w: &mut Window, route: &Route| {
        w.state.show_osc().stage_editor(Rect::from_min_size(Pos2::ZERO, vec2(100.0, 40.0)), Some(route.clone()));
        w.settle();
    };
    edits(&mut w, &route);
    let stays = |w: &Window| w.state.osc.editor.as_ref().unwrap().route().0.stays_on;
    assert!(!stays(&w));
    let switch = w.at("route-stops");
    w.click(switch.center());
    assert!(stays(&w));
    edits(&mut w, &Route { from: From::Avatar, ..route });
    assert!(widgets::control(&w.ctx, "route-stops").is_none());
}

/// Other devices are heard only after a press that says what Windows will ask.
#[test]
fn other_devices_are_a_press_of_their_own() {
    use crate::osc_routes_view::State as Goes;
    let (mut snap, _) = signed_in();
    snap.osc_routes.routes = vec![shown(3, Goes::Off)];
    let route = snap.osc_routes.routes[0].route.clone();
    let mut w = Window::new(snap);
    w.state.show_osc().stage_editor(Rect::from_min_size(Pos2::ZERO, vec2(100.0, 40.0)), Some(route)).stage(osc_editor::Block::From, true);
    w.settle();
    let heard = |w: &Window| w.state.osc.editor.as_ref().unwrap().route().0.from;
    assert!(matches!(heard(&w), orbiters_n4n0_core::routes::From::Port { others: false, .. }), "asking is not yes");
    let yes = w.at("Hear other devices");
    w.click(yes.center());
    assert!(matches!(heard(&w), orbiters_n4n0_core::routes::From::Port { others: true, .. }));
}

/// Lights go to this computer's programs until a press of its own says what Windows may ask.
#[test]
fn a_network_is_told_only_after_a_press_of_its_own() {
    use orbiters_n4n0_core::routes::{From, How, Place, Reach, Route};
    let (snap, _) = signed_in();
    let mut w = Window::new(snap);
    let route = Route { id: 3, ..Route::new(From::Avatar, Place::Lights { how: How::ArtNet, universe: 1, to: Reach::Here }) };
    w.state.show_osc().stage_editor(Rect::from_min_size(Pos2::ZERO, vec2(100.0, 40.0)), Some(route)).stage(osc_editor::Block::To(0), true);
    w.settle();
    let there = |w: &Window| w.state.osc.editor.as_ref().unwrap().route();
    assert!(matches!(there(&w), (Route { to, .. }, Some(_)) if matches!(to[0].place, Place::Lights { to: Reach::Here, .. })), "asking is not yes");
    let yes = w.at("Tell the network");
    w.click(yes.center());
    assert!(matches!(there(&w), (Route { to, .. }, None) if matches!(to[0].place, Place::Lights { to: Reach::All, .. })));
}

/// The knob turned while the editor waits for one is the one chosen, and its range becomes the avatar's.
#[test]
#[cfg(any(windows, target_os = "macos"))]
fn the_knob_turned_is_the_one_meant() {
    use crate::osc_routes_view::Devices;
    use orbiters_n4n0_core::routes::{midi::{Moved, What}, From, Place, Route};
    let (mut snap, _) = signed_in();
    let knob = |n| Some(("Pads".to_string(), Moved { channel: 2, what: What::Control(7), value: 90 }, n));
    snap.osc_routes.devices = Some(Devices { here: true, ins: vec!["Pads".into()], outs: Vec::new(), moved: knob(4) });
    let mut w = Window::new(snap.clone());
    let route = Route { id: 3, ..Route::new(From::Midi { name: String::new() }, Place::Avatar) };
    w.state.show_osc().stage_editor(Rect::from_min_size(Pos2::ZERO, vec2(100.0, 40.0)), Some(route)).stage(osc_editor::Block::From, false);
    w.settle();
    let there = |w: &Window| w.state.osc.editor.as_ref().unwrap().route().0;
    assert_eq!(there(&w).from, From::Midi { name: String::new() }, "what moved before it was asked for is not the one");
    assert!(w.said().iter().any(|s| s == "Learn(true)"));
    snap.osc_routes.devices.as_mut().unwrap().moved = knob(5);
    w.snap = snap;
    w.settle();
    let r = there(&w);
    assert_eq!((&r.from, r.only.as_str()), (&From::Midi { name: "Pads".into() }, "2/control/7"));
    assert_eq!(r.change.scale.map(|s| (s.from, s.to)), Some(([0.0, 127.0], [0.0, 1.0])));
}

/// Nobody signed in: the list is there and works, and what needs VRChat says on its row, and once over the list with the way to sign in, that it
/// waits. The same where VRChat is used through another of the member's computers.
#[test]
fn without_vrchat_the_list_works_and_says_what_waits() {
    let (mut snap, me) = signed_in();
    let free = Flow { id: 2, account: me.clone(), on: true, ..Flow::new(Start::Every { minutes: 60 }, vec![Step::Tell { text: "Stretch".into() }]) };
    snap.automations.flows = vec![flow(1, &me), free];
    snap.automations.account = Some(me);
    snap.launcher.source = Default::default();
    let mut w = Window::new(snap.clone());
    assert_eq!(on(&w.snap), 1, "the one that runs");
    let waits = |w: &Window| w.texts.iter().filter(|t| t.0.starts_with("Waits")).map(|t| t.0.clone()).collect::<Vec<_>>();
    w.settle();
    assert_eq!(waits(&w), ["Waits until you sign in to VRChat"]);
    assert!(widgets::control(&w.ctx, "Sign in to VRChat").is_some());
    w.click(w.at("New flow").center());
    assert!(w.state.editor().is_some());

    snap.vrchat_login.through = Some(crate::controller::vrchat_login::Through { device: "d1".into(), name: "Desk".into(), live: true, acts: Default::default() });
    let mut w = Window::new(snap);
    w.settle();
    assert_eq!(waits(&w), ["Waits: VRChat is used through Desk"]);
}
