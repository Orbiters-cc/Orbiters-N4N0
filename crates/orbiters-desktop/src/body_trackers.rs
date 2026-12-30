//! Body trackers: what the service says of them, what a surface can ask, and their words. The window's page draws from here, and the
//! headset's sheet can. No serial is in it: a tracker has a number here, which is this run's alone.

use orbiters_i18n::{mark, tr, tr_n};
use orbiters_trackers::{Battery, Part, State};
use serde::{Deserialize, Serialize};

pub const TITLE: &str = mark("Trackers");

/// What `status` says when there is nothing: no trackers were added, and nothing runs.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Status {
    /// The person added Slime trackers on this computer.
    pub added: bool,
    /// Some are known, from another computer of theirs or from before, and none are used here.
    pub elsewhere: bool,
    /// What the server needs is on its way.
    pub getting: Option<Getting>,
    pub server: Server,
    pub list: Vec<Item>,
    /// Trackers that call and nobody said yet whose they are.
    pub calling: u8,
    pub setup: Option<Setup>,
    pub reset: Option<Reset>,
    pub problem: Option<Problem>,
    /// The person's height, once they said it.
    pub height_cm: Option<u16>,
    /// A game in the headset gets them.
    pub in_game: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Getting {
    Downloading { percent: u8, megabytes: u16 },
    Checking,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Server {
    #[default]
    Off,
    Starting,
    On,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: u32,
    pub name: Option<String>,
    pub part: Option<Part>,
    /// None: not known yet, or nobody looks.
    pub state: Option<State>,
    pub battery: Option<Battery>,
}

/// The first time, step by step. Each goes on by itself once it is done, but for those that need the person's word.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Setup {
    Find { found: u8 },
    /// The tracker worn there is to be tapped; `placed` of `found` are done.
    Tap { part: Part, placed: u8, found: u8 },
    Height,
    /// `again`: it did not work.
    Stand { again: bool },
    Lean,
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reset {
    /// This many seconds are left.
    Counting(u8),
    Done,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Problem {
    /// macOS keeps this app off the local network.
    LocalNetwork,
    NobodyAnswers,
    /// The person's own SlimeVR runs.
    SlimeVrOpen,
    NoDownload,
    /// The server ended or did not answer.
    NoStart,
    /// VRChat runs in the headset, and was started before the trackers were there.
    NotInGame,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ask {
    /// The page is shown: said again every [`LOOK_EVERY`] while it is. The server runs that long.
    Look,
    /// Slime trackers are added: what they need is got, and the first time begins.
    Add,
    /// The first time once more, for trackers that are known.
    SetUp,
    /// None is worn at the part asked for.
    Skip,
    Height(u16),
    /// The person stands: the count begins.
    Ready,
    Leave,
    Reset,
    StopReset,
    Place { id: u32, part: Option<Part> },
    Rename { id: u32, name: String },
    Remove { id: u32 },
    /// Those that call are theirs, or are not.
    Theirs(bool),
    TryAgain,
    /// None are used on this computer any more.
    Off,
}

pub const LOOK_EVERY: f64 = 2.0;
/// A tracker under this share of its battery is said.
pub const LOW: f32 = 0.15;
/// The heights that can be chosen, in centimetres.
pub const HEIGHTS: std::ops::RangeInclusive<u16> = 120..=220;

/// Where Slime trackers are worn, from the head down.
pub const PLACES: [Part; 10] = [
    Part::UpperChest, Part::Hip, Part::LeftUpperArm, Part::RightUpperArm, Part::LeftUpperLeg, Part::RightUpperLeg, Part::LeftLowerLeg, Part::RightLowerLeg, Part::LeftFoot, Part::RightFoot,
];

/// The few names people have for the places.
pub fn part_name(part: Part) -> &'static str {
    use Part::*;
    match part {
        Head => tr("Head"),
        Neck => tr("Neck"),
        UpperChest | LowerChest => tr("Chest"),
        Hip | LowerWaist | UpperWaist => tr("Waist"),
        LeftShoulder => tr("Left shoulder"),
        RightShoulder => tr("Right shoulder"),
        LeftUpperArm | LeftElbow => tr("Left upper arm"),
        RightUpperArm | RightElbow => tr("Right upper arm"),
        LeftLowerArm | LeftWrist => tr("Left forearm"),
        RightLowerArm | RightWrist => tr("Right forearm"),
        LeftHand => tr("Left hand"),
        RightHand => tr("Right hand"),
        LeftUpperLeg | LeftKnee => tr("Left thigh"),
        RightUpperLeg | RightKnee => tr("Right thigh"),
        LeftLowerLeg | LeftAnkle => tr("Left ankle"),
        RightLowerLeg | RightAnkle => tr("Right ankle"),
        LeftFoot => tr("Left foot"),
        RightFoot => tr("Right foot"),
    }
}

/// What is asked for at a part: a whole sentence for each, as a language bends its words.
pub fn tap_words(part: Part) -> &'static str {
    use Part::*;
    match part {
        UpperChest | LowerChest => tr("Tap the tracker you wear on your chest"),
        LeftUpperArm => tr("Tap the tracker you wear on your left upper arm"),
        RightUpperArm => tr("Tap the tracker you wear on your right upper arm"),
        LeftUpperLeg => tr("Tap the tracker you wear on your left thigh"),
        RightUpperLeg => tr("Tap the tracker you wear on your right thigh"),
        LeftLowerLeg => tr("Tap the tracker you wear on your left ankle"),
        RightLowerLeg => tr("Tap the tracker you wear on your right ankle"),
        LeftFoot => tr("Tap the tracker you wear on your left foot"),
        RightFoot => tr("Tap the tracker you wear on your right foot"),
        _ => tr("Tap the tracker you wear on your waist"),
    }
}

impl Problem {
    pub fn words(self) -> &'static str {
        match self {
            Problem::LocalNetwork => tr("macOS keeps N4N0 from finding your trackers. In System Settings, open Privacy & Security, Local Network, and turn N4N0 on."),
            Problem::NobodyAnswers => tr("No tracker answers. Turn them on, and check that they use the same Wi-Fi as this computer."),
            Problem::SlimeVrOpen => tr("SlimeVR is open on this computer, and your trackers talk to one program only. Quit it, and N4N0 goes on."),
            Problem::NoDownload => tr("What your trackers need could not be downloaded. Check your internet connection, then try again."),
            Problem::NoStart => tr("What listens to your trackers did not start."),
            Problem::NotInGame => tr("VRChat was started without your trackers. Quit it, then press Play in VR again."),
        }
    }
}

impl Item {
    /// Its own name, or where it is worn.
    pub fn title(&self) -> String {
        match (&self.name, self.part) {
            (Some(name), _) => name.clone(),
            (None, Some(part)) => part_name(part).to_string(),
            (None, None) => tr("New tracker").to_string(),
        }
    }

    pub fn percent(&self) -> Option<u8> {
        self.battery.map(|b| (b.share * 100.0).round() as u8)
    }

    pub fn is_low(&self) -> bool {
        self.is_on() && self.battery.is_some_and(|b| b.share < LOW && !b.charging)
    }

    pub fn is_on(&self) -> bool {
        matches!(self.state, Some(State::Good | State::Weak | State::NotPlaced))
    }

    /// What to know of it beside its battery, and whether something is to be done about it.
    pub fn note(&self) -> Option<(&'static str, bool)> {
        Some(match self.state? {
            State::Off => (tr("Off"), false),
            State::Lost => (tr("Doesn't answer"), true),
            State::Broken => (tr("Has a fault"), true),
            State::NeedsUpdate => (tr("Needs an update in SlimeVR's app"), true),
            State::NotPlaced => (tr("Choose where you wear it"), true),
            State::Weak => (tr("Weak Wi-Fi"), true),
            State::Good if self.is_low() => (tr("Charge it soon"), true),
            State::Good if self.battery.is_some_and(|b| b.charging) => (tr("Charging"), false),
            State::Good => return None,
        })
    }
}

impl Status {
    pub fn on(&self) -> usize {
        self.list.iter().filter(|i| i.is_on()).count()
    }

    /// The page's one line of how things are.
    pub fn line(&self) -> String {
        if self.server != Server::On && self.on() == 0 {
            return tr("N4N0 looks for your trackers.").to_string();
        }
        if self.on() == 0 {
            return tr("Your trackers are off.").to_string();
        }
        let on = tr_n("{count} tracker is on.", "{count} trackers are on.", self.on() as u64);
        match self.in_game {
            true => format!("{on} {}", tr("VRChat uses them.")),
            false => on,
        }
    }

    /// Under Play in VR, while VRChat runs there: nothing when all is well.
    pub fn play_line(&self) -> Option<String> {
        if !self.added {
            return None;
        }
        if let Some(problem) = self.problem {
            return Some(problem.words().to_string());
        }
        if let Some(low) = self.list.iter().find(|i| i.part.is_some() && i.is_low()) {
            return Some(low_words(low));
        }
        // (All of them off: the person plays without.)
        let off = self.list.iter().find(|i| i.part.is_some() && matches!(i.state, Some(State::Off | State::Lost)))?;
        (self.on() > 0).then(|| tr!("{tracker} is off. You can play without it.", tracker = off.title()))
    }
}

pub fn low_words(item: &Item) -> String {
    tr!("{tracker} has {percent} % battery left.", tracker = item.title(), percent = item.percent().unwrap_or(0))
}

pub fn silent_words(item: &Item) -> String {
    tr!("{tracker} stopped answering.", tracker = item.title())
}

/// Whether this computer can have Slime trackers. Windows gets them with its own way into SteamVR; until then nothing of them shows there.
pub fn offered(snap: &crate::state::Snapshot) -> bool {
    cfg!(target_os = "macos") && (snap.launcher.vr.offered || snap.trackers.added)
}

/// A height as people say it: centimetres, and feet beside them.
pub fn height_words(cm: u16) -> String {
    let inches = (f32::from(cm) / 2.54).round() as u32;
    tr!("{cm} cm · {feet}′ {inches}″", cm = cm, feet = inches / 12, inches = inches % 12)
}

/// A person who is not there, for the pictures and the tests.
pub fn made_up() -> Status {
    let one = |id, part, share: f32, state| Item { id, name: None, part: Some(part), state: Some(state), battery: Some(Battery { share, charging: false }) };
    Status {
        added: true,
        server: Server::On,
        list: vec![
            one(0, Part::Hip, 0.82, State::Good),
            one(1, Part::LeftUpperLeg, 0.64, State::Good),
            one(2, Part::RightUpperLeg, 0.71, State::Good),
            one(3, Part::LeftLowerLeg, 0.76, State::Good),
            one(4, Part::RightLowerLeg, 0.58, State::Good),
            one(5, Part::UpperChest, 0.90, State::Good),
        ],
        height_cm: Some(175),
        ..Default::default()
    }
}
