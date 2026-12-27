//! The microphone of a video being recorded (batch 1246): a sound track of its own beside the game's. It opens when the recording starts and
//! never before, is let go the moment the person turns it off ([`RecordingControl::mic`]) and taken again when they turn it on; the track is
//! silent meanwhile. No microphone, no permission, or one that goes away never stops the video: why is said ([`RecordingControl::mic_missing`]),
//! and it is tried again every second.

use crate::mixer::{AudioMixer, AudioPacket, PcmChunk, SAMPLE_RATE};
use crate::RecordingControl;
use orbiters_audio::{AudioSource, Ended, Options};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// Listens until its flag is set or the microphone goes; what it heard to the first closure, that it opened to the second.
pub(crate) type Listen = dyn Fn(&AtomicBool, &mut dyn FnMut(&orbiters_audio::Packet<'_>), &mut dyn FnMut()) -> anyhow::Result<Ended> + Send + Sync;

/// The microphone `id`, or the system's own, whichever it is now.
pub(crate) fn microphone(id: Option<String>) -> Arc<Listen> {
    Arc::new(move |stop, packet, opened| {
        let options = Options { rate: Some(SAMPLE_RATE), pro_audio: cfg!(target_os = "macos"), follow_default: true, ..Default::default() };
        let source = AudioSource::Mic(id.clone());
        let heard = orbiters_audio::capture_packets(&source, &options, stop, |_, _| { opened(); Ok(()) }, |p| { packet(p); Ok(()) });
        heard.map(|(_, ended)| ended)
    })
}

pub(crate) struct Mic {
    control: Arc<RecordingControl>,
    listen: Arc<Listen>,
    sender: crossbeam_channel::Sender<AudioPacket>,
    packets: crossbeam_channel::Receiver<AudioPacket>,
    mixer: AudioMixer,
    /// Stops the one listening now.
    open: Option<Arc<AtomicBool>>,
    workers: Vec<std::thread::JoinHandle<()>>,
    over: bool,
    pub(crate) heard: bool,
}

impl Mic {
    /// Its track starts at `epoch`, as the video's.
    pub(crate) fn new(epoch: u64, control: Arc<RecordingControl>, listen: Arc<Listen>) -> Self {
        let (sender, packets) = crossbeam_channel::bounded(256);
        let mut mic = Self { control, listen, sender, packets, mixer: AudioMixer::new(epoch), open: None, workers: Vec::new(), over: false, heard: false };
        mic.follow();
        mic
    }

    /// Listens, or not, as the person has it now. Whether it does.
    fn follow(&mut self) -> bool {
        let on = !self.over && self.control.mic_on();
        if !on {
            if let Some(stop) = self.open.take() {
                stop.store(true, Ordering::Release);
            }
        } else if self.open.is_none() {
            let stop = Arc::new(AtomicBool::new(false));
            let (told, listen, control, sender) = (stop.clone(), self.listen.clone(), self.control.clone(), self.sender.clone());
            match std::thread::Builder::new().name("record-mic".into()).spawn(move || listening(&told, &*listen, &control, &sender)) {
                Ok(worker) => self.workers.push(worker),
                Err(e) => self.control.set_mic_missing(Some(e.to_string())),
            }
            self.open = Some(stop);
        }
        on
    }

    /// What it heard up to `now`, silence where it heard nothing.
    pub(crate) fn chunks(&mut self, now: u64, margin: u64) -> Vec<PcmChunk> {
        let on = self.follow();
        for packet in self.packets.try_iter().take(256) {
            // (What came before it was turned off and was not written yet is let go too.)
            if on || self.over {
                self.mixer.push(&packet, 1.0);
                self.heard = true;
            }
        }
        self.mixer.drain_until(now, margin)
    }

    /// Lets the microphone go; the last of what it heard is still to be asked for.
    pub(crate) fn stop(&mut self) {
        let on = self.control.mic_on();
        if let Some(stop) = self.open.take() {
            stop.store(true, Ordering::Release);
        }
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
        if !on {
            self.packets.try_iter().for_each(drop);
        }
        self.over = true;
    }
}

impl Drop for Mic {
    fn drop(&mut self) {
        self.stop();
    }
}

fn listening(stop: &AtomicBool, listen: &Listen, control: &RecordingControl, sender: &crossbeam_channel::Sender<AudioPacket>) {
    while !stop.load(Ordering::Acquire) {
        let ended = listen(
            stop,
            &mut |p| {
                if !stop.load(Ordering::Acquire) && !p.timestamp_error {
                    if let Some(samples) = p.samples {
                        let _ = sender.try_send(AudioPacket { at_ns: p.at_ns, frames: p.frames, channels: 1, samples: samples.to_vec() });
                    }
                }
            },
            &mut || control.set_mic_missing(None),
        );
        let why = match ended {
            // Another one is the system's own now: that one, at once.
            Ok(Ended::DefaultChanged) => continue,
            Ok(Ended::Stopped) => return,
            Ok(Ended::Lost(why) | Ended::Refused(why)) => why,
            Err(e) => format!("{e:#}"),
        };
        if stop.load(Ordering::Acquire) {
            return;
        }
        control.set_mic_missing(Some(why));
        for _ in 0..20 {
            if stop.load(Ordering::Acquire) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

#[cfg(test)]
#[path = "mic_tests.rs"]
pub(crate) mod tests;
