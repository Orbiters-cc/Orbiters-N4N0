//! VRChat in a headset on a Mac: what Home's setup and Settings ask of the engine (`orbiters_core::mac_vr`), each on a thread of its own, its answer in
//! `LauncherState::vr`. The start itself is Home's one start (`launch.rs`).

use super::*;
use orbiters_core::mac_vr::VrJob;

impl Controller {
    /// Home offers VR here: the engine does it, and the person turned it on.
    pub(super) fn launcher_mac_vr(&self) -> bool {
        let view = self.view();
        view.launcher.vr.offered && view.settings.launch.mac_vr
    }

    /// Asks what VR there has and lacks, unless that is being asked or something of it is being changed.
    pub(super) fn launcher_look_vr(self: &Shared) {
        let machine = self.launcher_machine_now();
        let Some(program) = machine.as_mac().and_then(MacMachine::program) else {
            // Asked, and there is nobody to ask: said, or the page would wait.
            self.publish_machine(|m| {
                m.vr.looks += 1;
                m.vr.look_failed = Some(tr("What runs VRChat on this Mac is not whole.").into());
            });
            return;
        };
        if self.view().launcher.vr.job.is_some() || std::mem::replace(&mut self.launcher.locked().looking_vr, true) {
            return;
        }
        let ctl = self.clone();
        let spawned = std::thread::Builder::new().name("launcher-look-vr".into()).spawn(move || {
            ctl.launcher_looked_vr(&program);
            ctl.launcher.locked().looking_vr = false;
        });
        if spawned.is_err() {
            self.launcher.locked().looking_vr = false;
        }
    }

    fn launcher_looked_vr(&self, program: &std::path::Path) {
        let answer = super::super::obelisk_cli::vr_status(program);
        self.publish_machine(|m| {
            m.vr.looks += 1;
            match answer {
                Ok(status) => (m.vr.status, m.vr.look_failed) = (Some(status), None),
                Err(why) => m.vr.look_failed = Some(why),
            }
        });
    }

    /// Puts VR's parts on this Mac or on the headset, or takes them off, as the person pressed: one at a time.
    pub(super) fn launcher_vr_job(self: &Shared, job: VrJob) {
        let machine = self.launcher_machine_now();
        let Some(program) = machine.as_mac().and_then(MacMachine::program) else { return };
        let mut mine = false;
        self.publish_machine(|m| {
            mine = m.vr.job.is_none();
            if mine {
                (m.vr.job, m.vr.percent, m.vr.failed) = (Some(job), None, None);
            }
        });
        if !mine {
            return;
        }
        use super::super::downloads;
        let stop = downloads::begin(downloads::MAC_VR);
        stop.fetch_or(self.quitting.load(Ordering::Relaxed), Ordering::Relaxed);
        let ctl = self.clone();
        let spawned = std::thread::Builder::new().name("launcher-vr-job".into()).spawn(move || {
            let step = |percent: Option<u8>| drop(ctl.publish_machine(|m| m.vr.percent = percent));
            let done = super::super::obelisk_cli::vr_job(&program, job, &stop, &step);
            downloads::ended(downloads::MAC_VR);
            // What is there now, before the job is over: the next step shows at once.
            ctl.launcher_looked_vr(&program);
            let stopped = stop.load(Ordering::Relaxed);
            ctl.publish_machine(|m| {
                (m.vr.job, m.vr.percent) = (None, None);
                m.vr.failed = done.err().filter(|_| !stopped).map(|why| (job, why));
            });
        });
        if spawned.is_err() {
            self.publish_machine(|m| m.vr.job = None);
        }
    }

    /// Closes the VRChat Home started: the guide's own button, beside a start in the headset that waits for it.
    pub(super) fn launcher_close_for_vr(self: &Shared) -> Option<Notice> {
        #[cfg(target_os = "macos")]
        {
            let closed = self.close_home_vrchat();
            self.launcher_game(self.launcher_machine_now().as_ref());
            closed.err().map(Notice::Error)
        }
        #[cfg(not(target_os = "macos"))]
        None
    }

    /// Gives up a start in the headset whose game is not there yet.
    pub(super) fn launcher_stop_vr_start(self: &Shared) {
        let machine = self.launcher_machine_now();
        #[cfg(unix)]
        if let Some(play) = machine.as_mac().map(|mac| mac.play().clone()).filter(|play| play.stop_vr_start()) {
            let until = Instant::now() + Duration::from_secs(5);
            while play.attached().is_some() && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(50));
            }
            *self.launcher_started.locked() = None;
            // Nor does a place kept for that start wait for the next one.
            self.launcher.locked().pending = None;
        }
        self.launcher_game(machine.as_ref());
    }
}
