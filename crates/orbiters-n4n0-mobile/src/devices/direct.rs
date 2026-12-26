//! The direct link between the member's devices on a phone (`orbiters-link`: iroh, no relay): with My devices, while the
//! app is in front. The other devices' photos and videos come over it ([`super::media`]).
//!
//! A phone is a READER: it holds nothing the others ask for. It answers their question about its index with an empty one
//! (they would ask again and again otherwise), for as long as it lately verified who the member's devices are, and no
//! file leaves it. A file's bytes, thumbnails included, come only over a direct path (`PeerPath::Direct`): with none,
//! nothing is fetched and the device's line says why. Nothing goes through Orbiters or any relay.

use super::media::{self, Media};
use super::{clean_name, Actor};
use orbiters_core::locks::{Locked as _, RwLocked as _};
use orbiters_link::{Background, BlobSource, Config, Handlers, NetworkCost, PeerPath, Peers, Signalling};
use orbiters_pictures::client;
use orbiters_pictures::db::Db;
use orbiters_pictures::holder::{Holder, Slot, Thumbnailer};
use orbiters_pictures::Kind;
use orbiters_sync::engine::Engine;
use orbiters_sync::DeviceId;
use serde_json::json;
use std::collections::{BTreeMap, HashMap};
use std::net::{IpAddr, Ipv4Addr};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

/// How long after the member's devices were last verified this phone still answers them (the desktop's `SERVE_GRACE`).
const SERVE_GRACE: Duration = Duration::from_secs(360);
const DIAL_TTL_MS: u64 = 10 * 60 * 1000;
/// Files fetched at once: the thumbnails on screen, what the person looks at and what they keep.
const DOWNLOADS: usize = 4;
/// How long the link looks for a device before it is said not to answer.
const LOOKING: Duration = Duration::from_secs(12);

type Records = Arc<Mutex<Vec<(orbiters_link::DeviceId, Vec<u8>, u64)>>>;

struct Roster {
    ids: RwLock<Vec<orbiters_link::DeviceId>>,
    lan_key: RwLock<Option<[u8; 32]>>,
}

impl Peers for Roster {
    fn approved(&self) -> Vec<orbiters_link::DeviceId> {
        self.ids.read_locked().clone()
    }
    fn lan_key(&self) -> Option<[u8; 32]> {
        *self.lan_key.read_locked()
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
        self.asks.locked().push(Ask::Publish(payload.to_vec()));
        (self.asked)();
        Ok(())
    }
    fn read_all(&self) -> Result<Vec<(orbiters_link::DeviceId, Vec<u8>, u64)>, String> {
        Ok(self.records.locked().clone())
    }
    fn ask_to_dial(&self, to: orbiters_link::DeviceId, alpn: &'static [u8]) -> Result<(), String> {
        self.asks.locked().push(Ask::Dial(*to.as_bytes(), orbiters_link::wire::alpn_code(alpn)));
        (self.asked)();
        Ok(())
    }
}

struct Cost(Arc<dyn super::Host>, Arc<AtomicBool>);

impl NetworkCost for Cost {
    /// Mobile data the person allows is not saved.
    fn metered(&self) -> bool {
        !self.1.load(Ordering::SeqCst) && self.0.metered()
    }
}

fn link_id(d: &DeviceId) -> Option<orbiters_link::DeviceId> {
    orbiters_link::DeviceId::from_bytes(d.as_bytes()).ok()
}

/// How a device is reached, in words, and whether files can come from it now. Not reached: why, as far as the phone can
/// tell. `record`: the addresses it last published; `mine`: this phone's on the local network; `looked`: how long the link
/// has looked for it.
pub fn path_words(p: Option<&PeerPath>, record: Option<&[IpAddr]>, mine: &[Ipv4Addr], looked: Duration) -> (&'static str, bool) {
    match p {
        Some(PeerPath::Direct { lan: true, .. }) => return ("Connected, on your network", true),
        Some(PeerPath::Direct { lan: false, .. }) => return ("Connected, over the internet", true),
        _ => {}
    }
    // The same network, as homes number them: the first three numbers of the address are the same. A test run's own machine too.
    let near = |theirs: &[IpAddr]| {
        theirs.iter().any(|t| match t {
            IpAddr::V4(t) => t.is_loopback() || mine.iter().any(|m| m.octets()[..3] == t.octets()[..3]),
            IpAddr::V6(_) => false,
        })
    };
    let why = match record {
        _ if mine.is_empty() => "This phone is not on Wi-Fi",
        _ if looked < LOOKING => "Looking for it",
        None => "N4N0 has not been open on it lately",
        Some(theirs) if near(theirs) => "Probably off or asleep, or N4N0 is closed on it",
        Some(_) => "You are away from it: it is on another network",
    };
    (why, false)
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
    started: Instant,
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
    fn start(host: &Arc<dyn super::Host>, engine: &Engine, mobile_data: Arc<AtomicBool>, asked: Arc<dyn Fn() + Send + Sync>) -> Result<Side, String> {
        let cache = media_dirs(&**host, engine).cache;
        let key = engine.key().to_bytes();
        let mut config = Config::new(*key, cache.join("blobs"));
        config.app_version = format!("{} {}", orbiters_core::app_version(), host.platform());
        // No relay (the crate's default, said again: a phone never uses one), no router mapping, and the system's rule for
        // looking on the local network.
        config.relay = orbiters_link::RelayPolicy::Off;
        config.port_mapping = false;
        config.lan_discovery = host.lan_discovery();
        // Tests, and a test run of the app: nothing listens on the network, so no computer asks its person about it.
        if cfg!(test) || orbiters_core::osc::no_network_listening() {
            config.bind = orbiters_link::Bind::Loopback;
            config.inbound = Arc::new(|_| orbiters_link::Inbound::Allowed);
            config.lan_discovery = false;
        }
        config.limits.downloads = DOWNLOADS;
        let phone = host.clone();
        config.free_space = Arc::new(move |d| phone.free_space(d));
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
        let bg = Background::start(config, roster.clone(), mail, source, Arc::new(Cost(host.clone(), mobile_data)), handlers).map_err(|e| {
            holder.stop();
            format!("The direct link could not start: {e}")
        })?;
        Ok(Side { bg: Arc::new(bg), roster, records, asks, epoch: None, dials_done: HashMap::new(), reached_at: None, names: BTreeMap::new(), started: Instant::now(), slot, holder })
    }

    /// How `d` is reached, in words, and whether directly.
    pub fn line(&self, d: &DeviceId) -> (Option<String>, bool) {
        let mine: Vec<Ipv4Addr> = orbiters_core::osc::lan_addresses().into_iter().map(|a| a.1).collect();
        let (words, direct) = self.words_of(d, &mine);
        (Some(words.to_string()), direct)
    }

    fn words_of(&self, d: &DeviceId, mine: &[Ipv4Addr]) -> (&'static str, bool) {
        let Some(id) = link_id(d) else { return ("Not reachable", false) };
        let record: Option<Vec<IpAddr>> = self.records.locked().iter().filter(|r| r.0 == id).max_by_key(|r| r.2).and_then(|r| orbiters_link::wire::LinkRecord::from_bytes(&r.1)).map(|r| r.direct.iter().map(|a| a.ip()).collect());
        path_words(self.bg.status().borrow().peers.get(&id), record.as_deref(), mine, self.started.elapsed())
    }

    /// The other devices as the media's list shows them: the computers (a phone holds nothing for the others).
    pub(super) fn computers(&self, platforms: &BTreeMap<String, String>) -> Vec<media::Computer> {
        let mine: Vec<Ipv4Addr> = orbiters_core::osc::lan_addresses().into_iter().map(|a| a.1).collect();
        let ids = self.roster.ids.read_locked().clone();
        let mut all: Vec<media::Computer> = ids
            .iter()
            .map(|l| DeviceId::from_bytes(*l.as_bytes()))
            .filter(|d| !matches!(platforms.get(&d.to_string()).map(String::as_str), Some("ios" | "android")))
            .map(|d| {
                let id = d.to_string();
                let (line, connected) = self.words_of(&d, &mine);
                media::Computer { name: self.names.get(&id).cloned().filter(|n| !n.is_empty()).unwrap_or_else(|| format!("Device {}", &id[..6.min(id.len())])), id, connected, line: line.into() }
            })
            .collect();
        all.sort_by(|a, b| b.connected.cmp(&a.connected).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
        all
    }

    /// The link in one line.
    pub fn words(&self) -> String {
        let status = self.bg.status().borrow().clone();
        let direct = status.peers.values().filter(|p| matches!(p, PeerPath::Direct { .. })).count();
        match (self.roster.ids.read_locked().len(), direct) {
            (0, _) => "No other device to reach yet".into(),
            (_, 0) => "No device reached directly right now".into(),
            (_, 1) => "1 device reached directly".into(),
            (_, n) => format!("{n} devices reached directly"),
        }
    }
}

/// Where the account's media is on this phone: a folder of its own for each account.
pub(super) fn media_dirs(host: &dyn super::Host, engine: &Engine) -> media::Dirs {
    let (cache, kept) = host.media_dirs();
    let env: String = engine.ctx.env.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let account = format!("{env}-{}", engine.ctx.member);
    media::Dirs { cache: cache.join(&account), kept, ledger: host.dir().join("media").join(&account) }
}

impl Actor {
    /// The link's turn, after the mailbox's: started or stopped as the membership says, then what it asked
    /// of the mailbox, the roster and the others' addresses, calls back asked of this phone, and the pictures' indexes.
    pub(super) fn direct_turn(&mut self, now: u64) {
        let wanted = self.foreground;
        let host = self.host.clone();
        let tx = self.tx.clone();
        let Some(a) = self.account.as_mut() else { return };
        if !a.engine.member() {
            a.direct = None;
            // No longer one of the devices: nothing of the others stays in the cache. What the person kept is theirs.
            if matches!(a.engine.st.status, orbiters_sync::engine::Status::Removed | orbiters_sync::engine::Status::Replaced) {
                a.media = None;
                *self.media.locked() = None;
                let dirs = media_dirs(&*host, &a.engine);
                for d in [&dirs.cache, &dirs.ledger] {
                    if d.exists() {
                        let _ = std::fs::remove_dir_all(d);
                    }
                }
            }
            return;
        }
        let me = a.engine.id();
        if a.media.is_none() {
            let others: Vec<[u8; 32]> = a.engine.roster().iter().filter(|d| **d != me).map(|d| *d.as_bytes()).collect();
            let phone = media::Phone {
                metered: {
                    let (h, allowed) = (host.clone(), self.mobile_data.clone());
                    Box::new(move || !allowed.load(Ordering::SeqCst) && h.metered())
                },
                free: {
                    let h = host.clone();
                    Box::new(move |d: &Path| h.free_space(d))
                },
                changed: {
                    let h = host.clone();
                    Box::new(move || h.media_changed())
                },
            };
            match Media::open(media_dirs(&*host, &a.engine), &a.engine.key().to_bytes(), &others, host.media_limits(), phone) {
                Ok(m) => {
                    let m = Arc::new(m);
                    a.media = Some(m.clone());
                    *self.media.locked() = Some(m);
                }
                Err(e) => eprintln!("devices: the list of the computers' photos and videos could not be opened ({e})"),
            }
        }
        if !wanted {
            a.direct = None;
            return;
        }
        if a.direct.is_none() {
            let asked: Arc<dyn Fn() + Send + Sync> = {
                let tx = Mutex::new(tx);
                Arc::new(move || drop(tx.locked().send(super::Msg::Link)))
            };
            match Side::start(&host, &a.engine, self.mobile_data.clone(), asked) {
                Ok(side) => {
                    if let Some(m) = &a.media {
                        m.set_link(Some(side.bg.clone()));
                    }
                    a.direct = Some(side);
                }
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
        // What the link asked of the mailbox.
        let asks: Vec<Ask> = std::mem::take(&mut *side.asks.locked());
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
        let ids: Vec<orbiters_link::DeviceId> = engine.roster().iter().filter(|d| **d != me).filter_map(link_id).collect();
        let epoch = engine.ring().epoch();
        let mut changed = false;
        if *side.roster.ids.read_locked() != ids || side.epoch != epoch {
            *side.roster.ids.write_locked() = ids;
            *side.roster.lan_key.write_locked() = epoch.and_then(|e| engine.ring().get(e)).map(|k| orbiters_link::lan_key_from(k.bytes()));
            side.epoch = epoch;
            side.bg.peers_changed();
            changed = true;
        }
        let records: Vec<_> = orbiters_sync::link::read_all(engine).into_iter().filter_map(|(d, p, at)| Some((link_id(&d)?, p, at))).collect();
        if *side.records.locked() != records {
            *side.records.locked() = records;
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
        let about: Vec<(String, String, String)> = engine
            .st
            .slots
            .iter()
            .filter(|(k, _)| k.starts_with("device/"))
            .filter_map(|(_, s)| {
                let r = s.record.as_ref().filter(|r| !r.deleted)?;
                (s.writer.map(|w| w.to_string()).as_deref() == Some(r.source.as_str())).then(|| (r.source.clone(), clean_name(r.body["name"].as_str().unwrap_or("")), r.body["platform"].as_str().unwrap_or("").to_string()))
            })
            .collect();
        side.names = about.iter().map(|(id, name, _)| (id.clone(), name.clone())).collect();
        let platforms: BTreeMap<String, String> = about.into_iter().map(|(id, _, platform)| (id, platform)).collect();
        // The others' lists, read when their pointer in the mailbox is ahead, from a device reached directly.
        let Some(m) = a.media.clone() else { return };
        let others: Vec<[u8; 32]> = roster.iter().filter(|d| **d != me).map(|d| *d.as_bytes()).collect();
        m.set_others(&others);
        m.set_computers(side.computers(&platforms));
        if m.is_reading() {
            return;
        }
        let prefix = format!("{}/", orbiters_pictures::wire::POINTER_KIND);
        let status = side.bg.status().borrow().clone();
        let remote = m.remote();
        let mut behind = Vec::new();
        for peer in roster.iter().filter(|d| **d != me) {
            let id = peer.to_string();
            let Some(slot) = engine.st.slots.iter().filter(|(k, _)| k.starts_with(&prefix)).map(|(_, s)| s).find(|s| s.record.as_ref().is_some_and(|r| r.source == id)) else { continue };
            let Some(r) = slot.record.as_ref().filter(|r| !r.deleted && slot.writer == Some(*peer)) else { continue };
            let (Some(g), Some(n)) = (r.body["g"].as_u64(), r.body["n"].as_u64()) else { continue };
            let Some(lid) = link_id(peer) else { continue };
            if remote.locked().behind(peer.as_bytes(), g, n) && matches!(status.peers.get(&lid), Some(PeerPath::Direct { .. })) {
                behind.push(lid);
            }
        }
        if behind.is_empty() {
            return;
        }
        m.set_reading(true);
        let (bg, media) = (side.bg.clone(), Arc::downgrade(&m));
        let _ = std::thread::Builder::new().name("devices-index".into()).spawn(move || {
            for lid in behind {
                if let Err(e) = bg.block_on(|l| client::read_index(l, lid, &remote, 100)) {
                    eprintln!("devices: a computer's list was not read ({e})");
                }
            }
            drop(bg);
            if let Some(m) = media.upgrade() {
                m.set_reading(false);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_that_is_not_reached_says_why() {
        let long = Duration::from_secs(60);
        let home: &[Ipv4Addr] = &["192.168.1.7".parse().unwrap()];
        let desk: &[IpAddr] = &["fe80::1".parse().unwrap(), "192.168.1.20".parse().unwrap()];
        let direct = PeerPath::Direct { rtt_ms: 3, lan: true };
        assert_eq!(path_words(Some(&direct), None, &[], Duration::ZERO), ("Connected, on your network", true));
        assert_eq!(path_words(Some(&PeerPath::Direct { rtt_ms: 30, lan: false }), None, home, long), ("Connected, over the internet", true));
        // A relayed path is not a path for files, whatever relay there may be.
        for p in [Some(&PeerPath::Relayed { rtt_ms: 30 }), Some(&PeerPath::Unreachable), Some(&PeerPath::Offline), None] {
            assert_eq!(path_words(p, Some(desk), home, long), ("Probably off or asleep, or N4N0 is closed on it", false));
        }
        assert_eq!(path_words(None, Some(desk), &["10.0.0.4".parse().unwrap()], long).0, "You are away from it: it is on another network");
        assert_eq!(path_words(None, Some(desk), &[], long).0, "This phone is not on Wi-Fi");
        assert_eq!(path_words(None, Some(desk), home, Duration::from_secs(2)).0, "Looking for it");
        assert_eq!(path_words(None, None, home, long).0, "N4N0 has not been open on it lately");
    }
}
