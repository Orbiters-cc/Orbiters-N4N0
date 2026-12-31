//! Keeps a chain of PhysBones from going wild. A chain is solved from its root on and nothing pushes back, so one with many bones,
//! much momentum and little pull or stiffness feeds itself: it whips about for ever, also where nothing moves it. So do some that
//! a collider throws out again with each step.
//!
//! What tells such a chain from one that is only lively: its end or its middle shakes against its own animation far more than the body
//! gives it reason to, and goes on. It then loses momentum, and if that is not enough it is led back to its animation. It stays so: the
//! same settings would do the same again. A chain this never happens to moves exactly as it would without any of this.
//!
//! All of it is measured by how far such a place is from the chain's root along the chain: a short bone that shivers turns a lot and
//! moves nothing anyone sees.
use glam::Vec3;

/// How fast a place moves against its animation, and how sharply that changes, in a step: more is too much. Of the end, and of the middle:
/// the end of a lively chain with many bones may whip a little in the sway its body gives it, its middle does not.
const FAST: [f32; 2] = [0.05, 0.03];
const SHARP: [f32; 2] = [0.075, 0.045];
/// How much more of both is fine for what the body does, and what is too much whatever it does.
const CAUSE: f32 = 12.0;
const MOST_FAST: f32 = 0.3;
const MOST_SHARP: f32 = 0.42;
/// What the body did is felt that long: what is left of it after each step.
const FELT: f32 = 0.98;
/// Seconds of twice too much. What is more than that counts for more, up to so many times too much: the wildest are calmed first.
const LONG: f32 = 2.0;
const WILDEST: f32 = 4.0;
/// A body that jerks now and then would hide a wild end from all that. So its end is looked at on the whole too, over about a second (the
/// part of it a step is): how fast it may go, and how much more for how sharply the body moves it.
const WHILE: f32 = 1.0 / 60.0;
const GOES: f32 = 0.09;
const GETS: f32 = 6.0;
/// What is left of its momentum, and how far it is led by its animation, each time it was too much.
const STEPS: [(f32, f32); 6] = [(1.0, 0.0), (0.6, 0.0), (0.3, 0.0), (0.0, 0.0), (0.0, 0.5), (0.0, 1.0)];

/// A place on the chain that is looked at.
#[derive(Clone, Copy, Default)]
struct Place {
    /// How far along the chain it is from the root, in lengths of the bone that ends there.
    far: f32,
    /// 0 an end, 1 a middle.
    of: usize,
    /// The last two steps: where the animation has it, and how far off that it is.
    at: [Vec3; 2],
    off: [Vec3; 2],
    /// How many of those there are.
    known: u8,
    /// How sharply the body moved it lately.
    cause: f32,
    /// On the whole, over about the last second: how fast it moved against its animation, and how sharply the body moved it.
    goes: f32,
    gets: f32,
}

#[derive(Clone)]
pub(crate) struct Calm {
    places: Vec<Place>,
    times: usize,
    /// How much the wildest place of this step is too much, and seconds of that.
    most: f32,
    wild: f32,
    /// Its end goes about on the whole more than the body does on the whole.
    whips: bool,
    /// Of its momentum, what is left.
    pub keeps: f32,
    pub led: f32,
}
impl Calm {
    /// The places' distances from the root along the chain, each in lengths of the bone that ends there, and whether it is a middle.
    pub fn new(places: impl Iterator<Item = (f32, bool)>) -> Self {
        let places = places.map(|(far, middle)| Place { far, of: usize::from(middle), ..Default::default() }).collect();
        Self { places, times: 0, most: 0.0, wild: 0.0, whips: false, keeps: 1.0, led: 0.0 }
    }
    /// How often it had to be calmed.
    pub fn times(&self) -> usize {
        self.times
    }
    /// It begins elsewhere. What it is like is still known.
    pub fn forget(&mut self) {
        self.places.iter_mut().for_each(|p| *p = Place { far: p.far, of: p.of, ..Default::default() });
        (self.most, self.wild, self.whips) = (0.0, 0.0, false);
        (self.keeps, self.led) = STEPS[self.times];
    }
    /// The whole space moved.
    pub fn carry(&mut self, by: Vec3) {
        self.places.iter_mut().flat_map(|p| &mut p.at).for_each(|p| *p += by);
    }
    /// One step of a place: the animation has it `at`, and it `is` there; the bone that ends there is so `long`. `held`: a hand has the chain and may shake it as it likes.
    pub fn look(&mut self, place: usize, at: Vec3, is: Vec3, long: f32, held: bool) {
        let p = &mut self.places[place];
        let (off, far) = (is - at, p.far * long);
        p.cause = if held { 1.0 } else { p.cause * FELT };
        if p.known > 1 {
            let gets = (at - 2.0 * p.at[0] + p.at[1]).length() / far;
            p.cause = p.cause.max(gets);
            let more = CAUSE * p.cause;
            let fast = (off - p.off[0]).length() / (far * (FAST[p.of] + more).min(MOST_FAST));
            let sharp = (off - 2.0 * p.off[0] + p.off[1]).length() / (far * (SHARP[p.of] + more).min(MOST_SHARP));
            if !held {
                self.most = self.most.max(fast).max(sharp);
            }
            p.goes += ((off - p.off[0]).length() / far - p.goes) * WHILE;
            p.gets += (if held { 1.0 } else { gets } - p.gets) * WHILE;
            self.whips |= !held && p.of == 0 && p.goes > GOES + GETS * p.gets;
        }
        (p.at, p.off) = ([at, p.at[0]], [off, p.off[0]]);
        p.known = (p.known + 1).min(2);
    }
    /// After each step, `step` seconds: whether it was too much, and all of it is to stop where it is.
    pub fn stops(&mut self, step: f32) -> bool {
        let (keeps, led) = STEPS[self.times];
        self.keeps += (keeps - self.keeps) * 0.1;
        self.led += (led - self.led) * 0.1;
        self.wild = (self.wild + (std::mem::take(&mut self.most).min(WILDEST) - 1.0) * step).max(0.0);
        let whips = std::mem::take(&mut self.whips);
        let wild = self.times + 1 < STEPS.len() && (self.wild > LONG || whips);
        if wild {
            self.times += 1;
            self.wild = 0.0;
            self.places.iter_mut().for_each(|p| (p.goes, p.gets) = (0.0, 0.0));
        }
        wild
    }
}
