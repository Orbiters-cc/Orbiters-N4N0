use super::*;
fn drop_tool(p: &Path) {
    fs::create_dir_all(p.join("Assets/Tool")).unwrap();
    fs::write(p.join("Assets/Tool/x"), "x").unwrap();
}
fn swap(t: &mut Net, n: usize) {
    for _ in 0..n {
        for i in 0..2 {
            t.n[i].round().unwrap();
        }
    }
}
fn key(t: &Net, of: usize) -> Key {
    Key { device: peer(t.n[of].bg.id()), id: t.id.clone() }
}

#[test]
fn q01_deleted_folder_with_finder_file_comes_back() {
    let mut t = two(drop_tool);
    let copy = t.get();
    fs::write(copy.join("Assets/Tool/.DS_Store"), "finder").unwrap();
    for n in 0..3 {
        let _ = fs::remove_dir_all(t.src.join("Assets/Tool"));
        swap(&mut t, 3);
        assert!(!t.src.join("Assets/Tool").exists() && !copy.join("Assets/Tool").exists(), "{n}");
    }
    // the person deletes the folder, and saves something else a minute later
    let _ = fs::remove_dir_all(t.src.join("Assets/Tool"));
    t.n[0].round().unwrap();
    t.n[1].round().unwrap();
    set(&t.src, "next save on A");
    t.n[0].round().unwrap();
    t.n[1].round().unwrap();
    t.n[0].round().unwrap();

    assert_eq!(scene(&copy), "next save on A");
}
#[test]
fn q02_folder_deleted_then_restored_or_case_renamed() {
    for (what, inside) in [("git", ".git"), ("finder", ".DS_Store")] {
        let mut t = two(drop_tool);
        let copy = t.get();
        fs::write(copy.join("Assets/Tool").join(inside), "local").unwrap();
        if what == "git" {
            fs::remove_dir_all(t.src.join("Assets/Tool")).unwrap();
            swap(&mut t, 2);

            drop_tool(&t.src);
        } else {
            fs::rename(t.src.join("Assets/Tool"), t.src.join("Assets/tmp")).unwrap();
            fs::rename(t.src.join("Assets/tmp"), t.src.join("Assets/tool")).unwrap();
        }
        set(&t.src, "later work");
        for _ in 0..4 {
            swap(&mut t, 1);
        }
        assert_eq!(scene(&copy), "later work");
        assert!(t.pair(1).issue.is_none());
    }
}
#[test]
fn q03_same_edit_on_both() {
    let mut t = two(|_| ());
    let copy = t.get();
    set(&t.src, "pulled from git");
    set(&copy, "pulled from git");
    swap(&mut t, 3);

    assert!(t.n.iter().all(|d| d.list.locked().len() == 1));
    assert_eq!(t.n[0].b.local[&t.id].card.version, t.n[1].b.local[&t.id].card.version);
}
#[test]
fn q04_undo_leaves_empty_retained_set() {
    let mut t = two(|_| ());
    t.get();
    set(&t.src, "two");
    swap(&mut t, 2);
    let good = t.pair(1).backups[0].path.clone();
    set(&t.src, "three");
    t.n[0].round().unwrap();
    set(&t.src, "two");
    t.n[0].round().unwrap();
    swap(&mut t, 2);

    journal::expire(&mut t.n[1].b, Duration::from_secs(7 * 86400));
    assert!(good.exists());
    let k = key(&t, 0);
    let sv = t.n[1].sv.clone();
    sv.bring_back(&mut t.n[1].b, &k).unwrap();
    assert_eq!(scene(t.pair(1).recovered.as_ref().unwrap()), "hello");
}
#[test]
fn q05_restored_computer_keeps_saving() {
    let mut t = two(|_| ());
    let copy = t.get();
    let old = t.n[0].b.clone();
    for i in 0..5 {
        set(&t.src, &format!("week of work {i}"));
        swap(&mut t, 1);
    }

    set(&t.src, "hello");
    t.n[0].b = old;
    fs::write(t.src.join("Assets/other"), "0").unwrap();
    for i in 0..8 {
        fs::write(t.src.join("Assets/other"), format!("save {i}")).unwrap();
        t.n[0].round().unwrap();
        assert!(t.pair(0).restored);
        t.n[1].round().unwrap();
    }

    assert_eq!(scene(&copy), "week of work 4");
    assert!(t.pair(1).conflict.is_none());
}
#[test]
fn q06_got_again_reuses_numbers() {
    let mut t = tri();
    let b = t.path(1);
    // B's edit reaches only C
    t.only(1, 2);
    set(&b, "work made on B, only C has it");
    t.n[1].round().unwrap();
    t.n[2].round().unwrap();

    // B's copy is deleted and got again from A
    t.only(0, 1);
    fs::remove_dir_all(&b).unwrap();
    t.n[1].list.locked().clear();
    t.n[1].round().unwrap();
    let k = Key { device: peer(t.n[0].bg.id()), id: t.id.clone() };
    t.n[1].ex.command(Command::Get(k));
    t.n[1].round().unwrap();
    let b = t.path(1);
    for i in 0..2 {
        fs::write(b.join("Assets/note"), format!("{i}")).unwrap();
        t.n[1].round().unwrap();
    }

    t.only(1, 2);
    for _ in 0..2 {
        t.n[2].round().unwrap();
        t.n[1].round().unwrap();
    }

    assert_eq!(scene(&t.path(2)), "work made on B, only C has it");
}
#[test]
fn q07_recovery_pending_stops_the_other_side() {
    let mut t = two(|_| ());
    let copy = t.get();
    // A receives, is killed half way, and a Unity opened first at the restart
    set(&copy, "from B");
    fs::write(copy.join("Assets/two"), "2").unwrap();
    fs::write(t.src.join("Assets/x"), "").unwrap_or(());
    fs::remove_file(t.src.join("Assets/x")).unwrap();
    t.n[1].round().unwrap();
    journal::KILL.set(1);
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| t.n[0].round()));
    assert!(r.is_err());
    t.n[0].b = t.n[0].sv.store.load().unwrap();

    let hold = orbiters_projects::storage::project_lock(&t.src).unwrap();

    t.n[0].round().unwrap();
    t.n[1].round().unwrap();
    assert!(!t.pair(1).stopped);
    drop(hold);
    swap(&mut t, 4);

    set(&t.src, "later on A");
    swap(&mut t, 3);

    assert_eq!(scene(&copy), "later on A");
}
#[test]
fn q08_game_starts_during_the_check_of_packages() {
    let d = tempdir().unwrap();
    drop(d);
    let mut t = two(|_| ());
    let copy = t.get();
    // new service on B, same data, whose game starts while packages are checked
    let on = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let arm = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let mut h = host(t.root.join("b"), t.n[1].list.clone(), Default::default());
    let (o, a) = (on.clone(), arm.clone());
    let inner = h.restore.clone();
    h.restore = Arc::new(move |p, i| {
        if a.swap(false, std::sync::atomic::Ordering::AcqRel) {
            o.store(true, std::sync::atomic::Ordering::Release)
        }
        inner(p, i)
    });
    let o = on.clone();
    h.playing = Arc::new(move || o.load(std::sync::atomic::Ordering::Acquire));
    let bg = t.n[1].bg.clone();
    t.n[1].sv = t.n[1].ex.attach(&bg, vec![t.n[0].bg.id()], Some(Instant::now() + Duration::from_secs(600)), h);
    set(&t.src, "one");
    t.n[0].round().unwrap();
    t.n[1].round().unwrap();

    on.store(false, std::sync::atomic::Ordering::Release);
    swap(&mut t, 4);

    set(&t.src, "two");
    set(&copy.join(""), "one");
    swap(&mut t, 4);

    assert_eq!(scene(&copy), "two");
    assert!(t.pair(1).restore.is_none());
}
#[test]
fn q09_confirmation_is_diluted_or_cut_in_pieces() {
    let mut t = two(|p| {
        for i in 0..400 {
            fs::write(p.join(format!("Packages/embedded/{i}")), "p").unwrap();
        }
        for i in 0..200 {
            fs::write(p.join(format!("Assets/mine{i}")), "work").unwrap();
        }
    });
    let copy = t.get();
    let left = |p: &Path| fs::read_dir(p.join("Assets")).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("mine")).count();
    for i in 0..200 {
        fs::remove_file(t.src.join(format!("Assets/mine{i}"))).unwrap();
    }
    swap(&mut t, 1);
    assert!(left(&copy) == 200 && t.pair(1).confirm.is_some());
    let mut t = two(|p| {
        for i in 0..200 {
            fs::write(p.join(format!("Assets/mine{i}")), "work").unwrap()
        }
    });
    let copy = t.get();
    let mut n = 0;
    while n < 200 {
        let take = ((200 - n + 7) / 3).max(20).min(200 - n);
        for i in n..n + take {
            fs::remove_file(t.src.join(format!("Assets/mine{i}"))).unwrap();
        }
        n += take;
        swap(&mut t, 1);
    }
    assert!(left(&copy) > 0 && t.pair(1).confirm.is_some());
}
#[test]
fn q10_after_keep_both() {
    let mut t = two(|_| ());
    let copy = t.get();
    set(&t.src, "a");
    set(&copy, "b");
    swap(&mut t, 2);
    for _ in 0..3 {
        let (a, b) = (key(&t, 1), key(&t, 0));
        t.n[0].ex.command(Command::KeepBoth(a.clone()));
        t.n[1].ex.command(Command::KeepBoth(b.clone()));
        swap(&mut t, 1);
        t.n[0].ex.command(Command::Follow(a, true));
        t.n[1].ex.command(Command::Get(b));
        swap(&mut t, 2);
    }

    assert!(t.n.iter().all(|n| n.list.locked().len() == 2));
}
#[test]
fn q11_one_conflict_on_three() {
    let mut t = tri();
    let b = t.path(1);
    set(&t.src, "a");
    set(&b, "b");
    for _ in 0..4 {
        for n in &mut t.n {
            n.round().unwrap()
        }
    }

    for n in &t.n {
        assert!(n.list.locked().len() <= 2)
    }
}
#[test]
fn q12_source_gone() {
    // A -> B -> C, then B is removed
    let mut t = tri();
    let c = t.path(2);
    fs::remove_dir_all(&c).unwrap();
    t.n[2].list.locked().clear();
    t.n[2].round().unwrap();
    let a = peer(t.n[0].bg.id());
    let b = peer(t.n[1].bg.id());
    // as if C had never asked A: A's receipts and C's parents name B only
    let sv = t.n[0].sv.clone();
    let mut issued: BTreeMap<String, Vec<String>> = sv.store.read("issued").unwrap();
    issued.get_mut(&t.id).unwrap().retain(|x| *x == b);
    sv.store.write("issued", &issued).unwrap();
    t.n[2].b.pairs.clear();
    t.only(1, 2);
    t.n[1].round().unwrap();
    t.n[2].ex.command(Command::Get(Key { device: b.clone(), id: t.id.clone() }));
    t.n[2].round().unwrap();
    t.n[2].round().unwrap();

    t.only(0, 2);
    let k = Key { device: a.clone(), id: t.id.clone() };
    set(&t.src, "newer on A");
    for _ in 0..2 {
        t.n[0].round().unwrap();
        t.n[2].round().unwrap();
    }

    assert_eq!(scene(&t.path(2)), "newer on A");
    t.n[2].ex.command(Command::Get(k.clone()));
    for _ in 0..3 {
        t.n[2].round().unwrap();
        t.n[0].round().unwrap();
    }

    assert_eq!(scene(&t.path(2)), "newer on A");
}
#[test]
fn q13_disk_number_changes() {
    // what a remount does to st_dev, on every stored identity
    let bump = |n: &mut Node| {
        fn walk(v: &mut serde_json::Value) {
            match v {
                serde_json::Value::Object(m) => {
                    if m.contains_key("index") {
                        if let Some(x) = m.get_mut("volume") {
                            *x = (x.as_u64().unwrap() + 1).into()
                        }
                    }
                    m.values_mut().for_each(walk)
                }
                serde_json::Value::Array(a) => a.iter_mut().for_each(walk),
                _ => (),
            }
        }
        let mut v = serde_json::to_value(&n.b).unwrap();
        walk(&mut v);
        n.b = serde_json::from_value(v).unwrap();
    };
    let mut t = two(|_| ());
    let copy = t.get();
    set(&t.src, "two");
    swap(&mut t, 2);
    bump(&mut t.n[1]);
    let k = key(&t, 0);
    let sv = t.n[1].sv.clone();
    t.n[1].round().unwrap();
    sv.bring_back(&mut t.n[1].b, &k).unwrap();
    set(&t.src, "three");
    swap(&mut t, 2);
    let first = t.pair(1).backups[0].path.clone();
    journal::expire(&mut t.n[1].b, Duration::from_secs(8 * 86400));

    // interrupted update
    set(&t.src, "four");
    t.n[0].round().unwrap();
    journal::KILL.set(1);
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| t.n[1].round()));
    assert!(r.is_err());
    t.n[1].b = t.n[1].sv.store.load().unwrap();
    bump(&mut t.n[1]);
    for _ in 0..4 {
        t.n[1].round().unwrap();
    }
    t.n[1].ex.command(Command::Get(k.clone()));
    t.n[1].round().unwrap();

    // interrupted Get
    let mut t = two(|_| ());
    let k = key(&t, 0);
    let stage = journal::private_dir(&t.n[1].sv.host.destination).unwrap();
    let rev = t.n[0].b.local[&t.id].card.revision;
    t.n[1].b.pairs.entry(k.tag()).or_default().partial =
        Some(Partial { uuid: scan::volume(&stage), revision: rev, folder: owned::id_of(&stage).unwrap(), path: stage, base: None });
    bump(&mut t.n[1]);
    for _ in 0..3 {
        t.n[1].ex.command(Command::Get(k.clone()));
        t.n[1].round().unwrap();
    }

    assert!(t.pair(1).destination.is_some());
    assert!(!first.exists());
    assert_eq!(scene(&copy), "four");
}
fn git_package(p: &Path) {
    let c = p.join("Library/PackageCache/com.example.git@abc123");
    fs::create_dir_all(&c).unwrap();
    fs::write(c.join("package.json"), r#"{"name":"com.example.git","version":"1.0.0"}"#).unwrap();
    fs::write(p.join("Packages/manifest.json"), r#"{"dependencies":{"com.example.git":"https://unavailable.invalid/x.git"}}"#).unwrap();
    fs::write(
        p.join("Packages/packages-lock.json"),
        r#"{"dependencies":{"com.example.git":{"version":"https://unavailable.invalid/x.git","depth":0,"source":"git","dependencies":{},"hash":"abc123"}}}"#,
    )
    .unwrap();
}
#[test]
fn q15_manifest_echo_then_save() {
    let mut t = two(git_package);
    let copy = t.get();

    fs::write(
        copy.join("Packages/manifest.json"),
        "{\n  \"dependencies\": {\n    \"com.example.git\": \"file:com.example.git\"\n  },\n  \"scopedRegistries\": []\n}\n",
    )
    .unwrap();
    t.n[1].round().unwrap();
    t.n[0].round().unwrap(); // A takes it

    set(&copy, "B goes on working");
    t.n[1].round().unwrap();
    t.n[0].round().unwrap();
    t.n[1].round().unwrap();

    assert_eq!(scene(&t.src), "B goes on working");
    assert!(t.pair(0).conflict.is_none());
}
#[test]
fn q16_project_renamed_while_a_recovery_waits() {
    let mut t = two(|_| ());
    let copy = t.get();
    set(&t.src, "new");
    fs::write(t.src.join("Assets/two"), "2").unwrap();
    t.n[0].round().unwrap();
    journal::KILL.set(1);
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| t.n[1].round()));
    t.n[1].b = t.n[1].sv.store.load().unwrap();

    let new = copy.with_file_name("Renamed");
    fs::rename(&copy, &new).unwrap();
    *t.n[1].list.locked() = vec![new.clone()];
    swap(&mut t, 3);
    let k = key(&t, 0);
    for c in [Command::Get(k.clone()), Command::Follow(k.clone(), true), Command::Stop(k.clone()), Command::BringBack(k)] {
        t.n[1].ex.command(c);
        swap(&mut t, 1);
    }

    assert!(t.n[1].b.pending.is_empty());
    assert_eq!(scene(&new), "new");
}
#[test]
fn q17_worked_on_before_the_restart() {
    let mut t = two(|_| ());
    let copy = t.get();
    set(&t.src, "from A");
    t.n[0].round().unwrap();
    journal::KILL.set(2); // after the last rename, before the record says so
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| t.n[1].round()));

    t.n[1].b = t.n[1].sv.store.load().unwrap();
    set(&copy, "a day of work on top");
    t.n[1].sv.store.recover_pending().unwrap();

    assert_eq!(scene(&copy), "a day of work on top");
}
#[test]
fn q19_sticky_package_conflict() {
    let mut t = two(git_package);
    let copy = t.get();
    let full = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let mut h = host(t.root.join("a"), t.n[0].list.clone(), Default::default());
    let f = full.clone();
    h.room = Arc::new(move |p| if f.load(std::sync::atomic::Ordering::Acquire) { Some(size::Room { unit: 4096, free: 0 }) } else { size::room(p) });
    let bg = t.n[0].bg.clone();
    t.n[0].sv = t.n[0].ex.attach(&bg, vec![t.n[1].bg.id()], Some(Instant::now() + Duration::from_secs(600)), h);
    fs::write(copy.join("Packages/com.example.git/new.cs"), "x").unwrap();
    swap(&mut t, 2);
    fs::remove_file(copy.join("Packages/com.example.git/new.cs")).unwrap();
    set(&copy, "plain work");
    full.store(false, std::sync::atomic::Ordering::Release);
    swap(&mut t, 2);
    assert_eq!(scene(&t.src), "plain work");
    assert!(t.pair(0).package_conflict.is_none());
}
#[test]
fn q05b_restored_computer_while_unity_is_open_on_the_other() {
    let mut t = two(|_| ());
    let copy = t.get();
    let old = t.n[0].b.clone();
    for i in 0..5 {
        set(&t.src, &format!("week of work {i}"));
        swap(&mut t, 1);
    }
    set(&t.src, "hello");
    t.n[0].b = old;
    t.n[0].round().unwrap(); // the restored computer notices
    assert!(t.pair(0).restored);
    let version = t.n[0].b.local[&t.id].card.version.clone();
    let unity = orbiters_projects::storage::project_lock(&copy).unwrap();
    for i in 0..8 {
        fs::write(t.src.join("Assets/other"), format!("save {i}")).unwrap();
        swap(&mut t, 1);
    }
    drop(unity);
    assert_eq!(version, t.n[0].b.local[&t.id].card.version);
    assert!(t.n[1].b.remote[&peer(t.n[0].bg.id())].iter().any(|card| card.id == t.id && card.restored));
    swap(&mut t, 2);

    assert_eq!(scene(&copy), "week of work 4");
    assert!(t.pair(0).restored);
}
#[test]
fn q06b_got_again_at_once() {
    let mut t = tri();
    let b = t.path(1);
    t.only(1, 2);
    set(&b, "work made on B, only C has it");
    t.n[1].round().unwrap();
    t.n[2].round().unwrap();
    t.only(0, 1);
    fs::remove_dir_all(&b).unwrap();
    t.n[1].list.locked().clear();
    let k = Key { device: peer(t.n[0].bg.id()), id: t.id.clone() };
    t.n[1].ex.command(Command::Get(k));
    t.n[1].round().unwrap();
    let b = t.path(1);
    for i in 0..2 {
        fs::write(b.join("Assets/note"), format!("{i}")).unwrap();
        t.n[1].round().unwrap();
    }

    t.only(1, 2);
    for _ in 0..2 {
        t.n[2].round().unwrap();
        t.n[1].round().unwrap();
    }

    assert_eq!(scene(&t.path(2)), "work made on B, only C has it");
}
#[test]
fn q20_saved_during_an_update() {
    let mut t = two(|p| {
        for n in ["a.cs", "b.cs"] {
            fs::write(p.join("Assets").join(n), "old").unwrap()
        }
    });
    let copy = t.get();
    for n in ["a.cs", "b.cs"] {
        fs::write(t.src.join("Assets").join(n), "from A").unwrap();
    }
    t.n[0].round().unwrap();
    let at = copy.join("Assets/b.cs");
    journal::HOOK.set(Some(Box::new(move || fs::write(at, "typed on B now").unwrap())));
    journal::KILL.set(3);
    t.n[1].round().unwrap();

    let k = key(&t, 0);
    for _ in 0..2 {
        t.n[1].ex.command(Command::Follow(k.clone(), true));
        swap(&mut t, 2);

        t.n[1].ex.command(Command::KeepBoth(k.clone()));
        swap(&mut t, 1);
    }

    assert_eq!(t.n[1].list.locked().len(), 1);
    assert!(!t.pair(1).stopped);
    assert_eq!(fs::read(copy.join("Assets/b.cs")).unwrap(), b"from A");
}
#[test]
fn q21_repeated_install_and_rollback() {
    let mut t = two(drop_tool);
    let copy = t.get();
    fs::create_dir(copy.join("Assets/Tool/.git")).unwrap();
    fs::write(copy.join("Assets/Tool/.git/HEAD"), "x").unwrap();
    fs::remove_dir_all(t.src.join("Assets/Tool")).unwrap();
    swap(&mut t, 2);
    drop_tool(&t.src);
    set(&t.src, "later");
    t.n[0].round().unwrap();
    for _ in 0..4 {
        let sv = t.n[1].sv.clone();
        let ex = t.n[1].ex.clone();
        sv.round(&ex, &mut t.n[1].b, false).unwrap();
    }
    assert_eq!(scene(&copy), "later");
    assert!(copy.join("Assets/Tool/.git/HEAD").exists());
}
#[test]
fn q22_two_projects_interrupted_one_blocked() {
    let mut t = two(|_| ());
    let copy = t.get();
    let other = t.root.join("Other");
    fixture(&other);
    t.n[0].list.locked().push(other.clone());
    swap(&mut t, 1);
    let id2 = t.n[0].b.local.keys().find(|k| **k != t.id).unwrap().clone();
    let k2 = Key { device: peer(t.n[0].bg.id()), id: id2.clone() };
    t.n[1].ex.command(Command::Get(k2.clone()));
    swap(&mut t, 2);
    let copy2 = t.n[1].b.pairs[&k2.tag()].destination.clone().unwrap();
    set(&t.src, "one");
    set(&other, "two");
    t.n[0].round().unwrap();
    for _ in 0..2 {
        journal::KILL.set(1);
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| t.n[1].round()));
        journal::KILL.set(0);
        assert!(r.is_err());
        t.n[1].b = t.n[1].sv.store.load().unwrap();
    }

    let hold = orbiters_projects::storage::project_lock(&copy).unwrap();
    let _ = t.n[1].sv.store.recover_pending();
    t.n[1].b = t.n[1].sv.store.load().unwrap();
    swap(&mut t, 1);
    assert_eq!(scene(&copy2), "two");
    drop(hold);
    swap(&mut t, 2);

    assert_eq!(scene(&copy), "one");
    assert_eq!(scene(&copy2), "two");
}
/// What "Keep up to date" leaves: the package's folder replaced, vpm-manifest.json written by vrc-get (CRLF on Windows).
fn keep(p: &Path, name: &str, version: &str, crlf: bool) {
    let dir = p.join("Packages").join(name);
    fs::remove_dir_all(&dir).unwrap();
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("package.json"), format!("{{\"name\":\"{name}\",\"version\":\"{version}\"}}")).unwrap();
    fs::write(dir.join("code.cs"), format!("{name} {version}")).unwrap();
    let at = p.join("Packages/vpm-manifest.json");
    let mut v: serde_json::Value = serde_json::from_slice(&fs::read(&at).unwrap()).unwrap();
    for s in ["dependencies", "locked"] {
        v[s][name]["version"] = version.into();
    }
    let mut text = serde_json::to_string_pretty(&v).unwrap();
    if crlf {
        text = text.replace('\n', "\r\n")
    }
    fs::write(at, text).unwrap();
}
fn packages(p: &Path) {
    for n in ["px", "py"] {
        fs::create_dir(p.join("Packages").join(n)).unwrap();
        fs::write(p.join("Packages").join(n).join("package.json"), format!("{{\"name\":\"{n}\",\"version\":\"1.0.0\"}}")).unwrap();
    }
    fs::write(
        p.join("Packages/vpm-manifest.json"),
        r#"{"dependencies":{"px":{"version":"1.0.0"},"py":{"version":"1.0.0"}},"locked":{"px":{"version":"1.0.0"},"py":{"version":"1.0.0"}}}"#,
    )
    .unwrap();
}
#[test]
fn k_kept_up_to_date_on_both() {
    for what in ["a same bytes", "a the other's on its way", "b line endings", "c two packages"] {
        let mut t = two(packages);
        let copy = t.get();
        keep(&t.src, "px", "1.1.0", false);
        if what.contains("way") {
            t.n[0].round().unwrap();
        }
        keep(&copy, if what.starts_with('c') { "py" } else { "px" }, "1.1.0", what.starts_with('b'));
        let mut seen = vec![];
        for _ in 0..6 {
            swap(&mut t, 1);
            seen.push(t.n.iter().map(|n| n.b.local[&t.id].card.version.0.values().sum::<u64>()).collect::<Vec<_>>());
        }

        if what.starts_with("c") {
            assert!(t.pair(1).conflict.is_some())
        } else {
            assert_eq!(t.n[1].list.locked().len(), 1);
            assert!(seen.windows(2).last().unwrap()[0] == *seen.last().unwrap());
        }
    }
}
#[test]
fn k_three_kept() {
    let mut t = tri();
    for i in 0..3 {
        let p = t.path(i);
        set(&p, "same update");
    }
    for _ in 0..5 {
        for n in &mut t.n {
            n.round().unwrap()
        }
    }

    assert!(t.n.iter().all(|n| n.list.locked().len() == 1));
}
#[test]
fn k_plan_folder_travels() {
    let mut t = two(packages);
    let copy = t.get();
    // half way through a plan: no lock is held, the old package is kept aside in the project, the new one downloads
    let plan = t.src.join(".orbiters-plan-0123");
    fs::create_dir_all(plan.join("entries/Packages")).unwrap();
    fs::write(plan.join("vpm-manifest.json"), "{}").unwrap();
    fs::rename(t.src.join("Packages/px"), plan.join("entries/Packages/px")).unwrap();
    swap(&mut t, 2);

    assert!(!copy.join(".orbiters-plan-0123").exists() && copy.join("Packages/px").exists());
}

#[test]
fn q14b_changed_file_number_must_not_erase_retained_file() {
    let mut t = two(|p| fs::write(p.join("Assets/empty"), "").unwrap());
    t.get();
    fs::write(t.src.join("Assets/empty"), "filled").unwrap();
    t.n[0].round().unwrap();
    journal::KILL.set(1);
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| t.n[1].round()));
    assert!(r.is_err());
    let mut value = serde_json::to_value(t.n[1].sv.store.load().unwrap().journal.unwrap()).unwrap();
    value["moves"][0]["id"]["index"] = 0.into();
    let job: journal::Job = serde_json::from_value(value).unwrap();
    assert!(job.old.as_ref().unwrap().path.join("Assets/empty").is_file());
    assert!(!job.untouched());
}
#[cfg(unix)]
#[path = "random.rs"]
mod random;

#[test]
fn reconnect_offers_only_identical_unpaired_projects() {
    let mut t = two(|_| ());
    let existing = t.root.join("Local");
    fixture(&existing);
    t.n[1].list.locked().push(existing.clone());
    let k = key(&t, 0);
    t.n[1].round().unwrap();
    let row = t.n[1].ex.snapshot().unwrap().projects.remove(0);
    assert_eq!(row.matching, vec![existing.clone()]);
    assert_eq!(row.files, 7);
    assert!(row.required_bytes.unwrap() > size::RESERVE);
    assert!(row.destination.is_none());
    set(&existing, "other");
    t.n[1].ex.command(Command::Reconnect(k.clone(), existing.clone()));
    t.n[1].round().unwrap();
    assert!(!t.n[1].b.local.contains_key(&t.id));
    assert!(t.n[1].ex.snapshot().unwrap().projects[0].matching.is_empty());
    t.n[1].ex.command(Command::Stop(k.clone()));
    t.n[1].round().unwrap();
    set(&existing, "hello");
    t.n[1].round().unwrap();
    t.n[1].ex.command(Command::Reconnect(k.clone(), existing.clone()));
    swap(&mut t, 3);
    assert_eq!(t.n[1].b.local[&t.id].path, existing);
    assert_eq!(t.n[1].list.locked().len(), 1);
    set(&existing, "rejoined");
    swap(&mut t, 2);
    assert_eq!(scene(&t.src), "rejoined");
    let new = existing.with_file_name("Moved");
    fs::rename(existing, &new).unwrap();
    t.n[1].list.locked()[0] = new.clone();
    t.n[1].ex.command(Command::Stop(k));
    swap(&mut t, 2);
    let snap = t.n[1].ex.snapshot().unwrap();
    assert_eq!(snap.local[&t.id], new);
    assert_eq!(snap.projects[0].destination, Some(new));
    assert_eq!(snap.projects[0].paused_by, vec![peer(t.n[1].bg.id())]);
}

#[test]
fn plan_lock_and_single_keeper() {
    let mut t = two(|_| ());
    let copy = t.get();
    for i in 0..2 {
        let mut h = host(t.root.join(["a", "b"][i]), t.n[i].list.clone(), Default::default());
        h.keeps = Arc::new(|_, _| true);
        let sv = t.n[i].ex.attach(&t.n[i].bg, vec![t.n[1 - i].bg.id()], Some(Instant::now() + Duration::from_secs(600)), h);
        t.n[i].sv = sv;
    }
    swap(&mut t, 3);
    let winner = t.n.iter().map(|d| peer(d.bg.id())).min().unwrap();
    for d in &t.n {
        assert_eq!(d.ex.snapshot().unwrap().keepers[&t.id], winner);
        assert_eq!(d.ex.may_update_packages(&d.b.local[&t.id].path), peer(d.bg.id()) == winner);
    }
    let guard = orbiters_projects::package_lock::acquire(&t.src).unwrap();
    set(&t.src, "plan in progress");
    swap(&mut t, 1);
    assert_eq!(scene(&copy), "hello");
    assert_eq!(t.n[1].ex.snapshot().unwrap().projects[0].error_device, Some(peer(t.n[0].bg.id())));
    drop(guard);
    swap(&mut t, 2);
    assert_eq!(scene(&copy), "plan in progress");
}

#[test]
fn either_decision_resumes_all_three() {
    for local in [true, false] {
        let mut t = tri();
        set(&t.src, "first");
        set(&t.path(1), "second");
        for _ in 0..4 {
            for n in &mut t.n {
                n.round().unwrap();
            }
        }
        let k = Key { device: peer(t.n[1].bg.id()), id: t.id.clone() };
        t.n[0].ex.command(if local { Command::UseLocal(k) } else { Command::UseRemote(k) });
        for _ in 0..4 {
            for n in &mut t.n {
                n.round().unwrap();
            }
        }
        for i in 0..3 {
            assert_eq!(scene(&t.path(i)), if local { "first" } else { "second" });
            assert!(t.n[i].list.locked().len() <= 2);
            assert!(t.n[i].b.pairs.values().all(|p| p.conflict.is_none()));
        }
        set(&t.path(2), "follow");
        for _ in 0..3 {
            for n in &mut t.n {
                n.round().unwrap();
            }
        }
        assert_eq!(scene(&t.src), "follow");
    }
}

#[test]
fn embedded_choice_preserves_checkout() {
    let mut t = two(git_package);
    let copy = t.get();
    fs::write(copy.join("Packages/com.example.git/new.cs"), "local").unwrap();
    swap(&mut t, 5);
    assert_eq!(t.n[0].list.locked().len(), 2);
    let embedded = t.pair(0).conflict.clone().unwrap();
    let waiting = t.n[1].ex.snapshot().unwrap().projects.into_iter().find(|row| row.key == key(&t, 0)).unwrap();
    assert_eq!(waiting.state, State::Error(Reason::PackageConflict));
    assert_eq!(waiting.waiting_for.as_ref(), Some(&waiting.key.device));
    assert!(waiting.paused_by.is_empty());
    t.n[0].ex.command(Command::UseRemote(key(&t, 1)));
    swap(&mut t, 3);
    assert_eq!(t.n[0].b.local[&t.id].path, embedded);
    assert!(fs::read_to_string(t.src.join("Packages/manifest.json")).unwrap().contains("https://"));
    set(&copy, "edit");
    swap(&mut t, 2);
    assert_eq!(scene(&embedded), "edit");
    assert_eq!(scene(&t.src), "hello");
}

#[test]
fn case_rename_preserves_directory_and_excluded_children() {
    let mut t = two(drop_tool);
    let copy = t.get();
    let at = copy.join("Assets/Tool");
    let id = owned::id_of(&at).unwrap();
    fs::create_dir(at.join(".git")).unwrap();
    fs::write(at.join(".git/HEAD"), "private").unwrap();
    fs::rename(t.src.join("Assets/Tool"), t.src.join("Assets/Tmp")).unwrap();
    fs::rename(t.src.join("Assets/Tmp"), t.src.join("Assets/tool")).unwrap();
    swap(&mut t, 3);
    assert!(fs::read_dir(copy.join("Assets")).unwrap().flatten().any(|e| e.file_name() == "tool"));
    assert_eq!(owned::id_of(&copy.join("Assets/tool")).unwrap(), id);
    assert_eq!(fs::read(copy.join("Assets/tool/.git/HEAD")).unwrap(), b"private");
}

#[test]
fn rescue_after_project_went_away() {
    let mut t = two(|_| ());
    let copy = t.get();
    set(&t.src, "next");
    t.n[0].round().unwrap();
    journal::KILL.set(1);
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| t.n[1].round())).is_err());
    t.n[1].b = t.n[1].sv.store.load().unwrap();
    fs::rename(&copy, t.root.join("MovedElsewhere")).unwrap();
    t.n[1].ex.command(Command::Rescue(key(&t, 0)));
    t.n[1].round().unwrap();
    assert!(t.n[1].b.pending.is_empty());
    let rescued = t.pair(1).recovered.as_ref().unwrap();
    assert_eq!(scene(&rescued.join("Previous")), "hello");
    assert_eq!(scene(&rescued.join("Incoming")), "next");
}

#[test]
fn replacing_after_the_last_move_is_not_an_undo() {
    let mut t = two(|_| ());
    let copy = t.get();
    set(&t.src, "sent");
    t.n[0].round().unwrap();
    journal::KILL.set(2);
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| t.n[1].round())).is_err());
    let path = copy.join("Assets/scene");
    fs::remove_file(&path).unwrap();
    fs::write(&path, "later save").unwrap();
    t.n[1].sv.store.recover_pending().unwrap();
    t.n[1].b = t.n[1].sv.store.load().unwrap();
    assert_eq!(scene(&copy), "later save");
    assert_eq!(scene(&t.pair(1).backups.last().unwrap().path), "hello");
    swap(&mut t, 3);
    assert_eq!(scene(&t.src), "later save");
}

#[test]
fn equal_package_documents_keep_each_spelling() {
    let mut t = two(packages);
    let copy = t.get();
    let mut originals = Vec::new();
    for path in ["Packages/vpm-manifest.json", "Packages/manifest.json"] {
        let local = copy.join(path);
        let original = fs::read(t.src.join(path)).unwrap();
        let value: serde_json::Value = serde_json::from_slice(&original).unwrap();
        let formatted = serde_json::to_string_pretty(&value).unwrap().replace('\n', "\r\n");
        fs::write(&local, &formatted).unwrap();
        originals.push((path, original, formatted));
    }
    swap(&mut t, 3);
    set(&t.src, "changed");
    swap(&mut t, 2);
    for (path, original, formatted) in originals {
        assert_eq!(fs::read(t.src.join(path)).unwrap(), original);
        assert_eq!(fs::read_to_string(copy.join(path)).unwrap(), formatted);
    }
    assert_eq!(t.pair(1).backups.len(), 1);
    assert_eq!(t.pair(1).backups[0].bytes, 5);
    assert!(t.pair(0).backups.is_empty());
}

#[test]
fn absolute_removal_limit_and_running_time() {
    let mut t = two(|p| {
        for i in 0..800 {
            fs::write(p.join(format!("Assets/{i}")), b"file").unwrap();
        }
    });
    let copy = t.get();
    for i in 0..201 {
        fs::remove_file(t.src.join(format!("Assets/{i}"))).unwrap();
    }
    swap(&mut t, 2);
    let Some(State::Confirm { revision, removed: 201, replaced: 0, files: 807, .. }) = t.pair(1).confirm else { panic!("expected a removal question") };
    assert!(copy.join("Assets/0").exists());
    t.n[1].ex.command(Command::Approve(key(&t, 0), revision));
    swap(&mut t, 2);
    assert!(!copy.join("Assets/0").exists());
    assert_eq!(t.n[1].b.changes[&t.id].removed, 0);
    set(&t.src, "one");
    swap(&mut t, 2);
    assert_eq!(t.n[1].b.changes[&t.id].replaced, 1);
    journal::expire(&mut t.n[1].b, Duration::from_secs(86400));
    assert!(!t.n[1].b.changes.contains_key(&t.id));
}

#[test]
fn change_readonly_then_follow_content() {
    let mut t = two(|_| ());
    let copy = t.get();
    let scene = t.src.join("Assets/scene");
    let original = scene.metadata().unwrap().permissions();
    let mut perm = original.clone();
    perm.set_readonly(true);
    fs::set_permissions(&scene, perm).unwrap();
    swap(&mut t, 2);
    assert!(copy.join("Assets/scene").metadata().unwrap().permissions().readonly());
    fs::set_permissions(&scene, original).unwrap();
    fs::write(scene, "later").unwrap();
    swap(&mut t, 2);
    assert_eq!(fs::read(copy.join("Assets/scene")).unwrap(), b"later");
    assert!(!copy.join("Assets/scene").metadata().unwrap().permissions().readonly());
    assert!(t.pair(1).issue.is_none());
}

#[test]
fn stale_plan_removes_only_the_empty_retention_folder() {
    let t = two(|_| ());
    let folder = &t.n[0].b.local[&t.id];
    let stage = journal::private_dir(&t.root).unwrap();
    fixture(&stage);
    set(&stage, "edit");
    let before = scan::read(&t.src, None, &|| false).unwrap();
    let after: Vec<_> = scan::read(&stage, None, &|| false).unwrap().into_iter().map(|s| s.entry).collect();
    let diff = journal::Difference::between(&before, &after);
    let part = Partial { uuid: scan::volume(&stage), base: None, revision: digest(&after), folder: owned::id_of(&stage).unwrap(), path: stage.clone() };
    fs::remove_file(t.src.join("Assets/scene")).unwrap();
    assert!(journal::Job::update(key(&t, 1), folder, &part, &before, &after, &diff).is_err());
    let private: Vec<_> = fs::read_dir(&t.root).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(".orbiters-")).collect();
    assert_eq!(private.len(), 1);
    assert_eq!(scene(&stage), "edit");
}

#[test]
fn deferred_replay_after_play_without_a_verification_lease() {
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    let mut t = two(|_| ());
    let copy = t.get();
    set(&t.src, "new");
    t.n[0].round().unwrap();
    journal::KILL.set(1);
    let killed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| t.n[1].round()));
    assert!(killed.is_err());
    let d = &t.n[1];
    d.ex.stop();
    let mut h = host(t.root.join("b"), d.list.clone(), Default::default());
    let playing = Arc::new(AtomicBool::new(true));
    let game = playing.clone();
    h.playing = Arc::new(move || game.load(SeqCst));
    d.ex.turn(&d.bg, vec![], None, || h);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !d.ex.snapshot().is_some_and(|s| s.error == Some(Reason::Paused)) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    let paused = !copy.join("Assets/scene").exists();
    playing.store(false, SeqCst);
    d.ex.command(Command::Stop(key(&t, 0)));
    while Instant::now() < deadline && d.sv.store.load().unwrap().journal.is_some() {
        std::thread::sleep(Duration::from_millis(10));
    }
    d.ex.stop();
    assert!(paused);
    assert_eq!(scene(&copy), "new");
}
