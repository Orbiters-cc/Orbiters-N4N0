//! What a card says, which press it has, and which news share one. Made-up people of `launcher::sample`: Nova in a public world, Pixel in a
//! private one, Mochi in a friends' one of their own, Orbit on the way, Lumen on the website, Quiet Kite offline.

use super::*;
use crate::parts::social_notice::{GroupPhotoCard, InviteAction, SocialNoticeCommand, WantToPlayAction, WantToPlayCard};
use orbiters_core::launcher::InstanceAccess;
use orbiters_i18n::{in_language, Language};

const NOW: i64 = 1_795_000_000;

fn id(n: u32) -> String {
    format!("usr_00000000-0000-4000-8000-{n:012}")
}

fn lounge() -> Place {
    orbiters_core::launcher_feed::place("wrld_00000000-0000-4000-8000-000000000001:12345~region(eu)", "Sample Lounge").unwrap()
}

/// The sample's friends, and VRChat not running.
fn snap() -> Snapshot {
    let mut s = Snapshot::new(Default::default());
    s.launcher = orbiters_core::launcher::sample().into();
    s
}

/// VRChat runs, in `place`.
fn playing(place: &str) -> Snapshot {
    let mut s = snap();
    s.launcher.game = Game::Running(LaunchMode::Desktop);
    s.vrchat.running = true;
    s.vrchat.world.in_world = true;
    let (world, instance) = place.split_once(':').unwrap();
    (s.vrchat.world.world_id, s.vrchat.world.instance) = (Some(world.into()), Some(instance.into()));
    s
}

const ELSEWHERE: &str = "wrld_00000000-0000-4000-8000-000000000009:4~region(eu)";

fn alert(n: u32, when: When) -> DesktopNotice {
    let name = snap().launcher.friend(&id(n)).unwrap().name.clone();
    DesktopNotice::alert(&id(n), &name, when, None)
}

fn from(n: u32, kind: NotifyKind) -> DesktopNotice {
    let name = snap().launcher.friend(&id(n)).unwrap().name.clone();
    DesktopNotice::new(Cue::Other, kind, &name, "A line", social_user_route(&id(n))).of(Person::new(id(n), &name))
}

/// The action under the account it is for, and what follows it.
fn asked(h: Option<Handle>) -> (&'static str, Action, Option<Action>) {
    let h = h.expect("a press");
    let bare = |a: Action| match a {
        Action::As { account, action } => {
            assert_eq!(account, id(0), "as the account whose list it is");
            *action
        }
        other => panic!("for no account: {other:?}"),
    };
    let Does::Launcher { action, then } = h.does else { panic!("{:?}", h.does) };
    (h.label, bare(action), then.map(bare))
}

/// A friend's press is what can be done with them now: Join where nobody is asked, else ask for an invite, else their page; none where the two
/// are together already or the friend has gone.
#[test]
fn a_friends_press_is_what_can_be_done_now() {
    let s = snap();
    let (label, action, _) = asked(handle_of(&alert(1, When::Online), &s, NOW));
    assert_eq!(label, "Join");
    assert!(matches!(&action, Action::Play { destination: Some(p), .. } if p.instance_id == lounge().instance_id), "VRChat starts there: {action:?}");
    let (_, action, _) = asked(handle_of(&alert(1, When::Online), &playing(ELSEWHERE), NOW));
    assert!(matches!(action, Action::JoinRunning { mode: LaunchMode::Desktop, .. }), "the VRChat that runs is sent there: {action:?}");
    assert_eq!(handle_of(&alert(1, When::WithMe), &playing("wrld_00000000-0000-4000-8000-000000000001:12345~region(eu)"), NOW), None, "together already");

    // A private instance: asked for.
    let (label, action, _) = asked(handle_of(&alert(2, When::Online), &s, NOW));
    assert_eq!((label, action), ("Ask for an invite", Action::RequestInvite { to: id(2) }));
    // Asked a moment ago, or not in the game: their page.
    let mut cooling = snap();
    let mut list = orbiters_core::launcher::sample();
    list.friends.iter_mut().find(|f| f.id == id(2)).unwrap().request_ready_at = Some(NOW + 30);
    cooling.launcher = list.into();
    for (n, s) in [(2, &cooling), (5, &s)] {
        let h = handle_of(&alert(n, When::Online), s, NOW).unwrap();
        assert_eq!((h.label, h.does), ("Profile", Does::Open(social_user_route(&id(n)))));
    }
    assert_eq!(asked(handle_of(&alert(2, When::Online), &cooling, NOW + 31)).0, "Ask for an invite", "ready again");
    // Gone, or no friend any more.
    assert_eq!(handle_of(&alert(6, When::Offline), &s, NOW), None);
    assert_eq!(handle_of(&DesktopNotice::alert("usr_gone", "Juno", When::Online, None), &s, NOW), None);
    // Where VRChat cannot be started there is no Join.
    let mut none = snap();
    none.launcher.game = Game::NotInstalled;
    assert_eq!(asked(handle_of(&alert(1, When::Online), &none, NOW)).0, "Ask for an invite");
}

/// Several friends: Join when all of them are in one place that takes the account, nothing otherwise.
#[test]
fn several_friends_are_joined_only_in_one_place() {
    let mut s = snap();
    let mut both = alert(1, When::Online);
    assert!(joins(&mut both, &alert(3, When::Online)));
    assert_eq!(handle_of(&both, &s, NOW), None, "in two worlds");
    let mut list = orbiters_core::launcher::sample();
    list.friends.iter_mut().find(|f| f.id == id(3)).unwrap().whereabouts = Whereabouts::World(lounge());
    s.launcher = list.into();
    assert_eq!(asked(handle_of(&both, &s, NOW)).0, "Join");
    assert_eq!(says_of(&both, &s, NOW).line, "Came online · All in Sample Lounge");
}

/// What was received is answered as Home answers it, and what it answers goes from Home's list with it.
#[test]
fn received_news_is_answered_as_home_does() {
    let s = playing(ELSEWHERE);
    let reply = handle_of(&from(1, NotifyKind::Message), &s, NOW).unwrap();
    assert_eq!((reply.label, reply.does), ("Reply", Does::Open(social_user_route(&id(1)))));

    let (label, action, then) = asked(handle_of(&from(1, NotifyKind::Boop), &s, NOW));
    assert_eq!((label, action), ("Boop back", Action::Boop { to: id(1), emoji: None }));
    assert_eq!(then, Some(Action::Dismiss { id: s.launcher.boops[0].id.clone() }));
    assert_eq!(handle_of(&from(4, NotifyKind::Boop), &s, NOW), None, "booped a moment ago");
    assert!(handle_of(&from(4, NotifyKind::Boop), &s, NOW + 41).is_some());

    let invite = s.launcher.invites[0].id.clone();
    let (label, action, _) = asked(handle_of(&from(3, NotifyKind::Invite), &s, NOW));
    assert_eq!((label, action), ("Join", Action::AcceptInviteRunning { invite: invite.clone(), mode: LaunchMode::Desktop }));
    assert_eq!(asked(handle_of(&from(3, NotifyKind::Invite), &snap(), NOW)).1, Action::AcceptInvite { invite, mode: LaunchMode::Desktop });
    assert_eq!(handle_of(&from(1, NotifyKind::Invite), &s, NOW), None, "their invite is not on the list");

    let request = s.launcher.invites[1].id.clone();
    let (label, action, then) = asked(handle_of(&from(2, NotifyKind::InviteRequest), &s, NOW));
    assert_eq!((label, action, then), ("Invite", Action::Invite { to: id(2), message: None }, Some(Action::Dismiss { id: request })));
    assert_eq!(handle_of(&from(2, NotifyKind::InviteRequest), &snap(), NOW), None, "nowhere to invite them to");
}

#[test]
fn a_group_photo_and_want_to_play_press_their_own_card() {
    let mut s = snap();
    let photo = GroupPhotoCard {
        id: 7,
        notification_id: "not_1".into(),
        group_id: "grp_1".into(),
        group_name: "Orbiters Crew".into(),
        group_icon: "https://example.com/icon.png".into(),
        title: "Photo".into(),
        message: String::new(),
        author_id: id(1),
        author_name: "Nova Sample".into(),
        until_ms: u64::MAX,
        for_ms: 1,
        action: InviteAction::Idle,
    };
    let play = WantToPlayCard { id: 8, from_id: id(3), from_name: "Mochi Byte".into(), from_icon: String::new(), subtitle: String::new(), can_invite: true, action: WantToPlayAction::Idle, until_ms: u64::MAX, for_ms: 1 };
    let of_photo = DesktopNotice::new(Cue::GroupPhoto, NotifyKind::GroupPhoto, "Group photo", "Group photo announcement", group_route("grp_1")).numbered(7);
    let of_play = from(3, NotifyKind::WantToPlay).numbered(8);
    assert_eq!((handle_of(&of_photo, &s, NOW), handle_of(&of_play, &s, NOW)), (None, None), "put away meanwhile");
    s.social_notice.group_photo = Some(photo.clone());
    s.social_notice.want_to_play = Some(play.clone());
    assert_eq!(handle_of(&of_photo, &s, NOW).unwrap().does, Does::Notice(SocialNoticeCommand::GroupPhotoInviteMe { id: 7 }));
    assert_eq!(handle_of(&of_play, &s, NOW).unwrap().does, Does::Notice(SocialNoticeCommand::WantToPlayAct { id: 8 }));
    let says = says_of(&of_photo, &s, NOW);
    assert_eq!(says.title, "Orbiters Crew", "its name came after");
    assert_eq!(says.faces, Faces::Group { picture: "https://example.com/icon.png".into(), name: "Orbiters Crew".into() });
    s.social_notice.group_photo = Some(GroupPhotoCard { action: InviteAction::Working, ..photo });
    s.social_notice.want_to_play = Some(WantToPlayCard { can_invite: false, ..play });
    assert_eq!((handle_of(&of_photo, &s, NOW), handle_of(&of_play, &s, NOW)), (None, None), "pressed already; nowhere to invite to");
}

/// The rest has nothing to do, so no press; and Settings' sample shows its press, which asks nothing of anybody.
#[test]
fn no_empty_press_and_a_sample_that_does_nothing() {
    let s = playing(ELSEWHERE);
    for kind in [NotifyKind::SentInvite, NotifyKind::SentRequest, NotifyKind::Automation, NotifyKind::Failed] {
        assert_eq!(handle_of(&from(1, kind), &s, NOW), None, "{kind:?}");
    }
    for cue in Cue::ALL {
        let does = handle_of(&preview_notice(cue), &s, NOW).map(|h| h.does);
        assert_eq!(does, (cue != Cue::Sent).then_some(Does::Nothing), "{cue:?}");
    }
}

/// What happened and where they are now, as the friends list says it at that moment; the name in their rank's colour.
#[test]
fn a_card_says_what_happened_and_where() {
    let s = snap();
    let line = |n: DesktopNotice| says_of(&n, &s, NOW).line;
    assert_eq!(line(alert(1, When::Online)), "Came online · Sample Lounge");
    assert_eq!(line(alert(2, When::Online)), "Came online · In a private instance");
    assert_eq!(line(alert(5, When::Active)), "Now on Online");
    assert_eq!(line(alert(6, When::Offline)), "Went offline");
    assert_eq!(line(alert(1, When::WithMe)), "In your world now", "said once");
    assert_eq!(line(DesktopNotice::alert(&id(1), "Nova Sample", When::Any, Some("hang".into()))), "Status says “hang” · Sample Lounge");
    let says = says_of(&alert(1, When::Online), &s, NOW);
    assert_eq!((says.title.as_str(), says.rank), ("Nova Sample", Some(Rank::TrustedUser)));
    assert!(matches!(&says.faces, Faces::People(f) if f.len() == 1 && f[0].status == Some(Status::JoinMe)));
    // A list nobody follows now says nothing of where they are, and offers nothing that needs it.
    let mut old = snap();
    old.launcher.source = Source::Database { app: orbiters_core::launcher::DatabaseApp::Vrcx, read_at: 0, following: false, account: id(0) };
    assert_eq!(says_of(&alert(1, When::Online), &old, NOW).line, "Came online");
    assert_eq!(handle_of(&alert(1, When::Online), &old, NOW).unwrap().label, "Profile");
}

#[test]
fn several_are_named_shortly() {
    assert_eq!(named(&["Kite"]), "Kite");
    assert_eq!(named(&["Kite", "Nova"]), "Kite and Nova");
    assert_eq!(named(&["Kite", "Nova", "Juno"]), "Kite, Nova and Juno");
    assert_eq!(named(&["Kite", "Nova", "Juno", "Wren"]), "Kite, Nova, Juno and 1 other");
    assert_eq!(named(&["Kite", "Nova", "Juno", "Wren", "Moth"]), "Kite, Nova, Juno and 2 others");
}

/// One card for friends whose same alert fires and for the next news of one person; another card for anything else.
#[test]
fn news_that_belongs_together_shares_a_card() {
    let mut up = alert(1, When::Online);
    let first = up.id;
    assert!(joins(&mut up, &alert(2, When::Online)));
    assert_eq!((up.id, up.people.len(), up.route.as_str()), (first, 2, FRIENDS));
    assert!(joins(&mut up, &alert(2, When::Online)), "the same again");
    assert_eq!(up.people.len(), 2, "and nobody twice");
    assert!(!joins(&mut up, &alert(3, When::Offline)), "other news");

    let mut one = alert(1, When::Online);
    assert!(joins(&mut one, &alert(1, When::JoinMe)), "the same person's next");
    assert_eq!((one.people.len(), one.when.clone().unwrap().0), (1, When::JoinMe));
    let mut said = from(1, NotifyKind::Message);
    assert!(joins(&mut said, &from(1, NotifyKind::Message)) && !joins(&mut said, &from(2, NotifyKind::Message)) && !joins(&mut said, &from(1, NotifyKind::Boop)));
    let mut sample = preview_notice(Cue::Boop);
    assert!(joins(&mut sample, &preview_notice(Cue::Boop)) && !joins(&mut sample, &from(1, NotifyKind::Boop)));
}

/// Join on a card is the launcher's own, by the same rule as everywhere: another's invite-only place is not joined.
#[test]
fn a_place_that_asks_is_not_joined() {
    let mut s = snap();
    let mut list = orbiters_core::launcher::sample();
    let theirs = Place { access: InstanceAccess::Invite, instance_id: format!("5~private({})~region(eu)", id(3)), ..lounge() };
    list.friends.iter_mut().find(|f| f.id == id(3)).unwrap().whereabouts = Whereabouts::World(theirs);
    s.launcher = list.into();
    assert_eq!(asked(handle_of(&alert(3, When::Online), &s, NOW)).0, "Ask for an invite");
}

#[test]
fn every_card_has_words_in_every_language() {
    let s = snap();
    for language in Language::TRANSLATED {
        in_language(language, || {
            for n in 1..=6 {
                for when in When::ALL {
                    let says = says_of(&alert(n, when), &s, NOW);
                    assert!(!says.line.is_empty() && !says.line.contains('{'), "{language:?} {when:?}: {}", says.line);
                }
            }
        });
    }
}

/// A Mac (batch 1221 UI pass): what came from someone else reaches its Notification Center with the card's words and page;
/// a friend alert (already the system's own there), an automation's words and the person's own sends do not, so nothing shows twice.
#[test]
fn a_mac_gives_notification_center_what_came_from_others_once() {
    let shown = |kind: NotifyKind| mac_says(&DesktopNotice::new(Cue::Other, kind, "Kite", "Invited you to Starlight Rooftop", social_user_route("usr_kite"))).map(|(t, b)| (t.to_string(), b.to_string()));
    for kind in [NotifyKind::Message, NotifyKind::Boop, NotifyKind::Invite, NotifyKind::InviteRequest, NotifyKind::GroupPhoto, NotifyKind::WantToPlay] {
        assert_eq!(shown(kind), Some(("Kite".to_string(), "Invited you to Starlight Rooftop".to_string())), "{kind:?}");
    }
    for kind in [NotifyKind::FriendAlert, NotifyKind::Automation, NotifyKind::SentInvite, NotifyKind::SentRequest, NotifyKind::Failed] {
        assert_eq!(shown(kind), None, "{kind:?}");
    }
}
