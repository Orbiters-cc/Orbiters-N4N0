//! What light falls on the character: read from the page's background behind and around it ([`Surroundings`]), so that it
//! stands in the window's own picture.
use crate::linear;
use glam::{Vec2, Vec3};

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
