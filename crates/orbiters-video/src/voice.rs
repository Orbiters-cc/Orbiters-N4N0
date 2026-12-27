//! The second sound track of a video, the microphone (batch 1246), as the bytes of the file. Windows' own MP4 writer takes one sound track
//! only, so there the microphone is recorded beside the video ([`adts`]) and put into it once it is saved; and on every system an edited copy
//! is made with the first track, then given its part of the second ([`carry`]): its AAC packets are copied, never encoded again.
//!
//! The first track is the one a player uses: the second is marked as not on by itself, and both as each other's alternative.

use crate::mp4_edit::{child_boxes, inspect_trak_mdia, make_edts_box, read_box_bytes, read_mvhd_timescale, read_top_boxes, shift_chunk_offsets};
use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// Samples in one AAC packet.
const PACKET: u64 = 1024;
/// Packets written one after the other as one chunk: about a second.
const CHUNK: usize = 48;
/// The track's name in the file.
const NAME: &[u8] = b"Microphone\0"; // i18n: not shown

fn bad(why: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why) // i18n: not shown
}

fn word(bytes: &[u8], at: usize) -> io::Result<u32> {
    bytes.get(at..at + 4).map(|b| u32::from_be_bytes(b.try_into().unwrap())).ok_or_else(|| bad("short mp4 table")) // i18n: not shown
}

/// The packets of one sound track, still in the file they are read from.
#[derive(Debug)]
pub(crate) struct Sound {
    file: PathBuf,
    /// Its `stsd` box, whole: what a decoder has to know.
    stsd: Vec<u8>,
    rate: u32,
    /// Where each packet is, and how long.
    packets: Vec<(u64, u32)>,
    /// Where in the packets the sound starts, in samples; under nothing: it starts that much later than the picture.
    begins: i64,
    /// How long it is from the picture's start, what it comes later included, in samples; none: to its end.
    length: Option<u64>,
}

/// The bodies of `buf`'s children named `name`.
fn inside<'a>(buf: &'a [u8], name: &[u8; 4]) -> io::Result<Vec<&'a [u8]>> {
    Ok(child_boxes(buf, 0, buf.len())?.into_iter().filter(|b| &b.0 == name).map(|(_, at, size, head)| &buf[at + head..at + size]).collect())
}

fn child<'a>(buf: &'a [u8], name: &[u8; 4]) -> io::Result<&'a [u8]> {
    inside(buf, name)?.first().copied().ok_or_else(|| bad("missing mp4 box")) // i18n: not shown
}

/// The `moov` of a whole MP4; none for one still in fragments.
fn movie(path: &Path) -> io::Result<Option<Vec<u8>>> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    let boxes = read_top_boxes(&mut file, len)?;
    if boxes.iter().any(|b| &b.kind == b"moof") {
        return Ok(None);
    }
    boxes.iter().find(|b| &b.kind == b"moov").map(|b| read_box_bytes(&mut file, *b)).transpose()
}

/// Where the sound tracks of `moov` are in it, whole boxes: `(start, size, head)`.
fn sound_tracks(moov: &[u8]) -> io::Result<Vec<(usize, usize, usize)>> {
    let mut out = Vec::new();
    for (name, at, size, head) in child_boxes(moov, 8, moov.len())? {
        if &name == b"trak" && inspect_trak_mdia(&moov[at..at + size], head)?.0.as_ref() == Some(b"soun") {
            out.push((at, size, head));
        }
    }
    Ok(out)
}

/// How many sound tracks the whole MP4 at `path` has.
pub fn tracks(path: &Path) -> io::Result<usize> {
    movie(path)?.map_or(Ok(0), |moov| Ok(sound_tracks(&moov)?.len()))
}

/// The second sound track of the MP4 at `path`; none when it has one or none, or is still in fragments.
pub(crate) fn second(path: &Path) -> io::Result<Option<Sound>> {
    let Some(moov) = movie(path)? else { return Ok(None) };
    let Some(&(at, size, head)) = sound_tracks(&moov)?.get(1) else { return Ok(None) };
    let movie_rate = read_mvhd_timescale(&moov[child_boxes(&moov, 8, moov.len())?.iter().find(|b| &b.0 == b"mvhd").map(|b| b.1..b.1 + b.2).ok_or_else(|| bad("no mvhd"))?])?; // i18n: not shown
    let rate = inspect_trak_mdia(&moov[at..at + size], head)?.1.filter(|r| *r > 0).ok_or_else(|| bad("no timescale"))?; // i18n: not shown
    let trak = &moov[at + head..at + size];
    let table = child(child(child(trak, b"mdia")?, b"minf")?, b"stbl")?;
    let stsd = child(table, b"stsd")?;
    if stsd.get(12..16) != Some(b"mp4a") {
        return Err(bad("the second sound is not AAC")); // i18n: not shown
    }
    // Every packet is as long as the others (the last may say less).
    let times = child(table, b"stts")?;
    let runs = word(times, 4)? as usize;
    for i in 0..runs {
        let (count, each) = (word(times, 8 + i * 8)?, word(times, 12 + i * 8)?);
        if u64::from(each) != PACKET && !(i + 1 == runs && count == 1) {
            return Err(bad("uneven AAC packets")); // i18n: not shown
        }
    }
    let sizes = child(table, b"stsz")?;
    let (all, count) = (word(sizes, 4)?, word(sizes, 8)? as usize);
    let sizes = (0..count).map(|i| if all > 0 { Ok(all) } else { word(sizes, 12 + i * 4) }).collect::<io::Result<Vec<u32>>>()?;
    let chunks: Vec<u64> = match inside(table, b"co64")?.first() {
        Some(wide) => (0..word(wide, 4)? as usize).map(|i| Ok(u64::from(word(wide, 8 + i * 8)?) << 32 | u64::from(word(wide, 12 + i * 8)?))).collect::<io::Result<_>>()?,
        None => {
            let narrow = child(table, b"stco")?;
            (0..word(narrow, 4)? as usize).map(|i| word(narrow, 8 + i * 4).map(u64::from)).collect::<io::Result<_>>()?
        }
    };
    let runs = child(table, b"stsc")?;
    let runs = (0..word(runs, 4)? as usize).map(|i| Ok((word(runs, 8 + i * 12)? as usize, word(runs, 12 + i * 12)? as usize))).collect::<io::Result<Vec<_>>>()?;
    let mut packets = Vec::with_capacity(count);
    for (i, chunk) in chunks.iter().enumerate() {
        let here = runs.iter().rev().find(|(first, _)| *first <= i + 1).map_or(0, |r| r.1);
        let mut at = *chunk;
        for size in sizes.iter().skip(packets.len()).take(here).copied().collect::<Vec<_>>() {
            packets.push((at, size));
            at += u64::from(size);
        }
    }
    if packets.len() != count {
        return Err(bad("unread AAC packets")); // i18n: not shown
    }
    let (mut begins, mut length) = (0, None);
    if let Some(edits) = inside(trak, b"edts")?.first() {
        let list = child(edits, b"elst")?;
        let wide = list.first() == Some(&1);
        let mut heard = false;
        for i in 0..word(list, 4)? as usize {
            let at = 8 + i * if wide { 20 } else { 12 };
            let (long, from) = if wide {
                (u64::from(word(list, at)?) << 32 | u64::from(word(list, at + 4)?), (u64::from(word(list, at + 8)?) << 32 | u64::from(word(list, at + 12)?)) as i64)
            } else {
                (u64::from(word(list, at)?), i64::from(word(list, at + 4)? as i32))
            };
            let long = (u128::from(long) * u128::from(rate) / u128::from(movie_rate.max(1))) as u64;
            match from {
                _ if heard => return Err(bad("the second sound is in pieces")), // i18n: not shown
                // An empty edit: it starts later.
                -1 => begins -= long as i64,
                from => (begins, length, heard) = (begins + from, (long > 0).then_some(long + begins.unsigned_abs()), true),
            }
        }
    }
    Ok(Some(Sound { file: path.into(), stsd: whole(b"stsd", stsd), rate, packets, begins, length }))
}

/// The sound of an AAC file as an encoder streams it (ADTS): each packet says its own length, so one cut short by an interruption is whole up
/// to its last packet.
pub(crate) fn adts(path: &Path) -> io::Result<Sound> {
    const RATES: [u32; 13] = [96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025, 8_000, 7_350];
    let len = std::fs::metadata(path)?.len();
    let mut file = BufReader::new(File::open(path)?);
    let (mut at, mut packets, mut kind) = (0u64, Vec::new(), None);
    let mut head = [0u8; 7];
    while at + 7 <= len {
        file.read_exact(&mut head)?;
        if head[0] != 0xff || head[1] & 0xf6 != 0xf0 {
            break;
        }
        let long = u64::from(head[3] & 3) << 11 | u64::from(head[4]) << 3 | u64::from(head[5] >> 5);
        let lead = if head[1] & 1 == 1 { 7 } else { 9 };
        if long <= lead || at + long > len {
            break;
        }
        kind.get_or_insert((u16::from(head[2] >> 6) + 1, head[2] >> 2 & 15, u16::from(head[2] & 1) << 2 | u16::from(head[3] >> 6)));
        packets.push((at + lead, (long - lead) as u32));
        file.seek_relative(long as i64 - 7)?;
        at += long;
    }
    let (object, rate_index, channels) = kind.ok_or_else(|| bad("no AAC packets"))?; // i18n: not shown
    let rate = *RATES.get(rate_index as usize).ok_or_else(|| bad("no AAC rate"))?; // i18n: not shown
    let config = object << 11 | u16::from(rate_index) << 7 | channels << 3;
    // MPEG-4 part 1's descriptors: the elementary stream, its decoder (AAC, sound), what it needs, the sync layer.
    let mut esds = vec![0, 0, 0, 0, 3, 25, 0, 0, 0, 4, 17, 0x40, 0x15, 0, 0, 0];
    esds.extend(192_000u32.to_be_bytes());
    esds.extend(192_000u32.to_be_bytes());
    esds.extend([5, 2]);
    esds.extend(config.to_be_bytes());
    esds.extend([6, 1, 2]);
    let mut entry = vec![0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0];
    entry.extend(channels.to_be_bytes());
    entry.extend([0, 16, 0, 0, 0, 0]);
    entry.extend((rate << 16).to_be_bytes());
    entry.extend(whole(b"esds", &esds));
    let mut stsd = vec![0, 0, 0, 0, 0, 0, 0, 1];
    stsd.extend(whole(b"mp4a", &entry));
    Ok(Sound { file: path.into(), stsd: whole(b"stsd", &stsd), rate, packets, begins: 0, length: None })
}

fn whole(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = ((body.len() + 8) as u32).to_be_bytes().to_vec();
    out.extend(name);
    out.extend(body);
    out
}

/// Says that each of `count` packets needs the one before it. Without that, macOS takes the sound for one from before edit lists were used
/// for it, and leaves out another 2112 samples at its start.
fn rolls(count: u32) -> Vec<u8> {
    let mut group = words(&[0x0100_0000]);
    group.extend(b"roll");
    group.extend(words(&[2, 1]));
    group.extend((-1i16).to_be_bytes());
    let mut all = words(&[0]);
    all.extend(b"roll");
    all.extend(words(&[1, count, 1]));
    [whole(b"sgpd", &group), whole(b"sbgp", &all)].concat()
}

fn words(of: &[u32]) -> Vec<u8> {
    of.iter().flat_map(|w| w.to_be_bytes()).collect()
}

impl Sound {
    /// From `start` to `end`, seconds of the video: only the packets heard in it are kept.
    pub(crate) fn between(mut self, start: f64, end: f64) -> Self {
        let from = self.begins + (start * f64::from(self.rate)).round() as i64;
        let mut length = ((end - start).max(0.0) * f64::from(self.rate)).round() as u64;
        if let Some(whole) = self.length {
            length = length.min(whole.saturating_sub((from - self.begins).max(0) as u64));
        }
        // A packet is only right after the one before it: that one goes along, unheard.
        let first = (from.max(0) as u64 / PACKET).saturating_sub(1) as usize;
        let last = ((from + length as i64).max(0) as u64).div_ceil(PACKET) as usize;
        self.packets.truncate(last);
        self.packets.drain(..first.min(self.packets.len()));
        (self.begins, self.length) = (from - (first as u64 * PACKET) as i64, Some(length));
        self
    }

    fn samples(&self) -> u64 {
        self.packets.len() as u64 * PACKET
    }

    /// Its `trak`, its packets from `at` on in the file.
    fn track(&self, id: u32, movie_rate: u32, at: u64) -> io::Result<Vec<u8>> {
        let there = self.samples().saturating_sub(self.begins.max(0) as u64);
        let heard = self.length.map_or(there, |l| l.saturating_sub(self.begins.min(0).unsigned_abs()).min(there));
        let in_movie = |samples: u64| (u128::from(samples) * u128::from(movie_rate) / u128::from(self.rate)) as u64;
        let late = in_movie(self.begins.min(0).unsigned_abs());
        let narrow = |v: u64| u32::try_from(v).map_err(|_| bad("the sound is too long")); // i18n: not shown
        // In the movie, and not on by itself.
        let mut tkhd = words(&[2, 0, 0, id, 0, narrow(late + in_movie(heard))?, 0, 0, 1, 0x0100_0000]);
        tkhd.extend(words(&[0x1_0000, 0, 0, 0, 0x1_0000, 0, 0, 0, 0x4000_0000, 0, 0]));
        let mut edits = make_edts_box(in_movie(heard), self.begins.max(0) as u64);
        if late > 0 {
            let mut list = words(&[0, 2, narrow(late)?, u32::MAX, 0x1_0000]);
            list.extend(words(&[narrow(in_movie(heard))?, 0, 0x1_0000]));
            edits = whole(b"edts", &whole(b"elst", &list));
        }
        let mut mdhd = words(&[0, 0, 0, self.rate, narrow(self.samples())?]);
        mdhd.extend([0x55, 0xc4, 0, 0]);
        let mut hdlr = words(&[0, 0]);
        hdlr.extend(b"soun");
        hdlr.extend([0; 12]);
        hdlr.extend(NAME);
        let mut dref = words(&[0, 1]);
        dref.extend(whole(b"url ", &words(&[1])));
        let count = self.packets.len();
        let mut stsz = words(&[0, 0, count as u32]);
        stsz.extend(self.packets.iter().flat_map(|p| p.1.to_be_bytes()));
        let (full, rest) = (count / CHUNK, count % CHUNK);
        let mut runs = Vec::new();
        if full > 0 {
            runs.push([1, CHUNK as u32, 1]);
        }
        if rest > 0 {
            runs.push([full as u32 + 1, rest as u32, 1]);
        }
        let mut stsc = words(&[0, runs.len() as u32]);
        stsc.extend(words(runs.as_flattened()));
        let mut co64 = words(&[0, count.div_ceil(CHUNK) as u32]);
        let mut place = at;
        for chunk in self.packets.chunks(CHUNK) {
            co64.extend(place.to_be_bytes());
            place += chunk.iter().map(|p| u64::from(p.1)).sum::<u64>();
        }
        // (One that starts with its first packet is left as the video's own first track is, so that the two stay together.)
        let rolls = if self.begins > 0 { rolls(count as u32) } else { Vec::new() };
        let table = [self.stsd.clone(), whole(b"stts", &words(&[0, 1, count as u32, PACKET as u32])), whole(b"stsc", &stsc), whole(b"stsz", &stsz), whole(b"co64", &co64), rolls].concat();
        let inner = [whole(b"smhd", &[0; 8]), whole(b"dinf", &whole(b"dref", &dref)), whole(b"stbl", &table)].concat();
        let media = [whole(b"mdhd", &mdhd), whole(b"hdlr", &hdlr), whole(b"minf", &inner)].concat();
        Ok(whole(b"trak", &[whole(b"tkhd", &tkhd), edits, whole(b"mdia", &media)].concat()))
    }
}

/// Marks every sound track of `moov` as another's alternative, and only the first as on. `(place, bytes)` to write, from `moov`'s start.
fn marks(moov: &[u8]) -> io::Result<Vec<(usize, [u8; 2])>> {
    let mut out = Vec::new();
    for (i, (at, size, head)) in sound_tracks(moov)?.into_iter().enumerate() {
        let Some((_, from, long, lead)) = child_boxes(moov, at + head, at + size)?.into_iter().find(|b| &b.0 == b"tkhd") else { continue };
        let body = from + lead;
        // (Version 1 has its three times in 64 bits.)
        let group = body + if moov.get(body) == Some(&1) { 46 } else { 34 };
        if group + 2 > from + long {
            return Err(bad("short tkhd")); // i18n: not shown
        }
        out.push((group, [0, 1]));
        out.push((body + 2, [moov[body + 2], if i == 0 { moov[body + 3] | 1 } else { moov[body + 3] & !1 }]));
    }
    Ok(out)
}

/// The first sound track of the MP4 at `path`, which has two, is the one a player uses.
pub(crate) fn behind(path: &Path) -> io::Result<()> {
    let mut file = File::options().read(true).write(true).open(path)?;
    let len = file.metadata()?.len();
    let Some(place) = read_top_boxes(&mut file, len)?.into_iter().find(|b| &b.kind == b"moov") else { return Ok(()) };
    let moov = read_box_bytes(&mut file, place)?;
    if sound_tracks(&moov)?.len() > 1 {
        for (at, bytes) in marks(&moov)? {
            file.seek(SeekFrom::Start(place.offset + at as u64))?;
            file.write_all(&bytes)?;
        }
    }
    file.sync_all()
}

/// Whether the whole MP4 at `path` has its microphone's track already ([`Sound::track`] names it).
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn has(path: &Path) -> bool {
    movie(path).ok().flatten().is_some_and(|moov| moov.windows(NAME.len()).any(|w| w == NAME))
}

/// Whether the MP4 at `path` is all there: no fragments, its index and its pictures, up to its end.
pub(crate) fn whole_file(path: &Path) -> bool {
    let boxes = File::open(path).and_then(|mut f| {
        let len = f.metadata()?.len();
        Ok((read_top_boxes(&mut f, len)?, len))
    });
    boxes.is_ok_and(|(boxes, len)| {
        let has = |name: &[u8; 4]| boxes.iter().any(|b| &b.kind == name);
        has(b"moov") && has(b"mdat") && !has(b"moof") && boxes.last().is_some_and(|b| b.offset + b.size == len)
    })
}

/// How much longer `sound` makes `moov`, the index of a whole MP4.
pub(crate) fn grows(moov: &[u8], sound: &Sound) -> io::Result<usize> {
    let (_, movie_rate) = next_track(moov)?;
    // (Only the packets' places change with where they lie, not how long the track is.)
    Ok(sound.track(1, movie_rate, 0)?.len())
}

/// Where `moov` keeps the next track's number, and its units a second.
fn next_track(moov: &[u8]) -> io::Result<(usize, u32)> {
    let (_, at, long, _) = child_boxes(moov, 8, moov.len())?.into_iter().find(|b| &b.0 == b"mvhd").ok_or_else(|| bad("no mvhd"))?; // i18n: not shown
    Ok((at + long - 4, read_mvhd_timescale(&moov[at..at + long])?.max(1)))
}

/// Puts `sound` into `moov` as one more track, not the one a player uses: its box ([`pour`]) begins at `at` in the file.
pub(crate) fn put(moov: &mut Vec<u8>, sound: &Sound, at: u64) -> io::Result<()> {
    let (next, movie_rate) = next_track(moov)?;
    let id = word(moov, next)?;
    moov.extend(sound.track(id, movie_rate, at + 8)?);
    let size = u32::try_from(moov.len()).map_err(|_| bad("the index is too long"))?; // i18n: not shown
    moov[..4].copy_from_slice(&size.to_be_bytes());
    moov[next..next + 4].copy_from_slice(&(id + 1).to_be_bytes());
    for (at, bytes) in marks(moov)? {
        moov[at..at + 2].copy_from_slice(&bytes);
    }
    Ok(())
}

/// Writes the packets of `sound`, as a box of their own.
pub(crate) fn pour(sound: &Sound, made: &mut impl Write) -> io::Result<()> {
    let bytes: u64 = sound.packets.iter().map(|p| u64::from(p.1)).sum();
    made.write_all(&u32::try_from(bytes + 8).map_err(|_| bad("the sound is too long"))?.to_be_bytes())?; // i18n: not shown
    made.write_all(b"mdat")?;
    let mut from = BufReader::with_capacity(1 << 18, File::open(&sound.file)?);
    let mut now = 0u64;
    let mut packet = Vec::new();
    for (at, size) in &sound.packets {
        from.seek_relative(*at as i64 - now as i64)?;
        packet.resize(*size as usize, 0);
        from.read_exact(&mut packet)?;
        made.write_all(&packet)?;
        now = at + u64::from(*size);
    }
    Ok(())
}

/// Writes `out`: the whole MP4 at `video`, `sound` as one more track after its own.
pub(crate) fn add(video: &Path, sound: &Sound, out: &Path) -> io::Result<()> {
    let mut input = File::open(video)?;
    let len = input.metadata()?.len();
    let boxes = read_top_boxes(&mut input, len)?;
    let place = |name: &[u8; 4]| boxes.iter().find(|b| &b.kind == name).copied();
    let (Some(moov_box), Some(mdat)) = (place(b"moov"), place(b"mdat")) else { return Err(bad("not a whole mp4")) }; // i18n: not shown
    if place(b"moof").is_some() || moov_box.size > u64::from(u32::MAX) / 2 {
        return Err(bad("not a whole mp4")); // i18n: not shown
    }
    let mut moov = read_box_bytes(&mut input, moov_box)?;
    let (own, more) = (moov.len(), grows(&moov, sound)?);
    if mdat.offset > moov_box.offset {
        shift_chunk_offsets(&mut moov, 8, own, more as i64)?;
    }
    put(&mut moov, sound, len + more as u64)?;
    let file = File::create(out)?;
    // (Held while it is written, for the scan that takes away what a power cut left: Windows holds an open file by itself.)
    #[cfg(not(windows))]
    let _ = file.try_lock();
    let mut made = io::BufWriter::with_capacity(1 << 20, file);
    for b in &boxes {
        if b.offset == moov_box.offset {
            made.write_all(&moov)?;
        } else {
            input.seek(SeekFrom::Start(b.offset))?;
            if io::copy(&mut (&mut input).take(b.size), &mut made)? != b.size {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
        }
    }
    pour(sound, &mut made)?;
    made.into_inner().map_err(|e| e.into_error())?.sync_all()
}

/// The file a video is made again in, with its second sound, before it takes the video's place.
pub(crate) fn half(video: &Path) -> PathBuf {
    video.with_extension("mp4.two")
}

/// Puts `sound` into the whole MP4 at `video`, which is replaced only once the new one is whole. That takes the room of a second copy for a
/// moment: where there is not that much, nothing is written.
pub(crate) fn join(video: &Path, sound: &Sound) -> io::Result<()> {
    join_with(video, sound, video.parent().and_then(orbiters_core::disk::free_space))
}

/// [`join`] with `free` bytes on the disk (none: not known, tried).
fn join_with(video: &Path, sound: &Sound, free: Option<u64>) -> io::Result<()> {
    let bytes = std::fs::metadata(video)?.len() + sound.packets.iter().map(|p| u64::from(p.1)).sum::<u64>();
    if free.is_some_and(|free| free < bytes.saturating_add(crate::MIN_LIVE_FREE_BYTES)) {
        return Err(io::ErrorKind::StorageFull.into());
    }
    let made = half(video);
    let done = add(video, sound, &made).and_then(|()| std::fs::rename(&made, video));
    if done.is_err() {
        let _ = std::fs::remove_file(&made);
    }
    done
}

/// `made`, a copy of `source` from `start` to `end` seconds with its picture and its first sound, gets its part of the second.
pub(crate) fn carry(source: &Path, made: &Path, start: f64, end: f64) {
    let done = second(source).and_then(|sound| match sound {
        None => Ok(()),
        // Copied whole, as macOS does.
        Some(_) if tracks(made)? > 1 => behind(made),
        Some(sound) => join(made, &sound.between(start, end)),
    });
    if let Err(e) = done {
        orbiters_core::log_warn!("video edit: the second sound track was left out ({e})", e = e); // i18n: not shown (log)
    }
}

#[cfg(all(test, any(windows, target_os = "macos")))]
#[path = "voice_tests.rs"]
pub(crate) mod tests;
