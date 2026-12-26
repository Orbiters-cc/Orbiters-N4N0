//! The steps and starts of the sixth slice against a made-up VRChat, a made-up Discord and made-up MIDI devices: nothing here posts, closes a
//! program or opens a device.

use super::super::flows::tests::{kit, ok, only, person, tell, Kit, KIRA, MOSS};
use super::super::midi::tests::Made as Pads;
use super::*;
use crate::automations_view::{Address, Command};
use orbiters_core::launcher::{Presence, Status};
use orbiters_n4n0_core::automations::{Condition, SetBy};
use orbiters_n4n0_core::flows::also::Dial;
use orbiters_n4n0_core::flows::Goes;
use orbiters_n4n0_core::routes::midi::What;
use std::sync::Mutex;

const TOKEN: &str = "made-up_token_of_a_channel_that_is_not_there";

#[derive(Default)]
struct Made {
    posts: Mutex<Vec<(String, Value)>>,
    says: Mutex<Option<u16>>,
    closed: Mutex<Vec<Option<u32>>>,
}

impl Outside for Made {
    fn post(&self, address: &str, body: &str) -> Option<u16> {
        self.posts.locked().push((address.to_string(), serde_json::from_str(body).unwrap()));
        *self.says.locked()
    }

    fn close(&self, _: &Controller, pid: Option<u32>) -> Result<(), String> {
        self.closed.locked().push(pid);
        Ok(())
    }
}

fn made(k: &Kit) -> Arc<Made> {
    let made = Arc::new(Made::default());
    *made.says.locked() = Some(204);
    k.ctl.flows.locked().outside = Some(made.clone());
    made
}

fn channel(k: &Kit) -> Hook {
    let address = Address(format!("https://discord.com/api/webhooks/123456789012345678/{TOKEN}"));
    k.ctl.automations_do(Command::HookAdd { address, name: " Lounge ".into() }, SetBy::Me).unwrap();
    k.ctl.view().automations.hooks[0].clone()
}

fn pressed(steps: Vec<Step>) -> Flow {
    Flow::new(Start::Press, steps)
}

/// The question on the page, answered.
fn answers(k: &Kit, yes: bool) -> String {
    let asks = k.ctl.view().automations.asks.clone();
    let [ask] = asks.as_slice() else { panic!("{asks:?}") };
    k.ctl.flows_answer(ask.id, yes);
    k.turn();
    ask.says.clone()
}

fn failed(k: &Kit) -> String {
    match k.went().first() {
        Some(Went::Failed { text, .. }) => text.clone(),
        other => panic!("{other:?}"),
    }
}

/// A post is asked about each time with its words, goes out as it was read, pings nobody whatever a world is called, and the way into a
/// private instance is never in it. The channel's address is in no state and in no file as it is.
#[test]
fn a_post_is_asked_about_each_time_and_goes_out_as_it_was_read() {
    let k = kit(0x61, vec![]);
    let discord = made(&k);
    k.in_a_room();
    k.ctl.update(|s| s.vrchat.world.world_name = Some("*Loud* @everyone".into()));
    let hook = channel(&k);
    assert_eq!((hook.id.as_str(), hook.name.as_str()), ("123456789012345678", "Lounge"));
    let state = serde_json::to_string(&k.ctl.view().automations).unwrap();
    let kept = k.ctl.automations.locked().conn.as_ref().and_then(|c| meta(c, HOOKS)).unwrap();
    assert!(!state.contains(TOKEN) && !kept.contains(TOKEN) && kept.contains("Lounge"));
    assert!(!format!("{:?}", Command::HookAdd { address: Address(TOKEN.into()), name: String::new() }).contains(TOKEN));
    let id = k.on(pressed(vec![Step::Discord { hook: hook.clone(), text: "**Come** to {world}".into(), card: true }]));
    k.ctl.flows_press(id).unwrap();
    k.turn();
    assert!(discord.posts.locked().is_empty(), "nothing before the yes");
    // Elsewhere since the question: what goes out is what was read.
    k.ctl.update(|s| s.vrchat.world.world_name = Some("Somewhere private".into()));
    assert_eq!(answers(&k, true), "Post to Lounge on Discord, with where you are: “**Come** to *Loud* @everyone”?");
    assert_eq!(k.went(), [Went::Done]);
    let (address, body) = discord.posts.locked().pop().unwrap();
    assert_eq!(address, format!("https://discord.com/api/webhooks/123456789012345678/{TOKEN}"));
    assert_eq!(body["content"], "**Come** to \\*Loud\\* \\@everyone");
    assert_eq!(body["allowed_mentions"], json!({ "parse": [] }));
    assert_eq!(body["embeds"][0]["title"], "\\*Loud\\* \\@everyone");
    assert_eq!(body["embeds"][0]["description"], "Invite · 1 person");
    assert!(body["embeds"][0].get("url").is_none(), "an instance not open to all: no way in");
    // Each time.
    k.ctl.flows_press(id).unwrap();
    k.turn();
    answers(&k, false);
    assert!(discord.posts.locked().is_empty() && k.went()[0] == Went::Refused);
    // A public one says how to come.
    k.ctl.update(|s| s.vrchat.world.instance = Some("77~region(eu)".into()));
    k.ctl.flows_press(id).unwrap();
    k.turn();
    *discord.says.locked() = Some(404);
    answers(&k, true);
    let (_, body) = discord.posts.locked().pop().unwrap();
    assert!(body["embeds"][0]["url"].as_str().unwrap().ends_with("instanceId=77~region(eu)"));
    assert!(failed(&k).contains("Lounge"), "{}", failed(&k));
    // Not there any more: said without a question.
    k.ctl.automations_do(Command::HookRemove { id: hook.id }, SetBy::Me).unwrap();
    k.ctl.flows_press(id).unwrap();
    k.turn();
    assert!(k.ctl.view().automations.asks.is_empty() && discord.posts.locked().is_empty());
    assert!(failed(&k).contains("add it again"));
    // Discord's address and no other.
    for no in ["https://example.com/api/webhooks/123456789012345678/abcdefghijklmnopqrstuvwxyz", "http://discord.com/api/webhooks/1/2", "Lounge"] {
        assert!(k.ctl.automations_do(Command::HookAdd { address: Address(no.into()), name: String::new() }, SetBy::Me).is_err(), "{no}");
    }
}

/// VRChat is closed after a yes, each time, and nobody is asked while it does not run.
#[test]
fn closing_vrchat_asks_each_time() {
    let k = kit(0x62, vec![]);
    let pc = made(&k);
    let id = k.on(pressed(vec![Step::Close]));
    k.ctl.flows_press(id).unwrap();
    k.turn();
    assert!(k.ctl.view().automations.asks.is_empty() && failed(&k).contains("not running"));
    k.in_a_room();
    k.ctl.update(|s| s.vrchat.pid = Some(4242));
    for yes in [false, true] {
        k.ctl.flows_press(id).unwrap();
        k.turn();
        assert!(pc.closed.locked().is_empty());
        assert_eq!(answers(&k, yes), "Close VRChat?");
    }
    assert_eq!(*pc.closed.locked(), [Some(4242)]);
    assert_eq!(k.went()[..2], [Went::Done, Went::Refused]);
}

/// "Wait until my status is Do not disturb": what follows comes when it is so, and not at all once the time is over.
#[test]
fn what_follows_comes_once_it_holds_or_not_at_all() {
    let k = kit(0x63, vec![]);
    let busy = Check::There(Condition::MyStatus { any_of: vec![Status::Busy] });
    let id = k.on(pressed(vec![Step::Until { check: Box::new(busy), minutes: 2 }, tell()]));
    let look = |k: &Kit| {
        k.ctl.flows.locked().later.iter_mut().for_each(|l| l.at = now_s());
        k.turn()
    };
    k.ctl.flows_press(id).unwrap();
    let wait = k.turn().expect("looked at again");
    assert!(wait <= Duration::from_secs(LOOK_S as u64), "{wait:?}");
    look(&k);
    assert!(k.band().is_none() && k.went().is_empty());
    k.ctl.update(|s| s.launcher.me.as_mut().unwrap().status = Status::Busy);
    assert_eq!(look(&k), None, "nothing waits any more");
    assert!(k.band().is_some() && k.went() == [Went::Done]);
    // So already: at once.
    k.ctl.flows_press(id).unwrap();
    assert_eq!(k.turn(), None);
    assert_eq!(k.went(), [Went::Done, Went::Done]);
    // Never so.
    k.ctl.update(|s| s.launcher.me.as_mut().unwrap().status = Status::Active);
    k.ctl.flows_press(id).unwrap();
    k.turn();
    k.ctl.flows.locked().later[0].over = Some(now_s());
    assert_eq!(look(&k), None);
    assert!(failed(&k).starts_with("It waited 2 min: "), "{}", failed(&k));
    // Turned off meanwhile: forgotten.
    k.ctl.flows_press(id).unwrap();
    k.turn();
    k.ctl.flows_switch(id, false).unwrap();
    assert_eq!(k.turn(), None);
    assert_eq!(k.went().len(), 3);
}

/// A device is open while a flow that is on starts by one of its pads, and only then; one that is not there is said, and heard once it is back.
#[test]
fn a_pad_starts_a_flow_and_its_device_is_open_only_for_that() {
    let k = kit(0x64, vec![]);
    let devices = Pads::new(&["Keys"], &[]);
    k.ctl.midi.stand_in(devices.clone());
    let dial = Dial { device: "Pads".into(), channel: 1, what: What::Note(36) };
    k.turn();
    assert_eq!(devices.listed.load(std::sync::atomic::Ordering::Relaxed), 0, "without such a flow the devices are not even listed");
    let id = k.on(Flow::new(Start::Midi { dial, is: Goes::On }, vec![tell()]));
    k.turn();
    assert_eq!(k.ctl.view().automations.away, [Device { name: "Pads".into(), held: false }]);
    assert!(devices.opened().is_empty(), "{:?}", devices.opened());
    devices.ins.locked().push("Pads".into());
    k.ctl.flows_devices_look();
    assert!(k.ctl.view().automations.away.is_empty());
    assert_eq!(devices.opened(), ["Pads"]);
    let until = |done: &dyn Fn() -> bool| (0..4000).any(|_| done() || { std::thread::sleep(Duration::from_millis(5)); false });
    assert!(devices.says("Pads", [0x90, 36, 100]) && until(&|| !k.ctl.flows.locked().queue.is_empty()));
    k.turn();
    assert_eq!(k.went(), [Went::Done]);
    assert!(k.band().is_some());
    k.ctl.flows_switch(id, false).unwrap();
    k.turn();
    assert!(devices.opened().is_empty() && k.ctl.flows.locked().engine.at_rest());
}

/// The home world, the status text and the bio are the account's own: set without a question, each asked of VRChat once, and not when it is
/// so already. Without a world there is none to make home.
#[test]
fn the_accounts_texts_and_home_are_set() {
    let k = kit(0x65, vec![ok(), (200, json!({ "statusDescription": "Playing" })), (200, json!({ "bio": "Hello" }))]);
    let me = k.me.clone();
    let home = k.on(pressed(vec![Step::Home { world: None }]));
    k.ctl.flows_press(home).unwrap();
    k.turn();
    assert!(failed(&k).contains("no world") && k.asked().is_empty());
    k.in_a_room();
    k.ctl.flows_press(home).unwrap();
    k.turn();
    assert_eq!((k.went()[0].clone(), k.asked()), (Went::Done, vec![format!("PUT /users/{me}")]));
    let texts = k.on(pressed(vec![Step::StatusText { text: "Playing".into() }]));
    for _ in 0..2 {
        k.ctl.flows_press(texts).unwrap();
        k.turn();
    }
    assert_eq!((k.went()[..2].to_vec(), k.asked().len()), (vec![Went::Done, Went::Done], 2), "the second time it is so already");
    let bio = k.on(pressed(vec![Step::Bio { text: "Hello".into() }]));
    k.ctl.flows_press(bio).unwrap();
    k.turn();
    assert_eq!((k.went()[0].clone(), k.asked().len()), (Went::Done, 3), "a few seconds after the change before it");
    assert!(k.ctl.view().automations.asks.is_empty());
}

/// Whoever is asked for an invite, invited, or answered is asked about first; a yes sends it once.
#[test]
fn what_reaches_a_friend_waits_for_a_yes() {
    let slot = json!([{ "slot": 11, "message": "old", "remainingCooldownMinutes": 0, "canBeUpdated": true }]);
    let now = json!([{ "slot": 11, "message": "In a minute", "remainingCooldownMinutes": 60, "canBeUpdated": true }]);
    let k = kit(0x66, vec![ok(), ok(), (200, slot.clone()), (200, now), ok(), ok()]);
    k.in_a_room();
    k.friends(&[(KIRA, Presence::InGame), (MOSS, Presence::InGame)]);
    let ask = k.on(pressed(vec![Step::AskInvite { to: Some(person(KIRA)), text: String::new() }]));
    let bring = k.on(pressed(vec![Step::Bring { people: vec![person(MOSS)] }]));
    for (id, says, path) in [(ask, "Ask Kira for an invite?", format!("POST /requestInvite/{KIRA}")), (bring, "Invite Moss here?", format!("POST /invite/{MOSS}"))] {
        let before = k.asked().len();
        k.ctl.flows_press(id).unwrap();
        k.turn();
        assert_eq!(k.asked().len(), before);
        assert_eq!(answers(&k, true), says);
        assert_eq!(k.asked()[before..], [path]);
        assert_eq!(k.went()[0], Went::Done);
    }
    k.on(Flow::new(Start::InviteRequest { who: only(&[KIRA]) }, vec![Step::Answer { text: "In a minute".into() }]));
    k.asks_for_an_invite("not_answer", KIRA);
    k.turn();
    assert_eq!(answers(&k, true), "Answer Kira “In a minute”?");
    let me = &k.me;
    assert_eq!(k.asked()[2..5], [format!("GET /message/{me}/requestResponse"), format!("PUT /message/{me}/requestResponse/11"), "POST /invite/not_answer/response".to_string()]);
    assert_eq!(k.went()[0], Went::Done);
    assert!(k.ctl.view().launcher.invites.is_empty(), "put away once answered");
    assert_eq!(k.asked().iter().filter(|a| a.starts_with("POST")).count(), 3);
}

/// What a flow brought over from VRCNext posts to is kept with it, under a name of its own until the person gives it one.
#[test]
fn a_channel_that_came_along_keeps_the_name_it_was_given() {
    let k = kit(0x67, vec![]);
    let hook = channel(&k);
    let rt = k.ctl.automations.locked();
    let conn = rt.conn.as_ref().unwrap();
    let came = [(hook.id.clone(), format!("https://discord.com/api/webhooks/123456789012345678/{TOKEN}2")), ("999999999999991234".to_string(), format!("https://discord.com/api/webhooks/999999999999991234/{TOKEN}"))];
    let all = with_hooks(conn, &came).unwrap();
    assert!(!all.contains(TOKEN));
    set_meta(conn, HOOKS, &all).unwrap();
    assert_eq!(hooks(conn).iter().map(|h| h.name.clone()).collect::<Vec<_>>(), ["Lounge", "Discord channel 1234"]);
    assert_eq!(orbiters_core::sealed::open_text(&kept(conn)[0].sealed, SEAL).unwrap(), came[0].1);
}

/// Try it now says and plays, and does none of these.
#[test]
fn a_try_does_none_of_them() {
    let k = kit(0x68, vec![]);
    let outside = made(&k);
    k.in_a_room();
    let hook = channel(&k);
    let steps = vec![tell(), Step::Discord { hook, text: "Hi".into(), card: false }, Step::Close, Step::Home { world: None }, Step::AskInvite { to: Some(person(KIRA)), text: String::new() }];
    let start = Start::Midi { dial: Dial { device: "Pads".into(), channel: 1, what: What::Control(7) }, is: Goes::Above { than: 64_000 } };
    k.ctl.automations_do(Command::Try { flow: Box::new(Flow::new(start, steps)), token: 9 }, SetBy::Me).unwrap();
    k.turn();
    assert_eq!(k.ctl.view().automations.tried.as_ref().map(|t| t.token), Some(9));
    assert!(k.band().is_some() && k.asked().is_empty() && k.ctl.view().automations.asks.is_empty());
    assert!(outside.posts.locked().is_empty() && outside.closed.locked().is_empty());
}
