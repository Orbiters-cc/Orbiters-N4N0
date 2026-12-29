//! VRChat in a headset on a Mac: what Home's setup and Settings ask of the engine (`orbiters_core::mac_vr`), each on a thread of its own, its answer in
//! `LauncherState::vr`. The start itself is Home's one start (`launch.rs`).

use super::*;
use orbiters_core::app_log::Word;
use orbiters_core::log_info;
use orbiters_core::mac_vr::{self, PairCode, PairState, Pairing, VrJob};

/// How long an answer about the invitation holds, and how soon it is asked again without one.
const INVITED_FOR: Duration = Duration::from_secs(3 * 60 * 60);
const INVITED_AGAIN: Duration = Duration::from_secs(5 * 60);
/// How soon a newer release of the program is looked for again, and how soon after nobody answered.
const NEWER_AGAIN: Duration = Duration::from_secs(10 * 60);
const NEWER_AFTER_NONE: Duration = Duration::from_secs(30);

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

    /// Looks for a newer release of the program at once and for as long as N4N0 runs, so that Home shows it come and says when it is there.
    pub(super) fn launcher_watch_newer_engine(self: &Shared) {
        // (No test asks the network.)
        if cfg!(test) || self.launcher_machine_now().as_mac().is_none() {
            return;
        }
        self.publish_machine(|m| m.vr.engine_asked = true);
        let weak = Arc::downgrade(self);
        orbiters_core::threads::start("obelisk-update", move || loop {
            let Some(ctl) = weak.upgrade() else { return };
            ctl.launcher_get_newer_engine();
            let again = ctl.launcher.locked().newer_engine.map_or(NEWER_AGAIN, |again| again.saturating_duration_since(Instant::now()));
            drop(ctl);
            std::thread::sleep(again.max(NEWER_AFTER_NONE));
        });
    }

    /// The same as Play in VR is pressed, unless that was a moment ago.
    pub(super) fn launcher_newer_engine(self: &Shared) {
        if cfg!(test) || self.launcher.locked().newer_engine.is_some_and(|again| Instant::now() < again) {
            return;
        }
        let ctl = self.clone();
        orbiters_core::threads::start("obelisk-update-now", move || ctl.launcher_get_newer_engine());
    }

    /// Gets a newer release when there is one, then the parts for the headset it wants. Its folder is watched, so what it can do shows at once.
    fn launcher_get_newer_engine(self: &Shared) {
        let Some(tools) = self.launcher_machine_now().as_mac().map(|mac| mac.tools().to_path_buf()) else { return };
        {
            let mut launcher = self.launcher.locked();
            if launcher.newer_engine.is_some_and(|again| Instant::now() < again) {
                return;
            }
            launcher.newer_engine = Some(Instant::now() + NEWER_AGAIN);
        }
        // (The headset without a game is not held for it: the release goes beside the one that runs, whose lobby may have a game in it, and `Lobby::keep` changes over after.)
        let got = super::super::obelisk_cli::update(&tools, &AtomicBool::new(false), &|step| {
            let percent = match step {
                EngineSetup::Downloading { percent } => percent,
                _ => 100,
            };
            self.publish_machine(|m| (m.vr.engine, m.vr.engine_asked) = (Some(percent), false));
        });
        if got.is_ok() {
            self.launcher.locked().newer_engine_failed = 0;
        }
        match got {
            Ok(Some(version)) => {
                let number = |i: usize| version.split('.').nth(i).and_then(|n| n.parse::<u32>().ok()).unwrap_or(0);
                log_info!("the engine {major}.{minor}.{patch} was got", major = number(0), minor = number(1), patch = number(2)); // i18n: not shown (the log)
                // What the new one can do is known before the guide goes on.
                let machine = self.launcher_machine_now();
                if let Some(mac) = machine.as_mac() {
                    *mac.host_options.locked() = None;
                }
                self.launcher_game(machine.as_ref());
                self.launcher.locked().vr_parts_due = true;
                self.launcher_get_vr_parts();
                self.publish_machine(|m| m.vr.engine_new = Some(version));
            }
            Ok(None) => self.launcher_get_vr_parts(),
            Err(()) => {
                let mut launcher = self.launcher.locked();
                launcher.newer_engine = Some(Instant::now() + (NEWER_AFTER_NONE * (1 << launcher.newer_engine_failed.min(5))).min(NEWER_AGAIN));
                launcher.newer_engine_failed += 1;
            }
        }
        // What the headset lacks is known before Play in VR is pressed, so that the press only starts VRChat.
        if self.launcher_mac_vr() && self.view().launcher.vr.status.is_none() {
            let program = self.launcher_machine_now().as_mac().and_then(MacMachine::program);
            if let Some(program) = program {
                self.launcher_looked_vr(&program);
            }
        }
        self.publish_machine(|m| (m.vr.engine, m.vr.engine_asked) = (None, false));
    }

    /// The headset's parts that belong to a release just got, where VR is used already: without a press, and never under a game or a job of the person's.
    pub(super) fn launcher_get_vr_parts(self: &Shared) {
        if !self.launcher.locked().vr_parts_due || !self.launcher_mac_vr() {
            return;
        }
        let machine = self.launcher_machine_now();
        let Some(program) = machine.as_mac().and_then(MacMachine::program) else { return };
        let (free, link) = {
            let view = self.view();
            (view.launcher.vr.job.is_none() && matches!(view.launcher.game, Game::NotRunning), view.settings.launch.mac_vr_link.unwrap_or_default())
        };
        if !free {
            return;
        }
        self.launcher_looked_vr(&program);
        let status = self.view().launcher.vr.status.clone().unwrap_or_default();
        self.launcher.locked().vr_parts_due = false;
        if status.pack.installed && status.pack.update {
            self.launcher_vr_job(VrJob::install(link));
        }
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
                // (The pairing takes its port.)
                let _held = machine.as_mac().map(|mac| mac.lobby.hold());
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
            // (Forgotten, it is let out at once.)
            #[cfg(unix)]
            let _held = machine.as_mac().map(|mac| mac.lobby.hold());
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
            #[cfg(unix)]
            let _held = machine.as_mac().map(|mac| mac.lobby.hold());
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

    /// Keeps the headset without a game as the person's switch says, looked at every few seconds: whether it is to be looked after, and its panel's file while a headset is there
    /// whose program shows no more than that.
    #[cfg(unix)]
    pub(crate) fn keep_headset_lobby(self: &Shared) -> (bool, Option<std::path::PathBuf>) {
        let machine = self.launcher_machine_now();
        let Some(mac) = machine.as_mac() else { return (false, None) };
        let tell: super::super::headset_lobby::Tell = {
            let ctl = Arc::downgrade(self);
            Arc::new(move |(lobby, failed)| {
                if let Some(ctl) = ctl.upgrade() {
                    ctl.publish_machine(|m| (m.vr.lobby, m.vr.lobby_failed) = (lobby, failed.clone()));
                }
            })
        };
        let view = self.view();
        let (vr, launch) = (&view.launcher.vr, &view.settings.launch);
        // Which headsets are paired is asked once the switch wants to know.
        if launch.mac_vr_lobby && launch.mac_vr && vr.knows_panel && vr.status.is_none() {
            self.launcher_look_vr();
        }
        let repairing = view.launcher.engine_trouble.is_some() || self.launcher.locked().repairing.is_some();
        // (A test's stand-in program listens to nothing; anything else in a run that must not listen is not started.)
        let may = cfg!(test) || !orbiters_core::osc::no_network_listening();
        let wanted = may && !repairing && !self.quitting.load(Ordering::Relaxed) && vr.wants_lobby(launch);
        let plan = mac.program().filter(|_| wanted).map(|program| super::super::headset_lobby::Plan {
            words: mac.status(&program, false).is_ok_and(|status| status.shows(mac_vr::WORDS)).then(|| mac.write_words(mac_vr::Link::Wifi)).flatten(),
            quality: mac.status(&program, false).is_ok_and(|status| status.vr_quality).then_some(launch.mac_vr_quality),
            program,
            game: matches!(view.launcher.game, Game::Starting(LaunchMode::Vr) | Game::Running(LaunchMode::Vr)),
            shape: orbiters_core::headset_panel::HOME,
            memory: vr.knows_overlay.then(super::super::headset_memory::panel).flatten(),
        });
        mac.lobby.keep(plan, &tell);
        if !wanted && vr.lobby_failed.is_some() && !mac.lobby.runs() {
            self.publish_machine(|m| m.vr.lobby_failed = None);
        }
        (wanted || mac.lobby.runs(), (vr.lobby == Some(mac_vr::Lobby::Connected) && !vr.knows_overlay).then(|| mac.lobby.file().to_path_buf()))
    }

    /// N4N0 quits: the headset without a game ends with it.
    pub(in crate::controller) fn launcher_end_lobby(&self) {
        #[cfg(unix)]
        if let Some(mac) = self.launcher_machine_now().as_mac() {
            mac.lobby.end();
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
