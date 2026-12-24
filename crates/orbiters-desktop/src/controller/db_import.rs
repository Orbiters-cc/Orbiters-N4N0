//! Home's "Import database" (batch 1214, owner: "auto-detect if the user has VRCX, VRCNext or VRCX-0 … show an 'Import
//! database' card for each of them in the Home tab"): which recorders are on this computer and what their databases hold
//! for the followed VRChat account (counts and dates, no table read through), and one import at a time on a thread of
//! low priority, in transactions of a few thousand rows (`orbiters_core::history_import`). Presses for several recorders
//! wait their turn. A stopped import (the app quit) goes on where it was at the next press.

use super::{Controller, Shared};
use crate::parts::db_import::{Ask, Card, CardState, FileState, Imported, No, Once, Status, Tool, Why};
use orbiters_core::app_log::OrLog as _;
use orbiters_core::history_import as hi;
use orbiters_core::history_store as hs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The presses waiting for the importer, and whether it runs.
static QUEUE: Mutex<Queue> = Mutex::new(Queue { waiting: Vec::new(), busy: false, running: None });

/// What an import reads: a tool's database where the tool keeps it, or a file that was picked.
#[derive(Clone, Debug, PartialEq, Eq)]
enum What {
    Tool(Tool),
    File(hi::Picked),
}

impl What {
    /// Whether both read the same: a file is one, whoever asked for it (the person, or a look that found it cut short).
    fn same(&self, other: &What) -> bool {
        match (self, other) {
            (What::File(a), What::File(b)) => a.path == b.path,
            _ => self == other,
        }
    }
}

/// The importer's queue: the imports asked (whose, of what) in order, whether its thread runs, and the one it imports now.
struct Queue {
    waiting: Vec<(String, What)>,
    busy: bool,
    running: Option<(String, What)>,
}

impl Queue {
    /// Asks for `account`'s import of `what`, once: never again while it waits or runs (a second look at Home while a
    /// stopped import went on imported it twice). True when the thread is to be started.
    fn ask(&mut self, account: &str, what: What) -> bool {
        let same = |(a, w): &(String, What)| a == account && w.same(&what);
        if !self.waiting.iter().any(same) && !self.running.as_ref().is_some_and(same) {
            self.waiting.push((account.to_string(), what));
        }
        !std::mem::replace(&mut self.busy, true)
    }

    /// The next import, now running (the one before finished); none: the thread ends.
    fn next(&mut self) -> Option<(String, What)> {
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

/// What a look for the recorders found.
#[derive(Default)]
struct Look {
    /// A recorder not imported (or grown notably since) is offered with what it holds; one imported and not closed says what came in.
    cards: Vec<Card>,
    /// The recorders whose import stopped part way when the app quit.
    resume: Vec<Tool>,
    /// The picked files whose import stopped so, and whether there was one whose file is gone since.
    files: Vec<hi::Picked>,
    gone: bool,
    /// The smaller tools here, or imported once.
    once: Vec<Once>,
}

fn look(account: &str, stop: &AtomicBool) -> Look {
    let Ok(conn) = hs::open_account(account) else { return Look::default() };
    look_in(&conn, account, hi::here(account), stop)
}

/// [`look`] over the history `conn` with the recorders `found` on this computer.
fn look_in(conn: &hs::Store, account: &str, found: Vec<(Tool, PathBuf)>, stop: &AtomicBool) -> Look {
    let mut resume = Vec::new();
    let (files, gone) = hi::interrupted(conn);
    let folder = conn.path().map(PathBuf::from).and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default();
    let mut cards = Vec::new();
    let mut once: Vec<Once> = Tool::ALL
        .into_iter()
        .filter(|t| t.import_only())
        .map(|tool| Once { tool, here: found.iter().any(|(t, _)| *t == tool), imported: hi::imported(conn, tool), refused: None })
        .filter(|o| o.here || o.imported.is_some())
        .collect();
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
            let p = hi::preview(tool, &path, account, stop)?;
            if p.refused == Some(No::Unknown) {
                // A later N4N0 may know it.
                return Some(p);
            }
            hs::set_meta(conn, &key, &serde_json::to_string(&p).unwrap_or_default()).or_log("the import's preview could not be kept");
            Some(p)
        }) else {
            continue;
        };
        if let Some(no) = preview.refused {
            // Said in the settings: Home only offers what can be had.
            once.iter_mut().filter(|o| o.tool == tool).for_each(|o| o.refused = Some(no));
            continue;
        }
        if preview.people == 0 && preview.rows == 0 {
            continue;
        }
        let needed = hi::needed(bytes);
        let room = orbiters_core::disk::free_space(&folder).is_none_or(|free| free >= needed);
        cards.push(Card { tool, state: CardState::Offer { preview, room, needed } });
    }
    once.sort_by_key(|o| order(o.tool));
    Look { cards, resume, files, gone, once }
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
                        let Look { cards, resume, files, gone, once } = look(&account, &ctl.quitting);
                        let called = orbiters_core::vrchat_accounts::vrcx_called();
                        // Published only for the account still on show; another one is looked at instead.
                        if ctl.account_on_show().as_deref() == Some(account.as_str()) {
                            ctl.update(|s| {
                                // What was said of another account goes. A card importing or waiting stays as it is.
                                let was = if s.db_import.whose == account || s.db_import.whose.is_empty() { std::mem::take(&mut s.db_import) } else { Status::default() };
                                let busy: Vec<Card> = was.cards.into_iter().filter(|c| matches!(c.state, CardState::Importing { .. })).collect();
                                let mut cards: Vec<Card> = cards.into_iter().filter(|c| !busy.iter().any(|b| b.tool == c.tool)).collect();
                                cards.extend(busy);
                                cards.sort_by_key(|c| order(c.tool));
                                let file = was.file.or(gone.then_some(FileState::Failed { why: Why::Refused(No::Gone) }));
                                s.db_import = Status { looked: true, cards, once, file, whose: account.clone(), called };
                            });
                        }
                        // A stopped import goes on for the account it was of, never for whoever is on show now.
                        for tool in resume {
                            ctl.enqueue(&account, What::Tool(tool));
                        }
                        for file in files {
                            ctl.enqueue(&account, What::File(file));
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
            Ask::Import(tool) => self.enqueue(&account, What::Tool(tool)),
            // Another account came on show since it was asked for: whose history the file belongs into is asked again.
            Ask::File { account: asked, .. } | Ask::Mine { account: asked, .. } if asked != account => self.update(|s| {
                if s.db_import.whose != account {
                    s.db_import = Status { whose: account.clone(), called: std::mem::take(&mut s.db_import.called), ..Status::default() };
                }
                s.db_import.file = Some(FileState::Failed { why: Why::OtherShown });
            }),
            Ask::File { path, mine, .. } => self.enqueue(&account, What::File(hi::Picked { path, mine, again: false })),
            Ask::Mine { tool, .. } => {
                if let Some((_, path)) = hi::here(&account).into_iter().find(|(t, _)| *t == tool) {
                    self.enqueue(&account, What::File(hi::Picked { path, mine: true, again: false }));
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

    /// How an import stands: on its tool's card, or on the row a file is picked in.
    fn show(&self, account: &str, what: &What, state: Option<CardState>) {
        match what {
            What::Tool(tool) => self.show_card(account, *tool, state),
            What::File(_) => {
                let file = match state {
                    Some(CardState::Importing { done, total }) => Some(FileState::Reading { done, total }),
                    Some(CardState::Failed { why }) => Some(FileState::Failed { why }),
                    _ => None,
                };
                self.show_file(account, file);
            }
        }
    }

    fn show_file(&self, account: &str, file: Option<FileState>) {
        if self.account_on_show().as_deref() == Some(account) {
            self.update(|s| s.db_import.file = file);
        }
    }

    /// Puts `account`'s import of `what` in the importer's queue (after those asked before) and starts it if idle.
    fn enqueue(self: &Shared, account: &str, what: What) {
        let account = account.to_string();
        {
            self.show(&account, &what, Some(CardState::Importing { done: 0, total: 0 }));
            let start = {
                let Ok(mut q) = QUEUE.lock() else { return };
                q.ask(&account, what.clone())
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
                        let Some((account, what)) = next else { break };
                        ctl.import_one(&account, &what);
                    }
                });
                if spawned.is_err() {
                    if let Ok(mut q) = QUEUE.lock() {
                        *q = Queue { waiting: Vec::new(), busy: false, running: None };
                    }
                    self.show(&account, &what, None);
                    spawned.map(drop).or_log("a thread could not be started");
                }
            }
        }
    }

    fn import_one(self: &Shared, account: &str, what: &What) {
        let path = match what {
            What::Tool(tool) => hi::here(account).into_iter().find(|(t, _)| t == tool).map(|(_, p)| p),
            What::File(file) => Some(file.path.clone()),
        };
        let Some(path) = path else {
            self.show(account, what, None);
            return;
        };
        let Ok(mut conn) = hs::open_account(account) else {
            self.show(account, what, Some(CardState::Failed { why: Why::Store }));
            return;
        };
        let mut shown = Instant::now() - PROGRESS_EVERY;
        let mut progress = |done, total| {
            if shown.elapsed() >= PROGRESS_EVERY || done == total {
                shown = Instant::now();
                self.show(account, what, Some(CardState::Importing { done, total }));
            }
        };
        let got = match what {
            What::Tool(tool) => hi::import(&mut conn, account, *tool, &path, now(), &self.quitting, &mut progress).map(|imported| (*tool, imported)),
            What::File(file) => hi::import_file(&mut conn, account, file, now(), &self.quitting, &mut progress),
        };
        let key = match what {
            What::Tool(tool) => tool.key(),
            What::File(_) => "a file", // i18n: not shown (the log)
        };
        match got {
            Ok((tool, imported)) => {
                orbiters_core::log_info!(
                    "history: {tool} imported: {people} people, {visits} visits, {rows} rows in {ms} ms", // i18n: not shown (the log)
                    tool = tool.key(),
                    people = imported.people,
                    visits = imported.visits,
                    rows = imported.rows,
                    ms = imported.millis,
                );
                self.imported(account, &conn, what, tool, imported);
            }
            Err(hi::Failed::Stopped) => self.show(account, what, None),
            Err(failed) => {
                if let (What::File(file @ hi::Picked { mine: false, .. }), hi::Failed::Refused(No::Unsaid(tool))) = (what, &failed) {
                    orbiters_core::log_info!("history: a file says nothing of whose it is: asked"); // i18n: not shown (the log)
                    return self.show_file(account, Some(FileState::Whose { tool: *tool, path: file.path.clone(), account: account.to_string() }));
                }
                if let (What::Tool(tool), hi::Failed::Refused(no @ No::Unsaid(_))) = (what, &failed) {
                    // Its row in the settings asks.
                    self.show(account, what, None);
                    if self.account_on_show().as_deref() == Some(account) {
                        self.update(|s| s.db_import.once.iter_mut().filter(|o| o.tool == *tool).for_each(|o| o.refused = Some(*no)));
                    }
                    return;
                }
                let why = match failed {
                    hi::Failed::NoRoom(needed) => Why::NoRoom(needed),
                    hi::Failed::Unreadable(why) => {
                        orbiters_core::log_warn!("history: {tool} could not be read ({why})", tool = key, why = why); // i18n: not shown (the log)
                        Why::Unreadable
                    }
                    hi::Failed::Refused(no) => {
                        orbiters_core::log_warn!("history: {tool} was not imported ({why})", tool = key, why = no.word()); // i18n: not shown (the log)
                        if no == No::Unreadable { Why::Unreadable } else { Why::Refused(no) }
                    }
                    hi::Failed::Store | hi::Failed::Stopped => Why::Store,
                };
                self.show(account, what, Some(CardState::Failed { why }));
            }
        }
    }

    /// Says what came in, where it was asked: a tool's card on Home, or the row the file was picked in.
    fn imported(self: &Shared, account: &str, conn: &hs::Store, what: &What, tool: Tool, imported: Imported) {
        self.history_warm(account);
        let closed = matches!(what, What::File(_));
        hs::set_meta(conn, &format!("import_closed:{}", tool.key()), if closed { "1" } else { "0" }).or_log("a finished import's card could not be kept");
        if tool.import_only() && self.account_on_show().as_deref() == Some(account) {
            self.update(|s| {
                let once = &mut s.db_import.once;
                match once.iter_mut().find(|o| o.tool == tool) {
                    Some(o) => o.imported = Some(imported.clone()),
                    None => once.push(Once { tool, here: false, imported: Some(imported.clone()), refused: None }),
                }
                once.sort_by_key(|o| order(o.tool));
            });
        }
        if closed {
            self.show_file(account, Some(FileState::Done { tool, imported }));
        } else {
            self.show_card(account, tool, Some(CardState::Done { imported }));
        }
    }
}

/// VRCX-0 first (it continues VRCX's history), then its fork, VRCX and VRCNext, then the tools that are only imported.
fn order(tool: Tool) -> u8 {
    match tool {
        Tool::Vrcx0 => 0,
        Tool::Vrcx0Nanashi => 1,
        Tool::Vrcx => 2,
        Tool::Vrcnext => 3,
        Tool::Vrcm => 4,
        Tool::Vrcaa => 5,
        Tool::ActivityTools => 6,
        Tool::Timeline => 7,
        Tool::Albums => 8,
        Tool::PhotoN => 9,
        Tool::N4n0 => 10,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_core::locks::Locked as _;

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
        let Look { resume, .. } = look_in(&conn, "usr_00000000-1214-4a00-8000-00000000000f", vec![(Tool::Vrcx, db)], &AtomicBool::new(false));
        assert_eq!(resume, vec![Tool::Vrcx]);
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// VRC PhotoN's database, from its own statements, with one visit of `me`.
    fn photon_file(conn: &hs::Store, photon: &Path, me: &str) {
        conn.execute_batch(&format!(
            "ATTACH '{}' AS p;
             CREATE TABLE p.worlds (id INTEGER PRIMARY KEY AUTOINCREMENT, world_id TEXT NOT NULL UNIQUE, name TEXT, name_source TEXT, alias TEXT, first_seen TEXT NOT NULL, last_seen TEXT NOT NULL);
             CREATE TABLE p.sessions (id INTEGER PRIMARY KEY AUTOINCREMENT, log_file TEXT NOT NULL, started_at INTEGER NOT NULL, ended_at INTEGER, world_id INTEGER NOT NULL REFERENCES worlds(id), instance_id TEXT);
             CREATE TABLE p.session_players (id INTEGER PRIMARY KEY AUTOINCREMENT, session_id INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE, user_id TEXT NOT NULL, display_name TEXT NOT NULL, joined_at INTEGER NOT NULL, left_at INTEGER, UNIQUE(session_id, user_id));
             INSERT INTO p.worlds VALUES (1, 'wrld_00000000-0000-4000-8000-000000000001', 'One', NULL, NULL, '', '');
             INSERT INTO p.sessions VALUES (1, 'a', 1790000000, 1790003600, 1, '1');
             INSERT INTO p.session_players VALUES (1, 1, '{me}', 'Me', 1790000000, 1790003600);
             DETACH p;",
            photon.display()
        ))
        .unwrap();
    }

    /// Batch 1236, the whole way of a picked file: read for the account on show, said in its row and listed, and nothing of it on Home; one that is no
    /// database says so and leaves what was there; another account on show sees none of it.
    #[test]
    fn a_picked_file_comes_into_the_history_of_the_account_on_show() {
        let _alone = alone();
        let ctl = Controller::new(orbiters_core::settings::Settings::default());
        let me = format!("usr_{}", uuid::Uuid::new_v4());
        let on_show = |id: &str| ctl.update(|s| s.launcher.source = orbiters_core::launcher::Source::SignedIn { user_id: id.into(), name: "Me".into() });
        let until = |what: &str, f: &dyn Fn(&Status) -> bool| {
            let end = Instant::now() + Duration::from_secs(120);
            while !f(&ctl.view().db_import) {
                assert!(Instant::now() < end, "waited too long for {what}: {:?}", ctl.view().db_import);
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        let dir = std::env::temp_dir().join(format!("orbiters-db-import-file-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (file, bad) = (dir.join("a copy of something"), dir.join("holiday.db"));
        photon_file(&hs::open(&dir.join("other.sqlite3")).unwrap(), &file, &me);
        std::fs::write(&bad, "x".repeat(5000)).unwrap();

        on_show(&me);
        ctl.db_import(ask(file, &me));
        until("the import", &|s| matches!(&s.file, Some(FileState::Done { tool: Tool::PhotoN, imported }) if imported.visits == 1));
        let got = ctl.view().db_import.clone();
        assert!(got.cards.is_empty());
        assert_eq!(got.once.iter().map(|o| (o.tool, o.here)).collect::<Vec<_>>(), [(Tool::PhotoN, false)]);
        let stays = || hs::open_account(&me).unwrap().query_row("SELECT count(*) FROM stays WHERE source = 10", [], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!(stays(), 1);
        ctl.db_import(ask(bad, &me));
        until("the refusal", &|s| s.file == Some(FileState::Failed { why: Why::Refused(No::NotOne) }));
        assert_eq!(stays(), 1);
        // The next look keeps both, and one for another account has neither.
        ctl.db_import(Ask::Look);
        until("a look", &|s| s.looked && s.whose == me);
        assert!(ctl.view().db_import.once.len() == 1 && ctl.view().db_import.file.is_some());
        let other = format!("usr_{}", uuid::Uuid::new_v4());
        on_show(&other);
        ctl.db_import(Ask::Look);
        until("the other's look", &|s| s.whose == other);
        assert!(ctl.view().db_import.once.is_empty() && ctl.view().db_import.file.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Batch 1236: a smaller tool's database here is offered with what it holds; one that cannot be had is not offered on Home and says why in the
    /// settings, without being read again at every look; one imported from a file is listed though nothing of it is here.
    #[test]
    fn the_smaller_tools_are_offered_refused_and_remembered() {
        let me = "usr_00000000-1214-4a00-8000-00000000000f";
        let dir = std::env::temp_dir().join(format!("orbiters-db-import-once-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let conn = hs::open(&dir.join("history.sqlite3")).unwrap();
        let photon = dir.join("library.db");
        // VRC PhotoN's own statements.
        photon_file(&conn, &photon, me);
        let bad = dir.join("vrcm.db");
        std::fs::write(&bad, "not a database at all, only some text that is long enough".repeat(40)).unwrap();
        let done = hi::Imported { at: 5, ..hi::Imported::default() };
        hs::set_meta(&conn, "imported:vrcaa", &serde_json::to_string(&done).unwrap()).unwrap();
        let found = vec![(Tool::PhotoN, photon), (Tool::Vrcm, bad.clone())];
        let Look { cards, resume, once, .. } = look_in(&conn, me, found.clone(), &AtomicBool::new(false));
        assert!(resume.is_empty());
        assert_eq!(cards.iter().map(|c| c.tool).collect::<Vec<_>>(), [Tool::PhotoN], "{cards:?}");
        assert!(matches!(&cards[0].state, CardState::Offer { preview, .. } if preview.visits == 1));
        assert_eq!(once.iter().map(|o| (o.tool, o.here, o.imported.is_some(), o.refused)).collect::<Vec<_>>(), [
            (Tool::Vrcm, true, false, Some(No::NotOne)),
            (Tool::Vrcaa, false, true, None),
            (Tool::PhotoN, true, false, None),
        ]);
        // The same size: known from the last look.
        std::fs::write(&bad, "x".repeat(std::fs::metadata(&bad).unwrap().len() as usize)).unwrap();
        assert!(hs::meta(&conn, "import_preview3:vrcm").is_some());
        assert_eq!(look_in(&conn, me, found, &AtomicBool::new(false)).once[0].refused, Some(No::NotOne));
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The importer is one for the whole program and reports to the controller that started it: one test at a time, begun when it is idle.
    fn alone() -> std::sync::MutexGuard<'static, ()> {
        static ONE: Mutex<()> = Mutex::new(());
        let one = ONE.locked();
        while QUEUE.lock().unwrap().busy {
            std::thread::sleep(Duration::from_millis(5));
        }
        one
    }

    fn ask(path: PathBuf, account: &str) -> Ask {
        Ask::File { path, account: account.into(), mine: false }
    }

    /// A folder of a test's own, gone with it.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let dir = std::env::temp_dir().join(format!("orbiters-db-import-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Folder(dir)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// The import of a picked file was cut short by a quit: the next look goes on with that file, never with the database the tool has here; once
    /// the file is gone, it says so until one is picked.
    #[test]
    fn a_picked_import_cut_short_goes_on_with_its_own_file() {
        let me = "usr_00000000-1214-4a00-8000-00000000000f";
        let dir = Folder::new("cut");
        let mut conn = hs::open(&dir.0.join("history.sqlite3")).unwrap();
        let (installed, picked) = (dir.0.join("library.db"), dir.0.join("picked.db"));
        photon_file(&conn, &installed, me);
        photon_file(&conn, &picked, me);
        let stop = AtomicBool::new(false);
        let file = hi::Picked { path: picked.clone(), ..Default::default() };
        let got = hi::import_file(&mut conn, me, &file, 1_790_100_000, &stop, &mut |_, _| stop.store(true, Ordering::Relaxed));
        assert_eq!(got.unwrap_err(), hi::Failed::Stopped);
        let look = |conn: &hs::Store| look_in(conn, me, vec![(Tool::PhotoN, installed.clone())], &AtomicBool::new(false));
        let Look { resume, files, gone, .. } = look(&conn);
        assert_eq!((resume, files.clone(), gone), (vec![], vec![hi::Picked { again: true, ..file }], false), "the tool's own database was never asked for");
        std::fs::remove_file(&picked).unwrap();
        let got = hi::import_file(&mut conn, me, &files[0], 1_790_100_000, &AtomicBool::new(false), &mut |_, _| {});
        assert_eq!(got.unwrap_err(), hi::Failed::Refused(No::Gone));
        let Look { resume, files, gone, .. } = look(&conn);
        assert_eq!((resume, files, gone), (vec![], vec![], true));
    }

    /// The account on show changed while the file window was open: the file goes into nobody's history, and the row says to choose again.
    #[test]
    fn a_file_chosen_for_another_account_is_asked_for_again() {
        let _alone = alone();
        let ctl = Controller::new(orbiters_core::settings::Settings::default());
        let (first, second) = (format!("usr_{}", uuid::Uuid::new_v4()), format!("usr_{}", uuid::Uuid::new_v4()));
        let on_show = |id: &str| ctl.update(|s| s.launcher.source = orbiters_core::launcher::Source::SignedIn { user_id: id.into(), name: "Me".into() });
        let dir = Folder::new("whose");
        let file = dir.0.join("f");
        photon_file(&hs::open(&dir.0.join("other.sqlite3")).unwrap(), &file, &second);
        on_show(&first);
        // The window opens here, for the first one.
        on_show(&second);
        ctl.db_import(ask(file, &first));
        assert_eq!(ctl.view().db_import.file, Some(FileState::Failed { why: Why::OtherShown }));
        assert!(!QUEUE.lock().unwrap().waiting.iter().any(|(a, _)| *a == first || *a == second));
        // The look the other account starts leaves it there.
        ctl.db_import(Ask::Look);
        let end = Instant::now() + Duration::from_secs(120);
        while !ctl.view().db_import.looked {
            assert!(Instant::now() < end);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(ctl.view().db_import.file, Some(FileState::Failed { why: Why::OtherShown }));
        for id in [&first, &second] {
            let n: i64 = hs::open_account(id).unwrap().query_row("SELECT count(*) FROM stays", [], |r| r.get(0)).unwrap();
            assert_eq!(n, 0);
        }
    }

    /// A file that does not say whose it is comes in only once the person said that it is theirs.
    #[test]
    fn a_file_that_does_not_say_whose_it_is_is_asked_about() {
        let _alone = alone();
        let ctl = Controller::new(orbiters_core::settings::Settings::default());
        let me = format!("usr_{}", uuid::Uuid::new_v4());
        ctl.update(|s| s.launcher.source = orbiters_core::launcher::Source::SignedIn { user_id: me.clone(), name: "Me".into() });
        let dir = Folder::new("unsaid");
        let file = dir.0.join("f");
        hs::open(&dir.0.join("other.sqlite3")).unwrap().execute_batch(&format!(
            "ATTACH '{}' AS p;
             CREATE TABLE p.ActivityLogs (ID INTEGER PRIMARY KEY AUTOINCREMENT, ActivityType INTEGER, Timestamp TEXT, NotificationID TEXT, UserID TEXT, UserName TEXT, WorldID TEXT, WorldName TEXT);
             INSERT INTO p.ActivityLogs (ActivityType, Timestamp, WorldID, WorldName) VALUES (0, '2026-09-21 14:13:20', 'wrld_00000000-0000-4000-8000-000000000001:1', 'One');
             DETACH p;",
            file.display()
        )).unwrap();
        let until = |f: &dyn Fn(&FileState) -> bool| {
            let end = Instant::now() + Duration::from_secs(120);
            while !ctl.view().db_import.file.as_ref().is_some_and(f) {
                assert!(Instant::now() < end, "{:?}", ctl.view().db_import);
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        let stays = || hs::open_account(&me).unwrap().query_row("SELECT count(*) FROM stays", [], |r| r.get::<_, i64>(0)).unwrap();
        ctl.db_import(ask(file.clone(), &me));
        until(&|s| *s == FileState::Whose { tool: Tool::ActivityTools, path: file.clone(), account: me.clone() });
        assert_eq!(stays(), 0);
        ctl.db_import(Ask::File { path: file.clone(), account: me.clone(), mine: true });
        until(&|s| matches!(s, FileState::Done { tool: Tool::ActivityTools, imported } if imported.visits == 1));
        assert_eq!(stays(), 1);
    }

    /// Live check of part B: a look at Home while a stopped import went on asked for it again, and it ran twice.
    #[test]
    fn an_import_asked_while_it_runs_or_waits_runs_once() {
        let me = "usr_00000000-1214-4a00-8000-00000000000f";
        let mut q = Queue { waiting: Vec::new(), busy: false, running: None };
        assert!(q.ask(me, What::Tool(Tool::Vrcnext)), "the thread starts");
        assert!(!q.ask(me, What::Tool(Tool::Vrcx)));
        assert_eq!(q.next(), Some((me.to_string(), What::Tool(Tool::Vrcnext))));
        assert!(!q.ask(me, What::Tool(Tool::Vrcnext)), "running: not again");
        assert!(!q.ask(me, What::Tool(Tool::Vrcx)), "waiting: not twice");
        assert_eq!(q.next(), Some((me.to_string(), What::Tool(Tool::Vrcx))));
        // A file is asked for as the tools are, and each file of its own.
        let file = |name: &str| What::File(hi::Picked { path: name.into(), ..Default::default() });
        assert!(!q.ask(me, file("one.db")));
        q.ask(me, What::File(hi::Picked { path: "one.db".into(), mine: false, again: true }));
        q.ask(me, file("two.db"));
        assert_eq!(q.next(), Some((me.to_string(), file("one.db"))));
        assert_eq!(q.next(), Some((me.to_string(), file("two.db"))));
        assert_eq!(q.next(), None);
        assert!(!q.busy);
        assert!(q.ask(me, What::Tool(Tool::Vrcnext)), "asked again after it ran: it runs again");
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
