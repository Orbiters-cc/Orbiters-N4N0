//! A word when something changes in a folder, from the system, so that nobody looks again and again at files that stay as
//! they are (review 1124, XCT-23). On Windows (`FindFirstChangeNotification`): one sleeping thread for all the folders given,
//! each also followed from the folder above it, so that one moved away or made again is followed where it is now.
//! On Linux (inotify) as well: a watch on each folder of a tree, and one on the folder above one that is not there.
//! Elsewhere, and where Windows gives no notice (a folder on some network drives), the caller looks at its own pace, as before:
//! [`watch`] says so.

use std::path::PathBuf;

#[cfg(target_os = "macos")]
pub use macos_watch::{local_folder, subscribe_tree, Subscription};
#[cfg(target_os = "linux")]
pub use linux_watch::{subscribe_tree, Subscription};
#[cfg(windows)]
pub(crate) use windows_watch::information;
#[cfg(windows)]
pub use windows_watch::{subscribe_tree, Subscription};

/// Calls `changed` whenever a file or folder is made, written, renamed or removed in one of `folders`, for as long as the
/// process runs; a folder that is not there yet is waited for, and followed once it is, and one moved away, removed or
/// replaced by another of its name is followed at the one at its path (told then too). It can come several times for one
/// change, and for a change that was undone. False when the system gives no such notice here: the caller looks by itself.
pub fn watch(name: &str, folders: Vec<PathBuf>, changed: impl Fn() + Send + 'static) -> bool {
    #[cfg(windows)]
    {
        windows_watch::watch(name, folders, false, changed)
    }
    #[cfg(target_os = "macos")]
    {
        macos_watch::watch(name, folders, false, changed)
    }
    #[cfg(target_os = "linux")]
    {
        linux_watch::watch(name, folders, false, changed)
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        let _ = (name, folders, changed);
        false
    }
}

/// [`watch`], with what changes in the folders' folders too, at any depth (batch 1213: VRChat sorts its pictures in a folder for each month).
pub fn watch_tree(name: &str, folders: Vec<PathBuf>, changed: impl Fn() + Send + 'static) -> bool {
    #[cfg(windows)]
    {
        windows_watch::watch(name, folders, true, changed)
    }
    #[cfg(target_os = "macos")]
    {
        macos_watch::watch(name, folders, true, changed)
    }
    #[cfg(target_os = "linux")]
    {
        linux_watch::watch(name, folders, true, changed)
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        let _ = (name, folders, changed);
        false
    }
}

#[cfg(windows)]
mod windows_watch {
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};
    use std::time::Duration;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_FAILED, WAIT_OBJECT_0};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification, GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
        FILE_FLAG_BACKUP_SEMANTICS, FILE_NOTIFY_CHANGE, FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE,
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows::Win32::System::Threading::{WaitForMultipleObjects, INFINITE};

    /// A folder followed: the one asked for, or the nearest one above it while it is not there (only for the folders made in it).
    /// One that is there is followed from the folder above it too (the names of the folders there), with which folder it is:
    /// its notice stays with the folder it was opened on, so one moved away or replaced by another of its name is followed
    /// anew, at the one there now (review 1124, W23-verify M1).
    struct Watched {
        wanted: PathBuf,
        there: bool,
        handle: HANDLE,
        above: Option<(Notice, Option<Identity>)>,
    }

    /// A change notification's handle, closed with it.
    struct Notice(HANDLE);

    // SAFETY: a change notification's handle belongs to the process, not to the thread that opened it.
    unsafe impl Send for Notice {}
    unsafe impl Send for Watched {}

    impl Drop for Notice {
        fn drop(&mut self) {
            // SAFETY: opened by `notice`, closed once.
            let _ = unsafe { FindCloseChangeNotification(self.0) };
        }
    }

    impl Drop for Watched {
        fn drop(&mut self) {
            // SAFETY: opened by `open`, closed once.
            let _ = unsafe { FindCloseChangeNotification(self.handle) };
        }
    }

    /// Which folder a path is now: its volume and its number there (another folder made under the same name has another).
    type Identity = (u32, u64);

    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain([0]).collect()
    }

    fn identity(path: &Path) -> Option<Identity> {
        let info = information(path)?;
        Some((info.dwVolumeSerialNumber, (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow)))
    }

    /// What Windows says of the file or folder at `path` ([`crate::FileStamp`] too).
    pub(crate) fn information(path: &Path) -> Option<BY_HANDLE_FILE_INFORMATION> {
        let path = wide(path);
        // SAFETY: a path ending in zero, alive for the call; asks for no access (attributes only), shares everything.
        let file = unsafe { CreateFileW(PCWSTR(path.as_ptr()), 0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, None, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, None) }.ok()?;
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: the handle just opened, closed right after.
        let read = unsafe { GetFileInformationByHandle(file, &mut info) };
        let _ = unsafe { CloseHandle(file) };
        read.ok()?;
        Some(info)
    }

    fn notice(folder: &Path, what: FILE_NOTIFY_CHANGE, tree: bool) -> Option<HANDLE> {
        let path = wide(folder);
        // SAFETY: a path ending in zero, alive for the call.
        unsafe { FindFirstChangeNotificationW(PCWSTR(path.as_ptr()), tree, what) }.ok()
    }

    /// [`open_once`], again while the folder changed during it (batch 1214): one made just after it was found missing (between
    /// the look and the notice above it) was told by nothing, and what then came in it waited for an unrelated change.
    fn open(wanted: &Path, tree: bool) -> Option<Watched> {
        for _ in 0..8 {
            let w = open_once(wanted, tree)?;
            let settled = if w.there { w.above.as_ref().is_none_or(|(_, id)| *id == identity(wanted)) } else { !wanted.is_dir() };
            if settled {
                return Some(w);
            }
        }
        open_once(wanted, tree)
    }

    fn open_once(wanted: &Path, tree: bool) -> Option<Watched> {
        let folder = wanted.ancestors().find(|f| f.is_dir())?;
        let there = folder == wanted;
        // The folder above first: a folder put in its place from now on is told there, even before its own notice is open.
        let above = there.then(|| wanted.parent().and_then(|p| notice(p, FILE_NOTIFY_CHANGE_DIR_NAME, false))).flatten().map(|h| (Notice(h), identity(wanted)));
        let what = if there { FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_SIZE } else { FILE_NOTIFY_CHANGE_DIR_NAME };
        // What is below it too, once it is there (and only then: from a folder above it, all of that folder's would wake it).
        let handle = notice(folder, what, tree && there)?;
        Some(Watched { wanted: wanted.to_path_buf(), there, handle, above })
    }

    pub fn watch(name: &str, folders: Vec<PathBuf>, tree: bool, changed: impl Fn() + Send + 'static) -> bool {
        start(name, folders, tree, changed, None)
    }

    /// The account can retire or change its roots without leaving a permanent
    /// watcher behind. Existing process-lifetime callers still wait indefinitely.
    pub struct Subscription {
        _lifetime: std::sync::Arc<()>,
    }

    pub fn subscribe_tree(folders: Vec<PathBuf>, changed: impl Fn() + Send + 'static) -> Option<Subscription> {
        let lifetime = std::sync::Arc::new(());
        start("folder-subscription", folders, true, changed, Some(std::sync::Arc::downgrade(&lifetime))).then_some(Subscription { _lifetime: lifetime })
    }

    fn start(name: &str, folders: Vec<PathBuf>, tree: bool, changed: impl Fn() + Send + 'static, lifetime: Option<std::sync::Weak<()>>) -> bool {
        let wait = if lifetime.is_some() { 5000 } else { INFINITE };
        let retired = move || lifetime.as_ref().is_some_and(|w| w.strong_count() == 0);
        let opened: Option<Vec<Watched>> = folders.iter().map(|f| open(f, tree)).collect();
        // (Two notices each at most: what one wait can hold.)
        let Some(mut watched) = opened.filter(|w| !w.is_empty() && w.len() <= 32) else { return false };
        std::thread::Builder::new()
            .name(name.into())
            .spawn(move || loop {
                // Each folder's own notice, then the one of the folder above it.
                let handles: Vec<(usize, bool, HANDLE)> =
                    watched.iter().enumerate().flat_map(|(i, w)| std::iter::once((i, false, w.handle)).chain(w.above.as_ref().map(|(n, _)| (i, true, n.0)))).collect();
                let only: Vec<HANDLE> = handles.iter().map(|h| h.2).collect();
                // SAFETY: handles that stay open for the wait.
                let woken = unsafe { WaitForMultipleObjects(&only, false, wait) };
                if retired() {
                    return;
                }
                if woken == windows::Win32::Foundation::WAIT_TIMEOUT {
                    continue;
                }
                let k = woken.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
                let signalled = (woken != WAIT_FAILED).then(|| handles.get(k).copied()).flatten();
                let followed = match signalled {
                    // A folder's name changed beside it: nothing of its own while it is still the folder at its path.
                    Some((i, true, handle)) => {
                        let w = &watched[i];
                        let same = w.above.as_ref().is_some_and(|(_, id)| id.is_some() && identity(&w.wanted) == *id);
                        // SAFETY: the handle that was signalled, still open.
                        if same && unsafe { FindNextChangeNotification(handle) }.is_ok() {
                            continue;
                        }
                        false
                    }
                    // One followed from above is followed anew at each change there: a folder made below may be the next one down.
                    // SAFETY: the handle that was signalled, still open.
                    Some((i, false, handle)) => watched[i].there && watched[i].wanted.is_dir() && unsafe { FindNextChangeNotification(handle) }.is_ok(),
                    None => false,
                };
                if !followed {
                    // It came, it went, it was replaced, or the one above it did: followed anew, at the folder there now.
                    let wanted: Vec<PathBuf> = watched.iter().map(|w| w.wanted.clone()).collect();
                    watched.clear();
                    loop {
                        if retired() { return; }
                        match wanted.iter().map(|f| open(f, tree)).collect::<Option<Vec<Watched>>>() {
                            Some(opened) => {
                                watched = opened;
                                break;
                            }
                            // (a drive taken out: looked for now and then)
                            None => std::thread::sleep(Duration::from_secs(5)),
                        }
                    }
                }
                changed();
            })
            .is_ok()
    }
}

#[cfg(target_os = "linux")]
mod linux_watch {
    use std::collections::HashMap;
    use std::ffi::{CString, OsStr, OsString};
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Weak};
    use std::time::Duration;

    /// What changes in a folder followed: its files (whether one may be run, too) and folders, and the folder itself moved away or removed.
    const OWN: u32 = libc::IN_CREATE | libc::IN_DELETE | libc::IN_MOVED_FROM | libc::IN_MOVED_TO | libc::IN_CLOSE_WRITE | libc::IN_MODIFY | libc::IN_ATTRIB | GONE;
    /// The folder above it: only a folder that comes there is of interest.
    const ABOVE: u32 = libc::IN_CREATE | libc::IN_MOVED_TO | GONE;
    const GONE: u32 = libc::IN_DELETE_SELF | libc::IN_MOVE_SELF;
    /// Folders one watch follows: the system keeps room for a number of them for all the person's programs together.
    const MOST: usize = 4096;
    /// Between two words at least: a file being written tells of every block.
    const PAUSE: Duration = Duration::from_millis(100);

    enum Role {
        /// A folder asked for, or one below it.
        Own { folder: PathBuf, asked: bool },
        /// The nearest folder there above one asked for, and the name that brings it closer.
        Above(OsString),
    }

    struct Watch {
        fd: OwnedFd,
        roles: HashMap<i32, Vec<Role>>,
    }

    /// What a batch of changes asks for.
    #[derive(Default)]
    struct Seen {
        told: bool,
        /// The folders followed are no longer the ones at their paths: all of it is followed anew.
        anew: bool,
    }

    impl Watch {
        /// Follows `folders` as they are now; `None` when the system has no room for it.
        fn open(folders: &[PathBuf], tree: bool) -> Option<Watch> {
            // SAFETY: a plain call; the descriptor it gives is owned from here on.
            let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
            if fd < 0 {
                return None;
            }
            // SAFETY: as above.
            let mut watch = Watch { fd: unsafe { OwnedFd::from_raw_fd(fd) }, roles: HashMap::new() };
            for wanted in folders {
                // Again while the folder came or went during it.
                for _ in 0..8 {
                    let near = wanted.ancestors().find(|f| f.is_dir())?;
                    if near == wanted {
                        // (gone between the look and this: once more)
                        if watch.follow(wanted, OWN, Role::Own { folder: wanted.clone(), asked: true })? {
                            if tree {
                                watch.below(wanted)?;
                            }
                            break;
                        }
                    } else {
                        let next = wanted.strip_prefix(near).ok()?.iter().next()?.to_owned();
                        if watch.follow(near, ABOVE, Role::Above(next.clone()))? && !near.join(&next).is_dir() {
                            break;
                        }
                    }
                }
            }
            Some(watch)
        }

        /// `Some(false)`: the folder is not there (or not to be read); `None`: the system has no room for another.
        fn follow(&mut self, folder: &Path, what: u32, role: Role) -> Option<bool> {
            if self.roles.len() >= MOST {
                return None;
            }
            let Ok(path) = CString::new(folder.as_os_str().as_bytes()) else { return Some(false) };
            // One folder can be followed for two reasons, by one watch: what each wants is added to it.
            // SAFETY: a path that ends in zero, and a descriptor that is open.
            let wd = unsafe { libc::inotify_add_watch(self.fd.as_raw_fd(), path.as_ptr(), what | libc::IN_ONLYDIR | libc::IN_MASK_ADD) };
            if wd < 0 {
                let no_room = matches!(std::io::Error::last_os_error().raw_os_error(), Some(libc::ENOSPC | libc::ENOMEM));
                return (!no_room).then_some(false);
            }
            self.roles.entry(wd).or_default().push(role);
            Some(true)
        }

        /// The folders below `folder`, at any depth. A link to a folder is a file here: what it leads to is not below.
        fn below(&mut self, folder: &Path) -> Option<()> {
            let mut left = vec![folder.to_path_buf()];
            while let Some(at) = left.pop() {
                let Ok(entries) = std::fs::read_dir(&at) else { continue };
                for e in entries.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())) {
                    let one = e.path();
                    if self.follow(&one, OWN, Role::Own { folder: one.clone(), asked: false })? {
                        left.push(one);
                    }
                }
            }
            Some(())
        }

        /// Whether something came within `wait` (milliseconds; -1: however long it takes).
        fn wait(&self, wait: i32) -> bool {
            let mut one = libc::pollfd { fd: self.fd.as_raw_fd(), events: libc::POLLIN, revents: 0 };
            // SAFETY: one descriptor, open for the wait.
            unsafe { libc::poll(&mut one, 1, wait) > 0 }
        }

        fn read(&mut self, tree: bool) -> Seen {
            let mut seen = Seen::default();
            let mut buf = [0u64; 1024];
            let size = std::mem::size_of_val(&buf);
            loop {
                // SAFETY: the buffer and its size.
                let n = unsafe { libc::read(self.fd.as_raw_fd(), buf.as_mut_ptr().cast(), size) };
                if n <= 0 {
                    return seen;
                }
                // SAFETY: what was just read.
                let bytes = unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<u8>(), n as usize) };
                const HEAD: usize = std::mem::size_of::<libc::inotify_event>();
                let mut at = 0;
                while at + HEAD <= bytes.len() {
                    // SAFETY: a whole head, read wherever it lies.
                    let e = unsafe { bytes.as_ptr().add(at).cast::<libc::inotify_event>().read_unaligned() };
                    let name = &bytes[at + HEAD..bytes.len().min(at + HEAD + e.len as usize)];
                    let name = OsStr::from_bytes(name.split(|b| *b == 0).next().unwrap_or_default());
                    at += HEAD + e.len as usize;
                    self.one(e.wd, e.mask, name, tree, &mut seen);
                }
            }
        }

        fn one(&mut self, wd: i32, mask: u32, name: &OsStr, tree: bool, seen: &mut Seen) {
            if mask & libc::IN_Q_OVERFLOW != 0 {
                // More than the system kept: something changed, and a folder made meanwhile is not followed yet.
                (seen.told, seen.anew) = (true, true);
                return;
            }
            let folder = mask & libc::IN_ISDIR != 0;
            let came = mask & (libc::IN_CREATE | libc::IN_MOVED_TO) != 0;
            let mut new = None;
            for role in self.roles.get(&wd).into_iter().flatten() {
                match role {
                    Role::Above(next) => {
                        if mask & GONE != 0 || (folder && came && next == name) {
                            (seen.told, seen.anew) = (true, true);
                        }
                    }
                    Role::Own { folder: at, asked } => {
                        if mask & OWN != 0 {
                            seen.told = true;
                        }
                        // One moved out of the tree would go on being told of; one removed is forgotten by the system.
                        seen.anew |= (*asked && mask & GONE != 0) || (tree && folder && mask & libc::IN_MOVED_FROM != 0);
                        if tree && folder && came {
                            new = Some(at.join(name));
                        }
                    }
                }
            }
            if mask & libc::IN_IGNORED != 0 {
                self.roles.remove(&wd);
            }
            if let Some(new) = new {
                // Followed before it is told, so that what comes in it from now on is told too.
                let fits = self.follow(&new, OWN, Role::Own { folder: new.clone(), asked: false }).and_then(|there| if there { self.below(&new) } else { Some(()) });
                if fits.is_none() {
                    eprintln!("a folder is not followed: the system has no room for more of them");
                }
            }
        }
    }

    pub fn watch(name: &str, folders: Vec<PathBuf>, tree: bool, changed: impl Fn() + Send + 'static) -> bool {
        start(name, folders, tree, changed, None)
    }

    /// A watch that ends when this is dropped (within a few seconds, and nothing is told after it).
    pub struct Subscription {
        _lifetime: Arc<()>,
    }

    pub fn subscribe_tree(folders: Vec<PathBuf>, changed: impl Fn() + Send + 'static) -> Option<Subscription> {
        let lifetime = Arc::new(());
        start("folder-subscription", folders, true, changed, Some(Arc::downgrade(&lifetime))).then_some(Subscription { _lifetime: lifetime })
    }

    fn start(name: &str, folders: Vec<PathBuf>, tree: bool, changed: impl Fn() + Send + 'static, lifetime: Option<Weak<()>>) -> bool {
        let wait = if lifetime.is_some() { 5000 } else { -1 };
        let retired = move || lifetime.as_ref().is_some_and(|w| w.strong_count() == 0);
        let Some(mut watch) = (!folders.is_empty()).then(|| Watch::open(&folders, tree)).flatten() else { return false };
        std::thread::Builder::new()
            .name(name.into())
            .spawn(move || loop {
                let came = watch.wait(wait);
                if retired() {
                    return;
                }
                if !came {
                    // (a wait that ended by itself, or was cut short: never a loop without a rest)
                    std::thread::sleep(PAUSE);
                    continue;
                }
                let seen = watch.read(tree);
                if seen.anew {
                    watch = loop {
                        if retired() {
                            return;
                        }
                        match Watch::open(&folders, tree) {
                            Some(w) => break w,
                            // (no room now: looked for now and then)
                            None => std::thread::sleep(Duration::from_secs(5)),
                        }
                    };
                }
                if seen.told {
                    changed();
                    std::thread::sleep(PAUSE);
                }
            })
            .is_ok()
    }
}

#[cfg(target_os = "macos")]
mod macos_watch {
    use crate::locks::*;
    use core_foundation::array::CFArray;
    use core_foundation::base::TCFType as _;
    use core_foundation::string::CFString;
    use std::ffi::{c_char, c_void, CStr};
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex, OnceLock, Weak};

    type FSEventStreamRef = *mut c_void;
    type ConstFSEventStreamRef = *const c_void;
    type FSEventStreamEventId = u64;
    type FSEventStreamCreateFlags = u32;
    type DispatchQueue = *mut c_void;

    const SINCE_NOW: FSEventStreamEventId = 0xFFFF_FFFF_FFFF_FFFF;
    /// At once, and a word for each file. Never `kFSEventStreamCreateFlagWatchRoot` (0x04): with it the system opens every folder
    /// down to each one followed, and when descriptors run out partway (an app opened by macOS may have 256) it closes descriptor 0
    /// once for each folder it had not come to, whoever has that number now: the link's kqueue once (macOS 27.0), a database one day.
    /// Without it a stream takes no descriptor. What is lost: a folder above one followed, moved away, is not told by itself.
    const STREAM_FLAGS: FSEventStreamCreateFlags = 0x02 | 0x10;
    const MUST_SCAN_SUBDIRS: u32 = 0x01;
    const USER_DROPPED: u32 = 0x02;
    const KERNEL_DROPPED: u32 = 0x04;
    const ROOT_CHANGED: u32 = 0x20;
    const MOUNT: u32 = 0x40;
    const UNMOUNT: u32 = 0x80;
    const RESCAN: u32 = MUST_SCAN_SUBDIRS | USER_DROPPED | KERNEL_DROPPED | ROOT_CHANGED | MOUNT | UNMOUNT;
    /// Coalescing window (seconds): short enough for responsive UI updates, avoids burst chatter.
    const LATENCY_SECS: f64 = 0.05;

    type FSEventStreamCallback = extern "C" fn(
        stream: ConstFSEventStreamRef,
        info: *mut c_void,
        num_events: usize,
        event_paths: *mut c_void,
        event_flags: *const u32,
        event_ids: *const u64,
    );

    #[repr(C)]
    struct FSEventStreamContext {
        version: isize,
        info: *mut c_void,
        retain: Option<extern "C" fn(*const c_void) -> *const c_void>,
        release: Option<extern "C" fn(*const c_void)>,
        copy_description: Option<extern "C" fn(*const c_void) -> *const c_void>,
    }

    #[link(name = "CoreServices", kind = "framework")]
    extern "C" {
        fn FSEventStreamCreate(
            allocator: *const c_void,
            callback: FSEventStreamCallback,
            context: *mut FSEventStreamContext,
            paths_to_watch: *const c_void,
            since_when: FSEventStreamEventId,
            latency: f64,
            flags: FSEventStreamCreateFlags,
        ) -> FSEventStreamRef;
        fn FSEventStreamSetDispatchQueue(stream: FSEventStreamRef, q: DispatchQueue);
        fn FSEventStreamStart(stream: FSEventStreamRef) -> u8;
        fn FSEventStreamStop(stream: FSEventStreamRef);
        fn FSEventStreamInvalidate(stream: FSEventStreamRef);
        fn FSEventStreamRelease(stream: FSEventStreamRef);
    }

    extern "C" {
        fn dispatch_queue_create(label: *const c_char, attr: *const c_void) -> DispatchQueue;
    }

    struct Queue(DispatchQueue);
    // SAFETY: a serial libdispatch queue is safe to share across threads for FSEventStreamSetDispatchQueue.
    unsafe impl Send for Queue {}
    unsafe impl Sync for Queue {}

    fn queue() -> DispatchQueue {
        static Q: OnceLock<Queue> = OnceLock::new();
        Q.get_or_init(|| {
            // SAFETY: NUL-terminated static label, NULL attributes create a serial queue.
            Queue(unsafe { dispatch_queue_create(c"cc.orbiters.folder-watch".as_ptr(), std::ptr::null()) })
        })
        .0
    }

    /// Resolves symlinks on the nearest existing ancestor (e.g. `/var` -> `/private/var`) so
    /// FSEvents' canonical paths match even for folders not yet created on disk.
    fn canonical_path(path: &Path) -> Option<PathBuf> {
        let abs = if path.is_absolute() { path.to_path_buf() } else { std::env::current_dir().ok()?.join(path) };
        let mut tail = Vec::new();
        let mut cur = abs.as_path();
        loop {
            if let Ok(canon) = std::fs::canonicalize(cur) {
                let mut out = canon;
                for part in tail.into_iter().rev() {
                    out.push(part);
                }
                return Some(out);
            }
            let name = cur.file_name()?;
            tail.push(name.to_os_string());
            cur = cur.parent()?;
        }
    }

    pub fn local_folder(path: &Path) -> bool {
        use std::os::unix::ffi::OsStrExt;
        let Ok(name) = std::ffi::CString::new(path.as_os_str().as_bytes()) else { return false };
        let mut stats = std::mem::MaybeUninit::<libc::statfs>::uninit();
        unsafe { libc::statfs(name.as_ptr(), stats.as_mut_ptr()) == 0 && stats.assume_init().f_flags & libc::MNT_LOCAL as u32 != 0 }
    }

    static SUBSCRIBERS: Mutex<Vec<Weak<State>>> = Mutex::new(Vec::new());

    struct State {
        targets: Vec<PathBuf>,
        tree: bool,
        changed: Mutex<Box<dyn Fn() + Send + 'static>>,
    }

    extern "C" fn retain(info: *const c_void) -> *const c_void {
        unsafe { Arc::<State>::increment_strong_count(info.cast()) };
        info
    }

    extern "C" fn release(info: *const c_void) {
        unsafe { Arc::<State>::decrement_strong_count(info.cast()) };
    }

    pub struct Subscription {
        stream: FSEventStreamRef,
        state: Arc<State>,
    }

    unsafe impl Send for Subscription {}

    impl Drop for Subscription {
        fn drop(&mut self) {
            SUBSCRIBERS.locked().retain(|entry| entry.as_ptr() != Arc::as_ptr(&self.state));
            crate::recent::note("a folder watch ended"); // i18n: not shown (the log)
            unsafe {
                FSEventStreamStop(self.stream);
                FSEventStreamInvalidate(self.stream);
                FSEventStreamRelease(self.stream);
            }
        }
    }

    fn matches(event: &Path, target: &Path, tree: bool) -> bool {
        if target.starts_with(event) {
            return true;
        }
        if tree {
            event.starts_with(target)
        } else {
            event.parent() == Some(target)
        }
    }

    extern "C" fn on_events(
        _stream: ConstFSEventStreamRef,
        info: *mut c_void,
        num_events: usize,
        event_paths: *mut c_void,
        event_flags: *const u32,
        _event_ids: *const u64,
    ) {
        if info.is_null() || num_events == 0 {
            return;
        }
        let flags = (!event_flags.is_null()).then(|| unsafe { std::slice::from_raw_parts(event_flags, num_events) });
        if invalidate_all(&SUBSCRIBERS, flags.filter(|_| !event_paths.is_null())) {
            return;
        }
        let state = unsafe { &*(info as *const State) };
        let paths = unsafe { std::slice::from_raw_parts(event_paths as *const *const c_char, num_events) };
        let hit = paths.iter().any(|&p| {
            if p.is_null() {
                return false;
            }
            let Ok(s) = unsafe { CStr::from_ptr(p) }.to_str() else { return false };
            let trimmed = s.trim_end_matches('/');
            let path = Path::new(if trimmed.is_empty() { "/" } else { trimmed });
            state.targets.iter().any(|target| matches(path, target, state.tree))
        });
        if hit {
            (state.changed.locked())();
        }
    }

    fn invalidate_all(subscribers: &Mutex<Vec<Weak<State>>>, flags: Option<&[u32]>) -> bool {
        if flags.is_some_and(|batch| batch.iter().all(|flag| flag & RESCAN == 0)) {
            return false;
        }
        let live: Vec<_> = subscribers.locked().iter().filter_map(Weak::upgrade).collect();
        for subscriber in live {
            (subscriber.changed.locked())();
        }
        true
    }

    pub fn watch(_name: &str, folders: Vec<PathBuf>, tree: bool, changed: impl Fn() + Send + 'static) -> bool {
        subscribe(folders, tree, changed).map(std::mem::forget).is_some()
    }

    pub fn subscribe_tree(folders: Vec<PathBuf>, changed: impl Fn() + Send + 'static) -> Option<Subscription> {
        subscribe(folders, true, changed)
    }

    fn subscribe(folders: Vec<PathBuf>, tree: bool, changed: impl Fn() + Send + 'static) -> Option<Subscription> {
        if folders.is_empty() {
            return None;
        }
        let targets = folders.iter().map(|folder| canonical_path(folder)).collect::<Option<Vec<PathBuf>>>()?;
        let cf_strings: Vec<CFString> = targets.iter().filter_map(|path| {
            path.ancestors().find(|ancestor| ancestor.is_dir())?.to_str().map(CFString::new)
        }).collect();
        if cf_strings.len() != targets.len() {
            return None;
        }
        let array = CFArray::from_CFTypes(&cf_strings);
        let state = Arc::new(State { targets, tree, changed: Mutex::new(Box::new(changed)) });
        let mut ctx = FSEventStreamContext { version: 0, info: Arc::as_ptr(&state).cast_mut().cast(), retain: Some(retain), release: Some(release), copy_description: None };
        // SAFETY: `array` is a valid CFArray of CFString paths; `ctx.info` is valid for the stream's lifetime.
        let stream = unsafe { FSEventStreamCreate(std::ptr::null(), on_events, &mut ctx, array.as_concrete_TypeRef().cast(), SINCE_NOW, LATENCY_SECS, STREAM_FLAGS) };
        if stream.is_null() {
            return None;
        }
        // SAFETY: stream is valid and attached to our serial dispatch queue before starting.
        unsafe {
            FSEventStreamSetDispatchQueue(stream, queue());
            if FSEventStreamStart(stream) == 0 {
                FSEventStreamInvalidate(stream);
                FSEventStreamRelease(stream);
                return None;
            }
        }
        SUBSCRIBERS.locked().push(Arc::downgrade(&state));
        Some(Subscription { stream, state })
    }

    /// A stream refused for want of descriptors closed descriptor 0, whoever had it. In a process of its own: the limit is the whole process's.
    #[test]
    fn following_folders_closes_nobody_s_descriptor_when_they_run_short() {
        if !crate::mac_descriptors::alone("folder_watch::macos_watch::following_folders_closes_nobody_s_descriptor_when_they_run_short") {
            return;
        }
        let root = std::env::temp_dir().canonicalize().unwrap().join(format!("few-descriptors-{}", std::process::id()));
        let folders: Vec<PathBuf> = (0..32).map(|i| root.join(i.to_string())).collect();
        folders.iter().for_each(|f| std::fs::create_dir_all(f).unwrap());
        // SAFETY: plain calls into this test's own variables; descriptor 0 (this process's input, not used) becomes a kqueue.
        let watch = unsafe {
            let few = libc::rlimit { rlim_cur: 64, rlim_max: libc::RLIM_INFINITY };
            let mut now = few;
            assert_eq!(libc::getrlimit(libc::RLIMIT_NOFILE, &mut now), 0);
            assert_eq!(libc::setrlimit(libc::RLIMIT_NOFILE, &libc::rlimit { rlim_max: now.rlim_max, ..few }), 0);
            libc::close(0);
            assert_eq!(libc::kqueue(), 0);
            let watch = subscribe_tree(folders, || {});
            let none = libc::timespec { tv_sec: 0, tv_nsec: 0 };
            let mut event = std::mem::zeroed();
            let polled = libc::kevent(0, std::ptr::null(), 0, &mut event, 1, &none);
            assert_eq!(polled, 0, "somebody's kqueue was closed: {}", std::io::Error::last_os_error());
            watch
        };
        let _ = std::fs::remove_dir_all(&root);
        assert!(watch.is_some(), "the folders are followed all the same");
    }

    #[test]
    fn rotating_gallery_subscriptions_releases_streams_and_callbacks() {
        let root = std::env::temp_dir().canonicalize().unwrap().join(format!("gallery-watch-{}", std::process::id()));
        let live = || SUBSCRIBERS.locked().iter().filter_map(Weak::upgrade).filter(|state| state.targets[0].starts_with(&root)).count();
        let mut current = None;
        let mut callbacks = Vec::new();
        for index in 0..8 {
            let folder = root.join(index.to_string());
            std::fs::create_dir_all(&folder).unwrap();
            current = subscribe_tree(vec![folder], || {});
            callbacks.push(Arc::downgrade(&current.as_ref().unwrap().state));
            assert_eq!(live(), 1);
        }
        drop(current);
        assert_eq!(live(), 0);
        for _ in 0..2000 {
            if callbacks.iter().all(|state| state.strong_count() == 0) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(callbacks.iter().all(|state| state.strong_count() == 0));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rescan_flags_override_path_filters_and_parents_match() {
        let (sender, receiver) = std::sync::mpsc::channel();
        let states = ["/first", "/second"].map(|root| {
            let sender = sender.clone();
            Arc::new(State { targets: vec![root.into()], tree: false, changed: Mutex::new(Box::new(move || sender.send(root).unwrap())) })
        });
        let subscribers = Mutex::new(states.iter().map(Arc::downgrade).collect());
        for flag in [1, 2, 4, 32, 64, 128] {
            assert!(invalidate_all(&subscribers, Some(&[0x100, flag])));
            assert_eq!(receiver.try_iter().collect::<Vec<_>>(), ["/first", "/second"]);
        }
        assert!(!invalidate_all(&subscribers, Some(&[0x100])));
        assert!(receiver.try_recv().is_err());
        let target = Path::new("/tmp/gallery/new");
        assert!(matches(Path::new("/tmp/gallery"), target, false));
        assert!(!matches(Path::new("/tmp/gallery2"), target, true));
        assert!(local_folder(&std::env::temp_dir()));
        assert!(!local_folder(&std::env::temp_dir().join("\0")));
    }
}

#[cfg(all(test, any(windows, target_os = "macos", target_os = "linux")))]
mod tests {
    #[cfg(target_os = "macos")]
    use crate::locks::*;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    /// Until nothing is told any more. A Mac also tells of what was made in the moment before a watch began (its journal takes it in
    /// a little later: always at once after, never after 50 ms), which is one look too many and no fault.
    fn settle(rx: &mpsc::Receiver<()>) {
        let until = Instant::now() + Duration::from_secs(10);
        while rx.recv_timeout(Duration::from_millis(500)).is_ok() {
            assert!(Instant::now() < until, "told without end");
        }
    }

    #[cfg(target_os = "macos")]
    static ROOT_CHANGES: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn what_changes_in_a_folder_is_told_and_nothing_else_is() {
        #[cfg(target_os = "macos")]
        let _isolate = ROOT_CHANGES.locked();
        let root = std::env::temp_dir().join(format!("orbiters-watch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (a, b) = (root.join("a"), root.join("later").join("b"));
        std::fs::create_dir_all(&a).unwrap();
        let (tx, rx) = mpsc::channel();
        let told = move || {
            let _ = tx.send(());
        };
        assert!(super::watch("watch-test", vec![a.clone(), b.clone()], told));
        let told = || {
            let first = rx.recv_timeout(Duration::from_secs(10)).is_ok();
            // (one change can be told more than once)
            while rx.recv_timeout(Duration::from_millis(200)).is_ok() {}
            first
        };
        settle(&rx);
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err(), "nothing changed");
        std::fs::write(a.join("file"), "one").unwrap();
        assert!(told(), "a file made");
        std::fs::write(a.join("file"), "two!").unwrap();
        assert!(told(), "written again in place");
        std::fs::rename(a.join("file"), a.join("other")).unwrap();
        assert!(told(), "renamed");
        std::fs::remove_file(a.join("other")).unwrap();
        assert!(told(), "removed");
        // A folder that was not there: followed once it is.
        std::fs::create_dir_all(&b).unwrap();
        assert!(told(), "the folders above it were made");
        std::fs::write(b.join("file"), "one").unwrap();
        assert!(told(), "in the folder that came later");
        std::fs::write(root.join("beside"), "x").unwrap();
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err(), "what is beside them is not theirs");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Batch 1213: VRChat saves each picture in a folder of its month, made the first time that month: a whole tree is followed, and a picture in a month
    /// folder made after the watch began is told; one folder's watch alone (`watch`) does not see it.
    #[test]
    fn a_tree_is_followed_at_any_depth() {
        #[cfg(target_os = "macos")]
        let _isolate = ROOT_CHANGES.locked();
        let root = std::env::temp_dir().join(format!("orbiters-watch-tree-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let pictures = root.join("VRChat");
        std::fs::create_dir_all(pictures.join("2026-11")).unwrap();
        let (tree_tx, tree_rx) = mpsc::channel();
        let (flat_tx, flat_rx) = mpsc::channel();
        assert!(super::watch_tree("watch-tree-test", vec![pictures.clone()], move || {
            let _ = tree_tx.send(());
        }));
        assert!(super::watch("watch-flat-test", vec![pictures.clone()], move || {
            let _ = flat_tx.send(());
        }));
        let drain = |rx: &mpsc::Receiver<()>| while rx.recv_timeout(Duration::from_millis(300)).is_ok() {};
        settle(&tree_rx);
        settle(&flat_rx);
        std::fs::write(pictures.join("2026-11").join("VRChat_1.png"), "one").unwrap();
        assert!(tree_rx.recv_timeout(Duration::from_secs(10)).is_ok(), "a picture in a month's folder");
        assert!(flat_rx.recv_timeout(Duration::from_millis(300)).is_err(), "one folder's watch does not see below it");
        drain(&tree_rx);
        std::fs::create_dir(pictures.join("2026-12")).unwrap();
        drain(&tree_rx);
        drain(&flat_rx);
        std::fs::write(pictures.join("2026-12").join("VRChat_2.png"), "two").unwrap();
        assert!(tree_rx.recv_timeout(Duration::from_secs(10)).is_ok(), "a picture in a month's folder made since");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_folder_replaced_by_another_of_its_name_is_followed_at_the_new_one() {
        #[cfg(target_os = "macos")]
        let _isolate = ROOT_CHANGES.locked();
        let root = std::env::temp_dir().join(format!("orbiters-watch-replaced-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let requests = root.join("requests");
        std::fs::create_dir_all(&requests).unwrap();
        let (tx, rx) = mpsc::channel();
        assert!(super::watch("watch-replaced-test", vec![requests.clone()], move || {
            let _ = tx.send(());
        }));
        let drain = || while rx.recv_timeout(Duration::from_millis(300)).is_ok() {};
        std::fs::write(requests.join("first"), "one").unwrap();
        assert!(rx.recv_timeout(Duration::from_secs(10)).is_ok(), "the folder is followed");
        drain();
        // Moved away and made again (W23-verify M1): what comes in the new one is told, and what the old one gets is not.
        std::fs::rename(&requests, root.join("old")).unwrap();
        std::fs::create_dir(&requests).unwrap();
        drain();
        std::fs::write(requests.join("second"), "two").unwrap();
        assert!(rx.recv_timeout(Duration::from_secs(10)).is_ok(), "a file made in the folder that replaced it");
        drain();
        std::fs::write(root.join("old").join("third"), "three").unwrap();
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err(), "the folder moved away is no longer this one");
        // Removed, then made again.
        std::fs::remove_dir_all(&requests).unwrap();
        drain();
        std::fs::create_dir(&requests).unwrap();
        drain();
        std::fs::write(requests.join("fourth"), "four").unwrap();
        assert!(rx.recv_timeout(Duration::from_secs(10)).is_ok(), "a file made in the folder made again");
        let _ = std::fs::remove_dir_all(&root);
    }
}
