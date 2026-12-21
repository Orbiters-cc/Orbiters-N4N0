//! The Events tab's sources beside Orbiters (batch 1202): VRChat's calendar (the events of the account's groups, those it
//! follows and VRChat's featured ones, read through the service as the account signed in, `Request::Calendar`) and VRC
//! Search (`orbiters_core::event_sources::VrcSearch`, asked at most every half hour). Each source can be switched off in the
//! tab's filter row (kept in settings, `Settings::events`); one that cannot be read says why there, quietly.
//!
//! What the sources say is other people's text (titles, descriptions, group names): shown, never acted on; a link opens only
//! when the person presses it.

use super::{sharing, Cx, Job};
use crate::controller::groups::{Failure, Reply, Request};
use crate::controller::vrchat_data::Scope;
use crate::controller::vrchat_login::Presence;
use egui::{pos2, vec2, Align2, Id, Rect, Sense, Ui};
use orbiters_core::community::Card;
use orbiters_core::event_sources::{self as es, Kind, Listed};
use orbiters_core::vrc_search::Why;
use orbiters_core::group_events::{CalendarEvent, Feed, Month};
use orbiters_core::locks::Locked as _;
use orbiters_i18n::{mark, tr, tr_n};
use orbiters_ui::theme::{self, Txt};
use orbiters_ui::widgets::{self, Button, Chip, Size, Variant};
use orbiters_ui::icons;
use std::collections::HashMap;

/// VRChat's lists are read again after this long (seconds), and VRC Search asked again (its own pace still holds).
const VRCHAT_AGAIN: f64 = 600.0;
const SITE_AGAIN: f64 = 1800.0;
/// Pages of one list for one month read at most (100 events each).
const PAGES: usize = 3;

/// What the filter row says of a source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    /// Not read yet, or being read.
    Waiting,
    Ready,
    /// VRChat is not signed in.
    SignedOut,
    /// It could not be read: why.
    Failed(String),
    /// Not asked for now: why.
    Paused(String),
}

impl Default for Said {
    fn default() -> Self {
        Said::Waiting
    }
}

type VrchatRead = Vec<(Feed, Result<Vec<CalendarEvent>, Failure>)>;

/// Every source's events as last read, and what each says.
#[derive(Default)]
pub struct Sources {
    vrchat: Job<VrchatRead>,
    /// Whom, which lists and when (egui's clock) VRChat was last asked for.
    vrchat_for: Option<(Scope, Vec<Feed>, f64)>,
    vrchat_events: Vec<(Feed, Vec<CalendarEvent>)>,
    site: Job<Result<Vec<Listed>, Why>>,
    site_at: Option<f64>,
    site_events: Vec<Listed>,
    said: HashMap<Kind, Said>,
    /// Orbiters' own list, as the page read it.
    pub orbiters: Said,
    /// Screenshots: made-up answers, nothing asked.
    fixture: bool,
}

impl Sources {
    pub fn busy(&self) -> bool {
        self.vrchat.running() || self.site.running()
    }

    pub fn said(&self, kind: Kind) -> Said {
        if kind == Kind::Orbiters {
            return self.orbiters.clone();
        }
        self.said.get(&kind).cloned().unwrap_or(Said::Waiting)
    }

    /// Asks what is due (`force`: the person pressed Refresh): nothing of a source switched off.
    pub fn prepare(&mut self, ctx: &egui::Context, cx: &Cx, off: &[Kind], now: f64, force: bool) {
        if self.fixture {
            return;
        }
        // VRChat, as the account signed in now; another account's events go at once.
        let scope = Scope::of(cx.snap);
        let feeds: Vec<Feed> = Feed::ALL.into_iter().filter(|f| !off.contains(&Kind::of_feed(*f))).collect();
        if self.vrchat_for.as_ref().is_some_and(|(s, _, _)| *s != scope) {
            self.vrchat_for = None;
            self.vrchat_events.clear();
            self.vrchat = Job::default();
        }
        match cx.snap.vrchat_login.presence() {
            Presence::SignedIn => {
                let due = match &self.vrchat_for {
                    None => true,
                    Some((_, asked, at)) => force || feeds.iter().any(|f| !asked.contains(f)) || now - at > VRCHAT_AGAIN,
                };
                if due && !self.vrchat.running() && !feeds.is_empty() {
                    for f in &feeds {
                        let k = Kind::of_feed(*f);
                        if !matches!(self.said.get(&k), Some(Said::Ready)) {
                            self.said.insert(k, Said::Waiting);
                        }
                    }
                    self.vrchat_for = Some((scope.clone(), feeds.clone(), now));
                    let ctl = cx.ctl.clone();
                    let today = super::events::now();
                    self.vrchat = Job::spawn(ctx, move || read_vrchat(&|r| ctl.groups(scope.clone(), r), &feeds, today));
                }
            }
            presence => {
                self.vrchat_events.clear();
                self.vrchat_for = None;
                for f in Feed::ALL {
                    self.said.insert(Kind::of_feed(f), if presence == Presence::Connecting { Said::Waiting } else { Said::SignedOut });
                }
            }
        }
        // VRC Search.
        if !off.contains(&Kind::VrcSearch) && !self.site.running() && (force || self.site_at.is_none_or(|at| now - at > SITE_AGAIN)) {
            self.site_at = Some(now);
            // Through Orbiters, which reads VRC Search once for every app (its limit is the whole app's), as the member signed in.
            let server = if cx.snap.settings.development { orbiters_core::account::Server::Development } else { orbiters_core::account::Server::Production };
            let member = crate::member::reading(server);
            self.site = Job::spawn(ctx, move || match member {
                Some(m) => {
                    let (api, token) = m.api();
                    api.vrc_search_events(&token).map_err(|e| Why::of(&e))
                }
                None => Err(Why::SignIn),
            });
        }
    }

    /// Takes in what arrived; whether anything did.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        if let Some(read) = self.vrchat.take() {
            changed = true;
            for (feed, r) in read {
                let k = Kind::of_feed(feed);
                match r {
                    Ok(items) => {
                        self.vrchat_events.retain(|(f, _)| *f != feed);
                        self.vrchat_events.push((feed, items));
                        self.said.insert(k, Said::Ready);
                    }
                    Err(Failure::SignedOut) => {
                        self.vrchat_events.retain(|(f, _)| *f != feed);
                        self.said.insert(k, Said::SignedOut);
                    }
                    // What was read before stays, said to be old.
                    Err(f) => drop(self.said.insert(k, Said::Failed(super::groups::failure_text(f)))),
                }
            }
        }
        if let Some(r) = self.site.take() {
            changed = true;
            match r {
                Ok(items) => {
                    self.site_events = items;
                    self.said.insert(Kind::VrcSearch, Said::Ready);
                }
                Err(why) => {
                    if why == Why::Paused || why == Why::Off || why == Why::SignIn {
                        self.site_events.clear();
                    }
                    if let Why::Busy(secs) = why {
                        // Asked again once VRC Search has room (what was read stays meanwhile).
                        self.site_at = self.site_at.map(|at| at - SITE_AGAIN + secs as f64);
                    }
                    self.said.insert(Kind::VrcSearch, why_said(&why));
                }
            }
        }
        changed
    }

    /// Every source's events as one list: each event once with all its sources, soonest first, without those that are over.
    pub fn listed(&self, cards: &[Card], website: &str, now: i64) -> Vec<Listed> {
        let orbiters = cards.iter().cloned().map(|c| Listed::of_orbiters(c, website));
        let vrchat = Feed::ALL.into_iter().flat_map(|feed| {
            self.vrchat_events.iter().filter(move |(f, _)| *f == feed).flat_map(move |(_, items)| items.iter().filter(move |e| !e.draft && !e.past(now)).map(move |e| Listed::of_calendar(e, feed)))
        });
        let site = self.site_events.iter().filter(|l| !over(l, now)).cloned();
        es::merge(orbiters.chain(vrchat).chain(site))
    }

    /// What VRChat's calendars and VRC Search said last (kept on this computer: [`super::kept_lists`]).
    pub fn vrchat_events(&self) -> &[(Feed, Vec<CalendarEvent>)] {
        &self.vrchat_events
    }
    pub fn site_events(&self) -> &[Listed] {
        &self.site_events
    }
    pub fn fixture(&self) -> bool {
        self.fixture
    }

    /// What VRC Search said in the last run, shown until it is read again (nothing read yet in this one).
    pub fn restore_site(&mut self, site: Vec<Listed>) {
        if self.site_events.is_empty() {
            self.site_events = site;
        }
    }

    /// What VRChat's calendars said in the last run for the account signed in now, shown until they are read again.
    pub fn restore_vrchat(&mut self, vrchat: Vec<(Feed, Vec<CalendarEvent>)>) {
        if self.vrchat_events.is_empty() {
            self.vrchat_events = vrchat;
        }
    }

    /// Screenshots: these answers, nothing asked.
    pub fn stage(&mut self, vrchat: Vec<(Feed, Vec<CalendarEvent>)>, site: Vec<Listed>, said: &[(Kind, Said)]) {
        self.fixture = true;
        self.vrchat_events = vrchat;
        self.site_events = site;
        self.said = said.iter().cloned().collect();
    }
}

/// Screenshots: made-up events of VRChat's calendar and VRC Search beside the fixture's Orbiters events (`cards`, retimed):
/// the second of them also on a group's calendar and on VRC Search (shown once), a followed event also on VRC Search, a
/// featured one, another group's and a site's own. Every name is invented.
pub fn staged(cards: &[Card]) -> (Vec<(Feed, Vec<CalendarEvent>)>, Vec<Listed>) {
    let now = super::events::now();
    let iso = |t: i64| time::OffsetDateTime::from_unix_timestamp(t).ok().and_then(|t| t.format(&time::format_description::well_known::Rfc3339).ok());
    let day = |d: i64, hour: i64| (now / 86_400 + d) * 86_400 + hour * 3600;
    let group = |n: u32| format!("grp_00000000-0000-4000-8000-0000000{n:05}");
    let event = |id: &str, title: &str, owner: u32, owner_name: &str, start: i64, hours: i64, category: &str, languages: &[&str], platforms: &[&str]| CalendarEvent {
        id: id.into(),
        title: title.into(),
        description: "Made-up event for the screenshots.".into(), // i18n: not shown (screenshots' made-up data)
        starts_at: iso(start),
        ends_at: iso(start + hours * 3600),
        access: "public".into(),
        category: category.into(),
        languages: languages.iter().map(|s| s.to_string()).collect(),
        platforms: platforms.iter().map(|s| s.to_string()).collect(),
        owner_id: group(owner),
        owner_name: owner_name.into(),
        ..Default::default()
    };
    // The fixture's second event, as its group's calendar lists it (renamed a little: matched by its start and words).
    let twin = cards.get(1).map(|c| CalendarEvent {
        starts_at: c.starts_at.clone(),
        ends_at: c.ends_at.clone(),
        ..event("cal_s1", &c.title.to_uppercase(), 1, "Orbit Photo Club", 0, 2, "arts", &["eng"], &["standalonewindows", "android"])
    });
    let mine = twin.clone().into_iter().chain([event("cal_s2", "Pretend Club Karaoke", 2, "Pretend Club", day(1, 20), 2, "music", &["eng", "fra"], &["standalonewindows"])]).collect();
    let followed = vec![event("cal_s3", "Sunset Paint Jam", 3, "Brushstroke Collective", day(2, 18), 2, "arts", &["eng"], &["standalonewindows", "android", "ios"])];
    let featured = vec![event("cal_s4", "Starlight Concert", 4, "Nebula Stage", day(3, 12), 3, "music", &["jpn", "eng"], &["standalonewindows", "android"])];
    let item = |cal: &str, group_n: u32, name: &str, title: &str, start: i64, langs: &[&str]| {
        serde_json::json!({"calendar_id": cal, "group_id": group(group_n), "group_name": name, "title": title, "description": "Made-up event for the screenshots.",
            "category": "hangout", "starts_at": iso(start), "ends_at": iso(start + 7200), "languages": langs, "platforms": ["standalonewindows"],
            "vrc_search_url": format!("https://search.vrcwwt.com/groups/{}/", group(group_n))})
    };
    let mut site: Vec<serde_json::Value> = vec![
        item("cal_s3", 3, "Brushstroke Collective", "Sunset Paint Jam", day(2, 18), &["eng"]),
        item("cal_s5", 5, "Polyglot Porch", "Cozy Language Café", day(2, 21), &["spa", "eng"]),
    ];
    if let Some(t) = &twin {
        site.push(serde_json::json!({"calendar_id": "cal_s1", "group_id": group(1), "group_name": "Orbit Photo Club", "title": t.title, "starts_at": t.starts_at, "ends_at": t.ends_at, "category": "arts", "vrc_search_url": format!("https://search.vrcwwt.com/groups/{}/", group(1))}));
    }
    let site = site.iter().filter_map(es::parse_vrc_search_item).collect();
    (vec![(Feed::MyGroups, mine), (Feed::Following, followed), (Feed::Featured, featured)], site)
}

/// Over: past its end, or half a day past its start when it has none.
fn over(l: &Listed, now: i64) -> bool {
    let end = l.card.ends_at.as_deref().and_then(|e| time::OffsetDateTime::parse(e, &time::format_description::well_known::Rfc3339).ok()).map(|t| t.unix_timestamp());
    end.or(l.start().map(|s| s + 12 * 3600)).is_some_and(|e| e <= now)
}

/// Reads VRChat's lists through `ask` (the service), this month and the next, a few pages of each, one after the other.
fn read_vrchat(ask: &dyn Fn(Request) -> Reply, feeds: &[Feed], now: i64) -> VrchatRead {
    let first = Month::of(now);
    feeds
        .iter()
        .map(|&feed| {
            let mut items: Vec<CalendarEvent> = Vec::new();
            for month in [first, first.after()] {
                let mut offset = 0;
                for _ in 0..PAGES {
                    match ask(Request::Calendar { feed, month, offset }) {
                        Reply::Events(page) => {
                            for e in page.items {
                                if !items.iter().any(|x| x.id == e.id) {
                                    items.push(e);
                                }
                            }
                            if !page.more || page.raw == 0 {
                                break;
                            }
                            offset += page.raw;
                        }
                        Reply::Failed(f) => return (feed, Err(f)),
                        _ => return (feed, Err(Failure::Busy)),
                    }
                }
            }
            (feed, Ok(items))
        })
        .collect()
}

/// The lists bench: every calendar read as the tab reads them.
#[cfg(test)]
pub(crate) fn read_vrchat_for_bench(ask: &dyn Fn(Request) -> Reply, now: i64) -> VrchatRead {
    read_vrchat(ask, &Feed::ALL, now)
}

/// What the filter row says of VRC Search when Orbiters could not give its events.
fn why_said(why: &Why) -> Said {
    match why {
        Why::Off => Said::Paused(tr("Orbiters' server doesn't offer VRC Search yet.").into()),
        Why::SignIn => Said::Failed(tr("Sign in to Orbiters to see VRC Search's events.").into()),
        Why::Busy(_) => Said::Failed(tr("VRC Search is busy for everyone right now: asked again in a minute.").into()),
        Why::Paused => Said::Paused(tr("VRC Search changed its terms: paused until Orbiters has read them.").into()),
        Why::Unreachable(w) => Said::Failed(tr!("could not be reached: {why}", why = w)),
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Words.

/// A source's name in the filter row.
pub fn kind_name(kind: Kind) -> String {
    match kind {
        Kind::Orbiters => "Orbiters".into(),
        Kind::MyGroups => tr("My groups").into(),
        Kind::Following => tr("Followed on VRChat").into(),
        Kind::Featured => tr("VRChat featured").into(),
        Kind::VrcSearch => "VRC Search".into(),
    }
}

fn kind_icon(kind: Kind) -> &'static str {
    match kind {
        Kind::Orbiters => icons::CALENDAR_DOTS,
        Kind::MyGroups => icons::USERS_THREE,
        Kind::Following => icons::BELL,
        Kind::Featured => icons::STAR,
        Kind::VrcSearch => icons::MAGNIFYING_GLASS,
    }
}

/// The short names of an event's sources, as its card shows them: "Orbiters · VRChat · VRC Search".
pub fn badge(l: &Listed) -> String {
    let mut names: Vec<&str> = Vec::new();
    for s in &l.sources {
        let n = match s.kind {
            Kind::Orbiters => "Orbiters",
            Kind::MyGroups | Kind::Following | Kind::Featured => "VRChat",
            Kind::VrcSearch => "VRC Search",
        };
        if !names.contains(&n) {
            names.push(n);
        }
    }
    names.join(" · ")
}

/// One source of an event, whole: where it was found.
pub fn source_text(s: &es::Source) -> String {
    match s.kind {
        Kind::Orbiters => tr("Orbiters").into(),
        Kind::MyGroups if !s.group.is_empty() => tr!("VRChat · the calendar of {group}, one of your groups", group = s.group),
        Kind::MyGroups => tr("VRChat · one of your groups' calendars").into(),
        Kind::Following => tr("VRChat · an event you follow").into(),
        Kind::Featured => tr("VRChat · featured by VRChat").into(),
        Kind::VrcSearch => tr("VRC Search · data from VRC Search (search.vrcwwt.com)").into(),
    }
}

const LANGUAGES: [(&str, &str); 14] = [
    ("eng", mark("English")),
    ("jpn", mark("Japanese")),
    ("spa", mark("Spanish")),
    ("fra", mark("French")),
    ("deu", mark("German")),
    ("kor", mark("Korean")),
    ("zho", mark("Chinese")),
    ("rus", mark("Russian")),
    ("por", mark("Portuguese")),
    ("ita", mark("Italian")),
    ("nld", mark("Dutch")),
    ("pol", mark("Polish")),
    ("tha", mark("Thai")),
    ("ase", mark("American Sign Language")),
];

pub fn language_name(code: &str) -> String {
    LANGUAGES.iter().find(|(c, _)| *c == code).map(|(_, n)| tr(n).to_string()).unwrap_or_else(|| code.to_uppercase())
}

pub fn platform_name(p: &str) -> String {
    match p {
        "standalonewindows" => "PC".into(),
        "android" => tr("Android & Quest").into(),
        "ios" => "iOS".into(),
        other => other.into(),
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// The filter row.

/// What the person did in the filter row.
pub enum RowAct {
    Toggle(Kind),
    Url(String),
    /// The "Join now" filter switched (batch 1215).
    JoinNow,
}

/// The "Join now" filter (`join`: on, and its label), the sources as chips (lit while on, each with its count or why it
/// shows nothing), then the credit VRC Search asks for.
pub fn filter_row(ui: &mut Ui, sources: &Sources, counts: &HashMap<Kind, usize>, off: &[Kind], join: (bool, &str), width: f32) -> Option<RowAct> {
    let mut act = None;
    let labels: Vec<(Kind, String, Option<String>)> = Kind::ALL
        .into_iter()
        .map(|k| {
            let name = kind_name(k);
            let on = !off.contains(&k);
            let n = counts.get(&k).copied().unwrap_or(0);
            let (label, why) = match (on, sources.said(k)) {
                (false, _) => (name, None),
                (true, Said::Ready) => (tr!("{name} · {count}", name = name, count = n), None),
                (true, Said::Waiting) => (tr!("{name} · …", name = name), None),
                // Said once at the row's end, not on each of VRChat's three.
                (true, Said::SignedOut) => (name, Some(tr("Sign in to VRChat on Home to see its events here.").to_string())),
                (true, Said::Failed(why)) if n > 0 => (tr!("{name} · {count} (not updated)", name = name, count = n), Some(why)),
                (true, Said::Failed(why)) => (tr!("{name} · unavailable", name = name), Some(why)),
                (true, Said::Paused(why)) => (tr!("{name} · paused", name = name), Some(why)),
            };
            (k, label, why)
        })
        .collect();
    let credit = tr("Data from VRC Search");
    let credit_w = widgets::text_size(ui, &Txt::new(credit, 12.0)).x + 4.0;
    let signed_out = Kind::ALL.iter().any(|k| !off.contains(k) && sources.said(*k) == Said::SignedOut);
    let note = tr("Sign in to VRChat on Home to see its events here.");
    let note_w = widgets::text_size(ui, &Txt::new(note, 12.0)).x + 4.0;
    let join_w = Chip::new(join.1).icon(icons::SIGN_IN).selected(true).width(ui).min(320.0);
    let mut widths: Vec<f32> = std::iter::once(join_w).chain(labels.iter().map(|(k, l, _)| Chip::new(l).icon(kind_icon(*k)).selected(true).width(ui).min(320.0))).collect();
    widths.push(credit_w);
    if signed_out {
        widths.push(note_w);
    }
    let (at, h) = widgets::flow(&widths, width, widgets::CHIP_H, 8.0);
    let (row, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
    // Only the events under way with an instance the person can enter now (batch 1215).
    let r = Rect::from_min_size(row.min + at[0], vec2(widths[0], widgets::CHIP_H));
    let resp = Chip::new(join.1).icon(icons::SIGN_IN).selected(join.0).id_salt("events-join-now").show_at(ui, r);
    let join_pressed = resp.pressed;
    resp.response.on_hover_text(tr("Only the events under way whose group has an instance you can join right now"));
    if join_pressed {
        act = Some(RowAct::JoinNow);
    }
    let (at, widths) = (&at[1..], &widths[1..]);
    for (i, (k, label, why)) in labels.iter().enumerate() {
        let r = Rect::from_min_size(row.min + at[i], vec2(widths[i], widgets::CHIP_H));
        let on = !off.contains(k);
        let mut chip = Chip::new(label).icon(kind_icon(*k)).selected(on).id_salt(("events-source", k.key()));
        if on && matches!(sources.said(*k), Said::Failed(_) | Said::SignedOut | Said::Paused(_)) {
            chip = chip.tone(theme::fg_4());
        }
        let resp = chip.show_at(ui, r);
        let resp_pressed = resp.pressed;
        if let Some(why) = why {
            resp.response.on_hover_text(why.as_str());
        }
        if resp_pressed {
            act = Some(RowAct::Toggle(*k));
        }
    }
    // The credit VRC Search asks for, a link to it.
    let i = labels.len();
    let r = Rect::from_min_size(row.min + at[i], vec2(credit_w, widgets::CHIP_H));
    let resp = ui.interact(r, Id::unique("events-vrc-search-credit"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let color = if resp.hovered() { theme::fg_2() } else { theme::fg_4() };
    widgets::text(ui.painter(), pos2(r.left(), r.center().y), Align2::LEFT_CENTER, &Txt::new(credit, 12.0).color(color));
    if widgets::pressed(&resp) {
        act = Some(RowAct::Url(es::VRC_SEARCH.to_string()));
    }
    if signed_out {
        let r = Rect::from_min_size(row.min + at[i + 1], vec2(note_w, widgets::CHIP_H));
        widgets::text(ui.painter(), pos2(r.left(), r.center().y), Align2::LEFT_CENTER, &Txt::new(note, 12.0).color(theme::fg_3()));
    }
    act
}

/// How many events show for each source.
pub fn counts(listed: &[Listed]) -> HashMap<Kind, usize> {
    let mut m = HashMap::new();
    for l in listed {
        for k in Kind::ALL {
            if l.has(k) {
                *m.entry(k).or_insert(0) += 1;
            }
        }
    }
    m
}

// ---------------------------------------------------------------------------------------------------------------------
// An event's window: what is known of an event from elsewhere, and its sources.

/// Its facts (category, languages, platforms, tags) as chips.
pub fn facts(ui: &mut Ui, l: &Listed, width: f32) {
    let mut facts: Vec<(Option<&str>, String)> = Vec::new();
    if let Some(c) = l.card.category.as_deref() {
        facts.push((None, super::events::category_label(c)));
    }
    if !l.languages.is_empty() {
        facts.push((Some(icons::TRANSLATE), l.languages.iter().map(|c| language_name(c)).collect::<Vec<_>>().join(", ")));
    }
    if !l.platforms.is_empty() {
        facts.push((Some(icons::DESKTOP), l.platforms.iter().map(|p| platform_name(p)).collect::<Vec<_>>().join(", ")));
    }
    for t in l.tags.iter().take(8) {
        facts.push((Some(icons::TAG), t.clone()));
    }
    if facts.is_empty() {
        return;
    }
    let widths: Vec<f32> = facts.iter().map(|(g, t)| (widgets::text_size(ui, &Txt::new(t, 12.5)).x + 26.0 + if g.is_some() { 20.0 } else { 0.0 }).min(width)).collect();
    let (at, h) = widgets::flow(&widths, width, 28.0, 8.0);
    let (r, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
    let p = ui.painter().clone();
    for (i, (glyph, label)) in facts.iter().enumerate() {
        let fr = Rect::from_min_size(r.min + at[i], vec2(widths[i], 28.0));
        p.rect_filled(fr, theme::radius(14.0), theme::white(0.06));
        let mut tx = fr.left() + 13.0;
        if let Some(g) = glyph {
            widgets::icon(&p, pos2(tx + 7.0, fr.center().y), g, 13.0, theme::fg_3());
            tx += 20.0;
        }
        widgets::text_truncated(&p, pos2(tx, fr.center().y), Align2::LEFT_CENTER, &Txt::new(label, 12.5).color(theme::fg_2()), fr.right() - tx - 10.0);
    }
}

/// "Where it's listed": each source on a line with its Open; the link pressed.
pub fn sources_section(ui: &mut Ui, id: Id, l: &Listed, width: f32) -> Option<String> {
    let mut open = None;
    let (r, _) = ui.allocate_exact_size(vec2(width, 24.0), Sense::hover());
    let title = tr_n("Listed on {count} source", "Listed on {count} sources", l.sources.len() as u64);
    widgets::text(ui.painter(), pos2(r.left(), r.center().y), Align2::LEFT_CENTER, &Txt::caps(title));
    ui.add_space(6.0);
    for (i, s) in l.sources.iter().enumerate() {
        let (r, _) = ui.allocate_exact_size(vec2(width, 40.0), Sense::hover());
        let p = ui.painter().clone();
        widgets::icon(&p, pos2(r.left() + 9.0, r.center().y), kind_icon(s.kind), 15.0, theme::fg_3());
        let mut room = width - 28.0;
        if let Some(url) = &s.url {
            let b = Button::new(tr("Open")).icon(icons::ARROW_SQUARE_OUT).variant(Variant::Ghost).size(Size::Sm).id_salt(id.with(("source", i)));
            let bw = b.desired_width(ui);
            room -= bw + 8.0;
            if sharing::pressed(b.show_at(ui, Rect::from_min_size(pos2(r.right() - bw, r.center().y - 16.0), vec2(bw, 32.0)))) {
                open = Some(url.clone());
            }
        }
        widgets::text_truncated(&p, pos2(r.left() + 28.0, r.center().y), Align2::LEFT_CENTER, &Txt::new(source_text(s), 13.5).color(theme::fg_2()), room);
    }
    ui.add_space(4.0);
    let g = ui.painter().layout_job(Txt::new(tr("Listed by other people: Orbiters shows it as its sources give it."), 12.0).color(theme::fg_4()).job(width));
    let (r, _) = ui.allocate_exact_size(vec2(width, g.size().y), Sense::hover());
    ui.painter().galley(r.min, g, theme::fg_4());
    open
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vrchat_is_read_month_by_month_page_by_page_until_it_fails() {
        let asked = std::sync::Mutex::new(Vec::new());
        let ask = |r: Request| -> Reply {
            let Request::Calendar { feed, month, offset } = r else { panic!("only calendar lists") };
            asked.lock().unwrap().push((feed, month.month, offset));
            let e = |id: &str| CalendarEvent { id: id.into(), title: id.into(), ..Default::default() };
            match (feed, offset) {
                (Feed::MyGroups, 0) => Reply::Events(orbiters_core::group_events::Events { items: vec![e("cal_a"), e("cal_b")], raw: 100, more: true }),
                (Feed::MyGroups, _) => Reply::Events(orbiters_core::group_events::Events { items: vec![e("cal_b"), e("cal_c")], raw: 2, more: false }),
                (Feed::Following, _) => Reply::Failed(Failure::SignedOut),
                (Feed::Featured, _) => Reply::Events(orbiters_core::group_events::Events { items: vec![], raw: 0, more: true }),
            }
        };
        let now = 1_796_000_000; // 2026-11-30
        let read = read_vrchat(&ask, &Feed::ALL, now);
        let ids = |f: Feed| match &read.iter().find(|(x, _)| *x == f).unwrap().1 {
            Ok(items) => items.iter().map(|e| e.id.clone()).collect::<Vec<_>>().join(" "),
            Err(e) => format!("{e:?}"),
        };
        assert_eq!(ids(Feed::MyGroups), "cal_a cal_b cal_c", "each once");
        assert_eq!(ids(Feed::Following), "SignedOut");
        assert_eq!(ids(Feed::Featured), "");
        let asked = asked.lock().unwrap();
        assert_eq!(asked.iter().filter(|(f, _, _)| *f == Feed::MyGroups).map(|(_, m, o)| (*m, *o)).collect::<Vec<_>>(), vec![(11, 0), (11, 100), (12, 0), (12, 100)]);
        assert_eq!(asked.iter().filter(|(f, _, _)| *f == Feed::Following).count(), 1, "stopped at its failure");
        assert_eq!(asked.iter().filter(|(f, _, _)| *f == Feed::Featured).count(), 2, "nothing more after an empty page");
    }

    #[test]
    fn reasons_and_badges_read_as_people_say_them() {
        assert_eq!(why_said(&Why::Off), Said::Paused(tr("Orbiters' server doesn't offer VRC Search yet.").into()));
        assert!(matches!(why_said(&Why::Busy(60)), Said::Failed(_)) && matches!(why_said(&Why::Paused), Said::Paused(_)));
        let mut l = Listed::default();
        l.sources = vec![es::Source { kind: Kind::Orbiters, ..Default::default() }, es::Source { kind: Kind::MyGroups, ..Default::default() }, es::Source { kind: Kind::Featured, ..Default::default() }, es::Source { kind: Kind::VrcSearch, ..Default::default() }];
        assert_eq!(badge(&l), "Orbiters · VRChat · VRC Search");
        assert_eq!((language_name("jpn"), language_name("xyz"), platform_name("standalonewindows")), ("Japanese".to_string(), "XYZ".to_string(), "PC".to_string()));
        let c = counts(&[l.clone(), Listed { sources: vec![es::Source { kind: Kind::VrcSearch, ..Default::default() }], ..Default::default() }]);
        assert_eq!((c[&Kind::Orbiters], c[&Kind::VrcSearch], c.get(&Kind::Following)), (1, 2, None));
    }

    #[test]
    fn what_is_over_is_not_listed() {
        let at = |start: &str, end: Option<&str>| Listed { card: Card { starts_at: Some(start.into()), ends_at: end.map(str::to_string), ..Default::default() }, ..Default::default() };
        let now = time::OffsetDateTime::parse("2026-12-02T12:00:00Z", &time::format_description::well_known::Rfc3339).unwrap().unix_timestamp();
        assert!(over(&at("2026-12-01T10:00:00Z", Some("2026-12-02T11:59:00Z")), now));
        assert!(!over(&at("2026-12-02T10:00:00Z", Some("2026-12-02T13:00:00Z")), now), "under way");
        assert!(over(&at("2026-12-01T23:00:00Z", None), now) && !over(&at("2026-12-02T01:00:00Z", None), now), "half a day with no end");
    }
}
