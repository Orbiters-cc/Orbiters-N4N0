//! Queue adapter for the account link. Borrowed sessions live outside the
//! gallery. Only the exact private folder admitted here can start there.
use super::*;
use orbiters_device_reconstruct::{Capacity, Class, FindCopy, Host, Progress, Queue, Reason, Result};

pub(crate) fn host(
    ctl: Shared,
    data: PathBuf,
    key: [u8; 32],
    active: crate::device_pictures::Current,
    copy: FindCopy,
    wake: Arc<dyn Fn() + Send + Sync>,
) -> Host {
    let current = ctl.clone();
    let queue = Arc::new(Desktop { ctl, speed: data.join("speed"), last: Mutex::default(), class: Default::default() });
    Host {
        data,
        key,
        copy,
        wake,
        queue,
        version: orbiters_version::get().to_owned(),
        current: Arc::new(move || active() && current.view().settings.devices.sync),
        free: Arc::new(orbiters_core::disk::free_space),
    }
}
struct Desktop {
    ctl: Shared,
    speed: PathBuf,
    last: Mutex<Option<Option<u32>>>,
    class: std::sync::OnceLock<Class>,
}
impl Desktop {
    // Measured on this machine, including the jobs it did for others. A
    // returned report must never count towards this adapter's throughput.
    fn speed(&self) -> Option<u32> {
        let mut last = self.last.locked();
        let value = last.get_or_insert_with(|| std::fs::read_to_string(&self.speed).ok().and_then(|s| s.parse().ok()));
        if let Some(new) = *self.ctl.reconstruction_speed.locked() {
            if *value != Some(new) {
                let _ = orbiters_pictures::fsx::write_atomic(&self.speed, new.to_string().as_bytes());
                *value = Some(new);
            }
        }
        *value
    }
}
fn class() -> Class {
    #[cfg(windows)]
    {
        (0..8).map_while(|i| orbiters_openvr::gpu::adapter_name(Some(i))).map(|s| Class::from_adapter(&s)).max_by_key(|c| *c as u8).unwrap_or_default()
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("/usr/sbin/sysctl")
            .args(["-n", "machdep.cpu.brand_string"])
            .output()
            .ok()
            .map(|out| Class::from_adapter(&String::from_utf8_lossy(&out.stdout)))
            .unwrap_or_default()
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    Class::Standard
}
fn battery() -> bool {
    // Whatever the computer that runs the tests has: on its battery everything lent would hold, and a test of the other reasons proves nothing.
    #[cfg(test)]
    return false;
    #[cfg(not(test))]
    on_battery()
}
#[cfg_attr(test, allow(dead_code))]
fn on_battery() -> bool {
    #[cfg(target_os = "macos")]
    {
        !crate::mac_display::on_power()
    }
    #[cfg(windows)]
    {
        use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
        let mut status = SYSTEM_POWER_STATUS::default();
        // SAFETY: the OS writes to this local structure only for the call.
        unsafe { GetSystemPowerStatus(&mut status).is_ok() && status.ACLineStatus == 0 }
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    false
}
fn recording(s: &Snapshot) -> bool {
    s.capture.state != CaptureState::Idle || s.video_rec.state != state::VideoRecState::Idle
}
impl Controller {
    pub(super) fn borrowed(&self, dir: &Path) -> bool {
        self.borrowed_reconstruction.locked().as_deref() == Some(dir)
    }
    pub(super) fn borrowed_held(&self, dir: &Path) -> bool {
        if !self.borrowed(dir) {
            return false;
        }
        let s = self.view();
        let devices = &s.settings.devices;
        // A runnable local job always goes first, even when a borrowed
        // checkpoint was put at the front by capture_takes_the_gpu.
        self.borrowed_parking.load(Ordering::Acquire)
            || recording(&s)
            || battery()
            || s.reconstruct_queue.iter().any(|d| d != dir && !self.held(d))
            || !devices.sync
            || !devices.accept_reconstruction
            || (self.playing()
                && (!devices.accept_during_play || s.settings.reconstruct_while_playing == WhilePlaying::AfterVrchat))
    }
}
impl Queue for Desktop {
    fn retiring(&self) -> bool {
        !self.ctl.quitting.load(Ordering::Acquire)
    }
    fn activity(&self) -> (bool, bool) {
        let s = self.ctl.view();
        (self.ctl.playing(), recording(&s))
    }
    fn transfer_held(&self) -> bool {
        let s = self.ctl.view();
        recording(&s) || (self.ctl.playing() && !s.settings.devices.accept_during_play)
    }
    fn local_hold(&self, dir: &Path) -> Option<Reason> {
        if self.ctl.held(dir) || (self.ctl.game_on_this_mac() && self.ctl.view().settings.reconstruct_while_playing == WhilePlaying::AfterVrchat) {
            Some(Reason::Playing)
        } else if recording(&self.ctl.view()) || self.capacity().queue > 0 {
            Some(Reason::Busy)
        } else {
            None
        }
    }
    fn pause(&self, dir: &Path) -> Result<()> {
        // The user can also stop the job from the ordinary paused queue.
        if self.ctl.borrowed_stop.locked().as_deref() == Some(dir) {
            return Err(Reason::Stopped);
        }
        self.ctl.pause_matching(Some(dir));
        Ok(())
    }
    fn checkpoint(&self, dir: &Path) {
        if !self.ctl.borrowed(dir) {
            return;
        }
        self.ctl.borrowed_parking.store(true, Ordering::Release);
        let _ = self.pause(dir);
        // The worker writes the checkpoint asynchronously. Leave it held
        // until its exit has reaped the process and released the files.
        while self.ctl.running_reconstruction().as_deref() == Some(dir) && !self.ctl.quitting.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(100));
        }
        self.ctl.change_queue(|q| q.retain(|d| d != dir));
        self.ctl.update(|s| {
            if s.reconstruction.as_ref().is_some_and(|j| j.session_dir == dir) {
                s.reconstruction = None
            }
        });
        self.ctl.borrowed_reconstruction.locked().take();
        self.ctl.borrowed_parking.store(false, Ordering::Release);
        self.ctl.next_reconstruction();
    }
    fn keep_awake(&self) -> Box<dyn Send> {
        keep_awake()
    }
    fn display_name(&self, device: &str) -> Option<String> {
        self.ctl.view().devices.devices.iter().find(|d| d.id == device).map(|d| d.name.clone())
    }
    fn capacity(&self) -> Capacity {
        let s = self.ctl.view();
        let setting = &s.settings.devices;
        // (More training of a finished view gives way to anything.)
        let running = s.reconstruction.as_ref().is_some_and(|j| !j.improve && !s.reconstruct_queue.contains(&j.session_dir));
        Capacity {
            class: *self.class.get_or_init(class),
            measured_ms: self.speed(),
            queue: s.reconstruct_queue.len() as u32 + u32::from(running),
            playing: self.ctl.playing(),
            allowed_playing: setting.accept_during_play && s.settings.reconstruct_while_playing != WhilePlaying::AfterVrchat,
            off: !setting.accept_reconstruction || !setting.sync,
            battery: battery(),
            capturing: recording(&s),
        }
    }
    fn available(&self, dir: &Path) -> bool {
        let s = self.ctl.view();
        cleanup::session_folder(&s.settings.sessions_dir, dir) && !self.ctl.cleaning(dir) && self.ctl.cleanup_blocked(dir).is_none()
    }
    fn here(&self, dir: &Path) -> Result<()> {
        self.ctl.make_here_instead(dir.into()).map_err(|_| Reason::Worker)
    }
    fn enqueue(&self, dir: &Path, _from: &str) -> Result<()> {
        {
            let mut slot = self.ctl.borrowed_reconstruction.locked();
            if slot.is_some() {
                return Err(Reason::Busy);
            }
            self.ctl.borrowed_stop.locked().take();
            *slot = Some(dir.into());
        }
        self.ctl.change_queue(|q| q.push_back(dir.into()));
        self.ctl.stop_improving();
        self.ctl.next_reconstruction();
        Ok(())
    }
    fn progress(&self, dir: &Path) -> Result<Progress> {
        if self.ctl.borrowed_stop.locked().as_deref() == Some(dir) {
            return Err(Reason::Stopped);
        }
        let s = self.ctl.view();
        if let Some(j) = s.reconstruction.as_ref().filter(|j| j.session_dir == dir) {
            if j.paused && !self.ctl.held(dir) {
                self.ctl.next_reconstruction();
            } else if !j.paused {
                // Held, or allowed beside play and on the integrated GPU then: nothing else looks when VR starts without VRChat.
                self.ctl.follow_while_playing()
            }
            return Ok(Progress { permille: (reconstruction_overall_progress(j) * 1000.) as u16, first: j.first, paused: j.paused, ..Default::default() });
        }
        if s.reconstruct_queue.iter().any(|d| d == dir) {
            if !self.ctl.held(dir) {
                self.ctl.next_reconstruction()
            }
            return Ok(Progress { queued: true, ..Default::default() });
        }
        if orbiters_core::reconstruction::read_report(dir).is_some() {
            self.ctl.borrowed_reconstruction.locked().take();
            return Ok(Progress { finished: true, permille: 1000, ..Default::default() });
        }
        Err(Reason::Worker)
    }
    fn cancel(&self, dir: &Path) {
        if !self.ctl.borrowed(dir) {
            return;
        }
        self.ctl.change_queue(|q| q.retain(|d| d != dir));
        {
            let mut running = self.ctl.reconstruction.locked();
            if let Some(r) = running.as_mut().filter(|r| r.dir == dir) {
                r.told = true;
                r.stopped = true;
                r.pausing = None;
                r.handle.cancel();
            }
        }
        self.ctl.update(|s| {
            if s.reconstruction.as_ref().is_some_and(|j| j.session_dir == dir && j.paused) {
                s.reconstruction = None
            }
        });
        self.ctl.borrowed_reconstruction.locked().take();
        self.ctl.reconstruction_failures.locked().remove(dir);
        self.ctl.next_reconstruction();
    }
    fn publish(&self, dir: &Path, first: bool, install: &mut dyn FnMut() -> Result<()>) -> Result<()> {
        {
            let admission = cleanup::admission();
            if !self.available(dir) || cleanup::reserved_in(&admission, dir) {
                return Err(Reason::Changed);
            }
            install()?;
        }
        if first {
            self.ctl.bump_library()
        } else {
            let report = orbiters_core::reconstruction::read_report(dir).ok_or(Reason::Invalid)?;
            self.ctl.finished_view(dir.into(), &report);
            self.ctl.next_reconstruction();
        }
        Ok(())
    }
}

// Only inhibit system sleep. Displays keep the person's normal timeout.
// Both construction and destruction happen on the same make-3d thread.
#[cfg(windows)]
fn keep_awake() -> Box<dyn Send> {
    use windows::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_SYSTEM_REQUIRED};
    struct Awake;
    impl Drop for Awake {
        fn drop(&mut self) {
            // SAFETY: release this dedicated thread's execution state.
            unsafe {
                let _ = SetThreadExecutionState(ES_CONTINUOUS);
            }
        }
    }
    // SAFETY: no pointers, sets only this thread's execution state.
    unsafe {
        let _ = SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED);
    }
    Box::new(Awake)
}
#[cfg(target_os = "macos")]
fn keep_awake() -> Box<dyn Send> {
    struct Awake(std::process::Child);
    impl Drop for Awake {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    Box::new(std::process::Command::new("/usr/bin/caffeinate").args(["-i", "-w", &std::process::id().to_string()]).spawn().ok().map(Awake))
}
#[cfg(not(any(windows, target_os = "macos")))]
fn keep_awake() -> Box<dyn Send> {
    Box::new(())
}

#[cfg(test)]
mod review_remote_3d {
    use super::*;
    fn setup() -> (Shared, PathBuf) {
        let root = std::env::temp_dir().join(format!("remote-review-{}", std::process::id()));
        let ctl = Controller::new(Settings { sessions_dir: root.clone(), ..Default::default() });
        let borrowed = root.join("in-private-worker-id");
        *ctl.borrowed_reconstruction.locked() = Some(borrowed.clone());
        (ctl, borrowed)
    }
    #[test]
    fn recording_holds_both_directions_through_saving() {
        let (ctl, borrowed) = setup();
        let desktop = Desktop { ctl: ctl.clone(), speed: borrowed.join("speed"), last: Mutex::default(), class: Default::default() };
        use state::VideoRecState;
        for status in [VideoRecState::Starting, VideoRecState::Recording, VideoRecState::Stopping] {
            ctl.update(|s| s.video_rec.state = status);
            assert!(desktop.activity().1 && desktop.transfer_held() && desktop.capacity().capturing);
        }
        ctl.update(|s| {
            s.video_rec.state = VideoRecState::Idle;
            s.capture.state = CaptureState::Stopping;
        });
        assert!(desktop.activity().1 && desktop.transfer_held());
        ctl.update(|s| s.capture.state = CaptureState::Idle);
        assert!(!desktop.activity().1 && !desktop.transfer_held());
    }
    #[test]
    fn b8_own_capture_goes_before_paused_borrowed_work() {
        let (ctl, borrowed) = setup();
        let own = ctl.settings().sessions_dir.join("own");
        ctl.change_queue(|q| q.extend([borrowed.clone(), own.clone()]));
        assert!(ctl.held(&borrowed));
        assert!(!ctl.held(&own));
        ctl.change_queue(|q| q.retain(|d| d != &own));
        assert_eq!(ctl.held(&borrowed), battery());
    }
    /// A stand-in worker on `dir` that pauses when it is asked to.
    fn worker(ctl: &Shared, dir: &Path, improve: bool) {
        #[cfg(unix)]
        let cmd = {
            let mut cmd = std::process::Command::new("/bin/sh");
            cmd.args(["-c", r#"read asked; echo '{"event":"pausing"}'; echo '{"event":"paused","kept":true,"message":null}'"#]); // i18n: not shown
            cmd
        };
        #[cfg(windows)]
        let cmd = {
            let script = std::env::temp_dir().join(format!("remote-pause-{}.cmd", uuid::Uuid::new_v4()));
            std::fs::write(&script, "@set /p asked=\r\n@echo {\"event\":\"pausing\"}\r\n@echo {\"event\":\"paused\",\"kept\":true,\"message\":null}\r\n@(goto) 2>nul & del \"%~f0\"\r\n").unwrap(); // i18n: not shown
            std::process::Command::new(script)
        };
        let (events, exit) = (ctl.clone(), ctl.clone());
        let handle = ReconstructHandle::spawn_command(cmd, move |e| events.on_reconstruct_event(e), |_| {}, move || exit.on_reconstruct_exit()).unwrap();
        *ctl.reconstruction.locked() = Some(Reconstruction {
            handle,
            dir: dir.to_path_buf(),
            told: false,
            integrated: false,
            pausing: None,
            seen: None,
            freed: false,
            freed_at: None,
            paused_at: None,
            last_progress: Instant::now(),
            stopped: false,
            improve,
        });
    }
    /// In VR without VRChat (another game, SteamVR's own room) the graphics card and the line are as much the person's: what is lent takes
    /// nothing, moves nothing and trains nothing, until the headset has been off a minute.
    #[test]
    fn a1_vr_without_vrchat_counts_as_play() {
        let (ctl, borrowed) = setup();
        let desktop = Desktop { ctl: ctl.clone(), speed: borrowed.join("speed"), last: Mutex::default(), class: Default::default() };
        let seen = || [desktop.activity().0, desktop.transfer_held(), desktop.capacity().playing, ctl.borrowed_held(&borrowed)];
        assert_eq!(seen(), [false; 4]);
        ctl.update(|s| s.steamvr.running = true);
        assert_eq!(seen(), [true; 4]);
        *ctl.headset_off_since.locked() = Some(Instant::now() - reconstruct_ctl::HEADSET_BREAK * 2);
        assert_eq!(seen(), [false; 4]);
        *ctl.headset_off_since.locked() = None;
        // Allowed beside play: it goes on, and the other computer still knows that somebody plays here.
        ctl.update(|s| s.settings.devices.accept_during_play = true);
        assert_eq!(seen(), [true, false, true, false]);
    }
    /// SteamVR starts while a lent view trains here: it leaves the graphics card, for good or for the integrated GPU as the settings say.
    #[test]
    fn a1_vr_takes_the_graphics_card_from_lent_work() {
        for beside in [false, true] {
            let (ctl, borrowed) = setup();
            let desktop = Desktop { ctl: ctl.clone(), speed: borrowed.join("speed"), last: Mutex::default(), class: Default::default() };
            ctl.update(|s| {
                s.settings.devices.accept_during_play = beside;
                s.settings.reconstruct_while_playing = WhilePlaying::IntegratedGpu;
                s.reconstruction = Some(ReconstructionJob::new(borrowed.clone(), false));
            });
            worker(&ctl, &borrowed, false);
            desktop.progress(&borrowed).unwrap();
            let paused = || ctl.view().reconstruction.as_ref().is_some_and(|j| j.paused);
            assert!(!paused());
            ctl.update(|s| s.steamvr.running = true);
            desktop.progress(&borrowed).unwrap();
            assert!(paused(), "allowed beside play: {beside}");
        }
    }
    /// More training of a finished view while nobody is here (improve_ctl) does not count as work, and gives way to a view for another computer.
    #[test]
    fn more_training_gives_way_to_another_computer() {
        let (ctl, _) = setup();
        ctl.borrowed_reconstruction.locked().take();
        let own = ctl.settings().sessions_dir.join("improved");
        let lent = ctl.settings().sessions_dir.join("in-private-lent-id");
        ctl.update(|s| {
            let mut job = ReconstructionJob::new(own.clone(), false);
            job.improve = true;
            s.reconstruction = Some(job);
        });
        worker(&ctl, &own, true);
        // (What is lent stays in line: nothing real is started here.)
        ctl.update(|s| s.capture.state = CaptureState::Recording);
        let desktop = Desktop { ctl: ctl.clone(), speed: lent.join("speed"), last: Mutex::default(), class: Default::default() };
        assert_eq!(desktop.capacity().queue, 0, "it keeps nobody waiting");
        desktop.enqueue(&lent, "Studio PC").unwrap();
        let since = Instant::now();
        while ctl.running_reconstruction().is_some() {
            assert!(since.elapsed() < Duration::from_secs(10), "it still trains");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(*ctl.view().reconstruct_queue, vec![lent]);
    }
    #[test]
    fn a1_unqueue_while_paused_is_final() {
        let (ctl, borrowed) = setup();
        let desktop = Desktop { ctl: ctl.clone(), speed: borrowed.join("speed"), last: Mutex::default(), class: Default::default() };
        ctl.change_queue(|q| q.push_back(borrowed.clone()));
        ctl.unqueue_reconstruction(&borrowed);
        assert_eq!(desktop.pause(&borrowed), Err(Reason::Stopped));
        assert_eq!(desktop.progress(&borrowed), Err(Reason::Stopped));
    }
    /// Sent away so that the game keeps its FPS, it comes back in each of the four ways: refused, failed, stopped there, out of reach. With the
    /// setting that makes them beside the game, it still waits for the end of VR, or of the game on a screen, and says so; outside a game
    /// nothing holds it, and a press on "Now" since is the person's word.
    #[test]
    fn what_comes_home_waits_for_the_end_of_the_game() {
        use crate::{made_on::made_up, state::MakeWhen};
        use orbiters_core::settings::WhilePlaying;
        use orbiters_device_reconstruct::State;
        for reason in [Reason::Off, Reason::Worker, Reason::Stopped, Reason::Offline] {
            let root = std::env::temp_dir().join(format!("remote-home-{}", uuid::Uuid::new_v4()));
            let dir = root.join("Palm Bay");
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("manifest.json"), "{}").unwrap();
            let home = |set: &dyn Fn(&mut Snapshot), now: bool| {
                let ctl = Controller::new(Settings { sessions_dir: root.clone(), reconstruct_while_playing: WhilePlaying::GraphicsCard, ..Default::default() });
                ctl.update(|s| {
                    made_up::with_helpers(s);
                    made_up::job(s, &dir, false, State::Local(Some(reason)), 0);
                    set(s);
                });
                if now {
                    ctl.choose_when(&dir, Some(MakeWhen::Now));
                }
                let desktop = Desktop { ctl: ctl.clone(), speed: root.join("speed"), last: Mutex::default(), class: Default::default() };
                desktop.here(&dir).unwrap();
                ctl
            };
            let vr = |s: &mut Snapshot| {
                s.vrchat.running = true;
                s.steamvr.running = true;
            };
            let ctl = home(&vr, false);
            assert!(ctl.running_reconstruction().is_none() && ctl.held(&dir) && !ctl.after_vr_due(), "{reason:?}");
            assert_eq!(*ctl.view().reconstruct_queue, vec![dir.clone()]);
            assert!(ctl.view().came_home(&dir).unwrap().ends_with("It is made here once you leave VR."), "{reason:?}");
            ctl.update(|s| (s.steamvr.running, s.vrchat.running) = (false, false));
            assert!(ctl.after_vr_due() && !ctl.held(&dir), "{reason:?}: its turn");

            // On a screen: until the game is closed.
            let ctl = home(
                &|s| {
                    s.vrchat.running = true;
                    if !orbiters_core::osc::VRCHAT_RUNS_HERE {
                        s.launcher.game = orbiters_core::launcher::Game::Running(orbiters_core::launcher::LaunchMode::Desktop);
                    }
                    s.devices.reconstruction.as_mut().unwrap().here.playing = true;
                },
                false,
            );
            assert!(ctl.running_reconstruction().is_none() && ctl.held(&dir) && !ctl.after_vr_due(), "{reason:?}");
            assert!(ctl.view().came_home(&dir).unwrap().ends_with("It is made here once VRChat is closed."), "{reason:?}");
            ctl.update(|s| {
                s.vrchat.running = false;
                s.launcher.game = Default::default();
            });
            assert!(ctl.after_vr_due() && !ctl.held(&dir), "{reason:?}: its turn");

            // Outside a game, and asked for now since (a capture under way keeps it in line for the test).
            for (set, now) in [(&(|_: &mut Snapshot| {}) as &dyn Fn(&mut Snapshot), false), (&vr, true)] {
                let ctl = home(
                    &|s| {
                        set(s);
                        s.capture.state = CaptureState::Recording;
                    },
                    now,
                );
                assert!(!ctl.held(&dir), "{reason:?}, now: {now}");
                assert_eq!(*ctl.view().reconstruct_queue, vec![dir.clone()]);
                assert!(ctl.view().came_home(&dir).unwrap().ends_with("It is made here instead."));
            }
            std::fs::remove_dir_all(&root).unwrap();
        }
    }
    /// Two finished views, one made here and one on another computer.
    fn two_views() -> (std::path::PathBuf, std::path::PathBuf, std::path::PathBuf) {
        let root = std::env::temp_dir().join(format!("orbiters-made-where-{}", uuid::Uuid::new_v4()));
        let view = |name: &str, made_on: &str| {
            let dir = root.join(name);
            std::fs::create_dir_all(orbiters_core::reconstruction::dir(&dir)).unwrap();
            let report = format!(r#"{{"gaussians":9,"psnr_held_out":30.0{made_on}}}"#);
            std::fs::write(orbiters_core::reconstruction::dir(&dir).join(orbiters_core::reconstruction::REPORT_FILE), report).unwrap();
            assert!(orbiters_core::reconstruction::read_report(&dir).is_some());
            dir
        };
        let (here, there) = (view("Here", ""), view("There", r#","made_on":"studio","computer":"Studio PC""#));
        (root, here, there)
    }
    /// A view made here is prepared for its share beside VRChat in VR, where SteamVR's frame timing paces it, and waits only for a VRChat
    /// without SteamVR. Its files are made while friends are chosen, too.
    #[test]
    fn a2_a_view_made_here_is_prepared_beside_vr() {
        let (ctl, _) = setup();
        let (root, here, _) = two_views();
        for (vrchat, remote, steamvr, waits) in [(false, false, false, false), (true, false, true, false), (false, false, true, false), (true, false, false, true), (true, true, false, false)] {
            ctl.update(|s| (s.vrchat.running, s.vrchat.remote, s.steamvr.running) = (vrchat, remote, steamvr));
            assert_eq!(ctl.preparing_waits()(&here), waits, "VRChat {vrchat}, elsewhere {remote}, SteamVR {steamvr}");
            assert!(!ctl.not_ahead(&here));
        }
        // A Mac knows the VRChat it started before it hears from it: the same graphics card, and no frame timing to pace by.
        if !orbiters_core::osc::VRCHAT_RUNS_HERE {
            ctl.update(|s| {
                (s.vrchat.running, s.vrchat.remote) = (false, false);
                s.launcher.game = orbiters_core::launcher::Game::Running(orbiters_core::launcher::LaunchMode::Desktop);
            });
            assert!(ctl.preparing_waits()(&here));
        }
        std::fs::remove_dir_all(&root).unwrap();
    }
    /// One made on another computer went there to spare the game its FPS: it waits for the end of the game and of VR.
    #[test]
    fn a2_a_view_made_on_another_computer_waits_for_the_end_of_the_game() {
        let (ctl, _) = setup();
        let (root, _, there) = two_views();
        for (vrchat, remote, steamvr, waits) in [(false, false, false, false), (true, false, true, true), (false, false, true, true), (true, false, false, true), (true, true, false, false)] {
            ctl.update(|s| (s.vrchat.running, s.vrchat.remote, s.steamvr.running) = (vrchat, remote, steamvr));
            assert_eq!(ctl.preparing_waits()(&there), waits, "VRChat {vrchat}, elsewhere {remote}, SteamVR {steamvr}");
            assert_eq!(ctl.not_ahead(&there), waits);
        }
        std::fs::remove_dir_all(&root).unwrap();
    }
    /// What waits for the end of the game or of VR stops once and starts once, also when the headset has been off a minute.
    #[test]
    fn a2_what_was_made_on_another_computer_goes_on_after_the_game() {
        let (ctl, _) = setup();
        assert_eq!(ctl.preparing_turn(), None);
        ctl.update(|s| (s.vrchat.running, s.steamvr.running) = (true, true));
        assert_eq!(ctl.preparing_turn(), Some(true), "in VR");
        assert_eq!(ctl.preparing_turn(), None, "once");
        ctl.update(|s| s.vrchat.running = false);
        assert_eq!(ctl.preparing_turn(), None, "another game in VR");
        ctl.update(|s| s.steamvr.running = false);
        assert_eq!(ctl.preparing_turn(), Some(false), "it starts");
        // On a screen.
        ctl.update(|s| {
            s.vrchat.running = true;
            if !orbiters_core::osc::VRCHAT_RUNS_HERE {
                s.vrchat.running = false;
                s.launcher.game = orbiters_core::launcher::Game::Running(orbiters_core::launcher::LaunchMode::Desktop);
            }
        });
        assert_eq!(ctl.preparing_turn(), Some(true));
        ctl.update(|s| {
            s.vrchat.running = false;
            s.launcher.game = Default::default();
        });
        assert_eq!(ctl.preparing_turn(), Some(false));
        // A break from the headset.
        ctl.update(|s| (s.vrchat.running, s.steamvr.running) = (true, true));
        assert_eq!(ctl.preparing_turn(), Some(true));
        *ctl.headset_off_since.locked() = Some(Instant::now() - HEADSET_BREAK * 2);
        assert_eq!(ctl.preparing_turn(), Some(false));
        // On another computer of the network it costs this one nothing.
        *ctl.headset_off_since.locked() = None;
        ctl.update(|s| (s.vrchat.running, s.vrchat.remote, s.steamvr.running) = (true, true, false));
        assert_eq!(ctl.preparing_turn(), None);
    }
    #[test]
    fn c5_start_failure_hides_private_folder() {
        let (ctl, borrowed) = setup();
        ctl.change_queue(|q| q.push_back(borrowed));
        ctl.next_reconstruction();
        assert!(!format!("{:?}", ctl.take_notices()).contains("in-private-worker-id"));
    }
}
