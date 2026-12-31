//! How Home's "Play in VR" / "Play in Desktop" start VRChat: the launch options (REQUEST10's performance set, each one
//! visible and editable in settings) and the command line, as pure functions. Starting the process is the desktop's
//! (`controller/launcher.rs`): through Steam (`steam.exe -applaunch 438100 …`), as a person does, so that Easy Anti-Cheat
//! starts as ever.
//!
//! VRChat's documented options (docs.vrchat.com/docs/launch-options): `--no-vr`, `--fps=N`, `--process-priority=N` and
//! `--main-thread-priority=N` (-2 idle … 2 high; VRChat warns to use them with care), `--enable-hw-video-decoding`.
//! `-screen-width`, `-screen-height`, `-screen-fullscreen` are Unity's own player options (the desktop window's size).
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub use crate::launcher::LaunchMode;

/// Whether this computer plays in VR through SteamVR, as a PC does. A Mac does not: VRChat there runs through Obelisk
/// ([`crate::obelisk`]), and whether it can be played in a headset is asked of [`crate::mac_vr::MacVr::plays`].
pub const VR_HERE: bool = crate::here::HERE.play_vr;

/// Whether VRChats run side by side on this computer, each on its own profile. On a Mac the engine runs one game at a
/// time: the profile is chosen for that one, and the others wait until it was quit.
pub const SEVERAL_HERE: bool = crate::here::HERE.several_games;

/// Steam's id of VRChat.
pub const STEAM_APP: &str = "438100";

/// The profiles map with its numbers read from text keys. JSON writes a map's keys as text, and a message that is read
/// in two steps (a tagged one, as the service's are for the window and the overlay) hands those keys over as text:
/// read plainly as numbers they are refused ("invalid type: string \"0\", expected u32"), which ended the overlay and
/// the window at every start once a profile had been seen (0.3.6). A key that is not a profile's number is dropped.
mod profile_keys {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use std::collections::BTreeMap;

    pub fn serialize<S: Serializer>(map: &BTreeMap<u32, String>, to: S) -> Result<S::Ok, S::Error> {
        map.iter().map(|(profile, account)| (profile.to_string(), account)).collect::<BTreeMap<_, _>>().serialize(to)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<BTreeMap<u32, String>, D::Error> {
        let read = BTreeMap::<String, String>::deserialize(from)?;
        Ok(read.into_iter().filter_map(|(profile, account)| Some((profile.trim().parse().ok()?, account))).collect())
    }
}

/// How VRChat decodes the videos of worlds (`--enable-hw-video-decoding`, `--disable-hw-video-decoding`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoDecoding {
    /// By the graphics card.
    Hardware,
    /// By the processor.
    Software,
}

/// One VRChat profile's own launch options, as Home's Options sets them: VRChat's documented options
/// (docs.vrchat.com/docs/launch-options, as read on 2026-11-29) and Unity's window options it lists, each left to its
/// default (`None`, off) until chosen, and the free "Extra arguments". What Orbiters sets itself is never here: the mode
/// (`--no-vr`, by the Play button pressed), the profile (`--profile=N`, Home's choice), the instance's link, and VRChat's
/// OSC ports (`--osc`: the ones Orbiters talks with). Those of the performance set ([`LaunchSettings::performance`]) are
/// that set's values while none is chosen here.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LaunchOptions {
    /// `-screen-width N`, `-screen-height N`, `-screen-fullscreen 0|1`: Unity's window. Any of them chosen replaces the
    /// tiny window in VR and the window a Desktop start gives back.
    pub screen_width: Option<u32>,
    pub screen_height: Option<u32>,
    pub fullscreen: Option<bool>,
    /// `-monitor N`: the screen it opens on, from 1.
    pub monitor: Option<u32>,
    /// `--fps=N`.
    pub fps: Option<u32>,
    /// `--process-priority=N`, `--main-thread-priority=N`: -2 to 2.
    pub process_priority: Option<i8>,
    pub main_thread_priority: Option<i8>,
    /// `--affinity=HEX`: the processor threads it runs on, as a bit mask.
    pub affinity: Option<String>,
    pub video_decoding: Option<VideoDecoding>,
    /// `--enable-amd-stutter-workaround`.
    pub amd_stutter_workaround: bool,
    /// `--enable-debug-gui`, `--enable-sdk-log-levels`, `--enable-udon-debug-logging`, `--watch-worlds`, `--watch-avatars`,
    /// `--enforce-world-server-checks`.
    pub debug_gui: bool,
    pub sdk_log_levels: bool,
    pub udon_debug_logging: bool,
    pub watch_worlds: bool,
    pub watch_avatars: bool,
    pub enforce_world_server_checks: bool,
    /// `--midi=NAME`: part of a MIDI device's name.
    pub midi: Option<String>,
    /// `--ignore-trackers=A,B`: the serial numbers of trackers to ignore, as typed (comma separated; spaces sent as `%20`).
    pub ignore_trackers: Option<String>,
    /// `--skip-registry-install`.
    pub skip_registry_install: bool,
    /// Anything else, as typed ([`extra_arguments`]).
    pub extra: String,
}

impl LaunchOptions {
    /// Whether one of Unity's window options is chosen.
    pub fn sets_window(&self) -> bool {
        self.screen_width.is_some() || self.screen_height.is_some() || self.fullscreen.is_some()
    }

    /// Whether anything differs from the defaults (Home's Options button shows a dot).
    pub fn changed(&self) -> bool {
        *self != Self::default()
    }

    /// What is wrong with a value chosen, the first one; none when every one can be given to VRChat.
    pub fn problem(&self) -> Option<Problem> {
        let out = |v: Option<u32>, range: std::ops::RangeInclusive<u32>| v.is_some_and(|v| !range.contains(&v));
        if out(self.screen_width, SCREEN) {
            return Some(Problem::Range(Field::ScreenWidth));
        }
        if out(self.screen_height, SCREEN) {
            return Some(Problem::Range(Field::ScreenHeight));
        }
        if out(self.monitor, MONITORS) {
            return Some(Problem::Range(Field::Monitor));
        }
        if out(self.fps, FPS) {
            return Some(Problem::Range(Field::Fps));
        }
        if [self.process_priority, self.main_thread_priority].iter().any(|p| p.is_some_and(|p| !(-2..=2).contains(&p))) {
            return Some(Problem::Range(Field::Priority));
        }
        if self.affinity.as_deref().is_some_and(|a| affinity(a).is_none()) {
            return Some(Problem::Affinity);
        }
        if self.midi.as_deref().is_some_and(|m| midi(m).is_none()) {
            return Some(Problem::Midi);
        }
        if self.ignore_trackers.as_deref().is_some_and(|t| trackers(t).is_none()) {
            return Some(Problem::Trackers);
        }
        extra_arguments(&self.extra).err().map(Problem::Extra)
    }
}

/// Unity's window sizes, the screens, the frame caps that are taken.
pub const SCREEN: std::ops::RangeInclusive<u32> = 64..=16384;
pub const MONITORS: std::ops::RangeInclusive<u32> = 1..=16;
pub const FPS: std::ops::RangeInclusive<u32> = 10..=1000;
/// The frame rates a Mac's settings offer, those its screen can show ([`mac_fps`]).
pub const MAC_FPS: [(u32, &str); 4] = [(30, "30"), (60, "60"), (90, "90"), (120, "120")]; // i18n: not shown (numbers)
/// Those a screen of `hz` shows, the lowest always.
pub fn mac_fps(hz: u32) -> impl Iterator<Item = (u32, &'static str)> {
    MAC_FPS.into_iter().filter(move |(fps, _)| *fps == MAC_FPS[0].0 || *fps <= hz)
}

/// A field of [`LaunchOptions`] whose value is out of its range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    ScreenWidth,
    ScreenHeight,
    Monitor,
    Fps,
    Priority,
}

/// Why options cannot be given as they are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    Range(Field),
    /// Not a mask of hexadecimal digits (1 to 16 of them, not all zero).
    Affinity,
    /// Empty, or with characters VRChat's command line would split or misread.
    Midi,
    Trackers,
    Extra(ExtraProblem),
}

/// What is wrong in the "Extra arguments" text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExtraProblem {
    /// A quote opened and not closed.
    Unclosed,
    /// An argument with a space in it: Steam passes VRChat a command line it splits at spaces.
    Space(String),
    /// A character that has no place on that line (quotes inside a word, `&`, `|`, `<`, `>`, `^`, `"`…).
    Character(String),
    /// One that Orbiters sets itself: the mode, the profile, the OSC ports, an instance's link.
    Managed(String),
    /// One that a control of the Options sets: chosen there, so that it is never given twice.
    Covered(String),
}

/// The characters an argument may have: what VRChat's and Unity's options are written with, and nothing a command line
/// rebuilt by Steam could take for something else.
fn plain(arg: &str) -> bool {
    !arg.is_empty() && arg.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_=.,:/+%#@()[]{}*!?~$".contains(&b))
}

fn affinity(mask: &str) -> Option<String> {
    let mask = mask.trim();
    let mask = mask.strip_prefix("0x").or_else(|| mask.strip_prefix("0X")).unwrap_or(mask);
    (!mask.is_empty() && mask.len() <= 16 && mask.bytes().all(|b| b.is_ascii_hexdigit()) && mask.bytes().any(|b| b != b'0')).then(|| mask.to_ascii_uppercase())
}

fn midi(name: &str) -> Option<String> {
    let name = name.trim();
    (name.len() <= 64 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)) && !name.is_empty()).then(|| name.to_string())
}

/// The serial numbers as VRChat takes them: comma separated, a space inside one as `%20` (as its documentation says).
fn trackers(list: &str) -> Option<String> {
    let serials: Vec<String> = list.split(',').map(str::trim).filter(|s| !s.is_empty()).map(|s| s.split_whitespace().collect::<Vec<_>>().join("%20")).collect();
    (!serials.is_empty() && serials.iter().all(|s| s.len() <= 64 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.%".contains(&b)))).then(|| serials.join(","))
}

/// The options Orbiters gives VRChat itself, or that are part of how it starts it: never typed.
fn managed(arg: &str) -> bool {
    let name = arg.split('=').next().unwrap_or(arg);
    matches!(name, "--no-vr" | "--profile" | "--osc") || arg.contains("://")
}

/// The options a control of [`LaunchOptions`] (or the performance set) gives.
fn covered(arg: &str) -> bool {
    let name = arg.split('=').next().unwrap_or(arg);
    matches!(
        name,
        "-screen-width"
            | "-screen-height"
            | "-screen-fullscreen"
            | "-monitor"
            | "--fps"
            | "--process-priority"
            | "--main-thread-priority"
            | "--affinity"
            | "--enable-hw-video-decoding"
            | "--disable-hw-video-decoding"
            | "--enable-amd-stutter-workaround"
            | "--enable-debug-gui"
            | "--enable-sdk-log-levels"
            | "--enable-udon-debug-logging"
            | "--watch-worlds"
            | "--watch-avatars"
            | "--enforce-world-server-checks"
            | "--midi"
            | "--ignore-trackers"
            | "--skip-registry-install"
    )
}

/// The "Extra arguments" text as the arguments it gives: split at spaces; a word in quotes (`"--x=1"`, `'--x=1'`) is the word,
/// and a quoted text with a space in it is refused, as is any character a command line rebuilt by Steam could misread, an
/// option Orbiters sets itself and one a control of the Options sets.
pub fn extra_arguments(text: &str) -> Result<Vec<String>, ExtraProblem> {
    let mut words = Vec::new();
    let mut chars = text.chars().peekable();
    loop {
        while chars.next_if(|c| c.is_whitespace()).is_some() {}
        let Some(&first) = chars.peek() else { break };
        let word: String = if first == '"' || first == '\'' {
            chars.next();
            let mut inside = String::new();
            loop {
                match chars.next() {
                    None => return Err(ExtraProblem::Unclosed),
                    Some(c) if c == first => break,
                    Some(c) => inside.push(c),
                }
            }
            if inside.chars().any(char::is_whitespace) {
                return Err(ExtraProblem::Space(inside));
            }
            // A quote must end the word.
            if chars.peek().is_some_and(|c| !c.is_whitespace()) {
                let rest: String = std::iter::from_fn(|| chars.next_if(|c| !c.is_whitespace())).collect();
                return Err(ExtraProblem::Character(format!("{first}{inside}{first}{rest}")));
            }
            inside
        } else {
            std::iter::from_fn(|| chars.next_if(|c| !c.is_whitespace())).collect()
        };
        if word.is_empty() {
            continue;
        }
        if !plain(&word) {
            return Err(ExtraProblem::Character(word));
        }
        if managed(&word) {
            return Err(ExtraProblem::Managed(word));
        }
        if covered(&word) {
            return Err(ExtraProblem::Covered(word));
        }
        words.push(word);
    }
    Ok(words)
}

/// A command line as it would be typed: each argument as it is, in double quotes where it has a space (none that Orbiters
/// gives has one; the line shown is VRChat's, word for word).
pub fn command_line(args: &[String]) -> String {
    args.iter().map(|a| if a.is_empty() || a.chars().any(|c| c.is_whitespace() || c == '"') { format!("\"{}\"", a.replace('"', "\\\"")) } else { a.clone() }).collect::<Vec<_>>().join(" ")
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LaunchSettings {
    /// The one switch: "Performance launch options" (on by default). Off: VRChat starts with none of the options below.
    pub performance: bool,
    /// `--process-priority=N`: 1 is "above normal". 2 (high) can starve SteamVR and Virtual Desktop and make the
    /// headset's picture stutter, so it is not offered above 1 by default.
    pub process_priority: i8,
    /// `--main-thread-priority=N`: VRChat's Unity main thread, the same scale.
    pub main_thread_priority: i8,
    /// `--fps=N`: the frame cap. In VR the headset's refresh paces the frames; the cap counts on the desktop.
    pub fps: u32,
    /// `--enable-hw-video-decoding`: videos decoded by the graphics card instead of the processor.
    pub hw_video_decoding: bool,
    /// In VR only: a tiny desktop window (`-screen-width 100 -screen-height 100 -screen-fullscreen 0`), so the mirror on
    /// the monitor costs almost nothing. Never in Desktop mode, where that window is the game.
    pub small_window_in_vr: bool,
    /// That window's size.
    pub window_width: u32,
    pub window_height: u32,
    /// The mode last played (what the page lights first).
    pub last_mode: LaunchMode,
    /// VRChat's own saved desktop window, as it was before the last Play in VR left the tiny one as VRChat's saved size:
    /// what Play in Desktop asks for then (not a setting; written by Play).
    pub desktop_window: Option<SavedWindow>,
    /// VRChat's profiles used on this computer and the account last seen signed in on each (from VRChat's logs), so
    /// Home's profile choice says whose each one is (REQUEST15 7a; not a setting, written as they are seen).
    #[serde(with = "profile_keys")]
    pub profiles: std::collections::BTreeMap<u32, String>,
    /// On a Mac: the share of the display's drawing resolution, per side, Home's Play has VRChat draw at (25 to 100, 100
    /// being the panel's real pixels; macOS scales the picture to the screen). Not used elsewhere.
    pub mac_render_percent: u32,
    /// The default that was when these were saved: a file that says none was saved while it was 58 %, and its 58 was that
    /// default as far as can be told (not a setting).
    pub mac_render_default: u32,
    /// On a Mac: the most frames a second VRChat makes on the desktop (`--fps=N`, one of [`MAC_FPS`]); 0 leaves it to VRChat.
    pub mac_fps: u32,
    /// On a Mac: Home offers VR where the engine does (experimental, off by default: [`crate::mac_vr`]).
    pub mac_vr: bool,
    /// How the picture gets to the headset there; `None` until the person was asked (then the cable, as before there was a choice).
    pub mac_vr_link: Option<crate::mac_vr::Link>,
    /// How clear the picture in the headset is there.
    pub mac_vr_quality: crate::mac_vr::Quality,
    /// The headset can reach this Mac while no game runs, and has Home there ([`crate::mac_vr::MacVr::wants_lobby`]): it opens a port, so off until the person turns it on.
    pub mac_vr_lobby: bool,
    /// Home's Options, per VRChat profile, those that differ from the defaults alone, by profile. A list, not a map: a
    /// window's change of it replaces it whole (`Settings::patched` changes the keys a map already has, and adds none).
    pub options: Vec<ProfileOptions>,
}

/// One profile's [`LaunchOptions`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProfileOptions {
    pub profile: u32,
    pub options: LaunchOptions,
}

impl LaunchSettings {
    /// The mode of a start nobody chose one for (Join on a friend, an invite's place): the one last played; on a Mac whose VR is off, the desktop, whatever was
    /// kept from before or from another computer.
    pub fn mode_again(&self) -> LaunchMode {
        if crate::here::HERE.play_vr || self.mac_vr { self.last_mode } else { LaunchMode::Desktop }
    }
}

impl Default for LaunchSettings {
    fn default() -> Self {
        Self {
            performance: true,
            process_priority: 1,
            main_thread_priority: 1,
            fps: 90,
            hw_video_decoding: true,
            small_window_in_vr: true,
            window_width: 100,
            window_height: 100,
            last_mode: LaunchMode::Vr,
            desktop_window: None,
            profiles: std::collections::BTreeMap::new(),
            mac_render_percent: crate::obelisk::DEFAULT_RENDER_PERCENT,
            mac_render_default: crate::obelisk::DEFAULT_RENDER_PERCENT,
            mac_fps: 0,
            mac_vr: false,
            mac_vr_link: None,
            mac_vr_quality: Default::default(),
            mac_vr_lobby: false,
            options: Vec::new(),
        }
    }
}

impl LaunchSettings {
    /// The options as VRChat takes them, in this mode, on the default profile.
    pub fn options(&self, mode: LaunchMode) -> Vec<String> {
        self.options_on(mode, 0)
    }

    /// Home's Options of `profile` (the defaults when none were chosen).
    pub fn chosen(&self, profile: u32) -> LaunchOptions {
        self.options.iter().find(|o| o.profile == profile).map(|o| o.options.clone()).unwrap_or_default()
    }

    /// `profile`'s Options set to `options`: kept only while something differs from the defaults, in the order of the profiles.
    pub fn choose(&mut self, profile: u32, options: LaunchOptions) {
        self.options.retain(|o| o.profile != profile);
        if options.changed() {
            self.options.push(ProfileOptions { profile, options });
            self.options.sort_by_key(|o| o.profile);
        }
    }

    /// Whether a VR start on `profile` asks for the tiny desktop window: the performance set's, while its Options choose no
    /// window of their own.
    pub fn tiny_window_on(&self, profile: u32) -> bool {
        self.performance && self.small_window_in_vr && !self.chosen(profile).sets_window()
    }

    /// The options as VRChat takes them, in this mode, on `profile`: the performance set's (or the value Options chose in
    /// their place), then the other Options, then their extra arguments. A value out of its range adds nothing.
    pub fn options_on(&self, mode: LaunchMode, profile: u32) -> Vec<String> {
        let o = self.chosen(profile);
        let perf = self.performance;
        let mut out = Vec::new();
        let priority = |p: i8| (-2..=2).contains(&p).then_some(p);
        if let Some(p) = o.process_priority.and_then(priority).or(perf.then(|| self.process_priority.clamp(-2, 2))) {
            out.push(format!("--process-priority={p}"));
        }
        if let Some(p) = o.main_thread_priority.and_then(priority).or(perf.then(|| self.main_thread_priority.clamp(-2, 2))) {
            out.push(format!("--main-thread-priority={p}"));
        }
        let fps = o.fps.filter(|f| FPS.contains(f)).or((perf && self.fps > 0).then(|| self.fps.clamp(*FPS.start(), *FPS.end())));
        if let Some(fps) = fps {
            out.push(format!("--fps={fps}"));
        }
        match o.video_decoding {
            Some(VideoDecoding::Hardware) => out.push("--enable-hw-video-decoding".into()),
            Some(VideoDecoding::Software) => out.push("--disable-hw-video-decoding".into()),
            None if perf && self.hw_video_decoding => out.push("--enable-hw-video-decoding".into()),
            None => {}
        }
        if o.sets_window() {
            let size = |v: Option<u32>| v.filter(|v| SCREEN.contains(v));
            for (k, v) in [("-screen-width", size(o.screen_width)), ("-screen-height", size(o.screen_height))] {
                if let Some(v) = v {
                    out.push(k.into());
                    out.push(v.to_string());
                }
            }
            if let Some(full) = o.fullscreen {
                out.push("-screen-fullscreen".into());
                out.push(if full { "1" } else { "0" }.into());
            }
        } else if mode == LaunchMode::Vr && self.tiny_window_on(profile) {
            for (k, v) in [("-screen-width", self.window_width.clamp(64, 8192)), ("-screen-height", self.window_height.clamp(64, 8192))] {
                out.push(k.into());
                out.push(v.to_string());
            }
            out.push("-screen-fullscreen".into());
            out.push("0".into());
        }
        if let Some(m) = o.monitor.filter(|m| MONITORS.contains(m)) {
            out.push("-monitor".into());
            out.push(m.to_string());
        }
        if let Some(mask) = o.affinity.as_deref().and_then(affinity) {
            out.push(format!("--affinity={mask}"));
        }
        let flags = [
            (o.amd_stutter_workaround, "--enable-amd-stutter-workaround"),
            (o.debug_gui, "--enable-debug-gui"),
            (o.sdk_log_levels, "--enable-sdk-log-levels"),
            (o.udon_debug_logging, "--enable-udon-debug-logging"),
            (o.watch_worlds, "--watch-worlds"),
            (o.watch_avatars, "--watch-avatars"),
            (o.enforce_world_server_checks, "--enforce-world-server-checks"),
        ];
        out.extend(flags.into_iter().filter(|(on, _)| *on).map(|(_, flag)| flag.to_string()));
        if let Some(name) = o.midi.as_deref().and_then(midi) {
            out.push(format!("--midi={name}"));
        }
        if let Some(list) = o.ignore_trackers.as_deref().and_then(trackers) {
            out.push(format!("--ignore-trackers={list}"));
        }
        if o.skip_registry_install {
            out.push("--skip-registry-install".into());
        }
        // Only a text that reads whole: one that does not gives nothing rather than half of it.
        out.extend(extra_arguments(&o.extra).unwrap_or_default());
        out
    }
}

/// Unity's saved window: its size and `Fullscreen mode` (0 exclusive, 1 full-screen window, 2 maximised, 3 windowed).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedWindow {
    pub width: u32,
    pub height: u32,
    pub mode: u32,
}

impl SavedWindow {
    /// A window someone plays in, not the tiny one Play in VR asks for.
    pub fn normal(&self) -> bool {
        self.width >= 640 && self.height >= 480
    }
}

/// What a Desktop start adds so that it never opens in the tiny window a VR start left as VRChat's saved size: nothing
/// while the saved window is a normal one; else the window kept before the VR start, or 1280 x 720 in a window.
pub fn desktop_window(saved: Option<SavedWindow>, kept: Option<SavedWindow>) -> Vec<String> {
    if saved.is_none_or(|w| w.normal()) {
        return Vec::new();
    }
    let w = kept.filter(SavedWindow::normal).unwrap_or(SavedWindow { width: 1280, height: 720, mode: 3 });
    // Unity's modes: 0 exclusive and 1 full-screen window are full screen; 2 maximised and 3 windowed are windows (a
    // maximised one comes back as a window of its size, never as full screen).
    let fullscreen = if matches!(w.mode, 2 | 3) { "0" } else { "1" };
    ["-screen-width".to_string(), w.width.to_string(), "-screen-height".into(), w.height.to_string(), "-screen-fullscreen".into(), fullscreen.into()].into()
}

/// An instance id as VRChat writes it after the world's id: a name of letters and digits, then `~tag` or `~tag(value)`
/// parts (`77505~group(grp_…)~groupAccessType(public)~region(eu)`, `1~private(usr_…)~canRequestInvite~nonce(…)`). Nothing
/// else: no space, quote, `&`, `%`, `:` or `?` can reach VRChat's link pipe, its launch link or `launch.exe`'s command line.
pub fn is_instance_id(instance: &str) -> bool {
    if instance.is_empty() || instance.len() > 512 {
        return false;
    }
    let mut parts = instance.split('~');
    let name = parts.next().unwrap_or_default();
    let tag = |t: &str| !t.is_empty() && t.len() <= 32 && t.bytes().all(|b| b.is_ascii_alphabetic());
    let value = |v: &str| !v.is_empty() && v.len() <= 128 && v.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b));
    !name.is_empty()
        && name.len() <= 64
        && name.bytes().all(|b| b.is_ascii_alphanumeric())
        && parts.all(|p| match p.split_once('(') {
            None => tag(p),
            Some((t, rest)) => tag(t) && rest.strip_suffix(')').is_some_and(value),
        })
}

/// A world and instance that may be handed to VRChat: both of VRChat's own grammar.
pub fn is_destination(world: &str, instance: &str) -> bool {
    crate::vrchat_log::is_world_id(world) && is_instance_id(instance)
}

/// VRChat's launch link of an instance, as its website writes it.
pub fn link(world: &str, instance: &str) -> String {
    format!("vrchat://launch?ref=orbiters.cc&id={world}:{instance}")
}

/// Whether `name` is an instance's short name as VRChat gives it (`shortName`, else `secureName`: `02u7yz8j`, `7eavhhng`):
/// letters and digits only, so that nothing of it can become another part of a link or a command line.
pub fn is_short_name(name: &str) -> bool {
    (1..=64).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// [`link`] with the instance's short name (`&shortName=`), as VRChat's website and VRCX write the link of an instance that is
/// not public (2026-12-02: a running VRChat handed a bare link to a new Friends+ instance made through the API asked VRChat to
/// create it again, got another one back, logged "Attempted to change instance ID for an existing instance … Bad response data"
/// and only opened the world's page). A short name outside VRChat's own shape is left out.
pub fn link_with(world: &str, instance: &str, short: Option<&str>) -> String {
    match short.filter(|s| is_short_name(s)) {
        Some(short) => format!("{}&shortName={short}", link(world, instance)),
        None => link(world, instance),
    }
}

/// What follows `steam.exe -applaunch 438100`: the mode, the options, then the destination's link when there is one.
/// Desktop mode is `--no-vr`; VR mode names nothing (VRChat starts in VR with SteamVR).
pub fn arguments(mode: LaunchMode, settings: &LaunchSettings, destination: Option<(&str, &str)>) -> Vec<String> {
    arguments_of(mode, settings, 0, destination)
}

/// [`arguments`] with the Options of `profile`.
fn arguments_of(mode: LaunchMode, settings: &LaunchSettings, profile: u32, destination: Option<(&str, &str)>) -> Vec<String> {
    let mut out = Vec::new();
    if mode == LaunchMode::Desktop {
        out.push("--no-vr".to_string());
    }
    out.extend(settings.options_on(mode, profile));
    if let Some((world, instance)) = destination {
        // Only what an instance is made of (its number and tags): no space, quote or link character can become an
        // option of its own on the command line Steam builds again.
        if is_destination(world, instance) {
            out.push(link(world, instance));
        }
    }
    out
}

/// A start on a VRChat profile (Home's Play with its profile choice, REQUEST15 7a) and, with Home's Where (REQUEST20 2),
/// into a destination: the mode and the options as [`arguments`], then `window` (what a Desktop start adds, see
/// [`desktop_window`]), then `--profile=N` ([`profile_arg`]), and the destination's link last, as [`arguments`] puts it.
/// A destination that is not of VRChat's own grammar ([`is_destination`]) adds nothing. The Options are `profile`'s; a window
/// they choose replaces `window`.
pub fn arguments_on(mode: LaunchMode, settings: &LaunchSettings, window: Vec<String>, profile: u32, destination: Option<(&str, &str)>) -> Vec<String> {
    let mut out = arguments_of(mode, settings, profile, None);
    if !settings.chosen(profile).sets_window() {
        out.extend(window);
    }
    out.extend(profile_arg(profile));
    if let Some((world, instance)) = destination {
        if is_destination(world, instance) {
            out.push(link(world, instance));
        }
    }
    out
}

/// The highest profile VRChat's main start is made on, whoever makes it: Home's choice, its arguments and the add-on's main
/// session (a person keeps a few accounts). Its side sessions have a range of their own (to 99: their OSC ports).
pub const PROFILE_MAX: u32 = 15;

/// `profile` as one the main start is made on: none other is turned into another one, whose account it is not.
pub fn main_profile(profile: u64) -> Option<u32> {
    u32::try_from(profile).ok().filter(|profile| *profile <= PROFILE_MAX)
}

/// What a start on `profile` adds: `--profile=N`, none for the default profile 0 (VRChat's own start without it).
pub fn profile_arg(profile: u32) -> Option<String> {
    (profile != 0).then(|| format!("--profile={}", profile.min(PROFILE_MAX)))
}

/// Whether `arg` is one [`profile_arg`] makes, of a profile other than the default: `--profile=1` to `--profile=15`.
pub fn is_profile_arg(arg: &str) -> bool {
    (1..=PROFILE_MAX).any(|profile| profile_arg(profile).as_deref() == Some(arg))
}

/// Whether anyone may be handed the link of `instance`: a public instance, a group's public one. Told by what it is made of
/// (a kind VRChat adds later is private until it is known here).
pub fn is_public_instance(instance: &str) -> bool {
    use crate::launcher::InstanceAccess;
    let known = |tag: &str| tag == "ageGate" || tag == "groupAccessType(public)" || ["region(", "group("].iter().any(|of| tag.starts_with(of));
    is_instance_id(instance)
        && instance.split('~').skip(1).all(known)
        && matches!(crate::launcher_feed::access(instance).0, InstanceAccess::Public | InstanceAccess::GroupPublic)
}

/// The instance the link in `args` goes to, as [`link`] writes it: its world and its instance.
pub fn destination_of(args: &[String]) -> Option<(&str, &str)> {
    args.iter().rev().find_map(|arg| {
        let (world, rest) = arg.strip_prefix("vrchat://launch?ref=orbiters.cc&id=")?.split_once(':')?;
        Some((world, rest.split('&').next().unwrap_or(rest)))
    })
}

/// Where a destination would go, for [`way`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum To<'a> {
    /// A VRChat that is about to be started; whether this computer uses several VRChat profiles ([`several`]).
    Start { several: bool },
    /// A VRChat that runs; the same, and the account (its user id) its own log proves is the one signed in on it now.
    Running { several: bool, proven: Option<&'a str> },
}

/// How a destination goes to a VRChat, by whose each is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// With the start, or to the VRChat that runs.
    Direct,
    /// VRChat is started without it; it is delivered once that very VRChat's own log proves the account it is for.
    AfterProof,
    /// Not: the game's account is not known.
    UnknownAccount,
    /// Not: the game's account is not the one it is for.
    OtherAccount,
    /// Not: whom it is for is not known.
    NoOwner,
}

/// The one rule for giving VRChat a destination, on every computer and for every way there is (a start, a start made again, a
/// game that runs). A public one goes anywhere. A `private` one (an instance not everyone may enter, an invite, one made for
/// the account), of the account `owner`, goes with a start and to the game that runs where VRChat has a single profile, as it
/// always did. On a computer with several, never with a start: VRChat starts without it and it is delivered once its account is
/// proven; and to a game that runs only while that game's account is proven to be its own.
pub fn way(private: bool, owner: Option<&str>, to: To) -> Way {
    let owner = owner.filter(|id| !id.is_empty());
    match (private, to) {
        (false, _) | (true, To::Start { several: false } | To::Running { several: false, .. }) => Way::Direct,
        // Owner's rule 1 (2026-12-03): the game starts IN the place, never at home first. A place of the account `owner` goes with
        // the start of any profile; a profile known to be another account's is said before the start (the launcher's check).
        (true, To::Start { several: true }) => if owner.is_some() { Way::Direct } else { Way::NoOwner },
        (true, To::Running { several: true, proven }) => match (owner, proven.filter(|id| !id.is_empty())) {
            (None, _) => Way::NoOwner,
            (Some(_), None) => Way::UnknownAccount,
            (Some(owner), Some(game)) if owner == game => Way::Direct,
            _ => Way::OtherAccount,
        },
    }
}

/// Whether a computer uses several VRChat profiles: one other than the default one is remembered (`chips`, the profiles Home's
/// choice remembers: [`LaunchSettings::profiles`]) or runs or starts now. Nothing else says so, and neither lasts: a profile taken
/// off the choice, and not running, is one no more.
pub fn several(chips: impl IntoIterator<Item = u32>, now: impl IntoIterator<Item = u32>) -> bool {
    chips.into_iter().chain(now).any(|profile| profile != 0)
}

/// The profile a command line names, when it names exactly one (0: none named). `None` where it names several, or one that is
/// no number: which of them the game takes is not known.
pub fn profile_told(args: &[String]) -> Option<u32> {
    let mut told = args.iter().filter(|a| a.as_str() == "--profile" || a.starts_with("--profile="));
    match (told.next(), told.next()) {
        (None, _) => Some(0),
        (Some(one), None) => one.strip_prefix("--profile=").and_then(|p| p.parse().ok()),
        _ => None,
    }
}

/// VRChat's `--profile` in a command line (0 without one).
pub fn profile_of(args: &[String]) -> u32 {
    args.iter().find_map(|a| a.strip_prefix("--profile=").and_then(|p| p.trim().parse().ok())).unwrap_or(0)
}

/// The Steam library folders that hold VRChat, from Steam's `steamapps/libraryfolders.vdf`.
pub fn libraries_with_vrchat(vdf: &str) -> Vec<PathBuf> {
    read_libraries(vdf).into_iter().filter(|(_, has_vrchat)| *has_vrchat).map(|(path, _)| path).collect()
}

/// Every Steam library folder `libraryfolders.vdf` names.
pub fn libraries(vdf: &str) -> Vec<PathBuf> {
    read_libraries(vdf).into_iter().map(|(path, _)| path).collect()
}

/// Every library of the file, and whether it holds VRChat.
fn read_libraries(vdf: &str) -> Vec<(PathBuf, bool)> {
    // The file is nested `"key" "value"` pairs and `"key" { … }` blocks; a library is a block with a "path" and an
    // "apps" block whose keys are app ids.
    let tokens: Vec<String> = {
        let mut out = Vec::new();
        let mut chars = vdf.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '"' => {
                    let mut s = String::new();
                    while let Some(c) = chars.next() {
                        match c {
                            '\\' => {
                                if let Some(n) = chars.next() {
                                    s.push(n);
                                }
                            }
                            '"' => break,
                            c => s.push(c),
                        }
                    }
                    out.push(s);
                }
                '{' => out.push("{".into()),
                '}' => out.push("}".into()),
                _ => {}
            }
        }
        out
    };
    let mut found = Vec::new();
    let (mut path, mut in_apps, mut depth, mut apps_depth) = (None::<String>, false, 0usize, 0usize);
    let mut has_vrchat = false;
    let mut i = 0;
    while i < tokens.len() {
        match tokens[i].as_str() {
            "{" => depth += 1,
            "}" => {
                if in_apps && depth == apps_depth {
                    in_apps = false;
                }
                if depth == 2 {
                    if let Some(p) = path.take() {
                        found.push((PathBuf::from(p), has_vrchat));
                    }
                    has_vrchat = false;
                }
                depth = depth.saturating_sub(1);
            }
            key => {
                let next = tokens.get(i + 1).map(String::as_str);
                if next == Some("{") {
                    if key.eq_ignore_ascii_case("apps") {
                        in_apps = true;
                        apps_depth = depth + 1;
                    }
                } else if let Some(value) = next {
                    if in_apps && key == STEAM_APP {
                        has_vrchat = true;
                    } else if !in_apps && key.eq_ignore_ascii_case("path") {
                        path = Some(value.to_string());
                    }
                    i += 1;
                }
            }
        }
        i += 1;
    }
    found
}

/// VRChat's folder in a Steam installation at `steam` (`…\Steam`), when Steam says it is installed and the game is there.
pub fn vrchat_dir(steam: &Path) -> Option<PathBuf> {
    let vdf = std::fs::read_to_string(steam.join("steamapps").join("libraryfolders.vdf")).ok()?;
    libraries_with_vrchat(&vdf).into_iter().map(|l| l.join("steamapps").join("common").join("VRChat")).find(|d| d.join("launch.exe").is_file() || d.join("VRChat.exe").is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_performance_options_are_the_requests_and_the_small_window_is_vr_only() {
        let s = LaunchSettings::default();
        assert_eq!(
            arguments(LaunchMode::Vr, &s, None),
            ["--process-priority=1", "--main-thread-priority=1", "--fps=90", "--enable-hw-video-decoding", "-screen-width", "100", "-screen-height", "100", "-screen-fullscreen", "0"]
        );
        assert_eq!(arguments(LaunchMode::Desktop, &s, None), ["--no-vr", "--process-priority=1", "--main-thread-priority=1", "--fps=90", "--enable-hw-video-decoding"]);
        let off = LaunchSettings { performance: false, ..s.clone() };
        assert_eq!(arguments(LaunchMode::Desktop, &off, None), ["--no-vr"]);
        assert!(arguments(LaunchMode::Vr, &off, None).is_empty());
        let edited = LaunchSettings { fps: 72, process_priority: 9, hw_video_decoding: false, small_window_in_vr: false, ..s };
        assert_eq!(arguments(LaunchMode::Vr, &edited, None), ["--process-priority=2", "--main-thread-priority=1", "--fps=72"]);
    }

    #[test]
    fn a_destination_goes_last_as_vrchats_link() {
        let w = "wrld_00000000-0000-4000-8000-0000000000aa";
        let args = arguments(LaunchMode::Desktop, &LaunchSettings { performance: false, ..Default::default() }, Some((w, "777~friends(usr_x)~region(jp)")));
        assert_eq!(args, ["--no-vr".to_string(), format!("vrchat://launch?ref=orbiters.cc&id={w}:777~friends(usr_x)~region(jp)")]);
        let bad = arguments(LaunchMode::Desktop, &LaunchSettings { performance: false, ..Default::default() }, Some((w, "1 --evil")));
        assert_eq!(bad, ["--no-vr"], "nothing that would split into another option");
        for bad in ["1\"--evil", "1&id=wrld_x", "1%20x", "1^x", "1?x", "1#x", ""] {
            assert_eq!(arguments(LaunchMode::Desktop, &LaunchSettings { performance: false, ..Default::default() }, Some((w, bad))), ["--no-vr"], "{bad}");
        }
        let group = "12345~group(grp_00000000-0000-4000-8000-000000000001)~groupAccessType(plus)~canRequestInvite~region(use)~nonce(ab12)";
        assert_eq!(arguments(LaunchMode::Vr, &LaunchSettings { performance: false, ..Default::default() }, Some((w, group))).len(), 1);
        assert_eq!(arguments(LaunchMode::Vr, &LaunchSettings { performance: false, ..Default::default() }, Some(("wrld_bad", "1"))), Vec::<String>::new());
    }

    /// REQUEST20 2: Home's Where starts the chosen profile right in the chosen instance, the link last after the profile.
    #[test]
    fn a_start_on_a_profile_puts_the_window_then_the_profile_then_the_link() {
        let w = "wrld_00000000-0000-4000-8000-0000000000aa";
        let off = LaunchSettings { performance: false, ..Default::default() };
        let window = vec!["-screen-width".to_string(), "1280".into(), "-screen-height".into(), "720".into(), "-screen-fullscreen".into(), "0".into()];
        let friends_plus = "48213~hidden(usr_00000000-0000-4000-8000-000000000001)~region(eu)~nonce(0a1b2c3d-0000-4000-8000-000000000000)";
        let args = arguments_on(LaunchMode::Desktop, &off, window.clone(), 2, Some((w, friends_plus)));
        let mut expected = vec!["--no-vr".to_string()];
        expected.extend(window.clone());
        expected.push("--profile=2".into());
        expected.push(format!("vrchat://launch?ref=orbiters.cc&id={w}:{friends_plus}"));
        assert_eq!(args, expected);
        // Profile 0 says no profile; no destination: what Play on a profile always did.
        assert_eq!(arguments_on(LaunchMode::Vr, &off, Vec::new(), 0, Some((w, "12345~region(us)"))), [format!("vrchat://launch?ref=orbiters.cc&id={w}:12345~region(us)")]);
        assert_eq!(arguments_on(LaunchMode::Desktop, &off, Vec::new(), 3, None), ["--no-vr", "--profile=3"]);
        // Still only VRChat's own instance ids: anything else adds nothing at all.
        for bad in ["1 --profile=0", "1\"&x", "", "1~region(eu)&id=wrld_x"] {
            assert_eq!(arguments_on(LaunchMode::Desktop, &off, Vec::new(), 1, Some((w, bad))), ["--no-vr", "--profile=1"], "{bad}");
        }
        assert_eq!(arguments_on(LaunchMode::Desktop, &off, Vec::new(), 1, Some(("wrld_bad", "1"))), ["--no-vr", "--profile=1"]);
        // With the performance options, they come before the window, as Play's always did.
        let on = arguments_on(LaunchMode::Vr, &LaunchSettings::default(), Vec::new(), 1, Some((w, "7~region(jp)")));
        assert_eq!(on.first().map(String::as_str), Some("--process-priority=1"));
        assert_eq!(&on[on.len() - 2..], ["--profile=1".to_string(), format!("vrchat://launch?ref=orbiters.cc&id={w}:7~region(jp)")]);
    }

    #[test]
    fn a_desktop_start_after_the_tiny_vr_window_gets_a_normal_window() {
        let tiny = SavedWindow { width: 100, height: 100, mode: 3 };
        let full = SavedWindow { width: 2560, height: 1440, mode: 1 };
        assert!(desktop_window(Some(full), None).is_empty(), "VRChat's own saved size is kept");
        assert!(desktop_window(None, None).is_empty(), "nothing known: nothing passed");
        assert_eq!(desktop_window(Some(tiny), Some(full)), ["-screen-width", "2560", "-screen-height", "1440", "-screen-fullscreen", "1"]);
        assert_eq!(desktop_window(Some(tiny), None), ["-screen-width", "1280", "-screen-height", "720", "-screen-fullscreen", "0"]);
        assert_eq!(desktop_window(Some(tiny), Some(tiny)), ["-screen-width", "1280", "-screen-height", "720", "-screen-fullscreen", "0"]);
        let maximised = SavedWindow { width: 2560, height: 1369, mode: 2 };
        assert_eq!(desktop_window(Some(tiny), Some(maximised)), ["-screen-width", "2560", "-screen-height", "1369", "-screen-fullscreen", "0"], "a window, not full screen");
    }

    /// Batch 1202: the link into a running VRChat carries a non-public instance's short name, as VRChat's website and VRCX write
    /// it; a short name of any other shape is left out; the destination read back from a command line is the instance alone.
    #[test]
    fn a_link_carries_the_short_name_when_there_is_one() {
        let w = "wrld_00000000-0000-4000-8000-0000000000aa";
        let i = "40002~hidden(usr_00000000-0000-4000-8000-000000000001)~region(eu)";
        assert_eq!(link_with(w, i, Some("02u7yz8j")), format!("vrchat://launch?ref=orbiters.cc&id={w}:{i}&shortName=02u7yz8j"));
        assert_eq!(link_with(w, i, None), link(w, i));
        for bad in ["", "a b", "x&id=wrld_y", "x\"", "x%20", &*"a".repeat(65)] {
            assert_eq!(link_with(w, i, Some(bad)), link(w, i), "{bad:?}");
        }
        let args = vec!["--no-vr".to_string(), link_with(w, i, Some("02u7yz8j"))];
        assert_eq!(destination_of(&args), Some((w, i)));
    }

    #[test]
    fn only_vrchats_own_instance_ids_pass() {
        for good in ["1", "77505~region(eu)", "12345~private(usr_00000000-0000-4000-8000-000000000001)~canRequestInvite~region(use)~nonce(0a1b2c3d-0000-4000-8000-000000000000)", "8~group(grp_00000000-0000-4000-8000-000000000001)~groupAccessType(plus)~region(jp)", "MyRoom~hidden(usr_x)"] {
            assert!(is_instance_id(good), "{good}");
        }
        for bad in ["", "1 --profile=3", "1&shortName=x", "1~region(eu)&id=wrld_x", "1~region(\"eu\")", "1~region(e u)", "1%20", "1:2", "1~", "~region(eu)", "1~region(eu", "1~region()", "1~re-gion(eu)", "1?x", "1
"] {
            assert!(!is_instance_id(bad), "{bad:?}");
        }
        assert!(!is_instance_id(&"1".repeat(65)));
        let w = "wrld_00000000-0000-4000-8000-0000000000aa";
        assert!(is_destination(w, "1~region(eu)") && !is_destination("wrld_bad", "1") && !is_destination(w, "1\"&"));
    }

    #[test]
    fn steams_library_file_says_where_vrchat_is() {
        let vdf = r#"
"libraryfolders"
{
	"0"
	{
		"path"		"C:\\Program Files (x86)\\Steam"
		"label"		""
		"apps"
		{
			"228980"		"0"
		}
	}
	"1"
	{
		"path"		"G:\\SteamLibrary"
		"apps"
		{
			"438100"		"123456"
			"250820"		"1"
		}
	}
}"#;
        assert_eq!(libraries_with_vrchat(vdf), [PathBuf::from(r"G:\SteamLibrary")]);
        assert!(libraries_with_vrchat("garbage {").is_empty());
    }

    #[test]
    fn a_profile_is_said_only_when_it_is_not_the_default() {
        assert_eq!(profile_arg(0), None);
        assert_eq!(profile_arg(2).as_deref(), Some("--profile=2"));
        assert_eq!(profile_arg(99).as_deref(), Some("--profile=15"), "never past what Home offers");
        assert!((1..=15).all(|profile| is_profile_arg(&profile_arg(profile).unwrap())));
        for not in ["--profile=0", "--profile=16", "--profile=02", "--profile=", "--profile=1 ", "--profile=1 --x", "--profile", "profile=1", "-profile=1"] {
            assert!(!is_profile_arg(not), "{not:?}");
        }
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(profile_of(&args(&["VRChat.exe", "--no-vr", "--profile=3"])), 3);
        assert_eq!(profile_of(&args(&["VRChat.exe", "--profile=x"])), 0);
        assert_eq!(profile_of(&args(&["VRChat.exe"])), 0);
    }

    /// A private destination goes with every start (owner's rule 1, 2026-12-03), and to no game that runs but its account's own,
    /// known by its id, where VRChat has several profiles; a public one goes anywhere.
    #[test]
    fn a_private_destination_waits_for_its_account_where_there_are_several_profiles() {
        let (a, b) = (Some("usr_a"), Some("usr_b"));
        for owner in [None, Some(""), a, b] {
            let owned = owner.is_some_and(|o| !o.is_empty());
            for several in [false, true] {
                assert_eq!(way(false, owner, To::Start { several }), Way::Direct);
            }
            assert_eq!(way(true, owner, To::Start { several: false }), Way::Direct, "one profile: as before there were several");
            // Owner's rule 1 (2026-12-03): a start carries its place on any number of profiles.
            assert_eq!(way(true, owner, To::Start { several: true }), if owned { Way::Direct } else { Way::NoOwner }, "{owner:?}");
            for proven in [None, Some(""), a, b] {
                assert_eq!(way(false, owner, To::Running { several: true, proven }), Way::Direct);
                assert_eq!(way(true, owner, To::Running { several: false, proven }), Way::Direct, "one profile: whatever its log says, or does not");
                let known = proven.is_some_and(|g| !g.is_empty());
                let want = match (owned, known, owner == proven) {
                    (false, ..) => Way::NoOwner,
                    (_, false, _) => Way::UnknownAccount,
                    (_, true, true) => Way::Direct,
                    (_, true, false) => Way::OtherAccount,
                };
                assert_eq!(way(true, owner, To::Running { several: true, proven }), want, "{owner:?} {proven:?}");
            }
        }
        for public in ["12345", "1~region(eu)", "8~group(grp_x)~groupAccessType(public)~region(jp)"] {
            assert!(is_public_instance(public), "{public}");
        }
        for private in [
            "1~hidden(usr_a)~region(eu)",
            "1~friends(usr_a)",
            "1~private(usr_a)~region(eu)",
            "1~private(usr_a)~canRequestInvite",
            "1~group(grp_x)~groupAccessType(plus)",
            "1~group(grp_x)~groupAccessType(members)",
            "1~group(grp_x)",
            "1~region(eu)~nonce(abc)",
            "1~someNewKind(usr_a)~region(eu)",
            "",
        ] {
            assert!(!is_public_instance(private), "{private}");
        }
        assert!(!several([], []) && !several([0], [0]), "the default one alone");
        assert!(several([0, 2], []) && several([0], [1]) && several([], [7]));
        // What is really launched says where it goes, and on which profile.
        let w = "wrld_00000000-0000-4000-8000-0000000000aa";
        let args = arguments_on(LaunchMode::Desktop, &LaunchSettings::default(), Vec::new(), 2, Some((w, "1~friends(usr_a)")));
        assert_eq!(destination_of(&args), Some((w, "1~friends(usr_a)")));
        assert_eq!(destination_of(&args[..args.len() - 1]), None);
    }

    /// Two profiles in one command line (a saved flag beside the one asked for) name none.
    #[test]
    fn a_command_line_with_several_profiles_names_none() {
        let told = |a: &[&str]| profile_told(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(told(&["--no-vr"]), Some(0));
        assert_eq!(told(&["--no-vr", "--profile=3"]), Some(3));
        for several in [&["--profile=3", "--profile=2"][..], &["--profile=2", "--profile=2"], &["--profile=x"], &["--profile", "2"]] {
            assert_eq!(told(several), None, "{several:?}");
        }
    }

    /// The service's messages are tagged, so what they carry is read from kept values, where a map's keys are text.
    #[test]
    fn the_profiles_seen_survive_a_tagged_message() {
        #[derive(Serialize, Deserialize)]
        #[serde(tag = "event", rename_all = "snake_case")]
        enum Message {
            State { launch: LaunchSettings },
        }
        let mut launch = LaunchSettings::default();
        launch.profiles = [(0, "Sample Me".to_string()), (3, "Sample Alt".to_string())].into();
        let text = serde_json::to_string(&Message::State { launch: launch.clone() }).unwrap();
        assert!(text.contains(r#""profiles":{"0":"Sample Me","3":"Sample Alt"}"#), "the file's form is unchanged: {text}");
        let Message::State { launch: back } = serde_json::from_str(&text).unwrap();
        assert_eq!(back, launch);
        let odd: LaunchSettings = serde_json::from_str(r#"{"profiles": {"2": "Sample Alt", "x": "nobody"}}"#).unwrap();
        assert_eq!(odd.profiles, [(2, "Sample Alt".to_string())].into(), "a key that is no number is dropped, the rest kept");
    }

    /// Home's Options: each typed option as VRChat's documentation writes it, after the performance set (whose values a
    /// chosen one replaces), per profile, and nothing out of range.
    #[test]
    fn the_options_of_a_profile_are_given_in_vrchats_own_words() {
        let mut s = LaunchSettings::default();
        let options = LaunchOptions {
            fps: Some(144),
            process_priority: Some(0),
            video_decoding: Some(VideoDecoding::Software),
            monitor: Some(2),
            affinity: Some("0xff".into()),
            debug_gui: true,
            sdk_log_levels: true,
            udon_debug_logging: true,
            watch_worlds: true,
            watch_avatars: true,
            enforce_world_server_checks: true,
            amd_stutter_workaround: true,
            midi: Some(" nanoKEY ".into()),
            ignore_trackers: Some("LHR-1A2B, Serial Number ,".into()),
            skip_registry_install: true,
            extra: "--some-new-option \"--quoted=1\"".into(),
            ..Default::default()
        };
        s.choose(2, options.clone());
        assert_eq!(
            arguments_on(LaunchMode::Desktop, &s, Vec::new(), 2, None),
            [
                "--no-vr",
                "--process-priority=0",
                "--main-thread-priority=1",
                "--fps=144",
                "--disable-hw-video-decoding",
                "-monitor",
                "2",
                "--affinity=FF",
                "--enable-amd-stutter-workaround",
                "--enable-debug-gui",
                "--enable-sdk-log-levels",
                "--enable-udon-debug-logging",
                "--watch-worlds",
                "--watch-avatars",
                "--enforce-world-server-checks",
                "--midi=nanoKEY",
                "--ignore-trackers=LHR-1A2B,Serial%20Number",
                "--skip-registry-install",
                "--some-new-option",
                "--quoted=1",
                "--profile=2",
            ]
        );
        // Another profile keeps its defaults: the performance set alone.
        assert_eq!(arguments_on(LaunchMode::Desktop, &s, Vec::new(), 0, None), arguments(LaunchMode::Desktop, &LaunchSettings::default(), None));
        // With the performance set off, only what was chosen.
        let off = LaunchSettings { performance: false, ..s.clone() };
        let args = arguments_on(LaunchMode::Vr, &off, Vec::new(), 2, None);
        assert_eq!(&args[..3], ["--process-priority=0", "--fps=144", "--disable-hw-video-decoding"]);
        // Out of range: nothing of it, and a problem said.
        let mut wrong = options.clone();
        wrong.fps = Some(5);
        wrong.process_priority = Some(7);
        assert_eq!(wrong.problem(), Some(Problem::Range(Field::Fps)));
        s.choose(2, wrong);
        let args = arguments_on(LaunchMode::Desktop, &s, Vec::new(), 2, None);
        assert!(args.contains(&"--process-priority=1".to_string()) && args.contains(&"--fps=90".to_string()), "the performance set's instead: {args:?}");
        // Back to the defaults: nothing kept for the profile.
        s.choose(2, LaunchOptions::default());
        assert!(s.options.is_empty());
    }

    /// A window chosen in the Options replaces the tiny VR window and the window a Desktop start gives back.
    #[test]
    fn a_window_chosen_replaces_the_tiny_one_and_the_one_given_back() {
        let mut s = LaunchSettings::default();
        s.choose(0, LaunchOptions { screen_width: Some(1920), screen_height: Some(1080), fullscreen: Some(true), ..Default::default() });
        assert!(!s.tiny_window_on(0) && s.tiny_window_on(1));
        let vr = arguments(LaunchMode::Vr, &s, None);
        assert_eq!(&vr[vr.len() - 6..], ["-screen-width", "1920", "-screen-height", "1080", "-screen-fullscreen", "1"]);
        let back = desktop_window(Some(SavedWindow { width: 100, height: 100, mode: 3 }), None);
        let desk = arguments_on(LaunchMode::Desktop, &s, back.clone(), 0, None);
        assert_eq!(desk.iter().filter(|a| a.as_str() == "-screen-width").count(), 1, "{desk:?}");
        assert!(desk.contains(&"1920".to_string()));
        // On another profile, the window given back still goes.
        assert!(arguments_on(LaunchMode::Desktop, &s, back, 1, None).contains(&"1280".to_string()));
    }

    /// The extra arguments: words split at spaces, a quoted word unquoted, and refused where Steam's rebuilt command line could
    /// split or misread them, where Orbiters sets them itself, or where a control sets them.
    #[test]
    fn extra_arguments_are_read_whole_or_refused() {
        let ok = |t: &str| extra_arguments(t).unwrap();
        assert_eq!(ok(""), Vec::<String>::new());
        assert_eq!(ok("  --a   --b=1\t-c 2 "), ["--a", "--b=1", "-c", "2"]);
        assert_eq!(ok("\"--a=x\" '--b'"), ["--a=x", "--b"]);
        assert_eq!(extra_arguments("\"--a=x y\""), Err(ExtraProblem::Space("--a=x y".into())));
        assert_eq!(extra_arguments("--a \"--b"), Err(ExtraProblem::Unclosed));
        assert_eq!(extra_arguments("\"--a\"x"), Err(ExtraProblem::Character("\"--a\"x".into())));
        for bad in ["--a=b&c", "--x|y", "--x>y", "--x<y", "--x^y", "--a=\"b\"", "--a;b", "--é"] {
            assert!(matches!(extra_arguments(bad), Err(ExtraProblem::Character(_))), "{bad}");
        }
        for managed in ["--no-vr", "--profile=3", "--profile", "--osc=9000:127.0.0.1:9001", "vrchat://launch?id=x"] {
            assert!(matches!(extra_arguments(managed), Err(ExtraProblem::Managed(_))), "{managed}");
        }
        for covered in ["--fps=60", "-screen-width", "--watch-worlds", "--affinity=FF", "--enable-hw-video-decoding"] {
            assert!(matches!(extra_arguments(covered), Err(ExtraProblem::Covered(_))), "{covered}");
        }
        // A text that does not read gives nothing at a start, never half of it.
        let mut s = LaunchSettings { performance: false, ..Default::default() };
        s.choose(0, LaunchOptions { extra: "--ok --profile=2".into(), ..Default::default() });
        assert!(arguments(LaunchMode::Vr, &s, None).is_empty());
        assert_eq!(s.chosen(0).problem(), Some(Problem::Extra(ExtraProblem::Managed("--profile=2".into()))));
        // The line shown quotes nothing VRChat is given (no argument has a space), and would quote one that had.
        assert_eq!(command_line(&ok("--a \"--b=1\"")), "--a --b=1");
        assert_eq!(command_line(&["a b".to_string(), String::new(), "c\"d".into()]), "\"a b\" \"\" \"c\\\"d\"");
        // The typed fields: a bad mask, name or serial is a problem, not an argument.
        for (o, p) in [
            (LaunchOptions { affinity: Some("0".into()), ..Default::default() }, Problem::Affinity),
            (LaunchOptions { affinity: Some("FFFG".into()), ..Default::default() }, Problem::Affinity),
            (LaunchOptions { midi: Some("my keyboard".into()), ..Default::default() }, Problem::Midi),
            (LaunchOptions { ignore_trackers: Some(" , ".into()), ..Default::default() }, Problem::Trackers),
            (LaunchOptions { ignore_trackers: Some("a&b".into()), ..Default::default() }, Problem::Trackers),
            (LaunchOptions { screen_width: Some(10), ..Default::default() }, Problem::Range(Field::ScreenWidth)),
            (LaunchOptions { monitor: Some(0), ..Default::default() }, Problem::Range(Field::Monitor)),
        ] {
            assert_eq!(o.problem(), Some(p.clone()), "{o:?}");
            let mut s = LaunchSettings { performance: false, ..Default::default() };
            s.choose(0, o);
            assert!(arguments(LaunchMode::Desktop, &s, None) == ["--no-vr"], "{p:?}");
        }
    }

    /// The Options of each profile are kept in the settings file with the profile's number, and a window's change of them
    /// (a patch of the fields it changed) adds, changes and takes away a profile's.
    #[test]
    fn the_options_per_profile_survive_the_file_and_a_tagged_message() {
        #[derive(Serialize, Deserialize)]
        #[serde(tag = "event", rename_all = "snake_case")]
        enum Message {
            State { launch: LaunchSettings },
        }
        let mut launch = LaunchSettings::default();
        launch.choose(3, LaunchOptions { watch_worlds: true, extra: "--x".into(), ..Default::default() });
        let text = serde_json::to_string(&Message::State { launch: launch.clone() }).unwrap();
        assert!(text.contains(r#""options":[{"profile":3,"options":{"#), "{text}");
        let Message::State { launch: back } = serde_json::from_str(&text).unwrap();
        assert_eq!(back, launch);
        let odd: LaunchSettings = serde_json::from_str(r#"{"options": [{"profile": 1, "options": {"debug_gui": true}}]}"#).unwrap();
        assert!(odd.chosen(1).debug_gui && !odd.chosen(0).changed());
    }

    #[test]
    fn old_settings_files_get_the_defaults() {
        let s: LaunchSettings = serde_json::from_str(r#"{"fps": 120}"#).unwrap();
        assert_eq!((s.fps, s.performance, s.process_priority), (120, true, 1));
    }
}
