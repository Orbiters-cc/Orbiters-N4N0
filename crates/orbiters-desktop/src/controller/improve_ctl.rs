//! More training for finished 3D captures while nobody uses this computer (Settings' `improve_while_away`): one capture at a
//! time, the newest first, by the same worker with twice the steps (`orbiters-reconstruct --improve`). The worker measures
//! the new result against the one there is on keyframes neither trained on, and replaces it only when it is better; what is
//! shared stays the version uploaded until the person updates it, as after any reconstruction.
//!
//! It stops the moment a key is pressed, the mouse moves, or VRChat, SteamVR or a capture starts: the worker leaves the
//! graphics card as for any pause (a third of a second) and goes on from there the next time. It never waits in the queue of
//! what the person asked for, says nothing while it works, and says one thing when it is over: what became better.

use super::*;
use crate::away;

/// How often the computer is looked at, and how many looks in a row must find it free before anything starts.
const LOOK: Duration = Duration::from_secs(10);
const LOOKS: u32 = 3;
/// Between two looks through the library for a capture to improve.
const AGAIN: Duration = Duration::from_secs(5 * 60);
/// While it trains, how often it is asked whether somebody is back.
const BACK: Duration = Duration::from_millis(200);

/// What the watchers keep between looks.
#[derive(Default)]
pub(super) struct Away {
    watch: away::Watch,
    looked: Option<Instant>,
    free: u32,
    sought: Option<Instant>,
    /// Nobody was here and something else stood in the way: said in the log, once.
    said: bool,
}

impl Away {
    /// Called by the watchers about every second.
    pub(super) fn follow(&mut self, ctl: &Shared) {
        // (A test's settings may name the real library.)
        if cfg!(test) {
            return;
        }
        if !ctl.settings().improve_while_away {
            ctl.stop_improving();
            *self = Self::default();
            return;
        }
        if self.looked.is_some_and(|t| t.elapsed() < LOOK) {
            return;
        }
        self.looked = Some(Instant::now());
        let worker = ctl.reconstruction.locked().as_ref().filter(|r| r.improve).map(|r| r.handle.id());
        let ours: Vec<u32> = worker.into_iter().chain([std::process::id()]).collect();
        let look = if ctl.computer_wanted() { None } else { self.watch.look(&ours) };
        let free = look.is_some_and(|l| l.free());
        if let Some(l) = look.filter(|l| !l.free() && !self.said) {
            log_info!("nobody here for {:?}, but no more training of 3D captures now: on mains {}, full screen {}, screen kept on {}, graphics card {} % busy", l.since_input, l.mains, l.full_screen, l.screen_kept, l.gpu.unwrap_or(-1.0)); // i18n: not shown (a log's line)
            self.said = true;
        }
        self.said &= look.is_some() && !free;
        if !free {
            self.free = 0;
            ctl.stop_improving();
            return;
        }
        self.free += 1;
        let busy = ctl.reconstruction.locked().is_some() || !ctl.reconstruct_queue.locked().is_empty();
        if self.free < LOOKS || busy || self.sought.is_some_and(|t| t.elapsed() < AGAIN) {
            return;
        }
        self.sought = Some(Instant::now());
        let ctl = ctl.clone();
        // Walks the library: off the watchers' thread.
        std::thread::Builder::new().name("improve".into()).spawn(move || ctl.improve_next()).or_log("a thread could not be started");
    }
}

/// Which of `sessions` (newest first) more training is for: one it already began, else the newest it may be tried on.
fn next_of(sessions: &[orbiters_core::bundle::SessionSummary], begun: impl Fn(&Path) -> bool, may: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let fit = |s: &&orbiters_core::bundle::SessionSummary| s.damaged.is_none() && !s.trimmed && !s.has_no_keyframes() && s.reconstruction.is_some() && may(&s.dir);
    let mut fits = sessions.iter().filter(fit).peekable();
    let first = fits.peek().map(|s| s.dir.clone());
    fits.find(|s| begun(&s.dir)).map(|s| s.dir.clone()).or(first)
}

impl Controller {
    /// Something of the person's runs, or is about to: nothing trains beside it.
    fn computer_wanted(&self) -> bool {
        let s = self.snapshot.locked();
        s.vrchat.running || s.steamvr.running || s.is_capturing() || self.quitting.load(Ordering::Relaxed)
    }

    /// Something of the person's runs, or a 3D view waits for the graphics card: their own, or one for another of their computers (batch 1236).
    /// Asked while it trains too: what came into line just as this started found nothing to stop.
    fn better_things(&self) -> bool {
        self.computer_wanted() || !self.reconstruct_queue.locked().is_empty()
    }

    /// Whether `dir` may be trained on now: a finished result, and neither being made on another computer nor on its way back from it.
    fn may_train_on(&self, dir: &Path) -> bool {
        let begun = orbiters_reconstruct::checkpoint::peek(dir).is_some_and(|h| h.improves());
        // (One the person's own run left paused is theirs, and in their queue.)
        self.view().away(dir).is_none() && orbiters_core::reconstruction::may_improve(dir) && (begun || !orbiters_reconstruct::checkpoint::exists(dir))
    }

    /// The capture more training is under way for.
    pub(super) fn improving(&self) -> Option<PathBuf> {
        self.reconstruction.locked().as_ref().filter(|r| r.improve).map(|r| r.dir.clone())
    }

    /// Off the graphics card at once; what it did is kept for the next time.
    pub(super) fn stop_improving(&self) {
        if self.improving().is_some() {
            self.pause_reconstruction();
        }
    }

    fn improve_next(self: &Shared) {
        let sessions = list_sessions(&self.settings().sessions_dir);
        let begun = |dir: &Path| orbiters_reconstruct::checkpoint::peek(dir).is_some_and(|h| h.improves());
        let may = |dir: &Path| self.may_train_on(dir);
        let Some(dir) = next_of(&sessions, begun, may) else { return };
        if self.better_things() || away::since_input().is_none_or(|t| t < away::AWAY) {
            return;
        }
        if let Err(e) = self.start_improving(dir.clone()) {
            log_warn!("more training could not start: {e:#}", e = e);
            self.not_improved(&dir);
            return;
        }
        // Somebody back is seen within a fifth of a second, whatever the watchers are busy with.
        while self.improving().is_some() {
            if self.better_things() || away::since_input().is_none_or(|t| t < Duration::from_secs(1)) {
                self.stop_improving();
                return;
            }
            std::thread::sleep(BACK);
        }
    }

    /// It failed, crashed or was stopped by hand: not tried again for this result.
    pub(super) fn not_improved(&self, dir: &Path) {
        let result = orbiters_core::reconstruction::dir(dir);
        let file = result.join(orbiters_core::reconstruction::TRIED_FILE);
        if result.is_dir() && !file.exists() {
            if let Err(e) = orbiters_core::write_atomic(&file, b"{}") {
                log_warn!("could not note that more training was tried: {e}", e = e);
            }
        }
        orbiters_reconstruct::checkpoint::discard(dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_core::bundle::SessionSummary;

    fn session(name: &str) -> SessionSummary {
        let mut manifest = orbiters_contracts::manifest::SessionManifest::default();
        (manifest.stats.frames, manifest.stats.keyframes) = (100, 10);
        SessionSummary { dir: name.into(), manifest, has_thumbnail: false, size_bytes: 0, capture_bytes: 1, trimmed: false, picture: None, modified: 0, reconstruction: Some(Default::default()), damaged: None }
    }

    /// A view made on another computer (batch 1236): not trained on while it is made there or comes back, whatever is on the disk by then; once it
    /// is here it is a finished result like any other.
    #[test]
    fn a_view_from_another_computer_is_trained_on_only_once_it_is_here() {
        use crate::made_on::made_up;
        use orbiters_core::reconstruction as rec;
        use orbiters_device_reconstruct::{Reason, State};
        let dir = std::env::temp_dir().join(format!("orbiters-improve-remote-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let ctl = Controller::new(Settings::default());
        ctl.update(|s| made_up::with_helpers(s));
        let at = |state: State| ctl.update(|s| made_up::job(s, &dir, false, state, 400));
        let under_way = [State::Preparing, State::Sending, State::Queued, State::Running, State::Paused, State::Returning, State::Waiting(Reason::Offline)];
        for state in under_way {
            at(state);
            assert!(!ctl.may_train_on(&dir), "{state:?}: nothing to train on yet");
        }
        // As the link installs it: the other computer's report, with what the link wrote into it.
        let result = rec::dir(&dir);
        std::fs::create_dir_all(&result).unwrap();
        std::fs::write(result.join(rec::PLY_FILE), b"ply").unwrap();
        std::fs::write(result.join(rec::REPORT_FILE), r#"{"gaussians":9,"psnr_held_out":30.0,"held_out_keyframes":[0,8,16,24],"computer":"Studio PC","made_on":"studio","remote_job":"a","input_hash":"b"}"#).unwrap();
        for state in under_way {
            at(state);
            assert!(!ctl.may_train_on(&dir), "{state:?}: the link still writes");
        }
        at(State::Finished);
        assert!(ctl.may_train_on(&dir));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Neither waits for the other without end: a view in line, the person's own or one for another computer, ends the training, and nothing starts
    /// beside it.
    #[test]
    fn a_view_in_line_goes_before_more_training() {
        let ctl = Controller::new(Settings::default());
        assert!(!ctl.better_things());
        ctl.change_queue(|q| q.push_back("in-private-lent-id".into()));
        assert!(ctl.better_things());
        ctl.change_queue(|q| q.clear());
        assert!(!ctl.better_things());
    }

    #[test]
    fn the_newest_capture_that_can_be_improved_unless_one_is_begun() {
        let mut all = vec![session("bare"), session("trimmed"), session("tried"), session("new"), session("begun")];
        all[0].reconstruction = None;
        all[1].trimmed = true;
        let may = |d: &Path| d != Path::new("tried");
        assert_eq!(next_of(&all, |_| false, may), Some("new".into()));
        assert_eq!(next_of(&all, |d| d == Path::new("begun"), may), Some("begun".into()));
        assert_eq!(next_of(&all[..3], |_| false, may), None);
    }
}
