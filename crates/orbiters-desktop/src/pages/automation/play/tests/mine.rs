//! Blocks of the person's own, worked as a person works them. The service is played by hand: what it was asked is looked at, and what it
//! would answer is put in its place.

use super::*;
use orbiters_n4n0_core::flows::mine::{held, Mine};

fn own(id: &str, name: &str, steps: Vec<Step>) -> Mine {
    Mine { id: id.into(), name: name.into(), steps }
}

fn greets() -> Mine {
    own("m1", "Say hello", vec![Step::Picture])
}

/// The playground with `mine`, and these flows.
fn with(mine: Vec<Mine>, flows: impl FnOnce(&str) -> Vec<Flow>) -> Window {
    let (mut snap, me) = signed_in();
    snap.automations.flows = flows(&me);
    (snap.automations.account, snap.automations.mine) = (Some(me), mine);
    let w = Window::on(snap, Tab::Play);
    w.said();
    w
}

fn block(w: &Window, stack: usize, at: usize) -> Pos2 {
    let key = w.state.play.doc.stacks[stack].blocks[at].key;
    let r = w.ctx.read_response(Id::unique(("play-block", key))).expect("it is drawn").rect;
    pos2(r.left() + 20.0, r.top() + 20.0)
}

fn menu(w: &mut Window, at: Pos2, label: &str) {
    for pressed in [true, false] {
        w.frame(vec![Event::PointerMoved(at), Event::PointerButton { pos: at, button: PointerButton::Secondary, pressed, modifiers: Modifiers::NONE }]);
    }
    w.settle();
    w.click(w.at(label).center());
}

fn asked<'a>(said: &'a [String], what: &str) -> Vec<&'a String> {
    said.iter().filter(|s| s.starts_with(what)).collect()
}

fn opened(w: &Window) -> usize {
    w.state.play.doc.stacks.iter().position(|s| s.mine.is_some()).expect("one is open")
}

/// Two blocks chosen with Shift become one, named by what is typed next; Undo has the two again and the one is gone.
#[test]
fn blocks_become_one_and_are_named_at_once() {
    let mut w = with(vec![], |me| vec![Flow { on: false, steps: vec![tell("a"), Step::Picture, sound()], ..flow(1, me) }]);
    let first = block(&w, 0, 0);
    w.click(first);
    press(&mut w, Code::ArrowDown, Modifiers::SHIFT);
    menu(&mut w, first, "Make one block of these");
    let now = steps(&w, 0);
    assert!(matches!(now.as_slice(), [Step::Group { steps, .. }, Step::Sound { .. }] if *steps == [tell("a"), Step::Picture]), "{now:?}");
    assert!(w.state.play.card.is_some(), "its name is asked");
    press(&mut w, Code::A, CTRL);
    w.frame(vec![Event::Text("Evening".into())]);
    w.settle();
    press(&mut w, Code::Enter, Modifiers::NONE);
    assert!(w.state.play.card.is_none());
    let said = w.said();
    let kept = asked(&said, "Mine {");
    assert!(kept.last().is_some_and(|s| s.contains("\"Evening\"") && s.contains("Picture")), "{said:?}");
    let mine = w.state.play.own_blocks().to_vec();
    assert!(mine.len() == 1 && mine[0].name == "Evening");
    // As the service answers: the flow is kept with it.
    w.snap.automations.flows[0].steps = steps(&w, 0);
    w.snap.automations.mine = mine.clone();
    w.settle();
    w.click(pos2(860.0, 640.0));
    press(&mut w, Code::Z, CTRL);
    assert_eq!(steps(&w, 0), [tell("a"), Step::Picture, sound()]);
    let said = w.said();
    assert_eq!(asked(&said, "MineGone"), [&format!("MineGone {{ id: {:?} }}", mine[0].id)], "{said:?}");
    assert!(w.state.play.own_blocks().is_empty());
    press(&mut w, Code::Z, Modifiers { shift: true, ..CTRL });
    assert!(held(&steps(&w, 0)).len() == 1 && w.state.play.own_blocks().len() == 1, "and it is there again");
}

/// Opened beside the flow; what is changed there waits for Update, which changes every flow that uses it, those that are on too.
#[test]
fn one_changed_is_changed_in_every_flow_by_update() {
    let mut w = with(vec![greets()], |me| (1..=2).map(|i| Flow { steps: vec![greets().step(), tell("a")], ..flow(i, me) }).collect());
    let at = block(&w, 0, 0);
    menu(&mut w, at, "See its blocks");
    let open = opened(&w);
    assert!(w.state.play.flows_with("m1") == 2 && w.state.play.doc.stacks.len() == 3);
    assert!(orbiters_ui::widgets::control(&w.ctx, "Update").is_none(), "nothing in it was changed");
    w.click(w.at(PING).center());
    assert_eq!(w.state.play.doc.stacks[open].drawn().steps, [Step::Picture, sound()]);
    let said = w.said();
    assert!(asked(&said, "Mine {").is_empty() && saves(&said).is_empty(), "{said:?}");
    assert_eq!(held(&steps(&w, 0))[0].steps, [Step::Picture], "the flows have it as it was");
    press(&mut w, Code::Escape, Modifiers::NONE);
    w.click(w.at("Update").center());
    let said = w.said();
    assert!(asked(&said, "Mine {").len() == 1 && saves(&said).is_empty(), "{said:?}");
    for stack in 0..2 {
        assert_eq!(held(&steps(&w, stack))[0].steps, [Step::Picture, sound()]);
    }
    assert!(orbiters_ui::widgets::control(&w.ctx, "Update").is_none());
}

/// One no flow uses is kept as it is drawn.
#[test]
fn one_in_no_flow_is_kept_at_once() {
    let mut w = with(vec![greets()], |_| vec![]);
    w.click(w.at("Then").center());
    let at = w.at("Say hello").center();
    menu(&mut w, at, "See its blocks");
    w.click(w.at(PING).center());
    for _ in 0..90 {
        w.frame(Vec::new());
    }
    let said = w.said();
    assert!(asked(&said, "Mine {").last().is_some_and(|s| s.contains("Sound")), "{said:?}");
}

/// Its blocks in its place, in this flow alone; a flow that is on runs on as it was.
#[test]
fn its_blocks_come_back_in_one_flow_alone() {
    let mut w = with(vec![greets()], |me| (1..=2).map(|i| Flow { steps: vec![greets().step(), tell("a")], ..flow(i, me) }).collect());
    let at = block(&w, 0, 0);
    menu(&mut w, at, "Put its blocks here");
    assert_eq!(steps(&w, 0), [Step::Picture, tell("a")]);
    assert_eq!(steps(&w, 1), [greets().step(), tell("a")]);
    let said = w.said();
    assert!(saves(&said).is_empty() && asked(&said, "Mine").is_empty(), "{said:?}");
}

/// Removed from the palette: asked first, and where it was its blocks are.
#[test]
fn one_removed_leaves_its_blocks() {
    let mut w = with(vec![greets()], |me| vec![Flow { steps: vec![greets().step()], ..flow(1, me) }]);
    for (answer, there) in [("Cancel", 1), ("Remove", 0)] {
        let at = w.at("Say hello").center();
        menu(&mut w, at, "Remove…");
        assert!(w.said().iter().all(|s| s.starts_with("Board")), "it is asked first");
        w.click(w.at(answer).center());
        assert_eq!(w.state.play.own_blocks().len(), there);
    }
    assert!(w.said().contains(&"MineGone { id: \"m1\" }".to_string()));
    assert_eq!(steps(&w, 0), [Step::Picture]);
}

/// Dropped on itself it is laid beside.
#[test]
fn one_does_not_hold_itself() {
    let mut w = with(vec![greets()], |_| vec![]);
    w.click(w.at("Then").center());
    let from = w.at("Say hello").center();
    menu(&mut w, from, "See its blocks");
    let open = opened(&w);
    let onto = block(&w, open, 0) + vec2(20.0, 30.0);
    drag(&mut w, from, onto, Modifiers::NONE);
    let stacks = &w.state.play.doc.stacks;
    assert_eq!(stacks[opened(&w)].drawn().steps, [Step::Picture]);
    assert!(stacks.len() == 2 && stacks.iter().all(|s| s.start.is_none()));
}

/// One that lies open is open again where it lay, with what waits in it.
#[test]
fn one_that_lies_open_is_there_again() {
    let mut w = with(vec![greets()], |me| vec![Flow { steps: vec![greets().step()], ..flow(1, me) }]);
    let at = block(&w, 0, 0);
    menu(&mut w, at, "See its blocks");
    w.click(w.at(PING).center());
    press(&mut w, Code::Escape, Modifiers::NONE);
    w.settle();
    let mut snap = w.snap.clone();
    snap.automations.board = Some(w.state.play.board.clone());
    let again = Window::on(snap, Tab::Play);
    let (was, now) = (&w.state.play.doc.stacks[opened(&w)], &again.state.play.doc.stacks[opened(&again)]);
    assert!(was.at == now.at && was.mine == now.mine);
    assert_eq!(now.drawn().steps, [Step::Picture, sound()]);
    assert!(again.said().iter().all(|s| !s.starts_with("Mine")));
}

/// Looked over before it is added, a flow shows all it does; drawn on the playground, one block is one line.
#[test]
fn a_flow_that_is_looked_over_shows_what_is_in_it() {
    let steps = vec![own("m2", "Twice", vec![greets().step(), sound()]).step()];
    let mut doc = doc::Doc::default();
    doc.add(None, [0.0, 0.0], Drawn { start: Some(Start::Press), steps: steps.clone(), name: String::new(), once: false, until: None, rest: 0 });
    assert!(doc.stacks[0].blocks[0].lists.iter().all(Vec::is_empty));
    doc.shown_whole();
    let twice = &doc.stacks[0].blocks[0];
    assert!(twice.lists[0].len() == 2 && twice.lists[0][0].lists[0].len() == 1);
    assert_eq!(doc.stacks[0].drawn().steps, steps, "and is the same flow");
}
