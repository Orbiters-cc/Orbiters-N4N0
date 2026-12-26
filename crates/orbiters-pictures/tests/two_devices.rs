//! Two (or three) devices in one test, each with the real link over loopback, its own key and temporary folders, the
//! in-memory device list and mailbox of `orbiters_link::memory`, and made-up pictures: the index, thumbnails, originals
//! and whole 3D captures across them, and what happens when a read or a transfer is cut by a crash, a lost connection
//! or a removal. Nothing touches the person's folders; nothing goes through a server.

use orbiters_test_disk as _;
use orbiters_link::memory::{FixedCost, MemoryBoard, MemoryPeers};
use orbiters_link::{Bind, Config, DeviceId, Handlers, Link, RelayPolicy};
use orbiters_pictures::client::{self, Arrived, ClientError};
use orbiters_pictures::db::Db;
use orbiters_pictures::hashes::{Found, Hashes};
use orbiters_pictures::holder::{Holder, Slot, Thumbnailer};
use orbiters_pictures::remote::RemoteStore;
use orbiters_pictures::{capture, Entry, Kind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct MadeUpThumbs(AtomicU64);

impl Thumbnailer for MadeUpThumbs {
    fn thumbnail(&self, path: &Path, kind: Kind) -> Option<Vec<u8>> {
        self.0.fetch_add(1, Ordering::Relaxed);
        let mut out = b"THUMB".to_vec();
        out.extend_from_slice(path.file_name()?.to_string_lossy().as_bytes());
        out.extend_from_slice(&[kind as u8; 2000]);
        Some(out)
    }
}

struct Dev {
    link: Link,
    peers: Arc<MemoryPeers>,
    slot: Slot,
    db: Arc<Db>,
    thumbs: Arc<MadeUpThumbs>,
    dir: tempfile::TempDir,
    _holder_thread: Option<std::thread::JoinHandle<()>>,
}

impl Dev {
    fn id(&self) -> DeviceId {
        self.link.id()
    }
    fn blobs(&self) -> PathBuf {
        self.dir.path().join("blobs")
    }
    fn holder(&self) -> Arc<Holder> {
        self.slot.get().unwrap()
    }
}

fn id_of(seed: u8) -> DeviceId {
    iroh::SecretKey::from_bytes(&[seed; 32]).public()
}

async fn dev(seed: u8, board: &Arc<MemoryBoard>, approved: &[u8], bind: Bind, relay: RelayPolicy, upload: Option<u64>) -> Dev {
    let dir = tempfile::tempdir().unwrap();
    let mut config = Config::new([seed; 32], dir.path().join("blobs"));
    config.bind = bind;
    config.relay = relay;
    config.lan_discovery = false;
    config.port_mapping = false;
    config.publish_interval = Duration::from_millis(200);
    config.insecure_relay_tls_for_tests = true;
    config.free_space = Arc::new(|_| Some(1 << 40));
    config.limits.requests_per_sec = 100_000;
    config.limits.request_burst = 100_000;
    config.limits.inflight_per_device = 64;
    config.limits.upload_bytes_per_sec = upload;
    let peers = MemoryPeers::new(approved.iter().map(|s| id_of(*s)));
    let slot = Slot::default();
    let thumbs = Arc::new(MadeUpThumbs(AtomicU64::new(0)));
    let db = Arc::new(Db::open(&dir.path().join("pictures.db"), &[seed; 32]).unwrap());
    let (holder, thread) = Holder::start(db.clone(), &dir.path().join("holder"), thumbs.clone());
    slot.set(Some(holder));
    slot.authorize_for(Duration::from_secs(3600));
    let link = Link::start(config, peers.clone(), board.device(id_of(seed)), Arc::new(slot.clone()), Arc::new(FixedCost::default()), slot.handlers(Handlers::new())).await.unwrap();
    Dev { link, peers, slot, db, thumbs, dir, _holder_thread: Some(thread) }
}

async fn pair(board: &Arc<MemoryBoard>) -> (Dev, Dev) {
    let a = dev(1, board, &[2], Bind::Loopback, RelayPolicy::Off, None).await;
    let b = dev(2, board, &[1], Bind::Loopback, RelayPolicy::Off, None).await;
    a.link.add_address(b.link.addr());
    b.link.add_address(a.link.addr());
    (a, b)
}

/// A file of `len` made-up bytes (different for each seed).
fn picture(dir: &Path, name: &str, len: usize, seed: u32) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let path = dir.join(name);
    let mut x = blake3::Hasher::new_keyed(&[seed as u8; 32]);
    x.update(&seed.to_le_bytes());
    let mut out = vec![0u8; len];
    x.finalize_xof().fill(&mut out);
    std::fs::write(&path, out).unwrap();
    path
}

fn found(path: PathBuf, kind: Kind, n: u64) -> Found {
    Found {
        path,
        kind,
        taken: 1_790_000_000 + n,
        world_id: "wrld_00000000-1111-2222-3333-444444444444".into(),
        world_name: "Made-up Lounge".into(),
        instance: Some("4242~private(usr_00000000-0000-0000-0000-000000000001)".into()),
        people: vec!["Alex Example".into(), "Sam Sample".into()],
        dims: Some([1920, 1080]),
    }
}

/// `n` made-up pictures and one 3D capture in `dev`'s folder, indexed by its holder; their entries.
fn fill(dev: &Dev, n: u32, size: usize) -> Vec<Entry> {
    let pics = dev.dir.path().join("VRChat");
    let mut all: Vec<Found> = (0..n).map(|i| found(picture(&pics, &format!("VRChat_{i}.png"), size, i + 1000 * dev.dir.path().to_string_lossy().len() as u32), Kind::Picture, i as u64)).collect();
    let cap = dev.dir.path().join("captures").join("session-made-up");
    std::fs::create_dir_all(cap.join("frames")).unwrap();
    std::fs::write(cap.join(capture::MANIFEST_FILE), format!("{{\"session\":\"{}\"}}", dev.dir.path().display())).unwrap();
    picture(&cap.join("frames"), "0001.qoi", 300_000, 77);
    picture(&cap, "picture.qoi", 20_000, 78);
    all.push(found(cap, Kind::Capture, 10_000));
    let scanned = Hashes::new(dev.db.clone()).scan(&all);
    let entries: Vec<Entry> = scanned.entries.iter().map(|e| e.0.clone()).collect();
    dev.holder().update(scanned).unwrap();
    entries
}

fn store_of(dir: &Path, peers: &[&Dev]) -> Mutex<RemoteStore> {
    let keys: Vec<[u8; 32]> = peers.iter().map(|d| *d.id().as_bytes()).collect();
    Mutex::new(RemoteStore::open(Arc::new(Db::open(&dir.join("remote.db"), &[42; 32]).unwrap()), &keys))
}

/// The two folders a receiving test places into, and its store for staging.
fn dests(dir: &Path) -> (orbiters_pictures::place::Dest, orbiters_pictures::place::Dest, Arc<Db>) {
    let root = orbiters_pictures::place::safe_dir(dir, &["From my devices"]).unwrap();
    let device = orbiters_pictures::place::safe_dir(&root, &["Desk PC"]).unwrap();
    (root, device, Arc::new(Db::in_memory(&[43; 32])))
}

const FREE: &(dyn Fn(&Path) -> Option<u64> + Sync) = &|_| Some(1 << 40);

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pictures_thumbnails_originals_and_a_whole_capture_go_directly_between_two_devices() {
    let board = MemoryBoard::new();
    let (a, b) = pair(&board).await;
    let on_b = fill(&b, 20, 60_000);
    let local_a = tempfile::tempdir().unwrap();
    let store = store_of(local_a.path(), &[&b]);
    assert!(client::read_index(&a.link, b.id(), &store, 100).await.unwrap(), "read to the head");
    // One of b's pictures is here too (the same bytes): it is one tile, the one here.
    let here = on_b[3].id;
    let tiles = store.lock().unwrap().tiles(&|id| *id == here);
    assert_eq!(tiles.len(), on_b.len() - 1);
    assert!(tiles.iter().all(|t| t.holders == vec![*b.id().as_bytes()]));
    // "Who was there" and the world come from the index alone.
    let t = &tiles[0];
    assert_eq!(t.entry.people, vec!["Alex Example".to_string(), "Sam Sample".to_string()]);
    assert_eq!(t.entry.world_name, "Made-up Lounge");

    // A thumbnail: asked, made on b (once), fetched as a blob, verified.
    let pic = on_b.iter().find(|e| e.kind == Kind::Picture).unwrap().clone();
    let holders = [*b.id().as_bytes()];
    let mut thumb = Err(ClientError::NotYet);
    for _ in 0..1000 {
        thumb = client::thumbnail(&a.link, &holders, &pic).await;
        if thumb != Err(ClientError::NotYet) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let (_, thumb) = thumb.unwrap();
    assert!(std::fs::read(&thumb).unwrap().starts_with(b"THUMB"));
    assert_eq!(b.thumbs.0.load(Ordering::Relaxed), 1);

    // The original, into From my devices/<device>, never over a file there.
    let (root, device, sdb) = dests(local_a.path());
    std::fs::write(device.join(&pic.name), b"a file of the person's").unwrap();
    let progress = Mutex::new(Vec::new());
    let arrived = client::original(&a.link, &holders, &pic, orbiters_link::FetchReason::Asked, &a.blobs(), &device, FREE, &|d, t| progress.lock().unwrap().push((d, t))).await.unwrap();
    let Arrived::Picture(blob, from) = arrived else { panic!() };
    assert_eq!(from, holders.to_vec(), "the device it came from");
    let placed = client::place_picture(&sdb, &blob, &pic.id, &root, &device, &pic.name, &|| false, &|| true).unwrap();
    assert_ne!(placed, device.join(&pic.name));
    assert_eq!(std::fs::read(device.join(&pic.name)).unwrap(), b"a file of the person's");
    assert_eq!(*blake3::hash(&std::fs::read(&placed).unwrap()).as_bytes(), pic.id);
    assert_eq!(progress.lock().unwrap().last(), Some(&(pic.bytes, pic.bytes)));
    assert!(!a.blobs().join(orbiters_pictures::hex(&pic.id)).exists(), "moved out of the blob folder");

    // The 3D capture: its file list made on b, every file verified, the folder appearing only whole.
    let cap = on_b.iter().find(|e| e.kind == Kind::Capture).unwrap().clone();
    let arrived = client::original(&a.link, &holders, &cap, orbiters_link::FetchReason::Asked, &a.blobs(), &device, FREE, &|_, _| {}).await.unwrap();
    let Arrived::Capture(manifest, _) = arrived else { panic!() };
    let folder = client::place_capture(&sdb, &manifest, &a.blobs(), &root, &device, &cap.name, &|p| p.join(capture::MANIFEST_FILE).is_file(), &|| false, &|| true).unwrap();
    let rebuilt = capture::build(&folder, &mut |p, _| orbiters_pictures::fsx::hash_file(p)).unwrap();
    assert_eq!(rebuilt.id(), cap.id, "the copy is the capture, every file");
    assert_eq!(std::fs::read(folder.join("frames/0001.qoi")).unwrap().len(), 300_000);
    assert!(std::fs::read_dir(root.join(".incoming")).unwrap().next().is_none(), "its staging folder went");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_capture_that_does_not_fit_is_refused_before_its_first_byte() {
    let board = MemoryBoard::new();
    let (a, b) = pair(&board).await;
    let on_b = fill(&b, 1, 1000);
    let cap = on_b.iter().find(|e| e.kind == Kind::Capture).unwrap().clone();
    let holders = [*b.id().as_bytes()];
    let got = client::original(&a.link, &holders, &cap, orbiters_link::FetchReason::Asked, &a.blobs(), &a.blobs(), &|_| Some(100), &|_, _| {}).await;
    assert!(matches!(got, Err(ClientError::NoSpace { .. })), "{:?}", got.err());
    assert_eq!(a.link.counters().blob_bytes_received.load(Ordering::Relaxed) as usize, b.holder().manifest(&cap.id).unwrap().to_bytes().len(), "only its file list");
}

/// 10 000 pictures' index read across, cut by a crash after its first page and by a lost connection, then read to the
/// end; and the numbers the report gives (index size, exchange time, thumbnail time on loopback).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ten_thousand_pictures_index_survives_a_crash_and_a_lost_connection() {
    let board = MemoryBoard::new();
    let (a, b) = pair(&board).await;
    let found: Vec<(Entry, PathBuf)> = (0..10_000u32)
        .map(|n| {
            let mut id = [0u8; 32];
            id[..4].copy_from_slice(&n.to_be_bytes());
            id[31] = 9;
            let e = Entry {
                id,
                kind: Kind::Picture,
                name: format!("VRChat_2026-11-{:02}_{:02}-{:02}-{:02}.{:03}_2560x1440.png", n % 28 + 1, n % 24, n % 60, n % 59, n % 1000),
                taken: 1_790_000_000 + n as u64 * 37,
                world_id: format!("wrld_{:08x}-1111-2222-3333-444444444444", n % 300),
                world_name: format!("Made-up World {}", n % 300),
                instance: Some(format!("{}~private(usr_00000000-0000-0000-0000-{:012})~region(eu)", 10_000 + n % 900, n % 50)),
                people: (0..(n % 12)).map(|p| format!("Invented Person {p}")).collect(),
                bytes: 4_000_000,
                dims: Some([2560, 1440]),
                duration_s: 0, thumb: None,
            };
            (e, PathBuf::from(format!("C:/made-up/{n}.png")))
        })
        .collect();
    b.holder().update(orbiters_pictures::hashes::Scanned { entries: found, captures: vec![] }).unwrap();
    let local = tempfile::tempdir().unwrap();
    // The first page, then a crash (the store is dropped after its write).
    {
        let store = store_of(local.path(), &[&b]);
        assert!(!client::read_index(&a.link, b.id(), &store, 1).await.unwrap());
        drop(store); // every page is written with its cursor
    }
    let store = store_of(local.path(), &[&b]);
    assert!(store.lock().unwrap().ask_for(b.id().as_bytes()).after > 0, "resumed, not started over");
    // The connection is lost between two pages: the next ask dials again.
    a.link.disconnect(b.id());
    assert!(client::read_index(&a.link, b.id(), &store, 1000).await.unwrap());
    assert_eq!(store.lock().unwrap().entries_of(b.id().as_bytes()), 10_000);

    // Measured: a whole read from nothing, and how large the index is on the wire and on disk.
    let fresh = tempfile::tempdir().unwrap();
    let store = store_of(fresh.path(), &[&b]);
    let t = Instant::now();
    assert!(client::read_index(&a.link, b.id(), &store, 1000).await.unwrap());
    let took = t.elapsed();
    let wire: usize = {
        let index = b.holder();
        let index = index.index();
        let mut after = 0;
        let mut total = 0;
        loop {
            let p = index.page(&orbiters_pictures::wire::IndexAsk { v: 1, generation: index.generation(), after, max_bytes: orbiters_pictures::wire::MAX_PAGE, fresh: true, start: index.head() });
            total += orbiters_pictures::wire::encode(&p).len();
            after = p.next;
            if !p.more {
                break total;
            }
        }
    };
    let on_disk: u64 = std::fs::read_dir(fresh.path()).unwrap().flatten().map(|e| e.metadata().unwrap().len()).sum();
    println!("MEASURE index of 10000 pictures: {wire} bytes on the wire, {on_disk} bytes kept, read whole in {took:?} (loopback)");

    // Thumbnails: 50 made and fetched, one after another.
    let entries: Vec<Entry> = store.lock().unwrap().tiles(&|_| false).into_iter().take(50).map(|t| t.entry).collect();
    // Real files for them on b (the made-up paths do not exist): a small picture each.
    let real: Vec<(Entry, PathBuf)> = (0..50u32)
        .map(|n| {
            let p = picture(&b.dir.path().join("thumbs-src"), &format!("{n}.png"), 30_000, n + 5);
            let mut e = entries[n as usize].clone();
            e.id = *blake3::hash(&std::fs::read(&p).unwrap()).as_bytes();
            (e, p)
        })
        .collect();
    b.holder().update(orbiters_pictures::hashes::Scanned { entries: real.clone(), captures: vec![] }).unwrap();
    let holders = [*b.id().as_bytes()];
    let t = Instant::now();
    for (e, _) in &real {
        loop {
            match client::thumbnail(&a.link, &holders, e).await {
                Ok(_) => break,
                Err(ClientError::NotYet) => tokio::time::sleep(Duration::from_millis(2)).await,
                Err(other) => panic!("{other:?}"),
            }
        }
    }
    println!("MEASURE 50 thumbnails asked, made and fetched on loopback in {:?} ({:?} each)", t.elapsed(), t.elapsed() / 50);
    // Seen again: from the holder's cache, not made twice.
    assert_eq!(b.thumbs.0.load(Ordering::Relaxed), 50);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_device_removed_mid_read_and_mid_transfer_gets_nothing_more() {
    let board = MemoryBoard::new();
    let a = dev(1, &board, &[2], Bind::Loopback, RelayPolicy::Off, None).await;
    // b sends slowly (1 MB/s) so that the removal falls in the middle of a transfer.
    let b = dev(2, &board, &[1], Bind::Loopback, RelayPolicy::Off, Some(1 << 20)).await;
    a.link.add_address(b.link.addr());
    b.link.add_address(a.link.addr());
    let on_b = fill(&b, 1, 4 << 20);
    let local = tempfile::tempdir().unwrap();
    let store = store_of(local.path(), &[&b]);
    assert!(client::read_index(&a.link, b.id(), &store, 10).await.unwrap());
    let pic = on_b.iter().find(|e| e.kind == Kind::Picture).unwrap().clone();
    let holders = [*b.id().as_bytes()];
    let root = local.path().join("From my devices");
    let blobs = a.blobs();
    // Removed as soon as some of it is there.
    let some = tokio::sync::Notify::new();
    let arrives = |done: u64, _: u64| {
        if done > 0 {
            some.notify_one();
        }
    };
    let fetch = async {
        let got = client::original(&a.link, &holders, &pic, orbiters_link::FetchReason::Asked, &blobs, &blobs, FREE, &arrives).await;
        // (one that failed before that is no reason to wait)
        some.notify_one();
        got
    };
    let remove = async {
        some.notified().await;
        b.peers.remove(&a.id());
        b.link.peers_changed();
    };
    let (got, ()) = tokio::join!(fetch, remove);
    assert!(got.is_err(), "the transfer ended with the removal");
    let sent = b.link.counters().blob_bytes_sent.load(Ordering::Relaxed);
    assert!(sent < pic.bytes, "{sent} of {} sent", pic.bytes);
    assert!(!root.exists() || std::fs::read_dir(&root).unwrap().next().is_none(), "nothing placed");
    // Nothing more: no page, no byte, no "have these ready".
    assert!(matches!(client::read_index(&a.link, b.id(), &store, 10).await, Err(ClientError::Offline)));
    assert!(client::thumbnail(&a.link, &holders, &pic).await.is_err());
    assert_eq!(b.link.counters().blob_bytes_sent.load(Ordering::Relaxed), sent);
    // And a removing a: its tiles of b go, with b's file.
    a.peers.remove(&b.id());
    a.link.peers_changed();
    store.lock().unwrap().forget_others(&[]);
    let _ = root;
    assert!(store.lock().unwrap().tiles(&|_| false).is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_interrupted_original_resumes_and_a_cancel_places_nothing() {
    let board = MemoryBoard::new();
    let a = dev(1, &board, &[2], Bind::Loopback, RelayPolicy::Off, None).await;
    let b = dev(2, &board, &[1], Bind::Loopback, RelayPolicy::Off, Some(2 << 20)).await;
    a.link.add_address(b.link.addr());
    b.link.add_address(a.link.addr());
    let on_b = fill(&b, 1, 5 << 20);
    let pic = on_b.iter().find(|e| e.kind == Kind::Picture).unwrap().clone();
    let holders = [*b.id().as_bytes()];
    let blobs = a.blobs();
    // Cancelled once some of it is there (the person pressed Cancel, or the app quit): dropping the future.
    let some = tokio::sync::Notify::new();
    let arrives = |done: u64, _: u64| {
        if done > 0 {
            some.notify_one();
        }
    };
    tokio::select! {
        got = client::original(&a.link, &holders, &pic, orbiters_link::FetchReason::Asked, &blobs, &blobs, FREE, &arrives) => panic!("it ended before: {}", got.is_ok()),
        () = some.notified() => {}
    }
    let part = client::partial_of(&a.blobs(), &pic.id);
    let kept = std::fs::metadata(&part).map_or(0, |m| m.len());
    assert!(kept > 0 && kept < pic.bytes, "{kept}");
    // Again: only what was missing is sent.
    a.link.disconnect(b.id());
    let before = b.link.counters().blob_bytes_sent.load(Ordering::Relaxed);
    let arrived = client::original(&a.link, &holders, &pic, orbiters_link::FetchReason::Asked, &a.blobs(), &a.blobs(), FREE, &|_, _| {}).await.unwrap();
    let resent = b.link.counters().blob_bytes_sent.load(Ordering::Relaxed) - before;
    assert!(resent <= pic.bytes - kept + (1 << 20), "resent {resent} of {} with {kept} kept", pic.bytes);
    let Arrived::Picture(p, _) = arrived else { panic!() };
    assert_eq!(*blake3::hash(&std::fs::read(p).unwrap()).as_bytes(), pic.id);
}

/// The owner's rule, proven on a connection that can only ever be relayed: not one index entry, thumbnail or picture
/// byte goes over it (the relay is in this test; Orbiters runs none by default, and the server is never asked).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nothing_of_a_picture_or_its_index_takes_a_relayed_path() {
    let (map, url, relay) = iroh::test_utils::run_relay_server().await.unwrap();
    let board = MemoryBoard::new();
    let a = dev(1, &board, &[2], Bind::RelayOnlyForTests, RelayPolicy::Test(map.clone()), None).await;
    let b = dev(2, &board, &[1], Bind::RelayOnlyForTests, RelayPolicy::Test(map.clone()), None).await;
    a.link.endpoint_for_tests().online().await;
    b.link.endpoint_for_tests().online().await;
    a.link.add_address(iroh::EndpointAddr::from_parts(b.id(), [iroh::TransportAddr::Relay(url.clone())]));
    let on_b = fill(&b, 5, 200_000);
    // The connection exists (small RPC may be relayed).
    assert!(matches!(a.link.call(b.id(), orbiters_link::wire::PING, &[]).await, Ok(orbiters_link::Reply::Ok(_))));
    let relayed_before = relay.metrics().server.bytes_sent.get();
    let local = tempfile::tempdir().unwrap();
    let store = store_of(local.path(), &[&b]);
    assert_eq!(client::read_index(&a.link, b.id(), &store, 10).await, Err(ClientError::NotDirect));
    assert!(store.lock().unwrap().tiles(&|_| false).is_empty(), "no entry arrived");
    let holders = [*b.id().as_bytes()];
    let pic = on_b[0].clone();
    assert_eq!(client::thumbnail(&a.link, &holders, &pic).await.err(), Some(ClientError::NotDirect));
    let got = client::original(&a.link, &holders, &pic, orbiters_link::FetchReason::Asked, &a.blobs(), &a.blobs(), FREE, &|_, _| {}).await;
    assert_eq!(got.err(), Some(ClientError::NotDirect));
    assert_eq!(b.link.counters().blob_bytes_sent.load(Ordering::Relaxed), 0);
    assert_eq!(b.thumbs.0.load(Ordering::Relaxed), 0, "not even a thumbnail made");
    let relayed = relay.metrics().server.bytes_sent.get() - relayed_before;
    // The index pages alone of 5 entries would be ~1.5 KB, the pictures 1 MB: the relay carried only handshakes and refusals.
    assert!(relayed < 32 * 1024, "the relay carried {relayed} bytes");
    let page_bytes = orbiters_pictures::wire::encode(&b.holder().page(&orbiters_pictures::wire::IndexAsk { v: 1, generation: 0, after: 0, max_bytes: 1 << 20, fresh: false, start: 0 }));
    let names_seen = on_b.iter().any(|e| page_bytes.windows(e.name.len()).any(|w| w == e.name.as_bytes()));
    assert!(names_seen, "the page does carry names (so the refusal above is what kept them off the relay)");
}

/// Another member's device (not in the roster) is refused before any byte of ours: no page.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_device_of_another_member_reads_nothing() {
    let board = MemoryBoard::new();
    let b = dev(2, &board, &[1], Bind::Loopback, RelayPolicy::Off, None).await;
    let stranger = dev(3, &board, &[2], Bind::Loopback, RelayPolicy::Off, None).await;
    stranger.link.add_address(b.link.addr());
    fill(&b, 2, 1000);
    let local = tempfile::tempdir().unwrap();
    let store = store_of(local.path(), &[&b]);
    assert_eq!(client::read_index(&stranger.link, b.id(), &store, 10).await, Err(ClientError::Offline));
    assert!(store.lock().unwrap().tiles(&|_| false).is_empty());
    assert_eq!(b.link.counters().requests_served.load(Ordering::Relaxed), 0);
}

/// A device whose answers are made by the test: its handlers and the files it serves.
async fn raw(seed: u8, board: &Arc<MemoryBoard>, approved: &[u8], handlers: Handlers, source: Arc<orbiters_link::memory::MemorySource>) -> (Link, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let mut config = Config::new([seed; 32], dir.path().join("blobs"));
    config.bind = Bind::Loopback;
    config.lan_discovery = false;
    config.port_mapping = false;
    config.limits.upload_bytes_per_sec = None;
    let peers = MemoryPeers::new(approved.iter().map(|s| id_of(*s)));
    let link = Link::start(config, peers, board.device(id_of(seed)), source, Arc::new(FixedCost::default()), handlers).await.unwrap();
    (link, dir)
}

/// B04, B06, B08: a peer that claims small and sends large, sends fields far over their bounds, or a file list that is not
/// its capture's: each is refused before a byte is kept, and nothing of it is.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hostile_peer_s_oversized_everything_is_refused_before_it_is_kept() {
    use orbiters_pictures::wire::{self, IndexPage, PrepareReply, Ready};
    let board = MemoryBoard::new();
    let a = dev(1, &board, &[2], Bind::Loopback, RelayPolicy::Off, None).await;
    let source = orbiters_link::memory::MemorySource::new();
    let junk = tempfile::tempdir().unwrap();
    // A "thumbnail" of 3 MB, said to be 1 000 bytes; a file list that is not the capture's.
    let big = picture(junk.path(), "big.jpg", 3 << 20, 9);
    let big_hash = source.add(big).unwrap();
    let mut fake = capture::Manifest::of(vec![capture::FileRef { rel: capture::MANIFEST_FILE.into(), size: 2, hash: [7; 32] }]);
    fake.files[0].size = 2;
    let list = junk.path().join("list");
    std::fs::write(&list, fake.to_bytes()).unwrap();
    let list_hash = source.add(list).unwrap();
    let handlers = Handlers::new()
        .on_request(orbiters_link::wire::PICTURE_PREPARE, move |_, body| async move {
            let ask = wire::decode_prepare(&body).ok_or("bad")?;
            let reply = PrepareReply {
                v: wire::VERSION,
                thumbs: ask.thumbs.iter().map(|id| (*id, Ready::Blob(big_hash, 1000))).collect(),
                captures: ask.captures.iter().map(|id| (*id, Ready::Blob(list_hash, 100))).collect(),
            };
            Ok(bytes::Bytes::from(wire::encode(&reply)))
        })
        .on_request(orbiters_link::wire::PICTURE_INDEX, |_, _| async {
            let mut e = Entry { id: [1; 32], kind: Kind::Picture, name: "x".into(), taken: 1, world_id: "w".into(), world_name: "n".repeat(50_000), instance: None, people: vec![], bytes: 1, dims: None, duration_s: 0, thumb: None };
            e.people = vec!["p".repeat(40); 10];
            let page = IndexPage { v: wire::VERSION, generation: 9, reset: true, from: 0, start: 1, next: 1, head: 1, more: false, entries: vec![e], removed: vec![] };
            Ok(bytes::Bytes::from(wire::encode(&page)))
        });
    let (b, _bdir) = raw(2, &board, &[1], handlers, source).await;
    a.link.add_address(b.addr());
    let local = tempfile::tempdir().unwrap();
    let store = Mutex::new(RemoteStore::open(Arc::new(Db::open(&local.path().join("r.db"), &[1; 32]).unwrap()), &[*b.id().as_bytes()]));
    assert!(matches!(client::read_index(&a.link, b.id(), &store, 10).await, Err(ClientError::Malformed(_))));
    assert!(store.lock().unwrap().tiles(&|_| false).is_empty(), "nothing of the oversized page kept");
    let holders = [*b.id().as_bytes()];
    let entry = Entry { id: [5; 32], kind: Kind::Picture, name: "p.png".into(), taken: 1, world_id: String::new(), world_name: String::new(), instance: None, people: vec![], bytes: 10, dims: None, duration_s: 0, thumb: None };
    assert!(matches!(client::thumbnail(&a.link, &holders, &entry).await, Err(ClientError::Malformed(_))));
    assert!(a.link.counters().blob_bytes_received.load(Ordering::Relaxed) < 64 * 1024, "refused at its announced size");
    assert!(!a.blobs().join(orbiters_pictures::hex(&big_hash)).exists());
    let cap = Entry { kind: Kind::Capture, id: [6; 32], bytes: 2, ..entry.clone() };
    let got = client::original(&a.link, &holders, &cap, orbiters_link::FetchReason::Asked, &a.blobs(), &a.blobs(), FREE, &|_, _| {}).await;
    assert!(matches!(got, Err(ClientError::Malformed(_))), "a list that is not the capture's id: {:?}", got.err());
}

/// B10: a holder whose authorization ran out (it could not verify its roster for longer than its grace) serves nothing —
/// no page, no thumbnail, no byte — to a device that is still connected; once verified again, it serves.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_holder_whose_authorization_ran_out_serves_nothing() {
    let board = MemoryBoard::new();
    let (a, b) = pair(&board).await;
    let on_b = fill(&b, 2, 50_000);
    let local = tempfile::tempdir().unwrap();
    let store = store_of(local.path(), &[&b]);
    assert!(client::read_index(&a.link, b.id(), &store, 10).await.unwrap());
    b.slot.revoke();
    let fresh = tempfile::tempdir().unwrap();
    let again = store_of(fresh.path(), &[&b]);
    assert_eq!(client::read_index(&a.link, b.id(), &again, 10).await, Err(ClientError::NotYet));
    assert_eq!(client::read_index_detailed(&a.link, b.id(), &again, 10).await, Err((ClientError::NotYet, "holder not ready")));
    let pic = on_b.iter().find(|e| e.kind == Kind::Picture).unwrap().clone();
    let holders = [*b.id().as_bytes()];
    assert!(client::thumbnail(&a.link, &holders, &pic).await.is_err());
    let before = b.link.counters().blob_bytes_sent.load(Ordering::Relaxed);
    assert!(client::original(&a.link, &holders, &pic, orbiters_link::FetchReason::Asked, &a.blobs(), &a.blobs(), FREE, &|_, _| {}).await.is_err());
    assert_eq!(b.link.counters().blob_bytes_sent.load(Ordering::Relaxed), before, "not one byte");
    b.slot.authorize_for(Duration::from_secs(60));
    assert!(client::read_index(&a.link, b.id(), &again, 10).await.unwrap());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unready_holder_never_reports_a_missing_file() {
    use orbiters_link::{BlobError, FetchReason};
    let (a, b) = pair(&MemoryBoard::new()).await;
    let id = fill(&b, 1, 60_000).into_iter().find(|e| e.kind == Kind::Picture).unwrap().id;
    b.slot.revoke();
    let result = a.link.fetch_blob(b.id(), id, FetchReason::Asked).await;
    assert!(matches!(result, Err(BlobError::Busy)), "{result:?}");
    b.slot.authorize_for(Duration::from_secs(30));
    assert!(a.link.fetch_blob(b.id(), id, FetchReason::Asked).await.is_ok());
    assert!(matches!(a.link.fetch_blob(b.id(), [88; 32], FetchReason::Asked).await, Err(BlobError::NotFound)));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn known_video_length_reaches_the_tile_without_downloading_the_recording() {
    let (a, b) = pair(&MemoryBoard::new()).await;
    let path = picture(b.dir.path(), "Evening.mp4", 10_000, 32);
    let mut batch = Hashes::new(b.db.clone()).scan(&[found(path, Kind::Video, 5)]);
    batch.entries[0].0.duration_s = 123;
    b.holder().update(batch).unwrap();
    let local = tempfile::tempdir().unwrap();
    let store = store_of(local.path(), &[&b]);
    assert!(client::read_index(&a.link, b.id(), &store, 10).await.unwrap());
    let tiles = store.lock().unwrap().tiles(&|_| false);
    assert_eq!(tiles[0].entry.name, "Evening.mp4");
    assert_eq!(tiles[0].entry.duration_s, 123);
    assert_eq!(b.link.counters().blob_bytes_sent.load(Ordering::Relaxed), 0);
}
