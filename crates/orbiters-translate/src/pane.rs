//! A pane that translation looks through (batch 2026-11-30 M, round 10): a flat rectangle in the room that chooses what is read
//! and which translations show. Two of them, one rule:
//!
//! - the hand-held frame ("Where translations show": Hand-held frame): a frame held in a hand, aimed at what is to be translated.
//!   It is a window, not a screen: the app cannot render the world from the hand, so the frame shows the world as the eyes see it
//!   through it, and the translations lie on the text behind it, as in the world, only those seen through it. What is read is the
//!   part of the eye's picture inside the frame's outline ([`Pane::read_area`]), so a frame aimed at one sign reads that sign
//!   alone, at the eye's full resolution;
//! - VRChat's camera panel (the Translate control by VRChat's camera): its viewfinder is a picture of what the camera looks at,
//!   in the room, where the eyes see it. The panel found in the eye's picture is the pane: what it shows is read and its
//!   translations lie on it.
//!
//! Translation runs only while a pane is held steadily ([`Steady`]) and in view: a pane swung about or out of view reads nothing.

use crate::geometry::{add, apply, axis, cross, dot, norm, origin, ray_plane, scale, sub, EyeView, M34, V3};

/// A rectangle in the room: its middle and axes (x along its width, y up its height, z out of its face towards whoever looks
/// through it), and its size in metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pane {
    pub pose: M34,
    pub size: [f32; 2],
}

/// The hand-held frame's size (metres): a postcard, wide enough for a sign seen from a few metres, small enough not to hide the
/// room.
pub const FRAME_SIZE: [f32; 2] = [0.18, 0.12];
/// Where the frame's middle is in the controller's own space (SteamVR's: x right, y up, -z where it points): ahead of the hand
/// and a little up, its face across the pointing direction, so that pointing at a sign puts it in the frame.
pub const FRAME_IN_HAND: V3 = [0.0, 0.03, -0.11];

/// The frame held by a controller at `controller` (standing space).
pub fn frame_in_hand(controller: &M34) -> Pane {
    let at = apply(controller, FRAME_IN_HAND);
    let mut pose = *controller;
    for (row, value) in pose.iter_mut().zip(at) {
        row[3] = value;
    }
    Pane { pose, size: FRAME_SIZE }
}

/// The frame's place in the controller's space, as SteamVR's tracked-device-relative transform wants it.
pub fn frame_offset() -> M34 {
    [[1.0, 0.0, 0.0, FRAME_IN_HAND[0]], [0.0, 1.0, 0.0, FRAME_IN_HAND[1]], [0.0, 0.0, 1.0, FRAME_IN_HAND[2]]]
}

/// A part of an eye's picture this small (pixels, its shorter side) is not read: the pane is too far or seen edge on.
pub const SMALLEST_AREA: f32 = 64.0;
/// Around the pane's outline, this share of its size is read too (a sign half in the frame is still read whole).
const AREA_MARGIN: f32 = 0.08;

impl Pane {
    /// Its four corners (standing space), clockwise from the top left as seen from its face.
    pub fn corners(&self) -> [V3; 4] {
        let (x, y) = (scale(axis(&self.pose, 0), self.size[0] / 2.0), scale(axis(&self.pose, 1), self.size[1] / 2.0));
        let c = origin(&self.pose);
        [add(sub(c, x), y), add(add(c, x), y), sub(add(c, x), y), sub(sub(c, x), y)]
    }

    /// The part of an eye's picture `view` (whole picture, pixels) its outline covers, widened a little: `[x, y, w, h]`, inside
    /// the picture. `None` when a corner is behind the eye, the eye looks at its back, or the part is smaller than
    /// [`SMALLEST_AREA`].
    pub fn read_area(&self, view: &EyeView) -> Option<[u32; 4]> {
        let eye = origin(&view.eye);
        if dot(sub(eye, origin(&self.pose)), axis(&self.pose, 2)) <= 0.0 {
            return None;
        }
        let points: Option<Vec<[f32; 2]>> = self.corners().iter().map(|c| view.project(*c)).collect();
        let points = points?;
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for p in &points {
            (x0, y0, x1, y1) = (x0.min(p[0]), y0.min(p[1]), x1.max(p[0]), y1.max(p[1]));
        }
        let (mx, my) = ((x1 - x0) * AREA_MARGIN, (y1 - y0) * AREA_MARGIN);
        let (x0, y0) = ((x0 - mx).max(0.0), (y0 - my).max(0.0));
        let (x1, y1) = ((x1 + mx).min(view.size[0]), (y1 + my).min(view.size[1]));
        if x1 - x0 < SMALLEST_AREA || y1 - y0 < SMALLEST_AREA {
            return None;
        }
        Some([x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32])
    }

    /// Whether `point` (standing space) is seen through it from `eye`: the line between them crosses its face inside its outline
    /// (widened by `margin` metres), and the point lies on or beyond it. A translation on VRChat's camera panel lies on the pane
    /// itself, a sign seen through the hand-held frame beyond it.
    pub fn sees(&self, eye: V3, point: V3, margin: f32) -> bool {
        let normal = axis(&self.pose, 2);
        let to = sub(point, eye);
        let length = norm(to);
        if length < 1e-4 || dot(sub(eye, origin(&self.pose)), normal) <= 0.0 {
            return false;
        }
        let d = scale(to, 1.0 / length);
        let Some(t) = ray_plane(eye, d, origin(&self.pose), normal) else { return false };
        // On the pane (a few centimetres either side) or beyond it.
        if t > length + 0.03 {
            return false;
        }
        let hit = sub(add(eye, scale(d, t)), origin(&self.pose));
        dot(hit, axis(&self.pose, 0)).abs() <= self.size[0] / 2.0 + margin && dot(hit, axis(&self.pose, 1)).abs() <= self.size[1] / 2.0 + margin
    }
}

/// How fast a pane may move and still be read: a frame swung about smears what it shows, and what is read would be gone by the
/// time its translation came.
pub const STEADY_TURN_DEG_S: f32 = 45.0;
pub const STEADY_MOVE_M_S: f32 = 0.35;
/// Over how long a pane's motion is judged.
const STEADY_OVER_S: f64 = 0.15;

/// A pane's recent places, to tell it is held steadily.
#[derive(Clone, Debug, Default)]
pub struct Steady {
    places: std::collections::VecDeque<(f64, M34)>,
}

impl Steady {
    /// Its place at `now` (seconds).
    pub fn push(&mut self, now: f64, pose: M34) {
        self.places.push_back((now, pose));
        while self.places.front().is_some_and(|(t, _)| now - t > 2.0 * STEADY_OVER_S) {
            self.places.pop_front();
        }
    }

    /// Forgotten: the pane went (put away, out of view).
    pub fn clear(&mut self) {
        self.places.clear();
    }

    /// How fast it turned (degrees a second, its face) and moved (metres a second) over the last [`STEADY_OVER_S`].
    pub fn speeds(&self) -> Option<(f32, f32)> {
        let (t1, last) = self.places.back()?;
        let (t0, first) = self.places.iter().find(|(t, _)| t1 - t <= STEADY_OVER_S)?;
        let dt = (t1 - t0) as f32;
        if dt < 0.02 {
            return None;
        }
        let (a, b) = (axis(first, 2), axis(last, 2));
        let turned = norm(cross(a, b)).atan2(dot(a, b)).to_degrees();
        let moved = norm(sub(origin(last), origin(first)));
        Some((turned / dt, moved / dt))
    }

    /// Held steadily: still enough to read through it. Not known yet (just taken up), not steady.
    pub fn steady(&self) -> bool {
        self.speeds().is_some_and(|(turn, moved)| turn <= STEADY_TURN_DEG_S && moved <= STEADY_MOVE_M_S)
    }
}

/// The hand-held frame's picture, `w` x `h` (straight RGBA): its four corners marked in `colour`, with a dark edge for any
/// background, nothing between them (nothing floating has a frame: what it shows is the room). `reading` adds a small dot in its
/// top right corner while a look is being read or translated through it.
pub fn frame_picture(w: u32, h: u32, colour: [u8; 3], reading: bool) -> Vec<u8> {
    let mut px = vec![0u8; (w * h * 4) as usize];
    let s = w.min(h) as f32;
    let (arm, thick, edge) = ((s * 0.22).round() as i32, (s * 0.035).round().max(2.0) as i32, (s * 0.015).round().max(1.0) as i32);
    let put = |px: &mut Vec<u8>, x: i32, y: i32, c: [u8; 4]| {
        if x >= 0 && y >= 0 && (x as u32) < w && (y as u32) < h {
            let i = ((y as u32 * w + x as u32) * 4) as usize;
            if px[i + 3] < c[3] || c[3] == 255 {
                px[i..i + 4].copy_from_slice(&c);
            }
        }
    };
    let (wi, hi) = (w as i32, h as i32);
    let corners = [(0, 0, 1, 1), (wi - 1, 0, -1, 1), (wi - 1, hi - 1, -1, -1), (0, hi - 1, 1, -1)];
    // The dark edge first, then the colour over it.
    for (pass, grow, c) in [(0, edge, [0, 0, 0, 150]), (1, 0, [colour[0], colour[1], colour[2], 255])] {
        let _ = pass;
        for &(cx, cy, sx, sy) in &corners {
            for a in -grow..arm + grow {
                for t in -grow..thick + grow {
                    put(&mut px, cx + sx * (a + edge), cy + sy * (t + edge), c);
                    put(&mut px, cx + sx * (t + edge), cy + sy * (a + edge), c);
                }
            }
        }
    }
    if reading {
        let r = thick as f32 * 1.6;
        let (dx, dy) = (wi as f32 - arm as f32 * 0.5, arm as f32 * 0.5);
        for y in (dy - r - 2.0) as i32..=(dy + r + 2.0) as i32 {
            for x in (dx - r - 2.0) as i32..=(dx + r + 2.0) as i32 {
                let d = ((x as f32 - dx).powi(2) + (y as f32 - dy).powi(2)).sqrt();
                if d <= r + 1.0 {
                    put(&mut px, x, y, if d <= r { [colour[0], colour[1], colour[2], 255] } else { [0, 0, 0, 150] });
                }
            }
        }
    }
    px
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{Mirror, IDENTITY};

    /// An eye at the origin looking along -z, 90 degrees across, 1000 x 1000 pixels.
    fn eye() -> EyeView {
        EyeView { eye: IDENTITY, mirror: Mirror { from: [-1.0, -1.0], spans: [2.0, 2.0] }, size: [1000.0, 1000.0] }
    }

    /// A pane facing the eye at the origin, its middle at `at`.
    fn facing(at: V3) -> Pane {
        Pane { pose: [[1.0, 0.0, 0.0, at[0]], [0.0, 1.0, 0.0, at[1]], [0.0, 0.0, 1.0, at[2]]], size: FRAME_SIZE }
    }

    #[test]
    fn a_frame_held_ahead_reads_only_what_is_inside_it() {
        // 40 cm ahead: 0.18 m wide is 0.45 tangents, 225 px of 1000, about the middle.
        let area = facing([0.0, 0.0, -0.4]).read_area(&eye()).expect("in view");
        let [x, y, w, h] = area;
        assert!((x as f32 + w as f32 / 2.0 - 500.0).abs() < 2.0 && (y as f32 + h as f32 / 2.0 - 500.0).abs() < 2.0, "{area:?}");
        assert!((w as f32 - 225.0 * (1.0 + 2.0 * AREA_MARGIN)).abs() < 3.0, "{area:?}");
        // Off to the right: its part moves right; out of view: clipped to the picture.
        let right = facing([0.2, 0.0, -0.4]).read_area(&eye()).expect("in view");
        assert!(right[0] > x + 200, "{right:?}");
        let edge = facing([0.42, 0.0, -0.4]).read_area(&eye()).expect("half in view");
        assert!(edge[0] + edge[2] <= 1000, "{edge:?}");
    }

    #[test]
    fn a_frame_behind_far_or_turned_away_reads_nothing() {
        assert_eq!(facing([0.0, 0.0, 0.4]).read_area(&eye()), None, "behind the eye");
        assert_eq!(facing([0.0, 0.0, -6.0]).read_area(&eye()), None, "too small to read");
        let mut away = facing([0.0, 0.0, -0.4]);
        away.pose[0][0] = -1.0;
        away.pose[2][2] = -1.0;
        assert_eq!(away.read_area(&eye()), None, "its back to the eye");
    }

    #[test]
    fn only_what_is_seen_through_it_shows() {
        let frame = facing([0.0, 0.0, -0.4]);
        let eye = [0.0, 0.0, 0.0];
        assert!(frame.sees(eye, [0.0, 0.2, -3.0], 0.0), "a sign behind it, inside its outline");
        assert!(!frame.sees(eye, [1.5, 0.0, -3.0], 0.0), "a sign beside it");
        assert!(!frame.sees(eye, [0.0, 0.0, -0.2], 0.0), "between the eye and the frame");
        assert!(frame.sees(eye, [0.05, 0.0, -0.4], 0.0), "on it (VRChat's camera panel shows its picture on itself)");
        // 0.52 m up at 3 m crosses its face 6.9 cm up: outside its 6 cm, inside 2 cm more; 0.62 m crosses it at 8.3 cm.
        assert!(!frame.sees(eye, [0.0, 0.52, -3.0], 0.0) && frame.sees(eye, [0.0, 0.52, -3.0], 0.02), "a margin");
        assert!(!frame.sees(eye, [0.0, 0.62, -3.0], 0.02), "no more");
    }

    #[test]
    fn the_frame_follows_the_hand_ahead_of_it() {
        let hand: M34 = [[1.0, 0.0, 0.0, 0.1], [0.0, 1.0, 0.0, 1.2], [0.0, 0.0, 1.0, -0.3]];
        let frame = frame_in_hand(&hand);
        let at = origin(&frame.pose);
        assert!((at[0] - 0.1).abs() < 1e-6 && (at[1] - 1.23).abs() < 1e-6 && (at[2] + 0.41).abs() < 1e-6, "{at:?}");
        assert_eq!(frame_offset()[2][3], FRAME_IN_HAND[2]);
    }

    #[test]
    fn a_frame_swung_about_is_not_steady() {
        let turned = |deg: f32, x: f32| crate::geometry::rotation([0.0, 1.0, 0.0], deg.to_radians(), [x, 1.2, -0.4]);
        let mut s = Steady::default();
        assert!(!s.steady(), "just taken up");
        for i in 0..20 {
            s.push(i as f64 / 90.0, turned(0.1 * i as f32, 0.001 * i as f32));
        }
        assert!(s.steady(), "{:?}", s.speeds());
        let mut swung = Steady::default();
        for i in 0..20 {
            swung.push(i as f64 / 90.0, turned(1.5 * i as f32, 0.0));
        }
        assert!(!swung.steady(), "135 degrees a second: {:?}", swung.speeds());
        let mut moved = Steady::default();
        for i in 0..20 {
            moved.push(i as f64 / 90.0, turned(0.0, 0.01 * i as f32));
        }
        assert!(!moved.steady(), "0.9 m a second: {:?}", moved.speeds());
    }

    #[test]
    fn the_frame_is_only_its_corners() {
        let (w, h) = (300, 200);
        let px = frame_picture(w, h, [0, 218, 109], false);
        let alpha = |x: u32, y: u32| px[((y * w + x) * 4 + 3) as usize];
        assert_eq!(alpha(150, 100), 0, "nothing in the middle: the room shows through");
        assert_eq!(alpha(150, 5), 0, "nor along its edges between the corners");
        assert!(alpha(10, 5) > 0 && alpha(w - 11, h - 6) > 0, "its corners are marked");
        let reading = frame_picture(w, h, [0, 218, 109], true);
        assert!(reading.iter().zip(&px).any(|(a, b)| a != b), "reading shows");
    }
}
