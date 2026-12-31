//! What goes with the body when a hand moves it: a flame over a palm, a cup between two hands, a line from a rod's tip. An animation
//! places such things by its own sums, which know of no hand that pulls. So they are put where the body has come to: each keeps the
//! place it has on the part that carries it. What stands on the ground stays.
use super::spring::Spring;
use crate::frame::{Frame, Space};
use crate::fx::{Anchor, Fx};
use crate::gaze::Gaze;
use crate::rig::{Part, Rig};
use crate::skeleton::Skeleton;
use glam::{Quat, Vec3};

/// How something goes with a part of the body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    /// In the air by it: it follows, a little late, and stays the right way up.
    Floats,
    /// As if in its grip.
    Held,
    /// It is what one sits on: held, and no hand that has a hold of it as well takes it away from under one.
    Seat,
    /// From a tip: all that is in the air goes with that (the first point of the first ribbon), less and less down to the ground.
    Line,
    /// What this hand has is its alone, however near it comes to what the other one has: a glass over the bag that arm carries.
    Own,
}
/// One thing to say: what is loose and no farther than `within` (hip heights) from `by` goes with it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hang {
    pub by: Part,
    pub within: f32,
    pub how: How,
}
impl Hang {
    pub const fn floats(by: Part, within: f32) -> Self {
        Self { by, within, how: How::Floats }
    }
    pub const fn held(by: Part, within: f32) -> Self {
        Self { by, within, how: How::Held }
    }
    pub const fn seat(by: Part, within: f32) -> Self {
        Self { by, within, how: How::Seat }
    }
    pub const fn line(by: Part) -> Self {
        Self { by, within: 2.5, how: How::Line }
    }
    /// It touches things, and never has one in it: a card on the wall stays there when the hand is taken away.
    pub const fn empty(hand: Part) -> Self {
        Self { by: hand, within: 0.0, how: How::Own }
    }
    pub const fn own(hand: Part) -> Self {
        Self { by: hand, within: 0.10, how: How::Own }
    }
}

/// The body as the animation alone has it, beside the one that is touched.
#[derive(Clone, Debug)]
pub(crate) struct Plain {
    skel: Skeleton,
    gaze: Gaze,
    /// How far each part that something floats by has been moved; what floats follows on a spring.
    floats: Vec<(Part, Spring<Vec3>)>,
    /// The frame's props and meshes, and how much of each a hand has.
    boxes: Vec<(Option<Part>, Box3)>,
    grips: Vec<[f32; 2]>,
    /// Whether a hand has something in it; and whether that is the same thing.
    pub holds: [bool; 2],
    pub together: bool,
}

/// From where a thing is on the untouched body to where it is on this one.
#[derive(Clone, Copy)]
struct Moved {
    from: Vec3,
    to: Vec3,
    turn: Quat,
}
impl Moved {
    fn place(&self, p: Vec3) -> Vec3 {
        self.to + self.turn * (p - self.from)
    }
}

/// A thing's box: middle, turn, half its size.
type Box3 = (Vec3, Quat, Vec3);

fn away(b: &Box3, p: Vec3) -> f32 {
    ((b.1.inverse() * (p - b.0)).abs() - b.2).max(Vec3::ZERO).length()
}
/// How far two boxes are from each other: from the nearest point of one to the nearest of the other, and back.
fn gap(a: &Box3, b: &Box3) -> f32 {
    let on = |b: &Box3, p: Vec3| b.0 + b.1 * (b.1.inverse() * (p - b.0)).clamp(-b.2, b.2);
    let mut p = on(a, b.0);
    let mut q = on(b, p);
    for _ in 0..4 {
        p = on(a, q);
        q = on(b, p);
    }
    p.distance(q)
}
fn prop_turn(t: Vec3) -> Quat {
    Quat::from_rotation_y(t.x.to_radians()) * Quat::from_rotation_x(t.y.to_radians()) * Quat::from_rotation_z(-t.z.to_radians())
}

fn loose(on: Option<Part>) -> bool {
    matches!(on, None | Some(Part::Chest | Part::UpperChest))
}
fn stood(rig: &Rig, s: &Skeleton, on: Option<Part>, pos: Vec3, turn: Quat) -> (Vec3, Quat) {
    on.map_or((pos, turn), |p| {
        let (o, q) = rig.part(s, p);
        (o / rig.unit + q * pos, q * turn)
    })
}

impl Plain {
    pub fn new(skel: &Skeleton, gaze: &Gaze) -> Self {
        Self { skel: skel.clone(), gaze: *gaze, floats: vec![], boxes: vec![], grips: vec![], holds: [false; 2], together: false }
    }

    /// The untouched body a moment on.
    pub fn pose(&mut self, rig: &Rig, f: &Frame, dt: f32) {
        let gaze = &mut self.gaze;
        rig.apply_with(&mut self.skel, f, |want| gaze.step(want, dt));
        self.look(rig, f);
    }

    /// What its hands have a hold of.
    fn look(&mut self, rig: &Rig, f: &Frame) {
        let palms = [Part::HandL, Part::HandR].map(|h| self.at(rig, h));
        let low = f.root.pos.y + 0.92 + f.pose.hips.y.min(0.0);
        self.boxes.clear();
        self.boxes.extend(f.props.iter().map(|p| {
            let (o, q) = stood(rig, &self.skel, p.on, p.pos, prop_turn(p.turn));
            (p.on, (o, q, p.size.abs() * 0.5))
        }));
        self.boxes.extend(f.meshes.iter().map(|m| {
            let [a, b] = m.mesh.bounds();
            let (o, q) = stood(rig, &self.skel, m.on, m.pos + m.turn * ((a + b) * 0.5 * m.size), m.turn);
            (m.on, (o, q, ((b - a) * 0.5 * m.size).abs()))
        }));
        let there = |i: usize| f.props.get(i).map_or_else(|| f.meshes[i - f.props.len()].opacity, |p| p.opacity) > 0.02;
        let n = self.boxes.len();
        // (0 and 1: what only the left and only the right hand has.)
        let own: Vec<Option<usize>> = self
            .boxes
            .iter()
            .map(|(_, b)| {
                f.touched.hangs.iter().filter(|h| h.how == How::Own).find_map(|h| {
                    let k = usize::from(h.by == Part::HandR);
                    (away(b, palms[k]) < h.within && b.0.distance(palms[k]) < 0.16).then_some(k)
                })
            })
            .collect();
        let alone = f.touched.hangs.iter().filter(|h| h.how == How::Own).fold([false; 2], |a, h| [a[0] || h.by == Part::HandL, a[1] || h.by == Part::HandR]);
        // What is in one piece: a phone is ten boxes, and what one hand has of any of them it has of all.
        let mut piece: Vec<usize> = (0..n).collect();
        for i in 0..n {
            for k in 0..i {
                let (a, b) = (&self.boxes[i], &self.boxes[k]);
                if a.0 == b.0 && own[i] == own[k] && loose(a.0) && there(i) && there(k) && (away(&a.1, b.1.0) - b.1.2.max_element()).min(away(&b.1, a.1.0) - a.1.2.max_element()) < 0.015 && gap(&a.1, &b.1) < 0.015 {
                    let (from, to) = (piece[i], piece[k]);
                    piece.iter_mut().for_each(|p| if *p == from { *p = to });
                }
            }
        }
        self.grips.clear();
        self.grips.resize(n, [0.0; 2]);
        for i in 0..n {
            let (on, b) = &self.boxes[i];
            let broad = b.2.to_array().iter().filter(|h| **h > 0.26).count() > 1;
            if !loose(*on) || broad || !there(i) || (on.is_none() && b.0.y < low) {
                continue;
            }
            let mut g = palms.map(|p| 1.0 - crate::anim::smooth((away(b, p) - 0.045) / 0.09));
            for h in 0..2 {
                if alone[h] && own[i] != Some(h) || own[i] == Some(1 - h) {
                    g[h] = 0.0;
                }
            }
            for k in 0..n {
                if piece[k] == piece[i] {
                    self.grips[k] = [0, 1].map(|h| self.grips[k][h].max(g[h]));
                }
            }
        }
        let worn = |h: Part| self.boxes.iter().enumerate().any(|(i, b)| b.0 == Some(h) && there(i));
        self.holds = [0, 1].map(|h| worn([Part::HandL, Part::HandR][h]) || self.grips.iter().any(|g| g[h] > 0.4));
        self.together = self.grips.iter().any(|g| g[0].min(g[1]) > 0.4);
    }
    /// How the animation has a hand turned: fingers and palm, stage axes.
    pub fn turned(&self, rig: &Rig, f: &Frame, k: usize) -> Option<[Vec3; 2]> {
        let h = &f.hands[k];
        (h.hold > 0.5 && h.turn > 0.3).then(|| {
            let q = match f.hand_space[k] {
                Space::Stage => Quat::IDENTITY,
                Space::Root => f.root.rot(),
                Space::Hips => rig.part(&self.skel, Part::Hips).1,
                Space::Chest => rig.part(&self.skel, Part::UpperChest).1,
                Space::Head => rig.part(&self.skel, Part::Head).1,
            };
            [q * h.fingers, q * h.palm]
        })
    }
    /// Where a part of it is, hip heights.
    pub fn at(&self, rig: &Rig, p: Part) -> Vec3 {
        rig.part(&self.skel, p).0 / rig.unit
    }

    fn moved(&self, rig: &Rig, s: &Skeleton, p: Part) -> Moved {
        let ((a, qa), (b, qb)) = (rig.part(&self.skel, p), rig.part(s, p));
        Moved { from: a / rig.unit, to: b / rig.unit, turn: (qb * qa.inverse()).normalize() }
    }

    /// Everything the frame has on the touched body `s`. `lifts`: what floats goes that much further.
    pub fn hang(&mut self, f: &mut Frame, rig: &Rig, s: &Skeleton, lifts: Vec3, dt: f32) {
        let u = rig.unit;
        let hangs = f.touched.hangs;
        let hands = [Part::HandL, Part::HandR].map(|p| self.moved(rig, s, p));
        if self.boxes.len() != f.props.len() + f.meshes.len() {
            return;
        }
        let gripped = |w: [f32; 2], p: Vec3, q: Quat| -> (Vec3, Quat) {
            let (all, most) = (w[0] + w[1], w[0].max(w[1]));
            if most <= 0.0 {
                return (p, q);
            }
            let to = (hands[0].place(p) * w[0] + hands[1].place(p) * w[1]) / all;
            let turn = hands[0].turn.slerp(hands[1].turn, w[1] / all);
            // Between two hands it lies as they lie to each other.
            let line = |f: fn(&Moved) -> Vec3| (f(&hands[1]) - f(&hands[0])).normalize_or(Vec3::X);
            let across = Quat::from_rotation_arc(line(|m| m.from), line(|m| m.to));
            let mid = |f: fn(&Moved) -> Vec3| (f(&hands[0]) + f(&hands[1])) * 0.5;
            let both = w[0].min(w[1]) / most;
            let to = to.lerp(mid(|m| m.to) + across * (p - mid(|m| m.from)), both);
            let turn = turn.slerp(across, both);
            (p.lerp(to, most), Quat::IDENTITY.slerp(turn, most) * q)
        };

        // What the animation says of its loose things.
        for h in hangs.iter().filter(|h| h.how == How::Floats) {
            let to = {
                let m = self.moved(rig, s, h.by);
                m.to - m.from + lifts
            };
            match self.floats.iter_mut().find(|x| x.0 == h.by) {
                Some(x) => x.1.toward(to, 15.0, 0.62, dt),
                None => self.floats.push((h.by, Spring { x: to, v: Vec3::ZERO })),
            }
        }
        let tip = f.fx.iter().find_map(|x| if let Fx::Ribbon(r) | Fx::Line(r, ..) = x { r.points.first().map(|p| p.0) } else { None });
        let ways: Vec<_> = hangs
            .iter()
            .filter(|h| h.how != How::Own)
            .map(|h| (*h, self.moved(rig, s, h.by), self.floats.iter().find(|x| x.0 == h.by).map_or(Vec3::ZERO, |x| x.1.x)))
            .collect();
        // (The nearest one has it, by how far each of them reaches; from one to the next without a jump.)
        let told = |p: Vec3, part: f32| -> Option<(Vec3, Quat)> {
            let (mut all, mut most, mut by, mut turned) = (0.0f32, 0.0f32, Vec3::ZERO, Quat::IDENTITY);
            for (h, m, floats) in &ways {
                let far = p.distance(m.from) / h.within;
                let near = 1.0 - crate::anim::smooth((far - 0.5) / 0.5);
                let (w, to, turn) = match h.how {
                    How::Floats => (near, p + *floats, Quat::IDENTITY),
                    How::Held | How::Seat => (near, m.place(p), m.turn),
                    How::Own => continue,
                    How::Line => {
                        let Some(tip) = tip else { continue };
                        // As much of it as the end of the line is in the air, and all of it at the tip.
                        let air = crate::anim::smooth((p.y - f.root.pos.y - 0.10) / 0.35);
                        (1.0f32.min(part + (1.0 - part) * air), p + m.place(tip) - tip, Quat::IDENTITY)
                    }
                };
                if w > 0.0 {
                    let v = w * (far + 0.05).powi(-6);
                    all += v;
                    most = most.max(w);
                    by += (to - p) * v;
                    turned = turned.slerp(turn, v / all);
                }
            }
            (all > 0.0).then(|| (p + by / all * most, Quat::IDENTITY.slerp(turned, most)))
        };
        let back = |on: Option<Part>, p: Vec3, q: Quat| {
            on.map_or((p, q), |part| {
                let (o, r) = rig.part(s, part);
                (r.inverse() * (p - o / u), r.inverse() * q)
            })
        };
        let (props, meshes) = (f.props.len(), f.meshes.len());
        let seated = hangs.iter().any(|h| h.how == How::Seat);
        for i in 0..props + meshes {
            let on = &self.boxes[i].0;
            if !loose(*on) {
                continue;
            }
            let w = if seated && on.is_none() { [0.0; 2] } else { self.grips[i] };
            let (pos, turn) = if i < props { (f.props[i].pos, prop_turn(f.props[i].turn)) } else { (f.meshes[i - props].pos, f.meshes[i - props].turn) };
            let (at, q) = stood(rig, &self.skel, *on, pos, turn);
            let (at, q) = if w[0].max(w[1]) > 0.0 {
                // From where the chest has it to where the hands do.
                let most = w[0].max(w[1]);
                let (h, hq) = gripped(w.map(|x| x / most), at, q);
                let (c, cq) = on.map_or((at, q), |p| {
                    let m = self.moved(rig, s, p);
                    (m.place(at), m.turn * q)
                });
                (c.lerp(h, most), cq.slerp(hq, most))
            } else if on.is_none() {
                let Some((to, turn)) = told(at, 0.0) else { continue };
                (to, turn * q)
            } else {
                continue;
            };
            let (at, q) = back(*on, at, q);
            if i < props {
                let p = &mut f.props[i];
                p.pos = at;
                if q.angle_between(turn) > 1e-3 {
                    let (y, x, z) = q.to_euler(glam::EulerRot::YXZ);
                    p.turn = Vec3::new(y.to_degrees(), x.to_degrees(), -z.to_degrees());
                }
            } else {
                let m = &mut f.meshes[i - props];
                (m.pos, m.turn) = (at, q);
            }
        }
        let anchored = |a: &mut Anchor| match a {
            Anchor::At(p) => {
                if let Some((to, _)) = told(*p, 0.0) {
                    *p = to;
                }
            }
            // Steam over a cup that hands have.
            Anchor::On(on @ (Part::Chest | Part::UpperChest), o) => {
                let (at, _) = stood(rig, &self.skel, Some(*on), *o, Quat::IDENTITY);
                // (Of the nearest thing in a hand.)
                let near = self.boxes.iter().zip(&self.grips).filter(|(b, g)| b.0 == Some(*on) && g[0].max(g[1]) > 0.0).map(|(b, g)| (away(&b.1, at), *g));
                let w = near.min_by(|a, b| a.0.total_cmp(&b.0)).map_or([0.0; 2], |(d, g)| g.map(|g| g * (1.0 - crate::anim::smooth((d - 0.08) / 0.1))));
                let most = w[0].max(w[1]);
                if most > 0.0 {
                    let h = gripped(w.map(|x| x / most), at, Quat::IDENTITY).0;
                    let c = self.moved(rig, s, *on).place(at);
                    *o = back(Some(*on), c.lerp(h, most), Quat::IDENTITY).0;
                }
            }
            Anchor::On(..) => {}
        };
        for x in &mut f.fx {
            match x {
                Fx::Sprite(s) => anchored(&mut s.at),
                Fx::Emit(e) => anchored(&mut e.at),
                Fx::Ribbon(r) | Fx::Line(r, ..) if !ways.is_empty() => {
                    let n = r.points.len().max(2) - 1;
                    for (i, p) in r.points.iter_mut().enumerate() {
                        if let Some((to, _)) = told(p.0, 1.0 - i as f32 / n as f32) {
                            p.0 = to;
                        }
                    }
                }
                _ => {}
            }
        }
        if f.light.lamp_color.max_element() > 0.0
            && let Some((to, _)) = told(f.light.lamp, 0.0)
        {
            f.light.lamp = to;
        }
    }
}
