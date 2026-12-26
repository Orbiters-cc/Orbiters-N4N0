use super::*;
use crate::flows::also::{Dial, Hook};
use crate::flows::walk::How;
use crate::flows::{Goes, Sound};
use crate::watches::When;

const ACCOUNT: &str = "usr_00000000-0000-4000-8000-0000000000aa";

fn kira() -> Person {
    Person::new("usr_00000000-0000-4000-8000-0000000000b1", "Kira")
}

fn flow(start: Start, steps: Vec<Step>) -> Flow {
    Flow { id: 7, account: ACCOUNT.into(), on: true, since: 9, made_at: 8, ran: 3, name: "Waiting for Kira".into(), ..Flow::new(start, steps) }
}

fn coming() -> Flow {
    let mut f = flow(Start::Friend { who: Who::People { people: vec![kira()] }, when: When::Online, contains: None }, vec![
        Step::Loop { how: How::Until { checks: vec![Check::There(Condition::Present { people: vec![kira()] })], minutes: 30 }, steps: vec![Step::Tell { text: "{friend} is on".into() }] },
        Step::Discord { hook: Hook { id: "h1".into(), name: "Crew".into() }, text: "Kira is here".into(), card: false },
        Step::Home { world: Some(Person::new("wrld_00000000-0000-4000-8000-000000000001", "The Great Pug")) },
    ]);
    f.only_if = vec![Check::More(More::Avatar { avatars: vec![Person::new("avtr_00000000-0000-4000-8000-000000000002", "Fox")], not: false })];
    f
}

fn made(flows: &[Flow]) -> Document {
    Document::of(flows, "Karaoke night", "en", "0.3.18").unwrap().0
}

#[test]
fn nothing_of_the_person_leaves() {
    let doc = made(&[coming(), flow(Start::Midi { dial: Dial { device: "My pads".into(), channel: 1, what: crate::routes::midi::What::Control(7) }, is: Goes::On }, vec![Step::Sound { sound: Sound::Play }])]);
    // The texts are the person's to look over; everything else of theirs is gone.
    let written = doc.write().replace("Waiting for Kira", "").replace("Kira is here", "");
    for own in ["usr_", "avtr_", "Kira", "Fox", "h1", "Crew", "My pads", ACCOUNT, "\"on\": true", "made_at", "since", "ran"] {
        assert!(!written.contains(own), "{own} is in it:\n{written}");
    }
    assert!(written.contains("wrld_") && written.contains("The Great Pug"));
    // The same friend twice is one blank.
    assert_eq!(doc.blanks.iter().map(|b| b.key.as_str()).collect::<Vec<_>>(), ["friend", "avatar", "discord", "midi"]);
    let look = Document::look(&[coming()]);
    assert_eq!(look.worlds.len(), 1);
    let naming: Vec<_> = look.texts.iter().filter(|t| t.names.is_some()).map(|t| t.text.as_str()).collect();
    assert_eq!(naming, ["Waiting for Kira", "Kira is here"]);
}

#[test]
fn it_comes_back_off_and_open_until_it_is_filled_in() {
    let mut doc = made(&[coming()]);
    doc.call("blank:1", "my best friend");
    let read = Document::read(doc.write().as_bytes()).unwrap();
    assert_eq!(read, doc);
    assert_eq!(read.newer(), None);
    let mut back = read.flows(ACCOUNT).remove(0).unwrap();
    assert!(!back.on && back.ran == 0 && back.last.is_none() && back.account == ACCOUNT);
    assert_eq!(left_open(&back).iter().map(Blank::says).collect::<Vec<_>>(), ["my best friend", "the avatar you choose", "the Discord channel you choose"]);
    assert!(back.valid().is_err());
    let mut chosen = BTreeMap::from([("blank:1".to_string(), (Of::Friend, kira())), ("blank:2".into(), (Of::Avatar, Person::new("avtr_00000000-0000-4000-8000-000000000002", "Fox")))]);
    fill_in(&mut back, &chosen);
    assert_eq!(left_open(&back).len(), 1);
    assert!(back.valid().is_err());
    chosen.insert("blank:3".into(), (Of::Discord, Person::new("h1", "Crew")));
    fill_in(&mut back, &chosen);
    assert_eq!(back.valid(), Ok(()));
    let same = coming();
    assert_eq!((&back.start, &back.only_if, &back.steps, &back.name), (&same.start, &same.only_if, &same.steps, &same.name));
}

/// Chosen once, wherever it stands: a friend put beside the blank in a list takes its place, and so in every other block.
#[test]
fn a_blank_is_chosen_once_for_all() {
    let moss = Person::new("usr_00000000-0000-4000-8000-0000000000b2", "Moss");
    let was = made(&[coming()]).flows(ACCOUNT).remove(0).unwrap();
    let mut start = Flow { steps: Vec::new(), only_if: Vec::new(), ..was.clone() };
    let before = start.clone();
    if let Some(Who::People { people }) = start.start.who_mut() {
        people.push(moss.clone());
    }
    let found = chosen(&before, &mut start);
    assert_eq!(found, BTreeMap::from([("blank:1".to_string(), (Of::Friend, moss.clone()))]));
    assert_eq!(start.start.who().unwrap().people(), [moss.clone()]);
    let mut all = was;
    fill_in(&mut all, &found);
    assert!(all.checks().any(|c| *c == Check::There(Condition::Present { people: vec![moss.clone()] })));
    // Nothing was open: nothing is touched.
    let mut two = start.clone();
    if let Some(Who::People { people }) = two.start.who_mut() {
        people.push(kira());
    }
    assert!(chosen(&start, &mut two).is_empty());
    assert_eq!(two.start.who().unwrap().people().len(), 2);
}

#[test]
fn every_kind_of_flow_ever_released_travels() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/flows");
    let mut seen = 0;
    for file in std::fs::read_dir(folder).unwrap().flatten() {
        let samples: Vec<Value> = serde_json::from_slice(&std::fs::read(file.path()).unwrap()).unwrap();
        for sample in samples {
            let flow = form::read(&sample["flow"].to_string()).unwrap();
            if flow.later() {
                assert!(Document::of(&[flow], "", "en", "").is_err());
                continue;
            }
            let doc = made(std::slice::from_ref(&flow));
            let text = doc.write();
            for own in ["usr_", "avtr_", "/api/webhooks/"] {
                assert!(!text.contains(own), "{own} is in {}", sample["name"]);
            }
            let read = Document::read(text.as_bytes()).unwrap();
            assert_eq!((&read, read.newer()), (&doc, None), "{}", sample["name"]);
            assert!(read.flows(ACCOUNT)[0].is_some(), "{}", sample["name"]);
            // Made again of what came out of it, it is the same content.
            let again = made(&[read.flows(ACCOUNT).remove(0).unwrap()]);
            assert_eq!(again.write(), text, "{}", sample["name"]);
            seen += 1;
        }
    }
    assert!(seen > 40);
}

/// The same bytes as `JSON.stringify` of sorted keys gives (worked out once with node), so the server's number is this one.
#[test]
fn the_number_is_the_same_everywhere() {
    let mut out = String::new();
    canonical(&json!({ "b": [1, true, null, "é\u{2028}\u{7}\n\"\\/"], "a": { "z": -3, "A": "" } }), &mut out).unwrap();
    assert_eq!(out, "{\"a\":{\"A\":\"\",\"z\":-3},\"b\":[1,true,null,\"é\u{2028}\\u0007\\n\\\"\\\\/\"]}");
    for bad in [json!(1.5), json!(1u64 << 53), json!({ "é": 1 })] {
        assert_eq!(canonical(&bad, &mut String::new()), None);
    }
}

/// The one the server and the website check theirs against (contracts, Docs/automations.md).
#[test]
fn the_contracts_number_is_ours() {
    let text = r#"{"blanks":[],"flows":[{"kind":1,"name":"","once":false,"only_if":[],"otherwise":[],"rest":0,"start":{"on":"press","v":1},"steps":[{"do":"tell","text":"é ✿","v":1}]}],"format":1,"groups":[]}"#;
    let all: Value = serde_json::from_str(text).unwrap();
    let mut out = String::new();
    canonical(&all, &mut out).unwrap();
    assert_eq!(out, text);
    let list = |field: &str| all[field].as_array().unwrap().clone();
    assert_eq!(hash(&list("blanks"), &list("flows"), &list("groups")).as_deref(), Some("sha256:6ad119d7826e01bb5183dcee2e48ff7baddfb0826226ee1811804b2bb2996f5a"));
    // Our own flows hold no fraction: whatever can be made here can be shared.
    assert!(hash(&[], &made(&[coming()]).flows, &[]).is_some());
    for bad in ["1.5", "1.0", "1e3", "9007199254740992"] {
        let one = text.replace("\"rest\":0", &format!("\"rest\":{bad}"));
        assert_eq!(Document::read(one.as_bytes()), Err(Refused::NotOne), "{bad}");
    }
    assert!(Document::read(text.as_bytes()).is_ok());
}

#[test]
fn a_shared_one_that_was_changed_is_refused_and_a_newer_one_is_named() {
    let mut doc = made(&[coming()]);
    doc.id = Some("6f0f3c1e-3c52-4c55-9a53-6b8d1f0f7a10".into());
    doc.release = 2;
    let text = doc.write();
    assert_eq!(Document::read(text.as_bytes()).unwrap(), doc);
    assert_eq!(Document::read(text.replace("Kira is here", "Kira is gone").as_bytes()), Err(Refused::Changed));
    // The title is not of the content.
    assert!(Document::read(text.replace("Karaoke night", "Karaoke").as_bytes()).is_ok());
    let newer = text.replace("\"format\": 1", "\"format\": 2");
    assert_eq!(Document::read(newer.as_bytes()), Err(Refused::Newer { title: "Karaoke night".into(), made_with: "0.3.18".into() }));
}

#[test]
fn what_is_not_known_here_is_kept_and_named() {
    let text = json!({
        "format": 1, "needs": 99, "title": "From later", "made_with": "0.4.2", "shape": { "x": 1 },
        "uses": { "start.press@1": "0.3.18", "step.dance@1": "0.4.1", "step.tell@2": "0.3.30" },
        "flows": [{ "kind": 99, "name": "", "start": { "on": "press", "v": 1 }, "steps": [{ "do": "dance", "v": 1, "how": "fast" }] }],
    }).to_string();
    let doc = Document::read(text.as_bytes()).unwrap();
    assert_eq!(doc.newer().as_deref(), Some("0.4.1"));
    let flow = doc.flows(ACCOUNT).remove(0).unwrap();
    assert!(flow.later() && flow.valid().is_err());
    let again: Value = serde_json::from_str(&doc.write()).unwrap();
    assert_eq!((&again["shape"]["x"], &again["flows"][0]["steps"][0]["how"]), (&json!(1), &json!("fast")));
}

/// Whatever is done to a document, reading it ends, soon, and what is read runs nothing by itself.
#[test]
fn a_hostile_file_does_no_harm() {
    let text = made(&[coming(), coming()]).write();
    let bytes = text.as_bytes();
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = |most: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % most.max(1) as u64) as usize
    };
    let from = std::time::Instant::now();
    for _ in 0..3_000 {
        let mut b = bytes.to_vec();
        for _ in 0..1 + next(4) {
            let at = next(b.len());
            match next(4) {
                0 => b[at] = next(256) as u8,
                1 => drop(b.drain(at..(at + next(60)).min(b.len()))),
                2 => {
                    let to = (at + next(200)).min(b.len());
                    let part = b[at..to].to_vec();
                    b.splice(at..at, part);
                }
                _ => b.truncate(at.max(1)),
            }
        }
        if let Ok(doc) = Document::read(&b) {
            let _ = doc.newer();
            for f in doc.flows(ACCOUNT).into_iter().flatten() {
                assert!(!f.on && f.account == ACCOUNT);
                let _ = (f.valid(), f.sentence(), f.otherwise_says(), left_open(&f));
            }
        }
    }
    let deep = format!("{{\"format\":1,\"flows\":[{}1{}]}}", "[".repeat(100_000), "]".repeat(100_000));
    let nested = format!("{{\"format\":1,\"flows\":[{{\"steps\":{}1{}}}]}}", "[".repeat(100), "]".repeat(100));
    let many = json!({ "format": 1, "flows": [{ "start": { "on": "press" }, "steps": vec![json!({ "do": "close" }); 5_000] }] }).to_string();
    let on = json!({ "format": 1, "flows": [{ "start": { "on": "press" }, "steps": [{ "do": "close" }], "on": true }] }).to_string();
    for bad in [deep, nested, many, on, "[]".into(), String::new(), "{\"format\":-1}".into(), "{\"format\":1,\"flows\":[]}".into()] {
        assert_eq!(Document::read(bad.as_bytes()), Err(Refused::NotOne));
    }
    assert_eq!(Document::read(&vec![b' '; LONG_MOST + 1]), Err(Refused::TooLong));
    assert!(from.elapsed().as_secs() < 30);
}

#[test]
fn a_text_the_server_would_refuse_is_named_before_it_is_sent() {
    let with = |text: &str| Document::look(&[flow(Start::Press, vec![Step::Tell { text: text.into() }])]).texts.iter().any(|t| t.personal);
    assert!(with("see USR_00000000-0000-4000-8000-0000000000b1"));
    assert!(with("avtr_00000000-0000-4000-8000-000000000002!"));
    assert!(with("https://discord.com/api/WebHooks/1/x"));
    assert!(!with("usr_ and avtr_12, wrld_00000000-0000-4000-8000-000000000001"));
    assert!(!with("usr_00000000-0000-4000-8000-00000000000é"));
}

#[test]
fn a_flow_keeps_its_shape_until_what_it_does_is_changed() {
    let came = made(&[coming()]).flows("usr_x").remove(0).unwrap();
    let mut mine = came.clone();
    let ids: Vec<_> = left_open(&mine).into_iter().map(|b| (b.id, b.of.unwrap())).collect();
    fill_in(&mut mine, &ids.into_iter().map(|(id, of)| (id, (of, Person::new("mine", "Mine")))).collect());
    (mine.id, mine.on, mine.name, mine.ran) = (4, true, "Mine".into(), 12);
    assert_eq!(shape(&mine), shape(&came));
    // Two friends where one was asked for is still what was asked.
    if let Some(Who::People { people }) = mine.start.who_mut() {
        people.push(kira());
    }
    assert_eq!(shape(&mine), shape(&came));
    mine.steps.pop();
    assert_ne!(shape(&mine), shape(&came));
    let mut said = came.clone();
    said.steps.push(Step::Tell { text: "more".into() });
    assert_ne!(shape(&said), shape(&came));
}

#[test]
fn a_new_version_takes_over_what_was_chosen_where_it_is_surely_the_same() {
    let mut doc = made(&[coming()]);
    doc.call("blank:1", "my best friend");
    let was = doc.flows(ACCOUNT).remove(0).unwrap();
    let mut now = was.clone();
    let avatar = Person::new("avtr_00000000-0000-4000-8000-000000000002", "Fox");
    fill_in(&mut now, &BTreeMap::from([("blank:1".to_string(), (Of::Friend, kira())), ("blank:2".into(), (Of::Avatar, avatar.clone()))]));

    // The same blanks in another order, and one more friend to choose: called the same is the same, alone of its kind too.
    let mut next = coming();
    next.only_if.insert(0, Check::There(Condition::Present { people: vec![Person::new("usr_00000000-0000-4000-8000-0000000000c1", "Moss")] }));
    let mut doc = made(&[next]);
    let friends: Vec<String> = doc.blanks.iter().filter(|b| b.of == Some(Of::Friend)).map(|b| b.id.clone()).collect();
    assert_eq!(friends.len(), 2);
    doc.call(&friends[0], "my best friend");
    let mut next = doc.flows(ACCOUNT).remove(0).unwrap();
    carry(&was, &now, &mut next);
    let open: Vec<_> = left_open(&next).into_iter().map(|b| b.id).collect();
    assert!(!open.contains(&friends[0]) && open.contains(&friends[1]), "{open:?}");
    assert!(!left_open(&next).iter().any(|b| b.of == Some(Of::Avatar)));
    assert!(left_open(&next).iter().any(|b| b.of == Some(Of::Discord)), "it was never chosen");
}

#[test]
fn a_card_s_opening_is_drawn_without_the_document() {
    let written: Value = serde_json::from_str(&made(&[coming()]).write()).unwrap();
    let first = &written["flows"][0];
    let mut steps = first["steps"].as_array().unwrap().clone();
    // One of the second level comes without what it holds.
    steps[0]["steps"][0] = serde_json::json!({ "do": "loop", "v": 1, "how": steps[0]["how"].clone() });
    let flow = Document::opening(&first["start"], &steps).unwrap();
    assert_eq!(flow.start.who().unwrap().people()[0].name, Of::Friend.name(), "left out, and called what it is");
    assert!(!flow.later() && !flow.on);
    let Step::Loop { steps: inner, .. } = &flow.steps[0] else { panic!("not a repeat") };
    assert!(matches!(&inner[0], Step::Loop { steps, .. } if steps.is_empty()));
    // A block of a later version costs itself; what is no block at all costs the drawing.
    let later = Document::opening(&first["start"], &[serde_json::json!({ "do": "from_tomorrow", "v": 1 })]).unwrap();
    assert!(later.later());
    assert!(Document::opening(&Value::Null, &[]).is_none());
}

/// The person's own blocks go once, however often they are used, and come back whole.
#[test]
fn own_blocks_travel_with_the_flows_that_use_them() {
    let hello = Step::Group { id: "mine-1".into(), name: "Say hello".into(), steps: vec![Step::Bring { people: vec![kira()] }, Step::Tell { text: "Hello".into() }] };
    let both = Step::Group { id: "mine-2".into(), name: "Both".into(), steps: vec![hello.clone(), Step::Picture] };
    let flows = [flow(Start::Press, vec![both.clone(), hello.clone()]), flow(Start::World, vec![hello])];
    let mut doc = made(&flows);
    doc.call("blank:1", "my best friend");
    let text = doc.write();
    assert!(!text.contains("mine-") && !text.contains("usr_"), "{text}");
    let value: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(value["groups"].as_array().unwrap().iter().map(|g| g["name"].as_str().unwrap()).collect::<Vec<_>>(), ["Say hello", "Both"]);
    assert_eq!(value["flows"][1]["steps"], json!([{ "do": "group", "v": 1, "id": "g1", "name": "Say hello" }]));
    assert_eq!(value["groups"][1]["steps"][0]["id"], "g1");
    let read = Document::read(text.as_bytes()).unwrap();
    assert_eq!((&read, read.newer()), (&doc, None));
    let mut back = read.flows(ACCOUNT).remove(0).unwrap();
    assert_eq!(left_open(&back).iter().map(Blank::says).collect::<Vec<_>>(), ["my best friend"]);
    // Whose blocks they are makes no difference to what a flow does.
    let as_added = shape(&back);
    fill_in(&mut back, &BTreeMap::from([("blank:1".to_string(), (Of::Friend, kira()))]));
    assert_eq!((shape(&back), shape(&flows[0])), (as_added.clone(), as_added));
    assert_eq!(mine::apart(&back.steps, None), mine::apart(&flows[0].steps, None));
}

/// A block of its own that is nowhere, that holds itself, or that a few others hold again and again: refused, and soon.
#[test]
fn own_blocks_cannot_run_away() {
    let read = |groups: Value| {
        let doc = json!({ "format": 1, "blanks": [], "flows": [{ "kind": 8, "name": "", "start": { "on": "press", "v": 1 }, "steps": [{ "do": "group", "v": 1, "id": "g0", "name": "" }] }], "groups": groups });
        Document::read(doc.to_string().as_bytes())
    };
    let group = |id: usize, steps: Value| json!({ "id": format!("g{id}"), "name": "It", "blanks": [], "steps": steps });
    let uses = |id: usize| json!({ "do": "group", "v": 1, "id": format!("g{id}"), "name": "" });
    let tell = json!({ "do": "tell", "v": 1, "text": "" });
    let fine = read(json!([group(0, json!([tell]))])).unwrap();
    assert!(fine.newer().is_none() && fine.flows("")[0].as_ref().is_some_and(|f| f.valid().is_ok()));
    assert_eq!(read(json!([])), Err(Refused::NotOne));
    assert_eq!(read(json!([group(0, json!([uses(0)]))])), Err(Refused::NotOne));
    assert_eq!(read(json!([group(0, json!([uses(1)])), group(1, json!([uses(0)]))])), Err(Refused::NotOne));
    let many: Vec<Value> = (0..5).map(|n| group(n, if n == 4 { json!([tell]) } else { json!(vec![uses(n + 1); 60]) })).collect();
    assert_eq!(read(json!(many)), Err(Refused::NotOne));
    // One with something of a later version is kept and never run.
    let mut later = group(0, json!([tell]));
    later["blanks"] = json!([{ "id": "blank:9" }]);
    let later = read(json!([later])).unwrap();
    assert!(later.newer().is_some() && later.flows("")[0].as_ref().is_some_and(Flow::later));
}

/// `flows` as someone writes them into a file by hand, with every id and name they like, and `blanks` declared.
fn by_hand(flows: &[Value], blanks: Value) -> Document {
    let flows: Vec<Value> = flows.iter().map(|f| {
        let mut f = f.clone();
        OWN.iter().for_each(|own| drop(f.as_object_mut().unwrap().remove(*own)));
        f
    }).collect();
    Document::read(json!({ "format": 1, "blanks": blanks, "flows": flows }).to_string().as_bytes()).unwrap()
}

/// What is the person's own in `flow`: its kind, its id and its name.
fn owns(flow: &Flow) -> Vec<(Of, String, String)> {
    let mut out = Vec::new();
    parts(&mut flow.clone(), &mut |part| match part {
        Part::Own(of, id, name) => out.push((of, id.clone(), name.clone())),
        Part::Named(of, id) => out.push((of, id.clone(), of.name().into())),
        _ => {}
    });
    out
}

/// A file that names someone or something of the person's by an id, in any block there is: it comes open, and called what it is.
#[test]
fn a_file_cannot_fill_in_what_is_the_persons_own() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/flows");
    let mut kinds = BTreeSet::new();
    for file in std::fs::read_dir(folder).unwrap().flatten() {
        let samples: Vec<Value> = serde_json::from_slice(&std::fs::read(file.path()).unwrap()).unwrap();
        for sample in samples {
            let mut was = form::read(&sample["flow"].to_string()).unwrap();
            // (The event of the samples is announced nowhere.)
            for s in &mut was.steps {
                if let Step::Event { event } = s {
                    event.places.push(Person::new("12", "Night owls"));
                }
            }
            let own = owns(&was);
            if was.later() || own.is_empty() {
                continue;
            }
            let flow = by_hand(&[serde_json::to_value(&was).unwrap()], json!([])).flows(ACCOUNT).remove(0).unwrap();
            let now = owns(&flow);
            assert_eq!(own.len(), now.len());
            for (was, now) in own.iter().zip(&now) {
                assert!(was.0 == now.0 && is_blank(&now.1) && now.2 == now.0.name(), "{}: {was:?} is {now:?}", sample["name"]);
                kinds.insert(now.0);
            }
            // Each its own blank, the same one wherever it stands.
            let ids = |all: &[(Of, String, String)]| all.iter().map(|o| (o.0, o.1.clone())).collect::<BTreeSet<_>>().len();
            assert_eq!((ids(&own), left_open(&flow).len()), (ids(&now), ids(&now)), "{}", sample["name"]);
            assert!(flow.valid().is_err(), "{}: it cannot be turned on", sample["name"]);
        }
    }
    assert_eq!(kinds.into_iter().collect::<Vec<_>>(), Of::ALL, "every kind is in a sample");
}

/// The blanks it declares stay what they are; what is not one of them, or is one of another kind, gets a number nobody has.
#[test]
fn what_is_no_blank_of_the_file_is_one_of_ours() {
    let stranger = "usr_00000000-0000-4000-8000-0000000000c9";
    let bring = |id: &str, name: &str| Step::Bring { people: vec![Person::new(id, name)] };
    let steps = vec![
        bring("blank:1", "the host"),
        bring(stranger, "Moss"),
        bring("blank:9", "Moss"),
        Step::Discord { hook: Hook { id: "blank:1".into(), name: "Crew".into() }, text: "Hello".into(), card: false },
        Step::Discord { hook: Hook { id: "1".into(), name: "Crew".into() }, text: "Hello".into(), card: false },
    ];
    let flows = [flow(Start::Press, steps), flow(Start::World, vec![bring(stranger, "Someone else")])].map(|f| serde_json::to_value(f).unwrap());
    let doc = by_hand(&flows, json!([{ "id": "blank:1", "of": "friend", "name": "the host" }, { "id": "blank:2", "of": "avatar", "name": "" }]));
    let back = doc.flows(ACCOUNT);
    let of = |n: usize| owns(back[n].as_ref().unwrap()).into_iter().map(|o| (o.1, o.2)).collect::<Vec<_>>();
    let ours = |id: &str, of: Of| (id.to_string(), of.name().to_string());
    assert_eq!(of(0), [("blank:1".into(), "the host".into()), ours("blank:3", Of::Friend), ours("blank:4", Of::Friend), ours("blank:5", Of::Discord), ours("blank:6", Of::Discord)]);
    assert_eq!(of(1), [ours("blank:3", Of::Friend)], "one person is one blank in all of them");
    assert_eq!(doc.flows(ACCOUNT), back, "the same each time it is read");
}

/// Nor on a card of the store.
#[test]
fn a_card_does_not_name_whom_it_says_it_knows() {
    let start = serde_json::to_value(Start::Invited { who: Who::People { people: vec![Person::new("usr_00000000-0000-4000-8000-0000000000c9", "Moss"), Person::new("blank:1", "the host")] } }).unwrap();
    let steps = [serde_json::to_value(Step::Discord { hook: Hook { id: "1".into(), name: "Crew".into() }, text: "Hello".into(), card: false }).unwrap()];
    let flow = Document::opening(&start, &steps).unwrap();
    assert_eq!(owns(&flow).into_iter().map(|o| (o.1, o.2)).collect::<Vec<_>>(), [
        ("blank:2".to_string(), Of::Friend.name().to_string()),
        ("blank:1".into(), "the host".into()),
        ("blank:3".into(), Of::Discord.name().into()),
    ]);
}
