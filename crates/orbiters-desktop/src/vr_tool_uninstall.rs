//! A tool that starts with VRChat taken off this computer (batch 1233; whose it is: [`orbiters_core::tool_origin`]). N4N0
//! deletes the one program it downloaded itself; Steam and a program's own uninstaller are opened and waited for, and
//! what is said at the end is what is on the disk then.

use orbiters_core::tool_origin::{self as from, Listed};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// VRCVideoCacher's number on Steam's store.
pub const CACHER: u32 = 4_296_960;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// Our copy runs and could not be closed: nothing was removed.
    Running,
    /// Windows did not let our copy be deleted.
    Locked,
    /// Steam or the uninstaller did not open.
    NotOpened,
    /// It is still there: cancelled, or not finished in [`PATIENCE`].
    StillThere,
}

/// How long a person may take in Steam's window or in an uninstaller.
const PATIENCE: Duration = Duration::from_secs(600);

/// Never from a test or a sandboxed app: these are the person's own programs.
fn allowed() -> bool {
    !cfg!(test) && !crate::vr_start::sandboxed()
}

/// N4N0's own copy of VRCVideoCacher at `exe`. `another`: another copy (Steam's) stays, and with it what both share.
pub fn ours(exe: &Path, another: bool) -> Result<(), Failure> {
    if !allowed() {
        return Err(Failure::NotOpened);
    }
    let tools = orbiters_core::paths::vrchat_log_dir().map(|d| d.join("Tools"));
    remove_ours(exe, another, tools.as_deref(), stop, own_uninstall)
}

fn remove_ours(exe: &Path, another: bool, vrchat_tools: Option<&Path>, stop: impl FnOnce(&Path) -> bool, own_uninstall: impl FnOnce(&Path)) -> Result<(), Failure> {
    if !stop(exe) {
        return Err(Failure::Running);
    }
    if !another {
        if let Some(tools) = vrchat_tools {
            put_back_player(tools);
        }
        own_uninstall(exe);
    }
    // Its file stays held for a moment after its end.
    let until = Instant::now() + Duration::from_secs(5);
    while let Err(e) = std::fs::remove_file(exe) {
        if e.kind() == std::io::ErrorKind::NotFound {
            break;
        }
        if Instant::now() >= until {
            log_warn!("VR play's tools: {exe} could not be deleted: {e}", exe = exe.display(), e = e); // i18n: not shown (a log's line)
            return Err(Failure::Locked);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    if let Some(folder) = exe.parent() {
        // The one file it writes beside itself, then the folder only when nothing else is in it.
        let _ = std::fs::remove_file(folder.join("VRCVideoCacher.manifest.vrmanifest"));
        let _ = std::fs::remove_dir(folder);
    }
    Ok(())
}

/// VRCVideoCacher puts its own `yt-dlp.exe` in VRChat's Tools folder, VRChat's kept beside it as `.bkp`, and puts that back
/// as it quits: one that was closed from outside did not, and VRChat's players would stay without a working one.
fn put_back_player(tools: &Path) {
    let (now, before) = (tools.join("yt-dlp.exe"), tools.join("yt-dlp.exe.bkp"));
    if !before.is_file() {
        return;
    }
    // It marks its own read-only.
    if let Ok(meta) = std::fs::metadata(&now) {
        let mut rights = meta.permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        rights.set_readonly(false);
        let _ = std::fs::set_permissions(&now, rights);
    }
    if let Err(e) = std::fs::rename(&before, &now) {
        log_warn!("VR play's tools: VRChat's own yt-dlp.exe was not put back: {e}", e = e); // i18n: not shown (a log's line)
    }
}

/// Ends the programs that run from the file `exe`; whether there was one. (Only those of its name are asked where they are.)
#[cfg(windows)]
fn end_copies(exe: &Path) -> bool {
    use orbiters_core::win_process;
    let Some(name) = exe.file_name().map(|n| n.to_string_lossy()) else { return false };
    let copies: Vec<_> = win_process::named(&[&name]).into_iter().filter(|p| win_process::file_of(p.pid).is_some_and(|file| from::same(&file, exe))).collect();
    copies.iter().for_each(|p| _ = win_process::end(p.pid, p.created));
    !copies.is_empty()
}

#[cfg(not(windows))]
fn end_copies(exe: &Path) -> bool {
    let mut system = sysinfo::System::new();
    system.refresh_processes_specifics(sysinfo::ProcessesToUpdate::All, true, sysinfo::ProcessRefreshKind::nothing().with_exe(sysinfo::UpdateKind::Always)); // not on Windows
    let mut any = false;
    for p in system.processes().values().filter(|p| p.exe().is_some_and(|e| from::same(e, exe))) {
        any = true;
        p.kill();
    }
    any
}

/// Closes the copies of the program at `exe` that run (that file's alone). Whether none runs any more.
fn stop(exe: &Path) -> bool {
    let until = Instant::now() + Duration::from_secs(8);
    loop {
        let any = end_copies(exe);
        if !any {
            return true;
        }
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// The publisher's own `--uninstall` (in every release N4N0 installed): its shortcut in VRCX, its entry in SteamVR and the
/// videos it kept. It may ask Windows for the administrator's right; what it does not finish in two minutes is left.
fn own_uninstall(exe: &Path) {
    let mut command = std::process::Command::new(exe);
    command.arg("--uninstall").stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    if let Some(folder) = exe.parent() {
        command.current_dir(folder);
    }
    let Ok(mut child) = crate::children::start_new(&mut command, orbiters_update::starts::FREE_WITHIN) else { return };
    let until = Instant::now() + Duration::from_secs(120);
    while Instant::now() < until {
        if !matches!(child.try_wait(), Ok(None)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Steam asked to remove its application `app`; done once it is in none of its `libraries`.
pub fn steam(app: u32, libraries: &[PathBuf]) -> Result<(), Failure> {
    if !allowed() || !open(&format!("steam://uninstall/{app}"), "") {
        return Err(Failure::NotOpened);
    }
    wait_until(PATIENCE, || !from::steam_has(libraries, app))
}

/// The program's own uninstaller opened; done once `program` is gone.
pub fn uninstaller(listed: &Listed, program: &Path) -> Result<(), Failure> {
    let Some((exe, args)) = from::command(&listed.command) else { return Err(Failure::NotOpened) };
    if !allowed() || !open(&exe.to_string_lossy(), &args) {
        return Err(Failure::NotOpened);
    }
    wait_until(PATIENCE, || !program.exists())
}

fn wait_until(patience: Duration, gone: impl Fn() -> bool) -> Result<(), Failure> {
    let until = Instant::now() + patience;
    loop {
        if gone() {
            return Ok(());
        }
        if Instant::now() >= until {
            return Err(Failure::StillThere);
        }
        std::thread::sleep(Duration::from_millis(500).min(patience));
    }
}

/// The shell's "open", which also asks for the administrator's right when a program needs it.
#[cfg(windows)]
pub fn open(what: &str, args: &str) -> bool {
    use windows::core::{w, HSTRING};
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    if cfg!(test) {
        return false;
    }
    // SAFETY: plain calls with valid, null-terminated strings; COM is released only when this call initialised it.
    unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let result = ShellExecuteW(None, w!("open"), &HSTRING::from(what), &HSTRING::from(args), None, SW_SHOWNORMAL);
        if com.is_ok() {
            CoUninitialize();
        }
        result.0 as usize > 32
    }
}

#[cfg(not(windows))]
pub fn open(_what: &str, _args: &str) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    struct Place(PathBuf);

    impl Place {
        /// Our folder with a stand-in program, and VRChat's Tools folder as VRCVideoCacher leaves it.
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("tool-uninstall-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(root.join("ours")).unwrap();
            std::fs::create_dir_all(root.join("Tools")).unwrap();
            std::fs::create_dir_all(root.join("settings")).unwrap();
            for (file, text) in [("ours/VRCVideoCacher.exe", "program"), ("ours/VRCVideoCacher.manifest.vrmanifest", "{}"), ("Tools/yt-dlp.exe", "stub"), ("Tools/yt-dlp.exe.bkp", "VRChat's"), ("settings/Config.json", "{}")] {
                std::fs::write(root.join(file), text).unwrap();
            }
            let stub = root.join("Tools/yt-dlp.exe");
            let mut rights = std::fs::metadata(&stub).unwrap().permissions();
            rights.set_readonly(true);
            std::fs::set_permissions(&stub, rights).unwrap();
            Self(root)
        }
        fn exe(&self) -> PathBuf {
            self.0.join("ours").join("VRCVideoCacher.exe")
        }
        fn player(&self) -> String {
            std::fs::read_to_string(self.0.join("Tools/yt-dlp.exe")).unwrap()
        }
    }

    impl Drop for Place {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn our_copy_goes_and_its_settings_and_vrchats_player_stay() {
        let place = Place::new();
        let asked = Cell::new(false);
        assert_eq!(remove_ours(&place.exe(), false, Some(&place.0.join("Tools")), |_| true, |exe| asked.set(exe.is_file())), Ok(()));
        assert!(asked.get(), "its own uninstall ran while it was there");
        assert!(!place.0.join("ours").exists());
        assert_eq!(place.player(), "VRChat's");
        assert!(!place.0.join("Tools/yt-dlp.exe.bkp").exists() && place.0.join("settings/Config.json").is_file());
    }

    #[test]
    fn beside_steams_copy_only_our_program_goes() {
        let place = Place::new();
        std::fs::write(place.0.join("ours/theirs.txt"), "a file of the person's").unwrap();
        assert_eq!(remove_ours(&place.exe(), true, Some(&place.0.join("Tools")), |_| true, |_| panic!("it would take what Steam's copy uses")), Ok(()));
        assert!(!place.exe().exists() && place.0.join("ours/theirs.txt").is_file());
        assert_eq!(place.player(), "stub");
    }

    #[test]
    fn a_copy_that_does_not_close_is_left_whole() {
        let place = Place::new();
        assert_eq!(remove_ours(&place.exe(), false, Some(&place.0.join("Tools")), |_| false, |_| panic!()), Err(Failure::Running));
        assert!(place.exe().is_file());
        assert_eq!(place.player(), "stub");
    }

    #[cfg(windows)]
    #[test]
    fn a_program_windows_holds_is_said_to_be_still_there() {
        use std::os::windows::fs::OpenOptionsExt;
        let place = Place::new();
        let held = std::fs::OpenOptions::new().read(true).share_mode(1).open(place.exe()).unwrap();
        assert_eq!(remove_ours(&place.exe(), true, None, |_| true, |_| ()), Err(Failure::Locked));
        drop(held);
        assert!(place.exe().is_file());
    }

    /// A stand-in program of its own folder is closed; another copy of it goes on.
    #[cfg(windows)]
    #[test]
    fn only_the_copy_at_that_path_is_closed() {
        use std::os::windows::process::CommandExt;
        let place = Place::new();
        let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32").join("cmd.exe");
        let (one, two) = (place.0.join("ours").join("Standin.exe"), place.0.join("settings").join("Standin.exe"));
        let run = |at: &Path| {
            std::fs::copy(&system, at).unwrap();
            std::process::Command::new(at).args(["/d", "/q"]).creation_flags(0x0800_0000).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).spawn().unwrap()
        };
        let (mut first, mut second) = (run(&one), run(&two));
        assert!(stop(&one));
        assert!(first.try_wait().unwrap().is_some() && second.try_wait().unwrap().is_none());
        second.kill().unwrap();
        second.wait().unwrap();
    }

    #[test]
    fn a_removal_that_was_cancelled_is_not_called_done() {
        assert_eq!(wait_until(Duration::from_millis(5), || false), Err(Failure::StillThere));
        let looks = Cell::new(0);
        assert_eq!(wait_until(Duration::from_secs(5), || { looks.set(looks.get() + 1); looks.get() > 1 }), Ok(()));
        assert_eq!(steam(1, &[]), Err(Failure::NotOpened), "never opened from a test");
    }
}
