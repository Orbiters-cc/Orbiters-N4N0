//! Ordered settings mutation, debounced persistence writer, environment switching, and calibration loading.

use super::*;

/// The settings are written once they stopped changing for this long (a slider dragged, the avatar's radial moving).
pub(super) const SAVE_QUIET: Duration = Duration::from_millis(250);
/// The last flush tries this many times, this far apart, before it says the settings could not be written.
pub(super) const SAVE_TRIES: u32 = 3;
pub(super) const SAVE_RETRY: Duration = Duration::from_millis(200);


/// `calibration.json` in the config folder: the latest calibration, kept across restarts.
/// A change of the settings, made and not acted on yet.
pub(super) struct SettingsChange {
    previous: orbiters_core::slice::Slice<Settings>,
    settings: orbiters_core::slice::Slice<Settings>,
    echo: bool,
    /// What the camera's Translate tile does with VRChat's camera after this change ([`camera_translate::CameraTranslate::settle`]).
    camera_step: Option<camera_translate::Step>,
}

/// The changes of the settings waiting to be acted on, in the order they were made, by one thread at a time.
#[derive(Default)]
pub(super) struct SettingsChanges {
    waiting: VecDeque<SettingsChange>,
    acting: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct StoredCalibration {
    pub(super) utc_ms: u64,
    pub(super) calibration: Calibration,
}

pub(super) fn calibration_file() -> PathBuf {
    orbiters_core::paths::config_dir().join("calibration.json")
}

/// Talks to Orbiters' development environment (the server on this computer, its account and update feed) or to
/// orbiters.cc, as the settings' Development environment switch says, whatever the Unity tools are set to.
pub fn use_environment(development: bool) {
    follow_environment(development);
}

/// [`use_environment`] for any process of the app, each time it learns the settings (orbiters_core's
/// `follow_environment`): returns whether the environment changed for this process (true the first time).
pub fn follow_environment(development: bool) -> bool {
    orbiters_update::set_development(development);
    orbiters_core::account::follow_environment(development)
}

/// The calibration kept; one that cannot be read is kept beside (`calibration.json.bad-<time>`) before the next
/// calibration replaces it. Tests read none (the person's config folder stays out of them).
pub(super) fn read_calibration() -> Option<StoredCalibration> {
    if cfg!(test) {
        return None;
    }
    let path = calibration_file();
    let text = match orbiters_core::read_text(&path) {
        Ok(text) => text?,
        Err(e) => {
            log_warn!("calibration: {}: {e}", path.display(), e = e);
            return None;
        }
    };
    match serde_json::from_str(text.strip_prefix('\u{feff}').unwrap_or(&text)) {
        Ok(stored) => Some(stored),
        Err(e) => {
            log_warn!("calibration: {}: {e}; kept as {:?}", path.display(), orbiters_core::keep_aside(&path), e = e);
            None
        }
    }
}


pub(super) fn calibration_info(stored: &StoredCalibration) -> CalibrationInfo {
    let c = &stored.calibration;
    CalibrationInfo { head_height_m: c.head_height_m, arm_span_m: c.arm_span_m, devices: c.devices.len(), utc_ms: stored.utc_ms }
}


impl Controller {
    /// Applies settings at once (the interface shows them immediately); one thread writes them a moment later.
    pub fn save_settings(self: &Shared, settings: Settings) {
        self.apply_settings(|s| *s = settings, true);
    }

    /// Changes the settings in place, read and written under one lock: two changes at once (the avatar's radial and
    /// an assistant's pin, say) both stay, where a copy changed and saved would put back what the other changed.
    pub fn update_settings(self: &Shared, f: impl FnOnce(&mut Settings)) {
        self.apply_settings(f, true);
    }

    /// The fields a window or the overlay changed (`ToService::PatchSettings`), merged into the settings as they are
    /// now ([`Settings::patched`]): its copy may lag the service's, and saving it whole would put back what changed in
    /// between. A field the settings do not have, or a value that does not fit it, is left out.
    pub fn patch_settings(self: &Shared, patch: &serde_json::Value) {
        let mut left_out = Vec::new();
        self.update_settings(|s| {
            let (patched, rejected) = s.patched(patch);
            *s = patched;
            left_out = rejected;
        });
        if !left_out.is_empty() {
            log_info!("settings from a window: {} left out", left_out.join(", "));
        }
    }

    /// Applies `f` to the settings, publishes them and queues them to be written. `echo`: a changed walk boost
    /// strength goes to the avatar's Walk boost radial (not when that radial set it: the contract has only the
    /// slider's changes sent, and the echo would fight a radial still moving).
    fn apply_settings(self: &Shared, f: impl FnOnce(&mut Settings), echo: bool) {
        let (revision, settings) = {
            let mut s = self.snapshot.locked();
            let previous = s.settings.clone();
            // A copy: whole or not at all, should `f` panic halfway.
            let mut next = previous.clone();
            f(&mut next);
            // Who turns the videos' microphone knows of it.
            next.video.microphone_told |= next.video.microphone != previous.video.microphone;
            // The camera's Translate tile and the page's Translation switch: one truth, in this same change (batch 1207).
            let camera_step = self.camera_translate.locked().settle(&previous.translate, &mut next.translate);
            if next == previous {
                return;
            }
            s.settings = next;
            // Diagnostics reports follow the person's choice at once, in every process, before anything else is sent or kept
            // (orbiters_core::diagnostics::spool's consent; a turn off or on starts a new generation).
            if previous.diagnostics != s.settings.diagnostics {
                orbiters_core::diagnostics::setting_applied(s.settings.diagnostics.enabled, s.settings.diagnostics.answered());
            }
            // The VR motion recorder follows its switch at once: turned off, nothing more is written (flight.rs).
            if previous.flight_recorder != s.settings.flight_recorder {
                crate::flight::set_wanted(s.settings.flight_recorder);
            }
            if previous.booster.level != s.settings.booster.level && s.settings.booster.level == orbiters_booster::Level::Off {
                self.booster.cancel_work();
            }
            s.storage.limit_gb = s.settings.storage_limit_gb;
            // Numbered under the lock that made the change: two changes on two threads can reach the writer in
            // either order, and the higher number is the one that holds both.
            let revision = self.settings_revision.fetch_add(1, Ordering::SeqCst) + 1;
            // With the change itself: which server this process talks to is never another than the settings say.
            if previous.development != s.settings.development {
                use_environment(s.settings.development);
            }
            self.settings_changes.locked().waiting.push_back(SettingsChange { previous, settings: s.settings.clone(), echo, camera_step });
            (revision, s.settings.clone())
        };
        self.publish();
        self.queue_save(revision, (*settings).clone());
        self.act_on_settings();
    }

    /// Acts on the changes of the settings waiting, in the order they were made: two on two threads never leave what runs as
    /// the older one had it. One made while another thread acts (or by what acting does) is acted on by that one, after it.
    fn act_on_settings(self: &Shared) {
        struct Acting<'a>(&'a Mutex<SettingsChanges>);
        impl Drop for Acting<'_> {
            fn drop(&mut self) {
                self.0.locked().acting = false;
            }
        }
        loop {
            let change = {
                let mut changes = self.settings_changes.locked();
                if changes.acting {
                    return;
                }
                let Some(change) = changes.waiting.pop_front() else { return };
                changes.acting = true;
                change
            };
            let _acting = Acting(&self.settings_changes);
            #[cfg(test)]
            let (look, changed) = (self.test_settings_acted.lock().unwrap().clone(), change.settings.clone());
            #[cfg(test)]
            look.iter().for_each(|look| look(&changed, false));
            self.settings_changed(change);
            #[cfg(test)]
            look.iter().for_each(|look| look(&changed, true));
        }
    }

    /// What a change of the settings does to what runs.
    fn settings_changed(self: &Shared, SettingsChange { previous, settings, echo, camera_step }: SettingsChange) {
        if previous.other_tools != settings.other_tools {
            self.other_tools_switched();
        }
        if previous.video.microphone != settings.video.microphone {
            self.video_microphone(settings.video.microphone);
        }
        // The camera's Translate tile pressed or stopped (batch 1206): VRChat's camera switched to Stream by Orbiters, and back.
        if camera_step.is_some() {
            log_info!("camera translation: tile {} -> {}, Translation {} -> {}, camera {:?}", previous.translate.camera, settings.translate.camera, previous.translate.enabled, settings.translate.enabled, camera_step); // i18n: not shown (diagnostics)
        }
        match camera_step {
            Some(camera_translate::Step::Acquire) => {
                let ctl = self.clone();
                std::thread::Builder::new()
                    .name("camera-translate".into()) // i18n: not shown (a thread's name)
                    .spawn(move || {
                        let switched = {
                            let _turn = ctl.camera_translate_turn.locked();
                            let values = ctl.camera_values();
                            // Stopped while VRChat was asked: nothing to switch (the Stop found nothing to put back).
                            if !ctl.with_settings(|s| s.translate.camera) {
                                log_info!("camera translation: stopped before VRChat's camera was switched"); // i18n: not shown (diagnostics)
                                return;
                            }
                            let switched = ctl.acquire_camera_stream(camera_translate::STREAM_OWNER, &values);
                            log_info!("camera translation: VRChat's camera {} (it was {:?})", if switched { "switched to Stream with Spout Stream on" } else { "said closed: not switched" }, values.iter().filter(|(p, _)| p == CAMERA_MODE || p == CAMERA_STREAMING).collect::<Vec<_>>()); // i18n: not shown (diagnostics)
                            switched
                        };
                        // Refused (VRChat says its camera is closed): the tile goes off rather than stay on with nothing to read (finding D).
                        if !switched {
                            ctl.patch_settings(&serde_json::json!({ "translate": { "camera": false } }));
                        }
                    })
                    .or_log("a thread could not be started");
            }
            Some(camera_translate::Step::Release) => {
                let _turn = self.camera_translate_turn.locked();
                self.release_camera_stream(camera_translate::STREAM_OWNER);
            }
            None => {}
        }
        if echo && previous.walk_boost.strength != settings.walk_boost.strength {
            self.n4n0.send_parameter(orbiters_contracts::n4n0::params::WALK_BOOST, rosc::OscType::Float(settings.walk_boost.strength));
        }
        if previous.language != settings.language {
            crate::language::follow(&settings);
        }
        if previous.world_performance && !settings.world_performance {
            self.performance_forget();
        }
        if previous.reconstruct_while_playing != settings.reconstruct_while_playing || previous.devices.accept_during_play != settings.devices.accept_during_play {
            // One running where the setting no longer has it pauses; those held while VRChat runs may start now.
            self.follow_while_playing();
            self.next_reconstruction();
        }
        if previous.development != settings.development {
            // The account thread reads the other server's account within half a second; the updates look there now.
            // Signed out until it is, with nothing of the last one's credential left to send anywhere.
            self.account_environment_changed();
            // What was read of worlds' feedback is the other environment's.
            self.world_feedback_environment_changed();
            // A download from the other environment's feed may not be installed any more: dropped at once (review CH-02).
            self.revalidate_ready(settings.update_channel.as_deref(), settings.development);
            self.update(|s| s.update.state = crate::state::UpdateState::Idle);
            self.update_action(crate::ipc::UpdateAction::Check);
        } else if previous.update_channel != settings.update_channel {
            // Another channel: a download that is not of it is dropped at once (a restart now would not install it either),
            // then its releases are asked.
            self.revalidate_ready(settings.update_channel.as_deref(), settings.development);
            self.update_action(crate::ipc::UpdateAction::Check);
        } else if previous.every_nightly != settings.every_nightly {
            // Every nightly, or the one offered to everyone: asked now. A build already downloaded stays good (newer).
            self.update_action(crate::ipc::UpdateAction::Check);
        }
        #[cfg(target_os = "macos")]
        if previous.osc.remote.typed != settings.osc.remote.typed {
            self.forget_mac_world();
            self.n4n0.forget_osc_peer();
        }
        let (osc_changed, sessions_changed) = (previous.osc != settings.osc, previous.sessions_dir != settings.sessions_dir);
        if sessions_changed {
            // Quick clean's captures were the last library's (review C2).
            self.quick_clean_library_moved();
        }
        if osc_changed || sessions_changed {
            let ctl = self.clone();
            orbiters_core::threads::start("settings-changed", move || {
                if osc_changed {
                    ctl.start_osc();
                }
                if sessions_changed {
                    // Upload records of the captures that moved with the library (CTL2-11 k).
                    shares::follow_moved_library(orbiters_core::account::Server::current(), &ctl.with_settings(|s| s.sessions_dir.clone()));
                    refresh_storage(&ctl);
                    ctl.bump_library();
                }
            });
        }
    }

    /// Hands the settings to the writing thread (started on first use). One writer, so saves never race; it keeps
    /// the newest of a burst (by `revision`, not by arrival) and writes it once nothing changed for [`SAVE_QUIET`].
    pub(super) fn queue_save(self: &Shared, revision: u64, settings: Settings) {
        let mut writer = self.settings_writer.locked();
        match &*writer {
            SettingsWriter::Idle => {
                let (tx, rx) = mpsc::channel::<(u64, Settings)>();
                let (mut write, written) = (self.settings_sink(), self.settings_written.clone());
                let thread = std::thread::Builder::new()
                    .name("settings-writer".into())
                    .spawn(move || write_settings_in_order(rx, SAVE_QUIET, &written, &mut write));
                match thread {
                    Ok(thread) => {
                        let _ = tx.send((revision, settings));
                        *writer = SettingsWriter::Running(tx, thread);
                    }
                    Err(e) => log_warn!("settings writer: {e}", e = e),
                }
            }
            SettingsWriter::Running(tx, _) => {
                let _ = tx.send((revision, settings));
            }
            // A change applied after the last flush (a link still talking while the app quits): written here and now,
            // under this lock, and only when it is newer than what is on disk. A second writer started then began from
            // nothing and could write an older copy over the flushed one (verify-controller, CTL-1).
            SettingsWriter::Closed => {
                if revision > self.settings_written.load(Ordering::SeqCst) && (self.settings_sink())(settings) {
                    self.settings_written.store(revision, Ordering::SeqCst);
                }
            }
        }
    }

    /// Where settings are written: the settings file, a notice when that fails (`false`). Tests keep them in memory.
    pub(super) fn settings_sink(self: &Shared) -> impl FnMut(Settings) -> bool + Send + 'static {
        #[cfg(test)]
        {
            let (writes, failing) = (self.test_settings_writes.clone(), self.test_settings_failing.clone());
            move |s: Settings| {
                // A test can make the next writes fail.
                if failing.load(Ordering::SeqCst) > 0 {
                    failing.fetch_sub(1, Ordering::SeqCst);
                    return false;
                }
                writes.lock().unwrap().push(s);
                true
            }
        }
        #[cfg(not(test))]
        {
            let ctl = Arc::downgrade(self);
            move |s: Settings| match s.save() {
                Ok(()) => true,
                Err(e) => {
                    if let Some(ctl) = ctl.upgrade() {
                        ctl.notify(NoticeKind::Error, tr!("Could not save the settings: {error}", error = e));
                    }
                    false
                }
            }
        }
    }

    /// Writes the settings still waiting, and stops the writing thread (the app quits). The slot stays closed, held
    /// through the join: nothing writes beside the last flush, and what comes after it is written by `queue_save`.
    pub(super) fn flush_settings(self: &Shared) {
        let mut writer = self.settings_writer.locked();
        if let SettingsWriter::Running(tx, thread) = std::mem::replace(&mut *writer, SettingsWriter::Closed) {
            drop(tx);
            let _ = thread.join();
        }
        // What was applied may never have reached the writer (a change stalled between applying and queueing), or its
        // write may have failed: the newest applied settings are written here, tried a few times, and a failure is
        // said (verify2-controller). Revision and settings read together under the snapshot's lock, where both change.
        let (revision, settings) = {
            let s = self.snapshot.locked();
            (self.settings_revision.load(Ordering::SeqCst), (*s.settings).clone())
        };
        if revision <= self.settings_written.load(Ordering::SeqCst) {
            return;
        }
        let mut sink = self.settings_sink();
        for attempt in 0..SAVE_TRIES {
            if sink(settings.clone()) {
                self.settings_written.store(revision, Ordering::SeqCst);
                return;
            }
            if attempt + 1 < SAVE_TRIES {
                std::thread::sleep(SAVE_RETRY);
            }
        }
        // The sink told the person each time; the log keeps it too.
        log_warn!("settings: revision {revision} could not be written before quitting", revision = revision);
    }

    /// The avatar is worn in the headset now, or no more, and who tells what its face does.
    pub fn set_avatar_in_vr(self: &Shared, worn: bool, face: crate::worn_face::FaceFrom) {
        self.update_if(|s| {
            let v = &mut s.steamvr;
            (std::mem::replace(&mut v.avatar_worn, worn) != worn) | (std::mem::replace(&mut v.avatar_face, face) != face)
        });
    }

    /// How Fast walk carries the person now, for the windows.
    pub fn set_walk_path(self: &Shared, path: crate::state::WalkPath) {
        self.update(|s| s.steamvr.walk_path = Some(path));
    }

    /// How far from their place Fast walk left the person, for the windows.
    pub fn set_walk_left(self: &Shared, metres: Option<u16>) {
        self.update_if(|s| std::mem::replace(&mut s.steamvr.walk_left, metres) != metres);
    }

    /// VR settings' calibration and drag now, for the windows.
    pub fn set_vr_space(self: &Shared, status: crate::vr_space::SpaceStatus) {
        self.update(|s| s.steamvr.space = status);
    }

    /// What a surface asks of them: numbered, so that the overlay does it once.
    pub fn ask_vr_space(self: &Shared, ask: crate::vr_space::Ask) {
        // Followed, a line-up taken off would be back at the next look around.
        if ask == crate::vr_space::Ask::Undo && self.view().settings.vr_space.follow {
            self.patch_settings(&serde_json::json!({ "vr_space": { "follow": false } }));
        }
        self.update(|s| s.steamvr.space_ask = Some((s.steamvr.space_ask.map_or(1, |(n, _)| n + 1), ask)));
    }

    /// Sets the walk boost's strength (0 to 1): the SteamVR tab's slider, or (`from_avatar`) the avatar's Walk boost
    /// radial, which is not sent its own value back.
    pub fn set_walk_boost(self: &Shared, strength: f32, from_avatar: bool) {
        let strength = if strength.is_finite() { strength.clamp(0.0, 1.0) } else { return };
        self.apply_settings(
            |s| {
                if (s.walk_boost.strength - strength).abs() >= 0.005 {
                    s.walk_boost.strength = strength;
                }
            },
            !from_avatar,
        );
    }

}

/// The settings writer's loop: waits for [`SAVE_QUIET`] of quiet after a change, then writes the newest copy it was
/// given. Newest is the highest revision, kept across writes too: a copy numbered lower than one already written (a
/// thread that applied first and queued last) is never written over it.
/// The settings writer's state: not started, running, or closed by the last flush (the app quits).
pub(super) enum SettingsWriter {
    Idle,
    Running(mpsc::Sender<(u64, Settings)>, std::thread::JoinHandle<()>),
    Closed,
}

pub(super) fn write_settings_in_order(rx: mpsc::Receiver<(u64, Settings)>, quiet: Duration, watermark: &AtomicU64, write: &mut impl FnMut(Settings) -> bool) {
    let mut written = watermark.load(Ordering::SeqCst);
    // A copy whose write failed waits for the next burst, unless a newer one comes (it holds the same changes).
    let mut carried: Option<(u64, Settings)> = None;
    while let Ok(first) = rx.recv() {
        let mut latest = carried.take().filter(|(r, _)| *r > written);
        let keep = |latest: &mut Option<(u64, Settings)>, (r, s): (u64, Settings)| {
            if r > latest.as_ref().map_or(written, |(l, _)| *l) {
                *latest = Some((r, s));
            }
        };
        keep(&mut latest, first);
        let mut done = false;
        loop {
            match rx.recv_timeout(quiet) {
                Ok(newer) => keep(&mut latest, newer),
                Err(mpsc::RecvTimeoutError::Timeout) => break,
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    done = true;
                    break;
                }
            }
        }
        if let Some((r, s)) = latest {
            if write(s.clone()) {
                written = r;
                watermark.store(r, Ordering::SeqCst);
            } else {
                carried = Some((r, s));
            }
        }
        if done {
            // The last flush: one more try for a copy that failed.
            if let Some((r, s)) = carried.take() {
                if write(s) {
                    watermark.store(r, Ordering::SeqCst);
                }
            }
            return;
        }
    }
}

