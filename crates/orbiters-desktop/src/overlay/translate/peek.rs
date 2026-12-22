//! A peek starts when OpenVR acknowledges the hide.
//! A copied frame must have the same number as the pose and overlay state used to interpret it.
use super::{m34, Arc, Instant, Locomotion, Painted, Shown, Slot, M34};
use orbiters_openvr as vr;
use orbiters_translate::geometry::{apply, EyeView};
use orbiters_translate::ocr::Rgba;
use orbiters_translate::place::Placed;

#[derive(Clone)]
pub(super) struct Target {
    pub id: u64,
    pub source: Placed,
    pub bounds: [u32; 4],
    pub right_bounds: [u32; 4],
    pub delay_step: u8,
    /// Looked at without waiting for a still head ([`super::quiet::QuietChecks::select_urgent`]).
    pub urgent: bool,
    pub paint: Arc<Painted>,
    pub footprints: [[f32;2];2],
    pub did_hide: Arc<std::sync::atomic::AtomicBool>,
}

struct Crop {
    eye_to_head: [EyeView; 2],
    areas: [[u32; 4]; 2],
}


#[derive(Default)]
pub(super) struct Peek {
    targets: Vec<Target>,
    recording: Option<u64>,
    crop: Option<Crop>,
    expires: Option<Instant>,
    /// First compositor frame acknowledging each individual hidden overlay.
    hidden_at: Vec<(u64, u32, Instant)>,
    began: Option<Instant>,
    longest_delay_step: u8,
    group_started: bool,
    pub frame: Option<Frame>,
}

#[derive(Clone)]
pub(super) struct Frame {
    pub index: u32,
    pub at: Instant,
    pub head: M34,
    rows: Vec<(Shown, Arc<Painted>)>,
    pub verified: Vec<u64>,
    acknowledgements: Vec<(u64,u32,Instant)>,
    pub shown: Vec<Shown>,
}

#[derive(Clone, Copy)]
pub(super) struct Opening {
    hidden: Instant,
    recording: Option<u64>,
    deadline: Instant,
}

fn restore_slot(overlay: &vr::Overlay, slot: &mut Slot, restored: &mut Vec<(u64, u64, u64)>) {
    let Some(opening) = slot.peeked else { return };
    if slot.to == 0.0 || slot.outside {
        slot.alpha = f32::MIN_POSITIVE;
        slot.peeked = None;
    } else {
        let called = Instant::now();
        if overlay.show(slot.handle).is_ok() {
            if let Some((check, id)) = opening.recording.zip(slot.track) {
                restored.push((check, id, called.duration_since(opening.hidden).as_millis() as u64));
            }
            slot.peeked = None;
        }
    }
}

pub(super) fn restore_overdue(overlay: &vr::Overlay, slots: &mut [Slot], restored: &mut Vec<(u64, u64, u64)>) {
    let now = Instant::now();
    for slot in slots.iter_mut().filter(|s| s.peeked.is_some_and(|o| now >= o.deadline)) {
        restore_slot(overlay, slot, restored);
    }
}

impl Peek {
    pub fn restore(&mut self) {
        *self = Self::default();
    }

    pub fn apply(&mut self, overlay: &vr::Overlay, client: &vr::Client, slots: &mut [Slot], motion: &Locomotion, shown: &[Shown], quiet: &mut super::quiet::QuietChecks, restored: &mut Vec<(u64, u64, u64)>) {
        if self.expires.is_some_and(|t| Instant::now() >= t) {
            self.restore();
        }
        let timing = self.crop.as_ref().and_then(|_| client.compositor().ok()?.mirror_source().frame_timing())
            .filter(|t| t.hmd_pose.pose_is_valid && quiet_pose(t.hmd_pose.angular_velocity));
        let head = timing.as_ref().map(|t| motion.anchor(&m34(&t.hmd_pose.device_to_absolute)));
        let two_indices = self.crop.as_ref().map(|_| {
            let hz = client.float_property(0,vr::prop::DISPLAY_FREQUENCY).filter(|hz| hz.is_finite() && *hz > 1.).unwrap_or(72.);
            std::time::Duration::from_secs_f32(2./hz)
        });
        let mut eligible = Vec::new();
        self.frame = None;
        let views = self.crop.as_ref().zip(head).map(|(crop,head)| crop.eye_to_head.map(|v|
            EyeView {eye:orbiters_translate::geometry::compose(&head,&v.eye), ..v}));
        let mut free = super::quiet::AT_ONCE.saturating_sub(slots.iter().filter(|s| s.peeked.is_some()).count());
        for slot in slots.iter_mut().filter(|s| s.handle != 0) {
            let now = Instant::now();
            let wanted = self.targets.iter().find(|t| Some(t.id) == slot.track);
            let face = shown.iter().find(|s| s.track == slot.track);
            let window = wanted.zip(face).and_then(|(target,face)| {
                let views = views.as_ref()?;
                let began = self.began?;
                let deadline = self.expires?;
                let two_indices = two_indices?;
                let (offset,budget) = hide_window(target.delay_step,self.longest_delay_step,two_indices);
                if (!target.urgent && (!quiet.stable(target.id,now) || (!self.group_started && !quiet.available(now))))
                    || now < began + offset || now >= deadline || slot.outside || !slot.visible || slot.alpha != 1. || slot.to != 1.
                    || !slot.picture.as_ref().is_some_and(|paint| Arc::ptr_eq(paint,&target.paint))
                    || !orbiters_translate::pipeline::source_checkable(&target.source,face,views,self.crop.as_ref()?.areas) {
                    return None;
                }
                if let Some(opening) = slot.peeked {
                    return (target.did_hide.load(std::sync::atomic::Ordering::Relaxed) && now < opening.deadline).then_some((target,opening.deadline));
                }
                if target.did_hide.load(std::sync::atomic::Ordering::Relaxed) { return None; }
                let footprints = footprints(face,&target.paint,views)?;
                // The worker tested the actual paint at its planned scale. Revalidate it
                // if head motion changes the texels sampled before the hide call.
                if footprints != target.footprints && !can_prove(&target.paint,footprints) { return None; }
                let before_hide = Instant::now();
                let until = deadline.min(before_hide + budget);
                (before_hide + capture_window(target.delay_step).0.max(two_indices) < until).then_some((target,until))
            });
            if let Some((target,deadline)) = window {
                eligible.push(target.id);
                if slot.peeked.is_none() && free > 0 && overlay.hide(slot.handle).is_ok() {
                    quiet.hid(Instant::now(),target.id,!self.group_started);
                    self.group_started = true;
                    free -= 1;
                    target.did_hide.store(true,std::sync::atomic::Ordering::Relaxed);
                    slot.peeked = Some(Opening { hidden: now, deadline, recording: self.recording });
                }
            } else {
                restore_slot(overlay,slot,restored);
            }
        }
        self.hidden_at.retain(|(id, _, _)| eligible.contains(id));
        let Some((timing, head)) = timing.zip(head) else { return };
        let mut rows = Vec::new();
        for id in eligible {
            let ready = slots.iter().find(|s| s.track == Some(id) && s.peeked.is_some() && !overlay.is_visible(s.handle));
            let face = shown.iter().find(|s| s.track == Some(id));
            let Some((picture, face)) = ready.and_then(|s| s.picture.as_ref()).zip(face) else {
                self.hidden_at.retain(|(row, _, _)| *row != id);
                continue;
            };
            if let Some((_, first, at)) = self.hidden_at.iter().find(|(row, _, _)| *row == id) {
                if self.targets.iter().find(|t| t.id == id).is_some_and(|target| row_ready(target.delay_step,*first,timing.frame_index,at.elapsed())) {
                    rows.push((*face, picture.clone()));
                }
            } else {
                self.hidden_at.push((id, timing.frame_index, Instant::now()));
            }
        }
        if rows.is_empty() || !timing.hmd_pose.pose_is_valid { return; }
        self.frame = Some(Frame {
            index: timing.frame_index,
            at: Instant::now(),
            head,
            rows,
            verified: Vec::new(),
            acknowledgements: self.hidden_at.clone(),
            shown: shown.to_vec(),
        });
    }
}

/// Capture one stereo pair for a group of rows. Every exit restores the request. The overlay has its
/// own deadline in case readback or this thread stalls.
#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
pub(super) fn capture(
    targets: &[Target],
    attempted_rows: &mut Vec<u64>,
    #[cfg(feature = "sandbox-eye-recording")]
    record: Option<&super::check_record::Record<'_>>,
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
    use super::{Duration, Ordering, Through};
    use orbiters_core::locks::*;
    use orbiters_translate::geometry::{compose, Mirror};
    // A mirror can keep returning identical pixels even as the public frame counter advances.
    // Sample the label's eye rectangle before hiding, then require a local change independently
    // of where the later head pose projects the label.
    if !source.frame_timing().is_some_and(|t| t.hmd_pose.pose_is_valid && quiet_pose(t.hmd_pose.angular_velocity)) {
        return None;
    }
    #[cfg(feature = "sandbox-eye-recording")]
    let before_index = source.frame_index();
    let before = reader.read_part(source, vr::compositor::Eye::Left, crops[0]).ok()?;
    #[cfg(feature = "sandbox-eye-recording")]
    let before_right = record.and_then(|_| reader.read_part(source,vr::compositor::Eye::Right,crops[1]).ok());
    #[cfg(feature = "sandbox-eye-recording")]
    if let Some(log) = record { log.note(format_args!("before copy index {before_index:?} through {:?}",source.frame_index())); } // i18n: not shown (recording diagnostics)
    let crop = Crop {
        eye_to_head: [0,1].map(|k| EyeView { eye: eye_to_head[k], mirror: Mirror::whole_eye(raw[k]), size: pictures[k].whole.map(|x| x as f32) }),
        areas: [crops[0]?, crops[1]?],
    };
    let began = Instant::now();
    // After an unproved hide, allow the mirror time to deliver older eye pictures.
    // The usual case still releases at the first rigorously sealed pair after two indices.
    let longest_delay_step = targets.iter().map(|t| t.delay_step).max().unwrap_or(0);
    let (_,budget) = capture_window(longest_delay_step);
    let deadline = began + budget;
    let mut verified = None;
    {
        let mut s = shared.locked();
        if s.registration != registration || s.paused || s.through != Through::World || super::turn_speed(&s.heads) > super::FAST_TURN { return None; }
        s.peek = Peek { began: Some(began), longest_delay_step, #[cfg(feature = "sandbox-eye-recording")] recording: record.map(|r| r.number), targets: targets.to_vec(), crop: Some(crop), expires: Some(deadline), ..Peek::default() };
    }
    let mut attempted = None;
    let mut acknowledged = Vec::new();
    let mut seal_ms = None;
    while Instant::now() < deadline && !stop.load(Ordering::Relaxed) {
        let frame = {
            let s = shared.locked();
            if Instant::now() >= deadline || s.peek.expires != Some(deadline) || super::turn_speed(&s.heads) > super::FAST_TURN || s.paused || s.through != Through::World || s.registration != registration {
                break;
            }
            for &(id,index,at) in &s.peek.hidden_at {
                if !acknowledged.iter().any(|(t,i,_)| *t == id && *i == index) {
                    acknowledged.push((id,index,at.duration_since(began)));
                }
            }
            s.peek.frame.clone()
        };
        if let Some(mut f) = frame.filter(|f| attempted != Some(f.index)) {
            attempted = Some(f.index);
            for (face, _) in &f.rows {
                if let Some(id) = face.track.filter(|id| !attempted_rows.contains(id)) { attempted_rows.push(id); }
            }
            let copied = reader.read_peek_into(source, crops, pictures, &mut |index| {
                let mut s = shared.locked();
                if stop.load(Ordering::Relaxed) || Instant::now() >= deadline || s.peek.expires != Some(deadline) || super::turn_speed(&s.heads) > super::FAST_TURN || s.registration != registration || s.paused || s.through != Through::World || f.index != index {
                    return false;
                }
                seal_ms = Some(began.elapsed().as_secs_f64()*1000.);
                s.peek.restore();
                true
            });
            if let Ok(index) = copied {
                let absent = |face: &Shown, picture: &Painted| [0,1].map(|k| {
                    let p = &pictures[k];
                    let view = EyeView { eye: compose(&f.head, &eye_to_head[k]), mirror: Mirror::whole_eye(raw[k]), size: p.whole.map(|v| v as f32) };
                    uncovered(face, picture, &view, p.from, orbiters_translate::pipeline::rgba(p.width, p.height, &p.rgba))
                });
                if captured_head(f.index, index, f.head).is_some() {
                    for (face, paint) in &f.rows {
                        let Some(target) = targets.iter().find(|t| Some(t.id) == face.track) else { continue };
                        let changed = changed_since_hide(&before, &pictures[0], target.bounds);
                        let eyes = absent(face,paint);
                        #[cfg(feature = "sandbox-eye-recording")]
                        if let Some(log) = record {
                            log.note(format_args!("track {} copy {} at {:?} ack {:?} head {:?} local change {changed}; paint absent in eyes {eyes:?}",target.id,f.index,seal_ms,f.acknowledgements.iter().find(|(row,_,_)| *row == target.id).map(|(_,index,at)| (index,at.duration_since(began))),f.head)); // i18n: not shown (recording diagnostics)
                            log.patch(target.id,"before-left",&before,target.bounds);
                            if let Some(right) = &before_right { log.patch(target.id,"before-right",right,target.right_bounds); }
                            for (k,name) in ["after-left","after-right"].into_iter().enumerate() {
                                let pic = &pictures[k];
                                let view = EyeView {eye:compose(&f.head,&eye_to_head[k]),mirror:Mirror::whole_eye(raw[k]),size:pic.whole.map(|x| x as f32)};
                                if readable(face,&view,[pic.from[0],pic.from[1],pic.width,pic.height]) {
                                    let area = bounds(face,&view);
                                    log.patch(target.id,name,pic,area);
                                    log.note(format_args!("track {} {name} whole-eye bounds {area:?}",target.id)); // i18n: not shown (recording diagnostics)
                                }
                            }
                            log.image(target.id,"submitted-paint",paint.width,paint.height,&paint.rgba);
                        }
                        if changed && eyes == [true,true] {
                            f.verified.push(target.id);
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
    #[cfg(feature = "sandbox-eye-recording")]
    if let Some(log) = record {
        log.note(format_args!("hide acknowledgements (row, index, request elapsed) {acknowledged:?}, last attempted frame {attempted:?}, GPU seal ms {seal_ms:?}, longest delay tier {longest_delay_step}, request budget {:?}",deadline-began)); // i18n: not shown (recording diagnostics)
    }
    verified
}

fn capture_window(failed: u8) -> (std::time::Duration, std::time::Duration) {
    use std::time::Duration;
    let delay = match failed { 0 => 0, 1 => 50, 2 => 85, _ => 125 };
    let budget = if delay == 0 { super::PEEK_BUDGET } else { Duration::from_millis(delay + 40) };
    (Duration::from_millis(delay), budget)
}

/// Start slower mirrors first so ready rows can share their sealed copy. A shorter
/// row always has its own watchdog and the first ready subset seals immediately.
fn hide_window(step: u8, longest: u8, two_indices: std::time::Duration) -> (std::time::Duration,std::time::Duration) {
    let (delay,budget) = capture_window(step);
    let offset = capture_window(longest).0.max(two_indices).saturating_sub(delay.max(two_indices));
    (offset,budget)
}

fn row_ready(step: u8, acknowledged: u32, current: u32, elapsed: std::time::Duration) -> bool {
    after_hide(acknowledged,current) && elapsed >= capture_window(step).0
}

fn quiet_pose(angular_velocity: [f32;3]) -> bool {
    orbiters_translate::geometry::norm(angular_velocity).to_degrees() <= super::FAST_TURN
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
    let Some(footprint) = footprint(face,paint,view) else { return false; };
    stroke_witnesses(paint, footprint, |u,v,channel| {
        let point = apply(&face.pose,[(u-0.5)*face.width,(0.5-v)*face.height,0.]);
        let [x,y] = view.project(point)?;
        let (x,y) = (x-from[0] as f32,y-from[1] as f32);
        let (mut lo,mut hi)=(255.0f32,0.0f32);
        for dy in [-1.,0.,1.] { for dx in [-1.,0.,1.] {
            let actual=eye.sample(x+dx,y+dy)[channel];
            lo=lo.min(actual); hi=hi.max(actual);
        }}
        Some((lo,hi))
    })
}

fn footprint(face: &Shown, paint: &Painted, view: &EyeView) -> Option<[f32;2]> {
    let [w,h] = orbiters_translate::pipeline::projected_size(face.corners(),view)?;
    (w >= 8. && h >= 8.).then(|| [(paint.width as f32/w).max(1.),(paint.height as f32/h).max(1.)])
}

pub(super) fn footprints(face:&Shown, paint:&Painted, views:&[EyeView;2]) -> Option<[[f32;2];2]> {
    Some([footprint(face,paint,&views[0])?,footprint(face,paint,&views[1])?])
}

/// A perfectly clean, uniform replacement has zero contrast at every witness. If
/// the submitted texture cannot prove even that, an opening at this scale is futile.
pub(super) fn can_prove(paint:&Painted, footprints:[[f32;2];2]) -> bool {
    let clean = |f| stroke_witnesses(paint,f,|_,_,_| Some((0.,0.)));
    clean(footprints[0]) && (footprints[0] == footprints[1] || clean(footprints[1]))
}

fn stroke_witnesses(paint:&Painted, footprint:[f32;2], actual:impl Fn(f32,f32,usize)->Option<(f32,f32)>) -> bool {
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
            let Some((lo,hi)) = actual(u,v,channel) else { return false; };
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
    fn fast_turns_and_peripheral_rows_are_ineligible_even_for_a_whole_eye_copy() {
        let view = EyeView { eye: IDENTITY, mirror: Mirror::whole_eye([-1.,1.,-1.,1.]), size: [1000.;2] };
        let source = Placed { pose: moved_by([0.,0.,-2.]), width:0.3, height:0.1, distance:2., measured:true };
        let face = Shown { track:Some(1), pose:source.pose, width:0.4, height:0.1 };
        let crop = [[0,0,1000,1000];2];
        assert!(orbiters_translate::pipeline::source_checkable(&source,&face,&[view;2],crop));
        // Ink and paint fit (edge x=550), but the native reading patch extends farther.
        let cut = [[0,0,553,1000];2];
        assert!(readable(&face,&view,cut[0]));
        assert!(!orbiters_translate::pipeline::source_checkable(&source,&face,&[view;2],cut));
        let peripheral = Shown { pose:moved_by([1.7,0.,-2.]), ..face };
        assert!(!orbiters_translate::pipeline::source_checkable(&source,&peripheral,&[view;2],crop));
        let other = EyeView { eye:moved_by([-1.9,0.,0.]), ..view };
        assert!(!orbiters_translate::pipeline::source_checkable(&source,&face,&[view,other],crop));
        assert!(quiet_pose([0., 0.1, 0.]));
        assert!(!quiet_pose([0., 0., 75_f32.to_radians()]));
    }

    #[test]
    fn capture_releases_the_next_tick_after_sealing_and_caps_unproved_hides() {
        for (misses, wait, budget) in [(0,0,85),(1,50,90),(2,85,125),(3,125,165),(12,125,165)] {
            let (after_ack, deadline) = capture_window(misses);
            assert_eq!((after_ack.as_millis(),deadline.as_millis()), (wait,budget));
            for hz in [60.,72.,90.] {
                let tick = 1000. / hz;
                let first = (0..32).find(|&n| after_hide(0,n) && f64::from(n)*tick >= wait as f64).unwrap();
                // Model a successful seal between the first eligible tick and the next render turn.
                assert!(f64::from(first)*tick < budget as f64);
                if misses == 0 { assert!(f64::from(first+1)*tick <= 50.); }
            }
        }
    }

    #[test]
    fn a_slow_row_cannot_extend_a_ready_rows_hide() {
        // Milliseconds after requesting the mixed crop, two public frame indices at 72 Hz.
        let (fast_start,fast_budget)=hide_window(0,3,std::time::Duration::from_millis(28));
        let (slow_start,slow_budget)=hide_window(3,3,std::time::Duration::from_millis(28));
        assert_eq!(fast_start.as_millis(),97);
        assert_eq!(slow_start.as_millis(),0);
        assert_eq!(fast_budget,capture_window(0).1);
        assert_eq!(slow_budget,capture_window(3).1);
        let fast_ready=fast_start+std::time::Duration::from_millis(28);
        let slow_ready=slow_start+capture_window(3).0;
        assert_eq!(fast_ready,slow_ready);
        // A late acknowledgement from the slow handle leaves the fast handle ready by itself.
        let acknowledged = [(1,0,105,fast_start),(2,3,100,std::time::Duration::from_millis(30))];
        let ready:Vec<_>=acknowledged.into_iter().filter(|(_,tier,index,ack)|
            row_ready(*tier,*index,107,fast_ready-*ack)).map(|(id,_,_,_)|id).collect();
        assert_eq!(ready,[1],"the ready subset seals now even while the other mirror is late");
    }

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
        let paint = Painted { font_descent_px: 0., top_extra_px: 0, leading_px: 0, width: 64, height: 64, rgba: pixels(true), quad_width: 1.0, quad_height: 1.0 };
        let eye = Rgba { pixels: &paint.rgba, width: 64, height: 64 };
        assert!(!uncovered(&face, &paint, &view, [31, 31], eye), "a delayed mirror still showing our label");
        let footprints=footprints(&face,&paint,&[view;2]).unwrap();
        assert!(can_prove(&paint,footprints));
        let uniform=Painted {rgba:pixels(false),..paint.clone()};
        assert!(!can_prove(&uniform,footprints),"a clean copy could never disprove this texture");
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
