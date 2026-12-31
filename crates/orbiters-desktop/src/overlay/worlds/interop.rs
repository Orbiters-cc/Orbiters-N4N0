//! The cube's pictures go from the render device (wgpu on D3D12) to SteamVR without leaving the GPU: each face drawn is a texture of its
//! own ([`RenderSide::fresh`]), of Direct3D 11's older kind of sharing, which the render device opens and draws into and whose shared handle
//! SteamVR is given once it is drawn ([`OverlaySide::show`]). SteamVR reads that texture itself: given a D3D11 texture instead, its client
//! makes three copies of each face in this process and never lets go of them, whatever is destroyed or flushed (some 150 MB after one 3D
//! picture, batch 1233).
//!
//! SteamVR says nothing of when it is done reading (it takes no keyed mutex, and signals no fence), and a texture drawn into again after some
//! frames was seen half made on a loaded GPU. So none ever is: the next picture of a face is another texture, and one that shows no more is
//! only kept for SteamVR's next few frames, since it opens a texture not when it is given but in the frame it makes next
//! ([`orbiters_openvr::gpu::Kept`]).
//!
//! Where the older kind cannot be drawn into, the texture is a shared D3D12 one that the D3D11 device opens; SteamVR then copies it.

use anyhow::{anyhow, Context as _};
use orbiters_core::locks::*;
use orbiters_i18n::tr;
use orbiters_openvr::{gpu::Kept, Overlay, OverlayHandle};
use std::cell::Cell;
use std::collections::HashMap;
use std::time::Instant;
use eframe::wgpu;
use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HMODULE, LUID};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11Device1, ID3D11Device5, ID3D11DeviceContext, ID3D11DeviceContext4, ID3D11Texture2D, D3D11_BIND_RENDER_TARGET,
    D3D11_BIND_SHADER_RESOURCE, D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_FLAG, D3D11_MAP_READ, D3D11_RESOURCE_MISC_SHARED, D3D11_SDK_VERSION,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Direct3D12::{
    ID3D12Device, ID3D12Resource, D3D12_CPU_PAGE_PROPERTY_UNKNOWN, D3D12_HEAP_FLAG_SHARED, D3D12_HEAP_PROPERTIES, D3D12_HEAP_TYPE_DEFAULT,
    D3D12_MEMORY_POOL_UNKNOWN, D3D12_RESOURCE_DESC, D3D12_RESOURCE_DIMENSION_TEXTURE2D, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
    D3D12_RESOURCE_FLAG_ALLOW_SIMULTANEOUS_ACCESS, D3D12_RESOURCE_STATE_COMMON, D3D12_TEXTURE_LAYOUT_UNKNOWN,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter, IDXGIFactory4, IDXGIResource};

/// `GENERIC_ALL`: what a shared handle lets its opener do.
const SHARED_ACCESS: u32 = 0x1000_0000;

/// One picture of a face, drawn: what SteamVR shows, for as long as it is kept.
pub struct Face {
    texture: ID3D11Texture2D,
    /// Its handle's value, which SteamVR reads by (good for as long as the texture is, and closed by nobody).
    shared: Option<usize>,
    /// Its width per eye.
    pub width: u32,
}

#[cfg(test)]
impl Face {
    pub(in crate::overlay) fn handle(&self) -> Option<usize> {
        self.shared
    }
}

/// Windows' refusal of `call`: `shown` as before, the call and its code to the log.
fn refused(call: &'static str, e: &windows::core::Error, shown: String) -> anyhow::Error {
    orbiters_core::app_log::fault(call, Some(e.code().0.into()), shown)
}

/// The render thread's side: where the faces' textures are made.
pub struct RenderSide {
    d3d12: ID3D12Device,
    d3d11: ID3D11Device5,
    /// The older kind of sharing works here.
    plain: Cell<bool>,
    /// Let go of last: with the last of wgpu's goes its instance, which unloads d3d12.dll, and the device above lives in that library (the avatar
    /// worn had its own wgpu device go before this, and the overlay ended in an access violation, 2026-12-29).
    _wgpu: wgpu::Device,
}

impl RenderSide {
    pub fn new(device: &wgpu::Device) -> anyhow::Result<Self> {
        // SAFETY: the D3D12 device behind a DX12 wgpu device; only used to make and open shared resources.
        let d3d12 = unsafe { device.as_hal::<wgpu::hal::api::Dx12>().map(|d| d.raw_device().clone()).with_context(|| tr("the 3D worlds device is not a D3D12 one")) }?;
        // SAFETY: a plain query of a live device.
        let luid = unsafe { d3d12.GetAdapterLuid() };
        let (d3d11, _) = shared_device(((luid.HighPart as u32 as u64) << 32) | luid.LowPart as u64)?;
        Ok(Self { d3d12, d3d11, plain: Cell::new(true), _wgpu: device.clone() })
    }

    /// A texture for one picture of one face (twice `width` across, `width` high): to draw into on `device`, and to show once that is done.
    pub fn fresh(&self, device: &wgpu::Device, width: u32) -> anyhow::Result<(wgpu::Texture, Face)> {
        self.fresh_of(device, [2 * width, width])
    }

    /// The same for a picture this large, both eyes' beside one another.
    pub fn fresh_of(&self, device: &wgpu::Device, size: [u32; 2]) -> anyhow::Result<(wgpu::Texture, Face)> {
        let (resource, face) = if self.plain.get() {
            self.plain(size).or_else(|e| {
                log_warn!("3D view: no textures SteamVR reads itself, it copies them: {e:#}", e = e);
                self.plain.set(false);
                self.opened(size)
            })
        } else {
            self.opened(size)
        }?;
        let size = wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 };
        // SAFETY: the resource matches the description given to wgpu (format, size, one mip, one sample). wgpu is told it is a copy
        // destination already: it is only ever copied into, and a simultaneous-access texture is promoted to that state from the common
        // one it decays to after each submission, so no barrier is needed.
        let texture = unsafe {
            let hal = wgpu::hal::dx12::Device::texture_from_raw(resource, wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureDimension::D2, size, 1, 1);
            device.create_texture_from_hal::<wgpu::hal::api::Dx12>(
                hal,
                &wgpu::TextureDescriptor {
                    label: Some("3d-worlds shared face"), // i18n: not shown (a GPU debug label)
                    size,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                },
                wgpu::TextureUses::COPY_DST,
            )
        };
        Ok((texture, face))
    }

    /// A texture of another Direct3D 11 device of this adapter, by its handle of the older kind of sharing, to copy from: as large as `size`, and
    /// written no more.
    pub fn open(&self, device: &wgpu::Device, handle: usize, size: [u32; 2]) -> anyhow::Result<wgpu::Texture> {
        let mut resource: Option<ID3D12Resource> = None;
        // SAFETY: the handle of a texture its owner keeps meanwhile, which the opened resource then keeps.
        unsafe { self.d3d12.OpenSharedHandle(windows::Win32::Foundation::HANDLE(handle as *mut _), &mut resource) }.map_err(|e| anyhow!("OpenSharedHandle: {e}"))?;
        let resource = resource.context("no shared texture")?; // i18n: not shown (the log)
        // SAFETY: a plain query of a live resource.
        let desc = unsafe { resource.GetDesc() };
        let fits = desc.Width == u64::from(size[0]) && desc.Height == size[1] && desc.Format == DXGI_FORMAT_R8G8B8A8_UNORM && desc.Flags.contains(D3D12_RESOURCE_FLAG_ALLOW_SIMULTANEOUS_ACCESS);
        anyhow::ensure!(fits, "a shared texture of another kind ({} x {}, {:?}, {:?})", desc.Width, desc.Height, desc.Format, desc.Flags); // i18n: not shown (the log)
        let size = wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 };
        // SAFETY: as in [`Self::fresh_of`], but only ever copied from.
        unsafe {
            let hal = wgpu::hal::dx12::Device::texture_from_raw(resource, wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureDimension::D2, size, 1, 1);
            Ok(device.create_texture_from_hal::<wgpu::hal::api::Dx12>(
                hal,
                &wgpu::TextureDescriptor {
                    label: Some("shared with us"), // i18n: not shown (a GPU debug label)
                    size,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUsages::COPY_SRC,
                    view_formats: &[],
                },
                wgpu::TextureUses::COPY_SRC,
            ))
        }
    }

    /// A texture of the older kind of sharing, as both devices have it.
    fn plain(&self, [width, height]: [u32; 2]) -> anyhow::Result<(ID3D12Resource, Face)> {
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
            MiscFlags: D3D11_RESOURCE_MISC_SHARED.0 as u32,
        };
        let mut texture = None;
        // SAFETY: a valid description and out parameter; a device's textures may be made on any thread.
        unsafe { self.d3d11.CreateTexture2D(&desc, None, Some(&mut texture)) }.map_err(|e| refused("CreateTexture2D", &e, tr!("a shared face texture: {error}", error = e)))?;
        let texture: ID3D11Texture2D = texture.with_context(|| tr("no shared face texture"))?;
        // SAFETY: plain queries of a live texture.
        let handle = unsafe { texture.cast::<IDXGIResource>().and_then(|r| r.GetSharedHandle()) }.map_err(|e| refused("GetSharedHandle", &e, tr!("sharing a face texture: {error}", error = e)))?;
        let mut resource: Option<ID3D12Resource> = None;
        // SAFETY: the handle of a live shared texture on this device's adapter, which the opened resource keeps.
        unsafe { self.d3d12.OpenSharedHandle(handle, &mut resource) }.map_err(|e| refused("OpenSharedHandle", &e, tr!("opening a face texture: {error}", error = e)))?;
        let resource = resource.with_context(|| tr("no shared face texture"))?;
        // SAFETY: a plain query of a live resource.
        let flags = unsafe { resource.GetDesc() }.Flags;
        // Without it the texture would have to be brought back to the common state after each drawing, which wgpu is not told of.
        anyhow::ensure!(flags.contains(D3D12_RESOURCE_FLAG_ALLOW_SIMULTANEOUS_ACCESS), "a face texture without simultaneous access ({flags:?})"); // i18n: not shown (the log)
        Ok((resource, Face { texture, shared: Some(handle.0 as usize), width: width / 2 }))
    }

    /// A shared D3D12 texture, opened by the D3D11 device.
    fn opened(&self, [width, height]: [u32; 2]) -> anyhow::Result<(ID3D12Resource, Face)> {
        let heap = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_DEFAULT,
            CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_UNKNOWN,
            MemoryPoolPreference: D3D12_MEMORY_POOL_UNKNOWN,
            CreationNodeMask: 0,
            VisibleNodeMask: 0,
        };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Alignment: 0,
            Width: u64::from(width),
            Height: height,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
            Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET | D3D12_RESOURCE_FLAG_ALLOW_SIMULTANEOUS_ACCESS,
        };
        let device1: ID3D11Device1 = self.d3d11.cast()?;
        let mut resource: Option<ID3D12Resource> = None;
        // SAFETY: valid descriptions; the out parameter is an Option of the asked interface.
        unsafe { self.d3d12.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_SHARED, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut resource) }
            .map_err(|e| refused("CreateCommittedResource", &e, tr!("a shared face texture: {error}", error = e)))?;
        let resource = resource.with_context(|| tr("no shared face texture"))?;
        // SAFETY: a shared resource of this device; its handle is ours to close, once opened.
        let texture = unsafe {
            let handle = self.d3d12.CreateSharedHandle(&resource, None, SHARED_ACCESS, PCWSTR::null()).map_err(|e| refused("CreateSharedHandle", &e, tr!("sharing a face texture: {error}", error = e)))?;
            let opened = device1.OpenSharedResource1::<ID3D11Texture2D>(handle);
            let _ = CloseHandle(handle);
            opened
        }
        .map_err(|e| refused("OpenSharedResource1", &e, tr!("opening a face texture: {error}", error = e)))?;
        Ok((resource, Face { texture, shared: None, width: width / 2 }))
    }
}

/// The D3D11 side, on the overlay's thread: what SteamVR shows of the faces.
pub struct OverlaySide {
    device: ID3D11Device5,
    context: ID3D11DeviceContext4,
    /// What each face overlay shows.
    shown: HashMap<OverlayHandle, Face>,
    /// What they showed before.
    kept: Kept<Face>,
    /// SteamVR took a texture and not its handle: it copies them all from then on.
    copied: bool,
}

/// The memory of its own the graphics card of this number has ([`luid_of_index`]), bytes.
pub fn memory_of(luid: u64) -> Option<u64> {
    use windows::Win32::Graphics::Dxgi::IDXGIAdapter1;
    let luid = LUID { LowPart: luid as u32, HighPart: (luid >> 32) as i32 };
    // SAFETY: a factory of our own, asked for the adapter's description only.
    unsafe {
        let factory: IDXGIFactory4 = CreateDXGIFactory1().ok()?;
        let adapter: IDXGIAdapter1 = factory.EnumAdapterByLuid(luid).ok()?;
        Some(adapter.GetDesc1().ok()?.DedicatedVideoMemory as u64)
    }
}

/// The DXGI adapter at `index` (the headset's, `GetDXGIOutputInfo`), as a LUID number like [`super::render::adapter_luid`].
pub fn luid_of_index(index: u32) -> Option<u64> {
    // SAFETY: plain DXGI factory and adapter queries.
    unsafe {
        let factory: IDXGIFactory4 = CreateDXGIFactory1().ok()?;
        let desc = factory.EnumAdapters1(index).ok()?.GetDesc1().ok()?;
        Some(((desc.AdapterLuid.HighPart as u32 as u64) << 32) | desc.AdapterLuid.LowPart as u64)
    }
}

/// The D3D11 devices of the 3D view's SteamVR side, one a headset GPU (batch 1130 O round 2). SteamVR keeps a device whose
/// textures it was handed for an overlay (`SetOverlayTexture`): a device made at each warm-up of the view stayed, 17.7 MB of
/// commit and 15 driver threads each (`--overlay-soak --parts overlay-tex` in the VR sandbox). Made once, shared by every view;
/// each keeps its own textures.
static DEVICES: std::sync::Mutex<Vec<(u64, ID3D11Device5, ID3D11DeviceContext4)>> = std::sync::Mutex::new(Vec::new());

/// The textures go with the view, at once: Direct3D 11 destroys what is let go of only when its context is flushed next, and this
/// context ([`DEVICES`]) outlives the view with nothing more to do, so that a 3D picture's face textures stayed in graphics memory until
/// the next one was opened (batch 1233).
impl Drop for OverlaySide {
    fn drop(&mut self) {
        self.shown.clear();
        self.kept = Kept::default();
        // SAFETY: a live context, protected for several threads; what it had bound was only ever ours.
        unsafe {
            self.context.ClearState();
            self.context.Flush();
        }
    }
}

/// The process's device for the adapter with LUID `luid` ([`DEVICES`]), made the first time.
fn shared_device(luid: u64) -> anyhow::Result<(ID3D11Device5, ID3D11DeviceContext4)> {
    let mut devices = DEVICES.locked();
    // SAFETY: a plain query of a live device; one the driver removed is made again.
    devices.retain(|(_, device, _)| unsafe { device.GetDeviceRemovedReason() }.is_ok());
    if let Some((_, device, context)) = devices.iter().find(|(l, _, _)| *l == luid) {
        return Ok((device.clone(), context.clone()));
    }
    let (device, context) = OverlaySide::make(luid)?;
    // The overlay's thread and the render thread's: D3D11 then takes a lock around each call.
    if let Ok(protect) = context.cast::<windows::Win32::Graphics::Direct3D11::ID3D11Multithread>() {
        // SAFETY: a plain setting of a live context.
        unsafe {
            let _ = protect.SetMultithreadProtected(true);
        }
    }
    devices.push((luid, device.clone(), context.clone()));
    Ok((device, context))
}

impl OverlaySide {
    /// On the process's device for the adapter with LUID `luid`.
    pub fn new(luid: u64) -> anyhow::Result<Self> {
        let (device, context) = shared_device(luid)?;
        Ok(Self { device, context, shown: HashMap::new(), kept: Kept::default(), copied: false })
    }

    /// A device on the adapter with LUID `luid`.
    fn make(luid: u64) -> anyhow::Result<(ID3D11Device5, ID3D11DeviceContext4)> {
        // SAFETY: plain DXGI and D3D11 creation; out parameters are valid.
        unsafe {
            let factory: IDXGIFactory4 = CreateDXGIFactory1().map_err(|e| anyhow!("DXGI: {e}"))?;
            let adapter: IDXGIAdapter =
                factory.EnumAdapterByLuid(LUID { LowPart: luid as u32, HighPart: (luid >> 32) as i32 }).map_err(|e| anyhow!("{}", tr!("the headset's adapter: {error}", error = e)))?;
            let levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];
            let (mut device, mut context): (Option<ID3D11Device>, Option<ID3D11DeviceContext>) = (None, None);
            D3D11CreateDevice(&adapter, D3D_DRIVER_TYPE_UNKNOWN, HMODULE::default(), D3D11_CREATE_DEVICE_FLAG(0), Some(&levels), D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context))
                .map_err(|e| anyhow!("D3D11CreateDevice: {e}"))?;
            let device: ID3D11Device5 = device.with_context(|| tr("no device"))?.cast().map_err(|e| anyhow!("{}", tr!("a D3D11.4 device: {error}", error = e)))?;
            let context: ID3D11DeviceContext4 = context.with_context(|| tr("no context"))?.cast().map_err(|e| anyhow!("{}", tr!("a D3D11.3 context: {error}", error = e)))?;
            Ok((device, context))
        }
    }

    /// `face`, drawn, shows on overlay `handle`, in place of what showed there. One SteamVR refuses goes, and what showed stays.
    pub fn show(&mut self, overlay: &Overlay, handle: OverlayHandle, face: Face) -> Result<(), i32> {
        let shared = face.shared.filter(|_| !self.copied);
        let given = shared.map_or(Err(0), |shared| overlay.set_texture_shared(handle, shared as *mut _));
        if let Err(code) = given {
            overlay.set_texture_d3d11(handle, face.texture.as_raw())?;
            if shared.is_some() {
                log_warn!("3D view: SteamVR will not read the faces itself (overlay error {code}), it copies them", code = code);
                self.copied = true;
            }
        }
        if let Some(before) = self.shown.insert(handle, face) {
            self.kept.keep(before, overlay.frame(), Instant::now());
        }
        Ok(())
    }

    /// Overlay `handle` shows `face`, which stays the caller's: drawn into again only once SteamVR has long shown another.
    pub fn give(&mut self, overlay: &Overlay, handle: OverlayHandle, face: &Face) -> Result<(), i32> {
        match face.shared.filter(|_| !self.copied) {
            Some(shared) if overlay.set_texture_shared(handle, shared as *mut _).is_ok() => return Ok(()),
            Some(_) => self.copied = true,
            None => {}
        }
        overlay.set_texture_d3d11(handle, face.texture.as_raw())
    }

    /// Nothing shows on these overlays any more: their textures go at a [`OverlaySide::let_go`] soon after.
    pub fn forget(&mut self, overlay: &Overlay, handles: &[OverlayHandle]) {
        for face in handles.iter().filter_map(|h| self.shown.remove(h)) {
            self.kept.keep(face, overlay.frame(), Instant::now());
        }
    }

    /// Lets go of the pictures SteamVR is done with: once a turn.
    pub fn let_go(&mut self, overlay: &Overlay) {
        if self.kept.let_go(|| overlay.frame(), Instant::now()) {
            self.flush();
        }
    }

    /// What was let go of is destroyed now: Direct3D 11 does so when its context is flushed next (and SteamVR's copies are made then, if it
    /// makes any).
    pub fn flush(&self) {
        // SAFETY: a live context, protected for several threads.
        unsafe { self.context.Flush() };
        orbiters_openvr::calls::count(orbiters_openvr::calls::Call::Flush);
    }

    /// `face`'s pixels as the D3D11 side sees them (RGBA8, rows packed): what SteamVR would get (the offline check).
    pub fn read(&self, face: &Face) -> anyhow::Result<Vec<u8>> {
        let texture = &face.texture;
        // SAFETY: a staging copy of a texture of this device, mapped for reading on this thread.
        unsafe {
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            texture.GetDesc(&mut desc);
            desc.Usage = D3D11_USAGE_STAGING;
            desc.BindFlags = 0;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            desc.MiscFlags = 0;
            let mut staging = None;
            self.device.CreateTexture2D(&desc, None, Some(&mut staging)).map_err(|e| anyhow!("{}", tr!("a staging texture: {error}", error = e)))?;
            let staging: ID3D11Texture2D = staging.with_context(|| tr("no staging texture"))?;
            self.context.CopyResource(&staging, texture);
            let mut mapped = Default::default();
            self.context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped)).map_err(|e| anyhow!("mapping: {e}"))?;
            let mut out = Vec::with_capacity((desc.Width * desc.Height * 4) as usize);
            for y in 0..desc.Height as usize {
                let row = std::slice::from_raw_parts((mapped.pData as *const u8).add(y * mapped.RowPitch as usize), desc.Width as usize * 4);
                out.extend_from_slice(row);
            }
            self.context.Unmap(&staging, 0);
            Ok(out)
        }
    }
}

#[cfg(test)]
mod tests {
    /// Batch 1233: a face is a texture SteamVR can read itself (a copy of its own it never lets go of), what the render device draws into it
    /// is what is read of it on the other side, and the next picture of the face is another texture. On this computer's GPU (skipped without
    /// one), and the same where the older kind of sharing does not work.
    #[test]
    fn every_picture_of_a_face_is_a_texture_of_its_own() {
        use eframe::wgpu;
        let Ok((adapter, device, queue)) = super::super::render::device(None) else {
            eprintln!("no GPU: skipped");
            return;
        };
        let Some(side) = super::super::render::adapter_luid(&adapter).and_then(|l| super::OverlaySide::new(l).ok()) else {
            eprintln!("no Direct3D 11.4 device: skipped");
            return;
        };
        let render = super::RenderSide::new(&device).unwrap();
        for plain in [true, false] {
            render.plain.set(plain);
            let mut faces: Vec<(super::Face, Vec<u8>)> = Vec::new();
            for turn in 0..4u8 {
                let (texture, face) = render.fresh(&device, 32).unwrap();
                assert_eq!((face.shared.is_some(), face.width), (plain, 32), "SteamVR reads it itself");
                let pixels: Vec<u8> = (0..64 * 32 * 4).map(|n| (n as u8).wrapping_mul(7).wrapping_add(turn * 31)).collect();
                let layout = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(64 * 4), rows_per_image: None };
                queue.write_texture(texture.as_image_copy(), &pixels, layout, wgpu::Extent3d { width: 64, height: 32, depth_or_array_layers: 1 });
                queue.submit([]);
                device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
                faces.push((face, pixels));
                for (n, (face, pixels)) in faces.iter().enumerate() {
                    assert!(side.read(face).unwrap() == *pixels, "picture {n} after picture {turn}");
                }
            }
        }
    }

    /// The last of wgpu's to go takes d3d12.dll with it, and the render side's own device lives in that library: it must hold wgpu's as long as
    /// it is there itself (nightly.40: the overlay ended in an access violation each time the avatar worn went). In a process of its own, as
    /// other tests hold the library too, and without Direct3D's debug layer, which does so itself in a debug build.
    #[test]
    fn it_outlives_what_it_was_made_of() {
        use eframe::wgpu;
        use windows::{core::w, Win32::System::LibraryLoader::GetModuleHandleW};
        const ALONE: &str = "ORBITERS_TEST_RENDER_SIDE_ALONE";
        if std::env::var_os(ALONE).is_none() {
            let test = concat!(module_path!(), "::it_outlives_what_it_was_made_of").split_once("::").unwrap().1;
            let output = std::process::Command::new(std::env::current_exe().unwrap()).env(ALONE, "1").args(["--exact", test, "--nocapture"]).output().unwrap();
            let said = String::from_utf8_lossy(&output.stdout);
            assert!(output.status.success() && said.contains("1 passed"), "{:?} {said} {}", output.status, String::from_utf8_lossy(&output.stderr));
            return;
        }
        // SAFETY: a plain question about this process.
        let loaded = || unsafe { GetModuleHandleW(w!("d3d12.dll")) }.is_ok();
        let made = || {
            let instance = wgpu::Instance::new(wgpu::InstanceDescriptor { backends: wgpu::Backends::DX12, flags: wgpu::InstanceFlags::empty(), ..wgpu::InstanceDescriptor::new_without_display_handle() });
            super::super::render::device_of(&instance, None, false)
        };
        let Ok(gone) = made() else {
            eprintln!("no GPU: skipped");
            return;
        };
        assert!(loaded());
        drop(gone);
        if loaded() {
            eprintln!("something else here holds d3d12.dll: this can show nothing");
            return;
        }
        let (adapter, device, queue) = made().unwrap();
        let render = super::RenderSide::new(&device).unwrap();
        drop((adapter, device, queue));
        assert!(loaded(), "its device's library is gone before it");
        drop(render);
        assert!(!loaded(), "and it keeps nothing after it");
    }

    /// What a face showed goes once another shows there, and all of it with the view. Through the stand-in runtime.
    #[test]
    fn what_shows_no_more_is_let_go_of() {
        use std::time::{Duration, Instant};
        let Ok((adapter, device, _queue)) = super::super::render::device(None) else {
            eprintln!("no GPU: skipped");
            return;
        };
        let Some(mut side) = super::super::render::adapter_luid(&adapter).and_then(|l| super::OverlaySide::new(l).ok()) else {
            eprintln!("no Direct3D 11.4 device: skipped");
            return;
        };
        let client = orbiters_openvr::Client::connect_stand_in().unwrap();
        let overlay = client.overlay().unwrap();
        let handles = [0, 1].map(|n| overlay.create(&format!("cc.orbiters.test.face{n}"), "test").unwrap());
        let render = super::RenderSide::new(&device).unwrap();
        for _ in 0..5 {
            for handle in handles {
                side.show(&overlay, handle, render.fresh(&device, 32).unwrap().1).unwrap();
            }
            side.flush();
            assert_eq!(side.shown.len(), 2, "one a face");
        }
        side.forget(&overlay, &handles[..1]);
        assert_eq!((side.shown.len(), side.kept.len()), (1, 9), "SteamVR may not have opened them yet");
        let until = Instant::now() + Duration::from_secs(20);
        while !side.kept.is_empty() {
            assert!(Instant::now() < until, "let go of soon after");
            side.let_go(&overlay);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(side.shown.len(), 1);
    }

    /// Batch 1130 O round 2: every 3D view's SteamVR side is on one device of its GPU (SteamVR keeps a device it was handed
    /// textures of: one made at each warm-up stayed). On this computer's first GPU (skipped without one).
    #[test]
    fn every_view_s_steamvr_side_is_on_one_device() {
        use orbiters_core::locks::*;
        let Some(luid) = super::luid_of_index(0) else {
            eprintln!("no GPU: skipped");
            return;
        };
        let Ok(a) = super::OverlaySide::new(luid) else {
            eprintln!("no Direct3D 11.4 device: skipped");
            return;
        };
        let b = super::OverlaySide::new(luid).unwrap();
        use windows::core::Interface;
        assert_eq!(a.device.as_raw(), b.device.as_raw(), "one device");
        drop((a, b));
        assert_eq!(super::OverlaySide::new(luid).unwrap().device.as_raw(), super::DEVICES.locked()[0].1.as_raw(), "kept for the next view");
    }
}
