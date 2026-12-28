//! What Windows shows behind a see-through window (batch 1260): the desktop, blurred by as much as was asked for.
//!
//! **Which of its blurs.** Windows' own materials (`DWMWA_SYSTEMBACKDROP_TYPE`: Mica, acrylic) have no amount, and are one grey where the
//! window is not the one in front; the older accent policy is no public interface and has one amount too, as has the
//! brush made of it (`CreateHostBackdropBrush`, with `DWMWA_USE_HOSTBACKDROPBRUSH`): the edge of a white square is 76 pixels wide in
//! all three (measured on Windows 11 22631). A `Windows.UI.Composition` tree of our own under the window's pictures, with a
//! `CreateBackdropBrush` through Direct2D's gaussian blur, has any amount, from none (the edge stays one pixel) up, in front or
//! not. All of it is public (Windows 10 1803 and later), and Windows draws it: this process never has a pixel of what is behind.
//!
//! **A thread of its own**: what is changed in such a tree is shown when its thread goes back to its messages, and the window's own is busy
//! starting a GPU when the window first shows. The desktop and the ground's colour are there from that moment ([`Behind::start`]'s
//! `tint`); once the window has drawn, its own ground takes the colour's place ([`Behind::drawn`]).

use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Mutex;
use std::time::Duration;
use windows::core::{h, implement, Interface as _, Result, GUID, HSTRING, PCWSTR};
use windows::Foundation::{IPropertyValue, PropertyValue};
use windows::Graphics::Effects::{IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectSource_Impl, IGraphicsEffect_Impl};
use windows::Win32::Foundation::{E_BOUNDS, E_FAIL, E_INVALIDARG, HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::System::WinRT::Graphics::Direct2D::{IGraphicsEffectD2D1Interop, IGraphicsEffectD2D1Interop_Impl, GRAPHICS_EFFECT_PROPERTY_MAPPING, GRAPHICS_EFFECT_PROPERTY_MAPPING_DIRECT};
use windows::Win32::System::WinRT::{CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT};
use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, GetMessageW, PostThreadMessageW, MSG, WM_APP};
use windows::UI::Composition::{CompositionEffectBrush, CompositionEffectSourceParameter, Compositor, Desktop::DesktopWindowTarget, SpriteVisual};
use windows::UI::Color;
use windows_collections::IIterable;
use windows_future::AsyncActionCompletedHandler;
use windows_numerics::Vector2;

/// How long the window's start waits for it at most: it shows without a blur rather than late.
const WITHIN: Duration = Duration::from_millis(700);

enum Say {
    Look { on: bool, blur: f32 },
    Drawn,
}

/// The tree under a window, on its thread, as long as the process.
pub struct Behind {
    say: Sender<Say>,
    thread: u32,
}

impl Behind {
    /// Under `hwnd` from now on: the desktop blurred by `blur` (a gaussian's sigma, in pixels), and over it `tint` (alpha last) until the window has
    /// drawn. Back once Windows has it.
    pub fn start(hwnd: isize, on: bool, blur: f32, tint: Option<[u8; 4]>) -> Result<Self> {
        let (say, said) = channel();
        let (ready, made) = channel::<Result<u32>>();
        std::thread::Builder::new().name("behind-the-window".into()).spawn(move || run(hwnd, on, blur, tint, &said, ready)).map_err(|_| E_FAIL)?;
        let thread = made.recv_timeout(WITHIN).map_err(|_| E_FAIL)??;
        Ok(Self { say, thread })
    }

    pub fn look(&self, on: bool, blur: f32) {
        self.tell(Say::Look { on, blur });
    }

    /// The window has drawn its own ground.
    pub fn drawn(&self) {
        self.tell(Say::Drawn);
    }

    fn tell(&self, what: Say) {
        // SAFETY: a message to a thread of ours, which has its queue since it answered `start`.
        if self.say.send(what).is_ok() {
            let _ = unsafe { PostThreadMessageW(self.thread, WM_APP, WPARAM(0), LPARAM(0)) };
        }
    }
}

/// The blur's amount among the brush's properties.
const AMOUNT: &HSTRING = h!("Blur.BlurAmount");

struct Tree {
    /// (The tree is there as long as this.)
    _target: DesktopWindowTarget,
    desktop: SpriteVisual,
    blur: CompositionEffectBrush,
    tint: Option<SpriteVisual>,
}

impl Tree {
    fn new(compositor: &Compositor, hwnd: isize, tint: Option<[u8; 4]>) -> Result<Self> {
        let whole = |v: &SpriteVisual| v.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 });
        let interop: ICompositorDesktopInterop = compositor.cast()?;
        // SAFETY: the process' own window. Under the window's pictures, which go to its other tree (`wgpu::hal::dx12::leave_room_behind`).
        let target = unsafe { interop.CreateDesktopWindowTarget(HWND(hwnd as *mut _), false)? };
        let effect: IGraphicsEffect = Gaussian { source: CompositionEffectSourceParameter::Create(h!("Desktop"))?.cast()?, name: Mutex::new(h!("Blur").clone()) }.into(); // i18n: not shown (a name inside Windows' effect)
        let names = IIterable::<HSTRING>::from(vec![AMOUNT.clone()]);
        let blur = compositor.CreateEffectFactoryWithProperties(&effect, &names)?.CreateBrush()?;
        blur.SetSourceParameter(h!("Desktop"), &compositor.CreateBackdropBrush()?)?; // i18n: not shown (a name inside Windows' effect)
        let desktop = compositor.CreateSpriteVisual()?;
        whole(&desktop)?;
        desktop.SetBrush(&blur)?;
        let root = compositor.CreateContainerVisual()?;
        root.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
        root.Children()?.InsertAtTop(&desktop)?;
        let tint = match tint {
            Some([r, g, b, a]) => {
                let v = compositor.CreateSpriteVisual()?;
                whole(&v)?;
                v.SetBrush(&compositor.CreateColorBrushWithColor(Color { A: a, R: r, G: g, B: b })?)?;
                root.Children()?.InsertAtTop(&v)?;
                Some(v)
            }
            None => None,
        };
        target.SetRoot(&root)?;
        Ok(Self { _target: target, desktop, blur, tint })
    }

    /// Without a blur there is nothing to draw: the window itself lets the desktop through.
    fn look(&self, on: bool, blur: f32) -> Result<()> {
        let blurs = on && blur >= 0.5;
        if blurs {
            self.blur.Properties()?.InsertScalar(AMOUNT, blur.min(250.0))?;
        }
        self.desktop.SetIsVisible(blurs)
    }
}

fn run(hwnd: isize, on: bool, blur: f32, tint: Option<[u8; 4]>, said: &Receiver<Say>, ready: Sender<Result<u32>>) {
    let options = DispatcherQueueOptions { dwSize: std::mem::size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
    // SAFETY: this thread's own, which goes to its messages below.
    let made = unsafe { CreateDispatcherQueueController(options) }.and_then(|queue| {
        let compositor = Compositor::new()?;
        let tree = Tree::new(&compositor, hwnd, tint)?;
        tree.look(on, blur)?;
        Ok((queue, compositor, tree))
    });
    let (_queue, compositor, mut tree) = match made {
        Ok(made) => made,
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    };
    // SAFETY: a query.
    let thread = unsafe { GetCurrentThreadId() };
    // (An older Windows does not say when: then it is there with its next picture.)
    let told = compositor.RequestCommitAsync().and_then(|shown| {
        let ready = ready.clone();
        shown.SetCompleted(&AsyncActionCompletedHandler::new(move |_, _| {
            let _ = ready.send(Ok(thread));
            Ok(())
        }))
    });
    if told.is_err() {
        let _ = ready.send(Ok(thread));
    }
    drop(ready);
    let mut m = MSG::default();
    // SAFETY: this thread's messages.
    while unsafe { GetMessageW(&mut m, None, 0, 0) }.0 > 0 {
        while let Ok(what) = said.try_recv() {
            let done = match what {
                Say::Look { on, blur } => tree.look(on, blur),
                Say::Drawn => tree.tint.take().map_or(Ok(()), |tint| tint.SetIsVisible(false)),
            };
            if let Err(e) = done {
                log_warn!("what is behind the window could not be changed: {e}", e = e);
            }
        }
        // SAFETY: the message just taken.
        unsafe { DispatchMessageW(&m) };
    }
}

/// Direct2D's gaussian blur as the compositor takes an effect: what it is, its three properties and what it is of.
#[implement(IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectD2D1Interop)]
struct Gaussian {
    source: IGraphicsEffectSource,
    name: Mutex<HSTRING>,
}

impl IGraphicsEffectSource_Impl for Gaussian_Impl {}

impl IGraphicsEffect_Impl for Gaussian_Impl {
    fn Name(&self) -> Result<HSTRING> {
        Ok(self.name.lock().unwrap_or_else(|e| e.into_inner()).clone())
    }

    fn SetName(&self, name: &HSTRING) -> Result<()> {
        *self.name.lock().unwrap_or_else(|e| e.into_inner()) = name.clone();
        Ok(())
    }
}

impl IGraphicsEffectD2D1Interop_Impl for Gaussian_Impl {
    fn GetEffectId(&self) -> Result<GUID> {
        // CLSID_D2D1GaussianBlur
        Ok(GUID::from_u128(0x1feb6d69_2fe6_4ac9_8c58_1d7f93e7a6a5))
    }

    fn GetNamedPropertyMapping(&self, name: &PCWSTR, index: *mut u32, mapping: *mut GRAPHICS_EFFECT_PROPERTY_MAPPING) -> Result<()> {
        // SAFETY: the compositor's own string and places to answer in.
        unsafe {
            if name.to_string().is_ok_and(|n| n == "BlurAmount") {
                *index = 0;
                *mapping = GRAPHICS_EFFECT_PROPERTY_MAPPING_DIRECT;
                return Ok(());
            }
        }
        Err(E_INVALIDARG.into())
    }

    fn GetPropertyCount(&self) -> Result<u32> {
        Ok(3)
    }

    fn GetProperty(&self, index: u32) -> Result<IPropertyValue> {
        match index {
            // Its sigma, until one is set; balanced; the window's edge is no edge of the blur.
            0 => PropertyValue::CreateSingle(20.0)?.cast(),
            1 | 2 => PropertyValue::CreateUInt32(1)?.cast(),
            _ => Err(E_BOUNDS.into()),
        }
    }

    fn GetSource(&self, _: u32) -> Result<IGraphicsEffectSource> {
        Ok(self.source.clone())
    }

    fn GetSourceCount(&self) -> Result<u32> {
        Ok(1)
    }
}
