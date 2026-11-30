//! Two (or more) devices in one test: the real link each, keys of their own, temporary folders, loopback only, and the
//! in-memory device list and mailbox of `orbiters_link::memory`.
#![allow(dead_code)]

use orbiters_link::memory::{FixedCost, MemoryBoard, MemoryPeers, MemorySource};
use orbiters_link::{Bind, Config, DeviceId, Handlers, Link, RelayPolicy};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub struct Device {
    pub link: Link,
    pub peers: Arc<MemoryPeers>,
    pub source: Arc<MemorySource>,
    pub cost: Arc<FixedCost>,
    pub dir: tempfile::TempDir,
}

impl Device {
    pub fn id(&self) -> DeviceId {
        self.link.id()
    }

    pub fn blobs(&self) -> PathBuf {
        self.dir.path().join("blobs")
    }
}

pub fn id_of(seed: u8) -> DeviceId {
    iroh::SecretKey::from_bytes(&[seed; 32]).public()
}

pub struct Setup {
    pub bind: Bind,
    pub relay: RelayPolicy,
    pub upload_bytes_per_sec: Option<u64>,
    pub free_space: Option<orbiters_link::FreeSpace>,
    /// The limits; `None`: the defaults with a request budget no test of throughput reaches.
    pub limits: Option<orbiters_link::Limits>,
    pub inbound: Option<orbiters_link::Inbound>,
    pub refresh: Option<Duration>,
}

impl Default for Setup {
    fn default() -> Self {
        Setup { bind: Bind::Loopback, relay: RelayPolicy::Off, upload_bytes_per_sec: None, free_space: None, limits: None, inbound: None, refresh: None }
    }
}

pub async fn device(seed: u8, board: &Arc<MemoryBoard>, approved: &[u8], handlers: Handlers, setup: Setup) -> Device {
    let dir = tempfile::tempdir().unwrap();
    let mut config = Config::new([seed; 32], dir.path().join("blobs"));
    config.bind = setup.bind;
    config.relay = setup.relay;
    config.lan_discovery = false;
    config.port_mapping = false;
    config.app_version = "test".into();
    config.publish_interval = Duration::from_millis(200);
    config.limits = setup.limits.unwrap_or(orbiters_link::Limits {
        requests_per_sec: 1_000_000,
        request_burst: 1_000_000,
        inflight_per_device: 64,
        ..orbiters_link::Limits::default()
    });
    config.limits.upload_bytes_per_sec = setup.upload_bytes_per_sec;
    if let Some(inbound) = setup.inbound {
        config.inbound = Arc::new(move |_| inbound);
    }
    if let Some(refresh) = setup.refresh {
        config.refresh_interval = refresh;
    }
    config.insecure_relay_tls_for_tests = true;
    if let Some(f) = setup.free_space {
        config.free_space = f;
    }
    let peers = MemoryPeers::new(approved.iter().map(|s| id_of(*s)));
    let source = MemorySource::new();
    let cost = Arc::new(FixedCost::default());
    let link = Link::start(config, peers.clone(), board.device(id_of(seed)), source.clone(), cost.clone(), handlers).await.unwrap();
    assert_eq!(link.id(), id_of(seed));
    Device { link, peers, source, cost, dir }
}

/// Waits until `id` published its addresses in the mailbox.
pub async fn published(board: &MemoryBoard, id: DeviceId) {
    let start = Instant::now();
    while board.payload(&id).is_none() {
        assert!(start.elapsed() < Duration::from_secs(10), "no address published");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// A file of `len` bytes that look random (BLAKE3's output stream), and its BLAKE3 hash.
pub fn random_file(dir: &Path, name: &str, len: u64, seed: u8) -> (PathBuf, [u8; 32]) {
    use std::io::Write;
    let path = dir.join(name);
    let mut out = std::io::BufWriter::new(std::fs::File::create(&path).unwrap());
    let mut reader = blake3::Hasher::new_keyed(&[seed; 32]).finalize_xof();
    let mut buf = vec![0u8; 1 << 20];
    let mut left = len;
    while left > 0 {
        let n = left.min(buf.len() as u64) as usize;
        reader.fill(&mut buf[..n]);
        out.write_all(&buf[..n]).unwrap();
        left -= n as u64;
    }
    out.flush().unwrap();
    drop(out);
    let mut h = blake3::Hasher::new();
    h.update_reader(std::fs::File::open(&path).unwrap()).unwrap();
    (path, *h.finalize().as_bytes())
}
