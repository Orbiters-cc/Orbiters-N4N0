//! VRChat in a headset on a Mac: what obelisk-cli says and is asked there (`docs/CLI-VR.md` of the fork is the seam), and what Home knows of it. The program owns all of
//! VR: its downloads, the cable, the headset's app, the host. N4N0 runs it and shows what it says.

use serde::{Deserialize, Serialize};

/// The option of `steam play` for a start in the headset. A program whose `status` does not name it has no VR.
pub const VR: &str = "--vr";
/// The option that says how the picture gets there ([`Link`]). A program whose `status` does not name it knows the cable alone.
pub const VR_LINK: &str = "--vr-link";
/// The option with the picture's [`Quality`], for a program that names it.
pub const VR_QUALITY: &str = "--vr-quality";
/// What `status` names in `vr_features` when a start takes [`VR_WORDS`].
pub const WORDS: &str = "words"; // i18n: not shown (a program's word)
/// What it names there when it shows a panel of ours in the headset without a game (`vr lobby --panel`).
pub const PANEL: &str = "panel"; // i18n: not shown (a program's word)
/// What it names there when it shows N4N0's whole overlay in the headset, with a game and without one (its `common/vr_overlay.h`): a start and the lobby both take [`VR_PANEL`].
pub const OVERLAY: &str = "overlay"; // i18n: not shown (a program's word)
/// The option with the memory shared with that overlay, or with the one panel's file.
pub const VR_PANEL: &str = "--panel";
/// The option with the file of what the headset says before the game's first picture, in the person's language (the fork's `docs/PANEL.md`).
pub const VR_WORDS: &str = "--vr-words";
/// Where the address of the headset app's invitation is kept, so that it can change without a new N4N0 or a new program: a small file on the page of the releases both
/// take their VR parts from. A `format` of 1 and an `address`; none, or an empty one, and Wi-Fi is not offered to who has not paired a headset yet.
pub const INVITATION: &str = "https://github.com/Orbiters-cc/Obelisk/releases/download/vr-app/invitation.json"; // i18n: not shown (an address)
/// The longest such file read.
pub const INVITATION_BYTES: u64 = 4096;
/// Where Google says what its platform-tools may be used for: named before they are downloaded.
pub const TOOLS_TERMS: &str = "https://developer.android.com/studio/terms"; // i18n: not shown (an address)

/// How VRChat's picture gets to the headset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Link {
    /// A USB cable, with OXRSys on a headset in Developer Mode.
    #[default]
    Cable,
    /// This network, with Orbiters VR from Meta's store on a headset paired with this Mac.
    Wifi,
}

impl Link {
    /// The options of `steam play` for a start this way. The cable's are those of a program that knows nothing else.
    pub fn options(self) -> &'static [&'static str] {
        match self {
            Link::Cable => &[VR],
            Link::Wifi => &[VR, VR_LINK, "wifi"], // i18n: not shown (a program's option)
        }
    }
}

/// How many pixels the headset's picture has. The program's own default is the middle one too, but it is always said.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Quality {
    Smooth,
    #[default]
    Balanced,
    Sharp,
}

impl Quality {
    /// The program's word for it.
    pub fn word(self) -> &'static str {
        match self {
            Quality::Smooth => "smooth", // i18n: not shown (a program's option)
            Quality::Balanced => "balanced", // i18n: not shown (a program's option)
            Quality::Sharp => "sharp", // i18n: not shown (a program's option)
        }
    }
}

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
    pub wifi: Wifi,
}

/// What it says of headsets on this network.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Wifi {
    /// Those paired with this Mac.
    pub paired: Vec<Paired>,
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Paired {
    pub id: String,
    pub name: String,
}

/// (A headset's id and name are the person's: no log says them.)
impl std::fmt::Debug for Paired {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Paired") // i18n: not shown (the log)
    }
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
        self.terms.as_deref().filter(|address| on(address, &["google.com", "android.com"])).unwrap_or(TOOLS_TERMS) // i18n: not shown (addresses)
    }
}

/// The invitation's address in what [`INVITATION`] holds: Meta's own, or none.
pub fn invitation(file: &str) -> Option<String> {
    #[derive(Deserialize)]
    struct File {
        format: u32,
        address: String,
    }
    let file: File = serde_json::from_str(file).ok()?;
    (file.format == 1 && metas(&file.address)).then_some(file.address)
}

/// Whether N4N0 opens `address` as Meta's.
pub fn metas(address: &str) -> bool {
    address.len() <= 500 && on(address, &["meta.com", "oculus.com"]) // i18n: not shown (addresses)
}

/// An https address on one of `owns`, with no name, port or odd letter that could lead elsewhere.
fn on(address: &str, owns: &[&str]) -> bool {
    let Some(rest) = address.strip_prefix("https://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    address.chars().all(|c| c.is_ascii_graphic() && c != '\\')
        && owns.iter().any(|own| host.strip_suffix(own).is_some_and(|sub| sub.is_empty() || sub.ends_with('.')))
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
    /// Over Wi-Fi: a headset paired with this Mac. Whether the app is on it is the person's to say.
    Pair,
}

impl VrStatus {
    pub fn lacks(&self, link: Link) -> Option<Need> {
        match link {
            Link::Cable => self.lacks_on_the_cable(),
            Link::Wifi if !self.pack.installed || self.pack.update => Some(Need::Parts),
            Link::Wifi => self.wifi.paired.is_empty().then_some(Need::Pair),
        }
    }

    fn lacks_on_the_cable(&self) -> Option<Need> {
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
    pub fn to_download(&self, link: Link) -> u64 {
        let of = |there: bool, bytes: u64| if there { 0 } else { bytes };
        // (Google's tools reach the headset over the cable: Wi-Fi has no use for them.)
        let tools = if link == Link::Wifi { 0 } else { of(self.tools.installed, self.tools.bytes) };
        if self.outdated() { 0 } else { of(self.pack.installed, self.pack.bytes) + tools }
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
    /// The same without Google's tools, and so without their terms.
    InstallForWifi,
    InstallApp,
    RemoveApp,
    Remove,
}

impl VrJob {
    /// What puts on this Mac what a start over `link` needs.
    pub fn install(link: Link) -> VrJob {
        if link == Link::Wifi { VrJob::InstallForWifi } else { VrJob::Install }
    }

    /// It downloads to this Mac.
    pub fn downloads(self) -> bool {
        matches!(self, VrJob::Install | VrJob::InstallForWifi)
    }

    pub fn command(self) -> &'static [&'static str] {
        // i18n: not shown (a program's commands)
        match self {
            VrJob::Install => &["vr", "install"],
            VrJob::InstallForWifi => &["vr", "install", "--link", "wifi"],
            VrJob::InstallApp => &["vr", "headset", "install"],
            VrJob::RemoveApp => &["vr", "headset", "remove"],
            VrJob::Remove => &["vr", "remove"],
        }
    }
}

/// Where a pairing over Wi-Fi is (`vr wifi pair`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PairState {
    /// The person opens the app in the headset.
    #[default]
    Waiting,
    /// macOS asks whether N4N0 may find devices on the network, or was told no.
    AllowNetwork,
    /// The headset shows six digits.
    EnterCode,
    WrongCode,
    Paired,
}

/// One event of it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pairing {
    pub state: PairState,
    /// The headset's name, once it answered.
    #[serde(default)]
    pub headset: Option<String>,
    /// Counted by N4N0: the page tells an answer to the digits it sent from the one before.
    #[serde(default)]
    pub answers: u32,
}

/// The digits the headset shows, as typed: no log says them.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairCode(pub String);

impl std::fmt::Debug for PairCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PairCode") // i18n: not shown (the log)
    }
}

/// Where a start in the headset is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Starting,
    /// As [`PairState::AllowNetwork`], of a start over Wi-Fi.
    AllowNetwork,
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
        self.code.starts_with("vr_") || matches!(self.code.as_str(), "no_headset" | "unauthorized" | "several_headsets" | "headset_app_missing" | "headset_offline" | "unsupported_headset" | "not_paired")
    }
}

/// The headset without a game, while the person has that switched on (`vr lobby`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lobby {
    /// A headset can connect.
    Waiting,
    Connected,
}

/// What Home knows of VR on this Mac ([`crate::launcher::LauncherState::vr`]).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MacVr {
    /// The program starts VRChat in a headset (or would, once repaired).
    pub offered: bool,
    /// It also does over Wi-Fi ([`VR_LINK`]).
    pub knows_wifi: bool,
    /// Its picture's quality can be chosen ([`VR_QUALITY`]).
    pub knows_quality: bool,
    /// It shows Home in the headset without a game ([`PANEL`]).
    pub knows_panel: bool,
    /// It shows N4N0's whole overlay there ([`OVERLAY`]).
    pub knows_overlay: bool,
    /// That runs now, and in the page's language why the last one ended by itself.
    pub lobby: Option<Lobby>,
    pub lobby_failed: Option<String>,
    /// Meta's page the headset's app is taken from ([`INVITATION`]), when there is one.
    pub invitation: Option<String>,
    /// That was looked up in this run, or is known from an earlier one: before that the page does not say there is none.
    pub invitation_known: bool,
    /// A newer release of the program is being got: how far.
    pub engine: Option<u8>,
    /// Whether there is one is being asked, for the first time in this run.
    pub engine_asked: bool,
    /// The release got in this run, until a start in the headset ran with it.
    pub engine_new: Option<String>,
    pub status: Option<VrStatus>,
    /// How many looks (`vr status`) were answered: the page tells an answer to its own from an earlier one.
    pub looks: u64,
    /// The last look got no answer: why, in the page's language.
    pub look_failed: Option<String>,
    pub job: Option<VrJob>,
    pub percent: Option<u8>,
    /// How the last job failed, in the page's language, until the next one.
    pub failed: Option<(VrJob, String)>,
    /// The pairing under way.
    pub pairing: Option<Pairing>,
    /// How the last one failed, in the page's language, until the next one.
    pub pair_failed: Option<String>,
    /// The headset being forgotten, by its id, and why the last was not.
    pub forgetting: Option<String>,
    pub forget_failed: Option<String>,
    /// Starts in the headset that came to nothing, unless the person gave them up.
    pub refused: u64,
    /// Why the last of them did.
    pub stopped: Option<VrStop>,
    pub run: Option<VrRun>,
    /// How that start's picture gets to the headset.
    pub run_link: Link,
    /// The start under way can still be given up: its game is not there yet.
    pub waits: bool,
}

impl MacVr {
    /// Whether VRChat can be played in VR here now: what every place that offers both ways to play asks. By the build, or on a Mac by its
    /// engine and the person's switch.
    pub fn plays(&self, launch: &crate::vrchat_launch::LaunchSettings) -> bool {
        crate::here::HERE.play_vr || (cfg!(target_os = "macos") && self.offered && launch.mac_vr)
    }

    /// What is being downloaded for VR now, and how far when that is known.
    pub fn downloading(&self) -> Option<Option<u8>> {
        self.engine.map(Some).or_else(|| self.job.filter(|job| job.downloads()).map(|_| self.percent))
    }

    /// The release that was just got and is whole, its parts for the headset too: a start runs it from now on.
    pub fn ready(&self) -> Option<&str> {
        let parts_wait = self.status.as_ref().is_some_and(|status| status.pack.installed && status.pack.update) || matches!(self.failed, Some((job, _)) if job.downloads());
        self.engine_new.as_deref().filter(|_| self.downloading().is_none() && !self.engine_asked && !parts_wait)
    }

    /// Whether Wi-Fi is a choice here: the program does it, and the headset's app can be got or is on a headset already.
    pub fn offers_wifi(&self) -> bool {
        self.offered && self.knows_wifi && (self.invitation.is_some() || self.status.as_ref().is_some_and(|status| !status.wifi.paired.is_empty()))
    }

    /// Whether the headset's picture is a choice here.
    pub fn offers_quality(&self, launch: &crate::vrchat_launch::LaunchSettings) -> bool {
        self.offered && self.knows_quality && launch.mac_vr
    }

    /// Whether a headset can reach this Mac without a game: only the person's own switch says yes, for a headset that is paired and reached over Wi-Fi, by a program that
    /// does it, and while nothing of VR is being changed.
    pub fn wants_lobby(&self, launch: &crate::vrchat_launch::LaunchSettings) -> bool {
        launch.mac_vr_lobby
            && launch.mac_vr
            && launch.mac_vr_link == Some(Link::Wifi)
            && self.offered
            && self.knows_wifi
            && self.knows_panel
            && self.status.as_ref().is_some_and(|status| status.lacks(Link::Wifi).is_none())
            && self.job.is_none()
            && self.pairing.is_none()
            && self.forgetting.is_none()
            && self.engine.is_none()
    }

    /// Whether N4N0's overlay belongs in the headset now, as SteamVR's does while SteamVR runs: from a start in the headset to the game's end, and while a headset is there
    /// without a game. (`game`: as Home has it; `overlay`: the person's switch, which the headset without a game has one of its own beside.)
    pub fn wants_overlay(&self, game: &crate::launcher::Game, overlay: bool) -> bool {
        use crate::launcher::{Game, LaunchMode};
        let plays = matches!(game, Game::Starting(LaunchMode::Vr) | Game::Running(LaunchMode::Vr));
        self.knows_overlay && ((plays && overlay) || (!plays && self.lobby == Some(Lobby::Connected)))
    }

    /// Whether the person is asked how to connect before anything else: never chosen where there is a choice, or Wi-Fi chosen where it is none (any more). A start never
    /// changes from the one to the other by itself.
    pub fn asks_link(&self, launch: &crate::vrchat_launch::LaunchSettings) -> bool {
        match launch.mac_vr_link {
            None => self.offers_wifi(),
            Some(link) => link == Link::Wifi && !self.offers_wifi(),
        }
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
        assert_eq!((none.lacks(Link::Cable), none.to_download(Link::Cable)), (Some(Need::Parts), 19_838_034));
        let with = |headset: &str| look(&format!(r#"{{"event":"vr_status","pack":{{"installed":true,"version":"1"}},"tools":{{"installed":true}},"headset":{headset}}}"#)).lacks(Link::Cable);
        assert_eq!(with(r#"{"state":"none"}"#), Some(Need::Headset));
        assert_eq!(with(r#"{"state":"asleep"}"#), Some(Need::Headset), "a word of a later program is no headset that is ready");
        assert_eq!(with(r#"{"state":"unauthorized"}"#), Some(Need::Allow));
        assert_eq!(with(r#"{"state":"ready","model":"Quest Pro","battery":80}"#), Some(Need::App), "nothing said of the app");
        assert_eq!(with(r#"{"state":"ready"},"app":{"installed":true,"version":"1.3.0","known":true}"#), None);
        let old = look(r#"{"event":"vr_status","pack":{"installed":true,"update":true,"bytes":5},"tools":{"installed":true},"headset":{"state":"ready"},"app":{"installed":true}}"#);
        assert_eq!((old.lacks(Link::Cable), old.to_download(Link::Cable)), (Some(Need::Parts), 0), "a start with old parts is refused");
        let half = look(r#"{"event":"vr_status","pack":{"installed":true,"bytes":5},"tools":{"installed":false,"bytes":7}}"#);
        assert_eq!((half.to_download(Link::Cable), half.on_disk()), (7, 5));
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

    /// The invitation's address comes from a file anyone who holds the releases can change: only Meta's own pages are opened.
    #[test]
    fn only_metas_own_address_is_an_invitation() {
        let read = |address: &str| invitation(&serde_json::json!({ "format": 1, "address": address }).to_string());
        for own in ["https://www.meta.com/s/abc123", "https://meta.com/experiences/1/?token=a%20b", "https://www.oculus.com/experiences/quest/1"] {
            assert_eq!(read(own).as_deref(), Some(own));
        }
        for other in ["", "http://www.meta.com/s/a", "https://notmeta.com/", "https://meta.com.evil.io/", "https://meta.com@evil.io/", "https://evil.io/meta.com", "https://evil.io\\.meta.com/", "https://www.meta.com:8443/", "https://www.meta.com/ a", "oculus://meta.com"] {
            assert_eq!(read(other), None, "{other}");
        }
        assert_eq!(invitation(r#"{"format":2,"address":"https://www.meta.com/s/abc123"}"#), None);
        assert_eq!(invitation("<html>"), None);
    }

    /// Over Wi-Fi neither Google's tools nor what is on the cable counts, and a program that knows only the cable offers nothing new.
    #[test]
    fn over_wifi_the_parts_and_a_paired_headset_are_all_it_takes() {
        let look = |line: &str| match event(line) {
            Some(Event::VrStatus(status)) => status,
            other => panic!("{other:?}"),
        };
        let none = look(r#"{"event":"vr_status","pack":{"installed":false,"bytes":5},"tools":{"installed":false,"bytes":7},"headset":{"state":"none"},"links":["cable","wifi"],"wifi":{"paired":[]}}"#);
        assert_eq!((none.lacks(Link::Wifi), none.to_download(Link::Wifi), none.to_download(Link::Cable)), (Some(Need::Parts), 5, 12));
        let with = |wifi: &str| look(&format!(r#"{{"event":"vr_status","pack":{{"installed":true}},"tools":{{"installed":false}},"headset":{{"state":"none"}}{wifi}}}"#));
        assert_eq!(with(r#","wifi":{"paired":[]}"#).lacks(Link::Wifi), Some(Need::Pair));
        let paired = with(r#","wifi":{"paired":[{"id":"a","name":"Quest Pro"}]}"#);
        assert_eq!((paired.lacks(Link::Wifi), paired.lacks(Link::Cable)), (None, Some(Need::Parts)));

        let mut launch = LaunchSettings::default();
        let old = MacVr { offered: true, invitation: Some("https://www.meta.com/s/a".into()), status: Some(with("")), ..Default::default() };
        assert!(!old.offers_wifi() && !old.asks_link(&launch), "as before");
        let new = MacVr { knows_wifi: true, ..old.clone() };
        assert!(new.offers_wifi() && new.asks_link(&launch));
        assert!(!MacVr { invitation: None, ..new.clone() }.offers_wifi(), "no page to get the app from");
        let has_one = MacVr { invitation: None, status: Some(paired), ..new.clone() };
        assert!(has_one.offers_wifi(), "the app is on it already");
        launch.mac_vr_link = Some(Link::Wifi);
        assert!(!new.asks_link(&launch) && old.asks_link(&launch), "Wi-Fi that is gone is asked about, never swapped for the cable");
    }
}
