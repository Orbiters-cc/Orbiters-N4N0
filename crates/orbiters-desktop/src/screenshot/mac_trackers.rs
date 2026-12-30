//! Body trackers on a Mac, appended at the end of `scenarios`, on a Mac alone (`--only mac-trackers`; `--language de --width 960` for long words and a narrow window): VR settings' card
//! before any were added, each step of the first time, the days after, what can be wrong, and the line under Play in VR. Nobody's trackers: `body_trackers::made_up`.

use super::{HomeShot, MenuPage, Page, Scenario};
use crate::body_trackers::{made_up, Getting, Item, Problem, Reset, Server, Setup, Status};
use orbiters_core::launcher::{Game, GameProfile, LaunchMode};
use orbiters_trackers::{Battery, Part, State};

const NAMES: [&str; 32] = [
    "mac-trackers-none", "mac-trackers-elsewhere", "mac-trackers-downloading", "mac-trackers-checking", "mac-trackers-find", "mac-trackers-found", "mac-trackers-tap", "mac-trackers-tap-leg",
    "mac-trackers-height", "mac-trackers-stand", "mac-trackers-count", "mac-trackers-again", "mac-trackers-lean", "mac-trackers-done", "mac-trackers-daily", "mac-trackers-looking",
    "mac-trackers-empty", "mac-trackers-low", "mac-trackers-calling", "mac-trackers-reset", "mac-trackers-reset-failed", "mac-trackers-network", "mac-trackers-nobody", "mac-trackers-slimevr",
    "mac-trackers-no-download", "mac-trackers-no-start", "mac-trackers-in-game", "mac-trackers-not-in-game",
    // Home: the tile, and the line under Play.
    "mac-trackers-home", "mac-trackers-play-well", "mac-trackers-play-low", "mac-trackers-play-off",
];

fn part(name: &str) -> &str {
    name.trim_start_matches("mac-trackers-")
}

fn first_time(step: Setup, on: usize) -> Status {
    let mut s = made_up();
    s.height_cm = None;
    for item in s.list.iter_mut().skip(on) {
        (item.part, item.state) = (None, Some(State::NotPlaced));
    }
    s.setup = Some(step);
    s
}

fn status(part: &str) -> Status {
    let problem = |problem| Status { problem: Some(problem), ..made_up() };
    let quiet = |mut s: Status| {
        s.list.iter_mut().for_each(|i| (i.state, i.battery) = (None, None));
        s
    };
    match part {
        "none" | "home" => Status::default(),
        "elsewhere" => Status { elsewhere: true, ..Default::default() },
        "downloading" => Status { added: true, getting: Some(Getting::Downloading { percent: 43, megabytes: 64 }), ..Default::default() },
        "checking" => Status { added: true, getting: Some(Getting::Checking), ..Default::default() },
        "find" => Status { added: true, server: Server::On, setup: Some(Setup::Find { found: 0 }), ..Default::default() },
        "found" => Status { list: Vec::new(), ..first_time(Setup::Find { found: 6 }, 0) },
        "tap" => first_time(Setup::Tap { part: Part::UpperChest, placed: 0, found: 6 }, 0),
        "tap-leg" => first_time(Setup::Tap { part: Part::LeftLowerLeg, placed: 3, found: 6 }, 3),
        "height" => first_time(Setup::Height, 6),
        "stand" => first_time(Setup::Stand { again: false }, 6),
        "count" => Status { reset: Some(Reset::Counting(3)), ..first_time(Setup::Stand { again: false }, 6) },
        "again" => first_time(Setup::Stand { again: true }, 6),
        "lean" => Status { reset: Some(Reset::Counting(2)), ..first_time(Setup::Lean, 6) },
        "done" => first_time(Setup::Done, 6),
        "looking" => Status { server: Server::Starting, ..quiet(made_up()) },
        "empty" => Status { list: Vec::new(), ..made_up() },
        "low" | "play-low" | "play-off" => {
            let mut s = made_up();
            if part != "play-off" {
                s.list[1].battery = Some(Battery { share: 0.09, charging: false });
            }
            if part != "play-low" {
                (s.list[3].state, s.list[4].state) = (Some(State::Off), Some(State::Lost));
                s.list[2].state = Some(State::Weak);
                s.list[0].battery = Some(Battery { share: 0.4, charging: true });
                s.list.push(Item { id: 9, name: Some("Spare".into()), part: None, state: Some(State::NeedsUpdate), battery: None });
            }
            s
        }
        "calling" => Status { calling: 2, ..made_up() },
        "reset" => Status { reset: Some(Reset::Counting(3)), ..made_up() },
        "reset-failed" => Status { reset: Some(Reset::Failed), ..made_up() },
        "network" => quiet(problem(Problem::LocalNetwork)),
        "nobody" => quiet(problem(Problem::NobodyAnswers)),
        "slimevr" => quiet(problem(Problem::SlimeVrOpen)),
        "no-download" => Status { added: true, problem: Some(Problem::NoDownload), ..Default::default() },
        "no-start" => Status { server: Server::Off, ..quiet(problem(Problem::NoStart)) },
        "in-game" | "play-well" => Status { in_game: true, ..made_up() },
        "not-in-game" => problem(Problem::NotInGame),
        _ => made_up(),
    }
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    if !cfg!(target_os = "macos") {
        return;
    }
    let mut base = scenarios[0].snapshot.clone();
    *base.launcher = super::launcher::data("launcher-where");
    base.launcher.vr.offered = true;
    base.settings.launch.mac_vr = true;
    for name in NAMES {
        let part = part(name);
        let mut snapshot = base.clone();
        *snapshot.trackers = status(part);
        if part.starts_with("play") {
            snapshot.launcher.game = Game::Running(LaunchMode::Vr);
            snapshot.launcher.profiles = vec![GameProfile { profile: 0, account: Some("Sample Me".into()), running: Some(LaunchMode::Vr), starting: None, assistant: false }];
            snapshot.launcher.desktop_game = Some(42);
        }
        let home = (part != "home" && !part.starts_with("play")).then_some(HomeShot { page: MenuPage::Tracking, samples: true });
        scenarios.push(Scenario { name, page: Page::Home, snapshot, frames: 110, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home, library: None });
    }
}
