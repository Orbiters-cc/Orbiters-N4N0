//! Surface controls in Unity shader properties. Convert once, before upload, so a
//! material never needs a shader variant or extra samplers on Home.
use super::*;
use image::ImageEncoder as _;
use scene::material::Props;

#[derive(Clone, Debug, PartialEq)]
struct Channel {
    map: Option<String>,
    component: usize,
    scale: f32,
    invert: bool,
}
impl Channel {
    fn sample(&self, x: f32) -> f32 {
        let v = x * self.scale;
        (if self.invert { 1. - v } else { v }).clamp(0., 1.)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Surface([Channel; 4]);

impl Surface {
    pub(crate) fn read(shader: &str, p: &Props) -> Self {
        let channel = |name: &str, component: usize, scale: f32, invert: bool| Channel {
            map: (component < 4 && scale != 0.).then(|| p.texture(name).cloned()).flatten(),
            component,
            scale,
            invert,
        };
        let constant = |v| channel("", 4, v, false);
        let plain = |m, s| Self([m, s, constant(1.), constant(1.)]);
        let matte = || plain(constant(0.), constant(0.));
        let on = |key| p.f(key, 0.) > 0.5;
        let slot = |key, default| p.f(key, default).round() as usize;
        if shader.contains("poiyomi") || (shader.is_empty() && p.has("_MochieBRDF") && !crate::scene::material::is_lil_toon(shader, p)) {
            if !on("_MochieBRDF") {
                return matte();
            }
            // The shader calls this Roughness, but its slider and sampled value
            // are smoothness. Invert *after* applying the multiplier.
            let packed = |key, default, scale, invert| channel("_MochieMetallicMaps", slot(key, default), scale, on(invert));
            return Self([
                packed("_MochieMetallicMapsMetallicChannel", 0., p.f("_MochieMetallicMultiplier", 0.), "_MochieMetallicMapInvert"),
                packed("_MochieMetallicMapsRoughnessChannel", 1., p.f("_MochieRoughnessMultiplier", 1.), "_MochieRoughnessMapInvert"),
                packed("_MochieMetallicMapsReflectionMaskChannel", 2., p.f("_MochieReflectionStrength", 1.), "_MochieReflectionMaskInvert"),
                packed("_MochieMetallicMapsSpecularMaskChannel", 3., p.f("_MochieSpecularStrength", 1.), "_MochieSpecularMaskInvert"),
            ]);
        }
        let metal = p.f("_Metallic", 0.);
        if crate::scene::material::is_lil_toon(shader, p) {
            if !on("_UseReflection") {
                return matte();
            }
            return plain(channel("_MetallicGlossMap", 0, metal, false), channel("_SmoothnessTex", 0, p.f("_Smoothness", 1.), false));
        }
        if shader.contains("unlit") || shader.contains("toon") || shader.contains("matcap") || p.has("_1st_ShadeColor") || p.has("_ShadeToony") {
            return matte();
        }
        if shader.contains("mochie") && p.has("_Roughness") {
            let rough = p.f("_Roughness", 1.);
            if on("_PackedWorkflow") {
                return plain(
                    channel("_PackedMap", slot("_MetallicChannel", 0.), metal, false),
                    channel("_PackedMap", slot("_RoughnessChannel", 1.), rough, !on("_UseSmoothness")),
                );
            }
            return plain(channel("_MetallicMap", 0, metal, false), channel("_RoughnessMap", 0, rough, !on("_UseSmoothness")));
        }
        if p.texture("_MetallicGlossMap").is_some() || on("_SmoothnessTextureChannel") {
            let metallic = if p.texture("_MetallicGlossMap").is_some() { channel("_MetallicGlossMap", 0, 1., false) } else { constant(metal) };
            return plain(
                metallic,
                channel(
                    if on("_SmoothnessTextureChannel") { "_MainTex" } else { "_MetallicGlossMap" },
                    3,
                    p.f("_GlossMapScale", p.f("_Smoothness", 1.)),
                    false,
                ),
            );
        }
        let s = p.f("_Glossiness", p.f("_Smoothness", p.f("_Shininess", 0.)));
        plain(constant(if p.has("_Glossiness") { scene::material::srgb_to_linear(metal) } else { metal }), constant(s))
    }

    /// The same all over.
    pub(crate) fn even(metallic: f32, smoothness: f32) -> Self {
        let constant = |scale| Channel { map: None, component: 4, scale, invert: false };
        Self([constant(metallic), constant(smoothness), constant(1.), constant(1.)])
    }

    pub(crate) fn no_metal(mut self) -> Self {
        self.0[0] = Channel { map: None, component: 4, scale: 0., invert: false };
        self
    }

    pub(super) fn assign(self, m: &mut Material, jobs: &mut Vec<Self>) {
        let values = self.0.each_ref().map(|ch| ch.sample(1.));
        if self.0.iter().all(|ch| ch.map.is_none()) && (values[2..] == [1., 1.] || values[0..2] == [0., 0.]) {
            [m.metallic, m.smoothness] = [values[0], values[1]];
            return;
        }
        m.metallic = 1.;
        m.smoothness = 1.;
        m.surface_picture = Some(jobs.iter().position(|v| v == &self).unwrap_or_else(|| {
            jobs.push(self);
            jobs.len() - 1
        }));
    }

    /// The files it is made of.
    pub(super) fn files(&self) -> impl Iterator<Item = &String> {
        self.0.iter().filter_map(|ch| ch.map.as_ref())
    }

    /// `source`: the picture of a file.
    pub(super) fn paint<'a>(&self, source: impl Fn(&str) -> Option<&'a Result<image::RgbaImage, String>>) -> Result<Picture> {
        let mut sources = [None; 4];
        for (to, ch) in sources.iter_mut().zip(&self.0) {
            let Some(guid) = &ch.map else { continue };
            *to = match source(guid) {
                Some(Ok(img)) => Some(img),
                Some(Err(e)) => anyhow::bail!("{e}"),
                None => anyhow::bail!("missing surface map"),
            };
        }
        let (width, height) = largest(&sources);
        // What each byte of a map comes to.
        let of: [[u8; 256]; 4] = std::array::from_fn(|i| std::array::from_fn(|v| (self.0[i].sample(v as f32 / 255.) * 255.).round() as u8));
        let plain: [u8; 4] = std::array::from_fn(|i| (self.0[i].sample(1.) * 255.).round() as u8);
        let mut rgba = image::RgbaImage::from_pixel(width, height, image::Rgba(plain));
        for (i, img) in sources.iter().enumerate().filter_map(|(i, s)| Some((i, (*s)?))) {
            let across: Vec<usize> = (0..width).map(|x| (x * img.width() / width) as usize * 4 + self.0[i].component).collect();
            let line = img.width() as usize * 4;
            for (y, to) in (0..height).zip(rgba.chunks_exact_mut(width as usize * 4)) {
                let from = &img.as_raw()[(y * img.height() / height) as usize * line..][..line];
                to.chunks_exact_mut(4).zip(&across).for_each(|(to, &x)| to[i] = of[i][usize::from(from[x])]);
            }
        }
        let mut data = vec![];
        image::codecs::png::PngEncoder::new(&mut data).write_image(&rgba, width, height, image::ExtendedColorType::Rgba8)?;
        Ok(Picture { width, height, linear: true, data })
    }
}

fn largest(sources: &[Option<&image::RgbaImage>; 4]) -> (u32, u32) {
    sources.iter().flatten().map(|img| img.dimensions()).max_by_key(|(w, h)| w * h).unwrap_or((1, 1))
}

/// A map as large as one is painted of.
pub(super) fn small(src: &image::RgbaImage) -> image::RgbaImage {
    let (w, h) = src.dimensions();
    let scale = 1024. / w.max(h) as f32;
    if scale >= 1. { src.clone() } else { scene::texture::thumbnail(src, ((w as f32 * scale) as u32).max(1), ((h as f32 * scale) as u32).max(1)) }
}
