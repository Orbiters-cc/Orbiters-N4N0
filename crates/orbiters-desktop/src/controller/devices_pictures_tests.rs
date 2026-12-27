//! The other devices' pictures (stream P) on two of this app's real controllers, end to end in one process: each with its
//! account's actor on the in-memory reference server and the real link over loopback (as `devices_link_tests.rs`), and
//! made-up pictures in temporary folders. The index crosses on the link, the mailbox carries only a two-number pointer,
//! thumbnails (decoded by the gallery's own reader) and originals arrive, a search never leaves the computer; and the switch
//! going off, an account switch, a removal, the holder going offline and a full disk, each in the middle of a transfer,
//! leave nothing behind that should not be there.

use super::*;
use crate::devices::{PictureAction, PicturesView};
use orbiters_pictures::hashes::Found;
use orbiters_pictures::{hex, Kind};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// A folder of its own under the tests' redirected data folder, removed after.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Scratch {
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let dir = orbiters_core::paths::local_data_root().join(format!("pictures-e2e-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn on(d: &Dev) {
    d.ctl.devices.locked().pictures_only = true;
    d.ctl.devices.locked().start_network = true;
    d.ctl.update(|s| s.settings.devices.sync = true);
}

fn view(d: &Dev) -> Option<PicturesView> {
    d.status().pictures
}

fn tiles(d: &Dev) -> Vec<orbiters_pictures::tiles::TileOut> {
    view(d).map(|v| crate::device_pictures::read_tiles(std::path::Path::new(&v.tiles_file), &v.tiles_key)).unwrap_or_default()
}

fn act(d: &mut Dev, a: PictureAction) {
    assert!(d.actor.handle(Msg::Act(Action::Pictures(a))));
}

fn before_place(d: &Dev, hook: impl Fn() + Send + Sync + 'static) {
    d.actor.direct.as_ref().unwrap().pictures().unwrap().before_place(hook);
}

/// Pumps both devices until `done`. The clock is only against a hang: no test waits here for something that must not come,
/// and `secs` (each step's own guess) is at least 120 s (batch 1214 y11: the thumbnails over the two devices' link took more
/// than 30 s with the desktop suite at two and a half times its time).
fn until(a: &mut Dev, b: &mut Dev, what: &str, secs: u64, done: impl Fn(&Dev, &Dev) -> bool) {
    let start = Instant::now();
    while !done(a, b) {
        if start.elapsed() > Duration::from_secs(secs.max(120)) {
            eprintln!("a: {:?}\nb: {:?}", view(a), view(b));
            panic!("waited too long for: {what}");
        }
        a.pump();
        b.pump();
        std::thread::sleep(Duration::from_millis(30));
    }
}

/// A small real PNG (so that the thumbnail maker decodes it), different for each seed.
fn png(dir: &std::path::Path, name: &str, seed: u8) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let path = dir.join(name);
    image::RgbaImage::from_fn(96, 64, |x, y| image::Rgba([seed, x as u8, y as u8, 255])).save(&path).unwrap();
    path
}

/// What a device's scan finds: every file in `dir`.
fn scan_of(dir: PathBuf) -> crate::device_pictures::Scan {
    Arc::new(move || {
        let mut files: Vec<PathBuf> = std::fs::read_dir(&dir).map(|r| r.flatten().map(|e| e.path()).collect()).unwrap_or_default();
        files.sort();
        files
            .into_iter()
            .enumerate()
            .map(|(n, path)| Found {
                path,
                kind: Kind::Picture,
                taken: 1_790_000_000 + n as u64,
                world_id: "wrld_00000000-1111-2222-3333-444444444444".into(),
                world_name: "Made-up Lounge".into(),
                instance: None,
                people: vec!["Alex Example".into()],
                dims: Some([96, 64]),
            })
            .collect()
    })
}

fn scans(a: &Dev, b: &Dev, a_dir: Option<PathBuf>, b_dir: PathBuf) {
    let mut s = crate::device_link::TEST_SCANS.locked();
    s.insert(a.actor.engine.id().to_string(), a_dir.map_or_else(|| Arc::new(Vec::new) as crate::device_pictures::Scan, scan_of));
    s.insert(b.actor.engine.id().to_string(), scan_of(b_dir));
}

fn copies_of(name: &str) -> PathBuf {
    orbiters_core::paths::documents_root().join(crate::device_pictures::FROM_MY_DEVICES).join(name)
}

/// The app's cache of opened pictures of `d`'s account link.
fn opened_of(d: &Dev) -> PathBuf {
    orbiters_core::paths::local_data_root().join("link").join(d.actor.engine.id().to_string()).join("pictures").join("opened")
}

fn empty(dir: &std::path::Path) -> bool {
    std::fs::read_dir(dir).map_or(true, |r| r.flatten().all(|e| e.file_name().to_string_lossy().starts_with('.')))
}

fn blob_sent(d: &Dev) -> u64 {
    d.actor.direct.as_ref().map_or(0, |l| l.running().block_on(|l| async move { l.counters().blob_bytes_sent.load(Ordering::Relaxed) }))
}

/// A large made-up original (long enough to be cut in the middle of its transfer).
fn big(dir: &std::path::Path, name: &str, mb: u32) -> PathBuf {
    let path = dir.join(name);
    let mut x = 0x9e37_79b9_7f4a_7c15u64 ^ mb as u64;
    let bytes: Vec<u8> = (0..(mb << 20) / 8)
        .flat_map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x.to_le_bytes()
        })
        .collect();
    std::fs::write(&path, &bytes).unwrap();
    path
}

fn named(b: &Dev, what: &str) -> String {
    let name = format!("Made-up {what} {}", &b.actor.engine.id().to_string()[..6]);
    b.ctl.update(|s| s.settings.devices.name = name.clone());
    name
}

#[test]
fn a_device_s_pictures_reach_the_other_directly_and_only_a_pointer_rides_the_mailbox() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    let name = named(&b, "laptop");
    let (a_dir, b_dir) = (Scratch::new(), Scratch::new());
    let files: Vec<PathBuf> = (0..4).map(|n| png(b_dir.path(), &format!("VRChat_made_up_{n}.png"), n * 40 + 1)).collect();
    // The same picture on both: one tile, the one here.
    std::fs::copy(&files[3], a_dir.path().join("same.png")).unwrap();
    scans(&a, &b, Some(a_dir.path().to_path_buf()), b_dir.path().to_path_buf());
    a.pump();
    assert!(view(&a).is_none(), "the isolated fixture has not started the link");
    on(&a);
    on(&b);
    until(&mut a, &mut b, "b's pictures listed on a (the one both have left out)", 30, |a, _| tiles(a).len() == 3);
    // b's index can be read directly before its pointer has ridden the mailbox to a (batch 1214: seen twice on a loaded
    // machine): the pointer is waited for, then looked at.
    let b_id = b.actor.engine.id().to_string();
    until(&mut a, &mut b, "b's pointer in a's mailbox", 30, |a, _| a.actor.engine.records(orbiters_pictures::wire::POINTER_KIND).iter().any(|r| r.source == b_id));
    let t = tiles(&a);
    let same = orbiters_pictures::fsx::hash_file(&files[3]).unwrap();
    assert!(t.iter().all(|t| t.entry.id != same), "a picture on both is one tile: this computer's");
    assert!(t.iter().all(|t| t.here.is_none() && t.holders == vec![*b.actor.engine.id().as_bytes()]));
    assert!(t.iter().all(|t| t.entry.people == vec!["Alex Example".to_string()] && t.entry.world_name == "Made-up Lounge"));
    assert!(view(&a).unwrap().devices.iter().any(|d| d.name == name));

    // The mailbox carried a pointer of two numbers from b, and nothing else of the pictures.
    let pointer = a.actor.engine.records(orbiters_pictures::wire::POINTER_KIND).into_iter().find(|r| r.source == b.actor.engine.id().to_string()).cloned().expect("b's pointer");
    let keys: Vec<&String> = pointer.body.as_object().unwrap().keys().collect();
    assert_eq!(keys, ["g", "n"]);
    let names: Vec<String> = files.iter().map(|f| f.file_name().unwrap().to_string_lossy().into_owned()).collect();
    for (_, _, _, item, _) in srv.0.lock().unwrap().accepted.iter() {
        assert!(["dismissed", "invite", "alert", "device", "link", "dial", "pictures"].contains(&item.header.kind.as_str()), "{}", item.header.kind);
        if item.header.kind == "pictures" {
            assert!(item.ciphertext.len() < 256, "a pointer is tiny: {}", item.ciphertext.len());
        }
        for n in &names {
            assert!(!item.ciphertext.windows(n.len()).any(|w| w == n.as_bytes()));
        }
    }

    // Thumbnails of the tiles in view, as the sender makes them (JPEG), decoded by the gallery's own reader (S01).
    let ids: Vec<String> = t.iter().map(|t| hex(&t.entry.id)).collect();
    act(&mut a, PictureAction::Seen(ids.clone()));
    until(&mut a, &mut b, "the thumbnails", 30, |a, _| {
        let v = view(a).unwrap();
        ids.iter().all(|id| std::path::Path::new(&v.thumbs_dir).join(id).is_file())
    });
    let v = view(&a).unwrap();
    for id in &ids {
        let path = std::path::Path::new(&v.thumbs_dir).join(id);
        assert!(std::fs::read(&path).unwrap().starts_with(&[0xFF, 0xD8]), "a JPEG, as the sender makes them");
        let picture = crate::worlds::Picture::Shot { path: path.clone(), size: std::fs::metadata(&path).unwrap().len(), width: crate::worlds::THUMB_WIDTH };
        let decoded = crate::worlds::decode_local(&picture).expect("the gallery decodes a remote thumbnail");
        assert!(decoded.size[0] > 0 && decoded.pixels.iter().any(|p| p.r() > 0 || p.g() > 0), "real pixels");
    }

    // Opened: into the app's own cache, never Documents; then kept: into From my devices/<name>, never over a file there.
    let first = t[0].entry.clone();
    let dest = copies_of(&name);
    std::fs::create_dir_all(&dest).unwrap();
    std::fs::write(dest.join(&first.name), b"the person's own file").unwrap();
    act(&mut a, PictureAction::Open(hex(&first.id)));
    until(&mut a, &mut b, "the original here", 30, |a, _| tiles(a).iter().any(|t| t.entry.id == first.id && t.here.is_some()));
    let here = tiles(&a).into_iter().find(|t| t.entry.id == first.id).unwrap();
    let cached = here.here.unwrap();
    assert!(cached.starts_with(opened_of(&a)) && !here.kept, "{cached:?}");
    assert_eq!(orbiters_pictures::fsx::hash_file(&cached).unwrap(), first.id);
    act(&mut a, PictureAction::Keep(hex(&first.id)));
    until(&mut a, &mut b, "kept", 10, |a, _| tiles(a).iter().any(|t| t.entry.id == first.id && t.kept));
    let kept = tiles(&a).into_iter().find(|t| t.entry.id == first.id).unwrap().here.unwrap();
    assert!(kept.starts_with(&dest) && kept != dest.join(&first.name), "{kept:?}");
    assert_eq!(std::fs::read(dest.join(&first.name)).unwrap(), b"the person's own file");
    assert!(!cached.exists(), "the app's cache copy went once kept");

    // Renamed on b: the same picture (its id), found at its new place, and it still comes.
    let second = t[1].entry.clone();
    let source = files.iter().find(|f| orbiters_pictures::fsx::hash_file(f).unwrap() == second.id).unwrap().clone();
    let renamed = b_dir.path().join("renamed.png");
    std::fs::rename(&source, &renamed).unwrap();
    b.actor.direct.as_ref().unwrap().pictures().unwrap().send(crate::device_pictures::Cmd::Rescan);
    until(&mut a, &mut b, "the renamed file indexed on the sender", 30, |_, sender| {
        sender.actor.direct.as_ref().unwrap().pictures().unwrap().indexed_path(&second.id).as_ref() == Some(&renamed)
    });
    act(&mut a, PictureAction::Open(hex(&second.id)));
    until(&mut a, &mut b, "the renamed one here", 30, |a, _| tiles(a).iter().any(|t| t.entry.id == second.id && t.here.is_some()));

    // Deleted on b: b's index loses it, a's copy stays and still shows (with no device holding it).
    let deleted = files.iter().find(|f| f.exists() && orbiters_pictures::fsx::hash_file(f).unwrap() == first.id).unwrap();
    std::fs::remove_file(deleted).unwrap();
    b.actor.direct.as_ref().unwrap().pictures().unwrap().send(crate::device_pictures::Cmd::Rescan);
    until(&mut a, &mut b, "the deletion read on a", 30, |a, _| tiles(a).iter().any(|t| t.entry.id == first.id && t.holders.is_empty()));
    assert!(kept.is_file(), "deleting on one device never deletes on another");

    // A crash of a's actor: on its restart the list comes back from the store, before anything is asked again.
    a.restart(&srv);
    until(&mut a, &mut b, "the list after a restart", 30, |a, _| tiles(a).len() == 3);
}

/// B01: with the other devices' pictures in the gallery, a search for a person's or a world's name never leaves the
/// computer: not while they show, not when they go away (switched off, the account's actor gone), not in the gap before
/// they show with the switch on. Every request the gallery's own search path builds is sent by the real HTTPS client to a
/// listener here, and none carries the text. A gallery that never had them searches the feed as before.
#[test]
fn a_search_stays_on_this_computer_while_other_devices_pictures_show() {
    let srv = MemServer::default();
    let (mut a, _b) = two(&srv);
    on(&a);
    a.pump();
    assert!(view(&a).is_some());
    let with = (*a.ctl.view()).clone();
    // Gone: the switch off (the view with it).
    a.ctl.update(|s| s.settings.devices.sync = false);
    a.pump();
    let without = (*a.ctl.view()).clone();
    assert!(without.devices.pictures.is_none());
    let asked = crate::pages::gallery::search_requests(&[&with, &with, &without, &without], "Invented Person Zyx");
    assert!(!asked.is_empty(), "the feed was asked");
    for q in &asked {
        assert!(q.q.is_empty(), "{q:?}");
        let request = captured_request(q);
        assert!(request.contains("GET /captures") && !request.contains("Zyx"), "{request}");
    }
    // The switch on, the view not there yet (the start's gap): nothing sent either.
    let mut gap = without.clone();
    gap.settings.devices.sync = true;
    let asked = crate::pages::gallery::search_requests(&[&gap, &gap], "Invented Person Zyx");
    assert!(asked.iter().all(|q| q.q.is_empty()), "{asked:?}");
    // A gallery that never had them, the switch off: the feed's own search, as before.
    let asked = crate::pages::gallery::search_requests(&[&without, &without], "Lounge");
    assert!(asked.iter().any(|q| q.q == "Lounge"));
}

/// What the app's client sends for a feed request: its whole request, as a listener on this computer received it.
fn captured_request(q: &orbiters_core::shares::Query) -> String {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (mut conn, _) = listener.accept().unwrap();
        let mut buf = vec![0u8; 16 * 1024];
        let n = conn.read(&mut buf).unwrap_or(0);
        let _ = conn.write_all(b"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 13\r\nconnection: close\r\n\r\n{\"items\":[]}\n");
        String::from_utf8_lossy(&buf[..n]).into_owned()
    });
    let api = orbiters_core::account::Api::at(&format!("http://127.0.0.1:{port}/"));
    let _ = api.captures("made-up-token", q);
    server.join().unwrap()
}

#[test]
fn switched_off_or_an_account_switch_mid_transfer_place_nothing() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    let name = named(&b, "desk");
    let b_dir = Scratch::new();
    big(b_dir.path(), "VRChat_made_up_big.png", 160);
    scans(&a, &b, None, b_dir.path().to_path_buf());
    on(&a);
    on(&b);
    until(&mut a, &mut b, "listed", 30, |a, _| tiles(a).len() == 1);
    let id = tiles(&a)[0].entry.id;
    act(&mut a, PictureAction::Keep(hex(&id)));
    until(&mut a, &mut b, "the transfer under way", 30, |a, _| view(a).unwrap().fetching.iter().any(|f| f.done > 0));
    // Switched off now: the pictures stop and are waited for; nothing appears.
    let t = Instant::now();
    a.ctl.update(|s| s.settings.devices.sync = false);
    a.pump();
    assert!(view(&a).is_none());
    assert!(t.elapsed() < Duration::from_secs(5), "stopped promptly: {:?}", t.elapsed());
    assert!(empty(&copies_of(&name)) && empty(&opened_of(&a)), "nothing placed");

    // On again, the same transfer resumes; then the account changes under it (the actor retired): it stops, nothing placed.
    a.ctl.update(|s| s.settings.devices.sync = true);
    until(&mut a, &mut b, "listed again", 30, |a, _| tiles(a).len() == 1);
    act(&mut a, PictureAction::Keep(hex(&id)));
    until(&mut a, &mut b, "under way again", 30, |a, _| {
        view(a).unwrap().fetching.iter().any(|f| {
            assert_ne!(f.failed, Some(crate::devices::FetchFail::Failed), "terminal failure after restart: {f:?}");
            f.done > 0
        })
    });
    a.ctl.devices.locked().actor.as_ref().unwrap().fence.store(true, Ordering::SeqCst);
    let t = Instant::now();
    std::thread::sleep(Duration::from_millis(1500));
    assert!(empty(&copies_of(&name)), "nothing placed for an account no longer current");
    drop(a);
    assert!(t.elapsed() < Duration::from_secs(8), "the actor's end waited on nothing long: {:?}", t.elapsed());
}

#[test]
fn a_removal_mid_transfer_stops_it_on_both_sides() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    let name = named(&b, "studio");
    let b_dir = Scratch::new();
    big(b_dir.path(), "VRChat_made_up_big.png", 160);
    scans(&a, &b, None, b_dir.path().to_path_buf());
    on(&a);
    on(&b);
    until(&mut a, &mut b, "listed", 30, |a, _| tiles(a).len() == 1);
    let total = tiles(&a)[0].entry.bytes;
    let first = hex(&tiles(&a)[0].entry.id);
    act(&mut a, PictureAction::Keep(first));
    until(&mut a, &mut b, "under way", 30, |a, _| view(a).unwrap().fetching.iter().any(|f| f.done > 0));
    // b removes a: b's link cuts it at once (every connection closed, every request refused).
    let a_id = a.actor.engine.id().to_string();
    b.press(Action::Remove(a_id));
    let sent = blob_sent(&b);
    std::thread::sleep(Duration::from_millis(800));
    assert!(blob_sent(&b) - sent < 4 << 20, "at most what was in flight");
    assert!(sent < total);
    until(&mut a, &mut b, "a learns it was removed", 30, |a, _| a.actor.direct.is_none());
    assert!(view(&a).is_none() && empty(&copies_of(&name)));
}

#[test]
fn the_holder_going_offline_mid_transfer_then_back_resumes_it() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    let name = named(&b, "travel");
    let b_dir = Scratch::new();
    big(b_dir.path(), "VRChat_made_up_big.png", 160);
    scans(&a, &b, None, b_dir.path().to_path_buf());
    on(&a);
    on(&b);
    until(&mut a, &mut b, "listed", 30, |a, _| tiles(a).len() == 1);
    let tile = tiles(&a)[0].clone();
    act(&mut a, PictureAction::Keep(hex(&tile.entry.id)));
    until(&mut a, &mut b, "under way", 30, |a, _| view(a).unwrap().fetching.iter().any(|f| f.done > 0));
    // b's link goes (the computer asleep, the app quit): a's transfer ends, says so, and places nothing.
    b.ctl.update(|s| s.settings.devices.sync = false);
    b.pump();
    until(&mut a, &mut b, "a says the holder is offline", 60, |a, _| view(a).unwrap().fetching.iter().any(|f| {
        assert_ne!(f.failed, Some(crate::devices::FetchFail::Gone));
        f.failed == Some(crate::devices::FetchFail::Offline)
    }));
    assert!(empty(&copies_of(&name)));
    // Back: without another press it resumes (what arrived is kept), and is placed whole.
    b.ctl.devices.locked().start_network = true;
    b.ctl.update(|s| s.settings.devices.sync = true);
    until(&mut a, &mut b, "b reachable again", 60, |a, _| view(a).unwrap().devices.iter().any(|d| d.reach == crate::devices::Reach::Direct));
    until(&mut a, &mut b, "kept", 120, |a, _| tiles(a).iter().any(|t| t.kept));
    let path = tiles(&a)[0].here.clone().unwrap();
    assert_eq!(orbiters_pictures::fsx::hash_file(&path).unwrap(), tile.entry.id);
    assert!(blob_sent(&b) < tile.entry.bytes, "the second run sent only what was missing");
}

#[test]
fn a_full_disk_refuses_before_a_byte() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    let name = named(&b, "full");
    let b_dir = Scratch::new();
    png(b_dir.path(), "VRChat_made_up_0.png", 7);
    crate::device_link::TEST_FREE.locked().insert(a.actor.engine.id().to_string(), Arc::new(|_| Some(1000)));
    scans(&a, &b, None, b_dir.path().to_path_buf());
    on(&a);
    on(&b);
    until(&mut a, &mut b, "listed", 30, |a, _| tiles(a).len() == 1);
    let first = hex(&tiles(&a)[0].entry.id);
    act(&mut a, PictureAction::Keep(first));
    until(&mut a, &mut b, "refused for room", 30, |a, _| view(a).unwrap().fetching.iter().any(|f| f.failed == Some(crate::devices::FetchFail::NoSpace)));
    assert_eq!(blob_sent(&b), 0, "not a byte asked");
    assert!(empty(&copies_of(&name)));
}

/// Round 6's fail-closed state: while Orbiters' answer on offering devices is not known (a 404 not confirmed, a check that
/// failed), the pictures stop with the account's link (nothing served, nothing fetched, the list gone from the window); they
/// come back by themselves at the first yes.
#[test]
fn the_pictures_stop_while_the_capability_is_unknown() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    let b_dir = Scratch::new();
    png(b_dir.path(), "VRChat_made_up_0.png", 3);
    scans(&a, &b, None, b_dir.path().to_path_buf());
    on(&a);
    on(&b);
    until(&mut a, &mut b, "listed", 30, |a, _| tiles(a).len() == 1);
    b.gate_off.store(true, Ordering::SeqCst);
    b.cap_down.store(true, Ordering::SeqCst);
    b.pump();
    b.pump();
    assert!(b.status().checking, "unknown");
    assert!(b.actor.direct.is_none() && view(&b).is_none(), "b's link and pictures stopped");
    b.gate_off.store(false, Ordering::SeqCst);
    b.cap_down.store(false, Ordering::SeqCst);
    until(&mut a, &mut b, "back at the first yes", 30, |_, b| !b.status().checking && view(b).is_some());
}

/// B07: the device the bytes came from is removed between the end of the download and its publication: nothing is
/// published (the fence is asked right before the one rename), nothing appears in Documents. The removal is made by a third
/// device and learnt by a's read of the log alone: the rest of a's turn, with its other requests, has not happened yet, and a
/// picture was published in that time before (2026-12-25).
#[test]
fn a_source_removed_before_publication_publishes_nothing() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    let mut c = Dev::new(&srv);
    join(&mut a, &mut c, false);
    let name = named(&b, "removed-source");
    let b_dir = Scratch::new();
    png(b_dir.path(), "VRChat_made_up_0.png", 9);
    scans(&a, &b, None, b_dir.path().to_path_buf());
    on(&a);
    on(&b);
    until(&mut a, &mut b, "listed", 30, |a, _| tiles(a).len() == 1);
    // The download is whole and waits right before its publication.
    let (held, go) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    let (h, g) = (held.clone(), go.clone());
    before_place(&a, move || {
        h.store(true, Ordering::SeqCst);
        let start = Instant::now();
        while !g.load(Ordering::SeqCst) && start.elapsed() < Duration::from_secs(300) {
            std::thread::sleep(Duration::from_millis(5));
        }
    });
    let id = tiles(&a)[0].entry.id;
    act(&mut a, PictureAction::Keep(hex(&id)));
    until(&mut a, &mut b, "the download waits before its publication", 30, |_, _| held.load(Ordering::SeqCst));
    c.press(Action::Remove(b.actor.engine.id().to_string()));
    let now = a.actor.now();
    a.actor.engine.sync(&mut *a.actor.link, now).unwrap();
    assert!(!a.actor.engine.roster().contains(&b.actor.engine.id()), "a read the removal");
    // Published or refused before a's turn goes on: nothing here waits for a turn, or races one.
    go.store(true, Ordering::SeqCst);
    let start = Instant::now();
    while a.actor.direct.as_ref().unwrap().pictures().unwrap().transferring(&id) {
        assert!(start.elapsed() < Duration::from_secs(120), "the transfer ends");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(empty(&copies_of(&name)), "nothing published");
    a.pump();
    assert!(empty(&copies_of(&name)), "nor later");
    assert!(tiles(&a).iter().all(|t| t.here.is_none()));
}

/// B05: two imports that fit one at a time, not together: the one ledger refuses the second before its first byte.
#[test]
fn two_imports_share_one_reservation_ledger() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    let name = named(&b, "ledger");
    let b_dir = Scratch::new();
    big(b_dir.path(), "VRChat_made_up_1.png", 40);
    big(b_dir.path(), "VRChat_made_up_2.png", 41);
    // Room for one (twice its size, the margin kept), not for two.
    let room = orbiters_link::DISK_MARGIN + (3 * 41 << 20);
    crate::device_link::TEST_FREE.locked().insert(a.actor.engine.id().to_string(), Arc::new(move |_| Some(room)));
    scans(&a, &b, None, b_dir.path().to_path_buf());
    on(&a);
    on(&b);
    until(&mut a, &mut b, "listed", 30, |a, _| tiles(a).len() == 2);
    let ids: Vec<String> = tiles(&a).iter().map(|t| hex(&t.entry.id)).collect();
    act(&mut a, PictureAction::Keep(ids[0].clone()));
    act(&mut a, PictureAction::Keep(ids[1].clone()));
    until(&mut a, &mut b, "one refused for room", 60, |a, _| view(a).unwrap().fetching.iter().any(|f| f.failed == Some(crate::devices::FetchFail::NoSpace)));
    until(&mut a, &mut b, "the other kept", 120, |a, _| tiles(a).iter().filter(|t| t.kept).count() == 1);
    assert_eq!(std::fs::read_dir(copies_of(&name)).unwrap().flatten().filter(|e| !e.file_name().to_string_lossy().starts_with('.')).count(), 1);
}

/// S02: a queued Keep cancelled leaves nothing behind that would swallow a later request of the same picture.
#[test]
fn a_cancelled_queued_keep_never_strands_a_later_request() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    let b_dir = Scratch::new();
    big(b_dir.path(), "VRChat_made_up_a.png", 60);
    big(b_dir.path(), "VRChat_made_up_b.png", 61);
    png(b_dir.path(), "VRChat_made_up_small.png", 5);
    scans(&a, &b, None, b_dir.path().to_path_buf());
    on(&a);
    on(&b);
    until(&mut a, &mut b, "listed", 30, |a, _| tiles(a).len() == 3);
    let t = tiles(&a);
    let small = t.iter().find(|t| t.entry.bytes < 1 << 20).unwrap().entry.id;
    for x in t.iter().filter(|t| t.entry.id != small) {
        act(&mut a, PictureAction::Keep(hex(&x.entry.id)));
    }
    a.pump();
    // Two run (the most at once); the small one waits in the queue: cancelled there, then asked again.
    act(&mut a, PictureAction::Keep(hex(&small)));
    act(&mut a, PictureAction::Cancel(hex(&small)));
    act(&mut a, PictureAction::Open(hex(&small)));
    until(&mut a, &mut b, "the later request done", 120, |a, _| tiles(a).iter().any(|t| t.entry.id == small && t.here.is_some()));
}

/// B09: Pause reaches a mirror transfer under way within moments (it does not run to its end), and nothing is placed.
#[test]
fn pause_stops_a_mirror_transfer_under_way() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    let name = named(&b, "mirror");
    let b_dir = Scratch::new();
    big(b_dir.path(), "VRChat_made_up_big.png", 160);
    scans(&a, &b, None, b_dir.path().to_path_buf());
    on(&a);
    on(&b);
    until(&mut a, &mut b, "listed", 30, |a, _| tiles(a).len() == 1);
    a.ctl.update(|s| s.settings.devices.keep_copies = true);
    until(&mut a, &mut b, "the mirror's transfer under way", 60, |a, _| view(a).unwrap().fetching.iter().any(|f| f.done > 0));
    act(&mut a, PictureAction::Pause(true));
    let t = Instant::now();
    until(&mut a, &mut b, "the transfer stopped", 5, |a, _| view(a).unwrap().fetching.is_empty());
    assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
    // Not one more byte asked: what b sends stops growing, well short of the whole picture.
    std::thread::sleep(Duration::from_millis(500));
    let sent = blob_sent(&b);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(blob_sent(&b), sent, "the transfer stopped at Pause, it did not run on");
    assert!(sent < 160 << 20, "{sent}");
    assert!(empty(&copies_of(&name)));
    a.ctl.update(|s| s.settings.devices.keep_copies = false);
    let t = Instant::now();
    drop(a);
    assert!(t.elapsed() < Duration::from_secs(5), "no pacing wait held the end: {:?}", t.elapsed());
}

/// Review S02: Keep pressed while an Open of the same picture is under way. The copy is published into Documents (From my
/// devices) and only then counted as kept; it is never a cache file labelled "kept" that a later Keep could not repair.
#[test]
fn keep_during_an_open_ends_in_documents_not_a_cache_file_called_kept() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    let name = named(&b, "open-then-keep");
    let b_dir = Scratch::new();
    png(b_dir.path(), "VRChat_made_up_open.png", 11);
    scans(&a, &b, None, b_dir.path().to_path_buf());
    on(&a);
    on(&b);
    until(&mut a, &mut b, "listed", 30, |a, _| tiles(a).len() == 1);
    // The Open's transfer is held right before its placement, long enough for the Keep to arrive.
    let (held, go) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    let (h, g) = (held.clone(), go.clone());
    before_place(&a, move || {
        h.store(true, Ordering::SeqCst);
        let start = Instant::now();
        while !g.load(Ordering::SeqCst) && start.elapsed() < Duration::from_secs(300) {
            std::thread::sleep(Duration::from_millis(5));
        }
    });
    let id = hex(&tiles(&a)[0].entry.id);
    act(&mut a, PictureAction::Open(id.clone()));
    let start = Instant::now();
    while !held.load(Ordering::SeqCst) && start.elapsed() < Duration::from_secs(120) {
        a.pump();
        b.pump();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(held.load(Ordering::SeqCst), "the Open reached its placement");
    act(&mut a, PictureAction::Keep(id.clone()));
    let start = Instant::now();
    let wanted = tiles(&a)[0].entry.id;
    while !a.actor.direct.as_ref().unwrap().pictures().unwrap().transferring_to_keep(&wanted) {
        assert!(start.elapsed() < Duration::from_secs(120), "the Keep reached the transfer under way");
        std::thread::sleep(Duration::from_millis(5));
    }
    go.store(true, Ordering::SeqCst);
    until(&mut a, &mut b, "kept in Documents", 60, |a, _| tiles(a).iter().any(|t| t.kept) && !empty(&copies_of(&name)));
    let t = tiles(&a).into_iter().next().unwrap();
    let here = t.here.expect("a copy here");
    assert!(here.starts_with(copies_of(&name)), "the kept copy is in Documents, not the cache: {}", here.display());
    assert_eq!(orbiters_pictures::fsx::hash_file(&here).unwrap(), t.entry.id);
}

/// Batch 1215 item 3: a paired device that is offline leaves the worker waiting for the link, not turning every 50 ms (before:
/// about 20 turns a second for as long as it stayed away); when it is reached, its pictures are read at once.
#[test]
fn an_offline_device_leaves_the_worker_asleep_until_it_comes_back() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    let b_dir = Scratch::new();
    png(b_dir.path(), "VRChat_made_up_back.png", 9);
    scans(&a, &b, None, b_dir.path().to_path_buf());
    // b is paired, its link off: a wants its index and cannot reach it.
    on(&a);
    until(&mut a, &mut b, "a's pictures running", 30, |a, _| view(a).is_some());
    let turns = |d: &Dev| d.actor.direct.as_ref().and_then(|l| l.pictures()).map_or(0, |p| p.turns());
    std::thread::sleep(Duration::from_secs(1));
    let before = turns(&a);
    std::thread::sleep(Duration::from_secs(5));
    let idle = turns(&a) - before;
    println!("the other device offline: {idle} worker turns in 5 s");
    assert!(idle <= 10, "{idle} turns in 5 s while the other device is offline");
    // Back: read as soon as it is reached.
    on(&b);
    until(&mut a, &mut b, "b reachable", 60, |a, _| view(a).unwrap().devices.iter().any(|d| d.reach == crate::devices::Reach::Direct));
    let reached = Instant::now();
    until(&mut a, &mut b, "b's picture listed on a", 30, |a, _| tiles(a).len() == 1);
    println!("b's picture listed {:?} after b was reached", reached.elapsed());
}

#[test]
fn videos_wait_for_vrchat_without_hiding_photos() {
    check_video_open(Some(|s| s.vrchat.running = !s.vrchat.running));
}

/// In VR without VRChat (another game, SteamVR's own room) copies wait too.
#[test]
fn videos_wait_for_vr_without_vrchat() {
    check_video_open(Some(|s| s.steamvr.running = !s.steamvr.running));
}

/// A VRChat on another computer: the copy would load that one too.
#[test]
fn videos_wait_for_vrchat_on_another_computer() {
    check_video_open(Some(|s| {
        s.vrchat.running = !s.vrchat.running;
        s.vrchat.remote = s.vrchat.running;
    }));
}

#[test]
fn videos_wait_for_vrchat_or_open_with_space_for_one_copy_in_the_cache() {
    check_video_open(None);
}

/// `play`: what starts a game, and ends it the second time.
fn check_video_open(play: Option<fn(&mut crate::state::Snapshot)>) {
    let playing = play.is_some();
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    let dir = Scratch::new();
    png(dir.path(), "p.png", 5);
    let video = dir.path().join("long.mp4");
    if !playing { big(dir.path(), "long.mp4", 2); }
    let scan = scan_of(dir.path().to_path_buf());
    crate::device_link::TEST_SCANS.locked().insert(
        b.actor.engine.id().to_string(),
        Arc::new(move || {
            let mut items = scan();
            for f in &mut items {
                if f.path == video {
                    f.kind = Kind::Video;
                }
            }
            items
        }),
    );
    crate::device_link::TEST_SCANS.locked().insert(a.actor.engine.id().to_string(), Arc::new(Vec::new));
    crate::device_link::TEST_FREE.locked().insert(a.actor.engine.id().to_string(), Arc::new(|_| Some(orbiters_link::DISK_MARGIN + (3 << 20))));
    on(&a);
    on(&b);
    if let Some(play) = play {
        until(&mut a, &mut b, "first photo cached", 30, |a, _| !tiles(a).is_empty());
        b.ctl.update(play);
        png(dir.path(), "new.png", 9);
        big(dir.path(), "long.mp4", 2);
        b.actor.direct.as_ref().unwrap().pictures().unwrap().send(crate::device_pictures::Cmd::Rescan);
        until(&mut a, &mut b, "rescan during play", 30, |_, b| b.actor.direct.as_ref().unwrap().pictures().unwrap().waiting_for_game());
        assert!(b.actor.direct.as_ref().unwrap().sends_gently(), "what the others fetch from it goes slowly too");
        let new_id = orbiters_pictures::fsx::hash_file(&dir.path().join("new.png")).unwrap();
        assert!(b.actor.direct.as_ref().unwrap().pictures().unwrap().indexed_path(&new_id).is_none());
        assert_eq!(tiles(&a).len(), 1);
        assert_eq!(tiles(&a)[0].entry.kind, Kind::Picture);
        b.ctl.update(play);
    }
    until(&mut a, &mut b, "video follows", 30, |a, _| tiles(a).len() == if playing { 3 } else { 2 });
    let id = tiles(&a).into_iter().find(|t| t.entry.kind == Kind::Video).unwrap().entry.id;
    act(&mut a, PictureAction::Open(hex(&id)));
    until(&mut a, &mut b, "video result", 30, |a, _| {
        tiles(a).iter().any(|t| t.entry.id == id && t.here.is_some()) || view(a).is_some_and(|v| v.fetching.iter().any(|f| f.failed.is_some()))
    });
    let t = tiles(&a).into_iter().find(|t| t.entry.id == id).unwrap();
    assert!(!t.kept);
    assert!(t.here.as_ref().is_some_and(|p| p.starts_with(opened_of(&a)) && p.ends_with(format!("{}.mp4", hex(&id)))), "{:?}", view(&a));
}

#[test]
fn shutting_down_does_not_wait_for_enumeration_or_hashing() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    let began = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let release = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (started, done) = (began.clone(), release.clone());
    crate::device_link::TEST_SCANS.locked().insert(
        b.actor.engine.id().to_string(),
        Arc::new(move || {
            started.store(true, Ordering::SeqCst);
            let start = Instant::now();
            while !done.load(Ordering::SeqCst) && start.elapsed() < Duration::from_secs(3) {
                std::thread::sleep(Duration::from_millis(10));
            }
            Vec::new()
        }),
    );
    on(&a);
    on(&b);
    until(&mut a, &mut b, "scan began", 30, |_, _| began.load(Ordering::SeqCst));
    let start = Instant::now();
    b.ctl.update(|s| s.settings.devices.sync = false);
    b.pump();
    release.store(true, Ordering::SeqCst);
    assert!(start.elapsed() < Duration::from_secs(2));
}

#[test]
fn cancel_discards_the_partial_of_a_running_download() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    let dir = Scratch::new();
    big(dir.path(), "big.png", 160);
    scans(&a, &b, None, dir.path().to_path_buf());
    on(&a);
    on(&b);
    until(&mut a, &mut b, "listed", 30, |a, _| tiles(a).len() == 1);
    let id = tiles(&a)[0].entry.id;
    let blobs = orbiters_core::paths::local_data_root().join("link").join(a.actor.engine.id().to_string()).join("blobs");
    let part = orbiters_pictures::client::partial_of(&blobs, &id);
    act(&mut a, PictureAction::Open(hex(&id)));
    until(&mut a, &mut b, "partial on disk", 30, |_, _| part.metadata().is_ok_and(|m| m.len() > 0));
    act(&mut a, PictureAction::Cancel(hex(&id)));
    until(&mut a, &mut b, "cancel stopped the transfer", 30, |a, _| {
        !a.actor.direct.as_ref().unwrap().pictures().unwrap().transferring(&id) && view(a).is_some_and(|v| v.fetching.is_empty())
    });
    assert!(!part.exists(), "cancel left partial bytes on disk");
    assert!(tiles(&a)[0].here.is_none());
}

#[test]
fn a_retiring_link_cannot_discard_the_next_download_and_a_lost_partial_retries() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    named(&b, "restart");
    let dir = Scratch::new();
    big(dir.path(), "big.png", 32);
    scans(&a, &b, None, dir.path().to_path_buf());
    on(&a);
    on(&b);
    until(&mut a, &mut b, "listed", 30, |a, _| tiles(a).len() == 1);
    let id = tiles(&a)[0].entry.id;
    let blobs = orbiters_core::paths::local_data_root().join("link").join(a.actor.engine.id().to_string()).join("blobs");
    let part = orbiters_pictures::client::partial_of(&blobs, &id);
    let old = a.actor.direct.as_ref().unwrap().background().upgrade().unwrap();
    a.ctl.update(|s| s.settings.devices.sync = false);
    a.pump();
    on(&a);
    until(&mut a, &mut b, "listed again", 30, |a, _| tiles(a).len() == 1);
    act(&mut a, PictureAction::Keep(hex(&id)));
    until(&mut a, &mut b, "partial on disk", 30, |_, _| part.metadata().is_ok_and(|m| m.len() > 0));
    // The first worker is finishing its cancellation after the new worker started.
    old.discard_partial(&id, Duration::ZERO);
    assert!(part.exists(), "old link removed the new download");
    // Losing the partial for another reason should still recover without another press.
    std::fs::remove_file(&part).unwrap();
    let interrupted = Instant::now();
    drop(old);
    until(&mut a, &mut b, "retried from scratch", 30, |a, _| {
        assert!(!view(a).unwrap().fetching.iter().any(|f| f.failed == Some(crate::devices::FetchFail::Failed)));
        tiles(a).iter().any(|t| t.kept)
    });
    assert!(interrupted.elapsed() >= Duration::from_secs(2));
    assert_eq!(orbiters_pictures::fsx::hash_file(&tiles(&a)[0].here.clone().unwrap()).unwrap(), id);
}

/// A 3D capture stopped while one of its files comes, then stopped once every file is here and before it has its place:
/// neither leaves a byte in the link's folder nor a copy, and asked again it comes whole. (2026-12-27: only the file under
/// way went; those already whole stayed for a day.)
#[test]
fn a_capture_stopped_at_any_moment_leaves_nothing_and_comes_whole_when_asked_again() {
    use orbiters_core::contracts::manifest as m;
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    let name = named(&b, "stopped");
    let dir = Scratch::new();
    let capture = dir.path().join("2026-12-16_02-10-00");
    let result = orbiters_core::reconstruction::result_dir(&capture);
    std::fs::create_dir_all(&result).unwrap();
    let manifest = serde_json::json!({ "format": m::MANIFEST_FORMAT, "version": 1, "stats": { "frames": 0, "keyframes": 0, "depth_frames": 0 } });
    std::fs::write(capture.join(m::MANIFEST_FILE), manifest.to_string()).unwrap();
    std::fs::write(result.join(orbiters_core::reconstruction::REPORT_FILE), serde_json::to_vec(&orbiters_core::reconstruction::Report::default()).unwrap()).unwrap();
    big(&capture, "a-first.bin", 2);
    let last = orbiters_pictures::fsx::hash_file(&big(&capture, "z-last.bin", 160)).unwrap();
    scans(&a, &b, None, dir.path().to_path_buf());
    let one = (Arc::new(move || vec![Found { path: capture.clone(), kind: Kind::Capture, taken: 1_790_000_000, world_id: String::new(), world_name: String::new(), instance: None, people: vec![], dims: None }])) as crate::device_pictures::Scan;
    crate::device_link::TEST_SCANS.locked().insert(b.actor.engine.id().to_string(), one);
    on(&a);
    on(&b);
    until(&mut a, &mut b, "listed", 30, |a, _| tiles(a).len() == 1);
    let id = tiles(&a)[0].entry.id;
    let blobs = orbiters_core::paths::local_data_root().join("link").join(a.actor.engine.id().to_string()).join("blobs");
    let left = |what: &str| {
        let files = |d: &std::path::Path| std::fs::read_dir(d).map_or(Vec::new(), |r| r.flatten().filter(|e| e.path().is_file()).map(|e| e.file_name()).collect::<Vec<_>>());
        assert!(files(&blobs).is_empty() && files(&blobs.join("partial")).is_empty(), "{what}: {:?} {:?}", files(&blobs), files(&blobs.join("partial")));
        assert!(empty(&copies_of(&name)), "{what}: a copy");
    };
    let ended = |a: &Dev| !a.actor.direct.as_ref().unwrap().pictures().unwrap().transferring(&id) && view(a).is_some_and(|v| v.fetching.is_empty());

    let part = orbiters_pictures::client::partial_of(&blobs, &last);
    act(&mut a, PictureAction::Open(hex(&id)));
    until(&mut a, &mut b, "its last file under way", 30, |_, _| part.metadata().is_ok_and(|m| m.len() > 0));
    act(&mut a, PictureAction::Cancel(hex(&id)));
    until(&mut a, &mut b, "stopped midway", 30, |a, _| ended(a));
    left("midway");

    let (held, go) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    let (h, g) = (held.clone(), go.clone());
    before_place(&a, move || {
        h.store(true, Ordering::SeqCst);
        let start = Instant::now();
        while !g.load(Ordering::SeqCst) && start.elapsed() < Duration::from_secs(300) {
            std::thread::sleep(Duration::from_millis(5));
        }
    });
    act(&mut a, PictureAction::Open(hex(&id)));
    until(&mut a, &mut b, "all of it here, not placed", 60, |_, _| held.load(Ordering::SeqCst));
    act(&mut a, PictureAction::Cancel(hex(&id)));
    go.store(true, Ordering::SeqCst);
    until(&mut a, &mut b, "stopped in its last moment", 30, |a, _| ended(a));
    left("the last moment");
    assert!(tiles(&a)[0].here.is_none());

    act(&mut a, PictureAction::Open(hex(&id)));
    until(&mut a, &mut b, "asked again, here", 60, |a, _| tiles(a)[0].here.is_some());
    assert!(crate::device_pictures::valid_capture(&tiles(&a)[0].here.clone().unwrap()));
}
