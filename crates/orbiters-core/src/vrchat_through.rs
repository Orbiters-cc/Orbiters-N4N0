//! What was read from VRChat through another of the member's computers and is shown at every opening: the pictures (avatars,
//! worlds, faces) as VRChat sent them, and Home's Wearing. That account is not signed in here, so nothing of it is written as the
//! pictures of an account signed in are: every file here is sealed for this person of this computer, named by a digest, and the
//! folder goes whole when the two computers are not used together any more (the service: `Controller::kept_through_forget`, the
//! only one that writes here; the windows read).

use crate::avatar_history::{Fact, WornAvatar};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// Beside the accounts' folders.
pub const FOLDER: &str = "vrchat-through-pictures";
const ENTROPY: &[u8] = b"orbiters-vrchat-through-pictures/1";
/// The files kept at most, and their bytes: the ones written longest ago go.
pub const FILES: usize = 6000;
pub const BYTES: u64 = 256 << 20;
/// The largest picture kept.
const MOST: usize = 8 << 20;
const WEARING: &str = "wearing";

/// Where it is on this computer.
pub fn dir() -> PathBuf {
    crate::vrchat_store::root().with_file_name(FOLDER)
}

fn file(dir: &Path, name: &str) -> PathBuf {
    let digest: String = Sha256::digest(name.as_bytes()).iter().take(16).map(|b| format!("{b:02x}")).collect();
    dir.join(digest)
}

/// Whether the picture at `url` is one to keep: VRChat's file and version, the same bytes for good.
pub fn lasts(url: &str) -> bool {
    crate::picture_sources::vrchat_file(url).is_some()
}

/// The picture at `url` as VRChat sent it.
pub fn picture(dir: &Path, url: &str) -> Option<Vec<u8>> {
    crate::sealed::open_bytes(&std::fs::read(file(dir, url)).ok()?, ENTROPY).ok()
}

pub fn has_picture(dir: &Path, url: &str) -> bool {
    file(dir, url).is_file()
}

/// Keeps it (the service, while nothing ended the use of the other computer).
pub fn keep_picture(dir: &Path, url: &str, bytes: &[u8]) -> anyhow::Result<()> {
    if !lasts(url) || bytes.is_empty() || bytes.len() > MOST {
        return Ok(());
    }
    write(&file(dir, url), bytes)
}

fn write(file: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    let sealed = crate::sealed::seal_bytes(bytes, ENTROPY)?;
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    Ok(crate::write_atomic_private(file, &sealed)?)
}

/// Home's Wearing for the VRChat account `user`: the list as it was last given, and what VRChat said of its avatars.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Wearing {
    pub user: String,
    pub list: Vec<WornAvatar>,
    pub facts: Vec<(String, Fact)>,
}

pub fn wearing(dir: &Path) -> Option<Wearing> {
    serde_json::from_slice(&picture(dir, WEARING)?).ok()
}

pub fn keep_wearing(dir: &Path, wearing: &Wearing) -> anyhow::Result<()> {
    write(&file(dir, WEARING), &serde_json::to_vec(wearing)?)
}
