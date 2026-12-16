//! The headset's view as SteamVR's compositor has it (`GetMirrorTextureD3D11`, as cnlohr's openvr-screengrab and Haï's
//! h-view read it): one eye's picture of the scene application, read back to the CPU. For N4N0's phone camera: a picture
//! of the world as its owner sees it, without VRChat's camera.

use crate::compositor::{Compositor, Eye, MirrorSource};
use std::ffi::c_void;
use std::cell::RefCell;
use windows::core::Interface;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_11_0};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Multithread, ID3D11Resource, ID3D11ShaderResourceView, ID3D11Texture2D, D3D11_BOX, D3D11_CPU_ACCESS_READ,
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_FLAG, D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_TYPELESS, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_B8G8R8A8_UNORM_SRGB, DXGI_FORMAT_R8G8B8A8_TYPELESS, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
    DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter, IDXGIFactory1};

/// An eye's picture: RGBA, gamma-encoded, top row first.
#[derive(Default)]
pub struct EyePicture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    /// Where this lies in the whole eye's picture, and how large that is.
    pub from: [u32; 2],
    pub whole: [u32; 2],
}

/// Reads eyes' pictures through the process's D3D11 device on the headset's GPU (DXGI adapter `adapter`, the default one
/// when unknown), [`shared_device`]: every reader of the process shares it.
pub struct EyeReader {
    mirrors: RefCell<MirrorViews>,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    /// The staging textures of [`EyeReader::read_pair_into`], one an eye, kept while their size and format stay.
    staging: RefCell<[Option<(ID3D11Texture2D, [u32; 2], i32)>; 2]>,
}

/// The process's D3D11 devices for reading the eyes, one an adapter (batch 1130 O round 2). A device SteamVR has handed a
/// mirror texture (`GetMirrorTextureD3D11`) is never freed, whatever is released after: SteamVR's client keeps it. Measured in the
/// VR sandbox, a new reader's device left 98 MB of commit, 87 MB of RAM and 15 driver threads behind for good, while one reader
/// asking for the mirrors again and again left nothing; every opening of VRChat's camera made a new reader (the camera panel's),
/// and the SteamVR overlay grew by as much each time (to 1-4 GB over a VR session in the owner's log). Shared, the device is
/// made once: its context is protected for use from several threads (each reader keeps its own staging textures), and a
/// device the driver removed is made again.
static DEVICES: std::sync::Mutex<Vec<(Option<u32>, ID3D11Device, ID3D11DeviceContext)>> = std::sync::Mutex::new(Vec::new());

/// The device and context for `adapter`, made the first time ([`DEVICES`]).
pub fn shared_device(adapter: Option<u32>) -> Result<(ID3D11Device, ID3D11DeviceContext), String> {
    let mut devices = DEVICES.lock().unwrap_or_else(|e| e.into_inner());
    // A device the driver removed (a reset, an update) is no use any more: made again.
    // SAFETY: a plain query of a live device.
    devices.retain(|(_, device, _)| unsafe { device.GetDeviceRemovedReason() }.is_ok());
    if let Some((_, device, context)) = devices.iter().find(|(a, _, _)| *a == adapter) {
        return Ok((device.clone(), context.clone()));
    }
    let (device, context) = make_device(adapter)?;
    // Several readers on several threads use its one context: D3D11 then takes a lock around each call.
    if let Ok(protect) = context.cast::<ID3D11Multithread>() {
        // SAFETY: a plain setting of a live context.
        unsafe {
            let _ = protect.SetMultithreadProtected(true);
        }
    }
    devices.push((adapter, device.clone(), context.clone()));
    Ok((device, context))
}

fn make_device(adapter: Option<u32>) -> Result<(ID3D11Device, ID3D11DeviceContext), String> {
    let chosen: Option<IDXGIAdapter> = adapter.and_then(|i| {
        // SAFETY: plain DXGI factory and adapter queries.
        let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.ok()?;
        unsafe { factory.EnumAdapters1(i) }.ok().and_then(|a| a.cast().ok())
    });
    let levels = [D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_0];
    let (mut device, mut context) = (None, None);
    let driver = if chosen.is_some() { D3D_DRIVER_TYPE_UNKNOWN } else { D3D_DRIVER_TYPE_HARDWARE };
    // With video support where the driver has it: a first-person video encodes the eye's picture on this same device
    // (`orbiters-video`'s headset target), its GPU colour conversion needing it. Without, as before.
    let video = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT;
    let mut made = Err(windows::core::Error::empty());
    for flags in [video, D3D11_CREATE_DEVICE_FLAG(0)] {
        // SAFETY: out parameters are valid; the adapter (if any) lives through the call.
        made = unsafe { D3D11CreateDevice(chosen.as_ref(), driver, HMODULE::default(), flags, Some(&levels), D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context)) };
        if made.is_ok() {
            break;
        }
    }
    made.map_err(|e| format!("D3D11CreateDevice: {e}"))?;
    Ok((device.ok_or("no device")?, context.ok_or("no context")?)) // i18n: not shown (a graphics call named in an error detail)
}

impl EyeReader {
    pub fn new(adapter: Option<u32>) -> Result<Self, String> {
        let (device, context) = shared_device(adapter)?;
        Ok(Self { mirrors: RefCell::new(MirrorViews::default()), device, context, staging: RefCell::new([None, None]) })
    }

    /// `eye`'s picture now, copied whole and read back (a few milliseconds for a 2k × 2k eye).
    pub fn read(&self, compositor: &Compositor, eye: Eye) -> Result<EyePicture, String> {
        self.read_part(compositor.mirror_source(), eye, None)
    }

    /// The same, of only `area` (x, y, width, height) if given, as a look at something whose place is known needs.
    pub fn read_part(&self, source: MirrorSource, eye: Eye, area: Option<[u32; 4]>) -> Result<EyePicture, String> {
        let _capture = orbiters_core::frame_progress::doing(orbiters_core::frame_progress::Work::Capture);
        // SAFETY: this reader's live device; the view is released once copied, and not used after.
        let raw=self.mirror(source,eye)?;
        self.copy(&raw,area)
    }

    fn copy(&self, raw: &*mut c_void, area: Option<[u32; 4]>) -> Result<EyePicture, String> {
        let queued=self.stage(raw,area)?;
        self.finish(queued)
    }

    /// Queue both eyes before either CPU Map waits on the GPU. Sequential
    /// read_part calls can straddle a compositor update on every attempt.
    /// The index brackets submission of the copies, not their later readback.
    pub fn read_pair(&self,source:MirrorSource,areas:[Option<[u32;4]>;2]) -> Result<([EyePicture;2],Option<u32>),String> {
        let _capture = orbiters_core::frame_progress::doing(orbiters_core::frame_progress::Work::Capture);
        let before=source.frame_index();
        let left=self.mirror(source,Eye::Left)?;
        let right=self.mirror(source,Eye::Right)?;
        let staged=self.stage(&left,areas[0]).and_then(|left|self.stage(&right,areas[1]).map(|right|[left,right]));
        let after=source.frame_index();
        let [left,right]=staged?;
        Ok(([self.finish(left)?,self.finish(right)?],before.filter(|_|before==after)))
    }

    /// [`EyeReader::read_pair`] into pictures already there: their buffers and this reader's staging textures are used
    /// again, so a reader looking several times a second at a whole eye (live translation: 44 MB an eye on a Quest Pro)
    /// allocates nothing after its first look.
    pub fn read_pair_into(&self,source:MirrorSource,areas:[Option<[u32;4]>;2],out:&mut [EyePicture;2]) -> Result<Option<u32>,String> {
        self.copy_pair_into(source, areas, out, None)
    }

    /// Also bracket completion on the GPU. A peek needs the frame that supplied both copies.
    pub fn read_peek_into(&self, source: MirrorSource, areas: [Option<[u32; 4]>; 2], out: &mut [EyePicture; 2], copied: &mut dyn FnMut(u32) -> bool) -> Result<Option<u32>, String> {
        self.copy_pair_into(source, areas, out, Some(copied))
    }

    fn copy_pair_into(&self, source: MirrorSource, areas: [Option<[u32; 4]>; 2], out: &mut [EyePicture; 2], copied: Option<&mut dyn FnMut(u32) -> bool>) -> Result<Option<u32>, String> {
        let _capture = orbiters_core::frame_progress::doing(orbiters_core::frame_progress::Work::Capture);
        let before = source.frame_index();
        let left = self.stage_kept(&self.mirror(source, Eye::Left)?, areas[0], 0)?;
        let right = self.stage_kept(&self.mirror(source, Eye::Right)?, areas[1], 1)?;
        if copied.is_some() {
            // Both copies are on one immediate context. Mapping the second waits for both,
            // without counting the later CPU row copies against the frame interval.
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            let wait = orbiters_core::frame_progress::doing(orbiters_core::frame_progress::Work::GpuMap);
            // SAFETY: this is our readable staging texture; a successful Map is paired with Unmap.
            unsafe { self.context.Map(&right.staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped)) }.map_err(|e| format!("Map: {e}"))?; // i18n: not shown (graphics error)
            drop(wait);
            unsafe { self.context.Unmap(&right.staging, 0) };
        }
        let frame = before.filter(|id| Some(*id) == source.frame_index());
        if let Some(accept) = copied {
            // The caller can restore its overlay as soon as the GPU copy is sealed. CPU row
            // conversion and inspection must not extend the dip on a slower machine.
            if !frame.is_some_and(accept) {
                return Ok(None);
            }
        }
        let [a, b] = out;
        self.finish_into(left, a)?;
        self.finish_into(right, b)?;
        Ok(frame)
    }

    fn stage_kept(&self, raw: &*mut c_void, area: Option<[u32; 4]>, slot: usize) -> Result<QueuedEye, String> {
        // SAFETY: as in `stage`.
        let view = unsafe { ID3D11ShaderResourceView::from_raw_borrowed(raw) }.ok_or("no mirror view")?; // i18n: not shown (a graphics call named in an error detail)
        let resource: ID3D11Resource = unsafe { view.GetResource() }.map_err(|e| format!("mirror texture: {e}"))?; // i18n: not shown (a graphics call named in an error detail)
        let texture: ID3D11Texture2D = resource.cast().map_err(|e| format!("mirror texture: {e}"))?; // i18n: not shown (a graphics call named in an error detail)
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: valid texture and out parameter.
        unsafe { texture.GetDesc(&mut desc) };
        let swap = match desc.Format {
            DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_R8G8B8A8_UNORM_SRGB | DXGI_FORMAT_R8G8B8A8_TYPELESS => false,
            DXGI_FORMAT_B8G8R8A8_UNORM | DXGI_FORMAT_B8G8R8A8_UNORM_SRGB | DXGI_FORMAT_B8G8R8A8_TYPELESS => true,
            other => return Err(orbiters_i18n::tr!("the mirror texture's format {format} is not 8-bit RGBA", format = other.0)),
        };
        let [x0, y0, part_w, part_h] = area.unwrap_or([0, 0, desc.Width, desc.Height]);
        let (x0, y0) = (x0.min(desc.Width.saturating_sub(1)), y0.min(desc.Height.saturating_sub(1)));
        let (part_w, part_h) = (part_w.clamp(1, desc.Width - x0), part_h.clamp(1, desc.Height - y0));
        let mut kept = self.staging.borrow_mut();
        let fits = kept[slot].as_ref().is_some_and(|(_, size, format)| *size == [part_w, part_h] && *format == desc.Format.0);
        if !fits {
            let staging_desc = D3D11_TEXTURE2D_DESC {
                Width: part_w,
                Height: part_h,
                MipLevels: 1,
                ArraySize: 1,
                Format: desc.Format,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                MiscFlags: 0,
            };
            let mut staging = None;
            // SAFETY: valid description and out parameter.
            unsafe { self.device.CreateTexture2D(&staging_desc, None, Some(&mut staging)) }.map_err(|e| format!("CreateTexture2D: {e}"))?;
            kept[slot] = Some((staging.ok_or("no staging texture")?, [part_w, part_h], desc.Format.0)); // i18n: not shown (a graphics call named in an error detail)
        }
        let staging = kept[slot].as_ref().map(|k| k.0.clone()).ok_or("no staging texture")?; // i18n: not shown (a graphics call named in an error detail)
        let part = D3D11_BOX { left: x0, top: y0, front: 0, right: x0 + part_w, bottom: y0 + part_h, back: 1 };
        // SAFETY: both textures are this device's, of one format, and the box lies within the source and fits the copy; Map waits for the copy.
        unsafe {
            self.context.CopySubresourceRegion(&staging, 0, 0, 0, 0, &texture, 0, Some(&part));
        }
        Ok(QueuedEye { staging, from: [x0, y0], size: [part_w, part_h], whole: [desc.Width, desc.Height], swap })
    }

    fn finish_into(&self, queued: QueuedEye, out: &mut EyePicture) -> Result<(), String> {
        let QueuedEye { staging, from: [x0, y0], size: [part_w, part_h], whole, swap } = queued;
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        let wait = orbiters_core::frame_progress::doing(orbiters_core::frame_progress::Work::GpuMap);
        unsafe { self.context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped)) }.map_err(|e| format!("Map: {e}"))?; // i18n: not shown (a graphics call named in an error detail)
        drop(wait);
        let (w, h) = (part_w as usize, part_h as usize);
        out.rgba.resize(w * h * 4, 0);
        for y in 0..h {
            // SAFETY: the mapped rows are RowPitch bytes apart, each at least w × 4 bytes long.
            let row = unsafe { std::slice::from_raw_parts((mapped.pData as *const u8).add(y * mapped.RowPitch as usize), w * 4) };
            let dst = &mut out.rgba[y * w * 4..(y + 1) * w * 4];
            dst.copy_from_slice(row);
            if swap {
                dst.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.swap(0, 2));
            }
        }
        // SAFETY: mapped above.
        unsafe { self.context.Unmap(&staging, 0) };
        (out.width, out.height, out.from, out.whole) = (part_w, part_h, [x0, y0], whole);
        Ok(())
    }

    /// The reader's device and context: what a texture of [`EyeReader::eye_texture`] is copied and encoded with.
    pub fn device(&self) -> (&ID3D11Device, &ID3D11DeviceContext) {
        (&self.device, &self.context)
    }

    /// `eye`'s mirror texture itself, on the GPU, for a reader that copies it there (a first-person video): SteamVR keeps
    /// drawing into it, so it is copied before it is used, and not kept past the reader.
    pub fn eye_texture(&self, source: MirrorSource, eye: Eye) -> Result<ID3D11Texture2D, String> {
        let raw = self.mirror(source, eye)?;
        // SAFETY: SteamVR's view, kept alive by this reader's mirror streams; borrowed, never released by us.
        let view = unsafe { ID3D11ShaderResourceView::from_raw_borrowed(&raw) }.ok_or("no mirror view")?; // i18n: not shown (a graphics call named in an error detail)
        // SAFETY: a valid view.
        let resource: ID3D11Resource = unsafe { view.GetResource() }.map_err(|e| format!("mirror texture: {e}"))?; // i18n: not shown (a graphics call named in an error detail)
        resource.cast().map_err(|e| format!("mirror texture: {e}")) // i18n: not shown (a graphics call named in an error detail)
    }

    /// Lets go of SteamVR's mirror streams of the eyes; the device stays, and the next read asks for them again.
    pub fn release_mirrors(&self) {
        *self.mirrors.borrow_mut() = MirrorViews::default();
    }

    // SteamVR fills a newly requested mirror on subsequent compositor frames.
    // Keep each stream alive; releasing it after every read repeatedly tears down
    // acquisition. This reader must be dropped before its source Client dies.
    fn mirror(&self,source:MirrorSource,eye:Eye) -> Result<*mut c_void,String> {
        self.mirrors.borrow_mut().get(source,eye,||unsafe {source.mirror_d3d11(eye,self.device.as_raw())}.map_err(|e|format!("GetMirrorTextureD3D11: compositor error {e}"))) // i18n: not shown (graphics API diagnostics)
    }

    fn stage(&self, raw: &*mut c_void, area: Option<[u32; 4]>) -> Result<QueuedEye, String> {
        // SAFETY: SteamVR's view, alive until it is released after this call; borrowed, never released by us.
        let view = unsafe { ID3D11ShaderResourceView::from_raw_borrowed(raw) }.ok_or("no mirror view")?; // i18n: not shown (a graphics call named in an error detail)
        // SAFETY: a valid view.
        let resource: ID3D11Resource = unsafe { view.GetResource() }.map_err(|e| format!("mirror texture: {e}"))?; // i18n: not shown (a graphics call named in an error detail)
        let texture: ID3D11Texture2D = resource.cast().map_err(|e| format!("mirror texture: {e}"))?; // i18n: not shown (a graphics call named in an error detail)
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: valid texture and out parameter.
        unsafe { texture.GetDesc(&mut desc) };
        let swap = match desc.Format {
            // Typeless is how SteamVR hands it over on some headsets (on Enzo's, through Virtual Desktop): the same bytes.
            DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_R8G8B8A8_UNORM_SRGB | DXGI_FORMAT_R8G8B8A8_TYPELESS => false,
            DXGI_FORMAT_B8G8R8A8_UNORM | DXGI_FORMAT_B8G8R8A8_UNORM_SRGB | DXGI_FORMAT_B8G8R8A8_TYPELESS => true,
            other => return Err(orbiters_i18n::tr!("the mirror texture's format {format} is not 8-bit RGBA", format = other.0)),
        };
        let [x0, y0, part_w, part_h] = area.unwrap_or([0, 0, desc.Width, desc.Height]);
        let (x0, y0) = (x0.min(desc.Width.saturating_sub(1)), y0.min(desc.Height.saturating_sub(1)));
        let (part_w, part_h) = (part_w.clamp(1, desc.Width - x0), part_h.clamp(1, desc.Height - y0));
        let staging_desc = D3D11_TEXTURE2D_DESC {
            Width: part_w,
            Height: part_h,
            MipLevels: 1,
            ArraySize: 1,
            Format: desc.Format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
        };
        let mut staging = None;
        // SAFETY: valid description and out parameter.
        unsafe { self.device.CreateTexture2D(&staging_desc, None, Some(&mut staging)) }.map_err(|e| format!("CreateTexture2D: {e}"))?;
        let staging = staging.ok_or("no staging texture")?; // i18n: not shown (a graphics call named in an error detail)
        let part = D3D11_BOX { left: x0, top: y0, front: 0, right: x0 + part_w, bottom: y0 + part_h, back: 1 };
        // SAFETY: both textures are this device's, of one format, and the box lies within the source and fits the copy; Map waits for the copy.
        unsafe {
            self.context.CopySubresourceRegion(&staging, 0, 0, 0, 0, &texture, 0, Some(&part));
        }
        Ok(QueuedEye {staging,from:[x0,y0],size:[part_w,part_h],whole:[desc.Width,desc.Height],swap})
    }

    fn finish(&self,queued:QueuedEye) -> Result<EyePicture,String> {
        let QueuedEye {staging,from:[x0,y0],size:[part_w,part_h],whole,swap}=queued;
        let mut mapped=D3D11_MAPPED_SUBRESOURCE::default();
        let wait = orbiters_core::frame_progress::doing(orbiters_core::frame_progress::Work::GpuMap);
        unsafe {self.context.Map(&staging,0,D3D11_MAP_READ,0,Some(&mut mapped))}.map_err(|e|format!("Map: {e}"))?; // i18n: not shown (a graphics call named in an error detail)
        drop(wait);
        let (w, h) = (part_w as usize, part_h as usize);
        let mut rgba = vec![0u8; w * h * 4];
        for y in 0..h {
            // SAFETY: the mapped rows are RowPitch bytes apart, each at least w × 4 bytes long.
            let row = unsafe { std::slice::from_raw_parts((mapped.pData as *const u8).add(y * mapped.RowPitch as usize), w * 4) };
            let out = &mut rgba[y * w * 4..(y + 1) * w * 4];
            out.copy_from_slice(row);
            if swap {
                out.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.swap(0, 2));
            }
        }
        // SAFETY: mapped above.
        unsafe { self.context.Unmap(&staging, 0) };
        Ok(EyePicture { width: part_w, height: part_h, rgba, from: [x0, y0], whole })
    }
}

struct QueuedEye {staging:ID3D11Texture2D,from:[u32;2],size:[u32;2],whole:[u32;2],swap:bool}

struct MirrorView {source:MirrorSource,raw:*mut c_void}
impl Drop for MirrorView {
    fn drop(&mut self) {unsafe {self.source.release_mirror_d3d11(self.raw)};}
}

#[derive(Default)]
struct MirrorViews([Option<MirrorView>;2]);
impl MirrorViews {
    fn get(&mut self,source:MirrorSource,eye:Eye,acquire:impl FnOnce()->Result<*mut c_void,String>) -> Result<*mut c_void,String> {
        let slot=&mut self.0[eye as usize];
        if slot.is_none() {*slot=Some(MirrorView {source,raw:acquire()?});}
        Ok(slot.as_ref().unwrap().raw)
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    /// Batch 1130 O round 2: every reader of the process reads through one device (a device SteamVR handed a mirror is never
    /// freed, so a device a reader made it leaked at each camera opening), on any GPU (skipped without one).
    #[test]
    fn readers_share_one_device() {
        let Ok(a) = EyeReader::new(None) else {
            eprintln!("no Direct3D 11 device here: skipped");
            return;
        };
        let b = std::thread::spawn(|| EyeReader::new(None).map(|r| r.device.as_raw() as usize)).join().unwrap().unwrap();
        assert_eq!(a.device.as_raw() as usize, b, "one device, from any thread");
        drop(a);
        let c = EyeReader::new(None).unwrap();
        assert_eq!(c.device.as_raw() as usize, b, "and again after a reader went");
    }
    use std::sync::atomic::{AtomicUsize,Ordering};
    static RELEASES:AtomicUsize=AtomicUsize::new(0);
    #[test]
    fn eye_mirror_streams_survive_reads_and_release_before_client_teardown() {
        unsafe extern "system" fn release(raw:*mut c_void) {assert!([1,2].contains(&(raw as usize)));RELEASES.fetch_add(1,Ordering::SeqCst);}
        let mut table=[0usize;37];table[36]=release as *const () as usize;
        let source=MirrorSource::test_table(table.as_ptr());
        let acquisitions=AtomicUsize::new(0);RELEASES.store(0,Ordering::SeqCst);
        {
            let mut mirrors=MirrorViews::default();
            for _ in 0..200 {for eye in [Eye::Left,Eye::Right] {
                let raw=mirrors.get(source,eye,||{acquisitions.fetch_add(1,Ordering::SeqCst);Ok((eye as usize+1) as *mut c_void)}).unwrap();
                assert_eq!(raw as usize,eye as usize+1);
            }}
            assert_eq!(acquisitions.load(Ordering::SeqCst),2,"one continuous SteamVR stream per eye, not a new stream per look");
            assert_eq!(RELEASES.load(Ordering::SeqCst),0,"do not end either stream between frames");
        }
        assert_eq!(RELEASES.load(Ordering::SeqCst),2,"release both while the borrowed compositor table is alive");
    }
}
