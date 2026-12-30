//! A hand on the character while it does whatever it does: a click is a friendly bump, holding and pulling tugs it along, and it
//! has something to say about both. This stands between an animation's frame and the skeleton: the animation goes on under it
//! and never begins again. Its clock never waits either: rain, smoke and what is held go on with it, and the body comes back to
//! wherever the animation is by then.
//!
//! Three things on top of each other: springs (the body gives way at once and swings back), steps (feet that stand stay where
//! they are, so a body off its place walks back), and reactions ([`react`]), little animations that fade in and out over
//! the part of the body they need.
mod hangs;
mod hit;
pub mod own;
mod react;
pub(crate) mod spring;
mod steps;

pub use hit::{Hit, SPOTS, Spot, hit};
pub use own::{Temper, Touched};

use crate::anim::smooth;
use crate::ctx::Ctx;
use crate::frame::{Frame, Hand, Over, Reach, Root, Space, Upheld};
use crate::gaze::soft_limit;
use crate::physbone::PhysBoneChain;
use crate::pose::{Arm, Face, j};
use crate::rig::{Part, Rig};
use crate::skeleton::Skeleton;
use glam::{Quat, Vec3};
use react::{Does, Moment, REACTIONS, Reaction};
use spring::{Heavy, Push, Spring};
use steps::Steps;

/// What gives way: a place in [`Touch::parts`], how stiff it is and how little it swings.
const HIPS: usize = 0;
const PELVIS: usize = 1;
const TORSO: usize = 2;
const HEAD: usize = 3;
/// Left; the right one is the next.
const ARM: usize = 4;
const HAND: usize = 6;
const PARTS: usize = 8;
const STIFF: [(f32, f32); PARTS] = [(11.0, 0.55), (13.0, 0.5), (13.5, 0.42), (15.5, 0.38), (8.5, 0.32), (8.5, 0.32), (12.0, 0.5), (12.0, 0.5)];

/// The mouse has to go this far with it held for a pull, hip heights.
const PULLS: f32 = 0.035;
/// This much of a pull and its weight is no longer over its feet.
const BALANCE: f32 = 0.17;
/// How far from its place it is led.
const LEAD: f32 = 0.52;

struct Grip {
    hit: Hit,
    /// Where it is held, from the part's own origin and axes, hip heights.
    on: Vec3,
    /// From the held place to the palm.
    palm: Vec3,
    start: Vec3,
    to: Vec3,
    was: Vec3,
    /// How fast the hand goes, hip heights a second.
    speed: Vec3,
    time: f32,
    moved: bool,
    /// The farthest it was pulled.
    most: f32,
}

struct Playing {
    what: &'static Reaction,
    time: f32,
    /// Fading out before its end: since when, and how long that takes.
    left: Option<f32>,
    side: f32,
    arm: Option<usize>,
    free: [bool; 2],
    nth: u32,
    spot: Spot,
    /// One of the animation's own, which knows what it sits on.
    own: bool,
    /// As it was when this began: one reaction is one thing from its beginning to its end.
    leans: bool,
    stands: bool,
}
impl Playing {
    fn moment<'a>(&self, ctx: &'a Ctx, root: Root, palms: [Vec3; 2]) -> Moment<'a> {
        let you = ctx.you().lerp(ctx.pointer, ctx.attention);
        Moment { t: self.time, side: self.side, arm: self.arm, free: self.free, ctx, you, stands: self.stands, leans: self.leans, root, palms, nth: self.nth }
    }
    fn weight(&self) -> f32 {
        let own = smooth(self.time / self.what.comes) * smooth((self.what.len - self.time) / self.what.goes);
        own * self.left.map_or(1.0, |t| 1.0 - smooth(t / 0.36))
    }
    fn over(&self) -> bool {
        self.time >= self.what.len || self.left.is_some_and(|t| t > 0.36)
    }
}

#[derive(Default)]
pub struct Touch {
    parts: [Spring<Vec3>; PARTS],
    pushes: Vec<(usize, Push<Vec3>)>,
    grip: Option<Grip>,
    /// How far it is pulled, stage axes, hip heights: what the hand wants, and what the body has of it.
    pull: Vec3,
    strain: Spring<Vec3>,
    /// The speed it is let go with, on its way into that.
    flung: Option<Push<Vec3>>,
    /// Which part was pulled last: the strain goes back out of the same parts it came in by.
    pulled: Option<Spot>,
    /// A held hand's goal, and how far it has it.
    reach: [(Spring<f32>, Spring<Vec3>); 2],
    /// How the animation has each hand turned (fingers, palm, stage axes) where it has something in it.
    turned: [Option<[Vec3; 2]>; 2],
    /// How much a held hand has its fingers open: nothing in it, or it has just let go of that.
    loose: [Spring<f32>; 2],
    /// How far what it has in its hands is from where the animation has it.
    carried: Spring<Vec3>,
    held: Spring<f32>,
    steps: Steps,
    /// Shoulders, upper arms, forearms and hands, and whether any is still behind.
    arms: [[Heavy; 4]; 2],
    behind: bool,
    /// How far the upper arms are turned about themselves for forearms that are behind, radians ([`Rig::rolls`]).
    rolled: [f32; 2],
    /// Thrown off its feet a moment ago: seconds left of that, and what is still to be told to them.
    stagger: f32,
    thrown: Option<Vec3>,
    since_grip: f32,
    playing: Vec<Playing>,
    /// The next reaction: when, for what.
    next: Option<(f32, Spot, Why, bool)>,
    lately: [&'static str; 5],
    /// The next one is this, for a look at it.
    wish: Option<String>,
    turns_own: u32,
    /// How much of it there was lately: a friendly one is 0 to 2, from 9 it has had enough.
    annoyed: f32,
    seed: u32,
    /// Touches in a row, and since the last one.
    count: u32,
    peace: f32,
    /// The body as nobody touches it.
    plain: Option<Box<hangs::Plain>>,
    /// What floats goes that much further, stage axes.
    lifts: Vec3,
    palms: [Vec3; 2],
    /// Which hands have something floating by them, which is theirs as well.
    minds: [bool; 2],
    /// What the last frame was: whether it could go on its feet, which feet stood, and which hands had nothing in them.
    stands: bool,
    on_feet: Spring<f32>,
    firm: [bool; 2],
    /// How much each of them bears it: a foot that lands takes the weight, it does not have it at once.
    bears: [f32; 2],
    free: [bool; 2],
    /// What holds it up, how much of that is a seat or the like, and how much a shoulder of it leans on something (-1 left, 1
    /// right); where that would go without being kept there.
    rests_on: Upheld,
    sits: Spring<f32>,
    leans: Spring<f32>,
    strays: Vec3,
    kept: Vec3,
    dt: f32,
    /// Where a reaction walks, beside its place, stage axes.
    goes: Vec3,
    /// Hands it props itself up on, and whether it cannot do without them.
    props: [Spring<f32>; 2],
    needs: [bool; 2],
    /// From the hips to the chest as the animation has them, its own axes.
    slants: Vec3,
    awake: bool,
    fresh: bool,
    /// Only small things: it gives way a little where it is touched and does something with its face, stays where it is, and is not pulled.
    small: bool,
}

/// The common reactions that are small: a look, the face, the ears.
const SMALL: [&str; 9] = ["looks-up", "blep", "ear-flicks", "glances", "winks", "wonders", "nuzzles", "chin-up", "tail-away"];

/// Why it reacts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Why {
    Click,
    /// Let go after a pull; after one that made it stagger.
    Pulled,
    Staggered,
    /// After it had turned its back.
    Forgives,
}

/// For whoever wants to see inside.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    pub reaction: &'static str,
    pub weight: f32,
    pub spot: Option<Spot>,
    pub pulls: bool,
    /// How far it is pulled, and led from its place, hip heights.
    pub strain: f32,
    pub off: f32,
    pub annoyed: f32,
}

/// The reaction for having had enough in a lean, before it gets up from there.
const SULKS: &str = "sulks-on-the-wall";

fn sign(k: usize) -> f32 {
    if k == 0 { -1.0 } else { 1.0 }
}
/// Along the character's axes, however it lies.
fn axes(r: &Root) -> Quat {
    r.rot() * Quat::from_rotation_x(r.pitch.to_radians()) * Quat::from_rotation_z(-r.lean.to_radians())
}
fn soft(v: Vec3, most: f32) -> Vec3 {
    let l = v.length();
    if l < 1e-6 { v } else { v * (soft_limit(l, most) / l) }
}
/// The speed that makes a spring swing out by 1.
fn kick(part: usize) -> f32 {
    let (w, z) = STIFF[part];
    let r = (1.0 - z * z).sqrt();
    w * (z / r * (r / z).atan()).exp()
}
/// 0 below nothing, x far above, and no corner between.
fn above(x: f32) -> f32 {
    0.5 * (x + (x * x + 1e-4).sqrt())
}

/// The names of the reactions any animation can have, for a look at each ([`Touch::wish`]).
pub fn common() -> impl Iterator<Item = &'static str> {
    REACTIONS.iter().map(|r| r.id)
}

impl Touch {
    /// Nothing has touched it.
    pub fn forget(&mut self) {
        *self = Self { seed: self.seed, lately: self.lately, turns_own: self.turns_own, count: self.count, peace: self.peace, small: self.small, ..Self::default() };
    }

    /// Whether anything of a touch is still to be seen.
    pub fn awake(&self) -> bool {
        self.awake
    }
    /// The next reaction is the one of that name, if the animation or the common stock has it: to look at one.
    pub fn wish(&mut self, id: &str) {
        self.wish = Some(id.into());
    }
    /// Whether it does only small things about a touch (less motion is wanted), from the next one on.
    pub fn small(&mut self, on: bool) {
        self.small = on;
    }
    /// The next reactions are others.
    pub fn seed(&mut self, seed: u32) {
        self.seed = seed;
    }

    pub fn shown(&self) -> Shown {
        let p = self.playing.iter().max_by(|a, b| a.weight().total_cmp(&b.weight()));
        Shown {
            reaction: p.map_or("", |p| p.what.id),
            weight: p.map_or(0.0, Playing::weight),
            spot: self.grip.as_ref().map(|g| g.hit.spot).or(p.map(|p| p.spot)),
            pulls: self.pulls(),
            strain: self.strain.x.length(),
            off: self.steps.stands().length(),
            annoyed: self.annoyed,
        }
    }

    fn pulls(&self) -> bool {
        self.grip.as_ref().is_some_and(|g| g.moved)
    }

    /// A hand comes down on it: it gives way there at once.
    pub(crate) fn press(&mut self, hit: Hit, frame: &Frame, rig: &Rig, s: &Skeleton) {
        self.fresh |= !self.awake;
        self.awake = true;
        self.count = if self.peace > 5.0 { 1 } else { self.count + 1 };
        self.peace = 0.0;
        let u = rig.unit;
        let (o, q) = rig.part(s, hit.spot.part());
        let palm = hit.spot.side().map_or(Vec3::ZERO, |k| rig.part(s, [Part::HandL, Part::HandR][k]).0 - hit.at);
        self.grip = Some(Grip {
            hit,
            on: q.inverse() * (hit.at - o) / u,
            palm: palm / u,
            start: hit.at / u,
            to: hit.at / u,
            was: hit.at / u,
            speed: Vec3::ZERO,
            time: 0.0,
            moved: false,
            most: 0.0,
        });
        let q = axes(&frame.root).inverse();
        self.bump(&hit, q * hit.way, q * (hit.at - rig.part(s, Part::Hips).0) / u, if self.small { 0.4 } else { 1.0 });
    }

    /// Where the hand is now, metres.
    pub(crate) fn drag(&mut self, to: Vec3, u: f32) {
        if let Some(g) = &mut self.grip {
            g.to = to / u;
            g.moved |= !self.small && !g.hit.low && g.to.distance(g.start) > PULLS;
        }
    }

    /// The hand is off it. `calm`: whether the animation stands about where it is for the next seconds.
    pub(crate) fn let_go(&mut self, calm: impl FnOnce() -> bool) {
        let Some(g) = self.grip.take() else { return };
        self.since_grip = 0.0;
        let spot = g.hit.spot;
        if !g.moved {
            self.annoyed += if self.small { 0.0 } else { 1.0 };
            // (It is about to turn its back: only where that does not get in the animation's way.)
            let turns = self.annoyed >= react::ENOUGH && calm();
            self.next = Some((0.10, spot, Why::Click, turns));
            return;
        }
        // What it was thrown with stays in it.
        let throw = g.speed.clamp_length_max(5.0);
        self.flung = Some(Push::new(0.0, 0.10, throw * 0.35));
        let far = self.strain.x + throw * 0.075;
        let flat = far * Vec3::new(1.0, 0.0, 1.0);
        let staggers = self.stands && flat.length() > 0.21 && throw.length() > 1.3;
        if staggers {
            self.thrown = Some(flat.normalize_or_zero() * (flat.length() * 2.4).clamp(0.55, 1.1));
            self.stagger = 0.62;
            self.annoyed += 0.6;
        }
        self.annoyed += 0.5;
        self.next = Some((if staggers { 0.55 } else { 0.22 }, spot, if staggers { Why::Staggered } else { Why::Pulled }, false));
    }

    fn push(&mut self, part: usize, by: Vec3, wait: f32) {
        self.pushes.push((part, Push::new(wait, 0.10, by * kick(part))));
    }

    /// `v`: which way it is pushed, `r`: where, from the hips; both in its own axes. What is hit goes first, the rest of the body a
    /// moment later, less and less.
    fn bump(&mut self, h: &Hit, v: Vec3, r: Vec3, k: f32) {
        use Spot::*;
        let turn = (r.z * v.x - r.x * v.z) * k;
        let arms = |t: &mut Self, by: f32| {
            t.push(ARM, Vec3::new(v.z * 9.0, v.x * -7.0, 5.0) * by, 0.06);
            t.push(ARM + 1, Vec3::new(v.z * 9.0, v.x * 7.0, 5.0) * by, 0.075);
        };
        if h.low {
            self.push(HIPS, Vec3::new(v.x * 0.022, -0.008, v.z * 0.016) * k, 0.0);
            self.push(PELVIS, Vec3::new(0.0, turn * 14.0, v.x * -4.0 * k), 0.0);
            self.push(TORSO, Vec3::new(v.z * -2.0, 0.0, v.x * -3.0) * k, 0.05);
            return;
        }
        match h.spot {
            Head | Nose | EarL | EarR => {
                self.push(HEAD, Vec3::new((v.z * 9.0 - v.y * 11.0) * k, turn * 22.0, v.x * 11.0 * k), 0.0);
                self.push(TORSO, Vec3::new(v.z * 3.0 - v.y * 2.5, turn * 5.0, v.x * 3.5) * k, 0.05);
                self.push(HIPS, Vec3::new(v.x * 0.012, v.y.min(0.0) * 0.014, v.z * 0.012) * k, 0.09);
                arms(self, 0.3 * k);
            }
            ShoulderL | ShoulderR | Chest | Back => {
                self.push(TORSO, Vec3::new(v.z * 8.0 * k, turn * 52.0, v.x * 7.0 * k), 0.0);
                self.push(PELVIS, Vec3::new(v.z * 1.5, turn * 12.0, v.x * 1.5) * k, 0.045);
                self.push(HIPS, Vec3::new(v.x * 0.030, -0.006, v.z * 0.030) * k, 0.035);
                // The head stays behind and is taken along.
                self.push(HEAD, Vec3::new(v.z * -5.0, turn * -18.0, v.x * -5.0) * k, 0.02);
                arms(self, k);
            }
            ArmL | ArmR | HandL | HandR => {
                let a = h.spot.side().unwrap_or(0);
                let sg = if a == 0 { -1.0 } else { 1.0 };
                self.push(ARM + a, Vec3::new(v.z * 17.0, v.x * sg * 14.0, 7.0) * k, 0.0);
                self.push(HAND + a, v * 0.035 * k, 0.0);
                self.push(TORSO, Vec3::new(v.z * 2.0, turn * 12.0, v.x * 3.0) * k, 0.045);
                self.push(HIPS, v * 0.011 * k, 0.08);
                self.push(HEAD, Vec3::new(0.0, turn * -6.0, v.x * -2.5) * k, 0.03);
            }
            Tail => {
                self.push(PELVIS, Vec3::new(v.z * 4.0, turn * 24.0 + v.x * 5.0 * k, v.x * 3.0), 0.0);
                self.push(HIPS, Vec3::new(v.x * 0.02, 0.0, v.z.abs() * 0.022) * k, 0.02);
                self.push(TORSO, Vec3::new(-3.0, turn * -8.0, 0.0) * k, 0.05);
                self.push(HEAD, Vec3::new(-3.0, 0.0, 0.0) * k, 0.07);
            }
        }
    }

    /// Everything a touch does to this moment of an animation. `s`: the body as it was a frame ago.
    pub(crate) fn step(&mut self, f: &mut Frame, ctx: &Ctx, rig: &Rig, s: &Skeleton, chains: &mut [PhysBoneChain], dt: f32) {
        if !self.awake {
            return;
        }
        self.look_at_frame(f, rig);
        if self.grip.is_none() {
            self.peace += dt;
        }
        self.since_grip += dt;
        self.annoyed = (self.annoyed - dt * 0.16).max(0.0);
        self.stagger -= dt;
        self.pull(rig, s, chains, dt);
        if self.fresh {
            self.on_feet.x = f32::from(self.stands);
            self.leans.x = self.wall();
            self.sits.x = f32::from(self.sits());
            self.fresh = false;
        }
        self.on_feet.toward(f32::from(self.stands), 7.0, 0.95, dt);
        self.leans.toward(self.wall(), 7.0, 1.0, dt);
        self.sits.toward(f32::from(self.sits()), 7.0, 1.0, dt);
        let q = axes(&f.root);
        let before = self.lack(f, rig);
        // The feet, and the ground under it.
        if !self.stands {
            (self.steps.goal, self.steps.turned) = (Vec3::ZERO, 0.0);
        }
        if let Some(by) = self.thrown.take().filter(|_| self.stands) {
            self.steps.knock(ctx, &f.root, by);
        }
        let going = self.steps.step(ctx, &f.root, &mut f.feet, self.firm, if self.pulls() { 0.95 } else { 0.75 }, dt);
        f.root.pos += going.off;
        f.root.yaw += going.turn;
        self.on_its_own(f, going.own);
        let left = 1.0 - smooth((going.off.length() - 0.08) / 0.2).max(smooth((going.turn.abs() - 20.0) / 40.0));
        for k in 0..2 {
            // What it leaned on stays where it is.
            if f.hand_space[k] == Space::Stage {
                f.hands[k].hold *= left;
            }
        }
        // Springs.
        self.pushes.retain_mut(|(part, p)| p.step(dt).map(|v| self.parts[*part].v += v).is_some());
        for (p, (w, z)) in self.parts.iter_mut().zip(STIFF) {
            p.toward(Vec3::ZERO, w, z, dt);
        }
        let of = |k: usize| self.parts[k].x;
        let as_j = |v: Vec3| j(v.x, v.y, v.z);
        let had = f.pose;
        let mut walks = going.pose;
        for (a, free) in [&mut walks.arm_l, &mut walks.arm_r].into_iter().zip(self.free) {
            // What it carries is not swung about.
            *a = *a * if free { 0.8 } else { 0.2 };
        }
        let p = &mut f.pose;
        *p += walks;
        p.hips += soft(of(HIPS), 0.075) * (0.35 + 0.65 * self.on_feet.x.clamp(0.0, 1.0));
        p.pelvis += as_j(soft(of(PELVIS), 12.0));
        *p = p.torso(as_j(soft(of(TORSO), 19.0))).gaze(as_j(soft(of(HEAD), 22.0)));
        for (k, a) in [&mut p.arm_l, &mut p.arm_r].into_iter().enumerate() {
            let v = soft(of(ARM + k), 34.0);
            (a.fwd, a.side, a.elbow) = (a.fwd + v.x, a.side + v.y, (a.elbow + v.z).max(a.elbow.min(0.0)));
            let away = soft(of(HAND + k), 0.06);
            f.hands[k].pos += match f.hand_space[k] {
                Space::Stage => q * away,
                _ => away,
            };
        }
        self.strained(f, q);
        // The shoulder it leans on stays there: the rest of it turns about that.
        let kept = self.leans.x.abs().min(1.0) * (1.0 - going.own) * (1.0 - smooth((self.strain.x.length() - 0.06) / 0.16));
        self.kept = soft(self.strays, 0.12) * kept;
        f.pose.hips -= f.root.rot().inverse() * self.kept;
        // A hand that is somewhere beside the body goes with it.
        let moved = f.pose - had;
        let (hips, bent) = (moved.hips, moved.pelvis + moved.spine + moved.chest + moved.upper_chest * 0.6);
        let up = (rig.body.shoulders - 1.0) * 0.6;
        let along = q * (hips + up * Vec3::new(bent.lean.to_radians().sin(), 0.0, bent.pitch.to_radians().sin()));
        for ((h, space), prop) in f.hands.iter_mut().zip(f.hand_space).zip(&self.props) {
            // (Not one it props itself up on.)
            let along = along * (1.0 - prop.x.clamp(0.0, 1.0));
            match space {
                Space::Stage => h.pos += along + going.off,
                Space::Root => h.pos += f.root.rot().inverse() * along,
                _ => {}
            }
        }
        self.react(f, ctx, dt);
        for k in 0..2 {
            let (hold, at) = (self.reach[k].0.x, self.reach[k].1.x);
            let loose = f32::from(self.turned[k].is_none());
            if hold > 1e-3 {
                self.loose[k].toward(loose, 11.0, 1.0, dt);
                let mut goal = Hand { hold: 1.0, pos: at, ..Hand::default() };
                if let Some([fingers, palm]) = self.turned[k] {
                    // What is in it stays the way it was, and in it.
                    (goal.turn, goal.fingers, goal.palm) = (0.9, fingers, palm);
                }
                f.over.push(Over { hand: k, hold: hold.min(1.0), goal: Reach::To(Space::Stage, goal) });
                let a = if k == 0 { &mut f.pose.arm_l } else { &mut f.pose.arm_r };
                a.fingers = a.fingers.mix(crate::pose::Fingers::RELAXED, hold.min(1.0) * self.loose[k].x.clamp(0.0, 1.0));
            } else {
                self.loose[k] = Spring { x: loose, v: 0.0 };
            }
        }
        // Hips off to a side of standing feet are lower.
        f.pose.hips.y -= (self.lack(f, rig) - before).max(0.0);
        let quiet = self.grip.is_none()
            && !self.behind
            && self.next.is_none()
            && self.playing.is_empty()
            && self.pushes.is_empty()
            && self.flung.is_none()
            && self.annoyed <= 0.0
            && self.steps.still()
            && self.strain.still(1e-4)
            && self.held.still(1e-3)
            && self.reach.iter().all(|r| r.0.still(1e-3))
            && self.parts.iter().enumerate().all(|(k, p)| p.still(if k == HIPS || k >= HAND { 1e-4 } else { 1e-2 }));
        if quiet {
            self.forget();
        }
    }

    /// The arms have weight: however far apart what they are asked for from one frame to the next, they go there. After the frame is
    /// in the skeleton.
    pub(crate) fn weigh(&mut self, rig: &Rig, s: &mut Skeleton, dt: f32) {
        if !self.awake {
            return;
        }
        // (Long arms are as heavy as they are long.)
        let k = 0.85 / rig.body.arm.max(0.4);
        self.behind = false;
        for (side, (joints, bones)) in self.arms.iter_mut().zip(rig.arm_bones()).enumerate() {
            // As far as an elbow folds, or where it is going if that is farther.
            let bend = |s: &Skeleton| match bones {
                [_, Some(upper), Some(fore), Some(hand)] => {
                    let (a, b, c) = (s.world_pos(upper), s.world_pos(fore), s.world_pos(hand));
                    Some((fore, (c - b).cross(b - a), (b - a).angle_between(c - b).to_degrees()))
                }
                _ => None,
            };
            let most_bent = bend(s).map_or(180.0, |b| b.2.max(148.0));
            let mut first = None;
            for ((joint, bone), most) in joints.iter_mut().zip(bones).zip([26.0, 38.0, 54.0, 84.0]) {
                let Some(b) = bone else { continue };
                let (q, off) = joint.follow(s.local_rot[b], most * k, dt);
                if off > 0.0 {
                    s.local_rot[b] = q;
                    first = first.or(Some(b));
                    self.behind |= off > 1e-3;
                }
            }
            if let Some(b) = first {
                s.update_from(b);
            }
            // Each joint behind by its own, an elbow would fold up for a moment: it goes round that, from where it is stopped.
            if first.is_some()
                && let Some((fore, axis, bent)) = bend(s)
            {
                let over = (bent - most_bent).max(0.0);
                let back = over - 6.0 * (1.0 - (-over / 6.0).exp());
                if back > 0.01 && axis.length_squared() > 0.0 {
                    let q = Quat::from_axis_angle(axis.normalize(), back.to_radians()) * s.world_rot[fore];
                    s.set_world_rot(fore, q);
                    s.update_from(fore);
                    joints[2].stopped(s.local_rot[fore], dt);
                }
            }
            // Nor would it always be in front of its upper arm: that turns about itself until it is, which moves nothing else.
            if let [_, Some(upper), Some(fore), _] = bones
                && (first.is_some() || self.rolled[side] != 0.0)
            {
                let round = |x: f32| x - std::f32::consts::TAU * (x / std::f32::consts::TAU).round();
                let want = if first.is_some() { rig.rolls(s, side) } else { 0.0 };
                let rolled = &mut self.rolled[side];
                *rolled = round(*rolled + round(want - *rolled).clamp(-60.0 * dt, 60.0 * dt));
                self.behind |= *rolled != 0.0;
                let kept = s.world_rot[fore];
                rig.roll(s, side, *rolled);
                s.update_from(upper);
                s.set_world_rot(fore, kept);
                s.update_from(fore);
            }
            // (And with the forearm behind and the hand not, or the other way round, no wrist is wrung.)
            if let ([.., Some(hand)], true) = (bones, first.is_some())
                && rig.unwrung(s, side).is_some()
            {
                s.update_from(hand);
            }
        }
    }

    /// How much too far the hips are from the feet that stand, for legs as long as these.
    fn lack(&self, f: &Frame, rig: &Rig) -> f32 {
        // (From 0.984 on a heel rises to help, which is for the animations to say.)
        (0..2)
            .filter(|&k| self.bears[k] > 0.0)
            .map(|k| above(rig.too_high(f, k, 0.974)) * self.bears[k])
            .fold(0.0, f32::max)
    }

    /// What the animation is about at this moment.
    fn look_at_frame(&mut self, f: &Frame, rig: &Rig) {
        self.firm = f.feet.map(|t| t.hold > 0.9 && t.pos.y < 0.012);
        self.bears = f.feet.map(|t| smooth((t.hold - 0.5) / 0.4) * smooth((0.075 - t.pos.y) / 0.07));
        self.stands = stands(f) && matches!(f.held, Upheld::Feet | Upheld::Leans(_));
        self.rests_on = if f.held == Upheld::Feet && !self.stands { Upheld::Sits } else { f.held };
        // (As the animation has it: a hand that is pulled off its cup still has it.)
        let Some(plain) = &self.plain else { return };
        self.free = plain.holds.map(|h| !h);
        let floating = f.light.lamp_color.max_element() + f.props.iter().filter(|p| p.on.is_none()).count() as f32 > 0.01;
        self.minds = [Part::HandL, Part::HandR].map(|h| floating && f.touched.hangs.iter().any(|x| x.by == h && x.how != hangs::How::Own));
        // On the seat, on the ground, on the wall: with nothing in it, that is what it rests on.
        let at = |p| plain.at(rig, p);
        self.slants = f.root.rot().inverse() * (at(Part::UpperChest) - at(Part::Hips));
        for k in 0..2 {
            let there = f.hands[k].hold > 0.8 && matches!(f.hand_space[k], Space::Stage | Space::Root) && !plain.holds[k];
            let palm = at([Part::HandL, Part::HandR][k]);
            let rests = there
                && match self.rests_on {
                    Upheld::Sits => palm.y < at(Part::Hips).y + 0.12,
                    Upheld::Leans(s) => s == k && (palm.x - at([Part::UpperArmL, Part::UpperArmR][k]).x) * sign(k) > -0.03,
                    Upheld::Hangs => true,
                    Upheld::Feet => false,
                };
            self.props[k].toward(f32::from(rests), 8.0, 1.0, self.dt);
            self.needs[k] = rests && self.rests_on == Upheld::Hangs;
        }
        self.turned = [0, 1].map(|k| if !self.free[k] || self.minds[k] { plain.turned(rig, f, k) } else { None });
    }

    /// How the body would be without a hand on it, before this frame is one with it. `gaze`: the head's way so far.
    pub(crate) fn without(&mut self, rig: &Rig, s: &Skeleton, gaze: &crate::gaze::Gaze, f: &Frame, dt: f32) {
        if self.awake {
            self.plain.get_or_insert_with(|| Box::new(hangs::Plain::new(s, gaze))).pose(rig, f, dt);
        }
    }
    /// The body is where it is now: what it carries goes there too, and what a reaction adds comes on top.
    pub(crate) fn hang(&mut self, f: &mut Frame, ctx: &Ctx, rig: &Rig, s: &Skeleton, dt: f32) {
        self.palms = [Part::HandL, Part::HandR].map(|h| rig.part(s, h).0 / rig.unit);
        let Some(plain) = &mut self.plain else { return };
        plain.hang(f, rig, s, self.lifts, dt);
        if let Upheld::Leans(k) = self.rests_on {
            let shoulder = [Part::UpperArmL, Part::UpperArmR][k];
            // (Off its place it is not the lean that moves it.)
            self.strays = (rig.part(s, shoulder).0 / rig.unit - plain.at(rig, shoulder)) * Vec3::new(1.0, 0.0, 0.5) + self.kept;
        }
        for p in &self.playing {
            if let Some(more) = p.what.more {
                more(&p.moment(ctx, f.root, self.palms), p.weight(), f);
            }
        }
    }

    fn pull(&mut self, rig: &Rig, s: &Skeleton, chains: &mut [PhysBoneChain], dt: f32) {
        let u = rig.unit;
        let mut reach = [false; 2];
        let mut link = None;
        if let Some(g) = &mut self.grip {
            g.time += dt;
        }
        let at = |p| rig.part(s, p).0 / u;
        if let Some(g) = self.grip.as_mut().filter(|g| g.moved) {
            self.pulled = Some(g.hit.spot);
            let now = {
                let (o, q) = rig.part(s, g.hit.spot.part());
                o / u + q * g.on
            };
            let limit = |from: Vec3, far: f32| {
                let d = g.to - from;
                d.normalize_or_zero() * (d.length() - far).max(0.0)
            };
            let miss = match g.hit.spot {
                Spot::HandL | Spot::HandR | Spot::ArmL | Spot::ArmR => 'arm: {
                    let k = g.hit.spot.side().unwrap_or(0);
                    let shoulder = at([Part::UpperArmL, Part::UpperArmR][k]);
                    if self.free[k] || self.plain.is_some() {
                        reach[k] = true;
                        let to = g.to + g.palm;
                        let had = self.reach[k].0.x;
                        // (Taken from where the hand is.)
                        const HANDS: [Part; 2] = [Part::HandL, Part::HandR];
                        if had < 0.01 {
                            self.reach[k].1 = Spring { x: at(HANDS[k]), v: Vec3::ZERO };
                        }
                        let arm = rig.body.arm;
                        if let Some(plain) = self.plain.as_ref().filter(|_| !self.free[k]) {
                            // What is in it lets it go only so far; and the other hand on that comes along, as far as both arms go.
                            let hand = |k: usize| plain.at(rig, HANDS[k]) + self.steps.stands();
                            let mut by = soft(to - hand(k), 0.26);
                            let both = [k, if plain.together { 1 - k } else { k }];
                            for h in [both, both, both, both].into_iter().flatten() {
                                let shoulder = [Part::UpperArmL, Part::UpperArmR][h];
                                let way = hand(h) + by - at(shoulder);
                                // (Nor nearer to the shoulder than an elbow bends, unless the animation has it there.)
                                let least = plain.at(rig, HANDS[h]).distance(plain.at(rig, shoulder)).min(arm * 0.46);
                                by += way.normalize_or_zero() * ((least - way.length()).max(0.0) - (way.length() - arm * 0.93).max(0.0));
                            }
                            if had < 0.01 {
                                self.carried = Spring { x: at(HANDS[k]) - hand(k), v: Vec3::ZERO };
                            }
                            self.carried.toward(by, 17.0, 0.95, dt);
                            for h in both {
                                reach[h] = true;
                                self.reach[h].1 = Spring { x: hand(h) + self.carried.x, v: self.carried.v };
                            }
                            let more = g.to + g.palm - hand(k) - by;
                            break 'arm more * 0.85;
                        }
                        let goal = &mut self.reach[k].1;
                        // (No arm is torn straight: the last of it goes slowly.)
                        let way = to - shoulder;
                        let far = way.length();
                        let kept = if far < arm * 0.8 { far } else { arm * (0.97 - 0.17 * (-(far / arm - 0.8) / 0.17).exp()) };
                        goal.toward(shoulder + way.normalize_or_zero() * kept, 17.0, 0.95, dt);
                        goal.v = goal.v.clamp_length_max(6.0);
                        let arm = rig.body.arm * 0.90;
                        let d = to - shoulder;
                        // Some of it goes to the shoulder from the start.
                        d.normalize_or_zero() * (above(d.length() - arm) + 0.10 * (d.length() - arm * 0.7).max(0.0))
                    } else {
                        g.to - now
                    }
                }
                Spot::EarL | Spot::EarR | Spot::Head if g.hit.link.is_some() => {
                    link = g.hit.link;
                    limit(now, 0.07)
                }
                Spot::Tail => {
                    link = g.hit.link;
                    limit(at(Part::TailBase), rig.body.tail.min(1.2) * 0.62)
                }
                _ => {
                    link = g.hit.link;
                    g.to - now
                }
            };
            // What is not followed yet is pulled at more; what it gives stays within what a body has.
            self.pull += (miss * 5.0 - self.pull * 0.8) * dt.min(0.05);
            self.pull = soft(self.pull, 0.62);
            g.most = g.most.max(self.pull.length());
            // Past its balance it goes along.
            let flat = self.pull * Vec3::new(1.0, 0.0, 1.0);
            if self.stands && flat.length() > BALANCE {
                let mut to = self.steps.stands() + flat.normalize_or_zero() * (flat.length() * 0.8).min(0.30);
                if self.wall() != 0.0 {
                    // Not through what it leans on.
                    to.x -= self.wall() * (to.x * self.wall()).max(0.0);
                }
                self.steps.goal = to.clamp_length_max(LEAD);
            }
        } else {
            self.pull = Vec3::ZERO;
            // Its place has it back when it has found its feet.
            if self.since_grip > 0.45 {
                self.steps.goal = self.goes;
            }
        }
        if let Some(g) = &mut self.grip {
            if dt > 0.0 {
                g.speed += ((g.to - g.was) / dt - g.speed) * (1.0 - (-dt * 22.0).exp());
                g.was = g.to;
            }
        }
        let pulls = self.pulls();
        if let Some(p) = &mut self.flung {
            match p.step(dt) {
                Some(v) => self.strain.v += v,
                None => self.flung = None,
            }
        }
        if pulls { self.strain.toward(self.pull, 15.0, 0.92, dt) } else { self.strain.toward(Vec3::ZERO, 8.5, 0.42, dt) }
        self.held.toward(f32::from(pulls), 9.0, 0.95, dt);
        for (r, on) in self.reach.iter_mut().zip(reach) {
            r.0.toward(f32::from(on), if on { 17.0 } else { 10.0 }, 0.999, dt);
            if !on {
                // Let go it flies on a little.
                r.1.x += r.1.v * dt;
                r.1.v *= (-dt * 7.0).exp();
                if r.0.x < 1e-3 {
                    r.0 = Spring::default();
                }
            }
        }
        for (i, c) in chains.iter_mut().enumerate() {
            let mine = link.filter(|l| l.0 == i);
            c.grab(mine.map(|(_, b)| (b, self.grip.as_ref().map_or(Vec3::ZERO, |g| g.to) * u)));
        }
    }

    /// Which way what it leans on is: -1 or 1 along the stage, 0 for none.
    fn wall(&self) -> f32 {
        if let Upheld::Leans(k) = self.rests_on { sign(k) } else { 0.0 }
    }
    /// Whether something is under it that stays there.
    fn sits(&self) -> bool {
        matches!(self.rests_on, Upheld::Sits | Upheld::Hangs)
    }
    /// Away from its place it stands as one stands anywhere, `own` of the way: what held it does not any more.
    fn on_its_own(&self, f: &mut Frame, own: f32) {
        if own <= 0.0 {
            return;
        }
        let kept = 1.0 - own;
        f.root.lean *= kept;
        f.root.pitch *= kept;
        let p = &mut f.pose;
        p.hips *= Vec3::new(kept, 1.0 - 0.7 * own, kept);
        let k = own * self.leans.x.abs().min(1.0);
        if k > 0.0 {
            let up = crate::anim::stand::relaxed();
            for (a, b) in [
                (&mut p.pelvis, up.pelvis),
                (&mut p.spine, up.spine),
                (&mut p.chest, up.chest),
                (&mut p.upper_chest, up.upper_chest),
                (&mut p.neck, up.neck),
                (&mut p.head, up.head),
            ] {
                *a = a.mix(b, k);
            }
            (p.arm_l, p.arm_r) = (p.arm_l.mix(up.arm_l, k), p.arm_r.mix(up.arm_r, k));
        }
    }

    /// The body goes after what is held: near parts bend first, then the hips go, then the feet.
    fn strained(&mut self, f: &mut Frame, q: Quat) {
        let mut v = self.strain.x;
        // (Nothing at all of nothing: what leans stays put.)
        let into = (v.x * self.leans.x.signum()).max(0.0);
        v.x -= self.leans.x * into * into / (into + 0.01);
        let v = q.inverse() * v;
        if v.length() < 1e-5 {
            return;
        }
        use Spot::*;
        let spot = self.pulled.unwrap_or(Chest);
        let deg = |x: f32, lever: f32, most: f32| soft_limit((x / lever).atan().to_degrees(), most);
        let p = &mut f.pose;
        let flat = Vec3::new(v.x, 0.0, v.z);
        let (hips, torso, turn) = match spot {
            Tail => (0.60, -0.15, 0.0),
            Head | Nose | EarL | EarR => (0.26, 0.55, 0.0),
            Chest | Back => (0.36, 0.75, 0.0),
            _ => (0.34, 0.62, 1.0),
        };
        // (Sitting or lying it stays on what is under it.)
        let feet = self.on_feet.x.clamp(0.0, 1.0);
        p.hips += soft(flat * hips, 0.115) * (0.22 + 0.78 * feet);
        // Down it goes into its knees, up on its toes a little.
        p.hips.y += soft_limit(v.y * 0.42, if v.y < 0.0 { 0.13 } else { 0.012 }) * feet;
        let down = (-v.y).max(0.0);
        let bend = j(deg(v.z, 0.5, 24.0) + deg(down, 0.6, 17.0) * smooth((v.z + 0.14) / 0.14), 0.0, deg(v.x, 0.5, 21.0)) * torso;
        p.pelvis += bend * 0.25;
        *p = p.torso(bend * 0.85);
        if turn > 0.0 {
            let sg = if spot.side() == Some(0) { -1.0 } else { 1.0 };
            // The held side goes ahead or back.
            let yaw = -sg * deg(v.z + v.x * sg * 0.25, 0.42, 26.0);
            p.pelvis.yaw += yaw * 0.3;
            *p = p.torso(j(0.0, yaw * 0.7, 0.0));
            let a = if sg < 0.0 { &mut p.arm_l } else { &mut p.arm_r };
            a.reach += soft_limit(v.z * 60.0, 14.0);
            a.shrug += soft_limit(v.y * 60.0, 12.0);
            // The other arm keeps the balance.
            let o = if sg < 0.0 { &mut p.arm_r } else { &mut p.arm_l };
            o.side += soft_limit(flat.length() * 70.0, 24.0);
            o.elbow += soft_limit(flat.length() * 40.0, 14.0);
        }
        match spot {
            Head | Nose | EarL | EarR => {
                *p = p.gaze(j(deg(v.z, 0.34, 26.0) + deg(-v.y, 0.4, 20.0), 0.0, deg(v.x, 0.34, 26.0)));
            }
            Tail => {
                p.pelvis += j(soft_limit(-v.y * 40.0 - v.z * 20.0, 12.0), soft_limit(-v.x * 60.0, 16.0), 0.0);
                *p = p.torso(j(soft_limit(-v.z * 45.0, 14.0), 0.0, soft_limit(-v.x * 40.0, 12.0)));
            }
            _ => *p = p.gaze(j(0.0, 0.0, soft_limit(v.x * -22.0, 9.0))),
        }
    }

    fn arm_for(&self, r: &Reaction, spot: Spot) -> Option<Option<usize>> {
        use react::Arms;
        let mine = spot.side();
        let free = |k: usize| self.free[k] && !self.minds[k] && !self.needs[k];
        let pick = |want: Option<usize>| match want {
            Some(k) => free(k).then_some(k),
            None => {
                let k = usize::from(self.seed & 1 == 1);
                if free(k) { Some(k) } else { free(1 - k).then_some(1 - k) }
            }
        };
        match r.arms {
            Arms::None => Some(None),
            Arms::Any => pick(None).map(Some),
            Arms::Same => pick(mine).map(Some),
            Arms::Other => pick(mine.map(|k| 1 - k)).map(Some),
            Arms::Both => (free(0) && free(1)).then_some(Some(0)),
            Arms::Left | Arms::Busy => Some(Some(0)),
            Arms::Right => Some(Some(1)),
        }
    }

    fn choose(&mut self, spot: Spot, why: Why, turns: bool, touched: &Touched) -> Option<&'static Reaction> {
        if let Some(id) = self.wish.take()
            && let Some(r) = touched.reactions.iter().chain(REACTIONS).find(|r| r.id == id)
        {
            // (Not one it could not do now.)
            return self.arm_for(r, spot).is_some().then_some(r);
        }
        if self.small {
            self.seed = self.seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let all: Vec<_> = REACTIONS.iter().filter(|r| SMALL.contains(&r.id) && !self.lately[..3].contains(&r.id)).collect();
            // One for just there before one for elsewhere.
            let there: Vec<_> = all.iter().copied().filter(|r| r.spots.contains(&spot)).collect();
            let all = if there.is_empty() { all } else { there };
            return all.get((self.seed >> 8) as usize % all.len().max(1)).copied();
        }
        let mood = match why {
            Why::Pulled => react::Mood::Pulled,
            Why::Staggered => react::Mood::Staggered,
            Why::Forgives => react::Mood::Forgives,
            Why::Click if self.annoyed >= react::ENOUGH => react::Mood::Enough,
            Why::Click if self.annoyed >= 6.4 => react::Mood::Shoos,
            Why::Click if self.annoyed >= 3.6 => react::Mood::Looks,
            Why::Click => react::Mood::Friendly,
        };
        self.seed = self.seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        self.turns_own = if self.turns_own >= 2 { 0 } else { self.turns_own + 1 };
        let ok = |r: &Reaction| {
            (r.spots.is_empty() || r.spots.contains(&spot)) && (!r.stands || self.stands) && (!r.turns || turns && (self.wall() == 0.0 || self.lately[0] == SULKS)) && (!r.leans || self.wall() != 0.0) && (r.nth[0]..=r.nth[1]).contains(&self.count) && self.arm_for(r, spot).is_some()
        };
        // Not one of the last ones; where that leaves nothing, not the last one.
        // The animation's own come two times out of three, and first of all; the rest are the common ones that are like it.
        let own = |r: &Reaction| match mood {
            react::Mood::Friendly | react::Mood::Looks | react::Mood::Shoos => r.mood == react::Mood::Friendly || r.mood == mood,
            react::Mood::Pulled | react::Mood::Staggered => matches!(r.mood, react::Mood::Pulled | react::Mood::Staggered),
            _ => false,
        };
        if self.turns_own > 0 {
            let all: Vec<&'static Reaction> = touched.reactions.iter().filter(|r| own(r) && ok(r) && !self.lately[..2].contains(&r.id)).collect();
            // (One for just this touch in a row before those for any.)
            let first = all.iter().any(|r| r.nth[0] > 1);
            let all: Vec<_> = all.into_iter().filter(|r| !first || r.nth[0] > 1).collect();
            if let Some(r) = all.get((self.seed >> 8) as usize % all.len().max(1)) {
                return Some(r);
            }
        }
        for kept in [5, 3, 1, 0] {
            let suits = |r: &Reaction| kept == 0 || touched.temper.suits(r.id);
            let all: Vec<&'static Reaction> = REACTIONS.iter().filter(|r| r.mood == mood && ok(r) && suits(r) && !self.lately[..kept].contains(&r.id)).collect();
            if let Some(r) = all.iter().find(|r| r.turns || r.leans).or_else(|| all.get((self.seed >> 8) as usize % all.len().max(1))) {
                return Some(r);
            }
        }
        None
    }

    fn react(&mut self, f: &mut Frame, ctx: &Ctx, dt: f32) {
        let steady = self.playing.last().is_some_and(|p| p.what.turns && p.left.is_none());
        if let Some((wait, spot, why, turns)) = &mut self.next {
            *wait -= dt;
            let (ready, spot, why, turns) = (*wait <= 0.0, *spot, *why, *turns);
            // One that has just begun is seen first.
            let fresh = self.playing.last().is_some_and(|p| p.left.is_none() && p.time < p.what.comes + 0.35);
            if ready {
                self.next = None;
                if !steady && !(fresh && why == Why::Click) && self.grip.as_ref().is_none_or(|g| !g.moved) {
                    if let Some(what) = self.choose(spot, why, turns, &f.touched) {
                        self.playing.iter_mut().filter(|p| p.left.is_none()).for_each(|p| p.left = Some(0.0));
                        self.lately.rotate_right(1);
                        self.lately[0] = what.id;
                        let arm = self.arm_for(what, spot).flatten();
                        let leans = self.wall() != 0.0;
                        let own = !what.shared && f.touched.reactions.iter().any(|r| r.id == what.id);
                        let side = spot.side().or(arm).map_or(if self.seed & 2 == 0 { -1.0 } else { 1.0 }, sign);
                        // (Away from you is toward the wall.)
                        let side = if leans && !own && matches!(what.mood, react::Mood::Looks | react::Mood::Shoos | react::Mood::Enough) { -self.wall() } else { side };
                        let free = [0, 1].map(|k| self.free[k] && !self.needs[k]);
                        self.playing.push(Playing { what, time: 0.0, left: None, side, arm, free, nth: self.count, spot, own, leans, stands: self.stands });
                    }
                }
            }
        }
        // Pulled at, it has other things to think of.
        if self.pulls() {
            self.playing.iter_mut().filter(|p| p.left.is_none()).for_each(|p| p.left = Some(0.0));
        }
        let (mut turned, mut goes) = (0.0, Vec3::ZERO);
        let root = Root { yaw: f.root.yaw - self.steps.turns(), ..f.root };
        let mut forgives = false;
        let mut lifts = Vec3::ZERO;
        for p in &mut self.playing {
            p.time += dt;
            if let Some(t) = &mut p.left {
                *t += dt;
            }
            if p.what.turns && !self.stands && p.left.is_none() {
                p.left = Some(0.0);
            }
            let m = p.moment(ctx, f.root, self.palms);
            let mut does = (p.what.make)(&m);
            if p.left.is_none() {
                (turned, goes) = (does.turned, root.rot() * does.goes);
            }
            let sits = self.sits.x.clamp(0.0, 1.0);
            if !p.own && sits > 0.0 {
                // What is under it stays under it: it bends above that.
                let stood = does.add * (1.0 - sits);
                let was = does.add.pelvis;
                does.add.hips *= Vec3::new(0.12, 0.0, 0.12);
                does.add.pelvis = was * 0.25;
                does = does.torso(was * 0.6);
                // A hand it was propped up on is away, or one is to be seen that would point at the ground: it sits up.
                let v = self.slants;
                let bowed = smooth((v.z.atan2(v.y.max(0.05)).to_degrees() - 12.0) / 14.0);
                let taken = (0..2).map(|k| does.arm_k[k] * self.props[k].x.clamp(0.0, 1.0).max(bowed)).fold(0.0, f32::max);
                if taken > 0.0 && v.y > 0.05 {
                    let off = |x: f32| soft_limit((x / v.y).atan().to_degrees(), 46.0) * -0.8 * taken;
                    let up = j(off(v.z), 0.0, off(v.x));
                    does = does.torso(up).gaze(up * -0.6);
                }
                does.add = does.add * sits + stood;
            }
            if !p.own {
                // With its chin in its hands it does what can be done without taking it out of them.
                let rests = (0..2).map(|k| if f.hand_space[k] == Space::Head && self.free[k] { f.hands[k].hold * (1.0 - does.arm_k[k]) } else { 0.0 });
                let k = 1.0 - 0.65 * rests.sum::<f32>().min(1.0);
                let a = &mut does.add;
                for j in [&mut a.neck, &mut a.head, &mut a.spine, &mut a.chest, &mut a.upper_chest, &mut a.pelvis] {
                    *j = *j * k;
                }
                does.head *= k * k;
            }
            put(f, &does, p.weight(), self.bears, p.free);
            lifts += f.root.rot() * does.lifts * p.weight();
            forgives |= p.what.turns && p.left.is_none() && p.over();
        }
        self.steps.turned = turned;
        self.goes = goes;
        self.lifts = lifts;
        if forgives {
            self.annoyed = 0.5;
            self.next = Some((0.0, Spot::Head, Why::Forgives, false));
        }
        self.playing.retain(|p| !p.over());
        // While it is held: it sees what holds it.
        let k = self.held.x.clamp(0.0, 1.0);
        if k > 1e-3 {
            let far = smooth(self.strain.x.length() / 0.3);
            let does = Does {
                look: Some(ctx.near.lerp(ctx.you(), 0.3)),
                look_k: 0.85,
                head: 0.55,
                face: Face { wide: 0.25 + 0.35 * far, brow_up_l: 0.55, brow_up_r: 0.35, jaw: 0.10 + 0.14 * far, ear_back_l: 0.25 * far, ear_back_r: 0.25 * far, ..Face::default() }.smile(0.25 * (1.0 - far)),
                face_k: 0.9,
                ..Does::default()
            };
            put(f, &does, k, self.bears, [true; 2]);
        }
    }
}

/// A hit on a place of it, from where the viewer is (its back from behind), without a mouse.
pub fn aim(rig: &Rig, s: &Skeleton, chains: &[PhysBoneChain], spot: Spot) -> Hit {
    use Spot::*;
    let (u, b) = (rig.unit, &rig.body);
    let (o, q) = rig.part(s, spot.part());
    let sg = if spot.side() == Some(0) { -1.0 } else { 1.0 };
    let (on, way) = match spot {
        Head => (Vec3::new(0.02, b.head_up * 0.85, b.head_side * 0.7), Vec3::new(-0.1, -0.7, -0.7)),
        Nose => (Vec3::new(0.0, b.nose_up, b.head_front), -Vec3::Z),
        EarL | EarR => (Vec3::new(sg * b.head_side, b.head_up * 0.9, 0.0), Vec3::new(-sg * 0.7, -0.3, -0.6)),
        ShoulderL | ShoulderR => (Vec3::new(sg * b.shoulder_half * 1.1, b.shoulders_up, 0.05), Vec3::new(-sg * 0.7, -0.2, -0.7)),
        Chest => (Vec3::new(0.03, 0.02, b.chest_front * 0.9), -Vec3::Z),
        Back => (Vec3::new(-0.03, 0.02, -b.chest_front * 0.7), Vec3::Z),
        ArmL | ArmR | HandL | HandR => (Vec3::new(0.0, 0.0, 0.04), Vec3::new(-sg * 0.4, 0.0, -0.9)),
        Tail => (Vec3::ZERO, Vec3::new(0.3, 0.0, -0.9)),
    };
    let mut at = o + q * on * u;
    let mut link = None;
    let mut depth = 0.0;
    if matches!(spot, Tail | EarL | EarR) {
        // The end of the bone that is farthest out on that thing.
        for (i, c) in chains.iter().enumerate().filter(|(_, c)| c.grabbable()) {
            for (bone, _, _, to) in c.bones(s) {
                let far = to.distance(o);
                let mine = if spot == Tail { rig.tails.iter().any(|t| s.under(bone, t[0])) } else { rig.ear_tips()[spot.side().unwrap_or(0)].is_some_and(|e| s.under(e, bone) || s.under(bone, e)) && s.under(bone, rig.head_bone()) };
                if mine && far > depth {
                    (at, link, depth) = (to, Some((i, bone)), far);
                }
            }
        }
    }
    Hit { spot, at, way: (q * way).normalize(), depth, low: false, link }
}

/// On its own two feet, somewhere it can take a step from.
pub(crate) fn stands(f: &Frame) -> bool {
    let r = &f.root;
    let near = |t: &crate::frame::Foot| ((t.pos - r.pos) * Vec3::new(1.0, 0.0, 1.0)).length() < 0.42;
    f.feet.iter().all(|t| t.hold > 0.9 && near(t))
        && r.pitch.abs() < 20.0
        && r.lean.abs() < 20.0
        && r.pos.y.abs() < 0.03
        && f.pose.hips.y > -0.22
        && r.size > -0.2
        && f.skin.opacity > 0.5
}

/// A reaction over a frame, `w` of it.
fn put(f: &mut Frame, d: &Does, w: f32, bears: [f32; 2], free: [bool; 2]) {
    if w <= 0.0 {
        return;
    }
    f.pose += d.add * w;
    for k in 0..2 {
        let share = d.arm_k[k] * w;
        if share > 0.0 {
            let a: &mut Arm = if k == 0 { &mut f.pose.arm_l } else { &mut f.pose.arm_r };
            if free[k] {
                a.fingers = a.fingers.mix(d.arms[k].fingers, share);
            }
            f.over.push(Over { hand: k, hold: share, goal: d.hands[k].map_or(Reach::Like(d.arms[k]), |(space, h)| Reach::To(space, h)) });
        }
        if d.nudge[k] != Vec3::ZERO {
            let by = d.nudge[k] * w;
            f.hands[k].pos += if f.hand_space[k] == Space::Stage { f.root.rot() * by } else { by };
        }
        f.feet[k].roll += d.toes[k] * w * bears[k];
    }
    let lids = (f.face.blink_l, f.face.blink_r);
    f.face = f.face.mix(d.face, d.face_k * w);
    // It blinks when it blinks.
    let open = 1.0 - 0.6 * d.face_k * w;
    (f.face.blink_l, f.face.blink_r) = (f.face.blink_l.max(lids.0 * open), f.face.blink_r.max(lids.1 * open));
    if let Some(at) = d.look {
        let k = d.look_k * w;
        f.look.at = f.look.at.lerp(at, k);
        f.look.eyes += (1.0 - f.look.eyes) * k;
        f.look.head += (d.head - f.look.head) * k;
        f.look.body += (0.0 - f.look.body) * k;
        f.look.cross += (d.cross - f.look.cross) * k;
    }
}
