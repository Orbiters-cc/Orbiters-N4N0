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
        // (One the person's own run left paused is theirs, and in their queue.)
        let may = |dir: &Path| orbiters_core::reconstruction::may_improve(dir) && (begun(dir) || !orbiters_reconstruct::checkpoint::exists(dir));
        let Some(dir) = next_of(&sessions, begun, may) else { return };
        if self.computer_wanted() || away::since_input().is_none_or(|t| t < away::AWAY) {
            return;
        }
        if let Err(e) = self.start_improving(dir.clone()) {
            log_warn!("more training could not start: {e:#}", e = e);
            self.not_improved(&dir);
            return;
        }
        // Somebody back is seen within a fifth of a second, whatever the watchers are busy with.
        while self.improving().is_some() {
            if self.computer_wanted() || away::since_input().is_none_or(|t| t < Duration::from_secs(1)) {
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
