//! Public avatars found by name in the community's avatar databases (batch 1201 E, `docs/public-avatars.md`), the ones
//! VRCNext searches (github.com/shinyflvre/VRCNext, `Services/VRChatAPI/AvatarsAPI.cs`), asked only where their terms allow
//! an app like this one, from this computer, with a truthful User-Agent that names the app, its version and a contact,
//! never anything of the person:
//!
//! - **avtr.icu** (Zuxi's "Cute Avatar Search", `GET /search?search=&limit=&offset=`): made for other apps (its public-domain
//!   SDK, github.com/imZuxi/AvatarSearchAPISDK); it refuses any client whose User-Agent has no contact (403, checked
//!   2026-12-01). Asked once a contact is built in ([`contact`]): an address of Orbiters' own, never a person's.
//! - **avtrDB** (`GET /v3/avatar/search/vrcx?search=&n=`): its terms (avtrdb.com/faq) allow personal, non-commercial use
//!   only "if not otherwise discussed", and no picture from its own CDN: asked only once its operator agreed
//!   ([`AGREED_AVTRDB`]), and its answers' pictures are VRChat's own.
//! - **VRCNDb** (VRCNext's own database) signs every request with a key only VRCNext has: never asked.
//!
//! What comes back is kept to avatars VRChat could let anybody wear: an avatar's id, its release status public when the
//! database says one, pictures on VRChat's own hosts only, nothing marked sexual or adult. Every database is asked at most
//! once a second, its rate limit (429) is held for as long as it says, a refusal (403) holds it for this run, and each
//! answer is kept ten minutes. Nothing here is sent anywhere but the database asked: the words searched and a page number.
//! The avatars VRChat later says are not public are hidden from then on ([`Searcher::hide`]).

use crate::contracts::avatar_gun::{is_avatar_id, vrchat_picture};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Avatars asked of a database for one page.
pub const PAGE: usize = 48;
/// The fewest and most characters searched.
pub const QUERY_MIN: usize = 2;
pub const QUERY_MAX: usize = 64;
/// The least time between two requests to one database.
const PACE: Duration = Duration::from_secs(1);
/// How long an answer is kept, and how many are.
const KEEP: Duration = Duration::from_secs(600);
const KEPT: usize = 64;
/// A rate limit that does not say for how long holds this long.
const BACK_OFF: Duration = Duration::from_secs(30);

/// The contact built into this app's User-Agent for the avatar databases (`ORBITERS_AVATAR_DB_CONTACT` at build time): an
/// address of Orbiters' own that the databases' operators can write to. None: no database that asks for one is asked.
pub fn contact() -> Option<&'static str> {
    option_env!("ORBITERS_AVATAR_DB_CONTACT").filter(|c| contact_ok(c))
}

/// avtrDB's operator agreed to this app's use (`ORBITERS_AVTRDB_AGREED` at build time): until then it is never asked.
pub const AGREED_AVTRDB: bool = option_env!("ORBITERS_AVTRDB_AGREED").is_some();

/// A contact as the databases read one: an e-mail address or a Discord handle, short, on one line.
pub fn contact_ok(contact: &str) -> bool {
    let c = contact.trim();
    !c.is_empty() && c.len() <= 80 && !c.chars().any(|ch| ch.is_control() || ch == '(' || ch == ')') && (c.contains('@') && c.contains('.') || c.starts_with("discord:"))
}

/// The User-Agent the databases see: the app, its version, the contact.
pub fn user_agent(contact: &str) -> String {
    format!("Orbiters-N4N0/{} ({})", crate::app_version(), contact.trim())
}

/// Where an avatar is made to be worn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Platform {
    Pc,
    Android,
    Ios,
}

impl Platform {
    pub const ALL: [Platform; 3] = [Platform::Pc, Platform::Android, Platform::Ios];

    /// A platform as VRChat and the databases name it.
    pub fn parse(name: &str) -> Option<Platform> {
        match name.trim().to_ascii_lowercase().as_str() {
            "pc" | "standalonewindows" | "windows" | "w" => Some(Platform::Pc),
            "android" | "quest" | "a" => Some(Platform::Android),
            "ios" | "i" => Some(Platform::Ios),
            _ => None,
        }
    }
}

/// The platforms an avatar has a build for; none known when all are off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Platforms {
    pub pc: bool,
    pub android: bool,
    pub ios: bool,
}

impl Platforms {
    pub fn known(&self) -> bool {
        self.pc || self.android || self.ios
    }
    pub fn has(&self, p: Platform) -> bool {
        match p {
            Platform::Pc => self.pc,
            Platform::Android => self.android,
            Platform::Ios => self.ios,
        }
    }
    pub fn add(&mut self, p: Platform) {
        match p {
            Platform::Pc => self.pc = true,
            Platform::Android => self.android = true,
            Platform::Ios => self.ios = true,
        }
    }
}

/// VRChat's performance rank, best first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Rank {
    Excellent,
    Good,
    Medium,
    Poor,
    VeryPoor,
}

impl Rank {
    pub const ALL: [Rank; 5] = [Rank::Excellent, Rank::Good, Rank::Medium, Rank::Poor, Rank::VeryPoor];

    pub fn parse(name: &str) -> Option<Rank> {
        let n: String = name.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase();
        match n.as_str() {
            "excellent" => Some(Rank::Excellent),
            "good" => Some(Rank::Good),
            "medium" => Some(Rank::Medium),
            "poor" => Some(Rank::Poor),
            "verypoor" => Some(Rank::VeryPoor),
            _ => None,
        }
    }
}

/// Each platform's rank, where said.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Performance {
    pub pc: Option<Rank>,
    pub android: Option<Rank>,
    pub ios: Option<Rank>,
}

impl Performance {
    pub fn of(&self, p: Platform) -> Option<Rank> {
        match p {
            Platform::Pc => self.pc,
            Platform::Android => self.android,
            Platform::Ios => self.ios,
        }
    }
    fn set(&mut self, p: Platform, r: Option<Rank>) {
        match p {
            Platform::Pc => self.pc = r,
            Platform::Android => self.android = r,
            Platform::Ios => self.ios = r,
        }
    }
}

/// A public avatar as the gallery shows it. Its texts (name, maker, description, tags) were written by other people: they
/// are shown, never acted on.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PublicAvatar {
    /// `avtr_…`.
    pub id: String,
    pub name: String,
    pub author: String,
    /// `usr_…`, when said.
    pub author_id: String,
    pub description: String,
    /// Its picture on VRChat's own hosts; empty when none was given there.
    pub thumbnail: String,
    pub platforms: Platforms,
    pub performance: Performance,
    /// Where it was found: a database's name, or `VRChat`.
    pub source: String,
    /// When it was made and last uploaded (ISO 8601, as said; empty when not), its tags, its styles (primary, then
    /// secondary), whether it has an impostor.
    pub created: String,
    pub updated: String,
    pub tags: Vec<String>,
    pub styles: Vec<String>,
    pub impostor: bool,
}

impl PublicAvatar {
    /// A VRChat answer's avatar (`/avatars`, a favourite group), when public: its builds and ranks from its packages.
    pub fn from_vrchat(a: &crate::vrchat_api::Avatar) -> Option<Self> {
        if !is_avatar_id(&a.id) || !a.public() {
            return None;
        }
        let mut platforms = Platforms::default();
        let mut performance = Performance::default();
        for p in &a.unity_packages {
            if let Some(platform) = Platform::parse(&p.platform) {
                platforms.add(platform);
                if let Some(rank) = p.performance_rating.as_deref().and_then(Rank::parse) {
                    performance.set(platform, Some(rank));
                }
            }
        }
        for (name, rank) in &a.performance {
            if let (Some(platform), Some(rank)) = (Platform::parse(name), rank.as_str().and_then(Rank::parse)) {
                platforms.add(platform);
                performance.set(platform, Some(rank));
            }
        }
        let thumbnail = [&a.thumbnail_image_url, &a.image_url].into_iter().find(|u| vrchat_picture(u)).cloned().unwrap_or_default();
        let impostor = a.unity_packages.iter().any(|p| p.variant.as_deref() == Some("impostor") || p.impostorizer_version.as_deref().is_some_and(|v| !v.is_empty()));
        let styles = [&a.styles.primary, &a.styles.secondary].into_iter().filter(|s| !s.trim().is_empty()).map(|s| s.trim().to_string()).collect();
        Some(Self {
            id: a.id.clone(),
            name: a.name.trim().to_string(),
            author: a.author_name.trim().to_string(),
            author_id: a.author_id.clone(),
            description: a.description.trim().to_string(),
            thumbnail,
            platforms,
            performance,
            source: "VRChat".into(), // i18n: not shown (a source's name)
            created: a.created_at.clone(),
            updated: a.updated_at.clone(),
            tags: a.tags.iter().take(64).cloned().collect(),
            styles,
            impostor,
        })
    }
}

/// Days since 1970-01-01 of an ISO 8601 date (`2026-11-30T08:10:43Z`: its date alone).
pub fn days(iso: &str) -> Option<i64> {
    let date = iso.get(..10)?;
    let mut parts = date.split('-');
    let (y, m, d): (i64, i64, i64) = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    // Howard Hinnant's days_from_civil.
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146097 + doe - 719468)
}

/// Today, in [`days`].
pub fn today() -> i64 {
    (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()) / 86400) as i64
}

/// Who made an avatar, as the person picked them (a maker's name on a card or in the details).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Author {
    /// `usr_…`, when known.
    pub id: String,
    pub name: String,
}

impl Author {
    /// Whether `a` is theirs: by id when both are known, else by name (as written, case aside).
    pub fn made(&self, a: &PublicAvatar) -> bool {
        if !self.id.is_empty() && !a.author_id.is_empty() {
            return self.id == a.author_id;
        }
        !self.name.trim().is_empty() && self.name.trim().eq_ignore_ascii_case(a.author.trim())
    }
}

/// The order the lists are shown in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Sort {
    /// As each source listed them (VRChat's featured order, the favourites' order, the databases' relevance).
    #[default]
    Listed,
    Name,
    /// Last uploaded first.
    Updated,
    /// Newest first.
    Created,
}

impl Sort {
    pub const ALL: [Sort; 4] = [Sort::Listed, Sort::Name, Sort::Updated, Sort::Created];
}

/// What the person keeps the gallery to. Every list is kept to it alike.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Filters {
    /// Each platform chosen needs a build (none chosen: any).
    pub platforms: Platforms,
    /// Ranked this well or better on each platform chosen (PC when none); an unranked one does not stay.
    pub at_least: Option<Rank>,
    /// Uploaded within this many days (an avatar whose date is unknown does not stay).
    pub updated_within: Option<u32>,
    /// This style, primary or secondary (as VRChat names it).
    pub style: Option<String>,
    /// Has an impostor (VRChat's stand-in for far away or blocked avatars).
    pub impostor: bool,
    /// Made by them.
    pub author: Option<Author>,
    pub sort: Sort,
}

impl Filters {
    /// Whether `a` stays, `today` being [`today`]'s.
    pub fn keeps(&self, a: &PublicAvatar, today: i64) -> bool {
        let chosen: Vec<Platform> = Platform::ALL.into_iter().filter(|p| self.platforms.has(*p)).collect();
        if chosen.iter().any(|p| !a.platforms.has(*p)) {
            return false;
        }
        if let Some(least) = self.at_least {
            let on = if chosen.is_empty() { vec![Platform::Pc] } else { chosen };
            if !on.iter().all(|p| a.performance.of(*p).is_some_and(|r| r <= least)) {
                return false;
            }
        }
        if let Some(within) = self.updated_within {
            if !days(&a.updated).is_some_and(|d| today - d <= within as i64) {
                return false;
            }
        }
        if let Some(style) = &self.style {
            if !a.styles.iter().any(|s| s.eq_ignore_ascii_case(style)) {
                return false;
            }
        }
        if self.impostor && !a.impostor {
            return false;
        }
        self.author.as_ref().is_none_or(|author| author.made(a))
    }

    /// `list` in the order chosen (a stable sort: ties keep the sources' order).
    pub fn sort(&self, list: &mut [PublicAvatar]) {
        match self.sort {
            Sort::Listed => {}
            Sort::Name => list.sort_by_cached_key(|a| a.name.to_lowercase()),
            Sort::Updated => list.sort_by_key(|a| std::cmp::Reverse(days(&a.updated).unwrap_or(i64::MIN))),
            Sort::Created => list.sort_by_key(|a| std::cmp::Reverse(days(&a.created).unwrap_or(i64::MIN))),
        }
    }

    /// How many filters are set (the sort aside).
    pub fn set(&self) -> usize {
        [self.platforms.known(), self.at_least.is_some(), self.updated_within.is_some(), self.style.is_some(), self.impostor, self.author.is_some()].iter().filter(|b| **b).count()
    }
}

/// How a database answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// avtr.icu's own: `search`, `limit`, `offset`; a bare list of its documents.
    Icu,
    /// The format VRCX defined and most databases speak: `search`, `n`; a bare list, no pages.
    Vrcx,
}

/// What a database asks of a client before it may be asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Needs {
    /// A contact in the User-Agent.
    Contact,
    /// A contact, and its operator's agreement.
    Agreement,
}

/// A database.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Provider {
    pub id: &'static str,
    pub name: &'static str,
    pub site: &'static str,
    base: &'static str,
    kind: Kind,
    pub needs: Needs,
}

pub const AVTR_ICU: Provider = Provider { id: "avtr-icu", name: "avtr.icu", site: "https://avtr.icu", base: "https://avtr.icu/search", kind: Kind::Icu, needs: Needs::Contact };
pub const AVTRDB: Provider = Provider { id: "avtrdb", name: "avtrDB", site: "https://avtrdb.com", base: "https://api.avtrdb.com/v3/avatar/search/vrcx", kind: Kind::Vrcx, needs: Needs::Agreement };
/// Every database, in the order their answers are listed (an avatar both have shows once, from the first).
pub const PROVIDERS: [Provider; 2] = [AVTR_ICU, AVTRDB];

impl Provider {
    /// The address of `query`'s `page`.
    pub fn url(&self, query: &str, page: usize) -> String {
        let q = encode(query);
        match self.kind {
            Kind::Icu => format!("{}?search={q}&limit={PAGE}&offset={}", self.base, page * PAGE),
            Kind::Vrcx => format!("{}?search={q}&n={PAGE}", self.base),
        }
    }

    /// The address of the avatars of the maker `author` (`usr_…`), page `page` (avtr.icu's SDK and VRCX's protocol both
    /// take `authorId`).
    pub fn author_url(&self, author: &str, page: usize) -> String {
        let a = encode(author);
        match self.kind {
            Kind::Icu => format!("{}?authorId={a}&limit={PAGE}&offset={}", self.base, page * PAGE),
            Kind::Vrcx => format!("{}?authorId={a}&n={PAGE}", self.base),
        }
    }

    /// Whether it has pages past the first.
    fn paged(&self) -> bool {
        self.kind == Kind::Icu
    }
}

/// Why a database is not asked, or what it said.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Said {
    /// It answered, with this many avatars kept.
    Answered(usize),
    /// No contact is built into this app.
    NoContact,
    /// Its operator has not agreed to this app's use.
    NotAgreed,
    /// Its rate limit: asked again in this many seconds.
    Busy { seconds: u64 },
    /// It refused this app (403): not asked again in this run.
    Refused,
    /// It could not be reached or answered something else.
    Failed(String),
}

/// A database's part of an answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    pub id: String,
    pub name: String,
    pub said: Said,
}

/// A page of a search: the avatars (each once), whether a next page may hold more, what each database said.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    pub avatars: Vec<PublicAvatar>,
    pub more: bool,
    pub sources: Vec<Source>,
}

impl Found {
    /// Some database could be asked (one that answered, or is only held for now).
    pub fn searchable(&self) -> bool {
        self.sources.iter().any(|s| matches!(s.said, Said::Answered(_) | Said::Busy { .. } | Said::Failed(_)))
    }
}

/// An HTTP answer: its status, how long a rate limit asks to wait (seconds), its body.
pub struct Answer {
    pub status: u16,
    pub retry_after: Option<u64>,
    pub body: Vec<u8>,
}

/// How the searcher reaches the databases (the network, or recorded answers in tests).
pub trait Transport: Send + Sync {
    fn get(&self, url: &str, user_agent: &str) -> Result<Answer, String>;
}

/// Over https, at most 4 MB, 15 s. It sends no Orbiters credential (only the words searched, to the databases above), and
/// still has the origin guard every client of the app has, so that none ever could.
pub struct Https(ureq::Agent);

impl Default for Https {
    fn default() -> Self {
        let agent = ureq::Agent::config_builder()
            .middleware(crate::origin::guard)
            .tls_config(crate::http_tls())
            .https_only(true)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(15)))
            .max_redirects(0)
            .build()
            .new_agent();
        Self(agent)
    }
}

impl Transport for Https {
    fn get(&self, url: &str, user_agent: &str) -> Result<Answer, String> {
        let response = self.0.get(url).header("User-Agent", user_agent).header("Accept", "application/json").call().map_err(|e| e.to_string())?;
        let status = response.status().as_u16();
        let retry_after = response.headers().get("Retry-After").and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<u64>().ok());
        let body = response.into_body().with_config().limit(4 << 20).read_to_vec().map_err(|e| e.to_string())?;
        Ok(Answer { status, retry_after, body })
    }
}

/// The databases, asked politely and remembered for a while. One for the app (the service holds it).
pub struct Searcher {
    transport: Arc<dyn Transport>,
    contact: Option<String>,
    agreed: bool,
    kept: HashMap<(&'static str, String, usize), (Instant, Vec<PublicAvatar>, bool)>,
    last: HashMap<&'static str, Instant>,
    held: HashMap<&'static str, Instant>,
    refused: HashSet<&'static str>,
    hidden: HashSet<String>,
}

impl Default for Searcher {
    fn default() -> Self {
        Self::new(Arc::new(Https::default()), contact().map(str::to_string), AGREED_AVTRDB)
    }
}

impl Searcher {
    pub fn new(transport: Arc<dyn Transport>, contact: Option<String>, agreed: bool) -> Self {
        Self { transport, contact: contact.filter(|c| contact_ok(c)), agreed, kept: HashMap::new(), last: HashMap::new(), held: HashMap::new(), refused: HashSet::new(), hidden: HashSet::new() }
    }

    /// Some database may be asked by this app.
    pub fn connected(&self) -> bool {
        PROVIDERS.iter().any(|p| self.off(p).is_none())
    }

    /// Why `p` is never asked by this app, if it is not.
    fn off(&self, p: &Provider) -> Option<Said> {
        if self.contact.is_none() {
            return Some(Said::NoContact);
        }
        (p.needs == Needs::Agreement && !self.agreed).then_some(Said::NotAgreed)
    }

    /// VRChat said `id` is not public (or not there): left out of every answer from now on.
    pub fn hide(&mut self, id: &str) {
        self.hidden.insert(id.to_string());
    }

    pub fn hidden(&self, id: &str) -> bool {
        self.hidden.contains(id)
    }

    /// The words searched as they are sent: trimmed, spaces made one, at most [`QUERY_MAX`] characters.
    pub fn query(words: &str) -> String {
        words.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(QUERY_MAX).collect()
    }

    /// Page `page` of `words` from every database this app may ask. Fewer than [`QUERY_MIN`] characters asks nothing.
    pub fn search(&mut self, words: &str, page: usize) -> Found {
        let query = Self::query(words);
        if query.chars().count() < QUERY_MIN {
            return Found::default();
        }
        self.ask_all(&query, page, false)
    }

    /// Page `page` of the avatars of the maker `author` (`usr_…`) from every database this app may ask.
    pub fn by_author(&mut self, author: &str, page: usize) -> Found {
        if !(author.starts_with("usr_") && author.len() <= 64 && author.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')) {
            return Found::default();
        }
        self.ask_all(author, page, true)
    }

    fn ask_all(&mut self, query: &str, page: usize, author: bool) -> Found {
        let query = query.to_string();
        let mut found = Found::default();
        let mut seen = HashSet::new();
        for p in PROVIDERS {
            let said = match self.off(&p) {
                Some(off) => off,
                None if page > 0 && !p.paged() => continue,
                None => match self.ask(&p, &query, page, author) {
                    Ok((avatars, more)) => {
                        let mut kept = 0;
                        for a in avatars {
                            if !self.hidden.contains(&a.id) && seen.insert(a.id.clone()) {
                                found.avatars.push(a);
                                kept += 1;
                            }
                        }
                        found.more |= more;
                        Said::Answered(kept)
                    }
                    Err(said) => said,
                },
            };
            found.sources.push(Source { id: p.id.into(), name: p.name.into(), said });
        }
        found
    }

    /// One database's page: kept, or asked (paced, its rate limit and refusal held).
    fn ask(&mut self, p: &Provider, query: &str, page: usize, author: bool) -> Result<(Vec<PublicAvatar>, bool), Said> {
        let key = (p.id, format!("{}{}", if author { "author:" } else { "" }, query.to_lowercase()), page);
        if let Some((at, avatars, more)) = self.kept.get(&key) {
            if at.elapsed() < KEEP {
                return Ok((avatars.clone(), *more));
            }
        }
        if self.refused.contains(p.id) {
            return Err(Said::Refused);
        }
        if let Some(until) = self.held.get(p.id) {
            let now = Instant::now();
            if *until > now {
                return Err(Said::Busy { seconds: (*until - now).as_secs().max(1) });
            }
        }
        if let Some(last) = self.last.get(p.id) {
            let since = last.elapsed();
            if since < PACE {
                std::thread::sleep(PACE - since);
            }
        }
        self.last.insert(p.id, Instant::now());
        let contact = self.contact.clone().unwrap_or_default();
        let url = if author { p.author_url(query, page) } else { p.url(query, page) };
        let answer = self.transport.get(&url, &user_agent(&contact)).map_err(Said::Failed)?;
        match answer.status {
            200..=299 => {}
            429 => {
                let wait = answer.retry_after.map(Duration::from_secs).unwrap_or(BACK_OFF).min(Duration::from_secs(3600));
                self.held.insert(p.id, Instant::now() + wait);
                return Err(Said::Busy { seconds: wait.as_secs().max(1) });
            }
            401 | 403 => {
                self.refused.insert(p.id);
                return Err(Said::Refused);
            }
            status => return Err(Said::Failed(format!("HTTP {status}"))),
        }
        let (avatars, held) = parse(p, &answer.body).ok_or_else(|| Said::Failed("unreadable answer".into()))?; // i18n: not shown (a database's state, said in its words by the page)
        let more = p.paged() && held >= PAGE;
        if self.kept.len() >= KEPT {
            self.kept.retain(|_, (at, _, _)| at.elapsed() < KEEP);
            if self.kept.len() >= KEPT {
                self.kept.clear();
            }
        }
        self.kept.insert(key, (Instant::now(), avatars.clone(), more));
        Ok((avatars, more))
    }
}

/// A database's answer: the avatars kept, and how many it held.
fn parse(p: &Provider, body: &[u8]) -> Option<(Vec<PublicAvatar>, usize)> {
    let list: Vec<serde_json::Value> = serde_json::from_slice(body).ok()?;
    let held = list.len();
    let avatars = list.iter().filter_map(|v| avatar(p, v)).collect();
    Some((avatars, held))
}

/// Content VRChat's own tags mark as for adults: never listed.
fn adult(tags: &[String]) -> bool {
    tags.iter().any(|t| matches!(t.to_ascii_lowercase().as_str(), "content_sex" | "content_adult" | "sexual" | "adult" | "nsfw" | "explicit"))
}

/// One of a database's documents, if it is one the gallery may show.
fn avatar(p: &Provider, v: &serde_json::Value) -> Option<PublicAvatar> {
    let text = |key: &str| v.get(key).and_then(|x| x.as_str()).unwrap_or_default().trim().to_string();
    let id = text("id");
    if !is_avatar_id(&id) {
        return None;
    }
    let status = text("releaseStatus");
    if !status.is_empty() && status != "public" {
        return None;
    }
    if v.get("explicit").and_then(|x| x.as_bool()) == Some(true) || v.get("searchable").and_then(|x| x.as_bool()) == Some(false) {
        return None;
    }
    let tags: Vec<String> = v.get("tags").and_then(|t| t.as_array()).map(|t| t.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
    if adult(&tags) {
        return None;
    }
    let name = text("name");
    if name.is_empty() {
        return None;
    }
    let thumbnail = ["thumbnailImageUrl", "imageUrl"].iter().map(|k| text(k)).find(|u| vrchat_picture(u)).unwrap_or_default();
    let mut platforms = Platforms::default();
    for name in v.get("platforms").and_then(|x| x.as_array()).into_iter().flatten().filter_map(|x| x.as_str()) {
        if let Some(platform) = Platform::parse(name) {
            platforms.add(platform);
        }
    }
    let mut performance = Performance::default();
    // avtr.icu's `performanceRating` by VRChat's platform names; avtrDB's `performance` as `pc_rating`, `android_rating`, `ios_rating`.
    for (key, names) in [("performanceRating", ["standalonewindows", "android", "ios"]), ("performance", ["pc_rating", "android_rating", "ios_rating"])] {
        let Some(ranks) = v.get(key).and_then(|x| x.as_object()) else { continue };
        for (platform, name) in Platform::ALL.into_iter().zip(names) {
            if let Some(rank) = ranks.get(name).and_then(|x| x.as_str()).and_then(Rank::parse) {
                performance.set(platform, Some(rank));
                platforms.add(platform);
            }
        }
    }
    let description: String = text("description").chars().take(600).collect();
    let date = |keys: &[&str]| keys.iter().map(|k| text(k)).find(|d| days(d).is_some()).unwrap_or_default();
    let mut styles = Vec::new();
    if let Some(o) = v.get("styles").and_then(|x| x.as_object()) {
        for key in ["primary", "secondary"] {
            if let Some(style) = o.get(key).and_then(|x| x.as_str()).map(str::trim).filter(|s| !s.is_empty()) {
                styles.push(style.chars().take(40).collect());
            }
        }
    }
    let impostor = v.get("hasImposters").and_then(|x| x.as_bool()).unwrap_or(false) || v.pointer("/performance/has_impostor").and_then(|x| x.as_bool()).unwrap_or(false);
    Some(PublicAvatar {
        id,
        name: name.chars().take(120).collect(),
        author: text("authorName").chars().take(80).collect(),
        author_id: Some(text("authorId")).filter(|a| a.starts_with("usr_") && a.len() <= 64).unwrap_or_default(),
        description,
        thumbnail,
        platforms,
        performance,
        source: p.name.into(),
        created: date(&["created_at", "createdAt"]),
        updated: date(&["updated_at", "updatedAt"]),
        tags: tags.into_iter().take(64).map(|t| t.chars().take(60).collect()).collect(),
        styles,
        impostor,
    })
}

/// `words` for an address's query.
fn encode(words: &str) -> String {
    let mut out = String::new();
    for b in words.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Everything VRChat says of one avatar (`GET /avatars/{id}`, community spec `Avatar`), for the side pane: who made it and
/// when, its upload count, its release status, its tags (VRChat's content tags apart), its styles, its credits, whether
/// VRChat features it, its marketplace listing, and each build (platform, rank, Unity's version, variant, upload, impostor,
/// and, once asked of `/analysis`, its download and unpacked sizes and a few counts). All of it was written by its maker or
/// by VRChat: shown, never acted on.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Details {
    pub avatar: PublicAvatar,
    pub version: u64,
    pub release_status: String,
    pub acknowledgements: String,
    pub featured: bool,
    /// `content_…` tags (what VRChat's content gating reads), the others apart.
    pub content_tags: Vec<String>,
    pub other_tags: Vec<String>,
    /// Primary, secondary, then the supplementary styles.
    pub styles: Vec<String>,
    pub listing: Option<Listing>,
    pub builds: Vec<Build>,
}

/// An avatar's marketplace listing, as VRChat says it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Listing {
    pub product: String,
    pub lowest_price: Option<i64>,
    pub highest_price: Option<i64>,
    pub since: String,
}

/// One build of an avatar.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Build {
    pub platform: Option<Platform>,
    pub rank: Option<Rank>,
    pub unity_version: String,
    /// `standard`, `impostor`, `security`…
    pub variant: String,
    pub asset_version: u64,
    pub uploaded: String,
    pub impostor: bool,
    /// Its file (`file_…`, version), for its sizes.
    pub file: Option<(String, u64)>,
    /// Download and unpacked sizes in bytes, polygons, materials, PhysBones: once `/analysis` said them.
    pub size: Option<u64>,
    pub unpacked: Option<u64>,
    pub polygons: Option<u64>,
    pub materials: Option<u64>,
    pub physbones: Option<u64>,
}

impl Details {
    /// VRChat's record of a public avatar; none for one that is not public.
    pub fn from_vrchat(a: &crate::vrchat_api::Avatar) -> Option<Self> {
        let avatar = PublicAvatar::from_vrchat(a)?;
        let clean = |t: &str| -> String { t.trim().chars().filter(|c| !c.is_control()).take(80).collect() };
        let (content_tags, other_tags): (Vec<String>, Vec<String>) = a.tags.iter().map(|t| clean(t)).filter(|t| !t.is_empty()).take(64).partition(|t| t.starts_with("content_"));
        let mut styles: Vec<String> = avatar.styles.clone();
        for t in a.styles.supplementary.iter().map(|t| clean(t)).take(12) {
            if !t.is_empty() && !styles.contains(&t) {
                styles.push(t);
            }
        }
        let listing = (!a.product_id.trim().is_empty()).then(|| Listing { product: clean(&a.product_id), lowest_price: a.lowest_price, highest_price: a.highest_price, since: a.listing_date.clone() });
        let mut builds: Vec<Build> = a
            .unity_packages
            .iter()
            .take(24)
            .map(|p| Build {
                platform: Platform::parse(&p.platform),
                rank: p.performance_rating.as_deref().and_then(Rank::parse).or_else(|| Platform::parse(&p.platform).and_then(|pl| avatar.performance.of(pl))),
                unity_version: clean(&p.unity_version),
                variant: clean(p.variant.as_deref().unwrap_or("standard")),
                asset_version: p.asset_version,
                uploaded: p.created_at.clone().unwrap_or_default(),
                impostor: p.variant.as_deref() == Some("impostor") || p.impostorizer_version.as_deref().is_some_and(|v| !v.is_empty()),
                file: p.file(),
                ..Build::default()
            })
            .collect();
        // Platforms in a steady order (PC, Android, iOS), each one's newest first.
        builds.sort_by_key(|b| (b.platform.map_or(9, |p| p as u8), std::cmp::Reverse(b.asset_version)));
        Some(Self {
            avatar,
            version: a.version,
            release_status: a.release_status.clone(),
            acknowledgements: a.acknowledgements.trim().chars().take(600).collect(),
            featured: a.featured,
            content_tags,
            other_tags,
            styles,
            listing,
            builds,
        })
    }

    /// The newest build of each platform: the ones worn today (older uploads stay in VRChat's record).
    pub fn current(&self) -> Vec<&Build> {
        let mut seen = Vec::new();
        self.builds.iter().filter(|b| b.variant != "security" && !seen.contains(&(b.platform, b.variant.clone())) && { seen.push((b.platform, b.variant.clone())); true }).collect()
    }

    /// What `/analysis` said of build `i`'s file.
    pub fn measured(&mut self, i: usize, a: &crate::vrchat_api::FileAnalysis) {
        if let Some(b) = self.builds.get_mut(i) {
            b.size = (a.file_size > 0).then_some(a.file_size);
            b.unpacked = (a.uncompressed_size > 0).then_some(a.uncompressed_size);
            b.polygons = (a.avatar_stats.total_polygons > 0).then_some(a.avatar_stats.total_polygons);
            b.materials = (a.avatar_stats.material_count > 0).then_some(a.avatar_stats.material_count);
            b.physbones = Some(a.avatar_stats.phys_bone_component_count);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Recorded answers, by order; what was asked, with its User-Agent.
    struct Recorded {
        answers: Mutex<Vec<Result<Answer, String>>>,
        asked: Mutex<Vec<(String, String)>>,
    }
    impl Transport for Recorded {
        fn get(&self, url: &str, user_agent: &str) -> Result<Answer, String> {
            self.asked.lock().unwrap().push((url.to_string(), user_agent.to_string()));
            let mut answers = self.answers.lock().unwrap();
            assert!(!answers.is_empty(), "nothing more was to be asked: {url}");
            answers.remove(0)
        }
    }
    fn recorded(answers: Vec<Result<Answer, String>>) -> Arc<Recorded> {
        Arc::new(Recorded { answers: Mutex::new(answers), asked: Mutex::new(Vec::new()) })
    }
    fn ok(body: serde_json::Value) -> Result<Answer, String> {
        Ok(Answer { status: 200, retry_after: None, body: body.to_string().into_bytes() })
    }
    fn id(n: usize) -> String {
        format!("avtr_00000000-0000-4000-8000-{n:012}")
    }
    /// An avtr.icu document of the shape its SDK (AvatarDoc.cs) describes, with made-up names.
    fn icu(n: usize) -> serde_json::Value {
        serde_json::json!({
            "id": id(n), "name": format!("Paper Fox {n}"), "authorName": "Maker Of Foxes", "authorId": "usr_00000000-0000-4000-8000-000000000001",
            "description": "A fox made of paper", "imageUrl": "https://api.vrchat.cloud/api/1/file/file_x/1/file",
            "thumbnailImageUrl": "https://api.vrchat.cloud/api/1/image/file_x/1/256", "releaseStatus": "public",
            "performanceRating": {"standalonewindows": "Good", "android": "VeryPoor"}, "platforms": ["standalonewindows", "android"], "tags": ["author_tag_fox"]
        })
    }
    const CONTACT: &str = "avatars@example.org";

    #[test]
    fn nothing_is_asked_without_a_contact_or_an_agreement() {
        let t = recorded(vec![]);
        let mut s = Searcher::new(t.clone(), None, true);
        let found = s.search("fox", 0);
        assert!(found.avatars.is_empty() && !found.searchable() && !s.connected());
        assert!(found.sources.iter().all(|x| x.said == Said::NoContact));
        // A contact that is no contact at all is none.
        assert!(!Searcher::new(t.clone(), Some("orbiters.cc".into()), true).connected());
        // With a contact: avtr.icu is asked, avtrDB not before its operator agreed.
        let t = recorded(vec![ok(serde_json::json!([icu(1)]))]);
        let mut s = Searcher::new(t.clone(), Some(CONTACT.into()), false);
        let found = s.search("fox", 0);
        assert_eq!(found.sources.iter().map(|x| (x.id.as_str(), x.said.clone())).collect::<Vec<_>>(), [("avtr-icu", Said::Answered(1)), ("avtrdb", Said::NotAgreed)]);
        let asked = t.asked.lock().unwrap().clone();
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0].0, "https://avtr.icu/search?search=fox&limit=48&offset=0");
        assert_eq!(asked[0].1, format!("Orbiters-N4N0/{} (avatars@example.org)", crate::app_version()), "the app, its version and the contact: nothing of the person");
        assert!(Searcher::new(t, None, true).search("x", 0).sources.is_empty(), "one character asks nothing");
    }

    #[test]
    fn a_documents_fields_are_read_and_what_cannot_be_worn_is_left_out() {
        let mut adult = icu(3);
        adult["tags"] = serde_json::json!(["content_sex"]);
        let mut private = icu(4);
        private["releaseStatus"] = serde_json::json!("private");
        let mut elsewhere = icu(5);
        elsewhere["thumbnailImageUrl"] = serde_json::json!("https://cdn.example.com/x.webp");
        elsewhere["imageUrl"] = serde_json::json!("http://api.vrchat.cloud/insecure");
        let body = serde_json::json!([icu(1), {"id": "wrld_1", "name": "a world"}, {"id": id(2)}, adult, private, elsewhere, {"oops": true}]);
        let t = recorded(vec![ok(body)]);
        let mut s = Searcher::new(t, Some(CONTACT.into()), false);
        let found = s.search("  paper   fox ", 0);
        assert_eq!(found.avatars.len(), 2, "{:?}", found.avatars);
        let a = &found.avatars[0];
        assert_eq!((a.name.as_str(), a.author.as_str(), a.source.as_str()), ("Paper Fox 1", "Maker Of Foxes", "avtr.icu"));
        assert_eq!(a.thumbnail, "https://api.vrchat.cloud/api/1/image/file_x/1/256");
        assert_eq!(a.platforms, Platforms { pc: true, android: true, ios: false });
        assert_eq!((a.performance.pc, a.performance.android, a.performance.ios), (Some(Rank::Good), Some(Rank::VeryPoor), None));
        assert_eq!(found.avatars[1].thumbnail, "", "a picture off VRChat's hosts is never fetched");
        assert!(!found.more, "fewer than a page: no more");
    }

    #[test]
    fn answers_are_kept_paced_and_a_rate_limit_or_a_refusal_is_held() {
        let full: Vec<serde_json::Value> = (0..PAGE).map(icu).collect();
        let t = recorded(vec![ok(serde_json::Value::from(full)), Ok(Answer { status: 429, retry_after: Some(40), body: vec![] })]);
        let mut s = Searcher::new(t.clone(), Some(CONTACT.into()), false);
        let first = s.search("fox", 0);
        assert!(first.more && first.avatars.len() == PAGE);
        assert_eq!(s.search("FOX", 0), first, "kept: nothing asked again");
        let began = Instant::now();
        let limited = s.search("fox", 1);
        assert!(began.elapsed() >= Duration::from_millis(900), "a second request to one database waits its second");
        assert!(matches!(limited.sources[0].said, Said::Busy { seconds: 40 } | Said::Busy { seconds: 39 }));
        assert!(matches!(s.search("cat", 0).sources[0].said, Said::Busy { .. }), "held: nothing asked");
        assert_eq!(t.asked.lock().unwrap()[1].0, "https://avtr.icu/search?search=fox&limit=48&offset=48");
        assert_eq!(t.asked.lock().unwrap().len(), 2);
        let t = recorded(vec![Ok(Answer { status: 403, retry_after: None, body: b"{}".to_vec() })]);
        let mut s = Searcher::new(t.clone(), Some(CONTACT.into()), false);
        assert_eq!(s.search("fox", 0).sources[0].said, Said::Refused);
        assert_eq!(s.search("cat", 0).sources[0].said, Said::Refused);
        assert_eq!(t.asked.lock().unwrap().len(), 1, "a refusal holds for the run");
        let t = recorded(vec![Err("offline".into())]);
        let found = Searcher::new(t, Some(CONTACT.into()), false).search("fox", 0);
        assert!(found.searchable() && matches!(found.sources[0].said, Said::Failed(_)));
    }

    #[test]
    fn both_databases_once_agreed_and_each_avatar_once_and_hidden_ones_never() {
        let mut db = serde_json::json!({"id": id(1), "name": "Paper Fox 1 (again)", "authorName": "M", "authorId": "usr_x", "imageUrl": "https://api.vrchat.cloud/api/1/file/file_y/3/file",
            "thumbnailImageUrl": "https://api.vrchat.cloud/api/1/image/file_y/3/256", "performance": {"pc_rating": "Excellent", "android_rating": "Good", "ios_rating": "Medium", "has_impostor": true}, "releaseStatus": "public"});
        let other = {
            db["id"] = serde_json::json!(id(9));
            db["name"] = serde_json::json!("Glass Cat");
            db.clone()
        };
        let t = recorded(vec![ok(serde_json::json!([icu(1), icu(2)])), ok(serde_json::json!([{"id": id(1), "name": "dup", "releaseStatus": "public"}, other]))]);
        let mut s = Searcher::new(t.clone(), Some(CONTACT.into()), true);
        s.hide(&id(2));
        let found = s.search("glass cat", 0);
        assert_eq!(found.avatars.iter().map(|a| a.id.clone()).collect::<Vec<_>>(), [id(1), id(9)]);
        let cat = &found.avatars[1];
        assert_eq!(cat.source, "avtrDB");
        assert_eq!(cat.platforms, Platforms { pc: true, android: true, ios: true });
        assert_eq!(cat.performance.pc, Some(Rank::Excellent));
        assert_eq!(t.asked.lock().unwrap()[1].0, "https://api.avtrdb.com/v3/avatar/search/vrcx?search=glass%20cat&n=48");
        // avtrDB has no pages: a second page asks avtr.icu alone (kept from nothing: asked).
        let t = recorded(vec![ok(serde_json::json!([]))]);
        let mut s = Searcher::new(t.clone(), Some(CONTACT.into()), true);
        assert_eq!(s.search("glass cat", 1).sources.len(), 1);
    }

    #[test]
    fn filters_keep_platforms_ranks_dates_styles_impostors_and_a_maker() {
        let today = days("2026-12-02").unwrap();
        let mut a = PublicAvatar { id: id(1), name: "A".into(), author: "Maker Of Foxes".into(), author_id: "usr_m".into(), ..Default::default() };
        assert!(Filters::default().keeps(&a, today));
        let quest = Filters { platforms: Platforms { android: true, ..Default::default() }, ..Default::default() };
        assert!(!quest.keeps(&a, today), "unknown platforms do not pass a platform filter");
        a.platforms = Platforms { pc: true, android: true, ios: false };
        assert!(quest.keeps(&a, today));
        let both = Filters { platforms: Platforms { pc: true, ios: true, ..Default::default() }, ..Default::default() };
        assert!(!both.keeps(&a, today), "every platform chosen");
        let good_quest = Filters { at_least: Some(Rank::Good), ..quest.clone() };
        assert!(!good_quest.keeps(&a, today), "unranked does not pass");
        a.performance.android = Some(Rank::Medium);
        assert!(!good_quest.keeps(&a, today));
        a.performance.android = Some(Rank::Excellent);
        assert!(good_quest.keeps(&a, today));
        a.performance.pc = Some(Rank::Poor);
        assert!(!Filters { at_least: Some(Rank::Medium), ..Default::default() }.keeps(&a, today), "no platform: PC's rank");
        let recent = Filters { updated_within: Some(30), ..Default::default() };
        assert!(!recent.keeps(&a, today), "no date: not recent");
        a.updated = "2026-11-20T10:00:00.000Z".into();
        assert!(recent.keeps(&a, today));
        a.updated = "2025-01-01T00:00:00Z".into();
        assert!(!recent.keeps(&a, today));
        let furry = Filters { style: Some("furry".into()), ..Default::default() };
        assert!(!furry.keeps(&a, today));
        a.styles = vec!["Anime".into(), "Furry".into()];
        assert!(furry.keeps(&a, today));
        assert!(!Filters { impostor: true, ..Default::default() }.keeps(&a, today));
        let by = |id: &str, name: &str| Filters { author: Some(Author { id: id.into(), name: name.into() }), ..Default::default() };
        assert!(by("usr_m", "").keeps(&a, today) && !by("usr_other", "Maker Of Foxes").keeps(&a, today), "by id when both are known");
        a.author_id.clear();
        assert!(by("usr_m", "maker of foxes").keeps(&a, today), "else by name");
        assert_eq!(by("usr_m", "x").set(), 1);
        assert_eq!(Rank::parse("Very Poor"), Some(Rank::VeryPoor));
        assert_eq!(Platform::parse("standalonewindows"), Some(Platform::Pc));
    }

    #[test]
    fn dates_and_sorting() {
        assert_eq!(days("1970-01-01"), Some(0));
        assert_eq!(days("2000-03-01T00:00:00Z"), Some(11017));
        assert_eq!(days("not a date"), None);
        let mk = |n: usize, name: &str, updated: &str, created: &str| PublicAvatar { id: id(n), name: name.into(), updated: updated.into(), created: created.into(), ..Default::default() };
        let list = vec![mk(1, "b", "2026-01-01", "2020-01-01"), mk(2, "A", "", "2024-01-01"), mk(3, "c", "2026-06-01", "")];
        let order = |sort: Sort| {
            let mut l = list.clone();
            Filters { sort, ..Default::default() }.sort(&mut l);
            l.iter().map(|a| a.name.clone()).collect::<Vec<_>>()
        };
        assert_eq!(order(Sort::Listed), ["b", "A", "c"]);
        assert_eq!(order(Sort::Name), ["A", "b", "c"]);
        assert_eq!(order(Sort::Updated), ["c", "b", "A"], "undated last");
        assert_eq!(order(Sort::Created), ["A", "b", "c"]);
    }

    #[test]
    fn a_makers_avatars_are_asked_by_their_id_only() {
        let t = recorded(vec![ok(serde_json::json!([icu(1)]))]);
        let mut s = Searcher::new(t.clone(), Some(CONTACT.into()), false);
        assert!(s.by_author("Maker Of Foxes", 0).sources.is_empty(), "a name is never sent as a maker's id");
        assert_eq!(s.by_author("usr_00000000-0000-4000-8000-000000000001", 0).avatars.len(), 1);
        assert_eq!(t.asked.lock().unwrap()[0].0, "https://avtr.icu/search?authorId=usr_00000000-0000-4000-8000-000000000001&limit=48&offset=0");
        assert_eq!(AVTRDB.author_url("usr_x", 0), "https://api.avtrdb.com/v3/avatar/search/vrcx?authorId=usr_x&n=48");
        assert!(Searcher::new(recorded(vec![]), None, true).by_author("usr_x", 0).sources.iter().all(|x| x.said == Said::NoContact), "switched off: nothing asked");
    }

    #[test]
    fn vrchats_record_gives_the_details() {
        let v: crate::vrchat_api::Avatar = serde_json::from_value(serde_json::json!({
            "id": id(7), "name": "Neon Fox", "authorName": "Pixel Tailor", "authorId": "usr_p", "description": "A fox", "releaseStatus": "public",
            "thumbnailImageUrl": "https://api.vrchat.cloud/api/1/image/file_z/1/256", "imageUrl": "", "version": 12, "featured": false,
            "created_at": "2024-03-25T20:51:21.769Z", "updated_at": "2026-11-30T08:10:43.543Z", "acknowledgements": null,
            "tags": ["content_horror", "author_tag_fox", "admin_approved"], "styles": {"primary": "Furry", "secondary": null, "supplementary": ["Cute", "Furry"]},
            "productId": "prod_x", "lowestPrice": 400, "highestPrice": 400, "listingDate": "2026-01-02",
            "unityPackages": [
                {"platform": "standalonewindows", "performanceRating": "Good", "unityVersion": "2022.3.22f1", "variant": "standard", "assetVersion": 4, "created_at": "2026-11-30T08:00:00Z", "assetUrl": "https://api.vrchat.cloud/api/1/file/file_aaaa-1/7/file"},
                {"platform": "standalonewindows", "unityVersion": "2022.3.6f1", "variant": "standard", "assetVersion": 3},
                {"platform": "android", "performanceRating": "Poor", "unityVersion": "2022.3.22f1", "variant": "impostor", "impostorizerVersion": "0.17.0", "assetVersion": 2, "assetUrl": "https://evil.example/file/file_bbbb/2/file"},
                {"platform": "android", "unityVersion": "2022.3.22f1", "variant": "security", "assetVersion": 1}
            ]
        }))
        .unwrap();
        let mut d = Details::from_vrchat(&v).unwrap();
        assert_eq!((d.version, d.release_status.as_str(), d.featured), (12, "public", false));
        assert_eq!(d.content_tags, ["content_horror"]);
        assert_eq!(d.other_tags, ["author_tag_fox", "admin_approved"]);
        assert_eq!(d.styles, ["Furry", "Cute"]);
        assert_eq!(d.listing.as_ref().map(|l| (l.product.as_str(), l.lowest_price)), Some(("prod_x", Some(400))));
        assert!(d.avatar.impostor && d.acknowledgements.is_empty());
        let current = d.current();
        assert_eq!(current.iter().map(|b| (b.platform, b.variant.as_str(), b.asset_version)).collect::<Vec<_>>(), [(Some(Platform::Pc), "standard", 4), (Some(Platform::Android), "impostor", 2)], "the newest of each, no security build");
        assert_eq!(d.builds[0].file, Some(("file_aaaa-1".into(), 7)));
        assert_eq!(d.builds[2].file, None, "a file elsewhere than VRChat's is never asked about");
        assert_eq!(d.builds[0].rank, Some(Rank::Good));
        d.measured(0, &crate::vrchat_api::FileAnalysis { file_size: 12_400_000, uncompressed_size: 40_000_000, avatar_stats: crate::vrchat_api::AvatarStats { total_polygons: 69_000, material_count: 8, phys_bone_component_count: 12, bone_count: 90 } });
        assert_eq!((d.builds[0].size, d.builds[0].polygons, d.builds[0].physbones), (Some(12_400_000), Some(69_000), Some(12)));
        let mut private = v.clone();
        private.release_status = "private".into();
        assert!(Details::from_vrchat(&private).is_none());
        assert_eq!(crate::vrchat_api::UnityPackage { asset_url: Some("https://api.vrchat.cloud/api/1/file/file_x/notanumber/file".into()), ..Default::default() }.file(), None);
    }

    #[test]
    fn a_vrchat_avatar_becomes_a_public_avatar_only_when_public() {
        let mut v: crate::vrchat_api::Avatar = serde_json::from_value(serde_json::json!({
            "id": id(7), "name": " Neon Fox ", "authorName": "Someone", "authorId": "usr_a", "description": "d", "releaseStatus": "public",
            "thumbnailImageUrl": "https://api.vrchat.cloud/api/1/image/file_z/1/256", "imageUrl": "",
            "unityPackages": [{"platform": "standalonewindows", "performanceRating": "Good"}, {"platform": "android"}],
            "performance": {"standalonewindows": "Good", "android": "Poor", "ios": "None"}
        }))
        .unwrap();
        let a = PublicAvatar::from_vrchat(&v).unwrap();
        assert_eq!((a.name.as_str(), a.author.as_str(), a.source.as_str()), ("Neon Fox", "Someone", "VRChat"));
        assert_eq!(a.platforms, Platforms { pc: true, android: true, ios: false });
        assert_eq!((a.performance.pc, a.performance.android), (Some(Rank::Good), Some(Rank::Poor)));
        v.release_status = "private".into();
        assert!(PublicAvatar::from_vrchat(&v).is_none());
    }

    #[test]
    fn contacts_and_words_are_sent_as_they_should_be() {
        assert!(contact_ok("avatars@orbiters.example") && contact_ok("discord:orbiters"));
        assert!(!contact_ok("") && !contact_ok("https://orbiters.cc") && !contact_ok("a@b.c (x)") && !contact_ok("a@b.c\nX: y"));
        assert_eq!(Searcher::query(&"x".repeat(100)).len(), QUERY_MAX);
        assert_eq!(encode("é & ?"), "%C3%A9%20%26%20%3F");
    }
}
