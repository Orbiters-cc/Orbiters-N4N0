//! What a person chose for each of their avatars, in a small file of this computer's own (`orbiters_core::paths::home_dir`). Read and
//! written on workers.

use orbiters_core::locks::*;
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

/// As many avatars as anybody chooses something for by hand; the file is no place for more.
const MOST: usize = 256;

pub struct Kept<T> {
    file: PathBuf,
    /// None until the file was read.
    known: Mutex<Option<BTreeMap<String, T>>>,
    asked: AtomicU64,
    /// The last [`Kept::turn`] kept for each avatar.
    done: Mutex<BTreeMap<String, u64>>,
}

impl<T: Clone + Serialize + DeserializeOwned> Kept<T> {
    pub fn new(folder: PathBuf, name: &str) -> Self {
        Self { file: folder.join(name), known: Mutex::default(), asked: AtomicU64::new(1), done: Mutex::default() }
    }

    fn read(&self) -> BTreeMap<String, T> {
        let mut all: BTreeMap<String, T> = std::fs::read(&self.file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        while all.len() > MOST {
            all.pop_first();
        }
        all
    }

    /// (Reads the file the first time.)
    pub fn of(&self, avatar: &str) -> Option<T> {
        self.known.locked().get_or_insert_with(|| self.read()).get(avatar).cloned()
    }

    /// Something was chosen for this avatar, as far as is known by now: for a frame, which waits for no file.
    pub fn has(&self, avatar: &str) -> bool {
        self.known.try_locked().is_some_and(|k| k.as_ref().is_some_and(|c| c.contains_key(avatar)))
    }

    /// The place in line of what is chosen now and kept by a worker, for [`Kept::choose_in`]: two pressed one after the other may be
    /// kept the other way round.
    pub fn turn(&self) -> u64 {
        self.asked.fetch_add(1, Ordering::Relaxed)
    }

    /// [`Kept::choose`], unless something chosen later is kept already.
    pub fn choose_in(&self, turn: u64, avatar: &str, what: Option<T>) {
        let mut done = self.done.locked();
        if done.get(avatar).is_none_or(|d| *d < turn) {
            done.insert(avatar.into(), turn);
            self.choose(avatar, what);
        }
    }

    /// This from now on; none: nothing is chosen any more.
    pub fn choose(&self, avatar: &str, what: Option<T>) {
        let mut known = self.known.locked();
        let all = known.get_or_insert_with(|| self.read());
        match what {
            Some(w) => drop(all.insert(avatar.into(), w)),
            None => drop(all.remove(avatar)),
        }
        let kept = serde_json::to_vec(all).map_err(std::io::Error::other).and_then(|bytes| {
            self.file.parent().map_or(Ok(()), std::fs::create_dir_all)?;
            orbiters_core::write_atomic(&self.file, &bytes)
        });
        if let Err(e) = kept {
            log_info!("home character: what was chosen for the avatar is not kept: {why}", why = e); // i18n: not shown (the log)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_chosen_last_is_kept_whichever_worker_comes_first() {
        let dir = super::super::own::tests::folder("kept");
        let of = || Kept::<Vec<String>>::new(dir.clone(), "chosen.json");
        let k = of();
        let (first, second) = (k.turn(), k.turn());
        k.choose_in(second, "avtr_a", Some(vec!["Jacket".into(), "Hat".into()]));
        k.choose_in(first, "avtr_a", Some(vec!["Jacket".into()]));
        assert_eq!(of().of("avtr_a").unwrap().len(), 2);
        // Another avatar's has its own line.
        k.choose_in(first, "avtr_b", Some(vec!["Jacket".into()]));
        assert_eq!(of().of("avtr_b").unwrap().len(), 1);
        k.choose_in(k.turn(), "avtr_a", None);
        assert_eq!(of().of("avtr_a"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
