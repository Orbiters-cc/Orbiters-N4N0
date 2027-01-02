//! Plays an animation: asks it for frames, poses the skeleton, lets the PhysBones follow at their fixed rate, and
//! remembers the last moments for trails and echoes.
use crate::acts::{Act, Brings};
use crate::chase::Chase;
use crate::cloth::{Live, Skin};
use crate::ctx::{Ctx, Phase};
use crate::extras::Ready;
use crate::format::Character;
use crate::frame::Frame;
use crate::fx::Fx;
use crate::gaze::Gaze;
use crate::mesh::Vertex;
use crate::physbone::PhysBoneChain;
use crate::physdata::{ColliderSettings, PhysBoneSettings};
use crate::rig::{PARTS, Part, Rig, Shaped};
use crate::skeleton::Skeleton;
use crate::swings::{Still, Swing};
use crate::tail::{Gap, Living};
use crate::touch::{self, Hit, Touch};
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
    /// And which are an ear's that the face moves.
    ears: Vec<(usize, bool)>,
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
    /// The corners that stick out farthest from each bone, as the bones that hold them have them, with the share of each.
    outline: Arc<[[(u32, Vec3, f32); 4]]>,
    /// Where its head is on the way to what it looks at.
    gaze: Gaze,
    /// The hand on it.
    pub touch: Touch,
    /// What a click on its bubble makes it do.
    popped: Option<&'static str>,
    /// What a cloth lies on, and the cloth there is.
    body: Option<Arc<Skin>>,
    cloth: Option<Box<Live>>,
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
                let kind = Swing::of(p, c, &rig);
                let mut p = p.clone();
                // Never a bone the animations move; and where it says so, none that another PhysBone has.
                p.ignore.extend((p.root..skel.len()).filter(|&i| rig.human[i] && skel.under(i, p.root)));
                if p.ignore_other_phys_bones {
                    p.ignore.extend(c.phys_bones.iter().filter(|o| o.enabled && o.root != p.root && skel.under(o.root, p.root)).map(|o| o.root));
                }
                let mut chain = PhysBoneChain::new(p, colliders.clone(), &skel);
                chain.ends_within(0.35 * rig.unit, &skel);
                chain.kind = kind;
                chain
            })
            .collect();
        let own = chains.len();
        // One nothing moves would follow like a board.
        for t in rig.tails.iter().filter(|t| t.len() > 1 && !chains.iter().any(|c| c.moves(t[t.len() / 2]))).collect::<Vec<_>>() {
            chains.push(PhysBoneChain::new(crate::tail::swings(t[0]), colliders.clone(), &skel));
            chains.last_mut().unwrap().kind = Swing::Tail;
        }
        // What we bend in a tail is what it swings round here, also where VRChat would swing it round the shape it was modelled in.
        let mut tails = vec![];
        for (i, c) in chains.iter_mut().enumerate().filter(|(_, c)| is_tail(&c.settings)) {
            tails.push((i, c.settings.is_animated));
            c.settings.is_animated = true;
        }
        // The same with ears that its face moves by their bones.
        let mut ears = vec![];
        for (i, c) in chains.iter_mut().enumerate().filter(|(_, c)| rig.ear_turns().any(|e| skel.under(c.settings.root, e) || skel.under(e, c.settings.root))) {
            ears.push((i, c.settings.is_animated));
            c.settings.is_animated = true;
        }
        let ctx = Ctx::new(rig.clone(), Arc::new(skel.clone()));
        let frame = Frame::new(&ctx);
        Self { rig, skel, chains, tails, ears, own, tail: Living::default(), binds, act, time: 0.0, ctx, frame, shaped: vec![], history: VecDeque::new(), started: false, skin: vec![], outline: Arc::default(), gaze: Gaze::default(), touch: Touch::default(), popped: None, body: None, cloth: None }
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
            ears: self.ears.clone(),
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
            outline: self.outline.clone(),
            gaze: Gaze::default(),
            touch: Touch::default(),
            popped: None,
            body: self.body.clone(),
            cloth: None,
        }
    }

    /// Keeps some of the avatar's corners ([`crate::mesh::Model::vertices`]): effects can then begin anywhere on it.
    pub fn take_skin(&mut self, all: &[Vertex]) {
        const KEPT: usize = 512;
        self.skin = (0..KEPT.min(all.len())).map(|i| all[i * all.len() / KEPT.min(all.len())]).collect();
        self.outline = outline(all, &self.binds);
    }
    /// Where the corners are now that stick out farthest from each bone: whatever of its surface moves, one of them goes about as far.
    /// (A bone's own place says little of that: the fur of a tail is a long way from any.)
    pub fn outline(&self) -> Vec<Vec3> {
        self.outline.iter().map(|held| held.iter().filter(|h| h.2 > 0.0).map(|(b, at, w)| self.skel.world[*b as usize].transform_point3(*at) * *w).sum()).collect()
    }

    /// What cloth lies on ([`Skin::new`], on a worker). Without it a cloth stays as the animation has it.
    pub fn has_body(&mut self, body: Option<Arc<Skin>>) {
        self.body = body;
    }
    pub fn cloth_mut(&mut self) -> Option<&mut crate::cloth::Live> {
        self.cloth.as_deref_mut()
    }
    /// The cloth it has on at this moment.
    pub fn cloth(&self) -> Option<&Live> {
        self.cloth.as_deref()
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
        for (i, animated) in self.ears {
            chains[i].settings.is_animated = animated;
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
        self.touch.forget();
        self.ctx.chase = Chase::default();
        self.ctx.hangs = None;
        self.ctx.burst = None;
        self.cloth = None;
        self.tail.forget();
        if !self.tails.is_empty() {
            self.tail.stays(&act.frame_at(&self.ctx, 0.0), &act.frame_at(&self.ctx, act.intro_len + act.crossfade));
        }
        self.history.clear();
    }

    /// These do not swing by themselves from now on, and all others do.
    pub fn hold_still(&mut self, still: &Still) {
        for c in &mut self.chains {
            c.hold_still(still.contains(&c.kind), &self.skel);
        }
    }

    pub fn chains(&self) -> &[PhysBoneChain] {
        &self.chains
    }
    pub fn chains_mut(&mut self) -> &mut [PhysBoneChain] {
        &mut self.chains
    }

    /// The stage's origin moved by `by`, metres: what is remembered goes with it. The next frame's root is given in the new place.
    pub fn carry(&mut self, by: Vec3) {
        self.chains.iter_mut().for_each(|c| c.carry(by));
        if let Some(c) = &mut self.cloth {
            c.carry(by / self.rig.unit);
        }
        self.tail.carry(by / self.rig.unit);
        for m in &mut self.history {
            m.parts.iter_mut().for_each(|p| p.0 += by);
            m.palette.iter_mut().for_each(|p| *p = Mat4::from_translation(by) * *p);
        }
    }

    /// What of it is under this ray (metres).
    pub fn hit(&self, eye: Vec3, dir: Vec3) -> Option<Hit> {
        let body = touch::hit(&self.rig, &self.skel, &self.chains, eye, dir);
        self.bubble(eye, dir).filter(|b| body.is_none_or(|h| b.depth < h.depth)).or(body)
    }
    /// The round thing before it, where the ray meets that.
    fn bubble(&self, eye: Vec3, dir: Vec3) -> Option<Hit> {
        let b = self.frame.bubble?;
        let ((o, q), u) = (self.rig.part(&self.skel, b.on), self.rig.unit);
        let (mid, r) = (o + q * b.at * u, b.round * u);
        let along = (mid - eye).dot(dir);
        let off = (eye + dir * along).distance(mid);
        (along > 0.0 && off < r).then(|| {
            let depth = along - (r * r - off * off).sqrt();
            Hit { spot: touch::Spot::Nose, at: eye + dir * depth, way: dir, depth, low: false, link: None }
        })
    }
    /// A hit on a place of it, without a mouse.
    pub fn aim(&self, spot: touch::Spot) -> Hit {
        touch::aim(&self.rig, &self.skel, &self.chains, spot)
    }
    /// A hand comes down there: it gives way at once. Whatever it plays goes on.
    pub fn press(&mut self, hit: Hit) {
        // (Before it or on the face behind it: it is the same click.)
        let bubble = self.frame.bubble.filter(|_| matches!(hit.spot, touch::Spot::Nose | touch::Spot::Head));
        self.popped = bubble.map(|b| b.does);
        if let Some(b) = bubble {
            self.ctx.burst = Some((0.0, b.round));
        }
        self.touch.press(hit, &self.frame, &self.rig, &self.skel);
    }
    /// The hand that is down is there now, metres: moved far enough it pulls.
    pub fn drag(&mut self, to: Vec3) {
        self.touch.drag(to, self.rig.unit);
    }
    /// The hand is up again: a click, or the end of a pull.
    pub fn let_go(&mut self) {
        // (Not when it is pulled.)
        if let Some(id) = self.popped.take().filter(|_| !self.touch.shown().pulls) {
            self.touch.wish(id);
        }
        let (act, ctx, t) = (self.act, &self.ctx, self.time);
        self.touch.let_go(|| {
            // For as long as it would have its back turned.
            let at = act.frame_at(ctx, t).root;
            (0..=16).map(|k| act.frame_at(ctx, t + k as f32 * 0.5)).all(|f| touch::stands(&f) && f.root.pos.distance(at.pos) < 0.05 && (f.root.yaw - at.yaw).abs() < 15.0)
        });
    }

    /// `stare`: how much the mouse near its face counts.
    fn pose(&mut self, frame: Frame, stare: f32, dt: f32) {
        self.frame = frame;
        stares(&mut self.frame, &self.ctx, stare);
        self.touch.without(&self.rig, &self.skel, &self.gaze, &self.frame, dt);
        self.touch.step(&mut self.frame, &self.ctx, &self.rig, &self.skel, &mut self.chains, dt);
        if !self.tails.is_empty() {
            let held = self.tails.iter().any(|(i, _)| self.chains[*i].is_held());
            self.tail.step(&mut self.frame, f32::from(u8::from(held)), dt);
        }
        let gaze = &mut self.gaze;
        self.shaped = self.rig.apply_with(&mut self.skel, &self.frame, |want| gaze.step(want, dt));
        self.touch.weigh(&self.rig, &mut self.skel, dt);
        self.touch.hang(&mut self.frame, &self.ctx, &self.rig, &self.skel, dt);
        for x in &mut self.frame.fx {
            if let Fx::Line(r, on, at) = x
                && let Some(first) = r.points.first().map(|p| p.0)
            {
                let (o, q) = self.rig.part(&self.skel, *on);
                let (by, n) = (o / self.rig.unit + q * *at - first, r.points.len().max(2) - 1);
                r.points.iter_mut().enumerate().for_each(|(i, p)| p.0 += by * (1.0 - i as f32 / n as f32));
            }
        }
        let shut = gaze.blink();
        if shut > 0.0 {
            let face = &mut self.frame.face;
            (face.blink_l, face.blink_r) = (face.blink_l.max(shut), face.blink_r.max(shut));
        }
        self.rig.faces.weights(&self.frame.face, &mut self.shaped);
    }
    fn pose_act(&mut self, dt: f32) {
        // (What an intro tells comes first.)
        let stare = crate::anim::smooth((self.time - self.act.intro_len) / 0.5);
        self.pose(self.act.frame_at(&self.ctx, self.time), stare, dt);
    }

    /// The first moment of something: tail and ears have settled in it before anyone looks.
    fn settle(&mut self) {
        self.started = true;
        for c in &mut self.chains {
            c.reset(&self.skel);
        }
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

    /// Goes on by `dt` seconds and leaves the skeleton posed for that moment.
    pub fn advance(&mut self, dt: f32) {
        if !self.started {
            self.pose_act(0.0);
            self.settle();
        }
        self.time += dt;
        // Hours of standing there would wear a clock's small digits off.
        let round = self.act.intro_len + self.act.crossfade + self.act.idle_len;
        if self.time > round + self.act.idle_len {
            self.back_by(self.act.idle_len);
        }
        if let Some(b) = &mut self.ctx.burst {
            b.0 += dt.max(0.0);
        }
        let mut hangs = self.ctx.hangs.take().unwrap_or_default();
        hangs.step(&self.ctx.around.cards, self.ctx.edge(), &self.ctx.body, dt.max(0.0));
        self.ctx.hangs = Some(hangs);
        if self.act.brings == Brings::Dot {
            self.ctx.chase.step(self.ctx.around.dot, self.time, &self.ctx.body, dt.max(0.0));
        }
        self.pose_act(dt.max(0.0));
        self.after(dt);
    }

    /// The same with a frame made for this moment instead of an animation's: for one that is told what to do as it goes. The mouse
    /// near its face is looked at, eyes and head take their time, ears and tail swing, as ever. [`Self::play`] goes back to an
    /// animation.
    pub fn advance_with(&mut self, dt: f32, make: impl FnOnce(&Ctx) -> Frame) {
        let frame = make(&self.ctx);
        if !self.started {
            self.tail.free();
            self.pose(frame.clone(), 1.0, 0.0);
            self.settle();
        }
        self.time += dt;
        if self.time > 3600.0 {
            self.back_by(3000.0);
        }
        self.pose(frame, 1.0, dt.max(0.0));
        self.after(dt);
    }

    /// Stays at this moment of its animation: only what a hand does to it moves, and what hangs on that.
    pub fn stand(&mut self, dt: f32) {
        self.pose(self.act.frame_at(&self.ctx, self.time), 0.0, dt.max(0.0));
        self.step(dt.max(0.0));
        self.hang_cloth(dt.max(0.0));
    }

    fn back_by(&mut self, secs: f32) {
        self.time -= secs;
        for m in &mut self.history {
            m.time -= secs;
        }
    }
    fn after(&mut self, dt: f32) {
        self.step(dt.max(0.0));
        self.hang_cloth(dt.max(0.0));
        if dt > 0.0 {
            self.remember();
        }
    }

    /// The body is where it is in this frame, tail and hair too: its cloth lies on that.
    fn hang_cloth(&mut self, dt: f32) {
        let Some(mut h) = self.frame.cloth.take() else {
            self.cloth = None;
            return;
        };
        if self.body.is_none() {
            h.led = 1.0;
        }
        Live::go(&mut self.cloth, &h, &self.rig, &self.skel, self.ctx.rest(), self.body.as_ref(), dt);
        if let Some(c) = &mut self.cloth {
            c.hang(&mut self.frame.meshes, h.key);
        }
        self.frame.cloth = Some(h);
    }

    fn step(&mut self, dt: f32) {
        let (rig, rest) = (&self.rig, self.ctx.rest());
        // (Without a tail none of this is worked out.)
        let body = if self.tails.is_empty() { Default::default() } else { crate::tail::body(&rig.body, rig.unit, |p| rig.part(&self.skel, p).0) };
        // (Under the stage's ground while it is let down there itself.)
        let ground = self.frame.root.pos.y.min(0.0) * rig.unit;
        for (i, _) in &self.tails {
            self.chains[*i].meet(rig.unit, ground, self.frame.tail_meets, body, |b| rig.thick_at(rest, b).unwrap_or(0.02));
        }
        for c in &mut self.chains {
            c.step(&mut self.skel, dt);
        }
        // (Several tails swing beside each other: the first one says how far.)
        if let (Some(tail), Some(shape)) = (rig.tails.first(), rig.tail_shapes.first()) {
            let held = self.tails.iter().any(|(i, _)| self.chains[*i].is_held());
            let legs = [[Part::ThighL, Part::ShinL, Part::FootL], [Part::ThighR, Part::ShinR, Part::FootR]].map(|l| l.map(|p| rig.part(&self.skel, p).0));
            let (at, hips) = rig.part(&self.skel, Part::Hips);
            let eye = if self.tail.is_free() { at + Vec3::Z * 6.0 * rig.unit } else { self.frame.camera.eye() * rig.unit };
            let gap = Gap { legs, hips, unit: rig.unit, eye };
            let shown = (shape.shown() + 1).min(tail.len());
            let at: Vec<Vec3> = tail[..shown].iter().map(|b| self.skel.world_pos(*b)).collect();
            let thick: Vec<f32> = shape.thick.iter().map(|t| t * rig.unit).collect();
            let turn = self.tail.clears(&gap, &at, &thick, held, dt);
            if turn != Quat::IDENTITY {
                for t in &rig.tails {
                    let q = turn * self.skel.world_rot[t[0]];
                    self.skel.set_world_rot(t[0], q);
                }
            }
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
        let p = if p == Part::Clothes { Part::UpperChest } else { p };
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

/// [`Player::outline`]'s: for every bone the corner it holds that is farthest from it, the one farthest from that, and the one farthest
/// from both. Of some twenty thousand corners: between those of a finer one is nothing that goes elsewhere.
fn outline(all: &[Vertex], binds: &[(usize, Mat4)]) -> Arc<[[(u32, Vec3, f32); 4]]> {
    let some = || all.iter().step_by(all.len() / 20_000 + 1);
    // Which bone holds most of it, and where it is for that.
    let most = |v: &Vertex| {
        let k = (0..4).max_by_key(|k| v.weights[*k]).unwrap_or(0);
        let (b, bind) = binds.get(usize::from(v.joints[k]))?;
        Some((*b, bind.transform_point3(v.pos.into()))).filter(|(_, at)| at.is_finite())
    };
    let held: Vec<_> = some().filter_map(|v| Some((most(v)?, v))).collect();
    let bones = held.iter().map(|((b, _), _)| b + 1).max().unwrap_or(0);
    let mut near = vec![f32::MAX; held.len()];
    let mut from = vec![Some(Vec3::ZERO); bones];
    let mut out = vec![];
    for round in 0..3 {
        let mut far: Vec<(f32, Option<usize>)> = vec![(0.0, None); bones];
        for (i, ((b, at), _)) in held.iter().enumerate() {
            // (The first is measured from the bone, which is none of them.)
            let d = from[*b].map_or(0.0, |f| f.distance_squared(*at));
            near[i] = if round < 2 { d } else { near[i].min(d) };
            if near[i] > far[*b].0 {
                far[*b] = (near[i], Some(i));
            }
        }
        for (b, (_, i)) in far.iter().enumerate() {
            from[b] = i.map(|i| held[i].0.1);
            out.extend(i.map(|i| held[i].1));
        }
    }
    let all_of = |v: &Vertex| {
        std::array::from_fn(|k| {
            let w = f32::from(v.weights[k]) / 65535.0;
            binds.get(usize::from(v.joints[k])).map_or((0, Vec3::ZERO, 0.0), |(b, bind)| (*b as u32, bind.transform_point3(v.pos.into()), w))
        })
    };
    out.into_iter().map(all_of).collect()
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

    /// Whatever moves on it, one of the corners kept of its surface goes about as far as the one of them all that goes farthest.
    #[test]
    fn its_outline_moves_as_far_as_its_skin() {
        for b in [Build::HUMAN, Build::SMALL, Build::DIGITIGRADE, Build::FLUFFY] {
            let c = character(b);
            let (rig, skel) = Rig::new(&c).unwrap();
            let model = crate::mesh::Model::new(&c, &skel, &rig.faces, rig.floor).unwrap();
            let mut p = Player::new(&c, Arc::new(rig), skel, model.binds.clone(), &crate::acts::ACTS[0]);
            p.take_skin(&model.vertices);
            let kept = p.outline().len();
            assert!(kept > 60 && kept <= 3 * p.skel.len(), "{kept}");
            let all = |p: &Player| {
                let m: Vec<Mat4> = p.palette().collect();
                model.vertices.iter().map(|v| v.joints.iter().zip(v.weights).map(|(j, w)| m[usize::from(*j)].transform_point3(v.pos.into()) * (f32::from(w) / 65535.0)).sum::<Vec3>()).collect::<Vec<_>>()
            };
            let unit = p.rig.unit;
            let most = |a: &[Vec3], b: &[Vec3]| a.iter().zip(b).map(|(a, b)| a.distance(*b)).fold(0.0, f32::max) / unit;
            let (mut skin, mut outline) = (all(&p), p.outline());
            let (mut of_all, mut of_kept) = (vec![], vec![]);
            for _ in 0..40 {
                p.advance(0.1);
                let (s, o) = (all(&p), p.outline());
                of_all.push(most(&s, &skin));
                of_kept.push(most(&o, &outline));
                (skin, outline) = (s, o);
            }
            for (a, k) in of_all.iter().zip(&of_kept) {
                assert!(*k > 0.75 * a && *k <= a + 1e-3, "{k} of {a} hip heights, {b:?}");
            }
        }
    }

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
