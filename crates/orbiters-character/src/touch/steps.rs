//! Its feet when it is pulled off its place, pushed, or turns its back: it goes there and home on foot, as it walks anywhere
//! ([`Walker`]). It walks beside the animation: the animation's own feet stay as they are, moved by what is said here.
use super::spring::{Drawn, Push, Spring};
use crate::anim::{Ease, smooth};
use crate::ctx::Ctx;
use crate::frame::{Foot, Root};
use crate::gait::{Goal, Walker};
use crate::pose::Pose;
use glam::{Quat, Vec3};

/// Pose left over when a walk ends early fades within this.
const FADES: f32 = 0.35;

/// A walk, from where the animation stood when it began.
#[derive(Clone, Debug)]
struct Walk {
    walker: Walker,
    /// The way the animation stood.
    turn: Quat,
    /// Where the feet are when it stands in its place.
    rest: [Foot; 2],
    /// Beside where the walker has each foot: a step that ends near its place ends in it.
    by: [(Vec3, f32); 2],
    /// The step a foot is on, where that began and ends, and how much it is one home.
    on: [Option<(u32, (Vec3, f32, f32), (Vec3, f32, f32), Spring<f32>)>; 2],
    /// How much each stands as it stands anywhere, and not in the animation's own stance (crossed, wide, on its toes).
    plain: [f32; 2],
    /// The body has its share of `by` later than the feet: it is heavier.
    share: (Spring<Vec3>, Spring<f32>),
    /// Feet have weight: where each is beside its place, and how it is turned (heel, yaw).
    drawn: [[Drawn; 2]; 2],
    pose: Pose,
}

#[derive(Clone, Debug, Default)]
pub struct Steps {
    /// Where the feet are beside the animation's: along the ground, and turned.
    off: [(Vec3, f32); 2],
    /// How long the animation has each in the air.
    air: [f32; 2],
    /// Where it would stand, stage axes, and how it would be turned.
    pub goal: Vec3,
    pub turned: f32,
    walk: Option<Box<Walk>>,
    /// The body beside where the walk has it.
    body: Spring<Vec3>,
    turn: Spring<f32>,
    /// What it was thrown with and has not got yet.
    push: Option<(Vec3, Push<f32>)>,
    left: Option<(Pose, f32)>,
    at: Vec3,
    yaw: f32,
    /// How much of it is on its own feet somewhere else, 0 to 1, and not as the animation has it.
    own: Spring<f32>,
}

/// What the steps do to the body at this moment.
#[derive(Clone, Copy, Debug, Default)]
pub struct Going {
    /// The body beside the animation's place, and turned.
    pub off: Vec3,
    pub turn: f32,
    pub pose: Pose,
    /// How much it stands on its own there, out of the animation's stance: 0 to 1.
    pub own: f32,
}

const FLAT: Vec3 = Vec3::new(1.0, 0.0, 1.0);

impl Steps {
    pub fn still(&self) -> bool {
        self.walk.is_none() && self.left.is_none() && self.home() && self.body.still(1e-4) && self.turn.still(1e-2) && self.own.still(1e-3)
    }
    fn home(&self) -> bool {
        self.off.iter().all(|o| o.0.length() < 1e-3 && o.1.abs() < 0.1)
    }
    /// Where it is now beside its place.
    pub fn stands(&self) -> Vec3 {
        self.at
    }

    /// How far it is turned beside the way the animation has it.
    pub fn turns(&self) -> f32 {
        self.yaw
    }

    fn begins(&mut self, ctx: &Ctx, root: &Root) -> &mut Walk {
        self.walk.get_or_insert_with(|| {
            let at = Root::default();
            Box::new(Walk {
                walker: Walker::new(ctx, at),
                turn: Quat::from_rotation_y(root.yaw.to_radians()),
                rest: ctx.feet(&at, 1.0, 8.0),
                by: [(Vec3::ZERO, 0.0); 2],
                on: [None; 2],
                plain: [0.0; 2],
                share: Default::default(),
                drawn: Default::default(),
                pose: Pose::default(),
            })
        })
    }

    /// Thrown that way, hip heights a second, stage axes: it catches itself and comes back.
    pub fn knock(&mut self, ctx: &Ctx, root: &Root, speed: Vec3) {
        let turn = self.begins(ctx, root).turn;
        self.push = Some((turn.inverse() * speed, Push::new(0.0, 0.12, 1.0)));
    }

    /// Goes on by `dt`, `speed` at most. `firm`: which of the animation's feet stand on the ground now.
    pub fn step(&mut self, ctx: &Ctx, root: &Root, feet: &mut [Foot; 2], firm: [bool; 2], speed: f32, dt: f32) -> Going {
        if self.goal.length() > 0.02 || self.turned.abs() > 1.0 {
            self.begins(ctx, root);
        }
        let comes_home = self.goal == Vec3::ZERO && self.turned == 0.0;
        let (mut off, mut turn, mut pose) = (Vec3::ZERO, 0.0, Pose::default());
        let mut lands = false;
        let mut own = 0.0;
        if let Some(w) = &mut self.walk {
            let back = w.turn.inverse();
            // Crossed, the one in front has to go first.
            let at = [0, 1].map(|k| back * (feet[k].pos - root.pos));
            let crossed = w.walker.is_idle() && firm[0] && firm[1] && at[1].x - at[0].x < 0.4 * (w.rest[1].pos.x - w.rest[0].pos.x);
            w.walker.rather = crossed.then(|| usize::from(at[1].z > at[0].z));
            // Let go in the middle of a step, a foot may stand beside its place, and nothing calls it from there: it takes another step.
            let settled = comes_home && w.walker.is_idle() && firm[0] && firm[1] && self.push.is_none();
            let left = |k: &usize| w.plain[*k] > 0.02 || self.off[*k].0.length() > 2e-3 || self.off[*k].1.abs() > 0.5;
            w.walker.again = [0, 1].into_iter().filter(|_| settled).find(left);
            if let Some((by, p)) = &mut self.push {
                match p.step(dt) {
                    Some(share) => w.walker.pushed(*by, share),
                    None => self.push = None,
                }
            }
            let walked = w.walker.go(ctx, dt, &Goal::to(back * self.goal).speed(speed).keeping(self.turned));
            let mut home = [(Vec3::ZERO, 0.0); 2];
            for k in 0..2 {
                let (is, rest) = (&walked.feet[k], &w.rest[k]);
                let d = ((is.pos - rest.pos) * FLAT, is.yaw - rest.yaw);
                let step = w.walker.on_its_way(k);
                // From the animation's stance to a plain one.
                let had = back * ((feet[k].pos - root.pos) * FLAT);
                // (Once round is the way it stood.)
                let toes = (feet[k].yaw - root.yaw + 180.0).rem_euclid(360.0) - 180.0;
                let plain = ((rest.pos - had) * FLAT, rest.yaw - toes);
                if let Some((count, to, x)) = step {
                    let by = w.by[k];
                    let began = w.on[k].filter(|o| o.0 == count).map_or((by.0, by.1, w.plain[k]), |o| o.1);
                    let miss = ((rest.pos - to.pos) * FLAT, rest.yaw - to.yaw);
                    let near = if comes_home { 1.0 - smooth(miss.0.length() / 0.055 + miss.1.abs() / 17.0 - 2.0) } else { 0.0 };
                    // (Told to go home in the middle of a step it changes its mind no faster than a leg does.)
                    let mut mind = w.on[k].filter(|o| o.0 == count).map_or(Spring { x: near, v: 0.0 }, |o| o.3);
                    // (And no more when it is about to land: it would come down sliding. Another step takes it home from there.)
                    let still = 1.0 - smooth((x - 0.45) / 0.35);
                    mind.toward(mind.x + (near - mind.x) * still, 16.0, 1.0, dt);
                    let mut ends = (plain.0.lerp(miss.0, mind.x), plain.1 + (miss.1 - plain.1) * mind.x, 1.0 - mind.x);
                    // (The animation may walk off in the meantime: where the foot comes down is settled before it does.)
                    if let Some((_, _, was, _)) = w.on[k].filter(|o| o.0 == count) {
                        ends = (was.0.lerp(ends.0, still), was.1 + (ends.1 - was.1) * still, was.2 + (ends.2 - was.2) * still);
                    }
                    w.on[k] = Some((count, began, ends, mind));
                    let x = smooth(x);
                    w.by[k] = (began.0.lerp(ends.0, x), began.1 + (ends.1 - began.1) * x);
                    w.plain[k] = began.2 + (ends.2 - began.2) * x;
                    lands = true;
                } else if let Some((_, _, ends, _)) = w.on[k].take() {
                    (w.by[k], w.plain[k]) = ((ends.0, ends.1), ends.2);
                }
                if firm[k] || step.is_some() {
                    self.air[k] = 0.0;
                } else {
                    // In the air by the animation it comes back unseen.
                    self.air[k] += dt;
                    let kept = (-dt * 9.0 * smooth(self.air[k] / 0.25)).exp();
                    w.by[k] = ((d.0 + w.by[k].0) * kept - d.0, (d.1 + w.by[k].1) * kept - d.1);
                    w.plain[k] *= kept;
                }
                let [at, turned] = &mut w.drawn[k];
                let at = at.follow(w.turn * (d.0 + w.by[k].0) + Vec3::Y * is.pos.y, 42.0, dt);
                let turned = turned.follow(Vec3::new(is.roll, d.1 + w.by[k].1, 0.0), 7000.0, dt);
                self.off[k] = (at * FLAT, turned.y);
                let f = &mut feet[k];
                f.pos += at;
                // (On a step it is a step's foot, and away from its place it no longer stands there on its toes.)
                let stance = 1.0 - w.plain[k];
                f.roll *= (1.0 - 0.85 * smooth(at.y / 0.06)) * stance;
                (f.bank, f.knee_out) = (f.bank * stance, f.knee_out * stance);
                home[k] = (w.by[k].0 - plain.0 * w.plain[k], w.by[k].1 - plain.1 * w.plain[k]);
                f.yaw += turned.y;
                f.roll += if turned.x > 0.0 { turned.x * (1.0 - smooth(f.roll / 40.0)) } else { turned.x };
                f.bank += is.bank;
            }
            w.share.0.toward((home[0].0 + home[1].0) * 0.5, 13.0, 1.0, dt);
            own = (w.plain[0] + w.plain[1]) * 0.5;
            w.share.1.toward((home[0].1 + home[1].1) * 0.5, 13.0, 1.0, dt);
            off = w.turn * (walked.root.pos * FLAT + w.share.0.x);
            turn = walked.root.yaw + w.share.1.x;
            pose = walked.pose;
            w.pose = pose;
        }
        // Its feet are home: so is it, soon.
        let home = comes_home && !lands && self.push.is_none() && self.home();
        let to = if home { (off * -1.0, -turn) } else { (Vec3::ZERO, 0.0) };
        self.body.toward(to.0, 6.5, 0.95, dt);
        self.turn.toward(to.1, 6.5, 0.95, dt);
        if home && self.walk.as_ref().is_some_and(|w| w.walker.is_idle() || w.walker.speed().length() < 0.02 && w.pose == Pose::default()) {
            self.body.x += off;
            self.turn.x += turn;
            self.left = self.walk.take().map(|w| (w.pose, 0.0));
            self.off = Default::default();
            (off, turn) = (Vec3::ZERO, 0.0);
            pose = Pose::default();
        }
        if let Some((p, time)) = &mut self.left {
            pose += *p * (1.0 - Ease::InOut.at(*time / FADES));
            *time += dt;
            if *time > FADES {
                self.left = None;
            }
        }
        self.at = off + self.body.x;
        self.yaw = turn + self.turn.x;
        self.own.toward(own, 11.0, 1.0, dt);
        Going { off: self.at, turn: turn + self.turn.x, pose, own: self.own.x.clamp(0.0, 1.0) }
    }
}
