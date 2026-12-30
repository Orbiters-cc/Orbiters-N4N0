//! The computer's screen as moving pictures for SteamVR: Windows Graphics Capture of a monitor or a window, on the overlay's own graphics device, each
//! new picture copied once on the graphics card into a texture SteamVR reads itself ([`orbiters_openvr::stream`]). It is asked for a
//! picture in the overlay's own turns: no wait, nothing through the processor. Only its start is on a thread of its own ([`Opening`]):
//! Windows takes its time over it, and the menus and lasers stood still meanwhile (2026-12-27). Windows that forbid capture come black.

use super::desk::Place;
use super::source::{self, Source};
use crate::overlay::Presenter;
use orbiters_core::app_log::Fault;
use orbiters_openvr::{self as vr, stream::Stream};
use std::time::{Duration, Instant};
use windows::core::Interface;
use windows::Foundation::TypedEventHandler;
use windows::Graphics::Capture::{Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::System::WinRT::Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;

/// Not looked at for this long, the capture ends; its last picture stays.
const UNSEEN: Duration = Duration::from_secs(2);
/// No new picture for this long: only the texture that shows is kept.
const STILL: Duration = Duration::from_secs(2);
/// A capture that failed is tried again after this long.
const AGAIN: Duration = Duration::from_secs(2);
/// The monitor's place is asked again this often (its resolution, its place beside the others).
const PLACED: Duration = Duration::from_millis(500);
const FORMAT: DirectXPixelFormat = DirectXPixelFormat::B8G8R8A8UIntNormalized;
/// Pictures Windows may hold for us: the one being copied and the next.
const BUFFERS: i32 = 2;

/// A capture going on.
struct Session {
    context: ID3D11DeviceContext,
    winrt: IDirect3DDevice,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    item: GraphicsCaptureItem,
    size: SizeInt32,
    /// What is captured went (its monitor was unplugged): said on a thread of Windows'.
    gone: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Session {
    fn open(device: &ID3D11Device, context: &ID3D11DeviceContext, shown: Source) -> Result<Self, Fault> {
        if !super::stand_in::allows(shown) {
            return Err(Fault { what: "the VR sandbox shows its own window only", code: None }); // i18n: not shown (a log's words)
        }
        crate::hold_the_mta();
        let said = |what: &'static str| move |e: windows::core::Error| Fault { what, code: Some(i64::from(e.code().0 as u32)) };
        let dxgi: IDXGIDevice = device.cast().map_err(said("DXGI"))?;
        // SAFETY: the DXGI device is alive for the call.
        let winrt: IDirect3DDevice = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi) }.and_then(|d| d.cast()).map_err(said("device"))?;
        let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>().map_err(said("capture"))?;
        // SAFETY: a monitor's or a window's handle; one that is gone only fails.
        let item: GraphicsCaptureItem = unsafe {
            match shown {
                Source::Main => interop.CreateForMonitor(HMONITOR(source::main_monitor() as *mut _)),
                Source::Monitor(m) => interop.CreateForMonitor(HMONITOR(m as *mut _)),
                Source::Window(w) => interop.CreateForWindow(HWND(w as *mut _)),
            }
        }
        .map_err(said("source"))?;
        let size = item.Size().map_err(said("size"))?;
        let gone = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let heard = gone.clone();
        let _ = item.Closed(&TypedEventHandler::new(move |_, _| {
            heard.store(true, std::sync::atomic::Ordering::Relaxed);
            Ok(())
        }));
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&winrt, FORMAT, BUFFERS, size).map_err(said("frames"))?;
        let session = pool.CreateCaptureSession(&item).map_err(said("session"))?;
        // Refused where Windows does not know them yet: the pointer shows anyway, and Windows 10 may draw its yellow border.
        let _ = session.SetIsCursorCaptureEnabled(true);
        let _ = session.SetIsBorderRequired(false);
        session.StartCapture().map_err(said("start"))?;
        Ok(Self { context: context.clone(), winrt, pool, session, item, size, gone })
    }

    fn gone(&self) -> bool {
        self.gone.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// The newest picture since the last one asked for.
    fn newest(&mut self) -> Result<Option<(Direct3D11CaptureFrame, ID3D11Texture2D, u32, u32)>, Fault> {
        let mut newest = None;
        while let Ok(frame) = self.pool.TryGetNextFrame() {
            newest = Some(frame);
        }
        let Some(frame) = newest else { return Ok(None) };
        let said = |e: windows::core::Error| Fault { what: "a picture", code: Some(i64::from(e.code().0 as u32)) }; // i18n: not shown (a log's line)
        let content = frame.ContentSize().map_err(said)?;
        if content != self.size && content.Width > 0 && content.Height > 0 {
            // Another resolution: the next picture has its size.
            drop(frame);
            self.pool.Recreate(&self.winrt, FORMAT, BUFFERS, content).map_err(said)?;
            self.size = content;
            return Ok(None);
        }
        let access: IDirect3DDxgiInterfaceAccess = frame.Surface().and_then(|s| s.cast()).map_err(said)?;
        // SAFETY: the surface is a Direct3D 11 texture, as the pool was made for.
        let texture: ID3D11Texture2D = unsafe { access.GetInterface() }.map_err(said)?;
        Ok(Some((frame, texture, content.Width as u32, content.Height as u32)))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
        // The capture's own textures go with it, at the context's next flush.
        // SAFETY: a live context.
        unsafe { self.context.Flush() };
        let _ = &self.item;
    }
}

/// A capture being started beside the overlay's loop, and since when.
struct Opening {
    came: std::sync::mpsc::Receiver<Opened>,
    since: Instant,
}

/// What it came to, for the loop to take over.
struct Opened(Result<Session, Fault>);
// SAFETY: Windows' capture objects are free threaded (`CreateFreeThreaded`), and the device is the overlay's shared one, its context protected for
// several threads (`orbiters_openvr::mirror`). The starting thread gives them away whole and keeps nothing.
unsafe impl Send for Opened {}

/// The device a capture is started on.
struct On(ID3D11Device, ID3D11DeviceContext);
// SAFETY: as [`Opened`].
unsafe impl Send for On {}

impl Opening {
    fn start(device: ID3D11Device, context: ID3D11DeviceContext, shown: Source, now: Instant) -> Result<Self, Fault> {
        let (tell, came) = std::sync::mpsc::channel();
        let on = On(device, context);
        std::thread::Builder::new()
            .name("computer-screen".into())
            .spawn(move || {
                let on = on;
                // Nobody waits for it any more (closed, another source): it ends here with what it opened.
                let _ = tell.send(Opened(Session::open(&on.0, &on.1, shown)));
            })
            .map_err(|e| Fault { what: "its thread", code: e.raw_os_error().map(i64::from) })?; // i18n: not shown (a log's words)
        Ok(Self { came, since: now })
    }

    /// What it came to, once it did.
    fn done(&self) -> Option<Result<Session, Fault>> {
        use std::sync::mpsc::TryRecvError;
        match self.came.try_recv() {
            Ok(opened) => Some(opened.0),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(Fault { what: "its start ended", code: None })), // i18n: not shown (a log's words)
        }
    }
}

/// The screen's pictures, on their way to an overlay.
#[derive(Default)]
pub struct Feed {
    session: Option<Session>,
    opening: Option<Opening>,
    stream: Option<Stream>,
    source: Source,
    /// The main monitor as captured: another may become it.
    main: isize,
    place: Option<Place>,
    placed: Option<Instant>,
    /// SteamVR's frame the last picture went in: one a frame is all that can be seen.
    frame: Option<u32>,
    seen: Option<Instant>,
    came: Option<Instant>,
    failed: Option<Instant>,
    /// Pictures handed over, ever.
    pictures: u64,
    /// Textures of the presenter's device were let go of, and it is not told yet.
    released: bool,
}

impl Feed {
    /// What shows.
    pub fn source(&self) -> Source {
        self.source
    }

    /// Another monitor or window is to show: what shows now stays until its first picture.
    pub fn show(&mut self, source: Source) {
        if self.source != source {
            self.source = source;
            self.end();
            (self.placed, self.failed, self.frame, self.place) = (None, None, None, None);
        }
    }

    /// The capture ends.
    fn end(&mut self) {
        self.released |= self.opening.take().is_some();
        self.released |= self.session.take().is_some();
    }

    /// Where on the desktop what shows is.
    pub fn place(&self) -> Option<Place> {
        self.place
    }

    /// The overlay has a picture.
    pub fn shown(&self) -> bool {
        self.stream.as_ref().is_some_and(Stream::shown)
    }

    /// The picture that shows, to be copied from: nothing writes to it as long as no turn is taken ([`Feed::turn`]).
    pub(super) fn last(&self) -> Option<&ID3D11Texture2D> {
        self.stream.as_ref().and_then(Stream::last)
    }

    /// A made picture of `px` pixels is what shows, and no capture is begun.
    #[cfg(test)]
    pub(super) fn lend(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, handle: vr::OverlayHandle, px: [u32; 2]) {
        use windows::Win32::Graphics::Direct3D11::{D3D11_BIND_SHADER_RESOURCE, D3D11_SUBRESOURCE_DATA, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT};
        use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
        let (device, context) = presenter.d3d11().unwrap();
        let desc = D3D11_TEXTURE2D_DESC { Width: px[0], Height: px[1], MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32, ..Default::default() };
        let pixels: Vec<u8> = (0..px[0] * px[1]).flat_map(|k| if k % px[0] < px[0] / 2 { [40u8, 60, 240, 255] } else { [240, 90, 40, 255] }).collect();
        let data = D3D11_SUBRESOURCE_DATA { pSysMem: pixels.as_ptr().cast(), SysMemPitch: px[0] * 4, SysMemSlicePitch: 0 };
        let mut picture = None;
        // SAFETY: a valid description, and as many pixels as it says.
        unsafe { device.CreateTexture2D(&desc, Some(&data), Some(&mut picture)) }.unwrap();
        let mut stream = Stream::new(device, context);
        let began = Instant::now();
        assert!(stream.put(overlay, &picture.unwrap(), px[0], px[1], began).unwrap());
        while !stream.shown() {
            assert!(began.elapsed() < Duration::from_secs(5), "the card never made it");
            stream.settle(overlay, handle, Instant::now()).unwrap();
        }
        self.stream = Some(stream);
    }

    /// It could not be captured, as of the last try.
    pub fn failing(&self) -> bool {
        self.failed.is_some()
    }

    /// Pictures handed over, ever, and the textures held for them now.
    pub fn counts(&self) -> (u64, usize) {
        (self.pictures, self.stream.as_ref().map_or(0, Stream::held))
    }

    /// A capture goes on.
    pub fn going(&self) -> bool {
        self.session.is_some()
    }

    /// One turn: the newest picture goes to `handle` while the screen is `seen`.
    pub(in crate::overlay) fn turn(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, handle: vr::OverlayHandle, seen: bool, now: Instant) {
        if std::mem::take(&mut self.released) {
            presenter.released();
        }
        if seen {
            self.seen = Some(now);
        } else if (self.session.is_some() || self.opening.is_some()) && self.seen.is_none_or(|at| now.duration_since(at) >= UNSEEN) {
            self.end();
        }
        if let Some(stream) = self.stream.as_mut() {
            if let Err(e) = stream.settle(overlay, handle, now) {
                return self.fail(e, now);
            }
            stream.trim(overlay, self.came.is_none_or(|at| now.duration_since(at) >= STILL), now);
        }
        if !seen || self.failed.is_some_and(|at| now.duration_since(at) < AGAIN) {
            return;
        }
        if self.placed.is_none_or(|at| now.duration_since(at) >= PLACED) {
            self.placed = Some(now);
            // What was shown is gone (a window closed, a monitor unplugged): the main monitor, as when it opened.
            if !source::there(self.source) {
                self.show(Source::Main);
                self.placed = Some(now);
            }
            let main = source::main_monitor();
            if self.source == Source::Main && std::mem::replace(&mut self.main, main) != main {
                self.end();
            }
            self.place = source::place(self.source);
        }
        if self.session.as_ref().is_some_and(Session::gone) {
            self.end();
            self.placed = None;
            return;
        }
        if self.session.is_none() {
            let Some((device, context)) = presenter.d3d11() else { return };
            let Some(opening) = &self.opening else {
                match Opening::start(device, context, self.source, now) {
                    Ok(opening) => self.opening = Some(opening),
                    Err(e) => self.fail(e, now),
                }
                return;
            };
            let Some(opened) = opening.done() else { return };
            let took = now.duration_since(opening.since);
            self.opening = None;
            match opened {
                Ok(session) => {
                    crate::overlay::vr_log::line(&format!("computer screen: its capture started in {} ms", took.as_millis())); // i18n: not shown (a log's line)
                    self.session = Some(session);
                    self.failed = None;
                    // Its stream stays, with the picture that shows, unless the device is another one.
                    if self.stream.as_ref().is_none_or(|s| !s.on(&device)) {
                        self.stream = Some(Stream::new(device, context));
                    }
                }
                Err(e) => return self.fail(e, now),
            }
        }
        let (Some(session), Some(stream)) = (self.session.as_mut(), self.stream.as_mut()) else { return };
        let frame = overlay.frame();
        if (frame.is_some() && frame == self.frame) || !stream.room(overlay, now) {
            return;
        }
        let put = match session.newest() {
            Ok(Some((_kept, texture, width, height))) => stream.put(overlay, &texture, width, height, now),
            Ok(None) => return,
            Err(e) => Err(e),
        };
        match put {
            Ok(_) => {
                self.pictures += 1;
                self.frame = frame;
                self.came = Some(now);
            }
            Err(e) => self.fail(e, now),
        }
    }

    fn fail(&mut self, why: Fault, now: Instant) {
        if self.failed.is_none() {
            log_warn!("the computer's screen in VR: {e}", e = why); // i18n: not shown (a log's line)
        }
        self.failed = Some(now);
        self.end();
        self.released |= self.stream.take().is_some();
    }
}
