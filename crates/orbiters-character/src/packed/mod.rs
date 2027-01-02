//! An avatar as one of the person's computers sends it to another, and as both keep it: the model small, then its pictures small, then
//! each picture sharp. It can be drawn after the first two. `docs/avatar-link-design.md` says why it is so, and what is measured.
//!
//! What comes from another computer is not trusted: [`limits`] is looked at before anything is set aside.

mod columns;
pub mod limits;
pub mod model;
pub mod pictures;
#[cfg(test)]
mod tests;

use crate::format::Character;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::io::Read;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

/// One more whenever a byte of this, of `orbiters_character::format`'s types in it, or of the messages about it changes. Two computers
/// speak only when theirs is the same.
pub const FORMAT: u32 = 4;
/// The oldest a kept file may be of: all since then is read as it always was, and an avatar whose project is away has no other copy.
/// ([`FORMAT`] 3 has one more way to lie over what is behind, and 4 one more kind of rim, each after those that were there.)
const OLDEST: u32 = 2;
/// One more when what is packed changes and its form does not (another blend shape the engine moves): packed again where it is from.
pub const PACKER: u32 = 5;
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

    /// The list at the head of a kept file, of this format or one before it that is read the same.
    pub fn of_file(file: &mut impl Read) -> Result<Self> {
        let mut head = [0; HEAD];
        file.read_exact(&mut head)?;
        ensure!(head[..8] == *MAGIC, "not a packed avatar");
        let number = |k: usize| u32::from_le_bytes([head[k], head[k + 1], head[k + 2], head[k + 3]]);
        ensure!((OLDEST..=FORMAT).contains(&number(8)), "of another format");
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

/// An avatar packed, and its file ([`List::file`]). N4N0's own parts on it are left out. On a worker: it takes a tenth of a second and
/// more. `stop` ends it.
pub fn pack(c: &Character, stop: &(dyn Fn() -> bool + Sync)) -> Result<(List, Vec<Vec<u8>>)> {
    let ours = c.n4n0_parts();
    let mut c = Cow::Borrowed(c);
    if !ours.is_empty() {
        c.to_mut().leave_out(&ours);
    }
    let (model, raw) = model::pack(&c, stop)?;
    let fourths = pictures::fourths(&c);
    let made =
        at_once(c.pictures.len(), |i| if stop() { Ok(None) } else { pictures::made(&c.pictures[i], fourths[i]) }).into_iter().collect::<Result<Vec<_>>>()?;
    ensure!(!stop(), "stopped");
    let mut parts = vec![(Part::Model { raw }, model), (Part::Small, pictures::together(&made))];
    // What covers most of it first.
    let covers = covers(&c);
    let mut sharp: Vec<(usize, Vec<u8>)> = made.into_iter().enumerate().filter_map(|(i, p)| Some((i, p?.into_iter().nth(1)?))).collect();
    sharp.sort_by(|a, b| covers[b.0].total_cmp(&covers[a.0]));
    for (i, bytes) in sharp {
        parts.push((Part::Sharp(u16::try_from(i)?), bytes));
    }
    let list = List { avatar: c.avatar_id.clone(), packer: PACKER, sections: parts.iter().map(|(p, b)| Section::of(*p, b)).collect() };
    list.check()?;
    Ok((list, parts.into_iter().map(|p| p.1).collect()))
}

/// How much of the avatar each picture is on, in square metres or as good as.
fn covers(c: &Character) -> Vec<f32> {
    let mut out = vec![0f32; c.pictures.len()];
    for m in &c.meshes {
        let grown = m.skin_bones.first().zip(m.bind_poses.first()).map_or(1.0, |(b, bind)| (c.skeleton.world[*b] * *bind).determinant().abs().powf(2.0 / 3.0));
        for s in &m.submeshes {
            let at = |i: u32| m.positions[i as usize];
            let triangles = m.indices[s.first as usize..(s.first + s.count) as usize].as_chunks::<3>().0;
            let area = grown * triangles.iter().map(|t| (at(t[1]) - at(t[0])).cross(at(t[2]) - at(t[0])).length() / 2.0).filter(|a| a.is_finite()).sum::<f32>();
            let of = &c.materials[s.material];
            for p in of.pictures() {
                out[p] += if area.is_finite() { area } else { 0.0 };
            }
        }
    }
    out
}

/// An avatar that came or was kept, as the engine takes it: with every picture sharp whose section is there, and the others small.
/// `section` gives one by its place in the list, or nothing while it is not there; the first two must be.
///
/// Nothing in it is trusted, not even that the list and its sections belong together. On a worker.
pub fn open(list: &List, section: &(dyn Fn(usize) -> Option<Vec<u8>> + Sync), stop: &(dyn Fn() -> bool + Sync)) -> Result<Character> {
    list.check()?;
    let get = |i: usize| section(i).map(|b| if list.sections[i].holds(&b) { Ok(b) } else { Err(anyhow::anyhow!("not what the list says")) }).transpose();
    let Part::Model { raw } = list.sections[0].part else { anyhow::bail!("no model") };
    let mut c = model::unpack(&get(0)?.context("no model")?, raw, stop)?;
    ensure!(c.avatar_id == list.avatar, "another avatar's");
    let small = get(1)?.context("no pictures")?;
    let small = pictures::apart(&small, c.pictures.len())?;
    let mut sharp = vec![None; c.pictures.len()];
    for (i, s) in list.sections.iter().enumerate() {
        if let Part::Sharp(p) = s.part {
            *sharp.get_mut(usize::from(p)).context("a picture it does not have")? = Some(i);
        }
    }
    let made = at_once(c.pictures.len(), |i| {
        ensure!(!stop(), "stopped");
        let linear = c.pictures[i].linear;
        let better = sharp[i].map(get).transpose()?.flatten();
        match (better, small[i]) {
            (Some(b), _) => pictures::whole(&b, linear, pictures::SHARP).map(Some),
            (None, []) => Ok(None),
            (None, b) => pictures::whole(b, linear, pictures::SMALL).map(Some),
        }
    });
    for (p, made) in c.pictures.iter_mut().zip(made) {
        if let Some(made) = made? {
            *p = made;
        }
    }
    Ok(c)
}

/// `n` small jobs on a few threads, their answers in order.
fn at_once<T: Send>(n: usize, job: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let (next, done) = (AtomicUsize::new(0), Mutex::new(Vec::with_capacity(n)));
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(1, 4).min(n);
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                while let Some(i) = Some(next.fetch_add(1, Ordering::Relaxed)).filter(|i| *i < n) {
                    let one = job(i);
                    done.lock().unwrap_or_else(PoisonError::into_inner).push((i, one));
                }
            });
        }
    });
    let mut done = done.into_inner().unwrap_or_else(PoisonError::into_inner);
    done.sort_by_key(|d| d.0);
    done.into_iter().map(|d| d.1).collect()
}

/// VRChat's id of an avatar, and nothing a file or a folder could be meant by.
pub fn is_avatar(id: &str) -> bool {
    id.len() <= 64 && id.strip_prefix("avtr_").is_some_and(|x| !x.is_empty() && x.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
}
