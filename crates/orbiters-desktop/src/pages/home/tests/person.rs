//! Batch 1239, a person's window pressed as a hand does: their groups left one after the other, and the same window over a
//! group's page. Nothing reaches VRChat: what is asked is recorded.

use super::*;
use orbiters_core::launcher::{Action, LeaveStep, Leaving, PersonGroup, PersonGroups, Profile};
use orbiters_ui::widgets::control;

/// What was asked of the service, whichever account it was asked as.
fn asked(h: &Harness) -> Vec<Action> {
    let sent = h.recorder.launcher.lock().unwrap();
    sent.iter().map(|a| match a { Action::As { action, .. } => (**action).clone(), a => a.clone() }).collect()
}

fn left(h: &Harness) -> Vec<String> {
    asked(h).into_iter().filter_map(|a| if let Action::LeaveGroup { group } = a { Some(group) } else { None }).collect()
}

fn place(h: &Harness, name: &str) -> Rect {
    control(&h.ctx, name).unwrap_or_else(|| panic!("{name} is drawn")).0
}

fn press(h: &mut Harness, name: &str) -> Pos2 {
    let at = place(h, name).center();
    h.press(at);
    h.release(at);
    h.frame(Vec::new());
    at
}

/// The owner's own words: a press on a group's cross, Enter, the next cross, Enter, as fast as the hand goes. Of two hundred
/// groups only the cards in view are drawn; those he owns have no cross; what is left fades where it is, so that the next
/// cross stays under the pointer, and the cards close up once the pointer is gone; nothing else gets the Enter.
#[test]
fn groups_are_left_one_after_the_other_by_enter() {
    orbiters_ui::widgets::watch_controls();
    let mut h = where_signed_in(Vec::new());
    let mut data = (*h.state.launcher_mut().data_for_tests()).clone();
    let me = data.me.clone().expect("the sample has its own account");
    let owner = |i: u32| match i {
        0 => me.id.clone(),
        5 => String::new(),
        _ => "usr_00000000-0000-4000-8000-0000000000aa".into(),
    };
    let groups = (0..200).map(|i| PersonGroup { id: format!("grp_{i:03}"), name: format!("Group {i:03}"), members: Some(12), owner: owner(i), ..Default::default() }).collect();
    data.profile = Some(Profile { friend: me.clone(), groups: PersonGroups::Shown(groups), ..Default::default() });
    h.state.launcher_mut().set_data(Arc::new(data.clone()));
    let ctx = h.ctx.clone();
    h.state.launcher_mut().open_profile(&ctx, &me.id, Rect::from_min_size(pos2(800.0, 40.0), vec2(200.0, 50.0)));
    h.settle();
    let in_view = |h: &Harness| control(&h.ctx, "Group 007").is_some_and(|(r, _)| r.top() > 60.0 && r.bottom() < 740.0);
    for _ in 0..80 {
        if in_view(&h) {
            break;
        }
        h.frame(vec![Event::PointerMoved(pos2(700.0, 500.0)), Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, -40.0), phase: egui::TouchPhase::Move, modifiers: Modifiers::NONE, source: egui::MouseWheelSource::Wheel }]);
        for _ in 0..15 {
            h.frame(Vec::new());
        }
    }
    assert!(in_view(&h), "the groups come into view");
    let drawn = (0..200).filter(|i| control(&h.ctx, &format!("Group {i:03}")).is_some()).count();
    assert!((8..40).contains(&drawn), "only the cards in view, and a row more at both ends: {drawn}");
    assert!(control(&h.ctx, "Leave Group 000").is_none() && control(&h.ctx, "Leave Group 005").is_none(), "neither one he owns, nor one whose owner is not known");

    let release = || Event::Key { key: Key::Enter, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE };
    for n in 1..=3 {
        press(&mut h, &format!("Leave Group {n:03}"));
        h.frame(vec![key(Key::Enter)]);
        h.frame(vec![release()]);
    }
    assert_eq!(left(&h), ["grp_001", "grp_002", "grp_003"], "each asked for, once");
    // Enter held down over the next question accepts it no more than the one it was pressed for.
    press(&mut h, "Leave Group 004");
    h.frame(vec![key(Key::Enter)]);
    let cross = press(&mut h, "Leave Group 006");
    for _ in 0..20 {
        h.frame(vec![key(Key::Enter)]);
    }
    assert_eq!(left(&h).len(), 4, "a held key answers one question");
    h.frame(vec![release(), key(Key::Escape)]);
    h.settle();
    assert_eq!((left(&h).len(), h.state.launcher_mut().modal_open()), (4, Some(me.id.as_str())), "Escape keeps the group, and the window");

    // Left, as the service says: the cards stay where they are under the pointer, and close up once it is gone.
    let (first, sixth) = (place(&h, "Group 001").min, place(&h, "Group 006").min);
    data.leaving = (1..=4).map(|n| Leaving { group: format!("grp_{n:03}"), step: LeaveStep::Left }).collect();
    h.state.launcher_mut().set_data(Arc::new(data));
    h.frame(vec![Event::PointerMoved(cross)]);
    h.settle();
    assert_eq!(place(&h, "Group 006").min, sixth, "nothing moves under the pointer");
    assert!(control(&h.ctx, "Leave Group 001").is_none());
    h.frame(vec![Event::PointerMoved(pos2(60.0, 700.0))]);
    h.settle();
    assert!((place(&h, "Group 005").min - first).length() < 1.0, "the next card in the first one's place");
}

/// By the keyboard alone, where the next cross has the focus once a group is left: an Enter held down asks one question or
/// answers one, and nothing more; each group left takes presses of its own.
#[test]
fn a_held_enter_goes_through_no_groups_by_itself() {
    orbiters_ui::widgets::watch_controls();
    let mut h = where_signed_in(Vec::new());
    let mut data = (*h.state.launcher_mut().data_for_tests()).clone();
    let me = data.me.clone().expect("the sample has its own account");
    let groups = (1..=4).map(|i| PersonGroup { id: format!("grp_{i}"), name: format!("Group {i}"), members: Some(12), owner: "usr_00000000-0000-4000-8000-0000000000aa".into(), ..Default::default() }).collect();
    data.profile = Some(Profile { friend: me.clone(), groups: PersonGroups::Shown(groups), ..Default::default() });
    h.state.launcher_mut().set_data(Arc::new(data));
    let ctx = h.ctx.clone();
    h.state.launcher_mut().open_profile(&ctx, &me.id, Rect::from_min_size(pos2(800.0, 40.0), vec2(200.0, 50.0)));
    h.settle();
    let up = |key| Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE };
    let on = |h: &Harness, name: &str| {
        let cross = control(&h.ctx, name).map(|(r, _)| r.center());
        let focused = h.ctx.memory(|m| m.focused()).and_then(|id| h.ctx.read_response(id)).map(|r| r.rect.center());
        cross.zip(focused).is_some_and(|(a, b)| a.distance(b) < 1.0)
    };
    for _ in 0..80 {
        if on(&h, "Leave Group 1") {
            break;
        }
        h.frame(vec![key(Key::Tab)]);
        h.frame(vec![up(Key::Tab)]);
    }
    h.settle();
    assert!(on(&h, "Leave Group 1"), "Tab comes to the first cross");
    let hold = |h: &mut Harness| {
        for _ in 0..60 {
            h.frame(vec![key(Key::Enter)]);
        }
    };
    hold(&mut h);
    assert!(control(&h.ctx, "Stay in it").is_some() && left(&h).is_empty(), "the press that asks does not answer");
    h.frame(vec![up(Key::Enter)]);
    hold(&mut h);
    assert_eq!(left(&h), ["grp_1"], "one press, one group");
    assert!(control(&h.ctx, "Stay in it").is_none(), "and no question about the next");
    assert!(on(&h, "Leave Group 2"), "which waits for a press of its own");
    h.frame(vec![up(Key::Enter)]);
    for _ in 0..2 {
        h.frame(vec![key(Key::Enter)]);
        h.frame(vec![up(Key::Enter)]);
    }
    assert_eq!(left(&h), ["grp_1", "grp_2"]);
}

/// Batch 1239: VRChat used through another of the member's computers, where a group is left: the crosses are there, greyed, and
/// a press on one is nothing (no question, and not the card's own press).
#[test]
fn through_another_computer_no_group_is_left() {
    orbiters_ui::widgets::watch_controls();
    let mut h = where_signed_in(Vec::new());
    let mut data = (*h.state.launcher_mut().data_for_tests()).clone();
    let me = data.me.clone().expect("the sample has its own account");
    let groups = vec![PersonGroup { id: "grp_1".into(), name: "Group 1".into(), members: Some(12), owner: "usr_00000000-0000-4000-8000-0000000000aa".into(), ..Default::default() }];
    data.profile = Some(Profile { friend: me.clone(), groups: PersonGroups::Shown(groups), ..Default::default() });
    data.elsewhere = true;
    h.state.launcher_mut().set_data(Arc::new(data.clone()));
    let ctx = h.ctx.clone();
    h.state.launcher_mut().open_profile(&ctx, &me.id, Rect::from_min_size(pos2(800.0, 40.0), vec2(200.0, 50.0)));
    h.settle();
    for _ in 0..60 {
        h.frame(vec![Event::PointerMoved(pos2(700.0, 500.0)), Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, -200.0), phase: egui::TouchPhase::Move, modifiers: Modifiers::NONE, source: egui::MouseWheelSource::Wheel }]);
    }
    h.settle();
    assert!(!control(&h.ctx, "Leave Group 1").expect("its cross is drawn").1, "greyed");
    press(&mut h, "Leave Group 1");
    h.frame(vec![key(Key::Enter)]);
    h.settle();
    assert!(left(&h).is_empty());
    assert_eq!(h.state.launcher_mut().modal_open(), Some(me.id.as_str()), "the window stays, on no group's page");
    data.elsewhere = false;
    h.state.launcher_mut().set_data(Arc::new(data));
    h.settle();
    assert!(control(&h.ctx, "Leave Group 1").expect("its cross is drawn").1, "signed in here");
}

/// Someone of a group's page has the same window, over the page: anyone not on the friends list is read by their id; Escape
/// closes the window and leaves the page.
#[test]
fn a_member_has_the_same_window_over_the_group_s_page() {
    let mut h = where_signed_in(Vec::new());
    let river = "usr_00000000-0000-4000-8000-000000000919";
    crate::pages::groups::stage::visitor(&mut h.state.groups, orbiters_core::group_explore::Found { id: "grp_1".into(), name: "Lantern Garden".into(), ..Default::default() });
    h.settle();
    assert!(h.state.groups.page_open());
    h.state.groups.person = Some((river.into(), "River".into(), Rect::from_min_size(pos2(300.0, 300.0), vec2(200.0, 60.0))));
    h.settle();
    assert_eq!(h.state.launcher_mut().modal_open(), Some(river));
    assert!(asked(&h).contains(&Action::OpenPerson { id: river.into(), name: "River".into() }));
    h.frame(vec![key(Key::Escape)]);
    h.settle();
    assert_eq!(h.state.launcher_mut().modal_open(), None);
    assert!(h.state.groups.page_open(), "the page is still there");
}
