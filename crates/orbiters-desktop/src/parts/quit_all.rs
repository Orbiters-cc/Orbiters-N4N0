//! `controller::quit_all`'s part of the state (moved here unchanged: the state is below the service, `layers`).

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    #[default]
    Idle,
    /// Confirmed, and nothing asked yet: a moment in which a press cancels it whole.
    Starting,
    ClosingVrchat,
    ClosingSteamVr,
    ClosingVirtualDesktop,
    /// Over: what it came to is in [`Status::said`] and [`Status::ended`].
    Over,
}

impl State {
    /// Under way: from the confirmation until it is over.
    pub fn under_way(self) -> bool {
        matches!(self, State::Starting | State::ClosingVrchat | State::ClosingSteamVr | State::ClosingVirtualDesktop)
    }

    /// Whether a press may still cancel it: before anything was asked (nothing closes), and while VRChat closes (SteamVR then stays).
    /// Once SteamVR is asked, it goes.
    pub fn can_cancel(self) -> bool {
        matches!(self, State::Starting | State::ClosingVrchat)
    }

    /// On a Mac the game is the only program. Once asked, no second step remains to cancel.
    pub fn can_cancel_on_desktop(self) -> bool {
        #[cfg(target_os = "macos")]
        { self == State::Starting }
        #[cfg(not(target_os = "macos"))]
        { self.can_cancel() }
    }
}

/// What it came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ended {
    Done,
    Nothing,
    VrchatStayed,
    VrchatOnlyStayed,
    SteamVrStayed,
    VirtualDesktopStayed,
    /// Its thread could not start.
    NotStarted,
    /// Cancelled before anything was asked: nothing closed.
    Cancelled,
    /// Cancelled while VRChat closed: VRChat had been asked already; SteamVR was not.
    CancelledSteamVrStays,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub state: State,
    pub said: Option<String>,
    /// What it came to, once [`State::Over`].
    #[serde(default)]
    pub ended: Option<Ended>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Selection {
    pub vrchat: bool,
    pub steamvr: bool,
    pub virtual_desktop: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage { Vrchat, SteamVr, VirtualDesktop }

impl Selection {
    pub fn all(active: bool) -> Self {
        Self { vrchat: true, steamvr: true, virtual_desktop: active }
    }
    /// Of these, what is in `running` too: nothing that does not run is asked about or named.
    pub fn within(self, running: Self) -> Self {
        Self { vrchat: self.vrchat && running.vrchat, steamvr: self.steamvr && running.steamvr, virtual_desktop: self.virtual_desktop && running.virtual_desktop }
    }
    pub fn has(self, stage: Stage) -> bool {
        match stage {
            Stage::Vrchat => self.vrchat,
            Stage::SteamVr => self.steamvr,
            Stage::VirtualDesktop => self.virtual_desktop,
        }
    }
    pub fn any(self) -> bool {
        self.vrchat || self.steamvr || self.virtual_desktop
    }
    pub fn toggle(&mut self, stage: Stage) {
        let value = match stage {
            Stage::Vrchat => &mut self.vrchat,
            Stage::SteamVr => &mut self.steamvr,
            Stage::VirtualDesktop => &mut self.virtual_desktop,
        };
        *value = !*value;
    }
}
