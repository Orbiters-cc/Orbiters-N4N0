//! What light falls on the character: read from the page's background behind and around it ([`Surroundings`]), so that it
//! stands in the window's own picture.
use crate::linear;
use glam::{Vec2, Vec3};
use std::f32::consts::PI;

linear! {
    /// Linear colors. From everywhere (`above`, `around`, `below`): 1 shows a surface's own color as it is. From a direction
    /// (`key`, `rim_l`, `rim_r`): π does.
    pub struct Light {
        pub above: Vec3,
        pub around: Vec3,
        pub below: Vec3,
        /// Casts the shadows. Its direction: degrees toward the character's own right (the picture's left), and up.
        pub key: Vec3,
        pub key_yaw: f32,
        pub key_pitch: f32,
        /// From behind, on the character's left (the picture's right) and right.
        pub rim_l: Vec3,
        pub rim_r: Vec3,
        /// How dark its shadow on the ground is, and where its feet touch it.
        pub shadow: f32,
        pub contact: f32,
        /// How much what a toon shader draws evenly darkens away from the key: 0 for not at all.
        pub depth: f32,
        /// The page behind the character's place: top left, top right, bottom left, bottom right in the picture.
        pub behind: [Vec3; 4],
    }
}

impl Default for Light {
    /// A quiet studio on a dark page: until the page has been looked at.
    fn default() -> Self {
        Self {
            above: Vec3::new(0.52, 0.55, 0.60),
            around: Vec3::new(0.42, 0.43, 0.45),
            below: Vec3::new(0.24, 0.24, 0.25),
            key: Vec3::new(1.0, 0.96, 0.91) * 2.8,
            key_yaw: 32.0,
            key_pitch: 42.0,
            rim_l: Vec3::new(0.60, 0.78, 1.0) * 2.4,
            rim_r: Vec3::new(0.62, 1.0, 0.82) * 1.8,
            shadow: 0.8,
            contact: 0.9,
            depth: 0.0,
            behind: [Vec3::splat(0.012); 4],
        }
    }
}

impl Light {
    /// `self` going to `to`: a change of look is followed over about a second.
    pub fn follow(&mut self, to: Light, dt: f32) {
        let k = 1.0 - (-dt.max(0.0) * 3.5).exp();
        *self = std::mem::take(self).mix(to, k);
    }

    /// The same light, its key's side told so that who goes there from `from` goes the short way round.
    pub fn nearest(mut self, from: &Light) -> Light {
        self.key_yaw += 360.0 * ((from.key_yaw - self.key_yaw) / 360.0).round();
        self
    }
}

const SIDES: usize = 12;
/// The middles of what is told apart up and down, degrees.
const HEIGHTS: [f32; 3] = [-42.0, 0.0, 42.0];
/// Fewer pixels of a direction than these say nothing of it.
const ENOUGH: f32 = 12.0;
/// The key stands so far beside whoever looks at them, and never farther.
const BESIDE: f32 = 38.0;
const FARTHEST: f32 = 75.0;

/// What is round somebody, wherever they are: its colours by where in the room they lie, as they were seen look by look.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Around {
    seen: [[Option<Vec3>; SIDES]; HEIGHTS.len()],
}

fn side_of(way: Vec3) -> usize {
    let turn = way.x.atan2(way.z) / (2.0 * PI);
    ((turn.rem_euclid(1.0) * SIDES as f32).round() as usize) % SIDES
}
fn toward(yaw: f32, pitch: f32) -> Vec3 {
    let ((s, c), (up, flat)) = (yaw.to_radians().sin_cos(), pitch.to_radians().sin_cos());
    Vec3::new(s * flat, up, c * flat)
}

impl Around {
    /// One more look: which way each pixel lies in the room, and its color as the screen has it. What was seen there before counts still.
    pub fn look(&mut self, pixels: impl IntoIterator<Item = (Vec3, [u8; 3])>) {
        let mut now = [[(Vec3::ZERO, 0.0f32); SIDES]; HEIGHTS.len()];
        for (way, c) in pixels {
            let way = way.normalize_or_zero();
            let up = way.y.clamp(-1.0, 1.0).asin().to_degrees();
            let row = if up < -21.0 { 0 } else if up > 21.0 { 2 } else { 1 };
            let sum = &mut now[row][side_of(way)];
            sum.0 += Vec3::from(c.map(linear_of));
            sum.1 += 1.0;
        }
        for (was, now) in self.seen.iter_mut().flatten().zip(now.iter().flatten()).filter(|(_, n)| n.1 >= ENOUGH) {
            let c = now.0 / now.1;
            *was = Some(was.map_or(c, |w| w.lerp(c, 0.5)));
        }
    }

    /// Nobody looked that way yet.
    pub fn unknown(&self, way: Vec3) -> bool {
        self.seen[1][side_of(way)].is_none()
    }

    /// The light there on somebody who is looked at from `from` (degrees, as a key's side): a soft key from where it is brightest, else from beside
    /// whoever looks; the edges and what comes from everywhere in the colors round them. However dark or deep these are, the avatar is seen: it gets
    /// no less light than in the quiet studio, but for a little less in the shade.
    pub fn light(&self, from: f32) -> Light {
        let quiet = Light { key_yaw: from + BESIDE, depth: 1.0, ..Light::default() };
        let known: Vec<(Vec3, Vec3)> = self.seen.iter().zip(HEIGHTS).flat_map(|(row, up)| row.iter().enumerate().filter_map(move |(k, c)| Some((toward(360.0 * k as f32 / SIDES as f32, up), (*c)?)))).collect();
        // What was not seen is as what is beside it.
        let color = |way: Vec3, tight: f32| {
            let (sum, all) = known.iter().fold((Vec3::ZERO, 0.0), |(s, a), (w, c)| {
                let near = (tight * (w.dot(way) - 1.0)).exp();
                (s + *c * near, a + near)
            });
            sum / all.max(1e-9)
        };
        let whole: Vec<(Vec3, Vec3)> = HEIGHTS.iter().flat_map(|up| (0..SIDES).map(move |k| toward(360.0 * k as f32 / SIDES as f32, *up))).map(|w| (w, color(w, 8.0))).collect();
        let mean = whole.iter().map(|(_, c)| *c).sum::<Vec3>() / whole.len() as f32;
        let page = luma(mean).clamp(0.0, 1.0);
        if known.is_empty() || page < 1e-3 {
            return quiet;
        }
        let level = 0.46 + 0.50 * page.powf(0.45);
        let (mut pull, mut strong, mut bright) = (Vec3::ZERO, 0.0, Vec3::ZERO);
        for (w, c) in &whole {
            let over = (luma(*c) - 1.05 * page).max(0.0);
            pull += *w * over;
            strong += over;
            bright += *c * over;
        }
        let (side, bright) = if strong > 1e-6 { (pull / strong, bright / strong) } else { (Vec3::ZERO, mean) };
        let sure = (side.length() * 1.4).min(1.0) * (luma(bright) / (page + 0.01) - 1.0).clamp(0.0, 1.0);
        // From behind it would leave them dark to whoever looks: from there it is the edges' to show.
        let beside = (side.x.atan2(side.z).to_degrees() - from + 180.0).rem_euclid(360.0) - 180.0;
        let key_yaw = from + BESIDE + (beside.clamp(-FARTHEST, FARTHEST) - BESIDE) * sure;
        let up = side.y.atan2(side.x.hypot(side.z)).to_degrees().clamp(22.0, 65.0);
        let share = |c: Vec3| (luma(c) / page).clamp(0.4, 2.0).sqrt();
        let row = |k: usize| whole[k * SIDES..][..SIDES].iter().map(|w| w.1).sum::<Vec3>() / SIDES as f32;
        let (below, above) = (row(0), row(2));
        // Where the edges' light stands (`stage::worn` puts them so to the key), and what is there.
        let rim = |off: f32, pitch: f32| {
            let c = color(toward(key_yaw + off, pitch), 5.0);
            tinted(c.lerp(bright, 0.25), (1.9 + 2.9 * luma(c).sqrt()) * (luma(c) / page).clamp(0.5, 1.6).sqrt(), 0.80, 0.20)
        };
        Light {
            above: toned(above, (level * 0.74 * share(above)).max(0.44), 0.30),
            around: toned(mean, (level * 0.50).max(0.35), 0.38),
            below: toned(below, (level * 0.44 * share(below)).max(0.20), 0.38),
            // (The room's color is in the shade and at the edges. A key of it would be paint: skin under purple curtains was magenta.)
            key: toned(mean.lerp(bright, 0.65), 1.0, 0.16) * (0.90 + 0.40 * level) * PI,
            key_yaw,
            key_pitch: 42.0 + (up - 42.0) * sure,
            rim_l: rim(-174.0, 28.0),
            rim_r: rim(108.0, 22.0),
            shadow: 0.82,
            contact: 0.9,
            depth: 1.0,
            behind: [mean; 4],
        }
    }
}

/// A small picture of the window's background, rows from the top, in the screen's own values (sRGB).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Surroundings {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<[u8; 4]>,
}

pub fn linear_of(c: u8) -> f32 {
    let c = f32::from(c) / 255.0;
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn luma(c: Vec3) -> f32 {
    c.dot(Vec3::new(0.2126, 0.7152, 0.0722))
}
/// `c` as bright as `to`, its hue kept but no more than `most` of its colorfulness.
fn toned(c: Vec3, to: f32, most: f32) -> Vec3 {
    tinted(c, to, most, 0.25)
}
fn tinted(c: Vec3, to: f32, most: f32, least: f32) -> Vec3 {
    let l = luma(c);
    let hue = if l > 1e-4 { c / l } else { Vec3::ONE };
    // Deep colors would leave nothing of the avatar's own.
    let hue = Vec3::ONE.lerp(hue, most);
    let hue = hue.max(Vec3::splat(least));
    hue / luma(hue) * to
}

impl Surroundings {
    /// The light in this picture on a character whose place is `x0..x1`, with the ground at `floor` and its head at `head`: shares
    /// of the picture's width and height from the top left.
    pub fn light(&self, [x0, x1]: [f32; 2], head: f32, floor: f32) -> Light {
        let (w, h) = (self.width, self.height);
        if w == 0 || h == 0 || self.pixels.len() < w * h {
            return Light::default();
        }
        let middle = Vec2::new((x0 + x1) * 0.5, (head + floor) * 0.5);
        let wide = ((x1 - x0) * 0.5).max(0.02);
        let ratio = 1.6f32;
        // Sums of color by where it comes from.
        #[derive(Clone, Copy, Default)]
        struct Sum(Vec3, f32);
        impl Sum {
            fn add(&mut self, c: Vec3, w: f32) {
                self.0 += c * w;
                self.1 += w;
            }
            fn mean(self) -> Vec3 {
                self.0 / self.1.max(1e-6)
            }
        }
        let [mut all, mut above, mut below, mut left, mut right] = [Sum::default(); 5];
        let mut behind = [Sum::default(); 4];
        let (mut pull, mut strong) = (Vec2::ZERO, 0.0f32);
        let mut bright = Sum::default();
        let at = |i: usize, n: usize| (i as f32 + 0.5) / n as f32;
        let color = |x: usize, y: usize| {
            let p = self.pixels[y * w + x];
            Vec3::new(linear_of(p[0]), linear_of(p[1]), linear_of(p[2]))
        };
        let mean = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).map(|(x, y)| luma(color(x, y))).sum::<f32>() / (w * h) as f32;
        for y in 0..h {
            for x in 0..w {
                let c = color(x, y);
                let p = Vec2::new(at(x, w), at(y, h));
                let d = (p - middle) * Vec2::new(ratio, 1.0);
                // What is near counts more.
                let near = 1.0 / (0.12 + d.length_squared());
                all.add(c, near);
                above.add(c, near * (middle.y - p.y + 0.12).max(0.0));
                below.add(c, 1.0 / (0.02 + (p - Vec2::new(middle.x, floor + 0.04)).length_squared() * 3.0));
                left.add(c, near * (-d.x + 0.05).max(0.0));
                right.add(c, near * (d.x + 0.05).max(0.0));
                let over = (luma(c) - mean * 1.05).max(0.0) * near.sqrt();
                pull += d.normalize_or_zero() * over;
                strong += over;
                bright.add(c, over * over);
                let side = usize::from(p.x > middle.x) + 2 * usize::from(p.y > middle.y);
                let off = Vec2::new((p.x - if side % 2 == 0 { x0 } else { x1 }) / wide, (p.y - if side < 2 { head } else { floor }) / 0.2);
                behind[side].add(c, (-off.length_squared()).exp() + 1e-5);
            }
        }
        let (near, bright_mean) = (all.mean(), if bright.1 > 1e-6 { bright.mean() } else { all.mean() });
        // An eye used to a dark page sees more in it: how bright the character is goes with the page, but not as far as the page.
        let page = luma(near).clamp(0.0, 1.0);
        let level = 0.46 + 0.50 * page.powf(0.45);
        let share = |c: Vec3| (luma(c) / page.max(0.004)).clamp(0.3, 2.2).sqrt();
        // One bright spot has a side, an even page none.
        let sided = if strong > 1e-6 { (pull / strong).clamp_length_max(1.0) } else { Vec2::ZERO };
        let sure = (sided.length() * 1.3).min(1.0) * (luma(bright_mean) / (page + 0.02) - 1.0).clamp(0.0, 1.0);
        let key = toned(near.lerp(bright_mean, 0.65), 1.0, 0.36).lerp(Vec3::ONE, 0.45);
        let rim = |c: Vec3, o: Vec3| {
            let more = (luma(c) / (luma(o) + luma(c)).max(1e-5) * 2.0).clamp(0.4, 1.7);
            // (Edges may take a deep color: the avatar's own is beside it.)
            tinted(c, (1.6 + 2.9 * luma(c).sqrt()) * more, 0.92, 0.12)
        };
        let (l, r) = (left.mean(), right.mean());
        Light {
            above: toned(above.mean(), level * 0.8 * share(above.mean()), 0.42),
            around: toned(near, level * 0.57, 0.42),
            below: toned(below.mean(), level * 0.62 * share(below.mean()), 0.55),
            key: key * (0.82 + 0.4 * level) * std::f32::consts::PI,
            // Picture's left is the character's right.
            key_yaw: 28.0 + (-sided.x * 52.0 - 28.0) * sure,
            key_pitch: 42.0 + (-sided.y * 25.0) * sure,
            rim_l: rim(r, l),
            rim_r: rim(l, r),
            shadow: 0.55 + 0.4 * page.sqrt(),
            contact: 0.9,
            depth: 0.0,
            behind: behind.map(Sum::mean),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(f: impl Fn(f32, f32) -> [u8; 3]) -> Surroundings {
        let (w, h) = (48, 30);
        let pixels = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).map(|(x, y)| f(x as f32 / w as f32, y as f32 / h as f32)).map(|[r, g, b]| [r, g, b, 255]).collect();
        Surroundings { width: w, height: h, pixels }
    }
    fn light(f: impl Fn(f32, f32) -> [u8; 3]) -> Light {
        picture(f).light([0.4, 0.6], 0.2, 0.85)
    }

    #[test]
    fn a_grey_page_gives_grey_light_and_a_bright_one_more_of_it() {
        let (dark, bright) = (light(|_, _| [20; 3]), light(|_, _| [230; 3]));
        for l in [&dark, &bright] {
            for c in [l.above, l.around, l.below, l.key, l.rim_l, l.rim_r] {
                assert!((c.max_element() - c.min_element()).abs() < 0.01, "{c}");
            }
        }
        assert!(luma(bright.around) > 1.4 * luma(dark.around) && luma(dark.around) > 0.1);
        assert!((bright.behind[0].x - linear_of(230)).abs() < 0.01);
    }

    #[test]
    fn light_comes_from_the_side_that_is_bright_in_its_color() {
        // A warm lamp in the picture's left.
        let l = light(|x, y| if (x - 0.1).hypot(y - 0.3) < 0.12 { [255, 190, 90] } else { [12, 14, 20] });
        assert!(l.key_yaw > 35.0, "{}", l.key_yaw);
        assert!(luma(l.rim_r) > 1.3 * luma(l.rim_l) && l.rim_r.x > l.rim_r.z);
        let l = light(|x, y| if (x - 0.9).hypot(y - 0.3) < 0.12 { [90, 140, 255] } else { [12, 14, 20] });
        assert!(l.key_yaw < 0.0, "{}", l.key_yaw);
        assert!(l.rim_l.z > l.rim_l.x);
    }

    /// A room of these colors, looked at all round.
    fn room(f: impl Fn(Vec3) -> [u8; 3]) -> Around {
        let mut a = Around::default();
        a.look((0..180).flat_map(|y| (-40..=40).map(move |p| toward(2.0 * y as f32, 2.0 * p as f32))).map(|w| (w, f(w))));
        a
    }
    /// What a white surface toward the key and one away from it have of it.
    fn lit(l: &Light) -> [Vec3; 2] {
        [l.around + l.key / PI, l.around]
    }

    #[test]
    fn the_room_gives_its_colors_and_its_bright_side_the_key() {
        // Purple curtains all round: purple light, from beside whoever looks.
        let l = room(|_| [120, 30, 140]).light(180.0);
        assert!((l.key_yaw - 218.0).abs() < 1.0, "{}", l.key_yaw);
        for c in [l.around, l.key, l.rim_l, l.rim_r] {
            assert!(c.z > 1.1 * c.y && c.x > 1.1 * c.y && c.min_element() > 0.1 * c.max_element(), "{c}");
        }
        // A warm window at their left, a blue room.
        let window = |w: Vec3| if w.x > 0.8 { [255, 200, 120] } else { [20, 30, 60] };
        let l = room(window).light(45.0);
        assert!((60.0..115.0).contains(&l.key_yaw) && l.key.x > 1.15 * l.key.z && l.around.z > l.around.x * 0.8, "{l:?}");
        // The same seen from the other side: the key stays on the side of whoever looks.
        let l = room(window).light(-90.0);
        assert!((l.key_yaw + 90.0).abs() <= FARTHEST + 0.1, "{}", l.key_yaw);
    }

    #[test]
    fn whoever_wears_a_dark_avatar_sees_it_in_every_room() {
        let quiet = lit(&Light::default()).map(luma);
        for c in [[3, 3, 4], [12, 12, 14], [60, 0, 80], [0, 0, 255], [128; 3], [255; 3]] {
            let l = room(|_| c).light(0.0);
            let now = lit(&l).map(luma);
            assert!(now[0] > 0.97 * quiet[0] && now[1] > 0.78 * quiet[1] && luma(l.rim_l).min(luma(l.rim_r)) > 1.5, "{c:?}: {now:?} for {quiet:?}");
            assert!(now[0] < 1.6 * quiet[0], "{c:?}: {now:?}");
        }
        // Nothing seen, or a black picture: the quiet studio.
        for a in [Around::default(), room(|_| [0; 3])] {
            assert_eq!(a.light(10.0), Light { key_yaw: 48.0, depth: 1.0, ..Light::default() });
        }
    }

    #[test]
    fn a_part_of_the_room_is_enough_and_the_key_goes_the_short_way() {
        let mut a = Around::default();
        assert!(a.unknown(Vec3::Z));
        a.look((0..400).map(|k| (toward(k as f32 * 0.1 - 20.0, 0.0), [200, 40, 40])));
        assert!(!a.unknown(Vec3::Z) && a.unknown(Vec3::NEG_Z));
        let l = a.light(0.0);
        assert!(l.around.x > l.around.y && l.rim_l.x > l.rim_l.y, "{l:?}");
        let from = Light { key_yaw: 170.0, ..Light::default() };
        assert_eq!(Light { key_yaw: -170.0, ..Light::default() }.nearest(&from).key_yaw, 190.0);
    }

    #[test]
    fn a_strong_color_tints_but_does_not_drown() {
        let l = light(|_, _| [0, 200, 40]);
        for c in [l.above, l.key] {
            assert!(c.min_element() > 0.15 * c.max_element(), "{c}");
        }
    }

    #[test]
    fn a_change_is_followed_and_no_picture_is_still_light() {
        let mut l = Light::default();
        let to = light(|_, _| [230; 3]);
        l.follow(to, 0.1);
        assert!(l.around.x > Light::default().around.x && l.around.x < to.around.x);
        (0..100).for_each(|_| l.follow(to, 0.1));
        assert!((l.around - to.around).length() < 1e-3);
        assert_eq!(Surroundings::default().light([0.4, 0.6], 0.2, 0.8), Light::default());
    }
}
