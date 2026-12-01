//! VRChat's own service status (batch 1201 C, Enzo: "VRChat status showing on https://status.vrchat.com/ … Add a little
//! vrchat status state here in the desktop window and on the top right corner of the 'All tools' window in the overlay").
//!
//! status.vrchat.com is an Atlassian Statuspage: its public summary (`/api/v2/summary.json`, no account, nothing of the
//! person's sent) says the page's overall state (`status.indicator`), the incidents not resolved yet and the maintenance
//! under way. It is read only while a window or the overlay shows (`Controller::shown`), every [`EVERY`], sooner while
//! something is wrong, with the app's own name as its User-Agent. The incidents' names are VRChat's own English words,
//! shown as they are beside ours.

use super::{Controller, Shared};
use orbiters_core::app_log::OrLog as _;
use orbiters_i18n::{mark, tr};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

/// The page a press opens.
pub const PAGE: &str = "https://status.vrchat.com/";
const SUMMARY: &str = "https://status.vrchat.com/api/v2/summary.json";

/// How often the summary is read while something shows it and all is well; while it is not; after a failed read.
const EVERY: Duration = Duration::from_secs(300);
const EVERY_TROUBLED: Duration = Duration::from_secs(90);
const AFTER_FAILURE: Duration = Duration::from_secs(120);

/// VRChat's service as its status page says it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Health {
    /// Not read yet, or not readable.
    #[default]
    Unknown,
    Operational,
    /// Maintenance under way (a planned one, not an incident).
    Maintenance,
    Minor,
    Major,
    Critical,
}

impl Health {
    /// What the window and the menus say of it, in a word or two.
    pub fn says(self) -> &'static str {
        tr(match self {
            Health::Unknown => mark("Status unknown"),
            Health::Operational => mark("Servers working"),
            Health::Maintenance => mark("Maintenance under way"),
            Health::Minor => mark("Some problems"),
            Health::Major => mark("Major outage"),
            Health::Critical => mark("Servers down"),
        })
    }

    /// Whether something is wrong (read again sooner).
    pub fn troubled(self) -> bool {
        !matches!(self, Health::Unknown | Health::Operational)
    }
}

/// What every surface shows.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub health: Health,
    /// The incidents not resolved and the maintenance under way, by their names on the status page (VRChat's words).
    pub incidents: Vec<String>,
}

/// The status page's summary read: its overall state, made worse by an incident or a maintenance under way that the
/// indicator does not count yet (the page can lag its own incidents by a minute); None when it is not a summary.
pub fn parse(json: &str) -> Option<Status> {
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    let indicator = value.get("status")?.get("indicator")?.as_str()?;
    let mut health = match indicator {
        "none" => Health::Operational,
        "minor" => Health::Minor,
        "major" => Health::Major,
        "critical" => Health::Critical,
        "maintenance" => Health::Maintenance,
        _ => Health::Unknown,
    };
    let mut incidents = Vec::new();
    let list = |key: &str| value.get(key).and_then(|v| v.as_array()).cloned().unwrap_or_default();
    for incident in list("incidents") {
        let status = incident.get("status").and_then(|s| s.as_str()).unwrap_or_default();
        if matches!(status, "resolved" | "postmortem" | "completed") {
            continue;
        }
        let impact = incident.get("impact").and_then(|s| s.as_str()).unwrap_or_default();
        let theirs = match impact {
            "critical" => Health::Critical,
            "major" => Health::Major,
            "maintenance" => Health::Maintenance,
            _ => Health::Minor,
        };
        if health == Health::Operational || rank(theirs) > rank(health) {
            health = theirs;
        }
        if let Some(name) = incident.get("name").and_then(|n| n.as_str()).filter(|n| !n.trim().is_empty()) {
            incidents.push(name.trim().to_string());
        }
    }
    for maintenance in list("scheduled_maintenances") {
        if maintenance.get("status").and_then(|s| s.as_str()) != Some("in_progress") {
            continue;
        }
        if health == Health::Operational {
            health = Health::Maintenance;
        }
        if let Some(name) = maintenance.get("name").and_then(|n| n.as_str()).filter(|n| !n.trim().is_empty()) {
            incidents.push(name.trim().to_string());
        }
    }
    incidents.truncate(4);
    Some(Status { health, incidents })
}

fn rank(health: Health) -> u8 {
    match health {
        Health::Unknown | Health::Operational => 0,
        Health::Maintenance => 1,
        Health::Minor => 2,
        Health::Major => 3,
        Health::Critical => 4,
    }
}

/// The summary's text, from the network. Never in a test.
#[cfg(not(test))]
fn fetch() -> anyhow::Result<String> {
    let agent = orbiters_core::http_agent(Some(Duration::from_secs(5)), Some(Duration::from_secs(10)));
    let mut response = agent
        .get(SUMMARY)
        .header("User-Agent", format!("Orbiters-N4N0/{} (+https://orbiters.cc)", orbiters_core::app_version()))
        .header("Accept", "application/json")
        .call()?;
    Ok(response.body_mut().with_config().limit(512 * 1024).read_to_string()?)
}

#[cfg(test)]
fn fetch() -> anyhow::Result<String> {
    anyhow::bail!("no network in tests") // i18n: not shown (tests only)
}

impl Controller {
    /// Reads VRChat's status page while something shows it ([`EVERY`], sooner while something is wrong).
    pub(super) fn start_vrchat_service(self: &Shared) {
        let ctl = self.clone();
        std::thread::Builder::new()
            .name("vrchat-service".into())
            .spawn(move || {
                let rest = ctl.rest("vrchat-service", |_| ());
                let mut next: Option<Instant> = None;
                while !ctl.quitting.load(std::sync::atomic::Ordering::Relaxed) {
                    if ctl.shown() && next.is_none_or(|at| Instant::now() >= at) {
                        let wait = match fetch().ok().as_deref().and_then(parse) {
                            Some(status) => {
                                let wait = if status.health.troubled() { EVERY_TROUBLED } else { EVERY };
                                ctl.update(|s| s.vrchat_service = status);
                                wait
                            }
                            None => AFTER_FAILURE,
                        };
                        next = Some(Instant::now() + wait);
                    }
                    rest.wait(Some(Duration::from_secs(20)));
                }
            })
            .or_log("a thread could not be started");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shape status.vrchat.com answered on 2026-12-01 (trimmed): all well, one maintenance only scheduled.
    const ALL_WELL: &str = r#"{"page":{"id":"gw6db8tk47y2","name":"VRChat"},"components":[{"name":"Authentication / Login","status":"operational"}],
        "incidents":[],"scheduled_maintenances":[{"name":"Database Maintenance","status":"scheduled","impact":"maintenance"}],
        "status":{"indicator":"none","description":"All Systems Operational"}}"#;

    #[test]
    fn the_status_page_s_summary_is_read() {
        assert_eq!(parse(ALL_WELL), Some(Status { health: Health::Operational, incidents: vec![] }));
        let incident = r#"{"status":{"indicator":"major","description":"Partial System Outage"},
            "incidents":[{"name":"Login issues","status":"investigating","impact":"major"},{"name":"Old one","status":"resolved","impact":"critical"}],
            "scheduled_maintenances":[]}"#;
        assert_eq!(parse(incident), Some(Status { health: Health::Major, incidents: vec!["Login issues".into()] }));
        // A maintenance under way with the indicator still at none.
        let maintenance = r#"{"status":{"indicator":"none"},"incidents":[],"scheduled_maintenances":[{"name":"Database Maintenance","status":"in_progress","impact":"maintenance"}]}"#;
        assert_eq!(parse(maintenance), Some(Status { health: Health::Maintenance, incidents: vec!["Database Maintenance".into()] }));
        // An incident the indicator does not count yet.
        let lagging = r#"{"status":{"indicator":"none"},"incidents":[{"name":"Friends list slow","status":"identified","impact":"minor"}]}"#;
        assert_eq!(parse(lagging).map(|s| s.health), Some(Health::Minor));
        assert_eq!(parse(r#"{"status":{"indicator":"critical"}}"#).map(|s| s.health), Some(Health::Critical));
        // Not a summary.
        assert_eq!(parse("<html>"), None);
        assert_eq!(parse(r#"{"page":{}}"#), None);
        assert!(Health::Minor.troubled() && !Health::Operational.troubled() && !Health::Unknown.troubled());
    }

    /// A test never reads the network.
    #[test]
    fn a_test_never_asks_the_status_page() {
        assert!(fetch().is_err());
    }
}
