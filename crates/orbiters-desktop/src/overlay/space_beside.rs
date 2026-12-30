//! Whose the trackers are while Space Calibrator, or a fork of it, runs (batch 1311).
//!
//! The owner: "make sure it doesn't screw up or override a manual calibration from space calibrator. A manual calibration from N4N0 can
//! override a manual calibration from space calibrator." So: calibrated by it, or not known whether it is, they are its own and nothing of
//! ours is on them; with nothing of its own for these devices, and nothing seen to be added to them, all is as if it were not there; and
//! what was calibrated here is worked out over what it adds, as that was when ours went on. Never over what it adds from moment to moment:
//! one that corrects all the time would be chased.
//!
//! It calibrates by what SteamVR shows, ours included. So a calibration it makes while ours is on is right only with ours left as it is:
//! what is held does not move, and what the two come to is what the person now has ([`Turn::Anew`]).

use super::space_profile::Theirs;
use orbiters_smooth::calibrate::Rigid;

/// It puts its own calibration on a moment after SteamVR starts: nothing seen to be added before this is no answer.
const APPLIES_WITHIN: f64 = 25.0;
/// Nothing added for so long, with nothing calibrated: there is nothing. And with a calibration that it does not use.
const NOTHING: f64 = 4.0;
const NOT_USED: f64 = 60.0;
/// It takes its own part off while it calibrates: what is held waits so long for the new one.
const CALIBRATES_WITHIN: f64 = 90.0;

/// What it adds, as last measured.
#[derive(Clone, Copy, Debug)]
pub struct Adds {
    pub is: Rigid,
    /// Since when it is that, and when it was last seen to be.
    pub since: f64,
    pub seen: f64,
}

/// What there is of ours.
#[derive(Clone, Copy, Debug, Default)]
pub struct Ours {
    /// Calibrated here, beside it, in this session.
    pub made: bool,
    /// Its calibration that ours was made over, by its mark: ours is the newer one.
    pub over: Option<u64>,
    /// Ours is on the trackers now.
    pub on: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Turn {
    /// The trackers are its own.
    Theirs,
    /// As if it were not there.
    Nobody,
    /// Ours is to go on, once it is known over what.
    Waits,
    /// Ours, worked out over this of theirs.
    Over(Rigid),
    /// It was calibrated anew with ours on: ours is from now on what the two come to, over this new one of theirs.
    Anew(Rigid),
}

#[derive(Default)]
pub struct Beside {
    since: Option<f64>,
    was: Option<Theirs>,
    /// Its calibration is another one, and what it adds now is not measured yet.
    changed: bool,
    base: Option<Rigid>,
    /// It adds nothing any more, since.
    off: Option<f64>,
    nobody: bool,
    /// Ours was on as it began to correct all the time, or could not be read any more: left where it is, for this session.
    stays: bool,
}

impl Beside {
    pub fn nobody(&self) -> bool {
        self.nobody
    }

    /// Ours is over theirs.
    pub fn ours(&self) -> bool {
        self.base.is_some()
    }

    /// What of theirs ours is worked out over.
    pub fn over(&self) -> Option<&Rigid> {
        self.base.as_ref()
    }

    /// Ours goes: the trackers are its own again.
    pub fn let_go(&mut self) {
        (self.base, self.off, self.stays, self.changed) = (None, None, false, false);
    }

    /// Whether its calibration is another one than a moment ago: what it adds is to be measured from the start.
    pub fn is_another(&mut self, theirs: Theirs) -> bool {
        let another = self.was.is_some_and(|was| was != theirs);
        self.was = Some(theirs);
        self.changed |= another;
        another
    }

    /// Whether what it adds is worth measuring: always while something of ours depends on it, else now and then.
    pub fn looks(&self, now: f64, theirs: Theirs, ours: Ours, adds: Option<Adds>) -> bool {
        let settled = self.nobody || adds.is_some_and(|a| a.is != Rigid::IDENTITY);
        match theirs {
            _ if ours.made || ours.on || self.changed => true,
            Theirs::Calibrated(mark) if ours.over == Some(mark) => true,
            Theirs::Nothing | Theirs::Calibrated(_) => !settled || now.rem_euclid(30.0) < 3.0,
            Theirs::Unknown | Theirs::Continuous => false,
        }
    }

    pub fn turn(&mut self, now: f64, theirs: Theirs, ours: Ours, adds: Option<Adds>) -> Turn {
        let since = *self.since.get_or_insert(now);
        if self.changed {
            if !ours.on {
                // Not made through ours: it is right by itself.
                self.let_go();
                self.nobody = false;
            } else if matches!(theirs, Theirs::Calibrated(mark) if ours.over == Some(mark)) {
                (self.changed, self.stays) = (false, false); // The same as before, after a moment it could not be read.
            } else if matches!(theirs, Theirs::Continuous | Theirs::Unknown) {
                (self.changed, self.stays, self.nobody) = (false, true, false);
            } else {
                let base = *self.base.get_or_insert(Rigid::IDENTITY);
                let Some(new) = adds else { return Turn::Over(base) };
                if new.is == Rigid::IDENTITY && theirs != Theirs::Nothing && new.seen - new.since < 10.0 {
                    return Turn::Over(base); // Written down, and not put on yet.
                }
                let none = new.is == Rigid::IDENTITY;
                (self.changed, self.off, self.base) = (false, None, Some(new.is));
                self.nobody = none && theirs == Theirs::Nothing;
                self.stays = !self.nobody && (none || theirs == Theirs::Nothing);
                return if self.nobody { Turn::Nobody } else if none { Turn::Over(new.is) } else { Turn::Anew(new.is) };
            }
        }
        if self.stays {
            return Turn::Over(*self.base.get_or_insert(Rigid::IDENTITY));
        }
        let nothing_for = adds.filter(|a| a.is == Rigid::IDENTITY).map_or(-1.0, |a| a.seen - a.since);
        if theirs == Theirs::Nothing && nothing_for >= NOTHING {
            (self.base, self.off) = (None, None);
            self.nobody = true;
            return Turn::Nobody;
        }
        let wanted = theirs != Theirs::Continuous && (ours.made || matches!(theirs, Theirs::Calibrated(mark) if ours.over == Some(mark)));
        if self.nobody {
            let begins = adds.is_some_and(|a| a.is != Rigid::IDENTITY);
            match theirs {
                Theirs::Nothing | Theirs::Calibrated(_) if !begins && !wanted => return Turn::Nobody,
                // Calibrated with ours on, and not written down.
                Theirs::Nothing if ours.on => {
                    (self.nobody, self.stays) = (false, true);
                    return Turn::Over(*self.base.get_or_insert(Rigid::IDENTITY));
                }
                _ => self.nobody = false,
            }
        }
        if !wanted {
            self.let_go();
            self.nobody = matches!(theirs, Theirs::Calibrated(_)) && nothing_for >= NOT_USED;
            return if self.nobody { Turn::Nobody } else { Turn::Theirs };
        }
        let Some(is) = adds.map(|a| a.is) else { return self.base.map_or(Turn::Waits, Turn::Over) };
        let none = is == Rigid::IDENTITY;
        match self.base {
            None if none && !ours.made && now - since < APPLIES_WITHIN => return Turn::Waits,
            None => self.base = Some(is),
            Some(base) if is == base => self.off = None,
            // Put on late.
            Some(Rigid::IDENTITY) => (self.base, self.off) = (Some(is), None),
            Some(_) if none => {
                if now - *self.off.get_or_insert(now) > CALIBRATES_WITHIN {
                    (self.base, self.off) = (Some(is), None);
                }
            }
            // Its calibration is the same and what it adds is not: it corrects by itself, over ours as that is.
            Some(_) => self.off = None,
        }
        self.base.map_or(Turn::Waits, Turn::Over)
    }
}
