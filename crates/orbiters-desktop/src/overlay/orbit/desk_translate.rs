//! Translation on the desktop (REQUEST15 item 2; the orbit menu's Translation, `Settings::translate`): the text VRChat's window shows, read a few times a
//! second, and its translation laid over it on the screen, as VR's ([`crate::overlay::translate`]) lays it in the room. The same reader, translators, cache and
//! painting; what differs is where the picture comes from and where a translation goes:
//!
//! - the picture is VRChat's own window through Windows Graphics Capture: only its pixels, never a window over it (ours included), so nothing of ours is read;
//! - there is one picture, not two eyes: [`orbiters_translate::core::Core`] is given the same picture as both eyes, so every line lies at the fallback distance
//!   on its ray and its quad, seen through the same view, falls back on the line's own pixels ([`screen_rect`]);
//! - a translation is a window of ours ([`super::desktop::PanelWindow`], letting every click through) over the line, right where it is in VRChat's window.
//!
//! On a screen the view moves with the mouse and the keys, not with a head that is tracked, and nothing outside VRChat says where it looks (OSC gives no view;
//! the N4N0 avatar's eyes anchor gives yaw and pitch only, a frame or more late). The frames themselves say it (batch 1206): the follower ([`follow_run`], on
//! a capture of its own, every new frame of VRChat's window up to [`MOST_FRAMES`] a second) measures the view's turn on a quarter-size picture the graphics
//! card makes ([`orbiters_translate::view_track`], its field of view learnt from the turns), and finds each line shown about where the turn puts it
//! ([`orbiters_translate::desk_follow`]: its picture from the look that read it, carried through the turn, corrects for a step or a jump). So:
//!
//! - every line lies in the world, on its text's direction: the reader gets the view each look's picture was taken with, so a look read mid-turn places its
//!   lines right, and a line turned away from is kept a minute ([`AWAY_S`]): turning back finds it where it was, translated;
//! - each translation is put where its line will be when the screen next shows it ([`timing::shows_at`]: the follower's frame is a refresh or two old by
//!   then, the view moved on at its speed), every turn of the desktop's loop, which turns at the screen's pace while one shows;
//! - a translation fades only once its line is not found for a while in view ([`orbiters_translate::desk_follow::MISS_HIDE_S`]: its text went, changed or is
//!   hidden); found again far from where it showed, it fades in there, never leaps across;
//! - reading goes on while the view turns, and once a fast turn slows down a look is read at once.
//!
//! Before (batch 1130 M round 9 to batch 1205), the follower looked for each line's picture alone, a full search from where it last was, with the loop moving
//! translations 30 times a second and reading stopped while the view moved: at any speed past a slow turn translations stayed behind, went, and came back
//! where the text had been. Without the follower (its capture cannot start), the patches ([`Signature`]) still tell a view that moved: nothing is read
//! then and translations go, as before. While one of VRChat's menus or ours is up they go too, and reading waits (VR does the same), as the menus cover the
//! view. With VRChat's camera panel open and its Translate tile on, the camera's picture inside the panel is read and translated in the same way, Translation
//! itself on or not (batch 1206, as in a headset).

use orbiters_core::app_log::OrLog as _;
use orbiters_core::locks::*;
use super::desktop::{client_in_frame, Gpu, PanelWindow};
use crate::backend::Ctl;
pub(crate) use crate::overlay::translate_flat::{screen_rect, view};
use crate::overlay::translate::{self as vr_translate, LanFound, Nobody};
use crate::state::{Snapshot, TranslateState, TranslateStatus};
use egui::{pos2, Pos2, Rect, Vec2};
use orbiters_core::settings::{TranslateProvider, TranslateSettings};
use orbiters_translate::core::{Activity, Core, Quad, Reader, MOST_SHOWN};
use orbiters_translate::desk_follow::{DeskFollower, LookRef, Target, ViewNow};
use orbiters_translate::follow::Gray;
use orbiters_translate::geometry::{self, EyeView, V3};
use orbiters_translate::paint::Painted;
#[cfg(test)]
use orbiters_translate::place::Placed;
use orbiters_translate::view_track::{self, Lens, Pose, FOV_DEFAULT_DEG};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::Interface;
use windows::Graphics::Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession};
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Direct3D11::{
    ID3D11ShaderResourceView, ID3D11Texture2D, D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_BOX, D3D11_CPU_ACCESS_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ, D3D11_RESOURCE_MISC_GENERATE_MIPS,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::System::WinRT::Direct3D11::IDirect3DDxgiInterfaceAccess;
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;

/// How long a translation takes to appear, and to go.
const FADE: Duration = Duration::from_millis(160);
/// A translation's line found this much further than where it shows, from one frame to the next (client pixels): not followed there but found again
/// there, after it was lost (a fast turn followed its text at 40 to 80 pixels a frame in Enzo's recordings at 30 frames a second).
const LEAP_PX: f32 = 100.0;
/// This process's role, as the service names it ([`crate::children::start`]): its footprint row holds the model (batch 1203).
pub(crate) const ROLE: &str = "orbit-desktop"; // i18n: not shown (a process's role)
/// What the follower found counts this long; older, it no longer follows (it stopped, or VRChat's frames stopped coming).
const FOLLOW_FRESH: Duration = Duration::from_millis(200);
/// The follower measures the view's turn on frames this many times smaller (the graphics card makes them).
const SMALL: u32 = 4;
/// The follower's frames at most this many a second (VRChat may show more; the screen shows translations at its own pace).
const MOST_FRAMES: f64 = 144.0;
/// A translation is put where the view will be at most this far ahead of the follower's latest frame (seconds): past that the view's speed says too little.
const MOST_AHEAD_S: f64 = 0.06;
/// The capture's staging textures: the reading thread's (its look, its patches) come first, the follower's parts of a frame after.
const FOLLOW_SLOTS: usize = 16;
/// Translating by VRChat's camera alone (Translation itself off): the reader stays loaded this long after its panel closed, so that the camera closed and opened
/// again does not load it again (as in a headset).
const CAMERA_KEEP: Duration = Duration::from_secs(30);
/// Turned away from, a line is kept this long (seconds): turning back finds it, translated.
const AWAY_S: f64 = 60.0;
/// The view turning faster than this (radians a second) is a turn; slower than [`STILL`] after one, a look is read at once.
const TURNING: f32 = 0.5;
const STILL: f32 = 0.08;
/// How often the patches are looked at for a view that moved.
const SIGNATURE_EVERY: Duration = Duration::from_millis(100);
/// The part of the window read (left, top, width, height, percent): VRChat's own figures along its top edge (frames a second, its hints) left out.
const AREA_PCT: [u32; 4] = [2, 7, 96, 89];
/// A part this large or larger is read again about its middle at its own scale, every other look, for small text (as VR does about where the head looks).
const ZOOM_FROM: u32 = 1500;
const ZOOM_SIDE: u32 = 960;

/// Whether VRChat's window is read at all: translation on, and turned on on the desktop itself (`window_on`), whoever translates: nothing is read or sent
/// before (verify2-r15 S3).
pub(crate) fn reads_window(settings: &TranslateSettings) -> bool {
    settings.enabled && settings.window_on && orbiters_core::here::HERE.window_text
}

/// `p` (whole picture pixels, x, y, width, height) as percents of `size`.
fn pct(size: [u32; 2], p: [u32; 4]) -> [u32; 4] {
    [size[0] * p[0] / 100, size[1] * p[1] / 100, size[0] * p[2] / 100, size[1] * p[3] / 100]
}

/// Straight-alpha RGBA of `w` x `h` scaled to `to` with bilinear samples, then premultiplied: what a window of ours shows.
pub(crate) fn scaled_premultiplied(rgba: &[u8], w: u32, h: u32, to: [u32; 2]) -> Vec<u8> {
    let (tw, th) = (to[0].max(1), to[1].max(1));
    let mut out = vec![0u8; (tw * th * 4) as usize];
    if w == 0 || h == 0 || rgba.len() < (w * h * 4) as usize {
        return out;
    }
    let (sx, sy) = (w as f32 / tw as f32, h as f32 / th as f32);
    let at = |x: u32, y: u32| -> [f32; 4] {
        let i = ((y.min(h - 1) * w + x.min(w - 1)) * 4) as usize;
        // Premultiplied before mixing: a clear neighbour's colour does not bleed into the letters' edges.
        let a = rgba[i + 3] as f32 / 255.0;
        [rgba[i] as f32 * a, rgba[i + 1] as f32 * a, rgba[i + 2] as f32 * a, rgba[i + 3] as f32]
    };
    for y in 0..th {
        let fy = ((y as f32 + 0.5) * sy - 0.5).max(0.0);
        let (y0, ty) = (fy.floor() as u32, fy.fract());
        for x in 0..tw {
            let fx = ((x as f32 + 0.5) * sx - 0.5).max(0.0);
            let (x0, tx) = (fx.floor() as u32, fx.fract());
            let (a, b, c, d) = (at(x0, y0), at(x0 + 1, y0), at(x0, y0 + 1), at(x0 + 1, y0 + 1));
            let o = ((y * tw + x) * 4) as usize;
            for k in 0..4 {
                let top = a[k] + (b[k] - a[k]) * tx;
                let bottom = c[k] + (d[k] - c[k]) * tx;
                out[o + k] = (top + (bottom - top) * ty).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

// --------------------------------------------------------------------------------------------- whether the view moved

/// Small patches of VRChat's window, as grey means of their cells: what tells a view that turned or walked from one that stays (a sign's text does not move
/// unless the view does). Seven patches over the window, 6 x 6 cells of 8 pixels each.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Signature(Vec<f32>);

/// Where the patches are, in hundredths of the client area (their middles).
const PATCHES: [[u32; 2]; 7] = [[50, 50], [25, 30], [75, 30], [25, 72], [75, 72], [50, 22], [50, 82]];
const PATCH: u32 = 48;
const CELL: u32 = 8;

/// The patches in a client area of `client` pixels (x, y, width, height), in [`PATCHES`] order.
pub(crate) fn patch_rects(client: [u32; 2]) -> Vec<[u32; 4]> {
    PATCHES
        .iter()
        .map(|[px, py]| {
            let x = (client[0] * px / 100).saturating_sub(PATCH / 2).min(client[0].saturating_sub(PATCH));
            let y = (client[1] * py / 100).saturating_sub(PATCH / 2).min(client[1].saturating_sub(PATCH));
            [x, y, PATCH, PATCH]
        })
        .collect()
}

impl Signature {
    /// From each patch's BGRA (rows of `stride` bytes), in [`PATCHES`] order.
    pub(crate) fn of(patches: &[(&[u8], u32)]) -> Self {
        let mut out = Vec::with_capacity(patches.len() * 36);
        for (bgra, stride) in patches {
            for cy in 0..PATCH / CELL {
                for cx in 0..PATCH / CELL {
                    let mut sum = 0.0;
                    for y in cy * CELL..(cy + 1) * CELL {
                        for x in cx * CELL..(cx + 1) * CELL {
                            let i = (y * stride + x * 4) as usize;
                            let Some(p) = bgra.get(i..i + 3) else { continue };
                            sum += 0.114 * p[0] as f32 + 0.587 * p[1] as f32 + 0.299 * p[2] as f32;
                        }
                    }
                    out.push(sum / (CELL * CELL) as f32);
                }
            }
        }
        Self(out)
    }

    /// Whether the view moved between `self` and `now`: most patches changed (a turn or a step changes all of them; a video, a door, a person walking past
    /// changes one or two).
    pub(crate) fn moved(&self, now: &Signature) -> bool {
        if self.0.len() != now.0.len() {
            return true;
        }
        if self.0.is_empty() {
            return false;
        }
        let per = self.0.len() / PATCHES.len();
        let changed = self.0.chunks(per).zip(now.0.chunks(per)).filter(|(a, b)| a.iter().zip(b.iter()).map(|(x, y)| (x - y).abs()).sum::<f32>() / per as f32 > 6.0).count();
        changed * 2 > PATCHES.len()
    }
}

/// Whether the view moved since the last look, from the patches sampled between looks. Reset as a whole (a menu came and went, another window, another size):
/// a reset with "moving" left set kept every look from happening, so the translations stayed hidden for good (verify-r15).
#[derive(Clone, Debug, Default)]
pub(crate) struct Motion {
    /// The patches as the last look saw them; `None`: a look is due at once.
    looked: Option<Signature>,
    /// The patches last sampled.
    previous: Option<Signature>,
    moving: bool,
}

impl Motion {
    /// A sample of the patches between looks. Moved from what the last look saw: moving. Moving, and the same twice in a row: still again, and a look is due.
    pub(crate) fn sample(&mut self, now: Option<Signature>) {
        if let (Some(then), Some(n)) = (&self.looked, &now) {
            if then.moved(n) {
                self.moving = true;
            }
        }
        if self.moving && self.previous.as_ref().zip(now.as_ref()).is_some_and(|(p, n)| !p.moved(n)) {
            self.moving = false;
            self.looked = None;
        }
        self.previous = now;
    }

    /// A look was read: what it saw is what moves are measured from.
    pub(crate) fn looked(&mut self, seen: Option<Signature>) {
        self.looked = seen;
    }

    /// Everything known of the view forgotten: not moving, and a look due at once.
    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn moving(&self) -> bool {
        self.moving
    }

    /// A look is due at once (nothing read since the view last changed).
    pub(crate) fn needs_look(&self) -> bool {
        self.looked.is_none()
    }

    pub(crate) fn last_sample(&self) -> Option<Signature> {
        self.previous.clone()
    }
}

// --------------------------------------------------------------------------------------------- VRChat's window, captured

/// Windows Graphics Capture of VRChat's window, for the reading thread: a whole look, or its patches. Frames stay on the graphics card; only what is read comes
/// back.
struct Grab {
    gpu: Gpu,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    _item: GraphicsCaptureItem,
    size: (i32, i32),
    window: isize,
    /// The newest frame, kept until a newer one comes: patches and looks read the same frame when nothing moved.
    frame: Option<ID3D11Texture2D>,
    /// The last [`Grab::newest`] took a new frame.
    fresh: bool,
    /// When the kept frame was taken: seconds of the performance counter ([`timing::seconds`]).
    time: f64,
    /// Where the part read lies in the client area (VRChat's camera panel's picture, batch 1206; the client area's corner otherwise): every part asked for is
    /// in that part's pixels.
    offset: [u32; 2],
    staging: Vec<Option<(ID3D11Texture2D, u32, u32)>>,
    /// The client area made [`SMALL`] times smaller on the graphics card ([`Grab::small`]): a texture with its mipmaps and its view, for a client area of the
    /// size kept; `None` until asked, or when the card cannot make mipmaps of it (the client area is then read whole and made smaller here).
    mips: Option<(ID3D11Texture2D, ID3D11ShaderResourceView, [u32; 2])>,
    mips_failed: bool,
}

impl Grab {
    fn new(window: HWND, gpu: &Gpu) -> Result<Self, String> {
        let text = |what: &str, e: windows::core::Error| format!("{what}: {}", e.message());
        let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>().map_err(|e| text("capture item", e))?; // i18n: not shown (logged, never drawn)
        // SAFETY: a window handle; asking for one that is gone only fails.
        let item: GraphicsCaptureItem = unsafe { interop.CreateForWindow(window) }.map_err(|e| text("capture item", e))?; // i18n: not shown (logged, never drawn)
        let size = item.Size().map_err(|e| text("size", e))?;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&gpu.winrt, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, size).map_err(|e| text("frame pool", e))?; // i18n: not shown (logged, never drawn)
        let session = pool.CreateCaptureSession(&item).map_err(|e| text("session", e))?;
        // No pointer in the picture, and no yellow border: nobody is being recorded, the game's text is read.
        let _ = session.SetIsCursorCaptureEnabled(false);
        let _ = session.SetIsBorderRequired(false);
        session.StartCapture().map_err(|e| text("start", e))?;
        Ok(Self { gpu: gpu.clone(), pool, session, _item: item, size: (size.Width, size.Height), window: window.0 as isize, frame: None, fresh: false, time: 0.0, offset: [0, 0], staging: Vec::new(), mips: None, mips_failed: false })
    }

    /// The newest frame since the last call, kept; `false` when the window changed size (frames of its new size come next).
    fn newest(&mut self) -> bool {
        self.fresh = false;
        let mut newest = None;
        while let Ok(frame) = self.pool.TryGetNextFrame() {
            newest = Some(frame);
        }
        let Some(frame) = newest else { return true };
        let Ok(content) = frame.ContentSize() else { return true };
        if (content.Width, content.Height) != self.size {
            self.size = (content.Width, content.Height);
            let _ = self.pool.Recreate(&self.gpu.winrt, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, content);
            self.frame = None;
            return false;
        }
        let texture = frame.Surface().ok().and_then(|s| s.cast::<IDirect3DDxgiInterfaceAccess>().ok()).and_then(|a| {
            // SAFETY: the surface is a Direct3D 11 texture, as the pool was made for.
            unsafe { a.GetInterface::<ID3D11Texture2D>() }.ok()
        });
        if texture.is_some() {
            self.frame = texture;
            self.fresh = true;
            // The frame's time, on the performance counter's clock in 100 ns steps.
            self.time = frame.SystemRelativeTime().map_or_else(|_| timing::seconds(), |t| t.Duration as f64 / 1e7);
        }
        true
    }

    /// Where the part read lies in the frame: the client area's place in it, and the part's in that.
    fn origin(&self) -> (u32, u32) {
        let (dx, dy) = client_in_frame(HWND(self.window as *mut _));
        (dx + self.offset[0], dy + self.offset[1])
    }

    fn staging_for(&mut self, i: usize, width: u32, height: u32) -> Option<ID3D11Texture2D> {
        if self.staging.len() <= i {
            self.staging.resize_with(i + 1, || None);
        }
        if let Some((t, w, h)) = &self.staging[i] {
            if *w == width && *h == height {
                return Some(t.clone());
            }
        }
        let description = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
        };
        let mut staging: Option<ID3D11Texture2D> = None;
        // SAFETY: the description and the output are valid.
        unsafe { self.gpu.device.CreateTexture2D(&description, None, Some(&mut staging)) }.ok()?;
        let staging = staging?;
        self.staging[i] = Some((staging.clone(), width, height));
        Some(staging)
    }

    /// The part `[x, y, w, h]` of the client area of the kept frame, into `out` as BGRA rows of the returned stride. `None` when there is no frame, or the part
    /// is not wholly inside it (a frame of the window's older size).
    fn read(&mut self, slot: usize, part: [u32; 4], out: &mut Vec<u8>) -> Option<u32> {
        let texture = self.frame.clone()?;
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: a plain read of the texture's description into a local.
        unsafe { texture.GetDesc(&mut desc) };
        let frame = (desc.Width.min(self.size.0.max(0) as u32), desc.Height.min(self.size.1.max(0) as u32));
        let [left, top, right, bottom] = super::desktop::source_box(part, self.origin(), frame)?;
        let staging = self.staging_for(slot, part[2], part[3])?;
        let region = D3D11_BOX { left, top, front: 0, right, bottom, back: 1 };
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: both textures are this device's, of one format; the box lies inside the frame (`source_box`); the mapping is read within its pitch and height
        // and unmapped at once.
        unsafe {
            self.gpu.context.CopySubresourceRegion(&staging, 0, 0, 0, 0, &texture, 0, Some(&region));
            self.gpu.context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped)).ok()?;
            let pitch = mapped.RowPitch;
            let bytes = std::slice::from_raw_parts(mapped.pData as *const u8, (pitch * part[3]) as usize);
            out.clear();
            out.extend_from_slice(bytes);
            self.gpu.context.Unmap(&staging, 0);
            Some(pitch)
        }
    }

    /// Parts of the client area of the kept frame (`[x, y, w, h]`), in grey: all copied first, then each read, so the graphics card does them together. A part
    /// not wholly in the frame is `None`.
    fn read_many(&mut self, parts: &[[u32; 4]]) -> Vec<Option<Gray>> {
        let Some(texture) = self.frame.clone() else { return vec![None; parts.len()] };
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: a plain read of the texture's description into a local.
        unsafe { texture.GetDesc(&mut desc) };
        let frame = (desc.Width.min(self.size.0.max(0) as u32), desc.Height.min(self.size.1.max(0) as u32));
        let offset = self.origin();
        let copied: Vec<Option<ID3D11Texture2D>> = parts
            .iter()
            .enumerate()
            .map(|(i, part)| {
                let [left, top, right, bottom] = super::desktop::source_box(*part, offset, frame)?;
                let staging = self.staging_for(FOLLOW_SLOTS + i, part[2], part[3])?;
                let region = D3D11_BOX { left, top, front: 0, right, bottom, back: 1 };
                // SAFETY: both textures are this device's, of one format; the box lies inside the frame (`source_box`).
                unsafe { self.gpu.context.CopySubresourceRegion(&staging, 0, 0, 0, 0, &texture, 0, Some(&region)) };
                Some(staging)
            })
            .collect();
        parts.iter().zip(copied).map(|(part, staging)| self.mapped(&staging?, [part[2], part[3]])).collect()
    }

    /// A staging texture's `size` pixels, in grey.
    fn mapped(&self, staging: &ID3D11Texture2D, size: [u32; 2]) -> Option<Gray> {
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: the texture is a staging one of at least `size`; the mapping is read within its pitch and height and unmapped at once.
        unsafe {
            self.gpu.context.Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped)).ok()?;
            let pitch = mapped.RowPitch;
            let bytes = std::slice::from_raw_parts(mapped.pData as *const u8, (pitch * size[1]) as usize);
            let gray = Gray::from_bgra(bytes, pitch, size[0], size[1]);
            self.gpu.context.Unmap(staging, 0);
            Some(gray)
        }
    }

    /// The client area of the kept frame ([`SMALL`] times smaller, in grey): what the view's turn is measured on. The graphics card makes it (mipmaps: each
    /// pixel the mean of the ones it covers), so a sixteenth of the frame comes back.
    fn small(&mut self, client: [u32; 2]) -> Option<Gray> {
        let texture = self.frame.clone()?;
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: a plain read of the texture's description into a local.
        unsafe { texture.GetDesc(&mut desc) };
        let frame = (desc.Width.min(self.size.0.max(0) as u32), desc.Height.min(self.size.1.max(0) as u32));
        let [left, top, right, bottom] = super::desktop::source_box([0, 0, client[0], client[1]], self.origin(), frame)?;
        let small = [client[0] / SMALL, client[1] / SMALL];
        if small[0] < 16 || small[1] < 16 {
            return None;
        }
        if self.mips.as_ref().is_none_or(|m| m.2 != client) && !self.mips_failed {
            self.mips = self.made_mips(client);
            self.mips_failed = self.mips.is_none();
            if self.mips_failed {
                log_warn!("desk translate follow: no mipmaps here, the frame is made smaller by the processor"); // i18n: not shown (a log's line)
            }
        }
        let Some((mips, view, _)) = self.mips.clone() else {
            // Read whole and made smaller here.
            let mut bgra = Vec::new();
            let stride = self.read(0, [0, 0, client[0], client[1]], &mut bgra)?;
            let mut g = Gray::from_bgra(&bgra, stride, client[0], client[1]);
            let mut k = 1;
            while k < SMALL {
                g = g.half();
                k *= 2;
            }
            return Some(g);
        };
        let level = SMALL.trailing_zeros();
        let staging = self.staging_for(FOLLOW_SLOTS - 1, small[0], small[1])?;
        let region = D3D11_BOX { left, top, front: 0, right, bottom, back: 1 };
        let small_box = D3D11_BOX { left: 0, top: 0, front: 0, right: small[0], bottom: small[1], back: 1 };
        // SAFETY: the textures are this device's, of one format; the box lies inside the frame (`source_box`) and the mipmaps' first level is the client
        // area's size; the level copied out is at least `small` (mipmap sizes are rounded down).
        unsafe {
            self.gpu.context.CopySubresourceRegion(&mips, 0, 0, 0, 0, &texture, 0, Some(&region));
            self.gpu.context.GenerateMips(&view);
            self.gpu.context.CopySubresourceRegion(&staging, 0, 0, 0, 0, &mips, level, Some(&small_box));
        }
        self.mapped(&staging, small)
    }

    /// A texture of `client` pixels with its mipmaps down to [`SMALL`] times smaller, and the view the card makes them through.
    fn made_mips(&self, client: [u32; 2]) -> Option<(ID3D11Texture2D, ID3D11ShaderResourceView, [u32; 2])> {
        let description = D3D11_TEXTURE2D_DESC {
            Width: client[0],
            Height: client[1],
            MipLevels: SMALL.trailing_zeros() + 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
            CPUAccessFlags: 0,
            MiscFlags: D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32,
        };
        let mut texture: Option<ID3D11Texture2D> = None;
        // SAFETY: the description and the output are valid.
        unsafe { self.gpu.device.CreateTexture2D(&description, None, Some(&mut texture)) }.ok()?;
        let texture = texture?;
        let mut view: Option<ID3D11ShaderResourceView> = None;
        // SAFETY: a view of all of the texture's levels (no description), into a local.
        unsafe { self.gpu.device.CreateShaderResourceView(&texture, None, Some(&mut view)) }.ok()?;
        Some((texture, view?, client))
    }

    /// The patches' signature of the kept frame in a client area of `client` pixels.
    fn signature(&mut self, client: [u32; 2]) -> Option<Signature> {
        if client[0] < PATCH * 3 || client[1] < PATCH * 3 {
            return None;
        }
        let mut buffers: Vec<(Vec<u8>, u32)> = Vec::with_capacity(PATCHES.len());
        for (i, part) in patch_rects(client).into_iter().enumerate() {
            let mut out = Vec::new();
            let stride = self.read(1 + i, part, &mut out)?;
            buffers.push((out, stride));
        }
        let parts: Vec<(&[u8], u32)> = buffers.iter().map(|(b, s)| (b.as_slice(), *s)).collect();
        Some(Signature::of(&parts))
    }

    /// The whole client area of the kept frame, RGBA.
    fn picture(&mut self, client: [u32; 2]) -> Option<Vec<u8>> {
        let mut bgra = Vec::new();
        let stride = self.read(0, [0, 0, client[0], client[1]], &mut bgra)? as usize;
        let mut rgba = Vec::with_capacity((client[0] * client[1] * 4) as usize);
        for row in bgra.chunks(stride).take(client[1] as usize) {
            for px in row[..(client[0] as usize * 4).min(row.len())].chunks_exact(4) {
                rgba.extend_from_slice(&[px[2], px[1], px[0], 255]);
            }
        }
        (rgba.len() == (client[0] * client[1] * 4) as usize).then_some(rgba)
    }
}

/// VRChat's window's client area as its own frame shows it (Windows Graphics Capture: its pixels only, whatever lies over it), RGBA, once a frame comes
/// within `wait`; `None` otherwise. For a report's picture (verify2-r15 blocker 2).
pub(super) fn frame_of(window: HWND, client: [u32; 2], wait: Duration) -> Option<Vec<u8>> {
    if client[0] == 0 || client[1] == 0 {
        return None;
    }
    let gpu = Gpu::new().ok()?;
    let mut grab = Grab::new(window, &gpu).ok()?;
    let until = Instant::now() + wait;
    while Instant::now() < until {
        if grab.newest() && grab.frame.is_some() {
            if let Some(rgba) = grab.picture(client) {
                return Some(rgba);
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    None
}

impl Drop for Grab {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

// --------------------------------------------------------------------------------------------- the reading thread and the host

/// What the loop and the reading thread share.
#[derive(Default)]
struct Shared {
    /// VRChat's window and the part of its client area read (its size, and its corner in the client area), while it is on the screen; `None` otherwise. With
    /// VRChat's process, asked again before a capture starts.
    window: Option<(isize, [u32; 2], [u32; 2])>,
    /// The part read is VRChat's camera panel's picture (its Translate tile on, batch 1206): all of it is read, not the window's part clear of VRChat's figures.
    camera: bool,
    pid: u32,
    /// A menu (VRChat's or ours) covers the view: no reading, nothing shown.
    paused: bool,
    settings: Option<(TranslateSettings, String)>,
    /// The latest scene, the view of the look it was laid out in (its translations' sizes are that look's pixels), and that look's number.
    scene: Option<(orbiters_translate::core::Scene, EyeView, u64)>,
    /// The last look read, as the follower needs it: its number, its picture in grey (from which the follower takes each line's picture), the lines it read
    /// and the view it was taken with.
    look: Option<Arc<LookRef>>,
    /// The lines shown, as the follower follows them, and the look the translations shown come from.
    targets: (u64, Vec<Target>),
    /// The view and each line at the follower's latest frame, and when it was handed over.
    seen: Option<(Arc<ViewNow>, Instant)>,
    /// The view's turns by the frames' time, the last few seconds (the follower's): where it looked when a look's picture was taken.
    poses: VecDeque<(f64, Pose)>,
    /// The view moved since the last look (the patches: [`Motion`]), for when the follower does not follow the view.
    moving: bool,
    status: TranslateStatus,
    /// The built-in translator's model, when it is the one translating (batch 1203).
    model: vr_translate::ModelTrack,
}

/// What shows a translation: a window of ours on the screen, or, in the replay of a recording ([`tests::replay_a_recording`]), its picture drawn over a frame.
pub(crate) trait Surface: Sized {
    /// One of `px` pixels, not showing yet.
    fn made(px: [u32; 2]) -> Option<Self>;
    /// Its picture: premultiplied RGBA of its size.
    fn show(&mut self, premultiplied: &[u8]);
    fn px(&self) -> [u32; 2];
    /// Showing with its corner at `at` (screen pixels), at `alpha` of 255.
    fn put(&mut self, at: POINT, alpha: u8);
    fn take_down(&mut self);
}

impl Surface for PanelWindow {
    fn made(px: [u32; 2]) -> Option<Self> {
        PanelWindow::new(px[0], px[1], false).map_err(|e| log_warn!("translation window: {e}", e = e)).ok() // i18n: not shown (a log's line)
    }
    fn show(&mut self, premultiplied: &[u8]) {
        let [w, h] = self.size();
        self.picture(premultiplied, [0, 0, w, h]);
    }
    fn px(&self) -> [u32; 2] {
        self.size()
    }
    fn put(&mut self, at: POINT, alpha: u8) {
        self.place_if_changed(at, alpha);
    }
    fn take_down(&mut self) {
        self.hide();
    }
}

/// A translation on the screen: its window, the line it shows, where.
struct Shown<W> {
    window: W,
    track: u64,
    picture: Arc<Painted>,
    /// The outline its picture is drawn along (its window's pixels as laid out), a line seen slanted.
    outline: Option<[[f32; 2]; 4]>,
    /// Its middle's direction in the world as its look placed it (the follower's, once it follows the line, wins), and its size in that look's pixels.
    dir: V3,
    px: [u32; 2],
    /// The direction it last showed at: found again far from there, it fades in there rather than leaping across.
    shown_dir: Option<V3>,
    alpha: f32,
    to: f32,
}

/// The translations showing, each on its surface: placed from each scene, put where the follower has their lines in the world and the view will look when
/// the screen next shows them, faded in and out.
pub(crate) struct Labels<W> {
    shown: Vec<Shown<W>>,
}

impl<W> Default for Labels<W> {
    fn default() -> Self {
        Self { shown: Vec::new() }
    }
}

/// The desktop's translations: the reading thread and the follower while Translation is on, and a window for each translation shown.
#[derive(Default)]
pub struct Host {
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    /// Threads turned off that may still be in a look: joined once they end, never waited for.
    retired: Vec<std::thread::JoinHandle<()>>,
    labels: Labels<PanelWindow>,
    last_turn: Option<Instant>,
    status_sent: Option<(Instant, TranslateStatus)>,
    /// How long the state reported has lasted.
    stage: vr_translate::StageClock,
    remote_set: bool,
    /// VRChat's window, and the part read (size, corner), the translations shown were placed in.
    placed_in: Option<(isize, [u32; 2], [u32; 2])>,
    /// When VRChat's camera panel was last read with its Translate tile on: the reader stays loaded a while after it closed, as in a headset.
    camera_seen: Option<Instant>,
    /// The look the translations shown come from, and the view it was taken with.
    placed_look: u64,
    placed_view: Option<EyeView>,
    follower: Option<std::thread::JoinHandle<()>>,
    /// Since when On has waited for the last reader to finish.
    ending_since: Option<Instant>,
    /// How far ahead translations were put, and how far behind the follower's frames were, for the log.
    timing: PresentTally,
}

/// Where VRChat's window is this turn, for [`Host::update`].
#[derive(Clone, Copy, Debug)]
pub struct OnScreen {
    pub window: HWND,
    /// Its client area's corner on the screen, and its size.
    pub origin: Pos2,
    pub client: Vec2,
    /// VRChat's process.
    pub pid: u32,
}

impl Host {
    /// A turn of the desktop's loop: on or off as the setting says, VRChat's window where it is (`None`: not on the screen), `covered` while a menu of VRChat's or
    /// ours is up, `camera` VRChat's camera panel while ours show round it (its rim's outside, client pixels). With the camera's Translate tile on, its picture is
    /// read and translated, Translation itself on or not (batch 1206, as in a headset). Never waits.
    pub fn update(&mut self, snap: &Snapshot, backend: &Ctl, on: Option<OnScreen>, covered: bool, camera: Option<Rect>) {
        self.retired.retain(|t| !t.is_finished());
        let whole = reads_window(&snap.settings.translate);
        let camera_on = snap.settings.translate.camera && orbiters_core::here::HERE.window_text;
        let picture = camera.filter(|_| camera_on).zip(on).and_then(|(panel, o)| camera_area(panel, o.client));
        if picture.is_some() {
            self.camera_seen = Some(Instant::now());
        }
        let wanted = whole || (camera_on && self.camera_seen.is_some_and(|at| at.elapsed() < CAMERA_KEEP));
        if !wanted {
            if self.thread.is_some() {
                self.stop_thread();
            }
            self.labels.clear();
            // The model is let go once the thread ends (within a look and a decoder step): the page sees it go (batch 1203).
            let model = self.shared.locked().model.now(ROLE);
            self.report(backend, TranslateStatus { model, ending: !self.retired.is_empty(), ..Default::default() });
            return;
        }
        if !self.remote_set {
            // Orbiters' translation service through the desktop service, which holds the account's credential (as the VR overlay does).
            let backend = backend.clone();
            *vr_translate::REMOTE.locked() = Some(Arc::new(move |batch: &orbiters_translate::provider::Batch| backend.translate(batch.clone()).map_err(Into::into)));
            self.remote_set = true;
        }
        if self.thread.is_none() {
            // Turned on again while the last reader finishes (its look, its model): it goes first, so that two models are never in
            // memory at once (batch 1208): see [`vr_translate::last_reader_waits`].
            let model = self.shared.locked().model.now(ROLE);
            let holds = model.as_ref().is_some_and(|m| m.held != crate::state::ModelHeld::Released);
            if vr_translate::last_reader_waits(!self.retired.is_empty(), holds, &mut self.ending_since, Instant::now()) {
                self.report(backend, TranslateStatus { state: TranslateState::Starting, ending: true, model, ..Default::default() });
                return;
            }
            self.start();
        }
        let now = Instant::now();
        let dt = self.last_turn.map_or(0.0, |t| (now - t).as_secs_f32());
        self.last_turn = Some(now);
        // The part read: the camera's picture, else the whole window; neither (the camera closed a moment ago, Translation itself off): nothing read or shown.
        let area = on.map(|o| match picture {
            Some(a) => a,
            None => [0, 0, o.client.x.max(0.0) as u32, o.client.y.max(0.0) as u32],
        });
        let (scene, moving, status, seen) = {
            let mut s = self.shared.locked();
            s.window = on.zip(area).map(|(o, a)| (o.window.0 as isize, [a[2], a[3]], [a[0], a[1]]));
            s.camera = picture.is_some();
            s.pid = on.map_or(0, |o| o.pid);
            s.paused = covered || (picture.is_none() && !whole);
            s.settings = Some((snap.settings.translate.clone(), vr_translate::target(&snap.settings)));
            (s.scene.take(), s.moving, TranslateStatus { model: s.model.now(ROLE), ..s.status.clone() }, s.seen.clone())
        };
        // A menu over the view, another window, another size, the camera's picture or the window: what showed was for a view that may not be there when it comes
        // back (verify-r15).
        let now_in = on.zip(area).map(|(o, a)| (o.window.0 as isize, [a[2], a[3]], [a[0], a[1]]));
        let hide = covered || on.is_none() || (picture.is_none() && !whole);
        if hide || now_in != self.placed_in {
            self.labels.clear();
            self.placed_in = now_in;
        }
        if let Some((scene, view, look)) = scene.filter(|_| !hide) {
            self.labels.place(&scene.quads, &view);
            self.placed_look = look;
            self.placed_view = Some(view);
        }
        // What the follower follows: the lines showing, where they are in the world.
        let targets = self.labels.targets();
        {
            let mut s = self.shared.locked();
            if s.targets.0 != self.placed_look || s.targets.1 != targets {
                s.targets = (self.placed_look, targets);
            }
        }
        // Nothing over a menu, nothing where VRChat's window is not. The follower's latest frame while it comes, of this part's size.
        let client = now_in.map(|(_, c, _)| [c[0] as f32, c[1] as f32]);
        let origin = on.zip(now_in).map(|(o, (_, _, at))| pos2(o.origin.x + at[0] as f32, o.origin.y + at[1] as f32));
        let fresh = seen.filter(|(v, at)| at.elapsed() < FOLLOW_FRESH && v.lens.is_some_and(|l| Some(l.size) == client)).map(|(v, _)| v);
        // Each translation goes where the view will look when the screen next shows it (the follower's frame is a refresh or two old by then).
        let shows_at = timing::shows_at();
        if let Some(v) = &fresh {
            self.timing.turn(shows_at - v.t, v.rate);
            self.timing.note_every(Duration::from_secs(10));
        }
        let shown_now = self.labels.animate(dt, hide, moving, fresh.as_deref().map(|v| (v, shows_at)), self.placed_view.as_ref(), origin);
        self.shared.locked().status.shown = shown_now;
        self.report(backend, TranslateStatus { shown: shown_now, ..status });
    }

    /// Whether a translation shows or fades: the desktop's loop then turns at the screen's pace, so that each moves as its text does.
    pub fn showing(&self) -> bool {
        self.labels.shown.iter().any(|s| s.alpha > 0.0 || s.to > 0.0)
    }

    /// Each translation showing laid again, in order: where ours lie changed ([`super::desktop::stack`]).
    pub fn raise(&self) {
        for w in self.windows() {
            w.raise();
        }
    }

    /// The windows of the translations showing: they lie with ours ([`super::desktop::stack`]).
    pub fn windows(&self) -> impl Iterator<Item = &PanelWindow> {
        self.labels.shown.iter().map(|s| &s.window).filter(|w| w.presented())
    }

    fn start(&mut self) {
        self.stop = Arc::new(AtomicBool::new(false));
        let status = TranslateStatus { state: TranslateState::Starting, ..Default::default() };
        self.shared = Arc::new(Mutex::new(Shared { status, ..Default::default() }));
        let (shared, stop) = (self.shared.clone(), self.stop.clone());
        self.thread = std::thread::Builder::new().name("desk translate".into()).spawn(move || run(&shared, &stop)).ok(); // i18n: not shown (a thread's name)
        let (shared, stop) = (self.shared.clone(), self.stop.clone());
        self.follower = std::thread::Builder::new().name("desk translate follow".into()).spawn(move || follow_run(&shared, &stop)).ok(); // i18n: not shown (a thread's name)
    }

    fn stop_thread(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        vr_translate::stop_downloads();
        if let Some(t) = self.thread.take() {
            self.retired.push(t);
        }
        if let Some(t) = self.follower.take() {
            self.retired.push(t);
        }
    }

    fn report(&mut self, backend: &Ctl, mut status: TranslateStatus) {
        self.stage.stamp(&mut status);
        let due = self.status_sent.as_ref().is_none_or(|(at, last)| *last != status && at.elapsed() >= Duration::from_millis(500));
        if due {
            backend.translate_status(status.clone());
            self.status_sent = Some((Instant::now(), status));
        }
    }
}

/// The part of the client area of `client` pixels that VRChat's camera panel shows its picture in, its rim's outside at `panel` ([`super::detect::CAMERA_PANEL`]):
/// inside the rim (8 pixels of its 616 wide, as [`super::detect`] measured it) and a pixel more. `None` when it is not wholly in the window, or too small to read.
fn camera_area(panel: Rect, client: Vec2) -> Option<[u32; 4]> {
    let rim = (panel.width() * 8.0 / super::detect::CAMERA_PANEL[0]).round().max(3.0) + 1.0;
    let inner = panel.shrink(rim);
    let (x0, y0) = (inner.min.x.ceil(), inner.min.y.ceil());
    let (x1, y1) = (inner.max.x.floor(), inner.max.y.floor());
    (x0 >= 0.0 && y0 >= 0.0 && x1 <= client.x && y1 <= client.y && x1 - x0 >= 160.0 && y1 - y0 >= 90.0).then(|| [x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32])
}

/// Where a quad shows on the screen: its window's middle direction, its size, and, a line seen slanted (narrower at its far end), its corners in the
/// window's pixels, along which its picture is drawn.
struct LabelAt {
    dir: V3,
    px: [u32; 2],
    outline: Option<[[f32; 2]; 4]>,
}

/// The middle's direction of a quad seen from the eye at the origin, and its size in pixels of a view of `f` pixels a unit tangent.
fn quad_on_screen(q: &Quad, view: &EyeView) -> Option<LabelAt> {
    let c = geometry::origin(&q.pose);
    let d = geometry::norm(c);
    if d <= 1e-4 {
        return None;
    }
    let towards = |middle: [f32; 2]| {
        let ray = view.ray(middle).1;
        geometry::scale(ray, 1.0 / geometry::norm(ray).max(1e-6))
    };
    // Batch 1209 (Enzo's board at an angle): a line seen slanted gets a window as large as its outline's box, its picture drawn along the outline, clear
    // about it; an upright window left one end's letters standing out above it and the other's below.
    if let Some(outline) = q.outline_from(view).and_then(|o| orbiters_translate::paint::slanted_cover(&o)) {
        let (lo, hi) = outline.iter().fold(([f32::MAX; 2], [f32::MIN; 2]), |(lo, hi), p| ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])]));
        let (lo, hi) = ([lo[0].floor(), lo[1].floor()], [hi[0].ceil(), hi[1].ceil()]);
        let px = [(hi[0] - lo[0]).max(1.0) as u32, (hi[1] - lo[1]).max(1.0) as u32];
        if px[0] <= 8192 && px[1] <= 8192 {
            let outline = outline.map(|p| [p[0] - lo[0], p[1] - lo[1]]);
            return Some(LabelAt { dir: towards([(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0]), px, outline: Some(outline) });
        }
    }
    // As large as it is seen in the look's picture, about the middle of its outline there (batch 1209): off the picture's
    // middle a line is larger than its angle times the pixels a radian, and a window that size about its centre's direction
    // left the line's ends standing out, more on one side.
    let f = view.pixels_per_radian();
    let (dir, [w, h]) = match q.seen_from(view) {
        Some((middle, size)) => (towards(middle), size),
        None => (geometry::scale(c, 1.0 / d), [q.width / d * f, q.height / d * f]),
    };
    Some(LabelAt { dir, px: [w.round().max(1.0) as u32, h.round().max(1.0) as u32], outline: None })
}

/// What a window of `to` pixels shows of `picture`: scaled to it, or drawn along `outline` (its pixels as `px` laid it out, stretched to `to`).
fn window_pixels(picture: &Painted, outline: Option<&[[f32; 2]; 4]>, px: [u32; 2], to: [u32; 2]) -> Vec<u8> {
    let Some(outline) = outline else { return scaled_premultiplied(&picture.rgba, picture.width, picture.height, to) };
    let (sx, sy) = (to[0] as f32 / px[0].max(1) as f32, to[1] as f32 / px[1].max(1) as f32);
    let outline = outline.map(|p| [p[0] * sx, p[1] * sy]);
    let Some((at, size, drawn)) = orbiters_translate::paint::on_outline(&picture.rgba, picture.width, picture.height, &outline) else {
        return scaled_premultiplied(&picture.rgba, picture.width, picture.height, to);
    };
    // Into the window's own pixels (the outline's box may round a pixel off them).
    let mut out = vec![0u8; (to[0] * to[1] * 4) as usize];
    for y in 0..size[1] {
        let ty = at[1] + y as i32;
        if ty < 0 || ty >= to[1] as i32 {
            continue;
        }
        for x in 0..size[0] {
            let tx = at[0] + x as i32;
            if tx < 0 || tx >= to[0] as i32 {
                continue;
            }
            let (s, o) = (((y * size[0] + x) * 4) as usize, ((ty as u32 * to[0] + tx as u32) * 4) as usize);
            out[o..o + 4].copy_from_slice(&drawn[s..s + 4]);
        }
    }
    out
}

/// Whether two outlines are the same within a pixel (both upright, or both slanted with their corners where they were).
fn same_outline(a: Option<&[[f32; 2]; 4]>, b: Option<&[[f32; 2]; 4]>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => a.iter().zip(b).all(|(p, q)| (p[0] - q[0]).abs() <= 1.0 && (p[1] - q[1]).abs() <= 1.0),
        _ => false,
    }
}

impl<W: Surface> Labels<W> {
    /// The scene's quads onto the windows (`view`: the look they were laid out in): a line keeps its window while it shows; lines no longer wanted fade out.
    fn place(&mut self, quads: &[Quad], view: &EyeView) {
        let wanted: Vec<(&Quad, LabelAt)> = quads.iter().take(MOST_SHOWN).filter_map(|q| quad_on_screen(q, view).map(|o| (q, o))).collect();
        for s in &mut self.shown {
            if !wanted.iter().any(|(q, _)| q.track == s.track) {
                s.to = 0.0;
            }
        }
        for (q, LabelAt { dir, px, outline }) in wanted {
            let at = self.shown.iter().position(|s| s.track == q.track);
            let fresh = |q: &Quad| -> Option<W> {
                let mut window = W::made(px)?;
                window.show(&window_pixels(&q.picture, outline.as_ref(), px, px));
                Some(window)
            };
            match at {
                // About its size (a look reads a line a pixel taller or shorter): the window it has.
                Some(i) if self.shown[i].window.px().iter().zip(px).all(|(a, b)| (*a as f32 - b as f32).abs() <= (0.04 * b as f32).max(2.0)) => {
                    let s = &mut self.shown[i];
                    if !Arc::ptr_eq(&s.picture, &q.picture) || !same_outline(s.outline.as_ref(), outline.as_ref()) {
                        let have = s.window.px();
                        s.window.show(&window_pixels(&q.picture, outline.as_ref(), px, have));
                        s.picture = q.picture.clone();
                        s.outline = outline;
                    }
                    s.dir = dir;
                    s.to = 1.0;
                }
                Some(i) => {
                    // Another size: a window of its size, shown at once where it showed.
                    if let Some(window) = fresh(q) {
                        let was = &mut self.shown[i];
                        was.window.take_down();
                        *was = Shown { window, track: q.track, picture: q.picture.clone(), outline, dir, px, shown_dir: was.shown_dir, alpha: was.alpha, to: 1.0 };
                    }
                }
                None => {
                    if let Some(window) = fresh(q) {
                        self.shown.push(Shown { window, track: q.track, picture: q.picture.clone(), outline, dir, px, shown_dir: None, alpha: 0.0, to: 1.0 });
                    }
                }
            }
        }
    }

    /// Fades each toward where it goes and puts it on the screen over VRChat's window (its corner at `origin`). With the follower's latest frame (`seen`, and when
    /// the screen next shows what is placed now): where its line is in the world, through the view as it will be then (moved on at its speed), shown while the
    /// follower finds it ([`orbiters_translate::desk_follow::LineNow::shows`]); one the follower does not have yet (a look read it a moment ago) waits for it. Without the follower: where the
    /// last look saw it (`fallback`), while the view is still (`moving`: it goes). `hide`: all go at once (a menu, no window). Found again far from where it
    /// showed, it fades in there, never leaps across. Says how many show.
    fn animate(&mut self, dt: f32, hide: bool, moving: bool, seen: Option<(&ViewNow, f64)>, fallback: Option<&EyeView>, origin: Option<Pos2>) -> u32 {
        for s in &mut self.shown {
            let (visible, at) = match seen {
                Some((v, when)) => {
                    let line = v.line(s.track);
                    let dir = line.map_or(s.dir, |l| l.dir);
                    let at = v.lens.and_then(|lens| lens.project(&v.pose_at(when, MOST_AHEAD_S).rows(), dir).map(|c| (c, dir, lens.f())));
                    (line.is_some_and(|l| l.shows(v.t)), at)
                }
                None => (!moving, fallback.and_then(|view| view.project(s.dir).map(|c| (c, s.dir, view.pixels_per_radian())))),
            };
            if let (Some((_, dir, f)), Some(was)) = (at, s.shown_dir) {
                if s.alpha > 0.0 && geometry::dot(dir, was).clamp(-1.0, 1.0).acos() * f > LEAP_PX {
                    s.alpha = 0.0;
                }
            }
            let step = if hide { 1.0 } else { dt / FADE.as_secs_f32() };
            let to = if hide || !visible || at.is_none() { 0.0 } else { s.to };
            s.alpha = if to > s.alpha { (s.alpha + step).min(to) } else { (s.alpha - step).max(to) };
            match (origin, at) {
                (Some(o), Some((c, dir, _))) if s.alpha > 0.0 => {
                    let at = POINT { x: (o.x + c[0] - s.px[0] as f32 / 2.0).round() as i32, y: (o.y + c[1] - s.px[1] as f32 / 2.0).round() as i32 };
                    s.window.put(at, (s.alpha * 255.0).round() as u8);
                    s.shown_dir = Some(dir);
                }
                _ => {
                    s.window.take_down();
                    if s.alpha == 0.0 {
                        s.shown_dir = None;
                    }
                }
            }
        }
        self.shown.retain(|s| s.to > 0.0 || s.alpha > 0.0);
        self.shown.iter().filter(|s| s.alpha > 0.5).count() as u32
    }

    fn clear(&mut self) {
        for s in &mut self.shown {
            s.window.take_down();
        }
        self.shown.clear();
    }

    /// What the follower follows: the lines wanted, their direction as placed and their size.
    fn targets(&self) -> Vec<Target> {
        self.shown.iter().filter(|s| s.to > 0.0).map(|s| Target { track: s.track, dir: s.dir, size: [s.px[0] as f32, s.px[1] as f32] }).collect()
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        vr_translate::stop_downloads();
    }
}

/// What a look read, followed (and so asked of the translator) only while translation is still wanted: turned off during the read, nothing is. `None` then.
#[allow(clippy::too_many_arguments)]
fn follow_unless_stopped(
    core: &mut Core,
    stop: &AtomicBool,
    now: f64,
    look: &orbiters_translate::pipeline::Look,
    lines: orbiters_translate::pipeline::ReadLines,
    timings: orbiters_translate::pipeline::Timings,
    gaze: ([f32; 3], [f32; 3]),
) -> Option<orbiters_translate::core::Scene> {
    if stop.load(Ordering::Relaxed) {
        return None;
    }
    Some(core.follow(now, look, lines, timings, gaze))
}

/// The follower: the view's turn and each line shown, in every new frame of VRChat's window ([`DeskFollower`]), on a capture of its own, so a look being read
/// meanwhile (a third of a second) never holds it up. The turn is measured on a quarter-size picture the graphics card makes; each line is looked for in a
/// small part of the whole-size frame about where the turn puts it. What it finds goes to the host ([`Shared::seen`]) and the turns by time to the reading
/// thread ([`Shared::poses`]). Nothing while a menu is up or VRChat's window is not on the screen.
fn follow_run(shared: &Mutex<Shared>, stop: &AtomicBool) {
    let Some(gpu) = Gpu::new().map_err(|e| log_warn!("desk translate follow: {e}", e = e)).ok() else { return }; // i18n: not shown (a log's line)
    let mut grab: Option<Grab> = None;
    let mut follower: Option<DeskFollower> = None;
    let mut tally = FollowTally::default();
    let mut last_t = f64::MIN;
    while !stop.load(Ordering::Relaxed) {
        let (window, paused, pid, targets, look) = {
            let s = shared.locked();
            (s.window, s.paused, s.pid, s.targets.clone(), s.look.clone())
        };
        let Some((hwnd, client, offset)) = window else {
            follower = None;
            std::thread::sleep(Duration::from_millis(30));
            continue;
        };
        if grab.as_ref().is_none_or(|g| g.window != hwnd) {
            grab = Some(&gpu).filter(|_| super::desktop::is_vrchat_window(HWND(hwnd as *mut _), pid)).and_then(|g| Grab::new(HWND(hwnd as *mut _), g).map_err(|e| log_warn!("desk translate follow: {e}", e = e)).ok()); // i18n: not shown (a log's line)
            follower = None;
            if grab.is_none() {
                std::thread::sleep(Duration::from_millis(500));
                continue;
            }
        }
        let Some(g) = grab.as_mut() else { continue };
        if g.offset != offset {
            // The camera's picture and the window are not one view.
            g.offset = offset;
            follower = None;
        }
        if !g.newest() {
            // Another size: what was read no longer lies where it was.
            follower = None;
            continue;
        }
        if paused {
            // A menu covers the view (and the mouse is VRChat's pointer then, not its view): the turn is taken up again from the next frame after it.
            if let Some(f) = follower.as_mut() {
                f.view.pause();
                f.forget_lines();
            }
            std::thread::sleep(Duration::from_millis(30));
            continue;
        }
        if !g.fresh || g.time - last_t < 1.0 / MOST_FRAMES {
            std::thread::sleep(Duration::from_millis(2));
            continue;
        }
        last_t = g.time;
        let began = Instant::now();
        let Some(small) = g.small(client) else {
            std::thread::sleep(Duration::from_millis(5));
            continue;
        };
        if follower.as_ref().is_none_or(|f| f.view.size() != client) {
            // A new view: its turns start again from straight ahead, none of the last one's kept.
            follower = Some(DeskFollower::new(client, SMALL as f32));
            let mut s = shared.locked();
            s.poses.clear();
            s.seen = None;
        }
        let Some(f) = follower.as_mut() else { continue };
        // A line's picture is taken only from the look its targets were placed from (a newer look's scene comes within a turn of the host's).
        let look = look.filter(|l| l.no == targets.0 && l.gray.w == client[0] && l.gray.h == client[1]);
        let now = f.frame(&small, g.time, look.as_ref(), &targets.1, &mut |parts| g.read_many(parts));
        tally.frame(&now, began.elapsed(), timing::seconds() - now.t);
        tally.note_every(Duration::from_secs(10));
        let mut s = shared.locked();
        s.poses.push_back((now.t, now.pose));
        while s.poses.front().is_some_and(|(t, _)| now.t - t > 4.0) {
            s.poses.pop_front();
        }
        s.seen = Some((Arc::new(now), Instant::now()));
    }
}

/// The lines the follower finds, in the tracker, where it finds them as a look's picture is taken (`held`: each line's middle's direction): read again, a line is
/// then the same line where it is, not a new one where it was (batch 1130 M round 12); and one found in the frames is confirmed, as if read just before, so that a
/// look that misses it (taken mid-turn, the text partly hidden) does not let it go.
fn held_where_followed(core: &mut Core, held: &[(u64, V3)], now: f64) {
    use orbiters_translate::geometry::{norm, normalized, scale};
    for t in &mut core.tracker.tracks {
        let Some((_, dir)) = held.iter().find(|(id, _)| *id == t.id) else { continue };
        let centre = t.placed.centre();
        // Turned about the eye from its direction to the one found, as the view turned: it faces the eye as it did, as large as it showed.
        let turn = turn_between(normalized(centre), *dir);
        let to = scale(*dir, norm(centre));
        let mut pose = t.placed.pose;
        for k in 0..3 {
            for c in 0..3 {
                pose[k][c] = (0..3).map(|m| turn[k][m] * t.placed.pose[m][c]).sum();
            }
            pose[k][3] = to[k];
        }
        t.placed.pose = pose;
        // Just before this look: a look's own lines are those it read ([`LookRef::read`], `last_seen == now`).
        t.last_seen = t.last_seen.max(now - 1e-3);
        t.misses = 0;
    }
}

/// The rotation taking unit vector `a` onto unit vector `b` (Rodrigues), rows.
fn turn_between(a: [f32; 3], b: [f32; 3]) -> [[f32; 3]; 3] {
    let v = [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let c = a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let k = [[0.0, -v[2], v[1]], [v[2], 0.0, -v[0]], [-v[1], v[0], 0.0]];
    let f = if c > -0.999 { 1.0 / (1.0 + c) } else { 0.0 };
    let mut r = [[0.0f32; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            let kk: f32 = (0..3).map(|m| k[i][m] * k[m][j]).sum();
            r[i][j] = if i == j { 1.0 } else { 0.0 } + k[i][j] + kk * f;
        }
    }
    r
}

/// The reading thread's pace, told to the translation log every few seconds while it reads: how many looks and how long each took, how many were read while
/// the view turned (the follower placing them), and how often it waited for the view to be still (no follower) or for a menu to go.
struct LookRate {
    since: Instant,
    looks: u32,
    turning: u32,
    took: Duration,
    moving: u32,
    paused: u32,
}

impl Default for LookRate {
    fn default() -> Self {
        Self { since: Instant::now(), looks: 0, turning: 0, took: Duration::ZERO, moving: 0, paused: 0 }
    }
}

impl LookRate {
    fn look(&mut self, took: Duration, turning: bool) {
        self.looks += 1;
        self.turning += u32::from(turning);
        self.took += took;
    }

    fn note_every(&mut self, every: Duration) {
        let s = self.since.elapsed();
        if s < every {
            return;
        }
        if self.looks > 0 || self.moving > 0 {
            let each = self.took.as_millis() as u32 / self.looks.max(1);
            vr_translate::note(&format!("desktop: {} looks in {:.0} s ({each} ms each, {} while the view turned), {} waits for a still view, {} for a menu", self.looks, s.as_secs_f32(), self.turning, self.moving, self.paused)); // i18n: not shown (a log's line)
        }
        *self = Self::default();
    }
}

/// The follower's work, told to the translation log every few seconds while it follows: frames and their cost, how sure the view's turn was, lines followed and
/// lost, the field of view learnt, and how old the frames were when followed.
struct FollowTally {
    since: Instant,
    frames: u32,
    sure: u32,
    lines: u32,
    lost: u32,
    took: Duration,
    worst: Duration,
    late: f64,
    fov: f32,
}

impl Default for FollowTally {
    fn default() -> Self {
        Self { since: Instant::now(), frames: 0, sure: 0, lines: 0, lost: 0, took: Duration::ZERO, worst: Duration::ZERO, late: 0.0, fov: 0.0 }
    }
}

impl FollowTally {
    fn frame(&mut self, now: &ViewNow, took: Duration, late: f64) {
        self.frames += 1;
        self.sure += u32::from(now.step.sure);
        let in_view = now.lines.iter().filter(|l| l.in_view);
        self.lines += in_view.clone().count() as u32;
        self.lost += in_view.filter(|l| !l.shows(now.t)).count() as u32;
        self.took += took;
        self.worst = self.worst.max(took);
        self.late += late;
        self.fov = now.lens.map_or(0.0, |l| l.fov_v.to_degrees());
    }

    fn note_every(&mut self, every: Duration) {
        let s = self.since.elapsed();
        if s < every {
            return;
        }
        if self.frames > 0 {
            let n = self.frames as f32;
            vr_translate::note(&format!(
                "desktop follower: {} frames in {:.0} s ({:.1} ms each, {:.1} at worst), view's turn sure in {:.0}%, {:.1} lines in view a frame, {:.0}% of them not found, field of view {:.1} degrees, frames {:.0} ms old when followed", // i18n: not shown (a log's line)
                self.frames,
                s.as_secs_f32(),
                self.took.as_secs_f32() * 1000.0 / n,
                self.worst.as_secs_f32() * 1000.0,
                100.0 * self.sure as f32 / n,
                self.lines as f32 / n,
                100.0 * self.lost as f32 / self.lines.max(1) as f32,
                self.fov,
                self.late * 1000.0 / n as f64,
            ));
        }
        *self = Self::default();
    }
}

/// How far ahead of the follower's frame translations were put (seconds), and how fast the view turned then, told to the translation log every few seconds.
struct PresentTally {
    since: Instant,
    turns: u32,
    ahead: f64,
    fastest: f32,
}

impl Default for PresentTally {
    fn default() -> Self {
        Self { since: Instant::now(), turns: 0, ahead: 0.0, fastest: 0.0 }
    }
}

impl PresentTally {
    fn turn(&mut self, ahead: f64, rate: [f32; 2]) {
        self.turns += 1;
        self.ahead += ahead;
        self.fastest = self.fastest.max(rate[0].hypot(rate[1]));
    }

    fn note_every(&mut self, every: Duration) {
        if self.since.elapsed() < every {
            return;
        }
        if self.turns > 0 {
            vr_translate::note(&format!("desktop translations: put {:.0} ms ahead of the frame they were found in, view turning at most {:.0} degrees a second", self.ahead * 1000.0 / self.turns as f64, self.fastest.to_degrees())); // i18n: not shown (a log's line)
        }
        *self = Self::default();
    }
}

/// The view forgotten ([`Motion::reset`]), and the host told nothing moves (it shows nothing stale meanwhile: it cleared on what caused this).
fn reset_motion(motion: &mut Motion, shared: &Mutex<Shared>) {
    motion.reset();
    let mut s = shared.locked();
    s.moving = false;
    s.scene = None;
}

fn set_state(shared: &Mutex<Shared>, state: TranslateState) {
    shared.locked().status.state = state;
}

/// Where the view looked when a look's picture was taken (`t`, the frames' clock), from the follower's turns; the field of view it learnt; and whether it follows
/// the view now (its latest frame fresh and sure, for a window of `client`), with the view's speed (radians a second).
fn view_for_look(shared: &Mutex<Shared>, t: f64, client: [u32; 2]) -> (Option<Pose>, Option<f32>, Option<f32>) {
    let s = shared.locked();
    let size = [client[0] as f32, client[1] as f32];
    let fresh = s.seen.as_ref().filter(|(v, at)| at.elapsed() < FOLLOW_FRESH && v.step.sure && v.lens.is_some_and(|l| l.size == size)).map(|(v, _)| v.clone());
    let pose = fresh.as_ref().and_then(|v| view_track::pose_in(&s.poses, v.rate, t));
    (pose, fresh.as_ref().and_then(|v| v.lens).map(|l| l.fov_v.to_degrees()), fresh.map(|v| v.rate[0].hypot(v.rate[1])))
}

/// The reading thread: the text reader (downloaded the first time), the translator the settings ask for, then looks at VRChat's window as long as it is on.
fn run(shared: &Mutex<Shared>, stop: &AtomicBool) {
    vr_translate::lower_priority();
    // The process's memory before anything of translation is in it: the model's share is told from it (batch 1203).
    shared.locked().model.before_mb = vr_translate::own_memory_mb();
    if !orbiters_translate::models::missing().is_empty() {
        set_state(shared, TranslateState::Downloading { done: 0, total: orbiters_translate::models::missing_bytes() });
        let result = orbiters_translate::models::install(stop, &mut |done, total| set_state(shared, TranslateState::Downloading { done, total }));
        if let Err(e) = result {
            if !stop.load(Ordering::Relaxed) {
                set_state(shared, TranslateState::Problem { key: orbiters_i18n::mark("The text reader could not be downloaded.").into(), detail: Some(e.to_string()) });
            }
            return;
        }
    }
    set_state(shared, TranslateState::Starting);
    let engine = match orbiters_translate::pipeline::Engine::load(2) {
        Ok(e) => e,
        Err(e) => {
            set_state(shared, TranslateState::Problem { key: orbiters_i18n::mark("The text reader could not start.").into(), detail: Some(e.to_string()) });
            return;
        }
    };
    let (mut settings, mut target) = loop {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        if let Some(s) = shared.locked().settings.clone() {
            break s;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let reader_of = |s: &TranslateSettings, target: &str| Reader { target: target.to_string(), reads: if s.keep_english { vec!["en".to_string()] } else { vec![] } };
    let mut lan = LanFound::default();
    let (mut core, mut translator_state) = match vr_translate::translator(&settings, &mut lan, true) {
        Ok(t) => (Core::new(Some(engine), t, reader_of(&settings, &target)), None),
        Err(state) => (Core::new(Some(engine), Box::new(Nobody), reader_of(&settings, &target)), Some(state)),
    };
    // One picture, places exact: a line read again is where it is read, and found by its text after a fast turn.
    core.tracker.snap = true;
    // Turned away from, a line is kept a minute: turning back finds it where it was, translated, with no new look.
    core.tracker.away_s = Some(AWAY_S);
    {
        let mut s = shared.locked();
        s.model.watch = lan.builtin.clone();
        // Reading starts now, the built-in model loading meanwhile on the translator's thread.
        s.status.state = vr_translate::look_state(&translator_state, &s.model, false, &Activity::Looking);
    }
    let started = Instant::now();
    core.clock = started;
    core.keep_cache(vr_translate::kept_translations());
    let mut translator_checked = Instant::now();
    // The built-in translator's download, while reading goes on: bytes so far, in all, and how it ended.
    let fetching: Arc<Mutex<Option<(u64, u64, Option<Result<(), String>>)>>> = Arc::default();
    let gpu = Gpu::new().map_err(|e| log_warn!("desk translate: {e}", e = e)).ok(); // i18n: not shown (a log's line)
    let mut grab: Option<Grab> = None;
    let mut looks = 0u32;
    // The looks read, numbered for the follower.
    let mut looked = 0u64;
    let mut cost = Duration::from_millis(300);
    let mut last_look: Option<Instant> = None;
    let mut last_signature: Option<Instant> = None;
    // Whether the view moved since the last look ([`Motion`]), for when the follower does not follow it.
    let mut motion = Motion::default();
    // The view turned fast since the last look: once it slows down, a look at once.
    let mut turned = false;
    // The last look's view, and where it looked (scenes between looks are laid out in it).
    let mut last_view: Option<EyeView> = None;
    let mut last_pose = Pose::default();
    // Nothing new last time: a slower pace until something changes.
    let mut quiet = false;
    let mut rate = LookRate::default();
    // The size of the part read (the window's client area, or VRChat's camera panel's picture).
    let mut read_part: Option<[u32; 2]> = None;
    vr_translate::note("desktop reading started"); // i18n: not shown (a log's line)
    while !stop.load(Ordering::Relaxed) {
        let (window, paused, now_settings, pid, camera) = {
            let s = shared.locked();
            (s.window, s.paused, s.settings.clone(), s.pid, s.camera)
        };
        core.save_cache(false);
        // Settings changed: another translator, another language.
        if let Some((s, t)) = now_settings {
            let translator_changed = s.provider != settings.provider || s.server != settings.server || s.model != settings.model || s.orbiters_agreed != settings.orbiters_agreed || s.orbiters_agreed_window != settings.orbiters_agreed_window;
            if translator_state == Some(TranslateState::NoLocalTranslator) && s.provider == TranslateProvider::ThisComputer {
                let mut f = fetching.locked();
                if f.is_none() {
                    *f = Some((0, 0, None));
                    let (fetching, stop) = (fetching.clone(), vr_translate::stop_flag(stop));
                    std::thread::Builder::new().name("translate download".into()).spawn(move || { // i18n: not shown (a thread's name)
                        vr_translate::lower_priority();
                        let result = orbiters_translate::models::install_files(&orbiters_translate::builtin::FILES, &stop, &mut |done, total| {
                            if let Some(f) = fetching.locked().as_mut() {
                                (f.0, f.1) = (done, total);
                            }
                        });
                        if let Some(f) = fetching.locked().as_mut() {
                            f.2 = Some(result.map_err(|e| e.to_string()));
                        }
                    }).or_log("a thread could not be started");
                }
            }
            let downloaded = matches!(*fetching.locked(), Some((_, _, Some(Ok(())))));
            let retry = translator_state.is_some() && (translator_checked.elapsed() > Duration::from_secs(15) || (downloaded && translator_state == Some(TranslateState::NoLocalTranslator)));
            if translator_changed || retry {
                translator_checked = Instant::now();
                match vr_translate::translator(&s, &mut lan, true) {
                    Ok(tr) => {
                        core.set_translator(tr);
                        translator_state = None;
                    }
                    Err(state) => {
                        core.set_translator(Box::new(Nobody));
                        translator_state = Some(state);
                    }
                }
                shared.locked().model.watch = lan.builtin.clone();
            }
            if s != settings || t != target {
                core.set_reader(reader_of(&s, &t));
            }
            (settings, target) = (s, t);
        }
        // Translations that came meanwhile show at once. Their lines lie in the world: wherever the view turned since, they show where their text is. (Without
        // the follower, none from before a look is due again: they would lie where the view no longer has them.)
        let follows = shared.locked().seen.as_ref().is_some_and(|(v, at)| at.elapsed() < FOLLOW_FRESH && v.step.sure);
        if let Some(scene) = core.poll(started.elapsed().as_secs_f64(), ([0.0; 3], last_pose.forward())).filter(|_| follows || !motion.needs_look()) {
            if let Some(view) = last_view {
                let mut s = shared.locked();
                let look = s.look.as_ref().map_or(0, |l| l.no);
                s.scene = Some((scene, view, look));
            }
        }
        vr_translate::take_logs(&mut core);
        let Some((hwnd, client, offset)) = window.filter(|_| gpu.is_some()) else {
            set_state(
                shared,
                if gpu.is_none() { TranslateState::Problem { key: orbiters_i18n::mark("VRChat's window cannot be read here.").into(), detail: None } } else { TranslateState::NoVrchat },
            );
            grab = None;
            std::thread::sleep(Duration::from_millis(60));
            continue;
        };
        {
            // VRChat's window is there again: back to what the translator is doing.
            let mut s = shared.locked();
            if s.status.state == TranslateState::NoVrchat {
                s.status.state = vr_translate::look_state(&translator_state, &s.model, core.warm(), &Activity::Looking);
            }
        }
        if paused {
            let mut s = shared.locked();
            if !matches!(s.status.state, TranslateState::Problem { .. } | TranslateState::NeedsAgreement | TranslateState::NeedsAddress | TranslateState::NoLocalTranslator) {
                s.status.state = TranslateState::Paused;
            }
            drop(s);
            rate.paused += 1;
            // Back from a menu, the view may have changed: all of it forgotten, a new look at once.
            reset_motion(&mut motion, shared);
            std::thread::sleep(Duration::from_millis(60));
            continue;
        }
        if grab.as_ref().is_none_or(|g| g.window != hwnd) {
            // Still VRChat's: a closed window's handle may be another program's now (verify-r15).
            grab = gpu.as_ref().filter(|_| super::desktop::is_vrchat_window(HWND(hwnd as *mut _), pid)).and_then(|g| Grab::new(HWND(hwnd as *mut _), g).map_err(|e| log_warn!("desk translate: {e}", e = e)).ok()); // i18n: not shown (a log's line)
            reset_motion(&mut motion, shared);
            if grab.is_none() {
                set_state(shared, TranslateState::Problem { key: orbiters_i18n::mark("VRChat's window cannot be read here.").into(), detail: None });
                std::thread::sleep(Duration::from_millis(500));
                continue;
            }
        }
        let Some(g) = grab.as_mut() else { continue };
        if g.offset != offset || read_part != Some(client) {
            // The camera's picture instead of the window, or back: another view, whose lines are not the last one's.
            g.offset = offset;
            read_part = Some(client);
            reset_motion(&mut motion, shared);
            core.tracker.tracks.clear();
            last_view = None;
        }
        if !g.newest() {
            // Its size changed: what was read no longer lies where it was.
            reset_motion(&mut motion, shared);
        }
        // Did the view move? Ten times a second, a few small patches (for when the follower does not follow the view).
        if last_signature.is_none_or(|t| t.elapsed() >= SIGNATURE_EVERY) {
            last_signature = Some(Instant::now());
            motion.sample(g.signature(client));
            shared.locked().moving = motion.moving();
        }
        // Where the view looked for this frame, as the follower measured it. While it follows, a look is read even as the view turns (its lines are placed in
        // the world through the view of their own frame), and once a fast turn slows down, at once; without it, only while the view is still.
        let (pose, fov, speed) = view_for_look(shared, g.time, client);
        let tracked = pose.is_some() && speed.is_some();
        if speed.is_some_and(|v| v > TURNING) {
            turned = true;
        }
        let settled = turned && speed.is_some_and(|v| v < STILL);
        let pace = vr_translate::pace_for(cost, false, quiet);
        let due = settled || motion.needs_look() || last_look.is_none_or(|t| t.elapsed() >= pace);
        let blocked = !tracked && motion.moving();
        if blocked || !due {
            rate.moving += u32::from(blocked);
            std::thread::sleep(Duration::from_millis(30));
            continue;
        }
        if settled {
            turned = false;
        }
        let began = Instant::now();
        let Some(rgba) = g.picture(client) else {
            std::thread::sleep(Duration::from_millis(30));
            continue;
        };
        // Where the follower has each line it finds as this picture is taken: the tracker holds them there, so that a line read again is the same line.
        let held: Vec<(u64, V3)> = {
            let s = shared.locked();
            s.seen.as_ref().filter(|(_, at)| at.elapsed() < FOLLOW_FRESH).map(|(v, _)| v.lines.iter().filter(|l| l.shows(v.t)).map(|l| (l.track, l.dir)).collect()).unwrap_or_default()
        };
        motion.looked(motion.last_sample().or_else(|| g.signature(client)));
        last_look = Some(began);
        looks += 1;
        let pose = pose.unwrap_or_else(|| shared.locked().poses.back().map_or(Pose::default(), |p| p.1));
        let lens = Lens::new(client, fov.unwrap_or(FOV_DEFAULT_DEG));
        let view = lens.view(pose);
        let picture = orbiters_translate::ocr::Rgba { width: client[0], height: client[1], pixels: &rgba };
        let pair = orbiters_translate::place::Pair { pictures: [picture, picture], from: [[0, 0]; 2], views: [view, view] };
        // The camera's picture is all its own; the window's top edge has VRChat's figures.
        let area = if camera { [0, 0, client[0], client[1]] } else { pct(client, AREA_PCT) };
        let zoom = (area[2] > ZOOM_FROM && looks % 2 == 0).then(|| {
            let side = ZOOM_SIDE.min(area[2]).min(area[3]);
            [client[0] / 2 - side / 2, client[1] / 2 - side / 2, side, side]
        });
        let look = orbiters_translate::pipeline::Look { pair, area, shown: &[], zoom };
        let read = match core.engine.as_mut() {
            Some(engine) => engine.read(&look),
            None => Err(anyhow::anyhow!("the text reader is not loaded")), // i18n: not shown (log detail)
        };
        let gaze = ([0.0; 3], pose.forward());
        let now = started.elapsed().as_secs_f64() - began.elapsed().as_secs_f64();
        cost = began.elapsed();
        rate.look(cost, speed.is_some_and(|v| v > STILL));
        rate.note_every(Duration::from_secs(10));
        let mut s = shared.locked();
        match read {
            Ok((lines, timings)) => {
                held_where_followed(&mut core, &held, now);
                let before = core.tracker.tracks.iter().map(|t| t.id).max().unwrap_or(0);
                // Turned off during the read: what it found is never followed, nor asked for (verify-r15 B7).
                let Some(scene) = follow_unless_stopped(&mut core, stop, now, &look, lines, timings, gaze) else { break };
                quiet = !core.tracker.tracks.iter().any(|t| t.id > before);
                s.status.looks += 1;
                if s.status.first_line.is_none() {
                    s.status.first_line = vr_translate::first_line(&core);
                }
                let fetch = fetching.locked().clone();
                s.status.state = match (&translator_state, &scene.activity) {
                    (Some(TranslateState::NoLocalTranslator), _) if matches!(fetch, Some((_, _, None))) => {
                        let (done, total, _) = fetch.unwrap_or_default();
                        TranslateState::DownloadingTranslator { done, total }
                    }
                    (Some(TranslateState::NoLocalTranslator), _) if matches!(fetch, Some((_, _, Some(Err(_))))) => TranslateState::Problem {
                        key: orbiters_i18n::mark("The built-in translator could not be downloaded.").into(),
                        detail: fetch.and_then(|f| f.2).and_then(|r| r.err()),
                    },
                    _ => vr_translate::look_state(&translator_state, &s.model, core.warm(), &scene.activity),
                };
                s.status.lines = scene.lines as u32;
                s.status.look_ms = Some(cost.as_millis() as u32);
                s.status.server = lan.found.as_ref().map(|f| f.0.clone());
                s.status.models = lan.found.as_ref().map(|f| f.1.clone()).unwrap_or_default();
                s.status.waited_s = scene.waiting_s.map(|w| w as u32);
                s.status.small_model = lan.model.clone().filter(|m| orbiters_translate::provider::too_small(m));
                // The look's picture, in grey, for the follower: each line shown is taken from it and found again in newer frames.
                looked += 1;
                let read = core.tracker.tracks.iter().filter(|t| t.last_seen == now).map(|t| t.id).collect();
                s.look = Some(Arc::new(LookRef { no: looked, gray: Gray::from_rgba(&rgba, client[0] * 4, client[0], client[1]), read, pose, lens }));
                s.scene = Some((scene, view, looked));
                last_view = Some(view);
                last_pose = pose;
            }
            Err(e) => s.status.state = TranslateState::Problem { key: orbiters_i18n::mark("The text reader could not start.").into(), detail: Some(e.to_string()) },
        }
    }
    core.save_cache(true);
}

/// The screen's clock: the performance counter, in seconds (Windows Graphics Capture's frames are stamped on it), and when what is given to Windows now shows.
pub(crate) mod timing {
    use windows::Win32::Graphics::Dwm::{DwmGetCompositionTimingInfo, DWM_TIMING_INFO};
    use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

    fn frequency() -> f64 {
        let mut f = 0i64;
        // SAFETY: a plain query into a local.
        let _ = unsafe { QueryPerformanceFrequency(&mut f) };
        f.max(1) as f64
    }

    /// Now, seconds of the performance counter.
    pub(crate) fn seconds() -> f64 {
        let mut c = 0i64;
        // SAFETY: a plain query into a local.
        let _ = unsafe { QueryPerformanceCounter(&mut c) };
        c as f64 / frequency()
    }

    /// The next refresh of the screen far enough from now for a window moved now to be in it (Windows composes the desktop at each), seconds of the counter;
    /// 8 ms from now when Windows does not say.
    pub(crate) fn shows_at() -> f64 {
        let now = seconds();
        let mut info = DWM_TIMING_INFO { cbSize: std::mem::size_of::<DWM_TIMING_INFO>() as u32, ..Default::default() };
        // SAFETY: the structure is ours, of its size; no window is named (the whole desktop's timing).
        let known = unsafe { DwmGetCompositionTimingInfo(windows::Win32::Foundation::HWND::default(), &mut info) }.is_ok();
        if !known || info.qpcRefreshPeriod == 0 {
            return now + 0.008;
        }
        let f = frequency();
        let (vblank, period) = (info.qpcVBlank as f64 / f, info.qpcRefreshPeriod as f64 / f);
        if !(0.002..0.1).contains(&period) {
            return now + 0.008;
        }
        // Moved within the next 2 ms (the rest of this turn), it shows at the first refresh after that.
        let k = ((now + 0.002 - vblank) / period).ceil().max(0.0);
        vblank + k * period
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_translate::desk_follow::LineNow;
    use orbiters_translate::ocr::{Line, TextBox};
    use orbiters_translate::picture::{draw_text, Text};
    use orbiters_translate::pipeline::{Look, Timings};
    use orbiters_translate::place::Placed;
    use orbiters_translate::provider::{Batch, Failure, Translator};

    struct Echo;
    impl Translator for Echo {
        fn translate(&mut self, batch: &Batch) -> Result<Vec<String>, Failure> {
            Ok(batch.lines.iter().map(|l| format!("T {}", l.text)).collect())
        }
    }

    /// The box round the dark pixels of an RGBA picture: where a line drawn on a light ground is.
    fn ink(rgba: &[u8], w: u32) -> Rect {
        let (mut min, mut max) = (pos2(f32::MAX, f32::MAX), pos2(f32::MIN, f32::MIN));
        for (i, p) in rgba.chunks_exact(4).enumerate() {
            if (p[0] as u32 + p[1] as u32 + p[2] as u32) < 300 {
                let (x, y) = ((i as u32 % w) as f32, (i as u32 / w) as f32);
                min = min.min(pos2(x, y));
                max = max.max(pos2(x + 1.0, y + 1.0));
            }
        }
        Rect::from_min_max(min, max)
    }

    /// REQUEST15 item 2: a line read in VRChat's window, given to the same core as VR's with that one picture as both eyes, comes back as a translation whose
    /// window lies right over the line, at its height: the one picture tells no distance, so the line lies on its own ray and falls back onto its own pixels.
    #[test]
    fn a_line_read_in_vrchat_s_window_gets_its_translation_right_over_it() {
        let size = [1280u32, 720];
        for (text, at) in [("出口はこちらです", [300.0, 200.0]), ("Добро пожаловать", [700.0, 520.0])] {
            let picture = draw_text(size[0], size[1], [235, 228, 210], &[Text { text: text.into(), at, size: 44.0, colour: [20, 20, 20] }]);
            let b = ink(&picture.rgba, size[0]);
            let boxed = TextBox { corners: [[b.min.x, b.min.y], [b.max.x, b.min.y], [b.max.x, b.max.y], [b.min.x, b.max.y]], score: 0.9, vertical: false };
            let line = Line { boxed, text: text.into(), confidence: 0.95, reader: orbiters_translate::ocr::Reader::Main, glyphs: Vec::new() };
            let v = view(size);
            let rgba = orbiters_translate::ocr::Rgba { width: size[0], height: size[1], pixels: &picture.rgba };
            let pair = orbiters_translate::place::Pair { pictures: [rgba, rgba], from: [[0, 0]; 2], views: [v, v] };
            let look = Look { pair, area: [0, 0, size[0], size[1]], shown: &[], zoom: None };
            let mut core = Core::new(None, Box::new(Echo), Reader { target: "en".into(), reads: vec![] });
            let gaze = ([0.0; 3], [0.0, 0.0, -1.0]);
            let mut quads = Vec::new();
            for k in 0..400 {
                let scene = core.follow(k as f64 * 0.05, &look, orbiters_translate::pipeline::ReadLines { complete: vec![line.clone()], ..Default::default() }, Timings::default(), gaze);
                if !scene.quads.is_empty() {
                    quads = scene.quads;
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            assert_eq!(quads.len(), 1, "{text}: translated and shown");
            let r = screen_rect(&quads[0], size).expect("in front");
            assert!(r.contains(b.center()), "{text}: the translation {r:?} lies over the line {b:?}");
            assert!((r.center().y - b.center().y).abs() < b.height() * 0.5, "{text}: at its height ({r:?} for {b:?})");
            assert!(r.height() > b.height() * 0.6 && r.height() < b.height() * 2.5, "{text}: about as tall as its letters ({r:?} for {b:?})");
        }
    }

    /// verify-r15 B7: translation turned off while a look was being read: what it read is not followed, and no line of it reaches the translator.
    #[test]
    fn a_look_read_after_off_asks_for_nothing() {
        struct Counting(Arc<Mutex<usize>>);
        impl Translator for Counting {
            fn translate(&mut self, batch: &Batch) -> Result<Vec<String>, Failure> {
                *self.0.lock().unwrap() += batch.lines.len();
                Ok(batch.lines.iter().map(|l| l.text.clone()).collect())
            }
        }
        let size = [640u32, 360];
        let picture = draw_text(size[0], size[1], [235, 228, 210], &[Text { text: "出口はこちらです".into(), at: [100.0, 100.0], size: 40.0, colour: [20, 20, 20] }]);
        let b = ink(&picture.rgba, size[0]);
        let boxed = TextBox { corners: [[b.min.x, b.min.y], [b.max.x, b.min.y], [b.max.x, b.max.y], [b.min.x, b.max.y]], score: 0.9, vertical: false };
        let line = Line { boxed, text: "出口はこちらです".into(), confidence: 0.95, reader: orbiters_translate::ocr::Reader::Main, glyphs: Vec::new() };
        let v = view(size);
        let rgba = orbiters_translate::ocr::Rgba { width: size[0], height: size[1], pixels: &picture.rgba };
        let look = Look { pair: orbiters_translate::place::Pair { pictures: [rgba, rgba], from: [[0, 0]; 2], views: [v, v] }, area: [0, 0, size[0], size[1]], shown: &[], zoom: None };
        let asked = Arc::new(Mutex::new(0));
        let mut core = Core::new(None, Box::new(Counting(asked.clone())), Reader { target: "en".into(), reads: vec![] });
        let stop = AtomicBool::new(true);
        for k in 0..20 {
            assert!(follow_unless_stopped(&mut core, &stop, k as f64 * 0.05, &look, orbiters_translate::pipeline::ReadLines { complete: vec![line.clone()], ..Default::default() }, Timings::default(), ([0.0; 3], [0.0, 0.0, -1.0])).is_none());
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(*asked.lock().unwrap(), 0, "nothing asked after Off");
        assert!(core.tracker.tracks.is_empty(), "nothing followed");
        // Still on, the same look is followed and asked for: the test sees what it says it does.
        stop.store(false, Ordering::Relaxed);
        for k in 0..200 {
            let _ = follow_unless_stopped(&mut core, &stop, 2.0 + k as f64 * 0.05, &look, orbiters_translate::pipeline::ReadLines { complete: vec![line.clone()], ..Default::default() }, Timings::default(), ([0.0; 3], [0.0, 0.0, -1.0]));
            if *asked.lock().unwrap() > 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(*asked.lock().unwrap() > 0);
    }

    /// verify-r15: the view moving, then a menu up and gone (or another window, another size): everything known of the view is forgotten together, so the next
    /// look happens and the translations come back; moving left set with nothing to compare to kept them hidden for good.
    #[test]
    fn a_view_that_moved_then_a_menu_still_gets_its_look() {
        let client = [1280u32, 720];
        let scene = |dx: i32| move |x: u32, y: u32| -> u8 { let x = x as i32 + dx; (((x / 37 + y as i32 / 23) % 5) * 50 + (x % 7) * 3) as u8 };
        let mut m = Motion::default();
        assert!(m.needs_look());
        m.looked(Some(signature(client, &scene(0))));
        m.sample(Some(signature(client, &scene(0))));
        assert!(!m.moving() && !m.needs_look(), "still");
        m.sample(Some(signature(client, &scene(40))));
        assert!(m.moving(), "turned");
        // A menu opens while it turns: forgotten, and a look due when it goes.
        m.reset();
        assert!(!m.moving() && m.needs_look(), "never stuck moving");
        m.looked(Some(signature(client, &scene(40))));
        m.sample(Some(signature(client, &scene(80))));
        assert!(m.moving());
        m.sample(Some(signature(client, &scene(80))));
        assert!(!m.moving() && m.needs_look(), "still again: a look at once");
    }

    /// The patches of an in-memory BGRA picture, as [`Grab::signature`] reads them from the capture.
    fn signature(client: [u32; 2], pixel: &dyn Fn(u32, u32) -> u8) -> Signature {
        let parts: Vec<Vec<u8>> = patch_rects(client)
            .iter()
            .map(|[x0, y0, w, h]| (0..*h).flat_map(|y| (0..*w).flat_map(move |x| { let g = pixel(x0 + x, y0 + y); [g, g, g, 255] })).collect())
            .collect();
        let with_stride: Vec<(&[u8], u32)> = parts.iter().map(|p| (p.as_slice(), PATCH * 4)).collect();
        Signature::of(&with_stride)
    }

    /// A view that turns changes most patches: what was read goes; a video playing in one corner, or nothing at all, is a still view.
    #[test]
    fn a_turned_view_is_told_from_a_still_one() {
        let client = [1280u32, 720];
        let scene = |dx: i32| move |x: u32, y: u32| -> u8 { let x = x as i32 + dx; (((x / 37 + y as i32 / 23) % 5) * 50 + (x % 7) * 3) as u8 };
        let still = signature(client, &scene(0));
        assert!(!still.moved(&signature(client, &scene(0))), "nothing changed");
        assert!(still.moved(&signature(client, &scene(40))), "turned: everything shifted");
        // One patch's place changes (a video, a door): the view did not move.
        let r = patch_rects(client)[1];
        let video = move |x: u32, y: u32| -> u8 { if x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3] { 255 - scene(0)(x, y) } else { scene(0)(x, y) } };
        assert!(!still.moved(&signature(client, &video)), "one part changed: still");
    }

    /// A translation's picture, made as large as the line on the screen: clear stays clear, letters keep their colour, edges are premultiplied.
    #[test]
    fn a_translation_is_scaled_and_premultiplied_for_its_window() {
        // Straight alpha: an opaque red half and a clear half.
        let rgba: Vec<u8> = (0..4 * 2).flat_map(|i| if i % 4 < 2 { [200, 10, 10, 255] } else { [90, 90, 90, 0] }).collect();
        let out = scaled_premultiplied(&rgba, 4, 2, [8, 4]);
        assert_eq!(&out[0..4], &[200, 10, 10, 255], "the letters' colour");
        let last = out.len() - 4;
        assert_eq!(&out[last..], &[0, 0, 0, 0], "clear is clear, its colour gone");
        assert!(out.chunks_exact(4).all(|p| p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3]), "premultiplied");
    }

    /// Batch 1209 (Enzo's board at an angle): a level line keeps its upright window, and so does one turned away (narrower at its far end: only a slant
    /// is followed, a flat read off the middle comes back that shape too); a slanted line gets a window as large as its box, its picture drawn turned to
    /// its baseline (opaque in its middle, clear in the box's corners).
    #[test]
    fn a_slanted_line_is_covered_along_its_slant() {
        let size = [1280u32, 720];
        let v = view(size);
        let straight = quad_seen_over(1, Rect::from_min_size(pos2(400.0, 300.0), egui::vec2(200.0, 40.0)), size);
        let on = quad_on_screen(&straight, &v).unwrap();
        assert!(on.outline.is_none(), "straight on: upright ({:?})", straight.outline_from(&v));
        assert_eq!(on.px, [200, 40]);
        let turn = |q: &Quad, axis: [f32; 3], deg: f32| Quad { pose: orbiters_translate::geometry::compose(&q.pose, &orbiters_translate::geometry::rotation(axis, deg.to_radians(), [0.0; 3])), ..q.clone() };
        // On the picture's middle row a line turned away stays level (narrower at its far end); above or below it, perspective slants it.
        let middle_row = quad_seen_over(2, Rect::from_min_size(pos2(400.0, 340.0), egui::vec2(200.0, 40.0)), size);
        assert!(quad_on_screen(&turn(&middle_row, [0.0, 1.0, 0.0], 35.0), &v).unwrap().outline.is_none(), "turned away, level: upright");
        let turned = turn(&straight, [0.0, 0.0, 1.0], 10.0);
        let on = quad_on_screen(&turned, &v).unwrap();
        let outline = on.outline.expect("slanted: drawn along its slant");
        assert!(on.px[1] > 60 && on.px[1] < 80, "its box, about 204 x 74: {:?}", on.px);
        let pixels = window_pixels(&turned.picture, Some(&outline), on.px, on.px);
        let alpha = |x: u32, y: u32| pixels[((y * on.px[0] + x) * 4 + 3) as usize];
        assert_eq!(alpha(on.px[0] / 2, on.px[1] / 2), 255, "its middle covered");
        let corners = [alpha(0, 0), alpha(on.px[0] - 1, 0), alpha(0, on.px[1] - 1), alpha(on.px[0] - 1, on.px[1] - 1)];
        assert!(corners.iter().all(|a| *a == 0), "the box's corners clear: {corners:?}");
        // The same size a look later: the window it has, drawn again only when its outline moved.
        let mut labels: Labels<Canvas> = Labels::default();
        labels.place(&[turned.clone()], &v);
        assert_eq!(labels.shown[0].px, on.px);
        assert!(labels.shown[0].outline.is_some());
    }

    /// verify2-r15 S3: translation turned on by VR or an older version reads nothing of VRChat's window, whoever translates (an AI server on the network
    /// included), until it is turned on on the desktop.
    #[test]
    fn nothing_is_read_before_it_is_turned_on_on_the_desktop() {
        use orbiters_core::settings::TranslateProvider;
        for provider in [TranslateProvider::ThisComputer, TranslateProvider::Address, TranslateProvider::Orbiters] {
            let upgraded = TranslateSettings { enabled: true, provider, server: "http://192.168.1.20:1234".into(), orbiters_agreed: true, ..Default::default() };
            assert!(!reads_window(&upgraded), "{provider:?}: on for VR only");
            assert_eq!(reads_window(&TranslateSettings { window_on: true, ..upgraded.clone() }), orbiters_core::here::HERE.window_text, "{provider:?}: on on the desktop");
            assert!(!reads_window(&TranslateSettings { enabled: false, window_on: true, ..upgraded }), "{provider:?}: off");
        }
    }

    /// REQUEST15 item 2: the view a picture is read through puts a pixel's ray back on that pixel.
    #[test]
    fn the_view_puts_each_pixel_back_where_it_was() {
        let v = view([1920, 1080]);
        for px in [[0.5, 0.5], [960.0, 540.0], [1800.0, 100.0], [200.0, 1000.0]] {
            let (o, d) = v.ray(px);
            let back = v.project(orbiters_translate::geometry::add(o, orbiters_translate::geometry::scale(d, 2.0))).unwrap();
            assert!((back[0] - px[0]).abs() < 0.01 && (back[1] - px[1]).abs() < 0.01, "{px:?} -> {back:?}");
        }
    }

    /// A quad of `track` that shows over `rect` in a picture of `size` (through [`view`]), placed as a line read there is: facing its ray, as large as
    /// `rect` at its middle's scale (off the middle it is seen a little larger and off `rect` by a pixel or more).
    fn quad_over(track: u64, rect: Rect, size: [u32; 2]) -> Quad {
        let v = view(size);
        let (eye, towards) = v.ray([rect.center().x, rect.center().y]);
        let d = 2.0;
        let c = orbiters_translate::geometry::add(eye, orbiters_translate::geometry::scale(towards, d));
        let per_px = v.mirror.spans[1] * d / size[1] as f32;
        let picture = Arc::new(Painted { font_descent_px: 0., top_extra_px: 0, leading_px: 0, width: rect.width() as u32, height: rect.height() as u32, rgba: vec![255; (rect.width() * rect.height() * 4.0) as usize], quad_width: rect.width() * per_px, quad_height: rect.height() * per_px });
        Quad { track, world_source: false, pose: facing(c, towards), width: picture.quad_width, height: picture.quad_height, picture }
    }

    /// A quad of `track` seen exactly over `rect` (through [`view`]): on the plane square to the view 2 m ahead, where a rectangle is seen as a rectangle
    /// (batch 1209: windows are as large as their lines are seen, about their outline's middle).
    fn quad_seen_over(track: u64, rect: Rect, size: [u32; 2]) -> Quad {
        use orbiters_translate::geometry::{add, cross, dot, from_axes, normalized, scale, sub};
        let v = view(size);
        // On the plane square to the view 2 m ahead, where a rectangle is seen as a rectangle: the quad is seen exactly over
        // `rect` (batch 1209: windows are as large as their lines are seen; a quad facing its own ray off the middle is seen
        // larger than `rect` and off it by pixels).
        let forward = normalized(v.ray([size[0] as f32 / 2.0, size[1] as f32 / 2.0]).1);
        let on = |p: Pos2| {
            let (eye, towards) = v.ray([p.x, p.y]);
            add(eye, scale(towards, 2.0 / dot(towards, forward)))
        };
        let (left, right) = (on(pos2(rect.min.x, rect.center().y)), on(pos2(rect.max.x, rect.center().y)));
        let (top, bottom) = (on(pos2(rect.center().x, rect.min.y)), on(pos2(rect.center().x, rect.max.y)));
        let (x, y) = (sub(right, left), sub(top, bottom));
        let (width, height) = (orbiters_translate::geometry::norm(x), orbiters_translate::geometry::norm(y));
        let (x, y) = (normalized(x), normalized(y));
        let picture = Arc::new(Painted { font_descent_px: 0., top_extra_px: 0, leading_px: 0, width: rect.width() as u32, height: rect.height() as u32, rgba: vec![255; (rect.width() * rect.height() * 4.0) as usize], quad_width: width, quad_height: height });
        Quad { track, world_source: false, pose: from_axes(x, y, cross(x, y), on(rect.center())), width, height, picture }
    }

    /// A pose at `c` facing back along `towards` (the ray from the eye): as a line read there is placed.
    fn facing(c: [f32; 3], towards: [f32; 3]) -> orbiters_translate::geometry::M34 {
        let r = turn_between([0.0, 0.0, -1.0], towards);
        [[r[0][0], r[0][1], r[0][2], c[0]], [r[1][0], r[1][1], r[1][2], c[1]], [r[2][0], r[2][1], r[2][2], c[2]]]
    }

    /// The follower's frame at `t`: the view turned to `pose` at `rate`, each of `lines` (track, its direction, when last found).
    fn seen_at(size: [u32; 2], t: f64, pose: Pose, rate: [f32; 2], lines: &[(u64, V3, Option<f64>)]) -> ViewNow {
        ViewNow {
            t,
            pose,
            rate,
            lens: Some(Lens::new(size, FOV_DEFAULT_DEG)),
            step: Default::default(),
            lines: lines.iter().map(|(track, dir, seen_at)| LineNow { track: *track, dir: *dir, seen_at: *seen_at, in_view: true, clipped: false, score: 0.9 }).collect(),
        }
    }

    /// Where a translation's window's middle is on the screen (its corner is put, as whole pixels).
    fn middle(l: &Labels<Canvas>, track: u64) -> Option<Pos2> {
        let s = l.shown.iter().find(|s| s.track == track)?;
        s.window.at.map(|(x, y, _)| pos2(x as f32 + s.px[0] as f32 / 2.0, y as f32 + s.px[1] as f32 / 2.0))
    }

    /// Batch 1206 (Enzo's recording: translations stayed put while the view turned, faded before the view stopped, and came back where the text had been): a
    /// translation lies on its line's direction in the world, where the follower found it, seen through the view as it will be when the screen shows it; a
    /// look read before a turn does not take it back; lost it fades (back in if found again), found far away it fades in there, and a menu takes all at once.
    #[test]
    fn a_translation_shows_where_its_line_is_in_the_world_at_the_next_refresh() {
        let size = [1280u32, 720];
        let lens = Lens::new(size, FOV_DEFAULT_DEG);
        let mut labels: Labels<Canvas> = Labels::default();
        let rect = Rect::from_min_size(pos2(400.0, 300.0), egui::vec2(200.0, 40.0));
        let look_view = lens.view(Pose::default());
        labels.place(&[quad_over(5, rect, size)], &look_view);
        let dir = lens.direction(&Pose::default().rows(), [rect.center().x, rect.center().y]);
        let origin = Some(Pos2::ZERO);
        // The follower has not found it yet: nothing shows.
        let none = seen_at(size, 1.0, Pose::default(), [0.0; 2], &[]);
        labels.animate(0.016, false, false, Some((&none, 1.0)), Some(&look_view), origin);
        assert_eq!(labels.shown[0].alpha, 0.0, "not before the follower has it");
        // The view turned 0.2 radians left: the text went right. Found there in each frame.
        let turned = Pose { yaw: 0.2, pitch: 0.0 };
        let expect = |pose: Pose| lens.project(&pose.rows(), dir).map(|c| pos2(c[0], c[1])).unwrap();
        for k in 0..12 {
            let t = 1.0 + k as f64 * 0.016;
            let v = seen_at(size, t, turned, [0.0; 2], &[(5, dir, Some(t))]);
            labels.animate(0.016, false, false, Some((&v, t)), Some(&look_view), origin);
        }
        let at = middle(&labels, 5).unwrap();
        assert!((at - expect(turned)).length() < 1.0, "on its text after the turn: {at:?} for {:?}", expect(turned));
        // 0.2 radians at 624 pixels a radian (60 degrees over 720): about 126 pixels.
        assert!(at.x > rect.center().x + 110.0, "moved with the turn: {at:?}");
        // Turning at 1 radian a second, shown 30 ms after the frame: where the view will be then.
        let t = 1.3;
        let v = seen_at(size, t, turned, [1.0, 0.0], &[(5, dir, Some(t))]);
        labels.animate(0.016, false, false, Some((&v, t + 0.03)), Some(&look_view), origin);
        let ahead = turned.ahead([1.0, 0.0], 0.03);
        assert!((middle(&labels, 5).unwrap() - expect(ahead)).length() < 1.0, "a refresh ahead: {:?} for {:?}", middle(&labels, 5), expect(ahead));
        // A look read before the turn, placed now: it stays where its line is.
        labels.place(&[quad_over(5, rect, size)], &look_view);
        let v = seen_at(size, 1.32, turned, [0.0; 2], &[(5, dir, Some(1.32))]);
        labels.animate(0.016, false, false, Some((&v, 1.32)), Some(&look_view), origin);
        assert!((middle(&labels, 5).unwrap() - expect(turned)).length() < 1.0, "no jump back to where it was read");
        // Lost: it fades, not at once; found again, it comes back.
        let alpha = labels.shown[0].alpha;
        let lost = seen_at(size, 1.8, turned, [0.0; 2], &[(5, dir, Some(1.32))]);
        labels.animate(0.016, false, false, Some((&lost, 1.8)), Some(&look_view), origin);
        assert!(labels.shown[0].alpha < alpha && labels.shown[0].alpha > 0.5, "fading: {}", labels.shown[0].alpha);
        let v = seen_at(size, 1.82, turned, [0.0; 2], &[(5, dir, Some(1.82))]);
        labels.animate(0.016, false, false, Some((&v, 1.82)), Some(&look_view), origin);
        assert!(labels.shown[0].alpha > 0.85, "back");
        // Found again far away (lost in a fast turn and read there): it fades in there, no leap across the screen.
        let far = lens.direction(&turned.rows(), [expect(turned).x - 400.0, expect(turned).y]);
        let v = seen_at(size, 1.84, turned, [0.0; 2], &[(5, far, Some(1.84))]);
        labels.animate(0.016, false, false, Some((&v, 1.84)), Some(&look_view), origin);
        assert!(labels.shown[0].alpha < 0.15, "anew: {}", labels.shown[0].alpha);
        assert!((middle(&labels, 5).unwrap().x - (expect(turned).x - 400.0)).abs() < 1.0, "there");
        // A menu: all at once.
        labels.animate(0.016, true, false, Some((&v, 1.86)), Some(&look_view), origin);
        assert!(labels.shown.iter().all(|s| s.alpha == 0.0 && s.window.at.is_none()), "a menu takes them at once");
    }

    /// Without the follower (no capture of its own, or its frames stopped), a translation shows where its look read it while the view is still, and goes while
    /// it moves, as before batch 1206.
    #[test]
    fn without_the_follower_a_translation_shows_where_it_was_read_while_the_view_is_still() {
        let size = [1280u32, 720];
        let mut labels: Labels<Canvas> = Labels::default();
        let rect = Rect::from_min_size(pos2(400.0, 300.0), egui::vec2(200.0, 40.0));
        let look_view = view(size);
        labels.place(&[quad_seen_over(5, rect, size)], &look_view);
        for _ in 0..12 {
            labels.animate(0.016, false, false, None, Some(&look_view), Some(Pos2::ZERO));
        }
        assert!((middle(&labels, 5).unwrap() - rect.center()).length() < 1.5, "over its line: {:?}", middle(&labels, 5));
        for _ in 0..12 {
            labels.animate(0.016, false, true, None, Some(&look_view), Some(Pos2::ZERO));
        }
        assert!(labels.shown.is_empty() || labels.shown[0].alpha == 0.0, "the view moved: gone");
    }

    /// Batch 1206: VRChat's camera panel on the desktop, its Translate tile on: its picture inside the rim is what is read, and the tile lies beside the QR code's,
    /// outward, whole in the window, at Enzo's screen size and at 720 tall.
    #[test]
    fn the_camera_s_picture_is_read_inside_its_rim_and_its_translate_tile_shows_beside_the_qr_code() {
        let panel = Rect::from_min_max(pos2(332.0, 185.0), pos2(948.0, 535.0));
        assert_eq!(camera_area(panel, egui::vec2(1280.0, 720.0)), Some([341, 194, 598, 332]));
        assert_eq!(camera_area(panel.translate(egui::vec2(400.0, 0.0)), egui::vec2(1280.0, 720.0)), None, "not wholly in the window");
        for client in [egui::vec2(1280.0, 720.0), egui::vec2(2560.0, 1440.0)] {
            let panel = Rect::from_center_size(pos2(client.x / 2.0, client.y / 2.0), egui::vec2(616.0, 350.0) * client.y / 720.0);
            let places = super::super::zones::camera_on_screen(panel, client);
            let at = |zone| places.iter().find(|p| p.zone == zone).map(|p| p.rect);
            let (qr, translate) = (at(super::super::zones::Zone::CameraQr).unwrap(), at(super::super::zones::Zone::CameraTranslate).expect("the Translate tile"));
            assert!(translate.right() < qr.left() && (translate.top() - qr.top()).abs() < 1.0 && (translate.size() - qr.size()).length() < 1.5, "{client:?}: {translate:?} beside {qr:?}");
            assert!(!translate.intersects(panel) && translate.left() >= 0.0, "{client:?}: off the panel, in the window");
        }
    }

    /// The next refresh of the screen is ahead of now, within a refresh.
    #[test]
    fn the_next_refresh_is_just_ahead() {
        let now = timing::seconds();
        let at = timing::shows_at();
        assert!(at > now && at < now + 0.11, "{now} {at}");
    }

    /// Batch 1130 M round 12, in the world since batch 1206: a line the follower holds is where the tracker looks for it when read again (else read again after
    /// a turn it was a new line, shown two looks later, while the old one stayed where its text had been).
    #[test]
    fn the_tracker_holds_a_followed_line_where_the_follower_found_it() {
        use orbiters_translate::track::{Colours, Track as Followed};
        let size = [1280u32, 720];
        let v = view(size);
        let lens = Lens::new(size, FOV_DEFAULT_DEG);
        let quad = quad_over(9, Rect::from_min_size(pos2(400.0, 300.0), egui::vec2(200.0, 40.0)), size);
        let mut core = Core::new(None, Box::new(Echo), Reader { target: "en".into(), reads: vec![] });
        let placed = Placed { pose: quad.pose, width: quad.width, height: quad.height, measured: false, distance: 2.0 };
        core.tracker.tracks.push(Followed {
            source_strokes: None,
            mirror_delay_step: 0,
            inconclusive_opening: None,
            id: 9,
            text: "Flight Tool".into(),
            key: "flight tool".into(),
            confidence: 0.9,
            placed,
            colours: Colours { background: [0; 3], text: [255; 3] },
            context: Vec::new(),
            first: 0.0,
            first_shown_at: None,
            last_seen: 0.0,
            in_view: 0.0,
            moved_at: [0.0; 2],
            in_eye: [0.0; 3],
            sightings: 2,
            misses: 3,
            first_miss: 0.0,
            born_moving: false,
            returned: false,
            first_failed_check: None,
            check_interval: 10.0,
            retry_after: 0.0,
            retry_open: false,
            pending_source: None,
            unverified_peeks: 0,
            world_source: false,
            ink_bounded: false, leading_room: 0.0, letter_body: None,
            needs_still: false,
        });
        let now = Rect::from_min_size(pos2(150.0, 340.0), egui::vec2(200.0, 40.0));
        // As a line of that size read there would be placed.
        let (eye, towards) = v.ray([now.center().x, now.center().y]);
        let there = Quad { pose: facing(orbiters_translate::geometry::add(eye, orbiters_translate::geometry::scale(towards, 2.0)), towards), ..quad.clone() };
        let was = screen_rect(&there, size).unwrap();
        held_where_followed(&mut core, &[(9, lens.direction(&Pose::default().rows(), [now.center().x, now.center().y]))], 5.0);
        let c = v.project(core.tracker.tracks[0].placed.centre()).unwrap();
        assert!((pos2(c[0], c[1]) - now.center()).length() < 1.0, "{c:?} for {:?}", now.center());
        let r = screen_rect(&Quad { pose: core.tracker.tracks[0].placed.pose, ..quad }, size).unwrap();
        // (Off the middle, a flat picture stretches it: its box is not centred on its middle, here as much for a line read there. Turned with the view it
        // keeps its own slant about its ray, which the shortest turn to a fresh one does not: a pixel or two.)
        assert!((r.center() - was.center()).length() < 3.0, "its translation where a line read there shows: {r:?} for {was:?}");
        assert!((r.width() / was.width() - 1.0).abs() < 0.03 && (r.height() / was.height() - 1.0).abs() < 0.03, "as a line read there: {r:?} for {was:?}");
        let t = &core.tracker.tracks[0];
        assert!(t.misses == 0 && t.last_seen < 5.0 && t.last_seen > 4.99, "confirmed just before the look, not as read in it: {} {}", t.misses, t.last_seen);
    }

    /// A translation drawn over a recorded frame, where the window would be ([`replay_a_recording`]).
    struct Canvas {
        px: [u32; 2],
        picture: Vec<u8>,
        at: Option<(i32, i32, u8)>,
    }

    impl Surface for Canvas {
        fn made(px: [u32; 2]) -> Option<Self> {
            Some(Self { px, picture: Vec::new(), at: None })
        }
        fn show(&mut self, premultiplied: &[u8]) {
            self.picture = premultiplied.to_vec();
        }
        fn px(&self) -> [u32; 2] {
            self.px
        }
        fn put(&mut self, at: POINT, alpha: u8) {
            self.at = Some((at.x, at.y, alpha));
        }
        fn take_down(&mut self) {
            self.at = None;
        }
    }

    /// The patches of a frame's RGBA, as the reading thread samples them from VRChat's window ([`Grab::signature`]).
    fn signature_of(rgba: &[u8], client: [u32; 2]) -> Signature {
        let parts: Vec<Vec<u8>> = patch_rects(client)
            .iter()
            .map(|r| {
                let mut v = Vec::with_capacity((r[2] * r[3] * 4) as usize);
                for y in r[1]..r[1] + r[3] {
                    for x in r[0]..r[0] + r[2] {
                        let i = ((y * client[0] + x) * 4) as usize;
                        v.extend_from_slice(&[rgba[i + 2], rgba[i + 1], rgba[i], 255]);
                    }
                }
                v
            })
            .collect();
        Signature::of(&parts.iter().map(|p| (p.as_slice(), PATCH * 4)).collect::<Vec<_>>())
    }

    /// Batch 1130 M round 12, batch 1206: a recording of VRChat's window replayed through the desktop's translation, frame by frame on a clock of its own: the
    /// follower ([`DeskFollower`]: the view's turn and each line, every frame), the reading thread's pace ([`run`]: reading while the view turns once the
    /// follower follows it, at once when a turn slows down), the text reader, the tracker (lines in the world, kept a minute out of view), and the translations'
    /// places and fades ([`Labels`]), each drawn over its frame where its window would be. Not a test of the suite: run by hand on frames (JPEG or PNG, in name
    /// order): `ORBITERS_REPLAY_FRAMES=<folder> ORBITERS_REPLAY_OUT=<folder> [ORBITERS_REPLAY_FPS=30] [ORBITERS_REPLAY_COVERED=0-54,456-499]
    /// [ORBITERS_REPLAY_LATE_MS=20] [ORBITERS_REPLAY_PREDICT=0] cargo test -p orbiters-desktop --bin orbiters-desktop replay_a_recording -- --ignored --nocapture`.
    /// The covered frames are those a menu is up in (the desktop's watcher assumed right). The translator marks each line ("FR text") instead of translating
    /// it: what is followed is what shows.
    ///
    /// A translation over frame i is put as the screen would show it while frame i is on it: the follower's latest frame is `LATE_MS` older than that (VRChat's
    /// frame reaching the capture, the follower's work, the wait for the screen's refresh), so the view it is seen through is the follower's at that time, moved
    /// on at its speed to frame i's (`PREDICT=0`: not moved on, to measure what the prediction gains). The lines' directions are the follower's at frame i: lines
    /// lie still in the world as the view turns, so the few milliseconds change nothing. Writes each frame (`fNNNN.jpg`), `replay.tsv` (each frame: the view, the
    /// follower, each translation's middle and size) and `core.log`.
    #[test]
    #[ignore]
    fn replay_a_recording() {
        struct Mark;
        impl Translator for Mark {
            fn translate(&mut self, batch: &Batch) -> Result<Vec<String>, Failure> {
                Ok(batch.lines.iter().map(|l| format!("FR {}", l.text)).collect())
            }
        }
        let (Ok(frames), Ok(out)) = (std::env::var("ORBITERS_REPLAY_FRAMES"), std::env::var("ORBITERS_REPLAY_OUT")) else {
            eprintln!("ORBITERS_REPLAY_FRAMES and ORBITERS_REPLAY_OUT not set: nothing replayed");
            return;
        };
        let number = |name: &str, or: f64| std::env::var(name).ok().and_then(|f| f.parse().ok()).unwrap_or(or);
        let fps = number("ORBITERS_REPLAY_FPS", 30.0);
        let late = number("ORBITERS_REPLAY_LATE_MS", 20.0) / 1000.0;
        let predict = number("ORBITERS_REPLAY_PREDICT", 1.0) != 0.0;
        let covered: Vec<(usize, usize)> = std::env::var("ORBITERS_REPLAY_COVERED")
            .unwrap_or_default()
            .split(',')
            .filter_map(|r| r.split_once('-').and_then(|(a, b)| Some((a.trim().parse().ok()?, b.trim().parse().ok()?))))
            .collect();
        let out = std::path::PathBuf::from(out);
        std::fs::create_dir_all(&out).unwrap();
        let mut paths: Vec<_> = std::fs::read_dir(&frames).unwrap().filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|e| e == "jpg" || e == "png")).collect();
        paths.sort();
        assert!(orbiters_translate::models::missing().is_empty(), "the text reader's models are not on this computer");
        let engine = orbiters_translate::pipeline::Engine::load(2).unwrap();
        let mut core = Core::new(Some(engine), Box::new(Mark), Reader { target: "fr".into(), reads: vec![] });
        core.log_text = true;
        core.tracker.snap = true;
        core.tracker.away_s = Some(AWAY_S);
        let mut told = String::new();
        let mut motion = Motion::default();
        let mut labels: Labels<Canvas> = Labels::default();
        let mut follower: Option<DeskFollower> = None;
        let mut poses: VecDeque<(f64, Pose)> = VecDeque::new();
        // The reading thread's: the look published, one being read (ready at, its scene, its view, its look), its scene waiting, the last look's view.
        let mut look: Option<Arc<LookRef>> = None;
        let mut reading: Option<(f64, orbiters_translate::core::Scene, EyeView, Arc<LookRef>)> = None;
        let mut scene: Option<(orbiters_translate::core::Scene, EyeView, u64)> = None;
        let mut last_view: Option<EyeView> = None;
        let (mut looked, mut looks, mut cost, mut quiet, mut turned) = (0u64, 0u32, Duration::from_millis(300), false, false);
        let (mut last_look, mut last_signature): (Option<f64>, Option<f64>) = (None, None);
        // The host's.
        let mut placed_look = 0u64;
        let mut placed_view: Option<EyeView> = None;
        let mut targets: (u64, Vec<Target>) = (0, Vec::new());
        let mut log = String::from("frame\tcovered\tmoving\tlooks\tyaw\tpitch\tfov\tsure\tmoved_px\tlabels (track cx cy w h alpha text)\n");
        let mut took = Duration::ZERO;
        for (i, path) in paths.iter().enumerate() {
            let t = i as f64 / fps;
            let picture = image::open(path).unwrap().to_rgba8();
            let client = [picture.width(), picture.height()];
            let mut rgba = picture.into_raw();
            let gray = Gray::from_rgba(&rgba, client[0] * 4, client[0], client[1]);
            let up = covered.iter().any(|(a, b)| (*a..=*b).contains(&i));
            // The follower, on this frame (its own thread, on VRChat's frames).
            let f = follower.get_or_insert_with(|| DeskFollower::new(client, SMALL as f32));
            let seen: Option<ViewNow> = if up {
                f.view.pause();
                f.forget_lines();
                None
            } else {
                let began = Instant::now();
                let mut small = gray.clone();
                for _ in 0..SMALL.trailing_zeros() {
                    small = small.half();
                }
                let for_targets = look.clone().filter(|l| l.no == targets.0);
                let now = f.frame(&small, t, for_targets.as_ref(), &targets.1, &mut |parts| parts.iter().map(|p| Some(gray.cut(*p))).collect());
                took += began.elapsed();
                poses.push_back((now.t, now.pose));
                while poses.front().is_some_and(|(at, _)| now.t - at > 4.0) {
                    poses.pop_front();
                }
                Some(now)
            };
            // The reading thread.
            if up {
                motion.reset();
                reading = None;
                scene = None;
            } else {
                let follows = seen.as_ref().is_some_and(|v| v.step.sure);
                if let Some(s) = core.poll(t, ([0.0; 3], [0.0, 0.0, -1.0])).filter(|_| follows || !motion.needs_look()) {
                    if let Some(v) = last_view {
                        scene = Some((s, v, look.as_ref().map_or(0, |l| l.no)));
                    }
                }
                match reading.take() {
                    Some(r) if t < r.0 => reading = Some(r),
                    Some((_, s, v, l)) => {
                        scene = Some((s, v, l.no));
                        last_view = Some(v);
                        look = Some(l);
                    }
                    None => {
                        if last_signature.is_none_or(|at| t - at >= SIGNATURE_EVERY.as_secs_f64() - 1e-6) {
                            last_signature = Some(t);
                            motion.sample(Some(signature_of(&rgba, client)));
                        }
                        let fresh = seen.as_ref().filter(|v| v.step.sure);
                        let pose = fresh.and_then(|v| view_track::pose_in(&poses, v.rate, t));
                        let speed = fresh.map(|v| v.rate[0].hypot(v.rate[1]));
                        if speed.is_some_and(|v| v > TURNING) {
                            turned = true;
                        }
                        let settled = turned && speed.is_some_and(|v| v < STILL);
                        let pace = vr_translate::pace_for(cost, false, quiet).as_secs_f64();
                        let due = settled || motion.needs_look() || last_look.is_none_or(|at| t - at >= pace);
                        let blocked = pose.is_none() && motion.moving();
                        if !blocked && due {
                            if settled {
                                turned = false;
                            }
                            let began = Instant::now();
                            motion.looked(motion.last_sample().or_else(|| Some(signature_of(&rgba, client))));
                            last_look = Some(t);
                            looks += 1;
                            let fov = fresh.and_then(|v| v.lens).map_or(FOV_DEFAULT_DEG, |l| l.fov_v.to_degrees());
                            let pose = pose.unwrap_or_else(|| poses.back().map_or(Pose::default(), |p| p.1));
                            let lens = Lens::new(client, fov);
                            let v = lens.view(pose);
                            let p = orbiters_translate::ocr::Rgba { width: client[0], height: client[1], pixels: &rgba };
                            let area = pct(client, AREA_PCT);
                            let zoom = (area[2] > ZOOM_FROM && looks % 2 == 0).then(|| {
                                let side = ZOOM_SIDE.min(area[2]).min(area[3]);
                                [client[0] / 2 - side / 2, client[1] / 2 - side / 2, side, side]
                            });
                            let l = Look { pair: orbiters_translate::place::Pair { pictures: [p, p], from: [[0, 0]; 2], views: [v, v] }, area, shown: &[], zoom };
                            let held: Vec<(u64, V3)> = seen.as_ref().map(|s| s.lines.iter().filter(|l| l.shows(s.t)).map(|l| (l.track, l.dir)).collect()).unwrap_or_default();
                            let read = core.engine.as_mut().unwrap().read(&l);
                            cost = began.elapsed();
                            if let Err(e) = &read {
                                told.push_str(&format!("{i}: read failed: {e}\n"));
                            }
                            if let Ok((lines, timings)) = read {
                                held_where_followed(&mut core, &held, t);
                                let before = core.tracker.tracks.iter().map(|t| t.id).max().unwrap_or(0);
                                let s = core.follow(t, &l, lines, timings, ([0.0; 3], pose.forward()));
                                quiet = !core.tracker.tracks.iter().any(|t| t.id > before);
                                looked += 1;
                                let read = core.tracker.tracks.iter().filter(|tr| tr.last_seen == t).map(|tr| tr.id).collect();
                                reading = Some((t + cost.as_secs_f64(), s, v, Arc::new(LookRef { no: looked, gray: gray.clone(), read, pose, lens })));
                            }
                        }
                    }
                }
            }
            for line in core.log.drain(..) {
                told.push_str(&format!("{i}: {line}\n"));
            }
            if let Some((s, _, _)) = &scene {
                told.push_str(&format!("{i}: scene of {} quads, {} lines followed\n", s.quads.len(), core.tracker.tracks.len()));
            }
            // The host.
            if up {
                labels.clear();
            }
            if let Some((s, v, no)) = scene.take().filter(|_| !up) {
                labels.place(&s.quads, &v);
                placed_look = no;
                placed_view = Some(v);
            }
            let now_targets = labels.targets();
            if targets.0 != placed_look || targets.1 != now_targets {
                targets = (placed_look, now_targets);
            }
            // As the screen shows it while frame i is on it: the follower's view `late` before, moved on to now (or not).
            let shown = seen.as_ref().map(|v| {
                let then = view_track::pose_in(&poses, v.rate, t - late).unwrap_or(v.pose);
                (ViewNow { t: t - late, pose: then, ..v.clone() }, if predict { t } else { t - late })
            });
            labels.animate((1.0 / fps) as f32, up, motion.moving(), shown.as_ref().map(|(v, at)| (v, *at)), placed_view.as_ref(), Some(pos2(0.0, 0.0)));
            let (pose, step, fov) = seen.as_ref().map_or((Pose::default(), Default::default(), 0.0), |v| (v.pose, v.step, v.lens.map_or(0.0, |l| l.fov_v.to_degrees())));
            let lost = seen.as_ref().map_or(0, |v| v.lines.iter().filter(|l| l.in_view && !l.shows(v.t)).count());
            told.push_str(&format!("{i}: {} labels placed, follower {} of {} lost, sure {}\n", labels.shown.len(), lost, seen.as_ref().map_or(0, |v| v.lines.len()), step.sure));
            log.push_str(&format!("{i}\t{up}\t{}\t{looks}\t{:.5}\t{:.5}\t{fov:.1}\t{}\t{:.1}\t", motion.moving(), pose.yaw, pose.pitch, step.sure, step.moved_px));
            for s in &labels.shown {
                let Some((x, y, a)) = s.window.at else { continue };
                let text = core.tracker.tracks.iter().find(|t| t.id == s.track).map_or(String::new(), |t| t.text.replace(['\t', '\n'], " "));
                let [w, h] = s.window.px;
                log.push_str(&format!("{} {:.1} {:.1} {w} {h} {a} {text}\t", s.track, x as f32 + w as f32 / 2.0, y as f32 + h as f32 / 2.0));
                for py in 0..h {
                    for px in 0..w {
                        let (sx, sy) = (x + px as i32, y + py as i32);
                        if sx < 0 || sy < 0 || sx as u32 >= client[0] || sy as u32 >= client[1] {
                            continue;
                        }
                        let src = ((py * w + px) * 4) as usize;
                        let Some(p) = s.window.picture.get(src..src + 4) else { continue };
                        let k = a as f32 / 255.0;
                        let cover = p[3] as f32 / 255.0 * k;
                        let dst = ((sy as u32 * client[0] + sx as u32) * 4) as usize;
                        for c in 0..3 {
                            rgba[dst + c] = (p[c] as f32 * k + rgba[dst + c] as f32 * (1.0 - cover)).round().clamp(0.0, 255.0) as u8;
                        }
                    }
                }
            }
            log.push('\n');
            let frame = image::RgbaImage::from_raw(client[0], client[1], rgba).unwrap();
            image::DynamicImage::ImageRgba8(frame).to_rgb8().save(out.join(format!("f{i:04}.jpg"))).unwrap();
        }
        std::fs::write(out.join("replay.tsv"), log).unwrap();
        std::fs::write(out.join("core.log"), told).unwrap();
        eprintln!("{} frames replayed, {looks} looks, follower {:.1} ms a frame (debug build)", paths.len(), took.as_secs_f64() * 1000.0 / paths.len().max(1) as f64);
    }
}
