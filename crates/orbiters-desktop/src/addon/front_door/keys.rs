//! The port and token of the front door, kept so that a client's configuration stays good.

// Without the add-on (the feature `bridge` off) nothing asks for most of this; its tests still run.
#![cfg_attr(not(feature = "bridge"), allow(dead_code))]

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// The port first tried; another when something else has it.
pub const FIRST_PORT: u16 = 47615;
/// Tells this file's use of Windows' protection from others'.
const ENTROPY: &[u8] = b"Orbiters.N4N0 VRChat bridge";

/// The port and token a client is given. They last across restarts, in a file of this user's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Keys {
    pub port: u16,
    pub token: String,
}

impl Keys {
    pub fn new_token() -> String {
        // UUID v4s come from the system's random source: 244 random bits.
        format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple())
    }

    pub fn file() -> PathBuf {
        orbiters_core::paths::config_dir().join("vrchat-bridge.dat")
    }

    /// The saved ones: `Ok(None)` when there are none yet (no file), `Err` when a file is there and could not be read or
    /// opened (Windows' protection unavailable, a file being written, another user's): that is not "none", and new keys
    /// must not replace them, or every agent given the old token would be refused.
    pub fn load(file: &std::path::Path) -> Result<Option<Self>, String> {
        let sealed = match std::fs::read(file) {
            Ok(sealed) => sealed,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.to_string()),
        };
        let plain = orbiters_core::open_for_user(&sealed, ENTROPY).map_err(|e| format!("{e:#}"))?;
        match serde_json::from_slice::<Keys>(&plain) {
            Ok(keys) if !keys.token.is_empty() => Ok(Some(keys)),
            Ok(_) => Err("no token in it".into()), // i18n: not shown (log detail)
            Err(e) => Err(e.to_string()),
        }
    }

    /// The saved ones, or, when there are none yet, new ones once they are saved: keys that could not be kept are never
    /// handed out (the next start would make others).
    pub fn load_or_create(file: &std::path::Path) -> Result<Self, String> {
        match Self::load(file)? {
            Some(keys) => Ok(keys),
            None => {
                let keys = Keys { port: FIRST_PORT, token: Self::new_token() };
                keys.save(file)?;
                Ok(keys)
            }
        }
    }

    /// New keys in place of keys that cannot be read (an explicit reset from Settings): the unreadable file is kept aside,
    /// never deleted (`<name>.unreadable-<Unix s>`), then new keys are saved. Readable keys get a new token and keep their
    /// port. The keys, and where the old file went.
    pub fn reset(file: &std::path::Path) -> Result<(Self, Option<PathBuf>), String> {
        let (keys, aside) = match Self::load(file) {
            Ok(Some(keys)) => (Keys { token: Self::new_token(), ..keys }, None),
            Ok(None) => (Keys { port: FIRST_PORT, token: Self::new_token() }, None),
            Err(_) => {
                let name = file.file_name().map_or_else(|| "keys".into(), |n| n.to_string_lossy().into_owned());
                let aside = file.with_file_name(format!("{name}.unreadable-{}", time::OffsetDateTime::now_utc().unix_timestamp()));
                std::fs::rename(file, &aside).map_err(|e| e.to_string())?;
                (Keys { port: FIRST_PORT, token: Self::new_token() }, Some(aside))
            }
        };
        keys.save(file)?;
        Ok((keys, aside))
    }

    pub fn save(&self, file: &std::path::Path) -> Result<(), String> {
        serde_json::to_vec(self)
            .map_err(anyhow::Error::from)
            .and_then(|plain| orbiters_core::seal_for_user(&plain, ENTROPY))
            .and_then(|sealed| {
                if let Some(dir) = file.parent() {
                    std::fs::create_dir_all(dir)?;
                }
                orbiters_core::write_atomic_private(file, &sealed)?;
                Ok(())
            })
            .map_err(|e| format!("{e:#}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keys_last_and_are_not_written_in_the_clear() {
        let dir = std::env::temp_dir().join(format!("orbiters-bridge-keys-{}", uuid::Uuid::new_v4().simple()));
        let file = dir.join("vrchat-bridge.dat");
        let keys = Keys::load_or_create(&file).unwrap();
        assert_eq!(keys.port, FIRST_PORT);
        assert_eq!(keys.token.len(), 64);
        assert_eq!(Keys::load_or_create(&file).unwrap(), keys, "the same across restarts");
        if cfg!(windows) {
            let on_disk = std::fs::read(&file).unwrap();
            assert!(!String::from_utf8_lossy(&on_disk).contains(&keys.token));
        }
        // The verifier's case: a file that cannot be read (Windows' protection unavailable, a file half written) is not
        // "no keys": nothing replaces it, nothing new is handed out, and once readable the old keys are there.
        let before = std::fs::read(&file).unwrap();
        std::fs::write(&file, b"nonsense").unwrap();
        assert!(Keys::load_or_create(&file).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), b"nonsense", "left as it was");
        std::fs::write(&file, &before).unwrap();
        assert_eq!(Keys::load_or_create(&file).unwrap(), keys);
        // Keys that cannot be saved are never handed out.
        let nowhere = dir.join("a-file-not-a-folder");
        std::fs::write(&nowhere, b"x").unwrap();
        assert!(Keys::load_or_create(&nowhere.join("vrchat-bridge.dat")).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// M11 (Windows' recovery, shared code): a keys' file that can never be read is reset on request: kept aside, never
    /// deleted, new keys saved and loaded from then on; readable keys keep their port and get a new token.
    #[test]
    fn unreadable_keys_are_reset_on_request_and_kept_aside() {
        let dir = std::env::temp_dir().join(format!("orbiters-bridge-reset-{}", uuid::Uuid::new_v4().simple()));
        let file = dir.join("vrchat-bridge.dat");
        let first = Keys::load_or_create(&file).unwrap();
        let (renewed, aside) = Keys::reset(&file).unwrap();
        assert_eq!((renewed.port, aside), (first.port, None));
        assert_ne!(renewed.token, first.token);
        assert_eq!(Keys::load(&file).unwrap(), Some(renewed.clone()));
        std::fs::write(&file, b"sealed by another user").unwrap();
        assert!(Keys::load_or_create(&file).is_err(), "unreadable: never replaced by itself");
        let (fresh, aside) = Keys::reset(&file).unwrap();
        let aside = aside.expect("kept aside");
        assert_eq!(std::fs::read(&aside).unwrap(), b"sealed by another user");
        assert_eq!(Keys::load_or_create(&file).unwrap(), fresh, "the new keys from now on");
        let _ = std::fs::remove_dir_all(dir);
    }
}
