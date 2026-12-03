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

/// What the state carries of it, defined below the service (`layers`), the same here.
pub use crate::parts::vrchat_service::{event_state, Details, Event, Health, Metric, MetricKind, Service, ServiceState, Status};

/// The page a press opens.
pub const PAGE: &str = "https://status.vrchat.com/";
const SUMMARY: &str = "https://status.vrchat.com/api/v2/summary.json";

/// How often the summary is read while something shows it and all is well; while it is not; after a failed read.
const EVERY: Duration = Duration::from_secs(300);
const EVERY_TROUBLED: Duration = Duration::from_secs(90);
const AFTER_FAILURE: Duration = Duration::from_secs(120);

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
    Some(Status { health, incidents, details: details_of(&value) })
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

/// A time of the status page's ("2026-12-02T10:00:00.000Z") in Unix seconds.
fn unix(text: Option<&str>) -> Option<i64> {
    let text = text?;
    time::OffsetDateTime::parse(text, &time::format_description::well_known::Rfc3339).ok().map(|t| t.unix_timestamp())
}

/// The details of a summary `value`: its services by group, its open incidents and its maintenance scheduled or under way.
fn details_of(value: &serde_json::Value) -> Details {
    let list = |key: &str| value.get(key).and_then(|v| v.as_array()).cloned().unwrap_or_default();
    let text = |v: &serde_json::Value, key: &str| v.get(key).and_then(|s| s.as_str()).unwrap_or_default().trim().to_string();
    let components = list("components");
    let groups: Vec<(String, String)> = components.iter().filter(|c| c.get("group").and_then(|g| g.as_bool()) == Some(true)).map(|c| (text(c, "id"), text(c, "name"))).collect();
    let mut services: Vec<(i64, Service)> = components
        .iter()
        .filter(|c| c.get("group").and_then(|g| g.as_bool()) != Some(true))
        .map(|c| {
            let group = groups.iter().find(|(id, _)| Some(id.as_str()) == c.get("group_id").and_then(|g| g.as_str())).map(|g| g.1.clone()).unwrap_or_default();
            let order = c.get("position").and_then(|p| p.as_i64()).unwrap_or(0);
            (order, Service { group, name: text(c, "name"), state: ServiceState::of(&text(c, "status")) })
        })
        .filter(|(_, s)| !s.name.is_empty())
        .collect();
    services.sort_by(|a, b| groups.iter().position(|g| g.1 == a.1.group).cmp(&groups.iter().position(|g| g.1 == b.1.group)).then(a.0.cmp(&b.0)));
    let event = |v: &serde_json::Value, maintenance: bool| {
        let latest = v.get("incident_updates").and_then(|u| u.as_array()).and_then(|u| u.first()).cloned().unwrap_or_default();
        let at = unix(latest.get("display_at").or(latest.get("created_at")).and_then(|t| t.as_str())).or(unix(v.get("updated_at").and_then(|t| t.as_str()))).unwrap_or(0);
        let update: String = text(&latest, "body").chars().filter(|c| !c.is_control() || *c == '\n').take(400).collect();
        Event {
            name: text(v, "name"),
            maintenance,
            status: text(v, "status"),
            update,
            at,
            from: unix(v.get("scheduled_for").and_then(|t| t.as_str())),
            until: unix(v.get("scheduled_until").and_then(|t| t.as_str())),
        }
    };
    let mut events: Vec<Event> = list("incidents").iter().filter(|i| !matches!(text(i, "status").as_str(), "resolved" | "postmortem")).map(|i| event(i, false)).collect();
    events.extend(list("scheduled_maintenances").iter().filter(|m| matches!(text(m, "status").as_str(), "scheduled" | "in_progress" | "verifying")).map(|m| event(m, true)));
    events.retain(|e| !e.name.is_empty());
    events.truncate(6);
    Details { services: services.into_iter().map(|s| s.1).collect(), events, metrics: Vec::new(), read_at: 0 }
}

/// A series of the status page's ([time, value] pairs, a day at one a minute) made `points` long (averages), and its last value.
pub fn series(json: &str, points: usize) -> Option<(Vec<f32>, f64)> {
    let pairs: Vec<(f64, f64)> = serde_json::from_str::<Vec<(f64, f64)>>(json).ok()?;
    let last = pairs.last()?.1;
    let per = pairs.len().div_ceil(points.max(1)).max(1);
    let out = pairs.chunks(per).map(|c| (c.iter().map(|p| p.1).sum::<f64>() / c.len() as f64) as f32).collect();
    Some((out, last))
}

/// Where the status page reads a graph (VRChat's own CDN, as status.vrchat.com's page does).
fn metric_url(kind: MetricKind) -> &'static str {
    match kind {
        MetricKind::OnlineUsers => "https://d31qqo63tn8lj0.cloudfront.net/visits.json",
        MetricKind::ApiLatency => "https://d31qqo63tn8lj0.cloudfront.net/apilatency.json",
        MetricKind::ApiRequests => "https://d31qqo63tn8lj0.cloudfront.net/apirequests.json",
        MetricKind::ApiErrors => "https://d31qqo63tn8lj0.cloudfront.net/apierrors.json",
    }
}


/// The summary's text, from the network. Never in a test.
#[cfg(not(test))]
fn fetch() -> anyhow::Result<String> {
    fetch_url(SUMMARY)
}

/// A page of the status page's, from the network, with the app's own name; never in a test.
#[cfg(not(test))]
fn fetch_url(url: &str) -> anyhow::Result<String> {
    let agent = orbiters_core::http_agent(Some(Duration::from_secs(5)), Some(Duration::from_secs(10)));
    let mut response = agent
        .get(url)
        .header("User-Agent", format!("Orbiters-N4N0/{} (+https://orbiters.cc)", orbiters_core::app_version()))
        .header("Accept", "application/json")
        .call()?;
    Ok(response.body_mut().with_config().limit(512 * 1024).read_to_string()?)
}

#[cfg(test)]
fn fetch() -> anyhow::Result<String> {
    anyhow::bail!("no network in tests") // i18n: not shown (tests only)
}

#[cfg(test)]
fn fetch_url(_url: &str) -> anyhow::Result<String> {
    anyhow::bail!("no network in tests") // i18n: not shown (tests only)
}

/// The graphs, read while the details are unfolded (48 points each: half an hour apiece).
fn metrics() -> Vec<Metric> {
    MetricKind::ALL.iter().filter_map(|kind| {
        let (points, last) = series(&fetch_url(metric_url(*kind)).ok()?, 48)?;
        Some(Metric { kind: *kind, points, last })
    }).collect()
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
                            Some(mut status) => {
                                status.details.read_at = time::OffsetDateTime::now_utc().unix_timestamp();
                                // The graphs only while someone unfolded the details (four small files from VRChat's own CDN).
                                if ctl.settings().status_details_open {
                                    status.details.metrics = metrics();
                                }
                                let wait = if status.health.troubled() { EVERY_TROUBLED } else { EVERY };
                                ctl.update(|s| s.vrchat_service = status);
                                wait
                            }
                            None => AFTER_FAILURE,
                        };
                        next = Some(Instant::now() + wait);
                    }
                    // Nothing shows it: asleep until a window or the overlay links, which wakes every loop (XCT-23: the
                    // service at rest wakes for nothing).
                    rest.wait(ctl.shown().then_some(Duration::from_secs(20)));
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
        let short = |s: Option<Status>| s.map(|s| (s.health, s.incidents));
        assert_eq!(short(parse(ALL_WELL)), Some((Health::Operational, vec![])));
        let incident = r#"{"status":{"indicator":"major","description":"Partial System Outage"},
            "incidents":[{"name":"Login issues","status":"investigating","impact":"major"},{"name":"Old one","status":"resolved","impact":"critical"}],
            "scheduled_maintenances":[]}"#;
        assert_eq!(short(parse(incident)), Some((Health::Major, vec!["Login issues".to_string()])));
        // A maintenance under way with the indicator still at none.
        let maintenance = r#"{"status":{"indicator":"none"},"incidents":[],"scheduled_maintenances":[{"name":"Database Maintenance","status":"in_progress","impact":"maintenance"}]}"#;
        assert_eq!(short(parse(maintenance)), Some((Health::Maintenance, vec!["Database Maintenance".to_string()])));
        // An incident the indicator does not count yet.
        let lagging = r#"{"status":{"indicator":"none"},"incidents":[{"name":"Friends list slow","status":"identified","impact":"minor"}]}"#;
        assert_eq!(parse(lagging).map(|s| s.health), Some(Health::Minor));
        assert_eq!(parse(r#"{"status":{"indicator":"critical"}}"#).map(|s| s.health), Some(Health::Critical));
        // Not a summary.
        assert_eq!(parse("<html>"), None);
        assert_eq!(parse(r#"{"page":{}}"#), None);
        assert!(Health::Minor.troubled() && !Health::Operational.troubled() && !Health::Unknown.troubled());
    }

    /// Round 4: the services by group in the page's order, the open incident with its latest update and when, the maintenance
    /// scheduled with its window, and a graph's series made short.
    #[test]
    fn the_details_are_read() {
        let page = r#"{"status":{"indicator":"minor"},
          "components":[
            {"id":"g1","name":"API / Website","group":true,"position":1},
            {"id":"g2","name":"Realtime Networking","group":true,"position":2},
            {"id":"c2","name":"Social / Friends List","status":"degraded_performance","group_id":"g1","position":2,"group":false},
            {"id":"c1","name":"Authentication / Login","status":"operational","group_id":"g1","position":1,"group":false},
            {"id":"c3","name":"Europe (Amsterdam)","status":"major_outage","group_id":"g2","position":1,"group":false}],
          "incidents":[{"name":"Friends list slow","status":"identified","impact":"minor","updated_at":"2026-12-02T10:30:00.000Z",
            "incident_updates":[{"body":"We found the cause.","status":"identified","created_at":"2026-12-02T10:20:00.000Z","display_at":"2026-12-02T10:21:00.000Z"},
                                {"body":"Looking into it.","status":"investigating","created_at":"2026-12-02T10:00:00.000Z"}]},
            {"name":"Gone","status":"resolved","impact":"minor"}],
          "scheduled_maintenances":[{"name":"Database Maintenance","status":"scheduled","impact":"maintenance",
            "scheduled_for":"2026-12-03T10:00:00.000Z","scheduled_until":"2026-12-03T13:00:00.000Z","incident_updates":[]}]}"#;
        let d = parse(page).unwrap().details;
        let names: Vec<(&str, &str, ServiceState)> = d.services.iter().map(|s| (s.group.as_str(), s.name.as_str(), s.state)).collect();
        assert_eq!(names, [
            ("API / Website", "Authentication / Login", ServiceState::Operational),
            ("API / Website", "Social / Friends List", ServiceState::Degraded),
            ("Realtime Networking", "Europe (Amsterdam)", ServiceState::MajorOutage),
        ]);
        assert_eq!(d.events.len(), 2, "the resolved one is gone");
        assert_eq!((d.events[0].update.as_str(), d.events[0].at), ("We found the cause.", 1_796_206_860));
        assert_eq!(event_state(&d.events[0]), "Cause found");
        assert!(d.events[1].maintenance && d.events[1].from == Some(1_796_292_000) && d.events[1].until == Some(1_796_302_800));
        let (points, last) = series("[[1,10],[2,20],[3,30],[4,40],[5,50]]", 2).unwrap();
        assert_eq!((points, last), (vec![20.0, 45.0], 50.0));
        assert_eq!(MetricKind::ApiLatency.value(0.2913).as_deref(), Some("291 ms"));
        assert_eq!(MetricKind::OnlineUsers.value(55080.0).as_deref(), Some("55\u{202f}080"));
        assert_eq!(MetricKind::ApiRequests.value(0.3), None);
        assert_eq!(series("not json", 4), None);
    }

    /// A test never reads the network.
    #[test]
    fn a_test_never_asks_the_status_page() {
        assert!(fetch().is_err());
    }
}
