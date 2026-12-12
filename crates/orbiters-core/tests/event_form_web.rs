//! The app's Create event form against the website's own (batch 1214): `fixtures/event_form_web.json` holds inputs and what
//! the website's code made of them (`frontend/src/components/elements/events`: `newEventData`, `validateEventForm` with
//! `orderedErrorKeys`, `useEventSave.js` `eventBody`, `eventConfirmCopy.js` `publishConfirm`), run under the website's Jest
//! setup (English texts). The same input must give the same defaults, the same problems in the same order with the same
//! words, the same request body and the same publish question.

use orbiters_core::event_form::{Communities, Form};
use serde_json::{Map, Value};
use time::{format_description::well_known::Rfc3339, OffsetDateTime, UtcOffset};

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/event_form_web.json")).unwrap()
}

fn communities(f: &Value) -> Communities {
    serde_json::from_value(serde_json::json!({ "items": f["communities"] })).unwrap()
}

fn object(v: &Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap()
}

fn instant(s: &str) -> OffsetDateTime {
    OffsetDateTime::parse(s, &Rfc3339).unwrap()
}

#[test]
fn a_new_event_starts_as_the_website_s() {
    let f = fixture();
    let offset = UtcOffset::from_whole_seconds(f["offset"].as_i64().unwrap() as i32 * 60).unwrap();
    let form = Form::new(&communities(&f), instant(f["defaults"]["now"].as_str().unwrap()), &offset, None);
    assert_eq!(Value::Object(form.data.clone()), f["defaults"]["data"]);
    assert_eq!(Some(form.start.as_str()), f["defaults"]["data"]["startsAt"].as_str());
    assert_eq!(Some(form.end.as_str()), f["defaults"]["data"]["endsAt"].as_str());
}

#[test]
fn the_same_input_has_the_website_s_problems_in_its_order_and_words() {
    let f = fixture();
    let cases = f["validation"].as_array().unwrap();
    assert!(cases.len() >= 15);
    for case in cases {
        let form = Form::from_parts(object(&case["data"]), case["start"].as_str().unwrap(), case["end"].as_str().unwrap());
        let ours: Vec<(String, String)> = form.problems(instant(case["now"].as_str().unwrap())).into_iter().map(|(field, words)| (field.key(), words.to_string())).collect();
        let theirs: Vec<(String, String)> = case["errors"].as_array().unwrap().iter().map(|e| (e[0].as_str().unwrap().to_string(), e[1].as_str().unwrap().to_string())).collect();
        assert_eq!(ours, theirs, "{}", case["name"]);
    }
}

#[test]
fn the_same_input_sends_the_website_s_request_body() {
    let f = fixture();
    for case in f["bodies"].as_array().unwrap() {
        let form = Form::from_parts(object(&case["data"]), case["start"].as_str().unwrap(), case["end"].as_str().unwrap());
        // One knowing difference: with no extra step the website still sends firstStepTitle, which the server then
        // gives the VRChat instance over the event's title; the app has no field for it then, so it leaves it out.
        let mut body = case["body"].clone();
        if body["steps"].as_array().is_none_or(|s| s.is_empty()) {
            body.as_object_mut().unwrap().remove("firstStepTitle");
        }
        assert_eq!(form.event_body(), body, "{}", case["name"]);
        let request = form.request("22222222-2222-4222-8222-222222222222");
        assert_eq!(request["data"], body);
        assert_eq!(request["requestId"], "22222222-2222-4222-8222-222222222222");
        assert_eq!(request["confirmedStepRemovals"], serde_json::json!({}));
    }
}

#[test]
fn publish_says_what_the_website_says_is_posted_where() {
    let f = fixture();
    let c = communities(&f);
    let name = |id: &Value| c.items.iter().find(|x| Some(x.id.as_str()) == id.as_str()).map(|x| x.name.clone()).unwrap();
    for case in f["publish"].as_array().unwrap() {
        let form = Form::from_parts(object(&case["data"]), "2035-06-02T18:00:00.000Z", "2035-06-02T20:00:00.000Z");
        let words = form.publish_words().replace("{discord}", &name(&case["data"]["discordCommunityId"])).replace("{vrchat}", &name(&case["data"]["vrchatCommunityId"]));
        assert_eq!(Some(words.as_str()), case["description"].as_str(), "{}", case["name"]);
    }
}
