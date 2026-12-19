//! Batch 1227 round 5 (its own mode, `--only b1227-guide`, appended after every other scene): the calibration check's guide card as
//! one eye sees it beside VRChat's held camera panel, in the seven motions' own poses (`calcheck::motions`), the card where the
//! placement rule lays it, in English and French:
//! - `b1227-guide-ready-<lang>`: the panel held as the motions start, the card low in the middle of the view;
//! - `b1227-guide-wrist-flicks-fast-<lang>`: the middle of the fast flicks (the panel tipped);
//! - `b1227-guide-head-orbit-fast-<lang>`, `b1227-guide-both-fast-<lang>`: the middle of those motions.
//!
//! The panel is a plain stand-in (VRChat's picture is not ours to show): a dark plate with its marks as white dots, our tools' column
//! beside it as a lighter plate, the world a plain gradient.

use crate::calcheck::motions::{self, Motion};
use crate::overlay::calcheck_guide::{self, place, Placing, Said};
use crate::overlay::orbit::camera_reposition as rp;
use crate::overlay::orbit::camera_track::{PANEL_M, PANEL_SIZE, TILES_REACH, TILES_START};
use orbiters_i18n::{in_language, Language};
use orbiters_openvr::Matrix34;
use std::path::Path;

type V3 = [f32; 3];

const SIZE: [usize; 2] = [1280, 960];
/// 100 degrees across, about a headset's.
const ACROSS_DEG: f32 = 100.0;

fn col(m: &Matrix34, k: usize) -> V3 {
    [m.m[0][k], m.m[1][k], m.m[2][k]]
}
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

struct View {
    head: Matrix34,
    f: f32,
    rgba: Vec<f32>,
}

impl View {
    fn new(head: Matrix34) -> Self {
        let f = SIZE[0] as f32 / 2.0 / (ACROSS_DEG / 2.0).to_radians().tan();
        let mut rgba = vec![0.0; SIZE[0] * SIZE[1] * 4];
        for y in 0..SIZE[1] {
            let k = y as f32 / SIZE[1] as f32;
            for x in 0..SIZE[0] {
                let i = (y * SIZE[0] + x) * 4;
                rgba[i..i + 4].copy_from_slice(&[0.42 - 0.18 * k, 0.46 - 0.2 * k, 0.52 - 0.22 * k, 1.0]);
            }
        }
        Self { head, f, rgba }
    }

    /// A pixel's ray in the room.
    fn ray(&self, x: f32, y: f32) -> V3 {
        let d = [(x - SIZE[0] as f32 / 2.0) / self.f, -(y - SIZE[1] as f32 / 2.0) / self.f, -1.0];
        [0, 1, 2].map(|i| self.head.m[i][0] * d[0] + self.head.m[i][1] * d[1] + self.head.m[i][2] * d[2])
    }

    fn project(&self, p: V3) -> Option<[f32; 2]> {
        let v = sub(p, col(&self.head, 3));
        let (x, y, z) = (dot(v, col(&self.head, 0)), dot(v, col(&self.head, 1)), dot(v, col(&self.head, 2)));
        (z < -0.01).then(|| [SIZE[0] as f32 / 2.0 + self.f * x / -z, SIZE[1] as f32 / 2.0 - self.f * y / -z])
    }

    /// A flat rectangle at `pose` (its x right, y up), `half` metres each way, each pixel from `sample(u, v)` (0..1 across, 0..1
    /// down; premultiplied rgba 0..1, or nothing).
    fn quad(&mut self, pose: &Matrix34, half: [f32; 2], sample: impl Fn(f32, f32) -> Option<[f32; 4]>) {
        let (at, x, y, z) = (col(pose, 3), col(pose, 0), col(pose, 1), col(pose, 2));
        let corners: Vec<Option<[f32; 2]>> = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]].iter().map(|c: &[f32; 2]| self.project([0, 1, 2].map(|i| at[i] + x[i] * half[0] * c[0] + y[i] * half[1] * c[1]))).collect();
        let (x0, x1, y0, y1) = if corners.iter().all(Option::is_some) {
            let c: Vec<[f32; 2]> = corners.into_iter().flatten().collect();
            let lo = |k: usize| c.iter().map(|p| p[k]).fold(f32::MAX, f32::min).floor().max(0.0) as usize;
            let hi = |k: usize, n: usize| (c.iter().map(|p| p[k]).fold(f32::MIN, f32::max).ceil().max(0.0) as usize).min(n);
            (lo(0), hi(0, SIZE[0]), lo(1), hi(1, SIZE[1]))
        } else {
            (0, SIZE[0], 0, SIZE[1])
        };
        let eye = col(&self.head, 3);
        for py in y0..y1 {
            for px in x0..x1 {
                let r = self.ray(px as f32 + 0.5, py as f32 + 0.5);
                let along = dot(r, z);
                if along.abs() < 1e-6 {
                    continue;
                }
                let k = dot(sub(at, eye), z) / along;
                if k <= 0.0 {
                    continue;
                }
                let hit = sub([0, 1, 2].map(|i| eye[i] + r[i] * k), at);
                let (u, v) = (dot(hit, x) / half[0], dot(hit, y) / half[1]);
                if u.abs() > 1.0 || v.abs() > 1.0 {
                    continue;
                }
                if let Some(c) = sample((u + 1.0) / 2.0, (1.0 - v) / 2.0) {
                    let i = (py * SIZE[0] + px) * 4;
                    for ch in 0..3 {
                        self.rgba[i + ch] = c[ch] + self.rgba[i + ch] * (1.0 - c[3]);
                    }
                }
            }
        }
    }

    fn save(&self, path: &Path) -> anyhow::Result<()> {
        let bytes: Vec<u8> = self.rgba.iter().map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8).collect();
        image::save_buffer(path, &bytes, SIZE[0] as u32, SIZE[1] as u32, image::ColorType::Rgba8)?;
        Ok(())
    }
}

/// VRChat's panel as a stand-in, with its marks, and our tools' column on its left (where they lie first).
fn panel(view: &mut View, frame: &Matrix34, unit: f32) {
    let half = [PANEL_SIZE[0] / 2.0, PANEL_SIZE[1] / 2.0];
    let marks = rp::mark_units();
    view.quad(frame, [half[0] * unit, half[1] * unit], |u, v| {
        let at = [(u - 0.5) * PANEL_SIZE[0], (v - 0.5) * PANEL_SIZE[1]];
        let mark = marks.iter().any(|m| (m[0] - at[0]).hypot(m[1] - at[1]) < 7.0);
        let edge = at[0].abs() > half[0] - 3.0 || at[1].abs() > half[1] - 3.0;
        Some(if mark { [0.95, 0.95, 0.95, 1.0] } else if edge { [0.3, 0.32, 0.36, 1.0] } else { [0.1, 0.11, 0.13, 1.0] })
    });
    let middle = -(TILES_START + TILES_REACH) / 2.0 * unit;
    let column = crate::overlay::orbit::camera_reckon::then(frame, &Matrix34 { m: [[1.0, 0.0, 0.0, middle], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]] });
    view.quad(&column, [(TILES_REACH - TILES_START) / 2.0 * unit, half[1] * unit], |_, v| {
        let tile = (v * 3.0).fract();
        (tile > 0.04 && tile < 0.96).then_some([0.16, 0.2, 0.28, 0.85])
    });
}

fn card(view: &mut View, pose: &Matrix34, said: &Said) {
    let (pixels, px, half) = calcheck_guide::card_picture(said);
    view.quad(pose, half, |u, v| {
        let (x, y) = (((u * px[0] as f32) as usize).min(px[0] as usize - 1), ((v * px[1] as f32) as usize).min(px[1] as usize - 1));
        let i = (y * px[0] as usize + x) * 4;
        let a = pixels[i + 3] as f32 / 255.0;
        (a > 0.0).then(|| [pixels[i] as f32 / 255.0, pixels[i + 1] as f32 / 255.0, pixels[i + 2] as f32 / 255.0, a])
    });
}

/// The seconds into a recording of a motion's moment.
fn elapsed(motion: Motion, fast: bool, t: f32) -> f32 {
    motions::READY_S + ((motion as usize - 1) * 2 + usize::from(fast)) as f32 * motions::EACH_S + t
}

/// The card where the rule lays it at `t` into the motion: the rule followed from the motion's start, as the overlay turns.
fn placed(motion: Motion, fast: bool, t: f32, unit: f32) -> Matrix34 {
    let dt = 1.0 / 90.0;
    let mut placing = Placing::default();
    let mut at = [0.0; 2];
    let steps = (t / dt).round() as usize;
    for k in 0..=steps {
        let m = motions::at(motion, fast, k as f32 * dt);
        let look = place::Look::of(&m.head.matrix());
        at = placing.step(place::region(&look, &calcheck_guide::keep_clear_points(&m.panel.matrix(), unit)), dt);
    }
    let m = motions::at(motion, fast, t);
    place::pose(&place::Look::of(&m.head.matrix()), at)
}

fn scene(out: &Path, name: &str, motion: Motion, fast: bool, t: f32) -> anyhow::Result<()> {
    let unit = PANEL_M / PANEL_SIZE[0];
    let m = motions::at(motion, fast, t);
    let (head, frame) = (m.head.matrix(), m.panel.matrix());
    let mut view = View::new(head);
    panel(&mut view, &frame, unit);
    let pose = placed(motion, fast, t, unit);
    let said = Said::at(if motion == Motion::Ready { 3.0 } else { elapsed(motion, fast, t) });
    card(&mut view, &pose, &said);
    let path = out.join(format!("{name}.png"));
    view.save(&path)?;
    let covered = crate::calcheck::diff::marks_covered(&head, &frame, unit, Some(&(pose, calcheck_guide::card_picture(&said).2)));
    println!("{}: {} of VRChat's marks under the card", path.display(), covered); // i18n: not shown (a developer's tool)
    Ok(())
}

pub(super) fn shots(out: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(out)?;
    for (language, tag) in [(Language::En, "en"), (Language::Fr, "fr")] {
        in_language(language, || -> anyhow::Result<()> {
            scene(out, &format!("b1227-guide-ready-{tag}"), Motion::Ready, false, 0.0)?;
            scene(out, &format!("b1227-guide-wrist-flicks-fast-{tag}"), Motion::WristFlicks, true, 4.0)?;
            scene(out, &format!("b1227-guide-head-orbit-fast-{tag}"), Motion::HeadOrbit, true, 4.0)?;
            scene(out, &format!("b1227-guide-both-fast-{tag}"), Motion::Both, true, 4.0)?;
            Ok(())
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    /// The scenes without the app: `CALCHECK_SHOTS=<folder>`.
    #[test]
    #[ignore]
    fn b1227_guide_pictures() {
        super::shots(std::path::Path::new(&std::env::var("CALCHECK_SHOTS").expect("CALCHECK_SHOTS"))).unwrap();
    }
}
