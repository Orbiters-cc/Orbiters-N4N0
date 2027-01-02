use super::*;
use crate::preview;
use cache::{key, Part};

/// How the materials look, read before the meshes are, and their pictures on the way.
pub(super) struct Looks {
    /// None: that one could not be.
    read: Vec<(prefab::MatSource, Option<scene::material::Look>)>,
    shaders: HashMap<String, String>,
    ahead: files::Ahead,
}

impl Looks {
    pub(super) fn ahead<'a>(loader: &mut Loader, slots: impl Iterator<Item = &'a prefab::MatSource>, parts: &cache::Parts) -> Result<Self> {
        let (mut read, mut shaders, mut files) = (vec![], HashMap::new(), vec![]);
        for slot in slots {
            if read.iter().any(|(s, _)| s == slot) {
                continue;
            }
            loader.limits.check("reading avatar materials")?;
            let look = build::resolve_material(loader, slot, &mut shaders);
            // (Most of them were kept when the avatar was: those that were not are read when it is known which.)
            if let Some(look) = look.as_ref().ok().filter(|l| !parts.had_some && l.eye.is_none()) {
                let mut want = |guid: &str| files.extend(loader.assets.path(guid));
                [&look.main_texture, &look.normal_texture].into_iter().flatten().for_each(|g| want(g));
                look.emission_texture.iter().filter(|_| look.paint.is_none()).for_each(|g| want(g));
                look.paint.iter().flat_map(|p| p.files()).for_each(&mut want);
                look.surface.iter().flat_map(|s| s.files()).for_each(|g| want(g));
            }
            read.push((slot.clone(), look.ok()));
        }
        Ok(Self { read, shaders, ahead: files::Ahead::new(files, loader.limits) })
    }

    fn of(&self, slot: &prefab::MatSource) -> Option<scene::material::Look> {
        self.read.iter().find(|(s, _)| s == slot)?.1.clone()
    }
}

/// Whom the pictures are for.
pub(super) enum For<'a, 'b> {
    /// Someone who waits: of Unity's small pictures alone ([`quick`]).
    Now,
    /// The character itself. If there is someone who waits, he is shown it with small pictures meanwhile.
    Good(Option<&'a mut (dyn FnMut(Arc<Character>, &[i64]) + 'b)>),
}

/// Says whether all were there that it was to be made of.
pub(super) fn read(c: &mut Character, loader: &mut Loader, slots: &[prefab::MatSource], looks: &Looks, parts: &mut cache::Parts, whom: For) -> Result<bool> {
    let quickly = matches!(whom, For::Now);
    let largest = if quickly { quick::SIDE } else { u32::MAX };
    let mut shaders = looks.shaders.clone();
    let mut surfaces = vec![];
    let mut paints = paint::Jobs::default();
    let mut eyes = vec![];
    let (mut maybe, mut dark) = (vec![], vec![]);
    let mut overlays = std::collections::HashSet::new();
    let mut jobs: Vec<(String, bool, u32)> = vec![];
    let principal = c.meshes.iter().max_by_key(|m| m.positions.len()).and_then(|m| m.submeshes.iter().max_by_key(|s| s.count)).map(|s| s.material);
    for (i, slot) in slots.iter().enumerate() {
        loader.limits.check("reading avatar materials")?;
        let look = looks.of(slot).map(Ok).unwrap_or_else(|| {
            ensure!(!quickly, "a material that is not read yet");
            build::resolve_material(loader, slot, &mut shaders)
        });
        let look = match look {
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
            alpha: look.blends.unwrap_or(match m.alpha {
                preview::Alpha::Opaque => Alpha::Opaque,
                preview::Alpha::Cutout => Alpha::Cutout,
                preview::Alpha::Blend => Alpha::Blend,
            }),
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
            seen: Default::default(),
            clear: 0.0,
            rims: vec![],
        };
        if paints.add(i, look.paint, &mut mat, &look.main_texture, side) {
            mat.picture = picture(look.main_texture, false, side);
        }
        if let Some(eye) = look.eye {
            // Drawn by its shader alone, unlit: its picture is painted below.
            (mat.picture, mat.normal_picture, mat.emission_picture, mat.emission) = (None, None, None, [0.; 3]);
            (mat.color, mat.shading) = ([1.; 4], Shading::Unlit);
            mat.rims.clear();
            mat.alpha = if eye.see_through() { Alpha::Blend } else { Alpha::Opaque };
            eyes.push((i, eye));
        } else if let Some(surface) = look.surface {
            dark.extend(Some((i, look.instead)).filter(|d| !d.1.is_empty()));
            surface.assign(&mut mat, &mut surfaces);
            maybe.extend(look.crisp.map(|crisp| soft::Maybe { material: i, crisp, least: look.least }));
        }
        c.materials.push(mat);
    }
    paints.0.iter_mut().for_each(|j| j.0.small(largest));
    if !overlays.is_empty() {
        for (i, m) in c.meshes.iter_mut().enumerate() {
            let all = m.submeshes.len();
            m.submeshes.retain(|s| !overlays.contains(&s.material));
            // (What is left of it is not what was read of it.)
            if let Some(one) = parts.meshes.as_mut().and_then(|p| p.each.get_mut(i)).filter(|_| m.submeshes.len() != all) {
                one.key = None;
            }
        }
        let mut indices = vec![];
        c.meshes.retain(|m| {
            let keep = !m.submeshes.is_empty();
            indices.push(keep);
            keep
        });
        parts.keep_only(&indices);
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
    // What is still as it was kept, and what has to be read for the rest.
    let t = takes("    parts kept before");
    let before = parts.take();
    let paths = |guids: &mut dyn Iterator<Item = &str>| -> Vec<_> { guids.map(|g| loader.assets.path(g)).collect() };
    let mut used: Vec<PathBuf> = vec![];
    let mut keyed = |what: &str, files: Vec<Option<PathBuf>>| {
        let key = key(what, &files);
        used.extend(files.into_iter().flatten());
        key
    };
    let mut files = files::Files::default();
    let plain: Vec<_> = jobs.iter().enumerate().map(|(i, (guid, linear, side))| {
        let key = keyed(&format!("{linear} {side}"), paths(&mut std::iter::once(guid.as_str())));
        let kept = before.get(key);
        if kept.is_none() {
            files.plain(i, guid, *linear, *side);
        }
        (key, kept)
    }).collect();
    let painted: Vec<_> = paints.0.iter().map(|(job, _)| {
        let key = keyed(&format!("{job:?}"), paths(&mut job.files().into_iter().map(|f| f.0)));
        let kept = before.get(key);
        if kept.is_none() {
            job.files().into_iter().for_each(|(guid, frame, side)| files.layer(guid, frame, side));
        }
        (key, kept)
    }).collect();
    let mapped: Vec<_> = surfaces.iter().map(|job| {
        let key = keyed(&format!("{job:?}"), paths(&mut job.files().map(String::as_str)));
        let kept = before.get(key);
        if kept.is_none() {
            job.files().for_each(|guid| files.map(guid));
        }
        (key, kept)
    }).collect();
    loader.files.extend(used);
    let t = after(t, "    pictures decoded, painted and written");
    let order = shop::Order {
        files: if quickly {
            let Some(files) = files.small(loader) else { return Ok(false) };
            files
        } else {
            files.whole(loader, &looks.ahead)
        },
        plain: jobs.len(),
        paints: paints.0.iter().zip(&painted).map(|(job, (_, kept))| kept.is_none().then_some(&job.0)).collect(),
        maps: surfaces.iter().zip(&mapped).map(|(job, (_, kept))| kept.is_none().then_some(job)).collect(),
        eyes: eyes.iter().map(|(at, eye)| (*at, eye)).collect(),
        meshes: &c.meshes,
    };
    let Some(shop::Done { plain: mut read, paints: mut done_paints, maps: mut done_maps, eyes: mut done_eyes, lost, missing }) = (match whom {
        For::Good(Some(first)) => std::thread::scope(|s| {
            let made = s.spawn(|| shop::make(&order, limits));
            quick::show(c, loader, slots, looks, &parts.owners, first);
            made.join().unwrap_or_else(|e| std::panic::resume_unwind(e))
        }),
        // (Someone waits for the first look, and the whole one is made beside it.)
        For::Now => shop::make(&order, &Limits { background: false, ..limits.clone() }),
        For::Good(None) => shop::make(&order, limits),
    })?
    else {
        return Ok(false);
    };
    drop(order);
    loader.missing.extend(missing);
    let _t = after(t, "    put together");
    let mut keep = |key: Option<u64>, made: [Option<Picture>; 2], color: Option<[f32; 4]>, emission: [f32; 3]| {
        let pictures = made.map(|p| {
            p.map(|p| {
                c.pictures.push(p);
                c.pictures.len() - 1
            })
        });
        // (A thing whose files are not all there is made again: they may come.)
        parts.made.extend(key.map(|key| Part { key, pictures, color: color.map(|c| c.map(f32::to_bits)), emission: emission.map(f32::to_bits) }));
        pictures
    };
    let mut remap = vec![];
    for (i, (key, kept)) in plain.into_iter().enumerate() {
        let made = match kept {
            Some((_, [Some(p), _])) => Ok(p),
            _ => read[i].take().unwrap_or_else(|| Err("missing picture".into())),
        };
        match made {
            Ok(p) => remap.push(keep(key, [Some(p), None], None, [0.; 3])[0]),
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
    for (i, (key, kept)) in painted.into_iter().enumerate() {
        let d = match kept {
            Some((part, [base, glow])) => paint::Done { base, glow, color: part.color.map(|c| c.map(f32::from_bits)), emission: part.emission.map(f32::from_bits) },
            None => done_paints[i].take().context("an avatar material was not painted")?,
        };
        // (One of its files could not be read: it is tried again the next time.)
        let whole = paints.0[i].0.files().iter().all(|f| !lost.contains(f.0));
        let [base, glow] = keep(key.filter(|_| whole), [d.base, d.glow], d.color, d.emission);
        for &(i, rim) in &paints.0[i].1 {
            let m = &mut c.materials[i];
            if let Some(rim) = rim {
                let Some(rim) = m.rims.get_mut(rim) else { continue };
                let tint = d.color.unwrap_or([1.; 4]);
                (0..3).for_each(|k| rim.color[k] *= scene::material::srgb_to_linear(tint[k]));
                rim.color[3] *= if whole { tint[3] } else { 0. };
                rim.picture = base;
                continue;
            }
            if let Some(color) = d.color {
                (m.color, m.picture) = (color, base);
            }
            (m.emission, m.emission_picture) = (d.emission, glow);
        }
    }
    for (i, (at, _)) in eyes.iter().enumerate() {
        let (picture, tiling, offset) = done_eyes[i].take().context("an avatar eye was not painted")?;
        let [picture, _] = keep(None, [Some(picture), None], None, [0.; 3]);
        let m = &mut c.materials[*at];
        (m.picture, m.tiling, m.offset) = (picture, tiling, offset);
    }
    let mut remap = vec![];
    for (i, (key, kept)) in mapped.into_iter().enumerate() {
        let made = match kept {
            Some((_, [Some(p), _])) => Ok(p),
            _ => done_maps[i].take().context("missing surface map").and_then(|r| r),
        };
        match made {
            Ok(p) => remap.push(keep(key, [Some(p), None], None, [0.; 3])[0]),
            Err(e) => {
                loader.missing.push(format!("Surface map: {e}"));
                remap.push(None);
            }
        }
    }
    for m in &mut c.materials {
        if let Some(i) = m.surface_picture {
            m.surface_picture = remap[i];
            if m.surface_picture.is_none() {
                m.metallic = 0.;
                m.smoothness = 0.;
            }
        }
    }
    for m in &mut c.materials {
        // (A ball and what it is laid as go together.)
        let there = |i: usize| m.rims.get(i).is_some_and(|r| r.color[3] > 0.004);
        let ball = |i: usize| m.rims.get(i).is_some_and(|r| r.blend == RimBlend::Ball);
        let stay: Vec<bool> = (0..m.rims.len()).map(|i| there(i) && (!ball(i) || there(i + 1)) && (i == 0 || !ball(i - 1) || there(i - 1))).collect();
        let mut stay = stay.into_iter();
        m.rims.retain(|_| stay.next() == Some(true));
    }
    let mut seen = dark::Seen::new();
    // (Not of the small ones: what they are shown for is soon over.)
    if !quickly {
        dark::settle(c, dark, loader, &mut seen)?;
    }
    soft::settle(c, maybe, limits, &mut seen)?;
    limits.check("finishing the avatar's pictures")?;
    Ok(true)
}
