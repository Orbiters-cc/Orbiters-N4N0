//! A package's bytes: one file as it comes, and what an archive unpacked to. Refused unless they are exactly what the signed
//! manifest names.

use super::documents::{safe_path, File, Manifest, Role};
use sha2::{Digest, Sha256};
use std::collections::HashSet;

/// Why bytes are not the file's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotIt {
    /// An answer that is not the file.
    NotTheFile,
    /// In place of the part that was asked for.
    NotThePart,
    Encoded,
    WrongRange,
    TooMuch,
    /// More is to come.
    Incomplete,
    OtherBytes,
}

/// What an answer says of itself before its bytes.
#[derive(Clone, Debug, Default)]
pub struct Head {
    pub status: u16,
    pub content_range: Option<String>,
    pub encoded: bool,
}

/// A file being fetched: what came of it so far.
pub struct Incoming<'a> {
    file: &'a File,
    have: u64,
    sha: Sha256,
}

impl<'a> Incoming<'a> {
    pub fn new(file: &'a File) -> Self {
        Self { file, have: 0, sha: Sha256::new() }
    }

    /// How much of it there is: where the next part begins.
    pub fn have(&self) -> u64 {
        self.have
    }

    /// Whether `head` answers what was asked: the whole file (`from` 0), or the part from there on. A whole one begins anew.
    pub fn begins(&mut self, from: u64, head: &Head) -> Result<(), NotIt> {
        if head.encoded {
            return Err(NotIt::Encoded);
        }
        if from == 0 {
            if head.status != 200 {
                return Err(NotIt::NotTheFile);
            }
            (self.have, self.sha) = (0, Sha256::new());
            return Ok(());
        }
        if head.status != 206 {
            return Err(NotIt::NotThePart);
        }
        let exactly = format!("bytes {from}-{}/{}", self.file.size - 1, self.file.size); // i18n: not shown (a header)
        if from != self.have || head.content_range.as_deref() != Some(exactly.as_str()) {
            return Err(NotIt::WrongRange);
        }
        Ok(())
    }

    pub fn bytes(&mut self, bytes: &[u8]) -> Result<(), NotIt> {
        self.have += bytes.len() as u64;
        if self.have > self.file.size {
            return Err(NotIt::TooMuch);
        }
        self.sha.update(bytes);
        Ok(())
    }

    /// The end of what came.
    pub fn whole(&self) -> Result<(), NotIt> {
        if self.have != self.file.size {
            return Err(NotIt::Incomplete);
        }
        let digest: String = self.sha.clone().finalize().iter().map(|b| format!("{b:02x}")).collect();
        (digest == self.file.sha256).then_some(()).ok_or(NotIt::OtherBytes)
    }
}

/// Something an archive unpacked to, or a folder holds.
#[derive(Clone, Debug)]
pub struct Entry {
    pub path: String,
    /// A regular file, with one name.
    pub plain: bool,
    pub size: u64,
    pub sha256: String,
}

/// Why what is there is not what the manifest names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotThat {
    Special,
    Unsafe,
    Twice,
    NotNamed,
    NotTheFile,
    Missing,
}

/// Whether `entries` are exactly `named` (path, size, SHA-256).
pub fn exactly<'a>(named: impl IntoIterator<Item = (&'a str, u64, &'a str)>, entries: &[Entry]) -> Result<(), NotThat> {
    let named: Vec<(&str, u64, &str)> = named.into_iter().collect();
    let mut seen = HashSet::new();
    for entry in entries {
        if !entry.plain {
            return Err(NotThat::Special);
        }
        if !safe_path(&entry.path) {
            return Err(NotThat::Unsafe);
        }
        if !seen.insert(entry.path.to_ascii_lowercase()) {
            return Err(NotThat::Twice);
        }
        let (_, size, sha256) = named.iter().find(|(path, ..)| *path == entry.path).ok_or(NotThat::NotNamed)?;
        if *size != entry.size || *sha256 != entry.sha256 {
            return Err(NotThat::NotTheFile);
        }
    }
    named.iter().all(|(path, ..)| entries.iter().any(|e| e.path == *path)).then_some(()).ok_or(NotThat::Missing)
}

/// What the archive of the manifest's unpacks to.
pub fn inventory(manifest: &Manifest) -> impl Iterator<Item = (&str, u64, &str)> {
    manifest.inventory.iter().flatten().map(|e| (e.path.as_str(), e.size, e.sha256.as_str()))
}

/// Everything an installation of it holds.
pub fn placed(manifest: &Manifest) -> impl Iterator<Item = (&str, u64, &str)> {
    let loose = manifest.files.iter().filter(|f| f.role != Role::Archive).map(|f| (f.name.as_str(), f.size, f.sha256.as_str()));
    loose.chain(inventory(manifest))
}
