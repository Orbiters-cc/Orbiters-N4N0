//! Batch 1264, the avatar worn in SteamVR before VRChat runs: its switch in Settings › In the headset, off (as it comes) and on.

use super::{Page, Scenario};

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    for (name, on) in [("settings-avatar-in-vr", false), ("settings-avatar-in-vr-on", true)] {
        let mut snapshot = scenarios[0].snapshot.clone();
        snapshot.settings.avatar_in_vr = on;
        scenarios.push(Scenario { name, page: Page::Settings, snapshot, frames: 120, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
    }
    // Batch 1291: worn now, its face told by nobody and by the headset.
    use crate::overlay::worn::face::{FaceFrom, FaceHelp};
    for (name, face) in [
        ("settings-avatar-in-vr-face", FaceFrom::default()),
        ("settings-avatar-in-vr-face-told", FaceFrom::VirtualDesktop),
        ("settings-avatar-in-vr-face-help", FaceFrom::Nobody(FaceHelp::VirtualDesktop)),
    ] {
        let mut snapshot = scenarios[0].snapshot.clone();
        snapshot.settings.avatar_in_vr = true;
        (snapshot.steamvr.avatar_worn, snapshot.steamvr.avatar_face) = (true, face);
        scenarios.push(Scenario { name, page: Page::Settings, snapshot, frames: 120, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
    }
}
