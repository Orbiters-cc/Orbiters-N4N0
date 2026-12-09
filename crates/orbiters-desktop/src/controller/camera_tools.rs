//! Camera-scoped consumers. No browser or shared QR page actions run here.
use orbiters_core::app_log::OrLog as _;
use orbiters_core::locks::*;
use super::{Controller, Shared};
use serde::{Deserialize, Serialize};

/// The demo avatar the camera's tile puts on: a build may name another (`ORBITERS_N4N0_DEMO_AVATAR`); otherwise the public N4N0 demo
/// avatar the world notice offers ([`super::notice_switch::DEMO_AVATAR_ID`]). Until batch 1209 nothing named it and the switch was never
/// offered.
pub const DEMO_AVATAR: Option<&str> = match option_env!("ORBITERS_N4N0_DEMO_AVATAR") {
    Some(id) => Some(id),
    None => Some(super::notice_switch::DEMO_AVATAR_ID),
};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Qr {
    #[default]
    Off,
    Looking,
    NoStream,
    Found {
        url: String,
    },
    Error(String),
    /// Still looking: a code is in view but could not be read (cut by the picture's edge, or not clear yet).
    Seen(orbiters_n4n0::QrGlimpse),
    /// Still looking: a code was read but holds no web link (Wi-Fi, text, an app's link): said, not opened.
    NotALink,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Demo {
    #[default]
    Idle,
    Busy,
    Done,
    Error(String),
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub qr: Qr,
    pub demo: Demo,
    pub demo_avatar: Option<String>,
    pub qr_generation: u64,
}
impl Default for Status {
    fn default() -> Self {
        Self { qr: Qr::Off, demo: Demo::Idle, demo_avatar: DEMO_AVATAR.map(str::to_owned), qr_generation: 0 }
    }
}
fn scan_event(state: &mut Qr, event: orbiters_n4n0::QrSeen) {
    use orbiters_n4n0::QrSeen;
    match event {
        QrSeen::Code(url) => {
            *state = match orbiters_n4n0_core::qr::web_link(&url) {
                Ok(url) => Qr::Found { url },
                // Read, but nothing to open: said rather than nothing at all (K-qr-detect).
                Err(_) => Qr::NotALink,
            };
        }
        QrSeen::Camera(on) if !matches!(state, Qr::Found { .. }) => *state = if on { Qr::Looking } else { Qr::NoStream },
        QrSeen::Glimpse(seen) if matches!(state, Qr::Looking | Qr::Seen(_) | Qr::NotALink) => {
            *state = seen.map_or(Qr::Looking, Qr::Seen);
        }
        QrSeen::Failed(e) => *state = Qr::Error(e),
        _ => {}
    }
}
/// The Spout sender the camera's scan reads: VRChat's camera's (empty). A debug build reads the one named in
/// `qr-test-sender.txt` in its logs' folder when there is one: the sandbox shows a code there (K-qr-page), the rest of the path
/// (scan, page, laser) being the real one. Release builds never read it.
#[cfg(not(test))]
fn test_sender() -> String {
    if !cfg!(debug_assertions) {
        return String::new();
    }
    std::fs::read_to_string(orbiters_core::paths::logs_dir().join("qr-test-sender.txt")).map(|s| s.trim().to_string()).unwrap_or_default()
}

fn begin_demo(state: &mut crate::state::Snapshot) -> bool {
    if !state.can_switch_demo_avatar() {
        return false;
    }
    state.camera_tools.demo = Demo::Busy;
    true
}
impl Controller {
    pub fn camera_qr(self: &Shared, active: bool) {
        let mut scan = self.camera_scan.locked();
        scan.take();
        self.update(|s| {
            s.camera_tools.qr_generation += 1;
            s.camera_tools.qr = if active { Qr::Looking } else { Qr::Off };
        });
        if !active {
            self.release_camera_stream(1);
            return;
        }
        if self.require_live_camera().is_err() {
            self.update(|s| s.camera_tools.qr = Qr::NoStream);
            self.release_camera_stream(1);
            return;
        }
        let values = self.camera_values();
        if self.view().camera_open_said != Some(true) || !values.iter().any(|(p,v)|p==super::CAMERA_MODE && matches!(v,orbiters_core::osc::OscValue::Int(m) if *m != 0)) {
            self.release_camera_stream(1); self.update(|s|s.camera_tools.qr=Qr::NoStream); return;
        }
        if !self.acquire_camera_stream(1, &values) { self.update(|s|s.camera_tools.qr=Qr::NoStream); return; }
        let generation = self.view().camera_tools.qr_generation;
        let weak = std::sync::Arc::downgrade(self);
        let events: orbiters_n4n0::QrEvents = Box::new(move |event| {
            if let Some(ctl) = weak.upgrade() {
                let mut scan=ctl.camera_scan.locked();
                let mut finished = false;
                ctl.update(|s| {
                    if s.camera_tools.qr_generation == generation && matches!(s.camera_tools.qr, Qr::Looking | Qr::NoStream | Qr::Seen(_) | Qr::NotALink) {
                        scan_event(&mut s.camera_tools.qr, event);
                        finished = matches!(s.camera_tools.qr, Qr::Found { .. } | Qr::Error(_));
                    }
                });
                if finished { scan.take(); ctl.release_camera_stream(1); }
            }
        });
        #[cfg(test)]
        { *self.test_qr_events.lock().unwrap() = Some(events); return; }
        #[cfg(not(test))]
        match crate::qr::start(test_sender(), events) {
            Ok(handle) => *scan = Some(handle),
            Err(e) => { self.update(|s| s.camera_tools.qr = Qr::Error(e)); self.release_camera_stream(1); },
        }
    }

    pub fn switch_demo_avatar(self: &Shared) {
        let Some(id) = DEMO_AVATAR else { return };
        if self.is_capturing() || self.view().capture.state == crate::state::CaptureState::Stopping {
            return;
        }
        let mut start = false;
        self.update(|s| {
            start = begin_demo(s);
        });
        if !start {
            return;
        }
        // The world notice's way (batch 1209): VRChat's API with the person's sign-in when it is the account playing, else OSC's
        // /avatar/change, held as done once VRChat names the avatar (`Controller::avatar_gun_wear`); its failure said as the notice says it.
        let ctl = self.clone();
        std::thread::Builder::new()
            .name("camera-demo-avatar".into())
            .spawn(move || {
                let worn = ctl.avatar_gun_wear(id, || !ctl.is_capturing());
                let signed_in = ctl.vrchat_source().direct_available();
                ctl.update(|s| {
                    s.camera_tools.demo = if worn { Demo::Done } else { Demo::Error(super::avatar_gun::Failure::DidNotFollow { signed_in }.says().into()) };
                });
            })
            .or_log("a thread could not be started");
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    /// Batch 1209: the demo avatar is asked of VRChat whenever VRChat runs and nothing is recorded, signed in here or not (the API then
    /// OSC, as the world notice's switch); never twice at once.
    #[test]
    fn demo_selection_needs_vrchat_running_and_no_recording() {
        let mut state = crate::state::Snapshot::new(orbiters_core::settings::Settings::default());
        assert_eq!(state.camera_tools.demo_avatar.as_deref(), Some(super::super::notice_switch::DEMO_AVATAR_ID), "the public demo avatar by default");
        state.vrchat.running = false;
        assert!(!begin_demo(&mut state), "no VRChat to ask");
        assert_eq!(state.camera_tools.demo, Demo::Idle);
        state.vrchat.running = true;
        state.capture.state = crate::state::CaptureState::Recording;
        assert!(!begin_demo(&mut state), "not while a recording runs");
        state.capture.state = crate::state::CaptureState::Idle;
        // Not signed in to VRChat here: OSC asks it.
        assert!(state.vrchat_login.user.is_none());
        assert!(begin_demo(&mut state));
        assert_eq!(state.camera_tools.demo, Demo::Busy);
        assert!(!begin_demo(&mut state), "one switch at a time");
    }
    #[test]
    fn scan_only_accepts_web_links_and_retains_found_result() {
        let mut state = Qr::Looking;
        scan_event(&mut state, orbiters_n4n0::QrSeen::Code("file:///private".into()));
        assert_eq!(state, Qr::NotALink, "a code read that opens nothing is said");
        scan_event(&mut state, orbiters_n4n0::QrSeen::Code("https://example.com/".into()));
        scan_event(&mut state, orbiters_n4n0::QrSeen::Camera(false));
        assert!(matches!(state, Qr::Found { .. }));
    }

    /// K-qr-detect: a code seen but not read is said while the scan goes on (cut by the picture's edge, or not clear), and
    /// unsaid when it goes; a found page is never undone by it.
    #[test]
    fn a_glimpsed_code_is_said_until_it_is_read_or_gone() {
        use orbiters_n4n0::{QrGlimpse, QrSeen};
        let mut state = Qr::Looking;
        scan_event(&mut state, QrSeen::Glimpse(Some(QrGlimpse::Cut(None))));
        assert_eq!(state, Qr::Seen(QrGlimpse::Cut(None)));
        scan_event(&mut state, QrSeen::Glimpse(Some(QrGlimpse::Unclear)));
        assert_eq!(state, Qr::Seen(QrGlimpse::Unclear));
        scan_event(&mut state, QrSeen::Glimpse(None));
        assert_eq!(state, Qr::Looking);
        scan_event(&mut state, QrSeen::Glimpse(Some(QrGlimpse::Cut(None))));
        scan_event(&mut state, QrSeen::Code("https://vrcidlinker.com/".into()));
        assert_eq!(state, Qr::Found { url: "https://vrcidlinker.com/".into() });
        scan_event(&mut state, QrSeen::Glimpse(Some(QrGlimpse::Unclear)));
        assert!(matches!(state, Qr::Found { .. }), "a late glimpse does not undo a found page");
    }
}
