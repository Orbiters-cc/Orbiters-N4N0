//! `--play in.wav --record out.wav`: the worker with files in place of the microphone and the speaker (trials of the
//! relay and of the sound, with no device opened). Files are 16-bit mono WAV at 48 kHz. Beside the recording,
//! `out.wav.json` says when each began, on the computer's clock, so a trial can tell how late the sound came.

use crate::call::MicQueue;
use crate::opus::{FRAME, RATE};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// What waits before the recording takes sound, as the speaker's own buffer starts with (60 ms).
const START: usize = RATE * 60 / 1000;
/// A longer wait than this is cut back to [`START`], as the speaker does (300 ms).
const KEEP: usize = RATE * 300 / 1000;
const HEADER: usize = 44;

#[derive(Clone, Default)]
pub struct Files {
    pub play: Option<PathBuf>,
    pub record: Option<PathBuf>,
}

/// The files standing in for a call's devices, until dropped.
pub struct Playing {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Playing {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn read_wav(path: &std::path::Path) -> anyhow::Result<Vec<f32>> {
    let bytes = std::fs::read(path)?;
    anyhow::ensure!(bytes.len() > HEADER && &bytes[..4] == b"RIFF" && bytes[22] == 1 && bytes[24..28] == (RATE as u32).to_le_bytes() && bytes[34] == 16, "not a 16-bit mono WAV at 48 kHz"); // i18n: not shown (a developer's test tool)
    Ok(bytes[HEADER..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect())
}

fn write_wav(path: &std::path::Path, sound: &[f32]) -> std::io::Result<()> {
    let size = (sound.len() * 2) as u32;
    let mut out = Vec::with_capacity(HEADER + size as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(size + 36).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    out.extend_from_slice(&(RATE as u32).to_le_bytes());
    out.extend_from_slice(&(RATE as u32 * 2).to_le_bytes());
    out.extend_from_slice(b"\x02\0\x10\0data");
    out.extend_from_slice(&size.to_le_bytes());
    out.extend(sound.iter().flat_map(|v| ((v * 32767.0).round().clamp(-32768.0, 32767.0) as i16).to_le_bytes()));
    std::fs::write(path, out)
}

fn now_ms() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64() * 1000.0)
}

impl Files {
    pub fn start(&self, mic: Arc<MicQueue>, speaker: Arc<Mutex<VecDeque<f32>>>) -> anyhow::Result<Playing> {
        let sound = self.play.as_deref().map(read_wav).transpose()?.unwrap_or_default();
        let record = self.record.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let thread = std::thread::Builder::new().name("call-files".into()).spawn(move || {
            let (start, start_ms) = (Instant::now(), now_ms());
            let (mut heard, mut dry, mut waiting) = (Vec::new(), 0u32, true);
            for n in 0u32.. {
                if stopped.load(Ordering::Relaxed) {
                    break;
                }
                let at = n as usize * FRAME;
                let mut frame = sound.get(at..(at + FRAME).min(sound.len())).unwrap_or_default().to_vec();
                frame.resize(FRAME, 0.0);
                mic.push(&frame);
                {
                    let mut queue = speaker.lock().unwrap();
                    if queue.len() > KEEP {
                        let excess = queue.len() - START;
                        queue.drain(..excess);
                    }
                    waiting &= queue.len() < START;
                    if !waiting && queue.len() >= FRAME {
                        heard.extend(queue.drain(..FRAME));
                    } else {
                        // Ran dry: silence, and the buffer fills again.
                        dry += u32::from(!waiting);
                        waiting = true;
                        heard.resize(heard.len() + FRAME, 0.0);
                    }
                }
                std::thread::sleep((start + Duration::from_millis(20) * (n + 1)).saturating_duration_since(Instant::now()));
            }
            if let Some(path) = record {
                let mut beside = path.clone().into_os_string();
                beside.push(".json");
                let _ = std::fs::write(beside, serde_json::json!({ "start_ms": start_ms, "ran_dry": dry }).to_string());
                if let Err(e) = write_wav(&path, &heard) {
                    eprintln!("call: recording: {e}");
                }
            }
        })?;
        Ok(Playing { stop, thread: Some(thread) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wav_reads_as_written() {
        let path = std::env::temp_dir().join(format!("orbiters-call-files-{}.wav", std::process::id()));
        let sound: Vec<f32> = (0..960).map(|i| (i as f32 / 960.0) - 0.5).collect();
        write_wav(&path, &sound).unwrap();
        let read = read_wav(&path);
        let _ = std::fs::remove_file(&path);
        assert!(read.unwrap().iter().zip(&sound).all(|(a, b)| (a - b).abs() < 1e-3));
    }
}
