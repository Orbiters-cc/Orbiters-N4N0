//! Calibrating by shaking each tracker with a controller in the same hand, and a play space that jumped (batch 1235): what there is
//! to say of both.

use super::{Art, Ask, View};
use orbiters_i18n::tr;
use orbiters_ui::icons;
use serde::{Deserialize, Serialize};

/// What became of the last shake.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shaken {
    Good,
    /// It was right already.
    WasRight,
    /// The two moved on each other.
    Loose,
    /// One of them was not seen on the way.
    Lost,
    Little,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shaking {
    /// One tracker, to mend what a jump left.
    pub quick: bool,
    /// The tracker in the hand now, by its role.
    pub held: Option<String>,
    pub done: f32,
    pub loose: bool,
    /// Each tracker's role, and whether it was shaken.
    pub trackers: Vec<(String, bool)>,
    pub within_mm: Option<u16>,
    /// The same of the shake under way.
    pub so_far_mm: Option<u16>,
    pub last: Option<Shaken>,
}

/// A play space that jumped, and was put right.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Jumped {
    /// Counted, so that each is told once.
    pub n: u64,
    /// How far it went; not known where it happened with the headset off.
    pub cm: Option<u16>,
}

impl Jumped {
    pub fn can_undo(&self) -> bool {
        self.cm.is_some()
    }

    pub fn words(&self) -> (&'static str, String) {
        match self.cm {
            Some(cm) => (tr("Your play space jumped"), orbiters_i18n::tr!("By {cm} cm. N4N0 put it back where it was.", cm = cm)),
            None => (tr("Your play space moved"), tr("It happened with your headset off, so N4N0 can't tell how far. A quick calibration lines your trackers up again.").into()),
        }
    }
}

/// A tracker by where it is worn, as SteamVR's tracker settings have it.
pub fn tracker_name(role: &str) -> &'static str {
    match role {
        "waist" => tr("Waist"),
        "chest" => tr("Chest"),
        "left_foot" => tr("Left foot"),
        "right_foot" => tr("Right foot"),
        "left_ankle" => tr("Left ankle"),
        "right_ankle" => tr("Right ankle"),
        "left_knee" => tr("Left knee"),
        "right_knee" => tr("Right knee"),
        "left_elbow" => tr("Left elbow"),
        "right_elbow" => tr("Right elbow"),
        "left_shoulder" => tr("Left shoulder"),
        "right_shoulder" => tr("Right shoulder"),
        "left_wrist" => tr("Left wrist"),
        "right_wrist" => tr("Right wrist"),
        _ => tr("Tracker"),
    }
}

impl Shaking {
    /// Which to take now and which after it, by name; none where they have no names to tell them apart by.
    fn next(&self) -> Option<String> {
        let named = self.trackers.iter().any(|(role, _)| tracker_name(role) != tr("Tracker"));
        let left: Vec<&str> = self.trackers.iter().filter(|(_, done)| !done && named).map(|(role, _)| tracker_name(role)).collect();
        let (tracker, then) = left.split_first()?;
        let trackers = then.join(", ");
        Some(match (self.taken(), then.is_empty()) {
            (0, true) => orbiters_i18n::tr!("First: {tracker}.", tracker = tracker),
            (0, false) => orbiters_i18n::tr!("First: {tracker}. Then: {trackers}.", tracker = tracker, trackers = trackers),
            (_, true) => orbiters_i18n::tr!("Next: {tracker}.", tracker = tracker),
            (_, false) => orbiters_i18n::tr!("Next: {tracker}. Then: {trackers}.", tracker = tracker, trackers = trackers),
        })
    }

    pub fn taken(&self) -> usize {
        self.trackers.iter().filter(|(_, done)| *done).count()
    }

    pub fn view(&self) -> View {
        let good = matches!(self.last, Some(Shaken::Good | Shaken::WasRight));
        let hold = tr("Take a tracker in the same hand as a controller, hold both tightly, and shake them for a few seconds.");
        let (title, line): (&str, String) = match (&self.held, self.last) {
            (Some(_), _) if self.loose => (tr("Hold them tighter together"), tr("They are moving apart in your hand.").into()),
            (Some(role), _) => {
                let how = orbiters_i18n::tr!("{tracker}: turn your wrist while you shake.", tracker = tracker_name(role));
                // How sure it is, once that says something.
                let sure = self.so_far_mm.filter(|mm| *mm < 500).map(|mm| orbiters_i18n::tr!("Its place is known within {cm} cm.", cm = mm.div_ceil(10)));
                (tr("Keep shaking"), sure.map_or(how.clone(), |sure| format!("{how} {sure}")))
            }
            (None, Some(Shaken::Loose)) => (tr("Shake it again"), tr("The controller and the tracker moved apart. Hold them firmly together and try again.").into()),
            (None, Some(Shaken::Lost)) => (tr("Shake it again"), tr("Tracking was lost on the way. Keep both in sight of your headset and base stations.").into()),
            (None, Some(Shaken::Little)) => (tr("Shake it again"), tr("Shake a little longer, in more than one direction, and turn your wrist.").into()),
            (None, Some(Shaken::Good | Shaken::WasRight)) => {
                let within = self.within_mm.map(super::within).unwrap_or_default();
                let next = self.next().unwrap_or_else(|| tr("Each further tracker makes it more exact.").into());
                (tr("Now the next tracker"), format!("{within} {next}").trim().to_owned())
            }
            (None, None) if self.quick => (tr("Shake one tracker"), hold.into()),
            (None, None) => (tr("Shake your first tracker"), format!("{hold} {}", self.next().unwrap_or_default()).trim().to_owned()),
        };
        // Enough is for the person to say.
        let main = (!self.quick && self.taken() > 0).then(|| (Ask::ShakesDone, icons::CHECK, tr("Done")));
        let done = if self.held.is_some() { self.done } else if good { 1.0 } else { 0.0 };
        View { title, line, main, second: None, tool: None, other: Some((Ask::Cancel, icons::X, tr("Cancel"))), art: Art::Shaking { done, warn: self.loose || !good && self.last.is_some() && self.held.is_none(), held: self.held.is_some() }, follow: false }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_step_says_what_to_do_and_can_be_left() {
        let trackers = |done: bool| vec![("waist".to_string(), done), ("left_foot".to_string(), false)];
        let mut titles = std::collections::BTreeSet::new();
        for shaking in [
            Shaking { trackers: trackers(false), ..Default::default() },
            Shaking { trackers: trackers(false), held: Some("waist".into()), done: 0.4, ..Default::default() },
            Shaking { trackers: trackers(false), held: Some("waist".into()), done: 0.4, loose: true, ..Default::default() },
            Shaking { trackers: trackers(true), last: Some(Shaken::Good), within_mm: Some(9), ..Default::default() },
            Shaking { trackers: trackers(false), last: Some(Shaken::Lost), ..Default::default() },
        ] {
            let view = shaking.view();
            assert_eq!(view.other.map(|o| o.0), Some(Ask::Cancel));
            assert_eq!(view.main.is_some(), shaking.trackers[0].1, "done is offered once there is something done");
            titles.insert(view.title);
            let sure = Shaking { so_far_mm: Some(34), ..shaking.clone() }.view().line;
            assert_eq!(sure.contains(" 4 cm"), shaking.held.is_some() && !shaking.loose, "how sure it is, while it shakes: {sure}");
            if shaking.last.is_none() && shaking.held.is_none() {
                let at = |role| view.line.find(tracker_name(role));
                assert!(at("waist").is_some() && at("waist") < at("left_foot"), "which one to take is said before the first: {}", view.line);
            }
            if shaking.last == Some(Shaken::Good) {
                assert!(view.line.contains('9') && view.line.contains(tracker_name("left_foot")) && !view.line.contains(tracker_name("waist")), "{}", view.line);
            }
        }
        assert_eq!(titles.len(), 5);
    }
}
