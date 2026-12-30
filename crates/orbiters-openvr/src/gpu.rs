//! Overlay pictures as D3D11 textures. `SetOverlayRaw` uploads a new texture on every call and the overlay
//! flickers when it is called every frame; textures made here do not. One small device on the headset's GPU, no swap
//! chain. Only the part of a picture that changed is uploaded.
//!
//! SteamVR is given each texture's shared handle and reads the texture itself: of a D3D11 texture its client makes copies in
//! this process, one set for each size, and keeps them until the process ends (batch 1233). It never says when it is done
//! reading, so a texture it was given is not written again: each picture of a panel is a texture of its own, copied on the GPU
//! from the panel's one texture that changes are uploaded into, and given once it is there ([`OverlayTextures::settle`]). One
//! that shows no more is not let go of at once: SteamVR opens a texture not when it is given but in the frame it makes next, and one
//! destroyed before that leaves a frame with nothing in it ([`Kept`]).

use crate::{Overlay, OverlayHandle};
use std::time::{Duration, Instant};
use std::collections::{HashMap, VecDeque};
use windows::core::Interface;
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D, D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_BOX, D3D11_CPU_ACCESS_WRITE,
    D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_WRITE_DISCARD, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_DYNAMIC,
    D3D11_QUERY_DESC, D3D11_QUERY_EVENT, D3D11_RESOURCE_MISC_SHARED, ID3D11Query,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIDevice3, IDXGIFactory1, IDXGIResource};

/// The name of DXGI adapter `adapter` (the first one when unknown), as Windows reports it ("NVIDIA GeForce RTX 4080").
pub fn adapter_name(adapter: Option<u32>) -> Option<String> {
    // SAFETY: plain DXGI factory and adapter queries.
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.ok()?;
    let desc = unsafe { factory.EnumAdapters1(adapter.unwrap_or(0)).ok()?.GetDesc1().ok()? };
    let end = desc.Description.iter().position(|&c| c == 0).unwrap_or(desc.Description.len());
    let name = String::from_utf16_lossy(&desc.Description[..end]).trim().to_string();
    (!name.is_empty()).then_some(name)
}

/// How long a panel that shows nothing yet waits for its picture: shown before it is there, it would show an older one.
const FIRST: Duration = Duration::from_millis(50);
/// At most as many pictures of a panel wait for the GPU: with one more, the newest of them is left out.
const WAITING: usize = 4;
/// A picture SteamVR did not take is given again this long after, and this many times.
const AGAIN: Duration = Duration::from_millis(250);
const TRIES: u32 = 8;

/// SteamVR may still open or read what it was given before for this many of its frames after it is given something else.
const FRAMES: u32 = 3;
/// The same where SteamVR's frames are not known, and at most while it makes none.
const NO_FRAMES: Duration = Duration::from_millis(250);
const AT_MOST: Duration = Duration::from_secs(1);
/// When the context is flushed after someone let go of textures of this device ([`OverlayTextures::released`]): Direct3D 11 destroys one at a
/// flush, and only once the card is done with it, so one flush at once leaves the last.
const AFTER_RELEASED: [Duration; 2] = [Duration::from_millis(100), Duration::from_secs(1)];

/// What showed until another took its place: not written again, only kept until SteamVR has made [`FRAMES`] more frames. A texture given and
/// destroyed at once never showed, one destroyed a frame later did 95 times of 100, and two or three frames later always (batch 1233, in the VR
/// sandbox): replaced within a frame of the next, it left a frame empty now and then.
pub struct Kept<T>(VecDeque<(Option<u32>, Instant, T)>);

impl<T> Default for Kept<T> {
    fn default() -> Self {
        Self(VecDeque::new())
    }
}

impl<T> Kept<T> {
    /// `what` shows no more, since SteamVR's frame `frame`.
    pub fn keep(&mut self, what: T, frame: Option<u32>, now: Instant) {
        self.0.push_back((frame, now, what));
    }

    /// Lets go of what SteamVR is done with; whether there was any (Direct3D 11 destroys it when its context is flushed next).
    pub fn let_go(&mut self, frame: impl FnOnce() -> Option<u32>, now: Instant) -> bool {
        if self.0.is_empty() {
            return false;
        }
        let (frame, before) = (frame(), self.0.len());
        self.0.retain(|(then, since, _)| {
            let (made, age) = (then.zip(frame).map(|(then, now)| now.wrapping_sub(then)), now.saturating_duration_since(*since));
            age < AT_MOST && made.map_or(age < NO_FRAMES, |made| made < FRAMES)
        });
        self.0.len() < before
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// One picture of a panel, on its way to SteamVR.
struct Picture {
    texture: ID3D11Texture2D,
    /// Its shared handle's value (the older kind: good for as long as the texture is, and closed by nobody).
    shared: usize,
    /// Answers once the GPU has written it.
    written: Option<ID3D11Query>,
}

/// An overlay's panel.
struct Slot {
    /// Its newest picture, which changes are uploaded into: SteamVR is given copies of it.
    own: ID3D11Texture2D,
    size: (u32, u32),
    /// `own` is not the newest picture (it is new, or a picture was drawn straight into a texture to show): the next upload is whole.
    stale: bool,
    /// What SteamVR shows, of whatever size.
    shown: Option<ID3D11Texture2D>,
    /// Pictures the GPU may still be writing, oldest first.
    coming: Vec<Picture>,
    refused: u32,
    again: Option<Instant>,
}

/// Why a picture could not be shown through a texture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PresentError {
    /// The device is gone (a driver reset or update, a GPU removed): a new one may work at once.
    DeviceLost(String),
    /// A texture could not be made, or SteamVR refused it: trying again soon is likely to fail the same way.
    Refused(String),
}

impl std::fmt::Display for PresentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PresentError::DeviceLost(e) | PresentError::Refused(e) => f.write_str(e),
        }
    }
}

pub struct OverlayTextures {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    slots: HashMap<OverlayHandle, Slot>,
    /// What showed on them before.
    kept: Kept<ID3D11Texture2D>,
    /// SteamVR took a texture and not its handle: it is given the textures, and copies them.
    copied: bool,
    /// Reusable dynamic upload texture (`MAP_WRITE_DISCARD` + `CopySubresourceRegion`) to avoid
    /// synchronous driver staging copies inside `UpdateSubresource` on large sheet uploads.
    upload: Option<(ID3D11Texture2D, u32, u32)>,
    /// The flushes to come, for textures others let go of.
    flushes: Vec<Instant>,
    /// How many of ours were let go of and wait for one: Direct3D 11 destroys one at a flush.
    owed: u32,
}

impl OverlayTextures {
    /// A device on DXGI adapter `adapter` (the headset's, from [`crate::Client::dxgi_adapter_index`]), or on the
    /// default one when that adapter is unknown.
    pub fn new(adapter: Option<u32>) -> Result<Self, String> {
        // The eye readers' device (batch 1230 idle): each D3D11 device of the process carries a driver thread that wakes
        // about 70 times a second for as long as it lives, and the readers' device lives for good once SteamVR handed it a
        // mirror. One device for both keeps the Quick Menu, and every moment after an eye was read, to one such thread.
        let (device, context) = crate::mirror::shared_device(adapter)?;
        Ok(Self { device, context, slots: HashMap::new(), kept: Kept::default(), copied: false, upload: None, flushes: Vec::new(), owed: 0 })
    }

    fn texture(&self, width: u32, height: u32, shared: bool) -> Result<ID3D11Texture2D, String> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_SHADER_RESOURCE | D3D11_BIND_RENDER_TARGET).0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: if shared { D3D11_RESOURCE_MISC_SHARED.0 as u32 } else { 0 },
        };
        let mut t = None;
        // SAFETY: valid description and out parameter.
        unsafe { self.device.CreateTexture2D(&desc, None, Some(&mut t)) }.map_err(|e| format!("CreateTexture2D: {e}"))?;
        t.ok_or_else(|| "no texture".into()) // i18n: not shown (a graphics call named in a log or an error detail)
    }

    /// The panel of `handle` at this size: what shows of it stays until a picture of this size is there.
    fn slot(&mut self, handle: OverlayHandle, width: u32, height: u32) -> Result<(), PresentError> {
        if self.slots.get(&handle).is_none_or(|s| s.size != (width, height)) {
            let own = self.texture(width, height, false).map_err(PresentError::Refused)?;
            let before = self.slots.remove(&handle);
            self.owed += u32::from(before.is_some());
            let shown = before.and_then(|s| s.shown);
            self.slots.insert(handle, Slot { own, size: (width, height), stale: true, shown, coming: Vec::new(), refused: 0, again: None });
        }
        Ok(())
    }

    /// A texture for one picture, written by `write`, and flushed to the GPU.
    fn picture(&self, width: u32, height: u32, write: impl FnOnce(&ID3D11Texture2D) -> Result<(), String>) -> Result<Picture, PresentError> {
        let texture = self.texture(width, height, true).map_err(PresentError::Refused)?;
        // SAFETY: plain queries of a live texture.
        let shared = unsafe { texture.cast::<IDXGIResource>().and_then(|r| r.GetSharedHandle()) }
            .map_err(|e| PresentError::Refused(format!("GetSharedHandle: {e}")))? // i18n: not shown (a graphics call named in a log or an error detail)
            .0 as usize;
        write(&texture).map_err(PresentError::Refused)?;
        let mut written = None;
        let desc = D3D11_QUERY_DESC { Query: D3D11_QUERY_EVENT, MiscFlags: 0 };
        // SAFETY: a valid description and out parameter, a query of this device; flushed, so that the GPU gets to it.
        unsafe {
            let _ = self.device.CreateQuery(&desc, Some(&mut written));
            if let Some(query) = &written {
                self.context.End(query);
            }
            self.context.Flush();
        }
        crate::calls::count(crate::calls::Call::Flush);
        Ok(Picture { texture, shared, written })
    }

    /// The GPU has written `picture`. A device that does not answer is one that is lost: not waited for.
    fn there(&self, picture: &Picture) -> bool {
        let Some(query) = &picture.written else { return true };
        let mut done = 0u32;
        // SAFETY: an event query's answer is a BOOL; one still under way leaves it as it is.
        unsafe { self.context.GetData(query, Some(std::ptr::from_mut(&mut done).cast()), 4, 0) }.is_err() || done != 0
    }

    /// `picture` goes to SteamVR: now if it is there or if `handle` does not show yet (it is waited for, [`FIRST`] at most), else at
    /// the next [`OverlayTextures::settle`].
    fn hand_over(&mut self, overlay: &Overlay, handle: OverlayHandle, picture: Picture) -> Result<(), PresentError> {
        let slot = self.slots.get(&handle).expect("made before its picture");
        if !(slot.shown.is_some() && overlay.is_visible(handle)) {
            let until = Instant::now() + FIRST;
            while !self.there(&picture) && Instant::now() < until {
                std::thread::sleep(Duration::from_micros(200));
            }
        }
        let slot = self.slots.get_mut(&handle).expect("made before its picture");
        slot.coming.truncate(WAITING - 1);
        slot.coming.push(picture);
        self.give(overlay, handle)
    }

    /// Gives SteamVR the newest picture of `handle` that is there; the ones before it are never shown.
    fn give(&mut self, overlay: &Overlay, handle: OverlayHandle) -> Result<(), PresentError> {
        let Some(i) = self.slots.get(&handle).and_then(|s| s.coming.iter().rposition(|p| self.there(p))) else { return Ok(()) };
        let slot = self.slots.get_mut(&handle).expect("found above");
        let picture = &slot.coming[i];
        let mut given = if self.copied { Err(0) } else { overlay.set_texture_shared(handle, picture.shared as *mut _) };
        if given.is_err() {
            given = overlay.set_texture_d3d11(handle, picture.texture.as_raw());
            self.copied |= given.is_ok();
        }
        if let Err(code) = given {
            slot.refused += 1;
            slot.again = Some(Instant::now() + AGAIN);
            if slot.refused >= TRIES {
                slot.coming.clear();
                (slot.refused, slot.again) = (0, None);
            }
            return Err(PresentError::Refused(format!("SetOverlayTexture: SteamVR overlay error {code}"))); // i18n: not shown (a graphics call named in a log or an error detail)
        }
        let before = std::mem::replace(&mut slot.shown, slot.coming.drain(..=i).next_back().map(|p| p.texture));
        (slot.refused, slot.again) = (0, None);
        if let Some(before) = before {
            self.kept.keep(before, overlay.frame(), Instant::now());
        }
        Ok(())
    }

    /// Gives SteamVR the pictures the GPU was still writing when they were presented, and lets go of what it is done with: once a turn.
    /// Whether a picture is still to come.
    pub fn settle(&mut self, overlay: &Overlay) -> bool {
        let now = Instant::now();
        let due: Vec<_> = self.slots.iter().filter(|(_, s)| !s.coming.is_empty() && s.again.is_none_or(|t| t <= now)).map(|(h, _)| *h).collect();
        for handle in due {
            // One refused is given again in a moment ([`AGAIN`]).
            let _ = self.give(overlay, handle);
        }
        let to_come = self.flushes.len();
        self.flushes.retain(|at| *at > now);
        let had = self.kept.len();
        if self.kept.let_go(|| overlay.frame(), now) {
            // (One more: the card may be at the last of them still.)
            self.owed = self.owed.max(1) + (had - self.kept.len()) as u32;
        }
        if self.owed > 0 || self.flushes.len() < to_come {
            self.owed = self.owed.saturating_sub(1);
            // SAFETY: a live context: what is let go of is destroyed at its next flush.
            unsafe { self.context.Flush() };
            crate::calls::count(crate::calls::Call::Flush);
        }
        self.slots.values().any(|s| !s.coming.is_empty())
    }

    fn upload_texture(&mut self, min_w: u32, min_h: u32) -> Option<ID3D11Texture2D> {
        if let Some((tex, w, h)) = &self.upload {
            if *w >= min_w && *h >= min_h {
                return Some(tex.clone());
            }
        }
        let (cur_w, cur_h) = self.upload.as_ref().map_or((0, 0), |(_, w, h)| (*w, *h));
        let w = cur_w.max(min_w);
        let h = cur_h.max(min_h);
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DYNAMIC,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
            MiscFlags: 0,
        };
        let mut t = None;
        // SAFETY: valid description and out parameter.
        unsafe { self.device.CreateTexture2D(&desc, None, Some(&mut t)) }.ok()?;
        let tex = t?;
        self.upload = Some((tex.clone(), w, h));
        Some(tex)
    }

    /// Shows RGBA pixels (top row first, gamma-encoded) on overlay `handle`.
    pub fn present(&mut self, overlay: &Overlay, handle: OverlayHandle, rgba: &[u8], width: u32, height: u32) -> Result<(), PresentError> {
        self.present_part(overlay, handle, rgba, width, height, [0, 0, width, height])
    }

    /// Shows RGBA pixels on overlay `handle` where only `changed` (x0, y0, x1, y1) differs from the last picture
    /// shown there: only that part is uploaded.
    pub fn present_part(
        &mut self,
        overlay: &Overlay,
        handle: OverlayHandle,
        rgba: &[u8],
        width: u32,
        height: u32,
        changed: [u32; 4],
    ) -> Result<(), PresentError> {
        assert_eq!(rgba.len(), (width * height * 4) as usize);
        // SAFETY: a plain query of the device.
        if let Err(e) = unsafe { self.device.GetDeviceRemovedReason() } {
            return Err(PresentError::DeviceLost(format!("the overlay's graphics device was lost: {e}"))); // i18n: not shown (the overlay writes it to its log and falls back on raw pixels)
        }
        let picture = self.write(handle, rgba, width, height, changed)?;
        self.hand_over(overlay, handle, picture)
    }

    /// Writes what `changed` of the picture into a texture to show on `handle`, and gives that texture: all of
    /// [`OverlayTextures::present_part`] but telling SteamVR, so that what handing a picture over costs this process can be timed
    /// with no SteamVR.
    pub fn write_part(&mut self, handle: OverlayHandle, rgba: &[u8], width: u32, height: u32, changed: [u32; 4]) -> Result<ID3D11Texture2D, PresentError> {
        Ok(self.write(handle, rgba, width, height, changed)?.texture)
    }

    fn write(&mut self, handle: OverlayHandle, rgba: &[u8], width: u32, height: u32, changed: [u32; 4]) -> Result<Picture, PresentError> {
        let _upload = orbiters_core::frame_progress::doing(orbiters_core::frame_progress::Work::Upload);
        assert_eq!(rgba.len(), (width * height * 4) as usize);
        self.slot(handle, width, height)?;
        let changed = [changed[0].min(width), changed[1].min(height), changed[2].min(width), changed[3].min(height)];
        let slot = self.slots.get_mut(&handle).expect("made above");
        let own = slot.own.clone();
        let [x0, y0, x1, y1] = if std::mem::take(&mut slot.stale) { [0, 0, width, height] } else { changed };
        if x0 < x1 && y0 < y1 {
            let bw = x1 - x0;
            let bh = y1 - y0;
            let mut uploaded = false;
            if u64::from(bw) * u64::from(bh) >= 64 * 64 {
                if let Some(staging) = self.upload_texture(bw, bh) {
                    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                    // SAFETY: `staging` is a live `D3D11_USAGE_DYNAMIC` texture of at least `bw x bh` texels;
                    // every copied byte lies strictly within `rgba` and the mapped subresource.
                    if unsafe { self.context.Map(&staging, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped)) }.is_ok() {
                        let dst_pitch = mapped.RowPitch as usize;
                        let src_pitch = width as usize * 4;
                        let row_bytes = bw as usize * 4;
                        let dst_base = mapped.pData as *mut u8;
                        if x0 == 0 && x1 == width && dst_pitch == src_pitch {
                            let first = y0 as usize * src_pitch;
                            unsafe {
                                std::ptr::copy_nonoverlapping(rgba.as_ptr().add(first), dst_base, bh as usize * src_pitch);
                            }
                        } else {
                            for row in 0..bh as usize {
                                let src_off = (y0 as usize + row) * src_pitch + x0 as usize * 4;
                                unsafe {
                                    std::ptr::copy_nonoverlapping(rgba.as_ptr().add(src_off), dst_base.add(row * dst_pitch), row_bytes);
                                }
                            }
                        }
                        unsafe {
                            self.context.Unmap(&staging, 0);
                            let src_box = D3D11_BOX { left: 0, top: 0, front: 0, right: bw, bottom: bh, back: 1 };
                            self.context.CopySubresourceRegion(&own, 0, x0, y0, 0, &staging, 0, Some(&src_box));
                        }
                        uploaded = true;
                    }
                }
            }
            if !uploaded {
                let full = x0 == 0 && y0 == 0 && x1 == width && y1 == height;
                let part = D3D11_BOX { left: x0, top: y0, front: 0, right: x1, bottom: y1, back: 1 };
                let first = (y0 as usize * width as usize + x0 as usize) * 4;
                // SAFETY: the box lies inside the texture, and the buffer from its first pixel holds its rows at a
                // pitch of `width` pixels.
                unsafe {
                    self.context.UpdateSubresource(
                        &own,
                        0,
                        (!full).then_some(std::ptr::from_ref(&part)),
                        rgba[first..].as_ptr().cast(),
                        width * 4,
                        0,
                    );
                }
            }
            crate::calls::count(crate::calls::Call::Upload);
        }
        self.picture(width, height, |texture| {
            // SAFETY: two textures of this device, of one size and format.
            unsafe { self.context.CopyResource(texture, &own) };
            Ok(())
        })
    }

    /// Renders directly into a texture to show on `handle` and gives that texture, without any CPU pixel upload: all of
    /// [`OverlayTextures::present_rendered`] but telling SteamVR.
    pub fn render_target(
        &mut self,
        handle: OverlayHandle,
        width: u32,
        height: u32,
        render: impl FnOnce(&ID3D11Device, &ID3D11DeviceContext, &ID3D11Texture2D) -> Result<(), String>,
    ) -> Result<ID3D11Texture2D, PresentError> {
        Ok(self.rendered(handle, width, height, render)?.texture)
    }

    fn rendered(
        &mut self,
        handle: OverlayHandle,
        width: u32,
        height: u32,
        render: impl FnOnce(&ID3D11Device, &ID3D11DeviceContext, &ID3D11Texture2D) -> Result<(), String>,
    ) -> Result<Picture, PresentError> {
        self.slot(handle, width, height)?;
        // CPU pixels written later on this overlay know nothing of this picture: whole ones then.
        self.slots.get_mut(&handle).expect("made above").stale = true;
        let picture = self.picture(width, height, |texture| render(&self.device, &self.context, texture))?;
        crate::calls::count(crate::calls::Call::Render);
        Ok(picture)
    }

    /// Renders directly into a texture to show on `handle` and hands it to SteamVR.
    pub fn present_rendered(
        &mut self,
        overlay: &Overlay,
        handle: OverlayHandle,
        width: u32,
        height: u32,
        render: impl FnOnce(&ID3D11Device, &ID3D11DeviceContext, &ID3D11Texture2D) -> Result<(), String>,
    ) -> Result<(), PresentError> {
        // SAFETY: a plain query of the device.
        if let Err(e) = unsafe { self.device.GetDeviceRemovedReason() } {
            return Err(PresentError::DeviceLost(format!("the overlay's graphics device was lost: {e}"))); // i18n: not shown (the overlay writes it to its log and falls back on raw pixels)
        }
        let picture = self.rendered(handle, width, height, render)?;
        self.hand_over(overlay, handle, picture)
    }

    /// Renders the next picture of `handle` and waits for nothing: it is given at a [`OverlayTextures::settle`], also to an overlay that
    /// does not show yet ([`OverlayTextures::shown`] says when it has one).
    pub fn render_ahead(
        &mut self,
        handle: OverlayHandle,
        width: u32,
        height: u32,
        render: impl FnOnce(&ID3D11Texture2D) -> Result<(), String>,
    ) -> Result<(), PresentError> {
        // SAFETY: a plain query of the device.
        if let Err(e) = unsafe { self.device.GetDeviceRemovedReason() } {
            return Err(PresentError::DeviceLost(format!("the overlay's graphics device was lost: {e}"))); // i18n: not shown (the overlay writes it to its log and falls back on raw pixels)
        }
        let picture = self.rendered(handle, width, height, |_, _, texture| render(texture))?;
        let slot = self.slots.get_mut(&handle).expect("made before its picture");
        slot.coming.truncate(WAITING - 1);
        slot.coming.push(picture);
        Ok(())
    }

    /// What `handle` shows, as SteamVR was given it (never written again), and whether a newer picture is on its way.
    pub fn shown(&self, handle: OverlayHandle) -> (Option<&ID3D11Texture2D>, bool) {
        self.slots.get(&handle).map_or((None, false), |s| (s.shown.as_ref(), !s.coming.is_empty()))
    }

    /// SteamVR takes textures by their handles and makes no copies of them: of each size it copied, it keeps some until the process ends.
    pub fn uncopied(&self) -> bool {
        !self.copied
    }

    /// Forgets the textures of an overlay that was destroyed: what it showed goes at a [`OverlayTextures::settle`] soon after, since the
    /// frame SteamVR is making may still have it.
    pub fn forget(&mut self, handle: OverlayHandle) {
        if let Some(shown) = self.slots.remove(&handle).and_then(|s| s.shown) {
            self.kept.keep(shown, None, Instant::now());
        }
    }

    /// Textures of this device were let go of elsewhere (a capture that ended, the screen it filled): they go at the flushes of the next second,
    /// not at whatever flushes next, which with nothing else to draw is nothing (batch 1237: 52 MB stayed after the computer's screen was closed).
    pub fn released(&mut self) {
        let now = Instant::now();
        self.flushes = AFTER_RELEASED.map(|after| now + after).to_vec();
    }

    /// Clears D3D11 pipeline bindings, flushes queued work, and asks DXGI to trim driver-internal VRAM allocations. `busy`: another device of this
    /// process draws every frame. The driver is not asked then: it held everybody up for 9.7 s (the avatar worn, 2026-12-30).
    pub fn trim(&mut self, busy: bool) {
        self.upload = None;
        // SAFETY: safe state clear, flush, and optional IDXGIDevice3::Trim on a valid D3D11 device.
        unsafe {
            self.context.ClearState();
            self.context.Flush();
            if !busy {
                if let Ok(dxgi) = self.device.cast::<IDXGIDevice3>() {
                    dxgi.Trim();
                }
            }
        }
    }

    /// The D3D11 device this presenter uploads on (for benchmark GPU timing queries).
    pub fn device(&self) -> &ID3D11Device {
        &self.device
    }

    /// The D3D11 immediate context this presenter uploads on (for benchmark GPU timing queries).
    pub fn context(&self) -> &ID3D11DeviceContext {
        &self.context
    }
}

#[cfg(test)]
mod tests {
    use super::{Kept, OverlayTextures, WAITING};
    use crate::{Client, OverlayHandle};
    use std::time::{Duration, Instant};
    use windows::core::Interface;
    use windows::Win32::Graphics::Direct3D11::{ID3D11Texture2D, D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING};

    /// The red of each pixel of `texture`.
    fn reds(t: &OverlayTextures, texture: &ID3D11Texture2D) -> Vec<u8> {
        // SAFETY: a staging copy of a texture of this device, mapped for reading.
        unsafe {
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            texture.GetDesc(&mut desc);
            (desc.Usage, desc.BindFlags, desc.CPUAccessFlags, desc.MiscFlags) = (D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ.0 as u32, 0);
            let mut staging = None;
            t.device.CreateTexture2D(&desc, None, Some(&mut staging)).unwrap();
            let staging = staging.unwrap();
            t.context.CopyResource(&staging, texture);
            let mut mapped = Default::default();
            t.context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped)).unwrap();
            let out = (0..desc.Height as usize)
                .flat_map(|y| {
                    let row = std::slice::from_raw_parts((mapped.pData as *const u8).add(y * mapped.RowPitch as usize), desc.Width as usize * 4);
                    row.chunks(4).map(|p| p[0]).collect::<Vec<_>>()
                })
                .collect();
            t.context.Unmap(&staging, 0);
            out
        }
    }

    fn settled(t: &mut OverlayTextures, overlay: &crate::Overlay) {
        let until = Instant::now() + Duration::from_secs(20);
        while t.settle(overlay) {
            assert!(Instant::now() < until, "the last picture was given");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Batch 1233: SteamVR reads a panel's textures itself and says nothing of when it is done, so each picture is another texture, whole
    /// whatever part of it changed, and what was given is never written again. On this computer's GPU (skipped without one).
    #[test]
    fn every_picture_of_a_panel_is_a_texture_of_its_own() {
        let Ok(mut t) = OverlayTextures::new(None) else {
            eprintln!("no GPU: skipped");
            return;
        };
        let (w, h, panel): (u32, u32, OverlayHandle) = (100, 80, 1);
        let mut pixels = vec![1u8; (w * h * 4) as usize];
        let mut given = Vec::new();
        // The first one whole, whatever is said to have changed; then a small part, a large one, nothing, and a drawn one between.
        for (n, part) in [(1u8, [0, 0, 0, 0]), (2, [10, 10, 20, 20]), (3, [0, 5, 100, 75]), (4, [0, 0, 0, 0]), (5, [0, 0, 0, 0]), (6, [1, 1, 3, 3])] {
            if n == 5 {
                let drawn = t.render_target(panel, w, h, |_, _, _| Ok(())).unwrap();
                assert!(given.iter().all(|(g, _): &(ID3D11Texture2D, _)| g.as_raw() != drawn.as_raw()));
                continue;
            }
            for y in part[1]..part[3] {
                for x in part[0]..part[2] {
                    pixels[((y * w + x) * 4) as usize] = n;
                }
            }
            let texture = t.write_part(panel, &pixels, w, h, part).unwrap();
            given.push((texture, pixels.chunks(4).map(|p| p[0]).collect::<Vec<_>>()));
            for (i, (texture, reds_then)) in given.iter().enumerate() {
                assert!(reds(&t, texture) == *reds_then, "picture {i} after picture {n}");
            }
        }
        for (i, a) in given.iter().enumerate() {
            assert!(given[..i].iter().all(|b| a.0.as_raw() != b.0.as_raw()));
        }
    }

    /// Through the stand-in runtime, on this computer's GPU (skipped without one).
    #[test]
    fn a_picture_is_given_once_it_is_there_and_the_ones_before_go() {
        let Ok(mut t) = OverlayTextures::new(None) else {
            eprintln!("no GPU: skipped");
            return;
        };
        let client = Client::connect_stand_in().unwrap();
        let overlay = client.overlay().unwrap();
        let panel = overlay.create("cc.orbiters.test.gpu", "test").unwrap();
        t.present(&overlay, panel, &[7; 64 * 64 * 4], 64, 64).unwrap();
        assert!(t.slots[&panel].shown.is_some() && t.slots[&panel].coming.is_empty(), "one that does not show yet has its picture at once");
        let _ = overlay.show(panel);
        for n in 0..20u8 {
            t.present(&overlay, panel, &[n; 64 * 64 * 4], 64, 64).unwrap();
            assert!(t.slots[&panel].shown.is_some() && t.slots[&panel].coming.len() <= WAITING);
        }
        settled(&mut t, &overlay);
        assert_eq!(reds(&t, t.slots[&panel].shown.as_ref().unwrap())[0], 19, "the newest");
        // Another size: what shows stays until one of this size is there.
        t.present(&overlay, panel, &[9; 32 * 32 * 4], 32, 32).unwrap();
        assert!(t.slots[&panel].shown.is_some());
        settled(&mut t, &overlay);
        assert_eq!(reds(&t, t.slots[&panel].shown.as_ref().unwrap()), [9; 32 * 32]);
        t.forget(panel);
        assert!(t.slots.is_empty() && !t.kept.is_empty(), "kept a moment");
        let until = Instant::now() + Duration::from_secs(20);
        while !t.kept.is_empty() {
            assert!(Instant::now() < until, "and let go of");
            t.settle(&overlay);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Batch 1233: SteamVR opens a texture in the frame it makes next, so the one before is kept until three more frames are made, whatever
    /// the time they take, and for no longer than a second.
    #[test]
    fn what_shows_no_more_is_kept_for_three_frames() {
        let (start, ms) = (Instant::now(), |n| Duration::from_millis(n));
        let mut kept = Kept::default();
        kept.keep('a', Some(u32::MAX - 1), start);
        kept.keep('b', Some(0), start + ms(20));
        for (frame, at, left) in [(0, 600, 2), (1, 601, 1), (2, 602, 1), (3, 603, 0)] {
            kept.let_go(|| Some(frame), start + ms(at));
            assert_eq!(kept.len(), left, "at frame {frame}");
        }
        // SteamVR's frames stand still, or are not known.
        for (frame, last) in [(Some(7), 999), (None, 249)] {
            kept.keep('c', frame, start);
            assert!(!kept.let_go(|| frame, start + ms(last)));
            assert!(kept.let_go(|| frame, start + ms(last + 1)) && kept.is_empty());
        }
        assert!(!kept.let_go(|| panic!("asked of SteamVR only while something is kept"), start));
    }
}
