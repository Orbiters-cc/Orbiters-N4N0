//! Capture sharing contract (`contracts/Docs/capture-sharing.md`). No VRChat credentials or messages.
use crate::account::{Api, ApiError};
use orbiters_i18n::{mark, tr};
use serde::{Deserialize, Serialize};

/// Shown as it is where a window shows it; `tr(EXPLICIT_WARNING)` gives it in the language now.
pub const EXPLICIT_WARNING: &str = mark("Any explicit content shared publicly will be reported to the VRChat staff.");

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Capture,
    Picture,
}
impl Kind {
    pub fn path(self) -> &'static str {
        match self {
            Self::Capture => "capture",
            Self::Picture => "picture",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Person {
    pub id: u64,
    /// Empty when the member has no Orbiters name: Orbiters sends `null` (`User.username` may be unset), and an item
    /// whose owner or sharer reads as no person at all was left out of the list whole (batch 1129, H).
    #[serde(deserialize_with = "null_as_default")]
    pub name: String,
    pub avatar_url: Option<String>,
    pub vrchat_user_id: Option<String>,
}
impl Person {
    /// Their Orbiters name as shown: "Someone" when they have none.
    pub fn shown_name(&self) -> &str {
        if self.name.trim().is_empty() {
            orbiters_i18n::tr("Someone")
        } else {
            &self.name
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct World {
    pub id: String,
    pub name: String,
    pub thumbnail_url: Option<String>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Grant {
    pub id: u64,
    pub vrchat_user_id: String,
    pub display_name: Option<String>,
    pub granted_by: u64,
    pub parent_grant_id: Option<u64>,
    pub created_at: String,
    /// When the recipient's own app or the website first listed it to them (contracts `Docs/capture-sharing.md`,
    /// Delivery): `Some(None)` not yet, `None` from a server that does not say (the field absent).
    #[serde(deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub delivered_at: Option<Option<String>>,
    /// When they first opened it, the same way.
    #[serde(deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub seen_at: Option<Option<String>>,
}

/// A field that may be absent (`None`, with `default`) or `null` (`Some(None)`).
fn present<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<Option<T>>, D::Error> {
    Ok(Some(Option::deserialize(d)?))
}

/// Where a share to one person stands, as its granter sees it. Whether a VRChat account belongs to an Orbiters member is
/// never said: "sent" is the same for everyone until their own app or the website listed it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    /// Shared: not listed to them yet.
    Sent,
    /// Listed to them.
    Delivered,
    /// Opened.
    Seen,
    /// A server that does not say.
    Unknown,
}

impl Grant {
    pub fn delivery(&self) -> Delivery {
        match (&self.delivered_at, &self.seen_at) {
            (_, Some(Some(_))) => Delivery::Seen,
            (Some(Some(_)), _) => Delivery::Delivered,
            (Some(None), _) => Delivery::Sent,
            (None, _) => Delivery::Unknown,
        }
    }
}

/// What is shared with the member (`GET /captures/shared/status`): whether a VRChat account is linked to them at all, the
/// newest grant they hold, and how many they have not opened.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SharedStatus {
    pub linked: bool,
    pub vrchat_user_ids: Vec<String>,
    pub latest: Option<SharedLatest>,
    pub unseen: u32,
    /// The same of the automations, where Orbiters answers both at once (`include=automation`); none from an older one.
    pub automation: Option<crate::automations_shared::Status>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SharedLatest {
    pub grant_id: u64,
    #[serde(rename = "type")]
    pub kind: Kind,
    pub id: u64,
    pub at: String,
    pub from: Option<Sender>,
    pub world: Option<WorldRef>,
}

/// Who shared it (their Orbiters name may be unset).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Sender {
    pub id: u64,
    pub name: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WorldRef {
    pub id: String,
    pub name: String,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Capture {
    pub splat_count: u64,
    pub preview_url: String,
    pub sky_url: Option<String>,
    /// Its picture (its 3D view) when the server has one (contracts `Docs/capture-sharing.md`, Capture picture).
    #[serde(default)]
    pub picture_url: Option<String>,
    pub view: serde_json::Value,
    pub vrchat_slot: Option<u32>,
    /// Its files' revision: 1 as uploaded, one more each time its owner replaced them after editing its splats
    /// (contracts `Docs/capture-sharing.md`, Updating a capture); 0 from a server that does not say ([`Capture::revision`]).
    #[serde(default)]
    pub revision: u64,
    /// When its files were last replaced (none until then).
    #[serde(default)]
    pub revised_at: Option<String>,
}
impl Capture {
    /// Its files' revision (a server listing none has only the files as uploaded: 1).
    pub fn revision(&self) -> u64 {
        self.revision.max(1)
    }
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Picture {
    pub url: String,
    pub thumbnail_url: String,
    pub width: u32,
    pub height: u32,
}
/// Read leniently (a field a server leaves out gets its default); in a list, an item of a kind this build does not
/// know, or without its id, is left out alone ([`Feed`]).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Item {
    #[serde(rename = "type")]
    pub kind: Kind,
    pub id: u64,
    pub world: World,
    pub owner: Person,
    pub from: Option<Person>,
    pub taken_at: Option<String>,
    pub instance_id: Option<String>,
    pub source_key: Option<String>,
    pub created_at: String,
    pub public: bool,
    #[serde(default)]
    pub grants: Vec<Grant>,
    pub mine: bool,
    pub can_share: bool,
    pub explicit: bool,
    #[serde(default)]
    pub explicit_reasons: Vec<String>,
    /// An official preview: a capture shared by the world's own VRChat author (contracts' Docs/capture-sharing.md).
    #[serde(default)]
    pub official: bool,
    pub hidden: Option<serde_json::Value>,
    pub capture: Option<Capture>,
    pub picture: Option<Picture>,
}
impl Item {
    pub fn key(&self) -> (Kind, u64) {
        (self.kind, self.id)
    }
    pub fn date(&self) -> &str {
        self.taken_at.as_deref().unwrap_or(&self.created_at)
    }
    /// Immediate local revoke. Keep a saved copy until the server reconciles the operation.
    pub fn revoke(&mut self, request: &Unshare) {
        if request.all || request.public {
            self.public = false;
        }
        let mut removed: Vec<u64> = self.grants.iter().filter(|g| request.all || request.recipients.contains(&g.vrchat_user_id)).map(|g| g.id).collect();
        loop {
            let before = removed.len();
            for g in &self.grants {
                if g.parent_grant_id.is_some_and(|p| removed.contains(&p)) && !removed.contains(&g.id) {
                    removed.push(g.id);
                }
            }
            if before == removed.len() {
                break;
            }
        }
        self.grants.retain(|g| !removed.contains(&g.id));
    }
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Feed {
    #[serde(default, deserialize_with = "items_that_read")]
    pub items: Vec<Item>,
    #[serde(default)]
    pub next: Option<String>,
}

/// The elements of a list that read as `T` and pass `known` (a kind this build knows, an id): one the server added
/// later, or sent without a field this build needs, costs itself, not the page.
fn list_that_reads<'de, D: serde::Deserializer<'de>, T: serde::de::DeserializeOwned>(d: D, known: fn(&serde_json::Value) -> bool) -> Result<Vec<T>, D::Error> {
    let values = Option::<Vec<serde_json::Value>>::deserialize(d)?.unwrap_or_default();
    let total = values.len();
    let out: Vec<T> = values.into_iter().filter(known).filter_map(|v| serde_json::from_value(v).ok()).collect();
    if out.len() < total {
        eprintln!("captures: {} of {total} left out (not read by this version)", total - out.len()); // i18n: not shown (a log's line)
    }
    Ok(out)
}

/// `null` reads as the type's default (serde's `default` covers only a missing field).
pub(crate) fn null_as_default<'de, D: serde::Deserializer<'de>, T: Default + Deserialize<'de>>(d: D) -> Result<T, D::Error> {
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

fn known_item(v: &serde_json::Value) -> bool {
    matches!(v.get("type").and_then(serde_json::Value::as_str), Some("capture" | "picture")) && v.get("id").is_some_and(serde_json::Value::is_u64)
}

fn known_request(v: &serde_json::Value) -> bool {
    matches!(v.get("type").and_then(serde_json::Value::as_str), Some("capture" | "picture"))
        && matches!(v.get("status").and_then(serde_json::Value::as_str), Some("pending" | "approved" | "denied" | "cancelled"))
        && v.get("id").is_some_and(serde_json::Value::is_u64)
}

fn items_that_read<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Item>, D::Error> {
    list_that_reads(d, known_item)
}

fn requests_that_read<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<ShareRequest>, D::Error> {
    list_that_reads(d, known_request)
}
impl Feed {
    /// Cursor is opaque. Deduplicate overlapping pages, and stop a repeated cursor rather than looping.
    /// The first page read again (something was shared with, or taken back from, the member), and the item announced
    /// (`announced`, read on its own: it may be dated before every page loaded, Orbiters lists by when a picture was taken).
    /// What the page covers is what it says: items of that range it no longer holds go (taken back, unlinked); beyond its
    /// last item, the list stays as it was, and so does where the next page starts. A page with no next is the whole list.
    /// The announced item is in the list afterwards, wherever it falls. In the server's order (newest first by `takenAt`,
    /// then `createdAt`, then id).
    pub fn refresh(&mut self, page: Feed, announced: Option<Item>) {
        fn newest_first(a: &Item, b: &Item) -> std::cmp::Ordering {
            b.date().cmp(a.date()).then_with(|| b.created_at.cmp(&a.created_at)).then_with(|| b.id.cmp(&a.id))
        }
        let fresh: std::collections::HashSet<(Kind, u64)> = page.items.iter().map(Item::key).collect();
        match (page.next.is_some(), page.items.last()) {
            (true, Some(last)) => {
                self.items.retain(|i| !fresh.contains(&i.key()) && newest_first(i, last) == std::cmp::Ordering::Greater);
                if self.items.is_empty() {
                    self.next = page.next.clone();
                }
            }
            _ => {
                self.items.clear();
                self.next = page.next.clone();
            }
        }
        self.items.extend(page.items);
        if let Some(item) = announced.filter(|a| !self.items.iter().any(|i| i.key() == a.key())) {
            self.items.push(item);
        }
        self.items.sort_by(newest_first);
    }
    /// `item` in the list (the one announced as shared with the member, read on its own), wherever it falls.
    pub fn include(&mut self, item: Item) {
        if !self.items.iter().any(|i| i.key() == item.key()) {
            self.items.push(item);
            self.items.sort_by(|a, b| b.date().cmp(a.date()).then_with(|| b.created_at.cmp(&a.created_at)).then_with(|| b.id.cmp(&a.id)));
        }
    }
    pub fn append(&mut self, page: Feed) {
        for item in page.items {
            if let Some(old) = self.items.iter_mut().find(|i| i.key() == item.key()) {
                *old = item;
            } else {
                self.items.push(item);
            }
        }
        self.items.sort_by(|a, b| b.date().cmp(a.date()).then_with(|| b.created_at.cmp(&a.created_at)));
        self.next = page.next.filter(|n| Some(n) != self.next.as_ref());
    }
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Recipient {
    pub vrchat_user_id: String,
    pub display_name: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Share {
    pub public: bool,
    #[serde(default)]
    pub recipients: Vec<Recipient>,
    pub acknowledge_explicit: bool,
    pub message: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Unshare {
    pub public: bool,
    pub recipients: Vec<String>,
    pub all: bool,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RequestStatus {
    #[default]
    Pending,
    Approved,
    Denied,
    Cancelled,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Member {
    pub id: u64,
    pub name: String,
    pub avatar_url: Option<String>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ShareRequest {
    pub id: u64,
    #[serde(rename = "type")]
    pub kind: Kind,
    pub item_id: u64,
    pub status: RequestStatus,
    pub public: bool,
    pub recipients: Vec<Recipient>,
    pub message: String,
    pub requester: Member,
    pub approver: Member,
    pub item: Option<Item>,
    pub created_at: String,
    pub answered_at: Option<String>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Requests {
    #[serde(default, deserialize_with = "requests_that_read")]
    pub requests: Vec<ShareRequest>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RequestAnswer {
    pub request: ShareRequest,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ItemAnswer {
    pub item: Item,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Shared {
    /// Its item as it is now; for its owner's public share, what it earned (contract `night-1119/explorer-contract.md`,
    /// section 3; none from a server that does not say, or when the points could not be read: the share stands).
    Item {
        item: Item,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        explorer: Option<crate::explorer::Outcome>,
    },
    Request { request: ShareRequest },
}
/// The most items Orbiters gives in one page: it refuses a question for more (400), it does not give fewer.
pub const PAGE: u8 = 48;

#[derive(Clone, Debug, Default)]
pub struct Query {
    pub filter: String,
    pub world_id: Option<String>,
    pub q: String,
    pub kind: Option<Kind>,
    pub cursor: Option<String>,
    pub limit: u8,
}

#[derive(Debug)]
pub struct ExplicitAcknowledgement(pub String);
impl std::fmt::Display for ExplicitAcknowledgement {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for ExplicitAcknowledgement {}

/// A replacement of a capture's files refused because they are not at the revision it named any more (contracts
/// `Docs/capture-sharing.md`, Updating a capture: 409 `revision-conflict`): replaced meanwhile, from elsewhere.
#[derive(Debug)]
pub struct RevisionConflict {
    /// The revision its files are at now.
    pub revision: u64,
    pub message: String,
}
impl std::fmt::Display for RevisionConflict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for RevisionConflict {}

/// Orbiters refused a request for coming too often (429, `backend/src/middleware/requestLimit.js`: fixed windows per scope,
/// `Retry-After` set): nothing was done, and the same request works again once `retry_after_s` have passed. Its window
/// counts refused requests too, though they never lengthen it.
#[derive(Debug)]
pub struct RateLimited {
    pub retry_after_s: u64,
    pub message: String,
}
impl std::fmt::Display for RateLimited {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for RateLimited {}

/// A first public share refused: the member made 30 in the last 24 hours (429 `explorer-daily-limit`). Nothing was
/// changed; the server's sentence in the member's language.
#[derive(Debug)]
pub struct ExplorerDailyLimit(pub String);
impl std::fmt::Display for ExplorerDailyLimit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for ExplorerDailyLimit {}

/// A `Retry-After` header's seconds (a date is not what Orbiters sends: a minute then).
pub fn retry_after_seconds(value: Option<&str>) -> u64 {
    value.and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(60).max(1)
}

/// Shared by uploads and sharing so a 409 keeps its machine-readable meaning, and a 429 its wait.
pub(crate) fn json<T: serde::de::DeserializeOwned>(response: ureq::http::Response<ureq::Body>) -> anyhow::Result<T> {
    let status = response.status().as_u16();
    let retry_after = response.headers().get("retry-after").and_then(|h| h.to_str().ok()).map(str::to_owned);
    let text = response.into_body().with_config().limit(32 * 1024 * 1024).read_to_string()?;
    if !(200..300).contains(&status) {
        let value: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
        let message = value["message"].as_str().or_else(|| value["error"].as_str()).unwrap_or(tr("Orbiters could not complete the request")).to_string();
        if status == 409 && value["code"] == "explicit-acknowledgement" {
            return Err(ExplicitAcknowledgement(message).into());
        }
        if status == 409 && value["code"] == "revision-conflict" {
            return Err(RevisionConflict { revision: value["revision"].as_u64().unwrap_or(0), message }.into());
        }
        // A member's 31st first public share in 24 hours (contract `night-1119/explorer-contract.md`): nothing changed.
        if status == 429 && value["code"] == "explorer-daily-limit" {
            return Err(ExplorerDailyLimit(message).into());
        }
        if status == 429 {
            return Err(RateLimited { retry_after_s: retry_after_seconds(retry_after.as_deref()), message }.into());
        }
        return Err(ApiError { status, message, code: value["code"].as_str().map(str::to_string) }.into());
    }
    Ok(serde_json::from_str(&text)?)
}

/// [`json`] for a request that changes something: Orbiters said it was done (2xx) but its answer does not read (a
/// newer shape): done all the same, and what it is now is asked again with `again`, rather than reporting a failure
/// that would be tried again.
///
/// `as_asked` says whether an answer shows what was asked (the item or request asked about, in the state asked for).
/// The answer is taken only when it does; when it does not read, or names something else (an empty `{"item":{}}`
/// reads as a default item), what is there now is read again with `again`, and taken only when it shows what was
/// asked. Otherwise the outcome is not known: an error, and nothing is sent again by this call.
pub(crate) fn json_done<T: serde::de::DeserializeOwned>(
    response: ureq::http::Response<ureq::Body>,
    required: &[&str],
    as_asked: impl Fn(&T) -> bool,
    again: impl FnOnce() -> anyhow::Result<T>,
) -> anyhow::Result<T> {
    let done = response.status().is_success();
    match json::<serde_json::Value>(response).and_then(|v| with_fields::<T>(v, required)) {
        Ok(answer) if as_asked(&answer) => Ok(answer),
        Err(e) if !done || e.downcast_ref::<serde_json::Error>().is_none() => Err(e),
        Ok(_) if !done => Err(anyhow::anyhow!("{}", tr("Orbiters could not complete the request"))),
        _ => {
            eprintln!("captures: done, its answer not what was asked or not read; reading it again"); // i18n: not shown (a log's line)
            let now = again()?;
            if as_asked(&now) {
                Ok(now)
            } else {
                eprintln!("captures: what was asked is not there (yet): outcome unknown, not sent again"); // i18n: not shown (a log's line)
                Err(anyhow::anyhow!("{}", tr("Orbiters could not complete the request")))
            }
        }
    }
}

/// `value` as `T`, when it holds every field at `required` (JSON pointers, `/item/grants`): a field a lenient read would
/// make up (no grants, not public) is no evidence of what was done.
pub(crate) fn with_fields<T: serde::de::DeserializeOwned>(value: serde_json::Value, required: &[&str]) -> anyhow::Result<T> {
    if let Some(missing) = required.iter().find(|p| value.pointer(p).is_none()) {
        // A shape that does not say it: read again, as an answer that does not read.
        return Err(serde_json::from_str::<serde_json::Value>(&format!("missing {missing}")).unwrap_err().into()); // i18n: not shown (an internal marker that the answer lacked a field; only makes the answer read again)
    }
    Ok(serde_json::from_value(value)?)
}

/// Whether `item` is `kind` `id` as `share` asked: public when asked, every recipient asked among its grants. A share
/// that became a request to the owner (another member's item) is a `Shared::Request` for that item, still pending, for
/// exactly the visibility and the people asked (night4, verify2: never another request's or another set of people).
fn shared_as_asked(shared: &Shared, kind: Kind, id: u64, share: &Share) -> bool {
    match shared {
        Shared::Item { item, .. } => {
            item.kind == kind
                && item.id == id
                && (!share.public || item.public)
                && share.recipients.iter().all(|r| item.grants.iter().any(|g| g.vrchat_user_id == r.vrchat_user_id))
        }
        Shared::Request { request } => {
            let asked: std::collections::BTreeSet<&str> = share.recipients.iter().map(|r| r.vrchat_user_id.as_str()).collect();
            let answered: std::collections::BTreeSet<&str> = request.recipients.iter().map(|r| r.vrchat_user_id.as_str()).collect();
            request.id != 0
                && request.kind == kind
                && request.item_id == id
                && request.status == RequestStatus::Pending
                && request.public == share.public
                && answered == asked
        }
    }
}

/// Whether `item` is `kind` `id` with what `unshare` withdrew gone.
fn unshared_as_asked(item: &Item, kind: Kind, id: u64, unshare: &Unshare) -> bool {
    item.kind == kind
        && item.id == id
        && (!(unshare.all || unshare.public) || !item.public)
        && (if unshare.all { item.grants.is_empty() } else { unshare.recipients.iter().all(|r| item.grants.iter().all(|g| &g.vrchat_user_id != r)) })
}
/// Whether `address` is a 3D capture's picture on the server asked ([`Api::capture_picture`]): a path of its own API
/// (`/captures/capture/<id>/file?part=picture`, with its revision), never another host's address.
pub fn capture_picture_address(address: &str) -> bool {
    let Some(rest) = address.strip_prefix("/captures/capture/") else { return false };
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let mut parts = path.split('/');
    let id_ok = parts.next().is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()));
    id_ok && parts.next() == Some("file") && parts.next().is_none() && query.split('&').any(|p| p == "part=picture")
        && address.bytes().all(|b| b.is_ascii_alphanumeric() || b"/?&=_-.".contains(&b))
}
fn path(kind: Kind, id: u64) -> String {
    format!("captures/{}/{id}", kind.path())
}
impl Api {
    pub fn captures(&self, token: &str, query: &Query) -> anyhow::Result<Feed> {
        let mut r = self
            .agent()
            .get(&self.url("captures"))
            .header("Authorization", &format!("Bearer {token}"))
            .query("filter", &query.filter)
            .query("q", &query.q)
            .query("limit", query.limit.clamp(1, PAGE).to_string());
        if let Some(w) = &query.world_id {
            r = r.query("worldId", w);
        }
        if let Some(k) = query.kind {
            r = r.query("kind", k.path());
        }
        if let Some(c) = &query.cursor {
            r = r.query("cursor", c);
        }
        json(r.call()?)
    }
    /// A 3D capture's picture (its item's `capture.pictureUrl`), its 640-pixel thumbnail when `thumbnail`: what a card
    /// shows of a capture that is on Orbiters only (contracts `Docs/capture-sharing.md`, Capture picture). Asked with the
    /// account when signed in (a private capture, one shared with it), and only at an address of this server's captures:
    /// the credential never goes elsewhere.
    pub fn capture_picture(&self, token: Option<&str>, address: &str, thumbnail: bool) -> anyhow::Result<Vec<u8>> {
        anyhow::ensure!(capture_picture_address(address), "not a capture picture's address: {address}"); // i18n: not shown (a server answering otherwise; only logged)
        let mut address = address.to_string();
        if thumbnail {
            address.push(if address.contains('?') { '&' } else { '?' });
            address.push_str("thumbnail=true");
        }
        // The picture itself can be large: a download's time; its thumbnail an API call's.
        let mut request = if thumbnail { self.agent().get(&self.url(&address)) } else { self.get_transfer(&self.url(&address)) };
        if let Some(token) = token {
            request = request.header("Authorization", &format!("Bearer {token}"));
        }
        let response = request.call()?;
        let status = response.status().as_u16();
        if !(200..300).contains(&status) {
            return Err(ApiError { status, message: String::new(), code: None }.into());
        }
        Ok(response.into_body().with_config().limit(16 << 20).read_to_vec()?)
    }
    /// [`Api::capture_item`] holding the fields at `required` (JSON pointers in the answer), else an error.
    fn capture_item_with(&self, token: &str, kind: Kind, id: u64, required: &[&str]) -> anyhow::Result<Item> {
        let value = json::<serde_json::Value>(self.agent().get(&self.url(&path(kind, id))).header("Authorization", &format!("Bearer {token}")).call()?)?;
        Ok(with_fields::<ItemAnswer>(value, required)?.item)
    }
    pub fn capture_item(&self, token: &str, kind: Kind, id: u64) -> anyhow::Result<Item> {
        Ok(json::<ItemAnswer>(self.agent().get(&self.url(&path(kind, id))).header("Authorization", &format!("Bearer {token}")).call()?)?.item)
    }
    /// A duplicate picture upload may be skipped without returning its id. Resolve its real identity, including
    /// older pages, instead of uploading again or matching dates/thumbnails.
    pub fn capture_by_source_key(&self, token: &str, world_id: &str, kind: Kind, source_key: &str) -> anyhow::Result<Option<Item>> {
        let mut query = Query { filter: "mine".into(), world_id: Some(world_id.into()), kind: Some(kind), limit: PAGE, ..Default::default() };
        let mut seen = std::collections::HashSet::new();
        loop {
            let page = self.captures(token, &query)?;
            if let Some(item) =
                page.items.into_iter().find(|i| i.mine && i.world.id == world_id && i.kind == kind && i.source_key.as_deref() == Some(source_key))
            {
                return Ok(Some(item));
            }
            match page.next {
                Some(next) if seen.insert(next.clone()) => query.cursor = Some(next),
                _ => return Ok(None),
            }
        }
    }
    pub fn share_capture(&self, token: &str, kind: Kind, id: u64, share: &Share) -> anyhow::Result<Shared> {
        anyhow::ensure!(share.public || !share.recipients.is_empty(), "{}", tr("Choose someone to share with."));
        anyhow::ensure!(
            share.recipients.len() <= 50 && share.message.chars().count() <= 280,
            "{}",
            tr("Choose at most 50 people and a message of at most 280 characters.")
        );
        let r = self.agent().post(&self.url(&format!("{}/share", path(kind, id)))).header("Authorization", &format!("Bearer {token}")).send_json(share)?;
        json_done(r, &[], |s| shared_as_asked(s, kind, id, share), || {
            // What is there now: the item as asked, or (another member's item) the request made for it.
            let item = self.capture_item_with(token, kind, id, &["/item/grants", "/item/public"])?;
            let shared = Shared::Item { explorer: None, item };
            if shared_as_asked(&shared, kind, id, share) {
                return Ok(shared);
            }
            let request = self.capture_requests(token, false)?.requests.into_iter().map(|request| Shared::Request { request }).find(|r| shared_as_asked(r, kind, id, share));
            Ok(request.unwrap_or(shared))
        })
    }
    pub fn unshare_capture(&self, token: &str, kind: Kind, id: u64, unshare: &Unshare) -> anyhow::Result<Item> {
        #[derive(Deserialize)]
        struct Answer {
            item: Item,
        }
        let r = self
            .agent()
            .delete(&self.url(&format!("{}/share", path(kind, id))))
            .header("Authorization", &format!("Bearer {token}"))
            .force_send_body()
            .send_json(unshare)?;
        // Withdrawn only on evidence: an answer (or a read) that holds the grants and the visibility.
        let required = ["/item/grants", "/item/public"];
        Ok(json_done(r, &required, |a: &Answer| unshared_as_asked(&a.item, kind, id, unshare), || Ok(Answer { item: self.capture_item_with(token, kind, id, &required)? }))?.item)
    }
    /// Deletes one of the member's own uploads from Orbiters, for good. Done only when Orbiters says so.
    pub fn delete_capture(&self, token: &str, kind: Kind, id: u64) -> anyhow::Result<()> {
        let what = match kind {
            Kind::Capture => "previews",
            Kind::Picture => "pictures",
        };
        let answer: serde_json::Value = json(self.agent().delete(&self.url(&format!("maps/{what}/{id}"))).header("Authorization", &format!("Bearer {token}")).call()?)?;
        anyhow::ensure!(answer.get("removed").and_then(|r| r.as_bool()) == Some(true), "{}", tr("Orbiters could not complete the request"));
        Ok(())
    }
    /// Downloads a shared item's file to `out` ([`crate::transfer::fetch`]): `kept` is what an earlier try left there, and
    /// what this one leaves when its line is lost.
    pub fn capture_file(
        &self,
        token: &str,
        kind: Kind,
        id: u64,
        out: &std::path::Path,
        kept: Option<&mut Option<crate::transfer::Kept>>,
        stop: &std::sync::atomic::AtomicBool,
        progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> anyhow::Result<()> {
        let (api, url) = (self.clone(), self.url(&format!("{}/file", path(kind, id))));
        let credential = format!("Bearer {token}"); // i18n: not shown (a request's header)
        crate::transfer::fetch(move || api.get_transfer(&url).header("Authorization", &credential), out, kept, stop, progress).map(|_| ()).map_err(|e| match e {
            crate::transfer::Ended::Refused(e) => e,
            e => e.into(),
        })
    }
    pub fn capture_requests(&self, token: &str, incoming: bool) -> anyhow::Result<Requests> {
        json(
            self.agent()
                .get(&self.url("captures/requests"))
                .query("box", if incoming { "incoming" } else { "outgoing" })
                .header("Authorization", &format!("Bearer {token}"))
                .call()?,
        )
    }
    pub fn answer_capture_request(&self, token: &str, id: u64, approve: bool, acknowledge_explicit: bool) -> anyhow::Result<RequestAnswer> {
        let request = self
            .agent()
            .post(&self.url(&format!("captures/requests/{id}/{}", if approve { "approve" } else { "deny" })))
            .header("Authorization", &format!("Bearer {token}"));
        let r = if approve { request.send_json(serde_json::json!({"acknowledgeExplicit":acknowledge_explicit}))? } else { request.send_empty()? };
        // Answered as asked: approved, or denied; a request still pending is not.
        let wanted = if approve { RequestStatus::Approved } else { RequestStatus::Denied };
        json_done(
            r,
            &[],
            |a: &RequestAnswer| a.request.id == id && a.request.status == wanted,
            || {
                let request = self.capture_requests(token, true)?.requests.into_iter().find(|r| r.id == id);
                request.map(|request| RequestAnswer { request }).ok_or_else(|| anyhow::anyhow!("{}", tr("Orbiters could not complete the request")))
            },
        )
    }
    pub fn moderate_capture(&self, token: &str, kind: Kind, id: u64, reason: Option<&str>) -> anyhow::Result<serde_json::Value> {
        json(
            self.agent()
                .post(&self.url(&format!("{}/{}", path(kind, id), if reason.is_some() { "hide" } else { "unhide" })))
                .header("Authorization", &format!("Bearer {token}"))
                .send_json(serde_json::json!({"reason":reason}))?,
        )
    }
    /// What is shared with the member ([`SharedStatus`]). Asking it tells Orbiters that their app knows of it (delivered).
    /// The automations' come with it where Orbiters can ([`SharedStatus::automation`]); otherwise they are asked for ([`Api::automations_status`]).
    pub fn shared_status(&self, token: &str) -> anyhow::Result<SharedStatus> {
        json(self.agent().get(&self.url("captures/shared/status")).query("include", "automation").header("Authorization", &format!("Bearer {token}")).call()?)
    }
    /// Where the member is in VRChat, as hashes ([`Place`]). An Orbiters older than 2026-12-30 wanted the ids and the name, and
    /// answers this with 400: they are never sent in its stead.
    pub fn capture_presence(&self, token: &str, place: &Place) -> anyhow::Result<serde_json::Value> {
        json(
            self.agent()
                .post(&self.url("captures/vrchat/presence"))
                .header("Authorization", &format!("Bearer {token}"))
                .send_json(serde_json::json!({ "place": place }))?,
        )
    }
    /// Orbiters forgets where the member is.
    pub fn forget_presence(&self, token: &str) -> anyhow::Result<()> {
        let response = self.agent().delete(&self.url("captures/vrchat/presence")).header("Authorization", &format!("Bearer {token}")).call()?;
        // Done, with a body or without one.
        if response.status().is_success() {
            return Ok(());
        }
        json::<serde_json::Value>(response).map(|_| ())
    }
}

/// The hash Orbiters knows a world, an instance or a VRChat account by (its `services/captures/places.js` `placeHash`): the same words on both
/// sides. Orbiters keys it once more with a secret of its own before it keeps it.
fn place_hash(kind: &str, text: &str) -> String {
    use sha2::{Digest as _, Sha256};
    Sha256::digest(format!("orbiters-presence:{kind}:{text}").as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether the instance's code goes with a report. THE ONE LINE that leaves it out for good, once Orbiters takes a report without it: `false`, and
/// neither the field nor a change of instance within a world is told.
const INSTANCE_CODE: bool = true;

/// Where the member is in VRChat, as Orbiters hears it: hashes, so that nothing readable leaves this computer or waits in a database. It
/// hides nothing from whoever tries a world or an instance they know: no text may call it anonymous (Enzo, 2026-12-30).
#[derive(Clone, PartialEq, Eq, Serialize)]
pub struct Place {
    world: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    instance: Option<String>,
    /// The account played, `null` when it is not certain which.
    account: Option<String>,
}

impl Place {
    /// `instance`: the instance's own part of the location, whole. `account`: the VRChat user id.
    pub fn of(world_id: &str, instance: &str, account: Option<&str>) -> Self {
        let world = world_id.to_lowercase();
        Self {
            instance: INSTANCE_CODE.then(|| place_hash("instance", &format!("{world}:{instance}"))),
            account: account.map(|id| place_hash("account", &id.to_lowercase())),
            world: place_hash("world", &world),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The same three are in the server's test/captureDelivery.test.js: change both or neither.
    #[test]
    fn a_place_goes_as_the_hashes_orbiters_expects() {
        let place = Place::of("wrld_4432EA9B-729c-46e3-8eaf-846aa0a37fdd", "12345~region(eu)", Some("usr_00000000-0000-4000-8000-000000000002"));
        assert_eq!(
            serde_json::to_value(&place).unwrap(),
            serde_json::json!({
                "world": "f9ef6d3a12d057dd6ea89af6dcd714124bcb8d506ae80a7168df33bbc5291a5c",
                "instance": "3fe50849f33cc0c64926523ca3eda08643eaf4a60c9b2d0a2eeff86fc9ded8a6",
                "account": "f2482ed9a0dab736539f66f35c675e5b4e15f987023acca704bccdbe50a9b9ce",
            })
        );
        assert_eq!(serde_json::to_value(Place::of("wrld_a", "1", None)).unwrap()["account"], serde_json::Value::Null);
    }

    /// A stand-in Orbiters answering each request in turn with (status, body).
    fn answering(answers: Vec<(u16, String)>) -> Api {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for (status, body) in answers {
                let Ok((mut stream, _)) = listener.accept() else { return };
                let mut request = Vec::new();
                let mut buffer = [0u8; 4096];
                while let Ok(n) = stream.read(&mut buffer) {
                    request.extend_from_slice(&buffer[..n]);
                    let text = String::from_utf8_lossy(&request);
                    if let Some(end) = text.find("\r\n\r\n") {
                        let length = text.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0))).unwrap_or(0);
                        if request.len() >= end + 4 + length {
                            break;
                        }
                    }
                    if n == 0 {
                        break;
                    }
                }
                let _ = write!(stream, "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            }
        });
        Api::at(&base)
    }

    /// Verifier (CORE2-2): a share, unshare or answer whose answer does not show what was asked is taken only when what is
    /// there now shows it; an empty `{"item":{}}`, an unchanged item or a request still pending is not a success.
    #[test]
    fn a_change_is_reported_done_only_when_it_shows() {
        let grant = |user: &str| Grant { id: 1, vrchat_user_id: user.into(), ..Default::default() };
        let item = |grants: Vec<Grant>| serde_json::json!({"item": Item { kind: Kind::Capture, id: 3, mine: true, grants, ..Default::default() }}).to_string();
        let share = Share { recipients: vec![Recipient { vrchat_user_id: "usr_friend".into(), display_name: "Friend".into() }], ..Default::default() };
        // An empty item, then the item unchanged: not done as far as anyone can tell.
        let api = answering(vec![(200, r#"{"item":{}}"#.into()), (200, item(vec![]))]);
        assert!(api.share_capture("t", Kind::Capture, 3, &share).is_err());
        // Its answer does not read, but the item shows the grant: done.
        let api = answering(vec![(200, "{}".into()), (200, item(vec![grant("usr_friend")]))]);
        assert!(matches!(api.share_capture("t", Kind::Capture, 3, &share), Ok(Shared::Item { item, .. }) if item.id == 3));
        // The answer itself shows it: no second request (the stand-in has none).
        let api = answering(vec![(200, item(vec![grant("usr_friend")]))]);
        assert!(api.share_capture("t", Kind::Capture, 3, &share).is_ok());
        // Withdrawn: the grant must be gone.
        let unshare = Unshare { recipients: vec!["usr_friend".into()], ..Default::default() };
        let api = answering(vec![(200, "{}".into()), (200, item(vec![grant("usr_friend")]))]);
        assert!(api.unshare_capture("t", Kind::Capture, 3, &unshare).is_err(), "still shared");
        let api = answering(vec![(200, "{}".into()), (200, item(vec![]))]);
        assert!(api.unshare_capture("t", Kind::Capture, 3, &unshare).is_ok());
        // Deleted: only when it says so.
        assert!(answering(vec![(200, r#"{"removed":true}"#.into())]).delete_capture("t", Kind::Capture, 3).is_ok());
        assert!(answering(vec![(200, "{}".into())]).delete_capture("t", Kind::Picture, 3).is_err());
        assert!(answering(vec![(403, r#"{"error":"forbidden"}"#.into())]).delete_capture("t", Kind::Capture, 3).is_err());
        // A request answered: approved, not still pending.
        let request = |status: &str| serde_json::json!({"requests": [{"id": 5, "type": "capture", "itemId": 3, "status": status}]}).to_string();
        let api = answering(vec![(200, "{}".into()), (200, request("pending"))]);
        assert!(api.answer_capture_request("t", 5, true, false).is_err());
        let api = answering(vec![(200, "{}".into()), (200, request("approved"))]);
        assert!(api.answer_capture_request("t", 5, true, false).is_ok());
        // Night4 (verify2): a request answer must be pending, for the visibility and EXACTLY the people asked.
        let request = |people: &[&str], status: &str| {
            serde_json::json!({"request": {"id": 8, "type": "capture", "itemId": 3, "status": status, "public": false,
                "recipients": people.iter().map(|p| serde_json::json!({"vrchatUserId": p, "displayName": p})).collect::<Vec<_>>()}})
            .to_string()
        };
        let not_owned = || (200, serde_json::json!({"item": {"type": "capture", "id": 3, "grants": [], "public": false}}).to_string());
        let api = answering(vec![(200, request(&["usr_someone_else"], "pending")), not_owned(), (200, r#"{"requests":[]}"#.into())]);
        assert!(api.share_capture("t", Kind::Capture, 3, &share).is_err(), "another person's request is not this one");
        let api = answering(vec![(200, request(&["usr_friend", "usr_extra"], "pending")), not_owned(), (200, r#"{"requests":[]}"#.into())]);
        assert!(api.share_capture("t", Kind::Capture, 3, &share).is_err(), "more people than asked");
        let api = answering(vec![(200, request(&["usr_friend"], "denied")), not_owned(), (200, r#"{"requests":[]}"#.into())]);
        assert!(api.share_capture("t", Kind::Capture, 3, &share).is_err(), "a request already denied");
        let api = answering(vec![(200, request(&["usr_friend"], "pending"))]);
        assert!(matches!(api.share_capture("t", Kind::Capture, 3, &share), Ok(Shared::Request { .. })));
        // Its answer unreadable, the item not shared, but the request made is among the outgoing ones: done.
        let outgoing = serde_json::json!({"requests": [{"id": 8, "type": "capture", "itemId": 3, "status": "pending", "public": false,
            "recipients": [{"vrchatUserId": "usr_friend", "displayName": "Friend"}]}]})
        .to_string();
        let api = answering(vec![(200, "{}".into()), not_owned(), (200, outgoing)]);
        assert!(matches!(api.share_capture("t", Kind::Capture, 3, &share), Ok(Shared::Request { .. })));
        // A withdrawal answered with an item that says nothing of its grants, read again the same: not known withdrawn.
        let sparse = || (200, r#"{"item":{"type":"capture","id":3}}"#.to_string());
        let api = answering(vec![sparse(), sparse()]);
        assert!(api.unshare_capture("t", Kind::Capture, 3, &unshare).is_err(), "no grants in the answer is no evidence");
        // A refusal is a refusal, never read again.
        let api = answering(vec![(409, r#"{"code":"explicit-acknowledgement","message":"explicit"}"#.into())]);
        assert!(api.share_capture("t", Kind::Capture, 3, &share).unwrap_err().downcast_ref::<ExplicitAcknowledgement>().is_some());
    }
    /// The account's credential goes only with a capture picture's address on the server it was given for.
    #[test]
    fn only_a_capture_pictures_own_address_is_asked_with_the_account() {
        for ok in ["/captures/capture/61/file?part=picture", "/captures/capture/7/file?part=picture&v=2"] {
            assert!(capture_picture_address(ok), "{ok}");
        }
        for bad in [
            "https://elsewhere.example/captures/capture/61/file?part=picture",
            "//elsewhere.example/captures/capture/61/file?part=picture",
            "/captures/capture/61/file",
            "/captures/capture/61/file?part=sky",
            "/captures/capture/x/file?part=picture",
            "/captures/capture/61/../../users/me?part=picture",
            "/captures/picture/61/file?part=picture",
        ] {
            assert!(!capture_picture_address(bad), "{bad}");
        }
    }
    /// CORE2-2: what a later server adds costs only itself: an item of a kind this build does not know, or a request of a
    /// status it does not know, is left out; an item without a field the contract made optional since still reads.
    #[test]
    fn a_page_reads_whatever_one_item_holds() {
        let mut page: serde_json::Value = serde_json::from_str(include_str!("../tests/fixtures/captures.json")).unwrap();
        let known = page["items"][0].clone();
        let mut newer = known.clone();
        newer["type"] = "recording".into();
        newer["id"] = 999.into();
        let mut sparse = known.clone();
        sparse["id"] = 1000.into();
        for field in ["canShare", "explicit", "mine", "public", "createdAt", "world", "owner"] {
            sparse.as_object_mut().unwrap().remove(field);
        }
        page["items"] = serde_json::json!([known, newer, sparse, {"type": "capture"}]);
        let feed: Feed = serde_json::from_value(page).unwrap();
        assert_eq!(feed.items.iter().map(|i| i.id).collect::<Vec<_>>(), [feed.items[0].id, 1000], "the unknown kind and the item without id left out");
        assert!(!feed.items[1].can_share);
        let requests: Requests = serde_json::from_value(serde_json::json!({"requests": [
            {"id": 1, "type": "capture", "itemId": 3, "status": "pending", "public": true, "recipients": [], "message": "", "requester": {"id": 1, "name": "A"}, "approver": {"id": 2, "name": "B"}, "createdAt": "2026-11-19T00:00:00Z"},
            {"id": 2, "type": "capture", "itemId": 3, "status": "expired"},
            {"id": 3, "type": "picture", "itemId": 4, "status": "denied"}
        ]}))
        .unwrap();
        assert_eq!(requests.requests.iter().map(|r| r.id).collect::<Vec<_>>(), [1, 3]);
    }

    #[test]
    fn paging_is_opaque_deduplicated_and_stops_repeated_cursor() {
        let mut feed: Feed = serde_json::from_str(include_str!("../tests/fixtures/captures.json")).unwrap();
        feed.next = Some("a+/=?".into());
        let page = feed.clone();
        let n = feed.items.len();
        feed.append(page);
        assert_eq!(feed.items.len(), n);
        assert!(feed.next.is_none());
    }
    #[test]
    fn revoke_descendants_and_public_independently() {
        let mut i = Item { public: true, ..Default::default() };
        i.grants = vec![Grant { id: 1, vrchat_user_id: "one".into(), ..Default::default() }, Grant { id: 2, parent_grant_id: Some(1), ..Default::default() }];
        i.revoke(&Unshare { recipients: vec!["one".into()], ..Default::default() });
        assert!(i.grants.is_empty());
        assert!(i.public);
        i.revoke(&Unshare { all: true, ..Default::default() });
        assert!(!i.public);
    }
    fn server(status: u16, body: String) -> (Api, std::thread::JoinHandle<String>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let thread = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
            let mut request = Vec::new();
            let mut buffer = [0; 4096];
            loop {
                let n = stream.read(&mut buffer).unwrap();
                if n == 0 {
                    break;
                }
                request.extend_from_slice(&buffer[..n]);
                if let Some(end) = request.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&request[..end]);
                    let len =
                        head.lines().find_map(|l| l.to_lowercase().strip_prefix("content-length:").and_then(|s| s.trim().parse::<usize>().ok())).unwrap_or(0);
                    if head.to_ascii_lowercase().contains("transfer-encoding: chunked") {
                        let tail = &request[end + 4..];
                        if tail == b"0\r\n\r\n" || tail.ends_with(b"\r\n0\r\n\r\n") {
                            break;
                        }
                    } else if request.len() >= end + 4 + len {
                        break;
                    }
                }
            }
            write!(stream, "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
                .unwrap();
            let raw = String::from_utf8(request).unwrap();
            if let Some((head, body)) = raw.split_once("\r\n\r\n") {
                if head.to_ascii_lowercase().contains("transfer-encoding: chunked") {
                    let mut rest = body;
                    let mut decoded = String::new();
                    while let Some((size, chunk)) = rest.split_once("\r\n") {
                        let n = usize::from_str_radix(size.split(';').next().unwrap(), 16).unwrap();
                        if n == 0 {
                            break;
                        }
                        decoded.push_str(&chunk[..n]);
                        rest = &chunk[n + 2..];
                    }
                    return format!("{head}\r\n\r\n{decoded}");
                }
            }
            raw
        });
        (Api::at(&url), thread)
    }
    #[test]
    fn explicit_conflict_keeps_code_and_server_message() {
        let (api, request) = server(409, serde_json::json!({"code":"explicit-acknowledgement","message":EXPLICIT_WARNING}).to_string());
        let err = api.share_capture("fixture", Kind::Picture, 12, &Share { public: true, ..Default::default() }).unwrap_err();
        assert_eq!(err.downcast_ref::<ExplicitAcknowledgement>().unwrap().0, EXPLICIT_WARNING);
        let request = request.join().unwrap();
        assert!(request.starts_with("POST /captures/picture/12/share "));
        assert!(request.contains("acknowledgeExplicit"));
    }
    /// Batch 1129 H: an Orbiters account may have no name (`User.username` unset, sent as `null`): what it shares was left out
    /// of its recipient's list whole ("1 of 1 left out"). It reads, and is shown as "Someone".
    #[test]
    fn an_item_from_a_member_with_no_name_is_listed() {
        let feed: Feed = serde_json::from_str(include_str!("../tests/fixtures/captures.json")).unwrap();
        let mut value = serde_json::to_value(&feed).unwrap();
        for item in value["items"].as_array_mut().unwrap() {
            item["owner"]["name"] = serde_json::Value::Null;
            if item["from"].is_object() {
                item["from"]["name"] = serde_json::Value::Null;
            }
        }
        let read: Feed = serde_json::from_value(value).unwrap();
        assert_eq!(read.items.len(), feed.items.len(), "every item still reads");
        let owner = &read.items[0].owner;
        assert_eq!(owner.name, "");
        assert_eq!(owner.shown_name(), "Someone");
        assert_eq!(feed.items[0].owner.shown_name(), feed.items[0].owner.name);
    }

    /// Batch 1129 H (review B3): something shared with the member reads the first page again; what it covers is what it
    /// says, what lies beyond it stays with its cursor, and the announced item is in the list afterwards however old.
    #[test]
    fn a_first_page_read_again_joins_what_is_listed() {
        let item = |id: u64, taken: &str| Item { kind: Kind::Capture, id, taken_at: Some(taken.into()), created_at: taken.into(), ..Default::default() };
        let ids = |f: &Feed| f.items.iter().map(|i| i.id).collect::<Vec<_>>();
        // Thirty listed, every page loaded (no next): a friend shares a picture taken before all of them.
        let all: Vec<Item> = (0..30).map(|n| item(100 + n, &format!("2026-11-{:02}T10:00:00Z", 29 - n % 28))).collect();
        let mut feed = Feed { items: all.clone(), next: None };
        let mut first = all.clone();
        first.sort_by(|a, b| b.date().cmp(a.date()).then_with(|| b.id.cmp(&a.id)));
        let page = Feed { items: first[..24].to_vec(), next: Some("after-24".into()) };
        let old = item(7, "2025-01-01T10:00:00Z");
        feed.refresh(page.clone(), Some(old.clone()));
        assert_eq!(feed.items.len(), 31, "the thirty, and the announced one");
        assert!(feed.items.iter().any(|i| i.id == 7), "the announced picture is reachable");
        assert_eq!(feed.items.last().unwrap().id, 7, "where it falls: the oldest");
        assert_eq!(feed.next, None, "every page was loaded: still so");
        // Read again with nothing new: the same list.
        let before = ids(&feed);
        feed.refresh(page, Some(old));
        assert_eq!(ids(&feed), before);
        // Taken back: an item of the page's range that the page no longer holds goes; beyond the range, the list stays.
        let mut feed = Feed { items: vec![item(9, "2026-11-28T10:00:00Z"), item(8, "2026-11-27T10:00:00Z"), item(6, "2026-11-26T10:00:00Z"), item(5, "2026-11-20T10:00:00Z")], next: Some("after-5".into()) };
        let mut shown_again = item(6, "2026-11-26T10:00:00Z");
        shown_again.public = true;
        feed.refresh(Feed { items: vec![item(12, "2026-11-28T12:00:00Z"), item(9, "2026-11-28T10:00:00Z"), shown_again], next: Some("after-6".into()) }, None);
        assert_eq!(ids(&feed), [12, 9, 6, 5], "8 was taken back; 5 lies beyond the page");
        assert!(feed.items[2].public, "what the page says now");
        assert_eq!(feed.next.as_deref(), Some("after-5"), "where the next page starts stays");
        // Nothing shared any more (all taken back, or the VRChat account unlinked): the whole list is the empty page.
        feed.refresh(Feed { items: vec![], next: None }, None);
        assert!(feed.items.is_empty() && feed.next.is_none());
    }

    /// Delivery (contracts `Docs/capture-sharing.md`): what is shared with the member is read with the account, and each
    /// grant says where it stands for its granter; a server from before says nothing and nothing is made up.
    #[test]
    fn what_is_shared_with_the_member_and_where_each_grant_stands_are_read() {
        let body = r#"{"linked":true,"vrchatUserIds":["usr_a"],"unseen":2,"latest":{"grantId":41,"type":"capture","id":12,"at":"2026-11-29T10:00:00Z","from":{"id":1,"name":null},"world":{"id":"wrld_a","name":"Rooftop"}}}"#;
        let (api, request) = server(200, body.into());
        let status = api.shared_status("fixture").unwrap();
        let line = request.join().unwrap();
        assert!(line.starts_with("GET /captures/shared/status") && line.to_ascii_lowercase().contains("authorization: bearer fixture"), "{line}");
        assert!(status.linked);
        assert_eq!(status.unseen, 2);
        let latest = status.latest.unwrap();
        assert_eq!((latest.grant_id, latest.kind, latest.id), (41, Kind::Capture, 12));
        assert_eq!(latest.from.unwrap().name, None, "an Orbiters name may be unset");
        let (api, request) = server(200, r#"{"linked":false,"vrchatUserIds":[],"latest":null,"unseen":0}"#.into());
        assert!(!api.shared_status("fixture").unwrap().linked);
        request.join().unwrap();
        let grant = |v: serde_json::Value| -> Grant { serde_json::from_value(v).unwrap() };
        let base = serde_json::json!({"id":1,"vrchatUserId":"usr_a","displayName":"A","grantedBy":1,"parentGrantId":null,"createdAt":"x"});
        let with = |extra: serde_json::Value| {
            let mut v = base.clone();
            v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            grant(v)
        };
        assert_eq!(grant(base.clone()).delivery(), Delivery::Unknown, "a server from before says nothing");
        assert_eq!(with(serde_json::json!({"deliveredAt":null,"seenAt":null})).delivery(), Delivery::Sent);
        assert_eq!(with(serde_json::json!({"deliveredAt":"t","seenAt":null})).delivery(), Delivery::Delivered);
        assert_eq!(with(serde_json::json!({"deliveredAt":"t","seenAt":"u"})).delivery(), Delivery::Seen);
        // Through the app's own state (IPC) and back, unchanged.
        for g in [grant(base.clone()), with(serde_json::json!({"deliveredAt":null,"seenAt":null}))] {
            let again: Grant = serde_json::from_str(&serde_json::to_string(&g).unwrap()).unwrap();
            assert_eq!(again.delivery(), g.delivery());
        }
    }
    #[test]
    fn query_cursor_and_world_search_are_encoded_as_values() {
        let (api, request) = server(200, r#"{"items":[],"next":"opaque+/=?"}"#.into());
        let feed = api
            .captures("fixture", &Query { filter: "shared".into(), q: "a & b".into(), cursor: Some("opaque+/=?".into()), limit: 24, ..Default::default() })
            .unwrap();
        assert_eq!(feed.next.as_deref(), Some("opaque+/=?"));
        let request = request.join().unwrap();
        let line = request.lines().next().unwrap();
        assert!(line.contains("filter=shared"));
        assert!(!line.contains("a & b"));
        assert!(line.contains("cursor=opaque%2B%2F%3D%3F"));
        // More than the server gives in a page is never asked for: it answers such a question with 400 and nothing.
        let (api, request) = server(200, r#"{"items":[],"next":null}"#.into());
        api.captures("fixture", &Query { filter: "shared".into(), limit: 50, ..Default::default() }).unwrap();
        assert!(request.join().unwrap().lines().next().unwrap().contains("limit=48"));
    }

    #[test]
    fn private_upload_sends_contract_fields_and_returns_identity() {
        let (api, request) = server(200, r#"{"added":[{"type":"picture","id":42,"visibility":"private"}],"skipped":0}"#.into());
        let metadata = serde_json::json!({"visibility":"private","explicit":true,"explicitReasons":["osc-parameter:NSFW"],"takenAt":["2026-10-28T21:00:00Z"],"instanceId":"12345~friends(usr_fixture)","sourceKey":"0123456789abcdef"});
        let result = api
            .add_shared_pictures(
                "fixture",
                "wrld_11111111-1111-1111-1111-111111111111",
                vec![crate::maps::Part::bytes("pictures", "fixture.png", "image/png", vec![1, 2, 3])],
                &metadata,
            )
            .unwrap();
        assert_eq!(result.added[0].id, 42);
        let request = request.join().unwrap();
        for field in ["visibility", "explicit", "explicitReasons", "instanceId", "sourceKey"] {
            assert!(request.contains(&format!("name=\"{field}\"")), "{field}");
        }
        assert!(request.contains("osc-parameter:NSFW"));
    }
    #[test]
    fn single_item_is_wrapped_and_nullable_attribution_is_allowed() {
        let feed: Feed = serde_json::from_str(include_str!("../tests/fixtures/captures.json")).unwrap();
        let (api, request) = server(200, serde_json::json!({"item":feed.items[0]}).to_string());
        let item = api.capture_item("fixture", Kind::Capture, 123).unwrap();
        assert!(item.instance_id.is_some());
        assert_eq!(item.source_key.as_deref(), Some("2026-10-28_21-00-00"));
        request.join().unwrap();
        let mut value = serde_json::to_value(&item).unwrap();
        value.as_object_mut().unwrap().remove("instanceId");
        value["sourceKey"] = serde_json::Value::Null;
        let item: Item = serde_json::from_value(value).unwrap();
        assert!(item.instance_id.is_none() && item.source_key.is_none());
    }
    #[test]
    fn typed_incoming_requests_and_explicit_approval() {
        let fixture = include_str!("../tests/fixtures/capture-requests.json");
        let (api, request) = server(200, fixture.into());
        let mut requests = api.capture_requests("fixture", true).unwrap();
        assert_eq!(requests.requests[0].status, RequestStatus::Pending);
        assert_eq!(requests.requests[0].recipients[0].display_name, "Robin");
        assert!(request.join().unwrap().contains("box=incoming"));
        let mut r = requests.requests.remove(0);
        r.status = RequestStatus::Approved;
        r.answered_at = Some("2026-10-29T01:00:00Z".into());
        let (api, request) = server(200, serde_json::json!({"request":r}).to_string());
        let answer = api.answer_capture_request("fixture", 12, true, true).unwrap();
        assert_eq!(answer.request.status, RequestStatus::Approved);
        let body = request.join().unwrap();
        assert!(body.starts_with("POST /captures/requests/12/approve "));
        let json: serde_json::Value = serde_json::from_str(body.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!(json["acknowledgeExplicit"], true);
        r.status = RequestStatus::Denied;
        let (api, request) = server(200, serde_json::json!({"request":r}).to_string());
        assert_eq!(api.answer_capture_request("fixture", 12, false, false).unwrap().request.status, RequestStatus::Denied);
        let body = request.join().unwrap();
        assert!(body.starts_with("POST /captures/requests/12/deny "));
        assert!(!body.contains("acknowledgeExplicit"));
        let (api, request) = server(409, serde_json::json!({"code":"explicit-acknowledgement","message":EXPLICIT_WARNING}).to_string());
        let error = api.answer_capture_request("fixture", 12, true, false).unwrap_err();
        assert!(error.downcast_ref::<ExplicitAcknowledgement>().is_some());
        request.join().unwrap();
        for status in [RequestStatus::Pending, RequestStatus::Approved, RequestStatus::Denied, RequestStatus::Cancelled] {
            r.status = status;
            let encoded = serde_json::to_value(&r).unwrap();
            assert_eq!(serde_json::from_value::<ShareRequest>(encoded).unwrap().status, status);
        }
    }
    #[test]
    fn skipped_upload_identity_is_resolved_from_owned_source_keys() {
        let fixture = include_str!("../tests/fixtures/captures.json");
        let (api, request) = server(200, fixture.into());
        let found = api.capture_by_source_key("fixture", "wrld_11111111-1111-1111-1111-111111111111", Kind::Capture, "2026-10-28_21-00-00").unwrap().unwrap();
        assert_eq!(found.id, 123);
        let request = request.join().unwrap();
        assert!(request.contains("filter=mine") && request.contains("worldId=") && request.contains("kind=capture"));
    }
}
