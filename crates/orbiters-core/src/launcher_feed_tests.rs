//! Recorded-shape replies (made-up people, field names from the spec) for every answer and pipeline message handled.
use super::*;
use serde_json::json;

const A: &str = "usr_00000000-0000-4000-8000-000000000001";
const B: &str = "usr_00000000-0000-4000-8000-000000000002";
const W: &str = "wrld_00000000-0000-4000-8000-0000000000aa";

fn online_friend() -> Value {
    json!({
        "id": A, "displayName": "Nova Sample", "status": "join me", "statusDescription": "come hang",
        "location": format!("{W}:12345~hidden({B})~region(eu)"), "platform": "standalonewindows", "last_platform": "standalonewindows",
        "tags": ["system_trust_veteran", "system_supporter", "language_eng", "language_jpn"],
        "userIcon": "https://api.vrchat.cloud/api/1/file/file_icon/1", "currentAvatarThumbnailImageUrl": "https://api.vrchat.cloud/thumb",
        "bannerUrl": "", "bannerColor": "#2040A0", "iconFrame": "invt_frame", "nameplateEffect": "invt_plate",
        "last_login": "2026-11-17T20:00:00.000Z", "last_activity": "2026-11-18T08:00:00.000Z", "isFriend": true, "friendKey": "x"
    })
}

#[test]
fn a_friend_in_a_world_reads_whole() {
    let f = friend(&online_friend(), true).unwrap();
    assert_eq!(f.name, "Nova Sample");
    assert_eq!((f.status, f.presence, f.platform), (Status::JoinMe, Presence::InGame, Platform::Pc));
    let Whereabouts::World(p) = &f.whereabouts else { panic!("{:?}", f.whereabouts) };
    assert_eq!((p.world_id.as_str(), p.access, p.region.as_str()), (W, InstanceAccess::FriendsPlus, "eu"));
    assert_eq!(f.look.rank, Rank::TrustedUser);
    assert!(f.look.supporter);
    assert_eq!(f.look.icon, "https://api.vrchat.cloud/api/1/file/file_icon/1");
    assert_eq!(f.look.banner_colour, Some([0x20, 0x40, 0xA0]));
    assert_eq!(f.last_seen, seconds("2026-11-18T08:00:00Z"));
    assert_eq!(decorations(&online_friend()), Decorations { icon_frame: Some("invt_frame".into()), nameplate: Some("invt_plate".into()), effect: None });
}

#[test]
fn website_private_and_offline_friends_land_in_their_sections() {
    let website = json!({"id": B, "displayName": "Lumen", "status": "active", "location": "offline", "platform": "web", "tags": []});
    let f = friend(&website, true).unwrap();
    assert_eq!((f.presence, f.whereabouts.clone(), f.platform), (Presence::Website, Whereabouts::Website, Platform::Web));
    let private = json!({"id": B, "displayName": "Lumen", "status": "ask me", "location": "private", "platform": "android"});
    assert_eq!(friend(&private, true).unwrap().whereabouts, Whereabouts::Private);
    let offline = json!({"id": B, "displayName": "Lumen", "status": "active", "location": "offline", "platform": "", "last_platform": "android"});
    let f = friend(&offline, false).unwrap();
    assert_eq!((f.presence, f.status, f.platform), (Presence::Offline, Status::Offline, Platform::Android));
    assert!(friend(&json!({"id": "nope"}), true).is_none());
}

#[test]
fn instance_kinds_follow_their_tokens() {
    for (instance, kind) in [
        ("1", InstanceAccess::Public),
        ("1~region(jp)", InstanceAccess::Public),
        ("1~hidden(usr_x)~region(eu)", InstanceAccess::FriendsPlus),
        ("1~friends(usr_x)", InstanceAccess::Friends),
        ("1~private(usr_x)~canRequestInvite~region(use)", InstanceAccess::InvitePlus),
        ("1~private(usr_x)~region(use)~nonce(z)", InstanceAccess::Invite),
        ("1~group(grp_x)~groupAccessType(public)", InstanceAccess::GroupPublic),
        ("1~group(grp_x)~groupAccessType(plus)", InstanceAccess::GroupPlus),
        ("1~group(grp_x)~groupAccessType(members)", InstanceAccess::Group),
    ] {
        assert_eq!(access(instance).0, kind, "{instance}");
    }
    assert_eq!(access("1~region(jp)").1, "jp");
    assert_eq!(access("1").1, "us", "VRChat's default region");
    assert_eq!(whereabouts("traveling"), Whereabouts::Traveling);
    assert_eq!(whereabouts("wrld_bad:1"), Whereabouts::Unknown);
}

#[test]
fn favourite_groups_keep_their_names_and_members() {
    let groups = favourite_groups(&json!([
        {"id": "fvgrp_2", "name": "group_1", "displayName": "close friends", "type": "friend"},
        {"id": "fvgrp_1", "name": "group_0", "displayName": "", "type": "friend"},
        {"id": "fvgrp_3", "name": "worlds1", "displayName": "Worlds", "type": "world"}
    ]));
    assert_eq!(groups, [("group_0".to_string(), "group_0".to_string()), ("group_1".to_string(), "close friends".to_string())]);
    let who = favourites(&json!([
        {"id": "fvrt_1", "type": "friend", "favoriteId": A, "tags": ["group_1"]},
        {"id": "fvrt_2", "type": "world", "favoriteId": W, "tags": ["worlds1"]}
    ]));
    assert_eq!(who.get(A).unwrap(), &["group_1".to_string()]);
    assert_eq!(who.len(), 1);
    let mut state = LauncherState::default();
    let mut a = friend(&online_friend(), true).unwrap();
    a.favourite_groups = who[A].clone();
    let b = friend(&json!({"id": B, "displayName": "aaa", "location": "offline"}), false).unwrap();
    state.friends = vec![a, b];
    regroup(&mut state, &groups);
    let names: Vec<_> = state.groups.iter().map(|g| (g.id.as_str(), g.members.len())).collect();
    assert_eq!(names, [("group_0", 0), ("group_1", 1), ("in-game", 1), ("website", 0), ("offline", 1)]);
    // In a favourite group, who is in game comes first whatever the name.
    for f in &mut state.friends {
        f.favourite_groups = vec!["group_1".into()];
    }
    regroup(&mut state, &groups);
    assert_eq!(state.groups[1].members, [A, B], "Nova (in game) before aaa (offline)");
}

/// A service account (batch 1205: Orbiters' here) is in no favourite and no presence group, only in the last one, whatever
/// VRChat says of it; it is not counted online. An admin taking it off the list makes it a friend like any other again.
#[test]
fn a_service_account_is_only_in_the_last_group_and_never_online() {
    crate::service_accounts::reset();
    let orbiters = crate::service_accounts::BUILT_IN[0].0;
    let groups = vec![("group_0".to_string(), "best".to_string())];
    let mut a = friend(&online_friend(), true).unwrap();
    a.favourite_groups = vec!["group_0".into()];
    let mut bot = friend(&json!({"id": orbiters, "displayName": "Orbiters", "location": format!("{W}:1~region(eu)"), "status": "join me"}), true).unwrap();
    bot.favourite_groups = vec!["group_0".into()];
    let mut state = LauncherState { friends: vec![a, bot], ..Default::default() };
    regroup(&mut state, &groups);
    let names: Vec<_> = state.groups.iter().map(|g| (g.id.as_str(), g.members.clone())).collect();
    assert_eq!(names, [("group_0", vec![A.to_string()]), ("in-game", vec![A.to_string()]), ("website", vec![]), ("offline", vec![]), ("service", vec![orbiters.to_string()])]);
    assert_eq!(state.groups.last().unwrap().kind, GroupKind::Service);
    assert_eq!(state.online_counts(), (1, 0), "the bot in a world is not counted");
    let sections = state.sections();
    assert_eq!((sections.in_game.len(), sections.service.iter().map(|f| f.id.as_str()).collect::<Vec<_>>()), (1, vec![orbiters]));
    // Not grouped yet (a list just read): still not counted.
    let ungrouped = LauncherState { friends: state.friends.clone(), ..Default::default() };
    assert_eq!(ungrouped.online_counts(), (1, 0));
    // Taken off the list by an admin: a friend again, in the game.
    crate::service_accounts::set(Default::default());
    regroup(&mut state, &groups);
    assert!(state.groups.iter().all(|g| g.kind != GroupKind::Service), "no empty last group");
    assert_eq!(state.online_counts(), (2, 0));
    crate::service_accounts::reset();
}

#[test]
fn invites_requests_and_boops_from_notifications() {
    let v1 = json!({
        "id": "not_1", "type": "invite", "senderUserId": A, "senderUsername": "Nova Sample", "created_at": "2026-11-18T09:00:00.000Z",
        "details": format!("{{\"worldId\":\"{W}:777~friends({A})~region(jp)\",\"worldName\":\"Quiet Café\",\"inviteMessage\":\"come!\"}}"),
        "message": "", "seen": false, "receiverUserId": B
    });
    let i = invite(&v1).unwrap();
    assert_eq!((i.kind, i.message.as_str()), (InviteKind::Invite, "come!"));
    let p = i.place.unwrap();
    assert_eq!((p.world_name.as_str(), p.instance_id.as_str(), p.access), ("Quiet Café", "777~friends(usr_00000000-0000-4000-8000-000000000001)~region(jp)", InstanceAccess::Friends));
    let request = json!({"id": "not_2", "type": "requestInvite", "senderUserId": A, "senderUsername": "Nova", "details": {"platform": "android", "requestMessage": "hi"}, "created_at": "2026-11-18T09:00:00Z"});
    let r = invite(&request).unwrap();
    assert_eq!((r.kind, r.place, r.message.as_str()), (InviteKind::Request, None, "hi"));
    assert!(invite(&json!({"id": "not_3", "type": "invite", "senderUserId": A, "details": "{}"})).is_none(), "an invite with no place is not offered");
    assert!(invite(&json!({"id": "not_4", "type": "friendRequest", "senderUserId": A})).is_none());
    let v2 = json!({"id": "not_5", "type": "boop", "senderUserId": A, "category": "social.boop", "createdAt": "2026-11-18T09:01:00.000Z",
        "details": {"emojiId": "default_heart", "emojiVersion": null, "inventoryItemId": null}, "data": {"boopingUserDisplayName": "Nova Sample"},
        "imageUrl": "https://api.vrchat.cloud/icon"});
    let b = boop(&v2).unwrap();
    assert_eq!((b.from_name.as_str(), b.emoji.as_deref(), b.received_at), ("Nova Sample", Some("default_heart"), seconds("2026-11-18T09:01:00Z").unwrap()));
}

#[test]
fn a_photo_invite_keeps_its_picture_only_from_vrchats_own_servers() {
    let with = |url: &str| json!({"id": "not_6", "type": "requestInvite", "senderUserId": A, "senderUsername": "Nova", "details": {"requestMessage": "hi", "imageUrl": url}, "created_at": "2026-11-18T09:00:00Z"});
    let vrchat = "https://api.vrchat.cloud/api/1/file/file_00000000-0000-4000-8000-0000000000aa/1/file";
    assert_eq!(invite(&with(vrchat)).unwrap().photo.as_deref(), Some(vrchat));
    for elsewhere in ["https://example.com/a.png", "http://api.vrchat.cloud/api/1/file/x", "https://api.vrchat.cloud/api/1/file/../../steal", "https://api.vrchat.cloud.example.com/x", "file:///C:/x.png", ""] {
        assert_eq!(invite(&with(elsewhere)).unwrap().photo, None, "{elsewhere}");
    }
    assert_eq!(invite(&json!({"id": "not_7", "type": "requestInvite", "senderUserId": A, "details": {}})).unwrap().photo, None);
}

#[test]
fn the_pipeline_keeps_the_list_live() {
    let mut state = LauncherState::default();
    let groups = vec![("group_0".to_string(), "best".to_string())];
    let mut a = friend(&online_friend(), true).unwrap();
    a.favourite_groups = vec!["group_0".into()];
    a.look.nameplate = "https://api.vrchat.cloud/plate".into();
    state.friends = vec![a];
    regroup(&mut state, &groups);
    let message = |kind: &str, content: Value| json!({"type": kind, "content": content.to_string()}).to_string();

    let moved = apply(&mut state, &groups, &message("friend-location", json!({"userId": A, "location": format!("{W}:9~region(us)"), "travelingToLocation": "", "worldId": W, "canRequestInvite": true, "user": {"id": A, "displayName": "Nova Sample", "status": "busy", "statusDescription": "afk", "tags": []}, "world": {"id": W, "name": "Sample Lounge", "thumbnailImageUrl": "https://api.vrchat.cloud/w"}})), 100);
    assert!(moved.changed);
    let f = state.friend(A).unwrap();
    let Whereabouts::World(p) = &f.whereabouts else { panic!() };
    assert_eq!((p.instance_id.as_str(), p.world_name.as_str(), f.status), ("9~region(us)", "Sample Lounge", Status::Busy));
    assert_eq!(f.favourite_groups, ["group_0"], "groups survive an update");
    assert_eq!(f.look.nameplate, "https://api.vrchat.cloud/plate", "resolved decorations survive");

    apply(&mut state, &groups, &message("friend-active", json!({"userId": A, "platform": "web", "user": {"id": A, "displayName": "Nova Sample", "status": "active"}})), 110);
    assert_eq!(state.friend(A).unwrap().presence, Presence::Website);
    assert_eq!(state.groups.iter().find(|g| g.id == "website").unwrap().members, [A]);

    apply(&mut state, &groups, &message("friend-offline", json!({"userId": A, "platform": ""})), 120);
    let f = state.friend(A).unwrap();
    assert_eq!((f.presence, f.last_seen), (Presence::Offline, Some(120)));

    apply(&mut state, &groups, &message("friend-online", json!({"userId": A, "location": "private", "platform": "android", "canRequestInvite": false, "user": {"id": A, "displayName": "Nova Sample", "status": "ask me"}})), 130);
    let f = state.friend(A).unwrap();
    assert_eq!((f.presence, f.whereabouts.clone(), f.platform, f.status), (Presence::InGame, Whereabouts::Private, Platform::Android, Status::AskMe));

    apply(&mut state, &groups, &message("friend-update", json!({"userId": A, "user": {"id": A, "displayName": "Nova Renamed", "status": "ask me", "statusDescription": "new"}})), 140);
    let f = state.friend(A).unwrap();
    assert_eq!((f.name.as_str(), f.status_text.as_str(), f.presence), ("Nova Renamed", "new", Presence::InGame), "an update keeps where they are");

    apply(&mut state, &groups, &message("friend-add", json!({"userId": B, "user": {"id": B, "displayName": "New Friend", "status": "active"}})), 150);
    assert!(state.friend(B).is_some());
    apply(&mut state, &groups, &message("friend-delete", json!({"userId": B})), 160);
    assert!(state.friend(B).is_none());

    let invite = json!({"id": "not_9", "type": "invite", "senderUserId": A, "senderUsername": "Nova", "created_at": "2026-11-18T09:00:00Z", "details": {"worldId": format!("{W}:1~region(eu)"), "worldName": "Lounge"}});
    assert!(apply(&mut state, &groups, &message("notification", invite.clone()), 170).arrived);
    assert!(!apply(&mut state, &groups, &message("notification", invite), 171).arrived, "the same invite once");
    assert_eq!(state.invites[0].from_name, "Nova");
    let boop = json!({"id": "not_10", "type": "boop", "senderUserId": A, "createdAt": "2026-11-18T09:01:00Z", "details": {"emojiId": null}, "data": {"boopingUserDisplayName": "Nova"}});
    assert!(apply(&mut state, &groups, &message("notification-v2", boop), 180).arrived);
    assert_eq!(state.boops[0].emoji, None);
    apply(&mut state, &groups, &json!({"type": "hide-notification", "content": "not_9"}).to_string(), 190);
    assert!(state.invites.is_empty());
    apply(&mut state, &groups, &message("notification-v2-delete", json!({"ids": ["not_10"], "version": 2})), 200);
    assert!(state.boops.is_empty());
    assert_eq!(apply(&mut state, &groups, "not json", 210), Applied::default());
    assert_eq!(apply(&mut state, &groups, &message("economy-update", json!({})), 210), Applied::default());
}

#[test]
fn the_profile_gathers_its_three_answers() {
    let base = friend(&online_friend(), true).unwrap();
    let public = json!({"id": A, "displayName": "Nova Sample", "bio": "hello", "bioLinks": ["https://example.com", "javascript:x"], "pronouns": "they/them",
        "languages": ["eng"], "badges": [{"badgeId": "bdg_1", "badgeName": "Early", "badgeDescription": "d", "badgeImageUrl": "https://assets.vrchat.com/b.png", "hidden": false},
        {"badgeId": "bdg_2", "badgeName": "Hidden", "hidden": true}], "bannerUrl": "https://api.vrchat.cloud/banner", "tags": ["system_trust_veteran"]});
    let user = json!({"id": A, "note": "met at a meetup", "date_joined": "2021-04-01", "last_login": "2026-11-18T10:00:00Z", "ageVerificationStatus": "18+", "profilePicOverride": "https://api.vrchat.cloud/big"});
    let p = profile(base, &public, &user, Some((12, 3)));
    assert_eq!((p.bio.as_str(), p.pronouns.as_str(), p.date_joined.as_str(), p.friend.note.as_str()), ("hello", "they/them", "2021-04-01", "met at a meetup"));
    assert_eq!(p.links, ["https://example.com"]);
    assert_eq!(p.badges.len(), 1);
    assert_eq!((p.mutual_friends, p.mutual_groups), (Some(12), Some(3)));
    assert_eq!(p.friend.look.banner, "https://api.vrchat.cloud/banner");
    assert_eq!(p.picture, "https://api.vrchat.cloud/big");
    assert_eq!(p.languages, ["eng"]);
    assert!(p.adult);
    let verified = profile(friend(&online_friend(), true).unwrap(), &Value::Null, &json!({"id": A, "ageVerificationStatus": "verified"}), None);
    assert!(!verified.adult, "verified, and not shown as 18+: not said");
    let avatar_banner = json!({"id": A, "bannerUrl": "", "bannerColor": "#2040A0", "bannerType": "avatarBanner"});
    assert_eq!(look(&avatar_banner).banner_colour, None, "the colour of before is not their banner");
    let empty = profile(friend(&online_friend(), true).unwrap(), &Value::Null, &Value::Null, None);
    assert!(empty.languages.is_empty() && empty.bio.is_empty(), "nothing made up when the answers are missing");
}

#[test]
fn cooldowns_hold_per_person() {
    let mut c = Cooldowns::default();
    assert_eq!(c.take(true, A, 0), Ok(()));
    assert_eq!(c.take(true, A, 10), Err(Cooldowns::BOOP));
    assert_eq!(c.take(true, B, 10), Ok(()), "another person");
    assert_eq!(c.take(false, A, 10), Ok(()), "a request is its own");
    assert_eq!(c.take(true, A, Cooldowns::BOOP), Ok(()), "allowed again");
    c.release(false, A);
    assert_eq!(c.take(false, A, 11), Ok(()));
    let mut friends = vec![friend(&online_friend(), true).unwrap()];
    c.mark(&mut friends, 70);
    assert_eq!(friends[0].boop_ready_at, Some(2 * Cooldowns::BOOP));
}

#[test]
fn a_place_with_anything_outside_vrchats_id_grammar_is_no_place() {
    assert!(place(&format!("{W}:12345~region(eu)"), "").is_some());
    for bad in ["12345&shortName=x", "1 --profile=3", "1~region(\"eu\")", "1%26"] {
        assert!(place(&format!("{W}:{bad}"), "").is_none(), "{bad}");
        assert_eq!(whereabouts(&format!("{W}:{bad}")), Whereabouts::Unknown);
    }
}

/// REQUEST20 3: the sections sorted as VRCNext sorts its friends list: in the game and on the website by status (join me,
/// active, ask me, busy), then by name; offline by name (not by last seen).
#[test]
fn sections_are_sorted_by_status_then_name_and_offline_by_name() {
    let person = |n: u32, name: &str, presence, status, seen| Friend {
        id: format!("usr_00000000-0000-4000-8000-{n:012}"),
        name: name.into(),
        presence,
        status,
        last_seen: Some(seen),
        ..Friend::default()
    };
    let mut state = LauncherState::default();
    state.friends = vec![
        person(1, "zed", Presence::InGame, Status::JoinMe, 0),
        person(2, "Amy", Presence::InGame, Status::Busy, 0),
        person(3, "bob", Presence::InGame, Status::Active, 0),
        person(4, "Abe", Presence::InGame, Status::Active, 0),
        person(5, "web b", Presence::Website, Status::AskMe, 0),
        person(6, "web a", Presence::Website, Status::Active, 0),
        person(7, "Old", Presence::Offline, Status::Offline, 100),
        person(8, "new", Presence::Offline, Status::Offline, 900),
        person(9, "Mid", Presence::Offline, Status::Offline, 500),
    ];
    regroup(&mut state, &[]);
    let names = |id: &str| -> Vec<String> {
        state.groups.iter().find(|g| g.id == id).unwrap().members.iter().map(|m| state.friend(m).unwrap().name.clone()).collect()
    };
    assert_eq!(names("in-game"), ["zed", "Abe", "bob", "Amy"]);
    assert_eq!(names("website"), ["web a", "web b"]);
    assert_eq!(names("offline"), ["Mid", "new", "Old"]);
}

/// Made-up VRChat picture addresses (REQUEST20): a file and version.
fn pic(file: u32, version: u32) -> String {
    format!("https://api.vrchat.cloud/api/1/file/file_00000000-0000-4000-8000-{file:012}/{version}/file")
}

#[test]
fn a_persons_picture_is_the_one_vrchat_shows() {
    let with = |fields: &[(&str, String)]| {
        let mut v = json!({"id": A, "displayName": "Pic Sample", "location": "private", "state": "online"});
        for (k, url) in fields {
            v[*k] = Value::String(url.clone());
        }
        (icon_field(&v), friend(&v, true).unwrap().look.icon)
    };
    // A `User` of a pipeline message today: only VRChat's own choice.
    assert_eq!(with(&[("iconUrl", pic(1, 1))]), (Some("iconUrl"), pic(1, 1)));
    // A `LimitedUserFriend`: VRChat's choice (their icon, say), not their avatar's full picture beside it.
    assert_eq!(with(&[("iconUrl", pic(1, 2)), ("currentAvatarImageUrl", pic(2, 1))]), (Some("iconUrl"), pic(1, 2)));
    // Older answers: VRC+ icon, then the profile picture (small first), then the avatar's thumbnail, then its picture.
    let all = [
        ("userIcon", pic(3, 1)),
        ("profilePicOverrideThumbnail", pic(4, 1)),
        ("profilePicOverride", pic(4, 1)),
        ("currentAvatarThumbnailImageUrl", pic(5, 1)),
        ("currentAvatarImageUrl", pic(5, 1)),
        ("imageUrl", pic(6, 1)),
    ];
    for skip in 0..all.len() {
        assert_eq!(with(&all[skip..]), (Some(all[skip].0), all[skip].1.clone()), "without the {skip} first");
    }
    // Empty or not VRChat's https (VRCNext's own `http://localhost` copies) does not count: the next one does.
    assert_eq!(with(&[("iconUrl", String::new()), ("userIcon", "http://localhost:1234/x.png".into()), ("currentAvatarThumbnailImageUrl", pic(7, 1))]), (Some("currentAvatarThumbnailImageUrl"), pic(7, 1)));
    // Nothing named: no picture (the row shows the letter), and nothing made up.
    assert_eq!(with(&[]), (None, String::new()));
}

#[test]
fn a_message_without_a_picture_keeps_the_known_one_and_a_new_picture_replaces_it() {
    let mut state = LauncherState::default();
    let first = json!({"id": A, "displayName": "Nova Sample", "location": "private", "state": "online", "iconUrl": pic(10, 1), "currentAvatarImageUrl": pic(11, 1)});
    state.friends = vec![friend(&first, true).unwrap()];
    let message = |kind: &str, content: Value| json!({"type": kind, "content": content.to_string()}).to_string();
    let icon = |state: &LauncherState| state.friend(A).unwrap().look.icon.clone();
    assert_eq!(icon(&state), pic(10, 1));

    // Moved: a `User` with no picture field at all (a partial one) says nothing about the picture.
    let moved = apply(&mut state, &[], &message("friend-location", json!({"userId": A, "location": format!("{W}:9~region(us)"), "worldId": W, "travelingToLocation": "", "canRequestInvite": true, "user": {"id": A, "displayName": "Nova Sample", "status": "busy", "tags": []}})), 100);
    assert!(moved.changed);
    assert_eq!(icon(&state), pic(10, 1), "the picture known stays (it was the letter)");
    // Updates, online again: VRChat's `iconUrl` of today is read, a new version or file replaces the picture.
    apply(&mut state, &[], &message("friend-update", json!({"userId": A, "user": {"id": A, "displayName": "Nova Sample", "status": "busy", "iconUrl": pic(10, 2)}})), 110);
    assert_eq!(icon(&state), pic(10, 2), "a new version of their icon");
    apply(&mut state, &[], &message("friend-offline", json!({"userId": A})), 120);
    apply(&mut state, &[], &message("friend-online", json!({"userId": A, "location": "private", "platform": "standalonewindows", "canRequestInvite": false, "user": {"id": A, "displayName": "Nova Sample", "status": "active", "iconUrl": pic(12, 1)}})), 130);
    assert_eq!(icon(&state), pic(12, 1), "another picture altogether (another avatar's thumbnail)");
    // The account's own card reads the same field.
    state.me = friend(&json!({"id": B, "displayName": "Me", "state": "online", "iconUrl": pic(13, 1)}), false);
    apply(&mut state, &[], &message("user-update", json!({"userId": B, "user": {"id": B, "displayName": "Me", "status": "active", "iconUrl": pic(13, 2)}})), 140);
    assert_eq!(state.me.as_ref().unwrap().look.icon, pic(13, 2));
}

#[test]
fn the_profiles_large_picture_is_vrchats_choice_too() {
    let base = friend(&json!({"id": A, "displayName": "Nova", "state": "online", "location": "private", "iconUrl": pic(20, 1)}), true).unwrap();
    let user = json!({"id": A, "iconUrl": pic(20, 1), "currentAvatarImageUrl": pic(21, 1)});
    assert_eq!(profile(base.clone(), &Value::Null, &user, None).picture, pic(20, 1));
    let older = json!({"id": A, "profilePicOverride": pic(22, 1), "currentAvatarImageUrl": pic(21, 1)});
    assert_eq!(profile(base.clone(), &Value::Null, &older, None).picture, pic(22, 1));
    assert_eq!(profile(base, &Value::Null, &json!({"id": A}), None).picture, pic(20, 1), "else the small one");
}

/// Batch 1129 B, compared with VRCX: the section is the account's own word (`/auth/user`'s `onlineFriends`, `activeFriends`,
/// `offlineFriends`), as VRCX sorts its friends, not a guess from the entry's location.
#[test]
fn the_accounts_own_lists_decide_the_section_as_vrcx_does() {
    const C: &str = "usr_00000000-0000-4000-8000-000000000003";
    let me = json!({"id": "usr_00000000-0000-4000-8000-0000000000ff", "onlineFriends": [A, "not an id"], "activeFriends": [B, A], "offlineFriends": [C]});
    let states = friend_states(&me);
    assert_eq!((states[A], states[B], states[C], states.len()), ("online", "active", "offline", 3), "the first list an id is in; nothing that is not an id");
    let with = |v: Value, state: &str| {
        let mut v = v;
        v["state"] = Value::String(state.into());
        v
    };
    // In the game with the location hidden or empty (VRChat gives `offline` or nothing for some): in the game, private.
    for location in ["offline", ""] {
        let f = friend(&with(json!({"id": A, "displayName": "Nova", "location": location, "status": "ask me"}), "online"), true).unwrap();
        assert_eq!((f.presence, &f.whereabouts, f.status), (Presence::InGame, &Whereabouts::Private, Status::AskMe), "{location:?}");
    }
    // "Do not disturb" in a private instance: in the game, its status kept.
    let f = friend(&with(json!({"id": A, "displayName": "Nova", "location": "private", "status": "busy"}), "online"), true).unwrap();
    assert_eq!((f.presence, &f.whereabouts, f.status), (Presence::InGame, &Whereabouts::Private, Status::Busy));
    // The app or the website open, the game closed ("active"): on the website, whatever an old location says.
    let f = friend(&with(json!({"id": B, "displayName": "Kite", "location": "private", "platform": "android", "status": "active"}), "active"), true).unwrap();
    assert_eq!((f.presence, &f.whereabouts, f.platform), (Presence::Website, &Whereabouts::Website, Platform::Web));
    // Offline by the account's word: offline, no place.
    let f = friend(&with(json!({"id": C, "displayName": "Moth", "location": format!("{W}:1~region(eu)"), "status": "join me"}), "offline"), true).unwrap();
    assert_eq!((f.presence, &f.whereabouts, f.status), (Presence::Offline, &Whereabouts::Offline, Status::Offline));
    // Without the account's word, as before: the online list's `offline` location is the website, a place is the game.
    assert_eq!(friend(&json!({"id": A, "location": "offline", "platform": "web"}), true).unwrap().presence, Presence::Website);
    assert_eq!(friend(&json!({"id": A, "location": "private"}), true).unwrap().presence, Presence::InGame);
    assert_eq!(friend(&json!({"id": A, "location": "offline"}), false).unwrap().presence, Presence::Offline);
}

/// A `friend-location` to `offline` is no place in the game: it made a person on the website show in a private instance.
#[test]
fn a_move_to_offline_is_not_a_private_instance() {
    let message = |kind: &str, content: Value| json!({"type": kind, "content": content.to_string()}).to_string();
    let mut state = LauncherState::default();
    state.friends = vec![friend(&json!({"id": A, "displayName": "Nova", "location": "offline", "state": "active"}), true).unwrap()];
    apply(&mut state, &[], &message("friend-location", json!({"userId": A, "location": "offline", "user": {"id": A, "displayName": "Nova", "status": "active", "tags": []}})), 100);
    let f = state.friend(A).unwrap();
    assert_eq!((f.presence, &f.whereabouts), (Presence::Website, &Whereabouts::Website));
    // A move into a world is the game, as ever.
    apply(&mut state, &[], &message("friend-location", json!({"userId": A, "location": format!("{W}:9~region(us)"), "user": {"id": A, "displayName": "Nova", "status": "active", "tags": []}})), 101);
    assert_eq!(state.friend(A).unwrap().presence, Presence::InGame);
}

#[test]
fn group_announcements_detect_group_photo_marker_and_extract_metadata() {
    let g = "grp_00000000-0000-4000-8000-0000000000aa";
    let v2 = json!({
        "id": "not_photo_1",
        "type": "group.announcement",
        "title": "Rooftop Group Photo",
        "message": "Everyone gather by the fountain! [Group photo]",
        "senderUserId": A,
        "senderUsername": "Nova",
        "imageUrl": "https://api.vrchat.cloud/api/1/file/file_icon/1/file",
        "link": format!("group:{g}"),
        "data": {"groupName": "Orbiters Crew", "announcementTitle": "Rooftop Group Photo"},
        "createdAt": "2026-12-09T19:00:00Z"
    });
    let ann = group_announcement(&v2).expect("group.announcement parses");
    assert!(ann.group_photo);
    assert_eq!(ann.group_id, g);
    assert_eq!(ann.group_name, "Orbiters Crew");
    assert_eq!(ann.author_id, A);
    assert_eq!(ann.author_name, "Nova");
    assert_eq!(ann.message, "Everyone gather by the fountain!");
    assert_eq!(ann.title, "Rooftop Group Photo");

    // Without marker: still parsed, group_photo == false.
    let regular = json!({
        "id": "not_reg_1",
        "type": "group.announcement",
        "title": "Orbiters Crew: Weekly update",
        "message": "See you Saturday!",
        "senderUserId": A,
        "link": format!("group:{g}"),
    });
    let reg = group_announcement(&regular).unwrap();
    assert!(!reg.group_photo);
    assert_eq!(reg.group_name, "Orbiters Crew");
    assert_eq!(reg.message, "See you Saturday!");

    // Applied via notification-v2 pipeline message.
    let mut state = LauncherState::default();
    let msg = json!({"type": "notification-v2", "content": v2.to_string()}).to_string();
    let applied = apply(&mut state, &[], &msg, 5000);
    assert!(applied.arrived);
    assert_eq!(state.group_announcements.len(), 1);
    assert!(state.group_announcements[0].group_photo);

    // instance_group_id extracts the group id from a group instance string.
    assert_eq!(instance_group_id(&format!("12345~group({g})~groupAccessType(members)~region(eu)")), Some(g));
    assert_eq!(instance_group_id("12345~region(us)"), None);
}

/// Batch 1215: every default emoji VRChat names, each once and each sendable; the account's own taken only when whole.
#[test]
fn every_boop_emoji_is_offered_and_sendable() {
    let all = boop_emojis();
    assert_eq!(all.len(), 65);
    let ids: std::collections::HashSet<&str> = all.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(ids.len(), 65, "each once");
    assert!(all.iter().all(|e| crate::vrchat_api::boop_body(Some(&e.id)).is_ok() && !e.glyph.is_empty()));
    assert_eq!(all[0].id, "default_hand_wave", "the profile's row keeps its first ones");
    let files = serde_json::json!([
        { "id": "file_aa-1", "tags": ["emoji", "emojianimstyle_bats"], "versions": [{ "version": 0 }, { "version": 2, "file": { "url": "https://api.vrchat.cloud/api/1/file/file_aa-1/2/file" } }] },
        { "id": "file_bb-2", "tags": ["icon"], "versions": [{ "version": 1, "file": { "url": "https://api.vrchat.cloud/x" } }] },
        { "id": "file_cc-3", "tags": ["emoji"], "versions": [] }
    ]);
    let inventory = serde_json::json!([
        { "id": "inv_dd-4", "itemType": "emoji", "imageUrl": "https://assets.vrchat.com/x.png" },
        { "id": "inv_ee-5", "itemType": "sticker", "imageUrl": "https://assets.vrchat.com/y.png" },
        { "id": "inv_ff-6", "itemType": "emoji", "imageUrl": "http://plain.example/z.png" }
    ]);
    let own = account_emojis(files.as_array().unwrap(), inventory.as_array().unwrap());
    let ids: Vec<&str> = own.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(ids, ["file_aa-1@2", "inv_dd-4"]);
    assert!(own[0].picture.ends_with("/2/file"));
}

/// A friend the account lists and no page gave: in the section it says, as they were known before but for where they were, and an
/// update about them says who they are, not where.
#[test]
fn a_friend_only_the_account_lists_is_a_friend_at_no_known_place() {
    let known = Friend { note: "met at a meetup".into(), ..friend(&online_friend(), true).unwrap() };
    let f = listed_only(A, "online", Some(known.clone()));
    assert_eq!((f.name.as_str(), f.note.as_str(), f.status), ("Nova Sample", "met at a meetup", known.status));
    assert_eq!((f.presence, &f.whereabouts, f.only_listed), (Presence::InGame, &Whereabouts::Unknown, true), "not where they were: nobody may be sent there");
    assert_eq!(listed_only(A, "active", Some(known.clone())).whereabouts, Whereabouts::Website);
    let gone = listed_only(A, "offline", Some(known));
    assert_eq!((gone.presence, &gone.whereabouts, gone.status), (Presence::Offline, &Whereabouts::Offline, Status::Offline));

    let mut state = LauncherState { friends: vec![f], ..LauncherState::default() };
    apply(&mut state, &[], &message("friend-update", json!({"userId": A, "user": {"id": A, "displayName": "Nova Renamed", "status": "busy"}})), 100);
    let f = state.friend(A).unwrap();
    assert_eq!((f.name.as_str(), f.status, &f.whereabouts), ("Nova Renamed", Status::Busy, &Whereabouts::Unknown));
    apply(&mut state, &[], &message("friend-location", json!({"userId": A, "location": format!("{W}:9~region(us)"), "user": {"id": A, "displayName": "Nova Renamed", "status": "busy", "tags": []}})), 101);
    let f = state.friend(A).unwrap();
    assert!(matches!(f.whereabouts, Whereabouts::World(_)) && !f.only_listed);
}

/// A friend the account lists and nobody here can name: no row, no section, no count; a friend all the same, until a message says who
/// they are (then they are one like the others) or that they are none any more.
#[test]
fn a_friend_nobody_can_name_is_in_no_list_and_a_friend() {
    let known = friend(&online_friend(), true).unwrap();
    let mut state = LauncherState { friends: vec![known, listed_only(B, "online", None)], ..LauncherState::default() };
    state.set_unnamed_apart();
    regroup(&mut state, &[]);
    let shown = |s: &LauncherState| (s.friends.len(), s.online_counts().0, s.groups.iter().any(|g| g.members.iter().any(|id| id == B)));
    assert_eq!(shown(&state), (1, 1, false));
    assert!(state.friend(B).is_none() && state.is_friend(B) && state.everyone().count() == 2);
    // They come and go: still nobody can say who.
    for (kind, content, presence) in [("friend-offline", json!({"userId": B}), Presence::Offline), ("friend-online", json!({"userId": B, "location": "private"}), Presence::InGame)] {
        apply(&mut state, &[], &message(kind, content), 100);
        assert_eq!((shown(&state), state.member(B).map(|f| (f.presence, f.name.as_str(), f.only_listed))), ((1, 1, false), Some((presence, "", true))), "{kind}");
    }
    let mut lost = state.clone();
    apply(&mut lost, &[], &message("friend-delete", json!({"userId": B})), 101);
    assert!(!lost.is_friend(B));
    apply(&mut state, &[], &message("friend-update", json!({"userId": B, "user": {"id": B, "displayName": "Moss Sample", "status": "active"}})), 102);
    assert_eq!((shown(&state), state.friend(B).map(|f| f.name.as_str()), state.unnamed.len()), ((2, 2, true), Some("Moss Sample"), 0));
}
