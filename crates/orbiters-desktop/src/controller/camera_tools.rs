//! Camera-scoped consumers. No browser or shared QR page actions run here.
use orbiters_core::app_log::OrLog as _;
use orbiters_core::locks::*;
use super::{Controller, Shared};
use serde::{Deserialize, Serialize};
#[cfg(not(test))]
use std::sync::atomic::AtomicBool;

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
/// The camera's Links button (batch 1215): one read of what the camera sees, on a press; the links in it, for the person to pick
/// one. Nothing opens without that pick, and what opens goes the QR code's way ([`Controller::camera_link_open`]).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Links {
    #[default]
    Off,
    /// The text reader is being downloaded (the first time only): bytes done of all.
    Downloading { done: u64, total: u64 },
    /// A picture of the camera taken, its text being read.
    Reading,
    /// The links read, in reading order.
    Found(Vec<orbiters_n4n0_core::links::ReadLink>),
    /// Read, and no link in it: how many lines of text were (none: no text in view). Said for [`LINKS_SAID_FOR`].
    NoLink { lines: u32 },
    /// VRChat's camera sends no picture.
    NoStream,
    /// The read could not be made: why. Said for [`LINKS_SAID_FOR`].
    Error(String),
}

/// How long a read with no link (or one that failed) is said before the button is as it was.
pub const LINKS_SAID_FOR: std::time::Duration = std::time::Duration::from_secs(8);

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
    #[serde(default)]
    pub links: Links,
    #[serde(default)]
    pub links_generation: u64,
}
impl Default for Status {
    fn default() -> Self {
        Self { qr: Qr::Off, demo: Demo::Idle, demo_avatar: DEMO_AVATAR.map(str::to_owned), qr_generation: 0, links: Links::Off, links_generation: 0 }
    }
}

/// What a read of the camera's picture comes to: its links, or that it has none.
fn links_of(read: Result<crate::camera_links::Read, String>) -> Links {
    match read {
        Ok(read) => {
            let found = orbiters_n4n0_core::links::links_in(&read.lines);
            if found.is_empty() { Links::NoLink { lines: read.lines.len() as u32 } } else { Links::Found(found) }
        }
        Err(why) => Links::Error(why),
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

    /// The camera's Links button: `active`, one read of what VRChat's camera sees now (its stream switched on for it as the QR code's
    /// scan does, and put back after); not, the links shown go (and a read under way is forgotten).
    pub fn camera_links(self: &Shared, active: bool) {
        let mut generation = 0;
        self.update(|s| {
            s.camera_tools.links_generation += 1;
            generation = s.camera_tools.links_generation;
            s.camera_tools.links = if active { Links::Reading } else { Links::Off };
        });
        if !active {
            self.release_camera_stream(super::STREAM_OWNER_LINKS);
            return;
        }
        let no_stream = |ctl: &Shared| {
            ctl.release_camera_stream(super::STREAM_OWNER_LINKS);
            ctl.update(|s| if s.camera_tools.links_generation == generation { s.camera_tools.links = Links::NoStream });
        };
        if self.require_live_camera().is_err() {
            return no_stream(self);
        }
        let values = self.camera_values();
        if self.view().camera_open_said != Some(true) || !values.iter().any(|(p, v)| p == super::CAMERA_MODE && matches!(v, orbiters_core::osc::OscValue::Int(m) if *m != 0)) {
            return no_stream(self);
        }
        if !self.acquire_camera_stream(super::STREAM_OWNER_LINKS, &values) {
            return no_stream(self);
        }
        let ctl = self.clone();
        std::thread::Builder::new()
            .name("camera-links".into())
            .spawn(move || {
                let current = |ctl: &Shared| ctl.view().camera_tools.links_generation == generation;
                #[cfg(test)]
                let read = ctl.test_links_read.lock().unwrap().take().unwrap_or_else(|| Err("no read in this test".into())); // i18n: not shown (a test's)
                #[cfg(not(test))]
                let read = {
                    let stop = AtomicBool::new(false);
                    let mut progress = |done: u64, total: u64| {
                        if current(&ctl) {
                            ctl.update(|s| s.camera_tools.links = Links::Downloading { done, total });
                        }
                    };
                    crate::camera_links::read(&test_sender(), &stop, &mut progress)
                };
                let links = links_of(read);
                if let Links::Found(found) = &links {
                    orbiters_core::log_info!("camera links: {n} read ({hosts})", n = found.len(), hosts = found.iter().map(|l| l.host()).collect::<Vec<_>>().join(", ")); // i18n: not shown (a log's line; the service's log, below the overlay's vr-test.log: `layers`)
                }
                ctl.release_camera_stream(super::STREAM_OWNER_LINKS);
                let said = matches!(links, Links::NoLink { .. } | Links::Error(_));
                ctl.update(|s| if s.camera_tools.links_generation == generation { s.camera_tools.links = links });
                if said {
                    std::thread::sleep(LINKS_SAID_FOR);
                    ctl.update(|s| if s.camera_tools.links_generation == generation && matches!(s.camera_tools.links, Links::NoLink { .. } | Links::Error(_)) {
                        s.camera_tools.links = Links::Off;
                    });
                }
                let _ = current;
            })
            .or_log("a thread could not be started");
    }

    /// One of the links the camera read, picked by the person: opened as a QR code's link is (the same check, the same page over the
    /// camera in a headset or the browser on the desktop: `Qr::Found`, which the overlay opens). Only a link of the read shown opens.
    pub fn camera_link_open(self: &Shared, url: &str) -> bool {
        let mut opened = false;
        self.update(|s| {
            let Links::Found(found) = &s.camera_tools.links else { return };
            let Some(link) = found.iter().find(|l| l.url == url) else { return };
            let Ok(url) = orbiters_n4n0_core::qr::web_link(&link.url) else { return };
            s.camera_tools.links_generation += 1;
            s.camera_tools.links = Links::Off;
            s.camera_tools.qr_generation += 1;
            s.camera_tools.qr = Qr::Found { url };
            opened = true;
        });
        if opened {
            // A scan under way stops: the page it would open is open.
            self.camera_scan.locked().take();
            self.release_camera_stream(super::STREAM_OWNER_QR);
        }
        opened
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
