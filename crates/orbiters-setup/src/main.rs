//! Orbiters - N4N0's setup: one program that installs it for the person (in `%LOCALAPPDATA%\Programs`, no
//! administrator rights), updates it, and uninstalls it, in the Orbiters look.
//!
//! - `OrbitersSetup-<version>.exe`: this program with the programs appended after it ([`payload`], [`overlay`]); installs
//!   them, or updates an install.
//! - `--update [--dir <folder>] [--relaunch] [--hidden]`: what the app runs to update itself, once it has quit: a
//!   small window while the files are replaced, then the app again (in the tray with `--hidden`).
//! - `--update --silent --at-quit [--dir <folder>]`: what the app runs as the person quits it with an update waiting: no
//!   window, and the app stays closed, unless it is started again meanwhile ([`at_quit`], `orbiters_update::at_quit`).
//! - `--uninstall [--dir <folder>]`: what Windows' installed apps run (`orbiters-setup.exe`, the setup without
//!   programs inside, kept in the install folder). It copies itself out of the folder first, to be able to remove it.
//! - `--recover [--dir <folder>]`: what Windows runs at the next sign-in when an update was cut ([`swap`]): the version
//!   that was there is put back, without a window.
//! - `--silent` (or `/quiet`, `/S`): no window (default choices; a running app is closed); `--dir` picks the folder of an
//!   install. An uninstall without a window keeps the person's settings, sign-ins and captures (`uninstall::Choices::SAFE`).
//!   Its exit code: 0 done, 1 failed or not installed, 2 cancelled, 3 done with something left (`uninstall::exit_code`).
//! - `--from-app`: the uninstall was started from the app's Settings, which offered the sign-outs already.
//! - `--screenshots <folder> [--language <tag>]`: every page rendered offscreen, in a language.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
mod at_quit;
#[cfg(windows)]
mod companions;
#[cfg(windows)]
mod install;
#[cfg(windows)]
mod opening;
mod overlay;
#[cfg(windows)]
mod swap;
#[cfg(windows)]
mod system;
#[cfg(windows)]
mod trace;
#[cfg(windows)]
mod ui;
#[cfg(windows)]
mod uninstall;
#[cfg(windows)]
mod watch;

#[cfg(windows)]
use orbiters_i18n::{tr, Language};
use std::path::PathBuf;

/// What the setup was started to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Install,
    Update,
    Uninstall,
}

#[derive(Clone, Debug)]
pub struct Args {
    pub mode: Mode,
    pub silent: bool,
    pub dir: Option<PathBuf>,
    /// Start the app once updated.
    pub relaunch: bool,
    /// ...in the tray, without its window (it was started with Windows).
    pub hidden: bool,
    /// This is the copy an uninstall made of itself outside the install folder.
    pub relocated: bool,
    /// This is an automatic update tried again at sign-in: it runs only when it is still newer than what is installed.
    pub retry: bool,
    /// Only puts back what an update that was cut left.
    pub recover: bool,
    /// The uninstall was started from the app's Settings (which offered to sign out first).
    pub from_app: bool,
    /// The person just quit the app, which had this update waiting: the app stays closed.
    pub at_quit: bool,
    /// `--channel nightly|stable`: the update channel, chosen (a silent install's; the window has its own choice).
    pub channel: Option<String>,
}

impl Args {
    fn parse(args: impl IntoIterator<Item = String>) -> Self {
        let mut parsed = Args { mode: Mode::Install, silent: false, dir: None, relaunch: false, hidden: false, relocated: false, retry: false, recover: false, from_app: false, at_quit: false, channel: None };
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--update" => parsed.mode = Mode::Update,
                "--uninstall" => parsed.mode = Mode::Uninstall,
                "--silent" | "/S" | "/quiet" | "--quiet" | "/q" => parsed.silent = true,
                "--from-app" => parsed.from_app = true,
                "--relaunch" => parsed.relaunch = true,
                "--at-quit" => parsed.at_quit = true,
                "--hidden" => parsed.hidden = true,
                "--relocated" => parsed.relocated = true,
                "--retry" => parsed.retry = true,
                "--recover" => parsed.recover = true,
                "--dir" => parsed.dir = args.next().map(PathBuf::from),
                "--channel" => parsed.channel = args.next().filter(|c| orbiters_update::channels::is_channel(c)),
                _ => {}
            }
        }
        parsed
    }
}

/// What this very file holds, as far as it can be read.
#[cfg(windows)]
fn holds() -> overlay::Holds {
    let file = std::env::current_exe().and_then(std::fs::File::open);
    file.and_then(|mut file| overlay::holds(&mut file)).unwrap_or(overlay::Holds::Programs)
}

/// The programs this setup installs, appended after it by `cargo xtask dist` ([`overlay`]), read once; none in the
/// uninstaller kept in the install folder (the same program, with nothing appended).
pub fn payload() -> Option<&'static [u8]> {
    static PAYLOAD: std::sync::OnceLock<Option<&'static [u8]>> = std::sync::OnceLock::new();
    *PAYLOAD.get_or_init(|| {
        use std::io::{Read as _, Seek as _};
        let mut file = std::fs::File::open(std::env::current_exe().ok()?).ok()?;
        let (start, len) = overlay::locate(&mut file).ok()??;
        let mut bytes = vec![0u8; usize::try_from(len).ok()?];
        file.seek(std::io::SeekFrom::Start(start)).ok()?;
        file.read_exact(&mut bytes).ok()?;
        // Kept for the life of the process, as the bytes compiled into it were.
        Some(&*Box::leak(bytes.into_boxed_slice()))
    })
}

/// The language the setup speaks, for its window and its message boxes: the one the app saved when it is installed here (what the account gave or the
/// person picked), else this computer's. Nobody is signed in to the setup itself.
#[cfg(windows)]
pub fn language_wanted() -> Language {
    let saved = orbiters_update::app_settings_file()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|settings| settings["language"].as_str().and_then(orbiters_i18n::normalize));
    saved.or_else(|| Language::of_computer(&orbiters_ui::fonts::user_locale())).unwrap_or(Language::En)
}

/// The N4N0 mark's animation the app saved here (Settings, Appearance), else the usual one.
#[cfg(windows)]
pub fn logo_wanted() -> orbiters_ui::n4n0_logo::Duo {
    let saved = orbiters_update::app_settings_file().and_then(|path| std::fs::read_to_string(path).ok());
    saved.map_or_else(Default::default, |text| logo_in(&text))
}

/// The one in the app's settings `text`.
#[cfg(windows)]
fn logo_in(text: &str) -> orbiters_ui::n4n0_logo::Duo {
    let settings = serde_json::from_str::<serde_json::Value>(text).unwrap_or_default();
    orbiters_ui::n4n0_logo::Duo::from_id(settings["appearance"]["logo"].as_str().unwrap_or_default())
}

/// Takes the language of [`language_wanted`], and the kanji forms of Japanese for it.
#[cfg(windows)]
pub fn speak() {
    orbiters_i18n::set_language(language_wanted());
    orbiters_ui::fonts::prefer_language(orbiters_i18n::language().tag());
}

/// Four busy threads and no GPU, until its file is gone or a few minutes passed, so that nothing ever has to kill it.
#[cfg(windows)]
fn test_load(running: Option<PathBuf>) {
    const AT_MOST: std::time::Duration = std::time::Duration::from_secs(300);
    let began = std::time::Instant::now();
    let go_on = move || began.elapsed() < AT_MOST && running.as_ref().is_some_and(|file| file.exists());
    let threads: Vec<_> = (0..4)
        .map(|_| {
            let go_on = go_on.clone();
            std::thread::spawn(move || {
                let mut value = 1u64;
                while go_on() {
                    for _ in 0..200_000 {
                        value = value.wrapping_mul(0x0100_0000_01b3).rotate_left(7);
                    }
                    std::hint::black_box(value);
                }
            })
        })
        .collect();
    for thread in threads {
        let _ = thread.join();
    }
}

#[cfg(windows)]
fn main() {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    trace::stage("main");
    system::windows_libraries_first();
    // A test's sandbox (`ORBITERS_SETUP_SANDBOX`): its private registry before anything reads one.
    if let Err(e) = system::enter_sandbox() {
        eprintln!("the setup sandbox could not open: {e:#}"); // i18n: not shown (a test's log line)
        std::process::exit(1);
    }
    // Whether a setup's window comes up, seen from beside it.
    if raw.first().map(String::as_str) == Some(watch::ARGUMENT) {
        speak();
        std::process::exit(watch::run(&raw[1..]));
    }
    // Said before anything else: the app that quits leaves once it hears it, and one started from then on waits for this.
    let at_quit = raw.iter().any(|a| a == orbiters_update::at_quit::ARGUMENT).then(at_quit::Update::begin);
    // What an uninstall left to do at the next sign-in, from a copy of this program: no window, and nothing else.
    if raw.first().map(String::as_str) == Some(orbiters_booster::system::RESTORE_ARGUMENT) {
        let copy = orbiters_booster::system::restorer_copy_path();
        let store = orbiters_booster::system::store_for_user(&copy);
        if orbiters_booster::system::run_restorer(&store) && store.remove_if_empty() {
            // Nothing owed any more: this copy goes too, once it has ended.
            if std::env::current_exe().ok().is_some_and(|me| me.to_string_lossy().eq_ignore_ascii_case(&copy.to_string_lossy())) {
                // And its folder, empty by then, and the Orbiters folder if nothing else of Orbiters' is in it.
                let folder = orbiters_booster::data_dir();
                let parent = folder.parent().map(std::path::Path::to_path_buf);
                let mut folders = vec![folder.as_path()];
                folders.extend(parent.as_deref());
                system::delete_after_exit_with(&copy, &folders);
            }
        }
        return;
    }
    // Test builds' test load for the FPS booster's step 1, as a copy of this program under an allowlisted name.
    if raw.first().map(String::as_str) == Some("--booster-test-load") {
        test_load(raw.get(1).map(PathBuf::from));
        return;
    }
    speak();
    // For review: `--language fr` stays in that language whatever the computer and the app say (the screenshots in each language).
    if let Some(language) = raw.iter().position(|a| a == "--language").and_then(|i| raw.get(i + 1)).and_then(|tag| orbiters_i18n::normalize(tag)) {
        orbiters_i18n::pin_language(language);
        orbiters_ui::fonts::prefer_language(language.tag());
    }
    if let Some(update) = &at_quit {
        update.watch();
    }
    let way = watch::Way::of(&raw);
    let mut args = Args::parse(raw.iter().cloned());
    let pictures = raw.iter().any(|a| a == "--screenshots");
    let holds = holds();
    // Whether this process is the one that is seen: neither without a window, nor one that only starts another.
    let speaks = !args.silent && !args.recover && !pictures && at_quit.is_none();
    if speaks && args.mode != Mode::Uninstall && holds != overlay::Holds::Nothing {
        opening::begin(&format!("opened for {:?}, {}", args.mode, way.word())); // i18n: not shown (a file for us)
    }
    if holds == overlay::Holds::Cut && matches!(args.mode, Mode::Install | Mode::Update) && !args.recover && !pictures {
        std::process::exit(cut_short(speaks));
    }
    // The uninstaller started without asking for anything: it is there to uninstall.
    if holds == overlay::Holds::Nothing && args.mode == Mode::Install {
        args.mode = Mode::Uninstall;
    }
    // An update says so before anything else: what it holds is read next, a hundred megabytes and more.
    let notice = (speaks && args.mode == Mode::Update && !args.hidden).then(ui::update_notice).flatten();
    // Watched from here on, before that is read: a disk or an antivirus can hold it up as well as a graphics card.
    let window = speaks && way != watch::Way::Boxes && (args.mode != Mode::Uninstall || args.relocated);
    if window {
        opening::answers_for_itself(&raw, way);
        watch::begin(&raw);
    }
    trace::stage("notice");
    let payload = payload();
    trace::stage("payload");
    // For review: every page rendered offscreen.
    if let Some(i) = raw.iter().position(|a| a == "--screenshots") {
        let dir = raw.get(i + 1).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("setup-screenshots"));
        if let Err(e) = ui::screenshots(&dir, payload) {
            eprintln!("{e:#}");
            std::process::exit(1);
        }
        return;
    }
    if args.recover {
        std::process::exit(recover(&args));
    }
    if args.mode == Mode::Uninstall && !args.relocated {
        std::process::exit(relocate(&args));
    }
    let code = if let Some(update) = at_quit.filter(|_| args.mode == Mode::Update) {
        update.run(&args, payload)
    } else if args.silent {
        silent(&args, payload)
    } else {
        let shown = if window {
            // (What comes now is what can end this process.)
            watch::is_there(WATCHED_WITHIN);
            let run = std::panic::AssertUnwindSafe(|| ui::run(args.clone(), payload, notice, way == watch::Way::Software));
            let shown = std::panic::catch_unwind(run).unwrap_or_else(|_| Err(anyhow::anyhow!("a panic"))); // i18n: not shown (the log)
            let shown = shown.map_err(|e| {
                eprintln!("the setup's window could not open: {e:#}"); // i18n: not shown (a log line)
                opening::note(&format!("the window did not go on: {e:#}")); // i18n: not shown (a file for us)
            });
            watch::over();
            shown.ok()
        } else {
            drop(notice);
            None
        };
        match shown {
            Some(code) => code,
            // It was there, and what it had begun may be under way still.
            None if watch::shown() => {
                system::message(&opening::stopped(), false, true);
                1
            }
            // No window (no usable graphics): Windows' own message boxes instead.
            None => fallback(&args, payload),
        }
    };
    std::process::exit(code);
}

/// How long the window waits for its watcher: an antivirus can hold that for longer, and nobody waits before nothing for it.
#[cfg(windows)]
const WATCHED_WITHIN: std::time::Duration = std::time::Duration::from_secs(4);

/// Only a part of this setup came: nothing of it can be installed.
#[cfg(windows)]
fn cut_short(speaks: bool) -> i32 {
    opening::note("only a part of this file is there"); // i18n: not shown (a file for us)
    let said = opening::not_whole();
    eprintln!("{said}");
    if speaks {
        system::message(said, false, true);
    }
    1
}

#[cfg(not(windows))]
fn main() {
    let _ = (Args::parse(std::env::args().skip(1)), payload());
    eprintln!("Orbiters - N4N0's setup is for Windows.");
    std::process::exit(1);
}

/// The install folder to uninstall or update: `--dir`, the folder this program is in when it holds an install, or
/// where Windows' installed apps say it is.
#[cfg(windows)]
pub fn install_dir(args: &Args) -> Option<PathBuf> {
    use orbiters_update::InstallRecord;
    if let Some(dir) = &args.dir {
        return Some(dir.clone());
    }
    // A record there that cannot be read now still marks the install (W1-1): what is done with it then says it cannot be read,
    // and a recovery at sign-in is scheduled again, instead of "not installed".
    let holds = |d: &PathBuf| !matches!(InstallRecord::load(d), Ok(None));
    let beside = std::env::current_exe().ok().and_then(|p| p.parent().map(PathBuf::from)).filter(holds);
    beside.or_else(system::registered_dir).filter(holds)
}

/// The folder a new install goes to, unless the person picks another: where it already is, or the default.
#[cfg(windows)]
pub fn target_dir(args: &Args) -> PathBuf {
    args.dir
        .clone()
        .or_else(|| system::registered_dir().filter(|d| !matches!(orbiters_update::InstallRecord::load(d), Ok(None))))
        .unwrap_or_else(orbiters_update::default_install_dir)
}

/// Starts a copy of this program outside the install folder to uninstall, so that the folder (with this program in
/// it) can be removed; the copy removes itself once done.
#[cfg(windows)]
fn relocate(args: &Args) -> i32 {
    // No install left: the copy still runs, for what an earlier run that was cut or an old install left elsewhere (it says
    // when there is nothing at all).
    let dir = install_dir(args);
    let copy = std::env::temp_dir().join(format!("orbiters-uninstall-{}.exe", std::process::id()));
    let started = std::env::current_exe().and_then(|me| std::fs::copy(me, &copy)).and_then(|_| {
        let dir = dir.as_ref().map(|d| d.display().to_string());
        let mut list = vec!["--uninstall", "--relocated"];
        if let Some(dir) = dir.as_deref() {
            list.extend(["--dir", dir]);
        }
        if args.silent {
            list.push("--silent");
        }
        if args.from_app {
            list.push("--from-app");
        }
        system::launch(&copy, &list)
    });
    match started {
        Ok(()) => 0,
        Err(e) => {
            if !args.silent {
                system::message(&orbiters_i18n::tr!("The uninstall could not start: {error}", error = e), false, true);
            }
            1
        }
    }
}

/// Puts back what an update that was cut left, at the sign-in after it. The app, which could not start with Windows meanwhile,
/// starts if it is to.
#[cfg(windows)]
fn recover(args: &Args) -> i32 {
    let Some(dir) = install_dir(args) else { return 1 };
    match swap::recover(&dir) {
        Ok(found) => {
            if found && system::starts_with_windows_from(&dir) && !system::app_runs_from(&dir) {
                relaunch(&dir, true);
            }
            0
        }
        Err(e) => {
            eprintln!("{e:#}");
            // Tried again at the next one; the next setup tries too.
            if let Some(command) = std::env::current_exe().ok().and_then(|me| swap::recover_command(&me, &dir)) {
                let _ = system::schedule_recovery(&command);
            }
            1
        }
    }
}

/// Without a window: the default choices, a running app closed, errors on stderr.
#[cfg(windows)]
fn silent(args: &Args, payload: Option<&'static [u8]>) -> i32 {
    // A retry at sign-in (verifier round 2): only while what it holds is still newer than what is installed; an older
    // or the same version (the app updated meanwhile) is never installed again, and the retry is dropped.
    if args.retry && args.mode == Mode::Update {
        let holds = payload.and_then(|p| orbiters_update::payload::read_index(p).ok()).map(|i| i.version);
        let dir = install_dir(args);
        let installed = match dir.as_deref().map(orbiters_update::InstallRecord::load) {
            Some(Ok(record)) => record.map(|r| r.version),
            Some(Err(e)) => {
                eprintln!("the install record cannot be read now: {e}"); // i18n: not shown (a log line)
                retry_update_at_sign_in(args);
                return 1;
            }
            None => None,
        };
        if !retry_is_due(holds.as_deref(), installed.as_deref()) {
            system::cancel_update_retry();
            return 0;
        }
    }
    if args.mode == Mode::Uninstall {
        let result = uninstall::uninstall(install_dir(args).as_deref(), uninstall::Choices::SAFE, &install::Progress::default(), true);
        done_relocated(args);
        if let Err(e) = &result {
            eprintln!("{e:#}");
        }
        return uninstall::exit_code(&result);
    }
    let progress = install::Progress::default();
    let result = run_task(args, payload, &progress, true);
    after_update(args, &result);
    if let Err(e) = &result {
        eprintln!("{e:#}");
    }
    result.is_err() as i32
}

/// Whether a retried update holding `holds` should run over the install of `installed`: only for a newer version.
fn retry_is_due(holds: Option<&str>, installed: Option<&str>) -> bool {
    matches!((holds, installed), (Some(h), Some(i)) if orbiters_update::is_newer(h, i))
}

/// After an update without a window (silent, or Windows' message boxes): one the app kept from finishing is tried again
/// at the next sign-in; one that went through drops any retry left.
#[cfg(windows)]
fn after_update(args: &Args, result: &anyhow::Result<()>) {
    if args.mode != Mode::Update {
        return;
    }
    match result {
        // At a Quit the app is the person's again: the update waits in it, as one that failed at a start does.
        Err(e) if args.at_quit && e.downcast_ref::<install::StillRunning>().is_some() => {}
        // The app kept running: nothing changed, and the same update is tried again at the next sign-in.
        Err(e) if e.downcast_ref::<install::StillRunning>().is_some() => retry_update_at_sign_in(args),
        Ok(()) => system::cancel_update_retry(),
        Err(_) => {}
    }
}

#[cfg(windows)]
fn retry_update_at_sign_in(args: &Args) {
    if let (Ok(me), Some(dir)) = (std::env::current_exe(), install_dir(args)) {
        if let Err(e) = system::schedule_update_retry(&retry_command(&me, &dir, args)) {
            eprintln!("the update could not be scheduled again: {e:#}"); // i18n: not shown (a log line)
        }
    }
}

/// The command line that tries the update of `dir` again, silently, as `args` asked for it.
#[cfg(windows)]
fn retry_command(setup: &std::path::Path, dir: &std::path::Path, args: &Args) -> String {
    let mut line = format!("\"{}\" --update --silent --retry --dir \"{}\"", setup.display(), dir.display());
    if args.relaunch {
        line.push_str(" --relaunch");
    }
    if args.hidden {
        line.push_str(" --hidden");
    }
    line
}

/// The task of `args` as `--silent` and the message boxes run it.
#[cfg(windows)]
fn run_task(args: &Args, payload: Option<&'static [u8]>, progress: &install::Progress, silent: bool) -> anyhow::Result<()> {
    use anyhow::Context as _;
    let result = match args.mode {
        Mode::Install => {
            let bytes = payload.with_context(|| tr("This setup holds no programs to install."))?;
            let dir = target_dir(args);
            // `--channel` is a choice; without it, an install there keeps its channel, and a new one follows the default.
            let existing = orbiters_update::InstallRecord::read(&dir);
            let (channel, channel_chosen) = match (&args.channel, &existing) {
                (Some(channel), _) => (channel.clone(), true),
                (None, Some(record)) => (record.channel.clone(), record.channel_chosen),
                (None, None) => (orbiters_update::channels::DEFAULT_CHANNEL.into(), false),
            };
            let options = install::Options { dir, desktop_shortcut: true, start_with_windows: false, start_with_steamvr: false, channel, channel_chosen };
            let fresh = orbiters_update::InstallRecord::load(&options.dir)
                .map_err(|e| swap::unreadable(&options.dir.join(orbiters_update::RECORD_FILE), e))?
                .is_none();
            install::install(bytes, &options, progress, silent, fresh).map(|_| options.dir)
        }
        Mode::Update => {
            let bytes = payload.with_context(|| tr("This setup holds no programs to install."))?;
            let dir = install_dir(args).with_context(|| tr("Orbiters - N4N0 is not installed for this Windows account."))?;
            install::update(bytes, &dir, progress, silent).map(|_| dir)
        }
        Mode::Uninstall => {
            let r = uninstall::uninstall(install_dir(args).as_deref(), uninstall::Choices::SAFE, progress, silent);
            done_relocated(args);
            return r.map(drop);
        }
    };
    for note in progress.status().notes {
        eprintln!("{note}");
    }
    // After a failed update, relaunch checks that recovery left a complete installation.
    if args.mode == Mode::Update && args.relaunch {
        if let Some(dir) = install_dir(args).filter(|d| result.is_ok() || !system::app_runs_from(d)) {
            if result.is_ok() {
                prepare_gpu(&dir);
            }
            relaunch(&dir, args.hidden);
        }
    }
    result.map(drop)
}

/// The app's GPU warm-up (`--prepare-gpu`, orbiters-desktop's `gpu::prepare`), started as soon as a version is in place:
/// the first window then finds the GPUs it may draw on known and its shaders compiled, rather than doing both while the
/// person waits for it (batch 1230 round 2: some 400 ms of a first start). It shows nothing and ends by itself. Not from
/// the setup sandbox (the program would be the person's), nor from a folder without one whole version.
#[cfg(windows)]
pub(crate) fn prepare_gpu(dir: &std::path::Path) {
    prepare_gpu_with(dir, system::launch_or_not);
}

/// [`prepare_gpu`], with what starts a program.
#[cfg(windows)]
pub(crate) fn prepare_gpu_with(dir: &std::path::Path, launch: impl FnOnce(&std::path::Path, &[&str]) -> std::io::Result<()>) {
    if orbiters_update::setup_sandbox().is_some() || !swap::whole(dir) {
        return;
    }
    if let Err(e) = launch(&dir.join(orbiters_update::APP_EXE), &["--prepare-gpu"]) {
        eprintln!("the GPU warm-up could not start: {e}"); // i18n: not shown (a log line)
    }
}

/// The app again, after an update: only from a folder holding one version whole (W1-4). After a put-back that could not end, the
/// old program would start beside new files, and hold them while the next recovery tries to end it. Whether it was started.
#[cfg(windows)]
pub fn relaunch(dir: &std::path::Path, hidden: bool) -> bool {
    relaunch_with(dir, hidden, system::launch)
}

/// [`relaunch`], with what starts a program (`launch`: Windows', or a test's that starts nothing); whether it was started.
#[cfg(windows)]
pub(crate) fn relaunch_with(dir: &std::path::Path, hidden: bool, launch: impl FnOnce(&std::path::Path, &[&str]) -> std::io::Result<()>) -> bool {
    // The setup sandbox starts no app: one started from there would be the person's (`--sandbox` is the app's own).
    if orbiters_update::setup_sandbox().is_some() {
        eprintln!("setup sandbox: the app is not started again"); // i18n: not shown (a test's log line)
        return false;
    }
    if !swap::whole(dir) {
        eprintln!("Orbiters - N4N0 is not started again: {} holds no whole version", dir.display()); // i18n: not shown (a log line)
        return false;
    }
    let args: &[&str] = if hidden { &["--hidden"] } else { &[] };
    let started = launch(&dir.join(orbiters_update::APP_EXE), args);
    if let Err(e) = &started {
        eprintln!("Orbiters - N4N0 could not be started again: {e}");
    }
    started.is_ok()
}

/// The uninstaller's copy outside the install folder goes once it has finished.
#[cfg(windows)]
pub fn done_relocated(args: &Args) {
    if args.relocated {
        if let Ok(me) = std::env::current_exe() {
            system::delete_after_exit(&me);
        }
    }
}

/// The setup in Windows' message boxes, for a computer where its window cannot open.
#[cfg(windows)]
fn fallback(args: &Args, payload: Option<&'static [u8]>) -> i32 {
    let version = payload.and_then(|p| orbiters_update::payload::read_index(p).ok()).map(|i| i.version).unwrap_or_default();
    let ask = match args.mode {
        Mode::Install => Some(orbiters_i18n::tr!("Install Orbiters - N4N0 {version} in {folder}?\n\nIf it is running, it closes first.", version = version, folder = target_dir(args).display())),
        Mode::Uninstall => Some(tr("Uninstall Orbiters - N4N0?\n\nYour captures, settings and sign-ins are kept.").to_string()),
        Mode::Update => None,
    };
    if let Some(question) = ask {
        let question = opening::with_file(format!("{}\n\n{question}", opening::asked_by_windows()));
        if !system::message(&question, true, false) {
            done_relocated(args);
            return 1;
        }
    }
    let progress = install::Progress::default();
    let result = run_task(args, payload, &progress, true);
    // The same retry rule as the silent update (verifier round 2: the message boxes skipped it).
    after_update(args, &result);
    match result {
        Ok(()) => {
            match args.mode {
                Mode::Install => {
                    let notes = progress.status().notes;
                    let said = if notes.is_empty() {
                        orbiters_i18n::tr!("Orbiters - N4N0 {version} is installed. Find it in the Start menu.", version = version)
                    } else {
                        format!("{}\n\n{}", orbiters_i18n::tr!("Version {version} is in place.", version = version), notes.join("\n"))
                    };
                    system::message(&said, false, false);
                    relaunch(&target_dir(args), false);
                }
                Mode::Uninstall => {
                    system::message(tr("Orbiters - N4N0 is uninstalled."), false, false);
                }
                Mode::Update => {}
            }
            0
        }
        Err(e) => {
            opening::note("it failed"); // i18n: not shown (a file for us)
            system::message(&opening::with_file(format!("{e:#}")), false, true);
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The mark's animation as the app saved it; the usual one for settings without it, with one this version does not know, or unreadable.
    #[cfg(windows)]
    #[test]
    fn the_mark_is_as_the_app_has_it() {
        use orbiters_ui::n4n0_logo::Duo;
        assert_eq!(logo_in(r#"{ "appearance": { "logo": "city_block" } }"#), Duo::CityBlock);
        for text in ["", "{", "[]", r#"{ "language": "fr" }"#, r#"{ "appearance": { "logo": "origami" } }"#, r#"{ "appearance": { "logo": 3 } }"#] {
            assert_eq!(logo_in(text), Duo::Typed, "{text}");
        }
    }

    // Also check the Windows removal inventory on non-Windows builders.
    #[test]
    fn project_sync_removes_only_its_own_records() {
        let src = include_str!("install.rs");
        let list = |name| src.split_once(name).unwrap().1.split_once("];").unwrap().0;
        let data = list("const OWN_DATA:");
        let lists = list("const OWN_LISTS:");
        assert!(data.contains(r#"("link", Kind::Folder)"#));
        for record in ["kept-projects", "kept-projects-done"] {
            assert!(data.contains(&format!(r#"("{record}.json", Kind::File)"#)));
            assert!(lists.contains(&format!(r#""{record}""#)));
        }
        for personal in [r#""Unity""#, r#""projects""#, "(conflict)", "(recovered)", ".orbiters-"] {
            assert!(!data.contains(personal) && !lists.contains(personal));
        }
    }

    /// The retry a waiting automatic update schedules is the same update, silent, with what it was asked for.
    #[cfg(windows)]
    #[test]
    fn a_waiting_update_is_tried_again_the_same_way() {
        let args = Args::parse(["--update", "--silent", "--relaunch", "--hidden"].map(String::from));
        let line = retry_command(std::path::Path::new(r"C:\U\setup.exe"), std::path::Path::new(r"C:\P\Orbiters - N4N0"), &args);
        assert_eq!(line, r#""C:\U\setup.exe" --update --silent --retry --dir "C:\P\Orbiters - N4N0" --relaunch --hidden"#);
        assert!(Args::parse(["--update", "--silent", "--retry"].map(String::from)).retry);
    }

    /// Verifier round 2: a retry left from an older update never puts that older (or the same) version back over a
    /// newer install; it runs only while still newer.
    #[test]
    fn a_retry_never_installs_an_older_or_the_same_version() {
        assert!(retry_is_due(Some("0.3.6-dev.26"), Some("0.3.6-dev.25")));
        assert!(!retry_is_due(Some("0.3.6-dev.25"), Some("0.3.6-dev.25")));
        assert!(!retry_is_due(Some("0.3.6-dev.24"), Some("0.3.6-dev.30")));
        assert!(!retry_is_due(Some("0.3.6-dev.26"), None), "nothing installed: no retry");
        assert!(!retry_is_due(None, Some("0.3.6")));
    }

    /// The update channel (CHANNELS.md): `--channel` is a choice; the window preselects the install's choice, else the
    /// default (nightly, for now), and an install that never chose stays unchosen.
    #[test]
    fn the_channel_is_chosen_or_follows_the_default() {
        assert_eq!(Args::parse(["--silent", "--channel", "stable"].map(String::from)).channel.as_deref(), Some("stable"));
        assert_eq!(Args::parse(["--silent", "--channel", "nightly"].map(String::from)).channel.as_deref(), Some("nightly"));
        assert_eq!(Args::parse(["--silent", "--channel", "beta"].map(String::from)).channel, None, "no such channel: the default");
        assert_eq!(Args::parse(["--silent"].map(String::from)).channel, None);
    }

    #[cfg(windows)]
    #[test]
    fn the_welcome_page_respects_the_installed_channel() {
        let record = |channel: &str, chosen: bool| orbiters_update::InstallRecord { channel: channel.into(), channel_chosen: chosen, ..crate::install::tests::record(&[]) };
        assert_eq!(ui::initial_channel(None), orbiters_update::channels::DEFAULT_CHANNEL);
        assert_eq!(ui::initial_channel(Some(&record("stable", false))), orbiters_update::channels::DEFAULT_CHANNEL, "an install from before the channels");
        assert_eq!(ui::initial_channel(Some(&record("stable", true))), "stable");
        assert_eq!(ui::initial_channel(Some(&record("nightly", true))), "nightly");
        // The feed policy's default replaces the preselection only while nothing was chosen, here or before.
        assert!(ui::follows_default(false, None) && ui::follows_default(false, Some(&record("stable", false))));
        assert!(!ui::follows_default(true, None), "picked on the welcome page");
        assert!(!ui::follows_default(false, Some(&record("stable", true))), "chosen by the install there");
    }

    #[test]
    fn arguments_pick_the_mode() {
        let a = Args::parse(["--update", "--relaunch", "--hidden", "--dir", "C:/x"].map(String::from));
        assert_eq!(a.mode, Mode::Update);
        assert!(a.relaunch && a.hidden && !a.silent);
        assert_eq!(a.dir, Some(PathBuf::from("C:/x")));
        let u = Args::parse(["--uninstall", "--silent"].map(String::from));
        assert_eq!(u.mode, Mode::Uninstall);
        assert!(u.silent && !u.relocated);
        assert_eq!(Args::parse(Vec::new()).mode, Mode::Install);
        let q = Args::parse(["--update", "--silent", "--at-quit", "--dir", "C:/x"].map(String::from));
        assert!(q.mode == Mode::Update && q.silent && q.at_quit && !q.relaunch, "no window, and the app stays closed");
        assert!(!a.at_quit && !u.at_quit);
        let r = Args::parse(["--recover", "--dir", "C:/x"].map(String::from));
        assert!(r.recover && r.dir == Some(PathBuf::from("C:/x")) && !a.recover && !u.recover);
    }
}
