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

/// The usual one of the last thirty-one: what one picture took that something else held up says nothing of the next.
#[derive(Clone, Debug, Default)]
pub struct Usual {
    last: [f64; 31],
    count: usize,
}

impl Usual {
    pub fn push(&mut self, value: f64) {
        self.last[self.count % 31] = value;
        self.count += 1;
    }

    /// None while there are too few to tell.
    pub fn get(&self) -> Option<f64> {
        let mut all = self.last;
        let all = &mut all[..self.count.min(31)];
        (all.len() >= 8).then(|| *all.select_nth_unstable_by(self.count.min(31) / 2, f64::total_cmp).1)
    }

    pub fn clear(&mut self) {
        self.count = 0;
    }
}

/// What a picture took, seconds.
#[derive(Clone, Copy, Debug)]
pub struct Took {
    /// Until the card was done with it, and what the card itself was at it for (as far as that is known: all of it).
    pub card: f64,
    pub own: f64,
    /// All of it, from its poses on: the processor's part is the same however fine it is.
    pub whole: f64,
    /// The headset's frame.
    pub frame: f64,
    /// How large it was made.
    pub size: [u32; 2],
    /// SteamVR dropped a frame meanwhile.
    pub dropped: bool,
}

/// How fine the pictures are: less while they take the headset's time, as they were once they do not.
#[derive(Debug, Default)]
pub struct Thrift {
    level: usize,
    owns: Usual,
    cards: Usual,
    wholes: Usual,
    /// The part of a frame the card usually is at a picture: what a coarser one takes less of.
    load: f64,
    /// Until the card is done with one, and all of it.
    busy: f64,
    whole: f64,
    /// The frame is too short for one.
    over: bool,
    /// Frames SteamVR dropped, lately.
    drops: f64,
    changed: Option<Instant>,
    calm: Option<Instant>,
    /// How much longer than usual it stays calm before it goes up again: a step up that did not hold.
    patience: u32,
    rose: bool,
    /// Its first pictures are not judged: they wait for what is made with them.
    begins: Option<Instant>,
    /// The last coarser step, until it is judged; the coarsest there is to be until then, after one that took nothing off; and how many of those there
    /// were one after another.
    step: Option<Step>,
    coarsest: Option<(usize, Instant)>,
    vain: u32,
}

/// The load and the size before a coarser step, and since when the pictures really are smaller.
#[derive(Clone, Copy, Debug)]
struct Step {
    load: f64,
    pixels: u64,
    smaller: Option<Instant>,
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
/// It is tried again after this, and after up to four times as long where it was for nothing again: what held the card up may be over.
const NOT_WORTH_IT: Duration = Duration::from_secs(5);
/// Pictures that are no smaller by then (the body fills more of the view than before) say nothing of coarser ones.
const NEVER_SMALLER: Duration = Duration::from_secs(3);
/// The first pictures are no measure.
const BEGINS: Duration = Duration::from_secs(1);
/// The part of a frame the card may take for a picture; more, and it gets coarser.
const TOO_MUCH: f64 = 0.4;
/// The part of a frame all of a picture may take before the mirror has every second one only.
const WHOLE: f64 = 0.7;
/// Pictures that usually take this part of a frame do not fit into it: every second one, evenly, and not three of four. Under the lower one they do again.
/// (From [`WHOLE`] on it was, and headsets of 120 and 144 Hz had half their pictures though all of them would have been in time.)
const OVER: f64 = 1.15;
const FITS: f64 = 0.95;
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
        self.busy < TOO_MUCH
    }

    /// No picture fits into a frame, and nothing is left to take off, or what takes long is not the card's work: every second picture only.
    pub fn halves(&self) -> bool {
        self.over && (self.level == FINE.len() - 1 || self.level > 0 && (self.load <= TOO_MUCH || self.coarsest.is_some()))
    }

    /// Another avatar, or the first: what its pictures take is not known yet.
    pub fn begin(&mut self, now: Instant) {
        (self.begins, self.step, self.coarsest, self.calm, self.vain) = (Some(now), None, None, None, 0);
        [&mut self.owns, &mut self.cards, &mut self.wholes].into_iter().for_each(Usual::clear);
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

    pub fn took(&mut self, t: Took, now: Instant) {
        if now.saturating_duration_since(*self.begins.get_or_insert(now)) < BEGINS {
            return;
        }
        let pixels = u64::from(t.size[0]) * u64::from(t.size[1]);
        let smaller = self.step.is_some_and(|s| pixels * 10 <= s.pixels * 9);
        if let Some(s) = self.step.as_mut().filter(|s| smaller && s.smaller.is_none()) {
            // (What the larger ones took is of no use for these.)
            s.smaller = Some(now);
            self.owns.clear();
        }
        let part = |s: f64| (s / t.frame).min(3.0);
        for (all, one, usual) in [(&mut self.owns, t.own, &mut self.load), (&mut self.cards, t.card, &mut self.busy), (&mut self.wholes, t.whole, &mut self.whole)] {
            all.push(part(one));
            *usual = all.get().unwrap_or(*usual);
        }
        self.over = self.whole > if self.over { FITS } else { OVER };
        self.drops += (f64::from(u8::from(t.dropped)) - self.drops) * 0.03;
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
        if let Some(step) = self.step {
            let judged = step.smaller.is_some_and(|s| now.saturating_duration_since(s) > 2 * SETTLES);
            // (The first step takes off no picture's size.)
            let over = if self.level > 1 { judged || (step.smaller.is_none() && since > NEVER_SMALLER) } else { since > 2 * SETTLES };
            if over {
                self.step = None;
            }
            if judged && self.level > 1 && smaller {
                if self.load > LITTLE * step.load {
                    let until = now + NOT_WORTH_IT * (1 << self.vain.min(2));
                    (self.level, self.changed, self.coarsest, self.vain) = (self.level - 1, Some(now), Some((self.level - 1, until)), self.vain + 1);
                    return;
                }
                self.vain = 0;
            }
        }
        let coarser = self.level + 1 < FINE.len() && self.step.is_none() && self.coarsest.is_none_or(|c| self.level < c.0);
        if (self.load > TOO_MUCH || drops > 0.2 || slow) && since > SETTLES && coarser {
            if std::mem::take(&mut self.rose) && since < HELD {
                self.patience = (self.patience + 1).min(4);
            }
            (self.level, self.changed, self.step) = (self.level + 1, Some(now), Some(Step { load: self.load, pixels, smaller: None }));
        } else if self.level > 0 && calm {
            let calm = *self.calm.get_or_insert(now);
            if now.saturating_duration_since(calm) > CALM * (1 << self.patience) {
                (self.level, self.changed, self.calm, self.rose, self.step) = (self.level - 1, Some(now), None, true, None);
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

    /// A picture this fine, of one that is a thousand pixels wide and high.
    fn took(card: f64, whole: f64, frame: f64, fine: f32, dropped: bool) -> Took {
        Took { card, own: card, whole, frame, size: [(1000.0 * fine) as u32; 2], dropped }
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
                let takes = always + finest * f64::from(t.fine()).powi(2);
                t.took(took(takes, takes, frame, t.fine(), dropped), at);
            }
        };
        // A game that loads drops frames: not for these.
        run(&mut t, 4.0, (0.0005, 0.001), true);
        assert_eq!(t.fine(), 1.0);
        run(&mut t, 6.0, (0.008, 0.02), false);
        assert!(t.fine() == FINE[4] && t.halves(), "{t:?}");
        // (It is let go of: as fine as ever within seconds, not half a minute.)
        run(&mut t, 9.0, (0.0005, 0.0005), false);
        assert!(t.fine() == 1.0 && t.mirror_every() == 1 && !t.halves(), "{t:?}");
        // Dropped while its own take a third of each: it gives way.
        run(&mut t, 3.0, (0.0006, 0.003), true);
        assert!(t.fine() < 1.0, "{t:?}");
        run(&mut t, 80.0, (0.0005, 0.0005), false);
        // One slow picture is nothing.
        t.took(took(0.05, 0.05, frame, 1.0, true), at);
        assert_eq!(t.fine(), 1.0);
    }

    /// Something else holds the card up, and a coarser picture takes as long: it is as fine as it is but for a second now and then, to see whether that is
    /// over, and is drawn every second time.
    #[test]
    fn it_is_not_made_coarser_for_nothing() {
        let (mut t, start, frame) = (Thrift::default(), Instant::now(), 1.0 / 72.0);
        let mut coarse = 0;
        for k in 0..72 * 30 {
            let takes = 0.0165 + 0.0002 * f64::from(t.fine()).powi(2);
            t.took(took(takes, takes, frame, t.fine(), false), start + Duration::from_secs_f64(f64::from(k) * frame));
            coarse += u32::from(t.fine() < 1.0);
        }
        assert!(coarse < 72 * 4 && t.fine() == 1.0 && t.halves(), "{coarse} of them coarse, {t:?}");
        // It is over: every picture again.
        for k in 72 * 30..72 * 36 {
            t.took(took(0.002, 0.004, frame, t.fine(), false), start + Duration::from_secs_f64(f64::from(k) * frame));
        }
        assert!(t.fine() == 1.0 && t.mirror_every() == 1 && !t.halves(), "{t:?}");
    }

    /// The pictures stay as large as they were for two seconds more (as the boards had it): a coarser one is judged by what it takes once it is smaller, and
    /// not thrown away before.
    #[test]
    fn a_coarser_picture_is_judged_once_it_is_smaller() {
        let (mut t, start, frame) = (Thrift::default(), Instant::now(), 1.0 / 72.0);
        let (mut made, mut since) = (1.0f32, start);
        for k in 0..72 * 7 {
            let now = start + Duration::from_secs_f64(f64::from(k) * frame);
            if t.fine() >= made {
                (made, since) = (t.fine(), now);
            } else if now.duration_since(since) > Duration::from_secs(2) {
                made = t.fine();
            }
            let takes = 0.009 * f64::from(made).powi(2);
            t.took(took(takes, takes + 0.001, frame, made, false), now);
        }
        assert!(t.fine() < 1.0 && t.coarsest.is_none(), "{t:?}");
    }

    /// What fits into a frame is drawn in each, at every headset's rate (120 and 144 Hz had every second one: 2026-12-30), and pictures something else
    /// holds up now and then make the others neither coarser nor fewer.
    #[test]
    fn what_fits_is_drawn_in_every_frame() {
        for (hz, card, whole) in [(72.0, 0.003, 0.0071), (90.0, 0.003, 0.0071), (120.0, 0.003, 0.0071), (144.0, 0.0025, 0.0052)] {
            let (mut t, start, frame) = (Thrift::default(), Instant::now(), 1.0 / hz);
            for k in 0..(hz * 20.0) as u32 {
                let stall = if k % 12 == 0 { 0.034 } else { 0.0 };
                t.took(took(card + stall, whole + stall, frame, t.fine(), false), start + Duration::from_secs_f64(f64::from(k) * frame));
                assert!(t.fine() == 1.0 && !t.halves(), "{hz} Hz, picture {k}: {t:?}");
            }
        }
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
                t.took(took(takes, whole - card + takes, frame, t.fine(), false), at);
            }
        };
        run(&mut t, 0.0023, 0.0058);
        assert!(t.fine() == 1.0 && t.mirror_every() == 1 && !t.halves(), "{t:?}");
        // The processor is slow: every second one of the mirror's. So slow that none is in time: every second one, as fine as they are.
        run(&mut t, 0.0023, 0.012);
        assert!(t.fine() == 1.0 && t.mirror_every() == 2 && !t.halves(), "{t:?}");
        run(&mut t, 0.0023, 0.017);
        assert!(t.fine() == 1.0 && t.mirror_every() == 2 && t.halves(), "{t:?}");
        run(&mut t, 0.0023, 0.0058);
        assert!(t.fine() == 1.0 && t.mirror_every() == 1 && !t.halves(), "{t:?}");
        // The card's own time does.
        run(&mut t, 0.008, 0.0115);
        assert!(t.fine() < 1.0, "{t:?}");
    }
}
