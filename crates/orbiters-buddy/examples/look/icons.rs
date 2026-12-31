//! A list of icons as the desktop's is one, over a folder of made-up files, in a window of its own on the desktop nobody sees. The
//! desktop's own list is never asked for here.
use crate::rehearse::unseen;
use orbiters_buddy::windows::desk::wide;
use orbiters_buddy::windows::icons::View;
use std::ptr::{null, null_mut};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::*;
use windows::core::{AgileReference, HSTRING};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::StationsAndDesktops::{GetThreadDesktop, SetThreadDesktop};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::WindowsAndMessaging as wm;

const NAME: &str = "N4N0BuddyIcons";
const FILES: usize = 9;
type Work = Box<dyn FnOnce(&IFolderView2) + Send>;

pub struct Stand {
    view: Arc<Mutex<AgileReference<IFolderView2>>>,
    to: Sender<Work>,
    folder: std::path::PathBuf,
}
/// Its window.
pub fn window() -> Option<windows_sys::Win32::Foundation::HWND> {
    let w = unsafe { wm::FindWindowW(wide(NAME).as_ptr(), null()) };
    (!w.is_null()).then_some(w)
}

/// The control in it that draws them.
pub fn list() -> Option<windows_sys::Win32::Foundation::HWND> {
    unsafe extern "system" fn is_it(w: windows_sys::Win32::Foundation::HWND, to: isize) -> i32 {
        let mut name = [0u16; 32];
        let n = unsafe { wm::GetClassNameW(w, name.as_mut_ptr(), 32) } as usize;
        if String::from_utf16_lossy(&name[..n]) != "SysListView32" {
            return 1;
        }
        unsafe { *(to as *mut windows_sys::Win32::Foundation::HWND) = w };
        0
    }
    let mut w: windows_sys::Win32::Foundation::HWND = null_mut();
    unsafe { wm::EnumChildWindows(window()?, Some(is_it), (&raw mut w) as isize) };
    (!w.is_null()).then_some(w)
}

fn place(v: &IFolderView2, k: usize, to: [i32; 2]) {
    unsafe {
        let item = v.Item(k as i32).expect("that icon");
        let ids = [item.cast_const()];
        v.SelectAndPositionItems(1, ids.as_ptr(), Some(&POINT { x: to[0], y: to[1] }), SVSI_POSITIONITEM.0 as u32).expect("put there");
        CoTaskMemFree(Some(item.cast_const().cast()));
    }
}

impl Stand {
    /// `how`: "free", "grid" (they are aligned to one) or "auto" (Windows arranges them).
    pub fn begin(how: &str, at: &str) -> Self {
        assert!(unseen(), "only on the desktop nobody sees");
        let desktop = unsafe { GetThreadDesktop(GetCurrentThreadId()) } as usize;
        let folder = std::env::temp_dir().join(format!("n4n0-buddy-icons-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("a folder of its own");
        for k in 0..FILES {
            std::fs::write(folder.join(format!("made up {k}.txt")), "x").expect("a file");
        }
        let flags = FWF_NOWEBVIEW.0 as u32 | FWF_DESKTOP.0 as u32 | match how { "grid" => FWF_SNAPTOGRID.0 as u32, "auto" => FWF_AUTOARRANGE.0 as u32, _ => 0 };
        let first: Vec<[i32; 3]> = at.split(';').filter(|q| !q.is_empty()).map(|q| { let n: Vec<i32> = q.split(',').map(|x| x.parse().expect("a number")).collect(); [n[0], n[1], n[2]] }).collect();
        let ((to, work), (tell, told), of) = (channel::<Work>(), channel(), folder.clone());
        std::thread::spawn(move || unsafe {
            assert!(SetThreadDesktop(desktop as _) != 0 && unseen());
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().expect("com");
            unsafe extern "system" fn plain(w: windows_sys::Win32::Foundation::HWND, m: u32, a: usize, b: isize) -> isize { unsafe { wm::DefWindowProcW(w, m, a, b) } }
            let me = GetModuleHandleW(null());
            wm::RegisterClassW(&wm::WNDCLASSW { lpfnWndProc: Some(plain), hInstance: me, lpszClassName: wide(NAME).leak().as_ptr(), ..std::mem::zeroed() });
            let (w, h) = (wm::GetSystemMetrics(wm::SM_CXSCREEN), wm::GetSystemMetrics(wm::SM_CYSCREEN));
            let win = wm::CreateWindowExW(wm::WS_EX_NOACTIVATE, wide(NAME).as_ptr(), null(), wm::WS_POPUP | wm::WS_VISIBLE, 0, 0, w, h, null_mut(), null_mut(), me, null());
            wm::SetWindowPos(win, wm::HWND_BOTTOM, 0, 0, 0, 0, wm::SWP_NOMOVE | wm::SWP_NOSIZE | wm::SWP_NOACTIVATE);
            let pump = |ms: u64| {
                let by = std::time::Instant::now() + Duration::from_millis(ms);
                while std::time::Instant::now() < by {
                    let mut m = std::mem::zeroed();
                    while wm::PeekMessageW(&mut m, null_mut(), 0, 0, wm::PM_REMOVE) != 0 {
                        wm::TranslateMessage(&m);
                        wm::DispatchMessageW(&m);
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
            };
            let b: IExplorerBrowser = CoCreateInstance(&ExplorerBrowser, None, CLSCTX_INPROC_SERVER).expect("a list");
            b.Initialize(HWND(win), &RECT { left: 0, top: 0, right: w, bottom: h }, Some(&FOLDERSETTINGS { ViewMode: FVM_ICON.0 as u32, fFlags: flags })).expect("begun");
            let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(of.as_path()), None).expect("the folder");
            b.BrowseToIDList(SHGetIDListFromObject(&item).expect("an id"), SBSP_ABSOLUTE).expect("goes there");
            pump(900);
            let v: IFolderView2 = b.GetCurrentView().expect("its view");
            v.SetViewModeAndIconSize(FVM_ICON, 48).expect("as large as on the desktop");
            v.SetCurrentFolderFlags((FWF_SNAPTOGRID.0 | FWF_AUTOARRANGE.0) as u32 | FWF_NOWEBVIEW.0 as u32, flags).expect("flags");
            pump(300);
            // (It reads the folder in its own time.)
            (0..60).any(|_| v.ItemCount(SVGIO_ALLVIEW).is_ok_and(|n| n as usize == FILES) || { pump(50); false });
            // Where somebody has put them: two columns the avatar gets to, or those that were asked for.
            if flags & FWF_AUTOARRANGE.0 as u32 == 0 {
                let mut cell = POINT::default();
                v.GetSpacing(&mut cell).expect("a grid");
                for k in 0..FILES {
                    place(&v, k, [cell.x * (6 + k as i32 % 3) + 14, h - 40 - cell.y * (2 + k as i32 / 3)]);
                }
                for [k, x, y] in first {
                    place(&v, k as usize, [x, y]);
                }
            }
            pump(200);
            let _ = tell.send(AgileReference::new(&v).expect("for other threads"));
            loop {
                pump(4);
                while let Ok(f) = work.try_recv() {
                    f(&v);
                }
            }
        });
        let view = Arc::new(Mutex::new(told.recv().expect("the list")));
        Self { view, to, folder }
    }
    pub fn view(&self) -> View {
        let of = self.view.clone();
        Arc::new(move || of.lock().unwrap().resolve())
    }
    fn does(&self, f: impl FnOnce(&IFolderView2) + Send + 'static) {
        let (done, is) = channel();
        let _ = self.to.send(Box::new(move |v| {
            f(v);
            let _ = done.send(());
        }));
        let _ = is.recv_timeout(Duration::from_secs(3));
    }
    pub fn put(&self, k: usize, to: [i32; 2]) {
        self.does(move |v| place(v, k, to));
    }
    /// Where each is, and how many are chosen; and what the avatar's own thread reads of it.
    pub fn tells(&self) {
        let view = self.view();
        let _ = std::thread::spawn(move || unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            match orbiters_buddy::windows::icons::List::read(&view) {
                Ok(Some((_, i))) => println!("        reads {} of them, a grid of {:?}", i.all.len(), i.cell),
                Ok(None) => println!("        reads none: they are not to be touched"),
                Err(e) => println!("        reads none: {e}"),
            }
        })
        .join();
        // (As the control has them: that is where it draws them.)
        let of = list().map_or(vec![], |w| {
            (0..FILES).map(|k| { let mut q = [0i32; 2]; unsafe { wm::SendMessageW(w, 0x1010, k, q.as_mut_ptr() as isize) }; format!("{k}:{},{}", q[0], q[1]) }).collect()
        });
        println!("        drawn at {}", of.join(" "));
        self.does(|v| unsafe {
            let all: Vec<String> = (0..v.ItemCount(SVGIO_ALLVIEW).unwrap_or(0))
                .filter_map(|k| {
                    let item = v.Item(k).ok()?;
                    let q = v.GetItemPosition(item).ok()?;
                    CoTaskMemFree(Some(item.cast_const().cast()));
                    Some(format!("{k}:{},{}", q.x, q.y))
                })
                .collect();
            println!("        icons {} ({} chosen)", all.join(" "), v.ItemCount(SVGIO_SELECTION).unwrap_or(-1));
        });
    }
}
impl Drop for Stand {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}
