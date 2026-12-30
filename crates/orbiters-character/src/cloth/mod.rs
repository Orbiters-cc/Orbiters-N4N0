//! Live cloth: threads that keep their length, a little stiffness, gravity, air, places held (by a fist), and the avatar's own body as
//! it stands in this frame ([`skin::Skin`]), which it lies on and never goes into. An animation says what there is of it
//! ([`Hung`], in [`crate::frame::Frame::cloth`]); the player moves it ([`Live`]) and puts it where the animation's stand-in mesh is.
//!
//! It goes by steps of [`STEP`] whatever the frames are, and starts afresh, already hanging, after a cut in time or place.
pub mod check;
mod draw;
mod skin;

pub use draw::Weave;
pub use skin::Skin;

use crate::rig::{Part, Rig};
use crate::skeleton::Skeleton;
use glam::{Affine3A, Quat, Vec3, Vec3A, vec3a};
use skin::{APART, BODY, FEW, HEAD, KINDS, Posed, Touching};
use std::sync::Arc;

/// Seconds.
pub const STEP: f32 = 1.0 / 240.0;
/// The body's pose is taken anew at least this often.
const POSE: f32 = 1.0 / 59.0;
/// A longer frame than this was a pause.
const PAUSE: f32 = 0.12;
const GRAVITY: f32 = 9.0;
/// Places that hold it.
pub const HOLDS: usize = 2;

/// A sheet of threads. Lengths in hip heights before [`Hung::size`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sheet {
    /// Rows along it, points across.
    pub rows: usize,
    pub across: usize,
    pub long: f32,
    pub wide: f32,
    pub thick: f32,
    /// How much it minds being bent, 0 to 1; how much it rubs on what it lies on; how much air holds it, a second.
    pub stiff: f32,
    pub rub: f32,
    pub air: f32,
}
impl Sheet {
    /// Terry: thick, soft, clings.
    pub const TOWEL: Self = Self { rows: 36, across: 7, long: 1.20, wide: 0.130, thick: 0.013, stiff: 0.05, rub: 0.9, air: 2.2 };

    pub fn len(&self) -> usize {
        self.rows * self.across
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    fn along(&self) -> f32 {
        self.long / (self.rows - 1) as f32
    }
    fn side(&self) -> f32 {
        self.wide / (self.across - 1) as f32
    }
}

/// A place that has some rows of it, gathered.
#[derive(Clone, Copy, Debug)]
pub struct Hold {
    pub on: Part,
    /// From that part, in its own axes: where row `row` is; the way the rows go on from there toward the last one; across it.
    pub at: Vec3,
    pub along: Vec3,
    pub side: Vec3,
    pub row: f32,
    /// How much of its width is left there.
    pub narrow: f32,
    /// 0 lets go, 1 has it.
    pub firm: f32,
}

/// Shapes worked out before, one after another, in the axes of a part of the body.
pub struct Film {
    pub pictures: Vec<Vec<Vec3>>,
    pub rate: f32,
    /// How it lies when all is done: where it starts from when it is there at once.
    pub lies: Vec<Vec3>,
}
impl std::fmt::Debug for Film {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "a cloth's way in {} pictures", self.pictures.len())
    }
}

/// What an animation says of a cloth at one moment.
#[derive(Clone, Debug)]
pub struct Hung {
    /// Drawn in place of the mesh in the frame that has this key, and with that one's material.
    pub key: u64,
    pub sheet: Sheet,
    /// How much larger than that it is, on this body, about: where two hold it, the way between them round the body says.
    pub size: f32,
    pub holds: [Option<Hold>; HOLDS],
    /// Led along a film: seconds into that, and how strictly (1: it is there; 0: on its own).
    pub film: Arc<Film>,
    pub at: f32,
    pub led: f32,
    /// What the film is measured from: a part, how much larger each way, and where.
    pub on: Part,
    pub grow: Vec3,
    pub from: Vec3,
}

#[derive(Clone, Copy)]
struct Thread {
    a: u16,
    b: u16,
    /// Squared, before its size; whether it goes along the sheet.
    long: f32,
    along: bool,
    firm: f32,
    /// Pushed together it gives way, it does not push back like a stick.
    push: f32,
}

/// A hold at one moment, stage axes.
#[derive(Clone, Copy, Default)]
struct Fist {
    at: Vec3A,
    along: Vec3A,
    side: Vec3A,
    deep: Vec3A,
    row: f32,
    narrow: f32,
    firm: f32,
}
impl Fist {
    fn toward(&self, o: &Self, x: f32) -> Self {
        let l = |a: Vec3A, b: Vec3A| a + (b - a) * x;
        let f = |a: f32, b: f32| a + (b - a) * x;
        Self {
            at: l(self.at, o.at),
            along: l(self.along, o.along),
            side: l(self.side, o.side),
            deep: l(self.deep, o.deep),
            row: f(self.row, o.row),
            narrow: f(self.narrow, o.narrow),
            firm: f(self.firm, o.firm),
        }
    }
}

/// One cloth on one avatar.
pub struct Live {
    sheet: Sheet,
    size: f32,
    now: Vec<Vec3A>,
    before: Vec<Vec3A>,
    /// How much of a push each point takes: 0 where it is held.
    free: Vec<f32>,
    threads: Vec<Thread>,
    body: Option<Posed>,
    near: Vec<[u16; KINDS]>,
    /// Caught on something: how many times too long a thread at it is, squared.
    caught: Vec<f32>,
    /// Whether each kind is near enough to be minded.
    minds: Vec<[bool; KINDS]>,
    touching: Vec<[Touching; KINDS]>,
    /// Has let go of that kind until it is clear of it.
    loose: Vec<[bool; KINDS]>,
    /// How far into that kind it still is, on its way out.
    give: Vec<[f32; KINDS]>,
    /// Where each was from the place nearest to it when that was last looked at closely.
    from: Vec<[Vec3A; KINDS]>,
    frame: Affine3A,
    fists: [Fist; HOLDS],
    /// Rows each has let slip toward the end.
    slipped: [f32; HOLDS],
    /// How much too long it is at a hold, a part of it.
    taut: f32,
    /// Two hands farther apart than it is long have all of it give a little, by this part: nothing is drawn through the neck.
    gives: f32,
    /// The film's shape on the stage, as far as it is led.
    led: Vec<Vec3A>,
    led_was: Vec<Vec3A>,
    /// Seconds it is behind the frame, less than a step.
    behind: f32,
    turn: usize,
    /// Seconds nothing has moved.
    still: f32,
    /// Where it is against the body is not known: all of it looks.
    lost: bool,
    shown: Vec<Vec3A>,
    /// Where each came out before it was calmed, and how far that was from the picture before.
    raw: Vec<(Vec3A, Vec3A)>,
    weave: Weave,
}

fn pose_of(rig: &Rig, s: &Skeleton, p: Part) -> (Vec3A, Quat) {
    let (at, turn) = rig.part(s, p);
    (Vec3A::from(at / rig.unit), turn)
}

impl Live {
    fn new(sheet: Sheet, body: Option<Arc<Skin>>) -> Self {
        let n = sheet.len();
        let (along, side) = (sheet.along(), sheet.side());
        let mut threads = vec![];
        // By rows, so that a pull at one end is at the other in one go.
        for r in 0..sheet.rows {
            for (dr, dk, firm, push) in [
                (0, 1isize, 1.0, 0.6),
                (0, 2, sheet.stiff, sheet.stiff),
                (1, 0, 1.0, 0.4),
                (1, 1, 0.22, 0.12),
                (1, -1, 0.22, 0.12),
                (2, 0, sheet.stiff, sheet.stiff),
            ] {
                for k in 0..sheet.across {
                    let to = k as isize + dk;
                    if r + dr < sheet.rows && to >= 0 && to < sheet.across as isize {
                        let long = (dr as f32 * along).hypot(dk as f32 * side);
                        threads.push(Thread { a: (r * sheet.across + k) as u16, b: ((r + dr) * sheet.across + to as usize) as u16, long: long * long, along: dr > 0, firm, push });
                    }
                }
            }
        }
        let z = vec![Vec3A::ZERO; n];
        Self {
            sheet,
            size: 1.0,
            now: z.clone(),
            before: z.clone(),
            free: vec![1.0; n],
            threads,
            body: body.map(Posed::new),
            near: vec![[0; KINDS]; n],
            caught: vec![0.0; n],
            minds: vec![[false; KINDS]; n],
            touching: vec![[Touching::default(); KINDS]; n],
            loose: vec![[false; KINDS]; n],
            give: vec![[0.0; KINDS]; n],
            from: vec![[Vec3A::ZERO; KINDS]; n],
            frame: Affine3A::IDENTITY,
            fists: Default::default(),
            slipped: [0.0; HOLDS],
            taut: 0.0,
            gives: 0.0,
            led: z.clone(),
            led_was: z.clone(),
            behind: 0.0,
            turn: 0,
            still: 0.0,
            lost: true,
            raw: z.iter().map(|p| (*p, Vec3A::ZERO)).collect(),
            shown: z,
            weave: Weave::new(&sheet),
        }
    }

    /// Goes on to the body's pose of this frame, `dt` seconds after the last one. `keep` is what there was of it a frame ago.
    pub(crate) fn go(keep: &mut Option<Box<Self>>, h: &Hung, rig: &Rig, s: &Skeleton, rest: &Skeleton, body: Option<&Arc<Skin>>, dt: f32) {
        if keep.as_ref().is_none_or(|l| l.sheet != h.sheet) {
            let mut l = Box::new(Self::new(h.sheet, body.cloned()));
            l.size = l.fit(h, rig, rest);
            l.start(h, rig, s);
            *keep = Some(l);
        } else if let Some(l) = keep {
            l.advance(h, rig, s, dt);
        }
    }

    /// Where its points are, stage axes, hip heights: row by row.
    pub fn points(&self) -> &[Vec3A] {
        &self.shown
    }
    pub fn sheet(&self) -> &Sheet {
        &self.sheet
    }
    /// How much longer than it is a thread along it is at most: 0.1 is a tenth.
    pub fn stretch(&self) -> f32 {
        let (n, long) = (self.sheet.across, self.sheet.along() * self.size);
        self.shown.iter().zip(self.shown.iter().skip(n)).map(|(a, b)| a.distance(*b) / long - 1.0).fold(0.0, f32::max)
    }
    /// Between which row and the next, and at which point of it, that is.
    pub fn stretched(&self) -> (usize, usize) {
        let n = self.sheet.across;
        let i = (0..self.shown.len() - n).max_by(|a, b| self.shown[*a].distance(self.shown[a + n]).total_cmp(&self.shown[*b].distance(self.shown[b + n]))).unwrap_or(0);
        (i / n, i % n)
    }
    /// What a point lies on: for each kind of surface which way is out, how far in that way it is, whether it counts.
    pub fn on(&self, i: usize) -> [(Vec3, f32, bool); KINDS] {
        self.touching[i].map(|t| (t.out.into(), t.out.dot(self.shown[i]) - t.level, t.there))
    }
    /// The nearest place of each kind to one, which way is out there, and how far that is.
    pub fn round(&mut self, at: Vec3) -> [Option<(Vec3, Vec3, f32)>; KINDS] {
        let at = Vec3A::from(at);
        std::array::from_fn(|k| self.body.as_mut()?.nearest(k, at).map(|(p, out, d)| (p.into(), out.into(), d)))
    }
    /// Its size on this body.
    pub fn size(&self) -> f32 {
        self.size
    }
    /// Nothing about it changes.
    pub fn rests(&self) -> bool {
        self.still > 0.5
    }

    /// How large it has to be for its way from one hold to the other, round this body, to be as long as it is: a line drawn tight there.
    fn fit(&mut self, h: &Hung, rig: &Rig, rest: &Skeleton) -> f32 {
        let (Some(body), [Some(a), Some(b)]) = (&mut self.body, &h.holds) else { return h.size };
        let off = self.sheet.thick * 0.5 + 0.0045;
        let (n, first, last) = (self.sheet.across, a.row.min(b.row).max(0.0) as usize, a.row.max(b.row) as usize);
        let (at, turn) = pose_of(rig, rest, h.on);
        let middle = |r: usize| h.film.lies[r * n..][..n].iter().sum::<Vec3>() / n as f32 * h.grow + h.from;
        let mut line: Vec<Vec3A> = (first..=last.min(self.sheet.rows - 1)).map(|r| at + Vec3A::from(turn * middle(r))).collect();
        body.pose(rest, rig.unit);
        body.stay();
        body.between(0.0, 1.0);
        for _ in 0..90 {
            for i in 1..line.len() - 1 {
                let p = (line[i - 1] + line[i + 1]) * 0.5;
                let Some((near, _)) = body.look(BODY, p) else { return h.size };
                let (near, d) = body.walk(near, p);
                let t = body.touching(near, p, d);
                line[i] = p + t.out * if t.there { (t.level + off - t.out.dot(p)).max(0.0) } else { 0.0 };
            }
        }
        let long: f32 = line.windows(2).map(|w| w[0].distance(w[1])).sum();
        (long / (self.sheet.along() * (line.len() - 1) as f32) * 1.01).clamp(0.5 * h.size, 1.4 * h.size)
    }

    fn film(&mut self, h: &Hung, frame: &Affine3A) {
        std::mem::swap(&mut self.led, &mut self.led_was);
        let f = &h.film;
        let x = (h.at * f.rate).max(0.0);
        let i = x as usize;
        let place = |p: Vec3| frame.transform_point3a(Vec3A::from(p * h.grow + h.from));
        match (f.pictures.get(i), f.pictures.get(i + 1)) {
            (Some(a), Some(b)) => self.led.iter_mut().zip(a.iter().zip(b)).for_each(|(l, (a, b))| *l = place(a.lerp(*b, x.fract()))),
            _ => self.led.iter_mut().zip(&f.lies).for_each(|(l, a)| *l = place(*a)),
        }
    }
    /// A cloth drawn tighter than it is long slips through a fist, and is taken in again when it is loose.
    fn slip(&mut self, h: &Hung, dt: f32) {
        const ROWS: usize = 6;
        let (n, long, last) = (self.sheet.across, self.sheet.along() * self.size, self.sheet.rows - 1);
        self.taut = 0.0;
        if let [Some(a), Some(b)] = &h.holds
            && a.firm.min(b.firm) > 0.99
        {
            let (r0, r1) = (a.row.min(b.row).ceil() as usize, a.row.max(b.row) as usize);
            let way: f32 = (r0..r1).map(|r| self.now[r * n + n / 2].distance(self.now[(r + 1) * n + n / 2])).sum();
            self.gives = (way / ((r1 - r0) as f32 * long) - 1.05).min(0.7).max(self.gives - 0.6 * dt).max(0.0);
        } else {
            self.gives = 0.0;
        }
        let long = long * (1.0 + self.gives);
        for k in 0..HOLDS {
            let Some(h) = h.holds[k].filter(|h| h.firm > 0.99) else {
                self.slipped[k] = 0.0;
                continue;
            };
            let first = h.row < last as f32 * 0.5;
            let row = |i: usize| {
                let r = if first { (h.row.ceil() as usize + i).min(last) } else { (h.row as usize).saturating_sub(i) };
                self.now[r * n + n / 2]
            };
            let tight = (0..ROWS).map(|i| row(i).distance(row(i + 1))).sum::<f32>() / (long * ROWS as f32) - 1.0;
            self.taut = self.taut.max(tight);
            let most = if first { h.row } else { last as f32 - h.row } - 0.35;
            let by = if tight > 0.06 { ((tight - 0.06) * 500.0).min(40.0) } else if tight < 0.04 { -4.0 } else { 0.0 };
            self.slipped[k] = (self.slipped[k] + by * dt).clamp(0.0, most.max(0.0));
        }
    }

    fn fists(&self, h: &Hung, rig: &Rig, s: &Skeleton) -> [Fist; HOLDS] {
        let last = (self.sheet.rows - 1) as f32;
        std::array::from_fn(|k| {
            h.holds[k].map_or(Fist::default(), |h| {
                let (at, turn) = pose_of(rig, s, h.on);
                let v = |v: Vec3| Vec3A::from(turn * v);
                let (along, side) = (v(h.along.normalize_or(Vec3::Z)), v(h.side.normalize_or(Vec3::Y)));
                Fist { at: at + v(h.at), along, side, deep: along.cross(side), row: if h.row < last * 0.5 { h.row - self.slipped[k] } else { h.row + self.slipped[k] }, narrow: h.narrow, firm: h.firm }
            })
        })
    }

    /// There at once: as the film has it, off the body, and settled.
    fn start(&mut self, h: &Hung, rig: &Rig, s: &Skeleton) {
        let (at, turn) = pose_of(rig, s, h.on);
        self.frame = Affine3A::from_rotation_translation(turn, at.into());
        self.film(h, &self.frame.clone());
        self.led_was.clone_from(&self.led);
        self.now.clone_from(&self.led);
        self.before.clone_from(&self.now);
        self.fists = self.fists(h, rig, s);
        self.behind = 0.0;
        self.still = 0.0;
        if let Some(b) = &mut self.body {
            b.pose(s, rig.unit);
            b.stay();
        }
        self.lost = true;
        if h.led < 1.0 {
            self.settle(1.2);
        }
        self.show(h.led, false);
    }
    fn settle(&mut self, secs: f32) {
        let (frame, fists) = (self.frame, self.fists);
        for k in 0..(secs / POSE) as usize {
            self.part(&frame, &frame, &fists, &fists, 0.0, (0.0, 1.0), 4, if k < 12 { 1.0 } else { 0.0 });
        }
        self.before.clone_from(&self.now);
        if let Some(b) = &mut self.body {
            b.stay();
        }
    }

    fn advance(&mut self, h: &Hung, rig: &Rig, s: &Skeleton, dt: f32) {
        let (at, turn) = pose_of(rig, s, h.on);
        let frame = Affine3A::from_rotation_translation(turn, at.into());
        self.slip(h, dt.min(POSE * 2.0));
        let fists = self.fists(h, rig, s);
        self.film(h, &frame);
        if let Some(b) = &mut self.body {
            b.pose(s, rig.unit);
        }
        let went = (frame.translation - self.frame.translation).length();
        let turned = (self.frame.matrix3.inverse() * frame.matrix3).x_axis.x.min((self.frame.matrix3.inverse() * frame.matrix3).y_axis.y);
        // Somewhere else at once, or a pause: it was there all along, as it hung, and settles.
        if went > 0.22 + 4.0 * dt.min(PAUSE) || turned < 0.5 || dt > PAUSE {
            let by = frame * self.frame.inverse();
            self.now.iter_mut().for_each(|p| *p = by.transform_point3a(*p));
            self.before.clone_from(&self.now);
            self.led_was.clone_from(&self.led);
            (self.frame, self.fists, self.behind, self.still) = (frame, fists, 0.0, 0.0);
            if let Some(b) = &mut self.body {
                b.stay();
            }
            self.lost = true;
            if h.led < 1.0 {
                self.settle(0.5);
            }
            self.show(h.led, false);
            return;
        }
        let moved = went.max((frame.matrix3.x_axis - self.frame.matrix3.x_axis).length()).max((frame.matrix3.y_axis - self.frame.matrix3.y_axis).length());
        let moved = fists.iter().zip(&self.fists).map(|(a, b)| (a.at - b.at).length().max((a.along - b.along).length()).max((a.firm - b.firm).abs())).fold(moved, f32::max);
        if dt > 0.0 && moved > 2e-5 || h.led > 0.0 {
            self.still = 0.0;
        } else if self.rests() || dt <= 0.0 {
            return;
        }
        let parts = (dt / POSE).ceil().max(1.0);
        let (last, old) = (self.frame, self.fists);
        let mut far = 0.0f32;
        for k in 0..parts as usize {
            let (a, b) = (k as f32 / parts, (k + 1) as f32 / parts);
            self.behind += dt / parts;
            let steps = (self.behind / STEP) as usize;
            self.behind -= steps as f32 * STEP;
            far = far.max(self.part(&last, &frame, &old, &fists, h.led, (a, b), steps, 0.0));
        }
        (self.frame, self.fists) = (frame, fists);
        self.still = if far < 1.2e-5 { self.still + dt } else { 0.0 };
        self.show(h.led, true);
    }

    /// Some steps while the body goes from `a` to `b` of the way from its last pose to this one. `calm`: of its speed, how much is lost.
    /// Answers how far a point went in a step at most.
    #[allow(clippy::too_many_arguments)]
    fn part(&mut self, last: &Affine3A, frame: &Affine3A, old: &[Fist; HOLDS], fists: &[Fist; HOLDS], led: f32, (a, b): (f32, f32), steps: usize, calm: f32) -> f32 {
        self.turn += 1;
        self.touch(a, b, led, steps as f32 * STEP);
        if steps == 0 {
            return 0.0;
        }
        let air = 1.0 - self.sheet.air * STEP;
        let air = air * (1.0 - calm);
        let gravity = vec3a(0.0, -GRAVITY * STEP * STEP, 0.0);
        let most = 9.0 * STEP;
        // Some of what the chest does it does at once: it is not left behind in the air.
        let mix = |x: f32| Affine3A { matrix3: last.matrix3 + (frame.matrix3 - last.matrix3) * x, translation: last.translation.lerp(frame.translation, x) };
        const WITH: f32 = 0.35;
        const HOME: f32 = 45.0;
        let home = HOME * STEP * STEP;
        // Drawn tight it has to be the whole of it that gives.
        let rounds = if led > 0.0 { 1 } else { 1 + ((self.taut - 0.08) * 40.0).clamp(0.0, 8.0) as usize };
        for k in 0..steps {
            let (x0, x1) = (k as f32 / steps as f32, (k + 1) as f32 / steps as f32);
            let (y0, y1) = (a + (b - a) * x0, a + (b - a) * x1);
            let by = mix(y1) * mix(y0).inverse();
            let by = Affine3A { matrix3: glam::Mat3A::IDENTITY + (by.matrix3 - glam::Mat3A::IDENTITY) * WITH, translation: by.translation * WITH };
            for ((p, q), (w1, w0)) in self.now.iter_mut().zip(&mut self.before).zip(self.led.iter().zip(&self.led_was)) {
                let (at, from) = (by.transform_point3a(*p), by.transform_point3a(*q));
                let v = (at - from) * air;
                let l = v.length_squared();
                let v = if l > most * most { v * (most / l.sqrt()) } else { v };
                // It would rather lie as it was laid.
                let to = *w0 + (*w1 - *w0) * y1 - at;
                let far = to.length_squared();
                let to = if far > 0.08 * 0.08 { to * (0.08 / far.sqrt()) } else { to };
                (*p, *q) = (at + v + gravity + to * home, at);
            }
            let held: [Fist; HOLDS] = std::array::from_fn(|i| old[i].toward(&fists[i], y1));
            self.hold(&held);
            self.pull(k + self.turn);
            for r in 1..rounds {
                self.hold(&held);
                self.pull(k + self.turn + r);
            }
            self.tether(&held);
            self.hold(&held);
            if led > 0.0 {
                let w = led * led;
                for (p, (l, w0)) in self.now.iter_mut().zip(self.led.iter().zip(&self.led_was)) {
                    *p += (w0.lerp(*l, y1) - *p) * w;
                }
            }
            self.press(x1, 1.0 / steps as f32);
        }
        self.now.iter().zip(&self.before).map(|(p, q)| p.distance_squared(*q)).fold(0.0, f32::max).sqrt()
    }

    /// The threads, once: down the sheet and up again in turns.
    fn pull(&mut self, turn: usize) {
        let size = self.size * self.size;
        let longer = size * (1.0 + self.gives) * (1.0 + self.gives);
        let (now, free) = (&mut self.now[..], &self.free[..]);
        let mut one = |t: &Thread| {
            let (a, b) = (usize::from(t.a), usize::from(t.b));
            let (p, q) = (now[a], now[b]);
            let d = q - p;
            let long = t.long * if t.along { longer } else { size };
            // Half of what it is too long, without a root.
            let l = d.length_squared();
            let by = d * ((0.5 - long / (l + long)) * if l > long { t.firm } else { t.push });
            let (x, y) = (free[a], free[b]);
            now[a] = p + by * (x * (2.0 - y));
            now[b] = q - by * (y * (2.0 - x));
        };
        if turn % 2 == 0 { self.threads.iter().for_each(&mut one) } else { self.threads.iter().rev().for_each(&mut one) }
    }

    /// Nothing is farther from where it is held than the cloth between is long.
    fn tether(&mut self, fists: &[Fist; HOLDS]) {
        let (n, along) = (self.sheet.across, self.sheet.along() * self.size * (1.0 + self.gives));
        let slack = self.sheet.wide * self.size * 0.5;
        for f in fists.iter().filter(|f| f.firm > 0.99) {
            for (r, row) in self.now.chunks_exact_mut(n).enumerate() {
                let most = (r as f32 - f.row).abs() * along * 1.02 + slack;
                for p in row {
                    let d = *p - f.at;
                    let l = d.length_squared();
                    if l > most * most {
                        let l = l.sqrt();
                        *p -= d * ((l - most).min(0.004) / l);
                    }
                }
            }
        }
    }

    /// The rows in the fists, in folds.
    fn hold(&mut self, fists: &[Fist; HOLDS]) {
        let n = self.sheet.across;
        let (along, side) = (self.sheet.along() * self.size, self.sheet.side() * self.size);
        self.free.fill(1.0);
        for f in fists.iter().filter(|f| f.firm > 0.0) {
            let fold = side * (1.0 - f.narrow * f.narrow).max(0.0).sqrt() * 0.5;
            for r in (f.row - 1.7).ceil().max(0.0) as usize..=((f.row + 1.7).floor() as usize).min(self.sheet.rows - 1) {
                // (Rows come into the fist and leave it one after another, not at once.)
                let has = ((1.7 - (r as f32 - f.row).abs()) / 1.1).min(1.0);
                let firm = f.firm * has * has * has;
                let at = f.at + f.along * ((r as f32 - f.row) * along);
                for k in 0..n {
                    let i = r * n + k;
                    let x = k as f32 - (n - 1) as f32 * 0.5;
                    let to = at + f.side * (x * side * f.narrow) + f.deep * if k % 2 == 0 { fold } else { -fold };
                    let p = self.now[i];
                    self.now[i] = p + (to - p) * firm;
                    self.free[i] = if firm > 0.99 { 0.0 } else { 1.0 };
                }
            }
        }
    }

    /// How thick the air between the body and the middle of the cloth is.
    fn off(&self) -> f32 {
        self.sheet.thick * 0.5 + 0.0045
    }

    /// Where each point is against the body, which goes from `a` to `b` of the way between its poses.
    fn touch(&mut self, a: f32, b: f32, led: f32, secs: f32) {
        let (off, eased) = (self.off(), 0.4 * secs);
        let Some(body) = &mut self.body else { return };
        body.between(a, b);
        // (A film knows nothing of how large a head is: it may lead right through one.)
        let mind = if led > 0.0 { 0.24f32 } else { 0.075 };
        const NEXT: f32 = APART * 0.2;
        let (n, long) = (self.sheet.across, self.sheet.along() * self.size);
        self.caught.fill(0.0);
        let mut about = [None; KINDS];
        for i in n..self.now.len() {
            let much = self.now[i].distance_squared(self.now[i - n]) / (long * long);
            (self.caught[i], self.caught[i - n]) = (much, self.caught[i - n].max(much));
        }
        for i in 0..self.now.len() {
            // One row in eight looks about whether something else is nearer than what was; a third of them looks closely.
            let looks = self.lost || (i / n + self.turn) % 8 == 0;
            let close = looks || led > 0.0 || (i / n + self.turn) % 3 == 0;
            if looks && i % n == 0 {
                let middle = self.now[i + n / 2];
                let far = middle.distance(self.now[i]).max(middle.distance(self.now[i + n - 1])) + mind + FEW;
                about = std::array::from_fn(|kind| body.look(kind, middle).filter(|l| self.lost || kind == BODY || l.1 < far * far).map(|l| l.0));
            }
            for kind in 0..KINDS {
                let mut near = self.near[i][kind];
                let mut minds = self.minds[i][kind] && !self.lost;
                if !minds && !looks {
                    self.touching[i][kind].there = false;
                    continue;
                }
                let mut x = self.now[i];
                let mut d = f32::MAX;
                if minds {
                    // (It goes with the body for this.)
                    let went = body.went(near);
                    x += went;
                    if !close && (x - body.place(near)).distance_squared(self.from[i][kind]) < NEXT * NEXT {
                        // Where it was on the skin: what it touches has only gone along.
                        let t = &mut self.touching[i][kind];
                        let give = &mut self.give[i][kind];
                        t.level += t.out.dot(went) + give.min(eased);
                        *give = (*give - eased).max(0.0);
                        t.went = went;
                        continue;
                    }
                    (near, d) = body.walk(near, x);
                }
                if looks {
                    if let Some(other) = about[kind] {
                        let (other, e) = body.walk(other, x);
                        if !minds || e < d * 0.8 {
                            (near, d) = (other, e);
                        }
                    } else if !minds {
                        self.touching[i][kind].there = false;
                        continue;
                    }
                }
                self.near[i][kind] = near;
                let had = self.touching[i][kind].there || self.lost || led > 0.0;
                self.touching[i][kind].there = false;
                self.from[i][kind] = x - body.place(near);
                minds = kind == BODY || d < mind * mind;
                self.minds[i][kind] = minds;
                if d < mind * mind {
                    let t = body.touching(near, x, d);
                    // (That deep it is not on it but round something else: an ear, a lock of hair.)
                    let deep = t.level - t.out.dot(x);
                    // And what hangs on by a point is let go: its threads bring it back. Never by the trunk: it would be drawn through the neck.
                    let (deepest, longest) = if led > 0.0 { (0.24, 9.0) } else if kind == HEAD { (0.03, 1.4) } else if kind == BODY { (0.2, 1e3) } else { (0.09, 2.5) };
                    let loose = &mut self.loose[i][kind];
                    if deep > deepest || self.caught[i] > longest * longest {
                        *loose = true;
                    } else if deep < -off || kind == BODY && t.beyond < APART && self.caught[i] < 1.5 * 1.5 {
                        *loose = false;
                    }
                    // In it all of a sudden, for it has come past an edge: it is not thrown out but comes out.
                    let give = &mut self.give[i][kind];
                    *give = if had { (*give - eased).max(0.0) } else { (deep + off).max(0.0) };
                    self.touching[i][kind] = Touching { there: t.there && !*loose, level: t.level - *give, ..t };
                }
            }
        }
        self.lost = false;
    }

    /// Out of the body, `x` of the way to its pose, of which `by` was this step. The trunk has the last word.
    fn press(&mut self, x: f32, by: f32) {
        let (off, rub) = (self.off(), self.sheet.rub);
        // A thread that is pulled wins.
        let holds = rub * GRAVITY * STEP * STEP * 6.0;
        for (i, t) in self.touching.iter().enumerate() {
            for t in t.iter().rev() {
                if !t.there {
                    continue;
                }
                let p = self.now[i];
                let in_ = t.level - t.out.dot(t.went) * (1.0 - x) + off - t.out.dot(p);
                if in_ <= 0.0 {
                    continue;
                }
                let mut p = p + t.out * in_;
                // Against the skin, which goes on too.
                let go = p - self.before[i] - t.went * by;
                let high = go.dot(t.out);
                let along = go - t.out * high;
                let l = along.length();
                let most = (in_ * rub).min(holds);
                p -= if l <= most { along } else { along * (most / l) };
                self.now[i] = p;
                // It does not bounce.
                self.before[i] += t.out * high;
            }
        }
    }

    /// What is seen of it now: where it will have come since its last step, off the body as that is posed, and in the fists. `on`:
    /// it goes on from the picture before.
    fn show(&mut self, led: f32, on: bool) {
        let x = if led >= 1.0 { 0.0 } else { self.behind / STEP };
        let off = self.off();
        for i in 0..self.now.len() {
            let mut p = self.now[i] + (self.now[i] - self.before[i]) * x;
            for t in self.touching[i].iter().rev().filter(|t| t.there) {
                let in_ = t.level + off - t.out.dot(p);
                if in_ > 0.0 {
                    p += t.out * in_;
                }
            }
            // Between two threads and the skin a point may go to and fro with every step: it is seen in the middle of that.
            let (last, went) = self.raw[i];
            let goes = p - last;
            let back = -goes.dot(went) / (goes.length() * went.length()).max(1e-9);
            self.raw[i] = (p, goes);
            self.shown[i] = if on && led <= 0.0 { p - goes * (0.5 * back.clamp(0.0, 1.0)) } else { p };
        }
        std::mem::swap(&mut self.now, &mut self.shown);
        self.hold(&self.fists.clone());
        std::mem::swap(&mut self.now, &mut self.shown);
    }

    /// Its mesh takes the place of the frame's stand-in.
    pub(crate) fn hang(&mut self, meshes: &mut [crate::thing::MeshProp], key: u64) {
        let Some(m) = meshes.iter_mut().find(|m| m.key == crate::thing::own_key(key)) else { return };
        let rests = self.rests();
        self.weave.draw(&self.sheet, &self.shown, &m.mesh.materials, self.size, rests);
        m.mesh = self.weave.mesh.clone();
        (m.pos, m.turn, m.size, m.on, m.opacity) = (Vec3::ZERO, Quat::IDENTITY, Vec3::ONE, None, 1.0);
        (m.dents, m.bends) = Default::default();
    }

    /// The stage's origin has moved by this, hip heights.
    pub(crate) fn carry(&mut self, by: Vec3) {
        let by = Vec3A::from(by);
        for p in [&mut self.now, &mut self.before, &mut self.led, &mut self.led_was, &mut self.shown] {
            p.iter_mut().for_each(|p| *p += by);
        }
        self.raw.iter_mut().for_each(|p| p.0 += by);
        self.frame.translation += by;
        self.fists.iter_mut().for_each(|f| f.at += by);
        if let Some(b) = &mut self.body {
            b.carry(by);
        }
    }
}

/// How far apart the places of [`Skin`] are: what lies nearer to it than a part of this is as good as on it.
pub const FINE: f32 = APART;
