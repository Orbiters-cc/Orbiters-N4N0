//! A person's window against a made-up VRChat (batch 1239): their groups, what they wear, someone who is no friend, and
//! leaving groups. No group is ever left for real: every request is answered here.
use super::*;
use orbiters_core::launcher::{LeaveStep, PersonGroups};
use orbiters_core::vrchat_api::{Routed, Sent};

const ME: &str = "usr_00000000-0000-4000-8000-0000000000ee";

fn group_id(n: u32) -> String {
    format!("grp_00000000-0000-4000-8000-{n:012}")
}

/// What the made-up VRChat has and was told.
#[derive(Default)]
struct World {
    /// The groups of the account: number, owner, and whether it is still in.
    groups: Vec<(u32, &'static str, bool)>,
    /// Numbers whose leaving is refused with these words, and how many "too many requests" come first.
    refuses: HashMap<u32, &'static str>,
    busy: u32,
    left: Vec<u32>,
    /// The account's notes, and how the next one written is answered (200 when nothing is said).
    notes: Vec<(String, String)>,
    note_answer: Option<u16>,
    /// Another owner than its list says, by the group's own answer.
    handed_over: HashMap<u32, &'static str>,
}

fn route(world: Arc<Mutex<World>>) -> Arc<dyn Fn(&Sent) -> Routed + Send + Sync> {
    Arc::new(move |sent: &Sent| {
        let mut w = world.lock().unwrap();
        let path = sent.url.split("/api/1").nth(1).unwrap_or_default().to_string();
        let ok = |v: serde_json::Value| Routed::Answer(200, v);
        if path == format!("/users/{ME}/groups") || path == format!("/users/{A}/groups") {
            let list: Vec<_> = w.groups.iter().filter(|g| g.2).map(|(n, owner, _)| json!({"id": format!("gmem_{n}"), "groupId": group_id(*n), "name": format!("Group {n}"), "ownerId": owner, "memberCount": 10 + n, "isRepresenting": *n == 3, "mutualGroup": *n == 2})).collect();
            return ok(json!(list));
        }
        if let Some(n) = path.strip_prefix("/groups/").and_then(|p| p.get(..40)).and_then(|id| id[28..].parse::<u32>().ok()) {
            let Some(at) = w.groups.iter().position(|g| g.0 == n) else { return Routed::Answer(404, json!({})) };
            if sent.method == "POST" && path.ends_with("/leave") {
                if w.busy > 0 {
                    w.busy -= 1;
                    return Routed::Answer(429, json!({}));
                }
                if let Some(words) = w.refuses.get(&n) {
                    return Routed::Answer(403, json!({"error": {"message": words, "status_code": 403}}));
                }
                w.groups[at].2 = false;
                w.left.push(n);
                return ok(json!({}));
            }
            let owner = w.handed_over.get(&n).copied().unwrap_or(w.groups[at].1);
            let status = if w.groups[at].2 { "member" } else { "inactive" };
            return ok(json!({"id": group_id(n), "name": format!("Group {n}"), "ownerId": owner, "myMember": {"membershipStatus": status}}));
        }
        if let Some(id) = path.strip_prefix("/inventory/template/") {
            return ok(json!({"id": id, "metadata": {"assets": [{"type": "base", "url": format!("https://api.vrchat.cloud/{id}/still")}, {"type": "mainAnimation", "url": format!("https://api.vrchat.cloud/{id}/moving"), "totalDurationMs": 900}]}}));
        }
        if path.starts_with("/userNotes") {
            if sent.method == "POST" {
                if let Some(status) = w.note_answer.take() {
                    return Routed::Answer(status, json!({"error": {"message": "Not now", "status_code": status}}));
                }
                let body: serde_json::Value = serde_json::from_str(sent.body.as_deref().unwrap_or_default()).unwrap();
                let (user, note) = (body["targetUserId"].as_str().unwrap().to_string(), body["note"].as_str().unwrap().to_string());
                w.notes.retain(|n| n.0 != user);
                w.notes.push((user, note));
                return ok(json!({}));
            }
            let first = path.ends_with("offset=0");
            return ok(json!(w.notes.iter().filter(|_| first).map(|(id, note)| json!({"targetUserId": id, "note": note})).collect::<Vec<_>>()));
        }
        if path.starts_with("/profile/") {
            return ok(json!({"id": A, "bio": "hello", "iconFrame": "invt_frame", "profileEffect": "invt_effect"}));
        }
        if path.ends_with("/mutuals") {
            return ok(json!({"friends": 1, "groups": 2}));
        }
        if path.starts_with("/users/") {
            return ok(json!({"id": A, "displayName": "River of now", "tags": ["system_trust_trusted"], "last_platform": "android", "state": "offline", "status": "active"}));
        }
        ok(json!({}))
    })
}

/// The made-up account signed in, its list on show, its own window open and its groups read.
fn own_window(world: World) -> (Shared, Arc<Mutex<World>>, Arc<Mutex<Vec<Sent>>>) {
    let c = controller(Arc::new(Pretend::default()));
    c.test_account();
    let world = Arc::new(Mutex::new(world));
    let sent = c.test_vrchat_for_member(Some(ME), route(world.clone()));
    c.update(|s| {
        s.launcher.source = Source::SignedIn { user_id: ME.into(), name: String::new() };
        s.launcher.me = Some(orbiters_core::launcher::Friend { id: ME.into(), name: "Pebble".into(), ..Default::default() }); // i18n: not shown (a test)
    });
    c.launcher_do(by_me(Action::OpenProfile { id: ME.into() }));
    c.launcher_do(by_me(Action::ProfileMore { id: ME.into() }));
    (c, world, sent)
}

fn by_me(action: Action) -> Action {
    Action::As { account: ME.into(), action: Box::new(action) }
}

fn leave(c: &Shared, n: u32) -> Option<Notice> {
    c.launcher_do(by_me(Action::LeaveGroup { group: group_id(n) }))
}

fn step(c: &Shared, n: u32) -> Option<LeaveStep> {
    c.view().launcher.leaving.iter().find(|l| l.group == group_id(n)).map(|l| l.step.clone())
}

fn shown(c: &Shared) -> Vec<String> {
    match c.view().launcher.profile.as_ref().map(|p| p.groups.clone()) {
        Some(PersonGroups::Shown(g)) => g.into_iter().map(|g| g.name).collect(),
        other => panic!("{other:?}"),
    }
}

fn posts(sent: &Mutex<Vec<Sent>>) -> usize {
    sent.lock().unwrap().iter().filter(|s| s.method != "GET").count()
}

#[test]
fn someone_who_is_no_friend_opens_with_their_groups_and_what_they_wear() {
    let (c, _, sent) = own_window(World { groups: vec![(1, B, true), (2, B, true), (3, B, true)], ..Default::default() });
    // Of nobody's list: from a copy, from another account's page, or by an address that is none, nothing opens.
    c.launcher_do(Action::OpenPerson { id: A.into(), name: "River".into() });
    c.launcher_do(by_me(Action::OpenPerson { id: "usr_x".into(), name: "River".into() }));
    assert_eq!(c.view().launcher.profile.as_ref().unwrap().friend.id, ME);
    c.launcher_do(by_me(Action::OpenPerson { id: A.into(), name: "River".into() }));
    let p = c.view().launcher.profile.clone().unwrap();
    assert!(p.stranger && !p.loading);
    assert_eq!((p.friend.name.as_str(), p.bio.as_str(), p.friend.look.rank), ("River of now", "hello", orbiters_core::launcher::Rank::KnownUser)); // i18n: not shown (a test)
    assert_eq!(p.groups, PersonGroups::Unread, "read once the window asks for it");
    c.launcher_do(by_me(Action::ProfileMore { id: A.into() }));
    let p = c.view().launcher.profile.clone().unwrap();
    assert_eq!(p.worn.icon_frame.as_ref().unwrap().moving, "https://api.vrchat.cloud/invt_frame/moving");
    assert!(p.worn.nameplate.is_none() && p.worn.effect.is_some());
    // The one they represent first, then those shared, then by name.
    assert_eq!(shown(&c), ["Group 3", "Group 2", "Group 1"]);
    // Opened again: nothing is read twice.
    let asked = sent.lock().unwrap().len();
    c.launcher_do(Action::CloseProfile);
    c.launcher_do(by_me(Action::OpenPerson { id: A.into(), name: "River".into() }));
    c.launcher_do(by_me(Action::ProfileMore { id: A.into() }));
    assert_eq!((sent.lock().unwrap().len(), shown(&c).len()), (asked, 3));
    // Closed (or another's open): what is asked for it changes nothing.
    c.launcher_do(by_me(Action::ProfileMore { id: ME.into() }));
    assert_eq!(c.view().launcher.profile.as_ref().unwrap().friend.id, A);
}

/// The owner's: notes were on nobody in the list, so no search found them. VRChat's friends pages carry none: they are read apart,
/// all of them in one request here, stay on every list read after, and one written shows at once and is taken back when refused.
#[test]
fn notes_are_read_for_the_list_and_written_from_it() {
    let (c, world, sent) = own_window(World { notes: vec![(A.into(), "met at the harbour".into())], ..Default::default() });
    let list = || LauncherState { source: Source::SignedIn { user_id: ME.into(), name: String::new() }, friends: [A, B].map(|id| orbiters_core::launcher::Friend { id: id.into(), ..Default::default() }).to_vec(), ..Default::default() };
    c.launcher_commit_read(&by(&c), list());
    let note = |id: &str| c.view().launcher.friend(id).unwrap().note.clone();
    let asked = || sent.lock().unwrap().iter().filter(|s| s.url.contains("/userNotes")).count();
    assert_eq!((note(A), asked()), (String::new(), 0));
    let session = c.vrchat_session().unwrap();
    assert!(c.launcher_read_notes(&session.client, &session.by));
    assert_eq!((note(A).as_str(), note(B).as_str(), asked()), ("met at the harbour", "", 1));
    assert!(!c.launcher_read_notes(&session.client, &session.by), "not again so soon");
    // The next read of the list, which says nothing of notes, keeps them.
    c.launcher_commit_read(&by(&c), list());
    assert_eq!((note(A).as_str(), asked()), ("met at the harbour", 1));

    let write = |id: &str, text: &str| c.launcher_do(by_me(Action::SetNote { to: id.into(), note: text.into() }));
    assert!(matches!(write(B, "  knows shaders "), Some(Notice::Sent { .. })));
    assert_eq!((note(B).as_str(), world.lock().unwrap().notes.last().unwrap().1.as_str()), ("knows shaders", "knows shaders"));
    // Refused: the one before is back, and why is said.
    world.lock().unwrap().note_answer = Some(403);
    assert!(matches!(write(B, "another"), Some(Notice::Failed { .. })));
    assert_eq!((note(B).as_str(), world.lock().unwrap().notes.last().unwrap().1.as_str()), ("knows shaders", "knows shaders"));
    // Emptied, it is gone; too long, or from another account's page, nothing is sent.
    write(B, "");
    assert_eq!(note(B), "");
    let before = posts(&sent);
    assert!(matches!(write(B, &"x".repeat(257)), Some(Notice::Failed { .. })));
    c.launcher_do(Action::SetNote { to: B.into(), note: "from nobody's page".into() });
    assert_eq!((posts(&sent), note(B).as_str()), (before, ""));
}

#[test]
fn a_full_read_of_the_list_leaves_a_stranger_s_window_and_the_queue_alone() {
    let (c, _, _) = own_window(World { groups: vec![(1, B, true)], ..Default::default() });
    leave(&c, 1);
    c.launcher_do(by_me(Action::OpenPerson { id: A.into(), name: "River".into() }));
    let list = LauncherState { source: Source::SignedIn { user_id: ME.into(), name: String::new() }, ..Default::default() };
    c.launcher_commit_read(&by(&c), list);
    assert_eq!(c.view().launcher.profile.as_ref().map(|p| p.friend.id.clone()), Some(A.to_string()));
    assert_eq!(step(&c, 1), Some(LeaveStep::Left));
}

#[test]
fn groups_are_left_one_after_the_other_and_a_refusal_stops_only_its_own() {
    let (c, world, sent) = own_window(World { groups: (1..=5).map(|n| (n, B, true)).collect(), refuses: [(2, "You can not leave now.")].into(), ..Default::default() });
    for n in 1..=4 {
        assert!(leave(&c, n).is_none());
    }
    assert_eq!(world.lock().unwrap().left, [1, 3, 4]);
    assert_eq!((step(&c, 1), step(&c, 4)), (Some(LeaveStep::Left), Some(LeaveStep::Left)));
    let Some(LeaveStep::Refused(why)) = step(&c, 2) else { panic!("{:?}", step(&c, 2)) };
    assert!(why.contains("You can not leave now."), "{why}");
    assert_eq!(shown(&c).len(), 5, "the cards stay where they are: the page takes them away");
    // Each was read again right before it was sent, and sent once.
    let calls: Vec<String> = sent.lock().unwrap().iter().filter(|s| s.url.contains("/groups/grp_")).map(|s| s.method.clone()).collect();
    assert_eq!(calls, ["GET", "POST"].repeat(4));
    // Left already: pressed again, nothing goes.
    assert!(leave(&c, 1).is_some());
    assert_eq!(posts(&sent), 4);
    // Opened again, its groups are those it is still in, and what was refused is no longer said.
    c.launcher_do(by_me(Action::OpenProfile { id: ME.into() }));
    c.launcher_do(by_me(Action::ProfileMore { id: ME.into() }));
    assert_eq!(shown(&c), ["Group 2", "Group 5"]);
    assert!(c.view().launcher.leaving.is_empty());
}

#[test]
fn an_owned_group_is_never_left() {
    let (c, world, sent) = own_window(World { groups: vec![(1, ME, true), (2, "", true), (3, B, true)], handed_over: [(3, ME)].into(), ..Default::default() });
    // Its own, one whose owner is not said, and one that is not on its list: nothing is asked of VRChat.
    let asked = sent.lock().unwrap().len();
    for n in [1, 2, 9] {
        assert!(matches!(leave(&c, n), Some(Notice::Error(_))), "{n}");
        assert_eq!(step(&c, n), None);
    }
    assert_eq!(sent.lock().unwrap().len(), asked);
    // It became the owner since the list was read: seen by the look right before.
    leave(&c, 3);
    assert!(matches!(step(&c, 3), Some(LeaveStep::Refused(_))));
    assert_eq!((posts(&sent), world.lock().unwrap().left.len()), (0, 0));
}

#[test]
fn vrchat_asking_to_wait_is_waited_for() {
    let (c, world, sent) = own_window(World { groups: vec![(1, B, true), (2, B, true)], busy: 1, ..Default::default() });
    leave(&c, 1);
    leave(&c, 2);
    assert_eq!(world.lock().unwrap().left, [1, 2], "{:?} {:?}", step(&c, 1), step(&c, 2));
    assert_eq!(posts(&sent), 3);
}

/// Pressed while the ones before are on their way, from as many threads as presses: each goes once, one at a time.
#[test]
fn presses_faster_than_vrchat_queue_up() {
    let (c, world, sent) = own_window(World { groups: (1..=20).map(|n| (n, B, true)).collect(), ..Default::default() });
    std::thread::scope(|s| {
        for n in (1..=20).chain(1..=20) {
            let c = &c;
            s.spawn(move || leave(c, n));
        }
    });
    // (The press that found a worker is done before its group is: the last worker ends with the queue empty.)
    let until = Instant::now() + Duration::from_secs(20);
    while (1..=20).any(|n| step(&c, n) != Some(LeaveStep::Left)) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(10));
    }
    let mut left = world.lock().unwrap().left.clone();
    left.sort_unstable();
    assert_eq!(left, (1..=20).collect::<Vec<_>>());
    assert_eq!(posts(&sent), 20);
}

/// Batch 1239: through another computer a group is left, unless that one's N4N0 only reads: the press here says so.
#[test]
fn a_group_is_left_through_a_computer_that_acts_alone() {
    use crate::controller::vrchat_login::{Acts, Through};
    let (c, _, sent) = own_window(World { groups: vec![(1, B, true)], ..Default::default() });
    let asked = sent.lock().unwrap().len();
    c.update(|s| s.vrchat_login.through = Some(Through { acts: Acts::Reads, ..Default::default() }));
    assert!(matches!(leave(&c, 1), Some(Notice::Error(why)) if why == crate::controller::groups::older_there()));
    assert_eq!(sent.lock().unwrap().len(), asked);
    assert!(step(&c, 1).is_none());
    c.update(|s| s.vrchat_login.through.as_mut().unwrap().acts = Acts::Does);
    leave(&c, 1);
    assert_eq!((posts(&sent), step(&c, 1)), (1, Some(LeaveStep::Left)));
}

#[test]
fn another_account_s_press_leaves_nothing() {
    let (c, _, sent) = own_window(World { groups: vec![(1, B, true)], ..Default::default() });
    let asked = sent.lock().unwrap().len();
    assert!(c.launcher_do(Action::LeaveGroup { group: group_id(1) }).is_some());
    assert!(c.launcher_do(Action::As { account: A.into(), action: Box::new(Action::LeaveGroup { group: group_id(1) }) }).is_some());
    assert_eq!(sent.lock().unwrap().len(), asked);
}
