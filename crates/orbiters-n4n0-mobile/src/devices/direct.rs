//! The direct link between the member's devices on a phone (`orbiters-link`: iroh, no relay) and the other devices'
//! pictures over it (`orbiters-pictures`): with My devices, while the app is in front.
//!
//! A phone is a READER: it holds nothing the others ask for. It answers their question about its index with an empty one
//! (they would ask again and again otherwise), for as long as it lately verified who the member's devices are, and no
//! file leaves it. Picture bytes, thumbnails included, come only over a direct path (`PeerPath::Direct`): with none,
//! nothing is fetched and the tile says so. Nothing goes through Orbiters or any relay.

use super::{clean_name, Actor};
use orbiters_link::{Background, BlobSource, Config, FetchReason, Handlers, NetworkCost, PeerPath, Peers, Signalling};
use orbiters_pictures::client::{self, Arrived, ClientError};
use orbiters_pictures::db::Db;
use orbiters_pictures::holder::{Holder, Slot, Thumbnailer};
use orbiters_pictures::remote::RemoteStore;
use orbiters_pictures::{Entry, Kind};
use orbiters_sync::engine::Engine;
use orbiters_sync::DeviceId;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

/// How long after the member's devices were last verified this phone still answers them (the desktop's `SERVE_GRACE`).
const SERVE_GRACE: Duration = Duration::from_secs(360);
const DIAL_TTL_MS: u64 = 10 * 60 * 1000;
/// The newest pictures the phone lists.
const TILES_MOST: usize = 300;
/// Thumbnails fetched at once.
const THUMBS_AT_ONCE: usize = 3;

type Records = Arc<Mutex<Vec<(orbiters_link::DeviceId, Vec<u8>, u64)>>>;

struct Roster {
    ids: RwLock<Vec<orbiters_link::DeviceId>>,
    lan_key: RwLock<Option<[u8; 32]>>,
}

impl Peers for Roster {
    fn approved(&self) -> Vec<orbiters_link::DeviceId> {
        self.ids.read().unwrap().clone()
    }
    fn lan_key(&self) -> Option<[u8; 32]> {
        *self.lan_key.read().unwrap()
    }
}

/// The phone's own index is empty: there is never a thumbnail to make.
struct NoThumbs;

impl Thumbnailer for NoThumbs {
    fn thumbnail(&self, _: &Path, _: Kind) -> Option<Vec<u8>> {
        None
    }
}

enum Ask {
    Publish(Vec<u8>),
    Dial([u8; 32], u8),
}

/// The link's signalling through the mailbox: what it asks is queued for the actor's next turn.
struct Mail {
    records: Records,
    asks: Arc<Mutex<Vec<Ask>>>,
    asked: Arc<dyn Fn() + Send + Sync>,
}

impl Signalling for Mail {
    fn publish(&self, payload: &[u8]) -> Result<(), String> {
        self.asks.lock().unwrap().push(Ask::Publish(payload.to_vec()));
        (self.asked)();
        Ok(())
    }
    fn read_all(&self) -> Result<Vec<(orbiters_link::DeviceId, Vec<u8>, u64)>, String> {
        Ok(self.records.lock().unwrap().clone())
    }
    fn ask_to_dial(&self, to: orbiters_link::DeviceId, alpn: &'static [u8]) -> Result<(), String> {
        self.asks.lock().unwrap().push(Ask::Dial(*to.as_bytes(), orbiters_link::wire::alpn_code(alpn)));
        (self.asked)();
        Ok(())
    }
}

struct Cost(Arc<dyn super::Host>);

impl NetworkCost for Cost {
    fn metered(&self) -> bool {
        self.0.metered()
    }
}

fn link_id(d: &DeviceId) -> Option<orbiters_link::DeviceId> {
    orbiters_link::DeviceId::from_bytes(d.as_bytes()).ok()
}

/// How a device is reached, in words, and whether pictures can come from it now.
pub fn path_words(p: &PeerPath) -> (&'static str, bool) {
    match p {
        PeerPath::Direct { lan: true, .. } => ("On your network", true),
        PeerPath::Direct { lan: false, .. } => ("Direct, over the internet", true),
        PeerPath::Relayed { .. } => ("No direct connection right now", false),
        PeerPath::Unreachable => ("Not reachable right now", false),
        PeerPath::Offline => ("Offline", false),
    }
}

/// Why a picture did not come, as the person reads it.
pub fn error_words(e: &ClientError) -> &'static str {
    match e {
        ClientError::NotDirect => "Direct connection not possible right now",
        ClientError::Offline => "Its device is offline",
        ClientError::NotYet | ClientError::Busy => "Its device is busy. Try again in a moment",
        ClientError::Gone => "No device has it any more",
        ClientError::Metered => "Waiting for Wi-Fi",
        ClientError::NoSpace { .. } => "Not enough free space on this phone",
        _ => "It could not be fetched",
    }
}

/// A picture of another device, as the phone lists it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PictureTile {
    /// The picture's id (hex).
    pub id: String,
    pub name: String,
    pub world: String,
    /// Unix seconds.
    pub taken: u64,
    pub bytes: u64,
    /// The device it is on.
    pub device: String,
    /// Its device is reached on a direct path now.
    pub reachable: bool,
    /// The thumbnail's file, once fetched.
    pub thumb: Option<String>,
    pub state: PictureState,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum PictureState {
    #[default]
    There,
    Fetching {
        done: u64,
        total: u64,
    },
    /// Why it did not come.
    Failed(String),
    /// The original is on this phone, at this path: `kept` in the app's Documents, else in its cache.
    Here {
        path: String,
        kept: bool,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PicturesView {
    pub tiles: Vec<PictureTile>,
    /// How many pictures the other devices have in all (the list shows the newest).
    pub total: usize,
    /// More than this phone keeps the list of: some are left out.
    pub truncated: bool,
    /// The other devices and how each is reached ("Studio PC: on your network").
    pub devices: Vec<(String, String, bool)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PictureAction {
    /// These tiles are on screen (ids in hex): their thumbnails are wanted.
    Seen(Vec<String>),
    /// Fetch the original to look at it (the app's cache).
    Open(String),
    /// Fetch the original and keep it in the app's Documents ("From my devices/<device>").
    Keep(String),
}

/// What the workers share with the actor.
#[derive(Default)]
struct Shared {
    /// Thumbnails here: the picture's id → its file.
    thumbs: BTreeMap<[u8; 32], PathBuf>,
    thumbs_busy: BTreeSet<[u8; 32]>,
    thumbs_failed: BTreeMap<[u8; 32], Instant>,
    originals: BTreeMap<[u8; 32], PictureState>,
}

struct Pictures {
    remote: Arc<Mutex<RemoteStore>>,
    staging: Arc<Db>,
    thumbs_dir: PathBuf,
    kept_dir: PathBuf,
    blobs: PathBuf,
    shared: Arc<Mutex<Shared>>,
    reading: Arc<AtomicBool>,
}

/// The link of one account, while this phone is a member and the app is in front.
pub struct Side {
    bg: Arc<Background>,
    roster: Arc<Roster>,
    records: Records,
    asks: Arc<Mutex<Vec<Ask>>>,
    epoch: Option<u32>,
    dials_done: HashMap<String, u64>,
    reached_at: Option<Instant>,
    names: BTreeMap<String, String>,
    pictures: Option<Pictures>,
    woke: Arc<dyn Fn() + Send + Sync>,
    slot: Slot,
    holder: Arc<Holder>,
}

impl Drop for Side {
    fn drop(&mut self) {
        self.slot.revoke();
        self.slot.set(None);
        self.holder.stop();
    }
}

impl Side {
    fn start(host: &Arc<dyn super::Host>, engine: &Engine, woke: Arc<dyn Fn() + Send + Sync>, asked: Arc<dyn Fn() + Send + Sync>) -> Result<Side, String> {
        let (cache, _) = host.pictures_dirs();
        let key = engine.key().to_bytes();
        let mut config = Config::new(*key, cache.join("blobs"));
        config.app_version = format!("{} {}", orbiters_core::app_version(), host.platform());
        // No relay (the crate's default, said again: a phone never uses one), no router mapping, and the system's rule for
        // looking on the local network.
        config.relay = orbiters_link::RelayPolicy::Off;
        config.port_mapping = false;
        config.lan_discovery = host.lan_discovery();
        config.free_space = Arc::new(orbiters_core::disk::free_space);
        let roster = Arc::new(Roster { ids: RwLock::new(Vec::new()), lan_key: RwLock::new(None) });
        let records: Records = Arc::new(Mutex::new(Vec::new()));
        let asks = Arc::new(Mutex::new(Vec::new()));
        let mail = Arc::new(Mail { records: records.clone(), asks: asks.clone(), asked });
        // An index with nothing in it, answered once the devices are verified (`direct_turn`).
        std::fs::create_dir_all(&cache).map_err(|e| format!("The direct link could not start: {e}"))?;
        let own = Db::open(&cache.join("own.db"), &blake3::derive_key("orbiters-n4n0-mobile 2026-12-24 own pictures", &key[..])).map_err(|e| format!("The direct link could not start: {e}"))?;
        let (holder, _) = Holder::start(Arc::new(own), &cache.join("own"), Arc::new(NoThumbs));
        let slot = Slot::default();
        slot.set(Some(holder.clone()));
        let source: Arc<dyn BlobSource> = Arc::new(slot.clone());
        let handlers = slot.handlers(Handlers::new());
        let bg = Background::start(config, roster.clone(), mail, source, Arc::new(Cost(host.clone())), handlers).map_err(|e| {
            holder.stop();
            format!("The direct link could not start: {e}")
        })?;
        Ok(Side { bg: Arc::new(bg), roster, records, asks, epoch: None, dials_done: HashMap::new(), reached_at: None, names: BTreeMap::new(), pictures: None, woke, slot, holder })
    }

    fn start_pictures(&mut self, host: &Arc<dyn super::Host>, engine: &Engine) -> Result<(), String> {
        let (cache, kept) = host.pictures_dirs();
        let key = engine.key().to_bytes();
        let me = engine.id();
        std::fs::create_dir_all(cache.join("blobs")).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(&kept).map_err(|e| e.to_string())?;
        let open = |name: &str, label: &str| Db::open(&cache.join(name), &blake3::derive_key(label, &key[..])).map(Arc::new).map_err(|e| format!("The list of your other devices' pictures could not be opened: {e}"));
        let remote_db = open("remote.db", "orbiters-n4n0-mobile 2026-12-02 remote pictures")?;
        let staging = open("staging.db", "orbiters-n4n0-mobile 2026-12-02 staging")?;
        let roster: Vec<[u8; 32]> = engine.roster().iter().filter(|d| **d != me).map(|d| *d.as_bytes()).collect();
        let thumbs_dir = cache.join("thumbs");
        std::fs::create_dir_all(&thumbs_dir).map_err(|e| e.to_string())?;
        // What an earlier run fetched is here still.
        let mut shared = Shared::default();
        for entry in std::fs::read_dir(&thumbs_dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if let Some(id) = path.file_stem().and_then(|s| s.to_str()).and_then(orbiters_pictures::from_hex) {
                shared.thumbs.insert(id, path);
            }
        }
        self.pictures = Some(Pictures { remote: Arc::new(Mutex::new(RemoteStore::open(remote_db, &roster))), staging, thumbs_dir, kept_dir: kept, blobs: cache.join("blobs"), shared: Arc::new(Mutex::new(shared)), reading: Arc::new(AtomicBool::new(false)) });
        Ok(())
    }

    /// How `d` is reached, in words, and whether directly.
    pub fn line(&self, d: &DeviceId) -> (Option<String>, bool) {
        let status = self.bg.status().borrow().clone();
        match link_id(d).and_then(|l| status.peers.get(&l).cloned()) {
            Some(p) => {
                let (words, direct) = path_words(&p);
                (Some(words.to_string()), direct)
            }
            None => (Some("Offline".into()), false),
        }
    }

    /// The link in one line.
    pub fn words(&self) -> String {
        let status = self.bg.status().borrow().clone();
        let direct = status.peers.values().filter(|p| matches!(p, PeerPath::Direct { .. })).count();
        match (self.roster.ids.read().unwrap().len(), direct) {
            (0, _) => "No other device to reach yet".into(),
            (_, 0) => "No device reached directly right now".into(),
            (_, 1) => "1 device reached directly".into(),
            (_, n) => format!("{n} devices reached directly"),
        }
    }

    fn reach(&self, holder: &[u8; 32]) -> bool {
        let status = self.bg.status().borrow().clone();
        orbiters_link::DeviceId::from_bytes(holder).ok().and_then(|l| status.peers.get(&l).cloned()).is_some_and(|p| matches!(p, PeerPath::Direct { .. }))
    }

    pub fn pictures_view(&self) -> Option<PicturesView> {
        let p = self.pictures.as_ref()?;
        let remote = p.remote.lock().unwrap();
        let mut tiles = remote.tiles(&|_| false);
        let truncated = remote.truncated();
        drop(remote);
        tiles.retain(|t| t.entry.kind == Kind::Picture);
        let total = tiles.len();
        tiles.sort_by(|a, b| b.entry.taken.cmp(&a.entry.taken).then_with(|| a.entry.id.cmp(&b.entry.id)));
        tiles.truncate(TILES_MOST);
        let shared = p.shared.lock().unwrap();
        let name_of = |h: &[u8; 32]| {
            let id = DeviceId::from_bytes(*h).to_string();
            self.names.get(&id).cloned().filter(|n| !n.is_empty()).unwrap_or_else(|| format!("Device {}", &id[..6.min(id.len())]))
        };
        let tiles = tiles
            .into_iter()
            .map(|t| PictureTile {
                id: orbiters_pictures::hex(&t.entry.id),
                name: clean_name(&t.entry.name),
                world: clean_name(&t.entry.world_name),
                taken: t.entry.taken,
                bytes: t.entry.bytes,
                device: t.holders.first().map(name_of).unwrap_or_default(),
                reachable: t.holders.iter().any(|h| self.reach(h)),
                thumb: shared.thumbs.get(&t.entry.id).map(|p| p.display().to_string()),
                state: shared.originals.get(&t.entry.id).cloned().unwrap_or_default(),
            })
            .collect();
        let status = self.bg.status().borrow().clone();
        let devices = self
            .roster
            .ids
            .read()
            .unwrap()
            .iter()
            .map(|l| {
                let (words, direct) = status.peers.get(l).map(path_words).unwrap_or(("Offline", false));
                (name_of(l.as_bytes()), words.to_string(), direct)
            })
            .collect();
        Some(PicturesView { tiles, total, truncated, devices })
    }

    fn entry(&self, hex: &str) -> Option<(Entry, Vec<[u8; 32]>)> {
        let id = orbiters_pictures::from_hex(hex)?;
        self.pictures.as_ref()?.remote.lock().unwrap().entry(&id)
    }

    /// Thumbnails for the tiles on screen, a few at a time, each on a thread of its own; only from a device reached directly.
    fn want_thumbs(&self, ids: &[String]) {
        let Some(p) = self.pictures.as_ref() else { return };
        for hex in ids {
            let Some((entry, holders)) = self.entry(hex) else { continue };
            {
                let mut s = p.shared.lock().unwrap();
                let lately = s.thumbs_failed.get(&entry.id).is_some_and(|t| t.elapsed() < Duration::from_secs(30));
                if s.thumbs.contains_key(&entry.id) || s.thumbs_busy.contains(&entry.id) || lately || s.thumbs_busy.len() >= THUMBS_AT_ONCE || !holders.iter().any(|h| self.reach(h)) {
                    continue;
                }
                s.thumbs_busy.insert(entry.id);
            }
            let (bg, shared, dir, woke) = (self.bg.clone(), p.shared.clone(), p.thumbs_dir.clone(), self.woke.clone());
            let _ = std::thread::Builder::new().name("devices-thumb".into()).spawn(move || {
                let mut got = None;
                // "Not ready yet": the holder is making it; asked again a few times.
                for _ in 0..20 {
                    match bg.block_on(|l| client::thumbnail(l, &holders, &entry)) {
                        Ok((_, path)) => {
                            let to = dir.join(format!("{}.jpg", orbiters_pictures::hex(&entry.id)));
                            if std::fs::copy(&path, &to).is_ok() {
                                got = Some(to);
                            }
                            break;
                        }
                        Err(ClientError::NotYet) => std::thread::sleep(Duration::from_millis(500)),
                        Err(_) => break,
                    }
                }
                let mut s = shared.lock().unwrap();
                s.thumbs_busy.remove(&entry.id);
                match got {
                    Some(path) => {
                        s.thumbs.insert(entry.id, path);
                    }
                    None => {
                        s.thumbs_failed.insert(entry.id, Instant::now());
                    }
                }
                drop(s);
                woke();
            });
        }
    }

    /// The original, verified, into the app's cache (to look at) or its Documents (`keep`): never over a file.
    fn fetch(&self, hex: &str, keep: bool) {
        let Some(p) = self.pictures.as_ref() else { return };
        let Some((entry, holders)) = self.entry(hex) else { return };
        {
            let mut s = p.shared.lock().unwrap();
            match s.originals.get(&entry.id) {
                Some(PictureState::Fetching { .. }) => return,
                Some(PictureState::Here { kept: true, .. }) => return,
                Some(PictureState::Here { kept: false, .. }) if !keep => return,
                _ => {}
            }
            s.originals.insert(entry.id, PictureState::Fetching { done: 0, total: entry.bytes });
        }
        let device = holders.first().map(|h| DeviceId::from_bytes(*h).to_string()).and_then(|id| self.names.get(&id).cloned()).filter(|n| !n.is_empty()).unwrap_or_else(|| "Device".into());
        let (bg, shared, woke, staging) = (self.bg.clone(), p.shared.clone(), self.woke.clone(), p.staging.clone());
        let (blobs, kept_dir) = (p.blobs.clone(), p.kept_dir.clone());
        let _ = std::thread::Builder::new().name("devices-original".into()).spawn(move || {
            let set = |state: PictureState| {
                shared.lock().unwrap().originals.insert(entry.id, state);
                woke();
            };
            let result = (|| -> Result<PictureState, String> {
                let free = |d: &Path| orbiters_core::disk::free_space(d);
                let last = Mutex::new(Instant::now());
                let progress = |done: u64, total: u64| {
                    let mut at = last.lock().unwrap();
                    if at.elapsed() >= Duration::from_millis(300) {
                        *at = Instant::now();
                        shared.lock().unwrap().originals.insert(entry.id, PictureState::Fetching { done, total });
                        woke();
                    }
                };
                // Looked at: it stays among the verified blobs (the cache). Kept: it goes to the person's folder.
                let arrived = bg.block_on(|l| client::original(l, &holders, &entry, FetchReason::Asked, &blobs, if keep { &kept_dir } else { &blobs }, &free, &progress)).map_err(|e| {
                    eprintln!("devices: a picture did not come ({e})");
                    error_words(&e).to_string()
                })?;
                let Arrived::Picture(blob, _) = arrived else { return Err("It is not a picture".into()) };
                if !keep {
                    return Ok(PictureState::Here { path: blob.display().to_string(), kept: false });
                }
                let folders = |e: std::io::Error| {
                    eprintln!("devices: the folder for kept pictures could not be made ({e})");
                    "This phone could not make the folder for it".to_string()
                };
                let root = orbiters_pictures::place::safe_dir(&kept_dir, &["From my devices"]).map_err(folders)?;
                let dest = orbiters_pictures::place::safe_dir(root.as_path(), &[&orbiters_pictures::place::device_folder(&device)]).map_err(folders)?;
                let placed = client::place_picture(&staging, &blob, &entry.id, root.as_path(), &dest, &entry.name, &|| false, &|| true).map_err(|e| format!("It could not be kept on this phone ({e})"))?;
                Ok(PictureState::Here { path: placed.display().to_string(), kept: true })
            })();
            set(result.unwrap_or_else(PictureState::Failed));
        });
    }
}

impl Actor {
    /// The link's turn, after the mailbox's: started or stopped as the membership says, then what it asked
    /// of the mailbox, the roster and the others' addresses, calls back asked of this phone, and the pictures' indexes.
    pub(super) fn direct_turn(&mut self, now: u64) {
        let wanted = self.foreground;
        let host = self.host.clone();
        let tx = self.tx.clone();
        let Some(a) = self.account.as_mut() else { return };
        if !wanted || !a.engine.member() {
            a.direct = None;
            return;
        }
        if a.direct.is_none() {
            let woke: Arc<dyn Fn() + Send + Sync> = {
                let tx = Mutex::new(tx.clone());
                Arc::new(move || drop(tx.lock().unwrap().send(super::Msg::Direct)))
            };
            let asked: Arc<dyn Fn() + Send + Sync> = {
                let tx = Mutex::new(tx);
                Arc::new(move || drop(tx.lock().unwrap().send(super::Msg::Link)))
            };
            match Side::start(&host, &a.engine, woke, asked) {
                Ok(side) => a.direct = Some(side),
                Err(why) => {
                    eprintln!("devices: {why}");
                    self.say(why);
                    return;
                }
            }
        }
        let engine = &mut a.engine;
        let Some(side) = a.direct.as_mut() else { return };
        if let Some(verified) = a.verified {
            side.slot.authorize_from(verified, SERVE_GRACE);
        }
        if side.pictures.is_none() {
            if let Err(why) = side.start_pictures(&host, engine) {
                eprintln!("devices: {why}");
            }
        }
        // What the link asked of the mailbox.
        let asks: Vec<Ask> = std::mem::take(&mut *side.asks.lock().unwrap());
        for ask in asks {
            match ask {
                Ask::Publish(payload) => {
                    let _ = orbiters_sync::link::publish(engine, &payload, now);
                }
                Ask::Dial(to, code) => {
                    let source = format!("{}>{}", engine.id(), DeviceId::from_bytes(to));
                    let _ = engine.write(&Engine::op_id(), "dial", &source, json!({ "alpn": code, "n": Engine::op_id() }), false, DIAL_TTL_MS, now);
                }
            }
        }
        let _ = engine.flush_batch(&mut *a.link, now, super::WRITES_A_TURN);
        // The roster (this device's verified log, nothing else), the LAN key, the others' addresses.
        let me = engine.id();
        let ids: Vec<orbiters_link::DeviceId> = engine.roster().iter().filter(|d| **d != me).filter_map(link_id).collect();
        let epoch = engine.ring().epoch();
        let mut changed = false;
        if *side.roster.ids.read().unwrap() != ids || side.epoch != epoch {
            *side.roster.ids.write().unwrap() = ids;
            *side.roster.lan_key.write().unwrap() = epoch.and_then(|e| engine.ring().get(e)).map(|k| orbiters_link::lan_key_from(k.bytes()));
            side.epoch = epoch;
            side.bg.peers_changed();
            changed = true;
        }
        let records: Vec<_> = orbiters_sync::link::read_all(engine).into_iter().filter_map(|(d, p, at)| Some((link_id(&d)?, p, at))).collect();
        if *side.records.lock().unwrap() != records {
            *side.records.lock().unwrap() = records;
            side.bg.signalling_changed();
            changed = true;
        }
        // Calls back asked of this phone (a device that can only call out).
        let t = engine.time(now);
        let roster = engine.roster();
        for (key, slot) in &engine.st.slots {
            let Some(record) = slot.record.as_ref().filter(|r| key.starts_with("dial/") && !r.deleted) else { continue };
            let Some((from, to)) = record.source.split_once('>') else { continue };
            let Ok(from) = from.parse::<DeviceId>() else { continue };
            let alpn = record.body["alpn"].as_u64().and_then(|c| orbiters_link::wire::alpn_of(c as u8));
            if to != me.to_string() || slot.writer != Some(from) || !roster.contains(&from) || slot.expires_at <= t || side.dials_done.get(&record.source) == Some(&slot.counter) {
                continue;
            }
            if let (Some(alpn), Some(peer)) = (alpn, link_id(&from)) {
                side.dials_done.insert(record.source.clone(), slot.counter);
                side.bg.dial_back(peer, alpn);
            }
        }
        if changed || side.reached_at.is_none_or(|t| t.elapsed() >= Duration::from_secs(30)) {
            side.reached_at = Some(Instant::now());
            side.bg.reach_all(Duration::from_secs(30));
        }
        side.names = engine
            .st
            .slots
            .iter()
            .filter(|(k, _)| k.starts_with("device/"))
            .filter_map(|(_, s)| {
                let r = s.record.as_ref().filter(|r| !r.deleted)?;
                (s.writer.map(|w| w.to_string()).as_deref() == Some(r.source.as_str())).then(|| (r.source.clone(), clean_name(r.body["name"].as_str().unwrap_or(""))))
            })
            .collect();
        // The others' picture indexes, read when their pointer in the mailbox is ahead, from a device reached directly.
        let Some(p) = side.pictures.as_ref() else { return };
        let others: Vec<[u8; 32]> = roster.iter().filter(|d| **d != me).map(|d| *d.as_bytes()).collect();
        p.remote.lock().unwrap().forget_others(&others);
        if p.reading.load(Ordering::SeqCst) {
            return;
        }
        let prefix = format!("{}/", orbiters_pictures::wire::POINTER_KIND);
        let status = side.bg.status().borrow().clone();
        let mut behind = Vec::new();
        for peer in roster.iter().filter(|d| **d != me) {
            let id = peer.to_string();
            let Some(slot) = engine.st.slots.iter().filter(|(k, _)| k.starts_with(&prefix)).map(|(_, s)| s).find(|s| s.record.as_ref().is_some_and(|r| r.source == id)) else { continue };
            let Some(r) = slot.record.as_ref().filter(|r| !r.deleted && slot.writer == Some(*peer)) else { continue };
            let (Some(g), Some(n)) = (r.body["g"].as_u64(), r.body["n"].as_u64()) else { continue };
            let Some(lid) = link_id(peer) else { continue };
            if p.remote.lock().unwrap().behind(peer.as_bytes(), g, n) && matches!(status.peers.get(&lid), Some(PeerPath::Direct { .. })) {
                behind.push(lid);
            }
        }
        if behind.is_empty() {
            return;
        }
        p.reading.store(true, Ordering::SeqCst);
        let (bg, remote, reading, woke) = (side.bg.clone(), p.remote.clone(), p.reading.clone(), side.woke.clone());
        let _ = std::thread::Builder::new().name("devices-index".into()).spawn(move || {
            for lid in behind {
                if let Err(e) = bg.block_on(|l| client::read_index(l, lid, &remote, 100)) {
                    eprintln!("devices: a picture index was not read ({e})");
                }
            }
            reading.store(false, Ordering::SeqCst);
            woke();
        });
    }

    pub(super) fn picture_action(&mut self, action: PictureAction) {
        let Some(side) = self.account.as_ref().and_then(|a| a.direct.as_ref()) else { return };
        match action {
            PictureAction::Seen(ids) => side.want_thumbs(&ids),
            PictureAction::Open(id) => side.fetch(&id, false),
            PictureAction::Keep(id) => side.fetch(&id, true),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_direct_path_carries_pictures() {
        assert_eq!(path_words(&PeerPath::Direct { rtt_ms: 3, lan: true }), ("On your network", true));
        assert_eq!(path_words(&PeerPath::Direct { rtt_ms: 30, lan: false }), ("Direct, over the internet", true));
        // A relayed path is not a path for pictures, whatever relay there may be.
        assert_eq!(path_words(&PeerPath::Relayed { rtt_ms: 30 }).1, false);
        assert_eq!(path_words(&PeerPath::Unreachable).1, false);
        assert_eq!(path_words(&PeerPath::Offline), ("Offline", false));
        assert_eq!(error_words(&ClientError::NotDirect), "Direct connection not possible right now");
    }
}
