//! Plays an animation: asks it for frames, poses the skeleton, lets the PhysBones follow at their fixed rate, and
//! remembers the last moments for trails and echoes.
use crate::acts::Act;
use crate::ctx::{Ctx, Phase};
use crate::extras::Ready;
use crate::format::Character;
use crate::frame::Frame;
use crate::gaze::Gaze;
use crate::mesh::Vertex;
use crate::physbone::PhysBoneChain;
use crate::physdata::{ColliderSettings, PhysBoneSettings};
use crate::rig::{PARTS, Part, Rig, Shaped};
use crate::skeleton::Skeleton;
use crate::tail::Living;
use glam::{Mat4, Quat, Vec3};
use std::collections::VecDeque;
use std::sync::Arc;

/// Steps a second when a time is reached by playing up to it.
pub const RATE: f32 = 60.0;
/// How long the past is remembered: the longest trail.
const PAST: f32 = 0.6;

struct Moment {
    time: f32,
    parts: Vec<(Vec3, Quat)>,
    /// Kept only for an animation that draws echoes.
    palette: Vec<Mat4>,
}

pub struct Player {
    pub rig: Arc<Rig>,
    pub skel: Skeleton,
    chains: Vec<PhysBoneChain>,
    /// Which of them are a tail's, and whether each works round the pose it is in on the avatar itself. The last ones of `chains`
    /// may be ours: a tail without PhysBones swings too.
    tails: Vec<(usize, bool)>,
    own: usize,
    tail: Living,
    /// Every mesh's bones one after another, with their bind poses.
    binds: Vec<(usize, Mat4)>,
    act: &'static Act,
    /// Seconds since the intro began; it stops growing once the idle has been round.
    pub time: f32,
    pub ctx: Ctx,
    pub frame: Frame,
    /// The face's shapes at this moment.
    pub shaped: Vec<Shaped>,
    history: VecDeque<Moment>,
    started: bool,
    /// Some corners of its surface, for what falls off it.
    skin: Vec<Vertex>,
    /// Where its head is on the way to what it looks at.
    gaze: Gaze,
}

impl Player {
    /// `binds` are [`crate::mesh::Model`]'s.
    pub fn new(c: &Character, rig: Arc<Rig>, skel: Skeleton, binds: Vec<(usize, Mat4)>, act: &'static Act) -> Self {
        let colliders: Arc<[ColliderSettings]> = c.colliders.clone().into();
        let is_tail = |p: &PhysBoneSettings| rig.tails.iter().any(|t| skel.under(p.root, t[0]) || skel.under(t[0], p.root));
        let mut chains: Vec<_> = c
            .phys_bones
            .iter()
            .filter(|p| p.enabled)
            .map(|p| {
                let mut p = p.clone();
                // Never a bone the animations move; and where it says so, none that another PhysBone has.
                p.ignore.extend((p.root..skel.len()).filter(|&i| rig.human[i] && skel.under(i, p.root)));
                if p.ignore_other_phys_bones {
                    p.ignore.extend(c.phys_bones.iter().filter(|o| o.enabled && o.root != p.root && skel.under(o.root, p.root)).map(|o| o.root));
                }
                PhysBoneChain::new(p, colliders.clone(), &skel)
            })
            .collect();
        let own = chains.len();
        // One nothing moves would follow like a board.
        for t in rig.tails.iter().filter(|t| t.len() > 1 && !chains.iter().any(|c| c.moves(t[t.len() / 2]))).collect::<Vec<_>>() {
            chains.push(PhysBoneChain::new(crate::tail::swings(t[0]), colliders.clone(), &skel));
        }
        // What we bend in a tail is what it swings round here, also where VRChat would swing it round the shape it was modelled in.
        let mut tails = vec![];
        for (i, c) in chains.iter_mut().enumerate().filter(|(_, c)| is_tail(&c.settings)) {
            tails.push((i, c.settings.is_animated));
            c.settings.is_animated = true;
        }
        let ctx = Ctx::new(rig.clone(), Arc::new(skel.clone()));
        let frame = Frame::new(&ctx);
        Self { rig, skel, chains, tails, own, tail: Living::default(), binds, act, time: 0.0, ctx, frame, shaped: vec![], history: VecDeque::new(), started: false, skin: vec![], gaze: Gaze::default() }
    }

    /// Another one of the same avatar, standing at the beginning of the same animation: for pictures of it beside this one.
    pub fn again(&self) -> Self {
        let skel = self.ctx.rest().clone();
        let mut chains = self.chains.clone();
        chains.iter_mut().for_each(|c| c.reset(&skel));
        let mut ctx = Ctx::new(self.rig.clone(), Arc::new(skel.clone()));
        ctx.ready = self.ctx.ready.clone();
        Self {
            rig: self.rig.clone(),
            chains,
            tails: self.tails.clone(),
            own: self.own,
            tail: Living::default(),
            binds: self.binds.clone(),
            act: self.act,
            time: 0.0,
            frame: Frame::new(&ctx),
            ctx,
            skel,
            shaped: vec![],
            history: VecDeque::new(),
            started: false,
            skin: self.skin.clone(),
            gaze: Gaze::default(),
        }
    }

    /// Keeps some of the avatar's corners ([`crate::mesh::Model::vertices`]): effects can then begin anywhere on it.
    pub fn take_skin(&mut self, all: &[Vertex]) {
        const KEPT: usize = 512;
        self.skin = (0..KEPT.min(all.len())).map(|i| all[i * all.len() / KEPT.min(all.len())]).collect();
    }

    /// One of those (`which` 0 to 1) some seconds ago, and the way out of it there. Only of an animation that has echoes.
    pub(crate) fn skin_at(&self, which: f32, ago: f32) -> Option<(Vec3, Vec3)> {
        let v = self.skin.get((which * self.skin.len() as f32) as usize)?;
        let palette = self.palette_at(ago)?;
        let (mut at, mut out) = (Vec3::ZERO, Vec3::ZERO);
        for (j, w) in v.joints.iter().zip(v.weights).filter(|(_, w)| *w > 0) {
            let (m, w) = (palette.get(usize::from(*j))?, f32::from(w) / 65535.0);
            at += m.transform_point3(v.pos.into()) * w;
            out += m.transform_vector3(Vec3::new(v.normal[0].into(), v.normal[1].into(), v.normal[2].into())) * w;
        }
        Some((at, out.normalize_or(Vec3::Y)))
    }

    /// What it is made of, for whoever moves it otherwise ([`crate::wear::Wearer::new`]): it stands as it did in its scene.
    pub fn into_parts(self) -> (Arc<Rig>, Skeleton, Vec<PhysBoneChain>, Vec<(usize, Mat4)>) {
        let skel = self.ctx.rest().clone();
        let mut chains = self.chains;
        // The scene's own, as the scene has them.
        for (i, animated) in self.tails {
            chains[i].settings.is_animated = animated;
            chains[i].meet_nothing();
        }
        chains.truncate(self.own);
        chains.iter_mut().for_each(|c| c.reset(&skel));
        (self.rig, skel, chains, self.binds)
    }

    pub fn act(&self) -> &'static Act {
        self.act
    }

    /// From the beginning, with what was made ready for it ([`Ready::new`], on a worker). What was not is made at its first
    /// frame, which then takes as long as that.
    pub fn play_ready(&mut self, act: &'static Act, ready: Ready) {
        self.ctx.ready = ready;
        self.play(act);
    }

    /// From the beginning.
    pub fn play(&mut self, act: &'static Act) {
        if self.act.id != act.id {
            self.ctx.ready.let_go(act);
        }
        self.act = act;
        self.time = 0.0;
        self.started = false;
        self.gaze.forget();
        self.tail.forget();
        self.history.clear();
    }

    pub fn chains(&self) -> &[PhysBoneChain] {
        &self.chains
    }
    pub fn chains_mut(&mut self) -> &mut [PhysBoneChain] {
        &mut self.chains
    }

    fn pose(&mut self, time: f32, dt: f32) {
        self.frame = self.act.frame_at(&self.ctx, time);
        // (What an intro tells comes first.)
        stares(&mut self.frame, &self.ctx, crate::anim::smooth((time - self.act.intro_len) / 0.5));
        if !self.tails.is_empty() {
            let held = self.tails.iter().any(|(i, _)| self.chains[*i].is_held());
            self.tail.step(&mut self.frame, f32::from(u8::from(held)), dt);
        }
        let gaze = &mut self.gaze;
        self.shaped = self.rig.apply_with(&mut self.skel, &self.frame, |want| gaze.step(want, dt));
        let shut = gaze.blink();
        if shut > 0.0 {
            let face = &mut self.frame.face;
            (face.blink_l, face.blink_r) = (face.blink_l.max(shut), face.blink_r.max(shut));
        }
        self.rig.faces.weights(&self.frame.face, &mut self.shaped);
    }

    /// Goes on by `dt` seconds and leaves the skeleton posed for that moment.
    pub fn advance(&mut self, dt: f32) {
        if !self.started {
            self.started = true;
            self.pose(self.time, 0.0);
            for c in &mut self.chains {
                c.reset(&self.skel);
            }
            // The tail and the ears have settled before anyone looks.
            if !self.chains.is_empty() {
                let (pos, rot) = (self.skel.local_pos.clone(), self.skel.local_rot.clone());
                for _ in 0..60 {
                    self.skel.local_pos.copy_from_slice(&pos);
                    self.skel.local_rot.copy_from_slice(&rot);
                    self.skel.update_world();
                    self.step(1.0 / RATE);
                }
            }
            self.remember();
        }
        self.time += dt;
        // Hours of standing there would wear a clock's small digits off.
        let round = self.act.intro_len + self.act.crossfade + self.act.idle_len;
        if self.time > round + self.act.idle_len {
            self.time -= self.act.idle_len;
            for m in &mut self.history {
                m.time -= self.act.idle_len;
            }
        }
        self.pose(self.time, dt.max(0.0));
        self.step(dt.max(0.0));
        if dt > 0.0 {
            self.remember();
        }
    }

    fn step(&mut self, dt: f32) {
        let (rig, rest) = (&self.rig, self.ctx.rest());
        // (Without a tail none of this is worked out.)
        let body = if self.tails.is_empty() { Default::default() } else { crate::tail::body(&rig.body, rig.unit, |p| rig.part(&self.skel, p).0) };
        // (Under the stage's ground while it is let down there itself.)
        let ground = self.frame.root.pos.y.min(0.0) * rig.unit;
        for (i, _) in &self.tails {
            self.chains[*i].meet(rig.unit, ground, body, |b| rig.thick_at(rest, b).unwrap_or(0.02));
        }
        for c in &mut self.chains {
            c.step(&mut self.skel, dt);
        }
    }

    /// Goes to a time from a standing start: the last two seconds before it are played so that the tail has its motion.
    pub fn seek(&mut self, time: f32) {
        self.play(self.act);
        self.time = (time - 2.0).max(0.0);
        self.advance(0.0);
        let n = ((time - self.time) * RATE).ceil() as u32;
        let dt = (time - self.time) / n.max(1) as f32;
        for _ in 0..n {
            self.advance(dt);
        }
    }

    /// The bones' matrices for every mesh, one after another.
    pub fn palette(&self) -> impl Iterator<Item = Mat4> + '_ {
        self.binds.iter().map(|(b, bind)| self.skel.world[*b] * *bind)
    }

    fn remember(&mut self) {
        // The oldest one's lists are used again.
        let mut m = if self.history.front().is_some_and(|m| m.time < self.time - PAST) { self.history.pop_front() } else { None }.unwrap_or(Moment {
            time: 0.0,
            parts: vec![],
            palette: vec![],
        });
        m.time = self.time;
        m.parts.clear();
        m.parts.extend(PARTS.iter().map(|&p| self.rig.part(&self.skel, p)));
        m.palette.clear();
        if self.act.echo > 0.0 {
            m.palette.extend(self.binds.iter().map(|(b, bind)| self.skel.world[*b] * *bind));
        }
        self.history.push_back(m);
        while self.history.front().is_some_and(|m| m.time < self.time - PAST) {
            self.history.pop_front();
        }
        let echo = self.time - self.act.echo - 0.05;
        self.history.iter_mut().take_while(|m| m.time < echo).for_each(|m| m.palette = vec![]);
    }

    /// A part some seconds ago (the oldest remembered when it is longer than that).
    pub fn part_at(&self, p: Part, ago: f32) -> (Vec3, Quat) {
        let k = PARTS.iter().position(|q| *q == p).unwrap_or(0);
        let want = self.time - ago;
        if ago <= 0.0 || self.history.is_empty() {
            return self.rig.part(&self.skel, p);
        }
        let i = self.history.iter().rposition(|m| m.time <= want).unwrap_or(0);
        let a = &self.history[i];
        match self.history.get(i + 1) {
            Some(b) if b.time > a.time && want > a.time => {
                let x = ((want - a.time) / (b.time - a.time)).clamp(0.0, 1.0);
                (a.parts[k].0.lerp(b.parts[k].0, x), a.parts[k].1.slerp(b.parts[k].1, x))
            }
            _ => a.parts[k],
        }
    }

    /// [`Self::palette`] some seconds ago, where the animation has echoes.
    pub fn palette_at(&self, ago: f32) -> Option<&[Mat4]> {
        let want = self.time - ago;
        let kept = || self.history.iter().filter(|m| !m.palette.is_empty());
        kept().rev().find(|m| m.time <= want).or(kept().next()).map(|m| m.palette.as_slice())
    }
}

/// The mouse near its face, in whatever animation: eyes and head go there, its lids come up for it, and it tilts its head a little.
fn stares(f: &mut Frame, ctx: &Ctx, k: f32) {
    let k = k * ctx.stare;
    if k <= 0.001 {
        return;
    }
    let l = &mut f.look;
    l.at = l.at.lerp(ctx.near, k);
    l.eyes += (1.0 - l.eyes) * k;
    l.head += (0.9 - l.head).max(0.0) * k;
    l.body += (0.12 - l.body).max(0.0) * k;
    l.cross = ctx.cross * k;
    let face = &mut f.face;
    let open = 1.0 - 0.92 * k;
    (face.blink_l, face.blink_r) = (face.blink_l * open, face.blink_r * open);
}

impl Act {
    pub fn phase_at(&self, time: f32) -> Phase {
        if time < self.intro_len { Phase::Intro(time) } else { Phase::Idle((time - self.intro_len).rem_euclid(self.idle_len)) }
    }

    /// The frame at a time since the intro began, the intro fading into the first idle.
    pub fn frame_at(&self, ctx: &Ctx, time: f32) -> Frame {
        let f = self.sample(self.phase_at(time), ctx);
        let into = time - self.intro_len;
        if into >= 0.0 && into < self.crossfade { self.sample(Phase::Intro(time), ctx).mix(f, crate::anim::smooth(into / self.crossfade)) } else { f }
    }

    pub fn sample(&self, phase: Phase, ctx: &Ctx) -> Frame {
        match phase {
            Phase::Intro(t) => (self.intro)(t, ctx),
            Phase::Idle(t) => (self.idle)(t, ctx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made_up::{Build, character};

    /// Worn in VR a tail does what VRChat makes of the scene's own PhysBones: nothing we add to it here goes along.
    #[test]
    fn whoever_moves_it_otherwise_gets_the_tail_of_its_scene() {
        for has_phys_bone in [true, false] {
            let mut c = character(Build::DIGITIGRADE);
            c.phys_bones.retain(|p| has_phys_bone || p.object != "Tail");
            let (rig, skel) = Rig::new(&c).expect("a body");
            let mut p = Player::new(&c, Arc::new(rig), skel, vec![], &crate::acts::ACTS[0]);
            p.seek(1.0);
            assert_eq!(p.chains().len(), 3, "its ears and its tail swing");
            let (_, rest, chains, _) = p.into_parts();
            assert!(chains.iter().map(|c| c.settings.is_animated).eq(c.phys_bones.iter().map(|p| p.is_animated)));
            // Two metres under our ground: nothing is in its way there.
            let falls = |mut all: Vec<PhysBoneChain>| {
                let mut s = rest.clone();
                for i in 0..40 {
                    s.reset_pose();
                    s.local_pos[0] = Vec3::new(0.02 * i as f32, -2.0, 0.0);
                    s.update_world();
                    all.iter_mut().for_each(|c| c.step(&mut s, 1.0 / RATE));
                }
                s.world_rot
            };
            let fresh = chains.iter().map(|a| PhysBoneChain::new(a.settings.clone(), Arc::new([]), &rest)).collect();
            assert!(falls(chains) == falls(fresh));
        }
    }
}
