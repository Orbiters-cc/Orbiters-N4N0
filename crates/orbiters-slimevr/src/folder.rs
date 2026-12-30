//! The server's own folder. It reads its settings once, when it starts, and writes over them while it runs: all here is for a server
//! that does not run.
//!
//! Its files are JSON with a version in each; it ignores what it does not know, and starts anew with a file it cannot read, which would
//! lose the person's setup. So a file is changed where needed and otherwise left as it is, and nothing goes in that this version of the
//! server does not know.

use crate::{link::part_of, server::private, Setup};
use orbiters_trackers::{
    record::{Body, Mounting, Tracker, Word},
    Part, Source,
};
use serde_json::{json, Map, Value};
use solarxr_protocol::{datatypes::BodyPart, rpc::SkeletonBone};
use std::io;
use std::path::{Path, PathBuf};

const DEVICES: &str = "config/devices.json";
const USER: &str = "config/user/default.json";
const SETTINGS: &str = "config/settings/default.json";
const GLOBAL: &str = "config/global.json";

/// Before each start: what makes it a quiet child, whatever a file says.
pub(crate) fn prepare(setup: &Setup) -> io::Result<()> {
    let folder = &setup.folder;
    private(folder)?;
    // It takes `config` and `logs` of the folder it starts in, where both are there, over the person's.
    for name in ["config/user", "config/settings", "logs", "home", "tmp"] {
        std::fs::create_dir_all(folder.join(name))?;
    }
    keep_newest_logs(&folder.join("logs"));

    change(&folder.join(GLOBAL), 1, |f| {
        f.insert("selectedUserProfile".into(), json!("default"));
        f.insert("selectedSettingsProfile".into(), json!("default"));
        // Nobody asked the person whether their errors may go to SlimeVR.
        inside(f, "errorReporting").insert("consent".into(), json!("DENIED"));
    })?;
    change(&folder.join(SETTINGS), 2, |f| {
        inside(f, "trackersConfig").insert("trackerPort".into(), json!(setup.port));
        inside(f, "hidConfig").insert("trackersOverHid".into(), json!(setup.receivers));
        // What the body does goes to N4N0 alone, which passes it on to the game.
        inside(f, "vrcOscConfig").insert("enabled".into(), json!(false));
        inside(f, "vmcConfig").insert("enabled".into(), json!(false));
        *inside(f, "driverConfig") = Map::from_iter([("enabled".into(), json!(true)), ("sendVelocity".into(), json!(true))]);
        // On Windows it would take these keys from every program.
        f.insert("keybinds".into(), json!([]));
        let resets = inside(f, "resetsConfig");
        resets.insert("saveMountingReset".into(), json!(true));
        // Until one is chosen it passes over a mounting reset without a word.
        if matches!(resets.get("mountingMethod").and_then(Value::as_str), None | Some("UNKNOWN")) {
            resets.insert("mountingMethod".into(), json!("POSE"));
        }
    })
}

/// It begins a log at each start and never clears them away.
fn keep_newest_logs(folder: &Path) {
    let mut logs: Vec<PathBuf> = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path()).collect();
    logs.sort_by_key(|p| std::cmp::Reverse(p.metadata().and_then(|m| m.modified()).ok()));
    for old in logs.iter().skip(5) {
        let _ = std::fs::remove_file(old);
    }
}

/// The person's setup as records for the sync.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Records {
    /// SlimeVR's trackers, each with [`Source::Slime`].
    pub trackers: Vec<Tracker>,
    pub body: Option<Body>,
}

/// What the folder holds. Also while the server runs, where it is what was so up to two seconds ago.
pub fn take(folder: &Path) -> io::Result<Records> {
    let devices = read(&folder.join(DEVICES))?;
    let accepted: Vec<&str> = devices["allowedUdpDevices"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let mut trackers: Vec<Tracker> = Vec::new();
    for (serial, kept) in devices["trackers"].as_object().into_iter().flatten().filter(|(serial, _)| synced(serial)) {
        let mut t = Tracker::new(serial, Source::Slime);
        t.part = kept["bodyPart"].as_str().map(str::to_lowercase).map(|name| Part::named(&name).map_or(Word::Other(name), Word::Known));
        t.name = kept["customName"].as_str().map(String::from);
        t.accepted = device(serial).is_none_or(|d| accepted.contains(&d));
        let (turn, found) = (turn_of(&kept["mountingOrientation"]), turn_of(&kept["mountingResetOrientation"]));
        t.mounting = Some(Mounting { turn, by_hand: kept["forceManualMounting"] == true, found, more: Map::new() });
        t.compass = kept["magEnabled"].as_bool();
        trackers.push(t);
    }
    // Accepted, and not switched on since.
    for device in accepted {
        if !trackers.iter().any(|t| self::device(&t.serial) == Some(device)) {
            trackers.push(Tracker { accepted: true, ..Tracker::new(&format!("udp:{device}:0"), Source::Slime) });
        }
    }
    let user = read(&folder.join(USER))?;
    let body = user["userHeight"].as_f64().map(|eyes| {
        let bones = user["proportions"].as_object().into_iter().flatten().filter_map(|(name, v)| Some((name.to_lowercase(), v.as_f64()? as f32))).collect();
        Body { eyes: Some(eyes as f32), bones, ..Body::default() }
    });
    Ok(Records { trackers, body })
}

/// Puts records in, before the server starts. `gone`: serials taken away elsewhere. Others' trackers and what nobody knows here are
/// passed over; what the server has besides stays.
pub fn put(setup: &Setup, records: &Records, gone: &[String]) -> io::Result<()> {
    private(&setup.folder)?;
    let known_part = |part: &Option<Word<Part>>| match part {
        None => Some(Value::Null),
        Some(Word::Known(part)) => part_of(*part).variant_name().map(|n| json!(n)),
        Some(Word::Other(name)) => BodyPart::ENUM_VALUES.iter().filter_map(|b| b.variant_name()).find(|n| n.to_lowercase() == *name).map(|n| json!(n)),
    };
    change(&setup.folder.join(DEVICES), 2, |f| {
        let mut accepted: Vec<String> =
            f.get("allowedUdpDevices").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(String::from).collect();
        let kept = inside(f, "trackers");
        for t in records.trackers.iter().filter(|t| synced(&t.serial) && t.source.known() == Some(Source::Slime)) {
            let to = inside(kept, &t.serial);
            // (A part only a newer server knows: this one has the tracker without it.)
            to.insert("bodyPart".into(), known_part(&t.part).unwrap_or_default());
            to.insert("customName".into(), json!(t.name));
            if let Some(m) = &t.mounting {
                if let Some(turn) = m.turn.and_then(turn_json) {
                    to.insert("mountingOrientation".into(), turn);
                }
                to.insert("mountingResetOrientation".into(), m.found.and_then(turn_json).unwrap_or_default());
                to.insert("forceManualMounting".into(), json!(m.by_hand));
            }
            if let Some(compass) = t.compass {
                to.insert("magEnabled".into(), json!(compass));
            }
            if let Some(device) = device(&t.serial).filter(|d| t.accepted && !accepted.iter().any(|a| a == d)) {
                accepted.push(device.into());
            }
        }
        for serial in gone {
            kept.remove(serial);
            // Its device goes with the last tracker on it.
            if let Some(device) = device(serial).filter(|d| !kept.keys().any(|k| self::device(k) == Some(d))) {
                accepted.retain(|a| a != device);
            }
        }
        f.insert("allowedUdpDevices".into(), json!(accepted));
    })?;
    let Some(body) = &records.body else { return Ok(()) };
    let sound = |v: &f32| v.is_finite() && v.abs() < 2.5;
    change(&setup.folder.join(USER), 1, |f| {
        if let Some(eyes) = body.eyes.filter(|e| (0.5..2.5).contains(e)) {
            f.insert("userHeight".into(), json!(eyes));
        }
        // Those not named follow from the height: the server fills them in.
        let bones = SkeletonBone::ENUM_VALUES.iter().filter_map(|b| b.variant_name());
        let named = bones.filter_map(|n| Some((n.to_string(), json!(body.bones.get(&n.to_lowercase()).filter(|v| sound(v))?))));
        f.insert("proportions".into(), Value::Object(named.collect()));
    })
}

/// A real tracker's: `driver:` and the like are what programs of one computer told the server.
fn synced(serial: &str) -> bool {
    serial.starts_with("udp:") || serial.starts_with("hid:")
}

/// The address of a Wi-Fi tracker's device, which is what is accepted: `udp:<address>:<sensor>`.
fn device(serial: &str) -> Option<&str> {
    Some(serial.strip_prefix("udp:")?.rsplit_once(':')?.0)
}

fn turn_of(v: &Value) -> Option<[f32; 4]> {
    let one = |name: &str| v[name].as_f64().map(|n| n as f32);
    Some([one("x")?, one("y")?, one("z")?, one("w")?])
}

fn turn_json(q: [f32; 4]) -> Option<Value> {
    let length = q.iter().map(|v| v * v).sum::<f32>().sqrt();
    ((length - 1.0).abs() < 0.05).then(|| json!({ "x": q[0], "y": q[1], "z": q[2], "w": q[3] }))
}

/// The object under `name`, made if it is not there.
fn inside<'a>(f: &'a mut Map<String, Value>, name: &str) -> &'a mut Map<String, Value> {
    let v = f.entry(name).or_insert_with(|| json!({}));
    if !v.is_object() {
        *v = json!({});
    }
    v.as_object_mut().expect("made one above")
}

/// Null where there is no file.
fn read(path: &Path) -> io::Result<Value> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(io::Error::from),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Value::Null),
        Err(e) => Err(e),
    }
}

/// A new file gets `version`; one that is there keeps its own, by which the server brings it up to date. One that cannot be read is put
/// aside and begun anew, as the server would.
fn change(path: &Path, version: u32, with: impl FnOnce(&mut Map<String, Value>)) -> io::Result<()> {
    let old = match read(path) {
        Err(e) if e.kind() == io::ErrorKind::InvalidData || e.kind() == io::ErrorKind::UnexpectedEof => {
            std::fs::rename(path, path.with_extension("json.bak"))?;
            Value::Null
        }
        other => other?,
    };
    let mut f = match old {
        Value::Object(f) => f,
        _ => Map::from_iter([("version".to_string(), json!(version))]),
    };
    let before = f.clone();
    with(&mut f);
    if f == before {
        return Ok(());
    }
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let new = path.with_extension("json.new");
    std::fs::write(&new, serde_json::to_vec_pretty(&f)?)?;
    std::fs::rename(&new, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_go_in_beside_what_the_server_has_and_come_out_the_same() {
        let folder = tempfile::tempdir().unwrap();
        let setup = Setup { java: "".into(), jar: "".into(), folder: folder.path().into(), port: 6969, receivers: false };
        let theirs = json!({ "version": 2, "allowedUdpDevices": ["02:00:00:00:00:09"], "dongles": { "a": {} }, "trackers": {
            "udp:02:00:00:00:00:09:0": { "bodyPart": "HIP", "boneOffsets": { "HIP": 1 } }, "driver:n4n0-head": { "bodyPart": "HEAD" } } });
        std::fs::create_dir_all(folder.path().join("config")).unwrap();
        std::fs::write(folder.path().join(DEVICES), theirs.to_string()).unwrap();

        let mut foot = Tracker::new("udp:02:00:00:00:00:01:0", Source::Slime);
        foot.part = Some(Word::Known(Part::LeftFoot));
        foot.name = Some("Pied".into());
        foot.accepted = true;
        foot.mounting = Some(Mounting { turn: Some([0.0, 1.0, 0.0, 0.0]), by_hand: true, found: None, more: Map::new() });
        let toe = Tracker { part: Some(Word::Other("left_big_toe".into())), ..Tracker { serial: "udp:02:00:00:00:00:01:1".into(), ..foot.clone() } };
        let mut later = foot.clone();
        (later.serial, later.part) = ("udp:02:00:00:00:00:02:0".into(), Some(Word::Other("tail_tip".into())));
        let vive = Tracker::new("LHR-1", Source::BaseStations);
        let body = Body { eyes: Some(1.5), bones: [("upper_leg".to_string(), 0.4)].into(), ..Body::default() };
        put(&setup, &Records { trackers: vec![foot.clone(), toe.clone(), later.clone(), vive], body: Some(body.clone()) }, &[]).unwrap();

        let out = take(folder.path()).unwrap();
        let of = |serial: &str| out.trackers.iter().find(|t| t.serial == serial).unwrap();
        assert_eq!((of(&foot.serial), of(&toe.serial), out.body.as_ref()), (&foot, &toe, Some(&body)));
        assert_eq!(of(&later.serial).part, None, "a part this server does not know would not be read");
        assert_eq!(out.trackers.len(), 4, "neither the headset's nor another kind's: {:?}", out.trackers);
        let file = read(&folder.path().join(DEVICES)).unwrap();
        assert_eq!(file["trackers"]["udp:02:00:00:00:00:09:0"], theirs["trackers"]["udp:02:00:00:00:00:09:0"]);
        assert_eq!(file["dongles"], theirs["dongles"]);

        // Taken away on another computer: the device stays accepted while one of its trackers is.
        let gone = |serial: &str| {
            put(&setup, &Records::default(), &[serial.to_string()]).unwrap();
            read(&folder.path().join(DEVICES)).unwrap()["allowedUdpDevices"].to_string().contains("00:01\"")
        };
        assert!(gone(&foot.serial));
        assert!(!gone(&toe.serial));
    }
}
