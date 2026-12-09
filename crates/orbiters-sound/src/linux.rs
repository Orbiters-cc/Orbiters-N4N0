//! Linux: the sounds played, the microphone's monitor and a call's two ways. Nothing yet (the port's sound stream, L3).

use super::{Buffering, Command, PcmBuffer, Shared};
use std::collections::VecDeque;
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

pub fn output(rx: mpsc::Receiver<Command>) {
    while rx.recv().is_ok() {}
}

pub fn run(
    _device: Option<&str>,
    shared: &Shared,
    _on_mic: &mut dyn FnMut(&[f32]),
    _playback: &Mutex<VecDeque<f32>>,
    _buffering: Buffering,
    _lenient: bool,
) {
    shared.fail(orbiters_i18n::tr("Sound devices are not used on Linux yet.").into());
}

pub fn pcm_stream(buf: Arc<PcmBuffer>) {
    while !buf.stopped() {
        std::thread::sleep(Duration::from_millis(40));
    }
}
