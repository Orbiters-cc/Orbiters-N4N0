//! What Home showed last, in a small file: its first picture has it at once, each thing in its place, so that nothing on the page
//! moves when the service's answers come. What it says is replaced by them.

use super::wearing::Here;
use orbiters_core::avatar_history::WornAvatar;
use orbiters_core::locks::*;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Of more than Wearing ever lists, or longer than such a file is: not ours.
const MOST: usize = 1 << 20;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Seen {
    /// Whose the list is: the VRChat account, or nobody's.
    pub account: String,
    pub worn: Vec<WornAvatar>,
    pub here: Here,
    /// The avatar that stood there.
    pub stood: Option<String>,
}

/// None in a process that is not the person's window (a test, a picture taken for review): it reads and writes nothing.
static SEEN: Mutex<Option<Seen>> = Mutex::new(None);

fn file() -> PathBuf {
    orbiters_core::paths::cache_dir().join("home-seen.json")
}

/// Wearing of an account used through another computer, as the service keeps it (sealed, and gone with that computer).
static THROUGH: Mutex<Option<Seen>> = Mutex::new(None);

pub fn through() -> Option<Seen> {
    THROUGH.locked().clone()
}

/// The window begins (off its own thread: a file is read).
pub fn read() {
    let through = orbiters_core::vrchat_through::wearing(&orbiters_core::vrchat_through::dir());
    *THROUGH.locked() = through.map(|w| Seen { account: w.user, worn: w.list, ..Seen::default() });
    let seen = of(&file());
    *SEEN.locked() = Some(seen);
}

fn of(file: &Path) -> Seen {
    std::fs::read(file).ok().filter(|b| b.len() <= MOST).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn now() -> Option<Seen> {
    SEEN.locked().clone()
}

/// It stood there when Home was last seen, or stands there now.
pub fn stood(avatar: &str) -> bool {
    SEEN.locked().as_ref().is_some_and(|s| s.stood.as_deref() == Some(avatar))
}

/// Something else is shown from now on: kept, on a worker, when it is another thing.
pub fn change(how: impl FnOnce(&mut Seen)) {
    let mut seen = SEEN.locked();
    let Some(s) = seen.as_mut() else { return };
    let before = s.clone();
    how(s);
    if *s != before {
        orbiters_core::threads::start("home-seen", write);
    }
}

/// (One at a time, and each writes what is so by then.)
fn write() {
    static WRITES: Mutex<()> = Mutex::new(());
    let _one = WRITES.locked();
    let Some(seen) = now() else { return };
    let file = file();
    let kept = serde_json::to_vec(&seen).map_err(std::io::Error::other).and_then(|b| {
        file.parent().map_or(Ok(()), std::fs::create_dir_all)?;
        orbiters_core::write_atomic(&file, &b)
    });
    if let Err(e) = kept {
        log_info!("what Home showed is not kept: {why}", why = e); // i18n: not shown (the log)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_is_not_ours_is_nothing_and_an_older_one_is_read() {
        let dir = std::env::temp_dir().join(format!("orbiters-home-seen-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("seen.json");
        assert_eq!(of(&f), Seen::default());
        let seen = Seen { account: "usr_a".into(), worn: vec![WornAvatar { id: "avtr_a".into(), name: "Fox".into(), ..Default::default() }], here: vec![("avtr_a".into(), "p.png".into(), 4)], stood: Some("avtr_a".into()) };
        std::fs::write(&f, serde_json::to_vec(&seen).unwrap()).unwrap();
        assert_eq!(of(&f), seen);
        std::fs::write(&f, br#"{"stood":"avtr_b"}"#).unwrap();
        assert_eq!(of(&f), Seen { stood: Some("avtr_b".into()), ..Seen::default() });
        for broken in [b"{".to_vec(), vec![b' '; MOST + 1]] {
            std::fs::write(&f, broken).unwrap();
            assert_eq!(of(&f), Seen::default());
        }
        // A test's process keeps nothing.
        change(|s| s.stood = Some("avtr_c".into()));
        assert!(now().is_none() && !stood("avtr_c"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
