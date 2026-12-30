//! What a member's computers tell each other of their trackers, so that they are set up once. One item of kind [`KIND`] in the sync for
//! each tracker, one for the body's measures, one for the choices; the last change the sync server took wins, item by item.
//!
//! No position and no movement is ever in one, nor a port, a network name, a password or where the game listens: those belong to one
//! computer or one room. A serial is the person's own: only in the sealed items, never in a log.
//!
//! **Versions.** Every record has `v`. A newer computer may add fields without raising it, and all that is not known here is kept as it
//! came. A record with a higher `v` is still used where it can be read ([`read`]), but for how a tracker sits and how long the bones are: those
//! may mean something else by then, and would put a leg wrong. It is never written back ([`change`]).

use crate::{Part, Source};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

pub const KIND: &str = "trackers";
pub const BODY: &str = "body";
pub const CHOICES: &str = "choices";
/// The version written here.
pub const V: u32 = 1;

/// The sync's name (`source`) of a tracker's item. Taking a tracker away is the sync's own mark (`deleted`), so that it does not return.
pub fn tracker_item(serial: &str) -> String {
    format!("tracker:{serial}")
}

/// A word of ours, or one only a newer version knows, kept as it is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Word<T> {
    Known(T),
    Other(String),
}

impl<T: Copy> Word<T> {
    pub fn known(&self) -> Option<T> {
        match self {
            Self::Known(t) => Some(*t),
            Self::Other(_) => None,
        }
    }
}

/// How a tracker that only turns sits on the body.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Mounting {
    /// Chosen by hand: x, y, z, w.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<[f32; 4]>,
    /// The one chosen by hand holds, whatever a reset finds.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub by_hand: bool,
    /// Found by the last mounting reset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub found: Option<[f32; 4]>,
    #[serde(flatten)]
    pub more: Map<String, Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tracker {
    pub v: u32,
    /// As its kind names it: SlimeVR's `udp:<address>:<sensor>` and `hid:<address>`, a base station tracker's own serial.
    pub serial: String,
    pub source: Word<Source>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<Word<Part>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The person said that it is theirs: it may be answered on any of their computers.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub accepted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mounting: Option<Mounting>,
    /// Whether it uses its compass; none: as it was made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compass: Option<bool>,
    /// When it was changed, by that computer's clock in ms: to be shown, never to be compared.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed: Option<i64>,
    #[serde(flatten)]
    pub more: Map<String, Value>,
}

impl Tracker {
    pub fn new(serial: &str, source: Source) -> Self {
        let source = Word::Known(source);
        Self { v: V, serial: serial.into(), source, part: None, name: None, accepted: false, mounting: None, compass: None, changed: None, more: Map::new() }
    }
}

/// The person's measures, in metres.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Body {
    pub v: u32,
    /// From the floor to the eyes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eyes: Option<f32>,
    /// Lengths under SlimeVR's names in small letters (`upper_leg`): one that is not there follows from the height.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub bones: BTreeMap<String, f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed: Option<i64>,
    #[serde(flatten)]
    pub more: Map<String, Value>,
}

impl Default for Body {
    fn default() -> Self {
        Self { v: V, eyes: None, bones: BTreeMap::new(), changed: None, more: Map::new() }
    }
}

/// How the person wants their trackers to behave. What is not there is as the program has it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Choices {
    pub v: u32,
    /// The computer that plays in VR takes the trackers by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub automatic: Option<bool>,
    /// A reset by tapping a tracker.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taps: Option<bool>,
    /// 0 to 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub smoothing: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prediction: Option<f32>,
    /// Drift is held back while the person stands still.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stay_aligned: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed: Option<i64>,
    #[serde(flatten)]
    pub more: Map<String, Value>,
}

impl Default for Choices {
    fn default() -> Self {
        Self { v: V, automatic: None, taps: None, smoothing: None, prediction: None, stay_aligned: None, changed: None, more: Map::new() }
    }
}

/// Why a record is not written: a newer N4N0 made it (or it cannot be read at all, which only a newer one brings about).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Newer;

/// A record as it is used here, never to be written back: that is [`change`]'s. One with a higher `v` is used too, without its `mounting`
/// and its `bones`, as if nobody had said them. None: it cannot be read.
pub fn read<T: DeserializeOwned>(stored: &Value) -> Option<T> {
    let mut stored = stored.clone();
    if stored["v"].as_u64().is_some_and(|v| v > V.into()) {
        let fields = stored.as_object_mut()?;
        fields.remove("mounting");
        fields.remove("bones");
    }
    serde_json::from_value(stored).ok()
}

/// The new body of an item, made on what is stored now (`fresh` if nothing is): give the sync the version that was read
/// (`put_if`), and on a conflict read and change again.
pub fn change<T: Serialize + DeserializeOwned>(stored: Option<&Value>, fresh: T, with: impl FnOnce(&mut T)) -> Result<Value, Newer> {
    let mut record = match stored {
        Some(stored) if stored["v"].as_u64().is_some_and(|v| v <= V.into()) => read(stored).ok_or(Newer)?,
        Some(_) => return Err(Newer),
        None => fresh,
    };
    with(&mut record);
    serde_json::to_value(record).map_err(|_| Newer)
}

/// What items were before another computer's change replaced them, newest last: one press puts them back. Kept on this computer only.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Before(pub Vec<Was>);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Was {
    pub item: String,
    /// None: it was not there.
    pub body: Option<Value>,
    pub until: i64,
}

impl Before {
    pub fn keep(&mut self, was: Was) {
        self.0.push(was);
        let over = self.0.len().saturating_sub(10);
        self.0.drain(..over);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_change_keeps_what_a_newer_version_wrote_and_never_touches_a_newer_record() {
        let theirs = json!({ "v": 1, "serial": "udp:02:00:00:00:00:01:0", "source": "slime", "part": "left_big_toe", "accepted": true,
            "mounting": { "turn": [0.0, 0.0, 0.0, 1.0], "strap": "tight" }, "colour": { "led": 3 } });
        let ours = change(Some(&theirs), Tracker::new("", Source::Slime), |t| t.name = Some("Pied".into())).unwrap();
        let mut expected = theirs.clone();
        expected["name"] = json!("Pied");
        assert_eq!(ours, expected);
        assert_eq!(read::<Tracker>(&ours).unwrap().part.unwrap().known(), None);

        let mut newer = theirs.clone();
        newer["v"] = json!(2);
        let used = read::<Tracker>(&newer).unwrap();
        assert!(used.accepted && used.part.is_some() && used.mounting.is_none(), "it is still used, but a leg may not be put wrong: {used:?}");
        // Whatever they are by then.
        let body = read::<Body>(&json!({ "v": 2, "eyes": 1.6, "bones": [["upper_leg", 40]] })).unwrap();
        assert_eq!((body.eyes, body.bones.len()), (Some(1.6), 0));
        assert_eq!(change(Some(&newer), Tracker::new("", Source::Slime), |_| ()), Err(Newer));
        assert_eq!(change(Some(&json!({ "eyes": 1.6 })), Body::default(), |_| ()), Err(Newer), "no version: not ours to change");
        assert_eq!(change(None, Body::default(), |b| b.eyes = Some(1.5)).unwrap(), json!({ "v": 1, "eyes": 1.5 }));
    }
}
