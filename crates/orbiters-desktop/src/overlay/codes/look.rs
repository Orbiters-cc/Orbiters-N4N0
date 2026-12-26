//! The thread that looks for codes in the view ([`super`]): the middle of the left eye's picture twice a second; and when a link is
//! read there, both eyes' middles at one moment, to tell where in the room its code is.

use super::marks::{Look, Read, Spot};
use super::Shared;
use orbiters_core::locks::*;
use orbiters_qr::{Corners, Looks};
use orbiters_translate::geometry::{self, compose, EyeView, Mirror, M34};
use orbiters_translate::ocr::{Rgba, TextBox};
use orbiters_translate::place::{fit_plane, measure, on_plane, Pair, Placed, Plane};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// A look this often; while VRChat's frames are late, twice as rare.
pub(super) const EVERY: Duration = Duration::from_millis(500);
/// A code read again is placed again this long after it was: a step nearer makes its place surer.
const PLACED_FOR: Duration = Duration::from_secs(3);
/// How much of the eye's picture is read, each way: what the person looks at, not its rim.
const PART: f32 = 0.55;
/// A code told less square than this, or farther than this, is not marked: the eyes do not tell its place surely.
const UNEVEN: f32 = 1.35;
const FURTHEST_M: f32 = 25.0;

/// The part of each eye read (x, y, width, height), the same for both looks so that their buffers are kept. The left's middle is what
/// both eyes see in the middle; the right's reaches further in, for what is near.
pub(super) fn areas(views: &[EyeView; 2]) -> [[u32; 4]; 2] {
    let both = orbiters_translate::pipeline::world_read_areas(views, None);
    let part = |k: usize, [x, y, w, h]: [u32; 4]| {
        let size = views[k].size;
        let (cut_x, cut_y) = ((0.7 - PART) / 2.0 * size[0], (0.7 - PART) / 2.0 * size[1]);
        [x + cut_x as u32, y + cut_y as u32, w.saturating_sub(2 * cut_x as u32).max(1), h.saturating_sub(2 * cut_y as u32).max(1)]
    };
    [part(0, both[0]), part(1, both[1])]
}

/// The links of the codes in a picture and their corners in it: looked at whole, then closer where one was glimpsed; the middle of the
/// picture at every other look (`closer`), where a code too small for the whole of it may be.
pub(super) fn links_in(picture: &Rgba, closer: bool) -> Vec<(String, Corners)> {
    let frame = orbiters_qr::Pixels { width: picture.width as usize, height: picture.height as usize, stride: picture.width as usize * 4, data: picture.pixels, bgra: false };
    let mut looks = Looks::every();
    let mut reading = looks.read(&looks.copy(&frame));
    if reading.codes.is_empty() && (closer || matches!(looks.next_look(), orbiters_qr::Look::Closer(_))) {
        reading = looks.read(&looks.copy(&frame));
    }
    // Only what a press would open gets a mark.
    let links = reading.codes.iter().zip(reading.at);
    links.filter_map(|(text, at)| Some((orbiters_n4n0_core::qr::web_link(text).ok()?, at?))).collect()
}

/// Where the codes read in the left picture of `pair` are in the room, `up`: the head's up. `None` for one the eyes do not tell surely.
/// Each by itself: two posters side by side need not hang on one wall.
pub(super) fn spots(pair: &Pair, codes: &[Corners], up: geometry::V3) -> Vec<Option<Spot>> {
    let from = pair.from[0].map(|v| v as f32);
    codes.iter().map(|at| placed(pair, at.map(|p| [p[0] + from[0], p[1] + from[1]])).map(|p| Spot::of(&p, up))).collect()
}

/// How a flat square with these four corners in an eye's picture is turned, as that picture alone tells (where its sides close in on each
/// other), and as far away as the points measured on it (`depths`) say, together. The two eyes' depths alone, four points a few
/// centimetres apart, turned a poster at two metres by up to 28 degrees (the made-up room, batch 1237).
fn seen_square(view: &EyeView, corners: &Corners, depths: &[geometry::V3]) -> Option<Plane> {
    use geometry::{add, cross, dot, norm, normalized, ray_plane, scale, sub};
    let eye = geometry::origin(&view.eye);
    let [a, b, c, d] = corners.map(|at| view.ray(at).1);
    // Its corners lie along the four rays, and a + c = b + d: the last three's distances for the first's of 1.
    let whole = dot(b, cross(d, c));
    if whole.abs() < 1e-9 {
        return None;
    }
    let far = [dot(a, cross(d, c)) / whole, -dot(b, cross(d, a)) / whole, dot(b, cross(a, c)) / whole];
    if !far.iter().all(|f| (0.2..5.0).contains(f)) {
        return None;
    }
    let (b, d) = (scale(b, far[0]), scale(d, far[2]));
    let normal = normalized(cross(sub(d, a), sub(b, a)));
    let normal = if dot(normal, a) > 0.0 { scale(normal, -1.0) } else { normal };
    let times: Vec<f32> = depths.iter().filter_map(|p| {
        let away = sub(*p, eye);
        Some(norm(away) / ray_plane([0.0; 3], normalized(away), a, normal)?)
    }).filter(|t| t.is_finite() && *t > 0.0).collect();
    (!times.is_empty()).then(|| Plane { point: add(eye, scale(a, times.iter().sum::<f32>() / times.len() as f32)), normal })
}

/// A code with these corners in the left eye (from its top left, clockwise): turned as its square is seen, else as its two sides' depths tell,
/// across and down.
fn placed(pair: &Pair, [tl, tr, br, bl]: Corners) -> Option<Placed> {
    let upright = TextBox { corners: [tl, tr, br, bl], score: 1.0, vertical: false };
    let sideways = TextBox { corners: [tr, br, bl, tl], score: 1.0, vertical: false };
    let (across, down) = (measure(pair, &upright).halves, measure(pair, &sideways).halves);
    let on = |plane: Option<Plane>| {
        let plane = plane?;
        // A code is square: anything else is a plane told wrong.
        on_plane(&pair.views[0], &upright, &plane, true).filter(|p| p.distance < FURTHEST_M && (1.0 / UNEVEN..UNEVEN).contains(&(p.width / p.height.max(1e-4))))
    };
    let both: Vec<_> = across.into_iter().chain(down).flatten().collect();
    let fit = |points: &[geometry::V3]| fit_plane(points, geometry::origin(&pair.views[0].eye));
    // Failing the square and the four depths, one pair of them, its other way facing the eye.
    on(seen_square(&pair.views[0], &upright.corners, &both)).or_else(|| on(fit(&both))).or_else(|| on(fit(&across?))).or_else(|| on(fit(&down?)))
}

/// The eyes' views with the head at `head`.
pub(super) fn views(head: &M34, eyes: &([M34; 2], [[f32; 4]; 2]), sizes: [[u32; 2]; 2]) -> [EyeView; 2] {
    std::array::from_fn(|k| EyeView { eye: compose(head, &eyes.0[k]), mirror: Mirror::whole_eye(eyes.1[k]), size: sizes[k].map(|v| v as f32) })
}

#[cfg(windows)]
pub(super) fn run(shared: &Mutex<Shared>, stop: &AtomicBool, from: (Option<orbiters_openvr::compositor::MirrorSource>, Option<u32>)) {
    use crate::overlay::vr_log;
    use orbiters_openvr::mirror::{EyePicture, EyeReader};
    crate::controller::social::lower_priority();
    let Some(source) = from.0 else { return vr_log::line("codes in view: SteamVR gives no picture of the headset's view") }; // i18n: not shown (a log's line)
    let reader = match EyeReader::new(from.1) {
        Ok(reader) => reader,
        Err(e) => return vr_log::line(&format!("codes in view: the headset's view cannot be read: {e}")), // i18n: not shown (a log's line)
    };
    let mut pictures: [EyePicture; 2] = Default::default();
    let mut sizes: Option<[[u32; 2]; 2]> = None;
    let mut last: Option<Instant> = None;
    let mut placed: Vec<(String, Instant)> = Vec::new();
    let mut epoch = 0;
    let (mut count, mut spent, mut failed) = (0u32, Duration::ZERO, 0u32);
    let mut said = Instant::now();
    while !stop.load(Ordering::Relaxed) {
        let (rest, busy, now_epoch, eyes, head) = {
            let s = shared.locked();
            (s.rest, s.busy, s.epoch, s.eyes, s.heads.back().copied())
        };
        let (Some(eyes), Some((_, head, _)), false) = (eyes, head, rest) else {
            std::thread::sleep(Duration::from_millis(100));
            continue;
        };
        if now_epoch != epoch {
            epoch = now_epoch;
            placed.clear();
        }
        let every = if busy { EVERY * 2 } else { EVERY };
        if let Some(wait) = last.and_then(|at| every.checked_sub(at.elapsed())).filter(|w| !w.is_zero()) {
            std::thread::sleep(wait.min(Duration::from_millis(100)));
            continue;
        }
        last = Some(Instant::now());
        let began = Instant::now();
        let looked = (|| -> Result<Option<Look>, String> {
            let sizes = match sizes {
                Some(sizes) => sizes,
                None => {
                    // A corner of each, for how large the whole is.
                    reader.read_pair_into(source, [Some([0, 0, 16, 16]); 2], &mut pictures)?;
                    *sizes.insert(pictures.each_ref().map(|p| p.whole))
                }
            };
            let parts = areas(&views(&head, &eyes, sizes));
            let left = reader.read_part(source, orbiters_openvr::compositor::Eye::Left, Some(parts[0]))?;
            let picture = Rgba { width: left.width, height: left.height, pixels: &left.rgba };
            let links = links_in(&picture, count % 2 == 1);
            let mut look = Look { view: views(&head, &eyes, sizes)[0], area: parts[0], read: links.iter().map(|(url, _)| Read { url: url.clone(), spot: None }).collect() };
            placed.retain(|(_, at)| at.elapsed() < PLACED_FOR);
            if links.iter().all(|(url, _)| placed.iter().any(|(p, _)| p == url)) {
                return Ok(Some(look));
            }
            // One that has no place yet (or whose place is a while old): both eyes, at one moment, with the head SteamVR drew them for.
            let at = Instant::now();
            let timing = source.frame_timing();
            let frame = reader.read_pair_into(source, parts.map(Some), &mut pictures)?;
            let taken = at.checked_sub(crate::overlay::translate::EYE_AGE).unwrap_or(at);
            let Some((anchored, standing)) = head_near(&shared.locked(), epoch, taken) else { return Ok(None) };
            let head = match frame.and_then(|id| timing.filter(|t| t.frame_index == id && t.hmd_pose.pose_is_valid)) {
                Some(t) => crate::overlay::translate::render_head(anchored, standing, crate::overlay::translate::m34(&t.hmd_pose.device_to_absolute)),
                None => anchored,
            };
            let views = views(&head, &eyes, sizes);
            let pair = Pair { pictures: pictures.each_ref().map(|p| Rgba { width: p.width, height: p.height, pixels: &p.rgba }), from: pictures.each_ref().map(|p| p.from), views };
            let links = links_in(&pair.pictures[0], count % 2 == 1);
            let corners: Vec<Corners> = links.iter().map(|(_, at)| *at).collect();
            let spots = spots(&pair, &corners, geometry::axis(&head, 1));
            for ((url, _), spot) in links.into_iter().zip(spots) {
                if spot.is_some() {
                    placed.push((url.clone(), Instant::now()));
                }
                match look.read.iter_mut().find(|r| r.url == url) {
                    Some(read) => read.spot = spot,
                    None => look.read.push(Read { url, spot }),
                }
            }
            look.view = pair.views[0];
            Ok(Some(look))
        })();
        count += 1;
        spent += began.elapsed();
        match looked {
            Ok(Some(look)) => {
                failed = 0;
                let mut s = shared.locked();
                if s.epoch == epoch && s.looks.len() < 4 {
                    s.looks.push((epoch, began, look));
                }
            }
            Ok(None) => {}
            Err(e) => {
                failed += 1;
                sizes = None;
                if failed == 1 {
                    vr_log::line(&format!("codes in view: a look failed: {e}")); // i18n: not shown (a log's line)
                }
                std::thread::sleep(Duration::from_secs(if failed > 5 { 10 } else { 1 }));
            }
        }
        if said.elapsed() >= Duration::from_secs(60) {
            vr_log::line(&format!("codes in view: {count} looks in {:.0} s, {:.0} ms each", said.elapsed().as_secs_f32(), spent.as_secs_f32() * 1000.0 / count.max(1) as f32)); // i18n: not shown (a log's line)
            (count, spent, said) = (0, Duration::ZERO, Instant::now());
        }
    }
}

/// The head at `at` (anchor space, standing space): the recorded pose nearest in time, in the world `epoch`.
fn head_near(s: &Shared, epoch: u64, at: Instant) -> Option<(M34, M34)> {
    let apart = |t: Instant| if t > at { t - at } else { at - t };
    s.heads.iter().filter(|_| s.epoch == epoch).min_by_key(|(t, ..)| apart(*t)).map(|(_, anchored, standing)| (*anchored, *standing))
}

#[cfg(not(windows))]
pub(super) fn run(_shared: &Mutex<Shared>, _stop: &AtomicBool, _from: ()) {}

#[cfg(test)]
mod tests;
