//! Draw the avatars of Unity projects as Home has them, each beside its own thumbnail: to find what is read wrong. With what the
//! game says of each, by the file it wrote last, where ORBITERS_SURVEY_GAME is VRChat's folder of them (LocalAvatarData; read, never
//! written: an example does not look for it by itself). ORBITERS_SURVEY_MENU: so many of its own menu's switches, each pressed alone
//! (ORBITERS_SURVEY_NOT: without those with one of these words in their name). ORBITERS_SURVEY_ON: parts that are off to switch on, by name, with a comma between.
//! character_survey <out folder> <part> <of parts> <seconds> <project>...
//! Reads the projects and writes nothing there. Set ORBITERS_PREVIEW_CACHE to a scratch folder.
#[allow(dead_code)]
#[path = "character_proof.rs"]
mod proof;
use orbiters_character::{self as oc, light::Light, stage::*};
use orbiters_projects::{avatars, character};
use std::{collections::HashSet, path::PathBuf, sync::Arc, time::Instant};

/// What the pieces of a mesh hang from: a joint, the body part it goes with, and the nearest one where it rests (with how far).
fn joints(c: &oc::format::Character) -> String {
    let s = &c.skeleton;
    let chain = |b: usize| std::iter::successors(Some(b), |&i| s.parent(i)).skip(1).map(|i| s.names[i].as_str()).collect::<Vec<_>>().join(" < ");
    let mut out = String::new();
    for &(h, i) in &c.humanoid {
        out += &format!("#\t{h:?}\t{}\t{:?}\t\t\t{}\n", s.names[i], s.world_pos(i), chain(i));
    }
    for m in &c.meshes {
        // (How large it is as it stands there: what is larger than the body hides it.)
        let (mut low, mut high) = (oc::glam::Vec3::INFINITY, oc::glam::Vec3::NEG_INFINITY);
        for (p, j) in m.positions.iter().zip(&m.joints) {
            let j = j[0] as usize;
            let at = (s.world[m.skin_bones[j]] * m.bind_poses[j]).transform_point3(*p);
            (low, high) = (low.min(at), high.max(at));
        }
        out += &format!("=\t{}\t{low:.2?}\t{high:.2?}\n", m.name);
        for x in m.shapes.iter().filter(|x| x.weight != 0.0) {
            let far = x.offsets.iter().map(|o| o.1.length()).fold(0.0, f32::max);
            out += &format!("~\t{}\t{}\t{}\t{far:.3}\n", m.name, x.name, x.weight);
        }
        let mut held = vec![0f32; m.skin_bones.len()];
        for (j, w) in m.joints.iter().flatten().zip(m.weights.iter().flatten()) {
            held[*j as usize] += w / m.positions.len().max(1) as f32;
        }
        for (j, &b) in m.skin_bones.iter().enumerate().filter(|(j, _)| held[*j] > 0.) {
            let body = |i: usize| c.humanoid.iter().find(|h| h.1 == i).map(|h| h.0);
            let mut at = Some(b);
            while let Some(i) = at.filter(|&i| body(i).is_none()) {
                at = s.parent(i);
            }
            let near = c.humanoid.iter().map(|h| (h.0, s.world_pos(h.1).distance(s.world_pos(b)))).min_by(|a, b| a.1.total_cmp(&b.1));
            out += &format!("{}\t{}\t{:?}\t{:?}\t{:.3}\t{j}\t{}\n", m.name, s.names[b], at.and_then(body), near, held[j], chain(b));
        }
    }
    out
}

/// The avatar as it is, then with each of its switches pressed alone: from ahead, in rows of eight. And which was which.
fn pressed(g: &proof::Gpu, pipes: &Arc<Pipes>, s: &character::Source, n: usize) -> anyhow::Result<(image::RgbaImage, Vec<String>)> {
    const ROW: u32 = 8;
    let limits = || character::Limits::new(std::time::Duration::from_secs(300));
    let not = std::env::var("ORBITERS_SURVEY_NOT").unwrap_or_default().to_lowercase();
    let menu = character::menu(s, &Default::default(), &limits())?;
    let may = |c: &&character::Control| {
        let name = c.path.join("/").to_lowercase();
        c.reads != character::Reads::Not && c.reads != character::Reads::Unseen && !not.split(',').any(|w| !w.is_empty() && name.contains(w))
    };
    let all: Vec<_> = menu.controls.iter().filter(may).take(n).collect();
    // (The shapes that do something and can be set, and how much of each it has.)
    let shapes = |w: &character::Wearing| character::shapes(s, w, &limits()).map(|all| all.list.into_iter().map(|x| ((x.part, x.name), x.own)).collect::<std::collections::BTreeMap<_, _>>());
    let as_is = shapes(&Default::default())?;
    if let Ok(named) = std::env::var("ORBITERS_SURVEY_SHAPE") {
        println!("{:?}", as_is.iter().filter(|(n, _)| n.1.contains(&named)).collect::<Vec<_>>());
    }
    let mut list = vec![format!("as it is; {} shapes", as_is.len())];
    let mut sheet = image::RgbaImage::from_pixel(240 * ROW, 440 * (all.len() as u32 + 1).div_ceil(ROW), image::Rgba([46, 46, 49, 255]));
    for k in 0..=all.len() {
        let mut wearing = character::Wearing::default();
        if let Some(c) = k.checked_sub(1).map(|k| all[k]) {
            let is_on = c.now == c.value;
            wearing.set.extend(if is_on { &c.brings.off } else { &c.brings.on }.iter().map(|b| (b.param.clone(), b.to)));
            wearing.set.insert(c.param.clone(), if is_on || c.kind == character::Kind::Slider && c.now > 0.5 { 0. } else { c.value });
            list.push(format!("{k} {:?} {:?} now {} {:?} {}", c.reads, c.kind, c.now, c.shows, c.path.join(" / ")));
        }
        if k > 0 {
            let then = shapes(&wearing)?;
            let other: Vec<_> = then.iter().filter(|(n, v)| as_is.get(n).is_none_or(|was| (was - **v).abs() > 1e-3)).map(|(n, v)| format!("{} {:?} -> {v}", n.1, as_is.get(n))).collect();
            if let Some(line) = list.last_mut() {
                *line += &format!(" | {other:?}");
            }
        }
        let l = character::load_as(s, &wearing, &limits())?;
        let (mut st, mut p) = Stage::new(&g.d, &g.q, pipes.clone(), &l.character, &|| false)?.ok_or_else(|| anyhow::anyhow!("no stage"))?;
        p.play(oc::acts::act("nose-boop").unwrap());
        p.seek(0.);
        p.frame = oc::frame::Frame::new(&p.ctx);
        p.shaped = p.rig.apply(&mut p.skel, &p.frame);
        let mut page = image::RgbaImage::from_pixel(240, 440, image::Rgba([46, 46, 49, 255]));
        let mut e = g.d.create_command_encoder(&Default::default());
        if let Some(area) = st.draw(&g.d, &g.q, &mut e, &p, &Light::default(), &Shot { page: [240., 440.], x: 120., floor: 425., tall: 395. }) {
            g.q.submit([e.finish()]);
            proof::over(&mut page, &proof::read(g, st.picture_texture().unwrap()), area);
        }
        image::imageops::replace(&mut sheet, &page, i64::from(k as u32 % ROW * 240), i64::from(k as u32 / ROW * 440));
    }
    Ok((sheet, list))
}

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
    // (ORBITERS_SURVEY_ONLY: those numbers alone.)
    let only: Option<Vec<usize>> = std::env::var("ORBITERS_SURVEY_ONLY").ok().map(|o| o.split(',').filter_map(|i| i.parse().ok()).collect());
    for (i, s) in all.iter().enumerate().filter(|(i, _)| i % of == part && only.as_ref().is_none_or(|o| o.contains(i))) {
        if begun.elapsed().as_secs() > seconds {
            println!("{i} not reached");
            continue;
        }
        let start = Instant::now();
        let mut wearing = character::Wearing::at(std::env::var_os("ORBITERS_SURVEY_GAME").map(PathBuf::from), &s.avatar_id, None, Default::default());
        let mut loaded = character::load_as(s, &wearing, &character::Limits::new(std::time::Duration::from_secs(300)));
        if let (Ok(l), Ok(on)) = (&loaded, std::env::var("ORBITERS_SURVEY_ON")) {
            wearing.on = l.parts.iter().filter(|p| !p.worn && on.split(',').any(|n| n == p.name)).map(|p| p.key.clone()).collect();
            let again = Instant::now();
            if !wearing.on.is_empty() {
                loaded = character::load_as(s, &wearing, &character::Limits::new(std::time::Duration::from_secs(300)));
                println!("{i} with {} more in {:?}", wearing.on.len(), again.elapsed());
            }
        }
        if let Some(n) = std::env::var("ORBITERS_SURVEY_MENU").ok().and_then(|n| n.parse().ok()) {
            match pressed(&g, &pipes, s, n) {
                Ok((sheet, list)) => {
                    sheet.save(PathBuf::from(out).join(format!("{i:03}-menu.png")))?;
                    std::fs::write(PathBuf::from(out).join(format!("{i:03}-menu.txt")), list.join("\n"))?;
                    println!("{i} menu: {} pictures in {:?}", list.len(), start.elapsed());
                }
                Err(e) => println!("{i} no menu: {e:#}"),
            }
            continue;
        }
        let mut hidden = vec![];
        let c = match loaded {
            Ok(mut l) => {
                let game: Vec<bool> = l.parts.iter().map(|p| p.worn).collect();
                l.character.start_off(&mut l.parts);
                let is = |(p, game): (&character::Part, bool)| format!("{}\t{:?}\t{}", if p.worn { "on" } else if game { "starts off" } else { "off" }, p.is, p.key);
                std::fs::write(PathBuf::from(out).join(format!("{i:03}-parts.txt")), l.parts.iter().zip(game).map(is).collect::<Vec<_>>().join("\n"))?;
                hidden = vec![false; l.character.meshes.len()];
                l.parts.iter().filter(|p| !p.worn && !wearing.on.contains(&p.key)).filter_map(character::Part::mesh).for_each(|m| hidden[m] = true);
                l.character
            }
            Err(e) => {
                println!("{i} not read: {e:#}");
                continue;
            }
        };
        let took = start.elapsed();
        std::fs::write(PathBuf::from(out).join(format!("{i:03}-joints.txt")), joints(&c))?;
        let (mut st, mut p) = Stage::new(&g.d, &g.q, pipes.clone(), &c, &|| false)?.unwrap();
        st.hidden = hidden;
        let mut sheet = image::RgbaImage::from_pixel(1840, 560, image::Rgba([46, 46, 49, 255]));
        let shots = [
            ("nose-boop", None, 500., 540., 300),
            ("nose-boop", None, 1900., 1930., 320),
            ("headphones-on", Some(6.0), 1900., 1930., 320),
            ("window-seat", Some(8.0), 500., 470., 300),
            ("stroll-in", Some(1.6), 500., 540., 300),
        ];
        for (k, (act, t, tall, floor, w)) in shots.into_iter().enumerate() {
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
            image::imageops::replace(&mut sheet, &page, [0, 300, 620, 1240, 1540][k], 0);
        }
        // ORBITERS_SURVEY_SEAT: how it sits, from ahead, three quarters and its two sides, without the card.
        if std::env::var_os("ORBITERS_SURVEY_SEAT").is_some() {
            sheet = image::RgbaImage::from_pixel(2208, 560, image::Rgba([46, 46, 49, 255]));
            p.play(oc::acts::act("window-seat").unwrap());
            for (k, turn) in [0.0, -42.0, 42.0, 90.0, -90.0, 0.0].into_iter().enumerate() {
                p.seek(8.0);
                p.frame.root.yaw = turn;
                p.frame.props.clear();
                p.shaped = p.rig.apply(&mut p.skel, &p.frame);
                // (The last one nearer: the legs.)
                let near = k == 5;
                let shot = Shot { page: [360., 560.], x: 180., floor: if near { 900. } else { 500. }, tall: if near { 1250. } else { 560. } };
                let mut page = image::RgbaImage::from_pixel(360, 560, image::Rgba([46, 46, 49, 255]));
                let mut e = g.d.create_command_encoder(&Default::default());
                if let Some(area) = st.draw(&g.d, &g.q, &mut e, &p, &Light::default(), &shot) {
                    g.q.submit([e.finish()]);
                    proof::over(&mut page, &proof::read(&g, st.picture_texture().unwrap()), area);
                }
                image::imageops::replace(&mut sheet, &page, k as i64 * 368, 0);
            }
            println!("{i} sits {:.3?}", p.ctx.lap());
        }
        if let Some(t) = avatars::local_thumbnail(&c.avatar_id).and_then(|p| image::open(p).ok()) {
            image::imageops::replace(&mut sheet, &t.thumbnail(300, 300).to_rgba8(), 940, 0);
        }
        image::DynamicImage::ImageRgba8(sheet).to_rgb8().save(PathBuf::from(out).join(format!("{i:03}.jpg")))?;
        println!("{i} read in {took:?}: {} pictures; {}", c.pictures.len(), c.left_out.join(" | "));
    }
    Ok(())
}
