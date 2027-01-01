//! Batch 1129 A: "Quit N4N0" ends every process of the app, for good. These run the real programs of this build
//! (`orbiters-desktop` and `orbiters-capture`, built beside this test program) as a whole app over a folder of its own
//! (`--hidden --sandbox <folder>`, `service::run`): the service and its window when
//! asked. Then the app is told to quit as the tray's Quit does (`Service::quit`, reached by `--quit` as by the tray's menu),
//! and nothing of it may run `ALIVE_AFTER` later, nor come back within `WATCHED` after that.
//!
//! They need the programs built first and an idle computer (the sandboxed service refuses to start beside VRChat or SteamVR),
//! so they are run on purpose: `cargo build -p orbiters-desktop -p orbiters-capture`, then
//! `cargo test -p orbiters-desktop quit_tests -- --ignored --test-threads=1`. A window appears for a moment (it does not take
//! the foreground). Nothing of the person's own app, folders or registry is touched: the sandbox's single instance is its own.

use orbiters_core::locks::RwLocked;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{RwLock, RwLockReadGuard};
use std::time::{Duration, Instant};

#[cfg(windows)]
mod opening;

/// Everything of the app gone this long after Quit was asked (the window's and the worker's own leaving, the service's 5 s for
/// what has not, with room for a loaded machine).
const ALIVE_AFTER: Duration = Duration::from_secs(20);
/// And nothing of it back within this long after.
const WATCHED: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, PartialEq)]
enum Layout {
    /// The programs where cargo builds them.
    Dev,
    /// The programs side by side in a folder of their own, as the setup lays them.
    Installed,
    /// The same with a program of its own, that a test may hold: it is asked for its window by the one cargo built.
    #[cfg(windows)]
    Own,
}

/// Where the built programs are: the test program is in `<target>/<profile>/deps` (`ORBITERS_TEST_PROGRAMS`: another folder, to run the
/// same on an earlier version).
fn built(name: &str) -> PathBuf {
    if let Some(dir) = std::env::var_os("ORBITERS_TEST_PROGRAMS") {
        return PathBuf::from(dir).join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    }
    let exe = std::env::current_exe().unwrap();
    exe.parent().and_then(Path::parent).unwrap().join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
}

/// The desktop these tests share: a test that covers all of it has it alone ([`Run::alone`]).
static DESKTOP: RwLock<()> = RwLock::new(());

enum Held {
    With(#[allow(dead_code)] RwLockReadGuard<'static, ()>),
    #[cfg(windows)]
    Alone(#[allow(dead_code)] std::sync::RwLockWriteGuard<'static, ()>),
}

struct Run {
    root: PathBuf,
    exe: PathBuf,
    service: Child,
    /// (let go of last: after the run is ended)
    _desktop: Held,
}

impl Run {
    fn start(layout: Layout, hang: Option<&str>) -> Self {
        Self::start_as(layout, hang, &["--hidden"])
    }

    fn start_as(layout: Layout, hang: Option<&str>, as_what: &[&str]) -> Self {
        Self::start_on(Held::With(DESKTOP.read_locked()), layout, hang, as_what)
    }

    /// The same with no other run beside it.
    #[cfg(windows)]
    fn alone(as_what: &[&str]) -> Self {
        Self::start_on(Held::Alone(DESKTOP.write_locked()), Layout::Dev, None, as_what)
    }

    fn start_on(desktop_of: Held, layout: Layout, hang: Option<&str>, as_what: &[&str]) -> Self {
        let root = std::env::temp_dir().join(format!("orbiters-quit-{}-{}", std::process::id(), uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(root.join("config")).unwrap();
        if std::env::var_os("ORBITERS_TEST_PROGRAMS").is_some() {
            // (a version before `gpu::room_for_nvidias_shaders`: over a minute without a window in a folder this new)
            std::fs::create_dir_all(root.join("account/Home/appdata/local/NVIDIA/DXCache")).unwrap();
        }
        // Nothing sent anywhere, no OSC socket beside the person's app.
        std::fs::write(root.join("config/settings.json"), r#"{"osc":{"enabled":false},"usage":{"enabled":false}}"#).unwrap();
        let (desktop, capture) = (built("orbiters-desktop"), built("orbiters-capture"));
        assert!(desktop.is_file() && capture.is_file(), "build them first: cargo build -p orbiters-desktop -p orbiters-capture");
        let exe = match layout {
            Layout::Dev => desktop.clone(),
            _ => {
                let dir = root.join("Programs").join("Orbiters - N4N0");
                std::fs::create_dir_all(&dir).unwrap();
                for from in [&desktop, &capture] {
                    let to = dir.join(from.file_name().unwrap());
                    if layout != Layout::Installed || std::fs::hard_link(from, &to).is_err() {
                        std::fs::copy(from, &to).unwrap();
                    }
                }
                dir.join(desktop.file_name().unwrap())
            }
        };
        let mut cmd = Command::new(&exe);
        cmd.args(as_what).arg("--sandbox").arg(&root).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        sandboxed(&mut cmd, &root, hang);
        let service = cmd.spawn().unwrap();
        #[cfg(windows)]
        let exe = if layout == Layout::Own { desktop } else { exe };
        Self { root, exe, service, _desktop: desktop_of }
    }

    /// `--show`/`--quit` to this run's service, as a second launch and the tray do.
    fn ask(&self, what: &str) {
        let mut cmd = Command::new(&self.exe);
        cmd.arg(what).arg("--sandbox").arg(&self.root).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        sandboxed(&mut cmd, &self.root, None);
        assert!(cmd.status().unwrap().success(), "{what}");
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        // Whatever the outcome, nothing of the run stays: the tree by its own numbers, then the folder.
        for pid in tree(self.service.id()).keys() {
            let _ = Command::new("taskkill").args(["/F", "/PID", &pid.to_string()]).stdout(Stdio::null()).stderr(Stdio::null()).status();
        }
        let _ = self.service.kill();
        let _ = self.service.wait();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn sandboxed(cmd: &mut Command, root: &Path, hang: Option<&str>) {
    cmd.env("ORBITERS_SANDBOX_LOGS", root.join("logs")).env("ORBITERS_NO_NETWORK_LISTENING", "1").env("ORBITERS_TEST_QUIT_LIMIT_S", "12");
    // (a window goes wrong once there is a word in it: opening.rs)
    cmd.env("ORBITERS_TEST_WINDOW", root.join("window-word"));
    match hang {
        Some(role) => cmd.env("ORBITERS_TEST_HANG_AT_QUIT", role),
        None => cmd.env_remove("ORBITERS_TEST_HANG_AT_QUIT"),
    };
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
}

/// The processes descending from `root` (itself included), by number, with their command line.
fn tree(root: u32) -> BTreeMap<u32, String> {
    let mut system = sysinfo::System::new();
    system.refresh_processes_specifics(sysinfo::ProcessesToUpdate::All, true, sysinfo::ProcessRefreshKind::nothing().with_cmd(sysinfo::UpdateKind::Always)); // tests only
    let mut found = BTreeMap::new();
    if let Some(p) = system.process(sysinfo::Pid::from_u32(root)) {
        found.insert(root, p.cmd().iter().map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>().join(" "));
    }
    loop {
        let more: Vec<(u32, String)> = system
            .processes()
            .iter()
            .filter(|(pid, p)| !found.contains_key(&pid.as_u32()) && p.parent().is_some_and(|parent| found.contains_key(&parent.as_u32())))
            .map(|(pid, p)| (pid.as_u32(), p.cmd().iter().map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>().join(" ")))
            .collect();
        if more.is_empty() {
            return found;
        }
        found.extend(more);
    }
}

/// Every process of the computer whose command line names `root` (the sandbox's), or whose program is one of the run's.
fn of_the_run(root: &Path, programs: &[PathBuf]) -> Vec<(u32, String)> {
    let mut system = sysinfo::System::new();
    system.refresh_processes_specifics(
        sysinfo::ProcessesToUpdate::All, // tests only
        true,
        sysinfo::ProcessRefreshKind::nothing().with_cmd(sysinfo::UpdateKind::Always).with_exe(sysinfo::UpdateKind::Always),
    );
    let root = root.to_string_lossy().to_lowercase();
    system
        .processes()
        .iter()
        .filter_map(|(pid, p)| {
            let cmd = p.cmd().iter().map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>().join(" ");
            let program = p.exe().is_some_and(|e| programs.iter().any(|x| x.eq_ignore_ascii_case_path(e)));
            (cmd.to_lowercase().contains(&root) || program).then(|| (pid.as_u32(), cmd))
        })
        .collect()
}

trait SamePath {
    fn eq_ignore_ascii_case_path(&self, other: &Path) -> bool;
}

impl SamePath for PathBuf {
    fn eq_ignore_ascii_case_path(&self, other: &Path) -> bool {
        self.to_string_lossy().eq_ignore_ascii_case(&other.to_string_lossy())
    }
}

/// The run's own log, all of it.
fn log(run: &Run) -> String {
    let files = files_of(&run.root.join("logs"));
    files.iter().filter_map(|f| std::fs::read(f).ok()).map(|b| String::from_utf8_lossy(&b).into_owned()).collect()
}

fn files_of(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    entries.flatten().flat_map(|e| if e.path().is_dir() { files_of(&e.path()) } else { vec![e.path()] }).collect()
}

fn until(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
    let begun = Instant::now();
    while begun.elapsed() < limit {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    done()
}

/// Starts the app, waits for its tree (the window when `window`), quits it, and checks nothing of it runs or comes
/// back. Returns how long it took to be gone.
fn quit_and_watch(layout: Layout, window: bool, hang: Option<&str>) -> Duration {
    let mut run = Run::start(layout, hang);
    let service = run.service.id();
    assert!(until(Duration::from_secs(60), || log(&run).contains("ready")), "the service runs: {:?}", tree(service));
    // The worker has no console host of its own (children::CONSOLE_WORKER): no `conhost.exe` under it. (It rests while VRChat is closed.)
    if let Some(worker) = tree(service).into_iter().find(|(_, c)| c.contains("orbiters-capture")).map(|(pid, _)| pid) {
        let hosts: Vec<String> = tree(worker).into_iter().filter(|(pid, _)| *pid != worker).map(|(_, c)| c).collect();
        assert!(hosts.is_empty(), "the capture worker's own processes: {hosts:?}");
    }
    if window {
        run.ask("--show");
        assert!(until(Duration::from_secs(60), || tree(service).values().any(|c| c.contains("--window"))), "the window opens: {:?}", tree(service));
        // Its first frames.
        std::thread::sleep(Duration::from_secs(3));
    }
    let before = tree(service);
    let programs: Vec<PathBuf> = vec![run.exe.clone(), run.exe.with_file_name(format!("orbiters-capture{}", std::env::consts::EXE_SUFFIX))];
    eprintln!("the app's processes before Quit: {before:?}");
    let asked = Instant::now();
    run.ask("--quit");
    let gone = until(ALIVE_AFTER, || before.keys().all(|pid| !tree(*pid).contains_key(pid)) && of_the_run(&run.root, &programs).is_empty());
    let took = asked.elapsed();
    assert!(gone, "{:?} after Quit, still running: {:?}", took, of_the_run(&run.root, &programs));
    assert!(matches!(run.service.try_wait(), Ok(Some(_))), "the service has ended");
    // None comes back: no sibling, keeper or timer is left to start one.
    let begun = Instant::now();
    while begun.elapsed() < WATCHED {
        let back = of_the_run(&run.root, &programs);
        assert!(back.is_empty(), "came back after Quit: {back:?}");
        std::thread::sleep(Duration::from_millis(250));
    }
    took
}

/// 60661: an overlay whose link did not come heard of the Quit and could do nothing about it: what it waits for held its own thread, and the app
/// waited 7.5 s for it. (The stand-in for SteamVR takes it, and a service that never answers is its link.)
#[test]
#[ignore = "runs the built programs on an idle computer: see the module's note"]
fn an_overlay_that_waits_for_its_link_leaves_as_the_app_quits() {
    use std::io::Write as _;
    let root = std::env::temp_dir().join(format!("orbiters-quit-{}-{}", std::process::id(), uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(root.join("config")).unwrap();
    let silent = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    silent.set_nonblocking(true).unwrap();
    let endpoint = crate::ipc::Endpoint { port: silent.local_addr().unwrap().port(), token: "nobody".into() };
    let mut cmd = Command::new(built("orbiters-desktop"));
    cmd.arg("--overlay").args(endpoint.args()).arg("--sandbox").arg(&root).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null());
    sandboxed(&mut cmd, &root, None);
    cmd.env(crate::overlay::stand_in_bench::VARIABLE, "1");
    let mut overlay = cmd.spawn().unwrap();
    let mut link = None;
    let asked = until(Duration::from_secs(60), || {
        link = link.take().or_else(|| silent.accept().ok());
        link.is_some() || matches!(overlay.try_wait(), Ok(Some(_)))
    });
    let waits = matches!(overlay.try_wait(), Ok(None));
    let told = Instant::now();
    let heard = overlay.stdin.take().unwrap().write_all(b"q");
    let left = until(Duration::from_secs(8), || matches!(overlay.try_wait(), Ok(Some(_))));
    let took = told.elapsed();
    let _ = overlay.kill();
    let code = overlay.wait().unwrap().code();
    let _ = std::fs::remove_dir_all(&root);
    assert!(asked && waits && link.is_some() && heard.is_ok(), "it asks for its link and waits: {code:?}");
    assert!(left && took < Duration::from_secs(4), "still there after {took:?}");
    assert_eq!(code.and_then(crate::ipc::held_at), Some(" ended while it waited for its link, after"));
}

#[test]
#[ignore = "runs the built programs on an idle computer: see the module's note"]
fn quit_ends_the_whole_app_with_its_window_open() {
    let took = quit_and_watch(Layout::Dev, true, None);
    eprintln!("gone {took:?} after Quit");
}

#[test]
#[ignore = "runs the built programs on an idle computer: see the module's note"]
fn quit_ends_the_whole_app_with_its_window_closed() {
    quit_and_watch(Layout::Dev, false, None);
}

#[test]
#[ignore = "runs the built programs on an idle computer: see the module's note"]
fn quit_ends_the_whole_app_from_an_installed_folder() {
    quit_and_watch(Layout::Installed, true, None);
}

/// The window hangs (it never closes): the service ends it by its handle once done.
#[test]
#[ignore = "runs the built programs on an idle computer: see the module's note"]
fn quit_ends_a_window_that_hangs() {
    quit_and_watch(Layout::Dev, true, Some("window"));
}

/// The service's own teardown hangs: its limit (12 s here) ends every program of the app and the service.
#[test]
#[ignore = "runs the built programs on an idle computer: see the module's note"]
fn quit_ends_the_app_when_its_teardown_hangs() {
    let took = quit_and_watch(Layout::Dev, true, Some("service"));
    assert!(took >= Duration::from_secs(12), "it was the limit that ended it ({took:?})");
}
