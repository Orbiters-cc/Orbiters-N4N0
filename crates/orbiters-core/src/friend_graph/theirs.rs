//! The friends in common that VRCX, VRCX-0 (and its fork) and VRCNext have read already, taken over into the graph (batch 1262, owner: "it
//! had to load everything even though I think the equivalent graph was already available on VRCX or VRCNext"). Read only, and again whenever
//! one of the files changed: the history's import being done long ago does not matter.
//!
//! **VRCX, VRCX-0**: `{account}_mutual_graph_friends`, `_links` and `_meta` (vrcx-team/VRCX `src/services/database/mutualGraph.js`,
//! `src/stores/charts.js`; Map1en/VRCX-0 `crates/persistence/src/mutual_graph.rs`). `last_fetched_at` is ISO in UTC.
//! - A row in `_friends` is what says that the person was read. When a read fails for another reason than a refusal, `_meta` keeps its old
//!   row and `_friends` has none: a row in `_meta` alone proves nothing.
//! - `opted_out`: VRChat answered 403 or 404. Their links are those of before, so only the refusal is taken.
//! - `_meta` came months after the other two. Links without it have no date; nobody without links and date is taken for someone who knows
//!   nobody, since a refusal looked the same then.
//!
//! **VRCNext** (shinyflvre/VRCNext) has it twice:
//! - `user_tracking.mutuals` and `mutuals_cached_at` in the account's own database: what was seen when a profile was opened, with its time.
//! - `Caches/mutual_cache.json`: its own graph. All of it is written anew after each answer and nothing in it is ever read again, so the file's
//!   date says nothing of an entry: they count as undated, are drawn, lose to every dated record and are read again first. When a read failed it
//!   writes an empty list, so an empty list proves nothing and is left out. It names no account: see [`Whose`].
//!
//! **No date** is 0: older than anything. A date from the time to come is no date.
use super::{Kept, Origin, Record, NOBODY};
use crate::vrchat_accounts::{self as va, is_user_id};
use rusqlite::Connection;
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

/// More than any account's is not read: such a file is not what it says.
const FILE_MAX: u64 = 64 << 20;
const LINKS_MAX: usize = 2_000_000;

/// Where the programs keep it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Places {
    /// VRCX's file or one like it.
    pub vrcx: Vec<(Origin, PathBuf)>,
    /// VRCNext's folder.
    pub vrcnext: Option<PathBuf>,
}

impl Places {
    /// Those of this computer.
    pub fn here() -> Places {
        let of = |v| match v {
            va::VrcxVariant::Vrcx => Origin::Vrcx,
            va::VrcxVariant::Vrcx0 => Origin::Vrcx0,
            va::VrcxVariant::Vrcx0Nanashi => Origin::Vrcx0Nanashi,
        };
        Places { vrcx: va::vrcx_dbs().into_iter().map(|(v, path)| (of(v), path)).collect(), vrcnext: va::vrcnext_dir().filter(|d| d.is_dir()) }
    }

    /// Copies of them, laid in `root` as their programs' own folders are (`VRCX`, `VRCX-0`, `VRCX-0-Nanashi`, `VRCNext`). Never followed to
    /// anywhere else.
    pub fn copies_in(root: &Path) -> Places {
        let one = |origin, folder: &str, file: &str| Some((origin, root.join(folder).join(file))).filter(|(_, p)| p.is_file());
        let vrcx = [one(Origin::Vrcx, "VRCX", "VRCX.sqlite3"), one(Origin::Vrcx0, "VRCX-0", "VRCX-0.sqlite3"), one(Origin::Vrcx0Nanashi, "VRCX-0-Nanashi", "VRCX-0-Nanashi.sqlite3")]; // i18n: not shown (files' names)
        Places { vrcx: vrcx.into_iter().flatten().collect(), vrcnext: Some(root.join("VRCNext")).filter(|d| d.is_dir()) }
    }

    /// Of VRCNext's `mutual_cache.json`: how many entries are taken, and how many not and why. For the trial on copies.
    pub fn of_vrcnexts_file(&self, account: &str, friends: &HashSet<String>) -> Option<(usize, BTreeMap<Why, usize>)> {
        let (taken, left) = of_vrcnexts_file(self.vrcnext.as_ref()?, account, friends);
        Some((taken.len(), left))
    }

    /// The account's friends as these files know them: for the trial on copies alone, the app has VRChat's own list.
    pub fn friends(&self, account: &str) -> HashSet<String> {
        let mut all = HashSet::new();
        let mut add = |path: &Path, sql: String| {
            let Some(db) = open(path) else { return };
            let Ok(mut q) = db.prepare(&sql) else { return };
            let rows = q.query_map([], |r| r.get::<_, String>(0)).map(|rows| rows.flatten().filter(|id| is_user_id(id)).collect::<Vec<_>>());
            all.extend(rows.unwrap_or_default());
        };
        if is_user_id(account) {
            self.vrcx.iter().for_each(|(_, path)| add(path, format!("SELECT user_id FROM \"{}_friend_log_current\"", va::vrcx_table_prefix(account)))); // i18n: not shown (SQL)
            if let Some(path) = self.vrcnext.as_ref().and_then(|d| va::vrcnext_db_for_account(d, account)) {
                add(&path, "SELECT user_id FROM user_tracking WHERE profile_is_friend = 1".into()); // i18n: not shown (SQL)
            }
        }
        all
    }

    /// The same as long as none of their files changed.
    pub fn stamp(&self, account: &str) -> Vec<(u64, Option<std::time::SystemTime>)> {
        let mut files: Vec<PathBuf> = self.vrcx.iter().map(|(_, p)| p.clone()).collect();
        if let Some(dir) = &self.vrcnext {
            files.push(cache(dir));
            files.extend(va::vrcnext_db_for_account(dir, account));
        }
        let wal = |p: &Path| {
            let mut wal = p.as_os_str().to_owned();
            wal.push("-wal"); // i18n: not shown (a file name)
            PathBuf::from(wal)
        };
        files.iter().flat_map(|p| [p.clone(), wal(p)]).map(|p| std::fs::metadata(p).map_or((0, None), |m| (m.len(), m.modified().ok()))).collect()
    }

    /// What they have of `friends` (the account's friends of now), of each the one read last. Whatever cannot be read is as if it were not there.
    pub fn read(&self, account: &str, friends: &HashSet<String>, now: i64) -> Vec<Record> {
        let mut all = Vec::new();
        if is_user_id(account) {
            for (origin, path) in &self.vrcx {
                all.extend(open(path).and_then(|db| of_vrcx(&db, account, *origin)).unwrap_or_default());
            }
            if let Some(dir) = &self.vrcnext {
                if let Some(db) = va::vrcnext_db_for_account(dir, account).and_then(|p| open(&p)) {
                    all.extend(of_vrcnext(&db).unwrap_or_default());
                }
                all.extend(of_vrcnexts_file(dir, account, friends).0);
            }
        }
        let mut last: HashMap<String, (i64, Kept)> = HashMap::new();
        for (id, at, mut kept) in all {
            if !friends.contains(&id) {
                continue;
            }
            // Whoever is not a friend any more is gone from the list, not the list with them; one with nobody left says nothing.
            let some = !kept.with.is_empty();
            kept.with.retain(|f| friends.contains(f) && *f != id && f != NOBODY);
            if some && kept.with.is_empty() {
                continue;
            }
            let at = if at > now { 0 } else { at.max(0) };
            if last.get(&id).is_none_or(|(have, _)| *have < at) {
                last.insert(id, (at, kept));
            }
        }
        last.into_iter().map(|(id, (at, kept))| (id, at, kept)).collect()
    }
}

/// Where it is, or a copy with room while its program holds it (as the history's import).
fn open(path: &Path) -> Option<va::ReadOnlyDb> {
    va::open_in_place(path).or_else(|| va::open_copy_with_room(path).ok())
}

fn seconds(text: Option<String>) -> i64 {
    text.and_then(|t| crate::launcher_feed::seconds(&t)).unwrap_or(0)
}

fn of_vrcx(db: &Connection, account: &str, from: Origin) -> Option<Vec<Record>> {
    let p = va::vrcx_table_prefix(account);
    let mut people: HashMap<String, Vec<String>> = HashMap::new();
    let mut q = db.prepare(&format!("SELECT friend_id FROM \"{p}_mutual_graph_friends\"")).ok()?; // i18n: not shown (SQL)
    for id in q.query_map([], |r| r.get::<_, String>(0)).ok()? {
        people.insert(id.ok()?, Vec::new());
    }
    let mut q = db.prepare(&format!("SELECT friend_id, mutual_id FROM \"{p}_mutual_graph_links\" LIMIT {LINKS_MAX}")).ok()?; // i18n: not shown (SQL)
    for link in q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).ok()? {
        let (id, with) = link.ok()?;
        if let Some(list) = people.get_mut(&id) {
            list.push(with);
        }
    }
    let mut dates: HashMap<String, (i64, bool)> = HashMap::new();
    // (Not there in a database from before it.)
    if let Ok(mut q) = db.prepare(&format!("SELECT friend_id, last_fetched_at, opted_out FROM \"{p}_mutual_graph_meta\"")) { // i18n: not shown (SQL)
        for row in q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, Option<i64>>(2)?))).ok()? {
            let (id, at, out) = row.ok()?;
            dates.insert(id, (seconds(at), out.unwrap_or(0) != 0));
        }
    }
    let record = |(id, with): (String, Vec<String>)| {
        let (at, refused) = dates.get(&id).copied().unwrap_or_default();
        (refused || at > 0 || !with.is_empty()).then(|| (id, at, Kept { with: if refused { Vec::new() } else { with }, refused, from, by: None }))
    };
    Some(people.into_iter().filter_map(record).collect())
}

#[derive(Deserialize)]
struct Seen {
    #[serde(default)]
    mutuals: Vec<Person>,
    #[serde(default, rename = "optedOut")]
    opted_out: bool,
}
#[derive(Deserialize)]
struct Person {
    #[serde(default)]
    id: String,
}

fn of_vrcnext(db: &Connection) -> Option<Vec<Record>> {
    let mut q = db.prepare("SELECT user_id, mutuals, mutuals_cached_at FROM user_tracking WHERE mutuals <> ''").ok()?; // i18n: not shown (SQL)
    let rows = q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?))).ok()?;
    Some(rows.map_while(Result::ok).filter_map(|(id, seen, at)| {
        let seen: Seen = serde_json::from_str(&seen).ok()?;
        entry(id, seconds(at), seen.mutuals.into_iter().map(|p| p.id).collect(), seen.opted_out)
    }).collect())
}

/// One of VRCNext's; an empty list is none.
fn entry(id: String, at: i64, with: Vec<String>, refused: bool) -> Option<Record> {
    (refused || !with.is_empty()).then(|| (id, at, Kept { with: if refused { Vec::new() } else { with }, refused, from: Origin::Vrcnext, by: None }))
}

fn cache(dir: &Path) -> PathBuf {
    dir.join("Caches").join("mutual_cache.json") // i18n: not shown (a file name)
}

/// Whose VRCNext's file is, which every account it is signed in with writes into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Whose {
    /// VRCNext knows this account and no other.
    Theirs,
    /// This one and others: an entry is taken when its people say so ([`fits`]).
    Shared,
    /// Nothing says that this account ever used it.
    Unknown,
}

/// By the accounts in its settings, and by what a further one leaves when it is taken off that list: its database and its folder in `Accounts`.
/// (The folders in `Caches/Profiles` are of anybody whose profile was opened, `FriendsController.cs`, and say nothing about accounts.)
fn whose(dir: &Path, account: &str) -> Whose {
    #[derive(Deserialize)]
    struct Settings {
        #[serde(default, rename = "Accounts")]
        accounts: Vec<Signed>,
    }
    #[derive(Deserialize)]
    struct Signed {
        #[serde(default, rename = "UserId")]
        user: Option<String>,
    }
    let names = |d: &Path| std::fs::read_dir(d).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok()).collect::<Vec<_>>();
    // (One in the settings without an id is another's too: nobody knows whose.)
    let mut known: Vec<String> = text(&dir.join("settings.json")).and_then(|t| serde_json::from_str::<Settings>(&t).ok()).into_iter().flat_map(|s| s.accounts).map(|a| a.user.unwrap_or_default()).collect();
    known.extend(names(&dir.join("Accounts")).into_iter().filter(|id| is_user_id(id)));
    known.extend(names(dir).into_iter().filter_map(|n| n.strip_suffix("_VRCNData.db").map(str::to_string)).filter(|id| is_user_id(id)));
    match (known.iter().any(|id| id == account), known.iter().any(|id| id != account)) {
        (true, false) => Whose::Theirs,
        (true, true) => Whose::Shared,
        (false, _) => Whose::Unknown,
    }
}

/// Whether an entry of a file that several accounts wrote is this one's: three of its people or more are friends of now, and at most one in ten,
/// or one alone, is not. Those two accounts have in common are true links whoever read them; what must stay out is a list that is mostly another's.
fn fits(with: &[String], friends: &HashSet<String>) -> bool {
    let ours = with.iter().filter(|id| friends.contains(*id)).count();
    ours >= 3 && with.len() - ours <= (with.len() / 10).max(1)
}

/// A text file of theirs, its byte order mark taken off.
fn text(path: &Path) -> Option<String> {
    let size = std::fs::metadata(path).ok()?.len();
    let bytes = (size <= FILE_MAX).then(|| std::fs::read(path).ok())??;
    String::from_utf8(bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).map(<[u8]>::to_vec).unwrap_or(bytes)).ok()
}

/// Why an entry of VRCNext's file is left out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Why {
    /// VRCNext does not know the account.
    AccountNotKnown,
    /// Of somebody who is no friend now.
    NotAFriend,
    /// Nobody in it: a failed read looks the same.
    Empty,
    /// None of its people is a friend now.
    NobodyLeft,
    /// VRCNext has several accounts, and it does not say enough to be this one's.
    MayBeAnothers,
}

#[derive(Deserialize)]
struct Entry {
    #[serde(default, rename = "mutualIds")]
    with: Vec<String>,
    #[serde(default, rename = "optedOut")]
    opted_out: bool,
}

impl Entry {
    fn left_out(&self, id: &str, whose: Whose, friends: &HashSet<String>) -> Option<Why> {
        // (A refusal has no people that could say whose it is.)
        let anothers = whose == Whose::Shared && (self.opted_out || !fits(&self.with, friends));
        Some(match () {
            _ if whose == Whose::Unknown => Why::AccountNotKnown,
            _ if !friends.contains(id) => Why::NotAFriend,
            _ if !self.opted_out && self.with.is_empty() => Why::Empty,
            _ if !self.opted_out && !self.with.iter().any(|f| f != id && friends.contains(f)) => Why::NobodyLeft,
            _ if anothers => Why::MayBeAnothers,
            _ => return None,
        })
    }
}

/// What of VRCNext's file is taken, and of how many entries not, by the reason.
fn of_vrcnexts_file(dir: &Path, account: &str, friends: &HashSet<String>) -> (Vec<Record>, BTreeMap<Why, usize>) {
    let whose = whose(dir, account);
    let all: BTreeMap<String, Entry> = text(&cache(dir)).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let (mut taken, mut left) = (Vec::new(), BTreeMap::new());
    for (id, e) in all {
        match e.left_out(&id, whose, friends) {
            Some(why) => *left.entry(why).or_default() += 1,
            None => taken.extend(entry(id, 0, e.with, e.opted_out)),
        }
    }
    (taken, left)
}

/// Made-up files of the four programs for `account`, whose friends are `friends`: VRCX and VRCX-0 have all of them read at `at`, VRCNext
/// everyone without a date. For the tests, the pictures and the figures.
#[cfg(any(test, feature = "test-support"))]
pub fn made_up(dir: &Path, account: &str, friends: &[String], with: impl Fn(usize) -> Vec<usize>, at: &str) -> Places {
    let vrcx = dir.join("VRCX.sqlite3");
    let db = Connection::open(&vrcx).unwrap();
    let p = va::vrcx_table_prefix(account);
    db.execute_batch(&format!("BEGIN;
        CREATE TABLE {p}_mutual_graph_friends (friend_id TEXT PRIMARY KEY);
        CREATE TABLE {p}_mutual_graph_links (friend_id TEXT NOT NULL, mutual_id TEXT NOT NULL, PRIMARY KEY(friend_id, mutual_id));
        CREATE TABLE {p}_mutual_graph_meta (friend_id TEXT PRIMARY KEY, last_fetched_at TEXT, opted_out INTEGER DEFAULT 0);")).unwrap();
    let mut json = serde_json::Map::new();
    for (i, id) in friends.iter().enumerate() {
        db.execute(&format!("INSERT INTO {p}_mutual_graph_friends VALUES (?1)"), [id]).unwrap();
        db.execute(&format!("INSERT INTO {p}_mutual_graph_meta VALUES (?1, ?2, 0)"), [id.as_str(), at]).unwrap();
        for w in with(i) {
            db.execute(&format!("INSERT INTO {p}_mutual_graph_links VALUES (?1, ?2)"), [id, &friends[w]]).unwrap();
        }
        json.insert(id.clone(), serde_json::json!({ "mutualIds": with(i).into_iter().map(|w| friends[w].clone()).collect::<Vec<_>>(), "optedOut": false }));
    }
    db.execute_batch("COMMIT").unwrap();
    let vrcnext = dir.join("VRCNext");
    std::fs::create_dir_all(vrcnext.join("Caches")).unwrap();
    std::fs::write(vrcnext.join("settings.json"), serde_json::json!({ "Accounts": [{ "UserId": account, "IsPrimary": true }] }).to_string()).unwrap();
    let mut bytes = vec![0xEF, 0xBB, 0xBF];
    bytes.extend(serde_json::to_vec(&json).unwrap());
    std::fs::write(cache(&vrcnext), bytes).unwrap();
    Places { vrcx: vec![(Origin::Vrcx, vrcx)], vrcnext: Some(vrcnext) }
}

#[cfg(test)]
mod tests {
    use super::super::Reader;
    use super::*;

    const ME: &str = "usr_00000000-1262-4a00-8000-00000000000f";
    const NOW: i64 = 1_790_000_000;
    const AT: &str = "2026-06-01T10:20:30.123Z";

    struct Dir(PathBuf);
    impl Dir {
        fn new(name: &str) -> Dir {
            let dir = std::env::temp_dir().join(format!("orbiters-friend-graph-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Dir(dir)
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn id(i: usize) -> String {
        format!("usr_{i:08x}-1262-4000-8000-{i:012x}")
    }
    fn set(ids: impl IntoIterator<Item = usize>) -> HashSet<String> {
        ids.into_iter().map(id).collect()
    }
    fn of(all: &[Record], i: usize) -> Option<(i64, Vec<String>, bool, Origin)> {
        all.iter().find(|r| r.0 == id(i)).map(|(_, at, k)| (*at, k.with.clone(), k.refused, k.from))
    }
    fn next(dir: &Path, json: serde_json::Value) {
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend(json.to_string().into_bytes());
        std::fs::write(cache(dir), bytes).unwrap();
    }

    /// VRCX: only who has a row of having been read, with the time it says; a refusal is one, not the links of before; and nobody of another
    /// account. A record half a year old is drawn, and is due.
    #[test]
    fn vrcxs_records_keep_their_own_time_and_a_failed_read_is_none() {
        let dir = Dir::new("vrcx");
        let friends: Vec<String> = (0..6).map(id).collect();
        let places = made_up(dir.path(), ME, &friends, |i| if i == 5 { vec![] } else { vec![(i + 1) % 5] }, AT);
        let places = Places { vrcnext: None, ..places };
        let p = va::vrcx_table_prefix(ME);
        let db = Connection::open(&places.vrcx[0].1).unwrap();
        db.execute_batch(&format!("DELETE FROM {p}_mutual_graph_friends WHERE friend_id = '{}'; UPDATE {p}_mutual_graph_meta SET opted_out = 1 WHERE friend_id = '{}'; DELETE FROM {p}_mutual_graph_meta WHERE friend_id = '{}'", id(1), id(2), id(3))).unwrap();
        let all = places.read(ME, &set(0..6), NOW);
        let at = 1_780_309_230;
        assert_eq!(of(&all, 0), Some((at, vec![id(1)], false, Origin::Vrcx)));
        assert_eq!(of(&all, 1), None, "its read failed");
        assert_eq!(of(&all, 2), Some((at, vec![], true, Origin::Vrcx)));
        assert_eq!(of(&all, 3), Some((0, vec![id(4)], false, Origin::Vrcx)), "no date: older than any");
        assert_eq!(of(&all, 5), Some((at, vec![], false, Origin::Vrcx)), "read, and nobody in common");
        assert!(places.read(&id(9), &set(0..6), NOW).is_empty(), "another account's");
        // In the graph: drawn at once, and not taken for fresh.
        let (friends, mut r) = (friends[..1].to_vec(), Reader::of("me", [], 0));
        r.take(all, NOW);
        let input = r.input("me", &friends, NOW);
        assert_eq!((input.common.len(), input.old, input.from.clone()), (1, 1, vec![Origin::Vrcx]));
        assert_eq!(r.turn(&friends, NOW), super::super::Turn::Ask { friend: id(0), offset: 0 });
        assert_eq!(r.turn(&friends, at + 86_400), super::super::Turn::Done, "it is of that day, not of the day it came");
    }

    /// VRCNext's file: undated, an empty list is no answer, whoever is no friend any more goes from the lists and takes no list along.
    /// Its database's dated record wins.
    #[test]
    fn vrcnexts_file_is_undated_and_its_empty_lists_say_nothing() {
        let dir = Dir::new("next");
        let friends: Vec<String> = (0..4).map(id).collect();
        let root = made_up(dir.path(), ME, &friends, |_| vec![], AT).vrcnext.unwrap();
        next(&root, serde_json::json!({ id(0): { "mutualIds": [id(1), id(70)], "optedOut": false }, id(1): { "mutualIds": [], "optedOut": false }, id(2): { "mutualIds": [], "optedOut": true }, id(3): { "mutualIds": [id(0)], "optedOut": false } }));
        let db = Connection::open(root.join("VRCNData.db")).unwrap();
        db.execute_batch("CREATE TABLE user_tracking (user_id TEXT PRIMARY KEY, mutuals TEXT NOT NULL DEFAULT '', mutuals_cached_at TEXT NOT NULL DEFAULT '')").unwrap();
        db.execute("INSERT INTO user_tracking VALUES (?1, ?2, '2026-06-01T10:20:30.1234567Z')", [id(3), serde_json::json!({ "mutuals": [{ "id": id(2), "displayName": "x" }], "optedOut": false }).to_string()]).unwrap();
        let all = Places { vrcx: vec![], vrcnext: Some(root) }.read(ME, &set(0..4), NOW);
        assert_eq!(of(&all, 0), Some((0, vec![id(1)], false, Origin::Vrcnext)));
        assert_eq!(of(&all, 1), None);
        assert_eq!(of(&all, 2), Some((0, vec![], true, Origin::Vrcnext)));
        assert_eq!(of(&all, 3), Some((1_780_309_230, vec![id(2)], false, Origin::Vrcnext)));
    }

    /// A file that two accounts wrote: a list with one person who is no friend any more is this account's, one with a few shared friends
    /// is the other's; and none at all when VRCNext never had this account.
    #[test]
    fn of_a_shared_file_only_what_fits_the_account_is_taken() {
        let dir = Dir::new("shared");
        let friends: Vec<String> = (0..20).map(id).collect();
        let root = made_up(dir.path(), ME, &friends, |_| vec![], AT).vrcnext.unwrap();
        let ids = |r: std::ops::Range<usize>, more: std::ops::Range<usize>| r.chain(more).map(id).collect::<Vec<_>>();
        next(&root, serde_json::json!({
            id(0): { "mutualIds": ids(1..9, 90..91) },
            id(1): { "mutualIds": ids(2..5, 90..100) },
            id(2): { "mutualIds": ids(3..4, 0..0) },
            id(3): { "mutualIds": ids(4..7, 90..91) },
            id(4): { "mutualIds": [], "optedOut": true },
        }));
        let places = Places { vrcx: vec![], vrcnext: Some(root.clone()) };
        let taken = || {
            let mut ids: Vec<String> = places.read(ME, &set(0..20), NOW).into_iter().map(|r| r.0).collect();
            ids.sort();
            ids
        };
        // Folders of profiles that were opened are no accounts: short lists and those with people who are no friends any more are theirs.
        for i in 500..507 {
            std::fs::create_dir_all(root.join("Caches").join("Profiles").join(id(i))).unwrap();
        }
        assert_eq!(taken(), (0..5).map(id).collect::<Vec<_>>());
        // A further account that was taken off the list leaves its database.
        let other = root.join(format!("{}_VRCNData.db", id(500)));
        std::fs::write(&other, b"").unwrap();
        assert_eq!(taken(), [id(0), id(3)]);
        assert_eq!(places.of_vrcnexts_file(ME, &set(0..20)), Some((2, BTreeMap::from([(Why::MayBeAnothers, 3)]))));
        std::fs::remove_file(&other).unwrap();
        std::fs::write(root.join("settings.json"), serde_json::json!({ "Accounts": [{ "UserId": id(500) }] }).to_string()).unwrap();
        assert!(taken().is_empty());
    }

    /// A database its program holds, one that is no database, tables of another shape and half a file: nothing comes of them, nothing happens
    /// to them, and the others are read all the same.
    #[test]
    fn a_damaged_or_held_file_harms_nothing() {
        let dir = Dir::new("held");
        let friends: Vec<String> = (0..4).map(id).collect();
        let good = made_up(dir.path(), ME, &friends, |i| vec![(i + 1) % 4], AT);
        let noise = dir.path().join("noise.sqlite3");
        std::fs::write(&noise, vec![7u8; 9000]).unwrap();
        let odd = dir.path().join("odd.sqlite3");
        Connection::open(&odd).unwrap().execute_batch(&format!("CREATE TABLE {}_mutual_graph_friends (who BLOB)", va::vrcx_table_prefix(ME))).unwrap();
        let next = good.vrcnext.clone().unwrap();
        let whole = std::fs::read(cache(&next)).unwrap();
        std::fs::write(cache(&next), &whole[..whole.len() / 2]).unwrap();
        // Held as VRCX does while it writes.
        let held = Connection::open(&good.vrcx[0].1).unwrap();
        held.execute_batch("BEGIN EXCLUSIVE").unwrap();
        let before: Vec<Vec<u8>> = [&noise, &odd, &good.vrcx[0].1, &cache(&next)].iter().map(|p| std::fs::read(p).unwrap()).collect();
        let places = Places { vrcx: vec![(Origin::Vrcx0, noise.clone()), (Origin::Vrcx0, odd.clone()), good.vrcx[0].clone()], vrcnext: Some(next.clone()) };
        let read = places.read(ME, &set(0..4), NOW);
        assert!(read.len() == 4 || read.is_empty(), "a copy of it, or nothing");
        assert_eq!(before, [&noise, &odd, &good.vrcx[0].1, &cache(&next)].iter().map(|p| std::fs::read(p).unwrap()).collect::<Vec<_>>());
        held.execute_batch("ROLLBACK").unwrap();
        assert_eq!(places.read(ME, &set(0..4), NOW).len(), 4);
    }
}
