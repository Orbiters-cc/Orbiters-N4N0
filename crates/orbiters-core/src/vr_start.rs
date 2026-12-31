//! VR play's headset and tools (batch 1216, items 20 to 22): which headset SteamVR starts on, and which programs start
//! with VRChat. Home shows both as round buttons under its Play buttons; Settings as a list.
//!
//! **The headset.** SteamVR loads its drivers highest `loadPriority` first and takes the first headset one of them adds;
//! a second one is refused ("Can't add a second HMD", its own log). With a Valve Index plugged in for its radio and a
//! Quest reached through Virtual Desktop (SteamVR's `oculus` driver, shimmed by Virtual Desktop's driver, which loads at
//! 1000), the `lighthouse` driver loads first by name and the Index wins. A favourite headset is its driver's
//! `loadPriority` raised to [`FAVOURITE_PRIORITY`] in `steamvr.vrsettings`: it loads before every ordinary driver, the
//! others still load (their trackers stay), and when the favourite is not connected its driver adds nothing and the next
//! headset is taken: never a start without a headset, which `forcedDriver` would give. Written only while SteamVR is
//! closed, one key, byte for byte otherwise (the booster's [`orbiters_booster::vrsettings::edit_text`]), the value before
//! kept ([`Applied`]) and put back when the favourite goes ([`reconcile`]).
//!
//! **The tools.** SteamVR's startup overlay applications (its manifests, `is_dashboard_overlay`) with SteamVR's own
//! switch (`config/vrappconfig/<key>.vrappconfig`, `autolaunch`), and programs N4N0 starts itself ([`OwnTool`]).
//!
//! Nothing here finds the real files by itself: [`SteamFiles`] is given, and [`SteamFiles::for_user`] refuses in tests.

use orbiters_booster::journal::Value;
use orbiters_booster::vrsettings::{edit_text, read_value};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[path = "vr_start_choices.rs"]
mod choices;
pub use choices::*;

/// The `loadPriority` a favourite headset's driver gets: above every driver SteamVR ships (vrlink's 110 is the highest)
/// and the ordinary 0, below Virtual Desktop's own driver (1000), which must load first to bring the Quest in.
pub const FAVOURITE_PRIORITY: i64 = 900;

/// The choices, kept in the app's settings (`Settings::vr_start`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VrStartSettings {
    /// The favourite headset's SteamVR driver (`oculus`, `lighthouse`, `pico`…); `None`: SteamVR decides.
    pub favourite: Option<String>,
    /// The headsets N4N0 saw SteamVR use, newest first (its own record, so the list does not depend on SteamVR's logs).
    pub headsets: Vec<HeadsetSeen>,
    /// What N4N0 wrote in `steamvr.vrsettings` for the favourite, with the value it replaced.
    pub applied: Option<Applied>,
    /// Startup choices still owed to SteamVR. A reply retires only matching key/value pairs.
    pub steamvr_pending: Vec<Switch>,
    /// What the person ticked or unticked among SteamVR's startup applications: N4N0's own record ([`Chosen`]).
    pub chosen: Vec<Chosen>,
    /// SteamVR applications whose tick was put back over a switch found off, until the person says it may stay or turns it
    /// off: it may have been turned off in SteamVR while N4N0 was closed, and that cannot be told from a lost file.
    pub restored: Vec<String>,
    /// The ticked applications seen running in SteamVR's current run ([`Ran`]).
    pub ran: Option<Ran>,
    /// SteamVR applications N4N0 also starts itself with Desktop play (their own program; by key).
    pub desktop_too: Vec<String>,
    /// Programs N4N0 starts itself when VRChat starts.
    pub tools: Vec<OwnTool>,
}

/// A headset SteamVR used, as SteamVR named it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HeadsetSeen {
    pub driver: String,
    pub manufacturer: String,
    pub model: String,
    pub serial: String,
    /// Unix seconds.
    pub last_used: i64,
}

/// SteamVR's startup switch of application `key`, chosen here.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Switch {
    pub key: String,
    pub on: bool,
}

/// The switches waiting with `key` set to `on` (any earlier choice of it replaced).
pub fn with_switch(pending: &[Switch], key: &str, on: bool) -> Vec<Switch> {
    let mut out: Vec<Switch> = pending.iter().filter(|s| !s.key.eq_ignore_ascii_case(key)).cloned().collect();
    out.push(Switch { key: key.to_string(), on });
    out
}

/// The one key N4N0 wrote: `driver_<driver>.loadPriority = wrote`, over `previous` (`None`: there was none).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Applied {
    pub driver: String,
    pub previous: Option<i64>,
    pub wrote: i64,
}

/// A program N4N0 starts itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OwnTool {
    /// Its key here (the program's path, lower case).
    pub id: String,
    pub name: String,
    pub path: PathBuf,
    pub args: Vec<String>,
    /// Starts with Play in VR.
    pub vr: bool,
    /// Starts with Play in Desktop.
    pub desktop: bool,
    /// Closed when the VRChat it started with ends (off: it is left running).
    pub close_with_vrchat: bool,
    /// Switched off here (kept on the list).
    pub off: bool,
}

impl Default for OwnTool {
    fn default() -> Self {
        OwnTool { id: String::new(), name: String::new(), path: PathBuf::new(), args: Vec::new(), vr: true, desktop: true, close_with_vrchat: false, off: false }
    }
}

impl OwnTool {
    /// A program at `path` (an `.exe`), named after its file, with both plays.
    pub fn at(path: &Path, args: Vec<String>) -> Self {
        let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        OwnTool { id: tool_id(path), name, path: path.to_path_buf(), args, ..OwnTool::default() }
    }

    /// Whether it starts with a play in that mode.
    pub fn starts_with(&self, desktop: bool) -> bool {
        !self.off && if desktop { self.desktop } else { self.vr }
    }
}

/// A program's key: its path, lower case, with forward slashes.
pub fn tool_id(path: &Path) -> String {
    let key = path.to_string_lossy().replace('\\', "/").to_lowercase();
    // Windows can return a verbatim path for the same program picked with an ordinary drive or UNC path.
    if let Some(share) = key.strip_prefix("//?/unc/") {
        format!("//{share}")
    } else {
        key.strip_prefix("//?/").unwrap_or(&key).to_owned()
    }
}

/// The programs to start with a play in that mode.
pub fn due(tools: &[OwnTool], desktop: bool) -> Vec<&OwnTool> {
    tools.iter().filter(|t| t.starts_with(desktop)).collect()
}

/// Whether one of `running` (program paths) is `tool`'s program: then it is not started a second time.
pub fn already_running(tool: &Path, running: &[PathBuf]) -> bool {
    let id = tool_id(tool);
    running.iter().any(|p| tool_id(p) == id)
}

/// Which of `due` (programs, in order) to start: each program once (two tools naming one program start it once), and
/// none that runs already.
pub fn to_start(due: &[&Path], running: &[PathBuf]) -> Vec<usize> {
    let mut taken: Vec<String> = running.iter().map(|p| tool_id(p)).collect();
    let mut out = Vec::new();
    for (i, path) in due.iter().enumerate() {
        let id = tool_id(path);
        if !taken.contains(&id) {
            taken.push(id);
            out.push(i);
        }
    }
    out
}

/// A command line's arguments as Windows programs read them (the C runtime's rules): spaces part them, double quotes
/// hold spaces, `\"` is a quote, backslashes are literal unless before a quote.
pub fn split_args(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut arg = String::new();
    let (mut quoted, mut any) = (false, false);
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                let mut slashes = 1;
                while chars.peek() == Some(&'\\') {
                    chars.next();
                    slashes += 1;
                }
                if chars.peek() == Some(&'"') {
                    arg.extend(std::iter::repeat_n('\\', slashes / 2));
                    if slashes % 2 == 1 {
                        chars.next();
                        arg.push('"');
                    }
                } else {
                    arg.extend(std::iter::repeat_n('\\', slashes));
                }
                any = true;
            }
            '"' => {
                // "" inside quotes is one quote.
                if quoted && chars.peek() == Some(&'"') {
                    chars.next();
                    arg.push('"');
                } else {
                    quoted = !quoted;
                }
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any {
                    out.push(std::mem::take(&mut arg));
                    any = false;
                }
            }
            c => {
                arg.push(c);
                any = true;
            }
        }
    }
    if any {
        out.push(arg);
    }
    out
}

// ---------------------------------------------------------------------------------------------------------------- files

/// Where SteamVR keeps what is read and written here (from `openvrpaths.vrpath`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SteamFiles {
    /// `Steam/config`: `steamvr.vrsettings`, `appconfig.json`, `vrappconfig/`, `lighthouse/`.
    pub config: PathBuf,
    /// `Steam/logs`: `vrserver.txt`.
    pub logs: PathBuf,
    /// SteamVR itself: its `drivers/`.
    pub runtime: Option<PathBuf>,
    /// Drivers installed elsewhere.
    pub external_drivers: Vec<PathBuf>,
}

impl SteamFiles {
    /// The files `openvrpaths.vrpath`'s text names.
    pub fn from_vrpath(text: &str) -> Option<Self> {
        let paths: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
        let first = |field: &str| paths.get(field)?.as_array()?.first()?.as_str().map(PathBuf::from);
        let config = first("config")?;
        let logs = first("log").unwrap_or_else(|| config.with_file_name("logs"));
        let external_drivers = paths.get("external_drivers").and_then(|d| d.as_array()).map(|d| d.iter().filter_map(|p| p.as_str()).map(PathBuf::from).collect()).unwrap_or_default();
        Some(SteamFiles { config, logs, runtime: first("runtime"), external_drivers })
    }

    /// This person's SteamVR's files. Never in a test.
    pub fn for_user() -> Option<Self> {
        #[cfg(test)]
        {
            panic!("tests never look for the real SteamVR's files");
        }
        #[cfg(not(test))]
        {
            let path = orbiters_home::data_local_dir()?.join("openvr").join("openvrpaths.vrpath");
            Self::from_vrpath(&std::fs::read_to_string(path).ok()?)
        }
    }

    pub fn settings(&self) -> PathBuf {
        self.config.join("steamvr.vrsettings")
    }

    pub fn vrappconfig(&self) -> PathBuf {
        self.config.join("vrappconfig")
    }

    /// The Steam folder (the config folder's parent).
    pub fn steam(&self) -> Option<&Path> {
        self.config.parent()
    }

    /// The names of the drivers installed (SteamVR's own and the external ones), as their manifests say them.
    pub fn drivers(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(runtime) = &self.runtime {
            if let Ok(dirs) = std::fs::read_dir(runtime.join("drivers")) {
                out.extend(dirs.flatten().filter(|d| d.path().is_dir()).map(|d| d.file_name().to_string_lossy().into_owned()));
            }
        }
        for dir in &self.external_drivers {
            let name = std::fs::read_to_string(dir.join("driver.vrdrivermanifest"))
                .ok()
                .and_then(|t| serde_json::from_str::<serde_json::Value>(t.trim_start_matches('\u{feff}')).ok())
                .and_then(|m| m.get("name")?.as_str().map(str::to_owned));
            out.extend(name);
        }
        out.sort();
        out.dedup();
        out
    }

    /// Everything [`known_headsets`] reads, read now.
    pub fn sources(&self, seen: &[HeadsetSeen]) -> Sources {
        let mtime = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64);
        let logs = ["vrserver.txt", "vrserver.previous.txt"]
            .iter()
            .filter_map(|name| {
                let path = self.logs.join(name);
                Some((std::fs::read_to_string(&path).ok()?, mtime(&path)))
            })
            .collect();
        let lighthouse = std::fs::read_dir(self.config.join("lighthouse"))
            .map(|dirs| dirs.flatten().filter_map(|d| {
                let path = d.path().join("config.json");
                Some((std::fs::read_to_string(&path).ok()?, mtime(&path)))
            }).collect())
            .unwrap_or_default();
        Sources { vrsettings: std::fs::read_to_string(self.settings()).ok(), logs, lighthouse, seen: seen.to_vec(), drivers: self.drivers() }
    }
}

// ------------------------------------------------------------------------------------------------------------- headsets

/// Who made a headset, for its icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Maker {
    Meta,
    Valve,
    Htc,
    Pico,
    Bigscreen,
    Varjo,
    Other,
}

impl Maker {
    /// From what SteamVR says of a headset: its manufacturer, model and driver.
    pub fn of(manufacturer: &str, model: &str, driver: &str) -> Maker {
        let words = format!("{manufacturer} {model}").to_lowercase();
        let has = |w: &str| words.contains(w);
        if has("meta") || has("oculus") || has("quest") || has("rift") {
            Maker::Meta
        } else if has("valve") || has("index") || has("utah") {
            Maker::Valve
        } else if has("htc") || has("vive") {
            Maker::Htc
        } else if has("pico") || has("bytedance") {
            Maker::Pico
        } else if has("bigscreen") || has("beyond") {
            Maker::Bigscreen
        } else if has("varjo") {
            Maker::Varjo
        } else {
            match driver {
                "oculus" | "oculus_legacy" => Maker::Meta,
                "pico" => Maker::Pico,
                "lighthouse" => Maker::Valve,
                _ => Maker::Other,
            }
        }
    }
}

/// The model's name as people say it ("Utah MP" is a Valve Index; "Oculus Quest2" a Meta Quest 2).
pub fn model_name(manufacturer: &str, model: &str, maker: Maker) -> String {
    let m = model.trim();
    let lower = m.to_lowercase();
    if lower.starts_with("utah") || lower.starts_with("valve index") || lower == "index" {
        return "Valve Index".into();
    }
    if lower == "oculus quest2" || lower == "quest 2" || lower == "oculus quest 2" {
        return "Meta Quest 2".into();
    }
    if lower.starts_with("pico") {
        return format!("Pico{}", &m[4..]);
    }
    if m.is_empty() {
        let who = manufacturer.trim();
        return match maker {
            Maker::Meta => "Meta Quest".into(),
            Maker::Valve => "Valve Index".into(),
            Maker::Htc => "HTC Vive".into(),
            Maker::Pico => "Pico".into(),
            Maker::Bigscreen => "Bigscreen Beyond".into(),
            Maker::Varjo => "Varjo".into(),
            Maker::Other if !who.is_empty() => who.into(),
            Maker::Other => String::new(),
        };
    }
    m.to_string()
}

/// A driver as SteamVR names a headset's (Virtual Desktop's Quest is `oculus` there, `oculus_virtualdesktop` in its
/// `LastKnown` block).
pub fn driver_name(driver: &str) -> String {
    match driver {
        "oculus_virtualdesktop" => "oculus".into(),
        other => other.to_string(),
    }
}

/// What [`known_headsets`] reads.
#[derive(Clone, Debug, Default)]
pub struct Sources {
    pub vrsettings: Option<String>,
    /// `vrserver.txt` and `.previous`: text and when it was last written (Unix seconds).
    pub logs: Vec<(String, i64)>,
    /// Lighthouse's device folders' `config.json`: text and when.
    pub lighthouse: Vec<(String, i64)>,
    /// N4N0's own record.
    pub seen: Vec<HeadsetSeen>,
    /// The drivers installed (empty: not known, nothing is left out for it).
    pub drivers: Vec<String>,
}

/// A headset choice: one per driver, since the order SteamVR loads drivers in is what a favourite changes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Known {
    pub driver: String,
    pub maker: Maker,
    /// The newest model seen on this driver.
    pub model: String,
    /// Every model seen on it, newest first.
    pub models: Vec<String>,
    /// Unix seconds; 0 when nothing says when.
    pub last_used: i64,
    /// Reached through Virtual Desktop (its driver was the one SteamVR named last time).
    pub virtual_desktop: bool,
}

/// One sighting, before they are joined by driver.
struct Sighting {
    driver: String,
    manufacturer: String,
    model: String,
    when: i64,
    virtual_desktop: bool,
}

/// Seconds since 1970 of a civil date (proleptic Gregorian, as UTC).
pub(crate) fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// The time at the start of one of SteamVR's log lines ("Mon Dec 14 2026 13:42:29.666 [Info] - …"), read as UTC.
fn log_time(line: &str) -> Option<i64> {
    let mut parts = line.split_whitespace();
    let _day = parts.next()?;
    let month = parts.next()?;
    let month = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"].iter().position(|m| *m == month)? as i64 + 1;
    let day: i64 = parts.next()?.parse().ok()?;
    let year: i64 = parts.next()?.parse().ok()?;
    let clock = parts.next()?;
    let mut hms = clock.split(['.', ':']);
    let (h, m, s): (i64, i64, i64) = (hms.next()?.parse().ok()?, hms.next()?.parse().ok()?, hms.next()?.parse().ok()?);
    Some(days_from_civil(year, month, day) * 86400 + h * 3600 + m * 60 + s)
}

/// The headsets a `vrserver` log names, with when: the one taken (`Active HMD set to driver.serial`) and one refused as a
/// second (`Can't add device driver.serial: Can't add a second HMD`, connected all the same). The log's times are the
/// computer's local time: put back on Unix time by the file's own last write (`mtime`), which its last line was.
fn from_log(text: &str, mtime: i64, last_known: &BTreeMap<String, (String, String)>) -> Vec<Sighting> {
    let last = text.lines().rev().find_map(log_time);
    // Local time minus UTC, to the quarter hour.
    let offset = last.map_or(0, |last| ((last - mtime) as f64 / 900.0).round() as i64 * 900);
    let mut out = Vec::new();
    let mut lighthouse_model = String::new();
    for line in text.lines() {
        if let Some(model) = line.split("lighthouse: HMD Model: ").nth(1) {
            lighthouse_model = model.trim().to_string();
            continue;
        }
        let device = line.split("Active HMD set to ").nth(1).or_else(|| line.split("Can't add device ").nth(1).filter(|_| line.contains("second HMD")).and_then(|d| d.split(':').next()));
        let Some(device) = device.map(str::trim) else { continue };
        let Some((driver, serial)) = device.split_once('.') else { continue };
        let when = log_time(line).map_or(mtime, |t| t - offset);
        let (manufacturer, model) = match last_known.get(serial) {
            Some(known) => known.clone(),
            None if driver == "lighthouse" => ("Valve".into(), lighthouse_model.clone()),
            None => (String::new(), String::new()),
        };
        out.push(Sighting { driver: driver_name(driver), manufacturer, model, when, virtual_desktop: false });
    }
    out
}

/// Every headset SteamVR used here, one per driver, the most recently used first. A driver not installed any more is left
/// out (when the installed ones are known); so are the VR sandbox's and SteamVR's own stand-ins.
pub fn known_headsets(sources: &Sources) -> Vec<Known> {
    let mut sightings: Vec<Sighting> = Vec::new();
    let mut last_known: BTreeMap<String, (String, String)> = BTreeMap::new();
    if let Some(root) = sources.vrsettings.as_deref().and_then(|t| serde_json::from_str::<serde_json::Value>(t.trim_start_matches('\u{feff}')).ok()) {
        let lk = &root["LastKnown"];
        let text = |k: &str| lk[k].as_str().unwrap_or_default().to_string();
        let (driver, serial) = (text("ActualHMDDriver"), text("HMDSerialNumber"));
        if !driver.is_empty() {
            last_known.insert(serial.clone(), (text("HMDManufacturer"), text("HMDModel")));
            sightings.push(Sighting { driver: driver_name(&driver), manufacturer: text("HMDManufacturer"), model: text("HMDModel"), when: 0, virtual_desktop: driver.contains("virtualdesktop") });
        }
        // Audio choices are kept per headset, by maker and model ("enableRecordingDeviceOverride_Oculus_Oculus Quest2").
        if let Some(audio) = root["audio"].as_object() {
            for key in audio.keys() {
                let Some((_, rest)) = key.split_once('_') else { continue };
                let Some((manufacturer, model)) = rest.split_once('_') else { continue };
                let maker = Maker::of(manufacturer, model, "");
                let driver = match maker {
                    Maker::Meta => "oculus",
                    Maker::Valve | Maker::Htc => "lighthouse",
                    Maker::Pico => "pico",
                    _ => continue,
                };
                sightings.push(Sighting { driver: driver.into(), manufacturer: manufacturer.into(), model: model.into(), when: 0, virtual_desktop: false });
            }
        }
    }
    for (text, mtime) in &sources.logs {
        sightings.extend(from_log(text, *mtime, &last_known));
    }
    for (text, mtime) in &sources.lighthouse {
        let Ok(config) = serde_json::from_str::<serde_json::Value>(text.trim_start_matches('\u{feff}')) else { continue };
        if config["device_class"].as_str() != Some("hmd") {
            continue;
        }
        let manufacturer = config["manufacturer"].as_str().unwrap_or("Valve").to_string();
        let model = config["model_number"].as_str().unwrap_or_default().to_string();
        sightings.push(Sighting { driver: "lighthouse".into(), manufacturer, model, when: *mtime, virtual_desktop: false });
    }
    for seen in &sources.seen {
        sightings.push(Sighting { driver: driver_name(&seen.driver), manufacturer: seen.manufacturer.clone(), model: seen.model.clone(), when: seen.last_used, virtual_desktop: false });
    }
    // Newest first: each driver's first sighting gives its time, and its models come newest first.
    let mut by_driver: BTreeMap<String, Known> = BTreeMap::new();
    let mut ordered: Vec<&Sighting> = sightings.iter().collect();
    ordered.sort_by_key(|s| std::cmp::Reverse(s.when));
    for s in ordered {
        if s.driver.is_empty() || matches!(s.driver.as_str(), "orbiters_sandbox" | "null") {
            continue;
        }
        if !sources.drivers.is_empty() && !sources.drivers.iter().any(|d| d.eq_ignore_ascii_case(&s.driver)) {
            continue;
        }
        let maker = Maker::of(&s.manufacturer, &s.model, &s.driver);
        let model = model_name(&s.manufacturer, &s.model, maker);
        let entry = by_driver.entry(s.driver.clone()).or_insert_with(|| Known { driver: s.driver.clone(), maker, model: String::new(), models: Vec::new(), last_used: s.when, virtual_desktop: false });
        entry.virtual_desktop |= s.virtual_desktop;
        if !model.is_empty() && !entry.models.contains(&model) {
            entry.models.push(model);
        }
    }
    let mut out: Vec<Known> = by_driver
        .into_values()
        .map(|mut k| {
            k.model = k.models.first().cloned().unwrap_or_else(|| model_name("", "", k.maker));
            if k.maker == Maker::Other {
                k.maker = Maker::of("", &k.model, &k.driver);
            }
            k
        })
        .collect();
    out.sort_by(|a, b| b.last_used.cmp(&a.last_used).then_with(|| a.driver.cmp(&b.driver)));
    out
}

/// N4N0's record with the headset SteamVR uses now added (or its time moved), newest first, at most 12.
pub fn record_seen(seen: &[HeadsetSeen], now: HeadsetSeen) -> Vec<HeadsetSeen> {
    let mut out: Vec<HeadsetSeen> = vec![now.clone()];
    out.extend(seen.iter().filter(|s| !(s.driver == now.driver && s.serial == now.serial && s.model == now.model)).cloned());
    out.truncate(12);
    out
}

// ---------------------------------------------------------------------------------------------- the favourite's one key

/// What the file's state says against the favourite, for the person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hold {
    /// SteamVR is told to use one driver's headset only (`steamvr.forcedDriver`): no order can change that.
    Forced(String),
    /// The favourite's driver is switched off in SteamVR (`driver_<d>.enable: false`).
    DriverOff,
    /// Its `loadPriority` holds something that is not a whole number: left alone.
    Unreadable,
}

/// The outcome of [`reconcile`]: the file's new text when it changes, the record to keep, and what holds the favourite.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reconciled {
    pub text: Option<String>,
    pub applied: Option<Applied>,
    pub hold: Option<Hold>,
}

fn section(driver: &str) -> String {
    format!("driver_{driver}")
}

/// What `steamvr.vrsettings`'s text must become for `wanted` (the favourite's driver, `None`: SteamVR decides), given what
/// N4N0 wrote before (`applied`). [`reconcile_with`] without the copy of before.
pub fn reconcile(text: &str, wanted: Option<&str>, applied: Option<&Applied>) -> Result<Reconciled, String> {
    reconcile_with(text, wanted, applied, None)
}

/// Keys holding exactly [`FAVOURITE_PRIORITY`] that no record names, where the copy N4N0 made before its last write
/// (`before`) shows another value: N4N0 wrote them and its record was lost (a settings file lost, or the app stopped
/// between its two writes). Without that copy, or where it shows the same value, the key is the person's own.
fn lost_records(root: &serde_json::Value, before: Option<&str>, applied: Option<&Applied>) -> Vec<Applied> {
    let Some(before) = before.and_then(|b| serde_json::from_str::<serde_json::Value>(b.trim_start_matches('\u{feff}')).ok()) else { return Vec::new() };
    let Some(sections) = root.as_object() else { return Vec::new() };
    let mut out = Vec::new();
    for (name, block) in sections {
        let Some(driver) = name.strip_prefix("driver_") else { continue };
        if block["loadPriority"].as_i64() != Some(FAVOURITE_PRIORITY) || applied.is_some_and(|a| a.driver == driver) {
            continue;
        }
        let previous = match &before[name.as_str()]["loadPriority"] {
            serde_json::Value::Null => None,
            v => match v.as_i64() {
                Some(n) if n != FAVOURITE_PRIORITY => Some(n),
                _ => continue,
            },
        };
        out.push(Applied { driver: driver.to_string(), previous, wrote: FAVOURITE_PRIORITY });
    }
    out
}

/// What `steamvr.vrsettings`'s text must become for `wanted`, given what N4N0 wrote before (`applied`, and the copy of
/// the file before its last write, `before`). Rules (notes-headset.md, H5 to H9 and "After the review"):
/// - only `driver_<d>.loadPriority` changes, and only by [`edit_text`] (every other byte stays);
/// - a favourite that goes takes its key back to the value before, only if the key still holds what N4N0 wrote; anything
///   else there (another number, text) is someone's own and stays (the record goes);
/// - a key N4N0 wrote whose record was lost ([`lost_records`]) is treated as recorded;
/// - a favourite whose key holds less than [`FAVOURITE_PRIORITY`] (or nothing) gets it, the value there kept as the one
///   before; a key already at or above it, not N4N0's, is the person's own and is left (nothing recorded);
/// - `forcedDriver` set (to any driver: it alone decides), or the favourite's driver switched off: nothing written for the
///   favourite (a value written before stays recorded, so that clearing takes it back).
pub fn reconcile_with(text: &str, wanted: Option<&str>, applied: Option<&Applied>, before: Option<&str>) -> Result<Reconciled, String> {
    let root: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|_| "SteamVR's settings file is not JSON")?;
    let mut text_now = text.to_string();
    let mut changed = false;
    let mut record = None;
    for a in applied.cloned().into_iter().chain(lost_records(&root, before, applied)) {
        if Some(a.driver.as_str()) == wanted {
            record = Some(a);
            continue;
        }
        // The favourite that went (or changed): its key back, when it is still N4N0's value.
        if read_value(&text_now, &section(&a.driver), "loadPriority") == Some(Value::Int(a.wrote)) {
            let back = a.previous.map_or(Value::Absent, Value::Int);
            text_now = edit_text(&text_now, &section(&a.driver), "loadPriority", &back).map_err(|e| format!("{e:?}"))?;
            changed = true;
        }
    }
    let mut hold = None;
    if let Some(driver) = wanted {
        let forced = root["steamvr"]["forcedDriver"].as_str().unwrap_or_default();
        if !forced.is_empty() {
            // Forced to the favourite's own driver: it is that headset already, nothing to add.
            hold = (!forced.eq_ignore_ascii_case(driver)).then(|| Hold::Forced(forced.to_string()));
        } else if root[section(driver)]["enable"].as_bool() == Some(false) {
            hold = Some(Hold::DriverOff);
        } else {
            match read_value(&text_now, &section(driver), "loadPriority") {
                Some(Value::Int(n)) if record.as_ref().is_some_and(|a| a.wrote == n) => {}
                Some(Value::Int(n)) if n >= FAVOURITE_PRIORITY => record = None,
                Some(now @ (Value::Int(_) | Value::Absent)) => {
                    let previous = match now {
                        Value::Int(n) => Some(n),
                        _ => None,
                    };
                    text_now = edit_text(&text_now, &section(driver), "loadPriority", &Value::Int(FAVOURITE_PRIORITY)).map_err(|e| format!("{e:?}"))?;
                    changed = true;
                    record = Some(Applied { driver: driver.to_string(), previous, wrote: FAVOURITE_PRIORITY });
                }
                Some(_) | None => {
                    hold = Some(Hold::Unreadable);
                    record = None;
                }
            }
        }
    }
    Ok(Reconciled { text: changed.then_some(text_now), applied: record, hold })
}

/// A file replaced whole: written beside it under a name of this writer's own, flushed, then moved over it (a reader sees
/// the old file or the new one, never a mix; two writers never share a temporary file).
pub fn write_whole(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let temp = path.with_file_name(format!("{name}.n4n0-{}-{n}.tmp", std::process::id()));
    let written = (|| {
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temp, path)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    written
}

/// [`reconcile_with`] on the file at `path`, before anything is written: its text now and the change to make.
#[derive(Clone, Debug)]
pub struct Plan {
    pub done: Reconciled,
    /// The file's text as read (what the copy of before keeps).
    pub was: String,
}

/// Reads `path` (and N4N0's copy of before, `backup`) and says what it must become. A missing file is an empty one.
pub fn plan_file(path: &Path, backup: &Path, wanted: Option<&str>, applied: Option<&Applied>) -> Result<Plan, String> {
    let was = match std::fs::read(path) {
        Ok(bytes) => String::from_utf8(bytes).map_err(|_| "SteamVR's settings file is not text")?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => "{}\n".to_string(),
        Err(e) => return Err(e.to_string()),
    };
    let before = std::fs::read_to_string(backup).ok();
    let done = reconcile_with(&was, wanted, applied, before.as_deref())?;
    Ok(Plan { done, was })
}

/// Writes what [`plan_file`] decided: the file as it was copied to `backup` (one copy, the latest), then the file itself
/// ([`write_whole`]). The caller has made sure SteamVR is not running and kept the record first.
pub fn commit_file(path: &Path, backup: &Path, plan: &Plan) -> Result<(), String> {
    let Some(new_text) = &plan.done.text else { return Ok(()) };
    if let Some(dir) = backup.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    write_whole(backup, plan.was.as_bytes()).map_err(|e| e.to_string())?;
    write_whole(path, new_text.as_bytes()).map_err(|e| e.to_string())
}

/// [`plan_file`] then [`commit_file`].
pub fn reconcile_file(path: &Path, backup: &Path, wanted: Option<&str>, applied: Option<&Applied>) -> Result<Reconciled, String> {
    let plan = plan_file(path, backup, wanted, applied)?;
    commit_file(path, backup, &plan)?;
    Ok(plan.done)
}

// ---------------------------------------------------------------------------------------------------- SteamVR's startup

/// A program SteamVR can start with itself (one of its startup overlay applications).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SteamVrApp {
    pub key: String,
    pub name: String,
    /// Its program (`launch_type` binary), absolute.
    pub binary: Option<PathBuf>,
    pub arguments: String,
    /// A Steam application's number (`steam.overlay.<n>`).
    pub steam_app: Option<u32>,
    /// SteamVR starts it with itself.
    pub autolaunch: bool,
}

/// N4N0's own keys: never among the tools.
pub fn is_own_key(key: &str) -> bool {
    key.to_lowercase().starts_with("cc.orbiters.")
}

/// SteamVR's startup overlay applications, as `appconfig.json` (`appconfig`) lists their manifests (read by `read`), in
/// that order, the first manifest naming a key winning as SteamVR's does; `autolaunch` says each one's switch. N4N0 is
/// left out.
pub fn steamvr_apps(appconfig: &str, read: impl Fn(&Path) -> Option<String>, autolaunch: impl Fn(&str) -> bool) -> Vec<SteamVrApp> {
    let Ok(config) = serde_json::from_str::<serde_json::Value>(appconfig.trim_start_matches('\u{feff}')) else { return Vec::new() };
    let mut out: Vec<SteamVrApp> = Vec::new();
    for manifest in config["manifest_paths"].as_array().into_iter().flatten().filter_map(|p| p.as_str()) {
        let path = Path::new(manifest);
        let Some(json) = read(path).and_then(|t| serde_json::from_str::<serde_json::Value>(t.trim_start_matches('\u{feff}')).ok()) else { continue };
        for app in json["applications"].as_array().into_iter().flatten() {
            let Some(key) = app["app_key"].as_str() else { continue };
            let overlay = matches!(&app["is_dashboard_overlay"], serde_json::Value::Bool(true)) || app["is_dashboard_overlay"].as_i64() == Some(1);
            if !overlay || is_own_key(key) || out.iter().any(|a| a.key.eq_ignore_ascii_case(key)) {
                continue;
            }
            let strings = &app["strings"];
            let name = strings["en_us"]["name"].as_str().or_else(|| strings.as_object()?.values().find_map(|s| s["name"].as_str())).unwrap_or(key).to_string();
            let binary = app["binary_path_windows"].as_str().filter(|_| app["launch_type"].as_str() != Some("url")).map(|b| {
                let b = Path::new(b);
                if b.is_absolute() { b.to_path_buf() } else { path.parent().unwrap_or(Path::new("")).join(b) }
            });
            let steam_app = key.strip_prefix("steam.overlay.").and_then(|n| n.parse().ok());
            out.push(SteamVrApp { key: key.to_string(), name, binary, arguments: app["arguments"].as_str().unwrap_or_default().to_string(), steam_app, autolaunch: autolaunch(key) });
        }
    }
    out
}

/// The file SteamVR keeps an application's startup switch in (its name keeps the manifest's case; SteamVR's keys do not).
fn vrappconfig_file(dir: &Path, key: &str) -> PathBuf {
    let wanted = format!("{key}.vrappconfig");
    std::fs::read_dir(dir)
        .ok()
        .and_then(|d| d.flatten().map(|e| e.path()).find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(&wanted))))
        .unwrap_or_else(|| dir.join(wanted))
}

/// Whether SteamVR starts `key` with itself, as its file says (no file: no).
pub fn autolaunch_in(dir: &Path, key: &str) -> bool {
    std::fs::read_to_string(vrappconfig_file(dir, key))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(t.trim_start_matches('\u{feff}')).ok())
        .and_then(|v| v["autolaunch"].as_bool())
        .unwrap_or(false)
}

/// Whether SteamVR started `key` by itself in its run that began at `since` (Unix seconds), as far as its file tells: it
/// noted a launch since, or the switch was on already and not written since (it notes no launch for the ones it starts itself).
pub fn started_by_steamvr(dir: &Path, key: &str, since: u64) -> bool {
    let file = vrappconfig_file(dir, key);
    let Some(v) = std::fs::read_to_string(&file).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(t.trim_start_matches('\u{feff}')).ok()) else { return false };
    let launched = v["last_launch_time"].as_str().and_then(|t| t.parse::<u64>().ok()).is_some_and(|t| t >= since);
    let written = std::fs::metadata(&file).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs());
    launched || v["autolaunch"].as_bool() == Some(true) && written.is_some_and(|at| at < since)
}

/// Sets SteamVR's startup switch of `key` in its file (only `autolaunch`; the file made when there is none). The caller has
/// made sure SteamVR is not running: it keeps these in memory and writes them itself. Its errors say to the log what failed, never where.
pub fn set_autolaunch_in(dir: &Path, key: &str, on: bool) -> anyhow::Result<()> {
    use crate::app_log::fault;
    let path = vrappconfig_file(dir, key);
    let system = |what: &'static str, e: std::io::Error| fault(what, e.raw_os_error().map(i64::from), e);
    let text = match std::fs::read(&path) {
        Ok(bytes) => String::from_utf8(bytes).map_err(|_| fault("its file is not text", None, format!("{} is not text", path.display())))?, // i18n: not shown (the log)
        // As SteamVR writes one.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => "{\n   \"last_launch_time\" : \"0\"\n}\n".to_string(),
        Err(e) => return Err(system("its file was not read, os error", e)), // i18n: not shown (the log)
    };
    let now = serde_json::from_str::<serde_json::Value>(text.trim_start_matches('\u{feff}')).map_err(|_| fault("its file is not JSON", None, format!("{} is not JSON", path.display())))?; // i18n: not shown (the log)
    if now["autolaunch"].as_bool() == Some(on) && path.exists() {
        return Ok(());
    }
    // A text edit: every other byte stays as SteamVR wrote it.
    let new_text = orbiters_booster::vrsettings::edit_top_text(&text, "autolaunch", &Value::Bool(on)).map_err(|e| fault("the switch has no place in its file", None, format!("{}: {e:?}", path.display())))?; // i18n: not shown (the log)
    write_whole(&path, new_text.as_bytes()).map_err(|e| system("its file was not written, os error", e)) // i18n: not shown (the log)
}

/// Steam's small square icon of application `app` (`appcache/librarycache/<n>/<40 hex>.jpg`), when Steam keeps it.
pub fn steam_icon(steam: &Path, app: u32) -> Option<PathBuf> {
    let dir = steam.join("appcache").join("librarycache").join(app.to_string());
    std::fs::read_dir(&dir).ok()?.flatten().map(|e| e.path()).find(|p| {
        let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        stem.len() == 40 && stem.chars().all(|c| c.is_ascii_hexdigit()) && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("jpg"))
    })
}

/// VRCFaceTracking's program in one of Steam's libraries (`steamapps/common/VRCFaceTracking`).
pub fn face_tracking_in(libraries: &[PathBuf]) -> Option<PathBuf> {
    libraries.iter().map(|l| l.join("steamapps").join("common").join("VRCFaceTracking").join("VRCFaceTracking.exe")).find(|p| p.is_file())
}

#[cfg(test)]
#[path = "vr_start_tests.rs"]
mod tests;
