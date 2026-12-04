//! Updates of an installed app (`orbiters_update`). Channels (batch 1203, CHANNELS.md): nightly or stable, both from
//! orbiters.cc; the person's choice (Settings, else the setup's) or the default the feed's signed policy names, which
//! also withdraws bad versions (an install on one goes back to the newest good build: `orbiters_update::channels`).
//! The tray service looks for a newer release of the install's channel
//! a few seconds after it starts and every half hour (every two minutes in the development environment, whose feed is
//! the development server on this computer); a newer one's setup is downloaded in the background and checked
//! against the size and SHA-256 its signed release gives, then waits for the person. "Restart to update" (the window:
//! Settings' About, the sidebar) has the service start that setup and quit: the setup replaces the files once nothing
//! runs from the install folder any more, then starts the app again. While a recording, a reconstruction, a call or an
//! upload runs ([`Snapshot::busy_with`](crate::state::Snapshot::busy_with)), the restart waits for it to end, unless
//! the person restarts at once. A setup that was ready when the app quit is installed when it starts next, before
//! anything runs ([`pending_setup`]), once: one that failed is left to the person's restart. A copy the setup did not
//! install (a development build) never updates itself.

use orbiters_core::locks::*;
use super::{Controller, NoticeKind, Shared};
use crate::ipc::UpdateAction;
use crate::state::UpdateState;
use orbiters_update::{InstallRecord, Release};
use orbiters_i18n::tr;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// The first look, a moment after the app starts: a newer version shows beside its name at once.
const FIRST_LOOK: Duration = Duration::from_secs(5);
/// Then every so often (a request of a few hundred bytes), and more often in the development environment, whose
/// builds come one after another while they are being tried.
const EVERY: Duration = Duration::from_secs(30 * 60);
const EVERY_DEVELOPMENT: Duration = Duration::from_secs(2 * 60);
/// A restart waiting for the work to end looks this often.
const IDLE_POLL: Duration = Duration::from_secs(5);
/// Beside a downloaded setup ([`Ready`]).
const READY_FILE: &str = "ready.json";

/// What restarts the app into a setup (the service: it starts the setup, then quits).
pub type Restarter = Box<dyn Fn(&Path, &Path) + Send + Sync>;

#[derive(Default)]
pub(super) struct UpdateRuntime {
    /// The install this app runs from; `None` for a copy the setup did not install.
    install: Option<PathBuf>,
    /// Its install record: the channel the setup chose, or none chosen.
    record: Option<InstallRecord>,
    /// Wakes the updates thread to look now.
    wake: Option<mpsc::Sender<()>>,
    restarter: Option<Restarter>,
}

/// A downloaded setup, as noted beside it: which release it installs, and whether it was started once.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Ready {
    version: String,
    sha256: String,
    size: u64,
    #[serde(default)]
    notes: String,
    /// Started to install it: an app that starts and is still older than it finds it failed, and leaves it to the
    /// person.
    #[serde(default)]
    started: bool,
    /// Older than the build that downloaded it, on purpose: the latest stable put in place of a newer nightly, or the good
    /// build that replaces a withdrawn one (`orbiters_update::channels`). Notes from before say no.
    #[serde(default)]
    older: bool,
}

/// Whether `ready` is still to be installed over this build: newer, or an older one chosen on purpose that is not this
/// very version.
fn wanted(ready: &Ready) -> bool {
    let current = orbiters_core::app_version();
    orbiters_update::is_newer(&ready.version, current) || (ready.older && ready.version != current)
}

fn read_ready() -> Option<Ready> {
    serde_json::from_slice(&std::fs::read(orbiters_update::updates_dir().join(READY_FILE)).ok()?).ok()
}

/// Notes `ready` beside its setup; an error when the note could not be written (then nothing may rely on it).
fn write_ready(ready: &Ready) -> std::io::Result<()> {
    let path = orbiters_update::updates_dir().join(READY_FILE);
    let written = serde_json::to_vec_pretty(ready).map_err(std::io::Error::other).and_then(|json| orbiters_core::write_atomic(&path, &json));
    if let Err(e) = &written {
        log_warn!("updates: {}: {e}", path.display(), e = e);
    }
    written
}

/// The note kept for the release `ready` describes, when it is that note (version, digest AND size): it is kept as it is
/// (with whether it was started). One of the same version that differs (a note left from a damaged download) is not:
/// it is written again, never trusted for a Ready the restart would then call damaged (verifier, CORE-C6).
fn same_note(noted: Option<Ready>, ready: &Ready) -> Option<Ready> {
    noted.filter(|r| r.version == ready.version && r.sha256 == ready.sha256 && r.size == ready.size)
}

/// Whether `setup` is the whole file `ready` names.
fn verified(setup: &Path, ready: &Ready) -> bool {
    std::fs::metadata(setup).is_ok_and(|m| m.len() == ready.size) && orbiters_update::sha256_file(setup).is_ok_and(|h| h == ready.sha256)
}

/// Removes what the updates folder holds but the setup of `keep` and its note (an installed update's setup, a
/// download given up).
fn tidy(keep: Option<&str>) {
    let Ok(entries) = std::fs::read_dir(orbiters_update::updates_dir()) else { return };
    let kept = keep.map(orbiters_update::setup_file);
    for entry in entries.flatten() {
        let path = entry.path();
        let keep_this = kept.as_ref().is_some_and(|k| *k == path) || (keep.is_some() && path.file_name().is_some_and(|n| n == READY_FILE));
        if !keep_this {
            // One still running (the setup that just started this app) goes next time.
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// A sandboxed service (`--hidden --sandbox`, `children::sandboxed_service`) never updates itself: the updates folder, the
/// update ready in it and the setup it would start are the person's own install's (`orbiters_update` keeps them by Windows
/// account, not by the app's sandbox). 2026-12-04: a test's service started from a copy of an older install found the
/// person's downloaded update ready, marked it started and ran that real setup over the copy, which pointed the person's
/// installed-apps entry and shortcuts at the copy.
fn sandboxed() -> bool {
    crate::children::sandboxed_service().is_some()
}

/// The setup to install before the app starts: one that was ready, newer than this app and never started; it is
/// marked started. Returns it and the install folder.
pub fn pending_setup() -> Option<(PathBuf, PathBuf)> {
    if sandboxed() {
        return None;
    }
    let (dir, _) = InstallRecord::of_this_program()?;
    let ready = read_ready()?;
    if ready.started || !wanted(&ready) {
        return None;
    }
    let setup = orbiters_update::setup_file(&ready.version);
    if !verified(&setup, &ready) {
        return None;
    }
    // Started once only: without the mark on disk, a setup that fails would start again at every start.
    write_ready(&Ready { started: true, ..ready }).ok()?;
    Some((setup, dir))
}

/// Starts `setup` to update the install in `dir` once this app has quit, then start it again (`hidden`: in the tray,
/// as it was). Not in the service's job: it outlives the app.
#[cfg(target_os = "macos")]
pub fn start_setup(setup: &Path, dir: &Path, hidden: bool) -> std::io::Result<()> {
    crate::mac_update::start(setup, dir, hidden)
}

/// Starts `setup` to update the install in `dir` once this app has quit, then start it again (`hidden`: in the tray,
/// as it was). Not in the service's job: it outlives the app.
#[cfg(windows)]
pub fn start_setup(setup: &Path, dir: &Path, hidden: bool) -> std::io::Result<()> {
    let mut cmd = std::process::Command::new(setup);
    cmd.arg("--update").arg("--dir").arg(dir).arg("--relaunch");
    if hidden {
        cmd.arg("--hidden");
    }
    cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    cmd.spawn().map(drop)
}

/// Not yet on Linux, and never Windows' setup.
#[cfg(target_os = "linux")]
pub fn start_setup(setup: &Path, dir: &Path, hidden: bool) -> std::io::Result<()> {
    crate::linux::update::start(setup, dir, hidden)
}

/// The channel the person chose: in Settings (a channel there is), else in the setup; `None`: none chosen, the feed's
/// default is followed.
fn chosen_channel(in_settings: Option<&str>, record: &InstallRecord) -> Option<String> {
    match in_settings {
        Some(channel) if orbiters_update::channels::is_channel(channel) => Some(channel.to_string()),
        _ if record.channel_chosen && orbiters_update::channels::is_channel(&record.channel) => Some(record.channel.clone()),
        _ => None,
    }
}

/// Before an older build replaces this one: the settings file copied beside it (`settings.json.before-<version>`), since
/// the older build drops, when it saves them, what it does not know. Copied again each time.
fn keep_settings_before(version: &str) {
    let Some(file) = orbiters_update::app_settings_file() else { return };
    let copy = file.with_file_name(format!("settings.json.before-{version}"));
    if let Err(e) = std::fs::copy(&file, &copy) {
        log_warn!("updates: {} could not be kept: {e}", copy.display(), e = e);
    }
}

impl Controller {
    /// Starts looking for updates, for an app the setup installed.
    pub(super) fn start_updates(self: &Shared) {
        if !orbiters_core::here::HERE.updates || sandboxed() {
            return;
        }
        let Some((dir, record)) = InstallRecord::of_this_program() else { return };
        if orbiters_update::public_key().is_none() {
            log_info!("updates: this build has no release key; it does not update itself");
            return;
        }
        // An update that installed (this app is its version or newer) leaves its setup behind.
        match read_ready() {
            Some(ready) if wanted(&ready) => {}
            _ => tidy(None),
        }
        let chosen = chosen_channel(self.view().settings.update_channel.as_deref(), &record);
        self.update(|s| {
            s.update.enabled = true;
            // Until the feed's policy is read: the choice, else the built-in default.
            s.update.channel = chosen.clone().unwrap_or_else(|| orbiters_update::channels::DEFAULT_CHANNEL.into());
            s.update.chosen = chosen.is_some();
        });
        let (tx, rx) = mpsc::channel();
        {
            let mut u = self.updates.locked();
            u.install = Some(dir);
            u.record = Some(record);
            u.wake = Some(tx);
        }
        let c = self.clone();
        let spawned = std::thread::Builder::new().name("updates".into()).spawn(move || {
            let mut next = Instant::now() + FIRST_LOOK;
            loop {
                let waiting = c.view().update.restart_when_idle;
                let wait = if waiting { IDLE_POLL.min(next.saturating_duration_since(Instant::now())) } else { next.saturating_duration_since(Instant::now()) };
                let asked = match rx.recv_timeout(wait) {
                    Ok(()) => true,
                    Err(mpsc::RecvTimeoutError::Timeout) => false,
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                };
                if c.quitting.load(Ordering::Relaxed) {
                    return;
                }
                if asked || Instant::now() >= next {
                    c.look_for_update();
                    next = Instant::now() + if orbiters_update::development() { EVERY_DEVELOPMENT } else { EVERY };
                }
                if c.view().update.restart_when_idle && c.busy_with().is_none() {
                    c.restart_to_update(true);
                }
            }
        });
        if let Err(e) = spawned {
            log_warn!("updates: {e}", e = e);
        }
    }

    /// Lets the service restart the app into a setup.
    pub fn set_restarter(&self, restarter: Restarter) {
        self.updates.locked().restarter = Some(restarter);
    }

    /// What a restart would cut short now.
    pub fn busy_with(&self) -> Option<&'static str> {
        self.snapshot.locked().busy_with()
    }

    pub fn update_action(self: &Shared, action: UpdateAction) {
        if sandboxed() {
            return;
        }
        match action {
            UpdateAction::Check => {
                if let Some(wake) = &self.updates.locked().wake {
                    let _ = wake.send(());
                }
            }
            UpdateAction::Restart { now } => self.restart_to_update(now),
            UpdateAction::CancelRestart => {
                self.update_if(|s| std::mem::replace(&mut s.update.restart_when_idle, false));
            }
            UpdateAction::InstallStable => {
                let c = self.clone();
                let _ = std::thread::Builder::new().name("updates-stable".into()).spawn(move || c.install_stable());
            }
        }
    }

    /// "Install Stable now": the latest stable release, downloaded to replace this newer build, once the downgrade rule
    /// allows it; the settings are copied aside first (an older build drops what it does not know when it saves them).
    fn install_stable(self: &Shared) {
        let Some(key) = orbiters_update::public_key() else { return };
        let release = match orbiters_update::net::fetch_release(orbiters_update::STABLE, &key) {
            Ok(release) if orbiters_update::channels::is_stable_version(&release.version) => release,
            Ok(release) => {
                log_warn!("updates: stable.json names {version}, not a stable version", version = release.version);
                return;
            }
            Err(e) => {
                let message = tr!("Orbiters could not be asked for updates ({error}).", error = format!("{e:#}"));
                self.update(|s| s.update.state = UpdateState::Failed { message });
                return;
            }
        };
        if let Err(why) = orbiters_update::channels::downgrade(&release, orbiters_update::channels::DATA_FORMAT) {
            self.notify(NoticeKind::Warning, why.clone());
            self.update(|s| s.update.stable_refused = Some(why));
            return;
        }
        keep_settings_before(&release.version);
        self.download_update(release, true);
    }

    /// Asks the feed's policy and the releases of the channel this install follows; downloads the one [`choose`] picks:
    /// a newer one, or the good build that replaces this one when it was withdrawn.
    ///
    /// [`choose`]: orbiters_update::channels::choose
    fn look_for_update(self: &Shared) {
        use orbiters_update::channels::{self, Choice};
        let Some(key) = orbiters_update::public_key() else { return };
        let ready = matches!(self.snapshot.locked().update.state, UpdateState::Ready { .. });
        if !ready {
            self.update(|s| s.update.state = UpdateState::Checking);
        }
        // The default of installs that chose none, and the withdrawn versions: a feed that cannot be read gives the
        // built-in default and withdraws nothing (it never stops the updates themselves).
        let policy = orbiters_update::net::fetch_policy(&key).unwrap_or_else(|e| {
            log_warn!("updates: the channel policy: {e:#}", e = e);
            channels::Policy::fallback()
        });
        let record = self.updates.locked().record.clone();
        let chosen = record.as_ref().and_then(|r| chosen_channel(self.view().settings.update_channel.as_deref(), r));
        let channel = chosen.clone().unwrap_or_else(|| policy.default_channel.clone());
        self.update(|s| {
            s.update.channel = channel.clone();
            s.update.chosen = chosen.is_some();
        });
        let mut offered = Vec::new();
        let mut failure = None;
        for file in channels::feeds_of(&channel) {
            match orbiters_update::net::fetch_release(file, &key) {
                Ok(release) => offered.push(release),
                // Nothing out on this channel yet.
                Err(e) if orbiters_update::net::none_published(&e) => {}
                Err(e) => {
                    log_warn!("updates: {file}: {e:#}", file = file, e = e);
                    failure.get_or_insert(e);
                }
            }
        }
        if offered.is_empty() {
            if let Some(e) = failure {
                if !ready {
                    let error = format!("{e:#}");
                    let message = if orbiters_update::development() {
                        tr!("The development server could not be asked for updates ({error}).", error = error)
                    } else {
                        tr!("Orbiters could not be asked for updates ({error}).", error = error)
                    };
                    self.update(|s| s.update.state = UpdateState::Failed { message });
                }
                return;
            }
        }
        let checked = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or_default();
        let current = orbiters_core::app_version();
        // On stable with a newer (nightly) build: the latest stable, for "Install Stable now", and why not when it cannot.
        let behind = offered.iter().find(|r| r.channel == orbiters_update::STABLE && channel == orbiters_update::STABLE && orbiters_update::is_newer(current, &r.version)).cloned();
        self.update(|s| {
            s.update.checked = Some(checked);
            s.update.stable_behind = behind.as_ref().map(|r| r.version.clone());
            s.update.stable_refused = behind.as_ref().and_then(|r| channels::downgrade(r, channels::DATA_FORMAT).err());
        });
        let (release, older) = match channels::choose(&channel, current, channels::DATA_FORMAT, &offered, &policy) {
            Choice::Update(release) => (release, false),
            Choice::Rollback(release) => {
                orbiters_core::diagnostics::event("update check: this version was withdrawn, going back", &[orbiters_core::diagnostics::Fact::version("version", &release.version)]); // i18n: not shown (a diagnostics event)
                keep_settings_before(&release.version);
                (release, true)
            }
            Choice::RollbackRefused(_, why) => {
                self.update(|s| s.update.state = UpdateState::Failed { message: tr!("This version was taken back because of a problem. {why}", why = why) });
                return;
            }
            Choice::Stay => {
                // A setup chosen on purpose (Install Stable now) stays ready; anything else of before goes.
                let kept_older = channel == orbiters_update::STABLE && matches!(&self.view().update.state, UpdateState::Ready { older: true, .. });
                if !kept_older {
                    self.update(|s| s.update.state = UpdateState::Idle);
                    tidy(None);
                }
                return;
            }
        };
        let same = matches!(&self.view().update.state, UpdateState::Ready { version, .. } if *version == release.version);
        if !same {
            orbiters_core::diagnostics::event("update check: a newer version found, downloading", &[orbiters_core::diagnostics::Fact::version("version", &release.version)]); // i18n: not shown (a diagnostics event)
            self.download_update(release, older);
        }
    }

    /// Downloads a release's setup (going on from an earlier try), notes it, and tells the person it is ready.
    fn download_update(self: &Shared, release: Release, older: bool) {
        let version = release.version.clone();
        let setup = orbiters_update::setup_file(&version);
        let ready = Ready {
            version: version.clone(),
            sha256: release.installer.sha256.clone(),
            size: release.installer.size,
            notes: release.notes.clone(),
            started: false,
            older,
        };
        let noted = same_note(read_ready(), &ready);
        if !verified(&setup, &ready) {
            self.update(|s| s.update.state = UpdateState::Downloading { version: version.clone(), fraction: 0.0 });
            let mut shown = 0.0f32;
            let downloaded = orbiters_update::net::download(
                &release.installer,
                &setup,
                |have, total| {
                    let fraction = have as f32 / total.max(1) as f32;
                    if fraction - shown >= 0.01 || fraction >= 1.0 {
                        shown = fraction;
                        self.update(|s| {
                            if let UpdateState::Downloading { fraction: f, .. } = &mut s.update.state {
                                *f = fraction;
                            }
                        });
                    }
                },
                &self.quitting,
            );
            if let Err(e) = downloaded {
                log_warn!("updates: {e:#}", e = e);
                if !self.quitting.load(Ordering::Relaxed) {
                    orbiters_core::diagnostics::event("update: the download failed", &[orbiters_core::diagnostics::Fact::version("version", &version)]); // i18n: not shown (a diagnostics event)
                    let message = tr!("Version {version} could not be downloaded: {error}", version = version, error = e);
                    self.update(|s| s.update.state = UpdateState::Failed { message });
                }
                return;
            }
        }
        // Noted already (it was started once): kept as it is.
        if noted.is_none() {
            // Ready only once noted: the restart reads the note, and without it would call the setup damaged.
            if let Err(e) = write_ready(&ready) {
                if !self.quitting.load(Ordering::Relaxed) {
                    let message = tr!("Version {version} could not be downloaded: {error}", version = version, error = e);
                    self.update(|s| s.update.state = UpdateState::Failed { message });
                }
                return;
            }
        }
        tidy(Some(&version));
        orbiters_core::diagnostics::event("update: downloaded and ready", &[orbiters_core::diagnostics::Fact::version("version", &version)]); // i18n: not shown (a diagnostics event)
        self.update(|s| s.update.state = UpdateState::Ready { version: version.clone(), notes: release.notes.clone(), older });
        self.notify(NoticeKind::Info, tr!("Orbiters - N4N0 {version} is ready: restart it to update (Settings, About).", version = version));
    }

    /// Restarts into the downloaded update: at once when nothing would be cut short (or `now`), otherwise once the
    /// running work ends.
    fn restart_to_update(self: &Shared, now: bool) {
        let UpdateState::Ready { version, .. } = self.view().update.state.clone() else {
            self.notify(NoticeKind::Warning, tr("No update is ready yet."));
            return;
        };
        if !now {
            if let Some(work) = self.busy_with() {
                let first = self.update_if(|s| !std::mem::replace(&mut s.update.restart_when_idle, true));
                if first {
                    self.notify(NoticeKind::Info, tr!("Orbiters - N4N0 restarts to update once {work} ends.", work = tr(work)));
                }
                return;
            }
        }
        self.update_if(|s| std::mem::replace(&mut s.update.restart_when_idle, false));
        let setup = orbiters_update::setup_file(&version);
        let Some(ready) = read_ready().filter(|r| r.version == version && verified(&setup, r)) else {
            // Gone or damaged since: it downloads again.
            tidy(None);
            orbiters_core::diagnostics::event("update: the download was damaged, downloading again", &[orbiters_core::diagnostics::Fact::version("version", &version)]); // i18n: not shown (a diagnostics event)
            let message = tr!("The downloaded update ({version}) was damaged: it downloads again.", version = version);
            self.update(|s| s.update.state = UpdateState::Failed { message });
            self.update_action(UpdateAction::Check);
            return;
        };
        // Asked for by the person: it goes even when the mark could not be written.
        let _ = write_ready(&Ready { started: true, ..ready });
        let u = self.updates.locked();
        match (&u.restarter, &u.install) {
            (Some(restart), Some(dir)) => {
                orbiters_core::diagnostics::event("update: restarting to install", &[orbiters_core::diagnostics::Fact::version("version", &version)]); // i18n: not shown (a diagnostics event)
                restart(&setup, dir)
            }
            _ => self.notify(NoticeKind::Error, tr("This window cannot restart Orbiters - N4N0 to update.")),
        }
    }
}

#[cfg(test)]
mod tests {
    /// Every way the app reaches an update (the one ready at start, the updates loop, a person's Check, Restart and Install
    /// Stable) stops first in a sandboxed service: none of them may read the person's updates folder or start a setup.
    #[test]
    fn a_sandboxed_service_never_updates() {
        let source = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/controller/update.rs")).unwrap();
        for (entry, guard) in [
            ("pub fn pending_setup() -> Option<(PathBuf, PathBuf)> {", "if sandboxed() {"),
            ("pub(super) fn start_updates(self: &Shared) {", "|| sandboxed() {"),
            ("pub fn update_action(self: &Shared, action: UpdateAction) {", "if sandboxed() {"),
        ] {
            let at = source.find(entry).unwrap_or_else(|| panic!("{entry} is gone: guard what replaced it"));
            let first = source[at + entry.len()..].lines().map(str::trim).find(|l| !l.is_empty()).unwrap();
            assert!(first.contains(guard), "{entry} must stop first in a sandboxed service, not: {first}");
        }
    }

    use super::*;
    use crate::state::{CaptureState, Snapshot};

    #[test]
    fn a_restart_waits_for_work_it_would_cut_short() {
        let mut s = Snapshot::new(orbiters_core::settings::Settings::default());
        assert_eq!(s.busy_with(), None);
        s.reconstruct_queue.push(PathBuf::from("session"));
        assert_eq!(s.busy_with(), Some("the reconstruction"), "one waiting counts");
        s.reconstruct_queue.clear();
        s.capture.state = CaptureState::Stopping;
        assert_eq!(s.busy_with(), Some("the recording"), "still being saved");
        s.capture.state = CaptureState::Idle;
        s.n4n0.voice.downloading = Some(0.3);
        assert_eq!(s.busy_with(), Some("the speech models' download"));
    }

    /// Verifier (CORE-C6): a note of the same version whose size differs is not the note of this download.
    #[test]
    fn a_stale_note_of_the_same_version_is_not_reused() {
        let ready = Ready { version: "0.3.6-dev.20".into(), sha256: "ab".repeat(32), size: 1000, notes: String::new(), started: false, older: false };
        assert_eq!(same_note(Some(Ready { started: true, ..ready.clone() }), &ready).map(|r| r.started), Some(true), "the same: kept, started too");
        assert!(same_note(Some(Ready { size: 999, ..ready.clone() }), &ready).is_none(), "another size: written again");
        assert!(same_note(Some(Ready { sha256: "cd".repeat(32), ..ready.clone() }), &ready).is_none());
        assert!(same_note(None, &ready).is_none());
    }

    #[test]
    fn a_ready_note_reads_back_and_is_checked_against_its_file() {
        let dir = std::env::temp_dir().join(format!("orbiters-desktop-ready-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let setup = dir.join("OrbitersSetup-9.9.9.exe");
        std::fs::write(&setup, b"setup").unwrap();
        let ready = Ready { version: "9.9.9".into(), sha256: orbiters_update::sha256_file(&setup).unwrap(), size: 5, notes: String::new(), started: false, older: false };
        assert!(verified(&setup, &ready));
        assert!(!verified(&setup, &Ready { size: 6, ..ready.clone() }), "another size");
        assert!(!verified(&setup, &Ready { sha256: "0".repeat(64), ..ready.clone() }), "another file");
        let json = serde_json::to_string(&ready).unwrap();
        assert_eq!(serde_json::from_str::<Ready>(&json).unwrap(), ready);
        let old: Ready = serde_json::from_str(r#"{"version":"1.0.0","sha256":"ab","size":1}"#).unwrap();
        assert!(!old.started, "a note without the field was never started");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
