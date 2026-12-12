//! The website's Create event form (`/community?tab=events`, `frontend/src/components/elements/events/EventEditor.jsx`), as data:
//! its defaults (`eventFormDefaults.js` `newEventData`), what a change does to the rest (`EventEditor.jsx` `set`, the
//! announcement switch, Auto Invites, the steps), its checks (`eventFormValidation.js` `validateEventForm`, which mirror the
//! server's `eventPolicy.js`) and the request it sends (`useEventSave.js` `eventBody`). The form is kept as the website keeps
//! it, one JSON object, so that the same input sends the same request (`tests/event_form_web.rs` compares both on the
//! website's own output, `tests/fixtures/event_form_web.json`).
//!
//! What the app's form does not offer (an availability poll, world and movie votes, covers, staff, prizes, the gallery) is
//! never set here: the event is then exactly the website's with those left as they start.

use serde::Deserialize;
use serde_json::{json, Map, Value};
use time::{Duration, OffsetDateTime, UtcOffset};

/// A community the member can create events for (`GET /community-events/communities`): a Discord server or a VRChat group.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Community {
    pub id: String,
    /// `discord` or `vrchat`.
    pub provider: String,
    /// The Discord server's id, or the VRChat group's (`grp_…`).
    pub target_id: String,
    pub name: String,
    pub icon_url: Option<String>,
    /// A VRChat group's roles, for "Limit to group roles".
    pub roles: Vec<GroupRole>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct GroupRole {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Communities {
    pub items: Vec<Community>,
}

impl Communities {
    pub fn of(&self, provider: &str) -> impl Iterator<Item = &Community> {
        let provider = provider.to_string();
        self.items.iter().filter(move |c| c.provider == provider)
    }

    /// Whether the member may create an event at all: the website's Create event is on only with a Discord server and a
    /// VRChat group to send it to (`EventsTab.jsx`).
    pub fn can_create(&self) -> bool {
        self.of("discord").next().is_some() && self.of("vrchat").next().is_some()
    }

    /// The VRChat community of the group `group` (`grp_…`), when the member may create events for it.
    pub fn for_group(&self, group: &str) -> Option<&Community> {
        if !self.can_create() {
            return None;
        }
        self.of("vrchat").find(|c| c.target_id.eq_ignore_ascii_case(group))
    }
}

/// A Discord server's channels and roles (`GET /community-events/communities/:id/channels`).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Channels {
    pub items: Vec<Channel>,
    pub roles: Vec<DiscordRole>,
    /// The community's bot as Discord shows it (its name in that server, its picture): who posts the messages.
    pub bot: Option<Bot>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Bot {
    pub name: String,
    pub avatar_url: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Channel {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct DiscordRole {
    pub id: String,
    pub name: String,
    pub color: Option<String>,
}

/// A world VRChat found (`POST /community-events/worlds/search`).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct World {
    pub id: String,
    pub name: String,
    pub author_name: String,
    pub image_url: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Worlds {
    pub items: Vec<World>,
    pub has_more: bool,
}

/// The event as the server answers it once saved (`eventPolicy.js` `serialize`).
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Saved {
    pub id: String,
    pub status: String,
    pub revision: i64,
}

/// The lengths offered in one tap, in minutes (`DURATION_CHOICES`).
pub const DURATIONS: [i64; 4] = [60, 120, 180, 240];
pub const DEFAULT_DURATION: i64 = 120;
pub const TITLE_MAX: usize = 64;
pub const SHORT_MAX: usize = 1200;
pub const LONG_MAX: usize = 20000;
pub const ANNOUNCEMENT_MAX: usize = 4000;
/// Steps after the first, at most (`EventStepsEditor.jsx`).
pub const MORE_STEPS_MAX: usize = 4;
pub const REGIONS: [&str; 4] = ["eu", "us", "use", "jp"];
pub const ACCESS: [&str; 3] = ["members", "plus", "public"];
pub const TIMINGS: [&str; 3] = ["scheduled", "publish", "manual"];
pub const CATEGORIES: [&str; 13] = ["arts", "avatars", "dance", "education", "exploration", "film_media", "gaming", "hangout", "music", "other", "performance", "roleplaying", "wellness"];

/// A time zone's offset at any instant: the computer's ([`SystemZone`], summer and winter time as they apply on each
/// date) or a fixed one (a [`UtcOffset`], for tests and the website's fixtures).
pub trait Zone {
    fn offset_at(&self, utc: OffsetDateTime) -> UtcOffset;
}

impl Zone for UtcOffset {
    fn offset_at(&self, _: OffsetDateTime) -> UtcOffset {
        *self
    }
}

/// This computer's time zone, with its rules for every date (not today's offset carried to another season).
pub struct SystemZone;

impl Zone for SystemZone {
    /// Windows answers for any instant (its rules for that year); elsewhere `time` refuses in a process with several
    /// threads, and chrono reads the zone's rules instead.
    #[cfg(windows)]
    fn offset_at(&self, utc: OffsetDateTime) -> UtcOffset {
        UtcOffset::local_offset_at(utc).unwrap_or(UtcOffset::UTC)
    }

    #[cfg(not(windows))]
    fn offset_at(&self, utc: OffsetDateTime) -> UtcOffset {
        use chrono::{Offset, TimeZone};
        let Some(at) = chrono::DateTime::from_timestamp(utc.unix_timestamp(), 0) else { return UtcOffset::UTC };
        let seconds = chrono::Local.offset_from_utc_datetime(&at.naive_utc()).fix().local_minus_utc();
        UtcOffset::from_whole_seconds(seconds).unwrap_or(UtcOffset::UTC)
    }
}

/// `t` as the zone shows it: with the offset of its own date.
pub fn local(zone: &dyn Zone, t: OffsetDateTime) -> OffsetDateTime {
    t.to_offset(zone.offset_at(t))
}

/// A date and time picked on a clock of `zone`, as an instant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Picked {
    pub at: OffsetDateTime,
    /// The time picked does not exist that day (the clocks went forward over it): `at` is the first minute after.
    pub moved: bool,
}

/// The instant of `date` at `time` on `zone`'s clocks, with that date's offset. A time the clocks skip moves forward to
/// the first time that exists; a time they show twice (going back) is the first of the two.
pub fn resolve(zone: &dyn Zone, date: time::Date, time: time::Time) -> Picked {
    let wall = time::PrimitiveDateTime::new(date, time);
    let guess = wall.assume_utc();
    let mut offsets = vec![zone.offset_at(guess - Duration::days(1)), zone.offset_at(guess), zone.offset_at(guess + Duration::days(1))];
    offsets.sort_by_key(|o| o.whole_seconds());
    offsets.dedup();
    let valid = offsets.iter().map(|o| wall.assume_offset(*o)).filter(|t| zone.offset_at(*t) == t.offset()).min();
    if let Some(at) = valid {
        return Picked { at, moved: false };
    }
    // Skipped: the instant the clocks jumped, found between the two readings of that wall time.
    let (before, after) = (zone.offset_at(guess - Duration::days(1)), zone.offset_at(guess + Duration::days(1)));
    let (mut lo, mut hi) = (wall.assume_offset(after).unix_timestamp(), wall.assume_offset(before).unix_timestamp());
    if lo > hi {
        std::mem::swap(&mut lo, &mut hi);
    }
    let after_at = |s: i64| OffsetDateTime::from_unix_timestamp(s).map(|t| zone.offset_at(t) == after).unwrap_or(true);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if after_at(mid) {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    let at = OffsetDateTime::from_unix_timestamp(lo).unwrap_or(guess).to_offset(after);
    Picked { at, moved: true }
}

/// The next 20:00 at least two hours away, in the organiser's time (`nextStartSlot`), each day with its own offset.
pub fn next_start_slot(now: OffsetDateTime, zone: &dyn Zone) -> OffsetDateTime {
    let eight = time::Time::from_hms(20, 0, 0).unwrap();
    let today = local(zone, now).date();
    let slot = resolve(zone, today, eight).at;
    if slot - now < Duration::hours(2) {
        return resolve(zone, today.next_day().unwrap_or(today), eight).at;
    }
    slot
}

/// The closest VRChat region from the organiser's UTC offset in minutes (`regionForOffset`).
pub fn region_for_offset(minutes: i32) -> &'static str {
    if minutes < -6 * 60 {
        "us"
    } else if minutes < -60 {
        "use"
    } else if minutes <= 5 * 60 {
        "eu"
    } else {
        "jp"
    }
}

/// An instant as JavaScript's `toISOString` writes it: UTC, milliseconds, `Z`.
pub fn iso(t: OffsetDateTime) -> String {
    let u = t.to_offset(UtcOffset::UTC);
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z", u.year(), u.month() as u8, u.day(), u.hour(), u.minute(), u.second(), u.millisecond())
}

pub fn parse(iso: &str) -> Option<OffsetDateTime> {
    OffsetDateTime::parse(iso, &time::format_description::well_known::Rfc3339).ok()
}

fn millis(iso: &str) -> Option<i128> {
    parse(iso).map(|t| t.unix_timestamp_nanos() / 1_000_000)
}

/// Minutes from `start` to `end` (0 when either is not a time), as `minutesBetween`.
pub fn minutes_between(start: &str, end: &str) -> i64 {
    match (millis(start), millis(end)) {
        (Some(a), Some(b)) => ((b - a) as f64 / 60000.0).round() as i64,
        _ => 0,
    }
}

pub fn add_minutes(iso_time: &str, minutes: i64) -> String {
    parse(iso_time).map(|t| iso(t + Duration::minutes(minutes))).unwrap_or_default()
}

/// Text's length as the server and the website count it (JavaScript's `length`: UTF-16 units), after the server's trim.
pub fn text_len(s: &str) -> usize {
    s.trim().encode_utf16().count()
}

/// `s` cut to at most `max` UTF-16 units (the server's count), never inside a character or an emoji (a whole grapheme
/// goes or stays).
pub fn clip(s: &str, max: usize) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    if s.encode_utf16().count() <= max {
        return s.to_string();
    }
    let mut out = String::new();
    let mut used = 0;
    for g in s.graphemes(true) {
        let n = g.encode_utf16().count();
        if used + n > max {
            break;
        }
        used += n;
        out.push_str(g);
    }
    out
}

/// A field of the form, in the order the website lists its problems (`orderedErrorKeys`).
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Field {
    Title,
    Description,
    Start,
    End,
    DiscordCommunity,
    VrchatCommunity,
    World,
    /// A later step's name, world or start, by the step's id.
    StepTitle(String),
    StepWorld(String),
    StepStart(String),
    AnnouncementChannel,
    AnnouncementMessage,
    AnnouncementImage,
    /// A role to mention that the Discord server no longer has (as last read): the app's own check, before publishing.
    AnnouncementMentions,
    OpenMinutesBefore,
}

impl Field {
    /// The website's key for it (`data-field`), as its fixtures name them.
    pub fn key(&self) -> String {
        match self {
            Field::Title => "title".into(),
            Field::Description => "description".into(),
            Field::Start => "start".into(),
            Field::End => "end".into(),
            Field::DiscordCommunity => "discordCommunityId".into(),
            Field::VrchatCommunity => "vrchatCommunityId".into(),
            Field::World => "world".into(),
            Field::StepTitle(id) => format!("step:{id}:title"),
            Field::StepWorld(id) => format!("step:{id}:world"),
            Field::StepStart(id) => format!("step:{id}:start"),
            Field::AnnouncementChannel => "announcementChannel".into(),
            Field::AnnouncementMessage => "announcementMessage".into(),
            Field::AnnouncementImage => "announcementImage".into(),
            Field::AnnouncementMentions => "mentionRoleIds".into(),
            Field::OpenMinutesBefore => "openMinutesBefore".into(),
        }
    }

    /// The section of "More options" it is in, when it is in one (`sectionOf`).
    pub fn section(&self) -> Option<Section> {
        match self {
            Field::AnnouncementChannel | Field::AnnouncementMessage | Field::AnnouncementImage | Field::AnnouncementMentions => Some(Section::Discord),
            Field::OpenMinutesBefore => Some(Section::Vrchat),
            _ => None,
        }
    }
}

/// A folding section of "More options".
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Section {
    Discord,
    Vrchat,
}

/// The website's words for each problem (`eventsEditor:validation.*`, English; the app translates them).
pub mod say {
    use orbiters_i18n::mark;
    pub const NAME_EVENT: &str = mark("Name your event");
    pub const ADD_DESCRIPTION: &str = mark("Add a short description");
    pub const CHOOSE_START: &str = mark("Choose when it starts");
    pub const START_FUTURE: &str = mark("Choose a time in the future");
    pub const CHOOSE_END: &str = mark("Choose when it ends");
    pub const END_AFTER: &str = mark("End after the start");
    pub const SEVEN_DAYS: &str = mark("Keep it within seven days");
    pub const CHOOSE_DISCORD: &str = mark("Choose a Discord server");
    pub const CHOOSE_VRCHAT: &str = mark("Choose a VRChat group");
    pub const WORLD_ID: &str = mark("Paste a world ID (wrld_…) or a VRChat world link");
    pub const CHOOSE_WORLD: &str = mark("Choose a world or let people vote");
    pub const NAME_STEP: &str = mark("Name this step");
    pub const STEP_WORLD: &str = mark("Choose a world for this step");
    pub const STEP_START: &str = mark("Start after the previous step and before the end");
    pub const CHOOSE_CHANNEL: &str = mark("Choose a channel");
    pub const WRITE_ANNOUNCEMENT: &str = mark("Write the announcement");
    pub const ANNOUNCEMENT_IMAGE: &str = mark("Add an image or choose another option");
    pub const MINUTES_RANGE: &str = mark("Use 0 to 1,440 minutes");
    /// The app's own (not the website's): a role chosen that the server no longer has, after its roles were read again.
    pub const MENTION_ROLES: &str = mark("Remove the roles this server no longer has");
}

/// Sorts problems in the order the website lists them (`orderedErrorKeys`), a step's by the step's place.
pub fn order_problems(form: &Form, out: &mut [(Field, &'static str)]) {
    let steps = form.steps();
    let step_at = |id: &str| steps.iter().position(|s| s.get("id").and_then(Value::as_str) == Some(id)).unwrap_or(0);
    let order = |f: &Field| -> (usize, usize) {
        match f {
            Field::Title => (0, 0),
            Field::Description => (1, 0),
            Field::Start => (2, 0),
            Field::End => (3, 0),
            Field::DiscordCommunity => (5, 0),
            Field::VrchatCommunity => (6, 0),
            Field::World => (7, 0),
            Field::StepTitle(id) => (8, step_at(id) * 3),
            Field::StepWorld(id) => (8, step_at(id) * 3 + 1),
            Field::StepStart(id) => (8, step_at(id) * 3 + 2),
            Field::AnnouncementChannel => (9, 0),
            Field::AnnouncementMessage => (10, 0),
            Field::AnnouncementImage => (11, 0),
            Field::AnnouncementMentions => (12, 0),
            Field::OpenMinutesBefore => (15, 0),
        }
    };
    out.sort_by_key(|(f, _)| order(f));
}

/// `wrld_` and a UUID, as the website and the server check a world id.
pub fn is_world_id(s: &str) -> bool {
    let Some(rest) = s.get(..5).filter(|p| p.eq_ignore_ascii_case("wrld_")).and(s.get(5..)) else { return false };
    rest.len() == 36 && rest.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

/// What the "World ID or link" field keeps of what was typed or pasted: a vrchat.com world link becomes its id
/// (`EventWorldPicker.jsx`).
pub fn world_from_typed(typed: &str) -> String {
    let t = typed.trim();
    let lower = t.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("https://vrchat.com/home/world/") {
        let original = &t[t.len() - rest.len()..];
        if let (Some(id), Some(after)) = (original.get(..41), rest.get(41..)) {
            if is_world_id(id) && (after.is_empty() || after == "/" || after.starts_with('?') || after.starts_with("/?")) {
                return id.to_string();
            }
        }
    }
    t.to_string()
}

fn is_channel(s: &str) -> bool {
    (17..=20).contains(&s.len()) && s.chars().all(|c| c.is_ascii_digit())
}

/// The form, as the website holds it: `data` (the event's fields) and the start and end being picked.
#[derive(Clone, Debug, PartialEq)]
pub struct Form {
    pub data: Map<String, Value>,
    pub start: String,
    pub end: String,
    /// The announcement as it was when switched off, for this Discord server: switched on again, it comes back.
    announcement_kept: Option<(String, Value)>,
}

impl Form {
    /// A new event (`newEventData`): `now` and the organiser's time `zone`; `group` (a VRChat group's id) chosen as the
    /// VRChat group when the member may create events for it, else the first, as on the website.
    pub fn new(communities: &Communities, now: OffsetDateTime, zone: &dyn Zone, group: Option<&str>) -> Self {
        let offset = zone.offset_at(now);
        let start = iso(next_start_slot(now, zone));
        let end = add_minutes(&start, DEFAULT_DURATION);
        let discord = communities.of("discord").next().map(|c| c.id.clone()).unwrap_or_default();
        let vrchat = group
            .and_then(|g| communities.for_group(g))
            .or_else(|| communities.of("vrchat").next())
            .map(|c| c.id.clone())
            .unwrap_or_default();
        let data = json!({
            "title": "", "description": "", "startsAt": start, "endsAt": end,
            "discordCommunityId": discord, "vrchatCommunityId": vrchat,
            "worldId": "", "region": region_for_offset(offset.whole_minutes() as i32), "category": "hangout", "instanceTiming": "scheduled", "openMinutesBefore": 15,
            "groupAccessType": "members", "roleIds": [], "notify": false, "autoInvites": true, "inviteSettings": { "inviteMode": "start", "threshold": 5 },
        });
        let Value::Object(data) = data else { unreachable!() };
        Self { data, start: start.clone(), end: end.clone(), announcement_kept: None }
    }

    /// A form holding `data`, from `start` to `end` (as the website's form holds them apart from `data`).
    pub fn from_parts(data: Map<String, Value>, start: &str, end: &str) -> Self {
        Self { data, start: start.to_string(), end: end.to_string(), announcement_kept: None }
    }

    pub fn str(&self, key: &str) -> &str {
        self.data.get(key).and_then(Value::as_str).unwrap_or("")
    }

    pub fn flag(&self, key: &str) -> bool {
        self.data.get(key).and_then(Value::as_bool).unwrap_or(false)
    }

    /// A change of one field and what it does to the others (`EventEditor.jsx` `set`, for an event not created yet).
    pub fn set(&mut self, key: &str, value: Value) {
        let changed = self.data.get(key) != Some(&value);
        let before = self.data.clone();
        self.data.insert(key.to_string(), value.clone());
        if key == "discordCommunityId" && changed {
            self.data.insert("discordAnnouncement".into(), Value::Null);
            if before.get("inviteSettings").and_then(|s| s.get("channelId")).is_some_and(|c| c.as_str().is_some_and(|c| !c.is_empty())) {
                let mut settings = before.get("inviteSettings").cloned().unwrap_or_else(|| json!({}));
                settings["channelId"] = Value::Null;
                self.data.insert("inviteSettings".into(), settings);
            }
        }
        if key == "vrchatCommunityId" && changed {
            self.data.insert("bannerFileId".into(), Value::Null);
            self.data.insert("vrchatBannerFileId".into(), Value::Null);
        }
        if key == "adultOnly" {
            self.data.insert("groupAccessType".into(), json!("members"));
            self.data.insert("roleIds".into(), json!([]));
        }
        if key == "vrchatCommunityId" || (key == "groupAccessType" && value != json!("members")) {
            self.data.insert("roleIds".into(), json!([]));
        }
    }

    /// The start moved: the length stays, as in a calendar (`moveStart`).
    pub fn move_start(&mut self, next: &str) {
        let length = minutes_between(&self.start, &self.end);
        if parse(next).is_some() && length > 0 {
            self.end = add_minutes(next, length);
        }
        self.start = next.to_string();
    }

    /// One of the lengths offered in one tap.
    pub fn choose_length(&mut self, minutes: i64) {
        self.end = add_minutes(&self.start, minutes);
    }

    pub fn length(&self) -> i64 {
        minutes_between(&self.start, &self.end)
    }

    // --- Auto Invites (`EventAutoInvites.jsx`)

    pub fn invites_on(&self) -> bool {
        self.data.get("autoInvites") != Some(&Value::Bool(false))
    }

    pub fn invite_settings(&self) -> Value {
        self.data.get("inviteSettings").cloned().filter(Value::is_object).unwrap_or_else(|| json!({ "inviteMode": "start", "threshold": 5 }))
    }

    pub fn set_invites(&mut self, on: bool) {
        let settings = self.invite_settings();
        self.set("autoInvites", Value::Bool(on));
        if on && !self.data.get("inviteSettings").is_some_and(Value::is_object) {
            self.set("inviteSettings", settings);
        }
    }

    pub fn set_invite(&mut self, key: &str, value: Value) {
        let mut settings = self.invite_settings();
        settings[key] = value;
        self.set("inviteSettings", settings);
    }

    // --- The Discord announcement (`EventEditor.jsx` `toggleAnnouncement`, `EventDiscordComposer.jsx`)

    pub fn announcement(&self) -> Option<&Map<String, Value>> {
        self.data.get("discordAnnouncement").and_then(Value::as_object)
    }

    pub fn toggle_announcement(&mut self, on: bool) {
        let discord = self.str("discordCommunityId").to_string();
        let kept = self.announcement_kept.as_ref().filter(|(c, _)| *c == discord).map(|(_, v)| v.clone()).filter(|v| !v.is_null());
        if !on {
            self.announcement_kept = Some((discord, self.data.get("discordAnnouncement").cloned().unwrap_or(Value::Null)));
        }
        let value = if on { kept.unwrap_or_else(|| json!({ "channelId": "", "message": "", "inviteMode": "off", "threshold": 5 })) } else { Value::Null };
        self.set("discordAnnouncement", value);
    }

    pub fn set_announcement(&mut self, key: &str, value: Value) {
        let Some(mut a) = self.announcement().cloned() else { return };
        a.insert(key.into(), value);
        self.set("discordAnnouncement", Value::Object(a));
    }

    // --- Steps (`EventStepsEditor.jsx`, `EventStepEditor.jsx`)

    pub fn steps(&self) -> Vec<Map<String, Value>> {
        self.data.get("steps").and_then(Value::as_array).map(|s| s.iter().filter_map(|v| v.as_object().cloned()).collect()).unwrap_or_default()
    }

    /// Adds a step (at most [`MORE_STEPS_MAX`]); its id.
    pub fn add_step(&mut self, id: String) -> Option<String> {
        let mut steps = self.data.get("steps").and_then(Value::as_array).cloned().unwrap_or_default();
        if steps.len() >= MORE_STEPS_MAX {
            return None;
        }
        let world = self.str("worldId");
        steps.push(json!({ "id": id, "title": "", "startsAt": null, "worldId": if world.is_empty() { Value::Null } else { json!(world) }, "inviteMode": "start", "threshold": 5 }));
        self.set("steps", Value::Array(steps));
        Some(id)
    }

    pub fn remove_step(&mut self, id: &str) {
        let steps: Vec<Value> = self.steps().into_iter().filter(|s| s.get("id").and_then(Value::as_str) != Some(id)).map(Value::Object).collect();
        self.set("steps", Value::Array(steps));
    }

    pub fn set_step(&mut self, id: &str, key: &str, value: Value) {
        let steps: Vec<Value> = self
            .steps()
            .into_iter()
            .map(|mut s| {
                if s.get("id").and_then(Value::as_str) == Some(id) {
                    s.insert(key.into(), value.clone());
                }
                Value::Object(s)
            })
            .collect();
        self.set("steps", Value::Array(steps));
    }

    /// Step 1's name: typed empty, it goes (`set('firstStepTitle', v || undefined)`).
    pub fn set_first_step_title(&mut self, title: &str) {
        if title.is_empty() {
            self.data.remove("firstStepTitle");
        } else {
            self.set("firstStepTitle", json!(title));
        }
    }

    /// Minutes before the start typed: whole minutes only (20.5 is said as a problem, never sent as 21); out of range it
    /// stays, to be said, as on the website.
    pub fn set_minutes(&mut self, typed: &str) {
        let value = typed.trim().parse::<f64>().ok().filter(|v| v.is_finite() && v.fract() == 0.0 && v.abs() < 1e12).map(|v| json!(v as i64)).unwrap_or(Value::Null);
        self.set("openMinutesBefore", value);
    }

    /// What is wrong, in the order the website shows it (`validateEventForm` for a new event without a poll).
    pub fn problems(&self, now: OffsetDateTime) -> Vec<(Field, &'static str)> {
        let mut out: Vec<(Field, &'static str)> = Vec::new();
        let mut put = |field: Field, message: &'static str| {
            if !out.iter().any(|(f, _)| *f == field) {
                out.push((field, message));
            }
        };
        if self.str("title").trim().is_empty() {
            put(Field::Title, say::NAME_EVENT);
        }
        if self.str("description").trim().is_empty() {
            put(Field::Description, say::ADD_DESCRIPTION);
        }
        let now_ms = now.unix_timestamp_nanos() / 1_000_000;
        let (from, to) = (millis(&self.start), millis(&self.end));
        match from {
            None => put(Field::Start, say::CHOOSE_START),
            Some(f) if f <= now_ms + 60000 => put(Field::Start, say::START_FUTURE),
            _ => {}
        }
        match (from, to) {
            (_, None) => put(Field::End, say::CHOOSE_END),
            (Some(f), Some(t)) if t <= f => put(Field::End, say::END_AFTER),
            (Some(f), Some(t)) if t - f > 7 * 86_400_000 => put(Field::End, say::SEVEN_DAYS),
            _ => {}
        }
        if self.str("discordCommunityId").is_empty() {
            put(Field::DiscordCommunity, say::CHOOSE_DISCORD);
        }
        if self.str("vrchatCommunityId").is_empty() {
            put(Field::VrchatCommunity, say::CHOOSE_VRCHAT);
        }
        let world = |id: &str, missing: &'static str| -> Option<&'static str> {
            if !id.is_empty() && !is_world_id(id) {
                Some(say::WORLD_ID)
            } else if id.is_empty() {
                Some(missing)
            } else {
                None
            }
        };
        if let Some(m) = world(self.str("worldId"), say::CHOOSE_WORLD) {
            put(Field::World, m);
        }
        let mut previous = from;
        for step in self.steps() {
            let id = step.get("id").and_then(Value::as_str).unwrap_or("").to_string();
            if step.get("title").and_then(Value::as_str).unwrap_or("").trim().is_empty() {
                put(Field::StepTitle(id.clone()), say::NAME_STEP);
            }
            if let Some(m) = world(step.get("worldId").and_then(Value::as_str).unwrap_or(""), say::STEP_WORLD) {
                put(Field::StepWorld(id.clone()), m);
            }
            let Some(at) = step.get("startsAt").and_then(Value::as_str).filter(|s| !s.is_empty()) else { continue };
            let at = millis(at);
            match (previous, at, to) {
                (Some(p), Some(a), Some(t)) if a > p && a < t => previous = Some(a),
                _ => put(Field::StepStart(id), say::STEP_START),
            }
        }
        if let Some(a) = self.announcement() {
            if !is_channel(a.get("channelId").and_then(Value::as_str).unwrap_or("")) {
                put(Field::AnnouncementChannel, say::CHOOSE_CHANNEL);
            }
            if a.get("message").and_then(Value::as_str).unwrap_or("").trim().is_empty() {
                put(Field::AnnouncementMessage, say::WRITE_ANNOUNCEMENT);
            }
            if a.get("banner").and_then(Value::as_str) == Some("custom") && !a.get("bannerFileId").is_some_and(|v| !v.is_null()) {
                put(Field::AnnouncementImage, say::ANNOUNCEMENT_IMAGE);
            }
        }
        if self.str("instanceTiming") == "scheduled" && !self.data.get("openMinutesBefore").and_then(Value::as_i64).is_some_and(|m| (0..=1440).contains(&m)) {
            put(Field::OpenMinutesBefore, say::MINUTES_RANGE);
        }
        order_problems(self, &mut out);
        out
    }

    /// The event's fields as the website sends them (`eventBody`, a new event without a poll).
    pub fn event_body(&self) -> Value {
        let mut rest = self.data.clone();
        let first = rest.remove("firstStepTitle");
        if let Some(Value::Object(a)) = rest.get_mut("discordAnnouncement") {
            if a.get("banner").and_then(Value::as_str) != Some("custom") {
                a.remove("bannerFileId");
            }
        }
        let minutes = self.data.get("openMinutesBefore").and_then(Value::as_i64).filter(|m| (0..=1440).contains(m)).unwrap_or(15);
        let world = self.str("worldId");
        rest.insert("worldId".into(), if world.is_empty() { Value::Null } else { json!(world) });
        rest.insert("openMinutesBefore".into(), json!(minutes));
        // Step 1's own name only while there are other steps: alone, the event's instance is named after the event
        // (its field is not shown then, so nothing hidden is sent).
        let stepped = self.data.get("steps").and_then(Value::as_array).is_some_and(|s| !s.is_empty());
        if let Some(Value::String(f)) = first.filter(|_| stepped) {
            if !f.trim().is_empty() {
                rest.insert("firstStepTitle".into(), json!(f));
            }
        }
        rest.insert("startsAt".into(), json!(parse(&self.start).map(iso).unwrap_or_default()));
        rest.insert("endsAt".into(), json!(parse(&self.end).map(iso).unwrap_or_default()));
        Value::Object(rest)
    }

    /// The whole request of Save draft (`useEventSave.js`, a new event): the fields, the submission's id (one per form, so a
    /// retry never makes two events) and no step removals.
    pub fn request(&self, request_id: &str) -> Value {
        json!({ "data": self.event_body(), "requestId": request_id, "confirmedStepRemovals": {} })
    }

    /// What publishing posts, in the website's words (`publishConfirm`), English with `{discord}` and `{vrchat}` to fill.
    pub fn publish_words(&self) -> &'static str {
        let announcement = self.announcement().is_some();
        let invites = self.invites_on() && self.invite_settings().get("channelId").and_then(Value::as_str).is_some_and(|c| !c.is_empty());
        match (announcement, invites) {
            (true, true) => orbiters_i18n::mark("This creates the Discord event in {discord} and the calendar entry and group post in {vrchat}, and posts your announcement and the invite messages."),
            (true, false) => orbiters_i18n::mark("This creates the Discord event in {discord} and the calendar entry and group post in {vrchat}, and posts your announcement."),
            (false, true) => orbiters_i18n::mark("This creates the Discord event in {discord} and the calendar entry and group post in {vrchat}, and posts the invite messages."),
            (false, false) => orbiters_i18n::mark("This creates the Discord event in {discord} and the calendar entry and group post in {vrchat}."),
        }
    }
}

/// An id of Orbiters' (a community, an event): a UUID.
fn uuid_piece(s: &str) -> anyhow::Result<&str> {
    anyhow::ensure!(s.len() == 36 && s.chars().all(|c| c.is_ascii_hexdigit() || c == '-'), "{}", orbiters_i18n::tr("not an Orbiters id"));
    Ok(s)
}

/// The website's form's requests, as the member (`routes/community/communityEventsRouter.js`, "organiser").
// Each request names the app's language (`Accept-Language`): the server then says its refusals in it, as to the website.
impl crate::account::Api {
    /// The communities the member can create events for.
    pub fn event_communities(&self, token: &str) -> anyhow::Result<Communities> {
        crate::community::answer(self.agent().get(&self.url("community-events/communities")).header("Authorization", &format!("Bearer {token}")).header("Accept-Language", orbiters_i18n::language().tag()).call()?)
    }

    /// A Discord server's channels and roles; `fresh` asks Discord again (the website's refresh button).
    pub fn event_channels(&self, token: &str, community: &str, fresh: bool) -> anyhow::Result<Channels> {
        let community = uuid_piece(community)?;
        let auth = format!("Bearer {token}"); // i18n: not shown
        if fresh {
            let url = self.url(&format!("community-events/communities/{community}/channels/refresh"));
            crate::community::answer(self.agent().post(&url).header("Authorization", &auth).header("Accept-Language", orbiters_i18n::language().tag()).send_empty()?)
        } else {
            let url = self.url(&format!("community-events/communities/{community}/channels"));
            crate::community::answer(self.agent().get(&url).header("Authorization", &auth).header("Accept-Language", orbiters_i18n::language().tag()).call()?)
        }
    }

    /// VRChat worlds found by `query`, 12 a page, through the VRChat group's account.
    pub fn event_worlds(&self, token: &str, community: &str, query: &str, page: u32) -> anyhow::Result<Worlds> {
        let body = json!({ "communityId": uuid_piece(community)?, "query": query, "page": page });
        crate::community::answer(self.agent().post(&self.url("community-events/worlds/search")).header("Authorization", &format!("Bearer {token}")).header("Accept-Language", orbiters_i18n::language().tag()).send_json(&body)?)
    }

    /// Saves a new event as a draft ([`Form::request`]).
    pub fn create_event(&self, token: &str, request: &Value) -> anyhow::Result<Saved> {
        crate::community::answer(self.agent().post(&self.url("community-events")).header("Authorization", &format!("Bearer {token}")).header("Accept-Language", orbiters_i18n::language().tag()).send_json(request)?)
    }

    /// Where the member's own event stands (its status and revision): read back when an answer was lost, before anything
    /// is sent again.
    pub fn event_status(&self, token: &str, id: &str) -> anyhow::Result<Saved> {
        let url = self.url(&format!("community-events/{}/status", uuid_piece(id)?));
        crate::community::answer(self.agent().get(&url).header("Authorization", &format!("Bearer {token}")).header("Accept-Language", orbiters_i18n::language().tag()).call()?)
    }

    /// Publishes a saved draft: Discord, the VRChat calendar and the group get it.
    pub fn publish_event(&self, token: &str, id: &str, revision: i64) -> anyhow::Result<Saved> {
        let url = self.url(&format!("community-events/{}/publish", uuid_piece(id)?));
        crate::community::answer(self.agent().post(&url).header("Authorization", &format!("Bearer {token}")).header("Accept-Language", orbiters_i18n::language().tag()).send_json(json!({ "revision": revision }))?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn communities() -> Communities {
        serde_json::from_value(json!({ "items": [
            { "id": "d1", "provider": "discord", "targetId": "1375169992919879710", "name": "Hideout" },
            { "id": "v1", "provider": "vrchat", "targetId": "grp_aaaaaaaa-0000-4000-8000-000000000001", "name": "First", "roles": [{ "id": "grol_1", "name": "Staff" }] },
            { "id": "v2", "provider": "vrchat", "targetId": "grp_bbbbbbbb-0000-4000-8000-000000000002", "name": "Second" },
        ] }))
        .unwrap()
    }

    fn at(s: &str) -> OffsetDateTime {
        parse(s).unwrap()
    }

    #[test]
    fn the_group_of_the_page_is_chosen_and_others_fall_back_to_the_first_as_on_the_website() {
        let c = communities();
        let now = at("2026-12-12T10:00:00Z");
        assert_eq!(Form::new(&c, now, &UtcOffset::UTC, Some("grp_bbbbbbbb-0000-4000-8000-000000000002")).str("vrchatCommunityId"), "v2");
        assert_eq!(Form::new(&c, now, &UtcOffset::UTC, Some("grp_unknown")).str("vrchatCommunityId"), "v1");
        assert_eq!(Form::new(&c, now, &UtcOffset::UTC, None).str("vrchatCommunityId"), "v1");
        // Without a Discord server the website's button is off: no group is offered either.
        let only_vrchat = Communities { items: c.items.iter().filter(|x| x.provider == "vrchat").cloned().collect() };
        assert!(!only_vrchat.can_create());
        assert!(only_vrchat.for_group("grp_aaaaaaaa-0000-4000-8000-000000000001").is_none());
        assert!(c.for_group("GRP_AAAAAAAA-0000-4000-8000-000000000001").is_some());
    }

    #[test]
    fn the_start_is_the_next_evening_at_least_two_hours_away() {
        let paris = UtcOffset::from_hms(1, 0, 0).unwrap();
        assert_eq!(iso(next_start_slot(at("2026-12-12T10:00:00Z"), &paris)), "2026-12-12T19:00:00.000Z");
        assert_eq!(iso(next_start_slot(at("2026-12-12T17:30:00Z"), &paris)), "2026-12-13T19:00:00.000Z");
        assert_eq!(region_for_offset(60), "eu");
        assert_eq!(region_for_offset(-480), "us");
        assert_eq!(region_for_offset(-300), "use");
        assert_eq!(region_for_offset(540), "jp");
    }

    /// Paris's rules (the EU's): summer time from the last Sunday of March to the last Sunday of October, 01:00 UTC.
    struct Paris;
    impl Zone for Paris {
        fn offset_at(&self, utc: OffsetDateTime) -> UtcOffset {
            let y = utc.year();
            let last_sunday = |m: time::Month| {
                let last = time::Date::from_calendar_date(y, m, m.length(y)).unwrap();
                last - Duration::days(last.weekday().number_days_from_sunday() as i64)
            };
            let one = time::Time::from_hms(1, 0, 0).unwrap();
            let (on, off) = (last_sunday(time::Month::March).with_time(one).assume_utc(), last_sunday(time::Month::October).with_time(one).assume_utc());
            UtcOffset::from_hms(if utc >= on && utc < off { 2 } else { 1 }, 0, 0).unwrap()
        }
    }

    fn day(y: i32, m: u8, d: u8) -> time::Date {
        time::Date::from_calendar_date(y, time::Month::try_from(m).unwrap(), d).unwrap()
    }

    fn hm(h: u8, m: u8) -> time::Time {
        time::Time::from_hms(h, m, 0).unwrap()
    }

    #[test]
    fn a_time_picked_in_another_season_is_that_day_s_local_time() {
        // In December (winter, +1), 20:00 on 1 July is 18:00 UTC (summer, +2), not 19:00.
        let july = resolve(&Paris, day(2030, 7, 1), hm(20, 0));
        assert_eq!((iso(july.at), july.moved), ("2030-07-01T18:00:00.000Z".into(), false));
        assert_eq!(local(&Paris, july.at).hour(), 20, "shown at the hour picked");
        // In summer, 20:00 on 15 January is 19:00 UTC.
        let january = resolve(&Paris, day(2031, 1, 15), hm(20, 0));
        assert_eq!(iso(january.at), "2031-01-15T19:00:00.000Z");
        assert_eq!(local(&Paris, january.at).hour(), 20);
        // The default start, on the evening the clocks go forward: 20:00 that day is 18:00 UTC.
        assert_eq!(iso(next_start_slot(at("2030-03-30T19:30:00Z"), &Paris)), "2030-03-31T18:00:00.000Z");
        assert_eq!(iso(next_start_slot(at("2030-10-26T19:30:00Z"), &Paris)), "2030-10-27T19:00:00.000Z");
        let c = communities();
        let form = Form::new(&c, at("2030-03-30T19:30:00Z"), &Paris, None);
        assert_eq!(form.start, "2030-03-31T18:00:00.000Z");
        assert_eq!(form.end, "2030-03-31T20:00:00.000Z", "two hours later, whatever the offset");
    }

    #[test]
    fn a_skipped_time_moves_to_the_next_minute_that_exists_and_a_doubled_one_takes_the_first() {
        // 31 March 2030: 02:00 to 02:59 never happen in Paris.
        let skipped = resolve(&Paris, day(2030, 3, 31), hm(2, 30));
        assert!(skipped.moved);
        assert_eq!(iso(skipped.at), "2030-03-31T01:00:00.000Z");
        assert_eq!((local(&Paris, skipped.at).hour(), local(&Paris, skipped.at).minute()), (3, 0));
        // 27 October 2030: 02:00 to 02:59 happen twice; the first (still summer time) is taken.
        let twice = resolve(&Paris, day(2030, 10, 27), hm(2, 30));
        assert_eq!((iso(twice.at), twice.moved), ("2030-10-27T00:30:00.000Z".into(), false));
        let after = resolve(&Paris, day(2030, 10, 27), hm(3, 30));
        assert_eq!(iso(after.at), "2030-10-27T02:30:00.000Z");
        // A fixed zone has nothing to resolve.
        assert_eq!(iso(resolve(&UtcOffset::UTC, day(2030, 3, 31), hm(2, 30)).at), "2030-03-31T02:30:00.000Z");
    }

    #[test]
    fn a_span_across_a_change_keeps_its_length_when_the_start_moves() {
        // Saturday 20:00 (winter) to Sunday 20:00 (summer): 23 hours elapse.
        let start = resolve(&Paris, day(2030, 3, 30), hm(20, 0)).at;
        let end = resolve(&Paris, day(2030, 3, 31), hm(20, 0)).at;
        let mut form = Form::from_parts(Map::new(), &iso(start), &iso(end));
        assert_eq!(form.length(), 23 * 60);
        // Moved a day earlier, the same 23 hours: it now ends at 19:00 on Saturday, before the change.
        form.move_start(&iso(resolve(&Paris, day(2030, 3, 29), hm(20, 0)).at));
        assert_eq!(form.length(), 23 * 60);
        let ends = local(&Paris, parse(&form.end).unwrap());
        assert_eq!((ends.day(), ends.hour(), ends.offset().whole_hours()), (30, 19, 1));
        // And autumn's: Saturday 20:00 (summer) to Sunday 20:00 (winter) is 25 hours.
        let (s, e) = (resolve(&Paris, day(2030, 10, 26), hm(20, 0)).at, resolve(&Paris, day(2030, 10, 27), hm(20, 0)).at);
        assert_eq!((e - s).whole_hours(), 25);
    }

    #[test]
    fn opening_minutes_are_whole_and_step_one_s_name_goes_with_the_other_steps() {
        let c = communities();
        let mut form = Form::new(&c, at("2030-01-10T10:00:00Z"), &UtcOffset::UTC, None);
        form.set_minutes("20.5");
        assert_eq!(form.data["openMinutesBefore"], Value::Null);
        assert!(form.problems(at("2030-01-10T10:00:00Z")).iter().any(|(f, m)| *f == Field::OpenMinutesBefore && *m == say::MINUTES_RANGE));
        form.set_minutes(" 20 ");
        assert_eq!(form.data["openMinutesBefore"], json!(20));
        form.set_minutes("1e3");
        assert_eq!(form.data["openMinutesBefore"], json!(1000));
        // Step 1 named, a second step added, then removed: the name is not sent with no other step.
        let id = form.add_step("33333333-3333-4333-8333-333333333333".into()).unwrap();
        form.set_first_step_title("Warm-up");
        assert_eq!(form.event_body()["firstStepTitle"], json!("Warm-up"));
        form.remove_step(&id);
        assert!(form.event_body().get("firstStepTitle").is_none());
    }

    #[test]
    fn lengths_are_counted_as_the_server_counts_them() {
        let rocket = format!("{}\u{1F680}", "a".repeat(63));
        assert_eq!((rocket.chars().count(), text_len(&rocket)), (64, 65));
        assert_eq!(clip(&rocket, TITLE_MAX), "a".repeat(63), "the emoji goes whole, never half");
        let flag = format!("{}\u{1F1EB}\u{1F1F7}", "a".repeat(60));
        assert_eq!(clip(&flag, TITLE_MAX), flag, "64 units fit");
        assert_eq!(clip(&format!("{flag}b"), TITLE_MAX), flag);
        assert_eq!(clip(&format!("{}\u{1F1EB}\u{1F1F7}", "a".repeat(61)), TITLE_MAX), "a".repeat(61), "a flag is never split");
        assert_eq!(text_len("  abc  "), 3, "after the server's trim");
    }

    #[test]
    fn a_world_link_becomes_its_id() {
        let id = "wrld_4cf554b4-430c-4f8f-b53e-1f294eed230b";
        assert_eq!(world_from_typed(&format!("https://vrchat.com/home/world/{id}")), id);
        assert_eq!(world_from_typed(&format!("https://vrchat.com/home/world/{id}/info")), format!("https://vrchat.com/home/world/{id}/info"));
        assert_eq!(world_from_typed(&format!("  https://vrchat.com/home/world/{id}?x=1 ")), id);
        assert!(is_world_id(id));
        assert!(!is_world_id("wrld_123"));
    }
}
