//! The other VRChat tools on this computer (VRCX and its forks, VRCX-0, VRCX-0-Nanashi, VRCNext), kept up to date while they are closed (batch 1235, owner: "as long as
//! Orbiters N4N0 is open, all the others will stay up to date"). One thread of low priority, a pass a minute over the tools whose switch is
//! on ([`orbiters_core::other_tools::Keeper`]: with nothing new it does not open their databases); no thread at all while every switch is
//! off or none of the tools is here, which is every Mac without them.

use super::{Controller, Shared};
use crate::parts::other_tools::{Ask, Restored, Row, Standing, Status, Tool, Wait, Which};
use orbiters_core::app_log::{OrLog as _, Word};
use orbiters_core::history_store as hs;
use orbiters_core::locks::*;
use orbiters_core::other_tools as ot;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const EVERY: Duration = Duration::from_secs(60);
/// After the start: the sign-in and the first friends list go first.
const FIRST_AFTER: Duration = Duration::from_secs(90);
/// How long a quit waits for a pass under way. It hears of the quit as it would of the tool's start: nothing new begins, and what cannot be
/// finished in a moment is taken back.
const ENDS_WITHIN: Duration = Duration::from_secs(3);

enum Msg {
    /// A pass now: a switch was pressed, or the settings show.
    Now,
    Restore(Tool, Which),
}

/// The thread's ear, while it runs.
static EAR: Mutex<Option<Sender<Msg>>> = Mutex::new(None);
/// For the screenshots: as if the thread were there, and nobody listens.
pub(crate) fn never_looks() {
    let (tx, rx) = std::sync::mpsc::channel();
    std::mem::forget(rx);
    *EAR.locked() = Some(tx);
}

/// A pass is under way.
static BUSY: AtomicBool = AtomicBool::new(false);

struct Busy;

impl Busy {
    fn now() -> Busy {
        BUSY.store(true, Ordering::Release);
        Busy
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        BUSY.store(false, Ordering::Release);
    }
}

fn world<'a>(runs: &'a dyn Fn(Tool) -> Option<bool>, vrchat: &'a dyn Fn() -> bool) -> ot::World<'a> {
    #[cfg(target_os = "macos")]
    let logs = super::mac_game::personal_logs();
    #[cfg(not(target_os = "macos"))]
    let logs = orbiters_core::paths::vrchat_log_dir().map(|d| ot::logs_in(&d)).unwrap_or_default();
    ot::World { runs, held: &ot::place::held, free: &orbiters_core::disk::free_space, backups: ot::backup::folder(), logs: ot::log_times(logs), vrchat, now: super::unix_ms() as i64 }
}

/// The row of a tool as it is now, without a pass.
fn row(store: &hs::Store, found: &ot::Found, standing: Standing, restored: Option<Restored>) -> Row {
    let copies = ot::backup::copies(&ot::backup::folder(), found.tool, &found.path, super::unix_ms() as i64);
    Row {
        tool: found.tool,
        standing,
        last: ot::last_write(store, found.tool).map(|(at, n)| (at / 1000, n)),
        first: copies.first.as_ref().map(|b| b.at),
        newest: copies.days.first().map(|b| b.at),
        copies: copies.bytes(),
        restored,
    }
}

/// What the thread keeps from one pass to the next.
#[derive(Default)]
struct Held {
    store: Option<(String, hs::Store)>,
    keeper: ot::Keeper,
    said: HashMap<i64, &'static str>,
    restored: HashMap<i64, Restored>,
    /// What VRCX's file here is of, as of the last look of a person.
    called: Option<String>,
}

impl Held {
    fn store(&mut self, account: &str) -> Option<&mut hs::Store> {
        if self.store.as_ref().is_none_or(|(a, _)| a != account) {
            self.store = hs::open_account(account).ok().map(|s| (account.to_string(), s));
        }
        self.store.as_mut().map(|(_, s)| s)
    }
}

impl Controller {
    /// Settings' card: look for the tools, or put a copy back.
    pub fn other_tools(self: &Shared, ask: Ask) {
        match ask {
            Ask::Look => self.other_tools_tell(Msg::Now),
            Ask::Restore(tool, which) => {
                // Off first: left on, everything taken away would be written again.
                self.update_settings(|s| s.other_tools.set(tool, false, super::unix_ms() as i64));
                self.update(|s| {
                    if let Some(r) = s.other_tools.rows.iter_mut().find(|r| r.tool == tool) {
                        r.restored = Some(Restored::Running);
                    }
                });
                self.other_tools_tell(Msg::Restore(tool, which));
            }
        }
    }

    /// The app started: the thread, if a switch is on.
    pub(super) fn start_other_tools(self: &Shared) {
        if !cfg!(test) && self.view().settings.other_tools.any() {
            self.other_tools_thread(FIRST_AFTER);
        }
    }

    /// A switch was pressed.
    pub(super) fn other_tools_switched(self: &Shared) {
        self.other_tools_tell(Msg::Now);
    }

    /// The app quits: a pass under way ends first, with the tool's file whole and nothing beside it. One that is ended all the same leaves the
    /// file whole too, and the next start clears up behind it.
    pub(super) fn other_tools_end(&self) {
        let until = Instant::now() + ENDS_WITHIN;
        while BUSY.load(Ordering::Acquire) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn other_tools_tell(self: &Shared, msg: Msg) {
        if cfg!(test) {
            return;
        }
        let mut msg = msg;
        for _ in 0..2 {
            let ear = EAR.locked().clone();
            match ear {
                Some(tx) => match tx.send(msg) {
                    Ok(()) => return,
                    Err(e) => msg = e.0,
                },
                None => self.other_tools_thread(EVERY),
            }
        }
    }

    fn other_tools_thread(self: &Shared, first: Duration) {
        let mut ear = EAR.locked();
        if ear.is_some() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let ctl = std::sync::Arc::downgrade(self);
        let spawned = std::thread::Builder::new().name("other-tools".into()).spawn(move || {
            super::social::lower_priority();
            run(&ctl, &rx, first);
        });
        if spawned.is_ok() {
            *ear = Some(tx);
        }
        spawned.map(drop).or_log("a thread could not be started");
    }

    /// One pass over the tools here. Whether there is anything to come back for.
    fn other_tools_pass(self: &Shared, held: &mut Held, restore: Option<(Tool, Which)>) -> bool {
        let _busy = Busy::now();
        // A quit is to the pass what the tool's start is: it lets go of the file.
        let runs = |tool| if self.quitting.load(Ordering::Relaxed) { Some(true) } else { ot::place::runs(tool) };
        let vrchat = || self.view().vrchat.running;
        let now = super::unix_ms() as i64;
        // A switch without its moment (settings written by hand, or carried from another computer), or with one a wrong clock gave: from now on.
        let timeless = |s: &orbiters_core::settings::OtherToolsSettings| ot::TOOLS.into_iter().filter(|t| s.of(*t) && !(1..=now + 300_000).contains(&s.since(*t))).collect::<Vec<_>>();
        if !timeless(&self.view().settings.other_tools).is_empty() {
            self.update_settings(|s| {
                for tool in timeless(&s.other_tools) {
                    s.other_tools.set(tool, false, now);
                    s.other_tools.set(tool, true, now);
                }
            });
        }
        let snap = self.view();
        let switches = snap.settings.other_tools;
        let Some(account) = super::social::any_account_of(&snap).map(str::to_string) else { return switches.any() };
        let me = snap.launcher.me.as_ref().filter(|m| m.id == account).map(|m| m.name.clone()).unwrap_or_default();
        drop(snap);
        let found = ot::found(&account);
        let mut rows = Vec::new();
        for f in &found {
            let id = f.tool as i64;
            if held.store(&account).is_none() {
                continue;
            }
            let Some((_, store)) = held.store.as_mut() else { continue };
            if let Some((_, which)) = restore.filter(|(tool, _)| *tool == f.tool) {
                let world = world(&runs, &vrchat);
                let copies = ot::backup::copies(&world.backups, f.tool, &f.path, world.now);
                let copy = match which {
                    Which::First => copies.first,
                    Which::Newest => copies.days.into_iter().next(),
                };
                let done = copy.ok_or(ot::Why::NoBackup).and_then(|c| ot::restore(f, &c.path, &world));
                match done {
                    Ok(()) => orbiters_core::log_info!("other tools: {tool}'s copy was put back", tool = Word(f.tool.key())), // i18n: not shown (the log)
                    Err(why) => orbiters_core::log_warn!("other tools: {tool}'s copy could not be put back: {why}", tool = Word(f.tool.key()), why = why.word()), // i18n: not shown (the log)
                }
                held.restored.insert(id, done.map_or_else(Restored::Failed, |()| Restored::Done));
                held.keeper.look_again();
            }
            let on = switches.of(f.tool);
            if on {
                held.restored.remove(&id);
            }
            let done = held.keeper.pass(store, &account, &me, f, switches.since(f.tool), &world(&runs, &vrchat));
            if done.wrote > 0 {
                orbiters_core::log_info!(
                    "other tools: {tool}: {n} entries written, {ms} ms, its database held {held} ms at most, its log taken in in {log} ms{copied}", // i18n: not shown (the log)
                    tool = Word(f.tool.key()),
                    n = done.wrote,
                    ms = done.took_ms,
                    held = done.held_ms,
                    log = done.log_ms,
                    copied = Word(if done.backed_up { ", copied first" } else { "" }), // i18n: not shown (the log)
                );
            }
            let word = match &done.standing {
                Standing::Off => Word("off"),               // i18n: not shown (the log)
                Standing::Open => Word("open, left alone"), // i18n: not shown (the log)
                Standing::UpToDate => Word("up to date"),   // i18n: not shown (the log)
                Standing::Waits(Wait::GameLogOff) => Word("its game log is off, visits left out"), // i18n: not shown (the log)
                Standing::Waits(Wait::Soon | Wait::Visit | Wait::Invites) => Word("the newest waits"), // i18n: not shown (the log)
                Standing::Waits(Wait::Reads) => Word("visits left to its own reading"), // i18n: not shown (the log)
                Standing::Cannot(why) => why.word(),
            };
            if held.said.insert(id, word.0) != Some(word.0) {
                orbiters_core::log_info!("other tools: {tool}: {word}", tool = Word(f.tool.key()), word = word); // i18n: not shown (the log)
            }
            // Its switch off, the card still says whether a copy can be put back now.
            let standing = if !on && ot::place::runs(f.tool) != Some(false) { Standing::Open } else { done.standing };
            rows.push(row(store, f, standing, held.restored.get(&id).copied()));
        }
        // For the account on show then only.
        let here = rows.iter().any(|r| r.tool == Tool::Vrcx);
        let called = if here { held.called.get_or_insert_with(orbiters_core::vrchat_accounts::vrcx_called).clone() } else { String::new() };
        let status = Status { rows, called };
        if super::social::any_account_of(&self.view()) == Some(account.as_str()) && self.view().other_tools != status {
            self.update(|s| s.other_tools = status);
        }
        !found.is_empty() && self.view().settings.other_tools.any()
    }
}

fn run(ctl: &std::sync::Weak<Controller>, rx: &Receiver<Msg>, first: Duration) {
    let mut held = Held::default();
    let mut wait = first;
    loop {
        let heard = rx.recv_timeout(wait);
        let asked = matches!(heard, Ok(Msg::Now));
        let restore = match heard {
            Ok(Msg::Now) | Err(RecvTimeoutError::Timeout) => None,
            Ok(Msg::Restore(tool, which)) => Some((tool, which)),
            Err(RecvTimeoutError::Disconnected) => return,
        };
        wait = EVERY;
        let Some(ctl) = ctl.upgrade() else { return };
        if ctl.quitting.load(Ordering::Relaxed) {
            return;
        }
        if asked {
            held.called = None;
        }
        if ctl.other_tools_pass(&mut held, restore) {
            continue;
        }
        // Nothing to come back for: the thread ends, unless someone asked meanwhile.
        let mut ear = EAR.locked();
        match rx.try_recv() {
            Ok(Msg::Restore(tool, which)) => {
                drop(ear);
                ctl.other_tools_pass(&mut held, Some((tool, which)));
                wait = Duration::ZERO;
            }
            Ok(Msg::Now) => wait = Duration::ZERO,
            Err(_) => {
                *ear = None;
                return;
            }
        }
    }
}
