//! What a flow can feel, as the service shows it (batch 1239; the model: `orbiters_n4n0_core::senses`, what measures: `controller/senses.rs`).

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Status {
    /// VRChat's frames are wanted: whoever draws beside it (the overlay in VR, the desktop panels' process) sends each second of them.
    pub frames: bool,
    /// While the page asks ([`crate::controller::Controller::senses_look`]).
    pub now: Option<Now>,
    /// The person is muted in VRChat (known while a flow waits for a phrase).
    pub muted: bool,
    /// A pose is, or was, shown to N4N0 ([`crate::controller::Controller::senses_learn`]).
    pub learn: Option<Learn>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "learn", rename_all = "snake_case")]
pub enum Learn {
    /// The person is to take it now.
    Waiting,
    Pose { held: orbiters_n4n0_core::senses::poses::Held },
    /// None was taken, or the avatar says nothing of it.
    Nothing,
}

/// What the page asks of the service.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "ask", rename_all = "snake_case")]
pub enum Ask {
    /// Every second or so while it shows `state.senses.now`.
    Look,
    /// "Learn this pose" begins, or its answer was taken or given up.
    Learn { on: bool },
}

/// What is measured now; none: not known.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Now {
    /// VRChat's frames a second over the last few seconds.
    pub fps: Option<u32>,
    /// The connection's ping (ms).
    pub ping: Option<u32>,
    /// VRChat runs on the desktop and Windows does not let its frames be counted ([`Now::says`]).
    pub uncounted: bool,
}

impl Now {
    /// Why a flow that starts by VRChat's frames will not start, for the page to say beside it.
    pub fn says(&self) -> Option<String> {
        self.uncounted.then(|| orbiters_i18n::tr!("Windows does not let VRChat's frames be counted on the desktop here. In VR they are counted."))
    }
}

/// What N4N0's ears do for a flow that waits for a phrase, for the page to say beside it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ears {
    /// Not on this computer (Linux).
    NotHere,
    /// Their speech models are not installed: [`Ears::says`] asks, and [`orbiters_n4n0::Command::InstallVoice`] is the yes.
    Missing,
    Installing(f32),
    /// They stopped, and why.
    Failed,
    /// They open with VRChat.
    Asleep,
    /// The person is muted in VRChat, and the flow listens only while they are not.
    Muted,
    /// The microphone opens, or the recogniser loads.
    GettingReady,
    Open,
}

impl Ears {
    /// `feel`: the phrases it waits for ([`Feel::Said`]), whether its flow is on yet or not.
    ///
    /// [`Feel::Said`]: orbiters_n4n0_core::senses::Feel::Said
    pub fn of(snap: &crate::state::Snapshot, feel: &orbiters_n4n0_core::senses::Feel) -> Self {
        let voice = &snap.n4n0.voice;
        let orbiters_n4n0_core::senses::Feel::Said { while_muted, without_vrchat, .. } = feel else { return Ears::Asleep };
        let playing = snap.vrchat.running && !snap.vrchat.remote;
        if !orbiters_core::here::HERE.sound {
            Ears::NotHere
        } else if let Some(done) = voice.downloading {
            Ears::Installing(done)
        } else if !voice.installed {
            Ears::Missing
        } else if !playing && !without_vrchat {
            Ears::Asleep
        } else if playing && snap.senses.muted && !while_muted {
            Ears::Muted
        } else if voice.phrases && voice.mic.is_some() && voice.recognizer_loaded {
            Ears::Open
        } else if voice.error.is_some() {
            Ears::Failed
        } else {
            Ears::GettingReady
        }
    }

    pub fn says(self) -> String {
        use orbiters_i18n::tr;
        match self {
            Ears::NotHere => tr("N4N0 does not hear you on this computer yet").into(),
            Ears::Missing => tr("To hear you, N4N0 needs its speech models: about 490 MB to download. They run on this computer, and nothing you say leaves it.").into(),
            Ears::Installing(done) => tr!("Downloading the speech models… {percent} %", percent = format!("{:.0}", done * 100.0)),
            Ears::Failed => tr("N4N0 cannot hear you now").into(),
            Ears::Asleep => tr("N4N0 listens once VRChat runs").into(),
            Ears::Muted => tr("You are muted in VRChat: N4N0 does not listen").into(),
            Ears::GettingReady => tr("N4N0 opens your microphone").into(),
            Ears::Open => tr("N4N0 listens to your microphone").into(),
        }
    }
}

/// Under the switch of a phrase flow that listens while muted: said before it is on, never found out after.
pub fn while_muted_says(on: bool) -> &'static str {
    if on {
        orbiters_i18n::tr("N4N0 hears you even while you are muted in VRChat. What you say stays on this computer and is not kept.")
    } else {
        orbiters_i18n::tr("While you are muted in VRChat, N4N0 does not listen.")
    }
}

/// The microphone is open for a flow's phrases now: the app shows it wherever the person looks.
pub fn listens(snap: &crate::state::Snapshot) -> bool {
    snap.n4n0.voice.phrases && snap.n4n0.voice.mic.is_some()
}

/// Whether VRChat's frames can be counted on this system: from SteamVR, or from its window on Windows.
pub const FRAMES_HERE: bool = !cfg!(target_os = "macos");
