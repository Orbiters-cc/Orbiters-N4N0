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
