//! Measures a film of translations over a room that turns (tools/mac-overlay/check.py --only translate), frame by frame.
//!
//! `cargo run -p orbiters-translate --example translate_film -- <film> <frames folder> <out>`
//!
//! `still <film> <out.png>`: a film's last frame.
//!
//! It reads each frame's number from its squares, so where the camera was and where each sign's words are in that frame, and looks for each translation about there (as it looks at
//! rest). It says how far each was from its words' middle, in pixels of the film, and in which frames a sign showed its own words, or neither.

use anyhow::{bail, Result};
use orbiters_translate::picture::Picture;
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::io::Read as _;
use std::path::Path;

/// The wall in its picture's pixels, how many are a metre, and how far the camera stands from it (game.c has the same).
const WALL: [u32; 2] = [4080, 2040];
const METRE: f32 = 340.0;
const AWAY: f32 = 3.0;
/// A square of a frame's number, in the game's own pixels.
const SQUARE: f32 = 8.0;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [still, taken, out] = &args[..] {
        if still == "still" {
            return last(Path::new(taken), Path::new(out));
        }
    }
    let [taken, frames, out] = &args[..] else { bail!("translate_film <film> <frames folder> <out>") };
    measure(Path::new(taken), Path::new(frames), Path::new(out))
}

/// Where the camera was at a frame of the game's.
#[derive(Clone, Copy, Debug)]
struct Pose {
    yaw: f32,
    pitch: f32,
    right: f32,
    forward: f32,
    written: bool,
}

impl Pose {
    /// Where a point of the wall (its picture's pixels) is in the film.
    fn to_film(self, p: [f32; 2], size: [u32; 2]) -> Option<[f32; 2]> {
        let (x, y, z) = ((p[0] + 0.5 - WALL[0] as f32 / 2.0) / METRE - self.right, (WALL[1] as f32 / 2.0 - p[1] - 0.5) / METRE, AWAY - self.forward);
        let ((sy, cy), (sp, cp)) = (self.yaw.sin_cos(), self.pitch.sin_cos());
        let (x, z) = (x * cy - z * sy, x * sy + z * cy);
        let (y, z) = (y * cp - z * sp, y * sp + z * cp);
        let f = size[1] as f32 / 2.0 / (std::f32::consts::PI / 6.0).tan();
        (z > 0.05).then(|| [size[0] as f32 / 2.0 + x / z * f - 0.5, size[1] as f32 / 2.0 - y / z * f - 0.5])
    }
}

struct Taken {
    at: f64,
    number: u64,
    planes: Vec<u8>,
}

fn luma(t: &Taken, size: [u32; 2], x: f32, y: f32) -> Option<f32> {
    let (w, h) = (size[0] as usize, size[1] as usize);
    if x < 0.0 || y < 0.0 || x >= (w - 1) as f32 || y >= (h - 1) as f32 {
        return None;
    }
    let (ix, iy, ax, ay) = (x as usize, y as usize, x.fract(), y.fract());
    let at = |x: usize, y: usize| f32::from(t.planes[y * w + x]);
    Some((at(ix, iy) * (1.0 - ax) + at(ix + 1, iy) * ax) * (1.0 - ay) + (at(ix, iy + 1) * (1.0 - ax) + at(ix + 1, iy + 1) * ax) * ay)
}

/// The number in a frame's squares.
fn number(t: &Taken, size: [u32; 2], k: f32) -> Option<u64> {
    let bit = |i: u32| luma(t, size, (i as f32 + 0.5) * SQUARE * k, size[1] as f32 - SQUARE * k / 2.0).map(|v| v > 125.0);
    if !bit(0)? || bit(1)? {
        return None;
    }
    let mut n = 0;
    for i in 0..24 {
        n |= u64::from(bit(i + 2)?) << i;
    }
    Some(n)
}

/// A part of a film's frame, in grey.
#[derive(Clone)]
struct Part {
    w: usize,
    h: usize,
    px: Vec<f32>,
}

/// How far from where its text is a translation is looked for, in the film's pixels.
const AROUND: i32 = 60;
/// How much larger or smaller than at rest it may be drawn: read again from nearer or farther, it is laid out again.
const SCALES: [f32; 5] = [1.0, 0.94, 1.06, 0.88, 1.12];

/// ...and along what slant: a line read where the view saw its wall from the side.
const SLANTS: [f32; 5] = [0.0, 0.05, -0.05, 0.1, -0.1];

/// The part of `t` about `middle`, `w` x `h` pixels each `k` of the film's wide.
fn part(t: &Taken, size: [u32; 2], middle: [f32; 2], [w, h]: [usize; 2], k: f32, slant: f32) -> Option<Part> {
    let mut px = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let dx = (x as f32 - w as f32 / 2.0) * k;
            px.push(luma(t, size, middle[0] + dx, middle[1] + (y as f32 - h as f32 / 2.0) * k + dx * slant)?);
        }
    }
    Some(Part { w, h, px })
}

/// How alike `like` is to the part of `f` (larger by [`AROUND`] on each side) `off` from its middle: 1 alike, 0 nothing in common.
fn alike(f: &Part, like: &Part, off: [i32; 2], step: usize) -> f32 {
    let (mut n, mut sa, mut sb, mut aa, mut bb, mut ab) = (0.0f32, 0.0, 0.0, 0.0, 0.0, 0.0);
    for y in (0..like.h).step_by(step) {
        for x in (0..like.w).step_by(step) {
            let v = f.px[(y as i32 + AROUND + off[1]) as usize * f.w + (x as i32 + AROUND + off[0]) as usize];
            let u = like.px[y * like.w + x];
            (n, sa, sb, aa, bb, ab) = (n + 1.0, sa + u, sb + v, aa + u * u, bb + v * v, ab + u * v);
        }
    }
    let (va, vb) = (aa - sa * sa / n, bb - sb * sb / n);
    if va < 1.0 || vb < 1.0 { 0.0 } else { (ab - sa * sb / n) / (va * vb).sqrt() }
}

/// Where `like` is best found about `middle`, in the film's pixels from there, and how alike.
fn found(t: &Taken, size: [u32; 2], middle: [f32; 2], like: &Part) -> Option<([f32; 2], f32)> {
    let mut best = ([0.0; 2], -1.0);
    for (k, slant) in SLANTS.into_iter().flat_map(|s| SCALES.map(|k| (k, s))) {
        let around = 2 * AROUND as usize;
        let Some(f) = part(t, size, middle, [like.w + around, like.h + around], k, slant) else { continue };
        let mut at = ([0, 0], alike(&f, like, [0, 0], 2));
        if at.1 < 0.9 {
            for y in (-AROUND..=AROUND).step_by(4) {
                for x in (-AROUND..=AROUND).step_by(4) {
                    let v = alike(&f, like, [x, y], 4);
                    if v > at.1 {
                        at = ([x, y], v);
                    }
                }
            }
            at.1 = alike(&f, like, at.0, 2);
        }
        for step in [2, 1, 1] {
            let c = at.0;
            for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1), (-1, -1), (1, 1), (-1, 1), (1, -1)] {
                let o = [c[0] + dx * step, c[1] + dy * step];
                if o.iter().all(|v| v.abs() <= AROUND) {
                    let v = alike(&f, like, o, 2);
                    if v > at.1 {
                        at = (o, v);
                    }
                }
            }
        }
        if at.1 > best.1 {
            best = ([at.0[0] as f32 * k, at.0[1] as f32 * k + at.0[0] as f32 * k * slant], at.1);
        }
        if best.1 > 0.9 {
            break;
        }
    }
    (best.1 > -1.0).then_some(best)
}

/// The sign's own words laid flat, `w` x `h` of the wall's pixels.
fn flat(t: &Taken, size: [u32; 2], pose: Pose, area: [f32; 4]) -> Option<Part> {
    let (w, h) = (area[2] as usize, area[3] as usize);
    let mut px = Vec::with_capacity((w + 2 * AROUND as usize) * (h + 2 * AROUND as usize));
    for y in 0..h {
        for x in 0..w {
            let p = pose.to_film([area[0] + x as f32, area[1] + y as f32], size)?;
            px.push(luma(t, size, p[0], p[1])?);
        }
    }
    Some(Part { w, h, px })
}

/// How alike two parts of the same size are.
fn same(a: &Part, b: &Part) -> f32 {
    let n = a.px.len().min(b.px.len()) as f32;
    let (ma, mb) = (a.px.iter().sum::<f32>() / n, b.px.iter().sum::<f32>() / n);
    let (mut aa, mut bb, mut ab) = (0.0f32, 0.0, 0.0);
    for (u, v) in a.px.iter().zip(&b.px) {
        (aa, bb, ab) = (aa + (u - ma).powi(2), bb + (v - mb).powi(2), ab + (u - ma) * (v - mb));
    }
    if aa < 1.0 || bb < 1.0 { 0.0 } else { ab / (aa * bb).sqrt() }
}

fn rgba(planes: &[u8], size: [u32; 2]) -> Vec<u8> {
    let (w, h) = (size[0] as usize, size[1] as usize);
    let mut out = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            let c = w * h + (y / 2) * w + (x & !1);
            let (l, u, v) = ((f32::from(planes[y * w + x]) - 16.0) * 1.164, f32::from(planes[c]) - 128.0, f32::from(planes[c + 1]) - 128.0);
            // (the display's film is in BT.709)
            out.extend([l + 1.793 * v, l - 0.213 * u - 0.533 * v, l + 2.112 * u].map(|c| c.round().clamp(0.0, 255.0) as u8));
            out.push(255);
        }
    }
    out
}

fn next(file: &mut impl std::io::Read, size: [u32; 2]) -> Result<Option<Taken>> {
    let mut at = [0u8; 8];
    if file.read_exact(&mut at).is_err() {
        return Ok(None);
    }
    let mut planes = vec![0u8; (size[0] * size[1] * 3 / 2) as usize];
    if file.read_exact(&mut planes).is_err() {
        return Ok(None);
    }
    Ok(Some(Taken { at: f64::from_le_bytes(at), number: 0, planes }))
}

fn last(taken: &Path, out: &Path) -> Result<()> {
    let mut file = std::io::BufReader::new(std::fs::File::open(taken)?);
    let mut h = [0u8; 8];
    file.read_exact(&mut h)?;
    let size = [u32::from_le_bytes(h[..4].try_into()?), u32::from_le_bytes(h[4..].try_into()?)];
    let mut frame = None;
    while let Some(t) = next(&mut file, size)? {
        frame = Some(t);
    }
    let Some(frame) = frame else { bail!("no frame in it") };
    Picture { width: size[0], height: size[1], rgba: rgba(&frame.planes, size) }.save_png(out)
}

/// Where a sign's words are in the film: their middle, and as large as they show with a little around them.
fn screen_area(pose: Pose, area: [f32; 4], size: [u32; 2]) -> Option<([f32; 2], [usize; 2])> {
    let c = pose.to_film([area[0] + area[2] / 2.0, area[1] + area[3] / 2.0], size)?;
    let (a, b) = (pose.to_film([area[0], area[1]], size)?, pose.to_film([area[0] + area[2], area[1] + area[3]], size)?);
    Some((c, [(b[0] - a[0]) as usize + 6, (b[1] - a[1]) as usize + 6]))
}

fn percentile(v: &mut [f32], q: f32) -> f32 {
    v.sort_by(f32::total_cmp);
    v.get(((v.len() as f32 - 1.0) * q).round().max(0.0) as usize).copied().unwrap_or(f32::NAN)
}

/// Reads a film: `<out>/frames.csv` (each frame, each sign), and a line of JSON for each sign on the standard output. `<out>/marks.txt`, when there, names times of the film
/// (`name from to`, seconds of its clock) to count apart.
fn measure(taken: &Path, frames: &Path, out: &Path) -> Result<()> {
    std::fs::create_dir_all(out)?;
    let mut poses: HashMap<u64, Pose> = HashMap::new();
    for line in std::fs::read_to_string(frames.join("poses.txt"))?.lines() {
        let v: Vec<f64> = line.split_whitespace().filter_map(|v| v.parse().ok()).collect();
        if let [n, yaw, pitch, right, forward, written, _] = v[..] {
            poses.insert(n as u64, Pose { yaw: yaw as f32, pitch: pitch as f32, right: right as f32, forward: forward as f32, written: written > 0.0 });
        }
    }
    let areas: Vec<(String, [f32; 4])> = std::fs::read_to_string(frames.join("signs.txt"))?
        .lines()
        .filter_map(|l| {
            let mut w = l.split_whitespace();
            let name = w.next()?.to_string();
            let v: Vec<f32> = w.filter_map(|v| v.parse().ok()).collect();
            Some((name, v.try_into().ok()?))
        })
        .collect();
    let game: Vec<f32> = std::fs::read_to_string(frames.join("size.txt"))?.split_whitespace().filter_map(|v| v.parse().ok()).collect();
    let marks: Vec<(String, f64, f64)> = std::fs::read_to_string(out.join("marks.txt"))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| {
            let w: Vec<&str> = l.split_whitespace().collect();
            Some((w.first()?.to_string(), w.get(1)?.parse().ok()?, w.get(2)?.parse().ok()?))
        })
        .collect();
    let still = |name: &str| marks.iter().find(|m| m.0 == name).cloned();
    let (Some(own), Some(translated)) = (still("own"), still("translated")) else { bail!("marks.txt says when the signs showed their own words (own) and their translations (translated), at rest") }; // i18n: not shown
    let mut head = [0u8; 8];
    let open = || -> Result<_> {
        let mut file = std::io::BufReader::with_capacity(1 << 24, std::fs::File::open(taken)?);
        let mut h = [0u8; 8];
        file.read_exact(&mut h)?;
        Ok((file, h))
    };
    let (mut file, h) = open()?;
    head.copy_from_slice(&h);
    let size = [u32::from_le_bytes(head[..4].try_into()?), u32::from_le_bytes(head[4..].try_into()?)];
    let k = size[0] as f32 / game[0];
    // What each sign looks like at rest, with its own words and translated: the mean of those times' frames.
    let mut looks: Vec<[Option<(Part, f32)>; 2]> = areas.iter().map(|_| [None, None]).collect();
    let (mut lost, mut all) = (0, 0);
    let mut shots: BTreeMap<u64, bool> = BTreeMap::new();
    while let Some(mut t) = next(&mut file, size)? {
        all += 1;
        let Some(n) = number(&t, size, k) else {
            lost += 1;
            continue;
        };
        t.number = n;
        shots.insert(n, true);
        let Some(pose) = poses.get(&n) else { continue };
        for (which, mark) in [&own, &translated].into_iter().enumerate() {
            if t.at >= mark.1 && t.at <= mark.2 {
                for (i, (_, area)) in areas.iter().enumerate() {
                    let seen = if which == 0 { flat(&t, size, *pose, *area) } else { screen_area(*pose, *area, size).and_then(|(c, wh)| part(&t, size, c, wh, 1.0, 0.0)) };
                    if let Some(f) = seen {
                        match &mut looks[i][which] {
                            Some((sum, n)) => {
                                sum.px.iter_mut().zip(&f.px).for_each(|(a, b)| *a += b);
                                *n += 1.0;
                            }
                            none => *none = Some((f, 1.0)),
                        }
                    }
                }
            }
        }
    }
    let looks: Vec<[Option<Part>; 2]> = looks
        .into_iter()
        .map(|l| {
            l.map(|l| {
                l.map(|(mut f, n)| {
                    f.px.iter_mut().for_each(|v| *v /= n);
                    f
                })
            })
        })
        .collect();
    for (i, (name, _)) in areas.iter().enumerate() {
        for (which, kind) in ["own", "translated"].into_iter().enumerate() {
            if let Some(f) = &looks[i][which] {
                let rgba = f.px.iter().flat_map(|v| [*v as u8, *v as u8, *v as u8, 255]).collect();
                Picture { width: f.w as u32, height: f.h as u32, rgba }.save_png(&out.join(format!("{name}-{kind}.png")))?;
            }
        }
    }
    println!("{}", serde_json::json!({ "film": { "frames": all, "without_a_number": lost, "game_frames_seen": shots.len() } }));
    // Every frame, every sign.
    let mut csv = String::from("time,number,sign,state,dx,dy,like,own\n"); // i18n: not shown
    let mut said: BTreeMap<(String, String), (Vec<f32>, [u32; 3], u32)> = BTreeMap::new();
    let (mut file, _) = open()?;
    let mut number_was = 0;
    let mut late: BTreeMap<String, Vec<f32>> = BTreeMap::new();
    while let Some(t) = next(&mut file, size)? {
        let Some(n) = number(&t, size, k) else { continue };
        let Some(pose) = poses.get(&n) else { continue };
        let mark = marks.iter().rev().find(|m| t.at >= m.1 && t.at <= m.2).map_or("other", |m| m.0.as_str()); // i18n: not shown
        // (each sign on a thread of its own: this is most of the time)
        let seen: Vec<Option<([f32; 2], f32, f32)>> = std::thread::scope(|s| {
            let (t, looks) = (&t, &looks);
            let work: Vec<_> = areas
                .iter()
                .enumerate()
                .map(|(i, (_, area))| {
                    s.spawn(move || {
                        let [Some(own), Some(like)] = &looks[i] else { return None };
                        let ((c, _), f) = screen_area(*pose, *area, size).zip(flat(t, size, *pose, *area))?;
                        let was = same(&f, own);
                        let (d, is) = if was > 0.9 { ([0.0; 2], 0.0) } else { found(t, size, c, like)? };
                        Some((d, is, was))
                    })
                })
                .collect();
            work.into_iter().map(|w| w.join().unwrap_or(None)).collect()
        });
        for ((name, _), seen) in areas.iter().zip(seen) {
            let Some((d, is, was)) = seen else { continue };
            let state = if !pose.written { "blank" } else if was > 0.9 && was > is { "own" } else if is > 0.6 { "translated" } else { "neither" };
            writeln!(csv, "{:.4},{n},{name},{state},{:.1},{:.1},{is:.3},{was:.3}", t.at, d[0], d[1])?;
            let e = said.entry((mark.to_string(), name.clone())).or_default();
            match state {
                "translated" => {
                    e.0.push(d[0].hypot(d[1]));
                    e.1[0] += 1;
                    if n != number_was {
                        late.entry(mark.to_string()).or_default().push(d[0].hypot(d[1]));
                    }
                }
                "own" => e.1[1] += 1,
                "neither" => e.1[2] += 1,
                _ => e.2 += 1,
            }
        }
        number_was = n;
    }
    std::fs::write(out.join("frames.csv"), csv)?;
    for ((mark, name), (mut off, [translated, own, neither], _)) in said {
        if translated + own + neither > 0 {
            println!("{}", serde_json::json!({ "mark": mark, "sign": name, "translated": translated, "own": own, "neither": neither, "off_px_of_film": { "median": percentile(&mut off, 0.5), "p95": percentile(&mut off, 0.95), "most": percentile(&mut off, 1.0) } }));
        }
    }
    for (mark, mut v) in late {
        println!("{}", serde_json::json!({ "mark": mark, "frames_with_a_new_view": v.len(), "off_px_of_film": { "median": percentile(&mut v, 0.5), "p95": percentile(&mut v, 0.95) } }));
    }
    // Pictures to look at: each frame of the first second of each movement, small, and one a second whole.
    let (mut file, _) = open()?;
    let mut counts: HashMap<String, u32> = HashMap::new();
    while let Some(t) = next(&mut file, size)? {
        let Some(m) = marks.iter().rev().find(|m| t.at >= m.1 && t.at <= m.2) else { continue };
        let c = counts.entry(m.0.clone()).or_default();
        if *c < 120 && (*c % 4 == 0) {
            let p = Picture { width: size[0], height: size[1], rgba: rgba(&t.planes, size) };
            p.save_png(&out.join(format!("film-{}-{:03}.png", m.0, c)))?;
        }
        *c += 1;
    }
    Ok(())
}
