//! Eyes a shader draws by arithmetic, with no picture of its own: painted once, as the shader has them at rest, seen from
//! straight ahead and with no music. (Read from the shaders' text; "Astral" and "Revamped Astral" of !Neon/Eye Shaders.)
use super::*;
use scene::material::Props;

/// The picture of an eye, and its material's tiling and offset for it.
pub(super) type Painted = (Picture, [f32; 2], [f32; 2]);

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Eye {
    revamped: bool,
    colors: [Vec3; 2],
    contrast: f32,
    saturation: f32,
    hue: f32,
    pupil: f32,
    merge: f32,
    /// Length and thickness.
    vertical: Vec2,
    horizontal: Vec2,
    /// How far up the horizontal line lies.
    up: f32,
    dots: i32,
    dot_distance: f32,
    dot_size: f32,
    dot_merge: f32,
    bubble: f32,
    bubble_light: f32,
    bubble_sway: f32,
    see_through: bool,
    vignette: f32,
    falloff: f32,
    light: f32,
    scale: Vec2,
    offset: Vec2,
}

fn rand(p: Vec2) -> f32 {
    let v = (f64::from(p.x) * 12.9898 + f64::from(p.y) * 78.233).sin() * 43758.5453;
    (v - v.floor()) as f32
}
pub(super) fn step(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}
fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
fn noise(p: Vec2) -> f32 {
    let (id, l) = (p.floor(), p - p.floor());
    let corner = |x: f32, y: f32| {
        let a = rand(id + Vec2::new(x, y)) * 6.283;
        Vec2::new(-a.sin(), a.cos()).dot(l - Vec2::new(x, y))
    };
    let c = l * l * (3. - 2. * l);
    mix(mix(corner(0., 0.), corner(1., 0.), c.x), mix(corner(0., 1.), corner(1., 1.), c.x), c.y) + 0.5
}
fn layered(mut p: Vec2, octaves: i32) -> f32 {
    let (mut v, mut all, mut by) = (0., 0., 0.5);
    for _ in 0..octaves {
        v += noise(p) * by;
        all += by;
        p *= 2.;
        by *= 0.5;
    }
    v / all
}
fn smin(a: f32, b: f32, k: f32) -> f32 {
    // (The shaders divide by nothing when nothing merges: the smaller one.)
    if k <= 1e-5 {
        return a.min(b);
    }
    let h = (0.5 + 0.5 * (a - b) / k).clamp(0., 1.);
    mix(a, b, h) - k * h * (1. - h)
}

impl Eye {
    /// The eye of a material whose shader (lower case; empty when its file is gone) is one of these.
    pub(crate) fn read(shader: &str, p: &Props) -> Option<Self> {
        let named = shader.contains("eye shaders/") && shader.contains("astral");
        let has = ["_MainColor", "_PupilSize", "_DotCount", "_VerticalLineLength", "_VignetteThickness"].iter().all(|k| p.has(k));
        if !(named || shader.is_empty()) || !has {
            return None;
        }
        let revamped = if named { shader.contains("revamped") } else { p.has("_MainColor2") };
        let color = |k: &str| {
            // Declared as HDR: given to the shader as it is saved.
            let c = p.color(k).unwrap_or([1.; 4]);
            Vec3::new(c[0], c[1], c[2])
        };
        let f = |k: &str, otherwise: f32| p.f(k, otherwise);
        let first = color("_MainColor");
        // With no music it is as bright as its least; one that is dark then is shown as with some.
        let light = if revamped { f("_MinValue", 1.).max(0.4 * f("_Intensity", 1.).min(1.)) } else { 1. };
        let (scale, offset) = p.placing("_MainTex");
        Some(Self {
            revamped,
            colors: [first, if p.has("_MainColor2") { color("_MainColor2") } else { first }],
            contrast: f("_Contrast", 0.5).clamp(0., 1.),
            saturation: f("_MainSaturation", 0.).clamp(0., 1.),
            hue: f("_MainHueShift", 0.),
            pupil: f("_PupilSize", 0.),
            merge: f("_PupilMergeStrength", 0.),
            vertical: Vec2::new(f("_VerticalLineLength", 0.), f("_VerticalLineThickness", 0.)),
            horizontal: Vec2::new(f("_HorizontalLineLength", 0.), f("_HorizontalLineThickness", 0.)),
            up: f("_HorizontalLineYOffset", 0.),
            dots: (f("_DotCount", 6.) as i32).clamp(0, 25),
            dot_distance: f("_DotDistance", 0.),
            dot_size: f("_DotSize", 0.),
            dot_merge: f("_DotMergeStrength", 0.),
            bubble: f("_BubbleSize", 0.08),
            bubble_light: f("_BubbleBrightness", 0.1),
            bubble_sway: f("_BubbleWobbleStrength", 0.1),
            see_through: f("_VignetteTransparency", 0.) > 0.5,
            vignette: f("_VignetteThickness", 0.4),
            falloff: f("_VignetteFalloff", 0.15).max(0.),
            light,
            scale: scale.into(),
            offset: offset.into(),
        })
    }

    pub(crate) fn see_through(&self) -> bool {
        self.see_through
    }

    /// Linear colour and how much of it is there, at the shader's own UV.
    fn at(&self, uv: Vec2) -> (Vec3, f32) {
        let c = uv - 0.5;
        let r = c.length();
        let eye = c / (self.pupil * 5.).max(1e-4);
        let line = |v: Vec2, by: Vec2, less: f32| ((v * by).length() - less).clamp(0., 1.);
        let safe = |v: f32| v.max(1e-4);
        let tall = line(eye.abs() + Vec2::new(0.085, 0.), Vec2::new(1. / safe(self.vertical.y * 2.), 0.5 / safe(self.vertical.x * 2.)), 0.1);
        let wide = line((eye - Vec2::new(0., 0.3 * self.up)).abs() + Vec2::new(0., 0.082), Vec2::new(1. / safe(self.horizontal.x * 2.), 0.5 / safe(self.horizontal.y * 2.)), 0.09);
        let mut mask = smin(tall, wide, 0.1 * self.merge);
        for e in 0..self.dots {
            let sway = |k: f32| ((k.sin() * if k == e as f32 { 1. } else { 2. }).rem_euclid(1.) * 100.).sin() * 0.03;
            let q = c + Vec2::new(sway(e as f32), sway(e as f32 * 2.));
            let turned = Vec2::from_angle((360. / self.dots as f32 * e as f32).to_radians()).rotate(q);
            let d = ((turned - Vec2::new(0., -self.dot_distance)).length() - self.dot_size / 10.).clamp(0., 1.);
            mask = smin(mask, d, self.dot_merge);
        }
        let dark = mask < 0.00001;
        let mut v = 0.001 / mask.clamp(1e-6, 1.);
        let polar = Vec2::new(r * 8., c.x.atan2(c.y) / 6.28 * 120.);
        v += layered(polar, 6) * step(0.15, 0.5, r) * step(1., 0., (uv - Vec2::new(0.5, -0.1)).length());
        v *= step(1., 0., layered(uv * 10., 8) * 0.5);
        if layered(uv * 120., 3) < 0.1 {
            v += step(0.8, 0., r);
        }
        v = if dark { 0. } else { v.clamp(0., 1.) };
        let mut col = Vec3::splat(v);
        let sway = Vec2::new(0., self.bubble_sway * 0.1 * 0.2);
        let glare = (0.1 / ((uv - Vec2::new(0.5, 0.35)) * Vec2::new(0.4, 0.8)).length().max(1e-4)).min(1.);
        let bubbles = |at: Vec2, small: f32, soft: f32| {
            let mut b = 0.;
            if (at + Vec2::new(0.1, -0.1) + sway).length() < self.bubble {
                b += self.bubble_light / soft;
            }
            if (at + Vec2::new(-0.1, 0.1) + sway).length() < self.bubble / small {
                b += self.bubble_light;
            }
            b
        };
        if self.revamped {
            col += bubbles(c * 0.5, 5., 2.);
            col *= self.colors[0].lerp(self.colors[1], noise(uv * 10.).clamp(0., 1.));
            col *= glare;
        } else {
            col *= glare;
            col += bubbles(c * step(0., 1., r), 2., 5.);
            col *= self.colors[0];
        }
        let edge = |more: f32| step(self.falloff + 0.001 + self.vignette + more, -self.falloff + self.vignette + more, r);
        let there = if self.revamped {
            col *= edge(-0.03) * self.light;
            col = col.max(Vec3::ZERO).powf(mix(1., 4., self.contrast));
            col = col.lerp(Vec3::splat(col.max_element()), self.saturation);
            // Dots of this radius in every cell of a screen: how much of it they cover.
            (std::f32::consts::PI * edge(0.).powi(2)).min(1.)
        } else {
            col = (col * edge(0.)).max(Vec3::ZERO).powf(2.2);
            edge(0.05)
        };
        let k = Vec3::splat(0.57735);
        let (sin, cos) = (self.hue * std::f32::consts::TAU).sin_cos();
        col = col * cos + k.cross(col) * sin + k * k.dot(col) * (1. - cos);
        (col.clamp(Vec3::ZERO, Vec3::ONE), if self.see_through { there } else { 1. })
    }

    /// Paints it over the part of the UV that `uvs` (the mesh's own) uses: the picture and the material's tiling and offset
    /// for it.
    pub(super) fn paint(&self, uvs: impl Iterator<Item = Vec2>, limits: &Limits) -> Result<Painted> {
        let (mut low, mut high) = (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN));
        for uv in uvs.filter(|v| v.is_finite()) {
            low = low.min(uv);
            high = high.max(uv);
        }
        if !(high - low).cmpgt(Vec2::splat(1e-4)).all() || (high - low).max_element() > 8. {
            (low, high) = (Vec2::ZERO, Vec2::ONE);
        }
        // A pixel more all round: the picture repeats, and what is past one edge must not come in at the other.
        let more = (high - low) * 0.01;
        (low, high) = (low - more, high + more);
        const SIDE: u32 = 512;
        let rows: Vec<u32> = (0..SIDE).collect();
        let lines = build::in_parallel(&rows, limits, |&y| -> Result<Vec<u8>> {
            limits.check("painting eyes")?;
            let mut line = Vec::with_capacity(SIDE as usize * 4);
            for x in 0..SIDE {
                let (mut sum, mut there) = (Vec3::ZERO, 0.);
                for (dx, dy) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                    let t = Vec2::new((x as f32 + dx) / SIDE as f32, 1. - (y as f32 + dy) / SIDE as f32);
                    let (c, a) = self.at((low + (high - low) * t) * self.scale + self.offset);
                    sum += c * 0.25;
                    there += a * 0.25;
                }
                line.extend([sum.x, sum.y, sum.z].map(paint::to_srgb));
                line.push((there * 255.).round() as u8);
            }
            Ok(line)
        });
        let pixels = lines.into_iter().collect::<Result<Vec<_>>>()?.concat();
        let picture = paint::encoded(&image::RgbaImage::from_raw(SIDE, SIDE, pixels).context("a painted eye")?, SIDE)?;
        let scale = Vec2::ONE / (high - low);
        Ok((picture, scale.to_array(), (-low * scale).to_array()))
    }
}
