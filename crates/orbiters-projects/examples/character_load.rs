//! How long an avatar takes from a project to its first picture, step by step.
//! character_load <Source JSON file> <cold|other|saved|updated|kept> <times> [new|same] [folder]
//! cold: nothing of the project is kept. other: another avatar of a project known. saved: its scene was saved since it was kept (as
//! what is kept says: the project is never touched). updated: another version of the program kept it. kept: it is as it was read. new: the pipelines are made
//! anew each time, as for a window that opens. The folder gets the avatar as it was read and its first picture, to compare.
//! Set ORBITERS_PREVIEW_CACHE to a scratch folder: what is in it goes.
#[allow(dead_code)]
#[path = "character_proof.rs"]
mod proof;
use orbiters_character::{clock, extras::{Extras, Ready}, light::Light, stage::*};
use orbiters_projects::character;
use std::{collections::BTreeMap, path::PathBuf, sync::Arc, time::Instant};

/// Has the kept file say that its scene was another one, or that another version made it.
fn older(dir: &std::path::Path, source: &character::Source, updated: bool) -> anyhow::Result<()> {
    for e in std::fs::read_dir(dir)?.flatten() {
        let all = std::fs::read(e.path())?;
        let n = u32::from_le_bytes(all[..4].try_into()?) as usize;
        let mut head: serde_json::Value = serde_json::from_slice(&all[4..4 + n])?;
        if updated {
            head["reader"] = 15.into();
        }
        for f in head["files"].as_array_mut().unwrap().iter_mut().filter(|_| !updated) {
            if f[0].as_str().is_some_and(|p| std::path::Path::new(p) == source.scene_or_prefab) {
                f[1][0] = 1.into();
            }
        }
        let head = serde_json::to_vec(&head)?;
        let new = [&(head.len() as u32).to_le_bytes()[..], &head, &all[4 + n..]].concat();
        std::fs::write(e.path(), new)?;
    }
    Ok(())
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [source, how, times, rest @ ..] = args.as_slice() else { return Ok(()) };
    let source: character::Source = serde_json::from_slice(&std::fs::read(source)?)?;
    let kept = PathBuf::from(std::env::var("ORBITERS_PREVIEW_CACHE")?);
    let (new, out) = (rest.first().is_some_and(|x| x == "new"), rest.get(1).map(PathBuf::from));
    #[cfg(windows)]
    wgpu::hal::dx12::keep_compiled_shaders(kept.join("compiled"));
    let mut g = proof::gpu();
    let mut pipes = Arc::new(Pipes::new(&g.d));
    let act = orbiters_character::acts::act("headphones-on").unwrap();
    let mut all: BTreeMap<&str, (usize, usize, Vec<f64>)> = BTreeMap::new();
    let (mut last, mut order) = (None, 0);
    // (The first one warms the disk, the program and the graphics card.)
    for time in 0..=times.parse::<usize>()? {
        for part in ["projects", "characters"].iter().filter(|_| kept.join("characters").exists()) {
            match how.as_str() {
                "cold" => drop(std::fs::remove_dir_all(kept.join(part))),
                "other" if *part == "characters" => drop(std::fs::remove_dir_all(kept.join(part))),
                "saved" if *part == "characters" => older(&kept.join("characters/files"), &source, false)?,
                "updated" if *part == "characters" => older(&kept.join("characters/files"), &source, true)?,
                _ => {}
            }
        }
        if how == "cold" {
            for e in std::fs::read_dir(&kept)?.flatten().filter(|e| e.file_name() != "compiled" && e.path().is_dir()) {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
        if new {
            g = proof::gpu();
            pipes = Arc::new(Pipes::new(&g.d));
        }
        clock::begin();
        let began = Instant::now();
        let mut steps = vec![];
        let draw = |stage: &mut Stage, player: &orbiters_character::player::Player| {
            let mut e = g.d.create_command_encoder(&Default::default());
            let shot = Shot { page: [1000., 1080.], x: 500., floor: 1040., tall: 1000. };
            stage.draw(&g.d, &g.q, &mut e, player, &Light::default(), &shot);
            g.q.submit([e.finish()]);
            let _ = g.d.poll(wgpu::PollType::wait_indefinitely());
        };
        // What is there sooner is shown while the rest is read, as on Home.
        let (tx, rx) = std::sync::mpsc::channel::<(Arc<orbiters_character::format::Character>, character::Sooner)>();
        let rx = std::sync::Mutex::new(rx);
        let (loaded, quick) = std::thread::scope(|s| {
            let quick = s.spawn(|| {
                let (c, what) = rx.lock().unwrap().recv().ok()?;
                let read = began.elapsed();
                let (mut stage, mut player) = Stage::new(&g.d, &g.q, pipes.clone(), &c, &|| false).ok()??;
                pipes.ready_for(&g.d, act);
                player.play_ready(act, Ready::new(act, &Extras::default()));
                player.seek(1.0);
                draw(&mut stage, &player);
                Some((stage, player, read, began.elapsed(), what))
            });
            let loaded = character::load_first(&source, &Default::default(), &Default::default(), &mut |c, _, what| drop(tx.send((c, what))));
            drop(tx);
            (loaded, quick.join().ok().flatten())
        });
        let loaded = loaded?;
        let (c, keep) = (loaded.character, loaded.keep);
        steps.push(("1 read", began.elapsed()));
        let mut quick = quick.map(|(stage, player, read, drawn, what)| {
            steps.push(("0 first look: read", read));
            steps.push(("0 FIRST LOOK", drawn));
            let small = out.as_ref().map(|_| proof::read(&g, stage.picture_texture().unwrap()));
            (stage, player, small, what)
        });
        if let Some((stage, player, ..)) = quick.as_mut().filter(|q| q.3 == character::Sooner::Small) {
            let at = Instant::now();
            stage.wear(Clothes::new(&g.d, &g.q, &pipes, &c, &|| false).unwrap());
            steps.push(("2 whole pictures worn", at.elapsed()));
            draw(stage, player);
        }
        let at = Instant::now();
        let (mut stage, mut player) = Stage::new(&g.d, &g.q, pipes.clone(), &c, &|| false)?.unwrap();
        steps.push(("3 stage", at.elapsed()));
        let at = Instant::now();
        pipes.ready_for(&g.d, act);
        steps.push(("4 pipelines of the animation", at.elapsed()));
        let at = Instant::now();
        player.play_ready(act, Ready::new(act, &Extras::default()));
        steps.push(("5 animation", at.elapsed()));
        let at = Instant::now();
        player.seek(1.0);
        let mut e = g.d.create_command_encoder(&Default::default());
        let shot = Shot { page: [1000., 1080.], x: 500., floor: 1040., tall: 1000. };
        stage.draw(&g.d, &g.q, &mut e, &player, &Light::default(), &shot);
        let commands = e.finish();
        steps.push(("6 first picture: told", at.elapsed()));
        let at = Instant::now();
        g.q.submit([commands]);
        steps.push(("6 first picture: sent", at.elapsed()));
        let at = Instant::now();
        g.d.poll(wgpu::PollType::wait_indefinitely())?;
        steps.push(("6 first picture: drawn", at.elapsed()));
        steps.push(("7 ALL", began.elapsed()));
        if let Some(keep) = keep {
            let at = Instant::now();
            keep.write()?;
            steps.push(("8 kept, after it is shown", at.elapsed()));
        }
        // Each step of the last time by itself, on a line: when it began and was over, in milliseconds.
        if std::env::var_os("ORBITERS_LOAD_LINE").is_some() && time.to_string() == *times {
            let seen = clock::seen();
            let born = seen.iter().map(|s| s.1 - s.2).min().unwrap_or(at);
            let mut lines: Vec<_> = seen.iter().map(|s| ((s.1 - s.2 - born).as_secs_f64() * 1e3, (s.1 - born).as_secs_f64() * 1e3, s.0)).collect();
            lines.sort_by(|a, b| a.0.total_cmp(&b.0));
            lines.iter().for_each(|(from, to, what)| eprintln!("{from:8.1} {to:8.1} {what}"));
        }
        if time > 0 {
            let mut sums: BTreeMap<&str, (usize, f64)> = BTreeMap::new();
            for (what, took) in steps.iter().copied().chain(clock::seen().iter().map(|s| (s.0, s.2))) {
                let s = sums.entry(what).or_default();
                (s.0, s.1) = (s.0 + 1, s.1 + took.as_secs_f64() * 1e3);
            }
            for (what, _) in clock::seen().iter().map(|s| (s.0, ())).chain(steps.iter().map(|s| (s.0, ()))) {
                order += 1;
                let (count, ms) = sums.remove(what).unwrap_or_default();
                if count > 0 {
                    let a = all.entry(what).or_insert((order, count, vec![]));
                    a.2.push(ms);
                }
            }
        }
        last = Some((c, stage, quick));
    }
    let mut all: Vec<_> = all.into_iter().collect();
    all.sort_by_key(|a| a.1 .0);
    println!("{how} {}", if new { "new pipelines" } else { "same pipelines" });
    for (what, (_, count, mut ms)) in all {
        ms.sort_by(f64::total_cmp);
        println!("{what:<40}{count:>5} {:>9.1} {:>9.1} {:>9.1}", ms[0], ms[ms.len() / 2], ms[ms.len() - 1]);
    }
    if let (Some(out), Some((c, stage, quick))) = (out, last) {
        std::fs::create_dir_all(&out)?;
        if let Some((worn, _, small, _)) = quick {
            small.unwrap().save(out.join("quick.png"))?;
            proof::read(&g, worn.picture_texture().unwrap()).save(out.join("worn.png"))?;
        }
        std::fs::write(out.join("read.character"), c.write()?)?;
        std::fs::write(out.join("left-out.txt"), c.left_out.join("\n"))?;
        proof::read(&g, stage.picture_texture().unwrap()).save(out.join("first.png"))?;
    }
    Ok(())
}
