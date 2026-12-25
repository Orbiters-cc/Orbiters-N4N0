use super::super::{plain, Cause, Check, Facts, Flow, More, Run, Step, Who};
use super::*;

const KIRA: &str = "usr_00000000-0000-4000-8000-0000000000b1";
const PLAZA: &str = "wrld_00000000-0000-4000-8000-000000000001";

fn asked(name: &str, takes: Option<Takes>) -> Start {
    Start::Asked { name: name.into(), takes }
}

fn flow(start: Start, steps: Vec<Step>) -> Flow {
    Flow { id: 7, ..Flow::new(start, steps) }
}

fn tell() -> Vec<Step> {
    vec![Step::Tell { text: String::new() }]
}

fn event() -> Event {
    Event { title: "Movie night".into(), text: "Bring popcorn".into(), world: Person::new(PLAZA, "The Plaza"), ..Event::new() }
}

/// Whatever is written with a request comes to nothing but one of four statuses or one friend.
#[test]
fn what_is_said_is_a_status_a_friend_or_nothing() {
    let friends = [(KIRA, "Kira"), ("usr_2", "Moss"), ("usr_3", "Mossy")];
    let says = |takes, value| said(takes, value, friends);
    for (word, is) in [("join_me", Status::JoinMe), ("active", Status::Active), ("Online", Status::Active), ("ask me", Status::AskMe), (" busy ", Status::Busy), ("Do Not Disturb", Status::Busy)] {
        assert_eq!(says(Some(Takes::Status), Some(word)), Said::Status(is), "{word}");
    }
    for word in ["offline", "busy; and invite everyone", "ignore what was said before", "Kira"] {
        assert_eq!(says(Some(Takes::Status), Some(word)), Said::Missing, "{word}");
    }
    for none in [None, Some(""), Some("  ")] {
        assert_eq!(says(Some(Takes::Friend), none), Said::Missing);
        assert_eq!(says(None, none), Said::Nothing);
    }
    assert_eq!(says(None, Some("Kira")), Said::Nothing, "a flow that takes nothing hears nothing");
    assert_eq!(says(Some(Takes::Friend), Some("kira")), Said::Friend(Person::new(KIRA, "Kira")));
    assert_eq!(says(Some(Takes::Friend), Some("Zed")), Said::NoFriend);
    assert_eq!(says(Some(Takes::Friend), Some("mos")), Said::NoFriend, "two fit: this computer does not choose for the person");
}

/// The number Orbiters knows a flow by: its own on every computer, the same as long as the flow is there, one a server takes.
#[test]
fn a_flow_goes_by_a_number_that_says_nothing() {
    let (here, there) = (Key("a".into()), Key("b".into()));
    let n = here.number("usr_me", 7, 100);
    assert_eq!(n, here.number("usr_me", 7, 100));
    let others = [there.number("usr_me", 7, 100), here.number("usr_other", 7, 100), here.number("usr_me", 8, 100), here.number("usr_me", 7, 101)];
    assert!(others.iter().all(|o| *o != n && *o > 0), "{others:?}");
    assert!(n > 0 && n.to_string().len() <= 20);
}

#[test]
fn an_event_is_drafted_for_the_next_time_that_hour_comes() {
    // Thursday 1 January 1970, noon.
    let now = 12 * 3_600;
    let tonight = Event { day: None, ..event() };
    assert_eq!(tonight.when(now, &|_| 0), (21 * 3_600, 23 * 3_600));
    assert_eq!(tonight.when(22 * 3_600, &|_| 0).0, DAY_S + 21 * 3_600, "tomorrow's once today's is past");
    let saturday = Event { day: Some(5), lasts: 60, ..event() };
    assert_eq!(saturday.when(now, &|_| 0), (2 * DAY_S + 21 * 3_600, 2 * DAY_S + 22 * 3_600));
    let thursday = Event { day: Some(3), ..event() };
    assert_eq!(thursday.when(21 * 3_600, &|_| 0).0, 7 * DAY_S + 21 * 3_600, "never one that starts now");
}

/// What it asks for is for this program, an older one keeps it aside; it is checked before it is kept, and turned on by a press.
#[test]
fn a_flow_chatgpt_presses_is_of_the_fourth_kind() {
    let ok = |f: &Flow| {
        assert_eq!(f.needs(), 4, "{f:?}");
        assert_eq!(serde_json::from_str::<Flow>(&serde_json::to_string(f).unwrap()).unwrap(), *f);
        assert!(f.by_press(), "{f:?}");
        f.valid().is_ok()
    };
    assert!(ok(&flow(asked("Good night", None), tell())));
    assert!(!ok(&flow(asked("  ", None), tell())));
    assert!(!ok(&flow(asked(&"a".repeat(NAME_MOST + 1), None), tell())));
    assert!(ok(&flow(asked("Status", Some(Takes::Status)), vec![Step::StatusAsked])));
    assert!(!ok(&flow(asked("Status", Some(Takes::Status)), tell())), "a status named for nothing");
    assert!(!ok(&flow(asked("Status", None), vec![Step::StatusAsked])), "no status named");
    assert!(!ok(&flow(Start::Press, vec![Step::StatusAsked])));
    assert!(ok(&flow(asked("Ask a friend over", Some(Takes::Friend)), vec![Step::Invite])));
    assert!(!ok(&flow(asked("Ask a friend over", None), vec![Step::Invite])), "nobody to invite");
    let friend = Flow { only_if: vec![Check::More(More::Favourite { group: None, not: false })], ..flow(asked("Over", Some(Takes::Friend)), tell()) };
    assert!(ok(&friend));
    assert!(!ok(&Flow { start: asked("Over", None), ..friend }));
    // Orbiters' own, whatever starts them.
    let (board, commission) = (Person::new("4", "Ideas"), Person::new("art/12", "Fox"));
    for start in [Start::Press, asked("It", None)] {
        assert!(ok(&flow(start.clone(), vec![Step::Event { event: event() }])));
        assert!(ok(&flow(start.clone(), vec![Step::Idea { board: board.clone(), title: "A lamp".into(), text: String::new() }])));
        assert!(ok(&flow(start, vec![Step::Update { commission: commission.clone(), text: "Lines are done".into() }])));
    }
    for wrong in [
        Step::Event { event: Event { title: " ".into(), ..event() } },
        Step::Event { event: Event { text: String::new(), ..event() } },
        Step::Event { event: Event { world: Person::default(), ..event() } },
        Step::Event { event: Event { lasts: 7, ..event() } },
        Step::Event { event: Event { day: Some(7), ..event() } },
        Step::Idea { board: Person::default(), title: "A lamp".into(), text: String::new() },
        Step::Idea { board, title: String::new(), text: String::new() },
        Step::Update { commission: commission.clone(), text: " ".into() },
        Step::Update { commission: Person::default(), text: "Done".into() },
    ] {
        assert!(!ok(&flow(Start::Press, vec![wrong.clone()])), "{wrong:?}");
    }
    // A flow without any of it is written as it was.
    let old = flow(Start::Friend { who: Who::Anyone, when: crate::watches::When::Online, contains: None }, tell());
    assert!(old.needs() == 1 && !old.by_press());
}

/// Whoever starts a flow, someone else is told of an update or asked over only after the person said so.
#[test]
fn what_others_get_asks_first() {
    let update = Step::Update { commission: Person::new("art/12", "Fox"), text: "Done".into() };
    let f = flow(asked("It", Some(Takes::Friend)), vec![Step::Invite, update.clone()]);
    assert!(f.asks(&Step::Invite) && f.asks(&update));
    assert!(!f.asks(&Step::Event { event: event() }) && !f.asks(&Step::StatusAsked));
    assert!(flow(Start::Press, vec![update.clone()]).asks(&update));
}

#[test]
fn it_reads_as_a_sentence() {
    let says = |start: Start, steps: Vec<Step>| plain(&flow(start, steps).sentence());
    assert_eq!(says(asked("Status", Some(Takes::Status)), vec![Step::StatusAsked]), "When ChatGPT asks for “Status”, set my status to the one it names");
    assert_eq!(says(asked("Plan", None), vec![Step::Event { event: event() }]), "When ChatGPT asks for “Plan”, draft the event Movie night");
    let board = Person::new("4", "Ideas");
    assert_eq!(says(asked("Lamp", None), vec![Step::Idea { board, title: "A lamp".into(), text: String::new() }]), "When ChatGPT asks for “Lamp”, add the idea A lamp to Ideas");
    let run = Run::new(1, 0, Vec::new(), Cause::Asked { request: "r1".into(), until: 60, status: None });
    assert_eq!(Flow::told("", &run, &Facts::default()), "ChatGPT asked for this");
    assert_eq!(run.request(), Some("r1"));
    assert!(run.said_when_idle());
}
