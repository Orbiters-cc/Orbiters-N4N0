//! Where the setup people download keeps the programs it installs (batch 1203, "trust"): appended after the program's last
//! section, as Windows installers (NSIS, Inno Setup, self-extracting archives) carry theirs, instead of compiled into its
//! read-only data. The program itself is then an ordinary one, the uninstaller left in the install folder is the very same
//! program without anything appended, and an Authenticode signature added later covers the appended bytes too (they lie
//! before the certificate table, which the signature's hash includes).
//!
//! Layout: `[program][payload][payload length, u64 LE][MAGIC]`, then, once signed, the certificate table (Windows aligns
//! it to 8 bytes, with at most 7 zero bytes before it). Nothing here is hidden or encoded: the payload is the plain
//! zstd archive `orbiters_update::payload` makes, and `cargo xtask dist` appends it (`xtask/src/dist.rs`). xtask includes
//! this very file (`check-dist` finds the payload with the setup's own reader), so it uses nothing but std.

use std::io::{Read, Seek, SeekFrom};

/// Marks the end of an appended payload.
pub const MAGIC: &[u8; 8] = b"N4N0PAY1";
/// The length and the mark after the payload.
pub const TRAILER: u64 = 16;

/// The payload's place in a program file: its start and its length; `None` when nothing is appended (the uninstaller).
pub fn locate<R: Read + Seek>(file: &mut R) -> std::io::Result<Option<(u64, u64)>> {
    let len = file.seek(SeekFrom::End(0))?;
    let mut head = vec![0u8; 4096.min(len as usize)];
    file.seek(SeekFrom::Start(0))?;
    file.read_exact(&mut head)?;
    let Some(pe) = Pe::read(&head) else { return Ok(None) };
    // Before the certificate table when signed, else the file's end.
    let end = match pe.certificates {
        Some((offset, size)) if offset >= pe.sections_end && offset + size <= len => offset,
        Some(_) => return Ok(None),
        None => len,
    };
    // At most 7 zero bytes of alignment before a certificate table.
    let tail_len = (TRAILER + 7).min(end.saturating_sub(pe.sections_end));
    let mut tail = vec![0u8; tail_len as usize];
    file.seek(SeekFrom::Start(end - tail_len))?;
    file.read_exact(&mut tail)?;
    let mut stop = tail.len();
    if pe.certificates.is_some() {
        while stop > 0 && tail[stop - 1] == 0 && tail.len() - stop < 7 {
            stop -= 1;
        }
    }
    if stop < TRAILER as usize || &tail[stop - 8..stop] != MAGIC {
        return Ok(None);
    }
    let size = u64::from_le_bytes(tail[stop - 16..stop - 8].try_into().expect("8 bytes"));
    let trailer_at = end - tail_len + stop as u64 - TRAILER;
    let Some(start) = trailer_at.checked_sub(size) else { return Ok(None) };
    // It begins where the program ends: never inside it.
    if start != pe.sections_end || size == 0 {
        return Ok(None);
    }
    Ok(Some((start, size)))
}

/// What a setup holds after its program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum Holds {
    Programs,
    /// Nothing was ever appended: the uninstaller.
    Nothing,
    /// Less than was appended: a download that broke off. Nothing of it can be installed, and it is no uninstaller either.
    Cut,
}

/// What `file` holds.
#[allow(dead_code)]
pub fn holds<R: Read + Seek>(file: &mut R) -> std::io::Result<Holds> {
    if locate(file)?.is_some() {
        return Ok(Holds::Programs);
    }
    let len = file.seek(SeekFrom::End(0))?;
    let mut head = vec![0u8; 4096.min(len as usize)];
    file.seek(SeekFrom::Start(0))?;
    file.read_exact(&mut head)?;
    let Some(pe) = Pe::read(&head) else { return Ok(Holds::Nothing) };
    // (a signed program without programs has its certificates right after it, at most aligned)
    let ends = match pe.certificates {
        Some((offset, size)) if offset + size <= len => offset,
        Some(_) => return Ok(Holds::Cut),
        None => len,
    };
    Ok(if ends > pe.sections_end + 7 { Holds::Cut } else { Holds::Nothing })
}

/// What `locate` needs of a program's headers.
struct Pe {
    /// Where the last section's bytes end in the file.
    sections_end: u64,
    /// The certificate table's file offset and size, when signed.
    certificates: Option<(u64, u64)>,
}

impl Pe {
    fn read(head: &[u8]) -> Option<Self> {
        let u16_at = |o: usize| head.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
        let u32_at = |o: usize| head.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        if head.get(..2)? != b"MZ" {
            return None;
        }
        let pe = u32_at(0x3c)? as usize;
        if head.get(pe..pe + 4)? != b"PE\0\0" {
            return None;
        }
        let sections = u16_at(pe + 6)? as usize;
        let optional = pe + 24;
        let optional_size = u16_at(pe + 20)? as usize;
        let directories = optional + if u16_at(optional)? == 0x20b { 112 } else { 96 };
        // The fifth directory: the certificate table, its address a file offset.
        let (cert_at, cert_size) = (u32_at(directories + 4 * 8)?, u32_at(directories + 4 * 8 + 4)?);
        let table = optional + optional_size;
        let mut sections_end = 0u64;
        for i in 0..sections {
            let s = table + i * 40;
            let (raw_size, raw) = (u32_at(s + 16)?, u32_at(s + 20)?);
            sections_end = sections_end.max(raw as u64 + raw_size as u64);
        }
        Some(Pe { sections_end, certificates: (cert_size > 0).then_some((cert_at as u64, cert_size as u64)) })
    }
}

/// `program` with `payload` appended as the setup carries it (what `cargo xtask dist` does, for the tests).
#[cfg(test)]
#[allow(dead_code)]
pub fn appended(program: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut out = program.to_vec();
    out.extend_from_slice(payload);
    out.extend_from_slice(&(payload.len() as u64).to_le_bytes());
    out.extend_from_slice(MAGIC);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// A minimal PE32+ program: headers in the first 0x400 bytes, one section of 0x200 bytes after them.
    fn program() -> Vec<u8> {
        let mut b = vec![0u8; 0x600];
        b[..2].copy_from_slice(b"MZ");
        b[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        b[0x80..0x84].copy_from_slice(b"PE\0\0");
        b[0x86..0x88].copy_from_slice(&1u16.to_le_bytes()); // one section
        b[0x94..0x96].copy_from_slice(&240u16.to_le_bytes()); // optional header's size
        b[0x98..0x9a].copy_from_slice(&0x20bu16.to_le_bytes()); // PE32+
        let table = 0x98 + 240;
        b[table..table + 5].copy_from_slice(b".text");
        b[table + 16..table + 20].copy_from_slice(&0x200u32.to_le_bytes()); // raw size
        b[table + 20..table + 24].copy_from_slice(&0x400u32.to_le_bytes()); // raw pointer
        b
    }

    /// Signs `file` as signtool lays it out: zero bytes to an 8-byte boundary, then the certificate table, named by the
    /// fifth data directory.
    fn signed(mut file: Vec<u8>) -> Vec<u8> {
        while !file.len().is_multiple_of(8) {
            file.push(0);
        }
        let at = file.len() as u32;
        file.extend_from_slice(&[0x30u8; 1200]);
        let dir = 0x98 + 112 + 4 * 8;
        file[dir..dir + 4].copy_from_slice(&at.to_le_bytes());
        file[dir + 4..dir + 8].copy_from_slice(&1200u32.to_le_bytes());
        file
    }

    #[test]
    fn the_payload_is_found_after_the_program_signed_or_not() {
        let payload: Vec<u8> = (0..5000u32).map(|i| (i * 7 % 251) as u8).collect();
        for odd in [0usize, 1, 3, 7] {
            let payload = &payload[..payload.len() - odd];
            let plain = appended(&program(), payload);
            let at = locate(&mut Cursor::new(&plain)).unwrap();
            assert_eq!(at, Some((0x600, payload.len() as u64)), "unsigned, {odd}");
            let signed = signed(plain.clone());
            let (start, len) = locate(&mut Cursor::new(&signed)).unwrap().expect("signed");
            assert_eq!(&signed[start as usize..(start + len) as usize], payload, "signed, {} padding bytes", (8 - plain.len() % 8) % 8);
        }
    }

    #[test]
    fn a_program_with_nothing_appended_has_no_payload() {
        assert_eq!(locate(&mut Cursor::new(program())).unwrap(), None, "the uninstaller");
        assert_eq!(locate(&mut Cursor::new(signed(program()))).unwrap(), None, "the uninstaller, signed");
        assert_eq!(locate(&mut Cursor::new(b"not a program".to_vec())).unwrap(), None);
        // A length that would reach into the program, or a mark alone: refused.
        let mut lying = program();
        lying.extend_from_slice(&[1, 2, 3]);
        lying.extend_from_slice(&100u64.to_le_bytes());
        lying.extend_from_slice(MAGIC);
        assert_eq!(locate(&mut Cursor::new(lying)).unwrap(), None);
    }

    /// 2027-01-01: a setup of which only a part had come opened the uninstaller.
    #[test]
    fn a_setup_cut_short_is_not_the_uninstaller() {
        let what = |file: &[u8]| holds(&mut Cursor::new(file)).unwrap();
        let whole = appended(&program(), &[7u8; 5000]);
        assert_eq!((what(&whole), what(&signed(whole.clone()))), (Holds::Programs, Holds::Programs));
        assert_eq!((what(&program()), what(&signed(program()))), (Holds::Nothing, Holds::Nothing), "the uninstaller, signed or not");
        for missing in [1, 8, 16, 17, 2500, 5000] {
            assert_eq!(what(&whole[..whole.len() - missing]), Holds::Cut, "{missing} bytes missing");
        }
        let signed = signed(whole);
        for missing in [1, 1200, 1300, 4000] {
            assert_eq!(what(&signed[..signed.len() - missing]), Holds::Cut, "signed, {missing} bytes missing");
        }
    }
}
