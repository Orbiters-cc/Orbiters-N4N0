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
