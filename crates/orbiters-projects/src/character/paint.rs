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
struct Map {
    guid: String,
    scale: [f32; 2],
    offset: [f32; 2],
    /// Laid by the mesh's UV. Otherwise by the view, the world or a second UV, of which only its mean colour is known here.
    mesh: bool,
    /// Of what is not laid by the mesh: a matcap, of which only the disc in the middle is ever seen.
    disc: bool,
    /// Which of a stack of pictures.
    frame: u32,
    hue: Hue,
}

/// A hue shift: by how much, plain or in OKLab, and shifted or chosen.
type Hue = Option<(f32, bool, bool)>;

#[derive(Clone, Debug, PartialEq)]
struct Mask {
    map: Option<Map>,
    channel: usize,
    invert: bool,
    /// One more mask, its channel, and how the two meet (Poiyomi's numbers).
    more: Option<(Map, usize, i64)>,
    dissolve: Option<Dissolve>,
}

/// lilToon's dissolve: a layer is only there where its measure is past the border.
#[derive(Clone, Debug, PartialEq)]
struct Dissolve {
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
            (1, _) => self.map.as_ref().map_or(1., |m| pics.at(m, uv)[0]),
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
    /// Hue (turns; HSV, or OKLab), gamma, saturation and brightness, each where its mask says (R hue, A gamma, B saturation, G
    /// brightness).
    Adjust { mask: Option<Map>, hue: Hue, saturation: f32, brightness: f32, gamma: f32 },
    /// lilToon's: hue, saturation, value, gamma.
    Tone { mask: Option<Map>, hsvg: [f32; 4] },
    Layer { map: Option<Map>, place: Option<Place>, clip: bool, color: [f32; 4], amount: f32, mask: Mask, blend: Blend, of_base: f32 },
}

#[derive(Clone, Debug, PartialEq)]
struct Glow {
    map: Option<Map>,
    place: Option<Place>,
    color: [f32; 3],
    strength: f32,
    mask: Mask,
    of_base: f32,
    over: Over,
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
    base: Vec<Step>,
    glow: Vec<Glow>,
    holes: Option<Holes>,
}

/// A picture of what is there and what is not.
#[derive(Clone, Debug, PartialEq)]
struct Holes {
    map: Map,
    /// 1 in place of the picture's own, 2 times it, 3 added, 4 taken away.
    how: i64,
    scale: f32,
    add: f32,
    invert: bool,
}

impl Holes {
    fn at(&self, pics: &Pictures, uv: Vec2, alpha: f32) -> f32 {
        let v = (pics.at(&self.map, uv)[0] * self.scale + self.add).clamp(0., 1.);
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
        Self { map: None, channel: 0, invert: false, more: None, dissolve: None }
    }
}

fn map(p: &Props, name: &str, uv: &str) -> Option<Map> {
    let (guid, scale, offset) = p.placed(name)?;
    let uv = p.f(uv, 0.).round() as i64;
    Some(Map { guid, scale, offset, mesh: uv == 0, disc: uv == 9, frame: 0, hue: None })
}

fn matcap(p: &Props, name: &str) -> Option<Map> {
    let (guid, ..) = p.placed(name)?;
    Some(Map { guid, scale: [1.; 2], offset: [0.; 2], mesh: false, disc: true, frame: 0, hue: None })
}

/// Poiyomi's numbered mask (1 is the first picture's red) and how it meets another.
fn global(p: &Props, index: &str, blend: &str) -> Option<(Map, usize, i64)> {
    let i = (p.f(index, 0.).round() as usize).checked_sub(1)?;
    let name = format!("_GlobalMaskTexture{}", i / 4);
    Some((map(p, &name, &format!("{name}UV"))?, i % 4, p.f(blend, 2.).round() as i64))
}

impl Paint {
    /// What `shader` (lower case) lays on; `None` when that is only the base picture and what the look already says.
    pub(crate) fn read(shader: &str, p: &Props) -> Option<Self> {
        let paint = if p.has("_lilToonVersion") || shader.contains("liltoon") {
            Self::lil_toon(p)
        } else if shader.contains("poiyomi") || (shader.is_empty() && p.has("_LightingMode") && p.has("_LightingShadowColor")) {
            Self::poiyomi(p)
        } else if p.has("_1st_ShadeColor") {
            Self::unity_toon(p)
        } else {
            return None;
        };
        Some(paint)
    }

    fn poiyomi(p: &Props) -> Self {
        let on = |k: &str| p.f(k, 0.) > 0.5;
        let color = |k: &str, theme: &str| {
            let own = p.linear(k, [1.; 4]);
            match p.f(theme, 0.).round() as i64 {
                n @ 1..=4 if p.has(&format!("_GlobalThemeColor{}", n - 1)) => {
                    let c = p.linear(&format!("_GlobalThemeColor{}", n - 1), own);
                    [c[0], c[1], c[2], own[3]]
                }
                _ => own,
            }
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
            map,
            how: p.f("_MainAlphaMaskMode", 2.).round() as i64,
            scale: p.f("_AlphaMaskBlendStrength", 1.),
            add: if invert { -add } else { add },
            invert,
        });
        if on("_MainColorAdjustToggle") {
            let hue = on("_MainHueShiftToggle").then(|| {
                // Before OKLab was a choice the shift was the plain one.
                (p.f("_MainHueShift", 0.), p.f("_MainHueShiftColorSpace", 1.) > 0.5, p.f("_MainHueShiftSelectOrShift", 1.) > 0.5)
            });
            s.base.push(Step::Adjust {
                mask: map(p, "_MainColorAdjustTexture", "_MainColorAdjustTextureUV"),
                hue,
                saturation: p.f("_Saturation", 0.),
                brightness: p.f("_MainBrightness", 0.),
                gamma: p.f("_MainGamma", 1.),
            });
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
                dissolve: None,
            };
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
                    mask: mask.clone(),
                    of_base: 0.,
                    over: Over::Nothing,
                });
            }
            s.base.push(Step::Layer { map, place, clip: false, color: tint, amount, mask, blend, of_base: 0. });
        }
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
                dissolve: None,
            };
            let picture = matcap(p, &format!("_Matcap{n}"));
            let mut lay = |k: &str, default: f32, blend: Blend| {
                let amount = p.f(&key(k), default);
                if amount > 0. {
                    s.base.push(Step::Layer {
                        map: picture.clone(),
                        place: None,
                        clip: false,
                        color: tint,
                        amount,
                        mask: mask.clone(),
                        blend,
                        of_base: p.f(&key("BaseColorMix"), 0.),
                    });
                }
            };
            lay("Replace", if i == 0 { 1. } else { 0. }, Blend::Replace);
            lay("Multiply", 0., Blend::Multiply);
            lay("Add", 0., Blend::Add);
            lay("Screen", 0., Blend::Screen);
            lay("Mixed", 0., Blend::Mixed);
            let shine = p.f(&key("EmissionStrength"), 0.) * tint[3];
            if shine > 0. {
                s.glow.push(Glow { map: picture, place: None, color: [tint[0], tint[1], tint[2]], strength: shine, mask, of_base: 0., over: Over::Nothing });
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
            film.hue = on("_FlipbookHueShiftEnabled")
                .then(|| (p.f("_FlipbookHueShift", 0.), p.f("_FlipbookHueShiftColorSpace", 0.) > 0.5, p.f("_FlipbookHueSelectOrShift", 1.) > 0.5));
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
                s.glow.push(Glow { map, place, color: [tint[0], tint[1], tint[2]], strength: shine, mask, of_base: 0., over: Over::Nothing });
            }
            s.base.push(Step::Layer { map, place, clip: false, color: tint, amount, mask, blend: laid_as("_FlipbookBlendType"), of_base: 0. });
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
                mask: Mask {
                    map: map(p, &key("EmissionMask"), &format!("_EmissionMask{n}UV")),
                    channel: p.f(&format!("_EmissionMask{n}Channel"), 0.).round() as usize,
                    invert: on(&format!("_EmissionMaskInvert{n}")) || on(&format!("_EmissionMask{n}Invert")),
                    more: global(p, &format!("_EmissionMask{i}GlobalMask"), &format!("_EmissionMask{i}GlobalMaskBlendType")),
                    dissolve: None,
                },
                of_base: p.f(&key("EmissionBaseColorAsMap"), 0.),
                over: if on(&format!("_EmissionReplace{i}")) { Over::Bright } else { Over::Nothing },
            });
        }
        s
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
            map,
            how: p.f("_AlphaMaskMode", 0.).round() as i64,
            scale: p.f("_AlphaMaskScale", 1.),
            add: p.f("_AlphaMaskValue", 0.),
            invert: false,
        });
        if let Some(hsvg) = p.color("_MainTexHSVG").filter(|v| *v != [0., 1., 1., 1.]) {
            s.base.push(Step::Tone { mask: map(p, "_MainColorAdjustMask", ""), hsvg });
        }
        for (flag, tint, k) in [("_UseMain2ndTex", "_Color2nd", "_Main2nd"), ("_UseMain3rdTex", "_Color3rd", "_Main3rd")] {
            let name = format!("{k}Tex");
            let uv = p.f(&format!("{name}_UVMode"), 0.).round() as i64;
            // Only on one side of a mirrored UV: which one is not in the picture.
            if !on(flag) || matches!(uv, 1..=3) || on(&format!("{name}IsLeftOnly")) || on(&format!("{name}IsRightOnly")) || on(&format!("{name}IsMSDF")) {
                continue;
            }
            let picture = if uv == 4 { matcap(p, &name) } else { map(p, &name, "") };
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
                mask: Mask { dissolve: Dissolve::read(p, k), ..whole(&format!("{k}BlendMask")) },
                blend: blend(&format!("{name}BlendMode"), 0.),
                of_base: 0.,
            });
        }
        for (flag, tint, k) in [("_UseMatCap", "_MatCapColor", "_MatCap"), ("_UseMatCap2nd", "_MatCap2ndColor", "_MatCap2nd")] {
            if on(flag) {
                s.base.push(Step::Layer {
                    map: matcap(p, &format!("{k}Tex")),
                    place: None,
                    clip: false,
                    color: p.linear(tint, [1.; 4]),
                    amount: p.f(&format!("{k}Blend"), 1.),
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
                mask: whole(&format!("{k}BlendMask")),
                of_base,
                over: if how == Blend::Replace { Over::Cover } else { Over::Nothing },
            });
        }
        s
    }

    fn unity_toon(p: &Props) -> Self {
        let mut s = Self::default();
        if p.f("_MatCap", 0.) > 0.5 {
            s.base.push(Step::Layer {
                map: matcap(p, "_MatCap_Sampler"),
                place: None,
                clip: false,
                color: p.linear("_MatCapColor", [1.; 4]),
                amount: 1.,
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
                mask: Mask::default(),
                of_base: 0.,
                over: Over::Nothing,
            });
        }
        s
    }

    fn maps(&self) -> Vec<&Map> {
        let mut out: Vec<&Map> = self.around.iter().collect();
        for s in &self.base {
            match s {
                Step::Adjust { mask, .. } | Step::Tone { mask, .. } => out.extend(mask),
                Step::Layer { map, mask, .. } => {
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
            out.push(&h.map);
        }
        out
    }

    /// Its base colour is not the main picture as it is.
    fn covers(&self) -> bool {
        self.around.is_some() || self.holes.is_some() || !self.base.is_empty() || self.glow.iter().any(|g| g.over != Over::Nothing)
    }
}

impl Mask {
    fn maps(&self) -> impl Iterator<Item = &Map> {
        self.map.iter().chain(self.more.iter().map(|m| &m.0)).chain(self.dissolve.iter().filter_map(|d| d.map.as_ref()))
    }

    fn at(&self, pics: &Pictures, uv: Vec2) -> f32 {
        if self.dissolve.as_ref().is_some_and(|d| !d.there(pics, uv)) {
            return 0.;
        }
        let of = |m: &Map, channel: usize| pics.at(m, uv)[channel.min(3)];
        let v = self.map.as_ref().map_or(1., |m| of(m, self.channel));
        let v = if self.invert { 1. - v } else { v };
        let Some((m, channel, how)) = &self.more else { return v.clamp(0., 1.) };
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
struct Pictures(HashMap<(String, u32), Decoded>);
struct Decoded {
    image: image::RgbaImage,
    /// Unity reads its colours as sRGB.
    srgb: bool,
    /// Linear, of all of it, and of the disc in its middle.
    mean: [[f32; 4]; 2],
}

fn to_linear(v: u8) -> f32 {
    static TABLE: OnceLock<[f32; 256]> = OnceLock::new();
    TABLE.get_or_init(|| std::array::from_fn(|i| srgb_to_linear(i as f32 / 255.)))[v as usize]
}
pub(super) fn to_srgb(v: f32) -> u8 {
    // Fine enough that no 8 bit value is missed at the dark end, where the curve is steepest.
    static TABLE: OnceLock<Vec<u8>> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        let curve = |v: f32| if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1. / 2.4) - 0.055 };
        (0..=16384).map(|i| (curve(i as f32 / 16384.) * 255.).round() as u8).collect()
    });
    table[(v.clamp(0., 1.) * 16384.).round() as usize]
}

impl Decoded {
    fn read(path: &std::path::Path, limits: &Limits, side: u32, frame: u32) -> Result<Self> {
        let native = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("asset"));
        let (image, srgb) = if native { frames::read(path, frame)? } else { (texture::decode(path, limits.max_texture_bytes)?, true) };
        let (w, h) = image.dimensions();
        let scale = side as f32 / w.max(h) as f32;
        let image = if scale >= 1. { image } else { image::imageops::thumbnail(&image, ((w as f32 * scale) as u32).max(1), ((h as f32 * scale) as u32).max(1)) };
        // Its import's own word; Unity's default is a colour picture.
        let srgb = srgb && std::fs::read_to_string(prefab::meta_path(path)).map_or(true, |t| !t.contains("sRGBTexture: 0"));
        let mut d = Self { image, srgb, mean: [[0.; 4]; 2] };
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
        Ok(d)
    }

    fn texel(&self, x: u32, y: u32) -> [f32; 4] {
        let p = self.image.get_pixel(x, y).0;
        let c = |v: u8| if self.srgb { to_linear(v) } else { f32::from(v) / 255. };
        [c(p[0]), c(p[1]), c(p[2]), f32::from(p[3]) / 255.]
    }

    /// As Unity's sampler reads it: repeated, and smooth between the pixels; v goes up.
    fn sample(&self, uv: Vec2) -> [f32; 4] {
        let (w, h) = (self.image.width() as i32, self.image.height() as i32);
        let p = Vec2::new(uv.x * w as f32, (1. - uv.y) * h as f32) - 0.5;
        if !p.is_finite() {
            return self.mean[0];
        }
        // Painted as large as it is, as most are: a pixel is a pixel.
        let near = p.round();
        if (p - near).abs().max_element() < 0.01 {
            return self.texel((near.x as i32).rem_euclid(w) as u32, (near.y as i32).rem_euclid(h) as u32);
        }
        let (f, i) = (p - p.floor(), p.floor());
        let at = |x: i32, y: i32| self.texel((i.x as i32 + x).rem_euclid(w) as u32, (i.y as i32 + y).rem_euclid(h) as u32);
        let (a, b, c, d) = (at(0, 0), at(1, 0), at(0, 1), at(1, 1));
        std::array::from_fn(|k| (a[k] * (1. - f.x) + b[k] * f.x) * (1. - f.y) + (c[k] * (1. - f.x) + d[k] * f.x) * f.y)
    }
}

impl Map {
    fn key(&self) -> (String, u32) {
        (self.guid.clone(), self.frame)
    }
}

impl Pictures {
    fn of(&self, m: &Map) -> Option<&Decoded> {
        // Asked for at every pixel: found without a copy of its name.
        self.0.iter().find(|(k, _)| k.1 == m.frame && k.0 == m.guid).map(|x| x.1)
    }

    /// The colour at the mesh's own UV; what cannot be read is Unity's white.
    fn at(&self, m: &Map, uv: Vec2) -> [f32; 4] {
        let Some(d) = self.of(m) else { return [1.; 4] };
        let c = if m.mesh { d.sample(uv * Vec2::from(m.scale) + Vec2::from(m.offset)) } else { d.mean[usize::from(m.disc)] };
        let Some((by, plain, shift)) = m.hue else { return c };
        let v = hue_shift(Vec3::new(c[0], c[1], c[2]), by, plain, shift).max(Vec3::ZERO);
        [v.x, v.y, v.z, c[3]]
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
    /// Its light there, and how far it covers what is under it.
    fn at(&self, pics: &Pictures, uv: Vec2, base: Vec3) -> (Vec3, f32) {
        let c = pics.layer(&self.map, &self.place, false, uv);
        let light = Vec3::new(c[0], c[1], c[2]) * Vec3::from(self.color) * Vec3::ONE.lerp(base, self.of_base.clamp(0., 1.));
        let cover = self.strength * c[3] * self.mask.at(pics, uv);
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

/// Poiyomi's hue shift by `by` turns: of the colour's own hue, or from red when it selects one.
fn hue_shift(c: Vec3, by: f32, plain: bool, shift: bool) -> Vec3 {
    if plain {
        let v = hsv(c);
        return from_hsv(Vec3::new(if shift { v.x } else { 0. } + by, v.y, v.z));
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
#[derive(Clone, PartialEq)]
struct Job {
    paint: Paint,
    main: Option<Map>,
    color: [f32; 4],
    tiling: [f32; 2],
    offset: [f32; 2],
    side: u32,
}

impl Job {
    /// The base colour at the mesh's UV, linear, and how much of it is there.
    fn base(&self, pics: &Pictures, uv: Vec2) -> (Vec3, f32) {
        let c = self.main.as_ref().map_or([1.; 4], |m| pics.at(m, uv));
        let mut base = Vec3::new(c[0], c[1], c[2]) * Vec3::from_array(std::array::from_fn(|i| srgb_to_linear(self.color[i])));
        let mut alpha = c[3];
        for s in &self.paint.base {
            match s {
                Step::Adjust { mask, hue, saturation, brightness, gamma } => {
                    let m = mask.as_ref().map_or([1.; 4], |m| pics.at(m, uv));
                    if let Some((by, plain, shift)) = *hue {
                        base = base.lerp(hue_shift(base, by, plain, shift), m[0]);
                    }
                    if *gamma != 1. {
                        base = base.lerp(base.abs().powf(*gamma), m[3]);
                    }
                    base = base.lerp(Vec3::splat(base.dot(Vec3::new(0.3, 0.59, 0.11))), -saturation * m[2]);
                    base = base.lerp(base * (brightness + 1.), m[1]).clamp(Vec3::ZERO, Vec3::ONE);
                }
                Step::Tone { mask, hsvg } => {
                    let m = mask.as_ref().map_or(1., |m| pics.at(m, uv)[0]);
                    let v = hsv(base.abs().powf(hsvg[3]));
                    let to = from_hsv(Vec3::new(v.x + hsvg[0], (v.y * hsvg[1]).clamp(0., 1.), (v.z * hsvg[2]).clamp(0., 1.)));
                    base = base.lerp(to, m);
                }
                Step::Layer { map, place, clip, color, amount, mask, blend: how, of_base } => {
                    let c = pics.layer(map, place, *clip, uv);
                    let laid = Vec3::new(c[0] * color[0], c[1] * color[1], c[2] * color[2]) * Vec3::ONE.lerp(base, of_base.clamp(0., 1.));
                    let there = (c[3] * color[3] * amount * mask.at(pics, uv)).clamp(0., 1.);
                    base = base.lerp(blend(base, laid, *how), there);
                }
            }
        }
        if let Some(h) = &self.paint.holes {
            alpha = h.at(pics, uv, alpha);
        }
        (base.max(Vec3::ZERO), alpha)
    }

    /// What glows there, and the base colour that is left under it.
    fn lit(&self, pics: &Pictures, uv: Vec2) -> (Vec3, Vec3, f32) {
        let (mut base, alpha) = self.base(pics, uv);
        let (mut glow, mut left, mut laid) = (Vec3::ZERO, 1f32, Vec3::ZERO);
        for g in &self.paint.glow {
            let (light, cover) = g.at(pics, uv, base);
            glow += light;
            match g.over {
                Over::Nothing => {}
                Over::Bright => laid += light,
                Over::Cover => left *= 1. - cover.clamp(0., 1.),
            }
        }
        let bright = laid.max_element().min(1.);
        glow += laid.min(Vec3::ONE) * bright;
        base *= left * (1. - bright);
        (glow, base, alpha)
    }

    /// How large a picture `maps` ask for, none when no picture of them is laid by the mesh.
    fn size<'a>(pics: &Pictures, maps: impl Iterator<Item = &'a Map>, side: u32) -> Option<(u32, u32)> {
        let sizes = maps.filter(|m| m.mesh).filter_map(|m| pics.of(m)).map(|d| d.image.dimensions());
        let (w, h) = sizes.fold((0, 0), |a, b| (a.0.max(b.0), a.1.max(b.1)));
        (w > 0).then_some((w.min(side), h.min(side)))
    }

    fn uv(&self, x: u32, y: u32, (w, h): (u32, u32)) -> Vec2 {
        let t = Vec2::new((x as f32 + 0.5) / w as f32, 1. - (y as f32 + 0.5) / h as f32);
        let st = Vec2::from(self.tiling);
        (t - Vec2::from(self.offset)) / Vec2::new(if st.x == 0. { 1. } else { st.x }, if st.y == 0. { 1. } else { st.y })
    }

    fn render<T: Send + Copy>(&self, size: (u32, u32), limits: &Limits, f: impl Fn(Vec2) -> T + Sync) -> Result<Vec<T>> {
        let bands: Vec<u32> = (0..size.1).step_by(32).collect();
        let rows = build::in_parallel(&bands, limits, |&from| -> Result<Vec<T>> {
            limits.check("painting avatar materials")?;
            Ok((from..(from + 32).min(size.1)).flat_map(|y| (0..size.0).map(move |x| (x, y))).map(|(x, y)| f(self.uv(x, y, size))).collect())
        });
        Ok(rows.into_iter().collect::<Result<Vec<_>>>()?.concat())
    }

    fn run(&self, pics: &Pictures, limits: &Limits) -> Result<Done> {
        limits.check("painting avatar materials")?;
        // A picture that cannot be read lays nothing on: never a white body.
        let mut job = self.clone();
        let lost = |m: &Option<Map>| m.as_ref().is_some_and(|m| pics.of(m).is_none());
        job.paint.base.retain(|s| !matches!(s, Step::Layer { map, .. } if lost(map)));
        job.paint.glow.retain(|g| !lost(&g.map));
        if job.paint.holes.as_ref().is_some_and(|h| pics.of(&h.map).is_none()) {
            job.paint.holes = None;
        }
        let mut done = Done { base: None, color: None, glow: None, emission: [0.; 3] };
        if job.paint.covers() {
            let mut base = Paint { glow: vec![], ..job.paint.clone() };
            base.glow.extend(job.paint.glow.iter().filter(|g| g.over != Over::Nothing).cloned());
            let size = Self::size(pics, job.main.iter().chain(base.maps()), self.side);
            if let Some(size) = size {
                let pixels = job.render(size, limits, |uv| {
                    let (_, c, a) = job.lit(pics, uv);
                    [to_srgb(c.x), to_srgb(c.y), to_srgb(c.z), (a.clamp(0., 1.) * 255.).round() as u8]
                })?;
                let img = image::RgbaImage::from_raw(size.0, size.1, pixels.concat()).context("a painted picture")?;
                done.color = Some([1., 1., 1., self.color[3]]);
                done.base = Some(encoded(&img, self.side)?);
            } else {
                let (_, c, a) = job.lit(pics, Vec2::splat(0.5));
                let c = [c.x, c.y, c.z].map(|v| f32::from(to_srgb(v)) / 255.);
                done.color = Some([c[0], c[1], c[2], self.color[3] * a]);
            }
        }
        if !job.paint.glow.is_empty() {
            let of_base = job.paint.glow.iter().any(|g| g.of_base > 0.);
            let glowing = Paint { glow: job.paint.glow.clone(), ..Paint::default() };
            let maps = glowing.maps().into_iter().chain(job.main.iter().filter(|_| of_base));
            let size = Self::size(pics, maps, 1024).unwrap_or((1, 1));
            let light = job.render(size, limits, |uv| job.lit(pics, uv).0)?;
            let peak = light.iter().fold(0f32, |a, v| a.max(v.max_element()));
            let low = light.iter().fold(Vec3::splat(f32::MAX), |a, v| a.min(*v));
            let high = light.iter().fold(Vec3::ZERO, |a, v| a.max(*v));
            if peak > 0.004 {
                if (high - low).max_element() < 0.004 {
                    done.emission = high.to_array();
                } else {
                    done.emission = [peak; 3];
                    let pixels: Vec<u8> = light.iter().flat_map(|v| [to_srgb(v.x / peak), to_srgb(v.y / peak), to_srgb(v.z / peak), 255]).collect();
                    done.glow = Some(encoded(&image::RgbaImage::from_raw(size.0, size.1, pixels).context("a painted picture")?, 1024)?);
                }
            }
        }
        Ok(done)
    }
}

pub(super) fn encoded(img: &image::RgbaImage, side: u32) -> Result<Picture> {
    let enc = texture::encode(img, side, true)?;
    Ok(Picture { width: enc.width, height: enc.height, linear: false, data: enc.bytes })
}

struct Done {
    base: Option<Picture>,
    color: Option<[f32; 4]>,
    glow: Option<Picture>,
    emission: [f32; 3],
}

/// The materials still to be painted, by their place among the character's.
#[derive(Default)]
pub(super) struct Jobs(Vec<(Job, Vec<usize>)>);

impl Jobs {
    /// Takes over the base picture and the glow of material `at`; says whether the main picture itself is still wanted.
    pub(super) fn add(&mut self, at: usize, paint: Option<Paint>, m: &mut Material, main: &Option<String>, side: u32) -> bool {
        let Some(mut paint) = paint else { return true };
        m.emission = [0.; 3];
        if m.alpha == Alpha::Opaque {
            paint.holes = None;
        }
        let covers = paint.covers();
        if !covers && paint.glow.is_empty() {
            return true;
        }
        let around = paint.around.clone();
        let main = around.or_else(|| main.clone().map(|guid| Map { guid, scale: m.tiling, offset: m.offset, mesh: true, disc: false, frame: 0, hue: None }));
        let job = Job { paint, main, color: m.color, tiling: m.tiling, offset: m.offset, side };
        match self.0.iter_mut().find(|j| j.0 == job) {
            Some(j) => j.1.push(at),
            None => self.0.push((job, vec![at])),
        }
        !covers
    }

    pub(super) fn run(self, loader: &mut Loader, c: &mut Character) -> Result<()> {
        let limits = loader.limits;
        // Each picture read once, as large as the most demanding material asks: a mask or a layer is seldom seen closer.
        let mut wanted: Vec<((String, u32), u32)> = vec![];
        for (job, _) in &self.0 {
            for (m, side) in job.main.iter().map(|m| (m, job.side)).chain(job.paint.maps().into_iter().map(|m| (m, job.side.min(1024)))) {
                match wanted.iter_mut().find(|w| w.0 == m.key()) {
                    Some(w) => w.1 = w.1.max(side),
                    None => wanted.push((m.key(), side)),
                }
            }
        }
        let paths: Vec<_> = wanted.iter().map(|((g, frame), side)| (loader.assets.path(g), *frame, *side)).collect();
        let read = build::in_parallel(&paths, limits, |(path, frame, side)| -> Result<Decoded> {
            limits.check("reading avatar pictures")?;
            Decoded::read(path.as_ref().context("missing picture")?, limits, *side, *frame)
        });
        loader.files.extend(paths.into_iter().filter_map(|p| p.0));
        let mut pics = Pictures::default();
        for ((key, _), d) in wanted.into_iter().zip(read) {
            match d {
                Ok(d) => {
                    pics.0.insert(key, d);
                }
                Err(e) => loader.missing.push(format!("Picture {}: {e}", key.0)),
            }
        }
        for (job, materials) in self.0 {
            let done = job.run(&pics, limits)?;
            let mut keep = |p: Option<Picture>| {
                p.map(|p| {
                    c.pictures.push(p);
                    c.pictures.len() - 1
                })
            };
            let (base, glow) = (keep(done.base), keep(done.glow));
            for i in materials {
                let m = &mut c.materials[i];
                if let Some(color) = done.color {
                    (m.color, m.picture) = (color, base);
                }
                (m.emission, m.emission_picture) = (done.emission, glow);
            }
        }
        Ok(())
    }
}
