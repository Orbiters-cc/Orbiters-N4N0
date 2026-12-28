use super::*;
use crate::wire::{answer, answered, ask, Answer, Ask, Of, Read, PIECE};
use orbiters_character::packed::{List, Part, Section, FORMAT, PACKER};
use orbiters_link::memory::{FixedCost, MemoryBoard, MemoryPeers, NoBlobs};
use orbiters_link::{device_id_of, wire::AVATAR, Bind, Config, Handlers, Reply};
use std::fs;
use std::sync::atomic::{AtomicU32, AtomicU64};
use std::time::Duration;

const AVATAR_ID: &str = "avtr_made-up-1";

/// The line as a test makes it, and what went over it.
#[derive(Default)]
pub struct Line {
    /// Bytes a second; 0: as fast as it goes.
    rate: AtomicU64,
    next: Mutex<Option<Instant>>,
    pub sent: AtomicU64,
    pub largest: AtomicU32,
    /// So many of the next pieces come with a wrong byte.
    pub spoil: AtomicUsize,
}
impl Line {
    pub fn wait(&self, n: u32) {
        self.sent.fetch_add(n.into(), Ordering::SeqCst);
        self.largest.fetch_max(n, Ordering::SeqCst);
        let rate = self.rate.load(Ordering::SeqCst);
        if rate > 0 {
            let until = {
                let mut next = self.next.locked();
                let at = next.unwrap_or_else(Instant::now).max(Instant::now()) + Duration::from_secs_f64(f64::from(n) / rate as f64);
                *next = Some(at);
                at
            };
            thread::sleep(until.saturating_duration_since(Instant::now()));
        }
    }
    pub fn spoil(&self, b: &mut [u8]) {
        let left = self.spoil.load(Ordering::SeqCst);
        if left > 0 {
            self.spoil.store(left - 1, Ordering::SeqCst);
            b[0] ^= 1;
        }
    }
}

/// One computer: its link, its exchange, its projects and its folders, all made up.
struct Side {
    ex: Exchange,
    bg: Arc<Background>,
    shelf: Arc<Made>,
    playing: Arc<AtomicBool>,
    busy: Arc<AtomicBool>,
    current: Arc<AtomicBool>,
    room: Arc<AtomicU64>,
    worn: Arc<Mutex<Option<String>>>,
    dir: tempfile::TempDir,
}

/// Projects that are only said to be there.
#[derive(Default)]
struct Made {
    found: Mutex<Option<Found>>,
    kept: Mutex<Option<PathBuf>>,
    /// Looks that may read dates, and those that may not.
    loud: AtomicUsize,
    quiet: AtomicUsize,
    made: AtomicUsize,
    cannot: AtomicBool,
}
impl Shelf for Made {
    fn find(&self, avatar: &str, quiet: bool) -> Option<Found> {
        if quiet { &self.quiet } else { &self.loud }.fetch_add(1, Ordering::SeqCst);
        let found = self.found.locked().clone().filter(|_| avatar == AVATAR_ID)?;
        Some(Found { current: found.current && !quiet, ..found })
    }
    fn make(&self, _: &str) -> bool {
        self.made.fetch_add(1, Ordering::SeqCst);
        !self.cannot.load(Ordering::SeqCst)
    }
    fn kept(&self, _: &str) -> Option<PathBuf> {
        self.kept.locked().clone()
    }
}

fn side(board: &Arc<MemoryBoard>, me: u8, other: u8, handlers: impl FnOnce(&Exchange) -> Handlers) -> Side {
    let dir = tempfile::tempdir().unwrap();
    let ex = Exchange::default();
    let mut cfg = Config::new([me; 32], dir.path().join("blobs"));
    cfg.bind = Bind::Loopback;
    cfg.lan_discovery = false;
    cfg.port_mapping = false;
    let bg = Background::start(
        cfg,
        MemoryPeers::new([device_id_of(&[other; 32])]),
        board.device(device_id_of(&[me; 32])),
        Arc::new(NoBlobs),
        Arc::new(FixedCost::default()),
        handlers(&ex),
    )
    .unwrap();
    let on = |v: bool| Arc::new(AtomicBool::new(v));
    Side { ex, bg: Arc::new(bg), shelf: Arc::default(), playing: on(false), busy: on(false), current: on(true), room: Arc::new(AtomicU64::new(1 << 40)), worn: Arc::default(), dir }
}

impl Side {
    fn turn(&self, peers: Vec<DeviceId>) {
        let says = |b: &Arc<AtomicBool>| -> Says {
            let b = b.clone();
            Arc::new(move || b.load(Ordering::SeqCst))
        };
        let (room, worn) = (self.room.clone(), self.worn.clone());
        self.ex.turn(&self.bg, peers, Some(Instant::now() + Duration::from_secs(3600)), || Host {
            coming: self.dir.path().join("coming"),
            current: says(&self.current),
            playing: says(&self.playing),
            busy: says(&self.busy),
            shelf: self.shelf.clone(),
            worn: Arc::new(move || worn.locked().clone()),
            wake: Arc::new(|| ()),
            free: Arc::new(move |_| Some(room.load(Ordering::SeqCst))),
        });
    }
    fn connect(&self, d: DeviceId) {
        until("a direct path", || {
            let there = matches!(self.bg.status().borrow().peers.get(&d), Some(PeerPath::Direct { .. }));
            if !there {
                self.bg.signalling_changed();
                self.bg.dial_back(d, orbiters_link::wire::ALPN_RPC);
                thread::sleep(Duration::from_millis(80));
            }
            there
        });
    }
    /// What its project gives from now on.
    fn has(&self, list: &List, parts: &[Vec<u8>]) {
        let path = self.dir.path().join("packed.n4a");
        fs::write(path.with_extension("new"), list.file(parts).unwrap()).unwrap();
        fs::rename(path.with_extension("new"), &path).unwrap();
        *self.shelf.found.locked() = Some(Found { chosen: false, saved: 5, packed: Some(path), current: true });
    }
    fn line(&self) -> Arc<Service> {
        self.ex.service().unwrap()
    }
    fn sent(&self) -> u64 {
        self.line().line.sent.load(Ordering::SeqCst)
    }
    fn stage(&self) -> Option<Stage> {
        self.ex.snapshot().map(|s| s.stage)
    }
    fn why(&self) -> Option<Why> {
        self.ex.snapshot().and_then(|s| s.why)
    }
}
impl Drop for Side {
    fn drop(&mut self) {
        self.ex.stop();
    }
}

fn until(what: &str, mut f: impl FnMut() -> bool) {
    let began = Instant::now();
    while !f() {
        assert!(began.elapsed() < Duration::from_secs(40), "never: {what}");
        thread::sleep(Duration::from_millis(5));
    }
}

/// `a` has the avatar, `b`'s Home wants it.
fn pair() -> (Side, Side) {
    let board = MemoryBoard::new();
    let a = side(&board, 11, 12, |ex| ex.handlers(Handlers::new()));
    let b = side(&board, 12, 11, |ex| ex.handlers(Handlers::new()));
    joined(&a, &b);
    (a, b)
}
fn joined(a: &Side, b: &Side) {
    a.turn(vec![b.bg.id()]);
    b.turn(vec![a.bg.id()]);
    a.connect(b.bg.id());
    b.connect(a.bg.id());
}

/// The avatar worn is packed before anybody asks: not in a game, not with no other computer there, once as it is, again when it was saved
/// since. One no project here has is not.
#[test]
fn the_avatar_worn_is_packed_ahead() {
    let board = MemoryBoard::new();
    let a = side(&board, 11, 12, |ex| ex.handlers(Handlers::new()));
    let b = side(&board, 12, 11, |ex| ex.handlers(Handlers::new()));
    *a.shelf.found.locked() = Some(Found { saved: 5, ..Default::default() });
    a.playing.store(true, Ordering::SeqCst);
    let made = || a.shelf.made.load(Ordering::SeqCst);
    let (long, mut last) = (Duration::from_secs(3600), None);
    joined(&a, &b);
    let s = a.line();
    // (Worn only now: the link's own thread has looked already.)
    *a.worn.locked() = Some(AVATAR_ID.into());
    s.ahead(&mut last, long);
    assert_eq!((made(), a.shelf.loud.load(Ordering::SeqCst)), (0, 0), "a game");
    let alone = std::mem::take(&mut *s.peers.locked());
    a.playing.store(false, Ordering::SeqCst);
    s.ahead(&mut last, long);
    assert_eq!(made(), 0, "nobody there");
    *s.peers.locked() = alone;
    // (That thread may look as well.)
    let mine = |last: &mut Option<(String, Instant)>, every| {
        let before = a.shelf.loud.load(Ordering::SeqCst);
        s.ahead(last, every);
        a.shelf.loud.load(Ordering::SeqCst) > before
    };
    assert!(mine(&mut last, long) && made() >= 1);
    assert!(!mine(&mut last, long), "once");
    a.shelf.found.locked().as_mut().unwrap().current = true;
    let before = made();
    assert!(mine(&mut last, Duration::ZERO) && made() == before, "as it is packed");
    a.shelf.found.locked().as_mut().unwrap().current = false;
    assert!(mine(&mut last, Duration::ZERO) && made() > before, "saved since");
    let before = made();
    *a.worn.locked() = Some("avtr_of-somebody".into());
    assert!(mine(&mut last, long) && made() == before);
}

/// Bytes that look like nothing in particular.
fn noise(seed: u8, n: usize) -> Vec<u8> {
    let mut out = vec![0; n];
    blake3::Hasher::new_keyed(&[seed; 32]).finalize_xof().fill(&mut out);
    out
}
/// As large as the avatar the design measures.
fn parts() -> Vec<Vec<u8>> {
    [1_391_000, 139_000].into_iter().chain([212_000; 8]).enumerate().map(|(i, n)| noise(i as u8, n)).collect()
}
fn list_of(parts: &[Vec<u8>]) -> List {
    let kind = |i: usize| match i {
        0 => Part::Model { raw: 2_700_000 },
        1 => Part::Small,
        i => Part::Sharp(i as u16 - 2),
    };
    List { avatar: AVATAR_ID.into(), packer: PACKER, sections: parts.iter().enumerate().map(|(i, p)| Section::of(kind(i), p)).collect() }
}
fn holds(b: &Side, list: &List, parts: &[Vec<u8>], of: std::ops::Range<usize>) {
    let s = b.ex.snapshot().unwrap();
    let folder = s.folder.unwrap();
    assert_eq!(s.version, Some(list.version()));
    assert_eq!(List::read(&fs::read(list_file(&folder, &list.version())).unwrap()).unwrap(), *list);
    for i in of {
        assert!(fs::read(part_file(&folder, &list.sections[i].hash)).unwrap() == parts[i], "part {i}");
    }
}
/// `b` has looked at what came and keeps it.
fn keep(b: &Side, list: &List, parts: &[Vec<u8>]) {
    let path = b.dir.path().join("kept.n4a");
    fs::write(&path, list.file(parts).unwrap()).unwrap();
    *b.shelf.kept.locked() = Some(path);
    b.ex.checked(&list.version(), true);
}

#[test]
fn what_can_be_drawn_comes_first_and_then_the_rest() {
    let (a, b) = pair();
    let parts = parts();
    let list = list_of(&parts);
    a.has(&list, &parts);
    a.line().line.rate.store(11_500_000, Ordering::SeqCst);
    b.ex.want(Some(AVATAR_ID));
    until("small", || b.stage() == Some(Stage::Small));
    // Not all of it is there: it is shown before.
    assert!(a.sent() < list.total());
    holds(&b, &list, &parts, 0..2);
    until("all", || b.stage() == Some(Stage::All));
    holds(&b, &list, &parts, 0..10);
    assert_eq!(a.sent(), list.total());
    // The other way round as well: the same two, the other has it.
    let other = b.dir.path().join("mine.n4a");
    fs::write(&other, list.file(&parts).unwrap()).unwrap();
    *b.shelf.found.locked() = Some(Found { packed: Some(other), current: true, ..Default::default() });
    a.ex.want(Some(AVATAR_ID));
    until("all of it back", || a.stage() == Some(Stage::All));
    // Nobody wants it: nothing of it stays.
    b.ex.want(None);
    until("nothing left", || b.ex.snapshot().is_none() && !b.dir.path().join("coming").exists());
}

#[test]
fn what_is_kept_is_not_sent_again_and_a_new_picture_brings_itself() {
    let (a, b) = pair();
    let mut parts = parts();
    let list = list_of(&parts);
    a.has(&list, &parts);
    b.ex.want(Some(AVATAR_ID));
    until("all", || b.stage() == Some(Stage::All));
    keep(&b, &list, &parts);
    until("kept", || b.stage() == Some(Stage::Kept) && !b.dir.path().join("coming").exists());
    let before = a.sent();
    b.ex.again();
    let looks = a.shelf.loud.load(Ordering::SeqCst);
    until("another look", || a.shelf.loud.load(Ordering::SeqCst) > looks);
    b.ex.want(None);
    b.ex.want(Some(AVATAR_ID));
    until("still kept", || b.stage() == Some(Stage::Kept));
    assert_eq!(a.sent(), before);
    // One picture painted over: itself and the small ones.
    (parts[1], parts[6]) = (noise(90, 139_500), noise(91, 200_000));
    let next = list_of(&parts);
    a.has(&next, &parts);
    b.ex.again();
    until("the new one", || b.stage() == Some(Stage::All));
    holds(&b, &next, &parts, 0..10);
    assert_eq!(a.sent() - before, 139_500 + 200_000);
}

#[test]
fn a_line_that_ends_in_the_middle_leaves_nothing_half_and_goes_on_later() {
    let board = MemoryBoard::new();
    let a = side(&board, 11, 12, |ex| ex.handlers(Handlers::new()));
    let b = side(&board, 12, 11, |ex| ex.handlers(Handlers::new()));
    joined(&a, &b);
    let parts = parts();
    let list = list_of(&parts);
    a.has(&list, &parts);
    a.line().line.rate.store(3_000_000, Ordering::SeqCst);
    b.ex.want(Some(AVATAR_ID));
    until("small", || b.stage() == Some(Stage::Small));
    // Sharing is switched off there, in the middle.
    a.current.store(false, Ordering::SeqCst);
    until("the end of it", || b.why().is_some());
    assert_eq!(b.stage(), Some(Stage::Small), "what can be drawn stays");
    let folder = b.ex.snapshot().unwrap().folder.unwrap();
    for e in fs::read_dir(&folder).unwrap().flatten() {
        // Whatever is called by its hash is that.
        let name = e.file_name().into_string().unwrap();
        assert!(name.contains('.') || blake3::hash(&fs::read(e.path()).unwrap()).to_hex().as_str() == name, "{name}");
    }
    let (sent, done) = (a.sent(), b.ex.snapshot().unwrap().done);
    thread::sleep(Duration::from_millis(300));
    assert_eq!(a.sent(), sent, "nothing leaves while sharing is off");
    a.current.store(true, Ordering::SeqCst);
    a.line().line.rate.store(0, Ordering::SeqCst);
    b.ex.again();
    until("all", || b.stage() == Some(Stage::All));
    holds(&b, &list, &parts, 0..10);
    assert_eq!(a.sent() - sent, list.total() - done, "parts that were here do not come again");
}

#[test]
fn a_wrong_part_is_asked_for_once_more_and_then_refused() {
    let (a, b) = pair();
    let parts = parts();
    let list = list_of(&parts);
    a.has(&list, &parts);
    a.line().line.spoil.store(1, Ordering::SeqCst);
    b.ex.want(Some(AVATAR_ID));
    until("all", || b.stage() == Some(Stage::All));
    holds(&b, &list, &parts, 0..10);
    b.ex.want(None);
    until("nothing", || b.ex.snapshot().is_none());
    a.line().line.spoil.store(usize::MAX, Ordering::SeqCst);
    b.ex.want(Some(AVATAR_ID));
    until("refused", || b.why() == Some(Why::Broken));
    assert!(b.stage() == Some(Stage::Not) && !b.dir.path().join("coming").exists());
    // It is not asked for again by itself, only when the person says so.
    a.line().line.spoil.store(0, Ordering::SeqCst);
    let sent = a.sent();
    b.ex.want(None);
    until("nothing", || b.ex.snapshot().is_none());
    b.ex.want(Some(AVATAR_ID));
    until("still refused", || b.why() == Some(Why::Broken));
    assert_eq!(a.sent(), sent);
    b.ex.again();
    until("all", || b.stage() == Some(Stage::All));
    // One that cannot be drawn after all goes the same way.
    b.ex.checked(&list.version(), false);
    until("refused by who shows it", || b.stage() == Some(Stage::Not) && b.why() == Some(Why::Broken) && !b.dir.path().join("coming").exists());
}

#[test]
fn while_a_game_runs_there_only_what_is_packed_comes_and_gently() {
    let (a, b) = pair();
    let parts = parts();
    let list = list_of(&parts);
    a.has(&list, &parts);
    // Its project changed since it was packed, and nobody looks at that now.
    a.shelf.found.locked().as_mut().unwrap().current = false;
    a.playing.store(true, Ordering::SeqCst);
    a.busy.store(true, Ordering::SeqCst);
    b.ex.want(Some(AVATAR_ID));
    until("coming", || b.stage() == Some(Stage::Coming));
    thread::sleep(Duration::from_millis(500));
    assert_eq!((a.sent(), b.stage()), (0, Some(Stage::Coming)), "everything else of the link goes first");
    a.busy.store(false, Ordering::SeqCst);
    let began = Instant::now();
    until("small", || b.stage() == Some(Stage::Small));
    let sent = a.sent();
    assert!(sent < 1_530_000 + 2 * (256 << 10), "what it is drawn with goes first here too: {sent}");
    until("all", || b.stage() == Some(Stage::All));
    let rate = list.total() as f64 / began.elapsed().as_secs_f64();
    assert!(rate < 5.0 * f64::from(1 << 20), "{rate} bytes a second beside a game");
    assert!(a.line().line.largest.load(Ordering::SeqCst) <= 256 << 10);
    holds(&b, &list, &parts, 0..10);
    assert_eq!((a.shelf.loud.load(Ordering::SeqCst), a.shelf.made.load(Ordering::SeqCst)), (0, 0), "no project is looked at");
    a.turn(vec![b.bg.id()]);
    assert_eq!(a.shelf.made.load(Ordering::SeqCst), 0);
    // The game is over: packed again, once.
    a.playing.store(false, Ordering::SeqCst);
    a.turn(vec![b.bg.id()]);
    a.turn(vec![b.bg.id()]);
    assert_eq!(a.shelf.made.load(Ordering::SeqCst), 1);
}

#[test]
fn a_game_there_is_said_only_when_nothing_is_packed() {
    let (a, b) = pair();
    *a.shelf.found.locked() = Some(Found::default());
    a.playing.store(true, Ordering::SeqCst);
    b.ex.want(Some(AVATAR_ID));
    until("playing", || b.why() == Some(Why::Playing));
    assert_eq!((b.stage(), a.shelf.made.load(Ordering::SeqCst)), (Some(Stage::Not), 0));
    a.playing.store(false, Ordering::SeqCst);
    a.turn(vec![b.bg.id()]);
    assert_eq!(a.shelf.made.load(Ordering::SeqCst), 1);
    b.ex.again();
    until("being packed", || b.why() == Some(Why::Making) && b.stage() == Some(Stage::Looking));
    let parts = parts();
    a.has(&list_of(&parts), &parts);
    until("all", || b.stage() == Some(Stage::All));
}

#[test]
fn a_computer_that_plays_asks_nothing_and_stops_what_is_coming() {
    let (a, b) = pair();
    let parts = parts();
    let list = list_of(&parts);
    a.has(&list, &parts);
    b.playing.store(true, Ordering::SeqCst);
    b.ex.want(Some(AVATAR_ID));
    thread::sleep(Duration::from_millis(600));
    assert_eq!((a.shelf.loud.load(Ordering::SeqCst), b.stage()), (0, Some(Stage::Looking)));
    a.line().line.rate.store(1_500_000, Ordering::SeqCst);
    b.playing.store(false, Ordering::SeqCst);
    until("something", || a.sent() > 0);
    b.playing.store(true, Ordering::SeqCst);
    thread::sleep(Duration::from_millis(300));
    let sent = a.sent();
    thread::sleep(Duration::from_millis(900));
    assert_eq!(a.sent(), sent);
    a.line().line.rate.store(0, Ordering::SeqCst);
    b.playing.store(false, Ordering::SeqCst);
    until("all", || b.stage() == Some(Stage::All));
    assert_eq!(b.why(), None);
}

#[test]
fn an_old_one_is_shown_while_the_new_one_is_packed() {
    let (a, b) = pair();
    let mut parts = parts();
    a.has(&list_of(&parts), &parts);
    a.shelf.found.locked().as_mut().unwrap().current = false;
    b.ex.want(Some(AVATAR_ID));
    until("the old one", || b.stage() == Some(Stage::All));
    assert!(a.shelf.made.load(Ordering::SeqCst) > 0);
    parts[4] = noise(77, 100_000);
    let next = list_of(&parts);
    a.has(&next, &parts);
    // (By itself: it is asked often while something is being made.)
    until("the new one", || b.ex.snapshot().is_some_and(|s| s.stage == Stage::All && s.version == Some(next.version())));
    // One that cannot be read there is said so.
    *a.shelf.found.locked() = Some(Found::default());
    a.shelf.cannot.store(true, Ordering::SeqCst);
    b.ex.want(None);
    until("nothing", || b.ex.snapshot().is_none());
    b.ex.want(Some(AVATAR_ID));
    until("unreadable", || b.why() == Some(Why::Unreadable));
    *a.shelf.found.locked() = None;
    b.ex.again();
    until("nowhere", || b.stage() == Some(Stage::Nowhere));
}

#[test]
fn a_full_disk_is_said_before_anything_is_written() {
    let (a, b) = pair();
    let parts = parts();
    a.has(&list_of(&parts), &parts);
    b.room.store(1 << 30, Ordering::SeqCst);
    b.ex.want(Some(AVATAR_ID));
    until("no space", || b.why() == Some(Why::NoSpace));
    assert_eq!(a.sent(), 0);
}

#[test]
fn a_computer_that_is_removed_gets_nothing_more() {
    let (a, b) = pair();
    let parts = parts();
    a.has(&list_of(&parts), &parts);
    a.line().line.rate.store(2_000_000, Ordering::SeqCst);
    b.ex.want(Some(AVATAR_ID));
    until("something", || a.sent() > 0);
    a.turn(vec![]);
    until("the end of it", || b.why().is_some());
    let sent = a.sent();
    b.ex.again();
    thread::sleep(Duration::from_millis(500));
    assert_eq!(a.sent(), sent);
    assert_ne!(b.stage(), Some(Stage::All));
}

fn said(b: &Side, to: DeviceId, body: &[u8]) -> Reply {
    b.bg.block_on(|l| async { l.call(to, AVATAR, body).await }).unwrap()
}

#[test]
fn the_source_answers_numbers_that_cannot_be_with_nothing() {
    let (a, b) = pair();
    let parts = parts();
    let list = list_of(&parts);
    a.has(&list, &parts);
    let version = list.version();
    let bytes = |section, offset, len| said(&b, a.bg.id(), &ask(&Ask::Bytes { version, section, offset, len }));
    let gone = Reply::Ok(answer(Answer::Gone).into());
    assert_eq!(bytes(0, 0, 10), gone, "a version it told nobody of");
    let look = |avatar: &str| said(&b, a.bg.id(), &ask(&Ask::Look { avatar: avatar.into(), have: None }));
    assert!(matches!(look("../../etc"), Reply::Failed(_)) && matches!(look(&format!("avtr_{}", "a".repeat(90))), Reply::Failed(_)));
    assert!(matches!(look(AVATAR_ID), Reply::Ok(_)));
    assert_eq!(bytes(1, 7, 10), Reply::Ok(answer(Answer::Bytes(parts[1][7..17].to_vec())).into()));
    // Up to its end and no further.
    assert_eq!(bytes(1, 138_990, 500), Reply::Ok(answer(Answer::Bytes(parts[1][138_990..].to_vec())).into()));
    for (s, o, n) in [(1, 139_000, 1), (1, u32::MAX, u32::MAX), (10, 0, 1), (u16::MAX, 0, 1), (0, 0, 0), (0, 0, PIECE + 1)] {
        assert!(matches!(bytes(s, o, n), Reply::Failed(_)), "{s} {o} {n}");
    }
    // The file is another one by now.
    let mut other = parts.clone();
    other[3] = noise(50, 10);
    a.has(&list_of(&other), &other);
    assert_eq!(bytes(1, 7, 10), gone);
    // Another format is told which one this is.
    let mut newer = ask(&Ask::Look { avatar: AVATAR_ID.into(), have: None });
    newer[0] += 1;
    let Reply::Ok(told) = said(&b, a.bg.id(), &newer) else { panic!() };
    assert_eq!(told[..4], FORMAT.to_le_bytes());
}

/// A computer that says whatever it likes.
fn against(says: impl Fn(Option<Ask>) -> Vec<u8> + Send + Sync + 'static) -> (Side, Side) {
    let board = MemoryBoard::new();
    let says = Arc::new(says);
    let a = side(&board, 11, 12, |_| {
        Handlers::new().on_request(AVATAR, move |_, body| {
            let out = says(crate::wire::asked(&body));
            async move { Ok(out.into()) }
        })
    });
    let b = side(&board, 12, 11, |ex| ex.handlers(Handlers::new()));
    joined(&a, &b);
    b.ex.want(Some(AVATAR_ID));
    (a, b)
}

#[test]
fn apps_of_different_versions_say_which_is_to_be_updated() {
    for (format, why) in [(FORMAT + 1, Why::UpdateHere), (FORMAT - 1, Why::UpdateThere)] {
        // (Whatever follows the number is not looked at.)
        let (_a, b) = against(move |_| [&format.to_le_bytes()[..], &[9; 40]].concat());
        until("which one", || b.why() == Some(why));
    }
    // One from before all this.
    let board = MemoryBoard::new();
    let a = side(&board, 11, 12, |_| Handlers::new());
    let b = side(&board, 12, 11, |ex| ex.handlers(Handlers::new()));
    joined(&a, &b);
    b.ex.want(Some(AVATAR_ID));
    until("the old one", || b.why() == Some(Why::UpdateThere));
}

#[test]
fn answers_that_are_not_what_was_asked_for_are_refused() {
    let good = Arc::new(parts());
    let list = list_of(&good);
    let bytes = |list: &List| answer(Answer::List(Of::default(), list.bytes().unwrap()));
    let whole = bytes(&list);
    let another = bytes(&List { avatar: "avtr_another".into(), ..list.clone() });
    let large = answer(Answer::List(Of::default(), vec![1; 900_000]));
    let long = whole.iter().copied().chain([0]).collect::<Vec<_>>();
    type Says = Box<dyn Fn(Option<Ask>) -> Vec<u8> + Send + Sync>;
    let always = |b: Vec<u8>| -> Says { Box::new(move |_| b.clone()) };
    let then = |b: Vec<u8>| -> Says {
        let whole = whole.clone();
        Box::new(move |a| if matches!(a, Some(Ask::Look { .. })) { whole.clone() } else { b.clone() })
    };
    let cases: Vec<(&str, Says)> = vec![
        ("another avatar", always(another)),
        ("a list too large", always(large)),
        ("more than the list", always(long)),
        ("no number", always(vec![1, 2])),
        ("nothing at all", then(answer(Answer::Bytes(vec![])))),
        ("more than asked for", then(answer(Answer::Bytes(vec![7; PIECE as usize + 1])))),
        ("other bytes", then(answer(Answer::Bytes(vec![7; 1000])))),
        ("words for bytes", then(answer(Answer::Making))),
    ];
    for (what, says) in cases {
        let (_a, b) = against(says);
        until(what, || b.why() == Some(Why::Broken));
        assert!(!b.dir.path().join("coming").exists(), "{what}");
    }
}

/// The whole way, with an avatar in it: packed on one computer, opened on the other as soon as it can be drawn and again when it is sharp.
#[test]
fn an_avatar_goes_from_one_computer_to_the_other() {
    use orbiters_character::made_up::{character, Build};
    use orbiters_character::packed;
    let (a, b) = pair();
    let mut c = character(Build::DIGITIGRADE);
    c.avatar_id = AVATAR_ID.into();
    let (list, parts) = packed::pack(&c, &|| false).unwrap();
    a.has(&list, &parts);
    a.line().line.rate.store(2_000_000, Ordering::SeqCst);
    b.ex.want(Some(AVATAR_ID));
    let open = || {
        let s = b.ex.snapshot().unwrap();
        let folder = s.folder.unwrap();
        let list = List::read(&fs::read(list_file(&folder, &s.version.unwrap())).unwrap()).unwrap();
        packed::open(&list, &|i| fs::read(part_file(&folder, &list.sections[i].hash)).ok(), &|| false).unwrap()
    };
    until("something to draw", || matches!(b.stage(), Some(Stage::Small | Stage::All)));
    assert_eq!(open().meshes[0].indices, c.meshes[0].indices);
    until("all", || b.stage() == Some(Stage::All));
    let whole = open();
    assert_eq!((whole.pictures[0].width, whole.skeleton.names.len()), (c.pictures[0].width, c.skeleton.names.len()));
}

#[test]
fn words_come_back_as_they_were_said() {
    let of = Of { chosen: true, saved: 7, making: true };
    for a in [
        Answer::Same(of),
        Answer::List(of, vec![1, 2]),
        Answer::Nothing,
        Answer::Making,
        Answer::Playing,
        Answer::Failed,
        Answer::Later,
        Answer::Gone,
        Answer::Bytes(vec![3; 9]),
    ] {
        assert!(matches!(answered(&answer(a.clone())), Read::Of(b) if b == a), "{a:?}");
    }
}

/// `cargo test --release -p orbiters-avatar-link -- --ignored --nocapture how_long`: the design's time line, the line made as slow as
/// one of 100 and of 300 Mbit/s.
#[test]
#[ignore = "a measurement"]
fn how_long_it_takes() {
    for mbit in [100u64, 300, 0] {
        let (a, b) = pair();
        let parts = parts();
        let list = list_of(&parts);
        a.has(&list, &parts);
        a.line().line.rate.store(mbit * 125_000 * 92 / 100, Ordering::SeqCst);
        let mut times = vec![];
        for _ in 0..5 {
            let began = Instant::now();
            b.ex.want(Some(AVATAR_ID));
            until("small", || matches!(b.stage(), Some(Stage::Small | Stage::All)));
            let first = began.elapsed();
            until("all", || b.stage() == Some(Stage::All));
            times.push((first, began.elapsed()));
            b.ex.want(None);
            until("nothing", || b.ex.snapshot().is_none());
        }
        times.sort();
        eprintln!("{mbit} Mbit/s: first {:?}, all {:?} (middle of five)", times[2].0, times[2].1);
    }
}
