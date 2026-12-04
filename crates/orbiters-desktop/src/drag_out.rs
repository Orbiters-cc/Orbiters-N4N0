//! Dragging files out of the window into any app (Explorer, the desktop, Discord, a browser, Photoshop) through Windows'
//! own drag and drop, as if they came from Explorer: the shell's data object for the files (CF_HDROP, the Shell IDList
//! Array and file names: what Explorer itself hands out), offered as a copy only (a drop never moves the originals out
//! of VRChat's folder), "Preferred DropEffect" copy, a drag image of our own and Explorer's drop descriptions ("Copy to
//! Desktop").
//!
//! egui and winit have no drag source. A page asks for a drag with [`start`] once its threshold is crossed, in the frame
//! that draws its cards lifted; the next frame's raw input hook ([`run_pending`], from `App::raw_input_hook`) runs
//! Windows' modal drag loop after that frame is on screen. The window does not repaint until the drop (winit keeps its
//! events for later). Windows took the mouse button's release, so egui is told about it afterwards, and where the
//! pointer is now.
use orbiters_core::locks::*;
use std::path::PathBuf;
use std::sync::Mutex;

/// The picture under the cursor while dragging: straight RGBA, `cursor` the point of it under the pointer.
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub cursor: [i32; 2],
}

pub struct Drag {
    pub files: Vec<PathBuf>,
    pub image: Option<Image>,
}

/// A picture to put on the clipboard as itself, beside its file ([`copy`]): its straight RGBA and its PNG.
pub struct Still {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub png: Vec<u8>,
}

/// Pictures larger than this many pixels go on the clipboard as their file only (a picture's pixels there take four
/// bytes each, kept by the system until something else is copied).
const STILL_PIXELS: u64 = 50_000_000;

/// The picture in `file` as the clipboard takes it ([`Still`]): its own bytes when it is a PNG (VRChat's pictures, a 3D
/// capture's picture), another picture made into one; none for what is no picture (a video goes as its file) or one too
/// large. Decoded on a worker: a 4K picture takes a moment.
pub fn still_of(file: &std::path::Path) -> Option<Still> {
    let bytes = std::fs::read(file).ok()?;
    let reader = image::ImageReader::new(std::io::Cursor::new(&bytes)).with_guessed_format().ok()?;
    let (w, h) = reader.into_dimensions().ok()?;
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > STILL_PIXELS {
        return None;
    }
    let decoded = image::load_from_memory(&bytes).ok()?.into_rgba8();
    let png = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        bytes
    } else {
        let mut out = Vec::new();
        decoded.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).ok()?;
        out
    };
    Some(Still { width: decoded.width(), height: decoded.height(), rgba: decoded.into_raw(), png })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Dropped on another app, which took a copy.
    Copied,
    /// Let go over this window, or Escape.
    Cancelled,
    /// Windows refused it (the files could not be offered).
    Failed,
}

static PENDING: Mutex<Option<Drag>> = Mutex::new(None);
static LAST: Mutex<Option<Outcome>> = Mutex::new(None);

/// Asks for a drag of these files, run before the next frame.
pub fn start(drag: Drag) {
    *PENDING.locked() = Some(drag);
}

/// Tests: the drag asked for, taken as the window's next frame would.
#[cfg(test)]
pub fn take_pending() -> Option<Drag> {
    PENDING.locked().take()
}

#[cfg(test)]
thread_local! {
    /// Tests: the files [`copy`] was last given on this thread, and the size of the picture put beside them.
    static COPIED: std::cell::RefCell<(Vec<PathBuf>, Option<(u32, u32)>)> = const { std::cell::RefCell::new((Vec::new(), None)) };
}

/// Tests: the files last copied on this thread, taken.
#[cfg(test)]
pub fn take_copied() -> Vec<PathBuf> {
    take_copied_with_still().0
}

/// Tests: the files last copied on this thread and the size of the picture copied with them, taken.
#[cfg(test)]
pub fn take_copied_with_still() -> (Vec<PathBuf>, Option<(u32, u32)>) {
    COPIED.with(|c| std::mem::take(&mut *c.borrow_mut()))
}

/// How the last drag ended, once.
pub fn take_outcome() -> Option<Outcome> {
    LAST.locked().take()
}

/// Puts these files on the clipboard as Explorer's Copy does (the same shell data object as a drag): pasted in a
/// folder, Discord or a browser, they are copied there. On the window's thread.
pub fn copy_files(files: &[PathBuf]) -> Result<(), String> {
    copy(files, None)
}

/// [`copy_files`], with the picture itself beside them when `still` is given (one picture copied): pasted in an image
/// editor it is the picture, in a folder the file. Windows: CF_DIB and "PNG" on the same data object as the files;
/// macOS: one pasteboard item with the file's URL and the PNG; Linux: the files (its clipboard here takes one kind at a
/// time). On the window's thread.
pub fn copy(files: &[PathBuf], still: Option<&Still>) -> Result<(), String> {
    // Tests never write the person's clipboard: what would have been put there is kept for the test's thread.
    #[cfg(test)]
    {
        COPIED.with(|c| *c.borrow_mut() = (files.to_vec(), still.map(|s| (s.width, s.height))));
        Ok(())
    }
    #[cfg(all(windows, not(test)))]
    {
        win::copy(files, still)
    }
    #[cfg(all(target_os = "macos", not(test)))]
    {
        mac::copy(files, still)
    }
    #[cfg(not(any(windows, target_os = "macos", test)))]
    {
        let _ = still;
        arboard::Clipboard::new().and_then(|mut c| c.set().file_list(files)).map_err(|e| orbiters_i18n::tr!("Could not copy: {error}", error = e))
    }
}

/// How a drag that ran on its own ended (the Mac's is not modal), for [`run_pending`] to tell egui.
#[cfg(target_os = "macos")]
static ENDED: Mutex<Option<(Outcome, Option<egui::Pos2>)>> = Mutex::new(None);

/// Runs the drag asked for, if any (modal: returns once dropped or cancelled), then gives egui the button's release.
pub fn run_pending(ctx: &egui::Context, raw: &mut egui::RawInput) {
    // The Mac's drag runs inside AppKit's event loop once started, and ends here on a later frame: the button's release
    // went to it, and the frames in between see the cards as lifted.
    #[cfg(target_os = "macos")]
    {
        if let Some(drag) = PENDING.locked().take() {
            if let Err(e) = mac::drag(&drag, ctx.clone()) {
                log_warn!("the drag could not start: {e}", e = e);
                *ENDED.locked() = Some((Outcome::Failed, None));
            }
        }
    }
    #[cfg(target_os = "macos")]
    let Some((outcome, inside)) = ENDED.locked().take() else { return };
    #[cfg(not(target_os = "macos"))]
    let Some(drag) = PENDING.locked().take() else { return };
    #[cfg(windows)]
    let (outcome, inside) = win::drag(&drag, ctx.pixels_per_point());
    #[cfg(not(any(windows, target_os = "macos")))]
    let (outcome, inside) = (Outcome::Failed, None::<egui::Pos2>);
    let pos = inside.or_else(|| ctx.input(|i| i.pointer.latest_pos()));
    if let Some(pos) = pos {
        let modifiers = ctx.input(|i| i.modifiers);
        raw.events.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers });
    }
    match inside {
        Some(pos) => raw.events.push(egui::Event::PointerMoved(pos)),
        None => raw.events.push(egui::Event::PointerGone),
    }
    *LAST.locked() = Some(outcome);
    ctx.request_repaint();
}

/// AppKit's drag and drop: each file a file URL on the dragging pasteboard, as the Finder hands them out, offered as a
/// copy only, with the picture the page made under the cursor.
#[cfg(target_os = "macos")]
mod mac {
    use orbiters_core::locks::*;
    use super::{Drag, Image, Outcome, ENDED};
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject};
    use objc2::{define_class, msg_send, AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly};
    use objc2_app_kit::{
        NSApplication, NSBitmapImageRep, NSDeviceRGBColorSpace, NSDragOperation, NSDraggingContext, NSDraggingItem, NSDraggingSession, NSDraggingSource, NSEvent,
        NSEventModifierFlags, NSEventType, NSImage, NSPasteboard, NSPasteboardItem, NSPasteboardTypeFileURL, NSPasteboardTypePNG, NSPasteboardWriting, NSView,
    };
    use objc2_foundation::{NSArray, NSData, NSPoint, NSRect, NSSize, NSString, NSURL};
    use std::cell::OnceCell;
    use std::path::PathBuf;

    struct Ivars {
        /// To wake the window when the drag ends, and to read where the pointer is in points.
        ctx: OnceCell<egui::Context>,
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "OrbitersDragSource"]
        #[ivars = Ivars]
        struct Source;

        unsafe impl NSObjectProtocol for Source {}

        unsafe impl NSDraggingSource for Source {
            /// A copy only: a drop never moves the originals.
            #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
            fn operations(&self, _: &NSDraggingSession, _: NSDraggingContext) -> NSDragOperation {
                NSDragOperation::Copy
            }

            #[unsafe(method(draggingSession:endedAtPoint:operation:))]
            fn ended(&self, _: &NSDraggingSession, _: NSPoint, operation: NSDragOperation) {
                let outcome = if operation.is_empty() { Outcome::Cancelled } else { Outcome::Copied };
                *ENDED.locked() = Some((outcome, None));
                if let Some(ctx) = self.ivars().ctx.get() {
                    ctx.request_repaint();
                }
            }
        }
    );

    impl Source {
        fn new(mtm: MainThreadMarker, ctx: egui::Context) -> Retained<Self> {
            let cell = OnceCell::new();
            let _ = cell.set(ctx);
            let this = Self::alloc(mtm).set_ivars(Ivars { ctx: cell });
            // SAFETY: NSObject's init, on a freshly allocated object.
            unsafe { msg_send![super(this), init] }
        }
    }

    fn urls(files: &[PathBuf]) -> Vec<Retained<NSURL>> {
        files.iter().filter_map(|file| file.to_str()).map(|path| NSURL::fileURLWithPath(&NSString::from_str(path))).collect()
    }

    /// The picture as an image of `points` size, its straight RGBA kept as it is.
    fn image(picture: &Image, points: NSSize) -> Option<Retained<NSImage>> {
        // SAFETY: a bitmap the system allocates for this size (no planes handed in), filled below within its size.
        unsafe {
            let rep = NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
                NSBitmapImageRep::alloc(),
                std::ptr::null_mut(),
                picture.width as isize,
                picture.height as isize,
                8,
                4,
                true,
                false,
                NSDeviceRGBColorSpace,
                (picture.width * 4) as isize,
                32,
            )?;
            let data = rep.bitmapData();
            if data.is_null() {
                return None;
            }
            // The bitmap is premultiplied, as AppKit keeps them.
            for (i, px) in picture.rgba.chunks_exact(4).enumerate() {
                let alpha = u32::from(px[3]);
                let out = data.add(i * 4);
                *out = (u32::from(px[0]) * alpha / 255) as u8;
                *out.add(1) = (u32::from(px[1]) * alpha / 255) as u8;
                *out.add(2) = (u32::from(px[2]) * alpha / 255) as u8;
                *out.add(3) = px[3];
            }
            let image = NSImage::initWithSize(NSImage::alloc(), points);
            image.addRepresentation(&rep);
            Some(image)
        }
    }

    /// Starts the drag. The session runs on its own in AppKit's event loop, and tells [`ENDED`] how it went.
    pub fn drag(drag: &Drag, ctx: egui::Context) -> Result<(), String> {
        let mtm = MainThreadMarker::new().ok_or("not on the window's thread")?; // i18n: not shown
        let app = NSApplication::sharedApplication(mtm);
        let window = app.keyWindow().or_else(|| app.mainWindow()).ok_or("no window")?; // i18n: not shown
        let view: Retained<NSView> = window.contentView().ok_or("no view")?; // i18n: not shown
        let urls = urls(&drag.files);
        if urls.is_empty() {
            return Err("no files".into()); // i18n: not shown (a drag that could not start is only logged)
        }
        let at_window = window.mouseLocationOutsideOfEventStream();
        let at_view = view.convertPoint_fromView(at_window, None);
        let ppp = f64::from(ctx.pixels_per_point()).max(1.0);
        let picture = drag.image.as_ref().and_then(|p| {
            let points = NSSize::new(f64::from(p.width) / ppp, f64::from(p.height) / ppp);
            Some((image(p, points)?, points, p.cursor))
        });
        // The picture on the first item, with the pointer on the point of it the page said; the others under it, as a pile.
        let mut items = Vec::with_capacity(urls.len());
        for (i, url) in urls.iter().enumerate() {
            let writer: &ProtocolObject<dyn NSPasteboardWriting> = ProtocolObject::from_ref(&**url);
            let item = NSDraggingItem::initWithPasteboardWriter(NSDraggingItem::alloc(), writer);
            let contents: Option<&AnyObject> = picture.as_ref().filter(|_| i == 0).map(|(image, ..)| -> &AnyObject { image.as_ref() });
            let frame = match &picture {
                Some((_, points, cursor)) => {
                    let (x, y) = (f64::from(cursor[0]) / ppp, f64::from(cursor[1]) / ppp);
                    // AppKit's view coordinates go up from the bottom unless the view is flipped.
                    let top = if view.isFlipped() { at_view.y - y } else { at_view.y - points.height + y };
                    NSRect::new(NSPoint::new(at_view.x - x, top), *points)
                }
                None => NSRect::new(NSPoint::new(at_view.x - 16.0, at_view.y - 16.0), NSSize::new(32.0, 32.0)),
            };
            // SAFETY: the contents are an image (or nothing, for the pile under it).
            unsafe { item.setDraggingFrame_contents(frame, contents) };
            items.push(item);
        }
        let items = NSArray::from_retained_slice(&items);
        // The mouse-down this drag continues: AppKit asks for one, and winit's frame runs outside any event.
        let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
            NSEventType::LeftMouseDown,
            at_window,
            NSEventModifierFlags::empty(),
            app.currentEvent().map_or(0.0, |e| e.timestamp()),
            window.windowNumber(),
            None,
            0,
            1,
            1.0,
        )
        .ok_or("no event")?; // i18n: not shown
        let source = Source::new(mtm, ctx);
        let session = view.beginDraggingSessionWithItems_event_source(&items, &event, ProtocolObject::from_ref(&*source));
        session.setAnimatesToStartingPositionsOnCancelOrFail(true);
        // It lives as long as AppKit may call it: until the process goes, a few bytes per drag.
        std::mem::forget(source);
        Ok(())
    }

    /// The files on the clipboard as the Finder's Copy leaves them; one picture with `still` as one item that is both its
    /// file's URL and its PNG (the Finder pastes the file, Preview and editors the picture).
    pub fn copy(files: &[PathBuf], still: Option<&super::Still>) -> Result<(), String> {
        let _ = MainThreadMarker::new().ok_or("not on the window's thread")?; // i18n: not shown
        let urls = urls(files);
        if urls.is_empty() {
            return Err(orbiters_i18n::tr("no files").into());
        }
        let board = NSPasteboard::generalPasteboard();
        board.clearContents();
        if let (Some(still), [url]) = (still, urls.as_slice()) {
            let item = NSPasteboardItem::new();
            // SAFETY: AppKit's constant pasteboard types, read-only statics.
            let (file_type, png_type) = unsafe { (NSPasteboardTypeFileURL, NSPasteboardTypePNG) };
            let named = url.absoluteString().is_some_and(|s| item.setString_forType(&s, file_type));
            let pictured = item.setData_forType(&NSData::with_bytes(&still.png), png_type);
            let writer: &ProtocolObject<dyn NSPasteboardWriting> = ProtocolObject::from_ref(&*item);
            if named && pictured && board.writeObjects(&NSArray::from_slice(&[writer])) {
                return Ok(());
            }
            board.clearContents();
        }
        let writers: Vec<&ProtocolObject<dyn NSPasteboardWriting>> = urls.iter().map(|url| ProtocolObject::from_ref(&**url)).collect();
        if board.writeObjects(&NSArray::from_slice(&writers)) {
            Ok(())
        } else {
            Err(orbiters_i18n::tr("The clipboard did not take the files").into())
        }
    }

}

#[cfg(windows)]
mod win {
    use super::{Drag, Image, Outcome};
    use std::mem::ManuallyDrop;
    use windows::core::{Interface, HSTRING};
    use windows::Win32::Foundation::{GlobalFree, COLORREF, HGLOBAL, HWND, POINT, SIZE};
    use windows::Win32::Graphics::Gdi::{
        CreateDIBSection, DeleteObject, ScreenToClient, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HGDIOBJ,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, IDataObject, CLSCTX_INPROC_SERVER, DVASPECT_CONTENT, FORMATETC, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL,
    };
    use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    use windows::Win32::System::Ole::{IDropSource, OleFlushClipboard, OleInitialize, OleSetClipboard, DROPEFFECT_COPY};
    use windows::Win32::System::Threading::GetCurrentProcessId;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, GetCapture, VK_LBUTTON, VK_RBUTTON};
    use windows::Win32::UI::Shell::Common::ITEMIDLIST;
    use windows::Win32::UI::Shell::{
        BHID_DataObject, CLSID_DragDropHelper, IDragSourceHelper, IDragSourceHelper2, ILFree, SHCreateShellItemArrayFromIDLists, SHDoDragDrop,
        SHParseDisplayName, DSH_ALLOWDROPDESCRIPTIONTEXT, SHDRAGIMAGE,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, GetCursorPos, GetSystemMetrics, GetWindowThreadProcessId, WindowFromPoint, SM_SWAPBUTTON};

    /// The files' absolute item ids, freed when dropped.
    struct Ids(Vec<*mut ITEMIDLIST>);
    impl Drop for Ids {
        fn drop(&mut self) {
            for id in &self.0 {
                // SAFETY: each was allocated by SHParseDisplayName and is freed once.
                unsafe { ILFree(Some(*id as *const _)) };
            }
        }
    }

    /// Runs the drag; the outcome and, when the pointer is over this window now, where (in points).
    pub fn drag(drag: &Drag, pixels_per_point: f32) -> (Outcome, Option<egui::Pos2>) {
        // SAFETY: COM and shell calls on the window's thread (an OLE apartment: winit's drop target initialised it);
        // every pointer handed out is owned by its wrapper or freed above.
        unsafe {
            // The window holds the mouse while its button is down; let go already (between two frames), no drag.
            let hwnd = GetCapture();
            let button = if GetSystemMetrics(SM_SWAPBUTTON) != 0 { VK_RBUTTON } else { VK_LBUTTON };
            if hwnd.is_invalid() || (GetAsyncKeyState(i32::from(button.0)) as u16) & 0x8000 == 0 {
                return (Outcome::Cancelled, inside(hwnd, pixels_per_point));
            }
            let _ = OleInitialize(None);
            let outcome = match offer(drag) {
                Some(data) => match SHDoDragDrop(Some(hwnd), &data, None::<&IDropSource>, DROPEFFECT_COPY) {
                    Ok(effect) if effect == DROPEFFECT_COPY && !over_self() => Outcome::Copied,
                    Ok(_) => Outcome::Cancelled,
                    Err(_) => Outcome::Failed,
                },
                None => Outcome::Failed,
            };
            (outcome, inside(hwnd, pixels_per_point))
        }
    }

    /// The files on the clipboard, rendered there at once (they stay pasteable after this app quits); with `still`, the
    /// picture itself beside them.
    pub fn copy(files: &[std::path::PathBuf], still: Option<&super::Still>) -> Result<(), String> {
        // SAFETY: OLE calls on the window's thread (an OLE apartment, as for a drag); the data object is the clipboard's
        // once set, and flushing renders it into the clipboard's own memory.
        unsafe {
            let _ = OleInitialize(None);
            let data = offer(&Drag { files: files.to_vec(), image: None }).ok_or_else(|| orbiters_i18n::tr("These files could not be offered"))?;
            if let Some(still) = still {
                put_still(&data, still);
            }
            OleSetClipboard(&data).map_err(|e| orbiters_i18n::tr!("The clipboard is busy: {error}", error = e))?;
            let _ = OleFlushClipboard();
            Ok(())
        }
    }

    /// The shell's own data object for the files (as Explorer's), copy preferred, with the drag image.
    unsafe fn offer(drag: &Drag) -> Option<IDataObject> {
        unsafe {
            let mut ids = Ids(Vec::new());
            for file in &drag.files {
                let mut id = std::ptr::null_mut();
                if SHParseDisplayName(&HSTRING::from(file.as_os_str()), None, &mut id, 0, None).is_ok() && !id.is_null() {
                    ids.0.push(id);
                }
            }
            if ids.0.is_empty() {
                return None;
            }
            let list: Vec<*const ITEMIDLIST> = ids.0.iter().map(|id| *id as *const _).collect();
            let array = SHCreateShellItemArrayFromIDLists(&list).ok()?;
            let data: IDataObject = array.BindToHandler(None, &BHID_DataObject).ok()?;
            prefer_copy(&data);
            if let Some(image) = &drag.image {
                set_image(&data, image);
            }
            Some(data)
        }
    }

    /// The picture itself on the files' data object: CF_DIB (what Paint and most editors paste) and "PNG" (what browsers,
    /// Discord and Office take first, its transparency kept).
    unsafe fn put_still(data: &IDataObject, still: &super::Still) {
        unsafe {
            const CF_DIB: u16 = 8;
            set_global(data, CF_DIB, &dib(still));
            set_global(data, RegisterClipboardFormatW(windows::core::w!("PNG")) as u16, &still.png); // i18n: not shown
        }
    }

    /// A packed bottom-up 32-bit DIB (a BITMAPINFOHEADER, then BGRA rows from the bottom), as CF_DIB holds one.
    pub(super) fn dib(still: &super::Still) -> Vec<u8> {
        let (w, h) = (still.width as usize, still.height as usize);
        let header = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: h as i32,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: (w * h * 4) as u32,
            ..Default::default()
        };
        let mut out = Vec::with_capacity(header.biSize as usize + w * h * 4);
        // SAFETY: a plain C struct of integers, read as its bytes.
        out.extend_from_slice(unsafe { std::slice::from_raw_parts((&header as *const BITMAPINFOHEADER).cast::<u8>(), header.biSize as usize) });
        for y in (0..h).rev() {
            for p in still.rgba[y * w * 4..(y + 1) * w * 4].chunks_exact(4) {
                out.extend_from_slice(&[p[2], p[1], p[0], p[3]]);
            }
        }
        out
    }

    /// `bytes` as `format` on the data object, which owns their memory from then on.
    unsafe fn set_global(data: &IDataObject, format: u16, bytes: &[u8]) {
        unsafe {
            let Ok(memory) = GlobalAlloc(GMEM_MOVEABLE, bytes.len()) else { return };
            let at = GlobalLock(memory) as *mut u8;
            if at.is_null() {
                let _ = GlobalFree(Some(memory));
                return;
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), at, bytes.len());
            let _ = GlobalUnlock(memory);
            let f = FORMATETC { cfFormat: format, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };
            let medium = STGMEDIUM { tymed: TYMED_HGLOBAL.0 as u32, u: STGMEDIUM_0 { hGlobal: memory }, pUnkForRelease: ManuallyDrop::new(None) };
            if data.SetData(&f, &medium, true).is_err() {
                let _ = GlobalFree(Some(memory));
            }
        }
    }

    /// "Preferred DropEffect": copy (Explorer would move files dropped on the same drive otherwise).
    unsafe fn prefer_copy(data: &IDataObject) {
        unsafe {
            let format = RegisterClipboardFormatW(windows::core::w!("Preferred DropEffect")); // i18n: not shown
            let Ok(memory) = GlobalAlloc(GMEM_MOVEABLE, 4) else { return };
            let at = GlobalLock(memory) as *mut u32;
            if at.is_null() {
                return;
            }
            *at = DROPEFFECT_COPY.0;
            let _ = GlobalUnlock(memory);
            let f = FORMATETC { cfFormat: format as u16, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };
            let medium = STGMEDIUM { tymed: TYMED_HGLOBAL.0 as u32, u: STGMEDIUM_0 { hGlobal: HGLOBAL(memory.0) }, pUnkForRelease: ManuallyDrop::new(None) };
            // The data object owns the memory from here on (fRelease).
            let _ = data.SetData(&f, &medium, true);
        }
    }

    /// The drag image, through the shell's drag helper (it shows over every window, with drop descriptions).
    unsafe fn set_image(data: &IDataObject, image: &Image) {
        unsafe {
            let Ok(helper) = CoCreateInstance::<_, IDragSourceHelper>(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER) else { return };
            if let Ok(helper2) = helper.cast::<IDragSourceHelper2>() {
                let _ = helper2.SetFlags(DSH_ALLOWDROPDESCRIPTIONTEXT.0 as u32);
            }
            let Some(bitmap) = bitmap(image) else { return };
            let picture = SHDRAGIMAGE {
                sizeDragImage: SIZE { cx: image.width as i32, cy: image.height as i32 },
                ptOffset: POINT { x: image.cursor[0], y: image.cursor[1] },
                hbmpDragImage: bitmap,
                crColorKey: COLORREF(0xFFFF_FFFF),
            };
            // The helper owns the bitmap once it took it.
            if helper.InitializeFromBitmap(&picture, data).is_err() {
                let _ = DeleteObject(HGDIOBJ(bitmap.0));
            }
        }
    }

    /// A bottom-up 32-bit DIB of premultiplied BGRA, as the drag helper takes them.
    unsafe fn bitmap(image: &Image) -> Option<HBITMAP> {
        unsafe {
            let (w, h) = (image.width as usize, image.height as usize);
            if w == 0 || h == 0 || image.rgba.len() != w * h * 4 {
                return None;
            }
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w as i32,
                    biHeight: h as i32,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
            let out = std::slice::from_raw_parts_mut(bits as *mut u8, w * h * 4);
            for y in 0..h {
                let row = &image.rgba[(h - 1 - y) * w * 4..(h - y) * w * 4];
                for (x, p) in row.chunks_exact(4).enumerate() {
                    let a = u32::from(p[3]);
                    let o = &mut out[(y * w + x) * 4..(y * w + x) * 4 + 4];
                    o[0] = ((u32::from(p[2]) * a + 127) / 255) as u8;
                    o[1] = ((u32::from(p[1]) * a + 127) / 255) as u8;
                    o[2] = ((u32::from(p[0]) * a + 127) / 255) as u8;
                    o[3] = p[3];
                }
            }
            Some(bitmap)
        }
    }

    /// Whether the drop landed on one of this app's own windows (it takes nothing: not a copy).
    unsafe fn over_self() -> bool {
        unsafe {
            let mut at = POINT::default();
            if GetCursorPos(&mut at).is_err() {
                return false;
            }
            let window = WindowFromPoint(at);
            let mut process = 0u32;
            GetWindowThreadProcessId(window, Some(&mut process));
            process == GetCurrentProcessId()
        }
    }

    /// The pointer in the window's client area, in points, when it is inside it.
    unsafe fn inside(hwnd: HWND, pixels_per_point: f32) -> Option<egui::Pos2> {
        unsafe {
            if hwnd.is_invalid() {
                return None;
            }
            let mut at = POINT::default();
            GetCursorPos(&mut at).ok()?;
            let _ = ScreenToClient(hwnd, &mut at);
            let mut client = Default::default();
            GetClientRect(hwnd, &mut client).ok()?;
            let windows::Win32::Foundation::RECT { right, bottom, .. } = client;
            (at.x >= 0 && at.y >= 0 && at.x < right && at.y < bottom).then(|| egui::pos2(at.x as f32 / pixels_per_point, at.y as f32 / pixels_per_point))
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use windows::Win32::System::Com::IDataObject;
        use windows::Win32::System::Ole::{IDropTarget, ReleaseStgMedium, CF_HDROP};
        use windows::Win32::System::SystemServices::MK_LBUTTON;
        use windows::Win32::UI::Shell::{DragQueryFileW, IShellFolder, SHBindToParent, HDROP};
        use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE};

        fn format(cf: u16) -> FORMATETC {
            FORMATETC { cfFormat: cf, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 }
        }

        /// Batch 1129 G2: one picture copied is its file (CF_HDROP, for a folder or Discord) and the picture itself on the same
        /// data object: CF_DIB, bottom-up BGRA under its header (Paint, editors), and "PNG", its own bytes (browsers,
        /// Office). Read back from the data object the clipboard would get; the clipboard itself is not touched.
        #[test]
        fn one_picture_copied_is_its_file_and_its_pixels() {
            let dir = std::env::temp_dir().join(format!("orbiters-copy-dib-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).unwrap();
            let file = dir.join("VRChat_2026-11-29_04-46-00.000_2x2.png");
            std::fs::write(&file, b"a picture").unwrap();
            // Top row red then green, bottom row blue then half-transparent white.
            let still = super::super::Still { width: 2, height: 2, rgba: vec![255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 128], png: b"png bytes".to_vec() };
            // SAFETY: COM on this test's thread, every medium released below.
            unsafe {
                let _ = OleInitialize(None);
                let data: IDataObject = offer(&Drag { files: vec![file.clone()], image: None }).expect("the shell's data object");
                put_still(&data, &still);
                let read = |cf: u16| -> Vec<u8> {
                    let mut medium = data.GetData(&format(cf)).unwrap_or_else(|e| panic!("format {cf}: {e}"));
                    let size = windows::Win32::System::Memory::GlobalSize(medium.u.hGlobal);
                    let at = GlobalLock(medium.u.hGlobal) as *const u8;
                    let bytes = std::slice::from_raw_parts(at, size).to_vec();
                    let _ = GlobalUnlock(medium.u.hGlobal);
                    ReleaseStgMedium(&mut medium);
                    bytes
                };
                let dib = read(8);
                assert_eq!(&dib[..4], &40u32.to_le_bytes(), "a BITMAPINFOHEADER");
                assert_eq!(&dib[4..12], &[2, 0, 0, 0, 2, 0, 0, 0], "2 x 2, bottom-up");
                assert_eq!(&dib[40..56], &[255, 0, 0, 255, 255, 255, 255, 128, 0, 0, 255, 255, 0, 255, 0, 255], "the bottom row first, BGRA");
                let png = RegisterClipboardFormatW(windows::core::w!("PNG")) as u16;
                assert_eq!(&read(png)[..9], b"png bytes");
                assert!(data.QueryGetData(&format(CF_HDROP.0)).is_ok(), "and the file");
            }
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// What the drag hands out, dropped by hand into Explorer's own drop handler for a folder (as a drop on that folder's
        /// window would): the files from two folders come out as CF_HDROP, copy is preferred, the drag image is attached,
        /// and Explorer copies them, leaving the originals.
        #[test]
        #[ignore = "runs Explorer's copy engine on a temporary folder: cargo test -p orbiters-desktop drag_out -- --ignored"]
        fn explorer_copies_what_is_dragged_out() {
            let root = std::env::temp_dir().join(format!("orbiters-drag-out-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            let (pictures, captures, folder) = (root.join("VRChat 2026-10"), root.join("dragged"), root.join("Dropped here"));
            for d in [&pictures, &captures, &folder] {
                std::fs::create_dir_all(d).unwrap();
            }
            let a = pictures.join("VRChat_2026-10-29_21-30-00.000_1920x1080.png");
            let b = captures.join("Silent Dawn 2026-10-28 21-00-00.png");
            std::fs::write(&a, b"first picture").unwrap();
            std::fs::write(&b, b"a capture's picture").unwrap();
            let image = Image { width: 40, height: 30, rgba: vec![200; 40 * 30 * 4], cursor: [20, 15] };
            // SAFETY: COM on this test's thread, every handle released below.
            unsafe {
                let _ = OleInitialize(None);
                let data: IDataObject = offer(&Drag { files: vec![a.clone(), b.clone()], image: Some(image) }).expect("the shell's data object");

                let mut medium = data.GetData(&format(CF_HDROP.0)).expect("CF_HDROP");
                let drop = HDROP(medium.u.hGlobal.0);
                assert_eq!(DragQueryFileW(drop, u32::MAX, None), 2);
                let mut names = Vec::new();
                for i in 0..2 {
                    let mut buf = [0u16; 520];
                    let n = DragQueryFileW(drop, i, Some(&mut buf)) as usize;
                    names.push(String::from_utf16_lossy(&buf[..n]));
                }
                ReleaseStgMedium(&mut medium);
                assert_eq!(names, vec![a.to_string_lossy().into_owned(), b.to_string_lossy().into_owned()]);

                let preferred = RegisterClipboardFormatW(windows::core::w!("Preferred DropEffect")) as u16;
                let mut medium = data.GetData(&format(preferred)).expect("Preferred DropEffect");
                assert_eq!(*(GlobalLock(medium.u.hGlobal) as *const u32), DROPEFFECT_COPY.0);
                let _ = GlobalUnlock(medium.u.hGlobal);
                ReleaseStgMedium(&mut medium);
                let image = RegisterClipboardFormatW(windows::core::w!("DragImageBits")) as u16;
                assert!(data.QueryGetData(&format(image)).is_ok(), "the drag image travels with the files");

                let mut id = std::ptr::null_mut();
                SHParseDisplayName(&HSTRING::from(folder.as_os_str()), None, &mut id, 0, None).unwrap();
                let ids = Ids(vec![id]);
                let mut last = std::ptr::null_mut();
                let parent: IShellFolder = SHBindToParent(ids.0[0], Some(&mut last)).unwrap();
                let target: IDropTarget = parent.GetUIObjectOf(HWND::default(), &[last as *const _], None).unwrap();
                let at = windows::Win32::Foundation::POINTL { x: 0, y: 0 };
                let mut effect = DROPEFFECT_COPY;
                target.DragEnter(&data, MK_LBUTTON, at, &mut effect).unwrap();
                assert_eq!(effect, DROPEFFECT_COPY, "Explorer offers a copy");
                let mut effect = DROPEFFECT_COPY;
                target.Drop(&data, MK_LBUTTON, at, &mut effect).unwrap();
                // Explorer may copy on its own thread: wait for the files, answering this thread's messages.
                let copied = [folder.join(a.file_name().unwrap()), folder.join(b.file_name().unwrap())];
                let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
                while !copied.iter().all(|p| p.is_file()) && std::time::Instant::now() < until {
                    let mut msg = MSG::default();
                    while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                assert!(copied.iter().all(|p| p.is_file()), "Explorer copied both files");
                assert_eq!(std::fs::read(&copied[1]).unwrap(), b"a capture's picture");
                assert!(a.is_file() && b.is_file(), "the originals stay where they were");
            }
            let _ = std::fs::remove_dir_all(&root);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drag_waits_for_the_next_frame_and_is_taken_once() {
        start(Drag { files: vec![PathBuf::from("nothing.png")], image: None });
        let taken = PENDING.lock().unwrap().take();
        assert!(taken.is_some_and(|d| d.files.len() == 1));
        assert!(PENDING.lock().unwrap().is_none());
    }
}
