//! `n4n0-devices-peer`: a headless test device for My devices, for developers only (never in the installer: xtask's `dist`
//! ships its own list of programs). It runs the REAL crates as one device of a throwaway test account against a test server:
//! `orbiters-sync`'s engine (log, keys, pairing, mailbox), `orbiters-link`'s iroh endpoint (no relay) and `orbiters-pictures`'
//! index, thumbnails and originals; its state is sealed by this computer's key store (`orbiters_core::keystore`). It prints
//! what it sees as JSON lines, and is driven by commands dropped in its folder (`ctl`), so that a script on another computer
//! can drive it over SSH.
//!
//! ```text
//! n4n0-devices-peer keystore --dir D [--store auto|file|memory|keychain|secret-service|dpapi] [--keychain F --keychain-password-file P]
//! n4n0-devices-peer run --dir D --server http://127.0.0.1:PORT --token-file T --env development --member N --name NAME
//!                       [--store ...] [--link] [--bind network|loopback|loopback4] [--inbound unknown|allowed|blocked] [--pictures FOLDER]
//!                       [--rate BYTES]   (what it sends a second at most: a slow computer, for a transfer to cut)
//! n4n0-devices-peer ctl --dir D [--wait SECONDS] <command words>
//! ```
//!
//! Commands (`ctl`): status, devices, first, genesis CODE, reset-code, reset CODE, answer-reset yes|no, join, offers,
//! compare SID, pairings, same SID, add SID, dismiss BOOP, alert NAME, alert-stop SOURCE, invite NAME [MESSAGE], invite-hide ID, items KIND, remove DEVICE, leave,
//! pictures, thumb ID, keep ID, link, quit. Nothing here talks to VRChat, and nothing of it is in the app.
// i18n: not shown (a developer's tool: every text here is its console output)

use orbiters_core::keystore::{self, FileHolder, KeyStore, Keyed, MemoryHolder};
use orbiters_link::{Background, BlobSource, Bind, Config, Handlers, Inbound, NetworkCost, PeerPath, Peers, Signalling};
use orbiters_pictures::db::Db;
use orbiters_pictures::hashes::{Found, Hashes};
use orbiters_pictures::holder::{Holder, Slot, Thumbnailer};
use orbiters_pictures::remote::RemoteStore;
use orbiters_pictures::Kind;
use orbiters_sync::engine::{Engine, State};
use orbiters_sync::keys::DeviceKey;
use orbiters_sync::log::Ctx;
use orbiters_sync::remote::{Remote, Transport};
use orbiters_sync::server::{Fail, GrantOp};
use orbiters_sync::DeviceId;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

const DAY_MS: u64 = 24 * 3600 * 1000;
/// The commands `ctl` knows (only these names are ever written to the events).
const VERBS: [&str; 26] = ["status", "invite", "invite-hide", "devices", "first", "genesis", "reset-code", "reset", "answer-reset", "join", "offers", "compare", "pairings", "same", "add", "dismiss", "alert", "alert-stop", "items", "remove", "leave", "pictures", "thumb", "keep", "link", "quit"];
const LONG_TTL: u64 = 29 * DAY_MS;
const DIAL_TTL_MS: u64 = 10 * 60 * 1000;
const POINTER_TTL_MS: u64 = 7 * DAY_MS;
const LABEL: &[u8] = b"orbiters-devices-peer";
/// How long pictures are served after the last verification of the member's devices (the desktop's `SERVE_GRACE`).
const SERVE_GRACE: Duration = Duration::from_secs(360);

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (sub, opts, words) = parse(&args);
    let done = match sub.as_str() {
        "keystore" => keystore_check(&opts),
        "run" => run(&opts),
        "ctl" => ctl(&opts, &words),
        _ => Err(anyhow::anyhow!("usage: n4n0-devices-peer keystore|run|ctl … (see the source's first lines)")),
    };
    if let Err(e) = done {
        eprintln!("{e:#}");
        std::process::exit(1);
    }
}

type Opts = HashMap<String, String>;

/// `--name value` pairs (a flag alone is "true") and the other words, in order.
fn parse(args: &[String]) -> (String, Opts, Vec<String>) {
    let mut opts = Opts::new();
    let mut words = Vec::new();
    let mut i = 1;
    while i < args.len() {
        if let Some(name) = args[i].strip_prefix("--") {
            let flag = matches!(name, "link" | "keep" | "manual" | "app-thumbs");
            if flag || i + 1 >= args.len() {
                opts.insert(name.to_string(), "true".into());
                i += 1;
            } else {
                opts.insert(name.to_string(), args[i + 1].clone());
                i += 2;
            }
        } else {
            words.push(args[i].clone());
            i += 1;
        }
    }
    (args.first().cloned().unwrap_or_default(), opts, words)
}

fn opt<'a>(opts: &'a Opts, name: &str) -> anyhow::Result<&'a str> {
    opts.get(name).map(String::as_str).ok_or_else(|| anyhow::anyhow!("--{name} is needed"))
}

fn unix_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// One event, as a JSON line on the console and in `<dir>/events.jsonl`.
fn say(dir: &Path, what: &str, mut v: Value) {
    if let Some(o) = v.as_object_mut() {
        o.insert("at".into(), json!(unix_ms()));
        o.insert("event".into(), json!(what));
    }
    let line = v.to_string();
    println!("{line}");
    let _ = std::io::stdout().flush();
    // Only this user reads it (review K07); and nothing secret is ever said (proofs, codes, bodies: see the callers).
    let mut o = std::fs::OpenOptions::new();
    o.create(true).append(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    if let Ok(mut f) = o.open(dir.join("events.jsonl")) {
        let _ = writeln!(f, "{line}");
    }
}

// ---- The key store --------------------------------------------------------------------------------------------------------

/// The store asked for (`auto`: this system's for My devices, as the app chooses it).
fn store_of(opts: &Opts, dir: &Path) -> anyhow::Result<Arc<dyn KeyStore>> {
    let tag = blake3::hash(dir.to_string_lossy().as_bytes()).to_hex()[..12].to_string();
    let _ = &tag;
    Ok(match opts.get("store").map(String::as_str).unwrap_or("auto") {
        "auto" => keystore::for_devices(dir)?,
        // The same first-key lock as the app's stores (review H2 K05).
        "file" => Arc::new(Keyed::new(FileHolder { path: dir.join(keystore::KEY_FILE) }).locked_by(dir.join(".devices-key.lock"))),
        "memory" => Arc::new(Keyed::new(MemoryHolder::default())),
        #[cfg(windows)]
        "dpapi" => Arc::new(keystore::Dpapi),
        #[cfg(target_os = "macos")]
        "keychain" => Arc::new(Keyed::new(keychain(opts, &tag)).locked_by(dir.join(".devices-key.lock"))),
        #[cfg(target_os = "linux")]
        "secret-service" => Arc::new(Keyed::new(secret_service(&tag)).locked_by(dir.join(".devices-key.lock"))),
        other => anyhow::bail!("no store {other} here"),
    })
}

#[cfg(target_os = "macos")]
fn keychain(opts: &Opts, tag: &str) -> keystore::KeychainHolder {
    keystore::KeychainHolder {
        service: "Orbiters - N4N0 test peer".into(),
        account: format!("devices key {tag}"),
        // The throwaway keychain's password from a file (never on the command line, which `ps` shows).
        file: opts.get("keychain").map(|k| {
            let password = opts.get("keychain-password-file").and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
            (PathBuf::from(k), password.trim().to_string())
        }),
    }
}

#[cfg(target_os = "linux")]
fn secret_service(tag: &str) -> keystore::SecretServiceHolder {
    keystore::SecretServiceHolder {
        attributes: vec![("application".into(), "cc.orbiters.n4n0.test-peer".into()), ("folder".into(), tag.to_string())],
        label: "Orbiters - N4N0 test peer".into(),
        may_prompt: false,
    }
}

/// One real round trip through the chosen store, then a second instance (a new run) opening what the first sealed, then the
/// throwaway key removed (unless `--keep`). Always in a NEW folder of its own under `--dir` (review K08): it never uses, nor
/// removes, a key that was there before it.
fn keystore_check(opts: &Opts) -> anyhow::Result<()> {
    let parent = PathBuf::from(opt(opts, "dir")?);
    std::fs::create_dir_all(&parent)?;
    let dir = parent.join(format!("check-{}", &blake3::hash(format!("{}-{}", unix_ms(), std::process::id()).as_bytes()).to_hex()[..12]));
    // Fails if it is there: never someone else's. Its random name is also the tag of a Keychain or Secret Service test item.
    std::fs::create_dir(&dir)?;
    let first = store_of(opts, &dir)?;
    let kind = first.kind();
    keystore::round_trip(&*first).map_err(anyhow::Error::msg)?;
    let sealed = first.seal(b"kept across runs", b"peer")?;
    drop(first);
    let second = store_of(opts, &dir)?;
    anyhow::ensure!(second.open(&sealed, b"peer")? == b"kept across runs", "a second run opened something else");
    // The sealed file path: the format the app's files use.
    let file = dir.join("round-trip.bin");
    let written = keystore::write(&*second, &file, &json!({ "secret": "test" }), b"peer", None)?;
    let (back, seen): (Value, _) = keystore::read(&*second, &file, b"peer")?.ok_or_else(|| anyhow::anyhow!("nothing read back"))?;
    anyhow::ensure!(seen == written, "read back another version");
    anyhow::ensure!(back["secret"] == "test", "read back something else");
    let head = std::fs::read(&file)?;
    let first_line = match head.iter().position(|b| *b == b'\n') {
        Some(end) if head.starts_with(b"Orbiters") => String::from_utf8_lossy(&head[..end]).to_string(),
        _ => "(a DPAPI blob, as the app's Windows files)".to_string(),
    };
    keystore::remove(&file, seen)?;
    let removed = if opts.contains_key("keep") { false } else { remove_key(opts, &dir, kind)? };
    if removed {
        let _ = std::fs::remove_dir_all(&dir);
    }
    println!("{}", json!({ "keystore": kind.name(), "round_trip": "ok", "second_run_opens": true, "file_header": first_line, "throwaway_key_removed": removed }));
    Ok(())
}

fn remove_key(opts: &Opts, dir: &Path, kind: keystore::Kind) -> anyhow::Result<bool> {
    use keystore::KeyHolder as _;
    let tag = blake3::hash(dir.to_string_lossy().as_bytes()).to_hex()[..12].to_string();
    let _ = (opts, &tag);
    match kind {
        keystore::Kind::File => FileHolder { path: dir.join(keystore::KEY_FILE) }.delete()?,
        #[cfg(target_os = "macos")]
        keystore::Kind::Keychain if opts.get("store").map(String::as_str) == Some("keychain") => keychain(opts, &tag).delete()?,
        #[cfg(target_os = "linux")]
        keystore::Kind::SecretService if opts.get("store").map(String::as_str) == Some("secret-service") => secret_service(&tag).delete()?,
        _ => return Ok(false),
    }
    let _ = std::fs::remove_file(dir.join(keystore::STORE_FILE));
    Ok(true)
}

// ---- The device's file ----------------------------------------------------------------------------------------------------

#[derive(Serialize, Deserialize)]
struct Kept {
    key: String,
    env: String,
    member: u64,
    state: State,
}

/// Written only over the version this peer read or wrote (as the app's own files).
fn write_kept(store: &dyn KeyStore, path: &Path, key: &DeviceKey, ctx: &Ctx, st: &State, seen: &Mutex<Option<keystore::Seen>>) -> anyhow::Result<()> {
    let kept = Kept { key: orbiters_sync::ids::b64u(key.to_bytes().as_ref()), env: ctx.env.clone(), member: ctx.member, state: st.clone() };
    let mut version = seen.lock().unwrap();
    *version = Some(keystore::write(store, path, &kept, LABEL, *version)?);
    Ok(())
}

// ---- HTTP to the test server ----------------------------------------------------------------------------------------------

struct Http {
    base: String,
    token: String,
    agent: ureq::Agent,
}

impl Transport for Http {
    fn call(&self, method: &str, path: &str, headers: &[(&str, &str)], body: Option<&[u8]>) -> anyhow::Result<(u16, Vec<u8>)> {
        let mut request = ureq::http::Request::builder().method(method).uri(format!("{}{path}", self.base)).header("Authorization", format!("Bearer {}", self.token));
        for (k, v) in headers {
            request = request.header(*k, *v);
        }
        let mut response = self.agent.run(request.body(body.map(<[u8]>::to_vec).unwrap_or_default())?)?;
        let status = response.status().as_u16();
        let bytes = response.body_mut().with_config().limit(4 << 20).read_to_vec()?;
        Ok((status, bytes))
    }
}

fn http(server: &str, token: &str) -> Http {
    // The token file is the one given for this server (`--server`): that is the credential's origin, and the client
    // refuses to send it anywhere else, as every client of the app does (`orbiters_core::origin`).
    orbiters_core::origin::issued(token, server);
    let config = ureq::Agent::config_builder()
        .middleware(orbiters_core::origin::guard)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(20)))
        .user_agent(format!("orbiters-devices-peer/{} (test device)", orbiters_version::get()))
        .build();
    Http { base: format!("{}/n4n0/devices", server.trim_end_matches('/')), token: token.trim().to_string(), agent: config.into() }
}

// ---- The link ---------------------------------------------------------------------------------------------------------------

/// The others' link records, as the mailbox last gave them.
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

enum Ask {
    Publish(Vec<u8>),
    Dial([u8; 32], u8),
}

struct Mail {
    records: Records,
    asks: Arc<Mutex<Vec<Ask>>>,
}

impl Signalling for Mail {
    fn publish(&self, payload: &[u8]) -> Result<(), String> {
        self.asks.lock().unwrap().push(Ask::Publish(payload.to_vec()));
        Ok(())
    }
    fn read_all(&self) -> Result<Vec<(orbiters_link::DeviceId, Vec<u8>, u64)>, String> {
        Ok(self.records.lock().unwrap().clone())
    }
    fn ask_to_dial(&self, to: orbiters_link::DeviceId, alpn: &'static [u8]) -> Result<(), String> {
        self.asks.lock().unwrap().push(Ask::Dial(*to.as_bytes(), orbiters_link::wire::alpn_code(alpn)));
        Ok(())
    }
}

struct Unmetered;

impl NetworkCost for Unmetered {
    fn metered(&self) -> bool {
        false
    }
}

/// Thumbnails of the test peer: the picture itself when it is small, else a stand-in (a JPEG's first bytes and the
/// picture's hash) that nobody decodes.
struct StandInThumbs;

impl Thumbnailer for StandInThumbs {
    fn thumbnail(&self, path: &Path, _kind: Kind) -> Option<Vec<u8>> {
        let bytes = if path.is_dir() { std::fs::read(path.join("manifest.json")).ok()? } else { std::fs::read(path).ok()? };
        // A small picture is its own thumbnail: something a phone's test can really show.
        if bytes.len() <= 200 * 1024 {
            return Some(bytes);
        }
        let mut out = vec![0xFF, 0xD8, 0xFF, 0xE0];
        out.extend_from_slice(b"test-peer thumbnail of ");
        out.extend_from_slice(blake3::hash(&bytes).as_bytes());
        out.extend_from_slice(&bytes[..bytes.len().min(4096)]);
        Some(out)
    }
}

fn link_id(d: &DeviceId) -> Option<orbiters_link::DeviceId> {
    orbiters_link::DeviceId::from_bytes(d.as_bytes()).ok()
}

struct LinkSide {
    history: orbiters_records::Exchange,
    bg: Arc<Background>,
    roster: Arc<Roster>,
    records: Records,
    asks: Arc<Mutex<Vec<Ask>>>,
    slot: Slot,
    epoch: Option<u32>,
    dials_done: HashMap<String, u64>,
    shown: String,
}

// ---- The pictures -------------------------------------------------------------------------------------------------------------

struct PicturesSide {
    folder: PathBuf,
    holder: Arc<Holder>,
    hashes: Hashes,
    remote: Mutex<RemoteStore>,
    staging: Arc<Db>,
    scanned_at: Option<Instant>,
    seen_files: usize,
}

// ---- The device -------------------------------------------------------------------------------------------------------------

struct Peer {
    dir: PathBuf,
    name: String,
    engine: Engine,
    remote: Remote<Http>,
    opts: Opts,
    link: Option<LinkSide>,
    pictures: Option<PicturesSide>,
    verified: Option<Instant>,
    last: BTreeMap<String, String>,
    offers: Vec<orbiters_sync::pairing::Session>,
}

fn run(opts: &Opts) -> anyhow::Result<()> {
    let dir = PathBuf::from(opt(opts, "dir")?);
    std::fs::create_dir_all(dir.join("ctl"))?;
    // The folder holds the answers to `ctl` (comparison codes among them): this user's only.
    #[cfg(unix)]
    for d in [dir.clone(), dir.join("ctl")] {
        std::fs::set_permissions(&d, <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o700))?;
    }
    let store = store_of(opts, &dir)?;
    let token = std::fs::read_to_string(opt(opts, "token-file")?)?;
    let ctx = Ctx { env: opt(opts, "env")?.to_string(), member: opt(opts, "member")?.parse()? };
    let name = opt(opts, "name")?.to_string();
    // Named as the app's devices files (`devices-v2-*.bin`): the Linux store choice reads their first line (review K04).
    let file = dir.join("devices-v2-peer.bin");
    let kept: Option<(Kept, keystore::Seen)> = keystore::read(&*store, &file, LABEL)?;
    let seen = Arc::new(Mutex::new(kept.as_ref().map(|k| k.1)));
    let (key, state) = match kept.map(|k| k.0) {
        Some(k) => {
            anyhow::ensure!(k.env == ctx.env && k.member == ctx.member, "this folder is another account's");
            let bytes = zeroize::Zeroizing::new(orbiters_sync::ids::from_b64u(&k.key).map_err(|_| anyhow::anyhow!("no key"))?);
            let secret = zeroize::Zeroizing::new(<[u8; 32]>::try_from(bytes.as_slice())?);
            (DeviceKey::from_bytes(&secret), k.state)
        }
        None => (DeviceKey::generate(), State::default()),
    };
    // Kept at once: the key exists before anything is sent with it.
    write_kept(&*store, &file, &key, &ctx, &state, &seen)?;
    say(&dir, "started", json!({ "device": key.id().to_string(), "name": name, "store": store.kind().name(), "version": orbiters_version::get() }));
    let remote = Remote::new(http(opt(opts, "server")?, &token), DeviceKey::from_bytes(&key.to_bytes())).named(&name);
    let mut engine = Engine::new(ctx.clone(), DeviceKey::from_bytes(&key.to_bytes()), state);
    {
        let (store, file, key, ctx) = (store.clone(), file.clone(), DeviceKey::from_bytes(&key.to_bytes()), ctx.clone());
        engine.set_journal(move |st: &State| write_kept(&*store, &file, &key, &ctx, st, &seen).map_err(|_| Fail::Stopped));
    }
    let mut peer = Peer { dir: dir.clone(), name, engine, remote, opts: opts.clone(), link: None, pictures: None, verified: None, last: BTreeMap::new(), offers: Vec::new() };
    let mut next_turn = Instant::now();
    loop {
        for (n, words) in commands(&dir) {
            let answer = peer.command(&words).unwrap_or_else(|e| json!({ "error": format!("{e:#}") }));
            let quit = words.first().map(String::as_str) == Some("quit");
            // Whole or not at all: `ctl` never reads half of a long answer.
            // Made new, never through a link or over anything (review H2 K06).
            let _ = orbiters_core::keystore::files::write_new(&dir.join("ctl").join(format!("{n}.out")), answer.to_string().as_bytes());
            // The command's name and whether it worked, nothing more (review K07): no emailed proof, no comparison code, no body.
            // Only a known command's name (review H2 K07): anything else typed there is never kept.
            let verb = words.first().map(String::as_str).filter(|w| VERBS.contains(w)).unwrap_or("unknown");
            say(&dir, "command", json!({ "command": verb, "ok": answer.get("error").is_none() }));
            if quit {
                drop(peer.pictures.take());
                drop(peer.link.take());
                return Ok(());
            }
            next_turn = Instant::now();
        }
        if Instant::now() >= next_turn {
            peer.turn();
            next_turn = Instant::now() + Duration::from_secs(3);
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// The commands waiting in `<dir>/ctl` (`<n>.cmd`, one line of words), oldest first; each taken once.
fn commands(dir: &Path) -> Vec<(String, Vec<String>)> {
    let ctl = dir.join("ctl");
    let mut found: Vec<(String, PathBuf)> = std::fs::read_dir(&ctl)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let n = p.file_name()?.to_str()?.strip_suffix(".cmd")?.to_string();
            Some((n, p))
        })
        .collect();
    found.sort();
    found
        .into_iter()
        .filter_map(|(n, p)| {
            let text = std::fs::read_to_string(&p).ok()?;
            std::fs::remove_file(&p).ok()?;
            Some((n, text.split_whitespace().map(str::to_string).collect()))
        })
        .collect()
}

/// Drops a command for the running peer and waits for its answer.
fn ctl(opts: &Opts, words: &[String]) -> anyhow::Result<()> {
    let dir = PathBuf::from(opt(opts, "dir")?);
    let n = format!("{:015}-{}", unix_ms(), std::process::id());
    let ctl = dir.join("ctl");
    let tmp = ctl.join(format!("{n}.tmp"));
    orbiters_core::keystore::files::write_new(&tmp, words.join(" ").as_bytes())?;
    orbiters_core::keystore::files::rename_new(&tmp, &ctl.join(format!("{n}.cmd")))?;
    let wait: u64 = opts.get("wait").and_then(|w| w.parse().ok()).unwrap_or(120);
    let out = ctl.join(format!("{n}.out"));
    let until = Instant::now() + Duration::from_secs(wait);
    while Instant::now() < until {
        if let Ok(text) = std::fs::read_to_string(&out) {
            let _ = std::fs::remove_file(&out);
            println!("{text}");
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    anyhow::bail!("no answer within {wait} s")
}

fn short(id: &str) -> String {
    id.chars().take(8).collect()
}

fn fail(f: Fail) -> anyhow::Error {
    anyhow::anyhow!("{f}")
}

impl Peer {
    fn me(&self) -> DeviceId {
        self.engine.id()
    }

    /// Says `what` when its text changed since it was last said.
    fn tell(&mut self, what: &str, v: Value) {
        let text = v.to_string();
        if self.last.get(what) != Some(&text) {
            self.last.insert(what.to_string(), text);
            say(&self.dir, what, v);
        }
    }

    fn names(&self) -> HashMap<String, String> {
        self.engine
            .st
            .slots
            .iter()
            .filter(|(k, _)| k.starts_with("device/"))
            .filter_map(|(_, s)| {
                let r = s.record.as_ref().filter(|r| !r.deleted)?;
                (s.writer.map(|w| w.to_string()).as_deref() == Some(r.source.as_str())).then(|| (r.source.clone(), r.body["name"].as_str().unwrap_or("").to_string()))
            })
            .collect()
    }

    fn devices(&self) -> Value {
        let names = self.names();
        let me = self.me();
        let status = self.link.as_ref().map(|l| l.bg.status().borrow().clone());
        let devices: Vec<Value> = self
            .engine
            .roster()
            .iter()
            .map(|d| {
                let id = d.to_string();
                let path = link_id(d).and_then(|l| status.as_ref().and_then(|s| s.peers.get(&l).cloned()));
                let outbound_only = link_id(d).is_some_and(|l| status.as_ref().is_some_and(|s| s.outbound_only_peers.contains(&l)));
                json!({ "id": short(&id), "name": names.get(&id).cloned().unwrap_or_default(), "me": *d == me, "path": path.map(|p| path_text(&p)), "calls_out_only": outbound_only })
            })
            .collect();
        json!({ "status": format!("{:?}", self.engine.st.status), "epoch": self.engine.ring().epoch(), "devices": devices, "inbound": status.map(|s| format!("{:?}", s.inbound)) })
    }

    fn status(&self) -> Value {
        let pairings: Vec<Value> = self.engine.st.pairings.iter().map(|p| json!({ "role": format!("{:?}", p.role), "sid": orbiters_sync::ids::b64u(&p.sid), "with": p.name, "code": p.code(), "pressed": p.pressed, "done": p.done, "broken": p.broken })).collect();
        json!({
            "device": short(&self.me().to_string()),
            "devices": self.devices(),
            "log_exists": self.engine.st.log_exists,
            "outbox": self.engine.st.outbox.len(),
            "parked": self.engine.parked().iter().map(|(p, why)| json!({ "kind": p.kind, "why": why })).collect::<Vec<_>>(),
            "cloned": self.engine.cloned(),
            "pairings": pairings,
            "offers": self.offers.iter().map(|s| json!({ "sid": orbiters_sync::ids::b64u(&s.id), "name": s.name, "platform": s.platform })).collect::<Vec<_>>(),
            "pending_reset": self.engine.st.pending_reset.as_ref().map(|r| json!({ "by": short(&r.by.to_string()), "name": r.name, "effective_at": r.effective_at })),
        })
    }

    fn sid(&self, text: &str) -> anyhow::Result<[u8; 16]> {
        let bytes = orbiters_sync::ids::from_b64u(text).map_err(|_| anyhow::anyhow!("not a session id"))?;
        Ok(<[u8; 16]>::try_from(bytes.as_slice())?)
    }

    fn pairing_code(&self, sid: &[u8; 16]) -> anyhow::Result<String> {
        self.engine.st.pairings.iter().find(|p| &p.sid == sid).and_then(|p| p.code()).ok_or_else(|| anyhow::anyhow!("no code for that pairing yet"))
    }

    fn device_arg(&self, prefix: &str) -> anyhow::Result<DeviceId> {
        let found: Vec<DeviceId> = self.engine.roster().into_iter().filter(|d| d.to_string().starts_with(prefix)).collect();
        anyhow::ensure!(found.len() == 1, "{} devices start so", found.len());
        Ok(found[0])
    }

    fn command(&mut self, words: &[String]) -> anyhow::Result<Value> {
        let now = unix_ms();
        let arg = |i: usize| words.get(i).cloned().ok_or_else(|| anyhow::anyhow!("a word is missing"));
        let r = &mut self.remote;
        let e = &mut self.engine;
        match words.first().map(String::as_str).unwrap_or("") {
            "status" => {}
            "devices" => return Ok(self.devices()),
            "first" => e.request_code(r, GrantOp::Genesis).map_err(fail)?,
            "genesis" => e.genesis(r, GrantOp::Genesis, &arg(1)?, now).map_err(fail)?,
            "reset-code" => e.request_code(r, GrantOp::Reset).map_err(fail)?,
            "reset" => e.genesis(r, GrantOp::Reset, &arg(1)?, now).map_err(fail)?,
            "answer-reset" => {
                let g = e.st.pending_reset.as_ref().map(|p| p.genesis).ok_or_else(|| anyhow::anyhow!("no start over waits"))?;
                e.answer_reset(r, arg(1)? == "yes", &g).map_err(fail)?
            }
            "join" => {
                let name = self.name.clone();
                e.pair_open(r, &name, std::env::consts::OS, now).map_err(fail)?
            }
            "offers" => self.offers = e.offers(r).map_err(fail)?,
            "compare" => {
                let sid = self.sid(&arg(1)?)?;
                self.engine.pair_compare(&mut self.remote, &sid, now).map_err(fail)?
            }
            "same" => {
                let sid = self.sid(&arg(1)?)?;
                let code = self.pairing_code(&sid)?;
                self.engine.pair_same_code(&mut self.remote, &sid, &code).map_err(fail)?
            }
            "add" => {
                let sid = self.sid(&arg(1)?)?;
                let code = self.pairing_code(&sid)?;
                self.engine.pair_add(&mut self.remote, &sid, &code, now).map_err(fail)?
            }
            "pairings" => {}
            "dismiss" => e.write(&Engine::op_id(), "dismissed", &format!("boop:{}", arg(1)?), json!({ "at": now }), false, LONG_TTL, now).map_err(fail)?,
            "alert" => {
                let friend = arg(1)?;
                let source = format!("usr_test|{friend}|{now}");
                e.write(&Engine::op_id(), "alert", &source, json!({ "id": 0, "account": "usr_test", "friend": friend, "name": friend.replace('_', " "), "when": "online", "every": true, "made_at": now, "armed": true }), false, LONG_TTL, now).map_err(fail)?
            }
            // An invite as a computer signed in to VRChat writes it (the desktop's `note_into`), from an invented person.
            "invite" => {
                // `Mira_Vale`: a name of two words in one word of the command.
                let from = arg(1)?.replace('_', " ");
                let id = format!("not_test_{now}");
                let invite = json!({ "id": id, "kind": "Invite", "from_id": "usr_test_sender", "from_name": from, "from_icon": "", "place": { "world_id": "wrld_00000000-0000-0000-0000-000000000000", "world_name": "Test world", "world_picture": "", "instance_id": "1~private", "access": "Invite", "region": "eu" }, "message": words.get(2..).map(|w| w.join(" ")).unwrap_or_default(), "received_at": (e.time(now) / 1000) as i64 });
                e.write(&Engine::op_id(), "invite", &id, json!({ "account": "usr_test", "invite": invite }), false, 3 * DAY_MS, now).map_err(fail)?
            }
            "invite-hide" => e.write(&Engine::op_id(), "invite", &arg(1)?, json!({ "at_vrchat": false, "account": "usr_test" }), true, 3 * DAY_MS, now).map_err(fail)?,
            "alert-stop" => e.write(&Engine::op_id(), "alert", &arg(1)?, json!({}), true, LONG_TTL, now).map_err(fail)?,
            "items" => {
                let kind = arg(1)?;
                let items: Vec<Value> = self.engine.records(&kind).iter().map(|r| json!({ "source": r.source, "deleted": r.deleted, "body": r.body })).collect();
                return Ok(json!({ "kind": kind, "items": items }));
            }
            "remove" => {
                let d = self.device_arg(&arg(1)?)?;
                self.engine.remove(&mut self.remote, &d, now).map_err(fail)?
            }
            "leave" => e.leave(r, now).map_err(fail)?,
            "pictures" => return self.pictures_list(),
            "thumb" => return self.thumb(&arg(1)?),
            "keep" => return self.keep(&arg(1)?),
            "link" => return Ok(json!({ "link": self.link.as_ref().map(|l| format!("{:?}", l.bg.status().borrow().clone())) })),
            "quit" => return Ok(json!({ "quit": true })),
            other => anyhow::bail!("no command {other}"),
        }
        // Whatever it was: sent now, and the state after it.
        let _ = self.engine.flush(&mut self.remote, now);
        Ok(self.status())
    }

    /// One turn, as the app's actor's: the offer, the log and keys, the mailbox, pairings, what waits, the effects; then the link
    /// and the pictures.
    fn turn(&mut self) {
        let now = unix_ms();
        match self.remote.capable() {
            Ok(true) => self.tell("offered", json!({ "offered": true })),
            Ok(false) => return self.tell("offered", json!({ "offered": false })),
            Err(f) => return self.tell("offered", json!({ "offered": null, "why": f.to_string() })),
        }
        let reading = Instant::now();
        let result = (|| -> Result<(), Fail> {
            self.engine.sync(&mut self.remote, now)?;
            if self.opts.contains_key("manual") {
                self.engine.pair_advance(&mut self.remote, now)?;
            } else {
                self.engine.automatic(&mut self.remote, &self.name, std::env::consts::OS, now)?;
            }
            self.engine.flush(&mut self.remote, now)
        })();
        match &result {
            Ok(()) => self.verified = Some(reading),
            Err(f) => self.tell("trouble", json!({ "turn": f.to_string() })),
        }
        if result.is_ok() {
            self.tell("trouble", json!({ "turn": null }));
        }
        if self.engine.ready() {
            let me = self.me().to_string();
            let body = json!({ "name": self.name, "platform": std::env::consts::OS });
            if !self.engine.effective("device", &me).is_some_and(|r| r.body == body) {
                let _ = self.engine.write(&Engine::op_id(), "device", &me, body, false, LONG_TTL, now);
            }
            if let Ok(offers) = self.engine.offers(&mut self.remote) {
                self.offers = offers;
            }
            let _ = self.engine.flush(&mut self.remote, now);
        } else {
            self.offers.clear();
        }
        // What the other devices changed: shown, then acknowledged.
        let effects = self.engine.effects().to_vec();
        for c in &effects {
            say(&self.dir, "change", json!({ "kind": c.kind, "record": c.record.as_ref().map(|r| json!({ "source": r.source, "deleted": r.deleted })) }));
        }
        if !effects.is_empty() {
            let _ = self.engine.ack_effects(effects.len());
        }
        let shown = self.status();
        // Without the comparison codes (they are for the person to compare, and answered to `ctl` only).
        let mut shown = shown;
        if let Some(p) = shown.get_mut("pairings").and_then(Value::as_array_mut) {
            p.iter_mut().filter_map(Value::as_object_mut).for_each(|o| {
                o.remove("code");
            });
        }
        self.tell("state", shown);
        self.link_turn(now);
        self.pictures_turn(now);
    }

    fn link_turn(&mut self, now: u64) {
        if !self.opts.contains_key("link") || !self.engine.member() {
            if self.link.take().is_some() {
                say(&self.dir, "link", json!({ "running": false }));
            }
            self.pictures = None;
            return;
        }
        if self.link.is_none() {
            match self.start_link() {
                Ok(l) => {
                    say(&self.dir, "link", json!({ "running": true, "bind": self.opts.get("bind") }));
                    self.link = Some(l);
                }
                Err(e) => return say(&self.dir, "link", json!({ "running": false, "error": format!("{e:#}") })),
            }
        }
        let engine = &mut self.engine;
        let Some(link) = self.link.as_mut() else { return };
        // What the link asked of the mailbox.
        let asks: Vec<Ask> = std::mem::take(&mut *link.asks.lock().unwrap());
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
        let _ = engine.flush(&mut self.remote, now);
        // The roster, the LAN key, the others' addresses (the desktop's AccountLink::turn).
        let me = engine.id();
        let ids: Vec<orbiters_link::DeviceId> = engine.roster().iter().filter(|d| **d != me).filter_map(link_id).collect();
        let epoch = engine.ring().epoch();
        if *link.roster.ids.read().unwrap() != ids || link.epoch != epoch {
            *link.roster.ids.write().unwrap() = ids;
            *link.roster.lan_key.write().unwrap() = epoch.and_then(|e| engine.ring().get(e)).map(|k| orbiters_link::lan_key_from(k.bytes()));
            link.epoch = epoch;
            link.bg.peers_changed();
        }
        let records: Vec<_> = orbiters_sync::link::read_all(engine).into_iter().filter_map(|(d, p, at)| Some((link_id(&d)?, p, at))).collect();
        let old = std::mem::replace(&mut *link.records.lock().unwrap(), records.clone());
        if old != records {
            link.bg.signalling_changed();
        }
        // Calls back asked of this device.
        let t = engine.time(now);
        let roster = engine.roster();
        for (key, slot) in &engine.st.slots {
            let Some(record) = slot.record.as_ref().filter(|r| key.starts_with("dial/") && !r.deleted) else { continue };
            let Some((from, to)) = record.source.split_once('>') else { continue };
            let Ok(from) = from.parse::<DeviceId>() else { continue };
            let alpn = record.body["alpn"].as_u64().and_then(|c| orbiters_link::wire::alpn_of(c as u8));
            if to != me.to_string() || slot.writer != Some(from) || !roster.contains(&from) || slot.expires_at <= t || link.dials_done.get(&record.source) == Some(&slot.counter) {
                continue;
            }
            if let (Some(alpn), Some(peer)) = (alpn, link_id(&from)) {
                link.dials_done.insert(record.source.clone(), slot.counter);
                say(&self.dir, "dial-back", json!({ "to": short(&from.to_string()) }));
                link.bg.dial_back(peer, alpn);
            }
        }
        link.bg.maintain_peers(&old, &records);
        if let Some(v) = self.verified {
            link.slot.authorize_from(v, SERVE_GRACE);
            if let Some(account) = self.opts.get("history") {
                link.history.turn(&link.bg, account.clone(), self.dir.join("history.sqlite3"), v + SERVE_GRACE, Arc::new(|| true));
            }
        }
        let status = link.bg.status().borrow().clone();
        let names = {
            let mut n = HashMap::new();
            for (k, s) in &engine.st.slots {
                if let (true, Some(r)) = (k.starts_with("device/"), s.record.as_ref()) {
                    n.insert(r.source.clone(), r.body["name"].as_str().unwrap_or("").to_string());
                }
            }
            n
        };
        let paths: BTreeMap<String, String> = status
            .peers
            .iter()
            .map(|(id, p)| {
                let sid = DeviceId::from_bytes(*id.as_bytes()).to_string();
                (names.get(&sid).cloned().unwrap_or_else(|| short(&sid)), path_text(p))
            })
            .collect();
        let shown = json!({ "inbound": format!("{:?}", status.inbound), "lan_discovery": status.lan_discovery, "peers": paths, "outbound_only": status.outbound_only_peers.len() }).to_string();
        if link.shown != shown {
            link.shown = shown.clone();
            say(&self.dir, "link-status", serde_json::from_str(&shown).unwrap_or(Value::Null));
        }
    }

    fn start_link(&mut self) -> anyhow::Result<LinkSide> {
        let key = self.engine.key().to_bytes();
        let mut config = Config::new(*key, self.dir.join("link").join("blobs"));
        config.app_version = format!("{} test peer", orbiters_version::get());
        config.bind = match self.opts.get("bind").map(String::as_str) {
            Some("loopback4") => Bind::LoopbackV4ForTests,
            Some("loopback") => Bind::Loopback,
            _ => Bind::Network,
        };
        // The agents' test runs: loopback only, whatever was asked.
        if orbiters_core::osc::no_network_listening() && config.bind == Bind::Network {
            config.bind = Bind::Loopback;
        }
        config.free_space = Arc::new(orbiters_core::disk::free_space);
        let inbound = match self.opts.get("inbound").map(String::as_str) {
            Some("blocked") => Inbound::Blocked,
            Some("allowed") => Inbound::Allowed,
            _ => Inbound::Unknown,
        };
        config.inbound = Arc::new(move |_| inbound);
        if let Some(rate) = self.opts.get("rate") {
            config.limits.upload_bytes_per_sec = Some(rate.parse()?);
        }
        if self.opts.get("lan").map(String::as_str) == Some("off") {
            config.lan_discovery = false;
        }
        let roster = Arc::new(Roster { ids: RwLock::new(Vec::new()), lan_key: RwLock::new(None) });
        let records = Arc::new(Mutex::new(Vec::new()));
        let asks = Arc::new(Mutex::new(Vec::new()));
        let mail = Arc::new(Mail { records: records.clone(), asks: asks.clone() });
        let slot = Slot::default();
        if let Some(folder) = self.opts.get("pictures") {
            let pics = self.start_pictures(Path::new(folder), &key)?;
            slot.set(Some(pics.holder.clone()));
            self.pictures = Some(pics);
        }
        let source: Arc<dyn BlobSource> = Arc::new(slot.clone());
        let history = orbiters_records::Exchange::default();
        let handlers = history.handlers(slot.handlers(Handlers::new()));
        let bg = Background::start(config, roster.clone(), mail, source, Arc::new(Unmetered), handlers).map_err(|e| anyhow::anyhow!("{e}"))?;
        Ok(LinkSide { history, bg: Arc::new(bg), roster, records, asks, slot, epoch: None, dials_done: HashMap::new(), shown: String::new() })
    }

    fn start_pictures(&self, folder: &Path, key: &[u8; 32]) -> anyhow::Result<PicturesSide> {
        let at_rest = orbiters_pictures::at_rest_key(key);
        let db = Arc::new(Db::open(&self.dir.join("pictures.db"), &at_rest)?);
        let maker: Arc<dyn Thumbnailer> = if self.opts.contains_key("app-thumbs") {
            Arc::new(orbiters_pictures::thumbnails::AppThumbs)
        } else {
            Arc::new(StandInThumbs)
        };
        let (holder, _thread) = Holder::start(db.clone(), &self.dir.join("holder"), maker);
        let remote_db = Arc::new(Db::open(&self.dir.join("remote.db"), &blake3::derive_key("orbiters-devices-peer remote store", key))?);
        let roster: Vec<[u8; 32]> = self.engine.roster().iter().filter(|d| **d != self.me()).map(|d| *d.as_bytes()).collect();
        Ok(PicturesSide {
            folder: folder.to_path_buf(),
            holder,
            hashes: Hashes::new(db),
            remote: Mutex::new(RemoteStore::open(remote_db, &roster)),
            staging: Arc::new(Db::open(&self.dir.join("staging.db"), &blake3::derive_key("orbiters-devices-peer staging", key))?),
            scanned_at: None,
            seen_files: usize::MAX,
        })
    }

    fn pictures_turn(&mut self, now: u64) {
        let (Some(p), Some(link)) = (self.pictures.as_mut(), self.link.as_ref()) else { return };
        // This device's pictures: its folder scanned every ten seconds.
        if p.scanned_at.is_none_or(|t| t.elapsed() >= Duration::from_secs(10)) {
            p.scanned_at = Some(Instant::now());
            let found: Vec<Found> = std::fs::read_dir(&p.folder)
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .filter(|path| path.join("manifest.json").is_file() || path.extension().is_some_and(|x| matches!(x.to_string_lossy().to_lowercase().as_str(), "png" | "jpg" | "jpeg" | "mp4")))
                .map(|path| {
                    let taken = std::fs::metadata(&path).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
                    let kind = if path.is_dir() { Kind::Capture } else if path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("mp4")) { Kind::Video } else { Kind::Picture };
                    Found { path, kind, taken, world_id: "wrld_00000000-0000-0000-0000-000000000000".into(), world_name: "Test world".into(), instance: None, people: vec!["Test Person".into()], dims: None }
                })
                .collect();
            if found.len() != p.seen_files || p.holder.index().is_empty() {
                p.seen_files = found.len();
                let scanned = p.hashes.scan(&found);
                if let Err(e) = p.holder.update(scanned) {
                    say(&self.dir, "pictures", json!({ "index_error": e.to_string() }));
                }
            }
        }
        // Its pointer in the mailbox.
        let (g, n) = {
            let index = p.holder.index();
            (index.generation(), index.head())
        };
        let me = self.engine.id().to_string();
        let body = json!({ "g": g, "n": n });
        if !self.engine.effective(orbiters_pictures::wire::POINTER_KIND, &me).is_some_and(|r| !r.deleted && r.body == body) {
            let _ = self.engine.write(&Engine::op_id(), orbiters_pictures::wire::POINTER_KIND, &me, body, false, POINTER_TTL_MS, now);
            let _ = self.engine.flush(&mut self.remote, now);
        }
        // The others' indexes, read when their pointer is ahead.
        let roster: Vec<[u8; 32]> = self.engine.roster().iter().filter(|d| d.to_string() != me).map(|d| *d.as_bytes()).collect();
        p.remote.lock().unwrap().forget_others(&roster);
        for peer in self.engine.roster() {
            let id = peer.to_string();
            if id == me {
                continue;
            }
            // Slots are keyed by the item's keyed id, not by what it is about: the pointer this device published about itself.
            let prefix = format!("{}/", orbiters_pictures::wire::POINTER_KIND);
            let Some(slot) = self.engine.st.slots.iter().filter(|(k, _)| k.starts_with(&prefix)).map(|(_, s)| s).find(|s| s.record.as_ref().is_some_and(|r| r.source == id)) else { continue };
            let Some(r) = slot.record.as_ref().filter(|r| !r.deleted && slot.writer == Some(peer)) else { continue };
            let (Some(g), Some(n)) = (r.body["g"].as_u64(), r.body["n"].as_u64()) else { continue };
            if !p.remote.lock().unwrap().behind(peer.as_bytes(), g, n) {
                continue;
            }
            let Some(lid) = link_id(&peer) else { continue };
            // Only over a direct path (the index kinds are direct-only anyway): the test peer's one loop does not wait on a
            // device it cannot reach (the app reads in its pictures' own threads).
            if !matches!(link.bg.status().borrow().peers.get(&lid), Some(PeerPath::Direct { .. })) {
                continue;
            }
            let started = Instant::now();
            let read = link.bg.block_on(|l| orbiters_pictures::client::read_index(l, lid, &p.remote, 100));
            let entries = p.remote.lock().unwrap().entries_of(peer.as_bytes());
            say(&self.dir, "pictures-index", json!({ "from": short(&id), "result": format!("{read:?}"), "entries": entries, "ms": started.elapsed().as_millis() as u64 }));
        }
    }

    fn pictures_list(&self) -> anyhow::Result<Value> {
        let p = self.pictures.as_ref().ok_or_else(|| anyhow::anyhow!("no pictures here (--pictures)"))?;
        let here = p.holder.index().ids();
        let tiles = p.remote.lock().unwrap().tiles(&|id| here.contains(id));
        let list: Vec<Value> = tiles.iter().map(|t| json!({ "id": orbiters_pictures::hex(&t.entry.id), "name": t.entry.name, "bytes": t.entry.bytes, "world": t.entry.world_name, "holders": t.holders.iter().map(|h| short(&DeviceId::from_bytes(*h).to_string())).collect::<Vec<_>>() })).collect();
        Ok(json!({ "here": here.len(), "others": list.len(), "tiles": list }))
    }

    fn tile(&self, hex: &str) -> anyhow::Result<(orbiters_pictures::Entry, Vec<[u8; 32]>)> {
        let p = self.pictures.as_ref().ok_or_else(|| anyhow::anyhow!("no pictures here (--pictures)"))?;
        let id = orbiters_pictures::from_hex(hex).ok_or_else(|| anyhow::anyhow!("not an id"))?;
        p.remote.lock().unwrap().entry(&id).ok_or_else(|| anyhow::anyhow!("no such picture among the other devices'"))
    }

    fn thumb(&self, hex: &str) -> anyhow::Result<Value> {
        let (entry, holders) = self.tile(hex)?;
        let link = self.link.as_ref().ok_or_else(|| anyhow::anyhow!("no link"))?;
        let started = Instant::now();
        let mut last = String::new();
        for _ in 0..60 {
            match link.bg.block_on(|l| orbiters_pictures::client::thumbnail(l, &holders, &entry)) {
                Ok((hash, path)) => {
                    let bytes = std::fs::read(&path)?;
                    return Ok(json!({ "thumbnail": orbiters_pictures::hex(&hash), "bytes": bytes.len(), "verified": *blake3::hash(&bytes).as_bytes() == hash, "of_this_picture": bytes.windows(32).any(|w| w == entry.id), "ms": started.elapsed().as_millis() as u64 }));
                }
                Err(orbiters_pictures::client::ClientError::NotYet) => std::thread::sleep(Duration::from_millis(500)),
                Err(e) => {
                    last = format!("{e:?}");
                    break;
                }
            }
        }
        Ok(json!({ "thumbnail": null, "error": last }))
    }

    fn keep(&self, hex: &str) -> anyhow::Result<Value> {
        let (entry, holders) = self.tile(hex)?;
        let link = self.link.as_ref().ok_or_else(|| anyhow::anyhow!("no link"))?;
        let p = self.pictures.as_ref().ok_or_else(|| anyhow::anyhow!("no pictures"))?;
        let root = orbiters_pictures::place::safe_dir(&self.dir, &["From my devices"])?;
        let from = holders.first().map(|h| DeviceId::from_bytes(*h).to_string()).unwrap_or_default();
        let device_name = self.names().get(&from).cloned().unwrap_or_else(|| short(&from));
        let device = orbiters_pictures::place::safe_dir(&root, &[&orbiters_pictures::place::device_folder(&device_name)])?;
        let blobs = self.dir.join("link").join("blobs");
        let started = Instant::now();
        let free = |d: &Path| orbiters_core::disk::free_space(d);
        let arrived = link.bg.block_on(|l| orbiters_pictures::client::original(l, &holders, &entry, orbiters_link::FetchReason::Asked, &blobs, &device, &free, &|_, _| {}));
        let arrived = match arrived {
            Ok(a) => a,
            Err(e) => return Ok(json!({ "kept": null, "error": format!("{e:?}"), "ms": started.elapsed().as_millis() as u64 })),
        };
        let blob = match arrived {
            orbiters_pictures::client::Arrived::Picture(blob, _) => blob,
            orbiters_pictures::client::Arrived::Capture(manifest, _) => {
                let placed = orbiters_pictures::client::place_capture(&p.staging, &manifest, &blobs, &root, &device, &entry.name, &|d| d.join("manifest.json").is_file(), &|| false, &|| true)?;
                return Ok(json!({ "kept": placed.display().to_string(), "bytes": manifest.bytes(), "verified": manifest.id() == entry.id }));
            }
        };
        let placed = orbiters_pictures::client::place_picture(&p.staging, &blob, &entry.id, &root, &device, &entry.name, &|| false, &|| true)?;
        let bytes = std::fs::read(&placed)?;
        Ok(json!({ "kept": placed.display().to_string(), "bytes": bytes.len(), "verified": *blake3::hash(&bytes).as_bytes() == entry.id, "ms": started.elapsed().as_millis() as u64 }))
    }
}

fn path_text(p: &PeerPath) -> String {
    match p {
        PeerPath::Direct { lan: true, .. } => "direct (LAN)".into(),
        PeerPath::Direct { lan: false, .. } => "direct (internet)".into(),
        PeerPath::Relayed { .. } => "relayed".into(),
        PeerPath::Unreachable => "unreachable".into(),
        PeerPath::Offline => "offline".into(),
    }
}
