//! `--only devices`: Settings, Account, My devices (stream F of 2026-11-30), on made-up devices: off, working with a laptop and a
//! new device asking to join (its code), this device waiting to be added (the codes the others show), and Orbiters unreachable.

use super::{Page, Scenario};
use crate::app::App;
use crate::devices::{Compared, Reset, Shown, State, Status};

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
    Shown { id: "laptop".into(), name: "Travel laptop".into(), platform: "macos".into(), last_seen: Some("2026-11-30T13:42:10.000Z".into()), pending: false, code: None, comparing: false }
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
    let asking = |code: Option<&str>, comparing: bool| Shown { id: "new".into(), name: "Living room PC".into(), platform: "windows".into(), last_seen: None, pending: true, code: code.map(Into::into), comparing };
    let ready = |asking: Shown| Status { state: State::Ready, this_id: "this".into(), this_name: "Desk PC".into(), devices: vec![laptop(), asking], ..Default::default() };
    // A new device asking to join: Compare codes first; then, compared, its code and Add.
    scenarios.push(scene("devices-compare", true, ready(asking(None, false))));
    scenarios.push(scene("devices-ready", true, ready(asking(Some("482913"), false))));
    let pending = Status { state: State::Pending, this_id: "this".into(), this_name: "Desk PC".into(), devices: vec![laptop()], codes: vec![Compared { id: "laptop".into(), name: "Travel laptop".into(), code: "105274".into(), confirmed: false }], ..Default::default() };
    scenarios.push(scene("devices-pending", true, pending.clone()));
    // Reset by another device's Start over: said first.
    let reset = Reset { name: "Travel laptop".into(), platform: "macos".into(), at: "2026-11-30T14:02:00.000Z".into() };
    scenarios.push(scene("devices-reset", true, Status { codes: vec![], reset: Some(reset), ..pending }));
    scenarios.push(scene("devices-unavailable", true, Status { state: State::Unavailable(orbiters_i18n::tr("Orbiters can't be reached for your devices right now.").into()), ..Default::default() }));
}
