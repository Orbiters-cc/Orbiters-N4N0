//! The avatar on the desktop, looked at where nobody sees it: `--film <script>` draws a made-up desktop, `--rehearse <script> --with
//! <windows>` is the real overlay on a desktop of its own with windows made for it,
//! `--pace <plans>` counts how smoothly it moves with nobody near. Never on the desktop somebody uses.
#[cfg(windows)]
mod film;
#[cfg(windows)]
mod icons;
#[cfg(windows)]
mod pace;
#[cfg(windows)]
mod rehearse;

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    use orbiters_buddy::windows::{How, Set, asker, run};
    use orbiters_buddy::{draw, world};
    use orbiters_buddy::windows::places::{Means, put_back};
    use std::sync::Arc;
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let num = |k: &str, or: f32| value(k).and_then(|v| v.parse().ok()).unwrap_or(or);
    let body = value("--body");
    // One of its toys as a new file, for `ORBITERS_SHOW_CHARACTER`; never over one that is there.
    if let Some(to) = value("--write-toy") {
        let bytes = character(body.as_deref())?.write()?;
        return Ok(std::io::Write::write_all(&mut std::fs::File::create_new(to)?, &bytes)?);
    }
    if let Some(script) = value("--film") {
        let card = draw::Card::new(draw::Card::instance(), None)?;
        let mut figure = draw::Figure::new(&card, &character(body.as_deref())?, &Default::default())?;
        let mut f = film::Film::new(&card, &mut figure, num("--hip", 110.0), num("--x", 760.0), &script);
        let view = value("--view").map(|v| {
            let n: Vec<f32> = v.split(',').map(|x| x.parse().expect("a number")).collect();
            world::r(n[0], n[1], n[2], n[3])
        });
        let cell = num("--cell", 300.0) as usize;
        film::sheet(&mut f, std::path::Path::new(&value("--out").unwrap_or("renders/film.png".into())), num("--from", 0.0), num("--every", 0.1), num("--n", 24.0) as usize, num("--columns", 8.0) as usize, (cell, cell * 11 / 10), view);
        return Ok(());
    }
    if let Some(plans) = value("--pace") {
        let c = character(body.as_deref())?;
        return plans.split(',').try_for_each(|what| pace::pace(&c, what, num("--hip", 92.0), num("--hz", 60.0)));
    }
    if let Some(w) = value("--windows") {
        rehearse::windows(&w);
        return Ok(());
    }
    let Some(script) = value("--rehearse") else { anyhow::bail!("--film <script> or --rehearse <script>") };
    let mut watch = rehearse::Rehearsal::begin(&script, &value("--out").unwrap_or("renders".into()), &value("--with").unwrap_or_default());
    // An icon list of its own ("free", "grid" or "auto"), some of the icons put elsewhere already ("k,x,y;..."); and where it writes down
    // what it moved.
    watch.icons = value("--icons").map(|how| icons::Stand::begin(&how, &value("--icons-at").unwrap_or_default()));
    watch.size = num("--size", 1.0) as usize;
    let means = Means { icons: watch.icons.as_ref().map(icons::Stand::view), file: value("--file").map(Into::into) };
    // As the app does it after a crash.
    if args.iter().any(|a| a == "--put-back") {
        if let Some(to) = value("--moved") {
            rehearse::moved(&to);
        }
        rehearse::tells();
        println!("put back (all, left): {:?}", put_back(means));
        watch.icons.as_ref().map(icons::Stand::tells);
        rehearse::tells();
        if args.iter().any(|a| a == "--closes") {
            rehearse::closes();
        }
        return Ok(());
    }
    let mut at = value("--door").map(|v| rehearse::door(&v.split(',').map(|n| n.parse().expect("a number")).collect::<Vec<f32>>()));
    if let Some(at) = at.as_mut().filter(|_| args.iter().any(|a| a == "--door-theirs")) {
        at.process = watch.others();
    }
    let how = How {
        there: false,
        load: Arc::new(move |_| Ok((Arc::new(character(body.as_deref())?), Default::default()))),
        set: Set { size: num("--size", 1.0) as usize, pushes: false, jumps: true, teases: args.iter().any(|a| a == "--teases") },
        rests: false,
        game: args.iter().any(|a| a == "--game"),
        ahead: args.iter().any(|a| a == "--ahead"),
        means,
        door: Box::new(move || at),
        says: Box::new(|s| println!("        it says {s:?}")),
    };
    let (_asker, asked) = asker();
    run(how, asked, Some(Box::new(watch)))
}

/// A made-up body, or a file the reader wrote.
#[cfg(windows)]
fn character(name: Option<&str>) -> anyhow::Result<orbiters_character::format::Character> {
    use orbiters_character::made_up::{Build, character};
    Ok(match name.unwrap_or("human") {
        "human" => character(Build::HUMAN),
        "small" => character(Build::SMALL),
        "digitigrade" => character(Build::DIGITIGRADE),
        "fluffy" => character(Build::FLUFFY),
        file => orbiters_character::format::Character::read(&std::fs::read(file)?)?,
    })
}
