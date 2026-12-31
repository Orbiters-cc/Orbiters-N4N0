//! What is behind a card, blurred, live, in the card's own shape.
//!
//! **Which of Windows' blurs** (as measured for the window, `see_through/behind.rs`): its materials (Mica, acrylic) and the host backdrop brush
//! have one amount, no shape but a window's own corners, and turn into one grey where the window is not the one in front, which a card
//! never is. A swap chain of ours could not see what is behind it without a capture of the screen, and keeps a graphics device in
//! this process. So a `Windows.UI.Composition` tree under the card's words: Windows' own compositor blurs what lies behind and draws it, by
//! any amount, through the curve of [`super::tone`], cut to any outline. No pixel of the screen comes to this process, no graphics device is
//! made here, nothing is asked for while nothing changes: a video playing behind the card plays on in its blur.
//!
//! The tree is of the thread that shows the cards and goes with the last of them.

use super::tone::Tone;
use egui::Pos2;
use orbiters_core::locks::Locked as _;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::core::{h, implement, s, w, Interface as _, Result, GUID, HRESULT, HSTRING, PCWSTR};
use windows::Foundation::{IPropertyValue, PropertyValue};
use windows::Graphics::Effects::{IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectSource_Impl, IGraphicsEffect_Impl};
use windows::Graphics::{IGeometrySource2D, IGeometrySource2D_Impl};
use windows::System::DispatcherQueueController;
use windows::Win32::Foundation::{E_BOUNDS, E_FAIL, E_INVALIDARG, HWND};
use windows::Win32::Graphics::Direct2D::Common::{D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED};
use windows::Win32::Graphics::Direct2D::{CLSID_D2D1GammaTransfer, CLSID_D2D1GaussianBlur, CLSID_D2D1Saturation, ID2D1Factory, ID2D1Geometry, D2D1_FACTORY_OPTIONS, D2D1_FACTORY_TYPE, D2D1_FACTORY_TYPE_MULTI_THREADED};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::System::WinRT::Graphics::Direct2D::{IGeometrySource2DInterop, IGeometrySource2DInterop_Impl, IGraphicsEffectD2D1Interop, IGraphicsEffectD2D1Interop_Impl, GRAPHICS_EFFECT_PROPERTY_MAPPING};
use windows::Win32::System::WinRT::{CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT};
use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, PeekMessageW, MSG, PM_REMOVE};
use windows::UI::Color;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{CompositionEffectSourceParameter, CompositionPath, CompositionPathGeometry, Compositor, ContainerVisual};
use windows_future::AsyncStatus;
use windows_numerics::Vector2;

/// Windows' compositor, as this thread's.
pub struct Desk {
    queue: DispatcherQueueController,
    compositor: Compositor,
    shapes: ID2D1Factory,
}

impl Desk {
    pub fn new() -> Result<Self> {
        let options = DispatcherQueueOptions { dwSize: std::mem::size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
        let shapes = factory()?;
        // SAFETY: this thread's own, which goes to its messages between two pictures (`host`).
        let queue = unsafe { CreateDispatcherQueueController(options) }?;
        match Compositor::new() {
            Ok(compositor) => Ok(Self { queue, compositor, shapes }),
            Err(e) => {
                end(&queue);
                Err(e)
            }
        }
    }

    /// Gone, once every [`Behind`] is.
    pub fn close(self) {
        let _ = self.compositor.Close();
        drop(self.compositor);
        end(&self.queue);
    }
}

/// The thread's queue is over before the thread is, as Windows asks for.
fn end(queue: &DispatcherQueueController) {
    let Ok(over) = queue.ShutdownQueueAsync() else { return };
    let since = Instant::now();
    let mut m = MSG::default();
    while over.Status().is_ok_and(|s| s == AsyncStatus::Started) && since.elapsed() < Duration::from_secs(2) {
        // SAFETY: this thread's own messages.
        unsafe {
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&m);
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Direct2D's shapes, which need no graphics device. Loaded by hand: most runs never show a card, and an import would have Windows load it for all.
fn factory() -> Result<ID2D1Factory> {
    type Create = unsafe extern "system" fn(D2D1_FACTORY_TYPE, *const GUID, *const D2D1_FACTORY_OPTIONS, *mut *mut std::ffi::c_void) -> HRESULT;
    static CREATE: OnceLock<Option<Create>> = OnceLock::new();
    // SAFETY: Windows' own library, from its own folder, and the function's documented signature. (Never let go of: what it made may
    // still be held by the compositor.)
    let create = CREATE.get_or_init(|| unsafe {
        let library = LoadLibraryExW(w!("d2d1.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?; // i18n: not shown (Windows' own library)
        GetProcAddress(library, s!("D2D1CreateFactory")).map(|f| std::mem::transmute::<unsafe extern "system" fn() -> isize, Create>(f)) // i18n: not shown (its function)
    });
    let create = create.ok_or(E_FAIL)?;
    let mut made = std::ptr::null_mut();
    // SAFETY: as above; on success it is a factory of ours to release.
    unsafe {
        create(D2D1_FACTORY_TYPE_MULTI_THREADED, &ID2D1Factory::IID, std::ptr::null(), &mut made).ok()?;
        Ok(ID2D1Factory::from_raw(made))
    }
}

/// What is behind one card's window, there as long as this is.
pub struct Behind {
    _target: DesktopWindowTarget,
    root: ContainerVisual,
    shape: CompositionPathGeometry,
    shapes: ID2D1Factory,
    /// The outline it has.
    line: Vec<Pos2>,
}

impl Behind {
    /// In all of `hwnd`, nothing of it until it has an outline ([`Self::cut`]). `scale`: pixels to a point.
    pub fn new(desk: &Desk, hwnd: HWND, tone: &Tone, scale: f32) -> Result<Self> {
        let c = &desk.compositor;
        let whole = Vector2 { X: 1.0, Y: 1.0 };
        let interop: ICompositorDesktopInterop = c.cast()?;
        // SAFETY: a window of this thread, which outlives this.
        let target = unsafe { interop.CreateDesktopWindowTarget(hwnd, false)? };
        let desktop: IGraphicsEffectSource = CompositionEffectSourceParameter::Create(h!("Desktop"))?.cast()?; // i18n: not shown (a name inside Windows' effect)
        let brush = c.CreateEffectFactory(&seen_through(desktop, tone, scale)?)?.CreateBrush()?;
        brush.SetSourceParameter(h!("Desktop"), &c.CreateBackdropBrush()?)?; // i18n: not shown (a name inside Windows' effect)
        let behind = c.CreateSpriteVisual()?;
        behind.SetRelativeSizeAdjustment(whole)?;
        behind.SetBrush(&brush)?;
        let own = c.CreateSpriteVisual()?;
        own.SetRelativeSizeAdjustment(whole)?;
        let color = Color { A: (tone.share * 255.0).round().clamp(0.0, 255.0) as u8, R: tone.tint.r(), G: tone.tint.g(), B: tone.tint.b() };
        own.SetBrush(&c.CreateColorBrushWithColor(color)?)?;
        let root = c.CreateContainerVisual()?;
        root.SetRelativeSizeAdjustment(whole)?;
        root.Children()?.InsertAtTop(&behind)?;
        root.Children()?.InsertAtTop(&own)?;
        // (The blur goes on past the outline, so that its edge has the real surroundings in it.)
        let shape = c.CreatePathGeometry()?;
        root.SetClip(&c.CreateGeometricClipWithGeometry(&shape)?)?;
        root.SetIsVisible(false)?;
        target.SetRoot(&root)?;
        #[cfg(test)]
        if let Some(over) = super::over_windows::ground(c)? {
            // (A look on a desktop with no picture of its own: the ground all over the window, and this on it.)
            target.SetRoot(&over)?;
            over.Children()?.InsertAtTop(&root)?;
        }
        Ok(Self { _target: target, root, shape, shapes: desk.shapes.clone(), line: vec![] })
    }

    /// Cut to `line`, in the window's pixels.
    pub fn cut(&mut self, line: Vec<Pos2>) -> Result<()> {
        if line == self.line || line.len() < 3 {
            return Ok(());
        }
        // SAFETY: a path of ours, opened, drawn and closed here.
        let path: ID2D1Geometry = unsafe {
            let path = self.shapes.CreatePathGeometry()?;
            let sink = path.Open()?;
            let points: Vec<Vector2> = line.iter().map(|p| Vector2 { X: p.x, Y: p.y }).collect();
            sink.BeginFigure(points[0], D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLines(&points[1..]);
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;
            path.cast()?
        };
        let source: IGeometrySource2D = Outline { path }.into();
        self.shape.SetPath(&CompositionPath::Create(&source)?)?;
        if self.line.is_empty() {
            self.root.SetIsVisible(true)?;
        }
        self.line = line;
        Ok(())
    }

    pub fn opacity(&self, share: f32) -> Result<()> {
        self.root.SetOpacity(share.clamp(0.0, 1.0))
    }
}

/// `desktop` blurred, then through the curve that holds it dark, then its colours' strength.
fn seen_through(desktop: IGraphicsEffectSource, tone: &Tone, scale: f32) -> Result<IGraphicsEffect> {
    // Its sigma; balanced; the window's edge is no edge of the blur.
    let blurred = effect(CLSID_D2D1GaussianBlur, vec![Value::Real((tone.sigma * scale).clamp(0.5, 250.0)), Value::Whole(1), Value::Whole(1)], desktop)?;
    // For red, green, blue: how much, to which power, from where, not left out. The opacity is left as it is.
    let mut curve = vec![];
    for _ in 0..3 {
        curve.extend([Value::Real(tone.high - tone.low), Value::Real(tone.power), Value::Real(tone.low), Value::Yes(false)]);
    }
    curve.extend([Value::Real(1.0), Value::Real(1.0), Value::Real(0.0), Value::Yes(true), Value::Yes(true)]);
    let held = effect(CLSID_D2D1GammaTransfer, curve, blurred.cast()?)?;
    effect(CLSID_D2D1Saturation, vec![Value::Real(tone.saturation)], held.cast()?)
}

/// One of an effect's properties, in Direct2D's order.
#[derive(Clone, Copy)]
enum Value {
    Real(f32),
    Whole(u32),
    Yes(bool),
}

fn effect(id: GUID, values: Vec<Value>, source: IGraphicsEffectSource) -> Result<IGraphicsEffect> {
    Ok(Effect { id, values, source, name: Mutex::new(HSTRING::new()) }.into())
}

/// One of Direct2D's effects as the compositor takes it.
#[implement(IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectD2D1Interop)]
struct Effect {
    id: GUID,
    values: Vec<Value>,
    source: IGraphicsEffectSource,
    name: Mutex<HSTRING>,
}

impl IGraphicsEffectSource_Impl for Effect_Impl {}

impl IGraphicsEffect_Impl for Effect_Impl {
    fn Name(&self) -> Result<HSTRING> {
        Ok(self.name.locked().clone())
    }

    fn SetName(&self, name: &HSTRING) -> Result<()> {
        *self.name.locked() = name.clone();
        Ok(())
    }
}

impl IGraphicsEffectD2D1Interop_Impl for Effect_Impl {
    fn GetEffectId(&self) -> Result<GUID> {
        Ok(self.id)
    }

    fn GetNamedPropertyMapping(&self, _: &PCWSTR, _: *mut u32, _: *mut GRAPHICS_EFFECT_PROPERTY_MAPPING) -> Result<()> {
        // (None of them changes while it shows.)
        Err(E_INVALIDARG.into())
    }

    fn GetPropertyCount(&self) -> Result<u32> {
        Ok(self.values.len() as u32)
    }

    fn GetProperty(&self, index: u32) -> Result<IPropertyValue> {
        match self.values.get(index as usize).ok_or(E_BOUNDS)? {
            Value::Real(x) => PropertyValue::CreateSingle(*x)?.cast(),
            Value::Whole(n) => PropertyValue::CreateUInt32(*n)?.cast(),
            Value::Yes(yes) => PropertyValue::CreateBoolean(*yes)?.cast(),
        }
    }

    fn GetSource(&self, _: u32) -> Result<IGraphicsEffectSource> {
        Ok(self.source.clone())
    }

    fn GetSourceCount(&self) -> Result<u32> {
        Ok(1)
    }
}

/// An outline as the compositor takes one.
#[implement(IGeometrySource2D, IGeometrySource2DInterop)]
struct Outline {
    path: ID2D1Geometry,
}

impl IGeometrySource2D_Impl for Outline_Impl {}

impl IGeometrySource2DInterop_Impl for Outline_Impl {
    fn GetGeometry(&self) -> Result<ID2D1Geometry> {
        Ok(self.path.clone())
    }

    fn TryGetGeometryUsingFactory(&self, _: windows_core::Ref<ID2D1Factory>) -> Result<ID2D1Geometry> {
        // (Asked for in its own factory: the one it has is taken instead.)
        Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
}
