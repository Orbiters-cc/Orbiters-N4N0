use super::*;
use crate::preview;
use cache::{key, Part};

/// How the materials look, read before the meshes are, and their pictures on the way.
pub(super) struct Looks {
    read: Vec<(prefab::MatSource, Option<Result<scene::material::Look>>)>,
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
            read.push((slot.clone(), Some(look)));
        }
        Ok(Self { read, shaders, ahead: files::Ahead::new(files, loader.limits) })
    }

    /// One that is still wanted after this.
    fn seen(&self, slot: &prefab::MatSource) -> Result<scene::material::Look> {
        let look = self.read.iter().find(|(s, _)| s == slot).and_then(|(_, look)| look.as_ref()?.as_ref().ok());
        look.cloned().context("a material that is not read yet")
    }

    fn take(&mut self, loader: &mut Loader, slot: &prefab::MatSource) -> Result<scene::material::Look> {
        match self.read.iter_mut().find(|(s, _)| s == slot).and_then(|(_, look)| look.take()) {
            Some(look) => look,
            None => build::resolve_material(loader, slot, &mut self.shaders),
        }
    }
}

/// `quickly`: of Unity's small pictures alone ([`quick`]); says whether they were all there.
pub(super) fn read(c: &mut Character, loader: &mut Loader, slots: &[prefab::MatSource], looks: &mut Looks, parts: &mut cache::Parts, quickly: bool) -> Result<bool> {
    let largest = if quickly { quick::SIDE } else { u32::MAX };
    let mut surfaces = vec![];
    let mut paints = paint::Jobs::default();
    let mut eyes = vec![];
    let mut overlays = std::collections::HashSet::new();
    let mut jobs: Vec<(String, bool, u32)> = vec![];
    let principal = c.meshes.iter().max_by_key(|m| m.positions.len()).and_then(|m| m.submeshes.iter().max_by_key(|s| s.count)).map(|s| s.material);
    for (i, slot) in slots.iter().enumerate() {
        loader.limits.check("reading avatar materials")?;
        let look = match if quickly { looks.seen(slot) } else { looks.take(loader, slot) } {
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
    paints.0.iter_mut().for_each(|j| j.0.small(largest));
    if !overlays.is_empty() {
        // (What is left of the meshes is not what was read of them.)
        parts.meshes = None;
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
    let t = after(t, "    pictures decoded and written");
    let files::Read { plain: mut read, layers, maps, lost } = if quickly {
        let Some(read) = files.read_small(loader)? else { return Ok(false) };
        read
    } else {
        files.read(loader, &looks.ahead)?
    };

    let t = after(t, "    painted, eyes and surfaces");
    enum Work<'a> {
        Paint(&'a paint::Job),
        Eye(usize, &'a eyes::Eye),
        Map(&'a surface::Surface),
    }
    enum Done {
        Paint(paint::Done),
        Eye((Picture, [f32; 2], [f32; 2])),
        Map(Picture),
    }
    let mut work: Vec<(u32, usize, Work)> = vec![];
    work.extend(paints.0.iter().enumerate().filter(|(i, _)| painted[*i].1.is_none()).map(|(i, j)| (j.0.weight(), i, Work::Paint(&j.0))));
    work.extend(eyes.iter().enumerate().map(|(i, (at, eye))| (512, i, Work::Eye(*at, eye))));
    work.extend(surfaces.iter().enumerate().filter(|(i, _)| mapped[*i].1.is_none()).map(|(i, j)| (1024, i, Work::Map(j))));
    work.sort_by_key(|w| std::cmp::Reverse(w.0));
    let meshes = &c.meshes;
    let done = build::in_parallel(&work, limits, |(_, _, work)| -> Result<Done> {
        limits.check("painting avatar materials")?;
        Ok(match work {
            Work::Paint(job) => Done::Paint(job.run(&layers, limits)?),
            Work::Eye(i, eye) => {
                let uvs = meshes.iter().flat_map(|m| {
                    let of = m.submeshes.iter().filter(|s| s.material == *i);
                    of.flat_map(|s| &m.indices[s.first as usize..(s.first + s.count) as usize]).map(|&v| m.uvs[v as usize])
                });
                Done::Eye(eye.paint(uvs, limits)?)
            }
            Work::Map(job) => Done::Map(job.paint(&maps)?),
        })
    });
    let (mut done_paints, mut done_eyes, mut done_maps) = (HashMap::new(), HashMap::new(), HashMap::new());
    for ((_, i, work), done) in work.iter().zip(done) {
        match (work, done) {
            (Work::Map(_), Ok(Done::Map(p))) => drop(done_maps.insert(*i, Ok(p))),
            (Work::Map(_), Err(e)) => drop(done_maps.insert(*i, Err(e))),
            (_, Ok(Done::Paint(d))) => drop(done_paints.insert(*i, d)),
            (_, Ok(Done::Eye(d))) => drop(done_eyes.insert(*i, d)),
            (_, Err(e)) => return Err(e),
            (_, Ok(Done::Map(_))) => {}
        }
    }
    drop((work, maps));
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
            _ => read.remove(&i).unwrap_or_else(|| Err("missing picture".into())),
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
            None => done_paints.remove(&i).context("an avatar material was not painted")?,
        };
        // (One of its files could not be read: it is tried again the next time.)
        let whole = paints.0[i].0.files().iter().all(|f| !lost.contains(f.0));
        let [base, glow] = keep(key.filter(|_| whole), [d.base, d.glow], d.color, d.emission);
        for &i in &paints.0[i].1 {
            let m = &mut c.materials[i];
            if let Some(color) = d.color {
                (m.color, m.picture) = (color, base);
            }
            (m.emission, m.emission_picture) = (d.emission, glow);
        }
    }
    for (i, (at, _)) in eyes.iter().enumerate() {
        let (picture, tiling, offset) = done_eyes.remove(&i).context("an avatar eye was not painted")?;
        let [picture, _] = keep(None, [Some(picture), None], None, [0.; 3]);
        let m = &mut c.materials[*at];
        (m.picture, m.tiling, m.offset) = (picture, tiling, offset);
    }
    let mut remap = vec![];
    for (i, (key, kept)) in mapped.into_iter().enumerate() {
        let made = match kept {
            Some((_, [Some(p), _])) => Ok(p),
            _ => done_maps.remove(&i).context("missing surface map").and_then(|r| r),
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
    limits.check("finishing the avatar's pictures")?;
    Ok(true)
}
