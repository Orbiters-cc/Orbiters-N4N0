//! Who may have New Year's Day before its date (`orbiters_core::new_year`): Orbiters' owners. Asked of Orbiters for the member signed in,
//! once for each sign-in and rarely after that, and never once the day is over; anything but a yes for this member is a no.

use super::Controller;
use orbiters_core::features::NEW_YEAR_TRIAL;
use orbiters_core::locks::*;
use orbiters_core::new_year;
use std::time::{Duration, Instant};

const ASK_AGAIN: Duration = Duration::from_secs(6 * 3600);
/// Orbiters did not answer.
const RETRY: Duration = Duration::from_secs(10 * 60);

#[derive(Default)]
pub(super) struct NewYearAccess {
    /// Whose answer it is.
    epoch: Option<u64>,
    asking: bool,
    /// When it was asked last, and whether Orbiters answered.
    asked: Option<(Instant, bool)>,
    allowed: bool,
}

impl NewYearAccess {
    /// Another member, or nobody: what was said of the one before counts no more.
    fn follow(&mut self, epoch: u64) {
        if self.epoch != Some(epoch) {
            *self = Self { epoch: Some(epoch), ..Self::default() };
        }
    }

    fn wait(&self, now: Instant) -> Duration {
        self.asked.map_or(Duration::ZERO, |(at, answered)| (if answered { ASK_AGAIN } else { RETRY }).saturating_sub(now.saturating_duration_since(at)))
    }

    fn answered(&mut self, epoch: u64, answer: &anyhow::Result<bool>, now: Instant) {
        if self.epoch != Some(epoch) {
            return;
        }
        self.asking = false;
        self.asked = Some((now, answer.is_ok()));
        // (A server out of reach takes nothing back: this lets nothing be done, only seen.)
        if let Ok(allowed) = answer {
            self.allowed = *allowed;
        }
    }
}

/// Something is left to wait for.
fn to_come() -> bool {
    new_year::next_change().is_some()
}

impl Controller {
    /// Asks Orbiters when it is time to, on a thread, with the credential of the member of the epoch the answer is kept for.
    pub(super) fn new_year_refresh(self: &super::Shared) {
        let epoch = self.identity_epoch();
        let member = self.account_api_of(epoch).filter(|_| to_come());
        let due = {
            let mut access = self.new_year_access.locked();
            access.follow(epoch);
            let due = member.is_some() && !access.asking && access.wait(Instant::now()).is_zero();
            access.asking |= due;
            due
        };
        self.new_year_told();
        let Some((api, token)) = member.filter(|_| due) else { return };
        let ctl = self.clone();
        let started = std::thread::Builder::new().name("new-year".into()).spawn(move || {
            let answer = api.member_feature(&token, NEW_YEAR_TRIAL);
            ctl.new_year_access.locked().answered(epoch, &answer, Instant::now());
            ctl.new_year_told();
        });
        if started.is_err() {
            self.new_year_access.locked().asking = false;
        }
    }

    fn new_year_told(&self) {
        let allowed = self.new_year_access.locked().allowed;
        self.update_if(|s| std::mem::replace(&mut s.new_year_trial, allowed) != allowed);
    }

    /// How long until it is asked again: never, with no member it could be asked for, or once the day is over.
    pub(super) fn new_year_wait(&self) -> Option<Duration> {
        self.account_api_of(self.identity_epoch()).filter(|_| to_come())?;
        let access = self.new_year_access.locked();
        Some(if access.asking { Duration::from_secs(5) } else { access.wait(Instant::now()) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_yes_is_this_members_alone() {
        let now = Instant::now();
        let mut a = NewYearAccess::default();
        a.follow(3);
        assert!(!a.allowed && a.wait(now).is_zero(), "asked at once, and a no until then");
        a.answered(3, &Err(anyhow::anyhow!("offline")), now);
        assert!(!a.allowed && a.wait(now) == RETRY);
        a.answered(3, &Ok(true), now);
        assert!(a.allowed && a.wait(now) == ASK_AGAIN && a.wait(now + ASK_AGAIN).is_zero());
        a.answered(3, &Err(anyhow::anyhow!("offline")), now + ASK_AGAIN);
        assert!(a.allowed, "out of reach takes nothing back");
        a.follow(3);
        assert!(a.allowed);
        a.follow(4);
        assert!(!a.allowed && a.wait(now).is_zero(), "another member");
        a.answered(3, &Ok(true), now);
        assert!(!a.allowed, "the last member's answer, late");
        a.answered(4, &Ok(false), now);
        assert!(!a.allowed);
    }
}
