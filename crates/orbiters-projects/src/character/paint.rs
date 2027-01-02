//! What a toon shader lays over its base picture and lets glow, as the shader does it at rest: colour adjustment, decals and
//! second pictures, matcaps, emission with its mask, its base colour and the UV it is laid by. Worked out once into the
//! avatar's own pictures when it is read, so nothing of it costs a frame anything.
use super::*;
use scene::{
    material::{srgb_to_linear, Props},
    texture,
};
use std::sync::OnceLock;

/// A picture as a material places it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Map {
    guid: String,
    /// The same in one number: it is looked up at every pixel.
    short: u128,
    scale: [f32; 2],
    offset: [f32; 2],
    /// Laid by the mesh's UV. Otherwise by the view, the world or a second UV, of which only its mean colour is known here.
    mesh: bool,
    /// Of what is not laid by the mesh: a matcap, of which only the disc in the middle is ever seen.
    disc: bool,
    /// How much of a matcap is from its middle to where a surface is seen from the side; 0 where it cannot be shown as the ball it is.
    ball: f32,
    /// Which of a stack of pictures.
    frame: u32,
}

/// A guid is 32 hexadecimal digits, and so a number.
fn short(guid: &str) -> u128 {
    u128::from_str_radix(guid, 16).unwrap_or_else(|_| u128::from(scene::model::xxh64(guid.as_bytes(), 0)))
}

/// A hue shift, in turns, as its shader computes it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Hue {
    by: f32,
    way: Way,
    /// Of the colour's own hue; else from red.
    shift: bool,
    /// What an emission's shift does as well.
    saturation: f32,
}

/// How a hue is turned. The three give plainly different colours for one number: a third of a turn makes red green in HSV, and
/// a duller and lighter green in OKLab.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    /// Poiyomi 7.3 to 8, and a choice from 9.0.61 on.
    Hsv,
    /// Poiyomi 9, where the choice is not another.
    Oklab,
    /// About the grey axis: Poiyomi 7.0 and VRChat's own toon shader.
    Grey,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Mask {
    pub map: Option<Map>,
    pub channel: usize,
    pub invert: bool,
    /// Added to what the picture says.
    pub plus: f32,
    /// One more mask, its channel, and how the two meet (Poiyomi's numbers).
    pub more: Option<(Map, usize, i64)>,
    pub dissolve: Option<Dissolve>,
}

/// lilToon's dissolve: a layer is only there where its measure is past the border.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Dissolve {
    /// Of a mask, else of the UV or the place on the avatar.
    map: Option<Map>,
    mode: i64,
    line: bool,
    border: f32,
    at: [f32; 4],
}

impl Dissolve {
    fn read(p: &Props, k: &str) -> Option<Self> {
        let v = p.color(&format!("{k}DissolveParams"))?;
        let mode = v[0].round() as i64;
        (1..=3).contains(&mode).then(|| Self {
            map: map(p, &format!("{k}DissolveMask"), ""),
            mode,
            line: v[1].round() == 1.,
            border: v[2],
            at: p.color(&format!("{k}DissolvePos")).unwrap_or_default(),
        })
    }

    fn there(&self, pics: &Pictures, uv: Vec2) -> bool {
        // Where on the avatar a pixel lies is not in the picture: its middle stands for all of it.
        const MIDDLE: Vec3 = Vec3::new(0., 0.8, 0.);
        let (from, turn) = (Vec3::new(self.at[0], self.at[1], self.at[2]), self.at[3]);
        let measure = match (self.mode, self.line) {
            (1, _) => self.map.as_ref().map_or(1., |m| pics.one(m, uv, 0)),
            (2, true) => (uv.x - 0.5) * turn.cos() - (uv.y - 0.5) * turn.sin() + 0.5,
            (2, false) => uv.distance(from.truncate()),
            (_, true) => MIDDLE.dot(from.normalize_or_zero()),
            _ => MIDDLE.distance(from),
        };
        measure > self.border
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Blend {
    Replace,
    Darken,
    Multiply,
    Lighten,
    Screen,
    Subtract,
    Add,
    Overlay,
    Mixed,
}

/// Where a decal lies: Poiyomi's rectangle (centre, size, turn in degrees and the sides' offsets), clipped to it.
#[derive(Clone, Debug, PartialEq)]
struct Place {
    at: [f32; 2],
    size: [f32; 2],
    turn: f32,
    sides: [f32; 4],
    symmetry: i64,
    tiled: bool,
}

#[derive(Clone, Debug, PartialEq)]
enum Step {
    /// A hue shift where its mask says, or by as much less as its mask is dark.
    Hue { mask: Mask, hue: Hue, less: bool },
    /// Every channel looked up in a gradient.
    Ramp { map: Map, strength: f32, mask: Mask },
    /// Gamma, saturation and brightness, each where its own mask says; brightness added, or times.
    Adjust { gamma: (f32, Mask), saturation: (f32, Mask), brightness: (f32, Mask), adds: bool },
    /// lilToon's: hue, saturation, value, gamma.
    Tone { mask: Option<Map>, hsvg: [f32; 4] },
    /// Times a picture and its tint.
    Detail { map: Option<Map>, tint: [f32; 3], amount: f32, mask: Mask },
    /// VRChat's own toon shader: the base's grey in a colour for each channel of a mask.
    Dye { mask: Map, colors: [[f32; 4]; 4], adds: bool },
    /// `plus` is added to how much of it is there.
    Layer { map: Option<Map>, place: Option<Place>, clip: bool, color: [f32; 4], amount: f32, plus: f32, hue: Option<Hue>, mask: Mask, blend: Blend, of_base: f32 },
    /// All of an eye but its iris ([`White`]).
    White(White),
    /// Poiyomi's: one colour, of what was there before any of its blends, laid by each of them in turn ([`MATCAP`]).
    Matcap { map: Option<Map>, color: [f32; 4], hue: Option<Hue>, mask: Mask, amounts: [f32; 5], of_base: f32, in_light: f32 },
}

/// An eye whose shader lays a small picture of an iris in the middle and draws the white round it by arithmetic ("EyeV2" of Vilar's
/// published shaders, read from their text).
#[derive(Clone, Debug, PartialEq)]
struct White {
    /// How much of the UV the picture of the iris takes, and how soft its edge is.
    iris: f32,
    soft: f32,
    /// In the middle, towards the edge, and round the iris; linear.
    white: [f32; 4],
    blood: [f32; 4],
    ring: [f32; 4],
}

impl White {
    fn over(&self, uv: Vec2, base: Vec3) -> Vec3 {
        let c = uv - uv.floor() - 0.5;
        let k = eyes::step(0.45 - self.soft.max(1e-4), 0.45, c.length() / self.iris);
        let white = Vec4::from(self.white).lerp(Vec4::from(self.blood), eyes::step(0., 0.5, c.length())).truncate();
        let ring = (1. - (k * std::f32::consts::TAU).cos()) * 0.5 * self.ring[3];
        base.lerp(white, k).lerp(Vec4::from(self.ring).truncate(), ring.clamp(0., 1.))
    }
}

/// The blends of a matcap in their order, and what each is called.
const MATCAP: [(&str, Blend); 5] = [("Replace", Blend::Replace), ("Multiply", Blend::Multiply), ("Add", Blend::Add), ("Screen", Blend::Screen), ("Mixed", Blend::Mixed)];

#[derive(Clone, Debug, PartialEq)]
struct Glow {
    map: Option<Map>,
    place: Option<Place>,
    color: [f32; 3],
    strength: f32,
    hue: Option<Hue>,
    mask: Mask,
    of_base: f32,
    /// How many steps of the base were done when it took that colour. None: all of them.
    after: Option<usize>,
    over: Over,
}

/// Poiyomi's last word on the whole picture. What is not in proportion to the light is as it is in full light.
#[derive(Clone, Debug, PartialEq)]
struct Post {
    hue: Option<Hue>,
    tint: [f32; 3],
    saturation: f32,
    brightness: f32,
    hdr: f32,
    contrast: f32,
    lightness: f32,
    mask: Mask,
}

impl Post {
    fn read(p: &Props, hue: Option<Hue>) -> Option<Self> {
        let (a, b) = (p.linear("_PPTint", [1.; 4]), p.linear("_PPRGB", [1.; 4]));
        let s = Self {
            hue: hue.filter(|h| h.by != 0. || !h.shift),
            tint: std::array::from_fn(|i| a[i] * b[i]),
            saturation: p.number("_PPSaturation", 1.),
            brightness: p.number("_PPBrightness", 1.),
            hdr: p.number("_PPHDR", 0.),
            contrast: p.number("_PPContrast", 1.),
            lightness: p.number("_PPLightness", 0.),
            mask: Mask {
                map: map(p, "_PPMask", "_PPMaskUV"),
                channel: p.number("_PPMaskChannel", 0.).round() as usize,
                invert: p.switched("_PPMaskInvert"),
                ..Mask::default()
            },
        };
        let same = Self { hue: None, tint: [1.; 3], saturation: 1., brightness: 1., hdr: 0., contrast: 1., lightness: 0., mask: s.mask.clone() };
        (s != same).then_some(s)
    }

    /// A surface's colour, or a light of its own: that takes only what is in proportion.
    fn on(&self, pics: &Pictures, uv: Vec2, from: Vec3, light: bool) -> Vec3 {
        let mut c = self.hue.map_or(from, |h| h.on(from)) * Vec3::from(self.tint);
        c = Vec3::splat(c.dot(LUMA)).lerp(c, self.saturation);
        if !light {
            c = c.lerp(c.map(srgb_to_linear), self.hdr);
            c = Vec3::splat(0.5).lerp(c, self.contrast);
        }
        c = c * self.brightness + if light { 0. } else { self.lightness };
        from.lerp(c, self.mask.at(pics, uv)).max(Vec3::ZERO)
    }
}

/// What a glow leaves of the colour under it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Over {
    /// All of it.
    Nothing,
    /// Poiyomi's: as much less as it is bright, with its own colour laid there as well.
    Bright,
    /// lilToon's: as much less as it covers.
    Cover,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Paint {
    /// The base colour picture is not laid by the mesh's UV.
    around: Option<Map>,
    /// What is done to the picture before its colour, and after.
    first: Vec<Step>,
    base: Vec<Step>,
    post: Option<Post>,
    glow: Vec<Glow>,
    holes: Option<Holes>,
    fade: Option<Fade>,
    pub(super) rims: Vec<rims::Rimmed>,
}

/// What Poiyomi does last to how much of a surface is there: a number added, then what its matcaps make of it. A lens before an eye is
/// white and has no picture; this alone makes it one that is seen through.
#[derive(Clone, Debug, PartialEq)]
struct Fade {
    /// It is seen through, and not cut out: what lies behind it must not be covered by a light that is in one place of a matcap only.
    thin: bool,
    add: f32,
    caps: Vec<Cap>,
}

/// One matcap's part of it.
#[derive(Clone, Debug, PartialEq)]
struct Cap {
    map: Option<Map>,
    color: [f32; 4],
    mask: Mask,
    /// How far the matcap's own alpha counts.
    own: f32,
    /// How far its light counts: the brightest of its colours or their grey, times or added.
    light: Option<(bool, bool, f32)>,
}

impl Fade {
    fn at(&self, pics: &Pictures, uv: Vec2, alpha: f32) -> f32 {
        let mut a = (alpha + self.add).clamp(0., 1.);
        for c in &self.caps {
            let m = c.map.as_ref().map_or([1.; 4], |m| pics.mostly(m));
            if c.own != 0. {
                a *= 1. + (m[3] * c.color[3] - 1.) * c.own * c.mask.at(pics, uv);
            }
            if let Some((brightest, times, much)) = c.light {
                let light = Vec3::new(m[0] * c.color[0], m[1] * c.color[1], m[2] * c.color[2]);
                let light = if brightest { light.max_element() } else { light.dot(Vec3::new(0.299, 0.587, 0.114)) };
                a = if times { a * (1. + (light - 1.) * much) } else { (a + light * much).clamp(0., 1.) };
            }
        }
        a.clamp(0., 1.)
    }
}

/// A picture of what is there and what is not.
#[derive(Clone, Debug, PartialEq)]
struct Holes {
    mask: Mask,
    /// 1 in place of the picture's own, 2 times it, 3 added, 4 taken away.
    how: i64,
    scale: f32,
    add: f32,
    invert: bool,
}

impl Holes {
    fn at(&self, pics: &Pictures, uv: Vec2, alpha: f32) -> f32 {
        let v = (self.mask.at(pics, uv) * self.scale + self.add).clamp(0., 1.);
        let v = if self.invert { 1. - v } else { v };
        (match self.how {
            1 => v,
            3 => alpha + v,
            4 => alpha - v,
            _ => alpha * v,
        })
        .clamp(0., 1.)
    }
}

impl Default for Mask {
    fn default() -> Self {
        Self { map: None, channel: 0, invert: false, plus: 0., more: None, dissolve: None }
    }
}

pub(super) fn map(p: &Props, name: &str, uv: &str) -> Option<Map> {
    let (guid, scale, offset) = p.placed(name)?;
    let uv = p.f(uv, 0.).round() as i64;
    Some(Map { short: short(&guid), guid, scale, offset, mesh: uv == 0, disc: uv == 9, ball: 0., frame: 0 })
}

/// `ball`: how far its disc goes ([`Map::ball`]).
fn matcap(p: &Props, name: &str, ball: f32) -> Option<Map> {
    let (guid, ..) = p.placed(name)?;
    Some(Map { short: short(&guid), guid, scale: [1.; 2], offset: [0.; 2], mesh: false, disc: true, ball, frame: 0 })
}

/// Poiyomi's numbered mask (1 is the first picture's red) and how it meets another.
pub(super) fn global(p: &Props, index: &str, blend: &str) -> Option<(Map, usize, i64)> {
    let i = (p.number(index, 0.).round() as usize).checked_sub(1)?;
    let name = format!("_GlobalMaskTexture{}", i / 4);
    Some((map(p, &name, &format!("{name}UV"))?, i % 4, p.f(blend, 2.).round() as i64))
}

/// The theme colour (linear) that stands in a colour's place, its own hue, saturation and value shifts done.
pub(crate) fn theme_color(p: &Props, index: &str) -> Option<[f32; 3]> {
    let n = p.number(index, 0.).round() as i64 - 1;
    let c = p.color(&format!("_GlobalThemeColor{n}")).filter(|_| (0..4).contains(&n))?;
    let of = |k: &str| p.number(&format!("_GlobalTheme{k}{n}"), 0.);
    let (hue, saturation, value) = (of("Hue"), of("Saturation"), of("Value"));
    let c = Vec3::new(c[0], c[1], c[2]);
    if (hue, saturation, value) == (0., 0., 0.) {
        return Some(c.to_array());
    }
    // How far it is brighter than white is put back after.
    let bright = c.max_element().max(1.);
    let v = hsv(c / bright);
    Some((from_hsv(Vec3::new(v.x + hue, (v.y + saturation).clamp(0., 1.), (v.z + value).clamp(0., 1.))) * bright).to_array())
}

/// Which Poiyomi: what its file says; its name (the older ones are kept as `old versions/8.1`), else what the material has.
fn poiyomi_version(shader: &str, p: &Props) -> [u32; 2] {
    if let Some(v) = p.says.as_ref().and_then(|s| s.version) {
        return v;
    }
    let named = shader.split_once("old versions/").and_then(|(_, rest)| {
        let mut n = rest.split(['/', '.']);
        Some([n.next()?.parse().ok()?, n.next()?.parse().ok()?])
    });
    named.unwrap_or(if p.has("_MainHueShiftToggle") && !p.has("_MainColorAdjustToggle") && !p.has("_ColorGradingToggle") {
        [7, 3]
    } else if p.has("_MainColorAdjustToggle") && !p.has("_ColorGradingToggle") && !p.has("_MainHueShiftColorSpace") {
        [8, 1]
    } else {
        [9, 3]
    })
}

impl Paint {
    /// What `shader` (lower case) lays on; `None` when that is only the base picture and what the look already says.
    pub(crate) fn read(shader: &str, p: &Props) -> Option<Self> {
        let paint = if crate::scene::material::is_lil_toon(shader, p) {
            Self::lil_toon(p)
        } else if crate::scene::material::is_poiyomi(shader, p) {
            Self::poiyomi(p, poiyomi_version(shader, p))
        } else if p.has("_1st_ShadeColor") {
            Self::unity_toon(p)
        } else if shader.starts_with("vrchat/mobile/toon standard") && (p.keyword("USE_HUE_SHIFT") || p.keyword("USE_COLOR_MASK")) {
            Self::vrchat_toon(p)
        } else {
            return None;
        };
        Some(paint)
    }

    /// Makes `look` that of an eye drawn by [`White`]'s shader, if `shader` is it; says whether.
    pub(crate) fn of_an_eye(look: &mut scene::material::Look, shader: &str, p: &Props) -> bool {
        if !shader.contains("vilar/") || !shader.contains("eyev2") || p.f("_IrisSize", 0.) <= 0. {
            return false;
        }
        let iris = p.f("_IrisSize", 0.).max(0.02);
        let eye = White {
            iris,
            soft: p.f("_IrisBlend", 0.),
            white: p.linear("_Scelera", [0.647, 0.6185, 0.6185, 0.]),
            blood: p.linear("_Blood", [0.4706, 0.3737, 0.3737, 0.]),
            ring: p.linear("_IrisRing", [1., 0., 0., 1.]),
        };
        let mut s = Self::default();
        s.base.push(Step::White(eye));
        s.around = map(p, "_Albedo", "").map(|m| Map { scale: [1. / iris; 2], offset: [0.5 - 0.5 / iris; 2], ..m });
        let place = Place { at: [0.5; 2], size: [iris; 2], turn: 0., sides: [0.; 4], symmetry: 0, tiled: false };
        let (glows, strength) = (map(p, "_Emission", ""), p.f("_EmissionPower", 0.));
        s.glow.extend(glows.filter(|_| strength > 0.).map(|m| Glow {
            map: Some(m),
            place: Some(place),
            color: [1.; 3],
            strength,
            hue: None,
            mask: Mask::default(),
            of_base: 0.,
            after: None,
            over: Over::Nothing,
        }));
        (look.main_texture, look.normal_texture, look.emission_texture) = (None, None, None);
        let m = &mut look.material;
        (m.color, m.tiling, m.offset, m.emission) = ([1.; 4], [1.; 2], [0.; 2], [0.; 3]);
        (m.alpha, m.shading) = (crate::preview::Alpha::Opaque, crate::preview::Shading::Lit);
        (look.blends, look.crisp) = (None, None);
        look.surface = Some(surface::Surface::even(0., if p.f("_Specular", 0.) > 0. { p.f("_Smooth", 0.) } else { 0. }));
        look.paint = Some(s);
        true
    }

    /// VRChat's own toon shader: only what its look does not already say.
    fn vrchat_toon(p: &Props) -> Self {
        let mut s = Self::default();
        let by = p.f("_HueShift", 0.) / std::f32::consts::TAU;
        if p.keyword("USE_HUE_SHIFT") && by != 0. {
            let mask = Mask { map: map(p, "_HueShiftMask", ""), channel: p.f("_HueShiftMaskChannel", 1.).round() as usize, ..Mask::default() };
            s.base.push(Step::Hue { mask, hue: Hue { by, way: Way::Grey, shift: true, saturation: 0. }, less: false });
        }
        if let Some(mask) = map(p, "_ColorMask", "").filter(|_| p.keyword("USE_COLOR_MASK")) {
            let colors = std::array::from_fn(|i| p.linear(&format!("_ColorMaskColor{}", i + 1), [1.; 4]));
            s.base.push(Step::Dye { mask, colors, adds: p.f("_ColorMaskBlendMode", 0.) > 0.5 });
        }
        s
    }

    fn poiyomi(p: &Props, version: [u32; 2]) -> Self {
        let on = |k: &str| p.switched(k);
        // Saved before the shader learnt a choice, a material has that choice's default.
        let hue = |by: &str, way: &str, shift: &str| Hue {
            by: p.f(by, 0.),
            way: match version {
                v if v < [7, 3] => Way::Grey,
                v if v < [9, 0] => Way::Hsv,
                _ if p.number(way, 0.) > 0.5 => Way::Hsv,
                _ => Way::Oklab,
            },
            shift: p.number(shift, 1.) > 0.5,
            saturation: 0.,
        };
        let color = |k: &str, theme: &str| {
            let own = p.linear(k, [1.; 4]);
            theme_color(p, theme).map_or(own, |c| [c[0], c[1], c[2], own[3]])
        };
        let laid_as = |k: &str| match p.f(k, 0.).round() as i64 {
            1 => Blend::Darken,
            2 => Blend::Multiply,
            5 => Blend::Lighten,
            6 => Blend::Screen,
            7 => Blend::Subtract,
            8 => Blend::Add,
            9 => Blend::Overlay,
            20 => Blend::Mixed,
            _ => Blend::Replace,
        };
        let mut s = Self::default();
        s.around = map(p, "_MainTex", "_MainTexUV").filter(|m| !m.mesh);
        let invert = on("_AlphaMaskInvert");
        let add = p.f("_AlphaMaskValue", 0.);
        s.holes = map(p, "_AlphaMask", "_AlphaMaskUV").filter(|m| m.mesh && on("_MainAlphaMaskMode")).map(|map| Holes {
            mask: Mask { map: Some(map), ..Mask::default() },
            how: p.f("_MainAlphaMaskMode", 2.).round() as i64,
            scale: p.f("_AlphaMaskBlendStrength", 1.),
            add: if invert { -add } else { add },
            invert,
        });
        if version < [8, 0] {
            // There the masked colours come first.
            Self::four_colors(p, version, &color, &laid_as, &mut s);
        }
        if version < [7, 3] {
            // Always there, and on the picture before its colour.
            let saturation = (p.f("_Saturation", 0.), Mask::default());
            if saturation.0 != 0. {
                s.first.push(Step::Adjust { gamma: (1., Mask::default()), saturation, brightness: (0., Mask::default()), adds: true });
            }
            if on("_MainHueShiftToggle") {
                let mask = Mask { map: map(p, "_MainHueShiftMask", "_MainHueShiftMaskUV"), ..Mask::default() };
                s.base.push(Step::Hue { mask, hue: hue("_MainHueShift", "", ""), less: p.number("_MainHueShiftReplace", 1.) < 0.5 });
            }
        } else if on(if version < [8, 0] { "_MainHueShiftToggle" } else { "_MainColorAdjustToggle" }) {
            let picture = map(p, "_MainColorAdjustTexture", "_MainColorAdjustTextureUV");
            let mask = |channel: usize, k: &str| Mask {
                map: picture.clone(),
                channel,
                more: global(p, &format!("_Main{k}GlobalMask"), &format!("_Main{k}GlobalMaskBlendType")),
                ..Mask::default()
            };
            if on("_MainHueShiftToggle") {
                let hue = hue("_MainHueShift", "_MainHueShiftColorSpace", "_MainHueShiftSelectOrShift");
                s.base.push(Step::Hue { mask: mask(0, "Hue"), hue, less: p.number("_MainHueShiftReplace", 1.) < 0.5 });
            }
            let strength = p.f("_MainGradationStrength", 0.);
            if let Some(map) = map(p, "_MainGradationTex", "").filter(|_| on("_ColorGradingToggle") && strength != 0.) {
                s.base.push(Step::Ramp { map, strength, mask: Mask::default() });
            }
            s.base.push(Step::Adjust {
                gamma: (p.number("_MainGamma", 1.), mask(3, "Gamma")),
                saturation: (p.f("_Saturation", 0.), mask(2, "Saturation")),
                brightness: (p.f("_MainBrightness", 0.), mask(1, "Brightness")),
                adds: version < [9, 0],
            });
        }
        if on("_DetailEnabled") {
            // Twice the middle grey of a detail picture is nothing at all, and so is none.
            let map = map(p, "_DetailTex", "_DetailTexUV");
            let gain = p.number("_DetailBrightness", 1.) * if map.is_some() { 4.594_793_8 } else { 1. };
            let c = color("_DetailTint", "_DetailTintThemeIndex");
            let mask = Mask {
                map: self::map(p, "_DetailMask", "_DetailMaskUV"),
                more: global(p, "_DetailTexGlobalMask", "_DetailTexGlobalMaskBlendType"),
                ..Mask::default()
            };
            s.base.push(Step::Detail { map, tint: [c[0] * gain, c[1] * gain, c[2] * gain], amount: p.number("_DetailTexIntensity", 1.), mask });
        }
        if version >= [8, 0] {
            Self::four_colors(p, version, &color, &laid_as, &mut s);
        }
        for (i, n) in ["", "1", "2", "3"].into_iter().enumerate() {
            if !on(&format!("_DecalEnabled{n}")) {
                continue;
            }
            let v = |k: &str, d: [f32; 4]| p.color(&format!("_Decal{k}{n}")).unwrap_or(d);
            let (at, size) = (v("Position", [0.5, 0.5, 0., 0.]), v("Scale", [1.; 4]));
            let map = map(p, &format!("_DecalTexture{n}"), &format!("_DecalTexture{n}UV"));
            if map.as_ref().is_some_and(|m| !m.mesh) || !p.f(&format!("_DecalTexture{n}UV"), 0.).eq(&0.) {
                continue;
            }
            let place = Some(Place {
                at: [at[0], at[1]],
                size: [size[0], size[1]],
                turn: p.f(&format!("_DecalRotation{n}"), 0.),
                sides: v("SideOffset", [0.; 4]),
                symmetry: p.f(&format!("_DecalSymmetryMode{n}"), 0.).round() as i64,
                tiled: on(&format!("_DecalTiled{n}")),
            });
            let mask = Mask {
                map: self::map(p, "_DecalMask", "_DecalMaskUV"),
                channel: p.f(&format!("_Decal{i}MaskChannel"), i as f32).round() as usize,
                invert: false,
                more: global(p, &format!("_Decal{i}GlobalMask"), &format!("_Decal{i}GlobalMaskBlendType")),
                ..Mask::default()
            };
            let hue = on(&format!("_DecalHueShiftEnabled{n}"))
                .then(|| hue(&format!("_DecalHueShift{n}"), &format!("_DecalHueShiftColorSpace{n}"), &format!("_DecalHueShiftSelectOrShift{n}")));
            let tint = color(&format!("_DecalColor{n}"), &format!("_DecalColor{n}ThemeIndex"));
            let blend = laid_as(&format!("_DecalBlendType{n}"));
            let amount = p.f(&format!("_DecalBlendAlpha{n}"), 1.);
            let shine = p.f(&format!("_DecalEmissionStrength{n}"), 0.) * amount * tint[3];
            if shine > 0. {
                s.glow.push(Glow {
                    map: map.clone(),
                    place: place.clone(),
                    color: [tint[0], tint[1], tint[2]],
                    strength: shine,
                    hue,
                    mask: mask.clone(),
                    of_base: 0.,
                    after: None,
                    over: Over::Nothing,
                });
            }
            s.base.push(Step::Layer { map, place, clip: false, color: tint, amount, plus: 0., hue, mask, blend, of_base: 0. });
        }
        let mut fade = Fade { thin: true, add: p.number("_AlphaMod", 0.), caps: vec![] };
        for (i, n) in ["", "2", "3", "4"].into_iter().enumerate() {
            let key = |k: &str| format!("_Matcap{n}{k}");
            if !on(&key("Enable")) {
                continue;
            }
            let gain = p.f(&key("Intensity"), 1.);
            let mut tint = color(&key("Color"), &key("ColorThemeIndex"));
            tint[..3].iter_mut().for_each(|c| *c *= gain);
            let mask = Mask {
                map: map(p, &key("Mask"), &key("MaskUV")),
                channel: p.f(&key("MaskChannel"), 0.).round() as usize,
                invert: on(&key("MaskInvert")),
                more: global(p, &key("MaskGlobalMask"), &key("MaskGlobalMaskBlendType")),
                ..Mask::default()
            };
            let hue = on(&key("HueShiftEnabled")).then(|| hue(&key("HueShift"), &key("HueShiftColorSpace"), &key("HueSelectOrShift")));
            // (Laid by the reflection, as a ramp or by the light: its middle colour. One that is turned is rare, and that as well.)
            let round = matches!(p.number(&key("UVMode"), 1.).round() as i64, 0 | 1) && p.number(&key("Rotation"), 0.) == 0.;
            let picture = matcap(p, &format!("_Matcap{n}"), if round { p.number(&key("Border"), 0.5).clamp(0., 0.5) } else { 0. });
            let of_base = p.f(&key("BaseColorMix"), 0.);
            let own = p.number(&key("AlphaOverride"), 0.);
            let light = p.switched(&key("ApplyToAlphaEnabled")).then(|| {
                let f = |k: &str, otherwise: f32| p.number(&key(k), otherwise);
                (f("ApplyToAlphaSourceBlend", 0.) > 0.5, f("ApplyToAlphaBlendType", 0.) > 0.5, f("ApplyToAlphaBlending", 1.))
            });
            if own != 0. || light.is_some() {
                fade.caps.push(Cap { map: picture.clone(), color: tint, mask: mask.clone(), own, light });
            }
            // "Unlit Add" is added to the light as it is, like what glows.
            let shine = (p.f(&key("EmissionStrength"), 0.) + p.f(&key("AddToLight"), 0.)) * tint[3];
            if shine > 0. {
                let (map, mask, after) = (picture.clone(), mask.clone(), Some(s.base.len()));
                s.glow.push(Glow { map, place: None, color: [tint[0], tint[1], tint[2]], strength: shine, hue, mask, of_base, after, over: Over::Nothing });
            }
            let amounts = MATCAP.map(|(k, how)| p.f(&key(k), if i == 0 && how == Blend::Replace { 1. } else { 0. }));
            if amounts.iter().any(|a| *a > 0.) {
                let in_light = p.number(&key("LightMask"), 0.).clamp(0., 1.);
                s.base.push(Step::Matcap { map: picture, color: tint, hue, mask, amounts, of_base, in_light });
            }
        }
        if let Some(mut film) = map(p, "_FlipbookTexArray", "_FlipbookTexArrayUV").filter(|_| on("_EnableFlipbook")) {
            // A film: the picture it stands at, else its first.
            film.frame = match (on("_FlipbookManualFrameControl"), on("_FlipbookStartAndEnd")) {
                (true, _) => p.f("_FlipbookCurrentFrame", 0.),
                (_, true) => p.f("_FlipbookStartFrame", 0.),
                _ => p.f("_FlipbookFrameOffset", 0.),
            }
            .max(0.) as u32;
            let hue = on("_FlipbookHueShiftEnabled").then(|| hue("_FlipbookHueShift", "_FlipbookHueShiftColorSpace", "_FlipbookHueSelectOrShift"));
            let [w, h, x, y] = p.color("_FlipbookScaleOffset").unwrap_or([1., 1., 0., 0.]);
            let place = film.mesh.then(|| Place {
                at: [0.5 + x, 0.5 + y],
                size: [w, h],
                turn: p.f("_FlipbookRotation", 0.),
                sides: p.color("_FlipbookSideOffset").unwrap_or_default(),
                symmetry: 0,
                tiled: on("_FlipbookTiled"),
            });
            let mask = Mask {
                map: map(p, "_FlipbookMask", "_FlipbookMaskUV"),
                channel: p.f("_FlipbookMaskChannel", 0.).round() as usize,
                more: global(p, "_FlipbookMaskGlobalMask", "_FlipbookMaskGlobalMaskBlendType"),
                ..Mask::default()
            };
            let tint = color("_FlipbookColor", "_FlipbookColorThemeIndex");
            let amount = p.f("_FlipbookReplace", 1.);
            let shine = p.f("_FlipbookEmissionStrength", 0.) * amount * tint[3];
            let map = Some(film);
            if shine > 0. {
                let (map, place, mask) = (map.clone(), place.clone(), mask.clone());
                s.glow.push(Glow { map, place, color: [tint[0], tint[1], tint[2]], strength: shine, hue, mask, of_base: 0., after: None, over: Over::Nothing });
            }
            s.base.push(Step::Layer { map, place, clip: false, color: tint, amount, plus: 0., hue, mask, blend: laid_as("_FlipbookBlendType"), of_base: 0. });
        }
        for (i, n) in ["", "1", "2", "3"].into_iter().enumerate() {
            let key = |k: &str| format!("_{k}{n}");
            if !on(&key("EnableEmission")) {
                continue;
            }
            let mut strength = p.f(&key("EmissionStrength"), 0.);
            if on(&key("EmissionBlinkingEnabled")) {
                strength *= (p.f(&key("EmissiveBlink_Min"), 0.) + p.f(&key("EmissiveBlink_Max"), 1.)) * 0.5;
            }
            if on(&key("EnableGITDEmission")) {
                // Glows in the dark: between its darkest and its brightest, as in most worlds.
                strength *= (p.f(&key("GITDEMinEmissionMultiplier"), 1.) + p.f(&key("GITDEMaxEmissionMultiplier"), 0.)) * 0.5;
            }
            if on(&key("ScrollingEmission")) {
                // A band that runs over the body: what it gives on the whole.
                strength *= 0.3;
            }
            if strength <= 0. {
                continue;
            }
            let c = color(&key("EmissionColor"), &format!("_EmissionColor{n}ThemeIndex"));
            let mut picture = map(p, &key("EmissionMap"), &format!("_EmissionMap{n}UV"));
            if on(&key("EmissionCenterOutEnabled")) {
                picture.iter_mut().for_each(|m| (m.mesh, m.disc) = (false, false));
            }
            s.glow.push(Glow {
                map: picture,
                place: None,
                color: [c[0], c[1], c[2]],
                strength,
                hue: on(&key("EmissionHueShiftEnabled")).then(|| Hue {
                    saturation: p.number(&key("EmissionSaturation"), 0.),
                    ..hue(&key("EmissionHueShift"), &key("EmissionHueShiftColorSpace"), &key("EmissionHueSelectOrShift"))
                }),
                mask: Mask {
                    map: map(p, &key("EmissionMask"), &format!("_EmissionMask{n}UV")),
                    channel: p.f(&format!("_EmissionMask{n}Channel"), 0.).round() as usize,
                    invert: on(&format!("_EmissionMaskInvert{n}")) || on(&format!("_EmissionMask{n}Invert")),
                    more: global(p, &format!("_EmissionMask{i}GlobalMask"), &format!("_EmissionMask{i}GlobalMaskBlendType")),
                    ..Mask::default()
                },
                of_base: p.f(&key("EmissionBaseColorAsMap"), 0.),
                after: None,
                over: if on(&format!("_EmissionReplace{i}")) { Over::Bright } else { Over::Nothing },
            });
        }
        s.fade = Some(fade).filter(|f| f.add != 0. || !f.caps.is_empty());
        if on("_PostProcess") {
            s.post = Post::read(p, Some(hue("_PPHue", "_PPHueShiftColorSpace", "_ppHueSelectOrShift")));
        }
        s.rims = rims::poiyomi(p, version, &color, &hue);
        s
    }

    /// Poiyomi's four colours, each where a channel of one mask says.
    fn four_colors(p: &Props, version: [u32; 2], color: &impl Fn(&str, &str) -> [f32; 4], laid_as: &impl Fn(&str) -> Blend, s: &mut Self) {
        // Which mask the vertices are is not in a picture.
        if !p.switched("_RGBMaskEnabled") || p.switched("_RGBUseVertexColors") || p.number("_RGBMaskType", 0.) > 0.5 {
            return;
        }
        let each = version >= [9, 0];
        for (i, name) in ["Red", "Green", "Blue", "Alpha"].into_iter().enumerate() {
            if each && !p.switched(&format!("_RGBA{name}Enable")) {
                continue;
            }
            // (Named so in 7.3.)
            let map = map(p, &format!("_{name}Texture"), &format!("_{name}TextureUV")).or_else(|| map(p, &format!("_{name}Texure"), &format!("_RGB{name}_UV")));
            let tint = color(&format!("_{name}Color"), &format!("_{name}ColorThemeIndex"));
            let add = p.f(&format!("_{name}AlphaAdd"), 0.);
            let mask = Mask {
                map: self::map(p, "_RGBMask", "_RGBMaskUV"),
                channel: if each { p.number(&format!("_Rgb{name}MaskChannel"), i as f32).round() as usize } else { i },
                plus: if each { 0. } else { add },
                more: global(p, &format!("_Rgb{name}GlobalMaskChannel"), &format!("_Rgb{name}GlobalMaskBlendType")),
                ..Mask::default()
            };
            let blend = match each {
                true => laid_as(&format!("_RGBA{name}BlendType")),
                false if p.switched("_RGBBlendMultiplicative") => Blend::Multiply,
                false => Blend::Replace,
            };
            let shine = p.number(&format!("_RGBA{name}EmissionStrength"), 0.) * (tint[3] + add).clamp(0., 1.);
            if each && shine > 0. {
                let color = [tint[0], tint[1], tint[2]];
                s.glow.push(Glow { map: map.clone(), place: None, color, strength: shine, hue: None, mask: mask.clone(), of_base: 0., after: None, over: Over::Nothing });
            }
            s.base.push(Step::Layer { map, place: None, clip: false, color: tint, amount: 1., plus: if each { add } else { 0. }, hue: None, mask, blend, of_base: 0. });
        }
    }

    fn lil_toon(p: &Props) -> Self {
        let on = |k: &str| p.f(k, 0.) > 0.5;
        let blend = |k: &str, default: f32| match p.f(k, default).round() as i64 {
            0 => Blend::Replace,
            2 => Blend::Screen,
            3 => Blend::Multiply,
            _ => Blend::Add,
        };
        let whole = |name: &str| Mask { map: map(p, name, ""), ..Mask::default() };
        let mut s = Self::default();
        s.holes = map(p, "_AlphaMask", "").filter(|_| on("_AlphaMaskMode")).map(|map| Holes {
            mask: Mask { map: Some(map), ..Mask::default() },
            how: p.f("_AlphaMaskMode", 0.).round() as i64,
            scale: p.f("_AlphaMaskScale", 1.),
            add: p.f("_AlphaMaskValue", 0.),
            invert: false,
        });
        if let Some(hsvg) = p.color("_MainTexHSVG").filter(|v| *v != [0., 1., 1., 1.]) {
            s.first.push(Step::Tone { mask: map(p, "_MainColorAdjustMask", ""), hsvg });
        }
        let strength = p.f("_MainGradationStrength", 0.);
        if let Some(map) = map(p, "_MainGradationTex", "").filter(|_| strength != 0.) {
            s.first.push(Step::Ramp { map, strength, mask: whole("_MainColorAdjustMask") });
        }
        for (flag, tint, k) in [("_UseMain2ndTex", "_Color2nd", "_Main2nd"), ("_UseMain3rdTex", "_Color3rd", "_Main3rd")] {
            let name = format!("{k}Tex");
            let uv = p.f(&format!("{name}_UVMode"), 0.).round() as i64;
            // Only on one side of a mirrored UV: which one is not in the picture.
            if !on(flag) || matches!(uv, 1..=3) || on(&format!("{name}IsLeftOnly")) || on(&format!("{name}IsRightOnly")) || on(&format!("{name}IsMSDF")) {
                continue;
            }
            let picture = if uv == 4 { matcap(p, &name, 0.) } else { map(p, &name, "") };
            let place = Place {
                at: [0.5; 2],
                size: [1.; 2],
                turn: p.f(&format!("{name}Angle"), 0.).to_degrees(),
                sides: [0.; 4],
                symmetry: i64::from(on(&format!("{name}ShouldCopy"))),
                tiled: true,
            };
            s.base.push(Step::Layer {
                map: picture,
                place: (uv == 0 && (place.turn != 0. || place.symmetry != 0)).then_some(place),
                clip: on(&format!("{name}IsDecal")),
                color: p.linear(tint, [1.; 4]),
                amount: 1.,
                plus: 0.,
                hue: None,
                mask: Mask { dissolve: Dissolve::read(p, k), ..whole(&format!("{k}BlendMask")) },
                blend: blend(&format!("{name}BlendMode"), 0.),
                of_base: 0.,
            });
        }
        for (flag, tint, k) in [("_UseMatCap", "_MatCapColor", "_MatCap"), ("_UseMatCap2nd", "_MatCap2ndColor", "_MatCap2nd")] {
            if on(flag) {
                s.base.push(Step::Layer {
                    map: matcap(p, &format!("{k}Tex"), 0.5),
                    place: None,
                    clip: false,
                    color: p.linear(tint, [1.; 4]),
                    amount: p.f(&format!("{k}Blend"), 1.),
                    plus: 0.,
                    hue: None,
                    mask: whole(&format!("{k}BlendMask")),
                    blend: blend(&format!("{k}BlendMode"), 1.),
                    of_base: p.f(&format!("{k}MainStrength"), 0.),
                });
            }
        }
        for (flag, k) in [("_UseEmission", "_Emission"), ("_UseEmission2nd", "_Emission2nd")] {
            let c = p.linear(&format!("{k}Color"), [1.; 4]);
            // Blinks between nothing and all of it, `x` strong.
            let blink = p.color(&format!("{k}Blink")).map_or(1., |b| 1. - b[0].clamp(0., 1.) * 0.5);
            let strength = p.f(&format!("{k}Blend"), 1.) * c[3] * blink;
            if !on(flag) || strength <= 0. {
                continue;
            }
            let how = blend(&format!("{k}BlendMode"), 1.);
            let uv = format!("{k}Map_UVMode");
            let of_base = p.f(&format!("{k}MainStrength"), 0.);
            if how == Blend::Multiply {
                s.base.push(Step::Layer {
                    map: map(p, &format!("{k}Map"), &uv),
                    place: None,
                    clip: false,
                    color: c,
                    amount: strength / c[3],
                    plus: 0.,
                    hue: None,
                    mask: whole(&format!("{k}BlendMask")),
                    blend: how,
                    of_base,
                });
                continue;
            }
            s.glow.push(Glow {
                map: map(p, &format!("{k}Map"), &uv),
                place: None,
                color: [c[0], c[1], c[2]],
                strength,
                hue: None,
                mask: whole(&format!("{k}BlendMask")),
                of_base,
                after: None,
                over: if how == Blend::Replace { Over::Cover } else { Over::Nothing },
            });
        }
        s.rims = rims::lil_toon(p);
        s
    }

    fn unity_toon(p: &Props) -> Self {
        let mut s = Self::default();
        if p.f("_MatCap", 0.) > 0.5 {
            s.base.push(Step::Layer {
                map: matcap(p, "_MatCap_Sampler", 0.5),
                place: None,
                clip: false,
                color: p.linear("_MatCapColor", [1.; 4]),
                amount: 1.,
                plus: 0.,
                hue: None,
                mask: Mask { map: map(p, "_Set_MatcapMask", ""), channel: 1, invert: p.f("_Inverse_MatcapMask", 0.) > 0.5, ..Mask::default() },
                blend: if p.f("_Is_BlendAddToMatCap", 1.) > 0.5 { Blend::Add } else { Blend::Multiply },
                of_base: 0.,
            });
        }
        if p.has("_Emissive_Color") {
            let c = p.linear("_Emissive_Color", [0.; 4]);
            s.glow.push(Glow {
                map: map(p, "_Emissive_Tex", ""),
                place: None,
                color: [c[0], c[1], c[2]],
                strength: 1.,
                hue: None,
                mask: Mask::default(),
                of_base: 0.,
                after: None,
                over: Over::Nothing,
            });
        }
        s
    }

    fn maps(&self) -> Vec<&Map> {
        let mut out: Vec<&Map> = self.around.iter().collect();
        for s in self.first.iter().chain(&self.base) {
            match s {
                Step::Tone { mask, .. } => out.extend(mask),
                Step::Hue { mask, .. } => out.extend(mask.maps()),
                Step::Ramp { map, mask, .. } => out.extend(std::iter::once(map).chain(mask.maps())),
                Step::Adjust { gamma, saturation, brightness, .. } => out.extend([gamma, saturation, brightness].into_iter().flat_map(|m| m.1.maps())),
                Step::Detail { map, mask, .. } => out.extend(map.iter().chain(mask.maps())),
                Step::Dye { mask, .. } => out.push(mask),
                Step::White(_) => {}
                Step::Layer { map, mask, .. } | Step::Matcap { map, mask, .. } => {
                    out.extend(map);
                    out.extend(mask.maps());
                }
            }
        }
        for g in &self.glow {
            out.extend(&g.map);
            out.extend(g.mask.maps());
        }
        if let Some(h) = &self.holes {
            out.extend(h.mask.maps());
        }
        for c in self.fade.iter().flat_map(|f| &f.caps) {
            out.extend(&c.map);
            out.extend(c.mask.maps());
        }
        out.extend(self.post.iter().flat_map(|p| p.mask.maps()));
        out
    }

    /// The files it paints with.
    pub(super) fn files(&self) -> Vec<&str> {
        self.maps().into_iter().chain(&self.around).chain(self.rims.iter().flat_map(rims::Rimmed::maps)).map(|m| m.guid.as_str()).collect()
    }

    /// Takes one matcap out of what is painted, to be shown as the ball it is, coloured by where a surface faces: painted, only its middle
    /// colour is known. The ball and how it is laid, as the two rims they are ([`RimBlend::Ball`]).
    fn ball(&mut self) -> Option<[rims::Rimmed; 2]> {
        let of_a_rim = |b: Blend| match b {
            Blend::Replace => Some(RimBlend::Replace),
            Blend::Multiply => Some(RimBlend::Multiply),
            Blend::Add => Some(RimBlend::Add),
            Blend::Screen => Some(RimBlend::Screen),
            Blend::Mixed => Some(RimBlend::Mixed),
            _ => None,
        };
        let base = self.base.iter().enumerate().find_map(|(at, s)| {
            let (map, color, hue, mask, how, much, of_base, in_light) = match s {
                Step::Matcap { map: Some(map), color, hue, mask, amounts, of_base, in_light } => {
                    let mut laid = MATCAP.iter().zip(amounts).filter(|(_, a)| **a > 0.);
                    let (((_, how), much), None) = (laid.next()?, laid.next()) else { return None };
                    (map, *color, *hue, mask, *how, *much, *of_base, *in_light)
                }
                Step::Layer { map: Some(map), place: None, clip: false, color, amount, plus: 0., hue, mask, blend, of_base } => (map, *color, *hue, mask, *blend, *amount, *of_base, 0.),
                _ => return None,
            };
            (map.ball > 0. && color[3] > 0.).then_some((Some(at), map.clone(), color, hue, mask.clone(), of_a_rim(how)?, much.clamp(0., 1.), 0., of_base, in_light))
        });
        // (Or one that only glows.)
        let glows = || {
            let g = self.glow.iter().find(|g| g.place.is_none() && g.over == Over::Nothing && g.map.as_ref().is_some_and(|m| m.ball > 0.))?;
            let [r, green, b] = g.color;
            Some((None, g.map.clone()?, [r, green, b, 1.], g.hue, g.mask.clone(), RimBlend::Add, 0., g.strength, g.of_base, 0.))
        };
        let (at, map, color, hue, mask, blend, laid, mut glow, of_base, in_light) = base.or_else(glows)?;
        // What glows of it is laid with it.
        self.glow.retain(|g| {
            let of_it = g.map.as_ref() == Some(&map) && g.place.is_none() && g.over == Over::Nothing && if at.is_some() { g.after == at } else { g.strength == glow && g.mask == mask };
            if of_it && at.is_some() {
                glow = g.strength / color[3];
            }
            !of_it
        });
        if let Some(at) = at {
            self.base.remove(at);
            self.glow.iter_mut().filter_map(|g| g.after.as_mut()).filter(|n| **n > at).for_each(|n| *n -= 1);
        }
        let (wide, short, guid) = (map.ball, map.short, map.guid);
        let round = Map { guid, short, scale: [2. * wide; 2], offset: [0.5 - wide; 2], mesh: true, disc: false, ball: 0., frame: 0 };
        let plain = Rim { of_base, laid, glow, power: 1., begins: -2., whole: -1., blend, light: [in_light, rims::IN_LIGHT[0], rims::IN_LIGHT[1]], ..Rim::default() };
        let ball = rims::Rimmed::new(Rim { blend: RimBlend::Ball, ..Rim::default() }, Some(round), [color[0], color[1], color[2], 1.], 1., hue, Mask::default());
        Some([ball, rims::Rimmed::new(plain, None, [1., 1., 1., color[3].min(1.)], 1., None, mask)])
    }

    /// Its base colour is not the main picture as it is.
    fn covers(&self) -> bool {
        self.around.is_some() || self.holes.is_some() || self.fade.is_some() || !self.first.is_empty() || !self.base.is_empty() || self.post.is_some() || self.glow.iter().any(|g| g.over != Over::Nothing)
    }
}

impl Mask {
    pub(super) fn maps(&self) -> impl Iterator<Item = &Map> {
        self.map.iter().chain(self.more.iter().map(|m| &m.0)).chain(self.dissolve.iter().filter_map(|d| d.map.as_ref()))
    }

    /// One of its pictures cannot be read: where it lets anything through is not known.
    fn lost(&self, pics: &Pictures) -> bool {
        self.maps().any(|m| pics.of(m).is_none())
    }

    fn at(&self, pics: &Pictures, uv: Vec2) -> f32 {
        if self.dissolve.as_ref().is_some_and(|d| !d.there(pics, uv)) {
            return 0.;
        }
        let of = |m: &Map, channel: usize| pics.one(m, uv, channel.min(3));
        let v = self.map.as_ref().map_or(1., |m| of(m, self.channel));
        let v = (if self.invert { 1. - v } else { v } + self.plus).clamp(0., 1.);
        let Some((m, channel, how)) = &self.more else { return v };
        let w = of(m, *channel);
        (match how {
            0 => w,
            1 => v - w,
            3 => v / w.max(1e-4),
            4 => v.min(w),
            5 => v.max(w),
            6 => (v + w) * 0.5,
            7 => v + w,
            _ => v * w,
        })
        .clamp(0., 1.)
    }
}

/// One material's pictures, decoded.
#[derive(Default)]
pub(super) struct Pictures<'a>(Vec<(u128, u32, &'a Decoded)>);
pub(super) struct Decoded {
    image: image::RgbaImage,
    /// What a byte of its colours is: linear, whether Unity reads them as sRGB or not.
    colors: &'static [f32; 256],
    /// Linear, of all of it, and of the disc in its middle.
    mean: [[f32; 4]; 2],
    /// Of that disc: its brightest place, and how much of its mean more than half of it has at the most.
    disc: OnceLock<[f32; 2]>,
}

/// Of a byte that is sRGB, and of one that is not.
fn linear(srgb: bool) -> &'static [f32; 256] {
    static TABLES: OnceLock<[[f32; 256]; 2]> = OnceLock::new();
    &TABLES.get_or_init(|| [std::array::from_fn(|i| i as f32 / 255.), std::array::from_fn(|i| srgb_to_linear(i as f32 / 255.))])[usize::from(srgb)]
}

/// `f32::round` and `f32::floor` as they are, without a call of the system's library for each: they are asked of every pixel.
#[inline(always)]
fn round(v: f32) -> f32 {
    // From there on there is nothing behind the point.
    if v.abs() < 8388608. {
        let whole = v as i32 as f32;
        if (v - whole).abs() >= 0.5 { whole + 1f32.copysign(v) } else { whole }
    } else {
        v
    }
}
#[inline(always)]
fn floor(v: f32) -> f32 {
    if v.abs() < 8388608. {
        let whole = v as i32 as f32;
        if whole > v { whole - 1. } else { whole }
    } else {
        v
    }
}
/// `x.rem_euclid(n)`: most of them are inside already.
#[inline(always)]
fn inside(x: i32, n: i32) -> u32 {
    if x >= 0 && x < n { x as u32 } else { x.rem_euclid(n) as u32 }
}

pub(super) fn to_srgb(v: f32) -> u8 {
    // Fine enough that no 8 bit value is missed at the dark end, where the curve is steepest.
    static TABLE: OnceLock<Vec<u8>> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        let curve = |v: f32| if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1. / 2.4) - 0.055 };
        (0..=16384).map(|i| (curve(i as f32 / 16384.) * 255.).round() as u8).collect()
    });
    table[round(v.clamp(0., 1.) * 16384.) as usize]
}

impl Decoded {
    /// A frame of one of Unity's own files.
    pub(super) fn native(path: &std::path::Path, frame: u32, side: u32) -> Result<Self> {
        let (image, srgb) = frames::read(path, frame)?;
        Ok(Self::of(&image, srgb, path, side))
    }

    /// `image`, which is the file `path`'s, at most `side` large.
    pub(super) fn of(image: &image::RgbaImage, srgb: bool, path: &std::path::Path, side: u32) -> Self {
        let (w, h) = image.dimensions();
        let scale = side as f32 / w.max(h) as f32;
        let image = if scale >= 1. { image.clone() } else { texture::thumbnail(image, ((w as f32 * scale) as u32).max(1), ((h as f32 * scale) as u32).max(1)) };
        // Its import's own word; Unity's default is a colour picture.
        let srgb = srgb && std::fs::read_to_string(prefab::meta_path(path)).map_or(true, |t| !t.contains("sRGBTexture: 0"));
        let mut d = Self { image, colors: linear(srgb), mean: [[0.; 4]; 2], disc: OnceLock::new() };
        let (w, h) = d.image.dimensions();
        let (mut sums, mut counts) = ([[0f64; 4]; 2], [0f64; 2]);
        let step = (w.max(h) / 128).max(1);
        for y in (0..h).step_by(step as usize) {
            for x in (0..w).step_by(step as usize) {
                let c = d.texel(x, y);
                let from = Vec2::new((x as f32 + 0.5) / w as f32 - 0.5, (y as f32 + 0.5) / h as f32 - 0.5);
                for k in 0..if from.length() < 0.47 { 2 } else { 1 } {
                    counts[k] += 1.;
                    (0..4).for_each(|i| sums[k][i] += f64::from(c[i]));
                }
            }
        }
        d.mean = std::array::from_fn(|k| sums[k].map(|v| (v / counts[k].max(1.)) as f32));
        d
    }

    /// See `disc`: little of a dark ball with a bright window on it is as bright as its mean, and all of an even one.
    fn lights(&self) -> [f32; 2] {
        *self.disc.get_or_init(|| {
            let (w, h) = self.image.dimensions();
            let step = (w.max(h) / 128).max(1) as usize;
            let places = (0..h).step_by(step).flat_map(|y| (0..w).step_by(step).map(move |x| (x, y)));
            let inside = places.filter(|&(x, y)| Vec2::new((x as f32 + 0.5) / w as f32 - 0.5, (y as f32 + 0.5) / h as f32 - 0.5).length() < 0.47);
            let mut all: Vec<f32> = inside.map(|(x, y)| Vec3::from_slice(&self.texel(x, y)).max_element()).collect();
            all.sort_unstable_by(f32::total_cmp);
            let mean = all.iter().sum::<f32>() / all.len().max(1) as f32;
            [all.last().copied().unwrap_or_default(), all.get(all.len() * 6 / 10).map_or(1., |v| (v / mean.max(1e-6)).min(1.))]
        })
    }

    fn texel(&self, x: u32, y: u32) -> [f32; 4] {
        let p = self.image.get_pixel(x, y).0;
        [self.colors[usize::from(p[0])], self.colors[usize::from(p[1])], self.colors[usize::from(p[2])], linear(false)[usize::from(p[3])]]
    }

    /// As Unity's sampler reads it: repeated, and smooth between the pixels; v goes up.
    #[inline]
    fn sample(&self, uv: Vec2) -> [f32; 4] {
        self.read(uv, self.mean[0], |x, y| self.texel(x, y))
    }

    /// One of the four alone.
    #[inline]
    fn sample_one(&self, uv: Vec2, k: usize) -> f32 {
        let table = if k < 3 { self.colors } else { linear(false) };
        self.read(uv, [self.mean[0][k]], |x, y| [table[usize::from(self.image.get_pixel(x, y).0[k])]])[0]
    }

    #[inline(always)]
    fn read<const N: usize>(&self, uv: Vec2, mean: [f32; N], texel: impl Fn(u32, u32) -> [f32; N]) -> [f32; N] {
        let (w, h) = (self.image.width() as i32, self.image.height() as i32);
        let p = Vec2::new(uv.x * w as f32, (1. - uv.y) * h as f32) - 0.5;
        if !p.is_finite() {
            return mean;
        }
        // Painted as large as it is, as most are: a pixel is a pixel.
        let near = Vec2::new(round(p.x), round(p.y));
        if (p - near).abs().max_element() < 0.01 {
            return texel(inside(near.x as i32, w), inside(near.y as i32, h));
        }
        let i = Vec2::new(floor(p.x), floor(p.y));
        let f = p - i;
        let at = |x: i32, y: i32| texel(inside(i.x as i32 + x, w), inside(i.y as i32 + y, h));
        let (a, b, c, d) = (at(0, 0), at(1, 0), at(0, 1), at(1, 1));
        std::array::from_fn(|k| (a[k] * (1. - f.x) + b[k] * f.x) * (1. - f.y) + (c[k] * (1. - f.x) + d[k] * f.x) * f.y)
    }
}

impl<'a> Pictures<'a> {
    pub(super) fn add(&mut self, guid: &str, frame: u32, d: &'a Decoded) {
        self.0.push((short(guid), frame, d));
    }

    fn of(&self, m: &Map) -> Option<&'a Decoded> {
        self.0.iter().find(|p| p.0 == m.short && p.1 == m.frame).map(|p| p.2)
    }

    /// The colour at the mesh's own UV; what cannot be read is Unity's white.
    fn at(&self, m: &Map, uv: Vec2) -> [f32; 4] {
        let Some(d) = self.of(m) else { return [1.; 4] };
        if m.mesh { d.sample(uv * Vec2::from(m.scale) + Vec2::from(m.offset)) } else { d.mean[usize::from(m.disc)] }
    }

    /// What most of a picture that is laid by the view gives: a glint in one place of it is not all of an eye.
    fn mostly(&self, m: &Map) -> [f32; 4] {
        let c = self.at(m, Vec2::splat(0.5));
        let k = self.of(m).filter(|_| m.disc).map_or(1., |d| d.lights()[1]);
        [c[0] * k, c[1] * k, c[2] * k, c[3]]
    }

    /// One channel of it.
    fn one(&self, m: &Map, uv: Vec2, k: usize) -> f32 {
        let Some(d) = self.of(m) else { return 1. };
        if m.mesh { d.sample_one(uv * Vec2::from(m.scale) + Vec2::from(m.offset), k) } else { d.mean[usize::from(m.disc)][k] }
    }

    /// Each channel looked up along a gradient, by and as the values the eye knows.
    fn ramp(&self, m: &Map, c: Vec3) -> Vec3 {
        let Some(d) = self.of(m) else { return c };
        let half = 0.5 / d.image.width() as f32;
        // Its ends hold: it does not start again.
        Vec3::from_array(std::array::from_fn(|i| srgb_to_linear(d.sample(Vec2::new((f32::from(to_srgb(c[i])) / 255.).clamp(half, 1. - half), 0.5))[i])))
    }

    /// The colour of a layer there, nothing outside of what it is clipped to.
    fn layer(&self, m: &Option<Map>, place: &Option<Place>, clip: bool, mut uv: Vec2) -> [f32; 4] {
        let mut inside = true;
        if let Some(p) = place {
            match p.symmetry {
                1 => uv.x = (uv.x - 0.5).abs() + 0.5,
                2 if uv.x < 0.5 => uv.x += 0.5,
                _ => {}
            }
            let (at, size) = (Vec2::from(p.at), Vec2::from(p.size));
            let low = Vec2::new(-p.sides[0], -p.sides[2]);
            let high = Vec2::new(p.sides[1], p.sides[3]);
            let centre = at + (low + high) * 0.5;
            let (sn, cs) = p.turn.to_radians().sin_cos();
            let d = uv - centre;
            uv = Vec2::new(d.x * cs - d.y * sn, d.x * sn + d.y * cs) + centre;
            let (from, to) = (at - size * 0.5 + low, at + size * 0.5 + high);
            uv = (uv - from) / (to - from);
            inside = p.tiled || (uv.x >= 0. && uv.y >= 0. && uv.x <= 1. && uv.y <= 1.);
        }
        if clip && inside {
            if let Some(m) = m {
                let t = uv * Vec2::from(m.scale) + Vec2::from(m.offset);
                inside = t.x >= 0. && t.y >= 0. && t.x <= 1. && t.y <= 1.;
            }
        }
        if !inside || !uv.is_finite() {
            return [0.; 4];
        }
        m.as_ref().map_or([1.; 4], |m| self.at(m, uv))
    }
}

impl Glow {
    /// How strong it may be. What is laid by another UV than the mesh's first is spread evenly here, as strong as it is on the whole:
    /// a few bright lines must not light the whole body.
    fn most(&self, pics: &Pictures) -> f32 {
        let spread = |m: &Map| !m.mesh && !m.disc;
        let picture = self.map.as_ref().filter(|m| spread(m)).map_or(1., |m| Vec3::from_slice(&pics.at(m, Vec2::ZERO)).max_element());
        let mask = if self.mask.maps().any(spread) { self.mask.at(pics, Vec2::splat(0.5)) } else { 1. };
        let mean = picture * mask;
        // A matcap's glints are brighter than white in their places, which are not known here: spread evenly they would light the whole eye.
        if let Some(d) = self.map.as_ref().filter(|m| m.disc).and_then(|m| pics.of(m)) {
            let [most, even] = d.lights();
            if most * Vec3::from(self.color).max_element() * self.strength > 1. {
                return self.strength * even;
            }
        }
        if mean < 0.9 { 0.25 / mean.max(1e-3) } else { f32::MAX }
    }

    /// Its light there, and how far it covers what is under it.
    fn at(&self, pics: &Pictures, uv: Vec2, base: Vec3) -> (Vec3, f32) {
        let mask = self.mask.at(pics, uv);
        if mask == 0. {
            return (Vec3::ZERO, 0.);
        }
        let c = pics.layer(&self.map, &self.place, false, uv);
        if c[3] == 0. {
            return (Vec3::ZERO, 0.);
        }
        let light = Vec3::new(c[0], c[1], c[2]) * Vec3::from(self.color) * Vec3::ONE.lerp(base, self.of_base.clamp(0., 1.));
        let light = self.hue.map_or(light, |h| h.on(light));
        let cover = self.strength * c[3] * mask;
        ((light * cover).max(Vec3::ZERO), cover)
    }
}

fn blend(base: Vec3, c: Vec3, how: Blend) -> Vec3 {
    match how {
        Blend::Replace => c,
        Blend::Darken => base.min(c),
        Blend::Multiply => base * c,
        Blend::Lighten => base.max(c),
        Blend::Screen => Vec3::ONE - (Vec3::ONE - base) * (Vec3::ONE - c),
        Blend::Subtract => (base - c).max(Vec3::ZERO),
        Blend::Add => base + c,
        Blend::Overlay => Vec3::from_array(std::array::from_fn(|i| if base[i] < 0.5 { 2. * base[i] * c[i] } else { 1. - 2. * (1. - base[i]) * (1. - c[i]) })),
        Blend::Mixed => base + base * c,
    }
}

fn hsv(c: Vec3) -> Vec3 {
    let (hi, lo) = (c.max_element(), c.min_element());
    let d = hi - lo;
    let h = if d <= 1e-6 {
        0.
    } else if hi == c.x {
        ((c.y - c.z) / d).rem_euclid(6.)
    } else if hi == c.y {
        (c.z - c.x) / d + 2.
    } else {
        (c.x - c.y) / d + 4.
    };
    Vec3::new(h / 6., if hi > 1e-6 { d / hi } else { 0. }, hi)
}
fn from_hsv(c: Vec3) -> Vec3 {
    let k = |n: f32| ((c.x + n).rem_euclid(1.) * 6. - 3.).abs() - 1.;
    Vec3::new(k(1.), k(2. / 3.), k(1. / 3.)).clamp(Vec3::ZERO, Vec3::ONE).map(|v| c.z * (1. - c.y + c.y * v))
}

/// How bright each colour counts, as these shaders have it.
const LUMA: Vec3 = Vec3::new(0.3, 0.59, 0.11);

impl Hue {
    fn on(&self, c: Vec3) -> Vec3 {
        let c = hue_shift(c, self.by, self.way, self.shift).max(Vec3::ZERO);
        c.lerp(Vec3::splat(c.dot(LUMA)), -self.saturation).max(Vec3::ZERO)
    }
}

/// A hue shift by `by` turns: of the colour's own hue, or from red when it selects one.
fn hue_shift(c: Vec3, by: f32, way: Way, shift: bool) -> Vec3 {
    if by == 0. && shift {
        return c;
    }
    match way {
        Way::Hsv => {
            let v = hsv(c);
            return from_hsv(Vec3::new(if shift { v.x } else { 0. } + by, v.y, v.z));
        }
        Way::Grey => {
            let ((sin, cos), k) = ((by * std::f32::consts::TAU).sin_cos(), Vec3::splat(0.57735));
            return c * cos + k.cross(c) * sin + k * k.dot(c) * (1. - cos);
        }
        Way::Oklab => {}
    }
    let c = c.max(Vec3::ZERO);
    let l = Vec3::new(c.dot(Vec3::new(0.41222146, 0.53633255, 0.051445995)), c.dot(Vec3::new(0.2119035, 0.6806995, 0.10739696)), c.dot(Vec3::new(0.08830246, 0.28171885, 0.6299787)));
    let l = l.map(f32::cbrt);
    let lab = Vec3::new(l.dot(Vec3::new(0.21045426, 0.7936178, -0.004072047)), l.dot(Vec3::new(1.9779985, -2.4285922, 0.4505937)), l.dot(Vec3::new(0.025904037, 0.78277177, -0.80867577)));
    let ab = if shift { Vec2::new(lab.y, lab.z) } else { Vec2::new(lab.y.hypot(lab.z), 0.) };
    let ab = Vec2::from_angle(by * std::f32::consts::TAU).rotate(ab);
    let l = Vec3::new(lab.x + 0.39633778 * ab.x + 0.21580376 * ab.y, lab.x - 0.105561346 * ab.x - 0.06385417 * ab.y, lab.x - 0.08948418 * ab.x - 1.2914855 * ab.y);
    let l = l * l * l;
    Vec3::new(l.dot(Vec3::new(4.0767417, -3.3077116, 0.23096994)), l.dot(Vec3::new(-1.268438, 2.6097574, -0.3413194)), l.dot(Vec3::new(-0.0041960863, -0.7034186, 1.7076147)))
}

/// One material's work: its base picture and colour, and what is laid on.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Job {
    paint: Paint,
    main: Option<Map>,
    color: [f32; 4],
    tiling: [f32; 2],
    offset: [f32; 2],
    side: u32,
    /// The colour of a rim, and how much of it there is.
    rim: bool,
}

impl Job {
    /// The files it paints with: guid, frame, and how large. What it is itself and they are is all its picture depends on.
    pub(super) fn files(&self) -> Vec<(&str, u32, u32)> {
        let layers = self.paint.maps().into_iter().map(|m| (m, self.side.min(1024)));
        self.main.iter().map(|m| (m, self.side)).chain(layers).map(|(m, side)| (m.guid.as_str(), m.frame, side)).collect()
    }

    /// The same, no larger than `side`.
    pub(super) fn small(&mut self, side: u32) {
        self.side = self.side.min(side);
    }

    /// How much there is to paint: the largest first.
    pub(super) fn weight(&self) -> u32 {
        self.side * (1 + self.paint.maps().len() as u32)
    }

    /// `base` with each of these done to it in turn.
    fn laid(&self, steps: &[Step], pics: &Pictures, uv: Vec2, mut base: Vec3) -> Vec3 {
        for s in steps {
            match s {
                Step::Hue { mask, hue, less } => {
                    let m = mask.at(pics, uv);
                    if m == 0. && !*less {
                        continue;
                    }
                    base = if *less { Hue { by: (hue.by - (1. - m)).rem_euclid(1.), ..*hue }.on(base) } else { base.lerp(hue.on(base), m) };
                }
                Step::Ramp { map, strength, mask } => {
                    let there = strength * mask.at(pics, uv);
                    if there != 0. {
                        base = base.lerp(pics.ramp(map, base), there);
                    }
                }
                Step::Adjust { gamma, saturation, brightness, adds } => {
                    if gamma.0 != 1. {
                        base = base.lerp(base.abs().powf(gamma.0), gamma.1.at(pics, uv));
                    }
                    if saturation.0 != 0. {
                        base = base.lerp(Vec3::splat(base.dot(LUMA)), -saturation.0 * saturation.1.at(pics, uv));
                    }
                    if brightness.0 != 0. {
                        let m = brightness.0 * brightness.1.at(pics, uv);
                        base = if *adds { base + m } else { base * (1. + m) };
                    }
                    base = base.clamp(Vec3::ZERO, Vec3::ONE);
                }
                Step::Detail { map, tint, amount, mask } => {
                    let there = amount * mask.at(pics, uv);
                    if there == 0. {
                        continue;
                    }
                    let c = map.as_ref().map_or([1.; 4], |m| pics.at(m, uv));
                    base *= Vec3::ONE.lerp(Vec3::new(c[0], c[1], c[2]) * Vec3::from(*tint), there);
                }
                Step::Dye { mask, colors, adds } => {
                    let (grey, m) = (base.dot(LUMA), pics.at(mask, uv));
                    for (c, m) in colors.iter().zip(m).filter(|(c, m)| m * c[3] != 0.) {
                        let own = Vec3::new(c[0], c[1], c[2]);
                        base = base.lerp(if *adds { own + grey } else { own * grey }, m * c[3]);
                    }
                }
                Step::White(eye) => base = eye.over(uv, base),
                Step::Tone { mask, hsvg } => {
                    let m = mask.as_ref().map_or(1., |m| pics.one(m, uv, 0));
                    if m == 0. {
                        continue;
                    }
                    let v = hsv(base.abs().powf(hsvg[3]));
                    let to = from_hsv(Vec3::new(v.x + hsvg[0], (v.y * hsvg[1]).clamp(0., 1.), (v.z * hsvg[2]).clamp(0., 1.)));
                    base = base.lerp(to, m);
                }
                Step::Layer { map, place, clip, color, amount, plus, hue, mask, blend: how, of_base } => {
                    // (Most layers are nowhere but in one place.)
                    let mask = mask.at(pics, uv);
                    if amount * mask == 0. {
                        continue;
                    }
                    let c = pics.layer(map, place, *clip, uv);
                    let there = ((c[3] * color[3] + plus).max(0.) * amount * mask).clamp(0., 1.);
                    if there == 0. {
                        continue;
                    }
                    let laid = Vec3::new(c[0] * color[0], c[1] * color[1], c[2] * color[2]) * Vec3::ONE.lerp(base, of_base.clamp(0., 1.));
                    let laid = hue.map_or(laid, |h| h.on(laid));
                    base = base.lerp(blend(base, laid, *how), there);
                }
                Step::Matcap { map, color, hue, mask, amounts, of_base, .. } => {
                    let mask = mask.at(pics, uv);
                    if mask == 0. {
                        continue;
                    }
                    let c = if self.paint.fade.as_ref().is_some_and(|f| f.thin) { map.as_ref().map_or([1.; 4], |m| pics.mostly(m)) } else { pics.layer(map, &None, false, uv) };
                    let laid = Vec3::new(c[0] * color[0], c[1] * color[1], c[2] * color[2]) * Vec3::ONE.lerp(base, of_base.clamp(0., 1.));
                    let laid = hue.map_or(laid, |h| h.on(laid));
                    for ((_, how), amount) in MATCAP.iter().zip(amounts).filter(|(_, a)| **a > 0.) {
                        base = base.lerp(blend(base, laid, *how), (c[3] * color[3] * amount * mask).clamp(0., 1.));
                    }
                }
            }
        }
        base
    }

    /// How large a picture `maps` ask for, none when no picture of them is laid by the mesh.
    fn size<'a>(pics: &Pictures, maps: impl Iterator<Item = &'a Map>, side: u32) -> Option<(u32, u32)> {
        let sizes = maps.filter(|m| m.mesh).filter_map(|m| pics.of(m)).map(|d| d.image.dimensions());
        let (w, h) = sizes.fold((0, 0), |a, b| (a.0.max(b.0), a.1.max(b.1)));
        (w > 0).then_some((w.min(side), h.min(side)))
    }

    /// What it is to be painted, now that its files are there.
    pub(super) fn begin<'a>(&self, pics: Pictures<'a>) -> Painting<'a> {
        // A picture that cannot be read lays nothing on: never a white body.
        let mut job = self.clone();
        let lost = |m: &Option<Map>| m.as_ref().is_some_and(|m| pics.of(m).is_none());
        let stays = |s: &Step| match s {
            Step::Layer { map, mask, .. } | Step::Matcap { map, mask, .. } | Step::Detail { map, mask, .. } => !lost(map) && !mask.lost(&pics),
            Step::Dye { mask, .. } => pics.of(mask).is_some(),
            _ => true,
        };
        for n in job.paint.glow.iter_mut().filter_map(|g| g.after.as_mut()) {
            *n = self.paint.base.iter().take(*n).filter(|s| stays(s)).count();
        }
        job.paint.first.retain(stays);
        job.paint.base.retain(stays);
        job.paint.glow.retain(|g| !lost(&g.map) && !g.mask.lost(&pics));
        job.paint.glow.iter_mut().for_each(|g| g.strength = g.strength.min(g.most(&pics)));
        if job.paint.holes.as_ref().is_some_and(|h| h.mask.lost(&pics)) {
            job.paint.holes = None;
        }
        if let Some(f) = &mut job.paint.fade {
            f.caps.retain(|c| !lost(&c.map) && !c.mask.lost(&pics));
        }
        // (Asked of what the material has, not of what is left: its own picture was given up for this one, [`Jobs::add`].)
        let base = (self.rim || self.paint.covers()).then(|| {
            let mut base = Paint { glow: vec![], ..job.paint.clone() };
            base.glow.extend(job.paint.glow.iter().filter(|g| g.over != Over::Nothing).cloned());
            let size = Self::size(&pics, job.main.iter().chain(base.maps()), self.side);
            // (Its iris is only a part of it: as fine as may be.)
            if base.base.iter().any(|s| matches!(s, Step::White(_))) { Some((self.side.min(1024), self.side.min(1024))) } else { size }
        });
        let of_base = job.paint.glow.iter().any(|g| g.of_base > 0.);
        let glow = (!job.paint.glow.is_empty()).then(|| {
            let glowing = Paint { glow: job.paint.glow.clone(), post: job.paint.post.clone(), ..Paint::default() };
            let maps = glowing.maps().into_iter().chain(job.main.iter().filter(|_| of_base));
            Self::size(&pics, maps, 1024).unwrap_or((1, 1))
        });
        let color = Vec3::from_array(std::array::from_fn(|i| srgb_to_linear(self.color[i])));
        Painting { job, pics, color, base, glow, of_base }
    }
}

/// How many lines are painted at a time.
const BAND: u32 = 32;

/// A material being painted: its base picture and its glow, each in bands that depend on nothing else.
pub(super) struct Painting<'a> {
    job: Job,
    pics: Pictures<'a>,
    /// The job's, linear.
    color: Vec3,
    /// None: it has no base picture of its own. None in there: it is one colour.
    base: Option<Option<(u32, u32)>>,
    glow: Option<(u32, u32)>,
    /// Some of what glows is in the colour of what is under it.
    of_base: bool,
}

impl Painting<'_> {
    pub(super) fn base_bands(&self) -> u32 {
        self.base.flatten().map_or(0, |s| s.1.div_ceil(BAND))
    }

    pub(super) fn glow_bands(&self) -> u32 {
        self.glow.map_or(0, |s| s.1.div_ceil(BAND))
    }

    /// Its own picture there in its colour, before any step of the base, and the picture as it is.
    fn bare(&self, uv: Vec2) -> (Vec3, [f32; 4]) {
        let c = self.job.main.as_ref().map_or([1.; 4], |m| self.pics.at(m, uv));
        (self.job.laid(&self.job.paint.first, &self.pics, uv, Vec3::new(c[0], c[1], c[2])) * self.color, c)
    }

    /// The base colour at the mesh's UV, linear, and how much of it is there.
    fn base(&self, uv: Vec2) -> (Vec3, f32) {
        let (job, pics) = (&self.job, &self.pics);
        let (base, c) = self.bare(uv);
        let base = job.laid(&job.paint.base, pics, uv, base);
        let alpha = if job.paint.fade.is_some() { c[3] * job.color[3] } else { c[3] };
        let alpha = job.paint.holes.as_ref().map_or(alpha, |h| h.at(pics, uv, alpha));
        (base.max(Vec3::ZERO), job.paint.fade.as_ref().map_or(alpha, |f| f.at(pics, uv, alpha)))
    }

    /// The base colour there that is left under what glows, and how much of it is there.
    fn left(&self, uv: Vec2) -> (Vec3, f32) {
        let (mut base, alpha) = self.base(uv);
        let (mut left, mut laid) = (1f32, Vec3::ZERO);
        for g in self.job.paint.glow.iter().filter(|g| g.over != Over::Nothing) {
            let (light, cover) = g.at(&self.pics, uv, base);
            match g.over {
                Over::Nothing => {}
                Over::Bright => laid += light,
                Over::Cover => left *= 1. - cover.clamp(0., 1.),
            }
        }
        base *= left * (1. - laid.max_element().min(1.));
        (self.job.paint.post.as_ref().map_or(base, |p| p.on(&self.pics, uv, base, false)), alpha)
    }

    /// What glows there.
    fn light(&self, uv: Vec2) -> Vec3 {
        let steps = &self.job.paint.base;
        // The base goes on from glow to glow: those of matcaps come in the order of their steps, before those of the whole base.
        let (mut base, mut done) = (if self.of_base { self.bare(uv).0 } else { Vec3::ZERO }, 0);
        let (mut glow, mut laid) = (Vec3::ZERO, Vec3::ZERO);
        for g in &self.job.paint.glow {
            let to = g.after.unwrap_or(steps.len());
            if g.of_base > 0. && to > done {
                base = self.job.laid(&steps[done..to], &self.pics, uv, base);
                done = to;
            }
            let light = g.at(&self.pics, uv, base).0;
            glow += light;
            if g.over == Over::Bright {
                laid += light;
            }
        }
        glow += laid.min(Vec3::ONE) * laid.max_element().min(1.);
        self.job.paint.post.as_ref().map_or(glow, |p| p.on(&self.pics, uv, glow, true))
    }

    /// `f` at every pixel of a band of a picture so large, line by line.
    fn band(&self, (w, h): (u32, u32), band: u32, mut f: impl FnMut(Vec2)) {
        let st = Vec2::from(self.job.tiling);
        let st = Vec2::new(if st.x == 0. { 1. } else { st.x }, if st.y == 0. { 1. } else { st.y });
        let across: Vec<f32> = (0..w).map(|x| ((x as f32 + 0.5) / w as f32 - self.job.offset[0]) / st.x).collect();
        for y in band * BAND..(band * BAND + BAND).min(h) {
            let v = (1. - (y as f32 + 0.5) / h as f32 - self.job.offset[1]) / st.y;
            across.iter().for_each(|&u| f(Vec2::new(u, v)));
        }
    }

    pub(super) fn base_band(&self, band: u32) -> Vec<u8> {
        let _t = takes("      a band of a base picture");
        let size = self.base.flatten().unwrap_or_default();
        let mut out = Vec::with_capacity((size.0 * BAND * 4) as usize);
        self.band(size, band, |uv| {
            let (c, a) = self.left(uv);
            out.extend_from_slice(&[to_srgb(c.x), to_srgb(c.y), to_srgb(c.z), round(a.clamp(0., 1.) * 255.) as u8]);
        });
        out
    }

    /// The base picture of its bands, and the colour the material has with it.
    pub(super) fn base_done(&self, bands: Vec<Vec<u8>>) -> Result<(Option<Picture>, Option<[f32; 4]>)> {
        // (What is taken away from it is taken from both together.)
        let alpha = if self.job.paint.fade.is_some() { 1. } else { self.job.color[3] };
        Ok(match self.base {
            None => (None, None),
            Some(None) => {
                let (c, a) = self.left(Vec2::splat(0.5));
                let c = [c.x, c.y, c.z].map(|v| f32::from(to_srgb(v)) / 255.);
                (None, Some([c[0], c[1], c[2], alpha * a]))
            }
            Some(Some((w, h))) => {
                let _t = takes("      a painting written");
                let pixels = bands.concat();
                // (Most masks of a rim are white all over.)
                if let (true, Some(first)) = (self.job.rim, pixels.first_chunk::<4>()) {
                    if pixels.chunks_exact(4).all(|p| p == first) {
                        return Ok((None, Some(first.map(|v| f32::from(v) / 255.))));
                    }
                }
                let img = image::RgbaImage::from_raw(w, h, pixels).context("a painted picture")?;
                (Some(encoded(&img, self.job.side)?), Some([1., 1., 1., alpha]))
            }
        })
    }

    pub(super) fn glow_band(&self, band: u32) -> Vec<Vec3> {
        let _t = takes("      a band of a glow");
        let size = self.glow.unwrap_or_default();
        let mut out = Vec::with_capacity((size.0 * BAND) as usize);
        self.band(size, band, |uv| out.push(self.light(uv)));
        out
    }

    /// The glow of its bands, and how strong it is.
    pub(super) fn glow_done(&self, bands: Vec<Vec<Vec3>>) -> Result<(Option<Picture>, [f32; 3])> {
        let light = || bands.iter().flatten();
        let peak = light().fold(0f32, |a, v| a.max(v.max_element()));
        let low = light().fold(Vec3::splat(f32::MAX), |a, v| a.min(*v));
        let high = light().fold(Vec3::ZERO, |a, v| a.max(*v));
        let Some((w, h)) = self.glow.filter(|_| peak > 0.004) else { return Ok((None, [0.; 3])) };
        if (high - low).max_element() < 0.004 {
            return Ok((None, high.to_array()));
        }
        let mut pixels = Vec::with_capacity((w * h * 4) as usize);
        light().for_each(|v| pixels.extend_from_slice(&[to_srgb(v.x / peak), to_srgb(v.y / peak), to_srgb(v.z / peak), 255]));
        Ok((Some(encoded(&image::RgbaImage::from_raw(w, h, pixels).context("a painted picture")?, 1024)?), [peak; 3]))
    }
}

pub(super) fn encoded(img: &image::RgbaImage, side: u32) -> Result<Picture> {
    let enc = texture::encode(img, side, true)?;
    Ok(Picture { width: enc.width, height: enc.height, linear: false, data: enc.bytes })
}

pub(super) struct Done {
    pub base: Option<Picture>,
    pub color: Option<[f32; 4]>,
    pub glow: Option<Picture>,
    pub emission: [f32; 3],
}

/// The materials still to be painted, by their place among the character's, and which of its rims if it is one's colour.
#[derive(Default)]
pub(super) struct Jobs(pub Vec<(Job, Vec<(usize, Option<usize>)>)>);

/// A rim is a line: its picture need not be fine. Where a ball is laid has edges of its own, those of a decal among them.
const RIM_SIDE: u32 = 512;
const LAID_SIDE: u32 = 1024;
/// A ball is smooth, and never seen larger than a part of the body.
const BALL_SIDE: u32 = 256;

impl Jobs {
    /// Takes over the base picture and the glow of material `at`; says whether the main picture itself is still wanted.
    pub(super) fn add(&mut self, at: usize, paint: Option<Paint>, m: &mut Material, main: &Option<String>, side: u32) -> bool {
        let Some(mut paint) = paint else { return true };
        m.emission = [0.; 3];
        if m.alpha == Alpha::Opaque {
            paint.holes = None;
        }
        if !matches!(m.alpha, Alpha::Cutout | Alpha::Blend | Alpha::Soft) {
            paint.fade = None;
        }
        paint.fade.iter_mut().for_each(|f| f.thin = m.alpha != Alpha::Cutout);
        // (What one sees through is as thick as its matcap says, which is worked out of its middle: that stays with it.)
        let ball = if matches!(m.alpha, Alpha::Opaque | Alpha::Cutout) && paint.rims.len() < RIMS { paint.ball() } else { None };
        let mut after_ball = false;
        for (i, rims::Rimmed { rim, main, color, hue, mask }) in ball.into_iter().flatten().chain(std::mem::take(&mut paint.rims)).enumerate() {
            m.rims.push(rim);
            let (is_ball, side) = (rim.blend == RimBlend::Ball, if after_ball { LAID_SIDE } else { RIM_SIDE });
            after_ball = is_ball;
            let base = hue.map(|hue| Step::Hue { mask: Mask::default(), hue, less: false }).into_iter().collect();
            let holes = Some(Holes { mask, how: 2, scale: 1., add: 0., invert: false });
            let color = [color[0], color[1], color[2], 1.];
            if is_ball {
                // (It is laid by no UV: what is done to all of the surface is done to it, and nothing that has a place.)
                let post = paint.post.clone().filter(|p| p.mask.map.is_none());
                let paint = Paint { base, post, ..Paint::default() };
                self.push(Job { paint, main, color, tiling: [1.; 2], offset: [0.; 2], side: BALL_SIDE, rim: true }, (at, Some(i)));
                continue;
            }
            let paint = Paint { base, holes, post: paint.post.clone(), ..Paint::default() };
            self.push(Job { paint, main, color, tiling: m.tiling, offset: m.offset, side, rim: true }, (at, Some(i)));
        }
        let covers = paint.covers();
        if !covers && paint.glow.is_empty() {
            return true;
        }
        let around = paint.around.clone();
        let main = around.or_else(|| main.clone().map(|guid| Map { short: short(&guid), guid, scale: m.tiling, offset: m.offset, mesh: true, disc: false, ball: 0., frame: 0 }));
        self.push(Job { paint, main, color: m.color, tiling: m.tiling, offset: m.offset, side, rim: false }, (at, None));
        !covers
    }

    fn push(&mut self, job: Job, to: (usize, Option<usize>)) {
        match self.0.iter_mut().find(|j| j.0 == job) {
            Some(j) => j.1.push(to),
            None => self.0.push((job, vec![to])),
        }
    }
}
