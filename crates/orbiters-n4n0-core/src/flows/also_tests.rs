use super::*;
use crate::automations::{Condition, Here, Person, Why};
use crate::flows::{Around, Cause, Engine, Moment, Who, ONE};
use crate::routes::midi::Moved;
use orbiters_core::launcher::Status;

const ME: &str = "usr_00000000-0000-4000-8000-0000000000aa";
const KIRA: &str = "usr_00000000-0000-4000-8000-0000000000b1";
const CAFE: &str = "wrld_00000000-0000-4000-8000-0000000000c1";

fn kira() -> Person {
    Person::new(KIRA, "Kira")
}

fn flow(start: Start, steps: Vec<Step>) -> Flow {
    Flow { id: 1, account: ME.into(), on: true, ..Flow::new(start, steps) }
}

fn pad(what: What) -> Dial {
    Dial { device: "Pads".into(), channel: 1, what }
}

fn hook() -> Hook {
    Hook { id: "123456789".into(), name: "Party".into() }
}

#[test]
fn a_pad_or_a_knob_starts_a_flow_when_it_comes_to_it_and_no_other() {
    let start = |what, is| Start::Midi { dial: pad(what), is };
    let flows = [
        Flow { id: 1, ..flow(start(What::Note(60), Goes::On), vec![Step::Tell { text: String::new() }]) },
        Flow { id: 2, ..flow(start(What::Control(7), Goes::Above { than: 64 * ONE }), vec![Step::Tell { text: String::new() }]) },
    ];
    let mut e = Engine::default();
    e.account(Some(ME));
    assert!(e.at_rest());
    assert_eq!(e.devices(&flows, 10).into_iter().collect::<Vec<_>>(), ["Pads"]);
    let mut runs = |device: &str, what, value| e.moved(&flows, device, Moved { channel: 1, what, value }, 20).iter().map(|r| r.flow).collect::<Vec<_>>();
    assert_eq!(runs("Pads", What::Note(60), 100), [1], "each press");
    assert_eq!(runs("Pads", What::Note(60), 0), [0u64; 0]);
    assert_eq!(runs("Pads", What::Note(60), 90), [1]);
    assert!(runs("Pads", What::Note(61), 90).is_empty() && runs("Keys", What::Note(60), 90).is_empty());
    assert!(runs("Pads", What::Control(7), 100).is_empty(), "from which side it came is not known");
    assert!(runs("Pads", What::Control(7), 20).is_empty());
    assert_eq!(runs("Pads", What::Control(7), 65), [2]);
    assert!(runs("Pads", What::Control(7), 90).is_empty(), "it was above already");
    // Another avatar says nothing of a pad.
    e.avatar_loads(30);
    assert_eq!(e.moved(&flows, "Pads", Moved { channel: 1, what: What::Note(60), value: 0 }, 31), []);
    assert_eq!(e.moved(&flows, "Pads", Moved { channel: 1, what: What::Note(60), value: 1 }, 31).len(), 1);
    let off = flows.map(|f| Flow { on: false, ..f });
    assert!(e.devices(&off, 40).is_empty() && e.at_rest());
}

#[test]
fn what_a_flow_with_a_pad_or_a_channel_says() {
    let says = |start: Start, steps: Vec<Step>| crate::flows::plain(&flow(start, steps).sentence());
    let press = Start::Midi { dial: pad(What::Note(36)), is: Goes::On };
    assert_eq!(says(press, vec![Step::Discord { hook: hook(), text: "Hi".into(), card: false }, Step::Close]), "When I press Note 36 of Pads, post to Party on Discord, then close VRChat");
    assert_eq!(says(Start::Midi { dial: pad(What::Control(7)), is: Goes::Below { than: 10 * ONE } }, vec![Step::Home { world: None }]), "When Knob 7 of Pads goes below 10, make the world I am in my home world");
    let until = Step::Until { check: Box::new(Check::Clock(Clock::Playing)), minutes: 30 };
    assert_eq!(says(Start::Press, vec![until, Step::StatusText { text: "Away".into() }]), "When I press Run, wait until VRChat is running, then set my status text to “Away”");
}

#[test]
fn an_older_app_is_not_given_what_it_cannot_run() {
    let tell = |text: &str| vec![Step::Tell { text: text.into() }];
    let needs = |f: Flow| f.needs();
    assert_eq!(needs(flow(Start::Press, tell("{people} here"))), 2);
    assert_eq!(needs(flow(Start::Press, tell("As {avatar}"))), 5);
    assert_eq!(needs(flow(Start::Press, vec![Step::Close])), 5);
    let date = Check::Clock(Clock::Date { month: 12, day: 31, year: None });
    assert_eq!(needs(Flow { only_if: vec![date.clone()], ..flow(Start::Press, tell("x")) }), 5);
    let waits = flow(Start::Press, vec![Step::Until { check: Box::new(date), minutes: 5 }, Step::Sound { sound: Default::default() }]);
    assert_eq!(waits.needs(), 5);
    let json = serde_json::to_string(&waits).unwrap();
    assert_eq!(serde_json::from_str::<Flow>(&json).unwrap(), waits);
    let theirs = |whole| Check::More(More::TheirText { contains: "x".into(), whole });
    assert!(serde_json::to_string(&theirs(false)).unwrap().contains("\"whole\":false"), "said, not left to be guessed");
}

#[test]
fn what_others_see_asks_or_is_agreed_and_what_is_missing_is_said() {
    let friend = || Start::Someone { who: Who::Anyone, comes: true };
    let left = || Start::Someone { who: Who::Anyone, comes: false };
    let ask = |to| Step::AskInvite { to, text: String::new() };
    for step in [ask(Some(kira())), Step::Bring { people: vec![kira()] }, Step::Discord { hook: hook(), text: "Hi".into(), card: false }, Step::Close] {
        let f = flow(Start::Press, vec![step.clone()]);
        assert_eq!(f.valid(), Ok(()), "{step:?}");
        assert!(f.asks(&step) && f.by_press(), "{step:?}");
    }
    for step in [Step::Home { world: None }, Step::Home { world: Some(Person::new(CAFE, "Cafe")) }, Step::StatusText { text: "Away".into() }, Step::Bio { text: "Hi".into() }] {
        let f = flow(Start::Press, vec![step.clone()]);
        assert_eq!(f.valid(), Ok(()), "{step:?}");
        assert!(!f.asks(&step) && f.by_press(), "agreed once, when it is turned on: {step:?}");
    }
    let answer = Step::Answer { text: "Later".into() };
    assert_eq!(flow(Start::Invited { who: Who::Anyone }, vec![answer.clone()]).valid(), Ok(()));
    assert_eq!(flow(left(), vec![ask(None)]).valid(), Ok(()));
    let wrong = [
        (Start::Press, answer),
        (Start::Press, ask(None)),
        (friend(), ask(None)),
        (Start::Press, ask(Some(Person::default()))),
        (Start::Press, Step::StatusText { text: " ".into() }),
        (Start::Press, Step::StatusText { text: "x".repeat(33) }),
        (Start::Press, Step::Bio { text: String::new() }),
        (Start::Press, Step::Bring { people: vec![] }),
        (Start::Press, Step::Bring { people: vec![kira(); 6] }),
        (Start::Press, Step::Home { world: Some(Person::default()) }),
        (Start::Press, Step::Discord { hook: Hook::default(), text: "Hi".into(), card: true }),
        (Start::Press, Step::Discord { hook: hook(), text: " ".into(), card: false }),
        (Start::Press, Step::Until { check: Box::new(Check::Clock(Clock::Playing)), minutes: 5 }),
    ];
    for (start, step) in wrong {
        assert!(flow(start, vec![step.clone()]).valid().is_err(), "{step:?}");
    }
    let until = |check, minutes| flow(Start::Press, vec![Step::Until { check: Box::new(check), minutes }, Step::Close]).valid();
    assert_eq!(until(Check::Clock(Clock::Playing), 60), Ok(()));
    assert!(until(Check::Clock(Clock::Playing), 61).is_err() && until(Check::Clock(Clock::Days { days: vec![] }), 5).is_err());
    assert!(until(Check::More(More::Friend { not: false }), 5).is_err(), "of nobody");
    assert!(until(Check::There(Condition::Present { people: vec![] }), 5).is_err());
    assert!(flow(Start::Midi { dial: Dial { device: String::new(), ..pad(What::Pitch) }, is: Goes::On }, vec![Step::Close]).valid().is_err());
    let none = |is| crate::flows::plain(&Start::Midi { dial: Dial { device: String::new(), ..pad(What::Note(0)) }, is }.says());
    assert_eq!([none(Goes::On), none(Goes::Off)], ["When I press a MIDI pad", "When I let go of a MIDI pad"], "no note is named before one is chosen");
}

#[test]
fn days_of_the_year_are_this_computers() {
    assert_eq!(date(0), (1970, 1, 1));
    assert_eq!(date(-1), (1969, 12, 31));
    assert_eq!(date(11_016), (2000, 2, 29));
    assert_eq!(date(11_017), (2000, 3, 1));
    assert_eq!(date(20_818), (2026, 12, 31));
    assert_eq!(date(20_819), (2027, 1, 1));
    assert!(day_ok(2, 29) && !day_ok(2, 30) && !day_ok(0, 1) && !day_ok(13, 1) && !day_ok(4, 31) && day_ok(12, 31) && !day_ok(1, 0));
    let at = |now, offset: i64| Moment::new(Here { now, my_status: Some(Status::Active), room: Err(Why::NoRoom) }, false, Around::default(), &move |_| offset);
    let eve = |year| flow(Start::Press, vec![Step::Close]).come_date(year);
    let last = 20_818 * 86_400 + 86_399;
    assert!(eve(None)(&at(last, 0)) && eve(Some(2026))(&at(last, 0)) && !eve(Some(2027))(&at(last, 0)));
    assert!(!eve(None)(&at(last, 3_600)), "an hour east it is the next day");
}

impl Flow {
    /// Whether 31 December holds.
    fn come_date(&self, year: Option<u16>) -> impl Fn(&Moment) -> bool {
        move |m| Flow::come(&Check::Clock(Clock::Date { month: 12, day: 31, year }), &[], m).is_ok()
    }
}

#[test]
fn a_status_text_is_held_or_is_exactly_that() {
    let mut m = Moment::new(Here { now: 0, my_status: None, room: Err(Why::NoRoom) }, false, Around::default(), &|_| 0);
    let mine = |contains: &str, whole| Check::More(More::MyText { contains: contains.into(), whole });
    assert_eq!(Flow::come(&mine("walk", false), &[], &m), Err(Why::StatusUnknown));
    m.around.my_text = Some("Out for a walk".into());
    assert!(Flow::come(&mine("WALK", false), &[], &m).is_ok());
    assert_eq!(Flow::come(&mine("walk", true), &[], &m), Err(Why::MyText));
    assert!(Flow::come(&mine("Out for a walk", true), &[], &m).is_ok());
}

/// A knob being turned changes many times a second: that is one change, and the next begins once it was let go.
#[test]
fn a_turned_knob_changes_once() {
    let flows = [Flow { id: 1, ..flow(Start::Midi { dial: pad(What::Control(7)), is: Goes::Changes }, vec![Step::Close]) }];
    let mut e = Engine::default();
    e.account(Some(ME));
    e.devices(&flows, 0);
    let mut runs = |value, now| e.moved(&flows, "Pads", Moved { channel: 1, what: What::Control(7), value }, now).len();
    assert_eq!([(10, 10), (11, 10), (40, 11), (90, 12), (127, 13), (20, 20), (21, 20)].map(|(v, at)| runs(v, at)), [1, 0, 0, 0, 0, 1, 0]);
}

#[test]
fn blanks_are_filled_with_what_is_known() {
    let run = Run::new(1, 0, vec![kira()], Cause::Press);
    let facts = Facts { time: "9:00".into(), avatar: "Fox".into(), access: "Public".into(), status: "Busy".into(), ..Facts::default() };
    let all = BLANKS.join("|");
    assert_eq!(fill_in(&all, &run, &facts), "Kira|9:00|a private world|?|Fox|Public|no friends|Busy|?|?");
    assert_eq!(fill_with("*{friend}*", &run, &facts, |v| format!("<{v}>")), "*<Kira>*", "the person's own words stay theirs");
}

#[test]
fn only_an_address_of_discord_is_a_channel() {
    let token = "a-token_of_a_made_up_channel";
    let good = format!("https://discord.com/api/webhooks/123456789/{token}");
    assert_eq!(webhook(&format!("  {good}/ ")), Some(("123456789".into(), good.clone())));
    assert_eq!(webhook(&format!("https://ptb.discord.com/api/v10/webhooks/123456789/{token}")), Some(("123456789".into(), good.clone())));
    assert_eq!(webhook(&format!("{good}?thread_id=987654321")), Some(("123456789-987654321".into(), format!("{good}?thread_id=987654321"))));
    for bad in [
        good.replace("https", "http"),
        good.replace("discord.com", "discord.com.example.org"),
        good.replace("discord.com", "me@discord.com"),
        good.replace("webhooks", "channels"),
        good.replace("123456789", "12a"),
        good.replace(token, "short"),
        format!("{good}/slack"),
        format!("{good}?wait=true"),
        String::new(),
    ] {
        assert_eq!(webhook(&bad), None, "{bad}");
    }
}
