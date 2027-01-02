//! The headset's and the controllers' models in the error reports (Enzo, 2027-01-01), so that a problem of one headset, or of one
//! way to reach it, can be told from the others'. Model names only, never a serial number: of what SteamVR says, a word goes
//! only if it is one of [`WORDS`]; any other becomes "?". It is read from a SteamVR that runs anyway, when a device comes or
//! goes, and kept in memory by the service, whose sender adds it to the reports made meanwhile.

use crate::locks::*;
use serde::{Deserialize, Serialize};
use std::sync::Mutex;

/// What the makers and the models of headsets and controllers are called.
const WORDS: [&str; 109] = [
    "3dof", "6dof", "acer", "aero", "air", "air3", "asus", "beyond", "bigscreen", "bytedance", "controller", "controllers", "cosmos", "crystal", "cv1",
    "dell", "dpvr", "dream", "e3", "e4", "elite", "emulated", "explorer", "eye", "facebook", "finch", "focus", "frame", "fujitsu", "gear", "generic",
    "go", "headset", "hmd", "holographic", "hp", "htc", "huawei", "index", "iq", "knuckles", "lenovo", "light", "lighthouse", "link", "lynx", "max", "medion",
    "meta", "microsoft", "mirage", "mixed", "motion", "mr", "ms", "mv", "neo", "nolo", "oculus", "odyssey", "oneplus", "os", "other", "pc", "pico", "pimax",
    "play", "playstation", "plus", "portal", "pro", "ps", "psvr", "psvr2", "quest", "r1", "reality", "reverb", "rift", "s", "samsung", "sense", "slim",
    "sony", "steam", "steamvr", "streaming", "super", "sword", "touch", "ultra", "valve", "varjo", "virtual", "vision", "visor", "vive", "vr", "vr1",
    "vrgineers", "windows", "wireless", "wmr", "xr", "xr3", "xr4", "xreal", "xtal", "yvr",
];
const HANDS: [&str; 4] = ["left", "right", "hand", "gen"];
/// What is sent of a name with no word that is known.
const OTHER: &str = "other"; // i18n: not shown (a report)
const UNKNOWN: &str = "?";
/// SteamVR's names hold at most six words or so.
const WORDS_MAX: usize = 8;

/// The ways a headset is reached, as they are named in a report.
pub const CHAINS: [&str; 7] = ["SteamVR tracking", "Meta Link", "Virtual Desktop", "Steam Link", "ALVR", "Windows Mixed Reality", "Pico Connect"]; // i18n: not shown (a report)

/// The models in use.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct VrModels {
    pub maker: String,
    pub headset: String,
    /// The hands' controllers', the same name once.
    pub controllers: Vec<String>,
    /// One of [`CHAINS`]; empty: not known.
    pub chain: String,
}

fn known(word: &str) -> bool {
    WORDS.contains(&word) || HANDS.contains(&word)
}

/// A model's number beside its name: "2", "3S", "8KX", "G2", "II".
fn number(word: &str) -> bool {
    let digits = word.chars().filter(char::is_ascii_digit).count();
    word == "ii" || (word.len() <= 3 && (1..=2).contains(&digits) && word.chars().all(|c| c.is_ascii_alphanumeric()))
}

/// `name` with the words that are known and one short number right after such a word, two in all; a run of others is one "?". Nothing of `name` is left
/// but those: "Meta Quest 3" stays, "1WMHH000X00000" is "other". Empty stays empty.
pub fn cleaned(name: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    let (mut any, mut numbers, mut after_known) = (false, 0, false);
    for word in name.split(|c: char| c.is_whitespace() || "_-().,/".contains(c)).filter(|w| !w.is_empty()).take(WORDS_MAX) {
        let low = word.to_ascii_lowercase();
        // "Quest2", "Quest3S", "Neo3": the number joined to the name.
        let letters = low.trim_end_matches('s').trim_end_matches(|c: char| c.is_ascii_digit());
        let joined = letters.len() > 2 && letters.len() < low.len() && known(letters) && number(&low[letters.len()..]);
        if known(&low) || joined {
            out.push(word);
            (any, after_known) = (true, !joined);
            numbers += usize::from(joined);
        } else if after_known && numbers < 2 && number(&low) {
            out.push(word);
            (numbers, after_known) = (numbers + 1, false);
        } else {
            if out.last() != Some(&UNKNOWN) {
                out.push(UNKNOWN);
            }
            after_known = false;
        }
    }
    match (out.is_empty(), any) {
        (true, _) => String::new(),
        (_, false) => OTHER.to_string(),
        _ => out.join(" "),
    }
}

impl VrModels {
    /// From SteamVR's own words.
    pub fn of(maker: &str, headset: &str, controllers: &[String], chain: Option<&str>) -> Self {
        let mut hands: Vec<String> = controllers.iter().map(|c| cleaned(c)).filter(|c| !c.is_empty()).collect();
        hands.dedup();
        hands.truncate(2);
        let chain = chain.filter(|c| CHAINS.contains(c)).unwrap_or_default().to_string();
        Self { maker: cleaned(maker), headset: cleaned(headset), controllers: hands, chain }
    }

    /// `browserInfo.vr` of a report; none when nothing is known.
    fn field(&self) -> Option<serde_json::Value> {
        // Cleaned again: another process said it.
        let clean = Self::of(&self.maker, &self.headset, &self.controllers, Some(&self.chain));
        let fields: serde_json::Map<String, serde_json::Value> =
            [("maker", clean.maker), ("headset", clean.headset), ("controllers", clean.controllers.join(", ")), ("chain", clean.chain)]
                .into_iter()
                .filter(|(_, value)| !value.is_empty())
                .map(|(name, value)| (name.to_string(), value.into()))
                .collect();
        (!fields.is_empty()).then(|| fields.into())
    }
}

/// The models of a run of SteamVR, and from when to when (seconds since 1970) a report is of it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Session {
    models: VrModels,
    from: i64,
    until: Option<i64>,
}

/// SteamVR is asked some time after its start, and a report of its end is made a little after it.
const BEFORE: i64 = 120;
const AFTER: i64 = 30;

static NOW: Mutex<Option<Session>> = Mutex::new(None);

/// What SteamVR says now (the service's).
pub fn set(models: VrModels) {
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    let mut held = NOW.locked();
    *held = Some(Session::next(held.take(), models, now));
}

/// SteamVR runs no more.
pub fn over() {
    if let Some(session) = NOW.locked().as_mut() {
        session.until.get_or_insert(time::OffsetDateTime::now_utc().unix_timestamp());
    }
}

pub(super) fn current() -> Option<Session> {
    NOW.locked().clone()
}

/// The headset driver's code from SteamVR's tracking system name: 1 lighthouse (SteamVR tracking), 2 oculus (Oculus Link / Air
/// Link), 3 Virtual Desktop, 4 Steam Link, 5 ALVR, 6 Windows Mixed Reality, 7 Pico streaming, 8 a null or test driver, 0 other.
pub fn driver_code(tracking_system: &str) -> u8 {
    let n = tracking_system.to_ascii_lowercase().replace([' ', '_', '-'], "");
    if n.contains("lighthouse") {
        1
    } else if n.contains("virtualdesktop") {
        3
    } else if n.contains("oculus") {
        2
    } else if n.contains("vrlink") || n.contains("steamlink") {
        4
    } else if n.contains("alvr") {
        5
    } else if n.contains("holographic") || n.contains("windowsmr") {
        6
    } else if n.contains("pico") {
        7
    } else if n.contains("null") || n.contains("sandbox") || n.contains("orbiters") {
        8
    } else {
        0
    }
}

impl Session {
    #[cfg(test)]
    pub(super) fn begun(models: VrModels) -> Self {
        Self { models, from: 0, until: None }
    }

    fn next(held: Option<Session>, models: VrModels, now: i64) -> Self {
        // A controller that came later: the same run goes on.
        let from = held.filter(|s| s.until.is_none()).map_or(now - BEFORE, |s| s.from);
        Self { models, from, until: None }
    }

    /// `browserInfo.vr` of a report made at `at` (RFC 3339), when SteamVR ran then.
    pub(super) fn field(&self, at: &str) -> Option<serde_json::Value> {
        let at = time::OffsetDateTime::parse(at, &time::format_description::well_known::Rfc3339).ok()?.unix_timestamp();
        (at >= self.from && self.until.is_none_or(|until| at <= until + AFTER)).then(|| self.models.field()).flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_names_stay() {
        for name in ["Meta Quest 3", "Oculus Quest2", "Meta Quest 3S", "Oculus Quest Pro", "Index", "Knuckles Left", "Vive MV", "PICO 4 Ultra", "Pimax Crystal Light",
            "Pimax 8KX", "Pico Neo 3 Link", "Pimax Vision 8K Plus", "HP Reverb VR Headset G2", "Vive Pro 2", "Oculus Rift S", "Oculus Rift CV1", "Varjo Aero", "Lenovo Explorer", "PlayStation VR2"] {
            assert_eq!(cleaned(name), name);
        }
        assert_eq!(cleaned("Oculus Quest Pro (Left Controller)"), "Oculus Quest Pro Left Controller");
        assert_eq!(cleaned("VIVE_Pro MV"), "VIVE Pro MV");
        assert_eq!(cleaned("Vive. MV"), "Vive MV");
        assert_eq!(cleaned(""), "");
    }

    #[test]
    fn no_serial_number_name_or_path_goes() {
        for (said, sent) in [
            ("1WMHH000X00000", "other"),
            ("LHR-0A1B2C3D", "other"),
            ("230YC00TST00AB", "other"),
            ("12 34 56 78 90", "other"),
            ("Mira's Headset 7", "? Headset 7"),
            ("Mira Vale", "other"),
            ("C:\\Users\\mira\\driver", "other"),
            ("/home/mira/quest", "? quest"),
            ("mira@example.com", "other"),
            ("192.168.1.20", "other"),
            ("Quest 1WMHH000X00000 12", "Quest ?"),
            ("Quest-12-34-56-78", "Quest 12 ?"),
            ("Quest2 12 34", "Quest2 ?"),
            ("Quest1234567", "other"),
            ("Quest Pro LHR-0A1B2C3D", "Quest Pro ?"),
            ("Meta Quest 3\u{0}\u{1F600}", "Meta Quest ?"),
            ("Индекс", "other"),
        ] {
            assert_eq!(cleaned(said), sent, "{said:?}");
        }
        // Whatever is said, only known words and short numbers go; and what is clean stays as it is.
        for said in ["Quest 3 serial 340YC10G9V0042", "index.LHB-77E1F00D", "VIVE Controller Pro MV FA97X0000001"] {
            let sent = cleaned(said);
            assert!(!sent.contains("340YC") && !sent.contains("77E1") && !sent.contains("FA97") && !sent.contains("serial"), "{sent}");
            assert_eq!(cleaned(&sent), sent);
        }
        let long = "Quest ".repeat(500);
        assert!(cleaned(&long).len() < 60);
    }

    #[test]
    fn the_words_are_short_and_hold_no_number_of_a_device() {
        assert!(WORDS.iter().chain(&HANDS).all(|w| w.len() <= 12 && *w == w.to_ascii_lowercase() && w.chars().filter(char::is_ascii_digit).count() <= 1));
    }

    #[test]
    fn a_report_names_them_only_while_steamvr_ran() {
        let hands = ["Oculus Quest Pro (Left Controller)".to_string(), "Oculus Quest Pro (Right Controller)".to_string()];
        let models = VrModels::of("Oculus", "Meta Quest Pro", &hands, Some("Virtual Desktop"));
        let noon = 1_798_804_800; // 2027-01-01T12:00:00Z
        let mut session = Session::next(None, models.clone(), noon);
        let field = session.field("2027-01-01T12:05:00Z").unwrap();
        assert_eq!(
            field,
            serde_json::json!({"maker": "Oculus", "headset": "Meta Quest Pro", "controllers": "Oculus Quest Pro Left Controller, Oculus Quest Pro Right Controller", "chain": "Virtual Desktop"})
        );
        assert!(session.field("2027-01-01T11:59:00Z").is_some(), "while it started");
        assert_eq!(session.field("2027-01-01T11:00:00Z"), None, "a report that waited from before");
        assert_eq!(session.field("no time"), None);
        session.until = Some(noon + 600);
        assert!(session.field("2027-01-01T12:10:20Z").is_some(), "of its end");
        assert_eq!(session.field("2027-01-01T12:20:00Z"), None, "after it");
        // The same controllers' name once, a chain that is none of ours left out, and nothing known: no field.
        let same = VrModels::of("", "Index", &["Knuckles".into(), "Knuckles".into()], Some("C:\\somewhere"));
        assert_eq!(same.field().unwrap(), serde_json::json!({"headset": "Index", "controllers": "Knuckles"}));
        assert_eq!(VrModels::default().field(), None);
        // What another process says is cleaned here too.
        let raw = VrModels { maker: String::new(), headset: "LHR-0A1B2C3D".into(), controllers: vec!["1WMHH000X00000".into()], chain: "1WMHH000X00000".into() };
        assert_eq!(raw.field().unwrap(), serde_json::json!({"headset": "other", "controllers": "other"}));
    }
}
