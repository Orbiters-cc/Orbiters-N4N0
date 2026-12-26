//! VRChat through another of the member's computers (batch 1239, B): a computer with no VRChat sign-in hands its requests to
//! the one that has it, which makes them with its own session and its own limits.
//!
//! **What may go through is [`ALLOWED`], and nothing else.** Both computers go by it: the asking one before it sends, the
//! signed-in one before it does anything (an older or a wrong one on the other side decides nothing). To let a new action
//! through, add ONE line there: its method, its path, its family (the pace it shares), and the names its body may hold.
//! An action is done only for a press of the person's ([`Asked::pressed`]), and once ([`Ledger`]). Never on the list: anything
//! that signs in or out, `GET /auth` (it answers with the session's token), and changes of an account's e-mail or password
//! (`PUT /users/{me}` is there for the named fields alone).

pub mod carry;
pub mod desk;
mod wall;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;

/// One kind of request that may go through.
#[derive(Clone, Copy, Debug)]
pub struct Rule {
    pub method: &'static str,
    /// Its path under `/api/1`: `:id` is any one id, `:me` the signed-in account's own.
    path: &'static str,
    /// Whose turn it takes on the signed-in computer.
    pub family: &'static str,
    does: Does,
}

#[derive(Clone, Copy, Debug)]
enum Does {
    Read,
    /// Changes something: only for a press, once. Its body holds these names at most.
    Action(&'static [&'static str]),
    /// An action whose body is a form: these names as JSON in its `data`, and one PNG.
    Photo(&'static [&'static str]),
}

const fn read(path: &'static str, family: &'static str) -> Rule {
    Rule { method: "GET", path, family, does: Does::Read }
}

const fn action(method: &'static str, path: &'static str, family: &'static str, fields: &'static [&'static str]) -> Rule {
    Rule { method, path, family, does: Does::Action(fields) }
}

const fn with_photo(path: &'static str, fields: &'static [&'static str]) -> Rule {
    Rule { method: "POST", path, family: "invites", does: Does::Photo(fields) }
}

/// Everything that may go through another computer.
pub const ALLOWED: &[Rule] = &[
    // The account, its friends and what it keeps of them.
    read("/auth/user", "auth"),
    read("/auth/user/friends", "friends"),
    read("/auth/user/favoritelimits", "favorites"),
    read("/auth/user/notifications", "notifications"),
    read("/notifications", "notifications"),
    read("/favorite/groups", "favorites"),
    read("/favorites", "favorites"),
    read("/users/:id", "users"),
    read("/users/:id/mutuals", "users"),
    read("/profile/:id", "users"),
    read("/message/:me/:id", "invites"),
    // Worlds, instances and avatars.
    read("/worlds", "worlds"),
    read("/worlds/active", "worlds"),
    read("/worlds/favorites", "worlds"),
    read("/worlds/:id", "worlds"),
    read("/instances/:id", "instances"),
    read("/instances/:id/shortName", "instances"),
    read("/avatars", "avatars"),
    read("/avatars/favorites", "avatars"),
    read("/avatars/:id", "avatars"),
    read("/analysis/:id/:id", "avatars"),
    // Groups and events.
    read("/users/:id/groups", "groups"),
    read("/users/:me/groups/permissions", "groups"),
    read("/groups/:id", "groups"),
    read("/groups/:id/roles", "groups"),
    read("/groups/:id/permissions", "groups"),
    read("/groups/:id/members", "groups"),
    read("/groups/:id/members/search", "groups"),
    read("/groups/:id/members/:id", "groups"),
    read("/groups/:id/instances", "groups"),
    read("/groups/:id/posts", "groups"),
    read("/calendar", "groups"),
    read("/calendar/:id", "groups"),
    // The account's own files and emojis.
    read("/files", "files"),
    read("/file/:id", "files"),
    read("/inventory", "inventory"),
    read("/inventory/template/:id", "inventory"),
    // What a person presses. One line each. Never here: sign-in, tokens, e-mail, password, the second step, an account's end,
    // purchases, uploads of avatars and worlds.
    action("PUT", "/users/:me", "users", &["status", "statusDescription", "homeLocation"]),
    action("PUT", "/profile/:me", "users", &["bio", "userIcon", "bannerType", "bannerColor", "bannerCustomUrl"]),
    action("PUT", "/avatars/:id/select", "avatars", &[]),
    action("POST", "/favorites", "favorites", &["type", "favoriteId", "tags"]),
    action("DELETE", "/favorites/:id", "favorites", &[]),
    action("POST", "/instances", "instances", &["worldId", "type", "region", "ownerId", "canRequestInvite"]),
    action("POST", "/invite/:id", "invites", &["instanceId", "messageSlot"]),
    action("POST", "/invite/myself/to/:id", "invites", &[]),
    action("POST", "/invite/:id/response", "invites", &["responseSlot"]),
    action("POST", "/requestInvite/:id", "invites", &["requestSlot"]),
    action("POST", "/users/:id/boop", "invites", &["emojiId", "emojiVersion", "inventoryItemId"]),
    with_photo("/invite/:id/photo", &["instanceId", "messageSlot"]),
    with_photo("/requestInvite/:id/photo", &["requestSlot"]),
    action("PUT", "/message/:me/:id/:id", "invites", &["message"]),
    action("PUT", "/auth/user/notifications/:id/hide", "notifications", &[]),
    action("POST", "/groups/:id/join", "group-writes", &[]),
    action("POST", "/groups/:id/leave", "group-writes", &[]),
];

impl Rule {
    pub fn changes(&self) -> bool {
        !matches!(self.does, Does::Read)
    }

    /// Whether a picture goes with it (and must).
    pub fn photo(&self) -> bool {
        matches!(self.does, Does::Photo(_))
    }

    /// Whether `path` (no query) is this rule's, for the account `me`; the more exact of two rules is asked first.
    fn is(&self, path: &str, me: &str) -> bool {
        let (mut mine, mut theirs) = (self.path.split('/'), path.split('/'));
        loop {
            match (mine.next(), theirs.next()) {
                (None, None) => return true,
                (Some(":id"), Some(s)) if one_id(s) => {}
                (Some(":me"), Some(s)) if !me.is_empty() && s == me => {}
                (Some(word), Some(s)) if word == s => {}
                _ => return false,
            }
        }
    }

    fn holes(&self) -> usize {
        self.path.matches(':').count()
    }
}

/// One segment of a path that is an id: never a step up, a hidden slash, or a way out of the segment.
fn one_id(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    !s.is_empty()
        && s.len() <= 512
        && !matches!(s, "." | "..")
        && !["%2f", "%5c", "%2e", "%00", "%0a", "%0d", "%25"].iter().any(|hidden| lower.contains(hidden))
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.~!$&'()*+,;=:@%".contains(&b))
}

/// Why a request does not go through.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum No {
    /// Not on [`ALLOWED`].
    NotAllowed,
    /// It changes something and no person pressed it (a rule of theirs, a flow, a background pass).
    NotPressed,
}

/// A request for the signed-in computer. No cookie, no header, no host: those are its own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asked {
    /// Of an action, random: what it is asked about by when its answer was lost, and never done twice for.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    pub method: String,
    /// Under `/api/1`, with its query.
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// A person pressed this on the asking computer.
    #[serde(default)]
    pub pressed: bool,
}

impl Asked {
    /// The rule that lets it through for the account `me`, or why none does.
    pub fn rule(&self, me: &str) -> Result<&'static Rule, No> {
        let (path, query) = self.path.split_once('?').unwrap_or((&self.path, ""));
        if self.path.len() > 2048 || !query.bytes().all(|b| b.is_ascii_graphic() && b != b'#') {
            return Err(No::NotAllowed);
        }
        let rule = ALLOWED.iter().filter(|r| r.method == self.method && r.is(path, me)).min_by_key(|r| r.holes()).ok_or(No::NotAllowed)?;
        match rule.does {
            Does::Read if self.body.is_none() => Ok(rule),
            Does::Read => Err(No::NotAllowed),
            Does::Action(fields) | Does::Photo(fields) => {
                let known = match self.body.as_deref().map(serde_json::from_str::<Value>) {
                    None => true,
                    Some(Ok(Value::Object(body))) => body.keys().all(|k| fields.contains(&k.as_str())),
                    Some(_) => false,
                };
                if !known || !query.is_empty() || self.id.len() != 32 || !self.id.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Err(No::NotAllowed);
                }
                if self.pressed { Ok(rule) } else { Err(No::NotPressed) }
            }
        }
    }

    /// The same request in every word: an id is good for one alone.
    fn digest(&self) -> String {
        use sha2::{Digest, Sha256};
        let mut hash = Sha256::new();
        for part in [self.method.as_str(), self.path.as_str(), self.body.as_deref().unwrap_or("")] {
            hash.update((part.len() as u64).to_be_bytes());
            hash.update(part.as_bytes());
        }
        hash.finalize().iter().map(|b| format!("{b:02x}")).collect()
    }
}

/// What another computer is given of the account itself: what this app shows or reads of it. Whatever else VRChat says of the
/// account (its e-mail, its other accounts, its log-in name, keys, dates) stays at the signed-in one. A page that needs another
/// field of the person's own account adds it here.
const OF_THE_ACCOUNT: &[&str] = &[
    "id", "displayName", "pronouns", "bio", "bioLinks", "tags", "languages", "badges", "note", "date_joined", "hasVrcPlus",
    "status", "statusDescription", "statusHistory", "state", "location", "platform", "last_platform", "last_activity", "last_login",
    "iconUrl", "userIcon", "profilePicOverride", "profilePicOverrideThumbnail", "currentAvatar", "currentAvatarImageUrl", "currentAvatarThumbnailImageUrl", "imageUrl",
    "bannerUrl", "bannerType", "bannerColor", "bannerCustomUrl", "iconFrame", "nameplateEffect",
    "friends", "onlineFriends", "activeFriends", "offlineFriends",
];

/// `body` with no more of the account `me` than [`OF_THE_ACCOUNT`], wherever it stands: alone, in a list, in a member's `user`, in
/// an event's content. Not JSON: as it is (a picture).
pub fn without_private(body: &[u8], me: &str) -> Vec<u8> {
    let Ok(mut v) = serde_json::from_slice::<Value>(body) else { return body.to_vec() };
    if !take_private(&mut v, me, false) {
        return body.to_vec();
    }
    serde_json::to_vec(&v).unwrap_or_else(|_| b"{}".to_vec())
}

/// Whether something was taken out of `v`. `own`: it is known to be the account.
fn take_private(v: &mut Value, me: &str, own: bool) -> bool {
    match v {
        Value::Object(o) => {
            // Told by what it holds as well: only the account's own record has these.
            const ITS_OWN: [&str; 8] = ["obfuscatedEmail", "hasEmail", "emailVerified", "twoFactorAuthEnabled", "hasPassword", "steamDetails", "discordDetails", "googleDetails"];
            let is = |name: &str| o.get(name).and_then(Value::as_str).is_some_and(|id| !id.is_empty() && id == me);
            let (own, of_it) = (own || is("id") || ITS_OWN.iter().any(|name| o.contains_key(*name)), is("userId"));
            let before = o.len();
            if own {
                o.retain(|name, _| OF_THE_ACCOUNT.contains(&name.as_str()));
            }
            let mut taken = o.len() != before;
            for (name, v) in o.iter_mut() {
                taken |= take_private(v, me, of_it && name == "user");
            }
            taken
        }
        Value::Array(a) => a.iter_mut().fold(false, |taken, v| take_private(v, me, false) || taken),
        Value::String(s) => {
            let Some(mut held) = wall::inner(s) else { return false };
            let taken = take_private(&mut held, me, false);
            if taken {
                *s = held.to_string();
            }
            taken
        }
        _ => false,
    }
}

/// VRChat's events as another computer may have them, by the rules of an answer: without what is private of the account `me`,
/// and none that carries this one's session or cannot be read to see that it does not.
pub fn events_for_another(client: &crate::vrchat_api::ClientLock, me: &str, events: Vec<String>) -> Vec<String> {
    let values = client.locked_as("through_check").session_values();
    let clean = |event: String| {
        serde_json::from_str::<serde::de::IgnoredAny>(&event).ok()?;
        let event = String::from_utf8(without_private(event.as_bytes(), me)).ok()?;
        (!wall::carries_a_session(event.as_bytes(), &values)).then_some(event)
    };
    events.into_iter().filter_map(clean).collect()
}

// ---- Once ---------------------------------------------------------------------------------------------------------------------

/// What became of an action, by its id.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "s", rename_all = "snake_case")]
pub enum Outcome {
    /// Under way now.
    Running,
    /// VRChat answered.
    Done { status: u16, body: String },
    /// It was sent, or was about to be, and what VRChat did with it is not known: never sent again.
    Unknown,
    /// It never came, and will not be done if it still does.
    Never,
}

/// What a request may do now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Turn {
    /// Its first and only time: written down before this is said.
    Go,
    /// It was here before: what became of it.
    Before(Outcome),
    /// It is not done: this id was another request's, or it could not be written down.
    Refused,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Entry {
    at: i64,
    digest: String,
    outcome: Outcome,
}

/// The actions done for the other computers, each once: kept sealed on disk, so that a restart in the middle never does one
/// twice. An id is written down BEFORE its action is sent; with no answer written after it, it is unknown for good.
pub struct Ledger {
    file: Option<PathBuf>,
    entries: BTreeMap<String, Entry>,
    /// The file is there and could not be read: nothing is done until it can be (it may name what would be done twice).
    unreadable: bool,
}

const LEDGER_ENTROPY: &[u8] = b"orbiters-vrchat-through/1";
const LEDGER_MAX: usize = 8 * 1024 * 1024;
/// An answer is asked about within seconds; a day covers a computer that slept in between.
const KEPT_MS: i64 = 24 * 60 * 60 * 1000;
const KEPT_MOST: usize = 512;
/// A longer body of an answer is not kept (the asking computer reads the thing again).
const BODY_MOST: usize = 8 * 1024;

impl Ledger {
    /// Of a file (`None`: in memory, tests).
    pub fn open(file: Option<PathBuf>) -> Ledger {
        let mut ledger = Ledger { file, entries: BTreeMap::new(), unreadable: false };
        let Some(file) = &ledger.file else { return ledger };
        match super::read_at_most(file, LEDGER_MAX) {
            Ok(sealed) => match crate::dpapi::crypt(&sealed, LEDGER_ENTROPY, false).ok().and_then(|plain| serde_json::from_slice(&plain).ok()) {
                Some(entries) => ledger.entries = entries,
                None => ledger.unreadable = true,
            },
            Err(e) => ledger.unreadable = e.kind() != std::io::ErrorKind::NotFound,
        }
        // Whatever ran when the last run ended: nobody can say.
        ledger.entries.values_mut().filter(|e| e.outcome == Outcome::Running).for_each(|e| e.outcome = Outcome::Unknown);
        ledger
    }

    fn key(device: &str, id: &str) -> String {
        format!("{device}|{id}")
    }

    /// `asked` of `device` is about to be done.
    pub fn begin(&mut self, device: &str, asked: &Asked, now: i64) -> Turn {
        let (key, digest) = (Self::key(device, &asked.id), asked.digest());
        if let Some(entry) = self.entries.get(&key) {
            // A question that came first closed this id ([`Ledger::ask`]): it has no digest.
            return if entry.digest.is_empty() || entry.digest == digest { Turn::Before(entry.outcome.clone()) } else { Turn::Refused };
        }
        self.prune(now);
        if self.unreadable || self.entries.len() >= KEPT_MOST {
            return Turn::Refused;
        }
        self.entries.insert(key.clone(), Entry { at: now, digest, outcome: Outcome::Running });
        if self.keep() {
            Turn::Go
        } else {
            self.entries.remove(&key);
            Turn::Refused
        }
    }

    /// What VRChat answered (`None`: its outcome is unknown).
    pub fn finish(&mut self, device: &str, id: &str, answer: Option<(u16, &[u8])>) {
        let Some(entry) = self.entries.get_mut(&Self::key(device, id)) else { return };
        // Closed as not done, or known already: a late answer does not reopen it.
        if entry.outcome != Outcome::Running {
            return;
        }
        entry.outcome = match answer {
            Some((status, body)) => Outcome::Done { status, body: std::str::from_utf8(body).ok().filter(|b| b.len() <= BODY_MOST).unwrap_or_default().to_string() },
            None => Outcome::Unknown,
        };
        // Not kept: after a restart it reads as unknown, never as something to do again.
        let _ = self.keep();
    }

    /// It was begun and never sent: certain, so that whoever asks is told it was not done.
    pub fn undone(&mut self, device: &str, id: &str) {
        let Some(entry) = self.entries.get_mut(&Self::key(device, id)).filter(|e| e.outcome == Outcome::Running) else { return };
        entry.outcome = Outcome::Never;
        let _ = self.keep();
    }

    /// What became of `id`, asked after its answer was lost. One that never came is closed: late on its way, it is not done.
    pub fn ask(&mut self, device: &str, id: &str, now: i64) -> Outcome {
        let key = Self::key(device, id);
        if let Some(entry) = self.entries.get(&key) {
            return entry.outcome.clone();
        }
        self.prune(now);
        if self.unreadable || self.entries.len() >= KEPT_MOST {
            return Outcome::Unknown;
        }
        self.entries.insert(key.clone(), Entry { at: now, digest: String::new(), outcome: Outcome::Never });
        if self.keep() {
            Outcome::Never
        } else {
            self.entries.remove(&key);
            Outcome::Unknown
        }
    }

    /// Everything of a computer that was removed.
    pub fn forget(&mut self, device: &str) {
        let prefix = Self::key(device, "");
        self.entries.retain(|key, _| !key.starts_with(&prefix));
        let _ = self.keep();
    }

    /// The old ones go; what runs stays. A clock set back keeps them longer, never shorter.
    fn prune(&mut self, now: i64) {
        self.entries.retain(|_, e| e.outcome == Outcome::Running || now - e.at < KEPT_MS);
    }

    fn keep(&self) -> bool {
        let Some(file) = &self.file else { return true };
        if self.unreadable {
            return false;
        }
        let Ok(plain) = serde_json::to_vec(&self.entries) else { return false };
        let Ok(sealed) = crate::dpapi::crypt(&plain, LEDGER_ENTROPY, true) else { return false };
        file.parent().is_none_or(|dir| std::fs::create_dir_all(dir).is_ok()) && crate::write_atomic_private(file, &sealed).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: &str = "usr_00000000-0000-4000-8000-000000000001";
    const YOU: &str = "usr_00000000-0000-4000-8000-000000000002";

    fn get(path: &str) -> Asked {
        Asked { id: String::new(), method: "GET".into(), path: path.into(), body: None, pressed: false }
    }
    fn press(n: u8, method: &str, path: &str, body: &str) -> Asked {
        Asked { id: format!("{n:032x}"), method: method.into(), path: path.into(), body: Some(body.into()), pressed: true }
    }

    #[test]
    fn nothing_of_a_sign_in_goes_through() {
        for path in ["/auth", "/auth/", "/auth/user/../../auth", "/auth/twofactorauth/totp/verify", "/auth/device/code", "/logout", "/users/%2e%2e", "/users/a%2Fb", "/users/a#b", "//auth", "/users/", ""] {
            assert_eq!(get(path).rule(ME).err(), Some(No::NotAllowed), "{path}");
        }
        for (method, path) in [("PUT", "/logout"), ("POST", "/auth/user"), ("DELETE", "/auth/user/friends/x"), ("PUT", "/avatars/avtr_a"), ("DELETE", "/avatars/avtr_a"), ("POST", "/avatars"), ("POST", "/file"), ("POST", "/file/image"), ("PUT", "/users/usr_x/delete"), ("POST", "/groups")] {
            assert_eq!(press(1, method, path, "{}").rule(ME).err(), Some(No::NotAllowed), "{method} {path}");
        }
    }

    /// Whatever VRChat adds to the account's record stays at the signed-in computer, wherever the record stands.
    #[test]
    fn of_the_account_itself_only_what_the_app_shows_leaves() {
        let own = serde_json::json!({ "id": ME, "displayName": "Pebble", "status": "active", "currentAvatar": "avtr_a", "onlineFriends": [YOU],
            "username": "private", "obfuscatedEmail": "private", "steamId": "private", "discordId": "private", "discordDetails": { "id": "private" }, "friendKey": "private", "somethingNew": "private" });
        let mut no_id = own.clone();
        no_id.as_object_mut().unwrap().remove("id");
        let other = serde_json::json!({ "id": YOU, "displayName": "Moss", "friendKey": "", "somethingNew": "theirs" });
        for (body, shows) in [
            (own.clone(), "/currentAvatar"),
            (serde_json::json!([other, own]), "/1/onlineFriends"),
            (serde_json::json!({ "id": "gmem_a", "userId": ME, "groupId": "grp_a", "user": { "displayName": "Pebble", "steamId": "private" } }), "/groupId"),
            (serde_json::json!({ "type": "user-update", "content": serde_json::json!({ "userId": ME, "user": no_id }).to_string() }), "/content"),
        ] {
            let kept = without_private(body.to_string().as_bytes(), ME);
            let text = String::from_utf8(kept.clone()).unwrap();
            assert!(text.contains("Pebble") && !text.contains("private"), "{text}");
            assert!(serde_json::from_slice::<Value>(&kept).unwrap().pointer(shows).is_some(), "{text}");
        }
        let theirs = format!(" {other}");
        assert_eq!(without_private(theirs.as_bytes(), ME), theirs.as_bytes(), "another person's is passed on as it came");
    }

    #[test]
    fn an_action_goes_through_for_a_press_with_the_fields_it_is_there_for() {
        let status = press(1, "PUT", &format!("/users/{ME}"), r#"{"status":"active"}"#);
        assert!(status.rule(ME).unwrap().changes());
        assert_eq!(Asked { pressed: false, ..status.clone() }.rule(ME).err(), Some(No::NotPressed));
        assert_eq!(Asked { id: String::new(), ..status }.rule(ME).err(), Some(No::NotAllowed), "an id to be asked about by");
        for (path, body) in [(ME, r#"{"status":"active","email":"a@b"}"#), (ME, r#"{"password":"x"}"#), (ME, "[]"), (YOU, r#"{"status":"active"}"#), (ME, r#"{"tags":[]}"#)] {
            assert_eq!(press(1, "PUT", &format!("/users/{path}"), body).rule(ME).err(), Some(No::NotAllowed), "{path} {body}");
        }
        for (path, body) in [(format!("/users/{YOU}/boop"), "{}"), ("/groups/grp_a/join".into(), "{}"), ("/groups/grp_a/leave".into(), "{}"), (format!("/invite/{YOU}"), r#"{"instanceId":"wrld_a:1","messageSlot":2}"#), ("/invite/myself/to/wrld_a:1~private(usr_a)".into(), "{}")] {
            assert!(press(1, "POST", &path, body).rule(ME).is_ok(), "{path}");
        }
        assert_eq!(get("/worlds/active?n=25&offset=0").rule(ME).unwrap().path, "/worlds/active", "the exact rule before the one with an id");
    }

    #[test]
    fn an_action_is_done_once_whatever_is_lost() {
        let dir = std::env::temp_dir().join(format!("orbiters-through-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("through.bin");
        let boop = |n| press(n, "POST", &format!("/users/{YOU}/boop"), "{}");
        let mut ledger = Ledger::open(Some(file.clone()));
        assert_eq!(ledger.begin("pc", &boop(1), 0), Turn::Go);
        assert_eq!(ledger.begin("pc", &boop(1), 1), Turn::Before(Outcome::Running), "sent again while it runs");
        ledger.finish("pc", &boop(1).id, Some((200, b"{}")));
        let done = Outcome::Done { status: 200, body: "{}".into() };
        assert_eq!((ledger.begin("pc", &boop(1), 2), ledger.ask("pc", &boop(1).id, 2)), (Turn::Before(done.clone()), done.clone()));
        assert_eq!(ledger.begin("pc", &press(1, "POST", "/groups/grp_a/leave", "{}"), 3), Turn::Refused, "an id is one request's");
        assert_eq!(ledger.begin("mac", &boop(1), 3), Turn::Go, "each computer's own ids");
        // Stopped in the middle: nobody knows, and it is not done again.
        assert_eq!(ledger.begin("pc", &boop(2), 4), Turn::Go);
        let mut ledger = Ledger::open(Some(file.clone()));
        assert_eq!(ledger.begin("pc", &boop(2), 5), Turn::Before(Outcome::Unknown));
        assert_eq!(ledger.ask("pc", &boop(1).id, 5), done);
        // Asked about before it came: closed, and not done when it comes after all.
        assert_eq!(ledger.ask("pc", &boop(3).id, 6), Outcome::Never);
        assert_eq!(ledger.begin("pc", &boop(3), 7), Turn::Before(Outcome::Never));
        // The computer removed.
        ledger.forget("pc");
        assert!(ledger.entries.keys().all(|k| k.starts_with("mac|")));
        // A file that cannot be read may name what would be done twice: nothing is done.
        std::fs::write(&file, b"damaged").unwrap();
        assert_eq!(Ledger::open(Some(file)).begin("pc", &boop(9), 8), Turn::Refused);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
