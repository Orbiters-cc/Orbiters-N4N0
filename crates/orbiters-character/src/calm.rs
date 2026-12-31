//! Keeps a chain of PhysBones from going wild. A chain is solved from its root on and nothing pushes back, so one with many bones,
//! much momentum and little pull or stiffness feeds itself: it whips about for ever, also where nothing moves it. So do some that
//! a collider throws out again with each step.
//!
//! What tells such a chain from one that is only lively: it shakes against its own animation far more than the body gives it reason to,
//! and goes on. It then loses momentum, and if that is not enough it is led back to its animation. It stays so: the same settings would
//! do the same again. A chain this never happens to moves exactly as it would without any of this.
use glam::Vec3;

/// How fast a link turns against its animation, and how sharply that changes, radians a step: more is too much.
const FAST: f32 = 0.1;
const SHARP: f32 = 0.15;
/// How much more of both is fine for what the body does, and what is too much whatever it does.
const CAUSE: f32 = 12.0;
const MOST_FAST: f32 = 0.7;
const MOST_SHARP: f32 = 1.0;
/// What the body did is felt that long: what is left of it after each step.
const FELT: f32 = 0.98;
/// Seconds of twice too much.
const LONG: f32 = 0.8;
/// What is left of its momentum, and how far it is led by its animation, each time it was too much.
const STEPS: [(f32, f32); 6] = [(1.0, 0.0), (0.6, 0.0), (0.3, 0.0), (0.0, 0.0), (0.0, 0.5), (0.0, 1.0)];

#[derive(Clone, Copy, Default)]
struct Link {
    /// The last two steps: where the animation has its end, and how far off its way is from the animation's.
    end: [Vec3; 2],
    off: [Vec3; 2],
    /// How many of those there are.
    known: u8,
    /// How sharply the body moved it lately, in its own lengths.
    cause: f32,
}

#[derive(Clone)]
pub(crate) struct Calm {
    links: Vec<Link>,
    times: usize,
    /// How much the wildest link of this step is too much, and seconds of that: a swing wanders along the chain.
    most: f32,
    wild: f32,
    /// Of its momentum, what is left.
    pub keeps: f32,
    pub led: f32,
}
impl Calm {
    pub fn new(links: usize) -> Self {
        Self { links: vec![Link::default(); links], times: 0, most: 0.0, wild: 0.0, keeps: 1.0, led: 0.0 }
    }
    /// How often it had to be calmed.
    pub fn times(&self) -> usize {
        self.times
    }
    /// It begins elsewhere. What it is like is still known.
    pub fn forget(&mut self) {
        self.links.fill(Link::default());
        (self.most, self.wild) = (0.0, 0.0);
        (self.keeps, self.led) = STEPS[self.times];
    }
    /// The whole space moved.
    pub fn carry(&mut self, by: Vec3) {
        self.links.iter_mut().flat_map(|l| &mut l.end).for_each(|p| *p += by);
    }
    /// One step of link `j`: the animation has it from `start` along `way`, which is `long`, and it lies along `is`. `held`: by a hand,
    /// which may shake the chain as it likes.
    pub fn look(&mut self, j: usize, start: Vec3, way: Vec3, long: f32, is: Vec3, held: bool) {
        let l = &mut self.links[j];
        let (end, off) = (start + way * long, is - way);
        l.cause *= FELT;
        if held {
            l.cause = 1.0;
        }
        if l.known > 1 {
            l.cause = l.cause.max((end - 2.0 * l.end[0] + l.end[1]).length() / long);
            let more = CAUSE * l.cause;
            let (fine_fast, fine_sharp) = ((FAST + more).min(MOST_FAST), (SHARP + more).min(MOST_SHARP));
            let sharp = (off - 2.0 * l.off[0] + l.off[1]).length() / fine_sharp;
            let fast = (off - l.off[0]).length() / fine_fast;
            if !held {
                self.most = self.most.max(sharp).max(fast);
            }
        }
        (l.end, l.off) = ([end, l.end[0]], [off, l.off[0]]);
        l.known = (l.known + 1).min(2);
    }
    /// After each step, `step` seconds: whether it was too much, and all of it is to stop where it is.
    pub fn stops(&mut self, step: f32) -> bool {
        let (keeps, led) = STEPS[self.times];
        self.keeps += (keeps - self.keeps) * 0.1;
        self.led += (led - self.led) * 0.1;
        self.wild = (self.wild + (std::mem::take(&mut self.most).min(2.0) - 1.0) * step).max(0.0);
        let wild = self.times + 1 < STEPS.len() && self.wild > LONG;
        if wild {
            self.times += 1;
            self.wild = 0.0;
        }
        wild
    }
}
