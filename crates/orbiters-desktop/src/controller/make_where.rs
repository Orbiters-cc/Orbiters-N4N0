//! Where the 3D view of a capture is made, and moving one between this computer's line and another of the person's computers
//! ([`crate::made_on`] says where; docs/devices-sync.md has the link's side). A capture is in one place at a time: what is under way in the one is
//! over before the other starts, and the latest press wins.

use super::*;
use crate::made_on::Where;
use orbiters_device_reconstruct::{Command as Remote, Reason, Target};

/// How long a worker or another computer may take to let go of a capture, and how long the link may take to show it took one.
const LETS_GO: Duration = Duration::from_secs(20);
const TAKES_IT: Duration = if cfg!(test) { Duration::from_millis(300) } else { Duration::from_secs(5) };
const LOOKS: Duration = Duration::from_millis(50);

/// Where a 3D view goes, once asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Goes {
    /// It is being made here now.
    Now,
    /// It waits its turn here.
    Waits,
    /// To another computer: its name, unless the link still compares.
    Away(Option<String>),
}

/// What a capture just saved says when its 3D view is made on another computer.
pub(super) fn taken(computer: Option<&str>) -> String {
    match computer {
        Some(computer) => tr!("Capture saved: its 3D view is made on {computer}.", computer = computer),
        None => tr("Capture saved: its 3D view is made on your fastest computer.").into(),
    }
}

impl Controller {
    /// Makes the 3D view of `dir` on the fastest computer when that is clearly faster, else here. `asked`: the person pressed for it.
    pub(super) fn make_fastest(self: &Shared, dir: PathBuf, asked: bool) -> anyhow::Result<Goes> {
        let snap = self.view();
        // What it has already or is under way stays this computer's: a view made again replaces one, which only this computer does.
        let to = if snap.making(&dir) || orbiters_core::reconstruction::read_report(&dir).is_some() { Where::Here } else { snap.where_made(&dir, asked) };
        if let Some(away) = snap.away(&dir) {
            return Ok(Goes::Away(Some(away.computer).filter(|_| !away.device.is_empty())));
        }
        // Beside a game the card asks where: the computers are looked at now, with this capture's size.
        if to == Where::Here && !asked && snap.wants_estimate(&dir) {
            self.remote(Remote::Estimate(dir.clone()));
        }
        let target = match to {
            Where::Here => return self.queue_reconstruction(dir).map(|waits| if waits { Goes::Waits } else { Goes::Now }),
            Where::Fastest => Target::Automatic,
            Where::On(id) => Target::Device(id),
        };
        let name = match &target {
            Target::Device(id) => Some(snap.computer_name(id)),
            _ => None,
        };
        self.can_reconstruct(&dir)?;
        self.move_reconstruction(dir, target, asked);
        Ok(Goes::Away(name))
    }

    /// The person's own choice: on the computer `device`, or here (none).
    pub fn reconstruct_on(self: &Shared, dir: PathBuf, device: Option<String>) -> anyhow::Result<()> {
        self.can_reconstruct(&dir)?;
        self.move_reconstruction(dir, device.map_or(Target::Here, Target::Device), true);
        Ok(())
    }

    fn remote(self: &Shared, command: Remote) {
        self.devices_command(crate::devices::Command { generation: self.view().devices.generation, action: crate::devices::Action::Reconstruct(command) });
    }

    /// Another computer's work on `dir` is over, if any was under way: whoever asks for it here next has it to themselves.
    pub(super) fn call_back(self: &Shared, dir: &Path) {
        self.moves.locked().remove(dir);
        if self.view().away(dir).is_some() {
            self.remote(Remote::Stop(dir.to_path_buf()));
        }
    }

    /// The latest move asked for `dir`: an earlier one still waiting its turn gives way to it. `pressed`: the person asked for
    /// it, so it goes beside a game too, gently; what starts by itself waits until the game is closed.
    fn move_reconstruction(self: &Shared, dir: PathBuf, target: Target, pressed: bool) {
        static MOVES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let mine = MOVES.fetch_add(1, Ordering::Relaxed);
        self.moves.locked().insert(dir.clone(), mine);
        let ctl = self.clone();
        orbiters_core::threads::start("make-3d-where", move || {
            let latest = || !ctl.quitting.load(Ordering::Relaxed) && ctl.moves.locked().get(&dir) == Some(&mine);
            let moved = ctl.moved(&dir, target, pressed, &latest);
            if latest() {
                ctl.moves.locked().remove(&dir);
                if let Err(e) = moved {
                    ctl.notify(NoticeKind::Warning, tr!("Its 3D view cannot be made: {error}", error = e));
                }
            }
        });
    }

    fn moved(self: &Shared, dir: &Path, target: Target, pressed: bool, latest: &dyn Fn() -> bool) -> anyhow::Result<()> {
        let until = |limit: Duration, done: &dyn Fn() -> bool| {
            let since = Instant::now();
            while latest() && since.elapsed() < limit {
                if done() {
                    return true;
                }
                std::thread::sleep(LOOKS);
            }
            latest() && done()
        };
        // Off the other computer first.
        if self.view().away(dir).is_some() {
            self.remote(Remote::Stop(dir.to_path_buf()));
            anyhow::ensure!(until(LETS_GO, &|| self.view().away(dir).is_none()) || !latest(), "{}", tr("The other computer did not let go of it: try again."));
        }
        if !latest() {
            return Ok(());
        }
        self.remote(Remote::Dismiss(dir.to_path_buf()));
        if target == Target::Here {
            return self.queue_reconstruction(dir.to_path_buf()).map(|_| ());
        }
        let there = match &target {
            Target::Device(id) => Some(id.clone()),
            _ => None,
        };
        // Then off this one: its worker gone, and nothing of its first picture left for the link to take for its own.
        self.let_go(dir);
        let free = || {
            let s = self.view();
            self.running_reconstruction().as_deref() != Some(dir) && !s.making(dir) && !orbiters_core::reconstruction::first_dir(dir).is_dir()
        };
        if until(LETS_GO, &free) {
            let dir_there = dir.to_path_buf();
            let refused = || self.view().refused(dir).is_some();
            let before = refused();
            self.remote(if pressed { Remote::Make { dir: dir_there, target, wait: false } } else { Remote::MakeBackground { dir: dir_there, target, wait: false } });
            // Taken: it has a row, or is through already.
            let taken = || self.view().making(dir) || orbiters_core::reconstruction::read_report(dir).is_some() || self.has_row(dir);
            if until(TAKES_IT, &|| taken() || (refused() && !before)) && taken() {
                return Ok(());
            }
        }
        // The connection to it went, or the capture could not be sent: made here, once no game needs this computer.
        if latest() {
            self.make_here_instead(dir.to_path_buf())?;
            let snap = self.view();
            let reason = snap.refused(dir).unwrap_or(Reason::Offline);
            self.notify(NoticeKind::Info, snap.home_again(dir, reason, there.as_deref().unwrap_or_default()));
        }
        Ok(())
    }

    fn has_row(&self, dir: &Path) -> bool {
        self.view().devices.reconstruction.as_ref().is_some_and(|r| r.jobs.iter().any(|j| !j.incoming && j.dir == dir))
    }

    /// This computer's run or place in line for `dir` ends; its worker goes by itself.
    fn let_go(self: &Shared, dir: &Path) {
        if self.reconstruction.locked().as_ref().is_some_and(|r| r.dir == dir) {
            self.stop_reconstruction();
        }
        self.leave_the_line(dir);
    }

    /// Stops the 3D view made here for another computer, wherever it stands: that one goes on by itself.
    pub(super) fn stop_lent(self: &Shared, dir: &Path) -> bool {
        if self.view().lent(dir).is_none() && !self.borrowed(dir) {
            return false;
        }
        if self.reconstruction.locked().as_ref().is_some_and(|r| r.dir == dir) {
            self.stop_reconstruction();
        } else if self.view().reconstruct_queue.iter().any(|d| d == dir) {
            // Off the line for good: the link says so to the one that asked.
            *self.borrowed_stop.locked() = Some(dir.into());
            self.leave_the_line(dir);
        } else {
            self.remote(Remote::Stop(dir.to_path_buf()));
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made_on::made_up::{measured, with_helpers, STUDIO};

    /// A folder of the test's own, gone with it.
    struct Data(PathBuf);

    impl Drop for Data {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn capture() -> (Data, Shared, PathBuf) {
        let data = Data(std::env::temp_dir().join(format!("orbiters-make-where-{}", uuid::Uuid::new_v4())));
        let mut settings = Settings::default();
        settings.sessions_dir = data.0.to_path_buf();
        let ctl = Controller::new(settings);
        let dir = data.0.join("Palm Point");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("manifest.json"), "{}").unwrap();
        // A capture under way: whatever joins the line stays in it.
        ctl.update(|s| s.capture.state = CaptureState::Recording);
        (data, ctl, dir)
    }

    fn until(what: &str, done: impl Fn() -> bool) {
        let since = Instant::now();
        while !done() {
            assert!(since.elapsed() < Duration::from_secs(10), "{what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Without device sync, a press and a capture's own start both do what they did: this computer's line.
    #[test]
    fn without_another_computer_it_is_made_here() {
        let (_data, ctl, dir) = capture();
        assert_eq!(ctl.make_fastest(dir.clone(), true).unwrap(), Goes::Waits);
        assert_eq!(*ctl.view().reconstruct_queue, vec![dir]);
        assert!(ctl.moves.locked().is_empty());
    }

    /// The link gone right after the press (no actor to take it): it is made here, never lost.
    #[test]
    fn a_computer_that_never_takes_it_leaves_it_to_this_one() {
        let (_data, ctl, dir) = capture();
        ctl.update(|s| {
            with_helpers(s);
            measured(s, &dir, 300, 40);
        });
        assert_eq!(ctl.make_fastest(dir.clone(), true).unwrap(), Goes::Away(Some("Studio PC".into())));
        until("in line here", || ctl.view().reconstruct_queue.contains(&dir));
        until("the move is over", || ctl.moves.locked().is_empty());
    }

    /// The same in VR: it is never made beside the game, whatever the setting, and says once why and when.
    #[test]
    fn in_vr_a_computer_that_never_takes_it_leaves_it_for_later() {
        let (_data, ctl, dir) = capture();
        ctl.update(|s| {
            with_helpers(s);
            measured(s, &dir, 300, 40);
            s.capture.state = CaptureState::Idle;
            s.vrchat.running = true;
            s.steamvr.running = true;
        });
        ctl.make_fastest(dir.clone(), true).unwrap();
        until("in line here", || ctl.view().reconstruct_queue.contains(&dir));
        until("the move is over", || ctl.moves.locked().is_empty());
        assert!(ctl.held(&dir) && ctl.running_reconstruction().is_none());
        assert!(format!("{:?}", ctl.take_notices()).contains("The connection to Studio PC was lost. It is made here once you leave VR."));
    }

    /// Stopped while on its way there: it does not come back by itself.
    #[test]
    fn stop_ends_a_move_too() {
        let (_data, ctl, dir) = capture();
        ctl.update(with_helpers);
        ctl.reconstruct_on(dir.clone(), Some(STUDIO.into())).unwrap();
        ctl.unqueue_reconstruction(&dir);
        std::thread::sleep(TAKES_IT * 3);
        assert!(ctl.view().reconstruct_queue.is_empty(), "stopped is stopped");
    }

    /// A view made again replaces the one it has, which only this computer does.
    #[test]
    fn a_view_made_again_is_made_here() {
        let (_data, ctl, dir) = capture();
        ctl.update(|s| {
            with_helpers(s);
            measured(s, &dir, 300, 40);
        });
        let made = orbiters_core::reconstruction::dir(&dir);
        std::fs::create_dir_all(&made).unwrap();
        std::fs::write(made.join(orbiters_core::reconstruction::REPORT_FILE), "{}").unwrap();
        assert_eq!(ctl.make_fastest(dir, true).unwrap(), Goes::Waits);
    }
}
