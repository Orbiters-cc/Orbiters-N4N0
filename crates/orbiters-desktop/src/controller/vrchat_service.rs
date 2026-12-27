//! VRChat's own service status (batch 1201 C, Enzo: "VRChat status showing on https://status.vrchat.com/ … Add a little
//! vrchat status state here in the desktop window and on the top right corner of the 'All tools' window in the overlay").
//!
//! status.vrchat.com is an Atlassian Statuspage: its public summary (`/api/v2/summary.json`, no account, nothing of the
//! person's sent) says the page's overall state (`status.indicator`), the incidents not resolved yet and the maintenance
//! under way. It is read only while a window or the overlay shows (`Controller::shown`), every [`EVERY`], sooner while
//! something is wrong, with the app's own name as its User-Agent. The incidents' names are VRChat's own English words,
//! shown as they are beside ours.
//!
//! Round 5 (Enzo: "The graphs don't seem to load … or it takes way too much time. On VRCNext it's instant"): the graphs were
//! read only with the summary, every five minutes, and only when the details were already unfolded at that moment, so an
//! unfold showed "reading…" for up to five minutes; a read while folded dropped them. Measured live on 2026-12-02: the summary
//! answers in 0.13 s, each graph (VRChat's own CloudFront, 25 to 50 kB) in 0.39 s. VRCNext (its public source, AppShell.cs)
//! reads the summary and then the four graphs one after the other when its panel opens, 15 s timeouts, nothing kept. Now:
//! the summary and the four graphs are read at once ([`read_all`]), each shown as soon as it came; they are read whenever a
//! window or the overlay shows (so unfolding finds them), again at an unfold when older than [`FRESH`], and kept on disk
//! ([`CACHE_FILE`]): the last copy shows at once at start, marked with its time while it is read again. Each graph says
//! when it is being read or could not be, with a Retry.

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

/// How long a read stays fresh: an unfold within it asks nothing (the graphs have a point a minute).
const FRESH: i64 = 60;
/// The last read on disk, in the app's cache folder: shown at once at start and at an unfold.
pub const CACHE_FILE: &str = "vrchat-status.json";
/// The oldest copy still shown (its time said) rather than nothing.
const KEPT: i64 = 24 * 3600;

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
    Details { services: services.into_iter().map(|s| s.1).collect(), events, ..Default::default() }
}

/// The day the graphs cover, and how many steps (half an hour each).
pub const DAY: i64 = 24 * 3600;
pub const STEPS: usize = 48;

/// A graph read: its steps' averages, when the first starts, its latest value.
#[derive(Clone, Debug, PartialEq)]
pub struct Series {
    pub points: Vec<Option<f32>>,
    pub start: i64,
    pub last: f64,
}

/// A series of the status page's ([time, value] pairs, one a minute; a value may be null) on the half-hour grid that ends
/// with `end`'s half hour: `steps` averages over the day before it, none where no sample fell (a gap, not a zero). Every
/// graph read at the same time gets the same grid, so their times line up whatever their own first and last minutes.
pub fn series(json: &str, end: i64, steps: usize) -> Option<Series> {
    let pairs: Vec<(f64, Option<f64>)> = serde_json::from_str(json).ok()?;
    let steps = steps.max(1);
    let step = DAY / steps as i64;
    let grid_end = (end.div_euclid(step) + 1) * step;
    let start = grid_end - DAY;
    let mut sums = vec![(0.0f64, 0u32); steps];
    let mut last: Option<(f64, f64)> = None;
    for (t, v) in pairs {
        let Some(v) = v.filter(|v| v.is_finite()) else { continue };
        if last.is_none_or(|(at, _)| t >= at) {
            last = Some((t, v));
        }
        let t = t as i64;
        if t < start || t >= grid_end {
            continue;
        }
        let i = ((t - start) / step) as usize;
        sums[i].0 += v;
        sums[i].1 += 1;
    }
    let points = sums.iter().map(|(sum, n)| (*n > 0).then(|| (*sum / *n as f64) as f32)).collect();
    Some(Series { points, start, last: last?.1 })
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


/// A page of the status page's, from the network, with the app's own name; never in a test.
#[cfg(not(test))]
fn fetch_url(url: &str) -> anyhow::Result<String> {
    let agent = orbiters_core::http_agent(Some(Duration::from_secs(4)), Some(Duration::from_secs(8)));
    let mut response = agent
        .get(url)
        .header("User-Agent", format!("Orbiters-N4N0/{} (+https://orbiters.cc)", orbiters_core::app_version()))
        .header("Accept", "application/json")
        .call()?;
    Ok(response.body_mut().with_config().limit(512 * 1024).read_to_string()?)
}

#[cfg(test)]
fn fetch_url(_url: &str) -> anyhow::Result<String> {
    anyhow::bail!("no network in tests") // i18n: not shown (tests only)
}

/// Now, in Unix seconds.
fn now_unix() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

/// What one request brought: the summary read, or one graph's points (none: it failed).
#[derive(Debug)]
pub enum Piece {
    Summary(Option<Status>),
    Graph(MetricKind, Option<Series>),
}

/// Reads the summary and (`graphs`) the four graphs all at once, each handed to `got` the moment it came: the slowest
/// request is all an unfold waits for, never their sum. The graphs are laid on the grid ending at `end` (now).
pub fn read_all(fetch: &(dyn Fn(&str) -> anyhow::Result<String> + Sync), graphs: bool, end: i64, got: &(dyn Fn(Piece) + Sync)) {
    std::thread::scope(|s| {
        if graphs {
            for kind in MetricKind::ALL {
                s.spawn(move || got(Piece::Graph(kind, fetch(metric_url(kind)).ok().as_deref().and_then(|json| series(json, end, STEPS)))));
            }
        }
        got(Piece::Summary(fetch(SUMMARY).ok().as_deref().and_then(parse)));
    });
}

/// The graph of `kind` in `status`, made when it is not there yet (in their order).
fn metric_mut(status: &mut Status, kind: MetricKind) -> &mut Metric {
    let metrics = &mut status.details.metrics;
    if !metrics.iter().any(|m| m.kind == kind) {
        metrics.push(Metric { kind, ..Default::default() });
        metrics.sort_by_key(|m| MetricKind::ALL.iter().position(|k| *k == m.kind));
    }
    metrics.iter_mut().find(|m| m.kind == kind).expect("just made")
}

/// Marks what is about to be read as being read; what shows stays meanwhile.
pub fn reading(status: &mut Status, graphs: bool) {
    status.details.loading = true;
    if graphs {
        for kind in MetricKind::ALL {
            metric_mut(status, kind).loading = true;
        }
    }
}

/// `piece` into the status shown, read at `now`: a failed read keeps what was shown and says so.
pub fn apply(status: &mut Status, piece: Piece, now: i64) {
    match piece {
        Piece::Summary(Some(mut fresh)) => {
            fresh.details.metrics = std::mem::take(&mut status.details.metrics);
            fresh.details.read_at = now;
            *status = fresh;
        }
        Piece::Summary(None) => {
            status.details.loading = false;
            status.details.failed = true;
        }
        Piece::Graph(kind, got) => {
            let m = metric_mut(status, kind);
            m.loading = false;
            match got {
                Some(series) => {
                    m.points = series.points;
                    m.start = series.start;
                    m.last = series.last;
                    m.failed = false;
                    m.read_at = now;
                }
                None => m.failed = true,
            }
        }
    }
}

/// Whether an unfold at `now` should read again: nothing read yet, a failure, or older than [`FRESH`].
pub fn stale(status: &Status, now: i64) -> bool {
    let d = &status.details;
    d.read_at == 0 || d.failed || now - d.read_at >= FRESH || MetricKind::ALL.iter().any(|k| d.metric(*k).is_none_or(|m| m.failed || now - m.read_at >= FRESH))
}

/// The copy on disk in `dir`, when there is one not older than [`KEPT`] (graphs older than that are left out).
pub fn load(dir: &std::path::Path, now: i64) -> Option<Status> {
    let mut status: Status = serde_json::from_slice(&std::fs::read(dir.join(CACHE_FILE)).ok()?).ok()?;
    if now - status.details.read_at > KEPT {
        return None;
    }
    status.details.loading = false;
    status.details.metrics.retain(|m| m.read_at > 0 && now - m.read_at <= KEPT && !m.points.is_empty());
    for m in &mut status.details.metrics {
        m.loading = false;
    }
    Some(status)
}

/// Keeps `status` on disk in `dir` (what was read: nothing of the person's).
pub fn save(dir: &std::path::Path, status: &Status) {
    let mut kept = status.clone();
    kept.details.loading = false;
    kept.details.metrics.retain(|m| !m.points.is_empty());
    if let Ok(bytes) = serde_json::to_vec(&kept) {
        orbiters_core::paths::write_cache_file(&dir.join(CACHE_FILE), &bytes).or_log("VRChat status cache");
    }
}

/// The service reads the page (its loop started): screenshots and tests, whose controllers never start it, read nothing.
static STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A read under way (one at a time; an ask meanwhile is answered by it).
static READING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

impl Controller {
    /// Reads the summary and (`graphs`) the graphs at once, on a thread of its own; nothing when a read is under way.
    fn status_read(self: &Shared, graphs: bool) {
        use std::sync::atomic::Ordering;
        if !STARTED.load(Ordering::SeqCst) || READING.swap(true, Ordering::SeqCst) {
            return;
        }
        self.update(|s| reading(&mut s.vrchat_service, graphs));
        let ctl = self.clone();
        let spawned = std::thread::Builder::new().name("vrchat-status-read".into()).spawn(move || {
            read_all(&fetch_url, graphs, now_unix(), &|piece| {
                let now = now_unix();
                ctl.update(|s| apply(&mut s.vrchat_service, piece, now));
            });
            let status = ctl.view().vrchat_service.clone();
            save(&orbiters_core::paths::cache_dir(), &status);
            READING.store(false, Ordering::SeqCst);
        });
        if let Err(e) = spawned {
            READING.store(false, Ordering::SeqCst);
            self.update(|s| apply(&mut s.vrchat_service, Piece::Summary(None), now_unix()));
            Err::<(), _>(e).or_log("a thread could not be started");
        }
    }

    /// The details were unfolded (the window's side, the overlay's sheet), or their Retry pressed (`force`): read again
    /// unless what shows is fresh.
    pub fn vrchat_status_refresh(self: &Shared, force: bool) {
        if force || stale(&self.view().vrchat_service, now_unix()) {
            self.status_read(true);
        }
    }

    /// Reads VRChat's status page while something shows it ([`EVERY`], sooner while something is wrong), the graphs with it
    /// so that unfolding finds them; the last copy on disk first.
    pub(super) fn start_vrchat_service(self: &Shared) {
        STARTED.store(true, std::sync::atomic::Ordering::SeqCst);
        let mut loaded = false;
        let mut next: Option<Instant> = None;
        self.schedule(super::scheduler::Lane::Local, "vrchat-service", |_| (), move |ctl| {
            if ctl.quitting.load(std::sync::atomic::Ordering::Relaxed) {
                return super::scheduler::Step::Done;
            }
            if !loaded {
                loaded = true;
                if let Some(kept) = load(&orbiters_core::paths::cache_dir(), now_unix()) {
                    ctl.update(|s| s.vrchat_service = kept);
                }
            }
            if ctl.shown() && next.is_none_or(|at| Instant::now() >= at) {
                let now = ctl.view().vrchat_service.clone();
                let wait = if now.details.failed { AFTER_FAILURE } else if now.health.troubled() { EVERY_TROUBLED } else { EVERY };
                // What an unfold has just read is not read again.
                if now.details.read_at == 0 || now_unix() - now.details.read_at >= FRESH {
                    ctl.status_read(true);
                }
                next = Some(Instant::now() + wait);
            }
            // Nothing shows it: asleep until a window or the overlay links, which wakes every loop (XCT-23: the
            // service at rest wakes for nothing).
            super::scheduler::Step::Wait(ctl.shown().then_some(Duration::from_secs(20)))
        });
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
        let got = series("[[0,10],[60,20],[43200,30],[43260,50]]", 43_260, 2).unwrap();
        assert_eq!((got.points, got.start, got.last), (vec![Some(15.0), Some(40.0)], 0, 50.0));
        assert_eq!(MetricKind::ApiLatency.value(0.2913), None, "the page rescales it: no unit to claim");
        assert_eq!(MetricKind::OnlineUsers.value(55080.0).as_deref(), Some("55\u{202f}080"));
        assert_eq!(MetricKind::ApiRequests.value(0.3), None);
        assert_eq!(series("not json", 0, 4), None);
    }

    /// A test never reads the network.
    #[test]
    fn a_test_never_asks_the_status_page() {
        assert!(fetch_url(SUMMARY).is_err());
    }

    /// A day of a graph as VRChat's CDN answers it (two points of it), and when they were read.
    const GRAPH: &str = "[[1796164800,0.2],[1796164860,0.3]]";
    const END: i64 = 1_796_164_900;

    /// status.vrchat.com's own answers of 2026-12-02 (tests/fixtures/vrchat-status: a day at a minute each), read on one
    /// half-hour grid: the four graphs line up (one start, 48 steps) whatever their own first minutes, every step has a value,
    /// online users stay within what was recorded, the rescaled graphs within 0 and 1, and the latency claims no unit.
    #[test]
    fn the_live_answers_read_on_one_grid() {
        let end = 1_796_251_260;
        let read = |json: &str| series(json, end, STEPS).expect("a series");
        let all = [
            read(include_str!("../../tests/fixtures/vrchat-status/visits.json")),
            read(include_str!("../../tests/fixtures/vrchat-status/apilatency.json")),
            read(include_str!("../../tests/fixtures/vrchat-status/apirequests.json")),
            read(include_str!("../../tests/fixtures/vrchat-status/apierrors.json")),
        ];
        for s in &all {
            assert_eq!(s.points.len(), STEPS);
            assert_eq!(s.start, all[0].start);
            assert!(s.points.iter().all(|p| p.is_some()), "{s:?}");
        }
        assert!(all[0].points.iter().flatten().all(|v| (54_000.0..=103_000.0).contains(v)));
        assert_eq!(all[0].last, 77_155.0);
        assert!(all[1].points.iter().chain(all[2].points.iter()).flatten().all(|v| (0.0..=1.0).contains(v)));
        assert_eq!(MetricKind::ApiLatency.value(all[1].last), None);
        assert_eq!(MetricKind::ApiErrors.value(all[3].last).as_deref(), Some("0.0 %"));
        let summary = parse(include_str!("../../tests/fixtures/vrchat-status/summary.json")).expect("the summary");
        assert_eq!(summary.health, Health::Operational);
        assert!(summary.details.services.len() >= 4, "{:?}", summary.details.services);
    }

    /// A null sample is a gap, never a zero, and a step no sample fell in stays empty.
    #[test]
    fn missing_samples_are_gaps() {
        let s = series("[[0,1],[60,null],[7200,3]]", 7_200, STEPS).expect("a series");
        assert_eq!(s.points[43], Some(1.0));
        assert_eq!(s.points[44], None);
        assert_eq!(s.points[47], Some(3.0));
        assert_eq!(s.points.iter().flatten().count(), 2);
        assert_eq!(s.last, 3.0);
    }

    /// Round 5: the summary and the four graphs are asked at once, each shown as it comes: no answer comes before all five are
    /// asked for; one failing graph says so and the others still come.
    #[test]
    fn the_summary_and_the_graphs_are_read_at_once() {
        let (asked, all_asked) = (std::sync::Mutex::new(0), std::sync::Condvar::new());
        let fake = |url: &str| -> anyhow::Result<String> {
            let mut n = asked.lock().unwrap();
            *n += 1;
            all_asked.notify_all();
            let (n, late) = all_asked.wait_timeout_while(n, Duration::from_secs(20), |n| *n < 5).unwrap();
            drop(n);
            if late.timed_out() {
                anyhow::bail!("asked one after another") // i18n: not shown (tests only)
            }
            if url == SUMMARY {
                Ok(ALL_WELL.to_string())
            } else if url.ends_with("apierrors.json") {
                anyhow::bail!("timed out") // i18n: not shown (tests only)
            } else {
                Ok(GRAPH.to_string())
            }
        };
        let status = std::sync::Mutex::new(Status::default());
        reading(&mut status.lock().unwrap(), true);
        assert!(status.lock().unwrap().details.metrics.iter().all(|m| m.loading && m.points.is_empty()));
        read_all(&fake, true, 1_796_164_900, &|piece| apply(&mut status.lock().unwrap(), piece, 1_000));
        assert_eq!(*asked.lock().unwrap(), 5);
        let status = status.into_inner().unwrap();
        assert_eq!(status.health, Health::Operational);
        assert_eq!(status.details.read_at, 1_000);
        assert_eq!(status.details.metrics.iter().map(|m| m.kind).collect::<Vec<_>>(), MetricKind::ALL);
        for m in &status.details.metrics {
            assert!(!m.loading, "{m:?}");
            assert_eq!(m.failed, m.kind == MetricKind::ApiErrors, "{m:?}");
            assert_eq!(m.points.is_empty(), m.kind == MetricKind::ApiErrors, "{m:?}");
        }
    }

    /// A read that fails keeps what showed (marked), a summary read keeps the graphs, and only a fresh read is not asked again.
    #[test]
    fn a_failed_read_keeps_what_showed() {
        let mut status = Status::default();
        assert!(stale(&status, 1_000));
        apply(&mut status, Piece::Summary(parse(ALL_WELL)), 1_000);
        for kind in MetricKind::ALL {
            apply(&mut status, Piece::Graph(kind, series(GRAPH, END, STEPS)), 1_000);
        }
        assert!(!stale(&status, 1_030));
        assert!(stale(&status, 1_000 + FRESH));
        apply(&mut status, Piece::Graph(MetricKind::ApiLatency, None), 1_100);
        let latency = status.details.metric(MetricKind::ApiLatency).unwrap();
        assert!(latency.failed && latency.points.last() == Some(&Some(0.25)) && latency.read_at == 1_000, "{latency:?}");
        assert!(stale(&status, 1_101));
        apply(&mut status, Piece::Summary(None), 1_100);
        assert!(status.details.failed && status.health == Health::Operational && status.details.services.len() == 1);
        apply(&mut status, Piece::Summary(parse(ALL_WELL)), 1_200);
        assert!(!status.details.failed && status.details.metrics.len() == 4 && status.details.read_at == 1_200);
    }

    /// The last read on disk shows at once at the next start (in the test's own folder), and not once it is a day old.
    #[test]
    fn the_last_read_is_kept_on_disk() {
        let dir = crate::pages::test_root().join(format!("vrchat-status-{}", std::process::id()));
        let mut status = Status::default();
        apply(&mut status, Piece::Summary(parse(ALL_WELL)), 1_000);
        apply(&mut status, Piece::Graph(MetricKind::OnlineUsers, series(GRAPH, END, STEPS)), 1_000);
        reading(&mut status, true);
        save(&dir, &status);
        let kept = load(&dir, 1_300).expect("kept");
        assert_eq!(kept.health, Health::Operational);
        assert!(!kept.details.loading);
        assert_eq!(kept.details.metrics.len(), 1, "graphs never read are not kept: {:?}", kept.details.metrics);
        assert!(!kept.details.metrics[0].loading);
        assert!(load(&dir, 1_000 + KEPT + 1).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
