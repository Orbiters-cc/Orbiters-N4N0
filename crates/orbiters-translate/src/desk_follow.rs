//! Translations kept on their text in VRChat's desktop view, frame by frame (batch 1206; [`crate::follow`] alone before).
//!
//! Each frame of VRChat's window: the view's turn is measured on the whole picture ([`ViewTracker`]); each line shown has a
//! direction in the world (its text's, from the look that read it), which the turn carries to where the line is now; its
//! picture (cut from that look) is then looked for in a small part about there ([`follow::locate`]) and, found, its
//! direction is set from where it was found (walking moves near text more than far, which no turn tells). So:
//!
//! - a line is where its text is at any speed of the mouse: the turn moves it, its picture only corrects by a few pixels;
//! - a line not found for a moment (a flick, someone walking past) stays where the turn puts it; only once it has not been
//!   found for [`MISS_HIDE_S`] while in view does its translation fade (its text went, changed or is hidden);
//! - a line out of view keeps its direction: turning back, it is where it was, and is looked for there.

use crate::follow::{self, Gray};
use crate::geometry::V3;
use crate::view_track::{Lens, Pose, Step, ViewTracker};
use std::sync::Arc;

/// In view and not found for this long (seconds), a line's translation fades: its text went, changed or is covered.
pub const MISS_HIDE_S: f64 = 0.3;
/// In view and not found for this long, its picture is let go until a look reads the line again.
pub const GIVE_UP_S: f64 = 2.0;
/// About a line, the part of the look its picture is cut from (pixels a side): some of what surrounds it, for texture.
pub const MARGIN: f32 = 6.0;
/// Found less alike than this, a line's picture is cut again from the next look that reads it (walking up to text, it grows).
const RECUT_BELOW: f32 = 0.85;
/// [`DeskFollower::walks`]: a line found less alike than this is also looked for a step larger and smaller; one not found [`FAR_AFTER`] times is also looked for in much of the picture, one a frame, at the
/// next of [`SIZES`] each time (of what the last one found so had come to), and has to be more alike there.
const RESIZE_BELOW: f32 = 0.92;
const RESIZE: f32 = 1.04;
const FAR_AFTER: u32 = 3;
const FAR_TRUSTED: f32 = 0.8;
const FAR_NEARLY: f32 = 0.5;
/// ...within this much of the picture's width and height to each side of where the turn has it.
const FAR: [f32; 2] = [0.35, 0.2];
/// Looked for so this often without being found (its text is gone, or out of the view), it waits for the next look.
const FAR_MOST: usize = 24;
const SIZES: [f32; 11] = [1.0, 1.04, 0.96, 1.08, 0.925, 1.125, 0.89, 1.17, 0.855, 1.22, 0.82];

/// A look, as the follower needs it: its number, its picture in grey, the lines (tracks) read in it, and the view it was
/// taken with.
#[derive(Clone, Debug)]
pub struct LookRef {
    pub no: u64,
    pub gray: Gray,
    pub read: Vec<u64>,
    pub pose: Pose,
    pub lens: Lens,
}

/// A line to follow: its track, its middle's direction in the world, its size in the pictures (pixels).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    pub track: u64,
    pub dir: V3,
    pub size: [f32; 2],
}

/// Where a line followed is now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LineNow {
    pub track: u64,
    /// Its middle's direction in the world.
    pub dir: V3,
    /// When it was last found (seconds, the frames' clock).
    pub seen_at: Option<f64>,
    /// Its middle is in the picture, and all of its picture too (`!clipped`: else it cannot be looked for).
    pub in_view: bool,
    pub clipped: bool,
    /// Looked for so often since it was last found, and not found (0: found, or not looked for: others' turn, a fast turn, or the look's picture ends too close to it).
    pub missed: u32,
    pub score: f32,
    /// How many pixels its size's width is now, walked up to and turned ([`DeskFollower::walks`]; else as the look had it).
    pub wide: f32,
}

impl LineNow {
    /// Whether its translation shows at `t` (the frame's time): in view, and found lately; partly out of the picture (where
    /// it cannot be looked for), found within a second.
    pub fn shows(&self, t: f64) -> bool {
        let since = self.seen_at.map_or(f64::MAX, |s| t - s);
        self.in_view && if self.clipped { since < 1.0 } else { since < MISS_HIDE_S }
    }
}

/// The view at a frame and each line followed.
#[derive(Clone, Debug, Default)]
pub struct ViewNow {
    /// The frame's time (seconds).
    pub t: f64,
    pub pose: Pose,
    /// Radians a second.
    pub rate: [f32; 2],
    /// Optical `[dyaw, dpitch]` measured between the previous frame and this one (radians).
    pub opt_delta: [f32; 2],
    pub lens: Option<Lens>,
    pub step: Step,
    pub lines: Vec<LineNow>,
    /// Per-line NCC budget statistics for this frame (diagnostics/flight recorder).
    pub ncc_ran: u32,
    pub ncc_hit: u32,
    /// Whoever plays walked since the look (the lines found lie as after a walk and no turn): what only the turn carries is elsewhere ([`DeskFollower::walks`]).
    pub walked: bool,
}

impl ViewNow {
    pub fn line(&self, track: u64) -> Option<&LineNow> {
        self.lines.iter().find(|l| l.track == track)
    }

    /// The view at `t` (a presentation's time), moved on at its speed from the frame, at most `most` seconds.
    pub fn pose_at(&self, t: f64, most: f64) -> Pose {
        self.pose.ahead(self.rate, (t - self.t).clamp(0.0, most) as f32)
    }
}

#[derive(Clone, Debug)]
struct Line {
    track: u64,
    /// The look its picture is taken from, its middle's direction and its size there.
    from: Arc<LookRef>,
    from_dir: V3,
    size: [f32; 2],
    dir: V3,
    seen_at: Option<f64>,
    /// Its first frame.
    since: f64,
    /// How far its middle moved on its own (not by the turn: walking), pixels a second.
    drift: [f32; 2],
    score: f32,
    in_view: bool,
    clipped: bool,
    /// Its size now, of the look's, and how often it was looked for far off ([`DeskFollower::walks`]).
    scale: f32,
    far: usize,
    /// What of the turn since its look was none: found far off, it was a walk that moved it, and its picture is as the look has it.
    aside: Pose,
    /// Which of what it may look like now is tried next.
    other: u8,
    /// Its picture taken anew: the other sizes and turns it may be seen at.
    or: Option<[(f32, Pose); 2]>,
    /// Looked for so often in a row and not found (a fast turn's frames, which look for no line, lose none).
    missed: u32,
    /// When it was last looked for.
    looked: f64,
}

/// A line's own drift (pixels a second) after it was found at `centre` where the turn and its drift put it (`predicted`), at `t`;
/// it was last found at `seen_at`. What it is off by built up since then: with a budget of looks a frame shared among many
/// lines (6 of 40: each found every 7th frame), dividing by one frame's time (as before batch 1227) took the drift 7 times too
/// far each time it was found, and a walk past near text swung it from side to side.
pub fn drift_update(drift: [f32; 2], centre: [f32; 2], predicted: [f32; 2], seen_at: Option<f64>, t: f64) -> [f32; 2] {
    let Some(elapsed) = seen_at.map(|s| (t - s) as f32).filter(|e| *e > 1e-3 && *e < 0.25) else {
        return [0.0; 2];
    };
    let d = [(centre[0] - predicted[0]) / elapsed, (centre[1] - predicted[1]) / elapsed];
    let mut out = [drift[0] + 0.5 * d[0], drift[1] + 0.5 * d[1]];
    let most = 2000.0f32;
    let n = out[0].hypot(out[1]);
    if n > most {
        out = [out[0] * most / n, out[1] * most / n];
    }
    out
}

/// The follower: the view's turn and each line, frame by frame.
#[derive(Clone, Debug)]
pub struct DeskFollower {
    pub view: ViewTracker,
    lines: Vec<Line>,
    last_t: Option<f64>,
    /// Round-robin cursor bounding per-line NCC work when many lines are in view.
    ncc_cursor: usize,
    /// Whoever plays walks while a look is read, and nothing but the frames tells it (a Mac's desktop): a line is looked for at the sizes it may have come to, and one just read in much of the picture.
    pub walks: bool,
    /// The size (of the look's) the last line looked for far off was found at, and how many were looked for since.
    far_size: (f32, usize),
    look_no: u64,
}

/// A line's picture as the view turned to `rows` sees it: the look's pixels carried through the turn between the two (exact
/// for a turn: a wide view stretches text by a third towards its sides, which a picture cut once no longer matches), about
/// where the turn alone puts the line's middle as the look read it. The picture, its corner (whole pixels of the frame) and
/// that middle. `None` when it is not wholly in the look's picture, or behind the view.
/// `scale`: its size of the look's (walked up to it, it grew).
fn warp(from: &LookRef, from_dir: V3, size: [f32; 2], lens: &Lens, rows: &[[f32; 3]; 3], scale: f32) -> Option<(Gray, [f32; 2], [f32; 2])> {
    let (w, h) = (((size[0] + 2.0 * MARGIN) * scale).round() as u32, ((size[1] + 2.0 * MARGIN) * scale).round() as u32);
    if w < 8 || h < 8 || w > 2000 || h > 600 {
        return None;
    }
    let centre = lens.project(rows, from_dir)?;
    let corner = [(centre[0] - w as f32 / 2.0).round(), (centre[1] - h as f32 / 2.0).round()];
    let from_rows = from.pose.rows();
    // Whether the turn is so small that the look's own pixels serve (the picture as cut, no resampling's blur).
    let same = scale == 1.0 && from.lens == *lens && rows.iter().flatten().zip(from_rows.iter().flatten()).all(|(a, b)| (a - b).abs() < 1e-6);
    if same {
        if corner[0] < 0.0 || corner[1] < 0.0 || corner[0] + w as f32 > from.gray.w as f32 || corner[1] + h as f32 > from.gray.h as f32 {
            return None;
        }
        return Some((from.gray.cut([corner[0] as u32, corner[1] as u32, w, h]), corner, centre));
    }
    let mut px = Vec::with_capacity((w * h) as usize);
    let (fw, fh) = (from.gray.w as f32, from.gray.h as f32);
    // `from.lens.project(&from_rows, lens.direction(rows, at))` for each pixel, what is the same for all of them worked out once.
    let (f, from_f) = (lens.f(), from.lens.f());
    let turned: [[f32; 3]; 3] = std::array::from_fn(|j| std::array::from_fn(|k| (0..3).map(|i| from_rows[i][j] * rows[i][k]).sum()));
    for y in 0..h {
        for x in 0..w {
            let at = [corner[0] + x as f32 + 0.5, corner[1] + y as f32 + 0.5];
            let at = if scale == 1.0 { at } else { [centre[0] + (at[0] - centre[0]) / scale, centre[1] + (at[1] - centre[1]) / scale] };
            let c = [(at[0] - lens.size[0] * 0.5) / f, -(at[1] - lens.size[1] * 0.5) / f, -1.0];
            let c = turned.map(|m| m[0] * c[0] + m[1] * c[1] + m[2] * c[2]);
            if c[2] > -1e-3 {
                return None;
            }
            let q = [from.lens.size[0] * 0.5 + from_f * c[0] / -c[2], from.lens.size[1] * 0.5 - from_f * c[1] / -c[2]];
            if q[0] < 0.5 || q[1] < 0.5 || q[0] > fw - 0.5 || q[1] > fh - 0.5 {
                return None;
            }
            px.push(from.gray.sample(q[0] - 0.5, q[1] - 0.5).round() as u8);
        }
    }
    Some((Gray { w, h, px }, corner, centre))
}

/// How many pixels wide a line `width` pixels across in a look is in the view turned to `pose` (a wide view stretches text towards its sides).
fn width_seen(look: &LookRef, dir: V3, width: f32, lens: &Lens, pose: &Pose) -> f32 {
    let (rows, now) = (look.pose.rows(), pose.rows());
    let end = |by: f32| {
        let c = look.lens.project(&rows, dir)?;
        lens.project(&now, look.lens.direction(&rows, [c[0] + by * width, c[1]]))
    };
    end(-0.5).zip(end(0.5)).map_or(width, |(a, b)| (a[0] - b[0]).hypot(a[1] - b[1]))
}

impl DeskFollower {
    /// For a window of `size` pixels, its turns measured on pictures `scale` times smaller.
    pub fn new(size: [u32; 2], scale: f32) -> Self {
        Self { view: ViewTracker::new(size, scale), lines: Vec::new(), last_t: None, ncc_cursor: 0, walks: false, far_size: (1.0, 0), look_no: 0 }
    }

    /// No line followed any more (a menu up); the view is still followed.
    pub fn forget_lines(&mut self) {
        self.lines.clear();
    }

    /// Step 1 of a frame: measures the frame-to-frame optical turn `[dyaw, dpitch]` (radians),
    /// optionally seeded by a mouse-predicted `prior_delta`.
    pub fn step_view(&mut self, small: &Gray, t: f64, prior_delta: Option<[f32; 2]>) -> (Step, [f32; 2], Lens) {
        let step = self.view.step_with_prior(small, t, prior_delta);
        (step, self.view.last_delta(), self.view.lens())
    }

    /// Step 2 of a frame: updates per-line directions (parallax / walking) in the caller's authoritative
    /// world `pose` and `lens` (unified fused mouse+optical coordinate frame).
    #[allow(clippy::too_many_arguments)]
    pub fn track_lines(
        &mut self,
        step: Step,
        opt_delta: [f32; 2],
        pose: Pose,
        lens: Lens,
        t: f64,
        fast_turn: bool,
        ncc_budget: Option<usize>,
        tight_reach: bool,
        look: Option<&Arc<LookRef>>,
        targets: &[Target],
        read: &mut dyn FnMut(&[[u32; 4]]) -> Vec<Option<Gray>>,
    ) -> ViewNow {
        let dt = self.last_t.map_or(0.0, |l| (t - l).clamp(0.0, 0.25)) as f32;
        self.last_t = Some(t);
        let rows = pose.rows();
        let size = self.view.size();
        // The lines wanted: kept, taken from the look that read them, or from a newer one when they were found less alike
        // (grown as the view walked up to them) or lost.
        let mut kept = std::mem::take(&mut self.lines);
        // (at the edge of a look, what surrounds a line is cut off, and its picture with it)
        let holds = |look: &LookRef, l: &Target| {
            look.lens
                .project(&look.pose.rows(), l.dir)
                .is_some_and(|p| (0..2).all(|a| (p[a] - look.lens.size[a] / 2.0).abs() + l.size[a] / 2.0 + MARGIN + 2.0 < look.lens.size[a] / 2.0))
        };
        let wide = |l: &Line| {
            let was = Pose { yaw: pose.yaw - l.aside.yaw, pitch: pose.pitch - l.aside.pitch };
            width_seen(&l.from, l.from_dir, l.size[0], &lens, &was) * l.scale
        };
        for target in targets {
            let had = kept.iter().position(|l| l.track == target.track).map(|i| kept.swap_remove(i));
            let readable = look.filter(|l| l.read.contains(&target.track));
            let line = match (had, readable) {
                (Some(l), Some(look))
                    if look.no > l.from.no
                        && if self.walks {
                            // (at the picture's edge or out of it, it is not looked for: where the turn put it, a walk makes wrong, and the look knows better)
                            let unsought = l.clipped || !l.in_view;
                            l.seen_at.is_none_or(|s| unsought && t - s > MISS_HIDE_S && holds(look, target)) || l.missed >= FAR_AFTER
                        } else {
                            l.score < RECUT_BELOW || l.seen_at.is_none_or(|s| t - s > MISS_HIDE_S)
                        } =>
                {
                    Some(Line {
                        from: look.clone(),
                        from_dir: target.dir,
                        size: target.size,
                        dir: target.dir,
                        seen_at: None,
                        score: 1.0,
                        drift: [0.0; 2],
                        scale: 1.0,
                        far: 0,
                        aside: Pose::default(),
                        or: None,
                        missed: 0,
                        looked: f64::MIN,
                        ..l
                    })
                }
                // Walking, its picture is always the newest look's, at the size it has now: one that was followed at a wrong place is not found there with it.
                (Some(l), Some(look)) if self.walks && look.no > l.from.no && holds(look, target) => {
                    // Its width now, and what a turn since the look alone, or a walk alone, makes of the new picture, or the size it was just read at (what it was thought to be is
                    // not always so, and at rest a wrong size would outlive every look): whichever is most alike when it is looked for next is so.
                    let wide = wide(&l);
                    let scale = wide / width_seen(look, target.dir, target.size[0], &lens, &pose).max(1.0);
                    let walked = Pose { yaw: pose.yaw - look.pose.yaw, pitch: pose.pitch - look.pose.pitch };
                    let or = Some([(wide / target.size[0].max(1.0), walked), (1.0, Pose::default())]);
                    Some(Line { from: look.clone(), from_dir: target.dir, size: target.size, scale, far: 0, aside: Pose::default(), or, ..l })
                }
                (Some(l), _) => Some(l),
                (None, Some(look)) => Some(Line {
                    track: target.track,
                    from: look.clone(),
                    from_dir: target.dir,
                    size: target.size,
                    dir: target.dir,
                    seen_at: None,
                    since: t,
                    drift: [0.0; 2],
                    score: 1.0,
                    in_view: false,
                    clipped: false,
                    scale: 1.0,
                    far: 0,
                    aside: Pose::default(),
                    other: 0,
                    or: None,
                    missed: 0,
                    looked: f64::MIN,
                }),
                (None, None) => None,
            };
            if let Some(l) = line {
                self.lines.push(l);
            }
        }
        // (a look just read: its lines' sizes begin at its own)
        if let Some(look) = look.filter(|l| l.no != self.look_no) {
            (self.look_no, self.far_size) = (look.no, (1.0, 0));
        }
        // Where each is now: carried by the turn (and its own drift), then looked for about there (budgeted so 40 lines
        // never stall the follower thread).
        let n_lines = self.lines.len();
        let max_ncc = if fast_turn { 0 } else { ncc_budget.unwrap_or(n_lines) };
        let start_idx = if n_lines > 0 { self.ncc_cursor % n_lines } else { 0 };
        let mut selected = vec![false; n_lines];
        let mut picked = 0usize;
        // (walking, those in view, the longest not looked for first: one just read is not kept waiting for the others)
        if self.walks && max_ncc < n_lines {
            let shown = |l: &Line| lens.project(&rows, l.dir).is_some_and(|p| p[0] >= 0.0 && p[1] >= 0.0 && p[0] < size[0] as f32 && p[1] < size[1] as f32);
            let mut order: Vec<usize> = (0..n_lines).filter(|i| shown(&self.lines[*i])).collect();
            order.sort_by(|a, b| self.lines[*a].looked.total_cmp(&self.lines[*b].looked));
            order.iter().take(max_ncc).for_each(|i| selected[*i] = true);
            picked = max_ncc;
        }
        for step_i in 0..n_lines {
            if picked >= max_ncc {
                break;
            }
            let idx = (start_idx + step_i) % n_lines;
            selected[idx] = true;
            picked += 1;
        }
        if n_lines > 0 && picked > 0 {
            self.ncc_cursor = (start_idx + picked) % n_lines;
        }
        let turned = |aside: Pose| if aside == Pose::default() { rows } else { Pose { yaw: pose.yaw - aside.yaw, pitch: pose.pitch - aside.pitch }.rows() };
        let walked = |l: &Line| Pose { yaw: pose.yaw - l.from.pose.yaw, pitch: pose.pitch - l.from.pose.pitch };
        // (walking, what is further off is looked for far off)
        let max_reach = if tight_reach {
            40.0f32
        } else if self.walks {
            64.0
        } else {
            128.0f32
        };
        let mut asks: Vec<(usize, [u32; 4], Gray, [f32; 2], [f32; 2])> = Vec::new();
        // Walking: the one line looked for far off this frame, which was so least often. Read a while ago and not found since, it may be anywhere by now.
        let lost_far = |l: &Line| l.far < FAR_MOST && l.missed >= if l.seen_at.is_none() { 1 } else { FAR_AFTER } && (l.in_view || l.seen_at.is_none());
        let far = (0..n_lines).filter(|i| self.walks && max_ncc > 0 && lost_far(&self.lines[*i])).min_by_key(|i| self.lines[*i].far);
        for (i, l) in self.lines.iter_mut().enumerate() {
            // (read large and walked away from, it may be all in the picture where it would not be as it was read)
            let shrunk = if self.walks { (wide(l) / l.size[0].max(1.0)).min(1.0) } else { 1.0 };
            let Some(p) = lens.project(&rows, l.dir) else {
                l.in_view = false;
                continue;
            };
            let p = [p[0] + l.drift[0] * dt, p[1] + l.drift[1] * dt];
            l.in_view = p[0] >= 0.0 && p[1] >= 0.0 && p[0] < size[0] as f32 && p[1] < size[1] as f32;
            let is_far = far == Some(i);
            if !l.in_view && !is_far {
                continue;
            }
            if selected[i] {
                l.looked = t;
            }
            let (tw, th) = (l.size[0] * shrunk + 2.0 * MARGIN, l.size[1] * shrunk + 2.0 * MARGIN);
            let corner = [p[0] - tw / 2.0, p[1] - th / 2.0];
            l.clipped = corner[0] < 0.0 || corner[1] < 0.0 || corner[0] + tw > size[0] as f32 || corner[1] + th > size[1] as f32;
            if !selected[i] && !is_far {
                l.dir = lens.direction(&rows, p);
                continue;
            }
            if is_far {
                l.scale = self.far_size.0 * SIZES[self.far_size.1 % SIZES.len()];
                self.far_size.1 += 1;
                l.far += 1;
            }
            let template = if l.clipped && !is_far {
                None
            } else {
                warp(&l.from, l.from_dir, l.size, &lens, &if is_far { l.from.pose.rows() } else { turned(l.aside) }, l.scale)
            };
            let Some((template, at, middle)) = template else {
                l.dir = lens.direction(&rows, p);
                continue;
            };
            // The picture shows the line's middle at `middle`; it is expected where the line is now (`p`: walking moved it on).
            let corner = [at[0] + p[0] - middle[0], at[1] + p[1] - middle[1]];
            // As far as the turn's own error at this speed, the line's drift, and how long it was not found allow.
            let lost = l.seen_at.map_or(1.0, |s| (t - s) as f32);
            let reach = if lost > 0.05 {
                (24.0 + 300.0 * lost).min(max_reach)
            } else {
                (12.0 + 0.2 * step.moved_px + 0.5 * l.drift[0].hypot(l.drift[1]) * dt).min(max_reach)
            };
            let reach = if self.walks { reach + 0.03 * template.w as f32 } else { reach };
            let [reach, reach_y] = if is_far { [FAR[0] * size[0] as f32, FAR[1] * size[1] as f32] } else { [reach, reach] };
            let (tw, th) = (template.w as f32, template.h as f32);
            let x0 = (corner[0] - reach).round().max(0.0);
            let y0 = (corner[1] - reach_y).round().max(0.0);
            let x1 = (corner[0] + reach).round().min(size[0] as f32 - tw);
            let y1 = (corner[1] + reach_y).round().min(size[1] as f32 - th);
            if x1 < x0 || y1 < y0 {
                continue;
            }
            asks.push((
                i,
                [x0 as u32, y0 as u32, (x1 - x0) as u32 + tw as u32, (y1 - y0) as u32 + th as u32],
                template,
                [at[0] - middle[0], at[1] - middle[1]],
                p,
            ));
        }
        let ncc_ran = asks.len() as u32;
        let mut ncc_hit = 0u32;
        let parts: Vec<[u32; 4]> = asks.iter().map(|a| a.1).collect();
        let regions = if parts.is_empty() { Vec::new() } else { read(&parts) };
        for ((i, part, template, to_corner, predicted), region) in asks.into_iter().zip(regions) {
            let l = &mut self.lines[i];
            let mut hit = region.as_ref().and_then(|r| follow::locate_of(&template, r, if far == Some(i) { 16 } else { 1 }));
            let mut to_corner = to_corner;
            let trusted = if far == Some(i) { FAR_TRUSTED } else { follow::TRUSTED };
            let was = l.scale;
            let mut best = was;
            if self.walks && far != Some(i) && l.missed < FAR_AFTER && (l.or.is_some() || hit.is_none_or(|h| h.1 < RESIZE_BELOW)) {
                // Walked up to or away from: a step smaller or larger, or as much turned as the look had it (or as the frames tell, when it was so already), where that is more alike; the
                // next of these the next time when it is not.
                let anew = l.or.take();
                let next = match l.other {
                    0 => (l.scale / RESIZE, l.aside),
                    1 => (l.scale * RESIZE, l.aside),
                    _ => (l.scale, if l.aside == walked(l) { Pose::default() } else { walked(l) }),
                };
                let mut better = false;
                for &(scale, aside) in anew.as_ref().map_or(&[next][..], |or| &or[..]) {
                    let found = warp(&l.from, l.from_dir, l.size, &lens, &turned(aside), scale)
                        .zip(region.as_ref())
                        .and_then(|((other, at, middle), r)| follow::locate(&other, r).map(|h| (h, [at[0] - middle[0], at[1] - middle[1]])));
                    if let Some((h, corner)) = found.filter(|(h, _)| hit.is_none_or(|was| h.1 > was.1)) {
                        (hit, to_corner, l.scale, l.aside, better) = (Some(h), corner, scale, aside, true);
                    }
                }
                if !better && anew.is_none() {
                    l.other = (l.other + 1) % 3;
                }
            }
            let nearly = far == Some(i) && hit.is_some_and(|h| (FAR_NEARLY..trusted).contains(&h.1));
            if let (true, Some((at, _)), Some(r)) = (nearly, hit, region.as_ref()) {
                // Far off, nearly alike: the size may be between two tried, so there and there alone those about it are.
                let middle = [at[0] - to_corner[0], at[1] - to_corner[1]];
                for by in [1.02, 0.98, 1.04, 0.96] {
                    let Some((other, at, m)) = warp(&l.from, l.from_dir, l.size, &lens, &l.from.pose.rows(), l.scale * by) else { continue };
                    let corner = [at[0] - m[0], at[1] - m[1]];
                    let from = [(middle[0] + corner[0] - 12.0).max(0.0), (middle[1] + corner[1] - 12.0).max(0.0)].map(|v| v as u32);
                    let near = r.cut([from[0], from[1], other.w + 24, other.h + 24]);
                    if let Some((at, score)) = follow::locate(&other, &near).filter(|h| hit.is_none_or(|was| h.1 > was.1)) {
                        (hit, to_corner) = (Some(([at[0] + from[0] as f32, at[1] + from[1] as f32], score)), corner);
                        best = l.scale * by;
                    }
                }
                l.scale = best;
            }
            match hit {
                Some((at, score)) if score >= trusted => {
                    ncc_hit += 1;
                    if far == Some(i) {
                        (self.far_size, l.far) = ((l.scale, 0), 0);
                        l.aside = walked(l);
                    }
                    // Its picture's corner found there: its middle is as far from it as in the picture.
                    let centre = [part[0] as f32 + at[0] - to_corner[0], part[1] as f32 + at[1] - to_corner[1]];
                    // What the turn did not carry: the line's own drift (near text while walking).
                    l.drift = drift_update(l.drift, centre, predicted, l.seen_at, t);
                    l.dir = lens.direction(&rows, centre);
                    l.seen_at = Some(t);
                    l.score = score;
                    l.missed = 0;
                }
                _ => {
                    l.scale = was;
                    l.missed += 1;
                    // Not found: where the turn and its own drift put it (walking goes on), the drift dying away once it is
                    // no longer worth showing.
                    l.dir = lens.direction(&rows, predicted);
                    if l.seen_at.is_none_or(|s| t - s > MISS_HIDE_S) {
                        l.drift = [l.drift[0] * 0.5, l.drift[1] * 0.5];
                    }
                }
            }
        }
        // Only drop lines when not using mouse-budgeted mode (budgeted mode skips lines on purpose during turns
        // and keeps them anchored until OCR says the text is gone).
        if ncc_budget.is_none() && !fast_turn {
            self.lines.retain(|l| !(l.in_view && !l.clipped && t - l.seen_at.unwrap_or(l.since) > GIVE_UP_S));
        }
        let found = || self.lines.iter().filter(|l| l.seen_at.is_some_and(|s| t - s < 0.5));
        let stepped = found().filter(|l| l.aside.yaw.hypot(l.aside.pitch) > 0.02).count();
        let walked = self.walks && stepped > 0 && 2 * stepped >= found().count();
        ViewNow {
            t,
            pose,
            rate: self.view.rate(),
            opt_delta,
            lens: Some(lens),
            step,
            lines: self
                .lines
                .iter()
                .map(|l| LineNow {
                    track: l.track,
                    dir: l.dir,
                    seen_at: l.seen_at,
                    in_view: l.in_view,
                    clipped: l.clipped,
                    missed: l.missed,
                    score: l.score,
                    wide: if self.walks { wide(l) } else { l.size[0] },
                })
                .collect(),
            ncc_ran,
            ncc_hit,
            walked,
        }
    }

    /// A frame taken at `t`: `small`, the window's picture `scale` times smaller in grey; `targets` the lines to follow, with the
    /// latest `look` (lines it read get their picture from it); `read` gives the parts of the frame asked for, whole size.
    pub fn frame(
        &mut self,
        small: &Gray,
        t: f64,
        look: Option<&Arc<LookRef>>,
        targets: &[Target],
        read: &mut dyn FnMut(&[[u32; 4]]) -> Vec<Option<Gray>>,
    ) -> ViewNow {
        self.frame_with_prior(small, t, None, false, None, look, targets, read)
    }

    /// Like [`DeskFollower::frame`], with an optional mouse-predicted rotation `prior_delta` (`[dyaw, dpitch]`, radians),
    /// `fast_turn` (skips expensive per-line NCC during fast rotation where pure rotation is exact and blur hurts NCC),
    /// and `ncc_budget` (caps how many lines run NCC per frame round-robin, keeping 40-line boards under 10 ms/frame).
    #[allow(clippy::too_many_arguments)]
    pub fn frame_with_prior(
        &mut self,
        small: &Gray,
        t: f64,
        prior_delta: Option<[f32; 2]>,
        fast_turn: bool,
        ncc_budget: Option<usize>,
        look: Option<&Arc<LookRef>>,
        targets: &[Target],
        read: &mut dyn FnMut(&[[u32; 4]]) -> Vec<Option<Gray>>,
    ) -> ViewNow {
        let (step, opt_delta, lens) = self.step_view(small, t, prior_delta);
        let (_, pose) = self.view.now().unwrap_or((t, Pose::default()));
        self.track_lines(step, opt_delta, pose, lens, t, fast_turn, ncc_budget, prior_delta.is_some(), look, targets, read)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene_sim::{Room, Shot};

    /// The room's lines followed through a moving view: each frame's error (pixels, the line's middle against where it truly
    /// is) for lines whose translation shows, and the frames a line in view did not show, after it first showed.
    pub(crate) fn run(path: &dyn Fn(f32) -> (Pose, V3), seconds: f32, size: [u32; 2], look_every: f32) -> (Vec<f32>, u32, u32) {
        let trace = std::env::var_os("ORBITERS_FOLLOW_TRACE").is_some();
        let room = Room::panels(3);
        let fov = 60.0;
        let scale = 4u32;
        let mut f = DeskFollower::new(size, scale as f32);
        let mut look: Option<Arc<LookRef>> = None;
        let mut targets: Vec<(usize, usize, Target)> = Vec::new();
        let (mut errors, mut hidden, mut in_view) = (Vec::new(), 0u32, 0u32);
        let mut shown_once = std::collections::HashSet::new();
        let frames = (seconds * 60.0) as usize;
        let mut next_look = 0.0f32;
        for i in 0..frames {
            let t = i as f32 / 60.0;
            let (pose, eye) = path(t);
            let shot = Shot { size, fov_v_deg: fov, pose, eye };
            let full = room.render(&shot);
            let small = full.half().half();
            let ts: Vec<Target> = targets.iter().map(|x| x.2).collect();
            let now = f.frame(&small, t as f64, look.as_ref(), &ts, &mut |parts| parts.iter().map(|p| Some(full.cut(*p))).collect());
            // A look at this frame: the lines' true places stand for what the text reader finds, its directions through the
            // view as the follower has it at this frame (the look's result is used from the next frame on).
            if t >= next_look {
                next_look += look_every;
                let (lens, pose_seen) = (f.view.lens(), now.pose);
                let mut read = Vec::new();
                for (p, panel) in room.panels.iter().enumerate() {
                    for k in 0..panel.lines.len() {
                        let Some(b) = room.line_box(&shot, p, k) else { continue };
                        if b[0] < 0.0 || b[1] < 0.0 || b[2] > size[0] as f32 || b[3] > size[1] as f32 {
                            continue;
                        }
                        let track = (p * 10 + k) as u64 + 1;
                        let Some(c) = room.line_centre(&shot, p, k) else { continue };
                        let dir = lens.direction(&pose_seen.rows(), c);
                        read.push(track);
                        let target = Target { track, dir, size: [b[2] - b[0], b[3] - b[1]] };
                        match targets.iter_mut().find(|x| x.2.track == track) {
                            Some(x) => x.2 = target,
                            None => targets.push((p, k, target)),
                        }
                    }
                }
                look = Some(Arc::new(LookRef { no: i as u64 + 1, gray: full.clone(), read, pose: pose_seen, lens }));
            }
            let lens = now.lens.unwrap();
            for (p, k, target) in &targets {
                let Some(truth) = room.line_centre(&shot, *p, *k) else { continue };
                let visible = truth[0] > 0.0 && truth[1] > 0.0 && truth[0] < size[0] as f32 && truth[1] < size[1] as f32;
                match now.line(target.track) {
                    Some(l) if l.shows(now.t) => {
                        shown_once.insert(target.track);
                        let at = lens.project(&now.pose.rows(), l.dir).unwrap();
                        errors.push((at[0] - truth[0]).hypot(at[1] - truth[1]));
                        if trace {
                            eprintln!(
                                "{i} line {} at {:.1},{:.1} truth {:.1},{:.1} score {:.2} seen {:?} step {:?}",
                                target.track,
                                at[0],
                                at[1],
                                truth[0],
                                truth[1],
                                l.score,
                                l.seen_at.map(|s| now.t - s),
                                now.step
                            );
                        }
                    }
                    _ if visible && shown_once.contains(&target.track) => hidden += 1,
                    _ => {}
                }
                if visible && shown_once.contains(&target.track) {
                    in_view += 1;
                }
            }
        }
        errors.sort_by(f32::total_cmp);
        (errors, hidden, in_view)
    }

    /// What following costs a frame of a 1920 x 1080 window turning at 60 degrees a second, each line of the room in view
    /// followed: the view's turn alone, then the whole frame (turn and lines). A measure, not a check:
    /// `cargo test -p orbiters-translate --lib -- --ignored what_a_frame_costs --nocapture` (opt-level 2, as the app's builds).
    #[test]
    #[ignore]
    fn what_a_frame_costs() {
        let size = [1920u32, 1080];
        let room = Room::panels(3);
        let mut f = DeskFollower::new(size, 4.0);
        let lens = Lens::new(size, 60.0);
        let (mut turn, mut whole, mut frames, mut lines) = (std::time::Duration::ZERO, std::time::Duration::ZERO, 0u32, 0usize);
        let mut look: Option<Arc<LookRef>> = None;
        let mut targets = Vec::new();
        for i in 0..150 {
            let t = i as f32 / 60.0;
            let pose = Pose { yaw: -1.05 * (t - 0.5).max(0.0), pitch: 0.05 * (t * 2.0).sin() };
            let shot = Shot { size, fov_v_deg: 60.0, pose, eye: [0.0; 3] };
            let full = room.render(&shot);
            let small = full.half().half();
            if i == 2 {
                let mut read = Vec::new();
                for (p, panel) in room.panels.iter().enumerate() {
                    for k in 0..panel.lines.len() {
                        let (Some(b), Some(c)) = (room.line_box(&shot, p, k), room.line_centre(&shot, p, k)) else { continue };
                        if b[0] < 0.0 || b[1] < 0.0 || b[2] > size[0] as f32 || b[3] > size[1] as f32 {
                            continue;
                        }
                        let track = (p * 10 + k) as u64 + 1;
                        read.push(track);
                        targets.push(Target { track, dir: lens.direction(&pose.rows(), c), size: [b[2] - b[0], b[3] - b[1]] });
                    }
                }
                look = Some(Arc::new(LookRef { no: 1, gray: full.clone(), read, pose, lens }));
            }
            let mut probe = f.view.clone();
            let began = std::time::Instant::now();
            probe.step(&small, t as f64);
            let turned = began.elapsed();
            let began = std::time::Instant::now();
            let now = f.frame(&small, t as f64, look.as_ref(), &targets, &mut |parts| parts.iter().map(|p| Some(full.cut(*p))).collect());
            if i >= 10 {
                turn += turned;
                whole += began.elapsed();
                frames += 1;
                lines += now.lines.iter().filter(|l| l.in_view).count();
            }
        }
        let ms = |d: std::time::Duration| d.as_secs_f64() * 1000.0 / frames as f64;
        eprintln!("a frame: the turn {:.2} ms, turn and lines {:.2} ms, {:.1} lines in view on average", ms(turn), ms(whole), lines as f32 / frames as f32);
    }

    fn pct(v: &[f32], p: f32) -> f32 {
        v.get(((v.len() as f32 - 1.0) * p) as usize).copied().unwrap_or(0.0)
    }

    #[test]
    fn lines_stay_on_their_text_while_the_view_turns_at_any_speed() {
        // Turning right slowly, fast, a flick, a stop, back left: the lines read at the start, followed by the turn alone.
        let path = |t: f32| {
            let yaw = if t < 0.5 {
                -0.5 * t
            } else if t < 1.0 {
                -0.25 - 3.0 * (t - 0.5)
            } else if t < 1.3 {
                -1.75
            } else {
                -1.75 + 2.5 * (t - 1.3).min(0.7)
            };
            (Pose { yaw, pitch: 0.1 * (t * 3.0).sin() }, [0.0; 3])
        };
        let (errors, hidden, in_view) = run(&path, 2.0, [960, 540], 0.4);
        assert!(!errors.is_empty());
        let (median, p95) = (pct(&errors, 0.5), pct(&errors, 0.95));
        assert!(median < 1.0 && p95 < 3.0, "median {median:.2} p95 {p95:.2} px of 960");
        assert!(hidden * 20 <= in_view, "hidden {hidden} of {in_view} frames in view");
    }

    #[test]
    fn a_line_turned_away_from_and_back_to_is_where_it_was() {
        // Read at the start only, then the view turns away 120 degrees and comes back: no look meanwhile.
        let path = |t: f32| {
            let yaw = if t < 0.2 {
                0.0
            } else if t < 1.0 {
                -2.1 * (t - 0.2) / 0.8
            } else if t < 1.8 {
                -2.1 + 2.1 * (t - 1.0) / 0.8
            } else {
                0.0
            };
            (Pose { yaw, pitch: 0.0 }, [0.0; 3])
        };
        let (errors, _, _) = run(&path, 2.2, [960, 540], 100.0);
        assert!(pct(&errors, 0.95) < 3.0, "p95 {}", pct(&errors, 0.95));
    }

    #[test]
    fn walking_sideways_near_text_is_followed_by_its_own_picture() {
        let path = |t: f32| (Pose { yaw: 0.0, pitch: 0.0 }, [0.6 * t, 0.0, 0.0]);
        let (errors, hidden, in_view) = run(&path, 1.5, [960, 540], 0.4);
        assert!(pct(&errors, 0.95) < 3.0, "p95 {}", pct(&errors, 0.95));
        assert!(hidden * 10 <= in_view, "hidden {hidden} of {in_view}");
    }

    /// Batch 1130 M round 12 (Enzo's first recording, frames 127 to 180), kept in batch 1206: VRChat's menu read, then closed;
    /// the next look did not read its lines. A line whose text went is lost, its translation fades, and its picture is never
    /// taken again from a look that did not read it (where the menu was, the world now): it is never followed there.
    #[test]
    fn a_line_whose_text_went_is_never_followed_on_what_lies_there_now() {
        let size = [960u32, 540];
        let (menu, lines) = crate::scene_sim::plate(size[0], size[1], 4, 11);
        let (world, _) = crate::scene_sim::plate(size[0], size[1], 4, 12);
        let lens = Lens::new(size, 60.0);
        let l = lines[1];
        let dir = lens.direction(&Pose::default().rows(), [l[0] + l[2] / 2.0, l[1] + l[3] / 2.0]);
        let target = Target { track: 7, dir, size: [l[2], l[3]] };
        let look1 = Arc::new(LookRef { no: 1, gray: menu.clone(), read: vec![7], pose: Pose::default(), lens });
        let look2 = Arc::new(LookRef { no: 2, gray: world.clone(), read: vec![], ..(*look1).clone() });
        let mut f = DeskFollower::new(size, 4.0);
        let mut t = 0.0;
        for _ in 0..3 {
            let now = f.frame(&menu.half().half(), t, Some(&look1), &[target], &mut |p| p.iter().map(|p| Some(menu.cut(*p))).collect());
            assert!(now.line(7).is_some_and(|l| l.shows(now.t)), "read and found where it is");
            t += 1.0 / 60.0;
        }
        // The menu closed: the world there now, then a look that reads nothing there.
        for k in 0..40 {
            let look = if k < 10 { &look1 } else { &look2 };
            let now = f.frame(&world.half().half(), t, Some(look), &[target], &mut |p| p.iter().map(|p| Some(world.cut(*p))).collect());
            let line = now.line(7);
            assert!(line.is_none_or(|l| l.seen_at.is_some_and(|s| s < 3.0 / 60.0)), "frame {k}: never found on the world: {line:?}");
            if t > 2.0 / 60.0 + desk_follow_hide() {
                assert!(line.is_none_or(|l| !l.shows(now.t)), "frame {k}: its translation went");
            }
            t += 1.0 / 60.0;
        }
    }

    fn desk_follow_hide() -> f64 {
        MISS_HIDE_S + 1e-3
    }

    /// Batch 1227: a line found every 7th frame (40 lines, 6 looks a frame) while it drifts at 120 pixels a second (near text
    /// walked past): its drift settles on 120 without swinging past it. Divided by one frame's time, it went 3.5 times too far
    /// at once and swung from side to side.
    #[test]
    fn a_line_found_every_seventh_frame_drifts_at_its_own_speed() {
        let speed = 120.0f32;
        let frame = 1.0 / 60.0;
        let (mut drift, mut at, mut truth) = ([0.0f32; 2], 0.0f32, 0.0f32);
        let mut seen = Some(0.0f64);
        let mut most = 0.0f32;
        for k in 1..=140 {
            let t = k as f64 * frame;
            truth += speed * frame as f32;
            at += drift[0] * frame as f32;
            if k % 7 == 0 {
                drift = drift_update(drift, [truth, 0.0], [at, 0.0], seen, t);
                at = truth;
                seen = Some(t);
                most = most.max(drift[0]);
            }
        }
        assert!((drift[0] - speed).abs() < 0.05 * speed, "{drift:?}");
        assert!(most < 1.3 * speed, "swung past: {most}");
    }

    /// A Mac's desktop (batch 1222): each look is read 1.2 s after it was taken while whoever plays walks sideways and up to signs, then stands still. A line is found again from the
    /// first look read, at its place and its size by then, and followed on while they walk: before, none was found until a look taken after they stood still was read.
    #[test]
    fn walked_on_while_a_look_is_read_its_lines_are_found_where_they_are_by_then() {
        let told = read_late(&|t| (Pose::default(), [0.7 * (t.min(4.0) * 1.5).sin(), 0.0, -0.2 * (1.0 - (t.min(4.0) * 1.5).cos())]));
        assert!(told > 0.5, "walked in {told} of the frames");
    }

    /// The same looks, and a view that only turns, slowly enough to read: nothing of the above may lose a line of it.
    #[test]
    fn turned_while_a_look_is_read_its_lines_are_found_where_they_are_by_then() {
        let told = read_late(&|t| (Pose { yaw: 0.26 * (t * std::f32::consts::TAU / 5.0).sin(), pitch: 0.0 }, [0.0; 3]));
        assert!(told < 0.05, "a turn, told a walk in {told} of the frames");
    }

    /// A walk the frames told as a turn left a line half over the picture's edge, where it is not looked for: the next look that reads it says where it is, and it is found there
    /// (it stayed at the edge, and its sign without its translation, for as long as nobody moved).
    #[test]
    fn a_line_left_at_the_edge_is_found_where_the_next_look_reads_it() {
        let size = [1920u32, 1080];
        let room = Room::panels(3);
        let shot = Shot { size, fov_v_deg: 60.0, pose: Pose::default(), eye: [0.0; 3] };
        let full = room.render(&shot);
        let lens = Lens::new(size, 60.0);
        let (b, c) = (room.line_box(&shot, 0, 0).unwrap(), room.line_centre(&shot, 0, 0).unwrap());
        let wide = [b[2] - b[0], b[3] - b[1]];
        let look = |no: u64, pose: Pose| Arc::new(LookRef { no, gray: full.clone(), read: vec![1], pose, lens });
        let target = |pose: &Pose| [Target { track: 1, dir: lens.direction(&pose.rows(), c), size: wide }];
        let mut f = DeskFollower::new(size, 4.0);
        f.walks = true;
        let mut frame = |t: f64, pose: Pose, look: &Arc<LookRef>, target: &[Target]| {
            f.track_lines(Step::default(), [0.0; 2], pose, lens, t, false, Some(3), false, Some(look), target, &mut |parts| parts.iter().map(|p| Some(full.cut(*p))).collect())
        };
        let still = Pose::default();
        let (first, there) = (look(1, still), target(&still));
        assert!(frame(1.0, still, &first, &there).line(1).unwrap().seen_at.is_some());
        // The picture is the same, and the view said to have turned until the line lies over the edge.
        let told = (1..200)
            .map(|k| Pose { yaw: k as f32 * 0.005, pitch: 0.0 })
            .find(|p| lens.project(&p.rows(), there[0].dir).is_some_and(|q| (q[0] - size[0] as f32 / 2.0).abs() + wide[0] / 2.0 > size[0] as f32 / 2.0))
            .unwrap();
        for k in 1..40 {
            assert!(frame(1.0 + k as f64 / 30.0, told, &first, &there).line(1).unwrap().clipped);
        }
        let (second, there) = (look(2, told), target(&told));
        let now = (0..6).map(|k| frame(2.4 + k as f64 / 30.0, told, &second, &there)).last().unwrap();
        let line = now.line(1).unwrap();
        let at = lens.project(&told.rows(), line.dir).unwrap();
        assert!(line.seen_at.is_some_and(|s| now.t - s < 0.1) && (at[0] - c[0]).abs() < 2.0, "at {at:?}, not {c:?}");
    }

    /// A line followed at a wrong size (its picture alike enough at it) is as large as the next look reads it, not as it was thought to be: at rest, a translation
    /// stayed four tenths too large through every look.
    #[test]
    fn a_line_followed_at_a_wrong_size_has_the_next_looks() {
        let size = [1920u32, 1080];
        let room = Room::panels(3);
        let shot = Shot { size, fov_v_deg: 60.0, pose: Pose::default(), eye: [0.0; 3] };
        let full = room.render(&shot);
        let lens = Lens::new(size, 60.0);
        let (b, c) = (room.line_box(&shot, 0, 0).unwrap(), room.line_centre(&shot, 0, 0).unwrap());
        let targets = [Target { track: 1, dir: lens.direction(&Pose::default().rows(), c), size: [b[2] - b[0], b[3] - b[1]] }];
        for wrong in [0.75, 0.88, 0.985, 1.12, 1.4] {
            let mut f = DeskFollower::new(size, 4.0);
            f.walks = true;
            let mut wide = 0.0;
            for k in 0..8 {
                let look = Arc::new(LookRef { no: 1 + u64::from(k > 0), gray: full.clone(), read: vec![1], pose: Pose::default(), lens });
                let now = f.track_lines(Step::default(), [0.0; 2], Pose::default(), lens, 1.0 + k as f64 / 30.0, false, Some(3), false, Some(&look), &targets, &mut |parts| {
                    parts.iter().map(|p| Some(full.cut(*p))).collect()
                });
                wide = now.line(1).unwrap().wide / targets[0].size[0];
                if k == 0 {
                    f.lines[0].scale = wrong;
                }
            }
            assert!((wide - 1.0).abs() < 0.004, "followed at {wrong}, then read again: {wide:.3} of its width");
        }
    }

    /// Read large and walked away from, a line at the picture's side is all in the picture though it would not be at the size it was read: it is looked for there
    /// (it was taken for one the edge cuts, and its translation stayed as large as when it was read).
    #[test]
    fn a_line_at_the_side_is_cut_by_the_edge_only_at_the_size_it_has() {
        let size = [1920u32, 1080];
        let room = Room::panels(3);
        let shot = Shot { size, fov_v_deg: 60.0, pose: Pose::default(), eye: [0.0; 3] };
        let lens = Lens::new(size, 60.0);
        let (b, c) = (room.line_box(&shot, 0, 0).unwrap(), room.line_centre(&shot, 0, 0).unwrap());
        let wide = [b[2] - b[0], b[3] - b[1]];
        // The view turned until the line is a little inside the picture's left edge.
        let turned = (1..2000)
            .map(|k| Pose { yaw: k as f32 * 0.0005, pitch: 0.0 })
            .take_while(|p| room.line_box(&Shot { pose: *p, ..shot }, 0, 0).is_some_and(|b| b[0] > 14.0 && b[2] < size[0] as f32 - 14.0))
            .last()
            .unwrap();
        let (seen, centre) = (room.render(&Shot { pose: turned, ..shot }), room.line_centre(&Shot { pose: turned, ..shot }, 0, 0).unwrap());
        let look = Arc::new(LookRef { no: 1, gray: room.render(&shot), read: vec![1], pose: Pose::default(), lens });
        let targets = [Target { track: 1, dir: lens.direction(&Pose::default().rows(), c), size: wide }];
        let mut f = DeskFollower::new(size, 4.0);
        f.walks = true;
        let mut frame = |f: &mut DeskFollower, t: f64| {
            f.track_lines(Step::default(), [0.0; 2], turned, lens, t, false, Some(3), false, Some(&look), &targets, &mut |parts| parts.iter().map(|p| Some(seen.cut(*p))).collect())
        };
        frame(&mut f, 1.0);
        // (as if read two and a half times as large: only what it was read at is changed, not its size now)
        f.lines[0].size = wide.map(|v| v * 2.5);
        f.lines[0].scale = 0.4;
        f.lines[0].dir = lens.direction(&turned.rows(), centre);
        assert!(!frame(&mut f, 1.03).line(1).unwrap().clipped);
    }

    /// A line nothing moved is as wide as the look had it, however wide and wherever it stands (told a seventh too narrow, it was drawn so).
    #[test]
    fn a_line_at_rest_is_as_wide_as_it_was_read() {
        let lens = Lens::new([1323, 860], 60.0);
        let look = LookRef { no: 1, gray: Gray { w: 8, h: 8, px: vec![0; 64] }, read: vec![1], pose: Pose { yaw: 0.2, pitch: 0.1 }, lens };
        for (x, width) in [(660.0, 452.0), (240.0, 452.0), (1200.0, 100.0)] {
            let dir = lens.direction(&look.pose.rows(), [x, 400.0]);
            let now = width_seen(&look, dir, width, &lens, &look.pose);
            assert!((now - width).abs() < 0.5, "{width} pixels at {x}: {now}");
        }
        // Turned so that it stands at the picture's side, it is stretched.
        let dir = lens.direction(&look.pose.rows(), [660.0, 400.0]);
        assert!(width_seen(&look, dir, 200.0, &lens, &Pose { yaw: 0.7, pitch: 0.1 }) > 230.0);
    }

    /// Says in what part of the frames it was told that whoever plays walked.
    fn read_late(path: &dyn Fn(f32) -> (Pose, V3)) -> f32 {
        let size = [1920u32, 1080];
        let room = Room::panels(3);
        let mut f = DeskFollower::new(size, 4.0);
        f.walks = true;
        let mut waiting: Option<(f32, Arc<LookRef>, Vec<(usize, usize, Target)>)> = None;
        let mut had: Option<(Arc<LookRef>, Vec<(usize, usize, Target)>)> = None;
        let (mut found, mut asked, mut off, mut took) = (0u32, 0u32, Vec::new(), Vec::new());
        let mut sizes = Vec::new();
        let (mut told, mut frames) = (0u32, 0u32);
        for i in 0..150 {
            let t = i as f32 / 30.0;
            let (pose, eye) = path(t);
            let shot = Shot { size, fov_v_deg: 60.0, pose, eye };
            let full = room.render(&shot);
            let ts: Vec<Target> = had.iter().flat_map(|h| h.1.iter().map(|x| x.2)).collect();
            // (VRChat's own setting tells the field of view, as in the app)
            f.view.set_fov_deg(60.0);
            let (step, delta, _) = f.step_view(&full.half().half(), t as f64, None);
            let lens = Lens::new(size, 60.0);
            // (what the frames show as a turn may be whoever walks, and is told apart line by line)
            let (_, pose) = f.view.now().unwrap_or_default();
            let began = std::time::Instant::now();
            let now = f.track_lines(step, delta, pose, lens, t as f64, false, Some(3), false, had.as_ref().map(|h| &h.0), &ts, &mut |parts| {
                parts.iter().map(|p| Some(full.cut(*p))).collect()
            });
            took.push(began.elapsed().as_secs_f32() * 1000.0);
            if waiting.as_ref().is_some_and(|w| t >= w.0 + 1.2) {
                let (_, look, targets) = waiting.take().unwrap();
                had = Some((look, targets));
            } else if waiting.is_none() {
                let (mut read, mut targets) = (Vec::new(), Vec::new());
                for (p, panel) in room.panels.iter().enumerate() {
                    for k in 0..panel.lines.len() {
                        let (Some(b), Some(c)) = (room.line_box(&shot, p, k), room.line_centre(&shot, p, k)) else { continue };
                        if b[0] < 0.0 || b[1] < 0.0 || b[2] > size[0] as f32 || b[3] > size[1] as f32 {
                            continue;
                        }
                        let track = (p * 10 + k) as u64 + 1;
                        read.push(track);
                        targets.push((p, k, Target { track, dir: lens.direction(&pose.rows(), c), size: [b[2] - b[0], b[3] - b[1]] }));
                    }
                }
                waiting = Some((t, Arc::new(LookRef { no: i as u64 + 1, gray: full.clone(), read, pose, lens }), targets));
            }
            if t < 2.0 {
                continue;
            }
            (told, frames) = (told + u32::from(now.walked), frames + 1);
            for (p, k, target) in had.iter().flat_map(|h| h.1.iter()) {
                let (Some(truth), Some(l)) = (room.line_centre(&shot, *p, *k), now.line(target.track)) else { continue };
                let Some(b) = room.line_box(&shot, *p, *k) else { continue };
                if b[0] < 8.0 || b[1] < 8.0 || b[2] > size[0] as f32 - 8.0 || b[3] > size[1] as f32 - 8.0 {
                    continue;
                }
                asked += 1;
                if l.seen_at.is_some_and(|s| now.t - s < 0.15) {
                    found += 1;
                    let at = lens.project(&now.pose.rows(), l.dir).unwrap();
                    off.push((at[0] - truth[0]).hypot(at[1] - truth[1]));
                    sizes.push(l.wide / (b[2] - b[0]));
                }
            }
        }
        off.sort_by(f32::total_cmp);
        sizes.sort_by(f32::total_cmp);
        let (small, large) = sizes.get(sizes.len() / 20).copied().zip(sizes.get(sizes.len() * 19 / 20).copied()).unwrap_or_default();
        eprintln!("as large as the line: {small:.3} to {large:.3}");
        let at = |p: f32| off.get(((off.len() as f32 * p) as usize).min(off.len().saturating_sub(1))).copied().unwrap_or(f32::MAX);
        eprintln!(
            "a frame's lines: {:.1} ms, {:.1} at most; found {found} of {asked}, off {:.1} px at the median, {:.1} at 95 %",
            took.iter().sum::<f32>() / took.len() as f32,
            took.iter().copied().fold(0.0, f32::max),
            at(0.5),
            at(0.95)
        );
        assert!(found as f32 > 0.95 * asked as f32, "found {found} of {asked}");
        assert!(small > 0.96 && large < 1.04, "its size is told {small} to {large} of its own");
        assert!(at(0.5) < 3.0 && at(0.95) < 12.0, "off {} and {}", at(0.5), at(0.95));
        eprintln!("told walked in {told} of {frames} frames");
        told as f32 / frames as f32
    }
}
