//! Where the pictures of the avatar worn belong: how much of what an eye sees each one takes, where the sheets they stand on are, and how
//! fine they may be. No graphics card, no SteamVR.
use orbiters_character::glam::{Quat, Vec3};
use orbiters_character::stage::worn::sized;
use orbiters_character::wear::Pose;
use std::time::{Duration, Instant};

/// An eye of the headset: where it is in the head, as SteamVR has it, and how far it sees to the left, right, down and up (tangents).
#[derive(Clone, Copy, Debug)]
pub struct Eye {
    pub at: Pose,
    pub sides: [f32; 4],
}

/// How far a picture of this size reaches that begins there.
pub fn reaching(left: f32, down: f32, size: [u32; 2], fine: f32) -> [f32; 4] {
    [left, left + size[0] as f32 / fine, down, down + size[1] as f32 / fine]
}

/// A flat sheet in the room that both eyes look through: +Z away from them (Unity's space).
#[derive(Clone, Copy, Debug)]
pub struct Pane {
    pub at: Pose,
}

impl Pane {
    /// An eye as the sheet has it: beside its middle, above it, and before it.
    fn eye(&self, e: Vec3) -> Vec3 {
        let e = self.at.inverse().turn * (e - self.at.at);
        Vec3::new(e.x, e.y, (-e.z).max(0.01))
    }

    pub fn far(&self, eyes: [Vec3; 2]) -> f32 {
        eyes.iter().map(|e| self.eye(*e).z).sum::<f32>() * 0.5
    }

    /// What of the sheet `parts` (tangents from each eye, its turn the sheet's) take together: its left and lower edge from the middle in
    /// metres, and its size in pixels.
    pub fn takes(&self, eyes: [Vec3; 2], parts: [Option<[f32; 4]>; 2], per_metre: f32, step: u32) -> Option<([f32; 2], [u32; 2])> {
        let all = [0, 1]
            .into_iter()
            .filter_map(|k| {
                let (e, p) = (self.eye(eyes[k]), parts[k]?);
                Some([p[0] * e.z + e.x, p[1] * e.z + e.x, p[2] * e.z + e.y, p[3] * e.z + e.y])
            })
            .reduce(|a, b| [a[0].min(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].max(b[3])])?;
        let (s, size) = sized(all, [-6.0, 6.0, -6.0, 6.0], per_metre, step);
        Some(([s[0], s[2]], size))
    }

    /// The part of the sheet that begins there and is this large: what each eye sees through it, where its middle is, and how wide it is.
    pub fn sides(&self, eyes: [Vec3; 2], start: [f32; 2], size: [u32; 2], per_metre: f32) -> ([[f32; 4]; 2], Pose, f32) {
        let [l, r, d, u] = reaching(start[0], start[1], size, per_metre);
        let sides = eyes.map(|e| {
            let e = self.eye(e);
            [(l - e.x) / e.z, (r - e.x) / e.z, (d - e.y) / e.z, (u - e.y) / e.z]
        });
        (sides, self.at.of(Pose { at: Vec3::new((l + r) * 0.5, (d + u) * 0.5, 0.0), ..Pose::HERE }), r - l)
    }
}

/// Where a mirror this tall stands: straight before the person, upright, from near the floor or as high as they need it.
pub fn before(head: Pose, tall: f32, ahead: f32) -> Pose {
    // (Someone who looks at their feet looks where the top of their head points.)
    let (to, up) = (head.turn * Vec3::Z, head.turn * Vec3::Y);
    let way = if to.y.abs() < 0.9 { to } else { up * -to.y.signum() };
    let yaw = way.x.atan2(way.z);
    let turn = Quat::from_rotation_y(yaw);
    let middle = (head.at.y + 0.25 - tall * 0.5).max(tall * 0.5 + 0.05);
    Pose::new((head.at + turn * Vec3::Z * ahead).with_y(middle), turn)
}

/// Whether what was drawn for SteamVR's frame `last` is drawn again for this one: `every` so many of them.
pub fn due(last: Option<u32>, this: u32, every: u32) -> bool {
    last.is_none_or(|l| this.wrapping_sub(l) >= every)
}

pub fn eased(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

/// How fine the pictures are: less while they take the headset's time, as they were once they do not.
#[derive(Debug, Default)]
pub struct Thrift {
    level: usize,
    /// The part of a frame a picture takes, lately.
    load: f64,
    /// Frames SteamVR dropped, lately.
    drops: f64,
    changed: Option<Instant>,
    calm: Option<Instant>,
    /// How much longer than usual it stays calm before it goes up again: a step up that did not hold.
    patience: u32,
    rose: bool,
}

/// The first step takes off every second picture of the mirror, the others are coarser.
const FINE: [f32; 5] = [1.0, 1.0, 0.85, 0.7, 0.55];
const SETTLES: Duration = Duration::from_millis(500);
const CALM: Duration = Duration::from_secs(5);
/// The part of a frame its pictures take from which it may be why SteamVR drops some.
const MINE: f64 = 0.2;

impl Thrift {
    pub fn fine(&self) -> f32 {
        FINE[self.level]
    }

    /// The mirror is drawn again after this many of the headset's frames.
    pub fn mirror_every(&self) -> u32 {
        if self.level == 0 { 1 } else { 2 }
    }

    /// Nothing holds the card up.
    pub fn easy(&self) -> bool {
        self.load < 0.4
    }

    /// Nothing is left to take off: every second picture only.
    pub fn halves(&self) -> bool {
        self.level == FINE.len() - 1 && self.load > 0.7
    }

    /// A picture took `seconds` of a frame that has `frame`.
    pub fn took(&mut self, seconds: f64, frame: f64, dropped: bool, now: Instant) {
        self.load += ((seconds / frame).min(3.0) - self.load) * 0.08;
        self.drops += (f64::from(u8::from(dropped)) - self.drops) * 0.03;
        // (Frames dropped while its pictures take next to nothing are the game's own: it loads, or is slow.)
        let drops = if self.load > MINE { self.drops } else { 0.0 };
        if self.load > 0.25 || drops > 0.05 {
            self.calm = None;
        }
        let since = self.changed.map_or(Duration::MAX, |c| now.saturating_duration_since(c));
        if (self.load > 0.4 || drops > 0.2) && since > SETTLES && self.level + 1 < FINE.len() {
            if std::mem::take(&mut self.rose) && since < 4 * CALM {
                self.patience = (self.patience + 1).min(4);
            }
            (self.level, self.changed) = (self.level + 1, Some(now));
        } else if self.level > 0 && self.load <= 0.25 && drops <= 0.05 {
            let calm = *self.calm.get_or_insert(now);
            if now.saturating_duration_since(calm) > CALM * (1 << self.patience) {
                (self.level, self.changed, self.calm, self.rose) = (self.level - 1, Some(now), None, true);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EYES: [f32; 2] = [-0.032, 0.032];

    /// A point of the room is at the same place of the sheet through either eye's picture: what stands on the sheet is seen without a
    /// second image.
    #[test]
    fn both_eyes_pictures_of_a_sheet_are_of_the_same_place() {
        let head = Pose::new(Vec3::new(0.4, 1.6, -0.3), Quat::from_rotation_y(0.6) * Quat::from_rotation_x(0.8));
        let pane = Pane { at: head.of(Pose { at: Vec3::Z * 0.7, ..Pose::HERE }) };
        let eyes = EYES.map(|x| head.of(Pose { at: Vec3::X * x, ..Pose::HERE }).at);
        let parts = [Some([-0.5, 0.6, -0.9, -0.1]), Some([-0.6, 0.5, -0.9, -0.1])];
        let (start, size) = pane.takes(eyes, parts, 1000.0, 64).unwrap();
        let (sides, middle, wide) = pane.sides(eyes, start, size, 1000.0);
        assert!((wide - size[0] as f32 / 1000.0).abs() < 1e-5 && size[0] % 64 == 0 && size[1] % 64 == 0);
        for k in 0..2 {
            let (s, p) = (sides[k], parts[k].unwrap());
            assert!(s[0] <= p[0] + 1e-4 && s[1] >= p[1] - 1e-4 && s[2] <= p[2] + 1e-4 && s[3] >= p[3] - 1e-4, "{s:?} {p:?}");
            // The sheet's corner, by the eye's own picture and by where the sheet is.
            let corner = middle.of(Pose { at: Vec3::new(wide, size[1] as f32 / 1000.0, 0.0) * 0.5, ..Pose::HERE }).at;
            let seen = head.inverse().turn * (corner - eyes[k]);
            assert!((seen.x / seen.z - s[1]).abs() < 1e-3 && (seen.y / seen.z - s[3]).abs() < 1e-3);
        }
    }

    #[test]
    fn the_mirror_stands_before_the_person_upright() {
        for down in [0.0, 0.7, 1.5] {
            let head = Pose::new(Vec3::new(1.0, 1.6, 2.0), Quat::from_rotation_y(0.9) * Quat::from_rotation_x(down));
            let glass = before(head, 1.7, 1.1);
            let ahead = Quat::from_rotation_y(0.9) * Vec3::Z;
            assert!((glass.at.with_y(0.0) - (head.at.with_y(0.0) + ahead * 1.1)).length() < 1e-3, "{down}: {glass:?}");
            assert!((glass.turn * Vec3::Y - Vec3::Y).length() < 1e-5 && glass.at.y > 0.85);
        }
    }

    /// However the turns of the overlay's thread fall on SteamVR's frames: every second one has a new mirror. (Counted by turns, two of them a
    /// frame, it had none at all: the frame's first turn, the one that draws, was always the odd one.)
    #[test]
    fn the_mirror_is_drawn_every_second_frame_however_often_the_thread_turns() {
        for turns in 1..=3 {
            let (mut last, mut drawn, mut before) = (None, 0, None);
            for turn in 0..60 * turns {
                let frame = (u32::MAX - 20).wrapping_add(turn / turns);
                if before.replace(frame) != Some(frame) && due(last, frame, 2) {
                    (last, drawn) = (Some(frame), drawn + 1);
                }
            }
            assert_eq!(drawn, 30, "{turns} turns a frame");
        }
    }

    #[test]
    fn it_gets_coarser_while_it_is_slow_and_finer_again() {
        let (mut t, start) = (Thrift::default(), Instant::now());
        let frame = 1.0 / 90.0;
        let mut at = start;
        let mut run = |t: &mut Thrift, seconds: f64, took: f64, dropped: bool| {
            let until = at + Duration::from_secs_f64(seconds);
            while at < until {
                at += Duration::from_secs_f64(frame);
                t.took(took, frame, dropped, at);
            }
        };
        // A game that loads drops frames: not for these.
        run(&mut t, 3.0, 0.0015, true);
        assert_eq!(t.fine(), 1.0);
        run(&mut t, 4.0, 0.010, false);
        assert!(t.fine() == FINE[4] && t.halves(), "{t:?}");
        run(&mut t, 40.0, 0.001, false);
        assert!(t.fine() == 1.0 && !t.halves(), "{t:?}");
        // Dropped while its own take a third of each: it gives way.
        run(&mut t, 3.0, 0.0036, true);
        assert!(t.fine() < 1.0, "{t:?}");
        run(&mut t, 80.0, 0.001, false);
        // One slow picture is nothing.
        t.took(0.05, frame, true, at);
        assert_eq!(t.fine(), 1.0);
    }
}
