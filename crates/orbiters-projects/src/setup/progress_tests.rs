//! Recorded request and status sequences (batch 1202): the files Toolkit, My Avatar and this app leave in a project, in a folder of
//! the test's own.
use super::*;

fn request(version: Option<&str>) -> Request {
    Request {
        schema: 1,
        id: "3b1f83d0-478a-4421-b5fa-07cd659d29dc".into(),
        created_utc: "2026-12-02T21:25:40.9446853Z".into(),
        from: "Orbiters - N4N0 0.3.13-dev.51".into(),
        server: "http://127.0.0.1:4100/".into(),
        avatar: Avatar { id: "avtr_4f3b5bc4-87f0-4872-bc7e-22c5c071fdcf".into(), name: "The 1MB Ultirex".into(), scene: "Assets/ultifallbacktest.unity".into(), ..Avatar::default() },
        items: vec![Item { kind: "gallery".into(), asset_id: 30, version: version.map(str::to_owned), name: "N4N0".into() }],
        then: vec!["save-scene".into(), "open-build-panel".into()],
    }
}

fn put(project: &Path, rel: &str, text: &str) {
    let at = project.join(rel);
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::write(at, text).unwrap();
}

/// My Avatar's record of one installation, as 0.10.3 wrote it on the owner's project (2026-12-02).
fn job(stage: &str, version: &str, status: &str, updated: &str, extra: &str) -> String {
    let t = ticks(updated).unwrap();
    format!(
        r#"{{"id":"b2c44974e13b4d6ba873cdc907859cf8","avatar":"GlobalObjectId_V1-2-8b1a176eab3672c42bc8bd35ce7b024a-5483375914159793373-0","scenePath":"Assets/ultifallbacktest.unity","avatarName":"The 1MB Ultirex","assetId":30,"assetName":"N4N0","version":"{version}","stage":"{stage}","status":"{status}","context":"http://127.0.0.1:4100/|1","updatedAt":{t}{extra}}}"#
    )
}

fn jobs(list: &[String]) -> String {
    format!(r#"{{"jobs":[{}]}}"#, list.join(","))
}

/// The recorded case of 2026-12-02: the request written, never answered (Toolkit's question lost in a script reload), then the
/// owner pressed Update on N4N0 in Unity himself. Before his press: waiting. After it: reached, though the request was never
/// answered (the dialog used to wait for an answer that never came), and it is taken back so that Unity never asks it later.
#[test]
fn the_stuck_update_of_2026_12_02_is_seen_as_done_once_the_person_updated_by_hand() {
    let temp = tempfile::tempdir().unwrap();
    let (p, r) = (temp.path(), request(Some("1.0.26")));
    put(p, &format!("UserSettings/Orbiters/SetupRequests/{}.json", r.id), &serde_json::to_string(&r).unwrap());
    // An older installation, before the request: not this one.
    put(p, "Library/OrbitersMyAvatar/gallery-jobs.json", &jobs(&[job("complete", "1.0.25", "Installed.", "2026-12-01T16:18:17Z", "")]));
    assert_eq!(progress(p, &r).unwrap(), Progress::Waiting);
    // His own Update, running, then done.
    put(p, "Library/OrbitersMyAvatar/gallery-jobs.json", &jobs(&[job("import", "1.0.26", "Importing…", "2026-12-02T21:29:20Z", "")]));
    assert_eq!(progress(p, &r).unwrap(), Progress::Working { step: Some("Importing…".into()), asks: None });
    put(p, "Library/OrbitersMyAvatar/gallery-jobs.json", &jobs(&[job("complete", "1.0.26", "Updated to 1.0.26.", "2026-12-02T21:29:34.9846Z", "")]));
    assert_eq!(progress(p, &r).unwrap(), Progress::Reached { version: "1.0.26".into() });
    assert!(withdraw(p, &r.id).unwrap());
    assert!(!p.join(format!("UserSettings/Orbiters/SetupRequests/{}.json", r.id)).exists(), "never asked later");
}

/// The flow as Toolkit and My Avatar run it when the question is answered: Add (Toolkit's state file), My Avatar working and
/// asking the person something, then Toolkit's result. A result always wins.
#[test]
fn an_answered_request_is_followed_to_its_result() {
    let temp = tempfile::tempdir().unwrap();
    let (p, r) = (temp.path(), request(Some("1.0.26")));
    let dir = format!("UserSettings/Orbiters/SetupRequests/{}", r.id);
    put(p, &format!("{dir}.json"), &serde_json::to_string(&r).unwrap());
    put(p, &format!("{dir}.state.json"), r#"{"item":0,"job":null,"installed":[]}"#);
    assert_eq!(progress(p, &r).unwrap(), Progress::Working { step: None, asks: None }, "answered: Add");
    assert!(!withdraw(p, &r.id).unwrap(), "answered: left to finish");
    put(p, "Library/OrbitersMyAvatar/gallery-jobs.json", &jobs(&[job("attach", "1.0.26", "Placing it…", "2026-12-02T21:26:10Z", r#","questionSummary":"Which outfit gets N4N0?""#)]));
    assert_eq!(progress(p, &r).unwrap(), Progress::Working { step: Some("Placing it…".into()), asks: Some("Which outfit gets N4N0?".into()) });
    put(p, &format!("{dir}.result.json"), &format!(r#"{{"schema":1,"id":"{}","status":"declined","message":"Not added: you chose Not now in Unity.","finishedUtc":"2026-12-02T21:27:00Z"}}"#, r.id));
    assert!(matches!(progress(p, &r).unwrap(), Progress::Answered(ResultFile { status: Status::Declined, .. })));
}

/// What is not this request's is never taken for it: another avatar, another scene, the other server's gallery, an older version
/// than asked. Newer than asked is reached; N4N0's own request (no version) takes any installation since. A request removed with
/// no answer is gone.
#[test]
fn another_avatars_or_servers_installation_is_not_this_requests() {
    let temp = tempfile::tempdir().unwrap();
    let (p, r) = (temp.path(), request(Some("1.0.26")));
    put(p, &format!("UserSettings/Orbiters/SetupRequests/{}.json", r.id), &serde_json::to_string(&r).unwrap());
    let at = "2026-12-02T21:29:34Z";
    for other in [
        job("complete", "1.0.26", "", at, "").replace("The 1MB Ultirex", "Another avatar"),
        job("complete", "1.0.26", "", at, "").replace("ultifallbacktest", "other"),
        job("complete", "1.0.26", "", at, "").replace("127.0.0.1:4100", "api.orbiters.cc"),
        job("complete", "1.0.25", "", at, ""),
    ] {
        put(p, "Library/OrbitersMyAvatar/gallery-jobs.json", &jobs(std::slice::from_ref(&other)));
        assert_eq!(progress(p, &r).unwrap(), Progress::Waiting, "{other}");
    }
    put(p, "Library/OrbitersMyAvatar/gallery-jobs.json", &jobs(&[job("complete", "1.0.27", "", at, "")]));
    assert_eq!(progress(p, &r).unwrap(), Progress::Reached { version: "1.0.27".into() });
    assert_eq!(progress(p, &request(None)).unwrap(), Progress::Reached { version: "1.0.27".into() });
    std::fs::remove_file(p.join("Library/OrbitersMyAvatar/gallery-jobs.json")).unwrap();
    assert!(withdraw(p, &r.id).unwrap());
    assert_eq!(progress(p, &r).unwrap(), Progress::Gone);
}
