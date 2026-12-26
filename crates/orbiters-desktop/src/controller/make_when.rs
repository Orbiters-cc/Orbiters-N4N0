//! When the 3D of one capture is made, as the person chose for it from VR (batch 1235, row 23): now, beside the game, or once they leave VR.
//! What has no choice goes where settings' `reconstruct_while_playing` has it. The choice lives in the snapshot, beside the waiting line it is
//! about; what waits for the end of VR or of the game is written down in the library, so that closing N4N0 loses none of it.

use super::*;
use crate::state::MakeWhen;

/// In the library's folder: the names of the sessions whose 3D is made once the person leaves VR, and once the game is closed. A file each: a
/// version that knows only the first still reads it.
const FILES: [(MakeWhen, &str); 2] = [(MakeWhen::AfterVr, "make-3d-after-vr.json"), (MakeWhen::AfterGame, "make-3d-after-game.json")];

impl Controller {
    /// The headset is on, or was a moment ago.
    pub(super) fn in_vr(&self) -> bool {
        self.snapshot.locked().steamvr.running && !self.headset_on_break()
    }

    fn chosen_when(&self, dir: &Path) -> Option<MakeWhen> {
        self.snapshot.locked().chosen_when(dir)
    }

    /// Whether `dir` waits now, by the choice made for it or by the setting.
    pub(super) fn held(&self, dir: &Path) -> bool {
        if self.borrowed_held(dir) {
            return true;
        }
        match self.chosen_when(dir) {
            None => self.held_for_vrchat(),
            Some(MakeWhen::AfterVr) => self.in_vr() || self.held_for_vrchat(),
            Some(MakeWhen::AfterGame) => self.game_here() || self.held_for_vrchat(),
            // Asked for now, knowing what it costs: neither the setting nor the FPS booster holds it. A game about to start does, and one that
            // left it nothing of the graphics card for a minute (`check_pausing`).
            Some(MakeWhen::Now) => self.held_for_a_start() || self.held_by_a_stall(),
        }
    }

    /// Makes the 3D of `dir`, now or once the person leaves VR; or moves one under way or in line there. Where it stands is kept.
    pub fn reconstruct_when(self: &Shared, dir: PathBuf, when: MakeWhen) -> anyhow::Result<()> {
        // Here, then: off the computer that makes it, before this one's line has it.
        if self.view().away(&dir).is_some() {
            // (The choice first: the move forgets it when the view is there already.)
            self.choose_when(&dir, Some(when));
            return self.reconstruct_on(dir.clone(), None).inspect_err(|_| self.choose_when(&dir, None));
        }
        self.moves.locked().remove(&dir);
        self.choose_when(&dir, Some(when));
        if when == MakeWhen::Now {
            // A minute without progress held them all: asked again, it tries again.
            self.vr_stall_held.store(false, Ordering::Relaxed);
        }
        if self.reconstruction.locked().as_ref().is_some_and(|r| r.dir == dir && !r.told) {
            self.follow_while_playing();
            return Ok(());
        }
        let waits = self.change_queue(|q| {
            let at = q.iter().position(|d| *d == dir);
            if let Some(at) = at.filter(|_| when == MakeWhen::Now) {
                q.remove(at);
                q.push_front(dir.clone());
            }
            at.is_some()
        });
        if waits {
            self.next_reconstruction();
        } else if let Err(e) = self.queue_reconstruction(dir.clone()) {
            self.choose_when(&dir, None);
            return Err(e);
        }
        Ok(())
    }

    /// Something waits for the end of VR or of the game, and it has come: the watchers start it.
    pub(super) fn after_vr_due(&self) -> bool {
        let waits = |what| self.snapshot.locked().reconstruct_when.iter().any(|(_, when)| *when == what);
        waits(MakeWhen::AfterVr) && !self.in_vr() || waits(MakeWhen::AfterGame) && !self.game_here()
    }

    pub(super) fn game_here(&self) -> bool {
        self.snapshot.locked().game_here()
    }

    /// The person plays on this computer ([`Snapshot::playing`]).
    pub(super) fn playing(&self) -> bool {
        let on_break = self.headset_on_break();
        self.snapshot.locked().playing(on_break)
    }

    /// Copies of media, projects and history between the person's computers wait: they play here, or in a VRChat known to run on another
    /// computer. A copy loads both ends. By the same answer this computer sends media at 10 MiB/s at most and history a page
    /// at a time with a rest between (`device_link::Served::gently`), and sends no projects.
    pub(super) fn copies_wait(&self) -> bool {
        self.playing() || self.snapshot.locked().vrchat.running
    }

    /// Another computer did not make the 3D of `dir` after all: this one does. It went there so that the game keeps its FPS, so in VR or beside a
    /// game it waits for the end of that, whatever the setting says; only a press on "Now" here, since, lets it work beside one.
    pub(super) fn make_here_instead(self: &Shared, dir: PathBuf) -> anyhow::Result<()> {
        if self.chosen_when(&dir) != Some(MakeWhen::Now) {
            let when = if self.in_vr() { Some(MakeWhen::AfterVr) } else { self.game_here().then_some(MakeWhen::AfterGame) };
            self.choose_when(&dir, when);
        }
        self.queue_reconstruction(dir.clone()).map(|_| ()).inspect_err(|_| self.choose_when(&dir, None))
    }

    /// Keeps the choice made for `dir`, or forgets it (`None`: made, stopped or taken off the list).
    pub(super) fn choose_when(&self, dir: &Path, when: Option<MakeWhen>) {
        let mut later = Vec::new();
        self.update_if(|s| {
            let was = s.chosen_when(dir);
            if was == when {
                return false;
            }
            let mut all = s.reconstruct_when.to_vec();
            all.retain(|(d, _)| d != dir);
            all.extend(when.map(|w| (dir.to_path_buf(), w)));
            for (what, file) in FILES.into_iter().filter(|(what, _)| [was, when].contains(&Some(*what))) {
                let names: Vec<_> = all.iter().filter(|(_, w)| *w == what).filter_map(|(d, _)| d.file_name()).map(|n| n.to_string_lossy().into_owned()).collect();
                later.push((file, names));
            }
            s.reconstruct_when.set(all);
            true
        });
        for (file, names) in later {
            let file = self.settings().sessions_dir.join(file);
            let written = if names.is_empty() {
                match std::fs::remove_file(&file) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                    _ => Ok(()),
                }
            } else {
                std::fs::write(&file, serde_json::to_vec(&names).unwrap_or_default())
            };
            if let Err(e) = written {
                log_warn!("what waits for the end of VR or of the game could not be written down: {e}", e = e); // i18n: not shown (a log's line)
            }
        }
    }

    /// What waited for the end of VR or of the game when N4N0 closed: in line again with its choice, unless its 3D was made since.
    pub(super) fn go_on_after_vr(self: &Shared) {
        let root = self.settings().sessions_dir;
        for (when, file) in FILES {
            let Ok(names) = std::fs::read(root.join(file)) else { continue };
            let names: Vec<String> = serde_json::from_slice(&names).unwrap_or_default();
            for name in names {
                let dir = root.join(&name);
                // A name, not a path out of the library.
                if dir.parent() != Some(root.as_path()) || !dir.join("manifest.json").is_file() || orbiters_core::reconstruction::read_report(&dir).is_some() {
                    continue;
                }
                self.choose_when(&dir, Some(when));
                let running = self.running_reconstruction();
                self.change_queue(|q| {
                    if !q.contains(&dir) && running.as_ref() != Some(&dir) {
                        q.push_back(dir.clone());
                    }
                });
            }
        }
    }
}
