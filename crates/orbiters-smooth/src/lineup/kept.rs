//! The last shakes as they were told, in one small file on this computer: where a shake goes wrong for somebody, it can be played
//! again. Poses and the time between them only: no serial, no name, no date.
use super::{Report, Shaken};
use crate::calibrate::{unit, Rigid, Seen};
use serde_json::{json, Value};

/// So many shakes are kept, and of each device so many readings at most.
const SHAKES: usize = 5;
const READINGS: usize = 1500;

fn round(x: f64, to: f64) -> f64 {
    (x * to).round() / to
}

fn rows(track: &[Seen], from: f64) -> Value {
    let every = track.len().div_ceil(READINGS).max(1);
    let row = |s: &Seen| -> Vec<f64> { std::iter::once(round((s.at - from) * 1e3, 100.0)).chain(s.pose.t.map(|x| round(x, 1e4))).chain(s.pose.q.map(|x| round(x, 1e5))).collect() };
    json!(track.iter().step_by(every).map(row).collect::<Vec<_>>())
}

fn track(rows: &Value) -> Option<Vec<Seen>> {
    let row = |r: &Value| -> Option<Seen> {
        let x: Vec<f64> = r.as_array()?.iter().map(Value::as_f64).collect::<Option<_>>()?;
        let [at, a, b, c, w, i, j, k] = x.try_into().ok()?;
        Some(Seen { at: at * 1e-3, pose: Rigid { q: unit([w, i, j, k]), t: [a, b, c] } })
    };
    rows.as_array()?.iter().map(row).collect()
}

/// The file's new content: `reports` after what it held, the oldest let go. A file that cannot be read is begun anew.
pub fn with(file: &str, reports: &[Report]) -> String {
    let mut all = serde_json::from_str::<Value>(file).ok().and_then(|v| v.get("shakes")?.as_array().cloned()).unwrap_or_default();
    all.extend(reports.iter().map(|r| {
        let from = r.hand.first().map_or(0.0, |s| s.at);
        json!({ "end": format!("{:?}", r.end), "said": r.to_string(), "hand": rows(&r.hand, from), "tracker": rows(&r.tracker, from) })
    }));
    let old = all.len().saturating_sub(SHAKES);
    json!({ "columns": "ms, x, y, z (m), w, i, j, k", "shakes": all[old..] }).to_string()
}

/// How each shake of a file ended, and what the controller and the tracker said.
pub fn read(file: &str) -> Vec<(String, Vec<Seen>, Vec<Seen>)> {
    let Ok(file) = serde_json::from_str::<Value>(file) else { return Vec::new() };
    let shake = |s: &Value| Some((s.get("end")?.as_str()?.to_owned(), track(s.get("hand")?)?, track(s.get("tracker")?)?));
    file.get("shakes").and_then(Value::as_array).into_iter().flatten().filter_map(shake).collect()
}

/// Whether it is worth keeping: a shake that went as it should is, too, to compare with.
pub fn worth(report: &Report) -> bool {
    report.hand.len() > 20 && (report.end != Shaken::Lost || report.shook.is_some())
}
