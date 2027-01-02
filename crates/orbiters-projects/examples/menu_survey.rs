//! How much of the menus of real avatars is understood: numbers alone, no name of anything. Reads the projects and writes nothing there.
//! Set ORBITERS_PREVIEW_CACHE to a scratch folder.
//! menu_survey <file with a project on each line> <seconds> [changes]
//! changes: each avatar is read as well, and again with some of its switches the other way: how long that takes.
use orbiters_projects::{avatars, character};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::{path::PathBuf, time::Instant};

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [list, seconds, more @ ..] = args.as_slice() else { return Ok(()) };
    let (begun, seconds) = (Instant::now(), seconds.parse::<u64>()?);
    let mut seen = HashSet::new();
    let mut all = vec![];
    for project in std::fs::read_to_string(list)?.lines().map(PathBuf::from) {
        for a in avatars::in_project(&project, &mut Default::default()) {
            if a.id.starts_with("avtr_") && seen.insert(a.id.clone()) {
                all.push(character::Source { scene_or_prefab: project.join(&a.scene), object: a.path, avatar_id: a.id, project: project.clone() });
            }
        }
    }
    all.sort_by(|a, b| a.avatar_id.cmp(&b.avatar_id));
    let (mut anew, mut as_kept, mut changed) = (vec![], vec![], vec![]);
    let (mut avatars, mut controls, mut why, mut times) = (BTreeMap::new(), HashMap::new(), BTreeMap::new(), vec![]);
    for (i, s) in all.iter().enumerate() {
        if begun.elapsed().as_secs() > seconds {
            println!("{} not reached", all.len() - i);
            break;
        }
        let t = Instant::now();
        let menu = match character::menu(s, &Default::default(), &character::Limits::new(std::time::Duration::from_secs(300))) {
            Ok(m) => m,
            Err(_) => {
                *avatars.entry("not read at all").or_insert(0) += 1;
                continue;
            }
        };
        let took = t.elapsed();
        times.push(took);
        let n = |r: character::Reads| menu.controls.iter().filter(|c| c.reads == r).count();
        let (whole, part, unseen, not) = (n(character::Reads::Whole), n(character::Reads::Part), n(character::Reads::Unseen), n(character::Reads::Not));
        println!("{i:03} {took:>6.0?} whole {whole} part {part} unseen {unseen} not {not}; layers {:?}; missing {}; {:?}", menu.layers, menu.missing, menu.why);
        let is = match (whole, part, not) {
            (0, 0, 0) => "nothing in the menu one would see",
            (_, 0, 0) => "fully",
            (0, 0, _) => "not",
            _ => "partly",
        };
        *avatars.entry(is).or_insert(0) += 1;
        if !more.is_empty() {
            let read = |w: &character::Wearing, times: &mut Vec<std::time::Duration>| {
                let t = Instant::now();
                let is = character::load_as(s, w, &character::Limits::new(std::time::Duration::from_secs(300))).is_ok();
                times.extend(is.then(|| t.elapsed()));
                is
            };
            // (Two of a kind at most: what each shows is what takes the time.)
            let whole = |f: fn(&character::Control) -> bool| menu.controls.iter().filter(move |c| c.reads == character::Reads::Whole && f(c)).take(2);
            if read(&Default::default(), &mut anew) && read(&Default::default(), &mut as_kept) {
                let objects = whole(|c| c.shows.objects > 0);
                let materials = whole(|c| c.shows.objects == 0 && (c.shows.materials > 0 || c.shows.numbers > 0));
                for c in objects.chain(materials) {
                    let mut w = character::Wearing::default();
                    w.set.insert(c.param.clone(), if c.now == c.value { 0. } else { c.value });
                    read(&w, &mut changed);
                }
            }
        }
        for c in &menu.controls {
            *controls.entry((c.reads, c.kind as u8)).or_insert(0) += 1;
        }
        for (w, n) in menu.why {
            *why.entry(w).or_insert(0) += n;
        }
    }
    times.sort();
    println!("{} avatars: {avatars:?}", all.len());
    println!("controls (0 switch, 1 button, 2 slider): {controls:?}");
    println!("not understood: {why:?}");
    println!("time: half under {:?}, all under {:?}", times.get(times.len() / 2), times.last());
    for (what, t) in [("read anew", &mut anew), ("as it was kept", &mut as_kept), ("one switch changed", &mut changed)] {
        t.sort();
        if let Some(last) = t.last() {
            println!("{what}: {} times, half under {:?}, 9 of 10 under {:?}, all under {last:?}", t.len(), t[t.len() / 2], t[t.len() * 9 / 10]);
        }
    }
    Ok(())
}
