//! The layers of this crate, and that no file reaches above its own (XCT-2). The crate is to be split along them (XCT-1:
//! state, service, surface, overlay | pages, the programs); the compiler will hold them then. Until it does,
//! this test does: what already reaches up is listed, and the list only shrinks.

use std::collections::BTreeMap;

/// The modules of the crate, from what knows nobody up to the programs. A module may use those of its own layer and of
/// any layer below. Two layers side by side ([`BESIDE`]) use neither each other.
const LAYERS: &[(&str, &[&str])] = &[
    // Data and what is on this computer: no service, no window.
    ("state", &[
        "addon", "audio_devices", "booster", "device", "devices", "device_link_view", "gpu", "ipc", "keys", "language", "linux", "mac_display", "mac_usb", "mailbox", "media", "member", "perf", "roster", "single", "startup", "state", "steamvr_start", "streams", "studio_player", "tracking", "views",
        "osc_off", "overlay_bell", "threads", "words", "worker", "children", "world_favorites", "system_notice", "parts",
        // Batch 1203: starting the app again once it has quit (only `single` and std), and which developer run this is.
        "relaunch", "developer_run", "win_cover",
        // The flight recorder (batch 1209): std and the OpenVR types only.
        "flight",
        // Batch 1213: `ram_alloc`, the counting allocator of `--ram-study` (std only), read by the overlay's `ram_study`.
        "ram_alloc",
        // Batch 1214: whether the desktop's panels are wanted, read from the state alone: by the recorder and the overlay.
        "panels_wanted",
        // Batch 1239: what a flow can feel, as the state carries it.
        "senses_view",
        // Batch 1214: the automations' status and commands (batch 1215's types), carried by the state and the messages.
        "automations_view",
        // Batch 1237: the OSC routes' status and commands, carried the same way.
        "osc_routes_view",
        // Batch 1216's notes of the version that runs (words only), read by the update's controller and the window's pages.
        "release_notes",
        // Tracking math and raw window frames have no overlay dependency.
        "space", "window_frames", "window_place",
        // Batch 1277: whether the window asked for is there: said by the window, judged by the service.
        "window_up",
        // Batch 1233: VR settings' status, commands, words and pictures (nothing of the app), carried by the state and the messages.
        "vr_space",
        // Batch 1304: where N4N0 shows over VRChat, its words and pictures, read from the settings alone, for the window and the headset.
        "where_shown",
        // Batch 1291: who tells the worn avatar's face, carried by the state and the messages.
        "worn_face",
        // Batch 1236: where a 3D view is made, read from the state alone, for the service, the window and the menus.
        "made_on",
        // Batch 1235: whether this computer is left alone, asked by the controller (std, the core and `perf`).
        "away",
        // Batch 1252: whether the computer runs on its battery or saves it (std and the system).
        "power",
        // Whether the screen is locked or off (the system, and a frame asked for when it is seen again).
        "screen_unseen",
        // The driver's cleared block given back after a new device (std, Windows and `threads`).
        "cleared_memory",
        // The pictures' index as this process last read it (std and the core), for the service, the window and the menus.
        "shot_index",
        // Batch 1241: what a slow quit waited for, step by step (std and the core), told by the controller and `children`.
        "quit_times",
        // Batch 1323: how long Windows held the last windows that ended, for the log (`children`, which starts them).
        "last_ends",
    ]),
    // What the service does, with no interface.
    // (Batch 1203: what the uninstaller asks the app to undo in other tools, and a Mac's data removal after a quit.)
    ("service", &["capture_picture", "controller", "device_link", "device_pictures", "device_projects", "device_reconstruct", "mac_update", "mixer_inbox", "reconstruct", "upload_prep", "usage", "uninstall_cleanup", "remove_data",
        // Batch 1215's camera Links (one picture of VRChat's camera, read; the scanner's choice of sender moved here from `qr`
        // in batch 1214), run by the controller.
        "camera_links",
        // Batch 1216's favourite headset and programs started with VRChat: what the service does with them.
        "vr_start",
        // Batch 1233: a tool that starts with VRChat taken off this computer, asked by the controller and the pages.
        "vr_tool_uninstall",
        // Batch 1222's desktop cards: what one says and what its press does (pushed by the controller, shown by `notify_card`).
        "desktop_notify",
        // Production issues 1223: a full disk said once, asked by the watchers and the update; the pages name a disk with it.
        "disk_full",
        // Batch 1260: the worn avatar packed for the person's other computers, asked by the device link.
        "avatar_pack",
        // Batch 1260: a sound of the person's own for an automation, chosen on the page and played by the controller.
        "own_sounds"]),
    // What the window and the overlay share.
    ("surface", &[
        // Batch 1291: where Home leads that the menus have too (an enum), said by the page and gone to by the menus.
        "home_ways",
        // Batch 1314: the map a board's panels are arranged on (egui and the core), for Home and the menus' All tools.
        "arrange_map",
        // Batch 1239: how far a download or an upload is, its words and its strip, for the pages and the menus.
        "transfer_view",
        // Batch 1260: the desktop seen behind the window: what the system can do, for the window, its settings and the service.
        "see_through",
        // Batch 1310: the desktop's news cards, drawn in the person's look over what is behind them (`desktop_notify` says what is on them).
        "notify_card",
        "translate_words", "appearance", "footprint_view", "live_graph", "screen_rate", "status_view", "states_view", "camera_fits", "avatar_gun_picker", "avatar_gun_ui", "public_avatars", "backend", "drag_out", "drop_link", "friend_watch_ui", "invite_me", "mac_cover", "shared_marks", "mismatch", "shared_view_ui", "wake_offer", "wallpaper_picture", "wallpaper_video", "window_rest", "world_notice", "worlds", "restart_ask", "play_intent_ui", "social_notice_ui", "vrchat_link_ui", "with_n4n0", "presence_heatmap_ui",
        // Batch 1214: a test window's scripted pointer and keys (egui and std only), read by the window.
        "dev_input",
        // Batch 1230: the window's first frames written to files (`ORBITERS_START_SHOTS`; egui and std only), read by the window.
        "start_shots",
        // Batch 1213: the window's background painted for the menus in a helper process (the window's own `appearance`).
        "ground_helper",
        // Batch 1214: the hand player (its session, view and tools), read by the window's pages and the overlay; its test window
        // gets the app's icon from `main`.
        "hand_player",
        // The tracking worker and the overlay both report to the same diagnostic log.
        "vr_log",
        // Batch 1239: an automation's file or link opened from the computer: left by the program, taken by the page.
        "automation_open",
        // Batch 1214: what an eye's picture covers (pure), read by the hand player as well as the overlay.
        "eye_mirror",
        // Batch 1235: how a closing menu's effects look (its shader and small pictures), shown by the window's settings and drawn by the overlay.
        "closing_look",
        // Batch 1237: whether this computer's screen is offered in the headset, and its button's words: the window's settings and the overlay.
        "computer_screen",
        // Batch 1235: a problem reported from the menus (its words, picture and sending), held by the overlay.
        "problem_report",
        // Batch 1252: the avatar worn, standing on Home: which one, its reading, and its picture in the window.
        "home_character",
        // Batch 1308: what is seen from the press on Play until VRChat is there: its model and its card, for the window and the headset.
        "launching",
        // Batch 1220: immediate frame-0 pending state for update buttons (egui + state only).
        "update_pending",
        // Batch 1264: what the update button says, for the window's and the Quick Menu's.
        "update_offer"]),
    ("overlay", &["calcheck", "coverage_window", "menu_host", "overlay", "qr"]),
    ("pages", &["addon_ask", "chat_bar", "pages", "splat_export"]),
    // The programs: the service's process, the window's.
    // (Batch 1284: the worn avatar out on the desktop, a process of its own.)
    ("programs", &["app", "buddy", "mac", "service", "tray", "window",
        // Batch 1318: what is seen when the window asked for takes long or does not come: shown by the service.
        "no_window",
        // The program itself (program.rs): it calls the library's `main` and nothing else.
        "program"]),
    // What developers run.
    ("developer", &["vr_idle_bench", "headset_run", "background_bench", "bench", "harness", "idle_frames", "idle_service", "link_between", "link_smoke", "overlay_soak", "screenshot",]),
];

const BESIDE: (&str, &str) = ("overlay", "pages");

/// What reached above its layer on 2026-11-25: the file, the module above, and in how many places. A number only goes
/// down, and a line goes once it reaches none. Nothing is added: what a file needs from above belongs below it.
const KNOWN: &[(&str, &str, usize)] = &[
    ("chat_bar/panel.rs", "overlay", 3),
    ("controller/assistant.rs", "overlay", 1),
    ("controller/addon_host/outside.rs", "worlds", 1),
    ("controller/assistant.rs", "pages", 2),
    ("controller/camera_tools.rs", "qr", 1),
    ("controller/launcher/launch.rs", "pages", 1),
    ("controller/n4n0.rs", "qr", 1),
    ("controller/perf.rs", "overlay", 1),
    ("controller/shares.rs", "worlds", 6),
    // Pre-existing on origin/main (overlay/worlds/catalog.rs::Answered is owned by the overlay wave).
    ("controller/streak.rs", "overlay", 2),
    ("device.rs", "controller", 1),
    ("ipc.rs", "backend", 1),
    ("ipc.rs", "controller", 31),
    ("ipc.rs", "usage", 1),
    ("linux/tray.rs", "service", 1),
    ("member.rs", "backend", 1),
    ("overlay/mod.rs", "pages", 1),
    // Pre-existing on origin/main in overlay/** and pages/** (outside service-core ownership).
    ("overlay/orbit/clip.rs", "pages", 1),
    ("overlay/orbit/mod.rs", "pages", 2),
    ("overlay/orbit/paint_bench.rs", "screenshot", 2),
    ("overlay/orbit/panels/social_sheet.rs", "pages", 1),
    ("overlay/tab.rs", "pages", 3),
    ("pages/home/mod.rs", "menu_host", 1),
    ("pages/home/tiles.rs", "overlay", 1),
    ("pages/launcher/destinations.rs", "overlay", 4),
    ("pages/launcher/vr_start.rs", "overlay", 3),
    ("pages/projects/preview_gpu.rs", "overlay", 1),
    ("pages/states.rs", "overlay", 1),
    ("pages/world_detail.rs", "overlay", 6),
    ("state.rs", "controller", 9),
    ("usage/mod.rs", "backend", 3),
    ("window_rest.rs", "overlay", 3),
    ("worlds.rs", "overlay", 2),
    ("worlds.rs", "pages", 1),
    ("worlds/at_once.rs", "overlay", 1),
];

/// The layer of `module`, by its place from the bottom.
fn layer(module: &str) -> Option<usize> {
    LAYERS.iter().position(|(_, modules)| modules.contains(&module))
}

/// Whether what is in layer `from` reaches above it, or beside it, with `to`.
fn up(from: usize, to: usize) -> bool {
    let beside = (LAYERS[from].0, LAYERS[to].0);
    to > from || beside == (BESIDE.1, BESIDE.0)
}

/// Every reference of `files` that goes up: the file and the module above, with the lines.
fn upward(files: &[(String, orbiters_core::source::File)]) -> BTreeMap<(String, String), Vec<usize>> {
    let mut out: BTreeMap<(String, String), Vec<usize>> = BTreeMap::new();
    for (name, file) in files {
        let Some(from) = file.module.first().and_then(|m| layer(m)) else { continue };
        for (line, path) in orbiters_core::source::references(file) {
            let Some(to) = path.first() else { continue };
            if layer(to).is_some_and(|l| up(from, l)) {
                out.entry((name.clone(), to.clone())).or_default().push(line);
            }
        }
    }
    out
}

fn files() -> Vec<(String, orbiters_core::source::File)> {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    orbiters_core::source::files(&src).into_iter().map(|f| (f.path.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/"), f)).collect()
}

#[test]
fn no_file_reaches_above_its_layer() {
    let files = files();
    assert!(files.len() > 200, "the crate's sources are read: {}", files.len());
    // Every module has its layer: a new one is put in one here.
    let unplaced: Vec<&str> = files.iter().filter(|(_, f)| f.module.len() == 1 && layer(&f.module[0]).is_none()).map(|(name, _)| name.as_str()).collect();
    assert!(unplaced.is_empty(), "modules of no layer (layers.rs, LAYERS): {unplaced:?}");
    let found = upward(&files);
    let mut wrong = Vec::new();
    for ((file, module), lines) in &found {
        let known: usize = KNOWN.iter().filter(|(f, m, _)| f == file && m == module).map(|(.., n)| n).sum();
        if lines.len() > known {
            let layers = (LAYERS[layer(files.iter().find(|(n, _)| n == file).unwrap().1.module[0].as_str()).unwrap()].0, LAYERS[layer(module).unwrap()].0);
            wrong.push(format!("NEW: {file} ({}) uses crate::{module} ({}) {} times, {known} known; lines {lines:?}", layers.0, layers.1, lines.len()));
        }
    }
    for (file, module, n) in KNOWN {
        let now = found.get(&(file.to_string(), module.to_string())).map_or(0, Vec::len);
        if now < *n {
            wrong.push(format!("FEWER: {file} uses crate::{module} {now} times now, {n} known: write {now} in KNOWN (or take its line out)"));
        }
    }
    if !wrong.is_empty() {
        let list: String = found.iter().map(|((f, m), l)| format!("    (\"{f}\", \"{m}\", {}),\n", l.len())).collect();
        panic!("{}\n\nEvery reference that goes up now:\n{list}", wrong.join("\n"));
    }
}

/// The test of the test: what goes up is found however it is written, what goes down or stays is not, and what only tests
/// do is theirs.
#[test]
fn a_reference_upward_is_found_however_it_is_written() {
    let file = |module: &[&str], text: &str| {
        let name = module.join("/");
        (name.clone(), orbiters_core::source::File { path: name.into(), module: module.iter().map(|m| m.to_string()).collect(), text: orbiters_core::source::production(text) })
    };
    let found = upward(&[
        file(&["controller", "maps"], "use crate::{state::Snapshot, pages::{self, home}};\nfn f(x: super::super::overlay::Ui) -> super::Controller { crate::worker::spawn() }\n#[cfg(test)]\nmod tests { use crate::window; }\nfn after() { crate::window::open() }\n"),
        file(&["pages"], "fn f() { crate::overlay::ui(); crate::controller::go(); self::home::draw(); super::app::App::new(); }"),
        file(&["overlay"], "fn f() { let s = \"crate::pages::x\"; /* crate::pages::y */ crate::worlds::z() }"),
    ]);
    let found: Vec<(&str, &str, &[usize])> = found.iter().map(|((f, m), l)| (f.as_str(), m.as_str(), l.as_slice())).collect();
    assert_eq!(
        found,
        [
            ("controller/maps", "overlay", &[2][..]),
            ("controller/maps", "pages", &[1, 1][..]),
            ("controller/maps", "window", &[5][..]),
            ("pages", "app", &[1][..]),
            ("pages", "overlay", &[1][..]),
        ]
    );
}
