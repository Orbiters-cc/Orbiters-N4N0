//! Hand player lighting. Only the averaged colour of the video goes to the avatar.
//! The ring outside the tracked screen is sampled from an existing eye read, locally.
use std::time::{Duration, Instant};

type Rgb = [f32; 3];

/// Trim highlights and silhouettes separately in each channel. Ignore clipped edges
/// rather than clamping them onto the last visible pixel.
pub fn sample(rgba: &[u8], width: usize, height: usize, corners: [[f32; 2]; 4]) -> Option<Rgb> {
    sample_strided(rgba, width, height, width.checked_mul(4)?, corners)
}

/// WGC supplies a cropped BGRA slice with padding. The caller swaps red and blue
/// on the three results, leaving the full captured image untouched.
pub fn sample_strided(rgba: &[u8], width: usize, height: usize, stride: usize, corners: [[f32; 2]; 4]) -> Option<Rgb> {
    let row = width.checked_mul(4)?;
    if stride < row || height.checked_sub(1)?.checked_mul(stride)?.checked_add(row)? > rgba.len() || !corners.iter().flatten().all(|x| x.is_finite()) {
        return None;
    }
    let mut channels = [[0u8; 96]; 3];
    let mut count = 0;
    for side in 0..4 {
        let [x, y] = corners[side];
        let [x1, y1] = corners[(side + 1) % 4];
        let (dx, dy) = (x1 - x, y1 - y);
        let len = dx.hypot(dy);
        if len < 12.0 || !len.is_finite() {
            return None;
        }
        // Clockwise in image space. Step out normally, well beyond trim and grab bars.
        for offset in [0.09, 0.16] {
            for j in 0..12 {
                let t = (j as f32 + 0.5) / 12.0;
                let k = (len * offset).max(5.0) / len;
                let (u, v) = (x + dx * t + dy * k, y + dy * t - dx * k);
                if !(0.0..width as f32).contains(&u) || !(0.0..height as f32).contains(&v) {
                    continue;
                }
                let index = v as usize * stride + 4 * u as usize;
                for c in 0..3 {
                    channels[c][count] = rgba[index + c];
                }
                count += 1;
            }
        }
    }
    if count < 24 {
        return None;
    }
    Some(channels.map(|mut values| {
        values[..count].sort_unstable();
        let mid = &values[count / 5..count - count / 5];
        mid.iter().map(|&v| f32::from(v)).sum::<f32>() / (255.0 * mid.len() as f32)
    }))
}

fn luma([r, g, b]: Rgb) -> f32 {
    0.213 * r + 0.715 * g + 0.072 * b
}

/// One diffuse source. Average in approximately linear light, sampling cell
/// centres so neither the letterbox nor a single subtitle dominates.
fn video(pixels: &[u8], width: usize, height: usize) -> Option<Rgb> {
    if width == 0 || height == 0 || width.checked_mul(height)?.checked_mul(4)? > pixels.len() {
        return None;
    }
    let mut sum = [0.0f32; 3];
    for y in 0..12 {
        for x in 0..20 {
            let at = 4 * (((2 * y + 1) * height / 24) * width + (2 * x + 1) * width / 40);
            for c in 0..3 {
                sum[c] += (f32::from(pixels[at + c]) / 255.0).powi(2);
            }
        }
    }
    Some(sum.map(|x| (x / 240.0).sqrt()))
}

fn approach(current: &mut Rgb, target: Rgb, dt: f32, tau: f32, limit: f32) {
    let fraction = 1.0 - (-dt / tau).exp();
    let step = limit * dt;
    for (c, t) in current.iter_mut().zip(target) {
        *c += ((t - *c) * fraction).clamp(-step, step);
    }
}

pub struct Lighting {
    room: Rgb,
    tint: Rgb,
    applied: Rgb,
    spill: Rgb,
    last: Option<Instant>,
    frame: Option<(Instant, Rgb)>,
    sent: Option<(Instant, [u8; 3])>,
}

impl Default for Lighting {
    fn default() -> Self {
        Self { room: [0.45; 3], tint: [1.0; 3], applied: [1.0; 3], spill: [0.0; 3], last: None, frame: None, sent: None }
    }
}

impl Lighting {
    pub fn picture(&mut self, now: Instant, rgba: &[u8], width: usize, height: usize) {
        self.frame = video(rgba, width, height).map(|colour| (now, colour));
    }

    /// The compositor multiplies the texture without a second full-frame copy.
    /// Keep a readable floor and a weak colour cast, even beside saturated neon.
    /// `by_the_card`: the card says its light and the picture is painted in it ([`super::recolour`]): no tint on top.
    pub fn adapt(&mut self, now: Instant, room: Option<Rgb>, enabled: bool, by_the_card: bool) -> Option<Rgb> {
        let dt = self.last.replace(now).map_or(0.0, |t| now.saturating_duration_since(t).as_secs_f32().min(0.1));
        approach(&mut self.room, room.unwrap_or([0.45; 3]), dt, 1.2, 0.32);
        let level = luma(self.room);
        let target = self.room.map(|v| (0.50 + level * 0.82 + (v - level) * 0.16).clamp(0.48, 1.0));
        if enabled {
            approach(&mut self.tint, if room.is_some() && !by_the_card { target } else { [1.; 3] }, dt, 0.7, 0.24);
        } else {
            self.tint = [1.0; 3];
        }
        if self.applied.iter().zip(self.tint).any(|(a, b)| (a - b).abs() >= 0.002) || (!enabled && self.applied != self.tint) {
            self.applied = self.tint;
            return Some(self.tint);
        }
        None
    }

    /// At most 10 colour updates/s. No catch-up flashes after a stall. Refresh a
    /// steady colour for OSC packet loss and the service's short expiry timer.
    pub fn emit(&mut self, now: Instant, playing: bool, strength: u8) -> Option<[u8; 3]> {
        let fresh = self.frame.filter(|(t, _)| playing && strength > 0 && now.duration_since(*t) < Duration::from_millis(650));
        let Some((_, rgb)) = fresh else {
            self.spill = [0.0; 3];
            self.frame = None;
            return self.sent.take().map(|_| [0; 3]);
        };
        let age = self.sent.map_or(Duration::from_millis(100), |(t, _)| now.duration_since(t));
        if age < Duration::from_millis(100) {
            return None;
        }
        // Scale the shared OSC colour before smoothing. Leave daylight dark even
        // at maximum strength, and limit all channels together to preserve hue.
        let level = (1.0 - 1.3 * luma(self.room)).clamp(0.05, 0.92);
        let scale = f32::from(strength.min(200)) / 100.0;
        let peak = rgb.into_iter().fold(0.0_f32, f32::max);
        // The avatar shader suppresses values below .18 to keep daylight dark.
        // Lift midtones in dim rooms, including the neutral estimate while the
        // card is covered. Roll off to unity at .8 and preserve black and hue.
        let lift = ((0.8 - peak) * 3.5).clamp(0., 1.8) * ((level - 0.05) * 3.).clamp(0., 1.);
        let gain = (level * scale * (1. + lift)).min(2.0 * level - 0.05 + lift).min(1.0 / peak.max(0.1));
        approach(&mut self.spill, rgb.map(|c| c * gain), age.as_secs_f32().min(0.1), 0.55, 0.5);
        let next = self.spill.map(|v| (v * 127.0).round() as u8);
        if age < Duration::from_millis(500) && self.sent.is_some_and(|(_, prev)| prev == next) {
            return None;
        }
        self.sent = Some((now, next));
        Some(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surrounding_colour_excludes_the_movie_and_isolated_highlights() {
        let mut scene = [30, 60, 90, 255].repeat(200 * 160);
        for y in 40..120 {
            scene[4 * (200 * y + 40)..4 * (200 * y + 160)].fill(255);
        }
        scene[..200 * 25 * 4].fill(255);
        let corners = [[40., 40.], [160., 40.], [160., 120.], [40., 120.]];
        let c = sample(&scene, 200, 160, corners).unwrap();
        assert_eq!(c.map(|v| (v * 255.).round() as u8), [30, 60, 90]);
        // WGC supplies a client rectangle inside a wider texture. The pixels before
        // and after each row can be much brighter than the actual scene.
        let stride = 4 * 320;
        let mut cropped = vec![255; stride * 159 + 4 * 200];
        for (src, dst) in scene.chunks_exact(4 * 200).zip(cropped.chunks_mut(stride)) {
            dst[..src.len()].copy_from_slice(src);
        }
        assert_eq!(sample_strided(&cropped, 200, 160, stride, corners), Some(c));
        assert!(sample_strided(&cropped, 200, 160, 4 * 199, corners).is_none());
        assert!(sample(&scene[..10], 200, 160, corners).is_none());
        assert!(sample(&scene, 200, 160, [[0.; 2]; 4]).is_none());
    }

    #[test]
    fn flash_is_limited_and_pause_or_stale_video_extinguishes_it() {
        let mut light = Lighting::default();
        let now = Instant::now();
        light.picture(now, &[255, 0, 0, 255], 1, 1);
        let rgb = light.emit(now, true, 100).unwrap();
        assert!((1..=7).contains(&rgb[0]) && rgb[1..] == [0, 0]);
        assert_eq!(light.emit(now + Duration::from_millis(90), true, 100), None);
        assert_eq!(light.emit(now, false, 100), Some([0; 3]));
        assert_eq!(light.emit(now, true, 100), None);
        light.picture(now, &[255; 4], 1, 1);
        light.emit(now, true, 100);
        assert_eq!(light.emit(now + Duration::from_secs(1), true, 100), Some([0; 3]));
    }

    #[test]
    fn strength_preserves_hue_daylight_and_the_picture_and_zero_clears_immediately() {
        let start = Instant::now();
        let run = |strength, room| {
            let mut l = Lighting::default();
            for tick in 0..80 {
                let t = start + Duration::from_millis(100 * tick);
                l.adapt(t, Some([room; 3]), true, false);
                l.frame = Some((t, [0.8, 0.4, 0.2]));
                l.emit(t, true, strength);
            }
            let rgb = l.sent.unwrap().1;
            assert_eq!(l.emit(start + Duration::from_millis(7901), true, 0), Some([0; 3]));
            (rgb, l.applied)
        };
        let (normal, picture) = run(100, 0.0);
        let (low, dim_picture) = run(50, 0.0);
        let (high, bright_picture) = run(200, 0.0);
        assert_eq!(normal, [93, 47, 23]);
        assert_eq!(low, [47, 23, 12]);
        assert_eq!(high, [127, 63, 32]);
        assert_eq!(run(255, 0.0).0, high);
        assert_eq!(picture, dim_picture);
        assert_eq!(picture, bright_picture);
        assert_eq!(run(200, 1.0).0, run(100, 1.0).0);
    }

    /// A card that says its light: the picture is painted in it, so no tint comes on top; the video's light on the room is
    /// as ever.
    #[test]
    fn a_card_that_says_its_light_takes_the_tint_off_the_picture_only() {
        let start = Instant::now();
        let [(mut l, mut t), (other, _)] = [false, true].map(|by_the_card| {
            let mut l = Lighting::default();
            for tick in 0..80 {
                let t = start + Duration::from_millis(100 * tick);
                l.adapt(t, Some([0.1, 0.05, 0.05]), true, by_the_card);
                l.frame = Some((t, [0.8, 0.4, 0.2]));
                l.emit(t, true, 100);
            }
            assert_eq!(l.applied == [1.0; 3], by_the_card, "{:?}", l.applied);
            (l, start + Duration::from_millis(7900))
        });
        assert_eq!(l.sent.unwrap().1, other.sent.unwrap().1);
        // The patches come into view: the tint goes softly.
        let before = l.applied[0];
        t += Duration::from_millis(11);
        l.adapt(t, Some([0.1, 0.05, 0.05]), true, true);
        assert!(l.applied[0] - before < 0.02);
        for _ in 0..500 {
            t += Duration::from_millis(11);
            l.adapt(t, Some([0.1, 0.05, 0.05]), true, true);
        }
        assert!(l.applied.iter().all(|c| *c > 0.99), "{:?}", l.applied);
    }

    #[test]
    fn bright_rooms_keep_the_picture_bright_and_need_less_spill() {
        let start = Instant::now();
        let run = |level| {
            let mut l = Lighting::default();
            for tick in 0..100 {
                let t = start + Duration::from_millis(100 * tick);
                l.adapt(t, Some([level; 3]), true, false);
                l.picture(t, &[255; 4], 1, 1);
                l.emit(t, true, 100);
            }
            let result = (l.applied[0], l.spill[0]);
            if level == 0.0 {
                assert_eq!(l.adapt(start + Duration::from_secs(11), None, false, false), Some([1.0; 3]));
            }
            result
        };
        let (dark, near) = run(0.0);
        let (day, far) = run(1.0);
        assert!(dark >= 0.48 && dark < 0.6 && day > 0.99);
        assert!(near > 0.8 && far < 0.1);
    }
}

#[test]
fn dim_video_clears_the_avatar_shader_threshold_even_without_a_room_reading() {
    for room in [None, Some([0.06; 3])] {
        let start = Instant::now();
        let mut light = Lighting::default();
        for i in 0..60 {
            let at = start + Duration::from_millis(i * 100);
            light.adapt(at, room, true, false);
            light.picture(at, &[32, 48, 64, 255], 1, 1);
            light.emit(at, true, 100);
        }
        let [red, _, blue] = light.sent.unwrap().1;
        assert!(blue > 32 && (i32::from(red)*2 - i32::from(blue)).abs() <= 1);
        for i in 60..100 {
            let at = start + Duration::from_millis(i * 100);
            light.picture(at, &[0; 4], 1, 1);
            light.emit(at, true, 100);
        }
        assert_eq!(light.sent.unwrap().1, [0; 3]);
    }
}
