//! What is noted beside the copies, on this computer only and outside the account's history: what belongs to a tool's file whoever is signed
//! in, and how far the writes of each account got. The history can be put back from an older copy, or be lost; then this says so, and nothing
//! of before the last write is written again ([`super::State::floor`]).

use super::{backup, Tool, Why};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const FILE: &str = "written.json"; // i18n: not shown (a file name)

/// A tool's database, by where it is.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct FileNote {
    /// SQLite found it sound before the first write.
    pub checked: bool,
    /// SQLite found it damaged: the file as it was then ([`super::stamps`]). Not read again before it is another.
    pub damaged: String,
    /// Its write-ahead log may hold a write of ours that is not in the file yet (Orbiters ended between the two).
    pub log_left: bool,
    /// When its switch was last turned on (Unix milliseconds).
    pub on_at: i64,
}

/// The writes of an account into a tool.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct AccountNote {
    /// How many there were: the account's history says the same, unless it is an older one.
    pub writes: u64,
    /// The last of them (Unix milliseconds).
    pub at: i64,
    /// One of them went into the tool's database: the others only found, or left out, what there was.
    pub wrote: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Notes {
    files: BTreeMap<String, FileNote>,
    accounts: BTreeMap<String, AccountNote>,
}

fn hashed(what: &str) -> String {
    Sha256::digest(what.as_bytes()).iter().take(6).map(|b| format!("{b:02x}")).collect()
}

fn at(backups: &Path) -> PathBuf {
    backups.join(FILE)
}

impl Notes {
    /// The notes, and whether there were any.
    pub fn load(backups: &Path) -> Result<(Notes, bool), Why> {
        match std::fs::read(at(backups)) {
            // One that is no longer readable is as good as none.
            Ok(bytes) => Ok(serde_json::from_slice(&bytes).map_or((Notes::default(), false), |n| (n, true))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok((Notes::default(), false)),
            Err(_) => Err(Why::NoBackup),
        }
    }

    pub fn save(&self, backups: &Path) -> Result<(), Why> {
        let bytes = serde_json::to_vec(self).map_err(|_| Why::NoBackup)?;
        std::fs::create_dir_all(backups).and_then(|()| crate::write_atomic(&at(backups), &bytes)).map_err(|_| Why::NoBackup)
    }

    pub fn file(&mut self, path: &Path) -> &mut FileNote {
        self.files.entry(backup::name_of(path)).or_default()
    }

    pub fn account(&mut self, tool: Tool, account: &str) -> &mut AccountNote {
        self.accounts.entry(format!("{}:{}", tool.key(), hashed(account))).or_default()
    }

    /// Whether N4N0 ever wrote into the tool's database, under any account that shares it.
    pub fn wrote(&self, tool: Tool, account: &str) -> bool {
        let (all, own) = (format!("{}:", tool.key()), format!("{}:{}", tool.key(), hashed(account)));
        // VRCNext keeps a database for each account.
        self.accounts.iter().any(|(k, a)| a.wrote && if tool == Tool::Vrcnext { *k == own } else { k.starts_with(&all) })
    }
}
