//! Moving pictures on an overlay: a computer's screen in the headset (batch 1237). Each new picture is copied once, on the graphics card,
//! into one of a few shared textures, and SteamVR reads that texture itself: nothing goes through the processor.
//!
//! [`crate::gpu::OverlayTextures`] makes a texture for each picture, which suits a panel that changes now and then; a video at 60 pictures a
//! second would make and destroy gigabytes a second. Here the textures go round instead. SteamVR never says when it is done reading one, so
//! one is written again only once SteamVR has made [`FRAMES`] frames since another took its place, the time after which `gpu` destroys one.

use crate::{calls, Overlay, OverlayHandle};
use orbiters_core::app_log::Fault;
use std::time::{Duration, Instant};
use windows::core::Interface;
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Device, ID3D11DeviceContext, ID3D11Query, ID3D11Texture2D, D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_BOX, D3D11_QUERY_DESC, D3D11_QUERY_EVENT,
    D3D11_RESOURCE_MISC_SHARED, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::IDXGIResource;

/// Frames of SteamVR's between a texture's last showing and its next writing, and the time that stands for them where they are not known.
const FRAMES: u32 = 3;
const NO_FRAMES: Duration = Duration::from_millis(250);
/// Textures at most: one shown, one coming, and those SteamVR may still read (a picture each frame: three).
pub const MOST: usize = 6;

/// What one texture of the ring is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    Free,
    /// Written, on its way: the number of its picture.
    Coming(u64),
    Shown,
    /// Shown no more since that frame of SteamVR's.
    Resting(Option<u32>, Instant),
}

impl Use {
    /// It may be written, SteamVR being at `frame`.
    pub fn free(self, frame: Option<u32>, now: Instant) -> bool {
        match self {
            Use::Free => true,
            Use::Coming(_) | Use::Shown => false,
            Use::Resting(then, since) => match then.zip(frame) {
                Some((then, at)) => at.wrapping_sub(then) >= FRAMES,
                None => now.saturating_duration_since(since) >= NO_FRAMES,
            },
        }
    }
}

struct Turn {
    texture: ID3D11Texture2D,
    /// Its shared handle's value (the older kind: good for as long as the texture is, and closed by nobody).
    shared: usize,
    written: Option<ID3D11Query>,
    used: Use,
}

/// What a graphics call said, for the log: the call and its number (an error's own text is not kept there).
fn refused(what: &'static str) -> impl FnOnce(windows::core::Error) -> Fault {
    move |e| Fault { what, code: Some(i64::from(e.code().0 as u32)) }
}

pub struct Stream {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    size: (u32, u32),
    ring: Vec<Turn>,
    /// Those of the size before, until SteamVR shows one of this size.
    before: Vec<Turn>,
    pictures: u64,
    shown: bool,
}

impl Stream {
    pub fn new(device: ID3D11Device, context: ID3D11DeviceContext) -> Self {
        Self { device, context, size: (0, 0), ring: Vec::new(), before: Vec::new(), pictures: 0, shown: false }
    }

    /// The picture SteamVR shows. Nothing writes to it while it is the last one ([`Stream::put`] no more called).
    pub fn last(&self) -> Option<&ID3D11Texture2D> {
        self.ring.iter().chain(&self.before).find(|t| t.used == Use::Shown).map(|t| &t.texture)
    }

    /// Its textures are `device`'s.
    pub fn on(&self, device: &ID3D11Device) -> bool {
        self.device == *device
    }

    /// The overlay has a picture: it may be shown.
    pub fn shown(&self) -> bool {
        self.shown
    }

    /// The size of its pictures.
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// There is a texture for another picture. Asked before one is taken from the capture: one taken and left out may be the last for a
    /// while (the screen is still after it), and what shows would stay behind.
    pub fn room(&self, overlay: &Overlay, now: Instant) -> bool {
        self.ring.len() < MOST || {
            let frame = overlay.frame();
            self.ring.iter().any(|t| t.used.free(frame, now))
        }
    }

    /// A copy of the top left `width` by `height` of `picture` (B8G8R8A8, of this stream's device) is on its way to SteamVR: given at a
    /// [`Stream::settle`], once the graphics card has made it.
    pub fn put(&mut self, overlay: &Overlay, picture: &ID3D11Texture2D, width: u32, height: u32, now: Instant) -> Result<bool, Fault> {
        if self.size != (width, height) {
            // Shown or not, what is of another size leaves the ring; what shows stays alive until something takes its place.
            self.before.append(&mut self.ring);
            self.size = (width, height);
        }
        let frame = overlay.frame();
        let at = match self.ring.iter().position(|t| t.used.free(frame, now)) {
            Some(at) => at,
            None if self.ring.len() < MOST => {
                let made = self.make(width, height)?;
                self.ring.push(made);
                self.ring.len() - 1
            }
            None => return Ok(false),
        };
        self.pictures += 1;
        let turn = &mut self.ring[at];
        let part = D3D11_BOX { left: 0, top: 0, front: 0, right: width, bottom: height, back: 1 };
        // SAFETY: two textures of this device and one format, the box inside both (the capture's size is the caller's to check); the query is
        // this device's; flushed, so that the card gets to it.
        unsafe {
            self.context.CopySubresourceRegion(&turn.texture, 0, 0, 0, 0, picture, 0, Some(&part));
            if let Some(query) = &turn.written {
                self.context.End(query);
            }
            self.context.Flush();
        }
        calls::count(calls::Call::Flush);
        turn.used = Use::Coming(self.pictures);
        Ok(true)
    }

    fn make(&self, width: u32, height: u32) -> Result<Turn, Fault> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_SHADER_RESOURCE | D3D11_BIND_RENDER_TARGET).0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: D3D11_RESOURCE_MISC_SHARED.0 as u32,
        };
        let (mut texture, mut written) = (None, None);
        // SAFETY: valid descriptions and out parameters; the handle is asked of a live texture.
        unsafe {
            self.device.CreateTexture2D(&desc, None, Some(&mut texture)).map_err(refused("CreateTexture2D"))?;
            let texture: ID3D11Texture2D = texture.ok_or(Fault { what: "no texture", code: None })?; // i18n: not shown (a graphics call named in a log)
            let shared = texture.cast::<IDXGIResource>().and_then(|r| r.GetSharedHandle()).map_err(refused("GetSharedHandle"))?.0 as usize;
            let _ = self.device.CreateQuery(&D3D11_QUERY_DESC { Query: D3D11_QUERY_EVENT, MiscFlags: 0 }, Some(&mut written));
            Ok(Turn { texture, shared, written, used: Use::Free })
        }
    }

    /// The card has made `turn`'s copy. A device that does not answer is lost: not waited for.
    fn there(&self, turn: &Turn) -> bool {
        let Some(query) = &turn.written else { return true };
        let mut done = 0u32;
        // SAFETY: an event query's answer is a BOOL; one still under way leaves it as it is.
        unsafe { self.context.GetData(query, Some(std::ptr::from_mut(&mut done).cast()), 4, 0) }.is_err() || done != 0
    }

    /// Gives SteamVR the newest picture that is there, once a turn. `Ok(true)` when it took one.
    pub fn settle(&mut self, overlay: &Overlay, handle: OverlayHandle, now: Instant) -> Result<bool, Fault> {
        // SAFETY: a plain query of the device.
        if let Err(e) = unsafe { self.device.GetDeviceRemovedReason() } {
            return Err(refused("the graphics device was lost")(e)); // i18n: not shown (a log's words)
        }
        let coming = |t: &Turn| if let Use::Coming(n) = t.used { Some(n) } else { None };
        let newest = self.ring.iter().enumerate().filter_map(|(i, t)| Some((coming(t)?, i))).filter(|(_, i)| self.there(&self.ring[*i])).max();
        let Some((number, at)) = newest else { return Ok(false) };
        overlay.set_texture_shared(handle, self.ring[at].shared as *mut _).map_err(|code| Fault { what: "SetOverlayTexture: SteamVR overlay error", code: Some(i64::from(code)) })?; // i18n: not shown (a log's words)
        let frame = overlay.frame();
        for (i, turn) in self.ring.iter_mut().enumerate() {
            match turn.used {
                Use::Shown => turn.used = Use::Resting(frame, now),
                // An older one never showed.
                Use::Coming(n) if i != at && n < number => turn.used = Use::Free,
                _ => {}
            }
        }
        self.ring[at].used = Use::Shown;
        self.shown = true;
        // Those of the size before are done with as any other: a few frames after they showed.
        for turn in &mut self.before {
            if turn.used == Use::Shown {
                turn.used = Use::Resting(frame, now);
            }
        }
        Ok(true)
    }

    /// Lets go of the textures of a size before that SteamVR is done with, and, `rest`ing (no picture for a while), of all but what shows.
    pub fn trim(&mut self, overlay: &Overlay, rest: bool, now: Instant) {
        if self.before.is_empty() && !(rest && self.ring.len() > 1) {
            return;
        }
        let frame = overlay.frame();
        let had = self.before.len() + self.ring.len();
        // What shows of the size before (nothing of this size yet) is not free: it stays.
        self.before.retain(|t| !(t.used.free(frame, now) || matches!(t.used, Use::Coming(_))));
        if rest {
            self.ring.retain(|t| !t.used.free(frame, now));
        }
        if self.before.len() + self.ring.len() < had {
            // SAFETY: a live context: what was let go of is destroyed at its next flush.
            unsafe { self.context.Flush() };
            calls::count(calls::Call::Flush);
        }
    }

    /// Textures held now.
    pub fn held(&self) -> usize {
        self.ring.len() + self.before.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_texture_is_written_again_only_once_steamvr_is_done_with_it() {
        let now = Instant::now();
        assert!(Use::Free.free(Some(7), now));
        assert!(!Use::Shown.free(Some(900), now) && !Use::Coming(1).free(Some(900), now));
        let rests = Use::Resting(Some(10), now);
        assert!(!rests.free(Some(12), now + Duration::from_secs(5)), "by SteamVR's frames where they are known, whatever the time");
        assert!(rests.free(Some(13), now));
        assert!(Use::Resting(Some(u32::MAX), now).free(Some(2), now), "past the count's end");
        assert!(!rests.free(None, now + Duration::from_millis(200)) && rests.free(None, now + Duration::from_millis(250)));
    }
}
