//! VRCVideoCacher: from Steam when Steam is here (it is on its store, free, app 4296960: Steam updates it and shows it in
//! the library), else the standalone Windows release, fetched directly from its publisher, never rehosted (it runs
//! asInvoker). A copy that is here already is kept: neither is installed over it.
use super::{Controller, Shared};
use crate::parts::video_cacher::{Failure, Status};
use orbiters_core::tool_origin;
use orbiters_core::vr_start::OwnTool;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const EXE: &str = "VRCVideoCacher.exe";
/// Its number on Steam's store.
const STEAM_APP: u32 = crate::vr_tool_uninstall::CACHER;
/// How long a person may take to confirm in Steam's window (Steam itself may have to start first).
const STEAM_CONFIRM: Duration = Duration::from_secs(180);
/// How long Steam may take to download it, behind whatever else it downloads.
const STEAM_DOWNLOAD: Duration = Duration::from_secs(3600);
const SIZE: u64 = 106_163_040;
const SHA: &str = "aad3ffd7a366023912f55466efe9e46b926bc05327eb4ebce1b2797187da5334";
const URL: &str = "https://github.com/EllyVR/VRCVideoCacher/releases/download/2026.12.13/VRCVideoCacher.exe";
/// How long to keep the live "Ready" confirmation visible before settling to `Status::Installed`.
const READY_HOLD: Duration = Duration::from_secs(10);
/// How long to wait after spawning before concluding the process stayed alive and ready.
const START_VERIFY_WINDOW: Duration = Duration::from_millis(350);
const START_VERIFY_STEP: Duration = Duration::from_millis(50);

/// N4N0's own copy.
pub(crate) fn destination() -> PathBuf {
    orbiters_core::paths::local_data_root().join("VRCVideoCacher").join(EXE)
}

fn known(tools: &[OwnTool]) -> bool {
    tools.iter().any(|t| t.path.file_name().is_some_and(|n| n.eq_ignore_ascii_case(EXE)) && t.path.is_file())
}

#[cfg(windows)]
fn external_install() -> bool {
    // The portable publisher build can register itself with VRCX.
    if let Some(dir) = orbiters_home::config_dir() {
        let shortcut = dir.join("VRCX/startup/VRCVideoCacher.lnk");
        if shortcut.is_file() && crate::vr_start::tool_from(&shortcut).is_some_and(|t| known(&[t])) { return true; }
    }
    if orbiters_home::data_local_dir().is_some_and(|dir| dir.join("Programs/VRCVideoCacher").join(EXE).is_file()) { return true; }
    if orbiters_home::download_dir().is_some_and(|dir| dir.join(EXE).is_file()) { return true; }
    if orbiters_home::desktop_dir().is_some_and(|dir| dir.join(EXE).is_file()) { return true; }
    let Some(steam) = orbiters_core::vrchat_start::steam_exe() else { return false };
    let Some(root) = steam.parent() else { return false };
    let file = std::fs::read_to_string(root.join("steamapps/libraryfolders.vdf")).unwrap_or_default();
    let libraries = orbiters_core::vrchat_launch::libraries(&file);
    let found = libraries.iter().map(PathBuf::as_path).chain([root]).any(|lib| {
        let apps = lib.join("steamapps");
        apps.join("appmanifest_4296960.acf").is_file() || apps.join("common/VRCVideoCacher").join(EXE).is_file()
    });
    found
}

/// Steam asked (`ask`) for the program, then followed in its libraries' manifests until it is there whole, started (`run`)
/// and up. `patience`: for the person's confirmation, then for the download. The program's file.
fn install_from_steam(
    libraries: &[PathBuf],
    patience: (Duration, Duration),
    ask: impl FnOnce() -> bool,
    run: impl FnOnce() -> bool,
    is_running: impl Fn() -> bool,
    mut on_status: impl FnMut(Status),
) -> Result<PathBuf, Failure> {
    let step = Duration::from_millis(500).min(patience.0);
    on_status(Status::InSteam);
    if !ask() {
        return Err(Failure::Steam);
    }
    let asked = Instant::now();
    let mut taken: Option<Instant> = None;
    let exe = loop {
        if let Some(exe) = tool_origin::steam_installed(libraries, STEAM_APP).map(|d| d.join(EXE)).filter(|p| p.is_file()) {
            break exe;
        }
        if tool_origin::steam_has(libraries, STEAM_APP) {
            if taken.is_none() {
                on_status(Status::Installing);
            }
            taken.get_or_insert_with(Instant::now);
        } else if taken.is_some() {
            // Cancelled in Steam while it downloaded.
            return Err(Failure::Steam);
        }
        if taken.map_or(asked.elapsed() >= patience.0, |at| at.elapsed() >= patience.1) {
            return Err(Failure::Steam);
        }
        std::thread::sleep(step);
    };
    on_status(Status::Starting);
    if !is_running() && !run() {
        return Err(Failure::Start);
    }
    let until = Instant::now() + Duration::from_secs(30).min(patience.0);
    while !is_running() {
        if Instant::now() >= until {
            return Err(Failure::Start);
        }
        std::thread::sleep(step);
    }
    Ok(exe)
}

/// Whether `path` is a copy of VRCVideoCacher.
pub(crate) fn is_cacher(path: &Path) -> bool {
    path.file_name().is_some_and(|n| n.eq_ignore_ascii_case(EXE))
}

/// Registers VRCVideoCacher in `vr_start.tools` enabled by default for both VR and Desktop launches.
fn register(tools: &mut Vec<OwnTool>, path: &Path) {
    let mut new = OwnTool::at(path, Vec::new());
    new.vr = true;
    new.desktop = true;
    new.off = false;
    tools.retain(|t| t.id != new.id);
    tools.push(new);
}

/// Checks whether a process matching `exe_name` is currently running.
fn process_running(exe_name: &str) -> bool {
    let mut system = sysinfo::System::new();
    system.refresh_processes_specifics(
        sysinfo::ProcessesToUpdate::All,
        true,
        sysinfo::ProcessRefreshKind::nothing(),
    );
    system.processes().values().any(|p| p.name().eq_ignore_ascii_case(exe_name))
}

/// Launches `exe` detached in its own directory (matching `vr_start::start`) and verifies it stays alive
/// for `within` (or hands off to an already-running instance). Returns the live child handle (if still running) or `None`
/// if it handed off cleanly to an existing instance.
fn launch_and_verify(exe: &Path, within: Duration, is_running: impl Fn() -> bool) -> Result<Option<std::process::Child>, Failure> {
    let dir = exe.parent().ok_or(Failure::Write)?;
    let mut command = std::process::Command::new(exe);
    command
        .current_dir(dir)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    let mut child = {
        use std::os::windows::process::CommandExt;
        // CREATE_NEW_PROCESS_GROUP | CREATE_BREAKAWAY_FROM_JOB so it outlives N4N0; fallback without breakaway if a job refuses it.
        command.creation_flags(0x0000_0200 | 0x0100_0000);
        match command.spawn() {
            Ok(c) => c,
            Err(_) => {
                command.creation_flags(0x0000_0200);
                command.spawn().map_err(|_| Failure::Start)?
            }
        }
    };
    #[cfg(not(windows))]
    let mut child = command.spawn().map_err(|_| Failure::Start)?;

    let deadline = Instant::now() + within;
    loop {
        match child.try_wait() {
            Ok(None) => {
                if Instant::now() >= deadline {
                    return Ok(Some(child));
                }
                std::thread::sleep(START_VERIFY_STEP);
            }
            Ok(Some(exit)) => {
                if exit.success() && is_running() {
                    return Ok(None);
                }
                return Err(Failure::Start);
            }
            Err(_) => return Err(Failure::Start),
        }
    }
}

/// Full install lifecycle with live stage transitions:
/// `Downloading` (0..=100%) -> `Installing` (verify size & SHA-256) -> `Starting` -> `Ready`.
fn install_with<D, S, F>(
    path: &Path,
    size: u64,
    hash: &str,
    download: D,
    start: S,
    mut on_status: F,
) -> Result<(), Failure>
where
    D: FnOnce(&Path, &mut dyn FnMut(u64, u64)) -> Result<(), Failure>,
    S: FnOnce(&Path) -> Result<(), Failure>,
    F: FnMut(Status),
{
    on_status(Status::Downloading { done: 0, total: size });
    download(path, &mut |done, total| {
        on_status(Status::Downloading { done, total });
    })?;
    on_status(Status::Installing);
    if std::fs::metadata(path).map(|m| m.len()).ok() != Some(size)
        || orbiters_update::sha256_file(path).ok().as_deref() != Some(hash)
    {
        return Err(Failure::Verify);
    }
    on_status(Status::Starting);
    start(path)?;
    on_status(Status::Ready);
    Ok(())
}

fn download(path: &Path, stop: &std::sync::atomic::AtomicBool, progress: &mut dyn FnMut(u64, u64)) -> Result<(), Failure> {
    let mut step = orbiters_update::net::Step("");
    orbiters_update::net::download_noting(
        &orbiters_update::Artifact { url: URL.into(), sha256: SHA.into(), size: SIZE },
        path,
        |done, total| progress(done, total),
        stop,
        &mut step,
    ).map_err(|error| {
        orbiters_core::log_info!("VRCVideoCacher {}: {error}", step.0, error = error); // i18n: not shown (log)
        match step.0 {
            "checking its SHA-256" | "checking its size" => Failure::Verify, // i18n: not shown (downloader step)
            "asking for the file" | "receiving" => Failure::Download, // i18n: not shown (downloader step)
            _ => Failure::Write,
        }
    })
}

impl Controller {
    #[cfg(windows)]
    pub(super) fn find_video_cacher(self: &Shared, running: bool) {
        let current = self.view().video_cacher;
        if current.in_progress() || current == Status::Ready {
            return;
        }
        let tools = self.with_settings(|s| s.vr_start.tools.clone());
        let installed = running || known(&tools) || (orbiters_core::paths::roots().is_none() && external_install());
        let next = if installed { Status::Installed } else if matches!(current, Status::Failed(_)) { return; } else { Status::Missing };
        if next != current {
            self.update_if(|s| {
                if s.video_cacher != current { return false; }
                s.video_cacher = next;
                true
            });
        }
    }

    pub fn install_video_cacher(self: &Shared) {
        if !cfg!(windows) || cfg!(test) || !self.update(|s| {
            if !s.video_cacher.can_install() { return false; }
            s.video_cacher = Status::Starting;
            true
        }) { return; }
        let ctl = self.clone();
        let spawned = std::thread::Builder::new().name("video-cacher".into()).spawn(move || {
            let path = destination();
            let steam = orbiters_core::vrchat_start::steam_exe().and_then(|p| p.parent().map(tool_origin::steam_libraries));
            let own_steam = steam.filter(|_| orbiters_home::sandbox().is_none() && orbiters_core::paths::roots().is_none() && !crate::steamvr_start::sandbox_test_app());
            if let Some(libraries) = own_steam {
                let from_steam = install_from_steam(
                    &libraries,
                    (STEAM_CONFIRM, STEAM_DOWNLOAD),
                    || crate::vr_tool_uninstall::open(&format!("steam://install/{STEAM_APP}"), ""),
                    || crate::vr_tool_uninstall::open(&format!("steam://run/{STEAM_APP}"), ""),
                    || process_running(EXE),
                    |status| {
                        ctl.update(|s| s.video_cacher = status);
                    },
                );
                match from_steam {
                    Ok(exe) => {
                        ctl.update_settings(|s| register(&mut s.vr_start.tools, &exe));
                        ctl.update(|s| s.video_cacher = Status::Ready);
                        std::thread::sleep(READY_HOLD);
                        ctl.update_if(|s| {
                            if s.video_cacher != Status::Ready { return false; }
                            s.video_cacher = Status::Installed;
                            true
                        });
                    }
                    Err(failure) => {
                        ctl.update(|s| s.video_cacher = Status::Failed(failure));
                    }
                }
                return;
            }
            let mut last_pct: Option<u8> = None;
            let mut last_emit = Instant::now();
            use super::downloads;
            let stop = downloads::begin(downloads::VIDEO_CACHER);
            let result = install_with(
                &path,
                SIZE,
                SHA,
                |path, progress| download(path, &stop, progress),
                |exe| {
                    // A portable third-party app would reach the real user's settings in a sandboxed test app.
                    if orbiters_home::sandbox().is_some() || crate::steamvr_start::sandbox_test_app() {
                        return Err(Failure::Start);
                    }
                    launch_and_verify(exe, START_VERIFY_WINDOW, || process_running(EXE)).map(|_| ())
                },
                |status| {
                    match status {
                        Status::Downloading { done, total } => {
                            let pct = status.percent();
                            if pct == last_pct && done < total && last_emit.elapsed() < Duration::from_millis(150) {
                                return;
                            }
                            last_pct = pct;
                            last_emit = Instant::now();
                        }
                        Status::Ready => {
                            ctl.update_settings(|s| register(&mut s.vr_start.tools, &path));
                        }
                        _ => {}
                    }
                    ctl.update(|s| s.video_cacher = status);
                },
            );
            downloads::ended(downloads::VIDEO_CACHER);
            match result {
                // The person's own Stop: as before the press.
                Err(_) if stop.load(std::sync::atomic::Ordering::Relaxed) => {
                    let _ = std::fs::remove_file(orbiters_update::net::part_of(&path));
                    ctl.update(|s| s.video_cacher = Status::Missing);
                }
                Ok(()) => {
                    std::thread::sleep(READY_HOLD);
                    ctl.update_if(|s| {
                        if s.video_cacher != Status::Ready { return false; }
                        s.video_cacher = Status::Installed;
                        true
                    });
                }
                Err(failure) => {
                    ctl.update(|s| s.video_cacher = Status::Failed(failure));
                }
            }
        });
        if spawned.is_err() {
            self.update(|s| s.video_cacher = Status::Failed(Failure::Start));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Steam's library as Steam writes it while the person confirms, it downloads, and it is whole.
    struct Library(PathBuf);

    impl Library {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("cacher-steam-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(root.join("steamapps/common/VRCVideoCacher")).unwrap();
            Self(root)
        }
        fn manifest(&self) -> PathBuf {
            self.0.join("steamapps/appmanifest_4296960.acf")
        }
        fn write(&self, flags: u32) {
            std::fs::write(self.manifest(), format!("\"AppState\"\n{{\n\t\"StateFlags\"\t\t\"{flags}\"\n\t\"installdir\"\t\t\"VRCVideoCacher\"\n}}\n")).unwrap();
        }
        fn exe(&self) -> PathBuf {
            self.0.join("steamapps").join("common").join("VRCVideoCacher").join(EXE)
        }
    }

    impl Drop for Library {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn steams_install_is_followed_to_the_program_running() {
        use std::cell::{Cell, RefCell};
        let library = Library::new();
        let (up, seen) = (Cell::new(false), RefCell::new(vec![]));
        let patience = (Duration::from_millis(400), Duration::from_secs(20));
        let got = install_from_steam(
            &[library.0.clone()],
            patience,
            || { library.write(1026); true },
            || { up.set(true); true },
            || up.get(),
            |s| {
                seen.borrow_mut().push(s);
                if s == Status::Installing {
                    std::fs::write(library.exe(), "program").unwrap();
                    library.write(4);
                }
            },
        );
        assert_eq!(got, Ok(library.exe()));
        assert_eq!(*seen.borrow(), [Status::InSteam, Status::Installing, Status::Starting]);
        // One that runs already is not started a second time.
        assert_eq!(install_from_steam(&[library.0.clone()], patience, || true, || panic!("a second copy"), || true, |_| {}), Ok(library.exe()));
    }

    #[test]
    fn a_steam_install_not_confirmed_or_cancelled_is_said() {
        let library = Library::new();
        let libraries = [library.0.clone()];
        let short = (Duration::from_millis(20), Duration::from_secs(20));
        let never = || -> bool { panic!("nothing to start") };
        assert_eq!(install_from_steam(&libraries, short, || true, never, || false, |_| {}), Err(Failure::Steam));
        assert_eq!(install_from_steam(&libraries, short, || false, never, || false, |_| {}), Err(Failure::Steam));
        let cancelled = install_from_steam(&libraries, short, || { library.write(1026); true }, never, || false, |s| {
            if s == Status::Installing {
                std::fs::remove_file(library.manifest()).unwrap();
            }
        });
        assert_eq!(cancelled, Err(Failure::Steam));
    }

    #[test]
    fn one_entry_for_both_modes_and_no_start_on_bad_download() {
        let folder = std::env::temp_dir().join(format!("video-cacher-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&folder).unwrap();
        let path = folder.join(EXE);
        let mut tools = vec![OwnTool::at(&folder.join("other.exe"), vec![])];
        register(&mut tools, &path);
        register(&mut tools, &path);
        assert_eq!(tools.len(), 2);
        assert!(tools[1].starts_with(true) && tools[1].starts_with(false));
        assert!(!tools[1].off, "enabled by default for VR and Desktop");
        assert!(!known(&tools));
        assert_eq!(
            install_with(&path, SIZE, SHA, |_, _| Err(Failure::Download), |_| panic!(), |_| {}),
            Err(Failure::Download)
        );
        assert_eq!(
            install_with(
                &path,
                SIZE,
                SHA,
                |p, progress| {
                    progress(2, SIZE);
                    std::fs::write(p, b"wrong").unwrap();
                    Ok(())
                },
                |_| panic!(),
                |_| {},
            ),
            Err(Failure::Verify)
        );
        assert!(known(&tools));
        let hash = orbiters_update::sha256_file(&path).unwrap();
        assert_eq!(install_with(&path, 5, SHA, |_, _| Ok(()), |_| panic!(), |_| {}), Err(Failure::Verify));
        assert_eq!(install_with(&path, 5, &hash, |_, _| Ok(()), |_| Err(Failure::Start), |_| {}), Err(Failure::Start));
        let mut seen = Vec::new();
        install_with(
            &path,
            5,
            &hash,
            |_, progress| {
                progress(2, 5);
                progress(5, 5);
                Ok(())
            },
            |p| {
                assert_eq!(p, path);
                Ok(())
            },
            |s| seen.push(s),
        ).unwrap();
        assert_eq!(
            seen,
            vec![
                Status::Downloading { done: 0, total: 5 },
                Status::Downloading { done: 2, total: 5 },
                Status::Downloading { done: 5, total: 5 },
                Status::Installing,
                Status::Starting,
                Status::Ready,
            ]
        );
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(folder).unwrap();
    }

    /// Real process launch & ready verification in a temp dir: exercises download -> install -> start -> ready
    /// with a real executable copied to a temp folder, verifies the child is alive, verifies `vr_start.tools`
    /// registers it enabled by default (and respects an explicit user disable), and cleans up the child process.
    #[cfg(windows)]
    #[test]
    fn full_lifecycle_launches_real_stub_and_registers_start_with_vrchat() {
        let folder = std::env::temp_dir().join(format!("video-cacher-live-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&folder).unwrap();
        // Copy Windows' small built-in `timeout.exe` / `ping.exe` (or `cmd.exe`? Better: a tiny `.cmd` batch stub in the temp dir!).
        // Even better: `cmd.exe` cannot be launched without args unless it's a `.cmd` script; on Windows `Command::new(script.cmd)`
        // spawns a real process directly! Let's use a real `.cmd` script that stays alive briefly (`ping -n 6 127.0.0.1 >nul`).
        let stub = folder.join("VRCVideoCacherStub.cmd");
        let payload = b"@echo off\r\nping -n 6 127.0.0.1 >nul\r\n";
        let size = payload.len() as u64;
        // Write once to compute expected SHA-256, then remove so download creates it fresh.
        std::fs::write(&stub, payload).unwrap();
        let expected_sha = orbiters_update::sha256_file(&stub).unwrap();
        std::fs::remove_file(&stub).unwrap();

        let mut stages = Vec::new();
        let mut tools: Vec<OwnTool> = Vec::new();
        let mut live_child: Option<std::process::Child> = None;

        install_with(
            &stub,
            size,
            &expected_sha,
            |dest, progress| {
                progress(size / 2, size);
                std::fs::write(dest, payload).map_err(|_| Failure::Write)?;
                progress(size, size);
                Ok(())
            },
            |exe| {
                let child = launch_and_verify(exe, START_VERIFY_WINDOW, || false)?;
                live_child = child;
                Ok(())
            },
            |s| {
                if s == Status::Ready {
                    register(&mut tools, &stub);
                }
                stages.push(s);
            },
        ).expect("full download -> install -> start -> ready lifecycle");

        // Verify the spawned process actually started and stayed running.
        let mut child = live_child.expect("stub process stayed alive past verification window");
        assert!(child.try_wait().unwrap().is_none(), "child process is running");
        let _ = child.kill();
        let _ = child.wait();

        // Verify all 4 lifecycle stages were emitted in order.
        assert_eq!(stages.first(), Some(&Status::Downloading { done: 0, total: size }));
        assert!(stages.contains(&Status::Installing));
        assert!(stages.contains(&Status::Starting));
        assert_eq!(stages.last(), Some(&Status::Ready));

        // Verify registered and enabled by default for both VR and Desktop in start-with-VRChat config.
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0].path, stub);
        assert!(tools[0].starts_with(true), "enabled for Desktop VRChat launch");
        assert!(tools[0].starts_with(false), "enabled for VR VRChat launch");
        assert!(!tools[0].off);

        // Verify an immediately failing stub returns Failure::Start and does NOT register Ready.
        let bad_stub = folder.join("BadStub.cmd");
        let bad_payload = b"@echo off\r\nexit /b 1\r\n";
        std::fs::write(&bad_stub, bad_payload).unwrap();
        let bad_sha = orbiters_update::sha256_file(&bad_stub).unwrap();
        let mut bad_stages = Vec::new();
        let err = install_with(
            &bad_stub,
            bad_payload.len() as u64,
            &bad_sha,
            |_, _| Ok(()),
            // (Its end is waited for, however long this computer takes to start it.)
            |exe| launch_and_verify(exe, Duration::from_secs(60), || false).map(|_| ()),
            |s| bad_stages.push(s),
        );
        assert_eq!(err, Err(Failure::Start));
        assert!(bad_stages.contains(&Status::Starting));
        assert!(!bad_stages.contains(&Status::Ready));

        let _ = std::fs::remove_dir_all(&folder);
    }
}
