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
    "projects-elsewhere-small",
];

/// The computers of the scenes: how the rows name them, and their names.
pub(crate) const DEVICES: [(&str, &str); 2] = [("desk", "Desk PC"), ("laptop", "Travel laptop")];

const MAIN: &str = "My avatars";
const BESIDE: &str = "My avatars (conflict)";
const GB: u64 = 1_000_000_000;

fn at(name: &str) -> PathBuf {
    PathBuf::from(format!("{STAND_IN_PROJECTS}/{name}"))
}

/// A made-up avatar's picture, as large as a project's own card has it.
fn picture(hue: [f32; 3]) -> image::RgbImage {
    let on = |d: f32| (0.5 - d * 180.0).clamp(0.0, 1.0);
    image::RgbImage::from_fn(480, 360, |x, y| {
        let (fx, fy) = ((x as f32 - 240.0) / 360.0, y as f32 / 360.0);
        let mut c = hue.map(|c| c * (0.2 + 0.35 * fy));
        let mut lay = |k: f32, over: [f32; 3]| (0..3).for_each(|i| c[i] += (over[i] - c[i]) * k);
        // Slats of a wall behind it, and what it stands on.
        lay(on(((fx * 14.0).fract().abs() - 0.5).abs() / 14.0 - 0.0015) * 0.35, [235.0, 235.0, 245.0]);
        lay(on(0.88 - fy), hue.map(|c| c * 0.16));
        let round = |cx: f32, cy: f32, rx: f32, ry: f32| ((((fx - cx) / rx).powi(2) + ((fy - cy) / ry).powi(2)).sqrt() - 1.0) * rx.min(ry);
        // Ears, body, head, hair, eyes, the stripes of its jacket.
        for side in [-1.0f32, 1.0] {
            lay(on(round(side * 0.13, 0.19, 0.045, 0.13)), hue.map(|c| c * 0.75));
            lay(on(round(side * 0.13, 0.2, 0.02, 0.09)), [250.0, 205.0, 205.0]);
        }
        let body = on(round(0.0, 0.86, 0.2, 0.3));
        lay(body, [44.0, 46.0, 62.0]);
        lay(body * on(((fy * 22.0).fract() - 0.5).abs() / 22.0 - 0.004), hue);
        lay(on(round(0.0, 0.42, 0.17, 0.17)), [246.0, 222.0, 206.0]);
        lay(on(round(0.0, 0.42, 0.17, 0.17)) * on(fy - 0.36 - 0.03 * (fx * 60.0).sin().abs()), hue);
        for side in [-1.0f32, 1.0] {
            lay(on(round(side * 0.065, 0.455, 0.024, 0.034)), [30.0, 32.0, 48.0]);
            lay(on(round(side * 0.065 + 0.008, 0.442, 0.007, 0.009)), [255.0; 3]);
        }
        lay(on(round(0.0, 0.53, 0.02, 0.005)), [170.0, 80.0, 90.0]);
        image::Rgb(c.map(|v| v as u8))
    })
}

const HUES: [[f32; 3]; 2] = [[240.0, 150.0, 90.0], [110.0, 150.0, 230.0]];

/// A small picture as another computer sends one.
fn cover(hue: [f32; 3]) -> String {
    use base64::Engine as _;
    let small = image::DynamicImage::ImageRgb8(picture(hue)).thumbnail(96, 96).to_rgb8();
    let mut bytes = Vec::new();
    let _ = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 75).encode_image(&small);
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

thread_local! {
    /// The scene whose sharp pictures have not come.
    static SMALL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
pub(super) fn sharp_came() {
    SMALL.set(false);
}

/// The sharp one of these, as it would have come.
pub(super) fn sharp(name: &[u8; 32]) -> Option<egui::ColorImage> {
    if SMALL.get() {
        return None;
    }
    let hue = HUES.into_iter().find(|hue| orbiters_project_sync::pictures::name(&cover(*hue)) == *name)?;
    let picture = picture(hue);
    Some(egui::ColorImage::from_rgb([480, 360], picture.as_raw()))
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
        cover_jpeg: cover(HUES[0]),
        bytes: Some(12_400_000_000),
        required_bytes: Some(13_600_000_000),
        excluded: Exclusions { git: true, user_settings: true, logs: true, node_modules: false },
        ..row("festival", "desk", "Festival outfits") // i18n: not shown (sample data of the screenshot scenes)
    };
    let cabin = Row {
        cover_jpeg: cover(HUES[1]),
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
    SMALL.set(scene == "small");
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
        "open" | "small" | "offline" | "no-room" | "no-size" | "copying" | "waiting" | "game" | "stopped" | "gone" | "failed" | "busy" => page.elsewhere.selected = Some("festival".into()),
        "later" => {
            page.elsewhere.later.insert(("desk".into(), "main".into()));
            page.selected = first;
        }
        "changed-other" => page.selected = Some(at(BESIDE)),
        _ => page.selected = first,
    }
}
