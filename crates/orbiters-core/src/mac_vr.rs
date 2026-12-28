//! VRChat in a headset on a Mac: what obelisk-cli says and is asked there (`docs/CLI-VR.md` of the fork is the seam), and what Home knows of it. The program owns all of
//! VR: its downloads, the cable, the headset's app, the host. N4N0 runs it and shows what it says.

use serde::{Deserialize, Serialize};

/// The option of `steam play` for a start in the headset. A program whose `status` does not name it has no VR.
pub const VR: &str = "--vr";
/// Where Google says what its platform-tools may be used for: named before they are downloaded.
pub const TOOLS_TERMS: &str = "https://developer.android.com/studio/terms"; // i18n: not shown (an address)

/// What the cable leads to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Headset {
    /// Nothing that answers: no cable, asleep, or a headset without Developer Mode.
    #[default]
    None,
    /// It asks inside the headset whether this Mac may use USB debugging.
    Unauthorized,
    /// There, and not answering (yet).
    Offline,
    Several,
    Ready,
    /// A device that is no headset the program knows.
    Unsupported,
    /// Anything a later program says.
    #[serde(other)]
    Other,
}

/// `vr status`, whole.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VrStatus {
    pub pack: Pack,
    pub tools: Tools,
    pub headset: HeadsetSeen,
    /// Only of a headset that is ready.
    pub app: Option<App>,
    /// A start in the headset is under way or runs.
    pub running: bool,
}

/// The program's own VR parts, as one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pack {
    pub installed: bool,
    pub version: Option<String>,
    pub update: bool,
    /// Their size on this Mac or, before they are there, to download; 0: not said.
    pub bytes: u64,
}

/// Google's platform-tools (`adb`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tools {
    pub installed: bool,
    /// As [`Pack::bytes`].
    pub bytes: u64,
    /// Where Google's terms for them are, as the program says it: read through [`Tools::terms`].
    pub terms: Option<String>,
}

impl Tools {
    /// Google's terms: the program's address when it is one of Google's own, else [`TOOLS_TERMS`].
    pub fn terms(&self) -> &str {
        self.terms.as_deref().filter(|address| googles(address)).unwrap_or(TOOLS_TERMS)
    }
}

/// An https address on google.com or android.com, with no name, port or odd letter that could lead elsewhere.
fn googles(address: &str) -> bool {
    let Some(rest) = address.strip_prefix("https://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    address.chars().all(|c| c.is_ascii_graphic() && c != '\\')
        && ["google.com", "android.com"].iter().any(|own| host.strip_suffix(own).is_some_and(|sub| sub.is_empty() || sub.ends_with('.'))) // i18n: not shown (addresses)
        && host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HeadsetSeen {
    pub state: Headset,
    pub model: Option<String>,
    pub battery: Option<u8>,
    /// No headset is seen, and another program's `adb` runs: it may hold it.
    pub other_adb: bool,
}

/// The streaming app on the headset.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct App {
    pub installed: bool,
    pub version: Option<String>,
    /// `Some(false)`: another build than the program's own.
    pub known: Option<bool>,
}

/// What still lacks before a start in the headset, in the order the person does it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    Parts,
    Headset,
    Allow,
    App,
}

impl VrStatus {
    pub fn lacks(&self) -> Option<Need> {
        if !self.pack.installed || self.pack.update || !self.tools.installed {
            return Some(Need::Parts);
        }
        match self.headset.state {
            Headset::Ready if self.app.as_ref().is_some_and(|app| app.installed) => None,
            Headset::Ready => Some(Need::App),
            Headset::Unauthorized => Some(Need::Allow),
            _ => Some(Need::Headset),
        }
    }

    /// The parts are there, of an earlier release than the program: it plays once they are updated.
    pub fn outdated(&self) -> bool {
        self.pack.installed && self.pack.update
    }

    /// What is to download; 0: not said (an update's size is not: `bytes` is then what the old ones take).
    pub fn to_download(&self) -> u64 {
        let of = |there: bool, bytes: u64| if there { 0 } else { bytes };
        if self.outdated() { 0 } else { of(self.pack.installed, self.pack.bytes) + of(self.tools.installed, self.tools.bytes) }
    }

    /// What VR takes on this Mac.
    pub fn on_disk(&self) -> u64 {
        let of = |there: bool, bytes: u64| if there { bytes } else { 0 };
        of(self.pack.installed, self.pack.bytes) + of(self.tools.installed, self.tools.bytes)
    }
}

/// What the program is asked to put somewhere or take off.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum VrJob {
    Install,
    InstallApp,
    RemoveApp,
    Remove,
}

impl VrJob {
    pub fn command(self) -> &'static [&'static str] {
        // i18n: not shown (a program's commands)
        match self {
            VrJob::Install => &["vr", "install"],
            VrJob::InstallApp => &["vr", "headset", "install"],
            VrJob::RemoveApp => &["vr", "headset", "remove"],
            VrJob::Remove => &["vr", "remove"],
        }
    }
}

/// Where a start in the headset is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Starting,
    /// The headset did not open the streaming app by itself: the person does.
    OpenTheApp,
    Connected,
    /// The cable or the app went; the game goes on and waits.
    Lost,
    Back,
    Ended,
}

/// The last `vr` event of a start.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct VrRun {
    pub state: Stage,
    /// Frames VRChat draws a second.
    pub fps: Option<f32>,
    /// What the headset shows a second.
    pub rate: Option<f32>,
}

/// Why a start in the headset came to nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct VrStop {
    /// The program's code; empty when N4N0 itself said no before asking it.
    pub code: String,
    /// In the page's language.
    pub why: String,
    /// VRChat ended a moment ago: a start is taken again in this many seconds, and nothing else is in its way.
    pub wait: Option<u64>,
}

impl VrStop {
    /// Whether it is about the headset: the guide through what VR needs opens for it, wherever the start came from.
    pub fn of_vr(&self) -> bool {
        // i18n: not shown (a program's codes)
        self.code.starts_with("vr_") || matches!(self.code.as_str(), "no_headset" | "unauthorized" | "several_headsets" | "headset_app_missing" | "headset_offline" | "unsupported_headset")
    }
}

/// What Home knows of VR on this Mac ([`crate::launcher::LauncherState::vr`]).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MacVr {
    /// The program starts VRChat in a headset (or would, once repaired).
    pub offered: bool,
    pub status: Option<VrStatus>,
    /// How many looks (`vr status`) were answered: the page tells an answer to its own from an earlier one.
    pub looks: u64,
    /// The last look got no answer: why, in the page's language.
    pub look_failed: Option<String>,
    pub job: Option<VrJob>,
    pub percent: Option<u8>,
    /// How the last job failed, in the page's language, until the next one.
    pub failed: Option<(VrJob, String)>,
    /// Starts in the headset that came to nothing, unless the person gave them up.
    pub refused: u64,
    /// Why the last of them did.
    pub stopped: Option<VrStop>,
    pub run: Option<VrRun>,
    /// The start under way can still be given up: its game is not there yet.
    pub waits: bool,
}

impl MacVr {
    /// Whether VRChat can be played in VR here now: what every place that offers both ways to play asks. By the build, or on a Mac by its
    /// engine and the person's switch.
    pub fn plays(&self, launch: &crate::vrchat_launch::LaunchSettings) -> bool {
        crate::here::HERE.play_vr || (cfg!(target_os = "macos") && self.offered && launch.mac_vr)
    }
}

/// VRChat's arguments for a start in the headset, from those of one on a PC: the desktop window's size (tiny, unless Options say otherwise), the profile and the destination.
/// Neither the whole screen of a flat start nor `--no-vr`; the PC's performance options are left out as in [`crate::obelisk::game_arguments`].
pub fn game_arguments(vr: Vec<String>) -> Vec<String> {
    let mut out = vec!["-screen-fullscreen".to_string(), "0".to_string()]; // i18n: not shown (Unity's options)
    let mut args = vr.into_iter();
    while let Some(arg) = args.next() {
        if arg == "-screen-width" || arg == "-screen-height" {
            out.extend([Some(arg), args.next()].into_iter().flatten());
        } else if arg.starts_with("vrchat://") || crate::vrchat_launch::is_profile_arg(&arg) {
            out.push(arg);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::obelisk::{event, Event};
    use crate::vrchat_launch::{arguments_on, LaunchMode, LaunchSettings};

    #[test]
    fn a_start_in_the_headset_keeps_the_tiny_window_the_profile_and_the_place_alone() {
        let settings = LaunchSettings::default();
        let there = Some(("wrld_4432ea9b-729c-46e3-8eaf-846aa0a37fdd", "123"));
        let args = game_arguments(arguments_on(LaunchMode::Vr, &settings, Vec::new(), 2, there));
        assert_eq!(args[..6], ["-screen-fullscreen", "0", "-screen-width", "100", "-screen-height", "100"]);
        assert_eq!(args[6], "--profile=2");
        assert!(args[7].starts_with("vrchat://") && args.len() == 8, "{args:?}");
    }

    #[test]
    fn what_lacks_is_said_in_the_order_the_person_does_it() {
        let look = |line: &str| match event(line) {
            Some(Event::VrStatus(status)) => status,
            other => panic!("{other:?}"),
        };
        // (Said by obelisk-cli 0.1.17 of an empty library.)
        let none = look(r#"{"event":"vr_status","pack":{"installed":false,"version":null,"update":false,"bytes":3240408},"tools":{"installed":false,"bytes":16597626,"terms":"https://developer.android.com/studio/terms"},"headset":{"state":"none","model":null,"battery":null},"running":false}"#);
        assert_eq!((none.lacks(), none.to_download()), (Some(Need::Parts), 19_838_034));
        let with = |headset: &str| look(&format!(r#"{{"event":"vr_status","pack":{{"installed":true,"version":"1"}},"tools":{{"installed":true}},"headset":{headset}}}"#)).lacks();
        assert_eq!(with(r#"{"state":"none"}"#), Some(Need::Headset));
        assert_eq!(with(r#"{"state":"asleep"}"#), Some(Need::Headset), "a word of a later program is no headset that is ready");
        assert_eq!(with(r#"{"state":"unauthorized"}"#), Some(Need::Allow));
        assert_eq!(with(r#"{"state":"ready","model":"Quest Pro","battery":80}"#), Some(Need::App), "nothing said of the app");
        assert_eq!(with(r#"{"state":"ready"},"app":{"installed":true,"version":"1.3.0","known":true}"#), None);
        let old = look(r#"{"event":"vr_status","pack":{"installed":true,"update":true,"bytes":5},"tools":{"installed":true},"headset":{"state":"ready"},"app":{"installed":true}}"#);
        assert_eq!((old.lacks(), old.to_download()), (Some(Need::Parts), 0), "a start with old parts is refused");
        let half = look(r#"{"event":"vr_status","pack":{"installed":true,"bytes":5},"tools":{"installed":false,"bytes":7}}"#);
        assert_eq!((half.to_download(), half.on_disk()), (7, 5));
    }

    #[test]
    fn only_googles_own_address_is_opened_for_its_terms() {
        let opened = |address: &str| Tools { terms: Some(address.into()), ..Default::default() }.terms() == address;
        for own in ["https://developer.android.com/studio/terms.html", "https://google.com/a?b#c"] {
            assert!(opened(own), "{own}");
        }
        for other in ["http://developer.android.com/", "https://notgoogle.com/", "https://google.com.evil.io/", "https://google.com@evil.io/", "https://evil.io\\.google.com/", "https://evil.io/google.com", "https://evil.io:1#.google.com", "file:///google.com"] {
            assert!(!opened(other), "{other}");
        }
    }
}
