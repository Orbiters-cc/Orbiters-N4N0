//! Draw the avatars of Unity projects as Home has them, each beside its own thumbnail: to find what is read wrong.
//! character_survey <out folder> <part> <of parts> <seconds> <project>...
//! Reads the projects and writes nothing there. Set ORBITERS_PREVIEW_CACHE to a scratch folder.
#[allow(dead_code)]
#[path = "character_proof.rs"]
mod proof;
use orbiters_character::{self as oc, light::Light, stage::*};
use orbiters_projects::{avatars, character};
use std::{collections::HashSet, path::PathBuf, sync::Arc, time::Instant};

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [out, part, of, seconds, projects @ ..] = args.as_slice() else { return Ok(()) };
    let (part, of, seconds): (usize, usize, u64) = (part.parse()?, of.parse()?, seconds.parse()?);
    let begun = Instant::now();
    let mut seen = HashSet::new();
    let mut all = vec![];
    for p in projects {
        let project = PathBuf::from(p);
        for a in avatars::in_project(&project, &mut Default::default()) {
            if a.id.starts_with("avtr_") && seen.insert(a.id.clone()) {
                all.push(character::Source { scene_or_prefab: project.join(&a.scene), object: a.path, avatar_id: a.id, project: project.clone() });
            }
        }
    }
    all.sort_by(|a, b| a.avatar_id.cmp(&b.avatar_id));
    // Which number is which avatar: beside the pictures, for whoever looks at them.
    let list: Vec<String> = all.iter().enumerate().map(|(i, s)| format!("{i:03} {} {} {}", s.avatar_id, s.scene_or_prefab.display(), s.object)).collect();
    std::fs::write(PathBuf::from(out).join("which.txt"), list.join("\n"))?;
    let g = proof::gpu();
    let pipes = Arc::new(Pipes::new(&g.d));
    for (i, s) in all.iter().enumerate().filter(|(i, _)| i % of == part) {
        if begun.elapsed().as_secs() > seconds {
            println!("{i} not reached");
            continue;
        }
        let start = Instant::now();
        let c = match character::load(s, &Default::default()) {
            Ok(c) => c,
            Err(e) => {
                println!("{i} not read: {e:#}");
                continue;
            }
        };
        let took = start.elapsed();
        let (mut st, mut p) = Stage::new(&g.d, &g.q, pipes.clone(), &c, &|| false)?.unwrap();
        let mut sheet = image::RgbaImage::from_pixel(1240, 560, image::Rgba([46, 46, 49, 255]));
        for (k, (act, t, tall, floor, w)) in
            [("nose-boop", None, 500., 540., 300), ("nose-boop", None, 1900., 1930., 320), ("headphones-on", Some(6.0), 1900., 1930., 320)].into_iter().enumerate()
        {
            p.play(oc::acts::act(act).unwrap());
            p.seek(t.unwrap_or(0.));
            if t.is_none() {
                p.frame = oc::frame::Frame::new(&p.ctx);
                p.shaped = p.rig.apply(&mut p.skel, &p.frame);
            }
            let shot = Shot { page: [w as f32, 560.], x: w as f32 * 0.5, floor, tall };
            let mut page = image::RgbaImage::from_pixel(w, 560, image::Rgba([46, 46, 49, 255]));
            let mut e = g.d.create_command_encoder(&Default::default());
            if let Some(area) = st.draw(&g.d, &g.q, &mut e, &p, &Light::default(), &shot) {
                g.q.submit([e.finish()]);
                proof::over(&mut page, &proof::read(&g, st.picture_texture().unwrap()), area);
            }
            image::imageops::replace(&mut sheet, &page, [0, 300, 620][k], 0);
        }
        if let Some(t) = avatars::local_thumbnail(&c.avatar_id).and_then(|p| image::open(p).ok()) {
            image::imageops::replace(&mut sheet, &t.thumbnail(300, 300).to_rgba8(), 940, 0);
        }
        image::DynamicImage::ImageRgba8(sheet).to_rgb8().save(PathBuf::from(out).join(format!("{i:03}.jpg")))?;
        println!("{i} read in {took:?}: {} pictures; {}", c.pictures.len(), c.left_out.join(" | "));
    }
    Ok(())
}
