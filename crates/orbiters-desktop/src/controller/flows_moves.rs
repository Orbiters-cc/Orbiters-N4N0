//! Flows moved between this program and VRCNext, on this computer (batch 1237): VRCNext's file, whether it is open, and the account's
//! store, as `orbiters_n4n0_core::flows::moves` needs them, which says what happens when, so that a flow is never on in both.
//!
//! Where nothing moves: with no VRCNext on this computer, one look for its folder at a sign-in, and that is all. With one, its file is
//! read once at a sign-in with a flow on, then only while the page's tab is on show; and before a flow that came from there runs, its
//! date is looked at, so that a copy put back does not have both act. A task looks whether VRCNext was closed only while a move waits.

use super::flows::{title, PATIENCE};
use super::{unix_ms, Controller, NoticeKind, Shared};
use crate::automations_view::{Moving, Old, Ours as OursView, Own, Reads, Theirs, Vrcnext};
use orbiters_core::automation_store as store;
use orbiters_core::history_store::{meta, set_meta};
use orbiters_core::launcher::GroupKind;
use orbiters_core::locks::*;
use orbiters_core::log_warn;
use orbiters_core::other_tools::{backup, place, vrcnext_flows as file, Tool};
use orbiters_i18n::tr;
use orbiters_n4n0_core::automations::SetBy;
use orbiters_n4n0_core::flows::moves::{self, Change, Hold, Move, Ours, Said, Stage, Way, World};
use super::flows_also::{with_hooks, HOOKS};
use orbiters_n4n0_core::flows::vrcnext::{here::here, there::{room, there}, triggers, Book};
use orbiters_n4n0_core::flows::{self, Flow};
use std::cell::{Cell, OnceCell};
use std::collections::HashMap;
use std::io;
use std::time::Duration;

const TASK: &str = "flow-moves"; // i18n: not shown (a task's name)
/// The account's moves, in its store beside its flows.
pub(super) const MOVES: &str = "flow_moves"; // i18n: not shown (a store's key)
/// The account's switches that are on.
pub(super) const SWITCHES: &str = "flow_switches"; // i18n: not shown (a store's key)
/// How often it is looked whether VRCNext was closed while a move waits for it, and again at a file that could not be read.
const CLOSED: Duration = Duration::from_secs(5);
const UNREAD: Duration = Duration::from_secs(30);

#[derive(Clone, Debug)]
pub(super) enum Press {
    Bring(String),
    Give(Own),
    Back(u64),
    Stop(u64),
    Keep(u64, Way),
}

#[derive(Default)]
pub(super) struct Runtime {
    list: Vec<Move>,
    /// The list could not be read: it is left as it is, and nothing moves.
    lost: bool,
    /// Their file as it was last read here.
    seen: Option<file::Seen>,
    presses: Vec<Press>,
    /// The page wants to see.
    look: bool,
}

impl Runtime {
    /// Whether flow `id` came from VRCNext and stays here.
    fn came(&self, id: u64) -> bool {
        self.list.iter().any(|m| m.stage == Stage::Done && m.way == Way::Here && m.ours.iter().any(|f| f.id == id))
    }
}

/// VRCNext's file; none: no VRCNext here. A folder of the test's own in tests, never the person's.
fn found(account: &str) -> Option<file::File> {
    // This computer's own, before anyone signed in: a move is kept with an account.
    if account.is_empty() {
        return None;
    }
    if cfg!(test) {
        let dir = super::automations::test_folder(account);
        return file::File::find(&dir.join("VRCNext"), &dir.join("copies"));
    }
    // There is no VRCNext for a Mac: a folder of it was copied there, and nothing would run what moved to it.
    if cfg!(target_os = "macos") {
        return None;
    }
    file::File::find(&file::folder()?, &backup::folder())
}

/// Whether VRCNext runs, either of its programs; in tests, whether the test's folder says so.
fn runs(account: &str) -> Option<bool> {
    if cfg!(test) {
        return Some(super::automations::test_folder(account).join("VRCNext").join("runs").exists());
    }
    place::runs(Tool::Vrcnext)
}

struct There<'a> {
    ctl: &'a Controller,
    account: &'a str,
    file: &'a file::File,
    /// The names of the worlds the person was in, read when one is asked for.
    worlds: OnceCell<HashMap<String, String>>,
    kept: Cell<bool>,
}

impl World for There<'_> {
    fn runs(&self) -> Option<bool> {
        runs(self.account)
    }

    fn read(&self) -> io::Result<Option<Vec<u8>>> {
        self.file.read()
    }

    fn back_up(&self, bytes: &[u8]) -> io::Result<()> {
        self.file.back_up(bytes, self.now_ms())
    }

    fn write_beside(&self, bytes: &[u8]) -> io::Result<()> {
        self.file.write_beside(bytes)
    }

    fn swap(&self) -> io::Result<()> {
        self.file.swap()
    }

    fn ours(&self) -> Ours {
        let gone = self.ctl.flows_gone();
        let rt = self.ctl.automations.locked();
        let Some(conn) = rt.conn.as_ref().filter(|_| rt.account.as_deref() == Some(self.account)) else { return Ours::default() };
        let mut rows = store::flows(conn).unwrap_or_default();
        rt.with_waiting(&mut rows);
        let ran = store::recent_flows(conn, store::LOG_KEPT as usize).unwrap_or_default();
        let ran = ran.iter().filter_map(|j| serde_json::from_str::<flows::Ran>(j).ok()).map(|r| r.flow);
        let moved = rt.moves.list.iter().flat_map(|m| m.ours.iter().map(|f| f.id));
        let next = rows.iter().map(|r| r.0).chain(ran).chain(moved).chain(gone).max().unwrap_or(0) + 1;
        let switches = meta(conn, SWITCHES).and_then(|j| serde_json::from_str(&j).ok()).unwrap_or_default();
        Ours { account: self.account.to_string(), flows: flows::read(&rows).0, switches, next }
    }

    fn keep(&self, change: &Change) -> Result<(), String> {
        {
            let mut rt = self.ctl.automations.locked();
            rt.write_waiting(PATIENCE).map_err(|_| Controller::not_saved())?;
            let put: Vec<(u64, String)> = change.put.iter().map(|f| (f.id, serde_json::to_string(&Flow { kind: f.needs(), ..f.clone() }).unwrap_or_default())).collect();
            let mut kept = vec![(MOVES, serde_json::to_string(&change.moves).unwrap_or_default())];
            if let Some(on) = &change.switches {
                kept.push((SWITCHES, serde_json::to_string(on).unwrap_or_default()));
            }
            let conn = rt.conn.as_ref().filter(|_| rt.account.as_deref() == Some(self.account) && !rt.moves.lost).ok_or_else(Controller::not_saved)?;
            if !change.hooks.is_empty() {
                kept.push((HOOKS, with_hooks(conn, &change.hooks)?));
            }
            store::keep_flows(conn, &put, &change.gone, &kept).map_err(|e| {
                log_warn!("flow moves: not saved ({e})", e = e); // i18n: not shown (the log)
                Controller::not_saved()
            })?;
            rt.moves.list = change.moves.clone();
        }
        // On show, and off for what runs them, before their file changes.
        self.ctl.moves_show(self.account);
        self.kept.set(true);
        Ok(())
    }

    fn groups(&self) -> Vec<String> {
        self.ctl.view().launcher.groups.iter().filter(|g| g.kind == GroupKind::Favourite).map(|g| g.id.clone()).collect()
    }

    fn name(&self, id: &str) -> Option<String> {
        let s = self.ctl.view();
        let w = &s.vrchat.world;
        let known = s.launcher.friend(id).map(|f| f.name.clone());
        let known = known.or_else(|| w.players.get(id).cloned());
        let known = known.or_else(|| s.launcher.groups.iter().find(|g| g.id == id).map(|g| g.name.clone()));
        let known = known.or_else(|| w.world_name.clone().filter(|_| w.world_id.as_deref() == Some(id)));
        let known = known.or_else(|| w.avatar_name.clone().filter(|_| w.local_avatar_id.as_deref() == Some(id)));
        let known = known.or_else(|| s.n4n0.states.avatars.iter().find(|a| a.id == id).and_then(|a| a.name.clone()));
        known.filter(|n| !n.is_empty()).or_else(|| self.world_name(id))
    }

    fn now_ms(&self) -> i64 {
        unix_ms() as i64
    }
}

impl There<'_> {
    fn world_name(&self, id: &str) -> Option<String> {
        // Tests read nothing of this computer's.
        if cfg!(test) || !id.starts_with("wrld_") {
            return None;
        }
        let read = || {
            let been = orbiters_core::visited::History::load(&orbiters_core::visited::history_file());
            been.worlds.into_iter().filter_map(|(id, w)| Some((id, w.name.filter(|n| !n.is_empty())?))).collect()
        };
        self.worlds.get_or_init(read).get(id).cloned()
    }

    fn of<'a>(ctl: &'a Controller, account: &'a str, file: &'a file::File) -> There<'a> {
        There { ctl, account, file, worlds: OnceCell::new(), kept: Cell::new(false) }
    }

    /// Their file, and that it was looked at.
    fn book(&self) -> io::Result<Book> {
        let seen = self.file.seen();
        let bytes = self.file.read()?;
        self.ctl.automations.locked().moves.seen = seen;
        Ok(Book::read(bytes.as_deref()))
    }
}

impl Controller {
    pub(super) fn start_moves(self: &Shared) {
        use super::scheduler::{Lane, Step as Turn};
        self.schedule_with(Lane::Io, TASK, |_| (), false, |ctl| {
            if ctl.quitting.load(std::sync::atomic::Ordering::Relaxed) {
                return Turn::Done;
            }
            Turn::Wait(ctl.moves_turn())
        });
    }

    pub(super) fn moves_press(&self, press: Press) -> Result<(), String> {
        {
            let mut rt = self.automations.locked();
            if rt.moves.lost {
                return Err(tr("The list of moves could not be read on this computer, so nothing is moved.").into());
            }
            rt.moves.presses.push(press);
        }
        self.scheduler.wake(TASK);
        Ok(())
    }

    /// The page's tab is on show.
    pub(super) fn moves_look(&self) {
        self.automations.locked().moves.look = true;
        self.scheduler.wake(TASK);
    }

    /// The account's moves read with its flows, before any of them runs: one that is on in VRCNext too is off here from the start.
    /// Nothing else changes them yet: they are on show only after. The names of those, to ask about them.
    pub(super) fn moves_load(&self, account: &str) -> Vec<String> {
        {
            let mut rt = self.automations.locked();
            let kept = rt.conn.as_ref().and_then(|c| meta(c, MOVES));
            let list = kept.as_deref().map_or(Ok(Vec::new()), serde_json::from_str::<Vec<Move>>);
            if let Err(e) = &list {
                log_warn!("flow moves: could not be read ({e})", e = e); // i18n: not shown (the log)
            }
            rt.moves = Runtime { lost: list.is_err(), list: list.unwrap_or_default(), ..Default::default() };
        }
        let Some(file) = found(account) else { return Vec::new() };
        let w = There::of(self, account, &file);
        if w.ours().flows.iter().any(|f| f.on) { self.moves_twice(&w) } else { Vec::new() }
    }

    /// Goes on, once the account's flows are on show, with a move that was not finished.
    pub(super) fn moves_go_on(&self) {
        if self.automations.locked().moves.list.iter().any(Move::open) {
            self.scheduler.wake(TASK);
        }
    }

    /// What the page shows of the moves, and whether a VRCNext is there (its flows only once the page asks).
    pub(super) fn moves_shown(&self, account: &str) -> (Option<Vrcnext>, Vec<Moving>, bool) {
        let rt = self.automations.locked();
        (found(account).map(|_| Vrcnext::default()), rt.moves.list.iter().map(Moving::of).collect(), rt.moves.lost)
    }

    /// Whether flow `id` is on in both, or on its way: `Err` says so to who would change it.
    pub(super) fn moves_free(&self, id: u64) -> Result<(), String> {
        match self.automations.locked().moves.list.iter().find(|m| m.holds(id)).map(|m| m.stage) {
            None => Ok(()),
            Some(Stage::Both) => Err(tr("It is on in VRCNext too: choose first which one stays, in the VRCNext tab").into()),
            Some(_) => Err(tr("It is moving to or from VRCNext: close VRCNext to finish that first").into()),
        }
    }

    /// Flow `id` was deleted: it no longer waits to be moved. With `flow_writes` held.
    pub(super) fn moves_without(&self, account: &str, id: u64) {
        {
            let mut rt = self.automations.locked();
            let before = rt.moves.list.len();
            rt.moves.list.retain(|m| !(m.stage == Stage::Waiting && m.way == Way::There && m.began == moves::Began::Press && m.ours.iter().any(|f| f.id == id)));
            if rt.moves.list.len() == before {
                return;
            }
            if let Some(c) = rt.conn.as_ref() {
                let _ = set_meta(c, MOVES, &serde_json::to_string(&rt.moves.list).unwrap_or_default());
            }
        }
        self.moves_show(account);
    }

    /// Whether `flow` may run: one that came from VRCNext, unless VRCNext's file was written since and has it on again.
    pub(super) fn moves_let(&self, account: &str, flow: &Flow) -> bool {
        if !self.automations.locked().moves.came(flow.id) {
            return true;
        }
        let Some(file) = found(account) else { return true };
        if file.seen() == self.automations.locked().moves.seen {
            return true;
        }
        let one = self.flow_writes.locked();
        let asks = self.moves_twice(&There::of(self, account, &file));
        drop(one);
        self.moves_ask(asks);
        self.view().automations.flows.iter().any(|f| f.id == flow.id && f.on)
    }

    /// Turns ours off that are on in VRCNext too, with `flow_writes` held. Their names, to ask about them.
    fn moves_twice(&self, w: &There<'_>) -> Vec<String> {
        let Ok(book) = w.book() else { return Vec::new() };
        self.moves_twice_in(w, &book)
    }

    fn moves_twice_in(&self, w: &There<'_>, book: &Book) -> Vec<String> {
        let mut list = {
            let rt = self.automations.locked();
            if rt.moves.lost {
                return Vec::new();
            }
            rt.moves.list.clone()
        };
        let both = |l: &[Move]| l.iter().filter(|m| m.stage == Stage::Both).map(|m| (m.id, m.name.clone())).collect::<Vec<_>>();
        let before = both(&list);
        match moves::look(&mut list, book, w) {
            Ok(_) => both(&list).into_iter().filter(|m| !before.contains(m)).map(|m| m.1).collect(),
            Err(e) => {
                log_warn!("flow moves: one that is on in both could not be turned off ({e})", e = e); // i18n: not shown (the log)
                Vec::new()
            }
        }
    }

    pub(super) fn moves_ask(&self, names: Vec<String>) {
        for name in names {
            self.notify(NoticeKind::Warning, tr!("“{name}” is on in VRCNext again, so N4N0 paused it here. Choose which one stays, in Automation.", name = name));
        }
    }

    /// The flows, the switches and the moves as they are kept, on show; what runs the flows hears of it.
    fn moves_show(&self, account: &str) {
        // Not on show yet: they are when they are loaded.
        if self.view().automations.account.as_deref() != Some(account) {
            return;
        }
        let super::flows::Read { flows, newer, switches, hooks, .. } = self.flows_read();
        let moves: Vec<Moving> = self.automations.locked().moves.list.iter().map(Moving::of).collect();
        let shown = self.update(|s| {
            let st = &mut s.automations;
            let same = st.account.as_deref() == Some(account);
            if same {
                (st.flows, st.newer, st.switches, st.hooks, st.moves) = (flows, newer, switches, hooks, moves);
            }
            same
        });
        if shown {
            self.flows_changed();
        }
    }

    /// One turn of the task: the presses, then every move as far as it goes, then what the page asked to see. How long until it is to
    /// be looked at again (none: until woken).
    pub(super) fn moves_turn(self: &Shared) -> Option<Duration> {
        let account = self.automations.locked().account.clone()?;
        let (presses, look) = {
            let mut rt = self.automations.locked();
            if rt.account.as_deref() != Some(account.as_str()) {
                return None;
            }
            (std::mem::take(&mut rt.moves.presses), std::mem::take(&mut rt.moves.look))
        };
        if presses.is_empty() && !look && !self.automations.locked().moves.list.iter().any(Move::open) {
            return None;
        }
        let Some(file) = found(&account) else {
            self.update(|s| s.automations.vrcnext = None);
            if !presses.is_empty() {
                self.notify(NoticeKind::Error, tr("VRCNext was not found on this computer").to_string());
            }
            // One that began is finished when VRCNext is there again: a drive that is not plugged in, a folder being restored.
            return self.automations.locked().moves.list.iter().any(Move::open).then_some(UNREAD);
        };
        let mut said: Vec<(NoticeKind, String)> = Vec::new();
        for press in presses {
            if let Err(why) = self.moves_pressed(&account, &file, press) {
                said.push((NoticeKind::Error, why));
            }
        }
        let one = self.flow_writes.locked();
        let w = There::of(self, &account, &file);
        let mut list = self.automations.locked().moves.list.clone();
        let before = list.clone();
        let open: Vec<u64> = list.iter().filter(|m| m.open()).map(|m| m.id).collect();
        for id in open {
            match moves::carry(&mut list, id, &w) {
                Some(Said::Moved { name, way: Way::Here }) => said.push((NoticeKind::Info, tr!("“{name}” is in N4N0 now, and no longer in VRCNext.", name = name))),
                Some(Said::Moved { name, way: Way::There }) => said.push((NoticeKind::Info, tr!("“{name}” is in VRCNext now, and no longer in N4N0.", name = name))),
                Some(Said::Stays { name, why }) => said.push((NoticeKind::Warning, tr!("“{name}” stays where it is. {why}", name = name, why = why))),
                None => {}
            }
        }
        if !before.iter().all(|m| !m.open()) {
            file.clear();
        }
        if list != before {
            // Why one waits is not kept, only shown.
            {
                let mut rt = self.automations.locked();
                if rt.account.as_deref() == Some(account.as_str()) {
                    rt.moves.list = list.clone();
                }
            }
            self.update(|s| {
                if s.automations.account.as_deref() == Some(account.as_str()) {
                    s.automations.moves = list.iter().map(Moving::of).collect();
                }
            });
        }
        let mut asks = Vec::new();
        if look || w.kept.get() {
            let book = w.book();
            if let Ok(book) = &book {
                asks = self.moves_twice_in(&w, book);
            }
            let view = self.moves_view(&w, book.ok());
            if self.view().automations.vrcnext.as_ref() != Some(&view) {
                self.update(|s| s.automations.vrcnext = Some(view));
            }
        }
        drop(one);
        self.moves_ask(asks);
        said.into_iter().for_each(|(kind, text)| self.notify(kind, text));
        let list = &self.automations.locked().moves.list;
        let holds = |h: Hold| list.iter().any(|m| m.open() && m.hold == Some(h));
        if holds(Hold::Open) { Some(CLOSED) } else { holds(Hold::Unread).then_some(UNREAD) }
    }

    /// A press, written down: the task then carries it out as any other move.
    fn moves_pressed(self: &Shared, account: &str, file: &file::File, press: Press) -> Result<(), String> {
        let gone = || tr("That automation is gone").to_string();
        // A rule or an alert first becomes a flow that does the same, as an edit makes it.
        let press = match press {
            Press::Give(own) => {
                let old = match own {
                    Own::Flow(id) => Err(id),
                    Own::Rule(id) => Ok(Old::Rule(id)),
                    Own::Watch(id) => Ok(Old::Watch(id)),
                };
                Press::Give(Own::Flow(match old {
                    Err(id) => id,
                    Ok(old) => {
                        let flow = as_flow(&self.view(), own).ok_or_else(gone)?;
                        self.flows_save(Flow { id: 0, ..flow }, Some(old), SetBy::Me)?
                    }
                }))
            }
            other => other,
        };
        let _one = self.flow_writes.locked();
        let w = There::of(self, account, file);
        let mut list = self.automations.locked().moves.list.clone();
        let now = w.now_ms() / 1000;
        match press {
            Press::Bring(theirs) => {
                let book = w.book().map_err(|e| tr!("VRCNext’s file could not be read: {error}", error = e))?;
                let name = book.flow(&theirs).map(|t| t.name.clone()).ok_or_else(|| tr("It is not in VRCNext any more").to_string())?;
                list.extend(moves::bring(&list, &theirs, &name, now));
            }
            Press::Give(Own::Flow(id)) => {
                let flow = w.ours().flows.into_iter().find(|f| f.id == id).ok_or_else(gone)?;
                list.extend(moves::give(&list, &flow, &title(&flow), now));
            }
            Press::Give(_) => {}
            Press::Back(id) => {
                let Some(m) = list.iter_mut().find(|m| m.id == id) else { return Ok(()) };
                let Some(back) = m.undone(now) else { return Ok(()) };
                *m = back;
            }
            Press::Stop(id) => {
                let Some(at) = list.iter().position(|m| m.id == id) else { return Ok(()) };
                match list[at].cancelled() {
                    Some(Some(was)) => list[at] = was,
                    Some(None) => drop(list.remove(at)),
                    // It began meanwhile: it is finished, and can be undone then.
                    None => return Ok(()),
                }
            }
            Press::Keep(id, way) => return moves::choose(&mut list, id, way, &w),
        }
        w.keep(&Change { moves: list, ..Default::default() })
    }

    /// What the tab shows: their flows and what each becomes here, and what each of ours would lose there.
    fn moves_view(&self, w: &There<'_>, book: Option<Book>) -> Vrcnext {
        let open = w.runs() != Some(false);
        let Some(book) = book else { return Vrcnext { file: Reads::Failed, open, ..Default::default() } };
        if !book.known {
            return Vrcnext { file: Reads::Strange, open, ..Default::default() };
        }
        let theirs = book.flows.iter().map(|t| {
            let (flows, not, asks) = match here(t, &book, &|id| w.name(id)) {
                Ok(fits) => (fits.flows.clone(), Vec::new(), fits.asks()),
                Err(not) => (Vec::new(), not, false),
            };
            let shared = t.switches().into_iter().filter(|n| book.flows.iter().any(|o| o.id != t.id && o.switches().contains(n))).collect();
            Theirs { id: t.id.clone(), name: t.name.clone(), on: t.on, flows, not, asks, loose: t.loose(), shared }
        });
        let theirs = theirs.collect();
        let s = self.view();
        let (groups, on, now) = (w.groups(), &s.automations.switches, w.now_ms());
        let st = &s.automations;
        let mine = |a: &str| a == w.account;
        let all = st.flows.iter().filter(|f| mine(&f.account)).map(|f| Own::Flow(f.id));
        let all = all.chain(st.rules.iter().filter(|r| mine(&r.account)).map(|r| Own::Rule(r.id)));
        let all = all.chain(s.friend_watch.watches.iter().filter(|x| mine(&x.account)).map(|x| Own::Watch(x.id)));
        let ours = all.filter_map(|own| {
            let flow = as_flow(&s, own)?;
            let (not, full) = match there(&flow, &book, &groups, on, now) {
                Ok(fits) => (Vec::new(), room(&book, triggers(&fits.raw)).err()),
                Err(not) => (not, None),
            };
            let shared = flow.switches().into_iter().filter(|n| st.flows.iter().any(|o| o.id != flow.id && o.switches().contains(n))).collect();
            Some(OursView { own, not, full, shared })
        });
        Vrcnext { file: Reads::Known, open, theirs, ours: ours.collect() }
    }
}

/// `own` as a flow.
fn as_flow(s: &crate::state::Snapshot, own: Own) -> Option<Flow> {
    let now = (unix_ms() / 1000) as i64;
    match own {
        Own::Flow(id) => s.automations.flows.iter().find(|f| f.id == id).cloned(),
        Own::Rule(id) => s.automations.rules.iter().find(|r| r.id == id).map(|r| {
            let flow = Flow::of_rule(r);
            Flow { on: flow.on && !r.ended(now), ..flow }
        }),
        Own::Watch(id) => s.friend_watch.watches.iter().find(|w| w.id == id).map(Flow::of_watch),
    }
}
