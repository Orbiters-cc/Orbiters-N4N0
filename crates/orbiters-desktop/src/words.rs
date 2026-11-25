//! What the interface calls things that have another name on the Mac or on Linux, and how it says a moment.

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
    let t = time::UtcOffset::current_local_offset().map(|o| t.to_offset(o)).unwrap_or(t);
    // The whole date is one text, so each language puts day, month and year in its own order (Japanese: 2026年10月20日, 01:55).
    let month = match t.month() as u8 {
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
    };
    tr!("{day} {month} {year}, {time}", day = t.day(), month = month, year = t.year(), time = format!("{:02}:{:02}", t.hour(), t.minute()))
}

/// Unix seconds in local time, as [`local_time`].
pub fn local_time_unix(secs: u64) -> String {
    let Ok(t) = time::OffsetDateTime::from_unix_timestamp(secs as i64) else { return String::new() };
    local_time(&t.format(&time::format_description::well_known::Rfc3339).unwrap_or_default())
}
