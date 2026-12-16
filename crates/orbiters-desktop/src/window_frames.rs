use windows::core::{w, Interface};
use windows::Graphics::Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Foundation::{HMODULE, HWND, POINT, RECT};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::WinRT::Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetClientRect, GetWindowRect, IsWindow};

pub struct Frames {
    window: HWND,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    winrt: IDirect3DDevice,
    pool: Direct3D11CaptureFramePool,
    _session: GraphicsCaptureSession,
    _item: GraphicsCaptureItem,
    size: (i32, i32),
    staging: Option<(ID3D11Texture2D, u32, u32)>,
    pixels: Vec<u8>,
    pub captured_ns: u64,
}

impl Frames {
    pub fn open() -> Result<Self, String> {
        Self::open_on(None)
    }

    pub fn open_on(shared: Option<(ID3D11Device, ID3D11DeviceContext)>) -> Result<Self, String> {
        // This thread joins no apartment: its capture lives in the process's MTA, held for as long as the process.
        crate::hold_the_mta();
        let text = |what: &str, e: windows::core::Error| format!("{what}: {}", e.message());
        // SAFETY: a plain query by name.
        let window = unsafe { FindWindowW(w!("UnityWndClass"), w!("VRChat")) }.map_err(|e| text("no VRChat window", e))?; // i18n: not shown (only printed to the log, with `camera panel:`)
        let (device, context) = if let Some(pair) = shared {
            pair
        } else {
            let (mut device, mut context): (Option<ID3D11Device>, Option<ID3D11DeviceContext>) = (None, None);
            // SAFETY: the outputs are valid.
            unsafe { D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context)) }.map_err(|e| text("Direct3D", e))?;
            (device.ok_or("no Direct3D device")?, context.ok_or("no Direct3D context")?) // i18n: not shown (only printed to the log, with `camera panel:`)
        };
        let dxgi: IDXGIDevice = device.cast().map_err(|e| text("DXGI", e))?;
        // SAFETY: the DXGI device is alive for the call.
        let winrt: IDirect3DDevice = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi) }.and_then(|d| d.cast()).map_err(|e| text("device", e))?;
        let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>().map_err(|e| text("capture item", e))?; // i18n: not shown (only printed to the log, with `camera panel:`)
        // SAFETY: a window handle; one that is gone only fails.
        let item: GraphicsCaptureItem = unsafe { interop.CreateForWindow(window) }.map_err(|e| text("capture item", e))?; // i18n: not shown (only printed to the log, with `camera panel:`)
        let size = item.Size().map_err(|e| text("size", e))?;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&winrt, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, size).map_err(|e| text("frames", e))?;
        let session = pool.CreateCaptureSession(&item).map_err(|e| text("session", e))?;
        let _ = session.SetIsCursorCaptureEnabled(false);
        let _ = session.SetIsBorderRequired(false);
        session.StartCapture().map_err(|e| text("start", e))?;
        Ok(Self { window, device, context, winrt, pool, _session: session, _item: item, size: (size.Width, size.Height), staging: None, pixels: Vec::new(), captured_ns: 0 })
    }

    pub fn alive(&self) -> bool {
        // SAFETY: a plain query.
        unsafe { IsWindow(Some(self.window)) }.as_bool()
    }

    /// The newest frame's pixels: them, its size, their stride, where the game's area starts in them, and how large that is.
    pub fn next(&mut self) -> Option<(&[u8], u32, u32, usize, u32, u32, [u32; 2])> {
        self.next_since(0).map(|(_, frame)| frame)
    }

    /// A low-frequency reader may wake up with old frames still in the pool.
    /// Reject those before copying a full texture to the CPU.
    pub fn next_since(&mut self, earliest_ns: u64) -> Option<(u64, (&[u8], u32, u32, usize, u32, u32, [u32; 2]))> {
        // SAFETY: a window-state query only. A destroyed window yields no frame.
        if earliest_ns > 0 && unsafe { windows::Win32::UI::WindowsAndMessaging::IsIconic(self.window) }.as_bool() {
            return None;
        }
        let mut newest = None;
        while let Ok(frame) = self.pool.TryGetNextFrame() {
            newest = Some(frame);
        }
        let frame = newest?;
        self.captured_ns = frame.SystemRelativeTime().ok().map_or(0, |time| orbiters_core::clock::from_qpc_100ns(time.Duration.max(0) as u64));
        if self.captured_ns < earliest_ns {
            return None;
        }
        let content = frame.ContentSize().ok()?;
        if (content.Width, content.Height) != self.size {
            if self.pool.Recreate(&self.winrt, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, content).is_ok() {
                self.size = (content.Width, content.Height);
            }
            return None;
        }
        let access: IDirect3DDxgiInterfaceAccess = frame.Surface().ok()?.cast().ok()?;
        // SAFETY: the surface is a Direct3D 11 texture, as the pool was made for.
        let texture: ID3D11Texture2D = unsafe { access.GetInterface() }.ok()?;
        let (width, height) = (content.Width as u32, content.Height as u32);
        let staging = self.staging_for(width, height)?;
        // SAFETY: both textures are this device's and of one format; the box is the frame's; it is unmapped before anything else happens to it.
        let stride = unsafe {
            let region = D3D11_BOX { left: 0, top: 0, front: 0, right: width, bottom: height, back: 1 };
            self.context.CopySubresourceRegion(&staging, 0, 0, 0, 0, &texture, 0, Some(&region));
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            let wait = orbiters_core::frame_progress::doing(orbiters_core::frame_progress::Work::GpuMap);
            self.context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped)).ok()?;
            drop(wait);
            let pitch = mapped.RowPitch;
            self.pixels.clear();
            self.pixels.extend_from_slice(std::slice::from_raw_parts(mapped.pData as *const u8, (pitch * height) as usize));
            self.context.Unmap(&staging, 0);
            pitch as usize
        };
        let (mut outer, mut client, mut corner) = (RECT::default(), RECT::default(), POINT::default());
        // SAFETY: plain queries with valid outputs.
        unsafe {
            GetWindowRect(self.window, &mut outer).ok()?;
            GetClientRect(self.window, &mut client).ok()?;
            let _ = ClientToScreen(self.window, &mut corner);
        }
        let (left, top) = ((corner.x - outer.left).max(0) as u32, (corner.y - outer.top).max(0) as u32);
        let area = [(client.right - client.left).max(0) as u32, (client.bottom - client.top).max(0) as u32];
        let area = [area[0].min(width.saturating_sub(left)), area[1].min(height.saturating_sub(top))];
        Some((self.captured_ns, (&self.pixels, width, height, stride, left, top, area)))
    }

    fn staging_for(&mut self, width: u32, height: u32) -> Option<ID3D11Texture2D> {
        if let Some((t, w, h)) = &self.staging {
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
        unsafe { self.device.CreateTexture2D(&description, None, Some(&mut staging)) }.ok()?;
        let staging = staging?;
        self.staging = Some((staging.clone(), width, height));
        Some(staging)
    }
}
