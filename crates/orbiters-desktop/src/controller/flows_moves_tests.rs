//! Flows moved to and from a made-up VRCNext: a folder of the test's own with its file in it, open while a file named `runs` lies there.
//! What can go wrong at each moment is `orbiters_n4n0_core::flows::moves`' own tests' matter; here, that the service does it with real
//! files and a real store, and says so.

use super::super::flows_moves::MOVES;
use super::tests::{kit, kit_of, tell, Kit, KIRA};
use crate::automations_view::{Command, Own, Reads, Vrcnext};
use orbiters_core::locks::*;
use orbiters_n4n0_core::automations::{Act, Person, Rule, SetBy, Trigger};
use orbiters_n4n0_core::flows::moves::{Hold, Stage, Way};
use orbiters_n4n0_core::flows::{Flow, Start, Step, Turn};
use serde_json::{json, Value};
use std::path::PathBuf;

const FILE: &str = "actionflow_settings.json";

fn folder(k: &Kit) -> PathBuf {
    super::super::automations::test_folder(&k.me).join("VRCNext")
}

/// A flow that says `text` once it is run by hand.
fn says(id: &str, text: &str, on: bool) -> Value {
    let does = json!({ "type": "af_send_notification", "id": "b", "fields": { "TEXT": text } });
    let starts = json!({ "type": "af_trigger_manual", "id": "a", "inputs": { "DO": { "block": does } } });
    whole(id, text, on, starts)
}

fn whole(id: &str, name: &str, on: bool, starts: Value) -> Value {
    json!({ "Id": id, "Name": name, "Enabled": on, "Workspace": { "blocks": { "languageVersion": 0, "blocks": [starts] } }, "CreatedAt": 1, "UpdatedAt": 2 })
}

fn file(flows: &[Value]) -> Vec<u8> {
    let all = json!({ "Flows": flows, "Conditions": { "Party": true }, "ConditionDefaults": {} });
    serde_json::to_string_pretty(&all).unwrap().replace('\n', "\r\n").into_bytes()
}

impl Kit {
    fn vrcnext(&self, flows: &[Value]) -> Vec<u8> {
        let bytes = file(flows);
        std::fs::create_dir_all(folder(self)).unwrap();
        std::fs::write(folder(self).join(FILE), &bytes).unwrap();
        bytes
    }

    fn open(&self, runs: bool) {
        let at = folder(self).join("runs");
        if runs { std::fs::write(at, "").unwrap() } else { std::fs::remove_file(at).unwrap() }
    }

    fn theirs(&self) -> Vec<u8> {
        std::fs::read(folder(self).join(FILE)).unwrap()
    }

    /// The names of the flows in their file, and whether each is on.
    fn there(&self) -> Vec<(String, bool)> {
        let v: Value = serde_json::from_slice(&self.theirs()).unwrap();
        v["Flows"].as_array().unwrap().iter().map(|f| (f["Name"].as_str().unwrap().to_string(), f["Enabled"].as_bool().unwrap())).collect()
    }

    fn press(&self, c: Command) {
        self.ctl.automations_do(c, SetBy::Me).unwrap();
        self.ctl.moves_turn();
    }

    fn sees(&self) -> Vrcnext {
        self.press(Command::Vrcnext);
        self.ctl.view().automations.vrcnext.clone().expect("found")
    }

    fn here(&self) -> Vec<(String, bool)> {
        self.ctl.view().automations.flows.iter().map(|f| (super::title(f), f.on)).collect()
    }

    fn stages(&self) -> Vec<(Way, Stage, Option<Hold>)> {
        self.ctl.view().automations.moves.iter().map(|m| (m.way, m.stage, m.hold)).collect()
    }

    /// The service ends and starts again.
    fn again(self) -> Kit {
        let k = std::mem::ManuallyDrop::new(self);
        k.ctl.automations_load(None);
        kit_of(k.me.clone(), vec![])
    }
}

fn on(name: &str) -> Vec<(String, bool)> {
    vec![(name.to_string(), true)]
}

/// A person with no VRCNext: nothing is found, asked or made.
#[test]
fn without_vrcnext_there_is_nothing() {
    let k = kit(60, vec![]);
    assert_eq!(k.ctl.view().automations.vrcnext, None);
    k.press(Command::Vrcnext);
    assert_eq!(k.ctl.view().automations.vrcnext, None);
    assert_eq!(k.ctl.moves_turn(), None, "asleep");
    assert!(!folder(&k).exists());
}

/// Theirs to ours: it waits while VRCNext is open and runs there meanwhile; then it is ours, and gone there, the rest as it was. Undone,
/// their file is the same again to the letter.
#[test]
fn a_flow_of_theirs_comes_here_once_vrcnext_is_closed_and_goes_back() {
    let k = kit(61, vec![]);
    let before = k.vrcnext(&[says("flow_a", "Hello", true), says("flow_b", "Other", false)]);
    k.open(true);
    k.ctl.automations_load(Some(&k.me));
    assert_eq!(k.ctl.view().automations.vrcnext, Some(Vrcnext::default()), "found, not read before the page asks");
    let seen = k.sees();
    assert_eq!((seen.file, seen.open, seen.theirs.len()), (Reads::Known, true, 2));
    assert_eq!(seen.theirs[0].flows[0].steps, [Step::Tell { text: "Hello".into() }]);

    k.press(Command::Bring { theirs: "flow_a".into() });
    k.press(Command::Bring { theirs: "flow_a".into() });
    assert_eq!(k.stages(), [(Way::Here, Stage::Waiting, Some(Hold::Open))], "once, however often it is pressed");
    assert_eq!((k.here(), k.theirs() == before), (vec![], true), "it runs there meanwhile");
    assert!(k.ctl.moves_turn().is_some_and(|w| w.as_secs() <= 5));

    k.open(false);
    assert_eq!(k.ctl.moves_turn(), None, "done, and asleep again");
    assert_eq!((k.here(), k.there()), (on("Hello"), vec![("Other".to_string(), false)]));
    assert_eq!(k.stages(), [(Way::Here, Stage::Done, None)]);
    let left: Vec<String> = std::fs::read_dir(folder(&k)).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(left, [FILE], "nothing of ours stays beside it");
    let copies: Vec<_> = std::fs::read_dir(folder(&k).with_file_name("copies")).unwrap().map(|e| std::fs::read(e.unwrap().path()).unwrap()).collect();
    assert_eq!(copies, [before.clone()]);

    let k = k.again();
    assert_eq!(k.here(), on("Hello"), "kept");
    let id = k.ctl.view().automations.moves[0].id;
    k.press(Command::MoveBack { id });
    assert_eq!(k.here(), []);
    let mut there = k.there();
    there.sort();
    assert_eq!(there, [("Hello".to_string(), true), ("Other".to_string(), false)]);
    let flow = |b: &[u8]| serde_json::from_slice::<Value>(b).unwrap()["Flows"].as_array().unwrap().iter().find(|f| f["Id"] == "flow_a").cloned();
    assert_eq!(flow(&k.theirs()), flow(&before));
}

/// Cancel: nothing was changed, and VRCNext closing later changes nothing either.
#[test]
fn one_that_waits_is_cancelled() {
    let k = kit(62, vec![]);
    let before = k.vrcnext(&[says("flow_a", "Hello", true)]);
    k.open(true);
    k.press(Command::Bring { theirs: "flow_a".into() });
    let id = k.ctl.view().automations.moves[0].id;
    k.press(Command::MoveStop { id });
    k.open(false);
    k.press(Command::Vrcnext);
    assert_eq!((k.stages(), k.here(), k.theirs() == before), (vec![], vec![], true));
}

/// Ours to theirs, an auto-accept rule too: off here and off the list, on there, and back by Undo.
#[test]
fn a_rule_goes_to_vrcnext_and_comes_back_as_a_flow() {
    let k = kit(63, vec![]);
    k.vrcnext(&[]);
    let rule = Rule { id: 0, account: String::new(), trigger: Trigger::InviteRequest { from: vec![Person::new(KIRA, "Kira")] }, conditions: vec![], act: Act::InviteToMyInstance, until: None, by: SetBy::Me, made_at: 0, paused: false, last_acted: None, acted: 0 };
    k.ctl.automations_do(Command::Save { rule }, SetBy::Me).unwrap();
    let seen = k.sees();
    assert_eq!(seen.ours.len(), 1);
    if !seen.ours[0].not.is_empty() {
        panic!("a rule fits there: {:?}", seen.ours[0].not);
    }
    k.press(Command::Give { own: Own::Rule(1) });
    let a = k.ctl.view().automations.clone();
    assert_eq!((a.rules.len(), a.flows.len()), (0, 0), "neither the rule nor a flow is left here");
    assert_eq!(k.there().len(), 1);
    assert!(k.there()[0].1);
    k.press(Command::MoveBack { id: a.moves[0].id });
    let flows = k.ctl.view().automations.flows.clone();
    assert_eq!((flows.len(), k.there().len()), (1, 0));
    assert_eq!((flows[0].on, &flows[0].steps), (true, &vec![Step::Invite]));
}

/// A flow with a block the other side does not have says which, and is not moved even when asked; one whose switch another uses says so.
#[test]
fn what_does_not_fit_is_named_and_stays() {
    let k = kit(64, vec![]);
    let odd = json!({ "type": "af_trigger_manual", "id": "a", "inputs": { "DO": { "block": { "type": "af_from_a_later_one", "id": "b" } } } });
    let before = k.vrcnext(&[whole("flow_a", "Odd", true, odd)]);
    let party = |t| Step::Switch { name: "Party".into(), turn: t };
    k.on(Flow::new(Start::Press, vec![Step::Picture]));
    k.on(Flow::new(Start::Press, vec![party(Turn::On)]));
    k.on(Flow::new(Start::Press, vec![party(Turn::Off)]));
    let seen = k.sees();
    assert_eq!((seen.theirs[0].not.len(), seen.theirs[0].flows.len()), (1, 0));
    let ours: Vec<(usize, Vec<String>)> = seen.ours.iter().map(|o| (o.not.len(), o.shared.clone())).collect();
    assert_eq!(ours, [(1, vec![]), (0, vec!["Party".to_string()]), (0, vec!["Party".to_string()])]);
    k.press(Command::Bring { theirs: "flow_a".into() });
    k.press(Command::Give { own: Own::Flow(1) });
    assert_eq!((k.stages(), k.theirs() == before, k.here().len()), (vec![], true, 3));
    assert!(k.here().iter().all(|f| f.1), "as they were");
}

/// A file of a shape not known here is shown to be so, and not a letter of it changes, whatever is pressed.
#[test]
fn a_file_not_known_here_is_never_written() {
    let k = kit(65, vec![]);
    k.vrcnext(&[]);
    let odd = br#"{ "Version": 2, "Flows": [], "Conditions": {} }"#.to_vec();
    std::fs::write(folder(&k).join(FILE), &odd).unwrap();
    let id = k.on(Flow::new(Start::Press, vec![tell()]));
    assert_eq!(k.sees().file, Reads::Strange);
    k.press(Command::Give { own: Own::Flow(id) });
    k.press(Command::Vrcnext);
    assert_eq!((k.theirs() == odd, k.flow(id).on), (true, true));
    assert_eq!(k.stages(), []);
}

/// A copy of VRCNext's file put back has a flow that came here: before ours acts again, it is off, and the person is asked. Theirs kept:
/// ours goes, and can be had back. Ours kept: it leaves their file again.
#[test]
fn a_copy_put_back_never_has_both_act() {
    for keep in [Way::Here, Way::There] {
        let k = kit(if keep == Way::Here { 66 } else { 67 }, vec![]);
        let before = k.vrcnext(&[says("flow_a", "Hello", true)]);
        k.press(Command::Bring { theirs: "flow_a".into() });
        assert_eq!(k.here(), on("Hello"));
        let id = k.ctl.view().automations.flows[0].id;
        k.ctl.flows_press(id).unwrap();
        k.turn();
        assert_eq!(k.went().len(), 1, "it runs here");

        std::fs::write(folder(&k).join(FILE), &before).unwrap();
        k.ctl.flows_press(id).unwrap();
        k.turn();
        assert_eq!(k.went().len(), 1, "not again");
        assert_eq!((k.here(), k.stages()[0].1), (vec![("Hello".to_string(), false)], Stage::Both));
        let free = [
            k.ctl.automations_do(Command::FlowOn { id, on: true }, SetBy::Me).is_ok(),
            k.ctl.automations_do(Command::SaveFlow { flow: Box::new(Flow { on: true, ..k.flow(id) }), instead_of: None, token: 1 }, SetBy::Me).is_ok(),
            k.ctl.automations_do(Command::RemoveFlow { id }, SetBy::Me).is_ok(),
        ];
        assert_eq!(free, [false; 3], "held until it is chosen");

        let number = k.ctl.view().automations.moves[0].id;
        k.press(Command::MoveKeep { id: number, way: keep });
        match keep {
            Way::Here => assert_eq!((k.here(), k.there()), (on("Hello"), vec![])),
            Way::There => {
                assert_eq!((k.here(), k.there()), (vec![], on("Hello")));
                k.press(Command::MoveBack { id: number });
                assert_eq!((k.here(), k.there()), (on("Hello"), vec![]));
            }
        }
    }
}

/// The same found at the start: ours is off from the first moment. And a move cut in the middle is finished then.
#[test]
fn the_start_looks_first() {
    let k = kit(68, vec![]);
    let before = k.vrcnext(&[says("flow_a", "Hello", true)]);
    k.press(Command::Bring { theirs: "flow_a".into() });
    std::fs::write(folder(&k).join(FILE), &before).unwrap();
    let k = k.again();
    assert_eq!((k.here(), k.stages()[0].1), (vec![("Hello".to_string(), false)], Stage::Both));

    // As if the computer had stopped after "ours off" was kept and before their file was changed.
    {
        let rt = k.ctl.automations.locked();
        let conn = rt.conn.as_ref().unwrap();
        let kept = orbiters_core::history_store::meta(conn, MOVES).unwrap().replace("\"both\"", "\"going\"");
        orbiters_core::history_store::set_meta(conn, MOVES, &kept).unwrap();
    }
    let k = k.again();
    assert_eq!(k.here(), [("Hello".to_string(), false)]);
    k.ctl.moves_turn();
    assert_eq!((k.here(), k.there()), (on("Hello"), vec![]));
}

/// A list of moves that cannot be read is left as it is: nothing moves.
#[test]
fn a_list_that_cannot_be_read_stops_every_move() {
    let k = kit(69, vec![]);
    let before = k.vrcnext(&[says("flow_a", "Hello", true)]);
    let broken = r#"[{"id":1,"way":"sideways"}]"#;
    orbiters_core::history_store::set_meta(k.ctl.automations.locked().conn.as_ref().unwrap(), MOVES, broken).unwrap();
    let k = k.again();
    assert!(k.ctl.view().automations.moves_lost);
    assert!(k.ctl.automations_do(Command::Bring { theirs: "flow_a".into() }, SetBy::Me).is_err());
    k.press(Command::Vrcnext);
    assert_eq!((k.theirs() == before, k.here()), (true, vec![]));
    assert_eq!(orbiters_core::history_store::meta(k.ctl.automations.locked().conn.as_ref().unwrap(), MOVES).as_deref(), Some(broken));
}

/// A flow that waits to go and is deleted meanwhile goes nowhere.
#[test]
fn one_deleted_while_it_waits_is_not_moved() {
    let k = kit(70, vec![]);
    let before = k.vrcnext(&[]);
    k.open(true);
    let id = k.on(Flow::new(Start::Press, vec![tell()]));
    k.press(Command::Give { own: Own::Flow(id) });
    assert_eq!((k.stages().len(), k.flow(id).on), (1, true));
    k.ctl.automations_do(Command::RemoveFlow { id }, SetBy::Me).unwrap();
    k.open(false);
    k.press(Command::Vrcnext);
    assert_eq!((k.stages(), k.theirs() == before), (vec![], true));
}

/// With four flows there, no more go: said so by itself, not as something that does not fit, and nothing changes when asked all the same.
#[test]
fn a_full_vrcnext_takes_no_more() {
    let k = kit(71, vec![]);
    let four: Vec<Value> = (0..4).map(|n| says(&format!("flow_{n}"), "Hello", true)).collect();
    let before = k.vrcnext(&four);
    let id = k.on(Flow::new(Start::Press, vec![tell()]));
    let ours = k.sees().ours.remove(0);
    assert!(ours.not.is_empty() && ours.full.is_some());
    k.press(Command::Give { own: Own::Flow(id) });
    assert_eq!((k.stages(), k.theirs() == before, k.flow(id).on), (vec![], true, true));
}
