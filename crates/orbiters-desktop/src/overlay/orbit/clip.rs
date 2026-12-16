//! One local movie on the Media sheet. The decoder, audio device, downsample and shutdown all
//! run outside the overlay loop. Only the newest sheet-sized picture crosses to the painter.
use super::panels::{Action, Clip, Facts};
use crate::pages::video_viewer::SoundAudioSink;
use egui::{ColorImage, Rect, TextureHandle, TextureOptions};
use orbiters_core::locks::*;
use orbiters_video::player::{DecodedFrame, VideoPlayer};
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

enum Command {
    Toggle,
    Seek(f64),
    Volume(f32),
    Stop,
    Changed,
}

#[derive(Default)]
struct Latest {
    info: Clip,
    image: Option<ColorImage>,
}

pub(super) struct Playback {
    tx: mpsc::Sender<Command>,
    latest: Arc<Mutex<Latest>>,
    pending: Option<ColorImage>,
    texture: Option<TextureHandle>,
    pub info: Clip,
    held: Option<(Action, Rect, f32)>,
}

impl Playback {
    pub fn open(path: PathBuf) -> Self {
        let (tx, rx) = mpsc::channel();
        let info = Clip { loading: true, volume: 1.0, ..Default::default() };
        let latest = Arc::new(Mutex::new(Latest { info: info.clone(), image: None }));
        let output = latest.clone();
        let wake = tx.clone();
        if std::thread::Builder::new()
            .name("media-sheet".into())
            .spawn(move || {
                let sound = Arc::new(SoundAudioSink(orbiters_sound::PcmStream::start()));
                let Ok(player) = VideoPlayer::open(
                    path,
                    true,
                    Some(sound),
                    Arc::new(move || {
                        let _ = wake.send(Command::Changed);
                    }),
                ) else {
                    output.locked().info = Clip { failed: true, ..Default::default() };
                    return;
                };
                let mut last = 0;
                let mut next = Instant::now();
                let mut changed = true;
                loop {
                    // Coalesce decoder notifications. Commands, including close, never wait on the frame timer.
                    let event = if changed { rx.recv_timeout(next.saturating_duration_since(Instant::now())).ok() } else { rx.recv().ok() };
                    match event {
                        Some(Command::Stop) => break,
                        Some(Command::Toggle) => player.toggle_play(),
                        Some(Command::Seek(t)) => player.seek(t),
                        Some(Command::Volume(v)) => player.set_volume(v),
                        Some(Command::Changed) => changed = true,
                        None if !changed => break,
                        None => {}
                    }
                    if !changed || Instant::now() < next {
                        continue;
                    }
                    changed = false;
                    next = Instant::now() + Duration::from_secs_f64(1.0 / 30.0);
                    let state = player.state();
                    let image = player.take_latest_frame(last).map(|frame| {
                        last = frame.serial;
                        downsample(&frame)
                    });
                    let mut out = output.locked();
                    if let Some(image) = image {
                        out.info.size = image.size;
                        out.image = Some(image);
                    }
                    out.info.playing = state.playing;
                    out.info.loading = state.loading;
                    out.info.ended = state.ended;
                    out.info.failed = state.error.is_some();
                    out.info.position = state.position_s;
                    out.info.duration = state.duration_s;
                    out.info.sound = state.has_audio;
                }
            })
            .is_err()
        {
            latest.locked().info = Clip { failed: true, ..Default::default() };
        }
        Self { tx, latest, pending: None, texture: None, info, held: None }
    }

    pub fn poll(&mut self) -> bool {
        let mut out = self.latest.locked();
        let mut info = out.info.clone();
        info.volume = self.info.volume;
        if let Some((Action::ClipSeek, _, fraction)) = self.held {
            info.position = info.duration * fraction as f64;
        }
        let dirty = self.info != info || out.image.is_some();
        self.info = info;
        if let Some(image) = out.image.take() {
            self.pending = Some(image);
        }
        dirty
    }

    pub fn paint(&mut self, facts: &mut Facts, load: impl FnOnce(ColorImage) -> TextureHandle) {
        if let Some(image) = self.pending.take() {
            match &mut self.texture {
                Some(tex) => tex.set(image, TextureOptions::LINEAR),
                None => self.texture = Some(load(image)),
            }
        }
        let mut info = self.info.clone();
        info.picture = self.texture.as_ref().map(TextureHandle::id);
        facts.clip = Some(info);
    }

    pub fn toggle(&self) {
        let _ = self.tx.send(Command::Toggle);
    }

    pub fn begin(&mut self, bar: Action, rect: Rect, x: f32) {
        self.held = Some((bar, rect, -1.0));
        self.drag(x);
    }

    pub fn drag(&mut self, x: f32) -> bool {
        let Some((bar, rect, value)) = &mut self.held else { return false };
        let fraction = ((x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
        if fraction == *value {
            return false;
        }
        *value = fraction;
        if *bar == Action::ClipVolume {
            self.info.volume = fraction;
            let _ = self.tx.send(Command::Volume(fraction));
        } else {
            self.info.position = self.info.duration * fraction as f64;
        }
        true
    }

    pub fn finish(&mut self, x: Option<f32>, commit: bool) {
        if let Some(x) = x {
            self.drag(x);
        }
        if let Some((Action::ClipSeek, _, fraction)) = self.held.take() {
            if commit {
                let _ = self.tx.send(Command::Seek(self.info.duration * fraction as f64));
            }
        }
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        let _ = self.tx.send(Command::Stop);
    }
}

fn downsample(frame: &DecodedFrame) -> ColorImage {
    let (w, h) = (frame.width as usize, frame.height as usize);
    let scale = (960.0 / w as f64).min(540.0 / h as f64).min(1.0);
    let [tw, th] = [w, h].map(|n| ((n as f64 * scale).round() as usize).max(1));
    let mut pixels = Vec::with_capacity(tw * th);
    for y in 0..th {
        let row = ((2 * y + 1) * h / (2 * th)) * w;
        for x in 0..tw {
            let i = (row + (2 * x + 1) * w / (2 * tw)) * 4;
            pixels.push(egui::Color32::from_rgb(frame.rgba[i], frame.rgba[i + 1], frame.rgba[i + 2]));
        }
    }
    ColorImage::new([tw, th], pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_movie_seek_commits_once_volume_is_live_and_close_stops() {
        let (tx, rx) = mpsc::channel();
        let info = Clip { duration: 20.0, ..Default::default() };
        let latest = Arc::new(Mutex::new(Latest { info: info.clone(), image: None }));
        let mut clip = Playback { tx, latest, pending: None, texture: None, info, held: None };
        let bar = Rect::from_min_size(egui::pos2(10.0, 0.0), egui::vec2(100.0, 20.0));
        clip.toggle();
        assert!(matches!(rx.try_recv(), Ok(Command::Toggle)));
        clip.begin(Action::ClipSeek, bar, 12.0);
        clip.drag(60.0);
        clip.poll();
        assert_eq!(clip.info.position, 10.0);
        assert!(rx.try_recv().is_err());
        clip.finish(Some(85.0), true);
        assert!(matches!(rx.try_recv(), Ok(Command::Seek(15.0))));
        clip.begin(Action::ClipSeek, bar, 200.0);
        clip.finish(None, false);
        assert!(rx.try_recv().is_err());
        clip.begin(Action::ClipVolume, bar, 60.0);
        assert!(matches!(rx.try_recv(), Ok(Command::Volume(0.5))));
        clip.drag(-10.0);
        assert!(matches!(rx.try_recv(), Ok(Command::Volume(0.0))));
        clip.finish(None, true);
        clip.poll();
        assert_eq!(clip.info.volume, 0.0);
        drop(clip);
        assert!(matches!(rx.try_recv(), Ok(Command::Stop)));
    }
}
