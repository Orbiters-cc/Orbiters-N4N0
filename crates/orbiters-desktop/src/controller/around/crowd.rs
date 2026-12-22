//! Who a picture of people is of: everyone its frames show, gathered while the camera flies.
//!
//! Why: until 2026-12-22 the flight asked the face detector about one frame, the first. Of Enzo's six long pictures of people that
//! month, five had no face in it, and the camera went around the person taking the picture and nobody else, with up to five
//! others standing there. Now the worker reads the opening turn's frames and the flight's own as they are recorded
//! (`orbiters-reconstruct --watch-faces`), and [`Crowd`] puts each face where it stands: the same head seen again is one person, one
//! weak box is nobody, a poster is nobody. What the picture was aimed at counts too, face or not ([`aimed_at`]): a person framed
//! from behind, in a mask, or with their head behind the capture strip is still who the picture is of.
//!
//! Places only: nothing here says, keeps or sends who anybody is.

use super::*;

/// The faces the worker found in one recorded frame, with the camera it was seen from.
#[derive(Clone, Debug, Default, PartialEq, serde::Deserialize)]
pub struct Look {
    pub camera_to_world: [f32; 12],
    /// P00, P11, P02, P12.
    pub projection: [f32; 4],
    pub width: u32,
    pub height: u32,
    /// x0, y0, x1, y1, confidence, in the frame's pixels.
    pub boxes: Vec<[f32; 5]>,
    /// The hips of the avatar wearing the capture kit, from the frame's skeleton band.
    #[serde(default)]
    pub hips: Option<V>,
}

/// A place where faces were seen.
#[derive(Clone, Debug)]
struct Spot {
    head: V,
    ground: f32,
    /// How far the best sighting was from its camera: nearer ones place a head better.
    from: f32,
    /// That sighting: the camera's place, the ray to the face, and how far along it the box's size put it.
    seen: (V, V, f32),
    /// Where cameras stood that saw the face.
    eyes: Vec<V>,
    /// The strongest detection.
    confidence: f32,
    /// Depth measured the head, in one sighting at least.
    measured: bool,
    sightings: usize,
}

/// Everyone found so far.
#[derive(Clone, Debug, Default)]
pub struct Crowd {
    /// The wearer, and what the picture was aimed at.
    known: Vec<Person>,
    spots: Vec<Spot>,
}

/// A box at least this wide counts, pixels: a head 11 m away. A single first frame asks for more ([`LEAST_FACE_PX`]).
const LEAST_SEEN_PX: f32 = 28.0;
/// Detections weaker than this say nothing, however many.
const LEAST_CONFIDENCE: f32 = 0.4;
/// Nobody is there for a detector that was never surer than this, however often it says so: over Enzo's pictures of 2026-12 people came
/// at 0.56 to 0.82 in their best frame.
const SURE_CONFIDENCE: f32 = 0.55;
/// Nobody farther than this from where the picture is taken is flown to, metres.
const CROWD_REACH_M: f32 = 9.0;
/// A sighting is a known head's when its ray passes within this of it, metres.
const SAME_RAY_M: f32 = 0.45;
/// How far a head's size is trusted: a box says how far it is within this factor (muzzles, ears, small and large avatars).
const SAME_SIZE: f32 = 1.7;

impl Crowd {
    pub fn new(known: &[Person]) -> Self {
        Self { known: known.to_vec(), spots: Vec::new() }
    }

    /// Someone found otherwise than by their face, unless they are there already.
    pub fn add(&mut self, person: Person) {
        if self.people([f32::NAN; 3]).iter().all(|p| flat(p.head, person.head) >= SAME_BODY_M) {
            self.known.push(person);
        }
    }

    /// Takes a frame's faces in.
    pub fn see(&mut self, look: &Look, seen: &Seen) {
        let (m, p) = (&look.camera_to_world, &look.projection);
        let (w, h) = (look.width as f32, look.height as f32);
        if !(p[0] > 0.0 && p[1] > 0.0 && w > 0.0 && h > 0.0) {
            return;
        }
        let eye = [m[3], m[7], m[11]];
        for b in look.boxes.iter().filter(|b| b[4] >= LEAST_CONFIDENCE && b[2] - b[0] >= LEAST_SEEN_PX) {
            let ray = |px: f32, py: f32| -> V {
                let (x, y) = ((2.0 * px / w - 1.0 + p[2]) / p[0], (1.0 - 2.0 * py / h + p[3]) / p[1]);
                std::array::from_fn(|k| m[k * 4 + 2] + m[k * 4] * x + m[k * 4 + 1] * y)
            };
            let (x, y, width) = ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0, b[2] - b[0]);
            let by_box = HEAD_M * p[0] * w / 2.0 / width;
            let depth = seen.surface_on(eye, ray(x, y), by_box / SAME_SIZE, by_box * SAME_SIZE);
            if let Some(z) = depth {
                let up = b[1] - 0.8 * width;
                let around = [(x - 1.3 * width, y), (x + 1.3 * width, y), (x, up), (x - 1.3 * width, up), (x + 1.3 * width, up)];
                if around.iter().filter_map(|&(x, y)| seen.along(eye, ray(x, y))).filter(|s| (s - z).abs() < POSTER_M).count() >= 4 {
                    continue;
                }
            }
            self.sight(eye, ray(x, y), by_box, depth, b[4]);
        }
        for s in &mut self.spots {
            let known = self.known.iter().map(|p| p.ground).reduce(f32::min);
            s.ground = floor_under(s.head, known, seen);
        }
    }

    /// A face seen from `eye` along `ray`, `by_box` away by its size and `depth` by what depth measured there.
    fn sight(&mut self, eye: V, ray: V, by_box: f32, depth: Option<f32>, confidence: f32) {
        let at = |z: f32| -> V { std::array::from_fn(|k| eye[k] + ray[k] * z) };
        // A head already found: on this ray, about as far as the box says. Asked before depth is believed: a surface behind a head
        // whose own depth is missing (the wearer's is left out: [`Seen::left_out`]) would make one person two.
        let off = |q: V| {
            let t = dot(sub(q, eye), ray) / dot(ray, ray).max(1e-6);
            let fits = t > by_box / SAME_SIZE && t < by_box * SAME_SIZE;
            Some(length(sub(q, at(t)))).filter(|d| fits && *d < SAME_RAY_M)
        };
        if let Some(p) = self.known.iter_mut().find(|p| off(p.head).is_some()) {
            p.face = p.face.or(Some(side_of(p.head, eye)));
            return;
        }
        let z = depth.map_or(by_box, |z| z + HEAD_DEPTH);
        let (head, measured) = (at(z), depth.is_some());
        // Two sizes alone place one head twice, a metre apart along its two rays: where the rays cross is where it is.
        let crossed = |s: &Spot| (!s.measured && !measured).then(|| crossing(s.seen, (eye, ray, by_box))).flatten();
        let near = |s: &Spot| off(s.head).or_else(|| Some(flat(s.head, head)).filter(|d| *d < SAME_RAY_M)).or_else(|| crossed(s).map(|(_, gap)| gap));
        let found = self.spots.iter().enumerate().filter_map(|(i, s)| near(s).map(|d| (i, d))).min_by(|a, b| a.1.total_cmp(&b.1));
        let ground = head[1] - HEAD_ABOVE_GROUND;
        match found.map(|(i, _)| &mut self.spots[i]) {
            Some(s) => {
                if let Some((at, _)) = crossed(s) {
                    (s.head, s.from, s.seen) = (at, z.min(s.from), if z < s.from { (eye, ray, by_box) } else { s.seen });
                } else if (measured, -z) >= (s.measured, -s.from) {
                    (s.head, s.from, s.measured, s.seen) = (head, z, measured, (eye, ray, by_box));
                }
                s.eyes.push(eye);
                s.confidence = s.confidence.max(confidence);
                s.sightings += 1;
            }
            None => self.spots.push(Spot { head, ground, from: z, seen: (eye, ray, by_box), eyes: vec![eye], confidence, measured, sightings: 1 }),
        }
    }

    /// Everyone there is reason to go to, within reach of `start` (anywhere when it is no number), each once: the known first.
    pub fn people(&self, start: V) -> Vec<Person> {
        let mut out = self.known.clone();
        let mut sure: Vec<&Spot> = self
            .spots
            .iter()
            .filter(|s| (s.sightings >= 2 && s.confidence >= SURE_CONFIDENCE) || (s.measured && s.confidence >= FACE_CONFIDENCE))
            .filter(|s| start[0].is_nan() || flat(s.head, start) <= CROWD_REACH_M)
            .collect();
        sure.sort_by(|a, b| a.from.total_cmp(&b.from));
        for s in sure {
            let n = s.eyes.len() as f32;
            let seen_from: V = std::array::from_fn(|k| s.eyes.iter().map(|e| e[k]).sum::<f32>() / n);
            let face = (flat(seen_from, s.head) > 0.2).then(|| side_of(s.head, seen_from));
            match out.iter_mut().find(|p| flat(p.head, s.head) < SAME_PERSON_M) {
                Some(p) => p.face = p.face.or(face),
                None => out.push(Person { head: s.head, ground: s.ground, face }),
            }
        }
        out.truncate(MOST_PEOPLE);
        out
    }
}

/// Where two sightings of one head cross, each a camera's place, a ray and how far the box's size put it: the middle of where the
/// rays pass closest, and how far apart they pass there. `None` when that is not near where either size says, or the rays part too
/// little to tell.
fn crossing(a: (V, V, f32), b: (V, V, f32)) -> Option<(V, f32)> {
    let ((p, u, by_a), (q, v, by_b)) = (a, b);
    let (uu, uv, vv, w) = (dot(u, u), dot(u, v), dot(v, v), sub(p, q));
    let denominator = uu * vv - uv * uv;
    if denominator < 0.03 * uu * vv {
        return None;
    }
    let (s, t) = ((uv * dot(v, w) - vv * dot(u, w)) / denominator, (uu * dot(v, w) - uv * dot(u, w)) / denominator);
    let fits = |z: f32, by: f32| z > by / SAME_SIZE && z < by * SAME_SIZE;
    let (x, y): (V, V) = (std::array::from_fn(|k| p[k] + u[k] * s), std::array::from_fn(|k| q[k] + v[k] * t));
    let gap = length(sub(x, y));
    (fits(s, by_a) && fits(t, by_b) && gap < SAME_CROSSING_M).then(|| (lerp(x, y, 0.5), gap))
}

/// Two rays of one head pass within this of each other, metres.
const SAME_CROSSING_M: f32 = 0.3;

/// The side of a head a place is on, degrees around it.
pub(super) fn side_of(head: V, from: V) -> f32 {
    (from[0] - head[0]).atan2(from[2] - head[2]).to_degrees()
}

/// The ground somebody found stands on: what depth measured under them. Until a frame has shown their feet that is their knees or their
/// lap, and the `known` ground of someone near, when it is lower and a person's height under them, is the better guess.
pub(super) fn floor_under(head: V, known: Option<f32>, seen: &Seen) -> f32 {
    let measured = seen.ground_under(head);
    let known = known.filter(|g| (ABOVE_GROUND_LEAST..=HEAD_ABOVE_GROUND + 0.5).contains(&(head[1] - g)));
    match (measured, known) {
        (Some(m), Some(w)) if head[1] - m < 1.2 => m.min(w),
        (Some(m), _) => m,
        (None, w) => w.unwrap_or(head[1] - HEAD_ABOVE_GROUND),
    }
}

/// Someone found as a body is one with a face found this close, sideways metres: a body's middle is not under its face.
const SAME_BODY_M: f32 = 0.8;
/// How far what a picture is aimed at may stand, metres.
const AIM_M: [f32; 2] = [0.5, 7.0];
/// What stands in the middle of the picture is somebody when it is this narrow, metres, with the place behind it this much farther...
const AIM_HALF_WIDTH_M: f32 = 0.9;
const AIM_BEHIND_M: f32 = 0.5;
/// ...and its top is between these over the ground, metres: a person sitting down to a tall avatar with its ears.
const AIM_TALL_M: [f32; 2] = [0.7, 2.8];

/// What the picture was aimed at, when it stands there as a person does: in the middle of the first frame, apart from what is behind
/// it, narrow, and as tall as people are. Depth says all of that, and needs no light and no face.
pub fn aimed_at(start: Pose, seen: &Seen) -> Option<Person> {
    let [right, up, forward] = axes(&start);
    let eye = place(&start);
    let ray = |x: f32, y: f32| -> V { std::array::from_fn(|k| forward[k] + right[k] * x + up[k] * y) };
    // The nearest thing about the middle, a little to each side and under it (the strip hides what is above).
    let mut middle: Vec<(f32, f32)> = Vec::new();
    for x in [-0.08, -0.04, 0.0, 0.04, 0.08] {
        for y in [0.05, -0.02, -0.1] {
            if let Some(z) = seen.along(eye, ray(x, y)) {
                middle.push((z, x));
            }
        }
    }
    if middle.len() < 6 {
        return None;
    }
    middle.sort_by(|a, b| a.0.total_cmp(&b.0));
    let z = middle[middle.len() / 4].0;
    if !(AIM_M[0]..=AIM_M[1]).contains(&z) {
        return None;
    }
    let its = |s: f32| (s - z).abs() < AIM_BEHIND_M;
    // Nothing of it, nor anything as near, a body's width to each side. Sky and nothing read are not in the way.
    let open = |side: f32| [0.02, -0.06].iter().all(|&y| seen.along(eye, ray(side * AIM_HALF_WIDTH_M / z, y)).is_none_or(|s| s > z + AIM_BEHIND_M));
    if !open(-1.0) || !open(1.0) {
        return None;
    }
    let of_it: Vec<f32> = middle.iter().filter(|m| its(m.0)).map(|m| m.1).collect();
    let x = of_it.iter().sum::<f32>() / of_it.len() as f32;
    // Up it to its top, past what the strip hides.
    let mut top = None;
    for i in 0..60 {
        let y = -0.1 + i as f32 * 0.01;
        if [-0.05, 0.0, 0.05].iter().any(|dx| seen.along(eye, ray(x + dx, y)).is_some_and(its)) {
            top = Some(y);
        }
    }
    let at = |y: f32| -> V { std::array::from_fn(|k| eye[k] + ray(x, y)[k] * (z + 0.15)) };
    let crown = at(top?);
    let ground = seen.ground_under([crown[0], crown[1].max(eye[1]), crown[2]])?;
    // A head behind the strip or over the frame's edge: a person's usual height, when what shows is not lower.
    let tall = crown[1] - ground;
    let hidden = top? > 0.18;
    let tall = if hidden { tall.max(HEAD_ABOVE_GROUND + CROWN) } else { tall };
    (AIM_TALL_M[0]..=AIM_TALL_M[1]).contains(&tall).then(|| Person { head: [crown[0], ground + tall - CROWN, crown[2]], ground, face: None })
}
