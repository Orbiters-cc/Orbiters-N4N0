use super::*;
use orbiters_pictures::{db::Db, hex};
use std::{cell::Cell, io::Read};

const POLL: Duration = Duration::from_millis(300);
const HEARTBEAT: Duration = Duration::from_secs(600);
/// Making it without a cut for this long counts as getting on.
const STEADY: Duration = Duration::from_secs(10);
const DAY: Duration = Duration::from_secs(86400);
/// A receipt, or what could not be read, is of no use to anyone after that.
const RECEIPT: Duration = Duration::from_secs(30 * 86400);
/// The free space under which not even the newest part-way input is kept.
const ROOM: u64 = 4 << 30;
#[derive(Serialize, Deserialize, Clone)]
pub struct Request {
    dir: PathBuf,
    identity: owned::FileId,
    nonce: [u8; 16],
    target: Target,
    wait: bool,
    input: Option<Id>,
    version: String,
    // A restart is a background resume, even for an originally explicit job.
    #[serde(skip)]
    pressed: bool,
}
impl Request {
    fn tag(&self) -> String {
        uuid::Uuid::from_bytes(self.nonce).simple().to_string()
    }
    fn record(&self, host: &Host) -> PathBuf {
        host.data.join(format!("{}.request", self.tag()))
    }
    fn save(&self, host: &Host) -> Result<()> {
        let data = serde_json::to_vec(self).map_err(|_| Reason::DiskHere)?;
        fsx::write_atomic(&self.record(host), &Db::in_memory(&host.key).seal("3d", self.tag().as_bytes(), &data))?;
        Ok(())
    }
    fn stage(&self) -> PathBuf {
        self.dir.with_file_name(format!(".orbiters-3d-{}", self.tag()))
    }
    fn unchanged(&self, host: &Host) -> bool {
        owned::is_same(&self.dir, self.identity)
            && !fsx::is_link(&self.dir)
            && self.dir.join("manifest.json").is_file()
            && !rec::dir(&self.dir).exists()
            && !self.dir.join(rec::OLD_DIR).exists()
            && host.queue.available(&self.dir)
    }
    fn completed(&self) -> bool {
        if !owned::is_same(&self.dir, self.identity) {
            return false;
        }
        let Some(input) = self.input else { return false };
        fs::read(rec::dir(&self.dir).join(rec::REPORT_FILE))
            .ok()
            .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
            .is_some_and(|v| v["remote_job"] == self.tag() && v["input_hash"] == hex(&input))
    }
    fn first_is_ours(&self) -> bool {
        let path = rec::first_dir(&self.dir).join(rec::FIRST_FILE);
        fs::read(path).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()).is_some_and(|v| v["remote_job"] == self.tag())
    }
    fn cleanup(&self) {
        removed(&self.stage());
        if owned::is_same(&self.dir, self.identity) && self.first_is_ours() {
            removed(&rec::first_dir(&self.dir));
        }
    }
}
#[derive(Default)]
pub struct Outgoing {
    pub pressed: bool,
    pub stop: AtomicBool,
    pub published: Mutex<Option<(DeviceId, Key, Source)>>,
    /// What this computer could not read while it sent: no other line and no other try brings it.
    pub failed: Mutex<Option<Reason>>,
}
/// How long a job that keeps losing the other computer goes on. Only what got further starts it anew: bytes that arrived there or
/// here, training that advanced. An answer alone does not, or a transfer that fails each time would begin again for ever.
#[derive(Default)]
struct Patience {
    failure: Cell<Option<Instant>>,
    /// After a restart, until the other computer answered once.
    starting: Cell<bool>,
    sent: Cell<u64>,
    training: Cell<u16>,
    steady: Cell<Option<Instant>>,
}
impl Patience {
    fn further(&self) {
        self.failure.set(None)
    }
    fn answered(&self) {
        if self.starting.replace(false) {
            self.further()
        }
    }
    /// Bytes that crossed in the run there, which counts anew when it starts anew.
    fn sent(&self, n: u64) {
        if self.sent.replace(n) != n && n > 0 {
            self.further()
        }
    }
    fn trained(&self, p: Progress) {
        if p.permille > self.training.get() {
            self.training.set(p.permille);
            self.further()
        }
        // A pause or a long step without a number: contact held through it is worth as much.
        match self.steady.get() {
            Some(t) if t.elapsed() >= STEADY => self.further(),
            Some(_) => (),
            None => self.steady.set(Some(Instant::now())),
        }
    }
    /// Whether that was one failure too many: it has been failing for `retry`.
    fn over(&self, retry: Duration) -> bool {
        self.steady.set(None);
        let first = self.failure.get().unwrap_or_else(Instant::now);
        self.failure.set(Some(first));
        first.elapsed() >= if self.starting.get() { Duration::from_secs(30) } else { retry }
    }
}
/// A folder moved or removed that another program (an antivirus scan, an indexer, a worker just ended) holds for a moment, as Windows
/// allows it to: tried again for up to `times` short waits, each twice as long. A name that is there, or gone, is an answer.
fn settled(times: u32, mut f: impl FnMut() -> std::io::Result<()>) -> std::io::Result<()> {
    use std::io::ErrorKind::{AlreadyExists, NotFound, StorageFull};
    let mut wait = Duration::from_millis(50);
    for _ in 0..times {
        match f() {
            Err(e) if !matches!(e.kind(), AlreadyExists | NotFound | StorageFull) => thread::sleep(wait),
            answer => return answer,
        }
        wait *= 2;
    }
    f()
}
fn removed(dir: &Path) {
    let _ = settled(6, || fs::remove_dir_all(dir));
}
/// Gives a folder a time. Windows opens one only when told that it is a folder.
pub(super) fn dated(dir: &Path, at: std::time::SystemTime) -> std::io::Result<()> {
    #[cfg(windows)]
    let folder = {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
        fs::OpenOptions::new().write(true).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(dir)?
    };
    #[cfg(not(windows))]
    let folder = fs::File::open(dir)?;
    folder.set_modified(at)
}
fn aged(path: &Path) -> Duration {
    path.symlink_metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).unwrap_or_default()
}
impl Service {
    fn row(&self, dir: &Path, incoming: bool, f: impl FnOnce(&mut Job)) {
        self.show(|v| {
            if !v.jobs.iter().any(|j| j.dir == dir) {
                v.jobs.retain(|j| !matches!(j.state, State::Stopped | State::Finished | State::Local(None)));
                v.jobs.push(Job {
                    dir: dir.into(),
                    incoming,
                    device: String::new(),
                    state: State::Preparing,
                    progress: 0,
                    first: false,
                    sent: 0,
                    received: 0,
                    total: 0,
                    wait: false,
                })
            }
            f(v.jobs.iter_mut().find(|j| j.dir == dir).unwrap())
        })
    }
    fn refuse(&self, dir: &Path, reason: Reason, make: bool) {
        self.show(|v| v.refused(dir, reason, make))
    }
    /// What nothing needs any more: folders whose removal was cut off, old receipts, and part-way inputs over the limit. The newest
    /// of those stays while the disk allows it, or a cut late in a large transfer would lose all of it.
    pub fn sweep(&self) {
        self.sweep_inputs(true);
    }
    /// Whether that removed an input.
    fn sweep_inputs(&self, keep: bool) -> bool {
        self.ended.locked().retain(|_, (_, t)| t.elapsed() < DAY);
        let root = &self.host.data;
        let Ok(entries) = fs::read_dir(root) else { return false };
        for entry in entries.flatten() {
            if self.host.queue.transfer_held() {
                return false;
            }
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if fsx::is_link(&path) {
                continue;
            }
            if name.starts_with(".discard-") {
                let _ = fs::remove_dir_all(&path);
            } else if (name.ends_with(".ended") || name.contains(".bad-")) && path.is_file() && aged(&path) >= RECEIPT {
                let _ = fs::remove_file(&path);
            }
        }
        let Ok(entries) = fs::read_dir(root) else { return false };
        let Some(free) = (self.host.free)(root) else { return false };
        let limit = (20u64 << 30).min(free / 10);
        let mut dirs = Vec::new();
        let mut total = 0u64;
        let mut removed = false;
        for entry in entries.flatten() {
            if self.host.queue.transfer_held() {
                return false;
            }
            let path = entry.path();
            if !entry.file_name().to_str().is_some_and(|s| s.starts_with("in-") && s.len() == 67 && s[3..].bytes().all(|b| b.is_ascii_hexdigit()))
                || fsx::is_link(&path)
                || !path.is_dir()
                || self.incoming.locked().as_ref().is_some_and(|i| i.dir == path)
            {
                continue;
            }
            let Ok(modified) = entry.metadata().and_then(|m| m.modified()) else { continue };
            let size = orbiters_core::bundle::folder_size(&path);
            dirs.push((modified, path, size));
            total = total.saturating_add(size);
        }
        dirs.sort();
        let newest = dirs.len().saturating_sub(1);
        for (n, (t, path, size)) in dirs.into_iter().enumerate() {
            if self.host.queue.transfer_held() {
                break;
            }
            let young = t.elapsed().unwrap_or_default() < DAY;
            if keep && young && (total <= limit || n == newest && free >= ROOM) {
                break;
            }
            // Serialize the short rename with Start. Never race removal against
            // a new resume of this same key.
            let trash = root.join(format!(".discard-{}", uuid::Uuid::new_v4()));
            {
                let active = self.incoming.locked();
                if active.as_ref().is_some_and(|i| i.dir == path) || fsx::rename_new(&path, &trash).is_err() {
                    continue;
                }
            }
            if fs::remove_dir_all(trash).is_ok() {
                removed = true;
                total = total.saturating_sub(size)
            }
        }
        removed
    }
    pub fn recover(self: &Arc<Self>) {
        self.sweep();
        let root = &self.host.data;
        let Ok(entries) = fs::read_dir(root) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            if fsx::is_link(&path) {
                continue;
            }
            if path.extension().is_some_and(|e| e == "request") {
                let Some(tag) = path.file_stem().and_then(|n| n.to_str()) else { continue };
                let r = fs::read(&path)
                    .ok()
                    .and_then(|b| Db::in_memory(&self.host.key).unseal("3d", tag.as_bytes(), &b))
                    .and_then(|b| serde_json::from_slice::<Request>(&b).ok());
                if let Some(mut r) = r.filter(|r| r.tag() == tag) {
                    r.version = self.host.version.clone();
                    self.send(r, true)
                } else {
                    let _ = fsx::rename_new(&path, &path.with_extension(format!("bad-{}", uuid::Uuid::new_v4())));
                    self.show(|v| v.error = Some(Reason::DiskHere))
                }
            }
        }
    }
    pub fn command(self: &Arc<Self>, cmd: Command) {
        if !(self.host.current)() {
            return;
        }
        let pressed = matches!(cmd, Command::Make { .. });
        match cmd {
            Command::Dismiss(dir) => self.show(|v| {
                v.asked_again(&dir);
                v.jobs.retain(|j| j.dir != dir || !matches!(j.state, State::Stopped | State::Finished | State::Local(_) | State::Failed(_)))
            }),
            Command::Stop(dir) => {
                if let Some(o) = self.outgoing.locked().get(&dir) {
                    o.stop.store(true, Ordering::Release)
                }
            }
            Command::Estimate(dir) => {
                if !self.host.queue.available(&dir) {
                    self.refuse(&dir, Reason::Changed, false);
                    return;
                }
                // An open page asks again and again. One comparison of a capture answers all that came meanwhile.
                if !self.comparing.locked().insert(dir.clone()) {
                    return;
                }
                let s = self.clone();
                let of = dir.clone();
                let started = thread::Builder::new().name("estimate-3d".into()).spawn(move || {
                    orbiters_projects::discovery::low_priority();
                    let _one = s.turn.locked();
                    match s.listed(&dir) {
                        Ok(list) => {
                            let offer = s.estimate(&dir, &list);
                            s.show(|v| v.compared(offer))
                        }
                        Err(e) => s.refuse(&dir, e, false),
                    }
                    s.comparing.locked().remove(&dir);
                });
                if started.is_err() {
                    self.comparing.locked().remove(&of);
                }
            }
            Command::Make { dir, target, wait } | Command::MakeBackground { dir, target, wait } => {
                self.show(|v| v.asked_again(&dir));
                let Ok(identity) = owned::id_of(&dir) else {
                    self.refuse(&dir, Reason::Changed, true);
                    return;
                };
                let r =
                    Request { pressed, dir, identity, nonce: *uuid::Uuid::new_v4().as_bytes(), target, wait, input: None, version: self.host.version.clone() };
                if !r.unchanged(&self.host) {
                    self.refuse(&r.dir, Reason::Changed, true);
                    return;
                }
                self.send(r, false)
            }
        }
    }
    /// What `dir` would send, for a comparison: read whole once, then again only when a file changed. A capture that is made is
    /// always read anew.
    fn listed(&self, dir: &Path) -> Result<Arc<List>> {
        let stop = || !self.active();
        let gate = Gate::new(self, None, &stop, Role::Sender(false));
        if gate.held() {
            return Ok(Arc::new(List::sizes(dir)?));
        }
        let looks = files::stamp(dir);
        if let Some((_, _, list)) = self.lists.locked().iter().find(|(d, was, _)| d == dir && Some(*was) == looks) {
            return Ok(list.clone());
        }
        #[cfg(test)]
        self.compared.fetch_add(1, Ordering::Relaxed);
        let list = Arc::new(List::input(dir, &|| gate.stopped()).map_err(ours)?);
        let mut lists = self.lists.locked();
        lists.retain(|(d, ..)| d != dir);
        if let Some(looks) = looks {
            lists.push((dir.into(), looks, list.clone()));
            let over = lists.len().saturating_sub(8);
            lists.drain(..over);
        }
        Ok(list)
    }
    fn send(self: &Arc<Self>, mut r: Request, recovered: bool) {
        let o = Arc::new(Outgoing { pressed: r.pressed, ..Default::default() });
        {
            let mut active = self.outgoing.locked();
            if active.contains_key(&r.dir) {
                return;
            }
            active.insert(r.dir.clone(), o.clone());
        }
        let dir = r.dir.clone();
        let s = self.clone();
        self.row(&r.dir, false, |j| {
            j.state = State::Preparing;
            j.sent = 0;
            j.received = 0;
            j.wait = r.wait;
            j.first = r.first_is_ours();
            j.progress = 0
        });
        if thread::Builder::new()
            .name("send-3d".into())
            .spawn(move || {
                orbiters_projects::discovery::low_priority();
                let result = s.request(&mut r, &o, recovered);
                let stopped = o.stop.load(Ordering::Acquire);
                let published = o.published.locked().take();
                if let Some((device, key, _)) = published {
                    let _ = s.call(device, Ask::Stop(key));
                }
                let state = if result.is_ok() {
                    State::Finished
                } else if stopped {
                    State::Stopped
                } else if (s.stopped.load(Ordering::Acquire) || !(s.host.current)()) && (r.wait || (s.host.current)() || !s.host.queue.retiring()) {
                    // Closing the app preserves the sealed request. Permanent
                    // retirement returns non-waiting work to the local queue.
                    return;
                } else if result == Err(Reason::Changed) || !r.unchanged(&s.host) {
                    State::Failed(Reason::Changed)
                } else if r.wait && r.target != Target::Here {
                    State::Failed(result.unwrap_err())
                } else {
                    r.cleanup();
                    match s.host.queue.here(&r.dir) {
                        Ok(()) => State::Local(if r.target == Target::Here { None } else { result.err() }),
                        Err(e) => State::Failed(e),
                    }
                };
                r.cleanup();
                let _ = fs::remove_file(r.record(&s.host));
                s.outgoing.locked().remove(&r.dir);
                s.row(&r.dir, false, |j| {
                    j.state = state;
                    j.first = false;
                    if state == State::Finished {
                        j.progress = 1000
                    }
                })
            })
            .is_err()
        {
            self.outgoing.locked().remove(&dir);
            self.row(&dir, false, |j| j.state = State::Failed(Reason::Worker))
        }
    }
    fn request(&self, r: &mut Request, o: &Outgoing, recovered: bool) -> Result<()> {
        if r.completed() {
            return self.host.queue.publish(&r.dir, false, &mut || if r.completed() { Ok(()) } else { Err(Reason::Changed) });
        }
        if !r.unchanged(&self.host) {
            return Err(Reason::Changed);
        }
        r.save(&self.host)?;
        if r.target == Target::Here {
            return Err(Reason::Stopped);
        }
        let stop = || o.stop.load(Ordering::Acquire) || self.stopped.load(Ordering::Acquire) || !(self.host.current)();
        let gate = Gate::new(self, None, &stop, Role::Sender(r.pressed));
        if gate.held() {
            self.row(&r.dir, false, |j| j.state = State::Paused);
        }
        let source = Source::new(r.dir.clone(), List::input_gated(&r.dir, &gate).map_err(ours)?)?;
        if r.input.is_some_and(|old| old != source.hash) {
            return Err(Reason::Changed);
        }
        r.input = Some(source.hash);
        if r.target == Target::Automatic {
            let offer = self.estimate(&r.dir, &source.list);
            r.target = offer.fastest.clone().map_or(Target::Here, Target::Device);
            self.show(|v| v.compared(offer));
        }
        let Target::Device(name) = &r.target else { return Err(Reason::Stopped) };
        r.save(&self.host)?;
        self.row(&r.dir, false, |j| {
            j.device = name.clone();
            j.total = source.list.bytes()
        });
        let key = Key { input: source.hash, nonce: r.nonce };
        #[cfg(test)]
        crate::tests::interrupt("request");
        let patience = Patience { starting: Cell::new(recovered), ..Default::default() };
        loop {
            if stop() {
                return Err(Reason::Stopped);
            }
            if !r.unchanged(&self.host) {
                return Err(Reason::Changed);
            }
            let result = self.device(name).and_then(|d| {
                if r.version != self.host.version {
                    return Err(Reason::Update);
                }
                *o.published.locked() = Some((d, key, source.clone()));
                self.follow(r, o, d, key, &stop, &patience)
            });
            let Err(e) = result else { return Ok(()) };
            if let Some(ours) = *o.failed.locked() {
                return Err(ours);
            }
            if stop() || !matches!(e, Reason::Offline | Reason::Busy | Reason::Playing | Reason::Battery | Reason::Update) {
                return Err(e);
            }
            if e == Reason::Offline {
                self.lost(name)
            }
            if !r.wait && (e != Reason::Offline || patience.over(self.times.locked().retry)) {
                return Err(e);
            }
            self.row(&r.dir, false, |j| j.state = State::Waiting(e));
            let since = Instant::now();
            while since.elapsed() < self.times.locked().retry && !stop() {
                thread::sleep(Duration::from_millis(50))
            }
        }
    }
    fn follow(&self, r: &Request, o: &Outgoing, d: DeviceId, key: Key, stop: &dyn Fn() -> bool, patience: &Patience) -> Result<()> {
        check(matches!(self.call(d, Ask::Start(key, r.version.clone()))?, Answer::Ack))?;
        patience.answered();
        let mut first = r.first_is_ours();
        loop {
            if stop() {
                return Err(Reason::Stopped);
            }
            if !r.unchanged(&self.host) {
                return Err(Reason::Changed);
            }
            if let Some(ours) = *o.failed.locked() {
                return Err(ours);
            }
            // Nothing crosses while this computer records: that it gets no further then is its own doing.
            if self.sender_held(r.pressed) {
                patience.further()
            }
            let Answer::Poll(k, u) = self.call(d, Ask::Poll(key))? else { return Err(Reason::Invalid) };
            check(k == key)?;
            patience.sent(u.sent);
            if let Some(p) = u.progress.filter(|_| u.error.is_none() && u.result.is_none()) {
                patience.trained(p)
            }
            if let Some(e) = u.error {
                return Err(e);
            }
            self.row(&r.dir, false, |j| {
                j.sent = u.sent.min(j.total);
                j.state = State::Sending;
                if let Some(p) = u.progress {
                    j.progress = p.permille.min(1000);
                    j.state = state(p)
                }
            });
            if let Some(hash) = u.result {
                return self.receive(r, d, key, Part::Result, hash, stop, patience);
            }
            if let Some(hash) = u.first.filter(|_| !first) {
                self.receive(r, d, key, Part::First, hash, stop, patience)?;
                #[cfg(test)]
                crate::tests::interrupt("first");
                first = true;
                self.row(&r.dir, false, |j| j.first = true);
            }
            thread::sleep(POLL);
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn receive(&self, r: &Request, d: DeviceId, key: Key, part: Part, hash: Id, stop: &dyn Fn() -> bool, patience: &Patience) -> Result<()> {
        let finished = AtomicBool::new(false);
        thread::scope(|scope| {
            let heartbeat = scope.spawn(|| loop {
                thread::park_timeout(Duration::from_millis(500));
                if finished.load(Ordering::Acquire) || !self.valid(d) {
                    break;
                }
                if !matches!(self.call(d,Ask::Poll(key)),Ok(Answer::Poll(k,_)) if k==key) {
                    break;
                }
            });
            let result = self.install(r, d, key, part, hash, stop, patience);
            finished.store(true, Ordering::Release);
            heartbeat.thread().unpark();
            result
        })
    }
    #[allow(clippy::too_many_arguments)]
    fn install(&self, r: &Request, d: DeviceId, key: Key, part: Part, hash: Id, stop: &dyn Fn() -> bool, patience: &Patience) -> Result<()> {
        let first = part == Part::First;
        let pull = Pull { service: self, device: d, key, part, stop, role: Role::Sender(r.pressed) };
        let list = pull.list(hash)?;
        let name = if first { rec::FIRST_DIR } else { rec::DIR };
        let stage = r.stage();
        if fsx::is_link(&stage) {
            return Err(Reason::DiskHere);
        }
        let root = stage.join(hex(&hash));
        let base = self.view.locked().jobs.iter().find(|j| j.dir == r.dir).map_or(0, |j| j.received);
        if !first {
            self.row(&r.dir, false, |j| {
                j.state = State::Returning;
                j.total = base.saturating_add(list.bytes())
            })
        }
        let mut last = Instant::now();
        let mut received = 0;
        pull.fetch(&root, &list, |n| {
            received = n;
            patience.further();
            if last.elapsed() >= POLL {
                self.row(&r.dir, false, |j| j.received = base + n);
                last = Instant::now()
            }
        })?;
        self.row(&r.dir, false, |j| j.received = base + received);
        let gate = Gate::new(self, Some(d), stop, Role::Sender(r.pressed));
        if gate.stopped() {
            return Err(Reason::Offline);
        }
        validate_result(&root, first, &r.dir, &gate)?;
        if !r.unchanged(&self.host)
            || List::input_gated(&r.dir, &gate).map_err(|e| if e == Reason::Stopped { Reason::Offline } else { ours(e) })?.digest()? != key.input
        {
            return Err(Reason::Changed);
        }
        // A crash cannot make the next resume treat a decorated report as a
        // partial file of the original stream. Decorate a separate install tree.
        let install = stage.join("ready");
        if install.try_exists()? {
            fs::remove_dir_all(&install)?
        }
        settled(5, || fsx::rename_new(&root, &install))?;
        let report = install.join(if first { rec::FIRST_FILE } else { rec::REPORT_FILE });
        let mut v: serde_json::Value = serde_json::from_slice(&fs::read(&report)?).map_err(|_| Reason::Invalid)?;
        check(v["remote_job"] == r.tag() && v["input_hash"] == hex(&key.input))?;
        v["made_on"] = serde_json::json!(peer(d));
        if let Some(name) = self.host.queue.display_name(&peer(d)) {
            v["computer"] = serde_json::json!(name)
        }
        if gate.stopped() {
            return Err(Reason::Offline);
        }
        fsx::write_atomic(&report, &serde_json::to_vec_pretty(&v).map_err(|_| Reason::Invalid)?)?;
        let Answer::Poll(k, update) = self.call(d, Ask::Poll(key))? else { return Err(Reason::Invalid) };
        check(k == key)?;
        if let Some(e) = update.error {
            return Err(e);
        }
        self.host.queue.publish(&r.dir, first, &mut || {
            if stop() {
                return Err(Reason::Stopped);
            }
            if !self.valid(d) {
                return Err(Reason::Offline);
            }
            if !owned::is_same(&r.dir, r.identity) || rec::result_dir(&r.dir).exists() || !r.dir.join("manifest.json").is_file() {
                return Err(Reason::Changed);
            }
            settled(5, || fsx::rename_new(&install, &r.dir.join(name))).map_err(|e| {
                if e.kind() == std::io::ErrorKind::AlreadyExists {
                    Reason::Changed
                } else {
                    Reason::from(e)
                }
            })?;
            #[cfg(test)]
            if !first {
                crate::tests::interrupt("installed");
            }
            Ok(())
        })
    }
}

/// What is wrong with a list of this computer's own capture is the capture, not what the other one sent.
fn ours(e: Reason) -> Reason {
    if e == Reason::Invalid {
        Reason::Unusable
    } else {
        e
    }
}
fn state(p: Progress) -> State {
    if p.finished {
        State::Returning
    } else if p.paused {
        State::Paused
    } else if p.queued {
        State::Queued
    } else {
        State::Running
    }
}
fn validate_result(root: &Path, first: bool, dir: &Path, gate: &Gate) -> Result<()> {
    let ply = fs::File::open(root.join(rec::PLY_FILE))?;
    let size = ply.metadata()?.len();
    let mut head = vec![];
    ply.take(4096).read_to_end(&mut head)?;
    let len = head.windows(11).position(|w| w == b"end_header\n").ok_or(Reason::Invalid)? + 11;
    let header = std::str::from_utf8(&head[..len]).map_err(|_| Reason::Invalid)?;
    check(header.starts_with("ply\nformat binary_little_endian 1.0\n"))?;
    let count = header.lines().find_map(|l| l.strip_prefix("element vertex ")?.parse::<u64>().ok()).ok_or(Reason::Invalid)?;
    let properties = [
        "x",
        "y",
        "z",
        "nx",
        "ny",
        "nz",
        "f_dc_0",
        "f_dc_1",
        "f_dc_2",
        "opacity",
        "scale_0",
        "scale_1",
        "scale_2",
        "rot_0",
        "rot_1",
        "rot_2",
        "rot_3",
        "sky",
        "seen_weight",
        "seen_views",
        "seen_sectors",
        "seen_rate",
        "seen_beyond",
    ];
    check(header.lines().filter_map(|line| line.strip_prefix("property float ")).eq(properties))?;
    check((1..=10_000_000).contains(&count) && size == len as u64 + count * properties.len() as u64 * 4)?;
    let sky = root.join(rec::SKY_FILE);
    if sky.try_exists()? {
        let mut h = [0u8; 26];
        fs::File::open(sky)?.read_exact(&mut h)?;
        check(&h[..16] == b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")?;
        let w = u32::from_be_bytes(h[16..20].try_into().unwrap());
        let height = u32::from_be_bytes(h[20..24].try_into().unwrap());
        check((4..=8192).contains(&w) && w % 4 == 0 && height == w / 2 && h[24] == 8 && matches!(h[25], 2 | 6))?;
    }
    if first {
        let f: rec::First = serde_json::from_slice(&fs::read(root.join(rec::FIRST_FILE))?).map_err(|_| Reason::Invalid)?;
        return check(f.iteration > 0 && f.iteration <= f.iterations);
    }
    let report: rec::Report = serde_json::from_slice(&fs::read(root.join(rec::REPORT_FILE))?).map_err(|_| Reason::Invalid)?;
    check(
        report.gaussians as u64 == count
            && report.iterations > 0
            && report.keyframes_used >= 2
            && report.keyframes_used <= report.keyframes_total
            && report.width > 0
            && report.height > 0
            && report.width as u64 * report.height as u64 <= 16 << 20,
    )?;
    let held = root.join(rec::HELD_OUT_DIR);
    let renders = if held.try_exists()? { fs::read_dir(&held)?.count() } else { 0 };
    check(report.held_out_keyframes.len() == renders && renders <= report.keyframes_used)?;
    let mut seen = std::collections::BTreeSet::new();
    for &k in &report.held_out_keyframes {
        check(k >= 0 && seen.insert(k) && dir.join("keyframes").join(orbiters_core::bundle::keyframe_file(k)).is_file())?;
        let bytes = gate.image(&held.join(format!("{k:06}.qoi"))).map_err(|_| Reason::Invalid)?;
        check(orbiters_core::contracts::qoi::decode_rgba_sized(&bytes, report.width, report.height).is_ok())?;
    }
    let preview = gate.image(&root.join(rec::PREVIEW_FILE))?;
    check(orbiters_core::contracts::qoi::decode_rgba_sized(&preview, report.width, report.height).is_ok())
}

impl Service {
    pub fn accept(self: &Arc<Self>, device: DeviceId, key: Key) -> Result<()> {
        let mut slot = self.incoming.locked();
        self.terminal(device, key)?;
        if let Some(i) = slot.as_ref() {
            if i.key != key || i.device != device {
                return Err(Reason::Busy);
            }
            *i.last.locked() = Instant::now();
            return Ok(());
        }
        if let Some(reason) = self.host.queue.capacity().refusal() {
            return Err(reason);
        }
        let token = blake3::hash(&postcard::to_stdvec(&(device.as_bytes(), key, &self.host.version))?);
        let dir = self.host.data.join(format!("in-{}", token.to_hex()));
        let i = Arc::new(Incoming {
            device,
            key,
            dir,
            last: Mutex::new(Instant::now()),
            stop: Default::default(),
            update: Default::default(),
            first: Default::default(),
            result: Default::default(),
        });
        *slot = Some(i.clone());
        self.wake_status();
        let s = self.clone();
        if thread::Builder::new()
            .name("make-3d".into())
            .spawn(move || {
                orbiters_projects::discovery::low_priority();
                s.borrowed(&i);
                s.incoming.locked().take();
                s.sweep();
            })
            .is_err()
        {
            *slot = None;
            return Err(Reason::Worker);
        }
        Ok(())
    }
    fn borrowed(&self, i: &Incoming) {
        let dir = &i.dir;
        let expired = || i.last.locked().elapsed() > HEARTBEAT;
        let stop = || i.stop.load(Ordering::Acquire) || !self.authorized(i.device) || expired() || self.host.queue.capacity().off;
        self.row(dir, true, |j| {
            j.device = peer(i.device);
            j.state = State::Sending
        });
        let mut result = self.train(i, &stop);
        if self.host.queue.capacity().off {
            result = Err(Reason::Off)
        } else if result == Err(Reason::Stopped) && !i.stop.load(Ordering::Acquire) && (!self.valid(i.device) || expired()) {
            result = Err(Reason::Offline)
        }
        if let Err(e) = result {
            if expired() && !i.stop.load(Ordering::Acquire) || (self.stopped.load(Ordering::Acquire) && (self.host.current)()) {
                self.host.queue.checkpoint(dir);
            } else {
                self.host.queue.cancel(dir);
            }
            if !i.stop.load(Ordering::Acquire)
                && matches!(e, Reason::Worker | Reason::Stopped | Reason::Invalid | Reason::DiskHere | Reason::NoSpaceHere | Reason::Off)
            {
                self.end(i.device, i.key, e);
            }
            i.update.locked().error = Some(e);
            self.row(dir, true, |j| j.state = State::Failed(e));
        }
        while result.is_ok() && !stop() {
            thread::sleep(POLL)
        }
        if i.stop.load(Ordering::Acquire) || result.is_err_and(|e| !matches!(e, Reason::Stopped | Reason::Offline | Reason::Busy)) {
            // Its worker may still be on its way out, with a file open.
            removed(dir);
        } else {
            let _ = dated(dir, std::time::SystemTime::now());
        }
        if !matches!(result, Err(Reason::Worker | Reason::DiskHere | Reason::Invalid | Reason::NoSpaceHere)) {
            self.show(|v| v.jobs.retain(|j| j.dir != *dir));
        }
    }
    fn train(&self, i: &Incoming, stop: &dyn Fn() -> bool) -> Result<()> {
        let dir = &i.dir;
        let pull = Pull { service: self, device: i.device, key: i.key, part: Part::Input, stop, role: Role::Helper(i.key) };
        let list = pull.list(i.key.input)?;
        self.row(dir, true, |j| j.total = list.bytes());
        let mut sent = 0;
        let mut last = Instant::now();
        let mut fetch = || {
            pull.fetch(dir, &list, |n| {
                sent = n;
                // Exact for the other computer, which goes on for as long as this grows.
                i.update.locked().sent = n;
                if last.elapsed() >= POLL {
                    last = Instant::now();
                    self.row(dir, true, |j| j.sent = n);
                }
            })
        };
        // What is kept of a job that may never come back makes room for one that is here.
        match fetch() {
            Err(Reason::NoSpaceHere) if self.sweep_inputs(false) => fetch(),
            done => done,
        }?;
        self.row(dir, true, |j| {
            j.sent = sent;
            j.state = State::Queued
        });
        if stop() {
            return Err(Reason::Stopped);
        }
        let gate = Gate::new(self, Some(i.device), stop, Role::Helper(i.key));
        if gate.stopped() {
            return Err(Reason::Offline);
        }
        if !rec::dir(dir).join(rec::REPORT_FILE).exists() {
            list.prepare(dir, &|| gate.stopped(), Some(&gate)).map_err(|e| gate.told(e))?;
            // A single retry reuses verified input. Keep the final failure
            // associated with this key even when the last poll was lost.
            for attempt in 0..=1 {
                if stop() {
                    return Err(Reason::Stopped);
                }
                match self.run_worker(i, stop) {
                    Err(Reason::Worker) if attempt == 0 => {
                        self.host.queue.cancel(dir);
                        thread::sleep(POLL);
                    }
                    answer => {
                        answer?;
                        break;
                    }
                }
            }
        }
        if gate.stopped() {
            return Err(Reason::Offline);
        }
        #[cfg(test)]
        crate::tests::interrupt("trained");
        let root = rec::dir(dir);
        stamp(&root.join(rec::REPORT_FILE), i.key)?;
        let output = List::output(&root, Part::Result, &|| gate.stopped(), Some(&gate)).map_err(|e| gate.told(e))?;
        let source = Source::new(root, output)?;
        let hash = source.hash;
        *i.result.locked() = Some(source);
        i.update.locked().result = Some(hash);
        self.row(dir, true, |j| {
            j.state = State::Returning;
            j.total = i.result.locked().as_ref().unwrap().list.bytes()
        });
        Ok(())
    }
    fn run_worker(&self, i: &Incoming, stop: &dyn Fn() -> bool) -> Result<()> {
        let dir = &i.dir;
        self.host.queue.enqueue(dir, &peer(i.device))?;
        #[cfg(test)]
        crate::tests::interrupt("training");
        let mut awake = None;
        let mut last = Progress::default();
        loop {
            if stop() {
                return Err(Reason::Stopped);
            }
            let c = self.host.queue.capacity();
            let p = if c.battery || c.capturing || c.playing && !c.allowed_playing {
                self.host.queue.pause(dir)?;
                Progress { paused: true, ..last }
            } else {
                self.host.queue.progress(dir)?
            };
            if p.paused || p.queued || p.finished {
                awake = None;
            } else if awake.is_none() {
                awake = Some(self.host.queue.keep_awake())
            }
            last = p;
            i.update.locked().progress = Some(p);
            self.row(dir, true, |j| {
                j.progress = p.permille;
                j.first = p.first;
                j.state = state(p)
            });
            if p.finished {
                return Ok(());
            }
            if p.first && !p.paused && i.first.locked().is_none() {
                let paused = || stop() || self.host.queue.transfer_held() || self.host.queue.capacity().battery;
                if !paused() && matches!(self.call(i.device, Ask::ReadyFor(i.key)), Ok(Answer::Ready(true))) {
                    let root = dir.join("early");
                    let gate = Gate::new(self, None, stop, Role::Helper(i.key));
                    if let Ok(source) = pin_first(dir, &root, i.key, &paused, &gate) {
                        let hash = source.hash;
                        *i.first.locked() = Some(source);
                        i.update.locked().first = Some(hash);
                    }
                }
            }
            thread::sleep(POLL);
        }
    }
}
/// Windows: a file still open in the folder refuses its move, for as long as a scan takes.
#[cfg(all(test, windows))]
#[test]
fn a_folder_held_for_a_moment_is_moved_and_removed() {
    use std::os::windows::fs::OpenOptionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let (from, to) = (tmp.path().join("ready"), tmp.path().join("reconstruction"));
    fs::create_dir(&from).unwrap();
    fs::write(from.join("report.json"), b"{}").unwrap();
    let held = |dir: &Path| fs::OpenOptions::new().read(true).share_mode(0).open(dir.join("report.json")).unwrap();
    let let_go_soon = |file: fs::File| {
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(100));
            drop(file)
        });
    };
    let file = held(&from);
    assert!(fsx::rename_new(&from, &to).is_err(), "it is held");
    // Let go of at the first refusal, so that no slow thread uses up the time there is.
    let (mut file, mut tries) = (Some(file), 0);
    let moved = settled(5, || {
        tries += 1;
        fsx::rename_new(&from, &to).inspect_err(|_| drop(file.take()))
    });
    assert!(tries > 1, "it was held at the first try");
    moved.unwrap_or_else(|e| panic!("let go of at the first of {tries} tries, held by another program since: {e}"));
    fs::create_dir(&from).unwrap();
    let mut tries = 0;
    let there = settled(5, || {
        tries += 1;
        fsx::rename_new(&from, &to)
    });
    assert!(there.is_err() && tries == 1, "a name that is there is not waited for");
    let_go_soon(held(&to));
    removed(&to);
    assert!(!to.exists());
}
// Bind both descriptions to the worker's request *before* hashing their
// bytes. A well-formed file from a different run cannot acquire this job's
// identity just by being served in response to a poll with the right key.
fn stamp(path: &Path, key: Key) -> Result<()> {
    let mut v: serde_json::Value = serde_json::from_slice(&fs::read(path)?).map_err(|_| Reason::Invalid)?;
    let tag = uuid::Uuid::from_bytes(key.nonce).simple().to_string();
    let input = hex(&key.input);
    check(v.is_object())?;
    if v.get("remote_job").is_some() || v.get("input_hash").is_some() {
        return check(v["remote_job"] == tag && v["input_hash"] == input);
    }
    v["remote_job"] = serde_json::json!(tag);
    v["input_hash"] = serde_json::json!(input);
    fsx::write_atomic(path, &serde_json::to_vec(&v).map_err(|_| Reason::Invalid)?)?;
    Ok(())
}
fn pin_first(dir: &Path, root: &Path, key: Key, stop: &dyn Fn() -> bool, gate: &Gate) -> Result<Source> {
    if root.try_exists()? {
        fs::remove_dir_all(root)?
    }
    fs::create_dir(root)?;
    for name in [rec::FIRST_FILE, rec::PLY_FILE, rec::SKY_FILE] {
        let src = rec::first_dir(dir).join(name);
        if src.is_file() {
            let dst = root.join(name);
            if fs::hard_link(&src, &dst).is_err() && !fsx::copy_new_staged(&src, &dst, stop)? {
                return Err(Reason::Stopped);
            }
        }
    }
    stamp(&root.join(rec::FIRST_FILE), key)?;
    Source::new(root.into(), List::output(root, Part::First, stop, Some(gate))?)
}
