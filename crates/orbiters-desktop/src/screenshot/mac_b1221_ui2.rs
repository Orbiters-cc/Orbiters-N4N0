//! Second Mac interface pass of 2026-12-21 (branch mac/b1221-ui2), appended at the end of `scenarios`: Home's Close on a Mac, which
//! closes only the VRChat session Home started (`pages::launcher::vr_start::quit_row`, a Mac has no headset row around it):
//! - `mac-ui2-home-close-idle`: the game Home started is running, its power button at the end of Play's row;
//! - `mac-ui2-home-close-confirm`: pressed once: Cancel, the one VRChat chip and Close in the button's place;
//! - `mac-ui2-home-close-starting`: confirmed, nothing asked yet (a press still cancels);
//! - `mac-ui2-home-close-closing`: VRChat asked to close (nothing left to cancel on a Mac);
//! - `mac-ui2-video-ended-early`: Photos & captures with the new video highlighted under "Recording ended early", its Open folder.
//!
//! Windows draws these scenes too, as its own Close all (VRChat running, no headset).

use super::{Page, Scenario};
use crate::parts::quit_all::{Selection, State};
use orbiters_core::launcher::{Game, LaunchMode};

pub(super) const ENDED_EARLY: &str = "mac-ui2-video-ended-early";

pub(super) const HOME_NAMES: [&str; 4] = ["mac-ui2-home-close-idle", "mac-ui2-home-close-confirm", "mac-ui2-home-close-starting", "mac-ui2-home-close-closing"];

fn scene(name: &'static str, snapshot: crate::state::Snapshot) -> Scenario {
    Scenario { name, page: Page::Home, snapshot, frames: 90, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None }
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let mut home = scenarios[0].snapshot.clone();
    *home.launcher = super::launcher::data("launcher-where");
    // The game Home started: on a Mac its session's pid and the features it was started with.
    home.launcher.game = Game::Running(LaunchMode::Desktop);
    home.launcher.desktop_game = Some(42);
    home.launcher.home_features = Some(Default::default());
    home.vrchat.running = true;
    home.vrchat.remote = false;
    home.steamvr.running = false;
    home.virtual_desktop_active = false;
    for (name, state) in HOME_NAMES.into_iter().zip([State::Idle, State::Idle, State::Starting, State::ClosingVrchat]) {
        let mut snap = home.clone();
        snap.quit_all.state = state;
        scenarios.push(scene(name, snap));
    }
    let base = scenarios[0].snapshot.clone();
    scenarios.push(Scenario { page: Page::Sessions, frames: 130, ..scene(ENDED_EARLY, base) });
}

pub(super) fn stage(ctx: &egui::Context, app: &mut crate::app::App, name: &str, frame: u32) {
    if name == HOME_NAMES[1] && frame >= 1 {
        crate::pages::launcher::vr_start::arm_quit_for_fixture(ctx, u64::MAX, Selection::all(false));
    }
    // What `App` says of a recording that stopped before Stop (`Notice::VideoSaved { interrupted: true }`), with its button.
    if name == ENDED_EARLY && frame == 75 {
        use orbiters_i18n::tr;
        let msg = orbiters_i18n::tr!("Recording ended early. Saved {seconds} s of video.", seconds = 18);
        app.toasts_mut().push_action(ctx, orbiters_ui::toast::Kind::Success, msg, tr("Open folder"), || {});
    }
}
