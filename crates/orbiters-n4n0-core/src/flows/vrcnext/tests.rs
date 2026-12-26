//! Made-up flows and files only.
use super::here::here;
use super::there::{room, there};
use super::*;
use crate::automations::{Condition, Person};
use crate::flows::{walk, Check, Clock, Flow, Goes, More, Sound, Start, Step, Turn, Who};
use crate::watches::When;
use orbiters_core::launcher::{InstanceAccess, Status};
use serde_json::json;

const KIRA: &str = "usr_00000000-0000-4000-8000-00000000bb01";
const MOSS: &str = "usr_00000000-0000-4000-8000-00000000bb02";
const CAFE: &str = "wrld_00000000-0000-4000-8000-0000000000c1";
const FOX: &str = "avtr_00000000-0000-4000-8000-0000000000f1";

pub(crate) fn name(id: &str) -> Option<String> {
    Some(match id {
        KIRA => "Kira",
        MOSS => "Moss",
        CAFE => "Moon Cafe",
        FOX => "Fox",
        "group_0" => "Close friends",
        "group_1" => "Others",
        _ => return None,
    }.into())
}

fn block(kind: &str, fields: Value, inputs: &[(&str, Value)]) -> Value {
    let inputs: Map<String, Value> = inputs.iter().map(|(k, v)| (k.to_string(), json!({ "block": v }))).collect();
    json!({ "type": kind, "id": format!("{:020}", kind.len()), "fields": fields, "inputs": inputs })
}

fn row(all: &[Value]) -> Value {
    all.iter().rev().cloned().reduce(|next, mut b| {
        b["next"] = json!({ "block": next });
        b
    }).unwrap()
}

fn tell(text: &str) -> Value {
    block("af_send_notification", json!({ "TEXT": text }), &[])
}

fn number(n: f64) -> Value {
    block("af_number", json!({ "VALUE": n }), &[])
}

pub(crate) fn flow_json(id: &str, name: &str, on: bool, roots: &[Value]) -> Value {
    json!({ "Id": id, "Name": name, "Enabled": on, "Workspace": { "blocks": { "languageVersion": 0, "blocks": roots } }, "CreatedAt": 1, "UpdatedAt": 2 })
}

/// A file as VRCNext writes it: two spaces, Windows' line ends.
pub(crate) fn file(flows: &[Value], switches: Value) -> Vec<u8> {
    let whole = json!({ "Flows": flows, "Conditions": switches, "ConditionDefaults": {} });
    serde_json::to_string_pretty(&whole).unwrap().replace('\n', "\r\n").into_bytes()
}

fn ours_of(roots: &[Value], switches: Value) -> Result<Vec<Flow>, Vec<String>> {
    let book = Book::read(Some(&file(&[flow_json("flow_a", "Evening", true, roots)], switches)));
    assert!(book.known);
    here(&book.flows[0], &book, &name).map(|f| f.flows)
}

fn one(root: Value) -> Flow {
    let mut all = ours_of(&[root], json!({ "quiet": true })).unwrap();
    assert_eq!(all.len(), 1);
    all.remove(0)
}

fn no(root: Value) -> Vec<String> {
    ours_of(&[root], json!({ "quiet": true })).unwrap_err()
}

#[test]
fn a_flow_goes_out_and_comes_back_and_the_file_is_the_same_character_for_character() {
    let hat = |t: &str| block("af_trigger_manual", json!({}), &[("DO", tell(t))]);
    let all = [flow_json("flow_a", "One", true, &[hat("a \"quoted\" ] } , { text\\")]), flow_json("flow_b", "Two", false, &[hat("b")]), flow_json("flow_c", "Drei – é 日本", true, &[])];
    for bom in [false, true] {
        for lines in ["\r\n", "\n", ""] {
            let mut text = String::from_utf8(file(&all, json!({ "quiet": true }))).unwrap();
            if lines.is_empty() {
                text = serde_json::to_string(&serde_json::from_str::<Value>(&text).unwrap()).unwrap();
            } else {
                text = text.replace("\r\n", lines);
            }
            let mut bytes = if bom { BOM.to_vec() } else { vec![] };
            bytes.extend(text.as_bytes());
            let book = Book::read(Some(&bytes));
            assert!(book.known && book.flows.len() == 3 && book.flows[0].on && !book.flows[1].on);
            assert_eq!(book.switches, [("quiet".to_string(), true)]);
            for f in &book.flows {
                let without = Book::read(Some(&book.without(&f.id).unwrap()));
                assert!(without.known && without.flows.len() == 2 && without.flow(&f.id).is_none());
                assert!(without.without(&f.id).is_none(), "not there to take out");
                let back = without.with(&f.raw, &[("quiet".into(), false)]).unwrap();
                if f.id == "flow_c" {
                    assert_eq!(back, bytes, "the last one back in its place");
                }
                let back = Book::read(Some(&back));
                assert_eq!(back.flow(&f.id).unwrap().raw, f.raw);
                assert_eq!(back.switches, book.switches, "a switch it has stays as it is");
                assert!(back.with(&f.raw, &[]).is_none(), "never twice");
            }
            // Every one out, then one in again.
            let mut left = book.clone();
            for f in &book.flows {
                left = Book::read(Some(&left.without(&f.id).unwrap()));
            }
            assert!(left.known && left.flows.is_empty());
            let again = Book::read(Some(&left.with(&book.flows[1].raw, &[("new \"one\"".into(), true)]).unwrap()));
            assert_eq!(again.flows[0].raw, book.flows[1].raw);
            assert_eq!(again.switch("new \"one\""), Some(true));
        }
    }
}

#[test]
fn a_file_that_does_not_exist_yet_takes_a_flow_and_a_switch() {
    let book = Book::read(None);
    assert!(book.known && book.flows.is_empty());
    let raw = flow_json("flow_a", "One", true, &[]).to_string();
    let book = Book::read(Some(&book.with(&raw, &[("quiet".into(), true)]).unwrap()));
    assert!(book.known && book.flow("flow_a").is_some() && book.switch("quiet") == Some(true));
    // One without any switches at all, as an older VRCNext would write it.
    let old = Book::read(Some(b"{\"Flows\":[]}"));
    let book = Book::read(Some(&old.with(&raw, &[("quiet".into(), false)]).unwrap()));
    assert!(book.known && book.switch("quiet") == Some(false));
}

#[test]
fn what_is_not_known_is_kept_as_it_is_and_never_written() {
    let hat = block("af_trigger_manual", json!({}), &[("DO", tell("a"))]);
    let good = flow_json("flow_a", "One", true, &[hat]);
    let known = |v: &Value| Book::read(Some(v.to_string().as_bytes()));
    let whole = json!({ "Flows": [good], "Conditions": {}, "ConditionDefaults": {} });
    assert!(known(&whole).known);
    let with = |path: &str, v: Value| {
        let mut w = whole.clone();
        *w.pointer_mut(path).unwrap() = v;
        w
    };
    let mut more_top = whole.clone();
    more_top["Order"] = json!(["flow_a"]);
    let mut more_flow = whole.clone();
    more_flow["Flows"][0]["Folder"] = json!("x");
    let odd = [
        more_top,
        more_flow,
        with("/Flows/0/Enabled", json!("yes")),
        with("/Flows/0/Name", json!(null)),
        with("/Flows/0/Id", json!("")),
        with("/Conditions", json!({ "quiet": "maybe" })),
        json!({ "Flows": [good, good], "Conditions": {} }),
        json!({ "flows": [good] }),
        json!({ "Flows": { "a": good } }),
        json!({ "Flows": [5] }),
        json!([]),
        json!({}),
    ];
    for v in &odd {
        let book = known(v);
        assert!(!book.known, "{v}");
        assert!(book.without("flow_a").is_none() && book.with(&good.to_string().replace("flow_a", "flow_z"), &[]).is_none(), "{v}");
    }
    assert_eq!(known(&odd[0]).flows[0].name, "One", "shown all the same");
    for bytes in [&b"{ \"Flows\": [ "[..], b"", b"\xff\xfe{}", b"{\"Flows\": [], \"Flows\": []}", b"{\"Flows\": [], // a remark\n}"] {
        assert!(!Book::read(Some(bytes)).known);
    }
    // A flow whose own blocks are odd leaves the file one to write; that flow is not moved.
    let mut inside = whole.clone();
    inside["Flows"][0]["Workspace"]["variables"] = json!([]);
    let book = known(&inside);
    assert!(book.known && here(&book.flows[0], &book, &name).is_err());
}

#[test]
fn their_triggers_are_ours() {
    let start = |kind: &str, fields: Value| one(block(kind, fields, &[("DO", tell("Hello"))])).start;
    assert_eq!(start("af_trigger_interval_minutes", json!({ "MIN": 45 })), Start::Every { minutes: 45 });
    assert_eq!(start("af_trigger_time", json!({ "HH": 9, "MM": 5, "AMPM": "PM" })), Start::At { minute: 21 * 60 + 5, days: vec![] });
    assert_eq!(start("af_trigger_time", json!({ "HH": 12, "MM": 0, "AMPM": "AM" })), Start::At { minute: 0, days: vec![] });
    assert_eq!(start("af_trigger_time", json!({ "HH": 21, "MM": 5, "AMPM": "24" })), Start::At { minute: 21 * 60 + 5, days: vec![] });
    assert_eq!(start("af_trigger_world_change", json!({})), Start::World);
    assert_eq!(start("af_trigger_user_joins", json!({ "FILTER": false })), Start::Someone { who: Who::Everyone, comes: true });
    assert_eq!(start("af_trigger_user_leaves", json!({ "FILTER": true, "USER_ID": KIRA })), Start::Someone { who: Who::People { people: vec![Person::new(KIRA, "Kira")] }, comes: false });
    assert_eq!(start("af_trigger_own_status_change", json!({})), Start::MyStatus { to: None });
    assert_eq!(start("af_trigger_manual", json!({})), Start::Press);
    assert_eq!(start("af_trigger_invite_received", json!({})), Start::Invited { who: Who::Anyone });
    assert_eq!(start("af_trigger_invite_request_received", json!({})), Start::InviteRequest { who: Who::Anyone });
    assert_eq!(start("af_trigger_friend_joins_instance", json!({ "FRIEND_ID": "" })), Start::Friend { who: Who::Anyone, when: When::InWorld, contains: None });
    let both = ours_of(&[block("af_trigger_user_joins_or_leaves", json!({ "FILTER": false }), &[("DO", tell("Hello"))])], json!({})).unwrap();
    assert_eq!(both.iter().map(|f| f.start.clone()).collect::<Vec<_>>(), [Start::Someone { who: Who::Everyone, comes: true }, Start::Someone { who: Who::Everyone, comes: false }]);
    // Several triggers, side by side or one under the other, are several flows; a block that hangs on nothing is none.
    let hat = |t: &str| block("af_trigger_manual", json!({}), &[("DO", tell(t))]);
    let several = ours_of(&[row(&[hat("a"), hat("b")]), tell("loose"), hat("c")], json!({})).unwrap();
    assert_eq!(several.iter().map(|f| f.steps[0].clone()).collect::<Vec<_>>(), ["a", "b", "c"].map(|t| Step::Tell { text: t.into() }));
    assert!(several.iter().all(|f| f.name == "Evening" && !f.on));
}

#[test]
fn their_checks_are_ours() {
    let who = || block("af_triggering_user", json!({}), &[]);
    let friend = || block("af_friend_obj", json!({ "FRIEND_ID": KIRA }), &[]);
    let yes = |b: bool| block("af_bool", json!({ "BOOL": if b { "TRUE" } else { "FALSE" } }), &[]);
    let eq = |a: Value, b: Value| block("af_compare", json!({ "OP": "EQ" }), &[("A", a), ("B", b)]);
    let and = |a: Value, b: Value| block("af_and", json!({}), &[("A", a), ("B", b)]);
    let or = |a: Value, b: Value| block("af_or", json!({}), &[("A", a), ("B", b)]);
    let own = |s: &str| block("af_own_status", json!({ "STATUS": s }), &[]);
    let checks = |asks: Value| one(block("af_trigger_user_joins", json!({ "FILTER": false }), &[("DO", block("af_if", json!({}), &[("IF0", asks), ("DO0", tell("x"))]))])).only_if;
    let playing = || block("af_is_game_running", json!({}), &[]);
    let quiet = || block("af_get_condition", json!({ "NAME": "quiet" }), &[]);
    let time = |h1, m1, h2, m2| block("af_between_time", json!({ "HH1": h1, "MM1": m1, "AMPM1": "24", "HH2": h2, "MM2": m2, "AMPM2": "24" }), &[]);
    let between = |from, to| vec![Check::Clock(Clock::Between { from, to })];
    assert_eq!(checks(time(22, 0, 5, 59)), between(22 * 60, 6 * 60), "their last minute is in it");
    assert_eq!(checks(time(8, 0, 23, 59)), between(8 * 60, 0));
    assert_eq!(checks(eq(time(22, 0, 5, 59), yes(false))), between(6 * 60, 22 * 60));
    assert_eq!(checks(time(0, 0, 23, 59)), vec![], "all day");
    assert_eq!(checks(block("af_is_time", json!({ "HH": 23, "MM": 59, "AMPM": "24" }), &[])), between(1439, 0));
    let mut days = json!({});
    for d in ["DAY_MO", "DAY_TU", "DAY_WE", "DAY_TH", "DAY_FR", "DAY_SA", "DAY_SU"] {
        days[d] = json!(d == "DAY_FR" || d == "DAY_SU");
    }
    assert_eq!(checks(block("af_on_days", days.clone(), &[])), vec![Check::Clock(Clock::Days { days: vec![4, 6] })]);
    assert_eq!(checks(eq(block("af_on_days", days, &[]), yes(false))), vec![Check::Clock(Clock::Days { days: vec![0, 1, 2, 3, 5] })]);
    assert_eq!(checks(block("af_on_days", json!({}), &[])), vec![], "no day ticked is every day there");
    assert_eq!(checks(and(playing(), eq(quiet(), yes(false)))), vec![Check::Clock(Clock::Playing), Check::More(More::Switch { name: "quiet".into(), on: false })]);
    assert_eq!(checks(eq(yes(true), quiet())), vec![Check::More(More::Switch { name: "quiet".into(), on: true })]);
    assert_eq!(checks(or(own("busy"), own("ask me"))), vec![Check::There(Condition::MyStatus { any_of: vec![Status::Busy, Status::AskMe] })], "one check with a choice");
    assert_eq!(checks(or(playing(), quiet())), vec![Check::Clock(Clock::Playing), Check::More(More::Switch { name: "quiet".into(), on: true }).joined(true)]);
    // Not (a or b) is neither.
    assert_eq!(checks(eq(or(quiet(), block("af_is_friend", json!({}), &[("USER", who())])), yes(false))).len(), 2);
    assert_eq!(checks(block("af_is_favorite_friend", json!({ "FAV_GROUP": "group_0" }), &[("USER", who())])), vec![Check::More(More::Favourite { group: Some(Person::new("group_0", "Close friends")), not: false })]);
    assert_eq!(checks(block("af_has_status", json!({ "STATUS": "join me" }), &[("USER", who())])), vec![Check::More(More::Theirs { any_of: vec![Status::JoinMe] })]);
    assert_eq!(checks(block("af_in_same_instance", json!({}), &[("USER", friend())])), vec![Check::There(Condition::Present { people: vec![Person::new(KIRA, "Kira")] })]);
    let me = block("af_own_user", json!({}), &[]);
    let world = block("af_get_current_world", json!({}), &[("USER", me)]);
    assert_eq!(checks(eq(world, block("af_world_obj", json!({ "WORLD_ID": CAFE }), &[]))), vec![Check::More(More::World { worlds: vec![Person::new(CAFE, "Moon Cafe")], not: false })]);
    assert_eq!(checks(block("af_is_my_avatar", json!({ "AVATAR_ID": FOX }), &[])), vec![Check::More(More::Avatar { avatars: vec![Person::new(FOX, "Fox")], not: false })]);
    let count = |op: &str| block("af_compare", json!({ "OP": op }), &[("A", block("af_get_user_count", json!({}), &[])), ("B", number(5.0))]);
    let turned = |op: &str| block("af_compare", json!({ "OP": op }), &[("A", number(5.0)), ("B", block("af_get_user_count", json!({}), &[]))]);
    let more = |players| Check::There(Condition::MoreThan { players });
    let fewer = |players| Check::There(Condition::FewerThan { players });
    assert_eq!(checks(count("GT")), vec![more(5)]);
    assert_eq!(checks(count("LT")), vec![fewer(5)]);
    assert_eq!(checks(turned("GT")), vec![fewer(5)], "5 is more than who is there");
    assert_eq!(checks(turned("LT")), vec![more(5)]);
    assert_eq!(checks(eq(count("GT"), yes(false))), vec![fewer(6)]);
    assert_eq!(checks(count("EQ")), vec![more(4), fewer(6)]);
    let kind = eq(block("af_get_instance_type", json!({}), &[]), block("af_instance_type_obj", json!({ "INSTANCE_TYPE": "private" }), &[]));
    assert_eq!(checks(kind), vec![Check::More(More::Access { any_of: vec![InstanceAccess::Invite] })]);
}

#[test]
fn who_invites_is_said_where_it_starts() {
    let from = |id: &str| block("af_invite_request_from_friend", json!({ "FRIEND_ID": id }), &[]);
    let two = block("af_or", json!({}), &[("A", from(KIRA)), ("B", from(MOSS))]);
    let invite = block("af_invite_friend", json!({}), &[("USER", block("af_triggering_user", json!({}), &[]))]);
    let f = one(block("af_trigger_invite_request_received", json!({}), &[("DO", block("af_if", json!({}), &[("IF0", two.clone()), ("DO0", invite.clone())]))]));
    assert_eq!(f.start, Start::InviteRequest { who: Who::People { people: vec![Person::new(KIRA, "Kira"), Person::new(MOSS, "Moss")] } });
    assert!(f.only_if.is_empty() && f.steps == [Step::Invite] && !f.asks(&Step::Invite));
    // To anyone who asks, N4N0 asks first: said, not hidden.
    let book = Book::read(Some(&file(&[flow_json("flow_a", "", true, &[block("af_trigger_invite_request_received", json!({}), &[("DO", invite.clone())])])], json!({}))));
    assert!(here(&book.flows[0], &book, &name).unwrap().asks());
    // What it does for everyone else would be lost.
    no(block("af_trigger_invite_request_received", json!({}), &[("DO", block("af_if_else", json!({}), &[("IF0", two), ("DO0", invite), ("ELSE", tell("no"))]))]));
}

#[test]
fn their_steps_are_ours() {
    let f = |all: &[Value]| one(block("af_trigger_user_joins", json!({ "FILTER": false }), &[("DO", row(all))]));
    let osc = |kind: &str, name: &str, v: Value| block(kind, json!({ "PARAM": name, "PICK": "" }), &[("VALUE", v)]);
    let yes = block("af_bool", json!({ "BOOL": "TRUE" }), &[]);
    let all = f(&[
        block("af_set_status", json!({ "STATUS": "ask me", "TEXT": "" }), &[]),
        osc("af_osc_set_bool", "Hat", yes.clone()),
        osc("af_osc_set_float", "/avatar/parameters/Glow", number(0.25)),
        osc("af_osc_set_float", "Glow", number(7.0)),
        osc("af_osc_set_int", "Outfit", number(3.0)),
        block("af_set_condition", json!({ "NAME": "quiet", "VALUE": "FALSE" }), &[]),
        block("af_switch_avatar_id", json!({ "AVATAR_ID": FOX }), &[]),
    ]);
    let set = |name: &str, to, turn| Step::Parameter { name: name.into(), to, turn };
    assert_eq!(
        all.steps,
        [
            Step::Status { status: Status::AskMe },
            set("Hat", 1000, true),
            set("Glow", 250, false),
            set("Glow", 1000, false),
            set("Outfit", 3000, false),
            Step::Switch { name: "quiet".into(), turn: Turn::Off },
            Step::Avatar { avatar: Person::new(FOX, "Fox") }
        ]
    );
    // What follows a wait in the same row does not wait there.
    let wait = |s: f64, then: Value| block("af_wait_for", json!({}), &[("SECS", number(s)), ("DO", then)]);
    let waits = f(&[tell("a"), wait(90.0, row(&[tell("b"), wait(5.0, tell("c"))])), tell("d")]);
    let says = |t: &str| Step::Tell { text: t.into() };
    assert_eq!(waits.steps, [says("a"), says("d"), Step::Wait { seconds: 90 }, says("b"), Step::Wait { seconds: 5 }, says("c")]);
    // A text with its changing parts.
    let join = |a: Value, b: Value| block("af_join_text", json!({}), &[("A", a), ("B", b)]);
    let part = |k: &str| block(k, json!({}), &[]);
    let text = |t: &str| block("af_text", json!({ "TEXT": t }), &[]);
    let value = join(part("af_get_joined_player_name"), join(text("is in"), part("af_get_world_name")));
    assert_eq!(f(&[block("af_send_notification_value", json!({}), &[("VALUE", value)])]).steps, [says("{friend} is in {world}")]);
    assert_eq!(f(&[block("af_send_advanced_notification", json!({ "TEXT": "Now" }), &[("VALUE", part("af_get_time"))])]).steps, [says("Now {time}")]);
    assert_eq!(f(&[tell("")]).steps, [says("Evening")], "its name is what VRCNext shows");
    // A cooldown and an "else" around everything.
    let rest = f(&[block("af_cooldown", json!({}), &[("SECS", number(300.0)), ("DO", tell("a"))])]);
    assert_eq!((rest.rest, rest.steps), (300, vec![says("a")]));
    let quiet = block("af_get_condition", json!({ "NAME": "quiet" }), &[]);
    let other = f(&[block("af_if_else", json!({}), &[("IF0", quiet), ("DO0", tell("a")), ("ELSE", tell("b"))])]);
    assert_eq!((other.steps, other.otherwise), (vec![says("a")], vec![says("b")]));
}

#[test]
fn what_does_not_fit_is_named_and_nothing_is_moved_in_part() {
    let manual = |does: Value| block("af_trigger_manual", json!({}), &[("DO", does)]);
    let mix = manual(row(&[
        tell("fits"),
        block("af_send_own_instance_info", json!({ "WEBHOOK": "https://example.invalid/" }), &[]),
        block("af_cooldown_else", json!({}), &[]),
        block("af_send_own_instance_info", json!({ "WEBHOOK": "https://example.invalid/" }), &[]),
        block("af_set_feature", json!({ "FEATURE": "vr_overlay" }), &[]),
    ]));
    assert_eq!(no(mix), ["Send an instance to Discord", "A cooldown with “else”", "Turn a part of VRCNext on or off"], "each once, in its order");
    assert_eq!(no(block("af_trigger_every_second", json!({}), &[("DO", tell("x"))])), ["Every second"]);
    assert_eq!(no(block("af_trigger_of_tomorrow", json!({}), &[("DO", tell("x"))])), ["Blocks of a newer VRCNext"]);
    assert_eq!(no(block("af_trigger_manual", json!({ "LATER": 1 }), &[("DO", tell("x"))])), ["Blocks of a newer VRCNext"]);
    let mut off = tell("x");
    off["enabled"] = json!(false);
    assert_eq!(no(manual(off)), ["A block that is turned off"]);
    let quiet = || block("af_get_condition", json!({ "NAME": "quiet" }), &[]);
    let when = |then: Value| block("af_if", json!({}), &[("IF0", quiet()), ("DO0", then)]);
    for does in [
        row(&[when(block("af_wait_for", json!({}), &[("SECS", number(5.0)), ("DO", tell("b"))])), tell("a")]),
        block("af_wait_for", json!({}), &[("SECS", number(0.5)), ("DO", tell("b"))]),
        block("af_set_condition", json!({ "NAME": "gone", "VALUE": "TRUE" }), &[]),
        block("af_set_status", json!({ "STATUS": "busy", "TEXT": "x".repeat(33) }), &[]),
        block("af_set_bio_text", json!({ "TEXT": "" }), &[]),
        block("af_answer_invite", json!({ "TEXT": "Later" }), &[]),
        block("af_request_invite", json!({}), &[("USER", block("af_own_user", json!({}), &[]))]),
        block("af_send_webhook", json!({ "WEBHOOK": "https://example.invalid/", "TEXT": "x" }), &[]),
        block("af_wait_until", json!({}), &[("COND", block("af_and", json!({}), &[("A", quiet()), ("B", block("af_is_game_running", json!({}), &[]))])), ("DO", tell("b"))]),
        block("af_osc_set_bool", json!({ "PARAM": "/chatbox/typing", "PICK": "" }), &[("VALUE", block("af_bool", json!({ "BOOL": "TRUE" }), &[]))]),
        tell("a {friend} of mine"),
        tell(&"x".repeat(121)),
        row(&[block("af_if_else", json!({}), &[("IF0", quiet()), ("DO0", row(&vec![tell("a"); 30])), ("ELSE", row(&vec![tell("b"); 30]))]), tell("c")]),
        block("af_if", json!({}), &[("DO0", tell("a"))]),
    ] {
        assert_eq!(no(manual(does.clone())).len(), 1, "{does}");
    }
    assert_eq!(no(tell("loose")), ["Nothing starts it"]);
    assert_eq!(no(block("af_trigger_manual", json!({}), &[])), ["It does nothing yet"]);
}

/// An "if" may stand anywhere there, and does here: it comes over among the steps, its "else" with it, and goes back.
#[test]
fn an_if_among_the_steps_goes_both_ways() {
    let quiet = || block("af_get_condition", json!({ "NAME": "quiet" }), &[]);
    let when = |then: Value| block("af_if", json!({}), &[("IF0", quiet()), ("DO0", then)]);
    let or = |then: Value, other: Value| block("af_if_else", json!({}), &[("IF0", quiet()), ("DO0", then), ("ELSE", other)]);
    let says = |t: &str| Step::Tell { text: t.into() };
    let on = || vec![Check::More(More::Switch { name: "quiet".into(), on: true })];
    let only = |steps: Vec<Step>, otherwise: Vec<Step>| Step::If { only_if: on(), steps, otherwise };
    for (does, steps) in [
        (row(&[tell("a"), when(tell("b")), tell("c")]), vec![says("a"), only(vec![says("b")], vec![]), says("c")]),
        (row(&[or(tell("a"), tell("b")), tell("c")]), vec![only(vec![says("a")], vec![says("b")]), says("c")]),
        (block("af_wait_for", json!({}), &[("SECS", number(5.0)), ("DO", when(tell("b")))]), vec![Step::Wait { seconds: 5 }, only(vec![says("b")], vec![])]),
    ] {
        let f = one(block("af_trigger_manual", json!({}), &[("DO", does)]));
        assert_eq!((&f.steps, f.only_if.len(), f.needs()), (&steps, 0, 6));
        let book = Book::read(None);
        let book = Book::read(Some(&book.with(&there(&f, &book, &[], &[], 0).unwrap().raw, &[("quiet".into(), true)]).unwrap()));
        assert_eq!(here(&book.flows[0], &book, &name).unwrap().flows[0].steps, steps);
    }
    // One with "else" inside another keeps it for itself.
    let f = one(block("af_trigger_manual", json!({}), &[("DO", when(or(tell("a"), tell("b"))))]));
    assert_eq!((f.only_if, f.otherwise.len(), f.steps), (on(), 0, vec![only(vec![says("a")], vec![says("b")])]));
}

/// VRCNext has no repeat: a flow with one stays, and it is said why, once.
#[test]
fn a_repeat_does_not_go_there() {
    let again = |steps| Step::Loop { how: walk::How::Times { times: 2 }, steps };
    let f = Flow::new(Start::Press, vec![again(vec![again(vec![Step::Tell { text: "a".into() }])]), again(vec![Step::Tell { text: "a".into() }])]);
    assert_eq!(there(&f, &Book::read(None), &[], &[], 0).unwrap_err(), ["A repeat: VRCNext has no block for it"]);
    let waits = Step::If { only_if: vec![Check::Clock(Clock::Playing)], steps: vec![Step::Wait { seconds: 5 }, Step::Tell { text: "a".into() }], otherwise: vec![] };
    let f = Flow::new(Start::Press, vec![waits, Step::Tell { text: "b".into() }]);
    assert_eq!(there(&f, &Book::read(None), &[], &[], 0).unwrap_err(), ["An “only if” that waits, with more after it"]);
}

/// The rich ones of ours that fit, each with nothing VRCNext does not do.
pub(crate) fn ours() -> Vec<Flow> {
    let kira = || Who::People { people: vec![Person::new(KIRA, "Kira")] };
    let tell = |t: &str| Step::Tell { text: t.into() };
    let mut all = vec![
        Flow { only_if: vec![Check::Clock(Clock::Between { from: 22 * 60, to: 6 * 60 }), Check::Clock(Clock::Playing)], rest: 300, ..Flow::new(Start::Someone { who: kira(), comes: true }, vec![tell("{friend} is in {world}")]) },
        Flow { only_if: vec![Check::There(Condition::MyStatus { any_of: vec![Status::JoinMe, Status::Active] })], otherwise: vec![tell("no")], ..Flow::new(Start::World, vec![Step::Status { status: Status::Busy }, Step::Wait { seconds: 60 }, tell("b")]) },
        Flow { only_if: vec![Check::More(More::Switch { name: "quiet".into(), on: false }), Check::More(More::Avatar { avatars: vec![Person::new(FOX, "Fox")], not: true }).joined(true)], ..Flow::new(Start::Press, vec![Step::Switch { name: "party".into(), turn: Turn::On }, Step::Parameter { name: "Hat".into(), to: 1000, turn: true }]) },
        Flow { only_if: vec![Check::There(Condition::MoreThan { players: 3 }), Check::More(More::World { worlds: vec![Person::new(CAFE, "Moon Cafe")], not: false }), Check::More(More::Access { any_of: vec![InstanceAccess::Public, InstanceAccess::FriendsPlus] })], ..Flow::new(Start::Every { minutes: 30 }, vec![tell("{people} here at {time}")]) },
        Flow::new(Start::InviteRequest { who: kira() }, vec![Step::Invite]),
        Flow { only_if: vec![Check::There(Condition::Absent { people: vec![Person::new(MOSS, "Moss")] })], ..Flow::new(Start::Friend { who: kira(), when: When::InWorld, contains: None }, vec![Step::Avatar { avatar: Person::new(FOX, "Fox") }]) },
    ];
    for (i, f) in all.iter_mut().enumerate() {
        (f.id, f.account, f.name, f.on, f.made_at) = (i as u64 + 1, "usr_me".into(), format!("Flow {i}"), true, 7);
        f.kind = f.needs();
        f.valid().unwrap();
    }
    all
}

#[test]
fn ours_there_and_back_is_the_same_flow() {
    for f in ours() {
        let book = Book::read(None);
        let fits = there(&f, &book, &[], &["quiet".into()], 5_000).unwrap();
        let book = Book::read(Some(&book.with(&fits.raw, &fits.switches).unwrap()));
        assert!(book.known && book.flows[0].on);
        let back = here(&book.flows[0], &book, &name).unwrap().flows;
        assert_eq!(back.len(), 1);
        let back = Flow { id: f.id, account: f.account.clone(), on: f.on, made_at: f.made_at, ..back[0].clone() };
        assert_eq!(back, f, "{}", fits.raw);
        assert_eq!(fits.id, super::there::id(&f), "always the same number");
    }
}

#[test]
fn whom_a_flow_of_ours_starts_for_is_asked_there() {
    let book = Book::read(None);
    let groups = ["group_0".to_string(), "group_1".to_string()];
    let tell = || vec![Step::Tell { text: String::new() }];
    let two = Who::People { people: vec![Person::new(KIRA, "Kira"), Person::new(MOSS, "Moss")] };
    let f = there(&Flow::new(Start::Someone { who: two.clone(), comes: true }, tell()), &book, &groups, &[], 0).unwrap();
    assert_eq!(triggers(&f.raw), 2, "a trigger for each");
    let raw = |who: Who| there(&Flow::new(Start::Someone { who, comes: false }, tell()), &book, &groups, &[], 0).unwrap().raw;
    assert_eq!(raw(Who::Favourites).matches("af_is_favorite_friend").count(), 2, "either group");
    assert!(raw(Who::Anyone).contains("af_is_friend"));
    assert!(!raw(Who::Everyone).contains("af_is_friend") && !raw(Who::Everyone).contains("af_if"));
    // "Otherwise" is for them too, and for nobody else.
    let other = Flow { only_if: vec![Check::Clock(Clock::Playing)], otherwise: tell(), ..Flow::new(Start::InviteRequest { who: two }, tell()) };
    let raw = there(&other, &book, &groups, &[], 0).unwrap().raw;
    let v: Value = serde_json::from_str(&raw).unwrap();
    let outer = &v["Workspace"]["blocks"]["blocks"][0]["inputs"]["DO"]["block"];
    assert_eq!((&outer["type"], &outer["inputs"]["DO0"]["block"]["type"]), (&json!("af_if"), &json!("af_if_else")));
}

#[test]
fn what_vrcnext_does_not_do_is_named() {
    let book = Book::read(None);
    let no = |f: Flow| there(&f, &book, &[], &[], 0).unwrap_err();
    let kira = Who::People { people: vec![Person::new(KIRA, "Kira")] };
    let tell = || vec![Step::Tell { text: "x".into() }];
    let online = Flow::new(Start::Friend { who: kira.clone(), when: When::Online, contains: None }, vec![Step::Sound { sound: Sound::Boop }, Step::Picture]);
    assert_eq!(no(online), ["When Kira comes online", "play a sound", "take a picture"]);
    assert_eq!(no(Flow::new(Start::Parameter { name: "Hat".into(), is: Goes::On }, tell())), ["When Hat turns on"]);
    assert_eq!(no(Flow { once: true, ..Flow::new(Start::Press, tell()) }), ["It ends by itself"]);
    assert_eq!(no(Flow::new(Start::Friend { who: kira, when: When::InWorld, contains: None }, vec![Step::Invite])), ["Ask me before inviting"]);
    assert_eq!(no(Flow { rest: 7_200, ..Flow::new(Start::Press, tell()) }), ["A pause of more than an hour"]);
    assert_eq!(no(Flow { only_if: vec![Check::Clock(Clock::Playing)], rest: 60, otherwise: tell(), ..Flow::new(Start::Press, tell()) }), ["A pause between runs, with “otherwise”"]);
    // Its own limits are not about the flow: it fits, and there is no room.
    let press = Flow::new(Start::Press, tell());
    let full: Vec<Value> = (0..4).map(|i| flow_json(&format!("flow_{i}"), "x", false, &[])).collect();
    let full = Book::read(Some(&file(&full, json!({}))));
    assert!(there(&press, &full, &[], &[], 0).is_ok() && room(&full, 1).is_err());
    let hats: Vec<Value> = (0..16).map(|_| block("af_trigger_manual", json!({}), &[])).collect();
    let many = Book::read(Some(&file(&[flow_json("flow_a", "x", true, &hats)], json!({}))));
    assert!(there(&press, &many, &[], &[], 0).is_ok() && room(&many, 1).is_err());
}

/// What they do on the account, on Discord and to the game is ours too; what asks here is said to.
#[test]
fn their_account_steps_are_ours_and_ask() {
    use crate::flows::also::Hook;
    let playing = || block("af_is_game_running", json!({}), &[]);
    let address = "https://discord.com/api/webhooks/123456789/a-token_of_a_made_up_channel";
    let friend = || block("af_friend_obj", json!({ "FRIEND_ID": KIRA }), &[]);
    let root = block("af_trigger_invite_received", json!({}), &[("DO", block("af_wait_until", json!({}), &[
        ("COND", playing()),
        ("STATE", block("af_bool", json!({ "BOOL": "TRUE" }), &[])),
        ("DO", row(&[
            block("af_set_status", json!({ "STATUS": "busy", "TEXT": "away" }), &[]),
            block("af_set_bio_text", json!({ "TEXT": "Hello" }), &[]),
            block("af_set_home_world", json!({}), &[]),
            block("af_answer_invite", json!({ "TEXT": "Later" }), &[]),
            block("af_request_invite", json!({}), &[("USER", friend())]),
            block("af_invite_friend", json!({}), &[("USER", friend())]),
        ])),
    ]))]);
    let kira = || Person::new(KIRA, "Kira");
    let steps = vec![
        Step::Until { check: Box::new(Check::Clock(Clock::Playing)), minutes: 30 },
        Step::Status { status: Status::Busy },
        Step::StatusText { text: "away".into() },
        Step::Bio { text: "Hello".into() },
        Step::Home { world: None },
        Step::Answer { text: "Later".into() },
        Step::AskInvite { to: Some(kira()), text: String::new() },
    ];
    let mut got = one(root);
    assert_eq!(got.steps.pop(), Some(Step::Bring { people: vec![kira()] }));
    assert_eq!((got.steps, got.kind), (steps, 5));

    let posts = block("af_trigger_manual", json!({}), &[("DO", row(&[
        block("af_send_advanced_webhook", json!({ "WEBHOOK": address, "TEXT": "In" }), &[("VALUE", block("af_get_avatar_name", json!({}), &[]))]),
        block("af_send_webhook", json!({ "WEBHOOK": address, "TEXT": "Bye" }), &[]),
        block("af_close_vrchat", json!({}), &[]),
    ]))]);
    let book = Book::read(Some(&file(&[flow_json("flow_a", "Evening", true, &[posts])], json!({}))));
    let fits = here(&book.flows[0], &book, &name).unwrap();
    let hook = || Hook { id: "123456789".into(), name: "Discord channel 6789".into() };
    assert_eq!(fits.hooks, [("123456789".to_string(), address.to_string())], "once, and not in the flow");
    let post = |text: &str| Step::Discord { hook: hook(), text: text.into(), card: false };
    assert_eq!(fits.flows[0].steps, [post("In {avatar}"), post("Bye"), Step::Close]);
    assert!(fits.asks() && !serde_json::to_string(&fits.flows).unwrap().contains("a-token"));

    // What is on a day of the year, or has a status text, is asked as there.
    let date = block("af_is_date", json!({ "DD": 31, "MM": 12, "YYYY": 2026 }), &[]);
    let text = block("af_own_status_text", json!({ "TEXT": "away" }), &[]);
    let when = |asks: Value| one(block("af_trigger_manual", json!({}), &[("DO", block("af_if", json!({}), &[("IF0", asks), ("DO0", tell("x"))]))])).only_if;
    assert_eq!(when(date), [Check::Clock(Clock::Date { month: 12, day: 31, year: Some(2026) })]);
    assert_eq!(when(text), [Check::More(More::MyText { contains: "away".into(), whole: true })]);
}

/// A step that asks each time here never goes where it would not.
#[test]
fn what_asks_here_stays_here() {
    use crate::flows::also::Hook;
    let book = Book::read(None);
    let of = |steps: Vec<Step>| there(&Flow::new(Start::Press, steps), &book, &[], &[], 0);
    let kira = Person::new(KIRA, "Kira");
    for step in [Step::Close, Step::Discord { hook: Hook { id: "123456789".into(), name: "Party".into() }, text: "x".into(), card: false }, Step::Bring { people: vec![kira.clone()] }, Step::AskInvite { to: Some(kira), text: String::new() }, Step::StatusText { text: "x".into() }] {
        assert_eq!(of(vec![step.clone()]).unwrap_err().len(), 1, "{step:?}");
    }
    let goes = [
        Flow::new(Start::Press, vec![Step::Until { check: Box::new(Check::Clock(Clock::Playing)), minutes: 30 }, Step::Home { world: None }, Step::Bio { text: "Hello".into() }]),
        Flow { only_if: vec![Check::Clock(Clock::Date { month: 1, day: 2, year: Some(2027) }), Check::More(More::MyText { contains: "x".into(), whole: true })], ..Flow::new(Start::Press, vec![Step::Tell { text: "In {avatar} {instance}".into() }]) },
    ];
    for f in goes {
        let f = Flow { name: "Evening".into(), on: true, ..f };
        let fits = there(&f, &book, &[], &[], 0).unwrap();
        let there = Book::read(Some(&book.with(&fits.raw, &fits.switches).unwrap()));
        let back = here(&there.flows[0], &there, &name).unwrap().flows;
        assert_eq!((&back[0].steps, &back[0].only_if), (&f.steps, &f.only_if), "{}", fits.raw);
    }
}
