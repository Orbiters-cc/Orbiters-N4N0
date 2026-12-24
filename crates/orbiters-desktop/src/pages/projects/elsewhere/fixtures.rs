//! Made-up projects of made-up computers, for the screenshots (`screenshot/projects_elsewhere.rs`) and the tests: one row
//! for each state the panel and the cards can say.

use super::super::state::{State as PageState, STAND_IN_PROJECTS};
use orbiters_project_sync::{Counts, Exclusions, Key, Project as Row, Reason, Snapshot, State};
use orbiters_projects::discovery::{self, Kind};
use std::path::PathBuf;

/// The scenes: what each is about is the row it changes in [`rows`].
pub(crate) const SCENES: &[&str] = &[
    "projects-elsewhere",
    "projects-elsewhere-hidden",
    "projects-elsewhere-only",
    "projects-elsewhere-open",
    "projects-elsewhere-offline",
    "projects-elsewhere-no-room",
    "projects-elsewhere-no-size",
    "projects-elsewhere-copying",
    "projects-elsewhere-waiting",
    "projects-elsewhere-game",
    "projects-elsewhere-stopped",
    "projects-elsewhere-gone",
    "projects-elsewhere-failed",
    "projects-elsewhere-same",
    "projects-elsewhere-two",
    "projects-elsewhere-updating",
    "projects-elsewhere-away",
    "projects-elsewhere-paused",
    "projects-elsewhere-changed",
    "projects-elsewhere-changed-other",
    "projects-elsewhere-changed-three",
    "projects-elsewhere-package",
    "projects-elsewhere-big",
    "projects-elsewhere-restored",
    "projects-elsewhere-beside",
    "projects-elsewhere-kept",
    "projects-elsewhere-brought-back",
    "projects-elsewhere-name",
    "projects-elsewhere-packages",
    "projects-elsewhere-menu",
    "projects-elsewhere-paused-there",
    "projects-elsewhere-twin",
    "projects-elsewhere-keeper",
    "projects-elsewhere-stuck",
    "projects-elsewhere-rescued",
    "projects-elsewhere-late",
    "projects-elsewhere-later",
    "projects-elsewhere-bringing",
    "projects-elsewhere-asks-there",
    "projects-elsewhere-package-there",
    "projects-elsewhere-ended",
    "projects-elsewhere-busy",
];

/// The computers of the scenes: how the rows name them, and their names.
pub(crate) const DEVICES: [(&str, &str); 2] = [("desk", "Desk PC"), ("laptop", "Travel laptop")];

const MAIN: &str = "My avatars";
const BESIDE: &str = "My avatars (conflict)";
const GB: u64 = 1_000_000_000;

fn at(name: &str) -> PathBuf {
    PathBuf::from(format!("{STAND_IN_PROJECTS}/{name}"))
}

/// A small picture as another computer sends one.
fn cover(hue: [f32; 3]) -> String {
    use base64::Engine as _;
    let picture = image::RgbImage::from_fn(96, 54, |x, y| {
        let (fx, fy) = (x as f32 / 96.0, y as f32 / 54.0);
        let glow = (1.0 - ((fx - 0.6).powi(2) + (fy - 0.4).powi(2)).sqrt() * 1.3).clamp(0.0, 1.0);
        let hill = fy > 0.72 + 0.08 * (fx * 7.0).sin();
        let k = if hill { 0.25 } else { 0.35 + 0.65 * glow };
        image::Rgb(hue.map(|c| (c * k) as u8))
    });
    let mut bytes = Vec::new();
    let _ = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 80).encode_image(&picture);
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

pub(super) fn row(id: &str, device: &str, name: &str) -> Row {
    Row {
        key: Key { device: device.into(), id: id.into() },
        name: name.into(),
        unity: "2022.3.22f1".into(),
        kind: Kind::Avatars,
        hidden: false,
        modified: discovery::now() - 5 * 3600,
        bytes: Some(7 * GB),
        cover_jpeg: String::new(),
        online: true,
        excluded: Exclusions::default(),
        following: false,
        state: State::Available,
        destination: None,
        matching: vec![],
        paused_by: vec![],
        requested: false,
        waiting_for: None,
        restore_on: None,
        choice_ended: None,
        question_revision: None,
        error_device: None,
        files: 48_210,
        required_bytes: Some(8_300_000_000),
        free_bytes: Some(212 * GB),
        conflict: None,
        conflict_reason: None,
        can_bring_back: false,
        recovered: None,
        retained_files_only: false,
        recovery_error: None,
        item: None,
    }
}

fn big() -> State {
    let count = |removed, replaced, files| Counts { removed, replaced, files };
    State::Confirm { revision: [7; 32], removed: 214, replaced: 1_082, files: 3_120, assets: count(12, 80, 1_900), settings: count(0, 4, 40), packages: count(202, 998, 1_180) }
}

/// What the other computers have in the scene `name`.
pub(crate) fn rows(name: &str) -> Snapshot {
    let scene = name.strip_prefix("projects-elsewhere").unwrap_or_default().trim_start_matches('-');
    let mut main = Row { destination: Some(at(MAIN)), following: true, state: State::Following, ..row("main", "desk", MAIN) };
    let mut festival = Row {
        cover_jpeg: cover([240.0, 150.0, 90.0]),
        bytes: Some(12_400_000_000),
        required_bytes: Some(13_600_000_000),
        excluded: Exclusions { git: true, user_settings: true, logs: true, node_modules: false },
        ..row("festival", "desk", "Festival outfits") // i18n: not shown (sample data of the screenshot scenes)
    };
    let cabin = Row {
        cover_jpeg: cover([110.0, 150.0, 230.0]),
        kind: Kind::Worlds,
        online: false,
        modified: discovery::now() - 70 * 3600,
        bytes: Some(3_100_000_000),
        ..row("cabin", "laptop", "Winter cabin world") // i18n: not shown (sample data of the screenshot scenes)
    };
    let old = Row { hidden: true, modified: discovery::now() - 900 * 3600, ..row("old", "laptop", "Old experiments") }; // i18n: not shown (sample data of the screenshot scenes)
    let mut more = Vec::new();
    let copying = State::Copying { bytes: 5_300_000_000, total: 12_400_000_000 };
    let failed = |device: &str, reason, item: Option<&str>| (State::Error(reason), item.map(str::to_string), Some(device.to_string()));
    match scene {
        "offline" => festival.online = false,
        "no-room" => festival.free_bytes = Some(6 * GB),
        "no-size" => festival.bytes = None,
        "copying" | "menu" => festival.state = copying,
        "waiting" => (festival.state, festival.online) = (State::Waiting, false),
        "game" => (festival.state, festival.online) = (State::Waiting, false),
        "stopped" => festival.state = State::Stopped,
        "gone" => festival.state = State::Error(Reason::Missing),
        "failed" => festival.state = State::Error(Reason::Invalid),
        "two" => more.push(Row { key: Key { device: "laptop".into(), id: "main".into() }, online: false, ..main.clone() }),
        "updating" => main.state = State::Copying { bytes: 48_000_000, total: 210_000_000 },
        "away" => main.online = false,
        "paused" => (main.state, main.following, main.paused_by) = (State::Stopped, false, vec!["this".into()]),
        "paused-there" => (main.state, main.following, main.paused_by) = (State::Stopped, false, vec!["desk".into()]),
        "twin" => (main.state, main.following, main.destination, main.matching) = (State::Available, false, None, vec![at(MAIN)]),
        "changed-three" => {
            (main.state, main.following, main.conflict) = (State::Conflict, false, Some(at(BESIDE)));
            more.push(Row { key: Key { device: "laptop".into(), id: "main".into() }, conflict: Some(at("My avatars (conflict) 2")), ..main.clone() });
        }
        "stuck" => (main.state, main.following, main.error_device) = (State::Error(Reason::Recovery), false, Some("this".into())),
        "rescued" => {
            (main.state, main.following, main.paused_by) = (State::Stopped, false, vec!["this".into()]);
            (main.recovered, main.retained_files_only) = (Some(at("My avatars (recovered files)")), true);
        }
        "changed" | "changed-other" => (main.state, main.following, main.conflict) = (State::Conflict, false, Some(at(BESIDE))),
        "package" => {
            (main.state, main.following, main.conflict) = (State::Conflict, false, Some(at(BESIDE)));
            (main.conflict_reason, main.item) = (Some(Reason::PackageConflict), Some("com.sample.toolkit".into()));
        }
        "later" => main.state = big(),
        "bringing" => main.state = State::BringingBack { bytes: 6_100_000_000, total: 17_900_000_000 },
        "asks-there" => (main.state, main.waiting_for, main.restore_on) = (State::Waiting, Some("desk".into()), Some("desk".into())),
        "package-there" => (main.state, main.waiting_for, main.item, main.error_device) = (State::Error(Reason::PackageConflict), Some("desk".into()), Some("com.sample.toolkit".into()), Some("desk".into())),
        "ended" => (main.state, main.following, main.conflict, main.choice_ended) = (State::Conflict, false, Some(at(BESIDE)), Some("desk".into())),
        "busy" => (festival.state, festival.requested, festival.error_device) = (State::Error(Reason::UnityOpen), true, Some("desk".into())),
        "big" => main.state = big(),
        "restored" => (main.state, main.following) = (State::RestoreChoice, false),
        "beside" => main.recovery_error = Some(Reason::SavedBeside),
        "kept" => main.can_bring_back = true,
        "brought-back" => (main.can_bring_back, main.recovered) = (true, Some(at("My avatars (brought back)"))),
        "name" => (main.state, main.item, main.error_device) = failed("desk", Reason::Name, Some("Assets/Outfits/Winter?/Coat: red.mat")),
        "packages" => (main.state, main.item, main.error_device) = failed("this", Reason::Restore, Some("com.vrchat.avatars")),
        _ => {}
    }
    let mut projects = vec![main, festival, cabin, old];
    if scene == "only" {
        projects.remove(0);
    }
    projects.extend(more);
    let holders = projects
        .iter()
        .map(|r| {
            let mut who: Vec<String> = projects.iter().filter(|o| o.key.id == r.key.id).map(|o| o.key.device.clone()).collect();
            who.extend(r.destination.is_some().then(|| "this".to_string()));
            (r.key.id.clone(), who)
        })
        .collect();
    let local = projects.iter().filter_map(|r| Some((r.key.id.clone(), r.destination.clone()?))).collect();
    let keepers = (scene == "keeper").then(|| ("main".to_string(), "desk".to_string())).into_iter().collect();
    Snapshot { projects, error: (scene == "game").then_some(Reason::Paused), gallery_generation: 0, holders, local, keepers }
}

/// The page in the scene `name`: this computer's side of it, and what is open.
pub(in crate::pages::projects) fn stage(page: &mut PageState, name: &str) {
    if !SCENES.contains(&name) {
        return;
    }
    let scene = name.trim_start_matches("projects-elsewhere").trim_start_matches('-');
    if matches!(scene, "changed" | "changed-other" | "changed-three" | "package" | "ended") {
        if let Some(p) = page.scan.projects.get_mut(1) {
            (p.path, p.name) = (at(BESIDE), BESIDE.into());
        }
    }
    let first = page.scan.projects.first().map(|p| p.path.clone());
    match scene {
        "only" => page.scan.projects.clear(),
        "" | "menu" => {}
        "hidden" => page.show_hidden = true,
        // As they stand when they came while what is under the cards was being read.
        "late" => page.elsewhere.late = ["festival", "cabin"].map(String::from).into(),
        "open" | "offline" | "no-room" | "no-size" | "copying" | "waiting" | "game" | "stopped" | "gone" | "failed" | "busy" => page.elsewhere.selected = Some("festival".into()),
        "later" => {
            page.elsewhere.later.insert(("desk".into(), "main".into()));
            page.selected = first;
        }
        "changed-other" => page.selected = Some(at(BESIDE)),
        _ => page.selected = first,
    }
}
