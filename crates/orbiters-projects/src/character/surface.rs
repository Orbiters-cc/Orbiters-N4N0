//! Surface controls in Unity shader properties. Convert once, before upload, so a
//! material never needs a shader variant or extra samplers on Home.
use super::*;
use image::ImageEncoder as _;
use scene::{material::Props, texture};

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
        if shader.contains("poiyomi") || (shader.is_empty() && p.has("_MochieBRDF")) {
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
        if shader.contains("liltoon") || (shader.is_empty() && p.has("_lilToonVersion")) {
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

    pub(super) fn pictures(loader: &mut Loader, jobs: &[Self], c: &mut Character) -> Result<()> {
        let mut paths = HashMap::new();
        for guid in jobs.iter().flat_map(|job| job.0.iter().filter_map(|ch| ch.map.as_ref())) {
            paths.entry(guid).or_insert_with(|| loader.assets.path(guid));
        }
        loader.files.extend(paths.values().flatten().cloned());
        let limits = loader.limits;
        let results = build::in_parallel(jobs, limits, |job| -> Result<Picture> {
            let mut maps = HashMap::new();
            for guid in job.0.iter().filter_map(|ch| ch.map.as_ref()) {
                if maps.contains_key(guid) {
                    continue;
                }
                limits.check("reading surface maps")?;
                let src = texture::decode(paths[guid].as_ref().context("missing surface map")?, limits.max_texture_bytes)?;
                let (w, h) = src.dimensions();
                let scale = 1024. / w.max(h) as f32;
                let small =
                    if scale >= 1. { src } else { image::imageops::thumbnail(&src, ((w as f32 * scale) as u32).max(1), ((h as f32 * scale) as u32).max(1)) };
                maps.insert(guid, small);
            }
            let (width, height) = maps.values().map(|img| img.dimensions()).max_by_key(|(w, h)| w * h).unwrap_or((1, 1));
            let sources = job.0.each_ref().map(|ch| ch.map.as_ref().map(|g| &maps[g]));
            let rgba = image::RgbaImage::from_fn(width, height, |x, y| {
                image::Rgba(std::array::from_fn(|i| {
                    let ch = &job.0[i];
                    let v = sources[i].map_or(1., |img| img.get_pixel(x * img.width() / width, y * img.height() / height)[ch.component] as f32 / 255.);
                    (ch.sample(v) * 255.).round() as u8
                }))
            });
            let mut data = vec![];
            image::codecs::png::PngEncoder::new(&mut data).write_image(&rgba, width, height, image::ExtendedColorType::Rgba8)?;
            Ok(Picture { width, height, linear: true, data })
        });
        let remap: Vec<_> = results
            .into_iter()
            .map(|r| match r {
                Ok(pic) => {
                    c.pictures.push(pic);
                    Some(c.pictures.len() - 1)
                }
                Err(e) => {
                    loader.missing.push(format!("Surface map: {e}"));
                    None
                }
            })
            .collect();
        for m in &mut c.materials {
            if let Some(i) = m.surface_picture {
                m.surface_picture = remap[i];
                if m.surface_picture.is_none() {
                    m.metallic = 0.;
                    m.smoothness = 0.;
                }
            }
        }
        limits.check("finishing surface maps")
    }
}
