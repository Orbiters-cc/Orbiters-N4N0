//! The headset's own space jumped (recentred, another floor or boundary, batch 1235): the play space is moved along with it, so that
//! the world stays where it was around the person. The trackers' side of it is `orbiters_smooth::lineup`'s.
//!
//! As the drag does it ([`super::space_drag`]): a preview of SteamVR's setup, never saved. Where SteamVR gave the room another place
//! itself (it moved it along, or the person asked for a recentre) that is the one to have, and nothing is done. Undo puts back what
//! everyone saw just before the correction.

use super::floating::space::{compose, inverse};
use super::walk::{same_place, PlaySpace, Setup};
use orbiters_openvr::Matrix34;
use orbiters_smooth::calibrate::{rotate, Rigid};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// A jump is told this long after it at most: the room is remembered from before that.
const TOLD_WITHIN: Duration = Duration::from_millis(600);
const KEPT: Duration = Duration::from_secs(3);
const EVERY: Duration = Duration::from_millis(100);

#[derive(Default)]
pub struct SpaceMend {
    lately: VecDeque<(Instant, Matrix34)>,
    /// What everyone saw before the correction, what it made of it, and the move between.
    done: Option<[Matrix34; 3]>,
    /// The last undo left an earlier correction shown.
    under: bool,
}

pub fn matrix(r: &Rigid) -> Matrix34 {
    let axes = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].map(|axis| rotate(r.q, axis));
    Matrix34 { m: std::array::from_fn(|row| [axes[0][row] as f32, axes[1][row] as f32, axes[2][row] as f32, r.t[row] as f32]) }
}

/// The other way; none where SteamVR's matrix turns nothing.
pub fn rigid(m: &Matrix34) -> Option<Rigid> {
    let r = |i: usize, k: usize| f64::from(m.m[i][k]);
    // The largest of the four parts first: the others are divided by it.
    let w = 1.0 + r(0, 0) + r(1, 1) + r(2, 2);
    let x = 1.0 + r(0, 0) - r(1, 1) - r(2, 2);
    let y = 1.0 - r(0, 0) + r(1, 1) - r(2, 2);
    let z = 1.0 - r(0, 0) - r(1, 1) + r(2, 2);
    let (a, b, c) = (r(2, 1) - r(1, 2), r(0, 2) - r(2, 0), r(1, 0) - r(0, 1));
    let (d, e, f) = (r(0, 1) + r(1, 0), r(0, 2) + r(2, 0), r(1, 2) + r(2, 1));
    let q = [[w, a, b, c], [a, x, d, e], [b, d, y, f], [c, e, f, z]].into_iter().enumerate().max_by(|p, q| p.1[p.0].total_cmp(&q.1[q.0]))?.1;
    let long = q.iter().map(|v| v * v).sum::<f64>().sqrt();
    let is = Rigid { q: q.map(|v| v / long), t: std::array::from_fn(|k| r(k, 3)) };
    is.finite().then_some(is)
}

impl SpaceMend {
    /// A correction is up.
    pub fn active(&self) -> bool {
        self.done.is_some()
    }

    /// Something of it is shown: a correction, or an earlier one that undoing the last brought back.
    pub fn shows(&self) -> bool {
        self.done.is_some() || self.under
    }

    /// Time for another [`SpaceMend::look`].
    pub fn due(&self, now: Instant) -> bool {
        self.lately.back().is_none_or(|(t, _)| now.saturating_duration_since(*t) >= EVERY)
    }

    /// Remembers where the room was. One reading of SteamVR's at most every tenth of a second.
    pub fn look(&mut self, play: &mut dyn PlaySpace, now: Instant) {
        if !self.due(now) {
            return;
        }
        if let Some(live) = play.live_standing() {
            self.lately.push_back((now, live));
        }
        while self.lately.front().is_some_and(|(t, _)| now.saturating_duration_since(*t) > KEPT) {
            self.lately.pop_front();
        }
    }

    /// The headset's space went by `by`: the room goes along. Whether it had to.
    pub fn jumped(&mut self, play: &mut dyn PlaySpace, by: &Rigid, now: Instant) -> bool {
        let before = self.lately.iter().rev().find(|(t, _)| now.saturating_duration_since(*t) >= TOLD_WITHIN).or(self.lately.front()).map(|(_, m)| *m);
        let (Some(before), Some(live)) = (before, play.live_standing()) else { return false };
        let target = compose(&matrix(by), &before);
        self.lately.clear();
        if !same_place(&live, &before) || same_place(&live, &target) {
            return false;
        }
        play.revert();
        // The walls are as wrong as the room: they go along.
        let from = setup(play, &live).at_live(&live);
        let next = Setup { standing: target, seated: from.seated.map(|seated| compose(&matrix(by), &seated)), ..from };
        if !next.valid() {
            return false;
        }
        play.write(&next);
        play.show();
        self.done = Some([live, target, matrix(by)]);
        true
    }

    /// As everyone saw it before the last correction; not where someone has moved the room since.
    /// The move that was taken back, if it was.
    /// `dragged`: where the space drag has the room since, if it has. `own`: where it was before anything of ours, if that is known.
    pub fn undo(&mut self, play: &mut dyn PlaySpace, dragged: Option<Matrix34>, own: Option<Matrix34>) -> Option<Matrix34> {
        let live = play.live_standing()?;
        let [was, ours, by] = self.done.take()?;
        self.lately.clear();
        self.under = own.is_some_and(|own| !same_place(&own, &was));
        if !same_place(&live, &ours) {
            dragged.filter(|at| same_place(at, &live))?;
            play.revert();
            let from = setup(play, &live).at_live(&live);
            let back = inverse(&by);
            play.write(&Setup { standing: compose(&back, &live), seated: from.seated.map(|seated| compose(&back, &seated)), ..from });
            play.show();
            return Some(by);
        }
        // From one preview to the other: hidden in between, SteamVR would show neither.
        if self.under {
            play.revert();
            let from = setup(play, &live).at_live(&live);
            let back = inverse(&by);
            play.write(&Setup { standing: was, seated: from.seated.map(|seated| compose(&back, &seated)), ..from });
            play.show();
            return Some(by);
        }
        play.hide();
        play.revert();
        if play.read().is_some_and(|saved| !same_place(&saved.standing, &was)) {
            let next = setup(play, &was).at_live(&was);
            play.write(&next);
            play.show();
        }
        Some(by)
    }

    /// A drag put the room back to `home`, which has the correction in it: from here undoing it is that alone.
    pub fn put_back(&mut self, home: &Matrix34) {
        if let Some([was, ours, by]) = &mut self.done {
            (*was, *ours) = (compose(&inverse(by), home), *home);
        }
    }

    /// The room is someone else's again (a room setup, another room, a drag put back).
    pub fn forget(&mut self) {
        self.done = None;
        self.under = false;
        self.lately.clear();
    }
}

/// The working copy, or, for a headset without a room, one of only where it is.
fn setup(play: &mut dyn PlaySpace, live: &Matrix34) -> Setup {
    play.read().filter(Setup::valid).unwrap_or_else(|| Setup { standing: *live, seated: None, bounds: Vec::new() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_smooth::calibrate::exp;

    struct Room {
        saved: Setup,
        preview: Option<Setup>,
        working: Setup,
    }
    impl Room {
        fn live(&self) -> &Setup {
            self.preview.as_ref().unwrap_or(&self.saved)
        }
    }
    impl PlaySpace for Room {
        fn revert(&mut self) {
            self.working = self.live().clone();
        }
        fn read(&mut self) -> Option<Setup> {
            Some(self.working.clone())
        }
        fn write(&mut self, setup: &Setup) {
            self.working = setup.clone();
        }
        fn show(&mut self) {
            self.preview = Some(self.working.clone());
        }
        fn hide(&mut self) {
            self.preview = None;
        }
        fn live_standing(&mut self) -> Option<Matrix34> {
            Some(self.live().standing)
        }
    }

    fn place(turn: f64, t: [f64; 3]) -> Rigid {
        Rigid { q: exp([0.0, turn, 0.0]), t }
    }

    fn room() -> (Room, SpaceMend, Instant) {
        let saved = Setup { standing: matrix(&place(0.7, [0.4, 0.0, -1.1])), seated: None, bounds: vec![orbiters_openvr::chaperone::Quad { corners: [[1.0, 0.0, 2.0]; 4] }] };
        let mut room = Room { saved: saved.clone(), preview: None, working: saved };
        let (mut mend, start) = (SpaceMend::default(), Instant::now());
        for i in 0..20 {
            mend.look(&mut room, start + Duration::from_millis(i * 100));
        }
        (room, mend, start + Duration::from_millis(2000))
    }

    /// A headset held still while its space jumps: where it is in the world everyone sees, before and after.
    #[test]
    fn a_matrix_and_back() {
        for v in [[0.0, 0.0, 0.0], [0.3, -1.2, 0.4], [3.1, 0.1, 0.0], [0.0, 3.1, 0.2], [0.1, 0.0, -3.1], [0.0, 1.6, 0.0]] {
            let is = Rigid { q: orbiters_smooth::calibrate::exp(v), t: [1.0, -2.0, 0.5] };
            let back = rigid(&matrix(&is)).unwrap();
            assert!(orbiters_smooth::calibrate::angle(is.q, back.q) < 1e-3 && orbiters_smooth::calibrate::length(std::array::from_fn(|k| is.t[k] - back.t[k])) < 1e-6, "{v:?} {back:?}");
        }
        assert!(rigid(&Matrix34 { m: [[f32::NAN; 4]; 3] }).is_none());
    }

    #[test]
    fn the_world_stays_around_the_person_and_undo_gives_the_recentre_back() {
        let (mut room, mut mend, now) = room();
        let head = matrix(&place(0.2, [0.3, 1.7, 0.2]));
        let by = place(1.2, [1.5, 0.05, -0.8]);
        let seen = |room: &Room, head: &Matrix34| compose(&inverse(&room.live().standing), head);
        let before = seen(&room, &head);
        let walls = room.live().bounds.clone();
        let after_jump = compose(&matrix(&by), &head);
        assert!(!same_place(&before, &seen(&room, &after_jump)));
        assert!(mend.jumped(&mut room, &by, now) && mend.active());
        assert!(same_place(&before, &seen(&room, &after_jump)));
        assert_eq!(room.live().bounds, walls, "the walls around the person too");
        let saved = room.saved.standing;
        mend.undo(&mut room, None, None);
        assert!(same_place(&room.live().standing, &saved) && room.preview.is_none(), "nothing of it stays");
    }

    #[test]
    fn a_room_steamvr_moved_along_itself_is_left_alone() {
        let (mut room, mut mend, now) = room();
        let by = place(-0.6, [0.5, 0.0, 0.9]);
        room.saved.standing = compose(&matrix(&by), &room.saved.standing);
        assert!(!mend.jumped(&mut room, &by, now) && !mend.active() && room.preview.is_none());
        // Recentred by the person: where they are is the middle now.
        room.saved.standing = matrix(&place(0.0, [0.2, 0.0, 0.1]));
        for i in 0..5 {
            mend.look(&mut room, now + Duration::from_millis(i * 100));
        }
        room.saved.standing = matrix(&place(2.0, [1.2, 0.0, 0.4]));
        assert!(!mend.jumped(&mut room, &by, now + Duration::from_millis(500)));
    }

    #[test]
    fn what_someone_moved_since_is_theirs() {
        let (mut room, mut mend, now) = room();
        assert!(mend.jumped(&mut room, &place(0.5, [1.0, 0.0, 0.0]), now));
        let theirs = Setup { standing: matrix(&place(0.0, [3.0, 0.0, 0.0])), ..room.saved.clone() };
        room.preview = Some(theirs.clone());
        assert!(mend.undo(&mut room, None, None).is_none());
        assert!(same_place(&room.live().standing, &theirs.standing));
    }
}
