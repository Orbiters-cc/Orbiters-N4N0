//! Whose automations are open (batch 1246, owner: "There shouldn't be any need to sign in VRChat to start using some automations"). One
//! account's at a time: of the one signed in; with none signed in, of the last one that was, so that what needs no account goes on running and
//! what does waits where it is; and before anyone ever signed in, this computer's own, in a store beside the accounts' ([`HERE`]).
//!
//! The first to sign in takes this computer's own over ([`Controller::automations_taken`]): they are in one store or in the other, never in
//! both, wherever the program stops in between. An older version of the app opens the accounts' stores alone, and finds there only what it
//! finds today: what was taken over is of that account, and what was not is not seen by it and waits.

use super::flows::LITTLE;
use super::automations::signed_in;
use super::flows_also::HOOKS;
use super::flows_moves::SWITCHES;
use super::Controller;
use crate::state::Snapshot;
use orbiters_core::automation_store::{self as store, Connection, Error};
use orbiters_core::history_store::{self, meta, set_meta};
use orbiters_core::locks::*;
use orbiters_core::log_warn;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::TryLockError;

/// This computer's own, among the accounts' (whose names end in a hash): backed up with them.
const HERE: &str = "history-here.sqlite3"; // i18n: not shown (a file name)
/// When an account's store was last opened with it signed in, and whose it is.
const OPENED: &str = "flow_opened"; // i18n: not shown (a store's key)
/// The number of what this computer's own store has to give, and of what an account's store took last.
const GIVES: &str = "flow_gives"; // i18n: not shown (a store's key)
const TOOK: &str = "flow_took"; // i18n: not shown (a store's key)
/// What there is beside the flows, as those who write it call it.
const BOARD: &str = super::flows::BOARD;
const MINE: &str = super::flows_mine::MINE;
const CAME: &str = super::flows_shared::CAME;
const CHATGPT: &str = super::chatgpt::KEPT;
/// How far beside the account's own what was drawn before lies on its playground.
const BESIDE: f64 = 420.0;

fn list(conn: &Connection, key: &str) -> Vec<Value> {
    meta(conn, key).and_then(|j| serde_json::from_str(&j).ok()).unwrap_or_default()
}

/// `theirs`, and those of `ours` that are not among them by what `is` says of each.
fn joined(theirs: Vec<Value>, ours: Vec<Value>, is: impl Fn(&Value) -> Value) -> String {
    let mut all = theirs;
    for one in ours {
        if !all.iter().any(|t| is(t) == is(&one)) {
            all.push(one);
        }
    }
    Value::Array(all).to_string()
}

/// The number in `{"Flow": 3}`, moved on by `on`.
fn renumber(own: &mut Value, on: u64) {
    if let Some(id) = own.get("Flow").and_then(Value::as_u64) {
        *own = json!({ "Flow": id + on });
    }
}

/// The playground `ours` on that of `theirs`: what is drawn on it and in no flow as it is kept lies beside; the flows find their own place.
fn boards(theirs: Option<String>, ours: &str, on: u64) -> Option<String> {
    let mut ours: Value = serde_json::from_str(ours).ok()?;
    let stacks = ours.get_mut("stacks").and_then(Value::as_array_mut)?;
    stacks.iter_mut().filter_map(|s| s.get_mut("of")).for_each(|of| renumber(of, on));
    let Some(mut all) = theirs.and_then(|t| serde_json::from_str::<Value>(&t).ok()).filter(|t| t["stacks"].is_array()) else { return Some(ours.to_string()) };
    let x = |s: &Value| s["at"][0].as_f64().unwrap_or_default();
    let mut drawn: Vec<Value> = stacks.iter().filter(|s| !s["drawn"].is_null()).cloned().collect();
    let left = drawn.iter().map(x).fold(f64::INFINITY, f64::min);
    let into = all["stacks"].as_array_mut()?;
    let right = into.iter().map(x).fold(-BESIDE, f64::max);
    for s in &mut drawn {
        s["at"][0] = json!(x(s) - left + right + BESIDE);
    }
    into.extend(drawn);
    Some(all.to_string())
}

/// Everything in `own` is `account`'s, in its store `to`, and no longer in `own`. How far the flows' numbers moved on; none: there was
/// nothing. What `to` has is written at once, with the word that it is ([`TOOK`]): stopped after that, the next time only takes it away here.
fn take(own: &Connection, to: &Connection, account: &str) -> Result<Option<u64>, Error> {
    let flows = store::flows(own)?;
    let metas = [BOARD, MINE, CAME, HOOKS, SWITCHES, CHATGPT];
    if flows.is_empty() && metas.iter().all(|k| meta(own, k).is_none()) {
        return Ok(None);
    }
    let gives = match meta(own, GIVES) {
        Some(gives) => gives,
        None => {
            let gives = uuid::Uuid::new_v4().to_string();
            set_meta(own, GIVES, &gives)?;
            gives
        }
    };
    let mut on = 0;
    if meta(to, TOOK).as_deref() != Some(&gives) {
        let ran = |conn: &Connection| -> Result<Vec<Value>, Error> { Ok(store::recent_flows(conn, store::LOG_KEPT as usize)?.iter().filter_map(|j| serde_json::from_str(j).ok()).collect()) };
        // A number none of theirs has or had.
        on = store::flows(to)?.iter().map(|f| f.0).chain(ran(to)?.iter().filter_map(|r| r["flow"].as_u64())).max().unwrap_or(0);
        let put: Vec<(u64, String)> = flows
            .iter()
            .map(|(id, flow)| {
                // (One a newer version made is not read here, and is theirs all the same.)
                let mut v: Value = serde_json::from_str(flow).unwrap_or_default();
                if v.is_object() {
                    (v["account"], v["id"]) = (json!(account), json!(id + on));
                }
                (id + on, v.to_string())
            })
            .collect();
        let mut came = list(own, CAME);
        came.iter_mut().filter_map(|c| c.get_mut("own")).for_each(|own| renumber(own, on));
        let id = |v: &Value| v["id"].clone();
        let mut kept = vec![
            (TOOK, gives),
            (MINE, joined(list(to, MINE), list(own, MINE), id)),
            (HOOKS, joined(list(to, HOOKS), list(own, HOOKS), id)),
            (CAME, joined(list(to, CAME), came, |v| v["own"].clone())),
            (SWITCHES, joined(list(to, SWITCHES), list(own, SWITCHES), Value::clone)),
        ];
        kept.extend(meta(own, BOARD).and_then(|b| boards(meta(to, BOARD), &b, on)).map(|b| (BOARD, b)));
        kept.extend(meta(own, CHATGPT).filter(|_| meta(to, CHATGPT).is_none()).map(|c| (CHATGPT, c)));
        store::keep_flows(to, &put, &[], &kept)?;
        for mut r in ran(own)? {
            let flow = r["flow"].as_u64().unwrap_or(0) + on;
            r["flow"] = json!(flow);
            let _ = store::log_flow(to, r["key"].as_str().unwrap_or_default(), r["at"].as_i64().unwrap_or(0), flow, &r.to_string());
        }
    }
    store::forget_flows(own, &[&metas[..], &[GIVES]].concat())?;
    Ok(Some(on))
}

/// The accounts' stores in `social`, to look into: the path, the store, and whose it is as far as it says.
fn others(social: &Path) -> impl Iterator<Item = (PathBuf, Connection)> {
    let files = std::fs::read_dir(social).into_iter().flatten().flatten().map(|e| e.path());
    let ours = |p: &PathBuf| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("history-") && n.ends_with(".sqlite3") && n != HERE);
    files.filter(ours).filter_map(|p| history_store::open_reader(&p).map(|c| (p, c)))
}

fn rows(conn: &Connection) -> Vec<Value> {
    let all = store::flows(conn).unwrap_or_default().into_iter().chain(store::rules(conn).unwrap_or_default());
    all.filter_map(|(_, json)| serde_json::from_str(&json).ok()).collect()
}

/// The account that was signed in last. One from before that was kept is known by its automations, the newest store of them first.
fn last(social: &Path) -> Option<String> {
    let mut known: Vec<((bool, i64), String)> = Vec::new();
    for (path, conn) in others(social) {
        let said: Option<Value> = meta(&conn, OPENED).and_then(|j| serde_json::from_str(&j).ok());
        let (at, account) = match &said {
            Some(v) => ((true, v["at"].as_i64().unwrap_or(0)), v["account"].as_str().map(str::to_string)),
            None => {
                let written = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok()?.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_secs() as i64);
                // What was written last may still lie beside it.
                let wal = PathBuf::from(format!("{}-wal", path.display()));
                ((false, written(&path).max(written(&wal)).unwrap_or(0)), rows(&conn).iter().find_map(|r| r["account"].as_str()).map(str::to_string))
            }
        };
        known.extend(account.filter(|a| path == history_store::store_in(social, a)).map(|a| (at, a)));
    }
    known.into_iter().max().map(|k| k.1)
}

impl Controller {
    /// The folder the stores are in: known once the service runs, so that a test and a picture of the page open none of the person's.
    fn automations_social(&self) -> Option<PathBuf> {
        self.automations.locked().social.clone()
    }

    /// The service starts: from here on automations are open with nobody signed in too.
    pub(super) fn automations_serve(&self) {
        if !cfg!(test) {
            self.automations.locked().social = Some(orbiters_core::paths::config_dir().join("social"));
        }
    }

    pub(super) fn automations_store(&self, account: &str) -> Result<Connection, Error> {
        match self.automations_social() {
            Some(dir) if account.is_empty() => history_store::open(&dir.join(HERE)),
            Some(dir) if cfg!(test) => history_store::open(&history_store::store_in(&dir, account)),
            _ => super::automations::open_store(account),
        }
    }

    /// Opens the automations of the account signed in, or with none those of the last one, unless they are open. `waits`: until they are,
    /// where another thread opens them now or keeps one.
    pub(super) fn automations_open(&self, s: &Snapshot, waits: bool) {
        let signed = signed_in(s);
        let open = || {
            let rt = self.automations.locked();
            match signed { Some(a) => rt.account.as_deref() == Some(a), None => rt.account.is_some() }
        };
        if open() {
            return;
        }
        let held = |lock| match lock {
            Ok(held) => Some(held),
            Err(TryLockError::Poisoned(p)) => Some(p.into_inner()),
            Err(TryLockError::WouldBlock) => None,
        };
        let _one = if waits { self.automations_opening.locked() } else { let Some(one) = held(self.automations_opening.try_lock()) else { return }; one };
        if open() {
            return;
        }
        let social = self.automations_social();
        let book = match (signed, &social) {
            (Some(a), _) => a.to_string(),
            (None, Some(dir)) => last(dir).unwrap_or_default(),
            (None, None) => return,
        };
        // Nothing is kept meanwhile in the store that is given away, nor in one whose flows are not on show yet.
        let writes = if waits { self.flow_writes.locked() } else { let Some(one) = held(self.flow_writes.try_lock()) else { return }; one };
        let waits_here = {
            let mut rt = self.automations.locked();
            let busy = rt.write_waiting(LITTLE).is_err_and(|e| history_store::is_busy(&e));
            // This computer's own goes to the account with the edit that waits for it.
            if busy && rt.account.as_deref() == Some("") {
                return;
            }
            rt.unwritten.of(&book)
        };
        // (nor are flows given to an account while one of its own waits to be written there: their numbers could meet)
        if let Some(dir) = social.filter(|_| signed.is_some() && !waits_here) {
            self.automations_taken(&dir, &book);
        }
        self.automations_load_with(Some(&book), writes);
    }

    /// `account` signed in: what this computer has of its own is that account's from now on.
    fn automations_taken(&self, social: &Path, account: &str) {
        let own = social.join(HERE);
        let done = (|| {
            let to = self.automations_store(account)?;
            set_meta(&to, OPENED, &json!({ "at": super::flows::now_s(), "account": account }).to_string())?;
            if !own.is_file() {
                return Ok(None);
            }
            {
                let mut rt = self.automations.locked();
                if rt.account.as_deref() == Some("") {
                    (rt.account, rt.conn) = (None, None);
                }
            }
            take(&history_store::open(&own)?, &to, account)
        })();
        match done {
            // The very same ones under another name: what is under way goes on.
            Ok(Some(0)) => {
                let mut rt = self.flows.locked();
                if rt.book.as_deref() == Some("") {
                    rt.book = Some(account.to_string());
                }
            }
            Ok(_) => {}
            // They are where they were, and are taken the next time.
            Err(e) => log_warn!("automations: this computer's own could not be given to the account ({e})", e = e), // i18n: not shown (the log)
        }
    }

    /// How many that are on lie in the other accounts' stores.
    pub(super) fn automations_others(&self, account: &str) -> usize {
        let Some(dir) = self.automations_social() else { return 0 };
        let own = history_store::store_in(&dir, account);
        let on = |v: &Value| v["on"].as_bool() == Some(true) || v["paused"].as_bool() == Some(false);
        others(&dir).filter(|(p, _)| *p != own).map(|(_, c)| rows(&c).iter().filter(|v| on(v)).count()).sum()
    }
}

#[cfg(test)]
#[path = "automations_book_tests.rs"]
mod tests;
