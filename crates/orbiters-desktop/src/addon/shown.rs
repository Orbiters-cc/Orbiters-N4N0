//! What the app shows of the add-on, and what Settings asks of it: plain data, sent over the app's own link to its window.

use super::front_door::clients::{Change, Client, ClientStatus};
use serde::{Deserialize, Serialize};

/// The hotkey that pauses an agent, as the person reads it.
#[cfg_attr(not(feature = "bridge"), allow(dead_code))]
pub const HOTKEY: &str = "Ctrl+Alt+F12";

/// Whether the add-on is there at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    Included,
    /// This build of the app has none.
    NotIncluded,
}

/// What this build has.
impl Default for Part {
    fn default() -> Self {
        if super::INCLUDED {
            Self::Included
        } else {
            Self::NotIncluded
        }
    }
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
    #[cfg_attr(not(feature = "bridge"), allow(dead_code))]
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
    /// Whether the add-on is there.
    #[serde(default)]
    pub part: Part,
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
        self.allowed || (self.part == Part::NotIncluded && (self.listening || self.keys_unreadable || self.saved || self.problem.is_some()))
    }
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_is_shown_to_those_who_have_it_or_have_something_left_of_it() {
        let integrated = Status { part: Part::Included, ..Default::default() };
        assert!(!integrated.shown(), "an account without it sees no trace of it");
        assert!(Status { allowed: true, ..integrated.clone() }.shown());
        assert!(!Status { problem: Some("x".into()), listening: true, ..integrated }.shown());
        let absent = Status { part: Part::NotIncluded, ..Default::default() };
        assert!(!absent.shown());
        assert!(Status { listening: true, ..absent.clone() }.shown(), "something answers here: it can be turned off");
        assert!(Status { keys_unreadable: true, ..absent.clone() }.shown());
        assert!(Status { problem: Some("the port is taken".into()), ..absent.clone() }.shown(), "on, and it cannot listen");
        assert!(Status { saved: true, ..absent.clone() }.shown(), "off, and a client may still have it: it can be looked at and taken away");
        assert!(Status { allowed: true, ..absent }.shown(), "told that this build has none");
        // A status sent without the part is of what this build is.
        let mut old = serde_json::to_value(Status::default()).unwrap();
        old.as_object_mut().unwrap().remove("part");
        assert_eq!(serde_json::from_value::<Status>(old).unwrap().part, Part::default());
        assert_eq!(Part::default() == Part::Included, crate::addon::INCLUDED);
    }
}
