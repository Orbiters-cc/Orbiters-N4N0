//! Starting Orbiters - N4N0 with Windows (the person's own registry) and with SteamVR (among its startup overlay apps,
//! through the app's manifest). Settings shows both and changes them at once. SteamVR is told only while it runs (it
//! is never started for this): a choice made while it does not, here or in the setup, waits in the settings
//! (`startup.steamvr_pending`), and the service tells SteamVR the next time it runs. Otherwise the service takes what
//! SteamVR says then, which its own settings may have changed.

use orbiters_core::settings::StartupSettings;
use orbiters_i18n::tr;
use orbiters_openvr::applications::{self, Manifest};
use orbiters_update::{DISPLAY_NAME, STEAMVR_APP_KEY, STEAMVR_ARGUMENTS, STEAMVR_DESCRIPTION};
use std::path::{Path, PathBuf};

/// SteamVR's description of the program at `exe`.
fn manifest(exe: &Path) -> Manifest<'_> {
    Manifest { key: STEAMVR_APP_KEY, binary: exe, arguments: STEAMVR_ARGUMENTS, name: DISPLAY_NAME, description: STEAMVR_DESCRIPTION }
}

/// This program and where its SteamVR manifest goes.
fn this_program() -> Result<(PathBuf, PathBuf), applications::StartupError> {
    let exe = std::env::current_exe().map_err(|e| applications::StartupError::File("locate program", e))?; // i18n: not shown (diagnostics)
    let path = orbiters_update::steamvr_manifest_path().ok_or_else(|| {
        applications::StartupError::File("locate manifest", std::io::Error::other(tr("no settings folder for SteamVR's manifest"))) // i18n: not shown (diagnostics)
    })?;
    Ok((exe, path))
}

/// Whether Windows starts the app when the person signs in (this copy or another one).
pub fn starts_with_windows() -> bool {
    #[cfg(windows)]
    {
        orbiters_update::windows_start::program().is_some()
    }
    #[cfg(target_os = "macos")]
    {
        mac::is_set()
    }
    #[cfg(target_os = "linux")]
    {
        crate::linux::startup::is_set()
    }
}

/// Has Windows start this program, in the tray, when the person signs in; or no longer.
pub fn set_start_with_windows(on: bool) -> anyhow::Result<()> {
    #[cfg(windows)]
    {
        orbiters_update::windows_start::set(&std::env::current_exe()?, on)
    }
    #[cfg(target_os = "macos")]
    {
        mac::set(on)
    }
    #[cfg(target_os = "linux")]
    {
        crate::linux::startup::set(on)
    }
}

/// Starting at login on the Mac: a launch agent of the person's own (`~/Library/LaunchAgents`, no administrator rights)
/// that runs the app in the menu bar.
#[cfg(target_os = "macos")]
pub mod mac {
    use orbiters_core::app_log::OrLog as _;
    use orbiters_i18n::tr;
    use std::path::{Path, PathBuf};

    const LABEL: &str = "cc.orbiters.n4n0";

    fn agent_file() -> anyhow::Result<PathBuf> {
        Ok(std::env::var_os("HOME").map(PathBuf::from).ok_or_else(|| anyhow::anyhow!("{}", tr("no home folder")))?.join("Library/LaunchAgents").join(format!("{LABEL}.plist")))
    }

    fn escape(text: &str) -> String {
        text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
    }

    /// The launch agent that starts `exe` at login, in the menu bar.
    pub fn agent(exe: &Path) -> String {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{LABEL}</string>
    <key>ProgramArguments</key>
    <array>
        <string>{}</string>
        <string>--hidden</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>ProcessType</key>
    <string>Interactive</string>
    <key>LimitLoadToSessionType</key>
    <string>Aqua</string>
</dict>
</plist>
"#,
            escape(&exe.to_string_lossy())
        )
    }

    pub fn is_set() -> bool {
        agent_file().is_ok_and(|p| p.is_file())
    }

    pub fn set(on: bool) -> anyhow::Result<()> {
        let path = agent_file()?;
        if on {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&path, agent(&std::env::current_exe()?))?;
        } else if let Err(e) = std::fs::remove_file(&path) {
            anyhow::ensure!(e.kind() == std::io::ErrorKind::NotFound, "{}: {e}", path.display());
        }
        Ok(())
    }

    /// An app that moved or was updated elsewhere keeps its start: the agent names the program running now.
    pub fn follow_this_program() {
        if !is_set() {
            return;
        }
        let (Ok(path), Ok(exe)) = (agent_file(), std::env::current_exe()) else { return };
        let wanted = agent(&exe);
        if std::fs::read_to_string(&path).ok().as_deref() != Some(wanted.as_str()) {
            std::fs::write(&path, wanted).or_log("a file could not be written");
        }
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn the_agent_names_the_program_in_the_menu_bar() {
            let text = super::agent(std::path::Path::new("/Applications/Orbiters & co.app/Contents/MacOS/orbiters-desktop"));
            assert!(text.contains("<string>/Applications/Orbiters &amp; co.app/Contents/MacOS/orbiters-desktop</string>"));
            assert!(text.contains("<string>--hidden</string>") && text.contains("<key>RunAtLoad</key>"));
        }
    }
}

/// Has SteamVR start this program with itself, or no longer: `Ok(true)` once it was told, `Ok(false)` when SteamVR is not
/// running (the choice then waits for it in the settings).
pub fn set_start_with_steamvr(_on: bool) -> Result<bool, String> {
    // The window marks its choice pending. Only the runtime owner reconciles it;
    // a Settings checkbox must not initialize a competing vrclient.
    Ok(false)
}

fn report(e: applications::StartupError) {
    let (stage, code) = e.detail();
    let stage = orbiters_core::app_log::Word(stage);
    if let Some(code) = code {
        log_warn!("SteamVR startup failed at {stage}, code {code}", stage = stage, code = code);
    } else {
        log_warn!("SteamVR startup failed at {stage}", stage = stage);
    }
}

fn apply_pending(startup: &StartupSettings, result: Result<(), applications::StartupError>) -> Option<StartupSettings> {
    if let Err(e) = result {
        report(e);
        return None;
    }
    Some(StartupSettings { steamvr_pending: false, ..startup.clone() })
}

/// What the settings keep once SteamVR, which runs, was asked: a choice still waiting is told to it; else what it says
/// is taken, and its manifest made to name this program if it starts the app (an install that moved). `None`: nothing
/// to change.
pub fn reconcile(client: &orbiters_openvr::Client, startup: &StartupSettings) -> Option<StartupSettings> {
    let (exe, path) = this_program().map_err(report).ok()?;
    let manifest = manifest(&exe);
    let mut next = startup.clone();
    if startup.steamvr_pending {
        return apply_pending(startup, client.set_start_with_steamvr(&manifest, &path, startup.steamvr));
    } else {
        next.steamvr = client.starts_with_steamvr(STEAMVR_APP_KEY);
        if next.steamvr && may_claim(&exe, applications::manifest_binary(&path).as_deref()) && std::fs::read_to_string(&path).ok().as_deref() != Some(manifest.json().as_str()) {
            if let Err(e) = client.set_start_with_steamvr(&manifest, &path, true) {
                report(e);
            }
        }
    }
    (next != *startup).then_some(next)
}

/// Whether this program may put its own name in SteamVR's manifest, which names `named`: when it names it already, names
/// none, or names one that is gone (an install that moved). Never while another program is there: on 2026-11-12 a test
/// build run beside the installed app took the manifest, was deleted, and SteamVR knew no application any more.
fn may_claim(exe: &Path, named: Option<&Path>) -> bool {
    named.is_none_or(|named| named == exe || !named.exists())
}

/// SteamVR is made to know the application, whether or not it starts it: it is by its manifest that SteamVR tells this
/// program's connection from any other's, and reads the application's own saved bindings for it. A manifest that names
/// a program that is gone is written again. Before the overlay says who it is.
pub fn keep_known(client: &orbiters_openvr::Client) {
    let Ok((exe, path)) = this_program() else { return };
    let named = applications::manifest_binary(&path);
    if !may_claim(&exe, named.as_deref()) || (named.as_deref() == Some(exe.as_path()) && client.is_application_installed(STEAMVR_APP_KEY)) {
        return;
    }
    if let Err(code) = client.register_manifest(&manifest(&exe), &path) {
        log_warn!("SteamVR's manifest of the app: error {code}", code = code);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn settings_only_clear_pending_after_steamvr_accepts_the_change() {
        for steamvr in [true, false] {
            let choice = super::StartupSettings { steamvr, steamvr_pending: true };
            for e in [super::applications::StartupError::File("write manifest", std::io::Error::from_raw_os_error(5)), super::applications::StartupError::Switch(steamvr, 107)] {
                assert!(super::apply_pending(&choice, Err(e)).is_none());
            }
            let done = super::apply_pending(&choice, Ok(())).unwrap();
            assert!(!done.steamvr_pending);
            assert_eq!(done.steamvr, steamvr);
        }
    }

    #[test]
    fn a_manifest_is_taken_only_from_a_program_that_is_gone() {
        let here = std::env::current_exe().unwrap();
        let gone = here.with_file_name("no-such-program-anywhere.exe");
        let other = std::env::temp_dir();
        assert!(super::may_claim(&here, None));
        assert!(super::may_claim(&here, Some(&here)));
        assert!(super::may_claim(&here, Some(&gone)));
        assert!(!super::may_claim(&here, Some(&other)), "another program that is still there keeps the manifest");
    }
    #[test]
    fn a_settings_choice_waits_for_the_runtime_owner_without_connecting() {
        assert_eq!(super::set_start_with_steamvr(true), Ok(false));
        assert_eq!(super::set_start_with_steamvr(false), Ok(false));
    }
    #[cfg(windows)]
    #[test]
    fn the_setup_leaves_its_choice_where_the_app_reads_its_settings() {
        // The installed app's file, computed (a test's own settings are elsewhere, night6).
        assert_eq!(orbiters_update::app_settings_file(), Some(orbiters_core::paths::platform_settings_file()));
    }
}
