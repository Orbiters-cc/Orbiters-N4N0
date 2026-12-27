//! Pure-Rust ISO 14496-12 MP4 `edts`/`elst` edit-list + `faststart` (`moov` before `mdat`) rewriter.
//!
//! Enables instant, lossless, frame-accurate MP4 trimming without re-encoding video:
//! - Compressed H.264 packets are copied from the preceding keyframe `kf_ts <= start_s` through `end_s`.
//! - Each track gets a standard `edts`/`elst` edit list specifying the exact `media_time` preroll offset
//!   and `segment_duration` trimmed length, matching how Windows Photos / QuickTime / FFmpeg trim MP4s.
//! - `moov` is placed directly after `ftyp` (before `mdat`) with all `stco`/`co64` chunk offsets updated,
//!   so playback and seeking start instantaneously in Orbiters, Windows Media Player, Discord, and editors.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

/// Per-track edit-list offsets (in 100 ns Media Foundation units) applied when finalizing a stream-copied trim.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TrackEdits {
    /// Final presentation duration of the trimmed clip in 100 ns units.
    pub duration_100ns: i64,
    /// Video preroll offset (`video_cut_start - video_kf_ts`) in 100 ns units (`>= 0`).
    pub video_offset_100ns: i64,
    /// Audio preroll offset (`video_cut_start - audio_first_ts`) in 100 ns units (`>= 0`).
    pub audio_offset_100ns: i64,
    /// Whether to write `edts`/`elst` edit lists (false for pure faststart-only remuxes like `index_recording`).
    pub write_elst: bool,
    /// The pictures were all made by an encoder here: their colours are said where it left them out ([`crate::sps::with_hd_colours`]). Never
    /// for a video of somebody else, whose colours are not known.
    pub ours: bool,
}

impl TrackEdits {
    /// A finished recording or a clip encoded anew: nothing cut.
    pub const OURS: Self = Self { duration_100ns: 0, video_offset_100ns: 0, audio_offset_100ns: 0, write_elst: false, ours: true };
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct TopBox {
    pub(crate) kind: [u8; 4],
    pub(crate) offset: u64,
    pub(crate) size: u64,
}

pub(crate) fn read_top_boxes(file: &mut File, len: u64) -> io::Result<Vec<TopBox>> {
    let mut boxes = Vec::new();
    let mut at = 0u64;
    while at + 8 <= len {
        file.seek(SeekFrom::Start(at))?;
        let mut head = [0u8; 16];
        file.read_exact(&mut head[..8])?;
        let mut size = u32::from_be_bytes(head[..4].try_into().unwrap()) as u64;
        let kind = [head[4], head[5], head[6], head[7]];
        if size == 1 {
            if at + 16 > len {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "truncated 64-bit mp4 box")); // i18n: not shown
            }
            file.read_exact(&mut head[8..16])?;
            size = u64::from_be_bytes(head[8..16].try_into().unwrap());
        } else if size == 0 {
            size = len - at;
        }
        if size < 8 || at + size > len {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "invalid mp4 box size")); // i18n: not shown
        }
        boxes.push(TopBox { kind, offset: at, size });
        at += size;
    }
    Ok(boxes)
}

/// Parses child boxes inside `buf[start..end]`, returning `(kind, box_start, box_size, header_size)`.
pub(crate) fn child_boxes(buf: &[u8], start: usize, end: usize) -> io::Result<Vec<([u8; 4], usize, usize, usize)>> {
    let mut out = Vec::new();
    let mut at = start;
    while at + 8 <= end {
        let raw_size = u32::from_be_bytes(buf[at..at + 4].try_into().unwrap()) as u64;
        let kind = [buf[at + 4], buf[at + 5], buf[at + 6], buf[at + 7]];
        let (size, hdr) = if raw_size == 1 {
            if at + 16 > end {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "truncated child box")); // i18n: not shown
            }
            (u64::from_be_bytes(buf[at + 8..at + 16].try_into().unwrap()) as usize, 16usize)
        } else if raw_size == 0 {
            (end - at, 8usize)
        } else {
            (raw_size as usize, 8usize)
        };
        if size < hdr || at + size > end {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "invalid child box bounds")); // i18n: not shown
        }
        out.push((kind, at, size, hdr));
        at += size;
    }
    Ok(out)
}

pub(crate) fn read_box_bytes(file: &mut File, b: TopBox) -> io::Result<Vec<u8>> {
    let mut buf = vec![0u8; b.size as usize];
    file.seek(SeekFrom::Start(b.offset))?;
    file.read_exact(&mut buf)?;
    Ok(buf)
}

fn scale_100ns(val_100ns: i64, timescale: u32) -> u64 {
    let v = val_100ns.max(0) as u128;
    let ts = timescale as u128;
    ((v * ts + 5_000_000) / 10_000_000) as u64
}

pub(crate) fn make_edts_box(segment_duration: u64, media_time: u64) -> Vec<u8> {
    let mut elst = Vec::with_capacity(36);
    if segment_duration <= u32::MAX as u64 && media_time <= i32::MAX as u64 {
        // Version 0 (32-bit fields): maximum compatibility across Windows, QuickTime, Discord, browsers, editors.
        elst.extend_from_slice(&28u32.to_be_bytes());
        elst.extend_from_slice(b"elst");
        elst.extend_from_slice(&0u32.to_be_bytes()); // version=0, flags=0
        elst.extend_from_slice(&1u32.to_be_bytes()); // entry_count=1
        elst.extend_from_slice(&(segment_duration as u32).to_be_bytes());
        elst.extend_from_slice(&(media_time as i32).to_be_bytes());
        elst.extend_from_slice(&1i16.to_be_bytes()); // media_rate_integer = 1
        elst.extend_from_slice(&0i16.to_be_bytes()); // media_rate_fraction = 0
    } else {
        // Version 1 (64-bit fields) for very long clips or high timescales.
        elst.extend_from_slice(&36u32.to_be_bytes());
        elst.extend_from_slice(b"elst");
        elst.extend_from_slice(&(1u32 << 24).to_be_bytes()); // version=1, flags=0
        elst.extend_from_slice(&1u32.to_be_bytes()); // entry_count=1
        elst.extend_from_slice(&segment_duration.to_be_bytes());
        elst.extend_from_slice(&(media_time as i64).to_be_bytes());
        elst.extend_from_slice(&1i16.to_be_bytes());
        elst.extend_from_slice(&0i16.to_be_bytes());
    }
    let mut edts = Vec::with_capacity(8 + elst.len());
    edts.extend_from_slice(&((8 + elst.len()) as u32).to_be_bytes());
    edts.extend_from_slice(b"edts");
    edts.extend_from_slice(&elst);
    edts
}

pub(crate) fn read_mvhd_timescale(mvhd: &[u8]) -> io::Result<u32> {
    if mvhd.len() < 28 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "short mvhd")); // i18n: not shown
    }
    let ver = mvhd[8];
    let ts_off = if ver == 1 { 28 } else { 20 };
    if mvhd.len() < ts_off + 4 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "short mvhd timescale")); // i18n: not shown
    }
    Ok(u32::from_be_bytes(mvhd[ts_off..ts_off + 4].try_into().unwrap()))
}

fn patch_mvhd_duration(mvhd: &mut [u8], duration: u64) -> io::Result<()> {
    if mvhd.len() < 28 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "short mvhd")); // i18n: not shown
    }
    let ver = mvhd[8];
    if ver == 1 {
        if mvhd.len() < 40 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "short mvhd v1")); // i18n: not shown
        }
        mvhd[32..40].copy_from_slice(&duration.to_be_bytes());
    } else {
        mvhd[24..28].copy_from_slice(&(duration.min(u32::MAX as u64) as u32).to_be_bytes());
    }
    Ok(())
}

fn patch_tkhd_duration(tkhd: &mut [u8], duration: u64) -> io::Result<()> {
    if tkhd.len() < 32 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "short tkhd")); // i18n: not shown
    }
    let ver = tkhd[8];
    if ver == 1 {
        if tkhd.len() < 44 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "short tkhd v1")); // i18n: not shown
        }
        tkhd[36..44].copy_from_slice(&duration.to_be_bytes());
    } else {
        tkhd[28..32].copy_from_slice(&(duration.min(u32::MAX as u64) as u32).to_be_bytes());
    }
    Ok(())
}

/// Reads `(handler_type, media_timescale)` from a `trak` box's `mdia`.
pub(crate) fn inspect_trak_mdia(trak: &[u8], hdr: usize) -> io::Result<(Option<[u8; 4]>, Option<u32>)> {
    let mut handler = None;
    let mut timescale = None;
    for (k, off, sz, h) in child_boxes(trak, hdr, trak.len())? {
        if &k == b"mdia" {
            for (mk, moff, msz, _) in child_boxes(trak, off + h, off + sz)? {
                if &mk == b"hdlr" && msz >= 20 {
                    handler = Some([trak[moff + 16], trak[moff + 17], trak[moff + 18], trak[moff + 19]]);
                } else if &mk == b"mdhd" && msz >= 28 {
                    let ver = trak[moff + 8];
                    let ts_off = moff + if ver == 1 { 28 } else { 20 };
                    if moff + msz >= ts_off + 4 {
                        timescale = Some(u32::from_be_bytes(trak[ts_off..ts_off + 4].try_into().unwrap()));
                    }
                }
            }
        }
    }
    Ok((handler, timescale))
}

fn rebuild_trak(trak: &[u8], hdr: usize, movie_dur: u64, edits: &TrackEdits) -> io::Result<Vec<u8>> {
    let (handler, media_ts) = inspect_trak_mdia(trak, hdr)?;
    let track_offset_100ns = match handler {
        Some(h) if &h == b"vide" => Some(edits.video_offset_100ns),
        Some(h) if &h == b"soun" => Some(edits.audio_offset_100ns),
        _ => None,
    };
    let children = child_boxes(trak, hdr, trak.len())?;
    let mut body = Vec::with_capacity(trak.len() + 48);
    let mut edts_written = false;
    for (k, off, sz, _) in children {
        if &k == b"edts" && edits.write_elst {
            continue;
        }
        let mut chunk = trak[off..off + sz].to_vec();
        if &k == b"tkhd" && edits.write_elst {
            patch_tkhd_duration(&mut chunk, movie_dur)?;
        }
        if &k == b"mdia" && edits.ours && handler.as_ref().is_some_and(|h| h == b"vide") {
            chunk = with_colours(&chunk, &[b"minf", b"stbl", b"stsd", b"avc1", b"avcC"]).unwrap_or(chunk);
        }
        body.extend_from_slice(&chunk);
        if &k == b"tkhd" && edits.write_elst && !edts_written {
            if let (Some(off_100ns), Some(mts)) = (track_offset_100ns, media_ts.filter(|&t| t > 0)) {
                let media_time = scale_100ns(off_100ns, mts);
                body.extend_from_slice(&make_edts_box(movie_dur, media_time));
                edts_written = true;
            }
        }
    }
    let total = 8 + body.len();
    if total > u32::MAX as usize {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "trak exceeds 4 GiB")); // i18n: not shown
    }
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(&(total as u32).to_be_bytes());
    out.extend_from_slice(b"trak");
    out.extend_from_slice(&body);
    Ok(out)
}

/// The box `whole` with the colours said in the video header `path` leads to. None where they are said already, or for what is not understood.
fn with_colours(whole: &[u8], path: &[&[u8; 4]]) -> Option<Vec<u8>> {
    let kind = whole.get(4..8)?;
    // What stands before the boxes inside: a count, and what an `avc1` says of its picture.
    let inside = 8 + match kind {
        b"stsd" => 8,
        b"avc1" => 78,
        _ => 0,
    };
    let mut out = whole.get(..inside)?.to_vec();
    if let [next, rest @ ..] = path {
        let children = child_boxes(whole, inside, whole.len()).ok()?;
        let at = children.iter().position(|(k, ..)| k == *next)?;
        for (n, (_, off, size, _)) in children.into_iter().enumerate() {
            let child = &whole[off..off + size];
            if n == at { out.extend(with_colours(child, rest)?) } else { out.extend(child) }
        }
    } else {
        // `avcC`: five bytes and how many headers follow, one here, with its length.
        let len = usize::from(u16::from_be_bytes(whole.get(14..16)?.try_into().ok()?));
        let sps = crate::sps::with_hd_colours(whole.get(16..16 + len)?).filter(|_| whole[13] & 0x1F == 1)?;
        out.extend(&whole[8..14]);
        out.extend(u16::try_from(sps.len()).ok()?.to_be_bytes());
        out.extend(sps);
        out.extend(&whole[16 + len..]);
    }
    let size = u32::try_from(out.len()).ok()?;
    out[..4].copy_from_slice(&size.to_be_bytes());
    Some(out)
}

fn rebuild_moov(moov: &[u8], edits: &TrackEdits) -> io::Result<Vec<u8>> {
    if moov.len() < 8 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "short moov")); // i18n: not shown
    }
    let hdr = if u32::from_be_bytes(moov[..4].try_into().unwrap()) == 1 { 16 } else { 8 };
    let children = child_boxes(moov, hdr, moov.len())?;
    let movie_ts = children
        .iter()
        .find(|(k, ..)| k == b"mvhd")
        .map(|&(_, off, sz, _)| read_mvhd_timescale(&moov[off..off + sz]))
        .transpose()?
        .unwrap_or(1000)
        .max(1);
    let movie_dur = scale_100ns(edits.duration_100ns, movie_ts).max(1);

    let mut body = Vec::with_capacity(moov.len() + 128);
    for (k, off, sz, chdr) in children {
        match &k {
            b"mvhd" => {
                let mut mvhd = moov[off..off + sz].to_vec();
                if edits.write_elst {
                    patch_mvhd_duration(&mut mvhd, movie_dur)?;
                }
                body.extend_from_slice(&mvhd);
            }
            b"trak" => {
                let trak = rebuild_trak(&moov[off..off + sz], chdr, movie_dur, edits)?;
                body.extend_from_slice(&trak);
            }
            _ => {
                body.extend_from_slice(&moov[off..off + sz]);
            }
        }
    }
    let total = 8 + body.len();
    if total > u32::MAX as usize {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "moov exceeds 4 GiB")); // i18n: not shown
    }
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(&(total as u32).to_be_bytes());
    out.extend_from_slice(b"moov");
    out.extend_from_slice(&body);
    Ok(out)
}

/// Recursively shifts every `stco` (32-bit) and `co64` (64-bit) chunk offset inside `moov` by `delta`.
pub(crate) fn shift_chunk_offsets(buf: &mut [u8], start: usize, end: usize, delta: i64) -> io::Result<()> {
    if delta == 0 {
        return Ok(());
    }
    let children = child_boxes(buf, start, end)?;
    for (k, off, sz, hdr) in children {
        match &k {
            b"trak" | b"mdia" | b"minf" | b"stbl" => {
                shift_chunk_offsets(buf, off + hdr, off + sz, delta)?;
            }
            b"stco" => {
                if sz < hdr + 8 {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, "short stco")); // i18n: not shown
                }
                let count = u32::from_be_bytes(buf[off + hdr + 4..off + hdr + 8].try_into().unwrap()) as usize;
                let table = off + hdr + 8;
                if table + count * 4 > off + sz {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, "truncated stco")); // i18n: not shown
                }
                for i in 0..count {
                    let p = table + i * 4;
                    let cur = u32::from_be_bytes(buf[p..p + 4].try_into().unwrap()) as i64;
                    let next = cur + delta;
                    if next < 0 || next > u32::MAX as i64 {
                        return Err(io::Error::new(io::ErrorKind::InvalidData, "stco offset overflow")); // i18n: not shown
                    }
                    buf[p..p + 4].copy_from_slice(&(next as u32).to_be_bytes());
                }
            }
            b"co64" => {
                if sz < hdr + 8 {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, "short co64")); // i18n: not shown
                }
                let count = u32::from_be_bytes(buf[off + hdr + 4..off + hdr + 8].try_into().unwrap()) as usize;
                let table = off + hdr + 8;
                if table + count * 8 > off + sz {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, "truncated co64")); // i18n: not shown
                }
                for i in 0..count {
                    let p = table + i * 8;
                    let cur = u64::from_be_bytes(buf[p..p + 8].try_into().unwrap());
                    let next = if delta >= 0 {
                        cur.checked_add(delta as u64)
                    } else {
                        cur.checked_sub(delta.unsigned_abs())
                    }
                    .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "co64 offset overflow"))?; // i18n: not shown
                    buf[p..p + 8].copy_from_slice(&next.to_be_bytes());
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// Rewrites `src` MP4 into `dst` with:
/// 1. `edts`/`elst` edit lists (when `edits.write_elst` is true) and updated `mvhd`/`tkhd` durations.
/// 2. `moov` moved immediately after `ftyp` (`faststart`), with all `stco`/`co64` chunk offsets adjusted.
///
/// Streams `mdat` in 1 MiB chunks without loading the video payload into RAM.
pub fn rewrite_faststart_with_edits(src: &Path, dst: &Path, edits: TrackEdits) -> io::Result<()> {
    rewrite_with_voice(src, dst, edits, None)
}

/// [`rewrite_faststart_with_edits`], and `voice` as a second sound track in the same pass (batch 1246).
pub(crate) fn rewrite_with_voice(src: &Path, dst: &Path, edits: TrackEdits, voice: Option<&crate::voice::Sound>) -> io::Result<()> {
    let mut input = File::open(src)?;
    let len = input.metadata()?.len();
    let boxes = read_top_boxes(&mut input, len)?;

    let ftyp = boxes.iter().copied().find(|b| &b.kind == b"ftyp");
    let moov_box = boxes
        .iter()
        .copied()
        .find(|b| &b.kind == b"moov")
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "mp4 has no moov box"))?; // i18n: not shown
    let mdat_boxes: Vec<TopBox> = boxes.iter().copied().filter(|b| &b.kind == b"mdat").collect();
    if mdat_boxes.len() != 1 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "expected single mdat box")); // i18n: not shown
    }
    let mdat_box = mdat_boxes[0];

    let ftyp_bytes = match ftyp {
        Some(b) => read_box_bytes(&mut input, b)?,
        None => Vec::new(),
    };
    let raw_moov = read_box_bytes(&mut input, moov_box)?;
    let mut new_moov = rebuild_moov(&raw_moov, &edits)?;

    let more = voice.map_or(Ok(0), |voice| crate::voice::grows(&new_moov, voice))?;
    // In the output file, `mdat` starts immediately after `ftyp` + `new_moov`.
    let new_mdat_offset = (ftyp_bytes.len() + new_moov.len() + more) as u64;
    let delta = new_mdat_offset as i64 - mdat_box.offset as i64;
    let moov_hdr = 8;
    let moov_len = new_moov.len();
    shift_chunk_offsets(&mut new_moov, moov_hdr, moov_len, delta)?;
    // Trailing boxes stay, but free/skip/vendor ones (`uuid`/`pdin`/`mfra` go, so strict uploaders like Twitter/X accept cleanly).
    let trailing: Vec<TopBox> = boxes
        .iter()
        .copied()
        .filter(|b| !matches!(&b.kind, b"ftyp" | b"moov" | b"mdat" | b"free" | b"skip" | b"wide" | b"uuid" | b"pdin" | b"mfra"))
        .collect();
    if let Some(voice) = voice {
        let end = new_mdat_offset + mdat_box.size + trailing.iter().map(|b| b.size).sum::<u64>();
        crate::voice::put(&mut new_moov, voice, end)?;
    }

    let mut out = File::create(dst)?;
    if !ftyp_bytes.is_empty() {
        out.write_all(&ftyp_bytes)?;
    }
    out.write_all(&new_moov)?;

    // Copy `mdat` payload in streaming 1 MiB chunks.
    input.seek(SeekFrom::Start(mdat_box.offset))?;
    let mut remaining = mdat_box.size;
    let mut buf = vec![0u8; 1 << 20];
    while remaining > 0 {
        let take = (remaining as usize).min(buf.len());
        input.read_exact(&mut buf[..take])?;
        out.write_all(&buf[..take])?;
        remaining -= take as u64;
    }

    for b in trailing {
        let bytes = read_box_bytes(&mut input, b)?;
        out.write_all(&bytes)?;
    }
    if let Some(voice) = voice {
        crate::voice::pour(voice, &mut out)?;
    }
    out.flush()?;
    Ok(())
}

/// Strict MP4 structural compliance report (used in tests to guarantee progressive faststart MP4s
/// compatible with Twitter/X, Discord, browsers, Windows Photos, and video editors).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mp4Compliance {
    pub has_ftyp: bool,
    pub moov_before_mdat: bool,
    pub moof_count: usize,
    pub has_mvex: bool,
    pub has_pdin_or_mfra: bool,
    pub has_video_avc1: bool,
    pub has_audio_mp4a: bool,
    pub mvhd_duration_s: f64,
    pub video_tkhd_duration_s: f64,
    pub video_mdhd_duration_s: f64,
    pub audio_tkhd_duration_s: Option<f64>,
    pub audio_mdhd_duration_s: Option<f64>,
}

impl Mp4Compliance {
    pub fn is_progressive_faststart(&self) -> bool {
        self.has_ftyp
            && self.moov_before_mdat
            && self.moof_count == 0
            && !self.has_mvex
            && !self.has_pdin_or_mfra
            && self.has_video_avc1
            && self.mvhd_duration_s > 0.0
            && self.video_tkhd_duration_s > 0.0
            && self.video_mdhd_duration_s > 0.0
    }
}

/// Inspects an MP4 file's container structure and track metadata for strict progressive MP4 compliance.
pub fn inspect_compliance(path: &Path) -> io::Result<Mp4Compliance> {
    let mut f = File::open(path)?;
    let len = f.metadata()?.len();
    let boxes = read_top_boxes(&mut f, len)?;
    let mut out = Mp4Compliance::default();
    let mut moov_idx = None;
    let mut mdat_idx = None;
    let mut moov_box = None;

    for (i, b) in boxes.iter().enumerate() {
        match &b.kind {
            b"ftyp" => out.has_ftyp = true,
            b"moov" => {
                moov_idx = Some(i);
                moov_box = Some(*b);
            }
            b"mdat" => {
                if mdat_idx.is_none() {
                    mdat_idx = Some(i);
                }
            }
            b"moof" => out.moof_count += 1,
            b"pdin" | b"mfra" => out.has_pdin_or_mfra = true,
            _ => {}
        }
    }
    out.moov_before_mdat = matches!((moov_idx, mdat_idx), (Some(m), Some(d)) if m < d);

    let Some(mb) = moov_box else {
        return Ok(out);
    };
    let moov = read_box_bytes(&mut f, mb)?;
    let hdr = if u32::from_be_bytes(moov[..4].try_into().unwrap()) == 1 { 16 } else { 8 };
    let mut movie_ts = 1000u32;
    for (k, off, sz, chdr) in child_boxes(&moov, hdr, moov.len())? {
        match &k {
            b"mvex" => out.has_mvex = true,
            b"mvhd" if sz >= chdr + 20 => {
                let ver = moov[off + chdr];
                if ver == 1 && sz >= chdr + 32 {
                    movie_ts = u32::from_be_bytes(moov[off + chdr + 20..off + chdr + 24].try_into().unwrap()).max(1);
                    let dur = u64::from_be_bytes(moov[off + chdr + 24..off + chdr + 32].try_into().unwrap());
                    out.mvhd_duration_s = dur as f64 / movie_ts as f64;
                } else {
                    movie_ts = u32::from_be_bytes(moov[off + chdr + 12..off + chdr + 16].try_into().unwrap()).max(1);
                    let dur = u32::from_be_bytes(moov[off + chdr + 16..off + chdr + 20].try_into().unwrap()) as u64;
                    out.mvhd_duration_s = dur as f64 / movie_ts as f64;
                }
            }
            b"trak" => {
                let mut tkhd_dur = 0u64;
                let mut mdhd_dur_s = 0.0f64;
                let mut handler: Option<[u8; 4]> = None;
                let mut first_codec: Option<[u8; 4]> = None;
                for (tk, toff, tsz, thdr) in child_boxes(&moov, off + chdr, off + sz)? {
                    if &tk == b"tkhd" && tsz >= thdr + 24 {
                        let ver = moov[toff + thdr];
                        tkhd_dur = if ver == 1 && tsz >= thdr + 36 {
                            u64::from_be_bytes(moov[toff + thdr + 28..toff + thdr + 36].try_into().unwrap())
                        } else {
                            u32::from_be_bytes(moov[toff + thdr + 20..toff + thdr + 24].try_into().unwrap()) as u64
                        };
                    } else if &tk == b"mdia" {
                        for (mk, moff, msz, mhdr) in child_boxes(&moov, toff + thdr, toff + tsz)? {
                            if &mk == b"hdlr" && msz >= mhdr + 12 {
                                handler = Some([moov[moff + mhdr + 8], moov[moff + mhdr + 9], moov[moff + mhdr + 10], moov[moff + mhdr + 11]]);
                            } else if &mk == b"mdhd" && msz >= mhdr + 20 {
                                let ver = moov[moff + mhdr];
                                let (mts, mdur) = if ver == 1 && msz >= mhdr + 32 {
                                    (
                                        u32::from_be_bytes(moov[moff + mhdr + 20..moff + mhdr + 24].try_into().unwrap()).max(1),
                                        u64::from_be_bytes(moov[moff + mhdr + 24..moff + mhdr + 32].try_into().unwrap()),
                                    )
                                } else {
                                    (
                                        u32::from_be_bytes(moov[moff + mhdr + 12..moff + mhdr + 16].try_into().unwrap()).max(1),
                                        u32::from_be_bytes(moov[moff + mhdr + 16..moff + mhdr + 20].try_into().unwrap()) as u64,
                                    )
                                };
                                mdhd_dur_s = mdur as f64 / mts as f64;
                            } else if &mk == b"minf" {
                                for (nk, noff, nsz, nhdr) in child_boxes(&moov, moff + mhdr, moff + msz)? {
                                    if &nk == b"stbl" {
                                        for (sk, soff, ssz, shdr) in child_boxes(&moov, noff + nhdr, noff + nsz)? {
                                            if &sk == b"stsd" && ssz >= shdr + 16 {
                                                first_codec = Some([
                                                    moov[soff + shdr + 12],
                                                    moov[soff + shdr + 13],
                                                    moov[soff + shdr + 14],
                                                    moov[soff + shdr + 15],
                                                ]);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                let tkhd_dur_s = tkhd_dur as f64 / movie_ts as f64;
                if handler.as_ref() == Some(b"vide") {
                    out.has_video_avc1 = first_codec.as_ref() == Some(b"avc1");
                    out.video_tkhd_duration_s = tkhd_dur_s;
                    out.video_mdhd_duration_s = mdhd_dur_s;
                } else if handler.as_ref() == Some(b"soun") {
                    out.has_audio_mp4a = first_codec.as_ref() == Some(b"mp4a");
                    out.audio_tkhd_duration_s = Some(tkhd_dur_s);
                    out.audio_mdhd_duration_s = Some(mdhd_dur_s);
                }
            }
            _ => {}
        }
    }
    Ok(out)
}

/// Inspects `path` to verify `moov` precedes `mdat` (faststart) and returns `true` if so.
pub fn is_faststart(path: &Path) -> io::Result<bool> {
    let mut f = File::open(path)?;
    let len = f.metadata()?.len();
    let boxes = read_top_boxes(&mut f, len)?;
    let moov = boxes.iter().position(|b| &b.kind == b"moov");
    let mdat = boxes.iter().position(|b| &b.kind == b"mdat");
    Ok(matches!((moov, mdat), (Some(m), Some(d)) if m < d))
}

/// Inspect the encoded track directly. AVAssetReader honors edit lists, so it
/// cannot tell us whether a hidden sample is still present in the file.
#[cfg(all(test, target_os = "macos"))]
pub(crate) fn stored_sample_times(path: &Path, kind: &[u8; 4]) -> (u32, Vec<u64>) {
    fn child<'a>(parent: &'a [u8], name: &[u8; 4]) -> &'a [u8] {
        let (_, start, size, header) = child_boxes(parent, 0, parent.len()).unwrap().into_iter().find(|b| &b.0 == name).unwrap();
        &parent[start + header..start + size]
    }
    let bytes = std::fs::read(path).unwrap();
    let moov = child(&bytes, b"moov");
    let (trak, scale) = child_boxes(moov, 0, moov.len()).unwrap().into_iter().find_map(|(name, start, size, hdr)| {
        if &name != b"trak" { return None; }
        let trak = &moov[start..start + size];
        let (handler, timescale) = inspect_trak_mdia(trak, hdr).unwrap();
        (handler.as_ref() == Some(kind)).then(|| (&trak[hdr..], timescale.unwrap()))
    }).unwrap();
    let table = child(child(child(trak, b"mdia"), b"minf"), b"stbl");
    // The test writer turns off B-frames. Decode and presentation times coincide.
    assert!(!child_boxes(table, 0, table.len()).unwrap().iter().any(|b| &b.0 == b"ctts"));
    let word = |v: &[u8]| u32::from_be_bytes(v[..4].try_into().unwrap());
    let count = word(&child(table, b"stsz")[8..]);
    let runs = child(table, b"stts");
    assert_eq!(runs.len(), 8 + word(&runs[4..]) as usize * 8);
    let mut times = Vec::new();
    let mut at = 0;
    for run in runs[8..].chunks_exact(8) {
        for _ in 0..word(run) {
            times.push(at);
            at += u64::from(word(&run[4..]));
        }
    }
    assert_eq!(times.len(), count as usize);
    (scale, times)
}
