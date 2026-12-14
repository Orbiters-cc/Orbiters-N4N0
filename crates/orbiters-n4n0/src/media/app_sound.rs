//! The playing app's own volume, the way Windows' volume mixer has one slider per app (Enzo, 2026-11-16: "make the
//! volume slider only change the volume of the app playing and not the whole computer").
//!
//! Windows' media controls name the app that plays by its app id (`Spotify.exe`, `Chrome`, `MSEdge`, Firefox's
//! `308046B0AF4A39CB`, a store app's `SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify`); the mixer's sounds (audio
//! sessions) belong to processes, on every output device. The app's sounds are those of:
//! - the processes of its package, for a store app (its id has a `!`), whatever their program is called;
//! - else the processes whose program is the id's (`Chrome` → `chrome.exe`, a path's last part, a web app's browser,
//!   Firefox's id → `firefox.exe`);
//! - else, when no process has that program, those whose windows carry the id (the taskbar groups by it);
//! - and the processes these started, however deep (a browser plays from a child process; a player may use a helper),
//!   checked by start times so that a number Windows gave again to another process never makes it a child.
//!
//! Its sounds on every device count (a headset's, the speakers', whichever is the default): reading gives the loudest
//! of those playing (of all, when none plays) and muted when all are; setting sets them all. Nothing else is touched:
//! not the device's own volume, not another app's sound (VRChat's above all).
//!
//! A sound is also the app's when Windows' own name for the session (its identifier, which carries the program's path)
//! names the app's program, whatever process holds it now. When the app pauses, a browser closes its audio stream: its
//! session is left *expired* (and Chrome may even end its audio process). An expired session of the app still counts
//! while it has no live one (batch 1201 E round 5: a paused YouTube video in Chrome said "App's sound not found"), and
//! with none at all the last level read stays shown; a change made meanwhile is set as soon as the app's sound is back.
//!
//! Browsers name a profile's window `Chrome.<hash>`, `MSEdge.<hash>`, `Brave.<hash>`…: the first part names the program.

use orbiters_n4n0_core::menu::{AppSound, Volume};
use std::collections::{HashMap, HashSet};

/// A process as the system lists it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Process {
    pub pid: u32,
    /// The process that started it (it may have ended since, and its number been given again).
    pub parent: u32,
    /// Its program's file name (`chrome.exe`).
    pub exe: String,
    /// When it started (any steadily growing clock), when it could be read: a child starts after its parent.
    pub started: Option<u64>,
    /// Its app id when it belongs to a package (a store app): `Family_hash!App`.
    pub package: Option<String>,
}

/// One sound of the mixer: an app's audio session on one output device.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sound {
    /// Which output device it plays on.
    pub device: String,
    /// The process it belongs to (0: the system's own sounds).
    pub pid: u32,
    /// Its volume, 0 to 1, and whether it is muted.
    pub level: f32,
    pub muted: bool,
    /// It plays now (not only open).
    pub playing: bool,
    /// Its streams are all closed (the app paused or stopped): Windows keeps it, and its volume, for the app.
    pub expired: bool,
    /// The program Windows' identifier of the session names (`chrome` from `…\chrome.exe%b{…}`), as [`program_of`]
    /// writes it; none when it names none.
    pub program: Option<String>,
}

/// The program a session identifier names (`{0.0.0.00000000}.{…}|\Device\HarddiskVolume3\…\chrome.exe%b{…}`), as
/// [`program_of`] writes it.
pub fn program_in_identifier(identifier: &str) -> Option<String> {
    let path = identifier.split('|').nth(1)?;
    let path = path.split("%b").next().unwrap_or(path);
    let last = path.rsplit(['\\', '/']).next()?.trim();
    last.to_ascii_lowercase().ends_with(".exe").then(|| stem(last)).filter(|s| !s.is_empty())
}

/// The system's mixer: what [`AppVolume`] reads and sets (Windows' audio sessions; a stand-in in tests).
pub trait Mixer {
    /// The sounds on every output device that is on, as they are now (those that ended left out).
    fn sounds(&mut self) -> Vec<Sound>;
    /// The processes running now.
    fn processes(&mut self) -> Vec<Process>;
    /// The processes with a window that says it is app `id`'s (asked only when no program has its name).
    fn windows_of(&mut self, id: &str) -> Vec<u32>;
    /// Sets the `index`-th of the last [`Mixer::sounds`]: its level (0 to 1) and whether it is muted, each when given.
    fn set(&mut self, index: usize, level: Option<f32>, muted: Option<bool>) -> Result<(), String>;
}

/// The program `id` names, lower case and without `.exe`: `Chrome` → `chrome`, `C:\…\vlc.exe` → `vlc`, a web app
/// installed from Chrome (`Chrome._crx_…`) → `chrome`, Firefox's id → `firefox`. `None` for a store app's id.
pub fn program_of(id: &str) -> Option<String> {
    let id = id.trim();
    if id.is_empty() || id.contains('!') {
        return None;
    }
    let id = id.split_once("._crx_").map_or(id, |(browser, _)| browser);
    // A browser's profile (`Chrome.WRVF…`, `MSEdge.ABC…`): the browser's program.
    if !id.contains(['\\', '/']) {
        if let Some(program) = browser(id.split('.').next().unwrap_or(id)) {
            return Some(program.to_string());
        }
    }
    let last = id.rsplit(['\\', '/']).next().unwrap_or(id).to_ascii_lowercase();
    let stem = last.strip_suffix(".exe").unwrap_or(&last);
    Some(
        match stem {
            // Firefox names itself by a hash of where it is installed; this is the usual one's.
            "308046b0af4a39cb" => "firefox",
            other => other,
        }
        .to_string(),
    )
}

/// The program of a browser's app id (its first dotted part): Chromium's family and their channels.
fn browser(first: &str) -> Option<&'static str> {
    Some(match first.to_ascii_lowercase().as_str() {
        "chrome" | "chromebeta" | "chromedev" | "chromecanary" | "chromium" => "chrome",
        "msedge" | "msedgebeta" | "msedgedev" | "msedgecanary" => "msedge",
        "brave" | "bravebeta" | "bravedev" | "bravenightly" => "brave",
        "vivaldi" | "vivaldisnapshot" => "vivaldi",
        "opera" | "operagx" | "operabeta" | "operadeveloper" => "opera",
        _ => return None,
    })
}

/// A program's file name as [`program_of`] gives it.
fn stem(exe: &str) -> String {
    let exe = exe.rsplit(['\\', '/']).next().unwrap_or(exe).to_ascii_lowercase();
    exe.strip_suffix(".exe").unwrap_or(&exe).to_string()
}

/// A store app's package family (`SpotifyAB.SpotifyMusic_zpdnekdrzrea0`), lower case.
fn family(id: &str) -> String {
    id.trim().split('!').next().unwrap_or_default().to_ascii_lowercase()
}

/// The processes whose sounds are app `id`'s (see the module's notes). `windows` is asked only when no process has
/// the app's package or program.
pub fn app_pids(id: &str, processes: &[Process], windows: impl FnOnce() -> Vec<u32>) -> HashSet<u32> {
    let id = id.trim();
    let mut found: HashSet<u32> = HashSet::new();
    if id.is_empty() {
        return found;
    }
    if id.contains('!') {
        let wanted = family(id);
        found.extend(processes.iter().filter(|p| p.package.as_deref().is_some_and(|k| family(k) == wanted)).map(|p| p.pid));
    } else if let Some(program) = program_of(id) {
        found.extend(processes.iter().filter(|p| stem(&p.exe) == program).map(|p| p.pid));
        // `VideoLAN.VLC`: its last dotted part, when the whole names no program.
        if found.is_empty() {
            if let Some((_, last)) = program.rsplit_once('.').filter(|(_, last)| !last.is_empty()) {
                found.extend(processes.iter().filter(|p| stem(&p.exe) == last).map(|p| p.pid));
            }
        }
    }
    if found.is_empty() {
        let running: HashSet<u32> = processes.iter().map(|p| p.pid).collect();
        found.extend(windows().into_iter().filter(|pid| running.contains(pid)));
    }
    found.remove(&0);
    if found.is_empty() {
        return found;
    }
    // The processes these started, however deep: each link only where the child started after its parent.
    let by_pid: HashMap<u32, &Process> = processes.iter().map(|p| (p.pid, p)).collect();
    let mut children = Vec::new();
    for process in processes {
        let mut at: &Process = process;
        let mut seen = 0;
        while !found.contains(&at.pid) && seen < 64 {
            let Some(&parent) = by_pid.get(&at.parent).filter(|parent| parent.pid != at.pid && parent.pid != 0) else { break };
            let (Some(child_start), Some(parent_start)) = (at.started, parent.started) else { break };
            if parent_start > child_start {
                break;
            }
            at = parent;
            seen += 1;
        }
        if found.contains(&at.pid) {
            children.push(process.pid);
        }
    }
    found.extend(children);
    found
}

/// The app's volume from its sounds: the loudest of those playing (of all, when none plays), muted when all are.
pub fn level_of<'a>(sounds: impl IntoIterator<Item = &'a Sound>) -> Option<Volume> {
    let sounds: Vec<&Sound> = sounds.into_iter().collect();
    let playing: Vec<&Sound> = sounds.iter().copied().filter(|s| s.playing).collect();
    let counted = if playing.is_empty() { sounds } else { playing };
    let loudest = counted.iter().map(|s| s.level).fold(None, |best: Option<f32>, l| Some(best.map_or(l, |b| b.max(l))))?;
    Some(Volume { percent: (loudest * 100.0).round().clamp(0.0, 100.0) as u8, muted: counted.iter().all(|s| s.muted) })
}

/// Reads and sets the playing app's own volume through a [`Mixer`].
pub struct AppVolume<M> {
    pub mixer: M,
    /// Each app's level as last read (by app id): shown while the app has no sound (paused, its audio process ended).
    remembered: HashMap<String, Volume>,
    /// A change asked while the app had no sound: set when its sound is back.
    pending: HashMap<String, (Option<f32>, Option<bool>)>,
}

impl<M: Mixer> AppVolume<M> {
    pub fn new(mixer: M) -> Self {
        Self { mixer, remembered: HashMap::new(), pending: HashMap::new() }
    }

    /// The sounds of app `id` now, with their places in the mixer's list: those of its processes, and those whose
    /// identifier names its program; its live ones, else its expired ones (paused, the session is kept).
    fn sounds_of(&mut self, id: &str) -> Vec<(usize, Sound)> {
        let sounds = self.mixer.sounds();
        if sounds.iter().all(|s| s.pid == 0 && s.program.is_none()) {
            return Vec::new();
        }
        let processes = self.mixer.processes();
        let mixer = &mut self.mixer;
        let pids = app_pids(id, &processes, || mixer.windows_of(id));
        // The app's programs: its id's, and those of the processes found to be its (a window's app, a package's).
        let mut programs: HashSet<String> = processes.iter().filter(|p| pids.contains(&p.pid)).map(|p| stem(&p.exe)).collect();
        programs.extend(program_of(id));
        let mine = |s: &Sound| match (&s.program, s.expired) {
            // An expired session's process may be long gone and its number another's: its program decides when named.
            (Some(program), true) => programs.contains(program),
            (Some(program), false) => (s.pid != 0 && pids.contains(&s.pid)) || programs.contains(program),
            (None, _) => s.pid != 0 && pids.contains(&s.pid),
        };
        let found: Vec<(usize, Sound)> = sounds.into_iter().enumerate().filter(|(_, s)| mine(s)).collect();
        if found.iter().any(|(_, s)| !s.expired) {
            found.into_iter().filter(|(_, s)| !s.expired).collect()
        } else {
            found
        }
    }

    /// App `id`'s volume as the mixer has it now: changes made elsewhere (the system's mixer, the app itself) show at
    /// the next reading. With no sound of it now, its last level read (a paused app); never seen: not found.
    pub fn read(&mut self, id: &str) -> AppSound {
        if let Some((level, muted)) = self.pending.get(id).copied() {
            if !self.sounds_of(id).is_empty() && self.set_now(id, level, muted).is_ok() {
                self.pending.remove(id);
            }
        }
        match level_of(self.sounds_of(id).iter().map(|(_, s)| s)) {
            Some(volume) => {
                if !id.trim().is_empty() {
                    if self.remembered.len() > 64 {
                        self.remembered.clear();
                    }
                    self.remembered.insert(id.to_string(), volume);
                }
                AppSound::Level(volume)
            }
            None => match self.remembered.get(id) {
                Some(v) => AppSound::Level(*v),
                None => AppSound::NotFound,
            },
        }
    }

    /// App `id`'s volume to `percent`, unmuted, on all its sounds. An app without sound is an error: nothing else is
    /// set in its place.
    pub fn set_level(&mut self, id: &str, percent: u8) -> Result<(), String> {
        self.set(id, Some(percent.min(100) as f32 / 100.0), Some(false))
    }

    /// App `id` muted or not, on all its sounds.
    pub fn set_muted(&mut self, id: &str, muted: bool) -> Result<(), String> {
        self.set(id, None, Some(muted))
    }

    fn set(&mut self, id: &str, level: Option<f32>, muted: Option<bool>) -> Result<(), String> {
        // One look at the mixer per change (batch 1216 [16]: three per change, each listing every device's sessions, made
        // a dragged slider fall behind).
        let sounds = self.sounds_of(id);
        if !sounds.is_empty() {
            self.pending.remove(id);
            let done = self.set_these(&sounds, level, muted);
            // What is remembered follows what was set (the next reading says what the mixer has).
            let after: Vec<Sound> = sounds
                .into_iter()
                .map(|(_, mut s)| {
                    s.level = level.unwrap_or(s.level);
                    s.muted = muted.unwrap_or(s.muted);
                    s
                })
                .collect();
            if let (Some(volume), false) = (level_of(after.iter()), id.trim().is_empty()) {
                self.remembered.insert(id.to_string(), volume);
            }
            return done;
        }
        // No sound now, but one seen before (paused): kept, shown at once, set when the sound is back.
        let Some(shown) = self.remembered.get_mut(id) else {
            return Err(format!("no sound of {id} in the mixer")); // i18n: not shown (logged by the media thread)
        };
        if let Some(level) = level {
            shown.percent = (level * 100.0).round().clamp(0.0, 100.0) as u8;
        }
        if let Some(muted) = muted {
            shown.muted = muted;
        }
        let was = self.pending.get(id).copied().unwrap_or((None, None));
        self.pending.insert(id.to_string(), (level.or(was.0), muted.or(was.1)));
        Ok(())
    }

    fn set_now(&mut self, id: &str, level: Option<f32>, muted: Option<bool>) -> Result<(), String> {
        let sounds = self.sounds_of(id);
        if sounds.is_empty() {
            return Err(format!("no sound of {id} in the mixer")); // i18n: not shown (logged by the media thread)
        }
        self.set_these(&sounds, level, muted)
    }

    fn set_these(&mut self, sounds: &[(usize, Sound)], level: Option<f32>, muted: Option<bool>) -> Result<(), String> {
        let mut failed = None;
        for (index, sound) in sounds {
            // Unchanged ones are left alone (an unmute with nothing muted sets nothing).
            let level = level.filter(|l| (l - sound.level).abs() > 0.000_5);
            let muted = muted.filter(|m| *m != sound.muted);
            if level.is_some() || muted.is_some() {
                if let Err(e) = self.mixer.set(*index, level, muted) {
                    failed = Some(e);
                }
            }
        }
        failed.map_or(Ok(()), Err)
    }
}

/// A made-up mixer: its sounds and processes as a test sets them, and what was set.
#[cfg(test)]
#[derive(Default)]
pub struct StandIn {
    pub sounds: Vec<Sound>,
    pub processes: Vec<Process>,
    pub windows: Vec<(String, u32)>,
    pub windows_asked: u32,
}

#[cfg(test)]
impl Mixer for StandIn {
    fn sounds(&mut self) -> Vec<Sound> {
        self.sounds.clone()
    }

    fn processes(&mut self) -> Vec<Process> {
        self.processes.clone()
    }

    fn windows_of(&mut self, id: &str) -> Vec<u32> {
        self.windows_asked += 1;
        self.windows.iter().filter(|(w, _)| w == id).map(|(_, pid)| *pid).collect()
    }

    fn set(&mut self, index: usize, level: Option<f32>, muted: Option<bool>) -> Result<(), String> {
        let sound = self.sounds.get_mut(index).ok_or("no such sound")?; // i18n: not shown
        if let Some(level) = level {
            sound.level = level;
        }
        if let Some(muted) = muted {
            sound.muted = muted;
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) fn process(pid: u32, parent: u32, exe: &str, started: u64) -> Process {
    Process { pid, parent, exe: exe.into(), started: Some(started), package: None }
}

#[cfg(test)]
pub(crate) fn sound(device: &str, pid: u32, level: f32, playing: bool) -> Sound {
    Sound { device: device.into(), pid, level, playing, ..Sound::default() }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A computer with a browser playing from its audio child, VRChat, Discord and the system's sounds.
    fn computer() -> StandIn {
        StandIn {
            processes: vec![
                process(4, 0, "System", 1),
                process(100, 4, "explorer.exe", 10),
                process(200, 100, "chrome.exe", 20),
                // Chrome's audio service: a child, and the one with the sound.
                process(210, 200, "chrome.exe", 21),
                process(300, 100, "VRChat.exe", 30),
                process(400, 100, "Discord.exe", 40),
                process(500, 100, "Spotify.exe", 50),
                // Started by Spotify: a helper of another name.
                process(510, 500, "SpotifyHelper.exe", 51),
            ],
            sounds: vec![
                sound("Speakers", 0, 1.0, true),
                sound("Speakers", 210, 0.6, true),
                sound("Speakers", 300, 0.9, true),
                sound("Headset", 300, 0.8, true),
                sound("Speakers", 400, 0.7, true),
            ],
            ..Default::default()
        }
    }

    #[test]
    fn app_ids_name_their_programs() {
        assert_eq!(program_of("Chrome").as_deref(), Some("chrome"));
        assert_eq!(program_of("MSEdge").as_deref(), Some("msedge"));
        assert_eq!(program_of("Spotify.exe").as_deref(), Some("spotify"));
        assert_eq!(program_of("308046B0AF4A39CB").as_deref(), Some("firefox"));
        assert_eq!(program_of("{6D809377-6AF0-444B-8957-A3773F02200E}\\VideoLAN\\VLC\\vlc.exe").as_deref(), Some("vlc"));
        assert_eq!(program_of("Chrome._crx_agimnkijcaahngcdmfeangaknmldooml").as_deref(), Some("chrome"));
        assert_eq!(program_of("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"), None, "a store app goes by its package");
        assert_eq!(program_of("  "), None);
    }

    /// A browser plays from a child process: its volume is that child's sound, and setting it leaves VRChat, Discord,
    /// the system's sounds and the device alone.
    #[test]
    fn several_processes_of_one_app_are_one_volume() {
        let mut apps = AppVolume::new(computer());
        assert_eq!(apps.read("Chrome"), AppSound::Level(Volume { percent: 60, muted: false }));
        apps.set_level("Chrome", 25).unwrap();
        let sounds = &apps.mixer.sounds;
        assert_eq!(sounds[1].level, 0.25);
        assert_eq!((sounds[0].level, sounds[2].level, sounds[3].level, sounds[4].level), (1.0, 0.9, 0.8, 0.7), "nothing else moved");
        // Its window and its audio child both playing, on two levels: the loudest shows, and both are set.
        apps.mixer.sounds.push(sound("Speakers", 200, 0.4, true));
        assert_eq!(apps.read("Chrome"), AppSound::Level(Volume { percent: 40, muted: false }));
        apps.set_muted("Chrome", true).unwrap();
        assert!(apps.mixer.sounds[1].muted && apps.mixer.sounds[5].muted && !apps.mixer.sounds[2].muted && !apps.mixer.sounds[4].muted);
        assert_eq!(apps.read("Chrome"), AppSound::Level(Volume { percent: 40, muted: true }));
        // Turning it up unmutes it.
        apps.set_level("Chrome", 50).unwrap();
        assert!(!apps.mixer.sounds[1].muted && !apps.mixer.sounds[5].muted);
        assert_eq!(apps.read("Chrome"), AppSound::Level(Volume { percent: 50, muted: false }));
    }

    /// A helper the app started is the app's, whatever it is called; a process whose parent's number was given
    /// again to the app later is not (VRChat started by a launcher that ended).
    #[test]
    fn children_count_and_a_number_given_again_does_not() {
        let mut computer = computer();
        computer.sounds.push(sound("Speakers", 510, 0.3, true));
        // VRChat's launcher (pid 900) ended; its number then went to a Chrome process started after VRChat.
        computer.processes.push(process(900, 200, "chrome.exe", 60));
        computer.processes.push(process(910, 900, "VRChat.exe", 35));
        computer.sounds.push(sound("Headset", 910, 0.9, true));
        let pids = app_pids("Spotify.exe", &computer.processes, Vec::new);
        assert!(pids.contains(&510) && pids.contains(&500));
        let chrome = app_pids("Chrome", &computer.processes, Vec::new);
        assert!(chrome.contains(&900) && !chrome.contains(&910) && !chrome.contains(&300), "{chrome:?}");
        // A start time that cannot be read links nothing.
        let mut unknown = computer.processes.clone();
        unknown.push(Process { pid: 920, parent: 200, exe: "renderer.exe".into(), started: None, package: None });
        assert!(!app_pids("Chrome", &unknown, Vec::new).contains(&920));
    }

    /// The app plays on the headset, not on the default speakers: its sound there is found and set; so is its sound
    /// on another device, each to the same level.
    #[test]
    fn the_app_on_another_device_is_found() {
        let mut computer = computer();
        computer.sounds.push(sound("Quest (Virtual Desktop)", 500, 0.5, true));
        computer.sounds.push(sound("Speakers", 500, 0.2, false));
        let mut apps = AppVolume::new(computer);
        assert_eq!(apps.read("Spotify.exe"), AppSound::Level(Volume { percent: 50, muted: false }), "the one playing counts");
        apps.set_level("Spotify.exe", 70).unwrap();
        assert_eq!((apps.mixer.sounds[5].level, apps.mixer.sounds[6].level), (0.7, 0.7));
        assert_eq!(apps.mixer.sounds[3].level, 0.8, "VRChat's on the headset untouched");
    }

    /// A store app by its package, whatever its program is called.
    #[test]
    fn a_store_app_goes_by_its_package() {
        let mut computer = computer();
        computer.processes.push(Process {
            pid: 600,
            parent: 100,
            exe: "Microsoft.Media.Player.exe".into(),
            started: Some(70),
            package: Some("Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic".into()),
        });
        computer.sounds.push(sound("Speakers", 600, 0.33, true));
        let mut apps = AppVolume::new(computer);
        assert_eq!(apps.read("Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic"), AppSound::Level(Volume { percent: 33, muted: false }));
        assert_eq!(apps.read("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"), AppSound::NotFound);
    }

    /// No sound of the app: not found, and setting sets nothing at all (never the computer's, never another app's).
    #[test]
    fn no_sound_found_sets_nothing() {
        let mut apps = AppVolume::new(computer());
        // Spotify runs but has no sound now; foobar2000 does not run.
        assert_eq!(apps.read("Spotify.exe"), AppSound::NotFound);
        assert_eq!(apps.read("C:\\Program Files\\foobar2000\\foobar2000.exe"), AppSound::NotFound);
        assert_eq!(apps.read(""), AppSound::NotFound);
        let before = apps.mixer.sounds.clone();
        assert!(apps.set_level("Spotify.exe", 10).is_err());
        assert!(apps.set_muted("foobar2000.exe", true).is_err());
        assert_eq!(apps.mixer.sounds, before);
        // Only the system's sounds: nothing to look up.
        let mut quiet = AppVolume::new(StandIn { sounds: vec![sound("Speakers", 0, 1.0, true)], ..computer() });
        assert_eq!(quiet.read("Chrome"), AppSound::NotFound);
    }

    /// Changed in Windows' mixer or in the app: the next reading says so.
    #[test]
    fn a_change_made_elsewhere_shows() {
        let mut apps = AppVolume::new(computer());
        assert_eq!(apps.read("Chrome"), AppSound::Level(Volume { percent: 60, muted: false }));
        apps.mixer.sounds[1].level = 0.15;
        assert_eq!(apps.read("Chrome"), AppSound::Level(Volume { percent: 15, muted: false }));
        apps.mixer.sounds[1].muted = true;
        assert_eq!(apps.read("Chrome"), AppSound::Level(Volume { percent: 15, muted: true }));
        // Its sound ends (a paused tab lets it go): its last level stays shown; then it comes back.
        let kept = apps.mixer.sounds.remove(1);
        assert_eq!(apps.read("Chrome"), AppSound::Level(Volume { percent: 15, muted: true }));
        apps.mixer.sounds.insert(1, kept);
        assert!(matches!(apps.read("Chrome"), AppSound::Level(_)));
    }

    /// What this computer showed on 2026-12-02 (read only): Windows' media session `Chrome`, its sound an active session
    /// of Chrome's audio-service utility process, a child of the browser process; Firefox playing from its main process;
    /// Discord's renderer holding an inactive one. Each found, nothing of the others.
    #[test]
    fn the_recorded_shapes_of_each_browser_are_found() {
        let id = |exe: &str| format!("{{0.0.0.00000000}}.{{5445c8e7-6e11-493f-8104-b1d9a94b9cf4}}|\\Device\\HarddiskVolume3\\Program Files\\X\\{exe}%b{{00000000-0000-0000-0000-000000000000}}");
        let named = |pid: u32, exe: &str, playing: bool| Sound { device: "5".into(), pid, level: 1.0, playing, program: program_in_identifier(&id(exe)), ..Sound::default() };
        let mut processes = vec![process(12944, 1, "explorer.exe", 1), process(55652, 12944, "chrome.exe", 10), process(32996, 55652, "chrome.exe", 20), process(28312, 12944, "firefox.exe", 11), process(63808, 12944, "DiscordCanary.exe", 12), process(64452, 63808, "DiscordCanary.exe", 13)];
        processes.push(process(4572, 1, "svchost.exe", 2));
        let mixer = StandIn {
            processes,
            sounds: vec![named(4572, "svchost.exe", true), named(28312, "firefox.exe", true), named(64452, "DiscordCanary.exe", false), named(32996, "chrome.exe", true), Sound { device: "5".into(), level: 0.87, ..Sound::default() }],
            ..Default::default()
        };
        let mut apps = AppVolume::new(mixer);
        for app in ["Chrome", "Chrome.WRVFHBZA3K7NHSEOOHDFAHVWLU", "308046B0AF4A39CB", "com.squirrel.DiscordCanary.DiscordCanary"] {
            assert!(matches!(apps.read(app), AppSound::Level(_)), "{app}");
        }
        assert_eq!(apps.sounds_of("Chrome").iter().map(|(_, s)| s.pid).collect::<Vec<_>>(), [32996]);
        assert_eq!(apps.sounds_of("308046B0AF4A39CB").iter().map(|(_, s)| s.pid).collect::<Vec<_>>(), [28312]);
        assert_eq!(program_in_identifier(&id("chrome.exe")).as_deref(), Some("chrome"));
        assert_eq!(program_in_identifier("{0.0.0.00000000}.{guid}|#%b{guid}"), None, "the system's sounds name no program");
    }

    /// Each browser's ids, a profile's included, name its program.
    #[test]
    fn browsers_and_their_profiles_name_their_programs() {
        for (id, program) in [("Chrome", "chrome"), ("Chrome.WRVFHBZA3K7NHSEOOHDFAHVWLU", "chrome"), ("ChromeCanary", "chrome"), ("MSEdge", "msedge"), ("MSEdge.ABCDEF", "msedge"), ("Brave", "brave"), ("Brave.XYZ", "brave"), ("Vivaldi.123", "vivaldi"), ("Opera", "opera"), ("OperaGX.1", "opera"), ("Chromium", "chrome"), ("308046B0AF4A39CB", "firefox"), ("com.squirrel.Discord.Discord", "com.squirrel.discord.discord")] {
            assert_eq!(program_of(id).as_deref(), Some(program), "{id}");
        }
    }

    /// The nominal case of round 5: YouTube paused in Chrome. Chrome closes its stream (its session expired) and may end
    /// its audio process (no session at all): the volume still shows its last level, a change is kept and set once the
    /// video plays again, and nothing else moves meanwhile.
    #[test]
    fn a_paused_browser_keeps_its_volume() {
        let mut apps = AppVolume::new(computer());
        assert_eq!(apps.read("Chrome"), AppSound::Level(Volume { percent: 60, muted: false }));
        // Paused: the session expired, still listed.
        apps.mixer.sounds[1].expired = true;
        apps.mixer.sounds[1].playing = false;
        apps.mixer.sounds[1].program = Some("chrome".into());
        assert_eq!(apps.read("Chrome"), AppSound::Level(Volume { percent: 60, muted: false }), "an expired session of the app still counts");
        apps.set_level("Chrome", 40).unwrap();
        assert_eq!(apps.mixer.sounds[1].level, 0.4, "its kept volume is set");
        // The audio process ended: no session at all; the level stays shown, a change waits.
        let expired = apps.mixer.sounds.remove(1);
        apps.mixer.processes.retain(|p| p.pid != 210);
        assert_eq!(apps.read("Chrome"), AppSound::Level(Volume { percent: 40, muted: false }));
        let others = apps.mixer.sounds.clone();
        apps.set_level("Chrome", 20).unwrap();
        apps.set_muted("Chrome", true).unwrap();
        assert_eq!(apps.mixer.sounds, others, "nothing else is set in its place");
        assert_eq!(apps.read("Chrome"), AppSound::Level(Volume { percent: 20, muted: true }), "shown at once");
        // Playing again, from a new audio process: the change waiting is set on it.
        apps.mixer.processes.push(process(230, 200, "chrome.exe", 90));
        apps.mixer.sounds.push(Sound { device: "Speakers".into(), pid: 230, level: 1.0, playing: true, program: Some("chrome".into()), ..Sound::default() });
        assert_eq!(apps.read("Chrome"), AppSound::Level(Volume { percent: 20, muted: true }));
        let back = apps.mixer.sounds.last().unwrap();
        assert!((back.level - 0.2).abs() < 0.001 && back.muted);
        let _ = expired;
        // An expired session whose process number is now another app's is not Chrome's.
        apps.mixer.sounds.push(Sound { device: "Speakers".into(), pid: 300, level: 0.5, expired: true, program: Some("chrome".into()), ..Sound::default() });
        apps.mixer.sounds.push(Sound { device: "Speakers".into(), pid: 210, level: 0.5, expired: true, program: Some("vrchat".into()), ..Sound::default() });
        assert!(apps.sounds_of("Chrome").iter().all(|(_, s)| !s.expired), "a live one wins over the expired ones");
    }

    /// A store app's sound named by its package, and Windows' Media Player: found by package; never seen, still not found.
    #[test]
    fn packaged_players_are_found_and_unknown_ones_are_not() {
        let mut computer = computer();
        computer.processes.push(Process { pid: 800, parent: 100, exe: "Spotify.exe".into(), started: Some(90), package: Some("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify".into()) });
        computer.processes.push(Process { pid: 810, parent: 800, exe: "Spotify.exe".into(), started: Some(91), package: Some("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify".into()) });
        computer.sounds.push(Sound { device: "Speakers".into(), pid: 810, level: 0.5, playing: true, program: Some("spotify".into()), ..Sound::default() });
        let mut apps = AppVolume::new(computer);
        assert_eq!(apps.read("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"), AppSound::Level(Volume { percent: 50, muted: false }));
        assert_eq!(apps.read("Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic"), AppSound::NotFound, "Media Player not running: not found, nothing remembered");
        assert!(apps.set_level("Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic", 10).is_err());
    }

    /// An app id no program has: the processes whose windows carry it, asked only then.
    #[test]
    fn windows_name_an_app_no_program_is_called() {
        let mut computer = computer();
        computer.processes.push(process(700, 100, "player64.exe", 80));
        computer.processes.push(process(710, 700, "audiohost.exe", 81));
        computer.sounds.push(sound("Speakers", 710, 0.45, true));
        computer.windows = vec![("Example.Player".into(), 700), ("Example.Player".into(), 99_999)];
        let mut apps = AppVolume::new(computer);
        assert_eq!(apps.read("Example.Player"), AppSound::Level(Volume { percent: 45, muted: false }));
        assert_eq!(apps.mixer.windows_asked, 1);
        apps.read("Chrome");
        assert_eq!(apps.mixer.windows_asked, 1, "a program's name needs no windows");
    }
}
