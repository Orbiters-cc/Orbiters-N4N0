//! What has to be downloaded before the server can run: its jar, from SlimeVR's own release, and the small Java it runs on, made by
//! `scripts/trackers/make_runtime.py`. This version of N4N0 knows both by size and SHA-256 (`parts.json`).
//!
//! A list with a higher number, signed with Orbiters' release key, may name others without a new N4N0: a Java with a fix, another place.
//! It has the same shape, and only counts for the same version of the server, whose messages and files this crate was made for.

use crate::MADE_FOR;
use serde::Deserialize;
use std::collections::BTreeMap;

const WHAT: &str = "n4n0-slimevr-parts";

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct File {
    pub url: String,
    pub size: u64,
    pub sha256: String,
}

/// A packed folder: `folder` is its one top folder, and is named by what is in it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Java {
    #[serde(flatten)]
    pub file: File,
    pub folder: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct List {
    what: String,
    pub number: u32,
    made_for: String,
    pub server: File,
    java: BTreeMap<String, Java>,
}

impl List {
    pub fn ours() -> Self {
        serde_json::from_str(include_str!("../parts.json")).expect("a file of ours, which a test reads")
    }

    /// A list that was downloaded, its signature checked by who downloaded it, if it is to be used instead of `self`.
    pub fn newer(&self, text: &str) -> Option<Self> {
        serde_json::from_str::<Self>(text).ok().filter(|l| l.number > self.number && l.sound())
    }

    /// It names files that can only be what it says they are, and they are for this crate.
    fn sound(&self) -> bool {
        let file = |f: &File| f.url.starts_with("https://") && f.size > 0 && f.sha256.len() == 64 && f.sha256.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        let folder = |name: &str| !name.is_empty() && !name.starts_with('.') && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
        self.what == WHAT && self.made_for == MADE_FOR && file(&self.server) && self.java.values().all(|j| file(&j.file) && folder(&j.folder))
    }

    /// The Java of this computer. None: there is none for its kind.
    pub fn java(&self) -> Option<&Java> {
        self.java.get(&format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH))
    }

    pub fn bytes(&self) -> u64 {
        self.server.size + self.java().map_or(0, |j| j.file.size)
    }
}

/// The program in a Java's folder.
pub const PROGRAM: &str = if cfg!(windows) { "bin/java.exe" } else { "bin/java" };

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_later_list_for_this_server_counts() {
        let ours = List::ours();
        assert!(ours.sound(), "parts.json is not for this version of the server, or a line of it is wrong");
        let text = |number: u32, from: &str, to: &str| include_str!("../parts.json").replacen("\"number\": 1", &format!("\"number\": {number}"), 1).replace(from, to);
        assert!(ours.newer(&text(2, "", "")).is_some());
        assert!(ours.newer(&text(1, "", "")).is_none(), "an old one that is sent again");
        assert!(ours.newer(&text(2, MADE_FOR, "v23.0.0")).is_none());
        assert!(ours.newer(&text(2, "https://", "http://")).is_none());
        assert!(ours.newer(&text(2, "\"java-", "\"../java-")).is_none(), "a folder beside ours");
    }
}
