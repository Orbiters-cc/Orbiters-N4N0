use super::*;
fn k(t: &Tri, of: usize) -> Key {
    Key { device: peer(t.n[of].bg.id()), id: t.id.clone() }
}
fn all(t: &mut Tri, n: usize) {
    for _ in 0..n {
        for x in &mut t.n {
            x.round().unwrap();
        }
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
            t.n[i].round().unwrap();
        }
    }
    t.n[0].ex.command(if local { Command::UseLocal(k(&t, 1)) } else { Command::UseRemote(k(&t, 1)) });
    for _ in 0..3 {
        for i in 0..2 {
            t.n[i].round().unwrap();
        }
    }
    drop(unity);
    all(&mut t, 4);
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
    t.n[0].ex.command(Command::KeepBoth(k(&t, 1)));
    all(&mut t, 2);
    t.n[1].ex.command(Command::UseRemote(k(&t, 0)));
    all(&mut t, 4);
    set(&b, "later on B");
    all(&mut t, 4);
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
    t.n[1].round().unwrap();
    t.n[1].round().unwrap();
    t.n[1].ex.command(Command::Rescue(k(&t, 0)));
    all(&mut t, 4);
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
    t.n[1].round().unwrap();
    t.n[1].ex.command(Command::Rescue(k(&t, 0)));
    t.n[1].round().unwrap();
    drop(unity);
    let ids: Vec<_> = t.n.iter().map(|n| n.bg.id()).collect();
    for i in 0..3 {
        let bg = t.n[i].bg.clone();
        let p = ids.iter().copied().filter(|x| *x != ids[i]).collect();
        t.n[i].ex.turn(&bg, p, None, || unreachable!());
    }
    all(&mut t, 4);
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
    t.n[0].round().unwrap();
    assert_eq!(before, t.n[0].b.local[&t.id].card.version);
    set(&copy, "work on B");
    t.n[1].sv.ready.store(false, std::sync::atomic::Ordering::Release);
    for _ in 0..3 {
        for j in 0..2 {
            t.n[j].round().unwrap()
        }
    }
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
    t.n[0].ex.command(Command::UseLocal(on_a));
    for _ in 0..2 {
        for j in 0..2 {
            t.n[j].round().unwrap()
        }
    }
    t.n[1].ex.command(Command::Follow(on_b, true));
    for _ in 0..3 {
        for j in 0..2 {
            t.n[j].round().unwrap()
        }
    }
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
    assert_eq!(scene(&copy), "next");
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
    assert!(t.n[0].list.locked().iter().any(|p| scene(p) == "c works on"));
    drop(unity);
    all(&mut t, 6);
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
            t.n[i].round().unwrap();
        }
    }
    let c = t.path(2);
    set(&c, "c works on");
    for _ in 0..4 {
        for i in [2, 0] {
            t.n[i].round().unwrap();
        }
    }
    assert!(t.n[0].b.pairs.values().all(|p| p.take.is_none()));
    let row = t.n[0].ex.snapshot().unwrap().projects.into_iter().find(|row| row.key.id == t.id).unwrap();
    assert_eq!(row.choice_ended, Some(peer(t.n[1].bg.id())));
    t.n[0].ex.command(Command::Dismiss(row.key));
    t.n[0].round().unwrap();
    assert!(!t.n[0].b.choice_ended.contains_key(&t.id));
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
    t.n[0].ex.command(Command::UseRemote(key));
    t.n[0].round().unwrap();
    set(&t.src, "a2");
    t.n[0].round().unwrap();
    drop(unity);
    for _ in 0..3 {
        for j in 0..2 {
            t.n[j].round().unwrap()
        }
    }
    let s = t.n[0].ex.snapshot().unwrap().projects.iter().find(|p| p.key.id == t.id).unwrap().state.clone();
    assert_eq!(s, State::Conflict);
    assert_eq!(scene(&t.src), "a2");
    assert_eq!(scene(&copy), "b");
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
        t.n[0].round().unwrap();
        t.n[0].ex.command(if mine { Command::PublishRestored(k(&t, 1)) } else { Command::TakeCurrent(k(&t, 1)) });
        for _ in 0..3 {
            for i in 0..2 {
                t.n[i].round().unwrap();
            }
        }
        drop(unity);
        all(&mut t, 4);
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
    t.n[1].round().unwrap();
    t.n[1].ex.command(Command::Rescue(k(&t, 0)));
    t.n[1].round().unwrap();
    drop(unity);
    t.only(1, 2);
    for _ in 0..3 {
        for i in [1, 2] {
            t.n[i].round().unwrap();
        }
    }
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

fn settle(t: &mut Net) {
    for _ in 0..3 {
        for d in &mut t.n {
            d.round().unwrap()
        }
    }
}

#[test]
fn a_touched_sibling_is_never_refreshed() {
    let mut t = two(|_| ());
    let copy = t.get();
    set(&t.src, "first");
    set(&copy, "second");
    settle(&mut t);
    let sibling = t.pair(0).conflict.clone().unwrap();
    set(&copy, "still working");
    settle(&mut t);
    assert_eq!(scene(&sibling), "still working");
    set(&sibling, "hand edited");
    set(&copy, "another save");
    settle(&mut t);
    assert_eq!(scene(&sibling), "hand edited");
    assert_eq!(t.n[0].list.locked().len(), 2);
    assert_eq!(scene(&t.src), "first");
}

#[test]
fn replay_refresh_keeps_the_main_identity() {
    let mut t = two(|_| ());
    let copy = t.get();
    set(&t.src, "first");
    set(&copy, "second");
    settle(&mut t);
    let sibling = t.pair(0).conflict.clone().unwrap();
    set(&copy, "third");
    t.n[1].round().unwrap();
    journal::KILL.set(1);
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| t.n[0].round())).is_err());
    t.n[0].sv.store.recover_pending().unwrap();
    t.n[0].b = t.n[0].sv.store.load().unwrap();
    assert_eq!(t.n[0].b.local[&t.id].path, t.src);
    assert_eq!(scene(&sibling), "third");
    assert_eq!(scene(&t.src), "first");
    settle(&mut t);
    assert_eq!(t.n[0].list.locked().len(), 2);
}

#[test]
fn bring_back_progress_ignores_a_reentrant_press_and_dismiss_keeps_files() {
    let mut t = two(|_| ());
    t.get();
    set(&t.src, "later");
    settle(&mut t);
    let key = Key { device: peer(t.n[0].bg.id()), id: t.id.clone() };
    let seen = Arc::new(Mutex::new(Vec::new()));
    let record = seen.clone();
    let ex = t.n[1].ex.clone();
    let k = key.clone();
    let mut h = host(t.root.join("b"), t.n[1].list.clone(), Default::default());
    h.wake = Arc::new(move || {
        if let Some(row) = ex.snapshot().and_then(|v| v.projects.into_iter().find(|row| row.key == k)) {
            if let State::BringingBack { bytes, total } = row.state {
                assert!(!row.can_bring_back);
                record.locked().push((bytes, total));
                ex.command(Command::BringBack(k.clone()));
            }
        }
    });
    let d = &mut t.n[1];
    d.sv = d.ex.attach(&d.bg, vec![device_id_of(&[1; 32])], Some(Instant::now() + Duration::from_secs(60)), h);
    d.round().unwrap();
    d.ex.command(Command::BringBack(key.clone()));
    d.round().unwrap();
    d.round().unwrap();
    let row = d.ex.snapshot().unwrap().projects.remove(0);
    let recovered = row.recovered.unwrap();
    assert_eq!(d.list.locked().len(), 2);
    assert!(seen.locked().iter().any(|&(n, total)| n > 0 && n == total));
    d.ex.command(Command::Dismiss(key));
    d.round().unwrap();
    assert!(d.ex.snapshot().unwrap().projects[0].recovered.is_none());
    assert_eq!(scene(&recovered), "hello");
    d.ex.stop();
}

#[test]
fn stop_waiting_for_a_project_not_here() {
    let mut t = two(|_| ());
    let key = Key { device: peer(t.n[0].bg.id()), id: t.id.clone() };
    let _hold = orbiters_projects::storage::project_lock(&t.src).unwrap();
    t.n[1].ex.command(Command::Get(key.clone()));
    settle(&mut t);
    let row = t.n[1].ex.snapshot().unwrap().projects.remove(0);
    assert!(row.requested && row.destination.is_none());
    assert_eq!(row.state, State::Error(Reason::UnityOpen));
    t.n[1].ex.command(Command::Stop(key));
    settle(&mut t);
    let row = t.n[1].ex.snapshot().unwrap().projects.remove(0);
    assert!(!row.requested);
    assert_eq!(row.state, State::Stopped);
}

#[test]
fn approval_counts_each_area_and_distinct_file() {
    let mut t = two(|p| {
        for i in 0..22 {
            fs::write(p.join(format!("Assets/a{i}")), b"file").unwrap()
        }
        fs::write(p.join("ProjectSettings/extra"), b"a").unwrap();
    });
    t.get();
    for i in 0..22 {
        fs::remove_file(t.src.join(format!("Assets/a{i}"))).unwrap()
    }
    fs::write(t.src.join("ProjectSettings/extra"), b"b").unwrap();
    fs::write(t.src.join("Packages/embedded/data"), b"c").unwrap();
    settle(&mut t);
    let Some(State::Confirm { assets, settings, packages, removed, replaced, .. }) = t.pair(1).confirm else { panic!("expected a question") };
    assert_eq!((removed, replaced), (22, 2));
    assert_eq!(assets, Counts { files: 23, removed: 22, replaced: 0 });
    assert_eq!(settings, Counts { files: 3, removed: 0, replaced: 1 });
    assert_eq!(packages, Counts { files: 4, removed: 0, replaced: 1 });
}

#[test]
fn decision_work_survives_expiry_after_more_changes() {
    let mut t = two(|_| ());
    let copy = t.get();
    set(&copy, "important");
    set(&t.src, "chosen");
    settle(&mut t);
    let k = Key { device: peer(t.n[1].bg.id()), id: t.id.clone() };
    t.n[0].ex.command(Command::UseLocal(k));
    settle(&mut t);
    let old = t.pair(1).backups.last().unwrap().clone();
    assert_eq!(scene(&old.path), "important");
    set(&t.src, "later");
    settle(&mut t);
    set(&t.src, "latest");
    settle(&mut t);
    let ordinary = t.pair(1).backups.iter().find(|v| scene(&v.path) == "chosen").unwrap().clone();
    journal::expire(&mut t.n[1].b, Duration::from_secs(10 * 86400));
    assert_eq!(scene(&old.path), "important");
    assert!(!ordinary.path.exists());
    assert_eq!(scene(&t.pair(1).backups.last().unwrap().path), "later");
}

#[test]
fn calendar_rejects_a_transient_clock_jump() {
    let mut clock = journal::Calendar::default();
    let tick = Duration::from_secs(60);
    let day = 86400;
    clock.advance(day, tick);
    assert_eq!(clock.advance(40 * day, tick), tick);
    assert_eq!(clock.advance(day + 120, tick), tick);
    assert_eq!(clock.advance(day + 3720, Duration::from_secs(3600)).as_secs(), 3600);
    assert_eq!(clock.advance(9 * day, tick), tick);
    assert!(clock.advance(9 * day + 3600, Duration::from_secs(3600)).as_secs() >= 7 * day);
}

#[test]
fn rescue_still_blocks_a_renamed_tree_with_changed_settings() {
    let mut t = two(|_| ());
    let copy = t.get();
    // Simulate Rescue after the project settings had already moved.
    t.n[1].b.rescued.insert(t.id.clone());
    let renamed = copy.with_file_name("Moved");
    fs::rename(copy, &renamed).unwrap();
    *t.n[1].list.locked() = vec![renamed.clone()];
    fs::write(renamed.join("ProjectSettings/ProjectSettings.asset"), "productGUID: changed").unwrap();
    t.n[1].round().unwrap();
    let d = &t.n[1];
    assert!(d.b.cards(&peer(t.n[0].bg.id())).is_empty());
    assert_eq!(d.b.local[&t.id].path, renamed);
}

#[test]
fn a_third_sibling_edited_before_the_answer_cannot_authorize_replacement() {
    let mut t = tri();
    set(&t.src, "first");
    set(&t.path(1), "second");
    set(&t.path(2), "third");
    all(&mut t, 4);
    let sibling = t.n[0].b.pairs[&k(&t, 2).tag()].conflict.clone().unwrap();
    let third = t.n[2].b.local[&t.id].card.version.clone();
    set(&sibling, "my replacement");
    t.n[0].ex.command(Command::UseLocal(k(&t, 1)));
    t.n[0].round().unwrap();
    assert!(!t.n[0].b.local[&t.id].card.version.includes(&third));
    assert_eq!(scene(&sibling), "my replacement");
}

#[test]
fn shared_conflict_splits_when_one_of_two_peers_keeps_editing() {
    let mut t = tri();
    set(&t.src, "first");
    set(&t.path(1), "second");
    set(&t.path(2), "second");
    all(&mut t, 4);
    let b = k(&t, 1);
    let c = k(&t, 2);
    let sibling = t.n[0].b.pairs[&c.tag()].conflict.clone().unwrap();
    assert_eq!(t.n[0].b.pairs[&b.tag()].conflict.as_ref(), Some(&sibling));
    set(&t.path(1), "later");
    set(&t.path(2), "different");
    for i in [1, 2] {
        let d = &mut t.n[i];
        d.sv.collect(&mut d.b).unwrap();
        *d.sv.published.locked() = d.b.clone();
    }
    all(&mut t, 4);
    assert_eq!(scene(t.n[0].b.pairs[&b.tag()].conflict.as_ref().unwrap()), "later");
    assert_eq!(scene(t.n[0].b.pairs[&c.tag()].conflict.as_ref().unwrap()), "different");
    t.n[0].ex.command(Command::UseRemote(c));
    all(&mut t, 5);
    for i in 0..3 {
        assert_eq!(scene(&t.path(i)), "different");
    }
}

#[test]
fn short_daily_sessions_credit_time_between_visits() {
    let mut clock = journal::Calendar::default();
    let tick = Duration::from_secs(600);
    let day = 86400;
    clock.advance(day, tick);
    let elapsed: u64 = (2..=10).map(|d| clock.advance(d * day, tick).as_secs()).sum();
    assert!(elapsed >= 7 * day);
}

#[test]
fn shared_copies_can_join_and_split_repeatedly_without_piling_up() {
    let mut t = tri();
    set(&t.src, "first");
    for i in 0..4 {
        for j in [1, 2] {
            set(&t.path(j), &format!("v{i}-{}", if i % 2 == 0 { j } else { 0 }));
            let d = &mut t.n[j];
            d.sv.collect(&mut d.b).unwrap();
            *d.sv.published.locked() = d.b.clone();
        }
        t.n[0].round().unwrap();
        for j in [1, 2] {
            let path = t.n[0].b.pairs[&k(&t, j).tag()].conflict.as_ref().unwrap();
            assert_eq!(scene(path), scene(&t.path(j)));
        }
        assert!(t.n[0].list.locked().len() <= 3);
    }
}

#[test]
fn stale_restore_answer_never_overwrites_a_new_unseen_save() {
    let mut t = two(|_| ());
    let copy = t.get();
    let old = t.n[0].b.clone();
    set(&t.src, "later");
    settle(&mut t);
    set(&t.src, "hello");
    t.n[0].b = old;
    t.n[0].round().unwrap();
    assert!(t.pair(0).restored);
    let key = Key { device: peer(t.n[1].bg.id()), id: t.id.clone() };
    set(&copy, "new work");
    t.n[1].round().unwrap();
    t.n[0].round().unwrap();
    t.n[0].ex.command(Command::TakeCurrent(key));
    t.n[0].round().unwrap();
    assert_eq!(scene(&t.src), "hello");
    assert_eq!(scene(&copy), "new work");
    assert!(t.pair(0).restored || t.pair(0).conflict.is_some());
}

#[test]
fn ending_a_restore_choice_cannot_turn_a_later_save_into_a_predecessor() {
    let mut t = two(|_| ());
    let copy = t.get();
    let old = t.n[0].b.clone();
    set(&t.src, "later");
    settle(&mut t);
    set(&t.src, "hello");
    t.n[0].b = old;
    t.n[0].round().unwrap();
    assert!(t.pair(0).restored);
    set(&t.src, "important");
    settle(&mut t);
    let key = Key { device: peer(t.n[1].bg.id()), id: t.id.clone() };
    let waiter = t.n[1].ex.snapshot().unwrap().projects.remove(0);
    assert_eq!(waiter.state, State::Waiting);
    assert_eq!(waiter.restore_on, Some(peer(t.n[0].bg.id())));
    assert_eq!(waiter.waiting_for, waiter.restore_on);
    t.n[0].ex.command(Command::Stop(key.clone()));
    settle(&mut t);
    t.n[0].ex.command(Command::Follow(key, true));
    settle(&mut t);
    assert_eq!(scene(&t.src), "important");
    assert_eq!(scene(&copy), "later");
    assert!(t.pair(0).conflict.is_some());
}

#[test]
fn stop_waiting_for_a_busy_or_changing_source() {
    let mut t = two(|_| ());
    let key = Key { device: peer(t.n[0].bg.id()), id: t.id.clone() };
    for reason in [Reason::Busy, Reason::Changed] {
        t.n[0].sv.published.locked().local.get_mut(&t.id).unwrap().card.error = Some(reason);
        t.n[1].ex.command(Command::Get(key.clone()));
        t.n[1].round().unwrap();
        let row = t.n[1].ex.snapshot().unwrap().projects.remove(0);
        assert!(row.requested && row.destination.is_none());
        assert_eq!(row.state, State::Error(reason));
        t.n[1].ex.command(Command::Stop(key.clone()));
        t.n[1].round().unwrap();
        let row = t.n[1].ex.snapshot().unwrap().projects.remove(0);
        assert!(!row.requested);
        assert_eq!(row.state, State::Stopped);
    }
}
