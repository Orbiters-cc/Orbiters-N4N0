//! What's new (batch 1216 [6]): the notes of the version that runs, shown once in a window when the app first starts on
//! a new stable version, and on request from Settings > About.
//!
//! The notes travel only inside the feed's signed release (`orbiters_update::Release::notes`, Markdown with its
//! translations: `orbiters_update::notes_in`); the installed build does not carry its own. So this computer keeps them
//! as it meets them ([`FILE`] in the settings folder, written by the service alone):
//! - when an update is found, before its download (the notes of every version downloaded, also one replaced by a newer
//!   download before a restart);
//! - at the first start of an update, from the downloaded update's note (`updates/ready.json`, still there, marked
//!   started): the running version's notes are on this computer at its first start, with no request;
//! - when a look finds this very version on the feed ("up to date"): a fresh install has them a few seconds after it starts.
//!
//! Whether the window shows them at this start is [`to_show`]: a stable version newer than the last one whose notes were
//! seen, with the notes kept of every stable version in between, newest first. Never for a nightly or development build
//! (a nightly comes every day: its notes open from About), never on a fresh install. The last version seen is written
//! once the window was closed, or at once when there is nothing to show, so an app started hidden (with Windows, into
//! VR) shows them the first time its window is shown, in that session or the next.

use orbiters_update::channels::is_stable_version;
use orbiters_update::is_newer;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// In the settings folder.
pub const FILE: &str = "release-notes.json";
/// The versions whose notes are kept, newest first.
const KEEP: usize = 12;

/// One version's notes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    pub version: String,
    /// When it was published (RFC 3339), or empty.
    #[serde(default)]
    pub released: String,
    /// Markdown, English then its translations (`orbiters_update::notes_in`).
    #[serde(default)]
    pub notes: String,
}

impl Kept {
    /// The notes in the language shown now, else English.
    pub fn text(&self) -> &str {
        orbiters_update::notes_in(&self.notes, orbiters_i18n::language().tag())
    }
}

/// What [`FILE`] holds.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Store {
    /// The newest version whose notes were seen, or that ran with nothing to show.
    #[serde(default)]
    pub seen: Option<String>,
    #[serde(default)]
    pub kept: Vec<Kept>,
}

/// Semantic order, newest first; what does not read as a version last.
fn newest_first(a: &str, b: &str) -> std::cmp::Ordering {
    match (semver::Version::parse(a), semver::Version::parse(b)) {
        (Ok(a), Ok(b)) => b.cmp(&a),
        (Ok(_), Err(_)) => std::cmp::Ordering::Less,
        (Err(_), Ok(_)) => std::cmp::Ordering::Greater,
        _ => a.cmp(b),
    }
}

impl Store {
    /// Keeps `version`'s notes (in place of those kept before); the newest [`KEEP`] versions stay. Whether it changed.
    pub fn keep(&mut self, version: &str, released: &str, notes: &str) -> bool {
        if notes.trim().is_empty() || semver::Version::parse(version).is_err() {
            return false;
        }
        let kept = Kept { version: version.to_string(), released: released.to_string(), notes: notes.trim().to_string() };
        if self.kept.iter().any(|k| *k == kept) {
            return false;
        }
        self.kept.retain(|k| k.version != version);
        self.kept.push(kept);
        self.kept.sort_by(|a, b| newest_first(&a.version, &b.version));
        self.kept.truncate(KEEP);
        true
    }

    /// The notes kept of `running` and the versions before it, newest first: what About's "What's new" opens.
    pub fn up_to(&self, running: &str) -> Vec<Kept> {
        let mut out: Vec<Kept> = self.kept.iter().filter(|k| k.version == running || is_newer(running, &k.version)).cloned().collect();
        out.sort_by(|a, b| newest_first(&a.version, &b.version));
        out
    }

    /// `running`'s notes were seen (or there were none to show): the newer of it and what was seen before. Whether it changed.
    pub fn mark_seen(&mut self, running: &str) -> bool {
        let newer = match &self.seen {
            None => true,
            Some(seen) => is_newer(running, seen),
        };
        if newer {
            self.seen = Some(running.to_string());
        }
        newer
    }
}

/// The notes to show when the app starts as `running`, newest first; `updated`: this start is the first after an update
/// installed it (its downloaded update says so).
pub fn to_show(running: &str, store: &Store, updated: bool) -> Vec<Kept> {
    // A nightly or a development build: never on its own (About opens them).
    if !is_stable_version(running) {
        return Vec::new();
    }
    let since = match &store.seen {
        Some(seen) if !is_newer(running, seen) => return Vec::new(),
        Some(seen) => Some(seen.as_str()),
        // Nothing seen yet: a fresh install shows nothing; the first start after an update shows that version's notes.
        None if !updated => return Vec::new(),
        None => None,
    };
    store
        .up_to(running)
        .into_iter()
        .filter(|k| is_stable_version(&k.version) && since.is_none_or(|seen| is_newer(&k.version, seen)) && (since.is_some() || k.version == running))
        .collect()
}

/// The version What's new is about: this build's. A development build may be told another
/// (`ORBITERS_WHATS_NEW_AS=0.3.14`) to see the window as a stable install meets it.
pub fn running() -> String {
    #[cfg(debug_assertions)]
    if let Some(v) = std::env::var("ORBITERS_WHATS_NEW_AS").ok().filter(|v| !v.trim().is_empty()) {
        return v.trim().to_string();
    }
    orbiters_core::app_version().to_string()
}

/// The file in the settings folder.
pub fn file() -> PathBuf {
    orbiters_core::paths::config_dir().join(FILE)
}

/// What the file holds; nothing when it cannot be read.
pub fn read() -> Store {
    read_at(&file())
}

pub fn read_at(path: &Path) -> Store {
    std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn write_at(path: &Path, store: &Store) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let json = serde_json::to_vec_pretty(store).map_err(std::io::Error::other)?;
    orbiters_core::write_atomic(path, &json)
}

/// When a release was published, as a date in the language shown ("13 Dec 2026"); empty when unknown.
pub fn date(released: &str) -> String {
    crate::words::local_date(released).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(seen: Option<&str>, kept: &[&str]) -> Store {
        let mut s = Store { seen: seen.map(String::from), kept: Vec::new() };
        for v in kept {
            assert!(s.keep(v, "2026-12-13T10:00:00Z", &format!("- notes of {v}")));
        }
        s
    }

    fn versions(k: &[Kept]) -> Vec<&str> {
        k.iter().map(|k| k.version.as_str()).collect()
    }

    #[test]
    fn a_fresh_install_shows_nothing_and_remembers_its_version() {
        let mut s = store(None, &["0.3.14"]);
        assert!(to_show("0.3.14", &s, false).is_empty(), "no update installed it");
        assert!(s.mark_seen("0.3.14"));
        assert!(to_show("0.3.14", &s, false).is_empty());
    }

    #[test]
    fn the_same_version_again_shows_nothing() {
        let s = store(Some("0.3.14"), &["0.3.14"]);
        assert!(to_show("0.3.14", &s, false).is_empty());
        assert!(to_show("0.3.14", &s, true).is_empty(), "a reinstall of the same version");
    }

    #[test]
    fn stable_to_stable_shows_the_new_version_s_notes() {
        let s = store(Some("0.3.13"), &["0.3.13", "0.3.14"]);
        assert_eq!(versions(&to_show("0.3.14", &s, true)), vec!["0.3.14"]);
    }

    #[test]
    fn several_versions_jumped_show_every_one_kept_newest_first() {
        let s = store(Some("0.3.11"), &["0.3.11", "0.3.12", "0.3.14", "0.3.13", "0.3.15-nightly.3", "0.3.15"]);
        assert_eq!(versions(&to_show("0.3.14", &s, true)), vec!["0.3.14", "0.3.13", "0.3.12"], "nothing newer than what runs, nothing seen before");
    }

    #[test]
    fn nightly_to_nightly_never_interrupts() {
        let s = store(Some("0.3.15-nightly.13"), &["0.3.15-nightly.13", "0.3.15-nightly.14"]);
        assert!(to_show("0.3.15-nightly.14", &s, true).is_empty());
        assert!(to_show("0.3.15-dev.2", &s, true).is_empty(), "nor a development build");
        // About still opens them, newest first.
        assert_eq!(versions(&s.up_to("0.3.15-nightly.14")), vec!["0.3.15-nightly.14", "0.3.15-nightly.13"]);
    }

    #[test]
    fn nightly_to_stable_shows_the_stable_notes_only() {
        let mut s = store(None, &["0.3.14", "0.3.15-nightly.13", "0.3.15-nightly.14", "0.3.15"]);
        // The nightlies ran with nothing to show: each was marked seen.
        assert!(s.mark_seen("0.3.15-nightly.13") && s.mark_seen("0.3.15-nightly.14"));
        assert_eq!(versions(&to_show("0.3.15", &s, true)), vec!["0.3.15"], "not the nightlies' notes, not 0.3.14's (seen before them)");
    }

    #[test]
    fn started_hidden_the_notes_wait_for_the_window() {
        // A start with nothing marked: the notes stay to show until the window is closed on them (UpdateAction::NotesSeen).
        let mut s = store(Some("0.3.13"), &["0.3.14"]);
        assert_eq!(versions(&to_show("0.3.14", &s, true)), vec!["0.3.14"]);
        // The window never showed in that session: the next start still shows them (not "just updated" any more).
        assert_eq!(versions(&to_show("0.3.14", &s, false)), vec!["0.3.14"]);
        assert!(s.mark_seen("0.3.14"));
        assert!(to_show("0.3.14", &s, false).is_empty());
    }

    #[test]
    fn going_back_a_version_never_lowers_what_was_seen() {
        let mut s = store(Some("0.3.14"), &["0.3.13", "0.3.14"]);
        assert!(!s.mark_seen("0.3.13"));
        assert_eq!(s.seen.as_deref(), Some("0.3.14"));
        assert!(to_show("0.3.13", &s, true).is_empty());
    }

    #[test]
    fn no_notes_kept_shows_nothing_and_the_newest_twelve_stay() {
        assert!(to_show("0.3.14", &store(Some("0.3.13"), &[]), true).is_empty());
        let many: Vec<String> = (0..20).map(|n| format!("0.3.{n}")).collect();
        let s = store(None, &many.iter().map(String::as_str).collect::<Vec<_>>());
        assert_eq!(s.kept.len(), KEEP);
        assert_eq!(s.kept[0].version, "0.3.19");
        let mut s = s;
        assert!(!s.keep("0.3.19", "2026-12-13T10:00:00Z", "- notes of 0.3.19"), "the same notes again change nothing");
        assert!(!s.keep("0.3.20", "", "   "), "empty notes are not kept");
    }

    #[test]
    fn the_file_reads_back() {
        let dir = orbiters_core::paths::stand_ins().join("release-notes-test");
        let path = dir.join(FILE);
        let s = store(Some("0.3.13"), &["0.3.14"]);
        write_at(&path, &s).unwrap();
        assert_eq!(read_at(&path), s);
        assert_eq!(read_at(&dir.join("none.json")), Store::default());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
