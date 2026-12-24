//! What only Windows does: a file another program holds, a folder without rights, a program ended in the middle.
use super::*;
use std::os::windows::fs::OpenOptionsExt;
use std::process::{Command as Run, Stdio};

const FILES: usize = 1000;

fn many(p: &Path, text: &str) {
    let dir = p.join("Assets/many");
    fs::create_dir_all(&dir).unwrap();
    for i in 0..FILES {
        fs::write(dir.join(format!("f{i}.txt")), format!("{text} {i}")).unwrap();
    }
}

/// How many of the files say `text`.
fn say(p: &Path, text: &str) -> usize {
    (0..FILES).filter(|i| fs::read_to_string(p.join(format!("Assets/many/f{i}.txt"))).is_ok_and(|t| t == format!("{text} {i}"))).count()
}

/// The two computers of `two`, in a folder that outlives the program; `copy` once the second has the project.
fn at(root: &Path, src: &Path, copy: Option<&Path>) -> Vec<Node> {
    let board = MemoryBoard::new();
    let mut links = Vec::new();
    for (s, o) in [(1u8, 2u8), (2, 1)] {
        let ex = Exchange::default();
        let bg = start(&board, root, s, o, Some(&ex));
        links.push((ex, bg));
    }
    connect(&links[0].1, &links[1].1);
    let lease = Some(Instant::now() + Duration::from_secs(600));
    links
        .into_iter()
        .enumerate()
        .map(|(i, (ex, bg))| {
            let has = if i == 0 { vec![src.to_path_buf()] } else { copy.map(Path::to_path_buf).into_iter().collect() };
            let list: List = Arc::new(Mutex::new(has));
            let sv = ex.attach(&bg, vec![device_id_of(&[2 - i as u8; 32])], lease, host(root.join(["a", "b"][i]), list.clone(), Default::default()));
            let b = if copy.is_some() {
                let _ = sv.store.recover_pending();
                sv.store.load().unwrap()
            } else {
                Book::default()
            };
            Node { ex, bg, sv, b, list }
        })
        .collect()
}

#[test]
fn a_file_held_by_another_program_waits_and_changes_nothing() {
    let mut t = two(|p| fs::write(p.join("Assets/b.cs"), "old b").unwrap());
    let copy = t.get();
    set(&t.src, "new");
    fs::write(t.src.join("Assets/b.cs"), "new b").unwrap();
    t.n[0].round().unwrap();
    // Read only, and only reading shared: as an editor or a scanner that will not let it be moved.
    let held = fs::OpenOptions::new().read(true).share_mode(1).open(copy.join("Assets/b.cs")).unwrap();
    let _ = t.n[1].round();
    assert_eq!(t.pair(1).issue, Some(Reason::Busy));
    assert_eq!((scene(&copy).as_str(), fs::read_to_string(copy.join("Assets/b.cs")).unwrap().as_str()), ("hello", "old b"), "nothing of the update is there");
    drop(held);
    let until = Instant::now() + Duration::from_secs(60);
    while scene(&copy) != "new" {
        assert!(Instant::now() < until, "it goes on once the file is let go: {:?}", t.pair(1).issue);
        let _ = t.n[1].round();
        std::thread::sleep(Duration::from_millis(200));
    }
    assert_eq!(fs::read_to_string(copy.join("Assets/b.cs")).unwrap(), "new b");
}

/// The project's folder as a person writes it (`C:\\...`), and deep files in folders with accents.
#[test]
fn deep_names_with_accents_under_a_plainly_written_folder() {
    let d = tempdir().unwrap();
    let real = d.path().canonicalize().unwrap();
    let root = PathBuf::from(real.to_str().unwrap().trim_start_matches(r"\\?\"));
    let src = root.join("Sample");
    fixture(&src);
    let deep = |i: usize| format!("Assets/{0}/{0}/\u{e9}t\u{e9} {i}/{0}.txt", "d".repeat(30));
    let put = |at: usize, text: &str| {
        let p = src.join(deep(at));
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    };
    put(1, "one");
    let mut n = at(&root, &src, None);
    n[0].round().unwrap();
    n[1].round().unwrap();
    let id = n[0].b.local.keys().next().unwrap().clone();
    n[1].ex.command(Command::Get(Key { device: peer(n[0].bg.id()), id: id.clone() }));
    for i in [1, 0, 1] {
        n[i].round().unwrap();
    }
    let copy = n[1].b.pairs[&n[1].tag(&n[0], &id)].destination.clone().unwrap();
    let read = |i: usize| fs::read_to_string(copy.join(deep(i))).ok();
    assert_eq!(read(1).as_deref(), Some("one"));
    put(1, "two");
    put(2, "new");
    n[0].round().unwrap();
    n[1].round().unwrap();
    assert_eq!((read(1).as_deref(), read(2).as_deref()), (Some("two"), Some("new")));
    fs::remove_dir_all(src.join(deep(2)).parent().unwrap()).unwrap();
    n[0].round().unwrap();
    n[1].round().unwrap();
    assert_eq!((read(1).as_deref(), read(2)), (Some("two"), None));
}

/// The program that is ended: gets the project, then takes an update of 1,000 files. Started by the test below only.
#[test]
#[ignore]
fn ended_in_the_middle_child() {
    let Some(root) = std::env::var_os("N4N0_SYNC_KILL_ROOT").map(PathBuf::from) else { return };
    let src = root.join("Sample");
    fixture(&src);
    many(&src, "old");
    let mut n = at(&root, &src, None);
    n[0].round().unwrap();
    n[1].round().unwrap();
    let id = n[0].b.local.keys().next().unwrap().clone();
    n[1].ex.command(Command::Get(Key { device: peer(n[0].bg.id()), id: id.clone() }));
    for i in [1, 0, 1] {
        n[i].round().unwrap();
    }
    let copy = n[1].b.pairs[&n[1].tag(&n[0], &id)].destination.clone().unwrap();
    assert_eq!(say(&copy, "old"), FILES);
    many(&src, "new");
    n[0].round().unwrap();
    // So large a change waits for a yes; the yes comes here, and then the program is ended.
    n[1].round().unwrap();
    let pair = &n[1].b.pairs[&n[1].tag(&n[0], &id)];
    let Some(State::Confirm { revision, .. }) = pair.confirm else { panic!("{:?}", pair.issue) };
    n[1].ex.command(Command::Approve(Key { device: peer(n[0].bg.id()), id: id.clone() }, revision));
    fs::write(root.join("copy.tmp"), copy.to_string_lossy().as_bytes()).unwrap();
    fs::rename(root.join("copy.tmp"), root.join("copy")).unwrap();
    let from = Instant::now();
    n[1].round().unwrap();
    assert_eq!(say(&copy, "new"), FILES);
    fs::write(root.join("took"), from.elapsed().as_millis().to_string()).unwrap();
}

#[test]
#[ignore = "about two minutes; ends real programs of its own"]
fn an_update_ended_in_the_middle_is_entirely_old_or_new() {
    const TIMES: u32 = 12;
    let run = |after: Option<Duration>| {
        let d = tempdir().unwrap();
        let root = d.path().canonicalize().unwrap();
        let mut child = Run::new(std::env::current_exe().unwrap())
            .args(["ended_in_the_middle_child", "--ignored", "--test-threads=1"])
            .env("N4N0_SYNC_KILL_ROOT", &root)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let until = Instant::now() + Duration::from_secs(120);
        while !root.join("copy").exists() {
            assert!(Instant::now() < until && child.try_wait().unwrap().is_none(), "the program did not come so far");
            std::thread::sleep(Duration::from_millis(1));
        }
        let Some(after) = after else {
            assert!(child.wait().unwrap().success());
            return Duration::from_millis(fs::read_to_string(root.join("took")).unwrap().parse().unwrap());
        };
        std::thread::sleep(after);
        child.kill().unwrap();
        child.wait().unwrap();
        let (src, copy) = (root.join("Sample"), PathBuf::from(fs::read_to_string(root.join("copy")).unwrap()));
        let (old, new) = (say(&copy, "old"), say(&copy, "new"));
        let mut n = at(&root, &src, Some(&copy));
        let back = (say(&copy, "old"), say(&copy, "new"));
        println!("ended after {after:?}: {old} old and {new} new; started again: {} old and {} new", back.0, back.1);
        assert!(back == (FILES, 0) || back == (0, FILES), "half an update after the restart: {back:?}");
        let until = Instant::now() + Duration::from_secs(60);
        while say(&copy, "new") != FILES {
            assert!(Instant::now() < until, "the update goes on after the restart: {:?}", n.iter().map(|n| n.b.pairs.values().map(|p| (p.issue, p.conflict.is_some())).collect::<Vec<_>>()).collect::<Vec<_>>());
            for node in &mut n {
                let _ = node.round();
            }
            let waits = n[1].b.pairs.iter().find_map(|(_, p)| match p.confirm {
                Some(State::Confirm { revision, .. }) => Some(revision),
                _ => None,
            });
            if let Some(revision) = waits {
                let id = n[0].b.local.keys().next().unwrap().clone();
                n[1].ex.command(Command::Approve(Key { device: peer(n[0].bg.id()), id }, revision));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(say(&src, "new"), FILES, "the source is untouched");
        Duration::ZERO
    };
    let took = run(None);
    println!("one update of {FILES} files: {took:?}");
    for i in 1..=TIMES {
        run(Some(took * i / (TIMES + 1)));
    }
}
