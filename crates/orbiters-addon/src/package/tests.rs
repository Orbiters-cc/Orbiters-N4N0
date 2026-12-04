//! The contract's own vectors: what the server's side made, and is checked with.

use super::decide::*;
use super::documents::*;
use super::files::*;
use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use serde_json::Value;

fn read(name: &str) -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors").join(name);
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn keys(set: &Value) -> Keys {
    let keys = Keys::of(&[set["publicKey"].as_str().unwrap()]);
    assert!(!keys.is_empty());
    keys
}

#[test]
fn the_signed_documents_are_accepted_and_refused_as_the_server_does() {
    for (name, how_many) in [("documents.json", 64), ("documents-2.json", 4)] {
        let set = read(name);
        let keys = keys(&set);
        let vectors = set["vectors"].as_array().unwrap();
        assert_eq!(vectors.len(), how_many, "{name}");
        for v in vectors {
            let file = STANDARD.decode(v["file"].as_str().unwrap()).unwrap();
            let accepted = match v["kind"].as_str().unwrap() {
                "policy" => open_policy(&file, &keys).map(|o| o.digest),
                _ => open_manifest(&file, &keys).map(|o| o.digest),
            };
            assert_eq!(accepted.is_some(), v["accept"].as_bool().unwrap(), "{name}: {}", v["name"]);
            if let (Some(digest), Some(expected)) = (accepted, v["digest"].as_str()) {
                assert_eq!(digest, expected, "{name}: {}", v["name"]);
            }
        }
    }
}

fn state_of(v: &Value) -> State {
    let policy = v["policy"].as_object().map(|p| Accepted {
        epoch: p["epoch"].as_u64().unwrap() as u32,
        generation: p["generation"].as_u64().unwrap() as u32,
        digest: p["digest"].as_str().unwrap().into(),
        value: serde_json::from_value(p["value"].clone()).unwrap(),
        signed: String::new(),
        ended: p["ended"].as_bool().unwrap(),
    });
    let installed = v["installed"].as_object().map(|i| Installed { package_digest: i["packageDigest"].as_str().unwrap().into(), manifest: i["manifest"].as_str().unwrap().into() });
    State { policy, seen: v["seen"].as_i64().unwrap(), highest: serde_json::from_value(v["highest"].clone()).unwrap(), installed }
}

fn memory_of(v: &Value) -> Memory {
    let pending = v["pending"].as_object().map(|p| Pending { package_digest: p["packageDigest"].as_str().unwrap().into(), manifest: p["manifest"].as_str().unwrap().into(), verified: p["verified"].as_bool().unwrap() });
    Memory { good: v["good"].as_i64(), pending, running: v["running"].as_bool().unwrap() }
}

fn event_of(event: &Value, here: &mut Here) -> Event {
    let text = |name: &str| event[name].as_str().map(str::to_string);
    match event["type"].as_str().unwrap() {
        "answer" => Event::Answer(event["answer"].as_object().map(|a| Answer { status: a["status"].as_u64().unwrap() as u16, body: a.get("body").filter(|b| !b.is_null()).cloned() })),
        "verified" => Event::Verified(text("packageDigest").unwrap()),
        "start" => Event::Start,
        "check" => Event::Check,
        "cancel" => Event::Cancel,
        "signed-out" => Event::SignedOut,
        "sleep" => Event::Sleep,
        "restart" => Event::Restart,
        "state-lost" => Event::StateLost { kept: text("kept") },
        "upgrade" => {
            here.protocol = event["protocol"].as_u64().unwrap() as u32;
            Event::Check
        }
        other => panic!("{other}"),
    }
}

#[test]
fn every_scenario_of_the_contract_comes_to_what_it_says() {
    let set = read("scenarios.json");
    let mut here = Here {
        environment: serde_json::from_value(set["app"]["environment"].clone()).unwrap(),
        platform: serde_json::from_value(set["app"]["platform"].clone()).unwrap(),
        protocol: 0,
        keys: keys(&set),
    };
    let mut steps = 0;
    for s in set["scenarios"].as_array().unwrap() {
        here.protocol = set["app"]["protocol"].as_u64().unwrap() as u32;
        let (mut state, mut memory) = (state_of(&s["state"]), memory_of(&s["memory"]));
        for (n, one) in s["steps"].as_array().unwrap().iter().enumerate() {
            let event = &one["event"];
            let happened = event_of(event, &mut here);
            let out = step(&here, &mut state, &mut memory, &happened, event["now"].as_i64().unwrap(), event["mono"].as_i64().unwrap());
            let all = serde_json::json!({
                "run": out.run, "download": out.download, "install": out.install, "ask": out.ask,
                "epoch": state.policy.as_ref().map(|p| p.epoch), "installed": state.installed.as_ref().map(|i| &i.package_digest), "ended": state.policy.as_ref().map(|p| p.ended),
            });
            for (key, expected) in one["expect"].as_object().unwrap() {
                assert_eq!(&all[key], expected, "rule {}: {}, step {} ({}): {key}", s["rule"], s["name"], n + 1, event["type"]);
            }
            steps += 1;
        }
    }
    assert_eq!((set["scenarios"].as_array().unwrap().len(), steps), (79, 188));
}

#[test]
fn the_bytes_are_what_the_manifest_names_or_nothing() {
    let set = read("files.json");
    let file = File { name: "x".into(), role: Role::Program, size: set["file"]["size"].as_u64().unwrap(), sha256: set["file"]["sha256"].as_str().unwrap().into() };
    let said = |refused: &Value| match refused.as_str() {
        None => None,
        Some("not the file") => Some(NotIt::NotTheFile),
        Some("not the part that was asked for") => Some(NotIt::NotThePart),
        Some("an encoded body") => Some(NotIt::Encoded),
        Some("a wrong Content-Range") => Some(NotIt::WrongRange),
        Some("more bytes than the manifest says") => Some(NotIt::TooMuch),
        Some("incomplete") => Some(NotIt::Incomplete),
        Some("not the bytes the manifest names") => Some(NotIt::OtherBytes),
        Some(other) => panic!("{other}"),
    };
    for f in set["files"].as_array().unwrap() {
        let mut incoming = Incoming::new(&file);
        let came = f["parts"].as_array().unwrap().iter().try_for_each(|part| {
            let head = Head { status: part["status"].as_u64().unwrap() as u16, content_range: part["contentRange"].as_str().map(str::to_string), encoded: part["encoding"].is_string() };
            incoming.begins(part["from"].as_u64().unwrap_or(0), &head)?;
            incoming.bytes(part["bytes"].as_str().unwrap().as_bytes())
        });
        assert_eq!(came.and_then(|()| incoming.whole()).err(), said(&f["refused"]), "{}", f["name"]);
    }
    let manifest: Manifest = serde_json::from_value(set["manifest"].clone()).unwrap();
    for u in set["unpacked"].as_array().unwrap() {
        let entry = |e: &Value| Entry { path: e["path"].as_str().unwrap().into(), plain: e["type"] == "file" && e["links"].as_u64().unwrap_or(1) == 1, size: e["size"].as_u64().unwrap_or(0), sha256: e["sha256"].as_str().unwrap_or_default().into() };
        let entries: Vec<Entry> = u["entries"].as_array().unwrap().iter().map(entry).collect();
        let said = match u["refused"].as_str() {
            // (what macOS says of the bundle is asked of macOS)
            None | Some("not the signed bundle" | "not notarized") => None,
            Some("a link or special file") => Some(NotThat::Special),
            Some("an unsafe path") => Some(NotThat::Unsafe),
            Some("two files under one name") => Some(NotThat::Twice),
            Some("a file the manifest does not name") => Some(NotThat::NotNamed),
            Some("not the file the manifest names") => Some(NotThat::NotTheFile),
            Some("a file is missing") => Some(NotThat::Missing),
            Some(other) => panic!("{other}"),
        };
        assert_eq!(exactly(inventory(&manifest), &entries).err(), said, "{}", u["name"]);
    }
}

#[test]
fn the_keys_are_keys_or_there_are_none() {
    let set = read("documents.json");
    let key = set["publicKey"].as_str().unwrap();
    assert!(Keys::of(&[]).is_empty() && Keys::of(&["x"]).is_empty() && Keys::of(&[key, key]).is_empty() && Keys::of(&[key, ""]).is_empty());
    assert!(Keys::of(&["d3BVir4NfVL2lYsZcxzMoHr55p98WtCeGycc9UI40zo="]).is_empty(), "the app's own");
    // Until the owner's is there, nothing is believed.
    let vector = set["vectors"].as_array().unwrap().iter().find(|v| v["accept"] == true).unwrap();
    let file = STANDARD.decode(vector["file"].as_str().unwrap()).unwrap();
    assert!(open_manifest(&file, &Keys::default()).is_none() && open_manifest(&file, &Keys::of(&[key])).is_some());
}

/// Why an offered package is not installed, said for each way it can be wrong: its signature, its environment, its platform, its
/// protocol, a downgrade, its policy (refusals.json, on the signed files of documents.json).
#[test]
fn what_is_refused_is_refused_for_its_reason() {
    let documents = read("documents.json");
    let keys = keys(&documents);
    let file = |name: &str| documents["vectors"].as_array().unwrap().iter().find(|v| v["name"] == name).unwrap_or_else(|| panic!("{name}"))["file"].as_str().unwrap().to_string();
    let policy = STANDARD.decode(file("policy, valid for exactly 90 days")).unwrap();
    let policy = open_policy(&policy, &keys).unwrap();
    let cases = read("refusals.json");
    let cases = cases["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 15);
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let here = Here {
            environment: if case["here"]["environment"] == "prod" { Environment::Prod } else { Environment::Dev },
            platform: Platform::WindowsX64,
            protocol: case["here"]["protocol"].as_u64().unwrap_or(1) as u32,
            keys: keys.clone(),
        };
        let manifest = file(case["manifest"].as_str().unwrap());
        let digest = STANDARD.decode(&manifest).ok().and_then(|bytes| open_manifest(&bytes, &keys)).map(|o| o.digest);
        let state = State {
            policy: (case["policy"] == true).then(|| Accepted { epoch: policy.value.epoch, generation: policy.value.generation, digest: policy.digest.clone(), value: policy.value.clone(), signed: String::new(), ended: false }),
            seen: 0,
            highest: serde_json::from_value(case["highest"].clone()).unwrap(),
            installed: None,
        };
        let pending = (case["pending"] == true).then(|| Pending { package_digest: digest.clone().unwrap(), manifest: manifest.clone(), verified: false });
        let memory = Memory { good: Some(0), pending, running: false };
        let body = serde_json::json!({ "status": "available", "platform": "windows-x64", "policy": "", "manifest": manifest });
        let refused = here.refused(&state, &memory, &body, case["now"].as_i64().unwrap());
        let expected = match case["expect"].as_str() {
            None => None,
            Some("signature") => Some(Refused::Signature),
            Some("environment") => Some(Refused::Environment),
            Some("platform") => Some(Refused::Platform),
            Some("protocol") => Some(Refused::Protocol),
            Some("downgrade") => Some(Refused::Downgrade),
            Some("not-allowed") => Some(Refused::NotAllowed),
            Some(other) => panic!("{other}"),
        };
        assert_eq!(refused, expected, "{name}");
    }
    // An answer whose policy was not taken says nothing of its package; one without a package neither.
    let here = Here { environment: Environment::Dev, platform: Platform::WindowsX64, protocol: 1, keys: keys.clone() };
    let body = serde_json::json!({ "manifest": file("signed by another key") });
    assert_eq!(here.refused(&State::default(), &Memory::default(), &body, 0), None);
    assert_eq!(here.refused(&State::default(), &Memory { good: Some(0), ..Memory::default() }, &serde_json::json!({ "manifest": null }), 0), None);
}
