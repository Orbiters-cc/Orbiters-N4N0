//! The trackers on the person: which each is, how it sits on its bone, and where that puts the bone now. How it sits is told from a
//! moment at which they stood as people do: feet flat, toes ahead, hips under the head. Any better moment replaces it, until they
//! calibrate; then it is that one.
use super::body::{Body, HEAD, HIPS, leg, side};
use super::solve::{facing, wrap};
use super::space::{Line, Own, Space};
use super::who::{self, Alive, N, Someone};
use super::{Known, Pose, Role, Seen, Tracked, What};
use crate::anim::smooth;
use glam::{Quat, Vec2, Vec3};

pub const WAIST: usize = 0;
pub const CHEST: usize = 1;
pub const FEET: usize = 2;
pub const KNEES: usize = 4;
pub const ELBOWS: usize = 6;

/// The body a moment ago, and what it was before any tracker had a say.
pub struct Now<'a> {
    pub body: &'a Body,
    pub head: Pose,
    pub eyes: f32,
    /// Which way head and hands say the body faces.
    pub yaw: f32,
    /// Elbows and upper arms, solved.
    pub elbows: [Vec3; 2],
    pub shoulders: [Vec3; 2],
    pub speed: f32,
}

#[derive(Clone, Debug)]
struct One {
    id: u32,
    system: u64,
    said: Option<Role>,
    /// In its own space, now or when it was last seen.
    own: Pose,
    seen: bool,
    /// Since it was last seen.
    lost: f32,
    alive: Alive,
    costs: [f32; N],
    /// How long it has been judged, seconds, and how often its space had hopped then.
    judged: f32,
    hops: u32,
    role: Option<usize>,
}

/// A moment to take the trackers' places from.
#[derive(Clone, Debug)]
struct Moment {
    /// 0 to 1: how likely they stood just so.
    good: f32,
    done: bool,
    /// How high the person's eyes were taken to be.
    eyes: f32,
    own: Vec<(u32, Then)>,
}
/// A tracker at its moment, in its own space, and the person around it. (One switched on later has a later one.)
#[derive(Clone, Copy, Debug)]
struct Then {
    own: Pose,
    /// The person's eyes.
    view: Pose,
    yaw: f32,
    elbows: [Vec3; 2],
}

/// A part of the body as a tracker has it.
#[derive(Clone, Copy, Debug)]
pub struct Held {
    pub at: Pose,
    /// 0 nothing, 1 all.
    pub much: f32,
    /// Where it was taken to be while its tracker was lost, and how much of that is still in `at`.
    pub was: Pose,
    pub back: f32,
}
impl Default for Held {
    fn default() -> Self {
        Self { at: Pose::HERE, much: 0.0, was: Pose::HERE, back: 0.0 }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Worn {
    all: Vec<One>,
    lines: Vec<Line>,
    look: f32,
    moment: Option<Moment>,
    /// Kept while calibrating, to go back to.
    before: Option<(Option<Moment>, Vec<(u32, Option<usize>)>)>,
    calibrating: bool,
    pub held: [Held; N],
    /// Each part from the hips, for one whose tracker is lost; the hips from the head.
    from_hips: [Pose; N],
    lost: [bool; N],
}

impl Worn {
    fn space(&self, system: u64) -> Space {
        self.lines.iter().find(|l| l.system == system).map_or(Space::SAME, |l| l.now)
    }
    fn on(&self, role: usize) -> Option<&One> {
        self.all.iter().find(|o| o.role == Some(role))
    }

    fn someone(&self, n: &Now) -> Someone {
        let b = n.body;
        let tall = b.stood(HEAD).y;
        // Under the neck: the head's joint is a little ahead of the trunk.
        let ahead = b.stood(HEAD).z - b.stood(HIPS).z;
        let face = Vec2::new(n.yaw.sin(), n.yaw.cos());
        let arms = [0, 1].map(|k| n.elbows[k].lerp(n.shoulders[k], 0.3));
        Someone { eyes: n.eyes, middle: Vec2::new(n.head.at.x, n.head.at.z) - face * ahead, yaw: n.yaw, up: (n.head.at.y / tall).clamp(0.0, 1.1), arms }
    }

    /// Goes on by a moment. Fills [`Self::held`].
    pub fn step(&mut self, seen: &[Seen], n: &Now, dt: f32) {
        let system = seen.iter().find(|s| s.what == What::Head).map_or(0, |s| s.system);
        for o in &mut self.all {
            o.seen = false;
        }
        for s in seen.iter().filter(|s| s.what == What::Tracker) {
            let i = self.all.iter().position(|o| o.id == s.id && o.system == s.system).unwrap_or_else(|| {
                // The number may have been another's.
                self.all.retain(|o| o.id != s.id);
                self.all.push(One {
                    id: s.id,
                    system: s.system,
                    said: None,
                    own: Pose::HERE,
                    seen: false,
                    lost: 1e3,
                    alive: Alive::default(),
                    costs: [0.0; N],
                    judged: 0.0,
                    hops: 0,
                    role: None,
                });
                self.all.len() - 1
            });
            let o = &mut self.all[i];
            o.said = s.said;
            if let Some(p) = s.pose.filter(|p| p.at.is_finite() && p.turn.is_finite() && p.turn.length_squared() > 0.5) {
                let p = p.flipped();
                (o.own, o.seen) = (Pose::new(p.at, p.turn.normalize()), true);
                o.alive.see(p.at, n.head.at, dt);
            }
        }
        for o in &mut self.all {
            o.lost = if o.seen { 0.0 } else { o.lost + dt };
        }
        self.all.retain(|o| o.lost < 60.0);
        if self.all.is_empty() {
            self.fade(dt);
            return;
        }
        let someone = self.someone(n);
        let still = n.speed < 0.08;
        self.line_up(system, &someone, n, still, dt);
        self.look += dt;
        if self.look > 0.1 {
            self.who(&someone, self.look);
            self.look = 0.0;
        }
        self.take(n, &someone, dt);
        self.put(n, dt);
    }

    fn line_up(&mut self, system: u64, s: &Someone, n: &Now, still: bool, dt: f32) {
        self.lines.retain(|l| self.all.iter().any(|o| o.system == l.system));
        for o in &self.all {
            if self.lines.iter().all(|l| l.system != o.system) {
                self.lines.push(Line::new(o.system));
            }
        }
        for l in &mut self.lines {
            if l.system == system {
                l.home();
            }
            let mut waist = None;
            let mut on = vec![];
            for o in self.all.iter().filter(|o| o.seen && o.system == l.system && o.said != Some(Role::Other)) {
                if o.role == Some(WAIST) || (waist.is_none() && o.role == Some(CHEST)) {
                    waist = Some(on.len());
                }
                on.push(Own { id: o.id, pose: o.own, said: o.said.and_then(who::index), alive: o.alive, known: o.said.is_some() || o.role.is_some() });
            }
            l.step(&on, s, n.head.at, waist, still, dt);
        }
    }

    /// Who is who, over the last seconds rather than this moment.
    fn who(&mut self, s: &Someone, dt: f32) {
        if self.moment.as_ref().is_some_and(|m| m.done) && !self.calibrating {
            // Calibrated: only a tracker that was not there may still be told.
            let turned = self.all.iter().any(|o| self.lines.iter().any(|l| l.system == o.system && l.hops != o.hops));
            if !turned && self.all.iter().all(|o| o.role.is_some() && self.known_then(o.id)) {
                return;
            }
        }
        // Whoever is not upright is told apart badly: what was known stays.
        let clear = smooth((s.up - 0.55) / 0.35);
        let mut at = vec![];
        for i in 0..self.all.len() {
            let Some((ready, hops)) = self.lines.iter().find(|l| l.system == self.all[i].system).map(|l| (l.ready(), l.hops)) else { continue };
            let space = self.space(self.all[i].system);
            let o = &mut self.all[i];
            if !o.seen || !ready || o.said == Some(Role::Other) {
                if o.said == Some(Role::Other) {
                    o.role = None;
                }
                continue;
            }
            let said = o.said.and_then(who::index);
            let known = said.is_some() || o.role.is_some();
            let mut c = who::costs(space.at(o.own.at), s);
            c.iter_mut().enumerate().for_each(|(r, c)| {
                let foot = r == FEET || r == FEET + 1;
                *c = c.min(30.0);
                if let Some(said) = said {
                    // SteamVR's word counts, unless it is nowhere near the person.
                    *c = if r == said { (*c * 0.3).min(who::NOBODY * 0.8) + if *c >= 30.0 { 30.0 } else { 0.0 } } else { 30.0 };
                }
                // What lies still is on nobody; a trunk that never moved is not one yet.
                *c += 30.0 * o.alive.lies(foot, known);
                if !foot && !o.alive.moved && said.is_none() {
                    *c += 6.0;
                }
            });
            if o.hops != hops {
                // Left and right may have been told the wrong way round.
                (o.hops, o.judged, o.role) = (hops, 0.0, None);
            }
            // What lies still is let go at once.
            if o.role.is_some_and(|r| o.alive.lies(r == FEET || r == FEET + 1, true) > 0.5) {
                (o.judged, o.role) = (0.0, None);
            }
            // Somebody with a leg in the air is not somebody else: the longer it has been so, the longer it takes to change.
            let begin = o.judged == 0.0;
            o.judged += dt * clear.max(0.05);
            let k = (dt * clear / o.judged.clamp(0.8, 8.0)).min(1.0);
            for (was, c) in o.costs.iter_mut().zip(c) {
                *was = if begin { c } else { *was + (c - *was) * k };
            }
            at.push(i);
        }
        if at.is_empty() {
            return;
        }
        let costs: Vec<[f32; N]> = at.iter().map(|i| self.all[*i].costs).collect();
        let (new, all) = who::assign(&costs);
        // (Every way is charged alike for being odd.)
        // As they are now: another way has to be plainly better.
        let was: f32 = at.iter().zip(&costs).map(|(i, c)| self.all[*i].role.map_or(who::NOBODY, |r| c[r])).sum();
        let first = at.iter().all(|i| self.all[*i].role.is_none());
        if first || all < was - 2.5 {
            for (i, r) in at.into_iter().zip(new) {
                // One that is lost keeps its part until another has it.
                if let Some(r) = r {
                    self.all.iter_mut().filter(|o| o.role == Some(r)).for_each(|o| o.role = None);
                }
                self.all[i].role = r;
            }
        }
    }

    fn known_then(&self, id: u32) -> bool {
        self.moment.as_ref().is_some_and(|m| m.own.iter().any(|o| o.0 == id))
    }

    fn take(&mut self, n: &Now, s: &Someone, dt: f32) {
        if self.calibrating || self.moment.as_ref().is_some_and(|m| m.done && self.all.iter().all(|o| o.role.is_none() || self.known_then(o.id))) {
            return;
        }
        if self.all.iter().all(|o| o.role.is_none() || !o.seen) {
            return;
        }
        // Straight, level, still, head and hands of one mind about where ahead is, both feet down.
        let look = (n.head.turn * Vec3::Z).y.abs();
        let turned = wrap(facing(n.head.turn) - n.yaw).abs();
        let mut good = smooth((s.up - 0.90) / 0.085) * (1.0 - 0.7 * smooth((look - 0.2) / 0.5)) * (1.0 - 0.6 * smooth((turned - 0.12) / 0.5)) * (1.0 - 0.8 * smooth(n.speed / 0.35));
        for k in 0..2 {
            if let Some(o) = self.on(FEET + k) {
                let y = self.space(o.system).at(o.own.at).y;
                good *= 1.0 - 0.9 * smooth((y - 0.13) / 0.08);
            }
        }
        let good = good.max(0.02);
        // One that came later has to be taken now, whatever the rest is.
        let new = self.all.iter().any(|o| o.role.is_some() && o.seen && !self.known_then(o.id));
        // (One of somebody thought to be of another height is worth nothing.)
        let was = self.moment.as_ref().map_or(0.0, |m| if (m.eyes / n.eyes - 1.0).abs() > 0.012 { 0.0 } else { m.good });
        if self.moment.is_none() || (good > was + 0.04 && !self.moment.as_ref().is_some_and(|m| m.done)) {
            let m = self.now(n, good, false);
            self.moment = Some(m);
        } else if new && good > 0.3 {
            // It is put beside the others as it sits on them now: the moment's own body is where they say it is.
            let m = self.now(n, good, false);
            let keep = self.moment.take();
            self.moment = Some(match keep {
                Some(k) if k.done => k.with(&m),
                _ => m,
            });
        }
        let _ = dt;
    }

    fn now(&self, n: &Now, good: f32, done: bool) -> Moment {
        let then = |own| Then { own, view: Pose::new(n.head.at + n.head.turn * n.body.view, n.head.turn), yaw: n.yaw, elbows: n.elbows };
        Moment { good, done, eyes: n.eyes, own: self.all.iter().filter(|o| o.seen).map(|o| (o.id, then(o.own))).collect() }
    }

    /// Where the bone of each part was at that moment, by how people stand.
    fn stood(&self, all: &Moment, m: &Then, b: &Body, role: usize, there: Pose) -> Pose {
        let up = Quat::from_rotation_y(m.yaw);
        // (By the avatar's size now: it may have been worn too large or too small then.)
        let trunk = b.stood(HEAD) - b.stood(HIPS);
        let mut hips = Pose::new(m.view.at - m.view.turn * b.view - up * trunk, up);
        if let Some(mid) = self.on(WAIST).and_then(|w| {
            let own = all.own.iter().find(|o| o.0 == w.id).filter(|o| o.1.view == m.view)?.1.own;
            let mid = self.lines.iter().find(|l| l.system == w.system)?.middle()?;
            Some(self.space(w.system).at(own.at + own.turn * mid))
        }) {
            (hips.at.x, hips.at.z) = (mid.x, mid.z);
        }
        let foot = |k: usize, p: Vec3| {
            // Under its tracker, which sits on the foot before the ankle.
            let turn = up * Quat::from_rotation_y(side(k) * 0.12);
            let back = turn * Vec3::Z * (0.055 / 0.94 * b.unit);
            Pose::new(Vec3::new(p.x - back.x, b.stood(leg(k) + 2).y, p.z - back.z), turn)
        };
        match role {
            WAIST => hips,
            CHEST => Pose::new(there.at, up),
            FEET..KNEES => foot(role - FEET, there.at),
            KNEES..ELBOWS => {
                // On the leg between this hip and this foot.
                let i = role - KNEES;
                let l = leg(i);
                let hip = hips.at + up * b.off[l];
                let ankle = self
                    .on(FEET + i)
                    .and_then(|f| Some(foot(i, self.space(f.system).at(all.own.iter().find(|o| o.0 == f.id)?.1.own.at)).at))
                    .unwrap_or(hips.at + up * (b.stood(l + 2) - b.stood(HIPS)));
                let (l1, l2) = (b.long(l + 1), b.long(l + 2));
                let v = ankle - hip;
                let d = v.length().clamp(0.3 * (l1 + l2), 0.9995 * (l1 + l2));
                let dir = v.normalize_or(-Vec3::Y);
                let ahead = up * Vec3::Z;
                let along = (l1 * l1 - l2 * l2 + d * d) / (2.0 * d);
                Pose::new(hip + dir * along + (ahead - dir * dir.dot(ahead)).normalize_or(ahead) * (l1 * l1 - along * along).max(0.0).sqrt(), up)
            }
            _ => Pose::new(m.elbows[role - ELBOWS], up),
        }
    }

    /// Where the trackers put the body now.
    fn put(&mut self, n: &Now, dt: f32) {
        let mut at: [Option<(Pose, bool)>; N] = [None; N];
        if let Some(m) = &self.moment {
            for o in &self.all {
                let (Some(role), Some((_, then))) = (o.role, m.own.iter().find(|x| x.0 == o.id)) else { continue };
                let Some(line) = self.lines.iter().find(|l| l.system == o.system) else { continue };
                let space = line.now.pose();
                let there = space.of(then.own);
                let sits = there.inverse().of(self.stood(m, then, n.body, role, there));
                if line.good() {
                    at[role] = Some((space.of(o.own).of(sits), o.seen));
                }
            }
        }
        let above = Pose::new(n.head.at, Quat::from_rotation_y(n.yaw));
        let hips = at[WAIST].filter(|a| a.1).map(|a| a.0);
        if let Some(hips) = hips {
            self.from_hips[WAIST] = above.inverse().of(hips);
        }
        for (r, a) in at.into_iter().enumerate() {
            let lately = self.on(r).is_some_and(|o| o.lost < 0.4);
            let h = &mut self.held[r];
            match a {
                Some((p, true)) => {
                    if std::mem::take(&mut self.lost[r]) && h.much > 0.0 {
                        (h.was, h.back) = (p.inverse().of(h.at), 1.0);
                    }
                    h.back = (h.back - dt / 0.35).max(0.0);
                    h.at = if h.back > 0.0 { p.of(Pose::HERE.toward(h.was, smooth(h.back))) } else { p };
                    h.much = (h.much + dt / 0.35).min(1.0);
                    if let Some(hips) = hips.filter(|_| r != WAIST) {
                        self.from_hips[r] = hips.inverse().of(p);
                    }
                }
                Some((_, false)) if lately => {
                    // Lost for a moment: it goes with the hips, and those with the head.
                    self.lost[r] = true;
                    if r == WAIST {
                        h.at = above.of(self.from_hips[r]);
                    } else if let Some(hips) = hips {
                        h.at = hips.of(self.from_hips[r]);
                    }
                }
                _ => {
                    h.much = (h.much - dt / 0.5).max(0.0);
                    // (Back before it is let go of wholly, it goes on from where it was.)
                    self.lost[r] = h.much > 0.0;
                }
            }
        }
    }

    fn fade(&mut self, dt: f32) {
        for h in &mut self.held {
            h.much = (h.much - dt / 0.5).max(0.0);
        }
    }

    pub fn known(&self) -> Known {
        if self.calibrating {
            return Known::Calibrating;
        }
        let any = self.all.iter().any(|o| o.role.is_some());
        match &self.moment {
            Some(m) if any && m.done => Known::Done,
            Some(m) if any => {
                let lined = self.lines.iter().map(|l| l.sure).fold(1.0, f32::min);
                Known::Rough { sure: (m.good * lined).clamp(0.0, 1.0) }
            }
            _ => Known::None,
        }
    }

    pub fn list(&self, out: &mut Vec<Tracked>) {
        out.clear();
        out.extend(self.all.iter().filter(|o| o.seen).map(|o| Tracked { id: o.id, role: o.role.map(|r| who::ROLES[r]), at: self.space(o.system).pose().of(o.own), part: None }));
    }

    pub fn calibrating(&self) -> bool {
        self.calibrating
    }
    pub fn start(&mut self) {
        if !self.calibrating {
            self.before = Some((self.moment.clone(), self.all.iter().map(|o| (o.id, o.role)).collect()));
            self.calibrating = true;
        }
    }
    pub fn finish(&mut self, n: &Now) {
        if self.calibrating {
            self.moment = Some(self.now(n, 1.0, true));
            (self.calibrating, self.before) = (false, None);
        }
    }
    pub fn cancel(&mut self) {
        if let Some((moment, roles)) = self.before.take() {
            self.moment = moment;
            for o in &mut self.all {
                if let Some((_, r)) = roles.iter().find(|r| r.0 == o.id) {
                    o.role = *r;
                }
            }
        }
        self.calibrating = false;
    }
}

impl Moment {
    /// This one, with the trackers that only the other has.
    fn with(mut self, o: &Moment) -> Self {
        for t in &o.own {
            if self.own.iter().all(|x| x.0 != t.0) {
                self.own.push(*t);
            }
        }
        self
    }
}
