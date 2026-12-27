//! What happened to each person's VRChat picture, written for the next session's log to say why a missing one is missing: what the
//! friends list gave (the service) and what became of it (the pictures kept, the friends column).
use crate::locks::*;
use sha2::{Digest, Sha256};
use std::io::Write;
use std::sync::Mutex;

/// A line in `logs/profile-pictures.log` (kept under 1 MB, the one before renamed `.old`). Only [`who`], the kind of address, the
/// outcome and VRChat's answer: never an address (VRChat's carry signatures), a name or a picture. In tests, the test build's own
/// folder ([`crate::paths::logs_dir`]).
pub fn note(line: &str) {
    static LOCK: Mutex<()> = Mutex::new(());
    let _one = LOCK.locked();
    let dir = crate::paths::logs_dir();
    let path = dir.join("profile-pictures.log");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > 1 << 20) {
        let _ = std::fs::rename(&path, dir.join("profile-pictures.old.log"));
    }
    if let Ok(mut f) = std::fs::create_dir_all(&dir).and_then(|_| std::fs::OpenOptions::new().create(true).append(true).open(&path)) {
        let _ = writeln!(f, "{} {line}", crate::now_utc_iso());
    }
}

/// Whose picture, for [`note`]: `u:` and 8 characters of a digest of the person's id (`k` for a picture that is nobody's).
pub fn who(user: Option<&str>) -> String {
    user.map_or_else(|| "k".to_string(), |u| format!("u:{}", Sha256::digest(u.as_bytes()).iter().take(4).map(|b| format!("{b:02x}")).collect::<String>()))
}
