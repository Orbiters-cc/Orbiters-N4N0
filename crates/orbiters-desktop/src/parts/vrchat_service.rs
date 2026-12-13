//! `controller::vrchat_service`'s part of the state (moved here unchanged: the state is below the service, `layers`).

use orbiters_i18n::{mark, tr};
use serde::{Deserialize, Serialize};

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
    /// Round 4: all the status page gives, for the unfolded details.
    #[serde(default)]
    pub details: Details,
}

/// A service of VRChat's as its status page lists it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ServiceState {
    #[default]
    Unknown,
    Operational,
    Degraded,
    PartialOutage,
    MajorOutage,
    Maintenance,
}

impl ServiceState {
    pub fn of(text: &str) -> Self {
        match text {
            "operational" => Self::Operational,
            "degraded_performance" => Self::Degraded,
            "partial_outage" => Self::PartialOutage,
            "major_outage" => Self::MajorOutage,
            "under_maintenance" => Self::Maintenance,
            _ => Self::Unknown,
        }
    }

    pub fn says(self) -> &'static str {
        tr(match self {
            Self::Unknown => mark("Unknown"),
            Self::Operational => mark("Working"),
            Self::Degraded => mark("Slow"),
            Self::PartialOutage => mark("Partly down"),
            Self::MajorOutage => mark("Down"),
            Self::Maintenance => mark("Maintenance"),
        })
    }

    /// Its dot as the overall state's.
    pub fn health(self) -> Health {
        match self {
            Self::Unknown => Health::Unknown,
            Self::Operational => Health::Operational,
            Self::Maintenance => Health::Maintenance,
            Self::Degraded | Self::PartialOutage => Health::Minor,
            Self::MajorOutage => Health::Major,
        }
    }
}

/// A service, in its group ("API / Website", "Realtime Networking").
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Service {
    pub group: String,
    pub name: String,
    pub state: ServiceState,
}

/// An incident not resolved, or a maintenance scheduled or under way.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub name: String,
    pub maintenance: bool,
    /// Its state as the page words it ("investigating", "scheduled", "in_progress"…), shown in ours ([`event_state`]).
    pub status: String,
    /// Its latest update's words (VRChat's, shown as they are) and when (Unix seconds).
    pub update: String,
    pub at: i64,
    /// A maintenance's window (Unix seconds).
    pub from: Option<i64>,
    pub until: Option<i64>,
}

/// A graph of the status page's: its points over the last day (oldest first) and its latest value.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Metric {
    pub kind: MetricKind,
    /// Half-hour averages on one grid for all the graphs (so they line up), none where no sample fell (a gap, never a zero).
    pub points: Vec<Option<f32>>,
    pub last: f64,
    /// When the first half hour starts (Unix seconds): the graphs' time axis.
    #[serde(default)]
    pub start: i64,
    /// Being read now (its points, when it has some, are the last ones read meanwhile).
    #[serde(default)]
    pub loading: bool,
    /// Its last read failed (its points, when it has some, are older).
    #[serde(default)]
    pub failed: bool,
    /// When its points were read (Unix seconds; 0: never).
    #[serde(default)]
    pub read_at: i64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MetricKind {
    #[default]
    OnlineUsers,
    ApiLatency,
    ApiRequests,
    ApiErrors,
}

impl MetricKind {
    pub const ALL: [MetricKind; 4] = [MetricKind::OnlineUsers, MetricKind::ApiLatency, MetricKind::ApiRequests, MetricKind::ApiErrors];

    pub fn title(self) -> &'static str {
        tr(match self {
            Self::OnlineUsers => mark("Online users"),
            Self::ApiLatency => mark("API latency"),
            Self::ApiRequests => mark("API requests"),
            Self::ApiErrors => mark("API error rate"),
        })
    }

    /// Its latest value in words: people, a percentage; none for API latency and requests, which the page itself rescales
    /// (0 to 1 over the day, no unit: its script marks them `rescaled` and draws no axis), so only their shape means something.
    /// (Round 4 said "1 ms" for a latency at its day's top.)
    pub fn value(self, last: f64) -> Option<String> {
        match self {
            Self::OnlineUsers => Some(group_thousands(last.round() as u64)),
            Self::ApiLatency | Self::ApiRequests => None,
            Self::ApiErrors => Some(format!("{:.1} %", last * 100.0)),
        }
    }

    /// The page rescales it (shape only).
    pub fn rescaled(self) -> bool {
        matches!(self, Self::ApiLatency | Self::ApiRequests)
    }
}

fn group_thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push('\u{202f}');
        }
        out.push(c);
    }
    out
}

/// What the unfolded status shows.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Details {
    pub services: Vec<Service>,
    pub events: Vec<Event>,
    pub metrics: Vec<Metric>,
    /// When the page was read (Unix seconds).
    pub read_at: i64,
    /// The summary is being read now; its last read failed (what shows is older, or nothing).
    #[serde(default)]
    pub loading: bool,
    #[serde(default)]
    pub failed: bool,
}

impl Details {
    /// The graph of `kind`, when it was asked for or read.
    pub fn metric(&self, kind: MetricKind) -> Option<&Metric> {
        self.metrics.iter().find(|m| m.kind == kind)
    }
}

/// An incident's or maintenance's state, in our words.
pub fn event_state(event: &Event) -> &'static str {
    // The status page's own codes are matched outside `tr(…)`: only the marked words are text a person reads.
    let said = match event.status.as_str() {
        "investigating" => mark("Investigating"),
        "identified" => mark("Cause found"),
        "monitoring" => mark("Fixed, watched"),
        "scheduled" => mark("Scheduled"),
        "in_progress" => mark("Under way"),
        "verifying" => mark("Checking"),
        _ if event.maintenance => mark("Maintenance"),
        _ => mark("Incident"),
    };
    tr(said)
}

