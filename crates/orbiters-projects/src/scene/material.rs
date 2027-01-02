//! Materials as the preview draws them, read from `.mat` files (Unity YAML) without Unity: the main colour and
//! texture, how transparent, which faces, and the look by shader family, the same rules Orbiters Toolkit's
//! `PreviewLook` applies inside Unity (contracts' Docs/project-preview.md, Materials): lilToon, Poiyomi, MToon, Unity
//! Toon Shader, Standard and its look-alikes, unlit shaders. A material keeps the properties of every shader it once
//! had, so the shader's name decides the family first, its properties only when the shader is missing (a project
//! never opened has its shaders' packages, but a locked Poiyomi shader may be gone).
//!
//! Colours in a `.mat` are as the Inspector shows them (sRGB); the look's shade, emission and metallic are what the
//! shader computes with, linear in a linear project (every VRChat project).

use super::yaml::{self, Value};
use crate::character::dark::Instead;
use crate::preview::{Alpha, Cull, Material, Shading};
use std::collections::HashMap;

/// A material's look and the textures it needs (by GUID), its `texture`/`emission_texture` still unset.
#[derive(Clone, Debug, Default)]
pub struct Look {
    pub material: Material,
    pub main_texture: Option<String>,
    pub emission_texture: Option<String>,
    /// Its normal map, read for what is not an avatar (Toolkit's rules for a material's pictures stay its own).
    pub normal_texture: Option<String>,
    pub shader: String,
    pub(crate) surface: Option<crate::character::surface::Surface>,
    pub(crate) paint: Option<crate::character::paint::Paint>,
    pub(crate) eye: Option<crate::character::eyes::Eye>,
    /// Of an avatar: how it lies over what is behind it, where its shader says more of that than its queue.
    pub(crate) blends: Option<orbiters_character::format::Alpha>,
    /// What it is instead where its picture is all or nothing ([`crate::character::rims::crisp`]).
    pub(crate) crisp: Option<orbiters_character::format::Alpha>,
    /// Its shader draws nothing of it below this alpha, where it is mixed; nought: it leaves nothing out.
    pub(crate) least: f32,
    /// Of an eye whose shader is not known: what else may be shown where this comes out black ([`crate::character::dark`]).
    pub(crate) instead: Vec<Instead>,
    /// What of its shader is not drawn as it is, for the log: the shader's name, and none of the project's own.
    pub(crate) note: Option<String>,
}

/// A `.mat` file's saved properties.
pub struct Props {
    floats: HashMap<String, f32>,
    colors: HashMap<String, [f32; 4]>,
    textures: HashMap<String, (Option<String>, [f32; 2], [f32; 2])>,
    keywords: Vec<String>,
    queue: i64,
    tags: HashMap<String, String>,
    /// What the file of the shader it uses now says of itself, where that was read.
    pub(crate) says: Option<std::sync::Arc<Says>>,
    /// What a locked shader has under a name of this material's own ([`Props::tell`]).
    renamed: std::collections::HashSet<String>,
}

/// A shader's own word: its version, and what it declares, each number with its default. A material keeps the values and
/// switches of every shader it once had, and has none of what its shader learnt since it was last saved.
#[derive(Debug, Default)]
pub(crate) struct Says {
    /// `[9, 1]` of 9.1.30.
    pub version: Option<[u32; 2]>,
    numbers: HashMap<String, f32>,
    others: std::collections::HashSet<String>,
}

impl Says {
    /// `None` for a file that declares nothing.
    pub(crate) fn read(text: &str) -> Option<Self> {
        let mut s = Self::default();
        declarations(text, |name, about, kind, rest| {
            if name.contains("shader_master_label") {
                s.version = version(about);
            }
            if kind.starts_with("float") || kind.starts_with("range") || kind.starts_with("int") {
                let value = rest.rfind('=').and_then(|i| rest[i + 1..].split_whitespace().next()?.parse().ok());
                s.numbers.insert(name.to_string(), value.unwrap_or(0.));
            } else {
                s.others.insert(name.to_string());
            }
        });
        (!s.numbers.is_empty()).then_some(s)
    }

    fn declares(&self, k: &str) -> bool {
        self.numbers.contains_key(k) || self.others.contains(k)
    }
}

/// `_Color.g` is the second of `_Color`.
fn part(k: &str) -> Option<(&str, usize)> {
    let (of, axis) = k.rsplit_once('.')?;
    Some((of, ["r", "g", "b", "a"].iter().position(|a| *a == axis).or_else(|| ["x", "y", "z", "w"].iter().position(|a| *a == axis))?))
}

/// The first `9.1` of a label such as `<color=#E75898ff>Poiyomi 9.1.30</color>` (a colour is no version).
fn version(label: &str) -> Option<[u32; 2]> {
    let plain: String = label.split('<').map(|part| part.split_once('>').map_or(part, |p| p.1)).collect::<Vec<_>>().join(" ");
    plain.split(|c: char| !(c.is_ascii_digit() || c == '.')).find_map(|word| {
        let mut n = word.split('.');
        Some([n.next()?.parse().ok()?, n.next()?.parse().ok()?])
    })
}

impl Props {
    /// Switched on, and by a switch the shader in use still has.
    pub(crate) fn switched(&self, k: &str) -> bool {
        self.on(k) && self.says.as_ref().map_or(true, |s| s.declares(k) || self.renamed.contains(k))
    }
    /// What the shader in use says of itself. One that was locked for this material called `name` has what is animated on it alone as
    /// `_Name_material`, and so has the material: that is the number it is drawn with, and the shader still has what it stands for. (One
    /// that has another shader now keeps those numbers as they were when it was locked.)
    pub(crate) fn tell(&mut self, name: &str, shader: &str, says: Option<std::sync::Arc<Says>>) {
        self.says = says;
        if !(shader.contains("/locked/") && shader.contains("poiyomi") || shader.is_empty() && was_poiyomi(self)) {
            return;
        }
        let suffix = locked_suffix(self.tags.get("thry_rename_suffix").map_or(name, |s| s));
        let own: Vec<String> = self.tags.iter().filter(|(_, v)| *v == "2").filter_map(|(k, _)| Some(k.strip_suffix("Animated")?.to_string())).collect();
        for k in own {
            let locked = format!("{k}_{suffix}");
            if self.says.as_ref().is_some_and(|s| !s.declares(&locked)) {
                continue;
            }
            let number = self.floats.get(&locked).copied().map(|v| self.floats.insert(k.clone(), v)).is_some();
            let color = self.colors.get(&locked).copied().map(|v| self.colors.insert(k.clone(), v)).is_some();
            let texture = self.textures.get(&locked).cloned().map(|v| self.textures.insert(k.clone(), v)).is_some();
            if number || color || texture {
                self.renamed.insert(k);
            }
        }
    }
    /// The number an animation calls `_Hue`, `_Color.r` or `_MainTex_ST.x`.
    pub(crate) fn number_at(&self, k: &str) -> Option<f32> {
        let Some((of, axis)) = part(k) else { return self.floats.get(k).copied() };
        if let Some(of) = of.strip_suffix("_ST") {
            let (_, scale, offset) = self.textures.get(of)?;
            return Some([scale[0], scale[1], offset[0], offset[1]][axis]);
        }
        self.colors.get(of).map(|c| c[axis])
    }
    pub(crate) fn tune(&mut self, numbers: &[(String, f32)]) {
        for (k, v) in numbers {
            let Some((of, axis)) = part(k) else {
                self.floats.insert(k.clone(), *v);
                continue;
            };
            if let Some((_, scale, offset)) = of.strip_suffix("_ST").and_then(|of| self.textures.get_mut(of)) {
                if axis < 2 { scale[axis] = *v } else { offset[axis - 2] = *v }
            } else if let Some(c) = self.colors.get_mut(of) {
                c[axis] = *v;
            }
        }
    }
    /// The number the shader in use computes with: the saved one, else its own default; `otherwise` where it knows no such
    /// number, or where its file was not read and nothing is saved.
    pub(crate) fn number(&self, k: &str, otherwise: f32) -> f32 {
        match &self.says {
            Some(s) => s.numbers.get(k).map_or(if self.renamed.contains(k) { self.f(k, otherwise) } else { otherwise }, |d| self.f(k, *d)),
            None => self.f(k, otherwise),
        }
    }
    pub fn has(&self, k: &str) -> bool {
        self.floats.contains_key(k) || self.colors.contains_key(k) || self.textures.contains_key(k)
    }
    pub fn f(&self, k: &str, otherwise: f32) -> f32 {
        self.floats.get(k).copied().unwrap_or(otherwise)
    }
    fn on(&self, k: &str) -> bool {
        self.f(k, 0.0) > 0.5
    }
    pub fn color(&self, k: &str) -> Option<[f32; 4]> {
        self.colors.get(k).copied()
    }
    /// A colour as the shader computes with it (linear). One its shader declares `[HDR]`, as every shader here does a glow's, is
    /// saved so already: Unity 2022.3 gives a saved 0.5 to the shader as 0.5, and one without that word as 0.214.
    pub fn linear(&self, k: &str, otherwise: [f32; 4]) -> [f32; 4] {
        let c = self.color(k).unwrap_or(otherwise);
        const HDR: [&str; 6] = ["_EmissionColor", "_Emission2ndColor", "_Emissive_Color", "_GlobalThemeColor", "_PPTint", "_PPRGB"];
        if HDR.iter().any(|h| k.starts_with(h)) {
            return c;
        }
        [srgb_to_linear(c[0]), srgb_to_linear(c[1]), srgb_to_linear(c[2]), c[3]]
    }
    pub fn texture(&self, k: &str) -> Option<&String> {
        self.textures.get(k).and_then(|t| t.0.as_ref())
    }
    /// A picture and how it is placed (scale, offset).
    pub(crate) fn placed(&self, k: &str) -> Option<(String, [f32; 2], [f32; 2])> {
        self.textures.get(k).and_then(|t| Some((t.0.clone()?, t.1, t.2)))
    }
    pub(crate) fn placing(&self, k: &str) -> ([f32; 2], [f32; 2]) {
        self.textures.get(k).map_or(([1.0; 2], [0.0; 2]), |t| (t.1, t.2))
    }
    pub(crate) fn keyword(&self, k: &str) -> bool {
        self.keywords.iter().any(|w| w == k)
    }
}

/// A material's name as its locked shader's properties end in it: letters, digits and underlines, and every other byte as its number.
fn locked_suffix(name: &str) -> String {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    name.trim().replace(' ', "").bytes().map(|b| if plain(b) { char::from(b).to_string() } else { format!("{b:02X}") }).collect()
}

pub fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

pub(crate) fn linear_to_srgb(c: f32) -> f32 {
    if c <= 0.0031308 {
        c * 12.92
    } else {
        1.055 * c.powf(1. / 2.4) - 0.055
    }
}

/// Reads a `.mat` file's text.
pub fn props(text: &str) -> Option<(String, Option<yaml::Ref>, Props)> {
    let doc = yaml::documents(text).into_iter().find(|d| d.class == 21)?;
    Some(props_of(&doc.parse()))
}

/// A material's fields (from a `.mat` file, or from Unity's binary form, which names them alike).
pub fn props_of(m: &Value) -> (String, Option<yaml::Ref>, Props) {
    let saved = m.get("m_SavedProperties");
    let mut floats = HashMap::new();
    let mut colors = HashMap::new();
    let mut textures = HashMap::new();
    // Older materials store each as `- first: {name: _Color} second: …`, newer ones as `- _Color: …`, and a binary file
    // (a material only in a model's import) as `- first: _Color second: …`. Read as text only, a model's own material
    // from Unity's import lost its colours and every picture and drew white.
    let each = |list: &Value, f: &mut dyn FnMut(&str, &Value)| {
        for item in list.items() {
            let first = item.get("first");
            match (first.get("name").as_str().or(first.as_str()), item.entries()) {
                (Some(name), _) => f(name, item.get("second")),
                (None, [(k, v)]) => f(k, v),
                _ => {}
            }
        }
    };
    each(saved.get("m_Floats"), &mut |k, v| {
        if let Some(x) = v.as_f32() {
            floats.insert(k.to_string(), x);
        }
    });
    each(saved.get("m_Ints"), &mut |k, v| {
        if let Some(x) = v.as_f32() {
            floats.entry(k.to_string()).or_insert(x);
        }
    });
    each(saved.get("m_Colors"), &mut |k, v| {
        if let Some(c) = v.color() {
            colors.insert(k.to_string(), c);
        }
    });
    each(saved.get("m_TexEnvs"), &mut |k, v| {
        let guid = v.get("m_Texture").as_ref().and_then(|r| r.guid);
        textures.insert(k.to_string(), (guid, v.get("m_Scale").vec2().unwrap_or([1.0, 1.0]), v.get("m_Offset").vec2().unwrap_or([0.0, 0.0])));
    });
    let mut keywords: Vec<String> = m.get("m_ValidKeywords").items().iter().filter_map(|k| k.as_str().map(str::to_string)).collect();
    if let Some(s) = m.get("m_ShaderKeywords").as_str() {
        keywords.extend(s.split_whitespace().map(str::to_string));
    }
    // A map in a text file, a list of pairs in a binary one.
    let tag_map = m.get("stringTagMap");
    let tags = tag_map
        .entries()
        .iter()
        .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string())))
        .chain(tag_map.items().iter().filter_map(|t| Some((t.get("first").as_str()?.to_string(), t.get("second").as_str()?.to_string()))))
        .collect();
    let props = Props { floats, colors, textures, keywords, queue: m.get("m_CustomRenderQueue").as_i64().unwrap_or(-1), tags, says: None, renamed: Default::default() };
    (m.get("m_Name").str_or("").to_string(), m.get("m_Shader").as_ref(), props)
}

/// A material's look from its properties and its shader's name (lowercase; empty when unknown).
pub fn look(name: &str, shader: &str, p: &Props) -> Look {
    let mut m = Material { name: name.to_string(), ..Default::default() };
    m.color = p.color("_Color").or_else(|| p.color("_BaseColor")).unwrap_or([1.0; 4]);
    let main =
        ["_MainTex", "_BaseMap", "_BaseColorMap", "_MainTexture"].iter().find_map(|k| p.textures.get(*k).filter(|t| t.0.is_some()).map(|t| (*k, t.clone())));
    let mut look = Look { shader: shader.to_string(), ..Default::default() };
    if let Some((_, (guid, scale, offset))) = main {
        look.main_texture = guid;
        m.tiling = scale;
        m.offset = offset;
    }
    m.alpha = alpha(shader, p);
    m.cutoff = p.f("_Cutoff", 0.5).clamp(0.0, 1.0);
    m.cull = match p.f("_Cull", 2.0).round() as i64 {
        0 => Cull::Off,
        1 => Cull::Front,
        _ => Cull::Back,
    };
    m.shading = Shading::Lit;
    m.smoothness = 0.2;
    let poi = is_poiyomi(shader, p);
    if is_lil_toon(shader, p) {
        lil_toon(&mut m, &mut look, p);
    } else if poi {
        if let Some(c) = crate::character::paint::theme_color(p, "_ColorThemeIndex") {
            // Kept as every other colour is: as the Inspector shows it.
            (0..3).for_each(|i| m.color[i] = linear_to_srgb(c[i]));
        }
        poiyomi(&mut m, &mut look, p);
    } else if p.has("_ShadeToony") && p.has("_ShadeColor") {
        mtoon(&mut m, &mut look, p);
    } else if p.has("_1st_ShadeColor") {
        unity_toon(&mut m, &mut look, p);
    } else if shader.contains("unlit") || shader.contains("particle") || shader.contains("skybox") {
        m.shading = Shading::Unlit;
        m.smoothness = 0.0;
    } else if shader.contains("toon") {
        m.shading = if shader.contains("toon lit") { Shading::Flat } else { Shading::Toon };
        m.smoothness = 0.0;
        emission(&mut m, &mut look, p, p.keyword("_EMISSION"), 1.0, "_EmissionColor", "_EmissionMap");
    } else {
        standard(&mut m, &mut look, shader, p);
    }
    if shader.contains("water") {
        water(&mut m, &mut look, p);
    } else if let Some((guid, scale, offset)) = p.textures.get("_BumpMap").filter(|t| t.0.is_some()).map(|t| (t.0.clone(), t.1, t.2)) {
        look.normal_texture = guid;
        m.normal_scale = p.f("_BumpScale", 1.0);
        // Without a main picture its tiling is the only one the material has.
        if look.main_texture.is_none() {
            m.tiling = scale;
            m.offset = offset;
        }
    }
    look.surface = Some(crate::character::surface::Surface::read(shader,p));
    look.paint = crate::character::paint::Paint::read(shader, p);
    look.blends = crate::character::rims::blends(shader, p, m.alpha);
    look.crisp = crate::character::rims::crisp(shader, p, look.blends, m.alpha);
    look.least = if poi || is_lil_toon(shader, p) { p.f("_Cutoff", 0.0) } else { 0.0 };
    look.eye = crate::character::eyes::Eye::read(shader, p);
    look.material = m;
    look
}

/// The pictures and colours a shader's file declares, in its order: (name, is a picture, its attributes and label in lower
/// case, a colour's own default). A material keeps those of every shader it once had.
type One = (String, bool, String, Option<[f32; 4]>);

#[derive(Clone, Debug, Default)]
pub(crate) struct Declared {
    all: Vec<One>,
    /// Its numbers, each with its default, and its attributes and label in lower case.
    numbers: Vec<(String, f32, String)>,
}

pub(crate) fn declared(text: &str) -> Declared {
    let mut declared = Declared::default();
    let (out, numbers) = (&mut declared.all, &mut declared.numbers);
    declarations(text, |name, about, kind, rest| match kind {
        "2d" => out.push((name.to_string(), true, about.to_ascii_lowercase(), None)),
        "color" => {
            let numbers: Vec<f32> = rest.split(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | 'e'))).filter_map(|n| n.parse().ok()).collect();
            out.push((name.to_string(), false, about.to_ascii_lowercase(), numbers.get(..4).map(|n| [n[0], n[1], n[2], n[3]])));
        }
        _ if ["float", "range", "int"].iter().any(|k| kind.starts_with(k)) => {
            let value = rest.rfind('=').and_then(|i| rest[i + 1..].split_whitespace().next()?.parse().ok());
            numbers.push((name.to_string(), value.unwrap_or(0.), about.to_ascii_lowercase()));
        }
        _ => {}
    });
    declared
}

/// How a shader this does not know lies over what is behind it, by its file: its queue, and what stands before its first program.
#[derive(Clone, Debug, Default)]
pub(crate) struct Laid {
    queue: i64,
    /// `Blend`'s two and `ZWrite`, each a word of Unity's or a property in brackets.
    blend: [String; 2],
    depth: String,
    /// It has a cut-off of its own.
    cuts: bool,
}

impl Laid {
    /// `None` for one that hides what is behind it.
    pub(crate) fn read(text: &str) -> Option<Self> {
        let (says, text) = text.split_at(text.find("SubShader")?);
        let (cuts, text) = (says.contains("_Cutoff"), text.to_ascii_lowercase());
        let head = &text[..["cgprogram", "hlslprogram"].iter().filter_map(|w| text.find(w)).min().unwrap_or(text.len())];
        let head: String = head.lines().map(|l| l.split("//").next().unwrap_or("")).collect::<Vec<_>>().join(" ");
        let queue = head.split_once("\"queue\"").and_then(|(_, q)| q.split('"').nth(1)).map_or(2000, |q| {
            let (name, more) = q.split_at(q.find(['+', '-']).unwrap_or(q.len()));
            let of = match name.trim() {
                "transparent" => 3000,
                "alphatest" => 2450,
                "overlay" => 4000,
                "background" => 1000,
                _ => 2000,
            };
            of + more.trim_start_matches('+').trim().parse::<i64>().unwrap_or(0)
        });
        let words: Vec<&str> = head.split(|c: char| c.is_whitespace() || matches!(c, ',' | '{' | '}')).filter(|w| !w.is_empty()).collect();
        let after = |k: &str, n: usize| words.iter().position(|w| *w == k).and_then(|i| words.get(i + n)).map_or(String::new(), |w| w.to_string());
        let mut laid = Self { queue, blend: [after("blend", 1), after("blend", 2)], depth: after("zwrite", 1), cuts };
        // A surface shader's own word for it.
        let surface = text.lines().map(str::trim).filter(|l| l.starts_with("#pragma surface"));
        if surface.flat_map(str::split_whitespace).any(|w| matches!(w, "alpha" | "alpha:fade" | "alpha:blend" | "alpha:premul")) {
            laid = Self { queue, blend: ["srcalpha".into(), "oneminussrcalpha".into()], depth: "off".into(), cuts };
        }
        (!laid.blend[1].is_empty()).then_some(laid)
    }

    /// The material lies as this says.
    pub(crate) fn lay(&self, look: &mut Look, p: &Props) -> Option<orbiters_character::format::Alpha> {
        look.blends = self.over(p);
        look.crisp = crate::character::rims::crisp(&look.shader, p, look.blends, look.material.alpha);
        look.least = if self.cuts { p.f("_Cutoff", 0.0) } else { 0.0 };
        look.blends
    }

    fn over(&self, p: &Props) -> Option<orbiters_character::format::Alpha> {
        use orbiters_character::format::Alpha;
        const MODES: [&str; 11] =
            ["zero", "one", "dstcolor", "srccolor", "oneminusdstcolor", "srcalpha", "oneminussrccolor", "dstalpha", "oneminusdstalpha", "srcalphasaturate", "oneminussrcalpha"];
        // (Properties are told apart by their case, and no two of a shader's by that alone.)
        let saved = |w: &str| {
            let name = w.strip_prefix('[')?.strip_suffix(']')?;
            p.floats.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.round() as i64)
        };
        let mode = |w: &str| saved(w).or(MODES.iter().position(|m| *m == w).map(|m| m as i64)).unwrap_or(-1);
        let hides = self.depth != "off" && saved(&self.depth) != Some(0);
        let queue = if p.queue > 0 { p.queue } else { self.queue };
        let over = crate::character::rims::mixed(mode(&self.blend[0]), mode(&self.blend[1]), hides);
        over.map(|a| if a == Alpha::Soft && queue >= 3000 { Alpha::Blend } else { a })
    }
}

/// Every property a shader's file declares: its name, its attributes and label, its kind in lower case, and what follows.
fn declarations(text: &str, mut each: impl FnMut(&str, &str, &str, &str)) {
    let Some(at) = text.find("Properties") else { return };
    let text = &text[at..];
    let text = &text[..text.find("SubShader").unwrap_or(text.len())];
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with("//") {
            continue;
        }
        // `[Attribute(_Other)] _Name ("Label", Kind) = default`: the name is the word before the bracket that opens a label.
        let Some(open) = line.match_indices('(').map(|m| m.0).find(|&i| line[i + 1..].trim_start().starts_with('"') && line[..i].matches('[').count() == line[..i].matches(']').count()) else { continue };
        let before = line[..open].trim_end();
        let name = &before[before.rfind(|c: char| !(c.is_alphanumeric() || c == '_')).map_or(0, |i| i + 1)..];
        let rest = &line[open + 1..];
        let Some(quote) = rest.rfind("\",").or_else(|| rest.rfind("\" ,")) else { continue };
        let after = rest[quote + 1..].trim_start_matches([' ', ',']);
        let Some(close) = after.find(')') else { continue };
        let kind = after[..close].trim().to_ascii_lowercase();
        each(name, &format!("{} {}", &before[..before.len() - name.len()], &rest[..quote]), &kind, &after[close + 1..]);
    }
}

/// A shader's name as the log may say it: a locked one ends in its material's own name.
pub(crate) fn public_name(shader: &str) -> &str {
    match shader.strip_prefix("hidden/locked/") {
        Some(rest) => rest.rfind('/').map_or("a locked shader", |i| &rest[..i]), // i18n: not shown (the log)
        None if shader.is_empty() => "a shader that is not in the project", // i18n: not shown (the log)
        None => shader,
    }
}

/// For a shader none of the rules above know: the picture and the colour most likely to be what it draws, by what its file
/// declares, rather than what another shader left in the material, or nothing at all.
pub(crate) fn unknown_shader(look: &mut Look, p: &Props, declared: &Declared, laid: Option<&Laid>) {
    unknown_picture(look, p, declared);
    // A metal is black where there is little to mirror, and another shader's number makes none of this one.
    if !declared.all.is_empty() && !declared.numbers.iter().map(|n| &n.0).chain(declared.all.iter().map(|d| &d.0)).any(|k| k.to_ascii_lowercase().contains("metal")) {
        look.surface = look.surface.take().map(crate::character::surface::Surface::no_metal);
        look.material.metallic = 0.0;
    }
    let Some(over) = laid.and_then(|l| l.lay(look, p)) else { return };
    // Where it is to be seen is not known: nowhere, and never a plain sheet over what it lies on. (What hides what is behind it is more
    // than a sheet.)
    if look.main_texture.is_none() && look.material.color[3] > 0.99 && over != orbiters_character::format::Alpha::Soft {
        look.material.color = [0.0; 4];
    }
}

/// An eyeball, by the names of its material and its shader, and nothing that is black beside one: lashes, brows, a pupil by itself.
fn is_an_eye(names: [&str; 2]) -> bool {
    const BESIDE: [&str; 11] = ["lash", "brow", "liner", "eyelid", "eyeshadow", "eyewear", "eyelet", "patch", "glass", "socket", "pupil"];
    // (`LeftEye` and `left_eye`, and not `greyed`.)
    let says = |name: &str| {
        let (b, low) = (name.as_bytes(), name.to_ascii_lowercase());
        let begins = |at: usize| at == 0 || !b[at - 1].is_ascii_alphabetic() || (b[at].is_ascii_uppercase() && b[at - 1].is_ascii_lowercase());
        ["eye", "iris"].iter().any(|w| low.match_indices(w).any(|(at, _)| begins(at)))
    };
    let beside = |name: &str| {
        let plain: String = name.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect();
        BESIDE.iter().any(|w| plain.contains(w))
    };
    names.iter().any(|n| says(n)) && !names.iter().any(|n| beside(n))
}

/// What else of a shader's own may be shown where the picture and colour of an eye come out black: the picture without a dark colour that
/// is the shader's own and nobody's choice, what the material says glows, and its other pictures and colours. Only of an eye: anything else
/// may be black because somebody wants it so.
fn instead(look: &Look, p: &Props, declared: &Declared, tint: Option<&str>, rest: &[&One], colors: &[(usize, String, [f32; 4])]) -> Vec<Instead> {
    let m = &look.material;
    if !is_an_eye([&m.name, &look.shader]) {
        return vec![];
    }
    let white = [1.0; 4];
    let chosen = |d: &One| p.color(&d.0).is_some_and(|c| d.3.is_none_or(|own| (0..3).any(|i| (c[i] - own[i]).abs() > 0.004)));
    let plain = |guid: &String, tiling, offset, color| Instead { picture: Some(guid.clone()), tiling, offset, color, glows: false };
    let nobodys = tint.is_some_and(|k| declared.all.iter().any(|d| d.0 == k && !chosen(d)));
    let mut out: Vec<_> = look.main_texture.iter().filter(|_| nobodys).map(|g| plain(g, m.tiling, m.offset, white)).collect();
    let glows = |k: &str| k.to_ascii_lowercase().contains("emissi") && !k.to_ascii_lowercase().contains("mask");
    let numbers = || declared.numbers.iter().filter(|n| glows(&n.0) || (n.2.contains("toggle") && glows(&n.2))).map(|(k, d, about)| (k.to_ascii_lowercase(), p.f(k, *d), about));
    // What switches it: by its name, or by an attribute that may name a keyword. Each must be on; with none, what somebody gave it says so.
    let mut switches = numbers().filter(|(k, _, about)| about.contains("toggle") || ["enable", "use", "toggle"].iter().any(|w| k.contains(w))).peekable();
    let picture = declared.all.iter().filter(|d| d.1 && glows(&d.0)).find_map(|d| p.placed(&d.0));
    let color = declared.all.iter().find(|d| !d.1 && glows(&d.0) && (p.color(&d.0).is_some() || d.3.is_some()));
    let on = if switches.peek().is_some() { switches.all(|(_, v, about)| v > 0.5 || p.keywords.iter().any(|w| about.contains(&format!("({})", w.to_ascii_lowercase())))) } else { picture.is_some() || color.is_some_and(chosen) };
    let strength = numbers().find(|(k, ..)| glows(k) && ["power", "strength", "intensity", "multiplier", "amount"].iter().any(|w| k.contains(w))).map_or(1.0, |n| n.1.clamp(0.0, 1.0));
    if on && strength > 0.0 && (picture.is_some() || color.is_some()) {
        // (Linear, as what glows is kept: one declared `[HDR]` is saved so.)
        let c = color.and_then(|d| Some((d, p.color(&d.0).or(d.3)?))).map_or(white, |(d, c)| if d.2.contains("[hdr]") { c } else { [srgb_to_linear(c[0]), srgb_to_linear(c[1]), srgb_to_linear(c[2]), c[3]] });
        let k = strength / c[0].max(c[1]).max(c[2]).max(1.0);
        let (guid, tiling, offset) = picture.map_or((None, m.tiling, m.offset), |(g, s, o)| (Some(g), s, o));
        out.push(Instead { picture: guid, tiling, offset, color: [c[0] * k, c[1] * k, c[2] * k, 1.0], glows: true });
    }
    out.extend(rest.iter().filter_map(|d| p.placed(&d.0)).map(|(g, s, o)| plain(&g, s, o, white)));
    out.extend(colors.iter().map(|c| Instead { picture: None, tiling: m.tiling, offset: m.offset, color: c.2.map(|v| v.min(1.0)), glows: false }));
    out
}

fn unknown_picture(look: &mut Look, p: &Props, declared: &Declared) {
    const OTHER: [&str; 34] = [
        "normal", "bump", "mask", "ramp", "matcap", "noise", "cube", "emissi", "metal", "smooth", "gloss", "occlusion", "height", "parallax", "lut", "dither", "flow", "distort", "detail",
        "shadow", "shade", "outline", "audio", "spec", "rim", "rough", "fog", "light", "glow", "gradient", "sparkle", "glitter", "vignette", "sclera",
    ];
    const FIRST: [&str; 9] = ["iris", "maintex", "maincolor", "main", "base", "albedo", "diffuse", "tint", "color"];
    let shader = look.shader.clone();
    let words = |d: &(String, bool, String, Option<[f32; 4]>)| d.0.to_ascii_lowercase();
    let rank = |d: &(String, bool, String, Option<[f32; 4]>)| {
        let marked = if d.1 { d.2.contains("[maintexture]") } else { d.2.contains("[maincolor]") };
        if marked { 0 } else { FIRST.iter().position(|w| words(d).contains(w)).map_or(FIRST.len() + 1, |i| i + 1) }
    };
    let plain = |d: &&(String, bool, String, Option<[f32; 4]>)| !OTHER.iter().any(|w| words(d).contains(w));
    let says = |k: &str| declared.all.iter().any(|d| d.0 == k);
    let known = !declared.all.is_empty();
    // A picture only another shader used is none of this one's.
    let main = ["_MainTex", "_BaseMap", "_BaseColorMap", "_MainTexture"].into_iter().find(|k| p.texture(k).is_some());
    let mut pictures: Vec<_> = declared.all.iter().filter(|d| d.1 && p.texture(&d.0).is_some()).filter(plain).collect();
    pictures.sort_by_key(|d| rank(d));
    if look.main_texture.is_some() && (!known || main.is_some_and(says)) {
        pictures.retain(|d| main != Some(d.0.as_str()));
        look.instead = instead(look, p, declared, None, &pictures, &[]);
        return;
    }
    look.main_texture = None;
    (look.material.tiling, look.material.offset) = ([1.0; 2], [0.0; 2]);
    if let Some((guid, scale, offset)) = pictures.first().and_then(|d| p.placed(&d.0)) {
        (look.main_texture, look.material.tiling, look.material.offset) = (Some(guid), scale, offset);
    }
    // Its colour: what it declares, or with its file gone what the material keeps.
    let own = |k: &str| p.color(k);
    let mut colors: Vec<(usize, String, [f32; 4])> = if known {
        declared.all.iter().filter(|d| !d.1).filter(plain).filter_map(|d| Some((rank(d), d.0.clone(), own(&d.0).or(d.3)?))).collect()
    } else {
        p.colors.iter().map(|(k, c)| (k.clone(), false, String::new(), Some(*c))).filter(|d| plain(&d)).map(|d| (rank(&d), d.0.clone(), d.3.unwrap())).collect()
    };
    colors.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    let white = |c: &[f32; 4]| c[..3].iter().all(|v| *v > 0.97);
    let color = if look.main_texture.is_some() { colors.first() } else { colors.iter().find(|c| !white(&c.2)).or(colors.first()) };
    let alpha = if !known || says("_Color") { look.material.color[3] } else { 1.0 };
    look.material.color = color.map_or([1.0, 1.0, 1.0, alpha], |(_, _, c)| {
        // Brighter than white: the same colour as bright as a surface can be.
        let k = c[0].max(c[1]).max(c[2]).max(1.0);
        [c[0] / k, c[1] / k, c[2] / k, if look.main_texture.is_some() || c[3] > 0.02 { c[3].min(1.0) } else { alpha }]
    });
    let tint = color.filter(|c| c.0 > FIRST.len()).map(|c| c.1.as_str());
    look.instead = instead(look, p, declared, tint, pictures.get(1..).unwrap_or(&[]), if tint.is_some() { &colors } else { &[] });
    let by = match (&look.main_texture, color) {
        (Some(_), _) => "its likeliest picture", // i18n: not shown (the log)
        (None, Some(c)) if !white(&c.2) => "its likeliest colour", // i18n: not shown (the log)
        _ => "plain white, nothing of it is known", // i18n: not shown (the log)
    };
    look.note = Some(format!("Shader {} is not known, shown by {by}", public_name(&shader))); // i18n: not shown (the log)
}

/// Whether lilToon draws it. A material keeps the values of every shader it once had, lilToon's version among them: one that
/// has since moved to another shader is that shader's, and lilToon's old switches (its glow above all) say nothing of it.
pub(crate) fn is_lil_toon(shader: &str, p: &Props) -> bool {
    // Shaders built on lilToon under a name of their own are told by the version alone.
    const OTHERS: [&str; 13] = [
        "poiyomi", "standard", "unlit/", "legacy shaders/", "vrchat/", "universal render pipeline/", "particles/", "autodesk", "mobile/", "sprites/", "mtoon", "unitychantoonshader", "silent", // i18n: not shown (names of shaders)
    ];
    shader.contains("liltoon") || (p.has("_lilToonVersion") && !OTHERS.iter().any(|o| shader.contains(o)) && !(shader.is_empty() && was_poiyomi(p)))
}

/// Whether Poiyomi draws it; with its shader's file gone, by what the material has.
pub(crate) fn is_poiyomi(shader: &str, p: &Props) -> bool {
    shader.contains("poiyomi") || (shader.is_empty() && (was_poiyomi(p) || (p.has("_LightingMode") && p.has("_LightingShadowColor"))))
}

/// A locked material names the shader it was locked from.
fn was_poiyomi(p: &Props) -> bool {
    p.tags.get("OriginalShader").is_some_and(|s| s.to_ascii_lowercase().contains("poiyomi"))
}

/// One of the shaders [`look`] has rules for (lower case).
pub(crate) fn is_known(shader: &str, p: &Props) -> bool {
    ["liltoon", "poiyomi", "standard", "unlit/", "legacy shaders/", "vrchat/", "universal render pipeline/", "particles/", "water", "autodesk"].iter().any(|k| shader.contains(k)) // i18n: not shown (names of shaders)
        || (p.has("_ShadeToony") && p.has("_ShadeColor"))
        || p.has("_1st_ShadeColor")
        || (shader.is_empty() && (p.has("_lilToonVersion") || p.has("_LightingMode")))
}

/// A water shader (Mochie's, and those like it) draws no picture: its colour comes from what it reflects and what
/// lies under it. A preview draws a see-through surface of its emission's tint with its ripples, smooth enough for the
/// sun to glint on them, which reads as water from the distances a preview looks from.
fn water(m: &mut Material, look: &mut Look, p: &Props) {
    let tint = p.linear("_EmissionColor", [0.35, 0.65, 0.75, 1.0]);
    let base = p.color("_Color").unwrap_or([1.0; 4]);
    // The tint lifted towards white: a shallow sea over sand.
    let lift = |t: f32, c: f32| (0.55 + t * 1.1).min(1.0) * c;
    m.color = [lift(tint[0], base[0]), lift(tint[1], base[1]), lift(tint[2], base[2]), p.f("_Opacity", 0.75).clamp(0.45, 0.85)];
    m.alpha = Alpha::Blend;
    m.shading = Shading::Lit;
    m.smoothness = 0.9;
    m.metallic = 0.0;
    m.emission = [0.0; 3];
    look.emission_texture = None;
    let scale = p.textures.get("_NormalMap0").map_or([1.0, 1.0], |t| t.1);
    let tile = p.f("_NormalMapScale0", 0.0);
    if let Some(guid) = p.texture("_NormalMap0").or_else(|| p.texture("_BumpMap")).or_else(|| p.texture("_NormalMap")) {
        look.normal_texture = Some(guid.clone());
        m.normal_scale = p.f("_NormalStr0", 0.4).clamp(0.0, 1.0).max(0.2);
        if look.main_texture.is_none() {
            m.tiling = if tile > 0.0 { [tile, tile] } else { scale };
        }
    }
}

/// From the render queue (as Unity sorts it), else the shader's own blend mode.
fn alpha(shader: &str, p: &Props) -> Alpha {
    let by_queue = |q: i64| {
        if q >= 3000 {
            Alpha::Blend
        } else if q >= 2450 {
            Alpha::Cutout
        } else {
            Alpha::Opaque
        }
    };
    if p.queue > 0 {
        return by_queue(p.queue);
    }
    if let Some(t) = p.tags.get("RenderType") {
        match t.as_str() {
            "TransparentCutout" => return Alpha::Cutout,
            "Transparent" | "Fade" => return Alpha::Blend, // i18n: not shown (Unity's own names)
            "Opaque" => return Alpha::Opaque, // i18n: not shown (Unity's own names)
            _ => {}
        }
    }
    if shader.contains("cutout") || shader.contains("transparentcutout") {
        return Alpha::Cutout;
    }
    if shader.contains("transparent") || shader.contains("fade") || shader.contains("/trans") {
        return Alpha::Blend;
    }
    // Standard's and Poiyomi's Rendering Mode.
    match p.f("_Mode", 0.0).round() as i64 {
        1 => Alpha::Cutout,
        2..=6 if p.has("_Mode") => Alpha::Blend,
        _ => Alpha::Opaque,
    }
}

fn standard(m: &mut Material, look: &mut Look, shader: &str, p: &Props) {
    let urp = p.has("_Smoothness") && !p.has("_Glossiness");
    let metallic = p.f("_Metallic", 0.0);
    let smoothness = if p.has("_Glossiness") {
        p.f("_Glossiness", 0.5)
    } else if urp {
        p.f("_Smoothness", 0.5)
    } else if shader.contains("diffuse") || shader.contains("lightmapped") || shader.contains("matcap") {
        0.0
    } else if shader.contains("specular") && p.has("_Shininess") {
        p.f("_Shininess", 0.0).clamp(0.0, 1.0) * 0.6
    } else {
        0.2
    };
    // A [Gamma] slider (Standard's Metallic) is converted in a linear project; no metallic map read here.
    m.metallic = if p.has("_Glossiness") { srgb_to_linear(metallic) } else { metallic };
    m.smoothness = smoothness;
    if p.texture("_MetallicGlossMap").is_some() {
        // The map would scale them; without reading it, keep them modest.
        m.metallic *= 0.5;
        m.smoothness = p.f("_GlossMapScale", smoothness) * 0.6;
    }
    emission(m, look, p, p.keyword("_EMISSION"), 1.0, "_EmissionColor", "_EmissionMap");
}

fn lil_toon(m: &mut Material, look: &mut Look, p: &Props) {
    if p.f("_AsUnlit", 0.0) >= 0.99 {
        m.shading = Shading::Unlit;
    } else if p.on("_UseShadow") {
        m.shading = Shading::Toon;
        let c = p.linear("_ShadowColor", [0.82, 0.76, 0.85, 1.0]);
        let strength = p.f("_ShadowStrength", 1.0) * p.color("_ShadowColor").map_or(1.0, |c| c[3]);
        m.shade = [0, 1, 2].map(|k| 1.0 + (c[k] - 1.0) * strength);
        m.shade_border = p.f("_ShadowBorder", 0.5);
        m.shade_blur = p.f("_ShadowBlur", 0.1);
    } else {
        m.shading = Shading::Flat;
    }
    m.smoothness = 0.0;
    if p.on("_UseReflection") {
        m.metallic = p.f("_Metallic", 0.0);
        m.smoothness = p.f("_Smoothness", 1.0);
    }
    emission(m, look, p, p.on("_UseEmission"), p.f("_EmissionBlend", 1.0), "_EmissionColor", "_EmissionMap");
}

fn poiyomi(m: &mut Material, look: &mut Look, p: &Props) {
    let mode = p.f("_LightingMode", 5.0).round() as i64;
    let strength = p.f("_ShadowStrength", 1.0);
    let tint = |prop: &str, scale: f32| {
        let c = p.linear(prop, [1.0; 4]);
        [0, 1, 2].map(|k| 1.0 + (c[k] * scale - 1.0) * strength)
    };
    match mode {
        0 => toon(m, tint("_LightingShadowColor", 0.55), 0.5, 0.4),
        1 => toon(m, tint("_ShadowColor", 1.0), p.f("_ShadowBorder", 0.5), p.f("_ShadowBlur", 0.1)),
        2 => toon(m, tint("_LightingShadowColor", 0.4), 0.45, 0.9),
        4 => toon(m, tint("_1st_ShadeColor", 1.0), p.f("_BaseColor_Step", 0.5), p.f("_BaseShade_Feather", 0.0001)),
        3 | 6 | 7 => m.shading = Shading::Lit,
        _ => m.shading = Shading::Flat,
    }
    m.metallic = 0.0;
    m.smoothness = 0.0;
    if p.on("_MochieBRDF") {
        m.metallic = p.f("_MochieMetallicMultiplier", 0.0);
        m.smoothness = p.f("_MochieRoughnessMultiplier", 1.0);
    }
    emission(m, look, p, p.on("_EnableEmission"), p.f("_EmissionStrength", 1.0), "_EmissionColor", "_EmissionMap");
}

fn mtoon(m: &mut Material, look: &mut Look, p: &Props) {
    let lit = p.linear("_Color", [1.0; 4]);
    let shade = p.linear("_ShadeColor", [0.97, 0.81, 0.86, 1.0]);
    let tint = [0, 1, 2].map(|k| ratio(shade[k], lit[k]));
    let toony = p.f("_ShadeToony", 0.9);
    let shift = p.f("_ShadeShift", 0.0);
    toon(m, tint, (0.5 - shift * 0.5).clamp(0.0, 1.0), (1.0 - toony).clamp(0.0, 1.0));
    m.smoothness = 0.0;
    emission(m, look, p, p.has("_EmissionColor"), 1.0, "_EmissionColor", "_EmissionMap");
}

fn unity_toon(m: &mut Material, look: &mut Look, p: &Props) {
    let lit = p.linear("_BaseColor", [1.0; 4]);
    let shade = p.linear("_1st_ShadeColor", [1.0; 4]);
    toon(m, [0, 1, 2].map(|k| ratio(shade[k], lit[k])), p.f("_BaseColor_Step", 0.5), p.f("_BaseShade_Feather", 0.0001));
    m.smoothness = 0.0;
    emission(m, look, p, p.has("_Emissive_Color"), 1.0, "_Emissive_Color", "_Emissive_Tex");
}

fn toon(m: &mut Material, shade: [f32; 3], border: f32, blur: f32) {
    m.shading = Shading::Toon;
    m.shade = shade.map(|c| c.clamp(0.0, 1.0));
    m.shade_border = border.clamp(0.0, 1.0);
    m.shade_blur = blur.clamp(0.0, 1.0);
}

fn ratio(shade: f32, lit: f32) -> f32 {
    if lit > 0.001 {
        (shade / lit).clamp(0.0, 1.0)
    } else {
        1.0
    }
}

fn emission(m: &mut Material, look: &mut Look, p: &Props, on: bool, strength: f32, color: &str, texture: &str) {
    if !on || !p.colors.contains_key(color) {
        return;
    }
    let c = p.linear(color, [0.0; 4]);
    let c = [c[0] * strength, c[1] * strength, c[2] * strength];
    if c.iter().all(|v| *v <= 0.001) {
        return;
    }
    m.emission = c;
    look.emission_texture = p.texture(texture).cloned();
}

/// A shader's name from its file (`Shader "lilToon"`), lowercase.
pub fn shader_name(text: &str) -> Option<String> {
    // (Some are written with nothing between the word and the name.)
    let rest = text.match_indices("Shader").find_map(|(i, _)| text[i + 6..].trim_start().strip_prefix('"'))?; // i18n: not shown (a word of a shader file)
    Some(rest[..rest.find('"')?].to_ascii_lowercase())
}

/// Unity's built-in shaders by file ID (`guid: 0000000000000000f000000000000000`).
pub fn builtin_shader(file_id: i64) -> &'static str {
    match file_id {
        46 => "standard",
        45 => "standard (specular setup)", // i18n: not shown (Unity's own names)
        10750 => "unlit/texture",
        10751 => "unlit/transparent",
        10752 => "unlit/transparent cutout", // i18n: not shown (Unity's own names)
        10753 => "unlit/color",
        10755 => "unlit/texture",
        200 | 7 => "legacy shaders/diffuse", // i18n: not shown (Unity's own names)
        103 => "skybox/cubemap",
        104 => "skybox/6 sided", // i18n: not shown (Unity's own names)
        106 => "skybox/procedural",
        108 => "skybox/panoramic",
        _ => "standard",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mat(shader_floats: &str, colors: &str) -> String {
        format!(
            "%YAML 1.1\n--- !u!21 &2100000\nMaterial:\n  m_Name: Body\n  m_Shader: {{fileID: 4800000, guid: 11112222333344445555666677778888, type: 3}}\n  m_ValidKeywords: []\n  m_CustomRenderQueue: -1\n  m_SavedProperties:\n    serializedVersion: 3\n    m_TexEnvs:\n    - _MainTex:\n        m_Texture: {{fileID: 2800000, guid: 99990000000000000000000000000000, type: 3}}\n        m_Scale: {{x: 1, y: 1}}\n        m_Offset: {{x: 0, y: 0}}\n    - _EmissionMap:\n        m_Texture: {{fileID: 2800000, guid: 88880000000000000000000000000000, type: 3}}\n        m_Scale: {{x: 1, y: 1}}\n        m_Offset: {{x: 0, y: 0}}\n    m_Floats:\n{shader_floats}    m_Colors:\n{colors}"
        )
    }

    #[test]
    fn liltoon_draws_toon_with_its_shadow_colour() {
        let text = mat(
            "    - _lilToonVersion: 44\n    - _UseShadow: 1\n    - _ShadowStrength: 1\n    - _Cull: 0\n",
            "    - _Color: {r: 0.5, g: 0.5, b: 1, a: 1}\n    - _ShadowColor: {r: 0.5, g: 0.5, b: 0.5, a: 1}\n",
        );
        let (name, shader, p) = props(&text).unwrap();
        assert_eq!(name, "Body");
        assert_eq!(shader.unwrap().guid.as_deref(), Some("11112222333344445555666677778888"));
        let l = look(&name, "liltoon", &p);
        assert_eq!(l.material.shading, Shading::Toon);
        assert!((l.material.shade[0] - srgb_to_linear(0.5)).abs() < 1e-4);
        assert_eq!(l.material.color, [0.5, 0.5, 1.0, 1.0]);
        assert_eq!(l.material.cull, Cull::Off);
        assert_eq!(l.main_texture.as_deref(), Some("99990000000000000000000000000000"));
        assert_eq!(l.emission_texture, None, "lilToon's emission is off");
    }

    #[test]
    fn poiyomi_emission_brings_its_mask_and_the_queue_sets_alpha() {
        let text = mat(
            "    - _LightingMode: 6\n    - _EnableEmission: 1\n    - _EmissionStrength: 2\n",
            "    - _Color: {r: 1, g: 1, b: 1, a: 1}\n    - _EmissionColor: {r: 1, g: 0, b: 0, a: 1}\n    - _LightingShadowColor: {r: 1, g: 1, b: 1, a: 1}\n",
        )
        .replace("m_CustomRenderQueue: -1", "m_CustomRenderQueue: 2460");
        let (name, _, p) = props(&text).unwrap();
        let l = look(&name, "hidden/locked/.poiyomi/poiyomi toon/body", &p);
        assert_eq!(l.material.shading, Shading::Lit);
        assert_eq!(l.material.emission, [2.0, 0.0, 0.0]);
        assert_eq!(l.emission_texture.as_deref(), Some("88880000000000000000000000000000"));
        assert_eq!(l.material.alpha, Alpha::Cutout);
    }

    #[test]
    fn what_liltoon_left_behind_says_nothing_once_another_shader_draws() {
        // Poiyomi's own glow is off; the one lilToon had is still written as on, without a picture.
        let text = mat(
            "    - _lilToonVersion: 43\n    - _UseEmission: 1\n    - _EnableEmission: 0\n    - _EmissionStrength: 2\n    - _LightingMode: 6\n",
            "    - _Color: {r: 1, g: 1, b: 1, a: 1}\n    - _EmissionColor: {r: 1, g: 1, b: 1, a: 1}\n    - _LightingShadowColor: {r: 1, g: 1, b: 1, a: 1}\n",
        );
        let (name, _, p) = props(&text).unwrap();
        for shader in ["hidden/locked/.poiyomi/poiyomi toon/123", "standard", "unlit/texture"] {
            assert_eq!(look(&name, shader, &p).material.emission, [0.0; 3], "{shader}");
        }
        assert_eq!(look(&name, "hidden/liltoonoutline", &p).material.emission, [1.0; 3]);
        assert_eq!(look(&name, "a shop/its own cloth", &p).material.emission, [1.0; 3], "built on lilToon under its own name");
        // Its locked shader's file is gone: the material still says where it came from.
        assert_eq!(look(&name, "", &p).material.emission, [1.0; 3]);
        let (name, _, p) = props(&text.replace("  m_SavedProperties:", "  stringTagMap:\n    OriginalShader: .poiyomi/Poiyomi Toon\n  m_SavedProperties:")).unwrap();
        assert_eq!(look(&name, "", &p).material.emission, [0.0; 3]);
    }

    #[test]
    fn a_missing_shader_is_guessed_from_its_properties_and_unknown_ones_draw_lit() {
        let text = mat("    - _LightingMode: 5\n", "    - _LightingShadowColor: {r: 1, g: 1, b: 1, a: 1}\n");
        let (name, _, p) = props(&text).unwrap();
        assert_eq!(look(&name, "", &p).material.shading, Shading::Flat, "Poiyomi's Flat lighting");
        let text = mat("    - _Glossiness: 0.8\n    - _Metallic: 1\n    - _Mode: 3\n", "    - _Color: {r: 1, g: 1, b: 1, a: 0.5}\n");
        let (name, _, p) = props(&text).unwrap();
        let l = look(&name, "standard", &p);
        assert_eq!((l.material.shading, l.material.alpha), (Shading::Lit, Alpha::Blend));
        assert!((l.material.smoothness - 0.8).abs() < 1e-6 && (l.material.metallic - 1.0).abs() < 1e-6);
    }

    #[test]
    fn shader_names_come_from_the_shader_file() {
        assert_eq!(shader_name("// comment\nShader \"lilToon/Cutout\" {\n").as_deref(), Some("liltoon/cutout"));
        assert_eq!(shader_name("Shader\"!Eyes/One\"\n{").as_deref(), Some("!eyes/one"), "nothing between the two");
        assert_eq!(shader_name("nothing"), None);
    }
}
