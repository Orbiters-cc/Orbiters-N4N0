//! The programs that start with VRChat, on a Mac (batch 1222): apps (`.app`), opened by macOS behind the game and quit as their own
//! Quit does. SteamVR's applications, headsets and shortcuts have no counterpart here. A running app is named by its bundle, never by
//! the program inside it, so every rule of [`orbiters_core::vr_start`] on paths holds as it does for a Windows program.

use objc2_app_kit::{NSBitmapImageRep, NSDeviceRGBColorSpace, NSGraphicsContext, NSRunningApplication, NSWorkspace};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use orbiters_core::app_log::OrLog as _;
use orbiters_core::vr_start::OwnTool;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The app a program belongs to: the outermost `.app` it is in (an app's helpers are apps inside it).
pub(super) fn app_of(program: &Path) -> Option<PathBuf> {
    program.ancestors().filter(|p| is_app_name(p)).last().map(Path::to_path_buf)
}

fn is_app_name(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("app"))
}

/// An app that is there.
pub(super) fn is_app(path: &Path) -> bool {
    is_app_name(path) && path.join("Contents/Info.plist").is_file()
}

/// An app chosen with "+", named as the Finder names its file.
pub(super) fn tool_from(path: &Path) -> Option<OwnTool> {
    is_app(path).then(|| OwnTool::at(path, Vec::new()))
}

/// A process, never mistaken for a later one with its number: when it started is kept beside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Process {
    pid: u32,
    since: u64,
}

/// What runs of the app at `bundle`, its own program (in `Contents/MacOS`), not its helpers.
fn processes(bundle: &Path) -> Vec<Process> {
    let mut system = sysinfo::System::new();
    system.refresh_processes_specifics(sysinfo::ProcessesToUpdate::All, true, sysinfo::ProcessRefreshKind::nothing().with_exe(sysinfo::UpdateKind::OnlyIfNotSet));
    let own = orbiters_core::vr_start::tool_id(&bundle.join("Contents/MacOS"));
    system
        .processes()
        .values()
        .filter(|p| p.exe().and_then(Path::parent).is_some_and(|dir| orbiters_core::vr_start::tool_id(dir) == own))
        .map(|p| Process { pid: p.pid().as_u32(), since: p.start_time() })
        .collect()
}

/// An app opened here, to be quit with VRChat: only the process this start brought up.
#[derive(Clone)]
pub(super) struct Started {
    bundle: PathBuf,
    process: Option<Process>,
}

/// How long an opened app may take to be seen running.
const OPENS: Duration = Duration::from_secs(10);

/// Opens the app without taking the front from the game (`open -g`), and waits for its process.
pub(super) fn start(bundle: &Path, args: &[String]) -> std::io::Result<Started> {
    let before = processes(bundle);
    let mut command = Command::new("/usr/bin/open");
    command.arg("-g").arg("-a").arg(bundle);
    if !args.is_empty() {
        command.arg("--args").args(args);
    }
    let out = command.stdin(Stdio::null()).output()?;
    if !out.status.success() {
        return Err(std::io::Error::other(String::from_utf8_lossy(&out.stderr).trim().to_string()));
    }
    let until = Instant::now() + OPENS;
    let process = loop {
        let new = processes(bundle).into_iter().find(|p| !before.contains(p));
        if new.is_some() || Instant::now() >= until {
            break new;
        }
        std::thread::sleep(Duration::from_millis(250));
    };
    Ok(Started { bundle: bundle.to_path_buf(), process })
}

/// Asks the app this start opened to quit, on a thread of its own: the game's end is said while the state is held.
pub(super) fn close(started: &Started) {
    let started = started.clone();
    std::thread::Builder::new()
        .name("vr-start-quit".into()) // i18n: not shown
        .spawn(move || {
            let asked = quit(&started);
            log_info!("tools: {} asked to quit with VRChat: {asked}", started.bundle.display()); // i18n: not shown (a log's line)
        })
        .or_log("a thread could not be started");
}

/// `process`, when it is among those that run: the same one, not one that took its number since.
fn still(process: Option<Process>, running: &[Process]) -> Option<Process> {
    process.filter(|p| running.contains(p))
}

/// Its own Quit (it may ask to save), not waited for; whether it was asked. An app that ended, or one the person opened again
/// since, is left alone.
fn quit(started: &Started) -> bool {
    let Some(process) = still(started.process, &processes(&started.bundle)) else { return false };
    NSRunningApplication::runningApplicationWithProcessIdentifier(process.pid as i32).is_some_and(|app| app.terminate())
}

/// The app's icon as the Finder shows it.
pub(crate) fn icon(bundle: &Path) -> Option<egui::ColorImage> {
    const SIDE: usize = 64;
    if !is_app(bundle) {
        return None;
    }
    let image = NSWorkspace::sharedWorkspace().iconForFile(&NSString::from_str(bundle.to_str()?));
    // SAFETY: a bitmap the system allocates for this size (no planes handed in), read below within the rows and size it says.
    unsafe {
        let rep = NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            <NSBitmapImageRep as objc2::AnyThread>::alloc(),
            std::ptr::null_mut(),
            SIDE as isize,
            SIDE as isize,
            8,
            4,
            true,
            false,
            NSDeviceRGBColorSpace,
            (SIDE * 4) as isize,
            32,
        )?;
        let context = NSGraphicsContext::graphicsContextWithBitmapImageRep(&rep)?;
        NSGraphicsContext::saveGraphicsState_class();
        NSGraphicsContext::setCurrentContext(Some(&context));
        image.drawInRect(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(SIDE as f64, SIDE as f64)));
        context.flushGraphics();
        NSGraphicsContext::restoreGraphicsState_class();
        let (data, row) = (rep.bitmapData(), usize::try_from(rep.bytesPerRow()).ok()?);
        if data.is_null() || row < SIDE * 4 {
            return None;
        }
        let pixels: Vec<u8> = (0..SIDE).flat_map(|y| std::slice::from_raw_parts(data.add(y * row), SIDE * 4).iter().copied()).collect();
        Some(egui::ColorImage::from_rgba_premultiplied([SIDE, SIDE], &pixels))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(dir: &Path, name: &str) -> PathBuf {
        let bundle = dir.join(name);
        std::fs::create_dir_all(bundle.join("Contents/MacOS")).unwrap();
        std::fs::write(bundle.join("Contents/Info.plist"), "<plist/>").unwrap();
        bundle
    }

    #[test]
    fn an_app_is_taken_and_a_file_or_an_empty_folder_is_not() {
        let dir = std::env::temp_dir().join(format!("orbiters-mac-tools-{}", uuid::Uuid::new_v4()));
        let bundle = app(&dir, "Face Tracker.app");
        let tool = super::super::tool_from(&bundle).expect("an app");
        assert_eq!((tool.name.as_str(), tool.path.as_path(), tool.desktop, tool.off), ("Face Tracker", bundle.as_path(), true, false));
        std::fs::create_dir(dir.join("Empty.app")).unwrap();
        std::fs::write(dir.join("notes.txt"), "x").unwrap();
        for not in ["Empty.app", "notes.txt", "Gone.app"] {
            assert!(super::super::tool_from(&dir.join(not)).is_none(), "{not}");
        }
        assert_eq!(super::super::why_not(&bundle), super::super::Why::NotRunning, "there, though a folder");
        assert_eq!(super::super::why_not(&dir.join("Gone.app")), super::super::Why::Gone);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_running_program_is_named_by_its_app_even_from_a_helper_inside_it() {
        let of = |p: &str| app_of(Path::new(p));
        assert_eq!(of("/Applications/OBS.app/Contents/MacOS/OBS"), Some("/Applications/OBS.app".into()));
        assert_eq!(of("/Applications/Chat.app/Contents/Frameworks/Chat Helper.app/Contents/MacOS/Chat Helper"), Some("/Applications/Chat.app".into()));
        assert_eq!(of("/usr/bin/open"), None);
        let running: Vec<PathBuf> = of("/Applications/OBS.app/Contents/MacOS/OBS").into_iter().collect();
        assert!(orbiters_core::vr_start::to_start(&[Path::new("/Applications/OBS.app")], &running).is_empty(), "one that runs is not opened again");
    }

    /// Only what this start opened is quit.
    #[test]
    fn a_process_that_took_the_number_of_one_that_ended_is_not_quit() {
        let ours = Process { pid: 412, since: 1_000 };
        assert_eq!(still(Some(ours), &[Process { pid: 7, since: 10 }, ours]), Some(ours));
        assert_eq!(still(Some(ours), &[Process { pid: 412, since: 2_000 }]), None, "opened again since, by the person");
        assert_eq!(still(None, &[ours]), None);
    }

    #[test]
    fn an_app_has_its_icon() {
        let finder = Path::new("/System/Library/CoreServices/Finder.app");
        let icon = icon(finder).expect("the Finder's icon");
        assert_eq!(icon.size, [64, 64]);
        let seen = icon.pixels.iter().filter(|p| p.a() > 200).count();
        assert!(seen > 64 * 64 / 3, "a picture, not an empty square: {seen}");
        assert!(super::icon(Path::new("/Applications/No Such.app")).is_none());
    }
}
