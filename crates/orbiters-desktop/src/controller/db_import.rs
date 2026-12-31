//! Home's "Import database" (batch 1214, owner: "auto-detect if the user has VRCX, VRCNext or VRCX-0 … show an 'Import
//! database' card for each of them in the Home tab"): which recorders are on this computer and what their databases hold
//! for the followed VRChat account (counts and dates, no table read through), and one import at a time on a thread of
//! low priority, in transactions of a few thousand rows (`orbiters_core::history_import`). Presses for several recorders
//! wait their turn. A stopped import (the app quit) goes on where it was at the next press.
//!
//! The smaller tools (`orbiters_core::foreign`, batch 1236) go through the same queue: their own databases, files that are picked, and what is taken out
//! again. What does not say whose it is waits here as the private copy it is ([`ASKED`]) until the person says so.

use super::{Controller, Shared};
use crate::parts::db_import::{Ask, Card, CardState, FileState, Imported, No, Once, Removing, Status, Tool, Why};
use orbiters_core::app_log::{OrLog as _, Word};
use orbiters_core::foreign;
use orbiters_core::history_import as hi;
use orbiters_core::history_store as hs;
use orbiters_core::locks::Locked as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant, UNIX_EPOCH};

/// The presses waiting for the importer, and whether it runs.
static QUEUE: Mutex<Queue> = Mutex::new(Queue { waiting: Vec::new(), busy: false, running: None });

/// One thing the importer does. A yes is of one content (`id`), and no other press stands for it.
#[derive(Clone, Debug, PartialEq, Eq)]
enum What {
    /// Import a tool's database from where the tool keeps it.
    Tool(Tool),
    /// Import a file that was picked.
    File(PathBuf),
    /// Import the one with this content: they said that it is theirs.
    Mine { tool: Tool, id: String, picked: bool },
    /// Go on with an import of a smaller tool that was cut short.
    Resume(Tool),
    /// Take out what came from a smaller tool.
    Remove(Tool),
}

/// The importer's queue: what was asked (whose, what) in order, whether its thread runs, and what it does now.
struct Queue {
    waiting: Vec<(String, What)>,
    busy: bool,
    running: Option<(String, What)>,
}

impl Queue {
    /// Asks for `what` with `account`'s history, once: never again while it waits or runs (a second look at Home while a
    /// stopped import went on imported it twice). True when the thread is to be started.
    fn ask(&mut self, account: &str, what: What) -> bool {
        let same = |(a, w): &(String, What)| a == account && *w == what;
        if !self.waiting.iter().any(same) && !self.running.as_ref().is_some_and(same) {
            self.waiting.push((account.to_string(), what));
        }
        !std::mem::replace(&mut self.busy, true)
    }

    /// The next one, now running (the one before finished); none: the thread ends.
    fn next(&mut self) -> Option<(String, What)> {
        self.running = (!self.waiting.is_empty()).then(|| self.waiting.remove(0));
        self.busy = self.running.is_some();
        self.running.clone()
    }
}

/// A private copy that does not say whose it is, while the person is asked: what they are asked about is what is imported.
struct Asked {
    account: String,
    picked: bool,
    held: foreign::Held,
    /// They said that it is theirs: it waits for the importer, whatever comes on show or is picked meanwhile.
    yes: bool,
}

static ASKED: Mutex<Vec<Asked>> = Mutex::new(Vec::new());

/// Keeps `new` for the answer, in the place of the one asked about there before.
fn keep_asking(new: Asked) {
    ASKED.locked().retain(|a| a.yes || !(a.account == new.account && a.picked == new.picked && (a.picked || a.held.tool == new.held.tool)));
    ASKED.locked().push(new);
}

/// Notes the yes about the one with this content; whether it is there.
fn said_yes(account: &str, tool: Tool, id: &str, picked: bool) -> bool {
    let mut asked = ASKED.locked();
    let one = asked.iter_mut().find(|a| a.account == account && a.picked == picked && a.held.tool == tool && a.held.id == id);
    one.map(|a| a.yes = true).is_some()
}

/// Takes the one with this content that was answered with `yes`: to import it, or to throw it away.
fn answered(account: &str, tool: Tool, id: &str, picked: bool, yes: bool) -> Option<foreign::Held> {
    let mut asked = ASKED.locked();
    let i = asked.iter().position(|a| a.yes == yes && a.account == account && a.picked == picked && a.held.tool == tool && a.held.id == id)?;
    Some(asked.remove(i).held)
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
    /// What an end of the app stopped part way.
    resume: Vec<What>,
    /// The smaller tools here, or with something in the history.
    once: Vec<Once>,
    /// The copy of a picked file whose import was stopped is gone.
    gone: bool,
}

fn look(account: &str, stop: &AtomicBool) -> Look {
    let Ok(conn) = hs::open_account(account) else { return Look::default() };
    look_in(&conn, account, hi::here(account), stop)
}

/// [`look`] over the history `conn` with the recorders `found` on this computer.
fn look_in(conn: &hs::Store, account: &str, found: Vec<(Tool, PathBuf)>, stop: &AtomicBool) -> Look {
    let mut out = Look { gone: foreign::gone(conn), ..Look::default() };
    out.resume.extend(foreign::interrupted(conn).into_iter().map(What::Resume));
    let folder = conn.path().map(PathBuf::from).and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default();
    for tool in Tool::ALL.into_iter().filter(|t| t.import_only()) {
        let path = found.iter().find(|(t, _)| *t == tool).map(|(_, p)| p.as_path());
        if let Some((once, card)) = small(conn, account, tool, path, stop) {
            out.once.push(once);
            out.cards.extend(card);
        }
    }
    out.once.sort_by_key(|o| order(o.tool));
    for (tool, path) in found.into_iter().filter(|(t, _)| !t.import_only()) {
        let bytes = hi::size_with_wal(&path);
        // An import stopped part way goes on, also one of a recorder already imported once (Astra #6).
        if hi::unfinished(conn, tool) {
            out.resume.push(What::Tool(tool));
        }
        if let Some(imported) = hi::imported(conn, tool).filter(|_| !hi::to_offer(conn, tool, bytes)) {
            if closed(conn, tool).as_deref() != Some("1") {
                out.cards.push(Card { tool, state: CardState::Done { imported } });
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
        out.cards.push(Card { tool, state: CardState::Offer { preview, room, needed } });
    }
    out
}

fn closed(conn: &hs::Store, tool: Tool) -> Option<String> {
    hs::meta(conn, &format!("import_closed:{}", tool.key()))
}

/// The card of a finished import is not shown (`"1"`), or was not closed yet (`"0"`); of a tool whose rows were taken out nothing is offered either ([`REMOVED`]).
fn close(conn: &hs::Store, tool: Tool, how: &str) {
    hs::set_meta(conn, &format!("import_closed:{}", tool.key()), how).or_log("a finished import's card could not be kept");
}

const REMOVED: &str = "removed"; // i18n: not shown (a stored word)

/// What was seen in a smaller tool's own database, kept as long as neither that nor N4N0 changes: a look copies all of it.
#[derive(serde::Serialize, serde::Deserialize)]
struct Seen {
    of: String,
    look: hi::Preview,
    asks: bool,
}

/// What the file at `path` is now, without reading it.
fn stamp(path: &Path) -> String {
    let mut of = env!("CARGO_PKG_VERSION").to_string();
    let mut wal = path.as_os_str().to_owned();
    wal.push("-wal"); // i18n: not shown (a file name's end)
    for file in [path, Path::new(&wal)] {
        let m = std::fs::metadata(file).ok();
        let at = m.as_ref().and_then(|m| m.modified().ok()?.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis());
        of += &format!(" {}:{at}", m.map_or(0, |m| m.len()));
    }
    of
}

fn seen(conn: &hs::Store, account: &str, tool: Tool, path: &Path, stop: &AtomicBool) -> Option<Seen> {
    let (key, of) = (format!("import_look:{}", tool.key()), stamp(path)); // i18n: not shown (a key)
    if let Some(seen) = hs::meta(conn, &key).and_then(|v| serde_json::from_str::<Seen>(&v).ok()).filter(|s| s.of == of) {
        return Some(seen);
    }
    let seen = match foreign::take(conn, account, path, Some(tool), now(), stop) {
        Ok(held) => Seen { of, look: held.look.clone(), asks: held.ask },
        Err(No::Stopped) => return None,
        Err(no) => Seen { of, look: hi::Preview { refused: Some(no), ..hi::Preview::default() }, asks: false },
    };
    // These may be otherwise the next time.
    if !matches!(seen.look.refused, Some(No::Space(_) | No::Unreadable)) {
        hs::set_meta(conn, &key, &serde_json::to_string(&seen).unwrap_or_default()).or_log("the import's preview could not be kept");
    }
    Some(seen)
}

/// What there is to say of a smaller tool, and its card on Home: none when nothing of it is here and nothing came from it.
fn small(conn: &hs::Store, account: &str, tool: Tool, path: Option<&Path>, stop: &AtomicBool) -> Option<(Once, Option<Card>)> {
    let came = foreign::came_from(conn, account, tool);
    if path.is_none() && !came.any {
        return None;
    }
    let before = hi::imported(conn, tool);
    // All of it was taken out again, here or on another computer: the settings' row stays, Home does not bring it up again.
    let removed = !came.any && (before.is_some() || closed(conn, tool).as_deref() == Some(REMOVED));
    let mut once = Once { here: path.is_some(), imported: before.filter(|_| came.any), came, ..Once::of(tool) };
    let Some(path) = path else { return Some((once, None)) };
    if let Some(imported) = once.imported.clone().filter(|_| !hi::to_offer(conn, tool, hi::size_with_wal(path))) {
        let card = (closed(conn, tool).as_deref() != Some("1")).then_some(Card { tool, state: CardState::Done { imported } });
        return Some((once, card));
    }
    let Some(seen) = seen(conn, account, tool, path, stop) else { return Some((once, None)) };
    once.refused = seen.look.refused;
    // Home offers only what can be had without a question.
    let offer = !removed && !seen.asks && seen.look.refused.is_none();
    let needed = hi::needed(seen.look.bytes);
    let card = offer.then(|| {
        let room = conn.path().and_then(|p| orbiters_core::disk::free_space(Path::new(p).parent()?)).is_none_or(|free| free >= needed);
        Card { tool, state: CardState::Offer { preview: seen.look, room, needed } }
    });
    Some((once, card))
}

impl Controller {
    /// Home's "Import database" cards and the settings' rows of the smaller tools: look for the recorders, import one (after those asked before) or a
    /// file, close a finished card, take out again what came from a smaller tool.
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
                        let Look { cards, resume, once, gone } = look(&account, &ctl.quitting);
                        let called = cards.iter().any(|c| c.tool == Tool::Vrcx).then(orbiters_core::vrchat_accounts::vrcx_called);
                        // Published only for the account still on show; another one is looked at instead.
                        if ctl.account_on_show().as_deref() == Some(account.as_str()) {
                            // What another account was asked is asked again when its file is chosen again.
                            ASKED.locked().retain(|a| a.yes || a.account == account);
                            ctl.update(|s| {
                                let mut was = std::mem::take(&mut s.db_import);
                                let called = called.unwrap_or_else(|| std::mem::take(&mut was.called));
                                if was.whose != account && !was.whose.is_empty() {
                                    was = Status::default();
                                }
                                // A card importing or waiting stays as it is, and so does what a row asks or does.
                                let busy: Vec<Card> = was.cards.into_iter().filter(|c| matches!(c.state, CardState::Importing { .. })).collect();
                                let mut cards: Vec<Card> = cards.into_iter().filter(|c| !busy.iter().any(|b| b.tool == c.tool)).collect();
                                cards.extend(busy);
                                cards.sort_by_key(|c| order(c.tool));
                                let mut once = once;
                                for (o, old) in once.iter_mut().filter_map(|o| was.once.iter().find(|w| w.tool == o.tool).map(|w| (o, w))) {
                                    o.asks = old.asks.clone().filter(|_| o.here);
                                    o.removing = old.removing;
                                }
                                let file = was.file.or(gone.then_some(FileState::Failed { why: Why::Refused(No::Gone) }));
                                s.db_import = Status { looked: true, cards, once, file, whose: account.clone(), called };
                            });
                        }
                        // A stopped import goes on for the account it was of, never for whoever is on show now.
                        for what in resume {
                            ctl.enqueue(&account, what);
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
            // Another account came on show since it was asked for: whose history the file belongs into is asked again.
            Ask::File { account: asked, .. } | Ask::Mine { account: asked, .. } if asked != account => self.update(|s| {
                if s.db_import.whose != account {
                    s.db_import = Status { whose: account.clone(), called: std::mem::take(&mut s.db_import.called), ..Status::default() };
                }
                s.db_import.file = Some(FileState::Failed { why: Why::OtherShown });
            }),
            // A press on what was shown of another account: the look for this one says what there is.
            Ask::Import { account: asked, .. } | Ask::Close { account: asked, .. } | Ask::Remove { account: asked, .. } if asked != account => {}
            Ask::Import { tool, .. } => self.enqueue(&account, What::Tool(tool)),
            Ask::File { path, .. } => self.enqueue(&account, What::File(path)),
            Ask::Mine { tool, id, picked, yes: true, .. } => {
                if said_yes(&account, tool, &id, picked) {
                    self.enqueue(&account, What::Mine { tool, id, picked });
                } else {
                    self.asks_no_more(&account, tool, picked);
                }
            }
            Ask::Mine { tool, id, picked, yes: false, .. } => {
                drop(answered(&account, tool, &id, picked, false));
                self.asks_no_more(&account, tool, picked);
            }
            Ask::Remove { tool, .. } => self.enqueue(&account, What::Remove(tool)),
            Ask::Close { tool, .. } => {
                if let Ok(conn) = hs::open_account(&account) {
                    close(&conn, tool, "1");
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
            self.update(|s| {
                s.db_import.now_of(account);
                set_card(&mut s.db_import, tool, state);
            });
        }
    }

    fn show_file(&self, account: &str, file: Option<FileState>) {
        if self.account_on_show().as_deref() == Some(account) {
            self.update(|s| {
                s.db_import.now_of(account);
                s.db_import.file = file;
            });
        }
    }

    /// Changes the row of a smaller tool, made when there is none yet.
    fn show_once(&self, account: &str, tool: Tool, change: impl FnOnce(&mut Once)) {
        if self.account_on_show().as_deref() != Some(account) {
            return;
        }
        self.update(|s| {
            s.db_import.now_of(account);
            let once = &mut s.db_import.once;
            let i = once.iter().position(|o| o.tool == tool).unwrap_or_else(|| {
                once.push(Once::of(tool));
                once.len() - 1
            });
            change(&mut once[i]);
            once.retain(|o| o.here || o.came.any || o.asks.is_some());
            once.sort_by_key(|o| order(o.tool));
        });
    }

    fn asks_no_more(&self, account: &str, tool: Tool, picked: bool) {
        if picked {
            self.show_file(account, None);
        } else {
            self.show_once(account, tool, |o| o.asks = None);
        }
    }

    /// How an import stands: on its tool's card, or on the row a file is picked in.
    fn show(&self, account: &str, what: &What, state: Option<CardState>) {
        match what {
            What::Tool(tool) | What::Resume(tool) | What::Mine { tool, picked: false, .. } => self.show_card(account, *tool, state),
            What::File(_) | What::Mine { .. } => {
                let file = match state {
                    Some(CardState::Importing { done, total }) => Some(FileState::Reading { done, total }),
                    Some(CardState::Failed { why }) => Some(FileState::Failed { why }),
                    _ => None,
                };
                self.show_file(account, file);
            }
            What::Remove(tool) => self.show_once(account, *tool, |o| {
                o.removing = match state {
                    Some(CardState::Importing { .. }) => Some(Removing::Running),
                    Some(CardState::Failed { .. }) => Some(Removing::Failed),
                    _ => None,
                }
            }),
        }
    }

    /// Puts what `account` asked in the importer's queue (after what was asked before) and starts it if idle.
    fn enqueue(self: &Shared, account: &str, what: What) {
        let account = account.to_string();
        // One that goes on says so once it does: it may be the one that runs now.
        if !matches!(what, What::Resume(_)) {
            self.show(&account, &what, Some(CardState::Importing { done: 0, total: 0 }));
        }
        if !QUEUE.locked().ask(&account, what.clone()) {
            return;
        }
        let ctl = self.clone();
        let spawned = std::thread::Builder::new().name("history-import".into()).spawn(move || {
            super::social::lower_priority();
            loop {
                let next = QUEUE.locked().next();
                let Some((account, what)) = next else { break };
                ctl.do_one(&account, &what);
            }
        });
        if spawned.is_err() {
            *QUEUE.locked() = Queue { waiting: Vec::new(), busy: false, running: None };
            self.show(&account, &what, None);
            spawned.map(drop).or_log("a thread could not be started");
        }
    }

    fn do_one(self: &Shared, account: &str, what: &What) {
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
            What::Remove(tool) => return self.remove_one(account, &conn, what, *tool),
            What::Tool(tool) => {
                let Some(path) = hi::here(account).into_iter().find(|(t, _)| t == tool).map(|(_, p)| p) else {
                    return self.show(account, what, None);
                };
                if tool.import_only() {
                    match self.taken(account, &conn, &path, Some(*tool)) {
                        Ok(None) => return self.show(account, what, None),
                        Ok(Some(held)) => foreign::import(&conn, account, &held, false, false, now(), &self.quitting, &mut progress).map(|i| Some((*tool, i))),
                        Err(no) => Err(no.into()),
                    }
                } else {
                    hi::import(&mut conn, account, *tool, &path, now(), &self.quitting, &mut progress).map(|i| Some((*tool, i)))
                }
            }
            What::File(path) => {
                // Another file is chosen: that an earlier one is gone does not matter any more.
                foreign::said_gone(&conn);
                match self.taken(account, &conn, path, None) {
                    Ok(None) => return,
                    Ok(Some(held)) => foreign::import(&conn, account, &held, true, false, now(), &self.quitting, &mut progress).map(|i| Some((held.tool, i))),
                    Err(no) => Err(no.into()),
                }
            }
            What::Mine { tool, id, picked } => match answered(account, *tool, id, *picked, true) {
                Some(held) => {
                    if !picked {
                        self.asks_no_more(account, *tool, false);
                    }
                    foreign::import(&conn, account, &held, *picked, true, now(), &self.quitting, &mut progress).map(|i| Some((*tool, i)))
                }
                None => return self.show(account, what, None),
            },
            What::Resume(tool) => foreign::resume(&conn, account, *tool, now(), &self.quitting, &mut progress).map(|i| i.map(|i| (*tool, i))),
        };
        match got {
            Ok(Some((tool, imported))) => {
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
            // Nothing to go on with (any more): whatever is said of the tool now stays.
            Ok(None) => {}
            Err(hi::Failed::Stopped) => self.show(account, what, None),
            Err(failed) => {
                let of = match what {
                    What::Tool(tool) | What::Mine { tool, .. } | What::Resume(tool) | What::Remove(tool) => tool.key(),
                    What::File(_) => "a file", // i18n: not shown (the log)
                };
                let why = match failed {
                    hi::Failed::NoRoom(needed) => Why::NoRoom(needed),
                    hi::Failed::Unreadable(why) => {
                        orbiters_core::log_warn!("history: {tool} could not be read ({why})", tool = Word(of), why = Word(why)); // i18n: not shown (the log)
                        Why::Unreadable
                    }
                    hi::Failed::Refused(no) => {
                        orbiters_core::log_warn!("history: {tool} was not imported ({why})", tool = Word(of), why = Word(no.word())); // i18n: not shown (the log)
                        if no == No::Unreadable { Why::Unreadable } else { Why::Refused(no) }
                    }
                    hi::Failed::Store | hi::Failed::Stopped => Why::Store,
                };
                if let (What::Resume(tool), Why::Refused(No::Gone)) = (what, why) {
                    // It was a file they picked.
                    self.show_card(account, *tool, None);
                    return self.show_file(account, Some(FileState::Failed { why }));
                }
                self.show(account, what, Some(CardState::Failed { why }));
            }
        }
    }

    /// The private copy of the file at `path`, looked through. None: it does not say whose it is, and they are asked about that very copy.
    fn taken(&self, account: &str, conn: &hs::Store, path: &Path, tool: Option<Tool>) -> Result<Option<foreign::Held>, No> {
        let held = foreign::take(conn, account, path, tool, now(), &self.quitting)?;
        if !held.ask {
            return Ok(Some(held));
        }
        orbiters_core::log_info!("history: a database says nothing of whose it is: asked"); // i18n: not shown (the log)
        let (of, id, picked) = (held.tool, held.id.clone(), tool.is_none());
        if self.account_on_show().as_deref() == Some(account) {
            keep_asking(Asked { account: account.into(), picked, held, yes: false });
            if picked {
                self.show_file(account, Some(FileState::Whose { tool: of, id, account: account.into() }));
            } else {
                self.show_once(account, of, |o| {
                    o.here = true;
                    o.asks = Some(id);
                });
            }
        }
        Ok(None)
    }

    /// The history is another one now: what shows it reads it again, and a look under way too.
    fn changed(&self, account: &str) {
        LOOK_AGAIN.store(true, Ordering::Release);
        self.history_warm(account);
    }

    /// Says what came in, where it was asked: a tool's card on Home, or the row the file was picked in.
    fn imported(self: &Shared, account: &str, conn: &hs::Store, what: &What, tool: Tool, imported: Imported) {
        self.changed(account);
        let picked = matches!(what, What::File(_) | What::Mine { picked: true, .. });
        // Home says it of what is on this computer.
        let card = !picked && (!tool.import_only() || foreign::found().iter().any(|(t, _)| *t == tool));
        close(conn, tool, if card { "0" } else { "1" });
        if tool.import_only() {
            let came = foreign::came_from(conn, account, tool);
            self.show_once(account, tool, |o| {
                o.imported = Some(imported.clone());
                o.came = came;
                o.refused = None;
                o.removing = None;
            });
        }
        if picked {
            // An offer of the same tool's own database is another matter, and looked at again.
            return self.show_file(account, Some(FileState::Done { tool, imported }));
        }
        self.show_card(account, tool, card.then_some(CardState::Done { imported }));
    }

    fn remove_one(self: &Shared, account: &str, conn: &hs::Store, what: &What, tool: Tool) {
        match foreign::remove(conn, tool) {
            Ok(()) => {
                orbiters_core::log_info!("history: what came from {tool} was taken out", tool = tool.key()); // i18n: not shown (the log)
                close(conn, tool, REMOVED);
                self.changed(account);
                self.show_card(account, tool, None);
                self.show_once(account, tool, |o| *o = Once { here: o.here, ..Once::of(tool) });
                if self.account_on_show().as_deref() == Some(account) {
                    // What the file's row said came in is not there any more.
                    self.update(|s| {
                        if matches!(&s.db_import.file, Some(FileState::Done { tool: t, .. }) if *t == tool) {
                            s.db_import.file = None;
                        }
                    });
                }
            }
            Err(_) => self.show(account, what, Some(CardState::Failed { why: Why::Store })),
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
mod tests;
