//! Synthetic captures and an isolated queue for the direct-link exerciser.
use super::{Capacity, Class, Exchange, Host, Progress, Queue, Reason, Result};
use orbiters_core::{
    contracts::{
        frame_record::{record_flags, FrameRecord},
        manifest::SessionManifest,
        qoi,
    },
    locks::*,
    reconstruction as rec,
};
use orbiters_link::{
    device_id_of,
    memory::{FixedCost, MemoryBoard, MemoryPeers, NoBlobs},
    Background, Bind, Config, DeviceId, Handlers,
};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Child, Command as Process, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

pub static INTERRUPTED: AtomicBool = AtomicBool::new(false);
pub fn fixture(dir: &Path, n: usize) {
    let mut m = SessionManifest::new("synthetic".into(), "".into(), "test");
    m.notes = "private notes".into();
    fs::create_dir_all(dir.join("keyframes")).unwrap();
    fs::create_dir_all(dir.join("depth")).unwrap();
    fs::write(dir.join("manifest.json"), serde_json::to_vec(&m).unwrap()).unwrap();
    fs::write(dir.join("audio.wav"), b"private").unwrap();
    fs::write(dir.join("video.mp4"), b"private").unwrap();
    fs::write(dir.join("keyframes/000009.qoi"), b"not referenced").unwrap();
    let mut frames = vec![];
    for k in 0..2 {
        frames.extend_from_slice(
            &FrameRecord {
                width: 128,
                height: 72,
                keyframe_index: k,
                depth_index: k,
                flags: record_flags::KEYFRAME | record_flags::DEPTH | record_flags::STRIP_OK,
                ..Default::default()
            }
            .to_bytes(),
        );
        fs::write(dir.join(format!("keyframes/{k:06}.qoi")), vec![k as u8; n]).unwrap();
        fs::write(dir.join(format!("depth/{k:06}.d16")), vec![k as u8; 2048]).unwrap();
    }
    fs::write(dir.join("frames.bin"), frames).unwrap();
}
pub fn render(dir: &Path, first: bool, n: usize) {
    let root = if first { rec::first_dir(dir) } else { rec::dir(dir) };
    fs::create_dir_all(&root).unwrap();
    let mut ply = format!("ply\nformat binary_little_endian 1.0\nelement vertex {n}\n");
    for name in [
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
    ] {
        ply.push_str(&format!("property float {name}\n"))
    }
    ply.push_str("end_header\n");
    let mut bytes = ply.into_bytes();
    bytes.resize(bytes.len() + 92 * n, 0);
    fs::write(root.join(rec::PLY_FILE), bytes).unwrap();
    if first {
        fs::write(root.join(rec::FIRST_FILE), br#"{"iteration":20,"iterations":100}"#).unwrap();
    } else {
        let preview = qoi::encode(&[24; 12], 2, 2, 3);
        fs::write(root.join(rec::PREVIEW_FILE), &preview).unwrap();
        fs::create_dir_all(root.join(rec::HELD_OUT_DIR)).unwrap();
        fs::write(root.join("held-out/000001.qoi"), preview).unwrap();
        let report = rec::Report {
            gaussians: n,
            iterations: 100,
            seconds: 1.,
            width: 2,
            height: 2,
            keyframes_total: 2,
            keyframes_used: 2,
            held_out_keyframes: vec![1],
            ..Default::default()
        };
        fs::write(root.join(rec::REPORT_FILE), serde_json::to_vec(&report).unwrap()).unwrap();
    }
}
pub struct Sandbox {
    pub capacity: Mutex<Capacity>,
    pub root: PathBuf,
    pub free: Arc<AtomicU64>,
    /// While this folder is there, the disk is full.
    pub full: Arc<Mutex<Option<PathBuf>>>,
    pub copy: Arc<Mutex<Option<PathBuf>>>,
    /// How many MiB the search for a copy reads.
    pub search: Arc<AtomicU64>,
    pub current: Arc<AtomicBool>,
    pub here: AtomicU64,
    pub cancels: AtomicU64,
    pub published: Mutex<Vec<bool>>,
    pub hold: AtomicBool,
    pub fail: AtomicBool,
    pub attempts: AtomicU64,
    pub awake: Arc<AtomicBool>,
    pub parked: AtomicU64,
    /// An installation that has begun goes on until this is off again (a minute at most).
    pub slow_publish: AtomicBool,
    pub publishing: AtomicBool,
    pub real: Option<PathBuf>,
    child: Mutex<Option<Child>>,
    progress: Arc<Mutex<Progress>>,
    start: Mutex<Option<Instant>>,
    pub training: Arc<Mutex<Option<Instant>>>,
    pub finished: Mutex<Option<Instant>>,
}
impl Sandbox {
    pub fn start_time(&self) -> Option<Instant> {
        *self.start.locked()
    }
    pub fn new(root: PathBuf, real: Option<PathBuf>) -> Arc<Self> {
        Arc::new(Self {
            capacity: Mutex::new(Capacity { class: Class::HighEnd, ..Default::default() }),
            root,
            free: Arc::new(AtomicU64::new(u64::MAX)),
            full: Default::default(),
            copy: Default::default(),
            search: Default::default(),
            current: Arc::new(AtomicBool::new(true)),
            here: Default::default(),
            cancels: Default::default(),
            published: Default::default(),
            hold: Default::default(),
            fail: Default::default(),
            attempts: Default::default(),
            awake: Default::default(),
            parked: Default::default(),
            slow_publish: Default::default(),
            publishing: Default::default(),
            real,
            child: Default::default(),
            progress: Default::default(),
            start: Default::default(),
            training: Default::default(),
            finished: Default::default(),
        })
    }
    pub fn host(self: &Arc<Self>, version: &str) -> Host {
        let copy = self.copy.clone();
        let search = self.search.clone();
        let free = self.free.clone();
        let full = self.full.clone();
        let current = self.current.clone();
        Host {
            data: self.root.clone(),
            key: [6; 32],
            version: version.into(),
            queue: self.clone(),
            copy: Arc::new(move |_, stop| (0..search.load(Ordering::Relaxed)).all(|_| !stop()).then(|| copy.locked().clone()).flatten()),
            wake: Arc::new(|| {}),
            current: Arc::new(move || current.load(Ordering::Acquire)),
            free: Arc::new(move |p| if full.locked().as_ref().is_some_and(|f| f.exists()) { Some(1 << 30) } else { orbiters_core::disk::free_space(p).map(|n| n.min(free.load(Ordering::Relaxed))) }),
        }
    }
}
impl Queue for Sandbox {
    fn checkpoint(&self, _: &Path) {
        self.parked.fetch_add(1, Ordering::Release);
    }
    fn keep_awake(&self) -> Box<dyn Send> {
        struct Guard(Arc<AtomicBool>);
        impl Drop for Guard {
            fn drop(&mut self) {
                self.0.store(false, Ordering::Release)
            }
        }
        self.awake.store(true, Ordering::Release);
        Box::new(Guard(self.awake.clone()))
    }
    fn capacity(&self) -> Capacity {
        *self.capacity.locked()
    }
    fn available(&self, dir: &Path) -> bool {
        dir.join("manifest.json").is_file()
    }
    fn here(&self, _: &Path) -> Result<()> {
        self.here.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
    fn enqueue(&self, dir: &Path, _: &str) -> Result<()> {
        self.attempts.fetch_add(1, Ordering::Relaxed);
        *self.start.locked() = Some(Instant::now());
        if let Some(exe) = &self.real {
            use std::io::BufRead;
            let mut child = Process::new(exe).arg(dir).arg("--resume").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?;
            let stdout = child.stdout.take().unwrap();
            let progress = self.progress.clone();
            let training = self.training.clone();
            *progress.locked() = Progress::default();
            thread::spawn(move || {
                for line in std::io::BufReader::new(stdout).lines().map_while(std::result::Result::ok) {
                    let mut p = progress.locked();
                    match rec::Event::from_line(&line) {
                        Some(rec::Event::Progress { iteration, iterations, .. }) => {
                            training.locked().get_or_insert_with(Instant::now);
                            p.permille = (1000 * iteration / iterations.max(1)) as u16
                        }
                        Some(rec::Event::FirstPicture { .. }) => p.first = true,
                        _ => (),
                    }
                }
            });
            *self.child.locked() = Some(child);
        } else {
            *self.training.locked() = Some(Instant::now());
            render(dir, true, 1024)
        }
        Ok(())
    }
    fn progress(&self, dir: &Path) -> Result<Progress> {
        if self.fail.load(Ordering::Relaxed) {
            return Err(Reason::Worker);
        }
        if let Some(child) = self.child.locked().as_mut() {
            let mut p = *self.progress.locked();
            if let Some(exit) = child.try_wait()? {
                if !exit.success() {
                    return Err(Reason::Worker);
                }
                *self.finished.locked() = Some(Instant::now());
                p.finished = true;
            }
            return Ok(p);
        }
        let c = self.capacity();
        let paused = c.playing && !c.allowed_playing;
        let finished = !paused && !self.hold.load(Ordering::Relaxed) && self.start.locked().unwrap().elapsed() >= Duration::from_secs(1);
        if finished {
            render(dir, false, 32768);
            *self.finished.locked() = Some(Instant::now());
        }
        Ok(Progress { finished, first: true, paused, permille: 200, ..Default::default() })
    }
    fn cancel(&self, _: &Path) {
        self.cancels.fetch_add(1, Ordering::Relaxed);
        if let Some(mut child) = self.child.locked().take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
    fn publish(&self, _: &Path, first: bool, install: &mut dyn FnMut() -> Result<()>) -> Result<()> {
        self.publishing.store(true, Ordering::Release);
        for _ in 0..6000 {
            if !self.slow_publish.load(Ordering::Acquire) {
                break;
            }
            thread::sleep(Duration::from_millis(10))
        }
        install()?;
        self.published.locked().push(first);
        Ok(())
    }
}
impl Drop for Sandbox {
    fn drop(&mut self) {
        self.cancel(Path::new(""))
    }
}
pub fn link(board: &Arc<MemoryBoard>, root: &Path, secret: [u8; 32], other: DeviceId, ex: Option<&Exchange>, lan: Option<[u8; 32]>) -> Arc<Background> {
    let mut cfg = Config::new(secret, root.join("blobs"));
    cfg.bind = if lan.is_some() { Bind::Network } else { Bind::Loopback }; // network: asked for (a key for the real network)
    cfg.lan_discovery = lan.is_some();
    cfg.port_mapping = false;
    let peers = MemoryPeers::new([other]);
    peers.set_lan_key(lan);
    let bg = Background::start(
        cfg,
        peers,
        board.device(device_id_of(&secret)),
        Arc::new(NoBlobs),
        Arc::new(FixedCost::default()),
        ex.map_or_else(Handlers::new, |ex| ex.handlers(Handlers::new())),
    )
    .unwrap();
    Arc::new(bg)
}
pub fn attach(ex: &Exchange, bg: &Arc<Background>, d: DeviceId, queue: &Arc<Sandbox>, version: &str) {
    ex.turn(bg, vec![d], Some(Instant::now() + Duration::from_secs(3600)), || queue.host(version))
}
pub fn connect(bg: &Background, d: DeviceId) {
    let start = Instant::now();
    loop {
        if INTERRUPTED.load(Ordering::Acquire) {
            return;
        }
        if matches!(bg.status().borrow().peers.get(&d), Some(orbiters_link::PeerPath::Direct { .. })) {
            return;
        }
        assert!(start.elapsed() < Duration::from_secs(45), "no direct path");
        bg.signalling_changed();
        bg.dial_back(d, orbiters_link::wire::ALPN_RPC);
        thread::sleep(Duration::from_millis(200));
    }
}
