//! Keeps the process of the avatar out on the desktop (`crate::buddy`): started while the switch under the avatar on Home is on, so
//! that N4N0 starting again brings it out again. One that ends without a word fell over: the switch goes off, Home shows the avatar
//! again and says so, and the log has why.

use super::Service;
use crate::controller::buddy::{may_be_ahead, rests, wanted, ROLE};
use crate::ipc::Role;
use crate::state::{BuddyStage, BuddyWord, Snapshot};
use orbiters_core::locks::*;
use orbiters_core::{log_info, log_warn};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// What it does not act on ([`is_news`]) goes along with a state this long after the last one it was told.
pub(super) const AT_LEAST: Duration = Duration::from_secs(5);
/// The keeper looks after the process this often while there is one.
const LOOKS: Duration = Duration::from_secs(1);
/// Called home, it is there by then.
const HOME_BY: Duration = Duration::from_secs(12);
/// Made ready ahead, it waits so long after the mouse was last by what sends it out.
const WAITS_AHEAD: Duration = Duration::from_secs(15);
/// Signed out this long, it was no hiccup.
const SIGNED_OUT: Duration = Duration::from_secs(3);

/// Whether its process does anything about what changed from `was` to `is`: it is not woken by anything else.
pub(super) fn is_news(was: &Snapshot, is: &Snapshot) -> bool {
    was.buddy != is.buddy || rests(was) != rests(is) || wanted(was) != wanted(is) || was.settings != is.settings
}

/// Its process, and what was heard of it.
#[derive(Default)]
pub(super) struct Buddy {
    child: Option<Child>,
    /// It said that it goes.
    goes: bool,
    /// It said that it cannot go on (and why, in the log).
    told: bool,
    /// Since when it is to be home.
    called: Option<Instant>,
    /// The VRChat account it went out with, and since when nobody is signed in.
    user: Option<String>,
    nobody: Option<Instant>,
    /// When the mouse was last by what sends it out.
    near: Option<Instant>,
    /// It could not be made ready ahead: not tried again before somebody sends it out.
    vain: bool,
}

/// What became of a process.
#[derive(Debug, PartialEq)]
enum End {
    Runs,
    /// It went as it was to.
    Went,
    Fell(Fall),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Fall {
    /// It said so itself.
    Told,
    /// It ended with this.
    Ended(Option<i32>),
    /// Called, it did not come.
    Late,
}

/// `ended`: with what the process ended, once it did.
fn end(ended: Option<Option<i32>>, goes: bool, told: bool, called: Option<Duration>) -> End {
    match ended {
        Some(_) if told => End::Fell(Fall::Told),
        Some(_) if goes || called.is_some() => End::Went,
        Some(code) => End::Fell(Fall::Ended(code)),
        None if called.is_some_and(|c| c > HOME_BY) => End::Fell(Fall::Late),
        None => End::Runs,
    }
}

/// Whether the account is still there it went out with.
#[derive(Debug, PartialEq)]
enum Account {
    Same,
    /// Nobody is signed in: that may be a hiccup.
    Perhaps,
    SignedOut,
}

impl Buddy {
    /// Its process is gone.
    fn over(&mut self, vain: bool) {
        *self = Self { user: self.user.take(), near: self.near, vain, ..Self::default() };
    }

    fn account(&mut self, user: Option<&str>, on: bool, now: Instant) -> Account {
        match (user, &self.user) {
            (Some(user), _) => (self.user, self.nobody) = (Some(user.to_string()), None),
            (None, Some(_)) if on => {
                if now.saturating_duration_since(*self.nobody.get_or_insert(now)) < SIGNED_OUT {
                    return Account::Perhaps;
                }
                (self.user, self.nobody) = (None, None);
                return Account::SignedOut;
            }
            (None, _) => (self.user, self.nobody) = (None, None),
        }
        Account::Same
    }
}

impl Service {
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(super) fn keep_buddy(self: &Arc<Self>) -> std::io::Result<()> {
        let svc = self.clone();
        let rest = self.ctl.rest("buddy-keeper", |s| (wanted(s).is_some(), s.settings.home.on_desktop, s.buddy.stage, s.vrchat_login.user.as_ref().map(|u| u.id.clone())));
        std::thread::Builder::new().name("buddy-keeper".into()).spawn(move || {
            while !svc.quitting.load(Ordering::Relaxed) {
                let runs = svc.see_to_buddy();
                rest.wait(runs.then_some(LOOKS));
            }
        })?;
        Ok(())
    }

    /// Whether there is one to look after.
    fn see_to_buddy(self: &Arc<Self>) -> bool {
        let mut snap = self.ctl.view();
        let near = self.buddy.locked().near;
        // Sent out, or nobody does: it is no more ahead.
        if snap.buddy.ahead && (!may_be_ahead(&snap) || near.is_none_or(|n| n.elapsed() > WAITS_AHEAD)) {
            self.ctl.buddy_ahead(false);
            snap = self.ctl.view();
        }
        // Whatever goes wrong before somebody sent it out is nobody's to hear of.
        let unasked = snap.buddy.ahead;
        let mut b = self.buddy.locked();
        b.vain &= !snap.settings.home.on_desktop;
        // Signed out: the avatar was that account's.
        let user = snap.vrchat_login.user.as_ref().map(|u| u.id.as_str());
        match b.account(user, snap.settings.home.on_desktop, Instant::now()) {
            Account::Same => {}
            Account::Perhaps => return true,
            Account::SignedOut => {
                drop(b);
                self.ctl.patch_settings(&serde_json::json!({ "home": { "on_desktop": false } }));
                return true;
            }
        }
        let out = wanted(&snap).is_some();
        b.called = if out { None } else { b.called.or_else(|| b.child.is_some().then(Instant::now)) };
        if let Some(child) = b.child.as_mut() {
            let ended = child.try_wait().ok().flatten().map(|s| s.code());
            let (goes, told, called) = (b.goes, b.told, b.called.map(|c| c.elapsed()));
            match end(ended, goes, told, called) {
                End::Runs => return true,
                End::Went => {
                    b.over(false);
                    drop(b);
                    self.ctl.buddy_stage(BuddyStage::In);
                    // (Called out again meanwhile: at once.)
                    return out;
                }
                End::Fell(fall) => {
                    if let Some(child) = b.child.as_mut() {
                        let _ = child.kill();
                        let _ = child.wait();
                    }
                    b.over(unasked);
                    drop(b);
                    if unasked {
                        log_info!("the avatar could not be made ready for the desktop ahead"); // i18n: not shown (the log)
                        self.ctl.buddy_ahead(false);
                        self.ctl.buddy_stage(BuddyStage::In);
                    } else if !self.quitting.load(Ordering::Relaxed) {
                        match fall {
                            Fall::Told => log_info!("the avatar on the desktop is home again: its process said why"), // i18n: not shown (the log)
                            Fall::Ended(code) => log_warn!("the avatar on the desktop is home again: its process ended with {code}", code = code.unwrap_or(-1)),
                            Fall::Late => log_warn!("the avatar on the desktop is home again: its process did not come when it was called"),
                        }
                        self.ctl.buddy_fell();
                    }
                    return false;
                }
            }
        }
        if !out {
            return false;
        }
        match self.start_buddy() {
            Ok(child) => {
                b.child = Some(child);
                true
            }
            Err(e) if crate::children::quitting() => {
                log_info!("the avatar does not go out on the desktop, the app quits: {e}", e = e); // i18n: not shown (the log)
                false
            }
            Err(e) if unasked => {
                b.vain = true;
                drop(b);
                log_info!("the avatar could not be made ready for the desktop ahead: {e}", e = e); // i18n: not shown (the log)
                self.ctl.buddy_ahead(false);
                false
            }
            Err(e) => {
                drop(b);
                log_warn!("the avatar could not go out on the desktop: {e}", e = e);
                self.ctl.buddy_fell();
                false
            }
        }
    }

    fn start_buddy(&self) -> std::io::Result<Child> {
        let mut cmd = Command::new(&self.exe);
        cmd.arg("--buddy").args(self.endpoint.args()).stdin(Stdio::null());
        if let Some(root) = crate::children::sandboxed_service() {
            cmd.arg("--sandbox").arg(root);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let child = crate::children::start(&mut cmd, ROLE, crate::children::Tie::Job)?;
        crate::perf::keeper().locked().role(child.id(), ROLE);
        Ok(child)
    }

    /// Its process or Home's window says something of it.
    pub(super) fn buddy_said(&self, role: Role, word: BuddyWord) {
        let Some(ctl) = self.me.upgrade().map(|s| s.ctl.clone()) else { return };
        match (role, word) {
            (Role::Buddy, BuddyWord::Ready) => ctl.buddy_stage(BuddyStage::Ready),
            (Role::Buddy, BuddyWord::Out) => ctl.buddy_stage(BuddyStage::Out),
            (Role::Buddy, BuddyWord::Landed) => ctl.buddy_stage(BuddyStage::Landed),
            (Role::Buddy, BuddyWord::Home) => {
                self.buddy.locked().goes = true;
                ctl.buddy_stage(BuddyStage::In);
            }
            (Role::Buddy, BuddyWord::Failed) => self.buddy.locked().told = true,
            (Role::Window, BuddyWord::Door { at }) => ctl.buddy_door(at),
            (Role::Window, BuddyWord::Near) => {
                let vain = {
                    let mut b = self.buddy.locked();
                    b.near = Some(Instant::now());
                    b.vain
                };
                if !vain && may_be_ahead(&ctl.view()) {
                    ctl.buddy_ahead(true);
                }
            }
            (Role::Window, BuddyWord::Leaves { waited }) => ctl.buddy_leaves(waited),
            (Role::Window, BuddyWord::Taken) => ctl.buddy_taken(),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only one that goes unasked and without a word fell over, or one that never comes when it is called.
    #[test]
    fn what_became_of_its_process() {
        let secs = |s| Some(Duration::from_secs(s));
        assert_eq!(end(None, false, false, None), End::Runs);
        assert_eq!(end(None, false, false, secs(3)), End::Runs);
        assert_eq!(end(None, false, false, secs(60)), End::Fell(Fall::Late));
        assert_eq!(end(Some(Some(0)), true, false, None), End::Went);
        assert_eq!(end(Some(Some(1)), false, false, secs(1)), End::Went);
        assert_eq!(end(Some(Some(5)), false, false, None), End::Fell(Fall::Ended(Some(5))));
        assert_eq!(end(Some(Some(0)), true, true, None), End::Fell(Fall::Told));
    }

    /// It is told at once what it acts on, and sleeps through the rest.
    #[test]
    fn what_wakes_its_process() {
        let was = Snapshot::new(orbiters_core::settings::Settings::default());
        let news = |change: fn(&mut Snapshot)| {
            let mut is = was.clone();
            change(&mut is);
            is_news(&was, &is)
        };
        assert!(!news(|s| s.version = "9.9.9".into()));
        assert!(news(|s| s.buddy.left = true));
        assert!(news(|s| s.vrchat.running = true));
        assert!(news(|s| s.settings.home.on_desktop = true));
    }

    /// Its process gone, the account and the mouse are still known; one made ready in vain is not made ready again.
    #[test]
    fn what_is_kept_of_one_that_ended() {
        let near = Some(Instant::now());
        let mut b = Buddy { goes: true, told: true, called: near, user: Some("a".into()), near, ..Buddy::default() };
        b.over(true);
        assert_eq!((b.goes, b.told, b.called, b.user.as_deref(), b.near, b.vain), (false, false, None, Some("a"), near, true));
        b.over(false);
        assert!(!b.vain);
    }

    /// Signing out brings it home, once; a hiccup, another account, or one that never signed in here does not.
    #[test]
    fn signing_out_brings_it_home() {
        let (mut b, now) = (Buddy::default(), Instant::now());
        assert_eq!(b.account(None, true, now), Account::Same);
        assert_eq!(b.account(Some("a"), true, now), Account::Same);
        assert_eq!(b.account(None, true, now), Account::Perhaps);
        assert_eq!(b.account(Some("a"), true, now + SIGNED_OUT), Account::Same);
        assert_eq!(b.account(Some("b"), true, now + SIGNED_OUT), Account::Same);
        let gone = now + SIGNED_OUT * 2;
        assert_eq!(b.account(None, true, gone), Account::Perhaps);
        assert_eq!(b.account(None, true, gone + SIGNED_OUT), Account::SignedOut);
        assert_eq!(b.account(None, false, gone + SIGNED_OUT * 2), Account::Same);
        // At home already: nothing to call.
        assert_eq!((b.account(Some("a"), false, gone), b.account(None, false, gone)), (Account::Same, Account::Same));
    }
}
