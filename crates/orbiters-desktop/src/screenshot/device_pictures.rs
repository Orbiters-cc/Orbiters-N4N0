//! `--only gallery-devices,gallery-devices-grid,gallery-devices-share,devices-keep-copies,devices-keep-copies-full`: the pictures of the member's
//! other devices (stream P, experimental) on made-up devices and pictures. Photos & captures with this computer's made-up
//! pictures and four of other devices: one on a device reached directly ("On Desk PC"), one coming (its progress), one on a
//! device offline, one only reachable through a relay ("Direct connection not possible right now"), and a copy kept here
//! ("From Desk PC"); in Rows and in Grid. Settings › My devices with "Keep a copy of everything" copying, and refused for
//! lack of space.

use super::{Page, Scenario};
use crate::device_pictures::TileOut;
use crate::devices::{Fetching, MirrorState, MirrorView, PictureDevice, PicturesView, Reach, Shown, State, Status};
use orbiters_core::settings::GalleryLayout;
use orbiters_pictures::{hex, Entry, Kind};
use std::collections::HashSet;
use std::path::Path;

const NAMES: [&str; 6] = ["gallery-devices", "gallery-devices-grid", "gallery-devices-share", "gallery-devices-videos", "gallery-devices-open", "gallery-devices-movie"];

fn devices() -> Vec<PictureDevice> {
    vec![
        PictureDevice { key: hex(&[1; 32]), name: "Desk PC".into(), reach: Reach::Direct },
        PictureDevice { key: hex(&[2; 32]), name: "Travel laptop".into(), reach: Reach::Offline },
        PictureDevice { key: hex(&[3; 32]), name: "Cabin PC".into(), reach: Reach::NotDirect },
    ]
}

fn view(mirror: MirrorView) -> PicturesView {
    let dir = orbiters_core::paths::stand_ins().join("gallery-devices");
    PicturesView {
        revision: 1,
        thumbs_revision: 1,
        tiles_file: dir.join("tiles.bin").to_string_lossy().into(),
        tiles_key: String::new(),
        thumbs_dir: dir.to_string_lossy().into(),
        fetching: vec![Fetching { id: hex(&[12; 32]), done: 2_600_000, total: 6_100_000, failed: None, keep: false }],
        devices: devices(),
        mirror,
        truncated: false,
    }
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let base = scenarios[0].snapshot.clone();
    for name in NAMES {
        scenarios.push(Scenario { name, page: Page::Sessions, snapshot: base.clone(), frames: 140, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
    }
    let mut member = base.clone();
    member.account.state = crate::state::AccountState::SignedIn { username: "SampleMember".into() };
    member.settings.devices.sync = true;
    member.settings.devices.keep_copies = true;
    let shown = |name: &str| Shown { id: name.into(), name: name.into(), platform: "windows".into(), link: None, ..Default::default() };
    let status = |mirror: MirrorView| Status {
        state: State::Member,
        generation: 1,
        this_id: "this".into(),
        this_name: "Living room PC".into(),
        offered: Some(true),
        devices: vec![shown("Desk PC"), shown("Travel laptop")],
        pictures: Some(view(mirror)),
        ..Default::default()
    };
    for (name, state) in [
        ("devices-keep-copies", MirrorState::Copying { items: 214, of: 1_380, bytes: 2_900_000_000, of_bytes: 18_400_000_000 }),
        ("devices-keep-copies-full", MirrorState::NoRoom { needed: 64_000_000_000, free: 21_500_000_000 }),
    ] {
        let mut snapshot = member.clone();
        snapshot.devices = status(MirrorView { on: true, paused: false, state });
        // The rows are under the devices: render with `ORBITERS_SCREENSHOT_SCROLL=500` (a staged Settings scene takes no scroll).
        scenarios.push(Scenario { name, page: Page::Settings, snapshot, frames: 90, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
    }
}

fn tile(n: u8, holder: u8, name: &str, taken: u64, here: Option<&Path>, kept: bool, dims: [u32; 2]) -> TileOut {
    TileOut {
        entry: Entry {
            id: [n; 32],
            kind: if name.ends_with(".mp4") { Kind::Video } else if name == "Rooftop capture" { Kind::Capture } else { Kind::Picture },
            name: name.into(),
            taken,
            world_id: "wrld_7d3e2f10-5a4b-4c3d-9e8f-1a2b3c4d5e6f".into(),
            world_name: "Made-up Rooftop".into(),
            instance: Some("48213~friends(usr_11111111-1111-1111-1111-111111111111)~region(eu)".into()),
            people: vec!["Alex".into(), "Mika".into(), "Robin".into()],
            bytes: 6_100_000,
            dims: Some(dims),
            duration_s: if n == 12 { 123 } else if name.ends_with(".mp4") { 2 } else { 0 },
            thumb: None,
        },
        holders: vec![[holder; 32]],
        here: here.map(Path::to_path_buf),
        kept,
    }
}

/// What each gallery scenario does on frame `f`: this computer's made-up pictures, the other devices' tiles, the layout.
pub(super) fn stage(ctx: &egui::Context, gallery: &mut crate::pages::gallery::State, name: &str, f: u32) {
    if !NAMES.contains(&name) {
        return;
    }
    if f == 80 && name == "gallery-devices-open" {
        gallery.open_key(ctx, &format!("device:{}", hex(&[15; 32])));
        return;
    }
    if f == 80 && name == "gallery-devices-movie" {
        gallery.open_key(ctx, &format!("device:{}:video", hex(&[16; 32])));
        return;
    }
    // Share to … on a picture of another device, once fetched here: the existing sharing window, where the person chooses.
    if name == "gallery-devices-share" && f == 80 {
        let key = format!("device:{}", hex(&[15; 32]));
        if let Some(e) = gallery.shown().iter().find(|e| e.key == key).cloned() {
            gallery.open_share_to(ctx, e);
        }
        return;
    }
    if !(f == 0 || f == 45) {
        return;
    }
    let pictures = orbiters_core::paths::stand_ins().join("gallery-fixture");
    let local = super::gallery_layouts::entries(&pictures);
    // Thumbnails of the other devices' pictures: the made-up pictures again, named by the tiles' ids.
    let thumbs_dir = orbiters_core::paths::stand_ins().join("gallery-devices");
    let _ = std::fs::create_dir_all(&thumbs_dir);
    let shots: Vec<std::path::PathBuf> = local.iter().filter_map(|e| e.local.as_ref().map(|l| l.path().to_path_buf())).collect();
    let base = crate::controller::shares::unix("2026-10-29T19:40:00Z");
    // The copy kept here: a file of its own (as in From my devices), not one of this computer's pictures.
    let kept_copy = shots.get(5).map(|src| {
        let to = thumbs_dir.join("VRChat_2026-10-29_19-33-44.730_1920x1080.png");
        if !to.is_file() {
            let _ = std::fs::copy(src, &to);
        }
        to
    });
    let mut tiles = vec![
        tile(11, 1, "VRChat_2026-10-29_19-40-02.114_1920x1080.png", base, None, false, [960, 540]),
        tile(12, 1, "Rooftop.mp4", base - 70, None, false, [720, 720]),
        tile(13, 2, "Rooftop capture", base - 220, None, false, [960, 540]),
        tile(14, 3, "VRChat_2026-10-29_19-35-07.006_1920x1080.png", base - 290, None, false, [800, 600]),
        tile(15, 1, "VRChat_2026-10-29_19-33-44.730_1920x1080.png", base - 380, kept_copy.as_deref(), true, [900, 600]),
    ];
    if matches!(name, "gallery-devices-videos" | "gallery-devices-movie") {
        let path = thumbs_dir.join("sample.mp4");
        let _ = std::fs::write(&path, include_bytes!("../controller/testdata/dusk-320x180-2s.mp4"));
        tiles[0] = tile(16, 1, "View.mp4", base, Some(&path), false, [320, 180]);
        tiles[1] = tile(17, 1, "Sky.mp4", base - 70, Some(&path), true, [320, 180]);
    }
    // The thumbnails as the sending device makes them (JPEG, by the app's own thumbnail maker), decoded by the gallery's own
    // reader: the real path of a remote thumbnail (review S01).
    let mut thumbs = HashSet::new();
    for (t, src) in tiles.iter().zip(shots.iter()) {
        let to = thumbs_dir.join(hex(&t.entry.id));
        let made = orbiters_pictures::holder::Thumbnailer::thumbnail(&crate::device_pictures::AppThumbs, src, Kind::Picture);
        if made.is_some_and(|jpeg| std::fs::write(&to, jpeg).is_ok()) {
            thumbs.insert(hex(&t.entry.id));
        }
    }
    gallery.stage_made_up_only();
    gallery.stage_extra(local);
    gallery.stage_devices(tiles, view(MirrorView::default()), thumbs);
    gallery.stage_layout(if name == "gallery-devices-grid" { GalleryLayout::Grid } else { GalleryLayout::Rows });
}
