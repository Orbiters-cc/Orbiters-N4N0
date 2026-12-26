//! What a flow of the fifth kind has besides (batch 1237, slice 6): a pad or a knob that starts it, a day of the year, the blanks of its
//! texts, and what must be said of its account and Discord steps before it is kept.

use super::{all_of, filled, marked, Check, Clock, Facts, Flow, Goes, More, Run, Start, Step, INVITE_MOST};
use crate::automations::is_user_id;
use crate::routes::midi::What;
use orbiters_core::launcher::{BIO_MAX, STATUS_TEXT_MAX};
use orbiters_core::social::MESSAGE_MAX;
use orbiters_i18n::{fill, tr, tr_ctx};
use serde::{Deserialize, Serialize};

/// The blanks a text may have, as they are written in it.
pub const BLANKS: [&str; 10] = ["{friend}", "{time}", "{world}", "{people}", "{avatar}", "{instance}", "{friends}", "{status}", "{text}", "{value}"]; // i18n: not shown (written by the page's buttons)
/// Those older versions of the app do not fill in.
const NEW: std::ops::Range<usize> = 4..9;
/// The longest a step waits for a check to hold (minutes), and how long it does unless said otherwise.
pub const UNTIL_MOST: u16 = 60;
pub const UNTIL: u16 = 30;
/// The most characters posted to Discord.
pub const POST_MOST: usize = 500;

/// One pad, key, knob or wheel of a MIDI device.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Dial {
    /// The device's name, as Windows says it.
    pub device: String,
    /// 1 to 16.
    pub channel: u8,
    pub what: What,
}

impl Dial {
    pub fn ok(&self) -> bool {
        let number = match self.what { What::Note(n) | What::Control(n) => n, _ => 0 };
        !self.device.trim().is_empty() && (1..=16).contains(&self.channel) && number < 128
    }

    /// "Knob 7 of Launch Control".
    pub fn says(&self) -> String {
        let device = match self.device.as_str() {
            "" => "…",
            blank if super::document::is_blank(blank) => super::document::Of::Midi.name(),
            device => device,
        };
        fill(tr_ctx("midi", "{control} of {device}"), &[("control", &self.what.says()), ("device", &device)])
    }
}

/// A channel of Discord: its number in this computer's sealed store and the person's name for it. Its address is never in a flow.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hook {
    pub id: String,
    pub name: String,
}

/// A channel's number and its address as it is kept, of what the person pasted; none: it is no webhook address of Discord. Nothing is ever
/// sent anywhere else.
pub fn webhook(address: &str) -> Option<(String, String)> {
    let rest = address.trim().strip_prefix("https://")?;
    let (host, path) = rest.split_once('/')?;
    if !["discord.com", "discordapp.com", "ptb.discord.com", "canary.discord.com"].contains(&host) {
        return None;
    }
    let (path, thread) = match path.split_once('?') {
        Some((path, query)) => (path, Some(query.strip_prefix("thread_id=").filter(|t| number_ok(t))?)),
        None => (path, None),
    };
    let mut parts = path.trim_end_matches('/').strip_prefix("api/")?.split('/').skip_while(|p| p.strip_prefix('v').is_some_and(|v| v.bytes().all(|b| b.is_ascii_digit()) && !v.is_empty()));
    let ("webhooks", id, token, None) = (parts.next()?, parts.next()?, parts.next()?, parts.next()) else { return None };
    let safe = token.len() >= 20 && token.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if !number_ok(id) || !safe {
        return None;
    }
    let (at, thread) = thread.map_or_else(|| (id.to_string(), String::new()), |t| (format!("{id}-{t}"), format!("?thread_id={t}")));
    Some((at, format!("https://discord.com/api/webhooks/{id}/{token}{thread}")))
}

/// What a channel is called until the person names it: by the end of its number.
pub fn hook_name(id: &str) -> String {
    tr!("Discord channel {number}", number = id.get(id.len().saturating_sub(4)..).unwrap_or(id))
}

fn number_ok(n: &str) -> bool {
    (5..=25).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit())
}

pub(super) fn midi_says(dial: &Dial, is: Goes) -> String {
    let name = marked(&dial.says());
    match (dial.what, is) {
        // None chosen yet.
        (What::Note(_), Goes::On) if dial.device.trim().is_empty() => tr("When I press a MIDI pad").into(),
        (What::Note(_), Goes::Off) if dial.device.trim().is_empty() => tr("When I let go of a MIDI pad").into(),
        (What::Note(_), Goes::On) => tr!("When I press {pad}", pad = name),
        (What::Note(_), Goes::Off) => tr!("When I let go of {pad}", pad = name),
        _ => is.says(&name),
    }
}

/// The year, the month and the day of the day counted from 1970-01-01.
pub fn date(day: i64) -> (i64, u8, u8) {
    // Counted in eras of 400 years that start on 1 March of year 0: the day a leap year adds is then a year's last.
    let day = day + 719_468;
    let (era, day) = (day.div_euclid(146_097), day.rem_euclid(146_097));
    let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let of_month = day - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    (year + era * 400 + i64::from(month <= 2), month as u8, of_month as u8)
}

/// Whether there is such a day in some year.
pub fn day_ok(month: u8, day: u8) -> bool {
    let long = match month {
        1..=12 => [31, 29, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31][usize::from(month) - 1],
        _ => 0,
    };
    (1..=long).contains(&day)
}

/// The months' names, January first.
pub fn month_name(month: u8) -> &'static str {
    match month {
        1 => tr("January"),
        2 => tr("February"),
        3 => tr("March"),
        4 => tr("April"),
        5 => tr("May"),
        6 => tr("June"),
        7 => tr("July"),
        8 => tr("August"),
        9 => tr("September"),
        10 => tr("October"),
        11 => tr("November"),
        _ => tr("December"),
    }
}

/// "31 December", "31 December 2026".
pub fn date_says(month: u8, day: u8, year: Option<u16>) -> String {
    let (day, month) = (day.to_string(), month_name(month));
    match year {
        None => fill(tr_ctx("date", "{day} {month}"), &[("day", &day), ("month", &month)]),
        Some(year) => fill(tr_ctx("date", "{day} {month} {year}"), &[("day", &day), ("month", &month), ("year", &year)]),
    }
}

/// `words` with their blanks filled for this run.
pub fn fill_in(words: &str, run: &Run, facts: &Facts) -> String {
    fill_with(words, run, facts, str::to_string)
}

/// [`fill_in`], each value changed by `each` first: what other people wrote is not to be read as anything but their words.
pub fn fill_with(words: &str, run: &Run, facts: &Facts, each: impl Fn(&str) -> String) -> String {
    let known = |text: &str| if text.trim().is_empty() { "?".to_string() } else { text.trim().to_string() };
    let world = if facts.world.is_empty() { tr("a private world").to_string() } else { facts.world.clone() };
    let people = facts.people.map_or_else(|| "?".to_string(), |n| n.to_string());
    let friends = if facts.friends.is_empty() { tr("no friends").to_string() } else { facts.friends.clone() };
    let values: [String; BLANKS.len()] = [all_of(&run.people), facts.time.clone(), world, people, known(&facts.avatar), known(&facts.access), friends, known(&facts.status), known(&facts.text), super::osc::value_of(run)];
    let blanks: Vec<(&str, String)> = BLANKS.into_iter().zip(values.iter().map(|v| each(v))).collect();
    filled(words, &blanks)
}

/// Whether `flow` has anything only a program of the fifth kind runs.
pub(super) fn uses(flow: &Flow) -> bool {
    let check = |c: &Check| matches!(c, Check::Clock(Clock::Date { .. }) | Check::More(More::MyText { .. } | More::TheirText { whole: true, .. }));
    let step = |s: &Step| match s {
        Step::Tell { text } => BLANKS[NEW].iter().any(|b| text.contains(b)),
        s => s.is_new(),
    };
    matches!(flow.start, Start::Midi { .. }) || flow.checks().any(check) || flow.all_steps().any(step)
}

impl Step {
    /// One of those this module is about.
    pub fn is_new(&self) -> bool {
        matches!(
            self,
            Step::Home { .. } | Step::StatusText { .. } | Step::Bio { .. } | Step::AskInvite { .. } | Step::Answer { .. } | Step::Bring { .. } | Step::Discord { .. } | Step::Close | Step::Until { .. }
        )
    }
}

/// Whether `step` may be kept in a flow that starts by `start`.
pub(super) fn step_ok(start: &Start, step: &Step) -> Result<(), super::Wrong> {
    let long = |text: &str, most: usize| if text.chars().count() > most { Err(tr("That text is too long")) } else { Ok(()) };
    let said = |text: &str| if text.trim().is_empty() { Err(tr("Write the text")) } else { Ok(()) };
    match step {
        Step::Home { world: Some(w) } if !orbiters_core::vrchat_log::is_vrchat_id(&w.id, "wrld_") => Err(tr("Choose a world")),
        // An empty one would wipe what is there.
        Step::StatusText { text } => said(text).and_then(|()| long(text, STATUS_TEXT_MAX)),
        Step::Bio { text } => said(text).and_then(|()| long(text, BIO_MAX)),
        Step::AskInvite { to: None, .. } if !start.can_invite() => Err(tr("Choose who is asked for an invite")),
        Step::AskInvite { to: Some(p), .. } if !is_user_id(&p.id) => Err(tr("Choose who is asked for an invite")),
        Step::AskInvite { text, .. } => long(text, MESSAGE_MAX),
        Step::Answer { .. } if !matches!(start, Start::Invited { .. } | Start::InviteRequest { .. }) => Err(tr("An answer needs an invite or an invite request to start it")),
        Step::Answer { text } => said(text).and_then(|()| long(text, MESSAGE_MAX)),
        Step::Bring { people } if people.is_empty() || people.len() > INVITE_MOST || people.iter().any(|p| !is_user_id(&p.id)) => Err(tr("Choose one to five friends")),
        Step::Discord { hook, .. } if hook.id.is_empty() => Err(tr("Choose a Discord channel")),
        Step::Discord { text, card, .. } => if *card { Ok(()) } else { said(text) }.and_then(|()| long(text, POST_MOST)),
        Step::Until { minutes, .. } if *minutes == 0 || *minutes > UNTIL_MOST => Err(tr("Choose from 1 minute to 1 hour")),
        _ => Ok(()),
    }
}

#[cfg(test)]
#[path = "also_tests.rs"]
mod tests;
