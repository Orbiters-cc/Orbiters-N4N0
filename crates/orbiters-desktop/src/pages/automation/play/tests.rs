//! The playground worked as a person works it, a frame at a time: by the pointer, by the keyboard, and at rest.

use super::super::tests::{flow, signed_in, watch};
use super::super::window_tests::Window;
use super::super::Tab;
use super::*;
use egui::{Event, Key as Code, Modifiers, PointerButton};
use orbiters_n4n0_core::flows::{Sound, Went};

#[path = "tests/mine.rs"]
mod mine;

fn tell(text: &str) -> Step {
    Step::Tell { text: text.into() }
}

fn sound() -> Step {
    Step::Sound { sound: Sound::Notice }
}

/// The page on its playground, with these flows of the account's.
fn window(flows: impl FnOnce(&str) -> Vec<Flow>) -> Window {
    let (mut snap, me) = signed_in();
    snap.automations.flows = flows(&me);
    snap.automations.account = Some(me);
    let w = Window::on(snap, Tab::Play);
    w.said();
    w
}

fn mouse(at: Pos2, pressed: bool, modifiers: Modifiers) -> Vec<Event> {
    vec![Event::PointerMoved(at), Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers }]
}

/// Takes what is at `from` to `to` and holds it there.
fn hold(w: &mut Window, from: Pos2, to: Pos2, modifiers: Modifiers) {
    w.frame(vec![Event::PointerMoved(from)]);
    w.frame(mouse(from, true, modifiers));
    for i in 1..=8 {
        w.frame(vec![Event::PointerMoved(from + (to - from) * (i as f32 / 8.0))]);
    }
    for _ in 0..30 {
        w.frame(Vec::new());
    }
}

fn drag(w: &mut Window, from: Pos2, to: Pos2, modifiers: Modifiers) {
    hold(w, from, to, modifiers);
    w.frame(mouse(to, false, modifiers));
    w.settle();
}

fn press(w: &mut Window, key: Code, modifiers: Modifiers) {
    for pressed in [true, false] {
        w.frame(vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }]);
    }
    w.settle();
}

/// Every block of the palette as it is drawn, in every language, in Retro (whose letters are all as wide as each other): no word runs
/// under the value after it, nor out of its block.
#[test]
fn in_retro_no_word_runs_under_the_value_after_it() {
    use orbiters_n4n0_core::flows::Who;
    use orbiters_ui::looks::{self, Looks, Theme};
    let looks = Looks { theme: Theme::Retro { color: egui::Color32::from_rgb(0x2b, 0xe3, 0x6a), pictures: true }, ..Looks::default() };
    let seen = |language: orbiters_i18n::Language| {
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        let mut launcher = crate::pages::launcher::State::default();
        let mut stills = Vec::new();
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 1e6))), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| {
            stills.clear();
            for (_, thing) in palette::blocks(&Who::Anyone, true).0 {
                let flow = match thing {
                    palette::Thing::Start(start) => Flow::new(start, Vec::new()),
                    palette::Thing::Step(step) => Flow::new(Start::Press, vec![step]),
                };
                for zoom in [1.0, 0.65, ZOOMS[0]] {
                    let still = still::Still::of(ui, &flow, layout::W);
                    let at = pos2(0.0, stills.len() as f32 * 400.0);
                    still.paint(ui.painter(), &mut launcher, at, zoom);
                    stills.push((still, at, zoom));
                }
            }
        });
        out.textures_delta.clear();
        let mut drawn: Vec<(String, Rect)> = Vec::new();
        fn gather(s: &egui::Shape, into: &mut Vec<(String, Rect)>) {
            match s {
                egui::Shape::Vec(all) => all.iter().for_each(|s| gather(s, into)),
                egui::Shape::Text(t) => into.push((t.galley.text().to_string(), t.galley.rect.translate(t.pos.to_vec2()))),
                _ => {}
            }
        }
        out.shapes.iter().for_each(|s| gather(&s.shape, &mut drawn));
        let mut words = 0;
        for (still, at, zoom) in &stills {
            for line in &still.laid.lines {
                let on = |r: Rect| Rect::from_min_size(*at + (line.rect.min.to_vec2() + r.min.to_vec2()) * *zoom, r.size() * *zoom);
                for (i, piece) in line.pieces.iter().enumerate().filter(|(_, p)| p.field.is_none()) {
                    let here = on(piece.rect);
                    let (_, word) = drawn.iter().find(|(t, r)| *t == piece.text && (r.left() - here.left()).abs() < 1.0 && here.y_range().contains(r.center().y)).unwrap_or_else(|| panic!("{language:?}: {:?} is drawn", piece.text));
                    let next = line.pieces.get(i + 1).filter(|n| n.rect.top() == piece.rect.top());
                    let end = next.map_or(at.x + line.rect.right() * *zoom, |n| on(n.rect).left());
                    assert!(word.right() <= end, "{language:?} at {zoom}: {:?} ends at {}, what follows begins at {end}", piece.text, word.right());
                    words += 1;
                }
            }
        }
        assert!(words > 100, "{language:?}: {words}");
    };
    for language in orbiters_i18n::Language::ALL {
        orbiters_ui::faces::in_face(orbiters_ui::faces::RETRO, || looks::with(looks, || orbiters_i18n::in_language(language, || seen(language))));
    }
}

const CTRL: Modifiers = Modifiers { alt: false, ctrl: true, shift: false, mac_cmd: false, command: true };

/// The left end of a block, where none of its values is.
fn grip(w: &Window, label: &str) -> Pos2 {
    let r = w.at(label);
    pos2(r.left() + 20.0, r.center().y)
}

fn steps(w: &Window, stack: usize) -> Vec<Step> {
    w.state.play.doc.stacks[stack].drawn().onto(&Flow::new(Start::Press, vec![])).expect("it has a start").steps
}

fn saves(said: &[String]) -> Vec<&String> {
    said.iter().filter(|s| s.starts_with("SaveFlow")).collect()
}

const PING: &str = "Play a sound";

/// The flows there were lie on it by themselves, one beside the other, and nothing of them is changed or kept again.
#[test]
fn the_flows_there_were_are_laid_out_and_left_as_they_were() {
    let mut w = window(|me| (1..=7).map(|i| flow(i, me)).collect());
    let stacks = &w.state.play.doc.stacks;
    assert_eq!(stacks.len(), 7);
    let rects: Vec<Rect> = stacks.iter().map(|s| Rect::from_min_size(pos2(s.at[0], s.at[1]), vec2(W, 90.0))).collect();
    for (i, a) in rects.iter().enumerate() {
        assert!(rects[i + 1..].iter().all(|b| !a.intersects(*b)), "{rects:?}");
    }
    w.settle();
    assert!(w.said().iter().all(|s| s.starts_with("Board")), "at most where they lie");
    // At rest the page asks for no frame.
    assert!(w.rests_for > std::time::Duration::from_secs(20), "{:?}", w.rests_for);
}

/// A flow that is on runs as it was until Update; a block comes from the palette by the pointer and goes back there.
#[test]
fn a_block_is_dragged_in_and_out_and_a_running_flow_waits_for_update() {
    let mut w = window(|me| vec![flow(1, me)]);
    let to = w.at("Add a block").center() + vec2(120.0, 0.0);
    let from = w.at(PING).center();
    drag(&mut w, from, to, Modifiers::NONE);
    assert_eq!(steps(&w, 0), [tell(""), sound()]);
    assert_eq!(saves(&w.said()).len(), 0, "it runs as it was");
    w.click(w.at("Update").center());
    let said = w.said();
    let kept = saves(&said);
    assert!(kept.len() == 1 && kept[0].contains("Sound") && kept[0].contains("id: 1,"), "{said:?}");
    // Back to the palette: away with it.
    w.state.play.sent.clear();
    let from = w.state.play.doc.stacks[0].blocks[1].key;
    let label = w.state.play.laid.values().flat_map(|(_, l)| l.lines.iter()).find(|l| l.key == from).map(|l| l.pieces.iter().map(|p| p.text.as_str()).collect::<Vec<_>>().join(" ")).unwrap();
    let (from, to) = (grip(&w, &label), w.at("Stop repeating").center());
    drag(&mut w, from, to, Modifiers::NONE);
    assert_eq!(steps(&w, 0), [tell("")]);
    press(&mut w, Code::Z, CTRL);
    assert_eq!(steps(&w, 0), [tell(""), sound()], "Undo brings it back");
    press(&mut w, Code::Z, Modifiers { shift: true, ..CTRL });
    assert_eq!(steps(&w, 0), [tell("")]);
    // Undo over the stack: as it runs.
    press(&mut w, Code::Z, CTRL);
    assert_eq!(steps(&w, 0).len(), 2);
}

/// Ctrl+F goes to the search with nothing chosen; what is typed there finds a block of the other side too, and Enter lays it down.
#[test]
fn a_block_is_found_by_its_name() {
    let mut w = window(|_| vec![]);
    press(&mut w, Code::F, CTRL);
    w.frame(vec![Event::Text("play a sound".into())]);
    w.settle();
    press(&mut w, Code::Enter, Modifiers::NONE);
    assert!(w.state.play.doc.stacks.len() == 1 && w.state.play.doc.stacks[0].blocks[0].step == sound(), "{:?}", w.state.play.doc.stacks);
    assert!(w.state.play.search.is_empty());
}

/// A switch still without a name takes what is typed as its card opens, with no press on the field.
#[test]
fn a_switch_is_named_as_it_is_laid_down() {
    let mut w = window(|_| vec![]);
    w.click(w.at("Then").center());
    press(&mut w, Code::F, CTRL);
    w.frame(vec![Event::Text("turn a switch".into())]);
    w.settle();
    w.click(w.at("Turn a switch of mine").center());
    w.settle();
    w.frame(vec![Event::Text("Lamp".into())]);
    w.settle();
    let step = &w.state.play.doc.stacks[0].blocks[0].step;
    assert!(matches!(step, Step::Switch { name, .. } if name == "Lamp"), "{step:?}");
}

/// A flow made here is told which one it is, and the board says so at once: opened again it lies there once. So it does when the program
/// closed before that was written.
#[test]
fn a_new_flow_lies_there_once_when_opened_again() {
    let (mut snap, me) = signed_in();
    snap.automations.account = Some(me.clone());
    let mut w = Window::on(snap.clone(), Tab::Play);
    w.said();
    for label in ["I press Run", PING] {
        press(&mut w, Code::F, CTRL);
        w.frame(vec![Event::Text(label.into())]);
        w.settle();
        w.click(w.at(label).center());
    }
    let said = w.said();
    let board = |said: &[String]| said.iter().rev().find_map(|s| s.strip_prefix("Board { board: ")).map(|s| serde_json::from_str::<String>(s.trim_end_matches(" }")).unwrap());
    let early = board(&said).expect("what is drawn is kept");
    assert!(!early.contains("\"of\"") && !saves(&said).is_empty(), "{said:?}");
    let token = w.state.play.sent.values().next().expect("it was sent").token;
    let made = Flow { on: true, ..w.state.play.flow_of(&w.state.play.doc.stacks[0]).unwrap() };
    let made = Flow { id: 7, account: me, ..made };
    let mut next = snap.clone();
    next.automations.flows = vec![made];
    next.automations.saved = Some(crate::automations_view::Saved { token, id: 7 });
    w.snap = next.clone();
    w.settle();
    let said = w.said();
    assert!(saves(&said).is_empty(), "it is kept once: {said:?}");
    let late = board(&said).expect("the board says which flow it is");
    assert!(late.contains("\"of\"") && !late.contains("drawn"), "{late}");
    for board in [early, late] {
        next.automations.board = Some(board);
        let w = Window::on(next.clone(), Tab::Play);
        assert_eq!(w.state.play.doc.stacks.iter().map(|s| s.of).collect::<Vec<_>>(), [Some(Own::Flow(7))]);
        assert!(saves(&w.said()).is_empty());
    }
}

/// Escape while something is held: everything is where it was, and there is nothing to undo.
#[test]
fn escape_puts_back_what_is_held() {
    let mut w = window(|me| vec![Flow { steps: vec![tell("a"), sound()], ..flow(1, me) }]);
    let before = w.state.play.doc.stacks.clone();
    let at = w.state.play.doc.stacks[0].blocks[0].key;
    let r = w.ctx.read_response(Id::unique(("play-block", at))).unwrap().rect;
    let from = pos2(r.left() + 20.0, r.center().y);
    hold(&mut w, from, from + vec2(420.0, 160.0), Modifiers::NONE);
    assert_eq!(w.state.play.doc.stacks[0].blocks.len(), 1, "it is in the hand");
    press(&mut w, Code::Escape, Modifiers::NONE);
    assert!(w.state.play.doc.stacks == before && w.state.play.undo.is_empty());
    w.frame(mouse(from, false, Modifiers::NONE));
    w.settle();
    assert!(w.state.play.doc.stacks == before);
    assert!(w.said().iter().all(|s| s.starts_with("Board")));
}

/// What hangs on nothing is kept with the page and never as a flow; with a start it becomes one, off.
#[test]
fn loose_blocks_are_kept_and_never_run() {
    let mut w = window(|_| vec![]);
    let to = pos2(760.0, 560.0);
    w.click(w.at("Then").center());
    let from = w.at(PING).center();
    drag(&mut w, from, to, Modifiers::NONE);
    let said = w.said();
    assert!(saves(&said).is_empty() && said.iter().any(|s| s.starts_with("Board") && s.contains("sound")), "{said:?}");
    // What starts it, dropped on it.
    let on = w.ctx.read_response(Id::unique(("play-block", w.state.play.doc.stacks[0].blocks[0].key))).unwrap().rect.center();
    w.click(w.at("When").center());
    let from = w.at("Comes online").center();
    drag(&mut w, from, on, Modifiers::NONE);
    assert!(w.state.play.doc.stacks.len() == 1 && w.state.play.doc.stacks[0].start.is_some());
    let said = w.said();
    let kept = saves(&said);
    assert!(kept.len() == 1 && kept[0].contains("on: false") && kept[0].contains("id: 0,"), "{said:?}");
}

/// The rest of a stack goes along with Shift, and what is held goes into a block that holds others.
#[test]
fn a_repeat_takes_blocks_in() {
    let mut w = window(|me| vec![Flow { on: false, steps: vec![tell("a"), sound()], ..flow(1, me) }]);
    w.click(w.at("Add a block").center());
    w.click(w.at("Repeat a number of times").center());
    assert!(w.state.play.card.is_some(), "how often is asked at once");
    press(&mut w, Code::Escape, Modifiers::NONE);
    let first = w.state.play.doc.stacks[0].blocks[0].key;
    let r = w.ctx.read_response(Id::unique(("play-block", first))).unwrap().rect;
    let into = w.at("Put a block here").center() + vec2(60.0, 0.0);
    drag(&mut w, pos2(r.left() + 20.0, r.center().y), into, Modifiers::NONE);
    let now = steps(&w, 0);
    assert!(matches!(now.as_slice(), [Step::Sound { .. }, Step::Loop { steps, .. }] if *steps == [tell("a")]), "{now:?}");
    let said = w.said();
    assert!(saves(&said).last().is_some_and(|s| s.contains("Loop") && s.contains("on: false")), "one that is off is kept as it is drawn: {said:?}");
}

/// The keyboard alone: a block chosen is moved, removed, brought back; its value opens with Enter and closes with Escape.
#[test]
fn the_keyboard_alone_changes_a_flow() {
    let mut w = window(|me| vec![Flow { steps: vec![tell("a"), sound()], ..flow(1, me) }]);
    let second = w.state.play.doc.stacks[0].blocks[1].key;
    let id = Id::unique(("play-block", second));
    for _ in 0..90 {
        if w.ctx.memory(|m| m.focused()) == Some(id) {
            break;
        }
        w.key(Code::Tab);
    }
    assert_eq!(w.state.play.sel, Some(second), "Tab comes to it and chooses it");
    press(&mut w, Code::ArrowUp, Modifiers::ALT);
    assert_eq!(steps(&w, 0), [sound(), tell("a")]);
    assert_eq!(w.ctx.memory(|m| m.focused()), Some(id), "the keyboard goes with it");
    press(&mut w, Code::Enter, Modifiers::NONE);
    assert!(w.state.play.card.is_some());
    press(&mut w, Code::Escape, Modifiers::NONE);
    assert!(w.state.play.card.is_none());
    assert_eq!(w.ctx.memory(|m| m.focused()), Some(id));
    press(&mut w, Code::D, CTRL);
    assert_eq!(steps(&w, 0), [sound(), sound(), tell("a")]);
    press(&mut w, Code::Delete, Modifiers::NONE);
    press(&mut w, Code::Delete, Modifiers::NONE);
    press(&mut w, Code::Delete, Modifiers::NONE);
    assert_eq!(steps(&w, 0), []);
    for _ in 0..5 {
        press(&mut w, Code::Z, CTRL);
    }
    assert_eq!(steps(&w, 0), [tell("a"), sound()]);
    assert!(saves(&w.said()).is_empty());
}

/// A flow removed goes, and Undo brings the same one back with its number.
#[test]
fn a_flow_removed_comes_back_with_undo() {
    let mut w = window(|me| vec![flow(1, me), flow(2, me)]);
    let start = w.state.play.doc.stacks[0].head();
    let r = w.ctx.read_response(Id::unique(("play-block", start))).unwrap().rect;
    w.click(pos2(r.left() + 20.0, r.center().y));
    press(&mut w, Code::Delete, Modifiers::NONE);
    assert_eq!(w.state.play.doc.stacks.len(), 1);
    assert!(w.said().contains(&"RemoveFlow { id: 1 }".to_string()));
    let gone = w.snap.automations.flows.remove(0);
    w.settle();
    press(&mut w, Code::Z, CTRL);
    assert!(w.said().contains(&"BackFlow { id: 1 }".to_string()));
    w.snap.automations.flows.insert(0, gone);
    w.settle();
    let mut all: Vec<_> = w.state.play.doc.stacks.iter().map(|s| s.of).collect();
    all.sort_by_key(|o| format!("{o:?}"));
    assert_eq!(all, [Some(Own::Flow(1)), Some(Own::Flow(2))]);
}

/// Places, loose blocks, the view and what this version cannot read come back as they were left.
#[test]
fn the_board_comes_back_as_it_was_left() {
    let mut w = window(|me| vec![flow(1, me)]);
    let head = w.state.play.doc.stacks[0].head();
    let r = w.ctx.read_response(Id::unique(("play-block", head))).unwrap().rect;
    let from = pos2(r.left() + 20.0, r.center().y);
    drag(&mut w, from, from + vec2(220.0, 60.0), Modifiers::NONE);
    let from = w.at(PING).center();
    drag(&mut w, from, pos2(700.0, 600.0), Modifiers::NONE);
    w.click(w.at("Show everything").center());
    w.settle();
    let said = w.said();
    let board = w.state.play.board.clone();
    assert!(said.iter().any(|s| s.starts_with("Board")));
    let strange = board.replacen("\"stacks\":[", "\"stacks\":[{\"at\":[0,0],\"later\":1,\"drawn\":{\"start\":{\"start\":\"of tomorrow\"}}},", 1);
    assert_ne!(strange, board);
    let mut snap = w.snap.clone();
    snap.automations.board = Some(strange.clone());
    let mut again = Window::on(snap, Tab::Play);
    let at = |w: &Window| w.state.play.doc.stacks.iter().map(|s| (s.of, s.at)).collect::<Vec<_>>();
    let sorted = |mut v: Vec<(Option<Own>, [f32; 2])>| {
        v.sort_by_key(|x| format!("{x:?}"));
        v
    };
    assert_eq!(sorted(at(&again)), sorted(at(&w)));
    assert!(again.state.play.written().contains("of tomorrow"), "what it cannot read stays");
    assert_eq!(again.state.play.view, w.state.play.view);
    again.settle();
    assert!(again.said().is_empty(), "opened, it changes nothing");
}

/// The page opens on the view of the flows used last.
#[test]
fn it_opens_on_the_view_used_last() {
    let mut w = window(|me| vec![flow(1, me)]);
    w.click(w.at("List").center());
    assert!(w.state.tab == Tab::Flows && w.state.play.board.contains("\"list\":true"));
    let mut snap = w.snap.clone();
    snap.automations.board = Some(w.state.play.board.clone());
    let mut again = Window::on(snap, Tab::Play);
    assert!(again.state.tab == Tab::Flows);
    again.click(again.at("Playground").center());
    assert!(again.state.tab == Tab::Play && !again.state.play.board.contains("\"list\":true"));
}

/// Rules and friend alerts lie on it too; an alert switched is still one.
#[test]
fn an_alert_is_a_stack_and_stays_an_alert() {
    let (mut snap, me) = signed_in();
    snap.friend_watch.watches = vec![watch(&me, true)];
    snap.automations.account = Some(me);
    let mut w = Window::on(snap, Tab::Play);
    assert_eq!(w.state.play.doc.stacks[0].of, Some(Own::Watch(1)));
    w.said();
    w.click(w.at("Turn off").center());
    let said = w.said();
    assert!(said.iter().any(|s| s.contains("Switch { id: 1, on: false }")), "{said:?}");
}

/// A run shows where it is: the block it is at, the round, and Stop.
#[test]
fn a_run_is_seen_and_stopped() {
    let mut w = window(|me| vec![Flow { steps: vec![Step::Loop { how: How::Times { times: 3 }, steps: vec![tell("a"), Step::Wait { seconds: 60 }] }], ..flow(1, me) }]);
    w.snap.automations.running = vec![Running { flow: 1, step: Some(2), rounds: vec![(0, 2)], until: None }];
    w.settle();
    w.click(w.at("Stop").center());
    assert!(w.said().contains(&"StopFlow { id: 1 }".to_string()));
    w.snap.automations.running.clear();
    w.snap.automations.flows[0].last = Some(orbiters_n4n0_core::flows::Last { at: 1, went: Went::Failed { step: 1, text: "VRChat said no".into() } });
    w.settle();
    assert!(orbiters_ui::widgets::control(&w.ctx, "Stop").is_none());
}

/// How long a frame takes while a block is dragged over twenty flows (run by hand, in a release build for a real number).
#[test]
fn dragging_over_twenty_flows_is_drawn_in_time() {
    let mut w = window(|me| (1..=20).map(|i| Flow { steps: vec![tell("a"), Step::Loop { how: How::Times { times: 3 }, steps: vec![sound(), Step::Wait { seconds: 60 }] }, tell("b")], ..flow(i, me) }).collect());
    let from = w.at(PING).center();
    hold(&mut w, from, pos2(700.0, 400.0), Modifiers::NONE);
    let t = std::time::Instant::now();
    for i in 0..120 {
        w.frame(vec![Event::PointerMoved(pos2(500.0 + i as f32 * 4.0, 250.0 + i as f32 * 3.0))]);
    }
    let each = t.elapsed() / 120;
    eprintln!("a frame while dragging over 20 flows: {each:?}");
    assert!(each < std::time::Duration::from_millis(120), "{each:?}");
}

/// From a file: shown first, then on the playground, off and open; what is chosen once is chosen everywhere, and then it is kept.
#[test]
fn a_flow_from_a_file_comes_off_and_asks_once_for_each_thing() {
    use orbiters_n4n0_core::automations::Condition;
    use orbiters_n4n0_core::flows::{document::Document, Check, Who};
    use orbiters_n4n0_core::watches::When;
    let mut w = window(|_| vec![]);
    let friend = w.snap.launcher.friends[0].clone();
    let me = w.snap.automations.account.clone().unwrap();
    let kira = vec![orbiters_n4n0_core::automations::Person::new("usr_00000000-0000-4000-8000-0000000000b1", "Kira")];
    let theirs = Flow {
        only_if: vec![Check::There(Condition::Absent { people: kira.clone() })],
        on: true,
        ..Flow::new(Start::Friend { who: Who::People { people: kira }, when: When::Online, contains: None }, vec![tell("")])
    };
    let text = Document::of(&[theirs], "A friend is back", "en", "0.3.18").unwrap().0.write();
    let found = super::super::travel::found("back.automation".into(), Document::read(text.as_bytes()), &me);
    w.state.files.stage(Rect::from_center_size(pos2(600.0, 300.0), vec2(40.0, 40.0)), vec![found]);
    w.settle();
    assert!(w.state.play.doc.stacks.is_empty() && w.said().is_empty(), "nothing is added before it is seen");
    w.click(w.at("Add").center());
    w.settle();
    assert_eq!(w.state.play.doc.stacks.len(), 1);
    assert!(saves(&w.said()).is_empty(), "something of it is open still");
    w.click(w.at("the friend you choose").center());
    assert!(w.state.play.card.is_some());
    w.click(w.at("Add a friend").center());
    w.frame(vec![Event::Text(friend.name.clone())]);
    w.settle();
    w.click(w.at(&friend.name).center());
    press(&mut w, Code::Escape, Modifiers::NONE);
    let whole = w.state.play.doc.stacks[0].drawn().onto(&Flow::new(Start::Press, vec![])).unwrap();
    assert!(document::left_open(&whole).is_empty(), "{whole:?}");
    assert_eq!(whole.start.who().unwrap().people().iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), [friend.id.as_str()]);
    let said = w.said();
    let kept = saves(&said);
    assert!(kept.last().is_some_and(|s| s.contains("on: false") && !s.contains("blank:")), "{said:?}");
}

/// It opens at 100 %, on the first flow, however many there are; shown whole by the person, it opens so the next time.
#[test]
fn it_opens_at_full_size_until_the_person_changes_that() {
    let many = |me: &str| (1..=12).map(|n| flow(n, me)).collect::<Vec<_>>();
    let mut w = window(many);
    let view = w.state.play.view.expect("open");
    assert_eq!(view.zoom, 1.0);
    let first = w.state.play.doc.stacks.iter().map(|s| s.at).min_by(|a, b| (a[0] + a[1]).total_cmp(&(b[0] + b[1]))).unwrap();
    let at = w.state.play.origin + (vec2(first[0], first[1]) - view.at);
    assert!(at.x > w.state.play.origin.x && at.y - w.state.play.origin.y < 120.0, "the first is in sight: {at:?}");
    assert!(!w.state.play.written().contains("seen"), "that is not a view of the person's");
    // Nor is one kept before this: chosen or not cannot be told.
    let mut snap = w.snap.clone();
    snap.automations.board = Some(w.state.play.written().replacen('{', "{\"view\":[0.0,0.0,0.4],", 1));
    assert_eq!(Window::on(snap, Tab::Play).state.play.view.unwrap().zoom, 1.0);
    w.click(w.at("Show everything").center());
    w.settle();
    let whole = w.state.play.view.unwrap();
    assert!(whole.zoom < 1.0);
    let mut snap = w.snap.clone();
    snap.automations.board = Some(w.state.play.written());
    assert_eq!(Window::on(snap, Tab::Play).state.play.view, Some(whole));
}
