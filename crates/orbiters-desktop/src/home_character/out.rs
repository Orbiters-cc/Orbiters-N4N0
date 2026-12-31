//! The avatar out on the desktop (batch 1284), as Home sees it: it shows at once that it may go, crouches, and its own window
//! (`crate::buddy`) has it from there: both draw the same for a moment, and then its place on Home is empty. Called home it leaps back
//! into its place, stands there, and Home draws it again before that window goes. That one learns here where its place is.

use super::view::Lane;
use super::Host;
use crate::backend::Ctl;
use crate::state::{BuddyDoor, BuddyStage, BuddyWord, Snapshot};
use egui::pos2;
use std::time::{Duration, Instant};

/// Home's place is told again when it moved, this often at most.
const TOLD_EVERY: Duration = Duration::from_millis(300);

/// How long its place is kept for it once it is home.
const KEPT_FOR: Duration = Duration::from_secs(8);

/// Down in its crouch, so long it waits there at most: its own window is late.
const WAITS_FOR: Duration = Duration::from_millis(2500);

/// The mouse stays by what sends it out for so long: its process is told, so that a press finds everything ready. And again while it
/// stays there, this often.
const LINGERS: Duration = Duration::from_millis(70);
const STILL_THERE: Duration = Duration::from_secs(4);

/// Between Home and the one out on the desktop.
#[derive(Default)]
pub struct Out {
    told: Option<(Option<BuddyDoor>, Instant)>,
    /// Since when it is let go, and this was said.
    left: Option<Instant>,
    /// Nothing of it is on Home.
    away: bool,
    /// Called home: it is read and made again meanwhile, so that it stands there as it arrives.
    comes: bool,
    /// Since when it is home; its place is kept until it stands there.
    back: Option<Instant>,
    /// Home shows it again, and this was said.
    taken: bool,
    /// There was something of it to choose from as it went.
    chosen: Option<bool>,
    /// Since when the mouse is by what sends it out, and when that was said.
    near: Option<(Instant, Option<Instant>)>,
}

/// What Home does about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Does {
    /// It stands there as ever.
    Stands,
    /// It hears that it may go.
    Waits,
    /// It crouches, and stays down until it is to be seen out there.
    Leaves,
    /// It is back, and stands there as it does out there.
    Arrives,
    /// Its place is empty; whether it is to be said that it left.
    Empty(bool),
}

/// `left`: it is let go; `late`, and its own window does not come.
fn does(on: bool, stage: BuddyStage, left: bool, late: bool, drawn: bool) -> Does {
    match (stage, on) {
        (BuddyStage::Landed, false) => Does::Arrives,
        (BuddyStage::Landed, true) => Does::Empty(false),
        (BuddyStage::Out, _) => Does::Empty(false),
        (_, false) => Does::Stands,
        // (Never an empty place before it is seen out there: late, it gets up again and stands here until then.)
        (BuddyStage::Ready, true) if drawn && late => Does::Stands,
        (BuddyStage::Ready, true) if drawn => Does::Leaves,
        (BuddyStage::Ready, true) if left => Does::Empty(false),
        (BuddyStage::Ready, true) => Does::Empty(true),
        // (Its process still reads it: it stands there until then, but none is made for so short a while.)
        (BuddyStage::In, true) if drawn => Does::Waits,
        (BuddyStage::In, true) => Does::Empty(false),
    }
}

impl Host {
    /// Its place on Home is empty: it is out on the desktop, or on its way.
    pub fn is_out(&self) -> bool {
        self.out.away
    }

    /// It is out, or would be, but that the computer has enough to do without it: Home says so, with the switch to see it all the same.
    pub fn may_be_forced(&self, snap: &Snapshot) -> bool {
        snap.settings.home.on_desktop && snap.buddy.heavy && !snap.steamvr.running
    }

    /// It is on its way home.
    pub fn comes_home(&self) -> bool {
        self.out.comes
    }

    /// It is home, and is to stand there in a moment.
    pub fn is_back(&self) -> bool {
        self.out.back.is_some_and(|b| b.elapsed() < KEPT_FOR) && !self.ready() && !matches!(self.said(), super::Said::Nowhere | super::Said::Unreadable)
    }

    /// Whether what it wears could be chosen as it went out; as if, where nobody knows.
    pub fn could_be_dressed(&self) -> bool {
        self.out.chosen.unwrap_or(true)
    }

    /// Home is in front, once a frame, `lane` its place there. Whether it is out.
    pub fn goes_out(&mut self, ctx: &egui::Context, snap: &Snapshot, ctl: &Ctl, lane: Option<Lane>) -> bool {
        // (A page looked at without a process of its own never has one out.)
        let on = snap.settings.home.on_desktop && super::wanted(snap).is_some() && self.stand_in.is_none() && !self.is_blank() && (self.given.is_none() || self.by_file);
        let stage = snap.buddy.stage;
        if !on && stage == BuddyStage::In {
            self.door(ctl, lane.filter(|_| snap.buddy.ahead).and_then(|l| place(ctx, l)));
            self.view.stays();
            let back = if self.out.away { Some(Instant::now()) } else { self.out.back.filter(|_| !self.view.is_drawn()) };
            self.out = Out { told: self.out.told, back, near: self.out.near, ..Out::default() };
            return false;
        }
        self.door(ctl, lane.and_then(|l| place(ctx, l)));
        if stage == BuddyStage::In {
            self.out.left = None;
        }
        let late = self.out.left.is_some_and(|l| l.elapsed() > WAITS_FOR);
        self.out.taken &= stage == BuddyStage::Landed;
        match does(on, stage, self.out.left.is_some(), late, self.view.is_drawn()) {
            Does::Stands => {
                self.view.stays();
                self.out.away = false;
            }
            Does::Waits => {
                self.view.gets_ready();
                self.out.away = false;
            }
            Does::Leaves => {
                self.view.leaves();
                ctx.request_repaint();
                if self.view.is_down() && self.out.left.is_none() {
                    self.out.left = Some(Instant::now());
                    ctl.buddy(BuddyWord::Leaves { waited: Some(self.view.waited()) });
                }
            }
            Does::Arrives => {
                // (Drawn in the last frame: its own window may go.)
                if !self.out.away && self.view.is_drawn() && !std::mem::replace(&mut self.out.taken, true) {
                    ctl.buddy(BuddyWord::Taken);
                }
                if self.out.away {
                    self.out.back = Some(Instant::now());
                }
                (self.out.away, self.out.comes) = (false, false);
                self.view.arrives();
                ctx.request_repaint();
            }
            Does::Empty(says) => {
                // (Sent out again on its way home: what was made of it here goes.)
                if self.out.comes && on {
                    self.out.away = false;
                }
                self.out.comes = !on;
                if says {
                    self.out.left = Some(Instant::now());
                    ctl.buddy(BuddyWord::Leaves { waited: None });
                }
                self.empty();
            }
        }
        self.out.away
    }

    /// What sends it out is on the page, and `near` says whether the mouse is by it.
    pub fn may_go(&mut self, ctx: &egui::Context, ctl: &Ctl, near: bool) {
        if !near {
            self.out.near = None;
            return;
        }
        let (since, said) = self.out.near.get_or_insert((Instant::now(), None));
        let left = LINGERS.saturating_sub(since.elapsed());
        if !left.is_zero() {
            return ctx.request_repaint_after(left);
        }
        if said.is_none_or(|s| s.elapsed() > STILL_THERE) {
            *said = Some(Instant::now());
            ctl.buddy(BuddyWord::Near);
        }
    }

    /// Nothing of it stays here, nor on the graphics card.
    fn empty(&mut self) {
        if std::mem::replace(&mut self.out.away, true) {
            return;
        }
        if self.has.is_some() || self.given.is_some() {
            self.out.chosen = Some(self.parts.len() > 1 || self.parts.iter().any(|p| !p.worn));
        }
        self.let_go();
        self.at_hand.clear();
        (self.given, self.looked_for_file) = (None, self.looked_for_file && !self.by_file);
        self.view.went();
        (self.avatar, self.from, self.working, self.standing, self.since, self.stills) = (None, None, None, None, None, None);
        self.early.stop();
        self.asks.none();
    }

    /// Home is left, or not to be seen: there is no way home through it.
    pub fn no_door(&mut self, ctl: &Ctl) {
        self.door(ctl, None);
    }

    fn door(&mut self, ctl: &Ctl, at: Option<BuddyDoor>) {
        let news = match self.out.told {
            None => at.is_some(),
            Some((was, when)) => was != at && (at.is_none() || was.is_none() || when.elapsed() > TOLD_EVERY),
        };
        if news {
            self.out.told = Some((at, Instant::now()));
            ctl.buddy(BuddyWord::Door { at });
        }
    }
}

/// `lane` on the desktop.
fn place(ctx: &egui::Context, lane: Lane) -> Option<BuddyDoor> {
    let ppp = ctx.pixels_per_point();
    ctx.input(|i| {
        let v = i.viewport();
        let at = v.inner_rect.filter(|_| v.minimized != Some(true))?.min + pos2((lane.left + lane.right) * 0.5, lane.floor).to_vec2();
        Some(BuddyDoor { at: [at.x * ppp, at.y * ppp], tall: lane.height * ppp, process: std::process::id() })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// It stands on Home until its process has it, jumps once, and nothing of it is made there while it is away.
    #[test]
    fn it_leaves_once_and_its_place_stays_empty() {
        use BuddyStage::*;
        assert_eq!(does(true, In, false, false, true), Does::Waits);
        assert_eq!(does(true, Ready, false, false, true), Does::Leaves);
        // Shown there until it is to be seen outside; not down in its crouch for ever.
        assert_eq!(does(true, Ready, true, false, true), Does::Leaves);
        assert_eq!(does(true, Ready, true, true, true), Does::Stands);
        // Made ready ahead: it stands there as ever.
        assert_eq!(does(false, Ready, false, false, true), Does::Stands);
        assert_eq!(does(true, Out, true, false, true), Does::Empty(false));
        // N4N0 opened with it out: none is made on Home first, and it comes out of its place there all the same.
        assert_eq!(does(true, In, false, false, false), Does::Empty(false));
        assert_eq!(does(true, Ready, false, false, false), Does::Empty(true));
        assert_eq!(does(true, Ready, true, false, false), Does::Empty(false));
        // On its way home, there while its own window shows it, and there; called back before it was out.
        assert_eq!(does(false, Out, true, false, false), Does::Empty(false));
        assert_eq!(does(false, Landed, false, false, false), Does::Arrives);
        assert_eq!(does(true, Landed, false, false, true), Does::Empty(false));
        assert_eq!(does(false, In, false, false, true), Does::Stands);
        assert_eq!(does(false, Ready, false, false, true), Does::Stands);
    }
}
