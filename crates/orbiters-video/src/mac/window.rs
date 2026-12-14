use super::{Picture, RecordingControl, RecordingOptions};
use crate::mixer::{AudioMixer, AudioPacket};
use anyhow::{anyhow, ensure, Result};
use objc2::rc::{autoreleasepool, Retained};
use objc2::runtime::AnyObject;
use orbiters_core::clock::now_ns;
use orbiters_core::mac_windows::{self, MacWindow};
use orbiters_i18n::tr;
use std::ffi::c_void;
use std::sync::Arc;
use std::time::{Duration, Instant};

unsafe extern "C" {
    fn orbit_capture_open(window: u32, pid: u32, width: u32, height: u32, batch: *const c_void, cancelled: extern "C" fn(*const c_void) -> bool) -> *mut AnyObject;
    fn orbit_resize(capture: &AnyObject, width: u32, height: u32);
    fn orbit_advance(capture: &AnyObject, age: &mut u64) -> i32;
    fn orbit_lock(capture: &AnyObject, panels: bool, width: &mut u32, height: &mut u32, stride: &mut usize) -> *const u8;
    fn orbit_unlock(capture: &AnyObject);
    fn orbit_blend(capture: &AnyObject, panel: &AnyObject, left: i32, top: i32, width: u32, height: u32) -> bool;
    fn orbit_sound(capture: &AnyObject, stereo: *mut f32, capacity: usize, age: &mut u64, lost: &mut bool) -> i32;
}

pub(super) struct GameAudio {
    handle: Retained<AnyObject>,
    packet: AudioPacket,
}

impl GameAudio {
    pub fn open(pid: u32) -> Option<Self> {
        let handle = autoreleasepool(|_| unsafe { Retained::from_raw(orbit_capture_open(0, pid, 2, 2, std::ptr::null(), cancelled)) })?;
        Some(Self { handle, packet: AudioPacket { at_ns: 0, samples: vec![0.0; 8192], channels: 2, frames: 0 } })
    }

    pub fn mix(&mut self, mixer: &mut AudioMixer, incomplete: &mut bool) -> Option<bool> {
        let mut received = false;
        let packet = &mut self.packet;
        for _ in 0..64 {
            let mut lost = false;
            let mut age = 0;
            let count = unsafe { orbit_sound(&self.handle, packet.samples.as_mut_ptr(), packet.samples.len() / 2, &mut age, &mut lost) };
            *incomplete |= lost;
            if count < 0 {
                return None;
            }
            if count == 0 {
                break;
            }
            packet.at_ns = now_ns().saturating_sub(age);
            packet.frames = count as u32;
            mixer.push(packet, 1.0);
            received = true;
        }
        Some(received)
    }
}

fn missing() -> anyhow::Error {
    anyhow!("{}", tr("VRChat's window was not found."))
}

fn no_frame() -> anyhow::Error {
    anyhow!("{}", tr("VRChat's window did not deliver a frame. Make sure it is not minimized."))
}

fn geometry(id: u32, owner: u32) -> Result<MacWindow> {
    mac_windows::window(id).filter(|window| window.owner == owner && window.width >= 2. && window.height >= 2.).ok_or_else(missing)
}

fn dimensions(window: &MacWindow) -> Result<(u32, u32)> {
    let scale = mac_windows::scale_of(window);
    let width = (window.width * scale).round() as u32;
    let height = (window.height * scale).round() as u32;
    ensure!((2..=8192).contains(&width) && (2..=8192).contains(&height), "{}", tr("Unsupported video size or frame rate."));
    Ok((width, height))
}

struct PanelBatch<'a> {
    control: &'a RecordingControl,
    until: Instant,
}

impl PanelBatch<'_> {
    fn cancelled(&self) -> bool {
        self.control.stopped() || Instant::now() >= self.until
    }

    fn open<T>(&self, opener: impl FnOnce() -> Result<T>) -> Option<T> {
        if self.cancelled() { None } else { opener().ok() }
    }
}

extern "C" fn cancelled(context: *const c_void) -> bool {
    unsafe { &*context.cast::<PanelBatch<'_>>() }.cancelled()
}

#[test]
fn slow_panel_openers_share_one_deadline_and_obey_stop() {
    for stop in [false, true] {
        let control = RecordingControl::default();
        let started = Instant::now();
        let batch = PanelBatch { control: &control, until: started + if stop { Duration::from_secs(2) } else { Duration::from_millis(50) } };
        let mut attempts = 0;
        for _ in 0..8 {
            batch.open(|| {
                attempts += 1;
                std::thread::sleep(Duration::from_millis(5));
                if stop {
                    control.stop();
                }
                while !cancelled(std::ptr::from_ref(&batch).cast()) {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Ok(())
            });
        }
        assert_eq!(attempts, 1);
        assert!(started.elapsed() < Duration::from_secs(1));
    }
}

struct Stream {
    handle: Retained<AnyObject>,
    window: MacWindow,
    size: (u32, u32),
}

struct OpenedPanels(Vec<Stream>);

unsafe impl Send for OpenedPanels {}

impl Stream {
    fn open(window: MacWindow, batch: Option<&PanelBatch<'_>>) -> Result<Self> {
        let size = dimensions(&window)?;
        let context = batch.map_or(std::ptr::null(), |batch| std::ptr::from_ref(batch).cast());
        let handle = unsafe { Retained::from_raw(orbit_capture_open(window.id, window.owner, size.0, size.1, context, cancelled)) }.ok_or_else(no_frame)?;
        Ok(Self { handle, window, size })
    }

    fn update(&mut self, window: MacWindow) -> Result<bool> {
        let size = dimensions(&window)?;
        let changed = self.window != window || self.size != size;
        if self.size != size {
            unsafe { orbit_resize(&self.handle, size.0, size.1) };
            self.size = size;
        }
        self.window = window;
        Ok(changed)
    }

    fn advance(&self) -> Result<Option<u64>> {
        let mut age = 0;
        match unsafe { orbit_advance(&self.handle, &mut age) } {
            1 => Ok(Some(now_ns().saturating_sub(age))),
            0 => Ok(None),
            _ => Err(missing()),
        }
    }
}

pub(super) struct Window {
    game: Stream,
    control: Arc<RecordingControl>,
    options: Option<RecordingOptions>,
    panels: Vec<Stream>,
    opening: Option<std::thread::JoinHandle<OpenedPanels>>,
    title: f64,
    checked: Instant,
    started: bool,
    hidden: Option<Instant>,
}

impl Window {
    pub fn open(id: u32, owner: u32, options: Option<RecordingOptions>, control: Arc<RecordingControl>) -> Result<Self> {
        ensure!(mac_windows::screen_recording() == Some(true), "{}", tr("Allow screen recording"));
        ensure!(id != 0 && owner != 0, "{}", tr("VRChat's window was not found."));
        let game = Stream::open(geometry(id, owner)?, None)?;
        let mut source = Self { game, control, options, panels: Vec::new(), opening: None, title: 0., checked: Instant::now(), started: false, hidden: None };
        source.refresh()?;
        Ok(source)
    }

    fn refresh(&mut self) -> Result<bool> {
        self.checked = Instant::now();
        let window = geometry(self.game.window.id, self.game.window.owner)?;
        if window.on_screen {
            self.hidden = None;
        } else if self.hidden.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(1) {
            return Err(missing());
        }
        let mut changed = self.game.update(window)?;
        self.title = mac_windows::title_points(&window, mac_windows::display_frame(&window));
        if let Some(options) = &self.options {
            let batch = PanelBatch { control: &self.control, until: self.checked + Duration::from_secs(2) };
            let requested = options.panels.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            let mut previous = std::mem::take(&mut self.panels);
            if self.opening.as_ref().is_some_and(|worker| worker.is_finished()) {
                if let Ok(opened) = self.opening.take().unwrap().join() {
                    previous.extend(opened.0);
                    changed = true;
                }
            }
            let mut missing = Vec::new();
            for panel in requested {
                if self.control.stopped() {
                    break;
                }
                if panel.id == 0 || panel.id == window.id || panel.owner == 0 {
                    continue;
                }
                let Ok(info) = geometry(panel.id, panel.owner) else { continue };
                if !info.on_screen || info.alpha == Some(0.) {
                    continue;
                }
                if let Some(index) = previous.iter().position(|old| old.window.id == panel.id && old.window.owner == panel.owner) {
                    let mut stream = previous.remove(index);
                    changed |= stream.update(info)? || index != 0;
                    self.panels.push(stream);
                } else if self.started {
                    missing.push(info);
                } else if let Some(stream) = batch.open(|| Stream::open(info, Some(&batch))) {
                    self.panels.push(stream);
                    changed = true;
                }
            }
            changed |= !previous.is_empty();
            if !missing.is_empty() && self.opening.is_none() {
                let control = self.control.clone();
                let until = batch.until;
                self.opening = std::thread::Builder::new().name("video-panels".into()).spawn(move || {
                    let batch = PanelBatch { control: &control, until };
                    let streams = missing.into_iter().filter_map(|info| {
                        batch.open(|| autoreleasepool(|_| Stream::open(info, Some(&batch))))
                    }).collect();
                    OpenedPanels(streams)
                }).ok();
            }
        }
        Ok(changed)
    }

    pub fn poll(&mut self, consume: impl FnOnce(Picture<'_>) -> Result<()>) -> Result<bool> {
        let mut changed = self.checked.elapsed() >= Duration::from_millis(120) && self.refresh()?;
        let mut arrival = self.game.advance()?;
        self.started |= arrival.is_some();
        self.panels.retain(|panel| match panel.advance() {
            Ok(stamp) => {
                arrival = arrival.max(stamp);
                true
            }
            Err(_) => {
                changed = true;
                false
            }
        });
        if !self.started || (!changed && arrival.is_none()) {
            return Ok(false);
        }
        let game = &self.game.handle;
        let (mut width, mut height, mut stride) = (0, 0, 0);
        let data = unsafe { orbit_lock(game, !self.panels.is_empty(), &mut width, &mut height, &mut stride) };
        ensure!(!data.is_null(), "{}", no_frame());
        struct Lock<'a>(&'a AnyObject);
        impl Drop for Lock<'_> {
            fn drop(&mut self) {
                unsafe { orbit_unlock(self.0) };
            }
        }
        let _lock = Lock(game);
        let frame = self.game.window;
        let scale_x = width as f64 / frame.width;
        let scale_y = height as f64 / frame.height;
        for panel in &self.panels {
            let info = panel.window;
            let left = ((info.x - frame.x) * scale_x).round() as i32;
            let top = ((info.y - frame.y) * scale_y).round() as i32;
            let panel_width = (info.width * scale_x).round() as u32;
            let panel_height = (info.height * scale_y).round() as u32;
            if panel_width <= 8192 && panel_height <= 8192 {
                ensure!(unsafe { orbit_blend(game, &panel.handle, left, top, panel_width, panel_height) }, "{}", no_frame());
            }
        }
        let rows = mac_windows::title_rows(height, frame.height, self.title);
        let pixels = unsafe { std::slice::from_raw_parts(data, stride * height as usize) };
        consume(Picture { pixels: &pixels[stride * rows as usize..], width, height: height - rows, stride, bgra: true, at: arrival.unwrap_or_else(now_ns) })?;
        Ok(true)
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        if let Some(worker) = self.opening.take() {
            let _ = worker.join();
        }
    }
}
