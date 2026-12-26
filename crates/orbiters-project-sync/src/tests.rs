use super::*;
use tempfile::tempdir;

pub(crate) fn fixture(root: &Path) {
    for sub in ["Assets", "Packages/embedded", "ProjectSettings", "Library", "Temp"] {
        fs::create_dir_all(root.join(sub)).unwrap();
    }
    for (name, data) in [
        ("ProjectSettings/ProjectVersion.txt", "m_EditorVersion: 2022.3.22f1\n"),
        ("ProjectSettings/ProjectSettings.asset", "PlayerSettings:\n"),
        ("Packages/manifest.json", r#"{"dependencies":{}}"#),
        ("Packages/vpm-manifest.json", r#"{"dependencies":{"embedded":{"version":"1.0.0"}},"locked":{"embedded":{"version":"1.0.0"}}}"#),
        ("Packages/embedded/package.json", r#"{"name":"embedded","version":"1.0.0","url":"https://unavailable.invalid"}"#),
        ("Packages/embedded/data", "installed"),
        ("Assets/scene", "hello"),
        ("Library/cache", "excluded"),
    ] {
        fs::write(root.join(name), data).unwrap();
    }
}
#[test]
fn portable_payload_preserves_installed_and_declared_packages() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("Sample");
    fixture(&root);
    fs::create_dir(dir.path().join("outside")).unwrap();
    fs::write(dir.path().join("outside/package.json"), r#"{"name":"extra","version":"2.0.0"}"#).unwrap();
    fs::write(root.join("Packages/manifest.json"), r#"{"dependencies":{"extra":"file:../../outside"}}"#).unwrap();
    let set = scan::read(&root, None, &|| false).unwrap();
    let has = |p: &str| set.iter().any(|e| e.entry.file.rel == p);
    assert!(has("Packages/embedded/data") && has("Packages/extra/package.json"));
    assert!(!has("Library/cache"));
}

#[test]
#[ignore = "creates 100,000 disposable files"]
fn hundred_thousand() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("Sample");
    fixture(&path);
    for n in 0..100 {
        let folder = path.join("Assets").join(n.to_string());
        fs::create_dir(&folder).unwrap();
        for m in 0..1000 {
            fs::write(folder.join(m.to_string()), b"fixture").unwrap();
        }
    }
    let start = Instant::now();
    let first = scan::read(&path, None, &|| false).unwrap();
    let cold = start.elapsed();
    let start = Instant::now();
    fs::write(path.join("Assets/0/0"), b"changed").unwrap();
    let second = scan::read(&path, Some(&first), &|| false).unwrap();
    assert_eq!(first.iter().zip(&second).filter(|(a, b)| a.entry != b.entry).count(), 1);
    eprintln!("{} entries cold {:?} one edit {:?}", first.len(), cold, start.elapsed());
}

use orbiters_link::{
    device_id_of,
    memory::{FixedCost, MemoryBoard, MemoryPeers, NoBlobs},
    Bind, Config,
};
use std::sync::atomic::{AtomicBool, Ordering};

pub(crate) fn host(root: PathBuf, list: Arc<Mutex<Vec<PathBuf>>>, fail: Arc<AtomicBool>) -> Host {
    let vcc = root.join("vcc");
    let registered = list.clone();
    let before = vcc.clone();
    let dest = root.join("projects");
    fs::create_dir_all(&dest).unwrap();
    Host {
        age_retired: Arc::new(|_| ()),
        keeps: Arc::new(|_, _| false),
        data: root.join("data"),
        destination: dest,
        key: [42; 32],
        list: Arc::new(move || list.locked().iter().map(|p| Local { path: p.clone(), hidden: true, cover_jpeg: String::new() }).collect()),
        register: Arc::new(move |path| {
            if orbiters_projects::gallery::add(&vcc, path).is_err() {
                return false;
            }
            if !registered.locked().contains(&path.to_owned()) {
                registered.locked().push(path.into())
            }
            true
        }),
        restore: Arc::new(move |path, _| {
            assert!(orbiters_projects::gallery::lists(&before, path), "listed before restore");
            !fail.load(Ordering::Acquire) && templates::shared_dependencies_complete(path).unwrap()
        }),
        room: Arc::new(size::room),
        current: Arc::new(|| true),
        playing: Arc::new(|| false),
        wake: Arc::new(|| {}),
    }
}
pub(crate) fn start(board: &Arc<MemoryBoard>, root: &Path, seed: u8, other: u8, ex: Option<&Exchange>) -> Arc<Background> {
    let mut cfg = Config::new([seed; 32], root.join(seed.to_string()));
    cfg.bind = Bind::Loopback;
    cfg.lan_discovery = false;
    cfg.port_mapping = false;
    Arc::new(
        Background::start(
            cfg,
            MemoryPeers::new([device_id_of(&[other; 32])]),
            board.device(device_id_of(&[seed; 32])),
            Arc::new(NoBlobs),
            Arc::new(FixedCost::default()),
            ex.map_or_else(Handlers::new, |s| s.handlers(Handlers::new())),
        )
        .unwrap(),
    )
}
pub(crate) fn connect(a: &Background, b: &Background) {
    let until = Instant::now() + Duration::from_secs(30);
    while !matches!(a.status().borrow().peers.get(&b.id()), Some(PeerPath::Direct { .. }))
        || !matches!(b.status().borrow().peers.get(&a.id()), Some(PeerPath::Direct { .. }))
    {
        assert!(Instant::now() < until);
        a.signalling_changed();
        b.signalling_changed();
        // Open only the pair being set up. Dialling all three nodes from
        // both ends simultaneously races the link's duplicate dial handling.
        a.dial_back(b.id(), orbiters_link::wire::ALPN_RPC);
        std::thread::sleep(Duration::from_millis(100));
    }
}
#[test]
fn direct_project_lifecycle() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let original = root.join("Sample");
    fixture(&original);
    fs::create_dir(root.join("outside")).unwrap();
    fs::write(root.join("outside/package.json"), r#"{"name":"extra","version":"2.0.0"}"#).unwrap();
    fs::write(original.join("Packages/manifest.json"), r#"{"dependencies":{"extra":"file:../../outside"}}"#).unwrap();
    fs::write(original.join("Packages/packages-lock.json"), r#"{"dependencies":{"extra":{"version":"file:../../outside","source":"local"}}}"#).unwrap();
    fs::write(original.join("Assets/large"), vec![19; 2 << 20]).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::write(original.join("Assets/tool"), b"tool").unwrap();
        fs::set_permissions(original.join("Assets/tool"), fs::Permissions::from_mode(0o555)).unwrap();
    }
    let (a, b) = (Exchange::default(), Exchange::default());
    let board = MemoryBoard::new();
    let sender = start(&board, &root, 1, 2, Some(&a));
    let receiver = start(&board, &root, 2, 1, Some(&b));
    connect(&sender, &receiver);
    let lease = Some(Instant::now() + Duration::from_secs(60));
    let fail = Arc::new(AtomicBool::new(true));
    let available = Arc::new(Mutex::new(vec![original.clone()]));
    let local = Arc::new(Mutex::new(vec![]));
    let one = a.attach(&sender, vec![receiver.id()], lease, host(root.join("a"), available.clone(), Default::default()));
    let two = b.attach(&receiver, vec![sender.id()], lease, host(root.join("b"), local.clone(), fail.clone()));
    let (mut aa, mut bb) = (Book::default(), Book::default());
    one.round(&a, &mut aa, true).unwrap();
    two.round(&b, &mut bb, true).unwrap();
    let card = bb.remote[&peer(sender.id())][0].clone();
    assert!(card.hidden && card.bytes.unwrap() > 2 << 20);
    assert!(local.locked().is_empty(), "list alone is not consent to copy");
    let k = Key { device: peer(sender.id()), id: card.id.clone() };
    let tag = k.tag();
    b.command(Command::Get(k.clone()));
    two.round(&b, &mut bb, true).unwrap();
    assert_eq!(bb.pairs[&tag].issue, Some(Reason::Restore));
    let copy = bb.pairs[&tag].destination.clone().unwrap();
    assert!(orbiters_projects::gallery::lists(&root.join("b/vcc"), &copy));
    assert_eq!(fs::read(copy.join("Packages/embedded/data")).unwrap(), b"installed");
    assert!(copy.join("Packages/extra/package.json").is_file());
    assert!(!copy.join("Library/cache").exists());
    assert_eq!(fs::read(copy.join("Assets/large")).unwrap(), vec![19; 2 << 20]);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(copy.join("Assets/tool").metadata().unwrap().permissions().mode() & 0o777, 0o555);
    }
    assert!(fs::read_to_string(copy.join("Packages/manifest.json")).unwrap().contains("file:extra"));
    assert!(fs::read_to_string(copy.join("Packages/packages-lock.json")).unwrap().contains("file:extra"));
    fail.store(false, Ordering::Release);
    b.command(Command::Get(k.clone()));
    two.round(&b, &mut bb, true).unwrap();
    assert_eq!(bb.pairs[&tag].issue, None);
    one.round(&a, &mut aa, true).unwrap();
    assert!(aa.pairs.values().any(|p| p.common == Some(card.revision)));
    fs::create_dir(copy.join(".git")).unwrap();
    fs::write(copy.join(".git/keep"), b"private").unwrap();
    let untouched = owned::id_of(&copy.join("Packages/embedded/data")).unwrap();
    fs::write(original.join("Assets/scene"), "forward").unwrap();
    one.round(&a, &mut aa, true).unwrap();
    two.round(&b, &mut bb, true).unwrap();
    assert_eq!(fs::read(copy.join("Assets/scene")).unwrap(), b"forward", "issue {:?}", bb.pairs[&tag].issue);
    assert!(copy.join(".git/keep").exists());
    assert_eq!(owned::id_of(&copy.join("Packages/embedded/data")).unwrap(), untouched);

    let backup = bb.pairs[&tag].backups.last().unwrap();
    assert_eq!(fs::read(backup.path.join("Assets/scene")).unwrap(), b"hello");
    two.round(&b, &mut bb, true).unwrap();
    one.round(&a, &mut aa, true).unwrap();
    fs::write(copy.join("Assets/scene"), "reverse").unwrap();
    two.round(&b, &mut bb, true).unwrap();
    one.round(&a, &mut aa, true).unwrap();
    assert_eq!(fs::read(original.join("Assets/scene")).unwrap(), b"reverse");
    assert!(!original.join("Packages/extra").exists());
    for name in ["manifest.json", "packages-lock.json"] {
        assert!(fs::read_to_string(original.join("Packages").join(name)).unwrap().contains("file:../../outside"));
    }
    one.round(&a, &mut aa, true).unwrap();
    two.round(&b, &mut bb, true).unwrap();
    fs::write(original.join("Assets/scene"), "a edit").unwrap();
    fs::write(copy.join("Assets/scene"), "b edit").unwrap();
    one.round(&a, &mut aa, true).unwrap();
    two.round(&b, &mut bb, true).unwrap();
    one.round(&a, &mut aa, true).unwrap();
    let conflict = bb.pairs[&tag].conflict.as_ref().unwrap();
    assert_eq!(fs::read(conflict.join("Assets/scene")).unwrap(), b"a edit");
    assert_eq!(fs::read(copy.join("Assets/scene")).unwrap(), b"b edit");
    assert_eq!(fs::read(original.join("Assets/scene")).unwrap(), b"a edit");
    assert!(aa.pairs.values().any(|v| v.conflict.is_some()));
    b.command(Command::KeepBoth(k.clone()));
    two.round(&b, &mut bb, true).unwrap();
    assert!(bb.pairs[&tag].stopped && bb.pairs[&tag].conflict.is_none());
    b.command(Command::BringBack(k.clone()));
    two.round(&b, &mut bb, true).unwrap();
    let recovered = local.locked().iter().find(|p| fs::read(p.join("Assets/scene")).unwrap() == b"hello").cloned().unwrap();
    let restored: Vec<_> = scan::read(&recovered, None, &|| false).unwrap().into_iter().map(|s| s.entry).collect();
    assert_eq!(digest(&restored), card.revision);
    available.locked().retain(|p| *p != original);
    one.round(&a, &mut aa, true).unwrap();
    two.round(&b, &mut bb, true).unwrap();
    assert_eq!(bb.pairs[&tag].issue, Some(Reason::Missing));
    assert!(copy.is_dir());
    let saved = two.store.load().unwrap();
    assert_eq!(saved.pairs[&tag].destination, Some(copy));
    a.stop();
    b.stop();
}

#[test]
fn old_link_and_expired_lease_are_harmless() {
    let dir = tempdir().unwrap();
    let ex = Exchange::default();
    let board = MemoryBoard::new();
    let a = start(&board, dir.path(), 3, 4, Some(&ex));
    let old = start(&board, dir.path(), 4, 3, None);
    connect(&a, &old);
    ex.attach(&a, vec![old.id()], Some(Instant::now() + Duration::from_secs(30)), host(dir.path().into(), Default::default(), Default::default()));
    assert_eq!(ex.list(old.id()), Err(Reason::Update));
    ex.turn(&a, vec![old.id()], Some(Instant::now()), || unreachable!());
    assert_eq!(ex.list(old.id()), Err(Reason::Offline));
    ex.stop();
}

pub(crate) fn mock_card() -> Card {
    Card {
        id: fresh(),
        name: "Sample".into(),
        unity: "2022.3.22f1".into(),
        kind: discovery::Kind::Unity,
        hidden: false,
        modified: 0,
        bytes: Some(100),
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
    }
}
#[test]
fn hostile_and_unportable_manifests_are_refused() {
    fn file(s: &str) -> Entry {
        Entry { file: FileRef { rel: s.into(), size: 1, hash: [1; 32] }, dir: false, exec: false, readonly: false }
    }
    for bad in ["../escape", "a/../../b", "a\\b", "a:b", "LPT².txt", "COM1", "CONIN$", "/absolute", "a.", "b ", "a\0b", "a//b", "NUL", "e\u{301}", "a/./b"] {
        assert!(!scan::name(bad), "{bad:?}");
    }
    assert!(scan::name("é.txt"));
    assert_eq!(scan::validate([file("File"), file("file")].iter(), None), Err(Reason::Collision));
    assert_eq!(scan::validate([file("É"), file("é")].iter(), None), Err(Reason::Collision));
    let mut huge = file("huge");
    huge.file.size = u64::MAX;
    assert_eq!(scan::validate([huge].iter(), None), Err(Reason::TooLarge));
    assert_eq!(scan::validate([file("a"), file("a/nested")].iter(), None), Err(Reason::Invalid));
    assert_eq!(scan::validate([file("long")].iter(), Some(Path::new(&"x".repeat(256)))), Err(Reason::Name));
    let mut bad = mock_card();
    bad.count = u32::MAX;
    assert!(!bad.valid());
    bad.count = 1;
    bad.bytes = None;
    assert!(!bad.valid());
    let mut need = size::Need::default();
    need.file(120);
    assert_eq!(transfer::room(&need, None), Err(Reason::SpaceUnknown));
    assert_eq!(transfer::room(&need, Some(size::Room { unit: 4096, free: 120 })), Err(Reason::NoSpace));
}
#[test]
fn mutation_during_hash_is_never_published() {
    let dir = tempdir().unwrap();
    let path = dir.path();
    fixture(path);
    let flag = std::sync::atomic::AtomicUsize::new(0);
    fs::write(path.join("Assets/scene"), vec![2; 16 << 20]).unwrap();
    let mutating = || {
        if flag.fetch_add(1, Ordering::Relaxed) == 28 {
            fs::write(path.join("Assets/scene"), b"new").unwrap();
        }
        false
    };
    assert_eq!(scan::read(path, None, &mutating), Err(Reason::Changed));
    let cached = scan::read(path, None, &|| false).unwrap();
    fs::write(path.join("Assets/another"), "new").unwrap();
    fs::rename(path.join("Assets/another"), path.join("Assets/scene")).unwrap();
    let rechecked = scan::read(path, Some(&cached), &|| false).unwrap();
    assert_ne!(cached, rechecked, "replaced inode cannot reuse identity");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(dir.path(), path.join("Assets/escape")).unwrap();
        assert_eq!(scan::read(path, None, &|| false), Err(Reason::Link));
    }
}

#[test]
fn lock_in_another_process_blocks_publication() {
    if let Some(path) = std::env::var_os("ORBITERS_PROJECT_LOCK_FIXTURE") {
        assert_eq!(scan::closed(Path::new(&path)), Err(Reason::UnityOpen));
        return;
    }
    let dir = tempdir().unwrap();
    fixture(dir.path());
    let _hold = orbiters_projects::storage::project_lock(dir.path()).unwrap();
    assert!(std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "tests::lock_in_another_process_blocks_publication"])
        .env("ORBITERS_PROJECT_LOCK_FIXTURE", dir.path())
        .status()
        .unwrap()
        .success());
}
#[test]
fn interrupted_journal_recovers_after_each_rename() {
    if let Some(path) = std::env::var_os("ORBITERS_PROJECT_JOURNAL_FIXTURE") {
        let step = std::env::var("ORBITERS_PROJECT_EXIT_STEP").unwrap().parse::<usize>().unwrap();
        let host = host(path.into(), Default::default(), Default::default());
        let b = Store::new(&host).load().unwrap();
        b.journal
            .unwrap()
            .apply(
                |at| {
                    if at == step {
                        std::process::exit(19)
                    }
                    Ok(())
                },
                || panic!("ordinary replay must finish"),
            )
            .unwrap();
        return;
    }
    for step in 0.. {
        let dir = tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let host = host(root.clone(), Default::default(), Default::default());
        let store = Store::new(&host);
        let dest = root.join("Sample");
        let stage = journal::private_dir(&root).unwrap();
        fixture(&stage);
        fixture(&dest);
        fs::remove_dir_all(stage.join("Temp")).unwrap();
        fs::remove_dir_all(stage.join("Library")).unwrap();
        fs::create_dir(dest.join("Assets/.git")).unwrap();
        fs::write(dest.join("Assets/.git/history"), b"private").unwrap();
        fs::write(stage.join("Assets/scene"), b"new").unwrap();
        fs::write(stage.join("Packages/embedded/data"), b"updated").unwrap();
        let card = mock_card();
        let key = Key { id: card.id.clone(), device: "peer".into() };
        let folder = Folder {
            anchor: None,
            path: dest.clone(),
            identity: owned::id_of(&dest).unwrap(),
            card: card.clone(),
            cache: String::new(),
            count: 0,
            outside: false,
            incarnation: fresh(),
            registered: true,
        };
        fs::write(dest.join("Assets/scene.meta"), "old meta").unwrap();
        fs::write(stage.join("Assets/scene.meta"), "new meta").unwrap();
        fs::create_dir(dest.join("Assets/was-folder")).unwrap();
        fs::write(dest.join("Assets/was-folder/item"), "inside").unwrap();
        fs::write(stage.join("Assets/was-folder"), "file").unwrap();
        fs::write(dest.join("Assets/was-file"), "file").unwrap();
        fs::create_dir(stage.join("Assets/was-file")).unwrap();
        fs::write(stage.join("Assets/was-file/item"), "inside").unwrap();
        let before = scan::read(&dest, None, &|| false).unwrap();
        let after: Vec<_> = scan::read(&stage, None, &|| false).unwrap().into_iter().map(|s| s.entry).collect();
        let diff = journal::Difference::between(&before, &after);
        let partial = Partial {
            uuid: scan::volume(&stage),
            base: Some(folder.card.revision),
            revision: digest(&after),
            folder: owned::id_of(&stage).unwrap(),
            path: stage,
        };
        let job = journal::Job::update(key.clone(), &folder, &partial, &before, &after, &diff).unwrap();
        let steps = job.steps();
        assert!(steps >= 10);
        if step > steps {
            return;
        }
        let mut book = Book::default();
        book.remote.insert(key.device.clone(), vec![card]);
        book.journal = Some(job);
        store.save(&book).unwrap();
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "tests::interrupted_journal_recovers_after_each_rename"])
            .env("ORBITERS_PROJECT_JOURNAL_FIXTURE", &root)
            .env("ORBITERS_PROJECT_EXIT_STEP", step.to_string())
            .output()
            .unwrap();
        assert_eq!(child.status.code(), Some(19), "step {step}: {}", String::from_utf8_lossy(&child.stdout));
        let job = store.load().unwrap().journal.unwrap();
        if step == 0 {
            assert_eq!(scan::read(&dest, None, &|| false).unwrap(), before);
        }
        if step > 0 {
            // Real restart path, no Host callbacks, link, sign-in or settings.
            Store::new(&host).recover_pending().unwrap();
            let recovered = store.load().unwrap();
            assert!(recovered.journal.is_none() && recovered.pending.is_empty());
            let actual: Vec<_> = scan::read(&dest, None, &|| false).unwrap().into_iter().map(|s| s.entry).collect();
            assert_eq!(actual, after, "offline startup at step {step}");
            assert_eq!(fs::read(job.old.unwrap().path.join("Assets/scene")).unwrap(), b"hello");
            continue;
        }
        job.apply(|_| Ok(()), || panic!("unexpected rollback")).unwrap_or_else(|e| panic!("step {step} {e:?}"));
        let actual: Vec<_> = scan::read(&dest, None, &|| false).unwrap().into_iter().map(|s| s.entry).collect();
        assert_eq!(actual, after, "step {step}");
        job.apply(|_| Ok(()), || panic!("replay rollback")).unwrap();
        let old = job.old.unwrap();
        assert_eq!(fs::read(old.path.join("Assets/scene")).unwrap(), b"hello");
        for i in diff.removed {
            let e = &before[i].entry;
            if !e.dir {
                assert_eq!(fsx::hash_file(&old.path.join(&e.file.rel)).unwrap(), e.file.hash);
            }
        }
        assert!(!old.path.join("Packages/manifest.json").exists());
        assert_eq!(fs::read(dest.join("Assets/scene")).unwrap(), b"new");
        assert_eq!(fs::read(dest.join("Packages/embedded/data")).unwrap(), b"updated");
        assert_eq!(fs::read(dest.join("Assets/.git/history")).unwrap(), b"private");
        assert_eq!(fs::read(dest.join("Library/cache")).unwrap(), b"excluded");
    }
    panic!("journal did not terminate")
}

#[test]
fn no_space_stop_resume_and_unplugged_disk() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let src = root.join("Source");
    fixture(&src);
    let bytes = vec![11; 2 << 20];
    fs::write(src.join("Assets/0"), &bytes).unwrap();
    let (a, b) = (Exchange::default(), Exchange::default());
    let board = MemoryBoard::new();
    let sender = start(&board, &root, 7, 8, Some(&a));
    let receiver = start(&board, &root, 8, 7, Some(&b));
    connect(&sender, &receiver);
    let lease = Some(Instant::now() + Duration::from_secs(60));
    let one = a.attach(&sender, vec![receiver.id()], lease, host(root.join("a"), Arc::new(Mutex::new(vec![src.clone()])), Default::default()));
    let mut machine = host(root.join("b"), Default::default(), Default::default());
    let enough = Arc::new(AtomicBool::new(false));
    let flag = enough.clone();
    machine.room = Arc::new(move |path| if flag.load(Ordering::Acquire) { size::room(path) } else { Some(size::Room { unit: 4096, free: 0 }) });
    let stop = Arc::new(AtomicBool::new(true));
    let event = b.clone();
    machine.wake = Arc::new(move || {
        if let Some(p) =
            event.snapshot().and_then(|v| v.projects.into_iter().find(|p| matches!(p.state, State::Copying { bytes,total } if bytes>0 && bytes<total)))
        {
            if stop.swap(false, Ordering::AcqRel) {
                event.command(Command::Stop(p.key));
            }
        }
    });
    let two = b.attach(&receiver, vec![sender.id()], lease, machine);
    let (mut aa, mut bb) = (Book::default(), Book::default());
    one.round(&a, &mut aa, true).unwrap();
    two.round(&b, &mut bb, true).unwrap();
    let k = b.snapshot().unwrap().projects[0].key.clone();
    b.command(Command::Get(k.clone()));
    two.round(&b, &mut bb, false).unwrap();
    assert_eq!(bb.pairs[&k.tag()].issue, Some(Reason::NoSpace));
    assert_eq!(fs::read_dir(&two.host.destination).unwrap().count(), 0);
    enough.store(true, Ordering::Release);
    two.round(&b, &mut bb, false).unwrap();
    let partial = bb.pairs[&k.tag()].partial.clone().unwrap();
    assert!(partial.path.is_dir());
    let received = partial.path.join("Assets/0").metadata().unwrap().len();
    assert!(received > 0 && received < bytes.len() as u64);
    two.round(&b, &mut bb, false).unwrap();
    assert!(bb.pairs[&k.tag()].stopped);
    assert!(!two.host.destination.join("Source").exists());
    b.command(Command::Get(k.clone()));
    two.round(&b, &mut bb, true).unwrap();
    let dest = bb.pairs[&k.tag()].destination.clone().unwrap();
    assert_eq!(owned::id_of(&dest).unwrap(), partial.folder);
    assert_eq!(fs::read(dest.join("Assets/0")).unwrap(), bytes);
    one.round(&a, &mut aa, true).unwrap();
    fs::rename(&src, root.join("Unplugged")).unwrap();
    one.round(&a, &mut aa, true).unwrap();
    two.round(&b, &mut bb, true).unwrap();
    assert!(bb.pairs[&k.tag()].stopped);
    assert_eq!(bb.pairs[&k.tag()].issue, Some(Reason::Missing));
    assert!(dest.join("Assets/0").exists());
    a.stop();
    b.stop();
}

#[test]
#[ignore = "full loopback copy and change of 100,000 small files"]
fn large_loopback() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let original = root.join("Sample");
    fixture(&original);
    for n in 0..100 {
        let folder = original.join("Assets").join(n.to_string());
        fs::create_dir(&folder).unwrap();
        for m in 0..1000 {
            fs::write(folder.join(m.to_string()), b"fixture").unwrap();
        }
    }
    let (a, b) = (Exchange::default(), Exchange::default());
    let board = MemoryBoard::new();
    let sender = start(&board, &root, 1, 2, Some(&a));
    let receiver = start(&board, &root, 2, 1, Some(&b));
    connect(&sender, &receiver);
    let lease = Some(Instant::now() + Duration::from_secs(360));
    let one = a.attach(&sender, vec![receiver.id()], lease, host(root.join("a"), Arc::new(Mutex::new(vec![original.clone()])), Default::default()));
    let two = b.attach(&receiver, vec![sender.id()], lease, host(root.join("b"), Default::default(), Default::default()));
    let (mut aa, mut bb) = (Book::default(), Book::default());
    let start = Instant::now();
    one.round(&a, &mut aa, true).unwrap();
    two.round(&b, &mut bb, true).unwrap();
    eprintln!("scan and publish {:?}", start.elapsed());
    let key = b.snapshot().unwrap().projects[0].key.clone();
    b.command(Command::Get(key.clone()));
    let start = Instant::now();
    two.round(&b, &mut bb, false).unwrap();
    assert_eq!(bb.pairs[&key.tag()].issue, None);
    let copy = bb.pairs[&key.tag()].destination.clone().unwrap();
    assert_eq!(fs::read(copy.join("Assets/99/999")).unwrap(), b"fixture");
    let old = one.served.load(Ordering::Acquire);
    assert!(old >= 700000);
    eprintln!("get {:?}, file bytes {old}", start.elapsed());
    let identities = || {
        let mut files = Vec::new();
        for rel in [
            "Packages/manifest.json",
            "Packages/vpm-manifest.json",
            "Packages/embedded/package.json",
            "Packages/embedded/data",
            "ProjectSettings/ProjectVersion.txt",
            "ProjectSettings/ProjectSettings.asset",
            "Assets/scene",
        ] {
            let path = copy.join(rel);
            files.push((owned::id_of(&path).unwrap(), fsx::mtime_ns(&path.metadata().unwrap())));
        }
        for n in 0..100 {
            for m in 0..1000 {
                if n == 0 && m == 0 {
                    continue;
                }
                let path = copy.join(format!("Assets/{n}/{m}"));
                files.push((owned::id_of(&path).unwrap(), fsx::mtime_ns(&path.metadata().unwrap())));
            }
        }
        files
    };
    let unchanged = identities();
    assert_eq!(unchanged.len(), 100_006);
    let writes = || one.store.written.load(Ordering::Acquire) + two.store.written.load(Ordering::Acquire);
    let initial = writes();
    let staged = two.staged.load(Ordering::Acquire);
    let start = Instant::now();
    fs::write(original.join("Assets/0/0"), b"changed").unwrap();
    one.round(&a, &mut aa, true).unwrap();
    eprintln!("follow sender {:?}", start.elapsed());
    two.round(&b, &mut bb, true).unwrap();
    assert_eq!(bb.pairs[&key.tag()].issue, None);
    assert_eq!(fs::read(copy.join("Assets/0/0")).unwrap(), b"changed");
    let delta = one.served.load(Ordering::Acquire) - old;
    assert_eq!(delta, 7);
    let written = two.staged.load(Ordering::Acquire) - staged;
    assert_eq!(written, 7);
    eprintln!("follow {:?}, file bytes {delta}, staged {written}, metadata bytes {}", start.elapsed(), writes() - initial);
    assert_eq!(bb.pairs[&key.tag()].backups.last().unwrap().bytes, 7);
    assert!(identities() == unchanged, "a file changed identity or time");

    a.stop();
    b.stop();
}

#[test]
fn a_received_reference_must_not_republish_a_local_folder() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("Sample");
    fixture(&root);
    fs::create_dir(dir.path().join("private")).unwrap();
    fs::write(root.join("Packages/manifest.json"), br#"{"dependencies":{"bad":"file:../../private"}}"#).unwrap();
    assert_eq!(transfer::audit(&root), Err(Reason::Package));
}

#[test]
#[cfg(target_os = "macos")]
#[ignore = "one million temporary files and ten minutes at idle, run this test alone"]
fn ten_quiet_projects() {
    fn cpu() -> f64 {
        // SAFETY: getrusage fills a valid rusage for this process.
        unsafe {
            let mut r = std::mem::zeroed::<libc::rusage>();
            assert_eq!(libc::getrusage(libc::RUSAGE_SELF, &mut r), 0);
            let seconds = |v: libc::timeval| v.tv_sec as f64 + v.tv_usec as f64 / 1e6;
            seconds(r.ru_utime) + seconds(r.ru_stime)
        }
    }
    fn rss_kib() -> u64 {
        let out = std::process::Command::new("ps").args(["-o", "rss=", "-p", &std::process::id().to_string()]).output().unwrap();
        String::from_utf8(out.stdout).unwrap().trim().parse().unwrap()
    }
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let mut list = Vec::new();
    for n in 0..10 {
        assert!(size::free_space(&root).unwrap() > 8 << 30);
        let path = root.join(format!("Sample{n}"));
        fixture(&path);
        for i in 0..100 {
            let folder = path.join("Assets").join(i.to_string());
            fs::create_dir(&folder).unwrap();
            for j in 0..1000 {
                fs::File::create_new(folder.join(j.to_string())).unwrap();
            }
        }
        list.push(path);
    }
    eprintln!("built 10 projects");
    let (a, b) = (Exchange::default(), Exchange::default());
    let board = MemoryBoard::new();
    let sender = start(&board, &root, 1, 2, Some(&a));
    let receiver = start(&board, &root, 2, 1, Some(&b));
    connect(&sender, &receiver);
    let lease = || Some(Instant::now() + Duration::from_secs(360));
    let polls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let calls = polls.clone();
    a.turn(&sender, vec![receiver.id()], lease(), || {
        let mut h = host(root.join("a"), Arc::new(Mutex::new(list)), Default::default());
        let list = h.list;
        h.list = Arc::new(move || {
            calls.fetch_add(1, Ordering::Relaxed);
            list()
        });
        h
    });
    b.turn(&receiver, vec![sender.id()], lease(), || host(root.join("b"), Default::default(), Default::default()));
    let refresh = || {
        a.turn(&sender, vec![receiver.id()], lease(), || unreachable!());
        b.turn(&receiver, vec![sender.id()], lease(), || unreachable!());
    };
    let wait = Instant::now();
    loop {
        std::thread::sleep(Duration::from_secs(5));
        assert!(wait.elapsed().as_secs() < 1200 && size::free_space(&root).unwrap() > 8 << 30);
        refresh();
        let view = b.snapshot().unwrap();
        if view.projects.len() == 10 && view.projects.iter().all(|p| p.online && p.state == State::Available) {
            break;
        }
    }
    let before = polls.load(Ordering::Relaxed);
    let mut samples = vec![rss_kib()];
    let start = Instant::now();
    let initial = cpu();
    eprintln!("starting idle measurement");
    for i in 1..=60 {
        std::thread::sleep((Duration::from_secs(i * 10)).saturating_sub(start.elapsed()));
        refresh();
        assert!(size::free_space(&root).unwrap() > 8 << 30);
        assert!(b.snapshot().unwrap().projects.iter().all(|p| p.online && p.state == State::Available));
        samples.push(rss_kib());
        if i % 6 == 0 {
            eprintln!("minute {} cpu {:.3}s rss {} KiB", i / 6, cpu() - initial, samples.last().unwrap());
        }
    }
    let seconds = cpu() - initial;
    let elapsed = start.elapsed().as_secs_f64();
    let turns = polls.load(Ordering::Relaxed) - before;
    eprintln!(
        "idle {elapsed:.3}s, CPU {seconds:.4}s = {:.4}% one core, RSS {}..{} KiB, {} lists",
        seconds * 100. / elapsed,
        samples.iter().min().unwrap(),
        samples.iter().max().unwrap(),
        turns
    );
    assert!(turns >= 9);
    a.stop();
    b.stop();
}

#[test]
fn three_rounds_preserve_local_references_case_and_replaced_directories() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let original = root.join("Sample");
    fixture(&original);
    let outside = root.join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("package.json"), br#"{"name":"extra","version":"2.0.0"}"#).unwrap();
    fs::write(outside.join("source"), b"original").unwrap();
    fs::write(original.join("Packages/manifest.json"), br#"{"dependencies":{"extra":"file:../../outside"}}"#).unwrap();
    fs::write(original.join("Packages/packages-lock.json"), br#"{"dependencies":{"extra":{"version":"file:../../outside","source":"local"}}}"#).unwrap();
    fs::write(
        original.join("Packages/vpm-manifest.json"),
        br#"{"dependencies":{"extra":{"version":"file:../../outside"}},"locked":{"extra":{"version":"2.0.0"}}}"#,
    )
    .unwrap();
    fs::write(original.join("Assets/A.png"), "image").unwrap();
    fs::write(original.join("Assets/A.png.meta"), "meta").unwrap();
    fs::write(original.join("Assets/e\u{301}.png"), "decomposed").unwrap();
    fs::write(original.join("Assets/independent"), vec![2; 2 << 20]).unwrap();
    let (a, b) = (Exchange::default(), Exchange::default());
    let board = MemoryBoard::new();
    let sender = start(&board, &root, 1, 2, Some(&a));
    let receiver = start(&board, &root, 2, 1, Some(&b));
    connect(&sender, &receiver);
    let lease = Some(Instant::now() + Duration::from_secs(120));
    let one = a.attach(&sender, vec![receiver.id()], lease, host(root.join("a"), Arc::new(Mutex::new(vec![original.clone()])), Default::default()));
    let limited = Arc::new(AtomicBool::new(false));
    let limit = limited.clone();
    let mut machine = host(root.join("b"), Default::default(), Default::default());
    machine.room =
        Arc::new(move |p| if limit.load(Ordering::Acquire) { Some(size::Room { unit: 4096, free: (1 << 30) + (128 << 10) }) } else { size::room(p) });
    let two = b.attach(&receiver, vec![sender.id()], lease, machine);
    let (mut aa, mut bb) = (Book::default(), Book::default());
    one.round(&a, &mut aa, true).unwrap();
    two.round(&b, &mut bb, true).unwrap();
    let k = b.snapshot().unwrap().projects[0].key.clone();
    let tag = k.tag();
    let back = Key { device: peer(receiver.id()), id: k.id.clone() }.tag();
    b.command(Command::Get(k.clone()));
    two.round(&b, &mut bb, true).unwrap();
    let copy = bb.pairs[&tag].destination.clone().unwrap();
    assert_eq!(bb.pairs[&tag].issue, None);
    one.round(&a, &mut aa, true).unwrap();
    assert_eq!(fs::read(copy.join("Assets/é.png")).unwrap(), b"decomposed");
    let documents = ["manifest.json", "packages-lock.json", "vpm-manifest.json"];
    for name in documents {
        let contents = fs::read_to_string(copy.join("Packages").join(name)).unwrap();
        assert!(contents.contains("file:extra") && !contents.contains("outside"));
    }
    let file = copy.join("Assets/independent");
    let identity = owned::id_of(&file).unwrap();
    limited.store(true, Ordering::Release);
    for round in 0..3 {
        let version = format!("outside-{round}");
        fs::write(outside.join("source"), &version).unwrap();
        fs::write(original.join("Assets/scene"), &version).unwrap();
        fs::write(original.join("Assets/e\u{301}.png"), &version).unwrap();
        if round == 0 {
            for suffix in [".png", ".png.meta"] {
                let tmp = original.join("Assets/moving");
                fs::rename(original.join(format!("Assets/A{suffix}")), &tmp).unwrap();
                fs::rename(&tmp, original.join(format!("Assets/a{suffix}"))).unwrap();
            }
        }
        let shape = original.join("Assets/shape");
        if round == 1 {
            fs::remove_file(&shape).unwrap();
            fs::create_dir(&shape).unwrap();
            fs::write(shape.join("inside"), "child").unwrap();
        } else {
            if round == 2 {
                fs::remove_dir_all(&shape).unwrap()
            }
            fs::write(&shape, "file").unwrap();
        }
        one.round(&a, &mut aa, true).unwrap();
        two.round(&b, &mut bb, true).unwrap();
        assert_eq!(bb.pairs[&tag].issue, None, "forward {round}");
        assert_eq!(fs::read_to_string(copy.join("Packages/extra/source")).unwrap(), version);
        assert_eq!(fs::read_to_string(copy.join("Assets/scene")).unwrap(), version);
        assert_eq!(fs::read_to_string(copy.join("Assets/é.png")).unwrap(), version);
        if round == 1 {
            assert_eq!(fs::read(copy.join("Assets/shape/inside")).unwrap(), b"child")
        } else {
            assert_eq!(fs::read(copy.join("Assets/shape")).unwrap(), b"file")
        }
        let names = fs::read_dir(copy.join("Assets")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect::<HashSet<_>>();
        assert!(names.contains("a.png") && names.contains("a.png.meta") && !names.contains("A.png"));
        assert_eq!(identity, owned::id_of(&file).unwrap());
        assert!(bb.pairs[&tag].backups.last().unwrap().bytes < 256);
        one.round(&a, &mut aa, true).unwrap();
        let reply = format!("reply-{round}");
        fs::write(copy.join("Assets/scene"), &reply).unwrap();
        fs::write(copy.join("Assets/é.png"), &reply).unwrap();
        for name in documents {
            let at = copy.join("Packages").join(name);
            let mut json: serde_json::Value = serde_json::from_slice(&fs::read(&at).unwrap()).unwrap();
            json["testRound"] = round.into();
            fs::write(at, serde_json::to_vec_pretty(&json).unwrap()).unwrap();
        }
        two.round(&b, &mut bb, true).unwrap();
        one.round(&a, &mut aa, true).unwrap();
        assert_eq!(aa.pairs[&back].issue, None, "back {round}");
        assert_eq!(fs::read_to_string(original.join("Assets/scene")).unwrap(), reply);
        assert_eq!(fs::read_to_string(original.join("Assets/e\u{301}.png")).unwrap(), reply);
        assert!(!original.join("Packages/extra").exists());
        for name in documents {
            let text = fs::read_to_string(original.join("Packages").join(name)).unwrap();
            assert!(text.contains("file:../../outside"));
            assert_eq!(serde_json::from_str::<serde_json::Value>(&text).unwrap()["testRound"], round);
        }
        assert_eq!(fs::read_to_string(outside.join("source")).unwrap(), version);
        two.round(&b, &mut bb, true).unwrap();
        assert_eq!(aa.pairs[&back].common, bb.pairs[&tag].common);
    }
    fs::write(copy.join("Packages/extra/source"), "remote edit").unwrap();
    two.round(&b, &mut bb, true).unwrap();
    one.round(&a, &mut aa, true).unwrap();
    assert_eq!(aa.pairs[&back].package_conflict.as_deref(), Some("extra"));
    let sibling = aa.pairs[&back].conflict.as_ref().unwrap();
    assert_eq!(fs::read(sibling.join("Packages/extra/source")).unwrap(), b"remote edit");
    assert_eq!(fs::read(outside.join("source")).unwrap(), b"outside-2");
    assert!(!original.join("Packages/extra").exists());
    assert!(fs::read_to_string(original.join("Packages/manifest.json")).unwrap().contains("file:../../outside"));
    two.round(&b, &mut bb, true).unwrap();
    let peer = b.snapshot().unwrap().projects.into_iter().find(|p| p.key == k).unwrap();
    assert_eq!(peer.state, State::Error(Reason::PackageConflict));
    assert_eq!(peer.item.as_deref(), Some("extra"));
    assert!(!peer.following);
    limited.store(false, Ordering::Release);
    fs::remove_file(file).unwrap();
    two.bring_back(&mut bb, &k).unwrap();
    assert!(bb.pairs[&tag].retained_files_only);
    assert!(bb.pairs[&tag].recovered.as_ref().unwrap().join("Assets/scene").is_file());
    assert!(bb.pairs[&tag].backups.last().unwrap().path.exists());
    a.stop();
    b.stop();
}

#[test]
fn late_edit_rolls_back_even_after_a_kill_during_undo() {
    if let Some(path) = std::env::var_os("ORBITERS_PROJECT_UNDO_FIXTURE") {
        let step = std::env::var("ORBITERS_PROJECT_EXIT_STEP").unwrap().parse::<usize>().unwrap();
        let host = host(path.into(), Default::default(), Default::default());
        let store = Store::new(&host);
        let mut book = store.load().unwrap();
        let job = book.journal.clone().unwrap();
        let before = scan::read(&job.dest, None, &|| false).unwrap();
        let edited = job.dest.join("Assets/scene.meta");
        let time = edited.metadata().unwrap().modified().unwrap();
        let _ = job.apply(
            |at| {
                if at == 0 {
                    scan::verify(&job.dest, &before, &|| false)?
                }
                if at == 2 {
                    // In-place write with the original length, identity and mtime.
                    fs::write(&edited, b"local")?;
                    fs::OpenOptions::new().write(true).open(&edited)?.set_modified(time)?;
                }
                if step != 0 && at == step {
                    std::process::exit(19)
                }
                Ok(())
            },
            || {
                book.journal.as_mut().unwrap().rollback = true;
                store.save(&book)?;
                if step == 0 {
                    std::process::exit(19)
                }
                Ok(())
            },
        );
        panic!("no collision detected or skipped a rollback step");
    }
    for cut in 0..=2 {
        let dir = tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let host = host(root.clone(), Default::default(), Default::default());
        let store = Store::new(&host);
        let dest = root.join("Sample");
        let stage = journal::private_dir(&root).unwrap();
        fixture(&stage);
        fixture(&dest);
        fs::write(dest.join("Assets/scene.meta"), b"prior").unwrap();
        for path in ["Assets/scene", "Assets/scene.meta", "Packages/embedded/data"] {
            fs::write(stage.join(path), b"after").unwrap();
        }
        let card = mock_card();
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
        let partial = Partial {
            uuid: scan::volume(&stage),
            base: Some(folder.card.revision),
            revision: digest(&after),
            folder: owned::id_of(&stage).unwrap(),
            path: stage,
        };
        let job = journal::Job::update(key, &folder, &partial, &before, &after, &diff).unwrap();
        let step = if cut == 0 { 0 } else { job.steps() * 2 - 2 + cut };
        store.save(&Book { journal: Some(job), ..Default::default() }).unwrap();
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "tests::late_edit_rolls_back_even_after_a_kill_during_undo"])
            .env("ORBITERS_PROJECT_UNDO_FIXTURE", &root)
            .env("ORBITERS_PROJECT_EXIT_STEP", step.to_string())
            .output()
            .unwrap();
        assert_eq!(child.status.code(), Some(19), "cut {cut}: {}", String::from_utf8_lossy(&child.stdout));
        let job = store.load().unwrap().journal.unwrap();
        assert!(job.rollback);
        assert_eq!(job.apply(|_| Ok(()), || unreachable!()), Err(Reason::Changed));
        let actual = scan::read(&dest, None, &|| false).unwrap();
        assert_eq!(actual.len(), before.len());
        for (now, old) in actual.iter().zip(&before) {
            if old.entry.file.rel == "Assets/scene.meta" {
                assert_eq!(fs::read(&now.path).unwrap(), b"local")
            } else {
                assert!(now.same_after_rename(old))
            }
        }
    }
}

#[test]
fn an_outside_package_declared_only_in_the_lock_stays_transitive() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("Sample");
    fixture(&root);
    let outside = dir.path().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("package.json"), br#"{"name":"extra","version":"2.0.0"}"#).unwrap();
    for lock in ["packages-lock.json", "vpm-manifest.json"] {
        let path = root.join("Packages").join(lock);
        fs::write(&path, br#"{"dependencies":{"extra":{"version":"file:../../outside"}}}"#).unwrap();
        let data = scan::read(&root, None, &|| false).unwrap();
        assert!(data.iter().any(|s| s.entry.file.rel == "Packages/extra/package.json"));
        let source = data.iter().find(|s| s.entry.file.rel == format!("Packages/{lock}")).unwrap();
        assert!(std::str::from_utf8(source.made.as_ref().unwrap()).unwrap().contains("file:extra"));
        assert!(data.iter().find(|s| s.entry.file.rel == "Packages/manifest.json").unwrap().made.is_none());
        assert_eq!(source.local.as_ref().unwrap(), &fs::read(&path).unwrap());
        fs::remove_file(&path).unwrap();
    }
}

#[test]
#[ignore = "measure publication at the 500,000 entry limit"]
fn maximum_project() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let path = root.join("Sample");
    fixture(&path);
    let initial = scan::read(&path, None, &|| false).unwrap().len();
    let mut remaining = MAX_FILES - initial - 500;
    for n in 0..500 {
        if n % 50 == 0 {
            assert!(size::free_space(&root).unwrap() > 8 << 30);
        }
        let folder = path.join("Assets").join(n.to_string());
        fs::create_dir(&folder).unwrap();
        for m in 0..remaining.min(1000) {
            fs::File::create_new(folder.join(m.to_string())).unwrap();
            remaining -= 1;
        }
    }
    let ex = Exchange::default();
    let bg = start(&MemoryBoard::new(), &root, 1, 2, Some(&ex));
    let sv = ex.attach(
        &bg,
        vec![],
        Some(Instant::now() + Duration::from_secs(1800)),
        host(root.join("a"), Arc::new(Mutex::new(vec![path.clone()])), Default::default()),
    );
    let mut b = Book::default();
    for edit in [false, true] {
        let start = Instant::now();
        if edit {
            fs::write(path.join("Assets/0/0"), b"x").unwrap();
        }
        sv.collect(&mut b).unwrap();
        let card = &b.local.values().next().unwrap().card;
        assert_eq!(card.error, None);
        assert_eq!(card.count as usize, MAX_FILES);
        eprintln!("{} entries, edit {edit}, elapsed {:?}", card.count, start.elapsed());
    }
}

/// The system says nothing of a followed project when a folder above it is moved (a Mac, `orbiters_core::folder_watch`): each look tells
/// by the folder's own identity that another one is in its place, however quiet the watch was.
#[test]
fn a_project_whose_parent_was_swapped_is_not_taken_for_the_one_in_its_place() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let path = root.join("here/Sample");
    fixture(&path);
    fixture(&root.join("there/Sample"));
    fs::write(root.join("there/Sample/Assets/other.txt"), b"another project").unwrap();
    let ex = Exchange::default();
    let bg = start(&MemoryBoard::new(), &root, 1, 2, Some(&ex));
    let sv = ex.attach(
        &bg,
        vec![],
        Some(Instant::now() + Duration::from_secs(1800)),
        host(root.join("a"), Arc::new(Mutex::new(vec![path.clone()])), Default::default()),
    );
    let mut b = Book::default();
    sv.collect(&mut b).unwrap();
    let (first, revision) = b.local.iter().map(|(id, f)| (id.clone(), f.card.revision)).next().unwrap();
    let swap = |from: &str, to: &str| fs::rename(root.join(from), root.join(to)).unwrap();
    // Gone from its place: missing at the next look.
    swap("here", "away");
    sv.collect(&mut b).unwrap();
    assert!(!b.local[&first].registered);
    swap("away", "here");
    sv.collect(&mut b).unwrap();
    assert!(b.local[&first].registered && b.local.len() == 1);
    // Another in its place: its own entry, with its own files.
    swap("here", "away");
    swap("there", "here");
    sv.collect(&mut b).unwrap();
    assert!(!b.local[&first].registered);
    assert_eq!(b.local[&first].card.revision, revision);
    let (_, other) = b.local.iter().find(|(id, _)| **id != first).unwrap();
    assert!(other.registered && other.path == path && other.card.error.is_none());
    assert_ne!(other.card.revision, revision);
}
