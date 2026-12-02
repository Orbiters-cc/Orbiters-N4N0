//! `controller::public_avatars`'s part of the state (moved here unchanged: the state is below the service, `layers`).

use orbiters_i18n::{mark, tr};
use serde::{Deserialize, Serialize};

/// What the gallery shows of the last Equip.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    pub equip: Option<Equip>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Equip {
    pub id: String,
    pub name: String,
    pub state: EquipState,
    /// Bumped at each press: a late answer to an older one changes nothing.
    pub serial: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EquipState {
    Busy,
    Worn,
    Failed(Why),
}

/// Why an avatar could not be put on, each with what to do about it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Why {
    /// The server does not offer VRChat's sign-in to this Orbiters account now.
    Gated,
    /// Not signed in to VRChat in the app.
    SignIn,
    /// VRChat is not running on this computer.
    NotRunning,
    /// VRChat has not said yet who plays (it is still loading).
    NotLoaded,
    /// VRChat plays with another account than the one signed in here.
    OtherAccount,
    /// A 3D picture is being taken.
    Capturing,
    /// VRChat says it is not public, or no longer there.
    NotPublic,
    /// VRChat did not switch to it.
    DidNotFollow,
    /// VRChat asks to slow down.
    RateLimited { seconds: u64 },
    /// Anything else, in its words.
    Failed(String),
}

pub const SIGN_IN: &str = mark("Sign in to VRChat in Orbiters - N4N0 to equip avatars: Settings, VRChat account.");

pub const GATED: &str = mark("VRChat sign-in isn't available for your Orbiters account right now, and equipping needs it.");

pub const NOT_RUNNING: &str = mark("Start VRChat first, then press Equip.");

pub const NOT_LOADED: &str = mark("VRChat hasn't said who's playing yet. Wait until you're in a world, then press Equip again.");

pub const OTHER_ACCOUNT: &str = mark("VRChat is playing with another account than the one signed in here. Sign in here with the account you play with.");

pub const CAPTURING: &str = mark("A 3D picture is being taken. Equip once it's done.");

pub const NOT_PUBLIC: &str = mark("VRChat says this avatar isn't public anymore, so it can't be worn. It's hidden from your searches now.");

pub const DID_NOT_FOLLOW: &str = mark("VRChat didn't switch to it. Try again, or pick it in VRChat's own menu.");

impl Why {
    pub fn says(&self) -> String {
        match self {
            Why::Gated => tr(GATED).into(),
            Why::SignIn => tr(SIGN_IN).into(),
            Why::NotRunning => tr(NOT_RUNNING).into(),
            Why::NotLoaded => tr(NOT_LOADED).into(),
            Why::OtherAccount => tr(OTHER_ACCOUNT).into(),
            Why::Capturing => tr(CAPTURING).into(),
            Why::NotPublic => tr(NOT_PUBLIC).into(),
            Why::DidNotFollow => tr(DID_NOT_FOLLOW).into(),
            Why::RateLimited { seconds } => orbiters_i18n::fill(tr(mark("VRChat asks to slow down. Try again in {seconds} s.")), &[("seconds", seconds)]),
            Why::Failed(why) => orbiters_i18n::fill(tr(mark("Couldn't equip it: {why}")), &[("why", why)]),
        }
    }

    /// Settings' VRChat account is where it is put right.
    pub fn signs_in(&self) -> bool {
        matches!(self, Why::SignIn | Why::OtherAccount)
    }
}
