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
static QUEUE: Mutex<(Vec<(String, Tool)>, bool)> = Mutex::new((Vec::new(), false));
/// One look for the recorders at a time.
static LOOKING: AtomicBool = AtomicBool::new(false);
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
    let mut resume = Vec::new();
    let folder = conn.path().map(std::path::PathBuf::from).and_then(|p| p.parent().map(std::path::Path::to_path_buf)).unwrap_or_default();
    let mut cards = Vec::new();
    for (tool, path) in hs::detected(account) {
        let bytes = hi::size_with_wal(&path);
        if let Some(imported) = hi::imported(&conn, tool).filter(|_| !hi::to_offer(&conn, tool, bytes)) {
            if hs::meta(&conn, &format!("import_closed:{}", tool.key())).as_deref() != Some("1") {
                cards.push(Card { tool, state: CardState::Done { imported } });
            }
            continue;
        }
        // What it holds, read again only when its size changed.
        let key = format!("import_preview3:{}", tool.key());
        let cached = hs::meta(&conn, &key).and_then(|v| serde_json::from_str::<hi::Preview>(&v).ok()).filter(|p| p.bytes == bytes);
        let Some(preview) = cached.or_else(|| {
            let p = hi::preview(tool, &path, account)?;
            hs::set_meta(&conn, &key, &serde_json::to_string(&p).unwrap_or_default()).or_log("the import's preview could not be kept");
            Some(p)
        }) else {
            continue;
        };
        if preview.people == 0 && preview.rows == 0 {
            continue;
        }
        if hi::unfinished(&conn, tool) {
            resume.push(tool);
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
                    return;
                }
                let ctl = self.clone();
                let spawned = std::thread::Builder::new().name("history-look".into()).spawn(move || {
                    super::social::lower_priority();
                    let (cards, resume) = look(&account);
                    ctl.update(|s| {
                        // A card importing or waiting stays as it is.
                        let busy: Vec<Card> = s.db_import.cards.iter().filter(|c| matches!(c.state, CardState::Importing { .. })).cloned().collect();
                        let mut cards: Vec<Card> = cards.into_iter().filter(|c| !busy.iter().any(|b| b.tool == c.tool)).collect();
                        cards.extend(busy);
                        cards.sort_by_key(|c| order(c.tool));
                        s.db_import = Status { looked: true, cards };
                    });
                    LOOKING.store(false, Ordering::Release);
                    for tool in resume {
                        ctl.db_import(Ask::Import(tool));
                    }
                });
                if spawned.is_err() {
                    LOOKING.store(false, Ordering::Release);
                    spawned.map(drop).or_log("a thread could not be started");
                }
            }
            Ask::Import(tool) => {
                self.update(|s| set_card(&mut s.db_import, tool, Some(CardState::Importing { done: 0, total: 0 })));
                let start = {
                    let Ok(mut q) = QUEUE.lock() else { return };
                    if !q.0.iter().any(|(a, t)| *a == account && *t == tool) {
                        q.0.push((account, tool));
                    }
                    !std::mem::replace(&mut q.1, true)
                };
                if start {
                    let ctl = self.clone();
                    let spawned = std::thread::Builder::new().name("history-import".into()).spawn(move || {
                        super::social::lower_priority();
                        loop {
                            let next = {
                                let Ok(mut q) = QUEUE.lock() else { return };
                                if q.0.is_empty() {
                                    q.1 = false;
                                    None
                                } else {
                                    Some(q.0.remove(0))
                                }
                            };
                            let Some((account, tool)) = next else { break };
                            ctl.import_one(&account, tool);
                        }
                    });
                    if spawned.is_err() {
                        if let Ok(mut q) = QUEUE.lock() {
                            *q = (Vec::new(), false);
                        }
                        self.update(|s| set_card(&mut s.db_import, tool, None));
                        spawned.map(drop).or_log("a thread could not be started");
                    }
                }
            }
            Ask::Close(tool) => {
                if let Ok(conn) = hs::open_account(&account) {
                    hs::set_meta(&conn, &format!("import_closed:{}", tool.key()), "1").or_log("a finished import's card could not be closed");
                }
                self.update(|s| set_card(&mut s.db_import, tool, None));
            }
        }
    }

    fn import_one(self: &Shared, account: &str, tool: Tool) {
        let Some(path) = hs::detected(account).into_iter().find(|(t, _)| *t == tool).map(|(_, p)| p) else {
            self.update(|s| set_card(&mut s.db_import, tool, None));
            return;
        };
        let Ok(mut conn) = hs::open_account(account) else {
            self.update(|s| set_card(&mut s.db_import, tool, Some(CardState::Failed { why: Why::Store })));
            return;
        };
        let mut shown = Instant::now() - PROGRESS_EVERY;
        let got = hi::import(&mut conn, account, tool, &path, now(), &self.quitting, &mut |done, total| {
            if shown.elapsed() >= PROGRESS_EVERY || done == total {
                shown = Instant::now();
                self.update(|s| set_card(&mut s.db_import, tool, Some(CardState::Importing { done, total })));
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
        self.update(|s| set_card(&mut s.db_import, tool, state));
    }
}

/// VRCX-0 first (it continues VRCX's history), then VRCX, then VRCNext.
fn order(tool: Tool) -> u8 {
    match tool {
        Tool::Vrcx0 => 0,
        Tool::Vrcx => 1,
        Tool::Vrcnext => 2,
        Tool::N4n0 => 3,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
