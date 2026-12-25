//! The file VRCNext keeps its action flows in, read, copied and replaced as a whole (batch 1237). What is in it, and when it may be
//! written, is `orbiters_n4n0_core::flows::moves`' matter: VRCNext reads it only when it starts, and writes all of it from what it read.

use super::backup::{moment, real};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const NAME: &str = "actionflow_settings.json"; // i18n: not shown (a file name)
/// What a folder of a VRCNext that ran has, flows or none.
const DATA: &str = "VRCNData.db"; // i18n: not shown (a file name)
/// The new file until it takes the place of theirs: always this one, so that none is ever left behind twice.
const BESIDE: &str = "actionflow_settings.json.n4n0"; // i18n: not shown (a file name)
/// A larger file is none of VRCNext's: it holds four flows.
const MOST: u64 = 16 << 20;
/// Copies kept, besides the first ever made.
const KEPT: usize = 10;
const COPY: &str = "vrcnext-flows-"; // i18n: not shown (a file name)
const FIRST: &str = "vrcnext-flows-first-"; // i18n: not shown (a file name)

/// VRCNext's folder.
pub fn folder() -> Option<PathBuf> {
    crate::vrchat_accounts::vrcnext_dir()
}

/// How the file was when it was last looked at: another one was written to since.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seen(u64, SystemTime);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    folder: PathBuf,
    copies: PathBuf,
}

impl File {
    /// The file in `folder`, with its copies in `copies`; none when no VRCNext ever ran with it.
    pub fn find(folder: &Path, copies: &Path) -> Option<File> {
        [NAME, DATA].iter().any(|n| folder.join(n).is_file()).then(|| File { folder: folder.to_path_buf(), copies: copies.to_path_buf() })
    }

    /// Where it really is, links followed: what a link points to is replaced, not the link.
    fn path(&self) -> PathBuf {
        real(&self.folder.join(NAME))
    }

    fn beside(&self) -> PathBuf {
        self.path().with_file_name(BESIDE)
    }

    /// None: there is none.
    pub fn seen(&self) -> Option<Seen> {
        let m = fs::metadata(self.folder.join(NAME)).ok()?;
        Some(Seen(m.len(), m.modified().ok()?))
    }

    /// None: there is none, and VRCNext has no flow.
    pub fn read(&self) -> io::Result<Option<Vec<u8>>> {
        let path = self.path();
        match fs::metadata(&path) {
            Ok(m) if m.len() > MOST => return Err(io::ErrorKind::InvalidData.into()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            _ => {}
        }
        fs::read(&path).map(Some)
    }

    /// Keeps `bytes`, as the file was read at `now` (Unix milliseconds): the first copy ever for good, and the last [`KEPT`].
    pub fn back_up(&self, bytes: &[u8], now: i64) -> io::Result<()> {
        fs::create_dir_all(&self.copies)?;
        let mut old = self.kept()?;
        let first = !old.iter().any(|p| starts(p, FIRST));
        let same = |p: &PathBuf| fs::read(p).is_ok_and(|b| b == bytes);
        // The first is the last of them by its name.
        let newest = old.iter().rev().find(|p| !starts(p, FIRST)).or(old.last());
        if newest.is_some_and(same) {
            return Ok(());
        }
        old.retain(|p| !starts(p, FIRST));
        let name = |start: &str| self.copies.join(format!("{start}{}-{:03}.json", moment(now), now.rem_euclid(1000))); // i18n: not shown (a file name)
        let to = name(if first { FIRST } else { COPY });
        crate::write_atomic(&to, bytes)?;
        if !same(&to) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        // The oldest go only once the new one is there.
        for p in old.iter().rev().skip(KEPT - 1).filter(|p| **p != to) {
            let _ = fs::remove_file(p);
        }
        Ok(())
    }

    /// The copies there are, the oldest first.
    fn kept(&self) -> io::Result<Vec<PathBuf>> {
        let mut all: Vec<PathBuf> = fs::read_dir(&self.copies)?.flatten().map(|e| e.path()).filter(|p| starts(p, COPY) && p.extension().is_some_and(|e| e == "json")).collect();
        all.sort();
        Ok(all)
    }

    /// The new file, whole and on the disk, but not yet theirs.
    pub fn write_beside(&self, bytes: &[u8]) -> io::Result<()> {
        let mut f = OpenOptions::new().write(true).create(true).truncate(true).open(self.beside())?;
        f.write_all(bytes)?;
        f.sync_all()
    }

    /// It takes the place of theirs, and that is on the disk when this returns: what is kept of it next must not be there without it.
    pub fn swap(&self) -> io::Result<()> {
        let path = self.path();
        crate::rename_retrying(&self.beside(), &path)?;
        #[cfg(unix)]
        let on_disk = path.parent().map(fs::File::open);
        #[cfg(not(unix))]
        let on_disk = Some(OpenOptions::new().read(true).write(true).open(&path));
        if let Some(Ok(f)) = on_disk {
            let _ = f.sync_all();
        }
        Ok(())
    }

    /// Nothing of ours stays beside theirs.
    pub fn clear(&self) {
        let _ = fs::remove_file(self.beside());
    }
}

fn starts(p: &Path, with: &str) -> bool {
    p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(with))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(name: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("orbiters-vrcnext-flows-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("theirs")).unwrap();
        (dir.join("theirs"), dir.join("copies"))
    }

    #[test]
    fn it_is_replaced_whole_and_nothing_stays_beside_it() {
        let (theirs, copies) = at("swap");
        assert_eq!(File::find(&theirs, &copies), None, "no VRCNext");
        fs::write(theirs.join(DATA), "").unwrap();
        let f = File::find(&theirs, &copies).unwrap();
        assert_eq!((f.read().unwrap(), f.seen()), (None, None), "one that has no flow yet");
        f.write_beside(b"one").unwrap();
        assert_eq!(f.read().unwrap(), None, "not theirs yet");
        f.swap().unwrap();
        assert_eq!(f.read().unwrap().as_deref(), Some(&b"one"[..]));
        let seen = f.seen();
        assert!(seen.is_some() && seen == f.seen());
        f.write_beside(b"longer than it was").unwrap();
        f.write_beside(b"two").unwrap();
        f.clear();
        assert!(f.swap().is_err(), "nothing to put there");
        assert_eq!(f.read().unwrap().as_deref(), Some(&b"one"[..]));
        assert_eq!(fs::read_dir(&theirs).unwrap().count(), 2);
        let _ = fs::remove_dir_all(theirs.parent().unwrap());
    }

    #[test]
    fn the_first_copy_stays_for_good_and_the_last_ten() {
        let (theirs, copies) = at("copies");
        fs::write(theirs.join(NAME), "0").unwrap();
        let f = File::find(&theirs, &copies).unwrap();
        let day = 86_400_000;
        for i in 0..20i64 {
            f.back_up(i.to_string().as_bytes(), i * day).unwrap();
            f.back_up(i.to_string().as_bytes(), i * day + 5).unwrap();
        }
        let all: Vec<String> = f.kept().unwrap().iter().map(|p| fs::read_to_string(p).unwrap()).collect();
        let last: Vec<String> = (10..20).map(|i| i.to_string()).chain(["0".to_string()]).collect();
        assert_eq!(all, last, "each once, by day, the first after them by its name");
        // One that cannot be written is no copy.
        fs::remove_dir_all(&copies).unwrap();
        fs::write(&copies, "in the way").unwrap();
        assert!(f.back_up(b"x", 0).is_err());
        let _ = fs::remove_dir_all(theirs.parent().unwrap());
    }
}
