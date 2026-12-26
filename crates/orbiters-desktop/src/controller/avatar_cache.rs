//! Public Avatars' cache (batch 1201 E round 5: "it took a while to load even though I already did a search on the desktop
//! page"; then: "keep it much longer than a few hours or days, sometimes we do a search once every two months, but we want
//! it to feel instant right away … a cache weight ceiling, and the cleaning feature cleans those caches"). One cache in the
//! service, which answers the window (over its link) and the menus (in its own process) alike: the lists (VRChat's
//! featured avatars, the account's favourites and own avatars, a maker's, the avatars worn, the databases' searches) and
//! each avatar's details, by what was asked, one small file each in `public-avatars/` in the app's cache folder.
//!
//! An entry is *fresh* a while (shown, nothing asked again: minutes for lists, hours for details), then *stale*: still
//! shown at once, and asked again behind it (the page swaps the new answer in without moving what is in view). It is kept
//! for over a year: what bounds the cache is its weight ([`MOST_BYTES`], [`MOST_FILES`]; the oldest written go first). The
//! avatars' pictures have their own folder (`crate::worlds`, by avatar and address), bounded the same way (500 MB).
//!
//! For the cleaning surfaces, a part of its own: [`measure`] (bytes and files of both folders) and
//! [`Controller::empty_avatar_cache`] / [`empty`] (their contents only, safe at any time, VRChat running or not: it is
//! Orbiters' own; its name on those surfaces is theirs: `cleanable::AVATAR_SEARCH`). It is meant to be cleaned on its own, never with a quick
//! clean: emptied, the next search is no longer instant.
//!
//! Nothing is read at start: an entry's file is read the first time it is asked for, then held in memory.

use orbiters_core::app_log::OrLog as _;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

/// The most the folder may weigh, and the most files it may hold: past either, the oldest written go first.
pub const MOST_BYTES: u64 = 64 << 20;
pub const MOST_FILES: usize = 20_000;
/// The most entries held in memory (each read once from its file): past it, the oldest go (their files stay).
const MOST_HELD: usize = 2_000;
/// Every so many entries written, the folder is brought within its bounds.
const TRIM_EVERY: usize = 32;

/// The folder's name in the app's cache folder.
pub const FOLDER: &str = "public-avatars";
/// The avatars' pictures' folder in the app's cache folder (`crate::worlds`).
pub const PICTURES: &str = "avatars";

/// What the cache weighs on the disk.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Measured {
    pub bytes: u64,
    pub files: u64,
}

/// What emptying it came to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Emptied {
    pub freed: u64,
    pub files: u64,
    /// Entries that could not be removed (in use or protected).
    pub failed: u64,
}

/// Whether `meta` is a link of any kind (a symbolic link, a junction: never followed).
fn is_link(meta: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    meta.file_type().is_symlink()
}

/// The cache's two folders in the app's cache folder `cache_root`: each only when it is a plain folder (no link).
fn folders(cache_root: &std::path::Path) -> Vec<PathBuf> {
    [FOLDER, PICTURES]
        .into_iter()
        .map(|name| cache_root.join(name))
        .filter(|dir| std::fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir() && !is_link(&m)))
        .collect()
}

/// The bytes and files of the cache in the app's cache folder `cache_root` (`orbiters_core::paths::cache_dir()`), links not
/// followed. Cheap: two flat folders.
pub fn measure(cache_root: &std::path::Path) -> Measured {
    let mut out = Measured::default();
    for dir in folders(cache_root) {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            if let Ok(meta) = entry.path().symlink_metadata() {
                if meta.is_file() && !is_link(&meta) {
                    out.bytes += meta.len();
                    out.files += 1;
                }
            }
        }
    }
    out
}

/// Empties the cache in `cache_root`: what is inside its two folders (the folders stay; a link inside goes as a link, never
/// what it points to; nothing else of the app's cache is touched). Safe at any time: a picture or entry written meanwhile
/// is just kept. The service forgets what it held with [`Controller::empty_avatar_cache`].
pub fn empty(cache_root: &std::path::Path) -> Emptied {
    empty_reporting(cache_root, &mut |_| {})
}

/// [`empty`], telling `freed` each entry's bytes as it goes (review C7: Quick clean's bar heard the avatar search only once both
/// folders were empty).
pub fn empty_reporting(cache_root: &std::path::Path, freed: &mut dyn FnMut(u64)) -> Emptied {
    let mut out = Emptied::default();
    for dir in folders(cache_root) {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            let Ok(meta) = path.symlink_metadata() else { continue };
            let bytes = if meta.is_file() { meta.len() } else { 0 };
            let gone = if meta.is_dir() && !is_link(&meta) { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path).or_else(|_| std::fs::remove_dir(&path)) };
            if gone.is_ok() {
                out.freed += bytes;
                freed(bytes);
                out.files += u64::from(meta.is_file());
            } else {
                out.failed += 1;
            }
        }
    }
    out
}

impl super::Controller {
    /// The cleaning surfaces' avatar search row: measured in the app's cache folder.
    pub fn measure_avatar_cache(&self) -> Measured {
        measure(&orbiters_core::paths::cache_dir())
    }

    /// Empties it (on the caller's thread: two flat folders), and forgets what the service held of it in memory: the
    /// next search asks VRChat and the databases again.
    pub fn empty_avatar_cache(&self) -> Emptied {
        self.empty_avatar_cache_reporting(&mut |_| {})
    }

    /// [`Controller::empty_avatar_cache`], telling `freed` each entry's bytes as it goes.
    pub fn empty_avatar_cache_reporting(&self, freed: &mut dyn FnMut(u64)) -> Emptied {
        use orbiters_core::locks::Locked as _;
        let mut cache = self.avatar_cache.locked();
        let out = empty_reporting(&orbiters_core::paths::cache_dir(), freed);
        cache.forget();
        out
    }
}

/// How long an entry of this kind is fresh, and how long it is kept at all (seconds).
pub fn lifetime(key: &str) -> (u64, u64) {
    const MIN: u64 = 60;
    const HOUR: u64 = 3600;
    // Over a year: a search made once every few months still shows at once; weight bounds the cache, not age.
    const KEEP: u64 = 400 * 86400;
    let fresh = match key.split('|').nth(1).unwrap_or_default() {
        "featured" => 10 * MIN,
        "favorites" => 2 * MIN,
        "own" => 5 * MIN,
        "worn" => MIN,
        "search" | "author" => 10 * MIN,
        "details" => 6 * HOUR,
        _ => MIN,
    };
    (fresh, KEEP)
}

#[derive(Clone, Serialize, Deserialize)]
struct Entry {
    /// What was asked (a file found under another key's name is not this one).
    key: String,
    /// When it was written (the cache's clock: Unix seconds in the app).
    at: u64,
    value: serde_json::Value,
}

/// The cache: what is held in memory, the folder it is kept in (none in tests that keep it in memory), its clock.
pub struct AvatarCache {
    held: HashMap<String, Entry>,
    dir: Option<PathBuf>,
    clock: Box<dyn Fn() -> u64 + Send>,
    written: usize,
}

/// Unix seconds now.
pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// An entry's file name: by its key, hashed (keys hold searched words and ids).
fn file_name(key: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest: String = Sha256::digest(key.as_bytes()).iter().take(16).map(|b| format!("{b:02x}")).collect();
    format!("{digest}.json")
}

impl AvatarCache {
    /// The cache kept in `dir` (nothing read now: each entry when first asked for), on `clock`.
    pub fn load(dir: Option<PathBuf>, clock: Box<dyn Fn() -> u64 + Send>) -> Self {
        Self { held: HashMap::new(), dir, clock, written: 0 }
    }

    /// The app's own: in its cache folder.
    pub fn here() -> Self {
        Self::load(Some(orbiters_core::paths::cache_dir().join(FOLDER)), Box::new(now))
    }

    /// The entry under `key`, from memory or else its file.
    fn entry(&mut self, key: &str) -> Option<&Entry> {
        if !self.held.contains_key(key) {
            let file = self.dir.as_ref()?.join(file_name(key));
            let entry: Entry = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
            if entry.key != key {
                return None;
            }
            self.hold(entry);
        }
        self.held.get(key)
    }

    fn hold(&mut self, entry: Entry) {
        if self.held.len() >= MOST_HELD {
            // The oldest half goes from memory (their files stay).
            let mut ats: Vec<u64> = self.held.values().map(|e| e.at).collect();
            ats.sort_unstable();
            let cut = ats[ats.len() / 2];
            self.held.retain(|_, e| e.at > cut);
        }
        self.held.insert(entry.key.clone(), entry);
    }

    /// What is kept under `key`, and whether it is stale (shown, then asked again); none when nothing is kept or it is past
    /// its keeping.
    pub fn get<T: DeserializeOwned>(&mut self, key: &str) -> Option<(T, bool)> {
        let t = (self.clock)();
        let e = self.entry(key)?;
        let age = t.saturating_sub(e.at);
        let (fresh, keep) = lifetime(key);
        if age >= keep {
            return None;
        }
        Some((serde_json::from_value(e.value.clone()).ok()?, age >= fresh))
    }

    /// Whether `key` was written within `seconds` (a request just answered by another asker).
    pub fn written_within(&mut self, key: &str, seconds: u64) -> bool {
        let t = (self.clock)();
        self.entry(key).is_some_and(|e| t.saturating_sub(e.at) < seconds)
    }

    /// `value` kept under `key` now: held, and its file written; now and then the folder is brought within its bounds.
    pub fn put<T: Serialize>(&mut self, key: &str, value: &T) {
        self.put_where(key, value, true);
    }

    /// [`Self::put`] in memory alone: what was read through another of the member's computers is on no disk here as it is.
    pub fn put_here<T: Serialize>(&mut self, key: &str, value: &T) {
        self.put_where(key, value, false);
    }

    fn put_where<T: Serialize>(&mut self, key: &str, value: &T, disk: bool) {
        let Ok(value) = serde_json::to_value(value) else { return };
        let entry = Entry { key: key.to_string(), at: (self.clock)(), value };
        if let Some(dir) = self.dir.as_ref().filter(|_| disk) {
            if let Ok(bytes) = serde_json::to_vec(&entry) {
                std::fs::create_dir_all(dir).or_log("a folder could not be made");
                orbiters_core::write_atomic(&dir.join(file_name(key)), &bytes).or_log("a file could not be written");
                if self.written % TRIM_EVERY == 0 {
                    orbiters_core::trim_folder(dir, MOST_FILES, MOST_BYTES);
                }
                self.written += 1;
            }
        }
        self.hold(entry);
    }

    /// Everything held in memory forgotten (its folder was emptied: Clean VRChat's cache).
    pub fn forget(&mut self) {
        self.held.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Arc;

    fn clock() -> (Arc<AtomicU64>, Box<dyn Fn() -> u64 + Send>) {
        let t = Arc::new(AtomicU64::new(1_000_000));
        let c = t.clone();
        (t, Box::new(move || c.load(Ordering::Relaxed)))
    }

    /// Fresh, then stale (shown and asked again) on each kind's own lifetime; still there months later and after a
    /// restart (read back from its file when first asked for); gone once its folder is emptied and forgotten.
    #[test]
    fn entries_go_stale_and_are_kept_for_months_between_starts() {
        let dir = std::env::temp_dir().join(format!("orbiters-tests-avatar-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (t, c) = clock();
        let mut cache = AvatarCache::load(Some(dir.clone()), c);
        cache.put("usr_a|featured|0", &vec!["one", "two"]);
        cache.put("-|details|avtr_x", &"details");
        cache.put("-|search|fox|0", &vec!["Paper Fox"]);
        assert_eq!(cache.get::<Vec<String>>("usr_a|featured|0"), Some((vec!["one".into(), "two".into()], false)));
        t.fetch_add(11 * 60, Ordering::Relaxed);
        assert_eq!(cache.get::<Vec<String>>("usr_a|featured|0").map(|(_, stale)| stale), Some(true), "stale after ten minutes: shown, asked again");
        assert_eq!(cache.get::<String>("-|details|avtr_x").map(|(_, stale)| stale), Some(false), "details stay fresh for hours");
        // Two months on, restarted: read back from the folder, shown at once (stale: asked again behind it).
        let (t2, c2) = clock();
        t2.store(t.load(Ordering::Relaxed) + 61 * 86400, Ordering::Relaxed);
        let mut again = AvatarCache::load(Some(dir.clone()), c2);
        assert_eq!(again.get::<Vec<String>>("-|search|fox|0"), Some((vec!["Paper Fox".into()], true)));
        assert!(again.get::<String>("-|details|avtr_x").is_some());
        assert!(again.get::<String>("-|search|wolf|0").is_none(), "never searched");
        // Past its keeping (over a year): gone.
        t2.fetch_add(400 * 86400, Ordering::Relaxed);
        assert!(again.get::<String>("-|details|avtr_x").is_none());
        // Emptied by Clean VRChat's cache: nothing left once forgotten.
        let _ = std::fs::remove_dir_all(&dir);
        again.forget();
        t2.store(t.load(Ordering::Relaxed), Ordering::Relaxed);
        assert!(again.get::<Vec<String>>("-|search|fox|0").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The cleaning surfaces' part: measured (bytes, files of both folders, links not followed), emptied (contents only,
    /// the folders stay, nothing else of the app's cache touched), then forgotten in memory.
    #[test]
    fn measured_and_emptied_on_their_own() {
        let root = std::env::temp_dir().join(format!("orbiters-tests-avatar-cache-clean-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for (dir, file, bytes) in [(FOLDER, "a.json", 300), (FOLDER, "b.json", 200), (PICTURES, "avtr_x-1.png", 700), ("worlds", "wrld_y-1.png", 900)] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
            std::fs::write(root.join(dir).join(file), vec![1u8; bytes]).unwrap();
        }
        assert_eq!(measure(&root), Measured { bytes: 1200, files: 3 });
        let (_, c) = clock();
        let mut cache = AvatarCache::load(Some(root.join(FOLDER)), c);
        cache.put("-|search|fox|0", &1);
        let freed = empty(&root);
        cache.forget();
        assert_eq!(freed.failed, 0);
        assert_eq!(freed.files, 4, "the three, and the entry written since");
        assert!(cache.get::<usize>("-|search|fox|0").is_none());
        assert_eq!(measure(&root), Measured::default());
        assert!(root.join(FOLDER).is_dir() && root.join(PICTURES).is_dir(), "the folders stay");
        assert!(root.join("worlds").join("wrld_y-1.png").exists(), "nothing else of the app's");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Review C7: Quick clean's bar hears the avatar search's entries one by one as they go, adding up to what was freed (it heard
    /// one figure once both folders were empty).
    #[test]
    fn emptying_tells_each_entry_as_it_goes() {
        let root = std::env::temp_dir().join(format!("orbiters-tests-avatar-cache-progress-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for (dir, file, bytes) in [(FOLDER, "a.json", 300), (FOLDER, "b.json", 200), (PICTURES, "avtr_x-1.png", 700)] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
            std::fs::write(root.join(dir).join(file), vec![1u8; bytes]).unwrap();
        }
        let mut heard = Vec::new();
        let freed = empty_reporting(&root, &mut |b| heard.push(b));
        heard.sort_unstable();
        assert_eq!(heard, [200, 300, 700], "one report per entry removed");
        assert_eq!(freed.freed, 1_200);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Bounded by weight: past its most files the oldest written go first; memory holds at most so many.
    #[test]
    fn the_oldest_go_first_past_the_ceiling() {
        let dir = std::env::temp_dir().join(format!("orbiters-tests-avatar-cache-bounds-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (t, c) = clock();
        let mut cache = AvatarCache::load(None, c);
        for n in 0..(MOST_HELD + 10) {
            t.fetch_add(1, Ordering::Relaxed);
            cache.put(&format!("-|search|q{n}|0"), &n);
        }
        assert!(cache.held.len() <= MOST_HELD);
        assert!(cache.get::<usize>(&format!("-|search|q{}|0", MOST_HELD + 9)).is_some());
        assert!(cache.written_within(&format!("-|search|q{}|0", MOST_HELD + 9), 5));
        // On disk: files over the ceiling go, the oldest written first.
        std::fs::create_dir_all(&dir).unwrap();
        for n in 0..5u64 {
            let f = dir.join(format!("{n}.json"));
            std::fs::write(&f, vec![b' '; 40]).unwrap();
            std::fs::File::options().write(true).open(&f).unwrap().set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000 + n)).unwrap();
        }
        assert_eq!(orbiters_core::trim_folder(&dir, MOST_FILES, 100), 3);
        assert!(dir.join("3.json").exists() && dir.join("4.json").exists() && !dir.join("0.json").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
