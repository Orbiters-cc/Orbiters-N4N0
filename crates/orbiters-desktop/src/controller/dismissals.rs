//! What was put away here on Home's list (boops; a copy's invites and invite requests), kept on this computer so that it stays put
//! away across restarts (batch 1203, Enzo: "the boop dismisses are not well saved because when orbiters n4n0 restarts, the ones I
//! dismissed come back").
//!
//! **Why they came back**: the record's file was asked of `paths::roots()`, which names folders only where the app gives them (Android,
//! the screenshot harness): on Windows and on a Mac it is `None`, so nothing was ever written or read, and every dismissal lived in
//! memory until the next start, when VRChat (or VRCX's / VRCNext's copy) listed the boop again. It is now `paths::config_dir()`.
//!
//! **One record**, per VRChat account (the one whose list it was put away from; "" for a copy read without a sign-in), written whole and
//! atomically (a temporary file renamed over it), read before the first list is shown (the list kept from the last run included).
//! Each entry is kept [`KEEP_FOR`] (VRChat lists a boop for days; a dismissal older than that has nothing left to hide), at most
//! [`MOST`] an account, the oldest going first.
//!
//! **Its keys** are the same whichever source lists the item: VRChat's notification id (VRChat's own reads, its live updates, and VRCX's
//! and VRCNext's copies all carry it), and for a boop also who sent it and the minute it came (`boop:<sender>:<minute>`), which the
//! same boop has in every source even where an id differs (VRChat's v1 and v2 notifications of one boop). A boop is put away when either
//! is. Social's conversations keep their own history: a boop put away here leaves the list of what is new, never the conversation.
//! My devices (when on) carries the same dismissal by its id and puts it in this same record on the other devices
//! (`Controller::launcher_dismissed_elsewhere`): there is no second store.

use orbiters_core::launcher::Boop;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// How long a dismissal is kept (seconds).
pub const KEEP_FOR: i64 = 30 * 24 * 3600;
/// The most kept for one account: the oldest go first.
pub const MOST: usize = 1000;

/// The record: for each VRChat account, its keys and when each was put away (Unix seconds).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Dismissals {
    accounts: BTreeMap<String, BTreeMap<String, i64>>,
}

/// A boop's other key: who sent it and the minute it came.
pub fn boop_key(from: &str, received_at: i64) -> String {
    format!("boop:{from}:{}", received_at.div_euclid(60))
}

impl Dismissals {
    /// Whether `id` was put away, under any account (VRChat's ids are its own, whoever's list it was).
    pub fn has_id(&self, id: &str) -> bool {
        self.accounts.values().any(|keys| keys.contains_key(id))
    }

    /// Whether boop `b` was put away: by its id, or by who sent it within a minute of when it came (its time read from another source
    /// may fall in the minute next to it).
    pub fn has_boop(&self, b: &Boop) -> bool {
        if self.has_id(&b.id) {
            return true;
        }
        b.received_at > 0 && !b.from_id.is_empty() && [-60, 0, 60].iter().any(|d| self.has_id(&boop_key(&b.from_id, b.received_at + d)))
    }

    /// Puts away `id` (and, for a boop, its other key) for `account`, at `at`.
    pub fn add(&mut self, account: &str, id: &str, boop: Option<&Boop>, at: i64) {
        let keys = self.accounts.entry(account.to_string()).or_default();
        keys.entry(id.to_string()).or_insert(at);
        if let Some(b) = boop.filter(|b| b.received_at > 0 && !b.from_id.is_empty()) {
            keys.entry(boop_key(&b.from_id, b.received_at)).or_insert(at);
        }
        self.prune(at);
    }

    /// Takes back what was put away of these boops (Undo): their ids and their other keys, whatever the account.
    pub fn remove(&mut self, boops: &[Boop]) {
        for keys in self.accounts.values_mut() {
            for b in boops {
                keys.remove(&b.id);
                keys.remove(&boop_key(&b.from_id, b.received_at));
            }
        }
        self.accounts.retain(|_, keys| !keys.is_empty());
    }

    /// What is older than [`KEEP_FOR`] goes, and each account keeps its [`MOST`] newest.
    pub fn prune(&mut self, at: i64) {
        for keys in self.accounts.values_mut() {
            keys.retain(|_, t| at - *t < KEEP_FOR);
            if keys.len() > MOST {
                let mut newest: Vec<(String, i64)> = std::mem::take(keys).into_iter().collect();
                newest.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
                newest.truncate(MOST);
                *keys = newest.into_iter().collect();
            }
        }
        self.accounts.retain(|_, keys| !keys.is_empty());
    }

    /// How many are kept, all accounts together.
    pub fn len(&self) -> usize {
        self.accounts.values().map(BTreeMap::len).sum()
    }

    /// The record in `file` (nothing when there is none or it cannot be read), pruned at `at`. A file of before (one map of ids) is
    /// read as nobody's account.
    pub fn load(file: Option<&Path>, at: i64) -> Self {
        let Some(bytes) = file.and_then(|f| std::fs::read(f).ok()) else { return Self::default() };
        let mut kept = serde_json::from_slice::<Self>(&bytes)
            .ok()
            .or_else(|| serde_json::from_slice::<BTreeMap<String, i64>>(&bytes).ok().map(|ids| Self { accounts: BTreeMap::from([(String::new(), ids)]) }))
            .unwrap_or_default();
        kept.prune(at);
        kept
    }

    /// Written whole and atomically to `file` (none: kept in memory, true). Whether it was.
    pub fn save(&self, file: Option<&Path>) -> bool {
        let Some(file) = file else { return true };
        let Ok(bytes) = serde_json::to_vec(self) else { return false };
        if let Some(dir) = file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let tmp = file.with_extension("json.tmp");
        let written = std::fs::write(&tmp, bytes).is_ok() && std::fs::rename(&tmp, file).is_ok();
        if !written {
            orbiters_core::log_warn!("launcher: the dismissals could not be kept in {file}", file = file.display()); // i18n: not shown (the log)
        }
        written
    }
}

#[cfg(test)]
thread_local! {
    /// Tests: where this thread's controller keeps the record (none: in memory, never the person's own file).
    pub(super) static TEST_FILE: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// Where the record is kept: beside the settings (`%APPDATA%\Orbiters\Desktop\launcher-dismissed.json` on Windows). Tests: their own
/// temporary file when they give one, else nowhere.
pub fn file() -> Option<PathBuf> {
    #[cfg(test)]
    {
        TEST_FILE.with(|f| f.borrow().clone())
    }
    #[cfg(not(test))]
    {
        Some(orbiters_core::paths::config_dir().join("launcher-dismissed.json"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KIRA: &str = "usr_00000000-0000-4000-8000-00000000000a";

    fn boop(id: &str, from: &str, at: i64) -> Boop {
        Boop { id: id.into(), from_id: from.into(), from_name: "Kira Sample".into(), from_icon: String::new(), emoji: None, received_at: at }
    }

    /// Kept on disk and read back as it was; a file of before (one map of ids) still counts; a boop is known by its id or by who sent it
    /// within a minute of when it came, whichever source lists it.
    #[test]
    fn the_record_survives_a_restart_and_knows_a_boop_from_any_source() {
        let dir = std::env::temp_dir().join(format!("orbiters-dismissals-{}", uuid::Uuid::new_v4().simple()));
        let file = dir.join("launcher-dismissed.json");
        let at = 1_765_000_000;
        let mut d = Dismissals::default();
        d.add("usr_me", "not_v2_1", Some(&boop("not_v2_1", KIRA, at - 100)), at);
        assert!(d.save(Some(&file)));
        let back = Dismissals::load(Some(&file), at + 10);
        assert_eq!(back, d, "read back whole");
        assert!(back.has_boop(&boop("not_v2_1", KIRA, at - 100)));
        assert!(back.has_boop(&boop("not_v1_9", KIRA, at - 100 + 30)), "the same boop under another id, its time a little apart");
        assert!(!back.has_boop(&boop("not_v1_9", KIRA, at - 100 + 600)), "another boop of the same friend ten minutes later");
        assert!(!back.has_boop(&boop("not_v1_9", "usr_00000000-0000-4000-8000-00000000000b", at - 100)), "another friend's");
        // A file of before.
        std::fs::write(&file, br#"{"not_old":1765000000}"#).unwrap();
        assert!(Dismissals::load(Some(&file), at + 10).has_id("not_old"));
        // Unreadable: nothing, and nothing breaks.
        std::fs::write(&file, b"{").unwrap();
        assert_eq!(Dismissals::load(Some(&file), at).len(), 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Bounded: what is older than its time goes, and an account keeps its newest [`MOST`]. Undo takes back both of a boop's keys.
    #[test]
    fn it_stays_small_and_undo_takes_a_boop_back() {
        let at = 1_765_000_000;
        let mut d = Dismissals::default();
        d.add("usr_me", "not_old", None, at - KEEP_FOR - 1);
        d.add("usr_me", "not_new", None, at);
        assert!(!d.has_id("not_old") && d.has_id("not_new"));
        for i in 0..(MOST + 20) {
            d.add("usr_me", &format!("not_{i:05}"), None, at + i as i64);
        }
        assert_eq!(d.len(), MOST);
        assert!(d.has_id(&format!("not_{:05}", MOST + 19)) && !d.has_id("not_00000"), "the oldest went first");
        let b = boop("not_b", KIRA, at);
        d.add("", "not_b", Some(&b), at + 5_000);
        assert!(d.has_boop(&b));
        d.remove(std::slice::from_ref(&b));
        assert!(!d.has_boop(&b));
    }
}
