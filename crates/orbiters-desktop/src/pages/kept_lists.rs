//! Lists kept on this computer from their last answer (batch 1230, "pictures-lists"): a page seen before paints them in its
//! first frame, then asks again and takes the fresh answer in their place.
//!
//! Each is kept for its owner (the environment, the Orbiters member, the VRChat account: whoever could read it) and with
//! when it was written: another owner, or a list older than its page allows, reads nothing. Only what is not live is kept
//! this way (events, not who is online).
//!
//! The folder: `<cache>/lists-v1`, at most [`FILES`] files and [`BYTES`] bytes, the oldest written going first.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

const FILES: usize = 64;
const BYTES: u64 = 32 << 20;

#[derive(Serialize, Deserialize)]
struct Kept<T> {
    owner: String,
    /// Unix seconds.
    written: i64,
    value: T,
}

fn dir() -> PathBuf {
    orbiters_core::paths::cache_dir().join("lists-v1")
}

fn file(list: &str, owner: &str) -> PathBuf {
    // FNV-1a: the same name in every build.
    let h = format!("{list}\n{owner}").bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
    dir().join(format!("{list}-{h:016x}.json"))
}

fn now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

/// The list `list` of `owner` as last written, when it is at most `most_age` seconds old.
pub fn read<T: DeserializeOwned>(list: &str, owner: &str, most_age: i64) -> Option<T> {
    let bytes = std::fs::read(file(list, owner)).ok()?;
    let kept: Kept<T> = serde_json::from_slice(&bytes).ok()?;
    (kept.owner == owner && now() - kept.written <= most_age).then_some(kept.value)
}

/// Keeps `value` as the list `list` of `owner` (written on a thread of its own).
pub fn write<T: Serialize + Send + 'static>(list: &str, owner: &str, value: T) {
    let (file, owner) = (file(list, owner), owner.to_string());
    let work = move || {
        let Ok(bytes) = serde_json::to_vec(&Kept { owner, written: now(), value }) else { return };
        if orbiters_core::paths::write_cache_file(&file, &bytes).is_ok() {
            if let Some(dir) = file.parent() {
                crate::worlds::trim_folder(dir, FILES, BYTES);
            }
        }
    };
    if cfg!(test) {
        work();
    } else {
        // Work of the window while it runs (it writes the kept list): the window does not close to the tray meanwhile.
        let working = crate::pages::Working::begin();
        let _ = std::thread::Builder::new().name("kept-list".into()).spawn(move || {
            let _working = working;
            work()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A kept list is its owner's alone, and too old is nothing.
    #[test]
    fn a_kept_list_is_its_owners_and_ages() {
        write("test-list", "owner-a", vec![1, 2, 3]);
        assert_eq!(read::<Vec<i32>>("test-list", "owner-a", 60), Some(vec![1, 2, 3]));
        assert_eq!(read::<Vec<i32>>("test-list", "owner-b", 60), None, "another owner reads nothing");
        assert_eq!(read::<Vec<i32>>("test-list", "owner-a", -1), None, "older than allowed reads nothing");
        assert!(dir().starts_with(orbiters_core::paths::cache_dir()), "under the cache, which tests keep in their own folder");
    }
}
