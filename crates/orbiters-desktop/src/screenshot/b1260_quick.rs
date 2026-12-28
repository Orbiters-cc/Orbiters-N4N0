//! `b1260-*` scenes (batch 1260, small things that were in the way): a start Easy Anti-Cheat holds or stopped, under Home's Play
//! (waiting, made again by itself, needing a restart, a repair, refused in its own words); the automation editor with a waiting
//! time of one's own, a sound of one's own and an avatar by its ID; the hand player's "Change design" in Settings; a white accent's
//! switches and online dots; N4N0's face looking at the pointer. `--only b1235-player` draws the VR bar with "Change design",
//! `--only chat` the answer to "who should I join". Made-up people, worlds and sounds only.

use super::{Page, Scenario};
use crate::app::App;
use egui::{pos2, vec2, Rect};
use orbiters_core::anticheat::{Failure, Kind};
use orbiters_core::launcher::StartHeld;
use orbiters_n4n0_core::automations::Person;
use orbiters_n4n0_core::flows::More;
use orbiters_n4n0_core::flows::{Check, Flow, Start, Step};

const HELD: [&str; 5] = ["b1260-start-waits", "b1260-start-again", "b1260-start-restart", "b1260-start-repair", "b1260-start-refused"];
const EDITOR: [&str; 4] = ["b1260-editor-wait", "b1260-editor-sound", "b1260-editor-sound-none", "b1260-editor-avatar"];

fn scene(name: &'static str, page: Page, snapshot: crate::state::Snapshot) -> Scenario {
    Scenario { name, page, snapshot, frames: 130, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None }
}

fn held(name: &str) -> StartHeld {
    let failed = |kind, code, words: &str| Some(Failure { kind, code: Some(code), words: words.into() });
    let soon = |s: i64| Some(orbiters_core::visited::now() as i64 + s);
    // i18n: not shown (Easy Anti-Cheat's own words)
    match name {
        "b1260-start-waits" => StartHeld { why: None, starts_at: soon(48) },
        "b1260-start-again" => StartHeld { why: failed(Kind::Unloading, 30005, "EAC unload timeout"), starts_at: soon(57) },
        "b1260-start-restart" => StartHeld { why: failed(Kind::Restart, 30005, "CreateService failed with 1072."), starts_at: None },
        "b1260-start-repair" => StartHeld { why: failed(Kind::Repair, 30007, "Failed to load the anti-cheat module"), starts_at: None },
        _ => StartHeld { why: failed(Kind::Refused, 30004, "Hyper-V is enabled without VBS, please turn off Hyper-V or enable VBS."), starts_at: None },
    }
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let named = |scenarios: &[Scenario], name: &str| scenarios.iter().find(|s| s.name == name).unwrap_or(&scenarios[0]).snapshot.clone();
    let mut home = named(scenarios, "b1252-wearing");
    *home.launcher = super::launcher::data("launcher-list");
    home.launcher.game = orbiters_core::launcher::Game::NotRunning;
    for name in HELD {
        let mut s = home.clone();
        s.launcher.start_held = Some(held(name));
        scenarios.push(scene(name, Page::Home, s));
    }
    let list = named(scenarios, "b1237-automation-list");
    for name in EDITOR {
        scenarios.push(scene(name, Page::Automation, list.clone()));
    }
    let mut player = named(scenarios, "b1217-player-light");
    player.n4n0.player_designs = true;
    scenarios.push(scene("b1260-player-design", Page::Settings, player));
    // A white accent: the switches' knobs, the online dots.
    let mut white = home;
    white.settings.appearance.accent = [245, 245, 245];
    scenarios.push(scene("b1260-white-home", Page::Home, white.clone()));
    let mut switches = named(scenarios, "b1217-player-light-strength");
    switches.settings.appearance.accent = [245, 245, 245];
    scenarios.push(scene("b1260-white-settings", Page::Settings, switches));
    // The face looks at the pointer, up at the right and down at the left.
    for (name, at) in [("b1260-face-right", (1250.0, 120.0)), ("b1260-face-left", (60.0, 850.0))] {
        scenarios.push(Scenario { pointer: Some(pos2(at.0, at.1)), ..scene(name, Page::Home, white_off(&white)) });
    }
}

fn white_off(s: &crate::state::Snapshot) -> crate::state::Snapshot {
    let mut s = s.clone();
    s.settings.appearance.accent = orbiters_core::appearance::AppearanceSettings::default().accent;
    s
}

/// A short made-up sound, kept in the run's own folder as one the person chose is.
fn sound() -> Person {
    let tone: Vec<[i16; 2]> = (0..24_000).map(|i| [((i as f32 * 0.06).sin() * 9_000.0) as i16; 2]).collect();
    let file = std::env::temp_dir().join(format!("orbiters-shot-{}", std::process::id())).join("Door bell.wav"); // i18n: not shown (a made-up file)
    let made = file.parent().map(std::fs::create_dir_all).transpose().is_ok() && std::fs::write(&file, orbiters_video::sound_file::write_wav(&tone)).is_ok();
    let kept = made.then(|| crate::own_sounds::keep(&file).ok()).flatten();
    if let Some(folder) = file.parent() {
        let _ = std::fs::remove_dir_all(folder);
    }
    kept.unwrap_or_default()
}

pub(super) fn stage(ctx: &egui::Context, app: &mut App, sc: &Scenario, f: u32) {
    if !sc.name.starts_with("b1260-") {
        return;
    }
    if f == 0 {
        match sc.page {
            Page::Home | Page::Automation => super::launcher::stand_in(ctx, app, (*sc.snapshot.launcher).clone()),
            Page::Settings => {
                app.open_settings(if sc.name == "b1260-player-design" { "n4n0.player-design" } else { "n4n0.player-room-light" }, 0.0);
                app.settings_mut().quietly();
            }
            _ => {}
        }
    }
    if f != 45 || !EDITOR.contains(&sc.name) {
        return;
    }
    let at = Rect::from_center_size(pos2(700.0, 260.0), vec2(600.0, 72.0));
    let pick = |n: u32, name: &str| crate::avatar_gun_picker::Pick { id: format!("avtr_00000000-0000-4000-8000-{n:012}"), name: name.into(), thumbnail: String::new() };
    let person = |p: &crate::avatar_gun_picker::Pick| Person::new(&p.id, &p.name);
    let own = [pick(1, "Rex of the Rooftops"), pick(2, "Orbit"), pick(3, "Winter coat")];
    let flow = match sc.name {
        "b1260-editor-wait" => Flow::new(Start::World, vec![Step::Wait { seconds: 135 }, Step::Picture]),
        "b1260-editor-sound" => Flow::new(Start::World, vec![Step::SoundFile { sound: sound() }]),
        "b1260-editor-sound-none" => Flow::new(Start::World, vec![Step::SoundFile { sound: Person::default() }]),
        _ => Flow { only_if: vec![Check::More(More::Avatar { avatars: vec![person(&own[0]), Person::new("avtr_00000000-0000-4000-8000-00000000abcd", "avtr_00000000-0000-4000-8000-00000000abcd")], not: false })], ..Flow::new(Start::World, vec![Step::Picture]) }, // i18n: not shown (a made-up ID)
    };
    let e = app.automation_mut().stage(at, Some(flow));
    e.stage_lists(Vec::new(), own.to_vec());
    e.stage(Some((sc.name == "b1260-editor-avatar", 0)), false);
}
