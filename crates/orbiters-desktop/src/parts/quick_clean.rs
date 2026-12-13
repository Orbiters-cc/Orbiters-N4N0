//! `controller::quick_clean`'s part of the state, and what a surface asks of it (below the service: `layers`).
//!
//! Round 6 (Enzo: "make it possible to choose what we clean in a more granular way"): a checklist of rows, each with its size
//! and what removing it costs; the person's choice (the rows ticked, and of the recordings only captures older than so many
//! days) is kept in the settings (`orbiters_core::settings::QuickCleanChoice`); after a clean each row says what it freed or
//! what it left and why.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// What a press cleans: the rows ticked, and of the recordings only captures older than `age_days` (0: all).
pub use orbiters_core::settings::QuickCleanChoice as Choice;

/// The recordings' row (its captures are chosen one by one, or by age).
pub const RECORDINGS: &str = "recordings";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    #[default]
    Unknown,
    Measuring,
    Measured,
    Cleaning,
}

/// A reconstructed capture whose recording the recordings' row frees.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capture {
    pub dir: PathBuf,
    pub title: String,
    pub bytes: u64,
    /// The person keeps it (unticked in the checklist): not cleaned.
    pub kept: bool,
    /// When it was made (Unix seconds; 0: not known, never "older than").
    #[serde(default)]
    pub made_at: i64,
}

impl Capture {
    /// Made more than `days` ago, at `now` (always, for 0 days).
    pub fn older_than(&self, days: u32, now: i64) -> bool {
        days == 0 || (self.made_at > 0 && now - self.made_at > i64::from(days) * 86_400)
    }
}

/// What a row's cleaning came to.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outcome {
    pub freed: u64,
    /// What was freed, or what was left and why, in the person's language.
    pub said: String,
    /// Everything chosen went.
    pub whole: bool,
}

/// A row of the checklist: something Quick clean can free, its size, and what freeing it costs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    pub id: String,
    /// Its name and its cost line, in English (shown translated).
    pub title: String,
    pub cost: String,
    pub bytes: u64,
    /// Ticked until the person chooses (what Quick clean did before the checklist: VRChat's downloads and the recordings).
    pub default_on: bool,
    /// VRChat's own: left while VRChat runs.
    pub vrchat: bool,
    /// The last clean's result for it.
    pub outcome: Option<Outcome>,
}

/// What every surface shows.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub state: State,
    /// The measure's plan of VRChat's folders (0: none), which a clean confirms.
    pub cache_plan: u64,
    pub rows: Vec<Row>,
    pub captures: Vec<Capture>,
    /// VRChat ran when measured: its rows are left for when it is closed.
    pub vrchat_running: bool,
    /// The last clean in one line.
    pub said: Option<String>,
    pub cleaned: bool,
    /// While a clean runs (batch 1214, the owner: "a progress bar while cleaning"): what it freed so far, of what it set out to free
    /// (`to_free`: the rows ticked as measured at the press).
    #[serde(default)]
    pub freed: u64,
    #[serde(default)]
    pub to_free: u64,
}

impl Status {
    pub fn row(&self, id: &str) -> Option<&Row> {
        self.rows.iter().find(|r| r.id == id)
    }

    /// The choice when the person never made one: the rows ticked by default, every capture's age.
    pub fn default_choice(&self) -> Choice {
        Choice { ticked: self.rows.iter().filter(|r| r.default_on).map(|r| r.id.clone()).collect(), age_days: 0 }
    }

    /// The recordings `choice` frees, at `now`: the captures not kept and old enough.
    pub fn chosen_captures<'a>(&'a self, choice: &'a Choice, now: i64) -> impl Iterator<Item = &'a Capture> + 'a {
        self.captures.iter().filter(move |c| !c.kept && c.older_than(choice.age_days, now))
    }

    /// What a row frees under `choice` as measured: nothing for one not ticked, nor for VRChat's while it runs.
    pub fn frees(&self, row: &Row, choice: &Choice, now: i64) -> u64 {
        if row.vrchat && self.vrchat_running {
            0
        } else {
            self.holds(row, choice, now)
        }
    }

    /// What a row holds under `choice` as measured, VRChat's counted even while it runs (they go once it is closed).
    pub fn holds(&self, row: &Row, choice: &Choice, now: i64) -> u64 {
        if !choice.ticked.contains(&row.id) {
            0
        } else if row.id == RECORDINGS {
            self.chosen_captures(choice, now).map(|c| c.bytes).sum()
        } else {
            row.bytes
        }
    }

    /// What `choice` frees in all, as measured: what a press frees now (VRChat's rows wait while it runs).
    pub fn total(&self, choice: &Choice, now: i64) -> u64 {
        self.rows.iter().map(|r| self.frees(r, choice, now)).sum()
    }

    /// What Quick clean frees with `choice`, VRChat's downloads counted while VRChat runs too (batch 1214, the owner: the size must
    /// follow the avatars VRChat downloads while in a world): the number the title bar, Home and the overlay show.
    pub fn estimate(&self, choice: &Choice, now: i64) -> u64 {
        self.rows.iter().map(|r| self.holds(r, choice, now)).sum()
    }

    /// The press's request for `choice` as this status shows it at `at` (Unix seconds: the very moment the surface judged the
    /// captures' ages by). What it sends is what it shows (review C1, C6): VRChat's rows shown waiting (it runs) are not asked for,
    /// and the age is judged at `at`, so a capture shown as too recent is never cleaned. The service may only leave more alone.
    pub fn request(&self, choice: &Choice, at: i64) -> Ask {
        let mut choice = choice.clone();
        if self.vrchat_running {
            choice.ticked.retain(|id| self.row(id).is_none_or(|r| !r.vrchat));
        }
        Ask::Clean { plan: self.cache_plan, choice, at }
    }

    /// How far the clean under way is, 0 to 1; none when none runs.
    pub fn progress(&self) -> Option<f32> {
        (self.state == State::Cleaning).then(|| if self.to_free == 0 { 0.0 } else { (self.freed as f64 / self.to_free as f64).clamp(0.0, 1.0) as f32 })
    }
}

/// What a surface asks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ask {
    Measure,
    /// Clean what `choice` ticks, as the measure whose VRChat plan is `plan` showed, the captures' ages judged at `at` (Unix
    /// seconds; never later than the service's own clock). Made by [`Status::request`].
    Clean {
        plan: u64,
        choice: Choice,
        #[serde(default)]
        at: i64,
    },
    /// The person keeps a capture's recording (unticks it), or lets it go.
    Keep { dir: PathBuf, keep: bool },
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, bytes: u64, default_on: bool, vrchat: bool) -> Row {
        Row { id: id.into(), bytes, default_on, vrchat, ..Default::default() }
    }

    /// The total follows the rows ticked, the captures kept and the age chosen, and leaves VRChat's rows out while it runs.
    #[test]
    fn the_total_follows_the_choice() {
        let now = 100 * 86_400;
        let capture = |bytes, kept, days_old: i64| Capture { bytes, kept, made_at: now - days_old * 86_400, ..Default::default() };
        let mut s = Status {
            rows: vec![row("vrchat-downloads", 1000, true, true), row(RECORDINGS, 0, true, false), row("old-logs", 7, false, false)],
            captures: vec![capture(10, false, 2), capture(20, false, 40), capture(40, true, 40)],
            ..Default::default()
        };
        let defaults = s.default_choice();
        assert_eq!(defaults.ticked, ["vrchat-downloads", RECORDINGS]);
        assert_eq!(s.total(&defaults, now), 1000 + 10 + 20);
        assert_eq!(s.total(&Choice { age_days: 7, ..defaults.clone() }, now), 1000 + 20);
        assert_eq!(s.total(&Choice { age_days: 30, ..defaults.clone() }, now), 1000 + 20);
        assert_eq!(s.total(&Choice::default(), now), 0, "nothing ticked");
        assert_eq!(s.total(&Choice { ticked: vec!["old-logs".into()], age_days: 0 }, now), 7);
        s.vrchat_running = true;
        assert_eq!(s.total(&defaults, now), 30, "VRChat's rows wait while it runs");
        assert_eq!(s.estimate(&defaults, now), 1000 + 30, "the estimate counts VRChat's downloads while it runs");
        assert_eq!(s.progress(), None, "no clean runs");
        s.state = State::Cleaning;
        assert_eq!(s.progress(), Some(0.0), "nothing to free yet");
        (s.freed, s.to_free) = (25, 100);
        assert_eq!(s.progress(), Some(0.25));
        s.freed = 130;
        assert_eq!(s.progress(), Some(1.0), "what grew meanwhile never takes it past the end");
        let unknown = Capture { bytes: 5, made_at: 0, ..Default::default() };
        assert!(unknown.older_than(0, now) && !unknown.older_than(7, now), "a capture of unknown date is never 'older than'");
    }
}
