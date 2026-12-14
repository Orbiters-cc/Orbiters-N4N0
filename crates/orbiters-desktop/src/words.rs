//! What the interface calls things that have another name on the Mac or on Linux, and how it says a moment.

use orbiters_core::locks::*;
use orbiters_i18n::{mark, tr, tr_ctx};

/// Where deleted files wait. These are English keys: the interface says `tr(BIN)` where it draws them (each starts a phrase with its article
/// in the languages that have one).
pub const BIN: &str = if cfg!(windows) { mark("recycle bin") } else { mark("Trash") };
/// The system's default microphone, as a choice among microphones.
pub const DEFAULT_MIC: &str = if cfg!(windows) { mark("Windows default") } else { mark("System default") };
/// The operating system.
pub const SYSTEM: &str = if cfg!(windows) {
    "Windows"
} else if cfg!(target_os = "macos") {
    "macOS"
} else {
    "Linux"
};

/// An ISO 8601 UTC time ("2026-10-20T01:55:12Z") in local time: "20 Oct 2026, 01:55". Each language puts the day, month and year in its
/// own order, but the date and the time always stay apart by ", " (the pages of the gallery and community split them there to show the time alone).
pub fn local_time(iso: &str) -> String {
    use time::format_description::well_known::Rfc3339;
    let Ok(t) = time::OffsetDateTime::parse(iso, &Rfc3339) else { return iso.to_string() };
    date_time(localized(t))
}

/// An ISO 8601 time as a local date alone: "20 Oct 2026" (each language's order). `None` when it is not one.
pub fn local_date(iso: &str) -> Option<String> {
    use time::format_description::well_known::Rfc3339;
    let t = localized(time::OffsetDateTime::parse(iso, &Rfc3339).ok()?);
    Some(tr!("{day} {month} {year}", day = t.day(), month = month_short(t.month() as u8), year = t.year()))
}

fn month_short(m: u8) -> &'static str {
    match m {
        1 => tr_ctx("month", "Jan"),
        2 => tr_ctx("month", "Feb"),
        3 => tr_ctx("month", "Mar"),
        4 => tr_ctx("month", "Apr"),
        5 => tr_ctx("month", "May"),
        6 => tr_ctx("month", "Jun"),
        7 => tr_ctx("month", "Jul"),
        8 => tr_ctx("month", "Aug"),
        9 => tr_ctx("month", "Sep"),
        10 => tr_ctx("month", "Oct"),
        11 => tr_ctx("month", "Nov"),
        _ => tr_ctx("month", "Dec"),
    }
}

fn date_time(t: time::OffsetDateTime) -> String {
    // The whole date is one text, so each language puts day, month and year in its own order (Japanese: 2026年10月20日, 01:55).
    let month = month_short(t.month() as u8);
    tr!("{day} {month} {year}, {time}", day = t.day(), month = month, year = t.year(), time = clock_text(t))
}

fn clock_text(t: time::OffsetDateTime) -> String {
    format!("{:02}:{:02}", t.hour(), t.minute())
}

/// This computer's offset from UTC (asked again once a minute: summer time).
pub fn offset() -> time::UtcOffset {
    local_offset().unwrap_or(time::UtcOffset::UTC)
}

fn localized(t: time::OffsetDateTime) -> time::OffsetDateTime {
    local_offset().map_or(t, |offset| t.to_offset(offset))
}

fn local_offset() -> Option<time::UtcOffset> {
    static KEPT: std::sync::Mutex<Option<(std::time::Instant, Option<time::UtcOffset>)>> = std::sync::Mutex::new(None);
    let mut kept = KEPT.locked();
    match *kept {
        Some((at, offset)) if at.elapsed().as_secs() < 60 => offset,
        _ => {
            let offset = time::UtcOffset::current_local_offset().ok();
            *kept = Some((std::time::Instant::now(), offset));
            offset
        }
    }
}

fn unix_date(secs: u64) -> Option<time::OffsetDateTime> {
    let t = time::OffsetDateTime::from_unix_timestamp(secs as i64).ok()?;
    // Keep the range previously accepted by the RFC 3339 formatter.
    (0..=9999).contains(&t.year()).then_some(t)
}

/// The time of day alone of Unix seconds, in local time: "21:30", as [`local_time`] ends.
pub fn local_clock(secs: u64) -> String {
    unix_date(secs).map(localized).map(clock_text).unwrap_or_default()
}

/// From one moment to a later one (Unix seconds), in local time: "28 Oct 2026, 21:30 – 22:30" on one day, both dates
/// otherwise, one moment alone as [`local_time`].
pub fn local_span(from: u64, to: u64) -> String {
    if from == to {
        return local_time_unix(from);
    }
    let start = unix_date(from).map(localized);
    let end = unix_date(to).map(localized);
    let end_text = match (start, end) {
        (Some(start), Some(end)) if start.date() == end.date() => clock_text(end),
        _ => end.map(date_time).unwrap_or_default(),
    };
    format!("{} – {end_text}", start.map(date_time).unwrap_or_default())
}

/// Unix seconds in local time, as [`local_time`].
pub fn local_time_unix(secs: u64) -> String {
    unix_date(secs).map(localized).map(date_time).unwrap_or_default()
}

