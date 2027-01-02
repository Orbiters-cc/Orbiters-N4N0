//! The tray service: what runs while Orbiters - N4N0 waits in the tray. It owns the controller (capture worker,
//! OSC, VRChat and SteamVR watchers), the tray icon and single-instance handling, and serves the window and the VR
//! overlay over the IPC link. It never creates a GPU device: the window process does, and exits when closed; the
//! overlay process runs while SteamVR does.

use orbiters_core::app_log::OrLog as _;
use orbiters_core::app_log::Word;
use orbiters_core::locks::*;
use crate::controller::{self, Controller, NoticeKind};
use crate::ipc::{self, Endpoint, N4n0Command, Role, ToClient, ToService};
use crate::mailbox::Mailbox;
use crate::single;
use orbiters_core::settings::Settings;
use orbiters_i18n::tr;
use std::io::BufReader;
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

mod buddy;
mod window_watch;
pub(crate) use window_watch::Asks;
use window_watch::{where_it_stands, Draws};

struct Link {
    id: u64,
    role: Role,
    pid: u32,
    since: Instant,
    mailbox: Arc<Mailbox>,
    #[cfg(test)]
    writes: Arc<AtomicU64>,
}

/// Connections that have not said their token yet, at most: each holds a thread for up to `HELLO_TIMEOUT`.
const MAX_UNAUTHENTICATED: usize = 16;
/// The longest line a client may send (settings, a list of picture paths).
const MAX_COMMAND: usize = 4 << 20;
/// The window's link waits this long after a snapshot before the next.
const WINDOW_PACE: Duration = Duration::from_millis(33);

/// [`Service::overlay`]: none for a SteamVR that is only expected.
type OverlayStarted = (Child, Instant, Option<crate::steamvr_start::Session>, u32, u32);

pub struct Service {
    pub ctl: controller::Shared,
    endpoint: Endpoint,
    exe: PathBuf,
    links: Mutex<Vec<Link>>,
    next_link: AtomicU64,
    /// Connections waiting to say their token.
    unauthenticated: AtomicUsize,
    /// The window process we started and when (a second request while it starts does not start another).
    window: Mutex<Option<(Child, Instant)>>,
    /// A page asked for while no window was there: the window starting now gets it once it is linked.
    page_for_window: Mutex<Option<String>>,
    /// The window the person asked for, until it is up (service/window_watch.rs).
    asked: Mutex<window_watch::Asked>,
    /// This very service, for the threads it starts.
    me: std::sync::Weak<Service>,
    /// The app was opened again while it quit: it starts again once it has.
    opened_while_quitting: AtomicBool,
    /// When a window that lost its GPU device was last opened again ([`Service::reopen_window_after_loss`]).
    reopened: Mutex<Option<(Instant, u8)>>,
    /// The overlay process we started, when, and for which SteamVR (PID and creation time), consecutive failures, and
    /// consecutive starts that ended with an error soon after starting ([`short_errors`], OVERLAY-17).
    overlay: Mutex<Option<OverlayStarted>>,
    /// The input of the overlay started last: a word there tells one that waits for SteamVR, and has no link yet, that the app quits
    /// ([`crate::steamvr_start::hear_quit`]).
    overlay_input: Mutex<Option<ChildStdin>>,
    /// Starts against a SteamVR whose overlay saw it quit, spaced out until another SteamVR runs ([`AfterQuit`], OVERLAY-22).
    overlay_after_quit: Mutex<AfterQuit>,
    /// How long the overlay child that ended had lived, measured when its end was first seen ([`lived_at_exit`]).
    overlay_lived: Mutex<Option<Duration>>,
    /// The process of the panels around VRChat's menus in desktop mode, and when it started.
    orbit: Mutex<Option<(Child, Instant)>>,
    /// Home in the headset of a Mac without a game, and when its process started.
    #[cfg(target_os = "macos")]
    headset: Mutex<Option<(Child, Instant)>>,
    /// N4N0's overlay in the headset of a Mac, when its process started, and how many ended by themselves soon after starting, in a row.
    #[cfg(target_os = "macos")]
    headset_overlay: Mutex<Option<(Child, Instant, u32)>>,
    /// The avatar's process out on the desktop.
    buddy: Mutex<buddy::Buddy>,
    /// The SteamVR (its `vrserver` PID and creation time) whose start of the app was looked at ([`Service::keep_steamvr_start`]).
    steamvr_start_seen: Mutex<Option<crate::steamvr_start::Session>>,
    /// Tracking smoothing's driver, kept in step with the settings ([`Service::keep_tracking`]).
    smoothing: Mutex<crate::tracking::Smoothing>,
    /// Which link holds the app's Talk button down (the window's and the desktop panels' are one Talk to N4N0): only
    /// that link going away lets it go (AD-1).
    talk: Mutex<TalkHolder>,
    /// Which link opened the Ask N4N0 page and has not closed it.
    ask: Mutex<TalkHolder>,
    quitting: AtomicBool,
    /// Windows shuts down, restarts or signs the person out: no update is installed any more.
    #[cfg(windows)]
    windows_ends: AtomicBool,
    /// The update being installed at the person's Quit ([`Service::install_at_quit`]).
    #[cfg(any(windows, target_os = "macos"))]
    at_quit: AtQuit,
    /// This service is the app's own process ([`run`]): its Quit ends every program of the app (`crate::children`) and the
    /// process itself, however long what it waits for takes. A test's, `--link-smoke`'s or `--idle-service`'s is not.
    the_app: AtomicBool,
    /// File work being done now on the links' work threads; Quit waits for it, bounded, and none starts after
    /// (verify2-controller).
    file_work: Mutex<usize>,
    file_work_done: std::sync::Condvar,
    /// The beta's usage statistics, a session per link, waiting for Orbiters (`usage::spool`).
    usage: Arc<crate::usage::spool::Spool>,
    #[cfg(windows)]
    main_thread: u32,
    #[cfg(not(windows))]
    quit_tx: Mutex<Option<mpsc::Sender<()>>>,
}

impl Service {
    /// Where a test's second link connects.
    #[cfg(test)]
    pub(crate) fn endpoint_for_tests(&self) -> Endpoint {
        self.endpoint.clone()
    }
    /// A service around `ctl`, which clients find at `endpoint` and which starts its processes from `exe`: as [`run`]
    /// makes it. `--link-smoke` and the tests make one around a controller that is never started.
    pub(crate) fn around(ctl: controller::Shared, endpoint: Endpoint, exe: PathBuf) -> Arc<Self> {
        Arc::new_cyclic(|me| Self {
            me: me.clone(),
            asked: Mutex::default(),
            opened_while_quitting: AtomicBool::new(false),
            ctl,
            endpoint,
            exe,
            links: Mutex::new(Vec::new()),
            next_link: AtomicU64::new(1),
            unauthenticated: AtomicUsize::new(0),
            window: Mutex::new(None),
            page_for_window: Mutex::new(None),
            reopened: Mutex::new(None),
            overlay: Mutex::new(None),
            overlay_input: Mutex::new(None),
            overlay_after_quit: Mutex::new(AfterQuit::default()),
            overlay_lived: Mutex::new(None),
            #[cfg(target_os = "macos")]
            headset: Mutex::new(None),
            #[cfg(target_os = "macos")]
            headset_overlay: Mutex::new(None),
            orbit: Mutex::new(None),
            buddy: Mutex::default(),
            steamvr_start_seen: Mutex::new(None),
            smoothing: Mutex::new(Default::default()),
            talk: Mutex::new(TalkHolder::default()),
            ask: Mutex::new(TalkHolder::default()),
            quitting: AtomicBool::new(false),
            #[cfg(windows)]
            windows_ends: AtomicBool::new(false),
            #[cfg(any(windows, target_os = "macos"))]
            at_quit: AtQuit::default(),
            the_app: AtomicBool::new(false),
            file_work: Mutex::new(0),
            file_work_done: std::sync::Condvar::new(),
            usage: Arc::default(),
            #[cfg(windows)]
            main_thread: unsafe { windows::Win32::System::Threading::GetCurrentThreadId() },
            #[cfg(not(windows))]
            quit_tx: Mutex::new(None),
        })
    }

    /// Serves every client that connects to `listener`, each on a thread of its own, for as long as the process runs.
    pub(crate) fn accept(self: &Arc<Self>, listener: TcpListener) -> std::io::Result<()> {
        let svc = self.clone();
        std::thread::Builder::new()
            .name("ipc".into())
            .spawn(move || {
                for stream in listener.incoming().flatten() {
                    // Each one waits up to `HELLO_TIMEOUT` for its token on a thread: a flood of connections that never
                    // say it is turned away rather than given threads.
                    if svc.unauthenticated.fetch_add(1, Ordering::Relaxed) >= MAX_UNAUTHENTICATED {
                        svc.unauthenticated.fetch_sub(1, Ordering::Relaxed);
                        continue;
                    }
                    let s = svc.clone();
                    let spawned = std::thread::Builder::new().name("ipc-client".into()).spawn(move || s.serve(stream));
                    if spawned.is_err() {
                        svc.unauthenticated.fetch_sub(1, Ordering::Relaxed);
                    }
                }
            })
            .map(|_| ())
    }

    /// The service's own looks, each on a thread: the overlay and the panels' processes, tracking smoothing, Windows' sound
    /// devices while SteamVR runs, a recording's coverage on the desktop.
    pub(crate) fn keep(self: &Arc<Self>) -> std::io::Result<()> {
        // (A sandboxed one too: it stays on that desktop, and touches no game.)
        #[cfg(windows)]
        self.keep_buddy()?;
        // A sandboxed service starts nothing that reaches a game or the computer's sound (`run`).
        if crate::children::sandboxed_service().is_some() {
            return Ok(());
        }
        let svc = self.clone();
        let rest = self.ctl.rest("overlay-keeper", |s| {
            (
                s.vrchat.running,
                s.vrchat.remote,
                s.steamvr.running,
                s.steamvr.pid,
                s.launcher.desktop_game,
                // (Not the numbers of a game that runs: they change every few seconds.)
                (s.launcher.vr.lobby, s.launcher.vr.wants_lobby(&s.settings.launch), s.launcher.vr.knows_panel, s.launcher.vr.wants_overlay(&s.launcher.game, true)),
                controller::rest::Part::of(&s.settings),
                s.n4n0.desktop_mode,
                crate::overlay::orbit::desktop_badge_wanted(s),
                crate::coverage_window::wanted_on_desktop(s),
            )
        });
        std::thread::Builder::new().name("overlay-keeper".into()).spawn(move || {
            let coverage_started = std::sync::Once::new();
            while !svc.quitting.load(Ordering::Relaxed) {
                svc.keep_overlay();
                svc.keep_orbit();
                #[cfg(target_os = "macos")]
                {
                    svc.keep_headset();
                    svc.keep_headset_overlay();
                }
                svc.keep_steamvr_start();
                // VR play's favourite headset and SteamVR's startup switches, into SteamVR's files while it is closed (batch 1216).
                crate::vr_start::settle(&svc.ctl, false);
                svc.keep_tracking();
                // In desktop mode, a recording's coverage in a corner of the screen: started lazily on first desktop recording.
                if crate::coverage_window::wanted_on_desktop(&svc.ctl.view()) {
                    coverage_started.call_once(|| crate::coverage_window::start(svc.ctl.clone()));
                }
                rest.wait(Some(svc.keeper_rests()));
            }
        })?;
        // SteamVR is seen as it begins, and not at the next look at the processes, up to 3 s later.
        let ctl = Arc::downgrade(&self.ctl);
        crate::steamvr_start::on_begin("steamvr-begins", move || {
            if let Some(ctl) = ctl.upgrade() {
                ctl.steamvr_begins();
            }
        });
        // Windows' default sound devices while SteamVR runs (Settings, "When SteamVR starts").
        controller::vr_audio::schedule(&self.ctl);
        // Bottom-right desktop notification cards on every notification sound (click brings window to front on target).
        let weak = Arc::downgrade(self);
        let open = Arc::new(move |route: String| {
            if let Some(svc) = weak.upgrade() {
                svc.show_page(route);
            }
        });
        #[cfg(target_os = "macos")]
        crate::desktop_notify::start_mac(open);
        #[cfg(windows)]
        crate::notify_card::start(crate::notify_card::Door {
            open,
            press: {
                let ctl = Arc::downgrade(&self.ctl);
                Arc::new(move |does, route| {
                    if let Some(ctl) = ctl.upgrade() {
                        ctl.notify_press(does, route);
                    }
                })
            },
            look: {
                let ctl = Arc::downgrade(&self.ctl);
                Arc::new(move || ctl.upgrade().map(|ctl| ctl.view()))
            },
            pictures: {
                let ctl = Arc::downgrade(&self.ctl);
                Arc::new(move || ctl.upgrade().map(|ctl| Arc::new(crate::backend::Local::new(ctl)) as crate::backend::Ctl))
            },
        });
        #[cfg(not(any(windows, target_os = "macos")))]
        let _ = open;
        Ok(())
    }

    /// How long until the keepers' next look: two seconds while a game or SteamVR runs or a process of theirs does (or may still
    /// have to be seen ended); else once a minute, for the smoothing driver's block and an install to try again.
    fn keeper_rests(&self) -> Duration {
        let snap = self.ctl.view();
        let game = snap.vrchat.running || snap.steamvr.running || snap.launcher.desktop_game.is_some();
        let linked = self.links.locked().iter().any(|l| !matches!(l.role, Role::Window | Role::Buddy));
        let overlay = self.overlay.locked().as_mut().is_some_and(|(child, ..)| matches!(child.try_wait(), Ok(None)));
        let orbit = self.orbit.locked().as_mut().is_some_and(|(child, _)| matches!(child.try_wait(), Ok(None)));
        #[cfg(target_os = "macos")]
        let lobby = snap.launcher.vr.wants_overlay(&snap.launcher.game, true) || snap.launcher.vr.lobby.is_some() || (snap.settings.launch.mac_vr_lobby && snap.launcher.vr.knows_panel);
        #[cfg(not(target_os = "macos"))]
        let lobby = false;
        if game || linked || overlay || orbit || lobby { Duration::from_secs(2) } else { Duration::from_secs(60) }
    }

    /// How many clients of `role` are linked now.
    pub(crate) fn linked(&self, role: Role) -> usize {
        self.links.locked().iter().filter(|l| l.role == role).count()
    }

    /// The window to the front on `page` (started when it is closed): the overlay's Open in app, the assistant's pages.
    pub fn show_page(&self, page: String) {
        self.forget_ended_windows();
        let linked = self.links.locked().iter().find(|l| l.role == Role::Window).map(|l| (l.pid, l.mailbox.clone()));
        match linked {
            Some((pid, mailbox)) => {
                log_info!("a page of the window is asked for: a window is there, {stands}", stands = Word(where_it_stands(pid))); // i18n: not shown (the log)
                allow_foreground(pid);
                mailbox.post(ToClient::ShowPage { page: page.clone() });
                self.see_to_the_window(Asks::Page, Some(page));
            }
            None => {
                *self.page_for_window.locked() = Some(page);
                self.show_window_for(Asks::Page);
            }
        }
    }

    /// N4N0's assistant opens the window's pages by [`Service::show_page`] (controller/assistant.rs).
    pub(crate) fn lend_pages(self: &Arc<Self>) {
        let weak = Arc::downgrade(self);
        crate::controller::assistant::set_page_opener(Box::new(move |page| {
            if let Some(svc) = weak.upgrade() {
                svc.show_page(page);
            }
        }));
    }

    /// The window `link` lost its GPU device and ends (batch 1209): a new window opens once its link is gone, on the page it
    /// kept. A device lost again within [`REOPEN_APART`] (a graphics card that keeps failing, 60139) opens it on the computer's
    /// other card; lost there too, the app stays in the tray, from where the person opens it.
    fn reopen_window_after_loss(self: &Arc<Self>, link: u64) {
        let on = reopen_on(&mut self.reopened.locked(), Instant::now());
        match on {
            Reopen::Same => log_info!("the window lost its GPU device: a new window opens once it is gone"),
            Reopen::OtherCard => log_info!("the window lost its GPU device again: a new one opens on the other graphics card"), // i18n: not shown (the log)
            Reopen::Closed => {
                log_warn!("the window lost its GPU device again within {apart:?}: it stays closed until it is opened", apart = REOPEN_APART);
                return;
            }
        }
        self.reopen_window_once_gone(link, on == Reopen::OtherCard);
    }

    /// A new window opens once the one of `link` is gone, on the page it kept; `other_gpu`: on the graphics card the settings do not choose.
    fn reopen_window_once_gone(self: &Arc<Self>, link: u64, other_gpu: bool) {
        let svc = self.clone();
        std::thread::Builder::new().name("window-reopen".into()).spawn(move || {
            let started = Instant::now();
            let there = || svc.links.locked().iter().find(|l| l.id == link).map(|l| l.pid);
            while there().is_some() && started.elapsed() < Duration::from_secs(5) {
                std::thread::sleep(Duration::from_millis(100));
            }
            // Its own end does not come: it is ended (asked to come to the front, it never would).
            if let Some(pid) = there() {
                log_info!("the window that was to open again had not left: ended"); // i18n: not shown (the log)
                svc.forget_window(link);
                crate::children::end(pid);
            }
            if other_gpu && !svc.quitting.load(Ordering::Relaxed) {
                svc.start_window_if_none(Some(Draws::OtherCard));
            }
            svc.show_window_for(Asks::App);
        }).or_log("a thread could not be started");
    }

    /// Brings the window to the front, starting a window process when there is none, and sees to it that it comes up (service/window_watch.rs).
    /// The log has who asked and what came of it (60666: the app was started again, and nothing told what that did).
    pub(crate) fn show_window_for(&self, who: Asks) {
        let by = Word(who.said());
        if self.quitting.load(Ordering::Relaxed) {
            log_info!("{by} asks for the window: none opens, the app quits", by = by); // i18n: not shown (the log)
            return;
        }
        self.forget_ended_windows();
        let link = self.links.locked().iter().find(|l| l.role == Role::Window).map(|l| (l.pid, l.mailbox.clone(), l.since.elapsed()));
        if let Some((pid, mailbox, age)) = link {
            log_info!("{by} asks for the window: one is there for {s} s, {stands}: it is told to come", by = by, s = age.as_secs(), stands = Word(where_it_stands(pid))); // i18n: not shown (the log)
            allow_foreground(pid);
            mailbox.post(ToClient::Show { wanted: who.raises() });
        } else {
            let came = self.start_window_if_none(None);
            log_info!("{by} asks for the window: {came}", by = by, came = came); // i18n: not shown (the log)
        }
        self.see_to_the_window(who, None);
    }

    /// The window process started by [`run`] before this service was made (batch 1230: as soon as the service knows it is the
    /// one running), kept as [`Service::show_window_for`] keeps the ones it starts.
    fn adopt_window(&self, child: Child, started: Instant) {
        *self.window.locked() = Some((child, started));
    }

    /// Once per SteamVR session: SteamVR is told a start with it chosen while it was not running, or else what it says
    /// is kept in the settings (its own settings may have changed it): [`crate::startup`]. It is asked only while it runs.
    fn keep_steamvr_start(&self) {
        if self.quitting.load(Ordering::Relaxed) || !orbiters_core::here::HERE.steam_vr {
            return;
        }
        let snap = self.ctl.view();
        // The snapshot's answers first: asking for the session lists every process of the computer, and it was asked
        // every 2 s with no SteamVR at all, or with the overlay (which does this itself) on: half of the idle
        // service's processor (LIGHT-DESKTOP-5, CTL-3).
        if !steamvr_start_may_be_due(snap.settings.steamvr_overlay, snap.steamvr.running) {
            return;
        }
        let Some(session) = crate::steamvr_start::ready_session() else { return };
        if (*self.steamvr_start_seen.locked() == Some(session) && !snap.settings.startup.steamvr_pending && !crate::vr_start::switches_due(session.0, &snap.settings.vr_start.steamvr_pending))
            || Some(session.0) != snap.steamvr.pid {
            return;
        }
        // Closing an overlay is asynchronous: do not overlap its connection.
        if self.links.locked().iter().any(|l| l.role == Role::Overlay)
            || self.overlay.locked().as_mut().is_some_and(|(child, _, _, _, _)| child_exited(child.try_wait()).is_none()) { return; }
        // Not yet answering (it is starting, or going): asked again next turn.
        let Ok(client) = orbiters_openvr::Client::connect(orbiters_openvr::AppType::Background) else { return };
        if crate::steamvr_start::current_session() != Some(session) { return; }
        *self.steamvr_start_seen.locked() = Some(session);
        self.smoothing.locked().set_kinds((0..64).map(|i| crate::tracking::DeviceKind::of(client.device_class(i))).collect());
        if let Some(startup) = crate::startup::reconcile(&client, &snap.settings.startup) {
            self.ctl.update_settings(|s| s.startup = startup);
        }
        if let Some(models) = crate::vr_start::models(&client) {
            orbiters_core::diagnostics::vr_models::set(models);
        }
        // The headset SteamVR uses, recorded; SteamVR's startup switches chosen while it ran, told (batch 1216).
        let (headset, told) = crate::vr_start::on_steamvr(&client, session.0, &snap.settings.vr_start);
        if headset.is_some() || !told.is_empty() {
            crate::vr_start::steamvr_report(&self.ctl, headset, &told);
        }
    }

    /// Tracking smoothing as the settings say: the driver registered for SteamVR, on or off, each device's strength;
    /// what it does now goes to N4N0's Tracking page. Run every keeper turn (which wakes immediately when settings change)
    /// and when the overlay says which device is which.
    fn keep_tracking(&self) {
        // A run over private folders (`--idle-service`) never takes the driver's block from the app the person runs.
        if self.quitting.load(Ordering::Relaxed) || orbiters_core::paths::roots().is_some() {
            return;
        }
        let snap = self.ctl.view();
        let world = crate::tracking::World {
            settings: &snap.settings.tracking,
            steamvr: snap.steamvr.running,
            steamvr_pid: snap.steamvr.pid,
            overlay: snap.steamvr.overlay,
        };
        let mut smoothing = self.smoothing.locked();
        let was_previous = smoothing.previous_loaded;
        let note = smoothing.keep(&world);
        if was_previous != smoothing.previous_loaded {
            use crate::state::{WalkPath, WhyPlaySpace};
            if matches!(self.ctl.view().steamvr.walk_path, Some(WalkPath::PlaySpace(WhyPlaySpace::OldDriver | WhyPlaySpace::NotRunning))) {
                self.ctl.set_walk_path(crate::tracking::walk_path_said(WalkPath::PlaySpace(WhyPlaySpace::NotRunning), smoothing.previous_loaded));
            }
        }
        drop(smoothing);
        self.ctl.set_tracking_note(note);
    }

    /// Starts the SteamVR overlay process while SteamVR runs (and the setting allows it); closes it otherwise.
    fn keep_overlay(&self) {
        if self.quitting.load(Ordering::Relaxed) || !orbiters_core::here::HERE.vr_overlay {
            return;
        }
        let snap = self.ctl.view();
        let wanted = snap.steamvr.running && snap.settings.steamvr_overlay;
        // A native fault can bypass the child's writer. Journal its first
        // observed exit even when SteamVR has also gone and no restart is due.
        let (exited, first_exit) = {
            let mut overlay = self.overlay.locked();
            if let Some((child, started, ..)) = overlay.as_mut() {
                let code = child_exited(child.try_wait());
                let mut seen = self.overlay_lived.locked();
                let first = seen.is_none();
                let lived = lived_at_exit(&mut seen, code.is_some(), started.elapsed());
                (code, code.filter(|_| first).map(|c| (c, lived)))
            } else {
                (None, None)
            }
        };
        if let Some((code, elapsed)) = first_exit {
            crate::overlay::vr_log::append("overlay-exits.log", Some(crate::overlay::vr_log::ROTATE_AT),
                format!("{} {} after {} ms\n", orbiters_core::now_utc_iso(), overlay_exit(code), elapsed.as_millis())); // i18n: not shown (local exit journal)
        }
        let expected = self.ctl.steamvr_expected();
        let links = self.links.locked();
        let connected = links.iter().find(|l| l.role == Role::Overlay);
        if !wanted {
            // Play in VR was pressed: the graphics card and the avatar worn last get ready while SteamVR starts, for whoever wears one there. An
            // overlay whose SteamVR does not come ends by itself.
            if cfg!(windows) && expected && snap.settings.steamvr_overlay && snap.settings.avatar_in_vr && connected.is_none() {
                drop(links);
                let mut overlay = self.overlay.locked();
                if overlay.is_none() || exited.is_some() {
                    self.start_overlay(&mut overlay, None, 0, 0);
                }
                return;
            }
            if let Some(link) = connected {
                if !snap.settings.steamvr_overlay {
                    link.mailbox.post(ToClient::Close);
                }
            }
            return;
        }
        if connected.is_some() {
            if let Some((_, started, _, failures, errors)) = self.overlay.locked().as_mut() {
                *failures = 0;
                self.overlay_after_quit.locked().reset();
                // Connected is not started: one that ends with an error after connecting counts until it lived a while.
                if started.elapsed() >= OVERLAY_LIVED {
                    *errors = 0;
                }
            }
            return;
        }
        // (However young: the overlay waits itself until SteamVR may be asked, and gets ready meanwhile.)
        let Some(session) = crate::steamvr_start::current_session().filter(|s| Some(s.0) == snap.steamvr.pid) else { return };
        drop(links);
        let mut overlay = self.overlay.locked();
        let mut errors = 0;
        if let Some((_, started, steamvr, failures, prior_errors)) = overlay.as_mut() {
            // (The one that waited for it is this SteamVR's.)
            if exited.is_none() && steamvr.is_none() {
                *steamvr = Some(session);
            }
            let lived = lived_at_exit(&mut self.overlay_lived.locked(), exited.is_some(), started.elapsed());
            errors = if *steamvr == Some(session) { short_errors(*prior_errors, exited, lived) } else { 0 };
            let after_quit = {
                let mut after_quit = self.overlay_after_quit.locked();
                if let Some(code) = exited {
                    after_quit.exited(code, *steamvr, Instant::now());
                }
                after_quit.due(Some(session), Instant::now())
            };
            if !overlay_due(exited, started.elapsed(), *steamvr, Some(session), *failures) || !errors_waited(errors, started.elapsed()) || !after_quit {
                return;
            }
            crate::overlay::vr_log::line(&format!("service: the SteamVR overlay ended (exit code {exited:?}) after {} s; starting it again", started.elapsed().as_secs())); // i18n: not shown (a log's line)
            if errors >= 2 {
                crate::overlay::vr_log::line(&format!("service: the SteamVR overlay failed {errors} times in a row soon after starting; it was started again after {} s", started.elapsed().as_secs())); // i18n: not shown (a log's line)
            }
        }
        let failures = overlay.as_ref().filter(|(_, _, prior, _, _)| *prior == Some(session)).map_or(1, |(_, _, _, n, _)| n.saturating_add(1));
        self.start_overlay(&mut overlay, Some(session), failures, errors);
    }

    /// Starts the overlay for the SteamVR `session`, or (none) for the one that is expected.
    fn start_overlay(&self, overlay: &mut Option<OverlayStarted>, session: Option<crate::steamvr_start::Session>, failures: u32, errors: u32) {
        let mut cmd = Command::new(&self.exe);
        cmd.arg("--overlay").args(self.endpoint.args()).stdin(Stdio::piped());
        if session.is_none() {
            cmd.arg(crate::overlay::EXPECTED);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        match crate::children::start(&mut cmd, "overlay", crate::children::Tie::Job) {
            Ok(mut child) => {
                {
                    let mut input = self.overlay_input.locked();
                    *input = child.stdin.take();
                    // Quit came while it was being started.
                    if self.quitting.load(Ordering::Relaxed) {
                        say_quit(&mut input);
                    }
                }
                crate::perf::keeper().locked().role(child.id(), "overlay");
                *self.overlay_lived.locked() = None;
                self.overlay_after_quit.locked().started(session);
                *overlay = Some((child, Instant::now(), session, failures, errors));
            }
            // (a start refused because the app quits is no failure)
            Err(e) if crate::children::quitting() => log_info!("the SteamVR overlay not started, the app quits: {e}", e = e), // i18n: not shown (the log)
            Err(e) => log_warn!("could not start the SteamVR overlay: {e}", e = e),
        }
    }

    /// Starts the panels around VRChat's menus in desktop mode while VRChat runs without SteamVR, in a process of their own: a Direct3D
    /// device and Windows Graphics Capture have no place in the service, and whatever happens to them the game and the service go on.
    /// It ends by itself when they are no longer wanted.
    fn keep_orbit(&self) {
        if self.quitting.load(Ordering::Relaxed) {
            return;
        }
        self.ctl.follow_worn_kit();
        let snap = self.ctl.view();
        if !crate::overlay::orbit::wanted_on_desktop(&snap) {
            return;
        }
        let mut orbit = self.orbit.locked();
        if let Some((child, started)) = orbit.as_mut() {
            let running = matches!(child.try_wait(), Ok(None));
            // One that ended on its own may start again, not at once: whatever made it end must not spin.
            if running || started.elapsed() < Duration::from_secs(10) {
                return;
            }
        }
        let mut cmd = Command::new(&self.exe);
        cmd.arg("--orbit-desktop").args(self.endpoint.args()).stdin(Stdio::null());
        // macOS's allocator keeps the large pieces a program frees for its next ones, for as long as it runs: 340 MB of a translation model let go
        // (measured, `orbiters-translate`'s example `translate_memory`), 19 with this. It is read once, as a program starts.
        #[cfg(target_os = "macos")]
        cmd.env("MallocLargeCache", "0");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        match crate::children::start(&mut cmd, "orbit-desktop", crate::children::Tie::Job) {
            Ok(child) => {
                crate::perf::keeper().locked().role(child.id(), "orbit-desktop");
                *orbit = Some((child, Instant::now()));
            }
            // (a start refused because the app quits is no failure)
            Err(e) if crate::children::quitting() => log_info!("the panels around VRChat's menus not started, the app quits: {e}", e = e), // i18n: not shown (the log)
            Err(e) => log_warn!("could not start the panels around VRChat's menus: {e}", e = e),
        }
    }

    /// The headset without a game, as the person's switch says ([`controller::Controller::keep_headset_lobby`]), and Home in it, drawn by a process of its own for as long
    /// as a headset is there.
    #[cfg(target_os = "macos")]
    fn keep_headset(&self) {
        if self.quitting.load(Ordering::Relaxed) {
            return;
        }
        let (_, Some(file)) = self.ctl.keep_headset_lobby() else { return };
        let mut headset = self.headset.locked();
        if let Some((child, started)) = headset.as_mut() {
            let running = matches!(child.try_wait(), Ok(None));
            if running || started.elapsed() < Duration::from_secs(5) {
                return;
            }
        }
        let mut cmd = Command::new(&self.exe);
        cmd.arg(crate::overlay::headset::ARGUMENT).args(self.endpoint.args()).arg(crate::overlay::headset::FILE).arg(file).stdin(Stdio::null());
        match crate::children::start(&mut cmd, "headset panel", crate::children::Tie::Job) { // i18n: not shown (a process's role)
            Ok(child) => *headset = Some((child, Instant::now())),
            Err(e) if crate::children::quitting() => log_info!("Home in the headset not started, the app quits: {e}", e = e), // i18n: not shown (the log)
            Err(e) => log_warn!("could not start Home in the headset: {e}", e = e), // i18n: not shown (the log)
        }
    }

    /// N4N0's overlay in a Mac's headset, the process [`Service::keep_overlay`] starts beside SteamVR: from a start in the headset to the game's end, and while a headset is
    /// there without one ([`orbiters_core::mac_vr::MacVr::wants_overlay`]).
    #[cfg(target_os = "macos")]
    fn keep_headset_overlay(&self) {
        if self.quitting.load(Ordering::Relaxed) {
            return;
        }
        let snap = self.ctl.view();
        let connected = self.links.locked().iter().find(|l| l.role == Role::Overlay).map(|l| l.mailbox.clone());
        if !snap.launcher.vr.wants_overlay(&snap.launcher.game, snap.settings.steamvr_overlay) {
            if let Some(mailbox) = connected {
                mailbox.post(ToClient::Close);
            }
            return;
        }
        let mut overlay = self.headset_overlay.locked();
        let mut failures = 0;
        if let Some((child, started, before)) = overlay.as_mut() {
            let ended = child_exited(child.try_wait());
            let Some(code) = ended else { return };
            failures = short_errors(*before, Some(code), started.elapsed());
            if started.elapsed() < OVERLAY_RETRY || !errors_waited(failures, started.elapsed()) {
                return;
            }
            crate::overlay::vr_log::line(&format!("service: the headset's overlay ended ({}); starting it again", overlay_exit(code))); // i18n: not shown (a log's line)
        }
        if connected.is_some() {
            return;
        }
        let Some(memory) = controller::headset_memory::name() else { return };
        let mut cmd = Command::new(&self.exe);
        cmd.arg("--overlay").args(self.endpoint.args()).arg(crate::overlay::headset::FILE).arg(memory).stdin(Stdio::null());
        // (As the panels' process: what it frees goes back to macOS.)
        cmd.env("MallocLargeCache", "0");
        match crate::children::start(&mut cmd, "overlay", crate::children::Tie::Job) {
            Ok(child) => {
                crate::perf::keeper().locked().role(child.id(), "overlay");
                *overlay = Some((child, Instant::now(), failures));
            }
            Err(e) if crate::children::quitting() => log_info!("the headset's overlay not started, the app quits: {e}", e = e), // i18n: not shown (the log)
            Err(e) => log_warn!("could not start the headset's overlay: {e}", e = e), // i18n: not shown (the log)
        }
    }

    /// Closes every window, stops the worker (it finishes a running session) and leaves. In the app's own process
    /// ([`Service::the_app`]) every program of the app goes with it, for good (batch 1129 A): nothing of the app starts from
    /// the first moment, the tray's icon goes at once, what has not left once the service is done is ended, and a Quit
    /// that cannot finish within [`QUIT_LIMIT`] (something hangs) ends the app's programs and the process all the same.
    pub fn quit(&self) {
        self.quit_with(FILE_WORK_AT_QUIT, LEAVE_WITHIN, quit_limit(), false);
    }

    /// The Quit of the tray's menu, the window's and Settings': [`Service::quit`], and an update that waits is installed once
    /// everything of the app is over ([`controller::update::installs_at_quit`]), so that the next start has nothing to install.
    pub fn quit_by_person(&self) {
        // Looked at before the teardown, which ends what is under way.
        let install = controller::update::installs_at_quit(true, self.ctl.view().busy_with(), self.windows_ends());
        self.quit_with(FILE_WORK_AT_QUIT, LEAVE_WITHIN, quit_limit(), install);
    }

    #[cfg(windows)]
    fn windows_ends(&self) -> bool {
        use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SHUTTINGDOWN};
        // SAFETY: a query.
        self.windows_ends.load(Ordering::SeqCst) || unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) } != 0
    }

    #[cfg(not(windows))]
    fn windows_ends(&self) -> bool {
        false
    }

    /// At the end of the person's Quit: the update that waits, if any, is left to its setup, which replaces the files once
    /// this process has gone. It says it is at work before this process goes, so that an app started from then on waits for it.
    #[cfg(windows)]
    fn install_at_quit(&self) {
        let Some((setup, dir)) = controller::update::setup_at_quit(|| self.at_quit.found(), || !self.windows_ends()) else { return };
        match controller::update::start_setup_at_quit(&setup, &dir) {
            Ok(mut child) => {
                log_info!("quitting: the update that waited is being installed"); // i18n: not shown (the log)
                let began = Instant::now();
                while began.elapsed() < SETUP_WINDOW_WITHIN && matches!(child.try_wait(), Ok(None)) && !orbiters_update::at_quit::at_work() {
                    std::thread::sleep(Duration::from_millis(15));
                }
                // Started again meanwhile: the setup says so on screen before this process's word goes.
                if self.at_quit.asked() && orbiters_update::at_quit::ask(orbiters_update::at_quit::Open::Window) {
                    allow_foreground(child.id());
                    until_setup_shows(&mut child);
                }
            }
            // Windows blocking it is noted: the next start says so (controller/update.rs).
            Err(e) => {
                let blocked = orbiters_core::app_log::Word(if controller::update::setup_refused(&e) { "Windows blocked its setup" } else { "its setup" }); // i18n: not shown (the log)
                log_warn!("the update could not start at quit: {blocked}: {e}", blocked = blocked, e = e);
            }
        }
    }

    /// The Mac's: the application is swapped once this process has gone (`crate::mac_update`). It is at work before this process goes, so
    /// that an app started from then on is left to it. (macOS ending the session quits another way, and installs nothing.)
    #[cfg(target_os = "macos")]
    fn install_at_quit(&self) {
        let Some((setup, dir)) = controller::update::setup_at_quit(|| self.at_quit.found(), || true) else { return };
        match controller::update::start_setup_at_quit(&setup, &dir) {
            Ok(mut child) => {
                log_info!("quitting: the update that waited is being installed"); // i18n: not shown (the log)
                let began = Instant::now();
                while began.elapsed() < SETUP_WINDOW_WITHIN && matches!(child.try_wait(), Ok(None)) && !crate::mac_update::at_work() {
                    std::thread::sleep(Duration::from_millis(15));
                }
                if self.at_quit.asked() {
                    crate::mac_update::left_to_the_update(false);
                }
            }
            Err(e) => log_warn!("the update could not start at quit: {e}", e = e),
        }
    }

    /// The app was opened while it quit: it starts again once this process has gone, or the person has nothing. Not when an update's setup
    /// does that, nor while Windows ends.
    #[cfg(any(windows, target_os = "macos"))]
    fn open_again_after_quit(&self) {
        let setup = self.at_quit.found.load(Ordering::SeqCst);
        if !self.opened_while_quitting.load(Ordering::SeqCst) || setup || self.windows_ends() || crate::children::sandboxed_service().is_some() {
            return;
        }
        log_info!("the app was opened while it quit: it starts again"); // i18n: not shown (the log)
        crate::relaunch::start_detached(&self.exe, &crate::relaunch::Relaunch::default().relauncher_args()).or_log("the app could not start again"); // i18n: not shown (the log)
    }

    /// The app was started again while it runs: its window shows. While it quits to install an update, that is said on screen,
    /// and the new version opens after it.
    pub(crate) fn started_again(&self) {
        #[cfg(any(windows, target_os = "macos"))]
        if self.quitting.load(Ordering::SeqCst) {
            self.at_quit.started_again();
            // (its end is under way: nothing of it can open a window any more)
            self.opened_while_quitting.store(true, Ordering::SeqCst);
            return;
        }
        if crate::automation_open::waiting() {
            self.show_page(crate::automation_open::PAGE.into());
        }
        self.show_window_for(Asks::Start);
    }

    /// Bounded teardown used when Windows confirms session end (`WM_ENDSESSION` with `wParam != 0`), keeping waits
    /// well inside Windows' ~5 s shutdown window after the running mark and pending visits have been flushed.
    #[cfg(windows)]
    fn quit_for_session_end(&self) {
        self.quit_with(Duration::from_secs(2), Duration::from_secs(2), Duration::from_secs(4), false);
    }

    fn quit_with(&self, file_work_wait: Duration, leave_within: Duration, limit: Duration, install: bool) {
        if self.quitting.swap(true, Ordering::Relaxed) {
            return;
        }
        let the_app = self.the_app.load(Ordering::Relaxed);
        if the_app {
            // No keeper, sibling, worker's end or timer starts a program of the app from now on.
            crate::children::begin_quit();
            #[cfg(windows)]
            post_to_tray(self.main_thread, TRAY_GOES);
            leave_anyway_after(limit);
            crate::quit_times::begin();
        }
        let programs = the_app.then(crate::children::follow);
        // A run that quits on purpose is no run that "ended without quitting" at the next start (after the quit's deadline
        // runs: a slow disk under the run's mark never holds a quit).
        log_info!("service quit requested, closing diagnostics and client links");
        orbiters_core::diagnostics::closing();
        let linked = {
            let links = self.links.locked();
            for link in links.iter() {
                link.mailbox.post(ToClient::Close);
            }
            links.iter().any(|l| l.role == Role::Overlay)
        };
        // An overlay links once SteamVR takes it: up to two minutes after "Play in VR", or never. Until then it hears no Close, and the service waited
        // its whole 5 s for it (60358, 60359, by all they say). It leaves by itself, with what it holds of SteamVR let go.
        if say_quit(&mut self.overlay_input.locked()) && !linked {
            log_info!("quitting: the overlay is not linked yet, told on its input"); // i18n: not shown (a log's line)
        }
        self.usage.leaving();
        self.ctl.stop_kept_projects();
        crate::quit_times::step("the run's mark"); // i18n: not shown (the log)
        // A file operation under way (an export, a Trash) ends before the teardown, for a while at most; no other
        // starts (the work threads see `quitting`).
        log_info!("service quit waiting for file operations");
        let until = Instant::now() + file_work_wait;
        let mut running = self.file_work.locked();
        while *running > 0 {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                log_info!("quitting: {} file operation(s) still under way after {:?}", *running, file_work_wait);
                break;
            }
            running = self.file_work_done.wait_timeout_locked(running, left).0;
        }
        drop(running);
        crate::quit_times::step("file operations"); // i18n: not shown (the log)
        if crate::children::sandboxed_service().is_none() {
            self.ctl.booster_quit();
        }
        crate::quit_times::step("the booster"); // i18n: not shown (the log)
        log_info!("service quit stopping controller and workers");
        self.ctl.shutdown();
        if the_app {
            // The windows and the overlay were told to close first, the workers were asked to leave: what is still there
            // now (one that hangs) is ended, by its own handle.
            log_info!("service quit waiting for child processes");
            for (pid, what) in crate::children::end_all(leave_within) {
                log_warn!("quitting: {what} (process {pid}) had not left; ended", what = orbiters_core::app_log::Word(what), pid = pid); // i18n: not shown (a log's line)
                if what == crate::controller::kept_projects::ROLE {
                    log_warn!("quitting: the round was at: {at}", at = orbiters_core::app_log::Word(crate::controller::kept_projects::was_making())); // i18n: not shown (a log's line)
                }
            }
            crate::quit_times::step("the programs"); // i18n: not shown (the log)
            crate::quit_times::done(programs.map(crate::children::Following::seen).unwrap_or_default());
            // Nothing of the app runs any more but this.
            #[cfg(any(windows, target_os = "macos"))]
            if install {
                self.install_at_quit();
            }
            #[cfg(any(windows, target_os = "macos"))]
            self.open_again_after_quit();
        }
        #[cfg(not(windows))]
        let _ = install;
        #[cfg(windows)]
        unsafe {
            use windows::Win32::Foundation::{LPARAM, WPARAM};
            use windows::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_QUIT};
            let _ = PostThreadMessageW(self.main_thread, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        #[cfg(not(windows))]
        if let Some(tx) = self.quit_tx.locked().take() {
            let _ = tx.send(());
        }
    }

    /// The usage statistics turned off: what waits is forgotten at once, not at the next upload.
    fn follow_usage_switch(&self) {
        // The notice of the account just closed, or the account changed: what is counted from now on is stamped anew.
        self.usage.collecting(self.ctl.usage_stamp());
        if !self.ctl.view().settings.usage.enabled {
            self.usage.forget();
        }
    }

    /// Restarts into an update's setup (controller/update.rs): starts it, then quits; the setup replaces the files
    /// once the app has gone and starts it again, with its window if one is open now, in the tray otherwise.
    fn restart_into(&self, setup: &std::path::Path, dir: &std::path::Path) {
        let window_open = self.links.locked().iter().any(|l| l.role == Role::Window);
        match controller::update::start_setup(setup, dir, !window_open) {
            Ok(_) => self.quit(),
            Err(e) => {
                let blocked = orbiters_core::app_log::Word(if controller::update::blocked_by_windows(&e) { "Windows blocked its setup" } else { "its setup" }); // i18n: not shown (the log)
                log_warn!("the update could not start: {blocked}: {e}", blocked = blocked, e = e);
                self.ctl.update_start_failed(&e);
            }
        }
    }

    /// "Restart N4N0" (batch 1203 B): the relauncher starts first, outside the app (`relaunch.rs`), then the app quits as
    /// its Quit does; it comes back on `page` with its window when one was open, else in the tray. A sandboxed service does
    /// not restart itself (its relauncher would need the sandbox's arguments): it says so. What the restart would cut short
    /// was asked about by the window before this (`App::restart_or_ask`).
    pub fn restart(&self, page: Option<String>) {
        if self.quitting.load(Ordering::Relaxed) {
            return;
        }
        if crate::children::sandboxed_service().is_some() {
            self.ctl.notify(NoticeKind::Warning, tr("A test service does not restart itself."));
            return;
        }
        let window_open = self.links.locked().iter().any(|l| l.role == Role::Window);
        let plan = crate::relaunch::Relaunch { hidden: !window_open, page };
        match crate::relaunch::start_detached(&self.exe, &plan.relauncher_args()) {
            Ok(()) => {
                log_info!("restarting: the app quits and starts again");
                self.quit();
            }
            Err(e) => self.ctl.notify(NoticeKind::Error, tr!("Orbiters - N4N0 could not restart: {error}", error = e)),
        }
    }

    /// The tray's (or the menu bar's) Restart: through the window when one is open (it comes back on its page) or when the
    /// restart would interrupt something (the window opens and asks); otherwise at once, back in the tray.
    pub fn restart_from_tray(&self) {
        let window_open = self.links.locked().iter().any(|l| l.role == Role::Window);
        if tray_restart_goes_through_window(window_open, self.ctl.view().busy_with()) {
            self.show_page("restart".into());
        } else {
            self.restart(None);
        }
    }

    /// Tests: `msg` as a link of `role` brings it.
    #[cfg(test)]
    pub(crate) fn handle_for_test(&self, role: Role, msg: ToService) {
        self.handle(1, role, msg);
    }

    #[cfg(test)]
    pub(crate) fn controller(&self) -> &controller::Shared {
        &self.ctl
    }

    fn handle(&self, link: u64, role: Role, msg: ToService) {
        self.handle_in(link, role, msg, None);
    }

    /// [`Service::handle`]; `library`: the sessions folder when the command was read (file work done later on the link's
    /// work thread is judged against it, not against a folder the settings switched to meanwhile).
    fn settle_edit(&self, link: u64, edit: Option<u64>) {
        if let Some(id) = edit {
            if let Some(link) = self.links.locked().iter().find(|l| l.id == link) {
                link.mailbox.post(ToClient::EditSettled { id });
            }
        }
    }

    fn handle_in(&self, link: u64, role: Role, msg: ToService, library: Option<&std::path::Path>) {
        let edit = msg.edit_id();
        let ctl = &self.ctl;
        let report = |r: anyhow::Result<()>| {
            if let Err(e) = r {
                ctl.notify(NoticeKind::Error, e.to_string());
            }
        };
        match msg {
            ToService::Hello { .. } => {}
            ToService::StartCapture { origin } => ctl.request_capture_from(origin),
            ToService::StartVideo { from_vr, from_tools } => ctl.start_video_recording(from_vr, from_tools),
            ToService::VideoIndicator { session, shown_ns } => ctl.video_indicator(session, shown_ns),
            ToService::StopVideo { session } => ctl.stop_video_session(session),
            ToService::ViewVideo { from_vr } => ctl.start_view_video(from_vr),
            ToService::CameraQr { active } => ctl.camera_qr(active),
            ToService::CameraPictureTake => ctl.camera_picture_take(),
            ToService::CameraLinks { active } => ctl.camera_links(active),
            ToService::CameraPictureKeep { id } => ctl.camera_picture_keep(id),
            ToService::CameraLinkOpen { url } => {
                ctl.camera_link_open(&url);
            }
            ToService::WindowRest { offer } => ctl.window_rest(offer),
            ToService::WindowRestShown { id } => ctl.window_rest_shown(id),
            ToService::KeepWindowOpen { id } => ctl.keep_window_open(id),
            ToService::SharedView { command, epoch } => ctl.shared_view(command, epoch),
            ToService::SwitchDemoAvatar => ctl.switch_demo_avatar(),
            ToService::WearAvatar { account, avatar } => ctl.wear_avatar(account, avatar),
            ToService::WorldFavoritesRead => ctl.world_favorites_read(),
            ToService::WorldFavorite { account, world, group, on } => ctl.world_favorite(account, world, group, on),
            ToService::StopCapture => report(ctl.stop_capture(controller::StopOf::Person)),
            ToService::Pause { paused } => report(ctl.pause_capture(paused)),
            ToService::ChooseVrchat { pid } => report(ctl.choose_vrchat(pid)),
            ToService::TestPattern => report(ctl.start_test_capture()),
            ToService::Scan => report(ctl.take_scan()),
            ToService::ImportRaw { dir } => report(ctl.import_raw_capture(dir)),
            ToService::SaveSettings { settings } => {
                ctl.save_settings(*settings);
                self.follow_usage_switch();
            }
            ToService::VrStartReport { headset, told } => crate::vr_start::steamvr_report(ctl, headset, &told),
            ToService::PatchSettings { patch } | ToService::EditSettings { patch, .. } => {
                let was = ctl.view().settings.usage;
                ctl.patch_settings(&patch);
                self.follow_usage_switch();
                let now = ctl.view().settings.usage;
                if now != was && !now.enabled {
                    crate::usage::forget_on_orbiters();
                }
            }
            ToService::Usage { steps } => {
                self.usage.collecting(ctl.usage_stamp());
                self.usage.steps(link, steps, ctl.view().settings.usage.enabled);
            }
            ToService::PatchSmoothing { id, patch } => {
                ctl.patch_settings(&patch);
                ctl.update(|s| s.smoothing_revision += 1);
                let revision = ctl.view().smoothing_revision;
                if let Some(l) = self.links.locked().iter().find(|l| l.id == link) {
                    l.mailbox.post(ToClient::SmoothingAck { id, revision });
                }
            }
            ToService::Trash { dir } => {
                let r = match library {
                    Some(root) => ctl.trash_session_in(root, &dir),
                    None => ctl.trash_session(&dir),
                };
                if r.is_ok() {
                    ctl.notify(NoticeKind::Success, tr!("Session moved to the {bin}.", bin = tr(crate::words::BIN)));
                }
                report(r);
            }
            // Deleting runs on a thread of its own; the job shows in the snapshot.
            ToService::CleanUp { trim, delete, .. } => report(ctl.clean_up(trim, delete)),
            ToService::Reconstruct { dir } => report(ctl.reconstruct(dir)),
            ToService::ReconstructWhen { dir, when } => report(ctl.reconstruct_when(dir, when)),
            ToService::ReconstructOn { dir, device } => report(ctl.reconstruct_on(dir, device)),
            ToService::SendToMixer { dir, title } => {
                #[cfg(test)]
                {
                    let began = Instant::now();
                    while tests::FILE_WORK_TAKES.lock().unwrap().is_some_and(|hold| began.elapsed() < hold) {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                }
                report(ctl.send_to_mixer(dir, title))
            }
            ToService::SignIn { edit } => {
                // Asking Orbiters for the link is a network call: not on the link's reading thread.
                let c = ctl.clone();
                let mailbox = self.links.locked().iter().find(|l| l.id == link).map(|l| l.mailbox.clone());
                orbiters_core::threads::start("link-answer", move || {
                    if let Err(e) = c.sign_in() {
                        c.notify(NoticeKind::Error, tr!("Could not start the sign-in: {error}", error = e));
                    }
                    if let Some(mailbox) = mailbox {
                        mailbox.post(ToClient::EditSettled { id: edit });
                    }
                });
                return;
            }
            ToService::ReopenSignIn => report(ctl.reopen_sign_in()),
            ToService::CancelSignIn => ctl.cancel_sign_in(),
            ToService::SignOut => report(ctl.sign_out()),
            ToService::VrchatLogin { command, .. } => ctl.vrchat_command(command),
            ToService::Launcher { action } => ctl.launcher_action(action, true),
            ToService::VrchatData { id, scope, request } => {
                let mailbox = self.links.locked().iter().find(|l| l.id == link).map(|l| l.mailbox.clone());
                if let Some(mailbox) = mailbox {
                    let ctl = ctl.clone();
                    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
                    orbiters_core::threads::start("link-answer", move || {
                        let result = ctl.vrchat_data_until(scope, request, deadline);
                        mailbox.post(ToClient::VrchatData { id, result });
                    });
                }
            }
            // VRChat groups: the window's alone (M10), answered to its link alone (M9).
            ToService::Groups { id, scope, request } => {
                let mailbox = self.links.locked().iter().find(|l| l.id == link).map(|l| l.mailbox.clone());
                if let Some(mailbox) = mailbox {
                    use crate::controller::groups::{Failure, Reply};
                    if !crate::controller::groups::allowed_from(role) {
                        crate::controller::groups::not_taken_in(&request);
                        mailbox.post(ToClient::Groups { id, reply: Reply::Failed(Failure::NotHere) });
                    } else if let Some(admitted) = ctl.groups_admit() {
                        // Taken in before its thread starts: a few at once, the rest told to wait (verify-r22 Major 9).
                        let ctl = ctl.clone();
                        orbiters_core::threads::start("link-answer", move || {
                            let _admitted = admitted;
                            let reply = ctl.groups(link, scope, request);
                            // Its link closed meanwhile: what it prepared is nobody's to send.
                            if !mailbox.post(ToClient::Groups { id, reply }) {
                                ctl.groups_link_closed(link);
                            }
                        });
                    } else {
                        crate::controller::groups::not_taken_in(&request);
                        mailbox.post(ToClient::Groups { id, reply: Reply::Failed(Failure::Busy) });
                    }
                }
            }
            ToService::Member { id, epoch, request } => {
                let mailbox = self.links.locked().iter().find(|l| l.id == link).map(|l| l.mailbox.clone());
                if let Some(mailbox) = mailbox {
                    let ctl = ctl.clone();
                    orbiters_core::threads::start("link-answer", move || {
                        let answer = ctl.member_request(epoch, *request);
                        mailbox.post(ToClient::Member { id, answer });
                    });
                }
            }
            // Only the window picks picture files; the upload runs on a thread of its own.
            ToService::ShowWindow => self.show_window_for(Asks::Menu),
            ToService::ShowPage { page } => self.show_page(page),
            ToService::PreviewNotifyCard { cue } => {
                crate::desktop_notify::push(crate::desktop_notify::preview_notice(cue));
            }
            ToService::Orbit { status } => self.ctl.set_orbit_status(status),
            ToService::Buddy { word } => self.buddy_said(role, word),
            // Asked by this process, the app macOS names: the panels' own is its child, and has what it has.
            #[cfg(target_os = "macos")]
            ToService::OrbitAllow { needs } => match needs {
                crate::state::OrbitNeeds::ScreenRecording => orbiters_core::mac_windows::ask_screen_recording(),
                crate::state::OrbitNeeds::InputMonitoring => crate::overlay::orbit::desktop_mac::keyboard::ask_listening(),
            },
            #[cfg(not(target_os = "macos"))]
            ToService::OrbitAllow { .. } => {}
            // Only from the panels, which take the keyboard for it: nothing else types here.
            ToService::Typed { key } if role == Role::Orbit => crate::keys::typed(key),
            ToService::Typed { .. } => {}
            ToService::TranslateStatus { status } => self.ctl.set_translate_status(status),
            ToService::WorldMotion { on } => self.ctl.set_world_motion(on),
            ToService::Translate { id, batch } => {
                let mailbox = self.links.locked().iter().find(|l| l.id == link).map(|l| l.mailbox.clone());
                if let Some(mailbox) = mailbox {
                    let ctl = ctl.clone();
                    orbiters_core::threads::start("link-answer", move || {
                        // From the desktop's panels it was read in VRChat's window: that agreement, not VR's.
                        let result = ctl.translate_remote(&batch, role == Role::Orbit);
                        mailbox.post(ToClient::Translated { id, result });
                    });
                }
            }
            ToService::VrchatPicture { scope, id, path, request } if role == Role::Window => ctl.vrchat_picture(scope, id, path, request),
            ToService::VrchatPicture { .. } => {}
            ToService::StopReconstruction => {
                ctl.stop_reconstruction();
            }
            ToService::Unqueue { dir } => ctl.unqueue_reconstruction(&dir),
            ToService::WorkerLog => {
                let lines = ctl.worker_log();
                if let Some(l) = self.links.locked().iter().find(|l| l.id == link) {
                    l.mailbox.post(ToClient::WorkerLog { lines });
                }
            }
            ToService::UploadPictures { world_id, world_name, paths, epoch } => report(ctl.upload_pictures(world_id, world_name, paths, epoch)),
            ToService::UploadPreview { world_id, world_name, session, epoch } => report(ctl.upload_preview(world_id, world_name, session, epoch)),
            ToService::CaptureShare { request, epoch } => ctl.capture_share(*request, epoch),
            ToService::StopDownload { id } => controller::downloads::stop(&id),
            ToService::PrepareShare { session } => ctl.prepare_share(session),
            ToService::Maps => ctl.refresh_maps(),
            ToService::Frames { chunk } => ctl.frames(chunk),
            ToService::Pace { second } => ctl.pace(second),
            ToService::Senses { ask } => ctl.senses_ask(ask),
            ToService::FrameDrawn { index } => ctl.frame_drawn(index),
            ToService::Headset { in_use } => ctl.set_headset(Some(in_use)),
            ToService::SteamVrDevices { kinds } => {
                self.smoothing.locked().set_kinds(kinds);
                self.keep_tracking();
            }
            ToService::VrModels { models } => orbiters_core::diagnostics::vr_models::set(models),
            ToService::WalkBoost { strength } => ctl.set_walk_boost(strength, false),
            ToService::BoosterReport { report } => ctl.booster_report(*report),
            ToService::PerfTurns { turns } => crate::perf::keeper().locked().turns(*turns),
            ToService::PerfLive { turns } => ctl.live_turns(turns),
            ToService::PerfReport { command } => ctl.perf(command),
            ToService::Booster { command } => ctl.booster_command(command),
            ToService::ControllerWarning { unavailable } => ctl.notify(NoticeKind::Warning, crate::ipc::controller_warning(unavailable)),
            ToService::VrSpace { status } => ctl.set_vr_space(status),
            ToService::VrSpaceAsk { ask } => ctl.ask_vr_space(ask),
            ToService::AvatarInVr { worn, face } => ctl.set_avatar_in_vr(worn, face),
            ToService::WalkLeft { metres } => ctl.set_walk_left(metres),
            ToService::WalkPath { path } => ctl.set_walk_path(crate::tracking::walk_path_said(path, self.smoothing.locked().previous_loaded)),
            // Which Talk button is held matters: the service lets it go when that window or overlay goes away.
            ToService::N4n0 { command: N4n0Command::Talk { down, stamp, press } } => {
                if role == Role::Overlay {
                    ctl.n4n0_app_talk(down, true, stamp, press);
                } else {
                    // Held through the runtime's transition, as a link's close holds it: a press, a release and a close
                    // are taken one at a time (verify-controller, AD-1).
                    let mut talk = self.talk.locked();
                    if talk.talk(link, down) {
                        if down {
                            talk.press = stamp.map(|s| s.seq);
                        }
                        ctl.n4n0_app_talk(down, false, stamp, press);
                    }
                }
            }
            ToService::N4n0 { command: N4n0Command::AskPage { open, quiet } } => {
                // Whose Ask N4N0 page is open: only that link's going away closes it (verify-vr: the panels closing ended a
                // sentence the window was saying, though they never opened Ask).
                self.ask.locked().ask(link, open);
                ctl.n4n0_command(N4n0Command::AskPage { open, quiet })
            }
            ToService::N4n0 { command } => ctl.n4n0_command(command),
            ToService::VideoViewed { token, id, title } => ctl.video_viewed(token, id, title),
            ToService::Explorer { command, epoch } => ctl.explorer_command(command, epoch),
            ToService::AvatarGun { command } => ctl.avatar_gun_command(command),
            ToService::PublicAvatars { command } => ctl.public_avatars_command(command),
            ToService::FeedbackRead => ctl.feedback_ask(),
            ToService::FriendWatch { command } => ctl.friend_watch_command(command),
            ToService::Automations { command } => ctl.automations_command(command),
            ToService::OscRoutes { command } => ctl.osc_routes_command(command),
            ToService::SocialNotice { command } => ctl.social_notice_command(command),
            ToService::VrchatCache { ask } => ctl.vrchat_cache(ask),
            ToService::VrchatStatus { force } => ctl.vrchat_status_refresh(force),
            ToService::WatchFootprint => ctl.watch_footprint(),
            ToService::WatchTranslation => ctl.watch_translation(),
            ToService::WatchLive => ctl.watch_live(),
            ToService::LiveWhole => ctl.live_whole(),
            ToService::WatchQuickClean => ctl.watch_quick_clean(),
            ToService::QuickClean { ask } => ctl.quick_clean(ask),
            ToService::DbImport { ask } => ctl.db_import(ask),
            ToService::OtherTools { ask } => ctl.other_tools(ask),
            ToService::VrchatLink { ask } => ctl.vrchat_link(ask),
            ToService::MovePictures { destination, shown } => ctl.move_pictures(shown, destination),
            ToService::LookPictures => ctl.look_pictures(),
            ToService::FeaturesPageOpened => ctl.features_page_opened(),
            ToService::QuitEverything(selection) => ctl.quit_everything(selection),
            ToService::InstallVideoCacher => ctl.install_video_cacher(),
            ToService::CancelQuit => ctl.cancel_quit(),
            ToService::Social { command } => ctl.social_command(command),
            ToService::SocialLooking { person } => ctl.social_looking(person),
            ToService::Devices { command } => ctl.devices_command(command),
            ToService::OscReconnect => ctl.osc_rediscover(),
            ToService::Updates { action } => ctl.update_action(action),
            // Quickly, on this thread: Stop is the person taking control back.
            ToService::Bridge { command } => ctl.bridge_command(command),
            ToService::Quit => self.quit_by_person(),
            ToService::Restart { page } => self.restart(page),
            // Only a window's own link reopens it (`serve`): from anything else, nothing.
            ToService::WindowStands { stands } if role == Role::Window => self.window_stands(link, stands),
            ToService::WindowStands { .. } | ToService::ReopenWindow | ToService::RemakeWindow => {}
        }
        self.settle_edit(link, edit);
    }

    /// One client: check its token (the accept loop counted it among the unauthenticated), then stream every change
    /// to it and act on what it asks.
    fn serve(self: &Arc<Self>, stream: TcpStream) {
        let _ = stream.set_nodelay(true);
        let hello = ipc::read_hello(&stream, ipc::HELLO_TIMEOUT);
        self.unauthenticated.fetch_sub(1, Ordering::Relaxed);
        let Some((token, role, pid)) = hello else { return };
        if !ipc::same_token(&token, &self.endpoint.token) {
            return;
        }
        let Ok(read_half) = stream.try_clone() else { return };
        let mut reader = BufReader::new(read_half);
        if role == Role::Window {
            self.asked.locked().heard = Some((pid, Instant::now()));
        }
        // The client's mailbox: the newest state first (a client reads a snapshot first), then the other messages in
        // order. A client that stops reading leaves one snapshot waiting, never a growing queue.
        let mailbox = Mailbox::new(true);
        let out = mailbox.clone();
        let mut writer = stream;
        // The window gets the state about 30 times a second at most (the service can publish faster: a voice's level,
        // an answer arriving, the avatar's speed): the newest waits in the mailbox meanwhile. The overlay, in the
        // headset, gets every one it can read.
        let pace = match role {
            Role::Window => Some(WINDOW_PACE),
            // (What is new to it is rare, and it hears that at once; it sleeps through the rest.)
            Role::Buddy | Role::Overlay | Role::Orbit | Role::Headset => None,
        };
        #[cfg(test)]
        let writes = Arc::new(AtomicU64::new(0));
        #[cfg(test)]
        let completed = writes.clone();
        orbiters_core::threads::start("link-task", move || {
            // The state this link last wrote: the next one goes as what changed since (`ipc::write_state`), whatever
            // states the mailbox replaced in between. None yet, or the client lost step: the whole state.
            let mut sent: Option<Arc<crate::state::Snapshot>> = None;
            let mut last = Instant::now();
            while let Some((messages, snapshot)) = out.take() {
                let snapshot = snapshot.filter(|s| role != Role::Buddy || sent.as_ref().is_none_or(|was| last.elapsed() > buddy::AT_LEAST || buddy::is_news(was, s)));
                let paced = pace.filter(|_| snapshot.is_some());
                let written = snapshot
                    .map_or(Ok(()), |s| {
                        let written = ipc::write_state(&mut writer, sent.as_ref(), &s);
                        (sent, last) = (Some(s), Instant::now());
                        written
                    })
                    .and_then(|_| messages.iter().try_for_each(|m| ipc::write_line(&mut writer, m)));
                if written.is_err() {
                    out.close();
                    break;
                }
                #[cfg(test)]
                completed.fetch_add(1, Ordering::Relaxed);
                if let Some(pace) = paced {
                    std::thread::sleep(pace);
                }
            }
            // Closed, or owing more than it can hold: the other end knows at once, and nobody there waits for an answer.
            let _ = writer.shutdown(std::net::Shutdown::Both);
        });
        // Subscribed before it is listed: the snapshot is in its mailbox before anything else can be (a Show).
        self.ctl.subscribe(mailbox.clone());
        let id = self.next_link.fetch_add(1, Ordering::Relaxed);
        // (The avatar on the desktop is no use of the interface.)
        if role != Role::Buddy {
            self.usage.linked(id, role);
        }
        {
            let mut links = self.links.locked();
            links.push(Link { id, role, pid, since: Instant::now(), mailbox: mailbox.clone(),
                #[cfg(test)]
                writes,
            });
            // Quit told those that were listed when it looked: one that links after that is told here.
            if self.quitting.load(Ordering::Relaxed) {
                mailbox.post(ToClient::Close);
            }
        }
        match role {
            Role::Window => {
                *self.window.locked() = None;
                if let Some(page) = self.page_for_window.locked().take() {
                    mailbox.post(ToClient::ShowPage { page });
                }
            }
            Role::Overlay => self.ctl.set_overlay_connected(true),
            Role::Orbit | Role::Headset | Role::Buddy => {}
        }
        // The link's file work (Send to Mixer, Trash, a reconstruction...) is done on a thread of its own, in the order
        // it came: a Stop, a Talk release or a settings change read after it is not held behind a PLY being written
        // (CTL-7). Starts, pauses and the QR scan stay on this thread, in their order with Stop.
        let work = {
            // Bounded: a client sending file work faster than it is done waits for room (its Stop and Talk are read on
            // this thread all the same once the line moves), never a queue that grows without end (verify-controller).
            let (tx, rx) = std::sync::mpsc::sync_channel::<(ToService, PathBuf)>(LINK_WORK);
            let svc = self.clone();
            std::thread::Builder::new().name("link-work".into()).spawn(move || {
                for msg in rx {
                    // The app quits: what waits is not started under the teardown's feet. Checked under the lock Quit
                    // counts the work in progress under: either Quit sees this one, or this one sees Quit.
                    {
                        let mut running = svc.file_work.locked();
                        if svc.quitting.load(Ordering::SeqCst) {
                            drop(running);
                            svc.settle_edit(id, msg.0.edit_id());
                            continue;
                        }
                        *running += 1;
                    }
                    let (msg, library) = msg;
                    svc.handle_in(id, role, msg, Some(&library));
                    *svc.file_work.locked() -= 1;
                    svc.file_work_done.notify_all();
                }
            }).ok().map(|_| tx)
        };
        // Lines of a bounded length: a client cannot make the service hold an endless one.
        while let Ok(Some(line)) = ipc::read_line_capped(&mut reader, MAX_COMMAND) {
            if let Ok(msg) = serde_json::from_slice::<ToService>(line.as_bytes()) {
                match msg {
                    // Quitting: no new file work is taken.
                    msg if is_file_work(&msg) && self.quitting.load(Ordering::Relaxed) => {
                        self.settle_edit(id, msg.edit_id());
                    }
                    msg if is_file_work(&msg) => {
                        let edit = msg.edit_id();
                        let library = self.ctl.with_settings(|s| s.sessions_dir.clone());
                        if !hand_over(work.as_ref(), (msg, library)) {
                            self.settle_edit(id, edit);
                            self.ctl.notify(NoticeKind::Error, tr("Orbiters is busy with many requests: try again in a moment."));
                        }
                    }
                    // Quitting waits for a recording to be saved: the link goes on reading (and gets its Close).
                    ToService::Quit => {
                        let svc = self.clone();
                        orbiters_core::threads::start("link-task", move || svc.quit_by_person());
                    }
                    // A window whose GPU device was lost ends: a new one opens once it is gone.
                    ToService::ReopenWindow if role == Role::Window => self.reopen_window_after_loss(id),
                    ToService::RemakeWindow if role == Role::Window => self.reopen_window_once_gone(id, false),
                    // The same for a restart: its quit waits too.
                    ToService::Restart { page } => {
                        let svc = self.clone();
                        orbiters_core::threads::start("link-task", move || svc.restart(page));
                    }
                    msg => self.handle(id, role, msg),
                }
            }
        }
        // What was asked before the link ended is still done, in its order.
        drop(work);
        mailbox.close();
        self.usage.collecting(self.ctl.usage_stamp());
        if role != Role::Buddy {
            self.usage.unlinked(id, self.ctl.view().settings.usage.enabled);
        }
        // (a window that hung is no longer listed: another one is there or on its way)
        let listed = {
            let mut links = self.links.locked();
            let before = links.len();
            links.retain(|l| l.id != id);
            links.len() < before
        };
        if role == Role::Window {
            self.ctl.groups_link_closed(id);
        }
        let still_there = self.links.locked().iter().any(|l| l.role == role);
        if role == Role::Window && !still_there {
            // Its offer to close went with it, and the avatar's way home.
            self.ctl.window_rest(None);
            self.ctl.buddy_door(None);
        }
        if role == Role::Overlay && !still_there {
            // Its band shows nothing any more: the window's countdown pauses.
            self.ctl.window_rest_shown(None);
            self.ctl.set_overlay_connected(false);
            self.ctl.booster_overlay_gone();
        }
        // The app's Talk (the window's or the panels') is let go only by the link that holds it down: the panels
        // closing must not end, nor send, a sentence the window is saying (AD-1).
        // The Ask N4N0 page this link opened (taken before Talk's lock, never inside it).
        let held_ask = self.ask.locked().closed(id);
        // Held until what the closed link let go is done: a press of another link waits for it (verify-controller).
        let mut talk = self.talk.locked();
        let held_talk = role != Role::Overlay && talk.closed(id);
        let press = talk.press;
        if role == Role::Overlay && !still_there {
            // What it held (its Talk button, its open menu) ends with it.
            self.ctl.n4n0_link_closed(true);
        }
        if role == Role::Window && held_talk {
            // A window gone with Talk held: its sentence is dropped (it may have crashed with the button down).
            self.ctl.n4n0_link_closed(false);
        }
        if role == Role::Orbit {
            // Its panels' Talk only when they held it down (AD-1: the window's sentence is not theirs to end); its menu; its
            // Ask N4N0 page when no other panels' link is left (OVL2-13).
            for command in orbit_gone(held_talk, press, held_ask) {
                self.ctl.n4n0_command(command);
            }
        }
        drop(talk);
        // Without a tray (Linux for now) nothing would bring the window back: closing it quits.
        if role == Role::Window && listed && !orbiters_core::here::HERE.tray {
            self.quit();
        }
    }
}

/// How long after a window was opened again for a lost GPU device another loss counts as the same trouble (batch 1209).
const REOPEN_APART: Duration = Duration::from_secs(60);

/// Where a window that lost its GPU device opens again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reopen {
    Same,
    OtherCard,
    Closed,
}

/// [`Reopen`] at `now` (`last`: when one last did, and how many did in that trouble; set when it does).
fn reopen_on(last: &mut Option<(Instant, u8)>, now: Instant) -> Reopen {
    let times = last.filter(|(at, _)| now.saturating_duration_since(*at) < REOPEN_APART).map_or(0, |(_, times)| times);
    let on = match times {
        0 => Reopen::Same,
        1 => Reopen::OtherCard,
        _ => return Reopen::Closed,
    };
    *last = Some((now, times + 1));
    on
}

/// Removes from `dir` the temporary files of [`orbiters_core::write_atomic`] (`<file>.<pid>-<n>.tmp`) older than
/// `age`: a process killed between writing one and its rename leaves it for good. Nothing else is touched.
fn remove_stale_temporaries(dir: &std::path::Path, age: Duration) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if !is_atomic_temporary(name) {
            continue;
        }
        // A time ahead of the clock (another computer's, a coarse file system) counts as just written.
        let old = entry.metadata().and_then(|m| m.modified()).ok().is_some_and(|t| t.elapsed().unwrap_or_default() >= age);
        if old && entry.file_type().is_ok_and(|t| t.is_file()) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// `<file>.<digits>-<digits>.tmp`, as `write_atomic` names its temporary files.
fn is_atomic_temporary(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".tmp") else { return false };
    let Some((file, tag)) = stem.rsplit_once('.') else { return false };
    let Some((pid, serial)) = tag.split_once('-') else { return false };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    !file.is_empty() && digits(pid) && digits(serial)
}

/// How long Quit may take in all before the app's programs and its process are ended anyway: past every wait it makes on
/// purpose (a file operation, 20 s; the capture worker saving a recording, 30 s; a reconstruction pausing, 10 s).
const QUIT_LIMIT: Duration = Duration::from_secs(75);
/// How long a program of the app has to leave once the service is done, before it is ended.
pub(crate) const LEAVE_WITHIN: Duration = Duration::from_secs(5);

/// A development build's test of the report a crashed run leaves (batch 1214): `ORBITERS_TEST_CRASH_AFTER_S=<s>` raises an
/// exception nobody handles that many seconds after the start, as a driver's access violation would. A release build never reads it.
fn crash_for_a_test() {
    #[cfg(all(windows, debug_assertions))]
    if let Some(after) = std::env::var("ORBITERS_TEST_CRASH_AFTER_S").ok().and_then(|s| s.parse::<u64>().ok()) {
        #[link(name = "kernel32")]
        extern "system" {
            fn RaiseException(code: u32, flags: u32, count: u32, arguments: *const usize);
            fn SetErrorMode(mode: u32) -> u32;
        }
        // No Windows Error Reporting dialog on the screen for a test's crash.
        // SAFETY: this process's own error mode.
        unsafe { SetErrorMode(0x0001 | 0x0002) };
        let _ = std::thread::Builder::new().name("test-crash".into()).spawn(move || {
            std::thread::sleep(Duration::from_secs(after));
            log_info!("a test's crash, as asked"); // i18n: not shown (a log's line)
            orbiters_core::app_log::flush(Duration::from_secs(1));
            if std::env::var("ORBITERS_TEST_CRASH_NULL").as_deref() == Ok("1") {
                // An access violation in the app's own code (the report names orbiters-desktop.exe).
                // SAFETY: the test asked for this process to end of it.
                unsafe { std::ptr::write_volatile(std::hint::black_box(std::ptr::null_mut::<u8>()), 1) };
            }
            // SAFETY: the test asked for this process to end of it.
            unsafe { RaiseException(0xC000_0005, 1, 0, std::ptr::null()) };
        });
    }
}

/// Tells the overlay of `input` that the app quits; whether one was there to hear it.
fn say_quit(input: &mut Option<ChildStdin>) -> bool {
    input.take().is_some_and(|mut input| std::io::Write::write_all(&mut input, b"q").is_ok())
}

/// [`QUIT_LIMIT`]; a development build's test may shorten it (`ORBITERS_TEST_QUIT_LIMIT_S`, quit.rs).
fn quit_limit() -> Duration {
    let asked = cfg!(debug_assertions).then(|| std::env::var("ORBITERS_TEST_QUIT_LIMIT_S").ok()?.parse::<u64>().ok()).flatten();
    asked.map_or(QUIT_LIMIT, Duration::from_secs)
}

/// A Quit that has not ended the process by `limit` (something it waits for hangs) ends every program of the app and the
/// process itself: no destructor, no exit handler (a thread that hangs may hold what they would need).
fn leave_anyway_after(limit: Duration) {
    std::thread::Builder::new()
        .name("quit-limit".into())
        .spawn(move || {
            std::thread::sleep(limit);
            log_warn!("quitting took more than {} s: what of the app still runs is ended, and the app with it", limit.as_secs()); // i18n: not shown (a log's line)
            crate::quit_times::given_up();
            for (pid, what) in crate::children::end_all(Duration::ZERO) {
                log_warn!("quitting: {what} (process {pid}) ended", what = orbiters_core::app_log::Word(what), pid = pid); // i18n: not shown (a log's line)
            }
            orbiters_core::app_log::flush(Duration::from_secs(1));
            #[cfg(windows)]
            // SAFETY: ends this very process.
            unsafe {
                let _ = windows::Win32::System::Threading::TerminateProcess(windows::Win32::System::Threading::GetCurrentProcess(), 0);
            }
            #[cfg(unix)]
            // SAFETY: ends this very process at once.
            unsafe {
                libc::_exit(0)
            }
        })
        .or_log("a thread could not be started");
}

/// The tray's loop: its icon goes (Quit began).
#[cfg(windows)]
const TRAY_GOES: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 2;

#[cfg(windows)]
fn post_to_tray(main_thread: u32, message: u32) {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    // SAFETY: a plain message to this process's main thread.
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::PostThreadMessageW(main_thread, message, WPARAM(0), LPARAM(0));
    }
}

/// How long Quit waits for a file operation under way.
const FILE_WORK_AT_QUIT: Duration = Duration::from_secs(20);

/// File work a link may have waiting ([`Service::serve`]).
const LINK_WORK: usize = 32;

/// What a window asks that works on files or folders, possibly for seconds: done in its order on the link's work thread,
/// not on its reading thread ([`Service::serve`]). A reconstruction stopped or unqueued follows the one asked before it.
/// Hands file work to a link's thread for it. It never waits for room, and is never done on the thread that reads the link: a
/// full line, a thread that could not start or ended refuses this one, so the Stop or the Talk release behind it is read at once
/// (verify2-controller).
fn hand_over<T>(work: Option<&std::sync::mpsc::SyncSender<T>>, one: T) -> bool {
    work.is_some_and(|work| work.try_send(one).is_ok())
}

fn is_file_work(msg: &ToService) -> bool {
    matches!(
        msg,
        ToService::SendToMixer { .. }
            | ToService::Trash { .. }
            | ToService::CleanUp { .. }
            | ToService::Reconstruct { .. }
            | ToService::ReconstructWhen { .. }
            | ToService::ReconstructOn { .. }
            | ToService::StopReconstruction
            | ToService::Unqueue { .. }
            | ToService::UploadPictures { .. }
            | ToService::UploadPreview { .. }
            | ToService::PrepareShare { .. }
            | ToService::WorkerLog
    )
}

/// Which link pressed the app's Talk button last and has not let it go. The window and the desktop panels talk to N4N0 as
/// one source: what one of them holds is let go when THAT link closes, not when another one does.
#[derive(Default)]
struct TalkHolder {
    link: Option<u64>,
    /// Which press that is, by its stamp's number.
    press: Option<u64>,
}

impl TalkHolder {
    /// `link` pressed (`down`) or let go the app's Talk: whether that goes to N4N0. The first press holds it; a press of
    /// another link meanwhile (N4N0 ignores it: one sentence at a time) and a release of a link that does not hold it
    /// go nowhere, so they can neither take the sentence over nor finish it (verify-controller).
    fn talk(&mut self, link: u64, down: bool) -> bool {
        match (down, self.link) {
            (true, None) => {
                self.link = Some(link);
                true
            }
            (true, Some(holder)) => holder == link,
            (false, Some(holder)) if holder == link => {
                self.link = None;
                true
            }
            (false, _) => false,
        }
    }

    /// `link` opened (`open`) or closed the Ask N4N0 page: the same bookkeeping as the Talk button's.
    fn ask(&mut self, link: u64, open: bool) {
        self.talk(link, open);
    }

    /// `link` went away: whether it held the Talk button (which is then let go).
    fn closed(&mut self, link: u64) -> bool {
        let held = self.link == Some(link);
        if held {
            self.link = None;
        }
        held
    }
}

/// Whether [`Service::keep_steamvr_start`] has anything to look at, from the snapshot alone: SteamVR runs (the watchers
/// say) and the overlay, which looks at the SteamVR start itself, is not wanted.
fn steamvr_start_may_be_due(overlay_on: bool, steamvr_running: bool) -> bool {
    !overlay_on && steamvr_running
}

/// An overlay that failed is started again after this.
const OVERLAY_RETRY: Duration = Duration::from_secs(2);

/// Background connections cannot launch SteamVR. Every ended child is retryable,
/// including a transient not-running/changed-compositor result and actual QUIT.
/// Never overlap a live child. A new process identity resets the backoff.
fn overlay_due(exited: Option<Option<i32>>, since: Duration, started_for: Option<crate::steamvr_start::Session>, steamvr: Option<crate::steamvr_start::Session>, failures: u32) -> bool {
    if exited.is_none() { return false; }
    if steamvr != started_for { return true; }
    since >= OVERLAY_RETRY * if failures <= 1 { 1 } else { 2 }
}

/// Keep Windows exception codes in the form used by Application Error records.
fn overlay_exit(code: Option<i32>) -> String {
    match code {
        Some(code) if code == 0 || crate::ipc::held_at(code).is_some() => "closed or retry".into(), // i18n: not shown (local exit journal)
        Some(crate::overlay::EXIT_STEAMVR_GONE) => "SteamVR gone".into(), // i18n: not shown (local exit journal)
        Some(code) => format!("unexpected exit {code} (0x{:08X})", code as u32), // i18n: not shown (local exit journal)
        None => "terminated without an exit code".into(), // i18n: not shown (local exit journal)
    }
}

/// A child's exit code once it has exited; `None` while it runs, and also when Windows could not say (a failed wait is no
/// proof of an exit: starting another then would overlap two overlays, OVERLAY-27; it is asked again next turn).
fn child_exited(waited: std::io::Result<Option<std::process::ExitStatus>>) -> Option<Option<i32>> {
    match waited {
        Ok(Some(status)) => Some(status.code()),
        Ok(None) => None,
        Err(e) => {
            static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if !SAID.swap(true, Ordering::Relaxed) {
                crate::overlay::vr_log::line(&format!("service: could not ask whether the SteamVR overlay still runs ({e}); taken as running")); // i18n: not shown (a log's line)
            }
            None
        }
    }
}

/// What the desktop panels' process held ends with its link: its Talk, when it went while holding it down (`held_talk`: the
/// service never saw that let go; a Talk the window holds is not the panels' to end, AD-1), its menu, and its Ask N4N0 page when
/// it was this link that opened it (`held_ask`): a process killed with that page open left N4N0 arming the microphone after every
/// sentence with no page anywhere (OVL2-13), and closing a page another opened cancelled the window's sentence (verify-vr).
fn orbit_gone(held_talk: bool, press: Option<u64>, held_ask: bool) -> Vec<crate::ipc::N4n0Command> {
    use crate::ipc::N4n0Command;
    let mut out = Vec::new();
    if held_talk {
        out.push(N4n0Command::Talk { down: false, stamp: None, press });
    }
    out.push(N4n0Command::MenuState { open: false, dictation: false, keyboard: false, called: false });
    if held_ask {
        out.push(N4n0Command::AskPage { open: false, quiet: false });
    }
    out
}

/// After an overlay saw SteamVR quit (it ended with [`crate::overlay::EXIT_STEAMVR_GONE`]), SteamVR's server is still there for a
/// while as it shuts down, and every overlay started against it was refused (three starts in seven seconds, 2026-11-16). Starts
/// for that same SteamVR wait 2, 4, 8, 16, then 30 s from the last one's end; another SteamVR is started for at once, and an
/// overlay that connects ends it. A clean end (0) alone is never taken for a quit.
#[derive(Debug, Default)]
struct AfterQuit {
    /// The SteamVR that quit, starts made for it since, and when the last child was seen ended.
    quit: Option<(Option<crate::steamvr_start::Session>, u32)>,
    ended_at: Option<Instant>,
}

impl AfterQuit {
    const FIRST: Duration = Duration::from_secs(2);
    const AT_MOST: Duration = Duration::from_secs(30);

    /// A child started for `steamvr` was seen ended with `code`.
    fn exited(&mut self, code: Option<i32>, steamvr: Option<crate::steamvr_start::Session>, now: Instant) {
        self.ended_at.get_or_insert(now);
        if code == Some(crate::overlay::EXIT_STEAMVR_GONE) && self.quit.is_none_or(|(s, _)| s != steamvr) {
            self.quit = Some((steamvr, 0));
        }
    }

    /// Whether a start for `steamvr` may be made now.
    fn due(&self, steamvr: Option<crate::steamvr_start::Session>, now: Instant) -> bool {
        let Some((quit, starts)) = self.quit else { return true };
        if quit != steamvr {
            return true;
        }
        let wait = (Self::FIRST * 2u32.saturating_pow(starts.min(5))).min(Self::AT_MOST);
        self.ended_at.is_none_or(|at| now.saturating_duration_since(at) >= wait)
    }

    /// A child was started for `steamvr`.
    fn started(&mut self, steamvr: Option<crate::steamvr_start::Session>) {
        self.ended_at = None;
        match &mut self.quit {
            Some((quit, starts)) if *quit == steamvr => *starts += 1,
            Some(_) => self.quit = None,
            None => {}
        }
    }

    /// An overlay connected: SteamVR answers again.
    fn reset(&mut self) {
        *self = Self::default();
    }
}

/// A child that lived this long is a working start: the errors' back-off starts again from nothing.
const OVERLAY_LIVED: Duration = Duration::from_secs(60);
/// The longest wait between starts of an overlay that keeps failing.
const OVERLAY_ERRORS_WAIT_AT_MOST: Duration = Duration::from_secs(120);

/// How long a child lived: while it runs, since its start; once its end is seen, what it was then, on every later look (verify2:
/// a child that failed at once and was looked at again 60 s later was taken for one that had lived a minute).
fn lived_at_exit(seen: &mut Option<Duration>, exited: bool, elapsed: Duration) -> Duration {
    if !exited {
        *seen = None;
        return elapsed;
    }
    *seen.get_or_insert(elapsed)
}

/// Consecutive starts that ended with an error (not a clean end, not SteamVR going) before living [`OVERLAY_LIVED`],
/// counting the child that `exited` now. A required start step SteamVR refuses (its overlay slots full) failed every
/// 2 to 4 s for as long as SteamVR ran (OVERLAY-17): that, and only that, is backed off.
fn short_errors(prior: u32, exited: Option<Option<i32>>, lived: Duration) -> u32 {
    match exited {
        None => prior,
        Some(Some(0)) | Some(Some(crate::overlay::EXIT_STEAMVR_GONE)) => 0,
        // Told to close, and ended by itself where it was held.
        Some(Some(code)) if crate::ipc::held_at(code).is_some() => 0,
        Some(_) if lived >= OVERLAY_LIVED => 0,
        Some(_) => prior.saturating_add(1),
    }
}

/// Whether a child that ended after `errors` short errors in a row may be started again `since` its start: as before for
/// the first two (2 and 4 s, [`overlay_due`]), then 8, 16, 32 ... up to two minutes.
fn errors_waited(errors: u32, since: Duration) -> bool {
    if errors <= 2 {
        return true;
    }
    since >= (OVERLAY_RETRY * 2u32.saturating_pow(errors - 1).min(64)).min(OVERLAY_ERRORS_WAIT_AT_MOST)
}

/// Makes the folders recordings and captures are saved in (Settings), and says which could not be made: to the log by its
/// name and the error's kind, to the person (what is returned) with its place. A folder on a drive that is not there (a
/// disconnected disk: NotFound) is the person's own state, a line of the log; anything else is a warning. (Production
/// 12-13, issues cycle 2: "a folder could not be made: NotFound (os 2)", which folder not said, the person told nothing.)
fn make_capture_folders(folders: &[(Word, &std::path::Path)]) -> Vec<String> {
    let mut told = Vec::new();
    for (what, dir) in folders {
        let Err(e) = std::fs::create_dir_all(dir) else { continue };
        if matches!(e.kind(), std::io::ErrorKind::NotFound) {
            log_info!("{what} could not be made: {e}", what = what, e = e);
        } else {
            log_warn!("{what} could not be made: {e}", what = what, e = e);
        }
        told.push(tr!("The folder {folder} could not be made ({error}): recordings and captures cannot be saved there until it can (Settings).", folder = dir.display(), error = e));
    }
    told
}

/// [`make_capture_folders`] on a thread: what could not be made, once the disk answered.
fn made_beside(sessions: PathBuf, raw: PathBuf) -> mpsc::Receiver<Vec<String>> {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new().name("capture-folders".into()).spawn(move || {
        let _ = tx.send(make_capture_folders(&[(Word("the recordings folder"), &sessions), (Word("the raw captures folder"), &raw)])); // i18n: not shown (the log)
    }).or_log("a thread could not be started");
    rx
}

/// Lets a process we start or signal take the foreground (Windows keeps background processes from stealing it).
fn allow_foreground(pid: u32) {
    #[cfg(windows)]
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(pid);
    }
    #[cfg(not(windows))]
    let _ = pid;
}

/// Starts the window process, linked to the service at `endpoint`, drawing on the GPU `settings` choose (said on its command
/// line so that it starts its GPU while it links: batch 1230), its ground in their colour from the moment it exists (batch 1236).
/// `draws`: on what, once one that drew as they choose did not come up.
fn start_window(exe: &std::path::Path, endpoint: &Endpoint, settings: &Settings, draws: Draws) -> std::io::Result<Child> {
    let mut cmd = Command::new(exe);
    cmd.arg("--window").args(endpoint.args()).stdin(Stdio::null());
    cmd.arg("--gpu").arg(crate::window::gpu_word(draws.on(settings.window_gpu)));
    if draws != Draws::AsChosen {
        cmd.arg(crate::window::NOT_EARLY);
    }
    cmd.arg("--ground").arg(crate::window::ground_word(crate::appearance::plain_ground(&settings.appearance)));
    if crate::see_through::wanted(settings) {
        cmd.arg(crate::see_through::ARGUMENT).arg(crate::see_through::word(settings));
    }
    // A sandboxed service's window works over its folder, and does not take the foreground from the person.
    if let Some(root) = crate::children::sandboxed_service() {
        cmd.arg("--sandbox").arg(root);
        #[cfg(windows)]
        let keeps_back = crate::no_window::is_looked_at();
        #[cfg(not(windows))]
        let keeps_back = true;
        if keeps_back {
            cmd.arg("--no-focus");
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // (`stopped`, a test's: nothing of it runs, as where an antivirus holds it before its first line)
        let stopped = if crate::window_up::test_word("stopped") { 0x4 } else { 0 };
        cmd.creation_flags(0x0800_0000 | stopped); // CREATE_NO_WINDOW: no console for debug builds
    }
    match crate::children::start(&mut cmd, "window", crate::children::Tie::Job) {
        Ok(child) => {
            allow_foreground(child.id());
            crate::perf::keeper().locked().role(child.id(), "window");
            Ok(child)
        }
        Err(e) => {
            log_warn!("could not start the window: {e}", e = e);
            Err(e)
        }
    }
}

/// How long the service's start waits for Windows to start the window's program; it goes on meanwhile, and the window comes when it does.
const WINDOW_STARTS_WITHIN: Duration = Duration::from_millis(700);
/// How long the window waits for the rest of the service's start before it is linked all the same.
const LINK_WITHIN: Duration = Duration::from_millis(1500);
/// How long the start waits for what an interrupted move of a shared project left ([`crate::device_projects::recover`]).
const RECOVERY_WITHIN: Duration = Duration::from_secs(1);
/// How long the start waits for the disk of the capture folders ([`made_beside`]).
const FOLDERS_WITHIN: Duration = Duration::from_secs(1);
/// How long the word that an update is being installed waits for its setup's window.
#[cfg(any(windows, target_os = "macos"))]
const SETUP_WINDOW_WITHIN: Duration = Duration::from_secs(20);

/// Starts the window's process on a thread of its own: what comes of it, once Windows is done with it.
fn start_early(exe: &std::path::Path, endpoint: &Endpoint, settings: &Settings) -> Option<mpsc::Receiver<std::io::Result<Child>>> {
    let (tx, rx) = mpsc::channel();
    let (exe, endpoint, settings) = (exe.to_path_buf(), endpoint.clone(), settings.clone());
    let start = move || {
        let _ = tx.send(start_window(&exe, &endpoint, &settings, Draws::AsChosen));
    };
    std::thread::Builder::new().name("window-start".into()).spawn(start).ok().map(|_| rx)
}

/// Lets the window (and every other client) link: once, by whoever comes first of the end of the start and [`LINK_WITHIN`]. A
/// step of the start that waits for the disk, the antivirus or a lock then holds up what it does, never the window (2026-12-23).
struct Door {
    service: Arc<Service>,
    listener: Mutex<Option<TcpListener>>,
}

impl Door {
    fn open(&self) -> std::io::Result<()> {
        let listener = self.listener.locked().take();
        listener.map_or(Ok(()), |listener| self.service.accept(listener))
    }

    /// Opens it `within` that long unless what is returned is dropped before (the start is over, and opens it itself).
    fn open_within(self: &Arc<Self>, within: Duration) -> mpsc::Sender<()> {
        let (over, wait) = mpsc::channel::<()>();
        let door = self.clone();
        std::thread::Builder::new().name("link-door".into()).spawn(move || {
            if wait.recv_timeout(within) == Err(mpsc::RecvTimeoutError::Timeout) {
                let after = orbiters_core::app_log::Word(orbiters_core::start_trace::last().unwrap_or_default());
                // Provided for as well (59212): the steps say their own times.
                orbiters_core::log_info!("start: still busy after {after}: the window is linked meanwhile", after = after); // i18n: not shown (the log)
                door.open().or_log("the window could not be let in"); // i18n: not shown (the log)
            }
        }).or_log("a thread could not be started");
        over
    }
}

/// Runs `work` on a thread and waits for it `within` that long at most; whether it is over. Past it, it goes on by itself.
fn at_most(name: &'static str, within: Duration, work: impl FnOnce() + Send + 'static) -> bool {
    let (over, wait) = mpsc::channel::<()>();
    let started = std::thread::Builder::new().name(name.into()).spawn(move || {
        let started = Instant::now();
        work();
        if over.send(()).is_err() {
            orbiters_core::log_info!("start: {name} was over after {ms} ms", name = orbiters_core::app_log::Word(name), ms = started.elapsed().as_millis()); // i18n: not shown (the log)
        }
    });
    started.or_log("a thread could not be started");
    let done = wait.recv_timeout(within).is_ok();
    if !done {
        // Provided for, and its own time is said once over: a line of the log, not a report (59209).
        orbiters_core::log_info!("start: {name} was not over in time: the start goes on", name = orbiters_core::app_log::Word(name)); // i18n: not shown (the log)
    }
    done
}

/// The word that an update is being installed, on screen from before its setup is checked until the setup's own window is there
/// (batch 1236: a start used to show nothing meanwhile, 5 to 14 s on the owner's computer).
#[cfg(windows)]
fn update_notice() -> Option<orbiters_ui::first_window::Notice> {
    crate::language::follow(&Settings::load());
    let title = tr("Updating Orbiters - N4N0");
    crate::no_window::notice(title, title, orbiters_ui::first_window::SETUP_SIZE, false)
}

/// Whether a setup started at the last Quit is at work: it is then asked to open the app once done, as this one was started.
#[cfg(windows)]
fn left_to_the_setup(hidden: bool) -> bool {
    use orbiters_update::at_quit::{ask, Open};
    // Whoever shows a window next may take the foreground this start was given (`ASFW_ANY`).
    if !hidden && orbiters_update::at_quit::at_work() {
        allow_foreground(u32::MAX);
    }
    ask(if hidden { Open::Tray } else { Open::Window })
}

/// The Mac's: only whether the app was started again (its window opens with the new version, seconds later: nothing is said).
#[cfg(target_os = "macos")]
#[derive(Default)]
struct AtQuit {
    found: AtomicBool,
    asked: AtomicBool,
}

#[cfg(target_os = "macos")]
impl AtQuit {
    fn found(&self) {
        self.found.store(true, Ordering::SeqCst);
    }

    fn started_again(&self) {
        self.asked.store(true, Ordering::SeqCst);
        // (the update may be at work already, and this process past telling it)
        if !cfg!(test) {
            crate::mac_update::left_to_the_update(false);
        }
    }

    fn asked(&self) -> bool {
        self.asked.load(Ordering::SeqCst)
    }
}

/// An update found waiting at the person's Quit, and the app started again before this process has gone.
#[cfg(windows)]
#[derive(Default)]
struct AtQuit {
    found: AtomicBool,
    asked: AtomicBool,
    /// Said on screen from then on, until the setup says it.
    notice: Mutex<Option<orbiters_ui::first_window::Notice>>,
}

#[cfg(windows)]
impl AtQuit {
    /// There is an update to install: its setup's file is read next (a second or more on a busy computer).
    fn found(&self) {
        self.found.store(true, Ordering::SeqCst);
        if self.asked() {
            self.say();
        }
    }

    fn started_again(&self) {
        self.asked.store(true, Ordering::SeqCst);
        if self.found.load(Ordering::SeqCst) {
            // (the setup may be at work already, and this process past telling it)
            orbiters_update::at_quit::ask(orbiters_update::at_quit::Open::Window);
            self.say();
        }
    }

    fn asked(&self) -> bool {
        self.asked.load(Ordering::SeqCst)
    }

    fn say(&self) {
        let mut notice = self.notice.locked();
        if notice.is_none() && !cfg!(test) {
            *notice = update_notice();
        }
    }
}

/// Waits for the window of the setup just started, or its end.
#[cfg(windows)]
fn until_setup_shows(setup: &mut Child) {
    let began = Instant::now();
    while began.elapsed() < SETUP_WINDOW_WITHIN && matches!(setup.try_wait(), Ok(None)) && !orbiters_ui::first_window::is_shown(Some(setup.id()), None) {
        std::thread::sleep(Duration::from_millis(15));
    }
}

static WAS_THERE: AtomicBool = AtomicBool::new(false);

/// Whether [`run`] came to its end after its start: the app was there.
pub fn was_there() -> bool {
    WAS_THERE.load(Ordering::Acquire)
}

/// Runs the service until Quit. `hidden` starts in the tray without opening the window.
///
/// With `--hidden --sandbox <folder>` (`children::sandboxed_service`) it is a whole app of its own over that folder, for the
/// test of Quit (quit.rs) and the measurement of what the app holds with its window closed: its own single instance, its
/// programs started over the same folder, and nothing of what reaches beyond it: no tray icon, keyboard hook, network
/// listening, FPS booster, SteamVR overlay or panels around VRChat's menus, sound devices or SteamVR start. It refuses to
/// start beside VRChat or SteamVR.
/// `page`: the window's page to open first (a restart's, `relaunch.rs`).
pub fn run(hidden: bool, page: Option<String>) -> anyhow::Result<()> {
    // A sandbox's refusal beside VRChat or SteamVR: its process scan (some 8 ms) runs beside the start below and is waited
    // for before an update's setup or the controller starts, so a sandbox's start costs what the person's own does.
    let mut idle_scan = crate::children::sandboxed_service().is_some().then(|| {
        std::env::set_var("ORBITERS_NO_NETWORK_LISTENING", "1");
        std::thread::spawn(crate::children::require_idle_host)
    });
    let mut require_idle_host = move || -> anyhow::Result<()> {
        if let Some(scan) = idle_scan.take() {
            scan.join().map_err(|_| anyhow::anyhow!("the idle host check failed"))??; // i18n: not shown (a developer's command line)
            orbiters_core::start_trace::stage("idle host"); // i18n: not shown (the start trace)
        }
        Ok(())
    };
    // A second launch shows the window instead (or quits the app with `--quit`); a hidden one (Windows or SteamVR
    // starting the app while it runs) changes nothing.
    let slot: Arc<Mutex<Option<Arc<Service>>>> = Arc::default();
    let pending_quit = Arc::new(AtomicBool::new(false));
    let requests = slot.clone();
    let early_quit = pending_quit.clone();
    // Opened while a hidden start goes on (Windows' sign-in, a slow computer): its window opens as soon as there is a service to do it.
    let opened_early = Arc::new(AtomicBool::new(false));
    let early_show = opened_early.clone();
    let _instance = match single::acquire(!hidden, move |request| {
        let svc = {
            // (noted while the slot is held: whoever fills it looks at the note after)
            let slot = requests.locked();
            if slot.is_none() && request == single::Request::Show {
                early_show.store(true, Ordering::Release);
            }
            slot.clone()
        };
        let Some(svc) = svc else {
            if request == single::Request::Quit {
                early_quit.store(true, Ordering::Release);
                orbiters_core::diagnostics::closing();
            }
            return;
        };
        match request {
            single::Request::Show => svc.started_again(),
            single::Request::Quit => svc.quit(),
        }
    })? {
        single::Instance::First(guard) => guard,
        single::Instance::Other(asked) => {
            match asked {
                single::Asked::Nothing => log_info!("{hidden}", hidden = Word(orbiters_core::diagnostics::HIDDEN_START)), // i18n: not shown (the log)
                single::Asked::Heard(after) => log_info!("a start beside the app that runs: that one was asked for its window, and heard it after {ms} ms", ms = after.as_millis() as u64), // i18n: not shown (the log)
                single::Asked::NotHeard(within) => log_warn!("a start beside the app that runs: that one was asked for its window, and did not hear it within {ms} ms", ms = within.as_millis() as u64), // i18n: not shown (the log)
            }
            return Ok(());
        }
    };
    orbiters_core::start_trace::stage("one instance"); // i18n: not shown (the start trace)
    // (read before anything tidies the note it is in)
    let by_itself = !hidden && controller::update::came_back_by_itself();
    // An update is being installed since the person quit: this process would hold its files. Its setup opens the app after it.
    #[cfg(windows)]
    if crate::children::sandboxed_service().is_none() && left_to_the_setup(hidden) {
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    if crate::children::sandboxed_service().is_none() && crate::mac_update::left_to_the_update(hidden) {
        return Ok(());
    }
    // The flight recorder (batch 1207): VRChat's camera and tracking messages, kept while SteamVR runs. Started by the one service
    // only: a second launch that only shows the window or quits never writes or prunes the recorder's folder.
    crate::flight::start("service", String::new());
    let _ = orbiters_core::osc::SENT.set(crate::flight::osc_sent);

    // An update that was ready when the app last quit installs now, before anything runs; its setup starts the app
    // again once done.
    #[cfg(windows)]
    let mut notice = None;
    let found = || {
        #[cfg(windows)]
        if !hidden {
            notice = update_notice();
        }
    };
    if let Some((setup, dir)) = controller::update::pending_setup(found) {
        require_idle_host()?;
        match controller::update::start_setup(&setup, &dir, hidden) {
            #[cfg(windows)]
            Ok(Some(mut child)) if notice.is_some() => {
                allow_foreground(child.id());
                until_setup_shows(&mut child);
                return Ok(());
            }
            Ok(_) => return Ok(()),
            // Windows blocking it (production 12-13, os 4551) is noted: the app says so once it runs (controller/update.rs).
            Err(e) => {
                let blocked = orbiters_core::app_log::Word(if controller::update::setup_refused(&e) { "Windows blocked its setup" } else { "its setup" }); // i18n: not shown (the log)
                log_warn!("the update could not start: {blocked}: {e}", blocked = blocked, e = e);
            }
        }
    }

    #[cfg(windows)]
    drop(notice);

    // (a sandbox's service never touches the person's own launch agent: it would name the test's program)
    #[cfg(target_os = "macos")]
    if crate::children::sandboxed_service().is_none() {
        crate::startup::mac::follow_this_program();
    }

    let mut settings = Settings::load_as_service();
    // Diagnostics turned off and the app ended before the settings were saved: off still (the turn off is kept on disk at
    // once, orbiters_core::diagnostics::spool::veto), until the person turns them on.
    settings.diagnostics.enabled = orbiters_core::diagnostics::enabled_at_start(&orbiters_core::paths::logs_dir(), settings.diagnostics.enabled);
    // (beside the start: a disk that sleeps or a network drive that is gone answers after seconds)
    let folders = made_beside(settings.sessions_dir.clone(), settings.raw_captures_dir.clone());
    // The VR motion recorder readied above writes only if Settings › In the headset says so (off by default).
    crate::flight::set_wanted(settings.flight_recorder);
    // A calibration check is never carried over from an earlier run (it shows a card in the headset): on only from Settings.
    crate::calcheck::not_carried_over(&mut settings);
    // Where the window and the overlay link, and the window started at once (batch 1230): its process and its GPU start take
    // some 300 ms, the rest of this start some 20 to 60, and both run side by side. The window links once this listens.
    anyhow::ensure!(!crate::window_up::test_word("app"), "made to end (a test)"); // i18n: not shown (a test)
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let endpoint = Endpoint { port: listener.local_addr()?.port(), token: uuid::Uuid::new_v4().simple().to_string() };
    let exe = std::env::current_exe()?;
    let asked_for = Instant::now();
    let early_start = if hidden { None } else { start_early(&exe, &endpoint, &settings) };
    // (the window there, or the start that Windows is still at)
    let (early_window, late_window) = match early_start.map(|starts| (starts.recv_timeout(WINDOW_STARTS_WITHIN), starts)) {
        None | Some((Ok(Err(_)) | Err(mpsc::RecvTimeoutError::Disconnected), _)) => (None, None),
        Some((Ok(Ok(child)), _)) => (Some((child, Instant::now())), None),
        Some((Err(mpsc::RecvTimeoutError::Timeout), starts)) => {
            log_info!("start: Windows is still at the start of the window's program: the start goes on"); // i18n: not shown (the log)
            (None, Some(starts))
        }
    };
    orbiters_core::start_trace::stage("window started"); // i18n: not shown (the start trace)
    // (the window process reaches nothing of VRChat or SteamVR: the scan is waited for before the controller, which does)
    require_idle_host()?;
    if crate::children::sandboxed_service().is_none() {
        // (its own lock keeps the account's worker off the same files if it goes on past its time)
        at_most("project-recovery", RECOVERY_WITHIN, || crate::device_projects::recover(RECOVERY_WITHIN)); // i18n: not shown (a thread's name)
    }
    let unmade = folders.recv_timeout(FOLDERS_WITHIN);
    orbiters_core::start_trace::stage("settings");
    let ctl = Controller::new(settings);
    orbiters_core::start_trace::stage("controller");
    let service = Service::around(ctl.clone(), endpoint, exe);
    // A restart comes back on the page the window showed: the window opens on it once linked (set before it can link).
    if !hidden {
        if let Some(page) = page {
            *service.page_for_window.locked() = Some(format!("window:{page}"));
        }
    }
    let door = Arc::new(Door { service: service.clone(), listener: Mutex::new(Some(listener)) });
    let starting = door.open_within(LINK_WITHIN);
    match unmade {
        Ok(told) => told.into_iter().for_each(|told| ctl.notify(NoticeKind::Warning, told)),
        Err(_) => {
            // (A slow disk, by design no reason to wait: what it says later is told then. 60154, 60688.)
            log_info!("start: the capture folders' disk has not answered yet: the start goes on"); // i18n: not shown (the log)
            let ctl = ctl.clone();
            std::thread::Builder::new().name("folders-told".into()).spawn(move || {
                folders.recv().into_iter().flatten().for_each(|told| ctl.notify(NoticeKind::Warning, told));
            }).or_log("a thread could not be started");
        }
    }
    // What an earlier run of the FPS booster left comes back before anything else starts.
    if crate::children::sandboxed_service().is_none() {
        ctl.start_booster();
    }
    // What writes killed between their temporary file and its rename left beside the settings (REL-14 c).
    if let Some(dir) = orbiters_core::paths::settings_file().parent().map(std::path::Path::to_path_buf) {
        std::thread::Builder::new().name("tmp-sweep".into()).spawn(move || {
            remove_stale_temporaries(&dir, Duration::from_secs(24 * 3600));
        }).or_log("a thread could not be started");
    }
    if !orbiters_core::here::HERE.around() {
        crate::device_pictures::ask_changes_of(crate::worlds::followed::changed);
    }
    ctl.start();
    orbiters_core::start_trace::stage("controller started"); // i18n: not shown (the start trace)
    if cfg!(windows) && crate::children::sandboxed_service().is_none() {
        // What the launch screen shows is made before anybody can press Play in the headset.
        let ctl = Arc::downgrade(&ctl);
        crate::overlay::worlds::show::light_copies_before_vr(
            move || {
                let s = ctl.upgrade()?.view();
                let game = s.vrchat.running || !matches!(s.launcher.game, orbiters_core::launcher::Game::NotRunning);
                Some(game || s.steamvr.running || !s.settings.vr_space.launching)
            },
            || !crate::device_link::metered(),
        );
    }
    ctl.start_bridge();

    #[cfg(not(windows))]
    let (quit_tx, quit_rx) = mpsc::channel();
    let window_started = early_window.is_some() || late_window.is_some();
    if let Some((child, started)) = early_window {
        service.adopt_window(child, started);
    }
    if let Some(starts) = late_window {
        service.is_starting(asked_for, starts);
    }
    service.the_app.store(true, Ordering::Relaxed);
    #[cfg(not(windows))]
    {
        *service.quit_tx.locked() = Some(quit_tx);
    }
    *slot.locked() = Some(service.clone());
    let weak = Arc::downgrade(&service);
    service.ctl.set_restarter(Box::new(move |setup, dir| {
        if let Some(svc) = weak.upgrade() {
            svc.restart_into(setup, dir);
        }
    }));
    service.lend_pages();
    crate::controller::member::empty_spool();

    service.usage.open_for_service(crate::usage::spool::folder(), service.ctl.view().settings.usage.enabled);
    crate::usage::spool::set_current(service.usage.clone());
    let ctl = service.ctl.clone();
    let who = service.ctl.clone();
    service.usage.clone().run(
        move || ctl.view().settings.usage,
        move || {
            let snap = who.view();
            let known = !matches!(snap.account.state, crate::state::AccountState::Unknown | crate::state::AccountState::Checking { .. });
            known.then(|| (crate::usage::perf::agent_driving(&snap), who.usage_account()))
        },
    );
    // Diagnostics reports (docs/diagnostics.md): a run of before that ended without quitting is reported now, and what every
    // process queued goes to Orbiters while the setting is on and once the person answered.
    let consent = service.ctl.view().settings.diagnostics;
    orbiters_core::diagnostics::setting_applied(consent.enabled, consent.answered());
    let (usage, counting) = (service.usage.clone(), service.ctl.clone());
    orbiters_core::diagnostics::programs_are(crate::children::running);
    orbiters_core::diagnostics::service_started(&orbiters_core::paths::logs_dir(), move |how| usage.counted("The run before", how, counting.view().settings.usage.enabled)); // i18n: not shown (a name of the statistics)
    if pending_quit.load(Ordering::Acquire) {
        log_info!("quit arrived during startup; closing cleanly"); // i18n: not shown (the log)
        service.quit();
        return Ok(());
    }
    crash_for_a_test();
    orbiters_core::diagnostics::send::run(orbiters_core::diagnostics::spool_dir(&orbiters_core::paths::logs_dir()));
    // The people this app knows by name now (the VRChat account, its friends): masked by name in this process's reports.
    if orbiters_core::diagnostics::reporting_build() {
        service.ctl.schedule(
            controller::scheduler::Lane::Local,
            "diagnostics-names",
            |s| controller::rest::Part::of(&s.launcher),
            move |known| {
                let snap = known.view();
                let launcher = &snap.launcher;
                let names = launcher.me.iter().chain(launcher.friends.iter()).map(|f| f.name.clone());
                orbiters_core::diagnostics::set_names("vrchat", names.collect::<Vec<_>>());
                drop(snap);
                controller::scheduler::Step::Wait(Some(Duration::from_secs(60)))
            },
        );
    }
    drop(starting);
    door.open()?;
    orbiters_core::start_trace::stage("listening");
    // The window started above is seen to until it is up; one that could not be started is started once more, as a second launch would.
    // Whoever opens the app asks for its window, on whatever page (a shared file's, a restart's): it does not stay behind a program that fills
    // the screen. An update that waited for work to end brings the app back by itself.
    let who = if hidden { Asks::Start } else if by_itself { Asks::App } else { Asks::First };
    if window_started {
        log_info!("{by} asks for the window: one was started with it", by = Word(who.said())); // i18n: not shown (the log)
        service.see_to_the_window(who, None);
    } else if !hidden || opened_early.load(Ordering::Acquire) {
        service.show_window_for(who);
    }
    orbiters_core::start_trace::done("service", "ready"); // i18n: not shown (the start trace)
    WAS_THERE.store(true, Ordering::Release);
    #[cfg(windows)]
    crate::no_window::what_the_setup_left();
    service.ctl.start_updating();

    service.keep()?;
    crate::perf::held::watch("service");

    #[cfg(windows)]
    {
        tray_loop(&service)?;
        // Belt-and-suspenders: if the tray loop exited cleanly via an external WM_QUIT, clear the running mark.
        orbiters_core::diagnostics::closing();
    }
    // AppKit keeps the main thread until the process ends: this thread ends it once the service has quit.
    #[cfg(target_os = "macos")]
    {
        std::thread::Builder::new().name("leaving".into()).spawn(move || {
            let _ = quit_rx.recv();
            std::thread::sleep(Duration::from_millis(300));
            crate::mac::leave(move || drop(_instance));
        })?;
        crate::mac::run_service(service.clone())?;
    }
    #[cfg(target_os = "linux")]
    crate::linux::tray::run(&service, &quit_rx);

    // Let the windows read their Close before the process goes.
    #[cfg(not(target_os = "macos"))]
    std::thread::sleep(Duration::from_millis(300));
    Ok(())
}

/// Why Windows asked the service process to close cleanly.
#[cfg(windows)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EndReason {
    /// Confirmed OS shutdown / reboot / logoff (`WM_ENDSESSION` with `wParam != 0`).
    SessionEnd(isize),
    /// Graceful close sent to the hidden top-level window (Restart Manager, installer, or Task Manager `WM_CLOSE`).
    WindowClose,
    /// Console control event (`CTRL_CLOSE_EVENT`, `CTRL_LOGOFF_EVENT`, `CTRL_SHUTDOWN_EVENT`).
    ConsoleCtrl(u32),
}

/// Lightweight hidden top-level Win32 window (never `HWND_MESSAGE`: Windows only broadcasts
/// `WM_QUERYENDSESSION`/`WM_ENDSESSION` and Restart Manager `WM_CLOSE` to top-level windows) so Windows shutdown,
/// reboot, logoff, and installer/Restart Manager graceful closes remove the diagnostics running mark, checkpoint
/// pending SQLite visits, and trigger a bounded quit instead of leaving an `unclean-exit` report for the next start.
#[cfg(windows)]
mod session_end {
    use super::EndReason;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::OnceLock;
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindowLongPtrW, RegisterClassExW, SetWindowLongPtrW,
        CREATESTRUCTW, GWLP_USERDATA, WINDOW_EX_STYLE, WM_CLOSE, WM_ENDSESSION, WM_NCCREATE, WM_NCDESTROY,
        WM_QUERYENDSESSION, WNDCLASSEXW, WS_OVERLAPPED,
    };

    const CLASS_NAME: PCWSTR = w!("OrbitersSessionEndListener");

    struct Callback {
        ended: AtomicBool,
        on_end: Box<dyn Fn(EndReason) + Send>,
    }

    pub(super) struct SessionEndWindow {
        hwnd: HWND,
    }

    impl SessionEndWindow {
        pub(super) fn new(on_end: impl Fn(EndReason) + Send + 'static) -> anyhow::Result<Self> {
            let hinstance = register_class()?;
            let state = Box::into_raw(Box::new(Callback { ended: AtomicBool::new(false), on_end: Box::new(on_end) }));
            // Top-level hidden window (`hwndparent = None`, NOT `HWND_MESSAGE`, and without `WS_VISIBLE`) so Windows
            // delivers `WM_QUERYENDSESSION`, `WM_ENDSESSION`, and `WM_CLOSE` while never appearing in the taskbar or Alt-Tab.
            let hwnd = unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    CLASS_NAME,
                    w!("Orbiters - N4N0 Session Listener"), // i18n: not shown (hidden Win32 window)
                    WS_OVERLAPPED,
                    0,
                    0,
                    0,
                    0,
                    None,
                    None,
                    Some(hinstance),
                    Some(state.cast()),
                )
            };
            match hwnd {
                Ok(hwnd) if !hwnd.is_invalid() => Ok(Self { hwnd }),
                Ok(_) => {
                    // Window creation returned null without dispatching WM_NCDESTROY.
                    unsafe { drop(Box::from_raw(state)) };
                    anyhow::bail!("CreateWindowExW returned null HWND") // i18n: not shown (Win32 error)
                }
                Err(e) => {
                    // `WM_NCCREATE`/`WM_NCDESTROY` do not run if CreateWindowExW failed early, unless the pointer was
                    // already attached and freed in `WM_NCDESTROY`. Because our `WM_NCCREATE` always succeeds, an early
                    // failure here means `state` was never freed.
                    unsafe { drop(Box::from_raw(state)) };
                    Err(e.into())
                }
            }
        }

        #[cfg(test)]
        pub(super) fn hwnd(&self) -> HWND {
            self.hwnd
        }
    }

    impl Drop for SessionEndWindow {
        fn drop(&mut self) {
            if !self.hwnd.is_invalid() {
                unsafe {
                    let _ = DestroyWindow(self.hwnd);
                }
                self.hwnd = HWND::default();
            }
        }
    }

    fn register_class() -> anyhow::Result<HINSTANCE> {
        static REGISTERED: OnceLock<Result<usize, String>> = OnceLock::new();
        let res = REGISTERED.get_or_init(|| unsafe {
            let module = GetModuleHandleW(None).map_err(|e| format!("GetModuleHandleW: {e}"))?;
            let hinstance: HINSTANCE = module.into();
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(wndproc),
                hInstance: hinstance,
                lpszClassName: CLASS_NAME,
                ..Default::default()
            };
            let atom = RegisterClassExW(&wc);
            if atom == 0 {
                let err = windows::core::Error::from_thread();
                // ERROR_CLASS_ALREADY_EXISTS (1410) is benign across modules/tests.
                if err.code() != windows::Win32::Foundation::ERROR_CLASS_ALREADY_EXISTS.to_hresult() {
                    return Err(format!("RegisterClassExW: {err}"));
                }
            }
            Ok(hinstance.0 as usize)
        });
        match res {
            Ok(raw) => Ok(HINSTANCE(*raw as *mut _)),
            Err(msg) => anyhow::bail!("{msg}"),
        }
    }

    unsafe fn fire_once(hwnd: HWND, reason: EndReason) {
        let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const Callback;
        if let Some(cb) = unsafe { ptr.as_ref() } {
            if !cb.ended.swap(true, Ordering::AcqRel) {
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    (cb.on_end)(reason);
                }));
            }
        }
    }

    unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        match msg {
            WM_NCCREATE => {
                let cs = lparam.0 as *const CREATESTRUCTW;
                if let Some(cs) = unsafe { cs.as_ref() } {
                    unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize) };
                }
                LRESULT(1)
            }
            WM_QUERYENDSESSION => {
                // Never block OS shutdown, reboot, or logoff.
                LRESULT(1)
            }
            WM_ENDSESSION => {
                if wparam.0 != 0 {
                    unsafe { fire_once(hwnd, EndReason::SessionEnd(lparam.0)) };
                } else {
                    log_info!("Windows session end was cancelled; continuing normally"); // i18n: not shown (the log)
                }
                LRESULT(0)
            }
            WM_CLOSE => {
                // Windows Restart Manager, installers, and polite Task Manager close send WM_CLOSE before force-killing.
                unsafe { fire_once(hwnd, EndReason::WindowClose) };
                LRESULT(0)
            }
            WM_NCDESTROY => {
                let ptr = unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) } as *mut Callback;
                if !ptr.is_null() {
                    unsafe { drop(Box::from_raw(ptr)) };
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }
}

/// Registers a Windows console control handler (`CTRL_CLOSE_EVENT`, `CTRL_LOGOFF_EVENT`, `CTRL_SHUTDOWN_EVENT`)
/// so non-GUI session ends and console-subsystem closes also clear the diagnostics running mark and flush cleanly.
#[cfg(windows)]
mod console_ctrl {
    use super::{handle_windows_session_end, EndReason, Service};
    use orbiters_core::locks::*;
    use std::sync::{Arc, Mutex, OnceLock, Weak};

    pub(super) const CTRL_CLOSE_EVENT: u32 = 2;
    pub(super) const CTRL_LOGOFF_EVENT: u32 = 5;
    pub(super) const CTRL_SHUTDOWN_EVENT: u32 = 6;

    #[link(name = "kernel32")]
    extern "system" {
        fn SetConsoleCtrlHandler(handler: Option<unsafe extern "system" fn(u32) -> i32>, add: i32) -> i32;
    }

    fn active_service() -> &'static Mutex<Option<Weak<Service>>> {
        static ACTIVE: OnceLock<Mutex<Option<Weak<Service>>>> = OnceLock::new();
        ACTIVE.get_or_init(|| Mutex::new(None))
    }

    pub(super) struct ConsoleCtrlGuard {
        registered: bool,
    }

    impl ConsoleCtrlGuard {
        pub(super) fn install(service: &Arc<Service>) -> Self {
            *active_service().locked() = Some(Arc::downgrade(service));
            let ok = unsafe { SetConsoleCtrlHandler(Some(ctrl_handler), 1) } != 0;
            if !ok {
                log_info!("SetConsoleCtrlHandler was not installed (no console attached)"); // i18n: not shown (the log)
            }
            Self { registered: ok }
        }
    }

    impl Drop for ConsoleCtrlGuard {
        fn drop(&mut self) {
            if self.registered {
                unsafe {
                    let _ = SetConsoleCtrlHandler(Some(ctrl_handler), 0);
                }
            }
            *active_service().locked() = None;
        }
    }

    pub(super) fn dispatch_event(ctrl_type: u32) -> bool {
        if !matches!(ctrl_type, CTRL_CLOSE_EVENT | CTRL_LOGOFF_EVENT | CTRL_SHUTDOWN_EVENT) {
            return false;
        }
        let svc = active_service().locked().as_ref().and_then(Weak::upgrade);
        if let Some(svc) = svc {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                handle_windows_session_end(&svc, EndReason::ConsoleCtrl(ctrl_type));
            }));
            true
        } else {
            false
        }
    }

    unsafe extern "system" fn ctrl_handler(ctrl_type: u32) -> i32 {
        i32::from(dispatch_event(ctrl_type))
    }
}

/// Synchronously marks diagnostics as cleanly closing, checkpoints pending visits, flushes the log,
/// and runs bounded service shutdown within Windows' shutdown / Restart Manager grace period.
#[cfg(windows)]
fn handle_windows_session_end(service: &Arc<Service>, reason: EndReason) {
    match reason {
        EndReason::SessionEnd(flags) => {
            log_info!("Windows session ending (flags 0x{:X}), closing cleanly", flags as usize); // i18n: not shown (the log)
        }
        EndReason::WindowClose => {
            log_info!("Windows window close (WM_CLOSE), closing cleanly"); // i18n: not shown (the log)
        }
        EndReason::ConsoleCtrl(event) => {
            log_info!("Windows console control event ({event}), closing cleanly", event = event); // i18n: not shown (the log)
        }
    }
    // (also a WM_CLOSE or a console's end: whoever sends it wants the app gone, not a setup started)
    service.windows_ends.store(true, Ordering::SeqCst);
    orbiters_core::diagnostics::closing();
    service.ctl.checkpoint_places();
    orbiters_core::app_log::flush(Duration::from_millis(250));
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    let svc = service.clone();
    if std::thread::Builder::new()
        .name("session-end-quit".into())
        .spawn(move || {
            svc.quit_for_session_end();
            let _ = done_tx.send(());
        })
        .is_ok()
    {
        let _ = done_rx.recv_timeout(Duration::from_secs(3));
    } else {
        service.quit_for_session_end();
    }
}

/// The tray needs a message loop on the thread that created it; menu text follows the capture state.
#[cfg(windows)]
fn tray_loop(service: &Arc<Service>) -> anyhow::Result<()> {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, GetMessageW, PostThreadMessageW, TranslateMessage, MSG, WM_APP};
    const CAPTURE_CHANGED: u32 = WM_APP + 1;

    // Hidden top-level window on this thread's message loop so OS shutdown/reboot/logoff and Restart Manager /
    // installer WM_CLOSE clear the running mark and flush pending visits before Windows terminates the process.
    let _session_end = {
        let svc = service.clone();
        match session_end::SessionEndWindow::new(move |reason| handle_windows_session_end(&svc, reason)) {
            Ok(w) => Some(w),
            Err(e) => {
                let hr = e.chain().find_map(|c| c.downcast_ref::<windows::core::Error>()).map(|we| we.code().0).unwrap_or(0);
                log_warn!("session-end window unavailable (hr {hr})", hr = hr); // i18n: not shown (the log)
                None
            }
        }
    };
    let _console_ctrl = console_ctrl::ConsoleCtrlGuard::install(service);

    // A sandboxed service (`run`) shows no icon beside the person's app.
    let mut tray = match crate::children::sandboxed_service().map_or_else(|| crate::tray::Tray::new(service.clone()).map(Some), |_| Ok(None)) {
        Ok(t) => t,
        Err(e) => {
            log_warn!("tray icon: {e}", e = e);
            None
        }
    };
    // Tell the loop when capturing starts or stops (menu items live on this thread): its mailbox hands it the states
    // where that changed, and no other. The tray shows no notice: one that comes while no window is open waits for the
    // next.
    let mailbox = Mailbox::watching(|s| s.is_capturing());
    service.ctl.subscribe(mailbox.clone());
    let main_thread = service.main_thread;
    std::thread::Builder::new().name("tray-watch".into()).spawn(move || {
        let mut capturing = false;
        while let Some((_, snapshot)) = mailbox.take() {
            if let Some(snapshot) = snapshot {
                if snapshot.is_capturing() != capturing {
                    capturing = snapshot.is_capturing();
                    unsafe {
                        let _ = PostThreadMessageW(main_thread, CAPTURE_CHANGED, WPARAM(capturing as usize), LPARAM(0));
                    }
                }
            }
        }
    })?;

    let mut msg = MSG::default();
    loop {
        let r = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if r.0 <= 0 {
            break;
        }
        if msg.message == CAPTURE_CHANGED {
            if let Some(t) = tray.as_mut() {
                t.update(msg.wParam.0 != 0);
            }
            continue;
        }
        // Quit began: the icon goes at once, while the service saves what it records and its programs leave.
        if msg.message == TRAY_GOES {
            tray = None;
            continue;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}

/// Whether the tray's Restart is left to the window: to come back on its page, or to ask about what it would interrupt.
fn tray_restart_goes_through_window(window_open: bool, busy_with: Option<&str>) -> bool {
    window_open || busy_with.is_some()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Batch 1209: a window whose GPU device was lost opens again, but not in a loop on a GPU that keeps failing.
    #[test]
    fn a_window_that_lost_its_gpu_opens_again_but_not_in_a_loop() {
        let (mut last, now) = (None, Instant::now());
        assert_eq!(reopen_on(&mut last, now), Reopen::Same);
        let again = now + Duration::from_secs(5);
        assert_eq!(reopen_on(&mut last, again), Reopen::OtherCard, "lost again at once: the card is what fails (60139)");
        assert_eq!(reopen_on(&mut last, again + Duration::from_secs(5)), Reopen::Closed, "and there too");
        assert_eq!(reopen_on(&mut last, again + REOPEN_APART), Reopen::Same, "a loss a minute later is a new one");
    }

    /// Batch 1236: only the person's Quit may install the update that waits: the tray's, the window's and Settings'. A restart,
    /// another program's `--quit` (the setup's, the uninstaller's), a Quit during the start and Windows ending never do.
    #[test]
    fn only_the_person_s_quit_installs_a_waiting_update() {
        let read = |file: &str| std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join(file)).unwrap();
        let service = read("service.rs");
        let service = &service[..service.find("pub(crate) mod tests {").unwrap()];
        let calls = |text: &str| text.lines().filter(|l| l.contains(".quit_by_person()")).map(|l| l.trim().to_string()).collect::<Vec<_>>();
        let here = calls(service);
        assert!(here.len() == 2 && here[0].starts_with("ToService::Quit =>") && here[1].contains("link-task"), "{here:?}");
        assert_eq!(calls(&read("tray.rs")).len(), 1, "the tray's Quit");
        let mac = calls(&read("mac.rs"));
        assert!(mac.len() == 1 && mac[0].contains("mac-quit-menu"), "the menu bar's Quit, never macOS ending the session: {mac:?}");
        assert!(service.contains("single::Request::Quit => svc.quit(),"));
        for (name, end) in [("fn restart(&self", "\n    }"), ("fn restart_into(&self", "\n    }"), ("fn handle_windows_session_end(", "\n}"), ("fn quit_for_session_end(&self", "\n    }")] {
            let at = service.find(name).unwrap();
            let body = service[at..].replace("\r\n", "\n");
            assert!(!body[..body.find(end).unwrap()].contains("quit_by_person"), "{name}");
        }
    }

    #[test]
    fn transient_unready_and_quit_retry_on_the_same_server_forever() {
        let session = Some((7, 100));
        for code in [Some(crate::overlay::EXIT_STEAMVR_GONE), Some(0), Some(1), None] {
            assert!(!overlay_due(None, OVERLAY_RETRY * 10, session, session, 1));
            assert!(!overlay_due(Some(code), Duration::from_secs(1), session, session, 1));
            assert!(overlay_due(Some(code), OVERLAY_RETRY, session, session, 1));
            for failures in [2, 10, u32::MAX] {
                assert!(!overlay_due(Some(code), OVERLAY_RETRY, session, session, failures));
                assert!(overlay_due(Some(code), OVERLAY_RETRY * 2, session, session, failures));
            }
        }
    }
    /// verify2 (OVERLAY-17): consecutive looks at the same child that ended after 1 s keep its 1 s of life, so it stays a quick failure.
    #[test]
    fn a_child_s_life_is_taken_at_its_end() {
        let mut seen = None;
        assert_eq!(lived_at_exit(&mut seen, false, Duration::from_millis(500)), Duration::from_millis(500));
        assert_eq!(lived_at_exit(&mut seen, true, Duration::from_secs(1)), Duration::from_secs(1));
        assert_eq!(lived_at_exit(&mut seen, true, Duration::from_secs(70)), Duration::from_secs(1), "still the 1 s it lived");
        assert_eq!(short_errors(5, Some(Some(1)), lived_at_exit(&mut seen, true, Duration::from_secs(90))), 6, "a quick failure");
        assert_eq!(lived_at_exit(&mut seen, false, Duration::from_millis(10)), Duration::from_millis(10), "a new child");
    }

    /// OVL2-13 and verify-vr: the panels' process gone closes the Ask N4N0 page only if it was that link that opened it; with the
    /// window talking and the panels' Ask never opened, neither the window's Talk nor its sentence (an AskPage close cancels the
    /// listening) is touched.
    #[test]
    fn the_panels_gone_close_only_their_own_ask_page() {
        let said = |talk: bool, ask: bool| orbit_gone(talk, Some(3), ask).iter().map(|c| format!("{c:?}")).collect::<Vec<String>>();
        let theirs = said(true, true);
        assert!(theirs.iter().any(|c| c.contains("AskPage") && c.contains("false")), "{theirs:?}");
        assert!(theirs.iter().any(|c| c.starts_with("Talk") && c.contains("press: Some(3)")), "their Talk let go, the press they held: {theirs:?}");
        let window_talking = said(false, false);
        assert!(!window_talking.iter().any(|c| c.contains("AskPage") || c.starts_with("Talk")), "nothing of the window's: {window_talking:?}");
        assert!(window_talking.iter().any(|c| c.starts_with("MenuState")));
        let mut ask = TalkHolder::default();
        ask.ask(7, true);
        assert!(!ask.closed(9), "another link going away did not open it");
        assert!(ask.closed(7), "the link that opened it");
        ask.ask(7, true);
        ask.ask(7, false);
        assert!(!ask.closed(7), "closed already: nothing to close");
    }

    /// OVERLAY-22: after an overlay saw SteamVR quit, starts for that SteamVR are spaced 2, 4, 8, 16, 30 s from the last end;
    /// another SteamVR, or an overlay that connects, ends that at once; a clean end alone is not a quit.
    #[test]
    fn starts_against_a_quitting_steamvr_are_spaced_out() {
        let (old, new) = (Some((7, 100)), Some((8, 200)));
        let t = Instant::now();
        let s = |n: u64| t + Duration::from_secs(n);
        let mut q = AfterQuit::default();
        q.exited(Some(0), old, t);
        assert!(q.due(old, t), "a clean end is no quit: as before");
        q.started(old);
        q.exited(Some(crate::overlay::EXIT_STEAMVR_GONE), old, s(100));
        assert!(!q.due(old, s(101)) && q.due(old, s(102)), "2 s after the quit");
        assert!(q.due(new, s(100)), "another SteamVR: at once");
        let mut at = 102;
        let mut waits = Vec::new();
        for _ in 0..6 {
            q.started(old);
            q.exited(Some(0), old, s(at)); // refused: "Retry"
            let wait = (0..=40).find(|w| q.due(old, s(at + w))).unwrap();
            waits.push(wait);
            at += wait;
        }
        assert_eq!(waits, [4, 8, 16, 30, 30, 30]);
        q.started(new);
        assert!(q.due(new, s(at)), "a start for another SteamVR ends the spacing");
        assert!(q.quit.is_none());
        q.exited(Some(crate::overlay::EXIT_STEAMVR_GONE), new, s(at));
        q.reset();
        assert!(q.due(new, s(at)), "an overlay that connected ends it");
    }

    /// OVERLAY-27: a wait that failed keeps the child as running; only a real exit lets another start.
    #[test]
    fn a_failed_wait_is_not_an_exit() {
        assert_eq!(child_exited(Err(std::io::Error::other("access denied"))), None);
        assert_eq!(child_exited(Ok(None)), None);
        let done = if cfg!(windows) { std::process::Command::new("cmd").args(["/C", "exit 3"]).status() } else { std::process::Command::new("sh").args(["-c", "exit 3"]).status() };
        assert_eq!(child_exited(Ok(Some(done.unwrap()))), Some(Some(3)));
    }

    /// OVERLAY-17: an overlay that keeps failing soon after it starts is started again 2 s, 4 s, then 8, 16 ... 120 s apart;
    /// a clean end, SteamVR going, or a child that lived a minute start the count again, and one error waits as before.
    #[test]
    fn an_overlay_that_keeps_failing_at_start_is_backed_off() {
        let soon = Duration::from_secs(1);
        assert_eq!(short_errors(0, None, soon), 0, "still running: nothing counted");
        assert_eq!(short_errors(0, Some(Some(1)), soon), 1);
        assert_eq!(short_errors(4, Some(None), soon), 5, "killed or unreadable counts as an error");
        assert_eq!(short_errors(4, Some(Some(0)), soon), 0, "a clean end (a retry) is not an error");
        assert_eq!(short_errors(4, Some(Some(crate::overlay::EXIT_STEAMVR_GONE)), soon), 0);
        assert_eq!(short_errors(4, Some(Some(1)), OVERLAY_LIVED), 0, "a child that lived a minute was a working start");
        // The first two errors wait as before: overlay_due's 2 s and 4 s alone decide.
        assert!(errors_waited(1, Duration::ZERO) && errors_waited(2, Duration::ZERO));
        let waits: Vec<u64> = (3..=12).map(|n| (0..=200).find(|s| errors_waited(n, Duration::from_secs(*s))).unwrap()).collect();
        assert_eq!(waits, [8, 16, 32, 64, 120, 120, 120, 120, 120, 120]);
        assert!(errors_waited(u32::MAX, OVERLAY_ERRORS_WAIT_AT_MOST));
    }

    #[test]
    fn steamvr_exit_restart_and_pid_reuse_allow_immediate_retry() {
        for next in [Some((8, 200)), Some((7, 200))] {
            assert!(overlay_due(Some(Some(crate::overlay::EXIT_STEAMVR_GONE)), Duration::ZERO, Some((7, 100)), next, 100));
            assert!(!overlay_due(None, Duration::ZERO, Some((7, 100)), next, 100));
        }
    }

    /// AD-1: the panels closing do not let go the Talk the window holds, and the reverse; the link that holds it does.
    #[test]
    fn only_the_link_that_holds_talk_lets_it_go_when_it_closes() {
        let (window, panels) = (1, 2);
        let mut talk = TalkHolder::default();
        assert!(talk.talk(window, true));
        assert!(!talk.closed(panels), "the panels never pressed Talk");
        assert!(talk.closed(window), "the window held it");
        assert!(!talk.closed(window), "let go once");
        assert!(talk.talk(panels, true));
        assert!(!talk.closed(window));
        assert!(talk.closed(panels));
        // verify-controller: a second press while the window holds it takes nothing over, and its release, or its
        // link closing, finishes nothing; the window's own release does.
        assert!(talk.talk(window, true));
        assert!(!talk.talk(panels, true), "N4N0 ignores it: it is not the panels' sentence");
        assert!(!talk.talk(panels, false), "nor theirs to finish");
        assert!(!talk.closed(panels));
        assert!(talk.talk(window, true), "the window's repeated press is still its own");
        assert!(talk.talk(window, false));
        assert!(!talk.closed(window), "let go");
    }

    /// REL-14 c: only `write_atomic`'s temporary files, and only old ones, are removed.
    #[test]
    fn only_old_temporaries_of_atomic_writes_are_swept() {
        assert!(is_atomic_temporary("vr-audio.json.171964-11.tmp"));
        assert!(is_atomic_temporary("settings.json.1-0.tmp"));
        for other in ["settings.json", "notes.tmp", "a.b-c.tmp", ".1-2.tmp", "x.12-.tmp", "settings.json.bad-1730000000"] {
            assert!(!is_atomic_temporary(other), "{other}");
        }
        let dir = std::env::temp_dir().join(format!("orbiters-tmp-sweep-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for f in ["kept.json", "vr-audio.json.5-1.tmp", "note.tmp"] {
            std::fs::write(dir.join(f), b"x").unwrap();
        }
        remove_stale_temporaries(&dir, Duration::from_secs(3600));
        assert!(dir.join("vr-audio.json.5-1.tmp").exists(), "a young one stays (a write may be under way)");
        remove_stale_temporaries(&dir, Duration::ZERO);
        assert!(!dir.join("vr-audio.json.5-1.tmp").exists());
        assert!(dir.join("kept.json").exists() && dir.join("note.tmp").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// How long a Send to Mixer takes in a test ([`Service::handle`]), unless it is taken back meanwhile.
    pub(crate) static FILE_WORK_TAKES: Mutex<Option<Duration>> = Mutex::new(None);

    /// DCT-24: file work whose thread could not start, or ended, is refused at once, as a full line's is.
    #[test]
    fn file_work_nothing_can_do_is_refused() {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        assert!(hand_over(Some(&tx), 1));
        assert!(!hand_over(Some(&tx), 2), "full");
        drop(rx);
        assert!(!hand_over(Some(&tx), 3), "its thread ended");
        assert!(!hand_over(None, 4), "its thread never started");
    }

    /// verify2-controller: with a slow export running and the link's line of file work full, more file work is refused
    /// at once, and the Stop sent after it is read and done without waiting for room.
    #[test]
    fn a_full_file_line_never_holds_a_stop() {
        let service = service();
        let window = linked(&service, Role::Window);
        *FILE_WORK_TAKES.lock().unwrap() = Some(Duration::from_secs(60));
        let before = service.ctl.stop_generation();
        for _ in 0..LINK_WORK + 4 {
            window.send(&ToService::SendToMixer { dir: PathBuf::from("no such session"), title: "t".into() });
        }
        let sent = Instant::now();
        window.send(&ToService::StopCapture);
        let stopped = until(|| service.ctl.stop_generation() > before);
        let took = sent.elapsed();
        *FILE_WORK_TAKES.lock().unwrap() = None;
        assert!(stopped, "the stop arrived");
        assert!(took < Duration::from_secs(10), "the stop waited {took:?} for room in the file line");
    }

    /// An overlay whose link comes while the app quits is told to close, and one that has none yet is told on its input.
    #[test]
    fn an_overlay_is_told_that_the_app_quits_linked_or_not() {
        let service = service();
        service.quitting.store(true, Ordering::Relaxed);
        let late = linked(&service, Role::Overlay);
        assert!(until(|| late.should_close()), "the link that came late");
        #[cfg(unix)]
        {
            let mut waits = Command::new("/bin/cat").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
            let mut input = waits.stdin.take();
            assert!(say_quit(&mut input) && !say_quit(&mut input), "once");
            assert!(crate::steamvr_start::quit_said(&mut waits.stdout.take().unwrap()));
            waits.wait().unwrap();
        }
    }

    use crate::link_between::{Between, Line};
    use crate::state::{AvatarMotion, N4n0Line, N4n0Who, ReconstructionJob, Snapshot};

    /// A service as `run` makes it and serving as `run` serves, around a controller that is never started.
    pub(crate) fn service() -> Arc<Service> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let endpoint = Endpoint { port: listener.local_addr().unwrap().port(), token: "link-test".into() };
        let service = Service::around(Controller::new(Settings::default()), endpoint, PathBuf::new());
        service.accept(listener).unwrap();
        service
    }

    /// A service whose start is not over, and its door.
    fn door_of_a_start() -> (Arc<Service>, Arc<Door>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let endpoint = Endpoint { port: listener.local_addr().unwrap().port(), token: uuid::Uuid::new_v4().simple().to_string() };
        let service = Service::around(Controller::new(Settings::default()), endpoint, PathBuf::new());
        let door = Arc::new(Door { service: service.clone(), listener: Mutex::new(Some(listener)) });
        (service, door)
    }

    /// 2026-12-23: a start stuck in one of its steps kept its window from linking for 4 min 42 s.
    #[test]
    fn a_start_that_is_stuck_links_its_window_all_the_same() {
        let (service, door) = door_of_a_start();
        let stuck = door.open_within(Duration::from_millis(50));
        let _window = linked(&service, Role::Window);
        // The start ends after all: the door is open already.
        drop(stuck);
        door.open().unwrap();
    }

    #[test]
    fn a_start_that_ends_in_time_opens_the_door_itself() {
        let (_service, door) = door_of_a_start();
        drop(door.open_within(Duration::from_millis(50)));
        std::thread::sleep(Duration::from_millis(200));
        assert!(door.listener.locked().is_some(), "nobody opened it before the start did");
        door.open().unwrap();
        assert!(door.listener.locked().is_none());
    }

    #[test]
    fn a_step_past_its_time_goes_on_by_itself() {
        let (let_go, held) = mpsc::channel::<()>();
        let (over, done) = mpsc::channel::<()>();
        assert!(!at_most("test-step", Duration::from_millis(50), move || {
            let _ = held.recv();
            let _ = over.send(());
        }));
        let_go.send(()).unwrap();
        done.recv_timeout(Duration::from_secs(10)).expect("its work was done in the end");
        assert!(at_most("test-step", Duration::from_secs(10), || {}));
    }

    /// A client of `role` linked to `service`.
    fn linked(service: &Arc<Service>, role: Role) -> Arc<ipc::Client> {
        ipc::Client::connect(&service.endpoint, role).unwrap()
    }

    /// A client of `role` linked to `service` through what can damage or hold the service's lines, or drop the
    /// connection.
    pub(crate) fn linked_through(service: &Arc<Service>, role: Role) -> (Arc<ipc::Client>, Between) {
        let between = Between::start(service.endpoint.port).unwrap();
        let client = ipc::Client::connect(&Endpoint { port: between.port(), token: service.endpoint.token.clone() }, role).unwrap();
        (client, between)
    }

    /// Waits up to five seconds for `done`.
    pub(crate) fn until(done: impl Fn() -> bool) -> bool {
        let started = Instant::now();
        while !done() && started.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(5));
        }
        done()
    }

    fn said(text: &str) -> N4n0Line {
        N4n0Line { who: N4n0Who::N4n0, text: text.into(), at_ms: 1, streaming: false, refs: Vec::new() }
    }

    fn whole(snapshot: &crate::state::Snapshot) -> serde_json::Value {
        serde_json::to_value(snapshot).unwrap()
    }

    /// Waits for `client` to hold what the service published, whole. The link's thread writes in its own time, so the clock is
    /// only against a hang (batch 1214 y9: five seconds ran out with the computer's desktop tests taking twice their time); what
    /// is judged is that the client gets there, and a failure says how far behind it stood.
    fn in_step(service: &Service, client: &ipc::Client) -> bool {
        let started = Instant::now();
        loop {
            if whole(&client.snapshot()) == whole(&service.ctl.view()) {
                return true;
            }
            if started.elapsed() > Duration::from_secs(60) {
                let (held, published) = (client.snapshot(), service.ctl.view());
                eprintln!("not in step after 60 s: the client holds picked {} afk {}, the service published picked {} afk {}", held.n4n0.calls.picked, held.n4n0.afk, published.n4n0.calls.picked, published.n4n0.afk);
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_refused_optimistic_edit_is_settled_on_its_own_link() {
        use crate::backend::{Backend, Remote};
        use crate::controller::vrchat_login::Command;

        let service = service();
        let other = linked(&service, Role::Orbit);
        let editor = linked(&service, Role::Window);
        let unchanged = other.snapshot();
        let publishes = service.ctl.publishes();

        // Nobody is signed in, so the service refuses Resume without publishing.
        Remote(editor.clone()).vrchat_login(Command::Resume);
        // This reply travels behind the answer to Resume on the same connection.
        editor.send(&ToService::WorkerLog);
        assert!(until(|| editor.worker_log().is_some()));
        assert!(!editor.snapshot().vrchat_login.busy, "refusal must clear the optimistic value");
        assert_eq!(service.ctl.publishes(), publishes);
        assert!(Arc::ptr_eq(&unchanged, &other.snapshot()));
    }

    /// The whole way, as the app runs it: the controller publishes, each link's thread writes what changed since what
    /// it last wrote, each client's thread takes it in. Every client holds what the service published, whichever part
    /// changed, however fast, whenever it connected, and after it asked for everything again.
    #[test]
    fn every_client_holds_what_the_service_published() {
        use orbiters_core::slice::Slice;
        let service = service();
        let ctl = service.ctl.clone();
        ctl.update(|s| s.n4n0.lines.push(said("before anyone was linked")));
        // The overlay's link: every state it can read.
        let overlay = linked(&service, Role::Overlay);
        assert!(in_step(&service, &overlay), "the first state, and the overlay counted as linked");
        assert!(overlay.snapshot().steamvr.overlay);
        // One part at a time: a plain value, a slice, a part inside a part, the settings.
        let before = overlay.snapshot();
        ctl.update(|s| s.vrchat.motion = Some(crate::state::AvatarMotion { in_station: false, seated: true, speed: 1.25, speed_at_ms: None }));
        assert!(in_step(&service, &overlay));
        ctl.update(|s| s.n4n0.panel = Some("N4N0's panel".into()));
        ctl.update(|s| {
            s.vrchat.world.players.insert("usr_1".into(), "Ada".into());
        });
        ctl.update(|s| s.settings.walk_boost.strength = 0.75);
        ctl.update(|s| s.projects_changed += 1);
        assert!(in_step(&service, &overlay));
        let after = overlay.snapshot();
        assert_eq!(after.settings.walk_boost.strength, 0.75);
        assert!(Slice::same(&before.n4n0.lines, &after.n4n0.lines) && Slice::same(&before.storage, &after.storage), "what did not change was not sent again");
        // A publish that changes nothing is told to nobody (XCT-18): no link writes, no client holds a new snapshot or draws.
        let before = overlay.snapshot();
        let (told, wrote) = (ctl.publishes(), service.links.lock().unwrap()[0].writes.load(Ordering::Relaxed));
        for _ in 0..50 {
            ctl.update(|s| s.n4n0.afk = false);
            ctl.update(|s| s.settings.walk_boost.strength = 0.75);
        }
        assert_eq!(ctl.publishes(), told);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(service.links.lock().unwrap()[0].writes.load(Ordering::Relaxed), wrote);
        assert!(Arc::ptr_eq(&before, &overlay.snapshot()), "told of a publish that changed nothing");
        // A window that opens later is handed everything, and then only what changes, at its own pace.
        let window = linked(&service, Role::Window);
        assert!(in_step(&service, &window));
        assert_eq!(window.snapshot().n4n0.lines.len(), 1);
        // Changes faster than the window's link writes (it skips states), of two parts that go together.
        for round in 0..300u32 {
            ctl.update(|s| {
                s.account.state = crate::state::AccountState::SignedIn { username: format!("member-{round}") };
                s.n4n0.calls.picked = round as usize;
                if round % 50 == 0 {
                    s.n4n0.lines.push(crate::state::N4n0Line { who: crate::state::N4n0Who::You, text: format!("line {round}"), at_ms: round as u64, streaming: false, refs: Vec::new() });
                }
            });
            // Whatever state a client holds meanwhile is one the service published: the two parts agree.
            for client in [&overlay, &window] {
                let held = client.snapshot();
                if let crate::state::AccountState::SignedIn { username } = &held.account.state {
                    assert_eq!(*username, format!("member-{}", held.n4n0.calls.picked), "parts of two states");
                }
            }
        }
        assert!(in_step(&service, &overlay) && in_step(&service, &window));
        assert_eq!(window.snapshot().n4n0.calls.picked, 299);
        ctl.update(|s| s.n4n0.afk = true);
        assert!(in_step(&service, &window) && in_step(&service, &overlay));
        assert!(window.snapshot().n4n0.afk);
    }

    /// Review S2: a client whose connection drops is let go by the service, and the one that comes back is a new link,
    /// handed everything as the service has it then.
    #[test]
    fn a_client_that_comes_back_is_handed_everything_again() {
        let service = service();
        let ctl = service.ctl.clone();
        let (first, between) = linked_through(&service, Role::Overlay);
        ctl.update(|s| s.projects_changed = 42);
        assert!(until(|| ctl.view().steamvr.overlay && service.linked(Role::Overlay) == 1));
        assert!(in_step(&service, &first));
        // The connection drops: the client says the service is gone, the service lets the link go and no longer counts
        // an overlay as linked.
        between.hang_up();
        assert!(until(|| first.should_close()));
        assert!(until(|| service.linked(Role::Overlay) == 0 && !ctl.view().steamvr.overlay));
        let held = first.snapshot();
        // Change settings while nobody is linked. The old link can still publish N4N0's status as it finishes closing.
        ctl.update(|s| s.settings.walk_boost.strength = 0.5);
        // It comes back: handed everything, and then what changes.
        let again = linked(&service, Role::Overlay);
        assert!(in_step(&service, &again));
        assert_eq!(again.snapshot().settings.walk_boost.strength, 0.5);
        assert_eq!(again.snapshot().projects_changed, 42);
        assert!(until(|| ctl.view().steamvr.overlay));
        ctl.update(|s| s.projects_changed = 43);
        assert!(in_step(&service, &again));
        assert_eq!(again.snapshot().projects_changed, 43);
        assert!(Arc::ptr_eq(&held, &first.snapshot()), "nothing of the new link reaches the client that went");
        // Coming and going again and again leaves no link behind.
        for _ in 0..3 {
            let (window, between) = linked_through(&service, Role::Window);
            assert!(in_step(&service, &window));
            between.hang_up();
            assert!(until(|| window.should_close()));
        }
        assert!(until(|| service.linked(Role::Window) == 0));
        assert_eq!(service.linked(Role::Overlay), 1);
    }

    /// A damaged line terminates the real service link. A new client receives a full current baseline.
    #[test]
    fn a_damaged_line_closes_and_a_new_link_starts_whole() {
        let service = service();
        for round in 1..=2 {
            let (client, between) = linked_through(&service, Role::Window);
            assert!(in_step(&service, &client));
            between.damage(&[Line::Changes]);
            service.ctl.update(|s| s.projects_changed = round);
            assert!(until(|| client.should_close()));
            assert!(until(|| service.linked(Role::Window) == 0));
            assert_eq!(between.passed().1, 1);
        }
        let again = linked(&service, Role::Window);
        assert!(in_step(&service, &again));
        assert_eq!(again.snapshot().projects_changed, 2);
    }

    /// Review S2: a reader that stops reading until the socket's buffers are full, then reads again. The service never
    /// waits for it, keeps one state for it and not a queue, and the newest state arrives whole when it reads again; the
    /// states it missed are never sent.
    #[test]
    fn a_reader_that_stalls_gets_the_newest_state_when_it_reads_again() {
        const ROUNDS: u32 = 300;
        let service = service();
        let ctl = service.ctl.clone();
        let (client, between) = linked_through(&service, Role::Overlay);
        assert!(in_step(&service, &client));
        let before = between.passed().0;
        between.hold(true);
        let writes = service.links.lock().unwrap()[0].writes.clone();
        // Await each write before publishing another, until one cannot complete while the proxy is held. This avoids
        // mistaking mailbox coalescing for full socket buffers. The overlay writer has no pacing delay.
        let mut blocked = false;
        for round in 0..100 {
            let before = writes.load(Ordering::Relaxed);
            ctl.update(|s| {
                *s.n4n0.lines = vec![said(&format!("{} {}", round, "x".repeat(1_000_000)))];
                s.projects_changed = round;
            });
            let began = Instant::now();
            while writes.load(Ordering::Relaxed) == before && began.elapsed() < Duration::from_millis(300) {
                std::thread::sleep(Duration::from_millis(2));
            }
            if writes.load(Ordering::Relaxed) == before {
                blocked = true;
                break;
            }
        }
        assert!(blocked, "the service writer must stall before the reader drains");
        // 200 kB that change every time, with a number in another part that goes with them: 60 MB in all, far more than
        // lies between two sockets.
        let big = "x".repeat(200_000);
        let started = Instant::now();
        for round in 0..ROUNDS {
            ctl.update(|s| {
                *s.n4n0.lines = vec![said(&format!("{round} {big}"))];
                s.projects_changed = round as u64;
            });
        }
        let publishing = started.elapsed();
        assert!(publishing < Duration::from_secs(20), "publishing waited for a reader that had stopped: {publishing:?}");
        let waiting: Vec<(usize, usize)> = service.links.lock().unwrap().iter().map(|l| l.mailbox.waiting()).collect();
        assert!(waiting.iter().all(|(states, messages)| *states <= 1 && *messages < 8), "one state waits, not a queue: {waiting:?}");
        assert!(client.snapshot().projects_changed < (ROUNDS - 1) as u64, "the reader has stopped");
        // It reads again. Whatever it holds on the way is a state the service published, and it ends on the newest.
        between.hold(false);
        let together = |s: &Snapshot| s.n4n0.lines.first().is_none_or(|line| line.text.starts_with(&format!("{} ", s.projects_changed)));
        let started = Instant::now();
        while client.snapshot().projects_changed < (ROUNDS - 1) as u64 && started.elapsed() < Duration::from_secs(20) {
            assert!(together(&client.snapshot()), "parts of two states");
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(in_step(&service, &client));
        assert_eq!(client.snapshot().projects_changed, (ROUNDS - 1) as u64);
        let sent = between.passed().0 - before;
        assert!(sent < ROUNDS as u64 / 2, "{sent} lines for {ROUNDS} states: what a stalled reader missed is skipped, not queued");
    }

    /// Review S2: parts that change in one publish arrive in one line (a world with who is in it; a capture with its
    /// statistics and its 3D view's progress), on a link that writes every state and on the window's, which skips
    /// some; and a change undone before the paced link wrote it ends undone on the client.
    #[test]
    fn parts_that_change_together_arrive_together_and_a_change_undone_ends_undone() {
        let service = service();
        let ctl = service.ctl.clone();
        let (window, overlay) = (linked(&service, Role::Window), linked(&service, Role::Overlay));
        let together = |s: &Snapshot| {
            let world = s.vrchat.world.world_id.clone().unwrap_or_default();
            let people = s.vrchat.world.players.keys().all(|id| id.ends_with(&world)) && (world.is_empty() || !s.vrchat.world.players.is_empty());
            let frames = s.capture.stats.as_ref().map_or(0, |stats| stats.frames);
            let capture = s.capture.session_dir.as_ref().map_or(frames == 0, |dir| *dir == PathBuf::from(format!("session-{frames}")))
                && s.reconstruction.as_ref().map_or(frames == 0, |job| job.iteration as u64 == frames);
            people && capture
        };
        for round in 1..=200u32 {
            ctl.update(|s| {
                let world = format!("wrld_{round}");
                s.vrchat.world.players = (0..3).map(|i| (format!("usr_{i}_{world}"), format!("Someone {i}"))).collect();
                s.vrchat.world.world_id = Some(world);
                s.capture.session_dir = Some(PathBuf::from(format!("session-{round}")));
                s.capture.stats.get_or_insert_with(Default::default).frames = round as u64;
                let mut job = ReconstructionJob::new(PathBuf::from("a session"), false);
                job.iteration = round;
                s.reconstruction = Some(job);
            });
            for client in [&window, &overlay] {
                assert!(together(&client.snapshot()), "round {round}: parts of two states");
            }
        }
        assert!(in_step(&service, &window) && in_step(&service, &overlay));
        assert_eq!(window.snapshot().capture.stats.as_ref().map(|stats| stats.frames), Some(200));
        // A to B and back to A, faster than the window's link writes: a plain value, a slice, a part inside a part.
        let a = ctl.view();
        for round in 0..40u32 {
            ctl.update(|s| {
                s.settings.walk_boost.strength = 0.9;
                s.worn_kit = Some(true);
                s.vrchat.motion = Some(AvatarMotion { in_station: true, seated: false, speed: round as f32, speed_at_ms: None });
                s.n4n0.panel = Some("B".into());
            });
            ctl.update(|s| {
                s.settings = a.settings.clone();
                s.worn_kit = a.worn_kit;
                s.vrchat.motion = a.vrchat.motion;
                s.n4n0.panel = a.n4n0.panel.clone();
            });
            if round % 8 == 0 {
                assert!(in_step(&service, &window) && in_step(&service, &overlay), "round {round}");
            }
        }
        // A state seen only here, and back: "in step" must not be an earlier A with a B still on its way.
        for frames in [201, 200] {
            ctl.update(|s| s.capture.stats.get_or_insert_with(Default::default).frames = frames);
            assert!(in_step(&service, &window) && in_step(&service, &overlay));
        }
        assert_eq!(whole(&window.snapshot()), whole(&a), "back on A, whole");
        assert_ne!(window.snapshot().settings.walk_boost.strength, 0.9);
    }

    /// The beta's usage statistics from a linked window: its steps become a session (started at the first one) in the service's spool; turned
    /// off in the settings, everything waiting is forgotten at once and nothing more is kept; a link that goes ends its session where it was.
    #[test]
    fn a_links_usage_becomes_a_session_and_the_switch_forgets_it() {
        use crate::usage::{Kind, Step};
        let service = service();
        let (window, between) = linked_through(&service, Role::Window);
        let step = |kind, screen: &str, control: Option<&str>| Step { at: crate::usage::now_ms(), kind, screen: screen.into(), from: None, control: control.map(Into::into) };
        window.send(&ToService::Usage { steps: vec![step(Kind::Enter, "Home", None), step(Kind::Press, "Home", Some("Open Settings")), step(Kind::Enter, "Settings", None)] });
        assert!(until(|| service.usage.waiting().len() == 4), "{:?}", service.usage.waiting());
        let kinds: Vec<String> = service.usage.waiting().iter().map(|e| format!("{} {}", e.kind, e.screen.as_deref().unwrap_or(""))).collect();
        assert_eq!(kinds, ["start Home", "enter Home", "press Home", "enter Settings"]);
        assert!(service.usage.waiting().iter().all(|e| e.surface == "app"));
        // The window goes: its session ends on Settings.
        drop(between);
        assert!(until(|| service.usage.waiting().last().is_some_and(|e| e.kind == "end")));
        assert_eq!(service.usage.waiting().last().and_then(|e| e.screen.clone()).as_deref(), Some("Settings"));
        // Turned off from another window: all forgotten, and what comes next is not kept.
        let other = linked(&service, Role::Window);
        other.send(&ToService::PatchSettings { patch: serde_json::json!({ "usage": { "enabled": false } }) });
        assert!(until(|| service.usage.waiting().is_empty()));
        other.send(&ToService::Usage { steps: vec![step(Kind::Enter, "Home", None)] });
        std::thread::sleep(Duration::from_millis(200));
        assert!(service.usage.waiting().is_empty(), "nothing kept while off");
    }

    /// Production 12-13 (issues cycle 2): "a folder could not be made: NotFound (os 2)", which folder not said and the
    /// person told nothing (recording would fail there). The folder that could not be made is named to the person, and
    /// one that could is not.
    #[test]
    fn a_capture_folder_that_cannot_be_made_is_named_to_the_person() {
        let base = std::env::temp_dir().join(format!("orbiters-capture-folders-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        // A file where a folder of the path must go: as a drive that is gone, it cannot be made.
        std::fs::write(base.join("file"), b"x").unwrap();
        let good = base.join("sessions");
        let bad = base.join("file").join("raw");
        let told = make_capture_folders(&[(Word("the recordings folder"), &good), (Word("the raw captures folder"), &bad)]);
        assert!(good.is_dir());
        assert_eq!(told.len(), 1, "{told:?}");
        assert!(told[0].contains(&bad.display().to_string()), "{}", told[0]);
        let _ = std::fs::remove_dir_all(&base);
    }

    /// The hidden top-level window on the tray loop. It answers `TRUE` to `WM_QUERYENDSESSION` and ignores a cancelled shutdown
    /// (`WM_ENDSESSION` with `wParam == 0`). What ends the app: a confirmed shutdown or logoff (`WM_ENDSESSION` with
    /// `wParam != 0`), and the `WM_CLOSE` Restart Manager and installers send before they kill. Both remove the diagnostics
    /// running mark at once and quit the service (`WM_QUIT`).
    #[cfg(windows)]
    #[test]
    fn windows_session_end_clears_running_mark_and_quits_only_when_confirmed() {
        use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{
            DispatchMessageW, GetMessageW, SendMessageW, TranslateMessage, MSG, WM_CLOSE, WM_ENDSESSION, WM_QUERYENDSESSION,
        };

        for (name, last, wparam) in [("WM_ENDSESSION(1)", WM_ENDSESSION, 1), ("WM_CLOSE", WM_CLOSE, 0)] {
            let dir = std::env::temp_dir().join(format!("orbiters-session-end-{}-{}", std::process::id(), uuid::Uuid::new_v4().simple()));
            std::fs::create_dir_all(&dir).unwrap();
            let run = orbiters_core::diagnostics::TestRun::arm(&dir);
            assert!(run.mark_exists(), "running mark must be present before shutdown");

            let (ready_tx, ready_rx) = std::sync::mpsc::channel();
            let loop_thread = std::thread::Builder::new()
                .name("test-session-end".into())
                .spawn(move || {
                    let svc = Service::around(
                        Controller::new(Settings::default()),
                        Endpoint { port: 0, token: "test-session-end".into() },
                        PathBuf::new(),
                    );
                    let svc_cb = svc.clone();
                    let window = session_end::SessionEndWindow::new(move |flags| handle_windows_session_end(&svc_cb, flags))
                        .expect("create hidden top-level session-end window");
                    let raw_hwnd = window.hwnd().0 as usize;
                    ready_tx.send((raw_hwnd, svc)).unwrap();
                    let mut msg = MSG::default();
                    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
                        unsafe {
                            let _ = TranslateMessage(&msg);
                            DispatchMessageW(&msg);
                        }
                    }
                })
                .unwrap();

            let (raw_hwnd, svc) = ready_rx.recv_timeout(Duration::from_secs(30)).expect("session-end window ready");
            let hwnd = HWND(raw_hwnd as *mut _);

            // 1. WM_QUERYENDSESSION must return TRUE (1) and leave the running mark and service untouched.
            let query_res = unsafe { SendMessageW(hwnd, WM_QUERYENDSESSION, Some(WPARAM(0)), Some(LPARAM(0))) };
            assert_eq!(query_res, LRESULT(1), "WM_QUERYENDSESSION must never block shutdown");
            assert!(run.mark_exists(), "WM_QUERYENDSESSION must not clear the running mark");
            assert!(!svc.quitting.load(Ordering::SeqCst), "WM_QUERYENDSESSION must not start quitting");

            // 2. WM_ENDSESSION(wParam = 0) means shutdown was cancelled: mark stays, service stays alive.
            let cancel_res = unsafe { SendMessageW(hwnd, WM_ENDSESSION, Some(WPARAM(0)), Some(LPARAM(0))) };
            assert_eq!(cancel_res, LRESULT(0));
            assert!(run.mark_exists(), "cancelled WM_ENDSESSION(0) must keep the running mark");
            assert!(!svc.quitting.load(Ordering::SeqCst), "cancelled WM_ENDSESSION(0) must not quit");

            // 3. The message that ends the app: mark removed synchronously and quit posted.
            let end_res = unsafe { SendMessageW(hwnd, last, Some(WPARAM(wparam)), Some(LPARAM(0))) };
            assert_eq!(end_res, LRESULT(0), "{name}");
            assert!(!run.mark_exists(), "{name} must synchronously clear the running mark");
            assert!(svc.quitting.load(Ordering::SeqCst), "{name} must trigger service quit");

            loop_thread.join().expect("tray message loop exits cleanly on WM_QUIT");
            drop(run);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// N5-follow: Windows console control events (`CTRL_CLOSE_EVENT`, `CTRL_LOGOFF_EVENT`, `CTRL_SHUTDOWN_EVENT`)
    /// synchronously clear the diagnostics running mark and trigger service quit, while ignoring unrelated events.
    #[cfg(windows)]
    #[test]
    fn windows_console_ctrl_events_clear_running_mark_and_quit() {
        for event in [
            console_ctrl::CTRL_CLOSE_EVENT,
            console_ctrl::CTRL_LOGOFF_EVENT,
            console_ctrl::CTRL_SHUTDOWN_EVENT,
        ] {
            let dir = std::env::temp_dir().join(format!("orbiters-ctrl-{event}-{}-{}", std::process::id(), uuid::Uuid::new_v4().simple()));
            std::fs::create_dir_all(&dir).unwrap();
            let run = orbiters_core::diagnostics::TestRun::arm(&dir);
            assert!(run.mark_exists());

            let svc = Service::around(
                Controller::new(Settings::default()),
                Endpoint { port: 0, token: "test-ctrl".into() },
                PathBuf::new(),
            );
            let _guard = console_ctrl::ConsoleCtrlGuard::install(&svc);
            assert!(!console_ctrl::dispatch_event(0), "CTRL_C_EVENT is not handled by session-end ctrl handler");
            assert!(run.mark_exists());
            assert!(console_ctrl::dispatch_event(event), "ctrl event {event} must be handled");
            assert!(!run.mark_exists(), "ctrl event {event} must synchronously clear running mark");
            assert!(svc.quitting.load(Ordering::SeqCst), "ctrl event {event} must trigger service quit");
            drop(_guard);
            drop(run);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
