//! A made-up VRCNext beside a made-up store, stopped, opened, edited and closed at every point a move has.
use super::super::vrcnext::tests::{file, flow_json, name, ours as fitting};
use super::*;
use crate::flows::{Start, Step};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};

/// What happens beside a move, at a point of it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Event {
    /// VRCNext starts: it reads its file now and never again.
    Open,
    /// Another of its flows is edited: it writes everything from memory.
    Edit,
    /// The flow that moves is edited there.
    EditIt,
    Close,
}

#[derive(Default)]
struct State {
    file: Option<Vec<u8>>,
    beside: Option<Vec<u8>>,
    memory: Option<Value>,
    flows: Vec<Flow>,
    switches: Vec<String>,
    moves: Vec<Move>,
    copies: Vec<Vec<u8>>,
    points: usize,
    /// N4N0 ends at this point.
    cut: Option<usize>,
    events: Vec<(usize, Event)>,
    /// The flow's id there; what is on in both is looked for at every point.
    theirs: String,
    no_write: bool,
    no_keep: bool,
    no_copy: bool,
}

struct Cut;
struct Sim(RefCell<State>);

impl State {
    fn event(&mut self, e: Event) {
        let changed = |m: &mut Value, it: bool, theirs: &str| {
            for f in m["Flows"].as_array_mut().unwrap() {
                if (f["Id"] == theirs) == it {
                    f["UpdatedAt"] = json!(f["UpdatedAt"].as_i64().unwrap() + 1);
                }
            }
        };
        match e {
            Event::Open => self.memory = Some(self.file.as_ref().map_or_else(|| json!({ "Flows": [], "Conditions": {} }), |f| serde_json::from_slice(f).unwrap())),
            Event::Edit | Event::EditIt => {
                if let Some(m) = self.memory.as_mut() {
                    changed(m, e == Event::EditIt, &self.theirs);
                    self.file = Some(serde_json::to_string_pretty(m).unwrap().replace('\n', "\r\n").into_bytes());
                }
            }
            Event::Close => self.memory = None,
        }
        self.never_both();
    }

    fn there(&self) -> bool {
        let on = |v: &Value| v["Flows"].as_array().is_some_and(|all| all.iter().any(|f| f["Id"] == self.theirs.as_str() && f["Enabled"] == true));
        self.memory.as_ref().is_some_and(on) || self.file.as_ref().is_some_and(|f| on(&serde_json::from_slice(f).unwrap()))
    }

    fn never_both(&self) {
        assert!(!(self.flows.iter().any(|f| f.on) && self.there()), "on in both at point {} ({:?})", self.points, self.events);
    }

    fn point(&mut self) {
        self.points += 1;
        self.never_both();
        let point = self.points;
        for (_, e) in self.events.clone().into_iter().filter(|(at, _)| *at == point) {
            self.event(e);
        }
        if self.cut == Some(self.points) {
            resume_unwind(Box::new(Cut));
        }
    }
}

impl Sim {
    /// Something N4N0 does, with a point before and after it.
    fn does<T>(&self, what: impl FnOnce(&mut State) -> T) -> T {
        let mut s = self.0.borrow_mut();
        s.point();
        let out = what(&mut s);
        s.point();
        out
    }
}

impl World for Sim {
    fn runs(&self) -> Option<bool> {
        self.does(|s| Some(s.memory.is_some()))
    }
    fn read(&self) -> io::Result<Option<Vec<u8>>> {
        self.does(|s| Ok(s.file.clone()))
    }
    fn back_up(&self, bytes: &[u8]) -> io::Result<()> {
        self.does(|s| if s.no_copy { Err(io::Error::other("full")) } else { s.copies.push(bytes.to_vec()); Ok(()) })
    }
    fn write_beside(&self, bytes: &[u8]) -> io::Result<()> {
        self.does(|s| {
            s.beside = Some(bytes.to_vec());
            Ok(())
        })
    }
    fn swap(&self) -> io::Result<()> {
        self.does(|s| {
            if s.no_write {
                return Err(io::Error::other("only readable"));
            }
            // What is replaced was kept first.
            assert!(s.file.is_none() || s.copies.last() == s.file.as_ref() || s.events.iter().any(|(_, e)| matches!(e, Event::Edit | Event::EditIt)));
            s.file = s.beside.take();
            Ok(())
        })
    }
    fn ours(&self) -> Ours {
        let s = self.0.borrow();
        let next = s.flows.iter().map(|f| f.id).chain(s.moves.iter().flat_map(|m| m.ours.iter().map(|f| f.id))).max().unwrap_or(0) + 1;
        Ours { account: "usr_me".into(), flows: s.flows.clone(), switches: s.switches.clone(), next }
    }
    fn keep(&self, change: &Change) -> Result<(), String> {
        self.does(|s| {
            if s.no_keep {
                return Err("not kept".into());
            }
            s.flows.retain(|f| !change.gone.contains(&f.id) && !change.put.iter().any(|p| p.id == f.id));
            s.flows.extend(change.put.iter().cloned());
            s.flows.sort_by_key(|f| f.id);
            if let Some(on) = &change.switches {
                s.switches = on.clone();
            }
            s.moves = change.moves.clone();
            Ok(())
        })
    }
    fn groups(&self) -> Vec<String> {
        vec!["group_0".into()]
    }
    fn name(&self, id: &str) -> Option<String> {
        name(id)
    }
    fn now_ms(&self) -> i64 {
        9_000_000
    }
}

fn hat(text: &str) -> Value {
    let tell = json!({ "type": "af_send_notification", "id": "t", "fields": { "TEXT": text } });
    json!({ "type": "af_trigger_manual", "id": "h", "x": 1, "y": 2, "inputs": { "DO": { "block": tell } } })
}

/// Their file: one that moves, between two that have nothing to do with it.
fn theirs() -> Vec<u8> {
    file(&[flow_json("flow_x", "Before", true, &[hat("x")]), flow_json("flow_a", "Evening", true, &[hat("one"), hat("two")]), flow_json("flow_y", "After", false, &[hat("y")])], json!({ "quiet": true }))
}

/// A press here (`way`), nothing carried out yet.
fn pressed(way: Way) -> State {
    let mut s = State { file: Some(theirs()), theirs: "flow_a".into(), ..Default::default() };
    if way == Way::Here {
        s.moves = vec![bring(&[], "flow_a", "Evening", 1).unwrap()];
    } else {
        let flow = fitting().remove(0);
        s.moves = vec![give(&[], &flow, "Flow 0", 1).unwrap()];
        s.theirs = there::id(&flow);
        s.flows = vec![flow];
    }
    s
}

/// N4N0 goes on with every move, from what is written down.
fn carries(sim: &Sim) -> Vec<Said> {
    let mut moves = sim.0.borrow().moves.clone();
    let open: Vec<u64> = moves.iter().filter(|m| m.open()).map(|m| m.id).collect();
    open.into_iter().filter_map(|id| carry(&mut moves, id, sim)).collect()
}

/// Without the times an edit changes.
fn plain(file: &[u8], but: &str) -> Vec<Value> {
    let v: Value = serde_json::from_slice(file).unwrap();
    let all = v["Flows"].as_array().unwrap().iter().filter(|f| f["Id"] != but).cloned();
    all.map(|mut f| {
        f["UpdatedAt"] = json!(0);
        f
    }).collect()
}

/// One move with what happens beside it, N4N0 or (`power`) the whole computer stopping at `cut`: then it is started again, VRCNext is
/// closed at some time, and the flow is on on the one side it was to go to, once, with everything else of the file there. The points the
/// first run had.
fn through(way: Way, events: &[(usize, Event)], cut: Option<usize>, power: bool) -> usize {
    let sim = Sim(RefCell::new(State { events: events.to_vec(), cut, ..pressed(way) }));
    let ended = catch_unwind(AssertUnwindSafe(|| carries(&sim)));
    let points = {
        // What N4N0 held when it ended is gone with it.
        let mut s = sim.0.borrow_mut();
        if let Err(e) = ended {
            if !e.is::<Cut>() {
                resume_unwind(e);
            }
            if power {
                s.memory = None;
            }
        }
        s.cut = None;
        s.points
    };
    // Whatever was still to happen happens, and N4N0 looks again a few times.
    let mut later: Vec<Event> = events.iter().filter(|(at, _)| *at > points).map(|(_, e)| *e).collect();
    later.push(Event::Close);
    for e in later {
        carries(&sim);
        sim.0.borrow_mut().events.clear();
        sim.0.borrow_mut().event(e);
    }
    carries(&sim);
    let s = sim.0.borrow();
    let why = format!("{way:?} {events:?} cut {cut:?}");
    assert!(s.moves.iter().all(|m| m.stage == Stage::Done) && s.moves.len() == 1, "{why}: {:?}", s.moves);
    let here = s.flows.iter().filter(|f| f.on).count();
    assert_eq!((here, s.there()), if way == Way::Here { (2, false) } else { (0, true) }, "{why}");
    assert_eq!(s.flows.len(), if way == Way::Here { 2 } else { 0 }, "{why}: none left over");
    let after = s.file.as_ref().unwrap();
    assert_eq!(plain(after, &s.theirs), plain(&theirs(), &s.theirs), "{why}");
    assert!(Book::read(Some(after)).known && Book::read(Some(after)).switch("quiet") == Some(true), "{why}");
    if events.is_empty() && way == Way::Here {
        assert_eq!(*after, Book::read(Some(&theirs())).without("flow_a").unwrap(), "nothing else, to the character");
    }
    points
}

#[test]
fn whatever_stops_a_move_the_flow_is_never_on_in_both_and_ends_on_one_side() {
    for way in [Way::Here, Way::There] {
        let points = through(way, &[], None, false);
        assert!(points > 15, "{points}");
        for cut in 1..=points {
            through(way, &[], Some(cut), false);
            through(way, &[], Some(cut), true);
        }
    }
}

#[test]
fn vrcnext_opened_at_any_point_of_a_move_is_waited_for() {
    for way in [Way::Here, Way::There] {
        let points = through(way, &[], None, false) + 2;
        for open in 0..=points {
            through(way, &[(open, Event::Open)], None, false);
            for cut in open.max(1)..=points {
                through(way, &[(open, Event::Open)], Some(cut), cut % 2 == 0);
            }
            // Edited soon after (a move only waits once it is open), which writes back what it read, and closed, or left open.
            for edit in open..=(open + 3).min(points) {
                through(way, &[(open, Event::Open), (edit, Event::Edit)], None, false);
                through(way, &[(open, Event::Open), (edit, Event::Edit)], Some(edit + 1), false);
                for close in [edit, (edit + 4).min(points)] {
                    through(way, &[(open, Event::Open), (edit, Event::Edit), (close, Event::Close)], None, false);
                }
            }
        }
    }
}

/// The flow itself edited there meanwhile: the one that comes is the one as it is now.
#[test]
fn the_flow_edited_in_vrcnext_while_it_waits_comes_as_it_is_now() {
    let points = through(Way::Here, &[], None, false) + 2;
    for open in 0..=points {
        for edit in open..=points {
            through(Way::Here, &[(open, Event::Open), (edit, Event::EditIt)], None, false);
            through(Way::Here, &[(open, Event::Open), (edit, Event::EditIt), (edit + 1, Event::Close)], None, false);
        }
    }
}

fn sim(s: State) -> Sim {
    Sim(RefCell::new(s))
}

#[test]
fn while_vrcnext_is_open_the_flow_runs_where_it_is() {
    let s = sim(pressed(Way::Here));
    s.0.borrow_mut().event(Event::Open);
    assert!(carries(&s).is_empty());
    assert!(s.0.borrow().flows.is_empty() && s.0.borrow().there() && s.0.borrow().file == Some(theirs()));
    let waiting = s.0.borrow().moves[0].clone();
    assert_eq!(waiting.stage, Stage::Waiting);
    assert_eq!(waiting.cancelled(), Some(None), "a press takes it back, and nothing is left of it");
    assert!(bring(&[waiting], "flow_a", "Evening", 2).is_none(), "once");
    s.0.borrow_mut().event(Event::Close);
    assert_eq!(carries(&s), [Said::Moved { name: "Evening".into(), way: Way::Here }]);
    let s = s.0.borrow();
    assert!(s.flows.iter().all(|f| f.on && f.account == "usr_me" && f.name == "Evening"));
    assert_eq!(s.copies, [theirs()], "one copy, of the file before");
}

#[test]
fn a_file_that_cannot_be_changed_leaves_everything_as_it_was() {
    for way in [Way::Here, Way::There] {
        for what in 0..4 {
            let s = pressed(way);
            let before = (s.flows.clone(), s.file.clone());
            let s = sim(s);
            {
                let mut s = s.0.borrow_mut();
                match what {
                    0 => s.no_write = true,
                    1 => s.no_copy = true,
                    2 => s.no_keep = true,
                    _ => s.file = Some(b"{\"Flows\": [], \"Later\": 1}".to_vec()),
                }
            }
            let said = carries(&s);
            assert!(!said.iter().any(|s| matches!(s, Said::Moved { .. })));
            let s = s.0.borrow();
            assert_eq!(s.flows, before.0, "{way:?} {what}");
            if what < 3 {
                assert_eq!(s.file, before.1, "{way:?} {what}");
            }
            assert_eq!(s.moves.is_empty(), what != 2);
        }
    }
}

/// Undone, both sides are as they were, and so once more.
#[test]
fn a_move_is_undone_and_undone_again() {
    let s = sim(pressed(Way::Here));
    carries(&s);
    let raw = |s: &Sim| Book::read(s.0.borrow().file.as_deref()).flow("flow_a").map(|f| f.raw.clone());
    let undo = |s: &Sim| {
        let m = s.0.borrow().moves[0].undone(2).unwrap();
        assert_eq!(m.cancelled().unwrap().unwrap().stage, Stage::Done, "Cancel leaves it done");
        s.0.borrow_mut().moves = vec![m];
        carries(s)
    };
    // Edited here meanwhile: what goes back is theirs as it was, and ours is not lost.
    s.0.borrow_mut().flows[0].name = "Edited".into();
    assert_eq!(undo(&s).len(), 1);
    assert_eq!(raw(&s), Book::read(Some(&theirs())).flow("flow_a").map(|f| f.raw.clone()), "to the character");
    assert!(s.0.borrow().flows.is_empty());
    assert_eq!(undo(&s).len(), 1);
    assert!(raw(&s).is_none());
    assert_eq!(s.0.borrow().flows.iter().map(|f| (f.name.as_str(), f.on)).collect::<Vec<_>>(), [("Edited", true), ("Evening", true)]);
    // Turned off here: off there.
    s.0.borrow_mut().flows.iter_mut().for_each(|f| f.on = false);
    undo(&s);
    assert!(!s.0.borrow().there() && raw(&s).is_some());
    // Deleted there meanwhile: ours comes back all the same.
    let gone = Book::read(s.0.borrow().file.as_deref()).without("flow_a");
    s.0.borrow_mut().file = gone;
    undo(&s);
    assert_eq!(s.0.borrow().flows.len(), 2);
}

/// A copy of their file from before is put back: ours is off at the next look and the person says which one stays.
#[test]
fn a_flow_that_comes_back_in_their_file_pauses_ours_until_one_is_chosen() {
    let back = || {
        let s = sim(pressed(Way::Here));
        carries(&s);
        // Nobody runs either between the copy and the look: the look comes before a run of ours.
        let ours = std::mem::take(&mut s.0.borrow_mut().flows);
        s.0.borrow_mut().file = Some(theirs());
        let book = Book::read(Some(&theirs()));
        let mut moves = s.0.borrow().moves.clone();
        let looked = {
            let mut st = s.0.borrow_mut();
            st.theirs = String::new();
            st.flows = ours;
            drop(st);
            look(&mut moves, &book, &s).unwrap()
        };
        s.0.borrow_mut().theirs = "flow_a".into();
        assert!(looked && !look(&mut moves, &book, &s).unwrap(), "once");
        assert!(s.0.borrow().flows.iter().all(|f| !f.on) && moves[0].stage == Stage::Both && moves[0].holds(1));
        (s, moves)
    };
    let (s, mut moves) = back();
    choose(&mut moves, 1, Way::Here, &s).unwrap();
    assert_eq!(carries(&s).len(), 1);
    assert!(s.0.borrow().flows.iter().all(|f| f.on) && !s.0.borrow().there() && s.0.borrow().flows.len() == 2);

    let (s, mut moves) = back();
    choose(&mut moves, 1, Way::There, &s).unwrap();
    assert!(s.0.borrow().flows.is_empty() && s.0.borrow().there());
    assert_eq!((s.0.borrow().moves[0].stage, s.0.borrow().moves[0].way), (Stage::Done, Way::There), "to undo");

    // Kept here, but their file cannot be changed: it is asked again, never both.
    let (s, mut moves) = back();
    choose(&mut moves, 1, Way::Here, &s).unwrap();
    s.0.borrow_mut().no_write = true;
    carries(&s);
    assert_eq!(s.0.borrow().moves[0].stage, Stage::Both);

    // Deleted there by the person instead: ours runs again.
    let (s, mut moves) = back();
    let gone = Book::read(Some(&theirs())).without("flow_a").unwrap();
    s.0.borrow_mut().file = Some(gone.clone());
    assert!(look(&mut moves, &Book::read(Some(&gone)), &s).unwrap());
    assert!(s.0.borrow().flows.iter().all(|f| f.on) && moves[0].stage == Stage::Done);
}

/// Our own store put back from before a move to VRCNext: the same is found from the other side.
#[test]
fn a_flow_that_comes_back_here_pauses_too() {
    let s = sim(pressed(Way::There));
    let before = s.0.borrow().flows.clone();
    carries(&s);
    assert!(s.0.borrow().flows.is_empty());
    let id = std::mem::take(&mut s.0.borrow_mut().theirs);
    (s.0.borrow_mut().flows, s.0.borrow_mut().moves) = (before, Vec::new());
    let book = Book::read(s.0.borrow().file.as_deref());
    let mut moves = Vec::new();
    assert!(look(&mut moves, &book, &s).unwrap());
    s.0.borrow_mut().theirs = id;
    assert!(!s.0.borrow().flows[0].on && moves[0].stage == Stage::Both);
    let id = moves[0].id;
    choose(&mut moves, id, Way::Here, &s).unwrap();
    carries(&s);
    assert!(s.0.borrow().flows[0].on && !s.0.borrow().there());
}

#[test]
fn a_switch_ours_use_already_stays_as_it_is_here() {
    let quiet = json!({ "type": "af_set_condition", "id": "q", "fields": { "NAME": "quiet", "VALUE": "FALSE" } });
    let root = json!({ "type": "af_trigger_manual", "id": "h", "inputs": { "DO": { "block": quiet } } });
    let run = |uses: bool| {
        let mut s = State { file: Some(file(&[flow_json("flow_a", "Evening", false, &[root.clone()])], json!({ "quiet": true, "other": true }))), theirs: "flow_a".into(), ..Default::default() };
        s.moves = vec![bring(&[], "flow_a", "Evening", 1).unwrap()];
        if uses {
            s.flows = vec![Flow { id: 4, ..Flow::new(Start::Press, vec![Step::Switch { name: "quiet".into(), turn: Default::default() }]) }];
        }
        let s = sim(s);
        carries(&s);
        let s = s.0.borrow();
        assert!(!s.flows.last().unwrap().on, "off there, off here");
        assert_eq!(Book::read(s.file.as_deref()).switches.len(), 2, "theirs stay in their file");
        s.switches.clone()
    };
    assert_eq!(run(false), ["quiet"]);
    assert!(run(true).is_empty());
}

#[test]
fn what_is_written_down_reads_back() {
    let s = sim(pressed(Way::There));
    s.0.borrow_mut().event(Event::Open);
    carries(&s);
    let m = s.0.borrow().moves.clone();
    assert_eq!(serde_json::from_str::<Vec<Move>>(&serde_json::to_string(&m).unwrap()).unwrap(), m);
}
