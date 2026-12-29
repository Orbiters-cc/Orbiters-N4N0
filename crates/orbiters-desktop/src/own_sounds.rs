//! A sound of the person's own for an automation to play (batch 1260): the file they chose is read once, and what it plays
//! ([`LONGEST`] of it at most) is kept in `paths::sounds_dir` by a name made of that sound itself. The automation goes on when
//! the file is moved or deleted, plays without decoding anything, and says only that name and the file's; the sound itself
//! never leaves this computer (`flows::document::Of::Sound`).

use orbiters_n4n0_core::automations::Person;
use orbiters_i18n::tr;
use orbiters_video::sound_file;
use sha2::{Digest as _, Sha256};
use std::path::{Path, PathBuf};

/// What may be picked.
pub const KINDS: [&str; 7] = ["mp3", "wav", "ogg", "m4a", "aac", "flac", "opus"];
/// The most of a file that is kept (seconds).
pub const LONGEST: u32 = 60;
/// The largest file read.
const MOST: u64 = 200 << 20;

/// Where the sound kept as `id` is, when that is a name of ours and it is on this computer.
pub fn path_of(id: &str) -> Option<PathBuf> {
    Some(id).filter(|id| orbiters_n4n0_core::flows::own_sound_ok(id)).map(|id| orbiters_core::paths::sounds_dir().join(id)).filter(|p| p.is_file())
}

/// Reads `file` and keeps what it plays: its name of ours, with the file's.
pub fn keep(file: &Path) -> Result<Person, String> {
    if std::fs::metadata(file).map_err(|e| e.to_string())?.len() > MOST {
        return Err(tr("That file is too large").into());
    }
    let frames = sound_file::read(file, LONGEST).map_err(|e| {
        // The file is the person's and they are told: a line of the log, with what it was and what Windows said of it.
        let ending = file.extension().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
        let kind = orbiters_core::app_log::Word(KINDS.iter().find(|k| **k == ending).copied().unwrap_or("another kind")); // i18n: not shown (the log)
        orbiters_core::log_info!("own sounds: {kind} was not read: {e}", kind = kind, e = e); // i18n: not shown (the log)
        tr("This computer could not read a sound in that file. Try it as MP3 or WAV.").to_string()
    })?;
    let wav = sound_file::write_wav(&frames);
    let id: String = Sha256::digest(&wav)[..16].iter().map(|b| format!("{b:02x}")).chain([".wav".to_string()]).collect(); // i18n: not shown (a file's name)
    let folder = orbiters_core::paths::sounds_dir();
    let kept = folder.join(&id);
    if !kept.is_file() {
        // Written beside, then named: a half-written one is never played.
        let half = folder.join(format!("{id}.{}.part", std::process::id())); // i18n: not shown (a file's name)
        std::fs::create_dir_all(&folder).and_then(|()| std::fs::write(&half, &wav)).and_then(|()| std::fs::rename(&half, &kept)).map_err(|e| {
            let _ = std::fs::remove_file(&half);
            e.to_string()
        })?;
    }
    let name: String = file.file_name().unwrap_or_default().to_string_lossy().chars().take(orbiters_n4n0_core::flows::NAME_MOST).collect();
    Ok(Person::new(&id, &name))
}

/// The sound kept at `path`, to be played.
pub fn read(path: &Path) -> anyhow::Result<orbiters_sound::Sound> {
    let frames = sound_file::wav(&std::fs::read(path)?, (LONGEST * sound_file::RATE) as usize)?;
    Ok(orbiters_sound::Sound { rate: sound_file::RATE, frames: frames.iter().map(|f| f.map(|v| f32::from(v) / 32_768.0)).collect() })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The file gone, the sound is still there; the same one twice is kept once; a name that is not ours leads nowhere.
    #[test]
    fn a_sound_chosen_is_kept_apart_from_its_file() {
        let folder = std::env::temp_dir().join(format!("orbiters-own-sound-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("Door bell.wav");
        std::fs::write(&file, sound_file::write_wav(&vec![[9_000, -9_000]; 24_000])).unwrap();
        let kept = keep(&file).unwrap();
        assert_eq!((kept.name.as_str(), keep(&file).unwrap().id), ("Door bell.wav", kept.id.clone()));
        std::fs::remove_dir_all(&folder).unwrap();
        let path = path_of(&kept.id).expect("kept");
        assert!(path.starts_with(orbiters_core::paths::sounds_dir()));
        let sound = read(&path).unwrap();
        assert!((sound.seconds() - 0.5).abs() < 0.02 && sound.frames[100][0] > 0.2);
        for no in ["", "../settings.json", "blank:1", "Door bell.wav"] {
            assert_eq!(path_of(no), None, "{no}");
        }
        std::fs::remove_file(path).unwrap();
        assert_eq!(path_of(&kept.id), None);
    }
}
