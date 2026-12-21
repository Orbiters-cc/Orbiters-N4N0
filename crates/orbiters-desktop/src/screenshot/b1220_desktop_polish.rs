//! Batch 1220 desktop-polish screenshot scenes (appended at the end of `scenarios`):
//! - `b1220-update-restarting`: Settings › About › Updates + sidebar Update pill in immediate busy/starting state;
//! - `b1220-video-saved-highlight`: Photos & captures scrolled to & highlighting the newly recorded video + Open folder toast;
//! - `b1220-home-idle-no-close-all`: Desktop Home when VRChat / SteamVR / Virtual Desktop are all idle (Close all hidden);
//! - `b1220-home-active-close-all`: Desktop Home when VRChat + SteamVR + Virtual Desktop are active (Close all visible);
//! - `b1220-home-vrchat-linked`: Desktop Home happy `Said::Linked` card (no one-click Report button);
//! - `b1220-settings-vrchat-link-rest`: Settings › Account › Linked VRChat accounts (resting rows);
//! - `b1220-settings-vrchat-link-report-armed`: Settings › Account › Linked VRChat accounts with Report confirm armed.

use super::{Page, Scenario};
use crate::app::App;
use crate::pages::launcher::vr_start::Read;
use crate::pages::vrchat_link_card::Confirm;
use crate::parts::vrchat_link::{Linked, Said, Status as LinkStatus};
use crate::state::UpdateState;
use orbiters_core::settings::GalleryLayout;
use orbiters_i18n::tr;
use orbiters_ui::toast;

pub(super) const HOME_NAMES: [&str; 3] = [
    "b1220-home-idle-no-close-all",
    "b1220-home-active-close-all",
    "b1220-home-vrchat-linked",
];

fn scene(name: &'static str, page: Page, snapshot: crate::state::Snapshot, frames: u32) -> Scenario {
    Scenario {
        name,
        page,
        snapshot,
        frames,
        open_detail: false,
        toasts: vec![],
        pointer: None,
        scroll: 0.0,
        world: None,
        home: None,
        library: None,
    }
}

pub(super) fn fixture(name: &str) -> Option<Read> {
    if !HOME_NAMES.contains(&name) {
        return None;
    }
    super::b1219_tools::fixture("b1219-home-close-cancel")
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let base = scenarios[0].snapshot.clone();

    // 1. Item 1: Update button immediate busy feedback (both sidebar pill and Settings › About).
    let mut restarting = base.clone();
    restarting.update.enabled = true;
    restarting.update.channel = orbiters_update::channels::NIGHTLY.into();
    restarting.update.chosen = true;
    restarting.update.checked = Some(1_797_135_120);
    restarting.update.state = UpdateState::Restarting {
        version: "0.3.16".into(),
        notes: String::new(),
        older: false,
    };
    scenarios.push(scene("b1220-update-restarting", Page::Settings, restarting, 130));

    // 2. Item 2: Recording-finished popup "Open folder" + Photos & captures highlighted video card.
    scenarios.push(scene("b1220-video-saved-highlight", Page::Sessions, base.clone(), 130));

    // 3. Item 4: Home idle (Close all hidden) vs active (Close all visible).
    let mut home_base = base.clone();
    *home_base.launcher = super::launcher::data("launcher-where");
    home_base.settings.vr_start.favourite = Some("oculus".into());

    let mut home_idle = home_base.clone();
    home_idle.vrchat.running = false;
    home_idle.vrchat.remote = false;
    home_idle.steamvr.running = false;
    home_idle.virtual_desktop_active = false;
    scenarios.push(scene("b1220-home-idle-no-close-all", Page::Home, home_idle.clone(), 90));

    let mut home_active = home_base.clone();
    home_active.vrchat.running = true;
    home_active.steamvr.running = true;
    home_active.virtual_desktop_active = true;
    scenarios.push(scene("b1220-home-active-close-all", Page::Home, home_active, 90));

    // 4. Item 5: VRChat link Home happy Linked card (no Report button) + Settings resting & report confirm armed.
    let mut home_linked = home_idle;
    home_linked.vrchat_link = LinkStatus {
        read: true,
        about: Some("usr_nova".into()),
        said: Some(Said::Linked { name: "Nova".into(), proven: false }),
        ..Default::default()
    };
    scenarios.push(scene("b1220-home-vrchat-linked", Page::Home, home_linked, 90));

    let mut settings_links = base;
    settings_links.account.state = crate::state::AccountState::SignedIn {
        username: "orbiters_member".into(), // i18n: not shown (fixture username)
    };
    settings_links.vrchat_link = LinkStatus {
        read: true,
        accounts: vec![
            Linked { vrchat_id: "usr_nova".into(), display_name: "Nova".into(), primary: true, how: "app".into(), image_url: String::new(), proven: false },
            Linked { vrchat_id: "usr_alt".into(), display_name: "Kestrel".into(), primary: false, how: "app".into(), image_url: String::new(), proven: false },
        ],
        ..Default::default()
    };
    scenarios.push(scene("b1220-settings-vrchat-link-rest", Page::Settings, settings_links.clone(), 120));
    scenarios.push(scene("b1220-settings-vrchat-link-report-armed", Page::Settings, settings_links, 120));
}

pub(super) fn stage(ctx: &egui::Context, app: &mut App, name: &str, f: u32, t: f64) {
    match name {
        "b1220-update-restarting" if f == 10 => {
            app.settings_mut().open("app.updates", t);
            app.settings_mut().quietly();
        }
        "b1220-settings-vrchat-link-rest" if f == 10 => {
            app.settings_mut().open("account.vrchat-links", t);
            app.settings_mut().quietly();
        }
        "b1220-settings-vrchat-link-report-armed" if f == 10 => {
            app.settings_mut().open("account.vrchat-links", t);
            app.settings_mut().quietly();
            app.settings_mut().stage_vrchat_link_confirm(Some(Confirm::Report("usr_nova".into())));
        }
        "b1220-video-saved-highlight" if f == 75 => {
            let msg = tr!("Video saved ({seconds} s).", seconds = 18);
            app.toasts_mut().push_action(ctx, toast::Kind::Success, msg, tr("Open folder"), || {});
        }
        _ => {}
    }
}

pub(super) fn stage_gallery(gallery: &mut crate::pages::gallery::State, name: &str, f: u32, t: f64) {
    // The same gallery under the second Mac pass's notice of a recording that ended early (`mac_b1221_ui2`).
    if name != "b1220-video-saved-highlight" && name != super::mac_b1221_ui2::ENDED_EARLY {
        return;
    }
    let dir = orbiters_core::paths::stand_ins().join("ui-window-fixture");
    if f == 0 || f == 45 {
        gallery.stage_extra(super::ui_window::entries(&dir));
        gallery.stage_made_up_only();
        gallery.stage_layout(GalleryLayout::Rows);
    }
    if f == 60 {
        let target = dir.join("2026-12-10 After The Rain video-classic.mp4");
        gallery.stage_focus_video(&target, t);
    }
}
