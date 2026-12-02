//! VRChat's own service status on a phone (the desktop's `controller/vrchat_service.rs`, batch 1201 C): status.vrchat.com
//! is an Atlassian Statuspage whose public summary (`/api/v2/summary.json`, no account, nothing of the person's sent) says
//! the page's overall state, the incidents not resolved yet and the maintenance under way. Read only while the app is in
//! front, every [`EVERY`], sooner while something is wrong, with the app's own name as its User-Agent. The incidents' names
//! are VRChat's own English words, shown as they are.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// The page a press opens.
pub const PAGE: &str = "https://status.vrchat.com/";
const SUMMARY: &str = "https://status.vrchat.com/api/v2/summary.json";

/// How often the summary is read while the app is in front and all is well; while it is not; after a failed read.
const EVERY: Duration = Duration::from_secs(300);
const EVERY_TROUBLED: Duration = Duration::from_secs(90);
const AFTER_FAILURE: Duration = Duration::from_secs(120);

/// VRChat's service as its status page says it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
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
        match self {
            Health::Unknown => "Status unknown",
            Health::Operational => "Servers working",
            Health::Maintenance => "Maintenance under way",
            Health::Minor => "Some problems",
            Health::Major => "Major outage",
            Health::Critical => "Servers down",
        }
    }

    /// Whether something is wrong (read again sooner).
    pub fn troubled(self) -> bool {
        !matches!(self, Health::Unknown | Health::Operational)
    }
}

/// What every surface shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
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
        .header("User-Agent", format!("Orbiters-N4N0-mobile/{} (+https://orbiters.cc)", orbiters_core::app_version()))
        .header("Accept", "application/json")
        .call()?;
    Ok(response.body_mut().with_config().limit(512 * 1024).read_to_string()?)
}

#[cfg(test)]
fn fetch() -> anyhow::Result<String> {
    anyhow::bail!("no network in tests")
}

/// The reader: a thread that asks the status page while the app is in front.
pub struct Service {
    status: Mutex<Status>,
    front: (Mutex<bool>, Condvar),
    stop: AtomicBool,
}

impl Service {
    /// Starts reading; `changed` is called when what it says changes.
    pub fn start(changed: impl Fn() + Send + Sync + 'static) -> Arc<Service> {
        let service = Arc::new(Service { status: Mutex::new(Status::default()), front: (Mutex::new(true), Condvar::new()), stop: AtomicBool::new(false) });
        let s = service.clone();
        let _ = std::thread::Builder::new().name("vrchat-service".into()).spawn(move || {
            let mut next: Option<Instant> = None;
            while !s.stop.load(Ordering::Relaxed) {
                let front = *s.front.0.lock().unwrap();
                if front && next.is_none_or(|at| Instant::now() >= at) {
                    let wait = match fetch().ok().as_deref().and_then(parse) {
                        Some(status) => {
                            let wait = if status.health.troubled() { EVERY_TROUBLED } else { EVERY };
                            let mut held = s.status.lock().unwrap();
                            if *held != status {
                                *held = status;
                                drop(held);
                                changed();
                            }
                            wait
                        }
                        None => AFTER_FAILURE,
                    };
                    next = Some(Instant::now() + wait);
                }
                let guard = s.front.0.lock().unwrap();
                let _ = s.front.1.wait_timeout(guard, Duration::from_secs(20));
            }
        });
        service
    }

    pub fn status(&self) -> Status {
        self.status.lock().unwrap().clone()
    }

    /// The app came in front (read again when due) or left (nothing is asked).
    pub fn foreground(&self, front: bool) {
        *self.front.0.lock().unwrap() = front;
        self.front.1.notify_all();
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
        self.front.1.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shape status.vrchat.com answers (trimmed), with invented incidents.
    #[test]
    fn the_status_page_s_summary_is_read() {
        let well = r#"{"status":{"indicator":"none","description":"All Systems Operational"},"incidents":[],"scheduled_maintenances":[{"name":"Database upgrade","status":"scheduled"}]}"#;
        assert_eq!(parse(well), Some(Status { health: Health::Operational, incidents: vec![] }));
        let trouble = r#"{"status":{"indicator":"none"},"incidents":[{"name":"Slow friend lists","status":"investigating","impact":"major"},{"name":"Old one","status":"resolved","impact":"critical"}],"scheduled_maintenances":[{"name":"Database upgrade","status":"in_progress"}]}"#;
        let s = parse(trouble).unwrap();
        assert_eq!(s.health, Health::Major, "an incident the indicator does not count yet makes it worse");
        assert_eq!(s.incidents, vec!["Slow friend lists".to_string(), "Database upgrade".to_string()]);
        assert!(s.health.troubled());
        assert_eq!(s.health.says(), "Major outage");
        assert_eq!(parse(r#"{"status":{"indicator":"maintenance"}}"#).unwrap().health, Health::Maintenance);
        assert_eq!(parse("<html>"), None);
        assert_eq!(parse(r#"{"page":{}}"#), None);
    }

    #[test]
    fn a_test_never_asks_the_status_page() {
        assert!(fetch().is_err());
        let s = Service::start(|| {});
        assert_eq!(s.status(), Status::default());
        assert_eq!(s.status().health.says(), "Status unknown");
        s.stop();
    }
}
