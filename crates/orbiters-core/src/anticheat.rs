//! A start of VRChat that Easy Anti-Cheat stopped (batch 1260: "detect when the game start have been blocked / failed because
//! of EAC instead of thinking the game is still starting"): what its launcher (`start_protected_game.exe`) says of a start in
//! its own log and its window's title, what that means for the person, and what gets them playing soonest.
//!
//! Everything here only reads: the log the launcher writes in the person's own profile, a window's title, the state Windows gives
//! of the driver's service. Easy Anti-Cheat is never stopped, its files never touched.
//!
//! What is known of it, measured here:
//! - VRChat quit soon after its start leaves the driver loaded for about 77 seconds; a start in that time waits ten to twenty
//!   seconds, then fails with "EAC unload timeout" (206 in the log, 30005 in the window's title). It ends by itself.
//! - After dozens of starts Windows may keep the driver's service "marked for deletion": "CreateService failed with 1072." on every
//!   start, until the computer is started again.

use serde::{Deserialize, Serialize};
use std::time::Duration;

/// Easy Anti-Cheat's launcher, which starts VRChat and shows the error.
pub const LAUNCHER: &str = "start_protected_game.exe";
/// The service Windows keeps its driver under.
pub const DRIVER: &str = "EasyAntiCheat_EOSSys";
/// VRChat's name for Easy Anti-Cheat: the folder of its launcher's logs.
pub const PRODUCT: &str = "a4a57ff548934dbeba0cc7c62cdf9f34";
/// How long the driver stays loaded after a VRChat that was quit early.
pub const UNLOADS_IN: Duration = Duration::from_secs(80);
/// "Easy Anti-Cheat successfully loaded in-game".
const LOADED: u32 = 301;
/// The launcher gone and no VRChat for so long: it is not coming.
const GONE_FOR: Duration = Duration::from_secs(15);

/// The driver's service, as Windows gives it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Driver {
    /// None, or one that does not run: nothing is in a start's way.
    #[default]
    Gone,
    /// It runs: a VRChat is up, or the last one's is not unloaded yet.
    Loaded,
    /// Windows waits for a restart to remove it.
    Stuck,
}

/// What stopped a start.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    /// The last VRChat's driver was still being unloaded: it goes by itself, then VRChat starts.
    Unloading,
    /// Only a restart of the computer clears it.
    Restart,
    /// Another game holds Easy Anti-Cheat.
    AnotherGame,
    /// Its servers could not be reached.
    Connection,
    /// Its own files or service: its installer repairs them.
    Repair,
    /// Something else it says no to, in its words.
    Refused,
    /// The launcher ended and VRChat never came.
    Closed,
    /// The person closed the launcher before it was done.
    Cancelled,
}

impl Kind {
    /// Its name for the log.
    pub fn word(self) -> &'static str {
        match self {
            Self::Unloading => "driver still unloading", // i18n: not shown (the log)
            Self::Restart => "restart needed", // i18n: not shown (the log)
            Self::AnotherGame => "another game holds it", // i18n: not shown (the log)
            Self::Connection => "servers not reached", // i18n: not shown (the log)
            Self::Repair => "repair needed", // i18n: not shown (the log)
            Self::Refused => "refused", // i18n: not shown (the log)
            Self::Closed => "launcher ended without VRChat", // i18n: not shown (the log)
            Self::Cancelled => "cancelled by the person", // i18n: not shown (the log)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Failure {
    pub kind: Kind,
    /// The code in the window's title (30005), else the log's.
    pub code: Option<u32>,
    /// Easy Anti-Cheat's own words, when it gave some.
    pub words: String,
}

/// One start in the launcher's log: when it was opened (Unix seconds), and how it ended.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Logged {
    pub opened: i64,
    pub finished: Option<(u32, String)>,
}

/// One look at the computer after a start was asked for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Look {
    /// The VRChats that run.
    pub vrchats: Vec<u32>,
    /// Easy Anti-Cheat's launcher runs (its error stays on screen until it is closed).
    pub launcher: bool,
    /// The code in its window's title.
    pub title_code: Option<u32>,
    pub logged: Option<Logged>,
    pub driver: Driver,
}

/// A start as it is followed: what was there before it, and what the looks saw.
#[derive(Clone, Debug, Default)]
pub struct Following {
    /// When it was asked for (Unix seconds).
    asked: i64,
    before: Vec<u32>,
    launcher_seen: bool,
    /// Since when the launcher is gone again.
    gone_for: Duration,
    saw: Saw,
}

/// What was seen of a start that came to nothing, for the log: "launcher ended without VRChat" alone left open what had stopped it (production
/// 60548, 60561).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Saw {
    /// Its launcher was there for so long.
    launcher: Duration,
    /// The launcher's own log of this start: none, begun, or that it was let into VRChat.
    log: Log,
    /// A VRChat was there for a while.
    vrchat: bool,
    driver: Driver,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Log {
    #[default]
    None,
    Begun,
    Loaded,
}

impl std::fmt::Display for Saw {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let log = match self.log {
            Log::None => "its log has nothing of this start", // i18n: not shown (the log)
            Log::Begun => "its log has no end of this start", // i18n: not shown (the log)
            Log::Loaded => "its log says it was let into VRChat", // i18n: not shown (the log)
        };
        let vrchat = if self.vrchat { "a VRChat was there and went" } else { "no VRChat was seen" }; // i18n: not shown (the log)
        let driver = match self.driver {
            Driver::Gone => "its driver is not loaded", // i18n: not shown (the log)
            Driver::Loaded => "its driver is loaded", // i18n: not shown (the log)
            Driver::Stuck => "its driver waits for a restart of the computer", // i18n: not shown (the log)
        };
        write!(f, "the launcher was there for {} s, {log}, {vrchat}, {driver}", self.launcher.as_secs()) // i18n: not shown (the log)
    }
}

impl crate::app_log::Plain for Saw {
    fn plain(&self) -> String {
        self.to_string()
    }
}

/// What a look says of the start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    Wait,
    /// VRChat is there.
    Up,
    Failed(Failure),
}

impl Following {
    pub fn new(asked: i64, before: Vec<u32>) -> Self {
        Self { asked, before, ..Default::default() }
    }

    /// What the looks saw of it so far.
    pub fn saw(&self) -> Saw {
        self.saw
    }

    /// The start after one more look, `since_last` after the one before.
    pub fn look(&mut self, look: &Look, since_last: Duration) -> Said {
        // Only this start's own: the log is made anew by each launcher (its clock gives whole seconds).
        let logged = look.logged.as_ref().filter(|l| l.opened + 2 >= self.asked);
        let finished = logged.and_then(|l| l.finished.clone());
        let here = look.vrchats.iter().any(|pid| !self.before.contains(pid));
        self.saw.launcher += if look.launcher { since_last } else { Duration::ZERO };
        self.saw.vrchat |= here;
        self.saw.driver = look.driver;
        match (&finished, logged) {
            (Some((LOADED, _)), _) => self.saw.log = Log::Loaded,
            (None, Some(_)) => self.saw.log = Log::Begun,
            _ => {}
        }
        match &finished {
            Some((code, words)) if *code != LOADED => {
                return Said::Failed(Failure { kind: kind_of(words), code: look.title_code.or(Some(*code)), words: words.clone() });
            }
            _ => {}
        }
        // Its window says an error, and the log is not to be read (or not there).
        if let Some(code) = look.title_code.filter(|_| finished.is_none() && self.launcher_seen) {
            return Said::Failed(Failure { kind: if look.driver == Driver::Stuck { Kind::Restart } else { Kind::Refused }, code: Some(code), words: String::new() });
        }
        if here && (finished.is_some() || !look.launcher) {
            return Said::Up;
        }
        if look.launcher {
            (self.launcher_seen, self.gone_for) = (true, Duration::ZERO);
        } else if !here && (self.launcher_seen || finished.is_some()) {
            self.gone_for += since_last;
            if self.gone_for >= GONE_FOR {
                return Said::Failed(Failure { kind: Kind::Closed, code: None, words: String::new() });
            }
        }
        Said::Wait
    }
}

/// What Easy Anti-Cheat's words mean for the person. Its launcher translates some of them: words not known here are shown as they
/// are ([`Kind::Refused`]).
pub fn kind_of(words: &str) -> Kind {
    known(words).map_or(Kind::Refused, |(kind, _)| kind)
}

/// Which words of Easy Anti-Cheat's were known here, for the log (60153: "repair needed", and not for what).
pub fn known_words(words: &str) -> &'static str {
    known(words).map_or(if words.is_empty() { "no words" } else { "words not known here" }, |(_, known)| known) // i18n: not shown (the log)
}

fn known(words: &str) -> Option<(Kind, &'static str)> {
    const MEANS: [(Kind, &[&str]); 6] = [
        (Kind::Restart, &["1072", "reboot"]), // i18n: not shown (Easy Anti-Cheat's own words, matched)
        (Kind::Unloading, &["unload timeout", "createfile failed with 32"]), // i18n: not shown (Easy Anti-Cheat's own words, matched)
        (Kind::AnotherGame, &["already running", "instances reached"]), // i18n: not shown (Easy Anti-Cheat's own words, matched)
        (Kind::Cancelled, &["cancelled", "canceled"]), // i18n: not shown (Easy Anti-Cheat's own words, matched)
        (Kind::Connection, &["distribution network", "dns", "curl", "connection failed", "network error", "http response"]), // i18n: not shown (Easy Anti-Cheat's own words, matched)
        (Kind::Repair, &["service", "anti-cheat module", "module initialization", "catalogue", "certificate", "driver handle", "not installed", "createfile", "configuration"]), // i18n: not shown (Easy Anti-Cheat's own words, matched)
    ];
    let w = words.to_lowercase();
    let running = w.contains("already running"); // i18n: not shown (Easy Anti-Cheat's own words, matched)
    MEANS.iter().filter(|(kind, _)| !(running && *kind == Kind::Restart)).find_map(|(kind, any)| any.iter().find(|s| w.contains(**s)).map(|s| (*kind, *s)))
}

/// The last start of a launcher's log.
pub fn read_log(text: &str) -> Option<Logged> {
    let mut found: Option<Logged> = None;
    for line in text.lines() {
        if let Some((_, at)) = line.split_once("Log file open, ") { // i18n: not shown (Easy Anti-Cheat's own words, matched)
            found = opened_at(at).map(|opened| Logged { opened, finished: None });
        } else if let (Some(l), Some((_, rest))) = (found.as_mut(), line.split_once("Launcher finished with: ")) { // i18n: not shown (Easy Anti-Cheat's own words, matched)
            // `206, 'EAC unload timeout'.`
            if let Some((code, words)) = rest.split_once(',') {
                if let Ok(code) = code.trim().parse() {
                    let words = words.trim().trim_end_matches('.').trim_matches('\'').trim();
                    l.finished = Some((code, words.chars().filter(|c| !c.is_control()).take(200).collect()));
                }
            }
        }
    }
    found
}

/// `2026-12-27 18:48:55Z.` in Unix seconds.
fn opened_at(text: &str) -> Option<i64> {
    let text = text.split('Z').next()?;
    let (date, clock) = text.split_once(' ')?;
    let numbers = |s: &str, by: char| s.split(by).map(|n| n.parse::<i64>().ok()).collect::<Option<Vec<i64>>>();
    let (d, c) = (numbers(date, '-')?, numbers(clock, ':')?);
    let ([y, m, d], [h, min, s]) = (<[i64; 3]>::try_from(d).ok()?, <[i64; 3]>::try_from(c).ok()?);
    ((1..=12).contains(&m) && (1..=31).contains(&d)).then(|| crate::vr_start::days_from_civil(y, m, d) * 86_400 + h * 3600 + min * 60 + s)
}

/// The code in a launcher window's title: "Launch Error (30005)", whatever the language.
pub fn title_code(title: &str) -> Option<u32> {
    let (_, rest) = title.rsplit_once('(')?;
    let code = rest.split_once(')')?.0;
    (code.len() >= 2 && code.len() <= 6).then(|| code.parse().ok()).flatten()
}

/// Whether a start waits first: the last VRChat went `ended` ago, none runs, and its driver is still loaded.
pub fn waits(ended: Option<Duration>, vrchats: usize, driver: Driver) -> bool {
    vrchats == 0 && driver == Driver::Loaded && ended.is_some_and(|ago| ago < UNLOADS_IN * 2)
}

/// How long until the driver is likely gone, `ended` after the last VRChat went (none: not known, as if it just did).
pub fn likely_in(ended: Option<Duration>) -> Duration {
    UNLOADS_IN.saturating_sub(ended.unwrap_or_default()).max(Duration::from_secs(5))
}

#[cfg(windows)]
pub use here::{driver, log};

#[cfg(windows)]
mod here {
    use super::*;
    use windows::core::HSTRING;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD};

    /// The state of a service, as `QueryServiceStatus` gives it.
    #[repr(C)]
    #[derive(Default)]
    struct Status {
        kind: u32,
        state: u32,
        controls: u32,
        exit: u32,
        own_exit: u32,
        checkpoint: u32,
        wait: u32,
    }

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn OpenSCManagerW(machine: *const u16, database: *const u16, access: u32) -> isize;
        fn OpenServiceW(manager: isize, name: *const u16, access: u32) -> isize;
        fn QueryServiceStatus(service: isize, status: *mut Status) -> i32;
        fn CloseServiceHandle(handle: isize) -> i32;
    }
    const CONNECT: u32 = 0x1;
    const QUERY_STATUS: u32 = 0x4;
    const STOPPED: u32 = 1;

    /// The driver's service now. Asked with the right to read its state only.
    pub fn driver() -> Driver {
        // Marked for deletion: `DeleteFlag` in its key.
        let (mut flag, mut size) = (0u32, 4u32);
        let key = HSTRING::from(format!(r"SYSTEM\CurrentControlSet\Services\{DRIVER}")); // i18n: not shown (a system name)
        // SAFETY: one DWORD and its size are passed; the names live for the call.
        let marked = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, &key, &HSTRING::from("DeleteFlag"), RRF_RT_REG_DWORD, None, Some(std::ptr::addr_of_mut!(flag).cast()), Some(&mut size)) }.is_ok() && flag != 0; // i18n: not shown (a registry value name)
        let name: Vec<u16> = DRIVER.encode_utf16().chain([0]).collect();
        let mut status = Status::default();
        // SAFETY: a NUL-ended name and a status of the size Windows writes; every handle opened is closed.
        let runs = unsafe {
            let manager = OpenSCManagerW(std::ptr::null(), std::ptr::null(), CONNECT);
            if manager == 0 {
                false
            } else {
                let service = OpenServiceW(manager, name.as_ptr(), QUERY_STATUS);
                let asked = service != 0 && QueryServiceStatus(service, &mut status) != 0;
                if service != 0 {
                    CloseServiceHandle(service);
                }
                CloseServiceHandle(manager);
                asked && status.state != STOPPED
            }
        };
        match (runs, marked) {
            (true, _) => Driver::Loaded,
            (false, true) => Driver::Stuck,
            (false, false) => Driver::Gone,
        }
    }

    /// The newest log of VRChat's launcher, in the person's own profile.
    pub fn log() -> Option<Logged> {
        let folder = std::path::PathBuf::from(std::env::var_os("APPDATA")?).join("EasyAntiCheat").join(PRODUCT); // i18n: not shown (a system name)
        // One folder for each release VRChat made of its protection.
        let newest = std::fs::read_dir(folder)
            .ok()?
            .flatten()
            .map(|d| d.path().join("anticheatlauncher.log"))
            .filter_map(|f| Some((std::fs::metadata(&f).ok()?.modified().ok()?, f)))
            .max_by_key(|(at, _)| *at)?
            .1;
        if std::fs::metadata(&newest).ok()?.len() > 4 << 20 {
            return None;
        }
        read_log(&String::from_utf8_lossy(&std::fs::read(newest).ok()?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAILED: &str = "[18:48:55:900] [Windows] [EAC Bootstrapper] [Info] Log file open, 2026-12-27 18:48:55Z.\n\
        [18:48:56:123] [Windows] [EAC Bootstrapper] [Info] No update needed.\n\
        [18:49:07:105] [Windows] [EAC Bootstrapper] [Info] Launcher finished with: 206, 'EAC unload timeout'.\n\
        [18:49:07:106] [Windows] [EAC Bootstrapper] [Info] Unlocking the launch lock, allowing next game to launch to take place.\n";
    const ASKED: i64 = 1_798_397_335;
    const ONE: Duration = Duration::from_secs(1);

    #[test]
    fn a_launcher_s_log_says_how_its_start_ended() {
        let l = read_log(FAILED).unwrap();
        assert_eq!(l, Logged { opened: ASKED, finished: Some((206, "EAC unload timeout".into())) });
        let up = read_log("[x] Log file open, 2026-12-27 21:47:23Z.\r\n[x] Launcher finished with: 301, 'Easy Anti-Cheat successfully loaded in-game'.\r\n").unwrap();
        assert_eq!(up.finished.unwrap().0, 301);
        assert_eq!(read_log("[x] Log file open, 2026-12-27 21:47:23Z.\n").unwrap().finished, None, "still at it");
        assert_eq!(read_log("nothing of it"), None);
        assert_eq!(read_log("Log file open, soon"), None);
        // A log of two starts: the last one's.
        assert_eq!(read_log(&format!("{FAILED}[x] Log file open, 2026-12-27 18:50:12Z.\n")).unwrap().finished, None);
    }

    #[test]
    fn the_window_s_title_gives_its_code_in_any_language() {
        assert_eq!(title_code("Launch Error (30005)"), Some(30005));
        assert_eq!(title_code("Startfehler (30005)"), Some(30005));
        assert_eq!(title_code("VRChat"), None);
        assert_eq!(title_code("Easy Anti-Cheat (EOS)"), None);
    }

    #[test]
    fn what_each_failure_needs() {
        for (words, kind) in [
            ("EAC unload timeout", Kind::Unloading),
            ("CreateFile failed with 32.", Kind::Unloading),
            ("CreateService failed with 1072.", Kind::Restart),
            ("The driver x.sys is loaded but its file is missing. Please reboot your system to unload the driver.", Kind::Restart),
            ("An incompatible Easy Anti-Cheat driver version is already running. Please exit other running games or reboot", Kind::AnotherGame),
            ("Connecting to the Content Distribution Network failed!", Kind::Connection),
            ("DNS resolve to the Content Distribution Network failed!", Kind::Connection),
            ("Cannot create service", Kind::Repair),
            ("Failed to load the anti-cheat module", Kind::Repair),
            ("Operation cancelled by user", Kind::Cancelled),
            ("Hyper-V is enabled without VBS, please turn off Hyper-V or enable VBS.", Kind::Refused),
            ("Bitte schließe x", Kind::Refused),
        ] {
            assert_eq!(kind_of(words), kind, "{words}");
        }
    }

    #[test]
    fn a_start_is_followed_to_vrchat_or_to_its_failure() {
        let logged = |at: i64, end: Option<(u32, &str)>| Some(Logged { opened: at, finished: end.map(|(c, w)| (c, w.to_string())) });
        // The one the owner saw: the launcher at work, then its error.
        let mut f = Following::new(ASKED - 3, vec![7]);
        assert_eq!(f.look(&Look { vrchats: vec![7], ..Default::default() }, ONE), Said::Wait, "the one that ran before is not this one");
        assert_eq!(f.look(&Look { launcher: true, logged: logged(ASKED, None), driver: Driver::Loaded, ..Default::default() }, ONE), Said::Wait);
        let error = Look { launcher: true, title_code: Some(30005), logged: logged(ASKED, Some((206, "EAC unload timeout"))), driver: Driver::Loaded, ..Default::default() };
        assert_eq!(f.look(&error, ONE), Said::Failed(Failure { kind: Kind::Unloading, code: Some(30005), words: "EAC unload timeout".into() }));
        // The log of the start before says nothing of this one.
        let mut f = Following::new(ASKED + 60, Vec::new());
        assert_eq!(f.look(&Look { logged: logged(ASKED, Some((206, "EAC unload timeout"))), ..Default::default() }, ONE), Said::Wait);
        // Its window alone, where the log is not to be read.
        assert_eq!(f.look(&Look { launcher: true, ..Default::default() }, ONE), Said::Wait);
        assert!(matches!(f.look(&Look { launcher: true, title_code: Some(30007), ..Default::default() }, ONE), Said::Failed(Failure { kind: Kind::Refused, code: Some(30007), .. })));
        // VRChat there: only once Easy Anti-Cheat let it in, or its launcher is gone.
        let mut f = Following::new(ASKED, Vec::new());
        assert_eq!(f.look(&Look { vrchats: vec![9], launcher: true, logged: logged(ASKED, None), ..Default::default() }, ONE), Said::Wait);
        assert_eq!(f.look(&Look { vrchats: vec![9], launcher: true, logged: logged(ASKED, Some((301, "ok"))), ..Default::default() }, ONE), Said::Up);
        // The launcher came and went, and no VRChat: said after a while, never at once.
        let mut f = Following::new(ASKED, Vec::new());
        assert_eq!(f.look(&Look::default(), Duration::from_secs(60)), Said::Wait, "Steam takes its time: no launcher yet");
        assert_eq!(f.look(&Look { launcher: true, ..Default::default() }, ONE), Said::Wait);
        assert_eq!(f.look(&Look::default(), ONE), Said::Wait);
        assert!(matches!(f.look(&Look::default(), GONE_FOR), Said::Failed(Failure { kind: Kind::Closed, .. })));
    }

    /// Production 60548, 60561: a start whose launcher ended and that brought no VRChat says how far it came, each case its own.
    #[test]
    fn a_start_that_came_to_nothing_says_how_far_it_came() {
        let logged = |end: Option<u32>| Some(Logged { opened: ASKED, finished: end.map(|c| (c, "ok".to_string())) });
        let ended = |looks: &[Look]| {
            let mut f = Following::new(ASKED, vec![7]);
            let last = looks.iter().map(|l| f.look(l, Duration::from_secs(4))).last();
            assert_eq!(last, Some(Said::Wait));
            let left = Look { driver: looks.last().unwrap().driver, launcher: false, vrchats: vec![7], ..Default::default() };
            assert!(matches!(f.look(&left, GONE_FOR), Said::Failed(Failure { kind: Kind::Closed, .. })));
            f.saw().to_string()
        };
        let at_work = Look { launcher: true, vrchats: vec![7], ..Default::default() };
        assert_eq!(ended(&[at_work.clone()]), "the launcher was there for 4 s, its log has nothing of this start, no VRChat was seen, its driver is not loaded");
        let begun = Look { logged: logged(None), driver: Driver::Loaded, ..at_work.clone() };
        assert_eq!(ended(&[at_work.clone(), begun.clone()]), "the launcher was there for 8 s, its log has no end of this start, no VRChat was seen, its driver is loaded");
        let loaded = Look { logged: logged(Some(LOADED)), driver: Driver::Stuck, launcher: false, ..at_work.clone() };
        assert_eq!(
            ended(&[at_work.clone(), Look { vrchats: vec![7, 9], ..begun }, loaded]),
            "the launcher was there for 8 s, its log says it was let into VRChat, a VRChat was there and went, its driver waits for a restart of the computer"
        );
        // The log of the start before is not this one's.
        let older = Look { logged: Some(Logged { opened: ASKED - 60, finished: Some((LOADED, "ok".into())) }), ..at_work };
        assert!(ended(&[older]).contains("its log has nothing of this start"));
    }

    #[test]
    fn a_start_waits_only_for_a_driver_a_vrchat_just_left() {
        let s = Duration::from_secs;
        assert!(waits(Some(s(5)), 0, Driver::Loaded));
        assert!(!waits(Some(s(5)), 0, Driver::Gone));
        assert!(!waits(Some(s(5)), 1, Driver::Loaded), "beside another VRChat: its driver");
        assert!(!waits(None, 0, Driver::Loaded), "another game's");
        assert!(!waits(Some(s(600)), 0, Driver::Loaded));
        assert_eq!(likely_in(Some(s(30))), s(50));
        assert_eq!(likely_in(Some(s(300))), s(5));
    }
}
