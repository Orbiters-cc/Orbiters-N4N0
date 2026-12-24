//! `--only projects-elsewhere,projects-elsewhere-open,…`: the Unity projects of the person's other computers on the
//! page (`pages/projects/elsewhere.rs`), on made-up projects and computers, one scene for each state; and the switch in
//! Settings, My devices (`devices-projects`).

use super::{Page, Scenario};
use crate::devices::{Shown, State, Status};
use crate::pages::projects::{elsewhere_rows, ELSEWHERE_DEVICES, ELSEWHERE_SCENES};

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let mut base = scenarios[0].snapshot.clone();
    base.account.state = crate::state::AccountState::SignedIn { username: "SampleMember".into() };
    base.settings.devices.sync = true;
    base.vrchat.running = false;
    let status = |name: &str| Status {
        state: State::Member,
        generation: 1,
        this_id: "this".into(),
        this_name: "Living room PC".into(),
        offered: Some(true),
        devices: ELSEWHERE_DEVICES.iter().map(|(id, name)| Shown { id: (*id).into(), name: (*name).into(), platform: "windows".into(), ..Default::default() }).collect(),
        projects: Some(elsewhere_rows(name)),
        ..Default::default()
    };
    for &name in ELSEWHERE_SCENES {
        let mut snapshot = base.clone();
        snapshot.devices = status(name);
        snapshot.vrchat.running = name.ends_with("-game");
        scenarios.push(Scenario { name, page: Page::Projects, snapshot, frames: if name.ends_with("-menu") { 100 } else { 90 }, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
    }
    let mut snapshot = base.clone();
    snapshot.devices = status("projects-elsewhere");
    scenarios.push(Scenario { name: "devices-projects", page: Page::Settings, snapshot, frames: 90, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
}
