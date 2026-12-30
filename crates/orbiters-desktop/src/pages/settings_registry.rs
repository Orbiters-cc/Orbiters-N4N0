//! Every setting of the Settings page, once (REQUEST21 2): its sub-tab, the card that draws it, the rows it is, what it
//! does and the other words people look for it by. The sub-tabs, the search and every link into Settings read this list,
//! and the page's test fails on a row drawn without an entry here, so no setting can exist without being found.
//!
//! As the Orbiters website's admin page (`frontend/src/components/elements/adminSearch`): the words typed are folded
//! (case, accents, full-width letters, katakana as hiragana: [`orbiters_core::search::fold`]), every one of them must be
//! in the setting's title, its sub-tab, its card, its description or its keywords, and a title that starts with a word
//! comes first. Texts are in the language now; the English ones match too, with less weight, for who knows a setting by
//! its English name.

use super::consent;
use super::other_tools_card;
use orbiters_core::here::HERE;
use orbiters_i18n::{mark, tr, tr_ctx};
use orbiters_ui::icons;

pub(super) const CALLS_PRIVACY: &str = if cfg!(target_os = "macos") {
    mark("Orbiters receives your availability and hashed VRChat friend IDs from your sign-in to find friends you can call. Calls use a relay to hide your address from friends.")
} else {
    mark("Your presence and your VRChat friends (as hashes, from VRCX, VRCX-0 and VRCNext) go to Orbiters, to find friends you can call. Calls go through Orbiters' relay: a friend never sees this computer's address.")
};

/// A sub-tab of Settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Group {
    #[default]
    Account,
    N4n0,
    Voice,
    Vr,
    Capture,
    Vrchat,
    Language,
    Appearance,
    Privacy,
    App,
}

impl Group {
    pub const ALL: [Group; 10] =
        [Group::Account, Group::Appearance, Group::N4n0, Group::Voice, Group::Vr, Group::Capture, Group::Vrchat, Group::Language, Group::Privacy, Group::App];

    /// Its name in links (`settings:<id>`): never changes.
    pub fn id(self) -> &'static str {
        match self {
            Group::Account => "account",
            Group::N4n0 => "n4n0",
            Group::Voice => "voice",
            Group::Vr => "vr",
            Group::Capture => "capture",
            Group::Vrchat => "vrchat",
            Group::Language => "language",
            Group::Appearance => "appearance",
            Group::Privacy => "privacy",
            Group::App => "app",
        }
    }

    pub fn english(self) -> &'static str {
        match self {
            Group::Account => mark("Accounts"),
            Group::N4n0 => mark("N4N0 companion"),
            Group::Voice => mark("Voice & assistant"),
            Group::Vr => mark("Overlay & VR"),
            Group::Capture => mark("Capture & storage"),
            Group::Vrchat => mark("VRChat & performance"),
            Group::Language => mark("Language & translation"),
            Group::Appearance => mark("Appearance"),
            Group::Privacy => mark("Privacy & feedback"),
            Group::App => mark("App & updates"),
        }
    }

    pub fn title(self) -> &'static str {
        tr(self.english())
    }

    /// What is in it, under its name.
    pub fn about(self) -> &'static str {
        tr(match self {
            Group::Account => mark("Your Orbiters account, its explorer points, and your own VRChat account."),
            Group::N4n0 => mark("N4N0 on your avatar, its menu and its calls."),
            Group::Voice => mark("What N4N0 hears and how it answers: its AI, its ears, your microphones."),
            Group::Vr if !orbiters_core::here::vr_overlay() => mark("Orbiters around VRChat's menus."),
            Group::Vr => mark("Orbiters around VRChat's menus and in your headset."),
            Group::Capture => mark("How captures are recorded, what they keep, and where they are stored."),
            Group::Vrchat => mark("How VRChat starts and runs, and what helps its frame rate."),
            Group::Language => mark("The language of the app, and translation in VR."),
            Group::Appearance => mark("The theme, the colors, the font and the background of Orbiters - N4N0."),
            Group::Privacy => mark("What N4N0 shares, and the reports that help the beta."),
            Group::App => mark("The window, starting, updates, and every notice shown."),
        })
    }

    pub fn icon(self) -> &'static str {
        match self {
            Group::Account => icons::USER_CIRCLE,
            Group::N4n0 => icons::N4N0,
            Group::Voice => icons::MICROPHONE,
            Group::Vr => icons::VIRTUAL_REALITY,
            Group::Capture => icons::APERTURE,
            Group::Vrchat => icons::GAUGE,
            Group::Language => icons::GLOBE,
            Group::Appearance => icons::PALETTE,
            Group::Privacy => icons::SHIELD_CHECK,
            Group::App => icons::INFO,
        }
    }

    pub fn of_id(id: &str) -> Option<Group> {
        Group::ALL.into_iter().find(|g| g.id() == id)
    }
}

/// When an entry's card is drawn at all: what the page itself asks before drawing it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gate {
    Always,
    /// VRChat runs on this computer (its log, its process).
    VrchatHere,
    /// Panels around VRChat's menus, in the headset or over its window.
    Around,
    /// The same on a Mac, whose looks for them may leave their picture.
    MacLooks,
    /// The same in the headset alone.
    Headset,
    /// Of those, what a Mac's engine shows in its headset too, from a release of it on.
    InHeadset,
    /// That on a Mac, which has no SteamVR to turn it off with.
    MacInHeadset,
    /// The watch: in SteamVR, or in a Mac's headset.
    Watch,
    /// How menus close in the headset, where this system draws it (Windows).
    ClosingEffects,
    /// This computer's screen in the headset, where this system captures it (Windows).
    ComputerScreen,
    /// The tiles around VRChat's camera, which need its stream.
    CameraTiles,
    /// The camera's tiles as a headset has them (lining them up, finding the panel in what the eye sees): not on a Mac, which has no headset overlay.
    CameraTilesInVr,
    /// The beta's menu mismatch buttons.
    Mismatch,
    /// N4N0 in the headset, and what SteamVR gives.
    SteamVr,
    /// The programs that start with VRChat.
    Tools,
    /// What the headset or VRChat's window shows can be read: translation.
    Reading,
    /// VRChat's stream camera can be recorded.
    Camera,
    /// The Performance card requires native capture even when an engine supplies camera frames.
    CapturePerformance,
    /// Quick MP4 video recording is supported on this computer (Windows).
    VideoRecording,
    /// The app plays sounds.
    Sound,
    /// The sound devices SteamVR's start sets.
    VrSound,
    /// Home starts the VRChat that runs on this computer.
    Play,
    /// What the performance report measures.
    Performance,
    /// Whether this computer is left alone can be told (crate::away).
    Away,
    /// The app starts by itself.
    Autostart,
    /// The app has an icon in the tray, and VRChat runs on this computer.
    Tray,
    /// VRChat is on the network (a Mac).
    NotVrchatHere,
    /// A Mac whose engine plays VRChat in a headset.
    MacVr,
    /// The same with something of it installed to take off.
    MacVrRemove,
    MacVrRemoveApp,
    /// The same whose headset can also be reached over Wi-Fi, and with one paired.
    MacVrLink,
    MacVrPaired,
    /// The same, whose picture is a choice.
    MacVrQuality,
    /// The same, whose engine shows Home there without a game.
    MacVrLobby,
    Windows,
    /// The add-on, for an account the server offers it to (on a Mac too).
    Bridge,
    /// The same in a build without it: that it is not included.
    BridgeAbsent,
    /// A VRChat account can be connected (the server allows it).
    VrchatLogin,
    /// The window can choose its GPU.
    GpuChoice,
    /// The window can choose its GPU and is on the graphics card.
    GpuSplit,
    /// New Year's Day is here, or this member may have it before (`orbiters_core::new_year`); and only the second.
    NewYear,
    NewYearTrial,
    /// VRChat runs here and a gun changed this player's avatar once (`avatar_gun.changed_once`): who may do it shows from
    /// then on (Enzo, 2026-11-24).
    AvatarGunChanged,
    /// My devices: this computer can keep its keys safely, and Orbiters offers it to the member (stream F of 2026-11-30).
    Devices,
    /// VRCX, VRCX-0, VRCX-0-Nanashi or VRCNext (its place in `other_tools::TOOLS`) is on this computer.
    OtherTool(usize),
    /// A copy of one of their databases was made.
    ToolBackup,
}

/// Only room lighting can follow a desktop movie. Watching others and
/// tinting the picture use the headset compositor.
pub const PLAYER_LIGHT_GATE: Gate = if cfg!(target_os = "macos") && crate::hand_player::MAC_TRACKED_PICTURE { Gate::Around } else { Gate::Headset };

const OTHER_TOOL_ABOUT: &str = mark("From the moment it is on, N4N0 writes what this tool misses while closed into its database.");
const OTHER_TOOL_WORDS: &str = mark("vrcx vrcxf jirai bettervrcx nanashi vrcnext other tools database sync up to date closed feed history write backup restore");

/// What the page knows when it searches: which gates are open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Open {
    pub video_recording: bool,
    pub bridge: bool,
    pub bridge_absent: bool,
    pub vrchat_login: bool,
    pub gpu_choice: bool,
    pub gpu_split: bool,
    /// A gun changed this player's avatar once.
    pub avatar_gun: bool,
    /// My devices is offered here (this computer and Orbiters).
    pub devices: bool,
    /// The other VRChat tools on this computer, and whether a copy of a database of theirs is here.
    pub other_tools: [bool; 4],
    pub tool_backup: bool,
    /// New Year's Day: it is here, or this member may have it before; and that second one alone.
    pub new_year: [bool; 2],
    /// VR on a Mac: offered, its parts are there, its app is on the headset plugged in, Wi-Fi is a choice, a headset is paired.
    pub mac_vr: [bool; 7],
}

impl Open {
    pub fn lets(&self, gate: Gate) -> bool {
        match gate {
            Gate::Always => true,
            Gate::VrchatHere => HERE.vrchat_runs,
            Gate::Around => HERE.around(),
            Gate::MacLooks => cfg!(target_os = "macos"),
            Gate::Headset => HERE.vr_overlay,
            Gate::InHeadset => orbiters_core::here::vr_overlay(),
            Gate::MacInHeadset => cfg!(target_os = "macos") && orbiters_core::here::vr_overlay(),
            Gate::Watch => HERE.steam_vr || orbiters_core::here::vr_overlay(),
            Gate::ComputerScreen => HERE.steam_vr && crate::computer_screen::OFFERED,
            Gate::ClosingEffects => HERE.vr_overlay && crate::closing_look::DRAWN_HERE,
            Gate::CameraTiles => HERE.around() && orbiters_core::here::camera_frames(),
            Gate::CameraTilesInVr => HERE.vr_overlay && HERE.around() && orbiters_core::here::camera_frames(),
            Gate::Mismatch => HERE.mismatch_buttons,
            Gate::SteamVr => HERE.steam_vr,
            Gate::Tools => crate::vr_start::HERE,
            Gate::Reading => HERE.reads(),
            Gate::Camera => orbiters_core::here::camera_frames(),
            Gate::CapturePerformance => HERE.camera_frames,
            Gate::VideoRecording => self.video_recording,
            Gate::Sound => HERE.sound,
            Gate::VrSound => HERE.steam_vr && HERE.sound,
            Gate::Play => HERE.vrchat_runs && HERE.starts_vrchat,
            Gate::Performance => HERE.performance,
            Gate::Away => crate::away::HERE,
            Gate::Autostart => HERE.autostart,
            Gate::Tray => HERE.vrchat_runs && HERE.tray,
            Gate::NotVrchatHere => !HERE.vrchat_runs,
            Gate::MacVr => self.mac_vr[0],
            Gate::MacVrRemove => self.mac_vr[1],
            Gate::MacVrRemoveApp => self.mac_vr[2],
            Gate::MacVrLink => self.mac_vr[3],
            Gate::MacVrPaired => self.mac_vr[4],
            Gate::MacVrQuality => self.mac_vr[5],
            Gate::MacVrLobby => self.mac_vr[6],
            Gate::Windows => cfg!(windows),
            Gate::Bridge => self.bridge,
            Gate::BridgeAbsent => self.bridge_absent,
            Gate::VrchatLogin => self.vrchat_login,
            Gate::GpuChoice => self.gpu_choice,
            Gate::GpuSplit => self.gpu_split,
            Gate::AvatarGunChanged => HERE.vrchat_runs && self.avatar_gun,
            Gate::Devices => HERE.devices && self.devices,
            Gate::OtherTool(i) => self.other_tools.get(i).copied().unwrap_or(false),
            Gate::ToolBackup => self.tool_backup,
            Gate::NewYear => self.new_year[0],
            Gate::NewYearTrial => self.new_year[1],
        }
    }

    /// Everything open (the tests, which draw every card).
    pub const ALL: Open = Open { mac_vr: [cfg!(target_os = "macos"); 7], video_recording: HERE.video_recording, bridge: true, bridge_absent: false, vrchat_login: true, gpu_choice: true, gpu_split: true, avatar_gun: true, devices: true, other_tools: [true; 4], tool_backup: true, new_year: [true; 2] };
}

/// One setting.
#[derive(Clone, Copy, Debug)]
pub struct Entry {
    /// Its name in links (`settings:<id>`): never changes.
    pub id: &'static str,
    pub group: Group,
    /// The English title of the card that draws it.
    pub card: &'static str,
    /// The English title the search shows.
    pub title: &'static str,
    /// The English labels of the rows it is (none: its title is its one row).
    pub rows: &'static [&'static str],
    /// What it does, in English.
    pub about: &'static str,
    /// Other words for it, in English; each language has its own synonyms.
    pub keywords: &'static str,
    /// The context its title and rows are translated in (`tr_ctx`), when they have one.
    pub context: &'static str,
    pub gate: Gate,
    /// It is the whole card: a link to it lights the card.
    pub whole: bool,
    /// The keys of its controls, every one of them (`widgets::ControlMark::key`: an id salt, a button's English label),
    /// in its rows or beside them. A control is a setting's by its key alone, never by where it is drawn.
    pub controls: &'static [&'static str],
    /// What must be so for it to show (a switch on, a choice made): until then the search says so and leads to the
    /// setting that shows it.
    pub needs: Option<Needs>,
}

/// What a setting needs to show: another setting (`parent`, whose control enables it or says why it cannot), and what is
/// not so while it does not show.
#[derive(Clone, Copy, Debug)]
pub struct Needs {
    pub parent: &'static str,
    /// The condition that is actually unmet now, in English ("Shown when Calls is on", "Coming soon: calls aren't open
    /// for your account yet"); `None` while the setting shows. One per cause, so the search never asks for what is so.
    pub unmet: fn(&crate::state::Snapshot) -> Option<&'static str>,
}

/// Settings › Voice & assistant › Sounds (batch 1201 C round 8): its card's name, and the words its rows are found by.
const SOUNDS: &str = mark("Sounds");
const SOUND_WORDS: &str = mark("sound audio notification volume boop invite chime mute");

/// Settings › About › Get every nightly shows in builds that update themselves, on the Nightly channel (or while it is
/// on, so it can be turned off after a move to Stable), as the page draws it.
fn every_nightly_unmet(s: &crate::state::Snapshot) -> Option<&'static str> {
    let nightly = s.settings.update_channel.as_deref().unwrap_or(&s.update.channel) != orbiters_update::STABLE;
    if !s.update.enabled {
        Some(mark("Shown in installed builds that update themselves"))
    } else if !(nightly || s.settings.every_nightly) {
        Some(mark("Shown on the Nightly update channel"))
    } else {
        None
    }
}

/// The avatar worn before VRChat runs (overlay/worn), on by default (batch 1311).
pub const AVATAR_IN_VR: &str = mark("Your avatar in SteamVR");
pub const AVATAR_IN_VR_ABOUT: &str = mark("Wear the avatar you have selected as soon as you put the headset on, until VRChat takes over. It leaves the desktop window meanwhile. If its Unity project is on none of your computers, a plain figure stands in for it.");
/// Its mouth and its face, shown with that one on (batch 1291).
pub const AVATAR_SPEAKS: &str = mark("Mouth moves as you speak");
pub const AVATAR_SPEAKS_ABOUT: &str = mark("Your avatar's mouth follows your voice in the mirror. Your microphone is open only while the mirror is. Nothing is recorded or sent.");
/// The same switch in Privacy, with all that the avatar in SteamVR listens to and looks at.
pub const MICROPHONE: &str = mark("Your microphone moves your avatar's mouth");
pub const MICROPHONE_ABOUT: &str = mark("In SteamVR, until VRChat takes over, and only while a mirror shows your avatar. If your microphone stays silent, N4N0 tries your others. The avatar also takes the colour of its light from a few rows of SteamVR's picture. All of it stays in memory: nothing is recorded or sent.");
pub const AVATAR_FACE: &str = mark("Your face on your avatar");
pub const AVATAR_FACE_ABOUT: &str = mark("With a headset that sees your eyes and face, your avatar shows them in the mirror. Face tracking in VRChat stays as it is.");
fn needs_avatar_in_vr(s: &crate::state::Snapshot) -> Option<&'static str> {
    (!s.settings.avatar_in_vr).then_some(mark("Shown when Your avatar in SteamVR is on"))
}
/// The VR motion recorder's switch (flight.rs), off by default (owner's decision 2026-12-14): what it keeps, where, and how much.
pub const FLIGHT_RECORDER: &str = mark("Record VR motion");
pub const FLIGHT_RECORDER_ABOUT: &str = mark("To look into a problem in VR: the movements of your headset, controllers and VRChat's camera, the buttons you press and the movement messages VRChat sends. Motion only: no pictures, sound or text, and nothing leaves this computer. Kept in the flight folder of Orbiters' logs, at most 96 MB (about 1 MB a minute in VR), the oldest removed first. Turned off, recording stops at once.");
pub const CALIBRATION_CHECK: &str = mark("Calibration check");
/// Frame clock 2's switch (batch 1227), off by default, beside the calibration check: the held camera's tools drawn with the hand pose
/// VRChat used for the frame on screen.
pub const FRAME_CLOCK: &str = mark("Follow VRChat's frame timing");
pub const FRAME_CLOCK_ABOUT: &str = mark("Camera tools follow VRChat's own frame timing: while you hold VRChat's camera, they are drawn where your hand was in the frame VRChat shows. This can help when VRChat runs at a lower frame rate than your headset. Off by default.");
pub const CALIBRATION_CHECK_ABOUT: &str = mark("Two minutes of numbers that show how well Orbiters' tools stay on VRChat's camera, the hand player and translations while you move: frame times, the movements of your headset and controllers, and where each tool was placed. A card in the headset says which movement to make. Numbers only: no pictures, names or text, and nothing leaves this computer. Saved in the calibration folder of Orbiters' logs (about 15 MB). It turns itself off after two minutes.");
/// The programs that start with VRChat: a Mac has apps and one Play.
const TOOLS_ABOUT: &str = if cfg!(target_os = "macos") { mark("Apps you add start with VRChat, and can close with it.") } else { mark("VRCFaceTracking, SteamVR's startup apps and programs you add start with VRChat: in VR, on the desktop, or both.") };
/// 3D picture timings (batch 1229 M), off by default, beside the calibration check: power users only (owner, 2026-12-19).
pub const SPLAT_TIMINGS: &str = mark("3D picture timings");
pub const SPLAT_TIMINGS_ABOUT: &str = mark("To look into how smoothly 3D pictures show in VR: every ten seconds, what each frame of a 3D picture cost the graphics card, step by step, and VRChat's frame times with a picture hidden, shown still and shown while you move. Numbers only: no pictures, names or places, and nothing leaves this computer. Saved in Orbiters' logs (at most 8 MB). The graphics card's part starts with the next 3D picture you open.");

const fn e(id: &'static str, group: Group, card: &'static str, title: &'static str, about: &'static str, keywords: &'static str) -> Entry {
    Entry { id, group, card, title, rows: &[], about, keywords, context: "", gate: Gate::Always, whole: false, controls: &[], needs: None }
}

impl Entry {
    const fn rows(self, rows: &'static [&'static str]) -> Self {
        Entry { rows, ..self }
    }
    const fn gate(self, gate: Gate) -> Self {
        Entry { gate, ..self }
    }
    const fn whole(self) -> Self {
        Entry { whole: true, ..self }
    }
    const fn controls(self, controls: &'static [&'static str]) -> Self {
        Entry { controls, ..self }
    }
    const fn needs(self, parent: &'static str, unmet: fn(&crate::state::Snapshot) -> Option<&'static str>) -> Self {
        Entry { needs: Some(Needs { parent, unmet }), ..self }
    }
    const fn context(self, context: &'static str) -> Self {
        Entry { context, ..self }
    }

    /// A text of it in the language now.
    pub fn shown(&self, english: &'static str) -> &'static str {
        if self.context.is_empty() {
            tr(english)
        } else {
            tr_ctx(self.context, english)
        }
    }

    /// The English labels of its rows.
    pub fn row_keys(&self) -> &[&'static str] {
        if self.rows.is_empty() && !self.whole {
            std::slice::from_ref(&self.title)
        } else {
            self.rows
        }
    }

    /// Whether `label` (as drawn, in the language now) is one of its rows.
    pub fn has_row(&self, label: &str) -> bool {
        self.row_keys().iter().any(|k| self.shown(k) == label)
    }
}

use super::appearance;
use super::appearance_looks as looks;
use crate::controller::explorer::{EXPLORER_POINTS, NOTICES_SWITCH, NOTICES_SWITCH_WHY, OFFERS_SWITCH, OFFERS_SWITCH_WHY};
use orbiters_n4n0_core::menu::CALLS_SOON;
use Group::*;

// Cards whose titles are new here (the others keep their own).
pub const CARD_AROUND: &str = mark("Around VRChat's menus");
pub const CARD_WHERE: &str = crate::where_shown::TITLE;
pub const CARD_HEADSET: &str = mark("In the headset");
/// Every way to check or adjust how Orbiters' tools sit on VRChat's, for power users (batch 1227 D round 3; owner, 2026-12-19).
pub const CARD_CALIBRATION: &str = mark("Advanced calibration");
pub const CARD_CALIBRATION_ABOUT: &str = mark("Not needed: Orbiters places its tools by itself. For power users who want to check or adjust that.");
pub const CAMERA_LINE_UP: &str = mark("Line up the camera tools");
pub const CARD_PRIVACY: &str = mark("Privacy");
/// The door to Home's page that tells the Orbiters team.
pub const CARD_FEEDBACK: &str = mark("Feedback");
/// The same switch as "SteamVR dashboard tab", which a Mac has no dashboard for.
pub const IN_HEADSET: &str = mark("Orbiters in your headset");
pub const IN_HEADSET_WHY: &str = mark("While you play in VR: the tiles around VRChat's menus, the watch on your wrist, notices, and Home on the left controller's menu button.");
/// (With no headset here, a Mac's: VRChat's window is what is read.)
pub const CARD_TRANSLATION: &str = if HERE.eye_picture { mark("Translation in VR") } else { mark("Translation") };
pub const TRANSLATION_READS: &str = if HERE.eye_picture {
    mark("Reads the text your headset shows, a few times a second. Off, nothing of it runs.")
} else {
    mark("Reads the text VRChat's window shows, a few times a second. Off, nothing of it runs.")
};
pub const ROW_WHERE: &str = mark("Where it shows");
pub const ROW_HELD: &str = mark("Held parameters");

/// Why a row under Calls is not there: Calls off, or not open to this account (greyed then, whatever it is set to: turning it
/// on is no way to the row).
fn calls_off(s: &crate::state::Snapshot) -> Option<&'static str> {
    if s.n4n0.calls.coming_soon() {
        Some(super::n4n0::CALLS_SOON_SUB)
    } else {
        (!s.settings.n4n0.calls).then_some(mark("Shown when Calls is on"))
    }
}

/// Every setting, in the order of the page.
pub static ENTRIES: &[Entry] = &[
    // Accounts.
    e("account.orbiters", Account, mark("Orbiters account"), mark("Orbiters account"), mark("One sign-in for Orbiters - N4N0 and your Unity tools: MCB, My Avatar, ReFit and the Logger. Uploads to the Map explorer use it."), mark("sign in log in login sign out website MCB My Avatar"))
        .rows(&[mark("Sign in"), mark("Connect in your browser"), mark("Shared with your Unity tools")]).controls(&[super::sign_in_words::SIGN_IN_ORBITERS, mark("Cancel"), mark("Open again"), mark("Sign out"), mark("Sign out of every tool")]),
    e("account.explorer-points", Account, mark("Orbiters account"), EXPLORER_POINTS, mark("Your points and title for sharing the first public 3D pictures of worlds."), mark("points title rank score explorer"))
        .needs("account.orbiters", |s| {
            (!matches!(s.account.state, crate::state::AccountState::SignedIn { .. } | crate::state::AccountState::Offline { username: Some(_) })).then_some(mark("Shown once you are signed in to Orbiters"))
        }),
    e("account.world-notices", Account, mark("Orbiters account"), NOTICES_SWITCH, NOTICES_SWITCH_WHY, mark("notice prompt reminder world 3D picture")).controls(&["explorer-world-notices"]),
    e("account.capture-offers", Account, mark("Orbiters account"), OFFERS_SWITCH, OFFERS_SWITCH_WHY, mark("share card popup 3D picture ask again")).controls(&["explorer-capture-offers"]),
    e("account.vrchat", Account, mark("VRChat account"), mark("VRChat account"), mark("Instead of Orbiters' shared account: friends, instances and pictures come from yours."), mark("login password qr code two-factor 2FA code connect friends instances"))
        .rows(&[mark("QR code"), mark("Username"), mark("Password"), mark("Authenticator code"), mark("Email code"), mark("Recovery code"), super::sign_in_words::ORBITERS_FIRST, super::sign_in_words::NOT_OPEN])
        .gate(Gate::VrchatLogin)
        .whole().controls(&["vrchat-username", "vrchat-factor-code", mark("Show the password"), mark("Hide the password"), super::sign_in_words::SIGN_IN_ORBITERS]),
    e("account.vrchat-links", Account, super::vrchat_link_card::CARD, super::vrchat_link_card::CARD, mark("The VRChat accounts linked to your Orbiters account: link the one you play, choose the primary one, Unlink."), mark("link linked accounts alt alternate several primary unlink associate"))
        .whole()
        .controls(&[super::vrchat_link_card::YES, super::vrchat_link_card::MAKE_PRIMARY, super::vrchat_link_card::UNLINK, super::vrchat_link_card::UNLINK_SURE, super::vrchat_link_card::REPORT, super::vrchat_link_card::REPORT_SURE, super::vrchat_link_card::TRY_AGAIN]),
    e("account.devices", Account, mark("My devices"), mark("Use my devices together"), super::settings_devices::WHAT_SERVER_READS, mark("devices computers laptop sync history photos videos remove"))
        .rows(&[mark("Use my devices together"), mark("Someone asked to reset your devices"), mark("This device's name"), super::settings_device_projects::SWITCH, super::settings_device_captures::SWITCH, super::settings_device_captures::PLAYING, mark("Leave"), mark("Try again")])
        .gate(Gate::Devices)
        .controls(&["devices-sync", "devices-name", "devices-share-projects"]),
    // Appearance.
    e("appearance.reset", Appearance, appearance::RESET, appearance::RESET, mark("The theme, the colors, the font, the size and the background, as they were."), mark("default theme restore original undo")).controls(&[mark("Reset")]).whole(),
    e("appearance.theme", Appearance, looks::THEME, looks::THEME, looks::THEME_ABOUT, mark("normal retro tech terminal style skin monochrome pixel art ASCII dither characters 8-bit")).controls(&["appearance-theme"]),
    e("appearance.corners", Appearance, looks::THEME, looks::CORNERS, looks::CORNERS_ABOUT, mark("rounded squircle bevel rabbet sharp square shape round edges")).needs("appearance.theme", looks::needs_normal).controls(&["appearance-corners"]),
    e("appearance.frames", Appearance, looks::THEME, looks::FRAMES, looks::FRAMES_ABOUT, mark("glass translucent plain transparent blur frame modal dialog friends list panel background")).needs("appearance.theme", looks::needs_normal).controls(&["appearance-frames"]),
    e("appearance.elements", Appearance, looks::THEME, looks::ELEMENTS, looks::ELEMENTS_ABOUT, mark("glass translucent plain transparent blur cards buttons rows background")).needs("appearance.theme", looks::needs_normal).controls(&["appearance-elements"]),
    e("appearance.glass", Appearance, looks::THEME, looks::GLASS, looks::GLASS_ABOUT, mark("glass blur refraction edge light border tint saturation transparent strength")).needs("appearance.frames", looks::needs_glass).rows(looks::GLASS_ROWS).controls(&["appearance-glass-blur", "appearance-glass-refraction", "appearance-glass-light", "appearance-glass-tint", "appearance-glass-saturation", looks::GLASS_RESET]),
    e("appearance.retro-color", Appearance, looks::THEME, looks::RETRO, looks::RETRO_ABOUT, mark("retro terminal green amber hue")).needs("appearance.theme", looks::needs_retro).rows(&[looks::ANY_COLOR]).controls(&["appearance-retro", "appearance-retro-code", "appearance-retro-hue"]),
    e("appearance.retro-pictures", Appearance, looks::THEME, looks::PICTURES, looks::PICTURES_ABOUT, mark("retro monochrome images photos colors")).needs("appearance.theme", looks::needs_retro).controls(&["appearance-retro-pictures"]),
    e("appearance.logo", Appearance, looks::THEME, super::logo_menu::TITLE, super::logo_menu::ABOUT, mark("N4N0 mark opening intro hover animated Typed Departures City block In one go")).controls(&["appearance-logo", mark("Typed"), mark("Departures"), mark("City block"), mark("In one go")]),
    e("appearance.palette", Appearance, appearance::COLOURS, mark("Palette"), mark("The surfaces, the accent and the background's colors together."), mark("theme color scheme dark Aurora Ember Lagoon Daydream")).needs("appearance.theme", looks::needs_look).controls(&["appearance-palette"]),
    e("appearance.accent", Appearance, appearance::COLOURS, mark("Accent"), mark("The main action, what is selected, and switches that are on."), mark("green highlight color button theme")).needs("appearance.theme", looks::needs_look).controls(&["appearance-accent"]),
    e("appearance.own-accent", Appearance, appearance::COLOURS, mark("Your own accent"), mark("Any color, kept readable on every surface."), mark("hue hex code picker custom color contrast")).needs("appearance.theme", looks::needs_look).controls(&["appearance-accent-code", "appearance-hue"]),
    e("appearance.surfaces", Appearance, appearance::COLOURS, mark("Surfaces"), mark("What the greys of pages and cards lean to."), mark("tint grey black OLED neutral dark")).needs("appearance.theme", looks::needs_look).controls(&["appearance-tint"]),
    e("appearance.menus", Appearance, appearance::COLOURS, mark("Menus in VRChat"), mark("Whether Orbiters' panels beside VRChat's menus have the app's accent or their own."), mark("overlay quick menu panels color accent VR")).needs("appearance.theme", looks::needs_look).gate(Gate::Around).controls(&["appearance-menus"]),
    e("appearance.font", Appearance, appearance::FONT, appearance::FONT, mark("The letters of the whole app: Orbiters' own, or one of those it brings."), mark("typeface text letters Inter Nunito Montserrat readable dyslexia")).needs("appearance.theme", looks::needs_font).controls(&["appearance-font"]).whole(),
    e("appearance.own-font", Appearance, appearance::FONT, appearance::OWN_FONT, mark("Any font installed here, drawn at Orbiters' size so pages keep their layout."), mark("system font installed Windows typeface")).needs("appearance.theme", looks::needs_font).controls(&[mark("Choose a font"), mark("Hide"), "appearance-font-search", "appearance-installed"]),
    e("appearance.size", Appearance, appearance::FONT, mark("Size"), mark("Of the text and everything in the window."), mark("zoom scale bigger smaller large text")).controls(&["appearance-size"]),
    e("appearance.background", Appearance, appearance::BACKGROUND, appearance::BACKGROUND, mark("Behind the window's pages: the backgrounds of profiles on orbiters.cc, or a picture of your own"), mark("wallpaper animated shards waves ASCII window light profile neon glyphs picture photo")).needs("appearance.theme", looks::needs_look).controls(&["appearance-background"]).whole(),
    e("appearance.new-year", Appearance, appearance::NEW_YEAR, appearance::NEW_YEAR_SHOWN, appearance::NEW_YEAR_SHOWN_ABOUT, mark("new year fireworks January holiday party celebration background closing effect off"))
        .gate(Gate::NewYear)
        .controls(&["new-year"]),
    e("appearance.new-year-trial", Appearance, appearance::NEW_YEAR, appearance::NEW_YEAR_TRIAL, appearance::NEW_YEAR_TRIAL_ABOUT, mark("new year fireworks preview try early owner"))
        .gate(Gate::NewYearTrial)
        .controls(&["new-year-trial"]),
    e("appearance.new-year-thanks", Appearance, appearance::NEW_YEAR, appearance::NEW_YEAR_THANKS, appearance::NEW_YEAR_THANKS_ABOUT, mark("new year thanks thank you message card headset fireworks preview test try owner"))
        .gate(Gate::NewYearTrial)
        .controls(&[appearance::NEW_YEAR_THANKS_SHOW]),
    e("appearance.background-colors", Appearance, appearance::BACKGROUND, mark("Background's colors"), mark("The colors the background is drawn in."), mark("wallpaper palette color"))
        .needs("appearance.background", appearance::needs_background)
        .controls(&["appearance-background-colors"]),
    e("appearance.background-style", Appearance, appearance::BACKGROUND, appearance::STYLE, appearance::STYLE_ABOUT, mark("pixel art ascii retro dither characters text mode 8-bit wallpaper picture video"))
        .needs("appearance.background", appearance::needs_any)
        .controls(&["appearance-background-style"]),
    e("appearance.background-grain", Appearance, appearance::BACKGROUND, appearance::GRAIN, mark("How big the style's pixels or characters are."), mark("pixel art ascii small medium large resolution grid"))
        .needs("appearance.background-style", appearance::needs_style)
        .controls(&["appearance-background-grain"]),
    e("appearance.see-blur", Appearance, appearance::BACKGROUND, appearance::SEE_BLUR, appearance::SEE_BLUR_ABOUT, mark("see-through transparent translucent desktop window blur acrylic mica vibrancy wallpaper"))
        .needs("appearance.background", appearance::needs_see_through)
        .controls(&["appearance-see-blur"]),
    e("appearance.see-darkness", Appearance, appearance::BACKGROUND, appearance::SEE_DARK, appearance::SEE_DARK_ABOUT, mark("see-through transparent opacity desktop window dark readable contrast"))
        .needs("appearance.background", appearance::needs_see_through)
        .controls(&["appearance-see-darkness"]),
    e("appearance.motion", Appearance, appearance::BACKGROUND, mark("Motion"), appearance::MOTION_WHY, mark("animate animation motion still wallpaper performance game frame rate video"))
        .needs("appearance.background", appearance::needs_motion)
        .controls(&["appearance-motion"]),
    e("appearance.picture", Appearance, appearance::BACKGROUND, mark("Your picture"), mark("Kept in Orbiters' own folder at a large screen's size, and darkened as much as the words over it need."), mark("photo image wallpaper own custom file"))
        .needs("appearance.background", appearance::needs_picture)
        .controls(&[mark("Change"), mark("Remove")]),
    e("appearance.speed", Appearance, appearance::BACKGROUND, appearance::SPEED, appearance::SPEED_ABOUT, mark("slow motion fast faster slower rate wallpaper video background"))
        .needs("appearance.background", appearance::needs_video)
        .controls(&["appearance-speed"]),
    e("appearance.filter", Appearance, appearance::BACKGROUND, mark("Filter color"), appearance::FILTER_ABOUT, mark("dim darken overlay tint color shade wallpaper picture video"))
        .needs("appearance.background", appearance::needs_picture)
        .controls(&["appearance-filter-color"]),
    e("appearance.filter-opacity", Appearance, appearance::BACKGROUND, mark("Filter opacity"), mark("How much the filter dims it."), mark("dim darken opacity brightness wallpaper picture video"))
        .needs("appearance.background", appearance::needs_picture)
        .controls(&["appearance-filter-opacity"]),
    e("appearance.blur", Appearance, appearance::BACKGROUND, mark("Blur"), appearance::BLUR_ABOUT, mark("soft gaussian lens bokeh directional blur strength shape hexagon wallpaper picture video"))
        .needs("appearance.background", appearance::needs_picture)
        .controls(&["appearance-blur", "appearance-blur-amount", "appearance-lens-shape"]),
    e("appearance.rain", Appearance, appearance::BACKGROUND, appearance::RAIN, appearance::RAIN_ABOUT, mark("raindrops water drops wet window weather wallpaper picture video"))
        .needs("appearance.background", appearance::needs_picture)
        .controls(&["appearance-rain"]),
    e("appearance.home-avatar", Appearance, appearance::HOME, appearance::HOME_AVATAR, appearance::HOME_AVATAR_ABOUT, mark("character model figure standing animation 3D wearing Unity")).controls(&["appearance-home-avatar"]),
    // N4N0 companion.
    e("n4n0.enabled", N4n0, "N4N0", "N4N0", mark("The panel, the AFK message, held parameters, saved videos."), mark("on off enable disable companion bot")).controls(&["n4n0-enabled"]),
    e("n4n0.show-bot", N4n0, "N4N0", mark("Show N4N0"), mark("The bot beside your head, its beams and its panel, for everyone around. Off, N4N0's menu still opens, before your eyes as ever. Show N4N0 in your Action Menu does the same."), mark("bot hide visible beams")).controls(&["n4n0-bot"]),
    e("n4n0.afk", N4n0, "N4N0", mark("AFK message"), mark("While VRChat says you are away, the panel tells people around you."), mark("away AFK status message text")).controls(&["n4n0-afk"]),
    e("n4n0.afk-message", N4n0, "N4N0", mark("Message"), mark("What the panel says while you are away."), mark("away AFK text words"))
        .needs("n4n0.afk", |s| (!s.settings.n4n0.afk_message_enabled).then_some(mark("Shown when AFK message is on"))).controls(&["n4n0-afk-text", mark("Save")]),
    e("n4n0.keep-pose", N4n0, mark("Pose across avatars"), mark("Keep my pose"), mark("Carries your pose and height over VRChat OSC when you switch avatars, without needing N4N0 on the avatar. Exact on the same locomotion system, and matched to the closest pose and height across GoGo Loco, WetCat and Nirvash."), mark("GoGoLoco WetCat Nirvash Lastation locomotion height float carry avatar change OSC")).controls(&["n4n0-carry"]),
    e("n4n0.controller-input", N4n0, "N4N0", mark("Controller input"), mark("Your touchpads and sticks reach avatars made to use N4N0's input parameters (Orbiters Toolkit's README tells creators how)."), mark("touchpad stick joystick parameters")).controls(&["n4n0-controller-input"]),
    e("n4n0.panel-speed", N4n0, "N4N0", mark("Panel speed"), mark("Time between two blocks of text. Faster than 250 ms, people around you miss blocks."), mark("text speed delay")).controls(&["n4n0-test-step"]),
    e("n4n0.held", N4n0, "N4N0", ROW_HELD, mark("Parameters N4N0 puts back whenever VRChat or a world resets them."), mark("pin hold parameter let go")),
    e("n4n0.menu-where", N4n0, mark("N4N0's menu"), ROW_WHERE, mark("N4N0's own menu shows on your avatar's N4N0 screen when it has one, and floats before you when it does not."), mark("avatar screen floating display")).gate(Gate::InHeadset).controls(&["orbit-display"]),
    e("n4n0.menu-button", N4n0, mark("N4N0's menu"), mark("Controller button"), mark("No button opens it until you choose one in SteamVR: controller bindings for Orbiters, Open N4N0's menu."), mark("thumbrest trackpad double tap binding SteamVR open")).gate(Gate::SteamVr).controls(&["n4n0-menu-button"]),
    e("n4n0.menu-wake", N4n0, mark("N4N0's menu"), mark("Say \"Nano\""), mark("The wake word on its own opens the menu."), mark("voice wake word open")).controls(&["n4n0-menu-wake"]),
    e("n4n0.menu-touch", N4n0, mark("N4N0's menu"), mark("Touch N4N0"), mark("A hand on N4N0 opens the menu; touching it again closes it."), mark("hand touch open")).controls(&["n4n0-menu-touch"]),
    e("n4n0.menu-try", N4n0, mark("N4N0's menu"), mark("Try it"), mark("Opens the menu, or closes it."), mark("open test")).controls(&[mark("Open the menu")]),
    e("n4n0.keyboard", N4n0, mark("N4N0's menu"), mark("Keyboard"), mark("The letters of the search keyboard. Automatic follows this computer's keyboard."), mark("QWERTY AZERTY layout letters")).controls(&["n4n0-menu-keyboard"]),
    e("n4n0.look", N4n0, mark("N4N0's menu"), "Look", mark("Retro: a green phosphor terminal, as on an old computer. N4N0's screen has its own Look, in My Avatar."), mark("retro modern theme style appearance")).context("appearance").controls(&["n4n0-menu-look"]), // i18n: not shown ("Look" is translated in its context, tr_ctx("appearance", "Look"))
    e("n4n0.screen-size", N4n0, mark("N4N0's menu"), mark("Screen size"), mark("How large N4N0's projected screen is, for you and everyone around."), mark("small large bigger size")).controls(&["n4n0-screen-size"]),
    e("n4n0.watch-around", N4n0, crate::hand_player::SETTINGS_TITLE, crate::hand_player::WATCH_AROUND, crate::hand_player::WATCH_AROUND_WHY, crate::hand_player::WATCH_AROUND_WORDS).gate(Gate::Headset).controls(&["n4n0-watch-around"]),
    e("n4n0.player-design", N4n0, crate::hand_player::SETTINGS_TITLE, super::settings_n4n0::DESIGN, super::settings_n4n0::DESIGN_WHY, super::settings_n4n0::DESIGN_WORDS)
        .gate(PLAYER_LIGHT_GATE).needs("n4n0.player-room-light", super::settings_n4n0::design_unmet).controls(&[mark("Change design")]),
    e("n4n0.player-room-light", N4n0, crate::hand_player::SETTINGS_TITLE, super::settings_n4n0::ROOM_LIGHT, super::settings_n4n0::ROOM_LIGHT_WHY, super::settings_n4n0::ROOM_LIGHT_WORDS).gate(PLAYER_LIGHT_GATE).controls(&["n4n0-player-room-light"]),
    e("n4n0.player-light-strength", N4n0, crate::hand_player::SETTINGS_TITLE, super::settings_n4n0::LIGHT_STRENGTH, super::settings_n4n0::LIGHT_STRENGTH_WHY, super::settings_n4n0::LIGHT_STRENGTH_WORDS)
        .gate(PLAYER_LIGHT_GATE)
        .needs("n4n0.player-room-light", super::settings_n4n0::light_strength_unmet)
        .controls(&["n4n0-player-light-strength"]),
    e("n4n0.player-adapt-light", N4n0, crate::hand_player::SETTINGS_TITLE, super::settings_n4n0::ADAPT_LIGHT, super::settings_n4n0::ADAPT_LIGHT_WHY, super::settings_n4n0::ADAPT_LIGHT_WORDS).gate(Gate::Headset).controls(&["n4n0-player-adapt-light"]),
    e("n4n0.calls", N4n0, mark("Calls"), mark("Calls"), CALLS_PRIVACY, mark("call voice friends relay phone")).rows(&[mark("Calls"), CALLS_SOON]).controls(&["n4n0-calls"]),
    e("n4n0.direct-calls", N4n0, mark("Calls"), mark("Direct calls"), mark("Connect straight to the friend when your networks allow it: a little faster, but each of you sees the other's IP address."), mark("IP address peer direct faster"))
        .needs("n4n0.calls", calls_off).controls(&["n4n0-direct-calls"]),
    e("n4n0.call-ring", N4n0, mark("Calls"), super::settings_n4n0::CALL_RING, super::settings_n4n0::CALL_RING_ABOUT, mark("ringtone ring call sound volume mute"))
        .needs("n4n0.calls", calls_off)
        .controls(&["n4n0-call-ring", "n4n0-call-ring-play", mark("Play")]),
    e("n4n0.call-ring-volume", N4n0, mark("Calls"), super::settings_n4n0::CALL_RING_VOLUME, mark("How loud a call rings."), mark("ringtone ring call sound volume mute"))
        .needs("n4n0.calls", calls_off)
        .controls(&["n4n0-call-ring-volume"]),
    e("n4n0.avatar-gun", N4n0, super::avatar_gun::TITLE, super::avatar_gun::WHO, super::avatar_gun::WHO_WHY, super::avatar_gun::KEYWORDS)
        .gate(Gate::AvatarGunChanged)
        .controls(&["avatar-gun-allow"]),
    // The N4N0 tab's cards, here since batch 1201 D made the tab Social.
    e("n4n0.on-avatar", N4n0, mark("On your avatar"), mark("On your avatar"), mark("N4N0 looks at your avatar once VRChat loads it."), mark("panel prop test message picture menu"))
        .rows(&[mark("Menu")])
        .controls(&[mark("Show a test message"), mark("Clear"), mark("Picture in 3 s")]),
    e("n4n0.calls-now", N4n0, mark("Friends to call"), mark("Friends to call"), mark("Call VRChat friends who have Orbiters and N4N0 too"), mark("call contacts link answer hang up"))
        .whole()
        .controls(&[mark("Accounts"), mark("Decline"), mark("Hang up"), mark("Answer"), mark("Call")]),
    e("n4n0.avatar-gun-load", N4n0, super::avatar_gun::TITLE, super::avatar_gun::TITLE, super::avatar_gun::SUB, super::avatar_gun::KEYWORDS)
        .gate(Gate::VrchatHere)
        .controls(&[mark("Choose avatar"), "n4n0-avatar-gun-allow"]),
    e("n4n0.videos", N4n0, mark("Saved videos"), mark("Saved videos"), mark("Saved videos stay on this computer. Copy a link and paste it in a world's video player."), mark("video link youtube copy save"))
        .whole()
        .controls(&[mark("Save it"), mark("Open"), mark("Copy link")]),
    e("n4n0.friend-alerts", N4n0, mark("Friend alerts"), mark("Friend alerts"), mark("Ask N4N0 to tell you when a friend goes blue, comes online…"), mark("notification online friend watch")).whole(),
    e("n4n0.footprint", N4n0, mark("Footprint"), mark("Footprint"), mark("What Orbiters and VRChat use on this computer"), mark("memory CPU RAM usage lightweight")).whole(),
    // Batch 1208: Settings' own switches of the two parts that hold the most, beside their memory (the same settings as
    // Translation in VR's and Assistant's).
    e("n4n0.footprint-translation", N4n0, mark("Footprint"), mark("Translation"), mark("Off lets the translation model go once its reader has finished."), mark("free memory unload translation model RAM"))
        .gate(Gate::Reading)
        .controls(&["footprint-translation"]),
    e("n4n0.footprint-assistant", N4n0, mark("Footprint"), mark("AI assistant"), mark("Its speech recognition, N4N0's ears: off ends it and gives its memory back. A download of its speech models goes on until it ends or is cancelled."), mark("free memory speech recognition ears unload RAM")).controls(&["footprint-assistant"]),
    e("n4n0.live", N4n0, mark("Live"), mark("Live"), mark("N4N0 beside VRChat, every second, over the last five minutes"), mark("frame time FPS graph CPU GPU processor graphics card memory RAM live"))
        .whole()
        .controls(&["n4n0-live-view"]),
    e("n4n0.testing", N4n0, mark("Testing"), mark("Testing"), mark("Hold N4N0 in one state, as everyone sees it, or play them all, two seconds each. Automatic follows what N4N0 is doing."), mark("states panel text away diagnostics touch"))
        .rows(&[mark("States"), mark("Panel text"), mark("Act as away"), mark("Picture diagnostics"), mark("Touch N4N0")])
        .controls(&[mark("Play every state"), "n4n0-test-face", mark("Short"), mark("Full panel"), mark("Several pages"), mark("Every glyph"), mark("Clear"), "n4n0-test-afk", "n4n0-test-pictures", mark("Touch")]),
    // Voice & assistant.
    e("voice.assistant", Voice, mark("Assistant"), mark("AI assistant"), mark("Off, N4N0 is a tool without AI: nothing is transcribed, and nothing goes to Orbiters."), mark("AI brain chat answers")).controls(&["n4n0-ai"]),
    e("voice.personality", Voice, mark("Assistant"), mark("Personality and own key"), mark("N4N0's roast level, its language and your own AI key are on the Orbiters website."), mark("roast API key website")).controls(&[mark("Open")]),
    e("voice.models", Voice, mark("N4N0's ears"), mark("Speech models"), mark("Speech to text on this computer, in 25 languages (NVIDIA Parakeet, Silero VAD): about 490 MB to download. Nothing you say leaves it until it is a sentence for N4N0."), mark("speech recognition transcription install download")).gate(Gate::Sound).controls(&[mark("Install (490 MB)"), mark("Repair (490 MB)"), mark("Downloading…"), mark("Unpacking…"), mark("Cancel")]),
    e("voice.mic", Voice, mark("N4N0's ears"), mark("Microphone"), mark("The one N4N0 listens to."), mark("mic input device test")).controls(&["n4n0-mic"]),
    e("voice.sounds", Voice, SOUNDS, mark("Notification sounds"), mark("A short sound when a boop, an invite, an invite request or a friend alert comes in, and when your request or invite goes."), SOUND_WORDS).controls(&["sounds-on"]),
    e("voice.sounds-volume", Voice, SOUNDS, mark("Volume"), mark("How loud the notification sounds play."), SOUND_WORDS).gate(Gate::Sound).controls(&["sounds-volume"]),
    e("voice.sounds-sent", Voice, SOUNDS, super::settings_sounds::SENT, super::settings_sounds::SENT_ABOUT, SOUND_WORDS).gate(Gate::Sound).controls(&["sounds-sent", "sounds-play-sent", mark("Play")]),
    e("voice.sounds-message", Voice, SOUNDS, super::settings_sounds::MESSAGE, super::settings_sounds::MESSAGE_ABOUT, SOUND_WORDS).gate(Gate::Sound).controls(&["sounds-message", "sounds-play-message", mark("Play")]),
    e("voice.sounds-boop", Voice, SOUNDS, super::settings_sounds::BOOP, super::settings_sounds::BOOP_ABOUT, SOUND_WORDS).gate(Gate::Sound).controls(&["sounds-boop", "sounds-play-boop", mark("Play")]),
    e("voice.sounds-group-photo", Voice, SOUNDS, super::settings_sounds::GROUP_PHOTO, super::settings_sounds::GROUP_PHOTO_ABOUT, SOUND_WORDS).gate(Gate::Sound).controls(&["sounds-group-photo", "sounds-play-group-photo", mark("Play")]),
    e("voice.sounds-want-to-play", Voice, SOUNDS, super::settings_sounds::WANT_TO_PLAY, super::settings_sounds::WANT_TO_PLAY_ABOUT, SOUND_WORDS).gate(Gate::Sound).controls(&["sounds-want-to-play", "sounds-play-want-to-play", mark("Play")]),
    e("voice.sounds-other", Voice, SOUNDS, super::settings_sounds::OTHER, super::settings_sounds::OTHER_ABOUT, SOUND_WORDS).gate(Gate::Sound).controls(&["sounds-other", "sounds-play-other", mark("Play")]),
    e("voice.wake", Voice, mark("N4N0's ears"), mark("Wake word"), mark("Start a sentence with “Nano” (N4N0 said aloud) and N4N0 hears it, any time. Every sentence is transcribed on this computer to find it; none is kept."), mark("Nano listen voice hands-free")).gate(Gate::Sound).controls(&["n4n0-wake"]),
    e("voice.mute", Voice, mark("N4N0's ears"), mark("Mute VRChat while I hold Talk"), mark("The sentence for N4N0 stays out of the world."), mark("mute talk push to talk")).gate(Gate::Sound).controls(&["n4n0-mute"]),
    e("voice.windows-mics", Voice, mark("Microphones"), mark("Microphones"), mark("Speak: the one that moves is the one hearing you. Press one to make it Windows' default."), mark("default mic input level Windows")).gate(Gate::Windows).whole().controls(&["mic-tile"]),
    // Overlay & VR.
    e("vr.in-headset", Vr, CARD_WHERE, IN_HEADSET, IN_HEADSET_WHY, mark("SteamVR overlay dashboard tab")).gate(Gate::MacInHeadset).controls(&["vr-in-headset"]),
    e("vr.wheel", Vr, CARD_WHERE, crate::where_shown::WHEEL, crate::where_shown::WHEEL_WHY, mark("Action Menu wheel ring radial overlay")).gate(Gate::Around).controls(&["orbit-wheel"]),
    e("vr.wheel-left", Vr, CARD_WHERE, mark("On your left hand"), WHEEL_LEFT, mark("Action Menu wheel ring radial overlay left hand"))
        .gate(Gate::InHeadset)
        .needs("vr.wheel", no_wheel).controls(&["orbit-wheel-left"]),
    e("vr.wheel-right", Vr, CARD_WHERE, mark("On your right hand"), WHEEL_RIGHT, mark("Action Menu wheel ring radial overlay right hand"))
        .gate(Gate::InHeadset)
        .needs("vr.wheel", no_wheel).controls(&["orbit-wheel-right"]),
    e("vr.quick-menu", Vr, CARD_WHERE, crate::where_shown::QUICK_MENU, crate::where_shown::QUICK_MENU_WHY, mark("Quick Menu side tiles Esc")).gate(Gate::Around).controls(&["orbit-quick-menu"]),
    e("vr.watch", Vr, CARD_WHERE, crate::where_shown::WRIST, crate::where_shown::WRIST_WHY, mark("wrist watch hand left right"))
        .gate(Gate::Watch).controls(&["floating-watch"]),
    e("vr.watch-hand", Vr, CARD_WHERE, mark("Watch on"), mark("The wrist the watch is on."), mark("wrist hand left right"))
        .gate(Gate::Watch)
        .needs("vr.watch", |s| (!s.settings.floating.watch && !(crate::computer_screen::OFFERED && s.settings.floating.screen.button)).then_some(mark("Shown when On your wrist is on"))).controls(&["floating-watch-hand"]),
    e("vr.camera", Vr, CARD_AROUND, mark("Around the camera"), mark("3D pictures, Manual 3D pic and the QR code beside VRChat's camera. In a headset they appear where VRChat opens it and move with the hand that holds it; in desktop mode, at the left of its panel."), mark("camera tiles 3D picture QR manual record")).gate(Gate::CameraTiles).controls(&["orbit-camera"]),
    e("vr.camera-line-up", Vr, CARD_CALIBRATION, CAMERA_LINE_UP, mark("Line the camera's tools up with VRChat's camera in VR, or go back to what Orbiters measured, for the avatar you wear."), mark("align calibrate offset camera tools corners reset avatar"))
        .gate(Gate::CameraTilesInVr)
        .needs("vr.camera", |s| (!s.settings.orbit.camera_tiles).then_some(mark("Shown when Around the camera is on"))).controls(&[mark("Line up in VR"), mark("Reset lining up")]),
    e("vr.codes-in-view", Vr, CARD_AROUND, mark("QR codes in view"), mark("In a headset, the QR codes you look at are marked where they are, with the site each one opens. Point at one and pull the trigger to open its page; nothing opens by itself."), mark("qr code scan always on poster link world highlight")).gate(Gate::Windows).controls(&["orbit-codes-in-view"]),
    e("vr.camera-grab-reposition", Vr, CARD_AROUND, mark("Reposition on grab"), mark("With N4N0 on your avatar, the tools follow VRChat's camera once it is seen moving with your hand and line up on its marks while you hold it and for a few seconds after you put it down. A grip that doesn't pick it up never moves them."), mark("automatic reposition pickup grab camera panel marks align"))
        .gate(Gate::CameraTilesInVr)
        .needs("vr.camera", |s| (!s.settings.orbit.camera_tiles).then_some(mark("Shown when Around the camera is on"))).controls(&["orbit-camera-grab-reposition"]),
    e("vr.camera-find", Vr, CARD_CALIBRATION, mark("Find the camera on screen"), mark("Also looks for the camera's panel in what VRChat shows and moves the tiles onto it. Off by default: it can put them in the wrong place. It keeps nothing it sees."), mark("detect pattern camera panel"))
        .gate(Gate::CameraTilesInVr)
        .needs("vr.camera", |s| (!s.settings.orbit.camera_tiles).then_some(mark("Shown when Around the camera is on"))).controls(&["orbit-camera-pattern"]),
    e("vr.turn", Vr, CARD_AROUND, mark("A 3D capture stays in VRChat's world"), mark("In a headset: walking, turning, jumping or being moved in VRChat moves you through a capture shown around you, or left small in the room, as through the world itself. Off, it stays in your room."), mark("turning stick snap smooth rotate walk jump locomotion world")).gate(Gate::Headset).controls(&["orbit-immersive-turn"]),
    e("vr.wheel-pick", Vr, CARD_AROUND, mark("Open a tool around the wheel"), WHEEL_PICK, mark("scroll notch rest dwell hover push mouse no key")).gate(Gate::MacLooks).controls(&["orbit-wheel-pick"]),
    e("vr.wheel-rest", Vr, CARD_AROUND, mark("How long a rest opens it"), WHEEL_REST, mark("dwell time delay hover milliseconds")).gate(Gate::MacLooks).controls(&["orbit-wheel-rest"]),
    e("vr.mouse-and-camera", Vr, CARD_AROUND, mark("Use VRChat's mouse and camera"), MOUSE_AND_CAMERA, mark("no key left option pointer spout stream camera engine obelisk launch")).gate(Gate::MacLooks).controls(&["orbit-mouse-and-camera"]),
    e("vr.keep-looks", Vr, CARD_AROUND, mark("Keep a picture when a menu is not found"), KEEP_LOOKS, mark("diagnostic log wheel ring missing picture frame")).gate(Gate::MacLooks).controls(&["orbit-keep-looks"]),
    e("vr.page-size", Vr, CARD_AROUND, PAGE_SIZE_VR, PAGE_SIZE_VR_WHY, mark("all tools page sheet size scale bigger larger zoom")).gate(Gate::InHeadset).controls(&["orbit-page-size-vr"]),
    e("vr.page-size-desktop", Vr, CARD_AROUND, PAGE_SIZE_DESKTOP, PAGE_SIZE_DESKTOP_WHY, mark("all tools page sheet size scale bigger smaller desktop window")).gate(Gate::Around).controls(&["orbit-page-size-desktop"]),
    e("vr.rendering", Vr, CARD_AROUND, RENDERING, RENDERING_WHY, mark("optimized normal best look quality blur frosted glass animated background memory ram performance")).gate(Gate::Around).controls(&["orbit-rendering"]),
    e("vr.size", Vr, CARD_AROUND, mark("Panels' size in VR"), mark("If they sit too near or too far from VRChat's menu in your headset."), mark("scale bigger smaller distance")).gate(Gate::InHeadset).controls(&["orbit-vr-size"]),
    e("vr.motion", Vr, CARD_AROUND, mark("How they follow your hand in VR"), mark("The tiles around VRChat's menus each follow your hand on a little spring of their own."), mark("spring rigid follow hand")).gate(Gate::InHeadset).needs("vr.wheel", nothing_around).controls(&["orbit-vr-motion"]),
    e("vr.pages-on-hand", Vr, CARD_AROUND, PAGES_ON_HAND, PAGES_ON_HAND_WHY, mark("smooth smoother page quick menu controller hand headset rate judder")).gate(Gate::InHeadset).needs("vr.quick-menu", no_quick_menu).controls(&["orbit-vr-pages-on-controller"]),
    e("vr.closing", Vr, CARD_AROUND, crate::closing_look::TITLE, crate::closing_look::WHY, mark("close dismiss animation effect fire burn dust wind dissolve cells disappear menu new year fireworks bubbles paper planes peony dragon eggs")).gate(Gate::ClosingEffects).controls(&["orbit-closing"]),
    e("vr.closing-color", Vr, CARD_AROUND, crate::closing_look::COLOUR, super::closing_row::COLOUR_WHY, mark("fire burn flame color colour closing effect"))
        .gate(Gate::ClosingEffects)
        .needs("vr.closing", |s| (s.settings.orbit.closing != orbiters_core::settings::ClosingEffect::Fire).then_some(super::closing_row::COLOUR_UNMET))
        .controls(&["orbit-closing-color", "orbit-closing-hue"]),
    e("vr.smoothing-quick-menu", Vr, CARD_AROUND, mark("Smoothing on the Quick Menu"), mark("How softly what is rigid follows your hand: what opens in front of VRChat's menu, always, and the tiles when they match it. About 35 ms lines up with VRChat."), mark("latency smooth jitter")).gate(Gate::InHeadset).needs("vr.quick-menu", no_quick_menu).controls(&["orbit-vr-smoothing-quick-menu"]),
    e("vr.smoothing-wheel", Vr, CARD_AROUND, mark("Smoothing on the wheel"), mark("How softly what is rigid follows your hand around VRChat's wheel. About 20 ms lines up with VRChat."), mark("latency smooth jitter")).gate(Gate::InHeadset).needs("vr.wheel", no_wheel).controls(&["orbit-vr-smoothing-wheel"]),
    e("vr.smoothing-reset", Vr, CARD_AROUND, mark("Reset the smoothing"), mark("Puts both smoothings back to the values measured to match VRChat"), mark("default measured smoothing back")).gate(Gate::InHeadset).needs("vr.wheel", nothing_around).controls(&[mark("Reset")]),
    e("vr.wheel-hold", Vr, CARD_AROUND, mark("Hold time for the wheel menu"), WHEEL_HOLD, mark("long press hold action menu wheel quick menu button delay")).gate(Gate::InHeadset).needs("vr.wheel", nothing_around).controls(&["orbit-vr-wheel-hold"]),
    e("vr.dashboard", Vr, CARD_HEADSET, mark("SteamVR dashboard tab"), mark("Orbiters as a tab in SteamVR's dashboard while SteamVR runs."), mark("SteamVR overlay dashboard tab")).gate(Gate::SteamVr).controls(&["perf-overlay"]),
    e("vr.computer-screen", Vr, CARD_HEADSET, crate::computer_screen::TITLE, crate::computer_screen::WHY, mark("desktop monitor window mouse pointer virtual screen overlay"))
        .gate(Gate::ComputerScreen).controls(&["floating-screen"]),
    e("vr.avatar", Vr, CARD_HEADSET, AVATAR_IN_VR, AVATAR_IN_VR_ABOUT, mark("wear avatar body mirror headset before VRChat")).gate(Gate::SteamVr).controls(&["avatar-in-vr"]),
    e("vr.avatar-speaks", Vr, CARD_HEADSET, AVATAR_SPEAKS, AVATAR_SPEAKS_ABOUT, mark("avatar voice microphone mouth lips visemes talk"))
        .gate(Gate::SteamVr).needs("vr.avatar", needs_avatar_in_vr).controls(&["avatar-in-vr-speaks"]),
    e("vr.avatar-face", Vr, CARD_HEADSET, AVATAR_FACE, AVATAR_FACE_ABOUT, mark("avatar face eye tracking blink look Quest Pro Steam Link PICO ALVR Vive Beyond Babble VRCFaceTracking"))
        .gate(Gate::SteamVr).needs("vr.avatar", needs_avatar_in_vr).controls(&["avatar-in-vr-face"]),
    e("vr.coverage", Vr, CARD_HEADSET, mark("Coverage while recording"), mark("In VR, the camera path and what it has covered float above a controller while you record, as in the capture options of Photos & captures. SteamVR shows it in your headset only: never in VRChat's camera or the recording."), mark("path coverage controller")).gate(Gate::SteamVr).controls(&["coverage-overlay"]),
    e("vr.walk", Vr, CARD_HEADSET, mark("Walk boost"), mark("In VR, your walking stick carries you further, so you walk faster in VRChat. Also in the SteamVR tab and N4N0's menu."), mark("fast walk speed strength locomotion OVR Advanced Settings driver"))
        .gate(Gate::SteamVr).controls(&["walk-boost"]),
    e("vr.walk-keep-on", Vr, CARD_HEADSET, mark("Keep Walk boost on next time"), mark("Off: Walk boost turns itself off each time SteamVR starts, so you never find it on by surprise."), mark("fast walk remember stay on session start"))
        .gate(Gate::SteamVr).controls(&["walk-keep-on"]),
    e("vr.walk-strength", Vr, CARD_HEADSET, mark("Strength"), mark("How much faster than VRChat's own walking."), mark("fast walk speed faster boost"))
        .gate(Gate::SteamVr)
        .needs("vr.walk", |s| (!s.settings.walk_boost.enabled).then_some(mark("Shown when Walk boost is on"))).controls(&["walk-strength"]),
    e("vr.walk-driver", Vr, CARD_HEADSET, mark("Through SteamVR's driver"), mark("Use the driver for new steps. Distance already in the play space can still be lost when OVR Advanced Settings moves it or Orbiters closes."), mark("driver OVR Advanced Settings play space"))
        .gate(Gate::SteamVr)
        .needs("vr.walk", |s| (!s.settings.walk_boost.enabled).then_some(mark("Shown when Walk boost is on"))).controls(&["walk-through-driver"]),
    e("vr.flight-recorder", Vr, CARD_HEADSET, FLIGHT_RECORDER, FLIGHT_RECORDER_ABOUT, mark("flight recorder motion log troubleshooting diagnostics disk record")).gate(Gate::SteamVr).controls(&["flight-recorder"]),
    e("vr.calibration-check", Vr, CARD_CALIBRATION, CALIBRATION_CHECK, CALIBRATION_CHECK_ABOUT, mark("calibration check record camera tools hand player translation turning drift offset frame rate diagnostics")).gate(Gate::SteamVr).controls(&["calibration-check"]),
    e("vr.frame-clock", Vr, CARD_CALIBRATION, FRAME_CLOCK, FRAME_CLOCK_ABOUT, mark("frame timing frame rate fps camera tools hand follow lag behind slow"))
        .gate(Gate::CameraTilesInVr)
        .needs("vr.camera", |s| (!s.settings.orbit.camera_tiles).then_some(mark("Shown when Around the camera is on"))).controls(&["orbit-camera-frame-clock"]),
    e("vr.3d-picture-timings", Vr, CARD_CALIBRATION, SPLAT_TIMINGS, SPLAT_TIMINGS_ABOUT, mark("3d picture timings frame time gpu graphics card performance splat diagnostics")).gate(Gate::SteamVr).controls(&["3d-picture-timings"]),
    e("vr.audio-output", Vr, mark("When SteamVR starts"), mark("Output in VR"), mark("The speakers or headphones Windows makes every app's default when SteamVR starts, set again over its first seconds as Virtual Desktop and SteamVR put their own."), mark("headphones speakers sound audio device")).gate(Gate::VrSound).controls(&["vr-audio-output", mark("Test"), mark("Playing…")]),
    e("vr.audio-input", Vr, mark("When SteamVR starts"), mark("Input in VR"), "", mark("microphone mic sound audio device")).gate(Gate::VrSound).controls(&["vr-audio-input"]),
    e("vr.audio-restore", Vr, mark("When SteamVR starts"), mark("Put back the devices before"), mark("When SteamVR closes, the output and input Windows had before it started come back."), mark("restore sound audio device")).gate(Gate::VrSound).controls(&["vr-audio-restore"]),
    // Capture & storage.
    e("capture.kf-distance", Capture, mark("Capture"), mark("Keyframe distance"), mark("A new lossless keyframe after the camera moves this far."), mark("keyframe meters")).gate(Gate::Camera).controls(&["kf-distance"]),
    e("capture.kf-turn", Capture, mark("Capture"), mark("Keyframe turn"), mark("…or after it turns this much."), mark("keyframe degrees rotation")).gate(Gate::Camera).controls(&["kf-turn"]),
    e("capture.kf-interval", Capture, mark("Capture"), mark("Keyframe interval"), mark("…or after this long, whatever happens."), mark("keyframe seconds time")).gate(Gate::Camera).controls(&["kf-interval"]),
    e("capture.split", Capture, mark("Capture"), mark("New session on world change"), mark("Each VRChat world gets its own session while you record."), mark("split session world")).gate(Gate::Camera).controls(&["split"]),
    e("capture.spout", Capture, mark("Capture"), mark("Spout sender"), mark("Leave empty to pick VRChat's Stream camera automatically."), mark("Spout source stream video input")).gate(Gate::Camera).controls(&["spout-source", "spout-sender", mark("Save")]),
    e("capture.reconstruct-while", Capture, mark("Capture"), mark("Reconstruct while VRChat runs"), mark("On the graphics card training gives way to VRChat's frames; the processor's integrated GPU leaves the game alone but is about 40 times slower."), mark("reconstruction GPU graphics card integrated training splats")).gate(Gate::VrchatHere).controls(&["while-playing"]),
    e("capture.improve-away", Capture, mark("Capture"), mark("Improve 3D captures while you are away"), mark("After five minutes without keyboard or mouse, plugged in and with no game running, finished captures train longer. It stops the moment you are back, and a capture changes only when the new version measures better. What you shared stays as it is until you update it."), mark("reconstruction idle away background training quality splats")).gate(Gate::Away).controls(&["improve-away"]),
    // Video recording (Windows).
    e("capture.video-folder", Capture, mark("Video recording"), mark("Videos folder"), mark("Where quick video recordings are saved."), mark("video mp4 folder directory save")).gate(Gate::VideoRecording).controls(&[mark("Change")]),
    e("capture.video-resolution", Capture, mark("Video recording"), mark("Resolution"), mark("Maximum video size. Source keeps the camera’s cropped resolution."), mark("video resolution 1080p 720p source size")).gate(Gate::VideoRecording).controls(&["video-resolution"]),
    e("capture.video-fps", Capture, mark("Video recording"), mark("Frame rate"), mark("Frames per second of recorded videos. Source follows the camera or window rate, up to 120 fps."), mark("video fps source 30 60 frame rate")).gate(Gate::VideoRecording).controls(&["video-fps"]),
    e("capture.video-quality", Capture, mark("Video recording"), mark("Quality"), mark("Higher quality looks sharper and makes larger files."), mark("video quality bitrate compact balanced high")).gate(Gate::VideoRecording).controls(&["video-quality"]),
    e("capture.video-mic", Capture, mark("Video recording"), mark("Record microphone"), mark("Your microphone, as a second sound track beside VRChat's. Most players play only VRChat's sound; a video editor shows both."), mark("video microphone mic audio voice")).gate(Gate::VideoRecording).controls(&["video-mic"]),
    e("capture.video-crop", Capture, mark("Video recording"), mark("Crop video to guide"), mark("When a framing guide is active, crop the recorded video to it instead of keeping the full frame."), mark("video crop framing guide vertical 9:16 social")).gate(Gate::VideoRecording).controls(&["video-crop"]),
    e("capture.video-first-person-menus", Capture, mark("Video recording"), mark("N4N0's menus in 1st person videos"), mark("Keep N4N0's menus and panels in a 1st person video. Off: VRChat alone."), mark("first person video view menus panels overlay")).gate(Gate::VideoRecording).controls(&["video-first-person-menus"]),
    e("capture.video-overlay-record", Capture, mark("Video recording"), mark("Show record button in overlay"), mark("A record button above N4N0's pages, beside its status, starts and stops a 1st person video."), mark("record button overlay first person video")).gate(Gate::VideoRecording).controls(&["video-overlay-record"]),
    e("capture.osc", Capture, mark("VRChat and OSC"), mark("Action Menu control"), mark("Start and stop recording with N4N0 › Record in your avatar's Action Menu, and let N4N0 and its capture kit hear Orbiters (OSCQuery, works next to VRCFT and other OSC apps)."), mark("OSC OSCQuery port record Action Menu")).controls(&["osc"]),
    e("capture.osc-routes", Capture, mark("VRChat and OSC"), mark("OSC routes"), mark("Send what one program says to another, or to your avatar, under other names and in other ranges."), mark("OSC router route port forward bridge scale parameter avatar OSCRouter")).gate(Gate::VrchatHere).controls(&[mark("Open")]),
    e("capture.stream-camera", Capture, mark("VRChat and OSC"), mark("Stream camera"), mark("While recording, open VRChat's camera in Stream mode with Spout Stream on (the picture comes from it), then put it back."), mark("camera Spout stream mode")).gate(Gate::Camera).controls(&["osc-camera"]),
    e("capture.rig-views", Capture, mark("VRChat and OSC"), mark("Six more views while recording"), mark("This often, N4N0's camera rig takes six views around your camera (left, front, right, back, up, down) wherever it has not yet, so the reconstruction sees what you did not film. VRChat draws the world six more times for those moments; 3D pictures and scans take theirs all along."), mark("rig views cube coverage")).gate(Gate::Camera).controls(&["rig-views"]),
    e("capture.dolly", Capture, mark("VRChat and OSC"), mark("Camera dolly streams (experimental)"), mark("VRC+: a 3D picture flies four cameras with VRChat's camera dolly, one left, one right and one above yours, all looking where yours does, and recordings also read the dolly's other streams. In VRChat, set Camera › Dolly › Streaming to Multi once."), mark("dolly VRC+ multi stream cameras")).gate(Gate::Camera).controls(&["dolly-streams"]),
    e("capture.log", Capture, mark("VRChat and OSC"), mark("VRChat log"), mark("Found, waiting for VRChat"), mark("log file output")).gate(Gate::VrchatHere),
    e("capture.parameters", Capture, mark("Performance"), mark("Face and avatar parameters"), mark("Every parameter VRChat sends over OSC: face tracking from VRCFaceTracking, gestures, visemes, movement."), mark("face tracking VRCFT gestures visemes")).gate(Gate::CapturePerformance).controls(&["perf-parameters"]),
    e("capture.voice", Capture, mark("Performance"), mark("Your voice"), mark("The microphone, for your avatar's visemes in Mixer."), mark("microphone mic record audio")).gate(Gate::CapturePerformance).controls(&["perf-mic"]),
    e("capture.voice-mic", Capture, mark("Performance"), mark("Microphone"), mark("The microphone, for your avatar's visemes in Mixer."), mark("mic input device record"))
        .gate(Gate::CapturePerformance)
        .controls(&["perf-mic-device"])
        .needs("capture.voice", |s| (!s.settings.performance.record_mic).then_some(mark("Shown when Your voice is on"))),
    e("capture.game-sound", Capture, mark("Performance"), mark("VRChat sound"), mark("What VRChat plays, world sounds and other players' voices; nothing else on the PC. Ask the people around you first."), mark("game audio sound record")).gate(Gate::CapturePerformance).controls(&["perf-game"]),
    e("capture.tracking", Capture, mark("Performance"), mark("Body tracking"), mark("Headset, controllers and trackers from SteamVR, full-body estimation included."), mark("full body FBT trackers SteamVR")).gate(Gate::CapturePerformance).controls(&["perf-tracking"]),
    e("capture.tracking-rate", Capture, mark("Performance"), mark("Tracking rate"), mark("Device poses recorded per second."), mark("Hz frequency poses")).gate(Gate::CapturePerformance).controls(&["perf-rate"]),
    e("storage.free", Capture, mark("Storage"), mark("Free up space"), mark("What the captures and 3D pictures take, and deleting what they no longer need."), mark("disk space delete clean")).controls(&[mark("Free up space")]),
    e("storage.limit", Capture, mark("Storage"), mark("Storage limit"), mark("Recording stops when the library reaches it (0 = no limit)."), mark("disk space GB quota library")).controls(&["limit"]),
    e("storage.vrchat-pictures", Capture, mark("Storage"), mark("Friends' and groups' pictures"), mark("VRChat's pictures, kept on this computer so that they show at once. Past this, the ones seen longest ago go; signing out of VRChat removes them all."), mark("VRChat cache disk space MB")).controls(&["vrchat-pictures"]),
    e("storage.folder", Capture, mark("Storage"), mark("Captures folder"), "", mark("folder path directory location drive")).controls(&[mark("Change")]),
    e("storage.db-backup", Capture, mark("Database backup"), mark("Back up now"), mark("A copy of N4N0's database as it is now: your friends' activity, your visits, the people you met, what you imported."), mark("database backup copy save history sqlite export")).controls(&[mark("Back up now")]),
    e("storage.db-folder", Capture, mark("Database backup"), mark("Backups folder"), mark("Where database backups go: Documents › Orbiters › Database backups unless you choose another."), mark("database backup folder path directory location")).controls(&[mark("Change"), mark("Open folder")]),
    e("storage.db-restore", Capture, mark("Database backup"), mark("Restore a backup"), mark("By hand, with N4N0 closed: copy a backup's files into its history folder."), mark("database restore backup history recover")).controls(&[mark("Open the history folder")]),
    e("storage.tool-vrcx", Capture, other_tools_card::CARD, other_tools_card::NAMES[0], OTHER_TOOL_ABOUT, OTHER_TOOL_WORDS).gate(Gate::OtherTool(0)).controls(&["other-tools-vrcx", mark("Restore")]),
    e("storage.tool-vrcx0", Capture, other_tools_card::CARD, other_tools_card::NAMES[1], OTHER_TOOL_ABOUT, OTHER_TOOL_WORDS).gate(Gate::OtherTool(1)).controls(&["other-tools-vrcx0", mark("Restore")]),
    e("storage.tool-nanashi", Capture, other_tools_card::CARD, other_tools_card::NAMES[2], OTHER_TOOL_ABOUT, OTHER_TOOL_WORDS).gate(Gate::OtherTool(2)).controls(&["other-tools-vrcx0nanashi", mark("Restore")]),
    e("storage.tool-vrcnext", Capture, other_tools_card::CARD, other_tools_card::NAMES[3], OTHER_TOOL_ABOUT, OTHER_TOOL_WORDS).gate(Gate::OtherTool(3)).controls(&["other-tools-vrcnext", mark("Restore")]),
    e("storage.tool-restore", Capture, other_tools_card::CARD, other_tools_card::RESTORE, mark("Puts back a copy of that tool's database: the one from before N4N0 first wrote to it, or the newest."), OTHER_TOOL_WORDS).gate(Gate::ToolBackup).controls(&[mark("Restore")]),
    e("storage.tool-import", Capture, other_tools_card::CARD, other_tools_card::FROM_FILE, mark("Adds what another VRChat tool recorded to your history, from its database: a backup from a phone, an export, a copy from another computer."), mark("import remove database file sqlite db vrcm vrcaa vrchatactivitytools vrctimeline timeline vrchat albums photon other tools history backup export")).controls(&[mark("Choose a file")]),
    e("storage.raw-folder", Capture, mark("Storage"), mark("Raw captures folder"), mark("Where Mixer's capture simulator writes."), mark("folder path directory Mixer")).controls(&[mark("Change")]),
    // VRChat & performance.
    e("vrchat.booster", Vrchat, mark("FPS booster"), mark("FPS booster"), mark("Spend what helps your frames. Shows what it really gains."), mark("FPS frame rate lag boost faster")).gate(Gate::SteamVr).controls(&["booster-level", mark("Show me how"), mark("Stay on Picture")]),
    e("vrchat.launch-options", Vrchat, mark("Play VRChat"), mark("Performance launch options"), mark("VRChat gets a little more of the processor, a frame cap, video decoding on the graphics card and, in VR, a tiny desktop window. Helps when the processor holds VRChat back."), mark("launch start Play options CPU")).gate(Gate::Play).controls(&["launch-performance"]),
    e("vrchat.priority", Vrchat, mark("Play VRChat"), mark("VRChat's priority"), mark("Above normal is enough. High can take time from SteamVR and Virtual Desktop and make the headset stutter."), mark("CPU process priority")).gate(Gate::Play).needs("vrchat.launch-options", launch_off).controls(&["launch-priority"]),
    e("vrchat.main-thread", Vrchat, mark("Play VRChat"), mark("Main thread priority"), mark("The thread VRChat's world runs on."), mark("CPU thread priority")).gate(Gate::Play).needs("vrchat.launch-options", launch_off).controls(&["launch-main-thread"]),
    e("vrchat.frame-cap", Vrchat, mark("Play VRChat"), mark("Frame cap"), mark("Frames per second on the desktop. In VR, the headset sets the pace."), mark("FPS limit cap")).gate(Gate::Play).needs("vrchat.launch-options", launch_off).controls(&["launch-fps"]),
    e("vrchat.video-decoding", Vrchat, mark("Play VRChat"), mark("Video decoding on the graphics card"), mark("Videos in worlds cost the processor less."), mark("video GPU decoding hardware")).gate(Gate::Play).needs("vrchat.launch-options", launch_off).controls(&["launch-hw-video"]),
    e("vrchat.tiny-window", Vrchat, mark("Play VRChat"), mark("Tiny desktop window in VR"), mark("A 100 × 100 window on the monitor while you play in VR, so it costs almost nothing. Turn it off to show or record the game on the monitor. Desktop mode keeps its window."), mark("window monitor desktop small")).gate(Gate::Play).needs("vrchat.launch-options", launch_off).controls(&["launch-small-window"]),
    e("vrchat.mac-render", Vrchat, mark("Play VRChat"), mark("Picture detail"), mark("How many pixels VRChat draws on this Mac, per side; macOS scales the picture to the screen. Less is faster and softer. 100 % is the screen's own pixels. Applies at the next start."), mark("resolution render scale pixels sharp fast Mac")).gate(Gate::NotVrchatHere).controls(&["launch-mac-render"]),
    e("vrchat.mac-vr", Vrchat, mark("Play VRChat"), mark("VR on this Mac (experimental)"), mark("Play VRChat in a Meta Quest over a USB cable, from a second Play button on Home. It is early and can be slow, and VRChat supports neither Macs nor VR this way."), mark("VR headset Quest Mac play cable experimental")).gate(Gate::MacVr).controls(&["launch-mac-vr"]),
    e("vrchat.mac-vr-link", Vrchat, mark("Play VRChat"), mark("Connection to the headset"), mark("Wi-Fi needs no cable and no Developer Mode. A USB cable gives a steadier picture. Applies at the next start."), mark("VR headset Quest Mac Wi-Fi wireless USB cable")).gate(Gate::MacVrLink).controls(&["launch-mac-vr-link"]),
    e("vrchat.mac-vr-quality", Vrchat, mark("Play VRChat"), mark("Picture in the headset"), mark("For most worlds. Applies at the next start."), mark("VR headset Quest Mac picture quality resolution smooth balanced sharp")).gate(Gate::MacVrQuality).controls(&["launch-mac-vr-quality"]),
    e("vrchat.mac-vr-lobby", Vrchat, mark("Play VRChat"), mark("Home in the headset without VRChat"), mark("Open Orbiters VR in your headset while N4N0 runs: Home is there, and Play in VR starts VRChat from it. While this is on, this Mac keeps a network port (UDP 9950) open for paired headsets."), mark("VR headset Quest Mac Home menu start network port")).gate(Gate::MacVrLobby).controls(&["launch-mac-vr-lobby"]),
    e("vrchat.mac-vr-paired", Vrchat, mark("Play VRChat"), mark("Paired headset"), mark("Forgotten here, a headset cannot connect to this Mac over Wi-Fi any more."), mark("VR headset Quest Mac Wi-Fi pair forget")).gate(Gate::MacVrPaired).controls(&["launch-mac-vr-forget"]),
    e("vrchat.mac-vr-remove", Vrchat, mark("Play VRChat"), mark("VR parts on this Mac"), mark("Deletes what was downloaded for the headset from this Mac. VRChat and its settings stay."), mark("VR headset remove uninstall delete Mac")).gate(Gate::MacVrRemove).controls(&["launch-mac-vr-remove"]),
    e("vrchat.mac-vr-remove-app", Vrchat, mark("Play VRChat"), mark("Streaming app on the headset"), mark("Removes OXRSys from the headset that is plugged in."), mark("VR headset Quest remove uninstall app OXRSys")).gate(Gate::MacVrRemoveApp).controls(&["launch-mac-vr-remove-app"]),
    e("vrchat.perf-report", Vrchat, mark("Performance report"), mark("Performance report"), mark("If VRChat or your computer lags with N4N0, this puts together what N4N0 measured over the last hour with your computer's specifications and the settings that matter. You see it before anything is sent, and it is kept on this computer."), mark("lag slow report diagnostics")).gate(Gate::Performance).whole().controls(&[mark("Make a report"), mark("Making it…")]),
    e("vrchat.perf-hint-mute", Vrchat, mark("Performance report"), mark("Mute a performance hint"), mark("A hint of what slows VRChat or your computer down, put away for good with Don't tell me again."), mark("hint mute don't tell me again advice"))
        .gate(Gate::Performance)
        .controls(&[mark("Don't tell me again")])
        .needs("vrchat.perf-report", |s| s.perf.hint.is_none().then_some(mark("Shown while N4N0 has a performance hint for you"))),
    e("vrchat.bridge", Vrchat, mark("Experimental"), mark("VRChat bridge"), mark("Lets an agent such as Claude Code start VRChat in desktop mode, go from private instance to private instance, look around and take 3D pictures, through a service on this computer only. Your own keyboard or mouse pauses it."), mark("agent MCP automation bridge"))
        .rows(&[mark("VRChat bridge"), mark("Added by Orbiters"), mark("That did not work"), mark("Screen recording"), mark("It stays closed"), mark("Address"), mark("Token"), mark("Taking over"), mark("Make private instances"), mark("Label worlds"), mark("Publish to Orbiters"), mark("Delete its own pictures' files"), mark("Switch Orbiters' environment"), mark("Share your VRChat pictures")])
        .gate(Gate::Bridge).controls(&["vrchat-bridge", mark("Update it"), mark("Install it again"), mark("Allow screen recording"), mark("Allow once"), mark("Refuse"), "agents-may-instances", "agents-may-labels", "agents-may-publish", "agents-may-delete"]),
    e("vrchat.bridge-absent", Vrchat, mark("Experimental"), mark("VRChat bridge"), mark("An agent drives VRChat through a program of its own, installed here."), mark("agent MCP automation bridge"))
        .rows(&[mark("VRChat bridge"), mark("That did not work"), mark("It stays closed"), mark("Added before")])
        .gate(Gate::BridgeAbsent).controls(&[mark("Install"), "bridge-install-cancel", mark("Turn off")]),
    e("vrchat.network", Vrchat, mark("VRChat on your network"), mark("VRChat on your network"), mark("When it is not found by itself (some routers keep devices from finding each other)."), mark("network LAN address headset phone PC"))
        .rows(&[mark("Allow the local network"), mark("Address you typed"), mark("VRChat on a headset or a phone"), mark("VRChat on another PC"), mark("Enter its address")])
        .gate(Gate::NotVrchatHere)
        .whole().controls(&["vrchat-address", mark("Open Settings"), mark("Connect"), mark("Find it by itself"), mark("Look again"), mark("Copy")]),
    // Language & translation.
    e("language.app", Language, mark("Language"), mark("Language"), mark("Saved to your Orbiters account, and used on the website too."), mark("English French Japanese Spanish Portuguese")).controls(&["language"]),
    e("translate.on", Language, CARD_TRANSLATION, mark("Translation"), TRANSLATION_READS, mark("translate signs chat")).gate(Gate::Reading).controls(&["translate-on"]),
    e("translate.into", Language, CARD_TRANSLATION, mark("Into"), mark("The language translations are written in."), mark("target language")).gate(Gate::Reading).controls(&["translate-into"]),
    e("translate.provider", Language, CARD_TRANSLATION, mark("Translator"), mark("Who translates what is read."), mark("provider AI server LM Studio")).gate(Gate::Reading).controls(&["translate-provider"]),
    e("translate.server", Language, CARD_TRANSLATION, mark("Address"), mark("An OpenAI-compatible server on your network, such as LM Studio's."), mark("server LM Studio AI network"))
        .gate(Gate::Reading)
        // Only for the translator's "AI server" choice (an address on the network), not for "This computer".
        .needs("translate.provider", |s| (s.settings.translate.provider != orbiters_core::settings::TranslateProvider::Address).then_some(mark("Shown when Translator is “AI server”"))).controls(&["translate-server"]),
    e("translate.model", Language, CARD_TRANSLATION, mark("Model"), mark("Of those the AI server offers. Automatic picks one made for translating when there is one."), mark("model AI server LM Studio"))
        .gate(Gate::Reading)
        .needs("translate.provider", |s| {
            if s.settings.translate.provider == orbiters_core::settings::TranslateProvider::Orbiters {
                Some(mark("Not with Orbiters as the translator"))
            } else {
                s.translate.models.is_empty().then_some(mark("Shown once the AI app or server offers models"))
            }
        }).controls(&["translate-model"]),
    e("translate.orbiters-agreement", Language, CARD_TRANSLATION, mark("Translation by Orbiters"), mark("With Orbiters as the translator, the text read is sent to Orbiters: only once you agree, here, for VR and VRChat's window alike."), mark("agree agreement consent notice Orbiters translation"))
        .gate(Gate::Reading)
        .controls(&[mark("I agree")])
        .needs("translate.provider", |s| {
            let t = &s.settings.translate;
            if t.provider != orbiters_core::settings::TranslateProvider::Orbiters {
                Some(mark("Shown when Translator is “Orbiters”"))
            } else {
                t.agreed_here().then_some(mark("Already agreed to"))
            }
        }),
    e("translate.english", Language, CARD_TRANSLATION, mark("English"), mark("VRChat's menus and most names are in English."), mark("translate English text")).gate(Gate::Reading).controls(&["translate-english"]),
    e("translate.show", Language, CARD_TRANSLATION, mark("Where translations show"), mark("Over all text in view, or only what a frame in your hand aims at"), mark("translate frame hand world pane")).gate(Gate::Headset).controls(&["translate-show"]),
    e("translate.camera", Language, CARD_TRANSLATION, mark("By VRChat's camera"), mark("A Translate tile beside VRChat's camera: what its picture shows is translated on it."), mark("translate camera tile picture")).gate(Gate::Reading).controls(&["translate-camera"]),
    e("translate.mouse", Language, CARD_TRANSLATION, mark("Follow mouse turns"), mark("In VRChat on the desktop, translations also follow your mouse turns between reads. Experimental: early in a session, they can hide more often while you turn."), mark("mouse turn follow desktop")).gate(Gate::Windows).controls(&["translate-mouse"]),
    // Privacy & feedback.
    e("privacy.world-sharing", Privacy, CARD_PRIVACY, consent::WORLD_SETTING, consent::WORLD_DETAIL, mark("presence location instance private captures privacy")).controls(&["world-sharing"]),
    e("privacy.friend-codes", Privacy, CARD_PRIVACY, consent::FRIENDS_SETTING, consent::FRIENDS_DETAIL, mark("friends messages calls want to play privacy")).controls(&["friend-codes"]),
    e("privacy.world-performance", Privacy, CARD_PRIVACY, mark("Share my frame rate per world"), mark("In VR, a summary a minute: the world, your FPS, your avatar, how many people were there and the names of their avatars, never who they are, plus your graphics card, processor and headset. It shows which worlds run well on the Map explorer."), mark("FPS statistics share world Map explorer")).gate(Gate::SteamVr).controls(&["world-performance"]),
    e("privacy.steamvr-microphone", Privacy, CARD_PRIVACY, MICROPHONE, MICROPHONE_ABOUT, mark("avatar voice microphone mouth SteamVR mirror light picture"))
        .gate(Gate::SteamVr).needs("vr.avatar", needs_avatar_in_vr).controls(&["avatar-in-vr-microphone"]),
    e("privacy.usage", Privacy, CARD_PRIVACY, mark("Beta usage statistics"), mark("Counts which pages and buttons of Orbiters - N4N0 you use and which animation your avatar has on Home, in what order and when, and every few seconds how much processor, graphics card and memory the app, VRChat and the whole computer use, VRChat's frame rate in VR, and the basic hardware (processor and graphics card models, memory size, headset and its refresh rate). When you are signed in, it is linked to your Orbiters account and deleted with it, after 25 months at the latest. Only the Orbiters team sees it, to make the app easier and lighter; it is never shared publicly. Never what you type or say, pictures, links, worlds or people. Turned off, nothing more is counted and what was waiting to be sent is deleted."), mark("telemetry analytics statistics data tracking")).controls(&["usage-statistics"]),
    e("privacy.diagnostics", Privacy, CARD_PRIVACY, consent::ERRORS_SETTING, consent::ERRORS_DETAIL, mark("diagnostics errors crash bug report logs")).controls(&["diagnostics-reports"]),
    e("privacy.sent", Privacy, CARD_PRIVACY, mark("Everything that is sent"), mark("Messages and shared 3D views also send codes of your VRChat friends, so that you can find each other. The whole list is on N4N0's GitHub page."), mark("privacy data network requests friends list README")).controls(&[mark("See the list")]),
    e("privacy.mismatch", Privacy, mark("Beta feedback"), mark("Menu mismatch buttons"), mark("Shows four buttons, always in view: \"Menu should be off\", \"Wheel should be on\", \"Quick menu should be on\" and \"Wrong menu showing\", in VR on your watch's wrist, on the desktop in the bottom left corner of VRChat's window. Press one when N4N0's menus do not match VRChat's: \"Menu should be off\" also puts N4N0's away at once, and \"Wrong menu showing\" shows the other menu's. Each press keeps a report on this computer: the controller buttons and keys used for the menus and what N4N0 decided in the 30 seconds before, and VRChat's log lines about menus and worlds. Never what you type or say, nor anyone's name. Turned off, nothing is recorded."), mark("bug report feedback beta")).gate(Gate::Mismatch).controls(&["mismatch-buttons"]),
    e("privacy.mismatch-picture", Privacy, mark("Beta feedback"), mark("Add a picture of the game"), mark("A small, blurred picture of what VRChat showed at the press goes with the report: the best clue of what its menus did, but it is a picture of your game, and can show the world and the people in it."), mark("screenshot picture report")).gate(Gate::Mismatch).controls(&["mismatch-picture"]),
    e("privacy.feedback", Privacy, CARD_FEEDBACK, mark("Tell the Orbiters team"), mark("An idea, a problem with the app, or anything else you want to say"), mark("feedback bug report idea suggestion contact support")),
    // App & updates.
    e("app.reduce-motion", App, mark("Interface"), mark("Reduce motion"), mark("Calmer transitions and a still background."), mark("animations accessibility calm")).controls(&["reduce-motion"]),
    e("app.close-minimized", App, mark("Interface"), crate::window_rest::SETTING, crate::window_rest::SETTING_HINT, mark("tray memory minimized close")).gate(Gate::Tray).controls(&["close-minimized-window"]),
    e("app.window-gpu", App, mark("Interface"), mark("Window graphics"), mark("The graphics card draws the window for less than it costs to copy it there from the integrated GPU."), mark("GPU graphics card integrated window")).gate(Gate::GpuChoice).controls(&["window-gpu"]),
    e("app.view-gpu", App, mark("Interface"), mark("3D view on the integrated GPU"), mark("The 3D view's splats draw on the integrated GPU and only their pictures reach the graphics card: orbiting costs a game little, at about half the frame rate."), mark("GPU integrated splats 3D view")).gate(Gate::GpuSplit).controls(&["view-gpu"]),
    e("app.start-windows", App, mark("Start"), mark("Start with Windows"), mark("Waits in the tray, ready when VRChat starts."), mark("startup boot login autostart tray")).rows(&[mark("Start with Windows"), mark("Start at login")]).gate(Gate::Autostart).controls(&["start-windows"]),
    e("app.start-steamvr", App, mark("Start"), mark("Start with SteamVR"), mark("Opens when SteamVR starts, in its dashboard (SteamVR lists it with its startup overlay apps)."), mark("startup autostart SteamVR overlay")).gate(Gate::SteamVr).controls(&["start-steamvr"]),
    // Batch 1216: the favourite headset and the programs that start with VRChat (Home's row under the Play buttons).
    e("app.vr-headset", App, mark("Start"), mark("Favourite headset"), mark("Play in VR starts SteamVR on this headset when it is connected, else on the one that is."), mark("headset Index Quest Pico Virtual Desktop SteamVR driver favourite")).rows(&[mark("No headset seen yet")]).gate(Gate::SteamVr),
    e("app.vr-tools", App, mark("Start"), mark("Programs that start with VRChat"), TOOLS_ABOUT, mark("VRCFaceTracking face tracking tools programs startup overlay apps")).gate(Gate::Tools).controls(&[mark("Add a program")]),
    e("app.about", App, mark("About"), mark("About"), mark("Copyright © 2026 Enzo DUTRA / blackorbit. Free to use; see the licence for what is allowed."), mark("version licence worker log quit")).whole(),
    e("app.updates", App, mark("About"), mark("Updates"), mark("Orbiters - N4N0 looks for a newer version shortly after it starts, then every few hours."), mark("update version upgrade new release restart")).controls(&[mark("Restart now"), mark("Not after all"), mark("Restart when done"), mark("Restart to update"), mark("Look now")]),
    e("app.uninstall", App, mark("About"), super::uninstall_offer::TITLE, super::uninstall_offer::ABOUT, mark("uninstall remove delete data clean")).controls(&[super::uninstall_offer::BUTTON]),
    e("app.development", App, mark("About"), mark("Development environment"), mark("For testing development builds: the Orbiters server running on this computer instead of orbiters.cc, with its own account and updates."), mark("dev server testing builds")).controls(&["development"]),
    e("app.every_nightly", App, mark("About"), mark("Get every nightly"), mark("Pre-release testing: each nightly as soon as it is published, also those not yet offered to everyone."), mark("nightly pre-release testing newest updates"))
        .needs("app.updates", every_nightly_unmet)
        .controls(&["every-nightly"]),
    e("app.log", App, mark("Log"), mark("Log"), mark("Every notice, warning and error N4N0 showed, kept here"), mark("notices errors warnings history messages")).whole(),
    e("app.error-log", App, mark("Log"), mark("Error log"), mark("When and where something went wrong inside the app, with its error codes. No names, no messages, no sign-in details. It stays on this computer, two weeks at most."), mark("diagnostics errors problems support folder copy")),
];

/// What the settings of what is around VRChat's menus need: N4N0 around that menu, or around either.
fn no_wheel(s: &crate::state::Snapshot) -> Option<&'static str> {
    (!s.settings.orbit.around_wheel()).then_some(mark("Shown when Around VRChat's wheel is on"))
}
fn no_quick_menu(s: &crate::state::Snapshot) -> Option<&'static str> {
    (!s.settings.orbit.around_quick_menu()).then_some(mark("Shown when Around the Quick Menu is on"))
}
fn nothing_around(s: &crate::state::Snapshot) -> Option<&'static str> {
    (!s.settings.orbit.any()).then_some(mark("Shown when N4N0 is around VRChat's wheel or its Quick Menu"))
}
pub const WHEEL_LEFT: &str = mark("N4N0's tools around the Action Menu you open with your left hand in VR. Off, VRChat's Action Menu opens there as usual, without them.");
pub const WHEEL_RIGHT: &str = mark("N4N0's tools around the Action Menu you open with your right hand in VR. Off, VRChat's Action Menu opens there as usual, without them.");
pub const WHEEL_PICK: &str = mark("VRChat holds the mouse while its wheel is open, and a click presses its own slice. A tool lit past the wheel's edge opens with one notch of the scroll wheel, or when you rest on it; back inside the edge, nothing does.");
pub const WHEEL_HOLD: &str = mark("How long VRChat's menu button is held for its Action Menu (the wheel) rather than its Quick Menu. VRChat publishes no figure: if the wheel's tiles show when VRChat opened its Quick Menu, raise it; the other way round, lower it.");
pub const WHEEL_REST: &str = mark("A ring round the pointer closes meanwhile. Any movement starts it again.");
pub const MOUSE_AND_CAMERA: &str = mark("Home's Play asks the engine that runs VRChat to leave you the mouse in its Quick Menu, so that Orbiters' parts need no key, and to show Orbiters its stream camera's picture. Only on this Mac: nothing is sent to the game. Off, VRChat starts without either, and Left Option points. It takes effect the next time VRChat starts.");
pub const KEEP_LOOKS: &str = mark("To find out why Orbiters' parts do not come around VRChat's menus. After Esc or R with no menu found, VRChat's picture at that moment stays on this Mac, in the folder of Orbiters' logs, the newest 12 of them. Nothing is sent. Off by default.");

/// "Shown with Performance launch options on", for the launch options under that switch.
const LAUNCH_ON: &str = mark("Shown when Performance launch options is on");
fn launch_off(s: &crate::state::Snapshot) -> Option<&'static str> {
    (!s.settings.launch.performance).then_some(LAUNCH_ON)
}

/// Rows Settings draws that are no setting: what is so right now, said where it matters. Not searched; a test fails on a
/// row that is neither a setting's nor one of these. (Card's English title, row's English label.)
#[cfg_attr(not(test), allow(dead_code))]
pub static STATUS_ROWS: &[(&str, &str)] = &[
    (CARD_AROUND, mark("The camera's tiles, right now")),
    (CARD_AROUND, mark("Right now")),
    (CARD_HEADSET, mark("Fast walk's lesser mode")),
    (mark("Experimental"), mark("It stays closed")),
    (mark("Experimental"), mark("Taking over")),
    // Parts of the app Windows would not start (production 12-14, os 4551): said under Updates while it is so.
    (mark("About"), mark("Blocked by Windows")),
];

/// Controls that change no setting: one-off actions, tests and steps of a sign-in, by card (`*`: any) and key (a
/// trailing `*` matches the rest). A test fails on a control that is neither a setting's nor one of these.
#[cfg_attr(not(test), allow(dead_code))]
pub static ACTIONS: &[(&str, &str)] = &[
    // Testing a microphone, wherever one is chosen.
    ("*", mark("Test microphone")),
    ("*", mark("Stop test")),
    // Showing more of a list, in the page's one scroll.
    ("*", "Show more (*"),
    // What macOS must allow before the panels around VRChat's menus can work.
    (CARD_AROUND, mark("Allow screen recording")),
    (CARD_AROUND, mark("Allow Input Monitoring")),
    // Signing in to VRChat: the form's steps and what follows a failure.
    (mark("VRChat account"), mark("Sign in to VRChat")),
    (mark("VRChat account"), mark("Signing in…")),
    (mark("VRChat account"), mark("Sign in with a QR code")),
    (mark("VRChat account"), mark("Get a new QR code")),
    (mark("VRChat account"), mark("Use password instead")),
    (mark("VRChat account"), mark("Try again")),
    // My devices actions.
    (mark("My devices"), mark("Save")),
    (mark("My devices"), mark("Try again")),
    (mark("My devices"), mark("Cancel")),
    (mark("My devices"), super::settings_devices::STOP_SHARING),
    (mark("My devices"), super::settings_devices::STOP_THROUGH),
    (mark("My devices"), super::settings_devices::SHARE_AGAIN),
    (mark("My devices"), mark("Remove")),
    (mark("My devices"), mark("Remove it")),
    (mark("My devices"), mark("Leave")),
    (mark("My devices"), mark("Leave now")),
    (mark("My devices"), mark("It was me")),
    (mark("My devices"), mark("This was not me")),
    (mark("My devices"), mark("Start again on this device")),
    (mark("My devices"), mark("Start again here")),
    (mark("VRChat account"), mark("Sign out")),
    (mark("VRChat account"), mark("Signing out…")),
    (mark("VRChat account"), "vrchat-factor-method"),
    (mark("VRChat account"), mark("Verify and sign in")),
    (mark("VRChat account"), mark("Verifying…")),
    (mark("VRChat account"), mark("Cancel")),
    (mark("VRChat account"), mark("Retry the saved session")),
    (mark("VRChat account"), mark("Remove the saved session")),
    // The FPS booster's guide and its tests: each a step to take now, not a choice kept.
    (mark("FPS booster"), mark("Details")),
    (mark("FPS booster"), mark("Hide details")),
    (mark("FPS booster"), mark("Done")),
    (mark("FPS booster"), mark("Previous")),
    (mark("FPS booster"), mark("Next")),
    (mark("FPS booster"), mark("I've put them back")),
    (mark("FPS booster"), mark("Test sharpness anyway")),
    (mark("FPS booster"), mark("Test efficiency mode for programs")),
    (mark("FPS booster"), mark("Test 3D pictures waiting")),
    (mark("FPS booster"), mark("Put everything back")),
    (mark("FPS booster"), mark("Open the log folder")),
    (mark("FPS booster"), mark("Hold a test change")),
    (mark("FPS booster"), mark("Let go of the test change")),
    (mark("FPS booster"), mark("Simulate crash")),
    (mark("FPS booster"), mark("Start a test load")),
    (mark("FPS booster"), mark("Stop the test load")),
    (mark("FPS booster"), mark("Write a test report")),
    // The performance report made: sent, its file shown, closed.
    (mark("Performance report"), mark("Send to Orbiters")),
    (mark("Performance report"), mark("Send again")),
    (mark("Performance report"), mark("Sending…")),
    (mark("Performance report"), mark("Sent: thank you")),
    (mark("Performance report"), mark("Show the file")),
    (mark("Performance report"), mark("Close")),
    // Beta feedback's reports: sent, their folder shown, deleted.
    (mark("Beta feedback"), mark("Send reports")),
    (mark("Beta feedback"), mark("Sending…")),
    (mark("Beta feedback"), mark("Open folder")),
    (mark("Beta feedback"), mark("Delete all")),
    // The page that tells the Orbiters team, on a kind.
    (CARD_FEEDBACK, mark("Report a problem")),
    (CARD_FEEDBACK, mark("Send an idea")),
    // A held parameter let go (its row is named by the parameter).
    ("N4N0", mark("Let go")),
    // N4N0's menu asked to find VRChat's OSC again.
    (mark("N4N0's menu"), mark("Reconnect")),
    // The add-on: pausing it, its agents' registrations, copying its address and token, a new token.
    (mark("Experimental"), mark("Pause")),
    (mark("Experimental"), mark("Resume")),
    (mark("Experimental"), mark("Stop: take back control")),
    (mark("Experimental"), mark("Remove")),
    (mark("Experimental"), mark("Working…")),
    (mark("Experimental"), mark("Update")),
    (mark("Experimental"), "Add to *"),
    (mark("Experimental"), mark("Copy")),
    (mark("Experimental"), mark("Copied")),
    (mark("Experimental"), mark("New token")),
    // Keys that can never be read: reset from the card that says it stays closed.
    (mark("Experimental"), mark("Reset the token")),
    // About: the worker's log shown, quitting.
    (mark("About"), mark("Worker log")),
    (mark("About"), mark("Quit")),
    // The logs: the notices, the local diagnostics folder, and its latest errors.
    (mark("Log"), mark("Show the file")),
    (mark("Log"), mark("Copy all")),
    (mark("Log"), mark("Open the log folder")),
    (mark("Log"), mark("Copy the last errors")),
    // Database backup: a backup of the list shown in its folder.
    (mark("Database backup"), mark("Show")),
];

/// Whether `key` in `card` is one of [`ACTIONS`].
#[cfg_attr(not(test), allow(dead_code))]
pub fn is_action(card: &str, key: &str) -> bool {
    ACTIONS.iter().any(|(c, k)| (*c == "*" || *c == card) && k.strip_suffix('*').map_or(*k == key, |start| key.starts_with(start)))
}

/// Whether the row `label` (English) in `card` is one of [`STATUS_ROWS`].
#[cfg_attr(not(test), allow(dead_code))]
pub fn is_status_row(card: &str, label: &str) -> bool {
    STATUS_ROWS.iter().any(|(c, l)| *c == card && *l == label)
}

/// What a control drawn in Settings is for: the setting it belongs to, or why it belongs to none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(test), allow(dead_code))]
pub enum Claim {
    Setting(&'static str),
    Action,
    /// Neither: a control no setting claims (a test fails on it).
    Nobody,
}

/// Who claims the control `key` of `card` in `group`: the setting that names it, else an action. Where it is drawn says
/// nothing: a control put inside another setting's row is nobody's until an entry names it.
#[cfg_attr(not(test), allow(dead_code))]
pub fn claim(group: Group, card: &str, key: &str) -> Claim {
    if let Some(e) = ENTRIES.iter().find(|e| e.group == group && e.card == card && e.controls.contains(&key)) {
        return Claim::Setting(e.id);
    }
    if is_action(card, key) {
        return Claim::Action;
    }
    Claim::Nobody
}

/// The entry with this id.
pub fn entry(id: &str) -> Option<&'static Entry> {
    ENTRIES.iter().find(|e| e.id == id)
}

/// The entries of a sub-tab that can show here.
pub fn of_group(group: Group, open: &Open) -> impl Iterator<Item = &'static Entry> + '_ {
    ENTRIES.iter().filter(move |e| e.group == group && open.lets(e.gate))
}

/// The sub-tabs that have something to show here.
pub fn groups(open: &Open) -> Vec<Group> {
    Group::ALL.into_iter().filter(|g| of_group(*g, open).next().is_some()).collect()
}

/// The words of a search: folded, each once, at most eight (as the website's).
pub fn words(query: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in orbiters_core::search::fold(query).split_whitespace() {
        if !out.iter().any(|o| o == w) {
            out.push(w.to_owned());
        }
        if out.len() == 8 {
            break;
        }
    }
    out
}

/// A search result: the entry, how well it matched, and whether a word was found only in its keywords.
#[derive(Clone, Copy, Debug)]
pub struct Found {
    pub entry: &'static Entry,
    pub score: u32,
    pub by_keyword: bool,
}

/// Every entry that matches all the words of `query`, best first (the website's `searchAdminSettings`).
pub fn search(query: &str, open: &Open) -> Vec<Found> {
    let words = words(query);
    if words.is_empty() {
        return Vec::new();
    }
    let fold = orbiters_core::search::fold;
    let english_too = orbiters_i18n::language() != orbiters_i18n::Language::En;
    let mut found: Vec<Found> = ENTRIES
        .iter()
        .filter(|e| open.lets(e.gate))
        .filter_map(|e| {
            let title = fold(e.shown(e.title));
            let place = format!("{} {}", fold(e.group.title()), fold(e.shown_card()));
            let about = fold(tr(e.about));
            let keywords = if e.keywords.is_empty() { String::new() } else { fold(tr(e.keywords)) };
            let english = if english_too { fold(&format!("{} {} {} {} {}", e.title, e.card, e.group.english(), e.about, e.keywords)) } else { String::new() };
            let mut score = 0u32;
            let mut by_keyword = false;
            for w in &words {
                let w = w.as_str();
                let seen = title.contains(w) || place.contains(w) || about.contains(w);
                if !seen && !keywords.contains(w) && !english.contains(w) {
                    return None;
                }
                by_keyword |= !seen;
                score += if title == w {
                    100
                } else if title.starts_with(w) {
                    35
                } else if title.split(' ').any(|t| t.starts_with(w)) {
                    25
                } else if title.contains(w) {
                    20
                } else {
                    0
                };
                score += if place.contains(w) { 8 } else { 0 } + if about.contains(w) { 4 } else { 0 } + if keywords.contains(w) { 3 } else { 0 } + u32::from(english.contains(w));
            }
            Some(Found { entry: e, score, by_keyword })
        })
        .collect();
    found.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.entry.shown(a.entry.title).cmp(b.entry.shown(b.entry.title))));
    found
}

impl Entry {
    /// Its card's title in the language now.
    pub fn shown_card(&self) -> &'static str {
        tr(self.card)
    }
}

/// The parts of `text` the words of a search are in, as byte ranges (the website's `highlightParts`): each character
/// is folded alone, so the marks land on the text as written, accents and all.
pub fn marks(text: &str, words: &[String]) -> Vec<std::ops::Range<usize>> {
    let mut folded = String::new();
    // For each byte of `folded`, the character of `text` it came from.
    let mut from: Vec<std::ops::Range<usize>> = Vec::new();
    for (at, c) in text.char_indices() {
        let mut buf = [0u8; 4];
        let one = orbiters_core::search::fold(c.encode_utf8(&mut buf));
        let one = if one.is_empty() && c.is_whitespace() { " ".to_owned() } else { one };
        for _ in 0..one.len() {
            from.push(at..at + c.len_utf8());
        }
        folded.push_str(&one);
    }
    let mut ranges: Vec<std::ops::Range<usize>> = Vec::new();
    for w in words {
        let mut start = 0;
        while let Some(i) = folded[start..].find(w.as_str()) {
            let i = start + i;
            let end = i + w.len();
            ranges.push(from[i].start..from[end - 1].end);
            start = end;
        }
    }
    ranges.sort_by_key(|r| r.start);
    let mut merged: Vec<std::ops::Range<usize>> = Vec::new();
    for r in ranges {
        match merged.last_mut() {
            Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
            _ => merged.push(r),
        }
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_i18n::{in_language, Language};

    fn ids(query: &str) -> Vec<&'static str> {
        search(query, &Open::ALL).iter().map(|f| f.entry.id).collect()
    }

    #[test]
    fn every_id_is_once_and_every_group_has_entries() {
        let mut seen = std::collections::BTreeSet::new();
        for e in ENTRIES {
            assert!(seen.insert(e.id), "{} twice", e.id);
            assert!(e.id.starts_with(e.group.id()) || e.id.starts_with("storage.") || e.id.starts_with("translate."), "{} is not named after its group {:?}", e.id, e.group);
            assert!(!e.row_keys().is_empty() || e.whole, "{} has no row", e.id);
        }
        for g in Group::ALL {
            assert!(of_group(g, &Open::ALL).next().is_some(), "{g:?} is empty");
            assert_eq!(Group::of_id(g.id()), Some(g));
        }
    }

    #[test]
    fn a_title_that_starts_with_the_word_comes_first() {
        let found = ids("wake");
        assert_eq!(found.first(), Some(&"voice.wake"), "{found:?}");
        assert!(found.contains(&"n4n0.menu-wake"), "its description says wake word: {found:?}");
        assert_eq!(ids("storage limit").first(), Some(&"storage.limit"));
        assert!(ids("").is_empty() && ids("   ").is_empty());
        assert!(ids("zzzz nothing like it").is_empty());
    }

    #[test]
    fn every_word_must_match_somewhere() {
        // "microphone" alone finds several; with "wake" only what has both.
        let all = ids("microphone");
        let both = ids("microphone ears");
        assert!(!both.is_empty() && both.iter().all(|id| all.contains(id)));
        assert!(ids("ears").len() > both.len());
        if HERE.steam_vr && HERE.video_recording {
            assert!(all.len() > 2);
        }
        assert!(both.iter().all(|id| id.starts_with("voice.")), "{both:?}");
    }

    /// The notice of the statistics leads to their switch, wherever the app runs (a Mac too).
    #[test]
    fn the_statistics_switch_is_everywhere() {
        assert_eq!(ENTRIES.iter().find(|e| e.id == "privacy.usage").unwrap().gate, Gate::Always);
    }

    #[test]
    fn keywords_and_the_group_find_a_setting_too() {
        // "telemetry" is in no title nor description: a keyword.
        let found = search("telemetry", &Open::ALL);
        assert_eq!(found.first().map(|f| f.entry.id), Some("privacy.usage"));
        assert!(found[0].by_keyword);
        // The sub-tab's name.
        assert!(ids("overlay").contains(&"vr.wheel"));
    }

    #[test]
    fn case_and_accents_do_not_matter_in_any_language() {
        in_language(Language::Fr, || {
            // "Réduire les animations" (Reduce motion), typed without accents and in capitals.
            let fr = tr("Reduce motion");
            assert_ne!(fr, "Reduce motion", "French has it");
            let typed: String = orbiters_core::search::fold(fr).to_uppercase();
            assert!(ids(&typed).contains(&"app.reduce-motion"), "{typed}: {:?}", ids(&typed));
            // A French synonym, with and without its accent.
            assert!(ids("démarrage").contains(&"app.start-windows"), "{:?}", ids("démarrage"));
            assert!(ids("demarrage").contains(&"app.start-windows"));
            // The English name still finds it.
            assert!(ids("reduce motion").contains(&"app.reduce-motion"));
        });
        in_language(Language::Ja, || {
            let ja = tr("Wake word");
            assert_ne!(ja, "Wake word");
            assert_eq!(ids(ja).first(), Some(&"voice.wake"), "{ja}");
            // Katakana and hiragana are one.
            assert!(ids("マイク").iter().any(|id| id.starts_with("voice.")), "{:?}", ids("マイク"));
        });
        for language in [Language::Es, Language::PtBr] {
            in_language(language, || {
                let title = tr("Storage limit");
                assert_ne!(title, "Storage limit", "{language:?}");
                assert!(ids(&title.to_lowercase()).contains(&"storage.limit"), "{language:?}: {title}");
            });
        }
    }

    /// The furry English renames things (Friends are Frens there): its words and the plain English ones both find a setting.
    #[test]
    fn what_plain_english_finds_the_furry_english_finds_too() {
        let plain: Vec<(&str, Vec<&str>)> = ["friends", "history", "save", "pictures", "language"].into_iter().map(|w| (w, in_language(Language::En, || ids(w)))).collect();
        in_language(Language::EnFurry, || {
            for (word, found) in &plain {
                let here = ids(word);
                assert!(!found.is_empty() && found.iter().all(|id| here.contains(id)), "{word}: {found:?}, here {here:?}");
            }
            for word in ["frens", "stash", "pawprint", "snaps", "lingo"] {
                assert!(!ids(word).is_empty(), "{word} finds nothing");
            }
        });
    }

    #[test]
    fn marks_land_on_the_text_as_written() {
        let w = words("demarrage");
        let text = "Démarrage et fenêtre";
        let m = marks(text, &w);
        assert_eq!(m.len(), 1);
        assert_eq!(&text[m[0].clone()], "Démarrage");
        let m = marks("Wake word, Wake", &words("wake"));
        assert_eq!(m.len(), 2);
        assert!(marks("abc", &words("zz")).is_empty());
    }

    /// Titles, rows and descriptions are held to orbiters-i18n's coverage test (some stay as they are in a language,
    /// as product names do); the words added for the search are each language's own.
    #[test]
    fn every_entry_is_translated() {
        for language in Language::TRANSLATED {
            in_language(language, || {
                for e in ENTRIES.iter().filter(|e| !e.keywords.is_empty()) {
                    assert_ne!(tr(e.keywords), e.keywords, "{language:?}: {} has no keywords of its own", e.id);
                }
                for g in Group::ALL {
                    // "Overlay & VR" is German as it stands.
                    assert!(g.title() != g.english() || (language == Language::De && g.english() == "Overlay & VR"), "{language:?}: {g:?}");
                }
            });
        }
    }
}

/// The page over VRChat's Quick Menu told on the hand's controller (batch 1237).
pub const PAGES_ON_HAND: &str = mark("Smoother pages on the hand");
pub const PAGES_ON_HAND_WHY: &str = mark("The page over VRChat's Quick Menu moves at your headset's own rate; it can slide a little against VRChat's menu.");
/// The page's size (All tools and the other pages around VRChat's menus), batch 1202 round 3.
pub const PAGE_SIZE_VR: &str = mark("Size of All tools in VR");
pub const PAGE_SIZE_VR_WHY: &str = mark("All tools and the other pages beside VRChat's menu, larger or smaller. The side tiles move to stay beside them.");
pub const PAGE_SIZE_DESKTOP: &str = mark("Size of All tools on the desktop");
/// How the window and the pages around VRChat's menus are drawn: Optimized, Normal, or Best look.
pub const RENDERING: &str = mark("Rendering of these pages");
pub const RENDERING_WHY: &str = mark("Optimized is as sharp and as smooth as Normal, and takes the least memory and graphics power: a plain background, no blur, no shadows. Normal keeps the standard look. Best look plays the background, a video of yours too, and frosts the bars.");
pub const PAGE_SIZE_DESKTOP_WHY: &str = mark("Over VRChat's window: smaller leaves more of the game in view. It never covers the Quick Menu's side tiles.");

#[cfg(all(test, target_os = "macos"))]
#[test]
fn a_shared_camera_does_not_add_settings_for_the_absent_performance_card() {
    let card = ENTRIES.iter().filter(|e| e.group == Group::Capture && e.card == "Performance");
    assert_eq!(card.clone().count(), 6);
    for entry in card {
        assert_ne!(entry.gate, Gate::Camera, "{} must stay absent even with camera sharing", entry.id);
        assert!(!Open::ALL.lets(entry.gate), "{}", entry.id);
    }
}
