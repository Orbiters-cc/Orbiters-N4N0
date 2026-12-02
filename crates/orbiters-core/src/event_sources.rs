//! Events from every source the Events tab lists (batch 1202): Orbiters' own, VRChat's calendar (the events of the account's
//! groups, those it follows, VRChat's featured ones) and VRC Search (search.vrcwwt.com, a public API that invites tools).
//! One model ([`Listed`]) whatever the source, each event once with every source it came from ([`merge`]: the same VRChat
//! calendar entry, else the same start, the same title and no other world), each source with its link.
//!
//! Which sources are used and why the others are not (their terms) is `batch-1202/EVENTS-SOURCES.md`; in short, a site is a
//! source only when its terms allow an app to read it, through its API, politely ([`VrcSearch`]). Everything here is other
//! people's text: shown, never followed.

use crate::avatar_search::{Answer, Https, Transport};
use crate::community::{Card, Host, World};
use crate::group_events::{self, CalendarEvent, Feed};
use crate::groups as g;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;

/// Where an event was found.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Kind {
    #[default]
    Orbiters,
    /// VRChat's calendar: a group the account is in.
    MyGroups,
    /// VRChat's calendar: an event the account follows.
    Following,
    /// VRChat's calendar: featured by VRChat.
    Featured,
    /// VRC Search (search.vrcwwt.com).
    VrcSearch,
}

impl Kind {
    pub const ALL: [Kind; 5] = [Kind::Orbiters, Kind::MyGroups, Kind::Following, Kind::Featured, Kind::VrcSearch];

    /// Its name in settings (kept when switched off).
    pub fn key(self) -> &'static str {
        match self {
            Kind::Orbiters => "orbiters",
            Kind::MyGroups => "vrchat-groups",
            Kind::Following => "vrchat-following",
            Kind::Featured => "vrchat-featured",
            Kind::VrcSearch => "vrc-search",
        }
    }

    pub fn of_key(key: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.key() == key)
    }

    /// The VRChat calendar list it is, when it is one.
    pub fn feed(self) -> Option<Feed> {
        match self {
            Kind::MyGroups => Some(Feed::MyGroups),
            Kind::Following => Some(Feed::Following),
            Kind::Featured => Some(Feed::Featured),
            _ => None,
        }
    }

    pub fn of_feed(feed: Feed) -> Kind {
        match feed {
            Feed::MyGroups => Kind::MyGroups,
            Feed::Following => Kind::Following,
            Feed::Featured => Kind::Featured,
        }
    }
}

/// One source of an event: which, the group it is from (a VRChat group's name, when the source names one) and the event's
/// page there.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    pub kind: Kind,
    pub group: String,
    pub url: Option<String>,
}

/// An event as the Events tab lists it: what a card shows (`card`; Orbiters' own card for its events, else made from the
/// source's), and every source it was found in, soonest first by [`merge`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Listed {
    pub card: Card,
    /// It is one of Orbiters' events (`card.id` is its id there): its window reads Orbiters' page of it.
    pub orbiters: bool,
    /// VRChat's calendar entry (`cal_…`) and its group (`grp_…`), when known.
    pub calendar_id: Option<String>,
    pub group_id: Option<String>,
    /// As the sources give them: ISO 639-3 languages, platforms (`standalonewindows`, `android`, `ios`), tags.
    pub languages: Vec<String>,
    pub platforms: Vec<String>,
    pub tags: Vec<String>,
    pub sources: Vec<Source>,
}

fn https_link(url: &str) -> Option<String> {
    (url.starts_with("https://") && url.len() <= 1024 && !url.chars().any(|c| c.is_control() || c.is_whitespace())).then(|| url.to_string())
}

/// The event's own page on VRChat, by its group and entry.
fn vrchat_page(group: Option<&str>, calendar: Option<&str>) -> Option<String> {
    group_events::web_page(group?, calendar?)
}

impl Listed {
    /// One of Orbiters' events; `website` is the Orbiters website it is listed on (`https://orbiters.cc/`).
    pub fn of_orbiters(card: Card, website: &str) -> Listed {
        let url = card.url.as_deref().and_then(https_link).or_else(|| (!card.id.is_empty()).then(|| format!("{website}events/{}", card.id)));
        Listed {
            orbiters: true,
            calendar_id: card.calendar_id.clone().filter(|c| group_events::is_event_id(c)),
            group_id: card.community.as_ref().and_then(|h| h.id.clone()).filter(|g| g::is_group_id(g)),
            sources: vec![Source { kind: Kind::Orbiters, group: String::new(), url }],
            card,
            ..Default::default()
        }
    }

    /// An event of one of VRChat's calendar lists.
    pub fn of_calendar(e: &CalendarEvent, feed: Feed) -> Listed {
        let group = Some(e.owner_id.clone()).filter(|g| g::is_group_id(g));
        let url = vrchat_page(group.as_deref(), Some(&e.id));
        Listed {
            card: Card {
                id: format!("vrchat-{}", e.id),
                title: e.title.clone(),
                description: e.description.clone(),
                starts_at: e.starts_at.clone(),
                ends_at: e.ends_at.clone(),
                category: Some(e.category.clone()).filter(|c| !c.is_empty()),
                community: (!e.owner_name.is_empty()).then(|| Host { id: group.clone(), name: e.owner_name.clone(), ..Default::default() }),
                // The event's picture is shown as its cover; it names no world.
                world: https_link(&e.image_url).map(|u| World { image_url: Some(u), ..Default::default() }),
                url: url.clone(),
                calendar_id: Some(e.id.clone()),
                ..Default::default()
            },
            orbiters: false,
            calendar_id: Some(e.id.clone()),
            group_id: group,
            languages: e.languages.clone(),
            platforms: e.platforms.clone(),
            tags: e.tags.clone(),
            sources: vec![Source { kind: Kind::of_feed(feed), group: if feed == Feed::MyGroups { e.owner_name.clone() } else { String::new() }, url }],
        }
    }

    pub fn start(&self) -> Option<i64> {
        unix(self.card.starts_at.as_deref())
    }

    pub fn has(&self, kind: Kind) -> bool {
        self.sources.iter().any(|s| s.kind == kind)
    }

    /// Shown with these sources switched off: while any of its own is on.
    pub fn shown_with(&self, off: &[Kind]) -> bool {
        self.sources.iter().any(|s| !off.contains(&s.kind))
    }

    /// Takes in what `other` (the same event, from another source) adds: its sources, and what this one lacks.
    fn absorb(&mut self, other: Listed) {
        for s in other.sources {
            if !self.sources.iter().any(|x| x.kind == s.kind && x.group == s.group) {
                self.sources.push(s);
            }
        }
        self.sources.sort_by_key(|s| s.kind);
        self.calendar_id = self.calendar_id.take().or(other.calendar_id);
        self.group_id = self.group_id.take().or(other.group_id);
        for (mine, theirs) in [(&mut self.languages, other.languages), (&mut self.platforms, other.platforms), (&mut self.tags, other.tags)] {
            if mine.is_empty() {
                *mine = theirs;
            }
        }
        let c = &mut self.card;
        if c.description.trim().is_empty() {
            c.description = other.card.description;
        }
        c.category = c.category.take().or(other.card.category);
        c.ends_at = c.ends_at.take().or(other.card.ends_at);
        if c.community.is_none() {
            c.community = other.card.community;
        }
        // A cover where it had none (Orbiters' own banner first).
        if !c.has_banner && c.world.as_ref().and_then(|w| w.image_url.as_ref()).is_none() {
            if let Some(image) = other.card.world.and_then(|w| w.image_url) {
                c.world.get_or_insert_with(World::default).image_url = Some(image);
            }
        }
        if !self.orbiters {
            c.url = c.url.take().or(other.card.url);
        }
    }
}

fn unix(iso: Option<&str>) -> Option<i64> {
    OffsetDateTime::parse(iso?, &Rfc3339).ok().map(OffsetDateTime::unix_timestamp)
}

/// A title as two sources may write it differently: letters and digits only, lower case, single spaces.
pub fn normal_title(s: &str) -> String {
    s.chars().map(|c| if c.is_alphanumeric() { c.to_lowercase().next().unwrap_or(c) } else { ' ' }).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

fn world_id(l: &Listed) -> Option<&str> {
    l.card.world.as_ref().and_then(|w| w.id.as_deref()).filter(|w| !w.is_empty())
}

/// Whether two listings are the same event: the same VRChat calendar entry (two different entries never are), else the same
/// start within a minute and the same title, in the same world when both name one.
pub fn same(a: &Listed, b: &Listed) -> bool {
    if let (Some(x), Some(y)) = (&a.calendar_id, &b.calendar_id) {
        return x == y;
    }
    let (Some(s), Some(t)) = (a.start(), b.start()) else { return false };
    if (s - t).abs() >= 60 {
        return false;
    }
    let title = normal_title(&a.card.title);
    if title.is_empty() || title != normal_title(&b.card.title) {
        return false;
    }
    match (world_id(a), world_id(b)) {
        (Some(x), Some(y)) => x == y,
        _ => true,
    }
}

/// Every source's events as one list: each event once, with all its sources (the first given is what its card shows:
/// Orbiters', then VRChat's, then the sites'), soonest first, those with no start last.
pub fn merge(all: impl IntoIterator<Item = Listed>) -> Vec<Listed> {
    let mut out: Vec<Listed> = Vec::new();
    for l in all {
        match out.iter().position(|o| same(o, &l)) {
            Some(i) => out[i].absorb(l),
            None => out.push(l),
        }
    }
    out.sort_by(|a, b| (a.start().unwrap_or(i64::MAX), &a.card.id).cmp(&(b.start().unwrap_or(i64::MAX), &b.card.id)));
    out
}

// ---------------------------------------------------------------------------------------------------------------------
// VRC Search.

/// VRC Search's site, what the app asks of its API, and the date of its terms as last read for this app
/// (https://search.vrcwwt.com/terms, "Effective date: November 3, 2026"). A newer date in its answers pauses it here until
/// someone of Orbiters has read them again.
pub const VRC_SEARCH: &str = "https://search.vrcwwt.com/";
pub const VRC_SEARCH_TERMS_READ: &str = "2026-11-03";
/// Asked at most this often by one app (its terms: 5 requests a minute for the whole tool, every install counted).
pub const VRC_SEARCH_EVERY: Duration = Duration::from_secs(30 * 60);
/// Waited after an answer that is not the events (a rate limit waits at least this, or what it says).
const VRC_SEARCH_HOLD: Duration = Duration::from_secs(10 * 60);
/// Events asked for (the next seven days, soonest first).
pub const VRC_SEARCH_SIZE: usize = 200;

/// Why a site's events could not be shown.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SiteError {
    /// It could not be reached (the network's words).
    Unreachable(String),
    /// It answered this status.
    Refused(u16),
    /// It asked to wait.
    RateLimited,
    /// Its terms changed on this date: not asked again until they are read again.
    TermsChanged(String),
    /// Its answer could not be read.
    BadAnswer,
}

/// The User-Agent the site sees: this app, its version and how to reach Orbiters (its terms ask for a way to reach the tool).
pub fn site_user_agent() -> String {
    format!("Orbiters-N4N0/{} (+https://orbiters.cc)", crate::app_version())
}

/// The request: the next seven days in `tz` (an offset such as `+01:00`), soonest first.
pub fn vrc_search_url(tz: &str) -> String {
    let tz: String = tz.chars().filter(|c| c.is_ascii_digit() || *c == ':' || *c == '+' || *c == '-').take(6).collect();
    let tz = if tz.is_empty() { "+00:00".to_string() } else { tz };
    format!("{VRC_SEARCH}api/events/search?when=next_7_days&tz={}&sort_by=starts_at&sort_order=ASC&size={VRC_SEARCH_SIZE}&page=1", tz.replace('+', "%2B"))
}

fn text_of(v: &serde_json::Value, k: &str) -> String {
    v.get(k).and_then(|x| x.as_str()).unwrap_or_default().to_string()
}

fn list_of(v: &serde_json::Value, k: &str, max: usize) -> Vec<String> {
    v.get(k)
        .and_then(|x| x.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str()).map(|x| g::label(x, 32)).filter(|x| !x.is_empty()).take(max).collect())
        .unwrap_or_default()
}

/// One event of VRC Search's answer. One without a title or a start is none.
pub fn parse_vrc_search_item(v: &serde_json::Value) -> Option<Listed> {
    let title = g::label(&text_of(v, "title"), 128);
    let starts_at = g::time(&text_of(v, "starts_at"))?;
    if title.is_empty() {
        return None;
    }
    let calendar_id = Some(text_of(v, "calendar_id")).filter(|c| group_events::is_event_id(c));
    let group_id = Some(text_of(v, "group_id")).filter(|g| g::is_group_id(g));
    let group_name = g::label(&text_of(v, "group_name"), 64);
    // Its page on VRC Search (where its terms ask the event to link), else the site; the event on VRChat beside it.
    let url = https_link(&text_of(v, "vrc_search_url")).filter(|u| u.starts_with(VRC_SEARCH)).unwrap_or_else(|| format!("{VRC_SEARCH}events/"));
    let on_vrchat = vrchat_page(group_id.as_deref(), calendar_id.as_deref())
        .or_else(|| https_link(&text_of(v, "event_link")).filter(|u| u.starts_with("https://vrchat.com/")));
    // An id that can name a file (covers are kept by it): no colon.
    let at = unix(Some(&starts_at)).unwrap_or(0);
    let id = match (&calendar_id, &group_id) {
        (Some(c), _) => format!("vrcsearch-{c}"),
        (None, Some(gr)) => format!("vrcsearch-{gr}-{at}"),
        (None, None) => format!("vrcsearch-{:016x}-{at}", normal_title(&title).bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))),
    };
    let mut languages = list_of(v, "languages", 8);
    if languages.is_empty() {
        languages = list_of(v, "group_languages", 8);
    }
    Some(Listed {
        card: Card {
            id,
            title,
            description: g::text(&text_of(v, "description"), 4000),
            starts_at: Some(starts_at),
            ends_at: g::time(&text_of(v, "ends_at")),
            category: Some(g::label(&text_of(v, "category"), 32)).filter(|c| !c.is_empty()),
            community: (!group_name.is_empty()).then(|| Host { id: group_id.clone(), name: group_name.clone(), ..Default::default() }),
            world: https_link(&text_of(v, "banner_url")).map(|u| World { image_url: Some(u), ..Default::default() }),
            url: on_vrchat,
            calendar_id: calendar_id.clone(),
            ..Default::default()
        },
        orbiters: false,
        calendar_id,
        group_id,
        languages,
        platforms: list_of(v, "platforms", 4),
        tags: Vec::new(),
        sources: vec![Source { kind: Kind::VrcSearch, group: String::new(), url: Some(url) }],
    })
}

/// VRC Search's answer: its events, or why not (its terms' date checked first).
pub fn parse_vrc_search(body: &[u8]) -> Result<Vec<Listed>, SiteError> {
    let v: serde_json::Value = serde_json::from_slice(body).map_err(|_| SiteError::BadAnswer)?;
    let terms = v.get("meta").and_then(|m| m.get("terms_updated")).and_then(|t| t.as_str()).unwrap_or_default();
    // Dates as YYYY-MM-DD compare as text.
    if terms.len() == 10 && terms > VRC_SEARCH_TERMS_READ {
        return Err(SiteError::TermsChanged(g::label(terms, 10)));
    }
    let items = v.get("items").and_then(|i| i.as_array()).ok_or(SiteError::BadAnswer)?;
    Ok(items.iter().take(VRC_SEARCH_SIZE).filter_map(parse_vrc_search_item).collect())
}

/// VRC Search asked politely: one request at a time, at most every [`VRC_SEARCH_EVERY`] (its answer kept meanwhile), a
/// rate limit or a refusal waited out, a truthful User-Agent ([`site_user_agent`]).
pub struct VrcSearch {
    transport: Arc<dyn Transport>,
    kept: Option<(Instant, String, Vec<Listed>)>,
    held: Option<(Instant, SiteError)>,
}

impl VrcSearch {
    pub fn new(transport: Arc<dyn Transport>) -> Self {
        Self { transport, kept: None, held: None }
    }

    /// The one of this app (over https).
    pub fn shared() -> &'static Mutex<VrcSearch> {
        static ONE: OnceLock<Mutex<VrcSearch>> = OnceLock::new();
        ONE.get_or_init(|| Mutex::new(VrcSearch::new(Arc::new(Https::default()))))
    }

    /// The next seven days' events in `tz`: as kept when asked less than [`VRC_SEARCH_EVERY`] ago, else asked (blocking).
    /// While a refusal is waited out, what was kept, or the refusal.
    pub fn read(&mut self, tz: &str, now: Instant) -> Result<Vec<Listed>, SiteError> {
        if let Some((at, kept_tz, items)) = &self.kept {
            if kept_tz == tz && now.duration_since(*at) < VRC_SEARCH_EVERY {
                return Ok(items.clone());
            }
        }
        if let Some((until, why)) = &self.held {
            if now < *until {
                return match (&self.kept, why) {
                    (_, SiteError::TermsChanged(_)) => Err(why.clone()),
                    (Some((_, _, items)), _) => Ok(items.clone()),
                    (None, _) => Err(why.clone()),
                };
            }
        }
        // Waited out from now; meanwhile what was kept still shows (newer terms excepted).
        let hold = |s: &mut Self, for_: Duration, why: SiteError| {
            s.held = Some((now + for_, why.clone()));
            match (&s.kept, &why) {
                (Some((_, _, items)), e) if !matches!(e, SiteError::TermsChanged(_)) => Ok(items.clone()),
                _ => Err(why),
            }
        };
        let answer: Answer = match self.transport.get(&vrc_search_url(tz), &site_user_agent()) {
            Ok(a) => a,
            // Not reached: asked again a few minutes later.
            Err(e) => return hold(self, Duration::from_secs(120), SiteError::Unreachable(g::label(&e, 160))),
        };
        match answer.status {
            200 => match parse_vrc_search(&answer.body) {
                Ok(items) => {
                    self.held = None;
                    self.kept = Some((now, tz.to_string(), items.clone()));
                    Ok(items)
                }
                Err(e @ SiteError::TermsChanged(_)) => {
                    self.kept = None;
                    hold(self, VRC_SEARCH_EVERY, e)
                }
                Err(e) => hold(self, VRC_SEARCH_HOLD, e),
            },
            429 => {
                let wait = Duration::from_secs(answer.retry_after.unwrap_or(0)).max(VRC_SEARCH_HOLD);
                hold(self, wait, SiteError::RateLimited)
            }
            status => hold(self, VRC_SEARCH_HOLD, SiteError::Refused(status)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const G1: &str = "grp_00000000-0000-4000-8000-00000000c001";
    const G2: &str = "grp_00000000-0000-4000-8000-00000000c002";

    fn cal(id: &str, owner: &str, name: &str, title: &str, start: &str) -> CalendarEvent {
        CalendarEvent {
            id: id.into(),
            title: title.into(),
            starts_at: Some(start.into()),
            ends_at: Some("2026-12-05T23:00:00Z".into()),
            owner_id: owner.into(),
            owner_name: name.into(),
            languages: vec!["eng".into()],
            platforms: vec!["standalonewindows".into(), "android".into()],
            category: "music".into(),
            ..Default::default()
        }
    }

    fn orbiters(id: &str, title: &str, start: &str, calendar: Option<&str>) -> Card {
        Card { id: id.into(), title: title.into(), starts_at: Some(start.into()), calendar_id: calendar.map(str::to_string), has_banner: true, ..Default::default() }
    }

    fn search_item(cal: &str, group: &str, title: &str, start: &str) -> serde_json::Value {
        json!({"calendar_id": cal, "group_id": group, "group_name": "Pretend Club", "title": title, "description": "Bring a friend", "category": "dance",
            "starts_at": start, "ends_at": "2026-12-06T22:00:00Z", "languages": [], "group_languages": ["jpn"], "platforms": ["standalonewindows"],
            "event_link": "https://vrchat.com/home/group/x", "banner_url": "https://files.example.invalid/banner.png",
            "vrc_search_url": format!("https://search.vrcwwt.com/groups/{group}/"), "changed_at": null})
    }

    #[test]
    fn kinds_are_kept_by_their_keys() {
        for k in Kind::ALL {
            assert_eq!(Kind::of_key(k.key()), Some(k));
        }
        assert_eq!(Kind::of_key("nope"), None);
        assert!(Feed::ALL.into_iter().all(|f| Kind::of_feed(f).feed() == Some(f)));
    }

    /// The same event from Orbiters, a group's calendar, the followed list and VRC Search is listed once with its four
    /// sources, Orbiters' card in front; another entry at the same time stays apart.
    #[test]
    fn one_event_from_several_sources_is_listed_once() {
        let start = "2026-12-05T20:00:00Z";
        let mut card = orbiters("ev1", "Winter Showcase", "2026-12-05T21:00:00+01:00", Some("cal_w1"));
        card.community = Some(Host { id: Some(G1.into()), name: "Made-up Makers".into(), ..Default::default() });
        let page = json!({"meta": {"terms_updated": "2026-11-03"}, "items": [search_item("cal_w1", G1, "Winter Showcase!", start), search_item("cal_x9", G2, "Other night", start)]});
        let site = parse_vrc_search(page.to_string().as_bytes()).unwrap();
        let all = vec![Listed::of_orbiters(card, "https://orbiters.cc/")]
            .into_iter()
            .chain([Listed::of_calendar(&cal("cal_w1", G1, "Made-up Makers", "Winter showcase", start), Feed::MyGroups)])
            .chain([Listed::of_calendar(&cal("cal_w1", G1, "Made-up Makers", "Winter showcase", start), Feed::Following)])
            .chain(site);
        let merged = merge(all);
        assert_eq!(merged.len(), 2, "{merged:#?}");
        let one = merged.iter().find(|l| l.orbiters).unwrap();
        assert_eq!(one.card.id, "ev1");
        assert_eq!(one.sources.iter().map(|s| s.kind).collect::<Vec<_>>(), vec![Kind::Orbiters, Kind::MyGroups, Kind::Following, Kind::VrcSearch]);
        assert_eq!(one.sources[0].url.as_deref(), Some("https://orbiters.cc/events/ev1"));
        assert_eq!(one.sources[1].group, "Made-up Makers");
        assert_eq!(one.sources[1].url.as_deref(), Some(format!("https://vrchat.com/home/group/{G1}/calendar/cal_w1").as_str()));
        assert_eq!(one.sources[3].url.as_deref(), Some(format!("https://search.vrcwwt.com/groups/{G1}/").as_str()));
        assert_eq!((one.languages.clone(), one.platforms.len()), (vec!["eng".to_string()], 2), "taken from VRChat");
        let other = merged.iter().find(|l| !l.orbiters).unwrap();
        assert_eq!((other.card.id.as_str(), other.languages.clone()), ("vrcsearch-cal_x9", vec!["jpn".to_string()]));
        assert!(other.shown_with(&[Kind::Orbiters]) && !other.shown_with(&[Kind::VrcSearch]));
        assert!(one.shown_with(&[Kind::Orbiters, Kind::VrcSearch, Kind::Following]) && !one.shown_with(&Kind::ALL));
    }

    /// Without a calendar entry on both sides: the same start within a minute and the same title (case, spaces and
    /// punctuation aside), in the same world when both name one.
    #[test]
    fn without_an_entry_the_start_and_title_decide() {
        let a = Listed::of_orbiters(orbiters("a", "Jazz  Night", "2026-12-05T20:00:00Z", None), "https://orbiters.cc/");
        let b = Listed::of_calendar(&cal("cal_j", G1, "Club", "jazz night!", "2026-12-05T20:00:30Z"), Feed::Featured);
        assert!(same(&a, &b));
        let later = Listed::of_calendar(&cal("cal_j", G1, "Club", "Jazz Night", "2026-12-05T20:01:00Z"), Feed::Featured);
        assert!(!same(&a, &later), "a minute apart");
        let renamed = Listed::of_calendar(&cal("cal_j", G1, "Club", "Blues Night", "2026-12-05T20:00:00Z"), Feed::Featured);
        assert!(!same(&a, &renamed));
        let mut in_world = a.clone();
        in_world.card.world = Some(World { id: Some("wrld_1".into()), ..Default::default() });
        let mut elsewhere = b.clone();
        elsewhere.card.world = Some(World { id: Some("wrld_2".into()), ..Default::default() });
        assert!(!same(&in_world, &elsewhere), "two worlds");
        let two_entries = (Listed::of_calendar(&cal("cal_1", G1, "C", "Jazz Night", "2026-12-05T20:00:00Z"), Feed::Featured), b.clone());
        assert!(!same(&two_entries.0, &two_entries.1), "two calendar entries are two events");
        assert!(!same(&Listed::default(), &Listed::default()), "nothing known is nothing alike");
        assert_eq!(normal_title("  Ｊazz — NIGHT!! "), "ｊazz night");
    }

    #[test]
    fn soonest_first_and_undated_last() {
        let at = |id: &str, s: Option<&str>| Listed { card: Card { id: id.into(), title: id.into(), starts_at: s.map(str::to_string), ..Default::default() }, ..Default::default() };
        let m = merge(vec![at("c", None), at("b", Some("2026-12-06T10:00:00Z")), at("a", Some("2026-12-05T10:00:00+02:00"))]);
        assert_eq!(m.iter().map(|l| l.card.id.as_str()).collect::<Vec<_>>(), vec!["a", "b", "c"]);
    }

    /// Other people's text arrives cleaned (no controls, no bidirectional overrides), links only https and only to the
    /// site or VRChat; an item with no title or no start is left out.
    #[test]
    fn vrc_search_items_are_read_and_cleaned() {
        let mut odd = search_item("not-a-cal", "grp_../bad", "Line\u{202e}one\nTwo", "2026-12-06T20:00:00Z");
        odd["vrc_search_url"] = json!("javascript:alert(1)");
        odd["event_link"] = json!("https://evil.example.invalid/");
        odd["banner_url"] = json!("http://plain.example.invalid/x.png");
        let page = json!({"meta": {"terms_updated": "2026-10-01"}, "items": [odd, {"title": "No start"}, {"starts_at": "2026-12-06T20:00:00Z", "title": " "}]});
        let items = parse_vrc_search(page.to_string().as_bytes()).unwrap();
        assert_eq!(items.len(), 1);
        let l = &items[0];
        assert_eq!(l.card.title, "Lineone Two");
        assert_eq!((l.calendar_id.as_deref(), l.group_id.as_deref(), l.card.url.as_deref()), (None, None, None));
        assert!(l.card.world.is_none() && l.card.id.starts_with("vrcsearch-") && !l.card.id.contains(':'));
        assert_eq!(l.sources[0].url.as_deref(), Some("https://search.vrcwwt.com/events/"));
        assert_eq!(parse_vrc_search(b"<html>"), Err(SiteError::BadAnswer));
        assert_eq!(parse_vrc_search(br#"{"meta":{}}"#), Err(SiteError::BadAnswer));
    }

    struct Recorded {
        answers: Mutex<Vec<Result<Answer, String>>>,
        asked: Mutex<Vec<(String, String)>>,
    }
    impl Transport for Recorded {
        fn get(&self, url: &str, user_agent: &str) -> Result<Answer, String> {
            self.asked.lock().unwrap().push((url.to_string(), user_agent.to_string()));
            let mut a = self.answers.lock().unwrap();
            assert!(!a.is_empty(), "nothing more was to be asked: {url}");
            a.remove(0)
        }
    }
    fn ok(v: serde_json::Value) -> Result<Answer, String> {
        Ok(Answer { status: 200, retry_after: None, body: v.to_string().into_bytes() })
    }

    /// Asked once per half hour at most, with a User-Agent that names the app and a way to reach Orbiters; a rate limit is
    /// waited out (what was kept shown meanwhile), the network's failure retried after a couple of minutes, and newer
    /// terms pause it.
    #[test]
    fn vrc_search_is_asked_politely() {
        let page = json!({"meta": {"terms_updated": "2026-11-03"}, "items": [search_item("cal_a", G1, "Dance", "2026-12-06T20:00:00Z")]});
        let rec = Arc::new(Recorded {
            answers: Mutex::new(vec![
                ok(page.clone()),
                Ok(Answer { status: 429, retry_after: Some(1200), body: vec![] }),
                ok(page.clone()),
                Err("connection refused".into()),
                ok(json!({"meta": {"terms_updated": "2026-12-01"}, "items": []})),
            ]),
            asked: Mutex::new(Vec::new()),
        });
        let mut s = VrcSearch::new(rec.clone());
        let t0 = Instant::now();
        assert_eq!(s.read("+01:00", t0).unwrap().len(), 1);
        assert_eq!(s.read("+01:00", t0 + Duration::from_secs(29 * 60)).unwrap().len(), 1, "kept");
        assert_eq!(rec.asked.lock().unwrap().len(), 1);
        let t1 = t0 + VRC_SEARCH_EVERY;
        assert_eq!(s.read("+01:00", t1).unwrap().len(), 1, "a rate limit shows what was kept");
        assert_eq!(s.read("+01:00", t1 + Duration::from_secs(19 * 60)).unwrap().len(), 1);
        assert_eq!(rec.asked.lock().unwrap().len(), 2, "its 20 minutes waited out");
        let t2 = t1 + Duration::from_secs(20 * 60);
        assert_eq!(s.read("+01:00", t2).unwrap().len(), 1);
        let mut fresh = VrcSearch::new(rec.clone());
        assert!(matches!(fresh.read("+01:00", t2), Err(SiteError::Unreachable(_))));
        assert!(matches!(fresh.read("+01:00", t2 + Duration::from_secs(60)), Err(SiteError::Unreachable(_))), "not asked again at once");
        assert_eq!(fresh.read("+01:00", t2 + Duration::from_secs(121)), Err(SiteError::TermsChanged("2026-12-01".into())));
        assert_eq!(fresh.read("+01:00", t2 + Duration::from_secs(600)), Err(SiteError::TermsChanged("2026-12-01".into())), "paused");
        let asked = rec.asked.lock().unwrap();
        assert_eq!(asked.len(), 5);
        assert!(asked.iter().all(|(url, ua)| url.starts_with("https://search.vrcwwt.com/api/events/search?when=next_7_days&tz=%2B01:00&") && url.contains("size=200") && ua.starts_with("Orbiters-N4N0/") && ua.ends_with("(+https://orbiters.cc)")));
    }
}
