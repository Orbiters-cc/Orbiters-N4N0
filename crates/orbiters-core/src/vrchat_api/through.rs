//! VRChat through another of the member's computers (batch 1239, B): a computer with no VRChat sign-in hands its requests to
//! the one that has it, which makes them with its own session and its own limits.
//!
//! **What may be read through it is [`ALLOWED`], what may be done [`deed::Deed`], and nothing else.** Both computers go by them:
//! the asking one before it sends, the signed-in one before it does anything (an older or a wrong one on the other side
//! decides nothing). To let a new read through, add ONE line to the list: its path and its family (the pace it shares). An
//! action is done only for a press of the person's ([`carry::pressed`]), and once ([`Ledger`]). Never on either: anything that
//! signs in or out, `GET /auth` (it answers with the session's token), and an account's e-mail or password.

pub mod carry;
pub mod deed;
pub mod desk;
mod wall;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;

/// One kind of read that may go through.
#[derive(Clone, Copy, Debug)]
pub struct Rule {
    /// Its path under `/api/1`: `:id` is any one id, `:me` the signed-in account's own.
    path: &'static str,
    /// Whose turn it takes on the signed-in computer.
    pub family: &'static str,
}

const fn read(path: &'static str, family: &'static str) -> Rule {
    Rule { path, family }
}

/// Everything that may be read through another computer.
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
];

impl Rule {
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

/// A read for the signed-in computer. No cookie, no header, no host: those are its own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asked {
    pub method: String,
    /// Under `/api/1`, with its query.
    pub path: String,
}

impl Asked {
    pub fn get(path: impl Into<String>) -> Asked {
        Asked { method: "GET".into(), path: path.into() }
    }

    /// The rule that lets it through for the account `me`.
    pub fn rule(&self, me: &str) -> Option<&'static Rule> {
        let (path, query) = self.path.split_once('?').unwrap_or((&self.path, ""));
        if self.method != "GET" || self.path.len() > 2048 || !query.bytes().all(|b| b.is_ascii_graphic() && b != b'#') {
            return None;
        }
        ALLOWED.iter().filter(|r| r.is(path, me)).min_by_key(|r| r.holes())
    }
}

/// What the account read holds that no other computer needs: taken out before it leaves the signed-in one.
///
/// Told by what it holds, not by its path: VRChat answers a change of the status or of the avatar with the account too. `me` is
/// that account.
pub fn without_private(body: &[u8], me: &str) -> Vec<u8> {
    const ITS_OWN: [&str; 5] = ["obfuscatedEmail", "hasEmail", "emailVerified", "twoFactorAuthEnabled", "hasPassword"];
    // Cheap first: most answers (and every picture) name none of these.
    if !ITS_OWN.iter().copied().chain([me]).filter(|own| !own.is_empty()).any(|own| body.windows(own.len()).any(|w| w == own.as_bytes())) {
        return body.to_vec();
    }
    let Ok(Value::Object(mut user)) = serde_json::from_slice::<Value>(body) else { return body.to_vec() };
    if !ITS_OWN.iter().any(|own| user.contains_key(*own)) && user.get("id").and_then(Value::as_str) != Some(me) {
        return body.to_vec();
    }
    user.retain(|name, _| {
        let name = name.to_ascii_lowercase();
        !["email", "password", "token", "auth", "steam", "oculus", "pico", "vive", "google", "username"].iter().any(|private| name.contains(private))
    });
    serde_json::to_vec(&user).unwrap_or_else(|_| b"{}".to_vec())
}

/// Whether `text`, about to go to another computer beside the desk's answers (an event of VRChat's), holds this one's session.
pub fn holds_the_session(client: &crate::vrchat_api::ClientLock, text: &str) -> bool {
    let values = client.locked_as("through_check").session_values();
    wall::carries_a_session(text.as_bytes(), &values)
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

/// What an action is asked about by: sixteen random bytes ([`carry::random_id`]).
fn is_deed_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())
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

    /// What `digest` says whole ([`deed::Deed::digest`]) is about to be done for `device`, by the id it gave it.
    pub fn begin(&mut self, device: &str, id: &str, digest: String, now: i64) -> Turn {
        if !is_deed_id(id) {
            return Turn::Refused;
        }
        let key = Self::key(device, id);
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
        if !is_deed_id(id) {
            return Outcome::Unknown;
        }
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

    #[test]
    fn nothing_of_a_sign_in_goes_through() {
        for path in ["/auth", "/auth/", "/auth/user/../../auth", "/auth/twofactorauth/totp/verify", "/auth/device/code", "/logout", "/users/%2e%2e", "/users/a%2Fb", "/users/a#b", "//auth", "/users/", ""] {
            assert!(Asked::get(path).rule(ME).is_none(), "{path}");
        }
        assert!(Asked { method: "POST".into(), path: "/auth/user".into() }.rule(ME).is_none());
        assert_eq!(Asked::get("/worlds/active?n=25&offset=0").rule(ME).unwrap().path, "/worlds/active", "the exact rule before the one with an id");
        let kept = without_private(br#"{"id":"usr_a","displayName":"Pebble","obfuscatedEmail":"p***@x","hasPassword":true,"steamDetails":{},"twoFactorAuthEnabled":true,"friends":[]}"#, ME);
        assert_eq!(serde_json::from_slice::<Value>(&kept).unwrap(), serde_json::json!({ "id": "usr_a", "displayName": "Pebble", "friends": [] }));
    }

    #[test]
    fn an_action_is_done_once_whatever_is_lost() {
        let dir = std::env::temp_dir().join(format!("orbiters-through-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("through.bin");
        let id = |n: u8| format!("{n:032x}");
        let boop = || deed::Deed::Boop { user: YOU.into(), emoji: None }.digest(ME, None);
        let mut ledger = Ledger::open(Some(file.clone()));
        assert_eq!(ledger.begin("pc", &id(1), boop(), 0), Turn::Go);
        assert_eq!(ledger.begin("pc", &id(1), boop(), 1), Turn::Before(Outcome::Running), "sent again while it runs");
        ledger.finish("pc", &id(1), Some((200, b"{}")));
        let done = Outcome::Done { status: 200, body: "{}".into() };
        assert_eq!((ledger.begin("pc", &id(1), boop(), 2), ledger.ask("pc", &id(1), 2)), (Turn::Before(done.clone()), done.clone()));
        assert_eq!(ledger.begin("pc", &id(1), deed::Deed::LeaveGroup { group: "grp_a".into() }.digest(ME, None), 3), Turn::Refused, "an id is one request's");
        assert_eq!(ledger.begin("mac", &id(1), boop(), 3), Turn::Go, "each computer's own ids");
        // Stopped in the middle: nobody knows, and it is not done again.
        assert_eq!(ledger.begin("pc", &id(2), boop(), 4), Turn::Go);
        let mut ledger = Ledger::open(Some(file.clone()));
        assert_eq!(ledger.begin("pc", &id(2), boop(), 5), Turn::Before(Outcome::Unknown));
        assert_eq!(ledger.ask("pc", &id(1), 5), done);
        // Asked about before it came: closed, and not done when it comes after all.
        assert_eq!(ledger.ask("pc", &id(3), 6), Outcome::Never);
        assert_eq!(ledger.begin("pc", &id(3), boop(), 7), Turn::Before(Outcome::Never));
        // The computer removed.
        ledger.forget("pc");
        assert!(ledger.entries.keys().all(|k| k.starts_with("mac|")));
        // A file that cannot be read may name what would be done twice: nothing is done.
        std::fs::write(&file, b"damaged").unwrap();
        assert_eq!(Ledger::open(Some(file)).begin("pc", &id(9), boop(), 8), Turn::Refused);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
