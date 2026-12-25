//! What ChatGPT may ask of a flow ([`super::Start::Asked`]), and what a flow does on the person's Orbiters account (batch 1237,
//! slice 5).
//!
//! ChatGPT reaches a flow through Orbiters, by a number that says nothing ([`Key::number`]) and the name the person gave it. It can say
//! one thing with it, when the flow lets it: one of the four statuses, or a friend's name that is looked for here. Whatever else
//! it writes is not read. A text it found somewhere can so do no more than press what the person allowed; what asks first, asks
//! on this computer or in the headset.

use super::{Offset, Start, DAY_S};
use crate::automations::Person;
use crate::names::{self, Found};
use orbiters_core::launcher::Status;
use orbiters_i18n::tr;
use serde::{Deserialize, Serialize};

/// The most characters of the name ChatGPT sees.
pub const NAME_MOST: usize = 60;
/// Orbiters' own limits of an event's title and text, an idea's, and a commission's update.
pub const TITLE_MOST: usize = 64;
pub const TEXT_MOST: usize = 500;
/// How long an event may last (minutes).
pub const LASTS: [u16; 8] = [30, 60, 90, 120, 180, 240, 360, 720];

/// The one thing ChatGPT may say with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Takes {
    /// One of VRChat's four statuses.
    Status,
    /// A friend, by the name the person said.
    Friend,
}

impl Takes {
    /// As Orbiters knows it.
    pub fn key(self) -> &'static str {
        match self {
            Takes::Status => "status", // i18n: not shown (a key)
            Takes::Friend => "friend", // i18n: not shown (a key)
        }
    }
}

/// What the one thing said is, or why it is none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    Nothing,
    Status(Status),
    Friend(Person),
    /// It said none, or none of the four.
    Missing,
    /// No friend by that name, or several: only this computer says which it was.
    NoFriend,
}

/// What `value` is for a flow that takes `takes`; `friends`: the account's, by id and name.
pub fn said<'a>(takes: Option<Takes>, value: Option<&str>, friends: impl IntoIterator<Item = (&'a str, &'a str)>) -> Said {
    let value = value.map(str::trim).filter(|v| !v.is_empty());
    match (takes, value) {
        (None, _) => Said::Nothing,
        (Some(_), None) => Said::Missing,
        (Some(Takes::Status), Some(v)) => match v.to_ascii_lowercase().replace([' ', '-'], "_").as_str() {
            "join_me" => Said::Status(Status::JoinMe),
            "active" | "online" => Said::Status(Status::Active),
            "ask_me" => Said::Status(Status::AskMe),
            "busy" | "do_not_disturb" => Said::Status(Status::Busy),
            _ => Said::Missing,
        },
        (Some(Takes::Friend), Some(v)) => match names::find(v, friends.into_iter().map(|(id, name)| (Person::new(id, name), name))) {
            Found::One(p) => Said::Friend(p),
            _ => Said::NoFriend,
        },
    }
}

/// Whether the name says something and is short enough.
pub fn name_ok(name: &str) -> bool {
    !name.trim().is_empty() && name.chars().count() <= NAME_MOST
}

/// This computer's own secret for the numbers its flows go by: two computers of the same person never use the same one, and a number
/// says neither which flow it is nor how many there are.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Key(pub String);

impl Key {
    /// The number Orbiters knows a flow by: the same as long as the flow is there, never 0.
    pub fn number(&self, account: &str, flow: u64, made_at: i64) -> u64 {
        let digest = orbiters_core::vrchat_accounts::friend_hash(&format!("{}/{account}/{flow}/{made_at}", self.0)); // i18n: not shown (a key)
        u64::from_str_radix(&digest[..16], 16).unwrap_or(1).max(1)
    }
}

/// An event as a flow drafts it on Orbiters: the next time that day and hour come.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    pub title: String,
    pub text: String,
    /// Where it is.
    pub world: Person,
    /// The day of the week (0 = Monday); none: the first time that hour comes.
    #[serde(default)]
    pub day: Option<u8>,
    /// Minute of the day.
    pub minute: u16,
    /// How long, in minutes.
    pub lasts: u16,
    /// The communities it is for ([`place`]): only asked of who has several.
    #[serde(default)]
    pub places: Vec<Person>,
}

impl Event {
    /// One to start from: tonight at 21:00, for two hours.
    pub fn new() -> Self {
        Event { minute: 21 * 60, lasts: 120, ..Default::default() }
    }

    pub fn valid(&self) -> Result<(), super::Wrong> {
        text_ok(&self.title, TITLE_MOST).then_some(()).ok_or_else(|| tr("Name the event"))?;
        text_ok(&self.text, TEXT_MOST).then_some(()).ok_or_else(|| tr("Write a few words about the event"))?;
        if !orbiters_core::vrchat_log::is_vrchat_id(&self.world.id, "wrld_") {
            return Err(tr("Choose the event’s world"));
        }
        if self.minute >= 1440 || self.day.is_some_and(|d| d > 6) || !LASTS.contains(&self.lasts) {
            return Err(tr("Choose a time"));
        }
        Ok(())
    }

    /// When it starts and ends (Unix seconds) if it is drafted at `now`.
    pub fn when(&self, now: i64, offset: Offset<'_>) -> (i64, i64) {
        let start = Start::At { minute: self.minute, days: self.day.into_iter().collect() };
        let at = start.due(now, now, offset).map_or(now + DAY_S, |(_, next)| next);
        (at, at + i64::from(self.lasts) * 60)
    }
}

/// A community as [`Event::places`] keeps it: where it is (`discord`, `vrchat`) and its number on Orbiters.
pub fn place(provider: &str, id: &str) -> String {
    format!("{provider}/{id}") // i18n: not shown (a key)
}

fn text_ok(text: &str, most: usize) -> bool {
    !text.trim().is_empty() && text.chars().count() <= most
}

pub(super) fn idea_ok(board: &Person, title: &str, text: &str) -> Result<(), super::Wrong> {
    if board.id.is_empty() {
        return Err(tr("Choose a board"));
    }
    if !text_ok(title, TITLE_MOST) || text.chars().count() > TEXT_MOST {
        return Err(tr("Write the idea"));
    }
    Ok(())
}

pub(super) fn update_ok(commission: &Person, text: &str) -> Result<(), super::Wrong> {
    if commission.id.is_empty() {
        return Err(tr("Choose a commission"));
    }
    if !text_ok(text, TEXT_MOST) {
        return Err(tr("Write the update"));
    }
    Ok(())
}

#[cfg(test)]
#[path = "asked_tests.rs"]
mod tests;
