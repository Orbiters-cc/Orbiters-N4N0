//! The cube's pictures go from the render device (wgpu on D3D12) to SteamVR without leaving the GPU, nor being copied by it: each face
//! texture is a Direct3D 11 one of the older kind of sharing that the render device opens and draws into, and SteamVR is given its shared
//! handle. (Given a D3D11 texture instead, SteamVR's client makes three copies of each face in this process and never lets go of them,
//! whatever is destroyed or flushed: some 150 MB after one 3D picture, batch 1233.) As SteamVR reads the texture itself, the render thread
//! only draws into one it left some frames ago: each face has [`FACE_TEXTURES`], and [`super::view::FaceSlots`] says which is free.
//!
//! Where a driver or a SteamVR refuses that, the way before it: shared D3D12 textures that the D3D11 device opens and SteamVR copies, the
//! render thread waiting on the GPU for a fence signalled after those copies.

use anyhow::{anyhow, Context as _};
use orbiters_core::locks::*;
use orbiters_i18n::tr;
use eframe::wgpu;
use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HMODULE, LUID};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_RESOURCE_MISC_SHARED, D3D11_USAGE_DEFAULT, ID3D11Device, ID3D11Device1, ID3D11Device5, ID3D11DeviceContext, ID3D11DeviceContext4, ID3D11Fence, ID3D11Texture2D,
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_FLAG, D3D11_MAP_READ, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Direct3D12::{
    ID3D12Device, ID3D12Fence, ID3D12Resource, D3D12_CPU_PAGE_PROPERTY_UNKNOWN, D3D12_FENCE_FLAG_SHARED, D3D12_HEAP_FLAG_SHARED, D3D12_HEAP_PROPERTIES,
    D3D12_HEAP_TYPE_DEFAULT, D3D12_MEMORY_POOL_UNKNOWN, D3D12_RESOURCE_DESC, D3D12_RESOURCE_DIMENSION_TEXTURE2D, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
    D3D12_RESOURCE_FLAG_ALLOW_SIMULTANEOUS_ACCESS, D3D12_RESOURCE_STATE_COMMON, D3D12_TEXTURE_LAYOUT_UNKNOWN,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter, IDXGIFactory4, IDXGIResource};

/// `GENERIC_ALL`: what a shared handle lets its opener do.
const SHARED_ACCESS: u32 = 0x1000_0000;

/// How many textures a face has: the one shown, and two SteamVR has left, or is leaving.
pub const FACE_TEXTURES: usize = 3;

/// Where texture `slot` of `face` is among the faces' textures: the first two of every face, then the third ones (the benches draw into two).
pub const fn place(face: usize, slot: usize) -> usize {
    if slot < 2 { face * 2 + slot } else { 12 + face }
}

/// A shared handle's value, to send to the thread that opens it (which closes it, when it is an NT one: [`Handles::plain`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shared(pub usize);

impl Shared {
    fn of(h: HANDLE) -> Self {
        Self(h.0 as usize)
    }

    fn handle(self) -> HANDLE {
        HANDLE(self.0 as *mut _)
    }
}

/// The render thread's side: the face textures as wgpu textures, and the fence it waits on.
pub struct RenderSide {
    pub textures: Vec<wgpu::Texture>,
    fence: ID3D12Fence,
}

/// What the D3D11 side opens: the textures' and the fence's handles, and the textures' width per eye.
#[derive(Clone, Debug)]
pub struct Handles {
    pub textures: Vec<Shared>,
    /// The textures' handles are of the older kind, which SteamVR reads by and nobody closes.
    pub plain: bool,
    pub fence: Shared,
    pub width: u32,
}

fn raw_device(device: &wgpu::Device) -> anyhow::Result<ID3D12Device> {
    // SAFETY: the D3D12 device behind a DX12 wgpu device; only used to create shared resources and a fence.
    unsafe { device.as_hal::<wgpu::hal::api::Dx12>().map(|d| d.raw_device().clone()).with_context(|| tr("the 3D worlds device is not a D3D12 one")) }
}

impl RenderSide {
    /// `count` face textures (twice `width` across, `width` high) and a fence, all shared.
    pub fn new(device: &wgpu::Device, count: usize, width: u32) -> anyhow::Result<(Self, Handles)> {
        match Self::made(device, count, width, true) {
            Ok(made) => Ok(made),
            Err(e) => {
                log_warn!("3D view: no textures SteamVR reads itself, it copies them: {e}", e = format!("{e:#}"));
                Self::made(device, count, width, false)
            }
        }
    }

    fn made(device: &wgpu::Device, count: usize, width: u32, plain: bool) -> anyhow::Result<(Self, Handles)> {
        let d3d12 = raw_device(device)?;
        // SAFETY: a plain query of a live device.
        let luid = unsafe { d3d12.GetAdapterLuid() };
        let d3d11 = if plain { Some(shared_device(((luid.HighPart as u32 as u64) << 32) | luid.LowPart as u64)?.0) } else { None };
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
            Width: 2 * width as u64,
            Height: width,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
            Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET | D3D12_RESOURCE_FLAG_ALLOW_SIMULTANEOUS_ACCESS,
        };
        let mut textures = Vec::with_capacity(count);
        let mut handles = Vec::with_capacity(count);
        for _ in 0..count {
            let mut resource: Option<ID3D12Resource> = None;
            let handle = if let Some(d3d11) = &d3d11 {
                let handle = plain_texture(d3d11, 2 * width, width)?;
                // SAFETY: the handle of a live shared texture on this device's adapter, which the opened resource keeps.
                unsafe { d3d12.OpenSharedHandle(handle.1, &mut resource) }.map_err(|e| anyhow!("{}", tr!("opening a face texture: {error}", error = e)))?;
                let flags = resource.as_ref().map(|r| unsafe { r.GetDesc() }.Flags).unwrap_or_default();
                // Without it the texture would have to be brought back to the common state after each drawing, which wgpu is not told of.
                anyhow::ensure!(flags.contains(D3D12_RESOURCE_FLAG_ALLOW_SIMULTANEOUS_ACCESS), "a face texture without simultaneous access ({flags:?})"); // i18n: not shown (the log)
                handle.1
            } else {
                // SAFETY: valid descriptions; the out parameter is an Option of the asked interface.
                unsafe { d3d12.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_SHARED, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut resource) }
                    .map_err(|e| anyhow!("{}", tr!("a shared face texture: {error}", error = e)))?;
                let resource = resource.as_ref().with_context(|| tr("no shared face texture"))?;
                // SAFETY: a shared resource of this device; the handle goes to the D3D11 side, which closes it.
                unsafe { d3d12.CreateSharedHandle(resource, None, SHARED_ACCESS, PCWSTR::null()) }.map_err(|e| anyhow!("{}", tr!("sharing a face texture: {error}", error = e)))?
            };
            let resource = resource.with_context(|| tr("no shared face texture"))?;
            handles.push(Shared::of(handle));
            let size = wgpu::Extent3d { width: 2 * width, height: width, depth_or_array_layers: 1 };
            // SAFETY: the resource matches the description given to wgpu (format, size, one mip, one sample). wgpu is told
            // it is a copy destination already: it is only ever copied into, and a simultaneous-access texture is promoted
            // to that state from the common one it decays to after each submission, so no barrier is needed.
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
            textures.push(texture);
        }
        // SAFETY: a plain fence, shared.
        let fence: ID3D12Fence = unsafe { d3d12.CreateFence(0, D3D12_FENCE_FLAG_SHARED) }.map_err(|e| anyhow!("{}", tr!("a shared fence: {error}", error = e)))?;
        // SAFETY: as the textures' handles.
        let fence_handle = unsafe { d3d12.CreateSharedHandle(&fence, None, SHARED_ACCESS, PCWSTR::null()) }.map_err(|e| anyhow!("{}", tr!("sharing a fence: {error}", error = e)))?;
        Ok((Self { textures, fence }, Handles { textures: handles, plain, fence: Shared::of(fence_handle), width }))
    }

    /// The GPU waits, before what is submitted next on `queue`, until the D3D11 side signalled `value`.
    pub fn wait(&self, queue: &wgpu::Queue, value: u64) -> anyhow::Result<()> {
        if value == 0 {
            return Ok(());
        }
        // SAFETY: the D3D12 queue behind the wgpu queue, used from the thread that submits to it.
        unsafe {
            let q = queue.as_hal::<wgpu::hal::api::Dx12>().with_context(|| tr("the 3D worlds queue is not a D3D12 one"))?;
            q.as_raw().Wait(&self.fence, value).map_err(|e| anyhow!("{}", tr!("waiting on the shared fence: {error}", error = e)))
        }
    }
}

/// The D3D11 side, on the overlay's thread: the device SteamVR is handed textures from.
pub struct OverlaySide {
    device: ID3D11Device5,
    context: ID3D11DeviceContext4,
    pub textures: Vec<ID3D11Texture2D>,
    /// Each texture's handle, where SteamVR reads by it.
    shared: Vec<Shared>,
    /// The textures of the size before, which SteamVR reads until the faces of this one show.
    before: Vec<ID3D11Texture2D>,
    fence: Option<ID3D11Fence>,
    signalled: u64,
    pub width: u32,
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
/// each keeps its own textures and fence.
static DEVICES: std::sync::Mutex<Vec<(u64, ID3D11Device5, ID3D11DeviceContext4)>> = std::sync::Mutex::new(Vec::new());

/// The textures go with the view, at once: Direct3D 11 destroys what is let go of only when its context is flushed next, and this
/// context ([`DEVICES`]) outlives the view with nothing more to do, so that a 3D picture's twelve face textures (some 100 MB at
/// Balanced) stayed in graphics memory until the next one was opened (batch 1233).
impl Drop for OverlaySide {
    fn drop(&mut self) {
        self.textures.clear();
        self.before.clear();
        self.fence = None;
        // SAFETY: a live context, protected for several threads; what it had bound was only ever ours.
        unsafe {
            self.context.ClearState();
            self.context.Flush();
        }
    }
}

/// A texture of the older kind of sharing, and its handle (good for as long as anyone has the texture).
fn plain_texture(device: &ID3D11Device5, width: u32, height: u32) -> anyhow::Result<(ID3D11Texture2D, HANDLE)> {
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
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut texture)) }.map_err(|e| anyhow!("{}", tr!("a shared face texture: {error}", error = e)))?;
    let texture: ID3D11Texture2D = texture.with_context(|| tr("no shared face texture"))?;
    // SAFETY: plain queries of a live texture.
    let handle = unsafe { texture.cast::<IDXGIResource>().and_then(|r| r.GetSharedHandle()) }.map_err(|e| anyhow!("{}", tr!("sharing a face texture: {error}", error = e)))?;
    Ok((texture, handle))
}

/// The process's device for the adapter with LUID `luid` ([`DEVICES`]), made the first time.
fn shared_device(luid: u64) -> anyhow::Result<(ID3D11Device5, ID3D11DeviceContext4)> {
    let mut devices = DEVICES.locked();
    // SAFETY: a plain query of a live device; one the driver removed is made again.
    devices.retain(|(_, device, _)| unsafe { device.GetDeviceRemovedReason() }.is_ok());
    let (device, context) = match devices.iter().find(|(l, _, _)| *l == luid) {
        Some((_, device, context)) => (device.clone(), context.clone()),
        None => {
            let (device, context) = OverlaySide::make(luid)?;
            // Views on the overlay's thread, and the next one made there: protected all the same.
            if let Ok(protect) = context.cast::<windows::Win32::Graphics::Direct3D11::ID3D11Multithread>() {
                // SAFETY: a plain setting of a live context.
                unsafe {
                    let _ = protect.SetMultithreadProtected(true);
                }
            }
            devices.push((luid, device.clone(), context.clone()));
            (device, context)
        }
    };
    Ok((device, context))
}

impl OverlaySide {
    /// On the process's device for the adapter with LUID `luid`.
    pub fn new(luid: u64) -> anyhow::Result<Self> {
        let (device, context) = shared_device(luid)?;
        Ok(Self { device, context, textures: Vec::new(), shared: Vec::new(), before: Vec::new(), fence: None, signalled: 0, width: 0 })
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

    /// Opens the render side's textures and fence (closing their handles), in place of any opened before.
    pub fn open(&mut self, handles: &Handles) -> anyhow::Result<()> {
        let device1: ID3D11Device1 = self.device.cast().map_err(|e| anyhow!("{e}"))?;
        let mut textures = Vec::with_capacity(handles.textures.len());
        let mut failed = None;
        for h in &handles.textures {
            // SAFETY: a handle the render side made for this adapter; closed once opened, when it is an NT one.
            let opened = unsafe {
                if handles.plain {
                    let mut t: Option<ID3D11Texture2D> = None;
                    self.device.OpenSharedResource(h.handle(), &mut t).and_then(|()| t.ok_or_else(windows::core::Error::empty))
                } else {
                    device1.OpenSharedResource1::<ID3D11Texture2D>(h.handle())
                }
            };
            match opened {
                Ok(t) => textures.push(t),
                Err(e) => failed = failed.or(Some(anyhow!("{}", tr!("opening a face texture: {error}", error = e)))),
            }
            if !handles.plain {
                // SAFETY: the handle is ours to close.
                unsafe {
                    let _ = CloseHandle(h.handle());
                }
            }
        }
        let mut fence: Option<ID3D11Fence> = None;
        // SAFETY: as above.
        let opened = unsafe { self.device.OpenSharedFence(handles.fence.handle(), &mut fence) };
        unsafe {
            let _ = CloseHandle(handles.fence.handle());
        }
        if let Some(e) = failed {
            return Err(e);
        }
        opened.map_err(|e| anyhow!("{}", tr!("opening the shared fence: {error}", error = e)))?;
        self.before.append(&mut self.textures);
        self.textures = textures;
        self.shared = if handles.plain { handles.textures.clone() } else { Vec::new() };
        self.fence = fence;
        self.signalled = 0;
        self.width = handles.width;
        Ok(())
    }

    /// After textures were handed to SteamVR: signals the next fence value once the context reaches it (SteamVR's copies
    /// before it), flushed; the value the render side waits for before writing those faces' other textures again.
    pub fn handed_over(&mut self) -> u64 {
        let Some(fence) = &self.fence else { return 0 };
        self.signalled += 1;
        // SAFETY: a fence of this device; the context is used on this thread only.
        unsafe {
            if self.context.Signal(fence, self.signalled).is_err() {
                self.signalled -= 1;
            }
            self.context.Flush();
        }
        orbiters_openvr::calls::count(orbiters_openvr::calls::Call::Flush);
        self.signalled
    }

    /// Texture `i`'s pixels as the D3D11 side sees them (RGBA8, rows packed): what SteamVR would get (the offline check).
    pub fn read(&self, i: usize) -> anyhow::Result<Vec<u8>> {
        let texture = self.textures.get(i).with_context(|| tr("no such texture"))?;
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

    /// Texture `i` to SteamVR, on `handle`: read there itself, or copied where it will not (every one from then on).
    pub fn show(&mut self, overlay: &orbiters_openvr::Overlay, handle: orbiters_openvr::OverlayHandle, i: usize) -> Result<(), i32> {
        let texture = self.raw(i).ok_or(-1)?;
        if let Some(shared) = self.shared.get(i) {
            match overlay.set_texture_shared(handle, shared.0 as *mut _) {
                Ok(()) => return Ok(()),
                Err(code) => {
                    log_warn!("3D view: SteamVR will not read the faces itself (overlay error {code}), it copies them", code = code);
                    self.shared.clear();
                }
            }
        }
        overlay.set_texture_d3d11(handle, texture)
    }

    /// The faces of this size show: those of the size before go.
    pub fn let_go_of_before(&mut self) {
        if !self.before.is_empty() {
            self.before.clear();
            // SAFETY: a live context: what is let go of is destroyed at its next flush.
            unsafe { self.context.Flush() };
        }
    }

    /// The raw texture pointer of texture `i`, for `SetOverlayTexture`.
    pub fn raw(&self, i: usize) -> Option<*mut std::ffi::c_void> {
        self.textures.get(i).map(|t| t.as_raw())
    }
}

#[cfg(test)]
mod tests {
    /// Batch 1233: the faces are textures SteamVR can read itself (a copy of its own it never lets go of), and what the render device draws
    /// into one is what is read of it on the other side. On this computer's GPU (skipped without one).
    #[test]
    fn what_is_drawn_is_read_on_the_other_side_of_a_texture_steamvr_needs_no_copy_of() {
        use eframe::wgpu;
        let Ok((adapter, device, queue)) = super::super::render::device(None) else {
            eprintln!("no GPU: skipped");
            return;
        };
        let Some(mut side) = super::super::render::adapter_luid(&adapter).and_then(|l| super::OverlaySide::new(l).ok()) else {
            eprintln!("no Direct3D 11.4 device: skipped");
            return;
        };
        let (render, handles) = super::RenderSide::new(&device, 2, 32).unwrap();
        assert!(handles.plain, "SteamVR reads them itself");
        side.open(&handles).unwrap();
        for turn in 0..3u8 {
            for (i, texture) in render.textures.iter().enumerate() {
                let pixels: Vec<u8> = (0..64 * 32 * 4).map(|n| (n as u8).wrapping_mul(7).wrapping_add(turn * 31 + i as u8)).collect();
                queue.write_texture(
                    texture.as_image_copy(),
                    &pixels,
                    wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(64 * 4), rows_per_image: None },
                    wgpu::Extent3d { width: 64, height: 32, depth_or_array_layers: 1 },
                );
                queue.submit([]);
                device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
                assert!(side.read(i).unwrap() == pixels, "texture {i}, turn {turn}");
            }
        }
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
