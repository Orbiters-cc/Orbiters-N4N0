//! Home's starts and Easy Anti-Cheat (batch 1260: the app went on "starting" while Easy Anti-Cheat's error was on the screen):
//! each start is followed until VRChat is there or its launcher says it failed. One stopped by the last VRChat's driver, still
//! being unloaded, waits for it and is made once more by itself; before a start, a driver a VRChat just left is waited for the
//! same way, instead of running into the error. The rest is said, with what to do. What is seen is judged by
//! [`orbiters_core::anticheat`]; nothing of Easy Anti-Cheat is stopped or changed here.
use super::*;
use orbiters_core::anticheat::{self, Failure, Following, Kind, Look, Said};
use orbiters_core::launcher::StartHeld;
use orbiters_core::vrchat_api::through::carry;

#[cfg(not(test))]
const EACH: Duration = Duration::from_secs(1);
#[cfg(test)]
const EACH: Duration = Duration::from_millis(5);
/// How long a start is followed (Steam may update the game first), and the longest the driver is waited for.
const FOLLOW_FOR: Duration = Duration::from_secs(180);
const WAIT_FOR: Duration = Duration::from_secs(150);

/// What is kept between the looks.
#[derive(Default)]
pub(in crate::controller) struct Guard {
    /// When the last VRChat that ran here was seen gone.
    pub(super) ended: Option<Instant>,
    /// The start that waits or failed, as it was asked for, and whether it was already made again by itself.
    held: Option<(Errand, bool)>,
    /// Each start, wait and "Cancel" has its own: a thread of an older one does nothing more.
    turn: u64,
    /// The next start was waited for already; it is the second try.
    passed: bool,
    again: bool,
    /// The VRChats (their process numbers) "Quit everything" asked to close since the last start.
    pub(in crate::controller) closed: Vec<u32>,
}

#[cfg(test)]
impl Guard {
    /// A VRChat was seen gone just now.
    pub(in crate::controller) fn ended_now(&mut self) {
        self.ended = Some(Instant::now());
    }
}

/// Why VRChat did not start, in a line.
pub fn title(held: &StartHeld) -> String {
    match held.why.as_ref().map(|f| f.kind) {
        None => tr("Easy Anti-Cheat is still closing the last VRChat"),
        Some(Kind::Unloading) => tr("VRChat did not start: Easy Anti-Cheat was still closing the last one"),
        Some(Kind::Restart) => tr("VRChat did not start: Windows still holds Easy Anti-Cheat's old driver"),
        Some(Kind::AnotherGame) => tr("VRChat did not start: another game is using Easy Anti-Cheat"),
        Some(Kind::Connection) => tr("VRChat did not start: Easy Anti-Cheat could not reach its servers"),
        Some(Kind::Repair) => tr("VRChat did not start: Easy Anti-Cheat needs a repair"),
        Some(Kind::Refused) => tr("Easy Anti-Cheat stopped VRChat from starting"),
        Some(Kind::Closed | Kind::Cancelled) => tr("VRChat closed before it opened"),
    }
    .to_string()
}

/// What happens now or what to do, `now` in Unix seconds.
pub fn line(held: &StartHeld, now: i64) -> String {
    if let Some(at) = held.starts_at {
        let seconds = at - now;
        return match (seconds > 0, held.why.is_some()) {
            (true, true) => tr!("It starts again by itself in about {seconds} s. You can close the Launch Error window.", seconds = seconds),
            (true, false) => tr!("VRChat starts by itself in about {seconds} s.", seconds = seconds),
            (false, _) => tr("VRChat starts by itself any moment now.").to_string(),
        };
    }
    let Some(why) = &held.why else { return String::new() };
    match why.kind {
        Kind::Unloading => tr("Wait a minute, then try again.").to_string(),
        Kind::Restart => tr("Restart the computer, then play. Nothing else clears it.").to_string(),
        Kind::AnotherGame => tr("Quit that game, then try again.").to_string(),
        Kind::Connection => tr("Check your internet connection, VPN or firewall, then try again.").to_string(),
        Kind::Repair => tr("Repair opens Easy Anti-Cheat's own installer. Windows asks for your permission first.").to_string(),
        Kind::Refused => said(why).unwrap_or_else(|| tr("Its window says why.").to_string()),
        Kind::Closed | Kind::Cancelled => tr("Try again. If it happens again, repair Easy Anti-Cheat.").to_string(),
    }
}

/// Easy Anti-Cheat's own words and code.
pub fn said(why: &Failure) -> Option<String> {
    match (why.words.is_empty(), why.code) {
        (false, Some(code)) => Some(format!("{} ({code})", why.words)),
        (false, None) => Some(why.words.clone()),
        (true, Some(code)) => Some(tr!("Error {code}", code = code)),
        (true, None) => None,
    }
}

impl Controller {
    /// A start about to be made for `errand`: whether it waits first for the driver the last VRChat left, and what is said then.
    pub(super) fn anticheat_first(self: &Shared, machine: &Arc<dyn Machine>, errand: &Errand) -> Option<Notice> {
        if std::mem::take(&mut self.launcher.locked().eac.passed) || errand.running_only || !self.view().launcher.possible.play || !machine.running().is_empty() {
            return None;
        }
        let look = machine.anticheat()?;
        // Quit a moment ago, before the look that would have said so.
        let just_now = matches!(self.view().launcher.game, Game::Running(_));
        let ended = {
            let mut rt = self.launcher.locked();
            if just_now {
                rt.eac.ended.get_or_insert_with(Instant::now);
            }
            rt.eac.ended.map(|at| at.elapsed())
        };
        if !anticheat::waits(ended, look.vrchats.len(), look.driver) {
            return None;
        }
        Some(Notice::Error(self.anticheat_wait(machine, errand.clone(), None, false)))
    }

    /// Waits for the driver to be unloaded, then makes the start. What is said meanwhile.
    fn anticheat_wait(self: &Shared, machine: &Arc<dyn Machine>, errand: Errand, why: Option<Failure>, again: bool) -> String {
        let (turn, ended) = {
            let mut rt = self.launcher.locked();
            rt.eac.turn += 1;
            rt.eac.held = Some((errand, again));
            (rt.eac.turn, rt.eac.ended.map(|at| at.elapsed()))
        };
        // A start that failed already waited ten to twenty seconds for it.
        let likely = anticheat::likely_in(ended.or(why.is_some().then_some(Duration::from_secs(20))));
        let held = StartHeld { why, starts_at: Some(orbiters_core::visited::now() as i64 + likely.as_secs() as i64) };
        let words = title(&held);
        self.publish_machine(|m| m.start_held = Some(held));
        let (ctl, machine) = (self.clone(), machine.clone());
        std::thread::Builder::new()
            .name("launcher-anticheat-wait".into())
            .spawn(move || {
                let since = Instant::now();
                loop {
                    std::thread::sleep(EACH);
                    if ctl.quitting.load(Ordering::Relaxed) || ctl.launcher.locked().eac.turn != turn {
                        return;
                    }
                    let look = machine.anticheat().unwrap_or_default();
                    if !look.vrchats.is_empty() {
                        // Started some other way meanwhile: this one is not made on top of it.
                        ctl.anticheat_forget();
                        return;
                    }
                    if look.driver != anticheat::Driver::Loaded || since.elapsed() > WAIT_FOR {
                        break;
                    }
                }
                let errand = {
                    let mut rt = ctl.launcher.locked();
                    if rt.eac.turn != turn {
                        return;
                    }
                    let Some((errand, again)) = rt.eac.held.take() else { return };
                    (rt.eac.passed, rt.eac.again) = (true, again);
                    errand
                };
                ctl.publish_machine(|m| m.start_held = None);
                let notice = ctl.launcher_run(errand);
                // (A start refused before it took them.)
                let mut rt = ctl.launcher.locked();
                (rt.eac.passed, rt.eac.again) = (false, false);
                drop(rt);
                ctl.launcher_say(notice);
            })
            .or_log("a thread could not be started");
        words
    }

    /// Follows the start just made for `errand` (asked at `asked`, Unix seconds, with the VRChats `before`) until VRChat is there
    /// or Easy Anti-Cheat says it is not coming.
    pub(super) fn anticheat_follow(self: &Shared, machine: &Arc<dyn Machine>, errand: Errand, asked: i64, before: Vec<u32>) {
        if machine.anticheat().is_none() {
            return;
        }
        let (turn, claim, again) = {
            let mut rt = self.launcher.locked();
            rt.eac.turn += 1;
            (rt.eac.held, rt.eac.closed) = (None, vec![]);
            (rt.eac.turn, rt.claims_made, std::mem::take(&mut rt.eac.again))
        };
        self.publish_machine(|m| m.start_held = None);
        let (ctl, machine) = (self.clone(), machine.clone());
        std::thread::Builder::new()
            .name("launcher-anticheat".into())
            .spawn(move || {
                let (since, mut last) = (Instant::now(), Instant::now());
                let mut following = Following::new(asked, before.clone());
                while since.elapsed() < FOLLOW_FOR {
                    std::thread::sleep(EACH);
                    if ctl.quitting.load(Ordering::Relaxed) || ctl.launcher.locked().eac.turn != turn {
                        return;
                    }
                    let Some(look) = machine.anticheat() else { return };
                    let gap = std::mem::replace(&mut last, Instant::now()).elapsed();
                    match following.look(&look, gap) {
                        Said::Wait => {}
                        Said::Up => return,
                        Said::Failed(why) => return ctl.anticheat_failed(&machine, errand, &before, (why, following.saw()), claim, again),
                    }
                }
            })
            .or_log("a thread could not be started");
    }

    /// The start did not happen: it is over (Play is free at once), said, and made once more where waiting is all it needs.
    pub(in crate::controller) fn anticheat_failed(self: &Shared, machine: &Arc<dyn Machine>, errand: Errand, before: &[u32], (mut why, saw): (Failure, anticheat::Saw), claim: u64, again: bool) {
        // The VRChat it brought (none of those `before` it) was closed by "Quit everything": no failure to tell the person (60339). What Easy
        // Anti-Cheat itself says stopped it stays said.
        if why.kind == Kind::Closed && self.launcher.locked().eac.closed.iter().any(|pid| !before.contains(pid)) {
            why.kind = Kind::Cancelled;
        }
        if why.kind == Kind::Cancelled {
            orbiters_core::log_info!("VRChat did not start: cancelled by the person"); // i18n: not shown (the log)
        } else if why.kind == Kind::Closed {
            orbiters_core::log_warn!("VRChat did not start: {kind} ({saw})", kind = orbiters_core::app_log::Word(why.kind.word()), saw = saw); // i18n: not shown (the log)
        } else {
            orbiters_core::log_warn!("VRChat did not start: {kind} {code} {words}", kind = orbiters_core::app_log::Word(why.kind.word()), code = why.code.unwrap_or(0), words = orbiters_core::app_log::Word(orbiters_core::anticheat::known_words(&why.words))); // i18n: not shown (the log)
        }
        *self.launcher_started.locked() = None;
        self.launcher_unclaim(claim);
        {
            // Its place goes with it: kept in the start itself, for the next try.
            let mut rt = self.launcher.locked();
            rt.arriving = None;
            rt.pending = None;
        }
        self.joining_goes(None);
        self.launcher_game(machine.as_ref());
        if why.kind == Kind::Cancelled {
            self.launcher_start_fails("");
            return;
        }
        let words = if why.kind == Kind::Unloading && !again {
            self.anticheat_wait(machine, errand, Some(why), true)
        } else {
            let held = StartHeld { why: Some(why), starts_at: None };
            let words = title(&held);
            self.launcher.locked().eac.held = Some((errand, false));
            self.publish_machine(|m| m.start_held = Some(held));
            words
        };
        self.launcher_start_fails(&words);
        self.launcher_say(Notice::Error(words));
    }

    /// "Try again": the start that failed, as it was asked for (Easy Anti-Cheat's, or the last one asked for here).
    pub(super) fn anticheat_again(self: &Shared) -> Option<Notice> {
        let errand = {
            let mut rt = self.launcher.locked();
            rt.eac.held.take().map(|(errand, _)| errand).or_else(|| rt.asked_last.clone())?
        };
        self.anticheat_forget();
        Some(self.launcher_run(Errand { pressed: carry::is_pressed(), ..errand }))
    }

    /// "Quit everything" asks these VRChats to close.
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub(in crate::controller) fn anticheat_closed(&self, vrchats: Vec<u32>) {
        self.launcher.locked().eac.closed = vrchats;
    }

    /// "Cancel", or the card put away: nothing starts by itself any more.
    pub(super) fn anticheat_forget(&self) {
        {
            let mut rt = self.launcher.locked();
            rt.eac.turn += 1;
            rt.eac.held = None;
        }
        self.publish_machine(|m| m.start_held = None);
    }
}

/// What this computer shows of a start now: its processes, the launcher's window and log, the driver's service.
#[cfg(windows)]
pub(super) fn look() -> Look {
    let processes = crate::perf::scan_cached(Duration::from_millis(900));
    let named = |name: &str| processes.iter().filter(|p| p.name.eq_ignore_ascii_case(name)).map(|p| p.pid).collect::<Vec<u32>>();
    let launchers = named(anticheat::LAUNCHER);
    Look {
        vrchats: named("VRChat.exe"),
        launcher: !launchers.is_empty(),
        title_code: if launchers.is_empty() { None } else { titles(&launchers).iter().find_map(|t| anticheat::title_code(t)) },
        logged: anticheat::log(),
        driver: anticheat::driver(),
    }
}

/// Whether the launcher of a start that failed is still there, its error on the screen, and no VRChat.
#[cfg(windows)]
pub(super) fn look_left() -> bool {
    let processes = crate::perf::scan_cached(Duration::from_millis(900));
    let there = |name: &str| processes.iter().any(|p| p.name.eq_ignore_ascii_case(name));
    there(anticheat::LAUNCHER) && !there("VRChat.exe")
}

/// The titles of the windows of `pids` (what Windows keeps of each: the program itself is asked nothing).
#[cfg(windows)]
fn titles(pids: &[u32]) -> Vec<String> {
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible};
    unsafe extern "system" fn each(h: HWND, data: LPARAM) -> windows::core::BOOL {
        // SAFETY: `data` is the pair below, alive for the call to `EnumWindows` on this thread only; `h` a window it handed over.
        unsafe {
            let (pids, found) = &mut *(data.0 as *mut (&[u32], Vec<String>));
            let mut pid = 0;
            GetWindowThreadProcessId(h, Some(&mut pid));
            if pids.contains(&pid) && IsWindowVisible(h).as_bool() {
                let mut text = [0u16; 160];
                let n = GetWindowTextW(h, &mut text).max(0) as usize;
                found.push(String::from_utf16_lossy(&text[..n.min(text.len())]));
            }
        }
        windows::core::BOOL(1)
    }
    let mut pair: (&[u32], Vec<String>) = (pids, Vec::new());
    // SAFETY: the callback fills `pair` during this call only.
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut pair as *mut (&[u32], Vec<String>) as isize));
    }
    pair.1
}

/// Easy Anti-Cheat's own installer, in VRChat's folder: what VRChat's help says to repair it with.
#[cfg(windows)]
pub(super) fn repair() -> Result<(), String> {
    let steam = orbiters_core::vrchat_start::steam_exe().and_then(|exe| exe.parent().and_then(orbiters_core::vrchat_launch::vrchat_dir));
    let folder = steam.or_else(|| orbiters_core::vrchat_start::vrchat_launcher().and_then(|l| l.parent().map(std::path::Path::to_path_buf)));
    let installer = folder.map(|f| f.join("EasyAntiCheat").join("EasyAntiCheat_EOS_Setup.exe")).filter(|f| f.is_file());
    match installer {
        Some(f) if crate::vr_tool_uninstall::open(&f.to_string_lossy(), "") => Ok(()),
        Some(_) => Err(tr("Easy Anti-Cheat's installer was not opened.").into()),
        None => Err(tr("Easy Anti-Cheat's installer is not in VRChat's folder. In Steam, verify VRChat's files.").into()),
    }
}
