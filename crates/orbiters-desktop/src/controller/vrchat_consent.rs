//! What the member's other devices may use of this device's VRChat sign-in (sync 1130 S, round 5): ONE state machine.
//!
//! Per (asking device key, VRChat account) a state: none, asked (a question id), this time (a request id), always, or revoked
//! (a tombstone). Each has the generation of the store write that set it (the store's version then). The store is the truth:
//! every transition computes the next state, writes the whole store (one writer, versioned), reads it back, and only then
//! does the machine hold it and act. The machine is one value behind one lock: there is no other copy that could differ, and
//! publishing what was read back happens inside the same lock as the write, so an older write never replaces a newer one.
//!
//! A revocation not kept yet stays authoritative: its intent is marked first by another means (plain files, two places), it
//! is applied again in every later write until one reads back, and only that read-back clears the marks. A start reads the
//! marks before anything else; a mark found takes every Always back; a mark that cannot be read is unknown, and unknown is
//! no (nothing given or taken).

use super::*;

/// Whose store this is: the Orbiters account, this device's key, the devices' log (its genesis). One file each (round 6).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct StoreKey {
    pub account: String,
    pub device: String,
    pub genesis: String,
}

impl StoreKey {
    pub(crate) fn of(account: &str, me: &orbiters_sync::DeviceId, genesis: Option<[u8; 32]>) -> StoreKey {
        StoreKey { account: account.to_string(), device: me.to_string(), genesis: genesis.map(|g| orbiters_sync::ids::b64u(&g)).unwrap_or_default() }
    }
}

/// The state of one (device key, VRChat account). `gen`: the store's version of the write that set it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "s", rename_all = "snake_case")]
pub(crate) enum Entry {
    /// A question is up for the person (its id).
    Asked { question: String, gen: u64 },
    /// "This time": for that request only, consumed by the hand-over it allows.
    ThisTime { request: String, gen: u64 },
    Always { gen: u64 },
    /// Taken back: a tombstone, kept, never mere absence. It ends what was before it; a later question and answer replace it.
    Revoked { gen: u64 },
}

/// The store: versioned, written whole and atomically by one writer at a time, read back after every write.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Kept {
    pub scope: StoreKey,
    pub version: u64,
    /// `"<device>|<vrchat account>"` → its state (none: absent).
    #[serde(default)]
    pub entries: BTreeMap<String, Entry>,
    /// This device does not take the others' sessions (the person signed out here, or reset the store).
    #[serde(default)]
    pub no_asking: bool,
    /// The marks whose revocations this store read back (their ids, the newest few): a mark still on disk with one of these
    /// is obsolete and ignored, even when it cannot be deleted (round 6).
    #[serde(default)]
    pub handled: BTreeSet<String>,
}

impl Kept {
    #[cfg(test)]
    pub(crate) fn always(&self, device: &str, user: &str) -> bool {
        matches!(self.entries.get(&grant_key(device, user)), Some(Entry::Always { .. }))
    }
}

pub(crate) fn grant_key(device: &str, user: &str) -> String {
    format!("{device}|{user}")
}

/// Every one of `devices` refused, whatever the account, whether or not it was ever let: kept until the person lets it again
/// ([`Machine::allow`]).
fn refuse(k: &mut Kept, devices: &BTreeSet<String>) {
    for device in devices {
        k.entries.insert(grant_key(device, ""), Entry::Revoked { gen: NEW });
    }
}

// ---- The store ----------------------------------------------------------------------------------------------------------------

/// One writer at a time for every store of this process.
static STORE_LOCK: Mutex<()> = Mutex::new(());

#[cfg_attr(test, allow(dead_code))]
const KEPT_ENTROPY: &[u8] = b"Orbiters.N4N0 VRChat across devices";

/// One file per store key (account, key, log): a store of another log never shares this one's file (round 6).
#[cfg_attr(test, allow(dead_code))]
fn kept_file(scope: &StoreKey) -> PathBuf {
    let [dir, _] = mark_dirs(scope);
    dir.join("consent.bin")
}

/// Tests: the in-memory files, named as the production ones are (one per store key).
#[cfg(test)]
fn fake_name(scope: &StoreKey) -> String {
    let [dir, _] = mark_dirs(scope);
    dir.to_string_lossy().into_owned()
}

/// Tests: the store in memory, devices whose writes fail and whose reads fail.
#[cfg(test)]
pub(crate) static KEPT: Mutex<BTreeMap<String, Kept>> = Mutex::new(BTreeMap::new());
#[cfg(test)]
pub(crate) static FAIL_KEPT: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
#[cfg(test)]
pub(crate) static UNREADABLE: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

fn read_raw(scope: &StoreKey) -> Result<Option<Kept>, String> {
    #[cfg(test)]
    {
        if UNREADABLE.lock().unwrap().contains(&scope.device) {
            return Err("unreadable".into()); // i18n: not shown (tests)
        }
        Ok(KEPT.lock().unwrap().get(&fake_name(scope)).cloned())
    }
    #[cfg(not(test))]
    {
        let f = kept_file(scope);
        let _ = f.parent().map(std::fs::create_dir_all);
        orbiters_core::sealed::read::<Kept>(&f, KEPT_ENTROPY).map_err(|e| format!("{e:#}"))
    }
}

fn write_raw(kept: &Kept) -> Result<(), String> {
    #[cfg(test)]
    {
        if FAIL_KEPT.lock().unwrap().contains(&kept.scope.device) {
            return Err("the disk refused".into()); // i18n: not shown (tests)
        }
        KEPT.lock().unwrap().insert(fake_name(&kept.scope), kept.clone());
        // A whole new file replaces one that could not be read.
        UNREADABLE.lock().unwrap().remove(&kept.scope.device);
        Ok(())
    }
    #[cfg(not(test))]
    {
        let f = kept_file(&kept.scope);
        let _ = f.parent().map(std::fs::create_dir_all);
        orbiters_core::sealed::write(&f, kept, KEPT_ENTROPY).map_err(|e| format!("{e:#}"))
    }
}

/// The store for `scope`: nothing there is an empty store; another key's or log's is not this one's; unreadable is an error.
pub(crate) fn load(scope: &StoreKey) -> Result<Kept, String> {
    let empty = Kept { scope: scope.clone(), ..Kept::default() };
    Ok(read_raw(scope)?.filter(|k| k.scope == *scope).unwrap_or(empty))
}

/// One change: under the one writer, the newest store re-read, changed, its version raised, written and read back.
pub(crate) fn mutate(scope: &StoreKey, change: impl FnOnce(&mut Kept)) -> Result<Kept, String> {
    let _one = STORE_LOCK.locked();
    mutate_locked(scope, change)
}

/// [`mutate`], only while `current` holds, checked under the one writer (a write with no machine: a sign-out's or a sign-in's
/// preference when no share of that sign-in runs; round 6).
pub(crate) fn mutate_if(scope: &StoreKey, current: impl FnOnce() -> bool, change: impl FnOnce(&mut Kept)) -> Result<Kept, String> {
    let _one = STORE_LOCK.locked();
    if !current() {
        return Err("no longer the sign-in it was pressed for".into()); // i18n: not shown (the log)
    }
    mutate_locked(scope, change)
}

fn mutate_locked(scope: &StoreKey, change: impl FnOnce(&mut Kept)) -> Result<Kept, String> {
    let mut kept = load(scope)?;
    let next = kept.version + 1;
    change(&mut kept);
    // Whatever this write set carries its generation.
    for e in kept.entries.values_mut() {
        match e {
            Entry::Asked { gen, .. } | Entry::ThisTime { gen, .. } | Entry::Always { gen } | Entry::Revoked { gen } if *gen == NEW => *gen = next,
            _ => {}
        }
    }
    kept.version = next;
    write_raw(&kept)?;
    match read_raw(scope)? {
        Some(back) if back == kept => Ok(kept),
        _ => Err("what was written does not read back".into()), // i18n: not shown (the log)
    }
}

/// The generation an entry gets from the write that sets it (filled in by [`mutate`]).
pub(crate) const NEW: u64 = u64::MAX;

/// Every grant gone; this device takes nothing until a sign-in here. Written whole, read back. The devices the person stopped stay
/// refused, as far as the store says them, and `refusals`.
pub(crate) fn reset(scope: &StoreKey, refusals: &BTreeSet<String>) -> Result<Kept, String> {
    let _one = STORE_LOCK.locked();
    let version = load(scope).map(|k| k.version).unwrap_or(0) + 1;
    let (handled, mut entries) = load(scope).map(|k| (k.handled, k.entries)).unwrap_or_default();
    entries.retain(|key, _| key.ends_with('|'));
    let mut kept = Kept { scope: scope.clone(), version, entries, no_asking: true, handled };
    refuse(&mut kept, refusals);
    for e in kept.entries.values_mut() {
        *e = Entry::Revoked { gen: version };
    }
    write_raw(&kept)?;
    match read_raw(scope)? {
        Some(back) if back == kept => Ok(kept),
        _ => Err("what was written does not read back".into()), // i18n: not shown (the log)
    }
}

// ---- A revocation's intent (round 5: real files, full-scope names, read before anything) ------------------------------------

/// The folder of this scope's marks in one of the two places, named by a digest of the whole scope.
pub(crate) fn mark_dirs(scope: &StoreKey) -> [PathBuf; 2] {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(format!("{}\n{}\n{}", scope.account, scope.device, scope.genesis).as_bytes());
    let name: String = digest[..16].iter().map(|b| format!("{b:02x}")).collect();
    [orbiters_core::paths::local_data_root().join("vrchat-devices").join(&name), orbiters_core::paths::config_dir().join("vrchat-devices").join(&name)]
}

const MARK: &str = "revoking";
const PROBE: &str = "probe";
/// How many handled mark ids a store keeps.
const HANDLED_MOST: usize = 16;

/// What the marks say: the ids of the marks there (none: empty), or `Err` when a place cannot be read (unknown).
pub(crate) fn marked(scope: &StoreKey) -> Result<Vec<String>, String> {
    let mut ids = Vec::new();
    for dir in mark_dirs(scope) {
        let f = dir.join(MARK);
        match std::fs::metadata(&f) {
            // A mark whose words cannot be read is still a mark (its id: what could be read of it, maybe nothing).
            Ok(m) if m.is_file() => ids.push(std::fs::read_to_string(&f).map(|t| t.trim().to_string()).unwrap_or_default()),
            Ok(_) => return Err(format!("a mark that is not a file: {}", f.display())), // i18n: not shown (the log)
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                // Its folder must be a folder or absent: anything else hides whether a mark is there.
                match std::fs::metadata(&dir) {
                    Ok(m) if !m.is_dir() => return Err(format!("a mark's folder that is not a folder: {}", dir.display())), // i18n: not shown (the log)
                    Ok(_) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(format!("{}: {e}", dir.display())),
                }
            }
            Err(e) => return Err(format!("{}: {e}", f.display())),
        }
    }
    Ok(ids)
}

/// Marks the intent in both places with a new id: the id, when at least one was written. The id names the `devices` refused, so
/// that a start after a store that could not be written still knows them ([`refused_by`]).
pub(crate) fn mark_set(scope: &StoreKey, devices: &BTreeSet<String>) -> Option<String> {
    let id = std::iter::once(random_hex()).chain(devices.iter().cloned()).collect::<Vec<_>>().join(" ");
    let mut any = false;
    for dir in mark_dirs(scope) {
        let f = dir.join(MARK);
        any |= std::fs::create_dir_all(&dir).is_ok() && std::fs::write(&f, id.as_bytes()).is_ok() && f.is_file();
    }
    any.then_some(id)
}

/// The devices the mark `id` refuses ([`mark_set`]).
fn refused_by(id: &str) -> impl Iterator<Item = String> + '_ {
    id.split_whitespace().skip(1).map(str::to_string)
}

/// The marks removed (once the store says they are handled). A mark that stays is said, with where, and tried again later;
/// being handled, it no longer counts.
pub(crate) fn mark_clear(scope: &StoreKey) -> Result<(), String> {
    let mut failed = Vec::new();
    for dir in mark_dirs(scope) {
        let f = dir.join(MARK);
        match std::fs::remove_file(&f) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => failed.push(format!("{}: {e}", f.display())),
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(failed.join("; "))
    }
}

/// Whether a mark can be written here now: one file of its own per place (always the same name, overwritten: nothing
/// accumulates), never the marks themselves.
pub(crate) fn mark_works(scope: &StoreKey) -> bool {
    let mut any = false;
    for dir in mark_dirs(scope) {
        let probe = dir.join(PROBE);
        let ok = std::fs::create_dir_all(&dir).is_ok() && std::fs::write(&probe, b"probe").is_ok();
        let _ = std::fs::remove_file(&probe);
        any |= ok;
    }
    any
}

fn handle(k: &mut Kept, ids: &[String]) {
    for id in ids {
        k.handled.insert(id.clone());
    }
    while k.handled.len() > HANDLED_MOST {
        let Some(first) = k.handled.iter().next().cloned() else { break };
        k.handled.remove(&first);
    }
}

// ---- The machine ----------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Decision {
    Always,
    Once,
    AskThePerson,
    Refuse,
}

/// A question up for the person: what is shown of it (the state `Asked` in the store is the truth).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Question {
    pub id: String,
    pub device: String,
    pub request: String,
    pub user: String,
    pub user_name: String,
    pub code: String,
    pub borrowed: bool,
    pub at: Instant,
}

/// Why the machine holds nothing (fail closed), for the person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Trouble {
    /// The store cannot be read or a change of it cannot be kept.
    Store,
    /// A revocation's intent cannot be marked, or its marks cannot be read or removed.
    Marks,
}

pub(crate) struct Machine {
    pub(crate) scope: StoreKey,
    /// Retired (its share replaced or ended): nothing more is decided, given or taken here, ever (round 6).
    retired: bool,
    /// The store as last read back (none: not known, nothing given or taken).
    kept: Option<Kept>,
    /// Revocations (device prefixes) not kept yet: applied again in every write until one reads back.
    pending: BTreeSet<String>,
    /// Devices the person stopped, not kept yet either.
    refusals: BTreeSet<String>,
    trouble: Option<Trouble>,
    /// What is shown of the questions up.
    asks: VecDeque<Question>,
    /// "No" for an hour (this run).
    no: VecDeque<(String, Instant)>,
}

impl Machine {
    /// The start: the marks are read before anything else; a mark found takes every Always back (cleared only once that
    /// reads back); marks that cannot be read, or a way to mark that does not work, hold nothing.
    pub(crate) fn start(scope: StoreKey) -> Machine {
        let mut m = Machine { scope, retired: false, kept: None, pending: BTreeSet::new(), refusals: BTreeSet::new(), trouble: None, asks: VecDeque::new(), no: VecDeque::new() };
        m.recover();
        m
    }

    /// Reads the marks and the store again (a start, or a turn while nothing is held). Every Always is taken back when a mark
    /// is there or when this recovers from a failure (a revocation may have been lost with it).
    pub(crate) fn recover(&mut self) {
        let was_trouble = self.trouble.is_some();
        let marks = marked(&self.scope);
        let Ok(ids) = marks else {
            self.closed(Trouble::Marks, &format!("{marks:?}"));
            return;
        };
        if !mark_works(&self.scope) {
            self.closed(Trouble::Marks, "a mark cannot be written"); // i18n: not shown (the log)
            return;
        }
        // A mark whose revocation the store already read back is obsolete (it could not be deleted): ignored.
        let handled = match load(&self.scope) {
            Ok(k) => k.handled,
            Err(e) => {
                self.closed(Trouble::Store, &e);
                return;
            }
        };
        let live_marks = ids.iter().any(|id| !handled.contains(id));
        self.refusals.extend(ids.iter().filter(|id| !handled.contains(*id)).flat_map(|id| refused_by(id)));
        let refusals = self.refusals.clone();
        let pending: Vec<String> = self.pending.iter().cloned().collect();
        let take_back = live_marks || was_trouble;
        let written = mutate(&self.scope, |k| {
            for (key, e) in k.entries.iter_mut() {
                let revoked = take_back && matches!(e, Entry::Always { .. } | Entry::ThisTime { .. }) || pending.iter().any(|p| key.starts_with(p));
                if revoked {
                    *e = Entry::Revoked { gen: NEW };
                }
            }
            refuse(k, &refusals);
            handle(k, &ids);
        });
        match written {
            Ok(back) => {
                if !ids.is_empty() {
                    if let Err(e) = mark_clear(&self.scope) {
                        orbiters_core::log_warn!("VRChat: a handled revocation mark could not be removed (tried again later): {e}", e = e); // i18n: not shown (the log)
                    }
                }
                self.pending.clear();
                self.refusals.clear();
                self.kept = Some(back);
                self.trouble = None;
            }
            Err(e) => self.closed(Trouble::Store, &e),
        }
    }

    fn closed(&mut self, why: Trouble, detail: &str) {
        orbiters_core::log_warn!("VRChat: what your devices may use is not known ({detail}); nothing is given or taken", detail = detail); // i18n: not shown (the log)
        self.kept = None;
        self.trouble = Some(why);
    }

    /// One transition: the next state written with every pending revocation, read back, then held. False: nothing held.
    pub(crate) fn step(&mut self, change: impl FnOnce(&mut Kept)) -> bool {
        if self.kept.is_none() && self.pending.is_empty() {
            // Not known: recovered first (it may take every Always back).
            self.recover();
            if self.kept.is_none() {
                return false;
            }
        }
        let pending: Vec<String> = self.pending.iter().cloned().collect();
        let refusals = self.refusals.clone();
        let mark = if pending.is_empty() { None } else { mark_set(&self.scope, &refusals) };
        if !pending.is_empty() && mark.is_none() {
            orbiters_core::log_warn!("VRChat: a revocation's intent could not be marked"); // i18n: not shown (the log)
        }
        let written = mutate(&self.scope, |k| {
            for (key, e) in k.entries.iter_mut() {
                if pending.iter().any(|p| key.starts_with(p)) {
                    *e = Entry::Revoked { gen: NEW };
                }
            }
            refuse(k, &refusals);
            // Every mark on disk now is one of these revocations' (or was handled already): all handled by this write.
            if !pending.is_empty() {
                let mut ids = marked(&self.scope).unwrap_or_default();
                ids.extend(mark.clone());
                handle(k, &ids);
            }
            change(k);
        });
        match written {
            Ok(back) => {
                if !pending.is_empty() {
                    // Handled now (its id is in the store): a mark that cannot be removed no longer counts.
                    if let Err(e) = mark_clear(&self.scope) {
                        orbiters_core::log_warn!("VRChat: a handled revocation mark could not be removed (tried again later): {e}", e = e); // i18n: not shown (the log)
                    }
                    self.pending.clear();
                    self.refusals.clear();
                }
                self.kept = Some(back);
                self.trouble = None;
                true
            }
            Err(e) => {
                self.closed(Trouble::Store, &e);
                false
            }
        }
    }

    /// The person stops `device`: whatever it was let before, for every account, and refused from now on even if nothing was
    /// (it may use VRChat through this computer with no grant). Authoritative at once (nothing held until it reads back), marked,
    /// written; kept past a removal, for the same device linked again.
    pub(crate) fn revoke(&mut self, device: &str) -> bool {
        self.pending.insert(format!("{device}|"));
        self.refusals.insert(device.to_string());
        self.asks.retain(|q| q.device != device);
        self.kept = None;
        self.trouble.get_or_insert(Trouble::Store);
        self.step(|_| {})
    }

    /// The way back from [`Self::revoke`], and from a removal: nothing of `device` is refused any more.
    pub(crate) fn allow(&mut self, device: &str) -> bool {
        self.no.retain(|(d, _)| d != device);
        self.step(|k| k.entries.retain(|key, e| key.split('|').next() != Some(device) || !matches!(e, Entry::Revoked { .. })))
    }

    /// The devices refused ([`Self::lets`]), for the view.
    pub(crate) fn refused(&self) -> BTreeSet<String> {
        self.kept().map(|k| k.entries.iter().filter(|(_, e)| matches!(e, Entry::Revoked { .. })).filter_map(|(key, _)| key.split('|').next().map(str::to_string)).collect()).unwrap_or_default()
    }

    /// Retired: its share was replaced or ended. Done under this machine's own lock, before the share leaves the registry, so
    /// anything holding the old share decides nothing more with it (round 6, blocker B).
    pub(crate) fn retire(&mut self) {
        self.retired = true;
        self.asks.clear();
    }

    /// The store as it is on disk now, taken as held when it changed (a writer of the same key elsewhere): read only.
    pub(crate) fn refresh(&mut self) {
        if self.kept.is_some() && self.pending.is_empty() {
            match load(&self.scope) {
                Ok(back) => self.kept = Some(back),
                Err(e) => self.closed(Trouble::Store, &e),
            }
        }
    }

    pub(crate) fn pending(&self) -> bool {
        !self.pending.is_empty()
    }

    /// The store as held (read back), when known, nothing waits and the machine is not retired.
    pub(crate) fn kept(&self) -> Option<&Kept> {
        self.kept.as_ref().filter(|_| self.pending.is_empty() && !self.retired)
    }

    #[cfg(test)]
    pub(crate) fn trouble(&self) -> Option<Trouble> {
        self.trouble
    }

    fn prune(&mut self, now: Instant) {
        self.asks.retain(|q| now.duration_since(q.at) < PROMPT_LIFE);
        self.no.retain(|(_, at)| now.duration_since(*at) < NO_LIFE);
        while self.asks.len() > QUESTIONS_MOST {
            self.asks.pop_front();
        }
        while self.no.len() > QUESTIONS_MOST {
            self.no.pop_front();
        }
    }

    /// Authenticated member policy. A refusal survives retries and restarts.
    /// Record the device/account pair in the existing sealed grant ledger so
    /// revocation and the final handover check use exactly the same state.
    pub(crate) fn member_grant(&mut self, device: &str, user: &str) -> Decision {
        let key = grant_key(device, user);
        let Some(kept) = self.kept() else { return Decision::Refuse };
        if self.no.iter().any(|(d, _)| d == device) || self.pending() || kept.entries.contains_key(&grant_key(device, "")) {
            return Decision::Refuse;
        }
        match kept.entries.get(&key) {
            Some(Entry::Revoked { .. }) => Decision::Refuse,
            Some(Entry::Always { .. }) => Decision::Always,
            _ => {
                if self.step(|k| { k.entries.insert(key, Entry::Always { gen: NEW }); }) {
                    Decision::Always
                } else {
                    Decision::Refuse
                }
            }
        }
    }

    /// Whether `device` may use VRChat through this computer: nothing of it was refused or taken back, and what was decided can
    /// be read.
    pub(crate) fn lets(&self, device: &str) -> bool {
        let Some(kept) = self.kept() else { return false };
        !self.no.iter().any(|(d, _)| d == device) && !self.pending() && !kept.entries.iter().any(|(key, e)| key.split('|').next() == Some(device) && matches!(e, Entry::Revoked { .. }))
    }

    /// What `device`'s `request` for `user`'s session gets now. A new question is the transition to `asked` (written).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn decide(&mut self, device: &str, request: &str, user: &str, user_name: &str, code: &str, borrowed: bool, conflict: bool, now: Instant) -> Decision {
        self.prune(now);
        let Some(kept) = self.kept() else { return Decision::Refuse };
        if conflict {
            return Decision::Refuse;
        }
        let key = grant_key(device, user);
        match kept.entries.get(&key) {
            Some(Entry::Always { .. }) => return Decision::Always,
            Some(Entry::ThisTime { request: r, .. }) if r == request => return Decision::Once,
            _ => {}
        }
        if self.no.iter().any(|(d, _)| d == device) {
            return Decision::Refuse;
        }
        if let Some(Entry::Asked { question, .. }) = kept.entries.get(&key) {
            if self.asks.iter().any(|q| q.id == *question && q.request == request) {
                return Decision::AskThePerson;
            }
        }
        let id = random_hex();
        if !self.step(|k| {
            k.entries.insert(key, Entry::Asked { question: id.clone(), gen: NEW });
        }) {
            return Decision::Refuse;
        }
        self.asks.retain(|q| q.device != device);
        self.asks.push_back(Question { id, device: device.into(), request: request.into(), user: user.into(), user_name: user_name.into(), code: code.into(), borrowed, at: now });
        self.prune(now);
        Decision::AskThePerson
    }

    /// Whether `decision` still holds in the store as just read back (the give's last check).
    pub(crate) fn still(&self, device: &str, user: &str, request: &str, decision: Decision) -> bool {
        let Some(kept) = self.kept() else { return false };
        let Ok(back) = load(&self.scope) else { return false };
        if back != *kept {
            return false;
        }
        match (decision, kept.entries.get(&grant_key(device, user))) {
            (Decision::Always, Some(Entry::Always { .. })) => true,
            (Decision::Once, Some(Entry::ThisTime { request: r, .. })) => r == request && !self.no.iter().any(|(d, _)| d == device),
            _ => false,
        }
    }

    /// The press on question `id` as shown (its code and account): the live question it names, taken off.
    pub(crate) fn take(&mut self, id: &str, code: &str, account: &str, now: Instant) -> Option<Question> {
        self.prune(now);
        let at = self.asks.iter().position(|q| q.id == id && q.code == code && clean_name(&q.user_name) == account)?;
        let q = self.asks.get(at)?.clone();
        let live = self.kept().is_some_and(|k| matches!(k.entries.get(&grant_key(&q.device, &q.user)), Some(Entry::Asked { question, .. }) if *question == q.id));
        if !live {
            return None;
        }
        self.asks.remove(at)
    }

    /// The answer to `q` (taken): Always or This time written; No: the question ends, and the device is refused an hour.
    pub(crate) fn answer(&mut self, q: &Question, consent: Consent, now: Instant) -> bool {
        let key = grant_key(&q.device, &q.user);
        // A yes takes back the refusal of the device that came before it.
        let refused = grant_key(&q.device, "");
        match consent {
            Consent::Always => self.step(|k| {
                k.entries.remove(&refused);
                k.entries.insert(key, Entry::Always { gen: NEW });
            }),
            Consent::ThisTime => {
                let request = q.request.clone();
                self.step(|k| {
                    k.entries.remove(&refused);
                    k.entries.insert(key, Entry::ThisTime { request, gen: NEW });
                })
            }
            Consent::No => {
                self.no.push_back((q.device.clone(), now));
                self.prune(now);
                self.step(|k| {
                    if matches!(k.entries.get(&key), Some(Entry::Asked { .. })) {
                        k.entries.remove(&key);
                    }
                })
            }
        }
    }

    /// The hand-over a This time allowed: consumed (written) before anything leaves.
    pub(crate) fn consume(&mut self, device: &str, user: &str, request: &str) -> bool {
        let key = grant_key(device, user);
        self.step(|k| {
            if matches!(k.entries.get(&key), Some(Entry::ThisTime { request: r, .. }) if r == request) {
                k.entries.remove(&key);
            }
        })
    }

    /// Devices that left the roster: their states become tombstones (pending until read back), what is shown of them goes.
    pub(crate) fn departed(&mut self, devices: &[String]) {
        if devices.is_empty() {
            return;
        }
        self.asks.retain(|q| !devices.contains(&q.device));
        self.no.retain(|(d, _)| !devices.contains(d));
        for d in devices {
            self.pending.insert(format!("{d}|"));
        }
        self.kept = None;
        self.trouble.get_or_insert(Trouble::Store);
        self.step(|_| {});
    }

    /// The person's Reset: every state gone, this device takes nothing until a sign-in here; the marks go once that reads back.
    pub(crate) fn reset(&mut self) -> bool {
        match reset(&self.scope, &self.refusals) {
            Ok(back) => {
                if let Err(e) = mark_clear(&self.scope) {
                    orbiters_core::log_warn!("VRChat: a revocation mark could not be removed (tried again later): {e}", e = e); // i18n: not shown (the log)
                }
                self.pending.clear();
                self.refusals.clear();
                self.asks.clear();
                self.kept = Some(back);
                self.trouble = None;
                true
            }
            Err(e) => {
                self.closed(Trouble::Store, &e);
                false
            }
        }
    }

    pub(crate) fn set_no_asking(&mut self, no: bool) -> bool {
        self.step(|k| k.no_asking = no)
    }

    /// For the view: the questions up, the devices allowed always, and why nothing is held.
    pub(crate) fn view(&mut self, now: Instant) -> (Vec<Question>, BTreeSet<String>, Option<Trouble>) {
        self.prune(now);
        let always = self.kept().map(|k| k.entries.iter().filter(|(_, e)| matches!(e, Entry::Always { .. })).filter_map(|(key, _)| key.split('|').next().map(str::to_string)).collect()).unwrap_or_default();
        let asks = if self.kept().is_some() { self.asks.iter().cloned().collect() } else { Vec::new() };
        (asks, always, self.trouble)
    }

    pub(crate) fn takes(&self) -> bool {
        self.kept().is_some_and(|k| !k.no_asking)
    }

    /// Whether this device takes the others' sessions, by the store as it is on disk NOW (the commit of a taking: a refusal
    /// written by a sign-out elsewhere is seen even before this machine read it).
    pub(crate) fn takes_now(&self) -> bool {
        self.kept().is_some_and(|k| load(&self.scope).is_ok_and(|back| back.version == k.version && !back.no_asking))
    }

}
