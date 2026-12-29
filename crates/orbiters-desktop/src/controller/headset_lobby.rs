//! The headset without a game on a Mac: `obelisk-cli vr lobby` (the fork's `docs/PANEL.md`), kept alive while the person has it switched on in Settings. It opens a port for
//! paired headsets, so nothing here starts it but a [`Plan`], which only that switch makes ([`super::launcher`]'s `launcher_lobby_plan`). It ends when the switch goes off,
//! when N4N0 quits or dies (its standard input closes), and before anything of what it runs on is changed ([`Lobby::hold`]).

use super::obelisk_cli;
use orbiters_core::app_log::{OrLog as _, Word};
use orbiters_core::headset_panel::{self, Shape};
use orbiters_core::locks::*;
use orbiters_core::mac_vr::{self, Link, Quality, Stage};
use orbiters_core::obelisk::{self, Event};
use orbiters_core::{log_info, log_warn};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// How it is to run.
#[derive(Clone, Debug)]
pub struct Plan {
    pub program: PathBuf,
    /// The file of the headset's words, for an engine that takes one.
    pub words: Option<String>,
    /// Its picture's, for an engine that takes one: every game played in it has the same.
    pub quality: Option<Quality>,
    /// A game plays in the headset, or is about to: the lobby it is in stays as it is, and none is made beside it.
    pub game: bool,
    pub shape: Shape,
    /// The memory of N4N0's whole overlay, for an engine that shows it: the panel's file is not made then.
    pub memory: Option<String>,
}

/// Where it is, and in the person's words why the last one ended by itself.
pub type Said = (Option<mac_vr::Lobby>, Option<String>);

/// Told whenever that changes.
pub type Tell = Arc<dyn Fn(Said) + Send + Sync>;

/// How long one is given to end, and how long one lasted for its end to be no failure in a row.
const ENDS_WITHIN: Duration = Duration::from_secs(8);
const LASTED: Duration = Duration::from_secs(120);

/// How long after the `failures`th end in a row the next is made.
fn again_after(failures: u32) -> Duration {
    Duration::from_secs(match failures {
        0 | 1 => 5,
        2 => 20,
        3 => 60,
        _ => 300,
    })
}

struct Running {
    /// Waited for under the lock it is kept under, so that a signal never reaches another program.
    child: Child,
    program: PathBuf,
    quality: Option<Quality>,
    /// Closed, it ends.
    stdin: Option<ChildStdin>,
    asked_to_end: Arc<AtomicBool>,
}

#[derive(Default)]
struct Now {
    running: Option<Running>,
    held: u32,
    failures: u32,
    again: Option<Instant>,
}

pub struct Lobby {
    /// The panel's file, in a folder of its own.
    file: PathBuf,
    now: Mutex<Now>,
    over: Condvar,
}

/// While it is there no lobby runs.
pub struct Held(Arc<Lobby>);

impl Drop for Held {
    fn drop(&mut self) {
        self.0.now.locked().held -= 1;
    }
}

impl Lobby {
    /// One whose panel is kept beside `tools`, in N4N0's own folder.
    pub fn beside(tools: &Path) -> Self {
        Self { file: tools.with_file_name("headset").join("panel"), now: Mutex::default(), over: Condvar::new() } // i18n: not shown (a file)
    }

    pub fn file(&self) -> &Path {
        &self.file
    }

    /// Whether one runs (or is ending).
    pub fn runs(&self) -> bool {
        self.now.locked().running.is_some()
    }

    /// Keeps it as `plan` says; without one, none. Looked at every few seconds, and never waits.
    pub fn keep(self: &Arc<Self>, plan: Option<Plan>, tell: &Tell) {
        let mut now = self.now.locked();
        let Some(plan) = plan.filter(|_| now.held == 0) else {
            Self::ask_to_end(&mut now);
            (now.failures, now.again) = (0, None);
            return;
        };
        if let Some(running) = &now.running {
            // A newer program, or another picture: the lobby is made anew with it, once no game is in this one.
            if (&running.program, running.quality) != (&plan.program, plan.quality) && !plan.game {
                Self::ask_to_end(&mut now);
            }
            return;
        }
        if plan.game || now.again.is_some_and(|again| Instant::now() < again) {
            return;
        }
        if let Err(e) = self.start(&mut now, &plan, tell) {
            log_warn!("the headset's lobby could not start: {e}", e = e); // i18n: not shown (the log)
            Self::failed(&mut now);
        }
    }

    fn failed(now: &mut Now) {
        now.failures += 1;
        now.again = Some(Instant::now() + again_after(now.failures));
    }

    fn start(self: &Arc<Self>, now: &mut Now, plan: &Plan, tell: &Tell) -> std::io::Result<()> {
        let panel = match &plan.memory {
            Some(memory) => memory.into(),
            None => {
                headset_panel::make(&self.file, plan.shape)?;
                self.file.clone()
            }
        };
        let mut command = Command::new(&plan.program);
        command.args(["vr", "lobby", "--panel"]).arg(panel).args(["--link", "wifi"]); // i18n: not shown (a program's options)
        if let Some(words) = &plan.words {
            command.args(["--words", words]); // i18n: not shown (a program's option)
        }
        if let Some(quality) = plan.quality {
            command.args(["--quality", quality.word()]); // i18n: not shown (a program's option)
        }
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = crate::children::start(&mut command, "headset lobby", crate::children::Tie::Own)?; // i18n: not shown (the log)
        let (stdin, out) = (child.stdin.take(), child.stdout.take().expect("piped"));
        let asked = Arc::new(AtomicBool::new(false));
        now.running = Some(Running { child, program: plan.program.clone(), quality: plan.quality, stdin, asked_to_end: asked.clone() });
        let (lobby, tell) = (self.clone(), tell.clone());
        let owned = std::thread::Builder::new().name("headset-lobby".into()).spawn(move || lobby.follow(out, &asked, &tell));
        if owned.is_err() {
            if let Some(mut running) = now.running.take() {
                let _ = running.child.kill();
                let _ = running.child.wait();
            }
        }
        owned.map(drop)
    }

    /// The owner of one run: what it says, to its end.
    fn follow(&self, out: std::process::ChildStdout, asked: &Arc<AtomicBool>, tell: &Tell) {
        let began = Instant::now();
        tell((Some(mac_vr::Lobby::Waiting), None));
        // Its output is read until it ends, or the moment it is given for that is over.
        let reading = Arc::new(AtomicBool::new(false));
        let watched = reading.clone();
        let asked_here = asked.clone();
        let watch = std::thread::Builder::new().name("headset-lobby-end".into()).spawn(move || {
            let mut since = None;
            while !watched.load(Ordering::Relaxed) {
                if asked_here.load(Ordering::Relaxed) && since.get_or_insert_with(Instant::now).elapsed() >= ENDS_WITHIN {
                    watched.store(true, Ordering::Relaxed);
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        });
        if watch.is_err() {
            reading.store(true, Ordering::Relaxed);
        }
        let mut why = None;
        obelisk_cli::read_lines_until(out, &reading, |line| {
            match obelisk::event(&line) {
                Some(Event::Vr(run)) => {
                    let there = matches!(run.state, Stage::Connected | Stage::Back);
                    tell((Some(if there { mac_vr::Lobby::Connected } else { mac_vr::Lobby::Waiting }), None));
                }
                Some(Event::Error { code, .. }) if code != "cancelled" => {
                    log_warn!("the headset's lobby: {code}", code = Word(super::launcher::code_word(&code))); // i18n: not shown (the log)
                    why = Some(obelisk_cli::words_over_wifi(&code).unwrap_or_else(|| obelisk_cli::words(&code, "")));
                }
                _ => {}
            }
            true
        });
        reading.store(true, Ordering::Relaxed);
        if let Ok(watch) = watch {
            watch.join().ok();
        }
        // Its output is over: so is it in a moment, or it is ended.
        let until = Instant::now() + Duration::from_secs(1);
        let mut now = loop {
            let mut now = self.now.locked();
            let Some(running) = now.running.as_mut() else { break now };
            if Instant::now() < until && matches!(running.child.try_wait(), Ok(None)) {
                drop(now);
                std::thread::sleep(Duration::from_millis(30));
                continue;
            }
            let _ = running.child.kill();
            let _ = running.child.wait();
            now.running = None;
            break now;
        };
        let by_us = asked.load(Ordering::Relaxed);
        log_info!("the headset's lobby ended after {seconds} s, {how}", seconds = began.elapsed().as_secs(), how = Word(if by_us { "as asked" } else { "by itself" })); // i18n: not shown (the log)
        if !by_us {
            if began.elapsed() >= LASTED {
                now.failures = 0;
            }
            Self::failed(&mut now);
        }
        // (Made anew for the next one; who still draws or shows this one has it until they let go.)
        if self.file.exists() {
            std::fs::remove_file(&self.file).or_log("the headset's panel was not removed"); // i18n: not shown (the log)
        }
        drop(now);
        tell((None, why.filter(|_| !by_us)));
        self.over.notify_all();
    }

    fn ask_to_end(now: &mut Now) {
        let Some(running) = now.running.as_mut() else { return };
        if running.asked_to_end.swap(true, Ordering::Relaxed) {
            return;
        }
        running.stdin = None;
        #[cfg(unix)]
        if let Ok(pid) = i32::try_from(running.child.id()) {
            // SAFETY: a signal to a child of ours that nobody has waited for: that is done under this very lock, which lets go of it.
            unsafe { libc::kill(pid, libc::SIGTERM) };
        }
    }

    /// Before a start in the headset over `link`: the quality of the lobby it goes to. One that is ending, or that a start over the cable has no part in, is over first, and
    /// none is made until what this gives back is dropped.
    pub fn before_start(self: &Arc<Self>, link: Link) -> (Option<Quality>, Option<Held>) {
        {
            let now = self.now.locked();
            match &now.running {
                None => return (None, None),
                Some(running) if link == Link::Wifi && !running.asked_to_end.load(Ordering::Relaxed) => return (running.quality, None),
                Some(_) => {}
            }
        }
        (None, Some(self.hold()))
    }

    /// Ends it, without waiting: N4N0 quits.
    pub fn end(&self) {
        let mut now = self.now.locked();
        now.held += 1;
        Self::ask_to_end(&mut now);
    }

    /// Ends it and waits until it has: what it runs on, or its port, is about to be used by something else. None is made until what this gives back is dropped.
    pub fn hold(self: &Arc<Self>) -> Held {
        let mut now = self.now.locked();
        now.held += 1;
        Self::ask_to_end(&mut now);
        let until = Instant::now() + ENDS_WITHIN + Duration::from_secs(2);
        while now.running.is_some() {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            now = self.over.wait_timeout_locked(now, left).0;
        }
        drop(now);
        Held(self.clone())
    }
}
