use super::tests::{connect, fixture, host, start};
use super::*;
use orbiters_link::{device_id_of, memory::MemoryBoard};

use tempfile::{tempdir, TempDir};
type List = Arc<Mutex<Vec<PathBuf>>>;
struct Node {
    ex: Exchange,
    bg: Arc<Background>,
    sv: Arc<worker::Service>,
    b: Book,
    list: List,
}
impl Node {
    fn round(&mut self) -> Result<()> {
        self.sv.round(&self.ex, &mut self.b, true)
    }
    fn tag(&self, other: &Node, id: &str) -> String {
        format!("{}.{}", peer(other.bg.id()), id)
    }
}
struct Net {
    _d: TempDir,
    root: PathBuf,
    src: PathBuf,
    n: Vec<Node>,
    id: String,
}
fn two(prep: impl Fn(&Path)) -> Net {
    let d = tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let src = root.join("Sample");
    fixture(&src);
    prep(&src);
    let board = MemoryBoard::new();
    let mut n = Vec::new();
    for (s, o) in [(1u8, 2u8), (2, 1)] {
        let ex = Exchange::default();
        let bg = start(&board, &root, s, o, Some(&ex));
        n.push((ex, bg));
    }
    connect(&n[0].1, &n[1].1);
    let lease = Some(Instant::now() + Duration::from_secs(600));
    let mut nodes = Vec::new();
    for (i, (ex, bg)) in n.into_iter().enumerate() {
        let list: List = Arc::new(Mutex::new(if i == 0 { vec![src.clone()] } else { vec![] }));
        let sv = ex.attach(&bg, vec![device_id_of(&[2 - i as u8; 32])], lease, host(root.join(["a", "b"][i]), list.clone(), Default::default()));
        nodes.push(Node { ex, bg, sv, b: Book::default(), list });
    }
    let mut net = Net { _d: d, root, src, n: nodes, id: String::new() };
    net.n[0].round().unwrap();
    net.n[1].round().unwrap();
    net.id = net.n[0].b.local.keys().next().unwrap().clone();
    net
}
impl Net {
    fn get(&mut self) -> PathBuf {
        let k = Key { device: peer(self.n[0].bg.id()), id: self.id.clone() };
        self.n[1].ex.command(Command::Get(k));
        self.n[1].round().unwrap();
        let t = self.n[1].tag(&self.n[0], &self.id);
        assert_eq!(self.n[1].b.pairs[&t].issue, None, "get");
        self.n[0].round().unwrap();
        self.n[1].round().unwrap();
        self.n[1].b.pairs[&t].destination.clone().unwrap()
    }
    fn pair(&self, i: usize) -> &Pair {
        &self.n[i].b.pairs[&self.n[i].tag(&self.n[1 - i], &self.id)]
    }
}
fn scene(p: &Path) -> String {
    fs::read_to_string(p.join("Assets/scene")).unwrap_or("<<gone>>".into())
}
fn set(p: &Path, s: &str) {
    fs::write(p.join("Assets/scene"), s).unwrap()
}

#[test]
fn r01_undo_before_receipt() {
    let mut t = two(|_| ());
    let copy = t.get();
    set(&t.src, "bad edit");
    t.n[0].round().unwrap();
    t.n[1].round().unwrap();
    set(&t.src, "hello");
    t.n[0].round().unwrap();
    assert_eq!(scene(&t.src), "hello");
    t.n[1].round().unwrap();
    assert_eq!(scene(&copy), "hello");
}
#[test]
fn r02_save_again_before_receipt() {
    let mut t = two(|_| ());
    let copy = t.get();
    set(&t.src, "one");
    t.n[0].round().unwrap();
    t.n[1].round().unwrap();
    set(&t.src, "two");
    t.n[0].round().unwrap();
    assert!(t.pair(0).conflict.is_none());
    t.n[1].round().unwrap();
    assert_eq!(scene(&copy), "two");
}
#[test]
fn r03_restored_backup() {
    let mut t = two(|_| ());
    let copy = t.get();
    let old = t.n[0].b.clone();
    set(&t.src, "week of work");
    for _ in 0..2 {
        t.n[0].round().unwrap();
        t.n[1].round().unwrap();
    }
    set(&copy, "more work on B");
    for _ in 0..2 {
        t.n[1].round().unwrap();
        t.n[0].round().unwrap();
    }
    t.n[1].round().unwrap();
    assert_eq!(scene(&t.src), "more work on B");
    // whole-computer restore, folder and application data
    set(&t.src, "hello");
    t.n[0].b = old;
    // it publishes while B is the first to look

    let sv = t.n[0].sv.clone();
    sv.collect(&mut t.n[0].b).unwrap();
    *sv.published.locked() = t.n[0].b.clone();
    t.n[1].round().unwrap();
    assert_eq!(scene(&copy), "more work on B");
    t.n[0].round().unwrap();
    assert!(t.pair(0).restored);
    assert_eq!(scene(&t.src), "hello");
    let k = Key { device: peer(t.n[1].bg.id()), id: t.id.clone() };
    let restored = t.n[0].b.clone();
    t.n[0].ex.command(Command::TakeCurrent(k.clone()));
    t.n[0].round().unwrap();
    assert_eq!(scene(&t.src), "more work on B");
    set(&t.src, "hello");
    t.n[0].b = restored;
    t.n[0].ex.command(Command::PublishRestored(k));
    t.n[0].round().unwrap();
    t.n[1].round().unwrap();
    assert_eq!(scene(&copy), "hello");
    assert_eq!(scene(&t.pair(1).backups.last().unwrap().path), "more work on B");
}
#[test]
fn r05_ide_save_during_apply() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let h = host(root.clone(), Default::default(), Default::default());
    let store = Store::new(&h);
    let dest = root.join("Sample");
    let stage = journal::private_dir(&root).unwrap();
    fixture(&stage);
    fixture(&dest);
    for n in ["a.cs", "b.cs", "z.cs"] {
        fs::write(dest.join("Assets").join(n), "old").unwrap();
        fs::write(stage.join("Assets").join(n), "new").unwrap();
    }
    let card = Card {
        id: fresh(),
        name: "Sample".into(),
        unity: String::new(),
        kind: discovery::Kind::Unity,
        hidden: false,
        modified: 0,
        bytes: Some(1),
        cover: String::new(),
        revision: [1; 32],
        count: 1,
        error: None,
        item: None,
        common: None,
        stopped: false,
        version: Default::default(),
        restored: false,
        keeps: false,
        allocation: vec![],
        files: 0,
        holders: vec![],
        excluded: Default::default(),
    };
    let key = Key { id: card.id.clone(), device: "peer".into() };
    let folder = Folder {
        anchor: None,
        path: dest.clone(),
        identity: owned::id_of(&dest).unwrap(),
        card,
        cache: String::new(),
        count: 0,
        outside: false,
        incarnation: fresh(),
        registered: true,
    };
    let before = scan::read(&dest, None, &|| false).unwrap();
    let after: Vec<_> = scan::read(&stage, None, &|| false).unwrap().into_iter().map(|s| s.entry).collect();
    let diff = journal::Difference::between(&before, &after);
    let part = Partial { uuid: scan::volume(&stage), base: None, revision: digest(&after), folder: owned::id_of(&stage).unwrap(), path: stage };
    let mut job = journal::Job::update(key, &folder, &part, &before, &after, &diff).unwrap();
    // After a.cs is installed, an IDE saves b.cs just as its old name leaves.
    let d = dest.clone();
    let mut roll = false;
    let r = job.apply(
        |at| {
            if at == 3 {
                fs::write(d.join("Assets/b.cs"), "typed now").unwrap();
            }
            Ok(())
        },
        || {
            roll = true;
            Ok(())
        },
    );
    job.rollback = roll;
    let names = || {
        let mut v: Vec<_> = fs::read_dir(dest.join("Assets")).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        v.sort();
        v
    };
    assert_eq!(r, Err(Reason::SavedBeside));
    assert!(roll);
    assert_eq!(names().len(), 5);
    let again = job.apply(|_| Ok(()), || Ok(()));
    assert!(again.is_err() && job.untouched());
    for name in ["a.cs", "b.cs", "z.cs"] {
        assert_eq!(fs::read(dest.join("Assets").join(name)).unwrap(), b"old")
    }
    assert!(names().iter().any(|n| fs::read(dest.join("Assets").join(n)).unwrap() == b"typed now"));
    drop(store);
}
#[cfg(unix)]
#[test]
fn r06_one_refused_file_leaves_half() {
    use std::os::unix::fs::PermissionsExt;
    let mut t = two(|p| {
        fs::create_dir(p.join("Assets/held")).unwrap();
        fs::write(p.join("Assets/held/tex"), "old").unwrap();
    });
    let copy = t.get();
    set(&t.src, "new scene");
    fs::write(t.src.join("Assets/held/tex"), "new").unwrap();
    fs::write(t.src.join("ProjectSettings/ProjectSettings.asset"), "PlayerSettings: 2\n").unwrap();
    // another, unrelated project on A
    let other = t.root.join("Other");
    fixture(&other);
    t.n[0].list.locked().push(other);
    t.n[0].round().unwrap();
    let held = copy.join("Assets/held");
    fs::set_permissions(&held, fs::Permissions::from_mode(0o555)).unwrap();
    let r = t.n[1].round();
    let intact = r.is_ok() && scene(&copy) == "hello" && copy.join("ProjectSettings/ProjectSettings.asset").exists() && t.pair(1).issue.is_some();
    let k = Key { device: peer(t.n[0].bg.id()), id: t.n[1].b.remote.values().flatten().find(|c| c.name == "Other").map(|c| c.id.clone()).unwrap_or_default() };
    t.n[1].ex.command(Command::Get(k));
    let r = t.n[1].round();
    let independent = r.is_ok() && t.n[1].sv.host.destination.join("Other").exists();

    t.n[1].ex.stop();
    fs::set_permissions(&held, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(intact && independent);
}
#[test]
fn r07_ds_store() {
    let mut t = two(|_| ());
    let copy = t.get();
    let revision = t.n[0].b.local[&t.id].card.revision;
    for name in [".DS_Store", "._index", "Thumbs.db", "Desktop.ini", ".Spotlight-V100"] {
        fs::write(t.src.join("Assets").join(name), "finder a").unwrap();
    }
    fs::write(copy.join("Assets/.DS_Store"), "finder b").unwrap();
    t.n[0].round().unwrap();
    t.n[1].round().unwrap();
    assert!(t.pair(1).conflict.is_none());
    assert_eq!(revision, t.n[0].b.local[&t.id].card.revision);
    assert_eq!(revision, t.n[1].b.local[&t.id].card.revision);
}
#[test]
fn r08_removed_folder_holding_git() {
    let mut t = two(|p| {
        fs::create_dir(p.join("Assets/Tool")).unwrap();
        fs::write(p.join("Assets/Tool/x"), "x").unwrap();
    });
    let copy = t.get();
    fs::create_dir(copy.join("Assets/Tool/.git")).unwrap();
    fs::write(copy.join("Assets/Tool/.git/HEAD"), "x").unwrap();
    fs::remove_dir_all(t.src.join("Assets/Tool")).unwrap();
    set(&t.src, "later work");
    t.n[0].round().unwrap();
    for _ in 0..3 {
        let r = t.n[1].round();
        r.unwrap();
    }
    assert_eq!(scene(&copy), "later work");
    assert!(!copy.join("Assets/Tool/x").exists());
    assert!(copy.join("Assets/Tool/.git/HEAD").exists());
    assert!(t.pair(1).issue.is_none());
}
#[test]
fn r09_bring_back_after_an_edit() {
    let mut t = two(|_| ());
    let copy = t.get();
    fs::write(copy.join("Assets/note"), "n").unwrap();
    for _ in 0..2 {
        t.n[1].round().unwrap();
        t.n[0].round().unwrap();
    }
    set(&t.src, "overwrites");
    for _ in 0..2 {
        t.n[0].round().unwrap();
        t.n[1].round().unwrap();
    }
    fs::write(copy.join("Assets/note"), "one more letter").unwrap();
    t.n[1].round().unwrap();
    let k = Key { device: peer(t.n[0].bg.id()), id: t.id.clone() };
    let mut b = t.n[1].b.clone();
    t.n[1].sv.bring_back(&mut b, &k).unwrap();
    let pair = &b.pairs[&k.tag()];
    assert!(pair.retained_files_only);
    assert_eq!(scene(pair.recovered.as_ref().unwrap()), "hello");
}
#[test]
fn r09b_two_recoveries() {
    let mut t = two(|p| fs::write(p.join("Assets/note"), "n1").unwrap());
    t.get();
    set(&t.src, "s2");
    for _ in 0..2 {
        t.n[0].round().unwrap();
        t.n[1].round().unwrap();
    }
    fs::write(t.src.join("Assets/note"), "n2").unwrap();
    for _ in 0..2 {
        t.n[0].round().unwrap();
        t.n[1].round().unwrap();
    }
    let k = Key { device: peer(t.n[0].bg.id()), id: t.id.clone() };
    let mut b = t.n[1].b.clone();
    t.n[1].sv.bring_back(&mut b, &k).unwrap();
    t.n[1].sv.bring_back(&mut b, &k).unwrap();
    let pair = &b.pairs[&k.tag()];
    assert!(!pair.retained_files_only);
    let path = pair.recovered.as_ref().unwrap();
    assert_eq!(scene(path), "hello");
    assert_eq!(fs::read(path.join("Assets/note")).unwrap(), b"n1");
}
#[test]
fn r10_deleted_copy_cannot_be_got_again() {
    let mut t = two(|_| ());
    let copy = t.get();
    fs::remove_dir_all(&copy).unwrap();
    t.n[1].list.locked().clear();
    t.n[1].round().unwrap();
    let k = Key { device: peer(t.n[0].bg.id()), id: t.id.clone() };
    for _ in 0..2 {
        t.n[1].ex.command(Command::Get(k.clone()));
        t.n[1].round().unwrap();
    }
    assert_eq!(scene(&copy), "hello");
}
#[test]
fn r10b_original_lost() {
    let mut t = two(|_| ());
    t.get();
    fs::remove_dir_all(&t.src).unwrap();
    t.n[0].list.locked().clear();
    t.n[0].round().unwrap();
    t.n[1].round().unwrap();
    let k = Key { device: peer(t.n[1].bg.id()), id: t.id.clone() };
    // No action is needed on the computer that still has the copy.
    t.n[0].ex.command(Command::Get(k));
    t.n[0].round().unwrap();
    assert!(t.pair(0).destination.as_ref().is_some_and(|p| scene(p) == "hello"));
    let recovered = t.pair(0).destination.clone().unwrap();
    t.n[1].round().unwrap();
    set(&recovered, "edited after recovery");
    t.n[0].round().unwrap();
    t.n[1].round().unwrap();
    assert_eq!(scene(t.pair(1).destination.as_ref().unwrap()), "edited after recovery");
}
#[test]
fn r11_partial_removed() {
    let mut t = two(|p| fs::write(p.join("Assets/big"), vec![3; 3 << 20]).unwrap());
    let k = Key { device: peer(t.n[0].bg.id()), id: t.id.clone() };
    let tag = k.tag();
    let stage = journal::private_dir(&t.n[1].sv.host.destination).unwrap();
    let rev = t.n[0].b.local[&t.id].card.revision;
    t.n[1].b.pairs.entry(tag).or_default().partial =
        Some(Partial { uuid: scan::volume(&stage), revision: rev, folder: owned::id_of(&stage).unwrap(), path: stage.clone(), base: None });
    fs::remove_dir_all(&stage).unwrap();
    for _ in 0..2 {
        t.n[1].ex.command(Command::Get(k.clone()));
        t.n[1].round().unwrap();
    }
    assert!(t.pair(1).destination.as_ref().is_some_and(|p| scene(p) == "hello"));
}
#[test]
fn r12_git_package_and_unitys_lock() {
    let mut t = two(|p| {
        let c = p.join("Library/PackageCache/com.example.git@abc123");
        fs::create_dir_all(&c).unwrap();
        fs::write(c.join("package.json"), r#"{"name":"com.example.git","version":"1.0.0"}"#).unwrap();
        fs::write(p.join("Packages/manifest.json"), r#"{"dependencies":{"com.example.git":"https://unavailable.invalid/x.git"}}"#).unwrap();
        fs::write(p.join("Packages/packages-lock.json"), r#"{"dependencies":{"com.example.git":{"version":"https://unavailable.invalid/x.git","depth":0,"source":"git","dependencies":{},"hash":"abc123"}}}"#).unwrap();
    });
    let copy = t.get();
    // what Unity writes for an embedded package
    fs::write(
        copy.join("Packages/packages-lock.json"),
        r#"{"dependencies":{"com.example.git":{"version":"file:com.example.git","depth":0,"source":"embedded","dependencies":{}}}}"#,
    )
    .unwrap();
    for _ in 0..2 {
        t.n[1].round().unwrap();
        t.n[0].round().unwrap();
    }
    assert!(t.n[1].b.local[&t.id].card.error.is_none());
    fs::write(copy.join("Packages/manifest.json"), br#"{"dependencies":{"com.example.git":"file:com.example.git"},"round":2}"#).unwrap();
    set(&copy, "after opening");
    let path = copy.join("Packages/packages-lock.json");
    let mut lock: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    lock["testRound"] = 2.into();
    fs::write(&path, serde_json::to_vec(&lock).unwrap()).unwrap();
    t.n[1].round().unwrap();
    t.n[0].round().unwrap();
    assert_eq!(scene(&t.src), "after opening");
    let manifest: serde_json::Value = serde_json::from_slice(&fs::read(t.src.join("Packages/manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["dependencies"]["com.example.git"], "https://unavailable.invalid/x.git");
    assert_eq!(manifest["round"], 2);
    assert!(fs::read_to_string(t.src.join("Packages/packages-lock.json")).unwrap().contains("abc123"));
}
#[test]
fn r12b_cache_edit() {
    let mut t = two(|p| {
        let c = p.join("Library/PackageCache/com.example.git@abc123");
        fs::create_dir_all(&c).unwrap();
        fs::write(c.join("package.json"), r#"{"name":"com.example.git","version":"1.0.0"}"#).unwrap();
        fs::write(p.join("Packages/manifest.json"), r#"{"dependencies":{"com.example.git":"https://unavailable.invalid/x.git"}}"#).unwrap();
        fs::write(p.join("Packages/packages-lock.json"), r#"{"dependencies":{"com.example.git":{"version":"https://unavailable.invalid/x.git","depth":0,"source":"git","dependencies":{},"hash":"abc123"}}}"#).unwrap();
    });
    let copy = t.get();
    fs::write(copy.join("Packages/com.example.git/new.cs"), "x").unwrap();
    set(&copy, "b work");
    for _ in 0..2 {
        t.n[1].round().unwrap();
        let r = t.n[0].round();
        r.unwrap();
    }
    assert_eq!(t.pair(0).package_conflict.as_deref(), Some("com.example.git"));
    assert_eq!(scene(&t.src), "hello");
}
#[test]
fn r13_bom_in_package_json() {
    let mut t = two(|p| fs::write(p.join("Packages/embedded/package.json"), "\u{feff}{\"name\":\"embedded\",\"version\":\"1.0.0\"}").unwrap());
    let k = Key { device: peer(t.n[0].bg.id()), id: t.id.clone() };
    t.n[1].ex.command(Command::Get(k));
    let r = t.n[1].round();
    r.unwrap();
    assert_eq!(t.pair(1).issue, None);
}
#[test]
fn r14_peer_replaces_a_project_never_shared() {
    let mut t = two(|_| ());
    // B is hostile: holds other content under A's id and claims a receipt. A never pressed anything.
    let fake = t.root.join("b/projects/Fake");
    fixture(&fake);
    set(&fake, "theirs");
    t.n[1].list.locked().push(fake.clone());
    t.n[1].round().unwrap();
    let old = t.n[1].b.local.keys().next().unwrap().clone();
    let mut f = t.n[1].b.local.remove(&old).unwrap();
    f.card.id = t.id.clone();
    f.card.version = t.n[0].b.local[&t.id].card.version.clone();
    f.card.version.edit(peer(t.n[1].bg.id())).unwrap();
    f.card.holders = vec![peer(t.n[0].bg.id())];
    t.n[1].b.local.insert(t.id.clone(), f);
    let tag = t.n[1].tag(&t.n[0], &t.id);
    t.n[1].b.pairs.entry(tag).or_default().common = Some(t.n[0].b.local[&t.id].card.revision);
    *t.n[1].sv.published.locked() = t.n[1].b.clone();
    let r = t.n[0].round();
    r.unwrap();
    assert_eq!(scene(&t.src), "hello");
    let tag = t.n[0].tag(&t.n[1], &t.id);
    assert!(!t.n[0].b.pairs.contains_key(&tag));
    assert_eq!(t.n[0].ex.snapshot().unwrap().holders[&t.id], vec![peer(t.n[0].bg.id())]);
}
#[test]
fn r16_apply_time() {
    let mut t = two(|p| {
        fs::create_dir(p.join("Assets/m")).unwrap();
        for i in 0..1000 {
            fs::write(p.join(format!("Assets/m/{i}")), "a").unwrap();
        }
    });
    t.get();
    for i in 0..1000 {
        fs::write(t.src.join(format!("Assets/m/{i}")), "bb").unwrap();
    }
    t.n[0].round().unwrap();
    let copy = t.pair(1).destination.clone().unwrap();
    t.n[1].round().unwrap();
    let Some(State::Confirm { revision, removed: 0, replaced: 1000, files: 1007, .. }) = t.pair(1).confirm else { panic!("large change must wait") };
    assert_eq!(fs::read(copy.join("Assets/m/0")).unwrap(), b"a");
    let key = Key { device: peer(t.n[0].bg.id()), id: t.id.clone() };
    t.n[1].ex.command(Command::Approve(key, revision));
    journal::GAPS.with_borrow_mut(Vec::clear);
    let s = Instant::now();
    t.n[1].round().unwrap();
    let mut gaps = journal::GAPS.take();
    assert_eq!(gaps.len(), 1000);
    gaps.sort();
    let gap = gaps[999];
    eprintln!("elapsed {:?} median {:?} p99 {:?} maximum {:?}", s.elapsed(), gaps[500], gaps[990], gap);
    for i in 0..1000 {
        assert_eq!(fs::read(copy.join(format!("Assets/m/{i}"))).unwrap(), b"bb");
    }
    assert!(gap < Duration::from_millis(50));
}
#[test]
fn r17_volume_number_changed() {
    let mut t = two(|_| ());
    t.get();
    for f in t.n[0].b.local.values_mut() {
        f.identity.volume += 1;
    }
    t.n[0].round().unwrap();
    t.n[1].round().unwrap();
    assert_eq!(t.n[0].b.local.len(), 1);
    assert!(!t.pair(0).stopped);
}
struct Tri {
    _d: TempDir,
    src: PathBuf,
    n: Vec<Node>,
    id: String,
}
fn tri() -> Tri {
    use orbiters_link::{
        memory::{FixedCost, MemoryPeers, NoBlobs},
        Bind, Config,
    };
    let d = tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let src = root.join("Sample");
    fixture(&src);
    let board = MemoryBoard::new();
    let ids: Vec<_> = (1..4u8).map(|s| device_id_of(&[s; 32])).collect();
    let mut n = vec![];
    for i in 0..3usize {
        let s = i as u8 + 1;
        let ex = Exchange::default();
        let mut cfg = Config::new([s; 32], root.join(s.to_string()));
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
        let sv = ex.attach(&bg, others, Some(Instant::now() + Duration::from_secs(600)), host(root.join(["a", "b", "c"][i]), list.clone(), Default::default()));
        n.push(Node { ex, bg, sv, b: Book::default(), list });
    }
    for (i, j) in [(0, 1), (0, 2), (1, 2)] {
        connect(&n[i].bg, &n[j].bg);
    }
    n[0].round().unwrap();
    let id = n[0].b.local.keys().next().unwrap().clone();
    let a = peer(n[0].bg.id());
    for i in 1..3 {
        n[i].round().unwrap();
        n[i].ex.command(Command::Get(Key { device: a.clone(), id: id.clone() }));
        n[i].round().unwrap();
    }
    for _ in 0..3 {
        for x in &mut n {
            x.round().unwrap();
        }
    }
    Tri { _d: d, src, n, id }
}
impl Tri {
    /// Only these two are awake.
    fn only(&mut self, i: usize, j: usize) {
        for (x, y) in [(i, j), (j, i)] {
            let p = self.n[y].bg.id();
            let bg = self.n[x].bg.clone();
            self.n[x].ex.turn(&bg, vec![p], None, || unreachable!());
        }
    }
    fn path(&self, i: usize) -> PathBuf {
        self.n[i].b.local[&self.id].path.clone()
    }
}
#[test]
fn r04_three_false_conflict() {
    let mut t = tri();
    set(&t.src, "one");
    t.only(0, 2);
    for _ in 0..2 {
        t.n[0].round().unwrap();
        t.n[2].round().unwrap();
    }
    set(&t.src, "two");
    t.only(0, 1);
    for _ in 0..2 {
        t.n[0].round().unwrap();
        t.n[1].round().unwrap();
    }
    t.only(1, 2);
    t.n[2].round().unwrap();
    t.n[1].round().unwrap();
    for n in &t.n {
        assert!(n.b.pairs.values().all(|p| p.conflict.is_none()))
    }
    assert_eq!(scene(&t.path(2)), "two");
}
#[test]
fn r04b_three_undo_echo() {
    let mut t = tri();
    set(&t.src, "bad");
    t.only(0, 2);
    for _ in 0..2 {
        t.n[0].round().unwrap();
        t.n[2].round().unwrap();
    }
    t.only(1, 2);
    t.n[1].round().unwrap();
    set(&t.src, "hello");
    t.only(0, 1);
    t.n[0].round().unwrap();
    assert_eq!(scene(&t.src), "hello");
}
#[test]
fn r18_overridden_registry_package() {
    let d = tempdir().unwrap();
    let p = d.path().join("S");
    fixture(&p);
    fs::write(p.join("Packages/manifest.json"), r#"{"dependencies":{"embedded":"1.0.0"}}"#).unwrap();
    fs::write(
        p.join("Packages/packages-lock.json"),
        r#"{"dependencies":{"embedded":{"version":"file:embedded","depth":0,"source":"embedded","dependencies":{}}}}"#,
    )
    .unwrap();
    let mut item = None;
    assert!(scan::read_named(&p, None, &|| false, &mut item, &mut Exclusions::default()).is_ok());
}
#[test]
fn r19_same_stamp() {
    let mut t = two(|_| ());
    let copy = t.get();
    let f = t.src.join("Assets/scene");
    let at = f.metadata().unwrap().modified().unwrap();
    fs::write(&f, "HELLO").unwrap();
    fs::OpenOptions::new().write(true).open(&f).unwrap().set_modified(at).unwrap();
    for _ in 0..2 {
        t.n[0].round().unwrap();
        t.n[1].round().unwrap();
    }
    assert_eq!(scene(&copy), "HELLO");
    set(&copy, "from b");
    for _ in 0..2 {
        t.n[1].round().unwrap();
        t.n[0].round().unwrap();
    }
    assert_eq!(scene(&t.src), "from b");
}
#[test]
fn r15_clock() {
    let mut t = two(|_| ());
    t.get();
    set(&t.src, "x");
    for _ in 0..2 {
        t.n[0].round().unwrap();
        t.n[1].round().unwrap();
    }
    let b = t.pair(1).backups[0].clone();
    for p in t.n[1].b.pairs.values_mut() {
        for x in &mut p.backups {
            x.time -= 8 * 86400;
        }
    }
    t.n[1].round().unwrap();
    assert!(b.path.exists());
}

#[test]
fn three_devices_each_meeting_order_and_long_offline_return() {
    let meetings = [(0, 1), (0, 2), (1, 2)];
    for order in [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]] {
        let mut t = tri();
        t.only(0, 1);
        set(&t.src, "first edit");
        t.n[0].round().unwrap();
        t.n[1].round().unwrap();
        set(&t.path(1), "second edit");
        t.n[1].round().unwrap();
        for _ in 0..2 {
            for index in order {
                let (i, j) = meetings[index];
                t.only(i, j);
                for k in [i, j, i] {
                    t.n[k].round().unwrap();
                }
            }
        }
        for i in 0..3 {
            assert_eq!(scene(&t.path(i)), "second edit", "{order:?}");
            assert!(t.n[i].b.pairs.values().all(|p| p.conflict.is_none()));
        }
    }
}
#[test]
fn switching_branch_back_counts_as_an_edit() {
    let mut t = two(|_| ());
    let copy = t.get();
    for i in 1..=64 {
        set(&t.src, &i.to_string());
        t.n[0].round().unwrap();
    }
    t.n[1].round().unwrap();
    assert_eq!(scene(&copy), "64");
    set(&t.src, "hello");
    t.n[0].round().unwrap();
    t.n[1].round().unwrap();
    assert_eq!(scene(&copy), "hello");
    assert_eq!(scene(&t.pair(1).backups.last().unwrap().path), "64");
}

#[test]
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
fn volume_uuid_and_product_guard_the_folder_id() {
    let mut t = two(|p| fs::write(p.join("ProjectSettings/ProjectSettings.asset"), "productGUID: 0123").unwrap());
    assert!(t.n[0].b.local[&t.id].anchor.is_some());
    fs::write(t.src.join("ProjectSettings/ProjectSettings.asset"), "productGUID: 4567").unwrap();
    t.n[0].round().unwrap();
    assert!(!t.n[0].b.local[&t.id].registered);
}

#[test]
fn failed_publish_keeps_last_card_and_retries() {
    let mut t = two(|_| ());
    let card = t.n[0].b.local[&t.id].card.clone();
    set(&t.src, "changed");
    let entries = scan::read(&t.src, None, &|| false).unwrap();
    let rev = digest_entries(entries.iter().map(|s| &s.entry));
    let blocked = t.n[0].sv.host.data.join(orbiters_pictures::hex(&rev));
    fs::create_dir(&blocked).unwrap();
    t.n[0].round().unwrap();
    let rejected = &t.n[0].b.local[&t.id].card;
    assert_eq!(rejected.revision, card.revision);
    assert_eq!(rejected.version, card.version);
    assert!(rejected.error.is_some());
    fs::remove_dir(blocked).unwrap();
    t.n[0].round().unwrap();
    assert_eq!(t.n[0].b.local[&t.id].card.revision, rev);
    let mut zero = card;
    zero.revision = [0; 32];
    assert!(!zero.valid());
}

#[test]
fn exclusions_are_shown_before_get() {
    let mut t = two(|p| {
        for name in [".git", "UserSettings", "Logs", "Assets/node_modules"] {
            fs::create_dir(p.join(name)).unwrap();
        }
    });
    let row = t.n[1].ex.snapshot().unwrap().projects.remove(0);
    assert_eq!(row.state, State::Available);
    assert_eq!(row.excluded, Exclusions { git: true, user_settings: true, logs: true, node_modules: true });
    let copy = t.get();
    for name in [".git", "UserSettings", "Logs", "Assets/node_modules"] {
        assert!(!copy.join(name).exists());
    }
    assert_eq!(t.n[0].ex.snapshot().unwrap().holders[&t.id].len(), 2);
}

#[test]
fn manifest_read_is_not_a_get() {
    let t = two(|_| ());
    let card = &t.n[0].b.local[&t.id].card;
    let ask = |request| t.n[1].ex.call(t.n[0].bg.id(), request);
    ask(wire::Ask::Manifest(t.id.clone(), card.revision, 0)).unwrap();
    assert!(ask(wire::Ask::Got(t.id.clone(), card.revision)).is_err());
}

#[test]
fn disk_error_after_every_move_restores_the_original() {
    for step in 1..=6 {
        let d = tempdir().unwrap();
        let root = d.path().canonicalize().unwrap();
        let dest = root.join("Sample");
        let stage = journal::private_dir(&root).unwrap();
        fixture(&dest);
        fixture(&stage);
        for name in ["scene", "scene.meta", "other"] {
            fs::write(dest.join("Assets").join(name), "original").unwrap();
            fs::write(stage.join("Assets").join(name), "new").unwrap();
        }
        let card = super::tests::mock_card();
        let key = Key { id: card.id.clone(), device: "peer".into() };
        let folder = Folder {
            path: dest.clone(),
            identity: owned::id_of(&dest).unwrap(),
            anchor: None,
            card,
            cache: String::new(),
            count: 0,
            outside: false,
            incarnation: fresh(),
            registered: true,
        };
        let before = scan::read(&dest, None, &|| false).unwrap();
        let after: Vec<_> = scan::read(&stage, None, &|| false).unwrap().into_iter().map(|s| s.entry).collect();
        let diff = journal::Difference::between(&before, &after);
        let part = Partial { uuid: scan::volume(&stage), revision: digest(&after), path: stage.clone(), folder: owned::id_of(&stage).unwrap(), base: None };
        let job = journal::Job::update(key, &folder, &part, &before, &after, &diff).unwrap();
        let mut rolling = false;
        assert_eq!(
            job.apply(
                |at| if at == step { Err(Reason::Disk) } else { Ok(()) },
                || {
                    rolling = true;
                    Ok(())
                }
            ),
            Err(Reason::Disk)
        );
        assert!(rolling && job.untouched());
        let actual = scan::read(&dest, None, &|| false).unwrap();
        assert!(actual.iter().map(|s| &s.entry).eq(before.iter().map(|s| &s.entry)));
    }
}

#[test]
fn equal_vectors_cannot_silently_replace_different_bytes() {
    let mut t = two(|_| ());
    let copy = t.get();
    set(&copy, "different");
    let sv = t.n[1].sv.clone();
    sv.collect(&mut t.n[1].b).unwrap();
    let mut other = t.n[1].b.clone();
    other.local.get_mut(&t.id).unwrap().card.version = t.n[0].b.local[&t.id].card.version.clone();
    *sv.published.locked() = other;
    t.n[0].round().unwrap();
    assert_eq!(scene(&t.src), "hello");
    assert_eq!(scene(t.pair(0).conflict.as_ref().unwrap()), "different");
}

#[test]
fn bring_back_error_keeps_later_commands_and_ages_only_older_sets() {
    let mut t = two(|_| ());
    t.get();
    let k = Key { device: peer(t.n[0].bg.id()), id: t.id.clone() };
    t.n[1].ex.command(Command::BringBack(k.clone()));
    t.n[1].ex.command(Command::Stop(k.clone()));
    t.n[1].round().unwrap();
    assert!(t.pair(1).stopped);
    assert_eq!(t.pair(1).recovery_error, Some(Reason::Missing));
    t.n[1].ex.command(Command::Follow(k, true));
    t.n[1].round().unwrap();
    for change in ["one", "two"] {
        set(&t.src, change);
        t.n[0].round().unwrap();
        t.n[1].round().unwrap();
    }
    let old = t.pair(1).backups.clone();
    assert_eq!(old.len(), 2);
    journal::expire(&mut t.n[1].b, Duration::from_secs(6 * 86400));
    assert!(old.iter().all(|v| v.path.exists()));
    journal::expire(&mut t.n[1].b, Duration::from_secs(86400));
    assert!(!old[0].path.exists());
    assert!(old[1].path.exists());
}

#[path = "second.rs"]
mod second;

#[path = "third.rs"]
mod third;
#[cfg(windows)]
#[path = "windows.rs"]
mod windows;
