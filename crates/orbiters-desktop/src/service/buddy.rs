//! Keeps the process of the avatar out on the desktop (`crate::buddy`): started while the switch under the avatar on Home is on, so
//! that N4N0 starting again brings it out again. One that ends without a word fell over: the switch goes off, Home shows the avatar
//! again and says so, and the log has why.

use super::Service;
use crate::controller::buddy::{is_due, may_be_ahead, rests, wanted, ROLE};
use crate::ipc::Role;
use crate::state::{BuddyHeld, BuddyStage, BuddyWord, Snapshot};
use orbiters_core::app_log::Word;
use orbiters_core::games::{self, Library, Runs};
use orbiters_core::locks::*;
use orbiters_core::{log_info, log_warn};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// What it does not act on ([`is_news`]) goes along with a state this long after the last one it was told.
pub(super) const AT_LEAST: Duration = Duration::from_secs(5);
/// The keeper looks after the process this often while there is one.
const LOOKS: Duration = Duration::from_secs(1);
/// Called home, it is there by then.
const HOME_BY: Duration = Duration::from_secs(12);
/// Home, it has put back what it moved and ended by then ([`orbiters_buddy::windows::places::Places::ends`] takes three seconds at most).
const ENDS_BY: Duration = Duration::from_secs(6);
/// Windows has written of a process that fell over by then.
#[cfg(windows)]
const WRITTEN_BY: Duration = Duration::from_secs(15);
/// Sent out, everything of it is ready by then, or it never will be: a process that hangs is not waited for for ever. And after so long
/// the log has that it takes its time.
const OUT_BY: Duration = Duration::from_secs(45);
const TAKES_LONG: Duration = Duration::from_secs(5);
/// Made ready ahead, it waits so long after the mouse was last by what sends it out.
const WAITS_AHEAD: Duration = Duration::from_secs(15);
/// The names of the programs that run are looked through this often while it is out, for a game among them.
const LOOKS_FOR_GAMES: Duration = Duration::from_secs(2);
/// Something of the person's waits to be put back until no game runs: looked at again after so long.
#[cfg(windows)]
const OWES: Duration = Duration::from_secs(20);
/// Signed out this long, it was no hiccup.
const SIGNED_OUT: Duration = Duration::from_secs(3);

/// Whether its process does anything about what changed from `was` to `is`: it is not woken by anything else.
pub(super) fn is_news(was: &Snapshot, is: &Snapshot) -> bool {
    was.buddy != is.buddy || rests(was) != rests(is) || wanted(was) != wanted(is) || was.settings != is.settings
}

/// Whether a game runs, as far as the avatar out on the desktop has to know ([`BuddyStatus::game`](crate::state::BuddyStatus)). It is to
/// know before the game's anti-cheat looks round, so nothing of a game itself is asked: the names of the programs are all there is.
#[derive(Default)]
struct Games {
    looked: Option<Instant>,
    runs: Runs,
    /// The person's own games, read on a thread; none yet.
    library: Arc<Mutex<Option<Arc<Library>>>>,
    reading: Arc<AtomicBool>,
    said: bool,
}

impl Games {
    /// `running`: the programs that run. Until the person's own games are known, any of them may be one.
    fn runs(&mut self, running: &[&str], library: Option<&Library>, also: bool, now: Instant) -> bool {
        let seen = library.and_then(|l| games::first(running.iter().copied(), l));
        let is = self.runs.now(also || seen.is_some(), now) || library.is_none();
        if self.said != is && library.is_some() {
            self.said = is;
            match seen {
                // (Which of a person's own games it is stays out of the log.)
                Some(name) if games::is_game(&games::stem(name)) => log_info!("a game runs ({name}): the avatar on the desktop stays on the taskbar", name = name), // i18n: not shown (the log)
                _ if is => log_info!("a game runs: the avatar on the desktop stays on the taskbar"), // i18n: not shown (the log)
                _ => log_info!("no game runs any more: the avatar on the desktop goes where it likes"), // i18n: not shown (the log)
            }
        }
        is
    }

    /// Reads the person's own games where there may be news of them.
    fn read(&self) {
        let known = self.library.locked().clone();
        if known.as_ref().is_some_and(|l| !l.is_due()) || self.reading.swap(true, Ordering::AcqRel) {
            return;
        }
        let (to, reading) = (self.library.clone(), self.reading.clone());
        let begun = std::thread::Builder::new().name("buddy-games".into()).spawn(move || {
            let mut library = known.as_deref().cloned().unwrap_or_default();
            let steam = orbiters_core::vrchat_start::steam_exe().and_then(|exe| Some(orbiters_core::tool_origin::steam_libraries(exe.parent()?)));
            let epic = std::env::var_os("ProgramData").map(|d| std::path::PathBuf::from(d).join("Epic/EpicGamesLauncher/Data/Manifests")); // i18n: not shown (a folder)
            let others = games::from_other_shops(&orbiters_core::tool_origin::installed_programs(), &fixed_drives());
            library.read(&steam.unwrap_or_default(), epic.as_deref(), others);
            *to.locked() = Some(Arc::new(library));
            reading.store(false, Ordering::Release);
        });
        if begun.is_err() {
            self.library.locked().get_or_insert_default();
            self.reading.store(false, Ordering::Release);
        }
    }
}

/// The drives built into this computer: those of others may be asleep, or far away.
fn fixed_drives() -> Vec<std::path::PathBuf> {
    #[cfg(windows)]
    {
        use windows::Win32::Storage::FileSystem::GetDriveTypeW;
        const FIXED: u32 = 3;
        // SAFETY: a plain query about a drive's letter.
        let fixed = |root: &String| unsafe { GetDriveTypeW(&windows::core::HSTRING::from(root.as_str())) } == FIXED;
        ('C'..='Z').map(|c| format!("{c}:\\")).filter(fixed).map(Into::into).collect()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// A game has the whole screen to itself, by Windows' own word.
fn fills_the_screen() -> bool {
    #[cfg(windows)]
    {
        use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_RUNNING_D3D_FULL_SCREEN};
        // SAFETY: a plain query.
        unsafe { SHQueryUserNotificationState() }.is_ok_and(|s| s == QUNS_RUNNING_D3D_FULL_SCREEN)
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Its process, and what was heard of it.
#[derive(Default)]
pub(super) struct Buddy {
    child: Option<Child>,
    /// Since when it is home, by its own word.
    goes: Option<Instant>,
    /// It said that it cannot go on (and why, in the log).
    told: bool,
    /// Since when it is to be home.
    called: Option<Instant>,
    /// Since when it is to get ready to go out, with nothing to wait for; and that it takes long was said.
    due: Option<Instant>,
    long: bool,
    /// The VRChat account it went out with, and since when nobody is signed in.
    user: Option<String>,
    nobody: Option<Instant>,
    /// When the mouse was last by what sends it out.
    near: Option<Instant>,
    /// It could not be made ready ahead: not tried again before somebody sends it out.
    vain: bool,
    games: Games,
    /// It was looked whether a process before this one left something of the person's out of its place.
    #[cfg(windows)]
    tidied: bool,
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
    /// Sent out, it did not get ready for it.
    Stuck,
}

/// `ended`: with what the process ended, once it did; `goes`: for how long it is home, by its own word.
/// `due`: for how long it is to get ready with nothing to wait for.
fn end(ended: Option<Option<i32>>, goes: Option<Duration>, told: bool, called: Option<Duration>, due: Option<Duration>) -> End {
    match ended {
        Some(_) if told => End::Fell(Fall::Told),
        Some(_) if goes.is_some() || called.is_some() => End::Went,
        Some(code) => End::Fell(Fall::Ended(code)),
        // (However long its way was: once it is there it has its time to end.)
        None if goes.map_or(called.is_some_and(|c| c > HOME_BY), |g| g > ENDS_BY) => End::Fell(Fall::Late),
        None if due.is_some_and(|d| d > OUT_BY) => End::Fell(Fall::Stuck),
        None => End::Runs,
    }
}

/// How far one got that was called home and did not come, for the log and the reports.
fn how_far(goes: bool, stage: BuddyStage) -> &'static str {
    match stage {
        _ if goes => "it was home and did not end", // i18n: not shown (the log)
        BuddyStage::In => "it was not ready yet", // i18n: not shown (the log)
        BuddyStage::Ready => "it had not come out", // i18n: not shown (the log)
        BuddyStage::Out => "it was out", // i18n: not shown (the log)
        BuddyStage::Landed => "it stood in its place", // i18n: not shown (the log)
    }
}
/// What went on beside it then.
fn beside(s: &Snapshot) -> &'static str {
    match s.buddy.held {
        Some(BuddyHeld::Full) => "something filled the display", // i18n: not shown (the log)
        Some(BuddyHeld::Dark) => "the display was locked or off", // i18n: not shown (the log)
        None if rests(s) => "it rested", // i18n: not shown (the log)
        None if s.buddy.game => "a game ran", // i18n: not shown (the log)
        None => "nothing kept it", // i18n: not shown (the log)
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
        *self = Self { user: self.user.take(), near: self.near, vain, games: std::mem::take(&mut self.games), ..Self::default() };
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
        let rest = self.ctl.rest("buddy-keeper", |s| (wanted(s).is_some(), s.settings.home.on_desktop, s.buddy.stage, s.vrchat.running, s.vrchat_login.user.as_ref().map(|u| u.id.clone())));
        std::thread::Builder::new().name("buddy-keeper".into()).spawn(move || {
            while !svc.quitting.load(Ordering::Relaxed) {
                let runs = svc.see_to_buddy();
                #[cfg(windows)]
                let owes = svc.tidies();
                #[cfg(not(windows))]
                let owes = None;
                rest.wait(if runs { Some(LOOKS) } else { owes });
            }
        })?;
        Ok(())
    }

    /// Whether a game runs is known before its process is there, and looked at again for as long as it is.
    fn see_to_games(self: &Arc<Self>) {
        let snap = self.ctl.view();
        let mut b = self.buddy.locked();
        if wanted(&snap).is_none() && b.child.is_none() {
            return;
        }
        let g = &mut b.games;
        g.read();
        if g.looked.is_some_and(|l| l.elapsed() < LOOKS_FOR_GAMES) && !(snap.vrchat.running && !snap.buddy.game) {
            return;
        }
        g.looked = Some(Instant::now());
        let programs = crate::perf::scan_cached(LOOKS_FOR_GAMES);
        let names: Vec<&str> = programs.iter().map(|p| p.name.as_str()).collect();
        let library = g.library.locked().clone();
        let game = g.runs(&names, library.as_deref(), snap.vrchat.running || fills_the_screen(), Instant::now());
        drop(b);
        self.ctl.buddy_game(game);
    }

    /// Whether there is one to look after.
    fn see_to_buddy(self: &Arc<Self>) -> bool {
        self.see_to_games();
        self.ctl.buddy_heavy(self.ctl.heavy_load() && !crate::children::is_trial());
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
                log_info!("the avatar does not stay out on the desktop: nobody is signed in to VRChat"); // i18n: not shown (the log)
                self.ctl.patch_settings(&serde_json::json!({ "home": { "on_desktop": false } }));
                return true;
            }
        }
        let out = wanted(&snap).is_some();
        b.called = if out { None } else { b.called.or_else(|| b.child.is_some().then(Instant::now)) };
        b.due = if is_due(&snap) { b.due.or(Some(Instant::now())) } else { None };
        b.long &= b.due.is_some();
        if b.due.is_some_and(|d| d.elapsed() > TAKES_LONG) && !std::mem::replace(&mut b.long, true) {
            log_info!("the avatar has yet to get ready for the desktop"); // i18n: not shown (the log)
        }
        if let Some(child) = b.child.as_mut() {
            // (Not when it is gone: a graphics driver may hold what is left of it for long, 60606.)
            let ended = crate::children::ended(child);
            let (goes, told, called, due) = (b.goes.map(|g| g.elapsed()), b.told, b.called.map(|c| c.elapsed()), b.due.map(|d| d.elapsed()));
            match end(ended, goes, told, called, due) {
                End::Runs => return true,
                End::Went => {
                    b.over(false);
                    drop(b);
                    self.ctl.buddy_stage(BuddyStage::In);
                    // (Called out again meanwhile: at once.)
                    return out;
                }
                End::Fell(fall) => {
                    // (What a report of it has to say: 60468 left open whether it was on its way, or the computer had slept.)
                    let late = (b.goes.is_some(), b.called.map_or(0, |c| c.elapsed().as_secs()));
                    let pid = b.child.as_ref().map_or(0, Child::id);
                    b.over(unasked);
                    drop(b);
                    // (By the handle kept of it, and not waited for until it is gone.)
                    if ended.is_none() {
                        crate::children::end(pid);
                    }
                    if unasked {
                        log_info!("the avatar could not be made ready for the desktop ahead"); // i18n: not shown (the log)
                        self.ctl.buddy_ahead(false);
                        self.ctl.buddy_stage(BuddyStage::In);
                    } else if !self.quitting.load(Ordering::Relaxed) {
                        match fall {
                            Fall::Told => log_info!("the avatar on the desktop is home again: its process said why"), // i18n: not shown (the log)
                            Fall::Ended(code) => self.says_what_ended_it(code.unwrap_or(-1), pid),
                            Fall::Late => log_warn!("the avatar on the desktop is home again: its process did not come when it was called ({at}, {beside}, {s} s)", at = Word(how_far(late.0, snap.buddy.stage)), beside = Word(beside(&snap)), s = late.1),
                            Fall::Stuck => log_warn!("the avatar did not go out on the desktop: its process was not ready after {s} s", s = OUT_BY.as_secs()),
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
                if !unasked {
                    log_info!("the avatar's process for the desktop is started"); // i18n: not shown (the log)
                }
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

    /// Its process ended by itself with `code`. Of a fault Windows has more to say, a moment later: the line waits for that, on a thread of its own.
    fn says_what_ended_it(&self, code: i32, pid: u32) {
        #[cfg(windows)]
        if orbiters_core::diagnostics::Recorded::is_of(code) {
            let exe = self.exe.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let waits = std::thread::Builder::new().name("buddy-ended".into()).spawn(move || {
                let windows = orbiters_core::diagnostics::Recorded::of(&exe, pid, WRITTEN_BY);
                log_warn!("the avatar on the desktop is home again: its process ended with {code}{windows}", code = code, windows = windows); // i18n: not shown (the log)
            });
            if waits.is_ok() {
                return;
            }
        }
        #[cfg(not(windows))]
        let _ = pid;
        log_warn!("the avatar on the desktop is home again: its process ended with {code}", code = code);
    }

    /// Its process fell over, or the computer did, with a window or an icon out of its place: back with it, once nobody else sees to
    /// that. (One that is sent out does it by itself.) How long that has to wait yet.
    #[cfg(windows)]
    fn tidies(&self) -> Option<Duration> {
        let snap = self.ctl.view();
        {
            let mut b = self.buddy.locked();
            if b.tidied || b.child.is_some() || wanted(&snap).is_some() || self.quitting.load(Ordering::Relaxed) {
                return None;
            }
            let means = crate::buddy::means();
            if !means.file.as_deref().is_some_and(orbiters_buddy::windows::places::left) {
                b.tidied = true;
                return None;
            }
            // (Never beside a game: its anti-cheat is not to see anything of ours at others' windows. The keeper comes by again.)
            if snap.vrchat.running || snap.steamvr.running || !self.no_game_runs(&mut b.games) {
                // (What games there are is still being read, as N4N0 starts: that takes no such time.)
                return Some(if b.games.library.locked().is_none() { LOOKS } else { OWES });
            }
            b.tidied = true;
        }
        let begun = std::thread::Builder::new().name("buddy-tidies".into()).spawn(|| {
            let (all, left) = orbiters_buddy::windows::places::put_back(crate::buddy::means());
            log_info!("{n} windows and icons the avatar had moved were seen to; {left} are kept in mind for the next time", n = all, left = left); // i18n: not shown (the log)
        });
        if let Err(e) = begun {
            log_warn!("what the avatar had moved could not be put back: {e}", e = e);
        }
        None
    }

    /// Asked once, for something that may as well wait.
    #[cfg(windows)]
    fn no_game_runs(&self, g: &mut Games) -> bool {
        g.read();
        let Some(library) = g.library.locked().clone() else { return false };
        let programs = crate::perf::scan_cached(LOOKS_FOR_GAMES);
        games::first(programs.iter().map(|p| p.name.as_str()), &library).is_none() && !fills_the_screen()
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
                self.buddy.locked().goes = Some(Instant::now());
                ctl.buddy_stage(BuddyStage::In);
            }
            (Role::Buddy, BuddyWord::Held { by }) => ctl.buddy_held(by),
            (Role::Buddy, BuddyWord::Slow { on }) => ctl.buddy_slow(on),
            (Role::Buddy, BuddyWord::Failed) => self.buddy.locked().told = true,
            (Role::Window, BuddyWord::Door { at }) => ctl.buddy_door(at),
            (Role::Window, BuddyWord::Near) => {
                // (Nobody follows it while there is none.)
                ctl.buddy_heavy(ctl.heavy_load());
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
        assert_eq!(end(None, None, false, None, None), End::Runs);
        assert_eq!(end(None, None, false, secs(3), None), End::Runs);
        assert_eq!(end(None, None, false, secs(60), None), End::Fell(Fall::Late));
        // There after a long way: what it does then has its own time.
        assert_eq!(end(None, secs(1), false, secs(13), None), End::Runs);
        assert_eq!(end(None, secs(7), false, secs(13), None), End::Fell(Fall::Late));
        // One that hangs, or never gets there: not for ever.
        assert_eq!(end(None, None, false, None, secs(30)), End::Runs);
        assert_eq!(end(None, None, false, None, secs(60)), End::Fell(Fall::Stuck));
        assert_eq!(end(Some(Some(0)), secs(0), false, None, None), End::Went);
        assert_eq!(end(Some(Some(1)), None, false, secs(1), None), End::Went);
        assert_eq!(end(Some(Some(5)), None, false, None, None), End::Fell(Fall::Ended(Some(5))));
        assert_eq!(end(Some(Some(0)), secs(0), true, None, None), End::Fell(Fall::Told));
    }

    /// 60606: home it was, and ended; its graphics driver had yet to let go of it after 12 s, and it was taken for one that did not come.
    #[cfg(windows)]
    #[test]
    fn one_that_ended_has_gone_home_though_windows_still_holds_it() {
        let secs = |s| Some(Duration::from_secs(s));
        let mut held = crate::children::tests::HeldAtItsEnd::new(0, |cmd| cmd.spawn().unwrap());
        assert!(matches!(held.child.try_wait(), Ok(None)), "it is not gone");
        assert_eq!(end(crate::children::ended(&mut held.child), secs(11), false, secs(13), None), End::Went);
    }

    /// A report of one that did not come says how far it was, and what went on.
    #[test]
    fn what_is_said_of_one_that_did_not_come() {
        let mut s = Snapshot::new(orbiters_core::settings::Settings::default());
        assert_eq!((how_far(true, BuddyStage::In), how_far(false, BuddyStage::Out), beside(&s)), ("it was home and did not end", "it was out", "nothing kept it"));
        s.buddy.game = true;
        assert_eq!(beside(&s), "a game ran");
        s.buddy.held = Some(BuddyHeld::Dark);
        assert_eq!(beside(&s), "the display was locked or off");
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
        assert!(news(|s| s.steamvr.running = true));
        assert!(news(|s| s.buddy.game = true));
        assert!(news(|s| s.buddy.heavy = true));
        assert!(news(|s| s.settings.home.on_desktop = true));
    }

    /// Beside a game from the moment one is seen until ten seconds after the last; a launcher in the tray is none. And in doubt it is one:
    /// before the person's own games are known, and where Windows says so.
    #[test]
    fn a_game_comes_and_goes() {
        let (mut g, t, none) = (Games::default(), Instant::now(), Library::default());
        let at = |s: u64| t + Duration::from_secs(s);
        let tray = ["explorer.exe", "steam.exe", "RiotClientServices.exe", "EpicGamesLauncher.exe", "vgtray.exe"];
        let with = |more: &'static str| tray.into_iter().chain([more]).collect::<Vec<_>>();
        assert!(g.runs(&tray, None, false, at(0)));
        assert!(!g.runs(&tray, Some(&none), false, at(2)), "and no ten seconds for that");
        for (k, game) in ["VRChat.exe", "VALORANT-Win64-Shipping.exe", "start_protected_game.exe"].into_iter().enumerate() {
            let from = 100 * (k as u64 + 1);
            assert!(g.runs(&with(game), Some(&none), false, at(from)));
            assert!(g.runs(&tray, Some(&none), false, at(from + 9)));
            assert!(!g.runs(&tray, Some(&none), false, at(from + 10)));
        }
        assert!(g.runs(&tray, Some(&none), true, at(500)));
        assert!(!g.runs(&tray, Some(&none), false, at(520)));
    }

    /// Its process gone, the account and the mouse are still known; one made ready in vain is not made ready again.
    #[test]
    fn what_is_kept_of_one_that_ended() {
        let near = Some(Instant::now());
        let mut b = Buddy { goes: near, told: true, called: near, user: Some("a".into()), near, ..Buddy::default() };
        b.over(true);
        assert_eq!((b.goes, b.told, b.called, b.user.as_deref(), b.near, b.vain), (None, false, None, Some("a"), near, true));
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
