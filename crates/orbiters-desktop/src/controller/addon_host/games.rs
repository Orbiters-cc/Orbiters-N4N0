//! The VRChats the app started for the add-on, as the app sees them for itself: which process a start became, its own log,
//! its ports, where it is. Nothing of it is told by the add-on.
//!
//! - **Beside the others**: the log made since the start whose command line has that profile and those ports (which only the
//!   app's own start passes), and the one VRChat that fits that log, when nothing else was made or started then. Anything
//!   less certain is nothing: the start stays unresolved, its VRChat is left alone.
//! - **On the default profile**: the VRChat whose own log lists the launch link of the instance the app made for that start.
//! - **A Mac's shared start**: by its launch, and the log whose own arguments list the link it was started with.

use super::receipts::Started;
use crate::addon::host::{GameHandle, Place, Seat};
use crate::roster::VrchatRun;
use orbiters_booster::vrchat::Identity;
use orbiters_core::vrchat_head as head;
use orbiters_core::vrchat_log::{Account, Lines};
use orbiters_core::vrchat_log::LogWatcher;
use orbiters_projects::owned::{id_of, is_same, FileId};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// How long a start has for its VRChat to be found before it is said to be unresolved.
const FOUND_WITHIN: Duration = Duration::from_secs(90);
/// How long a start counts as one before its VRChat is there.
pub(super) const STARTS_WITHIN: Duration = FOUND_WITHIN;
/// How long a start whose VRChat was never found holds its profile (one that comes up late is still its own until then).
pub(super) const HOLDS: Duration = Duration::from_secs(10 * 60);
/// How often a game is looked at, at most.
const LOOK_EVERY: Duration = Duration::from_millis(300);
/// A game's log text read at most per look.
const LOG_CHUNK: u64 = 4 << 20;
/// How much earlier than the start a log may say it was created (clock steps between the call and the file system).
const LOG_CREATED_SLACK: Duration = Duration::from_millis(250);
/// How long a log must have been there before its process is chosen: a VRChat started at the same moment writes its own log
/// within seconds.
const LOG_SETTLED_S: u64 = 10;
/// How long a game that went may still be about to be started again in another world.
pub(super) const RESTARTS_WITHIN: Duration = Duration::from_secs(45);
/// How long a start may take to arrive somewhere before reconstructions are no longer held for it.
pub(super) const ARRIVES_WITHIN: Duration = Duration::from_secs(5 * 60);

/// What is seen of a shared start's game on the screen.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Sight {
    /// The game's own window shows.
    pub window: bool,
    /// The frames its session's record says it has shown, and whether it has counted them all.
    pub shown: Option<(u64, bool)>,
}

/// What the app looks with.
pub(super) trait Eyes: Send + Sync {
    /// The VRChats running: process, when it started (Unix seconds).
    fn starts(&self) -> Vec<(u32, u64)>;
    fn identity(&self, pid: u32) -> Identity;
    /// VRChat's log folder.
    fn logs(&self) -> Option<PathBuf>;
    /// A shared start's game: that session, run by that launcher.
    fn sight(&self, _library: &Path, _session: &str, _launcher: u32) -> Sight {
        Sight::default()
    }
    /// The time (Unix seconds).
    fn now_s(&self) -> u64 {
        SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs())
    }
}

pub(super) struct Real;

impl Eyes for Real {
    fn starts(&self) -> Vec<(u32, u64)> {
        orbiters_booster::vrchat::starts()
    }

    fn identity(&self, pid: u32) -> Identity {
        orbiters_booster::vrchat::identity(pid)
    }

    fn logs(&self) -> Option<PathBuf> {
        orbiters_core::paths::vrchat_log_dir()
    }

    #[cfg(target_os = "macos")]
    fn sight(&self, library: &Path, session: &str, launcher: u32) -> Sight {
        let window = orbiters_core::mac_process::window_server(launcher).is_some_and(|(wsd, _)| orbiters_core::mac_sight::game_window(&orbiters_core::mac_windows::windows(), wsd).is_some());
        let shown = orbiters_core::obelisk::session_record_of(library, session).ok().flatten().and_then(|r| r.shown).map(|s| (s.frames, s.continuous));
        Sight { window, shown }
    }
}

pub(super) struct Game {
    pub handle: GameHandle,
    pub session: u64,
    pub epoch: u64,
    pub seat: Seat,
    /// Its mark's name in the roster, as the person's Capture page shortens it: nothing the add-on is addressed by.
    pub mark: String,
    pub osc: Option<(u16, u16)>,
    /// The launch link it was started with.
    pub link: Option<String>,
    /// A shared start's launch.
    pub launch: Option<u64>,
    pub launched: Instant,
    pub launched_at: SystemTime,
    /// The VRChats that ran before it, and the logs of earlier starts: never this one's.
    before: Vec<u32>,
    old_logs: Vec<PathBuf>,
    pub pid: Option<u32>,
    pub born: Option<u64>,
    pub gone: Option<Instant>,
    pub unresolved: bool,
    pub log: Option<PathBuf>,
    watcher: Option<LogWatcher>,
    lines: Lines,
    said: Account,
    pub account: Option<(String, String)>,
    pub needs_sign_in: bool,
    pub query: Option<SocketAddr>,
    pub desktop: Option<bool>,
    looked: Option<Instant>,
    /// It was seen in a world.
    pub arrived: bool,
    /// A shared start's game runs, by its launch; and which file its log is, and how long it was at the last look.
    up: bool,
    log_is: Option<(FileId, u64)>,
    /// Its window, and its frames as they grew.
    window: bool,
    shown: Option<u64>,
    continuous: Option<bool>,
    grew: Option<Instant>,
}

impl Game {
    pub(super) fn new(session: u64, epoch: u64, seat: Seat) -> Self {
        let profile = profile_of(seat);
        Self {
            handle: GameHandle::issue(),
            session,
            epoch,
            seat,
            mark: format!("p{profile}-{}", uuid::Uuid::new_v4().simple()),
            osc: matches!(seat, Seat::Beside { .. }).then(|| head::ports_of(profile)).flatten(),
            link: None,
            launch: None,
            launched: Instant::now(),
            launched_at: SystemTime::now(),
            before: Vec::new(),
            old_logs: Vec::new(),
            pid: None,
            born: None,
            gone: None,
            unresolved: false,
            log: None,
            watcher: None,
            lines: Lines::default(),
            said: Account::default(),
            account: None,
            needs_sign_in: false,
            query: None,
            desktop: None,
            looked: None,
            arrived: false,
            up: false,
            log_is: None,
            window: false,
            shown: None,
            continuous: None,
            grew: None,
        }
    }

    pub(super) fn profile(&self) -> u32 {
        profile_of(self.seat)
    }

    /// It is about to be started: what runs now is not it, nor any log there is of an earlier start of this profile's.
    pub(super) fn starting(&mut self, eyes: &dyn Eyes, old_logs: Vec<PathBuf>) {
        self.before = eyes.starts().into_iter().map(|(pid, _)| pid).collect();
        self.old_logs = old_logs;
        self.launched = Instant::now();
        self.launched_at = SystemTime::now();
    }

    /// It is looked at at the next look, however soon.
    pub(super) fn look_again(&mut self) {
        self.looked = None;
    }

    pub(super) fn running(&self) -> bool {
        self.pid.is_some() || self.up
    }

    /// It was started and its VRChat is not there yet.
    pub(super) fn is_starting(&self) -> bool {
        self.launch.is_none() && self.pid.is_none() && self.gone.is_none() && !self.unresolved && self.launched.elapsed() < STARTS_WITHIN
    }

    /// Its log, read to its end, says it arrived where it is.
    pub(super) fn settled(&self) -> bool {
        self.watcher.as_ref().is_some_and(|w| w.caught_up() && w.state.in_world && w.state.arrived)
    }

    /// Its log, and those of the starts before it.
    pub(super) fn logs_so_far(&self) -> Vec<PathBuf> {
        self.old_logs.iter().cloned().chain(self.log.clone()).rev().take(8).collect()
    }

    /// Looks at it now: the process, the log, who signed in, its OSC. `others`: the processes of the add-on's other games.
    pub(super) fn look(&mut self, eyes: &dyn Eyes, roster: &[VrchatRun], others: &[u32]) {
        if self.looked.is_some_and(|t| t.elapsed() < LOOK_EVERY) {
            return;
        }
        self.look_now(eyes, roster, others);
    }

    pub(super) fn look_now(&mut self, eyes: &dyn Eyes, roster: &[VrchatRun], others: &[u32]) {
        self.looked = Some(Instant::now());
        if self.launch.is_some() {
            return;
        }
        if let Some(pid) = self.pid {
            // The same process as the one paired with its log: its id and its start. Gone, or another process now: this start
            // is over, and whatever VRChat survives it is not it.
            let same = match eyes.identity(pid) {
                Identity::Running(born) => self.born.is_none_or(|b| b == born),
                Identity::Unknown => true,
                Identity::Gone => false,
            };
            if !same {
                self.pid = None;
                self.born = None;
                self.gone = Some(Instant::now());
                self.watcher = None;
                return;
            }
        } else if self.gone.is_none() && self.launched.elapsed() < HOLDS {
            match self.seat {
                Seat::Beside { profile, .. } => self.find_beside(eyes, profile, others),
                Seat::Main { .. } => self.find_main(roster, others),
                Seat::Shared { .. } => {}
            }
            if self.pid.is_none() && self.launched.elapsed() > FOUND_WITHIN {
                self.unresolved = true;
            }
        }
        if let Some(watcher) = self.watcher.as_mut() {
            watcher.poll();
            self.arrived |= watcher.state.in_world && watcher.state.arrived;
        }
        if let Some(log) = self.log.clone().filter(|_| self.gone.is_none()) {
            let mut text = String::new();
            if let Ok(file) = std::fs::File::open(&log) {
                let len = file.metadata().map_or(0, |m| m.len());
                // Cut shorter: what it said before is not what it says now.
                if len < self.lines.position() {
                    (self.lines, self.said) = (Lines::default(), Account::default());
                }
                let _ = self.lines.read(&file, len, LOG_CHUNK, |line| {
                    text.push_str(&String::from_utf8_lossy(line));
                    text.push('\n');
                });
            }
            self.read(&text);
        }
    }

    fn read(&mut self, text: &str) {
        self.said.read(text);
        // Named by a record of VRChat's alone, and by nothing it said since.
        self.account = self.said.who.clone().filter(|_| self.said.sure);
        self.needs_sign_in = self.said.signed_out;
        if self.query.is_none() {
            self.query = head::query_port(text).map(|p| SocketAddr::from(([127, 0, 0, 1], p)));
        }
        if self.desktop.is_none() && (text.contains("Arg: --no-vr") || text.contains("VR Disabled")) {
            self.desktop = Some(true);
        }
    }

    fn find_beside(&mut self, eyes: &dyn Eyes, profile: u32, others: &[u32]) {
        let (Some(dir), Some(osc)) = (eyes.logs(), self.osc) else { return };
        if self.log.is_none() {
            self.log = own_log(&dir, self.launched_at, profile, osc, &self.old_logs);
            if let Some(log) = &self.log {
                self.watcher = Some(LogWatcher::of_file(log.clone()));
            }
        }
        // Never a process by its id alone (a VRChat the person starts meanwhile is new too): only once this start's own log
        // is there, the one VRChat that fits it, and only when no other VRChat's log was made then.
        let Some(created) = self.log.as_ref().and_then(|l| made(l)) else { return };
        let since = self.launched_at.duration_since(SystemTime::UNIX_EPOCH).ok().map(|d| d.as_secs());
        let now = eyes.now_s();
        if let Some((pid, born)) = pair(created, since, now, &self.before, others, &eyes.starts(), logs_made_near(&dir, created)) {
            self.pid = Some(pid);
            self.born = Some(born);
            self.unresolved = false;
        }
    }

    /// The app's own account's: the VRChat whose log lists the link of the instance made for this start, which is nobody
    /// else's to know. The process, its log and its start are one line of the roster, as the app paired them.
    fn find_main(&mut self, roster: &[VrchatRun], others: &[u32]) {
        let Some(link) = self.link.clone() else { return };
        let since = self.launched_at.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        for run in roster.iter().filter(|r| !self.before.contains(&r.pid) && !others.contains(&r.pid) && r.started_ns.ns() > 0 && r.started_ns.seconds() + 1 >= since) {
            let Some(log) = &run.log else { continue };
            let Some(args) = head::complete_args(&head::read_head(log, 256 * 1024)) else { continue };
            if args.contains(&link) && run.profile == self.profile() {
                self.pid = Some(run.pid);
                self.born = Some(run.started_ns.seconds());
                self.log = Some(log.clone());
                self.watcher = Some(LogWatcher::of_file(log.clone()));
                self.unresolved = false;
                return;
            }
        }
    }

    /// It is the VRChat `started` recorded ([`is_the_one`]).
    pub(super) fn resume(&mut self, started: &Started) {
        self.launched_at = SystemTime::UNIX_EPOCH + Duration::from_secs(started.born);
        self.link.clone_from(&started.link);
        self.pid = Some(started.pid);
        self.born = Some(started.born);
        self.watcher = Some(LogWatcher::of_file(started.log.clone()));
        self.log = Some(started.log.clone());
    }

    /// Looks at a shared start's game: its log, in `dir`, and what is seen of it, while it runs (`sight`; `None`: it does not). The log is the one whose arguments list its
    /// own launch link, and that very file for as long as it is followed: replaced, cut or lost, nothing it said counts.
    pub(super) fn look_shared(&mut self, dir: &Path, sight: Option<Sight>) {
        self.up = sight.is_some();
        let Some(sight) = sight else {
            self.watcher = None;
            self.window = false;
            return;
        };
        self.window = sight.window;
        if let Some((frames, whole)) = sight.shown {
            if orbiters_core::mac_sight::grown(self.shown, frames) {
                self.grew = Some(Instant::now());
            }
            self.shown = Some(self.shown.map_or(frames, |before| before.max(frames)));
            // Once lost, continuity does not come back.
            self.continuous = Some(whole && self.continuous != Some(false));
        }
        if let (None, Some(link)) = (&self.log, &self.link) {
            if let Some((log, _)) = head::log_of_launch(dir, self.launched_at, link) {
                if let (Ok(id), Ok(meta)) = (id_of(&log), std::fs::metadata(&log)) {
                    self.watcher = Some(LogWatcher::of_file(log.clone()));
                    self.log_is = Some((id, meta.len()));
                    self.log = Some(log);
                }
            }
        }
        let (Some(log), Some((id, length)), Some(watcher)) = (&self.log, &mut self.log_is, self.watcher.as_mut()) else { return };
        let now = std::fs::metadata(log).map(|m| m.len()).unwrap_or(0);
        let continues = is_same(log, *id) && now >= *length;
        *length = now;
        watcher.poll();
        let held = watcher.held().is_none_or(|(device, file)| (id.volume, id.index) == (device, file));
        if !continues || watcher.lost() || !held {
            self.watcher = None;
        }
        self.arrived |= self.settled();
    }

    /// Whether it is in a place by its log: what is worth looking at its screen for.
    pub(super) fn settled_as_started(&self) -> bool {
        self.log_of_start_says().is_some()
    }

    /// The world a shared start's game arrived in, where that start was to go and nowhere else, seen: its window shows, and its
    /// frames grow (the arrival the bridge's own Mac game goes by).
    pub(super) fn arrived_as_started(&self) -> Option<String> {
        use orbiters_core::mac_sight::{drawing, Drawing};
        let drawn = drawing(self.continuous, self.grew, None, Instant::now()) == Drawing::Yes;
        self.log_of_start_says().filter(|_| self.window && drawn)
    }

    fn log_of_start_says(&self) -> Option<String> {
        let place = self.place();
        let (world, instance) = (place.world_id?, place.instance?);
        (self.settled() && self.link.as_ref() == Some(&crate::controller::travel::link(&world, &instance))).then_some(world)
    }

    /// Whether the process that runs now is the one this start became.
    pub(super) fn still(&self, eyes: &dyn Eyes) -> bool {
        match (self.pid, self.born) {
            (Some(pid), Some(born)) => eyes.identity(pid) == Identity::Running(born),
            _ => false,
        }
    }

    pub(super) fn place(&self) -> Place {
        let Some(world) = self.watcher.as_ref().map(|w| &w.state).filter(|_| self.running()) else { return Place::default() };
        Place {
            world_id: world.world_id.clone(),
            world_name: world.world_name.clone(),
            instance: world.instance.clone(),
            in_world: world.in_world,
            local_player: world.local_player.clone(),
            avatar_name: world.avatar_name.clone().or_else(|| world.local_player.as_ref().and_then(|me| world.avatars.get(me).cloned())),
            others: world.others(),
        }
    }
}

pub(super) fn profile_of(seat: Seat) -> u32 {
    match seat {
        Seat::Main { profile, .. } | Seat::Beside { profile, .. } => profile,
        Seat::Shared { profile } => profile.unwrap_or(0),
    }
}

/// Whether what `started` recorded runs now: that process, started then, and its own log, that very file, with the profile, the
/// ports and the link of that start in its arguments, and not of a VRChat that quit.
pub(super) fn is_the_one(eyes: &dyn Eyes, started: &Started) -> bool {
    let Some((osc_in, osc_out)) = head::ports_of(started.profile) else { return false };
    let args = head::complete_args(&head::read_head(&started.log, 64 * 1024));
    let told = args.is_some_and(|args| head::started_for(&args, started.profile, (osc_in, osc_out)) && started.link.as_ref().is_none_or(|l| args.contains(l)));
    eyes.identity(started.pid) == Identity::Running(started.born) && is_same(&started.log, started.log_id) && told && !head::log_says_quit(&head::read_tail(&started.log, 4096))
}

fn made(path: &Path) -> Option<u64> {
    let meta = std::fs::metadata(path).ok()?;
    meta.created().or_else(|_| meta.modified()).ok()?.duration_since(SystemTime::UNIX_EPOCH).ok().map(|d| d.as_secs())
}

/// Whether VRChat `pid`, started at `start` (Unix seconds), may be the process of a start's log made at `created_s`: no other
/// game's, started in the minute before the log (5 s after at most), not before the launch.
fn fits_log(pid: u32, start: u64, created_s: u64, since_s: Option<u64>, others: &[u32]) -> bool {
    !others.contains(&pid) && start > 0 && start <= created_s + 5 && start + 60 >= created_s && since_s.is_none_or(|s| start + 1 >= s)
}

/// The process of a start's log made at `created_s`, from the VRChats running (`starts`: pid, start): the one fitting it
/// ([`fits_log`]) and not running before the launch, once the log has been there [`LOG_SETTLED_S`] and when it is the only
/// VRChat log made then (`logs_near`). Anything less certain: none (the start stays unresolved, said, never closed).
fn pair(created_s: u64, since_s: Option<u64>, now_s: u64, before: &[u32], others: &[u32], starts: &[(u32, u64)], logs_near: usize) -> Option<(u32, u64)> {
    if now_s < created_s + LOG_SETTLED_S || logs_near != 1 {
        return None;
    }
    let candidates: Vec<(u32, u64)> = starts.iter().copied().filter(|(pid, start)| !before.contains(pid) && fits_log(*pid, *start, created_s, since_s, others)).collect();
    let [one] = candidates[..] else { return None };
    Some(one)
}

/// How many VRChat logs in `dir` were made in the minute before `created_s` or the 5 s after (the window [`fits_log`] uses).
fn logs_made_near(dir: &Path, created_s: u64) -> usize {
    std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .filter(|e| e.file_name().to_string_lossy().starts_with("output_log_"))
                .filter_map(|e| made(&e.path()))
                .filter(|t| *t + 60 >= created_s && *t <= created_s + 5)
                .count()
        })
        .unwrap_or(usize::MAX)
}

/// A start's own log: the newest **created** since it whose command line is this start (its profile and OSC ports), and none
/// of an earlier one's. Not "written to lately": a VRChat closed a moment ago on the same profile with the same ports last
/// wrote its log as it quit (Windows dates a log when its handle closes). On the first world tour (2026-11-15, 04:45 to
/// 05:16) a look in those seconds followed the previous world for the whole start.
fn own_log(dir: &Path, since: SystemTime, profile: u32, osc: (u16, u16), not: &[PathBuf]) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("output_log_"))
        .filter(|e| !not.iter().any(|f| f == &e.path()))
        .filter(|e| e.metadata().and_then(|m| m.created().or_else(|_| m.modified())).is_ok_and(|t| t + LOG_CREATED_SLACK >= since))
        .filter(|e| head::complete_args(&head::read_head(&e.path(), 64 * 1024)).is_some_and(|args| head::started_for(&args, profile, osc)))
        .max_by_key(|e| e.file_name())
        .map(|e| e.path())
}

/// The command line of a start: VRChat's and Unity's documented options, and nothing of the add-on's choosing but a profile, a
/// bounded window size, desktop or VR, and the destination the app itself checked.
pub(super) fn arguments(seat: Seat, beside_others: bool, width: u32, height: u32, link: Option<&str>) -> Vec<String> {
    let (width, height) = (width.clamp(640, 3840), height.clamp(360, 2160));
    let vr = matches!(seat, Seat::Main { vr: true, .. } | Seat::Beside { vr: true, .. });
    let mut args = if vr { Vec::new() } else { vec!["--no-vr".to_string()] };
    args.extend(["-screen-fullscreen", "0", "-screen-width", &width.to_string(), "-screen-height", &height.to_string()].map(String::from));
    let profile = match seat {
        Seat::Beside { profile, .. } => Some(profile),
        // Beside the add-on's own others Steam would start nothing: VRChat's launcher, with the profile named.
        Seat::Main { profile, .. } => (beside_others || profile > 0).then_some(profile),
        Seat::Shared { profile } => profile,
    };
    if let Some(profile) = profile {
        args.push(format!("--profile={profile}"));
    }
    if let Seat::Beside { profile, .. } = seat {
        if let Some((osc_in, osc_out)) = head::ports_of(profile) {
            args.push(head::osc_arg(osc_in, osc_out));
        }
    }
    args.extend(link.map(str::to_string));
    args
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// A log as profile 1's VRChat writes it (its first lines as on 2026-11-15, 04:58:40).
    fn write_log(path: &Path, world: &str) {
        let mut f = std::fs::File::create(path).unwrap();
        writeln!(f, "2026.11.15 04:58:40 Debug      -  Launching with args: 3").unwrap();
        writeln!(f, "2026.11.15 04:58:40 Debug      -  Arg: vrchat://launch?ref=orbiters.cc&id={world}:84156~private(usr_dfc96b2c-1aec-4775-9557-eef94a7f02c3)~region(eu)").unwrap();
        writeln!(f, "2026.11.15 04:58:40 Debug      -  Arg: --profile=1").unwrap();
        writeln!(f, "2026.11.15 04:58:40 Debug      -  Arg: --osc=9010:127.0.0.1:9011").unwrap();
    }

    #[test]
    fn a_start_follows_its_own_new_log_never_the_one_its_last_vrchat_just_left() {
        let dir = std::env::temp_dir().join(format!("orbiters-own-log-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        // The session's last VRChat, in the last world: made a while ago, written to until it quit, a moment before the launch.
        let old = dir.join("output_log_2026-11-15_04-57-20.txt");
        write_log(&old, "wrld_41efe3b1-9931-40ab-a15d-6946d22481b5");
        std::thread::sleep(Duration::from_millis(600));
        std::fs::OpenOptions::new().append(true).open(&old).unwrap().write_all(b"2026.11.15 04:58:30 Debug      -  uSpeak: Stop Microphone\n").unwrap();
        let since = SystemTime::now();
        // The first look after the launch: the new VRChat has no log yet. The old one, written to 0 s ago, is not this start's.
        assert_eq!(own_log(&dir, since, 1, (9010, 9011), &[]), None, "the log its previous VRChat just left is not this start's");
        // Then the new VRChat makes its own: that one, at once.
        std::thread::sleep(Duration::from_millis(50));
        let new = dir.join("output_log_2026-11-15_04-58-38.txt");
        write_log(&new, "wrld_ae001ea3-ed05-42f0-adf2-3d47efd10a77");
        assert_eq!(own_log(&dir, since, 1, (9010, 9011), &[]), Some(new.clone()));
        // A log this session followed before is never taken again, whatever its dates.
        assert_eq!(own_log(&dir, since, 1, (9010, 9011), std::slice::from_ref(&new)), None);
        // Another session's log (other ports) is not this one's.
        assert_eq!(own_log(&dir, since, 1, (9020, 9021), &[]), None);
        // The person's own VRChat (no profile, no ports of a session) is never a session's log.
        let person = dir.join("output_log_2026-11-15_04-58-39.txt");
        std::fs::write(&person, "2026.11.15 04:58:40 Debug      -  Launching with args: 1\n2026.11.15 04:58:40 Debug      -  Arg: --no-vr\n").unwrap();
        assert_eq!(own_log(&dir, since, 1, (9010, 9011), std::slice::from_ref(&new)), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_log_is_paired_with_its_process_only_when_nothing_else_could_have_written_it() {
        // verify-n4n0 (2): the timing alone paired the session's log with a surviving VRChat of the person's.
        let (log, launch) = (1_000_000, 999_980);
        let starts = [(7, 999_990), (8, 999_000)];
        assert_eq!(pair(log, Some(launch), log + 12, &[], &[], &starts, 1), Some((7, 999_990)), "settled, alone: paired");
        assert_eq!(pair(log, Some(launch), log + 3, &[], &[], &starts, 1), None, "a log just made: another VRChat's may come");
        assert_eq!(pair(log, Some(launch), log + 12, &[], &[], &starts, 2), None, "another VRChat's log made then: a guess");
        let two = [(7, 999_990), (9, 999_995)];
        assert_eq!(pair(log, Some(launch), log + 12, &[], &[], &two, 1), None, "two processes fit: a guess");
        assert_eq!(pair(log, Some(launch), log + 12, &[7], &[], &starts, 1), None, "running before the launch");
    }

    #[test]
    fn a_new_process_is_a_session_s_only_by_its_own_log() {
        // BRIDGE-1: during a start, the person's VRChat is new too. A process is taken only when it started in the minute
        // before the session's own log was made, after the launch, and is nobody else's.
        let (log, launch) = (1_000_000, 999_980);
        assert!(fits_log(7, 999_990, log, Some(launch), &[]), "started 10 s before its log, after the launch");
        assert!(!fits_log(7, 999_930, log, Some(launch), &[]), "started before the launch: not this start's");
        assert!(!fits_log(7, 999_900, log, None, &[]), "more than a minute before the log");
        assert!(!fits_log(7, 1_000_010, log, Some(launch), &[]), "after the log was made");
        assert!(!fits_log(7, 999_990, log, Some(launch), &[7]), "another session's");
        assert!(!fits_log(7, 0, log, None, &[]), "start unknown");
    }
}
