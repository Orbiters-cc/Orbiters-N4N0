//! Automations on Orbiters (contracts `Docs/automations.md`): shared with friends or by a public link, and the store. The document
//! itself is `orbiters_n4n0_core::flows::document`'s; here it is text that is sent as it is and comes back as the server keeps it.
//! What an answer says of a document is never trusted for what it does: that is read from the document.
use crate::account::{Api, ApiError};
use crate::shares::{json, json_done, null_as_default, Grant, Person, Share, Unshare};
use orbiters_i18n::tr;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The feature whose members see the store.
pub const STORE: &str = "n4n0-automation-store"; // i18n: not shown (a feature's name)
/// What a document is sent as.
const DOCUMENT: &str = "application/vnd.orbiters.automation+json"; // i18n: not shown (a content type)
/// The most a document's answer holds: the document, once more as text, and what stands around it.
const ANSWER_MOST: u64 = 4 << 20;
/// The kinds of blocks one question to the store names.
pub const BLOCKS_MOST: usize = 12;

/// The scheme of the app's own links.
pub const SCHEME: &str = "orbiters-n4n0"; // i18n: not shown (a scheme)

/// A link that opens the app: the only two there are. Whatever else is written in one opens nothing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Link {
    /// One that was shared, by its document's id.
    Automation(String),
    /// One of the store's.
    Store(u64),
}

impl Link {
    /// `text` letter by letter: no question mark, no capital, no space, nothing after the id but one slash some browsers add.
    pub fn parse(text: &str) -> Option<Link> {
        let rest = text.strip_prefix(SCHEME)?.strip_prefix("://")?;
        let rest = rest.strip_suffix('/').unwrap_or(rest);
        if let Some(id) = rest.strip_prefix("automation/") {
            return is_document_id(id).then(|| Link::Automation(id.into()));
        }
        let id = rest.strip_prefix("automation-store/")?;
        (!id.is_empty() && id.len() <= 15 && !id.starts_with('0') && id.bytes().all(|b| b.is_ascii_digit())).then(|| id.parse().ok().map(Link::Store)).flatten()
    }
}

/// Whether `id` is one the server gives a document: a UUID in small letters.
pub fn is_document_id(id: &str) -> bool {
    id.len() == 36 && id.bytes().enumerate().all(|(at, b)| if matches!(at, 8 | 13 | 18 | 23) { b == b'-' } else { matches!(b, b'0'..=b'9' | b'a'..=b'f') })
}

/// Where the public page of the document `id` is.
pub fn public_page(id: &str, development: bool) -> String {
    format!("https://{}orbiters.cc/automations/{id}", if development { "dev." } else { "" })
}

/// A shared automation, as its owner or someone it was shared with has it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Item {
    pub id: u64,
    pub document_id: String,
    pub release: u64,
    pub hash: String,
    #[serde(deserialize_with = "null_as_default")]
    pub title: String,
    #[serde(deserialize_with = "null_as_default")]
    pub description: String,
    #[serde(deserialize_with = "null_as_default")]
    pub made_with: String,
    pub flows: u32,
    /// Someone without a name when the server names nobody.
    #[serde(deserialize_with = "null_as_default")]
    pub owner: Person,
    pub from: Option<Person>,
    pub created_at: String,
    pub updated_at: String,
    pub public: bool,
    pub grants: Vec<Grant>,
    pub mine: bool,
    pub can_share: bool,
}

impl Item {
    /// Who shared it with the reader: whoever passed it on, else its owner.
    pub fn sender(&self) -> &Person {
        self.from.as_ref().unwrap_or(&self.owner)
    }

    /// Whether it is as `share` asked: public when asked, everyone asked among those who have it.
    fn shared_as_asked(&self, id: u64, share: &Share) -> bool {
        self.id == id && (!share.public || self.public) && share.recipients.iter().all(|r| self.grants.iter().any(|g| g.vrchat_user_id == r.vrchat_user_id))
    }

    fn taken_back_as_asked(&self, id: u64, unshare: &Unshare) -> bool {
        self.id == id
            && (!(unshare.all || unshare.public) || !self.public)
            && if unshare.all { self.grants.is_empty() } else { unshare.recipients.iter().all(|r| self.grants.iter().all(|g| &g.vrchat_user_id != r)) }
    }
}

/// Whose are asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whose {
    Mine,
    SharedWithMe,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Items {
    pub items: Vec<Item>,
    pub next: Option<String>,
}

/// A document as the server keeps it.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Registered {
    pub document_id: String,
    pub release: u64,
    pub hash: String,
    /// The document with its id and its version filled in.
    pub text: String,
}

/// What registering answers: the document, and the item that is shared (none for the store).
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Registering {
    pub document: Registered,
    pub item: Option<Item>,
}

/// What a document is registered for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    Share,
    Store,
}

/// What is shared with the member, as [`crate::shares::SharedStatus`] says it of captures.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Status {
    pub latest: Option<Latest>,
    pub unseen: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Latest {
    pub grant_id: u64,
    #[serde(rename = "type")]
    pub kind: String,
    /// The item's.
    pub id: u64,
    pub from: Option<crate::shares::Sender>,
    #[serde(deserialize_with = "null_as_default")]
    pub title: String,
}

/// Whether `e` says that the document belongs to someone else: what the person has can then be shared as one of their own.
pub fn not_yours(e: &anyhow::Error) -> bool {
    e.downcast_ref::<ApiError>().is_some_and(|a| a.status == 409 && a.code.as_deref() == Some("not-yours"))
}

/// Whether `e` says that it is not there for this member: taken back, private, hidden, or never was.
pub fn not_there(e: &anyhow::Error) -> bool {
    e.downcast_ref::<ApiError>().is_some_and(|a| matches!(a.status, 403 | 404 | 410))
}

/// Who made what is in the store.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Creator {
    pub id: u64,
    #[serde(alias = "username", deserialize_with = "null_as_default")]
    pub name: String,
}

/// What it costs; none on a card: its creator has not said.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Price {
    pub cents: u64,
    pub currency: String,
    pub free: bool,
}

/// What the reader may do with it: a version of one of these scopes is theirs to add, none: it is to be bought first.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Access {
    pub state: String,
    pub scopes: Vec<String>,
}

/// The first blocks of a card's automation, as they stand in its document; the app reads and draws them.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Opening {
    pub start: serde_json::Value,
    pub steps: Vec<serde_json::Value>,
}

/// A version the store holds.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Version {
    pub id: u64,
    /// Its number, which is its document's.
    #[serde(deserialize_with = "number_or_text")]
    pub version: u64,
    /// `public`, or for its testers alone.
    pub scope: String,
    #[serde(deserialize_with = "null_as_default")]
    pub changelog: String,
    pub published_at: Option<String>,
    pub document_id: String,
    pub hash: String,
    #[serde(deserialize_with = "null_as_default")]
    pub made_with: String,
    pub needs: u64,
    #[serde(deserialize_with = "null_as_default")]
    pub uses: BTreeMap<String, String>,
    pub flows: u32,
}

/// An automation of the store, as the gallery and its own page say it.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Card {
    pub id: u64,
    pub name: String,
    #[serde(deserialize_with = "null_as_default")]
    pub short_description: String,
    #[serde(deserialize_with = "null_as_default")]
    pub description: String,
    #[serde(deserialize_with = "null_as_default")]
    pub creator: Creator,
    /// Its picture's address.
    pub thumbnail: Option<String>,
    pub price: Option<Price>,
    #[serde(deserialize_with = "null_as_default")]
    pub access: Access,
    pub like_count: u64,
    pub added: u64,
    pub updated_at: Option<String>,
    /// The newest this member may add; none: none is for them.
    pub release: Option<Version>,
    pub opening: Option<Opening>,
    /// Every version, newest first (its own page alone).
    pub releases: Vec<Version>,
}

impl Card {
    /// Whether the reader may add it.
    pub fn theirs(&self) -> bool {
        self.release.is_some() && !self.access.scopes.is_empty()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Cards {
    #[serde(deserialize_with = "cards_that_read")]
    pub assets: Vec<Card>,
    pub total: u64,
    pub offset: u64,
    pub limit: u64,
}

/// One the server says in a way not known here costs itself, not the page.
fn cards_that_read<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Card>, D::Error> {
    let all = Option::<Vec<serde_json::Value>>::deserialize(d)?.unwrap_or_default();
    Ok(all.into_iter().filter_map(|v| serde_json::from_value::<Card>(v).ok()).filter(|c| c.id > 0).collect())
}

/// A version's number, which My Avatar's gallery writes as text.
fn number_or_text<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(value.as_u64().or_else(|| value.as_str().and_then(|s| s.trim().parse().ok())).unwrap_or(0))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Sort {
    #[default]
    New,
    Liked,
    Added,
}

impl Sort {
    fn key(self) -> &'static str {
        match self {
            Sort::New => "new", // i18n: not shown (a key)
            Sort::Liked => "liked", // i18n: not shown (a key)
            Sort::Added => "added", // i18n: not shown (a key)
        }
    }
}

/// What the store is asked for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Looking {
    pub q: String,
    /// `start.friend`: those with any of these.
    pub blocks: Vec<&'static str>,
    pub sort: Sort,
    pub mine: bool,
    pub offset: u64,
}

/// Where an automation of the store is on the website.
pub fn store_page(asset: u64, development: bool) -> String {
    format!("https://{}orbiters.cc/assets/{asset}", if development { "dev." } else { "" })
}

/// Whether the member likes it, and how many do.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Likes {
    pub like_count: u64,
    #[serde(alias = "liked")]
    pub liked_by_current_user: bool,
}

/// What is put in the store.
#[derive(Clone, Debug, Default)]
pub struct Publishing {
    /// The one it is a new version of; none: a new one.
    pub asset: Option<u64>,
    pub name: String,
    pub description: String,
    /// Its picture (PNG); none: the one it has stays.
    pub picture: Option<Vec<u8>>,
    pub document: String,
    pub release: u64,
    /// What is new in this version.
    pub changelog: String,
}

fn item_path(id: u64) -> String {
    format!("captures/automation/{id}")
}

#[derive(Deserialize)]
struct ItemAnswer {
    item: Item,
}

/// What making something of the store's answers.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Made {
    id: u64,
    listed: bool,
}

/// What must stand in an answer for it to say who has the item.
const SAYS_WHO: [&str; 2] = ["/item/grants", "/item/public"];

impl Api {
    fn automation_text(&self, token: &str, path: &str) -> anyhow::Result<String> {
        let r = self.agent().get(&self.url(path)).header("Authorization", &format!("Bearer {token}")).call()?;
        if !r.status().is_success() {
            // (Its error is the answer's own.)
            return Err(json::<serde_json::Value>(r).err().unwrap_or_else(|| anyhow::anyhow!("{}", tr("Orbiters could not complete the request"))));
        }
        Ok(r.into_body().with_config().limit(ANSWER_MOST).read_to_string()?)
    }

    /// Registers the document `text`: the first time it gets its id, with new contents its next version. The same again changes nothing.
    pub fn register_automation(&self, token: &str, text: &str, what: Use) -> anyhow::Result<Registering> {
        let r = self
            .agent()
            .post(&self.url("automations"))
            .query("use", if what == Use::Share { "share" } else { "store" })
            .header("Authorization", &format!("Bearer {token}"))
            .header("Content-Type", DOCUMENT)
            .send(text)?;
        let answer: Registering = json(r)?;
        // Without an id nothing that follows could name it.
        let whole = is_document_id(&answer.document.document_id) && answer.document.release > 0 && (what == Use::Store || answer.item.as_ref().is_some_and(|i| i.id > 0));
        anyhow::ensure!(whole, "{}", tr("Orbiters could not complete the request"));
        Ok(answer)
    }

    /// A page of them, newest change first.
    pub fn shared_automations(&self, token: &str, whose: Whose, cursor: Option<&str>) -> anyhow::Result<Items> {
        let mut r = self
            .agent()
            .get(&self.url("captures"))
            .header("Authorization", &format!("Bearer {token}"))
            .query("kind", "automation")
            .query("filter", if whose == Whose::Mine { "mine" } else { "shared" })
            .query("limit", "50");
        if let Some(c) = cursor {
            r = r.query("cursor", c);
        }
        json(r.call()?)
    }

    pub fn shared_automation(&self, token: &str, id: u64) -> anyhow::Result<Item> {
        Ok(json::<ItemAnswer>(self.agent().get(&self.url(&item_path(id))).header("Authorization", &format!("Bearer {token}")).call()?)?.item)
    }

    /// The automation `document`, for whoever may see it: what is said of it, and the document's own text. Reading one that was shared with
    /// the member marks it opened.
    pub fn automation(&self, token: Option<&str>, document: &str) -> anyhow::Result<(Item, String)> {
        #[derive(Deserialize)]
        struct Answer {
            item: Item,
            document: serde_json::Value,
        }
        anyhow::ensure!(is_document_id(document), "not a document's id"); // i18n: not shown (a caller's mistake)
        let mut r = self.agent().get(&self.url(&format!("automations/{document}")));
        if let Some(token) = token {
            r = r.header("Authorization", &format!("Bearer {token}"));
        }
        let answer: Answer = json(r.call()?)?;
        Ok((answer.item, answer.document.to_string()))
    }

    /// Takes the member's own back from everyone.
    pub fn take_back_automation(&self, token: &str, document: &str) -> anyhow::Result<()> {
        anyhow::ensure!(is_document_id(document), "not a document's id"); // i18n: not shown (a caller's mistake)
        let r = self.agent().delete(&self.url(&format!("automations/{document}"))).header("Authorization", &format!("Bearer {token}")).call()?;
        if r.status().is_success() {
            return Ok(());
        }
        json::<serde_json::Value>(r).map(|_| ())
    }

    pub fn share_automation(&self, token: &str, id: u64, share: &Share) -> anyhow::Result<Item> {
        anyhow::ensure!(share.public || !share.recipients.is_empty(), "{}", tr("Choose someone to share with."));
        anyhow::ensure!(
            share.recipients.len() <= 50 && share.message.chars().count() <= 280,
            "{}",
            tr("Choose at most 50 people and a message of at most 280 characters.")
        );
        let r = self.agent().post(&self.url(&format!("{}/share", item_path(id)))).header("Authorization", &format!("Bearer {token}")).send_json(share)?;
        Ok(json_done(r, &SAYS_WHO, |a: &ItemAnswer| a.item.shared_as_asked(id, share), || Ok(ItemAnswer { item: self.shared_automation(token, id)? }))?.item)
    }

    pub fn unshare_automation(&self, token: &str, id: u64, unshare: &Unshare) -> anyhow::Result<Item> {
        let r = self
            .agent()
            .delete(&self.url(&format!("{}/share", item_path(id))))
            .header("Authorization", &format!("Bearer {token}"))
            .force_send_body()
            .send_json(unshare)?;
        let again = || {
            let value: serde_json::Value = json(self.agent().get(&self.url(&item_path(id))).header("Authorization", &format!("Bearer {token}")).call()?)?;
            crate::shares::with_fields::<ItemAnswer>(value, &SAYS_WHO)
        };
        Ok(json_done(r, &SAYS_WHO, |a: &ItemAnswer| a.item.taken_back_as_asked(id, unshare), again)?.item)
    }

    /// The automations shared with the member. Asking tells Orbiters that their app knows of them (delivered).
    pub fn automations_status(&self, token: &str) -> anyhow::Result<Status> {
        let status: Status = json(self.agent().get(&self.url("captures/shared/status")).query("kind", "automation").header("Authorization", &format!("Bearer {token}")).call()?)?;
        // (An Orbiters from before answers of captures, whatever is asked.)
        Ok(if status.latest.as_ref().is_some_and(|l| l.kind != "automation") { Status::default() } else { status })
    }

    /// A page of the store.
    pub fn store_automations(&self, token: &str, looking: &Looking) -> anyhow::Result<Cards> {
        let mut r = self
            .agent()
            .get(&self.url("automation-assets/gallery"))
            .header("Authorization", &format!("Bearer {token}"))
            .query("sort", looking.sort.key())
            .query("offset", looking.offset.to_string());
        if !looking.q.trim().is_empty() {
            r = r.query("q", looking.q.trim());
        }
        if !looking.blocks.is_empty() {
            r = r.query("block", looking.blocks.iter().take(BLOCKS_MOST).copied().collect::<Vec<_>>().join(","));
        }
        if looking.mine {
            r = r.query("mine", "1");
        }
        json(r.call()?)
    }

    pub fn store_automation(&self, token: &str, asset: u64) -> anyhow::Result<Card> {
        let value: serde_json::Value = json(self.agent().get(&self.url(&format!("automation-assets/{asset}"))).header("Authorization", &format!("Bearer {token}")).call()?)?;
        // (My Avatar's answers it under `asset`.)
        let card: Card = serde_json::from_value(value.get("asset").cloned().unwrap_or(value))?;
        anyhow::ensure!(card.id == asset, "{}", tr("Orbiters could not complete the request"));
        Ok(card)
    }

    pub fn store_likes(&self, token: &str, asset: u64) -> anyhow::Result<Likes> {
        json(self.agent().get(&self.url(&format!("assets/{asset}/interactions"))).query("limit", "1").header("Authorization", &format!("Bearer {token}")).call()?)
    }

    pub fn store_like(&self, token: &str, asset: u64, on: bool) -> anyhow::Result<Likes> {
        let url = self.url(&format!("assets/{asset}/interactions/like"));
        let token = format!("Bearer {token}");
        json(if on { self.agent().put(&url).header("Authorization", &token).send_empty()? } else { self.agent().delete(&url).header("Authorization", &token).call()? })
    }

    /// Puts a registered document in the store: its page there, then the version, then that it is out. Its number there, also when what
    /// follows failed: a press that is made again goes on from it. Then whether it is on the list everyone sees.
    pub fn publish_automation(&self, token: &str, p: &Publishing) -> (Option<u64>, anyhow::Result<bool>) {
        match self.store_asset(token, p) {
            Ok(asset) => (Some(asset), self.store_version(token, asset, p)),
            Err(e) => (p.asset, Err(e)),
        }
    }

    fn store_asset(&self, token: &str, p: &Publishing) -> anyhow::Result<u64> {
        let mut about = serde_json::json!({ "name": p.name, "description": p.description, "shortDescription": p.description });
        let parts = p.picture.iter().map(|png| crate::maps::Part::bytes("thumbnail", "automation.png", "image/png", png.clone())).collect(); // i18n: not shown (a file's name)
        let (method, path) = match p.asset {
            Some(asset) => ("PUT", format!("automation-assets/creator/assets/{asset}")),
            None => {
                // (What one costs that is there already is its creator's to change, on the website.)
                about["free"] = true.into();
                ("POST", "automation-assets/creator/assets".into())
            }
        };
        let made: Made = json(self.multipart_with(method, token, &path, &about.to_string(), parts, |_, _| {})?)?;
        Ok(p.asset.unwrap_or(made.id))
    }

    fn store_version(&self, token: &str, asset: u64, p: &Publishing) -> anyhow::Result<bool> {
        let versions = format!("automation-assets/creator/assets/{asset}/versions");
        let ask = |path: &str, body: serde_json::Value| self.agent().post(&self.url(path)).header("Authorization", &format!("Bearer {token}")).send_json(body);
        let made: Made = json(ask(&versions, serde_json::json!({ "documentId": p.document, "release": p.release, "changelog": p.changelog, "scope": "public" }))?)?;
        let out: Made = json(ask(&format!("{versions}/{}/publish", made.id), serde_json::json!({ "rightsConfirmed": true, "publishListing": true }))?)?;
        Ok(out.listed)
    }

    /// The document of a version. `adding`: it is about to be added, which the store counts; else it is only looked at.
    pub fn store_document(&self, token: &str, asset: u64, version: u64, adding: bool) -> anyhow::Result<String> {
        self.automation_text(token, &format!("automation-assets/{asset}/versions/{version}/document{}", if adding { "" } else { "?view=1" }))
    }
}

#[cfg(test)]
#[path = "automations_shared_tests.rs"]
mod tests;
