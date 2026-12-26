//! Home's "Import database" (batch 1214, owner: "auto-detect if the user has VRCX, VRCNext or VRCX-0 … show an 'Import
//! database' card for each of them in the Home tab"): which recorders are on this computer and what their databases hold
//! for the followed VRChat account (counts and dates, no table read through), and one import at a time on a thread of
//! low priority, in transactions of a few thousand rows (`orbiters_core::history_import`). Presses for several recorders
//! wait their turn. A stopped import (the app quit) goes on where it was at the next press.

use super::{Controller, Shared};
use crate::parts::db_import::{Ask, Card, CardState, Status, Tool, Why};
use orbiters_core::app_log::OrLog as _;
use orbiters_core::history_import as hi;
use orbiters_core::history_store as hs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The presses waiting for the importer, and whether it runs.
static QUEUE: Mutex<Queue> = Mutex::new(Queue { waiting: Vec::new(), busy: false, running: None });

/// The importer's queue: the imports asked (account, tool) in order, whether its thread runs, and the one it imports now.
struct Queue {
    waiting: Vec<(String, Tool)>,
    busy: bool,
    running: Option<(String, Tool)>,
}

impl Queue {
    /// Asks for `account`'s import of `tool`, once: never again while it waits or runs (a second look at Home while a
    /// stopped import went on imported it twice). True when the thread is to be started.
    fn ask(&mut self, account: &str, tool: Tool) -> bool {
        let same = |(a, t): &(String, Tool)| a == account && *t == tool;
        if !self.waiting.iter().any(same) && !self.running.as_ref().is_some_and(same) {
            self.waiting.push((account.to_string(), tool));
        }
        !std::mem::replace(&mut self.busy, true)
    }

    /// The next import, now running (the one before finished); none: the thread ends.
    fn next(&mut self) -> Option<(String, Tool)> {
        self.running = (!self.waiting.is_empty()).then(|| self.waiting.remove(0));
        self.busy = self.running.is_some();
        self.running.clone()
    }
}
/// One look for the recorders at a time.
static LOOKING: AtomicBool = AtomicBool::new(false);
/// A look asked while one ran: it looks again when done, for the account on show then (Astra #6).
static LOOK_AGAIN: AtomicBool = AtomicBool::new(false);

/// For the screenshots: as if a look were under way for good.
pub(crate) fn never_looks() {
    LOOKING.store(true, Ordering::Release);
}

/// How often a card's count moves while importing.
const PROGRESS_EVERY: Duration = Duration::from_millis(250);

fn now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

fn set_card(s: &mut Status, tool: Tool, state: Option<CardState>) {
    s.cards.retain(|c| c.tool != tool || state.is_some());
    match (s.cards.iter_mut().find(|c| c.tool == tool), state) {
        (Some(c), Some(state)) => c.state = state,
        (None, Some(state)) => s.cards.push(Card { tool, state }),
        _ => {}
    }
}

/// The cards for `account`: a recorder not imported (or grown notably since) is offered with what it holds; one imported
/// and not closed says what came in. Second: the recorders whose import stopped part way when the app quit.
fn look(account: &str) -> (Vec<Card>, Vec<Tool>) {
    let Ok(conn) = hs::open_account(account) else { return (Vec::new(), Vec::new()) };
    look_in(&conn, account, hs::detected(account))
}

/// [`look`] over the history `conn` with the recorders `found` on this computer.
fn look_in(conn: &hs::Store, account: &str, found: Vec<(Tool, std::path::PathBuf)>) -> (Vec<Card>, Vec<Tool>) {
    let mut resume = Vec::new();
    let folder = conn.path().map(std::path::PathBuf::from).and_then(|p| p.parent().map(std::path::Path::to_path_buf)).unwrap_or_default();
    let mut cards = Vec::new();
    for (tool, path) in found {
        let bytes = hi::size_with_wal(&path);
        // An import stopped part way goes on, also one of a recorder already imported once (Astra #6).
        if hi::unfinished(conn, tool) {
            resume.push(tool);
        }
        if let Some(imported) = hi::imported(conn, tool).filter(|_| !hi::to_offer(conn, tool, bytes)) {
            if hs::meta(conn, &format!("import_closed:{}", tool.key())).as_deref() != Some("1") {
                cards.push(Card { tool, state: CardState::Done { imported } });
            }
            continue;
        }
        // What it holds, read again only when its size changed.
        let key = format!("import_preview3:{}", tool.key());
        let cached = hs::meta(conn, &key).and_then(|v| serde_json::from_str::<hi::Preview>(&v).ok()).filter(|p| p.bytes == bytes);
        let Some(preview) = cached.or_else(|| {
            let p = hi::preview(tool, &path, account)?;
            hs::set_meta(conn, &key, &serde_json::to_string(&p).unwrap_or_default()).or_log("the import's preview could not be kept");
            Some(p)
        }) else {
            continue;
        };
        if preview.people == 0 && preview.rows == 0 {
            continue;
        }
        let needed = hi::needed(bytes);
        let room = orbiters_core::disk::free_space(&folder).is_none_or(|free| free >= needed);
        cards.push(Card { tool, state: CardState::Offer { preview, room, needed } });
    }
    (cards, resume)
}

impl Controller {
    /// Home's "Import database" cards: look for the recorders, import one (after those asked before), close a finished one.
    pub fn db_import(self: &Shared, ask: Ask) {
        // Whose history: the account on show, also from a tool's copy that no longer follows VRChat.
        let Some(account) = super::social::any_account_of(&self.view()).map(str::to_string) else { return };
        match ask {
            Ask::Look => {
                if LOOKING.swap(true, Ordering::AcqRel) {
                    LOOK_AGAIN.store(true, Ordering::Release);
                    return;
                }
                let ctl = self.clone();
                let spawned = std::thread::Builder::new().name("history-look".into()).spawn(move || {
                    super::social::lower_priority();
                    let mut account = account;
                    loop {
                        LOOK_AGAIN.store(false, Ordering::Release);
                        let (cards, resume) = look(&account);
                        let called = cards.iter().any(|c| c.tool == Tool::Vrcx).then(orbiters_core::vrchat_accounts::vrcx_called);
                        // Published only for the account still on show; another one is looked at instead.
                        if ctl.account_on_show().as_deref() == Some(account.as_str()) {
                            ctl.update(|s| {
                                // A card importing or waiting stays as it is.
                                let busy: Vec<Card> = s.db_import.cards.iter().filter(|c| matches!(c.state, CardState::Importing { .. })).cloned().collect();
                                let mut cards: Vec<Card> = cards.into_iter().filter(|c| !busy.iter().any(|b| b.tool == c.tool)).collect();
                                cards.extend(busy);
                                cards.sort_by_key(|c| order(c.tool));
                                let called = called.unwrap_or_else(|| std::mem::take(&mut s.db_import.called));
                                s.db_import = Status { looked: true, cards, called };
                            });
                        }
                        // A stopped import goes on for the account it was of, never for whoever is on show now.
                        for tool in resume {
                            ctl.enqueue(&account, tool);
                        }
                        match ctl.account_on_show() {
                            Some(now) if now != account || LOOK_AGAIN.load(Ordering::Acquire) => account = now,
                            _ => break,
                        }
                    }
                    LOOKING.store(false, Ordering::Release);
                });
                if spawned.is_err() {
                    LOOKING.store(false, Ordering::Release);
                    spawned.map(drop).or_log("a thread could not be started");
                }
            }
            Ask::Import(tool) => self.enqueue(&account, tool),
            Ask::Close(tool) => {
                if let Ok(conn) = hs::open_account(&account) {
                    hs::set_meta(&conn, &format!("import_closed:{}", tool.key()), "1").or_log("a finished import's card could not be closed");
                }
                self.update(|s| set_card(&mut s.db_import, tool, None));
            }
        }
    }

    /// The account whose history is on show (also from a tool's copy that no longer follows VRChat).
    fn account_on_show(&self) -> Option<String> {
        super::social::any_account_of(&self.view()).map(str::to_string)
    }

    /// A card's new state, shown only while its import's account is the one on show (Astra #6).
    fn show_card(&self, account: &str, tool: Tool, state: Option<CardState>) {
        if self.account_on_show().as_deref() == Some(account) {
            self.update(|s| set_card(&mut s.db_import, tool, state));
        }
    }

    /// Puts `account`'s import of `tool` in the importer's queue (after those asked before) and starts it if idle.
    fn enqueue(self: &Shared, account: &str, tool: Tool) {
        let account = account.to_string();
        {
            self.show_card(&account, tool, Some(CardState::Importing { done: 0, total: 0 }));
            let start = {
                let Ok(mut q) = QUEUE.lock() else { return };
                q.ask(&account, tool)
            };
            if start {
                let ctl = self.clone();
                let spawned = std::thread::Builder::new().name("history-import".into()).spawn(move || {
                    super::social::lower_priority();
                    loop {
                        let next = {
                            let Ok(mut q) = QUEUE.lock() else { return };
                            q.next()
                        };
                        let Some((account, tool)) = next else { break };
                        ctl.import_one(&account, tool);
                    }
                });
                if spawned.is_err() {
                    if let Ok(mut q) = QUEUE.lock() {
                        *q = Queue { waiting: Vec::new(), busy: false, running: None };
                    }
                    self.update(|s| set_card(&mut s.db_import, tool, None));
                    spawned.map(drop).or_log("a thread could not be started");
                }
            }
        }
    }

    fn import_one(self: &Shared, account: &str, tool: Tool) {
        let Some(path) = hs::detected(account).into_iter().find(|(t, _)| *t == tool).map(|(_, p)| p) else {
            self.show_card(account, tool, None);
            return;
        };
        let Ok(mut conn) = hs::open_account(account) else {
            self.show_card(account, tool, Some(CardState::Failed { why: Why::Store }));
            return;
        };
        let mut shown = Instant::now() - PROGRESS_EVERY;
        let got = hi::import(&mut conn, account, tool, &path, now(), &self.quitting, &mut |done, total| {
            if shown.elapsed() >= PROGRESS_EVERY || done == total {
                shown = Instant::now();
                self.show_card(account, tool, Some(CardState::Importing { done, total }));
            }
        });
        let state = match got {
            Ok(imported) => {
                orbiters_core::log_info!(
                    "history: {tool} imported: {people} people, {visits} visits, {rows} rows in {ms} ms", // i18n: not shown (the log)
                    tool = tool.key(),
                    people = imported.people,
                    visits = imported.visits,
                    rows = imported.rows,
                    ms = imported.millis,
                );
                hs::set_meta(&conn, &format!("import_closed:{}", tool.key()), "0").or_log("a finished import's card could not be kept");
                self.history_warm(account);
                Some(CardState::Done { imported })
            }
            Err(hi::Failed::Stopped) => None,
            Err(hi::Failed::NoRoom(needed)) => Some(CardState::Failed { why: Why::NoRoom(needed) }),
            Err(hi::Failed::Unreadable(why)) => {
                orbiters_core::log_warn!("history: {tool} could not be read ({why})", tool = tool.key(), why = why); // i18n: not shown (the log)
                Some(CardState::Failed { why: Why::Unreadable })
            }
            Err(hi::Failed::Store) => Some(CardState::Failed { why: Why::Store }),
        };
        self.show_card(account, tool, state);
    }
}

/// VRCX-0 first (it continues VRCX's history), then its fork, VRCX and VRCNext.
fn order(tool: Tool) -> u8 {
    match tool {
        Tool::Vrcx0 => 0,
        Tool::Vrcx0Nanashi => 1,
        Tool::Vrcx => 2,
        Tool::Vrcnext => 3,
        Tool::N4n0 => 4,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Astra #6: a recorder imported once whose import of a grown database was stopped part way goes on, even while its
    /// card is not offered again (the look returned before checking).
    #[test]
    fn a_stopped_import_of_an_imported_recorder_goes_on() {
        let dir = std::env::temp_dir().join(format!("orbiters-db-import-look-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("VRCX.sqlite3");
        std::fs::write(&db, vec![0u8; 4096]).unwrap();
        let conn = hs::open(&dir.join("history.sqlite3")).unwrap();
        let done = hi::Imported { bytes: 4096, ..hi::Imported::default() };
        hs::set_meta(&conn, "imported:vrcx", &serde_json::to_string(&done).unwrap()).unwrap();
        hs::set_meta(&conn, "import_run:vrcx", "abc-10 5000").unwrap();
        let (_, resume) = look_in(&conn, "usr_00000000-1214-4a00-8000-00000000000f", vec![(Tool::Vrcx, db)]);
        assert_eq!(resume, vec![Tool::Vrcx]);
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Live check of part B: a look at Home while a stopped import went on asked for it again, and it ran twice.
    #[test]
    fn an_import_asked_while_it_runs_or_waits_runs_once() {
        let me = "usr_00000000-1214-4a00-8000-00000000000f";
        let mut q = Queue { waiting: Vec::new(), busy: false, running: None };
        assert!(q.ask(me, Tool::Vrcnext), "the thread starts");
        assert!(!q.ask(me, Tool::Vrcx));
        assert_eq!(q.next(), Some((me.to_string(), Tool::Vrcnext)));
        assert!(!q.ask(me, Tool::Vrcnext), "running: not again");
        assert!(!q.ask(me, Tool::Vrcx), "waiting: not twice");
        assert_eq!(q.next(), Some((me.to_string(), Tool::Vrcx)));
        assert_eq!(q.next(), None);
        assert!(!q.busy);
        assert!(q.ask(me, Tool::Vrcnext), "asked again after it ran: it runs again");
    }

    #[test]
    fn a_card_is_set_replaced_and_taken_away() {
        let mut s = Status::default();
        set_card(&mut s, Tool::Vrcx, Some(CardState::Importing { done: 0, total: 0 }));
        set_card(&mut s, Tool::Vrcnext, Some(CardState::Importing { done: 1, total: 2 }));
        set_card(&mut s, Tool::Vrcx, Some(CardState::Failed { why: Why::Store }));
        assert_eq!(s.cards.len(), 2);
        assert_eq!(s.cards[0].state, CardState::Failed { why: Why::Store });
        set_card(&mut s, Tool::Vrcx, None);
        assert_eq!(s.cards.iter().map(|c| c.tool).collect::<Vec<_>>(), vec![Tool::Vrcnext]);
    }
}
