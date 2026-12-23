use super::*;
fn k(t: &Tri, of: usize) -> Key {
    Key { device: peer(t.n[of].bg.id()), id: t.id.clone() }
}
fn all(t: &mut Tri, n: usize) {
    for _ in 0..n {
        for x in &mut t.n {
            let _ = x.round();
        }
    }
}
fn see(t: &Tri, label: &str) {
    eprintln!("== {label}");
    for (i, n) in t.n.iter().enumerate() {
        let s = n.ex.snapshot().unwrap();
        for p in s.projects.iter().filter(|p| p.key.id == t.id) {
            let of = t.n.iter().position(|x| peer(x.bg.id()) == p.key.device).unwrap();
            eprintln!("  on {i} about {of}: {:?} paused_by {} recovery {:?} back {}", p.state, p.paused_by.len(), p.recovery_error, p.can_bring_back);
        }
        eprintln!("  on {i}: scene {:?} projects {}", n.b.local.get(&t.id).map(|f| scene(&f.path)), n.list.locked().len());
    }
}
fn work(p: &Path, s: &str) {
    fs::write(p.join("Assets/third"), s).unwrap()
}
fn read_work(p: &Path) -> String {
    fs::read_to_string(p.join("Assets/third")).unwrap_or("<<gone>>".into())
}

// 1: A and B differ. C worked too; Unity is open there when A lists it. A decides between A and B.
fn unseen(local: bool) {
    let mut t = tri();
    let (b, c) = (t.path(1), t.path(2));
    set(&t.src, "a");
    set(&b, "b");
    work(&c, "two hours on C");
    // C publishes its work, then opens Unity again
    {
        let sv = t.n[2].sv.clone();
        sv.collect(&mut t.n[2].b).unwrap();
    }
    *t.n[2].sv.published.locked() = t.n[2].b.clone();
    t.n[2].sv.ready.store(true, std::sync::atomic::Ordering::Release);
    let unity = orbiters_projects::storage::project_lock(&c).unwrap();
    for _ in 0..3 {
        for i in 0..2 {
            let _ = t.n[i].round();
        }
    }
    see(&t, "before the decision");
    t.n[0].ex.command(if local { Command::UseLocal(k(&t, 1)) } else { Command::UseRemote(k(&t, 1)) });
    for _ in 0..3 {
        for i in 0..2 {
            let _ = t.n[i].round();
        }
    }
    drop(unity);
    all(&mut t, 4);
    see(&t, "after");
    let live = t.n.iter().any(|n| n.list.locked().iter().any(|p| read_work(p) == "two hours on C"));
    assert!(live, "C's work is in no project and nobody was asked; C has {:?}", read_work(&c));
}
#[test]
fn t01_use_local_swallows_unseen() {
    unseen(true)
}
#[test]
fn t01b_use_remote_swallows_unseen() {
    unseen(false)
}

// 2: Keep both on A, then B picks A's: B and C
#[test]
fn t02_take_from_a_stopped_peer() {
    let mut t = tri();
    let b = t.path(1);
    set(&t.src, "a");
    set(&b, "b");
    all(&mut t, 4);
    see(&t, "conflict");
    t.n[0].ex.command(Command::KeepBoth(k(&t, 1)));
    all(&mut t, 2);
    see(&t, "A kept both");
    t.n[1].ex.command(Command::UseRemote(k(&t, 0)));
    all(&mut t, 4);
    see(&t, "B took A's");
    set(&b, "later on B");
    all(&mut t, 4);
    see(&t, "B goes on");
    assert!(t.n[1].b.pairs.values().all(|p| p.take.is_none()), "B waits for A for ever");
}
// 3: rescue on three
#[test]
fn t03_rescue_on_three() {
    let mut t = tri();
    let b = t.path(1);
    set(&t.src, "next");
    work(&t.src, "more");
    t.n[0].round().unwrap();
    journal::KILL.set(1);
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| t.n[1].round())).is_err());
    t.n[1].b = t.n[1].sv.store.load().unwrap();
    let away = t._d.path().canonicalize().unwrap().join("Elsewhere");
    fs::create_dir(&away).unwrap();
    fs::rename(&b, away.join("Moved")).unwrap();
    *t.n[1].list.locked() = vec![away.join("Moved")];
    let _ = t.n[1].round();
    let _ = t.n[1].round();
    see(&t, "pending");
    t.n[1].ex.command(Command::Rescue(k(&t, 0)));
    all(&mut t, 4);
    see(&t, "rescued");
    let s = t.n[1].ex.snapshot().unwrap();
    assert!(s.projects.iter().filter(|p| p.key.id == t.id).all(|p| p.state != State::Error(Reason::Recovery)));
}
// 3b: rescue where B never met C: does the half project travel?
#[test]
fn t03b_rescue_never_met() {
    let mut t = tri();
    let b = t.path(1);
    let c = k(&t, 2).tag();
    t.n[1].b.pairs.remove(&c);
    set(&t.src, "next");
    work(&t.src, "more");
    t.only(0, 1);
    t.n[0].round().unwrap();
    journal::KILL.set(1);
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| t.n[1].round())).is_err());
    t.n[1].b = t.n[1].sv.store.load().unwrap();
    t.n[1].b.pairs.remove(&c);
    // Unity open: cannot end
    let unity = orbiters_projects::storage::project_lock(&b).ok();
    eprintln!("locked {}", unity.is_some());
    let _ = t.n[1].round();
    t.n[1].ex.command(Command::Rescue(k(&t, 0)));
    let _ = t.n[1].round();
    drop(unity);
    see(&t, "rescued");
    let ids: Vec<_> = t.n.iter().map(|n| n.bg.id()).collect();
    for i in 0..3 {
        let bg = t.n[i].bg.clone();
        let p = ids.iter().copied().filter(|x| *x != ids[i]).collect();
        t.n[i].ex.turn(&bg, p, None, || unreachable!());
    }
    all(&mut t, 4);
    see(&t, "all met");
    assert!(t.src.join("Assets/scene").exists() && t.path(2).join("Assets/scene").exists(), "a half project went across");
}
// 5: B goes on working while the question waits on A
#[test]
fn t05_conflict_copies_pile_up() {
    let mut t = two(|_| ());
    let copy = t.get();
    set(&t.src, "a");
    set(&copy, "b0");
    for i in 1..7 {
        t.n[1].round().unwrap();
        t.n[0].round().unwrap();
        t.n[1].round().unwrap();
        set(&copy, &format!("b{i}"));
    }
    for j in 0..2 {
        t.n[j].round().unwrap()
    }
    eprintln!("projects on A {:?}", t.n[0].list.locked().iter().map(|p| p.file_name().unwrap().to_owned()).collect::<Vec<_>>());
    assert!(t.n[0].list.locked().len() <= 2);
}
// 9: Finder opens an empty folder
#[test]
fn t09_finder_opens_an_empty_folder() {
    let mut t = two(|p| fs::create_dir(p.join("Assets/Empty")).unwrap());
    let copy = t.get();
    assert!(copy.join("Assets/Empty").is_dir());
    let before = t.n[0].b.local[&t.id].card.version.clone();
    fs::write(t.src.join("Assets/Empty/.DS_Store"), "finder").unwrap();
    set(&copy, "work on B");
    t.n[1].sv.ready.store(false, std::sync::atomic::Ordering::Release);
    for _ in 0..3 {
        for j in 0..2 {
            t.n[j].round().unwrap()
        }
    }
    eprintln!(
        "version moved {} empty on B {} conflict {}",
        before != t.n[0].b.local[&t.id].card.version,
        copy.join("Assets/Empty").exists(),
        t.pair(0).conflict.is_some()
    );
    assert!(t.pair(0).conflict.is_none() && copy.join("Assets/Empty").exists());
}
// 12: B keeps both and works on; A answers its old question; B turns following on again
#[test]
fn t12_old_question_answered_late() {
    let mut t = two(|_| ());
    let copy = t.get();
    set(&t.src, "a");
    set(&copy, "b");
    for _ in 0..3 {
        for j in 0..2 {
            t.n[j].round().unwrap()
        }
    }
    let (on_a, on_b) = (Key { device: peer(t.n[1].bg.id()), id: t.id.clone() }, Key { device: peer(t.n[0].bg.id()), id: t.id.clone() });
    t.n[1].ex.command(Command::KeepBoth(on_b.clone()));
    t.n[1].round().unwrap();
    set(&copy, "weeks of work on B");
    for _ in 0..2 {
        for j in 0..2 {
            t.n[j].round().unwrap()
        }
    }
    let st = |t: &Net, i: usize| t.n[i].ex.snapshot().unwrap().projects.iter().find(|p| p.key.id == t.id).unwrap().state.clone();
    eprintln!("on A {:?}, on B {:?}", st(&t, 0), st(&t, 1));
    t.n[0].ex.command(Command::UseLocal(on_a));
    for _ in 0..2 {
        for j in 0..2 {
            t.n[j].round().unwrap()
        }
    }
    eprintln!("on A {:?}, on B {:?}", st(&t, 0), st(&t, 1));
    t.n[1].ex.command(Command::Follow(on_b, true));
    for _ in 0..3 {
        for j in 0..2 {
            t.n[j].round().unwrap()
        }
    }
    eprintln!("on A {:?}, on B {:?}: B has {}", st(&t, 0), st(&t, 1), scene(&copy));
    assert!(t.n.iter().any(|n| n.list.locked().iter().any(|p| scene(p) == "weeks of work on B")), "replaced without a question");
}
// 13: pressed twice while a long copy is made
#[test]
fn t13_bring_back_pressed_twice() {
    let mut t = two(|_| ());
    let copy = t.get();
    set(&t.src, "next");
    for _ in 0..2 {
        for j in 0..2 {
            t.n[j].round().unwrap()
        }
    }
    let k = Key { device: peer(t.n[0].bg.id()), id: t.id.clone() };
    t.n[1].ex.command(Command::BringBack(k.clone()));
    t.n[1].ex.command(Command::BringBack(k));
    t.n[1].round().unwrap();
    let _ = copy;
    eprintln!("{:?}", t.n[1].list.locked().iter().map(|p| p.file_name().unwrap().to_owned()).collect::<Vec<_>>());
    assert!(t.n[1].list.locked().len() == 2);
}
// 14: the choice waits because its computer is only off
#[test]
fn t14_choice_waits_and_the_third_is_cut_off() {
    let mut t = tri();
    let b = t.path(1);
    set(&t.src, "a");
    set(&b, "b");
    all(&mut t, 4);
    // Unity is open on B
    let unity = orbiters_projects::storage::project_lock(&b).unwrap();
    t.n[0].ex.command(Command::UseRemote(k(&t, 1)));
    all(&mut t, 2);
    let c = t.path(2);
    set(&c, "c works on");
    all(&mut t, 4);
    see(&t, "B has Unity open");
    assert!(t.n[0].list.locked().iter().any(|p| scene(p) == "c works on"));
    drop(unity);
    all(&mut t, 6);
    see(&t, "closed");
}
// 4: the offer "keep the two the same", and the folder changes before it is done
#[test]
fn t04_reconnect_after_a_save() {
    let mut t = two(|_| ());
    let mine = t.root.join("Local");
    fixture(&mine);
    t.n[1].list.locked().push(mine.clone());
    t.n[1].round().unwrap();
    let key = Key { device: peer(t.n[0].bg.id()), id: t.id.clone() };
    set(&mine, "saved");
    t.n[1].ex.command(Command::Reconnect(key, mine.clone()));
    for _ in 0..4 {
        t.n[1].round().unwrap();
    }
    let p = t.n[1].ex.snapshot().unwrap().projects.remove(0);
    eprintln!("{:?} matching {:?}", p.state, p.matching);
    assert!(p.state == State::Available, "{:?}", p.state);
}
// 6: the computer the choice was for is removed from the account
#[test]
fn t06_take_then_device_removed() {
    let mut t = tri();
    let b = t.path(1);
    set(&t.src, "a");
    set(&b, "b");
    all(&mut t, 4);
    // B is not there any more when A takes its version
    t.only(0, 2);
    t.n[0].ex.command(Command::UseRemote(k(&t, 1)));
    for _ in 0..3 {
        for i in [0, 2] {
            let _ = t.n[i].round();
        }
    }
    let c = t.path(2);
    set(&c, "c works on");
    for _ in 0..4 {
        for i in [2, 0] {
            let _ = t.n[i].round();
        }
    }
    see(&t, "B removed");
    assert!(t.n[0].b.pairs.values().all(|p| p.take.is_none()));
    assert!(scene(&t.src) == "c works on" || t.n[0].ex.snapshot().unwrap().projects.iter().any(|p| !matches!(p.state, State::Following | State::Available)));
}
// 7: one scene saved again and again in a small project
#[test]
fn t07_same_file_saved_many_times() {
    let mut t = two(|p| {
        for i in 0..50 {
            fs::write(p.join(format!("Assets/w{i}")), "w").unwrap()
        }
    });
    let copy = t.get();
    for i in 0..30 {
        set(&t.src, &format!("s{i}"));
        t.n[0].round().unwrap();
        t.n[1].round().unwrap();
        if let Some(c) = &t.pair(1).confirm {
            panic!("asked at save {i}: {c:?} {}", scene(&copy))
        }
    }
}
// 8: a choice, then a save before it is done
#[test]
fn t08_choice_then_save() {
    let mut t = two(|_| ());
    let copy = t.get();
    set(&t.src, "a");
    set(&copy, "b");
    for _ in 0..3 {
        for j in 0..2 {
            t.n[j].round().unwrap()
        }
    }
    let unity = orbiters_projects::storage::project_lock(&copy).unwrap();
    t.n[1].round().unwrap();
    let key = Key { device: peer(t.n[1].bg.id()), id: t.id.clone() };
    eprintln!("{:?}", t.n[0].ex.snapshot().unwrap().projects.iter().find(|p| p.key.id == t.id).unwrap().state);
    t.n[0].ex.command(Command::UseRemote(key));
    t.n[0].round().unwrap();
    eprintln!("{:?}", t.n[0].ex.snapshot().unwrap().projects.iter().find(|p| p.key.id == t.id).unwrap().state);
    set(&t.src, "a2");
    t.n[0].round().unwrap();
    drop(unity);
    for _ in 0..3 {
        for j in 0..2 {
            t.n[j].round().unwrap()
        }
    }
    let s = t.n[0].ex.snapshot().unwrap().projects.iter().find(|p| p.key.id == t.id).unwrap().state.clone();
    eprintln!("{s:?} A {} B {}", scene(&t.src), scene(&copy));
    assert!(s != State::RestoreChoice);
}
// 15: A's data came from a backup; C worked and has Unity open; A answers for B
#[test]
fn t15_restore_answer_swallows_unseen() {
    for mine in [true, false] {
        let mut t = tri();
        let c = t.path(2);
        let old = t.n[0].b.clone();
        set(&t.src, "week");
        all(&mut t, 3);
        set(&t.src, "hello");
        t.n[0].b = old;
        t.only(0, 1);
        t.n[0].round().unwrap();
        assert!(t.n[0].b.pairs.values().any(|p| p.restored));
        t.n[2].ex.turn(&t.n[2].bg.clone(), vec![t.n[0].bg.id(), t.n[1].bg.id()], None, || unreachable!());
        work(&c, "two hours on C");
        {
            let sv = t.n[2].sv.clone();
            sv.collect(&mut t.n[2].b).unwrap();
            *sv.published.locked() = t.n[2].b.clone();
        }
        let unity = orbiters_projects::storage::project_lock(&c).unwrap();
        let ids: Vec<_> = t.n.iter().map(|n| n.bg.id()).collect();
        for i in 0..3 {
            let bg = t.n[i].bg.clone();
            let p = ids.iter().copied().filter(|x| *x != ids[i]).collect();
            t.n[i].ex.turn(&bg, p, None, || unreachable!());
        }
        let _ = t.n[0].round();
        see(&t, "question");
        t.n[0].ex.command(if mine { Command::PublishRestored(k(&t, 1)) } else { Command::TakeCurrent(k(&t, 1)) });
        for _ in 0..3 {
            for i in 0..2 {
                let _ = t.n[i].round();
            }
        }
        drop(unity);
        all(&mut t, 4);
        see(&t, "answered");
        let live = t.n.iter().any(|n| n.list.locked().iter().any(|p| read_work(p) == "two hours on C"));
        assert!(live, "unseen work overwritten, mine={mine}");
    }
}
// 16: real differences in the three documents are never taken for none
#[test]
fn t16_json() {
    let d = tempdir().unwrap();
    let p = d.path().canonicalize().unwrap().join("S");
    fixture(&p);
    let f = p.join("Packages/manifest.json");
    let mut seen: BTreeMap<Id, &str> = BTreeMap::new();
    for s in [
        r#"{"dependencies":{}}"#,
        r#"{"dependencies":{},"x":1}"#,
        r#"{"dependencies":{},"x":1.0}"#,
        r#"{"dependencies":{},"x":"1"}"#,
        r#"{"dependencies":{},"x":null}"#,
        r#"{"dependencies":{},"scopedRegistries":[{"name":"a"},{"name":"b"}]}"#,
        r#"{"dependencies":{},"scopedRegistries":[{"name":"b"},{"name":"a"}]}"#,
        r#"{"dependencies":{},"x":12345678901234567890123}"#,
        r#"{"dependencies":{},"x":12345678901234567890124}"#,
        r#"{"dependencies":{},"x":1,"x":2}"#,
        r#"{"dependencies":{},"x":2}"#,
    ] {
        fs::write(&f, s).unwrap();
        let set = scan::read(&p, None, &|| false).unwrap();
        let id = digest(&set.into_iter().map(|s| s.entry).collect::<Vec<_>>());
        if let Some(o) = seen.insert(id, s) {
            assert_eq!(serde_json::from_str::<serde_json::Value>(o).unwrap(), serde_json::from_str::<serde_json::Value>(s).unwrap())
        }
    }
}
// 17: a rescued half project and a computer it never met
#[test]
fn t17_rescued_half_travels() {
    let mut t = tri();
    let b = t.path(1);
    let c = k(&t, 2).tag();
    set(&t.src, "next");
    work(&t.src, "more");
    t.only(0, 1);
    t.n[0].round().unwrap();
    journal::KILL.set(1);
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| t.n[1].round())).is_err());
    t.n[1].b = t.n[1].sv.store.load().unwrap();
    t.n[1].b.pairs.remove(&c);
    let unity = orbiters_projects::storage::project_lock(&b).ok();
    let _ = t.n[1].round();
    t.n[1].ex.command(Command::Rescue(k(&t, 0)));
    let _ = t.n[1].round();
    drop(unity);
    t.only(1, 2);
    for _ in 0..3 {
        for i in [1, 2] {
            let _ = t.n[i].round();
        }
    }
    see(&t, "half?");
    assert!(t.path(2).join("Assets/scene").exists());
    assert!(t.n[1].b.cards(&k(&t, 2).device).iter().all(|card| card.id != t.id || card.stopped && card.bytes.is_none()));
}

#[test]
fn all_four_answers_exclude_unseen_work() {
    for command in [Command::UseLocal, Command::UseRemote, Command::TakeCurrent, Command::PublishRestored] {
        let mut t = tri();
        let other = k(&t, 1);
        let unseen = k(&t, 2);
        let cmd = command(other.clone());
        let rollback = matches!(cmd, Command::TakeCurrent(_) | Command::PublishRestored(_));
        if rollback {
            let old = t.n[0].b.clone();
            set(&t.src, "later");
            all(&mut t, 3);
            set(&t.src, "hello");
            t.n[0].b = old;
            t.n[0].round().unwrap();
        } else {
            set(&t.src, "local");
            set(&t.path(1), "peer");
            all(&mut t, 3);
        }
        // Force a catalogue change without a successful download.
        let mut card = t.n[2].b.local[&t.id].card.clone();
        card.revision = [42; 32];
        card.version.edit(unseen.device.clone()).unwrap();
        card.error = Some(Reason::UnityOpen);
        t.n[0].b.remote.insert(unseen.device.clone(), vec![card.clone()]);
        t.n[2].sv.published.locked().local.get_mut(&t.id).unwrap().card = card.clone();
        t.n[0].ex.command(cmd.clone());
        t.n[0].round().unwrap();
        assert!(!t.n[0].b.local[&t.id].card.version.includes(&card.version), "{cmd:?}");
    }
}
