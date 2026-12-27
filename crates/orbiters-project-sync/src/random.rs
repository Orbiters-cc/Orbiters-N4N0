// Randomised test of the second review. RT_SEED=first seed, RT_N=seeds, RT_MODE=serial|both, RT_DEV=2|3|4, RT_HARD=1 adds
// (RT_FINDER=1: Finder leaves .DS_Store files) refused undos and games started at any moment.
use super::*;
use std::sync::atomic::{AtomicI64, Ordering::SeqCst};
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^ (z >> 31)
    }
    fn n(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn p(&mut self, percent: usize) -> bool {
        self.n(100) < percent
    }
}
type Files = BTreeMap<String, String>;
fn files(root: &Path) -> Files {
    fn walk(root: &Path, at: &Path, out: &mut Files) {
        for e in fs::read_dir(at).into_iter().flatten().flatten() {
            let p = e.path();
            if p.ends_with(".DS_Store") {
                continue;
            }
            if p.is_dir() {
                walk(root, &p, out)
            } else {
                out.insert(
                    p.strip_prefix(root).unwrap().to_string_lossy().into_owned(),
                    String::from_utf8_lossy(&fs::read(&p).unwrap_or_default()).into_owned(),
                );
            }
        }
    }
    let mut out = Files::new();
    walk(root, &root.join("Assets"), &mut out);
    out
}
struct Dev {
    ex: Exchange,
    bg: Arc<Background>,
    sv: Arc<worker::Service>,
    b: Book,
    list: List,
    root: PathBuf,
    pause: Arc<AtomicI64>,
    lock: Option<fs::File>,
    shut: Option<PathBuf>,
}
struct World {
    _d: TempDir,
    d: Vec<Dev>,
    id: String,
    link: Vec<Vec<bool>>,
    log: Vec<String>,
}
fn machine(root: &Path, list: &List, pause: &Arc<AtomicI64>) -> Host {
    let mut h = host(root.into(), list.clone(), Default::default());
    let p = pause.clone();
    h.playing = Arc::new(move || {
        let n = p.load(SeqCst);
        if n > 0 {
            p.store(n - 1, SeqCst);
        }
        n == 1
            || n < 0 && {
                p.store(n + 1, SeqCst);
                true
            }
    });
    h
}
impl World {
    fn new(n: usize) -> World {
        use orbiters_link::{
            memory::{FixedCost, MemoryPeers, NoBlobs},
            Bind, Config,
        };
        let d = tempdir().unwrap();
        let root = d.path().canonicalize().unwrap();
        let src = root.join("Sample");
        fixture(&src);
        for i in 0..12 {
            fs::create_dir_all(src.join(format!("Assets/d{}", i % 3))).unwrap();
            fs::write(src.join(format!("Assets/d{}/f{i}", i % 3)), format!("start{i}")).unwrap();
        }
        let board = MemoryBoard::new();
        let ids: Vec<_> = (1..=n as u8).map(|s| device_id_of(&[s; 32])).collect();
        let mut v = vec![];
        for i in 0..n {
            let ex = Exchange::default();
            let mut cfg = Config::new([i as u8 + 1; 32], root.join(i.to_string()));
            cfg.bind = Bind::Loopback;
            cfg.publish_interval = Duration::from_millis(200);
            cfg.lan_discovery = false;
            cfg.port_mapping = false;
            let others: Vec<_> = ids.iter().copied().filter(|x| *x != ids[i]).collect();
            let bg = Arc::new(
                Background::start(
                    cfg,
                    MemoryPeers::new(others.clone()),
                    board.device(ids[i]),
                    Arc::new(NoBlobs),
                    Arc::new(FixedCost::default()),
                    ex.handlers(Handlers::new()),
                )
                .unwrap(),
            );
            let list: List = Arc::new(Mutex::new(if i == 0 { vec![src.clone()] } else { vec![] }));
            let at = root.join(format!("m{i}"));
            let pause = Arc::new(AtomicI64::new(0));
            let sv = ex.attach(&bg, others, Some(Instant::now() + Duration::from_secs(3600)), machine(&at, &list, &pause));
            v.push(Dev { ex, bg, sv, b: Book::default(), list, root: at, pause, lock: None, shut: None });
        }
        for i in 0..n {
            for j in i + 1..n {
                connect(&v[i].bg, &v[j].bg)
            }
        }
        {
            let d = &mut v[0];
            d.sv.round(&d.ex, &mut d.b, true).unwrap();
        }
        // A way found may be lost again on a busy computer, and without one a round lists nothing.
        let until = Instant::now() + Duration::from_secs(60);
        while v[0].b.local.is_empty() {
            assert!(Instant::now() < until, "a round with a direct way lists the project");
            (1..n).for_each(|j| connect(&v[0].bg, &v[j].bg));
            let d = &mut v[0];
            d.sv.round(&d.ex, &mut d.b, true).unwrap();
        }
        let id = v[0].b.local.keys().next().unwrap().clone();
        let mut w = World { _d: d, d: v, id, link: vec![vec![true; n]; n], log: vec![] };
        let k = Key { device: peer(w.d[0].bg.id()), id: w.id.clone() };
        for i in 1..n {
            w.round(i, true);
            w.d[i].ex.command(Command::Get(k.clone()));
            w.round(i, true);
        }
        for _ in 0..3 {
            for i in 0..n {
                w.round(i, true)
            }
        }
        for i in 1..n {
            assert!(files(&w.path(i)) == files(&w.path(0)))
        }
        w
    }
    fn path(&self, i: usize) -> PathBuf {
        self.d[i].b.local[&self.id].path.clone()
    }
    fn peers(&self, i: usize) -> Vec<orbiters_link::DeviceId> {
        (0..self.d.len()).filter(|j| *j != i && self.link[i][*j]).map(|j| self.d[j].bg.id()).collect()
    }
    fn links(&mut self) {
        for i in 0..self.d.len() {
            let p = self.peers(i);
            let bg = self.d[i].bg.clone();
            self.d[i].ex.turn(&bg, p, None, || unreachable!());
        }
    }
    fn restart(&mut self, i: usize) {
        self.d[i].ex.stop();
        let _ = self.d[i].sv.store.recover_pending(); // recover_at_start
        let peers = self.peers(i);
        let d = &mut self.d[i];
        d.pause.store(0, SeqCst);
        d.sv = d.ex.attach(&d.bg.clone(), peers, Some(Instant::now() + Duration::from_secs(3600)), machine(&d.root, &d.list, &d.pause));
        d.b = d.sv.store.load().unwrap();
    }
    fn round(&mut self, i: usize, scan: bool) {
        let d = &mut self.d[i];
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| d.sv.round(&d.ex, &mut d.b, scan)));
        match r {
            Ok(Ok(())) => (),
            Ok(Err(e)) => self.log.push(format!("  round {i} {e:?}")),
            Err(e) if e.downcast_ref::<&str>() == Some(&"kill") => {
                self.log.push(format!("  killed {i}"));
                self.restart(i)
            }
            Err(e) => std::panic::resume_unwind(e),
        }
        // the person answers a large change with yes
        let ask: Vec<_> = self.d[i]
            .b
            .pairs
            .iter()
            .filter_map(|(t, p)| {
                if let Some(State::Confirm { revision, .. }) = p.confirm {
                    let (d, id) = t.split_once('.')?;
                    Some((Key { device: d.into(), id: id.into() }, revision))
                } else {
                    None
                }
            })
            .collect();
        for (k, r) in ask {
            self.d[i].ex.command(Command::Approve(k, r))
        }
    }
    fn state(&self) -> String {
        let name = |x: &str| self.d.iter().position(|d| peer(d.bg.id()) == x).map_or("?".into(), |i| i.to_string());
        self.d
            .iter()
            .enumerate()
            .map(|(i, d)| {
                format!(
                    "{i}: v {:?} err {:?} pending {} pairs {:?} projects {}\n",
                    d.b.local.get(&self.id).map(|f| f.card.version.0.iter().map(|(k, v)| format!("{}:{v}", name(k))).collect::<Vec<_>>()),
                    d.b.local.get(&self.id).and_then(|f| f.card.error),
                    d.b.pending.len(),
                    d.b.pairs
                        .iter()
                        .filter(|(k, _)| k.ends_with(&self.id))
                        .map(|(k, p)| format!(
                            "{} {:?}{}{}{}{}",
                            name(k.split_once('.').unwrap().0),
                            p.issue,
                            if p.stopped { " stopped" } else { "" },
                            if p.restored { " restored" } else { "" },
                            if p.restore.is_some() { " restore" } else { "" },
                            if p.conflict.is_some() { " conflict" } else { "" }
                        ))
                        .collect::<Vec<_>>(),
                    d.list.locked().len()
                )
            })
            .collect()
    }
}
/// One edit by the person. `gone` receives contents they removed on purpose.
fn edit(r: &mut Rng, root: &Path, token: &mut u32, gone: &mut HashSet<String>) -> String {
    let have: Vec<_> = files(root).into_iter().filter(|f| !f.0.contains("(saved")).collect();
    let dir = |r: &mut Rng| if r.p(20) { format!("Assets/d{}/s{}", r.n(4), r.n(2)) } else { format!("Assets/d{}", r.n(4)) };
    let mut new = || {
        *token += 1;
        format!("t{token}")
    };
    let what;
    match r.n(10) {
        0..=3 if !have.is_empty() => {
            let (p, old) = &have[r.n(have.len())];
            gone.insert(old.clone());
            let t = new();
            what = format!("write {p} {t}");
            if r.p(50) {
                fs::write(root.join(p), &t).unwrap()
            } else {
                let tmp = root.join("Assets/.tmp-save");
                fs::write(&tmp, &t).unwrap();
                fs::rename(&tmp, root.join(p)).unwrap()
            }
        }
        4..=5 => {
            let d = dir(r);
            let p = format!("{d}/n{}", r.n(6));
            let at = root.join(&p);
            if at.is_dir() || root.join(&d).is_file() {
                return "skip".into();
            }
            fs::create_dir_all(root.join(&d)).unwrap();
            if let Ok(o) = fs::read_to_string(&at) {
                gone.insert(o);
            }
            let t = new();
            fs::write(&at, &t).unwrap();
            what = format!("create {p} {t}")
        }
        6 if !have.is_empty() => {
            let (p, old) = &have[r.n(have.len())];
            gone.insert(old.clone());
            fs::remove_file(root.join(p)).unwrap();
            what = format!("delete {p}")
        }
        7 if !have.is_empty() => {
            let (p, _) = &have[r.n(have.len())];
            let d = dir(r);
            let to = format!("{d}/m{}", r.n(6));
            let at = root.join(&to);
            if at.exists() {
                return "skip".into();
            }
            fs::create_dir_all(root.join(&d)).unwrap();
            fs::rename(root.join(p), at).unwrap();
            what = format!("move {p} {to}")
        }
        8 => {
            let (a, b) = (format!("Assets/d{}", r.n(4)), format!("Assets/d{}", r.n(4)));
            if !root.join(&a).is_dir() || root.join(&b).exists() {
                return "skip".into();
            }
            fs::rename(root.join(&a), root.join(&b)).unwrap();
            what = format!("move folder {a} {b}")
        }
        _ => {
            let a = format!("Assets/d{}", r.n(4));
            if !root.join(&a).is_dir() || r.p(50) {
                return "skip".into();
            }
            for (p, t) in &have {
                if p.starts_with(&format!("{a}/")) {
                    gone.insert(t.clone());
                }
            }
            fs::remove_dir_all(root.join(&a)).unwrap();
            what = format!("delete folder {a}")
        }
    }
    what
}
fn run(seed: u64, n: usize, serial: bool, hard: bool) -> std::result::Result<String, String> {
    let mut r = Rng(seed);
    let mut w = World::new(n);
    let (mut token, mut gone, mut editor) = (0, HashSet::new(), 0usize);
    let mut all: HashSet<String> = files(&w.path(0)).into_values().collect();
    let mut model = files(&w.path(0));
    let mut serials = 0;
    let mut kills = journal::KILLED.get();
    for step in 0..160 {
        let i = r.n(n);
        if std::env::var_os("RT_FINDER").is_some() && r.p(15) && w.d[i].shut.is_none() {
            let p = w.path(i).join(format!("Assets/d{}", r.n(4)));
            if p.is_dir() {
                fs::write(p.join(".DS_Store"), "finder").unwrap();
                w.log.push(format!("{step} finder looks at {p:?}"));
            }
        }
        match r.n(14) {
            0..=3 => {
                let at = if serial {
                    let ready =
                        |w: &World, d: usize| w.d[d].b.pending.is_empty() && w.d[d].b.journal.is_none() && w.d[d].b.pairs.values().all(|p| p.restore.is_none());
                    if i != editor && ready(&w, i) && files(&w.path(i)) == model {
                        editor = i
                    }
                    if !ready(&w, editor) {
                        continue;
                    }
                    editor
                } else {
                    i
                };
                if w.d[at].shut.is_some() || !w.path(at).is_dir() {
                    continue;
                }
                let p = w.path(at);
                for _ in 0..=r.n(3) {
                    let what = edit(&mut r, &p, &mut token, &mut gone);
                    w.log.push(format!("{step} edit on {at}: {what}"));
                }
                serials += 1;
                if let Ok(o) = fs::read_to_string(p.join("Assets/serial")) {
                    gone.insert(o);
                }
                fs::write(p.join("Assets/serial"), format!("s{serials}")).unwrap();
                let now = files(&p);
                all.extend(now.values().cloned());
                if serial {
                    model = now
                }
            }
            4 => {
                let j = r.n(n);
                if j != i {
                    let on = r.p(60);
                    w.link[i][j] = on;
                    w.link[j][i] = on;
                    w.links();
                    w.log.push(format!("{step} link {i}-{j} {on}"))
                }
            }
            5 => {
                w.log.push(format!("{step} restart {i}"));
                w.restart(i)
            }
            6 | 12 => {
                let i = if serial && i == editor { (i + 1) % n } else { i };
                w.link[i][editor] = true;
                w.link[editor][i] = true;
                w.links();
                if serial {
                    w.round(editor, true);
                }
                let most = if r.p(60) { 3 } else { 12 };
                let k = 1 + r.n(most) as i32;
                w.log.push(format!("{step} round {i} kill at move {k}"));
                journal::KILL.set(k);
                w.round(i, true);
                journal::KILL.set(0)
            }
            7 => {
                use std::os::unix::fs::PermissionsExt;
                if let Some(p) = w.d[i].shut.take() {
                    let _ = fs::set_permissions(&p, fs::Permissions::from_mode(0o755));
                    w.log.push(format!("{step} {i} writable again"))
                } else {
                    let p = w.path(i).join(format!("Assets/d{}", r.n(4)));
                    if p.is_dir() {
                        fs::set_permissions(&p, fs::Permissions::from_mode(0o555)).unwrap();
                        w.log.push(format!("{step} {i} refuses {p:?}"));
                        w.d[i].shut = Some(p)
                    }
                }
            }
            8 => {
                if w.d[i].lock.take().is_none() {
                    w.d[i].lock = orbiters_projects::storage::project_lock(&w.path(i)).ok();
                }
                w.log.push(format!("{step} unity on {i} {}", w.d[i].lock.is_some()))
            }
            9 if hard => {
                if r.p(50) {
                    let k = 1 + r.n(80) as i64;
                    w.d[i].pause.store(k, SeqCst);
                    w.log.push(format!("{step} game on {i} after {k}"));
                    w.round(i, true);
                    w.d[i].pause.store(0, SeqCst)
                } else if w.d[i].shut.is_none() {
                    use std::os::unix::fs::PermissionsExt;
                    let p = w.path(i).join(format!("Assets/d{}", r.n(4)));
                    if p.is_dir() {
                        let q = p.clone();
                        journal::HOOK.set(Some(Box::new(move || fs::set_permissions(&q, fs::Permissions::from_mode(0o555)).unwrap())));
                        let k = 1 + r.n(8) as i32;
                        journal::KILL.set(k);
                        w.log.push(format!("{step} {i} refuses {p:?} from move {k}"));
                        w.round(i, true);
                        if journal::KILL.replace(0) != 0 {
                            journal::HOOK.set(None)
                        } else {
                            w.d[i].shut = Some(p)
                        }
                    }
                }
            }
            _ => {
                let s = r.p(75);
                w.round(i, s);
                w.log.push(format!("{step} round {i} scan {s}"))
            }
        }
    }
    kills = journal::KILLED.get() - kills;
    use std::os::unix::fs::PermissionsExt;
    for d in &mut w.d {
        d.lock = None;
        if let Some(p) = d.shut.take() {
            let _ = fs::set_permissions(&p, fs::Permissions::from_mode(0o755));
        }
    }
    for l in &mut w.link {
        l.fill(true)
    }
    w.links();
    let conflict = |w: &World| w.d.iter().any(|d| d.b.pairs.values().any(|p| p.conflict.is_some()));
    let same = |w: &World| {
        let a = files(&w.path(0));
        (1..n).all(|i| files(&w.path(i)) == a)
    };
    let mut last = 99;
    for turn in 0..14 {
        for i in 0..n {
            w.round(i, true)
        }
        if same(&w) && last == 99 {
            last = turn
        }
        if turn >= 4 && same(&w) && !conflict(&w) {
            break;
        }
    }
    let versions: Vec<_> = w.d.iter().map(|d| d.b.local[&w.id].card.version.clone()).collect();
    for i in 0..n {
        w.round(i, true)
    }
    let mut bad = vec![];
    if versions != w.d.iter().map(|d| d.b.local[&w.id].card.version.clone()).collect::<Vec<_>>() {
        bad.push("versions still moving".to_string())
    }
    let mut live = HashSet::new();
    for d in &w.d {
        for p in d.list.locked().iter() {
            live.extend(files(p).into_values())
        }
    }
    let mut kept = live.clone();
    for d in &w.d {
        for p in d.b.pairs.values() {
            for b in &p.backups {
                kept.extend(files(&b.path).into_values())
            }
        }
    }
    let lost: Vec<_> = all.iter().filter(|t| !gone.contains(*t) && !live.contains(*t)).cloned().collect();
    if !lost.is_empty() {
        bad.push(format!("not in any project: {lost:?}, of these not even retained: {:?}", lost.iter().filter(|t| !kept.contains(*t)).collect::<Vec<_>>()))
    }
    let conflicts = conflict(&w);
    if !conflicts && !same(&w) {
        bad.push("copies differ, no conflict".into())
    }
    if serial {
        if conflicts {
            bad.push("false conflict".into())
        }
        for i in 0..n {
            let f = files(&w.path(i));
            if f != model {
                bad.push(format!(
                    "{i} is not what was edited: missing {:?} extra {:?}",
                    model.iter().filter(|(k, v)| f.get(*k) != Some(v)).collect::<Vec<_>>(),
                    f.iter().filter(|(k, v)| model.get(*k) != Some(v)).collect::<Vec<_>>()
                ))
            }
        }
    }
    // Check the original oracle first, before any deliberate choice.
    if bad.is_empty() {
        let settle = |w: &mut World| {
            for _ in 0..5 {
                for i in 0..n {
                    w.round(i, true);
                }
            }
        };
        if conflicts {
            let mut options = Vec::new();
            for (i, d) in w.d.iter().enumerate() {
                for (tag, p) in &d.b.pairs {
                    if tag.ends_with(&w.id) && p.conflict.is_some() {
                        options.push((i, Key { device: tag.split_once('.').unwrap().0.to_owned(), id: w.id.clone() }));
                    }
                }
            }
            let (i, k) = options.swap_remove(r.n(options.len()));
            let remote = r.p(50);
            let winner = if remote { w.d.iter().position(|d| peer(d.bg.id()) == k.device).unwrap() } else { i };
            let chosen = files(&w.path(winner));
            w.log.push(format!("decision on {i} winner {winner}"));
            w.d[i].ex.command(if remote { Command::UseRemote(k) } else { Command::UseLocal(k) });
            settle(&mut w);
            if !same(&w) || conflict(&w) || files(&w.path(i)) != chosen {
                bad.push("decision did not settle".into());
            }
        }
        if bad.is_empty() {
            let i = 1 + r.n(n - 1);
            let k = Key { device: peer(w.d[0].bg.id()), id: w.id.clone() };
            let copy = w.path(i);
            let prev = w.d[i].b.clone();
            let after = copy.join("Assets/after-backup");
            fs::write(&after, "after backup").unwrap();
            w.round(i, true);
            settle(&mut w);
            w.d[i].b = prev;
            fs::remove_file(&after).unwrap();
            w.round(i, true);
            if !w.d[i].b.pairs[&k.tag()].restored {
                bad.push(format!("no restore question {}", w.state()));
            }
            w.d[i].ex.command(if r.p(50) { Command::TakeCurrent(k.clone()) } else { Command::PublishRestored(k.clone()) });
            settle(&mut w);
            if !same(&w) || conflict(&w) {
                bad.push("restore did not settle".into());
            }
            fs::remove_dir_all(&copy).unwrap();
            w.d[i].list.locked().retain(|p| p != &copy);
            w.d[i].ex.command(Command::Get(k));
            w.round(i, true);
            settle(&mut w);
            if !same(&w)
                || conflict(&w)
                || w.d.iter().any(|d| {
                    !d.b.pending.is_empty()
                        || d.b.pairs.iter().any(|(t, p)| t.ends_with(&w.id) && (p.restore.is_some() || p.stopped || p.restored || p.issue.is_some()))
                })
            {
                bad.push("copy did not resume".into());
            }
        }
        let mut final_tokens = HashSet::new();
        for d in &w.d {
            for p in d.list.locked().iter() {
                final_tokens.extend(files(p).into_values());
            }
            for p in d.b.pairs.values() {
                for backup in &p.backups {
                    final_tokens.extend(files(&backup.path).into_values());
                }
            }
        }
        if all.iter().any(|t| !gone.contains(t) && !final_tokens.contains(t)) {
            bad.push("edit lost after resolution".into());
        }
    }
    let copies: usize = w.d.iter().map(|d| d.list.locked().len()).sum();
    let leftover: usize =
        w.d.iter()
            .enumerate()
            .map(|(i, d)| {
                let known: HashSet<_> =
                    d.b.pairs.values().flat_map(|p| p.backups.iter().map(|b| b.path.clone()).chain(p.partial.iter().map(|p| p.path.clone()))).collect();
                fs::read_dir(w.path(i).parent().unwrap())
                    .unwrap()
                    .flatten()
                    .filter(|e| e.file_name().to_string_lossy().starts_with(".orbiters-") && !known.contains(&e.path()))
                    .count()
            })
            .sum();
    if leftover != 0 {
        bad.push("untracked staging or retention folder".into());
    }
    let line = format!("edits {token} kills {kills} conflict {conflicts} projects {copies} leftover folders {leftover}");
    let state = w.state();
    let log = w.log.join("\n");
    for d in &w.d {
        d.ex.stop()
    }
    if bad.is_empty() {
        Ok(line)
    } else {
        Err(format!("{}\n{line}\n{state}{log}", bad.join("\n")))
    }
}
#[test]
#[ignore]
fn random() {
    let get = |k: &str, d: &str| std::env::var(k).unwrap_or(d.into());
    let (seed, count, dev) = (get("RT_SEED", "1").parse::<u64>().unwrap(), get("RT_N", "1").parse::<u64>().unwrap(), get("RT_DEV", "3").parse().unwrap());
    let (serial, hard) = (get("RT_MODE", "serial") == "serial", get("RT_HARD", "0") == "1");
    let out = std::env::temp_dir();
    let jobs = get("RT_JOBS", "1").parse::<u64>().unwrap().clamp(1, 8);
    let queue: Mutex<Vec<u64>> = Mutex::new(if let Ok(seeds) = std::env::var("RT_SEEDS") {
        seeds.split(',').map(|s| s.parse().unwrap()).collect()
    } else {
        (seed..seed + count).rev().collect()
    });
    let count = queue.locked().len();
    let failed = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..jobs {
            let queue = &queue;
            let out = &out;
            let failed = &failed;
            scope.spawn(move || loop {
                let Some(s) = queue.locked().pop() else { break };
                let (dev, serial) = if dev == 0 { (2 + (s % 3) as usize, s % 2 == 0) } else { (dev, serial) };
                assert!(size::free_space(&out).unwrap() > 8 << 30);
                println!("starting seed {s} devices {dev}");
                let at = Instant::now();
                match run(s, dev, serial, hard) {
                    Ok(l) => println!("seed {s} ok {l} {:.1?}", at.elapsed()),
                    Err(e) => {
                        failed.fetch_add(1, SeqCst);
                        println!("seed {s} FAIL {} {:.1?}", e.lines().take(3).collect::<Vec<_>>().join(" | "), at.elapsed());
                        println!("{e}")
                    }
                }
            });
        }
    });
    let failed = failed.load(SeqCst);
    assert_eq!(failed, 0);
    if dev == 0 {
        println!("rounds {count} failed {failed} devices 2-4 alternating serial and concurrent hard {hard}");
    } else {
        println!("rounds {count} failed {failed} devices {dev} serial {serial} hard {hard}");
    }
}
