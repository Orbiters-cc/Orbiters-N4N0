//! The Unity projects are looked for while Home is in front, when none of those known has the avatar worn: before, only opening Unity
//! projects looked, and whoever never did saw nothing of their avatar (2026-12-28). A quiet worker, one look at a time; the page's own
//! look takes over from it, and a game that starts ends it.
use super::state::State;
use orbiters_projects::discovery::{self, Scan};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Another look at the soonest, for the same avatar, once the person comes back to the window (from Unity, where they uploaded it);
/// each one that finds nothing doubles it: most of those nobody finds are somebody else's avatars.
const AGAIN: Duration = Duration::from_secs(60);
const AT_MOST: Duration = Duration::from_secs(3600);

/// What there is to say of a look.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    /// None under way.
    None,
    Going,
    /// Something new was written: Home reads the avatar again.
    News,
}

#[derive(Default)]
pub(super) struct Ahead {
    avatar: String,
    going: Option<(Receiver<()>, Arc<AtomicBool>)>,
    ended: Option<Instant>,
    vain: u32,
    /// The person was elsewhere since the last look.
    away: bool,
}

impl Ahead {
    fn due(&self, avatar: &str, now: Instant) -> bool {
        if self.avatar != avatar {
            return true;
        }
        let wait = AGAIN.saturating_mul(1 << self.vain.saturating_sub(1).min(6)).min(AT_MOST);
        self.away && self.ended.is_none_or(|at| now.saturating_duration_since(at) >= wait)
    }

    pub(super) fn stop(&mut self) {
        if let Some((_, cancel)) = self.going.take() {
            cancel.store(true, Ordering::Relaxed);
            // (What it was for is still to be found.)
            self.avatar.clear();
        }
    }

    fn take(&mut self, now: Instant) -> Look {
        let Some((rx, _)) = &self.going else { return Look::None };
        match rx.try_recv() {
            Ok(()) => Look::News,
            Err(TryRecvError::Empty) => Look::Going,
            Err(TryRecvError::Disconnected) => {
                (self.going, self.ended, self.away) = (None, Some(now), false);
                self.vain += 1;
                Look::News
            }
        }
    }

    /// `look`: looks for the projects, telling of each step, until it is told to stop.
    fn turn(&mut self, ctx: &egui::Context, avatar: Option<&str>, focused: bool, look: impl FnOnce(&AtomicBool, &mut dyn FnMut(&Scan)) + Send + 'static) -> Look {
        self.away |= !focused;
        let now = Instant::now();
        let said = self.take(now);
        let Some(avatar) = avatar.filter(|a| said == Look::None && focused && self.due(a, now)) else { return said };
        if self.avatar != avatar {
            (self.avatar, self.vain) = (avatar.into(), 0);
        }
        let (tx, rx) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let (stop, ctx, of) = (cancel.clone(), ctx.clone(), avatar.to_string());
        let started = orbiters_core::threads::start("projects-for-home", move || {
            let mut told = false;
            look(&stop, &mut |scan| {
                // Home need not wait for the whole look.
                if !told && !stop.load(Ordering::Relaxed) && scan.projects.iter().any(|p| p.avatars.iter().any(|a| a.id == of)) {
                    told = true;
                    discovery::save(scan);
                    let _ = tx.send(());
                    ctx.request_repaint();
                }
            });
            drop(tx);
            ctx.request_repaint();
        });
        if !started {
            return Look::None;
        }
        self.going = Some((rx, cancel));
        Look::Going
    }
}

impl State {
    /// Home is in front, once a frame; `avatar`: the one worn, when no project known here has it.
    pub fn look_for_worn(&mut self, ctx: &egui::Context, avatar: Option<&str>, focused: bool) -> Look {
        // (The page's own look is under way, or nothing here is real.)
        if self.fixture || self.scan_rx.is_some() {
            return Look::None;
        }
        self.ahead.turn(ctx, avatar, focused, |stop, told| {
            if let Err(e) = discovery::discover(discovery::cached(), false, stop, told) {
                orbiters_core::log_info!("home character: the projects could not be looked for: {why}", why = format!("{e:#}")); // i18n: not shown (the log)
            }
        })
    }

    /// A game starts: nothing is looked for beside it.
    pub fn stop_looking_for_worn(&mut self) {
        self.ahead.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_projects::avatars::Avatar;

    fn until(a: &mut Ahead, ctx: &egui::Context) -> Look {
        for _ in 0..2000 {
            match a.turn(ctx, None, true, |_, _| {}) {
                Look::Going => std::thread::sleep(Duration::from_millis(5)),
                said => return said,
            }
        }
        panic!("the look never ended");
    }

    #[test]
    fn an_avatar_nobody_has_is_looked_for_once_until_the_person_comes_back() {
        let (mut a, ctx) = (Ahead::default(), egui::Context::default());
        assert_eq!(a.turn(&ctx, None, true, |_, _| panic!("nothing is missing")), Look::None);
        assert_eq!(a.turn(&ctx, Some("one"), true, |_, _| {}), Look::Going);
        assert_eq!(until(&mut a, &ctx), Look::News);
        assert_eq!(a.turn(&ctx, Some("one"), true, |_, _| panic!("looked for a moment ago")), Look::None);
        // Away and back: not before a while, longer each time it was in vain.
        a.turn(&ctx, Some("one"), false, |_, _| panic!("the person is elsewhere"));
        let ended = a.ended.unwrap();
        assert!(!a.due("one", ended + AGAIN / 2) && a.due("one", ended + AGAIN));
        a.vain = 3;
        assert!(!a.due("one", ended + AGAIN * 3) && a.due("one", ended + AGAIN * 4));
        a.vain = 60;
        assert!(a.due("one", ended + AT_MOST));
        assert_eq!(a.turn(&ctx, Some("two"), true, |_, _| {}), Look::Going, "another avatar is looked for at once");
    }

    #[test]
    fn a_look_stopped_is_made_again() {
        let (mut a, ctx) = (Ahead::default(), egui::Context::default());
        let (tx, rx) = channel();
        a.turn(&ctx, Some("one"), true, move |stop, _| {
            while !stop.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(2));
            }
            let _ = tx.send(());
        });
        a.stop();
        rx.recv_timeout(Duration::from_secs(20)).expect("it was told to stop");
        assert_eq!(a.turn(&ctx, Some("one"), true, |_, _| {}), Look::Going);
        assert_eq!(until(&mut a, &ctx), Look::News);
    }

    #[test]
    fn projects_without_the_avatar_are_no_news() {
        let (mut a, ctx) = (Ahead::default(), egui::Context::default());
        let (tx, rx) = channel::<()>();
        a.turn(&ctx, Some("one"), true, move |_, told| {
            let project = discovery::Project { avatars: vec![Avatar { id: "other".into(), ..Default::default() }], ..Default::default() };
            told(&Scan { projects: vec![project].into(), ..Default::default() });
            let _ = rx.recv();
        });
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(a.take(Instant::now()), Look::Going);
        drop(tx);
        assert_eq!(until(&mut a, &ctx), Look::News);
    }
}
