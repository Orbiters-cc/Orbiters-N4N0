//! The measure on real eye pictures of VRChat's camera panel (the sandbox's, `testdata_camera/sandbox`) with our markers drawn into them as the
//! compositor would, through the eye's own projection; and on the same pictures blurred, JPEG-compressed, noisy and at half resolution.

use super::*;
use std::path::Path;

fn identity() -> Matrix34 {
    Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]] }
}

/// The sandbox's eyes as the camera tests have them: 1620 x 1800, the Quest Pro's projection, 64 mm apart, the head at the origin.
const WHOLE: [f32; 2] = [1620.0, 1800.0];
fn mirrors() -> [Mirror; 2] {
    [Mirror::whole_eye([-1.376, 0.839, -1.376, 0.9]), Mirror::whole_eye([-0.839, 1.376, -1.376, 0.9])]
}
fn eyes() -> [Matrix34; 2] {
    let mut e = [identity(); 2];
    e[0].m[0][3] = -0.032;
    e[1].m[0][3] = 0.032;
    e
}

struct Crop {
    rgba: Vec<u8>,
    width: usize,
    height: usize,
    from: [f32; 2],
}

/// The kept crop of the eye picture, set in a band of dark world `PAD` px wide: the kept crops end just past VRChat's panel, where our
/// markers (outside its corners) would be cut off.
const PAD: usize = 160;
fn crop(name: &str, from: [f32; 2]) -> Crop {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex, OnceLock};
    // Decode each immutable sandbox PNG once across all 115 tests instead of re-reading and re-decoding from disk.
    static PNG_CACHE: OnceLock<Mutex<HashMap<String, (Arc<Vec<u8>>, usize, usize)>>> = OnceLock::new();
    let cache = PNG_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let (raw, w, h) = {
        let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(hit) = guard.get(name) {
            (hit.0.clone(), hit.1, hit.2)
        } else {
            let image = image::open(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/overlay/orbit/testdata_camera/sandbox").join(name)).expect("the picture").to_rgba8();
            let (w, h) = (image.width() as usize, image.height() as usize);
            let raw = Arc::new(image.into_raw());
            guard.insert(name.to_string(), (raw.clone(), w, h));
            (raw, w, h)
        }
    };
    let (width, height) = (w + 2 * PAD, h + 2 * PAD);
    let mut rgba = vec![0u8; width * height * 4];
    for p in rgba.chunks_exact_mut(4) {
        p.copy_from_slice(&[38u8, 40, 46, 255]);
    }
    for y in 0..h {
        let at = ((y + PAD) * width + PAD) * 4;
        rgba[at..at + w * 4].copy_from_slice(&raw[y * w * 4..(y + 1) * w * 4]);
    }
    Crop { rgba, width, height, from: [from[0] - PAD as f32, from[1] - PAD as f32] }
}

/// Our markers drawn on `c` as the compositor lays an overlay on the plane `frame` (at `unit`), seen by `eye`: each pixel's ray meets the plane,
/// 4 x 4 samples a pixel.
fn draw_markers(c: &mut Crop, eye: &Matrix34, mirror: &Mirror, frame: &Matrix34, unit: f32) {
    draw_on_panel(c, eye, mirror, frame, unit, &MARKERS, marker_colour);
}

/// N4N0's marks as the avatar's kit draws them into VRChat's camera picture, shown on the panel's screen (`frame`, `unit`): where
/// [`mark_units`] says, the contracts' colours.
fn draw_marks(c: &mut Crop, eye: &Matrix34, mirror: &Mirror, frame: &Matrix34, unit: f32) {
    let ring = marks::RING * PICTURE_UNITS[1];
    draw_on_panel(c, eye, mirror, frame, unit, &mark_units(), |d| {
        if d <= MARK_INNER_UNITS {
            Some(marks::INNER_SRGB)
        } else if d <= ring {
            Some(marks::RING_SRGB)
        } else {
            None
        }
    });
}

fn draw_on_panel(c: &mut Crop, eye: &Matrix34, mirror: &Mirror, frame: &Matrix34, unit: f32, centres: &[[f32; 2]], colour_at: impl Fn(f32) -> Option<[u8; 3]>) {
    let back = undone(frame);
    let o = col(eye, 3);
    let r = rot(eye);
    let n = col(frame, 2);
    let numer = dot(sub(col(frame, 3), o), n);
    for m in centres {
        let Some(q) = project(eye, mirror, WHOLE, on_panel(frame, unit, *m)) else { continue };
        let reach = 60.0;
        let y0 = (q[1] - reach - c.from[1]).max(0.0) as usize;
        let y1 = ((q[1] + reach - c.from[1]).max(0.0) as usize).min(c.height);
        let x0 = (q[0] - reach - c.from[0]).max(0.0) as usize;
        let x1 = ((q[0] + reach - c.from[0]).max(0.0) as usize).min(c.width);
        for y in y0..y1 {
            let py_base = c.from[1] + y as f32;
            let row = y * c.width;
            for x in x0..x1 {
                let px_base = c.from[0] + x as f32;
                let mut sum0 = 0f32;
                let mut sum1 = 0f32;
                let mut sum2 = 0f32;
                let mut covered = 0.0f32;
                for sy in 0..4 {
                    let v = (py_base + (sy as f32 + 0.5) / 4.0) / WHOLE[1];
                    for sx in 0..4 {
                        let u_norm = (px_base + (sx as f32 + 0.5) / 4.0) / WHOLE[0];
                        let t = mirror.tangent(u_norm, v);
                        let dx = t[0];
                        let dy = -t[1];
                        let dir = [
                            r[0][0] * dx + r[0][1] * dy - r[0][2],
                            r[1][0] * dx + r[1][1] * dy - r[1][2],
                            r[2][0] * dx + r[2][1] * dy - r[2][2],
                        ];
                        let s = numer / (dir[0] * n[0] + dir[1] * n[1] + dir[2] * n[2]);
                        let hit = [o[0] + dir[0] * s, o[1] + dir[1] * s, o[2] + dir[2] * s];
                        let local = point(&back, hit);
                        let du = local[0] / unit - m[0];
                        let dv = -local[1] / unit - m[1];
                        if let Some(colour) = colour_at(du.hypot(dv)) {
                            sum0 += colour[0] as f32;
                            sum1 += colour[1] as f32;
                            sum2 += colour[2] as f32;
                            covered += 1.0;
                        }
                    }
                }
                if covered > 0.0 {
                    let i = (row + x) * 4;
                    let rest = 16.0 - covered;
                    c.rgba[i] = ((sum0 + c.rgba[i] as f32 * rest) * 0.0625).round() as u8;
                    c.rgba[i + 1] = ((sum1 + c.rgba[i + 1] as f32 * rest) * 0.0625).round() as u8;
                    c.rgba[i + 2] = ((sum2 + c.rgba[i + 2] as f32 * rest) * 0.0625).round() as u8;
                }
            }
        }
    }
}

fn blurred(c: &Crop, sigma: f32) -> Crop {
    let r = (sigma * 3.0).ceil() as i32;
    // The same weights and the same division by their total, after the sums, as before: the blurred pictures stay
    // byte for byte those the tests were written against (only the loops changed, for speed).
    let kernel: Vec<f32> = (-r..=r).map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp()).collect();
    let total: f32 = kernel.iter().sum();
    let w_usize = c.width;
    let h_usize = c.height;
    let w_max = w_usize as i32 - 1;
    let h_max = h_usize as i32 - 1;
    let mut mid = c.rgba.clone();
    // Horizontal pass: process all 3 RGB channels per kernel tap instead of repeating the kernel loop 3x.
    for y in 0..h_usize {
        let row = y * w_usize;
        for x in 0..w_usize as i32 {
            let (mut s0, mut s1, mut s2) = (0.0f32, 0.0f32, 0.0f32);
            for (k, &wt) in kernel.iter().enumerate() {
                let sx = (x + k as i32 - r).clamp(0, w_max) as usize;
                let idx = (row + sx) * 4;
                s0 += wt * c.rgba[idx] as f32;
                s1 += wt * c.rgba[idx + 1] as f32;
                s2 += wt * c.rgba[idx + 2] as f32;
            }
            let out_idx = (row + x as usize) * 4;
            mid[out_idx] = (s0 / total).round() as u8;
            mid[out_idx + 1] = (s1 / total).round() as u8;
            mid[out_idx + 2] = (s2 / total).round() as u8;
        }
    }
    let mut out = mid.clone();
    // Vertical pass.
    for y in 0..h_usize as i32 {
        let out_row = y as usize * w_usize;
        for x in 0..w_usize {
            let (mut s0, mut s1, mut s2) = (0.0f32, 0.0f32, 0.0f32);
            for (k, &wt) in kernel.iter().enumerate() {
                let sy = (y + k as i32 - r).clamp(0, h_max) as usize;
                let idx = (sy * w_usize + x) * 4;
                s0 += wt * mid[idx] as f32;
                s1 += wt * mid[idx + 1] as f32;
                s2 += wt * mid[idx + 2] as f32;
            }
            let out_idx = (out_row + x) * 4;
            out[out_idx] = (s0 / total).round() as u8;
            out[out_idx + 1] = (s1 / total).round() as u8;
            out[out_idx + 2] = (s2 / total).round() as u8;
        }
    }
    Crop { rgba: out, width: c.width, height: c.height, from: c.from }
}

fn jpeg(c: &Crop, quality: u8) -> Crop {
    let rgb: Vec<u8> = c.rgba.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
    let mut bytes = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, quality).encode(&rgb, c.width as u32, c.height as u32, image::ExtendedColorType::Rgb8).unwrap();
    let back = image::load_from_memory(&bytes).unwrap().to_rgba8();
    Crop { rgba: back.into_raw(), width: c.width, height: c.height, from: c.from }
}

fn noisy(c: &Crop, amplitude: f32) -> Crop {
    let mut state = 0x2545_f491_u32;
    let mut rgba = c.rgba.clone();
    for (i, v) in rgba.iter_mut().enumerate() {
        if i % 4 == 3 {
            continue;
        }
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        let n = (state as f32 / u32::MAX as f32 - 0.5) * 2.0 * amplitude;
        *v = (*v as f32 + n).clamp(0.0, 255.0) as u8;
    }
    Crop { rgba, width: c.width, height: c.height, from: c.from }
}

/// The picture at half its resolution and back: a headset's eye with half the pixels a degree.
fn halved_and_back(c: &Crop) -> Crop {
    let small = image::imageops::resize(&image::RgbaImage::from_raw(c.width as u32, c.height as u32, c.rgba.clone()).unwrap(), c.width as u32 / 2, c.height as u32 / 2, image::imageops::FilterType::Triangle);
    let back = image::imageops::resize(&small, c.width as u32, c.height as u32, image::imageops::FilterType::Triangle);
    Crop { rgba: back.into_raw(), width: c.width, height: c.height, from: c.from }
}

fn found(c: &Crop) -> Option<Found> {
    camera_track::find(&c.rgba, c.width, c.height, c.width * 4).map(|f| f.shifted(c.from))
}

fn markers_on(c: &Crop, eye: &Matrix34, mirror: &Mirror, room: &[[f32; 3]; 4]) -> [Option<[f32; 2]>; 4] {
    let predicted = room.map(|p| project(eye, mirror, WHOLE, p).unwrap());
    let (radius, search) = marker_sizes(&predicted, 0.0, eye, [0.0; 3]);
    predicted.map(|q| find_marker(&c.rgba, c.width, c.height, c.from, q, search, radius).map(|m| m.at))
}

/// The sandbox pairs whose panel both eyes measure (`camera_track`'s own stereo test), with where each crop lies in its eye.
const PAIRS: [(&str, [[f32; 2]; 2]); 4] = [
    ("camera-open-wheel", [[650., 650.], [180., 650.]]),
    ("camera-grab-move", [[650., 650.], [180., 650.]]),
    ("camera-stream-baseline", [[650., 650.], [180., 650.]]),
    ("close-held", [[700., 800.], [150., 800.]]),
];

/// The panel's pose by both eyes on the untouched pictures, with the true eyes: the truth the measure is held to.
fn truth(name: &str, origins: [[f32; 2]; 2]) -> (Matrix34, f32) {
    let l = found(&crop(&format!("{name}-left.png"), origins[0])).unwrap();
    let r = found(&crop(&format!("{name}-right.png"), origins[1])).unwrap();
    let (frame, unit, _) = camera_track::stereo_pose(&l, &r, [WHOLE; 2], mirrors(), eyes(), &identity()).expect("the truth");
    (frame, unit)
}

/// Where we believed the panel was: the truth moved by centimetres and turned by degrees (the drift a press removes).
fn believed(truth: &Matrix34) -> Matrix34 {
    let off = with_rot(exp([2f32.to_radians(), -4f32.to_radians(), 3f32.to_radians()]), [0.03, -0.022, 0.012]);
    then(truth, &off)
}

/// The eyes SteamVR says now: the eyes the pictures were made with turned 1.5° and moved 3 mm (the picture is ~40 ms old, the head turning).
fn read_eyes() -> [Matrix34; 2] {
    let late = with_rot(exp([0.6f32.to_radians(), 1.3f32.to_radians(), -0.4f32.to_radians()]), [0.002, -0.001, 0.002]);
    eyes().map(|e| then(&late, &e))
}

#[derive(Default, Debug)]
struct Scores {
    worst_m: f32,
    worst_deg: f32,
    worst_uncorrected_m: f32,
    /// The pairs not measured, and why (a press then goes on with the next pictures).
    missed: Vec<String>,
}

/// Every pair, `degrade`d, measured from the eyes SteamVR would say: the panel against the truth.
fn run(degrade: impl Fn(&Crop) -> Crop) -> Scores {
    let mut scores = Scores::default();
    for (name, origins) in PAIRS {
        let (truth, unit) = truth(name, origins);
        let copy = believed(&truth);
        let room = markers_in_room(&copy, unit);
        let mut shots = Vec::new();
        for (k, side) in ["left", "right"].into_iter().enumerate() {
            let mut c = crop(&format!("{name}-{side}.png"), origins[k]);
            draw_markers(&mut c, &eyes()[k], &mirrors()[k], &copy, unit);
            let c = degrade(&c);
            let read = read_eyes()[k];
            let markers = markers_on(&c, &read, &mirrors()[k], &room);
            assert!(markers.iter().all(Option::is_some), "{name} {side}: every marker found: {markers:?}");
            shots.push(EyeShot { size: WHOLE, mirror: mirrors()[k], eye: read, markers, panel: found(&c), marks: [None; MARKS], frame: Some(0) });
        }
        let m = match measure(&shots[0], Some(&shots[1]), &room, eyes(), width_m(unit)) {
            Ok(m) => m,
            Err(e) => {
                eprintln!("{name}: not measured: {e}");
                scores.missed.push(format!("{name}: {e}"));
                continue;
            }
        };
        let (by, deg) = (apart_m(&m.frame, &truth), turned_deg(&m.frame, &truth));
        // The same pictures without the markers' correction: the eyes as SteamVR said them.
        let l = shots[0].panel.unwrap();
        let r = shots[1].panel.unwrap();
        let rel = [identity(), then(&undone(&shots[0].eye), &shots[1].eye)];
        let uncorrected = camera_track::stereo_pose(&l, &r, [WHOLE; 2], mirrors(), rel, &shots[0].eye).map(|(f, ..)| apart_m(&f, &truth)).unwrap_or(f32::INFINITY);
        eprintln!("{name}: {:.1} mm, {:.2}°, stereo {}, markers {:.2} px, eye off {:.2}° | without the markers {:.1} mm", by * 1000.0, deg, m.stereo, m.marker_rms_px, m.eye_off_deg, uncorrected * 1000.0);
        scores.worst_m = scores.worst_m.max(by);
        scores.worst_deg = scores.worst_deg.max(deg);
        scores.worst_uncorrected_m = scores.worst_uncorrected_m.max(uncorrected);
    }
    scores
}

#[test]
fn a_marker_is_found_to_a_fraction_of_a_pixel_on_a_real_eye_picture() {
    let (name, origins) = PAIRS[0];
    let (truth, unit) = truth(name, origins);
    let copy = believed(&truth);
    let mut c = crop(&format!("{name}-left.png"), origins[0]);
    draw_markers(&mut c, &eyes()[0], &mirrors()[0], &copy, unit);
    let room = markers_in_room(&copy, unit);
    for (k, p) in room.iter().enumerate() {
        let q = project(&eyes()[0], &mirrors()[0], WHOLE, *p).unwrap();
        // Looked for from 30 px off, as from a late head.
        let m = find_marker(&c.rgba, c.width, c.height, c.from, [q[0] + 22.0, q[1] - 20.0], 60.0, 8.0).unwrap_or_else(|| panic!("marker {k}"));
        assert!((m.at[0] - q[0]).hypot(m.at[1] - q[1]) < 0.35, "marker {k}: {:?} against {q:?}", m.at);
    }
    // Nothing on the untouched picture: VRChat's panel, its glow and the world are never taken for one.
    for (name, origins) in PAIRS {
        for (k, side) in ["left", "right"].into_iter().enumerate() {
            let c = crop(&format!("{name}-{side}.png"), origins[k]);
            let centre = [c.from[0] + c.width as f32 / 2.0, c.from[1] + c.height as f32 / 2.0];
            assert_eq!(find_marker(&c.rgba, c.width, c.height, c.from, centre, 2000.0, 8.0), None, "{name} {side}");
        }
    }
}

#[test]
fn the_markers_put_the_eye_back_where_the_picture_was_made() {
    let (name, origins) = PAIRS[1];
    let (truth, unit) = truth(name, origins);
    let room = markers_in_room(&truth, unit);
    let mut c = crop(&format!("{name}-left.png"), origins[0]);
    draw_markers(&mut c, &eyes()[0], &mirrors()[0], &truth, unit);
    // A head that only turned since the picture: the eye comes back exactly.
    let turned = then(&with_rot(exp([0.6f32.to_radians(), 1.3f32.to_radians(), -0.4f32.to_radians()]), [0.0; 3]), &eyes()[0]);
    let markers = markers_on(&c, &turned, &mirrors()[0], &room);
    let shot = EyeShot { size: WHOLE, mirror: mirrors()[0], eye: turned, markers, panel: None, marks: [None; MARKS], frame: Some(0) };
    let (eye, rms, off) = corrected_eye(&shot, &room).unwrap();
    assert!(turned_deg(&eye, &eyes()[0]) < 0.05, "turned {}° from the picture's eye", turned_deg(&eye, &eyes()[0]));
    assert!(rms < 0.5 && (1.0..2.0).contains(&off), "rms {rms} px, off {off}°");
    // One that also moved 3 mm: a turn alone stands in for the move (3 mm at half a metre is ~0.35°), the markers land where they were seen.
    let read = read_eyes()[0];
    let markers = markers_on(&c, &read, &mirrors()[0], &room);
    let shot = EyeShot { size: WHOLE, mirror: mirrors()[0], eye: read, markers, panel: None, marks: [None; MARKS], frame: Some(0) };
    let (eye, rms, _) = corrected_eye(&shot, &room).unwrap();
    assert!(turned_deg(&eye, &eyes()[0]) < 0.45, "turned {}° from the picture's eye", turned_deg(&eye, &eyes()[0]));
    assert!(rms < 1.5, "rms {rms} px");
}

/// The measure itself: centimetres and degrees off, the eyes SteamVR says late by 1.5°, the panel found within millimetres. Without the
/// markers the same pictures put it several millimetres to centimetres off.
#[test]
fn a_press_measures_vrchat_s_panel_on_real_pictures() {
    let clean = run(|c| Crop { rgba: c.rgba.clone(), width: c.width, height: c.height, from: c.from });
    eprintln!("clean: {clean:?}");
    assert!(clean.missed.is_empty(), "{clean:?}");
    assert!(clean.worst_m < 0.003 && clean.worst_deg < 0.5, "{clean:?}");
    assert!(clean.worst_uncorrected_m > 0.008, "the eye's lateness alone moves it: {clean:?}");
}

#[test]
fn a_press_measures_it_on_degraded_pictures_too() {
    for (what, scores) in [
        ("blur 1.2 px", run(|c| blurred(c, 1.2))),
        ("JPEG 45", run(|c| jpeg(c, 45))),
        ("noise ±12", run(|c| noisy(c, 12.0))),
        ("half resolution", run(halved_and_back)),
    ] {
        eprintln!("{what}: {scores:?}");
        // VRChat's panel itself may not be found on a degraded picture (`camera_track`'s detector): that pair is not measured, never wrong.
        assert!(scores.missed.len() <= 1, "{what}: {scores:?}");
        assert!(scores.worst_m < 0.005 && scores.worst_deg < 1.5, "{what}: {scores:?}");
    }
}

fn plane() -> Matrix34 {
    with_rot(exp([0.1, 0.3, 0.05]), [0.1, 1.2, -0.4])
}

fn measured_at(frame: Matrix34, head: Matrix34) -> Measured {
    Measured { exposure: None, frame, unit: 0.3 / 410.0, head, stereo: true, marker_rms_px: 0.3, eye_off_deg: 1.0, method: Method::Marks, frame_time_s: None, frame_index: None, generation: 0, odd: true }
}

#[test]
fn a_press_on_a_lying_camera_puts_it_where_three_pictures_agree() {
    let t0 = Instant::now();
    let mut r = Reposition::default();
    r.press(t0, plane(), 0.3 / 410.0, None, true, true);
    assert_eq!(r.shown(t0), Shown::Measuring);
    assert!(r.frozen().is_some());
    let truth = then(&plane(), &with_rot(exp([0.0, 0.02, 0.0]), [0.02, 0.01, 0.0]));
    for (k, jitter) in [0.0005f32, -0.0008, 0.0003].into_iter().enumerate() {
        assert_eq!(r.decide(t0 + Duration::from_millis(40 * k as u64)), None);
        let mut f = truth;
        f.m[0][3] += jitter;
        r.measured(&measured_at(f, identity())).unwrap();
    }
    let Some(Outcome::Put { held: None, panel, pictures: 3, .. }) = r.decide(t0 + Duration::from_millis(130)) else { panic!("put") };
    assert!(apart_m(&panel, &truth) < 0.001 && turned_deg(&panel, &truth) < 0.05);
    assert!(!r.is_measuring());
    r.done(t0 + Duration::from_millis(131), 0.022, 1.1, Method::Outline);
    assert_eq!(r.shown(t0 + Duration::from_millis(200)), Shown::Done { by_mm: 22, deg_tenths: 11, by: Method::Outline, fade: 0 });
    assert_eq!(r.shown(t0 + Duration::from_millis(131) + SAID_FOR), Shown::Idle);
}

#[test]
fn a_misread_picture_is_outvoted_and_too_few_say_look_at_the_camera() {
    let t0 = Instant::now();
    let mut r = Reposition::default();
    r.press(t0, plane(), 0.3 / 410.0, None, true, false);
    let truth = plane();
    let mut wrong = truth;
    wrong.m[1][3] += 0.05;
    for f in [truth, wrong, truth, truth] {
        r.measured(&measured_at(f, identity())).unwrap();
    }
    let Some(Outcome::Put { panel, pictures: 3, .. }) = r.decide(t0 + Duration::from_millis(150)) else { panic!("put") };
    assert!(apart_m(&panel, &truth) < 1e-4);
    // Only one picture measured it before the time was up: nothing moves, and the line says why.
    r.press(t0, plane(), 0.3 / 410.0, None, true, false);
    r.measured(&measured_at(truth, identity())).unwrap();
    assert_eq!(r.decide(t0 + Duration::from_millis(500)), None);
    assert_eq!(r.decide(t0 + MEASURE_AT_MOST), Some(Outcome::Missed(Missed::NotFound)));
    assert_eq!(r.shown(t0 + MEASURE_AT_MOST), Shown::Missed(Missed::NotFound));
    // Out of view: said at once, nothing measured.
    r.press(t0, plane(), 0.3 / 410.0, None, false, false);
    assert!(!r.is_measuring());
    assert_eq!(r.shown(t0), Shown::Missed(Missed::NotInView));
}

#[test]
fn a_held_camera_is_measured_in_the_hand_at_the_picture_s_moment_and_never_while_it_moves() {
    let t0 = Instant::now();
    let mut r = Reposition::default();
    let hand = with_rot(exp([0.2, -0.1, 0.0]), [0.2, 1.1, -0.3]);
    let in_hand = with_rot(exp([0.0, 0.1, 0.0]), [0.0, 0.05, -0.12]);
    r.press(t0, then(&hand, &in_hand), 0.3 / 410.0, Some(1), true, false);
    // The head turns 1° every 10 ms; the hand is still: a picture of 40 ms ago is dated by its head and measured in the hand then.
    for k in 0..30 {
        let head = with_rot(exp([0.0, (k as f32).to_radians(), 0.0]), [0.0, 1.6, 0.0]);
        r.turn(t0 + Duration::from_millis(10 * k), Some(head), [None, Some(hand)], Some(1), None, Duration::ZERO);
    }
    let picture_head = with_rot(exp([0.0, 25f32.to_radians(), 0.0]), [0.0, 1.6, 0.0]);
    for _ in 0..3 {
        r.measured(&measured_at(then(&hand, &in_hand), picture_head)).unwrap();
    }
    let Some(Outcome::Put { held: Some(1), panel, .. }) = r.decide(t0 + Duration::from_millis(300)) else { panic!("put") };
    assert!(apart_m(&panel, &in_hand) < 1e-4 && turned_deg(&panel, &in_hand) < 0.01);
    // The hand moving 1 cm a turn: every picture is left aside, and the line says to hold it still.
    let mut r = Reposition::default();
    r.press(t0, then(&hand, &in_hand), 0.3 / 410.0, Some(0), true, false);
    for k in 0..30 {
        let mut moving = hand;
        moving.m[0][3] += 0.01 * k as f32;
        r.turn(t0 + Duration::from_millis(10 * k), Some(identity()), [Some(moving), None], Some(0), None, Duration::ZERO);
    }
    assert!(r.measured(&measured_at(hand, identity())).is_err());
    assert_eq!(r.decide(t0 + MEASURE_AT_MOST), Some(Outcome::Missed(Missed::Moving)));
}

#[test]
fn the_ease_starts_where_the_tools_were_and_ends_on_the_panel() {
    let after = plane();
    let before = then(&after, &with_rot(exp([0.0, 0.1, 0.05]), [0.03, -0.01, 0.004]));
    let delta = then(&undone(&after), &before);
    assert!(apart_m(&eased(&after, &delta, 1.0), &before) < 1e-5 && turned_deg(&eased(&after, &delta, 1.0), &before) < 0.01);
    assert!(apart_m(&eased(&after, &delta, 0.0), &after) < 1e-6);
    let half = eased(&after, &delta, 0.5);
    assert!((apart_m(&half, &after) - apart_m(&before, &after) / 2.0).abs() < 0.003);
}

#[test]
fn the_pattern_is_in_view_only_with_room_round_it() {
    let mirror = mirrors()[0];
    let near = with_rot(exp([0.0, 0.0, 0.0]), [-0.03, -0.1, -0.4]);
    let unit = 0.3 / 410.0;
    assert!(pattern_in_view(&eyes()[0], &mirror, WHOLE, &markers_in_room(&near, unit)).is_some());
    let aside = with_rot(exp([0.0, 0.0, 0.0]), [0.45, -0.1, -0.4]);
    assert!(pattern_in_view(&eyes()[0], &mirror, WHOLE, &markers_in_room(&aside, unit)).is_none());
    let behind = with_rot(exp([0.0, 0.0, 0.0]), [0.0, 0.0, 0.4]);
    assert!(pattern_in_view(&eyes()[0], &mirror, WHOLE, &markers_in_room(&behind, unit)).is_none());
}

// ---- N4N0's marks: the avatar's pattern on the camera's own picture ------------------------------------------------------------------------

/// The screen dimmer and warmer than the picture the kit drew: VRChat's panel and the world's post-processing between the two.
fn dimmed(c: &Crop) -> Crop {
    let mut rgba = c.rgba.clone();
    for p in rgba.chunks_exact_mut(4) {
        p[0] = (p[0] as f32 * 0.82 + 6.0).min(255.0) as u8;
        p[1] = (p[1] as f32 * 0.74 + 6.0).min(255.0) as u8;
        p[2] = (p[2] as f32 * 0.70 + 6.0).min(255.0) as u8;
    }
    Crop { rgba, width: c.width, height: c.height, from: c.from }
}

/// A drift the keeper takes out: millimetres and a degree.
fn drifted(truth: &Matrix34) -> Matrix34 {
    then(truth, &with_rot(exp([0.4f32.to_radians(), -0.8f32.to_radians(), 0.5f32.to_radians()]), [0.007, -0.004, 0.003]))
}

fn untouched(c: &Crop) -> Crop {
    Crop { rgba: c.rgba.clone(), width: c.width, height: c.height, from: c.from }
}

/// [`shot_in`] on a crop, `k` its eye.
fn shot_on(c: &Crop, k: usize, eye: Matrix34, markers: Option<&[[f32; 3]; 4]>, believed: Option<(Matrix34, f32)>) -> EyeShot {
    let part = Part { rgba: &c.rgba, width: c.width, height: c.height, from: c.from, size: WHOLE };
    // Both eyes of one compositor frame, as the reader's pairs are when it says so.
    EyeShot { frame: Some(0), ..shot_in(part, mirrors()[k], eye, markers, believed, || found(c)) }
}

/// Every pair with N4N0's marks on the panel's screen, `degrade`d. `press`: our markers also drawn at the believed place and the eyes SteamVR says
/// late (a press); else the marks alone, the eyes those the pictures were drawn with (the keeper, `FrameTiming`'s). The panel against the truth.
fn run_marks(press: bool, degrade: &dyn Fn(&Crop) -> Crop) -> (Scores, Vec<Method>) {
    run_marks_shifted(press, degrade, [0.0, 0.0])
}

/// `run_marks` with the panel slid `shift` metres along its own width and height: the same scene, its marks on other pixels.
fn run_marks_shifted(press: bool, degrade: &dyn Fn(&Crop) -> Crop, shift: [f32; 2]) -> (Scores, Vec<Method>) {
    let mut scores = Scores::default();
    let mut methods = Vec::new();
    for (name, origins) in PAIRS {
        let (truth, unit) = truth(name, origins);
        let truth = then(&truth, &with_rot(exp([0.0, 0.0, 0.0]), [shift[0], shift[1], 0.0]));
        let copy = if press { believed(&truth) } else { drifted(&truth) };
        let room = markers_in_room(&copy, unit);
        let mut shots = Vec::new();
        for (k, side) in ["left", "right"].into_iter().enumerate() {
            let mut c = crop(&format!("{name}-{side}.png"), origins[k]);
            draw_marks(&mut c, &eyes()[k], &mirrors()[k], &truth, unit);
            if press {
                draw_markers(&mut c, &eyes()[k], &mirrors()[k], &copy, unit);
            }
            let c = degrade(&c);
            let read = if press { read_eyes()[k] } else { eyes()[k] };
            shots.push(shot_on(&c, k, read, press.then_some(&room), Some((copy, unit))));
        }
        if !shots[0].marks.iter().all(Option::is_some) {
            scores.missed.push(format!("{name}: marks on the left eye {:?}", shots[0].marks));
            continue;
        }
        let m = match measure_with(&shots[0], Some(&shots[1]), press.then_some(&room[..]), eyes(), width_m(unit), Some((copy, unit))) {
            Ok(m) => m,
            Err(e) => {
                scores.missed.push(format!("{name}: {e}"));
                continue;
            }
        };
        let (by, deg) = (apart_m(&m.frame, &truth), turned_deg(&m.frame, &truth));
        eprintln!("{name} (marks, {}): {:.2} mm, {:.2}°, stereo {}, {:?}, width {:.1} mm against {:.1}", if press { "press" } else { "kept" }, by * 1000.0, deg, m.stereo, m.method, width_m(m.unit) * 1000.0, width_m(unit) * 1000.0);
        methods.push(m.method);
        scores.worst_m = scores.worst_m.max(by);
        scores.worst_deg = scores.worst_deg.max(deg);
    }
    (scores, methods)
}

#[test]
fn n4n0_s_marks_put_the_panel_within_a_millimetre_or_two_on_real_pictures() {
    // Both first (each said), then held to: a press (eyes corrected by our markers) and the keeper (SteamVR's eyes of the frame).
    let runs = [true, false].map(|press| (press, run_marks(press, &untouched)));
    for (press, (scores, methods)) in &runs {
        eprintln!("press {press}: {scores:?}");
        assert!(scores.missed.is_empty(), "{scores:?}");
        assert!(methods.iter().all(|m| *m == Method::Marks), "{methods:?}");
    }
    let (press, keep) = (&runs[0].1 .0, &runs[1].1 .0);
    // 3.5 mm until round 7, 3.72 mm since the display layout (`DISPLAY_ASPECT`): it draws the marks 0.8% of the panel's height closer
    // together, 1-2 px, so on other pixels of these real pictures. That alone moves the press path's worst by more: the same scene slid 0 to
    // 0.8 mm in the panel's plane (`marks_error_against_the_pixels_they_land_on`, 15 placements) gives 2.51-3.72 mm (kept: 0.17-0.87 mm), and
    // the unslid scene is the worst of the 15. 3.5 mm was one sample of that band, never a margin; 4 mm bounds the band.
    assert!(press.worst_m < 0.004 && press.worst_deg < 1.2, "press: {press:?}");
    assert!(keep.worst_m < 0.002 && keep.worst_deg < 0.6, "kept: {keep:?}");
}

/// Round 8 (the press bound): how far the worst pair moves when nothing changes but the pixels the marks land on. The panel slid 0 to
/// 0.8 mm in its own plane (about 0 to 2 px on these eyes): every slide measured (no miss), each within the bounds the unslid test holds
/// (measured 2.51-3.72 mm press, 0.17-0.87 mm kept). Ignored: 200 s.
#[test]
#[ignore]
fn the_marks_bounds_hold_wherever_they_land_on_the_pixels() {
    for dx in [0.0f32, 0.0002, 0.0004, 0.0006, 0.0008] {
        for dy in [0.0f32, 0.0003, 0.0006] {
            for press in [true, false] {
                let (s, _) = run_marks_shifted(press, &untouched, [dx, dy]);
                println!("PHASE {} dx {:.1} dy {:.1} worst {:.2} mm {:.2} deg missed {}", if press { "press" } else { "kept" }, dx * 1000.0, dy * 1000.0, s.worst_m * 1000.0, s.worst_deg, s.missed.len());
                assert!(s.missed.is_empty(), "{s:?}");
                let (m, deg) = if press { (0.004, 1.2) } else { (0.002, 0.6) };
                assert!(s.worst_m < m && s.worst_deg < deg, "{s:?}");
            }
        }
    }
}

/// Virtual Desktop's compression, a soft screen, a dim warm screen, half the pixels: still the marks, still within millimetres.
#[test]
fn n4n0_s_marks_hold_on_degraded_pictures() {
    let cases: [(&str, Box<dyn Fn(&Crop) -> Crop>); 5] = [
        ("JPEG 45", Box::new(|c: &Crop| jpeg(c, 45))),
        ("JPEG 25", Box::new(|c: &Crop| jpeg(c, 25))),
        ("blur 1.2 px", Box::new(|c: &Crop| blurred(c, 1.2))),
        ("dimmed and noisy", Box::new(|c: &Crop| noisy(&dimmed(c), 10.0))),
        ("half resolution, JPEG 45", Box::new(|c: &Crop| jpeg(&halved_and_back(c), 45))),
    ];
    for (what, degrade) in cases {
        for press in [true, false] {
            let (scores, methods) = run_marks(press, &*degrade);
            eprintln!("{what}, press {press}: {scores:?}");
            assert!(scores.missed.is_empty(), "{what}, press {press}: {scores:?}");
            assert!(methods.iter().all(|m| *m == Method::Marks), "{what}: {methods:?}");
            assert!(scores.worst_m < 0.005 && scores.worst_deg < 1.5, "{what}, press {press}: {scores:?}");
        }
    }
}

#[test]
fn our_markers_are_never_taken_for_n4n0_s_marks_and_without_the_marks_nothing_is_measured() {
    let (name, origins) = PAIRS[0];
    let (truth, unit) = truth(name, origins);
    let copy = believed(&truth);
    let room = markers_in_room(&copy, unit);
    let shots: Vec<EyeShot> = ["left", "right"]
        .into_iter()
        .enumerate()
        .map(|(k, side)| {
            let mut c = crop(&format!("{name}-{side}.png"), origins[k]);
            draw_markers(&mut c, &eyes()[k], &mirrors()[k], &copy, unit);
            shot_on(&c, k, read_eyes()[k], Some(&room), Some((copy, unit)))
        })
        .collect();
    // Our markers' green-in-magenta is never taken for N4N0's magenta-in-green.
    assert!(shots.iter().all(|s| s.marks.iter().all(Option::is_none)), "{:?}", shots.iter().map(|s| s.marks).collect::<Vec<_>>());
    let m = measure_with(&shots[0], Some(&shots[1]), Some(&room), eyes(), width_m(unit), Some((copy, unit))).unwrap();
    assert_eq!(m.method, Method::Outline);
    assert!(apart_m(&m.frame, &truth) < 0.003);
    let shots: Vec<EyeShot> = ["left", "right"]
        .into_iter()
        .enumerate()
        .map(|(k, side)| shot_on(&crop(&format!("{name}-{side}.png"), origins[k]), k, eyes()[k], None, Some((drifted(&truth), unit))))
        .collect();
    assert!(shots[0].panel.is_none(), "the outline is not looked for without our markers");
    assert!(measure_with(&shots[0], Some(&shots[1]), None, eyes(), width_m(unit), Some((drifted(&truth), unit))).is_err());
}

/// The panel believed farther from its marks than the search reaches: nothing, or the truth, never a wrong pose.
#[test]
fn marks_far_from_where_the_panel_was_believed_never_give_a_wrong_pose() {
    let (name, origins) = PAIRS[2];
    let (truth, unit) = truth(name, origins);
    for by in [0.05f32, 0.09, 0.16] {
        let far = then(&truth, &with_rot(exp([0.0, 0.0, 0.0]), [by, 0.0, 0.0]));
        let shots: Vec<EyeShot> = ["left", "right"]
            .into_iter()
            .enumerate()
            .map(|(k, side)| {
                let mut c = crop(&format!("{name}-{side}.png"), origins[k]);
                draw_marks(&mut c, &eyes()[k], &mirrors()[k], &truth, unit);
                shot_on(&c, k, eyes()[k], None, Some((far, unit)))
            })
            .collect();
        if let Ok(m) = measure_with(&shots[0], Some(&shots[1]), None, eyes(), width_m(unit), Some((far, unit))) {
            assert!(apart_m(&m.frame, &truth) < 0.003, "believed {by} m off: a wrong pose, {:.1} mm off", apart_m(&m.frame, &truth) * 1000.0);
        }
    }
}

fn marked_at(frame: Matrix34, head: Matrix34) -> Measured {
    Measured { method: Method::Marks, ..measured_at(frame, head) }
}

/// Only N4N0's marks put the tools: VRChat's outline, however well it agrees, never does (0.36 s an eye and too rarely agreeing on the owner's
/// computer, 2026-12-05); an avatar without the marks says what to do at once.
#[test]
fn a_press_is_put_by_n4n0_s_marks_only() {
    let t0 = Instant::now();
    let mut r = Reposition::default();
    r.press(t0, plane(), 0.3 / 410.0, None, true, false);
    assert!(r.wants_marks());
    let by_outline = then(&plane(), &with_rot(exp([0.0, 0.0, 0.0]), [0.002, 0.0, 0.0]));
    for _ in 0..4 {
        r.measured(&Measured { method: Method::Outline, ..measured_at(by_outline, identity()) }).unwrap();
    }
    assert_eq!(r.decide(t0 + Duration::from_millis(100)), None);
    let by_marks = then(&plane(), &with_rot(exp([0.0, 0.0, 0.0]), [0.0005, 0.0, 0.0]));
    for _ in 0..3 {
        r.measured(&marked_at(by_marks, identity())).unwrap();
    }
    let Some(Outcome::Put { panel, by: Method::Marks, .. }) = r.decide(t0 + Duration::from_millis(150)) else { panic!("put by the marks") };
    assert!(apart_m(&panel, &by_marks) < 1e-5);
    // The outline alone, to the end: nothing put.
    r.press(t0, plane(), 0.3 / 410.0, None, true, false);
    for _ in 0..4 {
        r.measured(&Measured { method: Method::Outline, ..measured_at(by_outline, identity()) }).unwrap();
    }
    assert_eq!(r.decide(t0 + MEASURE_AT_MOST), Some(Outcome::Missed(Missed::NotFound)));
    // An avatar without the marks: said at once, nothing measured, nothing asked of the avatar.
    r.no_marks(t0);
    assert!(!r.is_measuring() && !r.wants_marks());
    assert_eq!(r.shown(t0), Shown::Missed(Missed::NoMarks));
    assert_eq!(r.shown(t0 + SAID_FOR), Shown::Idle);
}

/// The orchestrator, 2026-12-07: a press before VRChat said whether the avatar has the marks measures, and VRChat's answer during it is
/// acted on inside its own deadline: "none" ends it at once with "Update N4N0"; "yes" or still nothing lets it measure on. A burst keeps
/// its course.
#[test]
fn a_press_before_vrchat_said_acts_on_its_answer_within_the_deadline() {
    let t0 = Instant::now();
    let ms = |v: u64| t0 + Duration::from_millis(v);
    let mut r = Reposition::default();
    r.press(t0, plane(), 0.3 / 410.0, None, true, true);
    assert!(!r.marks_answered(ms(100), None) && r.is_measuring(), "still unknown: measures");
    assert!(!r.marks_answered(ms(200), Some(true)) && r.is_measuring(), "the marks: measures");
    assert!(ms(300) < t0 + MEASURE_AT_MOST);
    assert!(r.marks_answered(ms(300), Some(false)), "no marks: ended");
    assert!(!r.is_measuring() && !r.wants_marks());
    assert_eq!(r.shown(ms(300)), Shown::Missed(Missed::NoMarks));
    assert_eq!(r.decide(ms(400)), None, "nothing put, nothing to decide");
    // A burst (camera-follow's) is not the person's press: its caller reads its result.
    let mut r = Reposition::default();
    r.burst(t0, plane(), 0.3 / 410.0, None, true).unwrap();
    assert!(!r.marks_answered(ms(100), Some(false)) && r.is_measuring());
}

/// Unknown capability with empty pictures reports what was seen. An unread picture gives no such evidence.
#[test]
fn a_press_that_saw_no_mark_while_vrchat_was_silent_names_the_missing_marks() {
    let read = |n: u32, marks_any: u32| Looks { n, marks_any, markers_all: n, panel_seen: n, marks_most: if marks_any > 0 { 3 } else { 0 } };
    assert_eq!(missed_said(Missed::NotFound, None, None, &read(1, 0)), Missed::NoMarksSeen);
    assert_eq!(missed_said(Missed::NotFound, None, None, &read(4, 0)), Missed::NoMarksSeen);
    assert_eq!(missed_said(Missed::NotFound, Some(true), None, &read(4, 0)), Missed::NoMarksSeen);
    assert_eq!(missed_said(Missed::NotFound, None, None, &read(4, 1)), Missed::NotFound, "some marks seen: the present caption");
    assert_eq!(missed_said(Missed::NotFound, None, None, &read(0, 0)), Missed::NotFound, "no picture read: no evidence of missing marks");
    assert_eq!(missed_said(Missed::Moving, None, None, &read(4, 4)), Missed::Moving);
    assert_eq!(missed_said(Missed::NotInView, None, None, &read(0, 0)), Missed::NotInView);
    // Known cases keep their own words: Local User off, and the marks said yet none drawn.
    assert_eq!(missed_said(Missed::NotFound, Some(false), None, &read(4, 0)), Missed::LocalHidden);
    assert_eq!(missed_said(Missed::NotFound, Some(true), Some(true), &read(4, 0)), Missed::NotDrawn);
    assert_eq!(missed_said(Missed::NotFound, Some(true), Some(true), &read(4, 2)), Missed::NotFound);
}

#[test]
fn the_keeper_moves_the_copy_only_when_agreeing_measures_say_it_is_off_by_more_than_a_hair() {
    let t0 = Instant::now();
    let mut r = Reposition::default();
    let mut keeper = Keeper::default();
    let copy = plane();
    // Noise of half a millimetre round the copy: confirmed, never moved (no jitter).
    for (k, jitter) in [0.0004f32, -0.0005, 0.0003, -0.0002, 0.0005].into_iter().enumerate() {
        let mut f = copy;
        f.m[1][3] += jitter;
        let at = t0 + Duration::from_millis(100 * k as u64);
        r.kept_measure(&mut keeper, at, &marked_at(f, identity()), None).unwrap();
        assert_eq!(keeper.decide(&r, at, &copy, 0.3 / 410.0, None), None);
    }
    assert!(matches!(keeper.confirmed, Some((_, Method::Marks))));
    // The copy drifted 4 mm from the panel: two measures say so, not yet; three do, it moves, once.
    let panel = then(&copy, &with_rot(exp([0.0, 0.0, 0.0]), [0.004, 0.0, 0.0]));
    let t1 = t0 + KEEP_WINDOW + Duration::from_millis(600);
    for k in 0..2 {
        r.kept_measure(&mut keeper, t1 + Duration::from_millis(100 * k), &marked_at(panel, identity()), None).unwrap();
    }
    assert_eq!(keeper.decide(&r, t1 + Duration::from_millis(150), &copy, 0.3 / 410.0, None), None);
    r.kept_measure(&mut keeper, t1 + Duration::from_millis(200), &marked_at(panel, identity()), None).unwrap();
    let Some((to, _, Method::Marks, true, None)) = keeper.decide(&r, t1 + Duration::from_millis(200), &copy, 0.3 / 410.0, None) else { panic!("moved") };
    assert!(apart_m(&to, &panel) < 1e-5);
    assert_eq!(keeper.puts, 0, "counted once put, not when asked");
    keeper.applied();
    assert_eq!(keeper.puts, 1);
    assert_eq!(keeper.decide(&r, t1 + Duration::from_millis(210), &to, 0.3 / 410.0, None), None);
    // Measures in another hand than the copy's now (it changed hands) never count.
    for k in 0..4 {
        keeper.add(t1 + Duration::from_millis(300 + 10 * k), Some(0), Sample { panel, unit: 0.3 / 410.0, method: Method::Marks, stereo: true, at: t1, hand: None, room: panel, hands: [None; 2], frame_index: None, odd: true, way_up: "the fifth mark", moments: (t1, t1) });
    }
    assert_eq!(keeper.decide(&r, t1 + Duration::from_millis(400), &copy, 0.3 / 410.0, None), None);
}

/// What one look costs past the read: finding (markers, marks, outline) and solving, on every pair, in a press and kept. Run in release
/// (`cargo test --release -- --ignored what_a_look_costs`); a debug build is 10 to 30 times slower.
#[test]
#[ignore]
fn what_a_look_costs() {
    let mut found_ms = Vec::new();
    let mut solved_ms = Vec::new();
    for press in [true, false] {
        for (name, origins) in PAIRS {
            let (truth, unit) = truth(name, origins);
            let copy = if press { believed(&truth) } else { drifted(&truth) };
            let room = markers_in_room(&copy, unit);
            let crops: Vec<Crop> = (0..2)
                .map(|k| {
                    let mut c = crop(&format!("{name}-{}.png", ["left", "right"][k]), origins[k]);
                    draw_marks(&mut c, &eyes()[k], &mirrors()[k], &truth, unit);
                    if press {
                        draw_markers(&mut c, &eyes()[k], &mirrors()[k], &copy, unit);
                    }
                    c
                })
                .collect();
            for _ in 0..5 {
                let began = Instant::now();
                let shots: Vec<EyeShot> = (0..2).map(|k| shot_on(&crops[k], k, if press { read_eyes()[k] } else { eyes()[k] }, press.then_some(&room), Some((copy, unit)))).collect();
                let found = began.elapsed();
                let _ = measure_with(&shots[0], Some(&shots[1]), press.then_some(&room[..]), eyes(), width_m(unit), Some((copy, unit)));
                found_ms.push(found.as_secs_f32() * 1000.0);
                solved_ms.push((began.elapsed() - found).as_secs_f32() * 1000.0);
            }
            eprintln!("{name} ({}): {}x{} + {}x{} px", if press { "press" } else { "kept" }, crops[0].width, crops[0].height, crops[1].width, crops[1].height);
        }
    }
    let worst = |v: &[f32]| v.iter().cloned().fold(0.0f32, f32::max);
    let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len() as f32;
    eprintln!("a look: found in {:.1} ms on average ({:.1} at worst), solved in {:.2} ms ({:.2})", mean(&found_ms), worst(&found_ms), mean(&solved_ms), worst(&solved_ms));
    assert!(worst(&found_ms) + worst(&solved_ms) < 100.0);
}

#[test]
fn a_picture_is_dated_by_a_recent_head_never_by_an_older_one_pointing_the_same_way() {
    let t0 = Instant::now();
    let mut r = Reposition::default();
    let hand = with_rot(exp([0.2, -0.1, 0.0]), [0.2, 1.1, -0.3]);
    let in_hand = with_rot(exp([0.0, 0.1, 0.0]), [0.0, 0.05, -0.12]);
    r.press(t0, then(&hand, &in_hand), 0.3 / 410.0, Some(1), true, false);
    let at = |deg: f32| with_rot(exp([0.0, deg.to_radians(), 0.0]), [0.0, 1.6, 0.0]);
    // Early on the head looks 5° aside while the hand moves; then it turns away, and comes back to 5° with the hand still.
    let mut k = 0u64;
    let mut step = |r: &mut Reposition, deg: f32, hand: Matrix34| {
        r.turn(t0 + Duration::from_millis(20 * k), Some(at(deg)), [None, Some(hand)], Some(1), None, Duration::ZERO);
        k += 1;
    };
    for j in 0..10 {
        let mut moving = hand;
        moving.m[0][3] += 0.01 * j as f32;
        step(&mut r, 5.0, moving);
    }
    let away = (HEAD_MATCH_WITHIN.as_millis() as usize / 20) + 20;
    for _ in 0..away {
        step(&mut r, 30.0, hand);
    }
    for _ in 0..5 {
        step(&mut r, 5.0, hand);
    }
    // The picture's head is the recent 5°: measured in the still hand, not left aside by the old moving one.
    assert!(r.measured(&measured_at(then(&hand, &in_hand), at(5.0))).is_ok());
}

/// A mark half outside its search is none (its middle would be off by the half cut away); whole, it is found where it is.
#[test]
fn a_mark_cut_by_the_search_s_edge_is_not_taken() {
    let (w, h) = (200usize, 200usize);
    let mut rgba: Vec<u8> = std::iter::repeat([38u8, 40, 46, 255]).take(w * h).flatten().collect();
    for y in 0..h {
        for x in 0..w {
            let d = (x as f32 + 0.5 - 100.0).hypot(y as f32 + 0.5 - 100.0);
            let c = if d <= 8.0 { Some(marks::INNER_SRGB) } else if d <= 15.0 { Some(marks::RING_SRGB) } else { None };
            if let Some(c) = c {
                rgba[(y * w + x) * 4..(y * w + x) * 4 + 3].copy_from_slice(&c);
            }
        }
    }
    let whole = find_marker_of(Kind::N4n0, &rgba, w, h, [0.0, 0.0], [104.0, 97.0], 40.0, 8.0).expect("found whole");
    assert!((whole.at[0] - 100.0).abs() < 0.3 && (whole.at[1] - 100.0).abs() < 0.3, "{:?}", whole.at);
    // The search reaches 3 px into the disc: what it would see is a sliver, its middle 6 px off.
    assert!(find_marker_of(Kind::N4n0, &rgba, w, h, [0.0, 0.0], [135.0, 100.0], 40.0, 8.0).is_none());
    // The picture's own edge cuts it the same: the part read starts 4 px into the disc.
    let (from_x, part_w) = (96usize, w - 96);
    let part: Vec<u8> = (0..h).flat_map(|y| rgba[(y * w + from_x) * 4..(y * w + w) * 4].to_vec()).collect();
    assert!(find_marker_of(Kind::N4n0, &part, part_w, h, [from_x as f32, 0.0], [110.0, 100.0], 40.0, 8.0).is_none());
}

/// Where the panel was believed changes nothing of where its marks put it: drifts like the sandbox's (to about 5 cm and 6 degrees, the
/// search's reach) give the pose a drift of millimetres gives, or nothing; never one turned by the part of a mark the search cut away
/// (2026-12-06: 1 to 2.5 degrees off in the sandbox).
#[test]
fn where_the_panel_was_believed_never_turns_what_the_marks_say() {
    let drifts: [([f32; 3], [f32; 3]); 5] = [
        ([0.040, 0.0, 0.0], [0.0, 0.0, 6.0]),
        ([0.005, 0.035, 0.005], [5.0, 2.0, 1.0]),
        ([-0.020, -0.025, 0.015], [3.0, -5.0, 2.0]),
        ([0.030, -0.020, 0.012], [2.0, -4.0, 3.0]),
        ([-0.035, 0.005, 0.010], [2.0, 6.0, -3.0]),
    ];
    let mut worst = (0f32, 0f32);
    let mut measured = 0;
    for (name, origins) in &PAIRS[..3] {
        let (truth, unit) = truth(name, *origins);
        let crops: Vec<Crop> = (0..2)
            .map(|k| {
                let mut c = crop(&format!("{name}-{}.png", ["left", "right"][k]), origins[k]);
                draw_marks(&mut c, &eyes()[k], &mirrors()[k], &truth, unit);
                c
            })
            .collect();
        let at = |believed: Matrix34| {
            let shots: Vec<EyeShot> = (0..2).map(|k| shot_on(&crops[k], k, eyes()[k], None, Some((believed, unit)))).collect();
            measure_with(&shots[0], Some(&shots[1]), None, eyes(), width_m(unit), Some((believed, unit)))
        };
        let near = at(drifted(&truth)).expect("a drift of millimetres is measured").frame;
        for (by, deg) in drifts {
            let far = then(&truth, &with_rot(exp(deg.map(f32::to_radians)), by));
            if let Ok(m) = at(far) {
                measured += 1;
                let (mm, turned) = (apart_m(&m.frame, &near) * 1000.0, turned_deg(&m.frame, &near));
                eprintln!("{name}, believed {by:?} m {deg:?}°: {mm:.2} mm, {turned:.2}° from the near measure");
                worst = (worst.0.max(mm), worst.1.max(turned));
            } else {
                eprintln!("{name}, believed {by:?} m {deg:?}°: nothing");
            }
        }
    }
    assert!(worst.0 < 1.0 && worst.1 < 0.3, "worst {worst:?}");
    // Every one of them is within the search's reach: all are measured.
    assert_eq!(measured, 15);
}

/// The panel believed far from its marks (an opening's error, a take VRChat decided otherwise: 25 cm and 20°, or 22 cm and 30°): the whole
/// picture's marks say roughly where it is, and from there it is measured as from a drift of millimetres.
#[test]
fn marks_far_from_where_the_panel_was_believed_are_found_on_the_whole_picture() {
    let mut worst = (0f32, 0f32);
    for (name, origins) in &PAIRS[..3] {
        let (truth, unit) = truth(name, *origins);
        let crops: Vec<Crop> = (0..2)
            .map(|k| {
                let mut c = crop(&format!("{name}-{}.png", ["left", "right"][k]), origins[k]);
                draw_marks(&mut c, &eyes()[k], &mirrors()[k], &truth, unit);
                c
            })
            .collect();
        let measure = |believed: Matrix34| {
            let shots: Vec<EyeShot> = (0..2).map(|k| shot_on(&crops[k], k, eyes()[k], None, Some((believed, unit)))).collect();
            measure_with(&shots[0], Some(&shots[1]), None, eyes(), width_m(unit), Some((believed, unit)))
        };
        let near = measure(drifted(&truth)).expect("a drift of millimetres is measured").frame;
        for (by, deg) in [([0.25f32, 0.0, 0.0], [0.0f32, 20.0, 0.0]), ([-0.12, 0.18, 0.05], [10.0, -15.0, 25.0])] {
            let far = then(&truth, &with_rot(exp(deg.map(f32::to_radians)), by));
            assert!(measure(far).is_err(), "{name}: not found round where it was believed");
            let part = Part { rgba: &crops[0].rgba, width: crops[0].width, height: crops[0].height, from: crops[0].from, size: WHOLE };
            let blobs = markers_within(Kind::N4n0, part.rgba, part.width, part.height, part.from, [part.from[0] + part.width as f32 / 2.0, part.from[1] + part.height as f32 / 2.0], part.width.max(part.height) as f32, marks_predicted(&eyes()[0], &mirrors()[0], WHOLE, &truth, unit).unwrap().1);
            let coarse = coarse_by_marks(part, &mirrors()[0], &eyes()[0], (far, unit)).unwrap_or_else(|| panic!("{name}, believed {by:?} m {deg:?}° off: the marks not found on the whole picture ({} found: {:?})", blobs.len(), blobs.iter().map(|m| m.at).collect::<Vec<_>>()));
            let m = measure(coarse).expect("measured from where the marks roughly are");
            let (mm, turned) = (apart_m(&m.frame, &near) * 1000.0, turned_deg(&m.frame, &near));
            eprintln!("{name}, believed {by:?} m {deg:?}° off: coarse {:.0} mm off, then {mm:.2} mm, {turned:.2}° from the near measure", apart_m(&coarse, &truth) * 1000.0);
            worst = (worst.0.max(mm), worst.1.max(turned));
        }
    }
    assert!(worst.0 < 1.0 && worst.1 < 0.3, "worst {worst:?}");
}

/// SteamVR's clock time of a frame (`FrameTiming::system_time_s`) for our moment `ms` after `t0`: 1000 s behind ours.
fn sys(ms: f32) -> f64 {
    1000.0 + ms as f64 / 1000.0
}

/// Overlay turns every 11 ms up to `until_ms`, the head and hands as given, the holder, and SteamVR's newest frame `stale_ms` old at each.
fn turns(r: &mut Reposition, t0: Instant, until_ms: f32, head: impl Fn(f32) -> Matrix34, hands: impl Fn(f32) -> [Option<Matrix34>; 2], holder: impl Fn(f32) -> Option<usize>, stale_ms: f32) {
    let mut ms = 0.0f32;
    while ms <= until_ms {
        r.turn(t0 + Duration::from_micros((ms * 1000.0) as u64), Some(head(ms)), hands(ms), holder(ms), Some(sys(ms - stale_ms)), Duration::ZERO);
        ms += 11.0;
    }
}

/// Astra 2026-12-06: no carrying hand is still. A camera carried at 1 m/s, the wrist turning 300°/s, is measured in the hand as it was at each
/// picture's frame time, between the overlay's turns: the panel in the hand to a millimetre.
#[test]
fn a_carried_camera_is_measured_in_the_hand_at_its_picture_s_frame_time() {
    let t0 = Instant::now();
    let mut r = Reposition::default();
    r.dated_exactly = true;
    let in_hand = with_rot(exp([0.0, 0.1, 0.0]), [0.0, 0.05, -0.12]);
    let hand_at = |ms: f32| with_rot(exp([0.0, (300.0 * ms / 1000.0f32).to_radians(), 0.1]), [0.2 + ms / 1000.0, 1.1, -0.3 + 0.2 * ms / 1000.0]);
    let head = with_rot(exp([0.0, 0.0, 0.0]), [0.0, 1.6, 0.0]);
    r.press(t0, then(&hand_at(0.0), &in_hand), 0.3 / 410.0, Some(1), true, false);
    turns(&mut r, t0, 660.0, |_| head, |ms| [None, Some(hand_at(ms))], |_| Some(1), 0.0);
    for ms in [300.0f32, 333.0, 366.0] {
        let m = Measured { frame_time_s: Some(sys(ms)), frame_index: Some(ms as u32), ..measured_at(then(&hand_at(ms), &in_hand), head) };
        r.measured(&m).unwrap();
    }
    // As the app dates pictures now (up to 40 ms off at speed, round 8): never placed while carried this fast, "hold it still".
    let mut app = r.clone();
    app.dated_exactly = false;
    assert_eq!(app.decide(t0 + MEASURE_AT_MOST + Duration::from_millis(1)), Some(Outcome::Missed(Missed::Moving)));
    let Some(Outcome::Put { held: Some(1), panel, pictures: 3, stereo: 3, hand: Some(then_hand), burst: false, .. }) = r.decide(t0 + Duration::from_millis(400)) else { panic!("put") };
    assert!(apart_m(&panel, &in_hand) < 0.001 && turned_deg(&panel, &in_hand) < 0.2, "{} mm {}°", apart_m(&panel, &in_hand) * 1000.0, turned_deg(&panel, &in_hand));
    // The newest picture's hand, given to the ride with the measure.
    assert!(apart_m(&then_hand, &hand_at(366.0)) < 0.001);
}

/// The pictures' lag behind their frame's clock time (here 6 ms: the newest frame's time is read late) is learnt while the head turns, and
/// then dates the pictures of a still head while the hand moves.
#[test]
fn the_pictures_lag_is_learnt_while_the_head_turns() {
    let t0 = Instant::now();
    let mut r = Reposition::default();
    let head_at = |ms: f32| with_rot(exp([0.0, (60.0 * ms.min(500.0) / 1000.0f32).to_radians(), 0.0]), [0.0, 1.6, 0.0]);
    let lying = plane();
    // Lying, the head turning 60°/s for half a second: each picture's head dates it.
    r.press(t0, lying, 0.3 / 410.0, None, true, false);
    turns(&mut r, t0, 450.0, head_at, |_| [None, None], |_| None, 6.0);
    for ms in [200.0f32, 250.0, 300.0, 350.0, 400.0] {
        r.measured(&Measured { frame_time_s: Some(sys(ms)), ..measured_at(lying, head_at(ms)) }).unwrap();
    }
    assert!((r.lag_s() * 1000.0 + 6.0).abs() < 0.5, "lag {} ms", r.lag_s() * 1000.0);
    // Then held, the head still, the hand moving at 1 m/s: dated by the clock and the lag.
    let in_hand = with_rot(exp([0.0, 0.1, 0.0]), [0.0, 0.05, -0.12]);
    let hand_at = |ms: f32| with_rot(exp([0.0, 0.0, 0.0]), [0.2 + ms / 1000.0, 1.1, -0.3]);
    let mut r2 = r.clone();
    r2.dated_exactly = true;
    let t1 = t0 + Duration::from_millis(500);
    r2.press(t1, then(&hand_at(500.0), &in_hand), 0.3 / 410.0, Some(0), true, false);
    let mut ms = 506.0f32;
    while ms <= 900.0 {
        r2.turn(t0 + Duration::from_micros((ms * 1000.0) as u64), Some(head_at(ms)), [Some(hand_at(ms)), None], Some(0), Some(sys(ms - 6.0)), Duration::ZERO);
        ms += 11.0;
    }
    for ms in [700.0f32, 733.0, 766.0] {
        r2.measured(&Measured { frame_time_s: Some(sys(ms)), generation: r2.generation(), ..measured_at(then(&hand_at(ms), &in_hand), head_at(ms)) }).unwrap();
    }
    let Some(Outcome::Put { held: Some(0), panel, .. }) = r2.decide(t0 + Duration::from_millis(800)) else { panic!("put") };
    assert!(apart_m(&panel, &in_hand) < 0.001, "{} mm", apart_m(&panel, &in_hand) * 1000.0);
}

/// Astra 2026-12-06: a press begun lying, the camera taken before it ends, was written back to the room. The measure follows the camera into
/// the hand that takes it: what was measured lying is dropped, a picture from before the take is refused, and it is put in that hand.
#[test]
fn a_measure_follows_the_camera_into_the_hand_that_takes_it() {
    let t0 = Instant::now();
    let mut r = Reposition::default();
    r.dated_exactly = true;
    let head = with_rot(exp([0.0, 0.0, 0.0]), [0.0, 1.6, 0.0]);
    let lying = plane();
    let in_hand = then(&undone(&with_rot(exp([0.1, 0.0, 0.0]), [0.1, 1.2, -0.4])), &lying);
    let hand_at = |ms: f32| if ms < 200.0 { with_rot(exp([0.1, 0.0, 0.0]), [0.1, 1.2, -0.4]) } else { with_rot(exp([0.1, 0.0, 0.0]), [0.1 + (ms - 200.0) / 1000.0, 1.2, -0.4]) };
    r.press(t0, lying, 0.3 / 410.0, None, true, false);
    turns(&mut r, t0, 150.0, |_| head, |ms| [Some(hand_at(ms)), None], |_| None, 0.0);
    for ms in [60.0f32, 100.0] {
        r.measured(&Measured { frame_time_s: Some(sys(ms)), ..measured_at(lying, head) }).unwrap();
    }
    // Taken by the left hand at 154 ms, carried off from 200 ms (10 cm by 300 ms).
    let mut ms = 154.0f32;
    while ms <= 420.0 {
        r.turn(t0 + Duration::from_micros((ms * 1000.0) as u64), Some(head), [Some(hand_at(ms)), None], Some(0), Some(sys(ms)), Duration::ZERO);
        ms += 11.0;
    }
    assert_eq!(r.holder(), Some(0));
    assert!(r.measured(&Measured { frame_time_s: Some(sys(120.0)), ..measured_at(lying, head) }).is_err(), "a picture from before the take");
    assert_eq!(r.decide(t0 + Duration::from_millis(420)), None, "what was measured lying does not count");
    for ms in [260.0f32, 300.0, 340.0] {
        // Asked after the take: they carry its holding.
        r.measured(&Measured { frame_time_s: Some(sys(ms)), generation: r.generation(), ..measured_at(then(&hand_at(ms), &in_hand), head) }).unwrap();
    }
    let Some(Outcome::Put { held: Some(0), panel, .. }) = r.decide(t0 + Duration::from_millis(420)) else { panic!("put in the hand that took it") };
    assert!(apart_m(&panel, &in_hand) < 0.001);
}

/// `camera-follow`'s bursts: refused out of view, silent (the pill stays as it was), one at a time, their result marked as a burst's; a press
/// during one makes it the press.
#[test]
fn a_burst_measures_silently_once_at_a_time() {
    let t0 = Instant::now();
    let mut r = Reposition::default();
    assert_eq!(r.burst(t0, plane(), 0.3 / 410.0, None, false), Err(Missed::NotInView));
    assert_eq!(r.shown(t0), Shown::Idle);
    r.burst(t0, plane(), 0.3 / 410.0, None, true).unwrap();
    let n = r.number();
    assert!(r.is_burst() && r.wants_marks() && r.frozen().is_none());
    assert_eq!(r.shown(t0), Shown::Idle, "nothing said");
    r.burst(t0 + Duration::from_millis(30), plane(), 0.3 / 410.0, None, true).unwrap();
    assert_eq!(r.number(), n, "the one under way answers");
    for _ in 0..3 {
        r.measured(&marked_at(plane(), identity())).unwrap();
    }
    assert!(matches!(r.decide(t0 + Duration::from_millis(100)), Some(Outcome::Put { burst: true, .. })));
    assert_eq!(r.shown(t0 + Duration::from_millis(100)), Shown::Idle);
    // A burst that misses says nothing either.
    r.burst(t0, plane(), 0.3 / 410.0, None, true).unwrap();
    assert_eq!(r.decide(t0 + MEASURE_AT_MOST), Some(Outcome::Missed(Missed::NotFound)));
    assert_eq!(r.shown(t0 + MEASURE_AT_MOST), Shown::Idle);
    // Pressed during a burst: it is the press now.
    r.burst(t0, plane(), 0.3 / 410.0, None, true).unwrap();
    r.promote(t0 + Duration::from_millis(10));
    assert!(!r.is_burst());
    assert_eq!(r.shown(t0 + Duration::from_millis(10)), Shown::Measuring);
}

/// "Repositioned" stays about two seconds, its end fading, then the quiet pill.
#[test]
fn repositioned_fades_after_about_two_seconds() {
    let t0 = Instant::now();
    let mut r = Reposition::default();
    r.done(t0, 0.03, 1.0, Method::Marks);
    assert!(matches!(r.shown(t0 + Duration::from_millis(1000)), Shown::Done { fade: 0, .. }));
    assert!(matches!(r.shown(t0 + DONE_FOR - FADE_FOR / 4), Shown::Done { fade, .. } if fade > 0 && fade < FADE_STEPS));
    assert_eq!(r.shown(t0 + DONE_FOR), Shown::Idle);
}

/// A press waits for no still hand on an undated picture's either: the old rule stays only for pictures SteamVR gives no time for.
#[test]
fn between_two_poses_is_on_the_way() {
    let a = with_rot(exp([0.0, 0.0, 0.0]), [0.0, 0.0, 0.0]);
    let b = with_rot(exp([0.0, 1.0, 0.0]), [1.0, 0.0, 0.0]);
    let m = between(&a, &b, 0.25);
    assert!((m.m[0][3] - 0.25).abs() < 1e-6);
    assert!((turned_deg(&a, &m) - 0.25f32.to_degrees()).abs() < 0.01);
}

// ---- round 3: occlusion is the nominal case, and the marks say who carries the panel --------------------------------------------------------

/// A hand (skin, larger than a mark) over the marks `hidden` on the panel's screen, as the holding hand or one crossing the screen covers them.
fn hide_marks(c: &mut Crop, eye: &Matrix34, mirror: &Mirror, frame: &Matrix34, unit: f32, hidden: &[usize]) {
    let on = mark_units();
    let centres: Vec<[f32; 2]> = hidden.iter().map(|&k| on[k]).collect();
    draw_on_panel(c, eye, mirror, frame, unit, &centres, |d| (d <= 16.0).then_some([196, 150, 120]));
}

/// Both eyes' shots of a pair with N4N0's marks, those in `hidden[k]` covered on eye `k`, looked for round `believed`.
fn shots_hiding(name: &str, origins: [[f32; 2]; 2], truth: &Matrix34, unit: f32, hidden: [&[usize]; 2], believed: Matrix34) -> Vec<EyeShot> {
    (0..2)
        .map(|k| {
            let mut c = crop(&format!("{name}-{}.png", ["left", "right"][k]), origins[k]);
            draw_marks(&mut c, &eyes()[k], &mirrors()[k], truth, unit);
            hide_marks(&mut c, &eyes()[k], &mirrors()[k], truth, unit, hidden[k]);
            shot_on(&c, k, eyes()[k], None, Some((believed, unit)))
        })
        .collect()
}

/// Round 3, five marks since round 4: a hand holding the camera covers a mark, and a hand or a laser crossing it one or two more. Four on one
/// eye (at a width both eyes measured before), or three each seen by both eyes, measure the panel to millimetres from a drift; three on one
/// eye, 3 + 1 and 2 + 2 fit two poses (Astra 2026-12-06) and never measure; the corners alone only once the fifth told the way up.
#[test]
fn four_marks_on_an_eye_or_three_on_both_measure_the_panel_and_fewer_never() {
    let told = Known { width: true, way_up: true };
    let cases: [(&str, [&[usize]; 2], Known, bool); 10] = [
        ("all five, both eyes", [&[], &[]], Known::default(), true),
        ("bottom left hidden on both (the holding hand)", [&[3], &[3]], Known::default(), true),
        ("the fifth hidden on both, the way up not told", [&[4], &[4]], Known::default(), false),
        ("the fifth hidden on both, the way up told", [&[4], &[4]], told, true),
        ("bottom left and the fifth hidden on both, the way up told", [&[3, 4], &[3, 4]], told, true),
        ("four on the left alone, no width measured", [&[3], &[0, 1, 2, 3, 4]], Known::default(), false),
        ("four on the left alone, the width measured", [&[3], &[0, 1, 2, 3, 4]], told, true),
        ("three on the left alone", [&[3, 4], &[0, 1, 2, 3, 4]], told, false),
        ("3 + 1", [&[3, 4], &[1, 2, 3, 4]], told, false),
        ("2 + 2, different marks", [&[2, 3, 4], &[0, 1, 4]], told, false),
    ];
    let mut worst = (0f32, 0f32);
    for (name, origins) in &PAIRS[..3] {
        let (truth, unit) = truth(name, *origins);
        for (what, hidden, known, measures) in cases {
            let believed = drifted(&truth);
            let shots = shots_hiding(name, *origins, &truth, unit, hidden, believed);
            let seen = [shots[0].marks, shots[1].marks].map(|m| m.iter().flatten().count());
            let result = measure_known(&shots[0], Some(&shots[1]), None, eyes(), width_m(unit), Some((believed, unit)), known);
            match (measures, result) {
                (true, Ok(m)) => {
                    let (mm, deg) = (apart_m(&m.frame, &truth) * 1000.0, turned_deg(&m.frame, &truth));
                    eprintln!("{name}, {what}: marks {seen:?}, {mm:.2} mm, {deg:.2}°, stereo {}", m.stereo);
                    worst = (worst.0.max(mm), worst.1.max(deg));
                }
                (true, Err(e)) => panic!("{name}, {what}: marks {seen:?}, not measured: {e}"),
                (false, Ok(m)) => panic!("{name}, {what}: marks {seen:?}, measured ({:.1} mm off)", apart_m(&m.frame, &truth) * 1000.0),
                (false, Err(e)) => eprintln!("{name}, {what}: marks {seen:?}, nothing: {e}"),
            }
        }
    }
    assert!(worst.0 < 6.0 && worst.1 < 2.0, "worst {worst:?} (mm, °)");
}

/// Without the fifth mark the corners fit the panel upside down as well: they are taken only near the way up believed (and only once the fifth
/// told it); with the fifth, farther. On the left eye alone, at a width measured before.
#[test]
fn corners_without_the_fifth_refuse_a_far_jump_that_all_five_accept() {
    let (name, origins) = PAIRS[0];
    let (truth, unit) = truth(name, origins);
    let near = drifted(&truth);
    // The marks found round a near belief, then solved from a belief 8 cm and 12° away.
    let far = then(&truth, &with_rot(exp([0.0, 12f32.to_radians(), 0.0]), [0.08, 0.0, 0.0]));
    let only_left = |hidden: &[usize]| {
        let mut shots = shots_hiding(name, origins, &truth, unit, [hidden, &[]], near);
        shots[1].marks = [None; MARKS];
        shots
    };
    let told = Known { width: true, way_up: true };
    let five = only_left(&[]);
    let m = measure_known(&five[0], Some(&five[1]), None, eyes(), width_m(unit), Some((far, unit)), told).expect("five marks from 8 cm off");
    assert!(apart_m(&m.frame, &truth) < 0.005);
    let corners = only_left(&[ODD_MARK]);
    assert_eq!(corners[0].marks.iter().flatten().count(), 4);
    assert!(measure_known(&corners[0], Some(&corners[1]), None, eyes(), width_m(unit), Some((far, unit)), told).is_err(), "corners from 8 cm off");
    let m = measure_known(&corners[0], Some(&corners[1]), None, eyes(), width_m(unit), Some((near, unit)), told).expect("corners from a drift");
    assert!(apart_m(&m.frame, &truth) < 0.005, "{:.1} mm", apart_m(&m.frame, &truth) * 1000.0);
    // The way up not told by the fifth since the camera changed hands: nothing, even from a drift.
    assert!(measure_known(&corners[0], Some(&corners[1]), None, eyes(), width_m(unit), Some((near, unit)), Known { width: true, way_up: false }).is_err());
}

/// The whole-picture search by three marks (the holding hand covers the fourth) is only rough: the corners three marks are is ambiguous on the
/// near-square layout (12-14 cm off, then a wrong 24 mm / 21° pose when measured from there with a loose gate). Measured from it with the
/// three-mark gate: nothing, or the truth, never a wrong pose; the reader does not use it (four marks found are preferred and used).
#[test]
fn the_whole_picture_search_by_three_marks_never_gives_a_wrong_pose() {
    let mut recovered = 0;
    for (name, origins) in &PAIRS[..3] {
        let (truth, unit) = truth(name, *origins);
        let far = then(&truth, &with_rot(exp([0.0, 20f32.to_radians(), 0.0]), [0.25, 0.0, 0.0]));
        for hidden in [3usize, 0, 2] {
            let crops: Vec<Crop> = (0..2)
                .map(|k| {
                    let mut c = crop(&format!("{name}-{}.png", ["left", "right"][k]), origins[k]);
                    draw_marks(&mut c, &eyes()[k], &mirrors()[k], &truth, unit);
                    hide_marks(&mut c, &eyes()[k], &mirrors()[k], &truth, unit, &[hidden]);
                    c
                })
                .collect();
            let part = Part { rgba: &crops[0].rgba, width: crops[0].width, height: crops[0].height, from: crops[0].from, size: WHOLE };
            let coarse = coarse_search(part, &mirrors()[0], &eyes()[0], (far, unit));
            let Some(at) = coarse.frame else {
                eprintln!("{name}, mark {hidden} hidden: no panel ({} discs)", coarse.candidates);
                continue;
            };
            assert!(coarse.three, "{name}: the fourth is hidden");
            let shots: Vec<EyeShot> = (0..2).map(|k| shot_on(&crops[k], k, eyes()[k], None, Some((at, unit)))).collect();
            match measure_with(&shots[0], Some(&shots[1]), None, eyes(), width_m(unit), Some((at, unit))) {
                Ok(m) => {
                    let (mm, deg) = (apart_m(&m.frame, &truth) * 1000.0, turned_deg(&m.frame, &truth));
                    if coarse.edge_seed {
                        assert!(mm < 5.0 && deg < 2.0);
                        recovered += 1;
                    }
                    eprintln!("{name}, mark {hidden} hidden: coarse {:.0} mm off, then {mm:.2} mm, {deg:.2}°", apart_m(&at, &truth) * 1000.0);
                    assert!(mm < 5.0 && deg < 2.0, "{name}, mark {hidden} hidden: a wrong pose, {mm:.1} mm {deg:.1}°");
                }
                Err(e) => eprintln!("{name}, mark {hidden} hidden: coarse {:.0} mm off, then nothing: {e}", apart_m(&at, &truth) * 1000.0),
            }
        }
        // All four drawn: found by four.
        let mut c = crop(&format!("{name}-left.png"), origins[0]);
        draw_marks(&mut c, &eyes()[0], &mirrors()[0], &truth, unit);
        let part = Part { rgba: &c.rgba, width: c.width, height: c.height, from: c.from, size: WHOLE };
        let coarse = coarse_search(part, &mirrors()[0], &eyes()[0], (far, unit));
        assert!(coarse.frame.is_some() && !coarse.three, "{name}: four marks: {coarse:?}");
    }
    assert!(recovered > 0, "a covered corner can be recovered with the independently seen edge disc");
}

/// Round 3 (camera-follow's "carried, and VRChat said nothing: lying"): the press believes the camera lies, but the marks move with the right
/// hand across the pictures. The pictures say so, and it is put in that hand, not where it lay at one picture.
#[test]
fn a_camera_believed_lying_but_carried_is_put_in_the_hand_the_marks_ride() {
    let t0 = Instant::now();
    let mut r = Reposition::default();
    r.dated_exactly = true;
    let in_hand = with_rot(exp([0.0, 0.1, 0.0]), [0.0, 0.05, -0.12]);
    let hand_at = |ms: f32| with_rot(exp([0.0, (60.0 * ms / 1000.0f32).to_radians(), 0.0]), [0.2 + 0.5 * ms / 1000.0, 1.1, -0.3]);
    let still = with_rot(exp([0.0, 0.0, 0.0]), [-0.2, 1.0, -0.3]);
    let head = with_rot(exp([0.0, 0.0, 0.0]), [0.0, 1.6, 0.0]);
    r.press(t0, then(&hand_at(0.0), &in_hand), 0.3 / 410.0, None, true, false);
    turns(&mut r, t0, 400.0, |_| head, |ms| [Some(still), Some(hand_at(ms))], |_| None, 0.0);
    for ms in [200.0f32, 240.0, 280.0] {
        r.measured(&Measured { frame_time_s: Some(sys(ms)), ..marked_at(then(&hand_at(ms), &in_hand), head) }).unwrap();
    }
    let Some(Outcome::Put { held: Some(1), panel, rides: Rides::Hand(1), pictures: 3, .. }) = r.decide(t0 + Duration::from_millis(300)) else { panic!("put in the right hand") };
    assert!(apart_m(&panel, &in_hand) < 0.001, "{} mm", apart_m(&panel, &in_hand) * 1000.0);
}

/// The other way round: believed in the left hand, which moves, while the panel stays put in the room: it lies. The moving hand is near
/// enough to have carried it: two pictures whose drawing windows (130 ms before their dating to 10 ms after) do not overlap disprove it.
#[test]
fn a_camera_believed_held_but_lying_is_put_in_the_room() {
    let t0 = Instant::now();
    let mut r = Reposition::default();
    let lying = plane();
    let hand_at = |ms: f32| with_rot(exp([0.0, 0.0, 0.0]), [0.2 + 0.5 * ms / 1000.0, 1.1, -0.3]);
    let head = with_rot(exp([0.0, 0.0, 0.0]), [0.0, 1.6, 0.0]);
    r.press(t0, lying, 0.3 / 410.0, Some(0), true, false);
    turns(&mut r, t0, 600.0, |_| head, |ms| [Some(hand_at(ms)), None], |_| Some(0), 0.0);
    for ms in [200.0f32, 350.0, 500.0] {
        r.measured(&Measured { frame_time_s: Some(sys(ms)), ..marked_at(lying, head) }).unwrap();
    }
    let Some(Outcome::Put { held: None, panel, rides: Rides::Still { moved: [true, false] }, .. }) = r.decide(t0 + Duration::from_millis(520)) else { panic!("put lying") };
    assert!(apart_m(&panel, &lying) < 1e-4);
}

/// Nothing moving (a still hand, a still panel): the pictures cannot tell, and the holder believed stands.
#[test]
fn still_pictures_leave_the_holder_believed() {
    let t0 = Instant::now();
    let mut r = Reposition::default();
    let hand = with_rot(exp([0.0, 0.0, 0.0]), [0.2, 1.1, -0.3]);
    let in_hand = with_rot(exp([0.0, 0.1, 0.0]), [0.0, 0.05, -0.12]);
    let head = with_rot(exp([0.0, 0.0, 0.0]), [0.0, 1.6, 0.0]);
    r.press(t0, then(&hand, &in_hand), 0.3 / 410.0, None, true, false);
    turns(&mut r, t0, 400.0, |_| head, |_| [None, Some(hand)], |_| None, 0.0);
    for ms in [200.0f32, 240.0, 280.0] {
        r.measured(&Measured { frame_time_s: Some(sys(ms)), ..marked_at(then(&hand, &in_hand), head) }).unwrap();
    }
    let Some(Outcome::Put { held: None, rides: Rides::Unknown, .. }) = r.decide(t0 + Duration::from_millis(300)) else { panic!("put as believed") };
}

/// The keeper (Translate, QR code) on a camera believed lying while carried: its measures ride the right hand, and it keeps the copy there.
/// Carried in steps (3 cm in 40 ms at 250 and 450 ms, then still): each measure counts only while the hand stood still over every moment it
/// may have been drawn at, 130 ms before its dating to 10 ms after ([`Reposition::steadiness`]); between them the hand moved, the panel with it.
#[test]
fn the_keeper_follows_the_hand_the_marks_ride() {
    let t0 = Instant::now();
    let mut r = Reposition::default();
    let mut keeper = Keeper::default();
    let in_hand = with_rot(exp([0.0, 0.1, 0.0]), [0.0, 0.05, -0.12]);
    let step = |ms: f32, at: f32| ((ms - at) / 40.0).clamp(0.0, 1.0);
    let hand_at = move |ms: f32| with_rot(exp([0.0, 0.0, 0.0]), [0.2 + 0.03 * (step(ms, 250.0) + step(ms, 450.0)), 1.1, -0.3]);
    let head = with_rot(exp([0.0, 0.0, 0.0]), [0.0, 1.6, 0.0]);
    turns(&mut r, t0, 720.0, |_| head, |ms| [None, Some(hand_at(ms))], |_| None, 0.0);
    let copy = then(&hand_at(0.0), &in_hand);
    for ms in [200.0f32, 425.0, 625.0] {
        r.kept_measure(&mut keeper, t0 + Duration::from_millis(ms as u64 + 20), &Measured { frame_time_s: Some(sys(ms)), ..marked_at(then(&hand_at(ms), &in_hand), head) }, None).unwrap();
    }
    let Some((panel, _, Method::Marks, _, Some(1))) = keeper.decide(&r, t0 + Duration::from_millis(700), &copy, 0.3 / 410.0, None) else { panic!("kept in the right hand") };
    assert!(apart_m(&panel, &in_hand) < 0.001);
}

// ---- round 4: Astra's attack on cfadad7d (2026-12-06), each of its scratch tests here, and the fifth mark ---------------------------------------

/// Astra's panel: 280 mm wide, its marks seen by eyes 64 mm apart, the left one at the origin.
const U4: f32 = 0.28 / 410.0;
fn pos(x: f32, y: f32, z: f32) -> Matrix34 {
    with_rot(exp([0.0; 3]), [x, y, z])
}
fn pair() -> [Matrix34; 2] {
    [pos(0.0, 0.0, 0.0), pos(0.064, 0.0, 0.0)]
}

/// An eye's shot of the panel `real` (at [`U4`]) showing the marks `ids` where they are, of the compositor frame `frame`. `half_turn`: the panel
/// is upside down and the marks are labelled by where they were looked for (each corner where the opposite one was expected; the fifth, on the
/// other edge, where none was).
fn shot5(eye: Matrix34, real: Matrix34, ids: &[usize], half_turn: bool, frame: Option<u32>) -> EyeShot {
    let mirror = mirrors()[0];
    let marks = std::array::from_fn(|i| {
        let k = if half_turn { (i < 4).then_some((i + 2) % 4) } else { Some(i) };
        k.filter(|_| ids.contains(&i)).and_then(|k| project(&eye, &mirror, WHOLE, on_panel(&real, U4, mark_units()[k])))
    });
    EyeShot { size: WHOLE, mirror, eye, marks, markers: [None; 4], panel: None, frame }
}

/// Astra's `check_put`: a press believing `guess` (at `unit`), three dated pictures of this measure, decided. Whether it put; a put must be the
/// panel's pose (within 5 mm and 2°).
fn check_put(left: &EyeShot, right: &EyeShot, guess: Matrix34, unit: f32, truth: Matrix34, known: Known) -> bool {
    let Ok(m) = measure_known(left, Some(right), None, pair(), width_m(unit), Some((guess, unit)), known) else { return false };
    let t = Instant::now();
    let mut r = Reposition::default();
    r.press(t, guess, unit, None, true, false);
    for ms in [50u64, 90, 130] {
        let sys = 1000.0 + ms as f64 / 1000.0;
        r.turn(t + Duration::from_millis(ms), Some(m.head), [None; 2], None, Some(sys), Duration::ZERO);
        r.measured(&Measured { frame_index: Some(ms as u32), frame_time_s: Some(sys), ..m }).unwrap();
    }
    match r.decide(t + Duration::from_millis(140)) {
        Some(Outcome::Put { panel, .. }) => {
            let (mm, deg) = (apart_m(&panel, &truth) * 1000.0, turned_deg(&panel, &truth));
            assert!(mm < 5.0 && deg < 2.0, "put a wrong panel: {mm:.2} mm, {deg:.2}°");
            true
        }
        _ => false,
    }
}

/// Astra's finding 1: the panel 450 mm ahead with its bottom-right mark on the left eye's centre line, and the pose turned about the line
/// through the two upper marks until that mark meets its own sightline again.
fn alias() -> (Matrix34, Matrix34) {
    let b = -mark_units()[0][1] * U4;
    let x = -mark_units()[2][0] * U4;
    let real = pos(x, 0.0, -0.45);
    let theta = -2.0 * (b / 0.45).atan();
    let alt = then(&pos(x, b, -0.45), &then(&with_rot(exp([theta, 0.0, 0.0]), [0.0; 3]), &pos(0.0, -b, 0.0)));
    (real, alt)
}

/// Astra 1 (`one_eye_three_correct_centres_with_two_valid_poses`, `three_plus_one_correct_centres_with_two_valid_poses`): three marks on one
/// eye, and one more on the other, fit two poses 21 mm and 17.5° apart to the pixel. Nothing is put from them, whatever is known.
#[test]
fn three_marks_fit_two_poses_and_never_put_the_panel() {
    let (real, alt) = alias();
    let eyes = pair();
    for (eye, ids) in [(eyes[0], &[0usize, 1, 2][..]), (eyes[1], &[0usize][..])] {
        let (a, b) = (shot5(eye, real, ids, false, Some(1)), shot5(eye, alt, ids, false, Some(1)));
        for &k in ids {
            let (p, q) = (a.marks[k].unwrap(), b.marks[k].unwrap());
            assert!((p[0] - q[0]).hypot(p[1] - q[1]) < 0.5, "mark {k}: the alias is not one ({p:?} against {q:?})");
        }
    }
    eprintln!("the alias: {:.1} mm, {:.1}° from the panel", apart_m(&real, &alt) * 1000.0, turned_deg(&real, &alt));
    assert!(apart_m(&real, &alt) > 0.015 && turned_deg(&real, &alt) > 15.0);
    let left = shot5(eyes[0], real, &[0, 1, 2], false, Some(1));
    for right_ids in [&[][..], &[0usize][..]] {
        let right = shot5(eyes[1], real, right_ids, false, Some(1));
        for known in [Known::default(), Known { width: true, way_up: true }] {
            assert!(!check_put(&left, &right, alt, U4, real, known), "put from 3 + {} marks ({known:?})", right_ids.len());
        }
    }
}

/// The fifth mark removes that: four of the five on one eye, whichever one is hidden, fit one pose only. Solved from Astra's alias and from 48
/// guesses up to 30° and 5 cm round the panel, every solve that fits the pixels is the panel; three corners, from the alias, fit it as well.
#[test]
fn four_of_the_five_marks_on_one_eye_fit_one_pose_only() {
    let (real, alt) = alias();
    let (eye, mirror) = (pair()[0], mirrors()[0]);
    let three = shot5(eye, real, &[0, 1, 2], false, Some(1));
    let (f, _, rms) = solve_marks(&[(eye, mirror, WHOLE, three.marks)], &alt, U4, false).expect("solved");
    assert!(rms < 0.1 && apart_m(&f, &real) > 0.015, "three corners: the second pose fits ({rms:.3} px, {:.1} mm from the panel)", apart_m(&f, &real) * 1000.0);
    let mut guesses = vec![alt];
    for i in 0..48 {
        let a = i as f32;
        let axis = [(a * 1.7).sin(), (a * 2.3).cos(), (a * 0.9).sin() + 0.1];
        let n = (axis[0] * axis[0] + axis[1] * axis[1] + axis[2] * axis[2]).sqrt();
        let angle = 30f32.to_radians() * ((i % 6) + 1) as f32 / 6.0;
        let by = [(a * 1.1).sin() * 0.05, (a * 1.9).cos() * 0.05, (a * 2.9).sin() * 0.05];
        guesses.push(then(&real, &with_rot(exp(axis.map(|v| v / n * angle)), by)));
    }
    for hidden in 0..MARKS {
        let ids: Vec<usize> = (0..MARKS).filter(|&k| k != hidden).collect();
        let shot = shot5(eye, real, &ids, false, Some(1));
        let mut fits = 0;
        for g in &guesses {
            if let Ok((f, _, rms)) = solve_marks(&[(eye, mirror, WHOLE, shot.marks)], g, U4, false) {
                if rms < 0.5 {
                    fits += 1;
                    assert!(apart_m(&f, &real) < 0.001 && turned_deg(&f, &real) < 0.1, "mark {hidden} hidden: a second pose fits, {:.1} mm {:.1}° off at {rms:.2} px", apart_m(&f, &real) * 1000.0, turned_deg(&f, &real));
                }
            }
        }
        eprintln!("mark {hidden} hidden: {fits} of {} guesses fit, all the panel", guesses.len());
        assert!(fits > guesses.len() / 2, "mark {hidden} hidden: too few solves reached the pixels ({fits})");
    }
}

/// Astra 7 (`three_plus_three_after_a_half_roll`, `two_plus_two_after_a_half_roll`): the panel upside down while believed upright, each
/// corner where the opposite one was looked for. The fifth mark is then on the other edge, not where it is looked for: without it the way up is
/// not told, and nothing is put, even at a width measured.
#[test]
fn a_half_turned_panel_is_never_taken_for_the_right_way_up() {
    let eyes = pair();
    let guess = pos(0.0, 0.0, -0.45);
    let real = then(&guess, &with_rot(exp([0.0, 0.0, std::f32::consts::PI]), [0.0; 3]));
    let all = [0usize, 1, 2, 3, 4];
    for (l, r) in [(&[0usize, 1, 2][..], &[0usize, 1, 2][..]), (&[0, 1][..], &[2, 3][..]), (&all[..], &all[..])] {
        let (left, right) = (shot5(eyes[0], real, l, true, Some(1)), shot5(eyes[1], real, r, true, Some(1)));
        assert!(!check_put(&left, &right, guess, U4, real, Known { width: true, way_up: false }), "{l:?} + {r:?}");
    }
}

/// Astra 1 (`mono_width_five_percent_high`): one eye's measure at a width believed 5 % high put the panel 22.5 mm too far. One eye measures only
/// at a width both eyes measured; then it is exact.
#[test]
fn one_eye_measures_only_at_a_width_both_eyes_measured() {
    let eyes = pair();
    let real = pos(0.0, 0.0, -0.45);
    let (left, right) = (shot5(eyes[0], real, &[0, 1, 2, 4], false, Some(1)), shot5(eyes[1], real, &[], false, Some(1)));
    assert!(!check_put(&left, &right, pos(0.0, 0.0, -0.4725), U4 * 1.05, real, Known::default()));
    assert!(check_put(&left, &right, pos(0.004, 0.0, -0.45), U4, real, Known { width: true, way_up: false }));
}

/// Astra's `moving`: the right hand carries the panel at 0.7 m/s; `both`: the left hand moves with it, 25 cm aside (and the right one's
/// tracking 1 mm off once). The poses SteamVR gives are for `lead_ms` ahead; Reposition is told they are `ahead`.
fn carried(lead_ms: f32, both: bool, ahead: Duration) -> (Option<usize>, Matrix34) {
    let mut r = Reposition::default();
    r.dated_exactly = true;
    let t = Instant::now();
    let real_local = pos(0.0, 0.0, -0.12);
    r.press(t, pos(0.0, 0.0, -0.45), U4, Some(1), true, false);
    let hand = |ms: f32| pos(ms * 0.0007, 0.0, -0.33);
    for ms in (0..400).step_by(10) {
        let right = hand(ms as f32 + lead_ms);
        let left = both.then(|| then(&right, &pos(-0.25, 0.0, 0.0)));
        let noisy = if both && ms == 200 { then(&right, &pos(0.001, 0.0, 0.0)) } else { right };
        r.turn(t + Duration::from_millis(ms), Some(pos(0.0, 0.0, 0.0)), [left, Some(noisy)], Some(1), Some(1000.0 + ms as f64 / 1000.0), ahead);
    }
    for ms in [160u32, 200, 240] {
        let frame = then(&hand(ms as f32), &real_local);
        let m = Measured { exposure: None, frame, head: pos(0.0, 0.0, 0.0), method: Method::Marks, unit: U4, stereo: true, marker_rms_px: 0.0, eye_off_deg: 0.0, frame_index: Some(ms), frame_time_s: Some(1000.0 + ms as f64 / 1000.0), generation: 0, odd: true };
        r.measured(&m).unwrap();
    }
    let Some(Outcome::Put { held, panel, .. }) = r.decide(t + Duration::from_millis(400)) else { panic!("no put") };
    (held, panel)
}

/// Astra 2 (`both_hands_moving_should_keep_the_known_right_holder`): both hands carrying together both explain the motion; the left was the
/// stiller by 1 mm of tracking and took the tools. Now neither is told apart, and the holder believed stands.
#[test]
fn both_hands_carrying_together_leave_the_holder_believed() {
    assert_eq!(carried(0.0, true, Duration::ZERO).0, Some(1));
}

/// Astra 3 (`predicted_history_must_be_dated_for_its_physical_moment`): poses predicted 40 ms ahead, kept as if of the turn's moment, put the
/// panel 28 mm off its grip at 0.7 m/s. Kept dated at their moment, it is exact.
#[test]
fn poses_predicted_ahead_are_kept_at_their_moment() {
    let (held, panel) = carried(40.0, false, Duration::from_millis(40));
    assert_eq!(held, Some(1));
    let mm = apart_m(&panel, &pos(0.0, 0.0, -0.12)) * 1000.0;
    assert!(mm < 1.0, "{mm:.1} mm off its grip");
    // Astra's failure, kept dated at the polling: reproduced.
    let (_, wrong) = carried(40.0, false, Duration::ZERO);
    assert!(apart_m(&wrong, &pos(0.0, 0.0, -0.12)) > 0.02);
}

/// Astra 4 (`unbracketed_stereo_pair_while_head_translates`): the right eye read a frame later, the head 4 mm on, gave a depth 30 mm off. Eyes
/// not of one compositor frame are never measured together: with no width measured nothing is measured, with one the left eye alone is exact.
/// The same skewed pictures said to be of one frame are 10+ mm off (the hazard is real).
#[test]
fn eyes_read_at_two_moments_never_measure_a_depth() {
    let real = pos(0.0, 0.0, -0.45);
    let ids = [0usize, 1, 2, 3, 4];
    let skewed = |i: usize, right_frame: Option<u32>| {
        let head = pos(-(i as f32) * 0.014, 0.0, 0.0);
        let left = then(&head, &pair()[0]);
        let right_later = then(&then(&head, &pair()[1]), &pos(-0.004, 0.0, 0.0));
        (head, shot5(left, real, &ids, false, Some(i as u32)), shot5(right_later, real, &ids, false, right_frame))
    };
    let (_, l, r) = skewed(0, Some(0));
    let m = measure_known(&l, Some(&r), None, pair(), width_m(U4), Some((real, U4)), Known::default()).expect("said of one frame");
    eprintln!("the skewed pair said of one frame: {:.1} mm off", apart_m(&m.frame, &real) * 1000.0);
    assert!(apart_m(&m.frame, &real) > 0.01);
    for known in [Known::default(), Known { width: true, way_up: true }] {
        let t = Instant::now();
        let mut r = Reposition::default();
        r.press(t, real, U4, None, true, false);
        let mut measured = 0;
        for (i, ms) in [20u64, 40, 60].into_iter().enumerate() {
            let (head, left, right) = skewed(i, None);
            r.turn(t + Duration::from_millis(ms), Some(head), [None; 2], None, None, Duration::ZERO);
            if let Ok(m) = measure_known(&left, Some(&right), None, pair(), width_m(U4), Some((real, U4)), known) {
                assert!(!m.stereo);
                r.measured(&m).unwrap();
                measured += 1;
            }
        }
        assert_eq!(measured, if known.width { 3 } else { 0 }, "{known:?}");
        if let Some(Outcome::Put { panel, .. }) = r.decide(t + Duration::from_millis(100)) {
            assert!(apart_m(&panel, &real) < 0.001, "{:.1} mm off", apart_m(&panel, &real) * 1000.0);
        }
    }
}

/// Astra 6 (`queued_undated_picture_before_release_must_not_vote_for_room`): three undated pictures asked while the right hand held the camera,
/// come after it let go 6 cm on, put the old place back in the room. A picture asked before the camera changed hands is never taken after;
/// those asked after are.
#[test]
fn a_picture_asked_before_a_release_never_votes_after_it() {
    let t = Instant::now();
    let mut r = Reposition::default();
    let (old, new) = (pos(0.0, 0.0, -0.45), pos(0.06, 0.0, -0.45));
    r.press(t, old, U4, Some(1), true, false);
    r.turn(t, Some(pos(0.0, 0.0, 0.0)), [None, Some(old)], Some(1), None, Duration::ZERO);
    let asked = r.generation();
    let release = t + Duration::from_millis(200);
    r.turn(release, Some(pos(0.0, 0.0, 0.0)), [None, Some(new)], None, None, Duration::ZERO);
    let at = |frame: Matrix34, generation: u32| Measured { exposure: None, frame, head: pos(0.0, 0.0, 0.0), method: Method::Marks, unit: U4, stereo: true, marker_rms_px: 0.0, eye_off_deg: 0.0, frame_index: None, frame_time_s: None, generation, odd: true };
    for _ in 0..3 {
        assert!(r.measured(&at(old, asked)).is_err());
    }
    assert!(r.decide(release).is_none(), "put the stale pre-release panel in the room");
    for _ in 0..3 {
        r.measured(&at(new, r.generation())).unwrap();
    }
    let Some(Outcome::Put { held: None, panel, .. }) = r.decide(release) else { panic!("put where it lies") };
    assert!(apart_m(&panel, &new) < 1e-4);
}

/// Astra 8 (`stereo_keeper_must_apply_width_only_correction`): a 300 mm copy in the right place over a 280 mm panel was confirmed for ever. Its
/// edges 10 mm off by size alone: put at the width both eyes measured. One eye's measures say nothing of the width: nothing moves.
#[test]
fn the_keeper_puts_the_width_both_eyes_measure() {
    let t = Instant::now();
    let real = pos(0.0, 0.0, -0.45);
    for stereo in [true, false] {
        let mut k = Keeper::default();
        for ms in [0, 100, 200] {
            let at = t + Duration::from_millis(ms);
            k.add(at, None, Sample { panel: real, room: real, unit: U4, stereo, method: Method::Marks, at, hand: None, hands: [None; 2], frame_index: None, odd: true, way_up: "the fifth mark", moments: (at, at) });
        }
        match (stereo, k.decide(&Reposition::default(), t + Duration::from_millis(210), &real, 0.3 / 410.0, None)) {
            (true, Some((_, unit, _, true, _))) => assert!((unit - U4).abs() < 1e-9),
            (false, None) => {}
            (_, other) => panic!("stereo {stereo}: {other:?}"),
        }
    }
}

/// Astra's control (`known_width_synchronized_stereo_control`), with the fifth mark: both eyes of one frame measure the panel from a belief 5 mm
/// off, its width too.
#[test]
fn both_eyes_of_one_frame_measure_the_panel_and_its_width() {
    let eyes = pair();
    let real = pos(0.0, 0.0, -0.45);
    let ids = [0usize, 1, 2, 4];
    let m = measure_with(&shot5(eyes[0], real, &ids, false, Some(3)), Some(&shot5(eyes[1], real, &ids, false, Some(3))), None, eyes, width_m(U4), Some((pos(0.005, 0.0, -0.45), U4))).unwrap();
    assert!(m.stereo && m.odd && apart_m(&m.frame, &real) < 0.001 && turned_deg(&m.frame, &real) < 1.0);
}

/// Astra 5: the QR code mode kept the copy only once a decoded page opened. It keeps it from its turning on, while it looks for a code.
#[test]
fn the_qr_code_mode_keeps_the_copy_while_it_looks_for_a_code() {
    assert!(keep_wanted(true, false, false, true), "looking for a code, Translate off");
    assert!(keep_wanted(true, false, true, false), "its page open");
    assert!(keep_wanted(true, true, false, false), "Translate");
    assert!(!keep_wanted(true, false, false, false));
    assert!(!keep_wanted(false, true, true, true), "Reposition not offered");
}

/// A press 850 ms into a burst had 50 ms left (Astra): it gets the whole time, what the burst measured still counting. A refused burst takes a
/// number of its own.
#[test]
fn a_press_during_a_burst_gets_the_whole_time_and_a_refused_burst_its_own_number() {
    let t0 = Instant::now();
    let mut r = Reposition::default();
    r.burst(t0, plane(), 0.3 / 410.0, None, true).unwrap();
    let pressed = t0 + Duration::from_millis(850);
    r.promote(pressed);
    assert_eq!(r.decide(t0 + MEASURE_AT_MOST + Duration::from_millis(10)), None, "the burst's deadline");
    assert_eq!(r.decide(pressed + MEASURE_AT_MOST), Some(Outcome::Missed(Missed::NotFound)));
    let refused = r.refused_number();
    r.burst(t0, plane(), 0.3 / 410.0, None, true).unwrap();
    assert!(r.number() > refused);
}

/// One compositor frame is one vote, however often it is read (Astra 4: the missing index let a frame vote twice).
#[test]
fn a_frame_votes_once() {
    let t0 = Instant::now();
    let mut r = Reposition::default();
    r.press(t0, plane(), 0.3 / 410.0, None, true, false);
    let m = Measured { frame_index: Some(7), ..marked_at(plane(), identity()) };
    r.measured(&m).unwrap();
    assert!(r.measured(&m).is_err());
    let mut keeper = Keeper::default();
    r.kept_measure(&mut keeper, t0, &m, None).unwrap();
    assert!(r.kept_measure(&mut keeper, t0, &m, None).is_err());
}

/// What is known besides the pictures: the width from both eyes' measure until the camera closes or opens again; the way up from the fifth mark
/// until the camera changes hands.
#[test]
fn the_way_up_told_lasts_while_the_camera_stays_in_one_hand() {
    let t0 = Instant::now();
    let mut r = Reposition::default();
    r.turn(t0, Some(identity()), [None, Some(identity())], Some(1), None, Duration::ZERO);
    assert_eq!(r.known(), Known::default());
    r.oriented_sample(&marked_at(plane(), identity()), Some(1)).unwrap();
    assert_eq!(r.known(), Known { width: false, way_up: true });
    r.width_measured(U4);
    assert_eq!(r.known(), Known { width: true, way_up: true });
    r.turn(t0 + Duration::from_millis(10), Some(identity()), [None; 2], Some(0), None, Duration::ZERO);
    assert_eq!(r.known(), Known { width: true, way_up: false }, "passed to the other hand");
    r.forget();
    assert_eq!(r.known(), Known::default());
}

/// Every subset of the five marks the eyes can see, three or four of them, on one eye or on both eyes of one frame: whether a second pose of
/// the panel fits their pixels (rms under 0.3 px), searched from Astra's alias and 120 guesses up to 45° and 8 cm round the panel. Four on one
/// eye: one pose, every subset. Three on both eyes: one pose, every subset. Three on one eye: named where a second pose fits; the measure never
/// takes three on one eye, whichever (the uniqueness rule).
#[test]
fn every_three_or_four_of_the_five_marks_fit_one_pose_or_are_named_ambiguous() {
    let (real, alt) = alias();
    let eyes = pair();
    let mirror = mirrors()[0];
    let mut guesses = vec![alt];
    for i in 0..120 {
        let a = i as f32;
        let axis = [(a * 1.7).sin(), (a * 2.3).cos(), (a * 0.9).sin() + 0.1];
        let n = (axis[0] * axis[0] + axis[1] * axis[1] + axis[2] * axis[2]).sqrt();
        let angle = 45f32.to_radians() * ((i % 8) + 1) as f32 / 8.0;
        let by = [(a * 1.1).sin() * 0.08, (a * 1.9).cos() * 0.08, (a * 2.9).sin() * 0.08];
        guesses.push(then(&real, &with_rot(exp(axis.map(|v| v / n * angle)), by)));
    }
    // The poses other than the panel's that fit, as (mm, degrees) from it.
    let others = |seen: &[(Matrix34, Mirror, [f32; 2], [Option<[f32; 2]>; MARKS])], stereo: bool| -> (usize, Vec<(f32, f32)>) {
        let mut fits = 0;
        let mut wrong: Vec<(f32, f32)> = Vec::new();
        for g in &guesses {
            if let Ok((f, _, rms)) = solve_marks(seen, g, U4, stereo) {
                if rms < 0.3 {
                    fits += 1;
                    let off = (apart_m(&f, &real) * 1000.0, turned_deg(&f, &real));
                    if (off.0 > 1.0 || off.1 > 0.2) && !wrong.iter().any(|w| (w.0 - off.0).abs() < 1.0 && (w.1 - off.1).abs() < 0.5) {
                        wrong.push(off);
                    }
                }
            }
        }
        (fits, wrong)
    };
    let mut ambiguous_on_one_eye = Vec::new();
    for size in [4usize, 3] {
        for mask in 0u32..(1 << MARKS) {
            if mask.count_ones() as usize != size {
                continue;
            }
            let ids: Vec<usize> = (0..MARKS).filter(|&k| mask & (1 << k) != 0).collect();
            let shots = [shot5(eyes[0], real, &ids, false, Some(1)), shot5(eyes[1], real, &ids, false, Some(1))];
            let one = [(eyes[0], mirror, WHOLE, shots[0].marks)];
            let both = [(eyes[0], mirror, WHOLE, shots[0].marks), (eyes[1], mirror, WHOLE, shots[1].marks)];
            let (fits_one, wrong_one) = others(&one, false);
            let (fits_both, wrong_both) = others(&both, true);
            eprintln!("marks {ids:?}: one eye {fits_one} fits, other poses {wrong_one:?}; both eyes {fits_both} fits, other poses {wrong_both:?}");
            assert!(fits_one > 0 && fits_both > 0, "marks {ids:?}: never solved");
            assert!(wrong_both.is_empty(), "marks {ids:?} on both eyes of one frame: a second pose fits: {wrong_both:?}");
            if size == 4 {
                assert!(wrong_one.is_empty(), "marks {ids:?} on one eye: a second pose fits: {wrong_one:?}");
            } else {
                if !wrong_one.is_empty() {
                    ambiguous_on_one_eye.push(ids.clone());
                }
                // Whatever the subset, three on one eye are never measured.
                let none = shot5(eyes[1], real, &[], false, Some(1));
                let known = Known { width: true, way_up: true };
                assert!(measure_known(&shots[0], Some(&none), None, eyes, width_m(U4), Some((real, U4)), known).is_err(), "marks {ids:?} on one eye were measured");
            }
        }
    }
    eprintln!("three on one eye with a second pose found: {} of 10: {ambiguous_on_one_eye:?}", ambiguous_on_one_eye.len());
    // Astra's own case (marks 0, 1, 2) is among them: the search does find second poses.
    assert!(ambiguous_on_one_eye.contains(&vec![0, 1, 2]));
}

#[path = "tests/round_five.rs"]
mod round_five;

mod turn8;

mod turn9;

mod history;

#[test]
fn fallback_eyes_require_a_still_head_for_both_press_and_keeper() {
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let panel = pos(0.0, 0.0, -0.4);
    let biased = pos(0.008, 0.0, -0.4);
    let head = |ms: u64| pos(0.0002 * ms.min(300) as f32, 0.0, 0.0);
    let mut rp = Reposition::default();
    let mut keeper = Keeper::default();
    rp.press(start, panel, U4, None, true, false);
    for ms in (0..=600).step_by(10) {
        rp.turn(at(ms), Some(head(ms)), [Some(identity()); 2], None, None, Duration::ZERO);
        if [200, 220, 240, 500, 520, 540].contains(&ms) {
            let leaned = ms < 300;
            let m = Measured {
                exposure: Some((Eyes::Now, at(ms - 10), at(ms - 10))),
                frame_index: Some(ms as u32),
                ..marked_at(if leaned { biased } else { panel }, head(ms - 10))
            };
            assert_eq!(rp.measured(&m).is_err(), leaned);
            assert_eq!(rp.kept_measure(&mut keeper, at(ms), &m, None).is_err(), leaned);
            if leaned {
                assert!(rp.decide(at(ms)).is_none());
                assert!(keeper.decide(&rp, at(ms), &biased, U4, None).is_none());
            }
        }
    }
    assert!(matches!(rp.decide(at(600)), Some(Outcome::Put { panel: p, .. }) if apart_m(&p, &panel) < 0.002));
    let kept = keeper.decide(&rp, at(600), &biased, U4, None).expect("still pictures correct the tools");
    assert!(apart_m(&kept.0, &panel) < 0.002);
}

#[test]
fn dated_eyes_refuse_a_fast_lean_and_accept_sway_and_recovery() {
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let panel = pos(0.0, 0.0, -0.4);
    for eyes in [Eyes::Frame, Eyes::Markers] {
        for (speed, stop_ms) in [(0.2, 1000), (0.2, 350), (0.015, 1000)] {
            let mut r = Reposition::default();
            let mut keeper = Keeper::default();
            let feet = |ms: u64| speed * ms.min(stop_ms) as f32 / 1000.0;
            r.press(start, panel, U4, None, true, false);
            let mut placed = None;
            let mut kept = None;
            for ms in (0..=900).step_by(10) {
                r.turn(at(ms), Some(pos(feet(ms), 0.0, 0.0)), [None; 2], None, Some(1000.0 + ms as f64 / 1000.0), Duration::ZERO);
                if ms >= 200 && ms % 40 == 0 {
                    let date = ms - 20;
                    let error = feet(date) - feet(date - 25);
                    let m = Measured {
                        exposure: Some((eyes, at(ms), at(ms))), frame_index: Some(ms as u32),
                        frame_time_s: Some(1000.0 + date as f64 / 1000.0),
                        ..marked_at(pos(error, 0.0, -0.4), pos(feet(date), 0.0, 0.0))
                    };
                    let _ = r.measured(&m);
                    let _ = r.kept_measure(&mut keeper, at(ms), &m, None);
                    kept = kept.or_else(|| keeper.decide(&r, at(ms), &pos(0.03, 0.0, -0.4), U4, None));
                }
                placed = placed.or_else(|| r.decide(at(ms)));
            }
            if speed > 0.1 && stop_ms > 900 {
                assert_eq!(placed.or_else(|| r.decide(start + MEASURE_AT_MOST)), Some(Outcome::Missed(Missed::Moving)));
                assert!(kept.is_none());
            } else {
                assert!(matches!(placed, Some(Outcome::Put { panel: p, .. }) if apart_m(&p, &panel) <= 0.002));
                assert!(kept.is_some_and(|(p, ..)| apart_m(&p, &panel) <= 0.002));
            }
        }
    }
}

#[test]
fn head_polls_cover_an_overlay_stall_and_detect_a_turn_and_return_inside_it() {
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let mut rp = Reposition::default();
    for ms in (0..=200).step_by(10).filter(|ms| !(91..150).contains(ms)) {
        rp.turn(at(ms), Some(identity()), [None; 2], None, None, Duration::ZERO);
    }
    let picture = Measured { exposure: Some((Eyes::Markers, at(175), at(175))), ..marked_at(plane(), identity()) };
    assert!(rp.check_eye_window(&picture, None).is_err());
    for ms in (100..150).step_by(10) { rp.read_heads.push_back((at(ms), Some(identity()))); }
    assert!(rp.check_eye_window(&picture, None).is_ok());
    rp.read_heads[2].1 = Some(with_rot(exp([0.0, 1.3f32.to_radians(), 0.0]), [0.0; 3]));
    assert_eq!(rp.check_eye_window(&picture, None), Err(HEAD_MOVED));
}

#[test]
fn grab_measurement_outlasts_release_and_restarts_on_the_next_pickup() {
    let t = Instant::now();
    let mut grab = GrabWindow::default();
    assert!(!grab.active(t, false));
    assert!(grab.active(t, true));
    assert!(grab.active(t + AFTER_RELEASE * 10, true));
    let release = t + AFTER_RELEASE * 11;
    assert!(grab.active(release, false));
    assert!(grab.active(release + AFTER_RELEASE - Duration::from_millis(1), false));
    assert!(!grab.active(release + AFTER_RELEASE, false));
    assert!(grab.active(release + AFTER_RELEASE, true));
    assert!(grab.active(release + AFTER_RELEASE * 2, false));
    assert!(!grab.active(release + AFTER_RELEASE * 3, false));
}

mod automatic;
