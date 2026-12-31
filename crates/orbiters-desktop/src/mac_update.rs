//! Installing an update on the Mac, where the setup's work falls to the app: an update is the whole application, zipped.
//! This program, started again from inside the application it replaces, waits for the app to quit, unpacks the archive beside
//! it, checks it (the application it should be, its code signature whole), swaps it in with a rename, putting the old one back
//! if that fails, and opens it again. A running program may lose its files: the system keeps them until it ends. A copy
//! elsewhere would not do, since macOS kills a copy of a hardened program outside its application. The archive was checked
//! against the signed release's size and SHA-256 before it got here.
//!
//! An update that waits as the person quits is installed the same way then, and the app stays closed ([`start_at_quit`]). For as long as
//! that works it holds a lock ([`AtWork`]): an app started meanwhile would run files that are being replaced, so it leaves a word
//! ([`left_to_the_update`]) and goes, and is opened once the new version is in place. The two applications change places in one rename: one is
//! never half there, whenever the computer goes off.

use orbiters_core::app_log::OrLog as _;
use anyhow::Context as _;
use orbiters_i18n::tr;
use orbiters_update::{MAC_APP, MAC_BUNDLE_ID};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// The app gets this long to finish and quit (a reconstruction is stopped, a call hung up).
const QUIT_WAIT: Duration = Duration::from_secs(120);

/// Starts this program again to install `archive` over the application at `bundle` once this app has quit, and open it again
/// (`hidden`: in the menu bar, as it was).
pub fn start(archive: &Path, bundle: &Path, hidden: bool) -> std::io::Result<()> {
    spawn(archive, bundle, if hidden { "hidden" } else { "window" }).map(drop)
}

/// The same as the person quits: nothing opens afterwards, unless the app is started meanwhile.
pub fn start_at_quit(archive: &Path, bundle: &Path) -> std::io::Result<Child> {
    spawn(archive, bundle, CLOSED)
}

/// How the app is after an update made at a Quit.
const CLOSED: &str = "closed";

fn spawn(archive: &Path, bundle: &Path, how: &str) -> std::io::Result<Child> {
    let mut cmd = Command::new(std::env::current_exe()?);
    cmd.arg("--apply-update").arg(archive).arg(bundle).arg(std::process::id().to_string()).arg(how);
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    // Its own process group: nothing that ends this app ends it.
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    cmd.spawn()
}

/// An update made at a Quit, for as long as this is kept: the lock on a file of the app's own folder, which ends with the process that
/// holds it, and beside it the word of an app started meanwhile.
struct AtWork {
    lock: std::fs::File,
    word: PathBuf,
}

/// How the app that was started meanwhile is to open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Open {
    Window,
    Hidden,
}

fn lock_file(folder: &Path) -> std::io::Result<std::fs::File> {
    std::fs::File::options().create(true).truncate(false).write(true).open(folder.join("update-at-quit.lock"))
}

fn word_file(folder: &Path) -> PathBuf {
    folder.join("update-at-quit.open")
}

impl AtWork {
    /// None: another one works, or the folder cannot be written.
    fn begin(folder: &Path) -> Option<Self> {
        let lock = lock_file(folder).ok()?;
        // (Whoever looks whether it is held holds it for an instant.)
        (0..100).any(|_| lock.try_lock().is_ok() || { std::thread::sleep(Duration::from_millis(10)); false }).then_some(())?;
        let word = word_file(folder);
        let _ = std::fs::remove_file(&word);
        Some(Self { lock, word })
    }

    /// It is done: an app started from here on runs. The word left until now, taken.
    fn over(self) -> Option<Open> {
        // (Given back by name: closed only, a program being started this instant would hold it on for the moment it has our files.)
        let _ = self.lock.unlock();
        drop(self.lock);
        take(&self.word)
    }
}

/// The word, taken by whoever removes it.
fn take(word: &Path) -> Option<Open> {
    let how = std::fs::read(word).ok()?;
    std::fs::remove_file(word).ok()?;
    Some(if how == b"hidden" { Open::Hidden } else { Open::Window })
}

fn works(folder: &Path) -> bool {
    lock_file(folder).is_ok_and(|f| matches!(f.try_lock(), Err(std::fs::TryLockError::WouldBlock)))
}

/// Whether an update made at a Quit works now.
pub fn at_work() -> bool {
    works(&orbiters_core::paths::config_dir())
}

/// Whether the start of this app is left to an update made at the last Quit, which then opens it (`hidden`: as it was started).
pub fn left_to_the_update(hidden: bool) -> bool {
    left_to(&orbiters_core::paths::config_dir(), hidden)
}

fn left_to(folder: &Path, hidden: bool) -> bool {
    if !works(folder) {
        return false;
    }
    let word = word_file(folder);
    // One who wants the window is not made to do without by one who does not.
    if !(hidden && word.exists()) && std::fs::write(&word, if hidden { "hidden" } else { "window" }).is_err() {
        return false;
    }
    // Done while the word was written: it was read, or it is taken back and this app goes on.
    works(folder) || take(&word).is_none()
}

/// `--apply-update <archive> <application> <the app's process> <hidden|window>`.
pub fn run(args: &[String]) -> anyhow::Result<()> {
    orbiters_core::settings::Settings::speak_saved_language();
    let [archive, bundle, pid, how] = args else { anyhow::bail!("--apply-update <archive> <application> <process> <hidden|window>") };
    let (archive, bundle) = (PathBuf::from(archive), PathBuf::from(bundle));
    let pid = pid.parse().context("not a process id")?; // i18n: not shown (this helper is started with its arguments by the app, nobody types them)
    if how == CLOSED {
        return at_quit(&archive, &bundle, pid);
    }
    let hidden = how == "hidden";
    wait_for(pid);
    // Whatever happened, an app opens at the end: this version if it went wrong.
    if let Err(e) = apply(&archive, &bundle) {
        log_warn!("the update did not install: {e:#}", e = e);
        failed(&e);
    }
    open(&bundle, hidden)
}

fn failed(e: &anyhow::Error) {
    tell(&tr!("The update could not be installed: {error}\n\nThis version opens again. You can install the new one by hand from the disk image.", error = format!("{e:#}")));
}

/// The update of a Quit: without a word on screen, and the app stays closed, unless it was started meanwhile.
fn at_quit(archive: &Path, bundle: &Path, pid: u32) -> anyhow::Result<()> {
    let work = AtWork::begin(&orbiters_core::paths::config_dir()).context("another update is at work")?; // i18n: not shown (the log)
    // An app that hangs as it quits keeps its files: the update stays on offer in it.
    let done = if wait_for(pid) { apply(archive, bundle) } else { Err(anyhow::anyhow!("the app did not quit")) }; // i18n: not shown (the log)
    if let Err(e) = &done {
        log_warn!("the update did not install at quit: {e:#}", e = e);
    }
    let Some(how) = work.over() else { return Ok(()) };
    if let (Err(e), Open::Window) = (&done, how) {
        failed(e);
    }
    open(bundle, how == Open::Hidden)
}

fn open(bundle: &Path, hidden: bool) -> anyhow::Result<()> {
    let mut open = Command::new("/usr/bin/open");
    open.arg(bundle);
    if hidden {
        open.args(["--args", "--hidden"]);
    }
    open.status().context("open")?;
    Ok(())
}

/// Until the process is gone, or for [`QUIT_WAIT`]: whether it is gone.
fn wait_for(pid: u32) -> bool {
    let pid = sysinfo::Pid::from_u32(pid);
    let mut system = sysinfo::System::new();
    let started = Instant::now();
    while started.elapsed() < QUIT_WAIT {
        system.refresh_processes_specifics(sysinfo::ProcessesToUpdate::Some(&[pid]), true, sysinfo::ProcessRefreshKind::nothing());
        if system.process(pid).is_none() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    false
}

/// What an update that was cut short (the computer went off) left beside the application: its number is no process' any more.
fn tidy(bundle: &Path) {
    let Some(parent) = bundle.parent().filter(|_| bundle.is_dir()) else { return };
    for left in std::fs::read_dir(parent).into_iter().flatten().flatten() {
        let name = left.file_name();
        let of = name.to_str().and_then(|n| n.strip_prefix(".orbiters-update-").or_else(|| n.strip_prefix(".orbiters-old-"))).and_then(|pid| pid.parse::<u32>().ok());
        if of.is_some_and(|pid| orbiters_core::mac_process::process(pid).is_none()) {
            let _ = std::fs::remove_dir_all(left.path());
        }
    }
}

/// Whether `bundle` is on a disk that cannot be written: the disk image it came in, or the read-only copy macOS runs of an app that was
/// never moved. An update cannot replace it there (production 60285).
pub fn on_a_read_only_disk(bundle: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt as _;
    let Ok(path) = std::ffi::CString::new(bundle.as_os_str().as_bytes()) else { return false };
    let mut disk = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: a path that ends in zero, and room for what the system writes about its disk; read only once it says it did.
    unsafe { libc::statfs(path.as_ptr(), disk.as_mut_ptr()) == 0 && disk.assume_init().f_flags & libc::MNT_RDONLY as u32 != 0 }
}

fn apply(archive: &Path, bundle: &Path) -> anyhow::Result<()> {
    let parent = bundle.parent().with_context(|| tr("the application is in no folder"))?;
    // Beside the application: on its volume, so that the swap is a rename.
    tidy(bundle);
    let unpacked = parent.join(format!(".orbiters-update-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&unpacked);
    std::fs::create_dir_all(&unpacked).with_context(|| tr!("{path} cannot be written", path = parent.display()))?;
    let result = (|| {
        run_tool(Command::new("/usr/bin/ditto").args(["-x", "-k"]).arg(archive).arg(&unpacked)).context("unpacking")?;
        let new = unpacked.join(MAC_APP);
        check(&new)?;
        swap(&new, bundle)
    })();
    let _ = std::fs::remove_dir_all(&unpacked);
    result
}

/// The application unpacked is this app's, with its signature whole.
fn check(new: &Path) -> anyhow::Result<()> {
    let id = run_tool(Command::new("/usr/bin/plutil").args(["-extract", "CFBundleIdentifier", "raw"]).arg(new.join("Contents/Info.plist"))).with_context(|| tr("its Info.plist"))?;
    anyhow::ensure!(id.trim() == MAC_BUNDLE_ID, "{}", tr!("it is another application ({id})", id = id.trim()));
    run_tool(Command::new("/usr/bin/codesign").args(["--verify", "--deep", "--strict"]).arg(new)).with_context(|| tr("its signature"))?;
    Ok(())
}

/// `new` takes `bundle`'s place, by one rename that exchanges them: there is an application at `bundle` at every moment. Where the disk
/// cannot do that, by two; if the second fails the old one goes back. The old one is removed last.
fn swap(new: &Path, bundle: &Path) -> anyhow::Result<()> {
    if exchange(new, bundle).is_ok() {
        let _ = std::fs::remove_dir_all(new);
        return Ok(());
    }
    let old = bundle.with_file_name(format!(".orbiters-old-{}", std::process::id()));
    std::fs::rename(bundle, &old).with_context(|| tr!("{path} cannot be moved", path = bundle.display()))?;
    if let Err(e) = std::fs::rename(new, bundle) {
        std::fs::rename(&old, bundle).with_context(|| tr!("the old version could not be put back from {path}", path = old.display()))?;
        return Err(e).with_context(|| tr!("{path} cannot be replaced", path = bundle.display()));
    }
    let _ = std::fs::remove_dir_all(&old);
    Ok(())
}

fn exchange(one: &Path, other: &Path) -> std::io::Result<()> {
    use std::os::unix::ffi::OsStrExt as _;
    let c = |path: &Path| std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(std::io::Error::other);
    let (one, other) = (c(one)?, c(other)?);
    // SAFETY: two paths that live through the call.
    if unsafe { libc::renamex_np(one.as_ptr(), other.as_ptr(), libc::RENAME_SWAP) } == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) }
}

fn run_tool(cmd: &mut Command) -> anyhow::Result<String> {
    let out = cmd.output()?;
    anyhow::ensure!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr).trim());
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// A dialog, since no window of ours is open here.
fn tell(message: &str) {
    let text = message.replace('\\', "\\\\").replace('"', "\\\"");
    Command::new("/usr/bin/osascript").args(["-e", &format!("display alert \"Orbiters - N4N0\" message \"{text}\" as warning")]).status().or_log("a program could not be started");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{atomic::{AtomicBool, Ordering}, Arc};

    fn stand_in(dir: &Path, version: &str) -> PathBuf {
        let app = dir.join(MAC_APP);
        std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        std::fs::write(app.join("Contents/MacOS/version"), version).unwrap();
        app
    }

    #[test]
    fn the_swap_puts_the_new_one_in_place_and_leaves_nothing_of_the_old() {
        let root = std::env::temp_dir().join(format!("orbiters-swap-{}", uuid::Uuid::new_v4()));
        let apps = root.join("Applications");
        let unpacked = root.join("unpacked");
        std::fs::create_dir_all(&apps).unwrap();
        std::fs::create_dir_all(&unpacked).unwrap();
        let bundle = stand_in(&apps, "old");
        let new = stand_in(&unpacked, "new");
        swap(&new, &bundle).unwrap();
        assert_eq!(std::fs::read_to_string(bundle.join("Contents/MacOS/version")).unwrap(), "new");
        assert_eq!(std::fs::read_dir(&apps).unwrap().count(), 1, "the old one is gone");
        assert!(!new.exists());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_swap_that_fails_puts_the_old_one_back() {
        let root = std::env::temp_dir().join(format!("orbiters-swap-{}", uuid::Uuid::new_v4()));
        let apps = root.join("Applications");
        std::fs::create_dir_all(&apps).unwrap();
        let bundle = stand_in(&apps, "old");
        let nothing_there = root.join("unpacked").join(MAC_APP);
        assert!(swap(&nothing_there, &bundle).is_err());
        assert_eq!(std::fs::read_to_string(bundle.join("Contents/MacOS/version")).unwrap(), "old");
        assert_eq!(std::fs::read_dir(&apps).unwrap().count(), 1, "nothing is left beside it");
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// The app started while an update of a Quit works leaves its start to it; with none at work, or one just done, it runs. A word is
    /// taken by one of the two, never by both or none.
    #[test]
    fn an_app_started_while_the_update_works_is_opened_after_it() {
        let folder = std::env::temp_dir().join(format!("orbiters-at-quit-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&folder).unwrap();
        assert!(!works(&folder) && !left_to(&folder, false), "none at work");
        assert!(!word_file(&folder).exists());
        let work = AtWork::begin(&folder).unwrap();
        assert!(works(&folder) && AtWork::begin(&folder).is_none());
        assert_eq!(work.over(), None, "nobody started the app: it stays closed");
        let work = AtWork::begin(&folder).unwrap();
        assert!(left_to(&folder, true) && left_to(&folder, false) && left_to(&folder, true));
        assert_eq!(work.over(), Some(Open::Window), "the person wants its window, whoever else started it");
        assert!(!works(&folder) && !left_to(&folder, false));
        // (Beside programs being started, which have our open files for a moment.)
        let done = Arc::new(AtomicBool::new(false));
        let starts = done.clone();
        let starter = std::thread::spawn(move || while !starts.load(Ordering::Relaxed) { Command::new("/usr/bin/true").status().unwrap(); });
        for _ in 0..200 {
            let work = AtWork::begin(&folder).unwrap();
            let there = folder.clone();
            let app = std::thread::spawn(move || left_to(&there, false));
            let opened = work.over().is_some();
            assert!(app.join().unwrap() == opened, "one of the two opens it");
        }
        done.store(true, Ordering::Relaxed);
        starter.join().unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
    }

    /// What an update cut short left goes at the next one; what one at work uses stays.
    #[test]
    fn what_a_cut_short_update_left_goes() {
        let root = std::env::temp_dir().join(format!("orbiters-tidy-{}", uuid::Uuid::new_v4()));
        let bundle = stand_in(&root, "here");
        let (gone, works) = (root.join(".orbiters-update-4000000000"), root.join(format!(".orbiters-update-{}", std::process::id())));
        for dir in [&gone, &works, &root.join("Another.app")] {
            std::fs::create_dir_all(dir).unwrap();
        }
        tidy(&bundle);
        assert!(!gone.exists() && works.exists() && root.join("Another.app").exists() && bundle.exists());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn another_application_is_refused() {
        let root = std::env::temp_dir().join(format!("orbiters-check-{}", uuid::Uuid::new_v4()));
        let app = stand_in(&root, "x");
        std::fs::write(
            app.join("Contents/Info.plist"),
            r#"<?xml version="1.0"?><plist version="1.0"><dict><key>CFBundleIdentifier</key><string>com.someone.else</string></dict></plist>"#,
        )
        .unwrap();
        let error = check(&app).unwrap_err().to_string();
        assert!(error.contains("another application"), "{error}");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
