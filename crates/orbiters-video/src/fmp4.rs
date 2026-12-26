//! Fragment start times for Media Foundation's fragmented MP4 recordings.
//!
//! Media Foundation's fragmented MP4 sink writes no `tfdt` (track fragment decode time) box, so a reader must add up
//! every earlier sample's duration to know when a fragment starts. FFmpeg does. Media Foundation's own MP4 source
//! instead took a fragment's start from the file's random access index (`mfra`), whose entries give the time of the
//! fragment's key frame: on a real recording every fragment from the first one with a key frame past its start read
//! up to 0.3 s late or early, so frame steps skipped and repeated frames and trims cut beside the frame shown.
//! With a `tfdt` in every fragment it reads each frame at the time written.
//!
//! [`add_fragment_start_times`] writes the missing `tfdt` boxes in place once a recording is finished, without moving
//! a byte of media: the room comes from the composition time offsets Media Foundation writes for every sample, which
//! are all zero for streams without reordered frames (its H.264 without B-frames, AAC) and so carry nothing.

use orbiters_core::app_log::OrLog as _;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

/// What [`add_fragment_start_times`] did to a file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FragmentTimes {
    /// Track fragments that got their start time.
    pub written: usize,
    /// Track fragments that already had one.
    pub present: usize,
    /// Track fragments left as they were: no room (fewer than four samples, or reordered frames).
    pub skipped: usize,
}

/// A moof larger than this is not one Media Foundation wrote (it holds a third of a second of samples).
const MAX_MOOF: u64 = 16 << 20;

/// Writes a `tfdt` into every track fragment of the fragmented MP4 at `path` that lacks one, in place: the file keeps
/// its size and every box its offset. A file that is not a fragmented MP4 is left untouched.
pub fn add_fragment_start_times(path: &Path) -> io::Result<FragmentTimes> {
    let mut file = File::options().read(true).write(true).open(path)?;
    let len = file.metadata()?.len();
    let mut defaults = Vec::new();
    let mut decode_times: Vec<(u32, u64)> = Vec::new();
    let mut stats = FragmentTimes::default();
    let mut rewrites: Vec<(u64, Vec<u8>)> = Vec::new();
    let mut at = 0u64;
    while at + 8 <= len {
        file.seek(SeekFrom::Start(at))?;
        let mut head = [0u8; 16];
        file.read_exact(&mut head[..8])?;
        let mut size = u32::from_be_bytes(head[..4].try_into().unwrap()) as u64;
        let kind = [head[4], head[5], head[6], head[7]];
        if size == 1 {
            file.read_exact(&mut head[8..16])?;
            size = u64::from_be_bytes(head[8..16].try_into().unwrap());
        } else if size == 0 {
            size = len - at;
        }
        if size < 8 || at + size > len {
            break; // an interrupted recording's last box: nothing after it to time
        }
        match &kind {
            b"moov" if size <= MAX_MOOF => {
                let moov = read_at(&mut file, at, size)?;
                defaults = track_defaults(&moov);
            }
            b"moof" if size <= MAX_MOOF => {
                let mut moof = read_at(&mut file, at, size)?;
                if time_fragment(&mut moof, &defaults, &mut decode_times, &mut stats) {
                    rewrites.push((at, moof));
                }
            }
            _ => {}
        }
        at += size;
    }
    // Written only once the whole file was read: a read that fails leaves the file untouched (REC-12).
    for (at, moof) in &rewrites {
        file.seek(SeekFrom::Start(*at))?;
        file.write_all(moof)?;
    }
    if stats.written > 0 {
        file.sync_all()?;
    }
    Ok(stats)
}

/// What [`time_every_fragment`] did: the in-place pass, then the fragments it had no room for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Timing {
    pub in_place: FragmentTimes,
    /// Track fragments given their start time by writing the file again with room for it.
    pub inserted: usize,
    /// Track fragments still without a start time (the file could not be written again: it is kept as it was).
    pub left: usize,
}

/// Every track fragment of the finished recording at `path` gets its start time (REC-12). First in place
/// ([`add_fragment_start_times`]); a fragment with no room for it (fewer than four samples, reordered frames, a start past
/// 32 bits) used to be left so, and Media Foundation mis-timed it. Those are given one by writing the file again beside
/// it, with the media offsets that move set right, checked, and only then put in the original's place; on any failure the
/// original stays as it is and [`Timing::left`] says how many fragments are still without a start time. Then its end is made
/// readable ([`keep_the_end_readable`]); a file for which that fails is as good as it was.
pub fn time_every_fragment(path: &Path) -> io::Result<Timing> {
    let timing = give_start_times(path)?;
    keep_the_end_readable(path).or_log("the end of a recording could not be made readable");
    Ok(timing)
}

/// Media Foundation's reader takes a file in blocks of this size.
const BLOCK: u64 = 256 << 10;

/// Media Foundation's reader stops before a fragment whose moof begins in one block and ends in the file's last one, when that is not
/// full: the last moments of a recording were not played, and it was not turned into an ordinary MP4 ("frame_count_mismatch"). An empty
/// box of a block's size at the end, before the random access index, makes that block a full one. Whether the file needed it.
fn keep_the_end_readable(path: &Path) -> io::Result<bool> {
    let mut file = File::options().read(true).write(true).open(path)?;
    let len = file.metadata()?.len();
    let last = len.saturating_sub(1) / BLOCK * BLOCK;
    let (mut at, mut across, mut index) = (0u64, false, None);
    while at + 8 <= len {
        let (kind, size) = box_head(&mut file, at, len)?;
        if size < 8 || at + size > len {
            return Ok(false); // cut short: what is after its last whole box is not to be read
        }
        across |= &kind == b"moof" && at < last && last < at + size;
        if &kind == b"mfra" && at + size == len && size <= MAX_MOOF {
            index = Some(read_at(&mut file, at, size)?);
        }
        at += size;
    }
    if !across || at != len {
        return Ok(false);
    }
    let mut end = (BLOCK as u32).to_be_bytes().to_vec();
    end.extend_from_slice(b"free");
    end.resize(BLOCK as usize, 0);
    let index = index.unwrap_or_default();
    end.extend_from_slice(&index);
    let from = len - index.len() as u64;
    // The room first: a full disk says so before a byte of the file is another.
    let done = file.set_len(len + BLOCK).and_then(|()| file.seek(SeekFrom::Start(from))).and_then(|_| file.write_all(&end)).and_then(|()| file.sync_all());
    if let Err(e) = done {
        let _ = file.seek(SeekFrom::Start(from)).and_then(|_| file.write_all(&index)).and_then(|()| file.set_len(len));
        return Err(e);
    }
    Ok(true)
}

fn give_start_times(path: &Path) -> io::Result<Timing> {
    let in_place = add_fragment_start_times(path)?;
    let mut timing = Timing { in_place, inserted: 0, left: in_place.skipped };
    if in_place.skipped == 0 {
        return Ok(timing);
    }
    let beside = path.with_extension("mp4.timing");
    let result = (|| -> io::Result<Option<usize>> {
        let Some(inserted) = insert_start_times(path, &beside)? else { return Ok(None) };
        // Checked before it replaces anything: every fragment of the new file has its start time.
        let check = scan_missing(&beside)?;
        if check != 0 {
            return Ok(None);
        }
        std::fs::rename(&beside, path)?;
        Ok(Some(inserted))
    })();
    match result {
        Ok(Some(inserted)) => {
            timing.inserted = inserted;
            timing.left = 0;
        }
        Ok(None) => {
            let _ = std::fs::remove_file(&beside);
        }
        Err(e) => {
            let _ = std::fs::remove_file(&beside);
            return Err(e);
        }
    }
    Ok(timing)
}

/// How many track fragments of the file at `path` have no start time.
fn scan_missing(path: &Path) -> io::Result<usize> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    let mut missing = 0;
    let mut at = 0u64;
    while at + 8 <= len {
        let (kind, size) = box_head(&mut file, at, len)?;
        if size < 8 || at + size > len {
            break;
        }
        if &kind == b"moof" && size <= MAX_MOOF {
            let moof = read_at(&mut file, at, size)?;
            for (kind, traf, traf_size) in children(&moof, 8, moof.len()) {
                if &kind == b"traf" && !children(&moof, traf + 8, traf + traf_size).iter().any(|k| &k.0 == b"tfdt") {
                    missing += 1;
                }
            }
        }
        at += size;
    }
    Ok(missing)
}

/// Last complete moof/mdat pair of a recording interrupted inside the following
/// fragment. A complete movie or an unrecognised layout needs no repair.
#[cfg(any(windows, target_os = "macos"))]
pub(crate) fn intact_prefix(file: &mut File) -> io::Result<Option<u64>> {
    let len = file.metadata()?.len();
    let mut at = 0;
    let mut end = None;
    let mut pending = false;
    while at < len {
        if len - at < 8 {
            return Ok(end);
        }
        let (kind, size) = match box_head(file, at, len) {
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(end),
            other => other?,
        };
        if size < 8 || size > len - at {
            return Ok(end);
        }
        at += size;
        match &kind {
            b"moof" => pending = true,
            b"mdat" if pending => {
                end = Some(at);
                pending = false;
            }
            b"mfra" => return Ok(None),
            _ => {}
        }
    }
    Ok(if pending { end } else { None })
}

/// A top-level box's type and size at `at` (its size as the whole rest of the file when it says 0).
fn box_head(file: &mut File, at: u64, len: u64) -> io::Result<([u8; 4], u64)> {
    file.seek(SeekFrom::Start(at))?;
    let mut head = [0u8; 16];
    file.read_exact(&mut head[..8])?;
    let mut size = u32::from_be_bytes(head[..4].try_into().unwrap()) as u64;
    let kind = [head[4], head[5], head[6], head[7]];
    if size == 1 {
        file.read_exact(&mut head[8..16])?;
        size = u64::from_be_bytes(head[8..16].try_into().unwrap());
    } else if size == 0 {
        size = len - at;
    }
    Ok((kind, size))
}

/// Writes `from` again at `to` with a version 1 `tfdt` after the `tfhd` of every track fragment that lacks one. What
/// points into the file moves with it: the absolute base data offsets of later fragments, a fragment's data offsets from
/// its own moof, and the random access index's fragment offsets. `None` (nothing written) for a file with any box this does
/// not know how to move (a segment index, say), or one that ends in a cut box: left as it is.
/// The extended type of the `uuid` box in which Media Foundation writes its version, before the moov.
const MF_VERSION_UUID: [u8; 16] = [0x5c, 0xa7, 0x08, 0xfb, 0x32, 0x8e, 0x42, 0x05, 0xa8, 0x61, 0x65, 0x0e, 0xca, 0x0a, 0x95, 0x96];

fn insert_start_times(from: &Path, to: &Path) -> io::Result<Option<usize>> {
    let mut src = File::open(from)?;
    let len = src.metadata()?.len();
    let mut boxes = Vec::new();
    let mut at = 0u64;
    while at + 8 <= len {
        let (kind, size) = box_head(&mut src, at, len)?;
        if size < 8 || at + size > len {
            return Ok(None);
        }
        // Boxes known to hold no file offset (Media Foundation writes `pdin` and its version `uuid` before the moov); any other
        // could point into the file, which moves.
        let known = matches!(&kind, b"ftyp" | b"styp" | b"moov" | b"moof" | b"mdat" | b"mfra" | b"free" | b"skip" | b"pdin")
            || (&kind == b"uuid" && size >= 24 && read_at(&mut src, at + 8, 16)? == MF_VERSION_UUID);
        if !known || (&kind == b"moof" && size > MAX_MOOF) {
            return Ok(None);
        }
        boxes.push((kind, at, size));
        at += size;
    }
    if at != len {
        return Ok(None);
    }
    let mut defaults = Vec::new();
    let mut decode_times: Vec<(u32, u64)> = Vec::new();
    // Each moof's offset before and after, for the random access index.
    let mut moved: Vec<(u64, u64)> = Vec::new();
    let mut shift = 0u64;
    let mut inserted = 0usize;
    let mut out = io::BufWriter::new(File::create(to)?);
    for &(kind, at, size) in &boxes {
        match &kind {
            b"moov" => {
                let moov = read_at(&mut src, at, size)?;
                defaults = track_defaults(&moov);
                out.write_all(&moov)?;
            }
            b"moof" => {
                let moof = read_at(&mut src, at, size)?;
                let Some((rebuilt, added)) = moof_with_start_times(&moof, &defaults, &mut decode_times, shift) else { return Ok(None) };
                moved.push((at, at + shift));
                shift += (rebuilt.len() - moof.len()) as u64;
                inserted += added;
                out.write_all(&rebuilt)?;
            }
            b"mfra" => {
                let mut mfra = read_at(&mut src, at, size)?;
                if !move_random_access(&mut mfra, &moved) {
                    return Ok(None);
                }
                out.write_all(&mfra)?;
            }
            _ => {
                src.seek(SeekFrom::Start(at))?;
                io::copy(&mut (&mut src).take(size), &mut out)?;
            }
        }
    }
    let file = out.into_inner().map_err(|e| e.into_error())?;
    file.sync_all()?;
    Ok(Some(inserted))
}

/// One moof with a version 1 `tfdt` in each traf lacking one; `shift`: how far the earlier boxes moved the file already.
/// The rebuilt moof and how many tfdt it got; `None` for a moof this cannot rebuild.
fn moof_with_start_times(moof: &[u8], defaults: &[(u32, u32)], decode_times: &mut Vec<(u32, u64)>, shift: u64) -> Option<(Vec<u8>, usize)> {
    let trafs: Vec<_> = children(moof, 8, moof.len());
    let missing = trafs
        .iter()
        .filter(|(k, t, s)| k == b"traf" && !children(moof, t + 8, t + s).iter().any(|c| &c.0 == b"tfdt"))
        .count();
    let growth = 20 * missing as u64;
    if moof.len() as u64 + growth > u32::MAX as u64 {
        return None;
    }
    let mut out = Vec::with_capacity(moof.len() + growth as usize);
    out.extend_from_slice(&((moof.len() as u64 + growth) as u32).to_be_bytes());
    out.extend_from_slice(b"moof");
    let mut first_traf = true;
    for &(kind, traf, traf_size) in &trafs {
        if &kind != b"traf" {
            out.extend_from_slice(&moof[traf..traf + traf_size]);
            continue;
        }
        let kids = children(moof, traf + 8, traf + traf_size);
        let &(_, tfhd, tfhd_size) = kids.iter().find(|k| &k.0 == b"tfhd")?;
        if tfhd_size < 16 {
            return None;
        }
        let tfhd_flags = be32(moof, tfhd + 8) & 0x00ff_ffff;
        let track = be32(moof, tfhd + 12);
        let mut field = tfhd + 16;
        if tfhd_flags & 0x1 != 0 {
            field += 8;
        }
        if tfhd_flags & 0x2 != 0 {
            field += 4;
        }
        let default_duration = if tfhd_flags & 0x8 != 0 && field + 4 <= tfhd + tfhd_size { be32(moof, field) } else { defaults.iter().find(|d| d.0 == track).map_or(0, |d| d.1) };
        let truns: Vec<Trun> = kids.iter().filter(|k| &k.0 == b"trun").filter_map(|k| Trun::parse(moof, k.1, k.2)).collect();
        if truns.len() != kids.iter().filter(|k| &k.0 == b"trun").count() {
            return None;
        }
        let duration: u64 = truns.iter().map(|t| t.duration(moof, default_duration)).sum();
        let slot = match decode_times.iter().position(|d| d.0 == track) {
            Some(i) => i,
            None => {
                decode_times.push((track, 0));
                decode_times.len() - 1
            }
        };
        let has = kids.iter().find(|k| &k.0 == b"tfdt");
        let start = match has {
            Some(&(_, tfdt, _)) => {
                if moof[tfdt + 8] == 1 { u64::from_be_bytes(moof[tfdt + 12..tfdt + 20].try_into().unwrap()) } else { be32(moof, tfdt + 12) as u64 }
            }
            None => decode_times[slot].1,
        };
        decode_times[slot].1 = start + duration;
        let add = if has.is_none() { 20 } else { 0 };
        // Data offsets from the moof's start move by its whole growth: the media follows the moof (the first traf, or any with
        // default-base-is-moof). Later trafs without either count from the earlier traf's data, which moved as much.
        let from_moof = tfhd_flags & 0x1 == 0 && (first_traf || tfhd_flags & 0x0002_0000 != 0);
        first_traf = false;
        out.extend_from_slice(&((traf_size + add) as u32).to_be_bytes());
        out.extend_from_slice(b"traf");
        for &(kind, at, size) in &kids {
            let mut part = moof[at..at + size].to_vec();
            if &kind == b"tfhd" && tfhd_flags & 0x1 != 0 {
                // An absolute offset in the file: everything before the media moved by `shift` and this moof's growth.
                let old = u64::from_be_bytes(part[16..24].try_into().unwrap());
                part[16..24].copy_from_slice(&(old + shift + growth).to_be_bytes());
            }
            if &kind == b"trun" && from_moof {
                let flags = be32(&part, 8) & 0x00ff_ffff;
                if flags & 0x1 != 0 {
                    let old = be32(&part, 16) as i64;
                    let new = old + growth as i64;
                    part[16..20].copy_from_slice(&i32::try_from(new).ok()?.to_be_bytes());
                }
            }
            out.extend_from_slice(&part);
            if &kind == b"tfhd" && add > 0 {
                out.extend_from_slice(&20u32.to_be_bytes());
                out.extend_from_slice(b"tfdt");
                out.extend_from_slice(&0x0100_0000u32.to_be_bytes());
                out.extend_from_slice(&start.to_be_bytes());
            }
        }
    }
    (out.len() as u64 == moof.len() as u64 + growth).then_some((out, missing))
}

/// The random access index's fragment offsets (`mfra/tfra`), moved as the fragments did; false for one this cannot read.
fn move_random_access(mfra: &mut [u8], moved: &[(u64, u64)]) -> bool {
    for (kind, at, size) in children(mfra, 8, mfra.len()) {
        if &kind != b"tfra" {
            continue;
        }
        if size < 24 {
            return false;
        }
        let version = mfra[at + 8];
        let sizes = be32(mfra, at + 16);
        let (traf_len, trun_len, sample_len) = (((sizes >> 4) & 3) as usize + 1, ((sizes >> 2) & 3) as usize + 1, (sizes & 3) as usize + 1);
        let count = be32(mfra, at + 20) as usize;
        let wide = if version == 1 { 8 } else { 4 };
        let entry = 2 * wide + traf_len + trun_len + sample_len;
        if at + 24 + count * entry > at + size {
            return false;
        }
        for i in 0..count {
            let field = at + 24 + i * entry + wide;
            let old = if wide == 8 { u64::from_be_bytes(mfra[field..field + 8].try_into().unwrap()) } else { be32(mfra, field) as u64 };
            let Some(&(_, new)) = moved.iter().find(|m| m.0 == old) else { return false };
            if wide == 8 {
                mfra[field..field + 8].copy_from_slice(&new.to_be_bytes());
            } else {
                let Ok(new) = u32::try_from(new) else { return false };
                mfra[field..field + 4].copy_from_slice(&new.to_be_bytes());
            }
        }
    }
    true
}

fn read_at(file: &mut File, at: u64, size: u64) -> io::Result<Vec<u8>> {
    let mut buf = vec![0u8; size as usize];
    file.seek(SeekFrom::Start(at))?;
    file.read_exact(&mut buf)?;
    Ok(buf)
}

/// The child boxes of `buf[from..to]`: (type, start, size). Stops at the first malformed one.
fn children(buf: &[u8], from: usize, to: usize) -> Vec<([u8; 4], usize, usize)> {
    let mut out = Vec::new();
    let mut at = from;
    while at + 8 <= to {
        let size = be32(buf, at) as usize;
        if size < 8 || at + size > to {
            break;
        }
        out.push(([buf[at + 4], buf[at + 5], buf[at + 6], buf[at + 7]], at, size));
        at += size;
    }
    out
}

fn be32(buf: &[u8], at: usize) -> u32 {
    u32::from_be_bytes(buf[at..at + 4].try_into().unwrap())
}

/// Every track's default sample duration from `moov/mvex/trex`.
fn track_defaults(moov: &[u8]) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    for (kind, at, size) in children(moov, 8, moov.len()) {
        if &kind != b"mvex" {
            continue;
        }
        for (kind, at, size) in children(moov, at + 8, at + size) {
            if &kind == b"trex" && size >= 32 {
                out.push((be32(moov, at + 12), be32(moov, at + 20)));
            }
        }
        let _ = size;
    }
    out
}

/// One trun's sample count, flags and start of its per-sample records.
struct Trun {
    at: usize,
    size: usize,
    flags: u32,
    count: usize,
    records: usize,
}

impl Trun {
    fn parse(buf: &[u8], at: usize, size: usize) -> Option<Trun> {
        if size < 16 {
            return None;
        }
        let flags = be32(buf, at + 8) & 0x00ff_ffff;
        let count = be32(buf, at + 12) as usize;
        let records = at + 16 + if flags & 0x1 != 0 { 4 } else { 0 } + if flags & 0x4 != 0 { 4 } else { 0 };
        let trun = Trun { at, size, flags, count, records };
        (records + count * trun.record_len() == at + size).then_some(trun)
    }

    fn record_len(&self) -> usize {
        4 * (self.flags & 0xf00).count_ones() as usize
    }

    /// Byte offset of a field inside a sample's record: 0x100 duration, 0x200 size, 0x400 flags, 0x800 offset.
    fn field(&self, sample: usize, bit: u32) -> usize {
        self.records + sample * self.record_len() + 4 * (self.flags & 0xf00 & (bit - 1)).count_ones() as usize
    }

    fn duration(&self, buf: &[u8], default: u32) -> u64 {
        if self.flags & 0x100 == 0 {
            return default as u64 * self.count as u64;
        }
        (0..self.count).map(|i| be32(buf, self.field(i, 0x100)) as u64).sum()
    }

    /// Whether every composition time offset is zero, so the field can go.
    fn offsets_all_zero(&self, buf: &[u8]) -> bool {
        self.flags & 0x800 != 0 && (0..self.count).all(|i| be32(buf, self.field(i, 0x800)) == 0)
    }

    /// The trun without its composition time offsets.
    fn without_offsets(&self, buf: &[u8]) -> Vec<u8> {
        let flags = self.flags & !0x800;
        let mut out = Vec::with_capacity(self.size - 4 * self.count);
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&buf[self.at + 4..self.at + 8]);
        out.extend_from_slice(&((be32(buf, self.at + 8) & 0xff00_0000) | flags).to_be_bytes());
        out.extend_from_slice(&buf[self.at + 12..self.records]);
        for i in 0..self.count {
            let rec = self.records + i * self.record_len();
            out.extend_from_slice(&buf[rec..rec + self.record_len() - 4]);
        }
        let len = out.len() as u32;
        out[..4].copy_from_slice(&len.to_be_bytes());
        out
    }
}

/// Adds the missing `tfdt` to each traf of one moof, keeping the moof's size. Returns whether it changed.
fn time_fragment(moof: &mut [u8], defaults: &[(u32, u32)], decode_times: &mut Vec<(u32, u64)>, stats: &mut FragmentTimes) -> bool {
    let mut changed = false;
    for (kind, traf, traf_size) in children(moof, 8, moof.len()) {
        if &kind != b"traf" {
            continue;
        }
        let kids = children(moof, traf + 8, traf + traf_size);
        let Some(&(_, tfhd, tfhd_size)) = kids.iter().find(|k| &k.0 == b"tfhd") else { continue };
        if tfhd_size < 16 {
            continue;
        }
        let tfhd_flags = be32(moof, tfhd + 8) & 0x00ff_ffff;
        let track = be32(moof, tfhd + 12);
        let mut field = tfhd + 16;
        for bit in [0x1u32, 0x2] {
            if tfhd_flags & bit != 0 {
                field += if bit == 0x1 { 8 } else { 4 };
            }
        }
        let default_duration = if tfhd_flags & 0x8 != 0 && field + 4 <= tfhd + tfhd_size {
            be32(moof, field)
        } else {
            defaults.iter().find(|d| d.0 == track).map_or(0, |d| d.1)
        };
        let truns: Vec<Trun> = kids.iter().filter(|k| &k.0 == b"trun").filter_map(|k| Trun::parse(moof, k.1, k.2)).collect();
        let duration: u64 = truns.iter().map(|t| t.duration(moof, default_duration)).sum();
        let slot = match decode_times.iter().position(|d| d.0 == track) {
            Some(i) => i,
            None => {
                decode_times.push((track, 0));
                decode_times.len() - 1
            }
        };
        if let Some(&(_, tfdt, _)) = kids.iter().find(|k| &k.0 == b"tfdt") {
            let version = moof[tfdt + 8];
            decode_times[slot].1 = if version == 1 { u64::from_be_bytes(moof[tfdt + 12..tfdt + 20].try_into().unwrap()) } else { be32(moof, tfdt + 12) as u64 } + duration;
            stats.present += 1;
            continue;
        }
        let start = decode_times[slot].1;
        decode_times[slot].1 += duration;
        if truns.len() != kids.iter().filter(|k| &k.0 == b"trun").count() {
            stats.skipped += 1;
            continue;
        }
        // Room: every all-zero composition offset field. A `free` box takes what the tfdt leaves (0 or 8+ bytes).
        let room: usize = truns.iter().filter(|t| t.offsets_all_zero(moof)).map(|t| 4 * t.count).sum();
        let tfdt_len = match room {
            16 | 24 if start <= u32::MAX as u64 => 16,
            20 => 20,
            r if r >= 28 => 20,
            _ => {
                stats.skipped += 1;
                continue;
            }
        };
        let mut rebuilt = Vec::with_capacity(traf_size);
        rebuilt.extend_from_slice(&moof[traf..traf + 8]);
        for &(kind, at, size) in &kids {
            if &kind == b"trun" {
                let trun = truns.iter().find(|t| t.at == at).unwrap();
                if trun.offsets_all_zero(moof) {
                    rebuilt.extend_from_slice(&trun.without_offsets(moof));
                } else {
                    rebuilt.extend_from_slice(&moof[at..at + size]);
                }
            } else {
                rebuilt.extend_from_slice(&moof[at..at + size]);
            }
            if &kind == b"tfhd" {
                if tfdt_len == 20 {
                    rebuilt.extend_from_slice(&20u32.to_be_bytes());
                    rebuilt.extend_from_slice(b"tfdt");
                    rebuilt.extend_from_slice(&0x0100_0000u32.to_be_bytes());
                    rebuilt.extend_from_slice(&start.to_be_bytes());
                } else {
                    rebuilt.extend_from_slice(&16u32.to_be_bytes());
                    rebuilt.extend_from_slice(b"tfdt");
                    rebuilt.extend_from_slice(&0u32.to_be_bytes());
                    rebuilt.extend_from_slice(&(start as u32).to_be_bytes());
                }
            }
        }
        let pad = traf_size - rebuilt.len();
        if pad > 0 {
            rebuilt.extend_from_slice(&(pad as u32).to_be_bytes());
            rebuilt.extend_from_slice(b"free");
            rebuilt.resize(traf_size, 0);
        }
        debug_assert_eq!(rebuilt.len(), traf_size);
        moof[traf..traf + traf_size].copy_from_slice(&rebuilt);
        stats.written += 1;
        changed = true;
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mp4_box(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut out = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        out.extend_from_slice(kind);
        out.extend_from_slice(body);
        out
    }

    /// A track fragment as Media Foundation writes it: tfhd with a base data offset, trun with every per-sample field.
    fn traf(track: u32, samples: &[(u32, u32, u32, i32)]) -> Vec<u8> {
        let mut tfhd = 1u32.to_be_bytes().to_vec();
        tfhd.extend_from_slice(&track.to_be_bytes());
        tfhd.extend_from_slice(&1950u64.to_be_bytes());
        let mut trun = (0x0100_0f01u32).to_be_bytes().to_vec();
        trun.extend_from_slice(&(samples.len() as u32).to_be_bytes());
        trun.extend_from_slice(&0u32.to_be_bytes());
        for &(duration, size, flags, offset) in samples {
            for v in [duration, size, flags, offset as u32] {
                trun.extend_from_slice(&v.to_be_bytes());
            }
        }
        mp4_box(b"traf", &[mp4_box(b"tfhd", &tfhd), mp4_box(b"trun", &trun)].concat())
    }

    fn video(n: usize, key_at: usize) -> Vec<(u32, u32, u32, i32)> {
        (0..n).map(|i| (800 + 37 * (i as u32 % 5), 1000 + i as u32, if i == key_at { 0x0200_0000 } else { 0x0101_0000 }, 0)).collect()
    }

    fn audio(n: usize) -> Vec<(u32, u32, u32, i32)> {
        (0..n).map(|_| (1024, 300, 0x0200_0000, 0)).collect()
    }

    fn file(fragments: &[Vec<Vec<(u32, u32, u32, i32)>>]) -> Vec<u8> {
        let mut trex = Vec::new();
        for track in [1u32, 2] {
            let mut body = vec![0u8; 4];
            body.extend_from_slice(&track.to_be_bytes());
            body.extend_from_slice(&1u32.to_be_bytes());
            body.extend_from_slice(&0u32.to_be_bytes());
            body.extend_from_slice(&0u32.to_be_bytes());
            body.extend_from_slice(&0u32.to_be_bytes());
            trex.extend(mp4_box(b"trex", &body));
        }
        let mut out = mp4_box(b"ftyp", b"iso6\0\0\0\x01");
        out.extend(mp4_box(b"moov", &mp4_box(b"mvex", &trex)));
        for (i, tracks) in fragments.iter().enumerate() {
            let mut body = mp4_box(b"mfhd", &[0, 0, 0, 0, 0, 0, 0, i as u8 + 1]);
            for (t, samples) in tracks.iter().enumerate() {
                body.extend(traf(t as u32 + 1, samples));
            }
            out.extend(mp4_box(b"moof", &body));
            out.extend(mp4_box(b"mdat", &vec![i as u8 ^ 0x5a; 64]));
        }
        out
    }

    /// Every traf's (track, tfdt, samples as (duration, size, flags)) in file order.
    fn read_back(buf: &[u8]) -> Vec<(u32, Option<u64>, Vec<(u32, u32, u32)>)> {
        let mut out = Vec::new();
        for (kind, moof, size) in children(buf, 0, buf.len()) {
            if &kind != b"moof" {
                continue;
            }
            for (kind, traf, size) in children(buf, moof + 8, moof + size) {
                if &kind != b"traf" {
                    continue;
                }
                let kids = children(buf, traf + 8, traf + size);
                let track = kids.iter().find(|k| &k.0 == b"tfhd").map(|k| be32(buf, k.1 + 12)).unwrap();
                let tfdt = kids.iter().find(|k| &k.0 == b"tfdt").map(|k| {
                    if buf[k.1 + 8] == 1 { u64::from_be_bytes(buf[k.1 + 12..k.1 + 20].try_into().unwrap()) } else { be32(buf, k.1 + 12) as u64 }
                });
                let trun = kids.iter().find(|k| &k.0 == b"trun").map(|k| Trun::parse(buf, k.1, k.2).unwrap()).unwrap();
                let samples = (0..trun.count)
                    .map(|i| (be32(buf, trun.field(i, 0x100)), be32(buf, trun.field(i, 0x200)), be32(buf, trun.field(i, 0x400))))
                    .collect();
                out.push((track, tfdt, samples));
            }
        }
        out
    }

    fn run(bytes: &[u8]) -> (Vec<u8>, FragmentTimes) {
        let dir = std::env::temp_dir().join(format!("orbiters-fmp4-{}-{:?}", std::process::id(), std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("clip.mp4");
        std::fs::write(&path, bytes).unwrap();
        let stats = add_fragment_start_times(&path).unwrap();
        let out = std::fs::read(&path).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        (out, stats)
    }

    #[test]
    fn every_fragment_gets_its_start_time_and_no_media_byte_moves() {
        // Key frames inside fragments, as a variable frame rate recording has them.
        let fragments = vec![vec![video(22, 0), audio(15)], vec![video(23, 9), audio(16)], vec![video(5, 3), audio(4)], vec![video(30, 30), audio(15)]];
        let before = file(&fragments);
        let (after, stats) = run(&before);
        assert_eq!(stats, FragmentTimes { written: 8, present: 0, skipped: 0 });
        assert_eq!(after.len(), before.len());
        let (old, new) = (children(&before, 0, before.len()), children(&after, 0, after.len()));
        assert_eq!(old.iter().map(|b| (b.0, b.1, b.2)).collect::<Vec<_>>(), new.iter().map(|b| (b.0, b.1, b.2)).collect::<Vec<_>>(), "every top-level box keeps its place");
        for (o, n) in old.iter().zip(&new) {
            if &o.0 == b"mdat" {
                assert_eq!(before[o.1..o.1 + o.2], after[n.1..n.1 + n.2]);
            }
        }
        let (mut video_time, mut audio_time) = (0u64, 0u64);
        let read = read_back(&after);
        for (i, (track, tfdt, samples)) in read.iter().enumerate() {
            let want: Vec<(u32, u32, u32)> = fragments[i / 2][i % 2].iter().map(|s| (s.0, s.1, s.2)).collect();
            assert_eq!(samples, &want, "fragment {i} keeps every sample's duration, size and flags");
            let clock = if *track == 1 { &mut video_time } else { &mut audio_time };
            assert_eq!(*tfdt, Some(*clock), "fragment {i} starts where the earlier ones end");
            *clock += want.iter().map(|s| s.0 as u64).sum::<u64>();
        }
        let (again, stats) = run(&after);
        assert_eq!(stats, FragmentTimes { written: 0, present: 8, skipped: 0 });
        assert_eq!(again, after, "a second pass changes nothing");
    }

    #[test]
    fn fragments_without_room_are_left_and_still_counted() {
        // Three samples have no room for a tfdt, and a reordered frame's offset must stay: both kept as written, and
        // the next fragment's start still counts their samples.
        let mut reordered = video(10, 0);
        reordered[4].3 = 1600;
        let fragments = vec![vec![video(3, 0), audio(15)], vec![reordered.clone(), audio(15)], vec![video(10, 0), audio(15)]];
        let before = file(&fragments);
        let (after, stats) = run(&before);
        assert_eq!(stats, FragmentTimes { written: 4, present: 0, skipped: 2 });
        let read = read_back(&after);
        assert_eq!(read[0].1, None);
        assert_eq!(read[2].1, None);
        let tiny: u64 = fragments[0][0].iter().map(|s| s.0 as u64).sum();
        let reordered_total: u64 = reordered.iter().map(|s| s.0 as u64).sum();
        assert_eq!(read[4].1, Some(tiny + reordered_total));
        assert_eq!(read[5].1, Some(2 * 15 * 1024));
        assert_eq!(after.len(), before.len());
    }

    #[test]
    fn a_file_cut_short_mid_fragment_is_timed_up_to_the_cut() {
        let fragments = vec![vec![video(22, 0), audio(15)], vec![video(22, 7), audio(15)]];
        let mut bytes = file(&fragments);
        bytes.truncate(bytes.len() - 40);
        let (after, stats) = run(&bytes);
        assert_eq!(stats.written, 4);
        assert_eq!(after.len(), bytes.len());
    }

    #[test]
    fn a_file_that_is_not_fragmented_is_untouched() {
        let bytes = [mp4_box(b"ftyp", b"isom\0\0\0\x01"), mp4_box(b"moov", &[0; 32]), mp4_box(b"mdat", &[7; 100])].concat();
        let (after, stats) = run(&bytes);
        assert_eq!(stats, FragmentTimes::default());
        assert_eq!(after, bytes);
    }

    /// The tfhd base data offsets made absolute (each points at its fragment's media) and a random access index, as a real
    /// recording has them.
    fn with_real_offsets(mut buf: Vec<u8>) -> Vec<u8> {
        let tops = children(&buf, 0, buf.len());
        let mut moofs = Vec::new();
        for (i, &(kind, at, size)) in tops.iter().enumerate() {
            if &kind != b"moof" {
                continue;
            }
            moofs.push(at as u64);
            let data = (tops[i + 1].1 + 8) as u64;
            for (kind, traf, traf_size) in children(&buf.clone(), at + 8, at + size) {
                if &kind == b"traf" {
                    let tfhd = traf + 8;
                    let _ = traf_size;
                    buf[tfhd + 16..tfhd + 24].copy_from_slice(&data.to_be_bytes());
                }
            }
        }
        let mut tfra = vec![1, 0, 0, 0];
        tfra.extend_from_slice(&1u32.to_be_bytes());
        tfra.extend_from_slice(&0u32.to_be_bytes());
        tfra.extend_from_slice(&(moofs.len() as u32).to_be_bytes());
        for m in &moofs {
            tfra.extend_from_slice(&0u64.to_be_bytes());
            tfra.extend_from_slice(&m.to_be_bytes());
            tfra.extend_from_slice(&[1, 1, 1]);
        }
        let tfra = mp4_box(b"tfra", &tfra);
        let mfra_len = (8 + tfra.len() + 16) as u32;
        let mut mfro = vec![0u8; 4];
        mfro.extend_from_slice(&mfra_len.to_be_bytes());
        buf.extend(mp4_box(b"mfra", &[tfra, mp4_box(b"mfro", &mfro)].concat()));
        buf
    }

    /// REC-12: fragments with no room for a start time (three samples, as a Source-rate hold writes them; a reordered frame)
    /// used to be left without one, and the save said nothing. The file is written again with room: every fragment gets
    /// its start time, every media offset and the random access index still point at the same bytes, and a second pass
    /// changes nothing.
    #[test]
    fn fragments_without_room_get_their_start_time_by_writing_the_file_again() {
        let mut reordered = video(10, 0);
        reordered[4].3 = 1600;
        let fragments = vec![vec![video(3, 0), audio(15)], vec![reordered.clone(), audio(15)], vec![video(2, 0), audio(3)], vec![video(10, 0), audio(15)]];
        let before = with_real_offsets(file(&fragments));
        let dir = std::env::temp_dir().join(format!("orbiters-fmp4-insert-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("clip.mp4");
        std::fs::write(&path, &before).unwrap();
        let timing = time_every_fragment(&path).unwrap();
        assert_eq!(timing.left, 0, "{timing:?}");
        assert!(timing.inserted >= 4, "{timing:?}");
        let after = std::fs::read(&path).unwrap();
        let read = read_back(&after);
        assert!(read.iter().all(|t| t.1.is_some()), "every fragment has its start time");
        let (mut video_time, mut audio_time) = (0u64, 0u64);
        for (i, (track, tfdt, samples)) in read.iter().enumerate() {
            let clock = if *track == 1 { &mut video_time } else { &mut audio_time };
            assert_eq!(*tfdt, Some(*clock), "fragment {i}");
            *clock += samples.iter().map(|s| s.0 as u64).sum::<u64>();
            assert_eq!(samples, &read_back(&before)[i].2, "fragment {i} keeps its samples");
        }
        // Each traf's base data offset points at its own fragment's media, as before.
        let tops = children(&after, 0, after.len());
        let mut moofs = Vec::new();
        let mut fragment = 0u8;
        for (i, &(kind, at, size)) in tops.iter().enumerate() {
            if &kind != b"moof" {
                continue;
            }
            moofs.push(at as u64);
            assert_eq!(&tops[i + 1].0, b"mdat");
            for (kind, traf, _) in children(&after, at + 8, at + size) {
                if &kind == b"traf" {
                    let base = u64::from_be_bytes(after[traf + 24..traf + 32].try_into().unwrap()) as usize;
                    assert_eq!(base, tops[i + 1].1 + 8);
                    assert_eq!(after[base], fragment ^ 0x5a);
                }
            }
            fragment += 1;
        }
        let (_, mfra, mfra_size) = *tops.iter().find(|t| &t.0 == b"mfra").unwrap();
        let (_, tfra, _) = children(&after, mfra + 8, mfra + mfra_size)[0];
        for (i, m) in moofs.iter().enumerate() {
            let field = tfra + 24 + i * 19 + 8;
            assert_eq!(u64::from_be_bytes(after[field..field + 8].try_into().unwrap()), *m, "the index points at fragment {i}");
        }
        assert_eq!(time_every_fragment(&path).unwrap(), Timing { in_place: FragmentTimes { written: 0, present: 8, skipped: 0 }, inserted: 0, left: 0 });
        assert!(!path.with_extension("mp4.timing").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Media Foundation's reader left out the end of a recording with a moof across its last 256 KiB mark: such a file ends with an empty
    /// box and its index, nothing else in it moves, and it is done once. One with the mark in its media is left as it is.
    #[test]
    fn a_fragment_across_the_last_block_is_kept_readable() {
        let dir = std::env::temp_dir().join(format!("orbiters-fmp4-end-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("clip.mp4");
        let start = file(&[vec![video(10, 0), audio(15)]]);
        let fragment = file(&[vec![video(10, 5), audio(15)]])[children(&start, 0, start.len())[2].1..].to_vec();
        for across in [true, false] {
            // An empty box up to 100 bytes before the mark, or to after it.
            let mut bytes = start.clone();
            let to = BLOCK as usize * 2 - if across { 100 } else { 4000 };
            let room = to - bytes.len();
            bytes.extend(mp4_box(b"free", &vec![0; room - 8]));
            bytes.extend(&fragment);
            let bytes = with_real_offsets(bytes);
            std::fs::write(&path, &bytes).unwrap();
            add_fragment_start_times(&path).unwrap();
            let timed = std::fs::read(&path).unwrap();
            assert_eq!(keep_the_end_readable(&path).unwrap(), across);
            let after = std::fs::read(&path).unwrap();
            if !across {
                assert!(after == timed);
                continue;
            }
            let index = children(&timed, 0, timed.len()).last().unwrap().1;
            assert!(after[..index] == timed[..index] && after.ends_with(&timed[index..]) && after.len() == timed.len() + BLOCK as usize);
            let kinds = |b: &[u8]| children(b, 0, b.len()).iter().map(|c| c.0).collect::<Vec<_>>();
            assert_eq!(kinds(&after), [kinds(&timed[..index]), vec![*b"free", *b"mfra"]].concat());
            // The whole way does it too, and once.
            std::fs::write(&path, &bytes).unwrap();
            for _ in 0..2 {
                time_every_fragment(&path).unwrap();
                assert!(std::fs::read(&path).unwrap() == after);
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// REC-12: a file with a box the rewrite does not know how to move (a segment index) is kept exactly as it was, and
    /// says how many fragments are still without a start time.
    #[test]
    fn a_file_that_cannot_be_written_again_is_kept_and_says_so() {
        let mut bytes = file(&[vec![video(3, 0), audio(15)], vec![video(10, 0), audio(15)]]);
        bytes.extend(mp4_box(b"sidx", &[0u8; 24]));
        let dir = std::env::temp_dir().join(format!("orbiters-fmp4-keep-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("clip.mp4");
        std::fs::write(&path, &bytes).unwrap();
        let in_place = add_fragment_start_times(&path).unwrap();
        let after_in_place = std::fs::read(&path).unwrap();
        std::fs::write(&path, &bytes).unwrap();
        let timing = time_every_fragment(&path).unwrap();
        assert_eq!(timing, Timing { in_place, inserted: 0, left: in_place.skipped });
        assert!(timing.left > 0);
        assert_eq!(std::fs::read(&path).unwrap(), after_in_place, "only what fitted in place was written");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
