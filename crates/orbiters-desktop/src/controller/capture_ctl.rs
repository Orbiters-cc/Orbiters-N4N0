//! Capture worker process lifecycle (lazy spawn & idle retirement), segment recording, camera stream leasing, and kit state.

use super::*;

/// Which recording a stop is for ([`Controller::stop_capture`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StopOf {
    /// The person's own Stop: what records now, and a start waiting.
    Person,
    /// The recording of this number only ([`Controller::recording_number`] when it started).
    Recording(u64),
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum CapturePurpose { CameraOverlay, Short, Avatar }


pub(super) const TOGGLE_NONE: u8 = 0;
pub(super) const TOGGLE_OFF: u8 = 1;
pub(super) const TOGGLE_ON: u8 = 2;

/// A capture worker that has not finished saving a session this long after Stop is stuck: it is restarted.
pub(super) const STOP_LIMIT: Duration = Duration::from_secs(120);


#[derive(Clone, Copy, Debug)]
pub(super) struct AvatarToggles {
    pub(super) depth: bool,
}

/// After an avatar (re)load, the record toggle's reset to off is the reload's, not the person's.
pub(super) const AVATAR_RELOAD_GRACE: Duration = Duration::from_secs(5);
/// A new avatar's parameters exist this long after `/avatar/change`: the kit is switched on again then.
pub(super) const KIT_SETTLE: Duration = Duration::from_millis(1500);
/// VRChat sent nothing for this long: it may not know the OSC service (`OscStatus::receiving` goes off, and VRChat is

#[derive(Clone, Copy, Debug)]
pub(super) struct CameraState {
    pub(super) mode: i32,
    pub(super) streaming: bool,
    pub(super) route: u64,
    pub(super) pid: Option<u32>,
    pub(super) choice_epoch: u64,
    pub(super) started: u64,
    pub(super) video: bool,
}

/// Owner slots in `Controller::camera_stream_owners`.
pub(super) const STREAM_OWNER_CAPTURE: usize = 0;
pub(super) const STREAM_OWNER_QR: usize = 1;
pub(super) const STREAM_OWNER_VIDEO: usize = 3;
pub(super) const STREAM_OWNER_LINKS: usize = 4;

/// Outcome of acquiring VRChat's Stream Camera through the shared owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CameraStreamLease {
    /// True if the camera is open and this owner now holds a stream slot.
    pub acquired: bool,
    /// True if Orbiters had to switch VRChat's camera mode or Spout Stream on (as opposed to it already streaming).
    pub switched: bool,
}


impl Controller {
    pub(super) fn ensure_worker(self: &Shared) -> anyhow::Result<()> {
        // A late OSC echo or a queued start while the app quits starts no worker.
        anyhow::ensure!(!self.quitting.load(Ordering::Relaxed), "{}", tr("Orbiters - N4N0 is quitting."));
        let mut guard = self.worker.locked();
        if let Some(w) = guard.as_mut() {
            if w.alive() {
                return Ok(());
            }
        }
        // This worker process: its events and its end count only while the recording under way is its own, or while no
        // other worker started since (verify-controller: a dead worker's late end reset a new worker's recording).
        let incarnation = self.worker_incarnation.fetch_add(1, Ordering::AcqRel) + 1;
        // Installed from now (under `worker`): its first events (Ready) may come before the spawn returns.
        self.worker_installed.store(incarnation, Ordering::Release);
        let on_event = {
            let ctl = self.clone();
            move |e| {
                if ctl.worker_counts(incarnation) {
                    ctl.on_worker_event(e)
                }
            }
        };
        let on_log = {
            let ctl = self.clone();
            move |line: String| {
                let mut log = ctl.worker_log.locked();
                log.push_back(line);
                while log.len() > 400 {
                    log.pop_front();
                }
            }
        };
        let on_exit = {
            let ctl = self.clone();
            move || ctl.on_worker_exit(incarnation)
        };
        let handle = WorkerHandle::spawn(on_event, on_log, on_exit).inspect_err(|e| {
            // Windows' refusal in the app's words (Windows' own are of its language, and say nothing of what goes without it).
            let blocked = worker_retry::cause_of(e) == worker_retry::BLOCKED;
            let said = if blocked { crate::state::BlockedPart::Capture.notice() } else { e.to_string() };
            self.update(|s| s.worker.error = Some(said));
        })?;
        // A Mac's is told first whose frames it reads.
        #[cfg(target_os = "macos")]
        let handle = {
            let mut handle = handle;
            handle.send(&self.worker_host()).or_log("what a worker was asked did not reach it");
            handle
        };
        *guard = Some(handle);
        *self.worker_last_used.locked() = Instant::now();
        self.worker_retry.locked().started();
        Ok(())
    }

    /// Whether a capture worker process is currently alive.
    pub(super) fn worker_alive(&self) -> bool {
        self.worker.locked().as_mut().is_some_and(WorkerHandle::alive)
    }

    /// Retires an idle capture worker when nothing is capturing, VRChat is closed, no interface is open,
    /// and it has not been used for [`WORKER_IDLE_RETIRE`]. Keeps idle RAM and thread count minimal.
    pub(super) fn retire_idle_worker(&self) {
        const WORKER_IDLE_RETIRE: Duration = Duration::from_secs(60);
        if self.is_capturing() || self.shown() || self.snapshot.locked().vrchat.running {
            *self.worker_last_used.locked() = Instant::now();
            return;
        }
        if self.worker_last_used.locked().elapsed() < WORKER_IDLE_RETIRE {
            return;
        }
        let handle = {
            let mut guard = self.worker.locked();
            if guard.is_none() {
                return;
            }
            guard.take()
        };
        if let Some(handle) = handle {
            self.update_if(|s| {
                let was = s.worker.ready;
                s.worker.ready = false;
                was
            });
            std::thread::Builder::new().name("worker-retire".into()).spawn(move || drop(handle)).or_log("a thread could not be started"); // i18n: not shown (thread name)
        }
    }

    /// What the app asks the worker on its own, not for a person's request (its start, the microphones every 15 ticks,
    /// the world): a worker that could not start is tried again only after [`worker_retry::WorkerRetry`]'s wait, and each
    /// cause is said once per run. Production (batch 1214, reports 478-486): a copy of the app without its worker program
    /// tried and warned at every tick that asked, 138 reports from one account, each "an error of words alone".
    pub(super) fn send_in_background(self: &Shared, cmd: Option<&WorkerCommand>) {
        #[cfg(test)]
        if let (Some(cmd), Some(commands)) = (cmd, self.test_commands.lock().unwrap().as_mut()) { commands.push(cmd.clone()); return; }
        if self.quitting.load(Ordering::Relaxed) {
            return;
        }
        let running = self.worker.locked().as_mut().is_some_and(WorkerHandle::alive);
        if !running {
            let program_there = crate::worker::sibling_exe("orbiters-capture").is_file();
            if !self.worker_retry.locked().may_try(Instant::now(), program_there) {
                return;
            }
            if let Err(e) = self.ensure_worker() {
                // The programs are refused a moment before the controller itself quits.
                if self.quitting.load(Ordering::Relaxed) || crate::children::quitting() {
                    return;
                }
                let (say, wait) = self.worker_retry.locked().failed(Instant::now(), worker_retry::cause_of(&e));
                if say && worker_retry::is_a_report(&worker_retry::cause_of(&e), orbiters_core::diagnostics::installed()) {
                    log_warn!("capture worker: could not start ({e:#}), tried again in {wait:?}", e = e, wait = wait);
                } else if say {
                    log_info!("capture worker: not beside this copy of the app, which is not an installation; tried again in {wait:?}", wait = wait); // i18n: not shown (the log)
                }
                return;
            }
        }
        if let Some(cmd) = cmd {
            match self.send_if_running(cmd) {
                Err(e) if self.worker_alive() && !self.quitting.load(Ordering::Relaxed) && !crate::children::quitting() => {
                    Err::<(), _>(e).or_log("what a worker was asked did not reach it")
                }
                // Gone meanwhile (its own end is told where it is seen), or going with the app.
                _ => {}
            }
        }
    }

    /// Whether what worker `incarnation` says still counts: it is the newest worker, or the recording under way was
    /// started on it.
    pub(super) fn worker_counts(&self, incarnation: u64) -> bool {
        self.worker_installed.load(Ordering::Acquire) == incarnation || self.worker_runs_recording(incarnation)
    }

    /// Whether the recording under way now was started on worker `incarnation`.
    pub(super) fn worker_runs_recording(&self, incarnation: u64) -> bool {
        self.recording_worker.load(Ordering::Acquire) == incarnation && self.recording_worker_number.load(Ordering::Acquire) == self.capture_serial.load(Ordering::Acquire)
    }

    /// Worker `incarnation` ended. Its recording, if one was under way, ended with it; a worker replaced since (a stuck
    /// one restarted) whose end is heard late leaves the newer worker's recording alone.
    pub(super) fn on_worker_exit(self: &Shared, incarnation: u64) {
        // Its recording is the one under way only if it was started on this worker, for this number: a recording
        // being started on a replacement (already numbered, its Start not sent yet) is not its to end (verify2).
        if self.worker_runs_recording(incarnation) {
            self.put_vrchat_back();
        }
        let mut ended = false;
        self.update(|s| {
            // Judged again here, in the update that acts on it: a replacement installed meanwhile wins.
            let mine = self.worker_runs_recording(incarnation);
            if self.worker_installed.load(Ordering::Acquire) == incarnation {
                s.worker.ready = false;
            }
            if mine && s.capture.state != CaptureState::Idle {
                // What the recording was for ends with it, before Idle shows (CTL-11 a).
                self.burst.locked().recording = false;
                self.scan.locked().recording = false;
                s.capture.state = CaptureState::Idle;
                s.capture.from_osc = false;
                s.capture.error = Some(tr("The capture worker stopped unexpectedly.").into());
                ended = true;
            }
        });
        if ended {
            self.capture_ended();
        }
    }

    pub(super) fn send(self: &Shared, cmd: &WorkerCommand) -> anyhow::Result<()> {
        #[cfg(test)]
        if let Some(commands) = self.test_commands.lock().unwrap().as_mut() { commands.push(cmd.clone()); return Ok(()); }
        self.ensure_worker()?;
        self.send_if_running(cmd)
    }

    /// Sends to the worker that runs, never starting one: OSC values reach it from the OSC receiving thread, under
    /// the values' lock, which must not wait for a process to start. Gone meanwhile (the app quits): an error.
    pub(super) fn send_if_running(&self, cmd: &WorkerCommand) -> anyhow::Result<()> {
        let mut guard = self.worker.locked();
        let res = guard.as_mut().ok_or_else(|| anyhow::anyhow!("{}", tr("the capture worker is not running")))?.send(cmd);
        if res.is_ok() {
            *self.worker_last_used.locked() = Instant::now();
        }
        res
    }

    /// A 3D picture or a scan records a session of its own: none may run, nor still be being saved.
    pub(super) fn ensure_capture_idle(&self) -> anyhow::Result<()> {
        match self.snapshot.locked().capture.state {
            CaptureState::Idle => Ok(()),
            CaptureState::Stopping => anyhow::bail!("{}", tr("The last recording is still being saved: try again in a moment.")),
            _ => anyhow::bail!("{}", tr("A recording is under way: stop it first.")),
        }
    }

    /// A capture ended, or never started: a start asked for while the last session was being saved runs now, else
    /// a reconstruction that waited for the GPU.
    pub(super) fn capture_ended(self: &Shared) {
        *self.stopping_since.locked() = None;
        let pending = self.pending_start.locked().take();
        match pending {
            Some((source, importing, from_osc, generation)) => {
                // Starting reads VRChat's current values over HTTP: not on the thread that told us.
                let ctl = self.clone();
                orbiters_core::threads::start("capture-ended", move || {
                    if let Err(e) = ctl.resume_pending((source, importing, from_osc, generation)) {
                        ctl.notify(NoticeKind::Error, e.to_string());
                    }
                });
            }
            None => self.next_reconstruction(),
        }
    }

    pub(super) fn resume_pending(self: &Shared, pending: (SourceSpec, bool, bool, u64)) -> anyhow::Result<()> {
        let (source, importing, from_osc, generation) = pending;
        self.start_with_generation(source, importing, from_osc, generation)
    }

    /// A worker that has not finished saving a session long after it was asked to is stuck: it is restarted (its
    /// session stays as its last checkpoint left it). Called by the watchers every second.
    pub(super) fn check_stopping(self: &Shared) {
        let stuck = self.snapshot.locked().capture.state == CaptureState::Stopping
            && self.stopping_since.locked().is_some_and(|t| t.elapsed() > STOP_LIMIT);
        if stuck {
            *self.stopping_since.locked() = None;
            self.notify(NoticeKind::Error, tr("The capture worker did not finish saving the session: it was restarted. The session keeps what was saved."));
            // Dropping the handle ends the process; its end resets the state (`ensure_worker`'s exit).
            let worker = self.worker.locked().take();
            drop(worker);
        }
    }

    pub(super) fn on_worker_event(self: &Shared, e: WorkerEvent) {
        match e {
            WorkerEvent::Ready { version } => {
                self.update(|s| {
                    s.worker.ready = true;
                    s.worker.error = (version != orbiters_core::app_version()).then(|| tr!("worker version {version} differs from the app", version = version));
                });
                // The microphones for the settings.
                let ctl = self.clone();
                orbiters_core::threads::start("microphones", move || {
                    // Asked by the app itself: a worker gone meanwhile is asked when the next one is ready, and none is started as
                    // the app quits (59724).
                    ctl.send_in_background(Some(&WorkerCommand::ListSources));
                });
            }
            // Spout senders are watched here (`spawn_watchers`); the worker knows the microphones.
            WorkerEvent::Sources { mics, .. } => {
                self.update_if(|s| s.mics.set(mics));
            }
            WorkerEvent::Started { session_dir, source, segment } => {
                // Worker events run off the UI thread. Save before publishing the new recording.
                let mut content = orbiters_core::explicit::Content::parameters(
                    self.osc_values.locked().latest.keys().filter(|n| n.starts_with(PARAMETERS_PREFIX)).map(String::as_str),
                );
                let world = self.snapshot.locked().vrchat.world.clone();
                content.merge(&orbiters_core::explicit::local_avatar_labels(&world));
                let avatar = match self.osc_values.locked().latest.first(AVATAR_CHANGE) {
                    Some(OscValue::Text(id)) => Some(id),
                    _ => None,
                }
                .or_else(|| self.snapshot.locked().n4n0.avatar_id.clone());
                content.merge(&orbiters_core::explicit::manifest_content(avatar.as_deref()));
                if let Err(e) = content.save(&session_dir) {
                    self.notify(NoticeKind::Error, tr!("Could not save capture content flags: {error}", error = e));
                }
                // Whose it is, before anything can ask: the very start it answers, its own folder.
                self.recording_began(segment, &session_dir);
                self.update(|s| {
                    // Stopping: a stop came before the worker started, and its Stop follows the Start.
                    if !matches!(s.capture.state, CaptureState::Importing | CaptureState::Stopping) {
                        s.capture.state = CaptureState::Recording;
                    }
                    s.capture.session_dir = Some(session_dir);
                    s.capture.source = Some(source);
                    s.capture.error = None;
                    s.capture.trail.clear();
                    self.trail.locked().clear();
                    s.capture.coverage = None;
                });
            }
            // Published with the next stats (four times a second).
            WorkerEvent::Coverage(map) => self.snapshot.locked().capture.coverage = Some(map),
            WorkerEvent::Hips { position, rotation } => self.rig_hips(position, rotation),
            WorkerEvent::Stats(stats) => {
                let missing_s = stats.strip_missing_s;
                let over_limit = {
                    let mut s = self.snapshot.locked();
                    if let Some(p) = stats.position {
                        // The snapshot's path only when the whole one grew: a camera standing still copies nothing.
                        let mut trail = self.trail.locked();
                        if trail.push(p) {
                            s.capture.trail = trail.shown();
                        }
                    }
                    if s.capture.state == CaptureState::Recording && stats.paused {
                        s.capture.state = CaptureState::Paused;
                    } else if s.capture.state == CaptureState::Paused && !stats.paused {
                        s.capture.state = CaptureState::Recording;
                    }
                    let limit = s.settings.storage_limit_gb;
                    let over = limit > 0.0 && (s.storage.used_bytes + stats.bytes) as f64 > limit * 1e9 && s.capture.state == CaptureState::Recording;
                    s.capture.stats = Some(stats);
                    over
                };
                self.check_strip(missing_s);
                // Stats arrive four times a second; that is also the interface's refresh rate while recording.
                self.publish();
                if over_limit {
                    self.notify(NoticeKind::Warning, tr("Storage limit reached: recording stopped. Raise the limit in Settings or free space."));
                    let _ = self.stop_capture(StopOf::Recording(self.recording_number()));
                }
            }
            WorkerEvent::Stopped { session_dir, manifest, reason } => {
                // A new Start came (a world split), or the worker started over by itself at a new frame size
                // ("resized": a session holds one size): the recording goes on in the next session.
                let resized = reason == "resized";
                let restarting = reason == "restarted" || resized;
                // The session the worker says it saved, not whatever the snapshot names by now (verify2).
                let session = Some(session_dir).filter(|d| !d.as_os_str().is_empty()).or_else(|| self.snapshot.locked().capture.session_dir.clone());
                if !restarting {
                    self.put_vrchat_back();
                }
                // Whether this recording was a scan, taken BEFORE Idle is published: a scan started after Idle sets
                // the flag for its own recording, which this save must neither take nor clear (CTL-11 a, C-2).
                let was_scan = if restarting {
                    self.scan.locked().recording
                } else {
                    std::mem::take(&mut self.scan.locked().recording)
                };
                // The same for a 3D picture (its flag, what it is of, who it left out), and the reason it has no
                // keyframe, all before Idle: after it, the next picture's own are there (verify-controller).
                let ended = self.capture_serial.load(Ordering::Acquire);
                let picture = if restarting { None } else { self.take_picture_ended() };
                let nothing = !restarting && manifest.stats.frames > 0 && manifest.stats.keyframes == 0;
                let why = nothing.then(|| self.no_strip_reason());
                self.update(|s| {
                    if !restarting {
                        s.capture.state = CaptureState::Idle;
                        s.capture.from_osc = false;
                        s.capture.saved = manifest.stats.keyframes > 0;
                        // With Idle, not after it: the end of a flight is said from this very state.
                        if why.is_some() && self.no_recording_since(ended) {
                            s.capture.no_strip = why;
                        }
                    }
                    // Left out of the folder sizes while it was written (`refresh_storage`): it counts from now.
                    s.storage.used_bytes += manifest.stats.bytes;
                    s.storage.sessions += 1;
                });
                self.bump_library();
                // Frames, but not one with a pose: no capture, whatever a green "saved" would say, and nothing to reconstruct.
                if let Some(why) = why {
                    self.notify(
                        NoticeKind::Error,
                        tr!("No 3D capture: {frames} frames came, none with the capture strip, so there are no keyframes. {reason}", frames = manifest.stats.frames, reason = why.message()),
                    );
                }
                if !restarting {
                    let stats = &manifest.stats;
                    use orbiters_core::diagnostics::Fact;
                    let what = if picture.is_some() { "3D picture" } else if was_scan { "scan" } else { "capture" }; // i18n: not shown (a diagnostics event)
                    let ended = if nothing { "recording saved without keyframes (no capture strip)" } else { "recording saved" }; // i18n: not shown (a diagnostics event)
                    let facts = [
                        Fact::word("kind", what),
                        Fact::count("frames", stats.frames),
                        Fact::count("keyframes", stats.keyframes),
                        Fact::count("depth frames", stats.depth_frames), // i18n: not shown (a diagnostics event)
                        Fact::seconds("length", stats.duration_s),
                    ];
                    orbiters_core::diagnostics::event(ended, &facts);
                }
                self.push_notice(Notice::SessionSaved {
                    reason: if nothing { "restarted".into() } else { reason },
                    frames: manifest.stats.frames,
                    keyframes: manifest.stats.keyframes,
                    depth_frames: manifest.stats.depth_frames,
                });
                if resized {
                    // A 3D picture's or a scan's part at the old size is reconstructed on its own (a reconstruction
                    // takes one frame size); the part after it when the recording ends.
                    let part = self.burst.locked().recording || was_scan;
                    if let Some(dir) = session.clone().filter(|_| part) {
                        if let Err(e) = self.make_fastest(dir, false) {
                            self.notify(NoticeKind::Warning, tr!("A part of the recording, at another resolution, is not reconstructed: {error}", error = e));
                        }
                    }
                }
                if !restarting {
                    // A recording made in VR by hand: the same row under the camera as a 3D picture's, which is where its 3D is asked for
                    // (batch 1235). Nothing is made of it until then.
                    let by_hand = picture.is_none() && !was_scan && !nothing && manifest.stats.keyframes > 0;
                    if let Some(dir) = session.as_ref().filter(|_| by_hand && self.in_vr() && self.view().vrchat.runs_here()) {
                        self.explorer_offer(dir);
                    }
                    self.world_import_saved(session.clone());
                    self.burst_saved(session.clone(), picture.filter(|_| !nothing));
                    self.scan_saved(session.filter(|_| was_scan && !nothing));
                    self.capture_ended();
                }
            }
            WorkerEvent::StartFailed { message } => {
                orbiters_core::diagnostics::event("capture: the recording could not start", &[]); // i18n: not shown (a diagnostics event)
                // Nothing records: VRChat's camera and the kit were switched on for nothing. A stop that came
                // meanwhile finds nothing to stop either.
                self.put_vrchat_back();
                self.update(|s| {
                    s.capture.error = Some(message.clone());
                    if matches!(s.capture.state, CaptureState::Starting | CaptureState::Importing | CaptureState::Stopping) {
                        s.capture.state = CaptureState::Idle;
                        s.capture.from_osc = false;
                    }
                });
                self.capture_ended();
                self.notify(NoticeKind::Error, message);
            }
            WorkerEvent::Error { message } => {
                // While recording, the same error can come for every frame (a full disk): told once until it changes.
                let repeated = self.snapshot.locked().capture.error.as_deref() == Some(message.as_str());
                self.update(|s| {
                    s.capture.error = Some(message.clone());
                    if s.capture.state == CaptureState::Starting {
                        s.capture.state = CaptureState::Idle;
                    }
                });
                if !repeated {
                    self.notify(NoticeKind::Error, message);
                }
            }
            WorkerEvent::Log { .. } => {}
        }
    }

    /// The world VRChat is in: a Mac's own game's, where one runs, which is said for captures alone.
    pub(super) fn world_of_captures(&self) -> orbiters_core::vrchat_log::WorldState {
        #[cfg(target_os = "macos")]
        if self.own_game() {
            return self.mac_world();
        }
        (*self.snapshot.locked().vrchat.world).clone()
    }

    pub(super) fn current_world(&self) -> Option<WorldInfo> {
        let w = self.world_of_captures();
        (w.in_world && (w.world_id.is_some() || w.world_name.is_some())).then(|| WorldInfo {
            id: w.world_id,
            name: w.world_name,
            author_name: None,
            instance: w.instance,
        })
    }

    /// A start that is a picture's or a scan's own: it fails when anything records or is being saved (it would adopt
    /// that recording), `claim` runs under the start gate the moment it is accepted (the flag that says what it is
    /// for), and the number of the recording it started is handed back (verify-controller, C-2, CTL2-7).
    /// `unclaim` undoes `claim` when the start fails after it was accepted, under the same gate: a request refused
    /// before it claimed anything clears nothing (another capture's flag, while it is saved, is that capture's:
    /// verify2-controller).
    pub(super) fn start_capture_owned(self: &Shared, purpose: CapturePurpose, claim: impl FnOnce(), unclaim: impl FnOnce()) -> anyhow::Result<u64> {
        let (name, dolly) = self.with_settings(|s| (s.spout_sender.clone(), s.dolly_streams));
        let (name, extra) = if dolly {
            (if name.is_empty() { dolly::MAIN_SENDER.to_string() } else { name }, dolly::EXTRA_SENDERS.map(String::from).to_vec())
        } else {
            (name, Vec::new())
        };
        let _ = purpose;
        let generation = self.stop_generation.load(Ordering::Acquire);
        let started = self.start_segment_claimed(SourceSpec::Spout { name, extra }, false, false, generation, false, Some((claim, unclaim)))?;
        started.ok_or_else(|| anyhow::anyhow!("{}", tr("A recording is under way: stop it first.")))
    }

    pub(super) fn start_with(self: &Shared, source: SourceSpec, importing: bool, from_osc: bool) -> anyhow::Result<()> {
        let stop_generation = self.stop_generation.load(Ordering::Acquire);
        self.start_with_generation(source, importing, from_osc, stop_generation)
    }

    pub(super) fn start_with_generation(self: &Shared, source: SourceSpec, importing: bool, from_osc: bool, stop_generation: u64) -> anyhow::Result<()> {
        self.start_segment(source, importing, from_osc, stop_generation, false)
    }

    pub(super) fn start_segment(self: &Shared, source: SourceSpec, importing: bool, from_osc: bool, stop_generation: u64, rollover: bool) -> anyhow::Result<()> {
        self.start_segment_claimed(source, importing, from_osc, stop_generation, rollover, None::<(fn(), fn())>).map(|_| ())
    }

    /// [`Controller::start_segment`]; with `claim` (a picture's or a scan's own start), refused while anything records
    /// or is being saved, `claim` run under the gate once accepted. `Some(number)`: the recording this call started (or,
    /// for a world split, the one it goes on with); `None`: nothing started (one records already, or a stop came).
    pub(super) fn start_segment_claimed(
        self: &Shared,
        source: SourceSpec,
        importing: bool,
        from_osc: bool,
        stop_generation: u64,
        rollover: bool,
        claim: Option<(impl FnOnce(), impl FnOnce())>,
    ) -> anyhow::Result<Option<u64>> {
        let _start = self.capture_start_gate.locked();
        let exclusive = claim.is_some();
        anyhow::ensure!(self.stop_generation.load(Ordering::Acquire) == stop_generation, "{}", tr("Finish the current capture first."));
        if rollover { anyhow::ensure!(matches!(self.view().capture.state,CaptureState::Recording|CaptureState::Paused), "{}", tr("Finish the current capture first.")); }
        if !rollover && matches!(self.view().capture.state, CaptureState::Starting | CaptureState::Recording | CaptureState::Paused) {
            anyhow::ensure!(!exclusive, "{}", tr("A recording is under way: stop it first."));
            return Ok(None);
        }
        if exclusive {
            self.ensure_capture_idle()?;
        }
        // The add-on's start: only while what it was accepted on still stands. Anybody else's: the camera is the person's.
        if !rollover && !importing {
            match camera_loan::addon_start() {
                Some(start) => drop((start.leave)(camera_loan::StartStep::Asked)?),
                None => self.person_takes_camera(),
            }
        }
        anyhow::ensure!(!self.quitting.load(Ordering::Relaxed), "{}", tr("Orbiters - N4N0 is quitting."));
        let settings = self.settings();
        let spout = matches!(source, SourceSpec::Spout { .. });
        if spout && !importing {
            self.require_live_camera()?;
        }
        anyhow::ensure!(self.stop_generation.load(Ordering::Acquire) == stop_generation, "{}", tr("Finish the current capture first."));
        if self.snapshot.locked().capture.state == CaptureState::Stopping {
            anyhow::ensure!(!rollover, "{}", tr("Finish the current capture first."));
            // The last session is still being saved: this one starts once it is (`capture_ended`), and gets its number
            // then (a start refused or queued takes none: it would end what the last flight still owes).
            *self.pending_start.locked() = Some((source, importing, from_osc, stop_generation));
            return Ok(None);
        }
        // Accepted: what it is for, then its number, under the gate (nothing else starts in between).
        // Undone (still under the gate: dropped before it) if the start does not go through.
        struct Undo<F: FnOnce()>(Option<F>);
        impl<F: FnOnce()> Drop for Undo<F> {
            fn drop(&mut self) {
                if let Some(undo) = self.0.take() {
                    undo();
                }
            }
        }
        let mut undo = claim.map(|(claim, unclaim)| {
            claim();
            Undo(Some(unclaim))
        });
        let number = if rollover {
            self.capture_serial.load(Ordering::Acquire)
        } else {
            self.capture_serial.fetch_add(1, Ordering::AcqRel) + 1
        };
        // Accepted for the add-on: written down as its own here, before the worker is told anything, or not started.
        if let Some(start) = camera_loan::addon_start().filter(|_| !rollover) {
            if let Err(refused) = (start.leave)(camera_loan::StartStep::Accepted(number)) {
                // Refused, it takes no number (under the gate: no other start took one since).
                self.capture_serial.store(number - 1, Ordering::Release);
                return Err(refused);
            }
            self.addon_recording.store(number, Ordering::Release);
        }
        let segment = self.capture_segment.fetch_add(1, Ordering::AcqRel) + 1;
        // The add-on's recording goes on in another folder only while it may.
        if rollover && !self.segment_may_start(number, segment) {
            let _ = self.stop_capture_now();
            anyhow::bail!("{}", tr("Finish the current capture first."));
        }
        let cmd = StartCapture {
            segment,
            source: source.clone(),
            sessions_dir: settings.sessions_dir.clone(),
            mode: settings.capture_mode,
            quality: settings.storage_quality,
            keyframes: settings.keyframes.clone(),
            world: if importing { raw_capture_world(&source) } else { self.current_world() },
            consent: ConsentInfo::default(),
            folder_name: None,
            performance: if importing { PerformanceSpec::default() } else { self.performance_spec(&settings) },
        };
        self.update(|s| {
            s.capture.state = if importing { CaptureState::Importing } else { CaptureState::Starting };
            s.capture.live = spout && !importing;
            s.capture.error = None;
            s.capture.saved = false;
            s.capture.stats = None;
            s.capture.trail.clear();
            self.trail.locked().clear();
            s.capture.coverage = None;
            s.capture.from_osc = from_osc;
            s.capture.photo_3d = self.burst.locked().recording;
            s.capture.picture = self.burst.locked().picture_mode();
            s.capture.people = None;
            s.capture.left_out = Default::default();
            s.capture.no_strip = None;
        });
        if !importing {
            self.capture_takes_the_gpu();
        }
        *self.last_source.locked() = (!importing).then_some(source);
        let record_parameters = !importing && settings.osc.enabled && settings.osc.record_parameters;
        // VRChat only sends values when they change: its OSCQuery tree has the current ones.
        let fetch_started = clock::now_ns();
        // A 3D picture always needs VRChat's camera streaming over Spout; a recording, as the setting says.
        let drive_camera = {
            let mut owners = self.camera_stream_owners.locked();
            let drive = !importing && settings.osc.enabled && spout && (settings.osc.drive_camera || self.burst.locked().recording || owners[1..].iter().any(|on| *on));
            // Reserve before querying: another owner finishing cannot restore the producer midway through this read.
            if drive { owners[STREAM_OWNER_CAPTURE] = true; }
            drive
        };
        // N4N0's capture kit draws only while its record toggle is on (the app sets it, or N4N0 › Record in the Action
        // Menu did), with depth frames while its depth toggle is (only the app sets it); the camera rig follows the camera.
        let drive_avatar = !importing && settings.osc.enabled && spout;
        let vrchat = if record_parameters || drive_camera || drive_avatar { self.vrchat_values() } else { Vec::new() };
        // What is changed of a camera and an avatar from here is that one's, and goes back there.
        if !rollover {
            *self.recording_camera.locked() = Some(self.camera_owner());
        }
        let setup = camera_loan::addon_start().filter(|_| !rollover).is_none_or(|start| (start.leave)(camera_loan::StartStep::Setup(number)).is_ok());
        let (drive_camera, drive_avatar) = (drive_camera && setup, drive_avatar && setup);
        if drive_camera && self.view().camera_open_said == Some(true) {
            self.open_stream_camera(&vrchat);
        }
        if drive_avatar && self.view().camera_open_said == Some(true) {
            self.switch_kit_on(&vrchat);
            self.start_rig();
            // After the kit's toggle: the avatar's layer only hides while the kit records.
            let world = self.burst.locked().picture_mode() == Some(orbiters_core::settings::PictureMode::World);
            self.start_hide_self(&vrchat, drive_camera, world);
        }
        #[cfg(test)]
        {
            let hook = self.test_before_worker.lock().unwrap().clone();
            if let Some(hook) = hook {
                hook();
            }
        }
        // The add-on's: for as long as that took, too.
        let refused = !setup || !self.segment_may_start(number, segment);
        if refused && rollover {
            // Nothing is recorded where it went; what was is kept, and ends here.
            let _ = self.stop_capture_now();
            anyhow::bail!("{}", tr("Finish the current capture first."));
        }
        let sent = {
            let mut osc = self.osc_values.locked();
            // A stop came while VRChat's values were read: nothing starts. Checked under the lock `stop_capture`
            // takes to send its Stop, so a stop that comes later reaches the worker after this Start.
            if self.snapshot.locked().capture.state == CaptureState::Stopping
                || self.stop_generation.load(Ordering::Acquire) != stop_generation
                || (spout && self.view().camera_open_said != Some(true))
                || refused {
                None
            } else {
                // The previous session (a world change restarts it) gets its last values first.
                self.flush_osc(&mut osc);
                osc.forwarding = false;
                let sent = self.send(&WorkerCommand::Start(Box::new(cmd)));
                // The worker this recording runs on, once its Start went: the one installed (`send` started one if
                // none ran), with the recording's number. A Start that failed leaves the last one's (verify2).
                if sent.is_ok() {
                    self.recording_worker_number.store(number, Ordering::Release);
                    self.recording_worker.store(self.worker_installed.load(Ordering::Acquire), Ordering::Release);
                }
                if sent.is_ok() && record_parameters {
                    let samples = initial_samples(vrchat, &osc.latest, fetch_started);
                    osc.forwarding = true;
                    osc.pending.clear();
                    if !samples.is_empty() {
                        self.send(&WorkerCommand::Osc { samples }).or_log("what a worker was asked did not reach it");
                    }
                }
                Some(sent)
            }
        };
        let Some(sent) = sent else {
            self.put_vrchat_back();
            self.update(|s| {
                s.capture.state = CaptureState::Idle;
                s.capture.from_osc = false;
            });
            self.capture_ended();
            return Ok(None);
        };
        if let Err(e) = sent {
            self.put_vrchat_back();
            self.update(|s| {
                s.capture.state = CaptureState::Idle;
                s.capture.from_osc = false;
                s.capture.error = Some(e.to_string());
            });
            self.capture_ended();
            return Err(e);
        }
        if let Some(undo) = undo.as_mut() {
            undo.0 = None;
        }
        Ok(Some(number))
    }

    /// The recording ended or never started: no more values to the worker, and VRChat's camera and the capture
    /// kit's toggles back as they were.
    /// The recording under way now (`Controller::capture_serial`), for a flight that must act on its own only.
    pub(super) fn recording_number(&self) -> u64 {
        self.capture_serial.load(Ordering::Acquire)
    }

    /// Whether the recording a flight started (`owner`, [`Controller::recording_number`] after its start) is still the
    /// one under way. Asked under `capture_start_gate` by whoever acts on the answer (C-2, CTL2-7).
    pub(super) fn owns_recording(&self, owner: u64) -> bool {
        self.capture_serial.load(Ordering::Acquire) == owner && self.is_capturing()
    }

    /// Whether no other recording began since `owner`'s (it may have ended): what a flight changed of the camera is
    /// still its own to put back.
    pub(super) fn no_recording_since(&self, owner: u64) -> bool {
        self.capture_serial.load(Ordering::Acquire) == owner
    }

    /// Stops `owner`'s own recording, never one started after it, and calls off no start asked since.
    pub(super) fn stop_recording_of(self: &Shared, owner: u64) {
        let _gate = self.capture_start_gate.locked();
        if !self.owns_recording(owner) {
            return;
        }
        if let Err(e) = self.stop_capture_now() {
            self.notify(NoticeKind::Error, e.to_string());
        }
    }

    /// Does `effect` (an OSC message, the rig, a mask) for `owner`'s recording only: checked and done under the start
    /// gate, so no other recording can begin between the check and the effect. Whether it was done.
    pub(super) fn for_recording(&self, owner: u64, effect: impl FnOnce()) -> bool {
        let _gate = self.capture_start_gate.locked();
        self.owns_recording(owner) && self.on_recording_camera(effect)
    }

    /// Whose camera the app follows now.
    pub(super) fn camera_owner(&self) -> camera_loan::CameraOwner {
        camera_loan::CameraOwner { process: *self.followed.locked(), loan: self.camera_loan.locked().map(|l| l.id) }
    }

    /// Does `effect` (something sent to VRChat's camera or avatar) while the camera the recording was started on is the one the
    /// app follows, which cannot change meanwhile. Whether it was done: the person may have taken the camera, or chosen another
    /// VRChat, and what comes after is theirs.
    pub(super) fn on_recording_camera(&self, effect: impl FnOnce()) -> bool {
        let _one = self.lend_gate.locked();
        let same = self.recording_camera.locked().is_none_or(|camera| camera.still(self.camera_owner()));
        if same {
            effect();
        }
        same
    }

    /// Sends what puts VRChat back as it was before a recording: on the camera that recording was started on, or not at all.
    pub(super) fn restore_osc(&self, send: impl FnOnce(&OscService) -> anyhow::Result<()>) {
        self.on_recording_camera(|| drop(self.with_osc(send)));
    }

    /// A flight that gives its start up (it never reached Recording, or its thread could not start): `flag` (what said
    /// the recording was a picture's or a scan's) goes, and the start is stopped when it is still under way, all under
    /// the gate; nothing when another recording began since (its flag and recording are its own).
    pub(super) fn give_up_start_of(self: &Shared, owner: u64, flag: impl FnOnce()) {
        let _gate = self.capture_start_gate.locked();
        if !self.no_recording_since(owner) {
            return;
        }
        flag();
        if self.is_capturing() {
            if let Err(e) = self.stop_capture_now() {
                self.notify(NoticeKind::Error, e.to_string());
            }
        }
    }

    /// Why a saved recording had no keyframe: what was said while it ran, or else what is known now. The said reason
    /// is copied out and the snapshot let go BEFORE the fallback: `why_no_strip_now` takes `osc_values`, and a start
    /// meanwhile holds `osc_values` and waits for `snapshot` (`start_segment`): the two would wait for each other (C-1).
    pub(super) fn no_strip_reason(&self) -> state::NoStrip {
        let said = self.snapshot.locked().capture.no_strip;
        said.unwrap_or_else(|| self.why_no_strip_now())
    }

    pub(super) fn put_vrchat_back(&self) {
        self.osc_values.locked().forwarding = false;
        self.stop_rig();
        // Before the camera, which may close and take the mask's message with it, and the kit, whose toggle ends the hiding.
        self.restore_hide_self();
        self.flying_back();
        self.restore_camera();
        self.restore_kit();
    }

    /// VRChat publishes its camera over Spout only in Stream mode with Spout Stream on: switch both on over OSC
    /// (VRChat 2025.3.3 and later), remembering how the camera was. Spout Stream goes on a moment after the camera
    /// opens in Stream mode.
    pub(super) fn open_stream_camera(self: &Shared, vrchat: &[(String, OscValue)]) {
        self.acquire_camera_stream(STREAM_OWNER_CAPTURE, vrchat);
    }

    pub(super) fn received_camera_closed(&self, evidence:&OscValues) -> bool {
        let Some(closed)=evidence.camera_closed_at else { return false; };
        let now=clock::now_ns();
        !self.view().orbit.camera_panel_seen_ns.is_some_and(|seen|seen>closed && seen<=now && now-seen<2_000_000_000)
    }

    pub(super) fn acquire_camera_stream(self: &Shared, owner: usize, vrchat: &[(String, OscValue)]) -> bool {
        self.acquire_camera_stream_status(owner, vrchat).acquired
    }

    pub(super) fn acquire_camera_stream_status(self: &Shared, owner: usize, vrchat: &[(String, OscValue)]) -> CameraStreamLease {
        let owners = self.camera_stream_owners.locked();
        self.acquire_stream_locked(owners, owner, vrchat)
    }

    pub(super) fn acquire_video_stream(self: &Shared, game: &video_rec::VideoGame, control: &orbiters_video::RecordingControl, preferred: &str) -> CameraStreamLease {
        // Keep the previous owner from restoring between reading Stream and joining it.
        let owners = self.camera_stream_owners.locked();
        let route = self.camera_route.load(Ordering::Acquire);
        if !game.current(self, &self.view()) {
            return CameraStreamLease { acquired: false, switched: false };
        }
        let choice = self.osc_values.locked().camera_choice_epoch;
        let already_live = video_rec::has_live_spout_camera(preferred);
        let values = if already_live || !self.view().settings.osc.enabled { Vec::new() } else { self.camera_values() };
        let snap = self.view();
        if !game.current(self, &snap) || self.camera_route.load(Ordering::Acquire) != route
            || self.osc_values.locked().camera_choice_epoch != choice || !control.visible(clock::now_ns()) {
            return CameraStreamLease { acquired: false, switched: false };
        }
        if already_live {
            // Reserve the running producer even with OSC off. There is nothing to write or put back.
            let evidence = self.osc_values.locked();
            if snap.camera_open_said == Some(false) || self.received_camera_closed(&evidence) {
                return CameraStreamLease { acquired: false, switched: false };
            }
            if let Some(before) = self.camera_before.locked().as_mut() {
                if !self.same_stream_camera(before, &evidence) {
                    return CameraStreamLease { acquired: false, switched: false };
                }
                before.video = true;
            }
            let mut owners = owners;
            owners[STREAM_OWNER_VIDEO] = true;
            return CameraStreamLease { acquired: true, switched: false };
        }
        if !snap.settings.osc.enabled {
            return CameraStreamLease { acquired: false, switched: false };
        }
        self.acquire_stream_locked(owners, STREAM_OWNER_VIDEO, &values)
    }

    pub(super) fn acquire_stream_locked(self: &Shared, mut owners: std::sync::MutexGuard<'_, [bool; 5]>, owner: usize, vrchat: &[(String, OscValue)]) -> CameraStreamLease {
        // Several VRChats: only the target's camera may stream (they all name their sender VRCSender1).
        let shared_name = owner != STREAM_OWNER_VIDEO && self.view().camera_open_said != Some(false) && self.quiet_other_streams();
        let mut evidence = self.osc_values.locked();
        if self.received_camera_closed(&evidence) || self.view().camera_open_said == Some(false) {
            owners[owner] = false;
            drop(evidence);
            drop(owners);
            self.unquiet_unless_streaming();
            return CameraStreamLease { acquired: false, switched: false };
        }
        let mut before_guard = self.camera_before.locked();
        if let Some(before) = before_guard.as_mut() {
            if !self.same_stream_camera(before, &evidence) {
                return CameraStreamLease { acquired: false, switched: false };
            }
            before.video |= owner == STREAM_OWNER_VIDEO;
            owners[owner] = true;
            return CameraStreamLease { acquired: true, switched: false };
        }
        let value = |path: &str| {
            let queried = vrchat.iter().find(|(p, _)| p == path).map(|(_, v)| v.clone());
            if queried.is_some() || owner != STREAM_OWNER_VIDEO {
                return queried;
            }
            evidence.latest.get(path).filter(|(_, at)| *at > evidence.camera_read_since)
                .and_then(|(values, _)| values.first().cloned())
        };
        let mode = match value(CAMERA_MODE) {
            Some(OscValue::Int(m)) => m,
            _ if owner == camera_translate::STREAM_OWNER => camera_translate::MODE_IF_UNKNOWN,
            _ => 0,
        };
        let prior_stream = value(CAMERA_STREAMING);
        if owner == STREAM_OWNER_VIDEO && (mode == 0 || prior_stream.is_none() || self.with_osc(|_| ()).is_none() || !video_rec::local_camera(self, &self.view())) {
            return CameraStreamLease { acquired: false, switched: false };
        }
        owners[owner] = true;
        let streaming = prior_stream.is_some_and(|v| v.truthy());
        if mode == STREAM_MODE && streaming && !shared_name {
            return CameraStreamLease { acquired: true, switched: false };
        }
        let started = clock::now_ns();
        *before_guard = Some(CameraState {
            mode, streaming, route: self.camera_route.load(Ordering::Acquire), pid: video_rec::camera_pid(&self.view()),
            choice_epoch: evidence.camera_choice_epoch, started, video: owner == STREAM_OWNER_VIDEO,
        });
        drop(before_guard);
        if streaming && shared_name {
            // The target streamed already, under the name the others just left: it announces its own picture again.
            let _ = self.with_osc(|o| o.send(CAMERA_STREAMING, vec![rosc::OscType::Bool(false)]));
        }
        if mode != STREAM_MODE {
            let now = clock::now_ns();
            evidence.camera_command = Some((STREAM_MODE, now));
            evidence.camera_commanded.insert(STREAM_MODE, now);
            let sent = self.with_osc(|o| o.send(CAMERA_MODE, vec![rosc::OscType::Int(STREAM_MODE)]));
            if owner == STREAM_OWNER_VIDEO && !matches!(sent, Some(Ok(_))) {
                self.camera_before.locked().take();
                owners[owner] = false;
                return CameraStreamLease { acquired: false, switched: false };
            }
        }
        drop(evidence);
        if mode == STREAM_MODE && !shared_name {
            // Already in Stream mode with Spout Stream off: enable Spout Stream right away.
            let _ = self.with_osc(|o| o.send(CAMERA_STREAMING, vec![rosc::OscType::Bool(true)]));
        } else {
            let ctl = self.clone();
            orbiters_core::threads::start("camera-stream", move || {
                std::thread::sleep(Duration::from_millis(400));
                // Unless the camera was put back or replaced meanwhile.
                ctl.assert_camera_streaming_for(Some(started));
            });
        }
        CameraStreamLease { acquired: true, switched: true }
    }

    /// Re-sends `/usercamera/Streaming = true` if an Orbiters owner still holds the same live camera stream session
    /// and the camera has not been closed or replaced meanwhile.
    pub(super) fn assert_camera_streaming(&self) {
        self.assert_camera_streaming_for(None);
    }

    pub(super) fn assert_camera_streaming_for(&self, expected_started: Option<u64>) {
        let owners = self.camera_stream_owners.locked();
        let evidence = self.osc_values.locked();
        if owners.iter().any(|on| *on)
            && !self.received_camera_closed(&evidence)
            && self
                .camera_before
                .locked()
                .is_some_and(|b| expected_started.is_none_or(|s| b.started == s) && self.same_stream_camera(&b, &evidence))
        {
            let _ = self.with_osc(|o| o.send(CAMERA_STREAMING, vec![rosc::OscType::Bool(true)]));
        }
    }

    /// Switches N4N0's capture kit's record and depth-frames toggles on (OSC), remembering how depth frames were.
    pub(super) fn switch_kit_on(&self, vrchat: &[(String, OscValue)]) {
        let on = |name: &str| vrchat.iter().any(|(p, v)| p.strip_prefix(PARAMETERS_PREFIX) == Some(name) && v.truthy());
        let (record, depth) = (on(RECORD_PARAMETER), on(DEPTH_FRAMES_PARAMETER));
        self.avatar_before.locked().get_or_insert(AvatarToggles { depth });
        let _ = self.with_osc(|o| {
            if !record {
                o.send(&format!("{PARAMETERS_PREFIX}{RECORD_PARAMETER}"), vec![rosc::OscType::Bool(true)])?;
            }
            if !depth {
                o.send(&format!("{PARAMETERS_PREFIX}{DEPTH_FRAMES_PARAMETER}"), vec![rosc::OscType::Bool(true)])?;
            }
            anyhow::Ok(())
        });
    }

    /// The capture kit's toggles back (first forgotten, so their echo is the person's again): record off, as no recording
    /// runs any more, and depth frames as they were.
    pub(super) fn restore_kit(&self) {
        let Some(before) = self.avatar_before.locked().take() else { return };
        self.restore_osc(|o| {
            o.send(&format!("{PARAMETERS_PREFIX}{RECORD_PARAMETER}"), vec![rosc::OscType::Bool(false)])?;
            o.send(&format!("{PARAMETERS_PREFIX}{DEPTH_FRAMES_PARAMETER}"), vec![rosc::OscType::Bool(before.depth)])
        });
    }

    /// The record toggle changed in VRChat: start or stop, unless it is an avatar reload's reset of a toggle the app
    /// drives (then switch it back on).
    pub(super) fn on_record_toggle(self: &Shared, on: bool) {
        let driven = self.avatar_before.locked().is_some();
        let reloading = self.avatar_changed_at.locked().is_some_and(|t| t.elapsed() < AVATAR_RELOAD_GRACE);
        if driven && !on && reloading && self.is_capturing() {
            self.switch_kit_on(&[]);
            return;
        }
        let r = if on { self.start_capture(CapturePurpose::Avatar) } else { self.stop_capture(StopOf::Person) };
        if let Err(err) = r {
            self.notify(NoticeKind::Error, err.to_string());
        }
    }

    /// A new avatar (or the same one reloaded, as in every new world) starts with the kit's toggles off: they are
    /// switched on again once it settled. One thread waits for that whatever the number of changes (a burst of them, or
    /// datagrams posing as VRChat's, starts no thread each), counting from the newest.
    pub(super) fn on_avatar_changed(self: &Shared) {
        *self.avatar_changed_at.locked() = Some(Instant::now());
        if self.avatar_before.locked().is_none() || !self.is_capturing() || self.kit_rearm.swap(true, Ordering::AcqRel) {
            return;
        }
        let ctl = self.clone();
        let spawned = std::thread::Builder::new().name("kit-rearm".into()).spawn(move || {
            // The avatar's parameters take a moment to exist after the change message.
            loop {
                let since = ctl.avatar_changed_at.locked().map_or(KIT_SETTLE, |t| t.elapsed());
                if since >= KIT_SETTLE {
                    break;
                }
                std::thread::sleep(KIT_SETTLE - since);
            }
            ctl.kit_rearm.store(false, Ordering::Release);
            if ctl.avatar_before.locked().is_some() && ctl.is_capturing() {
                ctl.switch_kit_on(&[]);
                // The new avatar's rig rests at its hips until told to follow again.
                ctl.rig_avatar_changed();
                ctl.hide_self_avatar_changed();
            }
        });
        if spawned.is_err() {
            self.kit_rearm.store(false, Ordering::Release);
        }
    }

    /// Puts VRChat's camera back as it was before recording opened it.
    pub(super) fn restore_camera(&self) {
        self.release_camera_stream(STREAM_OWNER_CAPTURE);
    }

    /// The other VRChats' Spout Stream back on, unless a recording or a code scan still streams here.
    pub(super) fn unquiet_unless_streaming(&self) {
        if !self.camera_stream_owners.locked().iter().any(|on| *on) {
            self.unquiet_other_streams();
        }
    }

    pub(super) fn same_stream_camera(&self, before: &CameraState, evidence: &OscValues) -> bool {
        let snap = self.view();
        before.route == self.camera_route.load(Ordering::Acquire) && before.pid == video_rec::camera_pid(&snap)
            && (!before.video || video_rec::local_camera(self, &snap))
            && before.choice_epoch == evidence.camera_choice_epoch && snap.camera_open_said != Some(false)
    }

    pub(super) fn release_camera_stream(&self, owner: usize) {
        let mut owners = self.camera_stream_owners.locked();
        owners[owner] = false;
        if owners.iter().any(|on| *on) { return; }
        self.unquiet_other_streams();
        let Some(before) = self.camera_before.locked().take() else { return };
        if before.video {
            let evidence = self.osc_values.locked();
            if !self.same_stream_camera(&before, &evidence) {
                #[cfg(target_os = "macos")]
                self.defer_video_camera(before, evidence);
                return;
            }
        }
        let current = if before.video { self.camera_values() } else { Vec::new() };
        let query_mode = current.iter().find(|(p, _)| p == CAMERA_MODE).map(|(_, v)| v);
        let put_back = || {
            let mut evidence = self.osc_values.locked();
            if !self.same_stream_camera(&before, &evidence) || self.received_camera_closed(&evidence) {
                #[cfg(target_os = "macos")]
                self.defer_video_camera(before, evidence);
                return;
            }
            // Video only restores while the same camera is still in Stream. Accept a fresh
            // received Mode if OSCQuery is unavailable. A close/reopen invalidates both.
            let mode = query_mode.or_else(|| evidence.latest.get(CAMERA_MODE)
                .filter(|(_, at)| *at >= before.started).and_then(|(args, _)| args.first()));
            if before.video && !matches!(mode, Some(OscValue::Int(STREAM_MODE))) {
                return;
            }
            let _ = self.with_osc(|o| {
                o.send(CAMERA_STREAMING, vec![rosc::OscType::Bool(before.streaming)])?;
                let now = clock::now_ns();
                evidence.camera_command = Some((before.mode, now));
                evidence.camera_commanded.insert(before.mode, now);
                o.send(CAMERA_MODE, vec![rosc::OscType::Int(before.mode)])
            });
        };
        if owner == 0 {
            self.on_recording_camera(put_back);
        } else {
            put_back();
        }
    }

    pub(super) fn performance_spec(&self, settings: &Settings) -> PerformanceSpec {
        let p = &settings.performance;
        // A shared camera stream on a Mac supplies frames, never SteamVR poses.
        let tracking = p.record_tracking && !cfg!(target_os = "macos");
        // The stored calibration's clock reading may come from before a restart: date it by its age instead.
        let calibration = self.calibration.locked().clone().map(|s| {
            let age_ns = unix_ms().saturating_sub(s.utc_ms) as i64 * 1_000_000;
            Calibration { time_ns: clock::now_ns() as i64 - age_ns, ..s.calibration }
        });
        PerformanceSpec {
            mic: p.record_mic.then(|| p.mic_device.clone()),
            game_audio_pid: if p.record_game_audio { self.snapshot.locked().vrchat.pid } else { None },
            tracking_hz: tracking.then_some(p.tracking_rate_hz),
            calibration: tracking.then_some(calibration).flatten(),
        }
    }

    /// The overlay process connected or left (with it, whether the headset is worn is unknown).
    /// What the panels around VRChat's menus say of themselves, for Settings.
    pub fn set_orbit_status(self: &Shared, status: crate::state::OrbitStatus) {
        #[cfg(target_os = "macos")]
        self.video_panels(&status);
        // An early pull has only the rest of the trigger travel to beat the
        // shutter. Do not wait for the UI snapshot and subscribers first.
        self.want_camera_marks(status.camera_marks);
        self.update(|s| {
            s.orbit.set(status);
        });
        #[cfg(target_os = "macos")]
        if self.view().orbit.camera_panel_seen_ns.is_some() {
            self.finish_video_camera_return(&mut self.osc_values.locked());
        }
    }

    /// The overlay asks for the worn avatar's camera marks, or no longer: told to VRChat when it changes (`N4N0/Capture/Marks`, local to the
    /// avatar, read by nothing else). An avatar without them ignores it.
    pub(super) fn want_camera_marks(&self, on: bool) {
        if self.camera_marks.swap(on, Ordering::AcqRel) != on {
            self.send_camera_marks();
        }
    }

    pub(super) fn send_camera_marks(&self) {
        // Read inside the sender lock: a slow keeper refresh must never
        // reassert an earlier "on" after the shutter already sent "off".
        let _ = self.with_osc(|o| {
            let on = self.camera_marks.load(Ordering::Acquire);
            o.send(&format!("{PARAMETERS_PREFIX}{}", orbiters_core::osc::MARKS_PARAMETER), vec![rosc::OscType::Bool(on)])
        });
    }

    /// Whether the avatar worn has the kit and draws the marks, from VRChat's tree (`tree`, asked only while VRChat runs;
    /// `None`: it did not answer). True when the marks are lit.
    pub(super) fn observe_worn_kit(&self, running: bool, tree: impl FnOnce() -> Option<Vec<(String, OscValue)>>) -> bool {
        let epoch=self.kit_epoch.locked().clone();
        if !running {
            self.apply_kit_observation_kept(&epoch, None, None, false);
            return false;
        }
        // No answer (VRChat loads a world, or quits): what was known stays, "has the kit" or "no kit" alike (batch 1209).
        // A miss read as "not known" took the kit's tools away from the camera for as long as the world loaded.
        let Some(tree) = tree() else { return false };
        let lit = tree.iter().any(|(path, value)| path.strip_prefix(PARAMETERS_PREFIX) == Some(orbiters_core::osc::MARKS_PARAMETER)
            && matches!(value, OscValue::Bool(true)));
        self.apply_kit_observation_kept(&epoch, orbiters_core::osc::capture_kit_in(&tree), orbiters_core::osc::capture_marks_in(&tree), true);
        lit
    }

    /// Reads again whether the avatar worn has the capture kit, for what offers 3D pictures. Published only when it changed.
    pub fn follow_worn_kit(self: &Shared) {
        let running = self.view().vrchat.running;
        let marks_lit = self.observe_worn_kit(running, || self.vrchat_avatar_tree().1);
        // The camera's Local User mask, for Reposition: off, the camera does not show the avatar's marks.
        let local = if running { self.local_user() } else { None };
        self.update_if(|s| { let changed = s.camera_local_user != local; s.camera_local_user = local; changed });
        // Reassert the desired state if a lost OSC packet left the avatar lit after release.
        let wanted = self.camera_marks.load(Ordering::Acquire);
        if running && (wanted || marks_lit) { self.send_camera_marks(); }
        // Mode is a change notification. A lost close used to leave a known-open
        // camera up forever: the keeper only seeded an unknown camera. A lost opening
        // did the same the other way (batch 1228, a user: "if opening orbiters after
        // vrchat, the additional camera menu does not appear"): once the camera was
        // known closed the tree was never asked again, so an opening VRChat did not
        // send to an app it found after its own start was never learnt. VRChat's tree
        // is asked in both states, whichever started first.
        let route = self.camera_route.load(Ordering::Acquire);
        let before = self.view().camera_open_said;
        if running {
            let asked = clock::now_ns();
            let camera = self.camera_values().into_iter().find_map(|(p,v)| match v {
                OscValue::Int(mode) if p == CAMERA_MODE => Some(mode != 0),
                _ => None,
            });
            match (before, camera) {
                (None, Some(open)) => { self.apply_keeper_camera(route, open); }
                (Some(true), Some(false)) => self.reconcile_camera_close(route, asked),
                (Some(false), Some(true)) => self.reconcile_camera_open(route, asked),
                _ => {}
            }
            // Where the camera is, by the same tree: `/usercamera/Pose` comes only as the camera moves (`learn_camera_pose`).
            if camera == Some(true) || before == Some(true) {
                self.learn_camera_pose();
            }
        }
        // Said by the camera's tools before a 3D picture is pressed for, rather than after its countdown.
        let known = self.camera_pose_known();
        self.update_if(|s| {
            let unknown = running && s.camera_open_said == Some(true) && !known;
            std::mem::replace(&mut s.camera_place_unknown, unknown) != unknown
        });
    }

    /// VRChat's tree says its camera is open while the app has it closed, and no Mode came since the question: an opening whose notification
    /// never reached the app. Shown (the camera's tools come), never proof for a recording ([`OscValues::camera_received`] stays as it is), and
    /// never from a Mode the app wrote itself since the last close (VRChat's tree keeps a written Mode with its camera closed).
    pub(super) fn reconcile_camera_open(self: &Shared, route: u64, asked: u64) {
        let osc = self.osc_values.locked();
        if self.camera_route.load(Ordering::Acquire) != route
            || osc.latest.get(CAMERA_MODE).is_some_and(|(_, at)| *at >= asked)
            || osc.camera_command.is_some()
            || osc.camera_commanded.values().any(|written| osc.camera_closed_at.is_none_or(|closed| *written >= closed))
            || self.view().camera_open_said != Some(false)
        {
            return;
        }
        self.publish_camera_mode(true);
        drop(osc);
        log_info!("camera opened by OSCQuery after missing the Mode notification"); // i18n: not shown (diagnostics)
    }

    /// Where VRChat's camera is, from its OSCQuery tree, while the app knows no pose of it. `/usercamera/Pose` is a change notification
    /// too: VRChat sends it as its camera moves, so a camera opened before the app started (or before VRChat found it), and not moved
    /// since, left the app without one, and a 3D picture or a scan asked the person to move the camera first (batch 1228 audit). Asked
    /// by the keeper while the camera is open, and by a 3D picture or a scan that finds none; a pose received since the question wins.
    /// Whether a pose is known now.
    pub(super) fn learn_camera_pose(self: &Shared) -> bool {
        if self.osc_values.locked().latest.get(super::burst::POSE).is_some_and(|(v, _)| usable_camera_pose(v)) {
            return true;
        }
        let Some(query) = self.with_osc(|o| o.vrchat_query()).flatten() else { return false };
        let asked = clock::now_ns();
        let read = orbiters_core::osc::vrchat_node_values(query, super::burst::POSE, std::time::Duration::from_millis(500));
        self.take_camera_pose(read, asked, "VRChat's OSCQuery tree") // i18n: not shown (a log's line)
    }

    /// Where the camera is as `from` told it, `asked` when the question went: kept unless a pose came over OSC since.
    pub(super) fn take_camera_pose(&self, read: Option<Vec<OscValue>>, asked: u64, from: &str) -> bool {
        let mut osc = self.osc_values.locked();
        if osc.latest.get(super::burst::POSE).is_some_and(|(v, at)| *at >= asked && usable_camera_pose(v)) {
            return true;
        }
        let Some(pose) = read.filter(|v| usable_camera_pose(v)) else { return false };
        osc.latest.record(super::burst::POSE.to_string(), pose, asked);
        drop(osc);
        log_info!("camera pose read from {from} (none received yet)", from = from); // i18n: not shown (diagnostics)
        true
    }

    /// Only a definite zero can correct a missed close. Never infer a close from
    /// silence (the camera can be motionless), or an opening from our own writes.
    pub(super) fn reconcile_camera_close(self: &Shared, route: u64, asked: u64) {
        let mut osc = self.osc_values.locked();
        if self.camera_route.load(Ordering::Acquire) != route
            || osc.latest.get(CAMERA_MODE).is_some_and(|(_, at)| *at >= asked)
            || osc.camera_command.is_some_and(|(_, at)| at >= asked)
            || self.view().camera_open_said != Some(true)
        {
            return;
        }
        let now = clock::now_ns();
        osc.camera_received = Some(false);
        osc.camera_command = None;
        osc.camera_closed_at = Some(now);
        osc.camera_choice_epoch = osc.camera_choice_epoch.wrapping_add(1);
        osc.camera_read_since = now;
        self.publish_camera_mode(false);
        drop(osc);
        log_info!("camera closed by OSCQuery after missing the Mode notification"); // i18n: not shown (diagnostics)
        self.end_camera_tools();
    }

    /// What the keeper's look at VRChat's tree found of its camera, shown while nothing is known yet, and only if the
    /// VRChat it asked (`route`) is still the one followed: a slow answer of the last one does not seed the next (C-8).
    pub(super) fn apply_keeper_camera(&self, route: u64, open: bool) -> bool {
        self.update_if(|s| {
            if s.camera_open_said.is_some() || self.camera_route.load(Ordering::Acquire) != route { return false; }
            s.camera_open_said = Some(open);
            true
        })
    }

    /// Another VRChat's camera from now on ([`Controller::apply_keeper_camera`]).
    pub(super) fn camera_route_changed(&self) {
        self.camera_route.fetch_add(1, Ordering::AcqRel);
        self.osc_values.locked().camera_read_since = clock::now_ns();
    }

    pub(super) fn invalidate_kit(&self, avatar: Option<String>) {
        let mut epoch=self.kit_epoch.locked();
        epoch.0=epoch.0.wrapping_add(1);
        epoch.1=avatar;
        self.update(|s| { s.worn_kit=None; s.worn_marks=None; });
    }

    pub(super) fn apply_kit_observation(&self, observed: &(u64,Option<String>), kit: Option<bool>, marks: Option<bool>) -> bool {
        self.apply_kit_observation_kept(observed, kit, marks, false)
    }

    /// [`Controller::apply_kit_observation`]; with `kept`, a tree that says nothing of the marks (VRChat's OSCQuery slow or out for a moment)
    /// keeps what was known of this avatar's: only another avatar ([`Controller::invalidate_kit`]) or a VRChat gone forgets it.
    pub(super) fn apply_kit_observation_kept(&self, observed: &(u64,Option<String>), kit: Option<bool>, marks: Option<bool>, kept: bool) -> bool {
        let epoch=self.kit_epoch.locked();
        if *epoch != *observed { return false; }
        if let Some(expected)=&epoch.1 {
            if !self.osc_values.locked().latest.get(AVATAR_CHANGE).is_some_and(|(v,_)| matches!(v.first(),Some(OscValue::Text(id)) if id==expected)) { return false; }
        }
        let mut marks_came = false;
        self.update_if(|s| {
            let marks = if kept { marks.or(s.worn_marks) } else { marks };
            let changed=s.worn_kit!=kit || s.worn_marks!=marks;
            if s.worn_kit != kit {
                log_info!("worn avatar {avatar}: N4N0 kit {kit:?} (from VRChat's OSCQuery tree)", avatar = epoch.1.as_deref().unwrap_or("?"), kit = kit); // i18n: not shown (a log's line)
            }
            marks_came = marks == Some(true) && s.worn_marks != marks;
            s.worn_kit=kit;
            s.worn_marks=marks;
            changed
        });
        // Worn with the kit: remembered, the world notice's switch offers the last one worn (batch 1129 D).
        if let (Some(true), Some(avatar)) = (kit, epoch.1.as_deref()) { notice_switch::remember_worn(avatar); }
        // Another avatar starts with the marks off: still wanted, they are asked for again.
        if marks_came && self.camera_marks.load(Ordering::Acquire) { self.send_camera_marks(); }
        true
    }


    pub(super) fn start_capture(self: &Shared, purpose: CapturePurpose) -> anyhow::Result<()> {
        self.start_capture_generation(purpose, self.stop_generation.load(Ordering::Acquire))
    }

    pub(super) fn start_capture_generation(self: &Shared, purpose: CapturePurpose, stop_generation: u64) -> anyhow::Result<()> {
        if self.is_capturing() {
            return Ok(());
        }
        anyhow::ensure!(purpose != CapturePurpose::Avatar, "{}", tr("Open VRChat's camera first"));
        self.person_takes_camera();
        let (name, dolly) = self.with_settings(|s| (s.spout_sender.clone(), s.dolly_streams));
        // The camera dolly's other streams (experimental): VRChat's own camera is then VRCSender1, whatever else sends.
        let (name, extra) = if dolly {
            (if name.is_empty() { dolly::MAIN_SENDER.to_string() } else { name }, dolly::EXTRA_SENDERS.map(String::from).to_vec())
        } else {
            (name, Vec::new())
        };
        self.start_with_generation(SourceSpec::Spout { name, extra }, false, false, stop_generation)
    }

    /// All UI long-recording requests carry their surface through IPC.
    pub fn start_capture_from(self: &Shared, origin: crate::ipc::RecordingOrigin) -> anyhow::Result<()> {
        anyhow::ensure!(origin == crate::ipc::RecordingOrigin::CameraOverlay, "{}", tr("Open VRChat's camera first"));
        self.start_capture(CapturePurpose::CameraOverlay)
    }

    /// Keep IPC reading while preflight runs, so Stop cancels even a start still waiting for OSCQuery.
    pub fn request_capture_from(self: &Shared, origin: crate::ipc::RecordingOrigin) {
        let generation = self.stop_generation.load(Ordering::Acquire);
        let ctl = self.clone();
        orbiters_core::threads::start("request-capture-from", move || {
            let r = if origin == crate::ipc::RecordingOrigin::CameraOverlay {
                ctl.start_capture_generation(CapturePurpose::CameraOverlay,generation)
            } else { ctl.start_capture_from(origin) };
            if let Err(e) = r { ctl.notify(NoticeKind::Error,e.to_string()); }
        });
    }

    /// A new query, never a value written by the app or a cached Mode from an earlier connection.
    pub(super) fn require_live_camera(&self) -> anyhow::Result<()> {
        let open = self.camera_values().iter().any(|(p, v)| p == CAMERA_MODE && matches!(v, OscValue::Int(_)) && v.truthy());
        let received = self.osc_values.locked().camera_received == Some(true);
        let now = clock::now_ns();
        let seen = self.view().orbit.camera_panel_seen_ns.is_some_and(|at| at > 0 && at <= now && now-at < 2_000_000_000);
        anyhow::ensure!(open && self.view().camera_open_said == Some(true) && (received || seen), camera_loan::CameraNotOpen(tr("Open VRChat's camera first")));
        Ok(())
    }

    pub(super) fn camera_mode_command(&self, mode: i32) {
        let mut osc=self.osc_values.locked();
        let now=clock::now_ns();
        osc.camera_command=Some((mode,now));
        osc.camera_commanded.insert(mode,now);
    }

    pub fn start_test_capture(self: &Shared) -> anyhow::Result<()> {
        self.start_with(SourceSpec::TestPattern { width: 1920, height: 1080, fps: 30.0, depth_every: 4, frames: 0 }, false, false)
    }

    pub fn import_raw_capture(self: &Shared, dir: PathBuf) -> anyhow::Result<()> {
        if self.is_capturing() {
            anyhow::bail!("{}", tr("Finish the current capture first."));
        }
        self.start_with(SourceSpec::RawSequence { path: dir, realtime: false }, true, false)
    }

    /// Stops a recording. A stop must say which: the person's own Stop (the button, the tray, the avatar's record toggle)
    /// stops what records now and calls off a start waiting; anything automatic (a picture's flight, the add-on's
    /// clean-up, the storage limit) names the recording it is about, and a recording begun since is left alone
    /// (verify2-controller: no caller can stop "whatever is recording").
    pub fn stop_capture(self: &Shared, of: StopOf) -> anyhow::Result<()> {
        match of {
            StopOf::Person => self.stop_capture_now(),
            StopOf::Recording(number) => {
                let _gate = self.capture_start_gate.locked();
                if !self.owns_recording(number) {
                    return Ok(());
                }
                self.stop_capture_now()
            }
        }
    }

    /// The stop itself; callers hold the start gate when they checked ownership (or stop for the person, or quit).
    pub(super) fn stop_capture_now(self: &Shared) -> anyhow::Result<()> {
        self.stop_generation.fetch_add(1, Ordering::AcqRel);
        // A start waiting for the last session to be saved is called off too.
        self.pending_start.locked().take();
        if !self.is_capturing() {
            return Ok(());
        }
        self.update(|s| s.capture.state = CaptureState::Stopping);
        self.stopping_since.locked().get_or_insert_with(Instant::now);
        let sent = {
            let mut osc = self.osc_values.locked();
            self.flush_osc(&mut osc);
            osc.forwarding = false;
            self.send(&WorkerCommand::Stop)
        };
        if let Err(e) = sent {
            // No worker to say it finished: the capture is over here.
            self.put_vrchat_back();
            self.update(|s| {
                s.capture.state = CaptureState::Idle;
                s.capture.from_osc = false;
            });
            self.capture_ended();
            return Err(e);
        }
        Ok(())
    }

    pub fn pause_capture(self: &Shared, paused: bool) -> anyhow::Result<()> {
        if !paused && self.view().capture.live { self.require_live_camera()?; }
        self.send(if paused { &WorkerCommand::Pause } else { &WorkerCommand::Resume })?;
        self.update(|s| {
            if s.capture.state == CaptureState::Recording || s.capture.state == CaptureState::Paused {
                s.capture.state = if paused { CaptureState::Paused } else { CaptureState::Recording };
            }
        });
        Ok(())
    }


    pub fn worker_log(&self) -> Vec<String> {
        self.worker_log.locked().iter().cloned().collect()
    }

}

/// Six numbers, not all zero: VRChat's tree holds zeros for a camera that never was out.
pub(super) fn usable_camera_pose(values: &[OscValue]) -> bool {
    let floats = super::burst::floats(values);
    floats.len() == 6 && floats.iter().any(|f| *f != 0.0)
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn mac_capture_never_starts_a_steamvr_tracking_worker() {
    let mut settings = Settings::default();
    settings.performance.record_tracking = true;
    let ctl = Controller::new(settings.clone());
    let spec = ctl.performance_spec(&settings);
    assert_eq!(spec.tracking_hz, None);
    assert!(spec.calibration.is_none());
}
