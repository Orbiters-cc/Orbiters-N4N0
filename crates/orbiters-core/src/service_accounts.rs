//! VRChat service accounts (batch 1205, Enzo: "the Orbiters account wouldn't be in the friend list but be listed at the very
//! bottom of the list, under 'Offline'"): the VRChat accounts of an organisation or a bot (Orbiters', Furality's). A friend
//! whose id is one is taken out of the favourites and of the in-game, website and offline sections and listed in one last
//! group, "Service accounts", under Offline ([`crate::launcher_feed::regroup`]). They never count as online, raise no friend
//! alert and are offered neither Call nor Orbiters messages.
//!
//! Orbiters says which they are (`GET /n4n0/service-accounts`, public, the same for everyone, admins change it on the
//! website); the last list read is kept on this computer ([`FILE`], per server) so it holds offline and signed out, and the
//! two accounts of [`BUILT_IN`] stand until a list was ever read. A list from Orbiters replaces them whole: an account an
//! admin took off is a friend again.

use crate::account::{Api, Server};
use crate::locks::RwLocked as _;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

/// The service accounts every environment starts with (the server seeds the same two).
pub const BUILT_IN: [(&str, &str); 2] = [("usr_dfc96b2c-1aec-4775-9557-eef94a7f02c3", "Orbiters"), ("usr_7738c828-9538-4e20-a54a-8c6f1425b6b6", "Furality")]; // i18n: not shown (names of organisations, never translated)
/// The last list read, per server (`service-accounts-production.json`), in the config folder.
pub const FILE: &str = "service-accounts";
/// The most accounts and the longest label taken from an answer: what is past them is left out.
const MOST: usize = 500;
const LABEL_MAX: usize = 80;

/// VRChat id (lower case) → label.
pub type List = BTreeMap<String, String>;

/// The list Orbiters answers with, and the file keeps.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    pub accounts: Vec<Entry>,
    #[serde(default, rename = "updatedAt")]
    pub updated_at: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    #[serde(rename = "vrchatId")]
    pub vrchat_id: String,
    #[serde(default)]
    pub label: String,
}

impl Answer {
    /// The accounts with a valid VRChat user id (lower case), each once, labels trimmed and kept short.
    pub fn list(&self) -> List {
        self.accounts
            .iter()
            .filter_map(|e| {
                let id = e.vrchat_id.trim().to_ascii_lowercase();
                crate::vrchat_accounts::is_user_id(&id).then(|| (id, e.label.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(LABEL_MAX).collect()))
            })
            .take(MOST)
            .collect()
    }
}

/// [`BUILT_IN`] as a list.
pub fn built_in() -> List {
    BUILT_IN.iter().map(|(id, label)| (id.to_string(), label.to_string())).collect()
}

// The list in force. In this crate's tests and the desktop's (`test-support`), each thread has its own (tests run side by
// side and one changing it must not move another's friends); in the app, one for the process.
#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static NOW: RwLock<Option<Arc<List>>> = const { RwLock::new(None) };
}
#[cfg(not(any(test, feature = "test-support")))]
static NOW: RwLock<Option<Arc<List>>> = RwLock::new(None);

fn with_now<R>(f: impl FnOnce(&RwLock<Option<Arc<List>>>) -> R) -> R {
    #[cfg(any(test, feature = "test-support"))]
    return NOW.with(f);
    #[cfg(not(any(test, feature = "test-support")))]
    return f(&NOW);
}

/// The service accounts in force: the last list read from Orbiters (or this computer's copy of it), else [`BUILT_IN`].
pub fn current() -> Arc<List> {
    if let Some(list) = with_now(|n| n.read_locked().clone()) {
        return list;
    }
    Arc::new(built_in())
}

/// Whether the VRChat account `id` is a service account.
pub fn is_service(id: &str) -> bool {
    let list = current();
    list.contains_key(id) || (id.bytes().any(|b| b.is_ascii_uppercase()) && list.contains_key(&id.to_ascii_lowercase()))
}

/// Its label ("Orbiters"), when it is one.
pub fn label(id: &str) -> Option<String> {
    current().get(&id.to_ascii_lowercase()).cloned()
}

/// Puts `list` in force; whether that changed anything.
pub fn set(list: List) -> bool {
    with_now(|n| {
        let mut now = n.write_locked();
        let same = match now.as_deref() {
            Some(l) => *l == list,
            None => list == built_in(),
        };
        *now = Some(Arc::new(list));
        !same
    })
}

/// Back to [`BUILT_IN`] (nothing read yet).
pub fn reset() {
    with_now(|n| *n.write_locked() = None);
}

/// Where the list of `server` is kept in the config folder `dir`.
pub fn file_in(dir: &Path, server: Server) -> PathBuf {
    dir.join(format!("{FILE}-{}.json", server.cache_name()))
}

/// The list kept in `file`, when there is a readable one.
pub fn load(file: &Path) -> Option<List> {
    let text = std::fs::read_to_string(file).ok()?;
    serde_json::from_str::<Answer>(&text).ok().map(|a| a.list())
}

/// Keeps `answer` in `file` (written aside, then moved over it).
pub fn save(file: &Path, answer: &Answer) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let aside = file.with_extension("json.new");
    std::fs::write(&aside, serde_json::to_vec_pretty(answer).unwrap_or_default())?;
    std::fs::rename(&aside, file)
}

impl Api {
    /// `GET /n4n0/service-accounts`: public, with no credential. A server from before them answers 404 (an error here: the
    /// list in force stays).
    pub fn service_accounts(&self) -> anyhow::Result<Answer> {
        let response = self.agent().get(&self.url("n4n0/service-accounts")).config().timeout_global(Some(std::time::Duration::from_secs(20))).build().call()?;
        Self::json(response)
    }
}

/// When the list is asked for again: an hour after an answer, five minutes after none.
pub const ASK_EVERY: std::time::Duration = std::time::Duration::from_secs(60 * 60);
pub const ASK_AGAIN: std::time::Duration = std::time::Duration::from_secs(5 * 60);

/// Reads the list of `server` from Orbiters; on an answer puts it in force and keeps it in `file`. Whether the list in
/// force changed (`Err`: no answer, the list in force stays).
pub fn refresh(api: &Api, file: &Path) -> anyhow::Result<bool> {
    let answer = api.service_accounts()?;
    let changed = set(answer.list());
    if let Err(e) = save(file, &answer) {
        crate::log_warn!("service accounts: the list could not be kept ({e})", e = e); // i18n: not shown (a log line)
    }
    Ok(changed)
}

/// The list kept for `server` in force, if one is kept (at the start, or when the environment changed); [`BUILT_IN`] when
/// none is. Whether that changed anything.
pub fn follow_kept(file: &Path) -> bool {
    match load(file) {
        Some(list) => set(list),
        None => {
            let was = current();
            reset();
            *was != built_in()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORBITERS: &str = "usr_dfc96b2c-1aec-4775-9557-eef94a7f02c3";
    const FURALITY: &str = "usr_7738c828-9538-4e20-a54a-8c6f1425b6b6";
    const BOT: &str = "usr_00000000-1111-2222-3333-444444444444";

    fn dir(name: &str) -> PathBuf {
        let dir = crate::paths::test_roots().config.join(format!("service-accounts-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    /// Orbiters' and Furality's accounts are service accounts with nothing read, whatever the case of the id.
    #[test]
    fn the_two_built_in_accounts_stand_until_a_list_is_read() {
        reset();
        assert!(is_service(ORBITERS) && is_service(FURALITY) && is_service(&ORBITERS.to_ascii_uppercase().replace("USR_", "usr_")));
        assert!(!is_service(BOT));
        assert_eq!(label(FURALITY).as_deref(), Some("Furality"));
    }

    /// An answer replaces the list whole (an account taken off is a friend again); bad ids are left out, labels tidied.
    #[test]
    fn an_answer_replaces_the_list_and_bad_entries_are_left_out() {
        reset();
        let answer: Answer = serde_json::from_str(&format!(
            r#"{{"accounts":[{{"vrchatId":"{ORBITERS}","label":"  Orbiters   bot "}},{{"vrchatId":"{}","label":"Bot"}},{{"vrchatId":"wrld_x","label":"no"}},{{"vrchatId":"","label":"no"}}],"updatedAt":"2026-12-05T10:00:00.000Z"}}"#,
            BOT.to_ascii_uppercase().replace("USR_", "usr_")
        ))
        .unwrap();
        assert_eq!(answer.list().into_iter().collect::<Vec<_>>(), vec![(BOT.to_string(), "Bot".to_string()), (ORBITERS.to_string(), "Orbiters bot".to_string())]);
        assert!(set(answer.list()), "a change");
        assert!(!set(answer.list()), "the same again is none");
        assert!(is_service(BOT) && is_service(ORBITERS) && !is_service(FURALITY), "Furality was taken off");
        reset();
        assert!(is_service(FURALITY));
    }

    /// Read from Orbiters with no credential, put in force and kept per server; with no answer the list in force stays; the
    /// kept one is what a start goes on, and none kept is the built-in two.
    #[test]
    fn the_list_is_read_kept_and_followed_offline() {
        reset();
        let dir = dir("read");
        let file = file_in(&dir, Server::Production);
        assert!(file.ends_with("service-accounts-production.json"));
        let body: &'static str = Box::leak(format!(r#"{{"accounts":[{{"vrchatId":"{BOT}","label":"Bot"}}],"updatedAt":null}}"#).into_boxed_str());
        let (api, asked) = crate::account::tests::serve(vec![("200 OK", body), ("404 Not Found", r#"{"error":"Not found"}"#)]);
        assert!(refresh(&api, &file).unwrap());
        assert!(is_service(BOT) && !is_service(ORBITERS));
        assert!(refresh(&api, &file).is_err(), "a server without the route");
        assert!(is_service(BOT), "the list in force stays");
        let asked = asked.join().unwrap();
        assert!(asked[0].starts_with("GET /n4n0/service-accounts "), "{}", asked[0]);
        assert!(!asked[0].to_ascii_lowercase().contains("authorization"), "no credential is sent");
        reset();
        assert!(follow_kept(&file), "the kept list replaces the built-in two");
        assert!(is_service(BOT) && !is_service(FURALITY));
        assert!(follow_kept(&file_in(&dir, Server::Development)), "another server's list is not this one's");
        assert!(is_service(FURALITY) && !is_service(BOT));
        std::fs::write(&file, "not json").unwrap();
        follow_kept(&file);
        assert!(is_service(ORBITERS), "an unreadable file is none");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
