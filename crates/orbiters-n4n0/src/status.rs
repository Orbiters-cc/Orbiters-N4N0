//! What N4N0 shows the apps (their window, the SteamVR overlay, a phone's screen): [`N4n0Status`], republished on every
//! change, with what the person is told ([`NoticeKind`]).

use orbiters_core::slice::Slice;
use orbiters_i18n::mark;
use serde::{Deserialize, Serialize};

/// Only the cause travels with a menu request, never speech or OSC payloads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MenuSource {
    #[default]
    Command,
    AvatarTouch,
    AvatarMenu,
    WakeWord,
    WakeOffer,
    Assistant,
    ScreenChanged,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoticeKind {
    Info,
    Success,
    Warning,
    Error,
}

/// What N4N0 shows (`N4N0/State`, contracts `Docs/n4n0.md`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum N4n0Face {
    #[default]
    Idle,
    Listening,
    Thinking,
    Talking,
    Sleeping,
    Happy,
    Annoyed,
    Surprised,
}

impl N4n0Face {
    /// Every state, in `N4N0/State`'s order.
    pub const ALL: [N4n0Face; 8] =
        [N4n0Face::Idle, N4n0Face::Listening, N4n0Face::Thinking, N4n0Face::Talking, N4n0Face::Sleeping, N4n0Face::Happy, N4n0Face::Annoyed, N4n0Face::Surprised];
}

/// Who said a line of N4N0's conversation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum N4n0Who {
    You,
    N4n0,
    /// Something N4N0 did or noticed (a tool ran, a video was saved).
    Note,
    Error,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct N4n0Line {
    pub who: N4n0Who,
    pub text: String,
    /// Unix time in milliseconds.
    pub at_ms: u64,
    /// N4N0's answer as far as it has arrived: replaced as more comes, and by the whole answer at the end.
    #[serde(default)]
    pub streaming: bool,
    /// What an answer of N4N0's names that the app's tools gave it with an id ([`crate::cited`]): the window shows each
    /// as a card under the answer. Empty for everything else, and in conversations kept before there were any.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refs: Vec<crate::cited::Cited>,
}

/// An action of N4N0's (publishing an event…) waiting for the member's approval on Orbiters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct N4n0Confirmation {
    pub id: String,
    pub title: String,
    pub summary: String,
    pub approve_url: String,
}

/// The link of a confirmation the owner gives in Orbiters - N4N0 itself (what N4N0 asks before it does a public,
/// lasting or costly thing), rather than on the Orbiters website: the number of what waits follows it.
pub const LOCAL_APPROVAL: &str = "orbiters-desktop:n4n0/approve/";

impl N4n0Confirmation {
    /// Approved in Orbiters - N4N0 (the N4N0 page's button, or a spoken yes), not on the Orbiters website.
    pub fn is_local(&self) -> bool {
        self.approve_url.starts_with(LOCAL_APPROVAL)
    }

    /// The number of a question N4N0 asks here (what a surface's Yes or No names: `Command::AskAnswer`).
    pub fn local_question(&self) -> Option<u64> {
        self.approve_url.strip_prefix(LOCAL_APPROVAL).and_then(|n| n.parse().ok())
    }
}

/// The speech models and the voice worker.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct VoiceStatus {
    /// Ask's preflight result; checked again before every capture.
    pub readiness: VoiceReadiness,
    /// This visit is open and defaults to automatic listening until manual takeover.
    pub ask_open: bool,
    pub automatic: bool,
    pub speech: bool,
    pub output_playing: bool,
    pub finalizing: bool,
    /// Replaceable recognition, never part of conversation history.
    pub provisional: Option<ProvisionalSpeech>,
    /// The speech models are on this device.
    pub installed: bool,
    /// The voice worker runs (listening for the wake word, or ready for the Talk button).
    pub running: bool,
    /// The models are downloading: the fraction done.
    pub downloading: Option<f32>,
    /// The listening worker holds the speech recogniser (about 700 MB), as it said ([`orbiters_core::voice::VoiceEvent::Recognizer`]).
    #[serde(default)]
    pub recognizer_loaded: bool,
    /// The microphone is listened to for the flows' phrases, all along: the app shows that it is (the microphone is open once [`VoiceStatus::mic`] has a name).
    #[serde(default)]
    pub phrases: bool,
    /// The microphone's level while N4N0 listens (0 to 1).
    pub level: f32,
    /// The microphone open now, by its name: none while it is being opened (asked to listen, N4N0 does not hear yet).
    #[serde(default)]
    pub mic: Option<String>,
    /// The microphone nothing at all is heard from, by its name: said while N4N0 listens, and after a listen that ended so,
    /// until something is heard, another listen begins or another microphone is chosen.
    #[serde(default)]
    pub silent: Option<String>,
    pub error: Option<String>,
    /// The models stopped loading (the worker stopped twice while loading them): installing again repairs them.
    #[serde(default)]
    pub repair: bool,
    /// The wake word was heard during a call: instead of listening, N4N0 offers "Talk with N4N0?" until then.
    #[serde(default)]
    pub wake_offer: Option<WakeOffer>,
    /// The press the sentence being held is of (its stamp's number): what letting go names.
    #[serde(default)]
    pub press: Option<u64>,
}

/// Where a listen stands, as the worker says it: what a talk button shows is this, never that N4N0 was asked to listen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hearing {
    /// The voice worker starts.
    Starting,
    /// The microphone is being opened.
    Opening,
    /// It is open, and nothing at all comes from it.
    Silent,
    /// It is open: what is said is heard.
    Open,
}

impl VoiceStatus {
    /// Where the listen under way stands.
    pub fn hearing(&self) -> Hearing {
        if !self.running {
            Hearing::Starting
        } else if self.mic.is_none() {
            Hearing::Opening
        } else if self.silent.is_some() {
            Hearing::Silent
        } else {
            Hearing::Open
        }
    }
}

/// "Talk with N4N0?", up for a few seconds after the wake word was heard during a call (the call's voices reach the
/// microphone: a caller saying the word starts nothing by themselves). Pressed, N4N0 listens.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WakeOffer {
    /// Its number (a new one each time the word is heard).
    pub id: u64,
    /// When it goes by itself (Unix ms), and how long it shows in all (ms).
    pub until_ms: u64,
    pub for_ms: u32,
}

impl WakeOffer {
    /// What is left of its time, from 1 (it just came) to 0 (gone), at `now_ms` (Unix ms).
    pub fn left(&self, now_ms: u64) -> f32 {
        (self.until_ms.saturating_sub(now_ms) as f32 / self.for_ms.max(1) as f32).clamp(0.0, 1.0)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProvisionalSpeech {
    pub listen: u64,
    pub text: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoiceReadiness {
    Ready,
    SignIn,
    /// Someone is signing in: who is not known yet.
    SigningIn,
    ModelsMissing,
    ModelsDownloading,
    #[default]
    AssistantOff,
    MicrophoneProblem,
}

/// A process's share of this computer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ProcessUsage {
    pub name: String,
    /// Percent of one core.
    pub cpu_percent: f32,
    /// What it takes of the computer's memory: Task Manager's "Memory" (the private working set) where the system says it.
    pub memory_mb: f32,
    #[cfg(target_os = "macos")]
    #[serde(default)]
    pub threads: u32,
    /// One process of the row above's program (Orbiters' window, its service, its SteamVR overlay…), drawn under it.
    #[serde(default)]
    pub part: bool,
    /// What it is, as the app starts it ("window", "voice worker"…; empty: the service; "helpers"): what a row adds to its
    /// name (the voice worker's speech models).
    #[serde(default)]
    pub role: String,
    /// The graphics card: its busiest engine's share (percent) and the dedicated memory it holds (MB), only while a footprint
    /// panel shows and Windows' counters answer (Task Manager's GPU columns). A share without the memory: that was counted wrong.
    #[serde(default)]
    pub gpu_percent: Option<f32>,
    #[serde(default)]
    pub gpu_mb: Option<f32>,
    /// Shared GPU memory (the computer's memory the graphics card uses for it), MB, measured as the above.
    #[serde(default)]
    pub gpu_shared_mb: Option<f32>,
}

/// N4N0, the companion on the avatar.
/// What a 3D picture asked for from around VRChat's menus still waits for. On the desktop these menus cannot be used with the camera open, as opening one closes
/// it and R does nothing over it: so the picture is asked for first, and starts when the camera is ready.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PhotoWait {
    /// VRChat's camera to be opened.
    Camera,
    /// The camera to move once: VRChat only says where it is when it moves.
    Move,
}

/// N4N0's state as the apps show it. It is published whole on every change, so its lists are [`Slice`]s (shared by every
/// copy until one changes, and sent to the window and the overlay only when they did), and the rest is small values that
/// travel one by one when they differ ([`orbiters_core::slice::Parts`]).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct N4n0Status {
    /// The avatar VRChat loaded.
    pub avatar_id: Option<String>,
    /// The avatar carries the N4N0 prop, with this many text sync values.
    pub prop_sync: Option<u8>,
    /// Its N4N0 has no drone: no floating N4N0 to show or hide, no panel (an option of N4N0 in My Avatar). False until read.
    #[serde(default)]
    pub without_drone: bool,
    /// The avatar's manifest was found: its menu is known by label.
    pub manifest: bool,
    /// The avatar worn was looked at since it loaded: `prop_sync` says whether it has N4N0 (before, nothing does).
    #[serde(default)]
    pub avatar_read: bool,
    /// Controls N4N0 can reach on the avatar.
    pub controls: usize,
    pub face: N4n0Face,
    /// What the panel shows now.
    pub panel: Option<String>,
    pub listening: bool,
    pub thinking: bool,
    pub afk: bool,
    /// The conversation as shown, the newest last.
    pub lines: Slice<Vec<N4n0Line>>,
    pub confirmations: Vec<N4n0Confirmation>,
    /// The free quota of N4N0's assistant, as the last answer told it.
    pub quota: Option<orbiters_n4n0_core::assistant::Quota>,
    pub voice: VoiceStatus,
    /// Saved videos, the newest first.
    pub videos: Slice<Vec<orbiters_n4n0_core::videos::SavedVideo>>,
    /// Orbiters' processes and VRChat's.
    pub resources: Slice<Vec<ProcessUsage>>,
    /// Testing: the state N4N0 is held in, every state shown in turn, the owner acted as away.
    #[serde(default)]
    pub test_face: Option<N4n0Face>,
    #[serde(default)]
    pub test_cycle: bool,
    #[serde(default)]
    pub test_afk: bool,
    /// The bot as the avatar holds it (`N4N0/Visible`, Show N4N0): `None` until known, or without it.
    #[serde(default)]
    pub bot: Option<bool>,
    /// Hiding the bot leaves the menu on the avatar's screen (screen version 17, or no screen: the menu is the overlay's).
    /// An older screen hides with the bot, and the menu goes to the overlay meanwhile.
    #[serde(default)]
    pub bot_keeps_menu: bool,
    /// The synced parameter bits the worn avatar's N4N0 takes of its 256, and what it would take once updated (only when
    /// fewer: an N4N0 before screen version 18). `None` until its screen version is known.
    #[serde(default)]
    pub synced_bits: Option<(u16, Option<u16>)>,
    /// Testing: the avatar's screen shows the full pictures' diagnostics.
    #[serde(default)]
    pub test_pictures: bool,
    /// Calls with VRChat friends (the app's own: [`crate::Host::calls`]).
    #[serde(default)]
    pub calls: Slice<CallsStatus>,
    /// The avatar's N4N0 prop has the projected screen: N4N0's menu opens there instead of in the overlay.
    #[serde(default)]
    pub screen: bool,
    /// The avatar's N4N0 has the hand player (batch 1214): videos play on its screen, for everyone near.
    #[serde(default)]
    pub player: bool,
    /// Its hand player carries several designs: Change design shows the next (`N4N0/Player/NextDesign`).
    #[serde(default)]
    pub player_designs: bool,
    /// Whether the avatar's hand player is currently open (`N4N0/Player/Open`).
    #[serde(default)]
    pub player_open: bool,
    /// Bumped whenever the wearer manually enables the hand player from VRChat's Action Menu.
    #[serde(default)]
    pub player_manual_open: u32,
    /// All three player light outputs are present on the current avatar.
    pub player_light: bool,
    /// What plays on the hand player (the owner's): its viewers, the hands holding its screen.
    #[serde(default)]
    pub hand: Option<crate::hand::HandStatus>,
    /// The hand players of the people around (not ours), and the one followed.
    #[serde(default)]
    pub around: Option<crate::hand::Around>,
    /// N4N0's menu is open on the avatar's screen.
    #[serde(default)]
    pub screen_open: bool,
    /// VRChat runs in desktop mode (as it says; until it does, while SteamVR doesn't run): no fast walk.
    #[serde(default)]
    pub desktop_mode: bool,
    /// Bumped when something asks the overlay to open N4N0's menu (the wake word alone, a hand on N4N0).
    #[serde(default)]
    pub menu_request: u32,
    pub menu_source: MenuSource,
    /// The last request may close the overlay's menu when it is open (asked again).
    #[serde(default)]
    pub menu_toggle: bool,
    /// The last sentence for the overlay menu's search field, numbered.
    #[serde(default)]
    pub dictation: Option<(u32, String)>,
    /// Seconds before the 3D picture a menu's timer started.
    #[serde(default)]
    pub photo_countdown: Option<u32>,
    /// A 3D picture is asked for, and waits for this.
    #[serde(default)]
    pub photo_wait: Option<PhotoWait>,
    /// N4N0's light, when the avatar's N4N0 has one (the Light option).
    #[serde(default)]
    pub light: Option<N4n0Light>,
    /// The avatar worn's saved states.
    #[serde(default)]
    pub states: StatesView,
    /// A copied link can be dropped in the world as a card: the avatar's N4N0 screen is of version 5 or later.
    #[serde(default)]
    pub can_drop: bool,
    /// The link card the avatar's screen shows now, dropped in the world.
    #[serde(default)]
    pub card: Option<CardView>,
    /// Tracking smoothing as the menus show it; `None` where the app has none (`tracking_note` says why).
    #[serde(default)]
    pub tracking: Option<TrackingView>,
    #[serde(default)]
    pub tracking_note: String,
    /// The last suggestion a menu sent, numbered, and why it did not reach Orbiters (`None`: it did).
    #[serde(default)]
    pub suggestion: Option<(u32, Option<String>)>,
    /// The avatar's N4N0 version and the app's, as the bottom of Home shows them ("N4N0 1.0.9 · App 0.4.0").
    #[serde(default)]
    pub versions: String,
    /// The computer's keys typed for the overlay menu's keyboard, numbered, the last few.
    #[serde(default)]
    pub keys: Vec<(u32, orbiters_n4n0_core::menu::KeyInput)>,
    /// The video the world's player plays (VRChat's log), its title once known, and when it started (Unix seconds).
    #[serde(default)]
    pub world_video: Option<(String, Option<String>, Option<u64>)>,
    /// What stopped the last 3D picture asked for ("Open the camera before": VRChat's camera was closed), numbered: the
    /// menus show it on their 3D picture page.
    #[serde(default)]
    pub photo_note: Option<(u32, String)>,
    /// How the last Invite me a menu other than the screen's asked went (Previous instances), numbered.
    #[serde(default)]
    pub invite: Option<(u32, orbiters_n4n0_core::menu::InviteAnswer)>,
    /// The QR code scanner, as every menu shows it.
    #[serde(default)]
    pub qr: orbiters_n4n0_core::qr::QrView,
    /// The 3D captures as the app keeps them (the last one made, History's), and the VRChat friends a capture goes to
    /// while a menu's Share to … shows (contracts `Docs/n4n0.md`, Menu, from screen version 12).
    #[serde(default)]
    pub captures: Slice<orbiters_n4n0_core::captures::CapturesView>,
    #[serde(default)]
    pub friends: Slice<orbiters_n4n0_core::captures::Friends>,
    /// The worlds' feedback as the app keeps it, the player's actions not sent yet included (contracts `Docs/n4n0.md`,
    /// Menu, from screen version 13).
    #[serde(default)]
    pub feedback: orbiters_n4n0_core::feedback::FeedbackView,
    /// How many of N4N0's controller input parameters (contracts `Docs/n4n0-input.md`) the worn avatar lists.
    #[serde(default)]
    pub input_params: u8,
    /// The screen mirror as the overlay's menu shows it (from screen version 14: its card says why it is not there).
    #[serde(default)]
    pub mirror: orbiters_n4n0_core::mirror::MirrorView,
    /// The assistant's actions (REQUEST20 6): its log, what it does now, the page it asked to open.
    #[serde(default)]
    pub assistant: Slice<crate::assistant::AssistantView>,
    /// The Orbiters identity's epoch (0: not published yet): what the surfaces stamp their inputs with; a window drops what was
    /// being typed when it moves.
    #[serde(default)]
    pub account_epoch: u64,
    /// Whose that identity is.
    #[serde(default)]
    pub signed_as: SignedAs,
    /// The conversation's number (New conversation begins another): what a surface's New conversation names.
    #[serde(default)]
    pub conversation: u64,
}

/// Who is signed in to Orbiters, as far as it is known.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignedAs {
    #[default]
    Nobody,
    /// A credential whose member is not known yet, or an account file that could not be read: nobody's conversation, and the
    /// assistant waits.
    Unknown,
    Member,
}

// The avatar's states and the world feedback stay plain values for now (copied with the state, compared by value):
// `overlay/orbit` and `overlay/worlds`, which another change is rewriting, assign and keep them by their own type.
orbiters_core::parts!(N4n0Status {
    plain: [
        avatar_id, prop_sync, without_drone, manifest, avatar_read, controls, face, panel, listening, thinking, afk, confirmations, quota, voice, test_face, test_cycle, test_afk,
        bot, bot_keeps_menu, synced_bits, test_pictures, screen, player, player_designs, player_open, player_manual_open, player_light, hand, around, screen_open, desktop_mode, menu_request, menu_source, menu_toggle, dictation, photo_countdown, photo_wait, light, states,
        can_drop, card, tracking, tracking_note, suggestion, versions, keys, world_video, photo_note, invite, qr, feedback, input_params, mirror,
        account_epoch, signed_as, conversation,
    ],
    slices: [lines, videos, resources, calls, captures, friends, assistant],
    identity: [],
    nested: [],
});

/// Tracking smoothing (the app's SteamVR driver), as the Tracking page shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackingView {
    pub on: bool,
    /// Each kind's time constant in milliseconds: headset, controllers, trackers.
    pub ms: [u16; 3],
    /// What the driver does now.
    pub note: String,
}

/// Supported locomotion system detected on the worn avatar.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocomotionView {
    pub system_id: String,
    pub system_name: String,
    #[serde(default)]
    pub unwritable: Vec<String>,
    #[serde(default)]
    pub has_float: bool,
    /// Additional locomotion system names detected on the same avatar (dual-system avatars).
    #[serde(default)]
    pub secondary_systems: Vec<String>,
}

/// The saved states of the avatar worn, as the window and the menus show them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StatesView {
    /// The avatar they are for (`None`: VRChat's avatar is not known yet).
    pub avatar_id: Option<String>,
    /// The avatar's name: as set in its SDK (VRChat's OSCQuery `/avatar/name`), else as remembered with its states, else
    /// as VRChat's log calls it.
    pub avatar_name: Option<String>,
    pub states: Vec<StateView>,
    /// What the last save, apply or change said (an error too).
    pub note: Option<StatesNote>,
    /// A save is under way.
    pub saving: bool,
    /// Every avatar with saved states, and the avatar worn (with or without): the worn one first, then the one saved in
    /// last.
    #[serde(default)]
    pub avatars: Vec<AvatarView>,
    /// Supported locomotion system found on the avatar worn, if any.
    #[serde(default)]
    pub locomotion: Option<LocomotionView>,
    /// What carrying the pose onto the avatar worn came to, at the switch onto it (`None`: nothing was carried).
    #[serde(default)]
    pub pose_carry: Option<orbiters_n4n0_core::locomotion::CarryReport>,
}

/// An avatar's saved states, as the window's States page shows it: a card per avatar, opening its states.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AvatarView {
    pub id: String,
    /// Its name as set in its SDK (VRChat's OSCQuery `/avatar/name`), remembered with its states.
    pub name: Option<String>,
    /// The avatar worn now: only its states are applied and saved.
    pub worn: bool,
    pub states: Vec<StateView>,
}

/// A line about the states, numbered (each new one shows again, even when it says the same).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StatesNote {
    pub id: u64,
    pub text: String,
    pub error: bool,
}

/// One saved state.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StateView {
    pub id: String,
    pub name: String,
    pub saved_utc: String,
    /// Applied after each world join and each switch to this avatar.
    pub default: bool,
    /// Applying it puts the GoGoLoco pose back too, and the avatar's size.
    pub pose: bool,
    pub size: bool,
    /// The parameters it keeps, how many of them are GoGoLoco's pose, and the eye height it keeps (metres).
    pub parameters: usize,
    pub pose_parameters: usize,
    pub eye_height: Option<f32>,
}

/// What the window and the menus ask of the saved states.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum StateAction {
    /// Save how the avatar is now (`None`: named "State n"); applying it also puts back the avatar's size (`size`) and
    /// GoGoLoco's pose (`pose`), and it is the avatar's default (`default`).
    Save {
        name: Option<String>,
        #[serde(default)]
        size: bool,
        #[serde(default)]
        pose: bool,
        #[serde(default)]
        default: bool,
    },
    Apply {
        id: String,
    },
    /// Make `id` the default state (`None`: no default).
    Default {
        id: Option<String>,
    },
    Rename {
        id: String,
        name: String,
    },
    Delete {
        id: String,
    },
    /// Whether applying `id` puts the GoGoLoco pose and the avatar's size back too.
    Options {
        id: String,
        pose: bool,
        size: bool,
    },
}

/// A link card dropped in the world, as the window shows it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CardView {
    pub title: String,
    pub link: String,
    /// Whole seconds left.
    pub left: u32,
    /// Which card this is: one more for each card put out since N4N0 started, so that a drop is told from the card of an earlier one
    /// with the same link (CT5).
    #[serde(default)]
    pub serial: u32,
    /// Its `N4N0/Card/Out` went to VRChat: the card left Orbiters (not proof that VRChat heard it).
    #[serde(default)]
    pub out_sent: bool,
}

/// N4N0's light as the avatar holds it (`N4N0/Light/On`, `N4N0/Light/Color`, `N4N0/Light/Level`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct N4n0Light {
    pub on: bool,
    pub color: u8,
    pub level: f32,
}

/// N4N0 calls as the interface shows them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CallsStatus {
    pub link: CallLink,
    /// Friends who can be called now.
    pub contacts: Vec<CallContact>,
    /// Orbiters said who can be called (its contacts were read for this account and link): `contacts` is then a real
    /// answer, an empty one included. False before the first answer, after a sign-out or another account.
    #[serde(default)]
    pub contacts_known: bool,
    pub call: Option<CallView>,
    /// N4N0's panel lists the contacts, and which one is chosen.
    pub menu_open: bool,
    pub picked: usize,
}

/// Whether this member can use calls.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum CallLink {
    /// The Orbiters account has not N4N0 calls (`orbiters_core::features::N4N0_CALLS`), or that is not known yet (signed
    /// out, offline with nothing known, before the first look): every way into a call is closed, and Call shows greyed
    /// out as "Coming soon" wherever it is. What the service starts with.
    #[default]
    ComingSoon,
    Off,
    SignedOut,
    /// Neither VRCX, VRCNext nor VRChat's log says which VRChat account is used here.
    NoAccount,
    /// This VRChat account is not the member's verified link on Orbiters yet.
    NotLinked {
        account: String,
        source: String,
    },
    Linked {
        account: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CallContact {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CallPhase {
    /// Our call rings at the friend's.
    Calling,
    /// A friend's call rings here.
    Ringing,
    Connecting,
    Connected,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CallView {
    /// The app's number for it: what Answer, Hang up and Mute name.
    #[serde(default)]
    pub number: u64,
    pub name: String,
    pub phase: CallPhase,
    /// Connected, but its connection went (this computer or the friend's changed networks): another is being made.
    #[serde(default)]
    pub connecting_again: bool,
    pub incoming: bool,
    /// When it connected (Unix ms).
    pub connected_at_ms: Option<u64>,
    pub muted: bool,
    pub mic_level: f32,
    pub remote_level: f32,
}

/// What Call says where it is greyed out, on its tile and when pressed (the shared menu's words).
pub use orbiters_n4n0_core::menu::{CALLS_SOON, CALLS_SOON_WHY};

impl CallsStatus {
    /// Call is greyed out as "Coming soon" ([`CallLink::ComingSoon`]): nothing about calls can be used.
    pub fn coming_soon(&self) -> bool {
        self.link == CallLink::ComingSoon
    }

    /// Whether N4N0's menu can call friends here and, when not, what it says instead.
    pub fn menu_ready(&self) -> (bool, &'static str) {
        match &self.link {
            CallLink::Linked { .. } => (true, ""),
            CallLink::ComingSoon => (false, CALLS_SOON_WHY),
            // Kept as English: the menu draws what it holds through `tr`, so the note follows the language.
            CallLink::Off => (false, mark("Calls are off: Orbiters - N4N0 › Settings › N4N0 companion")),
            CallLink::SignedOut => (false, mark("Sign in to Orbiters to call friends")),
            CallLink::NoAccount => (false, mark("VRChat's account here is unknown: open VRChat")),
            CallLink::NotLinked { .. } => (false, mark("Link your VRChat account to use calls.")),
        }
    }

    /// Whether the VRChat friend shown as `name` can get an N4N0 call now (Enzo, 2026-12-04: Call greyed out for a friend
    /// who does not run Orbiters - N4N0 signed in to Orbiters): `Some` only once Orbiters answered who can be called for
    /// this linked account ([`Self::contacts_known`]), `None` while that is not known (calls not linked here, not asked
    /// yet, a server that cannot tell), where Call stays as it was. Contacts carry no VRChat id, only the display name of
    /// their verified link: compared as VRChat shows names, ignoring case and outer spaces.
    pub fn callable(&self, name: &str) -> Option<bool> {
        if !matches!(self.link, CallLink::Linked { .. }) || !self.contacts_known {
            return None;
        }
        let name = name.trim().to_lowercase();
        Some(!name.is_empty() && self.contacts.iter().any(|c| c.name.trim().to_lowercase() == name))
    }

    /// The friends who can be called, as N4N0's menu lists them.
    pub fn menu_contacts(&self) -> Vec<orbiters_n4n0_core::menu::Contact> {
        self.contacts.iter().map(|c| orbiters_n4n0_core::menu::Contact { id: c.id.clone(), name: c.name.clone() }).collect()
    }

    /// The call as N4N0's menu shows it, at Unix time `now_ms`.
    pub fn menu_call(&self, now_ms: u64) -> Option<orbiters_n4n0_core::menu::Call> {
        use orbiters_n4n0_core::menu::Call;
        self.call.as_ref().map(|c| match c.phase {
            CallPhase::Ringing => Call::Ringing { name: c.name.clone() },
            CallPhase::Calling | CallPhase::Connecting => Call::Calling { name: c.name.clone() },
            CallPhase::Connected => {
                Call::Connected { name: c.name.clone(), seconds: c.connected_at_ms.map_or(0, |at| now_ms.saturating_sub(at) / 1000), muted: c.muted }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn linked(known: bool, names: &[&str]) -> CallsStatus {
        let contacts = names.iter().enumerate().map(|(i, n)| CallContact { id: format!("c_{i}"), name: n.to_string() }).collect();
        CallsStatus { link: CallLink::Linked { account: "usr_1".into() }, contacts, contacts_known: known, ..Default::default() }
    }

    /// Enzo, 2026-12-04: Call is greyed out only on Orbiters' real "no" for that friend; while calls cannot tell (not linked
    /// here, not asked yet), nothing is said and Call stays as it was.
    #[test]
    fn a_friend_is_callable_only_by_orbiters_answer_and_unknown_until_it_comes() {
        assert_eq!(CallsStatus::default().callable("Nova Sample"), None, "calls not open here");
        let signed_out = CallsStatus { link: CallLink::SignedOut, contacts_known: true, ..Default::default() };
        assert_eq!(signed_out.callable("Nova Sample"), None);
        assert_eq!(linked(false, &[]).callable("Nova Sample"), None, "not asked yet");
        assert_eq!(linked(true, &["Pixel Fox", " nova sample "]).callable("Nova Sample"), Some(true), "as VRChat shows names");
        assert_eq!(linked(true, &["Pixel Fox"]).callable("Nova Sample"), Some(false));
        assert_eq!(linked(true, &[]).callable("Nova Sample"), Some(false), "nobody can be called: a real answer");
        assert_eq!(linked(true, &[""]).callable(""), Some(false), "a friend without a name is never matched");
        // An older service's status (no such field) reads as not known.
        let old: CallsStatus = serde_json::from_value(serde_json::json!({ "link": { "state": "linked", "account": "usr_1" }, "contacts": [], "call": null, "menu_open": false, "picked": 0 })).unwrap();
        assert_eq!(old.callable("Nova Sample"), None);
    }
}

/// What a toast and the Avatar state sheet say of a carry's end: kept, or why not, in words for someone who does not
/// know the add-ons.
pub fn pose_report_notice(report: &orbiters_n4n0_core::locomotion::CarryReport) -> (NoticeKind, String) {
    use orbiters_i18n::tr;
    use orbiters_n4n0_core::locomotion::{self, CarryReport as R};
    let addon = |id: &str| locomotion::addon_display_name(id).to_string();
    match report {
        R::Kept { system_id } => (NoticeKind::Success, tr!("Pose kept ({addon})", addon = addon(system_id))),
        R::NotFullyRestored { system_id } => {
            (NoticeKind::Warning, tr!("Could not fully restore your pose on {system}.", system = addon(system_id)))
        }
        R::NoAddon => (NoticeKind::Info, tr("Pose not kept: this avatar has no sitting or lying add-on N4N0 knows").to_string()),
        R::NoMatchingPose { system_id } => {
            (NoticeKind::Info, tr!("Pose not kept: {addon} on this avatar has no pose like it", addon = addon(system_id)))
        }
        R::UnknownPose => (
            NoticeKind::Info,
            tr("Pose not kept: chosen before N4N0 was watching. Choose it again to keep it next time").to_string(),
        ),
        R::NoAnswer => (NoticeKind::Warning, tr("Pose not kept: the new avatar did not answer in time").to_string()),
    }
}
