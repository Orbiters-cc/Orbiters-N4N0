//! A recording's microphone on Windows (batch 1246): recorded beside the video ([`VoiceFile`]), put into it as its second sound track once the
//! video is whole ([`crate::voice`]). It never stops the video: a microphone that cannot be written is said as one that is missing.

use crate::encoder::VoiceFile;
use crate::mic::Mic;
use crate::{RecordConfig, RecordingControl};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(crate) struct Voice {
    mic: Mic,
    file: Option<VoiceFile>,
    control: Arc<RecordingControl>,
    path: PathBuf,
}

impl Voice {
    /// Of the recording at `video` that starts at `epoch`; none when it is to have no microphone.
    pub(crate) fn open(config: &RecordConfig, control: &Arc<RecordingControl>, video: &Path, epoch: u64) -> Option<Self> {
        if !config.settings.microphone {
            return None;
        }
        match Self::of(crate::mic::microphone(config.mic_id.clone()), control, video, epoch) {
            Ok(voice) => Some(voice),
            Err(e) => {
                control.set_mic_missing(Some(format!("{e:#}")));
                None
            }
        }
    }

    fn of(listen: Arc<crate::mic::Listen>, control: &Arc<RecordingControl>, video: &Path, epoch: u64) -> anyhow::Result<Self> {
        let file = VoiceFile::open(video)?;
        Ok(Self { mic: Mic::new(epoch, control.clone(), listen), file: Some(file), control: control.clone(), path: VoiceFile::beside(video) })
    }

    pub(crate) fn step(&mut self, now: u64, margin: u64) {
        let Some(file) = &mut self.file else { return };
        for chunk in self.mic.chunks(now, margin) {
            if let Err(e) = file.write(&chunk.bytes, chunk.pts_100ns) {
                // What is there stays: the rest of the track is missing.
                self.mic.stop();
                self.control.set_mic_missing(Some(format!("{e:#}")));
                drop(self.file.take());
                return;
            }
        }
    }

    /// The recording ended at `end`.
    pub(crate) fn finish(mut self, end: u64) -> bool {
        self.mic.stop();
        self.step(end, 0);
        self.file.take().is_none_or(|file| file.finish().inspect_err(|e| orbiters_core::log_warn!("video microphone: {e:#}", e = e)).is_ok()) // i18n: not shown (log)
    }

    pub(crate) fn discard(video: &Path) {
        let _ = std::fs::remove_file(VoiceFile::beside(video));
    }

    pub(crate) fn heard(&self) -> bool {
        self.mic.heard && self.path.is_file()
    }
}

/// The microphone recorded beside `video`, if there is one that can be read.
pub(crate) fn beside(video: &Path) -> Option<crate::voice::Sound> {
    let path = VoiceFile::beside(video);
    let sound = path.is_file().then(|| crate::voice::adts(&path))?;
    sound.inspect_err(|e| orbiters_core::log_warn!("video microphone not read: {e}", e = e)).ok() // i18n: not shown (log)
}

/// Puts the microphone recorded beside `video` into it, once it is whole, unless its index took it in already. Where it cannot be, it stays a
/// file of its own: [`keep`].
pub(crate) fn join(video: &Path) {
    let path = VoiceFile::beside(video);
    if !path.is_file() {
        return;
    }
    if !crate::voice::has(video) {
        let Some(sound) = beside(video) else { return };
        if let Err(e) = crate::voice::join(video, &sound) {
            orbiters_core::log_warn!("video microphone kept beside the video: {e}", e = e); // i18n: not shown (log)
            return;
        }
    }
    let _ = std::fs::remove_file(path);
}

/// `video` got its own name `published`: a microphone still beside it gets the same.
pub(crate) fn keep(video: &Path, published: &Path) {
    let path = VoiceFile::beside(video);
    if path.is_file() {
        let _ = std::fs::rename(path, published.with_extension("aac"));
    }
}

#[cfg(test)]
#[path = "mic_file_tests.rs"]
mod tests;
