//! A phone's media against a computer's stand-in: the real link over loopback, the desktop's own index and file server,
//! made-up files, no server and no person's folder. What happens when a transfer is cut, the computer goes, a member leaves
//! or the phone is full.

use super::media::*;
use orbiters_link::memory::{FixedCost, MemoryBoard, MemoryPeers};
use orbiters_link::{Background, Bind, Config, Handlers, NetworkCost};
use orbiters_pictures::db::Db;
use orbiters_pictures::hashes::{Found, Hashes};
use orbiters_pictures::holder::{Holder, Slot, Thumbnailer};
use orbiters_pictures::Kind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const PHONE: u8 = 1;
const DESK: u8 = 2;

struct Thumbs(AtomicU64);

impl Thumbnailer for Thumbs {
    fn thumbnail(&self, path: &Path, _: Kind) -> Option<Vec<u8>> {
        self.0.fetch_add(1, Ordering::SeqCst);
        let mut out = path.file_name()?.to_string_lossy().into_owned().into_bytes();
        out.resize(2000, 7);
        Some(out)
    }
}

fn start(seed: u8, other: u8, board: &Arc<MemoryBoard>, dir: &Path, slot: &Slot, upload: Option<u64>, cost: Arc<dyn NetworkCost>) -> (Arc<Background>, Arc<MemoryPeers>) {
    let mut config = Config::new([seed; 32], dir.join("blobs"));
    config.bind = Bind::Loopback;
    config.lan_discovery = false;
    config.port_mapping = false;
    config.publish_interval = Duration::from_millis(100);
    config.free_space = Arc::new(|_| Some(1 << 40));
    config.limits.downloads = 4;
    config.limits.upload_bytes_per_sec = upload;
    let peers = MemoryPeers::new([orbiters_link::device_id_of(&[other; 32])]);
    let id = orbiters_link::device_id_of(&[seed; 32]);
    let bg = Background::start(config, peers.clone(), board.device(id), Arc::new(slot.clone()), cost, slot.handlers(Handlers::new())).unwrap();
    (Arc::new(bg), peers)
}

fn key(seed: u8) -> [u8; 32] {
    *orbiters_link::device_id_of(&[seed; 32]).as_bytes()
}

fn name_of(seed: u8) -> String {
    orbiters_sync::DeviceId::from_bytes(key(seed)).to_string()
}

/// The computer: its folder of media, its index, its link.
struct Desk {
    dir: PathBuf,
    slot: Slot,
    db: Arc<Db>,
    thumbs: Arc<Thumbs>,
    bg: Option<Arc<Background>>,
}

struct Rig {
    board: Arc<MemoryBoard>,
    root: tempfile::TempDir,
    desk: Desk,
    phone: Option<Arc<Background>>,
    media: Media,
    metered: Arc<AtomicBool>,
    free: Arc<AtomicU64>,
    changes: Arc<AtomicU64>,
}

fn bytes(seed: u32, len: usize) -> Vec<u8> {
    let mut out = vec![0u8; len];
    blake3::Hasher::new().update(&seed.to_le_bytes()).finalize_xof().fill(&mut out);
    out
}

fn open(root: &Path, limits: Limits, metered: &Arc<AtomicBool>, free: &Arc<AtomicU64>, changes: &Arc<AtomicU64>) -> Media {
    let (m, f, c) = (metered.clone(), free.clone(), changes.clone());
    let phone = Phone { metered: Box::new(move || m.load(Ordering::SeqCst)), free: Box::new(move |_| Some(f.load(Ordering::SeqCst))), changed: Box::new(move || {
        c.fetch_add(1, Ordering::SeqCst);
    }) };
    let p = root.join("phone");
    Media::open(Dirs { cache: p.join("cache"), kept: p.join("documents"), ledger: p.join("ledger") }, &[9; 32], &[key(DESK)], limits, phone).unwrap()
}

impl Rig {
    /// `files`: name, length and when it was taken; the computer sends `upload` bytes a second at most.
    fn new(files: &[(&str, usize, u64)], upload: Option<u64>, limits: Limits) -> Rig {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("desk");
        std::fs::create_dir_all(dir.join("media")).unwrap();
        let db = Arc::new(Db::open(&dir.join("index.db"), &[2; 32]).unwrap());
        let thumbs = Arc::new(Thumbs(AtomicU64::new(0)));
        let (holder, _) = Holder::start(db.clone(), &dir.join("holder"), thumbs.clone());
        let slot = Slot::default();
        slot.set(Some(holder));
        slot.authorize_for(Duration::from_secs(3600));
        let (metered, free, changes) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicU64::new(1 << 40)), Arc::new(AtomicU64::new(0)));
        let media = open(root.path(), limits, &metered, &free, &changes);
        let mut rig = Rig { board: MemoryBoard::new(), desk: Desk { dir, slot, db, thumbs, bg: None }, root, phone: None, media, metered, free, changes };
        rig.hold(files);
        rig.computer_on(upload);
        rig.app_in_front();
        rig.read();
        rig
    }

    fn hold(&self, files: &[(&str, usize, u64)]) {
        let found: Vec<Found> = files
            .iter()
            .enumerate()
            .map(|(n, (name, len, taken))| {
                let path = self.desk.dir.join("media").join(name);
                if !path.exists() {
                    std::fs::write(&path, bytes(n as u32 + 1, *len)).unwrap();
                }
                Found { path, kind: if name.ends_with(".mp4") { Kind::Video } else { Kind::Picture }, taken: *taken, world_id: String::new(), world_name: "Made-up Lounge".into(), instance: None, people: vec![], dims: Some([1920, 1080]) }
            })
            .collect();
        let scanned = Hashes::new(self.desk.db.clone()).scan(&found);
        self.desk.slot.get().unwrap().update(scanned).unwrap();
    }

    fn computer_on(&mut self, upload: Option<u64>) {
        let (bg, _) = start(DESK, PHONE, &self.board, &self.desk.dir, &self.desk.slot, upload, Arc::new(FixedCost::default()));
        self.desk.bg = Some(bg);
        wait("the computer's address", || self.board.payload(&orbiters_link::device_id_of(&[DESK; 32])).is_some());
        if let Some(p) = &self.phone {
            p.signalling_changed();
        }
    }

    fn computer_off(&mut self) {
        let bg = self.desk.bg.take().unwrap();
        assert_eq!(Arc::strong_count(&bg), 1);
        drop(bg);
        self.media.set_computers(vec![self.line(false)]);
    }

    fn line(&self, connected: bool) -> Computer {
        Computer { id: name_of(DESK), name: "Desk PC".into(), connected, line: if connected { "Connected, on your network" } else { "Probably off or asleep, or N4N0 is closed on it" }.into() }
    }

    fn app_in_front(&mut self) {
        let (bg, _) = start(PHONE, DESK, &self.board, &self.root.path().join("phone/cache"), &Slot::default(), None, Arc::new(FixedCost::default()));
        self.phone = Some(bg.clone());
        self.media.set_link(Some(bg));
        self.connect();
    }

    fn app_away(&mut self) {
        self.media.set_link(None);
        self.phone = None;
    }

    fn connect(&self) {
        let bg = self.phone.as_ref().unwrap();
        bg.signalling_changed();
        let desk = orbiters_link::device_id_of(&[DESK; 32]);
        wait("a direct path", || {
            bg.reach_all(Duration::from_millis(200));
            let status = bg.status().borrow().clone();
            matches!(status.peers.get(&desk), Some(orbiters_link::PeerPath::Direct { .. }))
        });
        self.media.set_computers(vec![self.line(true)]);
    }

    fn read(&self) {
        self.media.set_reading(true);
        let remote = self.media.remote();
        let desk = orbiters_link::device_id_of(&[DESK; 32]);
        self.phone.as_ref().unwrap().block_on(|l| orbiters_pictures::client::read_index(l, desk, &remote, 100)).unwrap();
        self.media.set_reading(false);
    }

    fn item(&self, name: &str) -> Item {
        self.media.page(&Filter::default(), 0, 200).into_iter().find(|i| i.name == name).unwrap_or_else(|| panic!("no {name}"))
    }

    fn state(&self, name: &str) -> ItemState {
        self.item(name).state
    }

    fn here(&self, name: &str) -> PathBuf {
        let mut path = PathBuf::new();
        wait(&format!("{name} here ({:?})", self.state(name)), || match self.state(name) {
            ItemState::Here { path: p, .. } => {
                path = p.into();
                true
            }
            ItemState::Failed(why) => panic!("{name}: {why}"),
            _ => false,
        });
        path
    }

    fn original(&self, name: &str) -> Vec<u8> {
        std::fs::read(self.desk.dir.join("media").join(name)).unwrap()
    }
}

fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(40);
    while !done() {
        assert!(Instant::now() < until, "waited for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn everything() -> Limits {
    Limits::default()
}

#[test]
fn one_list_the_newest_first_by_kind_and_by_computer() {
    let r = Rig::new(&[("a.png", 900, 10), ("clip.mp4", 4000, 30), ("b.png", 901, 20)], None, everything());
    let names = |f: &Filter| r.media.page(f, 0, 60).into_iter().map(|i| i.name).collect::<Vec<_>>();
    assert_eq!(names(&Filter::default()), ["clip.mp4", "b.png", "a.png"]);
    assert_eq!(names(&Filter { kinds: Kinds::Photos, ..Default::default() }), ["b.png", "a.png"]);
    assert_eq!(names(&Filter { kinds: Kinds::Videos, ..Default::default() }), ["clip.mp4"]);
    assert_eq!(names(&Filter { from: From::Computer(name_of(DESK)), ..Default::default() }).len(), 3);
    assert!(names(&Filter { from: From::Computer(name_of(PHONE)), ..Default::default() }).is_empty());
    assert!(names(&Filter { from: From::Kept, ..Default::default() }).is_empty());
    assert_eq!(r.media.page(&Filter::default(), 1, 1)[0].name, "b.png");
    let clip = r.item("clip.mp4");
    assert!(clip.video && clip.reachable && clip.computers == ["Desk PC"] && clip.bytes == 4000);
    assert_eq!(r.media.index_of(&Filter::default(), &clip.id), Some(0));
    let s = r.media.summary();
    assert_eq!((s.photos, s.videos, s.kept), (2, 1, 0));
}

/// Only what is on screen is fetched, each once; thumbnails go past their share, and come back when they show again.
#[test]
fn thumbnails_come_for_what_is_on_screen_and_stay_under_their_share() {
    let names: Vec<String> = (0..60).map(|n| format!("p{n:02}.png")).collect();
    let files: Vec<(&str, usize, u64)> = names.iter().enumerate().map(|(n, s)| (s.as_str(), 700 + n, 1000 - n as u64)).collect();
    let r = Rig::new(&files, None, Limits { thumbs: 40_000, ..everything() });
    let page = |from: usize| r.media.page(&Filter::default(), from, 12);
    let show = |from: usize| r.media.visible(&page(from).iter().map(|i| i.id.clone()).collect::<Vec<_>>());
    show(0);
    wait("the first screen", || page(0).iter().all(|i| i.thumb.is_some()));
    assert!(page(12).iter().all(|i| i.thumb.is_none()), "nothing for what is not on screen");
    assert_eq!(r.desk.thumbs.0.load(Ordering::SeqCst), 12);
    for from in [12, 24, 36] {
        show(from);
        wait("the next screen", || page(from).iter().all(|i| i.thumb.is_some()));
    }
    let s = r.media.storage();
    assert!(s.thumbs <= 40_000 && s.thumbs > 20_000, "{s:?}");
    assert!(page(0).iter().all(|i| i.thumb.is_none()), "the oldest went");
    assert_eq!(std::fs::read_dir(r.root.path().join("phone/cache/thumbs")).unwrap().count() as u64, s.thumbs / 2000, "files as the ledger says");
    show(0);
    wait("the first screen again", || page(0).iter().all(|i| i.thumb.is_some()));
    assert!(std::fs::read(page(0)[3].thumb.as_ref().unwrap()).unwrap().starts_with(b"p03.png"), "each its own");
    // No copy of a thumbnail stays among the link's files.
    assert_eq!(std::fs::read_dir(r.root.path().join("phone/cache/blobs")).unwrap().flatten().filter(|e| e.path().is_file()).count(), 0);
}

#[test]
fn an_original_is_opened_then_kept_byte_for_byte() {
    let r = Rig::new(&[("clip.mp4", 3_000_000, 1_700_000_000), ("a.png", 900_000, 10)], None, everything());
    let id = r.item("clip.mp4").id;
    r.media.open_item(&id, false);
    let path = r.here("clip.mp4");
    assert!(path.ends_with("clip.mp4") && path.starts_with(r.root.path().join("phone/cache/opened")), "a player needs its extension: {path:?}");
    assert_eq!(std::fs::read(&path).unwrap(), r.original("clip.mp4"));
    let looked_at = r.media.storage();
    assert_eq!((looked_at.opened, looked_at.kept), (3_000_000, 0));
    r.media.keep(&id, false);
    wait("kept", || matches!(r.state("clip.mp4"), ItemState::Here { kept: true, .. }));
    let kept = r.root.path().join("phone/documents/From my devices/Desk PC/clip.mp4");
    assert_eq!(r.here("clip.mp4"), kept);
    assert_eq!(std::fs::read(&kept).unwrap(), r.original("clip.mp4"));
    assert_eq!(std::fs::metadata(&kept).unwrap().modified().unwrap(), std::time::UNIX_EPOCH + Duration::from_secs(1_700_000_000), "dated when it was taken");
    assert!(!path.exists(), "one copy, not two");
    assert_eq!(r.media.storage(), Storage { thumbs: 0, opened: 0, kept: 3_000_000, kept_count: 1 });
    // Kept without being opened first; and never over a file that is there.
    std::fs::write(r.root.path().join("phone/documents/From my devices/Desk PC/a.png"), b"the person's own").unwrap();
    r.media.keep(&r.item("a.png").id, false);
    assert!(r.here("a.png").ends_with("a (2).png"));
    assert_eq!(std::fs::read(r.here("a.png")).unwrap(), r.original("a.png"));
    assert_eq!(std::fs::read(r.root.path().join("phone/documents/From my devices/Desk PC/a.png")).unwrap(), b"the person's own");
    wait("the count", || r.media.summary().kept == 2);
}

/// The computer goes off in the middle: the item says why it waits, and goes on from the byte it had.
#[test]
fn a_cut_transfer_waits_and_goes_on_from_where_it_was() {
    let mut r = Rig::new(&[("clip.mp4", 12_000_000, 5)], Some(3 << 20), everything());
    let id = r.item("clip.mp4").id;
    r.media.keep(&id, false);
    wait("some of it", || matches!(r.state("clip.mp4"), ItemState::Fetching { done, .. } if done > 4_000_000));
    r.computer_off();
    let mut had = 0;
    wait("it waits", || match r.state("clip.mp4") {
        ItemState::Waiting { done, total: 12_000_000, why } if why.starts_with("Desk PC: ") => {
            assert_eq!(why, "Desk PC: Probably off or asleep, or N4N0 is closed on it");
            had = done;
            true
        }
        _ => false,
    });
    assert!(had > 4_000_000 && had < 12_000_000, "{had}");
    r.computer_on(None);
    r.connect();
    let sent = r.desk.bg.as_ref().unwrap().block_on(|l| std::future::ready(l.counters()));
    let path = r.here("clip.mp4");
    assert_eq!(std::fs::read(path).unwrap(), r.original("clip.mp4"));
    let again = sent.blob_bytes_sent.load(Ordering::SeqCst);
    assert!(again <= 12_000_000 - had, "only the rest was sent: {again} after {had}");
}

/// The app leaves the screen in the middle (iOS suspends it): the same when it is back.
#[test]
fn a_transfer_goes_on_when_the_app_is_back() {
    let mut r = Rig::new(&[("clip.mp4", 8_000_000, 5)], Some(3 << 20), everything());
    r.media.open_item(&r.item("clip.mp4").id, false);
    wait("some of it", || matches!(r.state("clip.mp4"), ItemState::Fetching { done, .. } if done > 1_000_000));
    r.app_away();
    wait("it waits", || matches!(r.state("clip.mp4"), ItemState::Waiting { done, .. } if done > 1_000_000));
    r.app_in_front();
    assert_eq!(std::fs::read(r.here("clip.mp4")).unwrap(), r.original("clip.mp4"));
}

/// Looking at the next one stops the last one, unless it is to be kept; nothing it had is lost.
#[test]
fn looking_at_another_stops_what_was_only_looked_at() {
    let r = Rig::new(&[("one.mp4", 30_000_000, 5), ("two.mp4", 31_000_000, 4), ("s.png", 900, 3)], Some(6 << 20), everything());
    let (one, two) = (r.item("one.mp4").id, r.item("two.mp4").id);
    r.media.open_item(&one, false);
    wait("some of it", || matches!(r.state("one.mp4"), ItemState::Fetching { done, .. } if done > 1_000_000));
    r.media.open_item(&two, false);
    wait("the first stopped", || r.state("one.mp4") == ItemState::There);
    assert!(r.media.storage().opened > 1_000_000, "what came is there for the next time");
    r.media.keep(&two, false);
    r.media.close_item();
    std::thread::sleep(Duration::from_millis(500));
    assert!(matches!(r.state("two.mp4"), ItemState::Fetching { .. }), "to be kept: it goes on");
    r.media.cancel(&two);
    wait("cancelled", || r.state("two.mp4") == ItemState::There);
}

#[test]
fn the_phone_s_space_is_kept_under_its_share_and_never_filled() {
    let files: Vec<(String, usize, u64)> = (0..6).map(|n| (format!("p{n}.png"), 1_000_000 + n, 10 - n as u64)).collect();
    let files: Vec<(&str, usize, u64)> = files.iter().map(|f| (f.0.as_str(), f.1, f.2)).collect();
    let r = Rig::new(&files, None, Limits { opened: 2_500_000, ask: 2_000_000, ..everything() });
    r.media.keep(&r.item("p0.png").id, false);
    r.here("p0.png");
    for n in 1..5 {
        r.media.open_item(&r.item(&format!("p{n}.png")).id, false);
        r.here(&format!("p{n}.png"));
    }
    let s = r.media.storage();
    assert!(s.opened <= 2_500_000 && s.opened > 1_000_000, "{s:?}");
    assert_eq!(r.state("p1.png"), ItemState::There, "the one seen longest ago went");
    assert!(matches!(r.state("p4.png"), ItemState::Here { kept: false, .. }));
    assert!(matches!(r.state("p0.png"), ItemState::Here { kept: true, .. }), "what is kept does not count and never goes");
    // Nearly full: nothing is begun, and it says how much to free.
    r.free.store((1 << 30) - 50_000_000, Ordering::SeqCst);
    r.media.open_item(&r.item("p5.png").id, false);
    wait("refused", || matches!(r.state("p5.png"), ItemState::Failed(_)));
    assert_eq!(r.state("p5.png"), ItemState::Failed("Not enough space on this phone. Free up 52 MB".into()));
    r.free.store(1 << 40, Ordering::SeqCst);
    // Room again: the same press works.
    r.media.open_item(&r.item("p5.png").id, false);
    r.here("p5.png");
    // Cleared by the person: what is looked at and what is kept stay.
    r.media.clear();
    wait("cleared", || r.media.storage().opened == 1_000_005);
    assert_eq!(r.media.storage().kept, 1_000_000);
    assert!(r.changes.load(Ordering::SeqCst) > 0);
}

#[test]
fn a_large_one_and_mobile_data_are_asked_about_first() {
    let r = Rig::new(&[("long.mp4", 3_000_000, 5), ("a.png", 900, 3)], None, Limits { ask: 2_000_000, ..everything() });
    let long = r.item("long.mp4").id;
    r.media.open_item(&long, false);
    assert_eq!(r.state("long.mp4"), ItemState::Question("It is large: 3 MB. Fetch it?".into()));
    r.metered.store(true, Ordering::SeqCst);
    r.media.open_item(&r.item("a.png").id, false);
    assert_eq!(r.state("a.png"), ItemState::Question("This phone is on mobile data. Fetch 1 KB?".into()));
    r.media.open_item(&long, true);
    r.here("long.mp4");
    assert!(matches!(r.state("long.mp4"), ItemState::Here { .. }));
}

/// The computer is no longer one of the member's devices: its list goes, what is here stays and still opens.
#[test]
fn a_removed_computer_leaves_only_what_is_here() {
    let r = Rig::new(&[("kept.mp4", 5000, 5), ("seen.png", 4000, 4), ("never.png", 3000, 3)], None, everything());
    r.media.keep(&r.item("kept.mp4").id, false);
    r.here("kept.mp4");
    r.media.open_item(&r.item("seen.png").id, false);
    r.here("seen.png");
    wait("settled", || r.media.summary().kept == 1);
    r.media.set_others(&[]);
    r.media.set_computers(vec![]);
    let names: Vec<String> = r.media.page(&Filter::default(), 0, 60).into_iter().map(|i| i.name).collect();
    assert_eq!(names, ["kept.mp4", "seen.png"]);
    let kept = r.item("kept.mp4");
    assert!(kept.computers.is_empty() && !kept.reachable && matches!(kept.state, ItemState::Here { kept: true, .. }));
}

/// A new run of the app finds what is here, also when the system moved the app's folders; a file the person deleted is
/// there to fetch again.
#[test]
fn another_run_finds_what_is_here() {
    let mut r = Rig::new(&[("kept.mp4", 5000, 5), ("seen.png", 4000, 4), ("gone.png", 3000, 3)], None, everything());
    for name in ["kept.mp4", "gone.png"] {
        r.media.keep(&r.item(name).id, false);
        r.here(name);
    }
    r.media.open_item(&r.item("seen.png").id, false);
    r.here("seen.png");
    r.app_away();
    let away = r.root.path().join("elsewhere");
    drop(std::mem::replace(&mut r.media, open(&r.root.path().join("spare"), everything(), &r.metered, &r.free, &r.changes)));
    std::thread::sleep(Duration::from_millis(300));
    std::fs::create_dir_all(&away).unwrap();
    std::fs::rename(r.root.path().join("phone"), away.join("phone")).unwrap();
    std::fs::remove_file(away.join("phone/documents/From my devices/Desk PC/gone.png")).unwrap();
    let again = open(&away, everything(), &r.metered, &r.free, &r.changes);
    let items = again.page(&Filter::default(), 0, 10);
    let state = |n: &str| items.iter().find(|i| i.name == n).unwrap().state.clone();
    assert_eq!(state("kept.mp4"), ItemState::Here { path: away.join("phone/documents/From my devices/Desk PC/kept.mp4").display().to_string(), kept: true });
    assert!(matches!(state("seen.png"), ItemState::Here { kept: false, path } if Path::new(&path).is_file()));
    assert_eq!(state("gone.png"), ItemState::There);
}

/// A list of thousands: its order is what stays in memory, a screen of it is read at once.
#[test]
fn five_thousand_items_page_quickly() {
    let r = Rig::new(&[("a.png", 900, 3)], None, everything());
    let entries: Vec<(orbiters_pictures::Entry, PathBuf)> = (0..5000u32)
        .map(|n| {
            let mut id = [3u8; 32];
            id[..4].copy_from_slice(&n.to_be_bytes());
            (orbiters_pictures::Entry { id, kind: if n % 10 == 0 { Kind::Video } else { Kind::Picture }, name: format!("VRChat_{n}.png"), taken: 1_700_000_000 + u64::from(n), world_id: String::new(), world_name: format!("World {n}"), instance: None, people: vec!["Invented Person".into(); 8], bytes: 3_000_000, dims: None, thumb: None, duration_s: 0 }, PathBuf::from("/nowhere"))
        })
        .collect();
    let mut index = orbiters_pictures::LocalIndex::open(Arc::new(Db::in_memory(&[5; 32])));
    index.update(entries).unwrap();
    let remote = r.media.remote();
    let other = key(7);
    {
        let mut m = remote.lock().unwrap();
        loop {
            let page = index.page(&m.ask_for(&other));
            if !m.apply(&other, page).unwrap() {
                break;
            }
        }
    }
    let t = Instant::now();
    r.media.set_reading(false);
    let ordered = t.elapsed();
    let f = Filter::default();
    assert_eq!(r.media.count(&f), 5001);
    let t = Instant::now();
    let mut seen = 0;
    for offset in (0..5001).step_by(60) {
        seen += r.media.page(&f, offset, 60).len();
    }
    let paged = t.elapsed();
    assert_eq!(seen, 5001);
    println!("MEASURE 5000 items: put in order in {ordered:?}, read page by page (84 pages) in {paged:?}");
    assert_eq!(r.media.page(&f, 0, 1)[0].name, "VRChat_4999.png");
}
