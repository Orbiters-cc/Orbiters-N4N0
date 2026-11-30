//! `--only devices`: Settings, Account, My devices (stream F of 2026-11-30), on made-up devices: off, working with a laptop and a
//! new device asking to join (its code), this device waiting to be added (the codes the others show), and Orbiters unreachable.

use super::{Page, Scenario};
use crate::app::App;
use crate::devices::{Shown, State, Status};

/// Opens the card for a `devices-` scene.
pub(super) fn stage(app: &mut App, name: &str, now: f64) -> bool {
    if !name.starts_with("devices-") {
        return false;
    }
    app.open_settings("account.devices", now);
    app.settings_mut().quietly();
    true
}

fn laptop() -> Shown {
    Shown { id: "laptop".into(), name: "Travel laptop".into(), platform: "macos".into(), last_seen: Some("2026-11-30T13:42:10.000Z".into()), pending: false, code: None }
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let mut base = scenarios[0].snapshot.clone();
    base.account.state = crate::state::AccountState::SignedIn { username: "SampleMember".into() };
    let scene = |name: &'static str, sync: bool, devices: Status| {
        let mut snapshot = base.clone();
        snapshot.settings.devices.sync = sync;
        snapshot.devices = devices;
        Scenario { name, page: Page::Settings, snapshot, frames: 90, splash: false, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None }
    };
    scenarios.push(scene("devices-off", false, Status::default()));
    let asking = Shown { id: "new".into(), name: "Living room PC".into(), platform: "windows".into(), last_seen: None, pending: true, code: Some("482913".into()) };
    scenarios.push(scene("devices-ready", true, Status { state: State::Ready, this_id: "this".into(), this_name: "Desk PC".into(), devices: vec![laptop(), asking], codes: vec![], busy: false }));
    scenarios.push(scene("devices-pending", true, Status { state: State::Pending, this_id: "this".into(), this_name: "Desk PC".into(), devices: vec![laptop()], codes: vec![("Travel laptop".into(), "105274".into())], busy: false }));
    scenarios.push(scene("devices-unavailable", true, Status { state: State::Unavailable(orbiters_i18n::tr("Orbiters can't be reached for your devices right now.").into()), ..Default::default() }));
}
