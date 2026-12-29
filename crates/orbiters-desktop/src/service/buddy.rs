//! Keeps the process of the avatar out on the desktop (`crate::buddy`): started while the switch under the avatar on Home is on, so
//! that N4N0 starting again brings it out again. One that ends without a word fell over: the switch goes off, Home shows the avatar
//! again and says so, and the log has why.

use super::Service;
use crate::controller::buddy::{wanted, ROLE};
use crate::ipc::Role;
use crate::state::{BuddyStage, BuddyWord};
use orbiters_core::app_log::Word;
use orbiters_core::locks::*;
use orbiters_core::{log_info, log_warn};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// It is told what is new this often at most: nothing it does hangs on the state's every step.
pub(super) const PACE: Duration = Duration::from_millis(250);
/// The keeper looks after the process this often while there is one.
const LOOKS: Duration = Duration::from_secs(1);
/// Called home, it is there by then.
const HOME_BY: Duration = Duration::from_secs(12);
/// Signed out this long, it was no hiccup.
const SIGNED_OUT: Duration = Duration::from_secs(3);

/// Its process, and what was heard of it.
#[derive(Default)]
pub(super) struct Buddy {
    child: Option<Child>,
    /// It said that it goes.
    goes: bool,
    /// Why it cannot go on, in its own words.
    why: Option<String>,
    /// Since when it is to be home.
    called: Option<Instant>,
    /// The VRChat account it went out with, and since when nobody is signed in.
    user: Option<String>,
    nobody: Option<Instant>,
}

/// What became of a process.
#[derive(Debug, PartialEq)]
enum End {
    Runs,
    /// It went as it was to.
    Went,
    Fell(String),
}

/// `ended`: with what the process ended, once it did.
fn end(ended: Option<Option<i32>>, goes: bool, why: Option<String>, called: Option<Duration>) -> End {
    match (ended, why) {
        (Some(_), Some(why)) => End::Fell(why),
        (Some(_), None) if goes || called.is_some() => End::Went,
        (Some(code), None) => End::Fell(code.map_or("it was ended".into(), |c| format!("it ended with {c:#x}"))), // i18n: not shown (the log)
        (None, _) if called.is_some_and(|c| c > HOME_BY) => End::Fell("it did not come home".into()), // i18n: not shown (the log)
        (None, _) => End::Runs,
    }
}

impl Service {
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(super) fn keep_buddy(self: &Arc<Self>) -> std::io::Result<()> {
        let svc = self.clone();
        let rest = self.ctl.rest("buddy-keeper", |s| (wanted(s).is_some(), s.buddy.stage, s.vrchat_login.user.as_ref().map(|u| u.id.clone())));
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
        let snap = self.ctl.view();
        let mut b = self.buddy.locked();
        // Signed out: the avatar was that account's.
        let user = snap.vrchat_login.user.as_ref().map(|u| u.id.clone());
        match (&user, &b.user) {
            (Some(_), _) => (b.user, b.nobody) = (user, None),
            (None, Some(_)) if snap.settings.home.on_desktop => {
                if b.nobody.get_or_insert_with(Instant::now).elapsed() < SIGNED_OUT {
                    return true;
                }
                (b.user, b.nobody) = (None, None);
                drop(b);
                self.ctl.patch_settings(&serde_json::json!({ "home": { "on_desktop": false } }));
                return true;
            }
            (None, _) => (b.user, b.nobody) = (None, None),
        }
        let out = wanted(&snap).is_some();
        b.called = if out { None } else { b.called.or_else(|| b.child.is_some().then(Instant::now)) };
        if let Some(child) = b.child.as_mut() {
            let ended = child.try_wait().ok().flatten().map(|s| s.code());
            let (goes, why, called) = (b.goes, b.why.clone(), b.called.map(|c| c.elapsed()));
            match end(ended, goes, why, called) {
                End::Runs => return true,
                End::Went => {
                    *b = Buddy { user: b.user.take(), ..Buddy::default() };
                    drop(b);
                    self.ctl.buddy_stage(BuddyStage::In);
                    // (Called out again meanwhile: at once.)
                    return out;
                }
                End::Fell(why) => {
                    if let Some(child) = b.child.as_mut() {
                        let _ = child.kill();
                        let _ = child.wait();
                    }
                    *b = Buddy { user: b.user.take(), ..Buddy::default() };
                    drop(b);
                    if !self.quitting.load(Ordering::Relaxed) {
                        log_warn!("the avatar on the desktop came home by itself: {why}", why = why);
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
            (Role::Buddy, BuddyWord::Home) => {
                self.buddy.locked().goes = true;
                ctl.buddy_stage(BuddyStage::In);
            }
            (Role::Buddy, BuddyWord::Failed { why }) => self.buddy.locked().why = Some(why),
            (Role::Window, BuddyWord::Door { at }) => ctl.buddy_door(at),
            (Role::Window, BuddyWord::Leaves) => ctl.buddy_leaves(),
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
        assert_eq!(end(None, false, None, None), End::Runs);
        assert_eq!(end(None, false, None, secs(3)), End::Runs);
        assert!(matches!(end(None, false, None, secs(60)), End::Fell(_)));
        assert_eq!(end(Some(Some(0)), true, None, None), End::Went);
        assert_eq!(end(Some(Some(1)), false, None, secs(1)), End::Went);
        assert!(matches!(end(Some(Some(0)), false, None, None), End::Fell(_)));
        assert_eq!(end(Some(Some(0)), true, Some("no card".into()), None), End::Fell("no card".into()));
    }
}
