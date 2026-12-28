//! A sound file read whole, for a sound of the person's own (batch 1260: Automation's "Play a sound"): MP3, WAV, M4A and what
//! else the system decodes (OGG where Windows has its Web Media Extensions).

use std::path::Path;

/// The rate it is given at.
pub const RATE: u32 = 48_000;

/// The first `seconds` of what `path` plays, stereo at [`RATE`]; what holds no sound this computer reads is refused.
pub fn read(path: &Path, seconds: u32) -> anyhow::Result<Vec<[i16; 2]>> {
    let most = seconds as usize * RATE as usize;
    let mut frames = imp::read(path, most)?;
    frames.truncate(most);
    anyhow::ensure!(!frames.is_empty(), "no sound in it"); // i18n: not shown (the log)
    Ok(frames)
}

#[cfg(windows)]
mod imp {
    use crate::encoder::MfGuard;
    use std::path::Path;
    use windows::core::HSTRING;
    use windows::Win32::Media::MediaFoundation::*;

    pub fn read(path: &Path, most: usize) -> anyhow::Result<Vec<[i16; 2]>> {
        let _mf = MfGuard::init()?;
        let url = HSTRING::from(path.as_os_str());
        let stream = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
        let mut out = Vec::new();
        // SAFETY: every object is this function's own, and a locked buffer is read within the length it said, then unlocked.
        unsafe {
            let reader = MFCreateSourceReaderFromURL(&url, None)?;
            // (A cover picture is a stream too: it is not decoded.)
            reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
            reader.SetStreamSelection(stream, true)?;
            let wanted = MFCreateMediaType()?;
            wanted.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            wanted.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
            wanted.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
            wanted.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, super::RATE)?;
            wanted.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
            wanted.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
            wanted.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, super::RATE * 4)?;
            reader.SetCurrentMediaType(stream, None, &wanted)?;
            while out.len() < most {
                let (mut flags, mut sample) = (0u32, None);
                reader.ReadSample(stream, 0, None, Some(&mut flags), None, Some(&mut sample))?;
                if let Some(sample) = sample {
                    let buffer = sample.ConvertToContiguousBuffer()?;
                    let (mut data, mut len) = (std::ptr::null_mut(), 0u32);
                    buffer.Lock(&mut data, None, Some(&mut len))?;
                    let bytes = std::slice::from_raw_parts(data, len as usize);
                    out.extend(bytes.chunks_exact(4).map(|b| [i16::from_le_bytes([b[0], b[1]]), i16::from_le_bytes([b[2], b[3]])]));
                    buffer.Unlock()?;
                }
                if flags & (MF_SOURCE_READERF_ENDOFSTREAM.0 | MF_SOURCE_READERF_ERROR.0) as u32 != 0 {
                    break;
                }
            }
        }
        Ok(out)
    }
}

/// macOS's own converter reads what the system plays.
#[cfg(target_os = "macos")]
mod imp {
    use std::path::Path;

    pub fn read(path: &Path, most: usize) -> anyhow::Result<Vec<[i16; 2]>> {
        let folder = tempfile::tempdir()?;
        let raw = folder.path().join("sound.wav");
        let done = std::process::Command::new("/usr/bin/afconvert").args(["-f", "WAVE", "-d", "LEI16@48000", "-c", "2"]).arg(path).arg(&raw).stdin(std::process::Stdio::null()).output()?; // i18n: not shown (another program's options)
        anyhow::ensure!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr).trim());
        super::wav(&std::fs::read(&raw)?, most)
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod imp {
    use std::path::Path;

    pub fn read(path: &Path, most: usize) -> anyhow::Result<Vec<[i16; 2]>> {
        super::wav(&std::fs::read(path)?, most)
    }
}

/// The first `most` frames of a WAV as [`write_wav`] makes one: 16-bit stereo at [`RATE`].
pub fn wav(bytes: &[u8], most: usize) -> anyhow::Result<Vec<[i16; 2]>> {
    anyhow::ensure!(bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WAVE", "not a WAV"); // i18n: not shown (the log)
    let (mut at, mut fits) = (12, false);
    while let Some(head) = bytes.get(at..at + 8) {
        let len = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
        let body = &bytes[at + 8..bytes.len().min((at + 8).saturating_add(len))];
        match &head[..4] {
            b"fmt " if body.len() >= 16 => {
                let two = |at: usize| u16::from_le_bytes([body[at], body[at + 1]]);
                // (1: PCM; 0xfffe: said at more length, which afconvert may.)
                fits = matches!(two(0), 1 | 0xfffe) && two(2) == 2 && u32::from_le_bytes([body[4], body[5], body[6], body[7]]) == RATE && two(14) == 16;
            }
            b"data" => {
                anyhow::ensure!(fits, "not 16-bit stereo at 48 kHz"); // i18n: not shown (the log)
                return Ok(body.chunks_exact(4).take(most).map(|b| [i16::from_le_bytes([b[0], b[1]]), i16::from_le_bytes([b[2], b[3]])]).collect());
            }
            _ => {}
        }
        at = (at + 8).saturating_add(len + (len & 1));
    }
    anyhow::bail!("no sound in the WAV") // i18n: not shown (the log)
}

/// `frames` as a WAV file.
pub fn write_wav(frames: &[[i16; 2]]) -> Vec<u8> {
    let len = (frames.len() * 4) as u32;
    let mut out = Vec::with_capacity(44 + len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    for v in [1u16, 2] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 4).to_le_bytes());
    for v in [4u16, 16] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(b"data");
    out.extend_from_slice(&len.to_le_bytes());
    frames.iter().flatten().for_each(|v| out.extend_from_slice(&v.to_le_bytes()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(frames: usize) -> Vec<[i16; 2]> {
        (0..frames).map(|i| { let v = ((i as f32 * 0.06).sin() * 9_000.0) as i16; [v, -v] }).collect()
    }

    #[test]
    fn a_wav_comes_back_as_it_was_written_and_nothing_else_is_taken_for_one() {
        let t = tone(4_800);
        let file = write_wav(&t);
        assert_eq!(wav(&file, usize::MAX).unwrap(), t);
        assert_eq!(wav(&file, 100).unwrap(), t[..100]);
        for bad in [&b"RIFF"[..], &file[..40], b"ID3 not a sound at all, only words"] {
            assert!(wav(bad, 10).is_err());
        }
        let mut mono = file.clone();
        mono[22] = 1;
        assert!(wav(&mono, 10).is_err());
        // One cut short in the middle of its sound gives what is there.
        assert_eq!(wav(&file[..44 + 41], usize::MAX).unwrap(), t[..10]);
    }

    /// What this computer decodes, through the system's own decoders: a WAV, no more than the seconds asked for, and a refusal of
    /// what is no sound.
    #[test]
    fn the_system_reads_a_sound_file() {
        let folder = std::env::temp_dir().join(format!("orbiters-sound-file-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (file, words) = (folder.join("Mein Ton é.wav"), folder.join("words.mp3"));
        std::fs::write(&file, write_wav(&tone(3 * RATE as usize / 2))).unwrap();
        std::fs::write(&words, "only words").unwrap();
        let read = |path: &Path, s: u32| super::read(path, s);
        let whole = read(&file, 60).unwrap();
        assert!(whole.len().abs_diff(3 * RATE as usize / 2) < 480 && whole.iter().any(|f| f[0] > 8_000), "{}", whole.len());
        assert_eq!(read(&file, 1).unwrap().len(), RATE as usize);
        assert!(read(&words, 60).is_err());
        // More kinds, when a folder of them is given by hand.
        if let Some(more) = std::env::var_os("ORBITERS_SOUND_FILES") {
            for f in std::fs::read_dir(more).unwrap().flatten() {
                eprintln!("{}: {:?}", f.path().display(), read(&f.path(), 60).map(|f| f.len()));
            }
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
