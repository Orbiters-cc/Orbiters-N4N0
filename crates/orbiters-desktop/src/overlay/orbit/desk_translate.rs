//! Translation on the desktop (REQUEST15 item 2; the orbit menu's Translation, `Settings::translate`): the text VRChat's window shows, read a few times a
//! second, and its translation laid over it on the screen, as VR's ([`crate::overlay::translate`]) lays it in the room. The same reader, translators, cache and
//! painting; what differs is where the picture comes from and where a translation goes:
//!
//! - the picture is VRChat's own window through Windows Graphics Capture: only its pixels, never a window over it (ours included), so nothing of ours is read;
//! - there is one picture, not two eyes: [`orbiters_translate::core::Core`] is given the same picture as both eyes, so every line lies at the fallback distance
//!   on its ray and its quad, seen through the same view, falls back on the line's own pixels ([`screen_rect`]);
//! - a translation is a window of ours ([`super::desktop::PanelWindow`], letting every click through) over the line, right where it is in VRChat's window.
//!
//! On a screen the view moves with the mouse and the keys, not with a head that is tracked, and nothing outside VRChat says where it looks. But a translation's
//! world point is the very text it translates, and that text is in every frame of VRChat's window: the follower ([`follow_run`], on a capture of its own) finds
//! each line shown again in every new frame ([`orbiters_translate::follow`]) and its translation moves with it, whatever moved the view (a turn, a look up or
//! down, a step, a jump, a crouch) and whatever avatar is worn. A line it cannot find (out of view, behind something, its frame too changed) goes at once: a
//! translation never stays where its text is not (batch 1130 M round 9; before, every translation stayed where it was read and only went once the patches below
//! said the view had moved). The reading thread still looks at a few small patches of the window ten times a second ([`Signature`]): while the view moves it
//! does not read, and a translation the follower has nothing of goes, as before; once the view is still it reads again. While one of VRChat's menus or ours is
//! up they go too, and reading waits (VR does the same), as the menus cover the view.

use orbiters_core::app_log::OrLog as _;
use orbiters_core::locks::*;
use super::desktop::{client_in_frame, Gpu, PanelWindow};
use crate::backend::Ctl;
use crate::overlay::translate::{self as vr_translate, LanFound, Nobody};
use crate::state::{Snapshot, TranslateState, TranslateStatus};
use egui::{pos2, Pos2, Rect, Vec2};
use orbiters_core::settings::{TranslateProvider, TranslateSettings};
use orbiters_translate::core::{Activity, Core, Quad, Reader, MOST_SHOWN};
use orbiters_translate::follow::{self, Gray, Track};
use orbiters_translate::geometry::{EyeView, Mirror, IDENTITY};
use orbiters_translate::paint::Painted;
use orbiters_translate::place::Placed;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::Interface;
use windows::Graphics::Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession};
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Direct3D11::{ID3D11Texture2D, D3D11_BOX, D3D11_CPU_ACCESS_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING};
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
/// Around a line, the part of the look its picture is cut from (pixels a side): some of what surrounds it, for texture.
const FOLLOW_MARGIN: f32 = 6.0;
/// How often the patches are looked at for a view that moved.
const SIGNATURE_EVERY: Duration = Duration::from_millis(100);
/// VRChat's field of view on a screen (its default, degrees from top to bottom): what the view a picture is read through has. Every line lies at the
/// fallback distance whatever it is (one picture tells no distance), so it only sets how large letters are in degrees, which the reader's rules measure.
const VERTICAL_FOV_DEG: f32 = 60.0;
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

/// The view a picture of `size` pixels is read through: an eye at the origin looking along -Z, VRChat's field of view, square pixels.
pub(crate) fn view(size: [u32; 2]) -> EyeView {
    let ty = (VERTICAL_FOV_DEG.to_radians() / 2.0).tan();
    let tx = ty * size[0] as f32 / size[1].max(1) as f32;
    EyeView { eye: IDENTITY, mirror: Mirror { from: [-tx, -ty], spans: [2.0 * tx, 2.0 * ty] }, size: [size[0] as f32, size[1] as f32] }
}

/// Where a translation's quad lies in the picture it was read in, pixels of that picture: the box round its corners seen through [`view`]. `None` when it is
/// not in front.
pub(crate) fn screen_rect(quad: &Quad, size: [u32; 2]) -> Option<Rect> {
    let v = view(size);
    let corners = Placed { pose: quad.pose, width: quad.width, height: quad.height, measured: false, distance: 0.0 }.corners();
    let points: Option<Vec<[f32; 2]>> = corners.iter().map(|c| v.project(*c)).collect();
    let points = points?;
    let (mut min, mut max) = (pos2(f32::MAX, f32::MAX), pos2(f32::MIN, f32::MIN));
    for p in points {
        min = min.min(pos2(p[0], p[1]));
        max = max.max(pos2(p[0], p[1]));
    }
    let r = Rect::from_min_max(min, max);
    (r.is_finite() && r.width() >= 2.0 && r.height() >= 2.0).then_some(r)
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
    staging: Vec<Option<(ID3D11Texture2D, u32, u32)>>,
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
        Ok(Self { gpu: gpu.clone(), pool, session, _item: item, size: (size.Width, size.Height), window: window.0 as isize, frame: None, fresh: false, staging: Vec::new() })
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
        }
        true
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
        let (dx, dy) = client_in_frame(HWND(self.window as *mut _));
        let [left, top, right, bottom] = super::desktop::source_box(part, (dx, dy), frame)?;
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
    /// VRChat's window and its client area's size, while it is on the screen; `None` otherwise. With VRChat's process, asked again before a capture starts.
    window: Option<(isize, [u32; 2])>,
    pid: u32,
    /// A menu (VRChat's or ours) covers the view: no reading, nothing shown.
    paused: bool,
    settings: Option<(TranslateSettings, String)>,
    /// The latest scene, with the size of the picture it was read in and that look's number.
    scene: Option<(orbiters_translate::core::Scene, [u32; 2], u64)>,
    /// The last look read: its number, its picture in grey (from which the follower cuts each line's picture) and the lines it read.
    look: Option<Arc<LookRead>>,
    /// The lines shown and where they lay in the look they were read in (its number): what the follower follows.
    targets: (u64, Vec<(u64, Rect)>),
    /// Where the follower last found them (where the place each was read at is now, client pixels; `None`: lost), for that look, and when.
    followed: (u64, Vec<(u64, Option<Rect>)>, Option<Instant>),
    /// The view moved since the last look: what was read is stale.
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

/// A look read, as the follower needs it: its number, its picture in grey, and the lines (tracks) read in it. A line not read in it is cut from no look
/// later than the last that read it (batch 1130 M round 12: cut again where it had been read, a line gone from there was followed on whatever lay there now,
/// VRChat's menu's translations left over the world after it closed).
pub(crate) struct LookRead {
    pub no: u64,
    pub gray: Gray,
    pub read: Vec<u64>,
}

/// A translation on the screen: its window, the line it shows, where.
struct Shown<W> {
    window: W,
    track: u64,
    picture: Arc<Painted>,
    /// Client pixels of the picture it was read in; the same unscaled (the look's pixels: where the follower cuts its picture).
    rect: Rect,
    read_at: Rect,
    /// How far the follower found it moved since (client pixels).
    shift: Vec2,
    /// Found by the follower in a frame since it was first placed: until then it does not show while the follower is following.
    confirmed: bool,
    alpha: f32,
    to: f32,
}

/// The translations showing, each on its surface: placed from each scene, moved where the follower finds their lines, faded in and out.
pub(crate) struct Labels<W> {
    shown: Vec<Shown<W>>,
}

impl<W> Default for Labels<W> {
    fn default() -> Self {
        Self { shown: Vec::new() }
    }
}

/// The desktop's translations: the reading thread while Translation is on, and a window for each translation shown.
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
    /// VRChat's window and its size the translations shown were placed in.
    placed_in: Option<(isize, [u32; 2])>,
    /// The look the translations shown come from, and its picture's size.
    placed_look: u64,
    placed_size: [u32; 2],
    follower: Option<std::thread::JoinHandle<()>>,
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
    /// ours is up. Never waits.
    pub fn update(&mut self, snap: &Snapshot, backend: &Ctl, on: Option<OnScreen>, covered: bool) {
        self.retired.retain(|t| !t.is_finished());
        let wanted = reads_window(&snap.settings.translate);
        if !wanted {
            if self.thread.is_some() {
                self.stop_thread();
            }
            self.labels.clear();
            // The model is let go once the thread ends (within a look and a decoder step): the page sees it go (batch 1203).
            let model = self.shared.locked().model.now(ROLE);
            self.report(backend, TranslateStatus { model, ..Default::default() });
            return;
        }
        if !self.remote_set {
            // Orbiters' translation service through the desktop service, which holds the account's credential (as the VR overlay does).
            let backend = backend.clone();
            *vr_translate::REMOTE.locked() = Some(Arc::new(move |batch: &orbiters_translate::provider::Batch| backend.translate(batch.clone()).map_err(Into::into)));
            self.remote_set = true;
        }
        if self.thread.is_none() {
            self.start();
        }
        let now = Instant::now();
        let dt = self.last_turn.map_or(0.0, |t| (now - t).as_secs_f32());
        self.last_turn = Some(now);
        let (scene, moving, status) = {
            let mut s = self.shared.locked();
            s.window = on.map(|o| (o.window.0 as isize, [o.client.x.max(0.0) as u32, o.client.y.max(0.0) as u32]));
            s.pid = on.map_or(0, |o| o.pid);
            s.paused = covered;
            s.settings = Some((snap.settings.translate.clone(), vr_translate::target(&snap.settings)));
            (s.scene.take(), s.moving, TranslateStatus { model: s.model.now(ROLE), ..s.status.clone() })
        };
        let followed = self.shared.locked().followed.clone();
        // A menu over the view, another window or another size: what showed was for a view that may not be there when it comes back (verify-r15).
        let now_in = on.map(|o| (o.window.0 as isize, [o.client.x.max(0.0) as u32, o.client.y.max(0.0) as u32]));
        if covered || now_in != self.placed_in {
            self.labels.clear();
            self.placed_in = now_in;
        }
        if let Some((scene, size, look)) = scene.filter(|_| !covered) {
            self.labels.place(&scene.quads, size, on.map(|o| o.client));
            self.placed_look = look;
            self.placed_size = size;
        }
        // What the follower follows: the lines showing, where they lay in their look.
        let targets = self.labels.targets();
        {
            let mut s = self.shared.locked();
            if s.targets.0 != self.placed_look || s.targets.1 != targets {
                s.targets = (self.placed_look, targets);
            }
        }
        // Nothing over a menu, nothing where VRChat's window is not; over a view that moved, only what the follower found.
        let hide = covered || on.is_none();
        let follows = on.is_some_and(|o| [o.client.x.max(0.0) as u32, o.client.y.max(0.0) as u32] == self.placed_size)
            && followed.0 == self.placed_look
            && followed.2.is_some_and(|t| t.elapsed() < FOLLOW_FRESH);
        let shown_now = self.labels.animate(dt, hide, moving, follows.then_some(&followed.1), on.map(|o| o.origin));
        self.shared.locked().status.shown = shown_now;
        self.report(backend, TranslateStatus { shown: shown_now, ..status });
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

impl<W: Surface> Labels<W> {
    /// The scene's quads onto the windows: a line keeps its window while it shows; lines no longer wanted fade out.
    fn place(&mut self, quads: &[Quad], size: [u32; 2], client: Option<Vec2>) {
        let wanted: Vec<(&Quad, Rect)> = quads.iter().take(MOST_SHOWN).filter_map(|q| screen_rect(q, size).map(|r| (q, r))).collect();
        for s in &mut self.shown {
            if !wanted.iter().any(|(q, _)| q.track == s.track) {
                s.to = 0.0;
            }
        }
        // The picture read may be of another size than the window now (it is being resized): what it says is placed in proportion.
        let scale = client.map_or(egui::vec2(1.0, 1.0), |c| egui::vec2(c.x / size[0].max(1) as f32, c.y / size[1].max(1) as f32));
        for (q, r) in wanted {
            let rect = Rect::from_min_max(pos2(r.min.x * scale.x, r.min.y * scale.y), pos2(r.max.x * scale.x, r.max.y * scale.y));
            let rect = Rect::from_min_max(rect.min.round(), rect.max.round());
            let px = [rect.width().max(1.0) as u32, rect.height().max(1.0) as u32];
            let at = self.shown.iter().position(|s| s.track == q.track);
            let fresh = |q: &Quad| -> Option<Shown<W>> {
                let mut window = W::made(px)?;
                window.show(&scaled_premultiplied(&q.picture.rgba, q.picture.width, q.picture.height, px));
                Some(Shown { window, track: q.track, picture: q.picture.clone(), rect, read_at: r, shift: Vec2::ZERO, confirmed: false, alpha: 0.0, to: 1.0 })
            };
            match at {
                Some(i) if self.shown[i].window.px() == px => {
                    let s = &mut self.shown[i];
                    if !Arc::ptr_eq(&s.picture, &q.picture) {
                        s.window.show(&scaled_premultiplied(&q.picture.rgba, q.picture.width, q.picture.height, px));
                        s.picture = q.picture.clone();
                    }
                    // Where it shows stays until the follower says where its line is now: the look was read from a frame a third of a second old, and
                    // put back there a translation followed through a turn jumped back to where its line was then (batch 1130 M round 12).
                    let showing = s.rect.min + s.shift;
                    s.rect = rect;
                    s.read_at = r;
                    s.shift = if s.confirmed { showing - rect.min } else { Vec2::ZERO };
                    s.to = 1.0;
                }
                Some(i) => {
                    // Another size: a window of its size, shown at once where it showed (it was showing).
                    if let Some(mut made) = fresh(q) {
                        let was = &self.shown[i];
                        made.alpha = was.alpha;
                        made.confirmed = was.confirmed;
                        if was.confirmed {
                            made.shift = was.rect.min + was.shift - rect.min;
                        }
                        self.shown[i] = made;
                    }
                }
                None => {
                    if let Some(made) = fresh(q) {
                        self.shown.push(made);
                    }
                }
            }
        }
    }

    /// Fades each toward where it goes, puts it on the screen over VRChat's window where the follower found its line (`followed`, while it follows), and lets
    /// go of those gone. `hide`: all go at once (a menu, no window). A line the follower lost (out of view, behind something, its text gone) fades out, and back
    /// in if found again meanwhile: never a blink. With nothing from the follower for it: one shown stays while the view is still (`moving`: it goes), one not
    /// yet found again waits for it while the follower follows (`followed`). Says how many show.
    fn animate(&mut self, dt: f32, hide: bool, moving: bool, followed: Option<&Vec<(u64, Option<Rect>)>>, origin: Option<Pos2>) -> u32 {
        for s in &mut self.shown {
            let found = followed.and_then(|f| f.iter().find(|(t, _)| *t == s.track)).map(|(_, at)| *at);
            let lost = match found {
                Some(Some(now)) => {
                    let shift = now.min - s.read_at.min;
                    // Found again far from where it shows (lost in a fast turn, read again there): it fades in there, it never leaps across.
                    if s.confirmed && (shift - s.shift).length() > LEAP_PX {
                        s.alpha = 0.0;
                    }
                    s.shift = shift;
                    s.confirmed = true;
                    false
                }
                Some(None) => true,
                None => moving || (!s.confirmed && followed.is_some()),
            };
            let step = if hide { 1.0 } else { dt / FADE.as_secs_f32() };
            let to = if hide || lost { 0.0 } else { s.to };
            s.alpha = if to > s.alpha { (s.alpha + step).min(to) } else { (s.alpha - step).max(to) };
            match origin {
                Some(o) if s.alpha > 0.0 => {
                    let at = POINT { x: (o.x + s.rect.min.x + s.shift.x).round() as i32, y: (o.y + s.rect.min.y + s.shift.y).round() as i32 };
                    s.window.put(at, (s.alpha * 255.0).round() as u8);
                }
                _ => s.window.take_down(),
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

    /// What the follower follows: the lines showing, where they lay in their look.
    fn targets(&self) -> Vec<(u64, Rect)> {
        self.shown.iter().filter(|s| s.to > 0.0).map(|s| (s.track, s.read_at)).collect()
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
    lines: Vec<orbiters_translate::ocr::Line>,
    timings: orbiters_translate::pipeline::Timings,
    gaze: ([f32; 3], [f32; 3]),
) -> Option<orbiters_translate::core::Scene> {
    if stop.load(Ordering::Relaxed) {
        return None;
    }
    Some(core.follow(now, look, lines, timings, gaze))
}

/// Where the follower cuts a line's picture from: its place in the look, widened by [`FOLLOW_MARGIN`] (its top left corner).
fn follow_corner(read_at: Rect) -> Pos2 {
    pos2((read_at.min.x - FOLLOW_MARGIN).max(0.0).round(), (read_at.min.y - FOLLOW_MARGIN).max(0.0).round())
}

/// A line the follower follows: its translation's track, its picture (cut from a look that read it, about `cut`, where it was read there), and how it is
/// followed (`None`: given up until a look reads it again).
struct Following {
    track: u64,
    template: Gray,
    cut: Rect,
    found: Option<Track>,
}

impl Following {
    /// Cut from `gray` (a look that read it) about `rect`, where it was read, at `now`.
    fn cut(track: u64, gray: &Gray, rect: Rect, now: f64) -> Self {
        let corner = follow_corner(rect);
        let template = gray.cut([corner.x as u32, corner.y as u32, (rect.width() + 2.0 * FOLLOW_MARGIN).round() as u32, (rect.height() + 2.0 * FOLLOW_MARGIN).round() as u32]);
        Self { track, template, cut: rect, found: Some(Track::new([corner.x, corner.y], now)) }
    }

    /// Where the place it was cut about is now, when found in the latest frame.
    fn now(&self) -> Option<Rect> {
        let corner = follow_corner(self.cut);
        self.found.and_then(|f| f.shown()).map(|at| self.cut.translate(Vec2::new(at[0] - corner.x, at[1] - corner.y)))
    }
}

/// The follower's lines: each line shown, its picture cut from the look it was read in, found again in each newer frame.
#[derive(Default)]
pub(crate) struct Follower {
    lines: Vec<Following>,
    /// The targets the lines were made for.
    following: (u64, Vec<(u64, Rect)>),
}

impl Follower {
    /// Nothing followed any more (a menu up, another window, another size).
    pub(crate) fn forget(&mut self) {
        self.lines.clear();
        self.following = (0, Vec::new());
    }

    /// A new frame of `client` pixels at `now` (seconds): the lines of `targets` looked for in it, `read` giving the part of the frame asked for (the line's
    /// number, and x, y, width, height). A line still found keeps its picture whatever look placed it since (cut again from each look, it crept off its text,
    /// round 9); one read in `look` and not found is cut from it; one neither found nor read in it is lost: a line is never followed where it is not read.
    /// Where each was found (where the place it was read at is now), `None`: lost.
    pub(crate) fn frame(&mut self, look: &LookRead, targets: &(u64, Vec<(u64, Rect)>), client: [u32; 2], now: f64, read: &mut dyn FnMut(usize, [u32; 4]) -> Option<Gray>) -> Vec<(u64, Option<Rect>)> {
        if self.following != *targets {
            let mut kept = std::mem::take(&mut self.lines);
            self.lines = targets
                .1
                .iter()
                .map(|(track, rect)| {
                    let had = kept.iter().position(|l| l.track == *track).map(|i| kept.swap_remove(i));
                    let read_now = targets.0 == look.no && look.read.contains(track);
                    match had {
                        Some(l) if l.found.is_some_and(|f| f.seen) => l,
                        _ if read_now => Following::cut(*track, &look.gray, *rect, now),
                        Some(l) => l,
                        None => Following { track: *track, template: Gray::default(), cut: *rect, found: None },
                    }
                })
                .collect();
            self.following = targets.clone();
        }
        for (i, line) in self.lines.iter_mut().enumerate() {
            let Some(track) = line.found.as_mut() else { continue };
            let found = track.region(now, client, [line.template.w, line.template.h]).and_then(|r| Some((r, follow::locate(&line.template, &read(i, r)?))));
            match found {
                Some((r, hit)) => track.found(r, hit, now),
                None => track.found([0; 4], None, now),
            }
            if track.given_up(now) {
                line.found = None;
            }
        }
        self.lines.iter().map(|l| (l.track, l.now())).collect()
    }
}

/// The follower: each line shown found again in every new frame of VRChat's window ([`orbiters_translate::follow::locate`]), on a capture of its own, so a look
/// being read meanwhile (a third of a second) never holds it up. Each line is looked for about where its speed puts it; what it finds goes to the host
/// ([`Shared::followed`]). Nothing while a menu is up, VRChat's window is not on the screen, or nothing shows.
fn follow_run(shared: &Mutex<Shared>, stop: &AtomicBool) {
    let Some(gpu) = Gpu::new().map_err(|e| log_warn!("desk translate follow: {e}", e = e)).ok() else { return }; // i18n: not shown (a log's line)
    let started = Instant::now();
    let mut grab: Option<Grab> = None;
    let mut follower = Follower::default();
    let mut tally = FollowTally::default();
    let mut buffer = Vec::new();
    while !stop.load(Ordering::Relaxed) {
        let (window, paused, pid, targets, look) = {
            let s = shared.locked();
            (s.window, s.paused, s.pid, s.targets.clone(), s.look.clone())
        };
        let (Some((hwnd, client)), false, Some(look)) = (window, paused, look) else {
            follower.forget();
            std::thread::sleep(Duration::from_millis(30));
            continue;
        };
        if targets.0 != look.no || targets.1.is_empty() || look.gray.w != client[0] || look.gray.h != client[1] {
            follower.forget();
            std::thread::sleep(Duration::from_millis(15));
            continue;
        }
        if grab.as_ref().is_none_or(|g| g.window != hwnd) {
            grab = Some(&gpu).filter(|_| super::desktop::is_vrchat_window(HWND(hwnd as *mut _), pid)).and_then(|g| Grab::new(HWND(hwnd as *mut _), g).map_err(|e| log_warn!("desk translate follow: {e}", e = e)).ok()); // i18n: not shown (a log's line)
            if grab.is_none() {
                std::thread::sleep(Duration::from_millis(500));
                continue;
            }
        }
        let Some(g) = grab.as_mut() else { continue };
        if !g.newest() {
            // Another size: what was read no longer lies where it was.
            follower.forget();
            continue;
        }
        if !g.fresh {
            std::thread::sleep(Duration::from_millis(3));
            continue;
        }
        let now = started.elapsed().as_secs_f64();
        let found = follower.frame(&look, &targets, client, now, &mut |i, r| {
            let stride = g.read(i, r, &mut buffer)?;
            Some(Gray::from_bgra(&buffer, stride, r[2], r[3]))
        });
        tally.frame(&found);
        tally.note_every(Duration::from_secs(10));
        shared.locked().followed = (look.no, found, Some(Instant::now()));
    }
}

/// The lines the follower holds moved, in the tracker, to where it found them as a look's picture was taken (`held`: each line's place as read, where it is
/// now; client pixels of `view`'s picture): read again, a line is then the same line where it is, not a new one where it was, which waited two more looks
/// before it showed while the old one stayed where its text had been (batch 1130 M round 12, Enzo's recordings of 2026-12-04).
fn held_where_followed(core: &mut Core, view: &EyeView, held: &[(u64, Rect)]) {
    use orbiters_translate::geometry::{add, norm, normalized, scale, sub};
    for t in &mut core.tracker.tracks {
        let Some((_, at)) = held.iter().find(|(id, _)| *id == t.id) else { continue };
        let centre = t.placed.centre();
        let (eye, towards) = view.ray([at.center().x, at.center().y]);
        let from = normalized(sub(centre, eye));
        // Turned about the eye from its ray to the new one, as the view turned: it faces the eye as it did, as large as it showed.
        let turn = turn_between(from, towards);
        let to = add(eye, scale(towards, norm(sub(centre, eye))));
        let mut pose = t.placed.pose;
        for k in 0..3 {
            for c in 0..3 {
                pose[k][c] = (0..3).map(|m| turn[k][m] * t.placed.pose[m][c]).sum();
            }
            pose[k][3] = to[k];
        }
        t.placed.pose = pose;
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

/// The reading thread's pace, told to the translation log every few seconds while it reads: how many looks and how long each took, and how often it waited
/// for the view to be still or for a menu to go. Desktop sessions had no such line (batch 1130 M round 12).
struct LookRate {
    since: Instant,
    looks: u32,
    took: Duration,
    moving: u32,
    paused: u32,
}

impl Default for LookRate {
    fn default() -> Self {
        Self { since: Instant::now(), looks: 0, took: Duration::ZERO, moving: 0, paused: 0 }
    }
}

impl LookRate {
    fn look(&mut self, took: Duration) {
        self.looks += 1;
        self.took += took;
    }

    fn note_every(&mut self, every: Duration) {
        let s = self.since.elapsed();
        if s < every {
            return;
        }
        if self.looks > 0 || self.moving > 0 {
            let each = self.took.as_millis() as u32 / self.looks.max(1);
            vr_translate::note(&format!("desktop: {} looks in {:.0} s ({each} ms each), {} waits for a still view, {} for a menu", self.looks, s.as_secs_f32(), self.moving, self.paused)); // i18n: not shown (a log's line)
        }
        *self = Self::default();
    }
}

/// The follower's work, told to the translation log every few seconds while it follows: frames, lines followed in them, and lines lost.
struct FollowTally {
    since: Instant,
    frames: u32,
    lines: u32,
    lost: u32,
}

impl Default for FollowTally {
    fn default() -> Self {
        Self { since: Instant::now(), frames: 0, lines: 0, lost: 0 }
    }
}

impl FollowTally {
    fn frame(&mut self, found: &[(u64, Option<Rect>)]) {
        self.frames += 1;
        self.lines += found.len() as u32;
        self.lost += found.iter().filter(|(_, at)| at.is_none()).count() as u32;
    }

    fn note_every(&mut self, every: Duration) {
        let s = self.since.elapsed();
        if s < every {
            return;
        }
        if self.frames > 0 {
            vr_translate::note(&format!("desktop follower: {} frames in {:.0} s, {:.1} lines a frame, {:.0}% of them lost", self.frames, s.as_secs_f32(), self.lines as f32 / self.frames as f32, 100.0 * self.lost as f32 / self.lines.max(1) as f32)); // i18n: not shown (a log's line)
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
    // Whether the view moved since the last look ([`Motion`]).
    let mut motion = Motion::default();
    // Nothing new last time: a slower pace until something changes.
    let mut quiet = false;
    let mut rate = LookRate::default();
    vr_translate::note("desktop reading started"); // i18n: not shown (a log's line)
    while !stop.load(Ordering::Relaxed) {
        let (window, paused, now_settings, pid) = {
            let s = shared.locked();
            (s.window, s.paused, s.settings.clone(), s.pid)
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
        // Translations that came meanwhile show at once; none from before a look is due again (they would lie where the view no longer has them).
        if let Some(scene) = core.poll(started.elapsed().as_secs_f64(), ([0.0; 3], [0.0, 0.0, -1.0])).filter(|_| !motion.needs_look()) {
            let mut s = shared.locked();
            let size = s.window.map(|(_, c)| c).unwrap_or([1, 1]);
            let look = s.look.as_ref().map_or(0, |l| l.no);
            s.scene = Some((scene, size, look));
        }
        vr_translate::take_logs(&mut core);
        let Some((hwnd, client)) = window.filter(|_| gpu.is_some()) else {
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
        if !g.newest() {
            // Its size changed: what was read no longer lies where it was.
            reset_motion(&mut motion, shared);
        }
        // Did the view move? Ten times a second, a few small patches.
        if last_signature.is_none_or(|t| t.elapsed() >= SIGNATURE_EVERY) {
            last_signature = Some(Instant::now());
            motion.sample(g.signature(client));
            shared.locked().moving = motion.moving();
        }
        let pace = vr_translate::pace_for(cost, false, quiet);
        let due = motion.needs_look() || last_look.is_none_or(|t| t.elapsed() >= pace);
        if motion.moving() || !due {
            rate.moving += u32::from(motion.moving());
            std::thread::sleep(Duration::from_millis(30));
            continue;
        }
        let began = Instant::now();
        let Some(rgba) = g.picture(client) else {
            std::thread::sleep(Duration::from_millis(30));
            continue;
        };
        // Where the follower has each line as this picture is taken: the tracker moved there, so that a line read again is the same line.
        let held: Vec<(u64, Rect)> = {
            let s = shared.locked();
            s.followed.1.iter().filter_map(|(t, at)| at.map(|r| (*t, r))).filter(|_| s.followed.2.is_some_and(|at| at.elapsed() < FOLLOW_FRESH)).collect()
        };
        motion.looked(motion.last_sample().or_else(|| g.signature(client)));
        last_look = Some(began);
        looks += 1;
        let view = view(client);
        let picture = orbiters_translate::ocr::Rgba { width: client[0], height: client[1], pixels: &rgba };
        let pair = orbiters_translate::place::Pair { pictures: [picture, picture], from: [[0, 0]; 2], views: [view, view] };
        let area = pct(client, AREA_PCT);
        let zoom = (area[2] > ZOOM_FROM && looks % 2 == 0).then(|| {
            let side = ZOOM_SIDE.min(area[2]).min(area[3]);
            [client[0] / 2 - side / 2, client[1] / 2 - side / 2, side, side]
        });
        let look = orbiters_translate::pipeline::Look { pair, area, shown: &[], zoom };
        let read = match core.engine.as_mut() {
            Some(engine) => engine.read(&look),
            None => Err(anyhow::anyhow!("the text reader is not loaded")), // i18n: not shown (log detail)
        };
        let gaze = ([0.0; 3], [0.0, 0.0, -1.0]);
        let now = started.elapsed().as_secs_f64() - began.elapsed().as_secs_f64();
        cost = began.elapsed();
        rate.look(cost);
        rate.note_every(Duration::from_secs(10));
        let mut s = shared.locked();
        match read {
            Ok((lines, timings)) => {
                held_where_followed(&mut core, &view, &held);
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
                // The look's picture, in grey, for the follower: each line shown is cut from it and found again in newer frames.
                looked += 1;
                let read = core.tracker.tracks.iter().filter(|t| t.last_seen == now).map(|t| t.id).collect();
                s.look = Some(Arc::new(LookRead { no: looked, gray: Gray::from_rgba(&rgba, client[0] * 4, client[0], client[1]), read }));
                s.scene = Some((scene, client, looked));
            }
            Err(e) => s.status.state = TranslateState::Problem { key: orbiters_i18n::mark("The text reader could not start.").into(), detail: Some(e.to_string()) },
        }
    }
    core.save_cache(true);
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_translate::ocr::{Line, TextBox};
    use orbiters_translate::picture::{draw_text, Text};
    use orbiters_translate::pipeline::{Look, Timings};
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
                let scene = core.follow(k as f64 * 0.05, &look, vec![line.clone()], Timings::default(), gaze);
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
            assert!(follow_unless_stopped(&mut core, &stop, k as f64 * 0.05, &look, vec![line.clone()], Timings::default(), ([0.0; 3], [0.0, 0.0, -1.0])).is_none());
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(*asked.lock().unwrap(), 0, "nothing asked after Off");
        assert!(core.tracker.tracks.is_empty(), "nothing followed");
        // Still on, the same look is followed and asked for: the test sees what it says it does.
        stop.store(false, Ordering::Relaxed);
        for k in 0..200 {
            let _ = follow_unless_stopped(&mut core, &stop, 2.0 + k as f64 * 0.05, &look, vec![line.clone()], Timings::default(), ([0.0; 3], [0.0, 0.0, -1.0]));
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

    /// A grey picture of `size` with texture everywhere (no two places alike) and, when given, a dark line of text on a light plate at `at`.
    fn textured(size: [u32; 2], seed: u32, text: Option<(&str, [f32; 2])>) -> Gray {
        let mut x = seed.wrapping_mul(2654435761).wrapping_add(7);
        let mut rgba = Vec::with_capacity((size[0] * size[1] * 4) as usize);
        for _ in 0..size[0] * size[1] {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            let v = (x % 200) as u8 + 20;
            rgba.extend_from_slice(&[v, v, v, 255]);
        }
        if let Some((t, at)) = text {
            let plate = draw_text(size[0], size[1], [235, 228, 210], &[Text { text: t.into(), at, size: 40.0, colour: [20, 20, 20] }]);
            let b = ink(&plate.rgba, size[0]).expand(10.0);
            for y in b.min.y.max(0.0) as u32..(b.max.y as u32).min(size[1]) {
                for x in b.min.x.max(0.0) as u32..(b.max.x as u32).min(size[0]) {
                    let i = ((y * size[0] + x) * 4) as usize;
                    rgba[i..i + 4].copy_from_slice(&plate.rgba[i..i + 4]);
                }
            }
        }
        Gray::from_rgba(&rgba, size[0] * 4, size[0], size[1])
    }

    /// Batch 1130 M round 12 (Enzo's first recording, frames 127 to 180): VRChat's menu read, then closed; the next look did not read its lines but the
    /// tracker still had them there, and the follower cut their pictures again from that look, where the menu had been: their translations stayed on the
    /// world. A line not read again and no longer found is lost, never cut again where it was.
    #[test]
    fn a_line_gone_from_where_it_was_read_is_not_followed_there() {
        let size = [640u32, 360];
        let menu = textured(size, 1, Some(("Launch Pad", [200.0, 150.0])));
        let rect = { let r = ink(&draw_text(size[0], size[1], [235, 228, 210], &[Text { text: "Launch Pad".into(), at: [200.0, 150.0], size: 40.0, colour: [20, 20, 20] }]).rgba, size[0]); r.expand(4.0) };
        let mut follower = Follower::default();
        let read = |no: u64, gray: &Gray, read: Vec<u64>| LookRead { no, gray: gray.clone(), read };
        let look1 = read(1, &menu, vec![7]);
        let targets = (1, vec![(7u64, rect)]);
        let found = follower.frame(&look1, &targets, size, 0.0, &mut |_, r| Some(menu.cut(r)));
        assert!(found[0].1.is_some_and(|at| (at.min - rect.min).length() < 1.5), "read and found where it is: {found:?}");
        // The menu closed: the world there now, nothing read there.
        let world = textured(size, 2, None);
        let found = follower.frame(&look1, &targets, size, 0.03, &mut |_, r| Some(world.cut(r)));
        assert_eq!(found[0].1, None, "its text gone: lost");
        let look2 = read(2, &world, vec![]);
        let targets = (2, vec![(7u64, rect)]);
        for k in 0..10 {
            let found = follower.frame(&look2, &targets, size, 0.1 + k as f64 * 0.03, &mut |_, r| Some(world.cut(r)));
            assert_eq!(found[0].1, None, "never followed on what lies there now (frame {k})");
        }
    }

    /// A line still found keeps the picture it was read with across looks, and is followed through a turn even when a look reads it no more.
    #[test]
    fn a_line_found_keeps_its_picture_through_looks_that_missed_it() {
        let size = [640u32, 360];
        let at = |dx: f32| textured(size, 3, Some(("Flight Tool", [150.0 + dx, 120.0])));
        let rect = ink(&draw_text(size[0], size[1], [235, 228, 210], &[Text { text: "Flight Tool".into(), at: [150.0, 120.0], size: 40.0, colour: [20, 20, 20] }]).rgba, size[0]).expand(4.0);
        let mut follower = Follower::default();
        let first = at(0.0);
        let look1 = LookRead { no: 1, gray: first.clone(), read: vec![3] };
        follower.frame(&look1, &(1, vec![(3, rect)]), size, 0.0, &mut |_, r| Some(first.cut(r)));
        let mut last = None;
        for k in 1..=8 {
            let frame = at(10.0 * k as f32);
            // A look in the middle of the turn that did not read it (the tracker keeps it where it was).
            let look = if k == 4 { LookRead { no: 2, gray: frame.clone(), read: vec![] } } else { LookRead { no: 1, gray: first.clone(), read: vec![3] } };
            let targets = (look.no, vec![(3u64, rect)]);
            let found = follower.frame(&look, &targets, size, k as f64 / 30.0, &mut |_, r| Some(frame.cut(r)));
            last = found[0].1;
            assert!(last.is_some_and(|r| (r.min.x - rect.min.x - 10.0 * k as f32).abs() < 1.5), "frame {k}: followed 10 px a frame: {last:?}");
        }
        assert!(last.is_some());
    }

    /// A quad of `track` that shows over `rect` in a picture of `size` (through [`view`]).
    fn quad_over(track: u64, rect: Rect, size: [u32; 2]) -> Quad {
        let v = view(size);
        let (eye, towards) = v.ray([rect.center().x, rect.center().y]);
        let d = 2.0;
        let c = orbiters_translate::geometry::add(eye, orbiters_translate::geometry::scale(towards, d));
        let per_px = v.mirror.spans[1] * d / size[1] as f32;
        let picture = Arc::new(Painted { width: rect.width() as u32, height: rect.height() as u32, rgba: vec![255; (rect.width() * rect.height() * 4.0) as usize], quad_width: rect.width() * per_px, quad_height: rect.height() * per_px });
        Quad { track, pose: facing(c, towards), width: picture.quad_width, height: picture.quad_height, picture }
    }

    /// A pose at `c` facing back along `towards` (the ray from the eye): as a line read there is placed.
    fn facing(c: [f32; 3], towards: [f32; 3]) -> orbiters_translate::geometry::M34 {
        let r = turn_between([0.0, 0.0, -1.0], towards);
        [[r[0][0], r[0][1], r[0][2], c[0]], [r[1][0], r[1][1], r[1][2], c[1]], [r[2][0], r[2][1], r[2][2], c[2]]]
    }

    /// Batch 1130 M round 12 (his second recording, frames 105 and 120): a look read a third of a second before it is placed: placed back where it read its
    /// line, a translation followed through a turn jumped back there. It stays where it shows until the follower says otherwise; and a line lost fades out
    /// (back in if found again), never a blink, while a menu takes all at once.
    #[test]
    fn a_followed_translation_stays_where_it_shows_and_fades_when_lost() {
        let size = [1280u32, 720];
        let client = Some(egui::vec2(1280.0, 720.0));
        let mut labels: Labels<Canvas> = Labels::default();
        let rect = Rect::from_min_size(pos2(400.0, 300.0), egui::vec2(200.0, 40.0));
        labels.place(&[quad_over(5, rect, size)], size, client);
        let read_at = labels.shown[0].read_at;
        // The follower has not found it yet: nothing shows.
        labels.animate(0.016, false, false, Some(&vec![]), Some(Pos2::ZERO));
        assert_eq!(labels.shown[0].alpha, 0.0, "not before it is found again");
        // Found 200 px to the left, in frames since.
        for _ in 0..12 {
            labels.animate(0.016, false, false, Some(&vec![(5, Some(read_at.translate(egui::vec2(-200.0, 0.0))))]), Some(Pos2::ZERO));
        }
        let shows = |l: &Labels<Canvas>| l.shown[0].window.at.map(|(x, y, _)| pos2(x as f32, y as f32));
        let before = shows(&labels).unwrap();
        assert!((before.x - (read_at.min.x - 200.0)).abs() < 1.5, "where it was found: {before:?}");
        // A look read before the turn places it again where its line was then: it stays where it shows.
        labels.place(&[quad_over(5, rect, size)], size, client);
        labels.animate(0.016, false, false, None, Some(Pos2::ZERO));
        assert!((shows(&labels).unwrap() - before).length() < 1.5, "no jump back to {read_at:?}");
        // Lost: it fades, not at once; found again, it comes back.
        let alpha = labels.shown[0].alpha;
        labels.animate(0.016, false, false, Some(&vec![(5, None)]), Some(Pos2::ZERO));
        assert!(labels.shown[0].alpha < alpha && labels.shown[0].alpha > 0.5, "fading: {}", labels.shown[0].alpha);
        labels.animate(0.016, false, false, Some(&vec![(5, Some(read_at.translate(egui::vec2(-200.0, 0.0))))]), Some(Pos2::ZERO));
        assert!(labels.shown[0].alpha > 0.85, "back");
        // Found again 300 px further (lost in a fast turn, read there): it fades in there, no leap across the screen.
        labels.animate(0.016, false, false, Some(&vec![(5, Some(read_at.translate(egui::vec2(-500.0, 0.0))))]), Some(Pos2::ZERO));
        assert!(labels.shown[0].alpha < 0.15, "anew: {}", labels.shown[0].alpha);
        assert!((shows(&labels).unwrap().x - (read_at.min.x - 500.0)).abs() < 1.5, "there");
        for _ in 0..12 {
            labels.animate(0.016, false, false, Some(&vec![(5, None)]), Some(Pos2::ZERO));
        }
        assert!(labels.shown.is_empty() || labels.shown[0].alpha == 0.0, "gone after the fade");
        // A menu: at once.
        labels.place(&[quad_over(6, rect, size)], size, client);
        let six = labels.shown.iter().find(|s| s.track == 6).unwrap().read_at;
        for _ in 0..12 {
            labels.animate(0.016, false, false, Some(&vec![(6, Some(six))]), Some(Pos2::ZERO));
        }
        labels.animate(0.016, true, false, None, Some(Pos2::ZERO));
        assert!(labels.shown.iter().all(|s| s.alpha == 0.0 && s.window.at.is_none()), "a menu takes them at once");
    }

    /// Batch 1130 M round 12: a line the follower holds is where the tracker looks for it when read again (else read again after a turn it was a new line,
    /// shown two looks later, while the old one stayed where its text had been).
    #[test]
    fn the_tracker_holds_a_followed_line_where_the_follower_found_it() {
        use orbiters_translate::track::{Colours, Track as Followed};
        let size = [1280u32, 720];
        let v = view(size);
        let quad = quad_over(9, Rect::from_min_size(pos2(400.0, 300.0), egui::vec2(200.0, 40.0)), size);
        let mut core = Core::new(None, Box::new(Echo), Reader { target: "en".into(), reads: vec![] });
        let placed = Placed { pose: quad.pose, width: quad.width, height: quad.height, measured: false, distance: 2.0 };
        core.tracker.tracks.push(Followed {
            id: 9,
            text: "Flight Tool".into(),
            key: "flight tool".into(),
            confidence: 0.9,
            placed,
            colours: Colours { background: [0; 3], text: [255; 3] },
            context: Vec::new(),
            first: 0.0,
            last_seen: 0.0,
            in_view: 0.0,
            moved_at: [0.0; 2],
            in_eye: [0.0; 3],
            sightings: 2,
            misses: 0,
        });
        let now = Rect::from_min_size(pos2(150.0, 340.0), egui::vec2(200.0, 40.0));
        // As a line of that size read there would be placed.
        let (eye, towards) = v.ray([now.center().x, now.center().y]);
        let there = Quad { pose: facing(orbiters_translate::geometry::add(eye, orbiters_translate::geometry::scale(towards, 2.0)), towards), ..quad.clone() };
        let was = screen_rect(&there, size).unwrap();
        held_where_followed(&mut core, &v, &[(9, now)]);
        let c = v.project(core.tracker.tracks[0].placed.centre()).unwrap();
        assert!((pos2(c[0], c[1]) - now.center()).length() < 1.0, "{c:?} for {:?}", now.center());
        let r = screen_rect(&Quad { pose: core.tracker.tracks[0].placed.pose, ..quad }, size).unwrap();
        // (Off the middle, a flat picture stretches it: its box is not centred on its middle, here as much for a line read there. Turned with the view it
        // keeps its own slant about its ray, which the shortest turn to a fresh one does not: a pixel or two.)
        assert!((r.center() - was.center()).length() < 3.0, "its translation where a line read there shows: {r:?} for {was:?}");
        assert!((r.width() / was.width() - 1.0).abs() < 0.03 && (r.height() / was.height() - 1.0).abs() < 0.03, "as a line read there: {r:?} for {was:?}");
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

    /// Batch 1130 M round 12: a recording of VRChat's window replayed through the desktop's translation, frame by frame on a clock of its own: the reading
    /// thread's pace and motion test ([`run`]), the text reader, the tracker, the follower ([`Follower`]) and the translations' places and fades ([`Labels`]),
    /// each translation drawn over its frame where its window would be. Not a test of the suite: run by hand on frames (JPEG or PNG, in name order):
    /// `ORBITERS_REPLAY_FRAMES=<folder> ORBITERS_REPLAY_OUT=<folder> [ORBITERS_REPLAY_FPS=30] [ORBITERS_REPLAY_COVERED=0-54,456-499]
    /// cargo test -p orbiters-desktop --bin orbiters-desktop replay_a_recording -- --ignored --nocapture`. The covered frames are those a menu is up in (the
    /// desktop's watcher assumed right). The translator marks each line ("FR text": a translation equal to its line is not drawn) instead of translating it: what is followed is what shows.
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
        let fps: f64 = std::env::var("ORBITERS_REPLAY_FPS").ok().and_then(|f| f.parse().ok()).unwrap_or(30.0);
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
        let mut told = String::new();
        let gaze = ([0.0; 3], [0.0, 0.0, -1.0]);
        let mut motion = Motion::default();
        let mut labels: Labels<Canvas> = Labels::default();
        let mut follower = Follower::default();
        // The reading thread's: the look published (its number and picture), one being read (ready at, its scene, number, picture), its scene waiting.
        let mut look: Option<Arc<LookRead>> = None;
        let mut reading: Option<(f64, orbiters_translate::core::Scene, Arc<LookRead>)> = None;
        let mut scene: Option<(orbiters_translate::core::Scene, [u32; 2], u64)> = None;
        let (mut looked, mut looks, mut cost, mut quiet) = (0u64, 0u32, Duration::from_millis(300), false);
        let (mut last_look, mut last_signature): (Option<f64>, Option<f64>) = (None, None);
        // The host's.
        let (mut placed_look, mut placed_size) = (0u64, [0u32; 2]);
        let mut targets: (u64, Vec<(u64, Rect)>) = (0, Vec::new());
        let mut followed: (u64, Vec<(u64, Option<Rect>)>, Option<f64>) = (0, Vec::new(), None);
        let mut log = String::from("frame\tcovered\tmoving\tlooks\tlabels (track x y alpha)\n");
        for (i, path) in paths.iter().enumerate() {
            let t = i as f64 / fps;
            let picture = image::open(path).unwrap().to_rgba8();
            let client = [picture.width(), picture.height()];
            let mut rgba = picture.into_raw();
            let gray = Gray::from_rgba(&rgba, client[0] * 4, client[0], client[1]);
            let up = covered.iter().any(|(a, b)| (*a..=*b).contains(&i));
            // The reading thread.
            if up {
                motion.reset();
                reading = None;
                scene = None;
            } else {
                if let Some(s) = core.poll(t, gaze).filter(|_| !motion.needs_look()) {
                    scene = Some((s, client, look.as_ref().map_or(0, |l| l.no)));
                }
                match reading.take() {
                    Some(r) if t < r.0 => reading = Some(r),
                    Some((_, s, l)) => {
                        scene = Some((s, client, l.no));
                        look = Some(l);
                    }
                    None => {
                        if last_signature.is_none_or(|at| t - at >= SIGNATURE_EVERY.as_secs_f64() - 1e-6) {
                            last_signature = Some(t);
                            motion.sample(Some(signature_of(&rgba, client)));
                        }
                        let pace = vr_translate::pace_for(cost, false, quiet).as_secs_f64();
                        let due = motion.needs_look() || last_look.is_none_or(|at| t - at >= pace);
                        if !motion.moving() && due {
                            let began = Instant::now();
                            motion.looked(motion.last_sample().or_else(|| Some(signature_of(&rgba, client))));
                            last_look = Some(t);
                            looks += 1;
                            let v = view(client);
                            let p = orbiters_translate::ocr::Rgba { width: client[0], height: client[1], pixels: &rgba };
                            let area = pct(client, AREA_PCT);
                            let zoom = (area[2] > ZOOM_FROM && looks % 2 == 0).then(|| {
                                let side = ZOOM_SIDE.min(area[2]).min(area[3]);
                                [client[0] / 2 - side / 2, client[1] / 2 - side / 2, side, side]
                            });
                            let l = Look { pair: orbiters_translate::place::Pair { pictures: [p, p], from: [[0, 0]; 2], views: [v, v] }, area, shown: &[], zoom };
                            let held: Vec<(u64, Rect)> = followed.1.iter().filter_map(|(id, at)| at.map(|r| (*id, r))).filter(|_| followed.2.is_some_and(|at| t - at < FOLLOW_FRESH.as_secs_f64())).collect();
                            let read = core.engine.as_mut().unwrap().read(&l);
                            cost = began.elapsed();
                            if let Err(e) = &read {
                                told.push_str(&format!("{i}: read failed: {e}\n"));
                            }
                            if let Ok((lines, timings)) = read {
                                held_where_followed(&mut core, &v, &held);
                                let before = core.tracker.tracks.iter().map(|t| t.id).max().unwrap_or(0);
                                let s = core.follow(t, &l, lines, timings, gaze);
                                quiet = !core.tracker.tracks.iter().any(|t| t.id > before);
                                looked += 1;
                                let read = core.tracker.tracks.iter().filter(|tr| tr.last_seen == t).map(|tr| tr.id).collect();
                                reading = Some((t + cost.as_secs_f64(), s, Arc::new(LookRead { no: looked, gray: gray.clone(), read })));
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
            // The host, then the follower on this frame (its own thread, on VRChat's frames).
            if up {
                labels.clear();
            }
            if let Some((s, size, no)) = scene.take().filter(|_| !up) {
                labels.place(&s.quads, size, Some(egui::vec2(client[0] as f32, client[1] as f32)));
                placed_look = no;
                placed_size = size;
            }
            let now_targets = labels.targets();
            if targets.0 != placed_look || targets.1 != now_targets {
                targets = (placed_look, now_targets);
            }
            match &look {
                Some(l) if !up && targets.0 == l.no && !targets.1.is_empty() && l.gray.w == client[0] && l.gray.h == client[1] => {
                    let found = follower.frame(l, &targets, client, t, &mut |_, r| Some(gray.cut(r)));
                    followed = (l.no, found, Some(t));
                }
                _ => follower.forget(),
            }
            let follows = client == placed_size && followed.0 == placed_look && followed.2.is_some_and(|at| t - at < FOLLOW_FRESH.as_secs_f64());
            labels.animate((1.0 / fps) as f32, up, motion.moving(), follows.then_some(&followed.1), Some(pos2(0.0, 0.0)));
            // Each translation over the frame.
            let lost = followed.1.iter().filter(|(_, at)| at.is_none()).count();
            told.push_str(&format!("{i}: {} labels placed, follower {} of {} lost, follows {follows}\n", labels.shown.len(), lost, followed.1.len()));
            log.push_str(&format!("{i}\t{up}\t{}\t{looks}\t", motion.moving()));
            for s in &labels.shown {
                let Some((x, y, a)) = s.window.at else { continue };
                log.push_str(&format!("{} {x} {y} {a} ", s.track));
                let [w, h] = s.window.px;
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
        eprintln!("{} frames replayed, {looks} looks", paths.len());
    }
}
