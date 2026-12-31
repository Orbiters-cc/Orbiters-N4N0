//! The desktop's icons, by Windows' own list of them: where they are, and each put elsewhere by its place alone, as if it was dragged
//! there. Nothing is opened, chosen, renamed or arranged, and what the person set for the desktop stays as it is: where Windows
//! arranges them by itself, or shows none, there are none for the avatar.
//!
//! A name is only read to know an icon again: what is kept of it is a number.
use crate::prank::{Icon, Icons};
use crate::world::p;
use std::collections::HashMap;
use std::sync::Arc;
use windows::Win32::Foundation::{POINT, S_FALSE};
use windows::Win32::System::Com::*;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN};
use windows::core::{Interface, Result};

/// Where the list comes from: the desktop's, or a rehearsal's own.
pub type View = Arc<dyn Fn() -> Result<IFolderView2> + Send + Sync>;

/// The desktop's own list. (Never in a rehearsal or a test: those bring theirs.)
pub fn desktop() -> Result<IFolderView2> {
    // SAFETY: questions to the shell, on a thread that has COM.
    unsafe {
        let shells: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER)?;
        let (mut w, here, none) = (0, VARIANT::from(0i32), VARIANT::default());
        let desk = shells.FindWindowSW(&here, &none, SWC_DESKTOP, &mut w, SWFO_NEEDDISPATCH)?;
        let browser: IShellBrowser = desk.cast::<IServiceProvider>()?.QueryService(&SID_STopLevelBrowser)?;
        browser.QueryActiveShellView()?.cast()
    }
}

struct Item(*mut ITEMIDLIST);
impl Drop for Item {
    fn drop(&mut self) {
        // SAFETY: the shell made it for us.
        unsafe { CoTaskMemFree(Some(self.0.cast_const().cast())) };
    }
}

/// The list as it was read last.
pub struct List {
    view: IFolderView2,
    items: HashMap<u64, Item>,
    /// From an icon's place in the list to the middle of its picture on the desktop.
    to_mid: [i32; 2],
}

/// More than that many are no desktop somebody looks at.
const MOST: i32 = 600;
const ARRANGED: u32 = FWF_AUTOARRANGE.0 as u32;
const NONE_SHOWN: u32 = FWF_NOICONS.0 as u32;

/// The name as a number (FNV-1a).
fn number(name: &[u16]) -> u64 {
    name.iter().flat_map(|c| c.to_le_bytes()).fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3))
}

impl List {
    /// The icons as they are now; none where they are not to be touched.
    pub fn read(view: &View) -> Result<Option<(Self, Icons)>> {
        let view = view()?;
        // SAFETY: questions to a list that is there; what it hands out is freed by `Item`.
        unsafe {
            let flags = view.GetCurrentFolderFlags()?;
            // (Its own answer is yes or no by the kind of success.)
            let free = (Interface::vtable(&view).base__.GetAutoArrange)(Interface::as_raw(&view)) == S_FALSE;
            if flags & (ARRANGED | NONE_SHOWN) != 0 || !free {
                return Ok(None);
            }
            let (mut mode, mut size, mut cell) = (FOLDERVIEWMODE::default(), 0, POINT::default());
            view.GetViewModeAndIconSize(&mut mode, &mut size)?;
            view.GetSpacing(&mut cell)?;
            // (It lies over all displays. Its window is not to be had from here: the shell does not answer that to another thread.)
            let corner = POINT { x: GetSystemMetrics(SM_XVIRTUALSCREEN), y: GetSystemMetrics(SM_YVIRTUALSCREEN) };
            if size < 8 || cell.x < size || cell.y < size {
                return Ok(None);
            }
            // (There is a little room over the picture.)
            let to_mid = [corner.x + size / 2, corner.y + size / 2 + size / 8];
            let (mut items, mut icons) = (HashMap::new(), Icons { all: vec![], cell: p(cell.x as f32, cell.y as f32) });
            for k in 0..view.ItemCount(SVGIO_ALLVIEW)?.min(MOST) {
                let item = Item(view.Item(k)?);
                let at = view.GetItemPosition(item.0)?;
                let name = view.GetItem::<IShellItem>(k)?.GetDisplayName(SIGDN_PARENTRELATIVEPARSING)?;
                let id = number(name.as_wide());
                CoTaskMemFree(Some(name.0.cast_const().cast()));
                icons.all.push(Icon { id, mid: p((at.x + to_mid[0]) as f32, (at.y + to_mid[1]) as f32), half: size as f32 * 0.5 });
                items.insert(id, item);
            }
            Ok(Some((Self { view, items, to_mid }, icons)))
        }
    }
    /// Where the middle of its picture is now.
    pub fn place(&self, id: u64) -> Option<[i32; 2]> {
        let item = self.items.get(&id)?;
        // SAFETY: as above.
        let at = unsafe { self.view.GetItemPosition(item.0) }.ok()?;
        Some([at.x + self.to_mid[0], at.y + self.to_mid[1]])
    }
    /// It goes there. Nothing else of it, or of the list, changes.
    pub fn put(&self, id: u64, mid: [i32; 2]) -> Result<()> {
        let Some(item) = self.items.get(&id) else { return Ok(()) };
        let (to, items) = (POINT { x: mid[0] - self.to_mid[0], y: mid[1] - self.to_mid[1] }, [item.0.cast_const()]);
        // SAFETY: one item and one place, both alive for the call. (`SVSI_POSITIONITEM` alone: it is not chosen by it.)
        unsafe { self.view.SelectAndPositionItems(1, items.as_ptr(), Some(&to), SVSI_POSITIONITEM.0 as u32) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn an_icon_is_known_again_by_a_number() {
        let of = |s: &str| number(&s.encode_utf16().collect::<Vec<_>>());
        assert_eq!(of("made up.lnk"), of("made up.lnk"));
        assert_ne!(of("made up.lnk"), of("made up 2.lnk"));
    }
}
