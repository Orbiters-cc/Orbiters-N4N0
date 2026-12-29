//! VRChat in a headset on a Mac: what Home's setup and Settings ask of the engine (`orbiters_core::mac_vr`), each on a thread of its own, its answer in
//! `LauncherState::vr`. The start itself is Home's one start (`launch.rs`).

use super::*;
use orbiters_core::app_log::Word;
use orbiters_core::log_info;
use orbiters_core::mac_vr::{self, PairCode, PairState, Pairing, VrJob};

/// How long an answer about the invitation holds, and how soon it is asked again without one.
const INVITED_FOR: Duration = Duration::from_secs(3 * 60 * 60);
const INVITED_AGAIN: Duration = Duration::from_secs(5 * 60);
/// How soon a newer release of the program is looked for again, while the guide is open.
const NEWER_AGAIN: Duration = Duration::from_secs(10 * 60);

/// Where the invitation's address is remembered, as its file said it.
fn invitation_file() -> std::path::PathBuf {
    orbiters_core::paths::cache_dir().join("headset-app-invitation.json") // i18n: not shown (a file)
}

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
        self.launcher_newer_engine();
        self.launcher_look_for_invitation();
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

    /// Gets a newer release of the program, when there is one: a little after the start, and as Play in VR is pressed. Its folder is watched, so what it can do shows at once.
    pub(super) fn launcher_newer_engine(self: &Shared) {
        let Some(tools) = self.launcher_machine_now().as_mac().map(|mac| mac.tools().to_path_buf()) else { return };
        {
            let mut launcher = self.launcher.locked();
            if launcher.newer_engine.is_some_and(|again| Instant::now() < again) {
                return;
            }
            launcher.newer_engine = Some(Instant::now() + NEWER_AGAIN);
        }
        // (No test asks the network.)
        if cfg!(test) {
            return;
        }
        let ctl = self.clone();
        orbiters_core::threads::start("obelisk-update", move || {
            super::super::obelisk_cli::update(&tools, &AtomicBool::new(false), &|step| {
                let percent = match step {
                    EngineSetup::Downloading { percent } => percent,
                    _ => 100,
                };
                ctl.publish_machine(|m| m.vr.engine = Some(percent));
            });
            if ctl.view().launcher.vr.engine.is_some() {
                // What the new one can do is known before the guide goes on.
                let machine = ctl.launcher_machine_now();
                if let Some(mac) = machine.as_mac() {
                    *mac.host_options.locked() = None;
                }
                ctl.launcher_game(machine.as_ref());
                ctl.publish_machine(|m| m.vr.engine = None);
            }
        });
    }

    /// Where the headset's app is got from, for a Mac whose VR is on and whose engine knows Wi-Fi: what an earlier run was told at once, then our releases page's word
    /// now and again. Nothing of the person is in that request.
    fn launcher_look_for_invitation(self: &Shared) {
        let view = self.view();
        if !view.launcher.vr.knows_wifi || !view.settings.launch.mac_vr {
            return;
        }
        let first = {
            let mut launcher = self.launcher.locked();
            if launcher.invited.is_some_and(|again| Instant::now() < again) {
                return;
            }
            launcher.invited.replace(Instant::now() + INVITED_AGAIN).is_none()
        };
        let remembered = || std::fs::read_to_string(invitation_file()).ok().and_then(|file| mac_vr::invitation(&file));
        if first {
            if let Some(address) = remembered() {
                self.publish_machine(|m| (m.vr.invitation, m.vr.invitation_known) = (Some(address), true));
            }
        }
        // (No test asks the network.)
        if cfg!(test) {
            self.publish_machine(|m| m.vr.invitation_known = true);
            return;
        }
        let ctl = self.clone();
        let asked = orbiters_core::threads::start("launcher-vr-invitation", move || {
            let answer = super::super::obelisk_cli::invitation();
            log_info!("Play in VR: the headset app's invitation: {said}", said = Word(match &answer { Ok(Some(_)) => "there is one", Ok(None) => "there is none", Err(_) => "not known now" })); // i18n: not shown (the log)
            if let Ok(address) = &answer {
                ctl.launcher.locked().invited = Some(Instant::now() + INVITED_FOR);
                match address {
                    Some(address) => {
                        let file = serde_json::json!({ "format": 1, "address": address }).to_string();
                        orbiters_core::paths::write_cache_file(&invitation_file(), file.as_bytes()).or_log("the invitation's address was not kept");
                    }
                    None => drop(std::fs::remove_file(invitation_file())),
                }
            }
            ctl.publish_machine(|m| {
                m.vr.invitation_known = true;
                if let Ok(address) = answer {
                    m.vr.invitation = address;
                }
            });
        });
        if !asked {
            self.publish_machine(|m| m.vr.invitation_known = true);
        }
    }

    /// Pairs a headset with this Mac, as the person pressed (macOS may ask about the network from here on, and not before).
    pub(super) fn launcher_pair_vr(self: &Shared) {
        #[cfg(unix)]
        {
            let machine = self.launcher_machine_now();
            let Some(program) = machine.as_mac().and_then(MacMachine::program) else { return };
            let stop = Arc::new(AtomicBool::new(false));
            let (send, codes) = std::sync::mpsc::channel();
            {
                let mut launcher = self.launcher.locked();
                if launcher.pairing_vr.is_some() {
                    return;
                }
                launcher.pairing_vr = Some((stop.clone(), send));
            }
            self.publish_machine(|m| (m.vr.pairing, m.vr.pair_failed) = (Some(Pairing::default()), None));
            let ctl = self.clone();
            let started = orbiters_core::threads::start("launcher-pair-vr", move || {
                let done = super::super::obelisk_cli::vr_pair(&program, &stop, &codes, &|mut pairing| {
                    log_info!("Play in VR: pairing, {state}", state = Word(pair_word(pairing.state))); // i18n: not shown (the log)
                    ctl.publish_machine(|m| {
                        // (Only some of its lines name the headset.)
                        pairing.headset = pairing.headset.take().or_else(|| m.vr.pairing.as_ref().and_then(|p| p.headset.clone()));
                        pairing.answers = m.vr.pairing.as_ref().map_or(0, |before| before.answers) + 1;
                        m.vr.pairing = Some(pairing.clone());
                    });
                });
                // The headset is there before the pairing is over: the next step shows at once.
                ctl.launcher_looked_vr(&program);
                ctl.launcher.locked().pairing_vr = None;
                ctl.publish_machine(|m| {
                    m.vr.pairing = None;
                    m.vr.pair_failed = done.err().filter(|failure| failure.code != "cancelled").map(|failure| failure.words);
                });
            });
            if !started {
                self.launcher.locked().pairing_vr = None;
                self.publish_machine(|m| m.vr.pairing = None);
            }
        }
    }

    /// The digits the headset shows, as typed.
    pub(super) fn launcher_pair_code(&self, code: PairCode) {
        if let Some((_, codes)) = &self.launcher.locked().pairing_vr {
            // (A pairing that just ended takes none.)
            let _ = codes.send(code);
        }
    }

    pub(super) fn launcher_stop_pair_vr(&self) {
        if let Some((stop, _)) = &self.launcher.locked().pairing_vr {
            stop.store(true, Ordering::Relaxed);
        }
    }

    /// The paired headset `id` is let in no more.
    pub(super) fn launcher_forget_vr(self: &Shared, id: String) {
        let machine = self.launcher_machine_now();
        let Some(program) = machine.as_mac().and_then(MacMachine::program) else { return };
        let mut mine = false;
        self.publish_machine(|m| {
            mine = m.vr.forgetting.is_none();
            if mine {
                (m.vr.forgetting, m.vr.forget_failed) = (Some(id.clone()), None);
            }
        });
        if !mine {
            return;
        }
        let ctl = self.clone();
        let started = orbiters_core::threads::start("launcher-forget-vr", move || {
            let done = super::super::obelisk_cli::vr_forget(&program, &id);
            ctl.launcher_looked_vr(&program);
            ctl.publish_machine(|m| (m.vr.forgetting, m.vr.forget_failed) = (None, done.err()));
        });
        if !started {
            self.publish_machine(|m| m.vr.forgetting = None);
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

fn pair_word(state: PairState) -> &'static str {
    // i18n: not shown (the log)
    match state {
        PairState::Waiting => "waiting for the headset", // i18n: not shown (the log)
        PairState::AllowNetwork => "macOS asks about the network", // i18n: not shown (the log)
        PairState::EnterCode => "the headset shows its digits", // i18n: not shown (the log)
        PairState::WrongCode => "other digits were typed", // i18n: not shown (the log)
        PairState::Paired => "done", // i18n: not shown (the log)
    }
}
