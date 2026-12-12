//! Batch 1213: N4N0's marks read through our own framing guide. The guide is drawn on the copy of VRChat's panel, where the tools stand,
//! which is what the reading is there to correct: its matte, crop line and corners fall over the marks wherever the copy happens to be.

use super::*;
use orbiters_core::video::FramingGuide;

/// `c` with our framing `guide` laid over it as the compositor lays the copy (`copy`, `unit`) seen by `eye`: the guide painted as the panel
/// paints it (the zone `CameraGuide`, the whole panel), each pixel's ray meeting the copy's plane, 2 x 2 samples a pixel.
fn guide_over(c: &Crop, eye: &Matrix34, mirror: &Mirror, copy: &Matrix34, unit: f32, guide: FramingGuide) -> Crop {
    let zoom = 2.0;
    let half = super::super::super::zones::CAMERA_HALF;
    let (tw, th) = ((half[0] * 2.0 * zoom) as usize, (half[1] * 2.0 * zoom) as usize);
    let mut canvas = crate::overlay::Canvas::zoomed(tw as u32, th as u32, zoom);
    let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(half[0] * 2.0, half[1] * 2.0));
    let tex = canvas.paint(0.0, |p| super::super::super::panels::framing_picker::draw_guide(p, rect, guide, 16.0 / 9.0)).to_vec();
    let back = undone(copy);
    let mut rgba = c.rgba.clone();
    // Where a point of the eye picture meets the copy, in the guide's pixels.
    let on_copy = |px: [f32; 2]| {
        let t = mirror.tangent(px[0] / WHOLE[0], px[1] / WHOLE[1]);
        let d = [t[0], -t[1], -1.0];
        let o = col(eye, 3);
        let dir: [f32; 3] = std::array::from_fn(|i| dot(rot(eye)[i], d));
        let n = col(copy, 2);
        let s = dot(sub(col(copy, 3), o), n) / dot(dir, n);
        let local = point(&back, std::array::from_fn(|i| o[i] + dir[i] * s));
        let (u, v) = ((local[0] / unit + half[0]) * zoom, (-local[1] / unit + half[1]) * zoom);
        (u >= 0.0 && v >= 0.0 && (u as usize) < tw && (v as usize) < th).then(|| (v as usize * tw + u as usize) * 4)
    };
    for y in 0..c.height {
        for x in 0..c.width {
            // Each sample: the guide's colour plus what it leaves of the pixel.
            let i = (y * c.width + x) * 4;
            let mut out = [0f32; 3];
            for (sx, sy) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                let (colour, a) = match on_copy([c.from[0] + x as f32 + sx, c.from[1] + y as f32 + sy]) {
                    Some(t) => {
                        let a = tex[t + 3] as f32 / 255.0;
                        // The painter's output, premultiplied or not.
                        let premultiplied = (0..3).all(|k| tex[t + k] <= tex[t + 3]);
                        (std::array::from_fn::<f32, 3, _>(|k| if premultiplied { tex[t + k] as f32 } else { tex[t + k] as f32 * a }), a)
                    }
                    None => ([0.0; 3], 0.0),
                };
                for k in 0..3 {
                    out[k] += (colour[k] + c.rgba[i + k] as f32 * (1.0 - a)) / 4.0;
                }
            }
            for k in 0..3 {
                rgba[i + k] = out[k].round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    Crop { rgba, width: c.width, height: c.height, from: c.from }
}

/// The copy where an opening's fit puts it on the owner's avatar (2026-12-11: 17 to 35 mm and about 5 degrees off VRChat's panel).
fn as_opened(truth: &Matrix34) -> Matrix34 {
    then(truth, &with_rot(exp([1.5f32.to_radians(), -2.0f32.to_radians(), 4.5f32.to_radians()]), [0.026, -0.018, 0.012]))
}

/// The guides that lie over the marks: 9:16 has all five outside its crop, 1:1 four, 2.35:1 the top and bottom four.
const OVER_THE_MARKS: [FramingGuide; 3] = [FramingGuide::Ratio9x16, FramingGuide::Ratio1x1, FramingGuide::Film235];

/// The keeper's reading (SteamVR's eyes of the frame, the marks alone) with a framing guide shown on the copy, the copy a few millimetres off
/// (a carried camera) or where an opening put it: every mark read, the panel within the bounds the clear picture holds to.
#[test]
fn n4n0_s_marks_are_read_through_the_framing_guide_wherever_the_copy_lies() {
    let mut worst = (0f32, 0f32);
    let mut missed = Vec::new();
    let out = std::env::var_os("ORBITERS_B1213_OUT").map(std::path::PathBuf::from);
    for (name, origins) in &PAIRS[..2] {
        let (truth, unit) = truth(name, *origins);
        let clear: Vec<Crop> = (0..2)
            .map(|k| {
                let mut c = crop(&format!("{name}-{}.png", ["left", "right"][k]), origins[k]);
                draw_marks(&mut c, &eyes()[k], &mirrors()[k], &truth, unit);
                // As the headset shows VRChat's screen: dimmer and warmer than the kit drew it.
                dimmed(&c)
            })
            .collect();
        for (copy_name, copy) in [("carried", drifted(&truth)), ("as opened", as_opened(&truth))] {
            for guide in OVER_THE_MARKS {
                let shots: Vec<EyeShot> = (0..2)
                    .map(|k| {
                        let framed = guide_over(&clear[k], &eyes()[k], &mirrors()[k], &copy, unit, guide);
                        if let (Some(folder), 0) = (&out, k) {
                            let file = folder.join(format!("marks-under-{guide:?}-{}-{name}.png", copy_name.replace(' ', "-")));
                            let _ = image::RgbaImage::from_raw(framed.width as u32, framed.height as u32, framed.rgba.clone()).map(|i| i.save(file));
                        }
                        let part = Part { rgba: &framed.rgba, width: framed.width, height: framed.height, from: framed.from, size: WHOLE, guided: true };
                        EyeShot { frame: Some(0), ..shot_in(part, mirrors()[k], eyes()[k], None, Some((copy, unit)), || None) }
                    })
                    .collect();
                let what = format!("{name}, {guide:?}, copy {copy_name}");
                let seen = shots.iter().map(|s| s.marks.iter().flatten().count()).collect::<Vec<_>>();
                // Each mark's reading off where the truth puts it, in pixels (an eye each).
                let off: Vec<Vec<String>> = (0..2)
                    .map(|k| {
                        let (q, _, _) = marks_predicted(&eyes()[k], &mirrors()[k], WHOLE, &truth, unit).unwrap();
                        shots[k].marks.iter().zip(q).map(|(m, q)| m.map_or("-".into(), |m| format!("{:.2}", (m[0] - q[0]).hypot(m[1] - q[1])))).collect()
                    })
                    .collect();
                eprintln!("{name}, {guide:?}, copy {copy_name}: marks off by (px) {off:?}");
                match measure_with(&shots[0], Some(&shots[1]), None, eyes(), width_m(unit), Some((copy, unit))) {
                    Ok(m) => {
                        let (mm, deg) = (apart_m(&m.frame, &truth) * 1000.0, turned_deg(&m.frame, &truth));
                        eprintln!("{what}: marks seen {seen:?}, {mm:.2} mm, {deg:.2}°, {:?}", m.method);
                        assert_eq!(m.method, Method::Marks, "{what}");
                        worst = (worst.0.max(mm), worst.1.max(deg));
                    }
                    Err(e) => {
                        eprintln!("{what}: marks seen {seen:?}, nothing: {e}");
                        missed.push(what);
                    }
                }
            }
        }
    }
    assert!(missed.is_empty(), "not read through the guide: {missed:?}");
    // The clear picture's keeper bound (`n4n0_s_marks_put_the_panel_within_a_millimetre_or_two_on_real_pictures`).
    assert!(worst.0 < 2.0 && worst.1 < 0.6, "worst {worst:?}");
}

/// One mark with our guide's white line across its disc a little off its middle, its dark halo either side, and half of it under the matte:
/// one mark still, its middle within a fraction of a pixel.
#[test]
fn a_mark_crossed_by_the_guide_s_line_and_half_under_its_matte_is_one_mark_where_it_is() {
    let (w, h) = (200usize, 200usize);
    let (cx, cy) = (100.3f32, 99.6f32);
    for (line_at, matte_from) in [(101.5f32, 95.0f32), (97.0, 104.0), (100.0, 0.0)] {
        let mut rgba: Vec<u8> = std::iter::repeat([38u8, 40, 46, 255]).take(w * h).flatten().collect();
        for y in 0..h {
            for x in 0..w {
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                let d = (fx - cx).hypot(fy - cy);
                let i = (y * w + x) * 4;
                if let Some(c) = if d <= 7.0 { Some(marks::INNER_SRGB) } else if d <= 13.5 { Some(marks::RING_SRGB) } else { None } {
                    rgba[i..i + 3].copy_from_slice(&c);
                }
                // The matte: black at 132 of 255, from `matte_from` across.
                if fx >= matte_from {
                    for k in 0..3 {
                        rgba[i + k] = (rgba[i + k] as f32 * UNDER_MATTE_LEFT).round() as u8;
                    }
                }
                // The crop line, upright: 2.5 px of halo (black at 115), 1.25 px of white at 230 on it.
                let off = (fx - line_at).abs();
                if off <= 1.25 {
                    for k in 0..3 {
                        rgba[i + k] = (rgba[i + k] as f32 * (1.0 - 115.0 / 255.0)).round() as u8;
                    }
                }
                if off <= 0.75 {
                    for k in 0..3 {
                        rgba[i + k] = (230.0 + rgba[i + k] as f32 * (1.0 - 230.0 / 255.0)).round() as u8;
                    }
                }
            }
        }
        let all = markers_within(Kind::N4n0UnderGuide, &rgba, w, h, [0.0, 0.0], [100.0, 100.0], 60.0, 7.0);
        assert_eq!(all.len(), 1, "line at {line_at}, matte from {matte_from}: {:?}", all.iter().map(|m| m.at).collect::<Vec<_>>());
        let at = all[0].at;
        assert!((at[0] - cx).abs() < 0.5 && (at[1] - cy).abs() < 0.3, "line at {line_at}, matte from {matte_from}: {at:?}");
    }
}

