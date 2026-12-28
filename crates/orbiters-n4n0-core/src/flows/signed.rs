//! Which flows need the VRChat account signed in to N4N0 (batch 1246, owner: "There shouldn't be any need to sign in VRChat to start using
//! some automations"). Decided a block at a time, by what doing it really takes: the friends list, the account's own profile and whatever
//! VRChat's website is asked need the account; the game's log, its OSC, this computer and what is on Orbiters or Discord do not. A flow needs
//! it when any of its blocks does.

use super::{Check, Flow, More, Start, Step, Takes, Who};
use crate::automations::Condition;

impl Who {
    /// Whether telling who it is takes the friends list; people it names, and anyone at all, are known by the game's log.
    fn needs_vrchat(&self) -> bool {
        matches!(self, Who::Anyone | Who::Favourites)
    }
}

impl Start {
    pub fn needs_vrchat(&self) -> bool {
        match self {
            Start::Friend { .. } | Start::InviteRequest { .. } | Start::Invited { .. } | Start::MyStatus { .. } => true,
            Start::Someone { who, .. } => who.needs_vrchat(),
            // (A friend is found by name in the friends list.)
            Start::Asked { takes, .. } => *takes == Some(Takes::Friend),
            Start::At { .. } | Start::Every { .. } | Start::World | Start::Into { .. } | Start::Press | Start::Parameter { .. } | Start::Midi { .. } | Start::Osc { .. } => false,
            Start::Frames(_) | Start::Ping(_) | Start::Freeze { .. } | Start::Silent { .. } | Start::Dropped | Start::Pose { .. } | Start::Said { .. } | Start::Later(_) => false,
        }
    }
}

impl Check {
    pub fn needs_vrchat(&self) -> bool {
        match self.bare() {
            Check::There(Condition::MyStatus { .. }) => true,
            Check::There(Condition::MoreThan { .. } | Condition::FewerThan { .. } | Condition::Present { .. } | Condition::Absent { .. }) => false,
            // What is asked of who started it is read from the friends list, that they are here too.
            Check::More(more) => more.of_them() || matches!(more, More::MyText { .. }),
            Check::Clock(_) | Check::Or { .. } | Check::Later(_) => false,
        }
    }
}

impl Step {
    /// Without what it holds: [`Flow::needs_vrchat`] looks at that.
    pub fn needs_vrchat(&self) -> bool {
        match self {
            Step::Status { .. } | Step::StatusAsked | Step::StatusText { .. } | Step::Bio { .. } | Step::Home { .. } => true,
            Step::Invite | Step::Bring { .. } | Step::AskInvite { .. } | Step::Answer { .. } => true,
            // Put on by VRChat's website.
            Step::Avatar { .. } => true,
            Step::Tell { .. } | Step::Sound { .. } | Step::SoundFile { .. } | Step::Music { .. } | Step::Wait { .. } | Step::Until { .. } | Step::Loop { .. } | Step::If { .. } | Step::Stop | Step::Group { .. } | Step::Switch { .. } => false,
            // Said to the game on this computer.
            Step::State { .. } | Step::Picture | Step::Parameter { .. } | Step::Osc { .. } | Step::Close => false,
            // Another account's, or a channel's address.
            Step::Event { .. } | Step::Idea { .. } | Step::Update { .. } | Step::Discord { .. } | Step::Later(_) => false,
        }
    }
}

impl Flow {
    /// Whether anything of it takes the VRChat account it belongs to.
    pub fn needs_vrchat(&self) -> bool {
        self.start.needs_vrchat() || self.all_steps().any(Step::needs_vrchat) || self.checks().any(Check::needs_vrchat)
    }

    /// Whether it may run with the account `signed` signed in on this computer (empty: none).
    pub fn runs_for(&self, signed: &str) -> bool {
        (!signed.is_empty() && self.account == signed) || !self.needs_vrchat()
    }
}

#[cfg(test)]
#[path = "signed_tests.rs"]
mod tests;
