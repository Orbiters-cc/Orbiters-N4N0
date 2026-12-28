//! An avatar as one of the person's computers sends it to another, and as both keep it: the model small, then its pictures small, then
//! each picture sharp. It can be drawn after the first two. `docs/avatar-link-design.md` says why it is so, and what is measured.
//!
//! What comes from another computer is not trusted: [`limits`] is looked at before anything is set aside.

mod columns;
pub mod limits;
pub mod model;
#[cfg(test)]
mod tests;

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::io::Read;

/// One more whenever a byte of this, of `orbiters_character::format`'s types in it, or of the messages about it changes. Two computers
/// speak only when theirs is the same.
pub const FORMAT: u32 = 1;
/// One more when what is packed changes and its form does not (another blend shape the engine moves): packed again where it is from.
pub const PACKER: u32 = 1;
const MAGIC: &[u8; 8] = b"N4N0AVTR";
const HEAD: usize = MAGIC.len() + 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Part {
    /// And what it comes to unpacked.
    Model { raw: u32 },
    /// All pictures, small.
    Small,
    /// One of `Character::pictures`.
    Sharp(u16),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Section {
    pub part: Part,
    pub len: u32,
    /// BLAKE3 of its bytes.
    pub hash: [u8; 32],
}

impl Section {
    pub fn of(part: Part, bytes: &[u8]) -> Self {
        Self { part, len: bytes.len() as u32, hash: *blake3::hash(bytes).as_bytes() }
    }
    pub fn holds(&self, bytes: &[u8]) -> bool {
        bytes.len() == self.len as usize && *blake3::hash(bytes).as_bytes() == self.hash
    }
}

/// What a packed avatar is made of, in the order it is needed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct List {
    pub avatar: String,
    pub packer: u32,
    pub sections: Vec<Section>,
}

impl List {
    pub fn read(bytes: &[u8]) -> Result<Self> {
        ensure!(bytes.len() <= limits::LIST_BYTES, "too large");
        let (list, rest) = postcard::take_from_bytes::<Self>(bytes)?;
        ensure!(rest.is_empty(), "more than was asked for");
        list.check()?;
        Ok(list)
    }

    pub fn bytes(&self) -> Result<Vec<u8>> {
        self.check()?;
        Ok(postcard::to_stdvec(self)?)
    }

    fn check(&self) -> Result<()> {
        ensure!(is_avatar(&self.avatar), "no avatar's");
        ensure!(self.sections.len() >= 2 && self.sections.len() <= 2 + limits::PICTURES, "too many parts");
        let mut seen = [false; limits::PICTURES];
        for (i, s) in self.sections.iter().enumerate() {
            let most = match (i, s.part) {
                (0, Part::Model { raw }) if raw <= limits::MODEL_RAW => limits::MODEL_BYTES,
                (1, Part::Small) => limits::SMALL_BYTES,
                (2.., Part::Sharp(p)) if seen.get(usize::from(p)) == Some(&false) => {
                    seen[usize::from(p)] = true;
                    limits::SHARP_BYTES
                }
                _ => anyhow::bail!("a part out of place"),
            };
            ensure!(s.len <= most, "a part too large");
        }
        ensure!(self.total() <= limits::ALL_BYTES, "too large");
        Ok(())
    }

    pub fn total(&self) -> u64 {
        self.sections.iter().map(|s| u64::from(s.len)).sum()
    }

    /// Two avatars that are the same to the last byte have the same one, and no others.
    pub fn version(&self) -> [u8; 32] {
        let mut h = blake3::Hasher::new_derive_key("Orbiters N4N0 packed avatar");
        h.update(&FORMAT.to_le_bytes());
        h.update(&postcard::to_stdvec(self).unwrap_or_default());
        *h.finalize().as_bytes()
    }

    /// Where a section begins in the file.
    pub fn at(&self, section: usize) -> Option<u64> {
        let before = self.sections.get(..section)?;
        Some((HEAD + postcard::to_stdvec(self).ok()?.len()) as u64 + before.iter().map(|s| u64::from(s.len)).sum::<u64>())
    }

    /// The list at the head of a kept file. Another format's is none.
    pub fn of_file(file: &mut impl Read) -> Result<Self> {
        let mut head = [0; HEAD];
        file.read_exact(&mut head)?;
        ensure!(head[..8] == *MAGIC, "not a packed avatar");
        let number = |k: usize| u32::from_le_bytes([head[k], head[k + 1], head[k + 2], head[k + 3]]);
        ensure!(number(8) == FORMAT, "of another format");
        let long = number(12) as usize;
        ensure!(long <= limits::LIST_BYTES, "too large");
        let mut list = vec![0; long];
        file.read_exact(&mut list)?;
        Self::read(&list)
    }

    /// The whole file, of sections that were checked.
    pub fn file(&self, sections: &[impl AsRef<[u8]>]) -> Result<Vec<u8>> {
        ensure!(sections.len() == self.sections.len() && self.sections.iter().zip(sections).all(|(s, b)| s.holds(b.as_ref())), "not its parts");
        let list = self.bytes()?;
        let mut out = Vec::with_capacity(HEAD + list.len() + self.total() as usize);
        out.extend(MAGIC);
        out.extend(FORMAT.to_le_bytes());
        out.extend((list.len() as u32).to_le_bytes());
        out.extend(list);
        sections.iter().for_each(|s| out.extend(s.as_ref()));
        Ok(out)
    }
}

/// VRChat's id of an avatar, and nothing a file or a folder could be meant by.
pub fn is_avatar(id: &str) -> bool {
    id.len() <= 64 && id.strip_prefix("avtr_").is_some_and(|x| !x.is_empty() && x.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
}
