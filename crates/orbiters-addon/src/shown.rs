//! What the app shows of the add-on, and what Settings asks of it: plain data, sent over the app's own link to its window.

use super::front_door::clients::{Change, Client, ClientStatus};
use serde::{Deserialize, Serialize};

/// The hotkey that pauses an agent, as the person reads it.
pub const HOTKEY: &str = "Ctrl+Alt+F12";

/// Where the add-on is, between not being there and running: as the app itself verified it, whatever the add-on says.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "at", rename_all = "snake_case")]
pub enum Part {
    /// None is installed, and none is offered to this account for this computer (the server says no more than that).
    #[default]
    None,
    /// None is installed, and whether one is offered is not known: nothing that counts answered.
    Unknown,
    /// One is offered: its version, and how much it would fetch.
    Offered { version: String, bytes: u64 },
    /// It is being fetched and checked: how much of how much.
    Getting { version: String, bytes: u64, of: u64 },
    /// Installed.
    Installed { version: String, run: Run, update: Option<String> },
}

impl Part {
    pub fn installed(&self) -> bool {
        matches!(self, Self::Installed { .. })
    }
}

/// Whether the installed add-on runs, and why not.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "run", rename_all = "snake_case")]
pub enum Run {
    /// It is not asked for: off in Settings, or not for this account.
    Off,
    /// The server is asked first, or it is starting.
    Starting,
    Running,
    /// It may not run, or does not: why.
    Not { why: Why },
}

/// Why an installed add-on does not run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "why", rename_all = "snake_case")]
pub enum Why {
    /// The server has not answered lately, or said no.
    NotAnswered,
    /// What is allowed no longer has this version (or has not yet): an update, or a newer Orbiters - N4N0, may.
    NotAllowed,
    /// It speaks another protocol than this Orbiters - N4N0.
    Protocol,
    /// What says it is allowed is over, and no newer one came.
    Over,
    /// This computer's clock is before a time already seen.
    Clock,
    /// Its files are not the ones that were verified.
    Files,
    /// It ended by itself, or would not start: again and again.
    Ends { said: String },
}

/// What of the add-on's reaches outside this computer's own VRChats, and so asks the person.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Class {
    /// Private instances made under the VRChat account signed in in the app.
    Instances,
    /// Labels given to worlds under the Orbiters account.
    Labels,
    /// Pictures and 3D views put on Orbiters.
    Publish,
    /// Its own pictures' files deleted.
    Delete,
    /// The app moved to Orbiters' other environment.
    Environment,
    /// The person's own VRChat pictures of a world of theirs put on Orbiters: each time, those very pictures.
    Pictures,
}

impl Class {
        pub const ALL: [Self; 6] = [Self::Instances, Self::Labels, Self::Publish, Self::Delete, Self::Environment, Self::Pictures];

    /// Whether the person may allow it once and for all; the others are answered one by one.
    pub fn standing(self) -> bool {
        !matches!(self, Self::Environment | Self::Pictures)
    }

    /// Whether, not allowed once and for all, each is asked of the person; the others are just off.
    pub fn asked(self) -> bool {
        !matches!(self, Self::Instances | Self::Labels)
    }
}

/// A request waiting for the person's answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub id: u64,
    pub class: Class,
    /// What it is about: the picture, the visibility, the world, where it would go.
    pub about: String,
    /// Every file it is about, as the person finds it.
    #[serde(default)]
    pub items: Vec<Item>,
    /// Unix seconds.
    pub at: u64,
}

/// One of the files a request is about.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub name: String,
    /// The folder it is in.
    pub folder: String,
    pub bytes: u64,
    /// When it was last written (Unix seconds).
    pub at: u64,
}

/// What came of something the add-on was let do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Begun, and its end not known (it is under way, or the app ended meanwhile).
    #[default]
    Begun,
    Done,
    Failed,
    /// It was called off before it was done.
    Stopped,
}

/// A permission used.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Use {
    /// Unix seconds.
    pub at: u64,
    pub class: Class,
    pub about: String,
    #[serde(default)]
    pub outcome: Outcome,
    /// Which one it is, for its outcome.
    #[serde(default)]
    pub id: u64,
}

/// What the person allowed the add-on, what it asks them, and what it did with it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Consent {
    /// Allowed once and for all.
    pub allowed: Vec<Class>,
    pub requests: Vec<Request>,
    /// The newest first.
    pub uses: Vec<Use>,
    /// The person paused it in Settings: the app refuses every effect until they resume there.
    #[serde(default)]
    pub held: bool,
}

/// Why the agent is paused now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "by", rename_all = "snake_case")]
pub enum Paused {
    /// The person's own input: over `resumes_in_s` after the last of it.
    Person { resumes_in_s: u64 },
    /// The hotkey or the window's Pause: over when resumed.
    Held,
}

/// Which kind of computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    Windows,
    Macos,
    Linux,
}

/// What this computer's VRChat can be made to do: Settings says only what is true here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capabilities {
    pub platform: Platform,
    /// VRChats of their own beside others.
    pub side_sessions: bool,
    /// VRChat's `--profile` for the main session.
    pub profiles: bool,
    /// A running VRChat handed an instance's link.
    pub travel_by_link: bool,
    /// OSC input into the game.
    pub osc_input: bool,
    /// Keys and clicks into the game's window.
    pub keys_and_mouse: bool,
    /// 3D pictures through the app's capture.
    pub capture_3d: bool,
    /// VR sessions in the developer sandbox.
    pub vr_sandbox: bool,
    /// A hotkey that pauses the agent ([`HOTKEY`]).
    pub hotkey: bool,
    /// A screenshot only once the game is in a world, a private one of the account's (a Mac: its game's log can be lost
    /// or replaced, and nothing between worlds is proven to be the instance made for it). Windows also takes the loading
    /// screens between worlds.
    pub screenshot_needs_arrival: bool,
}

impl Default for Capabilities {
    fn default() -> Self {
        Self::here()
    }
}

impl Capabilities {
    /// Everything: Windows.
    pub const WINDOWS: Self = Self {
        platform: Platform::Windows,
        side_sessions: true,
        profiles: true,
        travel_by_link: true,
        osc_input: true,
        keys_and_mouse: true,
        capture_3d: true,
        vr_sandbox: true,
        hotkey: true,
        screenshot_needs_arrival: false,
    };

    /// A Mac: observe and travel.
    pub const MAC: Self = Self {
        platform: Platform::Macos,
        side_sessions: false,
        profiles: false,
        travel_by_link: false,
        osc_input: false,
        keys_and_mouse: false,
        capture_3d: false,
        vr_sandbox: false,
        hotkey: false,
        screenshot_needs_arrival: true,
    };

    /// Linux: nothing, and the bridge is not offered there (`orbiters_core::here::Here::bridge`, the owner's decision): what still
    /// asks is refused.
    pub const LINUX: Self = Self { platform: Platform::Linux, ..Self::MAC };

    /// This computer's.
    pub fn here() -> Self {
        if cfg!(target_os = "macos") {
            Self::MAC
        } else if cfg!(target_os = "linux") {
            Self::LINUX
        } else {
            Self::WINDOWS
        }
    }

    pub fn all(&self) -> bool {
        *self == Self { platform: self.platform, ..Self::WINDOWS }
    }
}

/// One line of the log of recent actions.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogLine {
    /// Unix seconds.
    pub at: u64,
    pub text: String,
    /// The action did what was asked.
    pub ok: bool,
}

/// The client last heard from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientSeen {
    pub name: String,
    /// It made a request within the last minute, or one is running.
    pub connected: bool,
}

/// What Settings shows. The token is in it because Settings shows it to give to a client: only for an account the server
/// says has the feature, and only over the app's own link to its window.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Status {
    /// Where the add-on is.
    #[serde(default)]
    pub part: Part,
    /// Why it was not installed, when it was asked to be.
    #[serde(default)]
    pub install_failed: Option<String>,
    /// The server says this account has the feature (recently enough): Settings shows the Experimental section.
    pub allowed: bool,
    pub listening: bool,
    /// `http://127.0.0.1:<port>/mcp`.
    pub address: Option<String>,
    pub token: Option<String>,
    pub client: Option<ClientSeen>,
    pub paused: Option<Paused>,
    /// An action is running right now.
    pub acting: bool,
    pub log: Vec<LogLine>,
    /// Why it does not listen although it is on, or what does not work.
    pub problem: Option<String>,
    /// The hotkey was taken by another program: the person's input and Stop still work.
    pub hotkey_taken: bool,
    /// The agents it can be added to, and what each of them has.
    pub clients: Vec<ClientStatus>,
    /// The VRChats an agent drives (process ids): the person's tools stay off them (the desktop's camera column,
    /// `overlay::orbit::desktop`).
    #[serde(default)]
    pub driven: Vec<u32>,
    /// What this computer's VRChat can be made to do: Settings says only what is true here.
    #[serde(default)]
    pub capabilities: Capabilities,
    /// Whether macOS lets the capturing process record the screen (`None`: not asked, or not a Mac).
    #[serde(default)]
    pub screen_recording: Option<bool>,
    /// Its keys' file is there and cannot be read: Settings offers to reset the token (the file is kept aside).
    #[serde(default)]
    pub keys_unreadable: bool,
    /// Its keys are kept on this computer: an agent may have been given them.
    #[serde(default)]
    pub saved: bool,
}

impl Status {
    /// Whether Settings has a card for it: the account has the feature, or (without the add-on) something of it is left on this
    /// computer that the person can turn off, put right or take away.
    pub fn shown(&self) -> bool {
        self.allowed || (!self.part.installed() && (self.listening || self.keys_unreadable || self.saved || self.problem.is_some()))
    }
}

/// What the add-on says of itself, whole: what it alone knows. The rest of [`Status`] is the app's.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Said {
    /// It hears the person and its guard runs: a client's requests can be given to it.
    pub open: bool,
    /// Why not, although it is on.
    pub problem: Option<String>,
    pub client: Option<ClientSeen>,
    pub paused: Option<Paused>,
    pub acting: bool,
    pub log: Vec<LogLine>,
    pub hotkey_taken: bool,
    pub capabilities: Capabilities,
    pub screen_recording: Option<bool>,
}

/// What of the person's the add-on does itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Order {
    /// Takes control back: releases input, ends what runs, and lets the game be.
    Stop,
    Pause,
    Resume,
    /// macOS: asks for the Screen Recording permission, for the process that captures.
    AllowScreenRecording,
}

/// What Settings asks of the service.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Command {
    /// Adds it to an agent, updates what it has, or takes it away.
    Client { client: Client, change: Change },
    /// Settings is shown: what the agents have is asked again.
    CheckClients,
    /// Takes control back at once: releases input, ends what runs, and turns it off.
    Stop,
    /// Pauses the agent until resumed.
    Pause,
    Resume,
    /// A new token: clients have to be given it again.
    NewToken,
    /// While closed because its keys' file cannot be read: that file kept aside, new keys made, the agents updated.
    ResetToken,
    /// macOS: asks for the Screen Recording permission the screenshots need, for the process that captures (the service).
    AllowScreenRecording,
    /// The person allows a kind of thing once and for all, or no more. The app's own to do: the add-on never hears of it.
    Permission { class: Class, on: bool },
    /// The person's answer to a request. The app's own too.
    Answer { request: u64, allow: bool },
    /// Fetches, checks and installs the add-on the server offers, or the newer one.
    Install,
    /// Leaves that off.
    CancelInstall,
    /// Takes the installed add-on off this computer.
    Uninstall,
}

impl Command {
    /// What of it is the add-on's.
    pub fn order(self) -> Option<Order> {
        match self {
            Self::Stop => Some(Order::Stop),
            Self::Pause => Some(Order::Pause),
            Self::Resume => Some(Order::Resume),
            Self::AllowScreenRecording => Some(Order::AllowScreenRecording),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_is_shown_to_those_who_have_it_or_have_something_left_of_it() {
        let run = Run::Running;
        let installed = Status { part: Part::Installed { version: "1.0.0".into(), run, update: None }, ..Default::default() };
        assert!(!installed.shown(), "an account without it sees no trace of it");
        assert!(Status { allowed: true, ..installed.clone() }.shown());
        assert!(!Status { problem: Some("x".into()), listening: true, ..installed }.shown());
        for part in [Part::None, Part::Unknown, Part::Offered { version: "1.0.0".into(), bytes: 1 }] {
            let absent = Status { part, ..Default::default() };
            assert!(!absent.shown());
            assert!(Status { listening: true, ..absent.clone() }.shown(), "something answers here: it can be turned off");
            assert!(Status { keys_unreadable: true, ..absent.clone() }.shown());
            assert!(Status { problem: Some("the port is taken".into()), ..absent.clone() }.shown(), "on, and it cannot listen");
            assert!(Status { saved: true, ..absent.clone() }.shown(), "off, and a client may still have it: it can be looked at and taken away");
            assert!(Status { allowed: true, ..absent }.shown(), "told that there is none");
        }
        // A status sent without the part says none.
        let mut old = serde_json::to_value(Status::default()).unwrap();
        old.as_object_mut().unwrap().remove("part");
        assert_eq!(serde_json::from_value::<Status>(old).unwrap().part, Part::None);
    }
}
