//! VRChat's frames on the desktop, a second at a time, for the flows that start by a low frame rate or a freeze (batch 1239): Windows says each
//! new picture of VRChat's window as it composes the screen (Windows Graphics Capture). Of the picture a corner of 16 pixels is handed over, and
//! nothing is read of it. So a rate above the screen's own is seen as the screen's, which no flow minds: it is the low ones that matter.

use super::Gpu;
use orbiters_core::locks::*;
use orbiters_n4n0_core::senses::{Meter, Second};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Foundation::TypedEventHandler;
use windows::Graphics::Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession};
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;

const CORNER: SizeInt32 = SizeInt32 { Width: 16, Height: 16 };
/// A window whose pictures cannot be had is asked again after this.
const AGAIN: Duration = Duration::from_secs(10);

struct Follow {
    window: isize,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    arrived: i64,
    meter: Arc<Mutex<Meter>>,
}

impl Follow {
    fn new(window: HWND) -> Result<Self, String> {
        let said = |step: &str| { let step = step.to_string(); move |e: windows::core::Error| format!("{step} ({:#010X})", e.code().0) }; // i18n: not shown (the log)
        let gpu = Gpu::new().map_err(|e| e.to_string())?;
        let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>().map_err(said("capture"))?; // i18n: not shown (the log)
        // SAFETY: a window handle; asking for one that is gone only fails.
        let item: GraphicsCaptureItem = unsafe { interop.CreateForWindow(window) }.map_err(said("window"))?; // i18n: not shown (the log)
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&gpu.winrt, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, CORNER).map_err(said("frames"))?; // i18n: not shown (the log)
        let meter = Arc::new(Mutex::new(Meter::default()));
        let counted = meter.clone();
        let arrived = pool
            .FrameArrived(&TypedEventHandler::new(move |pool: windows::core::Ref<'_, Direct3D11CaptureFramePool>, _| {
                if let Some(pool) = pool.as_ref() {
                    while let Ok(frame) = pool.TryGetNextFrame() {
                        // When Windows composed it, by its performance counter; how late this thread is told says nothing of VRChat.
                        if let Ok(at) = frame.SystemRelativeTime() {
                            counted.locked().frame(at.Duration as f64 / 1e7);
                        }
                        let _ = frame.Close();
                    }
                }
                Ok(())
            }))
            .map_err(said("arrivals"))?; // i18n: not shown (the log)
        let session = pool.CreateCaptureSession(&item).map_err(said("session"))?; // i18n: not shown (the log)
        let _ = session.SetIsCursorCaptureEnabled(false);
        let _ = session.SetIsBorderRequired(false);
        session.StartCapture().map_err(said("start"))?; // i18n: not shown (the log)
        Ok(Self { window: window.0 as isize, pool, session, arrived, meter })
    }
}

impl Drop for Follow {
    fn drop(&mut self) {
        let _ = self.pool.RemoveFrameArrived(self.arrived);
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

#[derive(Default)]
pub(super) struct Pace {
    follow: Option<Follow>,
    failed: Option<Instant>,
}

impl Pace {
    /// `window`: VRChat's, on the screen, while its frames are wanted; its last second once it is over.
    pub(super) fn turn(&mut self, window: Option<HWND>) -> Option<Second> {
        let Some(window) = window else {
            self.follow = None;
            return None;
        };
        if self.follow.as_ref().is_none_or(|f| f.window != window.0 as isize) {
            self.follow = None;
            if self.failed.is_some_and(|t| t.elapsed() < AGAIN) {
                return None;
            }
            match Follow::new(window) {
                Ok(f) => (self.follow, self.failed) = (Some(f), None),
                Err(e) => {
                    if self.failed.replace(Instant::now()).is_none() {
                        orbiters_core::log_warn!("VRChat's frames cannot be counted on the desktop: {e}", e = e); // i18n: not shown (the log)
                    }
                    return None;
                }
            }
        }
        let f = self.follow.as_ref()?;
        // The first picture starts the count: a window that shows nothing new yet is no freeze.
        f.meter.locked().take(counter_s())
    }
}

/// Windows' performance counter in seconds, which [`Direct3D11CaptureFrame::SystemRelativeTime`] is on.
///
/// [`Direct3D11CaptureFrame::SystemRelativeTime`]: windows::Graphics::Capture::Direct3D11CaptureFrame::SystemRelativeTime
fn counter_s() -> f64 {
    let (mut now, mut per_s) = (0i64, 0i64);
    // SAFETY: the outputs are valid; neither fails on any Windows this runs on.
    unsafe {
        let _ = windows::Win32::System::Performance::QueryPerformanceCounter(&mut now);
        let _ = windows::Win32::System::Performance::QueryPerformanceFrequency(&mut per_s);
    }
    now as f64 / per_s.max(1) as f64
}
