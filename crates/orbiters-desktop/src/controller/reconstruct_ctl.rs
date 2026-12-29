//! Reconstruction lifecycle, VR/capture pause & GPU-starvation release, upload prep queue, and session trash/Mixer export.

use super::*;

/// The running reconstruction worker, and whether its end was already told (finished, failed, cancelled or asked to
/// pause).
pub(super) struct Reconstruction {
    pub(super) handle: ReconstructHandle,
    pub(super) dir: PathBuf,
    pub(super) told: bool,
    /// Training on the integrated GPU (VRChat was running).
    pub(super) integrated: bool,
    /// Asked to pause at this moment: it stays the first in line, and its job stays on show.
    pub(super) pausing: Option<Instant>,
    /// It said it saw the pause (orbiters_core::reconstruction::Event::PauseSeen), at this moment.
    pub(super) seen: Option<Instant>,
    /// Off the GPU since (orbiters_core::reconstruction::Event::Pausing): what is left is its file.
    pub(super) freed: bool,
    /// When the worker reported leaving the GPU (`Event::Pausing`) or was cancelled for GPU timeout.
    pub(super) freed_at: Option<Instant>,
    /// When the worker emitted `Event::Paused` (after which it should exit immediately).
    pub(super) paused_at: Option<Instant>,
    /// When progress (or spawn) was last observed: detects a worker starved at 0% GPU in VR.
    pub(super) last_progress: Instant,
    /// Stopped by the person: what it could have gone on from goes with it.
    pub(super) stopped: bool,
    /// More training for a finished result while nobody is here (super::improve_ctl): nobody asked for it, so it never waits
    /// in line and says nothing of itself.
    pub(super) improve: bool,
}

/// How long a worker asked to pause may stay on the GPU. A step and the read back of the set take under half a second on
/// the largest sessions: past this it is stuck, and killing it costs what happened since its last checkpoint.
const PAUSE_LIMIT: Duration = Duration::from_secs(15);
/// How long a worker that said it saw the pause (it is reading back where it stands and giving the GPU back) may take
/// to leave it: bounded, since a driver that hangs after that still holds the GPU (night2, the verifier).
const SEEN_PAUSE_LIMIT: Duration = Duration::from_secs(60);
/// How long a worker that already freed the GPU (`Event::Pausing`) may take to finish writing its checkpoint and exit.
const WRITING_PAUSE_LIMIT: Duration = Duration::from_secs(120);
/// How long a worker may linger after emitting `Event::Paused` before being reaped.
const EXIT_PAUSE_LIMIT: Duration = Duration::from_secs(15);
/// How long a discrete-GPU reconstruction may make zero progress while VRChat runs in VR (governor starved at 0% GPU)
/// before pausing itself to release its RAM and VRAM back to VRChat.
pub(super) const VR_STALL_PAUSE: Duration = Duration::from_secs(60);

/// Whether a worker asked to pause `asked` ago, that said it saw it `seen` ago, has stayed on the GPU too long.
pub(super) fn pause_overdue(asked: Duration, seen: Option<Duration>) -> bool {
    match seen {
        Some(seen) => seen > SEEN_PAUSE_LIMIT,
        None => asked > PAUSE_LIMIT,
    }
}

/// Whether a worker that already left the GPU (`freed_for`) or emitted `Paused` (`paused_for`) has lingered too long.
pub(super) fn post_pause_overdue(freed_for: Option<Duration>, paused_for: Option<Duration>) -> bool {
    paused_for.is_some_and(|d| d > EXIT_PAUSE_LIMIT) || freed_for.is_some_and(|d| d > WRITING_PAUSE_LIMIT)
}

/// Whether a discrete-GPU reconstruction running in VR has been starved of GPU headroom long enough to pause and free RAM/VRAM.
pub(super) fn vr_stall_overdue(integrated: bool, told: bool, vr_active: bool, since_progress: Duration) -> bool {
    !integrated && !told && vr_active && since_progress >= VR_STALL_PAUSE
}
/// How long quitting waits for a running reconstruction's checkpoint.
pub(super) const QUIT_PAUSE_LIMIT: Duration = Duration::from_secs(10);

/// How long the headset stays off before reconstructions held for VRChat start.
pub(super) const HEADSET_BREAK: Duration = Duration::from_secs(60);


/// Its finished view was made on another of the person's computers (batch 1236).
fn made_there(dir: &Path) -> bool {
    orbiters_core::reconstruction::read_report(dir).is_some_and(|r| r.made_on.is_some())
}

/// Its first picture came from another of the person's computers, which still makes the view.
fn first_from_there(dir: &Path) -> bool {
    use orbiters_core::reconstruction as rec;
    let told = std::fs::read(rec::first_dir(dir).join(rec::FIRST_FILE)).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
    told.is_some_and(|v| v["remote_job"].is_string())
}

impl Controller {
    /// Sends a session's splats to the Unity editor that runs Mixer (the most recently loaded one when several do).
    pub fn send_to_mixer(&self, dir: PathBuf, title: String) -> anyhow::Result<()> {
        if bundle::read_manifest(&dir).is_err() || orbiters_core::reconstruction::read_report(&dir).is_none() {
            anyhow::bail!("{}", tr("This session has no reconstruction to send."));
        }
        let editors = crate::mixer_inbox::endpoints(&orbiters_core::paths::mixer_inbox_dir(), crate::mixer_inbox::process_alive);
        let Some(editor) = editors.first() else {
            anyhow::bail!("{}", tr("Open your Unity project with Mixer to send the splats to it."));
        };
        // Mixer reads the PLY itself: an edited capture goes as a copy holding only the splats its 3D view keeps.
        let sent = crate::mixer_inbox::session_for_mixer(&dir, &crate::mixer_inbox::exports_dir())?;
        crate::mixer_inbox::send_splats(editor, &sent, &title)?;
        let project = if editor.project_name.is_empty() { "Unity".to_string() } else { editor.project_name.clone() };
        let text = if sent != dir {
            tr!("Sent to Mixer in {project}, without the splats hidden or deleted in its 3D view: the splats appear in its open scene.", project = project)
        } else {
            tr!("Sent to Mixer in {project}: the splats appear in its open scene.", project = project)
        };
        self.notify(NoticeKind::Success, text);
        Ok(())
    }

    /// Trains splats from a session: now when nothing runs and nothing records, else once its turn comes.
    pub fn reconstruct(self: &Shared, dir: PathBuf) -> anyhow::Result<()> {
        // Splat edits name splats of the result they were made on, so a finished run replaces them with it; every press
        // that can lose them asks first (pages::reconstruct_again).
        // Where that is clearly faster, on another of the person's computers (batch 1236): its card says so.
        if self.make_fastest(dir, true)? == make_where::Goes::Waits {
            self.notify(NoticeKind::Info, tr!("Waiting its turn: the reconstruction starts {when}.", when = tr(self.reconstruction_waits_for())));
        }
        Ok(())
    }

    /// What a waiting reconstruction waits for, as the end of "it starts …".
    pub(crate) fn reconstruction_waits_for(&self) -> &'static str {
        if self.is_capturing() {
            mark("after the capture")
        } else if self.reconstruction.locked().is_some() {
            mark("after the ones before it")
        } else {
            mark("once VRChat closes or the headset has been off a minute")
        }
    }

    /// A game is about to start: nothing takes the graphics card from it until then.
    pub(super) fn held_for_a_start(&self) -> bool {
        self.reconstructions_held_until.locked().is_some_and(|until| until > Instant::now())
    }

    /// The game left a run nothing of the graphics card for a minute: they all wait for the end of VR.
    pub(super) fn held_by_a_stall(&self) -> bool {
        if !self.vr_stall_held.load(Ordering::Relaxed) {
            return false;
        }
        let playing = {
            let s = self.snapshot.locked();
            s.vrchat.runs_here() && s.steamvr.running
        };
        if playing && !self.headset_on_break() {
            return true;
        }
        self.vr_stall_held.store(false, Ordering::Relaxed);
        false
    }

    /// Reconstructions wait for VRChat to close (settings' `reconstruct_while_playing`), or for a break: the headset off
    /// for a minute. One the person chose a moment for goes by that ([`Self::held`]).
    pub(super) fn held_for_vrchat(&self) -> bool {
        if self.held_for_a_start() {
            return true;
        }
        // The FPS booster's step 2. Headset off for a minute is a break here too: nothing has to wait through it.
        if self.booster.holds_reconstructions() && !self.headset_on_break() {
            return true;
        }
        if self.held_by_a_stall() {
            return true;
        }
        let runs_here = self.snapshot.locked().vrchat.runs_here();
        self.settings().reconstruct_while_playing == WhilePlaying::AfterVrchat && runs_here && !self.headset_on_break()
    }

    /// Whether a run of `dir` belongs on the integrated GPU now: beside VRChat when the settings say so. For another computer's (batch 1236)
    /// VR without VRChat counts too, as for all it does here ([`Self::playing`]); the person's own runs go by what the setting says, VRChat.
    fn on_integrated(&self, dir: &Path) -> bool {
        let vrchat = self.snapshot.locked().vrchat.runs_here();
        self.settings().reconstruct_while_playing == WhilePlaying::IntegratedGpu && (vrchat || self.borrowed(dir) && self.in_vr())
    }

    /// The person's own VRChat runs on this Mac, through the engine (elsewhere its process is seen).
    #[cfg(not(target_os = "macos"))]
    pub(crate) fn own_game(&self) -> bool {
        false
    }

    /// Whether VRChat runs on this very Mac, through the engine: what looks at the Mac now and then does so less often beside it
    /// (its CPU, its GPU and N4N0 share one budget of power and heat, docs/mac-performance.md).
    pub(crate) fn game_on_this_mac(&self) -> bool {
        !orbiters_core::osc::VRCHAT_RUNS_HERE && matches!(self.snapshot.locked().launcher.game, orbiters_core::launcher::Game::Running(_))
    }

    /// VRChat started or closed. A run goes where the setting has it beside VRChat (pausing, and going on there) and those
    /// held for VRChat start once it closes.
    pub(crate) fn vrchat_changed(self: &Shared, running: bool) {
        // At once: the watchers' next look would come seconds into the game.
        if running {
            crate::upload_prep::pause_if(self.preparing_waits());
        }
        if !running {
            self.vr_stall_held.store(false, Ordering::Relaxed);
        }
        self.follow_while_playing();
        if !running {
            self.next_reconstruction();
        }
    }

    /// A run under way goes where settings' `reconstruct_while_playing` has it as things stand: pausing costs nothing now,
    /// so it never stays on a GPU that is not its to use. Held for VRChat, it pauses until VRChat closes or the next
    /// break, whenever it started; on the wrong GPU, it goes on on the right one (the worker's state fits both).
    pub(super) fn follow_while_playing(self: &Shared) {
        if self.improving().is_some() {
            if self.snapshot.locked().vrchat.running {
                self.stop_improving();
            }
            return;
        }
        let Some((integrated, dir)) = self.reconstruction.locked().as_ref().filter(|r| !r.told).map(|r| (r.integrated, r.dir.clone())) else { return };
        let playing_there = self.on_integrated(&dir);
        let after_vr = self.snapshot.locked().chosen_when(&dir) == Some(crate::state::MakeWhen::AfterVr);
        let says = if after_vr && self.in_vr() {
            Some(tr("This 3D view is made once you leave VR: it continues from where it was then, or once the headset has been off a minute."))
        } else if self.held(&dir) {
            Some(tr("VRChat is running: the reconstruction is paused. It continues from where it was once VRChat closes or the headset has been off a minute."))
        } else if integrated && !playing_there {
            Some(tr("The reconstruction continues from where it was on the graphics card."))
        } else if !integrated && playing_there {
            Some(tr("VRChat started: the reconstruction continues from where it was on the integrated GPU."))
        } else {
            None
        };
        if let Some(says) = says {
            if self.pause_reconstruction() {
                self.say_of(&dir, NoticeKind::Info, says);
            }
        }
    }

    /// The latest lines the workers logged.
    pub(crate) fn worker_log_lines(&self) -> Vec<String> {
        self.worker_log()
    }

    /// A capture is starting. Training takes the whole GPU: the game and the recording come first; the run goes on once they
    /// are done (paused once the state says capturing, so the worker's exit does not start it again). The capture waits for
    /// none of this: the worker is asked, and frees the GPU in about a third of a second on its own.
    pub(crate) fn capture_takes_the_gpu(&self) {
        crate::upload_prep::pause();
        let dir = self.running_reconstruction();
        let improving = self.improving().is_some();
        if self.pause_reconstruction() && !improving {
            self.say_of(&dir.unwrap_or_default(), NoticeKind::Info, tr("Reconstruction paused: a capture started. It continues from where it was when the capture ends."));
        }
    }

    /// Asks the running reconstruction to pause: it leaves the GPU and writes where it stands
    /// (orbiters_reconstruct::checkpoint), its job stays on show with its progress, and it is the first in line. Whether
    /// this paused one (not one already pausing, or one whose end was told).
    pub(crate) fn pause_reconstruction(&self) -> bool {
        self.pause_matching(None)
    }

    pub(super) fn pause_matching(&self, only: Option<&Path>) -> bool {
        let dir = {
            let mut guard = self.reconstruction.locked();
            let Some(r) = guard.as_mut().filter(|r| !r.told && only.is_none_or(|d| d == r.dir)) else { return false };
            r.told = true;
            r.pausing = Some(Instant::now());
            let dir = r.dir.clone();
            if !r.improve {
                self.change_queue(|q| {
                    q.retain(|d| *d != dir);
                    q.push_front(dir.clone());
                });
            }
            if let Err(e) = r.handle.pause() {
                // It has gone or is going by itself: its exit keeps it first in line.
                log_warn!("could not ask the reconstruction to pause: {e}", e = e);
                r.handle.cancel();
            }
            dir
        };
        self.update(|s| {
            if let Some(j) = s.reconstruction.as_mut().filter(|j| j.session_dir == dir) {
                j.floor = super::reconstruction_overall_progress(j);
                j.paused = true;
                j.resuming = false;
            }
        });
        true
    }

    /// A worker that was asked to pause and stays on the GPU or lingers after freeing it is stuck: it goes, and its session
    /// goes on from its last checkpoint. Also pauses a discrete-GPU run that makes zero progress while VRChat saturates the
    /// GPU in VR, freeing its multi-GB RAM and VRAM immediately. Called by the watchers every second.
    pub(super) fn check_pausing(self: &Shared) {
        let vr_active = {
            let s = self.snapshot.locked();
            s.vrchat.runs_here() && s.steamvr.running && !self.headset_on_break()
        };
        if !vr_active && self.vr_stall_held.swap(false, Ordering::Relaxed) {
            self.next_reconstruction();
        }
        let mut vr_stalled = false;
        {
            let mut guard = self.reconstruction.locked();
            if let Some(r) = guard.as_mut() {
                if !r.freed && r.pausing.is_some_and(|t| pause_overdue(t.elapsed(), r.seen.map(|s| s.elapsed()))) {
                    log_warn!("the reconstruction did not leave the GPU in time after it was asked to pause (seen: {}): it was stopped", r.seen.is_some());
                    r.freed = true;
                    r.freed_at = Some(Instant::now());
                    r.handle.cancel();
                } else if r.freed && post_pause_overdue(r.freed_at.map(|t| t.elapsed()), r.paused_at.map(|t| t.elapsed())) {
                    log_warn!("the paused reconstruction lingered after leaving the GPU: it was stopped"); // i18n: not shown (a log's line)
                    r.freed_at = None;
                    r.paused_at = None;
                    r.handle.cancel();
                } else if vr_stall_overdue(r.integrated, r.told, vr_active, r.last_progress.elapsed()) {
                    vr_stalled = true;
                }
            }
        }
        if vr_stalled {
            self.vr_stall_held.store(true, Ordering::Relaxed);
            if self.pause_reconstruction() {
                log_info!("reconstruction paused after {} s without progress in VR to release GPU memory and RAM", VR_STALL_PAUSE.as_secs()); // i18n: not shown (a log's line)
                self.notify(NoticeKind::Info, tr("VRChat is running: the reconstruction is paused. It continues from where it was once VRChat closes or the headset has been off a minute."));
            }
        }
    }

    /// What the app was closed on: sessions a checkpoint says were paused go on, the one that stood first on show as
    /// paused, and those whose upload files were being prepared are prepared. Walks the library: off the interface thread.
    pub(crate) fn go_on_with_paused(self: &Shared) {
        let root = self.settings().sessions_dir;
        let sync = self.settings().devices.sync;
        let mut paused: Vec<(std::time::SystemTime, PathBuf, orbiters_reconstruct::checkpoint::Header)> = Vec::new();
        for session in list_sessions(&root) {
            if crate::upload_prep::has_partial(&session.dir) {
                crate::upload_prep::queue(session.dir.clone());
            }
            // A first picture whose run left nothing to go on from (the app itself stopped while it ran): no picture to
            // sharpen. One with a checkpoint goes on below and keeps it. One another computer sent is the link's, which goes on with it or
            // puts it away itself.
            if !(sync && first_from_there(&session.dir)) && !orbiters_reconstruct::checkpoint::exists(&session.dir) && session.dir.join(orbiters_core::reconstruction::FIRST_DIR).exists() && self.running_reconstruction().as_ref() != Some(&session.dir) {
                orbiters_reconstruct::checkpoint::discard_first(&session.dir);
            }
            // (More training goes on the next time nobody is here.)
            if let Some(header) = orbiters_reconstruct::checkpoint::peek(&session.dir).filter(|h| !h.improves()) {
                let modified = std::fs::metadata(orbiters_reconstruct::checkpoint::file(&session.dir)).and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
                paused.push((modified, session.dir, header));
            }
        }
        // In the order they were paused.
        paused.sort_by_key(|(modified, ..)| *modified);
        let shown = paused.first().map(|(_, dir, header)| (dir.clone(), header.clone()));
        let running = self.running_reconstruction();
        self.change_queue(|q| {
            for (_, dir, _) in &paused {
                if !q.contains(dir) && running.as_ref() != Some(dir) {
                    q.push_back(dir.clone());
                }
            }
        });
        self.go_on_after_vr();
        if let Some((dir, header)) = shown {
            self.update(|s| {
                if s.reconstruction.is_none() {
                    let mut job = ReconstructionJob::new(dir.clone(), false);
                    job.at(header.iteration, header.iterations, header.gaussians, header.psnr, header.seconds);
                    job.stage = if header.trained { orbiters_core::reconstruction::Stage::Saving } else { orbiters_core::reconstruction::Stage::Training };
                    job.floor = super::reconstruction_overall_progress(&job);
                    job.first = orbiters_core::reconstruction::read_first(&dir).is_some();
                    job.paused = true;
                    s.reconstruction = Some(job);
                }
            });
        }
        self.next_reconstruction();
    }

    /// Starts the reconstruction worker on a session (one at a time, never during a capture).
    fn start_reconstruction(self: &Shared, dir: PathBuf) -> anyhow::Result<()> {
        self.start_run(dir, false)
    }

    /// More training of `dir`'s finished result (super::improve_ctl).
    pub(super) fn start_improving(self: &Shared, dir: PathBuf) -> anyhow::Result<()> {
        self.start_run(dir, true)
    }

    fn start_run(self: &Shared, dir: PathBuf, improve: bool) -> anyhow::Result<()> {
        let root = self.settings().sessions_dir;
        if (!inside(&root, &dir) && !self.borrowed(&dir)) || !dir.join("manifest.json").is_file() {
            anyhow::bail!("{}", tr("Only sessions inside the sessions folder can be reconstructed."));
        }
        if orbiters_core::bundle::read_manifest(&dir).is_ok_and(|m| m.stats.frames > 0 && m.stats.keyframes == 0) {
            anyhow::bail!("{}", tr("This recording has no keyframes: its frames came without the capture strip, so there is nothing to reconstruct."));
        }
        // Checked and registered (below, in the snapshot) under the admission lock Quick clean takes too (review C11).
        let admitted = cleanup::admission();
        self.ensure_frames_kept(&dir, &admitted)?;
        if self.is_capturing() {
            anyhow::bail!("{}", tr("Finish the capture first: reconstruction takes the whole GPU."));
        }
        let integrated = self.on_integrated(&dir);
        let mut guard = self.reconstruction.locked();
        if guard.is_some() {
            anyhow::bail!("{}", tr("A reconstruction is already running."));
        }
        crate::upload_prep::forget(&dir);
        crate::upload_prep::pause();
        let on_event = {
            let ctl = self.clone();
            move |e| ctl.on_reconstruct_event(e)
        };
        let on_log = {
            let ctl = self.clone();
            move |line: String| {
                let mut log = ctl.worker_log.locked();
                log.push_back(format!("reconstruct: {line}"));
                while log.len() > 400 {
                    log.pop_front();
                }
            }
        };
        let on_exit = {
            let ctl = self.clone();
            move || ctl.on_reconstruct_exit()
        };
        // A paused run keeps what it shows until its worker says otherwise.
        self.update(|s| match s.reconstruction.as_mut().filter(|j| j.session_dir == dir && j.paused) {
            Some(j) => {
                j.paused = false;
                j.resuming = true;
                j.integrated = integrated;
            }
            None => {
                let mut job = ReconstructionJob::new(dir.clone(), integrated);
                job.first = orbiters_core::reconstruction::read_first(&dir).is_some();
                job.improve = improve;
                s.reconstruction = Some(job);
            }
        });
        drop(admitted);
        match ReconstructHandle::spawn(&dir, integrated, improve, on_event, on_log, on_exit) {
            Ok(handle) => {
                *guard = Some(Reconstruction {
                    handle,
                    dir,
                    told: false,
                    integrated,
                    pausing: None,
                    seen: None,
                    freed: false,
                    freed_at: None,
                    paused_at: None,
                    last_progress: Instant::now(),
                    stopped: false,
                    improve,
                });
                Ok(())
            }
            Err(e) => {
                self.update(|s| s.reconstruction = None);
                Err(e)
            }
        }
    }

    /// The session being reconstructed.
    pub(crate) fn running_reconstruction(&self) -> Option<PathBuf> {
        self.reconstruction.locked().as_ref().map(|r| r.dir.clone())
    }

    /// Says how the run of `dir` goes, unless it is one made here for another computer: that one says it, and nothing pops up in a game here.
    fn say_of(&self, dir: &Path, kind: NoticeKind, text: impl Into<String>) {
        if !self.borrowed(dir) {
            self.notify(kind, text);
        }
    }

    /// Whether `dir` is a session whose frames are there to make a 3D view from.
    pub(super) fn can_reconstruct(&self, dir: &Path) -> anyhow::Result<()> {
        if !inside(&self.settings().sessions_dir, dir) || !dir.join("manifest.json").is_file() {
            anyhow::bail!("{}", tr("Only sessions inside the sessions folder can be reconstructed."));
        }
        self.ensure_frames_kept(dir, &cleanup::admission())
    }

    /// Reconstructs `dir` after the sessions already waiting (now when nothing runs and nothing records). Whether it
    /// has to wait.
    pub fn queue_reconstruction(self: &Shared, dir: PathBuf) -> anyhow::Result<bool> {
        let root = self.settings().sessions_dir;
        if !inside(&root, &dir) || !dir.join("manifest.json").is_file() {
            anyhow::bail!("{}", tr("Only sessions inside the sessions folder can be reconstructed."));
        }
        // Checked and registered in the queue under the admission lock Quick clean takes too (review C11).
        let admitted = cleanup::admission();
        self.ensure_frames_kept(&dir, &admitted)?;
        // More training gives way to what the person asks for, of the same capture too.
        let improving = self.improving().is_some();
        let running = self.running_reconstruction().filter(|_| !improving);
        self.change_queue(|q| {
            if !q.contains(&dir) && running.as_ref() != Some(&dir) {
                q.push_back(dir.clone());
            }
        });
        drop(admitted);
        if improving {
            self.stop_improving();
            return Ok(true);
        }
        self.next_reconstruction();
        Ok(self.running_reconstruction().as_ref() != Some(&dir))
    }

    /// Takes a session off the waiting list, or off the other computer that makes it; what a pause kept of it goes too: it was asked not to go on.
    pub fn unqueue_reconstruction(self: &Shared, dir: &Path) {
        if self.stop_lent(dir) {
            return;
        }
        self.call_back(dir);
        self.leave_the_line(dir);
    }

    pub(super) fn leave_the_line(self: &Shared, dir: &Path) {
        self.change_queue(|q| q.retain(|d| d != dir));
        self.choose_when(dir, None);
        self.forget_paused(dir);
    }

    /// A paused run of `dir` is over: no job on show, no checkpoint.
    fn forget_paused(self: &Shared, dir: &Path) {
        self.update(|s| {
            if s.reconstruction.as_ref().is_some_and(|j| j.session_dir == dir && j.paused) {
                s.reconstruction = None;
            }
        });
        if self.running_reconstruction().as_deref() != Some(dir) {
            orbiters_reconstruct::checkpoint::discard(dir);
        }
    }

    /// Changes the waiting list and shows it.
    pub(super) fn change_queue<R>(&self, f: impl FnOnce(&mut VecDeque<PathBuf>) -> R) -> R {
        let mut queue = self.reconstruct_queue.locked();
        let r = f(&mut queue);
        let waiting: Vec<PathBuf> = queue.iter().cloned().collect();
        drop(queue);
        self.update(|s| {
            s.reconstruct_queue.set(waiting);
        });
        r
    }

    /// Starts the first waiting session that nothing holds (VRChat, or the moment chosen for it), when nothing runs and nothing records.
    pub(crate) fn next_reconstruction(self: &Shared) {
        loop {
            if self.quitting.load(Ordering::Relaxed) || self.is_capturing() || self.reconstruction.locked().is_some() {
                return;
            }
            let waiting: Vec<PathBuf> = self.reconstruct_queue.locked().iter().cloned().collect();
            let Some(dir) = waiting.iter().find(|dir| !self.held(dir)).cloned() else {
                if waiting.is_empty() && !self.held_for_vrchat() {
                    self.next_upload_prep();
                }
                return;
            };
            // Taken by one thread alone.
            let took = self.change_queue(|q| {
                let at = q.iter().position(|d| *d == dir);
                at.and_then(|at| q.remove(at)).is_some()
            });
            if !took {
                continue;
            }
            match self.start_reconstruction(dir.clone()) {
                Ok(()) => return,
                Err(e) => {
                    let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    self.say_of(&dir, NoticeKind::Error, tr!("{name} was not reconstructed: {error}", name = name, error = e));
                    self.choose_when(&dir, None);
                    self.forget_paused(&dir);
                }
            }
        }
    }

    /// Stops the reconstruction on show, running or paused; the session keeps its previous result, and what the run had
    /// done goes (stopping still means stopping). Returns whether there was one.
    pub fn stop_reconstruction(self: &Shared) -> bool {
        {
            let mut guard = self.reconstruction.locked();
            if let Some(r) = guard.as_mut() {
                r.told = true;
                r.stopped = true;
                r.pausing = None;
                let dir = r.dir.clone();
                if self.borrowed(&dir) {
                    *self.borrowed_stop.locked() = Some(dir.clone());
                }
                // Its exit deletes what it leaves, once nothing is writing it.
                self.change_queue(|q| q.retain(|d| *d != dir));
                r.handle.cancel();
                return true;
            }
        }
        let paused = self.snapshot.locked().reconstruction.as_ref().filter(|j| j.paused).map(|j| j.session_dir.clone());
        let Some(dir) = paused else { return false };
        self.unqueue_reconstruction(&dir);
        self.next_reconstruction();
        true
    }

    pub(super) fn on_reconstruct_event(self: &Shared, e: ReconstructEvent) {
        match e {
            ReconstructEvent::Stage { stage, progress } => {
                if let Some(r) = self.reconstruction.locked().as_mut() {
                    r.last_progress = Instant::now();
                }
                let mut over = false;
                self.update(|s| {
                    if let Some(j) = s.reconstruction.as_mut() {
                        // Seeding only happens from the start: what it was to go on from could not be used.
                        if stage == orbiters_core::reconstruction::Stage::Seeding && j.floor > 0.0 {
                            over = j.iteration > 0;
                            j.floor = 0.0;
                            j.at(0, j.iterations, 0, None, 0.0);
                            j.psnr = None;
                        }
                        j.stage = stage;
                        j.progress = progress;
                        if stage != orbiters_core::reconstruction::Stage::Loading {
                            j.resuming = false;
                        }
                    }
                });
                if over {
                    self.say_of(&self.running_reconstruction().unwrap_or_default(), NoticeKind::Info, tr("The paused reconstruction could not continue from where it was (N4N0 was updated, or its file was damaged): it starts over."));
                }
            }
            ReconstructEvent::Resumed { iteration, iterations, gaussians, psnr, seconds } => {
                if let Some(r) = self.reconstruction.locked().as_mut() {
                    r.last_progress = Instant::now();
                }
                self.update(|s| {
                    if let Some(j) = s.reconstruction.as_mut() {
                        j.at(iteration, iterations, gaussians, psnr, seconds);
                        let kept = 0.06 + 0.92 * j.progress;
                        j.floor = j.floor.max(kept);
                        j.resuming = true;
                    }
                });
            }
            // It saw the pause: it has longer (bounded) to read back and give the GPU back.
            ReconstructEvent::PauseSeen => {
                if let Some(r) = self.reconstruction.locked().as_mut() {
                    r.seen = Some(Instant::now());
                }
            }
            // Off the GPU; only its file is left, bounded so a hung writer cannot hold RAM forever.
            ReconstructEvent::Pausing => {
                if let Some(r) = self.reconstruction.locked().as_mut() {
                    r.freed = true;
                    r.freed_at.get_or_insert_with(Instant::now);
                }
            }
            ReconstructEvent::Paused { kept, message } => {
                if let Some(r) = self.reconstruction.locked().as_mut() {
                    r.freed = true;
                    let now = Instant::now();
                    r.freed_at.get_or_insert(now);
                    r.paused_at.get_or_insert(now);
                }
                if !kept {
                    // Nothing to go on from: what it shows starts over with it.
                    self.update(|s| {
                        if let Some(j) = s.reconstruction.as_mut() {
                            j.floor = 0.0;
                            j.at(0, j.iterations, 0, None, 0.0);
                        }
                    });
                }
                if let Some(message) = message.filter(|_| !self.running_reconstruction().is_some_and(|d| self.borrowed(&d))) {
                    let text = if kept {
                        tr!("The reconstruction's progress could not be kept ({message}). It continues from an earlier pause when it can.", message = message)
                    } else {
                        tr!("The reconstruction's progress could not be kept ({message}). It starts over when it can.", message = message)
                    };
                    self.say_of(&self.running_reconstruction().unwrap_or_default(), NoticeKind::Warning, text);
                }
            }
            // Its first picture is there: the capture opens in 3D while it sharpens (batch 1231).
            ReconstructEvent::FirstPicture { .. } => {
                if let Some(r) = self.reconstruction.locked().as_mut() {
                    r.last_progress = Instant::now();
                }
                self.update(|s| {
                    if let Some(j) = s.reconstruction.as_mut() {
                        j.first = true;
                    }
                });
                self.bump_library();
            }
            ReconstructEvent::Progress { iteration, iterations, gaussians, psnr, seconds, .. } => {
                if let Some(r) = self.reconstruction.locked().as_mut() {
                    r.last_progress = Instant::now();
                }
                self.update(|s| {
                    if let Some(j) = s.reconstruction.as_mut() {
                        j.iteration = iteration;
                        j.iterations = iterations;
                        j.progress = iteration as f32 / iterations.max(1) as f32;
                        j.gaussians = gaussians;
                        j.psnr = psnr.or(j.psnr);
                        j.seconds = seconds;
                    }
                });
            }
            ReconstructEvent::Done { report } => {
                self.mark_reconstruction_over();
                let discrete = self.reconstruction.locked().as_ref().is_some_and(|r| !r.integrated);
                if let Some(speed) = orbiters_device_reconstruct::measurement(&report).filter(|_| discrete && report.improved.is_none()) {
                    *self.reconstruction_speed.locked() = Some(speed);
                }
                if let Some(dir) = self.running_reconstruction().filter(|d| !self.borrowed(d)) {
                    self.finished_view(dir, &report);
                }
            }
            // More training was not better: nothing of the capture changed, and nothing is said.
            ReconstructEvent::Kept { measured } => {
                self.mark_reconstruction_over();
                log_info!("more training of a capture was not better: {:.2} dB, {:.2} dB before", measured.after, measured.before); // i18n: not shown (a log's line)
            }
            ReconstructEvent::Error { message } if self.improving().is_some() => {
                let dir = self.improving();
                self.mark_reconstruction_over();
                log_warn!("more training of a capture failed: {message}", message = message);
                if let Some(dir) = dir {
                    self.not_improved(&dir);
                }
            }
            ReconstructEvent::Error { message } => {
                if let Some(session) = self.snapshot.locked().reconstruction.as_ref().map(|job| job.session_dir.clone()) {
                    self.reconstruction_failures.locked().insert(session, message.clone());
                }
                self.mark_reconstruction_over();
                // A closed list of reasons: the worker's message itself may name folders, worlds and captures.
                orbiters_core::diagnostics::event("reconstruction failed", &[orbiters_core::diagnostics::Fact::word("reason", orbiters_core::diagnostics::reconstruction_reason(&message))]); // i18n: not shown (a diagnostics event, masked)
                self.say_of(&self.running_reconstruction().unwrap_or_default(), NoticeKind::Error, tr!("Reconstruction failed: {message}", message = message));
            }
        }
    }

    pub(super) fn finished_view(self: &Shared, dir: PathBuf, report: &orbiters_core::reconstruction::Report) {
        bundle::forget_sizes(&dir);
        shares::reconstructed(&dir);
        crate::upload_prep::queue(dir.clone());
        let seconds = report.seconds;
        {
            use orbiters_core::diagnostics::Fact;
            let mut facts = vec![Fact::count("splats", report.gaussians as u64), Fact::seconds("took", seconds as f64)];
            facts.extend(report.psnr_held_out.map(|p| Fact::number("dB held out", p as f64))); // i18n: not shown (a diagnostics event)
            orbiters_core::diagnostics::event("reconstruction finished", &facts); // i18n: not shown (a diagnostics event)
        } // i18n: not shown (a diagnostics event)
        let splats = orbiters_ui::format::integer(report.gaussians as f64);
        let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let text = match report.psnr_held_out {
            _ if report.improved.is_some() => {
                let m = report.improved.unwrap_or_default();
                tr!("{name} got better while you were away: {after} dB on views it never saw, {before} dB before.", name = name, after = format!("{:.1}", m.after), before = format!("{:.1}", m.before))
            }
            Some(p) => tr!("Reconstruction finished: {splats} splats, {quality} dB on views it never saw.", splats = splats, quality = format!("{p:.1}")),
            None => tr!("Reconstruction finished: {splats} splats.", splats = splats),
        };
        self.notify(NoticeKind::Success, text);
        refresh_storage(self);
        self.bump_library();
    }

    /// Which finished views' background preparation of their upload files waits now: it runs on the graphics card. A view made here goes on
    /// beside VRChat while SteamVR runs: its frame timing paces the steps (orbiters_reconstruct::governor). Without it, nothing does: the
    /// preparation of a 970k-splat capture made 17 % of a stand-in game's 90 Hz frames late at low queue priority as at
    /// normal priority (docs/capture-detail-2026-10-29.md), so it waits for VRChat to close. A view made on another computer waits for the end
    /// of the game and of VR ([`Self::made_there_waits`]).
    pub(super) fn preparing_waits(&self) -> impl Fn(&Path) -> bool {
        let there = self.made_there_waits();
        let here = {
            let s = self.snapshot.locked();
            s.game_here() && !s.steamvr.running
        };
        move |dir| if made_there(dir) { there } else { here }
    }

    /// Whether `dir`'s upload files are not made ahead of its share now: made on another computer, beside a game here.
    pub(super) fn not_ahead(&self, dir: &Path) -> bool {
        self.made_there_waits() && made_there(dir)
    }

    /// The person plays here: "made there, your game keeps its FPS" (batch 1236) is as true of what comes after a view made on
    /// another computer. A minute without the headset is a break here too.
    fn made_there_waits(&self) -> bool {
        self.playing() && !self.headset_on_break()
    }

    /// Whether what was made on another computer has to stop now (true) or may go on (false): once, when that changes.
    pub(super) fn preparing_turn(&self) -> Option<bool> {
        let waits = self.made_there_waits();
        (self.preparing_waited.swap(waits, Ordering::Relaxed) != waits).then_some(waits)
    }

    /// The watchers' look: the preparation of a view made on another computer stops when a game or VR starts, and what waits goes on once it is over.
    pub(super) fn follow_preparing(self: &Shared) {
        match self.preparing_turn() {
            Some(true) => crate::upload_prep::pause_if(self.preparing_waits()),
            Some(false) => self.next_reconstruction(),
            None => {}
        }
    }

    /// Prepares the next session that does not wait ([`Self::preparing_waits`]) for its upload files in the background (crate::upload_prep),
    /// on the integrated GPU while VRChat runs when reconstructions train there; its exit looks for the next work. A share asked for now
    /// prepares at once.
    pub(super) fn next_upload_prep(self: &Shared) {
        if self.booster.holds_preparing() || self.quitting.load(Ordering::Relaxed) {
            return;
        }
        let vrchat = self.snapshot.locked().vrchat.runs_here();
        let integrated = self.settings().reconstruct_while_playing == WhilePlaying::IntegratedGpu && vrchat;
        let log = self.clone();
        let next = self.clone();
        let started = crate::upload_prep::start_next(
            self.preparing_waits(),
            integrated,
            move |line| {
                let mut log = log.worker_log.locked();
                log.push_back(format!("prepare upload: {line}")); // i18n: not shown
                while log.len() > 400 {
                    log.pop_front();
                }
            },
            move || next.next_reconstruction(),
        );
        if let Err(e) = started {
            log_warn!("could not start preparing an upload in the background: {e:#}", e = e);
        }
    }

    /// It finished or failed, also if a pause was asked too late for it: nothing of it waits any more.
    fn mark_reconstruction_over(&self) {
        let over = {
            let mut guard = self.reconstruction.locked();
            guard.as_mut().map(|r| {
                r.told = true;
                r.pausing = None;
                let dir = r.dir.clone();
                self.change_queue(|q| q.retain(|d| *d != dir));
                dir
            })
        };
        if let Some(dir) = over {
            self.choose_when(&dir, None);
        }
    }

    pub(super) fn on_reconstruct_exit(self: &Shared) {
        let ended = self.reconstruction.locked().take();
        let mut keep_on_show = false;
        if let Some(mut r) = ended {
            if r.improve && (r.stopped || !r.told) {
                let code = r.handle.ended().unwrap_or(-1);
                log_warn!("more training of a capture was stopped (by hand: {}, exit code {code}): it is not tried again for this result", r.stopped, code = code); // i18n: not shown (a log's line)
                self.not_improved(&r.dir);
            } else if !r.told {
                let code = f64::from(r.handle.ended().unwrap_or(-1));
                orbiters_core::diagnostics::event("reconstruction: the worker stopped unexpectedly", &[orbiters_core::diagnostics::Fact::number("exit code", code)]); // i18n: not shown (a diagnostics event)
                self.say_of(&r.dir, NoticeKind::Error, tr("The reconstruction worker stopped unexpectedly."));
            }
            // Stopped, or crashed (what it would go on from may be why): the next run starts over.
            if r.stopped || !r.told {
                orbiters_reconstruct::checkpoint::discard(&r.dir);
                self.choose_when(&r.dir, None);
            }
            keep_on_show = r.pausing.is_some() && !r.improve;
            // Its first picture stays only while the run is paused (it goes on to the final one): a run that failed has no
            // picture to sharpen, and says so with its error (batch 1231).
            if !keep_on_show && orbiters_core::reconstruction::read_report(&r.dir).is_none() {
                orbiters_reconstruct::checkpoint::discard_first(&r.dir);
                self.bump_library();
            }
        }
        if !keep_on_show {
            self.update(|s| s.reconstruction = None);
        }
        // A cancelled run may leave its partial folder behind: the next run clears it.
        self.next_reconstruction();
    }

    /// A session reconstructs from its frames: not one whose capture files were deleted, nor one being cleaned up or whose
    /// recording Quick clean is freeing (`held`: the admission lock's list, [`cleanup::admission`]).
    fn ensure_frames_kept(&self, dir: &Path, held: &[PathBuf]) -> anyhow::Result<()> {
        anyhow::ensure!(!self.cleaning(dir) && !cleanup::reserved_in(held, dir), "{}", tr("Its capture files are being deleted."));
        anyhow::ensure!(
            !(orbiters_core::cleanup::trimmed(dir) && orbiters_core::cleanup::has_view(dir)),
            "{}",
            tr("Only its 3D view is kept: its capture files were deleted.")
        );
        Ok(())
    }

    /// Moves a session folder to the recycle bin (only folders inside the sessions folder with a manifest).
    pub fn trash_session(self: &Shared, dir: &Path) -> anyhow::Result<()> {
        let root = self.settings().sessions_dir;
        self.trash_session_in(&root, dir)
    }

    /// [`Controller::trash_session`] of a session of the library `root` (the one it was asked for: a Trash waiting behind
    /// a link's other file work is judged against the library it was sent for, not one switched to since).
    pub fn trash_session_in(self: &Shared, root: &Path, dir: &Path) -> anyhow::Result<()> {
        if !inside(root, dir) || !dir.join("manifest.json").is_file() {
            anyhow::bail!("{}", tr("Only session folders inside the sessions folder can be removed."));
        }
        anyhow::ensure!(!self.cleaning(dir) && !cleanup::reserved_in(&cleanup::admission(), dir), "{}", tr("This session is being cleaned up: try again once that is done."));
        // Waiting or paused, it no longer goes on.
        self.unqueue_reconstruction(dir);
        // On its way to another computer, its files are being read: that ends first.
        let since = Instant::now();
        while self.view().away(dir).is_some() && since.elapsed() < Duration::from_secs(3) {
            std::thread::sleep(Duration::from_millis(50));
        }
        move_to_bin(dir)?;
        refresh_storage(self);
        self.bump_library();
        Ok(())
    }
}
