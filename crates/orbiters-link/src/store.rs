//! The blob folder's files (review 1130, S04): nothing is opened through a link or a reparse point (a junction, a
//! symlink another program put there), a cached result is used only when its bytes are still its hash, and a verified
//! file is published with a link that fails when the name exists (no replace, no window between a check and a rename).

use std::fs::OpenOptions;
use std::io;
use std::path::Path;

/// A symbolic link, or on Windows any reparse point (junctions included).
pub(crate) fn is_link(path: &Path) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(path) else { return false };
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return true;
        }
    }
    false
}

/// Makes `dir` if it is missing, and refuses one that is a link (the folder would be somewhere else).
pub(crate) fn check_dir(dir: &Path) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    if is_link(dir) || !std::fs::symlink_metadata(dir)?.is_dir() {
        return Err(io::Error::other("the blob folder is a link or not a folder"));
    }
    Ok(())
}

fn no_follow(options: &mut OpenOptions) {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
}

/// The length of a partial file to resume from; a link in its place is removed (the link, not what it points to).
pub(crate) fn partial_len(part: &Path) -> u64 {
    if is_link(part) {
        let _ = std::fs::remove_file(part);
        return 0;
    }
    std::fs::symlink_metadata(part).map_or(0, |m| if m.is_file() { m.len() } else { 0 })
}

/// Opens a partial file to append to, never through a link.
pub(crate) fn open_part(part: &Path) -> io::Result<std::fs::File> {
    if is_link(part) {
        std::fs::remove_file(part)?;
    }
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    no_follow(&mut options);
    let file = options.open(part)?;
    if is_link(part) {
        return Err(io::Error::other("the partial file is a link"));
    }
    Ok(file)
}

/// BLAKE3 of a file's bytes, read without following a link.
pub(crate) fn hash_file(path: &Path) -> io::Result<[u8; 32]> {
    if is_link(path) {
        return Err(io::Error::other("a link"));
    }
    let mut options = OpenOptions::new();
    options.read(true);
    no_follow(&mut options);
    let mut hasher = blake3::Hasher::new();
    hasher.update_reader(options.open(path)?)?;
    Ok(*hasher.finalize().as_bytes())
}

/// Whether `done` is a plain file whose bytes are `hash`.
pub(crate) fn valid(done: &Path, hash: &[u8; 32]) -> bool {
    std::fs::symlink_metadata(done).is_ok_and(|m| m.is_file()) && hash_file(done).is_ok_and(|h| h == *hash)
}

/// Gives `part` (verified) the name `done` without ever replacing what is there: a hard link fails when the name
/// exists. A valid file already there is kept; anything else there (damaged, a link) is removed and the link made again.
/// On a disk without hard links (FAT, exFAT) a rename is the fallback, after a look that the name is free.
pub(crate) fn publish(part: &Path, done: &Path, hash: &[u8; 32]) -> io::Result<()> {
    for _ in 0..2 {
        match std::fs::hard_link(part, done) {
            Ok(()) => return std::fs::remove_file(part),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                if valid(done, hash) {
                    return std::fs::remove_file(part);
                }
                std::fs::remove_file(done)?;
            }
            Err(_) => {
                if std::fs::symlink_metadata(done).is_ok() {
                    if valid(done, hash) {
                        return std::fs::remove_file(part);
                    }
                    std::fs::remove_file(done)?;
                }
                return std::fs::rename(part, done);
            }
        }
    }
    Err(io::Error::other("the blob's name stays taken"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_published_file_never_replaces_a_valid_one_and_replaces_a_damaged_one() {
        let dir = tempfile::tempdir().unwrap();
        let (part, done) = (dir.path().join("x.part"), dir.path().join("x"));
        std::fs::write(&part, b"bytes").unwrap();
        let hash = *blake3::hash(b"bytes").as_bytes();
        std::fs::write(&done, b"damaged").unwrap();
        publish(&part, &done, &hash).unwrap();
        assert_eq!(std::fs::read(&done).unwrap(), b"bytes");
        assert!(!part.exists());
        std::fs::write(&part, b"bytes").unwrap();
        publish(&part, &done, &hash).unwrap();
        assert!(valid(&done, &hash) && !part.exists());
    }

    #[test]
    fn a_link_in_place_of_a_partial_file_is_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let outside = dir.path().join("someone's file.txt");
        std::fs::write(&outside, b"keep me").unwrap();
        let part = dir.path().join("x.part");
        #[cfg(windows)]
        let made = std::os::windows::fs::symlink_file(&outside, &part);
        #[cfg(unix)]
        let made = std::os::unix::fs::symlink(&outside, &part);
        if made.is_err() {
            return; // this account may not make links (Windows without developer mode): nothing to test
        }
        assert_eq!(partial_len(&part), 0, "a link's target is not resumed from");
        let mut f = open_part(&part).unwrap();
        std::io::Write::write_all(&mut f, b"new").unwrap();
        assert_eq!(std::fs::read(&outside).unwrap(), b"keep me");
    }
}
