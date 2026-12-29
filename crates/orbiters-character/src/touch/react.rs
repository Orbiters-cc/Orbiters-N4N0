//! What it does about it. Each is a little animation over whatever the character is doing: it says what is added to the pose, which
//! arm it takes for itself, what the face does and where it looks; the arms it does not name go on as they were. All of them are
//! written for any body, standing or sitting; what needs the feet says so.
use super::Spot;
use crate::anim::*;
use crate::acts::kit::hand;
use crate::ctx::Ctx;
use crate::frame::{Frame, Hand, Root, Space};
use crate::pose::{Arm, Face, Fingers, J, Pose, Tail, fingers, j};
use glam::{Vec3, vec3};
use std::f32::consts::TAU;

/// From here on it has had enough.
pub const ENOUGH: f32 = 8.6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mood {
    Friendly,
    /// Again and again: it looks at who does that.
    Looks,
    Shoos,
    Enough,
    Forgives,
    /// Let go after a pull, and after one that made it stagger.
    Pulled,
    Staggered,
}

/// Which arms it needs, by where it was touched. A hand that holds something is never taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arms {
    None,
    Any,
    Same,
    Other,
    Both,
    /// That one, or both, whatever they have in them: for the animation's own, which know what that is.
    Left,
    Right,
    Busy,
}

#[derive(Clone, Copy, Debug)]
pub struct Reaction {
    pub id: &'static str,
    /// None: anywhere.
    pub spots: &'static [Spot],
    pub mood: Mood,
    pub arms: Arms,
    /// Only on its own feet.
    pub stands: bool,
    /// It turns round: only where the animation stays about where it is.
    pub turns: bool,
    /// Only with a shoulder on something, and to that first of all.
    pub leans: bool,
    pub len: f32,
    pub comes: f32,
    pub goes: f32,
    pub make: fn(&Moment) -> Does,
    /// What it does to the rest of the frame, `share` 0 to 1, once everything is where the body has it: sparks, a flame that flares.
    pub more: Option<fn(&Moment, f32, &mut Frame)>,
    /// Only for the so-many-th touch in a row, from and to.
    pub nth: [u32; 2],
    /// Listed by an animation as its own, and written for any body and any seat like the common ones.
    pub shared: bool,
}
impl Reaction {
    /// One of an animation's own to a click on one of `spots` (none: anywhere).
    pub const fn click(id: &'static str, spots: &'static [Spot], arms: Arms, len: f32, make: fn(&Moment) -> Does) -> Self {
        r(id, spots, Mood::Friendly, arms, len, make)
    }
    /// One of an animation's own to a pull, when it is let go.
    pub const fn pulled(id: &'static str, spots: &'static [Spot], arms: Arms, len: f32, make: fn(&Moment) -> Does) -> Self {
        r(id, spots, Mood::Pulled, arms, len, make)
    }
    pub const fn with(self, more: fn(&Moment, f32, &mut Frame)) -> Self {
        Self { more: Some(more), ..self }
    }
    pub const fn nth(self, from: u32, to: u32) -> Self {
        Self { nth: [from, to], ..self }
    }
    /// Written for any of the animations: what is under it stays under it.
    pub const fn shared(self) -> Self {
        Self { shared: true, ..self }
    }
    /// Only while it stands on its feet.
    pub const fn standing(self) -> Self {
        Self { stands: true, ..self }
    }
    /// How long it takes to come and to go.
    pub const fn eased(self, comes: f32, goes: f32) -> Self {
        Self { comes, goes, ..self }
    }
}

/// What a reaction knows.
pub struct Moment<'a> {
    pub t: f32,
    /// The side it was touched on: -1 left, 1 right.
    pub side: f32,
    /// The arm it may take.
    pub arm: Option<usize>,
    pub free: [bool; 2],
    pub ctx: &'a Ctx,
    /// Who does that: the mouse, or the person at the screen.
    pub you: Vec3,
    pub stands: bool,
    /// Its shoulder was on something when this began.
    pub leans: bool,
    /// Where it stands now, steps and turns of its own with it.
    pub root: Root,
    /// Its palms, stage space, a moment ago (in `more`: now).
    pub palms: [Vec3; 2],
    /// How many touches in a row this one is.
    pub nth: u32,
}

/// What it does to a frame.
#[derive(Clone, Copy, Debug)]
pub struct Does {
    pub add: Pose,
    /// An arm in place of the animation's, as much as `arm_k`; and a goal for its hand.
    pub arms: [Arm; 2],
    pub arm_k: [f32; 2],
    pub hands: [Option<(Space, Hand)>; 2],
    pub face: Face,
    pub face_k: f32,
    pub look: Option<Vec3>,
    pub look_k: f32,
    pub head: f32,
    pub cross: f32,
    /// Heels up +, toes up -, of feet that stand.
    pub toes: [f32; 2],
    /// Turned on its feet, degrees.
    pub turned: f32,
    /// Walked away from its place, its own axes as the animation has them.
    pub goes: Vec3,
    /// The animation's own hands moved from where it has them, its own axes; what they hold comes along.
    pub nudge: [Vec3; 2],
    /// What floats by it moved further, its own axes.
    pub lifts: Vec3,
}
impl Default for Does {
    fn default() -> Self {
        Self {
            add: Pose::default(),
            arms: [Arm::default(); 2],
            arm_k: [0.0; 2],
            hands: [None; 2],
            face: Face::default(),
            face_k: 1.0,
            look: None,
            look_k: 1.0,
            head: 0.75,
            cross: 0.0,
            toes: [0.0; 2],
            turned: 0.0,
            goes: Vec3::ZERO,
            nudge: [Vec3::ZERO; 2],
            lifts: Vec3::ZERO,
        }
    }
}
impl Does {
    pub fn at(look: Vec3, face: Face) -> Self {
        Self { look: Some(look), face, ..Self::default() }
    }
    pub fn torso(mut self, a: J) -> Self {
        self.add = self.add.torso(a);
        self
    }
    pub fn gaze(mut self, a: J) -> Self {
        self.add = self.add.gaze(a);
        self
    }
    pub fn hips(mut self, x: f32, y: f32, z: f32) -> Self {
        self.add.hips += vec3(x, y, z);
        self
    }
    pub fn shrug(mut self, by: f32) -> Self {
        self.add.arm_l.shrug += by;
        self.add.arm_r.shrug += by;
        self
    }
    /// One shoulder and the other.
    pub fn add_shrugs(mut self, left: f32, right: f32) -> Self {
        self.add.arm_l.shrug += left;
        self.add.arm_r.shrug += right;
        self
    }
    pub fn tail(mut self, t: Tail) -> Self {
        self.add.tail += t;
        self
    }
    /// A hand taken to a goal, `share` of the way.
    pub fn arm(mut self, k: usize, share: f32, fingers: Fingers, space: Space, goal: Hand) -> Self {
        self.arm_k[k] = share;
        self.arms[k] = Arm { fingers, ..stand::relaxed().arm_l };
        self.hands[k] = Some((space, Hand { turn: 1.0, ..goal }));
        self
    }
    /// An arm by its angles.
    pub fn loose(mut self, k: usize, share: f32, a: Arm) -> Self {
        self.arm_k[k] = share;
        self.arms[k] = a;
        self
    }
    pub fn nudge(mut self, k: usize, by: Vec3) -> Self {
        self.nudge[k] += by;
        self
    }
    pub fn lifts(mut self, by: Vec3) -> Self {
        self.lifts += by;
        self
    }
}
pub fn sg(k: usize) -> f32 {
    if k == 0 { -1.0 } else { 1.0 }
}
/// Out and back within a..b.
pub fn on(t: f32, a: f32, b: f32, ramp: f32) -> f32 {
    window(t, a, b, ramp)
}
fn sin(turns: f32) -> f32 {
    (turns * TAU).sin()
}
/// A place in its own axes from the ground under it.
pub fn own(m: &Moment, p: Vec3) -> Vec3 {
    m.root.point(p)
}
pub fn wag(t: f32, k: f32) -> Tail {
    Tail { sway: 34.0 * sin(t * 2.6) * k, side: 12.0 * sin(t * 2.6 + 0.12) * k, curl: 10.0 * k, ..Tail::default() }
}

use Spot::*;
const HEADS: &[Spot] = &[Head, EarL, EarR];
const EARS: &[Spot] = &[EarL, EarR];
const SHOULDERS: &[Spot] = &[ShoulderL, ShoulderR, ArmL, ArmR];
const ARMS: &[Spot] = &[HandL, HandR, ArmL, ArmR];
const HANDS: &[Spot] = &[HandL, HandR];

const fn r(id: &'static str, spots: &'static [Spot], mood: Mood, arms: Arms, len: f32, make: fn(&Moment) -> Does) -> Reaction {
    Reaction { id, spots, mood, arms, stands: false, turns: false, leans: false, len, comes: 0.24, goes: 0.5, make, more: None, nth: [1, u32::MAX], shared: false }
}

pub const REACTIONS: &[Reaction] = &[
    r("nuzzles", &[Head], Mood::Friendly, Arms::None, 2.5, nuzzles),
    r("shakes-it-off", &[Head, EarL, EarR], Mood::Friendly, Arms::None, 1.9, shakes_it_off),
    r("looks-up", &[Head], Mood::Friendly, Arms::None, 2.2, looks_up),
    r("fixes-its-hair", &[Head], Mood::Friendly, Arms::Any, 2.5, fixes_its_hair),
    r("sneezes", &[Nose], Mood::Friendly, Arms::None, 2.6, sneezes),
    r("blep", &[Nose, Head], Mood::Friendly, Arms::None, 2.0, blep),
    r("boops-back", &[Nose, Chest], Mood::Friendly, Arms::Any, 2.3, boops_back),
    r("rubs-its-ear", EARS, Mood::Friendly, Arms::Same, 2.4, rubs_its_ear),
    r("ear-flicks", EARS, Mood::Friendly, Arms::None, 1.8, ear_flicks),
    r("glances", SHOULDERS, Mood::Friendly, Arms::None, 2.2, glances_there),
    r("brushes-it-off", &[ShoulderL, ShoulderR], Mood::Friendly, Arms::Other, 2.4, brushes_it_off),
    r("bumps-back", SHOULDERS, Mood::Friendly, Arms::None, 1.9, bumps_back),
    r("giggles", &[Chest, Back, ArmL, ArmR], Mood::Friendly, Arms::None, 2.2, giggles),
    r("me", &[Chest], Mood::Friendly, Arms::Any, 2.5, me),
    r("puffs-up", &[Chest], Mood::Friendly, Arms::None, 2.4, puffs_up),
    r("waves", ARMS, Mood::Friendly, Arms::Same, 2.4, waves),
    r("shakes-its-hand", HANDS, Mood::Friendly, Arms::Same, 1.9, shakes_its_hand),
    r("high-five", ARMS, Mood::Friendly, Arms::Same, 2.2, high_five),
    r("looks-behind", &[Back, Tail], Mood::Friendly, Arms::None, 2.4, looks_behind),
    r("on-its-toes", &[Back, Tail], Mood::Friendly, Arms::None, 1.9, on_its_toes),
    r("tail-wags", &[Tail, Head], Mood::Friendly, Arms::None, 2.2, tail_wags),
    r("tail-away", &[Tail], Mood::Friendly, Arms::None, 2.2, tail_away),
    r("winks", &[Chest, HandL, HandR, ShoulderL, ShoulderR], Mood::Friendly, Arms::None, 1.7, winks),
    r("wonders", &[Head, Chest, Back, HandL, HandR, Tail], Mood::Friendly, Arms::None, 2.0, wonders),
    r("leans-into-it", HEADS, Mood::Friendly, Arms::None, 3.0, leans_into_it),
    r("looks-the-wrong-way", &[Back, ShoulderL, ShoulderR, Tail], Mood::Friendly, Arms::None, 2.9, looks_the_wrong_way),
    r("chin-up", &[Nose, Chest], Mood::Friendly, Arms::None, 2.5, chin_up),
    r("bounces", &[Chest, Back, HandL, HandR], Mood::Friendly, Arms::None, 2.1, bounces),
    r("shivers", &[Back, Tail, EarL, EarR], Mood::Friendly, Arms::None, 2.0, shivers),
    r("thinks", &[Head, Chest], Mood::Friendly, Arms::Any, 3.0, thinks),
    r("salutes", &[Head, ShoulderL, ShoulderR, HandL, HandR], Mood::Friendly, Arms::Any, 2.5, salutes),
    r("rolls-its-eyes", &[], Mood::Looks, Arms::None, 2.4, rolls_its_eyes),
    Reaction { stands: true, ..r("taps-its-foot", &[], Mood::Looks, Arms::None, 3.0, taps_its_foot) },
    r("covers-its-ears", HEADS, Mood::Shoos, Arms::Both, 2.8, covers_its_ears),
    Reaction { comes: 0.36, goes: 0.55, ..r("hands-on-hips", &[], Mood::Looks, Arms::Both, 3.4, hands_on_hips) },
    Reaction { comes: 0.34, goes: 0.55, ..r("a-hand-on-its-hip", &[], Mood::Looks, Arms::Any, 3.0, a_hand_on_its_hip) },
    r("wags-a-finger", &[], Mood::Looks, Arms::Any, 2.5, wags_a_finger),
    r("raises-a-brow", &[], Mood::Looks, Arms::None, 2.4, raises_a_brow),
    r("covers-its-head", HEADS, Mood::Looks, Arms::Both, 2.4, covers_its_head),
    r("shoos", &[], Mood::Shoos, Arms::Any, 2.5, shoos),
    Reaction { comes: 0.36, goes: 0.55, ..r("crosses-its-arms", &[], Mood::Shoos, Arms::Both, 3.2, crosses_its_arms) },
    r("puffs-its-cheeks", &[], Mood::Shoos, Arms::None, 2.6, puffs_its_cheeks),
    r("shakes-its-head", &[], Mood::Shoos, Arms::None, 2.0, shakes_its_head),
    Reaction { stands: true, turns: true, comes: 0.4, goes: 0.7, ..r("turns-its-back", &[], Mood::Enough, Arms::None, 7.6, turns_its_back) },
    Reaction { leans: true, comes: 0.4, goes: 0.7, ..r(super::SULKS, &[], Mood::Enough, Arms::None, 5.6, sulks_on_the_wall) },
    Reaction { comes: 0.4, goes: 0.7, ..r("looks-away", &[], Mood::Enough, Arms::None, 4.6, looks_away) },
    r("sighs", &[], Mood::Forgives, Arms::None, 2.4, sighs),
    Reaction { comes: 0.34, goes: 0.55, ..r("shrugs", &[], Mood::Forgives, Arms::Both, 2.5, shrugs) },
    r("rolls-its-shoulders", &[], Mood::Pulled, Arms::None, 2.2, rolls_its_shoulders),
    r("shakes-out-its-hand", ARMS, Mood::Pulled, Arms::Same, 1.9, shakes_its_hand),
    r("rubs-that-ear", EARS, Mood::Pulled, Arms::Same, 2.4, rubs_its_ear),
    r("shakes-itself", &[Head, Nose, EarL, EarR], Mood::Pulled, Arms::None, 1.9, shakes_it_off),
    r("sees-to-its-tail", &[Tail], Mood::Pulled, Arms::None, 2.4, looks_behind),
    r("tail-is-its-own", &[Tail], Mood::Pulled, Arms::None, 2.2, tail_away),
    r("smooths-itself", &[Chest, Back, ShoulderL, ShoulderR], Mood::Pulled, Arms::Any, 2.4, smooths_itself),
    r("stretches-its-neck", &[], Mood::Pulled, Arms::None, 2.8, stretches_its_neck),
    r("laughs-at-it", &[], Mood::Pulled, Arms::None, 2.2, giggles),
    r("wipes-its-brow", &[], Mood::Staggered, Arms::Any, 2.6, wipes_its_brow),
    r("is-dizzy", &[], Mood::Staggered, Arms::None, 2.6, is_dizzy),
    r("found-its-feet", &[], Mood::Staggered, Arms::None, 2.2, found_its_feet),
    r("meant-to-do-that", &[], Mood::Staggered, Arms::Both, 2.6, meant_to_do_that),
];

/// The head goes along with the hand, eyes shut. The hand is gone: one eye opens. More?
fn leans_into_it(m: &Moment) -> Does {
    let t = m.t;
    let k = on(t, 0.05, 1.75, 0.45);
    let asks = on(t, 1.6, 2.7, 0.25);
    let mut face = Face::default().smile(0.75 * k + 0.35 * asks).ears(0.0, 0.6 * k, 0.5 * asks).brows(0.5 * k + 0.5 * asks);
    let (near, far) = (0.95 * on(t, 0.15, 2.0, 0.2), 0.95 * on(t, 0.15, 1.5, 0.16));
    if m.side < 0.0 { (face.blink_l, face.blink_r) = (near, far) } else { (face.blink_r, face.blink_l) = (near, far) }
    Does::at(m.you, face)
        .gaze(j(-4.0 * k, 0.0, m.side * 17.0 * k - m.side * 6.0 * asks))
        .torso(j(0.0, 0.0, m.side * 6.0 * k))
        .hips(-m.side * 0.012 * k, 0.0, 0.0)
        .tail(wag(t, 0.7 * k + 0.5 * asks))
}

/// Somebody there? Over the one shoulder: nobody. Over the other: oh, you.
fn looks_the_wrong_way(m: &Moment) -> Does {
    let t = m.t;
    let (wrong, right) = (on(t, 0.0, 1.15, 0.28), on(t, 1.0, 2.0, 0.28));
    let there = |s: f32| own(m, vec3(s * 1.6, m.ctx.body.eyes - 0.1, -0.35));
    let at = m.you.lerp(there(-m.side), wrong).lerp(there(m.side), right);
    let oh = on(t, 1.9, 2.75, 0.2);
    let face = Face { wide: 0.35 * right, ..Face::default() }.brows(0.5 * wrong + 0.7 * oh).smile(0.8 * oh).grin(0.4 * oh).ears(0.0, 0.0, 0.7 * wrong.max(right)).blink(blink_at(t, 0.98).max(blink_at(t, 1.92)));
    Does { head: 0.8, ..Does::at(at, face) }.torso(j(0.0, m.side * (13.0 * wrong - 13.0 * right), 0.0)).gaze(j(0.0, 0.0, m.side * 5.0 * (right - wrong))).shrug(4.0 * oh)
}

/// The nose goes up, eyes shut: very fine indeed. One eye checks who saw it.
fn chin_up(m: &Moment) -> Does {
    let t = m.t;
    let k = on(t, 0.05, 2.1, 0.32);
    let peeks = on(t, 1.05, 1.95, 0.14);
    let mut face = Face::default().smile(0.55 * k).brows(0.6 * k).ears(0.0, 0.0, 0.45 * k);
    face.blink_l = 0.95 * k * if m.side < 0.0 { 1.0 - peeks } else { 1.0 };
    face.blink_r = 0.95 * k * if m.side < 0.0 { 1.0 } else { 1.0 - peeks };
    Does { head: 0.45, ..Does::at(m.you, face) }.gaze(j(-15.0 * k + 4.0 * peeks, m.side * 7.0 * k, -m.side * 4.0 * k)).torso(j(-6.0 * k, 0.0, 0.0)).hips(0.0, 0.004 * k, 0.0).tail(Tail { lift: 18.0 * k, curl: 12.0 * k, sway: 14.0 * sin(t * 1.2) * k, ..Tail::default() })
}

/// On its knees, up and down twice: again!
fn bounces(m: &Moment) -> Does {
    let t = m.t;
    let k = on(t, 0.05, 1.75, 0.22);
    let b = sin(t * 2.4 - 0.25) * k;
    let late = sin(t * 2.4 - 0.40) * k;
    let face = Face { jaw: 0.25 * k, ..Face::default() }.grin(0.75 * k).smile(0.5 * k).brows(0.6 * k).ears(0.0, 0.0, 0.7 * k);
    let mut d = Does::at(m.you, face).shrug(7.0 * k + 4.0 * late).gaze(j(-3.0 * late, 0.0, m.side * 5.0 * k)).tail(wag(t, k));
    if m.stands {
        d.add.hips.y += -0.030 * k + 0.028 * b;
        d.toes = [6.0 * (0.5 + 0.5 * b) * k; 2];
    } else {
        d = d.torso(j(-2.0 * k - 2.5 * b, 0.0, 0.0));
    }
    for a in [&mut d.add.arm_l, &mut d.add.arm_r] {
        (a.elbow, a.side) = (14.0 * k + 7.0 * late, 5.0 * k + 3.0 * late);
    }
    d
}

/// That tickles: it runs up its back and out at the ears.
fn shivers(m: &Moment) -> Does {
    let t = m.t;
    let up = |a: f32| on(t, 0.05 + a, 1.05 + a, 0.22);
    let s = |a: f32| sin(t * 6.0 - a * 5.0) * up(a);
    let face = Face { squint: 0.7 * up(0.1), ..Face::default() }.grin(0.55 * up(0.1)).smile(0.6 * smooth((t - 1.0) / 0.3)).brows(0.5 * up(0.1)).ears(0.5 * up(0.3), 0.0, 0.5 * smooth((t - 1.3) / 0.2)).blink(0.9 * on(t, 0.3, 1.0, 0.12));
    Does::at(m.you, face)
        .torso(j(-4.0 * up(0.1), 2.0 * s(0.1), 1.6 * s(0.0)))
        .gaze(j(-3.0 * up(0.2), 3.5 * s(0.25), 2.5 * s(0.2)))
        .shrug(11.0 * up(0.15))
        .hips(0.004 * s(0.0), 0.0, 0.012 * up(0.0))
        .tail(Tail { sway: 16.0 * s(0.0), lift: 16.0 * up(0.0), curl: 10.0 * up(0.0), ..Tail::default() })
}

/// A finger on its chin: what was that for? Ah.
fn thinks(m: &Moment) -> Does {
    let (t, a) = (m.t, m.arm.unwrap_or(1));
    let s = sg(a);
    let up = on(t, 0.0, 2.6, 0.42);
    let ponders = on(t, 0.4, 1.75, 0.25);
    let ah = on(t, 1.75, 2.75, 0.2);
    let b = m.ctx.body;
    let tap = 0.010 * on(t, 0.6, 1.7, 0.2) * sin(t * 2.2);
    let goal = hand(m.ctx, a, Space::Head, vec3(s * 0.04, 0.0, 0.2), vec3(-s * 0.75, 0.75, 0.05), vec3(-s * 0.3, 0.35, -0.9), vec3(s * 0.6, -1.0, 0.25));
    let goal = Hand { pos: vec3(s * 0.62 * b.head_side, b.eyes_up - 1.12 * b.head_up + tap, b.head_front * 0.62 + 0.035), ..goal };
    let there = own(m, vec3(-m.side * 1.1, b.height + 0.55, 1.7));
    let mut face = Face { pucker: 0.25 * ponders, ..Face::default() }.smile(0.7 * ah).brows(0.8 * ah).ears(0.0, 0.0, 0.6 * ah).blink(blink_at(t, 1.72));
    if m.side < 0.0 { (face.brow_up_l, face.brow_down_r) = (0.8 * ponders, 0.4 * ponders) } else { (face.brow_up_r, face.brow_down_l) = (0.8 * ponders, 0.4 * ponders) }
    Does { head: 0.5, ..Does::at(m.you.lerp(there, ponders), face) }.arm(a, up, Fingers { thumb: 0.3, index: 0.05, middle: 0.75, ring: 0.9, little: 0.95, spread: 0.0 }, Space::Head, goal).gaze(j(3.0 * ponders - 3.0 * ah, 0.0, s * 7.0 * ponders)).torso(j(2.0 * ponders, 0.0, 0.0))
}

/// Two fingers at the brow, and away: at your service.
fn salutes(m: &Moment) -> Does {
    let (t, a) = (m.t, m.arm.unwrap_or(1));
    let s = sg(a);
    let up = on(t, 0.0, 2.15, 0.52);
    let off = Ease::InOut.over(t, 1.05, 1.45);
    let b = m.ctx.body;
    let goal = hand(m.ctx, a, Space::Head, vec3(s * 0.2, 0.2, 0.12), vec3(-s * (0.75 - 0.75 * off), 0.75 + 0.3 * off, 0.05 + 0.3 * off), vec3(-s * 0.25, -0.35 * (1.0 - off), 0.95), vec3(s, -0.35, 0.1));
    let goal = Hand { pos: vec3(s * (b.head_side * 1.12 + 0.10 * off), b.eyes_up + 0.24 * b.head_up + 0.03 * off, b.head_front * 0.35 + 0.02 + 0.13 * off), ..goal };
    let gone = on(t, 1.1, 2.0, 0.2);
    let mut face = Face::default().smile(0.7).brows(0.4 * up).ears(0.0, 0.0, 0.5 * up);
    if a == 0 { face.blink_l = on(t, 0.95, 1.35, 0.1) } else { face.blink_r = on(t, 0.95, 1.35, 0.1) }
    Does::at(m.you, face).arm(a, up, Fingers { thumb: 0.6, index: 0.0, middle: 0.0, ring: 0.85, little: 0.95, spread: -0.1 }, Space::Head, goal).torso(j(-4.0 * up, 0.0, 0.0)).gaze(j(-2.0 * up + 5.0 * gone, 0.0, s * 5.0 * up))
}

/// Up, over and down again. Really.
fn rolls_its_eyes(m: &Moment) -> Does {
    let t = m.t;
    let k = on(t, 0.15, 1.45, 0.24);
    let x = m.side * (1.0 - 2.0 * Ease::InOut.over(t, 0.35, 1.2));
    let round = own(m, vec3(1.5 * x, m.ctx.body.eyes + 1.35 * (1.0 - 0.6 * x * x), 1.6));
    let sigh = on(t, 1.2, 2.1, 0.25);
    let face = Face { jaw: 0.10 * sigh, breath: sigh, blink_l: 0.22 * k, blink_r: 0.22 * k, ..Face::default() }.brows(0.5 * k).ears(0.35 * k, 0.25 * sigh, 0.0).blink(on(t, 1.25, 1.6, 0.12)).smile(0.3 * sigh);
    Does { head: 0.22, ..Does::at(m.you.lerp(round, k), face) }.gaze(j(-4.0 * k + 5.0 * sigh, 0.0, 7.0 * x * k)).torso(j(1.5 * sigh, 0.0, 0.0)).shrug(5.0 * k - 5.0 * sigh)
}

/// The toes of the foot that carries less go up and down: finished?
fn taps_its_foot(m: &Moment) -> Does {
    let t = m.t;
    let k = on(t, 0.05, 2.6, 0.32);
    let foot = usize::from(m.side < 0.0);
    let taps = on(t, 0.45, 2.3, 0.15) * (0.5 - 0.5 * (t * 2.6 * TAU).cos());
    let face = Face { squint: 0.25 * k, ..Face::default() }.brows(-0.35 * k + 0.8 * on(t, 1.5, 2.4, 0.2)).smile(0.25 * k).ears(0.35 * k, 0.0, 0.0).blink(blink_at(t, 1.45));
    let s = sg(foot);
    let mut d = Does::at(m.you, face).hips(-s * 0.020 * k, -0.004 * k, 0.0).torso(j(-2.0 * k, 0.0, s * 3.0 * k)).gaze(j(3.0 * k, 0.0, -s * 6.0 * k)).tail(Tail { sway: 20.0 * sin(t * 1.3) * k, ..Tail::default() });
    d.toes[foot] = -15.0 * taps;
    d
}

/// Both hands over its ears: la la la, nobody here.
fn covers_its_ears(m: &Moment) -> Does {
    let t = m.t;
    let b = m.ctx.body;
    let k = on(t, 0.0, 2.3, 0.4);
    let la = on(t, 0.45, 1.8, 0.2);
    let peek = on(t, 1.75, 2.4, 0.16);
    let face = Face { squint: 0.3 * la, jaw: 0.22 * la * (0.5 + 0.5 * sin(t * 2.6)), ..Face::default() }.blink((0.95 * on(t, 0.3, 1.8, 0.14)).max(0.0)).smile(0.6 * k).brows(0.5 * k).ears(0.2 * k, 0.6 * k, 0.0);
    let mut d = Does::at(m.you, face);
    for a in 0..2 {
        let s = sg(a);
        let g = hand(m.ctx, a, Space::Head, vec3(s * 0.2, 0.2, 0.0), vec3(-s * 0.15, 0.95, -0.25), vec3(-s, 0.0, 0.05), vec3(s, -0.45, 0.2));
        let g = Hand { pos: vec3(s * (b.head_side * 0.95 + 0.012), b.eyes_up + 0.10 * b.head_up, -0.02), ..g };
        d = d.arm(a, on(t, 0.03 * a as f32, 2.3, 0.4), fingers(0.10), Space::Head, g);
    }
    d.gaze(j(5.0 * k - 5.0 * peek, 0.0, 9.0 * sin(t * 1.3) * la)).torso(j(3.0 * k, 0.0, 3.0 * sin(t * 1.3 - 0.1) * la)).shrug(5.0 * k)
}

/// To the one side, to the other: all still there.
fn stretches_its_neck(m: &Moment) -> Does {
    let t = m.t;
    let (a, b) = (on(t, 0.05, 1.25, 0.38), on(t, 1.15, 2.4, 0.38));
    let (k, x) = (a.max(b), m.side * (a - b));
    let face = Face { squint: 0.2 * k, ..Face::default() }.blink(0.95 * on(t, 0.25, 2.1, 0.2)).smile(0.5 * smooth((t - 2.0) / 0.3)).brows(0.3 * k).ears(0.0, 0.35 * k, 0.4 * smooth((t - 2.1) / 0.2));
    Does { head: 0.4, ..Does::at(m.you, face) }.gaze(j(2.0 * k, 0.0, 19.0 * x)).torso(j(0.0, 0.0, 2.5 * x)).add_shrugs(-7.0 * x, 7.0 * x)
}

/// Arms out, one knee soft: ta-da. All of it on purpose.
fn meant_to_do_that(m: &Moment) -> Does {
    let t = m.t;
    let k = on(t, 0.1, 2.0, 0.40);
    let arm = Arm { shrug: 5.0, fwd: 22.0, side: 58.0, twist: -30.0, elbow: 36.0, forearm: -52.0, wrist: -10.0, fingers: Fingers { spread: 0.5, ..fingers(0.05) }, ..Arm::default() };
    let bow = on(t, 0.75, 1.7, 0.3);
    let face = Face { jaw: 0.2 * k, ..Face::default() }.grin(0.8 * k).smile(0.4 * k).brows(0.7 * k).ears(0.0, 0.0, 0.6 * k).blink(on(t, 0.95, 1.45, 0.12));
    Does::at(m.you, face).loose(0, k, arm).loose(1, on(t, 0.14, 2.05, 0.40), arm).torso(j(-6.0 * k + 13.0 * bow, 0.0, 0.0)).gaze(j(3.0 * k - 3.0 * bow, 0.0, m.side * 6.0 * k)).hips(0.0, -0.018 * bow, -0.012 * bow).tail(wag(t, 0.8 * k))
}

fn nuzzles(m: &Moment) -> Does {
    let t = m.t;
    let k = on(t, 0.05, 2.1, 0.3);
    let face = Face::default().blink(on(t, 0.12, 1.85, 0.16)).smile(0.8 * k).ears(0.15, 0.55 * k, 0.0);
    let rub = sin(t * 1.5) * k;
    Does::at(m.you, face)
        .gaze(j(7.0 * k, 4.0 * rub, -m.side * 6.0 * k + 5.0 * rub))
        .torso(j(2.0 * k, 0.0, -m.side * 2.0 * k + 1.5 * rub))
        .shrug(8.0 * k)
        .hips(0.008 * rub, 0.0, 0.0)
        .tail(wag(t, 0.8 * k))
}

fn shakes_it_off(m: &Moment) -> Does {
    let t = m.t;
    let shake = on(t, 0.32, 1.12, 0.2);
    let face = Face { wide: 0.3 * on(t, 1.15, 1.7, 0.15), ..Face::default() }
        .blink(on(t, 0.05, 1.12, 0.12))
        .smile(0.6 * smooth((t - 1.0) / 0.3))
        .ears(0.6 * on(t, 0.05, 1.1, 0.12), 0.0, 0.7 * smooth((t - 1.12) / 0.16));
    let to = sin(t * 3.3) * shake;
    Does::at(m.you, face)
        .gaze(j(6.0 * on(t, 0.1, 1.15, 0.2) - 4.0 * on(t, 1.12, 1.8, 0.2), 21.0 * to, 5.0 * sin(t * 3.3 - 0.15) * shake))
        .torso(j(1.5 * shake, 4.0 * sin(t * 3.3 - 0.12) * shake, 0.0))
        .shrug(5.0 * shake)
}

fn looks_up(m: &Moment) -> Does {
    let t = m.t;
    let k = 1.0 - smooth((t - 1.35) / 0.25);
    let up = own(m, vec3(m.side * 0.12, m.ctx.body.height + 0.55, 0.85));
    let face = Face { wide: 0.45 * k, jaw: 0.14 * k, ..Face::default() }.brows(0.7 * k).smile(0.7 * (1.0 - k)).ears(0.0, 0.35 * k, 0.4 * (1.0 - k)).blink(blink_at(t, 1.38));
    Does { head: 0.62, ..Does::at(m.you.lerp(up, k), face) }.gaze(j(-3.0 * k, 0.0, m.side * 4.0 * k)).tail(wag(t, 0.35))
}

fn fixes_its_hair(m: &Moment) -> Does {
    let (t, a) = (m.t, m.arm.unwrap_or(1));
    let s = sg(a);
    let pat = 0.018 * sin(t * 2.7) * on(t, 0.55, 1.6, 0.2);
    let up = on(t, 0.0, 2.05, 0.42);
    let h = m.ctx.body.head_up;
    let goal = hand(m.ctx, a, Space::Head, vec3(s * 0.05, 0.0, 0.03), vec3(-s * 0.8, 0.25, -0.35), vec3(-s * 0.15, -1.0, -0.05), vec3(s, 0.1, 0.35));
    let goal = Hand { pos: vec3(s * m.ctx.body.head_side * 0.45, h + 0.035 + pat, 0.02), ..goal };
    let face = Face::default().smile(0.45).brows(0.25).blink(0.55 * on(t, 0.5, 1.6, 0.2)).ears(0.0, 0.45 * on(t, 0.4, 1.7, 0.2), 0.0);
    Does::at(m.you, face).arm(a, up, fingers(0.12), Space::Head, goal).gaze(j(5.0 * up, 0.0, s * 7.0 * up)).torso(j(0.0, 0.0, -s * 3.0 * up))
}

fn sneezes(m: &Moment) -> Does {
    let t = m.t;
    // In, in... out.
    let air = track(t, &[(0.18, 0.0, Ease::Hold), (0.55, 0.45, Ease::InOut), (0.68, 0.38, Ease::InOut), (1.02, 1.0, Ease::InOut), (1.14, 0.0, Ease::In)]);
    let out = track(t, &[(1.02, 0.0, Ease::Hold), (1.17, 1.0, Ease::InOut), (1.75, 0.0, Ease::InOut)]);
    let after = on(t, 1.75, 2.5, 0.2);
    let face = Face { nose_snarl: 0.6 * air, jaw: 0.45 * air + 0.25 * out, squint: 0.6 * air, wide: 0.35 * on(t, 0.0, 0.3, 0.08), ..Face::default() }
        .blink((0.75 * air).max(on(t, 0.98, 1.62, 0.09)))
        .brows(0.6 * air)
        .smile(0.55 * after)
        .ears(0.7 * out, 0.0, 0.3 * after);
    let sniff = on(t, 1.95, 2.2, 0.1);
    Does { cross: 0.9 * on(t, 0.0, 0.62, 0.14), ..Does::at(m.you, face) }
        .gaze(j(-13.0 * air + 23.0 * out - 4.0 * sniff, 0.0, 0.0))
        .torso(j(-7.0 * air + 15.0 * out, 0.0, 0.0))
        .shrug(9.0 * air + 5.0 * out)
        .hips(0.0, -0.022 * out, -0.012 * out)
        .tail(Tail { lift: 14.0 * out, ..Tail::default() })
}

fn blep(m: &Moment) -> Does {
    let t = m.t;
    let k = on(t, 0.12, 1.6, 0.16);
    let mut face = Face { tongue_out: 0.85 * k, jaw: 0.22 * k, squint: 0.3 * k, ..Face::default() }.smile(0.6).ears(0.0, 0.0, 0.5 * k);
    if m.side < 0.0 { face.blink_l = k } else { face.blink_r = k }
    Does::at(m.you, face).gaze(j(-2.0 * k, 0.0, m.side * 11.0 * k)).torso(j(-1.5 * k, 0.0, -m.side * 3.0 * k)).tail(wag(t, 0.5 * k))
}

fn boops_back(m: &Moment) -> Does {
    let (t, a) = (m.t, m.arm.unwrap_or(1));
    let s = sg(a);
    let out = track(t, &[(0.35, 0.0, Ease::Hold), (0.72, 0.65, Ease::InOut), (0.95, 0.55, Ease::InOut), (1.12, 1.0, Ease::InOut), (1.45, 0.75, Ease::InOut)]);
    let up = on(t, 0.0, 1.95, 0.4);
    let goal = hand(m.ctx, a, Space::Chest, vec3(s * (0.17 - 0.07 * out), 0.09 + 0.05 * out, 0.24 + 0.22 * out), vec3(-s * 0.12, 0.12, 1.0), vec3(-s * 0.35, -1.0, 0.0), vec3(s * 0.7, -0.9, 0.0));
    let hit = on(t, 1.02, 1.32, 0.12);
    let face = Face { wide: 0.2 * hit, ..Face::default() }.smile(0.55).grin(0.5 * smooth((t - 1.05) / 0.15)).brows(0.35 * hit).ears(0.0, 0.0, 0.5);
    Does::at(m.you, face).arm(a, up, Fingers::POINT, Space::Chest, goal).torso(j(5.0 * out * up, -s * 7.0 * out * up, 0.0)).gaze(j(1.0, s * 3.0 * out, -s * 6.0 * up)).tail(wag(t, 0.6))
}

fn rubs_its_ear(m: &Moment) -> Does {
    let (t, a) = (m.t, m.arm.unwrap_or(1));
    let s = sg(a);
    let up = on(t, 0.0, 1.95, 0.42);
    let rub = 0.02 * sin(t * 2.4) * on(t, 0.5, 1.6, 0.2);
    let b = m.ctx.body;
    let goal = hand(m.ctx, a, Space::Head, vec3(s * 0.15, 0.17, 0.0), vec3(-s * 0.35, 0.9, -0.2), vec3(-s, -0.2, -0.05), vec3(s, -0.5, 0.3));
    let goal = Hand { pos: vec3(s * (b.head_side + 0.03), b.head_up * 0.72 + rub, 0.01 + rub), ..goal };
    let mut face = Face { pucker: 0.3 * up, ..Face::default() }.brows(0.35).ears(0.0, 0.3 * up, 0.0);
    if s < 0.0 {
        (face.blink_l, face.ear_down_l) = (0.75 * up, 0.8 * up);
    } else {
        (face.blink_r, face.ear_down_r) = (0.75 * up, 0.8 * up);
    }
    Does::at(m.you, face).arm(a, up, fingers(0.18), Space::Head, goal).gaze(j(3.0 * up, 0.0, s * 9.0 * up)).torso(j(0.0, 0.0, s * 2.0 * up))
}

fn ear_flicks(m: &Moment) -> Does {
    let t = m.t;
    let flick = [0.12, 0.42, 0.62].iter().map(|a| on(t, *a, a + 0.18, 0.08)).fold(0.0, f32::max);
    let k = on(t, 0.0, 1.4, 0.2);
    let mut face = Face::default().smile(0.35 * smooth((t - 0.8) / 0.3)).brows(0.2).blink(blink_at(t, 0.05));
    if m.side < 0.0 { (face.ear_back_l, face.ear_down_l) = (flick, 0.3 * flick) } else { (face.ear_back_r, face.ear_down_r) = (flick, 0.3 * flick) }
    Does::at(m.you, face).gaze(j(1.0 * k + 3.0 * flick, -m.side * 5.0 * k, -m.side * (7.0 * k + 3.0 * flick))).torso(j(0.0, 0.0, -m.side * 2.5 * k))
}

fn glances_there(m: &Moment) -> Does {
    let t = m.t;
    let there = 1.0 - smooth((t - 0.85) / 0.16);
    let b = m.ctx.body;
    let at = own(m, vec3(m.side * (b.shoulder_half + 0.35), b.shoulders - 0.05, 0.42));
    let mut face = Face::default().smile(0.5 * (1.0 - there)).blink(blink_at(t, 0.9)).ears(0.0, 0.0, 0.4 * there);
    if m.side < 0.0 { face.brow_up_l = 0.75 * (1.0 - there) } else { face.brow_up_r = 0.75 * (1.0 - there) }
    Does { head: 0.7, ..Does::at(m.you.lerp(at, there), face) }.gaze(j(0.0, 0.0, m.side * (4.0 * there - 6.0 * (1.0 - there)))).torso(j(0.0, m.side * 5.0 * there, 0.0))
}

fn brushes_it_off(m: &Moment) -> Does {
    let (t, a) = (m.t, m.arm.unwrap_or(1));
    // The other arm, over the chest to the shoulder.
    let s = sg(a);
    let up = on(t, 0.0, 1.9, 0.42);
    let x = ((t - 0.5) * 2.2).clamp(0.0, 2.999);
    let stroke = if t < 0.5 { 0.0 } else { Ease::InOut.at((x.fract() / 0.55).min(1.0)) * (1.0 - smooth((x.fract() - 0.6) / 0.4)) };
    let goal = hand(
        m.ctx,
        a,
        Space::Chest,
        vec3(-s * (0.115 + 0.075 * stroke), 0.135 - 0.02 * stroke, 0.065 + 0.03 * stroke),
        vec3(-s, 0.28, -0.25),
        vec3(-s * 0.1, -0.9, -0.45),
        vec3(s * 0.55, -0.7, 0.6),
    );
    let b = m.ctx.body;
    let away = smooth((t - 1.35) / 0.2);
    let at = own(m, vec3(-s * (b.shoulder_half + 0.3), b.shoulders, 0.4));
    let face = Face { blink_l: 0.3, blink_r: 0.3, ..Face::default() }.smile(0.55 * away).brows(0.35 * away);
    Does { head: 0.65, ..Does::at(at.lerp(m.you, away), face) }.arm(a, up, Fingers { spread: 0.1, ..fingers(0.1) }, Space::Chest, goal).torso(j(0.0, -s * 5.0 * up, 0.0)).gaze(j(-3.0 * away, 0.0, s * 5.0 * away))
}

fn bumps_back(m: &Moment) -> Does {
    let t = m.t;
    let wind = on(t, 0.12, 0.55, 0.18);
    let out = track(t, &[(0.45, 0.0, Ease::Hold), (0.66, 1.0, Ease::InOut), (0.95, 0.35, Ease::InOut), (1.3, 0.0, Ease::InOut)]);
    let go = m.side * (out - 0.45 * wind);
    let mut face = Face { squint: 0.4, ..Face::default() }.smile(0.35).grin(0.6 * smooth((t - 0.5) / 0.15)).ears(0.0, 0.0, 0.4);
    if m.side < 0.0 { face.blink_l = on(t, 0.75, 1.25, 0.1) } else { face.blink_r = on(t, 0.75, 1.25, 0.1) }
    let mut d = Does::at(m.you, face).hips(0.055 * go, -0.012 * wind, 0.0).torso(j(0.0, 0.0, 10.0 * go)).gaze(j(0.0, 0.0, -7.0 * go + m.side * 4.0)).tail(wag(t, 0.6));
    d.add.pelvis.lean -= 5.0 * go;
    let a = if m.side < 0.0 { &mut d.add.arm_l } else { &mut d.add.arm_r };
    a.shrug += 9.0 * out;
    d
}

fn giggles(m: &Moment) -> Does {
    let t = m.t;
    let k = on(t, 0.1, 1.85, 0.25);
    let ha = sin(t * 4.6) * k * (1.0 - 0.35 * sin(t * 0.7).abs());
    let face = Face { squint: 0.6 * k, jaw: 0.16 * k + 0.08 * ha, ..Face::default() }.blink(on(t, 0.22, 1.3, 0.14)).smile(0.6).grin(0.8 * k).ears(0.0, 0.3 * k, 0.0);
    Does::at(m.you, face)
        .torso(j(6.0 * k + 2.6 * ha, 0.0, m.side * 3.0 * k))
        .gaze(j(3.0 * k - 2.2 * ha, 0.0, m.side * 5.0 * k))
        .shrug(7.0 * k + 4.0 * ha)
        .hips(0.0, -0.012 * k + 0.004 * ha, 0.0)
        .tail(wag(t, 0.7 * k))
}

fn me(m: &Moment) -> Does {
    let (t, a) = (m.t, m.arm.unwrap_or(1));
    let s = sg(a);
    let up = on(t, 0.0, 2.05, 0.42);
    let tap = on(t, 0.62, 0.84, 0.1) + on(t, 0.9, 1.12, 0.1);
    let goal = hand(m.ctx, a, Space::Chest, vec3(s * 0.025, -0.02, 0.215 + 0.022 * tap), vec3(-s * 0.85, 0.3, -0.25), vec3(-s * 0.15, 0.0, -1.0), vec3(s * 0.8, -0.6, 0.1));
    let down = on(t, 0.12, 0.72, 0.14);
    let at = own(m, vec3(0.0, m.ctx.body.shoulders - 0.25, 0.6));
    let asks = smooth((t - 0.68) / 0.15);
    let face = Face { wide: 0.3 * asks, jaw: 0.12 * asks, ..Face::default() }.brows(0.8 * asks).smile(0.3 * asks).ears(0.0, 0.0, 0.5 * asks).blink(blink_at(t, 0.62));
    Does { head: 0.6, ..Does::at(m.you.lerp(at, down), face) }.arm(a, up, Fingers { index: 0.0, ..fingers(0.22) }, Space::Chest, goal).gaze(j(2.0 * asks, 0.0, -s * 9.0 * asks * up)).torso(j(-2.0 * asks, 0.0, 0.0))
}

fn puffs_up(m: &Moment) -> Does {
    let t = m.t;
    let k = track(t, &[(0.12, 0.0, Ease::Hold), (0.7, 1.0, Ease::Over(0.08)), (1.45, 1.0, Ease::Hold), (1.95, 0.0, Ease::InOut)]);
    let face = Face { breath: 1.6 * k, belly: 0.4 * k, cheek_puff: 0.5 * on(t, 0.3, 1.5, 0.2), pucker: 0.7 * on(t, 1.45, 2.0, 0.15), ..Face::default() }.smile(0.45 * k).brows(0.3 * k).blink(0.45 * k).ears(0.0, 0.0, 0.6 * k);
    let mut d = Does::at(m.you, face).torso(j(-9.0 * k, 0.0, 0.0)).gaze(j(1.0 * k, 0.0, 0.0)).shrug(6.0 * k).hips(0.0, 0.006 * k, 0.008 * k);
    for a in [&mut d.add.arm_l, &mut d.add.arm_r] {
        (a.reach, a.side) = (-8.0 * k, 7.0 * k);
    }
    d.tail(Tail { lift: 12.0 * k, curl: 14.0 * k, ..Tail::default() })
}

fn waves(m: &Moment) -> Does {
    let (t, a) = (m.t, m.arm.unwrap_or(1));
    let s = sg(a);
    let up = on(t, 0.0, 1.95, 0.42);
    let w = sin((t - 0.35) * 2.1) * on(t, 0.35, 1.75, 0.2);
    let goal = hand(m.ctx, a, Space::Chest, vec3(s * (0.265 + 0.035 * w), 0.165, 0.16), vec3(s * (0.12 + 0.38 * w), 1.0, 0.02), vec3(-s * 0.08, 0.0, 1.0), vec3(s * 0.75, -0.9, -0.1));
    let face = Face::default().smile(0.75).grin(0.35).brows(0.3).ears(0.0, 0.0, 0.5);
    Does::at(m.you, face).arm(a, up, Fingers { spread: 0.5, ..fingers(0.06) }, Space::Chest, goal).gaze(j(0.0, 0.0, s * 6.0 * up)).torso(j(0.0, 0.0, -s * 2.5 * up)).tail(wag(t, 0.7))
}

fn shakes_its_hand(m: &Moment) -> Does {
    let (t, a) = (m.t, m.arm.unwrap_or(1));
    let s = sg(a);
    let up = on(t, 0.0, 1.5, 0.34);
    let w = on(t, 0.3, 1.15, 0.16);
    let x = sin(t * 4.0) * w;
    let arm = Arm {
        fwd: 27.0,
        side: 12.0,
        twist: 18.0,
        elbow: 74.0 + 5.0 * x,
        forearm: 42.0 + 12.0 * sin(t * 4.0 - 0.1) * w,
        wrist: 14.0 + 30.0 * sin(t * 4.0 - 0.14) * w,
        fingers: Fingers { spread: 0.3, ..fingers(0.22 - 0.16 * sin(t * 4.0 - 0.25) * w) },
        ..Arm::default()
    };
    let b = m.ctx.body;
    let away = smooth((t - 1.0) / 0.18);
    let at = own(m, vec3(s * 0.25, b.shoulders - 0.32, 0.45));
    let face = Face { jaw: 0.1, ..Face::default() }.brows(0.45).smile(0.5 * away).blink(blink_at(t, 1.0));
    Does { head: 0.6, ..Does::at(at.lerp(m.you, away), face) }.loose(a, up, arm).torso(j(1.5, 0.0, s * 2.0 * up))
}

fn high_five(m: &Moment) -> Does {
    let (t, a) = (m.t, m.arm.unwrap_or(1));
    let s = sg(a);
    let up = on(t, 0.0, 1.8, 0.4);
    let hit = track(t, &[(0.55, 0.0, Ease::Hold), (0.74, -0.4, Ease::InOut), (0.92, 1.0, Ease::InOut), (1.3, 0.25, Ease::InOut)]);
    let goal = hand(m.ctx, a, Space::Chest, vec3(s * 0.16, 0.18, 0.29 + 0.10 * hit), vec3(s * 0.05, 1.0, 0.12 * hit), vec3(-s * 0.05, -0.05, 1.0), vec3(s * 0.7, -0.9, 0.0));
    let face = Face { wide: 0.3 * on(t, 0.3, 1.1, 0.15), ..Face::default() }.smile(0.6).grin(0.7 * smooth((t - 0.85) / 0.12)).ears(0.0, 0.0, 0.6);
    Does::at(m.you, face).arm(a, up, Fingers { spread: 0.7, ..fingers(0.0) }, Space::Chest, goal).torso(j(3.0 * hit * up, -s * 6.0 * hit * up, 0.0)).gaze(j(0.0, 0.0, s * 5.0 * up)).tail(wag(t, 0.7))
}

fn looks_behind(m: &Moment) -> Does {
    let t = m.t;
    let b = m.ctx.body;
    let there = on(t, -0.5, 1.3, 0.22);
    let at = own(m, vec3(m.side * 1.4, b.shoulders - 0.55, -0.55));
    let face = Face { wide: 0.55 * there, jaw: 0.12 * there, ..Face::default() }.brows(0.6 * there).smile(0.55 * (1.0 - there)).ears(0.0, 0.0, 0.7 * there).blink(blink_at(t, 1.25));
    let mut d = Does { head: 0.85, ..Does::at(m.you.lerp(at, there), face) }.torso(j(0.0, m.side * 24.0 * there, 0.0)).gaze(j(0.0, 0.0, -m.side * 3.0 * there));
    d.add.pelvis.yaw += m.side * 7.0 * there;
    let (near, far) = if m.side < 0.0 { (&mut d.add.arm_l, &mut d.add.arm_r) } else { (&mut d.add.arm_r, &mut d.add.arm_l) };
    (near.side, near.fwd, far.fwd) = (10.0 * there, -8.0 * there, 12.0 * there);
    d.tail(Tail { side: -m.side * 18.0 * there, sway: -m.side * 30.0 * there, lift: 8.0 * there, ..Tail::default() })
}

fn on_its_toes(m: &Moment) -> Does {
    let t = m.t;
    let up = track(t, &[(0.0, 0.0, Ease::Hold), (0.2, 1.0, Ease::InOut), (0.42, 1.0, Ease::Hold), (0.75, 0.0, Ease::InOut)]);
    let air = on(t, 0.75, 1.7, 0.3);
    let face = Face { wide: 0.85 * on(t, 0.0, 0.8, 0.09), jaw: 0.22 * up, breath: 0.8 * air, ..Face::default() }.brows(0.8 * up).smile(0.55 * smooth((t - 0.8) / 0.25)).ears(0.0, 0.0, 0.7 * up).blink(blink_at(t, 0.72));
    let mut d = Does::at(m.you, face).torso(j(-5.0 * up, 0.0, 0.0)).gaze(j(-3.0 * up + 4.0 * air, 0.0, 0.0)).shrug(13.0 * up - 3.0 * air).tail(Tail { lift: 26.0 * up, curl: 24.0 * up, ..Tail::default() });
    if m.stands {
        d.toes = [13.0 * up; 2];
        d.add.hips.y += 0.013 * up - 0.012 * air;
    }
    for a in [&mut d.add.arm_l, &mut d.add.arm_r] {
        (a.elbow, a.side) = (20.0 * up, 8.0 * up);
    }
    d
}

fn tail_wags(m: &Moment) -> Does {
    let t = m.t;
    let k = on(t, 0.05, 1.95, 0.3);
    let w = sin(t * 2.6) * k;
    let face = Face::default().smile(0.8).grin(0.3 * k).blink(on(t, 0.5, 1.1, 0.14)).ears(0.0, 0.2 * k, 0.3 * k);
    let mut d = Does::at(m.you, face).tail(wag(t, 1.5 * k)).hips(0.012 * w, 0.0, 0.0).gaze(j(0.0, 0.0, m.side * 8.0 * k)).torso(j(0.0, 0.0, 1.5 * w));
    d.add.pelvis += j(0.0, 5.0 * w, 1.5 * w);
    d
}

fn tail_away(m: &Moment) -> Does {
    let t = m.t;
    let k = on(t, 0.05, 1.7, 0.24);
    let there = 1.0 - smooth((t - 0.8) / 0.18);
    let at = own(m, vec3(m.side * 1.3, 0.7, -0.35));
    let face = Face { squint: 0.4 * k, pucker: 0.4 * on(t, 0.75, 1.6, 0.2), ..Face::default() }.brows(0.35).ears(0.35 * k, 0.0, 0.0).blink(blink_at(t, 0.8)).smile(0.5 * smooth((t - 1.5) / 0.3));
    let flick = sin((t - 0.3) * 1.9) * on(t, 0.3, 1.5, 0.2);
    let mut d = Does { head: 0.8, ..Does::at(m.you.lerp(at, there), face) }
        .tail(Tail { side: -m.side * 26.0 * k, sway: -m.side * 46.0 * k + 38.0 * flick, lift: 14.0 * k, curl: 18.0 * k, ..Tail::default() })
        .torso(j(0.0, m.side * 15.0 * there * k, 0.0));
    d.add.pelvis.yaw -= m.side * 9.0 * k;
    d
}

fn winks(m: &Moment) -> Does {
    let t = m.t;
    let k = on(t, 0.3, 0.85, 0.09);
    let tilt = on(t, 0.1, 1.4, 0.24);
    let mut face = Face::default().ears(0.0, 0.0, 0.4 * tilt);
    if m.side < 0.0 {
        (face.blink_l, face.smile_l, face.smile_r, face.brow_up_r) = (k, 0.9 * tilt, 0.35 * tilt, 0.4 * k);
    } else {
        (face.blink_r, face.smile_r, face.smile_l, face.brow_up_l) = (k, 0.9 * tilt, 0.35 * tilt, 0.4 * k);
    }
    Does::at(m.you, face).gaze(j(-2.0 * tilt + 4.0 * k, 0.0, m.side * 9.0 * tilt)).torso(j(0.0, 0.0, -m.side * 3.0 * tilt))
}

fn wonders(m: &Moment) -> Does {
    let t = m.t;
    let k = track(t, &[(0.08, 0.0, Ease::Hold), (0.4, 1.0, Ease::Over(0.12)), (1.5, 1.0, Ease::Hold), (1.95, 0.0, Ease::InOut)]);
    let mut face = Face { wide: 0.35 * k, ..Face::default() }.ears(0.0, 0.0, 0.5 * k).blink(blink_at(t, 0.85)).smile(0.3 * smooth((t - 0.9) / 0.3));
    if m.side < 0.0 { (face.brow_up_l, face.brow_down_r) = (0.8 * k, 0.3 * k) } else { (face.brow_up_r, face.brow_down_l) = (0.8 * k, 0.3 * k) }
    Does::at(m.you, face).gaze(j(2.0 * k, 0.0, -m.side * 15.0 * k)).torso(j(2.0 * k, 0.0, -m.side * 3.0 * k)).tail(Tail { curl: 26.0 * k, side: m.side * 10.0 * k, ..Tail::default() })
}

/// A hand on the hip of its side.
fn on_hip(m: &Moment, k: usize) -> Hand {
    let (s, b) = (sg(k), m.ctx.body);
    let h = hand(m.ctx, k, Space::Hips, vec3(s * 0.14, 0.075, 0.03), vec3(-s * 0.35, -0.45, 0.8), vec3(-s, -0.15, 0.1), vec3(s, 0.0, -0.45));
    Hand { pos: vec3(s * (b.waist_side.max(b.hip_side * 0.92) + 0.028), 0.075, 0.03), ..h }
}

fn hands_on_hips(m: &Moment) -> Does {
    let t = m.t;
    let (l, r) = (on(t, 0.0, 2.85, 0.42), on(t, 0.07, 2.9, 0.42));
    let k = on(t, 0.1, 2.85, 0.4);
    let foot = usize::from(m.side < 0.0);
    // The free foot taps.
    let tap = on(t, 0.8, 2.6, 0.2) * (0.5 - 0.5 * ((t - 0.8) * 2.4 * TAU).cos());
    let mut face = Face { squint: 0.3 * k, ..Face::default() }.ears(0.25 * k, 0.0, 0.0).blink(blink_at(t, 0.45).max(blink_at(t, 1.9)));
    (face.brow_down_l, face.brow_up_r, face.smile_r) = (0.6 * k, 0.75 * k, 0.45 * smooth((t - 1.7) / 0.4));
    let mut d = Does::at(m.you, face)
        .arm(0, l, Fingers { thumb: -0.1, ..fingers(0.22) }, Space::Hips, on_hip(m, 0))
        .arm(1, r, Fingers { thumb: -0.1, ..fingers(0.22) }, Space::Hips, on_hip(m, 1))
        .torso(j(3.0 * k, 0.0, m.side * 4.0 * k))
        .gaze(j(3.0 * k, 0.0, -m.side * 10.0 * k))
        .hips(m.side * 0.028 * k, -0.004 * k, 0.0)
        .tail(Tail { side: m.side * 10.0 * k, sway: 22.0 * sin(t * 1.2) * k, lift: 6.0 * k, ..Tail::default() });
    d.add.pelvis.lean -= m.side * 3.5 * k;
    if m.stands {
        d.toes[foot] = -13.0 * tap;
    }
    d
}

fn a_hand_on_its_hip(m: &Moment) -> Does {
    let (t, a) = (m.t, m.arm.unwrap_or(1));
    let s = sg(a);
    let up = on(t, 0.0, 2.5, 0.42);
    let mut face = Face::default().smile(0.2).blink(blink_at(t, 0.4).max(blink_at(t, 1.8))).ears(0.15 * up, 0.0, 0.0);
    if s < 0.0 { (face.brow_up_r, face.smile_r) = (0.8 * up, 0.5 * up) } else { (face.brow_up_l, face.smile_l) = (0.8 * up, 0.5 * up) }
    let mut d = Does::at(m.you, face)
        .arm(a, up, Fingers { thumb: -0.1, ..fingers(0.22) }, Space::Hips, on_hip(m, a))
        .torso(j(1.0, 0.0, -s * 5.0 * up))
        .gaze(j(2.0 * up, 0.0, -s * 8.0 * up))
        .hips(s * 0.032 * up, -0.005 * up, 0.0)
        .tail(Tail { sway: 20.0 * sin(t * 1.1) * up, ..Tail::default() });
    d.add.pelvis.lean += -s * 4.0 * up;
    d
}

fn wags_a_finger(m: &Moment) -> Does {
    let (t, a) = (m.t, m.arm.unwrap_or(1));
    let s = sg(a);
    let up = on(t, 0.0, 2.05, 0.42);
    let w = sin((t - 0.4) * 2.3) * on(t, 0.4, 1.8, 0.2);
    let goal = hand(m.ctx, a, Space::Chest, vec3(s * (0.19 + 0.012 * w), 0.10, 0.25), vec3(s * 0.42 * w - s * 0.1, 1.0, 0.1), vec3(-s * 0.35, 0.0, 1.0), vec3(s * 0.7, -0.9, 0.0));
    let face = Face { squint: 0.3, ..Face::default() }.smile(0.4).brows(0.35).ears(0.2, 0.0, 0.0).blink(on(t, 0.6, 1.2, 0.14));
    Does::at(m.you, face).arm(a, up, Fingers { thumb: 0.65, index: 0.0, middle: 0.95, ring: 1.0, little: 1.0, spread: 0.0 }, Space::Chest, goal).gaze(j(-1.0, -s * 7.0 * sin((t - 0.46) * 2.3) * on(t, 0.4, 1.8, 0.2), -s * 6.0 * up)).torso(j(2.0 * up, 0.0, 0.0))
}

fn raises_a_brow(m: &Moment) -> Does {
    let t = m.t;
    let k = on(t, 0.05, 2.0, 0.28);
    let mut face = Face { blink_l: 0.3 * k, blink_r: 0.3 * k, ..Face::default() }.ears(0.3 * k, 0.0, 0.0).blink(blink_at(t, 1.3));
    if m.side < 0.0 { (face.brow_up_l, face.brow_down_r, face.smile_l) = (k, 0.5 * k, 0.45 * k) } else { (face.brow_up_r, face.brow_down_l, face.smile_r) = (k, 0.5 * k, 0.45 * k) }
    Does::at(m.you, face).gaze(j(5.0 * k, m.side * 9.0 * k, -m.side * 7.0 * k)).torso(j(-3.0 * k, 0.0, 0.0)).tail(Tail { sway: 24.0 * sin(t * 1.3) * k, ..Tail::default() })
}

fn covers_its_head(m: &Moment) -> Does {
    let t = m.t;
    let b = m.ctx.body;
    let mut d = Does::at(
        m.you,
        Face { squint: 0.4, ..Face::default() }.blink(on(t, 0.1, 0.95, 0.12)).grin(0.5).smile(0.4).brows(0.4).ears(0.2, 0.7 * on(t, 0.0, 2.0, 0.2), 0.0),
    );
    let k = on(t, 0.0, 1.9, 0.38);
    for a in 0..2 {
        let s = sg(a);
        let g = hand(m.ctx, a, Space::Head, vec3(s * 0.07, 0.28, 0.02), vec3(-s * 0.85, 0.35, -0.25), vec3(-s * 0.3, -1.0, 0.0), vec3(s, 0.0, 0.3));
        let g = Hand { pos: vec3(s * b.head_side * 0.72, b.head_up * 0.96 + 0.03, 0.03 - 0.04 * a as f32), ..g };
        d = d.arm(a, on(t, 0.03 * a as f32, 1.9, 0.38), fingers(0.16), Space::Head, g);
    }
    let peek = on(t, 0.95, 1.9, 0.2);
    d.gaze(j(12.0 * k - 8.0 * peek, 0.0, 6.0 * peek)).torso(j(7.0 * k - 3.0 * peek, 0.0, 0.0)).shrug(5.0 * k).hips(0.0, -0.03 * k + 0.012 * peek, 0.0)
}

fn shoos(m: &Moment) -> Does {
    let (t, a) = (m.t, m.arm.unwrap_or(1));
    let s = sg(a);
    let up = on(t, 0.0, 2.05, 0.4);
    // The back of the hand sweeps out, twice and a half.
    let x = (t - 0.35) * 1.75;
    let sweep = (0.5 - 0.5 * (x * TAU).cos()) * on(t, 0.35, 1.9, 0.12);
    let goal = hand(m.ctx, a, Space::Chest, vec3(s * (0.10 + 0.05 * sweep), 0.0 + 0.05 * sweep, 0.27 + 0.13 * sweep), vec3(-s * 0.35, 0.15 - 0.8 * (1.0 - sweep) + 0.45 * sweep, 0.9), vec3(-s * 0.1, -1.0, -0.35), vec3(s * 0.9, -0.5, 0.0));
    let face = Face { squint: 0.35, pucker: 0.25, ..Face::default() }.brows(-0.35).ears(0.6, 0.0, 0.0).blink(on(t, 0.5, 1.35, 0.14));
    Does { head: 0.55, ..Does::at(m.you, face) }
        .arm(a, up, Fingers { spread: 0.1, ..fingers(0.24 - 0.2 * sweep) }, Space::Chest, goal)
        .gaze(j(-4.0 * up, s * 13.0 * on(t, 0.4, 1.45, 0.24), s * 4.0 * up))
        .torso(j(-3.0 * up, -s * 4.0 * sweep, 0.0))
        .tail(Tail { sway: 40.0 * sin(t * 1.8) * up, lift: 8.0 * up, ..Tail::default() })
}

fn crossed(m: &Moment, d: Does, a: f32, b: f32) -> Does {
    let l = hand(m.ctx, 0, Space::Chest, vec3(0.125, -0.105, 0.165), vec3(1.0, 0.12, -0.25), vec3(0.2, 0.0, -1.0), vec3(-0.75, -0.6, 0.35));
    let r = hand(m.ctx, 1, Space::Chest, vec3(-0.14, -0.035, 0.205), vec3(-1.0, 0.32, -0.12), vec3(-0.15, 0.0, -1.0), vec3(0.75, -0.6, 0.35));
    d.arm(0, a, Fingers { spread: 0.1, ..fingers(0.3) }, Space::Chest, l).arm(1, b, Fingers { spread: 0.2, ..fingers(0.18) }, Space::Chest, r)
}

fn crosses_its_arms(m: &Moment) -> Does {
    let t = m.t;
    let k = on(t, 0.05, 2.7, 0.4);
    // Chin up and away, and one eye to see whether it helps.
    let away = on(t, 0.25, 2.3, 0.3);
    let peek = on(t, 1.35, 1.95, 0.12);
    let at = own(m, vec3(-m.side * 3.2, m.ctx.body.eyes + 0.55, 2.4));
    let face = Face { cheek_puff: 0.25 * k, pucker: 0.2 * k, ..Face::default() }.brows(-0.3 * k).ears(0.6 * k, 0.0, 0.0).blink(on(t, 0.35, 1.32, 0.13)).blink(0.35 * k);
    let d = Does { head: 0.7, ..Does::at(m.you.lerp(at, away * (1.0 - 0.75 * peek)), face) };
    crossed(m, d, on(t, 0.0, 2.65, 0.42), on(t, 0.12, 2.7, 0.42)).torso(j(-3.0 * k, -m.side * 5.0 * away, 0.0)).gaze(j(-3.0 * away, -m.side * 9.0 * peek, 0.0)).shrug(3.0 * k).tail(Tail { sway: 40.0 * sin(t * 1.5) * k, ..Tail::default() })
}

fn puffs_its_cheeks(m: &Moment) -> Does {
    let t = m.t;
    let k = on(t, 0.05, 2.1, 0.26);
    let at = own(m, vec3(-m.side * 3.0, m.ctx.body.eyes + 0.35, 2.6));
    let face = Face { cheek_puff: 0.95 * on(t, 0.1, 1.8, 0.2), pucker: 0.35 * k, ..Face::default() }.brows(-0.45 * k).ears(0.7 * k, 0.0, 0.0).blink(on(t, 0.5, 1.15, 0.13));
    Does { head: 0.65, ..Does::at(m.you.lerp(at, on(t, 0.15, 1.5, 0.25)), face) }.torso(j(-2.0 * k, -m.side * 6.0 * k, 0.0)).shrug(8.0 * k).tail(Tail { sway: 42.0 * sin(t * 1.7) * k, lift: 8.0 * k, ..Tail::default() })
}

fn shakes_its_head(m: &Moment) -> Does {
    let t = m.t;
    let k = on(t, 0.15, 1.45, 0.22);
    let face = Face { squint: 0.3, ..Face::default() }.brows(-0.3 * k).ears(0.5 * k, 0.0, 0.0).blink(on(t, 0.25, 1.2, 0.13)).smile(0.2);
    Does::at(m.you, face).gaze(j(3.0 * k, 17.0 * sin((t - 0.15) * 1.9) * k, 0.0)).torso(j(-1.0 * k, 4.0 * sin((t - 0.24) * 1.9) * k, 0.0)).tail(Tail { sway: 30.0 * sin(t * 1.6) * k, ..Tail::default() })
}

fn turns_its_back(m: &Moment) -> Does {
    let t = m.t;
    let way = -m.side;
    let k = on(t, 0.1, 6.0, 0.5);
    // Over the shoulder: still there?
    let peek = on(t, 3.0, 4.1, 0.24);
    let side = 1.0 - on(t, 0.55, 5.35, 0.5);
    let ahead = own(m, vec3(way * 0.4, m.ctx.body.eyes + 0.2, 4.0));
    let at = m.you.lerp(ahead, 1.0 - side).lerp(m.you, peek);
    let face = Face { cheek_puff: 0.5 * k, pucker: 0.2 * k, ..Face::default() }.brows(-0.45 * k * (1.0 - peek)).ears(0.75 * k * (1.0 - 0.6 * peek), 0.0, 0.0).blink(0.35 * k * (1.0 - peek)).blink(on(t, 0.2, 0.9, 0.14));
    let mut d = Does { head: 0.7, turned: if t < 4.7 && t > if m.leans { 0.45 } else { 0.0 } { way * 150.0 } else { 0.0 }, ..Does::at(at, face) };
    if m.leans && t < 5.2 {
        // Off the wall first, with a step.
        d.goes = vec3(m.side * 0.26, 0.0, 0.08);
    }
    if m.free[0] && m.free[1] {
        d = crossed(m, d, on(t, 0.15, 6.3, 0.5), on(t, 0.28, 6.4, 0.5));
    }
    let huff = on(t, 2.0, 2.7, 0.22);
    d.torso(j(3.0 * k - 5.0 * huff, way * -18.0 * peek, 0.0)).gaze(j(6.0 * k * (1.0 - peek), 0.0, 0.0)).shrug(4.0 * k + 6.0 * huff).tail(Tail { sway: 46.0 * sin(t * 1.25) * k, lift: 10.0 * k, curl: 16.0 * k, ..Tail::default() })
}

/// In the lean: it turns round its shoulder, half its back to you, chin down, and talks to the wall. One look: still there?
fn sulks_on_the_wall(m: &Moment) -> Does {
    let t = m.t;
    let wall = -m.side;
    let k = on(t, 0.05, 5.0, 0.6);
    let peek = on(t, 2.7, 3.7, 0.22);
    let huff = on(t, 1.35, 2.1, 0.24);
    let b = m.ctx.body;
    let at = own(m, vec3(wall * 1.5, b.eyes - 0.55, 0.75));
    let face = Face { cheek_puff: 0.6 * k * (1.0 - peek), pucker: 0.25 * k, ..Face::default() }.brows(-0.5 * k * (1.0 - 0.7 * peek)).ears(0.7 * k * (1.0 - 0.5 * peek), 0.3 * k, 0.0).blink(0.3 * k).blink(on(t, 0.25, 0.95, 0.14)).blink(blink_at(t, 2.72));
    let mut d = Does { head: 0.72, ..Does::at(m.you.lerp(at, k * (1.0 - 0.85 * peek)), face) };
    if m.free[0] && m.free[1] {
        d = crossed(m, d, on(t, 0.05, 5.0, 0.5), on(t, 0.18, 5.05, 0.5));
    }
    d.add.pelvis.yaw += wall * 13.0 * k;
    d.torso(j(7.0 * k - 6.0 * huff, wall * 25.0 * k, 0.0)).gaze(j(7.0 * k * (1.0 - peek), 0.0, wall * 5.0 * k * (1.0 - peek))).shrug(5.0 * k + 6.0 * huff).tail(Tail { sway: 44.0 * sin(t * 1.3) * k, lift: 6.0 * k, curl: 12.0 * k, ..Tail::default() })
}

fn looks_away(m: &Moment) -> Does {
    let t = m.t;
    let k = on(t, 0.1, 4.0, 0.45);
    let peek = on(t, 2.2, 3.0, 0.2);
    let at = own(m, vec3(-m.side * 3.4, m.ctx.body.eyes + 0.3, 1.2));
    let face = Face { cheek_puff: 0.6 * k, pucker: 0.2 * k, ..Face::default() }.brows(-0.45 * k).ears(0.8 * k, 0.0, 0.0).blink(0.3 * k).blink(on(t, 0.4, 1.6, 0.16));
    let mut d = Does { head: 0.8, ..Does::at(m.you.lerp(at, k * (1.0 - 0.8 * peek)), face) };
    if m.free[0] && m.free[1] {
        d = crossed(m, d, on(t, 0.1, 4.0, 0.45), on(t, 0.22, 4.05, 0.45));
    }
    d.torso(j(-2.0 * k, -m.side * 17.0 * k, 0.0)).gaze(j(-4.0 * k, 0.0, m.side * 3.0 * k)).shrug(4.0 * k).tail(Tail { sway: 44.0 * sin(t * 1.4) * k, lift: 8.0 * k, ..Tail::default() })
}

fn sighs(m: &Moment) -> Does {
    let t = m.t;
    let air = on(t, 0.05, 0.75, 0.3);
    let out = on(t, 0.65, 1.5, 0.3);
    let face = Face { breath: 1.3 * air, jaw: 0.14 * out, ..Face::default() }.blink(on(t, 0.4, 1.3, 0.16)).brows(0.3 * out).smile(0.75 * smooth((t - 1.2) / 0.35)).ears(0.0, 0.3 * out, 0.4 * smooth((t - 1.4) / 0.3));
    Does::at(m.you, face).torso(j(-4.0 * air + 4.0 * out, 0.0, 0.0)).gaze(j(-3.0 * air + 6.0 * out, 0.0, m.side * 7.0 * smooth((t - 1.2) / 0.4))).shrug(10.0 * air - 4.0 * out).tail(wag(t, 0.7 * smooth((t - 1.3) / 0.4)))
}

fn shrugs(m: &Moment) -> Does {
    let t = m.t;
    let k = on(t, 0.05, 1.9, 0.4);
    let up = on(t, 0.35, 1.5, 0.24);
    let arm = Arm { shrug: 14.0 * up, fwd: 24.0, side: 20.0 + 5.0 * up, twist: -26.0, elbow: 74.0 + 8.0 * up, forearm: -46.0 - 22.0 * up, wrist: -14.0 * up, fingers: Fingers { spread: 0.4, ..fingers(0.14) }, ..Arm::default() };
    let face = Face::default().brows(0.7 * up).smile(0.6).blink(on(t, 0.5, 0.95, 0.12)).ears(0.0, 0.25 * up, 0.3 * (1.0 - up));
    Does::at(m.you, face).loose(0, k, arm).loose(1, on(t, 0.1, 1.95, 0.4), arm).gaze(j(0.0, 0.0, m.side * 10.0 * k)).torso(j(-1.0 * k, 0.0, 0.0)).tail(wag(t, 0.5 * k))
}

fn rolls_its_shoulders(m: &Moment) -> Does {
    let t = m.t;
    let k = on(t, 0.1, 1.75, 0.25);
    let a = (t - 0.1) * 1.25 * TAU;
    let mut d = Does::at(m.you, Face::default().blink(on(t, 0.3, 1.1, 0.14)).smile(0.5 * smooth((t - 1.0) / 0.3)).brows(0.2)).gaze(j(2.0 * k * a.cos(), 0.0, 9.0 * k * (a * 0.5).sin())).torso(j(-3.0 * k, 0.0, 0.0));
    for (i, arm) in [&mut d.add.arm_l, &mut d.add.arm_r].into_iter().enumerate() {
        let a = a - 0.25 * i as f32;
        (arm.shrug, arm.reach) = (9.0 * k * (1.0 - a.cos()), 11.0 * k * a.sin());
    }
    d
}

fn smooths_itself(m: &Moment) -> Does {
    let (t, a) = (m.t, m.arm.unwrap_or(1));
    let s = sg(a);
    let up = on(t, 0.0, 1.95, 0.42);
    let x = ((t - 0.42) * 1.7).clamp(0.0, 1.999).fract();
    let down = Ease::InOut.at((x / 0.6).min(1.0)) * (1.0 - smooth((x - 0.65) / 0.35));
    let goal = hand(m.ctx, a, Space::Chest, vec3(-s * 0.045, 0.02 - 0.15 * down, 0.205 + 0.02 * (1.0 - down)), vec3(-s * 0.95, 0.15 - 0.4 * down, -0.15), vec3(0.0, 0.0, -1.0), vec3(s * 0.8, -0.6, 0.15));
    let away = smooth((t - 1.25) / 0.2);
    let at = own(m, vec3(0.0, m.ctx.body.shoulders - 0.35, 0.55));
    let face = Face::default().brows(0.25).smile(0.45 * away).blink(blink_at(t, 1.25));
    Does { head: 0.5, ..Does::at(at.lerp(m.you, away), face) }.arm(a, up, Fingers { spread: 0.1, ..fingers(0.08) }, Space::Chest, goal).torso(j(-2.0 * up, 0.0, 0.0)).gaze(j(-3.0 * away, 0.0, 0.0))
}

fn wipes_its_brow(m: &Moment) -> Does {
    let (t, a) = (m.t, m.arm.unwrap_or(1));
    let s = sg(a);
    let up = on(t, 0.0, 2.05, 0.42);
    let wipe = Ease::InOut.over(t, 0.6, 1.2);
    let b = m.ctx.body;
    let goal = hand(m.ctx, a, Space::Head, vec3(s * 0.05, 0.2, 0.2), vec3(-s, 0.1, 0.1), vec3(0.0, 0.25, 1.0), vec3(s, 0.75, 0.15));
    let goal = Hand { pos: vec3(s * (b.head_side * (1.15 * wipe - 0.35)), b.eyes_up + (b.head_up - b.eyes_up) * 0.7, b.head_front * 0.62 + 0.045 - 0.05 * wipe), ..goal };
    let phew = on(t, 0.9, 1.9, 0.2);
    let face = Face { pucker: 0.55 * phew, jaw: 0.12 * phew, breath: 0.9 * on(t, 0.3, 1.0, 0.3), ..Face::default() }.blink(on(t, 0.35, 1.15, 0.14)).brows(0.55).smile(0.4 * smooth((t - 1.7) / 0.3)).ears(0.0, 0.4 * up, 0.0);
    Does::at(m.you, face).arm(a, up, fingers(0.2), Space::Head, goal).torso(j(4.0 * phew - 3.0 * on(t, 0.2, 0.9, 0.3), 0.0, 0.0)).gaze(j(2.0, 0.0, s * 5.0 * wipe * up))
}

fn is_dizzy(m: &Moment) -> Does {
    let t = m.t;
    let k = on(t, 0.05, 1.7, 0.3);
    let a = t * 1.15 * TAU;
    let shake = on(t, 1.55, 2.15, 0.16);
    let face = Face { squint: 0.2, jaw: 0.14 * k, ..Face::default() }.blink(0.5 * k).blink(on(t, 1.5, 2.1, 0.1)).brows(0.6 * k).smile(0.5 * smooth((t - 2.1) / 0.2)).ears(0.0, 0.6 * k, 0.4 * smooth((t - 2.1) / 0.2));
    let mut d = Does { look_k: 0.6, head: 0.4, ..Does::at(m.you, face) }
        .gaze(j(9.0 * a.sin() * k, 14.0 * sin(t * 3.4) * shake, 11.0 * a.cos() * k))
        .torso(j(3.5 * (a - 0.6).sin() * k, 0.0, 4.5 * (a - 0.6).cos() * k))
        .hips(0.014 * (a - 1.1).cos() * k, -0.006 * k, 0.010 * (a - 1.1).sin() * k);
    for arm in [&mut d.add.arm_l, &mut d.add.arm_r] {
        (arm.side, arm.elbow) = (14.0 * k, 16.0 * k);
    }
    d
}

fn found_its_feet(m: &Moment) -> Does {
    let t = m.t;
    let k = on(t, 0.0, 1.0, 0.22);
    let down = own(m, vec3(0.0, 0.1, 0.55));
    let then = smooth((t - 0.85) / 0.2);
    let face = Face { wide: 0.5 * k, jaw: 0.14 * k, ..Face::default() }.brows(0.7 * k).grin(0.6 * then).smile(0.6 * then).ears(0.0, 0.0, 0.6 * then).blink(blink_at(t, 0.85));
    let mut d = Does { head: 0.55, ..Does::at(down.lerp(m.you, then), face) }.torso(j(4.0 * k - 5.0 * then, 0.0, 0.0)).hips(0.0, -0.022 * k, 0.0).tail(wag(t, 0.7 * then));
    for arm in [&mut d.add.arm_l, &mut d.add.arm_r] {
        (arm.side, arm.elbow, arm.wrist) = (22.0 * k, 14.0 * k, -22.0 * k);
    }
    d
}
