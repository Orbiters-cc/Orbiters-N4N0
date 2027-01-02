//! User settings, stored as JSON in the config folder. Unknown fields are kept out, missing ones defaulted.

use crate::locks::*;
use crate::contracts::manifest::{CaptureMode, StorageQuality};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The FPS booster's slider, at Off until a person moves it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BoosterSettings {
    pub level: orbiters_booster::Level,
    /// Moving to Avatars asks once what that does to how other people look.
    pub avatars_told: bool,
}

/// What Home's Quick clean cleans (batch 1201 C round 6): the rows ticked (by their ids), and of the 3D captures' recordings only
/// The notification sounds (batch 1201 C round 8): a master switch, their volume (0 … 1) and a switch for each — a request or
/// invite sent, a message received, a boop received, any other notification received.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SoundSettings {
    pub on: bool,
    pub volume: f32,
    pub sent: bool,
    pub message: bool,
    pub boop: bool,
    pub other: bool,
    pub group_photo: bool,
    pub want_to_play: bool,
}

impl Default for SoundSettings {
    fn default() -> Self {
        Self { on: true, volume: 0.8, sent: true, message: true, boop: true, other: true, group_photo: true, want_to_play: true }
    }
}

/// those of captures older than `age_days` (0: any age).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickCleanChoice {
    #[serde(default)]
    pub ticked: Vec<String>,
    #[serde(default)]
    pub age_days: u32,
}

/// One switch for each of the other VRChat tools ([`crate::other_tools`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OtherToolsSettings {
    pub vrcx: bool,
    pub vrcx0: bool,
    pub vrcnext: bool,
    /// When each was turned on (Unix milliseconds): one moment for every VRChat account.
    pub vrcx_since: i64,
    pub vrcx0_since: i64,
    pub vrcnext_since: i64,
    pub vrcx0nanashi: bool,
    pub vrcx0nanashi_since: i64,
}

impl OtherToolsSettings {
    pub fn of(&self, tool: crate::other_tools::Tool) -> bool {
        use crate::other_tools::Tool;
        match tool {
            Tool::Vrcx => self.vrcx,
            Tool::Vrcx0 => self.vrcx0,
            Tool::Vrcnext => self.vrcnext,
            Tool::Vrcx0Nanashi => self.vrcx0nanashi,
            _ => false,
        }
    }

    /// Turns `tool` on or off at `now` (Unix milliseconds); one that is on already stays on since when it was.
    pub fn set(&mut self, tool: crate::other_tools::Tool, on: bool, now: i64) {
        use crate::other_tools::Tool;
        let (switch, since) = match tool {
            Tool::Vrcx => (&mut self.vrcx, &mut self.vrcx_since),
            Tool::Vrcx0 => (&mut self.vrcx0, &mut self.vrcx0_since),
            Tool::Vrcnext => (&mut self.vrcnext, &mut self.vrcnext_since),
            Tool::Vrcx0Nanashi => (&mut self.vrcx0nanashi, &mut self.vrcx0nanashi_since),
            _ => return,
        };
        if !on || !*switch || *since <= 0 {
            *since = if on { now } else { 0 };
        }
        *switch = on;
    }

    /// Since when `tool` is on (0: it is off, or nobody said when).
    pub fn since(&self, tool: crate::other_tools::Tool) -> i64 {
        use crate::other_tools::Tool;
        match tool {
            _ if !self.of(tool) => 0,
            Tool::Vrcx => self.vrcx_since,
            Tool::Vrcx0 => self.vrcx0_since,
            Tool::Vrcnext => self.vrcnext_since,
            Tool::Vrcx0Nanashi => self.vrcx0nanashi_since,
            _ => 0,
        }
    }

    pub fn any(&self) -> bool {
        crate::other_tools::TOOLS.iter().any(|t| self.of(*t))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub sessions_dir: PathBuf,
    pub raw_captures_dir: PathBuf,
    pub capture_mode: CaptureMode,
    pub storage_quality: StorageQuality,
    /// Spout sender to read; empty means "VRChat if present, else the active sender".
    pub spout_sender: String,
    pub keyframes: KeyframeSettings,
    /// Disk space (GB) the session library may use; capture stops when it is reached. 0 = unlimited.
    pub storage_limit_gb: f64,
    /// Disk space (MB) VRChat's pictures of an account may take on this computer (`vrchat_store`).
    pub vrchat_pictures_mb: u32,
    pub osc: OscSettings,
    pub performance: PerformanceSettings,
    /// Start a new session automatically when VRChat changes world while recording.
    pub split_on_world_change: bool,
    /// Reduce motion in the interface.
    pub reduce_motion: bool,
    /// How the app looks: colours, font, background.
    pub appearance: crate::appearance::AppearanceSettings,
    /// The window minimised for long while VRChat runs closes to the tray to give its memory back, after a countdown
    /// with Keep open (Enzo's decision of 2026-11-19): on unless turned off in Settings.
    pub close_minimized_window: bool,
    /// Show Orbiters in SteamVR's dashboard while SteamVR runs.
    pub steamvr_overlay: bool,
    /// The avatar selected is worn in SteamVR until VRChat has the person in an instance (batch 1264). On unless turned off (batch 1311).
    pub avatar_in_vr: bool,
    /// What that is by default where these settings were saved: a file without it is from when it was off for everybody ([`earlier_avatar_in_vr`]).
    pub avatar_in_vr_default: bool,
    /// Its mouth follows the microphone, and its face what a headset sees of the person's (batch 1291). On, for whoever wears it.
    pub avatar_in_vr_speaks: bool,
    pub avatar_in_vr_face: bool,
    /// New Year's Day: turned off, or an owner's before its date.
    pub new_year: crate::new_year::NewYearSettings,
    /// N4N0, the Orbiters companion on the avatar.
    pub n4n0: N4n0Settings,
    /// Share VRChat's frame rate in each world with Orbiters, a summary a minute (contracts `Docs/world-performance.md`).
    pub world_performance: bool,
    /// Orbiters hears where the person is in VRChat, as hashes, so that private captures appear inside it (`controller/presence.rs`). On until
    /// turned off, and nothing goes before the notice about it was seen: [`Settings::world_sharing_on`].
    pub world_sharing: bool,
    pub consent: ConsentSettings,
    /// Walk boost: the play space moves along with the movement stick, so walking in VRChat goes faster.
    pub walk_boost: WalkBoostSettings,
    /// The FPS booster's slider: remembered, and acting only while VRChat has the scene.
    pub booster: BoosterSettings,
    /// How long a 3D picture's camera flight lasts (more seconds, more of the place seen).
    pub photo_3d: Photo3dLength,
    /// What a 3D picture is of, the last one chosen: what N4N0's menu and the Action Menu take, which have one button.
    pub photo_3d_mode: PictureMode,
    /// Seconds before a 3D picture taken from N4N0's menu starts (0: at once).
    pub photo_3d_timer: u32,
    /// Where reconstructions train while VRChat runs.
    pub reconstruct_while_playing: WhilePlaying,
    /// Finished 3D captures train further while nobody uses this computer, and are replaced only by a better result.
    pub improve_while_away: bool,
    /// The GPU the window draws on.
    pub window_gpu: WindowGpu,
    /// When the window's 3D view draws on the integrated GPU instead of the window's.
    pub view_gpu: ViewGpu,
    /// Starting with SteamVR (starting with Windows is the person's registry, read where it is shown).
    pub startup: StartupSettings,
    /// Orbiters' development environment instead of orbiters.cc: the server a developer runs on this computer, its
    /// account and its update feed (development builds of Orbiters - N4N0).
    pub development: bool,
    /// The update channel the person chose in Settings › About (`nightly` or `stable`); `None`: the setup's choice, else
    /// the channel the feed names for installs that chose none (`orbiters_update::channels`).
    pub update_channel: Option<String>,
    /// On the nightly channel: every nightly as soon as it is published (`?newest=1` of the feed), also while the
    /// website holds other installs on an older one (Admin → N4N0, "Nightly offered to users"). Pre-release testing.
    pub every_nightly: bool,
    /// SteamVR's tracking smoothed by Orbiters - N4N0's driver (its Tracking page).
    pub tracking: TrackingSettings,
    /// VR settings (batch 1233): the space drag, and the trackers kept lined up with the headset.
    pub vr_space: VrSpaceSettings,
    /// While recording, N4N0's camera rig (contracts' `Docs/rig-frames.md`) turns on for a moment this often, wherever
    /// the camera stands that it has not looked all around from yet: six more views around it (left, front, right,
    /// back, up, down) for the reconstruction.
    pub rig_views: RigViews,
    /// Where the SteamVR overlay shows what a recording has covered so far (the Capture page's camera path).
    pub coverage_overlay: CoverageOverlay,
    /// The floating Orbiters panel in the play space (the SteamVR tab's interface without SteamVR's dashboard, so
    /// VRChat keeps the controllers) and the watch on a wrist that opens N4N0's menu.
    pub floating: FloatingSettings,
    /// Explorer points (REQUEST13): the notice in a world with no public 3D picture yet, and whether sharing publicly
    /// from beside the camera was confirmed once.
    pub explorer: ExplorerSettings,
    /// The language: the last the account gave or the person picked (a website tag: `ja`, `pt-BR`); `None`, this computer's.
    pub language: Option<String>,
    /// That pick has yet to reach the account.
    pub language_unsent: bool,
    /// How the Orbiters menu appears in VRChat: around VRChat's own menus, or one of the older ways.
    pub orbit: OrbitSettings,
    /// Experimental, VRC+: recordings also read VRChat's camera dolly's other streams (Spout `VRCSender2` to
    /// `VRCSender4`), and a 3D picture flies four cameras with the dolly (multi-stream) instead of moving the camera
    /// alone. The person sets the dolly's Streaming to Multi once in VRChat.
    pub dolly_streams: bool,
    /// How Photos & captures lays its pictures out (Rows unless chosen otherwise). Saved as `photos_layout` from
    /// 0.3.4-dev.4: up to then `gallery_layout` held Masonry for everyone (its default), and that key is left behind
    /// unread, so every gallery starts in Rows until the person picks another layout again.
    pub photos_layout: GalleryLayout,
    /// Additional picture folders, including archives on removable drives.
    pub picture_folders: Vec<PathBuf>,
    /// The window's side shows VRChat's status unfolded, with all the status page gives (batch 1201 C round 4): kept between starts.
    #[serde(default)]
    pub status_details_open: bool,
    /// The notification sounds (batch 1201 C round 8).
    #[serde(default)]
    pub sounds: SoundSettings,
    /// What Quick clean ticks (batch 1201 C round 6): none until the person chooses (then its rows ticked by default).
    #[serde(default)]
    pub quick_clean_choice: Option<QuickCleanChoice>,
    /// Windows' default sound output and input while SteamVR runs (`docs/vr-audio-devices.md`).
    pub vr_audio: VrAudioSettings,
    /// What this person turned on among the experimental features. A feature here only ever narrows what the server
    /// grants (`crate::features`): turning one on in this file does nothing for an account that does not have it.
    pub experimental: ExperimentalSettings,
    /// Live translation of the text seen in VR (the orbit menu's Translation): off until turned on.
    pub translate: TranslateSettings,
    /// The beta's usage statistics (which controls and pages are used): on unless turned off, told once.
    pub usage: UsageSettings,
    /// Diagnostics reports to Orbiters (the app's warnings, errors and crashes, masked): on unless turned off, told once.
    pub diagnostics: DiagnosticsSettings,
    /// The beta's menu mismatch buttons (Settings, Beta feedback): off until turned on.
    pub mismatch: MismatchSettings,
    /// How Home's Play buttons start VRChat (the launcher's performance launch options).
    pub launch: crate::vrchat_launch::LaunchSettings,
    /// The avatar gun (contracts `Docs/avatar-gun.md`): who may change this player's avatar with one, and the avatar this
    /// player's own gun is loaded with.
    pub avatar_gun: AvatarGunSettings,
    /// One Orbiters account, several apps that work as one (contracts `Docs/n4n0-devices.md`, Settings, My devices).
    pub devices: DevicesSettings,
    /// The Events tab: the sources switched off (batch 1202).
    pub events: EventsSettings,
    /// Home: the avatar worn standing on it, and the avatars pinned in Wearing (batch 1252).
    pub home: HomeSettings,
    /// Quick video recording and camera framing guides (batch 1210).
    #[serde(default)]
    pub video: crate::video::VideoSettings,
    /// How large Photos & captures draws its cards (its slider beside the layout picker): 1 is the layout's own size,
    /// from [`PHOTOS_CARD_SIZE`]'s first to its last (batch 1215).
    pub photos_card_size: f32,
    /// Explore groups shows its graph in 3D, as chosen beside its views (batch 1233, row 26).
    pub groups_graph_3d: bool,
    /// How Explore groups places the groups, as chosen over its graph (batch 1260).
    pub groups_graph_placement: crate::group_explore::placement::Placement,
    /// Where Settings' database backups go; `None`: Documents › Orbiters › Database backups (batch 1215).
    pub db_backup_dir: Option<PathBuf>,
    /// The other VRChat tools whose databases N4N0 keeps up to date while they are closed (batch 1235). Off until turned on: they are
    /// other programs' files.
    #[serde(default)]
    pub other_tools: OtherToolsSettings,
    /// The VR motion recorder (the desktop app's `flight.rs`, `<logs>/flight`): the headset's, controllers' and VRChat camera's
    /// movements for looking into a VR problem. Off unless turned on in Settings (owner's decision 2026-12-14), existing installs too.
    pub flight_recorder: bool,
    /// The calibration check (the desktop app's `calcheck`, `<logs>/calibration`): a two-minute, numbers-only recording of how
    /// the overlay keeps its tools on VRChat's elements. Turned on by hand, turns itself off when the two minutes end (batch 1227).
    pub calibration_check: bool,
    /// The last calibration check's file, shown beside the switch so it can be sent; `None` before the first one.
    pub calibration_check_last: Option<PathBuf>,
    /// 3D picture timings (batch 1229 M): every ten seconds while SteamVR runs, `<logs>/3d-picture-timings.jsonl` gets what each frame of a 3D
    /// picture cost the GPU pass by pass, and SteamVR's frame timing of the game with a picture hidden, shown still and shown moving. Numbers only.
    /// Off unless turned on in Settings' advanced part; the GPU's timestamps exist only from the next 3D picture shown after it is on.
    pub splat_timings: bool,
    /// VR play's favourite headset and the programs that start with VRChat (batch 1216: Home's round buttons under Play).
    pub vr_start: crate::vr_start::VrStartSettings,
}

/// The sizes Photos & captures' card slider goes between (times the layout's own).
pub const PHOTOS_CARD_SIZE: (f32, f32) = (0.6, 1.8);

/// The Events tab (batch 1202).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EventsSettings {
    /// The sources switched off in its filter row, by their keys (`orbiters_core::event_sources::Kind::key`).
    pub sources_off: Vec<String>,
}

/// This app among the member's devices.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DevicesSettings {
    /// Previous versions wrote sync=false even when the switch was unavailable.
    /// Only the new key records a choice since automatic enrollment shipped.
    #[serde(rename = "automatic_sync")]
    pub sync: bool,
    /// This device's name as the member chose it (empty: the computer's name).
    pub name: String,
    /// Keep a local copy of all media, even when it has never been opened.
    #[serde(default)]
    pub keep_copies: bool,
    /// Allow direct Unity catalogue and project transfers.
    pub share_projects: bool,
    /// Take reconstruction work from this member's other computers while idle.
    pub accept_reconstruction: bool,
    /// Additional permission for borrowed work, still subject to the local game policy.
    pub accept_during_play: bool,
    /// What the person dismissed on another of their devices is hidden AT VRCHAT by this one too (round 6 of stream F: off by
    /// default; off, it is hidden in Orbiters on every device and nothing is sent to VRChat by a device where nobody acted).
    #[serde(default)]
    pub hide_at_vrchat: bool,
}

impl Default for DevicesSettings {
    fn default() -> Self {
        Self { sync: true, name: String::new(), keep_copies: false, share_projects: true, accept_reconstruction: true, accept_during_play: false, hide_at_vrchat: false }
    }
}

/// Who may change this player's avatar with an avatar gun (contracts `Docs/avatar-gun.md`, `avatar_gun.allow`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AvatarGunAllow {
    /// Nobody: hits are not even reported.
    Nobody,
    /// Everyone is asked for first ("{name} wants to change your avatar to {avatar}", Allow or Not now).
    AskFirst,
    /// VRChat friends at once (a shooter whose VRChat account Orbiters verified), everyone else asked for first.
    Friends,
    /// Anyone, at once (Enzo, 2026-11-24: the surprise is the toy; the first change says it can be turned off).
    #[default]
    Anyone,
}

/// The avatar a gun is loaded with: kept between runs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LoadedAvatar {
    pub id: String,
    pub name: String,
    pub thumbnail: String,
}

/// The avatar gun's settings.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AvatarGunSettings {
    pub allow: AvatarGunAllow,
    /// What this player's gun shoots; none chosen yet.
    pub loaded: Option<LoadedAvatar>,
    /// A gun changed this player's avatar once: its notice said the setting exists, and Settings shows it from then on.
    pub changed_once: bool,
}

/// The beta's menu mismatch buttons (`orbiters-desktop`'s `mismatch`): three buttons always in view that say N4N0's menus do not match
/// VRChat's, each press kept as a report with what led to it. Nothing is recorded while `buttons` is off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MismatchSettings {
    pub buttons: bool,
    /// A small, blurred picture of the game at the press goes with the report.
    pub picture: bool,
    /// The buttons are folded into one small handle, as the person last left them.
    pub folded: bool,
}

/// The beta's usage statistics (`orbiters-desktop`'s `usage`): the names of the pages and controls used and performance figures, never what
/// is typed, said or seen; linked to the Orbiters account when one is signed in. What is counted before the person answered waits on this
/// computer ([`UsageSettings::on`] says whether it goes, never `enabled` alone) and is deleted when they say no.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UsageSettings {
    /// The person's choice once they made one, on until then: counted, not sent ([`UsageSettings::on`]).
    pub enabled: bool,
    /// The notice that says what is recorded was shown (closed by the person).
    pub told: bool,
    /// The notice was shown since it also says performance figures and the hardware class are sent (2026-11-16): shown again once to
    /// those who closed the first one.
    pub told_perf: bool,
    /// The notice was shown since it says that, signed in, what is counted is linked to the Orbiters account (2026-11-19, Enzo:
    /// "identify the usages by user"): shown again once to everyone who closed an earlier one. Only what is counted after this is
    /// linked to an account; what was counted under the earlier notice never is (`orbiters-desktop`'s `usage::spool::Stamp`).
    pub told_account: bool,
    /// Answered on the card of batch 1302 (`pages/consent.rs`), or with the switch in Settings. Never in a file of before: see
    /// [`OLD_NOTICES_COUNT`].
    pub chosen: bool,
}

/// Whether "Got it" on the notices of before batch 1302 is an answer to its card too: those people do not see it, and what they send goes on.
/// THE ONE LINE that decides it: `false`, and everybody sees the card once.
pub const OLD_NOTICES_COUNT: bool = true;

impl Default for UsageSettings {
    fn default() -> Self {
        Self { enabled: true, told: false, told_perf: false, told_account: false, chosen: false }
    }
}

impl UsageSettings {
    /// Every version of the notice was shown and answered.
    pub fn told_all(&self) -> bool {
        self.told && self.told_perf && self.told_account
    }

    pub fn answered(&self) -> bool {
        self.chosen || OLD_NOTICES_COUNT && self.told_all()
    }

    /// What is counted may go to Orbiters.
    pub fn on(&self) -> bool {
        self.enabled && self.answered()
    }

    /// The person's answer: the card's box, or the switch in Settings.
    pub fn answer(on: bool) -> Self {
        Self { enabled: on, told: true, told_perf: true, told_account: true, chosen: true }
    }
}

/// Home's own choices (batch 1252).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HomeSettings {
    /// The avatar worn stands on Home when one of this computer's Unity projects has it.
    pub character: bool,
    /// Its animation (`orbiters_character::ANIMATIONS`' id): the last one chosen.
    pub animation: String,
    /// Somebody chose it, even if it is the one it starts with.
    pub animation_chosen: bool,
    /// Another animation each time the app opens.
    pub different_each_time: bool,
    /// The avatar stands there while VRChat runs too, instead of its picture.
    pub force_show: bool,
    /// The avatar is out on the desktop: N4N0 starting again brings it out again.
    pub on_desktop: bool,
    /// How large it is there (`orbiters_buddy::SIZES`), whether it may move windows, whether it jumps for the pointer, and whether it
    /// puts windows and icons elsewhere now and then.
    pub desktop_size: usize,
    pub desktop_pushes: bool,
    pub desktop_jumps: bool,
    pub desktop_annoys: bool,
    /// It moves although this asks for less motion.
    pub moves_anyway: StillBy,
    /// The line that says it stands still for this was closed.
    pub still_told: StillBy,
    /// The avatars pinned in Wearing, by VRChat account.
    pub pins: Vec<AccountPins>,
    /// The worlds pinned in Where, in the order pinned: this computer's, whatever account plays (a world is anyone's to go to).
    pub worlds: Vec<PinnedWorld>,
    /// How this computer's person arranged Home's panels: their order, their sizes, those put away. Empty: as it comes (batch 1314).
    pub panels: Vec<crate::board::Kept>,
    /// The same of the overlay's All tools.
    pub tools: crate::widget_grid::KeptPage,
}

impl Default for HomeSettings {
    fn default() -> Self {
        Self {
            character: true,
            animation: "headphones-on".into(),
            animation_chosen: false,
            different_each_time: false,
            force_show: false,
            on_desktop: false,
            desktop_size: 1,
            desktop_pushes: false,
            desktop_jumps: true,
            desktop_annoys: false,
            moves_anyway: StillBy::default(),
            still_told: StillBy::default(),
            pins: Vec::new(),
            worlds: Vec::new(),
            panels: Vec::new(),
            tools: crate::widget_grid::KeptPage::default(),
        }
    }
}

/// What can keep the avatar on Home still.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StillBy {
    /// The system asks for less motion: Windows' Animation effects are off, a Mac's Reduce motion is on.
    pub system: bool,
    /// Reduce motion, among these settings.
    pub here: bool,
    /// The computer saves its battery.
    pub battery: bool,
}

/// The avatars one VRChat account pinned, in the order pinned.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AccountPins {
    /// `usr_…`; empty for the avatars pinned while no account was known.
    pub account: String,
    pub avatars: Vec<PinnedAvatar>,
}

/// A pinned avatar, with what its card shows before anything is read.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PinnedAvatar {
    pub id: String,
    pub name: String,
    pub picture: String,
}

/// A world pinned in Where, with the name its card shows before anything is read.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PinnedWorld {
    /// `wrld_…`.
    pub id: String,
    pub name: String,
}

/// The most avatars one account pins, and the most worlds.
pub const PINS_MOST: usize = 24;

impl HomeSettings {
    /// What `account` pinned, in the order pinned.
    pub fn pinned(&self, account: &str) -> &[PinnedAvatar] {
        self.pins.iter().find(|p| p.account == account).map_or(&[], |p| &p.avatars)
    }

    pub fn world_pinned(&self, id: &str) -> bool {
        self.worlds.iter().any(|w| w.id == id)
    }

    /// The pinned worlds once `world` is pinned (after the others) or no longer is.
    pub fn with_world(&self, world: PinnedWorld, on: bool) -> Vec<PinnedWorld> {
        let mut all = self.worlds.clone();
        match on {
            true if !self.world_pinned(&world.id) && all.len() < PINS_MOST => all.push(world),
            true => {}
            false => all.retain(|w| w.id != world.id),
        }
        all
    }

    /// The pins once `avatar` is pinned (after the others) or no longer is, for `account` alone.
    pub fn with_pin(&self, account: &str, avatar: PinnedAvatar, on: bool) -> Vec<AccountPins> {
        let mut all = self.pins.clone();
        if !all.iter().any(|p| p.account == account) {
            all.push(AccountPins { account: account.into(), avatars: Vec::new() });
        }
        for of in all.iter_mut().filter(|p| p.account == account) {
            let there = of.avatars.iter().any(|a| a.id == avatar.id);
            match on {
                true if !there && of.avatars.len() < PINS_MOST => of.avatars.push(avatar.clone()),
                true => {}
                false => of.avatars.retain(|a| a.id != avatar.id),
            }
        }
        all.retain(|p| !p.avatars.is_empty());
        all
    }
}

/// Diagnostics reports (`orbiters_core::diagnostics`, `docs/diagnostics.md`): the app's warnings, errors and crashes, with the log
/// lines before them and a few milestones, masked, sent to Orbiters' Issues page. As the statistics: before the person answered they
/// wait on this computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DiagnosticsSettings {
    pub enabled: bool,
    /// The notice of before batch 1302 was answered.
    pub told: bool,
    /// As [`UsageSettings::chosen`].
    pub chosen: bool,
}

impl Default for DiagnosticsSettings {
    fn default() -> Self {
        Self { enabled: true, told: false, chosen: false }
    }
}

impl DiagnosticsSettings {
    /// As [`UsageSettings::answered`].
    pub fn answered(&self) -> bool {
        self.chosen || OLD_NOTICES_COUNT && self.told
    }

    pub fn on(&self) -> bool {
        self.enabled && self.answered()
    }

    /// As [`UsageSettings::answer`].
    pub fn answer(on: bool) -> Self {
        Self { enabled: on, told: true, chosen: true }
    }
}

/// What batch 1302 keeps about where the person is and who their friends are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ConsentSettings {
    /// The notice that private 3D captures show in VRChat was on screen, or the person moved its switch.
    pub world_told: bool,
    /// The codes of the person's VRChat friends may go to Orbiters (messages, "Want to play", shared views, calls): on until turned off.
    pub friends: bool,
    /// Orbiters has still to hear that the friends' codes it holds are to go (`controller/friend_codes.rs`).
    pub friends_to_forget: bool,
}

impl Default for ConsentSettings {
    fn default() -> Self {
        Self { world_told: false, friends: true, friends_to_forget: false }
    }
}

impl ConsentSettings {
    /// The switch in Settings. Turned off, Orbiters is to forget what it holds too.
    pub fn with_friends(self, on: bool) -> Self {
        Self { friends: on, friends_to_forget: !on, ..self }
    }
}

impl Settings {
    /// Orbiters may hear where the person is: on, and they were told (`controller/presence.rs` also waits for a private capture to show).
    pub fn world_sharing_on(&self) -> bool {
        self.world_sharing && self.consent.world_told
    }
}

/// Live translation: the text the headset shows (signs, posters, chat bubbles) read a few times a second and its
/// translation laid over it in the room. Nothing of it runs while it is off.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TranslateSettings {
    pub enabled: bool,
    /// The language to translate into (a website tag: `fr`, `pt-BR`); `None`: the app's language.
    pub target: Option<String>,
    pub provider: TranslateProvider,
    /// The AI server's address for [`TranslateProvider::Address`] (`http://192.168.1.20:1234`).
    pub server: String,
    /// The model to ask on an AI server; empty: the one that suits best of those it offers.
    pub model: String,
    /// English is left as it is (what VRChat's own menus and most names are in).
    pub keep_english: bool,
    /// The person read and accepted that, with Orbiters translating, the text seen in VR is sent to Orbiters.
    pub orbiters_agreed: bool,
    /// The same for the desktop, where VRChat's window is read: asked on its own, as the agreement above named VR only (verify-r15 B7).
    pub orbiters_agreed_window: bool,
    /// Translation reads VRChat's window on the desktop: turned on there, on the desktop's own Translation page, not by `enabled` alone, which VR or an
    /// older version may have turned on. Off, nothing of VRChat's window is read or sent anywhere, whoever translates (verify2-r15 S3).
    pub window_on: bool,
    /// Where translations show in VR: over their text in the world, or only through a frame held in a hand (batch 1130 M round 10).
    pub show: TranslateShow,
    /// The Translate control by VRChat's camera: what its viewfinder shows is read, and the translations lie on it.
    pub camera: bool,
    /// On the desktop, translations also follow VRChat's view from the mouse's raw movement between the frames read (experimental, off unless chosen).
    /// Off, the frames alone: the mouse is not listened to at all, and nothing about it is learnt or saved.
    pub follow_mouse: bool,
}

impl Default for TranslateSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            target: None,
            provider: TranslateProvider::default(),
            server: String::new(),
            model: String::new(),
            keep_english: true,
            orbiters_agreed: false,
            orbiters_agreed_window: false,
            window_on: false,
            show: TranslateShow::default(),
            camera: false,
            follow_mouse: false,
        }
    }
}

impl TranslateSettings {
    /// Whether it is on where the app's own switches turn it: the headset's, or, on a computer that has none (a Mac), VRChat's window's.
    pub fn on_here(&self) -> bool {
        self.enabled && (crate::here::HERE.eye_picture || self.window_on)
    }

    /// Turned on or off by them. (Where a headset is, VRChat's window is read only once that is asked on the desktop: [`Self::window_on`].)
    pub fn turn(&mut self, on: bool) {
        self.enabled = on;
        if !crate::here::HERE.eye_picture {
            self.window_on = on;
        }
    }

    /// Whether Orbiters may be sent what is read in every place this computer reads it.
    pub fn agreed_here(&self) -> bool {
        self.orbiters_agreed_window && (self.orbiters_agreed || !crate::here::HERE.eye_picture)
    }
}

/// Where translations show in VR.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TranslateShow {
    /// Over every text in view, in the world, as a phone's camera translator lays them (what it always did).
    #[default]
    World,
    /// Only through a frame held in the hand that does not walk: aimed at a sign, that sign is read and translated, nothing else.
    Hand,
}

/// Who translates. Nothing leaves this computer (or its network) unless Orbiters is chosen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TranslateProvider {
    /// An AI app on this computer (LM Studio, Ollama, llama.cpp's server), found by itself; else the model built in.
    #[default]
    ThisComputer,
    /// An AI server at an address of the network ([`TranslateSettings::server`]).
    Address,
    /// Orbiters' translation service (an Orbiters account; the text is sent to Orbiters).
    Orbiters,
}

/// The experimental features (Settings, Experimental), all off until chosen.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExperimentalSettings {
    /// The app's add-on (`crate::addon` in the desktop), for an agent to start and control the game.
    pub vrchat_bridge: bool,
    /// How many VRChats the add-on may run at once (its sessions); 0: the default, 2.
    pub vrchat_bridge_sessions: u8,
    /// The developer VR sandbox's folder (with Python and psutil), for the
    /// bridge's VR sessions: empty, none. Not shown in Settings.
    pub vrchat_bridge_vr_sandbox: String,
}

/// The sound devices Windows uses by default while SteamVR runs: set for all three of Windows' roles (console,
/// multimedia, communications) when SteamVR starts, and again over its first seconds, as Virtual Desktop and SteamVR
/// set their own; the ones before put back when it closes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VrAudioSettings {
    /// The output (a render endpoint); `None`: left as it is.
    pub output: Option<AudioEndpoint>,
    /// The input (a capture endpoint); `None`: left as it is.
    pub input: Option<AudioEndpoint>,
    /// Put back the devices Windows had before when SteamVR closes.
    pub restore: bool,
}

impl Default for VrAudioSettings {
    fn default() -> Self {
        Self { output: None, input: None, restore: true }
    }
}

/// A Windows sound device: its endpoint id, and its name, which finds it again when the id changed (a driver
/// installed again gives its devices new ids).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioEndpoint {
    pub id: String,
    pub name: String,
}

/// How Photos & captures lays its pictures out (its layout picker; each group of an instance laid out alone).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GalleryLayout {
    /// Columns of pictures each as tall as its shape, as the website's galleries.
    Masonry,
    /// Rows of one height filling the width, each picture as wide as its shape (the default).
    #[default]
    Rows,
    /// The same card for every item, its picture cropped to 16:9, with what it is and who sees it under it.
    Grid,
}

/// Where the SteamVR overlay shows a recording's coverage (the Capture page's camera path and its hints): above a
/// controller, as a watch shows the time, or nowhere. Never in VRChat's camera: SteamVR draws overlays in the headset
/// only, after VRChat rendered its frames.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoverageOverlay {
    Off,
    #[default]
    LeftHand,
    RightHand,
}

/// Where N4N0's own menu shows, the one opened by the watch or a button the person binds. It has nothing to do with the panels around VRChat's menus ([`OrbitSettings::wheel`],
/// [`OrbitSettings::quick_menu`]), which go on or off whatever this says (Enzo, 2026-11-07: "completely independent").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MenuDisplay {
    /// On the avatar's N4N0 screen when it has one, floating otherwise. (`around_vrchat`: what a setting from when this choice also held the panels says.)
    #[default]
    #[serde(alias = "around_vrchat")]
    AvatarScreen,
    /// Floating in the play space, even with an avatar that has N4N0's screen.
    Floating,
}

/// How the panels around VRChat's menus follow the hand in VR. VRChat draws its menu from a pose taken a frame ago, so it trails the hand by what depends on each computer's frame rate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VrMotion {
    /// Each tile around VRChat's menus a little behind the hand on its own spring: never in step with VRChat's menu, on purpose, on any computer.
    #[default]
    Springy,
    /// Rigid, following the hand as smoothly as [`OrbitSettings::vr_smoothing_quick_menu_ms`] and [`OrbitSettings::vr_smoothing_wheel_ms`] say, as what opens in front of VRChat's menu always is.
    Matched,
}

/// Where the camera's tools float in a headset (batch 1206, Enzo's draft): above VRChat's camera panel, or above one hand, whichever hand
/// the camera is in (`overlay::orbit::vr`). Chosen with the tools' own Left hand / Right hand buttons, and Center back.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CameraToolsOn {
    #[default]
    Camera,
    LeftHand,
    RightHand,
}

impl CameraToolsOn {
    /// The hand they float above (0 left, 1 right), if any.
    pub fn hand(self) -> Option<usize> {
        match self {
            Self::Camera => None,
            Self::LeftHand => Some(0),
            Self::RightHand => Some(1),
        }
    }
}

/// What a menu does as it closes in a headset (batch 1235, the owner: "instead of just disapearing"): `overlay::closing`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClosingEffect {
    /// It disappears, as it always did.
    #[default]
    None,
    /// It burns away, in [`OrbitSettings::closing_color`].
    Fire,
    /// It breaks into dust the wind takes.
    Dust,
    /// It comes apart into cells behind a line of light, in the menus' accent.
    Cells,
    /// The New Year's fireworks (batch 1310, the owner: "part of the closing effect options"), on any day: [`ClosingEffect::firework`].
    Bubbles,
    Planes,
    Peony,
    DragonEggs,
}

impl ClosingEffect {
    pub const ALL: [Self; 8] = [Self::None, Self::Fire, Self::Dust, Self::Cells, Self::Bubbles, Self::Planes, Self::Peony, Self::DragonEggs];

    /// Which of the fireworks it is, by its place among `orbiters_fireworks::shown::closings`.
    pub fn firework(self) -> Option<usize> {
        match self {
            Self::None | Self::Fire | Self::Dust | Self::Cells => None,
            Self::Bubbles => Some(0),
            Self::Planes => Some(1),
            Self::Peony => Some(2),
            Self::DragonEggs => Some(3),
        }
    }
}

/// What opens the tool lit around VRChat's wheel on a Mac, where the mouse is pushed to it with no key held and a click is VRChat's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WheelPick {
    /// A notch of the scroll wheel, or resting on it.
    #[default]
    Both,
    Scroll,
    Rest,
}

impl WheelPick {
    pub fn scrolls(self) -> bool {
        self != WheelPick::Rest
    }

    pub fn rests(self) -> bool {
        self != WheelPick::Scroll
    }
}

/// Where the panels around the Quick Menu lie.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrbitLayout {
    /// A wing of tiles beside it.
    #[default]
    Wing,
    /// A row of tiles under its tabs.
    Strip,
}

/// The panels around VRChat's own menus (`overlay::orbit`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OrbitSettings {
    pub display: MenuDisplay,
    /// Panels around the Action Menu's wheel.
    pub wheel: bool,
    /// In VR: show the ring around the left hand's Action Menu wheel (on by default).
    pub wheel_left: bool,
    /// In VR: show the ring around the right hand's Action Menu wheel (on by default).
    pub wheel_right: bool,
    /// Panels around the Quick Menu.
    pub quick_menu: bool,
    /// Tiles around VRChat's camera panel, in a headset: found on VRChat's window while its camera is open.
    pub camera_tiles: bool,
    /// Those tiles also find the camera's panel by looking for it on VRChat's picture. Off (the default), they follow VRChat's own rules
    /// with no picture read: where the panel opens by the left hand, the hand that grabs it, its X pressed (Enzo, 2026-11-13: the looking
    /// "seems to work pretty shit", make it an option, off by default).
    pub camera_pattern: bool,
    /// "Follow VRChat's frame timing" (batch 1227 frame-clock2, beside the calibration check): the held camera's tools drawn with the
    /// hand pose VRChat used for the frame on screen, read from SteamVR's frame timing. Off (the default): the placing of nightly.22,
    /// unchanged. For players to judge on their own headset; kept across restarts.
    pub camera_frame_clock: bool,
    /// Reposition on grab (b1209): a grip that picks VRChat's camera up re-aligns the tools on it, once VRChat's own camera poses or the
    /// avatar's marks show the camera going with that hand; any other grip moves nothing. A new name: rel5's test opt-in
    /// (`camera_auto_reposition`) is not read back. On by default since batch 1213 (the owner: "enables the reposition when grabbing and
    /// for a few seconds after dropping the camera by default ... when the user have N4N0 on their avatar"); it acts only on an avatar
    /// with N4N0's camera marks.
    pub camera_grab_reposition: bool,
    /// The default of [`OrbitSettings::camera_grab_reposition`] when these were saved: a file from while it was off by default (no such
    /// field) takes today's, on, once (`migrate_fields`); turned off after that, it stays off.
    pub camera_grab_reposition_default: bool,
    /// "QR codes in view" (batch 1237): the QR codes of the world the person looks at are marked where they are, and one pointed at and pressed opens
    /// its page (`overlay::codes`). Off by default: it reads the headset's picture twice a second.
    pub codes_in_view: bool,
    /// What shows around the person, or small in the room, stays in VRChat's world as the player walks, turns, jumps or is moved
    /// there (`overlay::world_motion`; before batch 2026-11-30 only the turning stick turned it). The name is the setting's from then.
    pub immersive_turn: bool,
    /// How large the panels are in VR against where they are measured to be, one of [`OrbitSettings::VR_SIZES`]: VRChat
    /// scales its menus with things only the headset shows.
    pub vr_size: f32,
    /// How large the menu that stands in the room is against that: what two hands on its ends made it ([`OrbitSettings::stand_size`]).
    pub vr_stand_size: f32,
    /// How large All tools and the other pages (sheets) are, against the rest of these menus (Enzo, 2026-12-03: "Make the all tools
    /// menu scalable with a setting in the settings page"): in a headset, one of [`OrbitSettings::PAGE_SIZES_VR`] (on top of
    /// [`OrbitSettings::vr_size`]), and around VRChat's window, one of [`OrbitSettings::PAGE_SIZES_DESKTOP`].
    pub page_size_vr: f32,
    pub page_size_desktop: f32,
    pub vr_motion: VrMotion,
    /// Where the camera's tools float in a headset ([`CameraToolsOn`]).
    pub camera_tools_on: CameraToolsOn,
    /// How smoothly what is rigid follows the hand on the Quick Menu, and on the wheel: the time constants of their filters, in milliseconds. Enzo, in the headset: VRChat's own are about 35 ms and 20 ms. VRChat's menu moves as if smoothed, which no delay matched (Enzo: "even at 1.5 frames ahead").
    pub vr_smoothing_quick_menu_ms: f32,
    pub vr_smoothing_wheel_ms: f32,
    /// "Smoother pages on the hand" (batch 1237): the page over VRChat's Quick Menu, with the tiles beside it, is told to SteamVR on the hand's controller while
    /// VRChat is slower than the headset (`overlay::orbit::vr::riding::OnController`). Off by default: that it does not slide against VRChat's own menu
    /// is for a real headset to say.
    pub vr_pages_on_controller: bool,
    /// How long VRChat's menu button is held before it is the wheel's (the Action Menu) rather than the Quick Menu's, in milliseconds
    /// ([`OrbitSettings::wheel_hold`]). VRChat publishes no figure: the default is the best estimate, and this lets it be tuned in the headset.
    pub vr_wheel_hold_ms: u32,
    /// The default of [`OrbitSettings::vr_wheel_hold_ms`] when these were saved: a file from before the measured default ([`OrbitSettings::EARLIER_WHEEL_HOLD_MS`]
    /// saved, chosen or not) is taken to the new one once (`migrate_fields`).
    pub vr_wheel_hold_default: u32,
    /// Where they lie around the Quick Menu.
    pub layout: OrbitLayout,
    /// How they look: Orbiters' own, or as N4N0's retro menu.
    pub theme: MenuLook,
    /// The modern look's accent.
    pub accent: [u8; 3],
    /// That accent was picked for these menus: they keep it. Otherwise they follow the app's (Settings, Appearance).
    pub accent_own: bool,
    /// The retro look's one colour.
    pub retro_color: [u8; 3],
    /// The retro look leaves pictures in their colours.
    pub retro_pictures: bool,
    /// On a Mac: a look at VRChat's picture that found no menu leaves that picture in the logs' folder, to find out why. Off unless switched on.
    pub keep_looks: bool,
    /// On a Mac: what opens the tool lit around VRChat's wheel, and how long a rest on it does, in milliseconds ([`OrbitSettings::wheel_rest`]).
    pub wheel_pick: WheelPick,
    pub wheel_rest_ms: u32,
    /// On a Mac: Home starts VRChat asking its engine for the mouse where VRChat lets it go and for its stream camera's frames
    /// ([`crate::obelisk::host_options`]). Off, a start is as it was before any engine had them.
    pub mac_mouse_and_camera: bool,
    /// When true, the tiles around VRChat's Quick Menu stay in hidden mode across menu openings and restarts
    /// (drawing only the "Show Orbiters" pill) until "Show Orbiters" is pressed or a page is explicitly requested.
    pub hidden: bool,
    /// How the interface and the pages beside VRChat's menus are drawn: Optimized (ultra-lightweight), Normal (default), or Best look.
    pub rendering: MenuRendering,
    /// The same for the ring around VRChat's wheel (Action Menu), on its own (batch 1213): hiding one leaves the other as it is.
    pub hidden_wheel: bool,
    /// Social's friends list shows only the friends who run Orbiters - N4N0 with their VRChat account linked (batch 1213): those every N4N0 feature works with.
    pub friends_with_n4n0: bool,
    /// What a menu does as it closes in a headset, and the colour of its fire.
    pub closing: ClosingEffect,
    pub closing_color: [u8; 3],
}

impl OrbitSettings {
    /// The fire's own colour until one is chosen, and the ones offered beside it.
    pub const FIRE: [u8; 3] = [255, 110, 28];
    pub const FIRES: [[u8; 3]; 7] = [Self::FIRE, [255, 48, 64], [255, 70, 190], [160, 90, 255], [50, 125, 255], [30, 215, 205], [70, 225, 90]];

    pub const WHEEL_REST_MS: std::ops::RangeInclusive<u32> = 400..=1500;

    /// How long a rest opens a tool, in seconds.
    pub fn wheel_rest(&self) -> f64 {
        f64::from(self.wheel_rest_ms.clamp(*Self::WHEEL_REST_MS.start(), *Self::WHEEL_REST_MS.end())) / 1000.0
    }

    pub const VR_SIZES: [f32; 3] = [0.8, 1.0, 1.25];
    /// The page's sizes in a headset: from 60 % (Enzo, batch 1205: "I could get the scaling of the quick menu to go above 100% but not
    /// under it. Make sure we can go down to 60%") to as large as stays in view. Under today's 100 % the smallest targets go under the
    /// 2 degrees a laser is comfortable with (down to about 1.2 at 60 %): the person's choice, today's size is still the default.
    pub const PAGE_SIZES_VR: [f32; 7] = [0.6, 0.7, 0.8, 0.9, 1.0, 1.15, 1.3];
    /// Around VRChat's window: no larger than today's, as the page stands between VRChat's Quick Menu's side tiles, which stay (an owner
    /// decision); smaller lets more of the game show.
    pub const PAGE_SIZES_DESKTOP: [f32; 3] = [0.8, 0.9, 1.0];

    pub const STAND_SIZES: std::ops::RangeInclusive<f32> = 0.5..=2.5;

    /// The size of the menu that stands in the room, kept within its bounds.
    pub fn stand_size(&self) -> f32 {
        if self.vr_stand_size.is_finite() { self.vr_stand_size.clamp(*Self::STAND_SIZES.start(), *Self::STAND_SIZES.end()) } else { 1.0 }
    }

    /// The page's size where it shows, kept within its steps' bounds.
    pub fn page_size(&self, desktop: bool) -> f32 {
        let (v, steps): (f32, &[f32]) = if desktop { (self.page_size_desktop, &Self::PAGE_SIZES_DESKTOP) } else { (self.page_size_vr, &Self::PAGE_SIZES_VR) };
        if v.is_finite() { v.clamp(steps[0], steps[steps.len() - 1]) } else { 1.0 }
    }

    /// The next step of the page's size, larger (`up`) or smaller, where it shows.
    pub fn page_size_step(&self, desktop: bool, up: bool) -> f32 {
        let steps: &[f32] = if desktop { &Self::PAGE_SIZES_DESKTOP } else { &Self::PAGE_SIZES_VR };
        let now = self.page_size(desktop);
        // The next step past the size now, either way (a size between two steps goes to the nearer one that way); at an end, that end.
        if up {
            steps.iter().copied().find(|s| *s > now + 0.001).unwrap_or(steps[steps.len() - 1])
        } else {
            steps.iter().rev().copied().find(|s| *s < now - 0.001).unwrap_or(steps[0])
        }
    }

    /// What [`OrbitSettings::vr_wheel_hold_ms`] may be: shorter than the slowest tap, longer than the quickest hold.
    pub const VR_WHEEL_HOLD_MS: std::ops::RangeInclusive<u32> = 150..=900;
    /// Its default: VRChat's own, measured in the SteamVR sandbox on 2026-11-30 (batch 1130 L; Touch controllers, "Hold Quick Menu for
    /// Action Menu" on): presses held 225 and 230 ms always opened its Quick Menu (eight of eight), 235 ms once in four its wheel, 240 ms
    /// and longer always its wheel. VRChat publishes no figure. Enzo's taps in his reports were 112 to 213 ms.
    pub const DEFAULT_WHEEL_HOLD_MS: u32 = 240;
    /// The default until 0.3.13: a guess, which took 240 to 400 ms holds for the Quick Menu while VRChat opened its wheel.
    pub const EARLIER_WHEEL_HOLD_MS: u32 = 400;

    /// How long a press of VRChat's menu button must be held to be the wheel's.
    pub fn wheel_hold(&self) -> std::time::Duration {
        std::time::Duration::from_millis(u64::from(self.vr_wheel_hold_ms.clamp(*Self::VR_WHEEL_HOLD_MS.start(), *Self::VR_WHEEL_HOLD_MS.end())))
    }

    /// The wheel's panels are wanted.
    pub fn around_wheel(&self) -> bool {
        self.wheel
    }

    /// Which hands' VR rings around VRChat's Action Menu wheel are enabled `[left, right]`.
    pub fn wheel_hands(&self) -> [bool; 2] {
        [self.wheel && self.wheel_left, self.wheel && self.wheel_right]
    }

    /// Whether the VR ring around VRChat's Action Menu wheel is wanted on `hand` (`0` = left, `1` = right).
    pub fn wheel_on_hand(&self, hand: usize) -> bool {
        self.wheel_hands().get(hand).copied().unwrap_or(false)
    }

    /// Whether the VR ring around VRChat's Action Menu wheel is wanted on at least one hand.
    pub fn around_wheel_in_vr(&self) -> bool {
        self.wheel && (self.wheel_left || self.wheel_right)
    }

    /// The Quick Menu's panels are wanted.
    pub fn around_quick_menu(&self) -> bool {
        self.quick_menu
    }

    /// Any of the panels are wanted.
    pub fn any(&self) -> bool {
        self.around_wheel() || self.around_quick_menu()
    }

    /// Any of them are wanted in a headset, where the wheel has a switch for each hand.
    pub fn any_in_vr(&self) -> bool {
        self.around_wheel_in_vr() || self.around_quick_menu()
    }

    /// What changes for the wheel's switch as the headset has it, the wheel and its hands as one: on, it shows on at least one hand (both, had
    /// neither been on); off, the hands stay as they were for the next time.
    pub fn wheel_in_vr_patch(&self, on: bool) -> serde_json::Value {
        if on && !self.wheel_left && !self.wheel_right {
            serde_json::json!({ "orbit": { "wheel": true, "wheel_left": true, "wheel_right": true } })
        } else {
            serde_json::json!({ "orbit": { "wheel": on } })
        }
    }

    /// What changes for one hand of the wheel, chosen in the headset: the last one off is the wheel off, and that hand is there when it comes back.
    pub fn wheel_hand_patch(&self, hand: usize, on: bool) -> serde_json::Value {
        let field = if hand == 0 { "wheel_left" } else { "wheel_right" };
        if !on && !self.wheel_on_hand(1 - hand.min(1)) {
            serde_json::json!({ "orbit": { "wheel": false } })
        } else {
            serde_json::json!({ "orbit": { field: on } })
        }
    }

    /// The accent as first set: not one anybody picked.
    pub const FIRST_ACCENT: [u8; 3] = [0x00, 0xda, 0x6d];

    /// These menus have an accent of their own (one picked before they could follow the app's counts).
    pub fn has_own_accent(&self) -> bool {
        self.accent_own || self.accent != Self::FIRST_ACCENT
    }

    /// The smoothings measured in the headset to match VRChat's own menus (Quick Menu, wheel, in milliseconds): the
    /// defaults, which Reset puts back (REQUEST21). One source: [`OrbitSettings::default`].
    pub fn measured_smoothing() -> (f32, f32) {
        let d = Self::default();
        (d.vr_smoothing_quick_menu_ms, d.vr_smoothing_wheel_ms)
    }

    /// Whether both smoothings are the measured ones (to the millisecond the sliders set).
    pub fn smoothing_as_measured(&self) -> bool {
        let (quick, wheel) = Self::measured_smoothing();
        (self.vr_smoothing_quick_menu_ms - quick).abs() < 0.5 && (self.vr_smoothing_wheel_ms - wheel).abs() < 0.5
    }

    /// The settings' patch that puts both smoothings back to the measured ones (what the sliders write, both at once).
    pub fn smoothing_reset_patch() -> serde_json::Value {
        let (quick, wheel) = Self::measured_smoothing();
        serde_json::json!({ "orbit": { "vr_smoothing_quick_menu_ms": quick, "vr_smoothing_wheel_ms": wheel } })
    }
}

impl Default for OrbitSettings {
    fn default() -> Self {
        Self { camera_tiles: true, camera_pattern: false, camera_frame_clock: false, camera_grab_reposition: true, camera_grab_reposition_default: true, codes_in_view: false, immersive_turn: true, layout: OrbitLayout::Wing, theme: MenuLook::Modern, accent: [0x00, 0xda, 0x6d], accent_own: false, retro_color: [0x2b, 0xe3, 0x6a], retro_pictures: false, keep_looks: false, wheel_pick: WheelPick::Both, wheel_rest_ms: 600, mac_mouse_and_camera: true, hidden: false, rendering: MenuRendering::Normal, display: MenuDisplay::AvatarScreen, wheel: true, wheel_left: true, wheel_right: true, quick_menu: true, vr_size: 1.0, vr_stand_size: 1.0, page_size_vr: 1.0, page_size_desktop: 1.0, vr_motion: VrMotion::Springy, camera_tools_on: CameraToolsOn::Camera, vr_smoothing_quick_menu_ms: 35.0, vr_smoothing_wheel_ms: 20.0, vr_pages_on_controller: false, vr_wheel_hold_ms: Self::DEFAULT_WHEEL_HOLD_MS, vr_wheel_hold_default: Self::DEFAULT_WHEEL_HOLD_MS, friends_with_n4n0: false, hidden_wheel: false, closing: ClosingEffect::None, closing_color: Self::FIRE }
    }
}

/// The floating Orbiters panel (the SteamVR overlay): the dashboard tab's interface on a panel in the play space, used
/// with the controllers' own lasers instead of SteamVR's dashboard, so VRChat keeps its controls meanwhile; moved by
/// its handle as N4N0's screen is; opened by the tab's Float button. The watch, a round Orbiters mark on a wrist, opens
/// and closes N4N0's menu with one press of the other hand's trigger.
/// Explorer points' settings (REQUEST13).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExplorerSettings {
    /// "No 3D picture of this world yet" on arriving in such a world (on by default).
    pub world_notices: bool,
    /// The card offering a 3D picture just taken for sharing, where VRChat's camera does not show its buttons (on by default; its
    /// "Don't ask again" turns it off, batch 1235).
    pub capture_offers: bool,
    /// "Share publicly" beside VRChat's camera was confirmed once: it asks no more.
    pub public_confirmed: bool,
}

impl Default for ExplorerSettings {
    fn default() -> Self {
        Self { world_notices: true, capture_offers: true, public_confirmed: false }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FloatingSettings {
    /// The watch shows on a wrist (it fades in as the wrist turns to the eyes).
    pub watch: bool,
    /// The wrist it is on.
    pub watch_hand: Hand,
    /// Where the panel was last left in the play space (SteamVR's standing universe): its centre and turn, a 3 × 4
    /// row-major matrix (its +Z towards the viewer). None: it opens before the eyes.
    pub placement: Option<[[f32; 4]; 3]>,
    /// The panel's width in metres, one of [`FloatingSettings::WIDTHS`].
    pub width_m: f32,
    /// This computer's screen in the headset (batch 1237).
    pub screen: VrScreenSettings,
}

/// This computer's screen in the headset: its button on the wrist beside the watch, and where the screen was left.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VrScreenSettings {
    /// The button that opens and closes it shows on the wrist.
    pub button: bool,
    /// Where it was last left in the play space, as [`FloatingSettings::placement`]. None: it opens before the eyes.
    pub placement: Option<[[f32; 4]; 3]>,
    pub width_m: f32,
    /// How much it is bent round the person: 0 flat, 1 a little, 2 more.
    pub bend: u8,
    /// The person chose that width, and that bend. Until then it opens as what it shows is read best.
    pub sized: bool,
    pub curved: bool,
    /// The monitor it shows, by Windows' name for it. None: the main one.
    pub monitor: Option<String>,
    /// It hangs on this hand, not in the room; its place there (in the controller's space) and its size there.
    pub hand: Option<Hand>,
    pub hand_placement: Option<[[f32; 4]; 3]>,
    pub hand_width_m: f32,
}

impl VrScreenSettings {
    /// Its smaller and larger buttons' steps, in metres; held, it is sized to anything between the first and the last.
    pub const WIDTHS: [f32; 9] = [0.4, 0.55, 0.75, 1.0, 1.25, 1.6, 2.0, 2.5, 3.0];

    /// The width saved, within what it can be.
    pub fn width(&self) -> f32 {
        if self.width_m.is_finite() { self.width_m.clamp(Self::WIDTHS[0], Self::WIDTHS[8]) } else { Self::default().width_m }
    }

    /// The same on a hand, where it is smaller.
    pub const HAND_WIDTHS: [f32; 9] = [0.16, 0.2, 0.25, 0.3, 0.36, 0.43, 0.52, 0.63, 0.75];

    pub fn hand_width(&self) -> f32 {
        if self.hand_width_m.is_finite() { self.hand_width_m.clamp(Self::HAND_WIDTHS[0], Self::HAND_WIDTHS[8]) } else { Self::default().hand_width_m }
    }
}

impl Default for VrScreenSettings {
    fn default() -> Self {
        Self { button: true, placement: None, width_m: 1.0, bend: 1, sized: false, curved: false, monitor: None, hand: None, hand_placement: None, hand_width_m: 0.36 }
    }
}

impl FloatingSettings {
    /// The panel's widths, its bar's smaller and larger steps through them.
    pub const WIDTHS: [f32; 5] = [0.5, 0.65, 0.8, 1.0, 1.25];
}

impl Default for FloatingSettings {
    fn default() -> Self {
        Self { watch: true, watch_hand: Hand::Left, placement: None, width_m: 0.8, screen: VrScreenSettings::default() }
    }
}

/// Tracking smoothing (Orbiters - N4N0's SteamVR driver): on or off, and each kind of device's time constant in
/// milliseconds, headset, controllers, trackers (0 leaves it as SteamVR tracks it). The driver eases each pose toward the
/// new one over that time whatever the frame rate, so a device in steady motion trails by that many milliseconds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "SavedTracking")]
pub struct TrackingSettings {
    pub enabled: bool,
    pub ms: [u16; 3],
}

impl TrackingSettings {
    /// The driver's longest (`orbiters_smooth::MAX_TIME_CONSTANT_MS`).
    pub const MAX_MS: u16 = 120;
    /// What Off, Low, Medium and High were: strengths 0, 0.35, 0.65 and 0.9 of [`TrackingSettings::MAX_MS`], kept for the
    /// settings saved with them, which so smooth exactly as they did.
    pub const LEVEL_MS: [u16; 4] = [0, 42, 78, 108];
}

impl Default for TrackingSettings {
    /// The headset untouched (smoothing it can make people sick), the controllers a little, the trackers more.
    fn default() -> Self {
        Self { enabled: false, ms: [0, Self::LEVEL_MS[1], Self::LEVEL_MS[2]] }
    }
}

/// VR settings' own switches (batch 1233): off until asked for, but what mends a jump.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VrSpaceSettings {
    /// The play space dragged and turned with the hands.
    pub drag: bool,
    /// The trackers kept lined up by one fixed to the headset.
    pub follow: bool,
    /// A play space that jumps is put back.
    pub mend: bool,
    /// VRChat's walking stick walks through SteamVR's play space until VRChat has an instance.
    pub walk: bool,
    /// What is seen from the press on Play until VRChat shows its own picture, in the headset and in the window.
    pub launching: bool,
    /// What drags it.
    pub grab: SpacePress,
    /// What turns it with one hand; both hands that drag turn it as well.
    pub turn: Option<SpacePress>,
}

impl Default for VrSpaceSettings {
    fn default() -> Self {
        Self { drag: false, follow: false, mend: true, walk: true, launching: true, grab: SpacePress::default(), turn: None }
    }
}

/// A controller's button, by where it is: what it is called there is another matter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpaceButton {
    #[default]
    Grip,
    /// The stick (a wand's trackpad) pressed in.
    Stick,
    /// A, X.
    Lower,
    /// B, Y; a wand's menu button.
    Upper,
}

impl SpaceButton {
    pub const ALL: [Self; 4] = [Self::Grip, Self::Stick, Self::Lower, Self::Upper];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpaceHand {
    #[default]
    Either,
    Left,
    Right,
}

impl SpaceHand {
    pub const ALL: [Self; 3] = [Self::Either, Self::Left, Self::Right];

    /// `hand`: 0 left, 1 right.
    pub fn has(self, hand: usize) -> bool {
        match self {
            Self::Either => true,
            Self::Left => hand == 0,
            Self::Right => hand == 1,
        }
    }
}

/// A button held to move the space: held at once, or pressed twice and held.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpacePress {
    pub button: SpaceButton,
    pub twice: bool,
    pub hand: SpaceHand,
}

impl Default for SpacePress {
    fn default() -> Self {
        Self { button: SpaceButton::Grip, twice: true, hand: SpaceHand::Either }
    }
}

impl SpacePress {
    pub const fn new(button: SpaceButton, twice: bool, hand: SpaceHand) -> Self {
        Self { button, twice, hand }
    }

    /// One press would be both.
    pub fn meets(&self, other: &Self) -> bool {
        self.button == other.button && (0..2).any(|h| self.hand.has(h) && other.hand.has(h))
    }
}

/// [`TrackingSettings`] as a file may hold them: in milliseconds, or as the index of Off, Low, Medium and High that
/// versions up to 0.3.5-dev.15 saved (`levels`).
#[derive(Default, Deserialize)]
#[serde(default)]
struct SavedTracking {
    enabled: bool,
    ms: Option<[u16; 3]>,
    levels: Option<[u8; 3]>,
}

impl From<SavedTracking> for TrackingSettings {
    fn from(saved: SavedTracking) -> Self {
        let from_level = |l: u8| Self::LEVEL_MS.get(l as usize).copied().unwrap_or(0);
        let ms = saved.ms.or(saved.levels.map(|l| l.map(from_level))).unwrap_or(Self::default().ms);
        Self { enabled: saved.enabled, ms: ms.map(|m| m.min(Self::MAX_MS)) }
    }
}

/// SteamVR starting Orbiters - N4N0 with itself, among its startup overlay apps. SteamVR keeps the truth; this is
/// what was last chosen here or seen there, and a choice still to tell it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StartupSettings {
    /// SteamVR starts Orbiters - N4N0 with itself.
    pub steamvr: bool,
    /// `steamvr` was chosen while SteamVR was not running (here, or in the setup): SteamVR is told the next time it runs.
    pub steamvr_pending: bool,
}

/// Where a reconstruction trains while VRChat runs. On the graphics card, unpaced, training took the GPU from the game:
/// on an RTX 4080, VRChat's GPU time per frame went from about 27 to 46 ms and a third of its frames came late while
/// Canine trained; so there it now asks for a low-priority queue, fits its budget to the graphics memory VRChat leaves,
/// and in VR waits for the idle GPU time SteamVR's frame timing shows between VRChat's frames (orbiters-reconstruct's
/// governor). The processor's integrated GPU left the game's frames as they were (within a few percent) but trains
/// about 40 times slower (Canine: 29 s on the RTX 4080, about 18 min on an Intel UHD 770). Or reconstructions wait for
/// VRChat to close, or for the headset to have been off for a minute.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WhilePlaying {
    #[default]
    GraphicsCard,
    IntegratedGpu,
    AfterVrchat,
}

/// The GPU the window draws on (chosen when the window opens), its 3D view too unless [`ViewGpu`] moves it. On the processor's integrated GPU
/// the graphics card that drives the monitor only shows the window: Windows has it copy each frame, which takes a
/// GPU-bound game about twice what drawing an interface frame there does (scrolling at 60 frames a second: 3.6 % of
/// its frames instead of 1.6 %, on an RTX 4080), but the 3D view's splats stay off it (orbiting a million of them:
/// 2.6 % instead of 11.4 %, at 27 frames a second instead of 60). docs/igpu-experiment.md has the measurements. The
/// graphics card by default: drawing the interface there costs a game less than the copy does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowGpu {
    IntegratedGpu,
    #[default]
    GraphicsCard,
}

/// When the window's 3D view draws on the processor's integrated GPU while the window draws on the graphics card: only
/// its frames reach the graphics card, as pictures the window shows. Orbiting a million splats then takes a GPU-bound
/// game on an RTX 4080 about what the interface does instead of a tenth of its frames, but moves at about 27 frames a
/// second instead of 60 (docs/igpu-experiment.md). By default only while VRChat runs: without a game there is nothing
/// to spare the graphics card for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ViewGpu {
    #[default]
    WhilePlaying,
    Always,
    Never,
}

/// A 3D picture's length: a gentle 1 s sweep, or 4 or 8 s around the people in it and through the room (with no depth frames to go by, 4 s that circle you and fly 10 m out every way, or 8 s that also circle
/// four points 8 m away).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Photo3dLength {
    Quick,
    #[default]
    Standard,
    Full,
}

/// What a 3D picture is of (`crate::picture`): the flight's time, who is left out of the picture, and what training
/// spends its steps on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PictureMode {
    /// Most of the flight around the people in the picture.
    #[default]
    People,
    /// Most of the flight through the place, the avatars left out of the picture.
    World,
}

/// How often N4N0's camera rig takes its six views during a recording (the app's own flights, 3D pictures and scans,
/// leave it alone).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RigViews {
    #[serde(rename = "off")]
    Off,
    #[serde(rename = "every_2s")]
    Every2s,
    #[default]
    #[serde(rename = "every_3s")]
    Every3s,
    #[serde(rename = "every_5s")]
    Every5s,
}

impl RigViews {
    /// The shortest time between two of the rig's moments, `None` when it is off.
    pub fn every(self) -> Option<std::time::Duration> {
        let seconds = match self {
            RigViews::Off => return None,
            RigViews::Every2s => 2,
            RigViews::Every3s => 3,
            RigViews::Every5s => 5,
        };
        Some(std::time::Duration::from_secs(seconds))
    }
}

/// Walk boost (the SteamVR overlay): while the stick VRChat walks with is pushed, the play space is dragged the same
/// way, so the avatar covers more ground. The chaperone stays on the room's walls.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WalkBoostSettings {
    pub enabled: bool,
    /// 0 to 1: how much faster, up to [`WalkBoostSettings::MAX_EXTRA`] times VRChat's running speed on top of it.
    pub strength: f32,
    /// The hand whose stick VRChat walks with.
    pub hand: Hand,
    /// Which way "forward" is: where the head looks (VRChat's default) or where that hand points.
    pub follow: Follow,
    /// Through Orbiters - N4N0's SteamVR driver, which moves every device's pose, when it runs: other applications that move
    /// the play space then add up with the walk. Off, or without the driver, the play space itself moves, as it used to.
    pub through_driver: bool,
    /// Stays on when N4N0 connects to SteamVR again (a SteamVR start, the app's start): off by default, so that it is never
    /// found on by surprise in a new session (batch 1203: a friend found it "stuck on").
    pub keep_on: bool,
}

impl WalkBoostSettings {
    pub const MAX_EXTRA: f32 = 2.0;

    /// Whether it is turned off as N4N0 connects to SteamVR: on, and not kept on.
    pub fn off_at_start(&self) -> bool {
        self.enabled && !self.keep_on
    }
}

impl Default for WalkBoostSettings {
    fn default() -> Self {
        Self { enabled: false, strength: 0.5, hand: Hand::Left, follow: Follow::Head, through_driver: true, keep_on: false }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hand {
    #[default]
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Follow {
    #[default]
    Head,
    Hand,
}

/// N4N0, the Orbiters companion (contracts `Docs/n4n0.md`): its helpers, and its assistant.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct N4n0Settings {
    /// N4N0's helpers run: the text panel, the AFK message, held and carried parameters, saved videos.
    pub enabled: bool,
    /// N4N0's assistant: listening and answers. Off, N4N0 is a tool without AI: nothing is transcribed or sent.
    pub assistant: bool,
    /// Listen for the wake word in everything the microphone hears. Sentences are transcribed on this computer; only
    /// those that start with a wake word go further.
    pub wake_word: bool,
    /// The words that wake N4N0 at the start of a sentence ("hey", "ok" or "dis" before them are fine).
    pub wake_words: Vec<String>,
    /// Mute VRChat's microphone while the menu's Talk button is held, so the sentence for N4N0 stays out of the world.
    pub mute_while_talking: bool,
    /// Microphone N4N0 listens to (endpoint id; empty for the Windows default).
    pub mic_device: String,
    /// Milliseconds between two steps of the text panel (VRChat loses faster ones for other players).
    pub text_step_ms: u64,
    /// While VRChat says you are away, the panel shows `afk_message`.
    pub afk_message_enabled: bool,
    pub afk_message: String,
    /// Parameters whose values follow you to your next avatar (GoGoLoco's pose and height by default).
    pub carry_parameters: Vec<String>,
    /// An explicit choice leaves the configured carry list intact. No choice means on.
    pub carry_pose: Option<bool>,
    /// Parameters held at a value: put back whenever something else changes them.
    pub pins: Vec<Pin>,
    /// Calls with VRChat friends who have Orbiters and N4N0 too (contracts `Docs/n4n0-calls.md`): presence and the
    /// friends this computer's VRCX and VRCNext know go to Orbiters (as hashes) while on.
    pub calls: bool,
    /// Calls may go straight between the two computers (a little faster on one network), each side then seeing the
    /// other's addresses. Off, they go through the relay, which shows the friend only its own.
    pub direct_calls: bool,
    /// A call rings (batch 1237): what the person hears while they call and when they are called, and how loud (0 … 1).
    pub call_ring: bool,
    pub call_ring_volume: f32,
    /// N4N0's menu (fast walk, YouTube, calls, a 3D picture): what opens it, the keyboard's letters.
    pub menu: MenuSettings,
    /// The controllers' touchpads and sticks go to the avatar's N4N0 input parameters (contracts `Docs/n4n0-input.md`),
    /// when it has them.
    pub controller_input: bool,
    /// Videos played on the hand players of people near you play for you too, in time with theirs, at half volume within
    /// 4 m (batch 1214, D9). Their screens are read from your view in the headset; nothing else of it leaves this computer.
    pub watch_around: bool,
    /// Let the avatar's optional Light cast the playing video's colours.
    pub player_room_light: bool,
    /// Percentage of the video light cast on nearby surfaces, from 0 to 200.
    pub player_light_strength: u8,
    /// Match the headset picture to the light around the hand player.
    pub player_adapt_light: bool,
    /// In VRChat's desktop mode on Windows, lay the video over the avatar's own screen in VRChat's window (batch 1292). No page offers it:
    /// it stays off until it has been seen in VRChat.
    pub player_on_desktop: bool,
}

impl N4n0Settings {
    /// Whether carrying the avatar's locomotion pose across avatar switches is enabled.
    /// The separate list of parameters is not an implicit opt-out.
    pub fn keep_pose(&self) -> bool {
        self.carry_pose.unwrap_or(true)
    }

    /// Enables or disables carrying the avatar's locomotion pose across avatar switches.
    pub fn set_keep_pose(&mut self, on: bool) {
        self.carry_pose = Some(on);
    }
}

/// What opens N4N0's menu: in the SteamVR overlay, or on the avatar's projected screen when the N4N0 prop has one (the
/// "Replace Orbiters overlay" option of N4N0 in My Avatar). Opening it also starts N4N0 listening.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MenuSettings {
    /// The SteamVR controller binding "Open N4N0's menu" (bound to nothing by default: a button is chosen in SteamVR's
    /// controller settings for Orbiters).
    pub button: bool,
    /// Saying the wake word on its own ("Nano!", N4N0 said aloud) while the wake word is on.
    pub wake_word: bool,
    /// Touching N4N0 with a hand.
    pub touch: bool,
    /// The search keyboard's letters.
    pub keyboard: KeyboardLayout,
    /// How the overlay's menu looks (N4N0's screen has its own Look in My Avatar).
    pub look: MenuLook,
    /// How large N4N0's projected screen is (screens of version 7: `N4N0/Screen/Size`).
    pub screen_size: ScreenSize,
}

impl Default for MenuSettings {
    fn default() -> Self {
        Self { button: true, wake_word: true, touch: true, keyboard: KeyboardLayout::Auto, look: MenuLook::Modern, screen_size: ScreenSize::Medium }
    }
}

/// How large N4N0's projected screen is, everyone seeing it so.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScreenSize {
    Small,
    #[default]
    Medium,
    Large,
    Larger,
}

impl ScreenSize {
    /// Times the screen's own size.
    pub fn scale(self) -> f32 {
        match self {
            ScreenSize::Small => 0.75,
            ScreenSize::Medium => 1.0,
            ScreenSize::Large => 1.3,
            ScreenSize::Larger => 1.6,
        }
    }
}

/// How Orbiters' window and overlay pages are drawn:
/// - `Optimized` (serialized as `"lite"`): ultra-lightweight mode (~10× lower resource usage & frame generation time)
///   keeping every feature and staying visually close to Orbiters' look.
/// - `Normal` (default; also accepts legacy `"optimized"` from earlier versions): standard Orbiters look with still
///   overlay background, full resolution, squircles, blur, and springs.
/// - `BestLook`: plays the window's animated background opening on each menu/page open, lays All tools and page heads
///   on dark frosted glass, and keeps closed parts longer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MenuRendering {
    #[serde(rename = "lite")]
    Optimized,
    #[default]
    #[serde(alias = "optimized")]
    Normal,
    BestLook,
}

impl MenuRendering {
    #[inline]
    pub const fn is_optimized(self) -> bool {
        matches!(self, Self::Optimized)
    }

    #[inline]
    pub const fn is_best(self) -> bool {
        matches!(self, Self::BestLook)
    }
}

/// How N4N0's menu looks: Orbiters' own, or a green phosphor terminal (`orbiters_n4n0_core::menu::retro`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MenuLook {
    #[default]
    Modern,
    Retro,
}

/// The order of the letters on N4N0's keyboard.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyboardLayout {
    /// As this computer's keyboard: AZERTY for French and Belgian layouts, QWERTY otherwise.
    #[default]
    Auto,
    Qwerty,
    Azerty,
}

/// A parameter held at a value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pin {
    pub parameter: String,
    pub value: crate::osc::OscValue,
}

/// GoGoLoco's parameters that hold a pose, its height and its puppet: carried to the next avatar. `VRCEmote` (the
/// pose itself) is carried only to an avatar that has GoGoLoco too.
pub const GOGOLOCO_PARAMETERS: &[&str] = &[
    "VRCEmote",
    "Go/Stationary",
    "Go/StandIdle",
    "Go/CrouchIdle",
    "Go/ProneIdle",
    "Go/Float",
    "Go/Height",
    "Go/PuppetX",
    "Go/PuppetY",
    "Go/Horizon",
    "Go/Locomotion",
    "Go/PoseRadius",
    "Go/PoseY",
];

/// This computer's locale name (`ja-JP`), empty when it says none.
fn computer_locale() -> String {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetUserDefaultLocaleName(name: *mut u16, length: i32) -> i32;
        }
        let mut name = [0u16; 85];
        // SAFETY: the buffer holds LOCALE_NAME_MAX_LENGTH (85) UTF-16 units, the length the call is given.
        let n = unsafe { GetUserDefaultLocaleName(name.as_mut_ptr(), name.len() as i32) };
        if n > 1 {
            return String::from_utf16_lossy(&name[..(n - 1) as usize]);
        }
    }
    ["LC_ALL", "LC_CTYPE", "LANG"].iter().find_map(|v| std::env::var(v).ok().filter(|s| !s.is_empty())).unwrap_or_default()
}

impl Default for N4n0Settings {
    fn default() -> Self {
        Self {
            enabled: true,
            assistant: true,
            wake_word: false,
            wake_words: vec!["nano".into()],
            mute_while_talking: true,
            mic_device: String::new(),
            text_step_ms: 300,
            afk_message_enabled: false,
            afk_message: "Away for a moment, back soon!".into(), // i18n: not shown (a saved text the person edits, sent to VRChat in the chatbox: it stays what was typed)
            carry_pose: None,
            carry_parameters: GOGOLOCO_PARAMETERS.iter().map(|s| s.to_string()).collect(),
            pins: Vec::new(),
            calls: false,
            direct_calls: false,
            call_ring: true,
            call_ring_volume: 0.6,
            menu: MenuSettings::default(),
            controller_input: true,
            watch_around: true,
            player_room_light: false,
            player_light_strength: 100,
            player_adapt_light: true,
            player_on_desktop: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyframeSettings {
    /// Metres the camera must move before the next keyframe.
    pub min_translation: f32,
    /// Degrees the camera must turn before the next keyframe.
    pub min_rotation_deg: f32,
    /// Seconds after which a keyframe is taken anyway.
    pub max_interval_s: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OscSettings {
    pub enabled: bool,
    /// Port VRChat listens on (camera and HUD messages are sent there).
    pub vrchat_port: u16,
    /// Record every avatar parameter VRChat sends (face tracking, gestures, visemes, locomotion) with sessions.
    pub record_parameters: bool,
    /// While recording from Spout, open VRChat's camera in Stream mode with Spout Stream on (OSC), and put it back
    /// as it was afterwards.
    pub drive_camera: bool,
    /// Which VRChat on the network the app talks with, where VRChat does not run on this computer
    /// ([`crate::osc::VRCHAT_RUNS_HERE`]).
    pub remote: crate::lan::Wanted,
}

/// What a session records besides the frames (avatar parameters are under [`OscSettings`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PerformanceSettings {
    /// Record the microphone (the person's voice).
    pub record_mic: bool,
    /// Microphone endpoint id; empty for the Windows default.
    pub mic_device: String,
    /// Record what VRChat plays (world sounds, other players' voices).
    pub record_game_audio: bool,
    /// Record SteamVR headset, controller and tracker poses (body movement).
    pub record_tracking: bool,
    /// Samples per second of the tracking stream.
    pub tracking_rate_hz: f32,
}

impl Default for PerformanceSettings {
    fn default() -> Self {
        Self { record_mic: false, mic_device: String::new(), record_game_audio: false, record_tracking: true, tracking_rate_hz: 90.0 }
    }
}

impl Default for KeyframeSettings {
    fn default() -> Self {
        Self { min_translation: 0.3, min_rotation_deg: 15.0, max_interval_s: 2.0 }
    }
}

impl Default for OscSettings {
    fn default() -> Self {
        Self { enabled: true, vrchat_port: 9000, record_parameters: true, drive_camera: true, remote: Default::default() }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            sessions_dir: crate::paths::default_sessions_dir(),
            raw_captures_dir: crate::paths::default_raw_captures_dir(),
            capture_mode: CaptureMode::RecordOnly,
            storage_quality: StorageQuality::High,
            spout_sender: String::new(),
            keyframes: KeyframeSettings::default(),
            storage_limit_gb: 200.0,
            vrchat_pictures_mb: 256,
            osc: OscSettings::default(),
            performance: PerformanceSettings::default(),
            split_on_world_change: true,
            reduce_motion: false,
            appearance: Default::default(),
            close_minimized_window: true,
            steamvr_overlay: true,
            n4n0: N4n0Settings::default(),
            world_performance: false,
            world_sharing: true,
            consent: ConsentSettings::default(),
            walk_boost: WalkBoostSettings::default(),
            booster: BoosterSettings::default(),
            photo_3d: Photo3dLength::default(),
            photo_3d_mode: PictureMode::default(),
            photo_3d_timer: 0,
            reconstruct_while_playing: WhilePlaying::default(),
            improve_while_away: true,
            window_gpu: WindowGpu::default(),
            view_gpu: ViewGpu::default(),
            startup: StartupSettings::default(),
            development: false,
            update_channel: None,
            every_nightly: false,
            tracking: TrackingSettings::default(),
            vr_space: VrSpaceSettings::default(),
            rig_views: RigViews::default(),
            coverage_overlay: CoverageOverlay::default(),
            floating: FloatingSettings::default(),
            explorer: ExplorerSettings::default(),
            language: None,
            language_unsent: false,
            orbit: OrbitSettings::default(),
            dolly_streams: false,
            photos_layout: GalleryLayout::default(),
            photos_card_size: 1.0,
            groups_graph_3d: false,
            groups_graph_placement: Default::default(),
            db_backup_dir: None,
            other_tools: OtherToolsSettings::default(),
            picture_folders: Vec::new(),
            status_details_open: false,
            sounds: SoundSettings::default(),
            quick_clean_choice: None,
            vr_audio: VrAudioSettings::default(),
            experimental: ExperimentalSettings::default(),
            translate: TranslateSettings::default(),
            usage: UsageSettings::default(),
            diagnostics: DiagnosticsSettings::default(),
            mismatch: MismatchSettings::default(),
            launch: crate::vrchat_launch::LaunchSettings::default(),
            avatar_gun: AvatarGunSettings::default(),
            devices: DevicesSettings::default(),
            events: EventsSettings::default(),
            home: HomeSettings::default(),
            video: crate::video::VideoSettings::default(),
            flight_recorder: false,
            calibration_check: false,
            calibration_check_last: None,
            splat_timings: false,
            avatar_in_vr: true,
            avatar_in_vr_default: true,
            avatar_in_vr_speaks: true,
            avatar_in_vr_face: true,
            new_year: Default::default(),
            vr_start: crate::vr_start::VrStartSettings::default(),
        }
    }
}

impl Settings {
    /// Reads the settings: a field that does not fit (hand-edited, or written by a newer version) gets its default
    /// and every other keeps its value ([`crate::json_lenient`]). Such a file is first kept beside as
    /// `settings.json.bad-<time>`, so that the next save loses nothing for good. No file gives the defaults.
    ///
    /// A file of an earlier version is read as today's and stays as it is: the window, the overlay and the helper programs read it within a
    /// second of the service, which alone saves it ([`Settings::load_to_keep`]), and a reader's write could take a change saved meanwhile.
    pub fn load_from(path: &Path) -> Self {
        Self::read_from(path).0
    }

    /// [`Settings::load_from`], for the one process that saves these settings (the service, one at a time): a file of an earlier version is
    /// written at once under today's names, before anything else here saves.
    pub fn load_to_keep(path: &Path) -> Self {
        let (settings, migrated) = Self::read_from(path);
        // Not after a read that failed: what this process holds is the defaults still, and a save here would be taken for what it holds, so that
        // its next one put those defaults over the person's settings (batch 1311). The next save or start writes today's names.
        if migrated && was_loaded_unreadable(path).is_none() {
            if let Err(e) = settings.save_to(path) {
                eprintln!("settings: {}: {e:#}", path.display());
            }
        }
        settings
    }

    /// The settings, and whether the file is of an earlier version.
    fn read_from(path: &Path) -> (Self, bool) {
        // Older versions rewrite the JSON without automatic_sync. A separate
        // opt-out survives that rewrite and also a temporarily absent file.
        let off = path.with_extension("device-sync-off").try_exists().unwrap_or(true);
        let text = match crate::read_text(path) {
            Ok(Some(text)) => text,
            Ok(None) => {
                let mut settings = Self::default();
                settings.devices.sync &= !off;
                settings.microphone_told_beside(path);
                settings.avatar_chosen_before("", path);
                known_until_unreadable(path, &settings);
                return (settings, false);
            }
            Err(e) => {
                // Unreadable for now: the defaults, until a save, which puts its changes on the file as it reads then
                // ([`Settings::save_to`]) rather than these defaults over it.
                eprintln!("settings: {}: {e}", path.display());
                crate::keep_aside(path);
                loaded_unreadable(path);
                return (Self::unread(), false);
            }
        };
        // A later read that works does NOT end the unreadable state: what this process holds (the service's live
        // settings) is still the defaults, and a save must go onto the person's file ([`Settings::save_to`]).
        let (mut settings, dropped, migrated) = Self::parse(&text);
        if !settings.devices.sync && !off && dropped.is_empty() {
            // Carry forward explicit choices made before the marker existed.
            if let Err(e) = crate::write_atomic(&path.with_extension("device-sync-off"), b"off") {
                crate::log_warn!("settings: could not keep the device opt-out ({e})", e = e); // i18n: not shown (diagnostic)
            }
        }
        settings.devices.sync &= !off;
        settings.microphone_told_beside(path);
        settings.avatar_chosen_before(&text, path);
        known_until_unreadable(path, &settings);
        if !dropped.is_empty() {
            let aside = crate::keep_aside(path);
            eprintln!("settings: {} left at their default ({}), the file kept as {:?}", dropped.join(", "), path.display(), aside);
        }
        (settings, migrated)
    }

    /// The avatar in SteamVR where `text` was written by a version that had it off for everybody. Such a version may be older than one that ran
    /// here and leaves out that it is on by default since: the choice made then is kept beside, and an off after it is a choice. Without that,
    /// an off is a choice of whoever wore it before ([`wore_it`]).
    fn avatar_chosen_before(&mut self, text: &str, path: &Path) {
        if text.contains("\"avatar_in_vr_default\"") {
            return;
        }
        let beside = crate::read_text(&path.with_extension(AVATAR_CHOSEN)).ok().flatten();
        let saved = serde_json::from_str::<serde_json::Value>(text).ok().and_then(|v| v.get("avatar_in_vr").cloned());
        self.avatar_in_vr &= match saved {
            Some(serde_json::Value::Bool(on)) => on || (beside.is_none() && !wore_it(path)),
            // (nothing that reads as a switch: off, as one that did not read is)
            Some(_) => false,
            None => beside.is_none_or(|kept| kept.trim() == "on"),
        };
    }

    /// An older version writes the settings without what the person was told of their videos' microphone and what they chose then: both are kept
    /// beside, so that it is not told again and an off stays off.
    fn microphone_told_beside(&mut self, path: &Path) {
        if let (false, Ok(Some(kept))) = (self.video.microphone_told, crate::read_text(&path.with_extension(MICROPHONE_TOLD))) {
            (self.video.microphone_told, self.video.microphone) = (true, kept.trim() == "on");
        }
    }

    pub fn load() -> Self {
        Self::load_from(&crate::paths::settings_file())
    }

    /// [`Settings::load_to_keep`], of this computer's settings: the service's.
    pub fn load_as_service() -> Self {
        Self::load_to_keep(&crate::paths::settings_file())
    }

    /// The settings in `text` as [`crate::json_lenient`] reads them, a statistics switch that did not read off, never on
    /// by default (the person may have turned it off; PRIV-12); with the fields left out.
    pub(crate) fn parse(text: &str) -> (Self, Vec<String>, bool) {
        let Ok(mut input) = crate::json_document(text) else {
            return (Self::unread(), vec!["(not JSON)".into()], false);
        };
        let migrated = migrate_fields(&mut input);
        let (mut settings, dropped) = crate::json_lenient_value::<Self>(input);
        if dropped.iter().any(|d| d == "usage" || d == "usage.enabled" || d == "(not JSON)") {
            settings.usage.enabled = false;
        }
        if dropped.iter().any(|d| d == "world_sharing" || d == "(not JSON)") {
            settings.world_sharing = false;
        }
        if dropped.iter().any(|d| d == "diagnostics" || d == "diagnostics.enabled" || d == "(not JSON)") {
            settings.diagnostics.enabled = false;
        }
        if dropped.iter().any(|d| d == "devices" || d == "devices.automatic_sync" || d == "(not JSON)") {
            settings.devices.sync = false;
        }
        if dropped.iter().any(|d| d == "avatar_in_vr") {
            settings.avatar_in_vr = false;
        }
        if dropped.iter().any(|d| d == "video" || d == "video.microphone" || d == "(not JSON)") {
            settings.video.microphone = false;
        }
        (settings, dropped, migrated)
    }

    /// The language a program of its own (the call, capture and speech workers) speaks: the one these settings hold (what the account gave
    /// or the person picked), else this computer's, English where the website has no such language. The app does the same for itself
    /// (`orbiters-desktop`'s `language` module) and follows a change at once; a program started here speaks the language it started in,
    /// so that what it reports (`tr!` in its messages) reads as the window it reports to does.
    pub fn language_wanted(&self) -> orbiters_i18n::Language {
        let from_settings = self.language.as_deref().and_then(orbiters_i18n::normalize);
        from_settings.or_else(|| orbiters_i18n::Language::of_computer(&computer_locale())).unwrap_or(orbiters_i18n::Language::En)
    }

    /// Makes this program speak the language the saved settings ask for ([`Settings::language_wanted`]).
    pub fn speak_saved_language() {
        orbiters_i18n::set_language(Self::load().language_wanted());
    }

    /// Writes the whole file at once ([`crate::write_atomic`]): a crash, a power cut or another save at the same time
    /// leaves the old settings or the new ones. When this process could not read the file (these settings started
    /// from the defaults), what differs from the defaults is put on the file as it reads now, and while it still
    /// cannot be read nothing is written.
    pub fn save_to(&self, path: &Path) -> anyhow::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let rebased;
        let settings = if let Some(kept) = was_loaded_unreadable(path) {
            match crate::read_text(path) {
                Ok(Some(text)) => {
                    // The person's file is kept beside, whole, before anything is written over it the first time;
                    // without that copy nothing is written.
                    if !kept {
                        let Some(aside) = crate::keep_aside(path) else {
                            let why = orbiters_i18n::tr("no copy of it could be kept beside it");
                            anyhow::bail!("{}", orbiters_i18n::tr!("{path} could not be read, and is not replaced by defaults: {error}", path = path.display(), error = why));
                        };
                        eprintln!("settings: {} kept as {} before the first save onto it", path.display(), aside.display());
                        set_kept_aside(path);
                    }
                    let (mut on_disk, _, _) = Self::parse(&text);
                    on_disk.avatar_chosen_before(&text, path);
                    rebased = self.changes_onto(on_disk, &baseline(path));
                    &rebased
                }
                Ok(None) => self,
                Err(e) => anyhow::bail!("{}", orbiters_i18n::tr!("{path} could not be read, and is not replaced by defaults: {error}", path = path.display(), error = e)),
            }
        } else {
            self
        };
        if settings.video.microphone_told {
            let (beside, now) = (path.with_extension(MICROPHONE_TOLD), if settings.video.microphone { "on" } else { "off" });
            if crate::read_text(&beside).ok().flatten().as_deref() != Some(now) {
                crate::write_atomic(&beside, now.as_bytes())?;
            }
        }
        let opt_out = path.with_extension("device-sync-off");
        if !settings.devices.sync && !opt_out.try_exists()? {
            crate::write_atomic(&opt_out, b"off")?;
        }
        crate::write_atomic(path, serde_json::to_string_pretty(settings)?.as_bytes())?;
        let (beside, now) = (path.with_extension(AVATAR_CHOSEN), if settings.avatar_in_vr { "on" } else { "off" });
        if settings.avatar_in_vr_default && crate::read_text(&beside).ok().flatten().as_deref() != Some(now) {
            if let Err(e) = crate::write_atomic(&beside, now.as_bytes()) {
                crate::log_warn!("settings: could not keep the choice about the avatar in SteamVR ({e})", e = e); // i18n: not shown (diagnostic)
            }
        }
        // Only a switch back on can clear it, and only after the save succeeds.
        if settings.devices.sync && self.devices.sync && KNOWN.locked().get(path).is_some_and(|s| !s.devices.sync) {
            match std::fs::remove_file(opt_out) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                _ => {}
            }
        }
        // What this process holds is now on the file: the next save puts on it what changed since THIS one (a switch
        // turned on and then off again is off; night4, verify2).
        saved(path, self);
        Ok(())
    }

    /// What a process holds when its settings file could not be read: the defaults, the statistics off (a person
    /// may have turned them off, and nothing tells it now; PRIV-12).
    fn unread() -> Self {
        let mut s = Self::default();
        s.usage.enabled = false;
        s.world_sharing = false;
        s.diagnostics.enabled = false;
        s.devices.sync = false;
        s.video.microphone = false;
        s.avatar_in_vr = false;
        s
    }

    /// `base` with what these settings change from `start` (what this process last knew the file to hold: its last
    /// read before the file became unreadable, what it last saved, else [`Settings::unread`]), at any depth.
    fn changes_onto(&self, base: Self, start: &serde_json::Value) -> Self {
        let (Ok(mine), defaults, Ok(mut out)) = (serde_json::to_value(self), start.clone(), serde_json::to_value(&base)) else {
            return base;
        };
        /// Puts onto `out` each leaf of `mine` that differs from `start`, at any depth (one menu choice changed leaves
        /// the menu's others as the file has them).
        fn merge(mine: &serde_json::Value, start: Option<&serde_json::Value>, out: &mut serde_json::Value) {
            if start == Some(mine) {
                return;
            }
            match (mine.as_object(), start.and_then(|s| s.as_object()), out.as_object_mut()) {
                (Some(mine), Some(start), Some(target)) => {
                    for (key, value) in mine {
                        let slot = target.entry(key.clone()).or_insert(serde_json::Value::Null);
                        if slot.is_null() && !start.contains_key(key) {
                            *slot = value.clone();
                        } else {
                            merge(value, start.get(key), slot);
                        }
                    }
                }
                _ => *out = mine.clone(),
            }
        }
        merge(&mine, Some(&defaults), &mut out);
        serde_json::from_value(out).unwrap_or(base)
    }

    pub fn save(&self) -> anyhow::Result<()> {
        self.save_to(&crate::paths::settings_file())
    }

    /// These settings with what `patch` changes: a JSON object of the fields to change and their values, a section as
    /// an object of its own changed fields (`{"n4n0": {"wake_word": true}}`; a list, the pins say, is replaced whole).
    /// Each field goes onto the settings as they are, so whatever else changed meanwhile stays; a field the settings do
    /// not have, or a value that does not fit it, is left out. Returns the settings and the fields left out.
    pub fn patched(&self, patch: &serde_json::Value) -> (Settings, Vec<String>) {
        let (Ok(mut current), Some(fields)) = (serde_json::to_value(self), patch.as_object()) else { return (self.clone(), vec!["(not an object)".into()]) };
        // The values to set, by path: a section is walked into while the settings have a section there too.
        let mut changes = Vec::new();
        let mut todo: Vec<(Vec<String>, &serde_json::Value)> = fields.iter().map(|(k, v)| (vec![k.clone()], v)).collect();
        while let Some((path, value)) = todo.pop() {
            match (value.as_object(), field(&current, &path).is_some_and(serde_json::Value::is_object)) {
                (Some(inner), true) => todo.extend(inner.iter().map(|(k, v)| ([path.as_slice(), std::slice::from_ref(k)].concat(), v))),
                _ => changes.push((path, value)),
            }
        }
        changes.sort_by(|a, b| a.0.cmp(&b.0));
        let mut left_out = Vec::new();
        for (path, value) in changes {
            let mut candidate = current.clone();
            match field_mut(&mut candidate, &path) {
                Some(slot) => *slot = value.clone(),
                None => {
                    left_out.push(path.join("."));
                    continue;
                }
            }
            if serde_json::from_value::<Settings>(candidate.clone()).is_ok() {
                current = candidate;
            } else {
                left_out.push(path.join("."));
            }
        }
        (serde_json::from_value(current).unwrap_or_else(|_| self.clone()), left_out)
    }
}

impl Settings {
    /// What changed from these settings to `other`, as a patch for [`Settings::patched`]: the changed fields, a section
    /// as an object of its own changed fields, a list or a text whole, and `null` for a value `other` no longer has.
    /// A window that changed its copy sends this rather than the copy: `base.patched(&base.diff(&mine))` is `mine`,
    /// and on settings that changed meanwhile it changes only what the window did.
    pub fn diff(&self, other: &Settings) -> serde_json::Value {
        let empty = || serde_json::Value::Object(serde_json::Map::new());
        match (serde_json::to_value(self), serde_json::to_value(other)) {
            (Ok(a), Ok(b)) => changed(&a, &b).unwrap_or_else(empty),
            _ => empty(),
        }
    }
}

/// `b` where it differs from `a`: objects field by field, keeping only what changed; anything else whole.
fn changed(a: &serde_json::Value, b: &serde_json::Value) -> Option<serde_json::Value> {
    use serde_json::Value;
    if a == b {
        return None;
    }
    let (Value::Object(a), Value::Object(b)) = (a, b) else { return Some(b.clone()) };
    let mut fields: serde_json::Map<String, Value> =
        b.iter().filter_map(|(k, v)| match a.get(k) { Some(old) => changed(old, v).map(|c| (k.clone(), c)), None => Some((k.clone(), v.clone())) }).collect();
    fields.extend(a.keys().filter(|k| !b.contains_key(*k)).map(|k| (k.clone(), Value::Null)));
    Some(Value::Object(fields))
}

/// The value at `path` in a JSON object, when there is one.
fn field<'v>(value: &'v serde_json::Value, path: &[String]) -> Option<&'v serde_json::Value> {
    path.iter().try_fold(value, |v, key| v.as_object()?.get(key))
}

fn field_mut<'v>(value: &'v mut serde_json::Value, path: &[String]) -> Option<&'v mut serde_json::Value> {
    path.iter().try_fold(value, |v, key| v.as_object_mut()?.get_mut(key))
}

/// The key N4N0's section was saved under before the companion took its name (0.3.4-dev.8 and earlier).
const LEGACY_N4N0_KEY: &str = "orb";

/// The settings files this process could not read when it loaded them ([`Settings::load_from`]): it holds defaults for
/// them, which must never be saved over the real ones.
/// For the life of the process (whatever is read afterwards): the settings it started from are not the file's. The
/// value: the file has been kept beside since.
static LOADED_UNREADABLE: std::sync::Mutex<std::collections::BTreeMap<PathBuf, bool>> = std::sync::Mutex::new(std::collections::BTreeMap::new());

fn loaded_unreadable(path: &Path) {
    LOADED_UNREADABLE.locked().entry(path.to_path_buf()).or_insert(false);
}

/// What this process last knew each settings file to hold: what it read while the file could still be read, then what
/// it saved. What a save after a failed read puts on the file is what changed since then (night4, verify2: never "since
/// the start-up defaults", which turned a switch the person turned back off on again).
static KNOWN: std::sync::Mutex<std::collections::BTreeMap<PathBuf, Settings>> = std::sync::Mutex::new(std::collections::BTreeMap::new());

/// A read that worked: what the file holds, while it never failed to read in this process (a read after a failure is
/// no knowledge of what this process holds).
fn known_until_unreadable(path: &Path, settings: &Settings) {
    if was_loaded_unreadable(path).is_some() {
        return;
    }
    saved(path, settings);
}

fn saved(path: &Path, settings: &Settings) {
    KNOWN.locked().insert(path.to_path_buf(), settings.clone());
}

/// What a save onto the file as it reads puts what changed from: what this process last knew it to hold, else the
/// defaults it started from.
fn baseline(path: &Path) -> serde_json::Value {
    let known = KNOWN.locked().get(path).cloned();
    serde_json::to_value(known.unwrap_or_else(Settings::unread)).unwrap_or_default()
}

fn set_kept_aside(path: &Path) {
    LOADED_UNREADABLE.locked().insert(path.to_path_buf(), true);
}

/// Whether this process loaded `path` unreadable, and if so whether the file was kept beside since.
fn was_loaded_unreadable(path: &Path) -> Option<bool> {
    LOADED_UNREADABLE.locked().get(path).copied()
}

fn migrate_fields(value: &mut serde_json::Value) -> bool {
    let Some(fields) = value.as_object_mut() else { return false };
    let legacy = fields.remove(LEGACY_N4N0_KEY);
    let moved = legacy.is_some();
    if let Some(legacy) = legacy {
        fields.entry("n4n0").or_insert(legacy);
    }
    let rendered = cfg!(target_os = "macos") && saved_on_a_mac(fields) && fields.get_mut("launch").is_some_and(earlier_render_default);
    let held = fields.get_mut("orbit").is_some_and(earlier_wheel_hold);
    let grab = fields.get_mut("orbit").is_some_and(earlier_grab_reposition);
    let look = fields.get_mut("appearance").is_some_and(earlier_appearance);
    let mic = fields.get_mut("video").is_some_and(earlier_microphone);
    let avatar = earlier_avatar_in_vr(fields);
    moved || rendered || held || grab || look || mic || avatar
}

/// The avatar in SteamVR saved while it was off by default (before batch 1311, no `avatar_in_vr_default`): today's default, on, once. Every file
/// said off, chosen or not; who had turned it on and off again is told by what wearing it left ([`wore_it`]). From then on an off is a choice.
fn earlier_avatar_in_vr(fields: &mut serde_json::Map<String, serde_json::Value>) -> bool {
    if fields.contains_key("avatar_in_vr_default") {
        return false;
    }
    fields.insert("avatar_in_vr".into(), true.into());
    fields.insert("avatar_in_vr_default".into(), true.into());
    true
}

/// The avatar was worn in SteamVR here before: its trackers' calibrations, kept beside the settings of whoever wore it, or the headset's graphics card, noted
/// at every start of SteamVR's with it on.
fn wore_it(settings: &Path) -> bool {
    let card = || settings == crate::paths::settings_file() && crate::paths::cache_dir().join("headset-card").exists();
    settings.with_file_name("vr-calibrations.json").exists() || card()
}

/// Beside the settings: the avatar in SteamVR is `on` or `off`, since it is on by default.
const AVATAR_CHOSEN: &str = "avatar-in-vr";

/// Beside the settings: the person was told of their videos' microphone, and has it `on` or `off`.
const MICROPHONE_TOLD: &str = "video-mic-told";

/// The videos' microphone turned on while it was off by default (`record_mic`): only a person did that, who needs no telling. An off says nothing:
/// every file had it.
fn earlier_microphone(video: &mut serde_json::Value) -> bool {
    let Some(video) = video.as_object_mut() else { return false };
    let chosen = !video.contains_key("microphone") && video.get("record_mic").and_then(serde_json::Value::as_bool) == Some(true);
    if chosen {
        video.insert("microphone".into(), true.into());
        video.insert("microphone_told".into(), true.into());
    }
    chosen
}

/// Reposition on grab saved while it was off by default (before batch 1213, no `camera_grab_reposition_default`): today's default, on, once,
/// whatever was saved then (every file wrote the default's off, chosen or not). From then on the file says the default it was saved under,
/// and what is turned off stays off.
fn earlier_grab_reposition(orbit: &mut serde_json::Value) -> bool {
    let Some(orbit) = orbit.as_object_mut() else { return false };
    if orbit.contains_key("camera_grab_reposition_default") {
        return false;
    }
    orbit.insert("camera_grab_reposition".into(), true.into());
    orbit.insert("camera_grab_reposition_default".into(), true.into());
    true
}

/// Appearance saved before its version 2 (2026-12-08): every file wrote the whole look, chosen or not. One still at that version's
/// own look (Orbiters' own face, no background, every colour Orbiters') was never changed, and takes today's (Nunito over Pattern
/// waves in the accent: Enzo, "make the Nunito font, with the 'Pattern waves' background with green background colors be the
/// default theme of orbiters N4N0"), once; any other look was chosen and stays. Either way it is version 2 from then on, so a look
/// chosen later, the earlier one included, is never taken again. A file with no appearance at all reads today's defaults.
fn earlier_appearance(appearance: &mut serde_json::Value) -> bool {
    use crate::appearance::{self, AppearanceSettings, Background, BackgroundColors, InterfaceSize, Tint};
    let Some(fields) = appearance.as_object_mut() else { return false };
    let version = fields.get("version").and_then(serde_json::Value::as_u64).unwrap_or(1);
    if version >= 2 {
        return false;
    }
    // A field it did not write was at its default then (serde's default of that version).
    let is = |name: &str, then: serde_json::Value| fields.get(name).is_none_or(|v| *v == then);
    fn json<T: Serialize>(v: &T) -> serde_json::Value {
        serde_json::to_value(v).unwrap_or_default()
    }
    let untouched = is("tint", json(&Tint::Zinc))
        && is("accent", json(&appearance::ACCENT))
        && is("font", serde_json::json!(""))
        && is("size", json(&InterfaceSize::Default))
        && is("background", json(&Background::None))
        && is("background_colors", json(&BackgroundColors::Own));
    if untouched {
        let today = AppearanceSettings::default();
        fields.insert("font".into(), today.font.into());
        fields.insert("background".into(), json(&today.background));
        fields.insert("background_colors".into(), json(&today.background_colors));
    }
    fields.insert("version".into(), appearance::VERSION.into());
    true
}

/// VR's hold for VRChat's wheel saved while its default was a guess (0.40 s, batch 1129 C): every file said it, chosen or not, and it is
/// taken for that default once and becomes VRChat's measured one (any other value was chosen and stays; 0.40 s chosen from now on stays).
fn earlier_wheel_hold(orbit: &mut serde_json::Value) -> bool {
    let Some(orbit) = orbit.as_object_mut() else { return false };
    let earlier = !orbit.contains_key("vr_wheel_hold_default") && orbit.get("vr_wheel_hold_ms").and_then(serde_json::Value::as_u64) == Some(u64::from(OrbitSettings::EARLIER_WHEEL_HOLD_MS));
    if earlier {
        orbit.insert("vr_wheel_hold_ms".into(), OrbitSettings::DEFAULT_WHEEL_HOLD_MS.into());
        orbit.insert("vr_wheel_hold_default".into(), OrbitSettings::DEFAULT_WHEEL_HOLD_MS.into());
    }
    earlier
}

/// Whether settings were last written on a Mac, as far as they can tell: by where recordings go, a folder of the computer that
/// wrote them (`/Users/…`; a PC's is `C:\\…`). Settings that do not say it are not known to be a Mac's, and are left as they are.
fn saved_on_a_mac(fields: &serde_json::Map<String, serde_json::Value>) -> bool {
    fields.get("sessions_dir").and_then(serde_json::Value::as_str).is_some_and(|dir| dir.starts_with('/') && !dir.starts_with("//"))
}

/// A Mac's Picture detail saved while its default was another: every file said it, chosen or not, and 58 % is taken for that
/// default, once (any other value was chosen; 58 % chosen from now on stays).
fn earlier_render_default(launch: &mut serde_json::Value) -> bool {
    let Some(launch) = launch.as_object_mut() else { return false };
    let earlier = !launch.contains_key("mac_render_default") && launch.get("mac_render_percent").and_then(serde_json::Value::as_u64) == Some(u64::from(crate::obelisk::EARLIER_RENDER_PERCENT));
    if earlier {
        launch.insert("mac_render_percent".into(), crate::obelisk::DEFAULT_RENDER_PERCENT.into());
        launch.insert("mac_render_default".into(), crate::obelisk::DEFAULT_RENDER_PERCENT.into());
    }
    earlier
}

/// Settings whose saved value a migration changes on purpose ([`migrate_fields`]), left out of the comparison of
/// `the_settings_of_every_earlier_version_are_read_whole`.
#[cfg(test)]
const MIGRATED: &[&str] = &[
    // Batch 1130 L: the earlier default hold (400 ms, a guess) becomes VRChat's measured 240 ms once.
    "orbit.vr_wheel_hold_ms",
    // 2026-12-08: appearance at version 1's own look becomes Nunito over Pattern waves in the accent, once, and every file version 2.
    "appearance.version",
    "appearance.font",
    "appearance.background",
    "appearance.background_colors",
    // Batch 1311: the avatar in SteamVR is on for everybody who never chose.
    "avatar_in_vr",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keep_pose_preserves_existing_carry_choices() {
        let mut custom: N4n0Settings = serde_json::from_value(serde_json::json!({"carry_parameters": ["Tail", "Go/Horizon"]})).unwrap();
        assert!(custom.keep_pose());
        assert!(N4n0Settings::default().keep_pose());
        let (patched, skipped) = Settings::default().patched(&serde_json::json!({"n4n0": {"carry_pose": false}}));
        assert!(skipped.is_empty());
        assert!(!patched.n4n0.keep_pose());
        assert!(serde_json::from_value::<N4n0Settings>(serde_json::json!({"carry_parameters": []})).unwrap().keep_pose());
        for on in [true, false] {
            custom.set_keep_pose(on);
            let restored: N4n0Settings = serde_json::from_value(serde_json::to_value(&custom).unwrap()).unwrap();
            assert_eq!(restored.keep_pose(), on);
            assert_eq!(restored.carry_parameters, ["Tail", "Go/Horizon"]);
        }
    }

    #[test]
    fn project_sharing_defaults_on_and_an_explicit_off_survives_reload() {
        let mut settings: DevicesSettings = serde_json::from_str(r#"{"keep_copies":true}"#).unwrap();
        assert!(settings.share_projects);
        settings.share_projects = false;
        let saved = serde_json::to_string(&settings).unwrap();
        let reloaded: DevicesSettings = serde_json::from_str(&saved).unwrap();
        assert!(!reloaded.share_projects);
        assert!(reloaded.sync && reloaded.keep_copies);
    }

    /// The owner, 2026-12-03: every installed version reaches the new builds with its settings. `tests/old-settings/<version>.json`
    /// is the file each family writes, made by that version's own code (its tag's `Settings`, serialized as its save does):
    /// all of it is read, nothing left at its default, and every value it wrote is still there once saved again, but for what
    /// a migration changes on purpose.
    #[test]
    fn the_settings_of_every_earlier_version_are_read_whole() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("old-settings");
        let mut read = Vec::new();
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let version = path.file_stem().unwrap().to_string_lossy().into_owned();
            let text = std::fs::read_to_string(&path).unwrap();
            let (settings, dropped, _) = Settings::parse(&text);
            assert!(dropped.is_empty(), "{version}: {dropped:?} left at their default");
            let wrote: serde_json::Value = serde_json::from_str(&text).unwrap();
            // As the app writes it (an f32 is written as its own shortest text, as it was then).
            let now: serde_json::Value = serde_json::from_str(&serde_json::to_string(&settings).unwrap()).unwrap();
            // Every value it wrote, at any depth, is the same now; a setting the app no longer has is not compared.
            fn kept(wrote: &serde_json::Value, now: &serde_json::Value, at: &str, changed: &mut Vec<String>) {
                match (wrote, now) {
                    (serde_json::Value::Object(wrote), serde_json::Value::Object(now)) => {
                        for (name, value) in wrote {
                            let at = if at.is_empty() { name.clone() } else { format!("{at}.{name}") };
                            if let Some(v) = now.get(name).filter(|_| !MIGRATED.contains(&at.as_str())) {
                                kept(value, v, &at, changed);
                            }
                        }
                    }
                    (wrote, now) if wrote != now => changed.push(format!("{at}: {wrote} -> {now}")),
                    _ => {}
                }
            }
            let mut changed = Vec::new();
            kept(&wrote, &now, "", &mut changed);
            assert!(changed.is_empty(), "{version}: {changed:#?}");
            read.push(version);
        }
        read.sort();
        assert_eq!(read.len(), 10, "{read:?}");
    }

    /// Batch 1130 L: the VR hold for VRChat's wheel saved at its earlier default (0.40 s, a guess) becomes VRChat's measured 0.24 s once; a hold
    /// chosen otherwise, or 0.40 s chosen after that, stays.
    #[test]
    fn the_earlier_default_hold_for_the_wheel_becomes_vrchats_measured_one() {
        let dir = std::env::temp_dir().join(format!("orbiters-settings-hold-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        for (saved, wanted) in [(r#"{"orbit": {"vr_wheel_hold_ms": 400}}"#, 240), (r#"{"orbit": {"vr_wheel_hold_ms": 520}}"#, 520), (r#"{"orbit": {"vr_wheel_hold_ms": 400, "vr_wheel_hold_default": 240}}"#, 400), ("{}", 240)] {
            std::fs::write(&path, saved).unwrap();
            let loaded = Settings::load_from(&path);
            assert_eq!(loaded.orbit.vr_wheel_hold_ms, wanted, "{saved}");
            assert_eq!(loaded.orbit.vr_wheel_hold_default, OrbitSettings::DEFAULT_WHEEL_HOLD_MS, "{saved}");
        }
        assert_eq!(OrbitSettings::default().wheel_hold(), std::time::Duration::from_millis(240));
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Enzo, 2026-12-08: "make the Nunito font, with the 'Pattern waves' background with green background colors be the default theme of orbiters N4N0." A new
    /// install has it; settings saved at the earlier look, never changed, take it once; a look chosen (a font, a background, its colours, the accent, the tint,
    /// the size), before or after, stays, the earlier look itself chosen again included. The earlier versions' own files (`tests/old-settings`) take it.
    #[test]
    fn the_earlier_default_look_becomes_nunito_over_pattern_waves_once() {
        use crate::appearance::{AppearanceSettings, Background, BackgroundColors, Tint, DEFAULT_BACKGROUND, DEFAULT_BACKGROUND_COLORS, DEFAULT_FONT};
        let today = |a: &AppearanceSettings| (a.font.as_str(), a.background, a.background_colors) == (DEFAULT_FONT, DEFAULT_BACKGROUND, DEFAULT_BACKGROUND_COLORS);
        assert_eq!((DEFAULT_FONT, DEFAULT_BACKGROUND, DEFAULT_BACKGROUND_COLORS), ("nunito", Background::PatternWaves, BackgroundColors::Accent));
        assert_eq!(AppearanceSettings::default().accent, crate::appearance::ACCENT, "the background's colours are Orbiters green");
        // A new install, and settings from before Appearance existed.
        assert!(today(&Settings::default().appearance) && today(&Settings::parse("{}").0.appearance));
        // Version 1's own look, as 0.3.13 wrote it: today's, once.
        let earlier = r#"{"appearance": {"version": 1, "tint": "zinc", "accent": [0, 218, 109], "font": "", "size": "default", "background": "none", "background_colors": "own", "animate": false, "animate_while_playing": false, "picture": ""}}"#;
        let (read, dropped, migrated) = Settings::parse(earlier);
        assert!(dropped.is_empty() && migrated);
        assert!(today(&read.appearance) && read.appearance.is_orbiters(), "{:?}", read.appearance);
        assert!(!read.appearance.animate, "what was not part of the look stays");
        // Saved again, it is version 2: Orbiters' own face and no background, chosen now, stay.
        let mut chosen = read.clone();
        (chosen.appearance.font, chosen.appearance.background, chosen.appearance.background_colors) = (String::new(), Background::None, BackgroundColors::Own);
        let (again, _, migrated) = Settings::parse(&serde_json::to_string(&chosen).unwrap());
        assert!(!migrated);
        assert_eq!(again.appearance, chosen.appearance);
        // Anything chosen in version 1 stays, with what was not chosen.
        for (field, value) in [("font", serde_json::json!("montserrat")), ("background", serde_json::json!("leaf-shadow")), ("background_colors", serde_json::json!("ember")), ("tint", serde_json::json!("plum")), ("accent", serde_json::json!([1, 2, 3])), ("size", serde_json::json!("large"))] {
            let mut text: serde_json::Value = serde_json::from_str(earlier).unwrap();
            text["appearance"][field] = value;
            let (read, dropped, migrated) = Settings::parse(&text.to_string());
            assert!(dropped.is_empty(), "{field}: {dropped:?}");
            assert!(migrated, "{field}: made version 2");
            assert!(!today(&read.appearance), "{field}: {:?}", read.appearance);
            assert_eq!(read.appearance.version, crate::appearance::VERSION);
        }
        let (plum, _, _) = Settings::parse(&earlier.replace(r#""tint": "zinc""#, r#""tint": "plum""#));
        assert_eq!((plum.appearance.tint, plum.appearance.font.as_str(), plum.appearance.background), (Tint::Plum, "", Background::None));
        // Through a load: written back at once as version 2, and read again unchanged.
        let dir = std::env::temp_dir().join(format!("orbiters-settings-look-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        std::fs::write(&path, earlier).unwrap();
        assert!(today(&Settings::load_to_keep(&path).appearance));
        let written: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(written["appearance"]["version"], 2);
        assert!(!Settings::parse(&std::fs::read_to_string(&path).unwrap()).2, "nothing left to move");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// COR-28: a load parses its file once, whatever it holds: today's settings, an earlier key, a field that does not fit.
    #[test]
    fn a_load_parses_its_file_once() {
        let dir = std::env::temp_dir().join(format!("orbiters-settings-parses-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        let today = serde_json::to_string_pretty(&Settings { storage_limit_gb: 7.0, ..Default::default() }).unwrap();
        let earlier = format!("{{\"storage_limit_gb\": 7, \"{LEGACY_N4N0_KEY}\": {{\"wake_word\": true}}}}");
        for text in [today, earlier, r#"{"storage_limit_gb": 7, "capture_mode": 12}"#.into()] {
            std::fs::write(&path, &text).unwrap();
            let before = crate::DOCUMENT_PARSES.get();
            assert_eq!(Settings::load_from(&path).storage_limit_gb, 7.0);
            assert_eq!(crate::DOCUMENT_PARSES.get() - before, 1, "{text}");
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Anyone's gun changes the avatar unless the person chose otherwise, the gun has no avatar until one is chosen, and no
    /// change happened yet; what was chosen is read back as saved.
    #[test]
    fn the_avatar_gun_lets_anyone_by_default() {
        let d = Settings::default();
        assert_eq!((d.avatar_gun.allow, d.avatar_gun.loaded.as_ref(), d.avatar_gun.changed_once), (AvatarGunAllow::Anyone, None, false));
        let saved: Settings = serde_json::from_value(serde_json::json!({ "avatar_gun": { "allow": "friends", "loaded": { "id": "avtr_x", "name": "Robot" } } })).unwrap();
        assert_eq!(saved.avatar_gun.allow, AvatarGunAllow::Friends);
        assert_eq!(saved.avatar_gun.loaded, Some(LoadedAvatar { id: "avtr_x".into(), name: "Robot".into(), thumbnail: String::new() }));
        for (allow, word) in [(AvatarGunAllow::Nobody, "nobody"), (AvatarGunAllow::AskFirst, "ask_first"), (AvatarGunAllow::Anyone, "anyone")] {
            assert_eq!(serde_json::to_value(allow).unwrap(), serde_json::json!(word));
        }
        let (patched, left_out) = d.patched(&serde_json::json!({ "avatar_gun": { "allow": "nobody" } }));
        assert!(left_out.is_empty(), "{left_out:?}");
        assert_eq!(patched.avatar_gun.allow, AvatarGunAllow::Nobody);
    }

    /// Batch 1213, item 3: Reposition on grab is on by default, and a file saved while it was off by default (every file then wrote
    /// `"camera_grab_reposition": false`, chosen or not: the owner's own did) takes the new default once; turned off afterwards, it stays off.
    #[test]
    fn reposition_on_grab_is_on_by_default_and_an_old_off_takes_it_once() {
        let migrated = |saved: serde_json::Value| {
            let mut value = serde_json::json!({ "orbit": saved, "avatar_in_vr_default": true });
            let changed = migrate_fields(&mut value);
            (changed, serde_json::from_value::<Settings>(value).unwrap().orbit)
        };
        // The owner's file from nightly.48.
        let (changed, orbit) = migrated(serde_json::json!({ "camera_grab_reposition": false, "camera_tiles": true }));
        assert!(changed && orbit.camera_grab_reposition && orbit.camera_grab_reposition_default);
        // Nothing saved of it at all.
        let (_, orbit) = migrated(serde_json::json!({}));
        assert!(orbit.camera_grab_reposition);
        // Turned off after the new default: kept off, and the file is not changed again.
        let (changed, orbit) = migrated(serde_json::json!({ "camera_grab_reposition": false, "camera_grab_reposition_default": true }));
        assert!(!changed && !orbit.camera_grab_reposition);
        // What today's default writes reads back the same.
        let today = serde_json::to_value(OrbitSettings::default()).unwrap();
        let (changed, orbit) = migrated(today);
        assert!(!changed && orbit == OrbitSettings::default());
    }

    #[test]
    fn the_avatar_in_steamvr_is_on_for_everyone_who_never_turned_it_off() {
        let dir = std::env::temp_dir().join(format!("orbiters-settings-avatar-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("settings.json");
        let read = |saved: &str| {
            let _ = std::fs::remove_file(file.with_extension(AVATAR_CHOSEN)); // (never had this version)
            crate::write_atomic(&file, saved.as_bytes()).unwrap();
            Settings::load_to_keep(&file)
        };
        assert!(Settings::default().avatar_in_vr);
        // A file from before says off, whether anybody touched it or not.
        let first = read(r#"{ "avatar_in_vr": false }"#);
        assert!(first.avatar_in_vr && first.avatar_in_vr_default);
        assert!(Settings::load_from(&file).avatar_in_vr, "and it was written so");
        assert!(read("{}").avatar_in_vr);
        // Turned off from now on: it stays off.
        let mut off = Settings::load_from(&file);
        off.avatar_in_vr = false;
        off.save_to(&file).unwrap();
        assert!(!Settings::load_from(&file).avatar_in_vr);
        // Worn once, and off in a file from before: they turned it off themselves. On, it stays on.
        crate::write_atomic(&dir.join("vr-calibrations.json"), b"[]").unwrap();
        assert!(!read(r#"{ "avatar_in_vr": false }"#).avatar_in_vr);
        assert!(!Settings::load_from(&file).avatar_in_vr, "for good");
        assert!(read(r#"{ "avatar_in_vr": true }"#).avatar_in_vr);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Back to an older version for a while, which writes the file without what it does not know: the choice about the avatar stays.
    #[test]
    fn the_choice_about_the_avatar_survives_an_older_version() {
        let dir = std::env::temp_dir().join(format!("orbiters-settings-avatar-older-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        // What the older version saves: everything it reads, without the fields it has not.
        let older = |without: &[&str], change: &dyn Fn(&mut serde_json::Value)| {
            let mut file: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            file.as_object_mut().unwrap().retain(|name, _| !without.contains(&name.as_str()));
            change(&mut file);
            std::fs::write(&path, file.to_string()).unwrap();
        };
        for on in [true, false] {
            Settings { avatar_in_vr: on, storage_limit_gb: 7.0, ..Default::default() }.save_to(&path).unwrap();
            older(&["avatar_in_vr_default"], &|_| {});
            let read = Settings::load_to_keep(&path);
            assert_eq!((read.avatar_in_vr, read.storage_limit_gb), (on, 7.0));
            // One from before there was an avatar.
            older(&["avatar_in_vr_default", "avatar_in_vr"], &|_| {});
            assert_eq!(Settings::load_from(&path).avatar_in_vr, on);
            // Changed in the older version: that is the choice then.
            older(&["avatar_in_vr_default"], &|file| file["avatar_in_vr"] = (!on).into());
            assert_eq!(Settings::load_to_keep(&path).avatar_in_vr, !on);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The window, the overlay and the helpers read a file of an earlier version while the service writes it as today's and saves a change.
    #[test]
    fn readers_beside_the_service_take_no_change_from_a_file_of_an_earlier_version() {
        let dir = std::env::temp_dir().join(format!("orbiters-settings-together-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        std::fs::write(&path, r#"{ "storage_limit_gb": 7, "avatar_in_vr": false }"#).unwrap();
        let before = std::fs::read_to_string(&path).unwrap();
        assert!(Settings::load_from(&path).avatar_in_vr);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before, "a reader writes nothing");
        assert!(!path.with_extension(AVATAR_CHOSEN).exists());
        let over = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|s| {
            for _ in 0..3 {
                s.spawn(|| {
                    while !over.load(std::sync::atomic::Ordering::Relaxed) {
                        assert_eq!(Settings::load_from(&path).storage_limit_gb, 7.0);
                    }
                });
            }
            let mut live = Settings::load_to_keep(&path);
            live.avatar_in_vr = false;
            live.save_to(&path).unwrap();
            for n in 0..20 {
                live.picture_folders = vec![PathBuf::from(format!("I:/{n}"))];
                live.save_to(&path).unwrap();
            }
            over.store(true, std::sync::atomic::Ordering::Relaxed);
        });
        let after = Settings::load_from(&path);
        assert_eq!((after.avatar_in_vr, after.storage_limit_gb, after.picture_folders), (false, 7.0, vec![PathBuf::from("I:/19")]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A file from before that could not be read at the start: who had turned the avatar off keeps it off, also through the save that comes then.
    #[cfg(windows)]
    #[test]
    fn an_avatar_turned_off_stays_off_after_a_file_that_could_not_be_read() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = std::env::temp_dir().join(format!("orbiters-settings-avatar-locked-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        std::fs::write(&path, r#"{ "storage_limit_gb": 7, "avatar_in_vr": false }"#).unwrap();
        std::fs::write(dir.join("vr-calibrations.json"), "[]").unwrap();
        let lock = std::fs::OpenOptions::new().read(true).share_mode(0).open(&path).unwrap();
        let mut live = Settings::load_from(&path);
        drop(lock);
        live.dolly_streams = true;
        live.save_to(&path).unwrap();
        let after = Settings::load_from(&path);
        assert!(after.dolly_streams && after.storage_limit_gb == 7.0);
        assert!(!after.avatar_in_vr && after.avatar_in_vr_default);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn vr_hand_rings_default_on_and_decide_each_hand() {
        let d = OrbitSettings::default();
        assert!(d.wheel_left && d.wheel_right);
        assert_eq!(d.wheel_hands(), [true, true]);
        assert!(d.wheel_on_hand(0) && d.wheel_on_hand(1) && !d.wheel_on_hand(2));
        assert!(d.around_wheel_in_vr());

        // Saved settings from before the per-hand switches existed keep both hands on.
        let saved: Settings = serde_json::from_value(serde_json::json!({ "orbit": { "wheel": true } })).unwrap();
        assert_eq!(saved.orbit.wheel_hands(), [true, true]);

        // Left off, right on.
        let right_only = OrbitSettings { wheel_left: false, ..d };
        assert_eq!(right_only.wheel_hands(), [false, true]);
        assert!(!right_only.wheel_on_hand(0) && right_only.wheel_on_hand(1));
        assert!(right_only.around_wheel_in_vr());

        // Right off, left on.
        let left_only = OrbitSettings { wheel_right: false, ..d };
        assert_eq!(left_only.wheel_hands(), [true, false]);
        assert!(left_only.wheel_on_hand(0) && !left_only.wheel_on_hand(1));
        assert!(left_only.around_wheel_in_vr());

        // Both hands off is allowed; with Quick Menu off too, nothing is wanted in VR.
        let both_off = OrbitSettings { wheel_left: false, wheel_right: false, quick_menu: false, ..d };
        assert_eq!(both_off.wheel_hands(), [false, false]);
        assert!(!both_off.around_wheel_in_vr());

        // Master wheel switch off disables both hands even if their switches are on.
        let master_off = OrbitSettings { wheel: false, wheel_left: true, wheel_right: true, quick_menu: false, ..d };
        assert_eq!(master_off.wheel_hands(), [false, false]);
        assert!(!master_off.around_wheel_in_vr());
        assert!(!both_off.any_in_vr() && !master_off.any_in_vr() && both_off.any());
        assert!(OrbitSettings { quick_menu: true, ..master_off }.any_in_vr());
    }

    /// Batch 1304: the headset's one switch for the wheel and its hands. No press leaves the wheel on with no hand to show it on.
    #[test]
    fn the_wheel_s_switch_in_the_headset_always_has_a_hand() {
        for (wheel, left, right) in (0..8).map(|n| (n & 1 != 0, n & 2 != 0, n & 4 != 0)) {
            let now = Settings { orbit: OrbitSettings { wheel, wheel_left: left, wheel_right: right, ..OrbitSettings::default() }, ..Settings::default() };
            let after = |patch: serde_json::Value| {
                let mut all = serde_json::to_value(&now).unwrap();
                for (k, v) in patch["orbit"].as_object().unwrap() {
                    all["orbit"][k] = v.clone();
                }
                serde_json::from_value::<Settings>(all).unwrap().orbit
            };
            assert!(after(now.orbit.wheel_in_vr_patch(true)).around_wheel_in_vr(), "{wheel} {left} {right}");
            let off = after(now.orbit.wheel_in_vr_patch(false));
            assert_eq!((off.wheel, off.wheel_left, off.wheel_right), (false, left, right), "the hands are kept");
            if now.orbit.around_wheel_in_vr() {
                let was = now.orbit.wheel_hands();
                for (hand, was) in was.into_iter().enumerate() {
                    let turned = after(now.orbit.wheel_hand_patch(hand, !was));
                    assert_eq!(turned.wheel_on_hand(hand), !was, "{wheel} {left} {right}, hand {hand}");
                    assert_eq!(turned.wheel, turned.around_wheel_in_vr(), "on without a hand");
                    assert!(turned.wheel_left || turned.wheel_right, "back on with the hand it had last");
                }
            }
        }
    }

    /// Enzo's saved settings: `levels` became milliseconds, and each smooths exactly as it did (strength × 120 ms).
    #[test]
    fn smoothing_saved_as_levels_keeps_its_time() {
        let read = |json: serde_json::Value| serde_json::from_value::<Settings>(serde_json::json!({ "tracking": json })).unwrap().tracking;
        let old = read(serde_json::json!({ "enabled": true, "levels": [0, 2, 0] }));
        assert_eq!((old.enabled, old.ms), (true, [0, 78, 0]));
        assert_eq!(read(serde_json::json!({ "levels": [1, 2, 3] })).ms, [42, 78, 108]);
        assert_eq!(read(serde_json::json!({ "levels": [9, 2, 3] })).ms, [0, 78, 108], "a level there never was is off");
        for (level, ms) in [0.0f32, 0.35, 0.65, 0.9].into_iter().zip(TrackingSettings::LEVEL_MS) {
            assert_eq!(ms, (level * TrackingSettings::MAX_MS as f32).round() as u16);
        }
        // Saved again: in milliseconds only, and the same when read back.
        let saved = serde_json::to_value(&old).unwrap();
        assert_eq!(saved, serde_json::json!({ "enabled": true, "ms": [0, 78, 0] }));
        assert_eq!(read(saved), old);
        assert_eq!(read(serde_json::json!({ "ms": [35, 200, 0] })).ms, [35, 120, 0], "no longer than the driver's longest");
        assert_eq!(read(serde_json::json!({})), TrackingSettings { enabled: false, ..Default::default() });
        // A slider's change saved over them as a patch, as every window and sheet does.
        let (patched, left_out) = Settings { tracking: old, ..Default::default() }.patched(&serde_json::json!({ "tracking": { "ms": [20, 35, 0] } }));
        assert!(left_out.is_empty(), "{left_out:?}");
        assert_eq!((patched.tracking.enabled, patched.tracking.ms), (true, [20, 35, 0]));
    }

    #[test]
    fn n4n0_s_section_moves_from_its_earlier_key_once() {
        let dir = std::env::temp_dir().join(format!("orbiters-settings-n4n0-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        let earlier = format!(
            "{{\"storage_limit_gb\": 7, \"{LEGACY_N4N0_KEY}\": {{\"wake_word\": true, \"afk_message\": \"Back soon\", \"menu\": {{\"keyboard\": \"azerty\"}}}}}}"
        );
        std::fs::write(&path, &earlier).unwrap();
        assert_eq!(Settings::load_from(&path), Settings::load_from(&path));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), earlier, "a reader writes nothing");
        let s = Settings::load_to_keep(&path);
        assert!(s.n4n0.wake_word, "N4N0's settings kept");
        assert_eq!((s.n4n0.afk_message.as_str(), s.n4n0.menu.keyboard, s.storage_limit_gb), ("Back soon", KeyboardLayout::Azerty, 7.0));
        // Saved again under today's key at once.
        let saved: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(saved.get(LEGACY_N4N0_KEY).is_none() && saved["n4n0"]["wake_word"] == true, "{saved}");
        assert_eq!(Settings::load_from(&path), s, "and read the same way afterwards");
        assert!(!Settings::parse(&std::fs::read_to_string(&path).unwrap()).2, "nothing left to move");
        // Both keys (an earlier version wrote the file after a newer one): today's wins.
        let both = format!("{{\"{LEGACY_N4N0_KEY}\": {{\"wake_word\": true}}, \"n4n0\": {{\"wake_word\": false}}}}");
        std::fs::write(&path, both).unwrap();
        assert!(!Settings::load_from(&path).n4n0.wake_word);

        // The JSON spelling of the key is independent of its decoded name.
        let escaped = format!(r#"\u{:04x}{}"#, LEGACY_N4N0_KEY.as_bytes()[0], &LEGACY_N4N0_KEY[1..]);
        std::fs::write(&path, earlier.replace(LEGACY_N4N0_KEY, &escaped)).unwrap();
        crate::DOCUMENT_PARSES.set(0);
        assert!(Settings::load_from(&path).n4n0.wake_word);
        assert_eq!(crate::DOCUMENT_PARSES.replace(0), 1, "migration and settings use the same parsed document");
        std::fs::remove_dir_all(dir).ok();
    }

    /// The Mac's Picture detail: 45 % for whoever never chose one, who is told from nobody else by the files saved until now
    /// (all said 58): those become 45 once. Any other value stays, and so does 58 chosen from now on.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_earlier_default_picture_detail_becomes_today_s_once() {
        let dir = std::env::temp_dir().join(format!("orbiters-settings-render-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        let read = |text: &str| {
            std::fs::write(&path, text).unwrap();
            Settings::load_to_keep(&path).launch.mac_render_percent
        };
        assert_eq!(Settings::default().launch.mac_render_percent, 45);
        assert_eq!(read(r#"{"launch": {"fps": 72}}"#), 45, "never saved");
        assert_eq!(read(r#"{"sessions_dir": "/Users/sample/Orbiters", "launch": {"fps": 72, "mac_render_percent": 58}}"#), 45);
        let saved: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!((&saved["launch"]["mac_render_percent"], &saved["launch"]["fps"]), (&45.into(), &72.into()), "written again at once, the rest as it was");
        for chosen in [25, 45, 57, 59, 75, 100] {
            assert_eq!(read(&format!(r#"{{"sessions_dir": "/Users/sample/Orbiters", "launch": {{"mac_render_percent": {chosen}}}}}"#)), chosen, "chosen");
        }
        // Settings copied from a PC (where 58 was only the default of a setting it has no use for), and ones that do not say
        // where they were written: left as they are.
        for elsewhere in [r#""sessions_dir": "C:\\Users\\sample\\Documents\\Orbiters", "#, r#""sessions_dir": "\\\\nas\\share", "#, r#""sessions_dir": "//nas/share", "#, r#""sessions_dir": null, "#, ""] {
            assert_eq!(read(&format!(r#"{{{elsewhere}"launch": {{"mac_render_percent": 58}}}}"#)), 58, "{elsewhere}");
        }
        // Chosen from now on.
        assert_eq!(read(r#"{"sessions_dir": "/Users/sample/Orbiters", "launch": {"mac_render_percent": 58}}"#), 45);
        let mut settings = Settings::load_from(&path);
        settings.launch.mac_render_percent = 58;
        settings.save_to(&path).unwrap();
        for _ in 0..2 {
            assert_eq!(Settings::load_from(&path).launch.mac_render_percent, 58);
        }
        // Beside N4N0's section under its earlier key: both.
        assert_eq!(read(&format!(r#"{{"sessions_dir": "/Users/sample/Orbiters", "{LEGACY_N4N0_KEY}": {{"wake_word": true}}, "launch": {{"mac_render_percent": 58}}}}"#)), 45);
        assert!(Settings::load_from(&path).n4n0.wake_word);
        std::fs::remove_dir_all(dir).ok();
    }

    /// Settings another program held while they were loaded (a backup, an antivirus, a sync client) are not saved over
    /// with the defaults the app started from: nothing is written while they cannot be read, then the change made
    /// meanwhile goes onto them.
    #[cfg(windows)]
    #[test]
    fn settings_that_could_not_be_read_are_never_saved_over() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = std::env::temp_dir().join(format!("orbiters-settings-locked-{}", uuid::Uuid::new_v4()));
        let path = dir.join("settings.json");
        let real = Settings { picture_folders: vec![PathBuf::from("I:/VRChat pics")], storage_limit_gb: 7.0, ..Default::default() };
        // The person's file from an earlier run (written by another process, not this one: a save of this process is
        // what it knows the file to hold).
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, serde_json::to_string_pretty(&real).unwrap()).unwrap();
        let lock = std::fs::OpenOptions::new().read(true).share_mode(0).open(&path).unwrap();
        let loaded = Settings::load_from(&path);
        assert_eq!(
            loaded,
            Settings { world_sharing: false, usage: UsageSettings { enabled: false, ..Default::default() }, diagnostics: DiagnosticsSettings { enabled: false, ..Default::default() }, devices: DevicesSettings { sync: false, ..Default::default() }, video: crate::video::VideoSettings { microphone: false, ..Default::default() }, avatar_in_vr: false, ..Default::default() },
            "unreadable: the defaults for now, the sharing of the world, statistics, diagnostics reports, the sync of devices, the videos' microphone and the avatar in SteamVR off"
        );
        let changed = Settings { dolly_streams: true, n4n0: N4n0Settings { wake_word: !N4n0Settings::default().wake_word, ..loaded.n4n0.clone() }, ..loaded };
        assert!(changed.save_to(&path).is_err(), "not written while it cannot be read");
        drop(lock);
        changed.save_to(&path).unwrap();
        let after = Settings::load_from(&path);
        assert_eq!((after.picture_folders.clone(), after.storage_limit_gb), (real.picture_folders.clone(), 7.0), "the real settings kept");
        assert!(after.dolly_streams && after.n4n0.wake_word != N4n0Settings::default().wake_word, "and the change made meanwhile");
        assert!(after.usage.enabled, "the statistics off for that run only: the file's own choice kept");
        assert!(after.avatar_in_vr, "the avatar too");
        assert!(after.devices.sync && !path.with_extension("device-sync-off").exists(), "the sync of devices off for that run only, no choice of the person written");
        std::fs::remove_dir_all(dir).ok();
    }

    /// Verifier (CORE-4): another reader of the same process reading the file once it is free does not end the
    /// protection; the first save keeps the person's file beside; one menu choice changed leaves the file's other menu
    /// choices; a statistics switch on the file that does not read stays off.
    #[cfg(windows)]
    #[test]
    fn a_second_reader_does_not_let_defaults_over_the_file() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = std::env::temp_dir().join(format!("orbiters-settings-reader-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        let file = r#"{"storage_limit_gb": 7, "picture_folders": ["I:/VRChat pics"], "usage": {"enabled": "maybe"}, "n4n0": {"menu": {"keyboard": "azerty"}}}"#;
        std::fs::write(&path, file).unwrap();
        let lock = std::fs::OpenOptions::new().read(true).share_mode(0).open(&path).unwrap();
        let live = Settings::load_from(&path);
        assert_eq!(live.storage_limit_gb, Settings::default().storage_limit_gb, "the defaults for now");
        drop(lock);
        // A worker of the service reads the file now (the picture folders): it reads it whole.
        assert_eq!(Settings::load_from(&path).picture_folders, [PathBuf::from("I:/VRChat pics")]);
        // The service then saves its live settings, one menu choice changed.
        let mut changed = live.clone();
        changed.n4n0.menu.touch = !live.n4n0.menu.touch;
        changed.save_to(&path).unwrap();
        let after = Settings::load_from(&path);
        assert_eq!((after.storage_limit_gb, after.picture_folders.clone()), (7.0, vec![PathBuf::from("I:/VRChat pics")]), "the person's settings kept");
        assert_eq!((after.n4n0.menu.keyboard, after.n4n0.menu.touch), (KeyboardLayout::Azerty, changed.n4n0.menu.touch), "the other menu choice kept");
        assert!(!after.usage.enabled, "a switch that did not read is written off, not on");
        let kept: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("settings.json.bad-")).collect();
        assert!(kept.iter().any(|e| std::fs::read_to_string(e.path()).unwrap() == file), "the person's file kept beside, as it was");
        // Saved again: still onto the file.
        changed.dolly_streams = true;
        changed.save_to(&path).unwrap();
        assert_eq!(Settings::load_from(&path).storage_limit_gb, 7.0);
        std::fs::remove_dir_all(dir).ok();
    }

    /// Night4 (verify2): after a recovery, a switch turned on and then off again in the same run is off at the next start;
    /// the statistics too (a consent switch never comes back on by itself).
    #[cfg(windows)]
    #[test]
    fn a_switch_turned_back_off_after_a_recovery_stays_off() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = std::env::temp_dir().join(format!("orbiters-settings-toggle-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        std::fs::write(&path, r#"{"storage_limit_gb": 7, "usage": {"enabled": false, "told": true}}"#).unwrap();
        let lock = std::fs::OpenOptions::new().read(true).share_mode(0).open(&path).unwrap();
        let mut live = Settings::load_from(&path);
        drop(lock);
        // On, saved; then off again, saved.
        live.dolly_streams = true;
        live.usage.enabled = true;
        live.save_to(&path).unwrap();
        let on = Settings::load_from(&path);
        assert!(on.dolly_streams && on.usage.enabled && on.storage_limit_gb == 7.0);
        live.dolly_streams = false;
        live.usage.enabled = false;
        live.save_to(&path).unwrap();
        let after = Settings::load_from(&path);
        assert!(!after.dolly_streams, "turned back off: off at the next start");
        assert!(!after.usage.enabled, "the statistics: the last choice, off");
        assert_eq!(after.storage_limit_gb, 7.0, "the person's other settings kept");
        std::fs::remove_dir_all(dir).ok();
    }

    /// Night4 (verify2): another reader of the same process failing to read the file does not make the writer, which
    /// read it fine at start, put its changes on it as "changed from the defaults": turning statistics off sticks.
    #[cfg(windows)]
    #[test]
    fn a_readers_failure_does_not_undo_the_writers_choice() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = std::env::temp_dir().join(format!("orbiters-settings-reader-fail-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        std::fs::write(&path, r#"{"usage": {"enabled": true, "told": true}}"#).unwrap();
        let mut live = Settings::load_from(&path);
        assert!(live.usage.enabled);
        // A worker of the same process cannot read it for a moment.
        let lock = std::fs::OpenOptions::new().read(true).share_mode(0).open(&path).unwrap();
        let _ = Settings::load_from(&path);
        drop(lock);
        // The person turns the statistics off.
        live.usage.enabled = false;
        live.save_to(&path).unwrap();
        assert!(!Settings::load_from(&path).usage.enabled, "off, as chosen");
        std::fs::remove_dir_all(dir).ok();
    }

    /// PRIV-12: a statistics switch that did not read is off, not on by default.
    #[test]
    fn statistics_that_did_not_read_are_off() {
        let dir = std::env::temp_dir().join(format!("orbiters-settings-usage-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        std::fs::write(&path, r#"{"storage_limit_gb": 3, "usage": {"enabled": "maybe"}}"#).unwrap();
        let s = Settings::load_from(&path);
        assert!(!s.usage.enabled && s.storage_limit_gb == 3.0);
        std::fs::write(&path, r#"{"storage_limit_gb": 3}"#).unwrap();
        let s = Settings::load_from(&path);
        assert!(!s.usage.on() && s.usage.enabled && s.world_sharing, "absent from a file of before: today's defaults, the statistics waiting for an answer");
        std::fs::write(&path, r#"{"world_sharing": "maybe"}"#).unwrap();
        assert!(!Settings::load_from(&path).world_sharing, "the sharing of the world that did not read: off");
        // Of the notices of before, only the latest is an answer: whoever closed it is not asked, and what they chose goes on.
        std::fs::write(&path, r#"{"usage": {"enabled": true, "told": true, "told_perf": true}}"#).unwrap();
        let earlier = Settings::load_from(&path).usage;
        assert!(!earlier.on() && !earlier.answered());
        for enabled in [true, false] {
            std::fs::write(&path, format!(r#"{{"usage": {{"enabled": {enabled}, "told": true, "told_perf": true, "told_account": true}}, "diagnostics": {{"enabled": {enabled}, "told": true}}}}"#)).unwrap();
            let s = Settings::load_from(&path);
            assert_eq!((s.usage.answered(), s.diagnostics.answered()), (OLD_NOTICES_COUNT, OLD_NOTICES_COUNT));
            assert_eq!((s.usage.on(), s.diagnostics.on()), (enabled && OLD_NOTICES_COUNT, enabled && OLD_NOTICES_COUNT));
        }
        std::fs::remove_dir_all(dir).ok();
    }

    /// Batch 1302: a file of before shares nothing of where the person is until they were told; the friends' codes go on; and what is turned off
    /// stays off.
    #[test]
    fn a_file_of_before_waits_for_the_notice_and_an_off_lasts() {
        let dir = std::env::temp_dir().join(format!("orbiters-settings-consent-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        std::fs::write(&path, r#"{"storage_limit_gb": 3}"#).unwrap();
        let mut s = Settings::load_from(&path);
        assert!(s.world_sharing && !s.world_sharing_on() && s.consent.friends && !s.consent.friends_to_forget);
        s.consent.world_told = true;
        assert!(s.world_sharing_on());
        s.world_sharing = false;
        s.consent = s.consent.with_friends(false);
        s.save_to(&path).unwrap();
        let s = Settings::load_from(&path);
        assert!(!s.world_sharing_on() && !s.consent.friends && s.consent.friends_to_forget);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_change_from_the_defaults_goes_onto_the_file_as_it_reads() {
        let on_disk = Settings { picture_folders: vec![PathBuf::from("I:/VRChat pics")], storage_limit_gb: 7.0, ..Default::default() };
        let mine = Settings { storage_limit_gb: 3.0, n4n0: N4n0Settings { afk_message: "Back soon".into(), ..Default::default() }, ..Default::default() };
        let out = mine.changes_onto(on_disk.clone(), &serde_json::to_value(Settings::unread()).unwrap());
        assert_eq!((out.picture_folders, out.storage_limit_gb, out.n4n0.afk_message.as_str()), (on_disk.picture_folders, 3.0, "Back soon"));
        assert_eq!(out.n4n0.menu, on_disk.n4n0.menu, "a section changes field by field");
    }

    #[test]
    fn round_trip_and_defaults() {
        let dir = std::env::temp_dir().join(format!("orbiters-settings-{}", std::process::id()));
        let path = dir.join("settings.json");
        let s = Settings { picture_folders: vec![PathBuf::from("I:/VRChat pics")], storage_limit_gb: 12.5, capture_mode: CaptureMode::LiveRefine, ..Default::default() };
        s.save_to(&path).unwrap();
        assert_eq!(Settings::load_from(&path), s);
        std::fs::write(&path, r#"{"storage_limit_gb": 3}"#).unwrap();
        let partial = Settings::load_from(&path);
        assert_eq!(partial.storage_limit_gb, 3.0);
        assert!(partial.rig_views == RigViews::Every3s && partial.coverage_overlay == CoverageOverlay::LeftHand, "the rig's views and the coverage overlay on");
        assert_eq!(partial.n4n0, N4n0Settings::default(), "settings from before N4N0 get its defaults");
        assert!(partial.floating.watch && partial.floating.watch_hand == Hand::Left && partial.floating.placement.is_none(), "the watch on the left wrist");
        assert!(FloatingSettings::WIDTHS.contains(&partial.floating.width_m));
        assert_eq!(partial.window_gpu, WindowGpu::GraphicsCard, "the window draws on the graphics card unless chosen otherwise");
        assert_eq!(partial.view_gpu, ViewGpu::WhilePlaying, "its 3D view on the integrated GPU while VRChat runs unless chosen otherwise");
        assert!(!partial.translate.enabled && partial.translate.provider == TranslateProvider::ThisComputer && !partial.translate.orbiters_agreed, "live translation off, local, nothing agreed");
        std::fs::remove_dir_all(dir).ok();
    }

    /// Home's Options are saved by the window as a patch of what it changed: a profile's Options added, changed and taken
    /// back to the defaults each arrive whole (batch 1129 E1).
    #[test]
    fn launch_options_per_profile_go_through_a_patch() {
        use crate::vrchat_launch::LaunchOptions;
        let base = Settings::default();
        let mut window = base.clone();
        window.launch.choose(2, LaunchOptions { watch_worlds: true, ..Default::default() });
        let (now, left_out) = base.patched(&base.diff(&window));
        assert!(left_out.is_empty(), "{left_out:?}");
        assert!(now.launch.chosen(2).watch_worlds);
        let mut more = now.clone();
        more.launch.choose(0, LaunchOptions { fps: Some(120), ..Default::default() });
        more.launch.choose(2, LaunchOptions { debug_gui: true, ..Default::default() });
        let (now, _) = now.patched(&now.diff(&more));
        assert_eq!((now.launch.chosen(0).fps, now.launch.chosen(2).debug_gui, now.launch.chosen(2).watch_worlds), (Some(120), true, false));
        let mut back = now.clone();
        back.launch.choose(2, LaunchOptions::default());
        let (now, _) = now.patched(&now.diff(&back));
        assert!(!now.launch.chosen(2).changed() && now.launch.chosen(0).fps == Some(120));
    }

    /// Worlds pinned in Where are kept in the order pinned, once each and only so many, and go through a patch.
    #[test]
    fn worlds_pinned_in_where_are_kept_in_order() {
        let pin = |n: usize| PinnedWorld { id: format!("wrld_{n}"), name: format!("World {n}") };
        let now = Settings::default();
        let first = now.patched(&serde_json::json!({ "home": { "worlds": now.home.with_world(pin(1), true) } })).0;
        let both = first.patched(&serde_json::json!({ "home": { "worlds": first.home.with_world(pin(2), true) } })).0;
        assert_eq!(both.home.worlds, [pin(1), pin(2)]);
        assert_eq!(both.home.with_world(pin(1), true), [pin(1), pin(2)], "once");
        assert_eq!(both.home.with_world(pin(1), false), [pin(2)]);
        let full = HomeSettings { worlds: (0..PINS_MOST).map(pin).collect(), ..Default::default() };
        assert_eq!(full.with_world(pin(99), true).len(), PINS_MOST);
    }

    #[test]
    fn a_patch_changes_its_fields_only() {
        let mut now = Settings::default();
        // Changed by the service since the window read its copy.
        now.walk_boost.strength = 0.9;
        now.n4n0.pins = vec![Pin { parameter: "Hoodie".into(), value: crate::osc::OscValue::Bool(true) }];
        let patch = serde_json::json!({
            "storage_limit_gb": 50,
            "n4n0": { "wake_word": true, "menu": { "keyboard": "azerty", "layout": "dvorak" }, "pins": [] },
            "walk_boost": { "enabled": true, "hand": "both" },
            "osc": { "vrchat_port": 70000 },
            "no_such_setting": 1,
        });
        let (patched, left_out) = now.patched(&patch);
        assert_eq!(patched.storage_limit_gb, 50.0);
        assert!(patched.n4n0.wake_word && patched.walk_boost.enabled);
        assert_eq!(patched.n4n0.menu.keyboard, KeyboardLayout::Azerty);
        assert!(patched.n4n0.pins.is_empty(), "a list is replaced whole");
        assert_eq!(patched.walk_boost.strength, 0.9, "what changed meanwhile stays");
        assert_eq!((patched.walk_boost.hand, patched.osc.vrchat_port), (Hand::Left, 9000), "values that do not fit are left out");
        assert_eq!(left_out, vec!["n4n0.menu.layout", "no_such_setting", "osc.vrchat_port", "walk_boost.hand"]);
        assert_eq!(now.patched(&serde_json::json!([1])).0, now, "not an object: nothing changes");
    }

    #[test]
    fn a_diff_carries_only_what_changed() {
        let base = Settings::default();
        // A window flips a switch, types an AFK message and replaces the pins on its copy.
        let mut mine = base.clone();
        mine.reduce_motion = !base.reduce_motion;
        mine.n4n0.afk_message = "Back soon".into();
        mine.n4n0.pins = vec![Pin { parameter: "Hoodie".into(), value: crate::osc::OscValue::Bool(true) }];
        let patch = base.diff(&mine);
        assert_eq!(
            patch,
            serde_json::json!({ "reduce_motion": mine.reduce_motion, "n4n0": { "afk_message": "Back soon", "pins": serde_json::to_value(&mine.n4n0.pins).unwrap() } })
        );
        assert_eq!(base.patched(&patch), (mine.clone(), vec![]));
        // Meanwhile the avatar's radial moved: the patch keeps that.
        let mut now = base.clone();
        now.walk_boost.strength = 0.8;
        let (patched, left_out) = now.patched(&patch);
        assert!(left_out.is_empty());
        assert_eq!((patched.walk_boost.strength, patched.reduce_motion, patched.n4n0.afk_message.as_str()), (0.8, mine.reduce_motion, "Back soon"));
        // Nothing changed: an empty patch.
        assert_eq!(base.diff(&base), serde_json::json!({}));
    }

    #[test]
    fn photos_and_captures_start_in_rows_whatever_was_saved_before() {
        // 0.3.4-dev.3 saved its default, Masonry, for everyone: that key is left behind.
        let (old, dropped) = crate::json_lenient::<Settings>(r#"{"gallery_layout": "masonry", "storage_limit_gb": 3}"#);
        assert!(dropped.is_empty());
        assert_eq!((old.photos_layout, old.storage_limit_gb), (GalleryLayout::Rows, 3.0));
        assert_eq!(Settings::default().photos_layout, GalleryLayout::Rows);
        // Masonry picked again after the change stays, saved under the new key only.
        let (picked, left_out) = old.patched(&serde_json::json!({ "photos_layout": "masonry" }));
        assert!(left_out.is_empty());
        assert_eq!(picked.photos_layout, GalleryLayout::Masonry);
        let saved = serde_json::to_value(&picked).unwrap();
        assert_eq!(saved["photos_layout"], "masonry");
        assert!(saved.get("gallery_layout").is_none());
        assert_eq!(crate::json_lenient::<Settings>(&saved.to_string()).0.photos_layout, GalleryLayout::Masonry);
    }

    #[test]
    fn a_field_that_does_not_fit_keeps_the_others() {
        let dir = std::env::temp_dir().join(format!("orbiters-settings-lenient-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        // A port out of range, a keyboard from a newer version, a byte order mark from an editor.
        let text = "\u{feff}{\"storage_limit_gb\": 7, \
                    \"osc\": {\"vrchat_port\": 70000, \"drive_camera\": false}, \
                    \"n4n0\": {\"wake_word\": true, \"menu\": {\"keyboard\": \"dvorak\"}}}";
        std::fs::write(&path, text).unwrap();
        let s = Settings::load_from(&path);
        assert_eq!(s.storage_limit_gb, 7.0);
        assert!(!s.osc.drive_camera);
        assert_eq!(s.osc.vrchat_port, OscSettings::default().vrchat_port);
        assert!(s.n4n0.wake_word);
        assert_eq!(s.n4n0.menu, MenuSettings::default());
        let kept = std::fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).any(|e| e.file_name().to_string_lossy().starts_with("settings.json.bad-"));
        assert!(kept, "the file that needed repair is kept beside");
        std::fs::remove_dir_all(dir).ok();
    }
}

#[cfg(test)]
mod page_size_tests {
    use super::OrbitSettings;

    /// The page's size: its steps in each place, kept within its bounds whatever a file says, a step at each end going nowhere.
    #[test]
    fn the_page_size_keeps_to_its_steps() {
        let mut o = OrbitSettings::default();
        assert_eq!((o.page_size(true), o.page_size(false)), (1.0, 1.0));
        o.page_size_vr = 9.0;
        o.page_size_desktop = 0.1;
        assert_eq!(o.page_size(false), *OrbitSettings::PAGE_SIZES_VR.last().unwrap());
        assert_eq!(o.page_size(true), OrbitSettings::PAGE_SIZES_DESKTOP[0]);
        assert_eq!(o.page_size_step(false, true), *OrbitSettings::PAGE_SIZES_VR.last().unwrap(), "the largest stays the largest");
        assert_eq!(o.page_size_step(true, false), OrbitSettings::PAGE_SIZES_DESKTOP[0]);
        o.page_size_vr = 1.0;
        assert_eq!(o.page_size_step(false, true), 1.15);
        assert_eq!(o.page_size_step(false, false), 0.9, "smaller than today's (batch 1205)");
        // Down to 60 % in a headset, step by step from today's, and kept there (batch 1205: it stopped at 100 %).
        let mut steps = vec![o.page_size(false)];
        while steps.len() < 10 {
            o.page_size_vr = o.page_size_step(false, false);
            steps.push(o.page_size(false));
        }
        assert_eq!(steps[..6], [1.0, 0.9, 0.8, 0.7, 0.6, 0.6]);
        o.page_size_vr = 0.6;
        assert_eq!(o.page_size(false), 0.6, "a saved 60 % is kept, not taken back to 100 %");
        o.page_size_vr = 0.65;
        assert_eq!(o.page_size(false), 0.65, "a size between the steps is kept as it is");
        assert_eq!((o.page_size_step(false, false), o.page_size_step(false, true)), (0.6, 0.7));
        o.page_size_vr = 0.2;
        assert_eq!(o.page_size(false), 0.6, "never under 60 %");
        o.page_size_vr = f32::NAN;
        assert_eq!(o.page_size(false), 1.0);
        // An older file without them: today's size.
        let old: OrbitSettings = serde_json::from_str("{}").unwrap();
        assert_eq!((old.page_size_vr, old.page_size_desktop), (1.0, 1.0));
    }

    #[test]
    fn menu_rendering_three_modes_and_legacy_alias() {
        use super::MenuRendering;
        assert_eq!(MenuRendering::default(), MenuRendering::Normal);
        assert_eq!(OrbitSettings::default().rendering, MenuRendering::Normal);
        assert_eq!(serde_json::to_string(&MenuRendering::Optimized).unwrap(), "\"lite\"");
        assert_eq!(serde_json::to_string(&MenuRendering::Normal).unwrap(), "\"normal\"");
        assert_eq!(serde_json::to_string(&MenuRendering::BestLook).unwrap(), "\"best_look\"");
        assert_eq!(serde_json::from_str::<MenuRendering>("\"lite\"").unwrap(), MenuRendering::Optimized);
        assert_eq!(serde_json::from_str::<MenuRendering>("\"normal\"").unwrap(), MenuRendering::Normal);
        assert_eq!(serde_json::from_str::<MenuRendering>("\"best_look\"").unwrap(), MenuRendering::BestLook);
        // Existing configs written before the 3-mode split stored the old default as `"optimized"`:
        // they keep the familiar Normal look instead of unexpectedly switching to the new lite mode.
        assert_eq!(serde_json::from_str::<MenuRendering>("\"optimized\"").unwrap(), MenuRendering::Normal);
        assert!(MenuRendering::Optimized.is_optimized() && !MenuRendering::Optimized.is_best());
        assert!(!MenuRendering::Normal.is_optimized() && !MenuRendering::Normal.is_best());
        assert!(!MenuRendering::BestLook.is_optimized() && MenuRendering::BestLook.is_best());
    }
    /// Batch 1246: nobody's voice is in a video before they were told, once, and an off of theirs stays off through an older version, which writes
    /// the whole file without either.
    #[test]
    fn who_was_told_of_the_microphone_is_not_told_again_and_their_off_stays() {
        use super::Settings;
        let dir = std::env::temp_dir().join(format!("orbiters-settings-mic-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        let mic = |s: &Settings| (s.video.microphone, s.video.microphone_told);
        let older = |on: bool| {
            let mut file = serde_json::to_value(Settings::default()).unwrap();
            let video = file["video"].as_object_mut().unwrap();
            video.retain(|name, _| !name.starts_with("microphone"));
            video.insert("record_mic".into(), on.into());
            std::fs::write(&path, file.to_string()).unwrap();
        };
        older(false);
        let mut read = Settings::load_from(&path);
        assert_eq!(mic(&read), (true, false), "its off is everyone's: told first");
        (read.video.microphone, read.video.microphone_told) = (false, true);
        read.save_to(&path).unwrap();
        older(false);
        assert_eq!(mic(&Settings::load_from(&path)), (false, true));
        // Turned on in the older version: they chose it.
        older(true);
        assert_eq!(mic(&Settings::load_from(&path)), (true, true));
        // A choice that cannot be read is not taken for a yes.
        assert!(!Settings::parse(r#"{"video": {"microphone": "maybe"}}"#).0.video.microphone);
        std::fs::remove_dir_all(dir).ok();
    }
}
