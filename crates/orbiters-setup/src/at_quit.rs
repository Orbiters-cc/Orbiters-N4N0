//! The update the app leaves to this setup as the person quits it (batch 1236; `orbiters_update::at_quit` is what the two say to
//! each other): silent, and the app stays closed. Started again meanwhile, the app asks for the new version and leaves: from
//! then on the update says so on screen, as any update does, and opens the app once it is done.

use crate::{install, prepare_gpu, relaunch, swap, system, ui, Args};
use orbiters_ui::first_window::{is_shown, Notice};
use orbiters_update::at_quit::{AtWork, Open};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// An app started again is kept waiting this long at most, whatever holds this setup up: past it, the app runs as it is.
const AT_MOST: Duration = Duration::from_secs(300);
/// How often it is looked whether the app was started again.
const LOOK: Duration = Duration::from_millis(50);
/// How long the word on screen waits for the app's own window.
const APP_WINDOW_WITHIN: Duration = Duration::from_secs(15);

#[derive(Default)]
struct Held {
    work: Option<AtWork>,
    notice: Option<Notice>,
}

/// This update, said to be at work for as long as it is.
pub struct Update(Arc<Mutex<Held>>);

/// What is left to do once the update ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Then {
    /// Nobody started the app: it stays closed.
    StayClosed,
    Open { hidden: bool },
    /// The person started the app and it cannot be: they are told why.
    SayWhy,
}

/// `asked`: how the app was started meanwhile; `whole`: its folder holds one version whole; `runs`: it runs already.
fn then(asked: Option<Open>, whole: bool, runs: bool) -> Then {
    match asked {
        None => Then::StayClosed,
        Some(open) if whole && !runs => Then::Open { hidden: open == Open::Tray },
        Some(Open::Window) => Then::SayWhy,
        Some(Open::Tray) => Then::StayClosed,
    }
}

impl Update {
    /// Said to be at work from here on (an app that cannot be told runs as ever: the update then waits for another time).
    pub fn begin() -> Self {
        let work = AtWork::begin().map_err(|e| eprintln!("the app cannot be told of this update: {e}")).ok(); // i18n: not shown (a log line)
        Self(Arc::new(Mutex::new(Held { work, notice: None })))
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Looks, on a thread, whether the person starts the app: this says on screen that it updates.
    pub fn watch(&self) {
        let held = Self(self.0.clone());
        let began = Instant::now();
        let watched = std::thread::Builder::new().name("at-quit".into()).spawn(move || loop {
            {
                let mut held = held.held();
                let Some(work) = &held.work else { return };
                if began.elapsed() >= AT_MOST {
                    *held = Held::default();
                    return;
                }
                if work.asked() == Some(Open::Window) && held.notice.is_none() {
                    held.notice = ui::update_notice();
                }
            }
            std::thread::sleep(LOOK);
        });
        if let Err(e) = watched {
            eprintln!("nothing looks for an app started again: {e}"); // i18n: not shown (a log line)
        }
    }

    /// The update itself; this setup's exit code.
    pub fn run(self, args: &Args, payload: Option<&'static [u8]>) -> i32 {
        let progress = install::Progress::default();
        progress.ask_nobody();
        let result = crate::run_task(args, payload, &progress, true);
        crate::after_update(args, &result);
        if let Err(e) = &result {
            eprintln!("{e:#}");
        }
        if let Some(dir) = crate::install_dir(args) {
            self.leave(&dir, &result);
        }
        result.is_err() as i32
    }

    fn leave(&self, dir: &Path, result: &anyhow::Result<()>) {
        // The new version's first window then finds its GPU work done, whoever starts it.
        if result.is_ok() {
            prepare_gpu(dir);
        }
        let whole = swap::whole(dir);
        // Over right before the app is started: it would take this for an update still at work.
        let (work, notice) = {
            let mut held = self.held();
            (held.work.take(), held.notice.take())
        };
        let asked = work.and_then(AtWork::over);
        match then(asked, whole, system::app_runs_from(dir)) {
            Then::StayClosed => {}
            Then::Open { hidden } => {
                if relaunch(dir, hidden) && !hidden {
                    let began = Instant::now();
                    while began.elapsed() < APP_WINDOW_WITHIN && !is_shown(None, Some(orbiters_update::DISPLAY_NAME)) {
                        std::thread::sleep(LOOK);
                    }
                }
            }
            Then::SayWhy => {
                drop(notice);
                if let Err(e) = result {
                    system::message(&format!("{e:#}"), false, true);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Quit means quit: the app opens after the update only when it was started again meanwhile, as it was started, and only
    /// from a folder holding one version whole.
    #[test]
    fn the_app_opens_after_the_update_only_when_it_was_started_again() {
        assert_eq!(then(None, true, false), Then::StayClosed);
        assert_eq!(then(None, false, false), Then::StayClosed, "a failure nobody waits for is said by the app's next start");
        assert_eq!(then(Some(Open::Window), true, false), Then::Open { hidden: false });
        assert_eq!(then(Some(Open::Tray), true, false), Then::Open { hidden: true });
        assert_eq!(then(Some(Open::Window), false, false), Then::SayWhy);
        assert_eq!(then(Some(Open::Window), true, true), Then::SayWhy, "the app that never left");
        assert_eq!(then(Some(Open::Tray), false, false), Then::StayClosed);
    }
}
