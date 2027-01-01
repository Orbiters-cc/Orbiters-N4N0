//! Background VRChat/SteamVR/Spout/storage/log watcher loop, session listing, and publish-rate logging.

use super::*;

/// A raw capture written by Mixer's capture simulator.
#[derive(Clone, Debug)]
pub struct RawCaptureSummary {
    pub dir: PathBuf,
    pub name: String,
    pub frames: u32,
    pub width: u32,
    pub height: u32,
    pub depth_every: u32,
    pub has_ground_truth: bool,
    pub created_utc: String,
}


/// How often the service publishes its state, for `logs/publishes.log`: a real session's answer to what the
/// architecture review could only estimate (DRT-1). Counts only, one line a minute at most.
#[derive(Default)]
pub(crate) struct PublishRate {
    /// Publishes in all when last looked.
    seen: u64,
    /// In the minute under way: how many, the most in one second, and the seconds so far.
    minute: u64,
    most: u64,
    seconds: u32,
}

impl PublishRate {
    /// Another second went by (`seconds` of them, at rest), the controller having published `publishes` times in all, to
    /// `readers` interfaces. Returns the minute's line once sixty have, when anything was published in them.
    pub(crate) fn second(&mut self, seconds: u32, publishes: u64, readers: usize) -> Option<String> {
        let now = publishes.saturating_sub(self.seen);
        self.seen = publishes;
        self.minute += now;
        self.most = self.most.max(now);
        self.seconds += seconds;
        if self.seconds < 60 {
            return None;
        }
        let line = (self.minute > 0).then(|| format!("{} publishes in a minute, at most {} in one second, to {readers} readers", self.minute, self.most)); // i18n: not shown (a log's line)
        (self.minute, self.most, self.seconds) = (0, 0, 0);
        line
    }
}

/// A line in `%LOCALAPPDATA%/Orbiters/logs/publishes.log`, kept under 1 MB (the last one renamed .old). Tests write none.
pub(super) fn publish_log(line: &str) {
    #[cfg(not(test))]
    {
        use std::io::Write;
        let dir = orbiters_core::paths::logs_dir();
        let path = dir.join("publishes.log");
        if std::fs::metadata(&path).is_ok_and(|m| m.len() > 1 << 20) {
            let _ = std::fs::rename(&path, dir.join("publishes.old.log"));
        }
        if let Ok(mut f) = std::fs::create_dir_all(&dir).and_then(|_| std::fs::OpenOptions::new().create(true).append(true).open(&path)) {
            let _ = writeln!(f, "{} {line}", orbiters_core::now_utc_iso());
        }
    }
    #[cfg(test)]
    let _ = line;
}


/// Sessions of the library, newest first (walks the folders: call off the interface thread).
pub fn list_sessions(root: &Path) -> Vec<SessionSummary> {
    bundle::list_sessions(root)
}

/// Camera positions of a session (Unity world, x y z), thinned to at most 2000 points.
pub fn session_trail(dir: &Path) -> anyhow::Result<Vec<[f32; 3]>> {
    use orbiters_contracts::frame_record::record_flags;
    let records = bundle::read_records(dir)?;
    let points: Vec<[f32; 3]> = records
        .iter()
        .filter(|r| r.has(record_flags::STRIP_OK) && !r.has(record_flags::GATED))
        .map(|r| [r.camera_to_world[3], r.camera_to_world[7], r.camera_to_world[11]])
        .collect();
    let step = points.len().div_ceil(2000).max(1);
    Ok(points.into_iter().step_by(step).collect())
}

/// The world a raw capture being imported shows, when its `capture.json` names one by id (contracts'
/// Docs/raw-capture.md): its session is then one of that world.
pub(super) fn raw_capture_world(source: &SourceSpec) -> Option<orbiters_contracts::manifest::WorldInfo> {
    let SourceSpec::RawSequence { path, .. } = source else { return None };
    let text = std::fs::read_to_string(path.join(orbiters_contracts::raw_capture::RAW_FILE)).ok()?;
    let meta: orbiters_contracts::raw_capture::RawCapture = serde_json::from_str(&text).ok()?;
    meta.world.filter(|w| w.id.as_deref().is_some_and(|id| id.starts_with("wrld_")))
}

/// Raw captures in the raw captures folder, newest first.
pub fn list_raw_captures(root: &Path) -> Vec<RawCaptureSummary> {
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(root) {
        for e in entries.flatten() {
            let dir = e.path();
            let Ok(text) = std::fs::read_to_string(dir.join(orbiters_contracts::raw_capture::RAW_FILE)) else { continue };
            let Ok(meta) = serde_json::from_str::<orbiters_contracts::raw_capture::RawCapture>(&text) else { continue };
            out.push(RawCaptureSummary {
                name: dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                dir,
                frames: meta.frame_count,
                width: meta.width,
                height: meta.height,
                depth_every: meta.depth_every,
                has_ground_truth: meta.has_ground_truth,
                created_utc: meta.created_utc,
            });
        }
    }
    out.sort_by(|a, b| b.created_utc.cmp(&a.created_utc));
    out
}

/// To the recycle bin or the Trash, never deleted for good where there is none ([`video_rec::recycle`]).
pub(super) fn move_to_bin(dir: &Path) -> anyhow::Result<()> {
    video_rec::recycle(dir)
}

/// Opens a folder in the platform's file manager.
pub fn open_path(dir: &Path) -> anyhow::Result<()> {
    #[cfg(target_os = "linux")]
    {
        crate::linux::open::path(dir)
    }
    #[cfg(not(target_os = "linux"))]
    {
        #[cfg(windows)]
        let mut cmd = std::process::Command::new("explorer");
        #[cfg(target_os = "macos")]
        let mut cmd = std::process::Command::new("open");
        cmd.arg(dir).spawn()?;
        Ok(())
    }
}

pub(super) fn inside(root: &Path, dir: &Path) -> bool {
    match (root.canonicalize(), dir.canonicalize()) {
        (Ok(r), Ok(d)) => d.starts_with(&r) && d != r,
        _ => false,
    }
}

/// A world change while recording starts a new session (or names the new world to the one recording) once VRChat
/// finished joining: its "Joining or Creating Room" follows the join, which one line a world's script writes into the
/// log does not make. At most one every [`SPLIT_EVERY`], whatever the log says: a world hop sooner waits for it.
#[derive(Default)]
pub(super) struct WorldSplit {
    /// A join read, its room not yet.
    joining: Option<Instant>,
    /// A join completed while recording: the session splits once it may.
    due: bool,
    last: Option<Instant>,
}

/// Splits come at least this far apart.
pub(super) const SPLIT_EVERY: Duration = Duration::from_secs(15);
/// A join whose room has not come after this is forgotten.
const JOIN_LIMIT: Duration = Duration::from_secs(60);

impl WorldSplit {
    /// What the log said; `live`: as it happened (not read back from before Orbiters followed the log).
    pub(super) fn read(&mut self, events: &[LogEvent], live: bool, now: Instant) {
        if live {
            for e in events {
                match e {
                    LogEvent::Joining { .. } => self.joining = Some(now),
                    LogEvent::JoinedRoom { .. } if self.joining.take().is_some() => self.due = true,
                    _ => {}
                }
            }
        }
        if self.joining.is_some_and(|t| now.duration_since(t) > JOIN_LIMIT) {
            self.joining = None;
        }
    }

    /// A join is under way.
    pub(super) fn waits(&self) -> bool {
        self.joining.is_some() || self.due
    }

    /// Whether the session splits now (`recording`: one records, paused or not). A split due while nothing records is
    /// forgotten.
    pub(super) fn take(&mut self, recording: bool, now: Instant) -> bool {
        if !recording {
            self.due = false;
            return false;
        }
        if !self.due || self.last.is_some_and(|t| now.duration_since(t) < SPLIT_EVERY) {
            return false;
        }
        self.due = false;
        self.last = Some(now);
        true
    }
}

pub(super) fn refresh_storage(ctl: &Shared) {
    let dir = ctl.with_settings(|s| s.sessions_dir.clone());
    // Sizes are measured again only for the sessions that changed (`bundle::session_size`).
    let sessions = bundle::list_sessions(&dir);
    // The session being written counts through its own stats (the Stats handler adds them, `Stopped` its final
    // size): its folder is left out here, or it would count twice and stop recordings early.
    let current = {
        let s = ctl.snapshot.locked();
        (s.capture.state != CaptureState::Idle).then(|| s.capture.session_dir.clone()).flatten()
    };
    let sessions: Vec<_> = sessions.into_iter().filter(|s| current.as_ref() != Some(&s.dir)).collect();
    let used: u64 = sessions.iter().map(|s| s.size_bytes).sum();
    // What keeping only their 3D views would free.
    let trimmable: Vec<u64> = sessions.iter().filter(|s| s.reconstruction.is_some() && s.capture_bytes > 0).map(|s| s.capture_bytes).collect();
    let free = free_space(&dir);
    ctl.update(|s| {
        s.storage.sessions_dir = dir.clone();
        s.storage.used_bytes = used;
        s.storage.free_bytes = free;
        s.storage.limit_gb = s.settings.storage_limit_gb;
        s.storage.sessions = sessions.len();
        s.storage.capture_bytes = trimmable.iter().sum();
        s.storage.capture_sessions = trimmable.len();
    });
}

/// Free bytes on the disk that holds `dir`: one question to the system for that folder, not a list of every volume
/// (LIGHT-DESKTOP-9); sysinfo's list where that cannot answer (the folder does not exist yet, a Mac).
fn free_space(dir: &Path) -> Option<u64> {
    if cfg!(not(target_os = "macos")) {
        if let Some(available) = orbiters_core::disk::free_space(dir) {
            return Some(available);
        }
    }
    let disks = sysinfo::Disks::new_with_refreshed_list();
    disks
        .list()
        .iter()
        .filter(|d| dir.starts_with(d.mount_point()) || dir.to_string_lossy().to_lowercase().starts_with(&d.mount_point().to_string_lossy().to_lowercase()))
        .max_by_key(|d| d.mount_point().as_os_str().len())
        .map(|d| d.available_space())
}

/// Only the free space, for the 30 s turns when no session changed ([`StorageSweep`]).
pub(super) fn refresh_free_space(ctl: &Shared) {
    let dir = ctl.with_settings(|s| s.sessions_dir.clone());
    let free = free_space(&dir);
    ctl.update_if(|s| {
        let changed = s.storage.free_bytes != free;
        s.storage.free_bytes = free;
        changed
    });
}

/// When the watchers' 30 s turn walks the whole library again (every manifest, report and picture file read and parsed:
/// ~13 file calls a session) rather than only asking for the free space: the app changed a session (`bump_library`),
/// the folder or the library's own folder changed (a session added or removed by hand), a recording runs (the storage
/// limit), or ten minutes passed (LIGHT-DESKTOP-9).
#[derive(Default)]
pub(super) struct StorageSweep {
    last: Option<(u64, PathBuf, u64, Instant)>,
}

/// What every session folder's size and summary depend on, in one number: the library's own time and, for each session,
/// the five times the size cache keys on (orbiters_core::bundle `stamp`: its manifest, its folder, its reconstruction
/// report, its keyframes and depth folders). One `metadata` each, no file opened or parsed: a turn with an unchanged
/// fingerprint has nothing a full walk would find, also for a session changed by hand (verify-controller).
pub(super) fn library_fingerprint(dir: &Path) -> u64 {
    use orbiters_core::contracts::manifest::{DEPTH_DIR, KEYFRAMES_DIR, MANIFEST_FILE};
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    let time = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    time(dir).hash(&mut hash);
    let mut sessions: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    sessions.sort();
    for session in &sessions {
        session.hash(&mut hash);
        let report = orbiters_core::reconstruction::result_dir(session).join(orbiters_core::reconstruction::REPORT_FILE);
        for part in [session.join(MANIFEST_FILE), session.clone(), report, session.join(KEYFRAMES_DIR), session.join(DEPTH_DIR)] {
            time(&part).hash(&mut hash);
        }
    }
    hash.finish()
}

impl StorageSweep {
    const AT_MOST: Duration = Duration::from_secs(600);

    pub(super) fn due(&mut self, library: u64, dir: &Path, modified: u64, recording: bool, now: Instant) -> bool {
        let due = recording
            || self.last.as_ref().is_none_or(|(v, d, m, at)| *v != library || d != dir || *m != modified || now.duration_since(*at) >= Self::AT_MOST);
        if due {
            self.last = Some((library, dir.to_path_buf(), modified, now));
        }
        due
    }
}

/// Decides whether VRChat's log `local_avatar_id` (`Loading Avatar Data:avtr_...` or `local:...`) should trigger N4N0's avatar
/// fallback: fires when N4N0 has no avatar yet or when the log transitions to a new avatar ID after startup, and
/// never clobbers a live OSC or local SDK Build & Test avatar (`local:*`) with an older log entry.
pub(super) fn log_avatar_fallback<'a>(
    running: bool,
    caught_up: bool,
    log_avatar_id: Option<&'a str>,
    last_log_avatar: &mut Option<String>,
    current_n4n0_avatar: Option<&str>,
) -> Option<&'a str> {
    if !running {
        *last_log_avatar = None;
        return None;
    }
    if !caught_up {
        return None;
    }
    let avatar_id = log_avatar_id?;
    let first_seen = last_log_avatar.is_none();
    let log_changed = last_log_avatar.as_deref() != Some(avatar_id);
    if log_changed {
        *last_log_avatar = Some(avatar_id.to_string());
    }
    if current_n4n0_avatar == Some(avatar_id) {
        return None;
    }
    if current_n4n0_avatar.is_none() || (log_changed && !first_seen) {
        Some(avatar_id)
    } else {
        None
    }
}

/// How long after VRChat closed its log is still followed as while it ran.
const SETTLED_AFTER_VRCHAT: Duration = Duration::from_secs(30);

pub(super) fn spawn_watchers(ctl: Shared) {
    std::thread::Builder::new()
        .name("watchers".into())
        .spawn(move || {
            // The marked VRChats' logs are theirs: the app follows its target's log only (`crate::roster`).
            let mut log = vrchats::TargetLog::new(None, ctl.sides.clone());
            // Every VRChat running, and which the app follows (controller/vrchats.rs).
            let mut roster = vrchats::Roster::seeing(ctl.launcher_machine_now().vrchats_seen().unwrap_or_default());
            #[cfg(target_os = "macos")]
            let (mut own_game, library) = (mac_game::OwnGame::default(), orbiters_core::paths::others_folders_in_roots().is_none().then(|| orbiters_core::obelisk::library(&orbiters_core::obelisk::home())));
            let mut split = WorldSplit::default();
            // The worlds visited, kept from VRChat's logs before VRChat deletes them (the Visited worlds page).
            let history_file = visited::history_file();
            let mut history = visited::History::load(&history_file);
            let mut history_changed = false;
            // VRChat closed: how far its log was read is saved at the next beat, not minutes later.
            let mut history_flush = false;
            // The videos the worlds played, the same way (the Videos page).
            let mut videos = videos::Videos::load();
            let mut records = orbiters_records::library::Watcher::default();
            let mut tick = 0u64;
            let mut away = improve_ctl::Away::default();
            let mut storage_sweep = StorageSweep::default();
            let mut rate = PublishRate::default();
            let mut running = false;
            // Since when VRChat runs, and when VRChat was last asked to find the OSC service.
            let mut vrchat_since: Option<Instant> = None;
            let mut osc_asked: Option<Instant> = None;
            // Since when a VRChat runs on this computer (its OSC can only be heard from one here): the camera tools' OSC warning (batch 1227 D).
            let mut local_since: Option<Instant> = None;
            // The VRChats on this computer (their pids), and what tells whether their OSC is off (batch 1227 round 5).
            let mut local_vrchats: Vec<u32> = Vec::new();
            let mut osc_off = OscOffWatch::default();
            // Whether another program held VRChat's OSC port at the last read of its tree.
            let mut osc_port_taken: Option<u16> = None;
            // The warning's last state, logged when it changes (batch 1227 round 6: the live timings).
            let mut osc_said = VrchatOsc::NotOff;
            // When VRChat was last seen running (its log's last lines come after it).
            let mut vrchat_gone: Option<Instant> = None;
            #[cfg(target_os = "macos")]
            let rest = ctl.rest("watchers", |s| (s.capture.state, s.launcher.desktop_game.is_some(), s.lan.link));
            #[cfg(not(target_os = "macos"))]
            let rest = ctl.rest("watchers", |s| s.capture.state);
            let mut storage_looked: Option<Instant> = None;
            let mut disk_told = crate::disk_full::Told::default();
            // Last VRChat log `local_avatar_id` observed by the fallback check (reset when VRChat closes).
            let mut last_log_avatar: Option<String> = None;
            let mut step = 1;
            let private = orbiters_core::paths::roots().is_some();
            // What Windows blocks of the app's programs, as said last (`children::blocked_revision`).
            let mut blocked_seen = 0u64;
            while !ctl.quitting.load(Ordering::Relaxed) {
                ctl.blocked_follow(&mut blocked_seen);
                ctl.say_voices_beside();
                // VRChat process, every 3 s (first, so the world below knows whether VRChat runs), and as SteamVR begins.
                if ctl.steamvr_begun() || tick.is_multiple_of(3) {
                    // One Windows inventory (`perf::scan_fresh`) gives names, birth times, and counters, shared with
                    // launcher, perf sampler, and N4N0 footprint (LF-12).
                    // Linux's /proc inventory counts Wine processes without their similarly named threads.
                    #[cfg(windows)]
                    let system = if cfg!(test) { std::sync::Arc::new(Vec::new()) } else { crate::perf::scan_fresh() };
                    #[cfg(target_os = "linux")]
                    let system = if cfg!(test) { Vec::new() } else { orbiters_core::processes::all() };
                    #[cfg(any(windows, target_os = "linux"))]
                    let steamvr_pid = system.iter().find(|p| p.name.eq_ignore_ascii_case("vrserver.exe") || p.name.eq_ignore_ascii_case("vrserver")).map(|p| p.pid);
                    #[cfg(windows)]
                    let started = vrchats::vrchat_births_raw(&system);
                    #[cfg(target_os = "linux")]
                    let started = vrchats::vrchat_births(&system);
                    // Home follows its own engine's records on a Mac.
                    #[cfg(not(any(windows, target_os = "linux")))]
                    let (steamvr_pid, started) = (None::<u32>, Vec::<(u32, orbiters_booster::vrchat::BornNs)>::new());
                    // A game that starts during a private harness run belongs to the person.
                    // Still measure the inventory, while keeping its results out of the harness.
                    let (steamvr_pid, started) = if private { (None, Vec::new()) } else { (steamvr_pid, started) };
                    #[cfg(windows)]
                    let streamer = !private && system.iter().any(|p| p.name.eq_ignore_ascii_case("VirtualDesktop.Streamer.exe"));
                    #[cfg(not(windows))]
                    let streamer = false;
                    #[cfg(windows)]
                    if !cfg!(test) && tick.is_multiple_of(15) {
                        ctl.find_video_cacher(!private && system.iter().any(|p| p.name.eq_ignore_ascii_case("VRCVideoCacher.exe")));
                    }
                    let vrchats: Vec<u32> = started.iter().map(|(p, _)| *p).collect();
                    if orbiters_core::osc::VRCHAT_RUNS_HERE {
                        let dir = orbiters_core::paths::vrchat_log_dir();
                        let runs = roster.scan(&started, dir.as_deref(), |query| {
                            orbiters_core::osc::vrchat_camera_values(query, Duration::from_millis(300)).into_iter().find_map(|(p, v)| match v {
                                OscValue::Int(mode) if p == CAMERA_MODE => Some(mode != 0),
                                _ => None,
                            })
                        });
                        ctl.sides.set_roster(runs);
                        ctl.end_lapsed_loan();
                        ctl.follow_target();
                        ctl.publish_runs();
                    }
                    let pid = ctl.sides.app_pid(&vrchats);
                    // The developer VR sandbox's SteamVR (an emulated headset) is not the person's VR: no
                    // overlay, sound devices or start choice for it (steamvr_start::sandbox_runs).
                    let steamvr_pid = steamvr_pid.filter(|_| !crate::steamvr_start::sandbox_runs() || crate::steamvr_start::sandbox_test_app());
                    let steamvr = steamvr_pid.is_some();
                    // A Mac has no SteamVR: the headset is in use while N4N0's overlay belongs in it.
                    #[cfg(target_os = "macos")]
                    let steamvr = steamvr || ctl.view().launcher.vr.wants_overlay(&ctl.view().launcher.game, true);
                    let was = running;
                    // A VRChat on the network counts as running, for N4N0 and the interface; `remote` says it costs
                    // this computer nothing.
                    #[cfg(target_os = "macos")]
                    let own = ctl.own_osc_game();
                    #[cfg(not(target_os = "macos"))]
                    let own = ctl.own_game();
                    let remote = pid.is_none() && !own && ctl.lan.alive();
                    running = pid.is_some() || own || remote;
                    vrchat_since = if running { vrchat_since.or(Some(Instant::now())) } else { None };
                    #[cfg(target_os = "macos")]
                    let local = own;
                    #[cfg(not(target_os = "macos"))]
                    let local = pid.is_some();
                    local_since = if local { local_since.or(Some(Instant::now())) } else { None };
                    local_vrchats = vrchats.clone();
                    let mut started = None;
                    ctl.update_if(|s| {
                        let c = s.virtual_desktop_active != streamer
                            || s.vrchat.running != running
                            || s.vrchat.remote != remote
                            || s.vrchat.pid != pid
                            || s.steamvr.running != steamvr
                            || s.steamvr.pid != steamvr_pid;
                        // VRChat started (or restarted) while a session records its sound: the worker follows it.
                        let recording = matches!(s.capture.state, CaptureState::Recording | CaptureState::Paused);
                        if pid.is_some() && s.vrchat.pid != pid && recording && s.settings.performance.record_game_audio {
                            started = pid;
                        }
                        // What the last VRChat said of the avatar's moving goes with it (the walk boost then follows the
                        // stick alone until the new one says it).
                        if s.vrchat.pid != pid {
                            s.vrchat.motion = None;
                        }
                        s.virtual_desktop_active = streamer;
                        s.vrchat.running = running;
                        s.vrchat.remote = remote;
                        s.vrchat.pid = pid;
                        s.steamvr.running = steamvr;
                        s.steamvr.pid = steamvr_pid;
                        // The flight recorder keeps VRChat's camera and tracking messages while SteamVR runs (batch 1207).
                        crate::flight::set_in_vr(steamvr);
                        if !steamvr {
                            orbiters_core::diagnostics::vr_models::over();
                        }
                        c
                    });
                    if let Some(pid) = started {
                        let _ = ctl.send_if_running(&WorkerCommand::GameAudio { pid });
                    }
                    if was != running && !remote {
                        orbiters_core::diagnostics::event(if running { "VRChat: started" } else { "VRChat: closed" }, &[]); // i18n: not shown (a diagnostics event)
                        ctl.vrchat_changed(running);
                        if !running {
                            ctl.camera_translate_ends(false);
                            history_flush = true;
                            videos.flush();
                        }
                    }
                    // A point of the recording of what N4N0 costs: at this look, which happens anyway.
                    ctl.record_unwatched();
                    // A minute into a break from the headset, what waited for VRChat to close starts.
                    // And what the person left for the end of VR, once it is over.
                    if (running && ctl.headset_on_break()) || ctl.after_vr_due() {
                        ctl.next_reconstruction();
                    }
                    ctl.follow_preparing();
                    // Microphones come and go (headsets): ask the worker only while it is running or an interface/game needs them.
                    if !private && tick.is_multiple_of(15) && tick > 0 {
                        if ctl.worker_alive() || running || ctl.shown() {
                            ctl.send_in_background(Some(&WorkerCommand::ListSources));
                        }
                        ctl.retire_idle_worker();
                    }
                }

                if running {
                    vrchat_gone = Some(Instant::now());
                }
                let looked_at = ctl.shown() || running || ctl.view().capture.state != CaptureState::Idle || ctl.stopping_since.locked().is_some();

                // VRChat log: world changes (and new segments when recording). The last log keeps the last world
                // after VRChat closes; only a running VRChat is in a world. Until the log is read to its end, the world
                // it names may be one left long ago: it is neither shown nor given to a session.
                #[cfg(not(target_os = "macos"))]
                let events = log.poll();
                // One poll supplies the world, both histories, avatar state and the capture split.
                // With no personal game, skip the engine folder entirely. A harness has its own log.
                #[cfg(target_os = "macos")]
                let (events, log): (_, &orbiters_core::vrchat_log::LogWatcher) = if let Some(library) = &library {
                    let events = own_game.turn(&ctl, library, tick);
                    (events, own_game.log.as_ref().unwrap_or(&log))
                } else {
                    (log.poll(), &log)
                };
                ctl.world_anchor_log(&events);
                if let Some((name, from, to)) = log.last_read() {
                    history_changed |= history.follow(name, from, to, &events);
                }
                let viewed = std::mem::take(&mut *ctl.viewed.locked());
                for viewing in viewed {
                    videos.viewed(viewing);
                }
                #[cfg(target_os = "macos")]
                if tick.is_multiple_of(10) {
                    if let Some(files) = &own_game.logs {
                        let following = log.last_read().map(|(name, _, to)| (name, to));
                        history_changed |= history.read_log_files(&files.paths, following);
                        videos.scan(files, following);
                    }
                }
                if tick.is_multiple_of(10) {
                    let view = ctl.view();
                    let active = view.settings.devices.sync && view.devices.state == crate::devices::State::Member;
                    if let Some(account) = super::social::account_of(&view).filter(|_| active) {
                        // The two old JSON libraries are computer-wide. Only attribute them to a single profile.
                        if let Some(delta) = records.poll(account, !view.launcher.several_profiles) {
                            if videos.merge_devices(&mut history, &delta) {
                                history_changed = true;
                                history_flush = true;
                            }
                            if delta.has_activity() && ctl.social_edit(account, |log| delta.merge_activity(log)).is_err() {
                                records = Default::default();
                            }
                        }
                    } else {
                        records = Default::default();
                    }
                }
                videos.step(log.last_read(), &events, tick.is_multiple_of(10));
                #[cfg(not(target_os = "macos"))]
                let log_found = log.state.log_file.is_some() || orbiters_core::paths::vrchat_log_dir().is_some();
                #[cfg(target_os = "macos")]
                let log_found = log.state.log_file.is_some();
                #[cfg(target_os = "macos")]
                let clear = library.is_some() && own_game.log.is_none();
                #[cfg(not(target_os = "macos"))]
                let clear = false;
                let world = (clear || log.caught_up()).then(|| {
                    let world = log.state.clone();
                    if running {
                        world
                    } else {
                        WorldState { log_file: world.log_file, ..Default::default() }
                    }
                });
                ctl.update_if(|s| {
                    let changed = world.as_ref().is_some_and(|w| s.vrchat.world != *w) || s.vrchat.log_found != log_found;
                    if let Some(world) = world {
                        s.vrchat.world.set(world);
                    }
                    s.vrchat.log_found = log_found;
                    changed
                });
                #[cfg(target_os = "macos")]
                if clear {
                    split = WorldSplit::default();
                    last_log_avatar = None;
                }
                split.read(&events, log.live(), Instant::now());
                // A world joined: the avatar's default state goes back once it loaded there.
                ctl.n4n0.states_log(&events, log.live());
                // If VRChat's log reports a newly loaded local avatar (`Loading Avatar Data:avtr_...`) and N4N0 hasn't
                // seen it yet (for example, VRChat started before Orbiters or an OSC `/avatar/change` packet was
                // missed), trigger avatar detection without clobbering a live OSC or local SDK test avatar (`local:*`).
                let current_n4n0_avatar = ctl.view().n4n0.avatar_id.clone();
                if let Some(avatar_id) = log_avatar_fallback(
                    running,
                    log.caught_up(),
                    log.state.local_avatar_id.as_deref(),
                    &mut last_log_avatar,
                    current_n4n0_avatar.as_deref(),
                ) {
                    public_avatars::remember_worn(avatar_id);
                    ctl.wears_in_game(avatar_id);
                    ctl.on_avatar_changed();
                    ctl.n4n0.on_avatar_in_log(avatar_id.to_string());
                }
                let (state, split_session) = {
                    let s = ctl.snapshot.locked();
                    (s.capture.state, s.settings.split_on_world_change)
                };
                let paused = state == CaptureState::Paused;
                if split.take(state == CaptureState::Recording || paused, Instant::now()) {
                    let number = ctl.recording_number();
                    if !ctl.recording_may_go_on(number) {
                        // The add-on's picture does not follow its game out of its own private instance.
                        let _ = ctl.stop_capture(StopOf::Recording(number));
                    } else if split_session {
                        let source = ctl.last_source.locked().clone();
                        if let Some(source) = source {
                            let from_osc = ctl.snapshot.locked().capture.from_osc;
                            match ctl.start_segment(source, false, from_osc, ctl.stop_generation.load(Ordering::Acquire), true) {
                                Ok(()) => {
                                    // A paused recording stays paused in the new world: its Pause follows the Start.
                                    if paused {
                                        let _ = ctl.pause_capture(true);
                                    }
                                    let told = if paused { tr("New world: a new session, paused like the last one.") } else { tr("New world: started a new session.") };
                                    ctl.notify(NoticeKind::Info, told);
                                }
                                Err(e) => ctl.notify(NoticeKind::Error, tr!("New world: the new session did not start: {error}", error = e)),
                            }
                        }
                    } else {
                        ctl.send_in_background(Some(&WorkerCommand::SetWorld { world: ctl.current_world() }));
                    }
                }
                ctl.check_stopping();
                ctl.check_pausing();
                away.follow(&ctl);

                // Spout senders, every 2 s while something could use or show one: on a Mac, those of the VRChat Home started, through
                // its engine.
                #[cfg(target_os = "macos")]
                ctl.follow_camera_host();
                #[cfg(any(windows, target_os = "macos"))]
                if tick.is_multiple_of(2) && looked_at {
                    let sources: Vec<_> = orbiters_spout::list_senders()
                        .into_iter()
                        .filter_map(|n| orbiters_spout::sender_info(&n))
                        .map(|i| orbiters_core::protocol::SpoutSourceInfo {
                            name: i.name,
                            width: i.width,
                            height: i.height,
                            format: i.format,
                            description: i.description,
                        })
                        .collect();
                    ctl.update_if(|s| s.sources.set(sources));
                }

                // OSC: the last values of a quiet second reach the worker, and the status follows VRChat.
                {
                    let mut osc = ctl.osc_values.locked();
                    if osc.forwarding {
                        ctl.flush_osc(&mut osc);
                    }
                    let values = osc.latest.len();
                    drop(osc);
                    if tick.is_multiple_of(3) { ctl.keep_osc(); ctl.osc_routes_look(); ctl.flows_devices_look(); }
                    let (query, received, advertising, target) = ctl.osc.locked().as_ref().map_or((None, None, false, None), |o| {
                        (o.vrchat_query(), o.last_received_ns(), o.advertising(), o.vrchat_target())
                    });
                    let found = query.is_some();
                    let quiet = received.map_or(u64::MAX, |t| orbiters_core::clock::now_ns().saturating_sub(t));
                    let receiving = quiet < OSC_QUIET.as_nanos() as u64;
                    let heard_lately = quiet < OSC_HEARD_LATELY.as_nanos() as u64;
                    // VRChat's OSC off: nothing heard and its tree listing no value (its OSCQuery service answers either way).
                    let now = Instant::now();
                    let running_for = local_since.map(|t| t.elapsed());
                    let quiet_for = Duration::from_nanos(quiet);
                    let tree = query.filter(|_| osc_off.wants_look(running_for, found, quiet_for, now)).map(|addr| {
                        TreeLook::of(&orbiters_core::osc::vrchat_values(addr, Duration::from_millis(400)))
                    });
                    // Who holds VRChat's OSC input port, looked at with its tree while that lists no value.
                    if let Some(tree) = tree {
                        osc_port_taken = target.filter(|_| tree != TreeLook::Values).and_then(|t| {
                            let owner = crate::roster::udp_owners().get(&t.port()).copied();
                            port_held_by_another(owner, &local_vrchats).then_some(t.port())
                        });
                    }
                    let verdict = osc_off.step(OscFacts { running_for, found, quiet: quiet_for, tree, port_taken: osc_port_taken }, now);
                    let silent = verdict != VrchatOsc::NotOff;
                    // Turned on again with nothing heard: found anew, at once (batch 1227 round 7).
                    if osc_off.came_back() {
                        log_info!("VRChat OSC: on again in VRChat with nothing heard for {} s: the OSC service starts again so VRChat finds it", quiet_for.as_secs().min(99_999)); // i18n: not shown (the log)
                        ctl.osc_found_anew();
                        osc_asked = Some(Instant::now());
                    }
                    if verdict != osc_said {
                        osc_said = verdict;
                        let quiet_s = quiet_for.as_secs().min(99_999);
                        match verdict {
                            VrchatOsc::NotOff => log_info!("VRChat OSC: the camera tools' warning clears (nothing heard for {} s)", quiet_s), // i18n: not shown (the log)
                            VrchatOsc::Off => log_info!("VRChat OSC: the camera tools' warning shows: OSC off in VRChat (nothing heard for {} s, its tree lists no value)", quiet_s), // i18n: not shown (the log)
                            VrchatOsc::PortTaken(port) => log_info!("VRChat OSC: the camera tools' warning shows: another program holds port {} (nothing heard for {} s)", port, quiet_s), // i18n: not shown (the log)
                        }
                    }
                    let port_said = match verdict { VrchatOsc::PortTaken(port) => Some(port), _ => None };
                    let mut before = (found, receiving);
                    ctl.update_if(|s| {
                        before = (s.osc.vrchat_found, s.osc.receiving);
                        let changed = s.osc.advertising != advertising || s.osc.values != values || s.osc.vrchat_found != found || s.osc.receiving != receiving || s.osc.heard_lately != heard_lately || s.osc.vrchat_silent != silent || s.osc.vrchat_port_taken != port_said;
                        s.osc.vrchat_silent = silent;
                        s.osc.vrchat_port_taken = port_said;
                        s.osc.advertising = advertising;
                        s.osc.values = values;
                        s.osc.vrchat_found = found;
                        s.osc.receiving = receiving;
                        s.osc.heard_lately = heard_lately;
                        changed
                    });
                    // What a member notices of OSC: VRChat found or lost, its values arriving or not while it runs.
                    if before.0 != found {
                        orbiters_core::diagnostics::event(if found { "VRChat OSC: VRChat's OSCQuery service found" } else { "VRChat OSC: VRChat's OSCQuery service lost" }, &[]); // i18n: not shown (a diagnostics event)
                    }
                    if before.1 != receiving && (receiving || running) {
                        orbiters_core::diagnostics::event(if receiving { "VRChat OSC: avatar parameters arriving" } else { "VRChat OSC: nothing received for a while although VRChat runs" }, &[]); // i18n: not shown (a diagnostics event)
                    }
                    // VRChat sends avatar parameters only to the OSC services it found, and it finds one only from an
                    // answer it hears (the OSC service makes one when it starts and whenever a VRChat starts). Quiet a
                    // while with VRChat running: maybe it missed both, ask again (a VRChat that knows us ignores it).
                    if running && !receiving && vrchat_since.is_some_and(|t| t.elapsed() > OSC_QUIET) && osc_asked.is_none_or(|t| t.elapsed() > OSC_QUIET) {
                        osc_asked = Some(Instant::now());
                        ctl.osc_rediscover();
                    }
                }

                // Visited worlds, every 10 s: the older logs read here, the newest as the follower reads it.
                if tick.is_multiple_of(10) {
                    #[cfg(not(target_os = "macos"))]
                    let can_save = orbiters_core::paths::vrchat_log_dir().is_some_and(|dir| {
                        let following = log.last_read().map(|(name, _, to)| (name, to));
                        history_changed |= history.read_logs_following(&dir, following);
                        true
                    });
                    #[cfg(target_os = "macos")]
                    let can_save = true;
                    if can_save || history_flush {
                        // At once when a visit is new, every few minutes for how far the logs were read; a save that
                        // failed stays to do and is tried again.
                        let flush = std::mem::take(&mut history_flush);
                        if history_changed && (flush || history.save_due(true)) {
                            match history.checkpoint(&history_file) {
                                Ok(()) => history_changed = false,
                                Err(e) => log_warn!("visited worlds: {e}", e = e),
                            }
                        }
                    }
                }

                // Storage, every 30 s while it is shown or a recording fills it: the whole library when something may have changed, else
                // the free space.
                if storage_looked.is_none_or(|at| looked_at && at.elapsed() >= Duration::from_secs(29)) {
                    storage_looked = Some(Instant::now());
                    let dir = ctl.with_settings(|s| s.sessions_dir.clone());
                    let modified = library_fingerprint(&dir);
                    if storage_sweep.due(ctl.library_version(), &dir, modified, ctl.is_capturing(), Instant::now()) {
                        refresh_storage(&ctl);
                    } else {
                        refresh_free_space(&ctl);
                    }
                }
                // A disk without room for what the app keeps: said once, with its name.
                let told = disk_told.turn(|| {
                    use orbiters_core::paths;
                    vec![paths::config_dir(), paths::local_data_root(), paths::cache_dir(), orbiters_update::updates_dir(), ctl.with_settings(|s| s.sessions_dir.clone())]
                });
                if let Some(words) = told {
                    ctl.notify(NoticeKind::Warning, words);
                }
                // How often the state was published, once a minute (this loop turns once a second, and a little more).
                let readers = ctl.subscribers.locked().iter().filter(|m| m.shows_notices()).count();
                if let Some(line) = rate.second(step as u32, ctl.publishes(), readers) {
                    publish_log(&line);
                }
                // Nobody looks, no game and no recording: what is left is whether one of them starts (the next process look).
                // On macOS there is no process scan (Home's engine and LAN wake this loop directly), so rest in 30 s steps.
                let resting = !looked_at && !running && !split.waits() && vrchat_gone.is_none_or(|at| at.elapsed() > SETTLED_AFTER_VRCHAT);
                let rest_step = crate::perf::recorder::LOOK_AT_REST_S;
                step = if resting { rest_step - tick % rest_step } else { 1 };
                tick += step;
                rest.wait(Some(Duration::from_secs(step)));
            }
        })
        .expect("watchers thread");
}

