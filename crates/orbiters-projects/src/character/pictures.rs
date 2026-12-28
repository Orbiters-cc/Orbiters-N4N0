use super::*;
use crate::preview;
use scene::texture;

pub(super) fn read(c: &mut Character, loader: &mut Loader, slots: &[prefab::MatSource]) -> Result<()> {
    let mut surfaces = vec![];
    let mut paints = paint::Jobs::default();
    let mut eyes = vec![];
    let mut overlays = std::collections::HashSet::new();
    let mut shaders = HashMap::new();
    let mut jobs: Vec<(String, bool, u32)> = vec![];
    let principal = c.meshes.iter().max_by_key(|m| m.positions.len()).and_then(|m| m.submeshes.iter().max_by_key(|s| s.count)).map(|s| s.material);
    for (i, slot) in slots.iter().enumerate() {
        loader.limits.check("reading avatar materials")?;
        let look = match build::resolve_material(loader, slot, &mut shaders) {
            Ok(look) => look,
            Err(e) => {
                loader.missing.push(format!("Material: {e}"));
                c.materials.push(Material::default());
                continue;
            }
        };
        if loader.screen_shaders.contains(&look.shader) {
            loader.missing.push(format!("Screen overlay {}", look.material.name));
            overlays.insert(i);
        }
        if let Some(note) = look.note {
            loader.missing.push(note);
        }
        let mut picture = |guid: Option<String>, linear: bool, side: u32| {
            let guid = guid?;
            if let Some(idx) = jobs.iter().position(|(g, l, _)| *g == guid && *l == linear) {
                jobs[idx].2 = jobs[idx].2.max(side);
                return Some(idx);
            }
            jobs.push((guid, linear, side));
            Some(jobs.len() - 1)
        };
        let m = look.material;
        let side = if principal == Some(i) { 2048 } else { 1024 };
        let painted = look.paint.is_some();
        let mut mat = Material {
            name: m.name,
            color: m.color,
            tiling: m.tiling,
            offset: m.offset,
            picture: None,
            normal_picture: picture(look.normal_texture, true, 1024),
            emission_picture: picture(look.emission_texture.filter(|_| !painted), false, 1024),
            surface_picture: None,
            alpha: match m.alpha {
                preview::Alpha::Opaque => Alpha::Opaque,
                preview::Alpha::Cutout => Alpha::Cutout,
                preview::Alpha::Blend => Alpha::Blend,
            },
            cull: match m.cull {
                preview::Cull::Back => Cull::Back,
                preview::Cull::Off => Cull::Off,
                preview::Cull::Front => Cull::Front,
            },
            shading: match m.shading {
                preview::Shading::Lit => Shading::Lit,
                preview::Shading::Flat => Shading::Flat,
                preview::Shading::Toon => Shading::Toon,
                preview::Shading::Unlit => Shading::Unlit,
            },
            metallic: 0.,
            smoothness: 0.,
            cutoff: m.cutoff,
            normal_scale: m.normal_scale,
            emission: m.emission,
            shade: m.shade,
            shade_border: m.shade_border,
            shade_blur: m.shade_blur,
        };
        if paints.add(i, look.paint, &mut mat, &look.main_texture, side) {
            mat.picture = picture(look.main_texture, false, side);
        }
        if let Some(eye) = look.eye {
            // Drawn by its shader alone, unlit: its picture is painted below.
            (mat.picture, mat.normal_picture, mat.emission_picture, mat.emission) = (None, None, None, [0.; 3]);
            (mat.color, mat.shading) = ([1.; 4], Shading::Unlit);
            mat.alpha = if eye.see_through() { Alpha::Blend } else { Alpha::Opaque };
            eyes.push((i, eye));
        } else if let Some(surface) = look.surface {
            surface.assign(&mut mat, &mut surfaces);
        }
        c.materials.push(mat);
    }
    if !overlays.is_empty() {
        for m in &mut c.meshes {
            m.submeshes.retain(|s| !overlays.contains(&s.material));
        }
        let mut indices = vec![];
        c.meshes.retain(|m| {
            let keep = !m.submeshes.is_empty();
            indices.push(keep);
            keep
        });
        let mut next = 0;
        let remap: Vec<_> = indices
            .iter()
            .map(|&keep| {
                keep.then(|| {
                    next += 1;
                    next - 1
                })
            })
            .collect();
        for at in c.eyelids.iter_mut().chain(&mut c.visemes) {
            *at = at.and_then(|(i, j)| Some((remap[i]?, j)));
        }
    }
    let limits = loader.limits;
    let paths: Vec<_> = jobs.iter().map(|(guid, linear, side)| (loader.assets.path(guid), *linear, *side)).collect();
    loader.files.extend(paths.iter().filter_map(|x| x.0.clone()));
    let results = build::in_parallel(&paths, limits, |(path, linear, side)| -> Result<Picture> {
        limits.check("reading avatar pictures")?;
        let img = texture::decode(path.as_ref().context("missing picture")?, limits.max_texture_bytes)?;
        limits.check("resizing avatar pictures")?;
        let enc = texture::encode(&img, *side, true)?;
        Ok(Picture { width: enc.width, height: enc.height, linear: *linear, data: enc.bytes })
    });
    let mut remap = vec![];
    for (i, result) in results.into_iter().enumerate() {
        match result {
            Ok(p) => {
                remap.push(Some(c.pictures.len()));
                c.pictures.push(p)
            }
            Err(e) => {
                remap.push(None);
                loader.missing.push(format!("Picture {}: {e}", jobs[i].0));
            }
        }
    }
    for m in &mut c.materials {
        if m.emission_picture.is_some_and(|p| remap[p].is_none()) {
            m.emission = [0.; 3];
        }
        for slot in [&mut m.picture, &mut m.normal_picture, &mut m.emission_picture] {
            *slot = slot.and_then(|i| remap[i]);
        }
    }
    paints.run(loader, c)?;
    for (i, eye) in eyes {
        let uvs = c.meshes.iter().flat_map(|m| {
            let of = m.submeshes.iter().filter(|s| s.material == i);
            of.flat_map(|s| &m.indices[s.first as usize..(s.first + s.count) as usize]).map(|&v| m.uvs[v as usize])
        });
        let (picture, tiling, offset) = eye.paint(uvs, limits)?;
        c.pictures.push(picture);
        let m = &mut c.materials[i];
        (m.picture, m.tiling, m.offset) = (Some(c.pictures.len() - 1), tiling, offset);
    }
    surface::Surface::pictures(loader, &surfaces, c)
}
