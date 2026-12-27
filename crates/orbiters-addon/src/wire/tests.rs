//! The two ends over pipes, as they are over the pipes of a program: a made-up app on one, a made-up add-on on the other.

use super::*;
use crate::host::fake::Fake;
use crate::AddOn as _;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[derive(Default)]
struct App {
    said: Mutex<Vec<Said>>,
    over: AtomicUsize,
    stuck: AtomicUsize,
}

impl app::Hears for App {
    fn said(&self, said: Said) {
        self.said.lock().unwrap().push(said);
    }
    fn over(&self) {
        self.over.fetch_add(1, Ordering::SeqCst);
    }
    fn stuck(&self) {
        self.stuck.fetch_add(1, Ordering::SeqCst);
    }
}

/// An add-on that does what a test says.
type Does = Box<dyn Fn(Order, Standing) + Send + Sync>;
type Answers = Box<dyn Fn(McpAsk, Arc<AtomicBool>) -> Value + Send + Sync>;

#[derive(Default)]
struct Served {
    order: Mutex<Option<Arc<Does>>>,
    mcp: Mutex<Option<Arc<Answers>>>,
    words: Mutex<Vec<Authority>>,
    over: AtomicBool,
}

impl addon::Serves for Served {
    fn order(&self, order: Order, word: Standing) {
        let does = self.order.lock().unwrap().clone();
        if let Some(does) = does {
            does(order, word);
        }
    }
    fn mcp(&self, ask: McpAsk, gone: Arc<AtomicBool>) -> Value {
        let answers = self.mcp.lock().unwrap().clone();
        answers.map_or(Value::Null, |answers| answers(ask, gone))
    }
    fn word(&self, word: Authority) {
        self.words.lock().unwrap().push(word);
    }
    fn over(&self) {
        self.over.store(true, Ordering::SeqCst);
    }
}

struct Both {
    fake: Arc<Fake>,
    app: Arc<App>,
    link: Option<app::Link>,
    remote: Arc<dyn Host>,
    saying: addon::Saying,
    served: Arc<Served>,
    serving: Option<std::thread::JoinHandle<()>>,
}

/// Until `done`, for a few seconds at most.
fn until(done: impl Fn() -> bool) -> bool {
    let begun = Instant::now();
    while begun.elapsed() < Duration::from_secs(8) {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    done()
}

fn both() -> Both {
    let (from_app, to_addon) = std::io::pipe().unwrap();
    let (from_addon, to_app) = std::io::pipe().unwrap();
    let (fake, app) = (Arc::new(Fake::default()), Arc::new(App::default()));
    let meeting = std::thread::spawn(move || addon::meet(Box::new(from_app), Box::new(to_app), "1.2.3").unwrap());
    let link = app::meet(Box::new(from_addon), Box::new(to_addon), "a secret", "0.0.0", fake.clone(), app.clone()).unwrap();
    assert_eq!(link.version, "1.2.3");
    let met = meeting.join().unwrap();
    let (remote, saying, served) = (met.host(), met.saying(), Arc::new(Served::default()));
    let serves = served.clone();
    let serving = std::thread::spawn(move || met.serve(serves));
    Both { fake, app, link: Some(link), remote, saying, served, serving: Some(serving) }
}

impl Both {
    fn link(&self) -> &app::Link {
        self.link.as_ref().unwrap()
    }

    /// The app lets go of it.
    fn end(&mut self) {
        self.link = None;
        self.serving.take().unwrap().join().unwrap();
    }
}

/// Every request of the host's, by what it is called.
fn every() -> Vec<(&'static str, Ask)> {
    let (game, capture, lease) = (GameHandle::issue(), CaptureHandle::issue(), LeaseHandle::issue());
    let start = Start { seat: Seat::Beside { profile: 2, vr: true }, to: To::Own { world: "wrld_x".into(), instance: "1".into() }, width: 3, height: 4 };
    vec![
        ("authority", Ask::Authority),
        ("state", Ask::State),
        ("pause_pressed", Ask::PausePressed),
        ("worlds", Ask::Worlds { query: WorldQuery::Visited, page: 2 }),
        ("world_groups", Ask::WorldGroups),
        ("create_private_instance", Ask::CreatePrivateInstance { world: "wrld_x".into(), region: "eu".into() }),
        ("reserve_start", Ask::ReserveStart { own: Some(game.clone()) }),
        ("abandon_start", Ask::AbandonStart { lease: lease.clone() }),
        ("start_ready", Ask::StartReady),
        ("start_game", Ask::StartGame { lease: Some(lease), start }),
        ("resume_game", Ask::ResumeGame { profile: 3 }),
        ("game", Ask::Game { game: game.clone() }),
        ("close_game", Ask::CloseGame { game: game.clone() }),
        ("release_game", Ask::ReleaseGame { game: game.clone() }),
        ("start_capture", Ask::StartCapture { game: game.clone(), length: Photo3dLength::Quick, mode: PictureMode::World }),
        ("stop_capture", Ask::StopCapture { capture: capture.clone() }),
        ("capture", Ask::Capture { capture: capture.clone() }),
        ("captures", Ask::Captures),
        ("camera", Ask::Camera { game: game.clone() }),
        ("place_camera", Ask::PlaceCamera { game, pose: [0.5; 6] }),
        ("environment", Ask::Environment),
        ("set_environment", Ask::SetEnvironment { development: true }),
        ("publish", Ask::Publish { capture: capture.clone(), public: true }),
        ("published", Ask::Published { capture: capture.clone() }),
        ("free_capture", Ask::FreeCapture { capture: capture.clone(), everything: false }),
        ("capture_size", Ask::CaptureSize { capture }),
        ("space", Ask::Space),
        ("labels", Ask::Labels { world: "wrld_x".into(), refresh: false }),
        ("refresh", Ask::Labels { world: "wrld_x".into(), refresh: true }),
        ("label", Ask::Label { world: "wrld_x".into(), label: "good".into(), on: true, reason: Some("so".into()) }),
        ("world_media", Ask::WorldMedia { world: "wrld_x".into() }),
        ("share_media", Ask::ShareMedia { media: vec![MediaHandle::issue()] }),
        ("projects_changed", Ask::ProjectsChanged),
    ]
}

/// What is asked over the wire is asked of the host, whole, and answered whole; and no request is missing from the wire.
#[test]
fn every_request_goes_over_whole_and_comes_back() {
    let mut b = both();
    let game = GameHandle::issue();
    b.fake.games.lock().unwrap().push((game.clone(), GameSeen { profile: 4, pid: Some(7), place: Place { world_id: Some("wrld_y".into()), others: 3, ..Default::default() }, ..Default::default() }));
    *b.fake.state.lock().unwrap() = State { vrchat_user: Some("usr_x".into()), lent: Some(CameraLease { number: 9, game: game.clone(), stage: CameraStage::Recording(CaptureHandle::issue()) }), others: vec![5], ..Default::default() };
    *b.fake.consent.lock().unwrap() = Some(Refusal::AskedPerson(Class::Publish));
    let fake = b.fake.clone();
    let before = || fake.asked.lock().unwrap().clone();
    // One by one: the same answer, and the same thing asked, as of the host itself.
    let r = &*b.remote;
    let d: &dyn Host = &*b.fake;
    assert_eq!(r.state(), d.state());
    assert_eq!(r.authority(), d.authority());
    assert_eq!(r.game(&game), d.game(&game));
    assert_eq!(r.game(&GameHandle::issue()), Err(Refusal::NotYours));
    assert_eq!((r.captures(), r.space(), r.environment()), (d.captures(), d.space(), d.environment()));
    assert_eq!(r.start_ready(), d.start_ready());
    let pairs: [(&str, Box<dyn Fn(&dyn Host) -> String>); 14] = [
        ("worlds", Box::new(|h| format!("{:?}", h.worlds(&WorldQuery::Visited, 2)))),
        ("groups", Box::new(|h| format!("{:?}", h.world_groups()))),
        ("abandon", Box::new(|h| format!("{:?}", h.abandon_start(&LeaseHandle::issue())))),
        ("resume", Box::new(|h| format!("{:?}", h.resume_game(3)))),
        ("publish", Box::new(|h| format!("{:?}", h.publish(&CaptureHandle::issue(), true)))),
        ("published", Box::new(|h| format!("{:?}", h.published(&CaptureHandle::issue())))),
        ("free", Box::new(|h| format!("{:?}", h.free_capture(&CaptureHandle::issue(), true)))),
        ("size", Box::new(|h| format!("{:?}", h.capture_size(&CaptureHandle::issue())))),
        ("environment", Box::new(|h| format!("{:?}", h.set_environment(true)))),
        ("labels", Box::new(|h| format!("{:?}", h.labels("wrld_x", true)))),
        ("label", Box::new(|h| format!("{:?}", h.label("wrld_x", "good", true, Some("so".into()))))),
        ("media", Box::new(|h| format!("{:?}", h.world_media("wrld_x")))),
        ("share", Box::new(|h| format!("{:?}", h.share_media(&[MediaHandle::issue()])))),
        ("projects", Box::new(|h| format!("{:?}", h.projects_changed()))),
    ];
    for (name, ask) in pairs {
        let n = before().len();
        let over = ask(r);
        let asked = before()[n..].to_vec();
        let n = before().len();
        assert_eq!(over, ask(d), "{name}");
        assert_eq!(asked, before()[n..].to_vec(), "{name}");
    }
    assert_eq!(r.start_capture(&game, Photo3dLength::Quick, PictureMode::World).is_ok(), d.start_capture(&game, Photo3dLength::Quick, PictureMode::World).is_ok());
    assert_eq!(r.camera(&game), d.camera(&game));
    assert!(r.start_game(None, &Start { seat: Seat::Main { profile: 0, vr: false }, to: To::Home, width: 1, height: 2 }).is_ok());
    assert!(r.pause_pressed().paused && !d.pause_pressed().paused);
    // Each has its frame: read back as it was written.
    for (name, ask) in every() {
        let mut bytes = Vec::new();
        write(&mut bytes, &FromAddOn::Ask { id: 1, word: 2, ask: ask.clone() }).unwrap();
        let Some(FromAddOn::Ask { ask: again, .. }) = read(&mut &bytes[..]).unwrap() else { panic!("{name}") };
        assert_eq!(again, ask, "{name}");
    }
    b.end();
}

/// What acts is told from what only reads, ends or gives back: each request is one or the other, written here.
#[test]
fn an_effect_asked_under_a_word_since_taken_back_is_refused() {
    let reads = ["authority", "state", "pause_pressed", "worlds", "world_groups", "abandon_start", "start_ready", "game", "close_game", "release_game", "stop_capture", "capture", "captures", "camera", "environment", "published", "capture_size", "space", "labels", "world_media"];
    let fake = Fake::default();
    *fake.authority.lock().unwrap() = Authority { revision: 9, withdrawn: 7, epoch: Some(1), allowed: true, asked: true, enabled: true, ..Default::default() };
    for (name, ask) in every() {
        assert_eq!(ask.acts(), !reads.contains(&name), "{name}");
        let asked = fake.asked.lock().unwrap().len();
        let refused = answer(&fake, 6, ask.clone()) == Err(Refusal::Stale);
        assert_eq!(refused, !reads.contains(&name), "{name}: asked before it was paused, and gone on with since");
        if refused {
            assert_eq!(fake.asked.lock().unwrap().len(), asked, "{name}: the host never hears of it");
        }
        for under in [7, 9] {
            assert_ne!(answer(&fake, under, ask.clone()), Err(Refusal::Stale), "{name}");
        }
    }
    // Over the wire: the word it has is the latest it was told, whichever way.
    let mut b = both();
    let word = |revision, withdrawn| Authority { revision, withdrawn, ..*b.fake.authority.lock().unwrap() };
    let (paused, on) = (word(4, 4), word(6, 4));
    *b.fake.authority.lock().unwrap() = paused;
    assert_eq!(b.remote.label("wrld_x", "good", true, None), Err(Refusal::Stale), "it has not heard of it");
    *b.fake.authority.lock().unwrap() = on;
    assert_eq!(b.remote.label("wrld_x", "good", true, None), Err(Refusal::Stale), "nor that it goes on");
    b.link().order(Order::Resume, Standing { revision: 6, paused: false });
    assert_eq!(b.remote.label("wrld_x", "good", true, None), Ok(()));
    *b.fake.authority.lock().unwrap() = word(8, 8);
    b.link().word(word(8, 8));
    assert!(until(|| b.served.words.lock().unwrap().len() == 1));
    assert_eq!(b.remote.label("wrld_x", "good", true, None), Ok(()));
    // An older word told late takes nothing back of that.
    b.link().word(word(5, 5));
    b.link().order(Order::Pause, Standing { revision: 5, paused: true });
    assert_eq!(b.remote.label("wrld_x", "good", true, None), Ok(()));
    assert_eq!(b.served.words.lock().unwrap().len(), 1);
    b.end();
}

/// The program is spoken to only if it says what it was given, and speaks this protocol.
#[test]
fn a_program_that_is_not_the_one_started_is_not_spoken_to() {
    let meets = |says: Option<FromAddOn>| {
        let (mut from_app, to_addon) = std::io::pipe().unwrap();
        let (from_addon, mut to_app) = std::io::pipe().unwrap();
        let (fake, app) = (Arc::new(Fake::default()), Arc::new(App::default()));
        let other = std::thread::spawn(move || {
            let Some(FromApp::Welcome { secret, .. }) = read(&mut from_app).unwrap() else { panic!() };
            let says = says.map(|says| {
                write(&mut to_app, &says).unwrap();
                to_app
            });
            (secret, from_app, says)
        });
        let met = app::meet(Box::new(from_addon), Box::new(to_addon), "a secret", "0.0.0", fake.clone(), app.clone());
        let heard = other.join().unwrap();
        let asked = fake.asked.lock().unwrap().clone();
        let not = met.err();
        assert_eq!((heard.0.as_str(), asked), ("a secret", if not.is_some() { vec!["end".to_string()] } else { Vec::new() }));
        not
    };
    let hello = |min, max, secret: &str| Some(FromAddOn::Hello { min, max, secret: secret.into(), version: "1".into() });
    assert_eq!(meets(hello(PROTOCOL, PROTOCOL, "another")), Some(app::NotMet::Stranger));
    assert_eq!(meets(hello(PROTOCOL, PROTOCOL, "")), Some(app::NotMet::Stranger));
    assert_eq!(meets(hello(PROTOCOL + 1, PROTOCOL + 2, "a secret")), Some(app::NotMet::Protocol(PROTOCOL + 1, PROTOCOL + 2)));
    assert_eq!(meets(Some(FromAddOn::Ask { id: 1, word: 0, ask: Ask::State })), Some(app::NotMet::Silent), "an ask in place of it");
    assert_eq!(meets(None), Some(app::NotMet::Silent));
    assert_eq!(meets(hello(PROTOCOL, PROTOCOL + 1, "a secret")), None);
}

/// An add-on gone wrong asks for more at once than is ever asked: what is over is refused, what is under way is answered.
#[test]
fn more_asks_at_once_than_may_be_are_refused() {
    let b = both();
    let held = b.fake.authority.lock().unwrap();
    let refused = AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..80 {
            s.spawn(|| {
                // (what is refused reads as nobody's word)
                if b.remote.authority() == Authority::default() {
                    refused.fetch_add(1, Ordering::SeqCst);
                }
            });
        }
        assert!(until(|| refused.load(Ordering::SeqCst) == 16), "{refused:?}");
        let mut held = held;
        held.revision = 5;
        drop(held);
    });
    assert_eq!((refused.load(Ordering::SeqCst), b.remote.authority().revision), (16, 5));
}

/// What is no message of it, or out of its order, ends the connection and its session; nothing of it is done.
#[test]
fn anything_else_ends_the_connection() {
    let ask = |id| FromAddOn::Ask { id, word: 0, ask: Ask::Label { world: "w".into(), label: "l".into(), on: true, reason: None } };
    let mut again = Vec::new();
    write(&mut again, &ask(5)).unwrap();
    write(&mut again, &ask(5)).unwrap();
    let mut hello = Vec::new();
    write(&mut hello, &FromAddOn::Hello { min: 1, max: 1, secret: "a secret".into(), version: "1".into() }).unwrap();
    let too_long = ((MOST + 1) as u32).to_le_bytes().to_vec();
    let nonsense = [4u32.to_le_bytes().to_vec(), b"what".to_vec()].concat();
    let unknown = { let body = br#"{"t":"open_everything"}"#; [(body.len() as u32).to_le_bytes().to_vec(), body.to_vec()].concat() };
    for (what, bytes, done) in [("a number again", again, 1), ("the first words again", hello, 0), ("too long", too_long, 0), ("not JSON", nonsense, 0), ("not a message", unknown, 0)] {
        let (mut from_app, to_addon) = std::io::pipe().unwrap();
        let (from_addon, mut to_app) = std::io::pipe().unwrap();
        let (fake, app) = (Arc::new(Fake::default()), Arc::new(App::default()));
        let other = std::thread::spawn(move || {
            let Some(FromApp::Welcome { secret, .. }) = read(&mut from_app).unwrap() else { panic!() };
            write(&mut to_app, &FromAddOn::Hello { min: 1, max: PROTOCOL, secret, version: "1".into() }).unwrap();
            let _ = std::io::Write::write_all(&mut to_app, &bytes);
            // Its pipes stay: it is the app that ends it.
            (from_app, to_app)
        });
        let link = app::meet(Box::new(from_addon), Box::new(to_addon), "a secret", "0.0.0", fake.clone(), app.clone()).unwrap();
        let _pipes = other.join().unwrap();
        assert!(until(|| !link.alive()), "{what}");
        assert!(until(|| app.over.load(Ordering::SeqCst) == 1), "{what}");
        let asked = || fake.asked.lock().unwrap().iter().filter(|a| a.starts_with("label")).count();
        assert!(until(|| asked() == done), "{what}: {}", asked());
        assert!(fake.asked.lock().unwrap().iter().any(|a| a == "end"), "{what}: the session is over");
        // What is asked of it then is answered by nobody, at once.
        link.order(Order::Stop, Standing::default());
        assert_eq!((link.mcp(McpAsk::Tools, None), app.stuck.load(Ordering::SeqCst)), (None, 0), "{what}");
    }
}

/// An order is answered when it is done, and they are done one after the other; one that is never done is said.
#[test]
fn an_order_is_over_when_it_is_done() {
    let mut b = both();
    let done: Arc<Mutex<Vec<String>>> = Arc::default();
    let (doing, remote) = (done.clone(), b.remote.clone());
    let (begins, began) = std::sync::mpsc::channel();
    let slow: Does = Box::new(move |order, word| {
        // It may ask the host on the way: to bring up what it has down.
        assert_eq!(remote.authority().epoch, Some(1));
        begins.send(()).unwrap();
        std::thread::sleep(Duration::from_millis(40));
        doing.lock().unwrap().push(format!("{order:?} {}", word.revision));
    });
    *b.served.order.lock().unwrap() = Some(Arc::new(slow));
    std::thread::scope(|s| {
        s.spawn(|| b.link().order(Order::Pause, Standing { revision: 3, paused: true }));
        began.recv().unwrap();
        b.link().order(Order::Stop, Standing { revision: 4, paused: false });
        assert_eq!(*done.lock().unwrap(), ["Pause 3", "Stop 4"]);
    });
    // Never done.
    let (hold, held) = std::sync::mpsc::channel::<()>();
    let held = Mutex::new(held);
    let never: Does = Box::new(move |_, _| drop(held.lock().unwrap().recv()));
    *b.served.order.lock().unwrap() = Some(Arc::new(never));
    let within = Duration::from_millis(200);
    b.link.as_mut().unwrap().order_within = within;
    let begun = Instant::now();
    b.link().order(Order::Pause, Standing { revision: 5, paused: true });
    assert!(begun.elapsed() >= within && b.app.stuck.load(Ordering::SeqCst) == 1);
    drop(hold);
    b.end();
    assert!(b.served.over.load(Ordering::SeqCst), "told that it is over");
}

/// A client's call takes as long as it takes, is told when its client went away, and ends with the add-on.
#[test]
fn a_call_is_told_when_its_client_goes_and_ends_with_the_add_on() {
    let mut b = both();
    let (began, seen) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let (begins, sees) = (began.clone(), seen.clone());
    let answers: Answers = Box::new(move |ask, gone| match ask {
        McpAsk::Call { name, .. } if name == "waits" => {
            begins.fetch_add(1, Ordering::SeqCst);
            while !gone.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(5));
            }
            sees.fetch_add(1, Ordering::SeqCst);
            serde_json::json!({ "let": "go" })
        }
        McpAsk::Call { name, .. } if name == "fails" => panic!("a test's"),
        McpAsk::Call { arguments, .. } => arguments,
        _ => serde_json::json!("x".repeat(3 << 20)),
    });
    *b.served.mcp.lock().unwrap() = Some(Arc::new(answers));
    let call = |name: &str| McpAsk::Call { name: name.into(), arguments: serde_json::json!({ "a": [1, "é"] }) };
    assert_eq!(b.link().mcp(call("echoes"), None), Some(serde_json::json!({ "a": [1, "é"] })));
    assert_eq!(b.link().mcp(McpAsk::Tools, None).and_then(|v| Some(v.as_str()?.len())), Some(3 << 20), "a large one");
    assert_eq!(b.link().mcp(call("fails"), None), Some(Value::Null), "a call's panic is that call's");
    let gone = AtomicBool::new(false);
    std::thread::scope(|s| {
        let waiting = s.spawn(|| b.link().mcp(call("waits"), Some(&gone)));
        assert!(until(|| began.load(Ordering::SeqCst) == 1));
        assert_eq!(b.link().mcp(call("echoes"), None).map(|v| v["a"][0] == 1), Some(true), "another's goes on meanwhile");
        gone.store(true, Ordering::SeqCst);
        assert_eq!(waiting.join().unwrap(), Some(serde_json::json!({ "let": "go" })));
    });
    // The app lets go of it in the middle of one: that one's client is as gone.
    std::thread::scope(|s| {
        let waiting = s.spawn(|| b.link().mcp(call("waits"), None));
        assert!(until(|| began.load(Ordering::SeqCst) == 2));
        b.link().quit();
        assert!(waiting.join().unwrap().is_none_or(|v| v["let"] == "go"));
    });
    b.serving.take().unwrap().join().unwrap();
    assert!(until(|| seen.load(Ordering::SeqCst) == 2) && b.served.over.load(Ordering::SeqCst));
    assert!(until(|| b.app.over.load(Ordering::SeqCst) == 1) && b.fake.asked.lock().unwrap().iter().any(|a| a == "end"));
    // The host is gone for it: refused, never waited for.
    assert_eq!((b.remote.label("w", "l", true, None), b.remote.authority()), (Err(Refusal::Closing), Authority::default()));
    b.saying.say(Said::default());
    b.link = None;
}

/// A program that reads nothing holds nobody up: what is said waits, an order is given up on in time, and past what may wait the
/// connection is over.
#[test]
fn one_that_does_not_read_holds_nobody_up() {
    let (from_app, to_addon) = std::io::pipe().unwrap();
    let (from_addon, mut to_app) = std::io::pipe().unwrap();
    let (fake, app) = (Arc::new(Fake::default()), Arc::new(App::default()));
    let mut from_app = from_app;
    let deaf = std::thread::spawn(move || {
        let Some(FromApp::Welcome { secret, .. }) = read(&mut from_app).unwrap() else { panic!() };
        write(&mut to_app, &FromAddOn::Hello { min: PROTOCOL, max: PROTOCOL, secret, version: "1".into() }).unwrap();
        (from_app, to_app)
    });
    let link = app::meet(Box::new(from_addon), Box::new(to_addon), "a secret", "0.0.0", fake.clone(), app.clone()).unwrap();
    let held = deaf.join().unwrap();
    let begun = Instant::now();
    let much = "x".repeat(1 << 20);
    std::thread::scope(|s| {
        s.spawn(|| {
            for revision in 2..200 {
                link.word(Authority { revision, ..Authority::default() });
                link.language(&much);
            }
        });
        s.spawn(|| {
            std::thread::sleep(Duration::from_millis(50));
            link.quit();
        });
    });
    assert!(begun.elapsed() < Duration::from_secs(4), "{:?}", begun.elapsed());
    assert!(until(|| !link.alive()), "it reads nothing");
    link.ended();
    assert_eq!((app.over.load(Ordering::SeqCst), fake.asked.lock().unwrap().iter().filter(|a| *a == "end").count()), (1, 1));
    drop(held);
}

/// What it says of itself arrives; the language follows the app's.
#[test]
fn what_it_says_of_itself_arrives() {
    let mut b = both();
    let said = Said { open: true, problem: Some("x".into()), hotkey_taken: true, ..Default::default() };
    b.saying.say(said.clone());
    assert!(until(|| b.app.said.lock().unwrap().as_slice() == [said.clone()]));
    b.end();
    assert!(until(|| b.app.over.load(Ordering::SeqCst) == 1));
}
