//! Where VRChat's camera panel is, in a few milliseconds, at the moment it opens (batch 1235, row 31): for an avatar without N4N0's marks.
//!
//! `camera_track` measures the panel from its outline with nothing assumed, which takes a second or more a look. At an opening nearly all is known
//! already: how wide the panel is, and that it faces the head with its long side level. Only where it is, is not (what a hand's wrist says of it
//! was 107 mm off once). So both eyes' pictures of one compositor frame are read round where it should be, for VRChat's white X and chevron alone,
//! and the place that puts both of them where both eyes see them is solved for. The check is that same picture: four places seen, three numbers
//! asked, and what does not fit is refused. **A wrong place is worse than none**: the tools then show where the fit has them.

use super::camera_reckon::{facing, then, undone};
use super::camera_reposition::{area_for, on_panel, project};
use super::camera_track::{glyph_pairs, GlyphPair, Mirror, PANEL_SIZE};
use orbiters_openvr::Matrix34;
use std::time::{Duration, Instant};

/// How far from where it should be the panel is looked for, each way (metres).
pub const REACH_M: f32 = 0.16;
/// Further than this from where it should be, it is something else.
const MOST_MOVED_M: f32 = 0.20;
/// What the four places seen may miss the solved panel by: pixels, and a share of how far apart the X and the chevron are (the panel's turn and its
/// width are known within about 2°, 2 %).
const RMS_PX: f32 = 1.5;
const RMS_SHARE: f32 = 0.02;
/// Where the middles of the X and of the chevron are, in the panel's units from the middle of its picture, y down, and how far before it (towards the
/// eyes): measured on eight of VRChat's own pictures (`where_the_glyphs_lie_on_the_panel`). `camera_track`'s flat places only seed its search:
/// they put the panel 20 to 30 mm off here.
const X_AT: [f32; 3] = [-178.8, -89.5, -0.4];
const CHEVRON_AT: [f32; 3] = [-0.4, 105.0, 1.1];
/// How much of what else is always on the panel both eyes together must show round the two (`camera_track`'s support, four at most an eye).
const SUPPORT: usize = 2;
/// Two readings this near are the same place (metres).
pub const AGREE_M: f32 = 0.008;
/// The tools wait this long at most for the picture to say where the panel is; then they show where the fit has it.
pub const WAIT: Duration = Duration::from_millis(500);
/// The picture is read this long from an opening: a panel found late is still glided to.
pub const READ_FOR: Duration = Duration::from_millis(3000);
/// Pictures with more pixels a tangent than this are read at half their size.
const HALVE_OVER: f32 = 1000.0;

/// A part of one eye's picture, RGBA, and where it lies in the whole eye.
#[derive(Clone, Copy)]
pub struct Part<'a> {
    pub rgba: &'a [u8],
    pub width: usize,
    pub height: usize,
    pub from: [f32; 2],
    pub whole: [f32; 2],
}

/// Where the panel should be, how large a unit of it is, and where the head was that it faces (with what turns it from facing it).
#[derive(Clone, Copy, Debug)]
pub struct Expected {
    pub frame: Matrix34,
    pub unit: f32,
    pub faces: Option<([f32; 3], Matrix34)>,
}

impl Expected {
    /// The panel with its middle at `at`.
    fn placed(&self, at: [f32; 3]) -> Matrix34 {
        let mut frame = self.faces.map_or(self.frame, |(head, turn)| then(&facing(at, head), &turn));
        for (row, v) in frame.m.iter_mut().zip(at) {
            row[3] = v;
        }
        frame
    }
}

/// The panel found on both eyes' pictures.
#[derive(Clone, Copy, Debug)]
pub struct Spot {
    pub frame: Matrix34,
    pub rms_px: f32,
    pub moved_m: f32,
    pub support: usize,
}

/// The part of an eye's picture to read.
pub fn area(eye: &Matrix34, mirror: &Mirror, whole: [f32; 2], expected: &Expected) -> Option<[u32; 4]> {
    let pad = REACH_M / expected.unit;
    let (x, y) = (PANEL_SIZE[0] / 2.0 + pad, PANEL_SIZE[1] / 2.0 + pad);
    let corners = [[-x, -y], [x, -y], [x, y], [-x, y]].map(|c| project(eye, mirror, whole, on_panel(&expected.frame, expected.unit, c)));
    let [Some(a), Some(b), Some(c), Some(d)] = corners else { return None };
    let [left, top, w, h] = area_for(&[a, b, c, d], whole, 0.0);
    // Wholly beside the eye's view: nothing to read.
    (w > 64 && h > 64 && (left as f32) < whole[0] && (top as f32) < whole[1]).then_some([left, top, w, h])
}

fn normal(rows: &[([f32; 3], f32)]) -> Option<[f32; 3]> {
    let (mut a, mut b) = ([[0f64; 3]; 3], [0f64; 3]);
    for (r, v) in rows {
        for i in 0..3 {
            b[i] += r[i] as f64 * *v as f64;
            for j in 0..3 {
                a[i][j] += r[i] as f64 * r[j] as f64;
            }
        }
    }
    let det = |m: [[f64; 3]; 3]| m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0]) + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    let d = det(a);
    (d.abs() > 1e-12).then(|| {
        std::array::from_fn(|k| {
            let mut m = a;
            for i in 0..3 {
                m[i][k] = b[i];
            }
            (det(m) / d) as f32
        })
    })
}

/// A glyph of the panel in the room.
fn glyph(frame: &Matrix34, unit: f32, at: [f32; 3]) -> [f32; 3] {
    let flat = on_panel(frame, unit, [at[0], at[1]]);
    std::array::from_fn(|i| flat[i] + frame.m[i][2] * at[2] * unit)
}

/// The place that puts the X and the chevron where both eyes see them (`seen`: each eye's, whole-eye pixels), and what they miss it by.
fn solve(seen: [&GlyphPair; 2], eyes: &[Matrix34; 2], mirrors: &[Mirror; 2], whole: [[f32; 2]; 2], expected: &Expected) -> Option<(Matrix34, f32)> {
    let inverse = [undone(&eyes[0]), undone(&eyes[1])];
    let mut frame = expected.frame;
    // Its turn follows from where it is: a few rounds settle it.
    for _ in 0..4 {
        let mut rows = Vec::with_capacity(8);
        for k in 0..2 {
            for (at, on) in [(seen[k].x, X_AT), (seen[k].chevron, CHEVRON_AT)] {
                let t = mirrors[k].tangent(at[0] / whole[k][0], at[1] / whole[k][1]);
                let i = &inverse[k].m;
                let r = glyph(&frame, expected.unit, on);
                let arm: [f32; 3] = std::array::from_fn(|c| r[c] - frame.m[c][3]);
                // v = I(p + arm): v.x + t.x v.z = 0 and v.y - t.y v.z = 0 (the picture's y runs down).
                for (axis, s) in [(0, t[0]), (1, -t[1])] {
                    let row: [f32; 3] = std::array::from_fn(|c| i[axis][c] + s * i[2][c]);
                    let known = i[axis][3] + s * i[2][3] + (0..3).map(|c| row[c] * arm[c]).sum::<f32>();
                    rows.push((row, -known));
                }
            }
        }
        frame = expected.placed(normal(&rows)?);
    }
    let mut sum = 0.0;
    for k in 0..2 {
        for (at, on) in [(seen[k].x, X_AT), (seen[k].chevron, CHEVRON_AT)] {
            let q = project(&eyes[k], &mirrors[k], whole[k], glyph(&frame, expected.unit, on))?;
            sum += (q[0] - at[0]).powi(2) + (q[1] - at[1]).powi(2);
        }
    }
    Some((frame, (sum / 4.0).sqrt()))
}

/// The panel on both eyes' pictures of one moment, near where it should be; or why not.
pub fn locate(parts: &[Part; 2], eyes: &[Matrix34; 2], mirrors: &[Mirror; 2], expected: &Expected) -> Result<Spot, &'static str> {
    let whole = [parts[0].whole, parts[1].whole];
    let mut seen: [Vec<GlyphPair>; 2] = Default::default();
    let mut apart = [0f32; 2];
    for k in 0..2 {
        let at = |on| project(&eyes[k], &mirrors[k], whole[k], glyph(&expected.frame, expected.unit, on));
        let (Some(x), Some(c)) = (at(X_AT), at(CHEVRON_AT)) else { return Err("the panel's place is behind an eye") }; // i18n: not shown (diagnostics)
        let along = [c[0] - x[0], c[1] - x[1]];
        apart[k] = along[0].hypot(along[1]);
        let halve = whole[k][0] / mirrors[k].spans[0] > HALVE_OVER;
        let p = &parts[k];
        seen[k] = glyph_pairs(p.rgba, p.width, p.height, p.width * 4, halve, along);
        for pair in &mut seen[k] {
            for at in [&mut pair.x, &mut pair.chevron] {
                (at[0], at[1]) = (at[0] + p.from[0], at[1] + p.from[1]);
            }
        }
    }
    if seen.iter().any(Vec::is_empty) {
        return Err("no X and chevron on both eyes"); // i18n: not shown (diagnostics)
    }
    let most = RMS_PX + RMS_SHARE * (apart[0] + apart[1]) / 2.0;
    let origin: [f32; 3] = std::array::from_fn(|i| expected.frame.m[i][3]);
    let mut best: Option<(f32, Spot)> = None;
    let mut why = "the X and chevron of the eyes are not one panel's"; // i18n: not shown (diagnostics)
    for left in &seen[0] {
        for right in &seen[1] {
            let Some((frame, rms_px)) = solve([left, right], eyes, mirrors, whole, expected) else { continue };
            let support = left.support + right.support;
            let moved_m = (0..3).map(|i| (frame.m[i][3] - origin[i]).powi(2)).sum::<f32>().sqrt();
            if rms_px > most {
                continue;
            }
            if support < SUPPORT {
                why = "nothing else of the panel round its X and chevron"; // i18n: not shown (diagnostics)
                continue;
            }
            if moved_m > MOST_MOVED_M {
                why = "too far from where the panel opens"; // i18n: not shown (diagnostics)
                continue;
            }
            let score = rms_px / most - 0.2 * support as f32 - 0.5 * (left.looks + right.looks);
            if best.as_ref().is_none_or(|b| score < b.0) {
                best = Some((score, Spot { frame, rms_px, moved_m, support }));
            }
        }
    }
    best.map(|b| b.1).ok_or(why)
}

/// Two readings of different pictures that say the same place, the second one: what is acted on.
#[derive(Default)]
pub struct Agreeing {
    last: Option<Spot>,
    pub refused: Option<&'static str>,
    pub looks: u32,
}

impl Agreeing {
    pub fn take(&mut self, seen: Result<Spot, &'static str>) -> Option<Spot> {
        self.looks += 1;
        match seen {
            Ok(spot) => {
                let near = self.last.replace(spot).is_some_and(|was| (0..3).map(|i| (was.frame.m[i][3] - spot.frame.m[i][3]).powi(2)).sum::<f32>().sqrt() <= AGREE_M);
                near.then_some(spot)
            }
            Err(why) => {
                self.refused = Some(why);
                None
            }
        }
    }
}

/// What the reader looks for, and until when.
#[derive(Clone, Copy, Debug)]
pub struct Ask {
    pub expected: Expected,
    pub eye_to_head: [Matrix34; 2],
    pub mirrors: [Mirror; 2],
    pub until: Instant,
}

/// One reading: when its picture was taken, what it said, and what it cost (milliseconds: reading the pictures, finding the panel).
#[derive(Clone, Copy, Debug)]
pub struct Reading {
    pub at: Instant,
    pub spot: Result<Spot, &'static str>,
    pub ms: [f32; 2],
}

/// How many threads read the eyes' pictures for an opening now.
static READING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// The eyes' pictures are being read for VRChat's panel: what of ours may lie over it, and needs not be there, keeps away for that moment (batch
/// 1235: the mismatch strip on the watch covered the panel's X in the sandbox, and the panel was never found).
pub fn reading() -> bool {
    READING.load(std::sync::atomic::Ordering::Relaxed) > 0
}

/// Counted in [`READING`] while it lives.
struct Counted;

impl Counted {
    fn new() -> Self {
        READING.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Self
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        READING.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Reads the eyes' pictures for an opening on a thread of its own, one reading a compositor frame, until told to stop or [`Ask::until`]. The pictures
/// go no further than the reading of them.
pub struct Spotter {
    out: std::sync::Arc<std::sync::Mutex<Vec<Reading>>>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Spotter {
    pub fn start(source: orbiters_openvr::compositor::MirrorSource, adapter: Option<u32>, ask: Ask) -> Self {
        let out = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (o, s) = (out.clone(), stop.clone());
        let counted = Counted::new();
        let thread = std::thread::Builder::new()
            .name("camera opening".into()) // i18n: not shown (thread name)
            .spawn(move || {
                let _counted = counted;
                read(source, adapter, ask, &o, &s)
            })
            .ok();
        Self { out, stop, thread }
    }

    pub fn take(&self) -> Vec<Reading> {
        use orbiters_core::locks::*;
        std::mem::take(&mut *self.out.locked())
    }

    pub fn stop(&self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn finished(&self) -> bool {
        self.thread.as_ref().is_none_or(|t| t.is_finished())
    }
}

impl Drop for Spotter {
    fn drop(&mut self) {
        self.stop();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn read(source: orbiters_openvr::compositor::MirrorSource, adapter: Option<u32>, ask: Ask, out: &std::sync::Mutex<Vec<Reading>>, stop: &std::sync::atomic::AtomicBool) {
    use orbiters_core::locks::*;
    let say = |at, spot, ms| out.locked().push(Reading { at, spot, ms });
    let reader = match orbiters_openvr::mirror::EyeReader::new(adapter) {
        Ok(reader) => reader,
        Err(error) => {
            super::super::vr_log::line(&format!("camera opening: no reader for the eyes: {error}")); // i18n: not shown (diagnostics)
            return;
        }
    };
    let mut pictures: [orbiters_openvr::mirror::EyePicture; 2] = Default::default();
    let mut whole: Option<[f32; 2]> = None;
    let mut last = None;
    while !stop.load(std::sync::atomic::Ordering::Relaxed) && Instant::now() < ask.until {
        let index = source.frame_index();
        if index.is_none() || index == last {
            std::thread::sleep(Duration::from_millis(2));
            continue;
        }
        // The head this frame was drawn with: where to look, and what the picture is measured from.
        let head_of = |i: u32| source.frame_timing_of(i).filter(|t| t.hmd_pose.pose_is_valid).map(|t| t.hmd_pose.device_to_absolute);
        let eyes_of = |head: Matrix34| [then(&head, &ask.eye_to_head[0]), then(&head, &ask.eye_to_head[1])];
        let areas = match (whole, index.and_then(head_of)) {
            (None, _) => [Some([0, 0, 8, 8]); 2],
            (Some(size), Some(head)) => {
                let eyes = eyes_of(head);
                let areas = [0, 1].map(|k| area(&eyes[k], &ask.mirrors[k], size, &ask.expected));
                if areas.iter().any(Option::is_none) {
                    last = index;
                    say(Instant::now(), Err("the panel's place is not in both eyes' view"), [0.0; 2]); // i18n: not shown (diagnostics)
                    continue;
                }
                areas
            }
            (Some(_), None) => {
                std::thread::sleep(Duration::from_millis(2));
                continue;
            }
        };
        let began = Instant::now();
        let read = match reader.read_pair_into(source, areas, &mut pictures) {
            Ok(read) => read,
            Err(error) => {
                super::super::vr_log::line(&format!("camera opening: the eyes could not be read: {error}")); // i18n: not shown (diagnostics)
                return;
            }
        };
        if whole.is_none() {
            whole = Some([pictures[0].whole[0] as f32, pictures[0].whole[1] as f32]);
            continue;
        }
        // Not one compositor frame's two eyes (one came between their reads), or its head is not told: read again.
        let Some(head) = read.and_then(head_of) else { continue };
        last = read;
        let read_ms = began.elapsed().as_secs_f32() * 1000.0;
        let found = Instant::now();
        let parts = [0, 1].map(|k| {
            let p = &pictures[k];
            Part { rgba: &p.rgba, width: p.width as usize, height: p.height as usize, from: p.from.map(|v| v as f32), whole: p.whole.map(|v| v as f32) }
        });
        let spot = locate(&parts, &eyes_of(head), &ask.mirrors, &ask.expected);
        say(began, spot, [read_ms, found.elapsed().as_secs_f32() * 1000.0]);
    }
}

#[cfg(test)]
#[path = "panel_spot_tests.rs"]
mod tests;
