//! The other devices' pictures (stream P) on two of this app's real controllers, end to end in one process: each with its
//! account's actor on the in-memory reference server and the real link over loopback (as `devices_link_tests.rs`), and
//! made-up pictures in temporary folders. The index crosses on the link, the mailbox carries only a two-number pointer,
//! thumbnails and originals arrive, and a restart, the switch going off mid-transfer, and a removal leave nothing behind
//! that should not be there.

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
    d.ctl.update(|s| {
        s.settings.experimental.device_link = true;
        s.settings.experimental.device_pictures = true;
    });
}

fn view(d: &Dev) -> Option<PicturesView> {
    d.status().pictures
}

fn tiles(d: &Dev) -> Vec<orbiters_pictures::tiles::TileOut> {
    view(d).map(|v| crate::device_pictures::read_tiles(std::path::Path::new(&v.tiles_file))).unwrap_or_default()
}

fn act(d: &mut Dev, a: PictureAction) {
    assert!(d.actor.handle(Msg::Act(Action::Pictures(a))));
}

fn until(a: &mut Dev, b: &mut Dev, what: &str, secs: u64, done: impl Fn(&Dev, &Dev) -> bool) {
    let start = Instant::now();
    while !done(a, b) {
        if start.elapsed() > Duration::from_secs(secs) {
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

fn scans(a: &Dev, b: &Dev, b_dir: PathBuf) {
    let mut s = crate::device_link::TEST_SCANS.locked();
    s.insert(a.actor.engine.id().to_string(), Arc::new(Vec::new));
    s.insert(b.actor.engine.id().to_string(), scan_of(b_dir));
}

fn copies_of(name: &str) -> PathBuf {
    orbiters_core::paths::documents_root().join(crate::device_pictures::FROM_MY_DEVICES).join(name)
}

#[test]
fn a_device_s_pictures_reach_the_other_directly_and_only_a_pointer_rides_the_mailbox() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    let name = format!("Made-up laptop {}", &b.actor.engine.id().to_string()[..6]);
    b.ctl.update(|s| s.settings.devices.name = name.clone());
    let b_dir = Scratch::new();
    let files: Vec<PathBuf> = (0..3).map(|n| png(b_dir.path(), &format!("VRChat_made_up_{n}.png"), n * 40 + 1)).collect();
    scans(&a, &b, b_dir.path().to_path_buf());
    // Off by default: nothing runs.
    a.pump();
    assert!(view(&a).is_none());
    on(&a);
    on(&b);
    until(&mut a, &mut b, "b's three pictures listed on a", 30, |a, _| tiles(a).len() == 3);
    let t = tiles(&a);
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

    // Thumbnails of the tiles in view.
    let ids: Vec<String> = t.iter().map(|t| hex(&t.entry.id)).collect();
    act(&mut a, PictureAction::Seen(ids.clone()));
    until(&mut a, &mut b, "the thumbnails", 30, |a, _| {
        let v = view(a).unwrap();
        ids.iter().all(|id| std::path::Path::new(&v.thumbs_dir).join(id).is_file())
    });

    // An original opened: in From my devices/<b's name>, its bytes those of b's file, never over one there.
    let first = t[0].entry.clone();
    let dest = copies_of(&name);
    std::fs::create_dir_all(&dest).unwrap();
    std::fs::write(dest.join(&first.name), b"the person's own file").unwrap();
    act(&mut a, PictureAction::Open(hex(&first.id)));
    until(&mut a, &mut b, "the original here", 30, |a, _| tiles(a).iter().any(|t| t.entry.id == first.id && t.here.is_some()));
    let here = tiles(&a).into_iter().find(|t| t.entry.id == first.id).unwrap();
    let path = here.here.unwrap();
    assert!(path.starts_with(&dest) && path != dest.join(&first.name), "{path:?}");
    assert_eq!(std::fs::read(dest.join(&first.name)).unwrap(), b"the person's own file");
    assert_eq!(orbiters_pictures::fsx::hash_file(&path).unwrap(), first.id);
    assert!(!here.kept);
    act(&mut a, PictureAction::Keep(hex(&first.id)));
    until(&mut a, &mut b, "kept", 10, |a, _| tiles(a).iter().any(|t| t.entry.id == first.id && t.kept));

    // Deleted on b: b's index loses it, a's copy stays and still shows (with no device holding it).
    let deleted = files.iter().find(|f| orbiters_pictures::fsx::hash_file(f).unwrap() == first.id).unwrap();
    std::fs::remove_file(deleted).unwrap();
    b.actor.direct.as_ref().unwrap().pictures().unwrap().send(crate::device_pictures::Cmd::Rescan);
    until(&mut a, &mut b, "the deletion read on a", 30, |a, _| tiles(a).iter().any(|t| t.entry.id == first.id && t.holders.is_empty()));
    assert!(path.is_file(), "deleting on one device never deletes on another");
    assert_eq!(tiles(&a).len(), 3);

    // A crash of a's actor: on its restart the list is there at once (kept), before anything is asked again.
    a.restart(&srv);
    a.pump();
    assert_eq!(tiles(&a).len(), 3);
}

#[test]
fn switched_off_mid_transfer_or_removed_nothing_is_placed_and_the_tiles_go() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    let name = format!("Made-up desk {}", &b.actor.engine.id().to_string()[..6]);
    b.ctl.update(|s| s.settings.devices.name = name.clone());
    let b_dir = Scratch::new();
    // A large original: long enough to be cut in the middle.
    let big = b_dir.path().join("VRChat_made_up_big.png");
    let mut x = 0x9e37_79b9_7f4a_7c15u64;
    let bytes: Vec<u8> = (0..(160u32 << 20) / 8)
        .flat_map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x.to_le_bytes()
        })
        .collect();
    std::fs::write(&big, &bytes).unwrap();
    drop(bytes);
    scans(&a, &b, b_dir.path().to_path_buf());
    on(&a);
    on(&b);
    until(&mut a, &mut b, "listed", 30, |a, _| tiles(a).len() == 1);
    let id = tiles(&a)[0].entry.id;
    act(&mut a, PictureAction::Open(hex(&id)));
    until(&mut a, &mut b, "the transfer under way", 30, |a, _| view(a).unwrap().fetching.iter().any(|f| f.done > 0));
    // Switched off now: the pictures stop and are waited for; nothing appears in From my devices.
    let t = Instant::now();
    a.ctl.update(|s| s.settings.experimental.device_pictures = false);
    a.pump();
    assert!(view(&a).is_none());
    assert!(t.elapsed() < Duration::from_secs(5), "stopped promptly: {:?}", t.elapsed());
    assert!(std::fs::read_dir(copies_of(&name)).map_or(true, |mut r| r.next().is_none()), "nothing placed");

    // On again: the list comes back from what was kept; then a removes b: b's tiles go, and nothing more comes.
    a.ctl.update(|s| s.settings.experimental.device_pictures = true);
    until(&mut a, &mut b, "listed again", 30, |a, _| tiles(a).len() == 1);
    let b_id = b.actor.engine.id().to_string();
    a.press(Action::Remove(b_id));
    until(&mut a, &mut b, "b's tiles gone", 30, |a, _| tiles(a).is_empty());
    act(&mut a, PictureAction::Open(hex(&id)));
    for _ in 0..20 {
        a.pump();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(std::fs::read_dir(copies_of(&name)).map_or(true, |mut r| r.next().is_none()), "nothing placed after the removal");
    // b learns it was removed: its link and its pictures stop.
    b.pump();
    assert!(b.actor.direct.is_none() && view(&b).is_none());
    // An account switch drops the actor with its link and its pictures (joined, not left running).
    let t = Instant::now();
    drop(a);
    assert!(t.elapsed() < Duration::from_secs(5));
}
