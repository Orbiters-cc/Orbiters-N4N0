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
                    file.seek(SeekFrom::Start(at))?;
                    file.write_all(&moof)?;
                }
            }
            _ => {}
        }
        at += size;
    }
    if stats.written > 0 {
        file.sync_all()?;
    }
    Ok(stats)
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
}
