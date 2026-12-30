//! The floating panel's geometry, in SteamVR's standing play space (right-handed, +Y up, metres): an overlay's +Z faces
//! whoever looks at it and its +Y is its picture's top. Where a laser meets a panel, the frame a held panel rides (as
//! N4N0's screen rides a palm), where the watch sits on a wrist and how much it shows, a laser's beam about its axis.

use orbiters_openvr::Matrix34;
use orbiters_ui::anim::Spring;

pub use crate::space::*;

/// How far below the controller's −Z VRChat's laser points on Touch controllers (`oculus_touch`), from the controller's own pose (SteamVR's
/// `/pose/raw`, which VRChat binds for every controller): 40 degrees, straight ahead (no sideways turn), both hands alike.
/// Measured 2026-11-16 in the VR sandbox (Quest Pro render model, the profile Enzo's Quest Pro has over Virtual Desktop): VRChat's cyan laser
/// triangulated from both eye pictures in four poses and both hands came out 39.97 to 41.35 degrees below, 0.0 to 1.1 degrees sideways
/// (`vr-feedback-1111/pointer/laser3d.py`, captures c8, c9, c12, c14).
pub const VRCHAT_TOUCH_LASER_DOWN_DEG: f32 = 40.0;
/// A point VRChat's Touch laser passes through, in the controller's own frame (metres): its line runs 3.45 cm under the controller's origin
/// and 2.88 cm behind it (the same measurements: within 0.6 cm of this in every pose; x within 0.1 cm of 0 for either hand).
/// SteamVR's `/pose/tip` for the same controller (render model `tip`: 37.4 degrees, from (-1.67, -2.52, 2.47) cm on the right hand) runs
/// 1.7 cm to the side and 2.6 degrees higher: 2.4 cm off at 15 cm, 3.7 cm at 0.5 m and 5.8 cm at 1 m, left of and above VRChat's spot for
/// the right hand, as in Enzo's picture D of 2026-11-16 (4-5 cm).
pub const VRCHAT_TOUCH_LASER_FROM: V3 = [0.0, -0.0345, 0.0288];

/// VRChat's laser on a Touch controller as a frame (its origin where the laser starts, its −Z the way it points), from the controller's own
/// pose (the device's pose, `/pose/raw`).
pub fn vrchat_touch_laser(controller: &Matrix34) -> Matrix34 {
    let (s, c) = VRCHAT_TOUCH_LASER_DOWN_DEG.to_radians().sin_cos();
    // Turned about X by −40 degrees: −Z goes to (0, −sin, −cos).
    let laser = from_axes([1.0, 0.0, 0.0], [0.0, c, -s], [0.0, s, c], VRCHAT_TOUCH_LASER_FROM);
    compose(controller, &laser)
}

/// A laser: where it starts (its controller's tip) and the way it points (the tip's −Z).
pub fn ray(tip: &Matrix34) -> (V3, V3) {
    (position(tip), unit(scale(axis(tip, 2), -1.0)).unwrap_or([0.0, 0.0, -1.0]))
}

/// A flat overlay in the play space: where it is and how large.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quad {
    pub transform: Matrix34,
    pub width: f32,
    pub height: f32,
}

/// Where a laser meets a quad: how far along the laser, the point, and the place on the quad (0 to 1 from its top
/// left, as its picture's pixels go).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub distance: f32,
    pub point: V3,
    pub uv: [f32; 2],
}

impl Quad {
    /// Where the laser from `origin` along `direction` (one long) meets the quad's plane, in front of it, wherever on
    /// the plane (a press held past the panel's edge): `uv` may then be past 0 to 1.
    pub fn plane_hit(&self, origin: V3, direction: V3) -> Option<Hit> {
        let local = inverse(&self.transform);
        let (o, d) = (apply(&local, origin), rotate(&local, direction));
        if d[2].abs() < 1e-6 {
            return None;
        }
        let distance = -o[2] / d[2];
        if !(distance > 0.0) {
            return None;
        }
        let at = add(o, scale(d, distance));
        let uv = [at[0] / self.width + 0.5, 0.5 - at[1] / self.height];
        Some(Hit { distance, point: add(origin, scale(direction, distance)), uv })
    }

    /// Where the laser meets the quad itself, or within `margin` metres past its edges.
    pub fn hit(&self, origin: V3, direction: V3, margin: f32) -> Option<Hit> {
        let hit = self.plane_hit(origin, direction)?;
        let (mu, mv) = (margin / self.width, margin / self.height);
        let inside = (-mu..=1.0 + mu).contains(&hit.uv[0]) && (-mv..=1.0 + mv).contains(&hit.uv[1]);
        inside.then_some(hit)
    }

    /// [`Quad::plane_hit`] on a face bent round the viewer as SteamVR bends an overlay (`bend`: how much of a full turn its width goes
    /// round, 0 flat; its middle stays where the flat one's is and its sides come forward).
    pub fn bent_hit(&self, bend: f32, origin: V3, direction: V3) -> Option<Hit> {
        if bend < 0.001 {
            return self.plane_hit(origin, direction);
        }
        let radius = self.width / (std::f32::consts::TAU * bend);
        let local = inverse(&self.transform);
        let (o, d) = (apply(&local, origin), rotate(&local, direction));
        // The cylinder stands upright round (0, _, radius); its far side, seen from inside, is the face.
        let (oz, a) = (o[2] - radius, d[0] * d[0] + d[2] * d[2]);
        let (b, c) = (o[0] * d[0] + oz * d[2], o[0] * o[0] + oz * oz - radius * radius);
        let inside = b * b - a * c;
        if a < 1e-9 || inside < 0.0 {
            return None;
        }
        let distance = (-b + inside.sqrt()) / a;
        let (x, y, z) = (o[0] + d[0] * distance, o[1] + d[1] * distance, oz + d[2] * distance);
        if !(distance > 0.0) || z >= 0.0 {
            return None;
        }
        let uv = [x.atan2(-z) * radius / self.width + 0.5, 0.5 - y / self.height];
        Some(Hit { distance, point: add(origin, scale(direction, distance)), uv })
    }

    /// Where `uv` is on the face, bent as [`Quad::bent_hit`] has it.
    pub fn point(&self, bend: f32, uv: [f32; 2]) -> V3 {
        let (along, y) = ((uv[0] - 0.5) * self.width, (0.5 - uv[1]) * self.height);
        if bend < 0.001 {
            return apply(&self.transform, [along, y, 0.0]);
        }
        let radius = self.width / (std::f32::consts::TAU * bend);
        let (s, c) = (along / radius).sin_cos();
        apply(&self.transform, [radius * s, y, radius * (1.0 - c)])
    }

    /// Something of it is before the eyes of `head`, or would be with a small turn of it.
    pub fn in_sight(&self, head: &Matrix34) -> bool {
        const WIDE: f32 = 0.42; // 65°: past the edge of the widest of these headsets' views.
        let eyes = position(head);
        (0..=4).flat_map(|i| (0..=4).map(move |j| [i as f32 / 4.0, j as f32 / 4.0])).any(|uv| {
            unit(sub(eyes, self.point(0.0, uv))).is_none_or(|back| dot(axis(head, 2), back) > WIDE)
        })
    }

    /// The point on the quad nearest `p` and how far `p` is from it (a fingertip at the watch).
    pub fn nearest(&self, p: V3) -> (Hit, f32) {
        let local = apply(&inverse(&self.transform), p);
        let (x, y) = (local[0].clamp(-self.width / 2.0, self.width / 2.0), local[1].clamp(-self.height / 2.0, self.height / 2.0));
        let point = apply(&self.transform, [x, y, 0.0]);
        let gap = length(sub(p, point));
        (Hit { distance: 0.0, point, uv: [x / self.width + 0.5, 0.5 - y / self.height] }, gap)
    }
}

impl Quad {
    /// Brought before `other` where that is before it, or cuts through it, for someone whose eyes are there: in the same direction and as large as they
    /// see it, only nearer. None where it may stay, and where it would be too near to read: their head is all but in the other then, and it is only drawn
    /// over it.
    pub fn before(&self, other: &Quad, eyes: V3) -> Option<Quad> {
        /// So much of the way to the other; nearer than this nobody reads; as good as before it already; and past the other's edge, metres.
        const OF_THE_WAY: f32 = 0.85;
        const NEAREST: f32 = 0.25;
        const CLOSE: f32 = 1.08;
        const EDGE: f32 = 0.05;
        let point = |i: usize| apply(&self.transform, [(i % 5) as f32 / 4.0 * self.width - self.width / 2.0, (i / 5) as f32 / 2.0 * self.height - self.height / 2.0, 0.0]);
        let least = (0..15)
            .filter_map(|i| {
                let to = sub(point(i), eyes);
                Some(other.hit(eyes, unit(to)?, EDGE)?.distance / length(to))
            })
            .fold(f32::INFINITY, f32::min);
        let k = least * OF_THE_WAY;
        let at = sub(position(&self.transform), eyes);
        if least > CLOSE || length(at) * k < NEAREST {
            return None;
        }
        let mut transform = self.transform;
        let to = add(eyes, scale(at, k));
        (0..3).for_each(|r| transform.m[r][3] = to[r]);
        Some(Quad { transform, width: self.width * k, height: self.height * k })
    }
}

/// Upright before the eyes of `head`: `distance` ahead of them along where they look (level), `below` lower, facing
/// them, upright as the play space is (N4N0's screen's home, its aim at the eyes with the scene's up).
pub fn before_eyes(head: &Matrix34, distance: f32, below: f32) -> Matrix34 {
    before_eyes_aside(head, distance, below, 0.0)
}

/// [`before_eyes`], and `right` metres to the right of where the head faces (its heading only: a tilted head does not
/// move it up or down), still facing the eyes.
pub fn before_eyes_aside(head: &Matrix34, distance: f32, below: f32, right: f32) -> Matrix34 {
    let back = axis(head, 2);
    let ahead = unit([-back[0], 0.0, -back[2]]).unwrap_or([0.0, 0.0, -1.0]);
    let side = [-ahead[2], 0.0, ahead[0]];
    let eyes = position(head);
    let at = [eyes[0] + ahead[0] * distance + side[0] * right, eyes[1] - below, eyes[2] + ahead[2] * distance + side[2] * right];
    facing(at, eyes, [0.0, 1.0, 0.0]).unwrap_or_else(|| from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], at))
}

/// A pose at `at` whose +Z looks at `eyes`, its +Y as near `up` as it can be.
pub fn facing(at: V3, eyes: V3, up: V3) -> Option<Matrix34> {
    let z = unit(sub(eyes, at))?;
    let x = unit(cross(up, z))?;
    Some(from_axes(x, cross(z, x), z, at))
}

/// The frame a held panel rides, as N4N0's screen rides a palm's carry frame: at the hand, its +Z towards the eyes,
/// upright as the head is (the head's up, so a tilted head tilts it as it tilts the screen).
pub fn carry(hand: V3, head: &Matrix34) -> Matrix34 {
    let eyes = position(head);
    let z = unit(sub(eyes, hand)).unwrap_or_else(|| axis(head, 2));
    let x = unit(cross(axis(head, 1), z)).or_else(|| unit(cross(scale(axis(head, 2), -1.0), z))).unwrap_or([1.0, 0.0, 0.0]);
    from_axes(x, cross(z, x), z, hand)
}

/// Where a held panel is now: as it was when taken (`taken`, the carry frame then `carry_then`), moved and turned as
/// the carry frame moved and turned since.
pub fn carried(carry_now: &Matrix34, carry_then: &Matrix34, taken: &Matrix34) -> Matrix34 {
    compose(carry_now, &compose(&inverse(carry_then), taken))
}

/// How soon what a hand holds faces the eyes again after the wrist turned it.
const FACES_IN_S: f32 = 0.3;

/// What a hand holds, `on_hand` in its space, `seconds` later with the hand at `hand`: its middle stays where the hand has it, as on a stick, and it turns
/// about that middle to face `eyes`, upright. It is said to SteamVR on the controller, which then moves it at the headset's own rate: only this turn is
/// ever seen late, so it is a slow one (the corner of a metre wide screen is 1 cm off at worst, against 12 in the room; batch 1237).
pub fn held_on_hand(hand: &Matrix34, on_hand: &Matrix34, eyes: V3, seconds: f32) -> Matrix34 {
    // (Right above or below the eyes nothing faces them: it stays as it is.)
    let Some(facing) = facing(position(&compose(hand, on_hand)), eyes, [0.0, 1.0, 0.0]) else { return *on_hand };
    turned_on_hand(hand, on_hand, &facing, seconds)
}

/// The same for what turns to the way `like` is turned instead (where that is says nothing).
pub fn turned_on_hand(hand: &Matrix34, on_hand: &Matrix34, like: &Matrix34, seconds: f32) -> Matrix34 {
    let at = compose(hand, on_hand);
    let mut to = *like;
    for row in 0..3 {
        to.m[row][3] = at.m[row][3];
    }
    let turned = crate::overlay::orbit::camera_reposition::between(&at, &to, 1.0 - (-seconds.max(0.0) / FACES_IN_S).exp());
    let mut next = compose(&inverse(hand), &turned);
    // Its middle is said once, when it is taken: no rounding moves it.
    for row in 0..3 {
        next.m[row][3] = on_hand.m[row][3];
    }
    next
}

/// How near and how far a panel may be left and still open where it was, and how far off where the eyes look.
pub const IN_VIEW_NEAR_M: f32 = 0.25;
pub const IN_VIEW_FAR_M: f32 = 2.5;
const IN_VIEW_COS: f32 = 0.77; // 40°

/// Whether a panel left at `placed` is before the eyes of `head`: in reach of the lasers, near where they look (left
/// and right, whatever the head's pitch), its face towards them. Otherwise it opens before them again.
pub fn in_view(placed: &Matrix34, head: &Matrix34) -> bool {
    let to = sub(position(placed), position(head));
    let distance = length(to);
    if !(IN_VIEW_NEAR_M..=IN_VIEW_FAR_M).contains(&distance) {
        return false;
    }
    let back = axis(head, 2);
    let (Some(ahead), Some(level)) = (unit([-back[0], 0.0, -back[2]]), unit([to[0], 0.0, to[2]])) else { return false };
    dot(ahead, level) >= IN_VIEW_COS && dot(axis(placed, 2), scale(to, -1.0 / distance)) > 0.3
}

/// The watch's place on a controller (SteamVR's controller space: X right, Y up, Z back towards the wrist): on the back
/// of the wrist (out of the back of the hand: −X on the left controller, +X on the right), 18 cm towards the elbow and
/// 3.5 cm down, as a watch is worn; its face out of the wrist, turned a little up and towards the elbow, so that it faces
/// the eyes as the wrist turns to look at it. Its picture's top is towards the thumb.
pub fn on_wrist(right: bool) -> Matrix34 {
    let side = if right { 1.0 } else { -1.0 };
    let z = unit([side, 0.3, 0.45]).expect("a direction");
    let x = unit(cross([0.0, 1.0, 0.0], z)).expect("not vertical");
    from_axes(x, cross(z, x), z, [side * 0.035, -0.035, 0.18])
}

/// The eyes' place and their up (the head's +Y), in the space of `grip`, a controller's pose: what the wrist's parts turn to.
pub fn eyes_in(grip: &Matrix34, head: &Matrix34) -> (V3, V3) {
    let inv = inverse(grip);
    (apply(&inv, position(head)), rotate(&inv, axis(head, 1)))
}

/// Eyes for when SteamVR gives no head pose: 40 cm before the watch's face, its top up, so the wrist's parts keep the
/// place [`on_wrist`] gives them.
pub fn eyes_before_watch(right: bool) -> (V3, V3) {
    let w = on_wrist(right);
    (apply(&w, [0.0, 0.0, 0.4]), axis(&w, 1))
}

/// `m` turned about its own +Z (its face stays where it looks) so that its picture's top is `up` as far as it can be.
///
/// The watch's frame ([`on_wrist`]) takes its top from the controller's +Y, the thumb's side: right way up while the
/// hand is held thumb up, as the sandbox's emulated arm was, but upside down for the pose people look at a watch in,
/// palm down with the thumb towards the chest (Enzo's headset, 2026-11-16). Turned to the eyes' up it reads right way up
/// whatever way the wrist is turned.
pub fn upright(m: &Matrix34, up: V3) -> Matrix34 {
    let z = axis(m, 2);
    match unit(sub(up, scale(z, dot(up, z)))) {
        Some(y) => from_axes(cross(y, z), y, z, position(m)),
        None => *m,
    }
}

/// The watch on the `right` wrist or the left, in its controller's space, its face's top turned to `up` (the eyes' up
/// in that space, [`eyes_in`]).
pub fn watch_upright(right: bool, up: V3) -> Matrix34 {
    upright(&on_wrist(right), up)
}

/// The middle of a button beside the watch from the watch's: along the arm towards the elbow, clear of the watch's disc.
const BESIDE_M: f32 = super::watch::WIDTH_M + 0.007;

/// [`watch_upright`] for the button beside the watch (batch 1237): on the same wrist, turned the same way.
pub fn beside_watch(right: bool, up: V3) -> Matrix34 {
    let mut watch = on_wrist(right);
    let z = axis(&watch, 2);
    let elbow = unit(sub([0.0, 0.0, 1.0], scale(z, z[2]))).expect("the watch does not face the elbow");
    let at = add(position(&watch), scale(elbow, BESIDE_M));
    for (row, x) in at.into_iter().enumerate() {
        watch.m[row][3] = x;
    }
    upright(&watch, up)
}

/// A quad `height` tall that faces `eyes` (in the controller's space, as `up`), just over the watch as the eyes see it:
/// its picture's top is the eyes' up, it stands `gap` clear of the watch's disc and `lift` before the wrist towards the
/// eyes (never in the arm, never on the watch). The menu mismatch strip's place.
pub fn over_watch(right: bool, eyes: V3, up: V3, height: f32, gap: f32, lift: f32) -> Matrix34 {
    let w = on_wrist(right);
    let face = |at: V3| {
        let z = unit(sub(eyes, at)).unwrap_or(axis(&w, 2));
        let y = unit(sub(up, scale(z, dot(up, z)))).or_else(|| unit(sub(axis(&w, 1), scale(z, dot(axis(&w, 1), z))))).unwrap_or([0.0, 1.0, 0.0]);
        (cross(y, z), y, z)
    };
    let watch = position(&w);
    let (_, y, z) = face(watch);
    let rise = super::watch::WIDTH_M / 2.0 + gap + height / 2.0;
    let at = add(add(watch, scale(y, rise)), scale(z, lift));
    let (x, y, z) = face(at);
    from_axes(x, y, z, at)
}

/// How much the watch shows (0 to 1), as XSOverlay's wrist does: as its face turns to the eyes and the eyes look at it.
pub fn watch_shown(watch: &Matrix34, head: &Matrix34) -> f32 {
    let Some(to_eyes) = unit(sub(position(head), position(watch))) else { return 0.0 };
    let facing = dot(axis(watch, 2), to_eyes);
    let looking = dot(axis(head, 2), to_eyes);
    ramp(facing, 0.35, 0.7) * ramp(looking, 0.75, 0.9)
}

/// The watch on the `right` wrist of a controller at `grip` is about to show for eyes at `head` ([`watch_shown`] with
/// some room): what wakes the overlay's loop while nothing of ours shows (`overlay::quiet`), a little before the watch
/// starts to fade in, as [`super::watch::Watch::place`] places it.
pub fn watch_near(grip: &Matrix34, head: &Matrix34, right: bool) -> bool {
    const ROOM: f32 = 0.1;
    let watch = compose(grip, &watch_upright(right, eyes_in(grip, head).1));
    let Some(to_eyes) = unit(sub(position(head), position(&watch))) else { return false };
    dot(axis(&watch, 2), to_eyes) > 0.35 - ROOM && dot(axis(head, 2), to_eyes) > 0.75 - ROOM
}

/// 0 below `from`, 1 past `to`, eased between.
fn ramp(x: f32, from: f32, to: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A laser's beam `length` long from its tip, as an overlay on its controller: `tip` in the controller's space, `eyes`
/// there too. Its +Y runs along the laser (its picture's top at the far end), its middle halfway, its face turned
/// about the laser towards the eyes, so that it is never seen edge on.
pub fn beam(tip: &Matrix34, length: f32, eyes: V3) -> Matrix34 {
    let (o, d) = ray(tip);
    along(o, d, length, eyes)
}

/// What is `length` long from `o` along `d` (one long), as an overlay turned about that line to the eyes ([`beam`]).
pub fn along(o: V3, d: V3, length: f32, eyes: V3) -> Matrix34 {
    let middle = add(o, scale(d, length / 2.0));
    let to_eyes = sub(eyes, middle);
    let z = unit(sub(to_eyes, scale(d, dot(to_eyes, d)))).or_else(|| unit(cross([1.0, 0.0, 0.0], d))).unwrap_or([0.0, 1.0, 0.0]);
    from_axes(cross(d, z), d, z, middle)
}

/// A value that springs towards its target, out of egui (the overlays' fades and the like), with the interface's
/// spring presets.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Follow {
    pub value: f32,
    velocity: f32,
}

impl Follow {
    pub fn at(value: f32) -> Self {
        Self { value, velocity: 0.0 }
    }

    /// `dt` seconds towards `target`; returns whether it still moves.
    pub fn step(&mut self, target: f32, dt: f32, s: Spring) -> bool {
        let mut dt = dt.clamp(0.0, 0.05);
        while dt > 0.0 {
            let h = dt.min(1.0 / 240.0);
            dt -= h;
            let a = (-s.stiffness * (self.value - target) - s.damping * self.velocity) / s.mass;
            self.velocity += a * h;
            self.value += self.velocity * h;
        }
        let still = (self.value - target).abs() < 0.002 && self.velocity.abs() < 0.02;
        if still || !self.value.is_finite() {
            *self = Self::at(target);
        }
        !still
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Before a mirror it says what it says in front of it, wherever that stands and however it is turned: as large as before for the eyes, and no corner
    /// of it behind.
    #[test]
    fn what_is_to_be_read_is_before_the_mirror() {
        let head = turned(0.3, 0.0, 0.0, [0.4, 1.7, 0.2]);
        let eyes = position(&head);
        let card = Quad { transform: before_eyes(&head, 0.57, 0.28), width: 0.37, height: 0.12 };
        let ahead = scale(axis(&head, 2), -1.0);
        let (mut moved, mut in_it) = (0, 0);
        for far in [0.4, 0.5, 0.6, 0.8, 1.1, 2.0] {
            for (yaw, pitch) in [(0.3, 0.0), (0.9, 0.0), (-0.4, 0.0), (0.3, 0.7), (0.3, -0.7), (1.3, 0.2)] {
                let at = add(add(eyes, scale(ahead, far)), [0.0, -0.7, 0.0]);
                let mirror = Quad { transform: turned(yaw, pitch, 0.0, at), width: 1.4, height: 1.7 };
                let is = card.before(&mirror, eyes).unwrap_or(card);
                moved += usize::from(is != card);
                // Their head is all but in the glass: before it the card would be nearer than 25 cm, so it stays.
                let nearest = [[-0.5, -0.5], [0.5, -0.5], [0.5, 0.5], [-0.5, 0.5]].iter().filter_map(|c| {
                    let to = sub(apply(&card.transform, [c[0] * card.width, c[1] * card.height, 0.0]), eyes);
                    Some(mirror.hit(eyes, unit(to)?, 0.05)?.distance / length(to))
                });
                if nearest.fold(f32::INFINITY, f32::min) * 0.85 * length(sub(position(&card.transform), eyes)) < 0.25 {
                    assert_eq!(is, card, "{far} {yaw} {pitch}");
                    in_it += 1;
                    continue;
                }
                let seen = |q: &Quad| q.width / length(sub(position(&q.transform), eyes));
                assert!((seen(&is) - seen(&card)).abs() < 1e-3 && is.before(&mirror, eyes).is_none(), "{far} {yaw} {pitch}: {is:?}");
                for corner in [[-0.5, -0.5], [0.5, -0.5], [0.5, 0.5], [-0.5, 0.5]] {
                    let p = apply(&is.transform, [corner[0] * is.width, corner[1] * is.height, 0.0]);
                    let to = sub(p, eyes);
                    if let Some(hit) = mirror.hit(eyes, unit(to).unwrap(), 0.0) {
                        assert!(hit.distance > length(to), "{far} {yaw} {pitch}: the mirror is before a corner of it");
                    }
                }
            }
        }
        assert!((6..30).contains(&moved) && in_it <= 4, "{moved}, {in_it}");
    }

    /// A turn of `yaw`, `pitch` and `roll` (radians, about +Y, +X, +Z in that order) at `p`.
    fn turned(yaw: f32, pitch: f32, roll: f32, p: V3) -> Matrix34 {
        let about = |m: &Matrix34, axis_index: usize, angle: f32| {
            let (s, c) = angle.sin_cos();
            let r = match axis_index {
                0 => from_axes([1.0, 0.0, 0.0], [0.0, c, s], [0.0, -s, c], [0.0; 3]),
                1 => from_axes([c, 0.0, -s], [0.0, 1.0, 0.0], [s, 0.0, c], [0.0; 3]),
                _ => from_axes([c, s, 0.0], [-s, c, 0.0], [0.0, 0.0, 1.0], [0.0; 3]),
            };
            compose(m, &r)
        };
        let m = from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], p);
        about(&about(&about(&m, 1, yaw), 0, pitch), 2, roll)
    }

    #[test]
    fn a_bent_face_is_met_where_it_is() {
        let quad = Quad { transform: before_eyes(&turned(0.4, 0.0, 0.0, [0.2, 1.6, 0.1]), 1.3, 0.1), width: 1.2, height: 0.7 };
        let eyes = [0.25, 1.5, 0.05];
        for bend in [0.0, 0.05, 0.12, 0.2] {
            for uv in [[0.5, 0.5], [0.02, 0.1], [0.97, 0.9], [0.3, 0.5]] {
                let at = quad.point(bend, uv);
                let hit = quad.bent_hit(bend, eyes, unit(sub(at, eyes)).unwrap()).unwrap();
                assert!((hit.uv[0] - uv[0]).abs() < 1e-3 && (hit.uv[1] - uv[1]).abs() < 1e-3, "{bend} {uv:?}: {hit:?}");
                assert!(length(sub(hit.point, at)) < 1e-3);
            }
            assert!(quad.bent_hit(bend, eyes, axis(&quad.transform, 2)).is_none(), "looking away from it, {bend}");
        }
        // Bent, its sides are nearer the viewer than its middle's plane.
        assert!(dot(sub(quad.point(0.2, [0.0, 0.5]), position(&quad.transform)), axis(&quad.transform, 2)) > 0.05);
    }

    #[test]
    fn a_screen_is_in_sight_before_the_eyes_and_not_behind_them() {
        let head = turned(0.0, 0.0, 0.0, [0.0, 1.6, 0.0]);
        let quad = Quad { transform: before_eyes(&head, 1.2, 0.0), width: 1.0, height: 0.56 };
        let looking = |yaw: f32| quad.in_sight(&turned(yaw.to_radians(), 0.0, 0.0, [0.0, 1.6, 0.0]));
        assert!(looking(0.0) && looking(50.0) && looking(80.0), "a side of it is still near the edge of the view");
        assert!(!looking(120.0) && !looking(180.0));
    }

    #[test]
    fn the_button_beside_the_watch_is_clear_of_it_on_both_wrists() {
        for right in [false, true] {
            let up = [0.0, 1.0, 0.0];
            let (watch, beside) = (watch_upright(right, up), beside_watch(right, up));
            let away = sub(position(&beside), position(&watch));
            assert!((length(away) - BESIDE_M).abs() < 1e-5 && away[2] > 0.0, "towards the elbow: {away:?}");
            assert!(dot(away, axis(&watch, 2)).abs() < 1e-5, "on the watch's plane");
        }
    }

    /// Batch 1230 idle: the loop that sleeps while nothing of ours shows is woken whenever the watch would start to show,
    /// and not while the hands hang at the sides.
    #[test]
    fn watch_near_holds_wherever_the_watch_shows_at_all() {
        let head = turned(0.0, -0.3, 0.0, [0.0, 1.7, 0.0]);
        let mut shown = 0;
        let steps = 14;
        for right in [false, true] {
            for i in 0..steps {
                for j in 0..steps {
                    for k in 0..steps {
                        let a = |n: i32| (n as f32 / steps as f32) * std::f32::consts::TAU;
                        for at in [[-0.15, 1.3, -0.35], [0.1, 1.45, -0.3], [0.0, 1.2, -0.2]] {
                            let grip = turned(a(i), a(j), a(k), at);
                            let watch = compose(&grip, &watch_upright(right, eyes_in(&grip, &head).1));
                            if watch_shown(&watch, &head) > 0.0 {
                                shown += 1;
                                assert!(watch_near(&grip, &head, right), "shows at {i} {j} {k} {at:?}, not near");
                            }
                        }
                    }
                }
            }
        }
        assert!(shown > 20, "the sweep shows the watch somewhere ({shown})");
        let standing = turned(0.0, 0.0, 0.0, [0.0, 1.7, 0.0]);
        for (right, x) in [(false, -0.25), (true, 0.25)] {
            assert!(!watch_near(&turned(0.0, 0.0, 0.0, [x, 0.9, -0.1]), &standing, right), "hands at the sides");
        }
    }

    fn close(a: V3, b: V3) -> bool {
        length(sub(a, b)) < 1e-4
    }

    /// VRChat's Touch laser as measured in the sandbox (2026-11-16): 40 degrees under the controller's −Z, straight ahead, through
    /// (0, −3.45, 2.88) cm; and how far SteamVR's Quest Pro tip (render model `tip`, which our laser used) lands from it.
    #[test]
    fn vrchats_touch_laser_is_the_measured_line() {
        let (o, d) = ray(&vrchat_touch_laser(&Matrix34::IDENTITY));
        assert!(close(o, [0.0, -0.0345, 0.0288]));
        assert!(close(d, [0.0, -40f32.to_radians().sin(), -40f32.to_radians().cos()]));
        // Turned and moved with the controller.
        let held = from_axes([0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.2, 1.3, -0.4]);
        let (o2, d2) = ray(&vrchat_touch_laser(&held));
        assert!(close(o2, [0.2 + 0.0288, 1.3 - 0.0345, -0.4]) && close(d2, [-40f32.to_radians().cos(), -40f32.to_radians().sin(), 0.0]));
        // The Quest Pro's tip (right hand), against VRChat's line on a plane square to VRChat's laser at 15 cm, 0.5 m and 1 m: 2.4, 3.7 and 5.8 cm apart.
        let (s, c) = 37.4f32.to_radians().sin_cos();
        let tip = from_axes([1.0, 0.0, 0.0], [0.0, c, -s], [0.0, s, c], [-0.016694, -0.02522, 0.024687]);
        let (to, td) = ray(&tip);
        for (at, low, high) in [(0.15, 0.022, 0.026), (0.5, 0.035, 0.038), (1.0, 0.056, 0.06)] {
            let target = add(o, scale(d, at));
            let t = dot(sub(target, to), d) / dot(td, d);
            let off = length(sub(add(to, scale(td, t)), target));
            assert!(off > low && off < high, "{at} m: {off}");
        }
    }

    fn head_at(p: V3) -> Matrix34 {
        from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], p)
    }

    /// A head at `p` turned `yaw` radians left (looking along −Z when 0).
    fn head_turned(p: V3, yaw: f32) -> Matrix34 {
        let (s, c) = yaw.sin_cos();
        from_axes([c, 0.0, -s], [0.0, 1.0, 0.0], [s, 0.0, c], p)
    }

    #[test]
    fn poses_compose_and_invert() {
        let a = offset(&head_turned([0.3, 1.2, -0.4], 0.7), [0.1, 0.0, 0.2]);
        let b = facing([1.0, 1.0, -2.0], [0.0, 1.6, 0.0], [0.0, 1.0, 0.0]).unwrap();
        let ab = compose(&a, &b);
        let back = compose(&inverse(&a), &ab);
        for i in 0..3 {
            for j in 0..4 {
                assert!((back.m[i][j] - b.m[i][j]).abs() < 1e-5);
            }
        }
        assert!(close(apply(&inverse(&b), apply(&b, [0.2, -0.3, 0.5])), [0.2, -0.3, 0.5]));
        // A rotation drifted off is made one again; nonsense is not a pose.
        let mut drifted = b;
        drifted.m[0][0] += 0.01;
        let fixed = orthonormal(&drifted).unwrap();
        assert!((dot(axis(&fixed, 0), axis(&fixed, 2))).abs() < 1e-5 && (length(axis(&fixed, 1)) - 1.0).abs() < 1e-5);
        assert!(orthonormal(&Matrix34 { m: [[f32::NAN; 4]; 3] }).is_none());
        assert!(orthonormal(&Matrix34 { m: [[0.0; 4]; 3] }).is_none());
    }

    #[test]
    fn a_laser_meets_a_panel_where_it_points() {
        // A panel 0.8 × 0.5 m, a metre ahead of the origin, facing back at it.
        let panel = Quad { transform: facing([0.0, 1.5, -1.0], [0.0, 1.5, 0.0], [0.0, 1.0, 0.0]).unwrap(), width: 0.8, height: 0.5 };
        let hit = panel.hit([0.0, 1.5, 0.0], [0.0, 0.0, -1.0], 0.0).unwrap();
        assert!((hit.distance - 1.0).abs() < 1e-5 && (hit.uv[0] - 0.5).abs() < 1e-5 && (hit.uv[1] - 0.5).abs() < 1e-5);
        // Up and to the right: the picture's top right (v from the top).
        let d = unit([0.3, 0.2, -1.0]).unwrap();
        let hit = panel.hit([0.0, 1.5, 0.0], d, 0.0).unwrap();
        assert!((hit.uv[0] - (0.5 + 0.3 / 0.8)).abs() < 1e-4 && (hit.uv[1] - (0.5 - 0.2 / 0.5)).abs() < 1e-4, "{:?}", hit.uv);
        // Past its edge: a miss, but the plane still says where (a press held there).
        let past = unit([0.6, 0.0, -1.0]).unwrap();
        assert!(panel.hit([0.0, 1.5, 0.0], past, 0.0).is_none());
        assert!(panel.plane_hit([0.0, 1.5, 0.0], past).unwrap().uv[0] > 1.0);
        assert!(panel.hit([0.0, 1.5, 0.0], past, 0.25).is_some(), "within the margin");
        // Pointing away, or along the plane: nothing.
        assert!(panel.hit([0.0, 1.5, 0.0], [0.0, 0.0, 1.0], 0.0).is_none());
        assert!(panel.plane_hit([0.0, 1.5, 0.0], [1.0, 0.0, 0.0]).is_none());
        // From behind it works too (the panel shows its back mirrored; the caller flips u).
        let behind = panel.hit([0.1, 1.5, -2.0], [0.0, 0.0, 1.0], 0.0).unwrap();
        assert!((behind.uv[0] - (0.5 + 0.1 / 0.8)).abs() < 1e-4);
        // A fingertip 3 cm off the middle of its face.
        let (near, gap) = panel.nearest([0.0, 1.5, -0.97]);
        assert!((gap - 0.03).abs() < 1e-4 && (near.uv[0] - 0.5).abs() < 1e-4);
    }

    #[test]
    fn it_opens_before_the_eyes_facing_them() {
        let head = head_turned([0.2, 1.7, 0.1], std::f32::consts::FRAC_PI_2);
        let t = before_eyes(&head, 0.7, 0.12);
        // Turned a quarter left the head looks down −X: ahead is −X.
        assert!(close(position(&t), [0.2 - 0.7, 1.58, 0.1]), "{:?}", position(&t));
        let to_eyes = unit(sub(position(&head), position(&t))).unwrap();
        assert!(close(axis(&t, 2), to_eyes), "faces the eyes");
        assert!(axis(&t, 0)[1].abs() < 1e-5, "upright: its right is level");
        assert!(in_view(&t, &head), "what opens before the eyes is in view");
        // A head looking straight down still gets a panel ahead, level.
        let down = from_axes([1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [0.0, 1.7, 0.0]);
        assert!(position(&before_eyes(&down, 0.7, 0.12)).iter().all(|v| v.is_finite()));
    }

    #[test]
    fn a_panel_left_out_of_view_does_not_open_there() {
        let head = head_at([0.0, 1.7, 0.0]);
        let ahead = before_eyes(&head, 0.8, 0.1);
        assert!(in_view(&ahead, &head));
        assert!(!in_view(&ahead, &head_turned([0.0, 1.7, 0.0], std::f32::consts::FRAC_PI_2)), "the head turned away");
        assert!(!in_view(&ahead, &head_turned([0.0, 1.7, 0.0], 0.8)), "46° off");
        assert!(in_view(&ahead, &head_turned([0.0, 1.7, 0.0], 0.5)), "29° off");
        assert!(!in_view(&ahead, &head_at([0.0, 1.7, 3.0])), "walked away from it");
        assert!(!in_view(&ahead, &head_at([0.0, 1.7, -0.85])), "walked past it: behind the head");
        // Facing away from the eyes (seen from its back).
        let turned = compose(&ahead, &head_turned([0.0; 3], std::f32::consts::PI));
        assert!(!in_view(&turned, &head));
    }

    #[test]
    fn a_held_panel_rides_the_hand_turned_towards_the_eyes() {
        let head = head_at([0.0, 1.7, 0.0]);
        let panel = before_eyes(&head, 0.7, 0.12);
        // Taken by its handle, under it.
        let hand = apply(&panel, [0.0, -0.3, 0.05]);
        let then = carry(hand, &head);
        let still = carried(&then, &then, &panel);
        assert!(close(position(&still), position(&panel)) && close(axis(&still, 0), axis(&panel, 0)), "not moved yet: where it was");
        // The hand moves 30 cm right: the panel goes right with it and turns to keep facing the eyes.
        let moved = add(hand, [0.3, 0.0, 0.0]);
        let now = carried(&carry(moved, &head), &then, &panel);
        assert!(position(&now)[0] > 0.3, "{:?}", position(&now));
        let to_eyes = unit(sub(position(&head), position(&now))).unwrap();
        assert!(dot(axis(&now, 2), to_eyes) > 0.98, "still faces the eyes");
        // The hand back where it took it: the panel back where it was.
        let back = carried(&carry(hand, &head), &then, &panel);
        assert!(close(position(&back), position(&panel)) && close(axis(&back, 2), axis(&panel, 2)));
        // Raised 20 cm: it rises the same, its middle as far from the hand as when taken.
        let raised = carried(&carry(add(hand, [0.0, 0.2, 0.0]), &head), &then, &panel);
        let (was, is) = (length(sub(position(&panel), hand)), length(sub(position(&raised), add(hand, [0.0, 0.2, 0.0]))));
        assert!((was - is).abs() < 1e-4);
        // A hand straight under the eyes still makes a frame.
        let under = carry([0.0, 1.0, 0.0], &head);
        assert!(position(&carried(&under, &then, &panel)).iter().all(|v| v.is_finite()));
    }

    #[test]
    fn the_watch_sits_on_the_back_of_the_wrist_clear_of_the_coverage_panel() {
        for right in [false, true] {
            let w = on_wrist(right);
            let det = dot(axis(&w, 0), cross(axis(&w, 1), axis(&w, 2)));
            assert!((det - 1.0).abs() < 1e-5, "a rotation");
            let face = axis(&w, 2);
            assert_eq!(face[0] > 0.0, right, "out of the back of the hand");
            assert!(face[1] > 0.0 && face[2] > 0.0, "a little up and towards the elbow");
            assert!(axis(&w, 1)[1] > 0.8, "its top towards the thumb");
            // The coverage panel (20 × 15 cm) on the same controller: the watch's disc stays clear of it.
            let coverage = Quad { transform: crate::overlay::coverage::on_hand(), width: crate::overlay::coverage::WIDTH_M, height: 0.15 };
            for k in 0..16 {
                let a = k as f32 / 16.0 * std::f32::consts::TAU;
                let rim = apply(&w, [a.cos() * super::super::watch::WIDTH_M / 2.0, a.sin() * super::super::watch::WIDTH_M / 2.0, 0.0]);
                assert!(coverage.nearest(rim).1 > 0.015, "{right} {k}: {}", coverage.nearest(rim).1);
            }
        }
    }

    #[test]
    fn the_watch_shows_as_the_wrist_turns_to_the_eyes() {
        let head = head_at([0.0, 1.6, 0.0]);
        // Before the chest, 35 cm ahead and 40 cm down, facing the eyes: shown.
        let at = [0.0, 1.2, -0.35];
        let facing_eyes = facing(at, position(&head), [0.0, 1.0, 0.0]).unwrap();
        let head_looking = facing(position(&head), at, [0.0, 1.0, 0.0]).map(|m| compose(&m, &head_turned([0.0; 3], std::f32::consts::PI))).unwrap();
        // (`facing` turns +Z to the target; a head looks along −Z, hence the half turn.)
        assert!(watch_shown(&facing_eyes, &head_looking) > 0.99);
        // The eyes look ahead instead (49° above it): faded out.
        assert!(watch_shown(&facing_eyes, &head) < 0.01, "{}", watch_shown(&facing_eyes, &head));
        // Looked at, but the wrist turned away (its face sideways): faded out.
        let sideways = compose(&facing_eyes, &head_turned([0.0; 3], std::f32::consts::FRAC_PI_2));
        assert!(watch_shown(&sideways, &head_looking) < 0.01);
        // Half turned: part way.
        let half = compose(&facing_eyes, &head_turned([0.0; 3], 0.95));
        let part = watch_shown(&half, &head_looking);
        assert!(part > 0.05 && part < 0.95, "{part}");
    }

    #[test]
    fn a_beam_runs_along_the_laser_facing_the_eyes() {
        // A tip at the controller's origin pointing down its −Z, the eyes above and behind.
        let tip = Matrix34::IDENTITY;
        let b = beam(&tip, 2.0, [0.0, 0.4, 0.3]);
        assert!(close(position(&b), [0.0, 0.0, -1.0]), "its middle halfway");
        assert!(close(axis(&b, 1), [0.0, 0.0, -1.0]), "its top at the far end");
        let z = axis(&b, 2);
        assert!(z[1] > 0.99 && dot(z, axis(&b, 1)).abs() < 1e-5, "turned up to the eyes, square to the laser: {z:?}");
        // Eyes straight along the laser: any turn, still a rotation.
        let along = beam(&tip, 1.0, [0.0, 0.0, 1.0]);
        assert!((dot(axis(&along, 0), cross(axis(&along, 1), axis(&along, 2))) - 1.0).abs() < 1e-5);
    }

    #[test]
    fn a_follow_springs_and_settles() {
        let mut f = Follow::at(0.0);
        let mut moving = true;
        let mut steps = 0;
        while moving && steps < 1000 {
            moving = f.step(1.0, 1.0 / 90.0, Spring::SOFT);
            steps += 1;
        }
        assert_eq!(f.value, 1.0, "settles exactly on its target");
        assert!(steps < 200, "within a couple of seconds: {steps}");
        assert!(!f.step(1.0, 0.011, Spring::SOFT), "at rest it stays");
    }
}
