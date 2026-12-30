//! What Space Calibrator and its forks keep of a calibration, read so that N4N0 leaves it alone (batch 1311).
//!
//! Read only: nothing here writes, starts or stops anything of theirs. The classic one and the fork that calibrates all the time keep
//! one text in the registry; the newest fork (Nova) keeps a file, and reads that text only where it has no file yet. What cannot be
//! read is said to be so, and is never taken for "not calibrated".

use orbiters_smooth::lineup::{Device, Kind};
use serde_json::Value;

/// All of theirs that was found.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Profile {
    /// Not read, or in no way known here.
    #[default]
    Unknown,
    /// Its calibrations, the one it goes by first.
    Of(Vec<Calibrated>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Calibrated {
    systems: [String; 2],
    /// It is measured anew all the time.
    continuous: bool,
    /// Its numbers, as one: another one is another calibration.
    mark: u64,
}

/// What it has for the systems that are here.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Theirs {
    Unknown,
    Nothing,
    Calibrated(u64),
    Continuous,
}

/// FNV-1a: the same in every version, for a number that is written down.
fn mark(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

/// The six numbers and the scale; `None` where one is missing.
fn numbers(of: &Value) -> Option<String> {
    let mut all = String::new();
    for key in ["roll", "yaw", "pitch", "x", "y", "z"] {
        // (Written again, a number may end otherwise.)
        all += &format!("{:.0} ", of.get(key)?.as_f64()? * 1e4);
    }
    Some(all)
}

fn calibrated(systems: [&str; 2], place: &Value, scale: Option<&Value>, continuous: bool) -> Option<Calibrated> {
    let scale = scale.and_then(Value::as_f64).unwrap_or(1.0);
    let text = format!("{} {} {}{:.0}", systems[0], systems[1], numbers(place)?, scale * 1e4).replace("-0 ", "0 ");
    Some(Calibrated { systems: systems.map(str::to_string), continuous, mark: mark(&text) })
}

/// The registry's text; `None` where it is not what is known.
fn classic(text: &str) -> Option<Vec<Calibrated>> {
    let text = text.trim_matches(|c: char| c.is_whitespace() || c == '\0');
    if text.is_empty() {
        return Some(Vec::new()); // What it writes where nothing is calibrated.
    }
    let all: Value = serde_json::from_str(text).ok()?;
    let one = |p: &Value| {
        let on = |(key, is): (&String, &Value)| key.contains("continuous") && !key.contains("quash") && (is.as_bool() == Some(true) || is.as_f64().is_some_and(|n| key.starts_with("autostart") && n != 0.0));
        let systems = [p.get("reference_tracking_system")?.as_str()?, p.get("target_tracking_system")?.as_str()?];
        calibrated(systems, p, p.get("scale"), p.as_object()?.iter().any(on))
    };
    all.as_array()?.iter().map(one).collect()
}

/// Nova's file; `None` where it is not what is known.
fn nova(text: &str) -> Option<Vec<Calibrated>> {
    let all: Value = serde_json::from_str(text).ok()?;
    let system = |c: &Value, which: &str| c.get(which).and_then(|d| d.get("tracking_system")).and_then(Value::as_str).unwrap_or_default().to_string();
    let mut found = Vec::new();
    for c in all.get("calibrations")?.as_array()? {
        let systems = [system(c, "reference_device"), system(c, "target_device")];
        // One that is not used, or was only begun.
        if c.get("is_active")?.as_bool()? && systems.iter().all(|s| !s.is_empty()) {
            let continuous = c.get("continuous").and_then(|c| c.get("is_active")).and_then(Value::as_bool) == Some(true);
            found.push(calibrated([&systems[0], &systems[1]], c.get("calibrated_transform")?, c.get("scale"), continuous)?);
        }
    }
    Some(found)
}

/// Both of theirs, each `Err` where it is there and could not be read and `None` where there is none.
fn both(file: Result<Option<String>, ()>, registry: Result<Option<String>, ()>) -> Profile {
    let read = || {
        let mut all = file.ok()?.map_or(Some(Vec::new()), |text| nova(&text))?;
        all.append(&mut registry.ok()?.map_or(Some(Vec::new()), |text| classic(&text))?);
        Some(all)
    };
    read().map_or(Profile::Unknown, Profile::Of)
}

impl Profile {
    /// What it has for the headset here and a device of another system.
    pub fn theirs(&self, devices: &[Device]) -> Theirs {
        let Profile::Of(all) = self else { return Theirs::Unknown };
        let Some(home) = devices.iter().find(|d| d.kind == Kind::Head).map(|d| d.system.as_str()) else { return Theirs::Unknown };
        let other = |system: &str| system != home && devices.iter().any(|d| d.kind != Kind::Fixed && d.system == system);
        let mut here = all.iter().filter(|c| (c.systems[0] == home && other(&c.systems[1])) || (c.systems[1] == home && other(&c.systems[0]))).peekable();
        match here.peek() {
            None => Theirs::Nothing,
            Some(c) if c.continuous => Theirs::Continuous,
            // (Of a file and a text left from before it, either may be the one in use.)
            Some(_) => Theirs::Calibrated(here.fold(0, |all, c| all.rotate_left(7) ^ c.mark)),
        }
    }
}

/// Reads them now. Never in the VR sandbox, whose Space Calibrator is a stand-in: what is found would be the person's own.
#[cfg(all(windows, not(test)))]
pub fn read() -> Profile {
    if crate::steamvr_start::sandbox_test_app() {
        return Profile::Unknown;
    }
    let file = match orbiters_update::roaming_data_dir().map(|dir| std::fs::read_to_string(dir.join("space-calibrator").join("config.json"))) {
        Some(Ok(text)) => Ok(Some(text)),
        Some(Err(e)) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        _ => Err(()),
    };
    both(file, registry())
}
#[cfg(any(not(windows), test))]
pub fn read() -> Profile {
    Profile::Unknown
}

#[cfg(all(windows, not(test)))]
fn registry() -> Result<Option<String>, ()> {
    use windows::core::w;
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND};
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};
    let (key, name) = (w!(r"Software\Classes\Local Settings\Software\OpenVR-SpaceCalibrator"), w!("Config")); // i18n: not shown (a registry value)
    let mut size = 0u32;
    // SAFETY: only the size is asked for; the names are static.
    let status = unsafe { RegGetValueW(HKEY_CURRENT_USER, key, name, RRF_RT_REG_SZ, None, None, Some(&mut size)) };
    if status == ERROR_FILE_NOT_FOUND || status == ERROR_PATH_NOT_FOUND {
        return Ok(None);
    }
    if status.is_err() || size > 1 << 24 {
        return Err(());
    }
    let mut text = vec![0u16; size as usize / 2 + 1];
    let mut size = std::mem::size_of_val(text.as_slice()) as u32;
    // SAFETY: the buffer and its size are passed. One that grew meanwhile is refused, and read the next time.
    let status = unsafe { RegGetValueW(HKEY_CURRENT_USER, key, name, RRF_RT_REG_SZ, None, Some(text.as_mut_ptr().cast()), Some(&mut size)) };
    status.is_ok().then(|| Some(String::from_utf16_lossy(&text[..size as usize / 2]))).ok_or(())
}

#[cfg(test)]
pub(super) mod made_up {
    use super::*;

    /// The registry's text as the classic one writes it.
    pub fn text(reference: &str, target: &str, yaw: f64, more: &str) -> String {
        format!(r#"[{{"calibration_speed":0,"chaperone":{{"auto_apply":true,"geometry":[],"play_space_size":[2,2],"standing_center":[1,0]}},"pitch":0.4,"reference_tracking_system":"{reference}","roll":-1.25,"scale":1,"target_tracking_system":"{target}","x":106.0,"y":-0.0,"yaw":{yaw},"z":-200.5{more}}}]"#)
    }

    pub fn profile(text: &str) -> Profile {
        both(Ok(None), Ok(Some(text.into())))
    }
}

#[cfg(test)]
mod tests {
    use super::made_up::{profile, text};
    use super::*;

    fn room(tracker: &str) -> Vec<Device> {
        let d = |index, kind, system: &str| Device { index, kind, system: system.into(), serial: String::new() };
        vec![d(0, Kind::Head, "oculus"), d(1, Kind::Hand, "oculus"), d(4, Kind::Fixed, "lighthouse"), d(5, Kind::Tracker, tracker)]
    }

    #[test]
    fn a_calibration_is_told_from_none_from_another_pair_s_and_from_what_cannot_be_read() {
        let here = room("lighthouse");
        let of = |text: &str| profile(text).theirs(&here);
        let made = text("oculus", "lighthouse", 117.5, "");
        let Theirs::Calibrated(mark) = of(&made) else { panic!("{:?}", of(&made)) };
        // Saved again as it was, the numbers' ends included; and made anew.
        assert_eq!(of(&made.replace("-200.5", "-200.50000000000003").replace("-0.0", "0")), Theirs::Calibrated(mark));
        assert_ne!(of(&text("oculus", "lighthouse", 117.8, "")), Theirs::Calibrated(mark));
        // An older version wrote neither a scale nor a speed.
        assert!(matches!(of(r#"[{"reference_tracking_system":"oculus","target_tracking_system":"lighthouse","roll":0,"yaw":90,"pitch":0,"x":1,"y":2,"z":3}]"#), Theirs::Calibrated(_)));
        // Its calibration for another headset, or trackers that are not here.
        assert_eq!(of(&text("holographic", "lighthouse", 1.0, "")), Theirs::Nothing);
        assert_eq!(profile(&made).theirs(&room("slime")), Theirs::Nothing, "a base station alone is no device to move");
        assert_eq!(of(""), Theirs::Nothing);
        assert_eq!(both(Ok(None), Ok(None)).theirs(&here), Theirs::Nothing);
        for broken in ["{", "[{}]", "12", &made.replace("\"yaw\":117.5", "\"yaw\":null"), &made[..60]] {
            assert_eq!(of(broken), Theirs::Unknown, "{broken}");
        }
        assert_eq!(both(Ok(None), Err(())).theirs(&here), Theirs::Unknown);
    }

    #[test]
    fn one_that_calibrates_all_the_time_is_known_by_it() {
        let of = |more: &str| profile(&text("oculus", "lighthouse", 3.0, more)).theirs(&room("lighthouse"));
        assert_eq!(of(r#","autostart_continuous_calibration":true,"quash_target_in_continuous":false"#), Theirs::Continuous);
        assert!(matches!(of(r#","autostart_continuous_calibration":false,"quash_target_in_continuous":true,"alignment_params":{"continuousCalibrationThreshold":1.5}"#), Theirs::Calibrated(_)));
    }

    #[test]
    fn nova_s_file_goes_before_the_text_it_was_made_from() {
        let file = |active: bool, continuous: bool| {
            Ok(Some(format!(r#"{{"dataVersion":2,"ui_locale":"system","calibrations":[{{"is_active":{active},"calibrated_transform":{{"x":1.0,"y":0.0,"z":2.0,"yaw":90.0,"pitch":0.0,"roll":0.0}},"scale":1.0,"continuous":{{"is_active":{continuous},"hide_reference_tracker":false}},"reference_device":{{"model":"","serial":"","tracking_system":"oculus"}},"target_device":{{"model":"","serial":"","tracking_system":"lighthouse"}}}}]}}"#)))
        };
        let here = room("lighthouse");
        let old = || Ok(Some(text("oculus", "lighthouse", 3.0, r#","autostart_continuous_calibration":true"#)));
        assert!(matches!(both(file(true, false), old()).theirs(&here), Theirs::Calibrated(_)));
        assert_eq!(both(file(true, true), Ok(None)).theirs(&here), Theirs::Continuous);
        assert_eq!(both(file(false, false), Ok(None)).theirs(&here), Theirs::Nothing);
        assert_eq!(both(Ok(Some("{".into())), Ok(None)).theirs(&here), Theirs::Unknown);
    }
}
