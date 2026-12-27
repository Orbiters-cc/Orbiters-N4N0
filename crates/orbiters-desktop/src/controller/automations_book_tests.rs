use super::*;
use crate::automations_view::Command;
use crate::controller::flows::tests::{friend, kit_in, ok, only, tell, KIRA};
use orbiters_core::launcher::{Presence, Source};
use orbiters_n4n0_core::automations::SetBy;
use orbiters_n4n0_core::flows::{Flow, Start, Step, Turn, Went};
use orbiters_n4n0_core::watches::When;

const ME: &str = "usr_00000000-0000-4000-8000-0000000d0001";
const OTHER: &str = "usr_00000000-0000-4000-8000-0000000d0002";

/// A folder of the test's own, gone when it ends.
struct Social(PathBuf);

impl Social {
    fn new(name: &str) -> Social {
        let dir = std::env::temp_dir().join(format!("orbiters-automations-book-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Social(dir)
    }
}

impl Drop for Social {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn turns(name: &str, turn: Turn) -> Flow {
    Flow { name: name.into(), ..Flow::new(Start::Press, vec![Step::Switch { name: name.into(), turn }]) }
}

fn sign_out(k: &crate::controller::flows::tests::Kit) {
    k.ctl.update(|s| (s.launcher.source, s.launcher.me) = (Source::Nothing, None));
}

/// Nobody ever signed in: a flow is made and runs. The account that signs in has it from then on, beside its own, with what it did; a
/// program that stopped in the middle of that does not make two of it.
#[test]
fn what_is_made_before_anyone_signs_in_runs_and_is_the_accounts_after() {
    let social = Social::new("taken");
    let older = history_store::open(&history_store::store_in(&social.0, ME)).unwrap();
    let theirs = Flow { id: 4, account: ME.into(), ..turns("Theirs", Turn::On) };
    store::put_flow(&older, 4, &serde_json::to_string(&theirs).unwrap()).unwrap();
    set_meta(&older, OPENED, &json!({ "at": 1, "account": OTHER }).to_string()).unwrap();

    let k = kit_in(&social.0, ME.into(), vec![]);
    k.turn();
    assert_eq!(k.ctl.view().automations.account.as_deref(), Some(""));
    let id = k.on(turns("Lamp", Turn::On));
    k.ctl.automations_do(Command::RunFlow { id }, SetBy::Me).unwrap();
    k.turn();
    assert_eq!((k.went(), k.ctl.view().automations.switches.clone()), (vec![Went::Done], vec!["Lamp".to_string()]));
    let own = history_store::open(&social.0.join(HERE)).unwrap();
    let (rows, gives) = (store::flows(&own).unwrap(), "the same".to_string());
    set_meta(&own, GIVES, &gives).unwrap();

    k.sign_in(ME);
    let seen = |k: &crate::controller::flows::tests::Kit| k.ctl.view().automations.flows.iter().map(|f| (f.id, f.name.clone(), f.account == ME, f.on)).collect::<Vec<_>>();
    let both = [(4, "Theirs".to_string(), true, false), (id + 4, "Lamp".to_string(), true, true)];
    assert_eq!(seen(&k), both);
    assert_eq!(k.ctl.view().automations.ran.iter().map(|r| r.flow).collect::<Vec<_>>(), [id + 4]);
    assert_eq!(k.ctl.view().automations.switches, ["Lamp"]);
    assert!(store::flows(&own).unwrap().is_empty(), "in one store alone");

    // It was stopped before they were taken away here.
    rows.iter().for_each(|(id, flow)| store::put_flow(&own, *id, flow).unwrap());
    set_meta(&own, GIVES, &gives).unwrap();
    let again = kit_in(&social.0, ME.into(), vec![]);
    again.sign_in(ME);
    assert_eq!(seen(&again), both);
    assert!(store::flows(&own).unwrap().is_empty());
}

/// Signed out, a flow that needs the account keeps its switch and does nothing, and what would have started it, or was under way, is not done
/// once the account is back; one that needs none runs all the while. A program that starts with nobody signed in has the same ones, and
/// another account does not.
#[test]
fn one_that_needs_the_account_waits_for_it_and_makes_up_for_nothing() {
    let social = Social::new("waits");
    let k = kit_in(&social.0, ME.into(), vec![ok(), ok()]);
    k.sign_in(ME);
    k.friends(&[(KIRA, Presence::Offline)]);
    let free = k.on(turns("Lamp", Turn::Flip));
    let comes = k.on(Flow::new(Start::Friend { who: only(&[KIRA]), when: When::Online, contains: None }, vec![tell()]));
    let later = k.on(Flow::new(Start::Press, vec![Step::Wait { seconds: 1 }, Step::StatusText { text: "Back".into() }]));
    k.turn();
    k.ctl.automations_do(Command::RunFlow { id: later }, SetBy::Me).unwrap();
    k.turn();
    assert_eq!(k.ctl.view().automations.running.len(), 1, "it waits its second");

    sign_out(&k);
    k.ctl.update(|s| s.launcher.friends = vec![friend(KIRA, Presence::InGame)].into());
    std::thread::sleep(std::time::Duration::from_millis(1_100));
    k.turn();
    assert!(k.ctl.view().automations.running.is_empty());
    assert!(k.ctl.automations_do(Command::RunFlow { id: later }, SetBy::Me).is_err());
    k.ctl.automations_do(Command::RunFlow { id: free }, SetBy::Me).unwrap();
    k.turn();
    k.sign_in(ME);
    k.turn();
    assert_eq!((k.asked(), k.band().is_none()), (vec![], true), "nothing late");
    assert_eq!(k.ctl.view().automations.ran.iter().map(|r| r.flow).collect::<Vec<_>>(), [free]);
    assert!([free, comes, later].iter().all(|id| k.flow(*id).on));
    k.friends(&[(KIRA, Presence::Offline)]);
    k.friends(&[(KIRA, Presence::InGame)]);
    k.turn();
    assert!(k.band().is_some(), "as before, untouched");

    let next = kit_in(&social.0, OTHER.into(), vec![]);
    next.turn();
    assert_eq!((next.ctl.view().automations.account.as_deref(), next.ctl.view().automations.flows.len()), (Some(ME), 3));
    next.sign_in(OTHER);
    let st = next.ctl.view().automations.clone();
    assert_eq!((st.account.as_deref(), st.flows.len(), st.others), (Some(OTHER), 0, 3));
}

/// What was drawn before signing in is not lost where the account has a playground already.
#[test]
fn what_is_drawn_lies_beside_what_the_account_has() {
    let ours = json!({ "stacks": [{ "of": { "Flow": 1 }, "at": [0.0, 0.0] }, { "at": [50.0, 10.0], "drawn": { "x": 1 } }] }).to_string();
    let theirs = json!({ "list": true, "stacks": [{ "of": { "Flow": 9 }, "at": [300.0, 0.0] }] }).to_string();
    let read = |b: Option<String>| serde_json::from_str::<Value>(&b.unwrap()).unwrap();
    assert_eq!(read(boards(None, &ours, 9))["stacks"][0]["of"]["Flow"], 10);
    let both = read(boards(Some(theirs), &ours, 9));
    assert_eq!((both["list"].as_bool(), both["stacks"].as_array().unwrap().len()), (Some(true), 2));
    assert_eq!((both["stacks"][1]["at"][0].as_f64(), both["stacks"][1]["drawn"]["x"].as_i64()), (Some(300.0 + BESIDE), Some(1)));
}
