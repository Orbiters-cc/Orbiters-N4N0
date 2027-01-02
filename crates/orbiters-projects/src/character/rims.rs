//! The light a toon shader lays along an avatar's edges, and layers that are light themselves (a glint over an eye). Both depend on
//! where they are seen from or on what is behind them, and so cannot be painted into a picture: the renderer does them, by these numbers.
use super::paint::{global, map, theme_color, Hue, Map, Mask};
use super::*;
use scene::material::{is_lil_toon, is_poiyomi, linear_to_srgb, Props};

/// A rim, and what its colour and its mask are painted from.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Rimmed {
    pub rim: Rim,
    pub main: Option<Map>,
    /// As the Inspector shows it; how much brighter it is than white is the rim's.
    pub color: [f32; 3],
    pub hue: Option<Hue>,
    pub mask: Mask,
}

impl Rimmed {
    pub(super) fn maps(&self) -> impl Iterator<Item = &Map> {
        self.main.iter().chain(self.mask.maps())
    }

    pub(super) fn new(mut rim: Rim, main: Option<Map>, [r, g, b, a]: [f32; 4], gain: f32, hue: Option<Hue>, mask: Mask) -> Self {
        let bright = r.max(g).max(b).max(1.);
        rim.color = [gain * bright, gain * bright, gain * bright, a];
        Self { rim, main, color: [r, g, b].map(|v| linear_to_srgb(v.max(0.) / bright)), hue, mask }
    }
}

/// A ramp upwards has a length, however short.
fn after(begins: f32, whole: f32) -> f32 {
    whole.max(begins + 1e-3)
}

/// The middle of a toon shader's shadow, for what is to be only in the light.
pub(super) const IN_LIGHT: [f32; 2] = [0.4, 0.6];

/// Poiyomi's two rims, in each of its three styles.
pub(super) fn poiyomi(p: &Props, version: [u32; 2], color: &impl Fn(&str, &str) -> [f32; 4], hue: &impl Fn(&str, &str, &str) -> Hue) -> Vec<Rimmed> {
    let mut out = vec![];
    for n in ["", "2"] {
        if !p.switched(&format!("_EnableRim{n}Lighting")) {
            continue;
        }
        let key = |k: &str| format!("_Rim{n}{k}");
        let f = |k: &str, otherwise: f32| p.number(&key(k), otherwise);
        let hue = p.switched(&key("HueShiftEnabled")).then(|| hue(&key("HueShift"), &key("HueShiftColorSpace"), &key("HueSelectOrShift")));
        let more = global(p, &key("GlobalMask"), &key("GlobalMaskBlendType"));
        let shadows = p.number("_LightingMode", 5.).round() != 5.;
        let theme = key("LightColorThemeIndex");
        out.push(match if version < [8, 0] { 0 } else { f("Style", 0.).round() as i64 } {
            1 => {
                let c = color(&key("LightColor"), &theme);
                let (inside, by_light) = (f("Light_InsideMask", 1e-4), p.number(&format!("_Is_LightColor_Rim{n}Light"), 1.));
                let light = if p.switched(&format!("_LightDirection_MaskOn{n}")) { [1., p.number(&format!("_Tweak_LightDirection_MaskLevel{n}"), 0.), 1.] } else { [0., 0., 1.] };
                let rim = Rim {
                    laid: by_light,
                    glow: 1. - by_light,
                    outward: true,
                    power: 2f32.powf(3. - 3. * f("Light_Power", 0.1)),
                    begins: inside,
                    whole: if p.switched(&key("Light_FeatherOff")) { after(inside, inside) } else { after(inside, 1.) },
                    light,
                    ..Rim::default()
                };
                let name = format!("_Set_Rim{n}LightMask");
                let mask = Mask {
                    map: map(p, &name, &format!("{name}UV")),
                    channel: p.number(&format!("{name}Channel"), 1.).round() as usize,
                    plus: p.number(&format!("_Tweak_Rim{n}LightMaskLevel"), 0.),
                    more,
                    ..Mask::default()
                };
                Rimmed::new(rim, None, [c[0], c[1], c[2], 1.], 1., hue, mask)
            }
            2 => lil(p, n, "ColorTexUV", theme_color(p, &theme), hue, more, shadows),
            _ => {
                let wide = -0.05 + 1.05 * f("Width", 0.8);
                if wide <= 0. {
                    continue;
                }
                let c = color(&key("LightColor"), &theme);
                let mut rim = Rim {
                    of_base: f("BaseColorMix", 0.),
                    laid: f("BlendStrength", 1.),
                    glow: f("Strength", 0.),
                    outward: p.switched(&key("LightingInvert")),
                    power: f("Power", 1.),
                    begins: wide,
                    whole: f("Sharpness", 0.25).min(wide),
                    smooth: true,
                    blend: match p.number(&if version < [9, 0] { key("BlendMode") } else { format!("_RimPoi{n}BlendMode") }, 0.).round() as i64 {
                        1 => RimBlend::Replace,
                        2 => RimBlend::Multiply,
                        3 => RimBlend::Mixed,
                        4 => RimBlend::Screen,
                        _ => RimBlend::Add,
                    },
                    light: [0., 0., 1.],
                    ..Rim::default()
                };
                let (mut gain, mut much) = (f("Brightness", 1.), c[3] * c[3]);
                if version < [8, 0] {
                    // It takes the surface's place there, more or less, and is made brighter.
                    gain = 1. + f("Brighten", 0.);
                    much *= f("LightColorBias", 1.);
                    (rim.blend, rim.of_base, rim.laid, rim.power, rim.glow) = (RimBlend::Replace, 0., 1., 1., rim.glow / gain);
                } else if version >= [10, 0] {
                    (rim.whole, rim.smooth) = ((wide - f("Blur", 0.65)).max(0.), false);
                }
                if p.switched(&key("ShadowToggle")) {
                    let by_shadow = f("ShadowMaskRampType", 0.) < 0.5;
                    let at = p.color(&key("ShadowAlpha")).unwrap_or_default();
                    let [from, to] = if by_shadow { IN_LIGHT } else { [at[0], after(at[0], at[1])] };
                    let much = if by_shadow && !shadows { 0. } else { f("ShadowMaskStrength", 1.) };
                    rim.light = if p.switched(&key("ShadowMaskInvert")) { [much, 1. - from, 1. - to] } else { [much, from, to] };
                }
                let mask = Mask {
                    map: map(p, &key("Mask"), &key("MaskUV")),
                    channel: f("MaskChannel", 0.).round() as usize,
                    invert: p.switched(&key("MaskInvert")),
                    more,
                    ..Mask::default()
                };
                Rimmed::new(rim, map(p, &key("Tex"), &key("TexUV")), [c[0], c[1], c[2], much], gain, hue, mask)
            }
        });
    }
    out
}

/// lilToon's.
pub(super) fn lil_toon(p: &Props) -> Vec<Rimmed> {
    let on = |k: &str| p.f(k, 0.) > 0.5;
    if on("_UseRim") { vec![lil(p, "", "", None, None, None, on("_UseShadow"))] } else { vec![] }
}

/// The same in Poiyomi. Its second colour, for the side away from the light, is not drawn.
fn lil(p: &Props, n: &str, uv: &str, theme: Option<[f32; 3]>, hue: Option<Hue>, more: Option<(Map, usize, i64)>, shadows: bool) -> Rimmed {
    let key = |k: &str| format!("_Rim{n}{k}");
    let f = |k: &str, otherwise: f32| p.number(&key(k), otherwise);
    let mut c = p.linear(&key("Color"), [0.66, 0.5, 0.48, 1.]);
    if let Some(t) = theme {
        c[..3].copy_from_slice(&t);
    }
    let (border, half, lit) = (f("Border", 0.5), f("Blur", 0.65) * 0.5, f("EnableLighting", 1.));
    let begins = (border - half).max(0.);
    let (turned, range) = (f("DirStrength", 0.), f("DirRange", 0.));
    let rim = Rim {
        blend: match f("BlendMode", 1.).round() as i64 {
            0 => RimBlend::Replace,
            2 => RimBlend::Screen,
            3 => RimBlend::Multiply,
            _ => RimBlend::Add,
        },
        of_base: f("MainStrength", 0.),
        laid: lit,
        glow: 1. - lit,
        outward: true,
        power: f("FresnelPower", 3.5),
        begins,
        whole: after(begins, (border + half).min(1.)),
        light: if turned > 0. { [turned, -range, after(-range, 1.)] } else { [if shadows { f("ShadowMask", 0.5) } else { 0. }, IN_LIGHT[0], IN_LIGHT[1]] },
        ..Rim::default()
    };
    let picture = map(p, &key("ColorTex"), &if uv.is_empty() { String::new() } else { key(uv) });
    // How much of it there is may be all that the picture says.
    let (main, mask) = if p.switched(&key("MaskOnlyMask")) { (None, picture) } else { (picture, None) };
    Rimmed::new(rim, main, c, 1., hue, Mask { map: mask, more, ..Mask::default() })
}

/// What a shader's `Blend` makes of it, by Unity's numbers: 0 nothing, 1 all, 2 the colour behind, 3 its own colour, 4 one less the
/// colour behind, 5 its alpha, 10 one less its alpha. `hides`: it writes its depth.
pub(crate) fn mixed(source: i64, behind: i64, hides: bool) -> Option<Alpha> {
    match (source, behind) {
        (4, 1) => Some(Alpha::Screen),
        (1 | 5, 1) => Some(Alpha::Add),
        (2, 0) | (0, 3) => Some(Alpha::Multiply),
        (2, 3) => Some(Alpha::Twice),
        (1 | 5, 10) => Some(if hides { Alpha::Soft } else { Alpha::Blend }),
        _ => None,
    }
}

/// Poiyomi's preset of that name.
const TRANS_CLIPPING: i64 = 9;

/// What a material was drawn as before its mixing was read, and is again where its picture is all or nothing ([`super::soft`]); `None`
/// for one that is seen through whatever its picture says.
pub(crate) fn crisp(shader: &str, p: &Props, over: Option<Alpha>, by_queue: crate::preview::Alpha) -> Option<Alpha> {
    use crate::preview::Alpha as Queue;
    let queue = match by_queue {
        Queue::Opaque => Alpha::Opaque,
        Queue::Cutout => Alpha::Cutout,
        Queue::Blend => Alpha::Blend,
    };
    match over? {
        Alpha::Soft | Alpha::Blend if is_poiyomi(shader, p) => (p.f("_Mode", -1.).round() as i64 == TRANS_CLIPPING).then_some(Alpha::Cutout),
        Alpha::Soft => Some(queue),
        Alpha::Blend => (queue == Alpha::Cutout).then_some(queue),
        _ => None,
    }
}

/// How a material lies over what is behind it, where that is not what its queue makes one think (`by_queue`): the way its shader mixes
/// the two. A glint over an eye is white on black, added; taken for a picture one sees through, its black hid the eye.
pub(crate) fn blends(shader: &str, p: &Props, by_queue: crate::preview::Alpha) -> Option<Alpha> {
    use crate::preview::Alpha as Queue;
    let mode = |k: &str| p.f(k, -1.).round() as i64;
    let mixed = mixed(mode("_SrcBlend"), mode("_DstBlend"), p.f("_ZWrite", 1.) > 0.5);
    let light = mixed.filter(|a| !matches!(a, Alpha::Soft | Alpha::Blend));
    if is_poiyomi(shader, p) {
        // Its preset says it, whatever queue somebody gave the material after.
        return light.or(match p.f("_Mode", -1.).round() as i64 {
            0 => Some(Alpha::Opaque),
            1 => Some(Alpha::Cutout),
            // "TransClipping": among the cut-out ones, and mixed.
            TRANS_CLIPPING => mixed.or(Some(Alpha::Soft)),
            2 | 3 => Some(Alpha::Blend),
            _ => None,
        });
    }
    let named = |k: &str| shader.contains(k);
    // lilToon keeps its see-through materials among the cut-out ones, and so does whoever moves one of Unity's own there. The numbers
    // alone are no proof: a material that was see-through once may have kept them, and its shader gives no alpha any more.
    let lil = is_lil_toon(shader, p);
    let through = if lil {
        shader.is_empty() || ["transparent", "overlay", "fakeshadow"].iter().any(|k| named(k)) || named("liltoonmulti") && mode("_TransparentMode") == 2
    } else {
        ["_ALPHABLEND_ON", "_ALPHAPREMULTIPLY_ON", "_SURFACE_TYPE_TRANSPARENT"].iter().any(|k| p.keyword(k))
    };
    if lil || named("standard") || named("universal render pipeline/") || (p.has("_ShadeToony") && p.has("_ShadeColor")) {
        return match by_queue {
            Queue::Blend => light.filter(|_| lil || named("particles/standard")),
            Queue::Cutout => mixed.filter(|_| through),
            Queue::Opaque => None,
        };
    }
    if named("additive") {
        Some(if named("soft") { Alpha::Screen } else { Alpha::Add })
    } else if named("particles/multiply") {
        Some(if named("double") { Alpha::Twice } else { Alpha::Multiply })
    } else {
        None
    }
}
