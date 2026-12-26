//! The editor without its window: what a press makes of the flow.

use super::*;
use orbiters_n4n0_core::senses::poses::{Does, Pose};

const KIRA: &str = "usr_00000000-0000-4000-8000-0000000000b1";

fn plain(e: &Editor) -> String {
    e.sentence().into_iter().map(|(t, _)| t).collect()
}

/// New flow, Comes online, Tell me in VR: three presses, the second block opening by itself, a whole flow.
#[test]
fn three_presses_make_a_flow() {
    let mut e = Editor::blank(1, Rect::NOTHING, Who::Favourites);
    assert_eq!((e.open, plain(&e).as_str()), (Some((START, Panel::Kinds)), "When… do…"));
    assert_eq!(e.slots(), [(START, Slot::Start)], "one question at a time");
    let start = start_choices(&Who::Favourites, false).swap_remove(0).1;
    e.act(Do::Start(start), 0.0);
    assert_eq!(plain(&e), "When any favourite friend comes online, do…");
    let Some((key, Panel::Kinds, _)) = e.soon else { panic!("what it does is asked next: {:?}", e.soon) };
    let tell = step_choices(&e.flow.start, false).swap_remove(0).1;
    e.act(Do::Step(key, tell), 1.0);
    assert_eq!(e.whole(), Ok(()));
    assert!(!e.flow.seen(), "it only tells: it may turn itself on");
    assert_eq!(plain(&e), if cfg!(target_os = "macos") { "When any favourite friend comes online, tell me" } else { "When any favourite friend comes online, tell me in VR" });
}

/// Blocks keep their keys while they are added, moved and removed; one added and not chosen goes when it is left.
#[test]
fn blocks_come_and_go() {
    let mut e = Editor::blank(1, Rect::NOTHING, Who::Anyone);
    e.act(Do::Start(Start::Friend { who: Who::Anyone, when: When::Online, contains: None }), 0.0);
    e.act(Do::Step(e.blank, Step::Tell { text: String::new() }), 0.0);
    e.act(Do::Add(Add::Step), 0.0);
    let Some((Add::Step, key)) = e.adding else { panic!() };
    assert!(e.slots().contains(&(key, Slot::NewStep)));
    e.act(Do::Close, 0.0);
    assert!(e.adding.is_none() && e.flow.steps.len() == 1, "left without a choice");
    e.act(Do::Add(Add::Step), 0.0);
    let (_, key) = e.adding.unwrap();
    e.act(Do::Step(key, Step::Invite), 0.0);
    e.act(Do::Add(Add::Check), 0.0);
    let (_, check) = e.adding.unwrap();
    e.act(Do::Check(check, Check::Clock(Clock::Playing)), 0.0);
    let keys = e.steps.clone();
    e.act(Do::Move(0, true), 0.0);
    assert_eq!(e.flow.steps, [Step::Invite, Step::Tell { text: String::new() }]);
    assert_eq!(e.steps, [keys[1], keys[0]]);
    e.act(Do::Move(0, false), 0.0);
    assert_eq!(e.steps, [keys[1], keys[0]], "the first goes no higher");
    e.act(Do::Remove(keys[0]), 0.0);
    e.act(Do::Remove(check), 0.0);
    assert_eq!((e.flow.steps.len(), e.flow.only_if.len(), e.whole()), (1, 0, Ok(())));
    e.act(Do::Remove(keys[1]), 0.0);
    assert_eq!(e.slots().last().unwrap().1, Slot::NewStep, "with nothing left to do it asks again");
    assert!(e.whole().is_err());
}

/// Another start keeps whom it is about; one by the clock has nobody to invite, and says so.
#[test]
fn another_start_keeps_who() {
    let kira = Who::People { people: vec![Person::new(KIRA, "Kira")] };
    let mut e = Editor::of(1, Rect::NOTHING, Flow::new(Start::Friend { who: kira.clone(), when: When::Online, contains: None }, vec![Step::Invite]), None, None);
    e.act(Do::Start(Start::InviteRequest { who: Who::Anyone }), 0.0);
    assert_eq!(e.flow.start, Start::InviteRequest { who: kira });
    assert!(e.soon.is_none(), "it does something already: nothing opens by itself");
    e.act(Do::Start(Start::At { minute: 600, days: vec![] }), 0.0);
    assert_eq!(e.whole(), Err("An invite needs a friend to start it"));
    assert!(!step_choices(&e.flow.start, false).iter().any(|(_, s)| *s == Step::Invite), "and an invite is not offered");
}

/// Times as people write them.
#[test]
fn times_are_read() {
    let all = [("23:00", 1380), ("23.05", 1385), ("2300", 1380), ("930", 570), ("9", 540), ("23 h", 1380), ("7h15", 435), ("9 pm", 1260), ("12 am", 0), ("12:30pm", 750), (" 0:00 ", 0)];
    for (text, minute) in all {
        assert_eq!(read_time(text), Some(minute), "{text}");
    }
    for text in ["", "24:00", "12:60", "13 pm", "abc", "1:2:3", "12345", "0 am"] {
        assert_eq!(read_time(text), None, "{text}");
    }
}

/// Each block's line holds its values as pills in every language, whatever their order there.
#[test]
fn every_block_shows_its_values_in_every_language() {
    let states = [When::Online, When::Offline, When::JoinMe, When::Any, When::InWorld, When::Public, When::WithMe];
    let mut starts: Vec<(Start, usize)> = states.iter().map(|w| (Start::Friend { who: Who::Anyone, when: *w, contains: None }, if matches!(w, When::JoinMe | When::Any) { 2 } else { 1 })).collect();
    starts.push((Start::Friend { who: Who::Anyone, when: When::Any, contains: Some("gaming".into()) }, 2));
    starts.push((Start::Friend { who: Who::Anyone, when: When::Busy, contains: Some("gaming".into()) }, 3));
    starts.push((Start::InviteRequest { who: Who::Favourites }, 1));
    starts.push((Start::At { minute: 60, days: vec![] }, 1));
    starts.push((Start::At { minute: 60, days: vec![0, 2] }, 2));
    starts.push((Start::Every { minutes: 5 }, 1));
    starts.push((Start::Someone { who: Who::Everyone, comes: true }, 1));
    starts.push((Start::Someone { who: Who::Everyone, comes: false }, 1));
    starts.push((Start::Invited { who: Who::Favourites }, 1));
    starts.push((Start::MyStatus { to: None }, 1));
    starts.push((Start::MyStatus { to: Some(Status::Busy) }, 1));
    starts.push((Start::World, 2));
    starts.push((Start::Into { worlds: vec![Person::new("wrld_1", "The Great Pug")], access: vec![] }, 2));
    starts.push((Start::Into { worlds: vec![], access: vec![flows::ACCESS[0]] }, 2));
    starts.push((Start::Press, 0));
    // Every one felt; what can change is a pill to press, and only what has nothing to choose has none.
    for (_, start, _) in feel_fields::starts() {
        let n = match &start { Start::Frames(_) | Start::Ping(_) => 2, Start::Dropped => 0, _ => 1 };
        starts.push((start, n));
    }
    starts.push((Start::Pose { pose: Pose::One { pose: "sit_crossed".into() } }, 1));
    starts.push((Start::Said { phrases: vec!["lights off".into(), "good night".into()], while_muted: false, without_vrchat: false }, 1));
    let values = |bits: &[Bit]| bits.iter().filter(|b| matches!(b, Bit::Value(..))).count();
    let words = |bits: &[Bit]| bits.iter().all(|b| matches!(b, Bit::Value(..)) || matches!(b, Bit::Words(w) if !w.contains(|c: char| c.is_control() || c == '{')));
    for language in std::iter::once(orbiters_i18n::Language::En).chain(orbiters_i18n::Language::TRANSLATED) {
        orbiters_i18n::in_language(language, || {
            for (start, n) in &starts {
                let bits = start_bits(start);
                assert_eq!(values(&bits), *n, "{language:?} {start:?}");
                assert!(words(&bits), "{language:?} {start:?}");
            }
            for (_, check) in check_choices(&Start::Invited { who: Who::Anyone }) {
                let bits = check_bits(&check);
                assert!(words(&bits), "{language:?} {check:?}");
                assert!(bits.iter().all(|b| !matches!(b, Bit::Value(_, v) if v.is_empty())), "{language:?} {check:?}: a value with nothing in it");
                assert_eq!(values(&bits) > 0, check != Check::Clock(Clock::Playing), "{language:?} {check:?}");
            }
            // A group's name is a pill: the quotes around it in a sentence are not left beside it.
            let group = Check::More(More::Favourite { group: Some(Person::new("group_0", "Crew")), not: false });
            let bits = check_bits(&group);
            assert!(bits.iter().all(|b| !matches!(b, Bit::Words(w) if w.contains(|c| "“”„«»「」『』‘’".contains(c)))), "{language:?}");
        });
    }
}

/// A block's line stands by itself: a capital first, the sentence above as it was.
#[test]
fn a_block_s_line_starts_with_a_capital() {
    let first = |bits: Vec<Bit>| match bits.into_iter().next() { Some(Bit::Words(w) | Bit::Value(_, w)) => w, None => String::new() };
    assert_eq!(first(check_bits(&Check::There(Condition::MyStatus { any_of: vec![Status::Busy] }))).trim(), "My status is");
    assert_eq!(first(start_bits(&Start::MyStatus { to: None })).trim(), "My status changes to");
    let kinds = Check::More(More::Access { any_of: vec![flows::ACCESS[0], flows::ACCESS[1]] });
    assert_eq!(flows::plain(&kinds.says()), "the instance is Public or Friends+");
}

/// What stands in a group stands together, and what a start brings can be written into a text.
#[test]
fn the_choices_stand_by_their_groups() {
    let together = |groups: Vec<&'static str>| {
        let mut seen: Vec<&str> = Vec::new();
        groups.windows(2).all(|w| w[0] == w[1] || { seen.push(w[0]); !seen.contains(&w[1]) })
    };
    assert!(together(start_choices(&Who::Favourites, true).iter().map(|(c, _)| c.group).collect()));
    assert!(together(check_choices(&Start::Press).iter().map(|(c, _)| c.group).collect()));
    let starts = start_choices(&Who::Favourites, false);
    assert_eq!(starts.iter().filter(|(_, s)| s.feel().is_some()).count(), feel_fields::starts().len());
    let line = |bits: Vec<Bit>| bits.into_iter().map(|b| match b { Bit::Words(w) | Bit::Value(_, w) => w }).collect::<String>();
    let frames = Start::of_feel(orbiters_n4n0_core::senses::Feel::LOW);
    assert_eq!(line(start_bits(&frames)), "VRChat runs under 15 frames a second for 10 s");
    assert_eq!(line(start_bits(&Start::Pose { pose: Pose::Any { does: Does::Sit } })), "My avatar sits down, by its menu");
}

/// "Anyone" is said of who comes and goes where the person is; with another start it is any friend. What the person starts themselves
/// has no end and no pause.
#[test]
fn anyone_only_where_the_person_is() {
    let mut e = Editor::blank(1, Rect::NOTHING, Who::Anyone);
    e.act(Do::Start(Start::Someone { who: Who::Anyone, comes: false }), 0.0);
    *e.flow.start.who_mut().unwrap() = Who::Everyone;
    e.act(Do::Start(Start::Someone { who: Who::Everyone, comes: true }), 0.0);
    assert_eq!(e.flow.start.who(), Some(&Who::Everyone));
    assert!(!step_choices(&e.flow.start, false).iter().any(|(_, s)| *s == Step::Invite), "they are here already");
    e.act(Do::Start(Start::Invited { who: Who::Anyone }), 0.0);
    assert_eq!(e.flow.start.who(), Some(&Who::Anyone));
    (e.flow.once, e.flow.rest) = (true, 300);
    e.act(Do::Start(Start::Press), 0.0);
    assert_eq!((e.flow.once, e.flow.until, e.flow.rest), (false, None, 0));
}

/// A check about who starts a flow is offered where someone does, and each choice is a check of its own kind.
#[test]
fn checks_about_a_friend_need_one() {
    let of_them = |s: &Start| check_choices(s).iter().filter(|(_, c)| c.of_them()).count();
    assert_eq!(of_them(&Start::World), 0);
    assert_eq!(of_them(&Start::InviteRequest { who: Who::Anyone }), 5);
    assert_eq!(of_them(&Start::Someone { who: Who::Everyone, comes: true }), 4, "that they are here is what started it");
    let all = check_choices(&Start::InviteRequest { who: Who::Anyone });
    for (i, (_, a)) in all.iter().enumerate() {
        assert_eq!(all.iter().filter(|(_, b)| same_check(a, b)).count(), 1, "{i} {a:?}");
    }
}

/// "Or if" joins a check to the one before and stays when its kind changes; the first is joined to nothing.
#[test]
fn a_check_is_joined_by_or() {
    let mut e = Editor::blank(1, Rect::NOTHING, Who::Anyone);
    e.act(Do::Start(Start::World), 0.0);
    e.act(Do::Step(e.blank, Step::Tell { text: String::new() }), 0.0);
    for check in [Check::Clock(Clock::Playing), Check::Clock(Clock::Days { days: vec![5] })] {
        e.act(Do::Add(Add::Check), 0.0);
        let (_, key) = e.adding.unwrap();
        e.act(Do::Check(key, check), 0.0);
    }
    e.act(Do::Join(0), 0.0);
    e.act(Do::Join(1), 0.0);
    assert_eq!(e.flow.only_if.iter().map(Check::is_or).collect::<Vec<_>>(), [false, true]);
    e.act(Do::Check(e.checks[1], Check::More(More::Switch { name: "Party".into(), on: true })), 0.0);
    assert!(e.flow.only_if[1].is_or() && e.whole().is_ok());
    e.act(Do::Remove(e.checks[0]), 0.0);
    assert_eq!(e.flow.only_if.iter().map(Check::is_or).collect::<Vec<_>>(), [false]);
}

/// "Otherwise" is there once there is a check, with steps of its own that move and go by themselves.
#[test]
fn what_it_does_otherwise() {
    let mut e = Editor::blank(1, Rect::NOTHING, Who::Anyone);
    e.act(Do::Start(Start::Press), 0.0);
    e.act(Do::Step(e.blank, Step::Tell { text: String::new() }), 0.0);
    assert!(!e.slots().iter().any(|s| s.1 == Slot::AddElse), "otherwise than what?");
    e.act(Do::Add(Add::Check), 0.0);
    let (_, key) = e.adding.unwrap();
    e.act(Do::Check(key, Check::Clock(Clock::Playing)), 0.0);
    assert_eq!(e.slots().last().unwrap().1, Slot::AddElse);
    for step in [Step::Sound { sound: Sound::Boop }, Step::Picture] {
        e.act(Do::Add(Add::Else), 0.0);
        let (_, key) = e.adding.unwrap();
        e.act(Do::Step(key, step), 0.0);
    }
    e.act(Do::MoveElse(0, true), 0.0);
    assert_eq!(e.flow.otherwise, [Step::Picture, Step::Sound { sound: Sound::Boop }]);
    assert_eq!((e.flow.steps.len(), e.whole()), (1, Ok(())));
    e.act(Do::Remove(e.elses[0]), 0.0);
    assert_eq!(e.flow.otherwise, [Step::Sound { sound: Sound::Boop }]);
}

#[test]
fn numbers_as_people_write_them() {
    assert_eq!(["0.5", "0,5", " 12 ", "-1", "999", "x", ""].map(|t| read_number(t, PARAMETER_MOST)), [Some(500), Some(500), Some(12_000), Some(-1_000), Some(255_000), None, None]);
}

#[test]
fn a_worlds_link_names_it() {
    let id = "wrld_00000000-0000-4000-8000-000000000001";
    for words in [id.to_string(), format!("https://vrchat.com/home/world/{id}/info"), format!(" https://vrchat.com/home/launch?worldId={id}&instanceId=12345~region(eu) ")] {
        assert_eq!(super::world_in(&words), Some(id), "{words}");
    }
    for words in ["", "wrld_", "wrld_00000000", "The wrld_ Pug", "https://vrchat.com/home/user/usr_00000000-0000-4000-8000-000000000001"] {
        assert_eq!(super::world_in(words), None, "{words}");
    }
}
