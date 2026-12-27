use super::*;
use std::sync::{
    mpsc::{sync_channel, SyncSender},
    OnceLock,
};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Key {
    pub nonce: [u8; 16],
    pub input: Id,
}
#[derive(Serialize, Deserialize)]
pub enum Ask {
    Status,
    Probe,
    Has(Id),
    Start(Key, String),
    Poll(Key),
    Stop(Key),
    Page(Key, Part, u32),
    Bytes(Key, Part, Id, Range),
    Ready,
    // Check permission for this sender and this job only.
    ReadyFor(Key),
}
#[derive(Serialize, Deserialize)]
pub enum Answer {
    Status(Capacity, String),
    Has(bool),
    Ack,
    Poll(Key, Update),
    Page(Page),
    Ready(bool),
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Update {
    pub progress: Option<Progress>,
    pub sent: u64,
    pub first: Option<Id>,
    pub result: Option<Id>,
    pub error: Option<Reason>,
}
pub struct Incoming {
    pub device: DeviceId,
    pub key: Key,
    pub dir: PathBuf,
    pub stop: AtomicBool,
    pub last: Mutex<Instant>,
    pub update: Mutex<Update>,
    pub first: Mutex<Option<Source>>,
    pub result: Mutex<Option<Source>>,
}
impl Incoming {
    fn touch(&self) {
        *self.last.locked() = Instant::now()
    }
}
/// How long an answer may take, how long a lost computer is tried again before the job comes home, and how often the computers are
/// looked at while someone chooses or a job runs. Only tests set others.
pub struct Times {
    pub answer: Duration,
    pub retry: Duration,
    pub look: Duration,
}
impl Default for Times {
    fn default() -> Self {
        Self { answer: Duration::from_secs(5), retry: Duration::from_secs(2), look: Duration::from_secs(3) }
    }
}
#[derive(Clone, Default)]
pub struct Exchange(Arc<Mutex<Option<Arc<Service>>>>);
pub struct Service {
    pub host: Host,
    bg: Weak<Background>,
    pub stopped: AtomicBool,
    pub peers: Mutex<Vec<DeviceId>>,
    until: Mutex<Instant>,
    pub view: Mutex<Snapshot>,
    pub incoming: Mutex<Option<Arc<Incoming>>>,
    pub outgoing: Mutex<BTreeMap<PathBuf, Arc<Outgoing>>>,
    pub speeds: Mutex<BTreeMap<String, u64>>,
    /// The bytes asked for at once from each computer, as fast as its line brought the last ones.
    pub pieces: Mutex<BTreeMap<String, usize>>,
    /// The last captures listed for a comparison, each with what its files looked like.
    pub lists: Mutex<Vec<(PathBuf, Id, Arc<List>)>>,
    /// The captures being compared or waiting for it, and the turn of the one that is read.
    pub comparing: Mutex<std::collections::BTreeSet<PathBuf>>,
    pub turn: Mutex<()>,
    pub(super) measured: Mutex<BTreeMap<String, Instant>>,
    upload: Mutex<Instant>,
    reader: OnceLock<SyncSender<(Source, Range, SyncSender<Result<Vec<u8>>>)>>,
    pub ended: Mutex<BTreeMap<([u8; 32], [u8; 16], Id), (Reason, Instant)>>,
    pub commands: Mutex<Vec<Command>>,
    pub times: Mutex<Times>,
    #[cfg(test)]
    pub traffic: Mutex<(u64, u64, Duration)>,
    /// The upload schedule's clock, where a test keeps it: it moves only as the schedule waits.
    #[cfg(test)]
    pub clock: Mutex<Option<Instant>>,
    /// The bytes a second that leave this computer, where a test has a slow line. None at all with 0.
    #[cfg(test)]
    pub wire: Mutex<Option<u64>>,
    /// Captures read whole for a comparison.
    #[cfg(test)]
    pub compared: std::sync::atomic::AtomicU64,
    /// The next "may I go on?" of the other computer finds no answer.
    #[cfg(test)]
    pub cut: AtomicBool,
    /// How long, in ms, a status takes to be answered here.
    #[cfg(test)]
    pub slow: std::sync::atomic::AtomicU64,
    /// The other computers are being asked how they are.
    looking: AtomicBool,
    thread: Mutex<Option<thread::Thread>>,
}
impl Exchange {
    pub fn handlers(&self, h: Handlers) -> Handlers {
        let ex = self.clone();
        let guard = self.clone();
        h.on_request(RECONSTRUCT, move |from, bytes| {
            let s = ex.0.locked().clone();
            async move {
                tokio::task::spawn_blocking(move || {
                    let s = s.ok_or(Reason::Offline)?;
                    if !s.valid(from) {
                        return Err(Reason::Offline);
                    }
                    let answer = s.serve(from, postcard::from_bytes(&bytes)?);
                    if !s.valid(from) {
                        return Err(Reason::Offline);
                    }
                    answer
                })
                .await
                .map_err(|_| "unavailable".to_owned())?
                .map(Into::into)
                .map_err(|_| "unavailable".to_owned())
            }
        })
        .guard(RECONSTRUCT, move || guard.0.locked().clone().is_some_and(|s| s.active()))
    }
    pub fn turn(&self, bg: &Arc<Background>, peers: Vec<DeviceId>, until: Option<Instant>, host: impl FnOnce() -> Host) {
        let mut slot = self.0.locked();
        if let Some(s) = slot.as_ref() {
            *s.peers.locked() = peers;
            if let Some(t) = until {
                *s.until.locked() = t
            }
            return;
        }
        let s = Arc::new(Service {
            host: host(),
            bg: Arc::downgrade(bg),
            stopped: Default::default(),
            peers: Mutex::new(peers),
            until: Mutex::new(until.unwrap_or_else(Instant::now)),
            view: Default::default(),
            incoming: Default::default(),
            outgoing: Default::default(),
            speeds: Default::default(),
            pieces: Default::default(),
            lists: Default::default(),
            comparing: Default::default(),
            turn: Default::default(),
            measured: Default::default(),
            upload: Mutex::new(Instant::now()),
            reader: Default::default(),
            ended: Default::default(),
            commands: Default::default(),
            times: Default::default(),
            #[cfg(test)]
            traffic: Default::default(),
            #[cfg(test)]
            clock: Default::default(),
            #[cfg(test)]
            wire: Default::default(),
            #[cfg(test)]
            compared: Default::default(),
            #[cfg(test)]
            cut: Default::default(),
            #[cfg(test)]
            slow: Default::default(),
            looking: Default::default(),
            thread: Default::default(),
        });
        *slot = Some(s.clone());
        if thread::Builder::new().name("device-3d".into()).spawn(move || s.run()).is_err() {
            *slot = None
        }
    }
    /// Whether `data` keeps what a restart cut off: a request, which goes on or home even when the other computer is not there any more, or
    /// what is left of a capture sent here, which only a running link removes.
    pub fn unfinished(data: &Path) -> bool {
        fs::read_dir(data).into_iter().flatten().flatten().any(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            name.ends_with(".request") || name.starts_with("in-") || name.starts_with(".discard-")
        })
    }
    pub fn snapshot(&self) -> Option<Snapshot> {
        self.0.locked().as_ref().map(|s| s.view.locked().clone())
    }
    /// Whether a link of an account serves and sends now.
    pub fn running(&self) -> bool {
        self.0.locked().is_some()
    }
    pub fn command(&self, cmd: Command) {
        let Some(s) = self.0.locked().clone() else { return };
        if let Command::Stop(dir) = &cmd {
            if let Some(o) = s.outgoing.locked().get(dir) {
                o.stop.store(true, Ordering::Release)
            }
            if let Some(i) = s.incoming.locked().as_ref().filter(|i| i.dir == *dir) {
                s.end(i.device, i.key, Reason::Stopped);
                i.stop.store(true, Ordering::Release)
            }
        }
        s.commands.locked().push(cmd);
        if let Some(t) = s.thread.locked().as_ref() {
            t.unpark()
        };
    }
    pub fn stop(&self) {
        if let Some(s) = self.0.locked().take() {
            s.stopped.store(true, Ordering::Release);
            if let Some(t) = s.thread.locked().as_ref() {
                t.unpark()
            }
        }
    }
}
const PROBE: usize = 512 << 10;
impl Service {
    pub fn wake_status(&self) {
        if let Some(t) = self.thread.locked().as_ref() {
            t.unpark()
        }
    }
    pub fn active(&self) -> bool {
        !self.stopped.load(Ordering::Acquire) && Instant::now() < *self.until.locked() && (self.host.current)()
    }
    pub fn authorized(&self, d: DeviceId) -> bool {
        !self.stopped.load(Ordering::Acquire) && (self.host.current)() && self.peers.locked().contains(&d)
    }
    fn receipt(&self, d: DeviceId, k: Key) -> PathBuf {
        let mut h = blake3::Hasher::new_keyed(&self.host.key);
        h.update(d.as_bytes()).update(&k.nonce).update(&k.input);
        self.host.data.join(format!("{}.ended", h.finalize().to_hex()))
    }
    pub fn end(&self, d: DeviceId, k: Key, why: Reason) {
        let old = self.ended.locked().insert((*d.as_bytes(), k.nonce, k.input), (why, Instant::now()));
        if old.is_none() {
            if let Ok(bytes) = postcard::to_stdvec(&why) {
                let _ = fsx::write_atomic(&self.receipt(d, k), &bytes);
            }
        }
    }
    pub fn terminal(&self, d: DeviceId, k: Key) -> Result<()> {
        if let Some((why, _)) = self.ended.locked().get(&(*d.as_bytes(), k.nonce, k.input)) {
            return Err(*why);
        }
        // A stopped helper can restart before the requester reconnects.
        // Look up a receipt once on Start, never per successful progress poll.
        Ok(())
    }
    fn previous(&self, d: DeviceId, k: Key) -> Result<()> {
        self.terminal(d, k)?;
        if let Ok(bytes) = fs::read(self.receipt(d, k)) {
            let why = postcard::from_bytes(&bytes)?;
            self.ended.locked().insert((*d.as_bytes(), k.nonce, k.input), (why, Instant::now()));
            return Err(why);
        }
        Ok(())
    }
    pub fn valid(&self, d: DeviceId) -> bool {
        self.active()
            && self.peers.locked().contains(&d)
            && self.bg.upgrade().is_some_and(|b| matches!(b.status().borrow().peers.get(&d), Some(PeerPath::Direct { .. })))
    }
    pub fn device(&self, name: &str) -> Result<DeviceId> {
        self.peers.locked().iter().find(|d| peer(**d) == name).copied().ok_or(Reason::Offline)
    }
    fn serve(self: &Arc<Self>, d: DeviceId, ask: Ask) -> Result<Vec<u8>> {
        let handle = |ask: Ask| -> Result<Answer> {
            match ask {
                #[cfg(test)]
                Ask::ReadyFor(_) | Ask::Ready if self.cut.swap(false, Ordering::AcqRel) => Err(Reason::Offline),
                Ask::ReadyFor(key) => {
                    let (_, pressed) = self.input(d, key)?;
                    Ok(Answer::Ready(!self.sender_held(pressed)))
                }
                Ask::Ready => Ok(Answer::Ready(!self.host.queue.transfer_held())),
                Ask::Status => {
                    #[cfg(test)]
                    {
                        let asked = Instant::now();
                        while asked.elapsed() < Duration::from_millis(self.slow.load(Ordering::Acquire)) {
                            thread::sleep(Duration::from_millis(5));
                        }
                    }
                    Ok(Answer::Status(self.capacity(), self.host.version.clone()))
                }
                Ask::Has(id) => {
                    if self.host.queue.transfer_held() {
                        return Err(Reason::Busy);
                    }
                    if let Some(reason) = self.capacity().refusal() {
                        return Err(reason);
                    }
                    let never = || false;
                    let gate = Gate::new(self, None, &never, Role::Helper(Key { nonce: [0; 16], input: id }));
                    Ok(Answer::Has(
                        (self.host.copy)(&id, &|| {
                            gate.pay();
                            !self.valid(d) || self.host.queue.transfer_held()
                        })
                        .is_some(),
                    ))
                }
                Ask::Start(key, v) => {
                    self.previous(d, key)?;
                    if v != self.host.version {
                        return Err(Reason::Update);
                    }
                    self.accept(d, key)?;
                    Ok(Answer::Ack)
                }
                Ask::Poll(key) => {
                    self.terminal(d, key)?;
                    let i = match self.receiving(d, key) {
                        Ok(i) => i,
                        Err(e) => {
                            self.previous(d, key)?;
                            return Err(e);
                        }
                    };
                    let update = i.update.locked().clone();
                    Ok(Answer::Poll(key, update))
                }
                Ask::Stop(key) => {
                    if let Ok(i) = self.receiving(d, key) {
                        // This is the asker's acknowledgement/withdrawal,
                        // distinct from Stop on the helping computer.
                        i.stop.store(true, Ordering::Release);
                    }
                    let _ = fs::remove_file(self.receipt(d, key));
                    Ok(Answer::Ack)
                }
                Ask::Page(key, part, n) => Ok(Answer::Page(self.source(d, key, part)?.page(key, n)?)),
                _ => Err(Reason::Invalid),
            }
        };
        match ask {
            Ask::Probe => {
                if self.throttle(PROBE, None) {
                    Ok(vec![0; PROBE])
                } else {
                    Ok(vec![])
                }
            }
            Ask::Bytes(key, part, hash, mut r) => {
                let (source, sender) = if part == Part::Input {
                    let (input, pressed) = self.input(d, key)?;
                    (input, Some(pressed))
                } else {
                    (self.source(d, key, part)?, None)
                };
                let file = source.list.files.get(r.file as usize).ok_or(Reason::Invalid)?;
                check(file.hash == hash && r.offset < file.size && r.len > 0 && r.len as usize <= CHUNK && r.len as u64 <= file.size - r.offset)?;
                // Whichever computer plays: the one that sends its capture, or the one that helps and sends the view back.
                let gentle = self.host.queue.activity().0;
                if gentle {
                    r.len = r.len.min(SMALL as u32);
                }
                // Empty is a hold. Re-evaluate the size and rate when play starts.
                if !self.throttle(r.len as usize, sender) || (self.host.queue.activity().0 && !gentle) {
                    return Ok(vec![]);
                }
                #[cfg(test)]
                if let Some(rate) = *self.wire.locked() {
                    let answer = self.times.locked().answer;
                    thread::sleep(if rate == 0 { answer * 2 } else { Duration::from_secs_f64(r.len as f64 / rate as f64) });
                }
                let data = if gentle { self.read_playing(source, r) } else { source.read(r) };
                // The line is fine, this computer's own file is not: the job ends with that reason instead of trying again. A
                // helper's receipt tells it at the next Start or Poll.
                if let Err(e) = data {
                    if part == Part::Input {
                        self.unreadable(d, key, e)
                    } else {
                        // A result that is gone here says nothing of the capture there.
                        self.end(d, key, if e == Reason::Changed { Reason::DiskHere } else { e })
                    }
                }
                data
            }
            _ => Ok(postcard::to_stdvec(&handle(ask))?),
        }
    }
    // Never lower the priority of a shared Tokio blocking thread. Start a
    // single utility reader on demand, released with this account service.
    fn read_playing(&self, source: Source, r: Range) -> Result<Vec<u8>> {
        let tx = self.reader.get_or_init(|| {
            let (tx, rx) = sync_channel::<(Source, Range, SyncSender<Result<Vec<u8>>>)>(1);
            let _ = thread::Builder::new().name("read-3d".into()).spawn(move || {
                orbiters_projects::discovery::low_priority();
                for (src, range, reply) in rx {
                    let _ = reply.send(src.read(range));
                }
            });
            tx
        });
        let (reply, rx) = sync_channel(1);
        tx.send((source, r, reply)).map_err(|_| Reason::DiskHere)?;
        rx.recv().map_err(|_| Reason::DiskHere)?
    }
    fn unreadable(&self, d: DeviceId, key: Key, why: Reason) {
        for o in self.outgoing.locked().values() {
            if o.published.locked().as_ref().is_some_and(|(who, k, _)| *who == d && *k == key) {
                o.failed.locked().get_or_insert(why);
            }
        }
    }
    pub fn sender_held(&self, pressed: bool) -> bool {
        let (playing, capturing) = self.host.queue.activity();
        capturing || playing && !pressed
    }
    fn throttle(&self, bytes: usize, sender: Option<bool>) -> bool {
        let held = || match sender {
            Some(pressed) => self.sender_held(pressed),
            None => self.host.queue.transfer_held(),
        };
        if held() {
            return false;
        }
        let playing = self.host.queue.activity().0;
        self.reserve(bytes, playing);
        !held() && (playing || !self.host.queue.activity().0)
    }
    // One schedule per computer, across all concurrent jobs and directions.
    fn reserve(&self, bytes: usize, playing: bool) {
        let usual = orbiters_link::Limits::default().upload_bytes_per_sec.unwrap_or(40 << 20);
        let rate = if playing { PLAY_RATE.min(usual as u64) } else { usual as u64 };
        let mut next = self.upload.locked();
        *next = (*next).max(self.now()) + Duration::from_secs_f64(bytes as f64 / rate as f64);
        let at = *next;
        drop(next);
        self.wait_until(at);
    }
    fn now(&self) -> Instant {
        #[cfg(test)]
        if let Some(now) = *self.clock.locked() {
            return now;
        }
        Instant::now()
    }
    fn wait_until(&self, at: Instant) {
        #[cfg(test)]
        if let Some(now) = self.clock.locked().as_mut() {
            *now = at.max(*now);
            return;
        }
        thread::sleep(at.saturating_duration_since(Instant::now()));
    }
    fn receiving(&self, d: DeviceId, key: Key) -> Result<Arc<Incoming>> {
        let i = self.incoming.locked().clone().filter(|i| i.key == key && i.device == d).ok_or(Reason::Offline)?;
        i.touch();
        Ok(i)
    }
    fn input(&self, d: DeviceId, key: Key) -> Result<(Source, bool)> {
        self.outgoing
            .locked()
            .values()
            .find_map(|o| {
                if o.stop.load(Ordering::Acquire) {
                    return None;
                }
                o.published.locked().as_ref().filter(|(who, k, _)| *who == d && *k == key).map(|(_, _, s)| (s.clone(), o.pressed))
            })
            .ok_or(Reason::Invalid)
    }
    fn source(&self, d: DeviceId, key: Key, part: Part) -> Result<Source> {
        if part == Part::Input {
            return self.input(d, key).map(|(s, _)| s);
        }
        let i = self.receiving(d, key)?;
        if i.stop.load(Ordering::Acquire) || self.host.queue.capacity().off {
            return Err(Reason::Off);
        }
        let source = if part == Part::First { &i.first } else { &i.result };
        let result = source.locked().clone();
        result.ok_or(Reason::Invalid)
    }
    pub fn bytes(&self, d: DeviceId, ask: Ask) -> Result<Vec<u8>> {
        self.ask(d, &ask)?.ok_or(Reason::Offline)
    }
    /// The answer, or none when it took too long on a line that is still there.
    fn ask(&self, d: DeviceId, ask: &Ask) -> Result<Option<Vec<u8>>> {
        let bytes = postcard::to_stdvec(ask)?;
        for _ in 0..6 {
            if !self.valid(d) {
                return Err(Reason::Offline);
            }
            let bg = self.bg.upgrade().ok_or(Reason::Offline)?;
            #[cfg(test)]
            let began = Instant::now();
            // The other computer has its own upload limit. While this one
            // plays, pay for what comes in too, before asking for any of it.
            if let Ask::Bytes(key, part, _, range) = ask {
                let held: Box<dyn Fn() -> bool> = if *part == Part::Input {
                    Box::new(|| self.host.queue.transfer_held())
                } else {
                    let (_, pressed) = self.input(d, *key)?;
                    Box::new(move || self.sender_held(pressed))
                };
                let playing = self.host.queue.activity().0;
                if held() || playing && range.len as usize > SMALL {
                    return Ok(Some(vec![]));
                }
                if playing {
                    self.reserve(range.len as usize, true);
                    if held() {
                        return Ok(Some(vec![]));
                    }
                }
            }
            let limit = self.times.locked().answer;
            let on_wire = Instant::now();
            let reply = bg.try_block_on(|link| async { tokio::time::timeout(limit, link.call(d, RECONSTRUCT, &bytes)).await }).map_err(|_| Reason::Offline)?;
            let Ok(reply) = reply else { return if self.valid(d) { Ok(None) } else { Err(Reason::Offline) } };
            let reply = reply.map_err(|_| Reason::Offline)?;
            if !self.valid(d) {
                return Err(Reason::Offline);
            }
            match reply {
                Reply::Ok(data) => {
                    #[cfg(test)]
                    {
                        let mut t = self.traffic.locked();
                        t.0 += (bytes.len() + data.len()) as u64;
                        if matches!(ask, Ask::Bytes(..)) {
                            t.1 += data.len() as u64;
                            t.2 += began.elapsed();
                        }
                    }
                    // A small piece says something of a slow line only.
                    let took = on_wire.elapsed();
                    if matches!(ask, Ask::Bytes(..)) && (data.len() >= 64 << 10 || data.len() >= PIECE_MIN && took >= Duration::from_millis(500)) {
                        self.measure(peer(d), data.len(), took);
                    }
                    return Ok(Some(data.to_vec()));
                }
                Reply::Ignored | Reply::Version(_) => return Err(Reason::Update),
                Reply::Busy => thread::sleep(Duration::from_millis(30)),
                _ => return Err(Reason::Offline),
            }
        }
        Err(Reason::Busy)
    }
    /// A range of a file, empty while either computer holds it back. The piece grows and shrinks with the line: about a second
    /// of it, so that a slow one works slowly instead of running into the time an answer has. Only when the smallest does not
    /// come in that time is the line lost.
    pub fn piece(&self, d: DeviceId, ask: &mut dyn FnMut(u32) -> Ask, limit: u64) -> Result<Vec<u8>> {
        let name = peer(d);
        loop {
            let piece = self.pieces.locked().get(&name).copied().unwrap_or(SMALL);
            let len = limit.min(piece as u64) as u32;
            let began = Instant::now();
            let next = match self.ask(d, &ask(len))? {
                Some(data) => {
                    if !data.is_empty() {
                        // The last bytes of a file say little of the line. They never make the piece smaller.
                        let second = (data.len() as f64 / began.elapsed().as_secs_f64().max(0.001)) as usize;
                        let next = second.clamp(PIECE_MIN, CHUNK);
                        if next > piece || data.len() >= piece.min(SMALL) {
                            self.pieces.locked().insert(name, next);
                        }
                    }
                    return Ok(data);
                }
                None if piece > PIECE_MIN => (piece / 4).max(PIECE_MIN),
                None => return Err(Reason::Offline),
            };
            self.pieces.locked().insert(name.clone(), next);
        }
    }
    pub fn call(&self, d: DeviceId, ask: Ask) -> Result<Answer> {
        match postcard::from_bytes::<Result<Answer>>(&self.bytes(d, ask)?)? {
            Ok(Answer::Poll(k, mut u)) => {
                u.error = u.error.map(Reason::told);
                Ok(Answer::Poll(k, u))
            }
            answer => answer.map_err(Reason::told),
        }
    }
    fn capacity(&self) -> Capacity {
        let mut c = self.host.queue.capacity();
        if self.incoming.locked().is_some() {
            c.queue = c.queue.max(1)
        }
        c
    }
    fn measure(&self, device: String, n: usize, elapsed: Duration) -> u64 {
        let speed = (n as f64 / elapsed.as_secs_f64()).clamp(1., 1e10) as u64;
        self.measured.locked().insert(device.clone(), Instant::now());
        self.speeds.locked().insert(device, speed);
        speed
    }
    fn computer(&self, d: DeviceId) -> Computer {
        let device = peer(d);
        if self.measured.locked().get(&device).is_some_and(|t| t.elapsed() >= Duration::from_secs(600)) {
            self.speeds.locked().remove(&device);
        }
        let mut capacity = Capacity::default();
        let refusal = match self.call(d, Ask::Status) {
            Ok(Answer::Status(c, v)) => {
                capacity = c;
                if v != self.host.version {
                    Some(Reason::Update)
                } else {
                    c.refusal()
                }
            }
            Ok(_) => Some(Reason::Invalid),
            Err(e) => Some(e),
        };
        Computer { bytes_per_second: self.speeds.locked().get(&device).copied(), device, capacity, refusal }
    }
    /// How each of them is, asked all at once: one that is silent for its whole time costs no more than that.
    fn computers(&self, devices: &[DeviceId]) -> Vec<Computer> {
        thread::scope(|scope| {
            let asked: Vec<_> = devices.iter().map(|d| scope.spawn(|| self.computer(*d))).collect();
            asked.into_iter().filter_map(|a| a.join().ok()).collect()
        })
    }
    /// Looks at the computers beside the thread that takes the presses. One look at a time: the next is due once this one is over.
    fn look(self: &Arc<Self>, devices: Vec<DeviceId>) {
        if self.looking.swap(true, Ordering::AcqRel) {
            return;
        }
        let s = self.clone();
        let started = thread::Builder::new().name("look-3d".into()).spawn(move || {
            orbiters_projects::discovery::low_priority();
            let mut computers = s.computers(&devices);
            let here = if computers.is_empty() { Capacity::default() } else { s.capacity() };
            // (One may have gone meanwhile.)
            let there: Vec<_> = s.reached().into_iter().map(peer).collect();
            computers.retain(|c| there.contains(&c.device));
            s.show(|v| {
                v.here = here;
                v.computers = computers
            });
            s.looking.store(false, Ordering::Release);
            s.wake_status()
        });
        if started.is_err() {
            self.looking.store(false, Ordering::Release)
        }
    }
    pub fn estimate(&self, dir: &Path, list: &List) -> Offer {
        let steps = list.steps() as u64;
        let local = self.capacity();
        let time = |c: Capacity| (c.training_seconds() as u64 * steps).div_ceil(DEFAULT_STEPS as u64);
        let here_seconds = (time(local) + local.training_seconds() as u64 * local.queue.min(1000) as u64) as u32;
        let mut choices = vec![];
        let transfer_after = local.capturing.then_some(Reason::Busy);
        let devices = self.peers.locked().clone();
        for (d, computer) in devices.iter().copied().zip(self.computers(&devices)) {
            if computer.refusal.is_some() {
                continue;
            }
            let speed = if let Some(v) = computer.bytes_per_second {
                v
            } else if local.playing || transfer_after.is_some() {
                // No probe while transfers are held. Give a rough number and
                // leave bytes_per_second absent until a measurement exists.
                PLAY_RATE
            } else {
                let now = Instant::now();
                if !matches!(self.bytes(d,Ask::Probe),Ok(b) if b.len()==PROBE) {
                    continue;
                }
                self.measure(computer.device.clone(), PROBE, now.elapsed())
            };
            let speed = if local.playing { speed.min(PLAY_RATE) } else { speed };
            let reused = transfer_after.is_none() && list.frames() != [0; 32] && matches!(self.call(d, Ask::Has(list.frames())), Ok(Answer::Has(true)));
            // A rough allowance for both PLYs and held-out renders.
            let bytes = if reused { 0 } else { list.bytes() } + (128 << 20);
            let transfer_seconds = bytes.div_ceil(speed.max(1)).min(86400) as u32;
            choices.push(Estimate { device: computer.device, transfer_seconds, seconds: time(computer.capacity) as u32 + transfer_seconds, reused });
        }
        choices.sort_by_key(|e| e.seconds);
        let here_after = self.host.queue.local_hold(dir);
        let fastest = choices.first().filter(|e| here_after.is_some() || e.seconds < here_seconds).map(|e| e.device.clone());
        Offer { dir: dir.into(), bytes: list.bytes(), here_after, transfer_after, here_seconds, choices, fastest }
    }
    pub fn show(&self, f: impl FnOnce(&mut Snapshot)) {
        let changed = {
            let mut v = self.view.locked();
            let was = v.clone();
            f(&mut v);
            *v != was
        };
        if changed {
            (self.host.wake)()
        }
    }
    /// A job lost that computer: it is not offered until it answers again.
    pub fn lost(&self, name: &str) {
        self.show(|v| {
            for c in v.computers.iter_mut().filter(|c| c.device == name) {
                c.refusal = Some(Reason::Offline)
            }
        })
    }
    fn reached(&self) -> Vec<DeviceId> {
        let peers = self.peers.locked().clone();
        peers.into_iter().filter(|d| self.valid(*d)).collect()
    }
    fn run(self: Arc<Self>) {
        *self.thread.locked() = Some(thread::current());
        orbiters_projects::discovery::low_priority();
        // A path found or lost is looked at when it happens, not at the next check of an idle link.
        if let Some(bg) = self.bg.upgrade() {
            let mut status = bg.status();
            let s = Arc::downgrade(&self);
            bg.spawn(async move {
                while status.changed().await.is_ok() {
                    let Some(s) = s.upgrade().filter(|s| !s.stopped.load(Ordering::Acquire)) else { return };
                    s.wake_status();
                }
            });
        }
        self.recover();
        let mut next = Instant::now();
        let mut sweep = Instant::now();
        let mut choice = None;
        let mut was_active = false;
        let mut reached = Vec::new();
        while !self.stopped.load(Ordering::Acquire) {
            let commands = std::mem::take(&mut *self.commands.locked());
            for cmd in commands {
                match &cmd {
                    Command::Estimate(_) => {
                        choice = Some(Instant::now());
                        next = Instant::now()
                    }
                    Command::Dismiss(_) | Command::Make { .. } | Command::MakeBackground { .. } => choice = None,
                    _ => (),
                }
                self.command(cmd)
            }
            let busy = !self.outgoing.locked().is_empty() || self.incoming.locked().is_some() || choice.is_some_and(|t| t.elapsed() < Duration::from_secs(60));
            if busy && !was_active {
                next = Instant::now()
            }
            was_active = busy;
            if sweep.elapsed() >= Duration::from_secs(3600) && !self.host.queue.transfer_held() {
                self.sweep();
                sweep = Instant::now()
            }
            let now = self.reached();
            if now != reached {
                self.show(|v| v.computers.retain(|c| now.iter().any(|d| peer(*d) == c.device)));
                reached = now;
                next = Instant::now()
            }
            let looking = self.looking.load(Ordering::Acquire);
            if Instant::now() >= next && !looking {
                let c = self.host.queue.capacity();
                if !busy && (c.playing || c.capturing) {
                    next = Instant::now() + Duration::from_secs(5);
                    continue;
                }
                self.look(reached.clone());
                next = Instant::now() + if busy { self.times.locked().look } else { Duration::from_secs(300) };
            }
            // The end of a look wakes this thread.
            let next = if looking { Duration::from_secs(60) } else { next.saturating_duration_since(Instant::now()) };
            thread::park_timeout(next.min(Duration::from_secs(60)));
        }
    }
}

#[cfg(test)]
impl Exchange {
    pub fn service(&self) -> Arc<Service> {
        self.0.locked().clone().unwrap()
    }
}
