//! PhysBones without VRChat's code: position constraints fitted against captures of the SDK in play mode.
//! The state is in world space. A link owns the rotation at its base and the previous position and velocity of the point
//! at its far end.
//!
//! Compared with Unity, frame by frame at 30, 60 and 90 a second, on two ears and a tail: versions 1.0 and 1.1, both
//! integrations, pull, spring, stiffness, gravity and its falloff, immobile (both types), the angle limit, a plane
//! collider, radius, stretch motion, `is_animated`. Written from the documentation and not compared: bones with several
//! children, hinge and polar limits, sphere and capsule colliders, curves other than those chains', stretch and squish
//! under a grab, and the grab itself.
use crate::calm::Calm;
use crate::physdata::{ColliderSettings, PhysBoneSettings};
use crate::skeleton::Skeleton;
use crate::tail::{Capsule, ROUND};
use glam::{EulerRot, Quat, Vec3};
use std::sync::Arc;

const HZ: f32 = 60.;

#[derive(Clone, Copy)]
struct Pose {
    p: Vec3,
    q: Quat,
}
impl Pose {
    fn mix(self, b: Self, t: f32) -> Self {
        Self { p: self.p.lerp(b.p, t), q: self.q.slerp(b.q, t).normalize() }
    }
    fn of(sk: &Skeleton, i: usize) -> Self {
        Self { p: sk.world_pos(i), q: sk.world_rot[i] }
    }
}
#[derive(Clone)]
struct Link {
    i: usize,
    /// Several children it does not choose between, or one in the same place: it only goes along with its parent.
    rigid: bool,
    child: Option<usize>,
    depth: usize,
    along: f32,
    parent: Option<usize>,
    offset: Vec3,
    /// How much of it there is anything of: it may end in a point set by hand, and that far off in the open.
    seen: f32,
    /// Which of the places its [`Calm`] looks at the end of it is.
    looked: Option<usize>,
    tip: Vec3,
    velocity: Vec3,
    axis: Vec3,
    base: Pose,
    local: Quat,
    solved: Quat,
    stretch: f32,
}
#[derive(Clone)]
pub struct PhysBoneChain {
    pub settings: PhysBoneSettings,
    /// What of the avatar it is.
    pub kind: crate::swings::Swing,
    colliders: Arc<[ColliderSettings]>,
    links: Vec<Link>,
    preview: Vec<Link>,
    tick_anchor: Pose,
    tick_origin: Vec3,
    anchor: Pose,
    origin: Vec3,
    phase: f32,
    grab: Option<(usize, Vec3)>,
    meets: Option<Meets>,
    calm: Calm,
}
/// What a chain does not go through where it has no collider for it: the ground, the avatar itself, and what an animation puts there.
#[derive(Clone, Debug)]
struct Meets {
    unit: f32,
    ground: f32,
    block: Option<crate::tail::Block>,
    /// Of every link, metres.
    thick: Vec<f32>,
    /// The avatar's own trunk and legs, metres.
    body: [Capsule; ROUND],
}
impl Meets {
    /// The way a link lies then.
    fn turn(&self, j: usize, start: Vec3, mut dir: Vec3, len: f32) -> Vec3 {
        let thick = self.thick[j];
        for _ in 0..2 {
            let mut tip = start + dir * len;
            // (It begins inside the body.)
            if j > 0 {
                for c in &self.body {
                    tip += c.out(tip, thick * 0.55).unwrap_or(Vec3::ZERO);
                }
            }
            if let Some(b) = &self.block {
                let (off, way) = b.off(tip / self.unit);
                tip += way * (thick - off * self.unit).max(0.0);
            }
            tip.y = tip.y.max(self.ground + thick);
            dir = (tip - start).try_normalize().unwrap_or(dir);
        }
        dir
    }
}
impl PhysBoneChain {
    /// It lies on the ground at this height and on this block, and goes round this body. `unit`: a hip height, metres;
    /// `thick`: of a bone, hip heights.
    pub(crate) fn meet(&mut self, unit: f32, ground: f32, block: Option<crate::tail::Block>, body: [Capsule; ROUND], thick: impl Fn(usize) -> f32) {
        match &mut self.meets {
            Some(m) => (m.unit, m.ground, m.block, m.body) = (unit, ground, block, body),
            None => self.meets = Some(Meets { unit, ground, block, body, thick: self.links.iter().map(|l| thick(l.child.unwrap_or(l.i)) * unit).collect() }),
        }
    }
    pub(crate) fn meet_nothing(&mut self) {
        self.meets = None;
    }
    pub fn new(settings: PhysBoneSettings, colliders: Arc<[ColliderSettings]>, sk: &Skeleton) -> Self {
        let root = settings.root;
        let mut links: Vec<Link> = Vec::new();
        for i in root..sk.len() {
            if !sk.under(i, root) || settings.ignore.iter().any(|&j| sk.under(i, j)) {
                continue;
            }
            let children: Vec<_> = sk.children(i).filter(|c| !settings.ignore.contains(c)).collect();
            let mut child = children.first().copied();
            let mut offset = match children.len() {
                0 => settings.endpoint_position,
                1 => sk.rest_pos[children[0]],
                _ => match settings.multi_child_type {
                    1 => sk.rest_pos[children[0]],
                    2 => {
                        child = None;
                        children.iter().map(|&j| sk.rest_pos[j]).sum::<Vec3>() / children.len() as f32
                    }
                    _ => Vec3::ZERO,
                },
            };
            let rigid = offset.length_squared() < 1e-14 || !offset.is_finite();
            if rigid {
                if children.is_empty() {
                    continue;
                }
                (child, offset) = (None, Vec3::ZERO);
            }
            let parent = sk.parent(i).and_then(|j| links.iter().position(|l| l.i == j));
            let depth = parent.map_or(0, |p| links[p].depth + usize::from(!links[p].rigid));
            links.push(Link {
                i,
                rigid,
                child,
                depth,
                parent,
                offset,
                seen: 1.,
                looked: None,
                along: 0.,
                tip: Vec3::ZERO,
                velocity: Vec3::ZERO,
                axis: Vec3::ZERO,
                base: Pose::of(sk, i),
                local: sk.local_rot[i],
                solved: sk.world_rot[i],
                stretch: 1.,
            });
        }
        let depth = links.iter().map(|l| l.depth).max().unwrap_or(1).max(1);
        for l in &mut links {
            l.along = l.depth as f32 / depth as f32;
        }
        let long: Vec<f32> = links.iter().map(|l| sk.world[l.i].transform_vector3(l.offset).length()).collect();
        for j in 0..links.len() {
            if sk.children(links[j].i).next().is_some() {
                continue;
            }
            // Nothing says where it ends: about as far on as the bones before it are long.
            let before = std::iter::successors(links[j].parent, |&p| links[p].parent).filter(|&p| !links[p].rigid).map(|p| long[p]).fold(0., f32::max);
            if before > 0. && long[j] > before * 1.5 {
                links[j].seen = before * 1.5 / long[j];
            }
        }
        let mut c = Self {
            kind: Default::default(),
            settings,
            colliders,
            links,
            preview: Vec::new(),
            tick_anchor: Pose::of(sk, root),
            tick_origin: sk.world_pos(0),
            anchor: Pose::of(sk, root),
            origin: sk.world_pos(0),
            phase: 0.,
            grab: None,
            meets: None,
            calm: Calm::new(std::iter::empty()),
        };
        c.look_at(sk);
        c.reset(sk);
        c
    }
    /// What is seen of a bone that ends in a point set by hand is no longer than this, metres: where it is alone, no bone before it says
    /// how long that may be. In the pose it was made in.
    pub(crate) fn ends_within(&mut self, most: f32, sk: &Skeleton) {
        for l in self.links.iter_mut().filter(|l| l.child.is_none() && !l.rigid) {
            l.seen = l.seen.min(most / l.axis.length().max(1e-6));
        }
        self.look_at(sk);
    }
    /// Its ends, and the middle on the way to each, are what tells whether it goes wild.
    fn look_at(&mut self, sk: &Skeleton) {
        let mut far = vec![0f32; self.links.len()];
        let mut own = far.clone();
        for (j, l) in self.links.iter_mut().enumerate() {
            own[j] = if l.rigid { 0. } else { sk.world[l.i].transform_vector3(l.offset).length() * l.seen };
            far[j] = l.parent.map_or(0., |p| far[p]) + own[j];
            l.looked = None;
        }
        let mut places = vec![];
        for end in 0..self.links.len() {
            if self.links[end + 1..].iter().any(|l| l.parent == Some(end)) {
                continue;
            }
            let way: Vec<_> = std::iter::successors(Some(end), |&j| self.links[j].parent).filter(|&j| own[j] > 1e-6).collect();
            let Some(&end) = way.first() else { continue };
            let off = |j: usize| (far[j] - 0.5 * far[end]).abs();
            let middle = way.iter().copied().min_by(|a, b| off(*a).total_cmp(&off(*b))).unwrap_or(end);
            for j in [end, middle] {
                self.links[j].looked.get_or_insert_with(|| {
                    places.push((far[j] / own[j], j != end));
                    places.len() - 1
                });
            }
        }
        self.calm = Calm::new(places.into_iter());
    }
    fn anchor(&self, sk: &Skeleton) -> Pose {
        Pose::of(sk, sk.parent(self.settings.root).unwrap_or(self.settings.root))
    }
    /// Held still, or free again: then it begins anew where it is.
    pub fn hold_still(&mut self, still: bool, sk: &Skeleton) {
        if self.settings.enabled == still {
            self.settings.enabled = !still;
            self.reset(sk);
        }
    }
    pub fn reset(&mut self, sk: &Skeleton) {
        self.phase = 0.;
        self.grab = None;
        self.calm.forget();
        self.anchor = self.anchor(sk);
        self.origin = sk.world_pos(0);
        self.tick_origin = self.origin;
        self.tick_anchor = self.anchor;
        for l in &mut self.links {
            l.base = Pose::of(sk, l.i);
            l.local = sk.local_rot[l.i];
            l.solved = l.base.q;
            l.axis = sk.world[l.i].transform_vector3(l.offset);
            l.tip = l.base.p + l.axis;
            l.velocity = Vec3::ZERO;
            l.stretch = 1.;
        }
    }
    /// Whether this bone is one of its own.
    pub(crate) fn moves(&self, bone: usize) -> bool {
        self.links.iter().any(|l| l.i == bone && !l.rigid)
    }
    /// Whether a hand may take it.
    pub fn grabbable(&self) -> bool {
        self.settings.enabled && self.settings.allow_grabbing != 0
    }
    /// The bones it moves, from the root on: (bone, bone it hangs from in this chain, where it begins and where what is seen of
    /// it ends).
    pub fn bones<'a>(&'a self, sk: &'a Skeleton) -> impl DoubleEndedIterator<Item = (usize, Option<usize>, Vec3, Vec3)> + 'a {
        self.links.iter().filter(|l| !l.rigid).map(|l| {
            let end = l.child.map_or_else(|| sk.world[l.i].transform_point3(l.offset * l.seen), |c| sk.world_pos(c));
            (l.i, l.parent.map(|p| self.links[p].i), sk.world_pos(l.i), end)
        })
    }
    /// How often it went wild and was calmed, since it was made.
    pub fn calmed(&self) -> usize {
        self.calm.times()
    }
    /// Whether a hand has it.
    pub(crate) fn is_held(&self) -> bool {
        self.grab.is_some()
    }
    /// Hold the far end of this bone in world space, or release with None.
    pub fn grab(&mut self, target: Option<(usize, Vec3)>) {
        self.grab = target.filter(|(_, p)| self.grabbable() && p.is_finite());
    }
    /// The whole space moved by `by`, metres: nothing of the motion changes.
    pub fn carry(&mut self, by: Vec3) {
        for l in &mut self.links {
            l.tip += by;
            l.base.p += by;
        }
        self.calm.carry(by);
        for p in [&mut self.tick_anchor.p, &mut self.tick_origin, &mut self.anchor.p, &mut self.origin] {
            *p += by;
        }
        if let Some((_, at)) = &mut self.grab {
            *at += by;
        }
    }
    /// Input is the animated pose, freshly evaluated before each call.
    pub fn step(&mut self, sk: &mut Skeleton, dt: f32) {
        let s = &self.settings;
        if !s.enabled {
            if s.reset_when_disabled {
                self.reset(sk);
            }
            return;
        }
        if self.links.is_empty() {
            return;
        }
        let anchor = self.anchor(sk);
        let origin = sk.world_pos(0);
        if !dt.is_finite() || dt < 0. || dt > 0.25 || origin.distance(self.origin) > 1.5 || anchor.p.distance(self.anchor.p) > 1.5 {
            self.reset(sk);
            return;
        }
        let before = self.phase;
        let ticks = dt * HZ;
        let total = before + ticks;
        let n = (total + 1e-5).floor() as usize;
        self.phase = (total - n as f32).max(0.);
        let mut prev = self.tick_anchor;
        let mut last_origin = self.tick_origin;

        // Only full ticks advance history. For display, interpolate from the last
        // committed tick to a provisional next tick with the latest animated pose.
        // This avoids adding a whole tick of input latency to a fast display.
        let preview = &mut self.preview;
        preview.clear();
        for k in 0..n + usize::from(self.phase > 1e-5) {
            if k == n {
                preview.clone_from(&self.links);
            }
            let t = ((k as f32 + 1. - before) / ticks).min(1.);
            let now = self.anchor.mix(anchor, t);
            let here = self.origin.lerp(origin, t);
            let dq = now.q * prev.q.inverse();
            for j in 0..self.links.len() {
                let (past, rest) = if k == n { preview.split_at_mut(j) } else { self.links.split_at_mut(j) };
                let l = &mut rest[0];
                let i = l.i;
                let parent = l.parent.map(|p| &past[p]);
                let base = l.base.mix(Pose::of(sk, i), t);
                let local = if s.is_animated { l.local.slerp(sk.local_rot[i], t).normalize() } else { sk.rest_rot[i] };
                let rot = parent.map_or_else(|| base.q * l.local.slerp(sk.local_rot[i], t).inverse() * local, |p| p.solved * local).normalize();
                let scale = sk.world_scale(i);
                let start =
                    parent.map_or(base.p, |p| if p.child == Some(i) { p.tip } else { p.tip - p.axis + p.solved * (sk.local_pos[i] * sk.world_scale(p.i)) });
                let offset = if s.is_animated { l.child.map_or(l.offset, |c| sk.local_pos[c]) } else { l.offset };
                let axis = rot * (offset * scale);
                let length = axis.length();
                if l.rigid || length < 1e-7 {
                    (l.solved, l.axis, l.tip, l.velocity) = (rot, Vec3::ZERO, start, Vec3::ZERO);
                    continue;
                }
                let u = l.along;
                let immobile = (s.immobile * s.immobile_curve.eval(u)).clamp(0., 1.);
                let delta = if s.immobile_type == 1 { here - last_origin } else { now.p + dq * (l.tip - prev.p) - l.tip };
                let old = l.tip + delta * immobile;
                let spring = (s.spring * s.spring_curve.eval(u)).clamp(0., 1.) * self.calm.keeps;
                let mut pull = (s.pull * s.pull_curve.eval(u)).clamp(0., 1.);
                let stiffness = if s.integration_type == 0 {
                    pull *= 1. - spring;
                    0.
                } else {
                    (s.stiffness * s.stiffness_curve.eval(u)).clamp(0., 1.)
                };
                let g = (s.gravity * s.gravity_curve.eval(u)).clamp(-1., 1.);
                let fall = s.gravity_falloff * s.gravity_falloff_curve.eval(u);
                let gravity = -Vec3::Y * g * (1. - fall) * length * if s.version == 0 && s.integration_type == 0 { 1. - spring } else { 1. };
                // 1.0 adds gravity to the displacement. In 1.1 it biases the
                // target direction, so a chain with zero pull does not fall.
                let goal =
                    if s.version == 0 { axis } else { (axis * (1. - g.abs() * (1. - fall)) + gravity).try_normalize().unwrap_or(axis / length) * length };
                // The simplified solver carries the spring impulse across frames.
                // The advanced solver carries actual displacement after constraints,
                // then applies pull to the predicted position (including momentum).
                let impulse = (start + goal - old) * pull + l.velocity * spring;
                let mut dir = if s.integration_type == 0 { old - start + impulse } else { (old - start + l.velocity * spring) * (1. - pull) + goal * pull };
                if s.version == 0 {
                    dir += gravity + l.axis * stiffness;
                } else {
                    dir = dir.lerp(l.axis, stiffness);
                }
                let grabbed = self.grab.filter(|(bone, _)| *bone == i);
                if let Some((_, target)) = grabbed {
                    // (Held where it is seen to end.)
                    dir = dir.lerp((target - start) / l.seen, s.grab_movement.clamp(0., 1.));
                }
                let motion = if grabbed.is_some() {
                    1.
                } else if s.version == 0 {
                    0.
                } else {
                    s.stretch_motion * s.stretch_motion_curve.eval(u)
                };
                let ratio = (dir.length() / length - 1.) * motion;
                l.stretch = 1. + ratio.clamp(-(s.max_squish * s.max_squish_curve.eval(u)).clamp(0., 1.), (s.max_stretch * s.max_stretch_curve.eval(u)).max(0.));
                let radius = s.radius * s.radius_curve.eval(u) * scale.x;
                let len = length * l.stretch;
                dir = dir.try_normalize().unwrap_or(axis / length);
                for c in s.colliders.iter().filter_map(|&id| self.colliders.get(id)).filter(|c| c.enabled) {
                    dir = collide(sk, c, start, dir, len, radius);
                }
                let ref_dir = axis / length;
                if s.limit_type != 0 {
                    dir = limit(s, u, rot, ref_dir, dir);
                }
                if let Some(m) = &self.meets {
                    dir = m.turn(j, start, dir, len * l.seen);
                }
                // As the animation alone would have it.
                let way = || base.q * (offset * scale) / length;
                if self.calm.led > 1e-3 && self.grab.is_none() {
                    dir = dir.lerp(way(), self.calm.led).try_normalize().unwrap_or_else(way);
                }
                if let Some(place) = l.looked.filter(|_| k < n) {
                    self.calm.look(place, base.p + way() * (length * l.seen), start + dir * (len * l.seen), length * l.seen, self.grab.is_some());
                }
                let turn = arc(ref_dir, dir);
                l.solved = (turn * rot).normalize();
                l.axis = (turn * axis) * l.stretch;
                l.tip = start + l.axis;
                l.velocity = if s.integration_type == 0 { impulse + if s.version == 0 { gravity } else { Vec3::ZERO } } else { l.tip - old };
            }
            if k < n {
                prev = now;
                last_origin = here;
                if self.calm.stops(1. / HZ) {
                    self.links.iter_mut().for_each(|l| l.velocity = Vec3::ZERO);
                }
            }
        }
        self.tick_anchor = prev;
        self.tick_origin = last_origin;
        for (j, l) in self.links.iter_mut().enumerate() {
            let i = l.i;
            let q = sk.parent(i).map_or(Quat::IDENTITY, |p| sk.world_rot[p]);
            let current = Pose::of(sk, i);
            l.base = current;
            l.local = sk.local_rot[i];
            let solved = preview.get(j).map_or(l.solved, |p| l.solved.slerp(p.solved, self.phase).normalize());
            sk.local_rot[i] = (q.inverse() * solved).normalize();
            if let Some(c) = l.child {
                sk.local_pos[c] *= preview.get(j).map_or(l.stretch, |p| l.stretch + (p.stretch - l.stretch) * self.phase);
            }
            sk.world_rot[i] = solved;
        }
        self.anchor = anchor;
        self.origin = origin;
        sk.update_from(s.root);
    }
}

fn arc(a: Vec3, b: Vec3) -> Quat {
    let d = a.dot(b);
    if d > 0.999999 {
        Quat::IDENTITY
    } else if d < -0.999999 {
        Quat::from_rotation_arc(a, b)
    } else {
        let cross = a.cross(b);
        Quat::from_xyzw(cross.x, cross.y, cross.z, 1. + d).normalize()
    }
}
fn limit(s: &PhysBoneSettings, u: f32, rot: Quat, axis: Vec3, dir: Vec3) -> Vec3 {
    let r = s.limit_rotation * Vec3::new(s.limit_rotation_x_curve.eval(u), s.limit_rotation_y_curve.eval(u), s.limit_rotation_z_curve.eval(u));
    let space = rot * arc(Vec3::Y, rot.inverse() * axis) * Quat::from_euler(EulerRot::ZXY, r.z.to_radians(), r.x.to_radians(), r.y.to_radians());
    let max = (s.max_angle_x * s.max_angle_x_curve.eval(u)).clamp(0., 180.).to_radians();
    if s.limit_type == 1 {
        let center = space * Vec3::Y;
        let dot = center.dot(dir);
        if dot >= max.cos() {
            return dir;
        }
        return center * max.cos() + (dir - center * dot).try_normalize().unwrap_or(space * Vec3::Z) * max.sin();
    }
    let v = space.inverse() * dir;
    let z = if s.limit_type == 2 { 0. } else { (s.max_angle_z * s.max_angle_z_curve.eval(u)).clamp(0., 90.).to_radians() };
    space * Quat::from_rotation_x(v.z.atan2(v.y).clamp(-max, max)) * Quat::from_rotation_z((-v.x.clamp(-1., 1.).asin()).clamp(-z, z)) * Vec3::Y
}
fn collide(sk: &Skeleton, c: &ColliderSettings, start: Vec3, dir: Vec3, len: f32, radius: f32) -> Vec3 {
    let center = sk.world[c.root].transform_point3(c.position);
    let normal = sk.world_rot[c.root] * c.rotation * Vec3::Y;
    let tip = start + dir * len;
    let scale = sk.world_scale(c.root).x;
    let corrected = if c.shape_type == 2 {
        tip + normal * (radius - (tip - center).dot(normal)).max(0.)
    } else {
        let h = if c.shape_type == 1 { (c.height * 0.5 - c.radius).max(0.) * scale } else { 0. };
        let near = center + normal * (tip - center).dot(normal).clamp(-h, h);
        let d = tip - near;
        let dist = if c.inside_bounds { d.length().min((c.radius * scale - radius).max(0.)) } else { d.length().max(c.radius * scale + radius) };
        near + d.try_normalize().unwrap_or(Vec3::X) * dist
    };
    (corrected - start).try_normalize().unwrap_or(dir)
}
