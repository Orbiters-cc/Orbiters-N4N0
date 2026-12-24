use super::*;
use orbiters_pictures::{db::Db, hex};
use std::io::Read;

const POLL: Duration = Duration::from_millis(300);
const HEARTBEAT: Duration = Duration::from_secs(600);
const RETRY: Duration = Duration::from_secs(2);
#[derive(Serialize, Deserialize, Clone)]
pub struct Request {
    dir: PathBuf,
    identity: owned::FileId,
    nonce: [u8; 16],
    target: Target,
    wait: bool,
    input: Option<Id>,
    version: String,
}
impl Request {
    fn tag(&self) -> String {
        uuid::Uuid::from_bytes(self.nonce).simple().to_string()
    }
    fn record(&self, host: &Host) -> PathBuf {
        host.data.join(format!("{}.request", self.tag()))
    }
    fn save(&self, host: &Host) -> Result<()> {
        let data = serde_json::to_vec(self).map_err(|_| Reason::Disk)?;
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
        let _ = fs::remove_dir_all(self.stage());
        if owned::is_same(&self.dir, self.identity) && self.first_is_ours() {
            let _ = fs::remove_dir_all(rec::first_dir(&self.dir));
        }
    }
}
#[derive(Default)]
pub struct Outgoing {
    pub stop: AtomicBool,
    pub published: Mutex<Option<(DeviceId, Key, Source)>>,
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
    fn error(&self, e: Reason) {
        self.show(|v| v.error = Some(e))
    }
    pub fn sweep(&self) {
        self.ended.locked().retain(|_, (_, t)| t.elapsed() < Duration::from_secs(86400));
        let root = &self.host.data;
        let Ok(entries) = fs::read_dir(root) else { return };
        let Some(free) = (self.host.free)(root) else { return };
        let limit = (20u64 << 30).min(free / 10);
        let mut dirs = Vec::new();
        let mut total = 0u64;
        for entry in entries.flatten() {
            if self.host.queue.transfer_held() {
                return;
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
        for (t, path, size) in dirs {
            if self.host.queue.transfer_held() {
                return;
            }
            if total <= limit && t.elapsed().unwrap_or_default() < Duration::from_secs(86400) {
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
                total = total.saturating_sub(size)
            }
        }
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
                    self.error(Reason::Disk)
                }
            }
        }
    }
    pub fn command(self: &Arc<Self>, cmd: Command) {
        if !(self.host.current)() {
            return;
        }
        match cmd {
            Command::Dismiss(dir) => {
                self.show(|v| v.jobs.retain(|j| j.dir != dir || !matches!(j.state, State::Stopped | State::Finished | State::Local(_) | State::Failed(_))))
            }
            Command::Stop(dir) => {
                if let Some(o) = self.outgoing.locked().get(&dir) {
                    o.stop.store(true, Ordering::Release)
                }
            }
            Command::Estimate(dir) => {
                if !self.host.queue.available(&dir) {
                    self.error(Reason::Changed);
                    return;
                }
                let s = self.clone();
                let _ = thread::Builder::new().name("estimate-3d".into()).spawn(move || {
                    orbiters_projects::discovery::low_priority();
                    let gate = Gate { service: &s, peer: None, stop: &|| !s.active(), helper: false, checked: Default::default() };
                    let list = if s.host.queue.transfer_held() { List::sizes(&dir) } else { List::input(&dir, &|| gate.stopped()) };
                    match list {
                        Ok(list) => {
                            let offer = s.estimate(&dir, &list);
                            s.show(|v| {
                                v.offer = Some(offer);
                                v.error = None
                            })
                        }
                        Err(e) => s.error(e),
                    }
                });
            }
            Command::Make { dir, target, wait } => {
                let Ok(identity) = owned::id_of(&dir) else {
                    self.error(Reason::Changed);
                    return;
                };
                let r = Request { dir, identity, nonce: *uuid::Uuid::new_v4().as_bytes(), target, wait, input: None, version: self.host.version.clone() };
                if !r.unchanged(&self.host) {
                    self.error(Reason::Changed);
                    return;
                }
                self.send(r, false)
            }
        }
    }
    fn send(self: &Arc<Self>, mut r: Request, recovered: bool) {
        let o = Arc::new(Outgoing::default());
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
        let gate = Gate { service: self, peer: None, stop: &stop, helper: false, checked: Default::default() };
        if self.host.queue.transfer_held() {
            if r.target == Target::Automatic {
                let offer = self.estimate(&r.dir, &List::sizes(&r.dir)?);
                r.target = offer.fastest.clone().map_or(Target::Here, Target::Device);
                self.show(|v| v.offer = Some(offer));
                if r.target == Target::Here {
                    return Err(Reason::Stopped);
                }
                r.save(&self.host)?;
            }
            self.row(&r.dir, false, |j| j.state = State::Paused);
        }
        let source = Source::new(r.dir.clone(), List::input(&r.dir, &|| gate.stopped())?)?;
        if r.input.is_some_and(|old| old != source.hash) {
            return Err(Reason::Changed);
        }
        r.input = Some(source.hash);
        if r.target == Target::Automatic {
            let offer = self.estimate(&r.dir, &source.list);
            r.target = offer.fastest.clone().map_or(Target::Here, Target::Device);
            self.show(|v| v.offer = Some(offer));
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
        let mut failure = None;
        let mut starting = recovered;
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
                self.follow(r, d, key, &stop, &mut || {
                    failure = None;
                    starting = false;
                })
            });
            let Err(e) = result else { return Ok(()) };
            if stop() || !matches!(e, Reason::Offline | Reason::Busy | Reason::Playing | Reason::Battery | Reason::Update) {
                return Err(e);
            }
            if !r.wait && (e != Reason::Offline || failure.get_or_insert_with(Instant::now).elapsed() >= if starting { Duration::from_secs(30) } else { RETRY })
            {
                return Err(e);
            }
            self.row(&r.dir, false, |j| j.state = State::Waiting(e));
            let since = Instant::now();
            while since.elapsed() < RETRY && !stop() {
                thread::sleep(Duration::from_millis(50))
            }
        }
    }
    fn follow(&self, r: &Request, d: DeviceId, key: Key, stop: &dyn Fn() -> bool, good: &mut dyn FnMut()) -> Result<()> {
        check(matches!(self.call(d, Ask::Start(key, r.version.clone()))?, Answer::Ack))?;
        let mut first = r.first_is_ours();
        loop {
            if stop() {
                return Err(Reason::Stopped);
            }
            if !r.unchanged(&self.host) {
                return Err(Reason::Changed);
            }
            let Answer::Poll(k, u) = self.call(d, Ask::Poll(key))? else { return Err(Reason::Invalid) };
            check(k == key)?;
            good();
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
                return self.receive(r, d, key, Part::Result, hash, stop);
            }
            if let Some(hash) = u.first.filter(|_| !first) {
                self.receive(r, d, key, Part::First, hash, stop)?;
                #[cfg(test)]
                crate::tests::interrupt("first");
                first = true;
                self.row(&r.dir, false, |j| j.first = true);
            }
            thread::sleep(POLL);
        }
    }
    fn receive(&self, r: &Request, d: DeviceId, key: Key, part: Part, hash: Id, stop: &dyn Fn() -> bool) -> Result<()> {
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
            let result = self.install(r, d, key, part, hash, stop);
            finished.store(true, Ordering::Release);
            heartbeat.thread().unpark();
            result
        })
    }
    fn install(&self, r: &Request, d: DeviceId, key: Key, part: Part, hash: Id, stop: &dyn Fn() -> bool) -> Result<()> {
        let first = part == Part::First;
        let pull = Pull { service: self, device: d, key, part, stop };
        let list = pull.list(hash)?;
        let name = if first { rec::FIRST_DIR } else { rec::DIR };
        let stage = r.stage();
        check(!fsx::is_link(&stage))?;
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
            if last.elapsed() >= POLL {
                self.row(&r.dir, false, |j| j.received = base + n);
                last = Instant::now()
            }
        })?;
        self.row(&r.dir, false, |j| j.received = base + received);
        let gate = Gate { service: self, peer: Some(d), stop, helper: false, checked: Default::default() };
        if gate.stopped() {
            return Err(Reason::Offline);
        }
        validate_result(&root, first, &r.dir)?;
        if !r.unchanged(&self.host)
            || List::input(&r.dir, &|| gate.stopped()).map_err(|e| if e == Reason::Stopped { Reason::Offline } else { e })?.digest()? != key.input
        {
            return Err(Reason::Changed);
        }
        // A crash cannot make the next resume treat a decorated report as a
        // partial file of the original stream. Decorate a separate install tree.
        let install = stage.join("ready");
        if install.try_exists()? {
            fs::remove_dir_all(&install)?
        }
        fsx::rename_new(&root, &install)?;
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
            fsx::rename_new(&install, &r.dir.join(name)).map_err(|e| {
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
fn validate_result(root: &Path, first: bool, dir: &Path) -> Result<()> {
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
        let bytes = fs::read(held.join(format!("{k:06}.qoi"))).map_err(|_| Reason::Invalid)?;
        check(orbiters_core::contracts::qoi::decode_rgba_sized(&bytes, report.width, report.height).is_ok())?;
    }
    let preview = fs::read(root.join(rec::PREVIEW_FILE))?;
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
                && matches!(e, Reason::Worker | Reason::Stopped | Reason::Invalid | Reason::Disk | Reason::NoSpace | Reason::SpaceUnknown | Reason::Off)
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
            let _ = fs::remove_dir_all(dir);
        } else if let Ok(f) = fs::File::open(dir) {
            let _ = f.set_modified(std::time::SystemTime::now());
        }
        if !matches!(result, Err(Reason::Worker | Reason::Disk | Reason::Invalid | Reason::NoSpace | Reason::SpaceUnknown)) {
            self.show(|v| v.jobs.retain(|j| j.dir != *dir));
        }
    }
    fn train(&self, i: &Incoming, stop: &dyn Fn() -> bool) -> Result<()> {
        let dir = &i.dir;
        let pull = Pull { service: self, device: i.device, key: i.key, part: Part::Input, stop };
        let list = pull.list(i.key.input)?;
        self.row(dir, true, |j| j.total = list.bytes());
        let mut sent = 0;
        let mut last = Instant::now();
        pull.fetch(dir, &list, |n| {
            sent = n;
            if last.elapsed() >= POLL {
                last = Instant::now();
                i.update.locked().sent = n;
                self.row(dir, true, |j| j.sent = n);
            }
        })?;
        i.update.locked().sent = sent;
        self.row(dir, true, |j| {
            j.sent = sent;
            j.state = State::Queued
        });
        if stop() {
            return Err(Reason::Stopped);
        }
        let gate = Gate { service: self, peer: Some(i.device), stop, helper: true, checked: Default::default() };
        if gate.stopped() {
            return Err(Reason::Offline);
        }
        if !rec::dir(dir).join(rec::REPORT_FILE).exists() {
            list.prepare(dir)?;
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
        let output = List::output(&root, Part::Result, &|| gate.stopped())?;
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
                if !paused() && matches!(self.call(i.device, Ask::Ready), Ok(Answer::Ready(true))) {
                    let root = dir.join("early");
                    if let Ok(source) = pin_first(dir, &root, i.key, &paused) {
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
fn pin_first(dir: &Path, root: &Path, key: Key, stop: &dyn Fn() -> bool) -> Result<Source> {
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
    Source::new(root.into(), List::output(root, Part::First, stop)?)
}
