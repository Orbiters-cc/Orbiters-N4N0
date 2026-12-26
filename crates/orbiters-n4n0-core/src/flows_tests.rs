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
    let run = |id: &str, at: i64| Run::new(1, at, vec![person(id)], Cause::Friend { when: When::Online, contains: None });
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
    Moment { here: Here { now: 1_000, my_status: status, room }, playing: true, day, minute, date: (2027, 1, 1), around: Around::default() }
}

/// Checks: hours over midnight, days, the game, then the rules' own; what cannot be known never acts, and only an invite needs
/// an instance.
#[test]
fn checks_hold_or_say_why() {
    let with = |c: Vec<Check>, steps: Vec<Step>| Flow { only_if: c, ..flow(1, comes(Who::Anyone, When::Online), steps) };
    let night = with(vec![Check::Clock(Clock::Between { from: 23 * 60, to: 9 * 60 })], tell());
    let m = |minute| moment_at(Some(Status::Active), Err(Why::NoRoom), 0, minute);
    assert_eq!(night.judge(&[], &m(23 * 60)).0, Verdict::Act);
    assert_eq!(night.judge(&[], &m(8 * 60 + 59)).0, Verdict::Act);
    assert_eq!(night.judge(&[], &m(9 * 60)).0, Verdict::No(Why::Hours));
    assert_eq!(with(vec![Check::Clock(Clock::Days { days: vec![5, 6] })], tell()).judge(&[], &m(0)).0, Verdict::No(Why::Day));
    let playing = with(vec![Check::Clock(Clock::Playing)], tell());
    assert_eq!(playing.judge(&[], &Moment { playing: false, ..m(0) }).0, Verdict::No(Why::NotPlaying));
    let status = with(vec![Check::There(Condition::MyStatus { any_of: vec![Status::JoinMe] })], tell());
    assert_eq!(status.judge(&[], &m(0)).0, Verdict::No(Why::Status { is: Status::Active }));
    assert_eq!(status.judge(&[], &moment_at(None, Err(Why::NoRoom), 0, 0)).0, Verdict::Unknown(Why::StatusUnknown));
    assert_eq!(with(vec![], tell()).judge(&[], &m(0)).0, Verdict::Act, "telling needs no instance");
    assert_eq!(with(vec![], vec![Step::Invite]).judge(&[], &m(0)).0, Verdict::Unknown(Why::NoRoom));
    assert_eq!(with(vec![], vec![Step::Invite]).judge(&[], &moment_at(None, Ok(Room::default()), 0, 0)).0, Verdict::Act);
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
    let newer = r#"{"kind":3,"id":4,"account":"x","name":"Lights","start":{"on":"osc"},"steps":[]}"#;
    let step = r#"{"id":5,"account":"x","name":"Hat","start":{"on":"every","minutes":5},"steps":[{"do":"wear"}],"on":true}"#;
    let (known, kept) = read(&[(3, json), (4, newer.into()), (5, step.into())]);
    assert_eq!(known, [f]);
    assert_eq!(kept, [(4, "Lights".to_string()), (5, "Hat".to_string())]);
}

fn at_nine() -> Facts {
    Facts { time: "9:00".into(), ..Facts::default() }
}

/// What is told: the person's words with their blanks filled, or what happened, for one friend, two or many.
#[test]
fn what_is_told_names_everyone_and_then_counts() {
    let run = |ids: &[&str]| Run::new(1, 0, ids.iter().map(|i| person(i)).collect(), Cause::Friend { when: When::Online, contains: None });
    assert_eq!(Flow::told("", &run(&[KIRA]), &at_nine()), "Kira is in the game");
    assert_eq!(Flow::told("", &run(&[KIRA, MOSS]), &at_nine()), "Kira and Moss are in the game");
    assert_eq!(Flow::told(" {friend} at {time} ", &run(&[KIRA, MOSS, PIP]), &at_nine()), "Kira, Moss and Pip at 9:00");
    assert_eq!(Flow::told("", &run(&[KIRA, MOSS, PIP, ME]), &at_nine()), "Kira, Moss and 2 others are in the game");
    assert_eq!(Flow::told("", &Run::new(1, 0, vec![], Cause::Time { due: 0 }), &at_nine()), "It is 9:00");
}

/// The sentence, its values marked for the page.
#[test]
fn a_flow_reads_as_a_sentence() {
    let mut f = flow(1, comes(only(&[KIRA, MOSS]), When::Online), vec![Step::Tell { text: String::new() }, Step::Invite]);
    // A Mac has no VR.
    let tell = if cfg!(target_os = "macos") { "tell me" } else { "tell me in VR" };
    assert_eq!(plain(&f.sentence()), format!("When Kira or Moss comes online, {tell}, then invite them here"));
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

fn spot<'a>(location: &'a str, people: &'a [Person]) -> Option<Spot<'a>> {
    Some(Spot { location, people })
}

/// Kira is a favourite, Moss a friend, Pip nobody's.
fn known(id: &str) -> Option<bool> {
    match id {
        KIRA => Some(true),
        MOSS => Some(false),
        _ => None,
    }
}

fn me() -> Person {
    Person::new(ME, "Me")
}

/// Arriving in another instance starts a flow once: not where the person was when it was turned on, not where the game's log says
/// they were already right after the program started, not a return to the same one.
#[test]
fn arriving_somewhere_else_starts_a_flow() {
    let flows = [flow(1, Start::World, tell())];
    let alone = [me()];
    let mut e = engine();
    assert!(e.room(&flows, spot("wrld_a:1", &alone), &known, 0).is_empty(), "where they were already");
    assert!(e.room(&flows, None, &known, 100).is_empty() && e.room(&flows, spot("wrld_a:1", &alone), &known, 110).is_empty(), "back in the same one");
    assert!(e.room(&flows, None, &known, 200).is_empty());
    let runs = e.room(&flows, spot("wrld_b:1", &alone), &known, 210);
    assert_eq!((runs.len(), &runs[0].cause), (1, &Cause::World));
    assert!(e.room(&flows, spot("wrld_b:1", &alone), &known, 211).is_empty(), "once");
    assert_eq!(e.room(&flows, spot("wrld_b:2", &alone), &known, 300).len(), 1, "another instance of it");
    let mut e = engine();
    e.room(&flows, None, &known, 0);
    assert!(e.room(&flows, spot("wrld_a:1", &alone), &known, FIRST_S - 1).is_empty(), "the log catching up");
    let mut e = engine();
    e.room(&flows, None, &known, 0);
    assert_eq!(e.room(&flows, spot("wrld_a:1", &alone), &known, FIRST_S).len(), 1, "the game was started since");
}

/// Who joins and leaves: those there on arrival join nothing, someone taken out as the person leaves has not left, a flicker is
/// nothing, and each flow gets those it is about.
#[test]
fn joining_and_leaving_the_instance() {
    let someone = |id: u64, who: Who, comes: bool| flow(id, Start::Someone { who, comes }, tell());
    let flows = [someone(1, Who::Favourites, true), someone(2, Who::Anyone, true), someone(3, Who::Everyone, true), someone(4, only(&[MOSS]), false), someone(5, Who::Everyone, false)];
    let (k, m, p) = (person(KIRA), person(MOSS), person(PIP));
    let mut e = engine();
    e.room(&flows, spot("wrld_a:1", &[me()]), &known, 0);
    assert!(e.room(&flows, spot("wrld_a:1", &[me(), m.clone()]), &known, 5).is_empty(), "there already, the game is still naming them");
    let all = [me(), k.clone(), m.clone(), p.clone()];
    let runs = e.room(&flows, spot("wrld_a:1", &all), &known, 60);
    assert_eq!(started(&runs), [(1, vec!["Kira"]), (2, vec!["Kira"]), (3, vec!["Kira", "Pip"])]);
    assert_eq!((e.next_left(), e.left(&flows, &known, 61).len()), (None, 0));
    // Moss and Pip go; Pip is back a second later.
    assert!(e.room(&flows, spot("wrld_a:1", &[me(), k.clone()]), &known, 100).is_empty(), "not said yet");
    assert_eq!(e.next_left(), Some(100 + LEFT_S));
    assert!(e.room(&flows, spot("wrld_a:1", &[me(), k.clone(), p.clone()]), &known, 101).is_empty(), "a flicker does not join");
    assert!(e.left(&flows, &known, 102).is_empty());
    assert_eq!(started(&e.left(&flows, &known, 103)), [(4, vec!["Moss"]), (5, vec!["Moss"])]);
    assert_eq!(e.next_left(), None);
    // The person leaves: the game takes everyone out a moment before.
    e.room(&flows, spot("wrld_a:1", &[me()]), &known, 200);
    e.room(&flows, None, &known, 201);
    assert!(e.next_left().is_none() && e.left(&flows, &known, 300).is_empty(), "nobody left them");
    assert!(e.room(&flows, spot("wrld_b:1", &all), &known, 310).is_empty(), "those already there");
    e.room(&[], spot("wrld_b:1", &all), &known, 320);
    assert!(e.at_rest(), "no flow needs it: nothing is kept");
}

/// The person's own status: any change or one to a certain status, never the first look, nor after a night away. What a flow sets
/// starts others and never itself, and a circle of flows ends.
#[test]
fn a_status_change_starts_flows_and_a_circle_of_them_ends() {
    use Status::{Active, AskMe, Busy, JoinMe};
    let to = |id: u64, to: Option<Status>, sets: Status| flow(id, Start::MyStatus { to }, vec![Step::Status { status: sets }]);
    let flows = [to(1, None, Busy), to(2, Some(AskMe), JoinMe), to(3, Some(JoinMe), AskMe)];
    let ids = |runs: &[Run]| runs.iter().map(|r| r.flow).collect::<Vec<_>>();
    let mut e = engine();
    assert!(e.status(&flows, Some(Active), 0).is_empty(), "the first look only takes note");
    assert!(e.status(&flows, None, 1).is_empty() && e.status(&flows, Some(Active), 2).is_empty());
    let runs = e.status(&flows, Some(AskMe), 10);
    assert_eq!(ids(&runs), [1, 2]);
    // The second sets Join me: the first and the third start, not itself.
    e.makes(&runs[1], Made::Status(JoinMe), 11);
    let next = e.status(&flows, Some(JoinMe), 11);
    assert_eq!((ids(&next), next[0].chain.clone()), (vec![1, 3], vec![2]));
    // The third sets Ask me, which would start the second again: it is in the chain already.
    e.makes(&next[1], Made::Status(AskMe), 12);
    let last = e.status(&flows, Some(AskMe), 12);
    assert_eq!((ids(&last), last[0].chain.clone()), (vec![1], vec![2, 3]));
    e.makes(&last[0], Made::Status(Busy), 13);
    assert!(e.status(&flows, Some(Busy), 13).is_empty(), "three in a row at most");
    // By hand a minute later it is news again.
    assert_eq!(ids(&e.status(&flows, Some(AskMe), 80)), [1, 2]);
    e.away(100);
    assert!(e.status(&flows, Some(Busy), 101 + LATE_S).is_empty(), "changed while it was not followed");
}

/// Who they are, where the person is and what they wear: each check says why, a check of the people keeps those it holds for, and
/// what is not known never acts.
#[test]
fn checks_of_who_and_where() {
    let with = |more: More| Flow { only_if: vec![Check::More(more)], ..flow(1, Start::Someone { who: Who::Everyone, comes: true }, tell()) };
    let world = |id: &str| Person::new(id, "Midnight Rooftop");
    let they = |groups: Option<&[&str]>, status: Option<Status>, text: &str, with_me| They { groups: groups.map(|g| g.iter().map(|g| g.to_string()).collect()), status, text: text.into(), with_me };
    let around = Around {
        world: Some(world("wrld_a")),
        access: Some(InstanceAccess::FriendsPlus),
        avatar: Some(Person::new("avtr_a", "Orbit")),
        them: Some(HashMap::from([(KIRA.to_string(), they(Some(&["group_0"]), Some(Status::JoinMe), "Karaoke now", Some(true))), (MOSS.to_string(), they(Some(&[]), Some(Status::Busy), "", None)), (PIP.to_string(), they(None, None, "", Some(true)))])),
        ..Default::default()
    };
    let m = Moment { around, ..moment_at(None, Err(Why::NoRoom), 0, 0) };
    let all = [person(KIRA), person(MOSS), person(PIP)];
    let who = |more: More| {
        let (verdict, people) = with(more).judge(&all, &m);
        (verdict == Verdict::Act, people.iter().map(|p| p.name.clone()).collect::<Vec<_>>().join(" "))
    };
    let some = |names: &str| (true, names.to_string());
    let group = |id: &str| Some(Person::new(id, "Close friends"));
    assert_eq!(who(More::Friend { not: false }), some("Kira Moss"));
    assert_eq!(who(More::Friend { not: true }), some("Pip"));
    assert_eq!(who(More::Favourite { group: None, not: false }), some("Kira"));
    assert_eq!(who(More::Favourite { group: None, not: true }), some("Moss Pip"));
    assert_eq!(who(More::Favourite { group: group("group_0"), not: false }), some("Kira"));
    assert_eq!(who(More::Favourite { group: group("group_1"), not: false }), (false, String::new()));
    assert_eq!(who(More::Theirs { any_of: vec![Status::JoinMe, Status::Active] }), some("Kira"));
    assert_eq!(who(More::TheirText { contains: " karaoke ".into(), whole: false }), some("Kira"));
    assert_eq!(who(More::WithMe { not: false }), some("Kira Pip"));
    let one = |more: More, p: &str| with(more).judge(&[person(p)], &m).0;
    assert_eq!(one(More::Friend { not: false }, PIP), Verdict::No(Why::NotFriend));
    assert_eq!(one(More::Theirs { any_of: vec![Status::JoinMe] }, MOSS), Verdict::No(Why::TheirStatus { is: Status::Busy }));
    assert_eq!(one(More::Theirs { any_of: vec![Status::JoinMe] }, PIP), Verdict::No(Why::NotFriend), "a stranger's status is not known, and never will be");
    assert_eq!(one(More::WithMe { not: true }, KIRA), Verdict::No(Why::WithMe));
    assert_eq!(one(More::WithMe { not: true }, MOSS), Verdict::Unknown(Why::PeopleUnknown));

    let at = |more: More| with(more).judge(&[], &m).0;
    assert_eq!(at(More::World { worlds: vec![world("wrld_b"), world("wrld_a")], not: false }), Verdict::Act);
    assert_eq!(at(More::World { worlds: vec![world("wrld_a")], not: true }), Verdict::No(Why::World { name: "Midnight Rooftop".into() }));
    assert_eq!(at(More::Avatar { avatars: vec![Person::new("avtr_b", "Rex")], not: false }), Verdict::No(Why::Avatar { name: "Orbit".into() }));
    assert_eq!(at(More::Access { any_of: vec![InstanceAccess::Public] }), Verdict::No(Why::Access { is: InstanceAccess::FriendsPlus }));
    let nothing = moment_at(None, Err(Why::NoRoom), 0, 0);
    for more in [More::World { worlds: vec![world("wrld_a")], not: true }, More::Avatar { avatars: vec![world("avtr_b")], not: true }, More::Access { any_of: ACCESS.to_vec() }, More::Friend { not: true }] {
        let f = with(more.clone());
        assert!(matches!(f.judge(&[person(KIRA)], &nothing).0, Verdict::Unknown(_)), "{more:?}");
    }
    // What does not hold is said before what is not known.
    let mut both = with(More::Avatar { avatars: vec![world("avtr_b")], not: false });
    both.only_if.push(Check::Clock(Clock::Days { days: vec![3] }));
    assert_eq!(both.judge(&[person(KIRA)], &nothing).0, Verdict::No(Why::Day));
}

/// At most once in a while: from its last run, also the one before the program was started again.
#[test]
fn a_flow_keeps_still_between_two_runs() {
    let mut f = Flow { rest: 300, ..flow(1, Start::World, tell()) };
    let mut e = engine();
    assert!(!e.resting(&f, 1_000));
    e.admit(&Run::new(1, 1_000, vec![], Cause::World));
    assert!(e.resting(&f, 1_299) && !e.resting(&f, 1_300));
    f.last = Some(Last { at: 2_000, went: Went::Done });
    assert!(engine().resting(&f, 2_100));
    f.rest = 0;
    assert!(!e.resting(&f, 1_001));
}

/// A flow is written with the first kind that holds it, so that an older program still runs what it knows; what is new is kept aside by
/// one that does not know it. Every value is written, also one left as it was: a later default changes nothing.
#[test]
fn a_flow_says_which_program_it_needs() {
    let old = flow(1, comes(Who::Anyone, When::Online), vec![Step::Tell { text: "{friend} at {time}".into() }]);
    assert_eq!(old.needs(), 1);
    let json = serde_json::to_string(&old).unwrap();
    assert!(json.contains("\"rest\":0") && json.contains("\"kind\":1"), "{json}");
    let press = || flow(1, Start::Press, tell());
    let new = [
        press(),
        flow(1, Start::World, tell()),
        flow(1, Start::Someone { who: Who::Everyone, comes: false }, tell()),
        flow(1, Start::MyStatus { to: Some(Status::Busy) }, tell()),
        flow(1, Start::Invited { who: Who::Anyone }, tell()),
        Flow { rest: 60, ..old.clone() },
        Flow { steps: vec![Step::Tell { text: "{people} here".into() }], ..old.clone() },
        Flow { only_if: vec![Check::More(More::WithMe { not: true })], ..old.clone() },
        Flow { only_if: vec![Check::More(More::Favourite { group: Some(Person::new("group_0", "Close friends")), not: false }), Check::More(More::World { worlds: vec![person("wrld_a")], not: false }), Check::More(More::Access { any_of: ACCESS.to_vec() })], ..old },
    ];
    for f in new {
        assert_eq!(f.needs(), 2, "{f:?}");
        let f = Flow { kind: 2, ..f };
        assert_eq!(read(&[(1, serde_json::to_string(&f).unwrap())]).0, [f]);
    }
}

/// An invite is offered where someone can be asked over, a check about a friend where one starts it.
#[test]
fn what_cannot_be_is_said() {
    let valid = |start: Start, steps: Vec<Step>, checks: Vec<Check>| Flow { only_if: checks, ..flow(1, start, steps) }.valid();
    let left = |who: Who| Start::Someone { who, comes: false };
    assert_eq!(valid(left(Who::Anyone), vec![Step::Invite], vec![]), Ok(()));
    assert!(valid(left(Who::Everyone), vec![Step::Invite], vec![]).is_err());
    assert!(valid(Start::Someone { who: Who::Anyone, comes: true }, vec![Step::Invite], vec![]).is_err(), "they are here");
    assert!(valid(Start::World, vec![Step::Invite], vec![]).is_err());
    assert!(valid(comes(Who::Everyone, When::Online), tell(), vec![]).is_err(), "only a friend is known elsewhere");
    let friend = Check::More(More::Friend { not: false });
    assert!(valid(Start::World, tell(), vec![friend.clone()]).is_err());
    assert_eq!(valid(left(Who::Everyone), tell(), vec![friend]), Ok(()));
    for empty in [More::Theirs { any_of: vec![] }, More::TheirText { contains: " ".into(), whole: false }, More::World { worlds: vec![], not: false }, More::Avatar { avatars: vec![], not: true }, More::Access { any_of: vec![] }] {
        assert!(valid(left(Who::Anyone), tell(), vec![Check::More(empty.clone())]).is_err(), "{empty:?}");
    }
}

/// The new starts' own words, and a text's blanks: filled once, whatever a name or a world is called.
#[test]
fn what_is_told_of_the_new_starts() {
    let run = |ids: &[&str], cause: Cause| Run::new(1, 0, ids.iter().map(|i| person(i)).collect(), cause);
    let facts = Facts { time: "9:00".into(), world: "The {people} Room".into(), people: Some(7), ..Facts::default() };
    let told = |text: &str, r: Run| Flow::told(text, &r, &facts);
    assert_eq!(told("", run(&[], Cause::World)), "You are in The {people} Room");
    assert_eq!(told("", run(&[KIRA], Cause::Room { comes: true })), "Kira is in your instance");
    assert_eq!(told("", run(&[KIRA], Cause::Room { comes: false })), "Kira left your instance");
    assert_eq!(told("", run(&[KIRA, MOSS], Cause::Room { comes: false })), "Kira and Moss left your instance");
    assert_eq!(told("", run(&[], Cause::Status { status: Status::Busy })), "Your status is now Busy");
    assert_eq!(told("", run(&[KIRA], Cause::Invited { id: "not_1".into(), world: "x".into() })), "Kira invites you to The {people} Room");
    assert_eq!(told("{people} in {world}, {friend} {huh}", run(&[KIRA], Cause::Press)), "7 in The {people} Room, Kira {huh}");
    assert_eq!(Flow::told("{people} in {world}", &run(&[], Cause::World), &Facts::default()), "? in a private world");
}

fn at_rest_moment(minute: u16, switches: &[&str]) -> Moment {
    let here = Here { now: i64::from(minute) * 60, my_status: Some(Status::JoinMe), room: Err(Why::NoRoom) };
    let around = Around { switches: switches.iter().map(|s| s.to_string()).collect(), them: Some(HashMap::from([(KIRA.to_string(), They { groups: Some(Vec::new()), status: Some(Status::Active), ..Default::default() })])), ..Default::default() };
    Moment::new(here, false, around, &utc)
}

/// Checks joined by "or" are one: any of them is enough; what follows with "and" must hold besides.
#[test]
fn one_of_several_checks_is_enough() {
    let or = |c: Check| c.joined(true);
    let evening = Check::Clock(Clock::Between { from: 18 * 60, to: 23 * 60 });
    let party = Check::More(More::Switch { name: "Party".into(), on: true });
    let playing = Check::Clock(Clock::Playing);
    let mut f = flow(1, Start::World, tell());
    f.only_if = vec![evening.clone(), or(party.clone())];
    let judged = |f: &Flow, m: &Moment| f.judge(&[], m).0;
    assert_eq!(judged(&f, &at_rest_moment(19 * 60, &[])), Verdict::Act);
    assert_eq!(judged(&f, &at_rest_moment(9 * 60, &["Party"])), Verdict::Act);
    assert_eq!(judged(&f, &at_rest_moment(9 * 60, &[])), Verdict::No(Why::Hours));
    f.only_if.push(playing.clone());
    assert_eq!(judged(&f, &at_rest_moment(19 * 60, &["Party"])), Verdict::No(Why::NotPlaying), "the last one must hold besides");
    // One of them cannot be checked: it might hold, so it is not a no.
    f.only_if = vec![evening, or(Check::There(Condition::MoreThan { players: 3 }))];
    assert!(matches!(judged(&f, &at_rest_moment(9 * 60, &[])), Verdict::Unknown(_)));
    assert_eq!(plain(&f.checks_say().unwrap()), "Only if it is between 18:00 and 23:00 or more than 3 people are here");
}

/// "Or" goes for each of those who start it, and with a check that is not about them holds for everyone.
#[test]
fn one_of_several_checks_for_each_person() {
    let mut f = flow(1, Start::Someone { who: Who::Everyone, comes: true }, tell());
    let people = [person(KIRA), person(MOSS)];
    f.only_if = vec![Check::More(More::Friend { not: false }), Check::More(More::Switch { name: "Party".into(), on: true }).joined(true)];
    assert_eq!(f.judge(&people, &at_rest_moment(0, &[])), (Verdict::Act, vec![person(KIRA)]));
    assert_eq!(f.judge(&people, &at_rest_moment(0, &["Party"])), (Verdict::Act, people.to_vec()));
    let (verdict, all) = f.judge(&[person(MOSS)], &at_rest_moment(0, &[]));
    assert!(matches!(verdict, Verdict::No(_)) && all.is_empty());
}

/// A parameter starts a flow when it comes to what is waited for, once; what an avatar says while it loads starts nothing.
#[test]
fn a_parameter_starts_a_flow_when_it_comes_to_it() {
    let on = |id, name: &str, is| flow(id, Start::Parameter { name: name.into(), is }, tell());
    let flows = [on(1, "Hat", Goes::On), on(2, "Hat", Goes::Off), on(3, "Glow", Goes::Above { than: 500 }), on(4, "Glow", Goes::Changes)];
    let mut e = engine();
    assert!(e.at_rest() && !e.listens_to("Hat"));
    assert!(e.listens(&flows, 100) && e.listens_to("Hat") && !e.listens_to("Tail"));
    assert!(e.parameter(&flows, "Hat", ONE, 101).is_empty(), "how it is, not what changed");
    assert!(e.parameter(&flows, "Hat", ONE, 110).is_empty(), "the same again");
    let ids = |runs: Vec<Run>| runs.iter().map(|r| r.flow).collect::<Vec<_>>();
    assert_eq!(ids(e.parameter(&flows, "Hat", 0, 111)), [2]);
    assert_eq!(ids(e.parameter(&flows, "Hat", ONE, 112)), [1]);
    assert_eq!(ids(e.parameter(&flows, "Glow", 700, 113)), [4], "from which side is not known yet");
    assert_eq!(ids(e.parameter(&flows, "Glow", 300, 114)), [4]);
    assert_eq!(ids(e.parameter(&flows, "Glow", 501, 115)), [3, 4]);
    e.avatar_loads(200);
    assert!(e.parameter(&flows, "Hat", 0, 201).is_empty());
    assert_eq!(ids(e.parameter(&flows, "Hat", ONE, 204)), [1]);
    assert!(!e.listens(&[], 300) && e.at_rest(), "nothing is kept without such a flow");
}

/// What a flow sets starts others, never itself, and a circle of them ends.
#[test]
fn a_parameter_a_flow_sets_starts_others_but_not_itself() {
    let flows = [flow(1, Start::Parameter { name: "Hat".into(), is: Goes::Changes }, vec![Step::Parameter { name: "Hat".into(), to: 0, turn: true }]), flow(2, Start::Parameter { name: "Hat".into(), is: Goes::Off }, tell())];
    let mut e = engine();
    e.listens(&flows, 0);
    let runs = e.parameter(&flows, "Hat", ONE, 10);
    assert_eq!(runs.len(), 1);
    e.makes(&runs[0], Made::Parameter("Hat".into()), 10);
    let next = e.parameter(&flows, "Hat", 0, 10);
    assert_eq!((next.len(), next[0].flow, next[0].chain.clone()), (1, 2, vec![1]));
}

/// Flows with waits, switches, the avatar, "or" and "otherwise" are for this program; each is checked before it is kept.
#[test]
fn what_the_third_program_adds() {
    let ok = |steps: Vec<Step>| { let f = flow(1, Start::Press, steps); (f.needs(), f.valid().is_ok()) };
    let avatar = Person::new("avtr_00000000-0000-4000-8000-000000000001", "Fox");
    let wait = Step::Wait { seconds: 90 };
    assert_eq!(ok(tell()), (2, true));
    assert_eq!(ok([vec![wait.clone()], tell()].concat()), (3, true));
    assert_eq!(ok([tell(), vec![wait.clone()]].concat()), (3, false), "a wait for nothing");
    assert_eq!(ok([vec![Step::Wait { seconds: WAIT_MOST + 1 }], tell()].concat()), (3, false));
    assert_eq!(ok(vec![Step::Avatar { avatar: avatar.clone() }]), (3, true));
    assert_eq!(ok(vec![Step::Avatar { avatar: Person::new("fox", "Fox") }]), (3, false));
    assert_eq!(ok(vec![Step::Parameter { name: "Hat".into(), to: ONE, turn: false }]), (3, true));
    assert_eq!(ok(vec![Step::Parameter { name: "N4N0/Say".into(), to: ONE, turn: false }]), (3, false), "N4N0's own prop is not the avatar's");
    assert_eq!(ok(vec![Step::Switch { name: " ".into(), turn: Turn::Flip }]), (3, false));
    let mut f = flow(1, Start::Press, tell());
    f.otherwise = vec![Step::Sound { sound: Sound::Boop }];
    assert_eq!((f.needs(), f.valid().is_ok()), (3, false), "otherwise than what?");
    f.only_if = vec![Check::Clock(Clock::Playing)];
    assert!(f.valid().is_ok());
    let json = serde_json::to_string(&f).unwrap();
    assert_eq!(serde_json::from_str::<Flow>(&json).unwrap(), f);
    f.only_if.push(Check::More(More::Switch { name: "Party".into(), on: false }).joined(true));
    assert_eq!(serde_json::from_str::<Flow>(&serde_json::to_string(&f).unwrap()).unwrap(), f);
    f.otherwise = vec![Step::Invite];
    assert!(f.valid().is_err(), "nobody to invite");
    assert!(serde_json::to_string(&flow(1, Start::Press, tell())).unwrap().contains("\"otherwise\":[]"));
}

#[test]
fn numbers_and_lengths_read_as_people_write_them() {
    assert_eq!([0, 1_000, 500, 1_250, -500, -1_500, 1, 3_000].map(number), ["0", "1", "0.5", "1.25", "-0.5", "-1.5", "0.001", "3"]);
    assert_eq!([45, 60, 90, 3_600, 5_400].map(lasts), ["45 s", "1 min", "1 min 30 s", "1 h", "1 h 30 min"]);
    let mut f = flow(1, Start::Parameter { name: "Hat".into(), is: Goes::Above { than: 500 } }, vec![Step::Wait { seconds: 300 }, Step::Switch { name: "Party".into(), turn: Turn::Off }]);
    assert_eq!(plain(&f.sentence()), "When Hat goes above 0.5, wait 5 min, then turn off the switch Party");
    f.otherwise = vec![Step::Picture];
    assert_eq!(plain(&f.otherwise_says().unwrap()), "Otherwise take a picture");
}

/// A friend no page of the list gave ([`Friend::only_listed`]) starts nothing, then or when their page is back.
#[test]
fn a_friend_known_only_to_be_one_starts_nothing() {
    let flows = [flow(1, comes(Who::Anyone, When::Active), tell()), flow(2, comes(Who::Anyone, When::Online), tell())];
    let mut e = engine();
    let kira = friend(KIRA, Presence::InGame);
    assert!(e.look(&flows, std::slice::from_ref(&kira), None, 100).is_empty());
    let listed = Friend { status: Status::Offline, whereabouts: Whereabouts::Unknown, only_listed: true, ..kira.clone() };
    assert!(e.look(&flows, &[listed.clone(), Friend { id: MOSS.into(), ..listed }], None, 200).is_empty());
    assert!(e.look(&flows, &[kira, friend(MOSS, Presence::InGame)], None, 300).is_empty(), "one was there all along, the other is seen for the first time");
}
