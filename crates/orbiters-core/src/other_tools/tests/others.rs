//! VRCX's file in the hands of a program of another name, and a file with more in it than VRCX's own tables.

use super::*;
use std::io::{BufRead, Read, Write};

/// Not a test of its own: what the program with the made-up name does. It holds the file `OTHER_HOLDS` open until its input ends.
#[test]
#[ignore = "started by another_program_with_the_file_open_is_waited_for"]
fn holds_a_file_open() {
    let Some(path) = std::env::var_os("OTHER_HOLDS") else { return };
    let _file = std::fs::File::open(path).unwrap();
    println!("holding");
    std::io::stdout().flush().unwrap();
    let _ = std::io::stdin().lock().lines().next();
}

/// A program with a made-up name that holds a file open, ended with it.
struct Holder(std::process::Child, std::io::BufReader<std::process::ChildStdout>);

impl Holder {
    fn of(dir: &Path, file: &Path) -> Holder {
        let exe = dir.join(if cfg!(windows) { "SomeFork.exe" } else { "SomeFork" });
        let own = std::env::current_exe().unwrap();
        if !exe.exists() && std::fs::hard_link(&own, &exe).is_err() {
            std::fs::copy(&own, &exe).unwrap();
        }
        let mut child = std::process::Command::new(&exe)
            .args(["--ignored", "--exact", "--nocapture", "other_tools::tests::others::holds_a_file_open"])
            .env("OTHER_HOLDS", file)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut out = std::io::BufReader::new(child.stdout.take().unwrap());
        assert!(out.by_ref().lines().map_while(Result::ok).any(|l| l.contains("holding")));
        Holder(child, out)
    }
}

impl Drop for Holder {
    fn drop(&mut self) {
        drop(self.0.stdin.take());
        let _ = std::io::copy(&mut self.1, &mut std::io::sink());
        let _ = self.0.wait();
    }
}

fn friends_of(b: &Bench) -> i64 {
    b.count(&match b.found.tool {
        Tool::Vrcnext => "friend_events".to_string(),
        _ => format!("{U}_feed_online_offline"),
    })
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
fn another_program_with_the_file_open_is_waited_for() {
    for tool in TOOLS {
        let mut b = Bench::new(tool);
        b.real_holders = true;
        b.journal(&[online(1, T + MIN, A)]);
        b.now = T + HOUR;
        let path = b.found.path.clone();
        let _own = b.db();
        assert_eq!(place::held(&path), Some(false), "{tool:?}: this program itself is not another");
        // By the file, and by its log alone.
        let wal = backup::wal_of(&path);
        std::fs::write(b.dir().join("nothing"), "").unwrap();
        for file in [path.clone(), wal] {
            if !file.is_file() {
                std::fs::write(&file, "").unwrap();
            }
            let other = Holder::of(b.dir(), &file);
            assert_eq!(place::held(&path), Some(true), "{tool:?}");
            let before = std::fs::read(&path).unwrap();
            assert_eq!(b.pass().standing, Standing::Cannot(Why::Locked), "{tool:?}: no name of it is known");
            assert_eq!(std::fs::read(&path).unwrap(), before);
            assert_eq!(friends_of(&b), 0);
            drop(other);
            b.now += MIN;
        }
        assert_eq!((b.wrote(), friends_of(&b)), (1, 1), "{tool:?}: once it let go");
        // Opened between the first look and the write.
        b.real_holders = false;
        b.journal(&[online(2, b.now, A)]);
        b.now += HOUR;
        b.held_from_look.set(Some(2));
        assert_eq!(b.pass().standing, Standing::Cannot(Why::Locked), "{tool:?}: asked again right before the write");
        assert_eq!(friends_of(&b), 1);
        b.held_from_look.set(None);
        b.now += MIN;
        assert_eq!((b.wrote(), friends_of(&b)), (1, 2), "{tool:?}");
    }
}

/// VRCX-Jirai and others add tables of their own.
#[test]
fn more_tables_in_the_file_do_not_matter() {
    let more = format!("CREATE TABLE {U}_tracked_nonfriends (user_id TEXT PRIMARY KEY, note TEXT); CREATE TABLE {U}_manual_relations_MANUEL (a TEXT, b TEXT); CREATE TABLE favorite_print_2 (id INTEGER PRIMARY KEY);");
    for (sql, standing, n) in [
        (more.clone(), Standing::UpToDate, 1),
        (format!("{more} CREATE TRIGGER theirs AFTER INSERT ON {U}_tracked_nonfriends BEGIN DELETE FROM favorite_print_2; END;"), Standing::UpToDate, 1),
        (format!("{more} CREATE TRIGGER theirs AFTER INSERT ON {U}_feed_online_offline BEGIN DELETE FROM favorite_print_2; END;"), Standing::Cannot(Why::Layout), 0),
        (format!("ALTER TABLE {U}_feed_online_offline ADD COLUMN mood TEXT;"), Standing::Cannot(Why::Layout), 0),
    ] {
        let mut b = Bench::new(Tool::Vrcx);
        b.db().execute_batch(&sql).unwrap();
        b.journal(&[online(1, T + MIN, A)]);
        b.now = T + HOUR;
        assert_eq!((b.pass().standing, friends_of(&b)), (standing, n), "{sql}");
    }
}
