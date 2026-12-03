//! The measure of round 9 (`ORBITERS_FOLLOW_SHOT=<a VRChat desktop screenshot> cargo test -p orbiters-translate --release --lib
//! follow::measure -- --ignored --nocapture`): a view of 960 x 540 (a 1080p window at half size) moved over the screenshot as
//! VRChat's desktop view moves (turning slowly and fast, looking up and down, walking forward, jumping, crouching), its signs
//! followed frame by frame (60 a second) as the app follows them; the error against where they truly are, in pixels of a 1080p
//! window and in degrees (VRChat's 60 degrees from top to bottom). What it does not hold: VRChat's own frame and the capture's
//! delay (the app places a translation a frame or two after VRChat drew the frame it was found in), and a view that turns in
//! depth (signs at other distances part from each other as the view walks: each is followed on its own).

use super::*;

pub(crate) fn load(path: &str) -> Gray {
    let decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).expect("the screenshot")));
    let mut reader = decoder.read_info().expect("a png");
    let mut buf = vec![0; reader.output_buffer_size().expect("its size")];
    let info = reader.next_frame(&mut buf).expect("its pixels");
    let channels = match info.color_type {
        png::ColorType::Rgba => 4,
        png::ColorType::Rgb => 3,
        _ => panic!("rgb or rgba"),
    };
    let (w, h) = (info.width, info.height);
    let mut px = Vec::with_capacity((w * h) as usize);
    for i in 0..(w * h) as usize {
        let p = &buf[i * channels..i * channels + 3];
        px.push(((77 * p[0] as u32 + 150 * p[1] as u32 + 29 * p[2] as u32) >> 8) as u8);
    }
    Gray { w, h, px }
}

/// The view at offset `o` (world pixels of its top left at zoom 1) and zoom `z` about its middle, `w` x `h`, sampled bilinearly.
pub(crate) fn view(world: &Gray, o: [f32; 2], z: f32, w: u32, h: u32) -> Gray {
    let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
    let mut px = Vec::with_capacity((w * h) as usize);
    for v in 0..h {
        for u in 0..w {
            let x = (o[0] + cx + (u as f32 - cx) / z).clamp(0.0, world.w as f32 - 1.001);
            let y = (o[1] + cy + (v as f32 - cy) / z).clamp(0.0, world.h as f32 - 1.001);
            let (x0, y0) = (x.floor() as u32, y.floor() as u32);
            let (fx, fy) = (x - x0 as f32, y - y0 as f32);
            let p = |a: u32, b: u32| world.at(a.min(world.w - 1), b.min(world.h - 1)) as f32;
            let top = p(x0, y0) * (1.0 - fx) + p(x0 + 1, y0) * fx;
            let bottom = p(x0, y0 + 1) * (1.0 - fx) + p(x0 + 1, y0 + 1) * fx;
            px.push((top * (1.0 - fy) + bottom * fy).round() as u8);
        }
    }
    Gray { w, h, px }
}

/// Where a world point is in the view at offset `o` and zoom `z`.
pub(crate) fn seen(p: [f32; 2], o: [f32; 2], z: f32, w: u32, h: u32) -> [f32; 2] {
    let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
    [cx + (p[0] - o[0] - cx) * z, cy + (p[1] - o[1] - cy) * z]
}

type Path = Box<dyn Fn(f32) -> ([f32; 2], f32)>;

/// Each run's errors (1080p pixels, sorted) and frames lost while the sign was in view, of all the frames it was.
pub(crate) fn follow_signs(world: &Gray, signs: &[[f32; 4]], seconds: f32, path: &Path) -> (Vec<f32>, u32, u32) {
    let (w, h) = (960u32, 540u32);
    let (o_start, z_start) = path(0.0);
    let first = view(world, o_start, z_start, w, h);
    let mut lines: Vec<(Gray, [f32; 2], Option<Track>)> = signs
        .iter()
        .map(|s| {
            let c = seen([s[0] - 6.0, s[1] - 6.0], o_start, z_start, w, h);
            let (cx, cy) = (c[0].round(), c[1].round());
            let t = first.cut([cx as u32, cy as u32, s[2] as u32 + 12, s[3] as u32 + 12]);
            // The template's corner in the world (where its pixels truly are).
            let corner = [o_start[0] + w as f32 / 2.0 + (cx - w as f32 / 2.0) / z_start, o_start[1] + h as f32 / 2.0 + (cy - h as f32 / 2.0) / z_start];
            (t, corner, Some(Track::new([cx, cy], 0.0)))
        })
        .collect();
    let (mut errors, mut lost, mut frames) = (Vec::new(), 0u32, 0u32);
    for i in 1..=(seconds * 60.0) as u32 {
        let now = i as f64 / 60.0;
        let (o, z) = path(now as f32);
        let frame = view(world, o, z, w, h);
        for (template, corner_world, track) in lines.iter_mut() {
            let truth = seen(*corner_world, o, z, w, h);
            let in_view = truth[0] >= 0.0 && truth[1] >= 0.0 && truth[0] + template.w as f32 * z <= w as f32 && truth[1] + template.h as f32 * z <= h as f32;
            if let Some(t) = track.as_mut() {
                match t.region(now, [w, h], [template.w, template.h]) {
                    Some(r) => t.found(r, locate(template, &frame.cut(r)), now),
                    None => t.found([0; 4], None, now),
                }
            }
            if track.is_some_and(|t| t.given_up(now)) {
                *track = None;
            }
            if !in_view {
                continue;
            }
            frames += 1;
            match track.and_then(|t| t.shown()) {
                Some(at) => errors.push((at[0] - truth[0]).hypot(at[1] - truth[1]) * 2.0),
                None => lost += 1,
            }
        }
    }
    errors.sort_by(|a, b| a.total_cmp(b));
    (errors, lost, frames)
}

/// The runs: (name, seconds, the view's offset and zoom at a time). `o0` the view's start, `px_per_deg` its pixels a degree.
pub(crate) fn runs(o0: [f32; 2], px_per_deg: f32) -> Vec<(&'static str, f32, Path)> {
    let tri = |t: f32, period: f32| {
        let p = (t / period).fract();
        if p < 0.5 {
            4.0 * p - 1.0
        } else {
            3.0 - 4.0 * p
        }
    };
    let amp = 14.0 * px_per_deg;
    vec![
        ("turning slowly (30 deg/s)", 4.0, Box::new(move |t| ([o0[0] + amp * tri(t, 4.0 * 14.0 / 30.0), o0[1]], 1.0))),
        ("turning fast (180 deg/s)", 3.0, Box::new(move |t| ([o0[0] + amp * tri(t, 4.0 * 14.0 / 180.0), o0[1]], 1.0))),
        ("flicking (360 deg/s)", 2.0, Box::new(move |t| ([o0[0] + amp * tri(t, 4.0 * 14.0 / 360.0), o0[1]], 1.0))),
        ("looking up and down (45 deg/s)", 3.0, Box::new(move |t| ([o0[0], o0[1] + 8.0 * px_per_deg * tri(t, 4.0 * 8.0 / 45.0)], 1.0))),
        ("walking forward (1.3x in 2 s)", 2.0, Box::new(move |t| ([o0[0] + 6.0 * (6.0 * t).sin(), o0[1] + 3.0 * (12.0 * t).sin()], 1.0 + 0.15 * t))),
        ("jumping", 1.0, Box::new(move |t| ([o0[0], o0[1] - 60.0 * (std::f32::consts::PI * t / 0.8).sin().max(0.0)], 1.0))),
        ("crouching", 1.0, Box::new(move |t| ([o0[0], o0[1] + 70.0 * ((t / 0.15).min(1.0) - ((t - 0.6) / 0.15).clamp(0.0, 1.0))], 1.0))),
    ]
}

/// The signs followed in round 3's screenshot `r3-20.png` (1280 x 720: world pixels x, y, width, height), as the reader boxes them.
pub(crate) const SIGNS: [[f32; 4]; 5] = [[950.0, 236.0, 150.0, 28.0], [962.0, 88.0, 120.0, 34.0], [678.0, 96.0, 100.0, 44.0], [958.0, 296.0, 134.0, 18.0], [756.0, 296.0, 92.0, 34.0]];

/// The replay on a made-up scene, in every run: a turn (slow and fast) and a look down keep each translation on its line to under
/// a pixel and lose it in few frames; a line that changed too much (walking to it) is hidden rather than misplaced.
#[test]
fn translations_stay_on_their_lines_as_the_desktop_view_moves() {
    let world = super::tests::scene(1280, 720, 7);
    let deg = 60.0f32 / 540.0;
    let o0 = [160.0, 90.0];
    for (name, seconds, path) in runs(o0, 1.0 / deg) {
        let seconds = seconds.min(1.5);
        let (errors, lost, frames) = follow_signs(&world, &SIGNS, seconds, &path);
        let p95 = errors.get(((errors.len().max(1) - 1) as f32 * 0.95) as usize).copied().unwrap_or(0.0);
        let worst = errors.last().copied().unwrap_or(0.0);
        match name {
            n if n.starts_with("turning slowly") || n.starts_with("looking") || n.starts_with("crouching") => {
                assert!(worst < 1.0 && lost == 0, "{name}: worst {worst} px, lost {lost} of {frames}")
            }
            n if n.starts_with("turning fast") => assert!(p95 < 1.0 && lost * 20 < frames, "{name}: p95 {p95} px, lost {lost} of {frames}"),
            // Shown or hidden, never far off its line.
            _ => assert!(worst < 20.0, "{name}: worst {worst} px"),
        }
    }
}

#[test]
#[ignore = "needs a screenshot"]
fn measure() {
    let world = load(&std::env::var("ORBITERS_FOLLOW_SHOT").expect("ORBITERS_FOLLOW_SHOT"));
    let deg = 60.0f32 / 540.0;
    let o0 = [world.w as f32 / 2.0 - 480.0, world.h as f32 / 2.0 - 270.0];
    println!("\nerror in pixels of a 1080p window (degrees): median / p95 / worst; frames lost while the sign was in view");
    for (name, seconds, path) in runs(o0, 1.0 / deg) {
        let (errors, lost, frames) = follow_signs(&world, &SIGNS, seconds, &path);
        let q = |p: f32| errors.get(((errors.len().max(1) - 1) as f32 * p).round() as usize).copied().unwrap_or(f32::NAN);
        let d = |e: f32| e / 2.0 * deg;
        println!("{name:<32} {:>5.1} / {:>5.1} / {:>5.1} px ({:.2} / {:.2} / {:.2} deg); lost {lost} of {frames}", q(0.5), q(0.95), q(1.0), d(q(0.5)), d(q(0.95)), d(q(1.0)));
    }
}
