//! The hand player's engine: a network stream (YouTube's HLS `.m3u8` or progressive MP4, as the resolver gives it) played
//! by Windows Media Foundation's media engine (`IMFMediaEngine`) in frame-server mode, the way VRChat's AVPro players open
//! the same streams.
//!
//! - Decoding is the GPU's (DXVA): each new picture is drawn by Media Foundation into a D3D11 texture of ours
//!   (`TransferVideoFrame`), scaled down there to at most [`StreamOptions::max_width`], and read back once into an RGBA
//!   picture for whoever shows it ([`StreamPlayer::frame`]).
//! - The sound is the media engine's own: it plays on Windows' default output, or on the device named by
//!   [`StreamOptions::audio_endpoint`], at the player's volume. The clock everything is timed by is that sound's.
//! - Everything runs on one thread of its own; the caller only sends commands and reads a snapshot ([`StreamState`]).
//!
//! On macOS AVPlayer supplies the same clock, commands and frame mailbox.
//! Other systems compile a stub that refuses to open.
#[cfg(target_os = "macos")]
use crate::probe::stream as imp;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How a stream is opened.
#[derive(Clone, Debug)]
pub struct StreamOptions {
    /// Start playing as soon as it can.
    pub autoplay: bool,
    /// Where to start, in seconds (0 = the start; ignored for live streams).
    pub start_at_s: f64,
    /// Linear volume, 0..=1.
    pub volume: f32,
    /// Keep the slider value even when a replacement decoder starts muted.
    pub muted: bool,
    /// Widest picture handed out; taller or wider streams are scaled down on the GPU (aspect kept).
    pub max_width: u32,
    /// Tallest picture handed out.
    pub max_height: u32,
    /// Maximum transfers from the decoder per second. Zero follows the source.
    pub max_fps: u32,
    /// The WASAPI endpoint id of the output to play on (`None`: Windows' default output).
    pub audio_endpoint: Option<String>,
    /// The picture size the resolver announced, used until the stream says its own (Media Foundation reports 1920 x 1080
    /// for every HLS stream until its first picture is decoded).
    pub announced_size: Option<(u32, u32)>,
    /// The pictures a second the resolver announced (0: unknown): the engine's thread looks for a new picture twice a
    /// picture's time, not every 4 ms.
    pub fps_hint: f64,
}

impl Default for StreamOptions {
    fn default() -> Self {
        Self { autoplay: true, start_at_s: 0.0, volume: 1.0, muted: false, max_width: 1280, max_height: 720, max_fps: 0, audio_endpoint: None, announced_size: None, fps_hint: 0.0 }
    }
}

/// Why a stream stopped for good.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StreamError {
    /// The address could not be read (network, expired address).
    Network,
    /// A picture or the sound could not be decoded.
    Decode,
    /// The stream's format is not one this computer plays.
    Unsupported,
    /// Media Foundation could not start (no GPU device, no media engine).
    Engine(String),
    /// Anything else, with Media Foundation's code.
    Other(String),
}

/// What the player is doing, read by the page every frame without waiting on the engine.
#[derive(Clone, Debug, Default)]
pub struct StreamState {
    /// Width and height of the pictures handed out.
    pub width: u32,
    pub height: u32,
    /// The stream's own picture size.
    pub native_width: u32,
    pub native_height: u32,
    /// Seconds; `f64::INFINITY` for a live stream, 0 before it is known.
    pub duration_s: f64,
    pub position_s: f64,
    /// The media engine's own state.
    pub playing: bool,
    pub paused: bool,
    /// Waiting for data (after a start or a seek, or when the network is slow).
    pub buffering: bool,
    pub seeking: bool,
    pub ended: bool,
    /// Metadata arrived: duration and size are known.
    pub ready: bool,
    pub has_audio: bool,
    pub live: bool,
    pub rate: f64,
    pub volume: f32,
    pub error: Option<StreamError>,
    /// Pictures shown since the start.
    pub frames: u64,
    /// When the first picture came, in ms after the open.
    pub first_frame_ms: Option<u64>,
}

impl StreamState {
    /// Whether the stream can be moved in (not live, duration known).
    pub fn seekable(&self) -> bool {
        self.ready && !self.live && self.duration_s.is_finite() && self.duration_s > 0.0
    }
}

/// One picture, RGBA, top row first.
pub struct StreamFrame {
    pub serial: u64,
    pub width: u32,
    pub height: u32,
    /// The stream time it shows, in seconds.
    pub pts_s: f64,
    pub rgba: Vec<u8>,
}

/// What the caller asks of the player.
#[derive(Clone, Debug)]
pub enum StreamCommand {
    Play,
    Pause,
    /// Move to this many seconds. `exact` lands on that picture (a sync jump); otherwise the nearest key picture.
    Seek { to_s: f64, exact: bool },
    Volume(f32),
    Muted(bool),
    /// Playback speed, kept within 0.5..=2 (sync nudges use 0.96..=1.04).
    Rate(f64),
    /// Whether the pictures are looked at (`false`: the screen is under a menu). While they are not, none is drawn, copied
    /// or read; the sound and the clock go on, and the current picture is taken at once when they are looked at again.
    Shown(bool),
    /// The address to play (a player made by [`StreamPlayer::prepare`] waits for it): sent once.
    Open { url: String, options: StreamOptions },
}

/// The size pictures are handed out at: the stream's, scaled down to fit `max` with its aspect kept, even numbers.
pub fn fitted_size(native: (u32, u32), max: (u32, u32)) -> (u32, u32) {
    let (w, h) = (native.0.max(2) as f64, native.1.max(2) as f64);
    let scale = (max.0 as f64 / w).min(max.1 as f64 / h).min(1.0);
    let even = |v: f64| ((v.round() as u32) & !1).max(2);
    (even(w * scale), even(h * scale))
}

/// The newest picture, shared with whoever shows it.
#[derive(Default)]
pub(crate) struct Mailbox {
    frame: Mutex<Option<Arc<StreamFrame>>>,
    serial: AtomicU64,
    consumed: AtomicU64,
}

#[cfg(target_os = "macos")]
impl Mailbox {
    pub(crate) fn unread(&self) -> bool {
        self.serial.load(Ordering::Acquire) != self.consumed.load(Ordering::Acquire)
    }

    pub(crate) fn publish(&self, frame: StreamFrame) {
        let serial = frame.serial;
        if let Ok(mut slot) = self.frame.lock() {
            *slot = Some(Arc::new(frame));
            self.serial.store(serial, Ordering::Release);
        }
    }
}

// Do not consume a decoder tick until we can present it. Media Foundation
// advances with the audio clock and returns the latest picture on the next
// tick. An unread mailbox slows readback without stranding a paused seek.
#[cfg(any(windows, target_os = "macos", test))]
pub(crate) fn transfer_due(fps: u32, elapsed: std::time::Duration, unread: bool) -> bool {
    fps == 0 || elapsed.as_secs_f64() * f64::from(fps) >= if unread { 3.0 } else { 1.0 }
}

#[test]
fn an_unread_picture_slows_transfers_without_a_catch_up_burst() {
    use std::time::Duration;
    assert!(!transfer_due(24, Duration::from_millis(41), false));
    assert!(transfer_due(24, Duration::from_millis(42), false));
    assert!(!transfer_due(24, Duration::from_millis(120), true));
    assert!(transfer_due(24, Duration::from_millis(125), true));
    assert!(transfer_due(0, Duration::ZERO, true));
}

/// A stream playing on its own thread. Dropping it stops the stream and gives everything back.
pub struct StreamPlayer {
    state: Arc<Mutex<StreamState>>,
    mailbox: Arc<Mailbox>,
    commands: crossbeam_channel::Sender<StreamCommand>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl StreamPlayer {
    /// Opens `url` and starts the engine's thread. `on_frame` is called (from that thread) when a new picture or a new
    /// state is there to show: a repaint request.
    pub fn open(url: String, options: StreamOptions, on_frame: Arc<dyn Fn() + Send + Sync>) -> anyhow::Result<Self> {
        let player = Self::prepare(on_frame)?;
        player.start(url, options);
        Ok(player)
    }

    /// Starts the engine's thread and readies what needs no address (the GPU device, Media Foundation, the media engine:
    /// about 0.1 to 0.2 s) while the address is being found; [`StreamPlayer::start`] gives it.
    pub fn prepare(on_frame: Arc<dyn Fn() + Send + Sync>) -> anyhow::Result<Self> {
        let state = Arc::new(Mutex::new(StreamState { rate: 1.0, ..Default::default() }));
        let mailbox = Arc::new(Mailbox::default());
        let (commands, inbox) = crossbeam_channel::unbounded();
        #[cfg(any(windows, target_os = "macos"))]
        let thread = {
            let (state, mailbox) = (state.clone(), mailbox.clone());
            Some(std::thread::Builder::new().name("hand-player-stream".into()).spawn(move || imp::run(inbox, state, mailbox, on_frame))?)
        };
        #[cfg(not(any(windows, target_os = "macos")))]
        let thread = {
            let _ = (inbox, on_frame);
            anyhow::bail!("streams require Media Foundation or AVFoundation"); // i18n: not shown (callers check `SUPPORTED` first)
            #[allow(unreachable_code)]
            None
        };
        Ok(Self { state, mailbox, commands, thread })
    }

    /// Plays `url` on a player made by [`StreamPlayer::prepare`] (once).
    pub fn start(&self, url: String, options: StreamOptions) {
        if let Ok(mut s) = self.state.lock() {
            s.volume = options.volume;
        }
        self.send(StreamCommand::Open { url, options });
    }

    pub fn send(&self, command: StreamCommand) {
        let _ = self.commands.send(command);
    }

    pub fn state(&self) -> StreamState {
        self.state.lock().map(|s| s.clone()).unwrap_or_default()
    }

    /// The newest picture, if newer than `seen` (a serial the caller keeps). A `seen` beyond this stream's count is an
    /// older stream's (a video played before, or this one before it was opened again): its newest picture is new to the caller.
    pub fn frame_after(&self, seen: u64) -> Option<Arc<StreamFrame>> {
        if !newer(self.mailbox.serial.load(Ordering::Acquire), seen) {
            return None;
        }
        let frame = self.mailbox.frame.lock().ok()?.clone()?;
        self.mailbox.consumed.store(frame.serial, Ordering::Release);
        Some(frame)
    }
}

/// Whether the picture numbered `current` is new to a caller that last showed `seen`: one counted after it, or any of a
/// stream that started counting again (2026-12-13, sandbox: a second video stayed unseen until it had shown as many
/// pictures as the first).
fn newer(current: u64, seen: u64) -> bool {
    current > seen || (current > 0 && current < seen)
}

impl Drop for StreamPlayer {
    fn drop(&mut self) {
        // The thread sees the channel close and shuts the engine down.
        let (dead, _) = crossbeam_channel::bounded(0);
        self.commands = dead;
        if let Some(thread) = self.thread.take() {
            // Shutting the media engine down waits on its network reads: never hold the caller (a page) for it.
            let _ = std::thread::Builder::new().name("hand-player-join".into()).spawn(move || {
                let _ = thread.join();
            });
        }
    }
}

/// Access to the latest frame without keeping the decoder or its audio alive.
/// The Mac panel worker can read it even when the app window is occluded.
#[cfg(target_os = "macos")]
#[derive(Clone)]
pub struct FrameSource(Arc<Mailbox>);

#[cfg(target_os = "macos")]
impl FrameSource {
    pub fn latest(&self) -> Option<Arc<StreamFrame>> {
        let frame = self.0.frame.lock().ok()?.clone()?;
        self.0.consumed.store(frame.serial, Ordering::Release);
        Some(frame)
    }
}

#[cfg(target_os = "macos")]
impl StreamPlayer {
    pub fn frame_source(&self) -> FrameSource {
        FrameSource(self.mailbox.clone())
    }
}

/// The muxed profiles used for both MP4 and HLS on every supported Apple
/// silicon Mac. Do not promise a codec available only on some OS or chip versions.
#[cfg(target_os = "macos")]
pub fn playable_format(container: &str, video: &str, audio: &str) -> bool {
    matches!(container, "mp4" | "m3u8")
        && matches!(video.split('.').next(), Some("avc1" | "avc3" | "h264"))
        && matches!(audio, "mp4a.40.2" | "mp4a.40.5" | "mp4a.40.29" | "aac")
}

/// Window playback only. Game surfaces have their own requirements.
pub const SUPPORTED: bool = cfg!(any(windows, target_os = "macos"));

/// How often the engine's thread looks for a new picture when nothing else wakes it and the video's rate is unknown.
const TICK: Duration = Duration::from_millis(4);
/// While paused, hidden or ended: the clock and a stall are looked at this often (nothing changes between).
#[cfg(any(windows, target_os = "macos", test))]
const RESTING_TICK: Duration = Duration::from_millis(250);

/// How long the engine's thread waits for the next look: twice a picture's time while pictures are wanted and the video
/// plays (a picture shows at most half a picture late), at the resting pace otherwise. Right after a command or an event
/// (a seek, a play) it looks quickly, the picture they bring being due at once.
#[cfg(any(windows, target_os = "macos", test))]
pub(crate) fn next_look(fps_hint: f64, playing: bool, shown: bool, just_changed: bool) -> Duration {
    if just_changed {
        TICK
    } else if !(playing && shown) {
        RESTING_TICK
    } else if fps_hint >= 10.0 {
        Duration::from_secs_f64((0.5 / fps_hint).clamp(0.004, 0.025))
    } else {
        TICK
    }
}

#[test]
fn the_engine_looks_at_the_video_s_own_pace_and_rests_when_nothing_moves() {
    assert_eq!(next_look(30.0, true, true, false), Duration::from_secs_f64(1.0 / 60.0));
    assert_eq!(next_look(60.0, true, true, false), Duration::from_secs_f64(1.0 / 120.0));
    assert_eq!(next_look(0.0, true, true, false), TICK, "an unknown rate keeps the old pace");
    assert_eq!(next_look(30.0, false, true, false), RESTING_TICK, "paused");
    assert_eq!(next_look(30.0, true, false, false), RESTING_TICK, "under a menu");
    assert_eq!(next_look(30.0, false, false, true), TICK, "a seek's picture is taken at once");
}
/// A clock that has not moved for this long while playing is waiting for data.
#[cfg(windows)]
const STALLED_AFTER: Duration = Duration::from_millis(300);

#[cfg(windows)]
mod imp {
    use super::*;
    use crate::encoder::create_video_device;
    use std::time::Instant;
    use windows::core::{implement, Interface, BSTR, HSTRING};
    use windows::Win32::Foundation::{RECT, S_OK};
    use windows::Win32::Graphics::Direct3D11::*;
    use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC};
    use windows::Win32::Media::MediaFoundation::*;
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};

    /// The media engine's events, passed to the thread that owns it.
    #[implement(IMFMediaEngineNotify)]
    struct Notify(crossbeam_channel::Sender<(u32, usize, u32)>, Arc<dyn Fn() + Send + Sync>);

    impl IMFMediaEngineNotify_Impl for Notify_Impl {
        fn EventNotify(&self, event: u32, param1: usize, param2: u32) -> windows::core::Result<()> {
            let _ = self.0.send((event, param1, param2));
            (self.1)();
            Ok(())
        }
    }

    /// `OnVideoStreamTick` says S_FALSE when there is no new picture; the `windows` wrapper turns that into `Ok` too, and
    /// copying on every call drew the same picture hundreds of times a second (notes-player-tech A.3, trap 1).
    fn new_picture(engine: &IMFMediaEngine) -> Option<i64> {
        let _decode = orbiters_core::frame_progress::doing(orbiters_core::frame_progress::Work::Decode);
        let mut pts = 0i64;
        let hr = unsafe { (Interface::vtable(engine).OnVideoStreamTick)(engine.as_raw(), &mut pts) };
        (hr == S_OK).then_some(pts)
    }

    struct Com;
    impl Com {
        fn init() -> anyhow::Result<Self> {
            unsafe {
                CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
                if let Err(e) = MFStartup(MF_VERSION, MFSTARTUP_FULL) {
                    CoUninitialize();
                    return Err(e.into());
                }
            }
            Ok(Self)
        }
    }
    impl Drop for Com {
        fn drop(&mut self) {
            unsafe {
                let _ = MFShutdown();
                CoUninitialize();
            }
        }
    }

    /// The texture Media Foundation draws into, and the CPU copies read back from it (three, so a read never waits for
    /// the GPU to finish the copy just asked for).
    struct Target {
        width: u32,
        height: u32,
        texture: ID3D11Texture2D,
        staging: [ID3D11Texture2D; 3],
        next: usize,
        /// The staging copy written last, and the picture time it holds.
        pending: Option<(usize, f64)>,
    }

    impl Target {
        fn new(device: &ID3D11Device, width: u32, height: u32) -> anyhow::Result<Self> {
            let mut desc = D3D11_TEXTURE2D_DESC {
                Width: width,
                Height: height,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
                CPUAccessFlags: 0,
                MiscFlags: 0,
            };
            let make = |desc: &D3D11_TEXTURE2D_DESC| -> anyhow::Result<ID3D11Texture2D> {
                let mut texture = None;
                unsafe { device.CreateTexture2D(desc, None, Some(&mut texture))? };
                texture.ok_or_else(|| anyhow::anyhow!("no texture")) // i18n: not shown
            };
            let texture = make(&desc)?;
            desc.Usage = D3D11_USAGE_STAGING;
            desc.BindFlags = 0;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            let staging = [make(&desc)?, make(&desc)?, make(&desc)?];
            Ok(Self { width, height, texture, staging, next: 0, pending: None })
        }
    }

    pub(super) fn run(
        inbox: crossbeam_channel::Receiver<StreamCommand>,
        state: Arc<Mutex<StreamState>>,
        mailbox: Arc<Mailbox>,
        on_frame: Arc<dyn Fn() + Send + Sync>,
    ) {
        let fail = |e: StreamError| {
            if let Ok(mut s) = state.lock() {
                s.error = Some(e);
                s.playing = false;
                s.buffering = false;
            }
            on_frame();
        };
        let _com = match Com::init() {
            Ok(com) => com,
            Err(e) => return fail(StreamError::Engine(format!("Media Foundation: {e}"))), // i18n: not shown (log detail)
        };
        match play(&inbox, &state, &mailbox, &on_frame) {
            Ok(()) => {}
            Err(e) => fail(StreamError::Engine(format!("{e:#}"))),
        }
    }

    fn play(
        inbox: &crossbeam_channel::Receiver<StreamCommand>,
        state: &Mutex<StreamState>,
        mailbox: &Mailbox,
        on_frame: &Arc<dyn Fn() + Send + Sync>,
    ) -> anyhow::Result<()> {
        let (device, context) = create_video_device()?;
        let mut token = 0u32;
        let mut manager = None;
        unsafe { MFCreateDXGIDeviceManager(&mut token, &mut manager)? };
        let manager = manager.ok_or_else(|| anyhow::anyhow!("no DXGI device manager"))?; // i18n: not shown
        unsafe { manager.ResetDevice(&device, token)? };

        let (events_tx, events) = crossbeam_channel::unbounded();
        let notify: IMFMediaEngineNotify = Notify(events_tx, on_frame.clone()).into();
        let engine: IMFMediaEngine = unsafe {
            let factory: IMFMediaEngineClassFactory = CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER)?;
            let mut attributes = None;
            MFCreateAttributes(&mut attributes, 3)?;
            let attributes = attributes.ok_or_else(|| anyhow::anyhow!("no attributes"))?; // i18n: not shown
            attributes.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &notify)?;
            attributes.SetUnknown(&MF_MEDIA_ENGINE_DXGI_MANAGER, &manager)?;
            attributes.SetUINT32(&MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, DXGI_FORMAT_R8G8B8A8_UNORM.0 as u32)?;
            factory.CreateInstance(0, &attributes)?
        };
        // Everything after this point must end with the engine shut down, or its threads and the network reads stay.
        // The engine is ready: it waits for its address (made at the press, while the address is being found). Commands
        // sent before it (a pause, the volume) are kept for after it.
        let mut early = Vec::new();
        let opened = loop {
            match inbox.recv() {
                Ok(StreamCommand::Open { url, options }) => break Some((url, options)),
                Ok(other) => early.push(other),
                Err(_) => break None,
            }
        };
        let result = match opened {
            Some((url, options)) => drive(&engine, &device, &context, &url, &options, early, inbox, &events, state, mailbox, on_frame, Instant::now()),
            None => Ok(()),
        };
        unsafe {
            let _ = engine.Shutdown();
        }
        result
    }

    #[allow(clippy::too_many_arguments)]
    fn drive(
        engine: &IMFMediaEngine,
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        url: &str,
        options: &StreamOptions,
        early: Vec<StreamCommand>,
        inbox: &crossbeam_channel::Receiver<StreamCommand>,
        events: &crossbeam_channel::Receiver<(u32, usize, u32)>,
        state: &Mutex<StreamState>,
        mailbox: &Mailbox,
        on_frame: &Arc<dyn Fn() + Send + Sync>,
        opened: Instant,
    ) -> anyhow::Result<()> {
        let ex: Option<IMFMediaEngineEx> = engine.cast().ok();
        if let (Some(id), Ok(endpoint)) = (options.audio_endpoint.as_deref(), engine.cast::<IMFMediaEngineAudioEndpointId>()) {
            if let Err(e) = unsafe { endpoint.SetAudioEndpointId(&HSTRING::from(id)) } {
                eprintln!("[hand player] the sound stays on Windows' default output: {e}"); // i18n: not shown (log)
            }
        }
        let mut volume = options.volume.clamp(0.0, 1.0);
        let mut muted = options.muted;
        unsafe {
            engine.SetVolume(if muted { 0.0 } else { volume as f64 })?;
            engine.SetAutoPlay(options.autoplay)?;
            engine.SetPreload(MF_MEDIA_ENGINE_PRELOAD_AUTOMATIC)?;
            engine.SetSource(&BSTR::from(url))?;
            if options.autoplay {
                engine.Play()?;
            }
        }
        let mut target: Option<Target> = None;
        let mut size = options.announced_size.unwrap_or((1280, 720));
        let mut size_said = options.announced_size.is_some();
        let mut start_at = (options.start_at_s > 0.05).then_some(options.start_at_s);
        let mut serial = 0u64;
        let mut transferred = None::<Instant>;
        let mut seeking = false;
        let mut buffering = true;
        let mut ready = false;
        let mut error: Option<StreamError> = None;
        let mut frames = 0u64;
        let mut first_frame_ms = None;
        let mut changed = true;
        // The clock moving is what says it plays: Media Foundation's buffering events are not always paired (a
        // BUFFERINGSTARTED for HLS read-ahead with no BUFFERINGENDED was seen while it played on).
        let mut last_pos = -1.0f64;
        let mut last_move = Instant::now();
        let mut was_stalled = false;
        // An event the wait took off the channel, handled at the next turn.
        let mut taken: Option<(u32, usize, u32)> = None;
        // Whether anyone looks at the pictures (`StreamCommand::Shown`).
        let mut shown = true;
        // A command or an event this turn: the next look comes quickly.
        let mut just_changed = true;
        for command in early {
            apply(command, engine, &ex, &mut volume, &mut muted, &mut seeking, &mut start_at, ready, &mut shown);
        }

        loop {
            // Commands; a closed channel (the player dropped) ends the stream.
            loop {
                match inbox.try_recv() {
                    Ok(command) => {
                        changed = true;
                        just_changed = true;
                        apply(command, engine, &ex, &mut volume, &mut muted, &mut seeking, &mut start_at, ready, &mut shown);
                    }
                    Err(crossbeam_channel::TryRecvError::Empty) => break,
                    Err(crossbeam_channel::TryRecvError::Disconnected) => return Ok(()),
                }
            }

            // Events: the one the wait below took first, then the rest.
            while let Some((event, param1, param2)) = taken.take().or_else(|| events.try_recv().ok()) {
                changed = true;
                just_changed = true;
                let event = MF_MEDIA_ENGINE_EVENT(event as i32);
                match event {
                    MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA => {
                        ready = true;
                        if !size_said {
                            size = native_size(engine).unwrap_or(size);
                        }
                        if let Some(at) = start_at.take() {
                            if unsafe { engine.GetDuration() }.is_finite() {
                                seeking = true;
                                let _ = match &ex {
                                    Some(ex) => unsafe { ex.SetCurrentTimeEx(at, MF_MEDIA_ENGINE_SEEK_MODE_NORMAL) },
                                    None => unsafe { engine.SetCurrentTime(at) },
                                };
                            }
                        }
                    }
                    MF_MEDIA_ENGINE_EVENT_FORMATCHANGE => {
                        // HLS says 1920 x 1080 until its first picture: the real size comes with this (trap 2).
                        if let Some(native) = native_size(engine) {
                            size = native;
                            size_said = true;
                        }
                    }
                    MF_MEDIA_ENGINE_EVENT_WAITING | MF_MEDIA_ENGINE_EVENT_BUFFERINGSTARTED | MF_MEDIA_ENGINE_EVENT_STALLED => buffering = true,
                    MF_MEDIA_ENGINE_EVENT_PLAYING | MF_MEDIA_ENGINE_EVENT_BUFFERINGENDED | MF_MEDIA_ENGINE_EVENT_CANPLAY => buffering = false,
                    MF_MEDIA_ENGINE_EVENT_SEEKED => seeking = false,
                    MF_MEDIA_ENGINE_EVENT_ERROR => {
                        let code = param1 as u32;
                        error = Some(match code {
                            2 => StreamError::Network,
                            3 => StreamError::Decode,
                            4 => StreamError::Unsupported,
                            _ => StreamError::Other(format!("media engine error {code}, 0x{param2:08x}")), // i18n: not shown (log detail)
                        });
                    }
                    _ => {}
                }
            }

            // A new picture.
            let mut pictured = false;
            let unread = mailbox.consumed.load(Ordering::Acquire) != serial;
            if error.is_none() && shown && transferred.is_none_or(|t| super::transfer_due(options.max_fps, t.elapsed(), unread)) {
                if let Some(pts) = new_picture(engine) {
                    transferred = Some(Instant::now());
                    pictured = true;
                    let want = fitted_size(size, (options.max_width, options.max_height));
                    if target.as_ref().is_none_or(|t| (t.width, t.height) != want) {
                        target = Some(Target::new(device, want.0, want.1)?);
                    }
                    let t = target.as_mut().expect("made above");
                    let rect = RECT { left: 0, top: 0, right: t.width as i32, bottom: t.height as i32 };
                    let _decode = orbiters_core::frame_progress::doing(orbiters_core::frame_progress::Work::Decode);
                    if unsafe { engine.TransferVideoFrame(&t.texture, None, &rect, None) }.is_ok() {
                        let slot = t.next;
                        t.next = (t.next + 1) % t.staging.len();
                        unsafe { context.CopyResource(&t.staging[slot], &t.texture) };
                        // Read the copy asked for last time: the GPU has had a picture's time to make it.
                        if let Some((previous, pts_s)) = t.pending.replace((slot, pts as f64 / 1e7)) {
                            if let Some(rgba) = read_back(context, &t.staging[previous], t.width, t.height) {
                                serial += 1;
                                frames += 1;
                                if first_frame_ms.is_none() {
                                    first_frame_ms = Some(opened.elapsed().as_millis() as u64);
                                }
                                *mailbox.frame.lock().expect("frame lock") = Some(Arc::new(StreamFrame { serial, width: t.width, height: t.height, pts_s, rgba }));
                                mailbox.serial.store(serial, Ordering::Release);
                                changed = true;
                            }
                        }
                    }
                }
            }
            // No new picture this turn (paused, the last one): the copy asked for is read now. Else the picture a seek
            // lands on while paused (Stop's first picture, the timeline moved) never showed: it waited for the next.
            if error.is_none() && shown && !pictured {
                if let Some(t) = target.as_mut() {
                    if let Some((slot, pts_s)) = t.pending.take() {
                        if let Some(rgba) = read_back(context, &t.staging[slot], t.width, t.height) {
                            serial += 1;
                            frames += 1;
                            first_frame_ms.get_or_insert_with(|| opened.elapsed().as_millis() as u64);
                            *mailbox.frame.lock().expect("frame lock") = Some(Arc::new(StreamFrame { serial, width: t.width, height: t.height, pts_s, rgba }));
                            mailbox.serial.store(serial, Ordering::Release);
                            changed = true;
                        }
                    }
                }
            }

            let (position, running) = unsafe { (engine.GetCurrentTime(), !engine.IsPaused().as_bool() && !engine.IsEnded().as_bool()) };
            // End can arrive after the final texture and without another event.
            if !running && unsafe { engine.IsEnded().as_bool() } {
                changed |= state.lock().is_ok_and(|s| !s.ended);
            }
            if (position - last_pos).abs() > 1e-4 || !running {
                last_pos = position;
                last_move = Instant::now();
            }
            let stalled = running && error.is_none() && last_move.elapsed() > STALLED_AFTER;
            if stalled != was_stalled {
                was_stalled = stalled;
                changed = true;
            }
            if changed {
                changed = false;
                let (duration, position, paused, ended, rate, has_audio) = unsafe {
                    (engine.GetDuration(), engine.GetCurrentTime(), engine.IsPaused().as_bool(), engine.IsEnded().as_bool(), engine.GetPlaybackRate(), engine.HasAudio().as_bool())
                };
                let (w, h) = target.as_ref().map_or(fitted_size(size, (options.max_width, options.max_height)), |t| (t.width, t.height));
                if let Ok(mut s) = state.lock() {
                    s.width = w;
                    s.height = h;
                    (s.native_width, s.native_height) = size;
                    s.duration_s = if duration.is_nan() { 0.0 } else { duration };
                    s.live = duration.is_infinite();
                    s.position_s = position;
                    s.paused = paused;
                    s.playing = !paused && !ended && error.is_none();
                    s.ended = ended;
                    s.buffering = (stalled || (buffering && frames == 0)) && !paused && error.is_none();
                    s.seeking = seeking;
                    s.ready = ready;
                    s.rate = rate;
                    s.has_audio = has_audio;
                    s.volume = volume;
                    s.error = error.clone();
                    s.frames = frames;
                    s.first_frame_ms = first_frame_ms;
                }
                on_frame();
            } else if let Ok(mut s) = state.lock() {
                // Position moves every tick; the rest only on events.
                s.position_s = position;
            }

            if error.is_some() {
                // Keep the state readable and wait to be dropped.
                match inbox.recv() {
                    Ok(_) => continue,
                    Err(_) => return Ok(()),
                }
            }
            // Wakes at once for a command or an event; otherwise looks for the next picture at the video's pace (a
            // pending copy to read is read at the next quick look).
            let pending = target.as_ref().is_some_and(|t| t.pending.is_some());
            let wait = super::next_look(options.fps_hint, running, shown, just_changed || pending || frames == 0);
            just_changed = false;
            crossbeam_channel::select! {
                recv(inbox) -> command => match command {
                    Ok(command) => {
                        apply(command, engine, &ex, &mut volume, &mut muted, &mut seeking, &mut start_at, ready, &mut shown);
                        changed = true;
                        just_changed = true;
                    }
                    Err(_) => return Ok(()),
                },
                recv(events) -> event => {
                    // Handled at the top. Dropped here, a LOADEDMETADATA left the stream never ready: every seek waited for
                    // it (the window test of batch 1214).
                    taken = event.ok();
                    changed = true;
                }
                default(wait) => {}
            }
        }
    }

    /// Does what the caller asked.
    #[allow(clippy::too_many_arguments)]
    fn apply(
        command: StreamCommand,
        engine: &IMFMediaEngine,
        ex: &Option<IMFMediaEngineEx>,
        volume: &mut f32,
        muted: &mut bool,
        seeking: &mut bool,
        start_at: &mut Option<f64>,
        ready: bool,
        shown: &mut bool,
    ) {
        unsafe {
            match command {
                StreamCommand::Play => {
                    if engine.IsEnded().as_bool() {
                        let _ = engine.SetCurrentTime(0.0);
                    }
                    let _ = engine.Play();
                }
                StreamCommand::Pause => {
                    let _ = engine.Pause();
                }
                StreamCommand::Seek { to_s, exact } => {
                    let duration = engine.GetDuration();
                    let to = if duration.is_finite() && duration > 0.0 { to_s.clamp(0.0, (duration - 0.25).max(0.0)) } else { to_s.max(0.0) };
                    if !ready {
                        eprintln!("[stream] seek to {to:.2} s kept for when the stream is ready"); // i18n: not shown (log detail)
                        *start_at = Some(to);
                    } else {
                        *seeking = true;
                        let mode = if exact { MF_MEDIA_ENGINE_SEEK_MODE_NORMAL } else { MF_MEDIA_ENGINE_SEEK_MODE_APPROXIMATE };
                        let done = match ex {
                            Some(ex) => ex.SetCurrentTimeEx(to, mode),
                            None => engine.SetCurrentTime(to),
                        };
                        if let Err(e) = &done {
                            eprintln!("[stream] seek to {to:.2} s refused: {e}"); // i18n: not shown (log detail)
                            *seeking = false;
                        }
                    }
                }
                StreamCommand::Volume(v) => {
                    *volume = v.clamp(0.0, 1.0);
                    let _ = engine.SetVolume(if *muted { 0.0 } else { *volume as f64 });
                }
                StreamCommand::Muted(m) => {
                    *muted = m;
                    let _ = engine.SetVolume(if *muted { 0.0 } else { *volume as f64 });
                }
                StreamCommand::Rate(r) => {
                    let _ = engine.SetPlaybackRate(r.clamp(0.5, 2.0));
                }
                StreamCommand::Shown(on) => *shown = on,
                // Only the first is waited for (`play`); a second address is a caller's mistake.
                StreamCommand::Open { .. } => {}
            }
        }
    }

    fn native_size(engine: &IMFMediaEngine) -> Option<(u32, u32)> {
        let (mut w, mut h) = (0u32, 0u32);
        unsafe { engine.GetNativeVideoSize(Some(&mut w), Some(&mut h)).ok()? };
        (w >= 16 && h >= 16).then_some((w, h))
    }

    fn read_back(context: &ID3D11DeviceContext, staging: &ID3D11Texture2D, width: u32, height: u32) -> Option<Vec<u8>> {
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        let wait = orbiters_core::frame_progress::doing(orbiters_core::frame_progress::Work::GpuMap);
        unsafe { context.Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped)).ok()? };
        drop(wait);
        let row = width as usize * 4;
        let mut rgba = vec![0u8; row * height as usize];
        let pitch = mapped.RowPitch as usize;
        for y in 0..height as usize {
            let from = unsafe { std::slice::from_raw_parts((mapped.pData as *const u8).add(y * pitch), row) };
            rgba[y * row..(y + 1) * row].copy_from_slice(from);
        }
        unsafe { context.Unmap(staging, 0) };
        // The engine leaves alpha as it found it in some drivers: a picture is opaque.
        for px in rgba.chunks_exact_mut(4) {
            px[3] = 255;
        }
        Some(rgba)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_window_offers_the_avplayer_stream() {
        assert!(SUPPORTED);
    }

    #[test]
    fn a_stream_that_counts_again_is_shown_from_its_first_picture() {
        assert!(newer(5, 4) && !newer(4, 4) && !newer(0, 0));
        // A second video, or the same one opened again, counts from 1: its pictures show at once.
        assert!(newer(1, 7000) && newer(3, 7000));
        // Nothing yet in the new stream: nothing to show.
        assert!(!newer(0, 7000));
    }

    #[test]
    fn pictures_are_scaled_down_to_fit_with_their_aspect_and_never_up() {
        assert_eq!(fitted_size((1920, 1080), (1280, 720)), (1280, 720));
        assert_eq!(fitted_size((1280, 546), (1280, 720)), (1280, 546));
        assert_eq!(fitted_size((640, 360), (1280, 720)), (640, 360));
        assert_eq!(fitted_size((1080, 1920), (1280, 720)), (404, 720));
        assert_eq!(fitted_size((1920, 818), (1280, 720)), (1280, 544));
    }

    #[test]
    fn a_live_stream_is_not_seekable_and_neither_is_one_not_ready() {
        let live = StreamState { ready: true, live: true, duration_s: f64::INFINITY, ..Default::default() };
        assert!(!live.seekable());
        let early = StreamState { ready: false, duration_s: 600.0, ..Default::default() };
        assert!(!early.seekable());
        let vod = StreamState { ready: true, duration_s: 600.0, ..Default::default() };
        assert!(vod.seekable());
    }
}
