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
    /// The part of a frame the card takes for a picture, lately: what a coarser one takes less of.
    load: f64,
    /// And all of it, from its poses on: the processor's part is the same however fine it is.
    whole: f64,
    /// Frames SteamVR dropped, lately.
    drops: f64,
    changed: Option<Instant>,
    calm: Option<Instant>,
    /// How much longer than usual it stays calm before it goes up again: a step up that did not hold.
    patience: u32,
    rose: bool,
    /// Its first pictures are not judged: they wait for what is made with them.
    begins: Option<Instant>,
    /// The load before the last coarser step, until that is judged; and the coarsest there is to be until then, after one that took nothing off.
    before: Option<f64>,
    coarsest: Option<(usize, Instant)>,
}

/// The first step takes off every second picture of the mirror, the others are coarser.
const FINE: [f32; 5] = [1.0, 1.0, 0.85, 0.7, 0.55];
const SETTLES: Duration = Duration::from_millis(500);
const CALM: Duration = Duration::from_millis(1500);
/// One that rises and falls again within this was too early.
const HELD: Duration = Duration::from_secs(20);
/// A coarser picture that takes more than this part of what the finer one took is not worth it: another program holds the card up, or it is the
/// corners. In the headset it stayed as coarse as it gets for whole minutes, for nothing (2026-12-30).
const LITTLE: f64 = 0.9;
const NOT_WORTH_IT: Duration = Duration::from_secs(60);
/// The first pictures are no measure.
const BEGINS: Duration = Duration::from_secs(1);
/// The part of a frame the card may take for a picture; more, and it gets coarser.
const TOO_MUCH: f64 = 0.4;
/// The part of a frame all of a picture may take: more, and the next one is late.
const WHOLE: f64 = 0.7;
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
        self.load < TOO_MUCH
    }

    /// Nothing is left to take off, or what takes long is not the card: every second picture only.
    pub fn halves(&self) -> bool {
        self.whole > WHOLE && (self.level == FINE.len() - 1 || self.level > 0 && (self.load <= TOO_MUCH || self.coarsest.is_some()))
    }

    /// Another avatar, or the first: what its pictures take is not known yet.
    pub fn begin(&mut self, now: Instant) {
        (self.begins, self.before, self.coarsest, self.calm) = (Some(now), None, None, None);
    }

    /// What the next finer pictures would take, as far as all of it is the pictures' size.
    fn finer(&self) -> f64 {
        let of = |level: usize| f64::from(FINE[level]).powi(2);
        match self.level {
            0 => self.load,
            1 => self.load * 1.3,
            l => self.load * of(l - 1) / of(l),
        }
    }

    /// The mirror has every picture again only once the whole of one leaves room for it.
    fn calm_enough(&self) -> bool {
        self.level > 1 || self.whole <= 0.75 * WHOLE
    }

    /// The card took `card` seconds for a picture, and all of it `whole`, of a frame that has `frame`.
    pub fn took(&mut self, card: f64, whole: f64, frame: f64, dropped: bool, now: Instant) {
        if now.saturating_duration_since(*self.begins.get_or_insert(now)) < BEGINS {
            return;
        }
        self.load += ((card / frame).min(3.0) - self.load) * 0.08;
        self.whole += ((whole / frame).min(3.0) - self.whole) * 0.08;
        self.drops += (f64::from(u8::from(dropped)) - self.drops) * 0.03;
        // (Frames dropped while its pictures take next to nothing are the game's own: it loads, or is slow.)
        let drops = if self.load > MINE { self.drops } else { 0.0 };
        // Every second picture of the mirror is all that is left out for the processor's sake: how fine they are changes nothing there.
        let slow = self.whole > WHOLE && self.level == 0;
        let calm = self.finer() < 0.9 * TOO_MUCH && drops <= 0.05 && self.calm_enough();
        if !calm {
            self.calm = None;
        }
        let since = self.changed.map_or(Duration::MAX, |c| now.saturating_duration_since(c));
        self.coarsest = self.coarsest.filter(|c| now < c.1);
        // (The first step takes off no picture's size.)
        if let Some(before) = self.before.filter(|_| since > 2 * SETTLES) {
            self.before = None;
            if self.level > 1 && self.load > LITTLE * before {
                (self.level, self.changed, self.coarsest) = (self.level - 1, Some(now), Some((self.level - 1, now + NOT_WORTH_IT)));
                return;
            }
        }
        let coarser = self.level + 1 < FINE.len() && self.before.is_none() && self.coarsest.is_none_or(|c| self.level < c.0);
        if (self.load > TOO_MUCH || drops > 0.2 || slow) && since > SETTLES && coarser {
            if std::mem::take(&mut self.rose) && since < HELD {
                self.patience = (self.patience + 1).min(4);
            }
            (self.level, self.changed, self.before) = (self.level + 1, Some(now), Some(self.load));
        } else if self.level > 0 && calm {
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

    /// What the card takes for one picture: so much whatever its size, and so much for the finest.
    type Takes = (f64, f64);

    #[test]
    fn it_gets_coarser_while_it_is_slow_and_finer_again() {
        let (mut t, start) = (Thrift::default(), Instant::now());
        let frame = 1.0 / 90.0;
        let mut at = start;
        let mut run = |t: &mut Thrift, seconds: f64, (always, finest): Takes, dropped: bool| {
            let until = at + Duration::from_secs_f64(seconds);
            while at < until {
                at += Duration::from_secs_f64(frame);
                let took = always + finest * f64::from(t.fine()).powi(2);
                t.took(took, took, frame, dropped, at);
            }
        };
        // A game that loads drops frames: not for these.
        run(&mut t, 4.0, (0.0005, 0.001), true);
        assert_eq!(t.fine(), 1.0);
        run(&mut t, 6.0, (0.003, 0.02), false);
        assert!(t.fine() == FINE[4] && t.halves(), "{t:?}");
        // (It is let go of: as fine as ever within seconds, not half a minute.)
        run(&mut t, 9.0, (0.0005, 0.0005), false);
        assert!(t.fine() == 1.0 && t.mirror_every() == 1 && !t.halves(), "{t:?}");
        // Dropped while its own take a third of each: it gives way.
        run(&mut t, 3.0, (0.0006, 0.003), true);
        assert!(t.fine() < 1.0, "{t:?}");
        run(&mut t, 80.0, (0.0005, 0.0005), false);
        // One slow picture is nothing.
        t.took(0.05, 0.05, frame, true, at);
        assert_eq!(t.fine(), 1.0);
    }

    /// Something else holds the card up, and a coarser picture takes as long: it stays as fine as it is, and is drawn every second time.
    #[test]
    fn it_is_not_made_coarser_for_nothing() {
        let (mut t, start, frame) = (Thrift::default(), Instant::now(), 1.0 / 72.0);
        let mut coarse = 0;
        for k in 0..72 * 30 {
            let took = 0.011 + 0.0002 * f64::from(t.fine()).powi(2);
            t.took(took, took, frame, false, start + Duration::from_secs_f64(f64::from(k) * frame));
            coarse += u32::from(t.fine() < 1.0);
        }
        assert!(coarse < 72 * 3 / 2 && t.fine() == 1.0 && t.halves(), "{coarse} of them coarse, {t:?}");
        // It is over: every picture again.
        for k in 72 * 30..72 * 36 {
            t.took(0.002, 0.004, frame, false, start + Duration::from_secs_f64(f64::from(k) * frame));
        }
        assert!(t.fine() == 1.0 && t.mirror_every() == 1 && !t.halves(), "{t:?}");
    }

    /// The first session in a headset (2026-12-30, 72 Hz): 3.4 ms of the processor's and 2.3 of the card's a picture, and the avatar was as coarse as
    /// it gets, for time a coarser picture does not take less of.
    #[test]
    fn the_processor_s_time_makes_no_picture_coarser() {
        let (mut t, start, frame) = (Thrift::default(), Instant::now(), 1.0 / 72.0);
        let mut at = start;
        // (`card`: for the finest picture. A tenth of that is the same for every size, and so is what is not the card's.)
        let mut run = |t: &mut Thrift, card: f64, whole: f64| {
            for _ in 0..720 {
                at += Duration::from_secs_f64(frame);
                let takes = card * (0.1 + 0.9 * f64::from(t.fine()).powi(2));
                t.took(takes, whole - card + takes, frame, false, at);
            }
        };
        run(&mut t, 0.0023, 0.0058);
        assert!(t.fine() == 1.0 && t.mirror_every() == 1 && !t.halves(), "{t:?}");
        // The processor is so slow that every picture is late: fewer of them, as fine as they are.
        run(&mut t, 0.0023, 0.012);
        assert!(t.fine() == 1.0 && t.mirror_every() == 2 && t.halves(), "{t:?}");
        run(&mut t, 0.0023, 0.0058);
        assert!(t.fine() == 1.0 && t.mirror_every() == 1 && !t.halves(), "{t:?}");
        // The card's own time does.
        run(&mut t, 0.008, 0.0115);
        assert!(t.fine() < 1.0, "{t:?}");
    }
}
