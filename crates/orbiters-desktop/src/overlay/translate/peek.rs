//! A peek starts when OpenVR acknowledges the hide.
//! A copied frame must have the same number as the pose and overlay state used to interpret it.
use super::{m34, Arc, Instant, Locomotion, Painted, Shown, Slot, M34};
use orbiters_openvr as vr;
use orbiters_translate::geometry::{apply, EyeView};
use orbiters_translate::ocr::Rgba;

#[derive(Default)]
pub(super) struct Peek {
    wanted: Vec<u64>,
    expires: Option<Instant>,
    /// First compositor frame acknowledging each individual hidden overlay.
    hidden_at: Vec<(u64, u32)>,
    pub frame: Option<Frame>,
}

#[derive(Clone)]
pub(super) struct Frame {
    pub index: u32,
    pub at: Instant,
    pub head: M34,
    rows: Vec<(Shown, Arc<Painted>)>,
    pub verified: Vec<u64>,
    pub shown: Vec<Shown>,
}

impl Peek {
    pub fn restore(&mut self) {
        *self = Self::default();
    }

    pub fn apply(&mut self, overlay: &vr::Overlay, client: &vr::Client, slots: &mut [Slot], motion: &Locomotion, shown: &[Shown]) {
        if self.expires.is_some_and(|t| Instant::now() >= t) {
            self.restore();
        }
        self.frame = None;
        for slot in slots.iter_mut().filter(|s| s.handle != 0) {
            let hide = slot.track.is_some_and(|id| self.wanted.contains(&id)) && slot.visible && slot.alpha == 1.0 && slot.to == 1.0;
            if hide && !slot.peeked {
                slot.peeked = overlay.hide(slot.handle).is_ok();
            } else if !hide && slot.peeked {
                if slot.to == 0.0 || slot.outside {
                    // This slot is leaving. The animator will release the already hidden overlay.
                    slot.alpha = f32::MIN_POSITIVE;
                    slot.peeked = false;
                } else if overlay.show(slot.handle).is_ok() {
                    slot.peeked = false;
                }
            }
        }
        if self.wanted.is_empty() { return; }
        let Some(timing) = client.compositor().ok().and_then(|c| c.mirror_source().frame_timing()) else { return };
        let mut rows = Vec::new();
        for &id in &self.wanted {
            let ready = slots.iter().find(|s| s.track == Some(id) && s.peeked && !overlay.is_visible(s.handle));
            let face = shown.iter().find(|s| s.track == Some(id));
            let Some((picture, face)) = ready.and_then(|s| s.picture.as_ref()).zip(face) else {
                self.hidden_at.retain(|(row, _)| *row != id);
                continue;
            };
            if let Some((_, first)) = self.hidden_at.iter().find(|(row, _)| *row == id) {
                if after_hide(*first, timing.frame_index) { rows.push((*face, picture.clone())); }
            } else {
                self.hidden_at.push((id, timing.frame_index));
            }
        }
        if rows.is_empty() || !timing.hmd_pose.pose_is_valid { return; }
        self.frame = Some(Frame {
            index: timing.frame_index,
            at: Instant::now(),
            head: motion.anchor(&m34(&timing.hmd_pose.device_to_absolute)),
            rows,
            verified: Vec::new(),
            shown: shown.to_vec(),
        });
    }
}

/// Capture a proved pair under one label. Every exit restores the request. The overlay has its
/// own deadline in case readback or this thread stalls.
#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
pub(super) fn capture(
    targets: &[(u64, [u32; 4])],
    registration: u32,
    shared: &std::sync::Mutex<super::Shared>,
    stop: &std::sync::atomic::AtomicBool,
    source: vr::compositor::MirrorSource,
    reader: &vr::mirror::EyeReader,
    crops: [Option<[u32; 4]>; 2],
    pictures: &mut [vr::mirror::EyePicture; 2],
    eye_to_head: [M34; 2],
    raw: [[f32; 4]; 2],
) -> Option<Frame> {
    use super::{Duration, Ordering, Through, PEEK_BUDGET};
    use orbiters_core::locks::*;
    use orbiters_translate::geometry::{compose, Mirror};
    // A mirror can keep returning identical pixels even as the public frame counter advances.
    // Sample the label's eye rectangle before hiding, then require a local change independently
    // of where the later head pose projects the label.
    let before = reader.read_part(source, vr::compositor::Eye::Left, crops[0]).ok()?;
    let ids: Vec<_> = targets.iter().map(|(id, _)| *id).collect();
    let began = Instant::now();
    let mut verified = None;
    {
        let mut s = shared.locked();
        s.peek = Peek { wanted: ids.clone(), expires: Some(began + PEEK_BUDGET), ..Peek::default() };
    }
    let mut attempted = None;
    while began.elapsed() < PEEK_BUDGET && !stop.load(Ordering::Relaxed) {
        let frame = {
            let s = shared.locked();
            if s.peek.wanted != ids || s.paused || s.through != Through::World || s.registration != registration {
                break;
            }
            s.peek.frame.clone()
        };
        if let Some(mut f) = frame.filter(|f| attempted != Some(f.index)) {
            attempted = Some(f.index);
            let copied = reader.read_peek_into(source, crops, pictures, &mut |index| {
                let mut s = shared.locked();
                if s.peek.wanted != ids || s.registration != registration || s.paused || s.through != Through::World || f.index != index {
                    return false;
                }
                s.peek.restore();
                true
            });
            if let Ok(index) = copied {
                let absent = |face: &Shown, picture: &Painted| (0..2).all(|k| {
                    let p = &pictures[k];
                    let view = EyeView { eye: compose(&f.head, &eye_to_head[k]), mirror: Mirror::whole_eye(raw[k]), size: p.whole.map(|v| v as f32) };
                    uncovered(face, picture, &view, p.from, orbiters_translate::pipeline::rgba(p.width, p.height, &p.rgba))
                });
                if captured_head(f.index, index, f.head).is_some() {
                    for (face, paint) in &f.rows {
                        let Some((id, bounds)) = targets.iter().find(|(id, _)| Some(*id) == face.track) else { continue };
                        if changed_since_hide(&before, &pictures[0], *bounds) && absent(face, paint) {
                            f.verified.push(*id);
                        }
                    }
                    f.shown.retain(|s| !s.track.is_some_and(|id| f.verified.contains(&id)));
                    verified = Some(f);
                    break;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    shared.locked().peek.restore();
    verified
}

// One whole intervening compositor frame after the acknowledged hide, including across u32 wrap.
fn after_hide(hidden: u32, current: u32) -> bool {
    (2..(1 << 31)).contains(&current.wrapping_sub(hidden))
}

fn captured_head(expected: u32, copied: Option<u32>, head: M34) -> Option<M34> {
    (copied == Some(expected)).then_some(head)
}

pub(super) fn readable(face: &Shown, view: &EyeView, area: [u32; 4]) -> bool {
    face.corners().into_iter().all(|p| {
        view.project(p).is_some_and(|[x, y]| x >= area[0] as f32 && y >= area[1] as f32 && x < (area[0] + area[2]) as f32 && y < (area[1] + area[3]) as f32)
    })
}

/// Called for a face wholly inside the crop (`readable`).
pub(super) fn bounds(face: &Shown, view: &EyeView) -> [u32; 4] {
    let points = face.corners().map(|p| view.project(p).unwrap());
    let extent = |axis: usize| {
        let start = points.iter().map(|p| p[axis]).fold(f32::INFINITY, f32::min).floor() as u32;
        let end = points.iter().map(|p| p[axis]).fold(0.0, f32::max).ceil() as u32;
        (start, (end - start).max(1))
    };
    let (x, w) = extent(0);
    let (y, h) = extent(1);
    [x, y, w, h]
}

fn changed_since_hide(before: &vr::mirror::EyePicture, after: &vr::mirror::EyePicture, bounds: [u32; 4]) -> bool {
    let [x, y, w, h] = bounds;
    let fits = |p: &vr::mirror::EyePicture| x >= p.from[0] && y >= p.from[1]
        && x.saturating_add(w) <= p.from[0] + p.width && y.saturating_add(h) <= p.from[1] + p.height;
    if before.whole != after.whole || !fits(before) || !fits(after) { return false; }
    let mut changed_rows = 0;
    for row in (y..y+h).step_by((h / 32).max(1) as usize) {
        let changed = (x..x+w).step_by((w / 96).max(1) as usize).any(|col| {
            let offset = |p: &vr::mirror::EyePicture| (((row-p.from[1])*p.width + col-p.from[0])*4) as usize;
            let (i, j) = (offset(before), offset(after));
            (0..3).any(|c| before.rgba[i + c].abs_diff(after.rgba[j + c]) > 24)
        });
        if changed {
            changed_rows += 1;
            if changed_rows >= 3 {
                return true;
            }
        }
    }
    false
}

/// The mirror has no embedded overlay visibility bit. Look for actual contradictions with the
/// opaque painted strokes. Compare contrast within a row so a change of exposure cannot by itself
/// pass. Allow a pixel of filtering/registration error in every direction in the captured image.
fn uncovered(face: &Shown, paint: &Painted, view: &EyeView, from: [u32; 2], eye: Rgba<'_>) -> bool {
    let area = [from[0], from[1], eye.width, eye.height];
    if !readable(face, view, area) {
        return false;
    }
    let [a, b, c, d] = face.corners().map(|p| view.project(p).unwrap());
    let altitude = |origin: [f32; 2], x: [f32; 2], y: [f32; 2]| {
        let (x, y) = ([x[0] - origin[0], x[1] - origin[1]], [y[0] - origin[0], y[1] - origin[1]]);
        (x[0] * y[1] - x[1] * y[0]).abs() / y[0].hypot(y[1]).max(0.001)
    };
    let width_px = altitude(a, b, d).min(altitude(c, d, b)).min(altitude(b, a, c)).min(altitude(d, c, a));
    let height_px = altitude(a, d, b).min(altitude(c, b, d)).min(altitude(b, c, a)).min(altitude(d, a, c));
    if width_px < 8.0 || height_px < 8.0 {
        return false;
    }
    let footprint = [(paint.width as f32 / width_px).max(1.0), (paint.height as f32 / height_px).max(1.0)];
    let rendered = Rgba { width: paint.width, height: paint.height, pixels: &paint.rgba };
    // A readable red-on-charcoal label can span only 52 luma levels. Compare
    // both images in the same strongest painted channel. All spatial, timing
    // and contrast requirements below still apply in each eye independently.
    let mut low = [255u8; 3];
    let mut high = [0u8; 3];
    for y in (0..paint.height).step_by((paint.height / 32).max(1) as usize) {
        for x in (0..paint.width).step_by((paint.width / 96).max(1) as usize) {
            let i = (4 * (y * paint.width + x)) as usize;
            if paint.rgba[i+3] < 250 { continue; }
            for k in 0..3 {
                low[k] = low[k].min(paint.rgba[i+k]);
                high[k] = high[k].max(paint.rgba[i+k]);
            }
        }
    }
    let channel = (0..3).max_by_key(|&k| high[k].saturating_sub(low[k])).unwrap();
    let mut different_rows = 0;
    for row in 2..15 {
        let v = row as f32 / 16.0;
        let mut dark: Option<(f32, f32)> = None;
        let mut light: Option<(f32, f32)> = None;
        let mut differences = 0;
        for col in 2..63 {
            let u = col as f32 / 64.0;
            let point = apply(&face.pose, [(u - 0.5) * face.width, (0.5 - v) * face.height, 0.0]);
            let Some([x, y]) = view.project(point) else { return false };
            let (x, y) = (x - from[0] as f32, y - from[1] as f32);
            let (tx, ty) = (u * paint.width as f32, v * paint.height as f32);
            let mut paint_lo = 255.0f32;
            let mut paint_hi = 0.0f32;
            for dy in [-footprint[1], 0.0, footprint[1]] {
                for dx in [-footprint[0], 0.0, footprint[0]] {
                    let level = rendered.sample(tx + dx, ty + dy)[channel];
                    paint_lo = paint_lo.min(level);
                    paint_hi = paint_hi.max(level);
                }
            }
            let (mut lo, mut hi) = (255.0f32, 0.0f32);
            for dy in [-1.0, 0.0, 1.0] {
                for dx in [-1.0, 0.0, 1.0] {
                    let actual = eye.sample(x + dx, y + dy)[channel];
                    lo = lo.min(actual);
                    hi = hi.max(actual);
                }
            }
            if dark.is_some_and(|(level, actual)| paint_lo - level > 75.0 && hi - actual < 10.0)
                || light.is_some_and(|(level, actual)| level - paint_hi > 75.0 && actual - lo < 10.0)
            {
                differences += 1;
            }
            if dark.is_none_or(|(level, _)| paint_hi < level) {
                dark = Some((paint_hi, lo));
            }
            if light.is_none_or(|(level, _)| paint_lo > level) {
                light = Some((paint_lo, hi));
            }
        }
        if differences >= 2 {
            different_rows += 1;
        }
        if different_rows >= 3 {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_translate::geometry::{Mirror, IDENTITY};
    use orbiters_translate::motion::moved_by;

    #[test]
    fn peek_needs_the_copied_frame_and_that_frames_head() {
        let at_capture = moved_by([0.108, 0.0, 0.0]);
        assert_eq!(captured_head(92, None, at_capture), None);
        assert_eq!(captured_head(92, Some(90), at_capture), None);
        assert_eq!(captured_head(92, Some(92), at_capture), Some(at_capture));
    }

    #[test]
    fn a_frozen_mirror_cannot_pass_by_projecting_onto_a_different_rectangle() {
        use vr::mirror::EyePicture;
        let mut after = EyePicture { rgba: vec![240; 32 * 16 * 4], width: 32, height: 16, whole: [40, 20], from: [2, 2] };
        let before = EyePicture { rgba: vec![10; 8 * 8 * 4], width: 8, height: 8, whole: after.whole, from: [5, 4] };
        for y in 2..10 {
            after.rgba[(32 * y + 3) * 4..(32 * y + 11) * 4].fill(10);
        }
        // The new pose puts the face elsewhere in this image. The original ink is still there.
        assert!(!changed_since_hide(&before, &after, [before.from[0], before.from[1], before.width, before.height]));
        after.rgba.fill(240);
        assert!(changed_since_hide(&before, &after, [before.from[0], before.from[1], before.width, before.height]));
    }

    #[test]
    fn each_row_needs_its_own_changed_pixels_in_the_shared_crop() {
        use vr::mirror::EyePicture;
        let photo = || EyePicture { rgba: vec![20; 32*16*4], width: 32, height: 16, whole:[64,64], from:[7,9] };
        let before = photo();
        let mut after = photo();
        for row in 0..8 { after.rgba[row*32*4..(row*32+12)*4].fill(200); }
        assert!(changed_since_hide(&before, &after, [7,9,12,8]));
        assert!(!changed_since_hide(&before, &after, [19,9,12,8]));
        assert!(!changed_since_hide(&before, &after, [6,9,12,8]));
    }

    #[test]
    fn peek_requires_an_applied_hide_and_pixels_without_the_strokes() {
        assert!(!after_hide(90, 90) && !after_hide(90, 89) && !after_hide(90, 91));
        assert!(after_hide(90, 92) && after_hide(u32::MAX, 1));
        let view = EyeView { eye: IDENTITY, mirror: Mirror::whole_eye([-1.0, 1.0, -1.0, 1.0]), size: [126.0; 2] };
        let face = Shown { pose: moved_by([0.0, 0.0, -1.0]), width: 1.0, height: 1.0, track: Some(1) };
        let pixels = |stripes: bool| {
            (0..64 * 64)
                .flat_map(|i| {
                    let v = if stripes && i % 64 / 8 % 2 == 0 { 0 } else { 255 };
                    [v, v, v, 255]
                })
                .collect::<Vec<_>>()
        };
        let paint = Painted { leading_px: 0, width: 64, height: 64, rgba: pixels(true), quad_width: 1.0, quad_height: 1.0 };
        let eye = Rgba { pixels: &paint.rgba, width: 64, height: 64 };
        assert!(!uncovered(&face, &paint, &view, [31, 31], eye), "a delayed mirror still showing our label");
        let blank = pixels(false);
        assert!(uncovered(&face, &paint, &view, [31, 31], Rgba { pixels: &blank, ..eye }));
        let mut coloured = paint.clone();
        for p in coloured.rgba.chunks_exact_mut(4) {
            let rgb = if p[0] == 0 { [240,0,0] } else { [20;3] };
            p[..3].copy_from_slice(&rgb);
        }
        let delayed = Rgba { pixels: &coloured.rgba, ..eye };
        assert!(!uncovered(&face, &coloured, &view, [31,31], delayed));
        let charcoal = [20,20,20,255].repeat(64*64);
        assert!(uncovered(&face, &coloured, &view, [31,31], Rgba { pixels: &charcoal, ..eye }));
    }
}
