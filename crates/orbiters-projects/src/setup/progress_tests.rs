//! Recorded request and status sequences (batch 1202): the files Toolkit, My Avatar and this app leave in a project, in a folder of
//! the test's own.
use super::*;

fn request(version: Option<&str>) -> Request {
    Request {
        schema: 1,
        id: "3b1f0000-0000-4000-8000-000000000001".into(),
        created_utc: "2026-12-02T21:25:40.9446853Z".into(),
        from: "Orbiters - N4N0 0.3.13-dev.51".into(),
        server: "http://127.0.0.1:4100/".into(),
        avatar: Avatar { id: "avtr_4f3b5bc4-87f0-4872-bc7e-22c5c071fdcf".into(), name: "The Tiny Astrorex".into(), scene: "Assets/astrofallbacktest.unity".into(), ..Avatar::default() },
        items: vec![Item { kind: "gallery".into(), asset_id: 30, version: version.map(str::to_owned), name: "N4N0".into() }],
        then: vec!["save-scene".into(), "open-build-panel".into()],
    }
}

fn put(project: &Path, rel: &str, text: &str) {
    let at = project.join(rel);
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::write(at, text).unwrap();
}

/// My Avatar's record of one installation, as 0.10.3 writes it (names and ids made up).
fn job(stage: &str, version: &str, status: &str, updated: &str, extra: &str) -> String {
    let t = ticks(updated).unwrap();
    format!(
        r#"{{"id":"0123456789ab4cde8f0123456789abcd","avatar":"GlobalObjectId_V1-2-00112233445566778899aabbccddeeff-1234567890123456789-0","scenePath":"Assets/astrofallbacktest.unity","avatarName":"The Tiny Astrorex","assetId":30,"assetName":"N4N0","version":"{version}","stage":"{stage}","status":"{status}","context":"http://127.0.0.1:4100/|1","updatedAt":{t}{extra}}}"#
    )
}

/// The avatar's saved scene: its upload (component 12) and its My Avatar on one object. Beside it a copy of the same name, never
/// uploaded, and with `twice` one of the same upload, a prefab's instance.
fn scene(p: &Path, rel: &str, guid: &str, twice: bool) {
    let upload = "avtr_4f3b5bc4-87f0-4872-bc7e-22c5c071fdcf";
    let object = |id: u32| format!("--- !u!1 &{id}\nGameObject:\n  m_Name: The Tiny Astrorex\n");
    let component = |id: &str, on: u32, more: &str| format!("--- !u!114 &{id}\nMonoBehaviour:\n  m_GameObject: {{fileID: {on}}}\n{more}");
    let mut text = format!("%YAML 1.1\n{}{}{}{}{}", object(10), component("12", 10, &format!("  blueprintId: {upload}\n")), component("1234567890123456789", 10, ""), object(20), component("77", 20, ""));
    if twice {
        text += &format!("--- !u!1001 &30\nPrefabInstance:\n    - target: {{fileID: 5}}\n      propertyPath: blueprintId\n      value: {upload}\n--- !u!1 &31 stripped\nGameObject:\n  m_PrefabInstance: {{fileID: 30}}\n");
        text += &component("-32", 31, "");
    }
    put(p, rel, &text);
    put(p, &format!("{rel}.meta"), &format!("fileFormatVersion: 2\nguid: {guid}\n"));
}
const SCENE: &str = "Assets/astrofallbacktest.unity";
const GUID: &str = "00112233445566778899aabbccddeeff";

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
    scene(p, SCENE, GUID, false);
    // An older installation, before the request: not this one.
    put(p, "Library/OrbitersMyAvatar/gallery-jobs.json", &jobs(&[job("complete", "1.0.25", "Installed.", "2026-12-01T16:18:17Z", "")]));
    assert_eq!(progress(p, &r).unwrap(), Progress::Waiting);
    // His own Update, running, then done.
    put(p, "Library/OrbitersMyAvatar/gallery-jobs.json", &jobs(&[job("import", "1.0.26", "Importing…", "2026-12-02T21:29:20Z", "")]));
    assert_eq!(progress(p, &r).unwrap(), Progress::Working { step: Some("Importing…".into()), asks: None, held: true });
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
    assert_eq!(progress(p, &r).unwrap(), Progress::Working { step: None, asks: None, held: false }, "answered: Add");
    assert!(!withdraw(p, &r.id).unwrap(), "answered: left to finish");
    put(p, "Library/OrbitersMyAvatar/gallery-jobs.json", &jobs(&[job("attach", "1.0.26", "Placing it…", "2026-12-02T21:26:10Z", r#","questionSummary":"Which outfit gets N4N0?""#)]));
    assert_eq!(progress(p, &r).unwrap(), Progress::Working { step: Some("Placing it…".into()), asks: Some("Which outfit gets N4N0?".into()), held: true });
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
    scene(p, SCENE, GUID, false);
    for other in [
        // Of the same name in the same scene; in another scene; in one never saved.
        job("complete", "1.0.26", "", at, "").replace("1234567890123456789", "77"),
        job("complete", "1.0.26", "", at, "").replace(GUID, "99112233445566778899aabbccddeeff"),
        job("complete", "1.0.26", "", at, "").replace(GUID, "00000000000000000000000000000000").replace("Assets/astrofallbacktest.unity", ""),
        job("complete", "1.0.26", "", at, "").replace("127.0.0.1:4100", "api.orbiters.cc"),
        job("complete", "1.0.25", "", at, ""),
    ] {
        put(p, "Library/OrbitersMyAvatar/gallery-jobs.json", &jobs(std::slice::from_ref(&other)));
        assert_eq!(progress(p, &r).unwrap(), Progress::Waiting, "{other}");
    }
    // N4N0 from the other server's gallery is another item under its number: by its server, or by its name in an older ledger.
    let ledger = |more: &str| format!(r#"{{"entries":[{{"installId":"i","avatar":"GlobalObjectId_V1-2-{GUID}-1234567890123456789-0","assetId":30,"version":"1.0.26","installedAt":{}{more}}}]}}"#, ticks(at).unwrap());
    for other in [r#","assetName":"N4N0","server":"https://api.orbiters.cc/""#, r#","assetName":"Hat""#] {
        put(p, LEDGER, &ledger(other));
        assert_eq!(progress(p, &r).unwrap(), Progress::Waiting, "{other}");
    }
    put(p, LEDGER, &ledger(r#","assetName":"N4N0","server":"http://127.0.0.1:4100/""#));
    assert_eq!(progress(p, &r).unwrap(), Progress::Reached { version: "1.0.26".into() });
    std::fs::remove_file(p.join(LEDGER)).unwrap();
    put(p, "Library/OrbitersMyAvatar/gallery-jobs.json", &jobs(&[job("complete", "1.0.27", "", at, "")]));
    assert_eq!(progress(p, &r).unwrap(), Progress::Reached { version: "1.0.27".into() });
    assert_eq!(progress(p, &request(None)).unwrap(), Progress::Reached { version: "1.0.27".into() });
    std::fs::remove_file(p.join("Library/OrbitersMyAvatar/gallery-jobs.json")).unwrap();
    assert!(withdraw(p, &r.id).unwrap());
    assert_eq!(progress(p, &r).unwrap(), Progress::Gone);
}

/// A project where Unity accepted `r` (the same avatar once, as Toolkit 0.5.44 writes it) `ago` ago.
fn accepted(p: &Path, r: &Request, ago: Duration) {
    let dir = format!("UserSettings/Orbiters/SetupRequests/{}", r.id);
    put(p, &format!("{dir}.json"), &serde_json::to_string(r).unwrap());
    put(p, &format!("{dir}.state.json"), r#"{"avatars":[{"Scene":"Assets/astrofallbacktest.unity","Name":"The Tiny Astrorex","Key":"object 12"}],"at":0,"last":-1,"failed":{},"item":0,"job":"request-1","installed":[]}"#);
    let state = std::fs::File::options().write(true).open(p.join(format!("{dir}.state.json"))).unwrap();
    state.set_modified(std::time::SystemTime::now() - ago).unwrap();
}
const JOBS: &str = "Library/OrbitersMyAvatar/gallery-jobs.json";
const LEDGER: &str = "Library/OrbitersMyAvatar/gallery-ledger.json";
const QUESTION: &str = r#","waiting":"conflicts","questionSummary":"Adding N4N0 replaces 1 texture your project already has, for every avatar and scene using them.""#;
fn asking(p: &Progress) -> bool {
    matches!(p, Progress::Working { asks: Some(q), held: true, .. } if q.starts_with("Adding N4N0 replaces 1 texture"))
}

/// The report of 2026-12: the question answered, N4N0 added in Unity as well, and the dialog still asking for the answer. My
/// Avatar up to 0.11.21 lost the first installation once the scene was saved, so Add began a second one with the same question.
/// Whichever of the two puts N4N0 on the avatar, it is done, though the other waits for good and Unity never answers the request.
#[test]
fn n4n0_added_by_the_person_ends_it_though_another_installation_still_asks() {
    let temp = tempfile::tempdir().unwrap();
    let (p, r) = (temp.path(), request(None));
    accepted(p, &r, Duration::ZERO);
    scene(p, SCENE, GUID, false);
    let lost = job("preview", "1.0.41", "Waiting for The Tiny Astrorex (open astrofallbacktest)", "2026-12-02T21:27:00Z", "");
    put(p, JOBS, &jobs(std::slice::from_ref(&lost)));
    assert!(matches!(progress(p, &r).unwrap(), Progress::Working { held: true, .. }), "a way out, not a spinner for good");
    let asks = job("preview", "1.0.41", "", "2026-12-02T21:28:00Z", QUESTION);
    put(p, JOBS, &jobs(&[lost, asks.clone()]));
    assert!(asking(&progress(p, &r).unwrap()));
    // Done, and an installation begun after it asks again: the newer record used to hide the one that is done.
    put(p, JOBS, &jobs(&[job("complete", "1.0.41", "", "2026-12-02T21:27:30Z", ""), asks.clone()]));
    assert_eq!(progress(p, &r).unwrap(), Progress::Reached { version: "1.0.41".into() });
    // Add takes the ended installation of the same avatar out of the record: the ledger still has it.
    put(p, JOBS, &jobs(&[asks]));
    let ledger = |installed: &str, removed: i64, avatar: &str| {
        format!(r#"{{"entries":[{{"avatar":"{avatar}","avatarName":"The Tiny Astrorex","assetName":"N4N0","assetId":30,"version":"1.0.41","installedAt":{},"removedAt":{removed}}}]}}"#, ticks(installed).unwrap())
    };
    let (here, elsewhere) = ("GlobalObjectId_V1-2-00112233445566778899aabbccddeeff-1234567890123456789-0", "GlobalObjectId_V1-2-99112233445566778899aabbccddeeff-1234567890123456789-0");
    for (installed, removed, avatar) in [("2026-12-01T10:00:00Z", 0, here), ("2026-12-02T21:27:30Z", 5, here), ("2026-12-02T21:27:30Z", 0, elsewhere)] {
        put(p, LEDGER, &ledger(installed, removed, avatar));
        assert!(asking(&progress(p, &r).unwrap()), "before the request, taken off, or on its namesake in another scene");
    }
    put(p, LEDGER, &ledger("2026-12-02T21:27:30Z", 0, here));
    assert_eq!(progress(p, &r).unwrap(), Progress::Reached { version: "1.0.41".into() });
}

/// Kept for two avatars of one name, a plain one and a prefab's, in one scene: done once both have it for certain. One that has it
/// twice over in the records, or a copy the person did not keep, stands for no other.
#[test]
fn every_avatar_kept_in_unity_counts() {
    let temp = tempfile::tempdir().unwrap();
    let (p, r) = (temp.path(), request(None));
    accepted(p, &r, Duration::ZERO);
    scene(p, SCENE, GUID, true);
    let state = p.join(format!("UserSettings/Orbiters/SetupRequests/{}.state.json", r.id));
    let place = |key: &str| format!(r#"{{"Scene":"{SCENE}","Name":"The Tiny Astrorex","Key":"{key}"}}"#);
    let (plain, prefab) = (place("object 12"), place("prefab 30"));
    let kept = |list: &[&String], more: &str| {
        let list: Vec<&str> = list.iter().map(|s| s.as_str()).collect();
        std::fs::write(&state, format!(r#"{{"avatars":[{}],{more}}}"#, list.join(","))).unwrap();
    };
    let (at, asks_at) = ("2026-12-02T21:27:00Z", "2026-12-02T21:28:00Z");
    let first = job("complete", "1.0.41", "", at, "");
    // (Its My Avatar has the id -32 in the scene, which Unity's own ids write unsigned.)
    let on_second = |stage: &str, extra: &str| job(stage, "1.0.41", "", asks_at, extra).replace("1234567890123456789-0", "18446744073709551584-0");
    let reached = || matches!(progress(p, &r).unwrap(), Progress::Reached { .. });

    kept(&[&plain, &prefab], r#""at":0,"job":"request-1""#);
    put(p, JOBS, &jobs(&[first.clone(), on_second("preview", QUESTION)]));
    let twice = format!(r#"{{"entries":[{{"installId":"i","avatar":"GlobalObjectId_V1-2-00000000000000000000000000000000-5-0","assetName":"N4N0","assetId":30,"version":"1.0.41","installedAt":{}}}]}}"#, ticks(at).unwrap());
    put(p, LEDGER, &twice);
    assert!(!reached(), "one avatar under two ids is one");
    put(p, JOBS, &jobs(&[first.clone(), on_second("complete", "")]));
    assert!(reached(), "both have it");
    // The one not kept has it: the other does not.
    kept(&[&prefab], r#""at":0"#);
    put(p, JOBS, &jobs(std::slice::from_ref(&first)));
    assert!(!reached());
    kept(&[&plain], r#""at":0"#);
    assert!(reached());

    // Toolkit is at the second: what is asked says whose it is, and the installation it waits for is that one's, renamed or not.
    kept(&[&plain, &prefab], r#""at":1,"job":"request-2""#);
    let second = |stage: &str, extra: &str| on_second(stage, &format!(r#","request":"request-2"{extra}"#)).replace(r#""avatarName":"The Tiny Astrorex""#, r#""avatarName":"Renamed""#);
    put(p, JOBS, &jobs(&[second("preview", QUESTION)]));
    let Progress::Working { asks: Some(asks), held: true, .. } = progress(p, &r).unwrap() else { panic!("the second avatar's question") };
    assert!(asks.starts_with("Renamed (2/2): "), "the same words as on the first one, so it says whose: {asks}");
    put(p, JOBS, &jobs(&[second("complete", "")]));
    assert!(reached());
    kept(&[&plain, &prefab], r#""at":1,"job":"request-2","failed":{"0":"No version for it."}"#);
    assert!(!reached(), "the first one failed");
}

/// Toolkit's answer held, half written or moved aside for a moment: how many avatars were kept is not known, so nothing is done
/// yet, and the request is not taken back from under Unity.
#[test]
fn an_answer_that_cannot_be_read_now_is_no_answer_for_one_avatar() {
    let temp = tempfile::tempdir().unwrap();
    let (p, r) = (temp.path(), request(None));
    accepted(p, &r, Duration::ZERO);
    scene(p, SCENE, GUID, false);
    put(p, JOBS, &jobs(&[job("complete", "1.0.41", "", "2026-12-02T21:27:00Z", "")]));
    let state = p.join(format!("UserSettings/Orbiters/SetupRequests/{}.state.json", r.id));
    let whole = std::fs::read(&state).unwrap();
    std::fs::write(&state, &whole[..whole.len() / 2]).unwrap();
    assert!(matches!(progress(p, &r).unwrap(), Progress::Working { .. }));
    std::fs::rename(&state, state.with_extension("json.previous")).unwrap();
    assert!(matches!(progress(p, &r).unwrap(), Progress::Working { .. }));
    assert!(!withdraw(p, &r.id).unwrap());
    std::fs::write(&state, &whole).unwrap();
    assert_eq!(progress(p, &r).unwrap(), Progress::Reached { version: "1.0.41".into() });
}

/// The ways out: asked anew, or said to be done, a request Unity gets nowhere with is ended, as is one left from before (Toolkit
/// comes to no other while it is there). One that still moves is left to Unity.
#[test]
fn a_request_unity_gets_nowhere_with_is_ended() {
    let temp = tempfile::tempdir().unwrap();
    let (p, r) = (temp.path(), request(None));
    let left = |id: &str| [".json", ".state.json"].iter().any(|end| p.join(format!("UserSettings/Orbiters/SetupRequests/{id}{end}")).exists());
    let now = time::OffsetDateTime::now_utc().format(&time::format_description::well_known::Rfc3339).unwrap();
    let mut new = r.clone();
    new.id = "3b1f0000-0000-4000-8000-000000000002".into();
    new.avatar.id = "avtr_4f3b5bc4-87f0-4872-bc7e-22c5c071fdce".into();

    accepted(p, &r, QUIET);
    put(p, JOBS, &jobs(&[job("download", "1.0.41", "Downloading…", &now, "")]));
    withdraw_earlier(p, &new).unwrap();
    assert!(left(&r.id), "it is downloading");
    put(p, JOBS, &jobs(&[job("preview", "1.0.41", "", &now, QUESTION)]));
    withdraw_earlier(p, &new).unwrap();
    assert!(left(&r.id), "it asked a moment ago");
    assert!(matches!(progress(p, &r).unwrap(), Progress::Working { asks: Some(_), held: false, .. }));
    let earlier = (time::OffsetDateTime::now_utc() - QUIET).format(&time::format_description::well_known::Rfc3339).unwrap();
    put(p, JOBS, &jobs(&[job("preview", "1.0.41", "", &earlier, QUESTION)]));
    withdraw_earlier(p, &new).unwrap();
    assert!(!left(&r.id), "it kept the other avatar's request from being asked");

    std::fs::remove_file(p.join(JOBS)).unwrap();
    accepted(p, &r, Duration::ZERO);
    assert_eq!(progress(p, &r).unwrap(), Progress::Working { step: None, asks: None, held: false });
    accepted(p, &r, QUIET);
    assert_eq!(progress(p, &r).unwrap(), Progress::Working { step: None, asks: None, held: true });
    assert_eq!(said_done(p, &r).unwrap(), Progress::Reached { version: String::new() }, "the person's word");
    assert!(!left(&r.id));
}

/// N4N0 put on without My Avatar shows once the avatar is built.
#[test]
fn an_avatar_built_with_it_since_has_it() {
    let (temp, built) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (p, r) = (temp.path(), request(None));
    accepted(p, &r, Duration::ZERO);
    scene(p, SCENE, GUID, false);
    let manifest_in = |at: &str, scene: &str| serde_json::json!({"format": "orbiters.avatar", "avatar_id": r.avatar.id, "project": p, "scene": scene, "written_utc": at, "n4n0": {"version": "1.0.41"}}).to_string();
    let manifest = |at: &str| manifest_in(at, SCENE);
    let file = format!("{}.json", crate::avatars::filename(&r.avatar.id));
    put(built.path(), &file, &manifest("2026-12-01T10:00:00Z"));
    assert!(matches!(progress_with(built.path(), p, &r).unwrap(), Progress::Working { .. }));
    put(built.path(), &file, &manifest_in("2026-12-02T22:00:00Z", "Assets/other.unity"));
    assert!(matches!(progress_with(built.path(), p, &r).unwrap(), Progress::Working { .. }), "its copy in another scene");
    put(built.path(), &file, &manifest("2026-12-02T22:00:00Z"));
    assert_eq!(progress_with(built.path(), p, &r).unwrap(), Progress::Reached { version: "1.0.41".into() });
}
