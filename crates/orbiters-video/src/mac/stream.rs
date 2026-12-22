//! AVPlayer owns the audio, network buffer and clock. Publish only the latest
//! picture, using the same fitted dimensions and readback budget as Windows.
use super::{av::*, vImagePermuteChannels_ARGB8888, vImageScale_ARGB8888};
use crate::stream::{fitted_size, next_look, transfer_due, Mailbox, StreamCommand as Command, StreamError, StreamFrame, StreamOptions, StreamState};
use crossbeam_channel::{Receiver, RecvTimeoutError};
use objc2::rc::{autoreleasepool, Retained};
use objc2::runtime::AnyObject;
use std::ffi::{c_char, CString};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[repr(C)]
#[derive(Default)]
struct Reading {
    duration: f64,
    position: f64,
    ready: bool,
    audio: bool,
    ended: bool,
    seeking: bool,
    waiting: bool,
}

unsafe extern "C" {
    fn orbit_stream_open(address: *const c_char, volume: f32) -> *mut AnyObject;
    fn orbit_stream_rate(player: &AnyObject, rate: f32);
    fn orbit_stream_sound(player: &AnyObject, volume: f32, muted: bool);
    fn orbit_stream_seek(player: &AnyObject, seconds: f64, exact: bool);
    fn orbit_stream_read(player: &AnyObject, reading: &mut Reading) -> i32;
    fn orbit_stream_picture(player: &AnyObject, pts: &mut f64) -> Pixel;
}

struct Image(Pixel);

impl Drop for Image {
    fn drop(&mut self) {
        unsafe { CFRelease(self.0.cast()) }
    }
}

struct Player {
    native: Object,
    options: StreamOptions,
    state: StreamState,
    start: Instant,
    last_copy: Option<Instant>,
    seek: Option<(f64, bool)>,
    muted: bool,
    shown: bool,
    rate_changed: bool,
    scaled: Vec<u8>,
}

impl Player {
    fn open(url: String, options: StreamOptions) -> Result<Self, StreamError> {
        let address = CString::new(url).map_err(|_| StreamError::Unsupported)?;
        let volume = options.volume.clamp(0., 1.);
        let native = unsafe { Retained::from_raw(orbit_stream_open(address.as_ptr(), volume)) }.ok_or(StreamError::Unsupported)?;
        if options.muted {
            unsafe { orbit_stream_sound(&native, volume, true) };
        }
        let (native_width, native_height) = options.announced_size.unwrap_or_default();
        let state = StreamState { volume, paused: !options.autoplay, rate: 1., native_width, native_height, ..Default::default() };
        Ok(Self {
            native,
            state,
            start: Instant::now(),
            last_copy: None,
            seek: (options.start_at_s > 0.).then_some((options.start_at_s, true)),
            muted: options.muted,
            shown: true,
            rate_changed: true,
            options,
            scaled: Vec::new(),
        })
    }

    fn command(&mut self, command: Command) {
        let s = &mut self.state;
        match command {
            Command::Open { .. } => {}
            Command::Play => {
                if s.ended {
                    self.seek = Some((0., true));
                }
                s.paused = false;
                self.rate_changed = true;
            }
            Command::Pause => {
                s.paused = true;
                self.rate_changed = true;
            }
            Command::Seek { to_s, exact } => self.seek = Some((to_s, exact)),
            Command::Rate(rate) => {
                s.rate = rate.clamp(0.5, 2.);
                self.rate_changed = true;
            }
            Command::Volume(_) | Command::Muted(_) => {
                if let Command::Volume(v) = command {
                    s.volume = v.clamp(0., 1.);
                }
                if let Command::Muted(m) = command {
                    self.muted = m;
                }
                unsafe { orbit_stream_sound(&self.native, s.volume, self.muted) };
            }
            Command::Shown(on) => {
                self.shown = on;
                self.last_copy = None;
            }
        }
    }

    fn tick(&mut self, mailbox: &Mailbox) -> Result<(), StreamError> {
        let mut r = Reading::default();
        match unsafe { orbit_stream_read(&self.native, &mut r) } {
            0 => {}
            2 => return Err(StreamError::Decode),
            3 => return Err(StreamError::Unsupported),
            _ => return Err(StreamError::Network),
        }
        let s = &mut self.state;
        if !r.ready {
            if self.start.elapsed().as_secs() >= 30 {
                return Err(StreamError::Network);
            }
            s.buffering = !s.paused;
            return Ok(());
        }
        s.ready = true;
        s.live = r.duration.is_infinite();
        s.duration_s = r.duration.max(0.);
        s.has_audio = r.audio;
        s.position_s = r.position.max(0.);
        if let Some((at, exact)) = self.seek.take().filter(|_| s.seekable()) {
            let at = at.clamp(0., (s.duration_s - 0.25).max(0.));
            unsafe { orbit_stream_seek(&self.native, at, exact) };
            r.seeking = true;
            r.ended = false;
            self.last_copy = None;
        }
        if self.rate_changed {
            unsafe { orbit_stream_rate(&self.native, if s.paused { 0. } else { s.rate as f32 }) };
            self.rate_changed = false;
        }
        s.ended = r.ended;
        s.paused |= r.ended;
        s.playing = !s.paused;
        s.buffering = s.playing && r.waiting;
        // A paused quality change is ready only when its new frame can replace the old one.
        s.seeking = r.seeking || (s.seeking && self.shown);
        if r.seeking || !self.shown || self.last_copy.is_some_and(|t| !transfer_due(self.options.max_fps, t.elapsed(), mailbox.unread())) {
            return Ok(());
        }
        let mut pts = 0.;
        let pixel = unsafe { orbit_stream_picture(&self.native, &mut pts) };
        if pixel.is_null() {
            return Ok(());
        }
        let pixel = Image(pixel);
        let frame = unsafe {
            with_pixels(pixel.0, false, |source| {
                anyhow::ensure!(source.width <= 8192 && source.height <= 8192 && source.width > 0 && source.height > 0, invalid());
                (s.native_width, s.native_height) = (source.width as u32, source.height as u32);
                (s.width, s.height) = fitted_size((s.native_width, s.native_height), (self.options.max_width, self.options.max_height));
                let (width, height) = (s.width as usize, s.height as usize);
                let mut rgba = vec![0; width * height * 4];
                let dest = Pixels { data: rgba.as_mut_ptr(), width, height, stride: width * 4 };
                let input = if (width, height) == (source.width, source.height) {
                    source
                } else {
                    self.scaled.resize(rgba.len(), 0);
                    let reduced = Pixels { data: self.scaled.as_mut_ptr(), ..dest };
                    anyhow::ensure!(vImageScale_ARGB8888(&source, &reduced, std::ptr::null_mut(), 0) == 0, invalid());
                    reduced
                };
                anyhow::ensure!(vImagePermuteChannels_ARGB8888(&input, &dest, [2, 1, 0, 3].as_ptr(), 0) == 0, invalid());
                // A paused quality change may show frame one from both players.
                static SERIAL: AtomicU64 = AtomicU64::new(1);
                Ok(StreamFrame { serial: SERIAL.fetch_add(1, Ordering::Relaxed), width: s.width, height: s.height, pts_s: pts, rgba })
            })
        }
        .map_err(|_| StreamError::Decode)?;
        self.last_copy = Some(Instant::now());
        s.first_frame_ms.get_or_insert(self.start.elapsed().as_millis() as u64);
        s.frames += 1;
        s.seeking = false;
        mailbox.publish(frame);
        Ok(())
    }
}

pub(crate) fn run(inbox: Receiver<Command>, state: Arc<Mutex<StreamState>>, mailbox: Arc<Mailbox>, repaint: Arc<dyn Fn() + Send + Sync>) {
    let fail = |e| {
        if let Ok(mut s) = state.lock() {
            s.error = Some(e);
            s.playing = false;
            s.buffering = false;
        }
        repaint();
    };
    let mut player = loop {
        match inbox.recv() {
            Ok(Command::Open { url, options }) => match autoreleasepool(|_| Player::open(url, options)) {
                Ok(p) => break p,
                Err(e) => return fail(e),
            },
            Ok(_) => continue,
            Err(_) => return,
        }
    };
    let mut pending = None;
    loop {
        let changed = pending.is_some() || !inbox.is_empty();
        let result = autoreleasepool(|_| {
            for command in pending.take().into_iter().chain(inbox.try_iter()) {
                player.command(command);
            }
            player.tick(&mailbox)
        });
        if let Err(e) = result {
            fail(e);
            break;
        }
        let s = &player.state;
        let redraw = if let Ok(mut old) = state.lock() {
            let update =
                changed || old.frames != s.frames || old.ready != s.ready || old.ended != s.ended || old.buffering != s.buffering || old.seeking != s.seeking;
            *old = s.clone();
            update
        } else {
            break;
        };
        if redraw {
            repaint();
        }
        let wait = next_look(player.options.fps_hint, s.playing, player.shown, !s.ready || s.seeking || (player.shown && player.last_copy.is_none()));
        match inbox.recv_timeout(wait) {
            Ok(command) => pending = Some(command),
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
    autoreleasepool(|_| drop(player));
}
