//! N4N0's ears: the voice worker of Orbiters - N4N0 (protocol: `orbiters_core::voice`). The microphone is open only
//! while N4N0 listens or the wake word is on. A held sentence (the Talk button) is transcribed when it is let go; any
//! other sentence ends where Silero VAD hears it end. Transcription runs here, on the CPU, with NVIDIA Parakeet
//! through sherpa-onnx. Audio is kept in memory only until its sentence is transcribed.
//!
//! Only the VAD (2 MB) stays loaded: the recogniser (about 1 GB) loads on a thread of its own when a sentence needs
//! it (a press of Talk starts it, and so does an assistant surface opening) and is let go after five minutes without one, or
//! after half a minute when the computer's memory is tight ([`MemoryPolicy`]). With
//! the wake word on, a long sentence is first transcribed for its start only, and whole only when that start holds a
//! wake word: talk with friends costs a fraction of what it did.
//!
//! `orbiters-voice transcribe <file.wav>…` transcribes files (a check of the models and their speed), and `orbiters-voice hear <job.json>` listens to
//! files as to a microphone (none is opened) for a flow's phrases.

mod ear;

use orbiters_audio::AudioSource;
use orbiters_core::voice::{self, InstallCause, Source, VoiceCommand, VoiceEvent};
use sha2::{Digest, Sha256};
use sherpa_onnx::{OfflineRecognizer, OfflineRecognizerConfig, OfflineTransducerModelConfig, SileroVadModelConfig, VadModelConfig, VoiceActivityDetector};
use std::collections::VecDeque;
use std::io::{BufRead, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, Condvar};
use std::time::{Duration, Instant};

const RATE: usize = voice::SAMPLE_RATE as usize;
/// Silero VAD's window at 16 kHz.
const WINDOW: usize = 512;
/// A sentence for N4N0 that never starts is given up after this, counted from when the microphone opened.
const NO_SPEECH: Duration = Duration::from_secs(8);
/// A microphone that gave no sound at all for this long since it opened for a listen: the person is told
/// ([`VoiceEvent::Silent`]), and may choose another (batch 1235: he spoke to a page that said it was listening and heard nothing).
const SILENT_AFTER: Duration = Duration::from_secs(2);
/// A sample louder than this is sound: a voice anywhere near a microphone is well over it, a muted one's hiss under it.
const SOUND: f32 = 0.01;
/// The longest sentence (held or not).
const LONGEST: Duration = Duration::from_secs(30);
/// Sound kept from before N4N0 starts listening, while the microphone is already open (the wake word).
const PREROLL: usize = RATE * 3 / 10;
/// Threads of the recogniser: VRChat needs the rest.
const THREADS: i32 = 2;
/// A microphone that went away or failed is opened again after this, doubling up to [`REOPEN_MAX`].
const REOPEN_FIRST: Duration = Duration::from_secs(1);
const REOPEN_MAX: Duration = Duration::from_secs(30);
/// The recogniser's memory policy (batch 1202 footprint). Loaded, it is 700 MB of the computer's memory (the owner's log:
/// `orbiters-voice` at 703 MB private), and it loads in 2.6-2.7 s (batch 1201 A). It loads when a sentence needs it and as
/// soon as an assistant surface opens ([`VoiceCommand::Warm`]: the Ask page, N4N0's menu in VR), so the first sentence after
/// opening one does not wait: what someone says takes longer than the load. It is let go after [`IDLE_UNLOAD`] without a
/// sentence (30 minutes in batch 1201 A, which kept it loaded all evening once the menu was opened now and then), and after
/// [`TIGHT_IDLE`] when the computer's free memory is below [`TIGHT_FREE`] (VRChat runs whenever this worker does): VRChat
/// needs it more. The cost: a sentence more than five minutes after the last one, without the Ask page or the menu opened
/// first, waits the load (about 2.7 s) once.
const IDLE_UNLOAD: Duration = Duration::from_secs(5 * 60);
/// See [`IDLE_UNLOAD`]: idle this long while memory is tight.
const TIGHT_IDLE: Duration = Duration::from_secs(30);
/// Free physical memory under which it is tight: the larger of 2 GB and an eighth of the computer's.
const TIGHT_FREE: u64 = 2 << 30;
/// How often memory is looked at while the recogniser idles.
const MEMORY_EVERY: Duration = Duration::from_secs(30);
/// The start of a long wake-word sentence transcribed first: room for a greeting and the wake word.
const PREFIX: usize = RATE * 5 / 2;
/// An install whose download or unpacking does not move for this long is given up (what came is kept).
const STALL: Duration = Duration::from_secs(60);
/// A source that sends nothing for this long (no answer to the request, or no byte of its body while the connection stays
/// open) is left for the next one, what came kept: well under [`STALL`] (with the 20 s to connect too), so a silent mirror
/// never ends the install before the publisher is asked. A slow line that keeps sending has no time limit.
const SILENT: Duration = Duration::from_secs(20);
/// The share of the progress bar the downloads take; unpacking (15 to 30 s) the rest.
const DOWNLOAD_SHARE: f32 = 0.9;
/// Microphone packets the capture thread may have waiting for the loop (one every 10 ms or so): more are dropped. Ten seconds (640 KB at
/// most, only while the loop is behind): with 80 ms, a computer whose processor was taken whole (VRChat, a compile) had most of what was
/// said dropped between two turns of the loop, and N4N0 heard nothing while VRChat did (batch 1235).
const AUDIO_QUEUE: usize = 1000;
/// Sound the device itself holds for a capture thread that is late.
const DEVICE_BUFFER: Duration = Duration::from_secs(1);
/// Packets one pass of the loop takes at most before it looks at the commands and its deadlines again: far more than
/// come between two passes, so the queue is emptied each time and a burst after a slow pass catches up at once.
const AUDIO_PER_PASS: usize = 64;
/// The loop waits at least this long for something to do.
const LEAST_WAIT: Duration = Duration::from_millis(10);
/// Lost sound is heard as silence, this much at most (a pause that long ends a sentence).
const GAP_MOST: usize = RATE;
/// How much was lost when the device cannot say.
const GAP_UNKNOWN: usize = RATE / 10;
/// Dropped packets are said in the log at most this often.
const DROPS_SAID_EVERY: Duration = Duration::from_secs(60);

/// Microphone packets the capture thread dropped because the loop's queue was full, and their frames.
#[derive(Default)]
struct Drops {
    packets: AtomicU64,
    frames: AtomicU64,
}

/// Where the capture threads put their sound: a bounded queue, and a word to the loop that some waits in it.
#[derive(Clone)]
struct Sound {
    queue: mpsc::SyncSender<(u64, Vec<f32>)>,
    tx: mpsc::Sender<Input>,
    /// The loop was told, and has not looked since.
    told: Arc<AtomicBool>,
    /// What the capture threads dropped.
    drops: Arc<Drops>,
}

impl Sound {
    /// Hands one microphone packet (of `frames`) of capture `generation` to the loop: dropped (and counted: false) when its queue is
    /// full; an error when the worker is gone.
    fn offer(&self, generation: u64, chunk: Vec<f32>, frames: u32) -> anyhow::Result<bool> {
        let taken = match self.queue.try_send((generation, chunk)) {
            Ok(()) => true,
            Err(mpsc::TrySendError::Full(_)) => {
                self.drops.packets.fetch_add(1, Ordering::Relaxed);
                self.drops.frames.fetch_add(frames.into(), Ordering::Relaxed);
                false
            }
            Err(mpsc::TrySendError::Disconnected(_)) => return Err(anyhow::anyhow!("{}", orbiters_i18n::tr("the worker stopped"))),
        };
        self.tell();
        Ok(taken)
    }

    fn tell(&self) {
        if !self.told.swap(true, Ordering::SeqCst) {
            let _ = self.tx.send(Input::Sound);
        }
    }
}

/// What a capture lost, heard as silence of the same length before what comes next (N4N-11): what was said before and after a gap is
/// never one word. (A gap of the device's, or packets the loop's queue had no room for.)
#[derive(Default)]
struct Gaps {
    /// When the sound so far ends (ns), and the samples lost since.
    end: Option<u64>,
    lost: usize,
}

impl Gaps {
    /// A packet's sound, after what was lost before it.
    fn chunk(&mut self, p: &orbiters_audio::Packet) -> Vec<f32> {
        if p.discontinuity {
            self.lost += match self.end {
                Some(end) if !p.timestamp_error => (p.at_ns.saturating_sub(end) as f64 * RATE as f64 / 1e9) as usize,
                Some(_) => GAP_UNKNOWN,
                // The first packet of a capture: nothing was before it.
                None => 0,
            };
        }
        self.end = Some(p.at_ns + p.frames as u64 * 1_000_000_000 / RATE as u64);
        let mut chunk = vec![0.0; self.lost.min(GAP_MOST)];
        match p.samples {
            Some(samples) => chunk.extend_from_slice(samples),
            None => chunk.resize(chunk.len() + p.frames as usize, 0.0),
        }
        chunk
    }

    /// The last chunk reached the loop, or is lost too.
    fn taken(&mut self, taken: bool, chunk: usize) {
        self.lost = if taken { 0 } else { chunk };
    }
}

/// What reaches the worker's loop. Microphone messages carry the generation of the capture thread that sent them:
/// a thread being replaced may still speak once or twice after its successor started.
enum Input {
    Command(VoiceCommand),
    /// The microphone's sound waits in its queue.
    Sound,
    MicOpened(u64, String),
    MicClosed(u64, Option<String>),
    /// The system's default microphone changed while capture `n` (of the default one) ran: it ended.
    MicDefaultChanged(u64),
    /// The recogniser of load `n` loaded (or not), in this long.
    Loaded(u64, Result<OfflineRecognizer, String>, Duration),
    Installed(Result<(), (String, Vec<InstallCause>)>),
    /// A sentence for N4N0 was transcribed: the loop looks at its priority again.
    Transcribed,
    StdinClosed,
}

fn emit(event: &VoiceEvent) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{}", event.to_line());
    let _ = out.flush();
}

fn path_string(p: PathBuf) -> Option<String> {
    Some(p.to_string_lossy().into_owned())
}

fn load_vad(models: &Path) -> anyhow::Result<VoiceActivityDetector> {
    anyhow::ensure!(models.join(voice::VAD_FILE).is_file(), "{}", orbiters_i18n::tr!("N4N0's speech models are not installed in {folder}", folder = models.display()));
    VoiceActivityDetector::create(
        &VadModelConfig {
            silero_vad: SileroVadModelConfig {
                model: path_string(models.join(voice::VAD_FILE)),
                threshold: 0.5,
                // A sentence ends after this much silence.
                min_silence_duration: 0.6,
                min_speech_duration: 0.25,
                window_size: WINDOW as i32,
                max_speech_duration: LONGEST.as_secs_f32(),
            },
            sample_rate: RATE as i32,
            num_threads: 1,
            provider: Some("cpu".into()),
            ..Default::default()
        },
        LONGEST.as_secs_f32() + 5.0,
    )
    .ok_or_else(|| anyhow::anyhow!("{}", orbiters_i18n::tr("voice activity detection did not load")))
}

fn load_recognizer(models: &Path) -> anyhow::Result<OfflineRecognizer> {
    anyhow::ensure!(voice::installed(models), "{}", orbiters_i18n::tr!("N4N0's speech models are not installed in {folder} (or are damaged)", folder = models.display()));
    let asr = models.join(voice::ASR_DIR);
    let mut config = OfflineRecognizerConfig::default();
    config.model_config.transducer = OfflineTransducerModelConfig {
        encoder: path_string(asr.join("encoder.int8.onnx")),
        decoder: path_string(asr.join("decoder.int8.onnx")),
        joiner: path_string(asr.join("joiner.int8.onnx")),
    };
    config.model_config.tokens = path_string(asr.join("tokens.txt"));
    config.model_config.model_type = Some("nemo_transducer".into());
    config.model_config.num_threads = THREADS;
    config.model_config.provider = Some("cpu".into());
    config.decoding_method = Some("greedy_search".into());
    OfflineRecognizer::create(&config).ok_or_else(|| anyhow::anyhow!("{}", orbiters_i18n::tr("the speech recogniser did not load")))
}

fn transcribe(recognizer: &OfflineRecognizer, samples: &[f32]) -> (String, u32) {
    let started = Instant::now();
    let stream = recognizer.create_stream();
    stream.accept_waveform(RATE as i32, samples);
    recognizer.decode(&stream);
    let text = stream.get_result().map(|r| r.text.trim().to_string()).unwrap_or_default();
    (text, started.elapsed().as_millis() as u32)
}

/// The speech recogniser: loaded when a sentence needs it, let go after [`IDLE_UNLOAD`] without one.
enum Recognizer {
    Unloaded,
    /// Loading on a thread of its own (load number), the sentences meanwhile waiting.
    Loading(u64),
    Ready(Arc<Mutex<OfflineRecognizer>>),
}

/// A sentence to transcribe: for N4N0 (answering listen `listen`), or heard for the wake word.
struct Sentence {
    samples: Vec<f32>,
    for_n4n0: bool,
    listen: u64,
}

struct Mic {
    stop: Arc<AtomicBool>,
    generation: u64,
}

impl Drop for Mic {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// A sentence for N4N0 on its way through the recogniser: counted while it is ([`Worker::follow_priority`]).
struct Final(Arc<AtomicU64>, mpsc::Sender<Input>);

impl Final {
    fn new(finals: &Arc<AtomicU64>, tx: &mpsc::Sender<Input>) -> Self {
        finals.fetch_add(1, Ordering::SeqCst);
        Self(finals.clone(), tx.clone())
    }
}

impl Drop for Final {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
        let _ = self.1.send(Input::Transcribed);
    }
}

struct Listen {
    hold: bool,
    since: Instant,
    /// The service's number for it, given back with its sentence.
    id: u64,
    /// What it heard so far is shown as it comes ([`Worker::partial`]).
    live: bool,
    /// The microphone gave a sound since it started.
    sound: bool,
    /// The service was told that nothing is heard ([`VoiceEvent::Silent`]).
    silent: bool,
}

impl Listen {
    fn new(hold: bool, id: u64, live: bool) -> Self {
        Self { hold, since: Instant::now(), id, live, sound: false, silent: false }
    }
}

// i18n: not shown (inference scheduler and transcript internals)
type DecodeJob = Box<dyn FnOnce() + Send>;
#[derive(Default)]
struct Jobs { pending: Option<(bool, DecodeJob)>, pieces: VecDeque<DecodeJob>, stopped: bool }
struct Decoder(Arc<(Mutex<Jobs>, Condvar)>);
impl Decoder {
    fn new() -> Self {
        let state = Arc::new((Mutex::new(Jobs::default()), Condvar::new()));
        let consumer = state.clone();
        std::thread::spawn(move || loop {
            let job = {
                let (lock, wake) = &*consumer;
                let mut q = lock.lock().unwrap();
                loop {
                    if q.stopped { return; }
                    // What is said to N4N0 comes before what a flow may wait for.
                    if let Some(job) = q.pending.take().map(|p| p.1).or_else(|| q.pieces.pop_front()) { break job; }
                    q = wake.wait(q).unwrap();
                }
            };
            job();
        });
        Self(state)
    }
    fn submit(&self, final_job: bool, job: DecodeJob) {
        let (lock, wake) = &*self.0;
        let mut q = lock.lock().unwrap();
        if final_job || !q.pending.as_ref().is_some_and(|p| p.0) {
            q.pending = Some((final_job, job));
            wake.notify_one();
        }
    }
    /// One of the pieces looked through for the flows' phrases: they wait in order, the oldest going when too many do.
    fn piece(&self, job: DecodeJob) {
        let (lock, wake) = &*self.0;
        let mut q = lock.lock().unwrap();
        while q.pieces.len() >= ear::WAITING_MOST { q.pieces.pop_front(); }
        q.pieces.push_back(job);
        wake.notify_one();
    }
    fn clear(&self) { self.0.0.lock().unwrap().pending = None; }
}
impl Drop for Decoder {
    fn drop(&mut self) {
        let mut q = self.0.0.lock().unwrap(); q.stopped = true; q.pending = None; q.pieces.clear(); self.0.1.notify_one();
    }
}

#[derive(Default)]
struct LiveText { tokens: Vec<(f32, String)> }
impl LiveText {
    fn update(&mut self, start: f32, result: sherpa_onnx::OfflineRecognizerResult) -> String {
        // The first second of an overlapping window supplies context only. Preserve the preceding
        // hypothesis before that boundary; the original full audio gets one final correction.
        let cutoff = if start > 0.0 { start + 1.0 } else { 0.0 };
        if let Some(times) = result.timestamps.filter(|t| !t.is_empty() && t.len() == result.tokens.len()) {
            self.tokens.retain(|(at, _)| *at < cutoff);
            self.tokens.extend(times.into_iter().zip(result.tokens).filter_map(|(at, word)| {
                let at = start + at; (at >= cutoff).then_some((at, word))
            }));
        }
        self.tokens.iter().map(|(_, t)| t.as_str()).collect::<String>().replace('▁', " ").trim().to_string()
    }
}

struct Worker {
    tx: mpsc::Sender<Input>,
    sound: Sound,
    audio_rx: mpsc::Receiver<(u64, Vec<f32>)>,
    /// What of the sound dropped the log has said, and when.
    drops_said: (u64, Instant),
    /// Packets of the current microphone the loop took (for the tests).
    taken: u64,
    decoder: Decoder,
    decode_generation: Arc<AtomicU64>,
    /// Bumped when the wake word is turned off (the Ask page took the microphone): a wake sentence heard before is not
    /// said after.
    wake_generation: Arc<AtomicU64>,
    live: Arc<Mutex<LiveText>>,
    models: Option<PathBuf>,
    vad: Option<VoiceActivityDetector>,
    recognizer: Recognizer,
    loads: u64,
    /// When the recogniser was last needed: it goes after [`IDLE_UNLOAD`] without.
    used_at: Instant,
    /// When free memory was last looked at ([`TIGHT_IDLE`]).
    memory_seen: Instant,
    waiting: VecDeque<Sentence>,
    mic_id: Option<String>,
    mic: Option<Mic>,
    /// When the current microphone opened (none while it is still opening).
    mic_open_at: Option<Instant>,
    /// The last capture thread started.
    mic_generation: u64,
    /// Sentences for N4N0 being transcribed now, and whether this process runs at normal priority ([`Worker::follow_priority`]).
    finals: Arc<AtomicU64>,
    awake: bool,
    /// After a microphone went away or failed: not before this, and how many times in a row.
    reopen_at: Option<Instant>,
    mic_failures: u32,
    wake_word: bool,
    wake_words: Vec<String>,
    listen: Option<Listen>,
    /// The flows' phrases, looked for in what is said; what was heard for them before its last change is nobody's.
    ear: ear::Ear,
    ear_generation: Arc<AtomicU64>,
    /// Sound comes from a file: no microphone is ever opened.
    from_file: bool,
    /// The held sentence so far.
    held: Vec<f32>,
    partial_at: Instant,
    partial_id: Arc<AtomicU64>,
    /// Samples waiting for a whole VAD window.
    pending: Vec<f32>,
    preroll: VecDeque<f32>,
    speaking: bool,
    level: (f32, usize, Option<Instant>),
    /// The models' install under way (this process does nothing else then).
    installing: Option<Arc<Progress>>,
}

impl Worker {
    fn new(tx: mpsc::Sender<Input>) -> Self {
        let (queue, audio_rx) = mpsc::sync_channel(AUDIO_QUEUE);
        let sound = Sound { queue, tx: tx.clone(), told: Default::default(), drops: Default::default() };
        Self {
            tx, sound, audio_rx, decoder: Decoder::new(),
            drops_said: (0, Instant::now()),
            taken: 0,
            decode_generation: Arc::new(AtomicU64::new(0)),
            wake_generation: Arc::new(AtomicU64::new(0)),
            live: Arc::new(Mutex::new(LiveText::default())),
            models: None,
            vad: None,
            recognizer: Recognizer::Unloaded,
            loads: 0,
            used_at: Instant::now(),
            memory_seen: Instant::now(),
            waiting: VecDeque::new(),
            mic_id: None,
            mic: None,
            mic_open_at: None,
            mic_generation: 0,
            finals: Arc::new(AtomicU64::new(0)),
            awake: false,
            reopen_at: None,
            mic_failures: 0,
            wake_word: false,
            wake_words: Vec::new(),
            ear: ear::Ear::default(),
            ear_generation: Arc::new(AtomicU64::new(0)),
            from_file: false,
            listen: None,
            held: Vec::new(),
            partial_at: Instant::now(),
            partial_id: Arc::new(AtomicU64::new(0)),
            pending: Vec::new(),
            preroll: VecDeque::new(),
            speaking: false,
            level: (0.0, 0, None),
            installing: None,
        }
    }

    fn wants_mic(&self) -> bool {
        self.vad.is_some() && !self.from_file && (self.wake_word || self.ear.on() || self.listen.is_some())
    }

    /// Opens the microphone when something listens (unless it failed a moment ago), closes it when nothing does.
    fn follow_mic(&mut self) {
        if self.wants_mic() && self.mic.is_none() {
            if self.reopen_at.is_some_and(|t| Instant::now() < t) {
                return;
            }
            self.mic_generation += 1;
            let generation = self.mic_generation;
            let stop = Arc::new(AtomicBool::new(false));
            let (tx, id, s) = (self.tx.clone(), self.mic_id.clone(), stop.clone());
            let sound = self.sound.clone();
            let _ = std::thread::Builder::new().name("mic".into()).spawn(move || {
                let (ready, mut gaps) = (tx.clone(), Gaps::default());
                // The default microphone is followed: a headset put on (Virtual Desktop, SteamVR, the app's own "When
                // SteamVR starts") is heard from then on. A microphone chosen by name stays that one.
                // In the system's audio class: on time whatever the processor is doing.
                let options = orbiters_audio::Options { rate: Some(voice::SAMPLE_RATE), follow_default: true, buffer: DEVICE_BUFFER, pro_audio: true };
                let result = orbiters_audio::capture_packets(
                    &AudioSource::Mic(id),
                    &options,
                    &s,
                    |name, _| {
                        let _ = ready.send(Input::MicOpened(generation, name.to_string()));
                        Ok(())
                    },
                    |p| {
                        let chunk = gaps.chunk(p);
                        let samples = chunk.len();
                        gaps.taken(sound.offer(generation, chunk, p.frames)?, samples);
                        Ok(())
                    },
                );
                let _ = tx.send(match result {
                    Ok((_, orbiters_audio::Ended::DefaultChanged)) => Input::MicDefaultChanged(generation),
                    Ok((name, orbiters_audio::Ended::Lost(e) | orbiters_audio::Ended::Refused(e))) => {
                        eprintln!("{name}: capture ended early: {e}");
                        Input::MicClosed(generation, None)
                    }
                    Ok((_, orbiters_audio::Ended::Stopped)) => Input::MicClosed(generation, None),
                    Err(e) => Input::MicClosed(generation, Some(format!("{e:#}"))),
                });
            });
            self.mic = Some(Mic { stop, generation });
            self.mic_open_at = None;
        } else if !self.wants_mic() && self.mic.is_some() {
            self.mic = None;
            self.mic_open_at = None;
            emit(&VoiceEvent::Mic { name: None });
            self.forget_sound();
        }
    }

    /// Forgets the sound between sentences (the VAD's state, what waited for it): the microphone closed.
    fn forget_sound(&mut self) {
        self.pending.clear();
        self.preroll.clear();
        self.ear.forget();
        if let Some(vad) = &self.vad {
            vad.reset();
        }
        if std::mem::take(&mut self.speaking) {
            emit(&VoiceEvent::Speech { active: false });
        }
    }

    /// The current capture thread opened its microphone.
    fn mic_opened(&mut self, generation: u64, name: String) {
        if self.mic.as_ref().is_some_and(|m| m.generation == generation) {
            self.mic_failures = 0;
            self.reopen_at = None;
            self.mic_open_at = Some(Instant::now());
            emit(&VoiceEvent::Mic { name: Some(name) });
        }
    }

    /// A capture thread ended: when it is the current one, the microphone went away (unplugged, the endpoint reset)
    /// or failed. It opens again after a pause while something still listens; a sentence waiting for a microphone
    /// that cannot open is answered with nothing.
    fn mic_closed(&mut self, generation: u64, error: Option<String>) {
        if !self.mic.as_ref().is_some_and(|m| m.generation == generation) {
            return;
        }
        self.mic = None;
        self.mic_open_at = None;
        // A sentence held over this microphone ends with what it heard: the next microphone's sound never joins it
        // (verify-n4n0 8; the same as for a new default microphone).
        if error.is_none() && self.listen.as_ref().is_some_and(|l| l.hold || self.speaking) && !self.held.is_empty() {
            let listen = self.listen.take().expect("checked above");
            let held = std::mem::take(&mut self.held);
            self.sentence(held, true, listen.id);
        }
        self.forget_sound();
        emit(&VoiceEvent::Mic { name: None });
        self.mic_failures += 1;
        let pause = REOPEN_FIRST.saturating_mul(1 << (self.mic_failures - 1).min(5)).min(REOPEN_MAX);
        self.reopen_at = Some(Instant::now() + pause);
        if let Some(message) = error {
            let message = orbiters_i18n::tr!("The microphone could not be opened: {error}", error = message);
            emit(&VoiceEvent::Error { message, causes: Vec::new(), load: false });
            // Whoever listened hears nothing: say so instead of waiting.
            if let Some(listen) = self.listen.take() {
                self.held.clear();
                emit(&VoiceEvent::Heard { text: String::new(), for_n4n0: true, seconds: 0.0, decode_ms: 0, listen: listen.id });
            }
        }
    }

    /// The system's default microphone changed under the current capture (of the default one): the new one opens at
    /// once, without the pause of a failure. A sentence under way ends with what the last microphone heard, so no
    /// sentence is made of two microphones' sound; one that heard nothing yet goes on with the new one.
    fn mic_default_changed(&mut self, generation: u64) {
        if !self.mic.as_ref().is_some_and(|m| m.generation == generation) {
            return;
        }
        self.mic = None;
        self.mic_open_at = None;
        if self.listen.as_ref().is_some_and(|l| l.hold || self.speaking) && !self.held.is_empty() {
            let listen = self.listen.take().expect("checked above");
            let held = std::mem::take(&mut self.held);
            self.sentence(held, true, listen.id);
        } else {
            self.held.clear();
        }
        self.forget_sound();
        emit(&VoiceEvent::Mic { name: None });
        self.reopen_at = None;
        self.follow_mic();
    }

    /// Runs `command`; false when the worker should quit.
    fn command(&mut self, command: VoiceCommand) -> bool {
        match command {
            VoiceCommand::Start { models, mic, wake_word, wake_words } => {
                let started = Instant::now();
                match load_vad(&models) {
                    Ok(vad) => {
                        self.vad = Some(vad);
                        emit(&VoiceEvent::Ready { engine: "Parakeet TDT 0.6B v3 (int8, sherpa-onnx)".into() /* i18n: not shown */, load_ms: started.elapsed().as_millis() as u32 });
                    }
                    // The voice detector did not load: the service counts it toward a repair.
                    Err(e) => emit(&VoiceEvent::Error { message: format!("{e:#}"), causes: Vec::new(), load: true }),
                }
                self.models = Some(models);
                self.mic_id = mic;
                self.wake_word = wake_word;
                self.wake_words = wake_words;
                if wake_word {
                    // Sentences will come: the recogniser loads now rather than at the first one.
                    self.need_recognizer();
                }
            }
            VoiceCommand::Mic { mic } => {
                if self.mic_id != mic {
                    self.mic_id = mic;
                    // The old microphone's thread stops; the new one opens below, the models untouched.
                    if self.mic.take().is_some() {
                        self.mic_open_at = None;
                        emit(&VoiceEvent::Mic { name: None });
                        self.forget_sound();
                    }
                    // Another one was chosen because this one heard nothing: it has its own two seconds.
                    if let Some(listen) = self.listen.as_mut() {
                        listen.silent = false;
                        listen.sound = false;
                        listen.since = Instant::now();
                    }
                    self.mic_failures = 0;
                    self.reopen_at = None;
                }
            }
            VoiceCommand::Listen { hold, id, live } => {
                self.decoder.clear(); self.waiting.clear();
                self.decode_generation.fetch_add(1, Ordering::SeqCst);
                self.live = Arc::new(Mutex::new(LiveText::default()));
                // What is said to N4N0 starts no flow.
                self.forget_talk();
                if let Some(vad) = &self.vad {
                    // A fresh sentence: what the VAD was following belongs to before.
                    vad.reset();
                }
                self.pending.clear();
                self.speaking = false;
                self.held = if hold { self.preroll.iter().copied().collect() } else { Vec::new() };
                self.partial_id.store(id, Ordering::Relaxed);
                self.partial_at = Instant::now();
                self.listen = Some(Listen::new(hold, id, live));
                // Someone speaks now: a microphone that failed a moment ago is tried again at once, and the
                // recogniser loads while they speak.
                self.reopen_at = None;
                self.need_recognizer();
            }
            VoiceCommand::Warm => self.need_recognizer(),
            VoiceCommand::Finish => {
                self.partial_id.store(0, Ordering::Relaxed);
                if let Some(listen) = self.listen.take_if(|l| l.hold) {
                    let held = std::mem::take(&mut self.held);
                    self.sentence(held, true, listen.id);
                }
            }
            VoiceCommand::Cancel => {
                self.decoder.clear(); self.waiting.clear();
                self.decode_generation.fetch_add(1, Ordering::SeqCst);
                self.partial_id.store(0, Ordering::Relaxed);
                if self.installing.is_some() {
                    // Stops the install: what was downloaded stays for the next one.
                    return false;
                }
                self.listen = None;
                self.held.clear();
            }
            VoiceCommand::WakeWord { on, words } => {
                if self.wake_word && !on {
                    // What the wake word heard so far is nobody's now.
                    self.wake_generation.fetch_add(1, Ordering::SeqCst);
                    self.waiting.retain(|s| s.for_n4n0);
                }
                self.wake_word = on;
                self.wake_words = words;
            }
            VoiceCommand::Phrases { phrases } => {
                // What was being said is looked through for those it was said to.
                if let Some(piece) = self.ear.finish() {
                    self.piece(piece);
                }
                self.ear.listen_for(phrases);
                self.used_at = Instant::now();
                if self.ear.on() {
                    // Kept from now on: the first word said is not to wait for it.
                    self.need_recognizer();
                }
            }
            VoiceCommand::Install { models, repair } => {
                if self.installing.is_none() {
                    let progress = Arc::new(Progress::new());
                    let (tx, p) = (self.tx.clone(), progress.clone());
                    let _ = std::thread::Builder::new().name("install".into()).spawn(move || {
                        let result = install(&models, repair, &p).map_err(|e| (format!("{e:#}"), causes_of(&e)));
                        let _ = tx.send(Input::Installed(result));
                    });
                    self.installing = Some(progress);
                }
                return true;
            }
            VoiceCommand::Quit => return false,
        }
        self.follow_mic();
        true
    }

    /// The recogniser is needed soon: it starts loading (on a thread of its own) unless it is there or on its way.
    fn need_recognizer(&mut self) {
        self.used_at = Instant::now();
        if !matches!(self.recognizer, Recognizer::Unloaded) {
            return;
        }
        let Some(models) = self.models.clone() else { return };
        self.loads += 1;
        let (load, tx) = (self.loads, self.tx.clone());
        self.recognizer = Recognizer::Loading(load);
        // Said before it starts: a crash while loading (a damaged model) shows in the service's log as such.
        eprintln!("voice: loading the speech recogniser");
        let spawned = std::thread::Builder::new().name("recogniser".into()).spawn(move || {
            let started = Instant::now();
            let result = load_recognizer(&models).map_err(|e| format!("{e:#}"));
            let _ = tx.send(Input::Loaded(load, result, started.elapsed()));
        });
        if spawned.is_err() {
            self.recognizer = Recognizer::Unloaded;
        }
    }

    /// Recogniser load `load` ended: the sentences that waited are transcribed (or answered with nothing).
    fn loaded(&mut self, load: u64, result: Result<OfflineRecognizer, String>, took: Duration) {
        if !matches!(self.recognizer, Recognizer::Loading(n) if n == load) {
            return;
        }
        match result {
            Ok(recognizer) => {
                eprintln!("voice: speech recogniser loaded in {} ms", took.as_millis());
                self.recognizer = Recognizer::Ready(Arc::new(Mutex::new(recognizer)));
                emit(&VoiceEvent::Recognizer { loaded: true });
                self.used_at = Instant::now();
                while let Some(s) = self.waiting.pop_front() {
                    self.decode(s);
                }
                while let Some(piece) = self.ear.waiting.pop_front() {
                    self.piece(piece);
                }
            }
            Err(e) => {
                // Tried again at the next sentence.
                self.recognizer = Recognizer::Unloaded;
                emit(&VoiceEvent::Recognizer { loaded: false });
                let message = orbiters_i18n::tr!("N4N0's speech recogniser did not load: {error}", error = e);
                emit(&VoiceEvent::Error { message, causes: Vec::new(), load: true });
                while let Some(s) = self.waiting.pop_front() {
                    if s.for_n4n0 {
                        emit(&VoiceEvent::Heard { text: String::new(), for_n4n0: true, seconds: 0.0, decode_ms: 0, listen: s.listen });
                    }
                }
            }
        }
    }

    fn audio(&mut self, samples: Vec<f32>) {
        if self.vad.is_none() {
            return;
        }
        if let Some(listen) = self.listen.as_mut() {
            if !listen.sound && samples.iter().any(|s| s.abs() > SOUND) {
                listen.sound = true;
                if std::mem::take(&mut listen.silent) {
                    emit(&VoiceEvent::Silent { listen: listen.id, silent: false });
                }
            }
            let (sum, n, at) = &mut self.level;
            *sum += samples.iter().map(|s| s * s).sum::<f32>();
            *n += samples.len();
            if at.is_none_or(|t| t.elapsed() >= Duration::from_millis(100)) && *n > 0 {
                // RMS on a speech-friendly scale: a normal voice around 0.5.
                let rms = (*sum / *n as f32).sqrt();
                emit(&VoiceEvent::Level { level: (rms * 6.0).min(1.0) });
                *at = Some(Instant::now());
                (*sum, *n) = (0.0, 0);
            }
        }
        if self.listen.as_ref().is_some_and(|l| l.hold || self.speaking) && self.held.len() < LONGEST.as_secs() as usize * RATE {
            self.held.extend_from_slice(&samples);
            self.partial();
        }
        if self.listen.as_ref().is_some_and(|l| l.hold) {
            return;
        }
        self.preroll.extend(samples.iter().copied());
        let excess = self.preroll.len().saturating_sub(PREROLL);
        self.preroll.drain(..excess);
        self.pending.extend_from_slice(&samples);
        let mut segments = Vec::new();
        let speaking = {
            let vad = self.vad.as_ref().expect("checked above");
            while self.pending.len() >= WINDOW {
                vad.accept_waveform(&self.pending[..WINDOW]);
                self.pending.drain(..WINDOW);
                while !vad.is_empty() {
                    if let Some(segment) = vad.front() {
                        segments.push(segment.samples().to_vec());
                    }
                    vad.pop();
                }
            }
            vad.detected()
        };
        if speaking != self.speaking {
            self.speaking = speaking;
            emit(&VoiceEvent::Speech { active: speaking });
            if speaking && self.listen.is_some() {
                self.held = self.preroll.iter().copied().collect();
            }
            if speaking && (self.wake_word || self.ear.on()) {
                // A sentence starts: the recogniser loads while it goes on.
                self.need_recognizer();
            }
        }
        // The flows' phrases: with them, the wake word is looked for in the same words.
        let mine = self.listen.is_none() && self.ear.on();
        if mine {
            if let Some(piece) = self.ear.sound(&samples, speaking, self.wake_word) {
                self.piece(piece);
            }
        }
        for segment in segments {
            if let Some(listen) = self.listen.take_if(|l| !l.hold) {
                self.sentence(segment, true, listen.id);
                self.follow_mic();
            } else if self.wake_word && !mine {
                self.sentence(segment, false, 0);
            }
        }
    }

    /// What was heard for the flows until now is nobody's.
    fn forget_talk(&mut self) {
        self.ear_generation.fetch_add(1, Ordering::SeqCst);
        self.ear.forget();
    }

    /// A piece of what is said, for the flows' phrases: recognised now, or once the recogniser has loaded.
    fn piece(&mut self, piece: ear::Piece) {
        self.used_at = Instant::now();
        let Recognizer::Ready(recognizer) = &self.recognizer else {
            self.ear.wait(piece);
            self.need_recognizer();
            return;
        };
        let (recognizer, generation, expected) = (recognizer.clone(), self.ear_generation.clone(), self.ear_generation.load(Ordering::SeqCst));
        let wake_words = self.wake_word.then(|| self.wake_words.clone());
        let (wake_generation, wake_expected) = (self.wake_generation.clone(), self.wake_generation.load(Ordering::SeqCst));
        self.decoder.piece(Box::new(move || {
            if generation.load(Ordering::SeqCst) == expected {
                let wake_words = wake_words.filter(|_| wake_generation.load(Ordering::SeqCst) == wake_expected);
                piece.recognise(&recognizer.lock().unwrap(), wake_words.as_deref());
            }
        }));
    }

    /// A whole sentence: transcribed now, or once the recogniser has loaded.
    fn sentence(&mut self, samples: Vec<f32>, for_n4n0: bool, listen: u64) {
        if for_n4n0 {
            self.partial_id.store(0, Ordering::Relaxed);
            emit(&VoiceEvent::Finalizing { listen });
        }
        // Less than a quarter of a second holds no word.
        if samples.len() < RATE / 4 {
            if for_n4n0 {
                emit(&VoiceEvent::Heard { text: String::new(), for_n4n0, seconds: samples.len() as f32 / RATE as f32, decode_ms: 0, listen });
            }
            return;
        }
        let sentence = Sentence { samples, for_n4n0, listen };
        if matches!(self.recognizer, Recognizer::Ready(_)) {
            self.decode(sentence);
            return;
        }
        // Latest sentence only, including while models load.
        if !for_n4n0 && self.waiting.iter().any(|s| s.for_n4n0) { return; }
        self.waiting.clear();
        self.waiting.push_back(sentence);
        self.need_recognizer();
    }

    /// Transcribes a sentence and says it. One heard for the wake word that is long is transcribed for its start
    /// first, and whole only when that start holds a wake word (the others are nobody's business).
    fn decode(&mut self, s: Sentence) {
        let Recognizer::Ready(recognizer) = &self.recognizer else { return };
        self.used_at = Instant::now();
        let recognizer = recognizer.clone();
        let wake_words = self.wake_words.clone();
        // Final decode also runs away from the audio/VAD loop. The single recognizer serializes inference.
        let generation = self.decode_generation.clone();
        let expected = generation.load(Ordering::SeqCst);
        let wake_generation = self.wake_generation.clone();
        let wake_expected = wake_generation.load(Ordering::SeqCst);
        let stale = move || generation.load(Ordering::SeqCst) != expected || (!s.for_n4n0 && wake_generation.load(Ordering::SeqCst) != wake_expected);
        // Counted until its job is done, or let go of undone.
        let counted = s.for_n4n0.then(|| Final::new(&self.finals, &self.tx));
        self.decoder.submit(s.for_n4n0, Box::new(move || {
            let _counted = counted;
            if stale() { return; }
            let recognizer = recognizer.lock().unwrap();
            let seconds = s.samples.len() as f32 / RATE as f32;
            if !s.for_n4n0 && !wake_words.is_empty() && s.samples.len() > PREFIX {
                let (start, _) = transcribe(&recognizer, &s.samples[..PREFIX]);
                if orbiters_n4n0_core::wake::command(&start, &wake_words).is_none() { return; }
            }
            let (text, decode_ms) = transcribe(&recognizer, &s.samples);
            if !stale() {
                emit(&VoiceEvent::Heard { text, for_n4n0: s.for_n4n0, seconds, decode_ms, listen: s.listen });
            }
        }));
    }

    /// One running job and one replaceable pending snapshot; an active final has priority.
    fn partial(&mut self) {
        if self.held.len() < RATE || self.partial_at.elapsed() < Duration::from_millis(1000) { return; }
        // Nobody reads it (a listen outside the Ask page): only the whole sentence is transcribed.
        if !self.listen.as_ref().is_some_and(|l| l.live) { return; }
        let Recognizer::Ready(recognizer) = &self.recognizer else { return };

        self.partial_at = Instant::now();
        let start = self.held.len().saturating_sub(RATE * 6);
        let (recognizer, samples) = (recognizer.clone(), self.held[start..].to_vec());
        let live = self.live.clone();
        let listen = self.listen.as_ref().unwrap().id;
        let current = self.partial_id.clone();
        self.decoder.submit(false, Box::new(move || {
            if current.load(Ordering::Relaxed) == listen {
                let recognizer = recognizer.lock().unwrap();
                let stream = recognizer.create_stream();
                stream.accept_waveform(RATE as i32, &samples);
                recognizer.decode(&stream);
                if current.load(Ordering::Relaxed) == listen {
                    if let Some(result) = stream.get_result() {
                        let text = live.lock().unwrap().update(start as f32 / RATE as f32, result);
                        if !text.is_empty() { emit(&VoiceEvent::Provisional { listen, text }); }
                    }
                }
            }
        }));
    }

    /// Takes the microphone's packets waiting for the loop, at most `most`: those of the current capture are heard,
    /// those of one being replaced dropped. How many were taken.
    fn take_audio(&mut self, most: usize) -> usize {
        self.sound.told.store(false, Ordering::SeqCst);
        let mut taken = 0;
        while taken < most {
            let Ok((generation, samples)) = self.audio_rx.try_recv() else { break };
            taken += 1;
            if self.mic.as_ref().is_some_and(|m| m.generation == generation) {
                self.taken += 1;
                self.audio(samples);
            }
        }
        if taken == most {
            // More may wait: at the next pass.
            self.sound.tell();
        }
        taken
    }

    /// When something is to be done whatever comes (see [`Worker::tick`]).
    fn due(&self) -> Option<Instant> {
        if let Some(progress) = &self.installing {
            return Some(Instant::now() + STALL.saturating_sub(progress.idle_for()));
        }
        let reopen = (self.wants_mic() && self.mic.is_none()).then(|| self.reopen_at.unwrap_or_else(Instant::now));
        let unload = self.idle().then(|| (self.used_at + IDLE_UNLOAD).min((self.used_at + TIGHT_IDLE).max(self.memory_seen + MEMORY_EVERY)));
        let listen = self.listen.as_ref().map(|l| if l.hold || self.speaking { l.since + LONGEST } else { self.hears_since(l) + NO_SPEECH });
        [reopen, unload, listen, self.silent_at()].into_iter().flatten().min()
    }

    /// When `listen` could first hear: its start, or the microphone's opening after it.
    fn hears_since(&self, listen: &Listen) -> Instant {
        self.mic_open_at.map_or(listen.since, |open| open.max(listen.since))
    }

    /// When the person is told that nothing is heard, unless something is before.
    fn silent_at(&self) -> Option<Instant> {
        let listen = self.listen.as_ref().filter(|l| !l.sound && !l.silent)?;
        self.mic_open_at.map(|_| self.hears_since(listen) + SILENT_AFTER)
    }

    /// While someone talks to N4N0 (a sentence listened to, waited for or being transcribed) this process runs as any other does; the rest
    /// of the time below: VRChat comes first. Below normal all along, other programs taking the whole processor left it nothing (batch 1235:
    /// 27 s to load the recogniser, 2.7 s otherwise).
    fn follow_priority(&mut self) {
        let awake = self.listen.is_some() || self.waiting.iter().any(|s| s.for_n4n0) || self.finals.load(Ordering::SeqCst) > 0;
        if awake != self.awake {
            self.awake = awake;
            normal_priority(awake);
        }
    }

    /// The recogniser is there for nothing.
    fn idle(&self) -> bool {
        matches!(self.recognizer, Recognizer::Ready(_)) && !self.ear.on() && self.listen.is_none() && self.waiting.is_empty() && !self.speaking
    }

    /// One pass of the worker's loop: a command or a message (waited for until something is due), the microphone's packets
    /// (up to `most`), the deadlines. False when the worker should quit.
    fn pass(&mut self, rx: &mpsc::Receiver<Input>, most: usize) -> bool {
        let input = match self.due() {
            Some(due) => rx.recv_timeout(due.saturating_duration_since(Instant::now()).max(LEAST_WAIT)),
            None => rx.recv().map_err(Into::into),
        };
        match input {
            Ok(Input::Sound) => {}
            Ok(Input::Command(c)) => {
                if !self.command(c) {
                    return false;
                }
            }
            Ok(Input::MicOpened(generation, name)) => self.mic_opened(generation, name),
            Ok(Input::MicClosed(generation, error)) => self.mic_closed(generation, error),
            Ok(Input::MicDefaultChanged(generation)) => self.mic_default_changed(generation),
            Ok(Input::Loaded(load, result, took)) => self.loaded(load, result, took),
            Ok(Input::Installed(result)) => {
                match result {
                    Ok(()) => emit(&VoiceEvent::Installed),
                    Err((e, causes)) => {
                        let message = orbiters_i18n::tr!("Could not install N4N0's speech models: {error}", error = e);
                        emit(&VoiceEvent::Error { message, causes, load: false })
                    }
                }
                return false;
            }
            Ok(Input::StdinClosed) => return false,
            Ok(Input::Transcribed) => {}
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return false,
        }
        self.take_audio(most);
        let on = self.tick();
        self.follow_priority();
        on
    }

    /// Says in the log, at most once a minute, how much sound the loop's queue dropped since it last said.
    fn say_drops(&mut self) {
        let packets = self.sound.drops.packets.load(Ordering::Relaxed);
        if packets > self.drops_said.0 && self.drops_said.1.elapsed() >= DROPS_SAID_EVERY {
            let frames = self.sound.drops.frames.load(Ordering::Relaxed);
            eprintln!("voice: the microphone's queue was full: {} packets dropped ({frames} frames in all)", packets - self.drops_said.0);
            self.drops_said = (packets, Instant::now());
        }
    }

    /// A sentence for N4N0 that never started, or went on too long; a microphone due to open again; a recogniser
    /// idle long enough to go. False when the install stalled (the worker then quits).
    fn tick(&mut self) -> bool {
        self.say_drops();
        if let Some(progress) = &self.installing {
            if progress.idle_for() > STALL {
                emit(&VoiceEvent::Error {
                    message: orbiters_i18n::tr("The download of N4N0's speech models stalled (nothing came for a minute). Try again: it goes on from where it stopped.").into(),
                    causes: vec![InstallCause::Stalled],
                    load: false,
                });
                return false;
            }
            return true;
        }
        if self.wants_mic() && self.mic.is_none() {
            self.follow_mic();
        }
        if self.idle() {
            let idle = self.used_at.elapsed();
            let tight = idle >= TIGHT_IDLE && self.memory_seen.elapsed() >= MEMORY_EVERY && {
                self.memory_seen = Instant::now();
                memory_tight(free_memory())
            };
            if idle >= IDLE_UNLOAD || tight {
                // About 700 MB back to VRChat until the next sentence.
                if matches!(self.recognizer, Recognizer::Ready(_)) {
                    emit(&VoiceEvent::Recognizer { loaded: false });
                }
                self.recognizer = Recognizer::Unloaded;
                eprintln!("voice: speech recogniser let go after {} s idle{}", idle.as_secs(), if tight { ", memory tight" } else { "" });
            }
        }
        if self.silent_at().is_some_and(|at| Instant::now() >= at) {
            let listen = self.listen.as_mut().expect("silent_at has one");
            listen.silent = true;
            emit(&VoiceEvent::Silent { listen: listen.id, silent: true });
        }
        let Some(listen) = &self.listen else { return true };
        let waited = if listen.hold || self.speaking { listen.since } else { self.hears_since(listen) }.elapsed();
        if listen.hold {
            if waited > LONGEST {
                let id = listen.id;
                self.listen = None;
                let held = std::mem::take(&mut self.held);
                self.sentence(held, true, id);
                self.follow_mic();
            }
        } else if (waited > NO_SPEECH && !self.speaking) || waited > LONGEST {
            let id = listen.id;
            self.listen = None;
            if waited > LONGEST && !self.held.is_empty() {
                let samples = std::mem::take(&mut self.held);
                self.sentence(samples, true, id);
            } else {
                self.partial_id.store(0, Ordering::Relaxed);
                emit(&VoiceEvent::Heard { text: String::new(), for_n4n0: true, seconds: 0.0, decode_ms: 0, listen: id });
            }
            self.follow_mic();
        }
        true
    }
}

/// An install's progress for the service, and when it last moved (the stall watchdog's clock).
struct Progress {
    started: Instant,
    /// Bytes downloaded (or found already downloaded) of [`voice::DOWNLOAD_BYTES`].
    done: AtomicU64,
    /// When something last moved, in ms after `started`.
    moved: AtomicU64,
    shown: AtomicI32,
}

impl Progress {
    fn new() -> Self {
        Self { started: Instant::now(), done: AtomicU64::new(0), moved: AtomicU64::new(0), shown: AtomicI32::new(-1) }
    }

    fn moved(&self) {
        self.moved.store(self.started.elapsed().as_millis() as u64, Ordering::Relaxed);
    }

    fn idle_for(&self) -> Duration {
        self.started.elapsed().saturating_sub(Duration::from_millis(self.moved.load(Ordering::Relaxed)))
    }

    fn show(&self, fraction: f32) {
        let percent = (fraction.clamp(0.0, 1.0) * 100.0).round() as i32;
        if self.shown.swap(percent, Ordering::Relaxed) != percent {
            emit(&VoiceEvent::Installing { fraction: fraction.clamp(0.0, 1.0) });
        }
    }

    /// `n` more bytes downloaded (negative: counted again from the start). Only the install's thread counts.
    fn add(&self, n: i64) {
        let done = self.done.load(Ordering::Relaxed).saturating_add_signed(n);
        self.done.store(done, Ordering::Relaxed);
        self.moved();
        self.show(DOWNLOAD_SHARE * (done as f64 / voice::DOWNLOAD_BYTES as f64).min(1.0) as f32);
    }

    /// Unpacking, `fraction` of it done.
    fn unpacking(&self, fraction: f32) {
        self.moved();
        self.show(DOWNLOAD_SHARE + (1.0 - DOWNLOAD_SHARE) * fraction.min(1.0));
    }
}

fn file_size(p: &Path) -> Option<u64> {
    std::fs::metadata(p).ok().filter(|m| m.is_file()).map(|m| m.len())
}

/// A client for the models: HTTPS only (GitHub sends them on to its own storage, over HTTPS too), but for the development
/// server's mirror on this computer, which is never followed elsewhere (no redirects over plain HTTP). An answer must come
/// within `silent`; the body's reads have no overall time limit (a slow line may take an hour), only one for each byte
/// ([`download`]).
fn download_agent(url: &str, silent: Duration) -> ureq::Agent {
    let local = ["http://127.0.0.1:", "http://localhost:"].iter().any(|p| url.starts_with(p));
    let config = ureq::Agent::config_builder().tls_config(orbiters_core::http_tls()).https_only(!local).timeout_connect(Some(Duration::from_secs(20))).timeout_recv_response(Some(silent));
    let config = if local { config.max_redirects(0) } else { config };
    config.build().new_agent()
}

/// Reads `reader` on a thread of its own, in chunks (an empty one at its end), so that a read that never returns (a server
/// silent without closing) can be left: that thread then ends when the server closes, at its next chunk (nobody takes it),
/// or with the worker.
fn pumped(mut reader: impl Read + Send + 'static) -> mpsc::Receiver<std::io::Result<Vec<u8>>> {
    let (tx, rx) = mpsc::sync_channel(4);
    let _ = std::thread::Builder::new().name("download".into()).spawn(move || loop {
        let mut buf = vec![0u8; 256 * 1024];
        match reader.read(&mut buf) {
            Ok(0) => {
                let _ = tx.send(Ok(Vec::new()));
                return;
            }
            Ok(n) => {
                buf.truncate(n);
                if tx.send(Ok(buf)).is_err() {
                    return;
                }
            }
            Err(e) => {
                let _ = tx.send(Err(e));
                return;
            }
        }
    });
    rx
}

/// Why an install failed: the causes the app reports (one per source tried) and the words shown to the person.
#[derive(Debug)]
struct Failed {
    causes: Vec<InstallCause>,
    shown: String,
}

impl std::fmt::Display for Failed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.shown)
    }
}

impl std::error::Error for Failed {}

impl Failed {
    fn disk(e: std::io::Error) -> Self {
        let shown = orbiters_i18n::tr!("the models could not be written to the disk ({error}). Check that there is space free and try again.", error = e);
        Failed { causes: vec![InstallCause::Disk { code: e.raw_os_error() }], shown }
    }

    /// The same, of the system's error number `code` (lost when an error is wrapped again).
    fn with_code(mut self, code: Option<i32>) -> Self {
        self.causes = vec![InstallCause::Disk { code }];
        self
    }
}

impl From<std::io::Error> for Failed {
    fn from(e: std::io::Error) -> Self {
        Failed::disk(e)
    }
}

/// The causes an install's error carries (an error of no known cause: [`InstallCause::Other`]).
fn causes_of(e: &anyhow::Error) -> Vec<InstallCause> {
    e.chain()
        .find_map(|c| c.downcast_ref::<Failed>().map(|f| f.causes.clone()))
        .or_else(|| e.chain().find_map(|c| c.downcast_ref::<std::io::Error>()).map(|io| vec![InstallCause::Disk { code: io.raw_os_error() }]))
        .unwrap_or_else(|| vec![InstallCause::Other])
}

/// What the person reads when every source failed, from the causes (one per source, in the order tried).
fn shown_for(causes: &[InstallCause]) -> String {
    use orbiters_i18n::tr;
    // A server that sends other bytes than the pinned ones is the one to explain: the others only failed to answer.
    let other_file = causes.iter().find_map(|c| match c {
        InstallCause::Size { expected, actual, .. } => Some(match actual {
            Some(actual) => tr!("the speech models on the download servers are not the ones this version of Orbiters - N4N0 knows ({actual} bytes instead of {expected}), so nothing was installed. Update Orbiters - N4N0, or try again later.", actual = actual, expected = expected),
            None => tr!("the speech models on the download servers are larger than the {expected} bytes this version of Orbiters - N4N0 knows, so nothing was installed. Update Orbiters - N4N0, or try again later.", expected = expected),
        }),
        InstallCause::Digest { .. } => Some(tr("the speech models on the download servers are not the ones this version of Orbiters - N4N0 knows (their content differs), so nothing was installed. Update Orbiters - N4N0, or try again later.").to_string()),
        _ => None,
    });
    if let Some(shown) = other_file {
        return shown;
    }
    match causes.last() {
        Some(InstallCause::Http { status, .. }) => tr!("the download servers did not send the speech models (HTTP {status}). Try again later.", status = status),
        // Nothing came from any of them: no connection.
        Some(InstallCause::Network { .. } | InstallCause::Silent { .. })
            if causes.iter().all(|c| matches!(c, InstallCause::Network { have: 0, .. } | InstallCause::Silent { have: 0, .. })) =>
        {
            tr("the download servers could not be reached. Check the internet connection and try again.").to_string()
        }
        Some(InstallCause::Network { have, expected, .. } | InstallCause::Silent { have, expected, .. }) => tr!("the download stopped at {have} of {expected} bytes. Try again: it goes on from there.", have = have, expected = expected),
        _ => tr("the download failed. Try again later.").to_string(),
    }
}

/// Downloads what is missing or damaged in `models` (all of it with `repair`): Silero VAD, then Parakeet's archive,
/// unpacked in place. Each comes from Orbiters' copy first, the publisher's next ([`voice::Model::sources`]), and must be
/// the pinned bytes wherever it came from; a download goes on from where an earlier one stopped. Files land under a
/// temporary name first and are flushed to the disk before they take their place, so a cut install is never taken for models.
fn install(models: &Path, repair: bool, progress: &Progress) -> anyhow::Result<()> {
    std::fs::create_dir_all(models).map_err(Failed::disk)?;
    progress.moved();
    let mirror = voice::mirror();
    let damaged = voice::damaged(models);
    // An unpacking cut by a crash or the app's end: what it left is of no use (one install runs at a time).
    let _ = std::fs::remove_dir_all(models.join(format!("{}.part", voice::ASR_DIR)));
    let vad = models.join(voice::VAD_FILE);
    if repair || damaged.iter().any(|f| f == voice::VAD_FILE) {
        let part = models.join(format!("{}.part", voice::VAD_FILE));
        fetch(&voice::VAD_MODEL, &mirror, &part, progress)?;
        let _ = std::fs::remove_file(&vad);
        orbiters_core::rename_retrying(&part, &vad).map_err(Failed::disk)?;
    } else {
        progress.add(voice::VAD.size as i64);
    }
    // Downloads of another pin (the archive of before, a cut download of a file now refused) are of no use.
    let archive = models.join(format!("{}.part", voice::ASR_MODEL.mirror_file));
    forget_other_archives(models, &archive);
    if repair || damaged.iter().any(|f| f.starts_with(voice::ASR_DIR)) {
        fetch(&voice::ASR_MODEL, &mirror, &archive, progress)?;
        let unpack = models.join(format!("{}.part", voice::ASR_DIR));
        unpack_or_keep(&archive, &unpack, &voice::ASR_SIZES, progress)?;
        let target = models.join(voice::ASR_DIR);
        let _ = std::fs::remove_dir_all(&target);
        orbiters_core::rename_retrying(&unpack, &target).map_err(Failed::disk)?;
        let _ = std::fs::remove_file(&archive);
    }
    let left = voice::damaged(models);
    anyhow::ensure!(left.is_empty(), Failed { causes: vec![InstallCause::Other], shown: orbiters_i18n::tr!("the models are still incomplete ({files})", files = left.join(", ")) });
    progress.unpacking(1.0);
    Ok(())
}

/// Unpacks `archive` into `unpack` ([`unpack_archive`] for the files' `sizes`). What could not be written (a full disk) leaves
/// no half-unpacked folder and keeps the archive, checked already: the next try unpacks it again without downloading a byte.
/// An archive that does not unpack as it should goes.
fn unpack_or_keep(archive: &Path, unpack: &Path, sizes: &[u64; 4], progress: &Progress) -> Result<(), Failed> {
    let Err(e) = unpack_archive(archive, unpack, sizes, progress) else { return Ok(()) };
    let _ = std::fs::remove_dir_all(unpack);
    match e.chain().find_map(|c| c.downcast_ref::<std::io::Error>()) {
        Some(io) => {
            eprintln!("voice: unpacking stopped, the archive is kept: {io}");
            Err(Failed::disk(std::io::Error::new(io.kind(), io.to_string())).with_code(io.raw_os_error()))
        }
        None => {
            let _ = std::fs::remove_file(archive);
            Err(Failed { causes: vec![InstallCause::Archive], shown: format!("{e:#}") })
        }
    }
}

/// Removes the recogniser's archive downloads in `models` other than `keep` (the pinned one's).
fn forget_other_archives(models: &Path, keep: &Path) {
    let Ok(entries) = std::fs::read_dir(models) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let archive = name == "parakeet.tar.bz2.part" || (name.starts_with("sherpa-onnx-nemo-parakeet") && name.ends_with(".tar.bz2.part"));
        if archive && entry.path() != keep {
            eprintln!("voice: a download of another archive goes ({name})");
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Downloads `model` into `to` from each of its sources in turn ([`voice::Model::sources`] with `mirror`) until one sends the
/// pinned bytes. A disk that cannot be written to ends it at once; anything else goes on to the next source.
fn fetch(model: &voice::Model, mirror: &str, to: &Path, progress: &Progress) -> anyhow::Result<()> {
    fetch_within(model, mirror, to, progress, SILENT)
}

/// [`fetch`], each source left after `silent` without a byte.
fn fetch_within(model: &voice::Model, mirror: &str, to: &Path, progress: &Progress, silent: Duration) -> anyhow::Result<()> {
    let mut causes = Vec::new();
    for (source, url) in model.sources(mirror) {
        // Each source has its own time: the watchdog's clock starts again with it.
        progress.moved();
        match download(&download_agent(&url, silent), &url, source, to, model.expected, progress, silent) {
            Ok(()) => {
                if !causes.is_empty() {
                    eprintln!("voice: {} came from {source:?} after: {}", model.mirror_file, orbiters_core::app_log::Plain::plain(&voice::Causes(&causes)));
                    // A source that sent other bytes than the pinned ones (Orbiters' copy damaged, or replaced): the app
                    // reports it once, though the install goes on.
                    let wrong = wrong_bytes(&causes);
                    if !wrong.is_empty() {
                        emit(&VoiceEvent::Recovered { causes: wrong });
                    }
                }
                return Ok(());
            }
            Err(failed) => {
                let disk = failed.causes.iter().any(|c| matches!(c, InstallCause::Disk { .. }));
                eprintln!("voice: {} from {source:?}: {}", model.mirror_file, orbiters_core::app_log::Plain::plain(&voice::Causes(&failed.causes)));
                causes.extend(failed.causes);
                if disk {
                    return Err(anyhow::Error::new(Failed { causes, shown: failed.shown }));
                }
            }
        }
    }
    let shown = shown_for(&causes);
    Err(anyhow::Error::new(Failed { causes, shown }))
}

/// The causes of `causes` that say a source sent other bytes than the pinned ones (another size, or other content).
fn wrong_bytes(causes: &[InstallCause]) -> Vec<InstallCause> {
    causes.iter().filter(|c| matches!(c, InstallCause::Size { .. } | InstallCause::Digest { .. })).cloned().collect()
}

/// Where a part (HTTP 206) starts in the file, as its `Content-Range` says.
fn part_start(response: &ureq::http::Response<ureq::Body>) -> Option<u64> {
    let range = response.headers().get("content-range")?.to_str().ok()?.trim();
    range.strip_prefix("bytes ")?.split(['-', '/']).next()?.trim().parse().ok()
}

/// The size a response says the whole file is: `Content-Range`'s total for a part, `Content-Length` for the whole.
fn announced_size(response: &ureq::http::Response<ureq::Body>, partial: bool) -> Option<u64> {
    let header = |name: &str| response.headers().get(name).and_then(|v| v.to_str().ok()).map(str::trim);
    if partial {
        header("content-range")?.rsplit('/').next()?.parse().ok()
    } else {
        header("content-length")?.parse().ok()
    }
}

/// Downloads `url` into `to` (a temporary file, kept between tries): it goes on from what `to` holds when the server
/// allows it, and must end at `expected`. A server that says the file is of another size is left before anything of it is
/// written; a file that turns out not to be the expected one is deleted.
///
/// A source that answers nothing, or stops sending without closing, for `silent` is left (what came kept). A download that
/// went on from an earlier part and turns out not to be the pinned file is asked once more, whole, from the same source,
/// before that source is blamed: the earlier part may be what was wrong.
fn download(agent: &ureq::Agent, url: &str, source: Source, to: &Path, expected: voice::Expected, progress: &Progress, silent: Duration) -> Result<(), Failed> {
    match download_once(agent, url, source, to, expected, progress, silent)? {
        None => Ok(()),
        Some(_) => {
            eprintln!("voice: {}: other content after going on from an earlier part: asked again whole", to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
            match download_once(agent, url, source, to, expected, progress, silent)? {
                None => Ok(()),
                Some(failed) => Err(failed),
            }
        }
    }
}

/// One request of [`download`]: `Ok(Some(..))` when it went on from an earlier part and the whole is not the pinned file
/// (deleted then: [`download`] asks again, whole), with what it would say.
fn download_once(agent: &ureq::Agent, url: &str, source: Source, to: &Path, expected: voice::Expected, progress: &Progress, silent: Duration) -> Result<Option<Failed>, Failed> {
    let name = to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    // What a report names: the model's file there (never the folder it is downloaded to) and the server.
    let file = url.rsplit('/').next().unwrap_or_default().split(['?', '#']).next().unwrap_or_default().to_string();
    let host = InstallCause::host_of(url);
    let mut have = file_size(to).unwrap_or(0);
    if have > expected.size {
        std::fs::remove_file(to)?;
        have = 0;
    }
    let mut hasher = Sha256::new();
    // What this try added to the progress: a source that fails takes it back (the next one counts what it has again).
    let added = std::cell::Cell::new(0i64);
    let add = |n: i64| {
        added.set(added.get() + n);
        progress.add(n);
    };
    let uncount = || progress.add(-added.replace(0));
    if have > 0 {
        // What came before counts, hashed again: the hash covers the whole file.
        let mut file = std::fs::File::open(to)?.take(have);
        let mut buf = vec![0u8; 1 << 20];
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
            add(n as i64);
        }
        // A whole file from an earlier try that is not the pinned one (a try cut between its last byte and its check): it
        // goes, and this source sends it again. Never blamed on this source.
        if have == expected.size && expected.sha256.is_some_and(|pinned| format!("{:x}", hasher.clone().finalize()) != pinned) {
            eprintln!("voice: {name}: an earlier download of other content goes");
            std::fs::remove_file(to)?;
            uncount();
            hasher = Sha256::new();
            have = 0;
        }
    }
    let network = |have: u64| {
        uncount();
        let cause = InstallCause::Network { file: file.clone(), host: host.clone(), source, have, expected: expected.size };
        let shown = shown_for(std::slice::from_ref(&cause));
        Failed { causes: vec![cause], shown }
    };
    let quiet = |have: u64| {
        uncount();
        let cause = InstallCause::Silent { file: file.clone(), host: host.clone(), source, have, expected: expected.size };
        let shown = shown_for(std::slice::from_ref(&cause));
        Failed { causes: vec![cause], shown }
    };
    let size_mismatch = |actual: Option<u64>| InstallCause::Size { file: file.clone(), host: host.clone(), source, expected: expected.size, actual };
    // Whether this request goes on from an earlier part (a wrong whole is then asked again: [`download`]).
    let mut joined = false;
    if have < expected.size {
        let mut request = agent.get(url);
        if have > 0 {
            request = request.header("Range", &format!("bytes={have}-"));
        }
        let response = match request.call() {
            Ok(r) => r,
            Err(ureq::Error::StatusCode(status)) => {
                uncount();
                return Err(Failed {
                    causes: vec![InstallCause::Http { file: file.clone(), host: host.clone(), source, status }],
                    shown: orbiters_i18n::tr!("the download servers did not send the speech models (HTTP {status}). Try again later.", status = status),
                });
            }
            Err(ureq::Error::Timeout(_)) => return Err(quiet(have)),
            Err(_) => return Err(network(have)),
        };
        let status = response.status().as_u16();
        if status != 200 && status != 206 {
            uncount();
            return Err(Failed {
                causes: vec![InstallCause::Http { file: file.clone(), host: host.clone(), source, status }],
                shown: orbiters_i18n::tr!("the download servers did not send the speech models (HTTP {status}). Try again later.", status = status),
            });
        }
        let resumed = have > 0 && status == 206;
        joined = resumed;
        // A part must start where it was asked to; one that does not cannot be joined to what came before.
        if resumed && part_start(&response) != Some(have) {
            drop(response);
            std::fs::remove_file(to)?;
            return Err(network(0));
        }
        // Of another size than the pinned file: nothing of it is taken (what came before from elsewhere stays).
        if let Some(size) = announced_size(&response, resumed).filter(|size| *size != expected.size) {
            uncount();
            let cause = size_mismatch(Some(size));
            let shown = shown_for(std::slice::from_ref(&cause));
            return Err(Failed { causes: vec![cause], shown });
        }
        if have > 0 && !resumed {
            // The server sends it whole: from the start.
            uncount();
            hasher = Sha256::new();
            have = 0;
        }
        let file_out = std::fs::OpenOptions::new().create(true).write(true).append(resumed).truncate(!resumed).open(to)?;
        let mut out = std::io::BufWriter::with_capacity(1 << 20, file_out);
        // At most what is left, and a byte more to see a larger file.
        let chunks = pumped(response.into_body().into_with_config().limit(expected.size - have + 1).reader());
        let mut longer = false;
        loop {
            let chunk = match chunks.recv_timeout(silent) {
                Ok(Ok(chunk)) => chunk,
                // The body went past what is left: it is longer than the pinned file.
                Ok(Err(_)) if have >= expected.size => {
                    longer = true;
                    break;
                }
                // Cut, or silent with the connection open: what came is written and kept for the next source (a disk that
                // cannot take it is said as such).
                Ok(Err(_)) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                    out.flush()?;
                    return Err(network(have));
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    out.flush()?;
                    eprintln!("voice: {name}: nothing came for {} s at {have} bytes", silent.as_secs());
                    return Err(quiet(have));
                }
            };
            let n = chunk.len();
            if n == 0 {
                break;
            }
            if have + n as u64 > expected.size {
                longer = true;
                break;
            }
            have += n as u64;
            hasher.update(&chunk);
            out.write_all(&chunk)?;
            add(n as i64);
        }
        if longer {
            drop(out);
            let _ = std::fs::remove_file(to);
            uncount();
            let cause = size_mismatch(None);
            let shown = shown_for(std::slice::from_ref(&cause));
            return Err(Failed { causes: vec![cause], shown });
        }
        out.into_inner().map_err(|e| e.into_error())?.sync_all()?;
    }
    if have != expected.size {
        return Err(network(have));
    }
    let digest = format!("{:x}", hasher.finalize());
    eprintln!("voice: {name}: {have} bytes, SHA-256 {digest}");
    if let Some(pinned) = expected.sha256 {
        if digest != pinned {
            let _ = std::fs::remove_file(to);
            uncount();
            let cause = InstallCause::Digest { file: file.clone(), host: host.clone(), source, size: have };
            let shown = shown_for(std::slice::from_ref(&cause));
            let failed = Failed { causes: vec![cause], shown };
            return if joined { Ok(Some(failed)) } else { Err(failed) };
        }
    }
    Ok(None)
}

/// Unpacks the recogniser's own files from `archive` into `into`: regular files of their size, flattened, each flushed
/// to the disk. An entry that would land outside the archive's folder, or any link, refuses the whole archive.
fn unpack_archive(archive: &Path, into: &Path, sizes: &[u64; 4], progress: &Progress) -> anyhow::Result<()> {
    let _ = std::fs::remove_dir_all(into);
    std::fs::create_dir_all(into)?;
    let total: u64 = sizes.iter().sum();
    let mut written = 0u64;
    let mut found = [false; voice::ASR_FILES.len()];
    let mut tar = tar::Archive::new(bzip2::read::BzDecoder::new(std::io::BufReader::new(std::fs::File::open(archive)?)));
    for entry in tar.entries()? {
        let mut entry = entry?;
        let path = entry.path()?.into_owned();
        anyhow::ensure!(
            path.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir)),
            "{}",
            orbiters_i18n::tr!("the archive holds a path outside its folder ({path}): refused", path = path.display())
        );
        let kind = entry.header().entry_type();
        anyhow::ensure!(!kind.is_symlink() && !kind.is_hard_link(), "{}", orbiters_i18n::tr!("the archive holds a link ({path}): refused", path = path.display()));
        let parts: Vec<String> =
            path.components().filter_map(|c| if let Component::Normal(p) = c { Some(p.to_string_lossy().into_owned()) } else { None }).collect();
        let name = match parts.as_slice() {
            [dir, name] if dir == voice::ASR_DIR => name.clone(),
            [name] => name.clone(),
            _ => continue,
        };
        let Some(index) = voice::ASR_FILES.iter().position(|f| *f == name) else { continue };
        anyhow::ensure!(kind.is_file(), "{}", orbiters_i18n::tr!("{name} is not a file in the archive", name = name));
        let size = sizes[index];
        anyhow::ensure!(entry.size() == size, "{}", orbiters_i18n::tr!("{name} is {found} bytes in the archive, not the {size} Orbiters knows", name = name, found = entry.size(), size = size));
        anyhow::ensure!(!found[index], "{}", orbiters_i18n::tr!("{name} is twice in the archive", name = name));
        let mut file = std::fs::File::create(into.join(&name))?;
        let mut buf = vec![0u8; 256 * 1024];
        let mut left = size;
        let mut limited = (&mut entry).take(size);
        while left > 0 {
            let n = limited.read(&mut buf)?;
            anyhow::ensure!(n > 0, "{}", orbiters_i18n::tr!("{name} is cut short in the archive", name = name));
            #[cfg(test)]
            if tests::DISK_FULL.with(|full| full.get()) {
                // ERROR_DISK_FULL, as Windows says it.
                return Err(std::io::Error::from_raw_os_error(112).into());
            }
            file.write_all(&buf[..n])?;
            left -= n as u64;
            written += n as u64;
            progress.unpacking(written as f32 / total as f32);
        }
        file.sync_all()?;
        found[index] = true;
    }
    anyhow::ensure!(found.iter().all(|f| *f), "{}", orbiters_i18n::tr("the archive lacks some of the recogniser's files"));
    Ok(())
}

fn transcribe_files(files: &[String]) -> anyhow::Result<()> {
    let started = Instant::now();
    let recognizer = load_recognizer(&orbiters_core::paths::models_dir())?;
    println!("models loaded in {} ms", started.elapsed().as_millis());
    for file in files {
        let wave = sherpa_onnx::Wave::read(file).ok_or_else(|| anyhow::anyhow!("cannot read {file}"))?; // i18n: not shown (the `--transcribe` command line, for developers)
        anyhow::ensure!(wave.sample_rate() == RATE as i32, "{file}: {} Hz (16000 needed)", wave.sample_rate()); // i18n: not shown (the `--transcribe` command line, for developers)
        for seconds in [1usize, 2, 4, 6, 8, 12, 20, 30] {
            let count = (seconds * RATE).min(wave.samples().len());
            let (_, ms) = transcribe(&recognizer, &wave.samples()[..count]);
            println!("prefix {count} samples: {ms} ms");
            if count == wave.samples().len() { break; }
        }
        let mut live = LiveText::default();
        for end in (RATE..=wave.samples().len()).step_by(RATE) {
            let start = end.saturating_sub(RATE * 6);
            let now = Instant::now();
            let stream = recognizer.create_stream();
            stream.accept_waveform(RATE as i32, &wave.samples()[start..end]);
            recognizer.decode(&stream);
            if let Some(result) = stream.get_result() {
                let text = live.update(start as f32 / RATE as f32, result);
                println!("live end={} start={} ms={} text={text}", end / RATE, start / RATE, now.elapsed().as_millis());
            }
        }
        let (text, ms) = transcribe(&recognizer, wave.samples());
        println!("{file}: {:.1} s of audio in {ms} ms: {text}", wave.samples().len() as f32 / RATE as f32);
    }
    Ok(())
}

/// What `orbiters-voice hear` listens to, and for.
#[derive(serde::Deserialize)]
struct Hear {
    phrases: Vec<String>,
    #[serde(default)]
    wake_words: Vec<String>,
    files: Vec<PathBuf>,
}

/// Listens to files (16 kHz) as to a microphone, for a flow's phrases: a check of what is heard, how late and at what cost. Each file's sound is
/// given a tenth of a second at a time, as fast as it is recognised, and the events come after the file's own line. No microphone is opened.
fn hear_files(job: &str) -> anyhow::Result<()> {
    let hear: Hear = serde_json::from_str(&std::fs::read_to_string(job)?)?;
    let (tx, rx) = mpsc::channel::<Input>();
    let mut worker = Worker::new(tx);
    worker.from_file = true;
    worker.command(VoiceCommand::Start { models: orbiters_core::paths::models_dir(), mic: None, wake_word: !hear.wake_words.is_empty(), wake_words: hear.wake_words });
    worker.command(VoiceCommand::Phrases { phrases: hear.phrases });
    anyhow::ensure!(worker.vad.is_some(), "no voice detector"); // i18n: not shown (a command line for developers)
    while !matches!(worker.recognizer, Recognizer::Ready(_)) {
        anyhow::ensure!(worker.pass(&rx, AUDIO_PER_PASS) && !matches!(worker.recognizer, Recognizer::Unloaded), "no recogniser"); // i18n: not shown (a command line for developers)
    }
    for file in &hear.files {
        let name = file.to_string_lossy();
        let wave = sherpa_onnx::Wave::read(&name).ok_or_else(|| anyhow::anyhow!("cannot read {name}"))?; // i18n: not shown (a command line for developers)
        anyhow::ensure!(wave.sample_rate() == RATE as i32, "{name}: {} Hz (16000 needed)", wave.sample_rate()); // i18n: not shown (a command line for developers)
        println!("{}", serde_json::json!({ "file": name, "seconds": wave.samples().len() as f32 / RATE as f32 }));
        let quiet = vec![0.0; RATE * 3 / 2];
        for samples in wave.samples().chunks(RATE / 10).chain(quiet.chunks(RATE / 10)) {
            worker.audio(samples.to_vec());
            // The next sound comes once this one was looked through.
            let (done, looked) = mpsc::channel();
            worker.decoder.piece(Box::new(move || { let _ = done.send(()); }));
            let _ = looked.recv();
        }
        worker.forget_sound();
    }
    Ok(())
}

fn main() {
    // The release's version, for the libraries too (orbiters-version says why it is given here).
    orbiters_version::set(env!("ORBITERS_VERSION"));
    orbiters_core::panic_log::install();
    orbiters_core::leave_with_parent();
    // What it reports is written in the language of the app that reads it.
    orbiters_core::settings::Settings::speak_saved_language();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("transcribe") {
        if let Err(e) = transcribe_files(&args[1..]) {
            eprintln!("{e:#}");
            std::process::exit(1);
        }
        return;
    }
    if args.first().map(String::as_str) == Some("hear") {
        if let Err(e) = hear_files(args.get(1).map_or("", String::as_str)) {
            eprintln!("{e:#}");
            std::process::exit(1);
        }
        return;
    }
    let (tx, rx) = mpsc::channel::<Input>();
    let commands = tx.clone();
    let _ = std::thread::Builder::new().name("stdin".into()).spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            match serde_json::from_str::<VoiceCommand>(&line) {
                Ok(c) => {
                    if commands.send(Input::Command(c)).is_err() {
                        return;
                    }
                }
                Err(e) => eprintln!("voice: unreadable command ({} bytes): {e}", line.len()),
            }
        }
        let _ = commands.send(Input::StdinClosed);
    });
    let mut worker = Worker::new(tx);
    while worker.pass(&rx, AUDIO_PER_PASS) {}
    // An install or a recogniser still loading may hold a thread: the process ends here all the same.
    std::process::exit(0);
}

#[cfg(test)]
mod tests {
    use super::*;

    thread_local! {
        /// Unpacking on this thread finds the disk full (a test's).
        pub(super) static DISK_FULL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    /// A worker whose microphone (capture `generation` 1) is "open", without a device: only the loop is exercised.
    fn listening_worker() -> (Worker, mpsc::Receiver<Input>) {
        let (tx, rx) = mpsc::channel();
        let mut worker = Worker::new(tx);
        worker.mic = Some(Mic { stop: Arc::new(AtomicBool::new(false)), generation: 1 });
        (worker, rx)
    }

    #[test]
    fn one_pass_takes_every_packet_waiting_and_none_of_an_old_microphone() {
        // N4N0-5: the loop took one packet a pass; a full queue is emptied by one pass now.
        let (mut worker, rx) = listening_worker();
        let drops = worker.sound.drops.clone();
        for _ in 0..AUDIO_PER_PASS {
            assert!(worker.sound.offer(1, vec![0.0; 160], 160).unwrap());
        }
        assert!(worker.pass(&rx, AUDIO_PER_PASS));
        assert_eq!(worker.taken, AUDIO_PER_PASS as u64, "all that waits in one pass");
        // A packet of the capture being replaced is taken off the queue, not heard.
        worker.sound.offer(0, vec![0.0; 160], 160).unwrap();
        worker.sound.offer(1, vec![0.0; 160], 160).unwrap();
        assert!(worker.pass(&rx, AUDIO_PER_PASS));
        assert_eq!(worker.taken, AUDIO_PER_PASS as u64 + 1);
        // A full queue drops, and counts what it dropped.
        for i in 0..AUDIO_QUEUE + 3 {
            assert_eq!(worker.sound.offer(1, vec![0.0; 160], 160).unwrap(), i < AUDIO_QUEUE);
        }
        assert_eq!((drops.packets.load(Ordering::Relaxed), drops.frames.load(Ordering::Relaxed)), (3, 480));
    }

    /// Runs the loop against a stand-in microphone sending `chunks` packets 10 ms apart, as WASAPI's shared mode does;
    /// the loop takes at most `most` packets a pass. What was dropped.
    fn loop_drops(most: usize, chunks: u64) -> (u64, u64) {
        let (mut worker, rx) = listening_worker();
        let sound = worker.sound.clone();
        let producer = std::thread::spawn(move || {
            let start = Instant::now();
            for i in 0..chunks {
                let due = start + Duration::from_millis(10 * i);
                if let Some(wait) = due.checked_duration_since(Instant::now()) {
                    std::thread::sleep(wait);
                }
                sound.offer(1, vec![0.0; 160], 160).unwrap();
            }
            let _ = sound.tx.send(Input::StdinClosed);
        });
        while worker.pass(&rx, most) {}
        producer.join().unwrap();
        while worker.take_audio(most) > 0 {}
        (worker.taken, worker.sound.drops.packets.load(Ordering::Relaxed))
    }

    /// N4N-13: the loop's passes without anything to do, in half a second with a microphone open that gives nothing, then with one
    /// that gives sound.
    #[test]
    fn the_loop_wakes_for_sound_commands_and_deadlines_only() {
        let (mut worker, rx) = listening_worker();
        let tx = worker.tx.clone();
        let quit = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(500));
            let _ = tx.send(Input::StdinClosed);
        });
        let mut passes = 0;
        while worker.pass(&rx, AUDIO_PER_PASS) {
            passes += 1;
        }
        quit.join().unwrap();
        assert!(passes <= 2, "{passes} passes of nothing");
        // Sound is heard as it comes: not at the next look.
        let (mut worker, rx) = listening_worker();
        let sound = worker.sound.clone();
        let speak = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            sound.offer(1, vec![0.0; 160], 160).unwrap();
        });
        assert!(worker.pass(&rx, AUDIO_PER_PASS));
        assert_eq!(worker.taken, 1);
        speak.join().unwrap();
        // Two a pass: what is left is taken without more sound.
        for _ in 0..5 {
            worker.sound.offer(1, vec![0.0; 160], 160).unwrap();
        }
        for taken in [3, 5, 6] {
            assert!(worker.pass(&rx, 2));
            assert_eq!(worker.taken, taken);
        }
        // A listen nobody speaks to ends by itself.
        worker.listen = Some(Listen { since: Instant::now().checked_sub(NO_SPEECH - Duration::from_millis(50)).unwrap(), ..Listen::new(false, 3, false) });
        let start = Instant::now();
        while worker.listen.is_some() {
            assert!(worker.pass(&rx, AUDIO_PER_PASS) && start.elapsed() < Duration::from_secs(5));
        }
    }

    /// N4N-11: what a device or a full queue lost is silence in what is heard, as long as it was, up to a second.
    #[test]
    fn what_was_lost_is_heard_as_silence() {
        const MS: u64 = 1_000_000;
        let word = vec![0.5f32; 160];
        let packet = |at_ms: u64, discontinuity, timestamp_error| orbiters_audio::Packet { at_ns: at_ms * MS, frames: 160, samples: Some(&word), discontinuity, timestamp_error };
        let (worker, _rx) = listening_worker();
        let mut gaps = Gaps::default();
        let mut offer = |p| {
            let chunk = gaps.chunk(&p);
            let samples = chunk.len();
            let taken = worker.sound.offer(1, chunk, p.frames).unwrap();
            gaps.taken(taken, samples);
            taken
        };
        // Heard, as how many samples of silence before how many of speech.
        let heard = || {
            let chunk = worker.audio_rx.recv_timeout(Duration::from_secs(1)).unwrap().1;
            let silence = chunk.iter().take_while(|s| **s == 0.0).count();
            assert!(chunk[silence..].iter().all(|s| *s == 0.5));
            (silence, chunk.len() - silence)
        };
        // Devices say so of the first packet: nothing was before it.
        assert!(offer(packet(1000, true, false)));
        assert_eq!(heard(), (0, 160));
        offer(packet(1010, false, false));
        assert_eq!(heard(), (0, 160));
        // 250 ms lost by the device, then a while it cannot tell, then a minute.
        offer(packet(1270, true, false));
        assert_eq!(heard(), (RATE / 4, 160));
        offer(packet(1270, true, true));
        assert_eq!(heard(), (GAP_UNKNOWN, 160));
        offer(packet(61_280, true, false));
        assert_eq!(heard(), (GAP_MOST, 160));
        // The queue is full for three packets.
        for i in 0..AUDIO_QUEUE as u64 + 3 {
            assert_eq!(offer(packet(61_290 + 10 * i, false, false)), i < AUDIO_QUEUE as u64);
        }
        for _ in 0..AUDIO_QUEUE {
            assert_eq!(heard(), (0, 160));
        }
        offer(packet(71_400, false, false));
        assert_eq!(heard(), (480, 160));
        offer(packet(71_410, false, false));
        assert_eq!(heard(), (0, 160));
    }

    #[test]
    fn a_new_default_microphone_opens_at_once_and_never_joins_two_microphones_in_a_sentence() {
        // N4N0-14: with the wake word on, the microphone stays open; a new default ends that capture.
        let (mut worker, _rx) = listening_worker();
        worker.mic_failures = 2;
        worker.listen = Some(Listen::new(true, 7, true));
        worker.held = vec![0.1; RATE];
        // A late word from a capture already replaced changes nothing.
        worker.mic_default_changed(0);
        assert!(worker.mic.is_some() && worker.listen.is_some());
        worker.mic_default_changed(1);
        assert!(worker.mic.is_none(), "the old microphone's capture is over");
        assert!(worker.listen.is_none() && worker.held.is_empty(), "the held sentence ends with what the old microphone heard");
        assert_eq!(worker.waiting.iter().map(|s| (s.listen, s.samples.len())).collect::<Vec<_>>(), vec![(7, RATE)]);
        assert!(worker.reopen_at.is_none() && worker.mic_failures == 2, "no failure pause: it opens again at once");
        // Idle (the wake word only): nothing to end, the next sentence is the new microphone's.
        let (mut worker, _rx) = listening_worker();
        worker.mic_default_changed(1);
        assert!(worker.waiting.is_empty() && worker.reopen_at.is_none());
        // A listen that heard nothing yet goes on.
        let (mut worker, _rx) = listening_worker();
        worker.listen = Some(Listen::new(false, 8, true));
        worker.mic_default_changed(1);
        assert_eq!(worker.listen.as_ref().map(|l| l.id), Some(8));
    }

    #[test]
    fn a_microphone_lost_during_a_held_sentence_ends_it_with_what_it_heard() {
        // verify-n4n0 (8): an endpoint lost (not a default change) kept the held sentence, and the reopened microphone's
        // sound was appended to it.
        let (mut worker, _rx) = listening_worker();
        worker.listen = Some(Listen::new(true, 9, false));
        worker.held = vec![0.1; RATE];
        worker.mic_closed(1, None);
        assert!(worker.listen.is_none() && worker.held.is_empty(), "ended");
        assert_eq!(worker.waiting.iter().map(|s| (s.listen, s.samples.len())).collect::<Vec<_>>(), vec![(9, RATE)]);
    }

    /// Batch 1235 (the owner: "it couldn't hear me even though VRChat could"): with every core taken by other programs the loop got its turn
    /// a few times a second at best, and the queue held 80 ms: what was said between two turns was dropped. Three seconds behind, nothing is.
    #[test]
    fn a_loop_held_back_for_seconds_loses_no_word() {
        let (mut worker, _rx) = listening_worker();
        for i in 0..300 {
            assert!(worker.sound.offer(1, vec![0.2; 160], 160).unwrap(), "packet {i} dropped");
        }
        while worker.take_audio(AUDIO_PER_PASS) > 0 {}
        assert_eq!((worker.taken, worker.sound.drops.packets.load(Ordering::Relaxed)), (300, 0));
    }

    /// A microphone that gives nothing is said two seconds after it opened, not before it is open, and never once it gave a sound.
    #[test]
    fn a_microphone_that_gives_nothing_is_said() {
        let past = |ms: u64| Instant::now().checked_sub(Duration::from_millis(ms)).unwrap();
        let (mut worker, _rx) = listening_worker();
        // Asked for a while ago, still opening: getting ready is not hearing nothing.
        worker.listen = Some(Listen { since: past(6000), ..Listen::new(true, 4, true) });
        assert!(worker.silent_at().is_none());
        assert!(worker.tick() && !worker.listen.as_ref().unwrap().silent);
        // It opened: two seconds from then.
        worker.mic_open_at = Some(past(1000));
        assert!(worker.tick() && !worker.listen.as_ref().unwrap().silent);
        assert!(worker.due().unwrap() <= Instant::now() + Duration::from_millis(1100), "the loop wakes to say so with no sound coming at all");
        worker.mic_open_at = Some(past(2100));
        assert!(worker.tick() && worker.listen.as_ref().unwrap().silent);
        assert!(worker.silent_at().is_none(), "said once");
        // One that gave a sound says nothing, however quiet it is after.
        worker.listen = Some(Listen { since: past(2100), sound: true, ..Listen::new(true, 5, true) });
        assert!(worker.tick() && !worker.listen.as_ref().unwrap().silent);
        // Hands-free waits for a voice from when the microphone opened, not from the press.
        worker.listen = Some(Listen { since: past(9000), sound: true, ..Listen::new(false, 6, true) });
        worker.mic_open_at = Some(past(500));
        assert!(worker.tick() && worker.listen.is_some(), "a microphone slow to open still has its eight seconds");
    }

    /// Someone talks to N4N0: this process runs as any other; otherwise below.
    #[test]
    fn it_runs_at_normal_priority_only_while_someone_talks_to_it() {
        let (mut worker, _rx) = listening_worker();
        worker.follow_priority();
        assert!(!worker.awake);
        worker.listen = Some(Listen::new(true, 1, false));
        worker.follow_priority();
        assert!(worker.awake);
        worker.listen = None;
        let counted = Final::new(&worker.finals, &worker.tx);
        worker.follow_priority();
        assert!(worker.awake, "its sentence is being transcribed");
        drop(counted);
        worker.follow_priority();
        assert!(!worker.awake);
    }

    #[test]
    fn the_loop_keeps_up_with_the_microphone() {
        // N4N0-5, measured through the worker's own loop: one packet a pass (as before) against all of them.
        let chunks = 300;
        let (old_taken, old_dropped) = loop_drops(1, chunks);
        let (taken, dropped) = loop_drops(AUDIO_PER_PASS, chunks);
        eprintln!("one packet a pass: {old_taken} taken, {old_dropped} dropped of {chunks}; all of them: {taken} taken, {dropped} dropped");
        assert_eq!(taken + dropped, chunks);
        // A busy test machine may hold the loop back 80 ms at worst once or twice: never a share of the sound.
        assert!(dropped * 100 <= chunks, "{dropped} of {chunks} dropped");
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("orbiters-voice-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A bzip2 tar holding `entries` (path, content, kind).
    fn archive(dir: &Path, entries: &[(&str, &[u8], tar::EntryType)]) -> PathBuf {
        let path = dir.join("a.tar.bz2");
        let file = std::fs::File::create(&path).unwrap();
        let mut builder = tar::Builder::new(bzip2::write::BzEncoder::new(file, bzip2::Compression::fast()));
        for (name, data, kind) in entries {
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(*kind);
            header.set_size(data.len() as u64);
            header.set_mode(0o644);
            // Written raw: the builder's own path checks would refuse what a hostile archive holds.
            if kind.is_symlink() || kind.is_hard_link() {
                header.as_old_mut().linkname[..9].copy_from_slice(b"elsewhere");
            }
            let bytes = name.as_bytes();
            header.as_old_mut().name[..bytes.len()].copy_from_slice(bytes);
            header.set_cksum();
            builder.append(&header, *data).unwrap();
        }
        builder.into_inner().unwrap().finish().unwrap();
        path
    }

    #[test]
    fn archives_with_links_or_outside_paths_are_refused() {
        let dir = temp("unpack");
        let progress = Progress::new();
        let into = dir.join("out");
        let link = archive(&dir, &[(&format!("{}/encoder.int8.onnx", voice::ASR_DIR), b"", tar::EntryType::Symlink)]);
        let e = unpack_archive(&link, &into, &voice::ASR_SIZES, &progress).unwrap_err();
        assert!(e.to_string().contains("link"), "{e}");
        let hard = archive(&dir, &[("tokens.txt", b"", tar::EntryType::Link)]);
        assert!(unpack_archive(&hard, &into, &voice::ASR_SIZES, &progress).unwrap_err().to_string().contains("link"));
        let outside = archive(&dir, &[("../tokens.txt", b"x", tar::EntryType::Regular)]);
        assert!(unpack_archive(&outside, &into, &voice::ASR_SIZES, &progress).unwrap_err().to_string().contains("outside"));
        assert!(!dir.join("tokens.txt").exists(), "nothing was written outside");
        // A model file of another size than the one known is refused before anything of it is written.
        let small = archive(&dir, &[(&format!("{}/tokens.txt", voice::ASR_DIR), b"not the tokens", tar::EntryType::Regular)]);
        assert!(unpack_archive(&small, &into, &voice::ASR_SIZES, &progress).unwrap_err().to_string().contains("bytes"));
        // Other files of the archive (its test sounds) are left out; missing model files fail.
        let other = archive(&dir, &[(&format!("{}/test_wavs/0.wav", voice::ASR_DIR), b"RIFF", tar::EntryType::Regular)]);
        assert!(unpack_archive(&other, &into, &voice::ASR_SIZES, &progress).unwrap_err().to_string().contains("lacks"));
        assert!(!into.join("0.wav").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn progress_counts_downloads_then_unpacking() {
        let p = Progress::new();
        p.add(voice::DOWNLOAD_BYTES as i64 / 2);
        assert_eq!(p.shown.load(Ordering::Relaxed), 45);
        p.add(-(voice::DOWNLOAD_BYTES as i64 / 2));
        assert_eq!(p.done.load(Ordering::Relaxed), 0);
        p.unpacking(0.5);
        assert_eq!(p.shown.load(Ordering::Relaxed), 95);
        assert!(p.idle_for() < Duration::from_secs(1));
    }

    /// A one-request HTTP server on this computer sending `body`, from where a `Range` asks when `ranges`.
    fn serve(body: Vec<u8>, ranges: bool) -> (String, std::thread::JoinHandle<Option<String>>) {
        serve_as(body, ranges, 0, true)
    }

    /// [`serve`] answering `status` instead when not 0, and without saying the length unless `length` (the body then ends
    /// when the connection closes).
    fn serve_as(body: Vec<u8>, ranges: bool, status: u16, length: bool) -> (String, std::thread::JoinHandle<Option<String>>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}/model", listener.local_addr().unwrap().port());
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut byte = [0u8; 1];
            while !request.ends_with(b"\r\n\r\n") && socket.read(&mut byte).unwrap_or(0) == 1 {
                request.push(byte[0]);
            }
            let request = String::from_utf8_lossy(&request).to_lowercase();
            let range = request.lines().find_map(|l| l.strip_prefix("range: bytes=")).and_then(|r| r.trim_end_matches('-').parse::<usize>().ok());
            if status != 0 {
                let _ = socket.write_all(format!("HTTP/1.1 {status} Nope\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes());
                return range.map(|r| r.to_string());
            }
            let (status, from) = match range {
                Some(from) if ranges => ("206 Partial Content", from),
                _ => ("200 OK", 0),
            };
            let mut head = format!("HTTP/1.1 {status}\r\n");
            if length {
                head += &format!("Content-Length: {}\r\n", body.len() - from);
                if from > 0 {
                    head += &format!("Content-Range: bytes {from}-{}/{}\r\n", body.len() - 1, body.len());
                }
            }
            head += "Connection: close\r\n\r\n";
            let _ = socket.write_all(head.as_bytes());
            let _ = socket.write_all(&body[from..]);
            range.map(|r| r.to_string())
        });
        (url, server)
    }

    fn sha256(data: &[u8]) -> &'static str {
        Box::leak(format!("{:x}", Sha256::digest(data)).into_boxed_str())
    }

    #[test]
    fn a_cut_download_goes_on_from_where_it_stopped() {
        let dir = temp("download");
        let body: Vec<u8> = (0..100_000u32).map(|i| (i % 251) as u8).collect();
        let part = dir.join("model.part");
        std::fs::write(&part, &body[..40_000]).unwrap();
        let (url, server) = serve(body.clone(), true);
        let expected = voice::Expected { size: body.len() as u64, sha256: Some(sha256(&body)) };
        download(&ureq::Agent::new_with_defaults(), &url, Source::Mirror, &part, expected, &Progress::new(), SILENT).unwrap();
        assert_eq!(server.join().unwrap().as_deref(), Some("40000"), "it asked for the rest only");
        assert_eq!(std::fs::read(&part).unwrap(), body);
        // A server that sends it whole again: from the start, and still right.
        std::fs::write(&part, &body[..10]).unwrap();
        let (url, server) = serve(body.clone(), false);
        download(&ureq::Agent::new_with_defaults(), &url, Source::Mirror, &part, expected, &Progress::new(), SILENT).unwrap();
        server.join().unwrap();
        assert_eq!(std::fs::read(&part).unwrap(), body);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_download_that_is_not_the_known_file_is_refused_and_deleted() {
        let dir = temp("refused");
        let body = vec![7u8; 5000];
        let part = dir.join("model.part");
        // A server that says the file is larger than the pinned one: nothing of it is written.
        let (url, server) = serve(body.clone(), true);
        let small = voice::Expected { size: 4000, sha256: None };
        let e = download(&ureq::Agent::new_with_defaults(), &url, Source::Upstream, &part, small, &Progress::new(), SILENT).unwrap_err();
        server.join().unwrap();
        assert_eq!(e.causes, vec![InstallCause::Size { file: "model".into(), host: InstallCause::host_of(&url), source: Source::Upstream, expected: 4000, actual: Some(5000) }]);
        assert!(e.shown.contains("5000 bytes instead of 4000") && e.shown.contains("Update Orbiters - N4N0"), "{}", e.shown);
        assert!(!part.exists());
        // One that does not say, and sends more: cut off, deleted.
        let (url, server) = serve_as(body.clone(), true, 0, false);
        let e = download(&ureq::Agent::new_with_defaults(), &url, Source::Upstream, &part, small, &Progress::new(), SILENT).unwrap_err();
        server.join().unwrap();
        assert!(matches!(e.causes[..], [InstallCause::Size { actual: None, expected: 4000, .. }]), "{:?}", e.causes);
        assert!(e.shown.contains("larger than the 4000 bytes"), "{}", e.shown);
        assert!(!part.exists());
        // Of the right size, but not the right bytes.
        let (url, server) = serve(body.clone(), true);
        let pinned = voice::Expected { size: 5000, sha256: Some(sha256(b"something else")) };
        let p = Progress::new();
        let e = download(&ureq::Agent::new_with_defaults(), &url, Source::Mirror, &part, pinned, &p, SILENT).unwrap_err();
        server.join().unwrap();
        assert!(matches!(e.causes[..], [InstallCause::Digest { size: 5000, source: Source::Mirror, .. }]), "{:?}", e.causes);
        assert!(e.shown.contains("their content differs"), "{}", e.shown);
        assert!(!part.exists());
        assert_eq!(p.done.load(Ordering::Relaxed), 0, "what a refused source sent is no longer counted");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A model served by `upstream` and pinned as `body`.
    fn model_of(upstream: &str, body: &[u8]) -> voice::Model {
        voice::Model { mirror_file: "model", upstream: Box::leak(upstream.to_string().into_boxed_str()), expected: voice::Expected { size: body.len() as u64, sha256: Some(sha256(body)) } }
    }

    /// The folder `url` is in (a mirror's).
    fn folder(url: &str) -> String {
        url.rsplit_once('/').unwrap().0.to_string()
    }

    #[test]
    fn orbiters_copy_first_and_the_publisher_only_with_the_same_bytes() {
        let dir = temp("sources");
        let part = dir.join("model.part");
        let body: Vec<u8> = (0..50_000u32).map(|i| (i % 241) as u8).collect();
        // The mirror has it: the publisher is never asked.
        let (mirror, served) = serve(body.clone(), true);
        let model = model_of("http://127.0.0.1:9/never-asked", &body);
        fetch(&model, &folder(&mirror), &part, &Progress::new()).unwrap();
        served.join().unwrap();
        assert_eq!(std::fs::read(&part).unwrap(), body);
        std::fs::remove_file(&part).unwrap();
        // The mirror is missing it (404): the publisher's copy, of the same bytes, is taken.
        let (mirror, mirror_server) = serve_as(Vec::new(), true, 404, true);
        let (upstream, upstream_server) = serve(body.clone(), true);
        let model = model_of(&upstream, &body);
        let p = Progress::new();
        fetch(&model, &folder(&mirror), &part, &p).unwrap();
        mirror_server.join().unwrap();
        upstream_server.join().unwrap();
        assert_eq!(std::fs::read(&part).unwrap(), body);
        assert_eq!(p.done.load(Ordering::Relaxed), body.len() as u64);
        std::fs::remove_file(&part).unwrap();
        // The publisher replaced the file (another size, as k2-fsa's archive on 2026-11-07) and the mirror is down: refused,
        // in words the person understands, with both causes for the report.
        let (mirror, mirror_server) = serve_as(Vec::new(), true, 503, true);
        let (upstream, upstream_server) = serve(vec![1u8; 50_041], true);
        let model = model_of(&upstream, &body);
        let e = fetch(&model, &folder(&mirror), &part, &Progress::new()).unwrap_err();
        mirror_server.join().unwrap();
        upstream_server.join().unwrap();
        let causes = causes_of(&e);
        assert!(matches!(causes[0], InstallCause::Http { status: 503, source: Source::Mirror, .. }), "{causes:?}");
        assert!(matches!(causes[1], InstallCause::Size { actual: Some(50_041), expected: 50_000, source: Source::Upstream, .. }), "{causes:?}");
        let shown = format!("{e:#}");
        assert!(shown.contains("not the ones this version of Orbiters - N4N0 knows (50041 bytes instead of 50000)"), "{shown}");
        assert!(!part.exists(), "nothing of it was written");
        // A mirror cut off part way leaves what came; the publisher goes on from there and the whole is checked.
        std::fs::write(&part, &body[..20_000]).unwrap();
        let (mirror, mirror_server) = serve_as(Vec::new(), true, 500, true);
        let (upstream, upstream_server) = serve(body.clone(), true);
        let model = model_of(&upstream, &body);
        fetch(&model, &folder(&mirror), &part, &Progress::new()).unwrap();
        mirror_server.join().unwrap();
        assert_eq!(upstream_server.join().unwrap().as_deref(), Some("20000"));
        assert_eq!(std::fs::read(&part).unwrap(), body);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_earlier_whole_download_of_other_content_is_fetched_again_from_the_same_source() {
        let dir = temp("stale-whole");
        let part = dir.join("model.part");
        let body: Vec<u8> = (0..30_000u32).map(|i| (i % 239) as u8).collect();
        std::fs::write(&part, vec![9u8; body.len()]).unwrap();
        let (url, server) = serve(body.clone(), true);
        let expected = voice::Expected { size: body.len() as u64, sha256: Some(sha256(&body)) };
        let p = Progress::new();
        download(&ureq::Agent::new_with_defaults(), &url, Source::Mirror, &part, expected, &p, SILENT).unwrap();
        assert_eq!(server.join().unwrap(), None, "asked whole, from the start");
        assert_eq!(std::fs::read(&part).unwrap(), body);
        assert_eq!(p.done.load(Ordering::Relaxed), body.len() as u64);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_part_that_does_not_start_where_asked_is_not_joined() {
        let dir = temp("bad-range");
        let part = dir.join("model.part");
        let body: Vec<u8> = (0..30_000u32).map(|i| (i % 233) as u8).collect();
        std::fs::write(&part, &body[..10_000]).unwrap();
        // A server that answers a Range with a part from the start.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}/model", listener.local_addr().unwrap().port());
        let sent = body.clone();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut byte = [0u8; 1];
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") && socket.read(&mut byte).unwrap_or(0) == 1 {
                request.push(byte[0]);
            }
            let head = format!("HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes 0-{}/{}\r\nConnection: close\r\n\r\n", sent.len(), sent.len() - 1, sent.len());
            let _ = socket.write_all(head.as_bytes());
            let _ = socket.write_all(&sent);
        });
        let expected = voice::Expected { size: body.len() as u64, sha256: Some(sha256(&body)) };
        let e = download(&ureq::Agent::new_with_defaults(), &url, Source::Upstream, &part, expected, &Progress::new(), SILENT).unwrap_err();
        server.join().unwrap();
        assert!(matches!(e.causes[..], [InstallCause::Network { have: 0, .. }]), "{:?}", e.causes);
        assert!(!part.exists(), "what came before is not joined to a part of another place");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn no_server_reached_says_so() {
        let dir = temp("unreachable");
        let part = dir.join("model.part");
        // Nothing listens there (a port just let go of).
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let model = model_of(&format!("http://127.0.0.1:{port}/model"), b"pinned");
        let e = fetch(&model, &format!("http://127.0.0.1:{port}/mirror"), &part, &Progress::new()).unwrap_err();
        let causes = causes_of(&e);
        assert!(matches!(causes[..], [InstallCause::Network { have: 0, source: Source::Mirror, .. }, InstallCause::Network { have: 0, source: Source::Upstream, .. }]), "{causes:?}");
        assert!(format!("{e:#}").contains("could not be reached"), "{e:#}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_install_cleans_downloads_of_another_archive() {
        let dir = temp("stale");
        let keep = dir.join(format!("{}.part", voice::ASR_MODEL.mirror_file));
        for name in ["parakeet.tar.bz2.part", "sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8-5793d0fd.tar.bz2.part", "silero_vad_v5.onnx.part"] {
            std::fs::write(dir.join(name), b"x").unwrap();
        }
        std::fs::write(&keep, b"x").unwrap();
        forget_other_archives(&dir, &keep);
        assert!(!dir.join("parakeet.tar.bz2.part").exists(), "the name of before 2026-12 goes");
        assert!(!dir.join("sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8-5793d0fd.tar.bz2.part").exists());
        assert!(keep.exists() && dir.join("silero_vad_v5.onnx.part").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A server on this computer that takes one request and then says nothing more while the connection stays open: no
    /// answer at all, or (`prefix`) the head of a whole `size` file and that much of `body`. It lets go when `release` is dropped.
    fn serve_silent(body: Vec<u8>, prefix: Option<usize>) -> (String, mpsc::Sender<()>, std::thread::JoinHandle<()>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}/model", listener.local_addr().unwrap().port());
        let (release, held) = mpsc::channel::<()>();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut byte = [0u8; 1];
            while !request.ends_with(b"\r\n\r\n") && socket.read(&mut byte).unwrap_or(0) == 1 {
                request.push(byte[0]);
            }
            if let Some(prefix) = prefix {
                let _ = socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes());
                let _ = socket.write_all(&body[..prefix]);
                let _ = socket.flush();
            }
            let _ = held.recv();
        });
        (url, release, server)
    }

    #[test]
    fn a_silent_mirror_is_left_for_the_publisher_before_the_watchdog() {
        let dir = temp("silent");
        let part = dir.join("model.part");
        let body: Vec<u8> = (0..60_000u32).map(|i| (i % 229) as u8).collect();
        let silent = Duration::from_millis(800);
        // It never answers: the publisher's copy comes, in one request, and is the pinned file.
        let (mirror, release, held) = serve_silent(body.clone(), None);
        let (upstream, upstream_server) = serve(body.clone(), true);
        let model = model_of(&upstream, &body);
        let p = Progress::new();
        let started = Instant::now();
        fetch_within(&model, &folder(&mirror), &part, &p, silent).unwrap();
        assert!(started.elapsed() < STALL / 2, "left long before the watchdog: {:?}", started.elapsed());
        assert_eq!(upstream_server.join().unwrap(), None, "one whole request to the publisher");
        assert_eq!(std::fs::read(&part).unwrap(), body);
        assert_eq!(p.done.load(Ordering::Relaxed), body.len() as u64);
        assert!(p.idle_for() < STALL);
        drop(release);
        held.join().unwrap();
        std::fs::remove_file(&part).unwrap();
        // It sends a third and goes quiet with the connection open: that third is kept, the publisher sends the rest.
        let (mirror, release, held) = serve_silent(body.clone(), Some(20_000));
        let (upstream, upstream_server) = serve(body.clone(), true);
        let model = model_of(&upstream, &body);
        fetch_within(&model, &folder(&mirror), &part, &Progress::new(), silent).unwrap();
        assert_eq!(upstream_server.join().unwrap().as_deref(), Some("20000"), "one request, for the rest only");
        assert_eq!(std::fs::read(&part).unwrap(), body);
        drop(release);
        held.join().unwrap();
        // Both silent: an error of the install (said and reported), not the watchdog's.
        std::fs::remove_file(&part).unwrap();
        let (mirror, release, held) = serve_silent(body.clone(), None);
        let (upstream, release_up, held_up) = serve_silent(body.clone(), None);
        let e = fetch_within(&model_of(&upstream, &body), &folder(&mirror), &part, &Progress::new(), silent).unwrap_err();
        let causes = causes_of(&e);
        assert!(matches!(causes[..], [InstallCause::Silent { source: Source::Mirror, have: 0, .. }, InstallCause::Silent { source: Source::Upstream, have: 0, .. }]), "{causes:?}");
        // The report names the model and the source (a test's file and server are said as "another").
        assert_eq!(orbiters_core::app_log::Plain::plain(&causes[0]), "server went silent: another file from another server (mirror) at 0 of 60000 bytes");
        drop((release, release_up));
        held.join().unwrap();
        held_up.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_wrong_earlier_part_is_asked_again_whole_before_the_source_is_blamed() {
        let dir = temp("wrong-prefix");
        let part = dir.join("model.part");
        let body: Vec<u8> = (0..40_000u32).map(|i| (i % 227) as u8).collect();
        std::fs::write(&part, vec![0xAAu8; 10_000]).unwrap();
        // Two requests at most: the rest after the wrong part, then the whole.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}/model", listener.local_addr().unwrap().port());
        let sent = body.clone();
        let server = std::thread::spawn(move || {
            let mut asked = Vec::new();
            for _ in 0..2 {
                let (mut socket, _) = listener.accept().unwrap();
                let (mut request, mut byte) = (Vec::new(), [0u8; 1]);
                while !request.ends_with(b"\r\n\r\n") && socket.read(&mut byte).unwrap_or(0) == 1 {
                    request.push(byte[0]);
                }
                let request = String::from_utf8_lossy(&request).to_lowercase();
                let from = request.lines().find_map(|l| l.strip_prefix("range: bytes=")).and_then(|r| r.trim_end_matches('-').parse::<usize>().ok());
                asked.push(from);
                let head = match from {
                    Some(from) => format!("HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {from}-{}/{}\r\nConnection: close\r\n\r\n", sent.len() - from, sent.len() - 1, sent.len()),
                    None => format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", sent.len()),
                };
                let _ = socket.write_all(head.as_bytes());
                let _ = socket.write_all(&sent[from.unwrap_or(0)..]);
            }
            asked
        });
        let expected = voice::Expected { size: body.len() as u64, sha256: Some(sha256(&body)) };
        let p = Progress::new();
        download(&download_agent(&url, SILENT), &url, Source::Upstream, &part, expected, &p, SILENT).unwrap();
        assert_eq!(server.join().unwrap(), vec![Some(10_000), None], "the rest, then once whole");
        assert_eq!(std::fs::read(&part).unwrap(), body);
        assert_eq!(p.done.load(Ordering::Relaxed), body.len() as u64);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_copy_of_other_bytes_is_reported_though_the_publisher_saved_the_install() {
        let dir = temp("recovered");
        let part = dir.join("model.part");
        let body: Vec<u8> = (0..30_000u32).map(|i| (i % 211) as u8).collect();
        // Orbiters' copy: the pinned length, other bytes.
        let (mirror, mirror_server) = serve(vec![3u8; body.len()], true);
        let (upstream, upstream_server) = serve(body.clone(), true);
        let model = model_of(&upstream, &body);
        fetch(&model, &folder(&mirror), &part, &Progress::new()).unwrap();
        mirror_server.join().unwrap();
        upstream_server.join().unwrap();
        assert_eq!(std::fs::read(&part).unwrap(), body);
        // What the app is told once (and reports as a warning): the wrong bytes only, not a source that was merely down.
        let causes = [
            InstallCause::Http { file: "a".into(), host: "orbiters.cc".into(), source: Source::Mirror, status: 503 },
            InstallCause::Digest { file: "a".into(), host: "orbiters.cc".into(), source: Source::Mirror, size: 9 },
        ];
        assert_eq!(wrong_bytes(&causes), vec![causes[1].clone()]);
        let line = VoiceEvent::Recovered { causes: wrong_bytes(&causes) }.to_line();
        assert!(line.contains("\"recovered\"") && line.contains("\"digest\""), "{line}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_full_disk_while_unpacking_keeps_the_checked_archive_for_a_retry_without_network() {
        let dir = temp("disk-full");
        let archive = dir.join("archive.part");
        let unpack = dir.join("unpack.part");
        let sizes = [10u64, 20, 30, 40];
        {
            let mut tar = tar::Builder::new(bzip2::write::BzEncoder::new(std::fs::File::create(&archive).unwrap(), bzip2::Compression::fast()));
            for (name, size) in voice::ASR_FILES.iter().zip(sizes) {
                let mut header = tar::Header::new_gnu();
                header.set_size(size);
                header.set_mode(0o644);
                header.set_cksum();
                tar.append_data(&mut header, format!("{}/{name}", voice::ASR_DIR), &vec![1u8; size as usize][..]).unwrap();
            }
            tar.into_inner().unwrap().finish().unwrap();
        }
        let bytes = std::fs::read(&archive).unwrap();
        let expected = voice::Expected { size: bytes.len() as u64, sha256: Some(sha256(&bytes)) };
        DISK_FULL.with(|full| full.set(true));
        let e = unpack_or_keep(&archive, &unpack, &sizes, &Progress::new()).unwrap_err();
        DISK_FULL.with(|full| full.set(false));
        assert_eq!(e.causes, vec![InstallCause::Disk { code: Some(112) }]);
        assert!(e.shown.contains("Check that there is space free"), "{}", e.shown);
        assert!(!unpack.exists(), "no half-unpacked folder");
        assert_eq!(std::fs::read(&archive).unwrap(), bytes, "the checked archive stays");
        // The retry: nothing listens at the address, and nothing needs to.
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let url = format!("http://127.0.0.1:{port}/archive");
        download(&download_agent(&url, SILENT), &url, Source::Mirror, &archive, expected, &Progress::new(), SILENT).unwrap();
        unpack_or_keep(&archive, &unpack, &sizes, &Progress::new()).unwrap();
        for (name, size) in voice::ASR_FILES.iter().zip(sizes) {
            assert_eq!(std::fs::metadata(unpack.join(name)).unwrap().len(), size);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_development_mirror_is_never_followed_elsewhere() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}/model", listener.local_addr().unwrap().port());
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let (mut request, mut byte) = (Vec::new(), [0u8; 1]);
            while !request.ends_with(b"\r\n\r\n") && socket.read(&mut byte).unwrap_or(0) == 1 {
                request.push(byte[0]);
            }
            let _ = socket.write_all(b"HTTP/1.1 302 Found\r\nLocation: http://example.invalid/model\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        });
        let dir = temp("redirect");
        let e = download(&download_agent(&url, SILENT), &url, Source::Mirror, &dir.join("m.part"), voice::Expected { size: 5, sha256: None }, &Progress::new(), SILENT).unwrap_err();
        server.join().unwrap();
        assert!(matches!(e.causes[..], [InstallCause::Http { status: 302, .. }]), "{:?}", e.causes);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_the_development_mirror_on_this_computer_may_be_plain_http() {
        // Any other address over plain HTTP is refused before a byte is asked for.
        let agent = download_agent("http://example.invalid/model", SILENT);
        assert!(agent.get("http://example.invalid/model").call().is_err());
        let (url, server) = serve(vec![1, 2, 3], true);
        assert!(download_agent(&url, SILENT).get(&url).call().is_ok());
        server.join().unwrap();
    }
}

#[cfg(test)]
mod fixture_tests {
    use super::*;

    #[test]
    #[ignore = "requires installed CPU recognizer and ORBITERS_VOICE_FIXTURE, runs in real time without a microphone"]
    fn review_realtime_live_fixture() {
        let wave = sherpa_onnx::Wave::read(&std::env::var("ORBITERS_VOICE_FIXTURE").unwrap()).unwrap();
        assert_eq!(wave.sample_rate(), RATE as i32);
        let (tx, _) = mpsc::channel();
        let mut worker = Worker::new(tx);
        let models = orbiters_core::paths::models_dir();
        worker.vad = Some(load_vad(&models).unwrap());
        worker.recognizer = Recognizer::Ready(Arc::new(Mutex::new(load_recognizer(&models).unwrap())));
        worker.listen = Some(Listen::new(true, 41, true));
        worker.partial_id.store(41, Ordering::Relaxed);
        let began = Instant::now();
        let mut previous = String::new();
        let mut updates = 0;
        for (i, chunk) in wave.samples().chunks(WINDOW).enumerate() {
            worker.audio(chunk.to_vec());
            let snapshot = format!("{:?}", worker.live.lock().unwrap().tokens);
            if snapshot != previous && snapshot != "[]" {
                eprintln!("live_probe at_ms={} tokens={snapshot}", began.elapsed().as_millis());
                updates += 1; previous = snapshot;
            }
            let due = Duration::from_secs_f64((i + 1) as f64 * WINDOW as f64 / RATE as f64);
            std::thread::sleep(due.saturating_sub(began.elapsed()));
        }
        let live = worker.live.lock().unwrap();
        assert!(live.tokens.first().unwrap().0 < 4.0, "prefix was retained");
        assert!(live.tokens.last().unwrap().0 > 24.0, "words kept arriving after eight seconds");
        assert!(updates >= 15, "sustained live updates: {updates}");
        drop(live);
        worker.partial_id.store(0, Ordering::Relaxed);
        worker.decoder.clear();
        worker.listen = None;
        let before = format!("{:?}", worker.live.lock().unwrap().tokens);
        std::thread::sleep(Duration::from_millis(750));
        assert_eq!(before, format!("{:?}", worker.live.lock().unwrap().tokens), "cancelled decode cannot revise live words");
        assert!(worker.mic.is_none());
    }
    #[test]
    fn review_long_sentence_never_clears_live_identity() {
        let (tx, _) = mpsc::channel(); let mut worker = Worker::new(tx);
        worker.listen = Some(Listen::new(true, 41, true));
        worker.partial_id.store(41, Ordering::Relaxed);
        for seconds in [8, 9, 12, 20, 30] {
            worker.held = vec![0.0; RATE * seconds]; worker.partial();
            assert_eq!(worker.partial_id.load(Ordering::Relaxed), 41, "live words disappeared at {seconds}s");
        }
    }

    #[test]
    fn review_loading_queue_is_latest_only() {
        let (tx, _) = mpsc::channel();
        let mut worker = Worker::new(tx);
        for id in 1..=100 { worker.sentence(vec![0.0; RATE], true, id); }
        assert_eq!(worker.waiting.len(), 1);
        assert_eq!(worker.waiting[0].listen, 100);
        worker.sentence(vec![0.0; RATE], false, 0);
        assert_eq!(worker.waiting[0].listen, 100, "wake work cannot displace the active final");
        worker.command(VoiceCommand::Cancel);
        assert!(worker.waiting.is_empty());
    }


    #[test]
    fn review_long_live_text_keeps_prefix_in_all_five_languages() {
        for words in ["one two three four five six seven eight nine ten", "un deux trois quatre cinq six sept huit neuf dix", "uno dos tres cuatro cinco seis siete ocho nueve diez", "um dois tres quatro cinco seis sete oito nove dez", "一 二 三 四 五 六 七 八 九 十"] {
            let words: Vec<_> = words.split_whitespace().collect();
            let mut live = LiveText::default();
            for end in 1usize..=30 {
                let start = end.saturating_sub(6);
                let result = sherpa_onnx::OfflineRecognizerResult {
                    text: String::new(),
                    tokens: (start..end).map(|i| format!("▁{}", words[i % 10])).collect(),
                    timestamps: Some((0..end-start).map(|i| i as f32).collect()), durations: None,
                };
                let text = live.update(start as f32, result);
                assert_eq!(text, (0..end).map(|i| words[i % 10]).collect::<Vec<_>>().join(" "));
            }
            let kept = live.tokens.clone();
            live.update(24.0, sherpa_onnx::OfflineRecognizerResult {
                text: String::new(), tokens: Vec::new(), timestamps: Some(Vec::new()), durations: None,
            });
            assert_eq!(live.tokens, kept, "an empty decode retains the useful words");
        }
    }

    #[test]
    fn review_decoder_overload_keeps_only_latest_and_final_priority() {
        let decoder = Decoder::new();
        let (begun, started) = mpsc::channel();
        let (release, blocked) = mpsc::channel();
        decoder.submit(false, Box::new(move || { begun.send(()).unwrap(); blocked.recv().unwrap(); }));
        started.recv_timeout(Duration::from_secs(2)).unwrap();
        let (tx, rx) = mpsc::channel();
        for i in 0..100 {
            let tx = tx.clone();
            decoder.submit(true, Box::new(move || { tx.send(i).unwrap(); }));
        }
        let spare = tx.clone();
        decoder.submit(false, Box::new(move || { spare.send(999).unwrap(); }));
        release.send(()).unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), 99);
        assert!(rx.recv_timeout(Duration::from_millis(50)).is_err());
        let (begun, started) = mpsc::channel();
        let (release, blocked) = mpsc::channel();
        decoder.submit(false, Box::new(move || { begun.send(()).unwrap(); blocked.recv().unwrap(); }));
        started.recv().unwrap();
        decoder.submit(true, Box::new(move || { tx.send(100).unwrap(); }));
        decoder.clear(); release.send(()).unwrap();
        assert!(rx.recv_timeout(Duration::from_millis(50)).is_err());
    }

    #[test]
    #[ignore = "requires installed Silero and ORBITERS_VOICE_FIXTURE (16 kHz PCM), never a microphone"]
    fn fixture_vad_ends_one_automatic_sentence() {
        let path = std::env::var("ORBITERS_VOICE_FIXTURE").unwrap();
        let wave = sherpa_onnx::Wave::read(&path).unwrap();
        assert_eq!(wave.sample_rate(), RATE as i32);
        let (tx, _) = mpsc::channel();
        let mut worker = Worker::new(tx);
        worker.vad = Some(load_vad(&orbiters_core::paths::models_dir()).unwrap());
        worker.listen = Some(Listen::new(false, 41, true));
        for chunk in wave.samples().chunks(WINDOW) { worker.audio(chunk.to_vec()); }
        for _ in 0..40 { worker.audio(vec![0.0; WINDOW]); }
        assert!(worker.listen.is_none(), "Silero ended the sentence");
        assert_eq!(worker.waiting.len(), 1, "exactly one final decode request");
        assert_eq!(worker.waiting[0].listen, 41);
        assert!(worker.mic.is_none(), "fixture never opened a microphone");
    }
}

/// The computer's free and total physical memory, in bytes (none where this is not Windows).
#[cfg(windows)]
fn free_memory() -> Option<(u64, u64)> {
    #[repr(C)]
    struct Status {
        length: u32,
        load: u32,
        total: u64,
        available: u64,
        page_total: u64,
        page_available: u64,
        virtual_total: u64,
        virtual_available: u64,
        extended: u64,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalMemoryStatusEx(status: *mut Status) -> i32;
    }
    let mut status = Status { length: std::mem::size_of::<Status>() as u32, load: 0, total: 0, available: 0, page_total: 0, page_available: 0, virtual_total: 0, virtual_available: 0, extended: 0 };
    // SAFETY: a structure of the size said.
    (unsafe { GlobalMemoryStatusEx(&mut status) } != 0).then_some((status.available, status.total))
}

#[cfg(target_os = "macos")]
fn free_memory() -> Option<(u64, u64)> {
    Some((orbiters_core::mac_memory::available_memory()?, orbiters_core::mac_memory::physical_memory()?))
}

#[cfg(not(any(windows, target_os = "macos")))]
fn free_memory() -> Option<(u64, u64)> {
    None
}

/// This process at normal priority, or below it.
#[cfg(windows)]
fn normal_priority(normal: bool) {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> isize;
        fn SetPriorityClass(process: isize, class: u32) -> i32;
    }
    // SAFETY: this process, one of Windows' own classes (NORMAL_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS).
    unsafe { SetPriorityClass(GetCurrentProcess(), if normal { 0x20 } else { 0x4000 }) };
}

/// macOS and Linux start it at the usual priority.
#[cfg(not(windows))]
fn normal_priority(_normal: bool) {}

/// Free memory (`(available, total)`) is tight: under the larger of [`TIGHT_FREE`] and an eighth of the computer's.
fn memory_tight(memory: Option<(u64, u64)>) -> bool {
    memory.is_some_and(|(available, total)| available < TIGHT_FREE.max(total / 8))
}

#[cfg(test)]
mod memory_policy_tests {
    /// Batch 1202 footprint: tight is under 2 GB free, or under an eighth of a large computer's memory; unknown is never tight.
    #[test]
    fn memory_is_tight_under_two_gigabytes_or_an_eighth() {
        const GB: u64 = 1 << 30;
        assert!(super::memory_tight(Some((GB, 16 * GB))));
        assert!(!super::memory_tight(Some((3 * GB, 16 * GB))));
        assert!(super::memory_tight(Some((5 * GB, 64 * GB))), "an eighth of 64 GB is 8 GB");
        assert!(!super::memory_tight(Some((9 * GB, 64 * GB))));
        assert!(!super::memory_tight(None));
        assert!(super::IDLE_UNLOAD <= std::time::Duration::from_secs(5 * 60), "a short idle");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_reports_real_free_and_total_memory() {
        let (avail, total) = super::free_memory().expect("macOS free_memory");
        assert!(total >= 4 << 30 && avail > 0 && avail < total, "avail={avail} total={total}");
    }
}
