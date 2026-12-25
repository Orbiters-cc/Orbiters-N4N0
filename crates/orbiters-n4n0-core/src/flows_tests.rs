use super::*;
use crate::automations::Room;
use orbiters_core::launcher::{InstanceAccess, Place};

const ME: &str = "usr_00000000-0000-4000-8000-0000000000aa";
const OTHER: &str = "usr_00000000-0000-4000-8000-0000000000ab";
const KIRA: &str = "usr_00000000-0000-4000-8000-0000000000b1";
const MOSS: &str = "usr_00000000-0000-4000-8000-0000000000b2";
const PIP: &str = "usr_00000000-0000-4000-8000-0000000000b3";

fn person(id: &str) -> Person {
    Person::new(id, match id { KIRA => "Kira", MOSS => "Moss", _ => "Pip" })
}

fn friend(id: &str, presence: Presence) -> Friend {
    Friend { id: id.into(), name: person(id).name, status: Status::Active, presence, whereabouts: Whereabouts::Private, ..Default::default() }
}

fn flow(id: u64, start: Start, steps: Vec<Step>) -> Flow {
    Flow { id, account: ME.into(), on: true, ..Flow::new(start, steps) }
}

fn tell() -> Vec<Step> {
    vec![Step::Tell { text: String::new() }]
}

fn comes(who: Who, when: When) -> Start {
    Start::Friend { who, when, contains: None }
}

fn only(ids: &[&str]) -> Who {
    Who::People { people: ids.iter().map(|i| person(i)).collect() }
}

fn engine() -> Engine {
    let mut e = Engine::default();
    e.account(Some(ME));
    e
}

fn started(runs: &[Run]) -> Vec<(u64, Vec<&str>)> {
    runs.iter().map(|r| (r.flow, r.people.iter().map(|p| p.name.as_str()).collect())).collect()
}

/// Middle Europe in 2027: one hour ahead of UTC, two from 28 March 01:00 UTC to 31 October 01:00 UTC.
fn europe(at: i64) -> i64 {
    if (1_806_195_600..1_824_944_400).contains(&at) { 7_200 } else { 3_600 }
}

fn utc(_: i64) -> i64 {
    0
}

/// The first look tells nothing, a friend coming online starts the flows in their order and once, people who come together
/// start one run together, and only the flows that name them run.
#[test]
fn a_friend_coming_online_starts_the_flows_in_order_once() {
    use Presence::{InGame, Offline};
    let flows = [flow(1, comes(only(&[KIRA]), When::Online), tell()), flow(2, comes(Who::Anyone, When::Online), tell()), flow(3, comes(Who::Favourites, When::Online), tell())];
    let mut e = engine();
    let mut moss = friend(MOSS, Offline);
    moss.favourite_groups = vec!["group_0".into()];
    assert!(e.look(&flows, &[friend(KIRA, Offline), moss.clone()], None, 100).is_empty(), "the first look only takes note");
    moss.presence = InGame;
    let now = [friend(KIRA, InGame), moss];
    assert_eq!(started(&e.look(&flows, &now, None, 200)), [(1, vec!["Kira"]), (2, vec!["Kira", "Moss"]), (3, vec!["Moss"])]);
    assert!(e.look(&flows, &now, None, 201).is_empty(), "the same list again starts nothing");
}

/// Somebody seen for the first time (a new friend, a list still being read) is no news.
#[test]
fn a_friend_first_seen_is_no_news() {
    let flows = [flow(1, comes(Who::Anyone, When::Online), tell())];
    let mut e = engine();
    e.look(&flows, &[friend(KIRA, Presence::InGame)], None, 100);
    assert!(e.look(&flows, &[friend(KIRA, Presence::InGame), friend(MOSS, Presence::InGame)], None, 110).is_empty());
}

/// The connection down for a few minutes: what changed meanwhile is told. For longer, or over a sleep: it starts afresh.
#[test]
fn what_changed_during_a_long_absence_is_not_told_as_news() {
    let flows = [flow(1, comes(Who::Anyone, When::Online), tell())];
    let (off, on) = ([friend(KIRA, Presence::Offline)], [friend(KIRA, Presence::InGame)]);
    let mut e = engine();
    e.look(&flows, &off, None, 0);
    e.away(100);
    assert_eq!(e.look(&flows, &on, None, 100 + LATE_S).len(), 1);
    let mut e = engine();
    e.look(&flows, &off, None, 0);
    e.away(100);
    e.away(500);
    assert!(e.look(&flows, &on, None, 101 + LATE_S).is_empty(), "since the first moment it was gone");
    let _ = e.look(&flows, &off, None, 2_000);
    assert_eq!(e.look(&flows, &on, None, 2_010).len(), 1, "and it goes on from there");
}

/// Two accounts: another one's flows never run, and changing account takes its list as a first look.
#[test]
fn each_account_runs_its_own_flows() {
    let mut theirs = flow(2, comes(Who::Anyone, When::Online), tell());
    theirs.account = OTHER.into();
    let flows = [flow(1, comes(Who::Anyone, When::Online), tell()), theirs];
    let (off, on) = ([friend(KIRA, Presence::Offline)], [friend(KIRA, Presence::InGame)]);
    let mut e = engine();
    e.look(&flows, &off, None, 0);
    assert_eq!(started(&e.look(&flows, &on, None, 10)), [(1, vec!["Kira"])]);
    e.account(Some(OTHER));
    assert!(e.look(&flows, &on, None, 20).is_empty());
    e.look(&flows, &off, None, 30);
    assert_eq!(started(&e.look(&flows, &on, None, 40)), [(2, vec!["Kira"])]);
    e.account(None);
    assert!(e.at_rest() && e.look(&flows, &on, None, 50).is_empty() && e.request(&flows, "not_1", &person(KIRA), false, 50).is_empty(), "signed out: nothing");
}

/// "Joins my instance" is the friend's move, not the person's own; "changes status" is any new status while online.
#[test]
fn joining_my_instance_is_the_friends_own_move() {
    let place = |i: &str| Whereabouts::World(Place { world_id: "wrld_a".into(), instance_id: i.into(), access: InstanceAccess::Public, world_name: String::new(), world_picture: String::new(), region: String::new() });
    let at = |i: &str| [Friend { whereabouts: place(i), ..friend(KIRA, Presence::InGame) }];
    let flows = [flow(1, comes(Who::Anyone, When::WithMe), tell())];
    let mut e = engine();
    e.look(&flows, &at("1"), Some("wrld_a:2"), 0);
    assert_eq!(e.look(&flows, &at("2"), Some("wrld_a:2"), 10).len(), 1);
    e.look(&flows, &at("3"), Some("wrld_a:2"), 20);
    assert!(e.look(&flows, &at("3"), Some("wrld_a:3"), 30).is_empty(), "I went to them");
    let flows = [flow(1, comes(Who::Anyone, When::Any), tell())];
    let mut e = engine();
    let blue = Friend { status: Status::JoinMe, ..friend(KIRA, Presence::InGame) };
    e.look(&flows, &[friend(KIRA, Presence::InGame)], None, 0);
    assert_eq!(e.look(&flows, std::slice::from_ref(&blue), None, 10).len(), 1);
    e.look(&flows, &[friend(KIRA, Presence::Offline)], None, 20);
    assert!(e.look(&flows, &[blue], None, 30).is_empty(), "coming online is not a change of status");
}

/// A status text coming to hold the words, with a state too when one is chosen.
#[test]
fn a_status_text_starts_a_flow_when_it_comes_to_hold_the_words() {
    let flows = [flow(1, Start::Friend { who: Who::Anyone, when: When::Any, contains: Some("karaoke".into()) }, tell())];
    let says = |t: &str| [Friend { status_text: t.into(), ..friend(KIRA, Presence::InGame) }];
    let mut e = engine();
    e.look(&flows, &says("hello"), None, 0);
    assert_eq!(e.look(&flows, &says("Karaoke tonight"), None, 10).len(), 1);
    assert!(e.look(&flows, &says("karaoke now!"), None, 20).is_empty(), "it held them already");
}

/// No friend flow on: nothing is kept of anyone, and no moment is waited for.
#[test]
fn nothing_is_kept_at_rest() {
    let mut off = flow(1, comes(Who::Anyone, When::Online), tell());
    off.on = false;
    let mut e = engine();
    e.look(&[flow(1, comes(Who::Anyone, When::Online), tell())], &[friend(KIRA, Presence::InGame)], Some("wrld_a:1"), 0);
    assert!(!e.at_rest());
    e.look(std::slice::from_ref(&off), &[friend(KIRA, Presence::InGame)], Some("wrld_a:1"), 1);
    e.clock(std::slice::from_ref(&off), 1, &utc);
    assert!(e.at_rest());
    assert_eq!(e.next(&[off], 1, &utc), None);
}

/// Friends flooding in never stop a flow; the same friend over and over (a loop) does, at its 31st run in a minute.
#[test]
fn a_flow_that_runs_in_circles_stops_itself() {
    let run = |id: &str, at: i64| Run { flow: 1, at, people: vec![person(id)], cause: Cause::Friend { when: When::Online, contains: None } };
    let mut e = engine();
    for i in 0..200 {
        assert_eq!(e.admit(&run(&format!("usr_{i}"), 10)), Admit::Go);
    }
    let answers: Vec<Admit> = (0..32).map(|i| e.admit(&run(KIRA, 20 + i))).collect();
    assert_eq!(answers.iter().position(|a| *a == Admit::Stop), Some(31), "the first is news, thirty more go, then it stops");
    let mut e = engine();
    assert!((0..100).all(|i| e.admit(&run(KIRA, i * 10)) == Admit::Go), "every ten seconds is no circle");
}

/// The same friend flickering within two seconds starts a flow once.
#[test]
fn a_flicker_starts_a_flow_once() {
    let flows = [flow(1, comes(Who::Anyone, When::Online), tell())];
    let (off, on) = ([friend(KIRA, Presence::Offline)], [friend(KIRA, Presence::InGame)]);
    let mut e = engine();
    e.look(&flows, &off, None, 0);
    let first = e.look(&flows, &on, None, 10);
    e.admit(&first[0]);
    e.look(&flows, &off, None, 11);
    assert!(e.look(&flows, &on, None, 11).is_empty());
    e.look(&flows, &off, None, 12);
    assert_eq!(e.look(&flows, &on, None, 13).len(), 1);
}

/// All flows together ask VRChat twenty things in ten minutes at most, whatever the account.
#[test]
fn vrchat_is_asked_twenty_things_in_ten_minutes_at_most() {
    let mut e = engine();
    assert_eq!((0..30).filter(|i| e.may_ask_vrchat(*i)).count(), REQUESTS_MOST);
    e.account(Some(OTHER));
    assert!(!e.may_ask_vrchat(40), "changing account is no way around it");
    assert!(e.may_ask_vrchat(REQUESTS_WITHIN_S));
}

fn at(minute: u16, days: &[u8]) -> Start {
    Start::At { minute, days: days.to_vec() }
}

/// A time runs when it comes, once; a computer that slept past it by up to ten minutes still runs it, later it is written
/// down as missed and not made up; the next one is the next day's.
#[test]
fn a_time_runs_once_and_one_slept_through_is_only_written_down() {
    let day = 20_000 * DAY_S;
    let nine = day + 9 * 3600;
    let flows = [flow(1, at(9 * 60, &[]), tell())];
    let mut e = engine();
    assert_eq!(e.clock(&flows, nine - 5, &utc), (vec![], vec![]), "the first look only takes note");
    assert_eq!(e.next(&flows, nine - 5, &utc), Some(nine));
    let (runs, missed) = e.clock(&flows, nine, &utc);
    assert_eq!((runs.len(), missed.len()), (1, 0));
    assert_eq!(e.clock(&flows, nine + 1, &utc), (vec![], vec![]), "once");
    assert_eq!(e.next(&flows, nine + 1, &utc), Some(nine + DAY_S));
    let (runs, _) = e.clock(&flows, nine + DAY_S + LATE_S, &utc);
    assert_eq!(runs.len(), 1, "ten minutes late");
    // Slept two days and an hour: only the last one is said.
    let (runs, missed) = e.clock(&flows, nine + 3 * DAY_S + 3600, &utc);
    assert_eq!((runs, missed), (vec![], vec![(1, nine + 3 * DAY_S)]));
}

/// The clock set forward past a time by hours: missed, not run. Set back: nothing runs for it, and the time comes again.
#[test]
fn setting_the_clock_makes_nothing_up() {
    let nine = 20_000 * DAY_S + 9 * 3600;
    let flows = [flow(1, at(9 * 60, &[]), tell())];
    let mut e = engine();
    e.clock(&flows, nine - 60, &utc);
    assert_eq!(e.clock(&flows, nine + 7_200, &utc).1.len(), 1);
    assert_eq!(e.clock(&flows, nine - 30, &utc), (vec![], vec![]), "set back");
    assert_eq!(e.clock(&flows, nine, &utc).0.len(), 1);
}

/// Chosen days only: Friday's time on a Saturday waits six days.
#[test]
fn only_on_the_days_chosen() {
    let monday = 19_996 * DAY_S;
    assert_eq!(local(monday, &utc), (0, 0), "a Monday");
    let s = at(20 * 60, &[4]);
    let friday = monday + 4 * DAY_S + 20 * 3600;
    assert_eq!(s.due(0, monday, &utc), Some((friday - 7 * DAY_S, friday)));
    assert_eq!(s.due(0, friday, &utc), Some((friday, friday + 7 * DAY_S)));
}

/// Summer and winter time: 9:00 stays 9:00; 2:30 in the hour that is skipped runs at 3:30, and in the hour that comes twice
/// runs once.
#[test]
fn summer_and_winter_time() {
    let march = 1_806_195_600; // 2027-03-28 01:00 UTC: 2:00 becomes 3:00.
    let october = 1_824_944_400; // 2027-10-31 01:00 UTC: 3:00 becomes 2:00.
    let nine = at(9 * 60, &[]);
    let (_, next) = nine.due(0, march - 3600, &europe).unwrap();
    assert_eq!((next, local(next, &europe).1), (march + 6 * 3600, 540));
    let (_, next) = nine.due(0, october - 3600, &europe).unwrap();
    assert_eq!((next, local(next, &europe).1), (october + 7 * 3600, 540));
    let half_two = at(150, &[]);
    let (_, next) = half_two.due(0, march - 3600, &europe).unwrap();
    assert_eq!((next, local(next, &europe).1), (march + 1800, 210), "2:30 does not exist: 3:30");
    let flows = [flow(1, half_two, tell())];
    let mut e = engine();
    let mut ran = 0;
    for step in 0..48 {
        ran += e.clock(&flows, october - 6 * 3600 + step * 900, &europe).0.len();
    }
    assert_eq!(ran, 1, "2:30 comes twice that night, the flow runs once");
}

/// Every hour, from when it was turned on; hours slept through are not made up and not listed.
#[test]
fn every_so_often_counts_from_when_it_was_turned_on() {
    let mut f = flow(1, Start::Every { minutes: 60 }, tell());
    f.since = 1_000_000;
    let flows = [f];
    let mut e = engine();
    e.clock(&flows, 1_000_000, &utc);
    assert!(e.clock(&flows, 1_000_001, &utc).0.is_empty(), "not at once");
    assert_eq!(e.next(&flows, 1_000_001, &utc), Some(1_003_600));
    assert_eq!(e.clock(&flows, 1_003_600, &utc).0.len(), 1);
    assert_eq!(e.clock(&flows, 1_003_600 + 5 * 3600 + 1_800, &utc), (vec![], vec![]), "slept five hours");
    // The clock set to before it was turned on: the hours go on.
    assert_eq!(flows[0].start.due(1_000_000, 996_500, &utc), Some((996_400, 1_000_000)));
}

fn moment_at(status: Option<Status>, room: Result<Room, Why>, day: u8, minute: u16) -> Moment {
    Moment { here: Here { now: 1_000, my_status: status, room }, playing: true, day, minute }
}

/// Checks: hours over midnight, days, the game, then the rules' own; what cannot be known never acts, and only an invite needs
/// an instance.
#[test]
fn checks_hold_or_say_why() {
    let with = |c: Vec<Check>, steps: Vec<Step>| Flow { only_if: c, ..flow(1, comes(Who::Anyone, When::Online), steps) };
    let night = with(vec![Check::Clock(Clock::Between { from: 23 * 60, to: 9 * 60 })], tell());
    let m = |minute| moment_at(Some(Status::Active), Err(Why::NoRoom), 0, minute);
    assert_eq!(night.judge(&m(23 * 60)), Verdict::Act);
    assert_eq!(night.judge(&m(8 * 60 + 59)), Verdict::Act);
    assert_eq!(night.judge(&m(9 * 60)), Verdict::No(Why::Hours));
    assert_eq!(with(vec![Check::Clock(Clock::Days { days: vec![5, 6] })], tell()).judge(&m(0)), Verdict::No(Why::Day));
    let playing = with(vec![Check::Clock(Clock::Playing)], tell());
    assert_eq!(playing.judge(&Moment { playing: false, ..m(0) }), Verdict::No(Why::NotPlaying));
    let status = with(vec![Check::There(Condition::MyStatus { any_of: vec![Status::JoinMe] })], tell());
    assert_eq!(status.judge(&m(0)), Verdict::No(Why::Status { is: Status::Active }));
    assert_eq!(status.judge(&moment_at(None, Err(Why::NoRoom), 0, 0)), Verdict::Unknown(Why::StatusUnknown));
    assert_eq!(with(vec![], tell()).judge(&m(0)), Verdict::Act, "telling needs no instance");
    assert_eq!(with(vec![], vec![Step::Invite]).judge(&m(0)), Verdict::Unknown(Why::NoRoom));
    assert_eq!(with(vec![], vec![Step::Invite]).judge(&moment_at(None, Ok(Room::default()), 0, 0)), Verdict::Act);
}

/// Only an invite to someone named who asked goes without asking the person.
#[test]
fn an_invite_asks_unless_someone_named_asked_for_it() {
    let asks = |s: Start| flow(1, s, vec![Step::Invite]).asks(&Step::Invite);
    assert!(!asks(Start::InviteRequest { who: only(&[KIRA]) }));
    assert!(asks(Start::InviteRequest { who: Who::Favourites }));
    assert!(asks(Start::InviteRequest { who: Who::Anyone }));
    assert!(asks(comes(only(&[KIRA]), When::Online)));
    assert!(!flow(1, comes(Who::Anyone, When::Online), tell()).asks(&Step::Tell { text: String::new() }));
}

/// A rule and a friend alert shown as flows are the same rule and alert again when nothing they cannot hold was added; what
/// they cannot hold makes them flows of their own.
#[test]
fn rules_and_alerts_come_back_as_they_were() {
    let rule = Rule { id: 7, account: ME.into(), trigger: Trigger::InviteRequest { from: vec![person(KIRA), person(MOSS)] }, conditions: vec![Condition::FewerThan { players: 12 }], act: Default::default(), until: Some(9_000), by: SetBy::Assistant, made_at: 5, paused: true, last_acted: Some(6), acted: 3 };
    let f = Flow::of_rule(&rule);
    assert_eq!(Rule { last_acted: rule.last_acted, acted: rule.acted, ..f.to_rule().unwrap() }, rule);
    assert_eq!((f.on, f.ran, f.asks(&Step::Invite)), (false, 3, false));
    let mut more = f.clone();
    more.steps.push(Step::Tell { text: String::new() });
    assert_eq!(more.to_rule(), None);
    let mut night = f;
    night.only_if.push(Check::Clock(Clock::Playing));
    assert_eq!(night.to_rule(), None);

    let watch = Watch { id: 4, account: ME.into(), friend: KIRA.into(), name: "Kira".into(), when: When::JoinMe, every: false, made_at: 3, armed: false, fired: 2, contains: Some("gaming".into()), on: true, by: SetBy::Me };
    let f = Flow::of_watch(&watch);
    assert_eq!(f.to_watch(), Some((KIRA.to_string(), When::JoinMe, Some("gaming".to_string()), false)));
    let mut two = f.clone();
    *two.start.who_mut().unwrap() = only(&[KIRA, MOSS]);
    assert_eq!(two.to_watch(), None);
    let mut own = f;
    own.steps = vec![Step::Tell { text: "Kira!".into() }];
    assert_eq!(own.to_watch(), None);
}

/// Written and read back whole; one of a newer program is kept aside with its name, never read as something else.
#[test]
fn flows_are_kept_as_json_and_a_newer_ones_are_left_alone() {
    let mut f = flow(3, Start::InviteRequest { who: only(&[KIRA]) }, vec![Step::Invite, Step::Sound { sound: Sound::Boop }, Step::Status { status: Status::Busy }]);
    f.only_if = vec![Check::There(Condition::Present { people: vec![person(MOSS)] }), Check::Clock(Clock::Between { from: 1, to: 2 }), Check::Clock(Clock::Playing)];
    let json = serde_json::to_string(&f).unwrap();
    let newer = r#"{"kind":2,"id":4,"account":"x","name":"Lights","start":{"on":"osc"},"steps":[]}"#;
    let step = r#"{"id":5,"account":"x","name":"Hat","start":{"on":"every","minutes":5},"steps":[{"do":"wear"}],"on":true}"#;
    let (known, kept) = read(&[(3, json), (4, newer.into()), (5, step.into())]);
    assert_eq!(known, [f]);
    assert_eq!(kept, [(4, "Lights".to_string()), (5, "Hat".to_string())]);
}

/// What is told: the person's words with their blanks filled, or what happened, for one friend, two or many.
#[test]
fn what_is_told_names_everyone_and_then_counts() {
    let run = |ids: &[&str]| Run { flow: 1, at: 0, people: ids.iter().map(|i| person(i)).collect(), cause: Cause::Friend { when: When::Online, contains: None } };
    assert_eq!(Flow::told("", &run(&[KIRA]), "9:00"), "Kira is in the game");
    assert_eq!(Flow::told("", &run(&[KIRA, MOSS]), "9:00"), "Kira and Moss are in the game");
    assert_eq!(Flow::told(" {friend} at {time} ", &run(&[KIRA, MOSS, PIP]), "9:00"), "Kira, Moss and Pip at 9:00");
    assert_eq!(Flow::told("", &run(&[KIRA, MOSS, PIP, ME]), "9:00"), "Kira, Moss and 2 others are in the game");
    assert_eq!(Flow::told("", &Run { flow: 1, at: 0, people: vec![], cause: Cause::Time { due: 0 } }, "9:00"), "It is 9:00");
}

/// The sentence, its values marked for the page.
#[test]
fn a_flow_reads_as_a_sentence() {
    let mut f = flow(1, comes(only(&[KIRA, MOSS]), When::Online), vec![Step::Tell { text: String::new() }, Step::Invite]);
    assert_eq!(plain(&f.sentence()), "When Kira or Moss comes online, tell me in VR, then invite them here");
    assert_eq!(pieces(&f.sentence())[1], ("Kira or Moss".to_string(), true));
    f.only_if = vec![Check::There(Condition::MyStatus { any_of: vec![Status::JoinMe] }), Check::There(Condition::FewerThan { players: 12 })];
    assert_eq!(plain(&f.checks_say().unwrap()), "Only if my status is Join me and fewer than 12 people are here");
    assert_eq!(plain(&at(23 * 60, &[]).says()), "Every day at 23:00");
    assert_eq!(plain(&at(9 * 60 + 5, &[0, 1, 2, 3, 4]).says()), "Monday to Friday at 9:05");
    assert_eq!(plain(&Start::Every { minutes: 120 }.says()), "Every 2 hours");
    assert_eq!(plain(&Start::Every { minutes: 45 }.says()), "Every 45 minutes");
}

/// What cannot run is refused with what is missing.
#[test]
fn a_flow_that_cannot_run_is_not_kept() {
    let ok = flow(1, comes(Who::Anyone, When::Online), tell());
    assert_eq!(ok.valid(), Ok(()));
    let bad = [
        Flow { steps: vec![], ..ok.clone() },
        Flow { start: comes(only(&[]), When::Online), ..ok.clone() },
        Flow { start: Start::Friend { who: Who::Anyone, when: When::Any, contains: Some("  ".into()) }, ..ok.clone() },
        Flow { start: Start::Every { minutes: 0 }, ..ok.clone() },
        Flow { start: at(1440, &[]), ..ok.clone() },
        Flow { start: at(5, &[]), steps: vec![Step::Invite], ..ok.clone() },
        Flow { only_if: vec![Check::Clock(Clock::Between { from: 5, to: 5 })], ..ok.clone() },
        Flow { only_if: vec![Check::There(Condition::MyStatus { any_of: vec![] })], ..ok.clone() },
        Flow { steps: vec![Step::Tell { text: "x".repeat(TEXT_MOST + 1) }], ..ok },
    ];
    for f in bad {
        assert!(f.valid().is_err(), "{f:?}");
    }
}
