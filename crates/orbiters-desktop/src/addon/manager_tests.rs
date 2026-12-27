//! The manager, whole: a server of a test's own on loopback, packages signed with a test's key, and a made-up add-on at the other end
//! of real pipes. Its folders are a test's own, and nothing is started.

use super::*;
use orbiters_addon::front_door::address_of;
use orbiters_addon::front_door::clients::{Change, Client, ClientCli, Entry, Registration};
use orbiters_addon::front_door::keys::Keys as DoorKeys;
use orbiters_addon::host::fake::Fake;
use orbiters_addon::package::documents::{sha256_hex, sign};
use orbiters_addon::shown::Order;
use orbiters_addon::wire::{addon, McpAsk};
use orbiters_core::account::Api;
use ring::signature::{Ed25519KeyPair, KeyPair as _};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read as _, Write as _};

const DAY: i64 = 24 * 60 * 60 * 1000;
/// 2026-12-01T12:00:00Z.
const NOW: i64 = 1_796_126_400_000;

fn pair(seed: u8) -> Ed25519KeyPair {
    Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap()
}

fn public(pair: &Ed25519KeyPair) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(pair.public_key().as_ref())
}

fn base64(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn utc(ms: i64) -> String {
    let at = time::OffsetDateTime::from_unix_timestamp(ms / 1000).unwrap();
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z", at.year(), at.month() as u8, at.day(), at.hour(), at.minute(), at.second())
}

/// A package: its files, and its signed manifest.
#[derive(Clone)]
struct Package {
    digest: String,
    signed: Vec<u8>,
    files: Vec<Vec<u8>>,
}

fn package(version: &str, sequence: u32, key: &Ed25519KeyPair, change: impl Fn(&mut Value)) -> Package {
    let files = vec![format!("the program, version {version}").into_bytes(), b"the notices".to_vec()];
    let file = |name: &str, role: &str, bytes: &[u8]| json!({ "name": name, "role": role, "size": bytes.len(), "sha256": sha256_hex(bytes) });
    let mut manifest = json!({
        "schema": 1, "purpose": "n4n0-bridge-addon-manifest", "product": "n4n0-bridge-addon", "environment": "dev", "platform": "windows-x64",
        "version": version, "sequence": sequence, "released": "2026-11-30T10:00:00Z", "commit": "a".repeat(40), "hostProtocol": { "min": 1, "max": 1 },
        "files": [file("orbiters-bridge.exe", "program", &files[0]), file("THIRD-PARTY.txt", "notices", &files[1])], "entry": "orbiters-bridge.exe",
    });
    change(&mut manifest);
    Package { digest: sha256_hex(manifest.to_string().as_bytes()), signed: sign("addon", &manifest, key), files }
}

fn policy(epoch: u32, allowed: &[&Package], key: &Ed25519KeyPair, change: impl Fn(&mut Value)) -> Vec<u8> {
    let allowed: Vec<&str> = allowed.iter().map(|p| p.digest.as_str()).collect();
    let mut policy = json!({
        "schema": 1, "purpose": "n4n0-bridge-addon-policy", "product": "n4n0-bridge-addon", "environment": "dev", "epoch": epoch, "generation": 1,
        "issued": utc(NOW - DAY), "expires": utc(NOW + 30 * DAY), "recheckAfterSeconds": 60, "offlineSeconds": 300, "disabled": false,
        "minimumVersions": {}, "allowed": { "windows-x64": allowed }, "revoked": [], "release": { "tag": "v1", "packages": allowed },
    });
    change(&mut policy);
    sign("policy", &policy, key)
}

/// What the stand-in server does.
#[derive(Default)]
struct Serving {
    /// The manifest route's answer: its status, and its body.
    manifest: Mutex<(u16, Value)>,
    files: Mutex<Vec<Vec<u8>>>,
    /// Each request as it came: its line, and its credential.
    asked: Mutex<Vec<(String, String)>>,
    /// Held before a file's second half goes.
    hold: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
    /// Held before the manifest route answers.
    hold_answer: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
}

impl Serving {
    fn offers(&self, policy: &[u8], package: Option<&Package>) {
        *self.manifest.lock().unwrap() = (200, json!({ "status": "available", "platform": "windows-x64", "policy": base64(policy), "manifest": package.map(|p| base64(&p.signed)) }));
        if let Some(package) = package {
            self.files.lock().unwrap().extend(package.files.iter().cloned());
        }
    }

    fn says(&self, status: u16) {
        *self.manifest.lock().unwrap() = (status, json!({ "status": "not_available" }));
    }

    fn manifests(&self) -> usize {
        self.asked.lock().unwrap().iter().filter(|(line, _)| line.contains("/manifest?")).count()
    }

    fn fetched(&self) -> usize {
        self.asked.lock().unwrap().iter().filter(|(line, _)| line.contains("/files/")).count()
    }
}

fn serve() -> (Api, Arc<Serving>) {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let api = Api::at(&format!("http://{}/", listener.local_addr().unwrap()));
    let serving = Arc::new(Serving::default());
    serving.says(404);
    let to = serving.clone();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let to = to.clone();
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let (mut line, mut credential) = (String::new(), String::new());
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    return;
                }
                loop {
                    let mut header = String::new();
                    if reader.read_line(&mut header).unwrap_or(0) == 0 || header.trim().is_empty() {
                        break;
                    }
                    if let Some(value) = header.to_ascii_lowercase().strip_prefix("authorization:") {
                        credential = value.trim().to_string();
                    }
                }
                // What it says is what it said when it was asked.
                let manifest = to.manifest.lock().unwrap().clone();
                to.asked.lock().unwrap().push((line.trim().to_string(), credential));
                let reply = |stream: &mut std::net::TcpStream, status: u16, length: usize| write!(stream, "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n");
                if line.contains("/n4n0/bridge-addon/manifest?platform=windows-x64&protocol=1 ") {
                    let (status, body) = manifest;
                    let hold = to.hold_answer.lock().unwrap().take();
                    if let Some(hold) = hold {
                        let _ = hold.recv_timeout(Duration::from_secs(8));
                    }
                    let body = body.to_string();
                    let _ = reply(&mut stream, status, body.len()).and_then(|()| stream.write_all(body.as_bytes()));
                    return;
                }
                let wanted = line.split("/files/").nth(1).and_then(|rest| rest.split(' ').next()).unwrap_or_default().to_string();
                let Some(file) = to.files.lock().unwrap().iter().find(|f| sha256_hex(f) == wanted || f.starts_with(wanted.as_bytes())).cloned() else {
                    let _ = reply(&mut stream, 404, 2).and_then(|()| stream.write_all(b"{}"));
                    return;
                };
                let file = file.strip_prefix(wanted.as_bytes()).map(<[u8]>::to_vec).unwrap_or(file);
                let _ = reply(&mut stream, 200, file.len()).and_then(|()| stream.write_all(&file[..file.len() / 2]));
                let hold = to.hold.lock().unwrap().take();
                if let Some(hold) = hold {
                    let _ = hold.recv_timeout(Duration::from_secs(8));
                }
                let _ = stream.write_all(&file[file.len() / 2..]);
            });
        }
    });
    (api, serving)
}

/// The app, made up.
struct TheApp {
    authority: Mutex<Authority>,
    sessions: Mutex<Vec<Arc<Fake>>>,
    account: Mutex<Option<Account>>,
    environment: Mutex<Environment>,
    status: Mutex<Status>,
    /// Nobody is signed in, as the app knows.
    signed_out: AtomicBool,
    /// Orbiters said no to the identity there is.
    refused: AtomicBool,
    /// Whose identity it is.
    member: Mutex<Option<String>>,
}

impl App for TheApp {
    fn authority(&self) -> Authority {
        *self.authority.lock().unwrap()
    }
    fn session(&self) -> Arc<dyn Host> {
        let fake = Arc::new(Fake::default());
        *fake.authority.lock().unwrap() = self.authority();
        self.sessions.lock().unwrap().push(fake.clone());
        fake
    }
    fn account(&self, epoch: u64) -> Option<Account> {
        (self.authority().epoch == Some(epoch)).then(|| self.account.lock().unwrap().clone()).flatten()
    }
    fn environment(&self) -> Environment {
        *self.environment.lock().unwrap()
    }
    fn publish(&self, status: Status) {
        *self.status.lock().unwrap() = status;
    }
    fn signed_out(&self) -> bool {
        self.signed_out.load(Ordering::SeqCst)
    }
    fn refused(&self, epoch: u64) -> bool {
        self.authority().epoch == Some(epoch) && self.refused.load(Ordering::SeqCst)
    }
    fn member(&self, epoch: u64) -> Option<String> {
        (self.authority().epoch == Some(epoch)).then(|| self.member.lock().unwrap().clone()).flatten()
    }
}

struct Time(AtomicU64, AtomicU64);

impl Clock for Time {
    fn now(&self) -> i64 {
        self.0.load(Ordering::SeqCst) as i64
    }
    fn mono(&self) -> i64 {
        self.1.load(Ordering::SeqCst) as i64
    }
}

/// A made-up add-on, started in the place of the program: in this process, at the other end of pipes.
#[derive(Default)]
struct StandIn {
    /// What it was started from: the program's bytes, each time.
    started: Mutex<Vec<Vec<u8>>>,
    /// How it goes wrong.
    wrong: Mutex<Option<&'static str>>,
    orders: Arc<Mutex<Vec<(Order, Standing)>>>,
    /// The pipe the running one speaks on.
    speaks: Mutex<Option<std::io::PipeWriter>>,
    ended: Mutex<Vec<Arc<AtomicBool>>>,
    /// The next start waits for this before it goes on.
    slow: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
}

struct Serves(Arc<Mutex<Vec<(Order, Standing)>>>);

impl addon::Serves for Serves {
    fn order(&self, order: Order, word: Standing) {
        self.0.lock().unwrap().push((order, word));
    }
    fn mcp(&self, ask: McpAsk, _gone: Arc<AtomicBool>) -> Value {
        match ask {
            McpAsk::Tools => json!([{ "name": "a_made_up_tool" }]),
            McpAsk::Info => json!({ "name": "made-up", "title": "Made up", "version": "1" }),
            McpAsk::Instructions => json!("made up"),
            McpAsk::Call { name, .. } => json!({ "content": [], "structuredContent": { "called": name }, "isError": false }),
            _ => json!([]),
        }
    }
    fn over(&self) {}
}

/// The stand-in's end: over when its thread is.
struct Ending(Arc<AtomicBool>);

impl Ends for Ending {
    fn ended(&mut self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
    fn end(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

impl Starts for Arc<StandIn> {
    #[cfg(target_os = "macos")]
    fn signed(&self, _folder: &std::path::Path, mac: Option<&orbiters_addon::package::documents::Mac>) -> bool {
        mac.is_none()
    }

    fn start(&self, held: &super::super::store::Held) -> std::io::Result<Running> {
        self.started.lock().unwrap().push(std::fs::read(&held.program)?);
        let slow = self.slow.lock().unwrap().take();
        if let Some(slow) = slow {
            let _ = slow.recv_timeout(Duration::from_secs(8));
        }
        // Held: nobody puts another in its place between its verification and its start.
        #[cfg(windows)]
        assert!(std::fs::write(&held.program, b"another").is_err() && std::fs::remove_file(&held.program).is_err() && std::fs::rename(&held.program, held.folder.join("x")).is_err());
        let wrong = *self.wrong.lock().unwrap();
        if wrong == Some("does not start") {
            return Err(std::io::ErrorKind::NotFound.into());
        }
        let (from_app, to_addon) = std::io::pipe()?;
        let (from_addon, to_app) = std::io::pipe()?;
        let ended: Arc<AtomicBool> = Arc::default();
        self.ended.lock().unwrap().push(ended.clone());
        // A second way in keeps the line open: what ends at once has none, or the app would wait for its first word.
        *self.speaks.lock().unwrap() = if wrong == Some("ends at once") { None } else { Some(to_app.try_clone()?) };
        let (orders, over) = (self.orders.clone(), ended.clone());
        std::thread::spawn(move || {
            let mut from_app = from_app;
            let mut to_app = to_app;
            match wrong {
                Some("another protocol" | "a stranger") => {
                    let Some(orbiters_addon::wire::FromApp::Welcome { secret, .. }) = orbiters_addon::wire::read(&mut from_app).unwrap() else { panic!() };
                    let (min, max, secret) = if wrong == Some("a stranger") { (1, 1, "what".into()) } else { (2, 3, secret) };
                    let _ = orbiters_addon::wire::write(&mut to_app, &orbiters_addon::wire::FromAddOn::Hello { min, max, secret, version: "x".into() });
                }
                Some("ends at once") => drop((from_app, to_app)),
                _ => {
                    let met = addon::meet(Box::new(from_app), Box::new(to_app), "1.2.3").unwrap();
                    met.saying().say(Said { open: true, ..Default::default() });
                    met.serve(Arc::new(Serves(orders)));
                }
            }
            over.store(true, Ordering::SeqCst);
        });
        Ok(Running { from: Box::new(from_addon), out: Box::new(to_addon), program: Box::new(Ending(ended)) })
    }
}

impl StandIn {
    /// It goes mad: what it says is no message.
    fn raves(&self) {
        let _ = self.speaks.lock().unwrap().as_mut().unwrap().write_all(b"\x04\x00\x00\x00what");
    }

    fn running(&self) -> usize {
        self.ended.lock().unwrap().iter().filter(|e| !e.load(Ordering::SeqCst)).count()
    }
}

/// An agent that keeps its one entry, and counts what it is asked.
#[derive(Default)]
struct Agent {
    entry: Mutex<Option<Entry>>,
    asked: Mutex<Vec<&'static str>>,
}

impl ClientCli for Agent {
    fn client(&self) -> Client {
        Client::ClaudeCode
    }
    fn installed(&self) -> bool {
        true
    }
    fn read(&self) -> Result<Option<Entry>, String> {
        self.asked.lock().unwrap().push("read");
        Ok(self.entry.lock().unwrap().clone())
    }
    fn add(&self, address: &str, token: &str) -> Result<(), String> {
        self.asked.lock().unwrap().push("add");
        *self.entry.lock().unwrap() = Some(Entry { address: Some(address.into()), token: Some(token.into()), ..Default::default() });
        Ok(())
    }
    fn remove(&self) -> Result<(), String> {
        self.asked.lock().unwrap().push("remove");
        *self.entry.lock().unwrap() = None;
        Ok(())
    }
}

struct Bench {
    dir: PathBuf,
    app: Arc<TheApp>,
    serving: Arc<Serving>,
    addon: Arc<StandIn>,
    agent: Arc<Agent>,
    time: Arc<Time>,
    key: Ed25519KeyPair,
    manager: Arc<Manager>,
    automatic: bool,
}

const IN: Authority = Authority { revision: 1, withdrawn: 0, epoch: Some(1), allowed: true, asked: true, enabled: true, paused: false };
const SIGNED_OUT: Authority = Authority { revision: 1, withdrawn: 0, epoch: None, allowed: false, asked: false, enabled: false, paused: false };

impl Bench {
    fn new(word: Authority) -> Self {
        Self::with(word, true)
    }

    /// As the app has it: installed and updated by itself where it is granted.
    fn automatic(word: Authority) -> Self {
        Self::of(word, true, true)
    }

    fn with(word: Authority, believes: bool) -> Self {
        Self::of(word, believes, false)
    }

    fn of(word: Authority, believes: bool, automatic: bool) -> Self {
        let dir = std::env::temp_dir().join(format!("orbiters-addon-manager-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let (api, serving) = serve();
        let app = Arc::new(TheApp {
            authority: Mutex::new(word),
            sessions: Mutex::default(),
            account: Mutex::new(Some(Account { api, token: "orbit-a-test".into() })),
            environment: Mutex::new(Environment::Dev),
            status: Mutex::default(),
            signed_out: AtomicBool::new(false),
            refused: AtomicBool::new(false),
            member: Mutex::new(Some("member one".into())),
        });
        let (addon, agent, time) = (Arc::new(StandIn::default()), Arc::new(Agent::default()), Arc::new(Time(AtomicU64::new(NOW as u64), AtomicU64::new(5_000_000))));
        let key = pair(7);
        let manager = Self::manager(&dir, &app, &addon, &agent, &time, believes.then(|| public(&key)), automatic);
        Self { dir, app, serving, addon, agent, time, key, manager, automatic }
    }

    fn manager(dir: &std::path::Path, app: &Arc<TheApp>, addon: &Arc<StandIn>, agent: &Arc<Agent>, time: &Arc<Time>, key: Option<String>, automatic: bool) -> Arc<Manager> {
        let root = dir.join("add-on");
        Manager::new(Parts {
            app: app.clone(),
            starts: Arc::new(addon.clone()),
            clock: time.clone(),
            keys: Arc::new(move |_| Keys::of(&key.iter().map(String::as_str).collect::<Vec<_>>())),
            store: Arc::new(move |environment| Store::at(root.join(format!("{environment:?}")))),
            platform: Some(Platform::WindowsX64),
            automatic,
            keys_file: dir.join("vrchat-bridge.dat"),
            clients: Registrations::new(vec![agent.clone()], Box::new(|_, _| {})),
        })
    }

    /// The app again, on what is kept.
    fn again(&mut self) {
        self.manager.shutdown();
        self.manager = Self::manager(&self.dir, &self.app, &self.addon, &self.agent, &self.time, Some(public(&self.key)), self.automatic);
    }

    fn status(&self) -> Status {
        self.app.status.lock().unwrap().clone()
    }

    /// Looks, until what is shown is that.
    fn until(&self, what: &str, done: impl Fn(&Status) -> bool) -> Status {
        let begun = Instant::now();
        loop {
            self.manager.tick();
            let status = self.status();
            if done(&status) {
                return status;
            }
            assert!(begun.elapsed() < Duration::from_secs(20), "{what}: {status:?}");
            std::thread::sleep(Duration::from_millis(15));
        }
    }

    /// Looks a while: what is never to come has come by then.
    fn looks(&self) {
        for _ in 0..25 {
            self.manager.tick();
            std::thread::sleep(Duration::from_millis(12));
        }
    }

    fn command(&self, command: Command) {
        self.manager.command(command, self.app.authority().standing());
    }

    fn word(&self, change: impl Fn(&mut Authority)) {
        let mut word = self.app.authority.lock().unwrap();
        change(&mut word);
        word.revision += 1;
    }

    fn later(&self, ms: u64) {
        self.time.0.fetch_add(ms, Ordering::SeqCst);
        self.time.1.fetch_add(ms, Ordering::SeqCst);
    }

    /// Asked again, by the time that takes.
    fn ask_again(&self) {
        let before = self.serving.manifests();
        self.manager.lock().ask_now = true;
        self.manager.lock().asked = Some(Instant::now() - Duration::from_secs(2));
        self.until("asked again", |_| self.serving.manifests() > before && !self.manager.lock().asking);
    }

    fn package(&self, version: &str, sequence: u32) -> Package {
        package(version, sequence, &self.key, |_| {})
    }

    fn policy(&self, epoch: u32, allowed: &[&Package]) -> Vec<u8> {
        policy(epoch, allowed, &self.key, |_| {})
    }

    /// Version `version`, installed and running.
    fn installed(&self, version: &str, sequence: u32) -> Package {
        let package = self.package(version, sequence);
        self.serving.offers(&self.policy(1, &[&package]), Some(&package));
        self.until("offered", |s| matches!(s.part, Part::Offered { .. }));
        self.command(Command::Install);
        self.until("running", |s| s.part == Part::Installed { version: version.into(), run: Run::Running, update: None } && s.listening && s.address.is_some());
        package
    }

    fn file(&self) -> PathBuf {
        self.dir.join("vrchat-bridge.dat")
    }

    /// How many are in the staging folder.
    fn staged(&self) -> usize {
        std::fs::read_dir(self.dir.join("add-on/Dev/staging")).map_or(0, |e| e.count())
    }

    fn kept(&self, package: &Package) -> PathBuf {
        self.dir.join("add-on/Dev/packages").join(&package.digest)
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        self.manager.shutdown();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn mcp(status: &Status, method: &str, params: Value) -> (u16, Value) {
    let address = status.address.clone().unwrap();
    let port: u16 = address.trim_start_matches("http://127.0.0.1:").trim_end_matches("/mcp").parse().unwrap();
    mcp_at(port, &status.token.clone().unwrap(), method, params)
}

fn mcp_at(port: u16, token: &str, method: &str, params: Value) -> (u16, Value) {
    let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }).to_string();
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_read_timeout(Some(Duration::from_millis(1500))).unwrap();
    write!(stream, "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let text = String::from_utf8_lossy(&bytes).into_owned();
        if let Some(end) = text.find("\r\n\r\n") {
            let length: usize = text[..end].lines().find_map(|l| l.strip_prefix("Content-Length: ")).unwrap().parse().unwrap();
            if bytes.len() >= end + 4 + length {
                let status = text.split(' ').nth(1).unwrap().parse().unwrap();
                return (status, serde_json::from_slice(&bytes[end + 4..end + 4 + length]).unwrap_or(Value::Null));
            }
        }
        match stream.read(&mut chunk) {
            Ok(n) if n > 0 => bytes.extend_from_slice(&chunk[..n]),
            other => panic!("{other:?}: {text}"),
        }
    }
}

// ---- having it ----

/// Offered, it is not fetched until the person says so; then every byte is checked, the server is asked once more, and it is
/// installed, kept, started from the very files, and answers behind the front door.
#[test]
fn it_is_offered_installed_when_the_person_says_and_runs() {
    let b = Bench::new(IN);
    assert_eq!(b.status().part, Part::None);
    b.until("asked", |s| s.part == Part::None && b.serving.manifests() == 1);
    let package = b.package("1.2.0", 4);
    b.serving.offers(&b.policy(1, &[&package]), Some(&package));
    b.ask_again();
    let shown = b.until("offered", |s| matches!(s.part, Part::Offered { .. }));
    assert_eq!(shown.part, Part::Offered { version: "1.2.0".into(), bytes: package.files.iter().map(|f| f.len() as u64).sum() });
    b.looks();
    assert_eq!((b.serving.fetched(), shown.listening, b.file().exists()), (0, false, false), "only offered");
    let asked = b.serving.manifests();
    b.command(Command::Install);
    let shown = b.until("running", |s| matches!(&s.part, Part::Installed { run: Run::Running, .. }) && s.listening && s.token.is_some());
    assert_eq!(shown.part, Part::Installed { version: "1.2.0".into(), run: Run::Running, update: None });
    assert!(b.serving.manifests() > asked && b.serving.fetched() == 2, "asked once more after the last byte");
    assert!(b.serving.asked.lock().unwrap().iter().all(|(_, credential)| credential == "bearer orbit-a-test"));
    assert_eq!(b.addon.started.lock().unwrap().as_slice(), [package.files[0].clone()]);
    let mut there: Vec<String> = std::fs::read_dir(b.kept(&package)).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    there.sort();
    assert_eq!(there, ["THIRD-PARTY.txt", "manifest.json", "orbiters-bridge.exe"]);
    assert!(b.staged() == 0);
    // A client finds the add-on there.
    assert_eq!(mcp(&shown, "tools/list", json!({})).1["result"]["tools"][0]["name"], "a_made_up_tool");
    assert_eq!(mcp(&shown, "tools/call", json!({ "name": "x", "arguments": {} })).1["result"]["structuredContent"]["called"], "x");
    // What the person asks of it reaches it, with the word it is under.
    b.manager.command(Command::Pause, Standing { revision: 9, paused: true });
    assert_eq!(b.addon.orders.lock().unwrap().as_slice(), [(Order::Pause, Standing { revision: 9, paused: true })]);
    // Off: it ends, its session with it, and nothing listens.
    b.word(|w| w.enabled = false);
    b.until("off", |s| s.part == Part::Installed { version: "1.2.0".into(), run: Run::Off, update: None } && !s.listening && b.addon.running() == 0);
    let ended = || b.app.sessions.lock().unwrap().iter().all(|s| s.asked.lock().unwrap().iter().any(|a| a == "end"));
    b.until("its session is over", |_| ended());
    b.word(|w| w.enabled = true);
    b.until("on again", |s| matches!(&s.part, Part::Installed { run: Run::Running, .. }) && b.addon.running() == 1);
}

/// Without a key to believe nothing is asked, offered, fetched or started, whatever a server would say.
#[test]
fn without_a_key_there_is_none() {
    let b = Bench::with(IN, false);
    let package = b.package("1.2.0", 4);
    b.serving.offers(&b.policy(1, &[&package]), Some(&package));
    b.until("none", |s| s.part == Part::None && s.allowed);
    b.command(Command::Install);
    b.looks();
    assert_eq!((b.serving.asked.lock().unwrap().len(), b.status().part), (0, Part::None));
}

/// What the server says that is signed by another key, for another computer, or not allowed, is not taken; what it answers to an account
/// that may not have it is none.
#[test]
fn nothing_that_is_not_signed_and_allowed_is_offered() {
    let b = Bench::new(IN);
    let other = pair(9);
    let good = b.package("1.2.0", 4);
    let foreign = package("1.2.0", 4, &other, |_| {});
    let elsewhere = package("1.2.0", 4, &b.key, |m| m["environment"] = json!("prod"));
    let newer_app = package("1.2.0", 4, &b.key, |m| m["hostProtocol"] = json!({ "min": 2, "max": 3 }));
    for (what, policy, package) in [
        ("another's manifest", b.policy(1, &[&foreign]), &foreign),
        ("another's policy", policy(1, &[&good], &other, |_| {}), &good),
        ("not allowed", b.policy(1, &[]), &good),
        ("another environment's", b.policy(1, &[&elsewhere]), &elsewhere),
        ("another protocol's", b.policy(1, &[&newer_app]), &newer_app),
    ] {
        b.serving.offers(&policy, Some(package));
        b.ask_again();
        b.command(Command::Install);
        b.looks();
        assert!(matches!(b.status().part, Part::None | Part::Unknown), "{what}: {:?}", b.status().part);
        assert_eq!(b.serving.fetched(), 0, "{what}");
        // (the next one is of the next bench's own state)
        b.manager.lock().state = State::default();
        b.manager.lock().wanted = false;
    }
    // The server is not there: not known.
    *b.app.account.lock().unwrap() = Some(Account { api: Api::at("http://127.0.0.1:9/"), token: "x".into() });
    b.manager.lock().answered = false;
    b.manager.lock().ask_now = true;
    b.until("not known", |s| s.part == Part::Unknown);
    // Not for this account: the feature is not asked about at all.
    b.word(|w| w.allowed = false);
    b.until("nothing asked any more", |_| !b.manager.lock().asking);
    let before = b.serving.manifests();
    b.looks();
    assert_eq!(b.serving.manifests(), before);
}

/// Bytes that are not the signed ones are thrown away, and it is said.
#[test]
fn other_bytes_are_not_installed() {
    let b = Bench::new(IN);
    let package = b.package("1.2.0", 4);
    b.serving.offers(&b.policy(1, &[&package]), Some(&package));
    // Asked for by its digest, another file is what comes.
    let wrong = [sha256_hex(&package.files[0]).into_bytes(), vec![b'x'; package.files[0].len()]].concat();
    b.serving.files.lock().unwrap().insert(0, wrong);
    b.until("offered", |s| matches!(s.part, Part::Offered { .. }));
    b.command(Command::Install);
    let shown = b.until("refused", |s| s.install_failed.is_some());
    assert!(matches!(shown.part, Part::Offered { .. }), "{:?}", shown.part);
    assert!(!b.kept(&package).exists() && b.staged() == 0 && b.addon.started.lock().unwrap().is_empty());
    // Tried again, it is right.
    b.serving.files.lock().unwrap().remove(0);
    b.command(Command::Install);
    b.until("installed", |s| s.part.installed() && s.install_failed.is_none());
}

/// Between the last byte and its installation the server is asked once more: taken back by then, it is not installed, and nothing of it
/// stays.
#[test]
fn what_is_taken_back_before_the_last_word_is_not_installed() {
    type Does = fn(&Bench, &Package);
    let cases: [(&str, Does); 5] = [
        ("not for this account any more", |b, _| b.serving.says(404)),
        ("not allowed any more", |b, _| b.serving.offers(&b.policy(2, &[]), None)),
        ("disabled", |b, p| b.serving.offers(&policy(2, &[p], &b.key, |v| v["disabled"] = json!(true)), Some(p))),
        ("another account", |b, _| b.word(|w| w.epoch = Some(2))),
        ("called off", |b, _| b.command(Command::CancelInstall)),
    ];
    for (what, does) in cases {
        let b = Bench::new(IN);
        let package = b.package("1.2.0", 4);
        b.serving.offers(&b.policy(1, &[&package]), Some(&package));
        b.until("offered", |s| matches!(s.part, Part::Offered { .. }));
        let (go, hold) = std::sync::mpsc::channel();
        *b.serving.hold.lock().unwrap() = Some(hold);
        b.command(Command::Install);
        b.until("fetching", |s| matches!(s.part, Part::Getting { bytes, .. } if bytes > 0));
        does(&b, &package);
        go.send(()).ok();
        b.looks();
        assert!(!b.status().part.installed() && b.addon.started.lock().unwrap().is_empty(), "{what}: {:?}", b.status().part);
        assert!(!b.kept(&package).exists(), "{what}");
        b.until(what, |_| b.staged() == 0);
    }
}

/// An answer that comes after its account left is nobody's: not the next one's either.
#[test]
fn an_answer_to_an_account_that_left_is_nobody_s() {
    let b = Bench::new(IN);
    let package = b.package("1.2.0", 4);
    b.serving.offers(&b.policy(1, &[&package]), Some(&package));
    let (go, hold) = std::sync::mpsc::channel();
    *b.serving.hold_answer.lock().unwrap() = Some(hold);
    b.until("asked", |_| b.serving.manifests() == 1);
    b.serving.says(404);
    b.word(|w| w.epoch = Some(2));
    b.manager.tick();
    go.send(()).unwrap();
    b.until("asked as the other", |_| b.serving.manifests() == 2);
    b.looks();
    let (good, policy) = {
        let inner = b.manager.lock();
        (inner.memory.good, inner.state.policy.is_some())
    };
    assert_eq!((b.status().part, good, policy), (Part::None, None, false));
}

/// Called off and asked for again while its first bytes are still on their way: the second is the one that counts.
#[test]
fn called_off_and_asked_for_again_it_is_installed() {
    let b = Bench::new(IN);
    let package = b.package("1.2.0", 4);
    b.serving.offers(&b.policy(1, &[&package]), Some(&package));
    b.until("offered", |s| matches!(s.part, Part::Offered { .. }));
    let (go, hold) = std::sync::mpsc::channel();
    *b.serving.hold.lock().unwrap() = Some(hold);
    b.command(Command::Install);
    b.until("fetching", |s| matches!(s.part, Part::Getting { bytes, .. } if bytes > 0));
    b.command(Command::CancelInstall);
    b.command(Command::Install);
    b.until("fetched again", |_| b.serving.fetched() >= 2);
    go.send(()).unwrap();
    b.until("installed", |s| s.part.installed() && s.install_failed.is_none());
    assert!(b.kept(&package).exists());
    b.until("nothing else of it is left", |_| b.staged() == 0);
}

// ---- running it ----

/// The server's no, a policy that disables it, or a clock: what runs ends, and does not start again by itself.
#[test]
fn what_may_not_run_any_more_ends() {
    type Does = fn(&Bench, &Package);
    let cases: [(&str, Does, Why); 4] = [
        ("disabled", |b, p| b.serving.offers(&policy(2, &[p], &b.key, |v| v["disabled"] = json!(true)), None), Why::NotAllowed),
        ("revoked", |b, p| b.serving.offers(&policy(2, &[], &b.key, |v| v["revoked"] = json!([p.digest])), None), Why::NotAllowed),
        ("under the least version", |b, p| b.serving.offers(&policy(2, &[p], &b.key, |v| v["minimumVersions"] = json!({ "windows-x64": "2.0.0" })), None), Why::NotAllowed),
        ("a clock set back", |b, _| b.time.0.store((NOW - DAY) as u64, Ordering::SeqCst), Why::Clock),
    ];
    for (what, does, why) in cases {
        let b = Bench::new(IN);
        let package = b.installed("1.2.0", 4);
        does(&b, &package);
        if why != Why::Clock {
            b.ask_again();
        }
        b.until(what, |s| s.part == Part::Installed { version: "1.2.0".into(), run: Run::Not { why: why.clone() }, update: None } && b.addon.running() == 0 && s.address.is_none());
        let started = b.addon.started.lock().unwrap().len();
        b.looks();
        assert_eq!(b.addon.started.lock().unwrap().len(), started, "{what}");
        assert!(b.kept(&package).exists(), "{what}: its files stay");
    }
}

/// The server out of reach: what runs goes on for as long as the policy says, by the monotonic clock, and no longer; and nothing starts.
#[test]
fn out_of_reach_it_goes_on_a_while_and_does_not_start() {
    let mut b = Bench::new(IN);
    b.installed("1.2.0", 4);
    *b.app.account.lock().unwrap() = Some(Account { api: Api::at("http://127.0.0.1:9/"), token: "x".into() });
    b.later(299_000);
    b.looks();
    assert_eq!(b.addon.running(), 1);
    b.later(2_000);
    b.until("no answer for five minutes", |s| matches!(&s.part, Part::Installed { run: Run::Not { why: Why::NotAnswered }, .. }) && b.addon.running() == 0);
    // The app again: a new start asks first.
    b.again();
    b.looks();
    assert_eq!((b.addon.running(), matches!(b.status().part, Part::Installed { .. })), (0, true));
}

/// The policy's end, once seen, is not undone by a clock set back, nor by the app's next start: a newer policy does it.
#[test]
fn a_policy_s_end_stays_seen() {
    let mut b = Bench::new(IN);
    let package = b.installed("1.2.0", 4);
    b.later(31 * DAY as u64);
    b.until("over", |_| b.addon.running() == 0);
    b.time.0.store(NOW as u64 + 1000, Ordering::SeqCst);
    b.again();
    b.ask_again();
    b.until("still over", |s| matches!(&s.part, Part::Installed { run: Run::Not { why: Why::Over }, .. }));
    assert_eq!(b.addon.running(), 0);
    b.serving.offers(&b.policy(2, &[&package]), None);
    b.ask_again();
    b.until("a newer policy", |s| matches!(&s.part, Part::Installed { run: Run::Running, .. }));
}

/// Its files are read again at each start: changed, added to, or gone, it is not started, and that is said.
#[test]
fn files_that_are_not_the_verified_ones_are_not_started() {
    type Does = fn(&std::path::Path);
    let cases: [(&str, Does); 6] = [
        ("its signed manifest gone", |f| std::fs::remove_file(f.join("manifest.json")).unwrap()),
        ("changed", |f| std::fs::write(f.join("orbiters-bridge.exe"), b"another").unwrap()),
        ("another of the same length", |f| {
            let mut bytes = std::fs::read(f.join("orbiters-bridge.exe")).unwrap();
            bytes[3] ^= 1;
            std::fs::write(f.join("orbiters-bridge.exe"), bytes).unwrap();
        }),
        ("one more", |f| std::fs::write(f.join("version.dll"), b"a library").unwrap()),
        ("one gone", |f| std::fs::remove_file(f.join("THIRD-PARTY.txt")).unwrap()),
        ("another name of it", |f| std::fs::hard_link(f.join("orbiters-bridge.exe"), f.parent().unwrap().parent().unwrap().join("elsewhere.exe")).unwrap()),
    ];
    for (what, does) in cases {
        let b = Bench::new(IN);
        let package = b.installed("1.2.0", 4);
        b.word(|w| w.enabled = false);
        b.until("off", |_| b.addon.running() == 0);
        does(&b.kept(&package));
        let started = b.addon.started.lock().unwrap().len();
        b.word(|w| w.enabled = true);
        b.until(what, |s| matches!(&s.part, Part::Installed { run: Run::Not { why: Why::Files }, .. }));
        assert_eq!(b.addon.started.lock().unwrap().len(), started, "{what}");
    }
    // The manifest beside them is signed, or it is none.
    let b = Bench::new(IN);
    let package = b.installed("1.2.0", 4);
    b.word(|w| w.enabled = false);
    b.until("off", |_| b.addon.running() == 0);
    std::fs::write(b.kept(&package).join("manifest.json"), sign("addon", &json!({ "version": "9.9.9" }), &pair(9))).unwrap();
    let mut b = b;
    b.again();
    b.word(|w| w.enabled = true);
    b.ask_again();
    b.looks();
    assert_eq!(b.addon.running(), 0);
}

/// It ends by itself: started again, and left alone a while when that is all it does. One that is not the one started, or speaks another
/// protocol, is ended.
#[test]
fn one_that_ends_is_started_again_and_then_left_alone() {
    let b = Bench::new(IN);
    b.installed("1.2.0", 4);
    for n in 1..=ENDS_MOST {
        assert_eq!(b.addon.running(), 1);
        b.addon.raves();
        b.until("ended", |_| b.addon.running() == 0 || b.addon.started.lock().unwrap().len() > n);
        if n < ENDS_MOST {
            b.manager.lock().rest_until = None;
            b.until("again", |s| matches!(&s.part, Part::Installed { run: Run::Running, .. }) && b.addon.started.lock().unwrap().len() == n + 1);
        }
    }
    let shown = b.until("left alone", |s| matches!(&s.part, Part::Installed { run: Run::Not { why: Why::Ends { .. } }, .. }));
    assert!(shown.address.is_none() && b.manager.lock().rest_until.is_some_and(|t| t > Instant::now() + Duration::from_secs(60)));
    for (wrong, why) in [("another protocol", Some(Why::Protocol)), ("a stranger", Some(Why::Files)), ("ends at once", None), ("does not start", None)] {
        let b = Bench::new(IN);
        *b.addon.wrong.lock().unwrap() = Some(wrong);
        let package = b.package("1.2.0", 4);
        b.serving.offers(&b.policy(1, &[&package]), Some(&package));
        b.until("offered", |s| matches!(s.part, Part::Offered { .. }));
        b.command(Command::Install);
        let shown = b.until(wrong, |s| matches!(&s.part, Part::Installed { run: Run::Not { .. }, .. }));
        let Part::Installed { run: Run::Not { why: said }, .. } = shown.part else { panic!() };
        assert!(why.map_or(matches!(said, Why::Ends { .. }), |why| why == said), "{wrong}: {said:?}");
        assert!(shown.address.is_none() && b.addon.running() == 0 || wrong == "does not start", "{wrong}");
    }
}

/// Another identity of the same member goes on with it, in a session of its own. Signing out, another account, or another environment
/// ends it and takes it off this computer at once: nothing is kept for next time (review #3).
#[test]
fn another_account_or_environment_has_none_of_it() {
    let b = Bench::new(IN);
    let package = b.installed("1.2.0", 4);
    let asked = b.serving.manifests();
    b.word(|w| w.epoch = Some(2));
    b.until("asked as the other", |_| b.serving.manifests() > asked);
    b.until("running for the other", |_| b.addon.started.lock().unwrap().len() == 2 && b.addon.running() == 1);
    assert_eq!(b.app.sessions.lock().unwrap().len(), 2, "a session of its own");
    assert!(b.kept(&package).exists());
    b.app.signed_out.store(true, Ordering::SeqCst);
    b.word(|w| (w.epoch, w.allowed) = (None, false));
    b.until("signed out: taken off", |s| !s.part.installed() && b.addon.running() == 0 && !b.kept(&package).exists());

    let b = Bench::new(IN);
    let package = b.installed("1.2.0", 4);
    *b.app.member.lock().unwrap() = Some("member two".into());
    b.word(|w| w.epoch = Some(2));
    b.until("another account: taken off", |s| !s.part.installed() && b.addon.running() == 0 && !b.kept(&package).exists());

    let b = Bench::new(IN);
    let package = b.installed("1.2.0", 4);
    *b.app.environment.lock().unwrap() = Environment::Prod;
    b.word(|w| (w.epoch, w.allowed) = (Some(3), true));
    b.until("the other environment: taken off", |s| !s.part.installed() && b.addon.running() == 0 && !b.kept(&package).exists());
    b.looks();
    assert_eq!(b.addon.running(), 0);
    assert!(!b.dir.join("add-on/Dev/packages").exists() && !b.dir.join("add-on/Dev/granted.json").exists(), "nothing of the other environment's is left");
}

/// Review #3: Orbiters' no (the feature service's, the manifest route out of reach) takes it off this computer at once, and a start
/// after that finds nothing. No answer alone keeps it for [`OFFLINE_KEEP`] after the last yes, across a restart, and no longer.
#[test]
fn a_no_takes_it_off_at_once_and_no_answer_only_after_a_while() {
    let b = Bench::new(IN);
    let package = b.installed("1.2.0", 4);
    b.serving.says(503);
    b.app.refused.store(true, Ordering::SeqCst);
    b.word(|w| w.allowed = false);
    b.until("a no: taken off", |s| !s.part.installed() && b.addon.running() == 0 && !b.kept(&package).exists());
    let mut b = b;
    b.again();
    b.looks();
    assert!(!b.status().part.installed() && !b.kept(&package).exists());

    let mut b = Bench::new(IN);
    let package = b.installed("1.2.0", 4);
    b.serving.says(503);
    b.word(|w| w.allowed = false);
    b.until("no answer: ended", |_| b.addon.running() == 0);
    b.later(OFFLINE_KEEP.as_millis() as u64 - 60_000);
    b.again();
    b.looks();
    assert!(b.status().part.installed() && b.kept(&package).exists(), "kept a while without an answer");
    b.later(120_000);
    b.until("no yes for too long: taken off", |s| !s.part.installed() && !b.kept(&package).exists());
}

/// Review #5: the app's end while a start is under way waits for it (a while at most), and what that start made is ended, never let
/// run on.
#[test]
fn a_start_under_way_at_the_end_is_ended_with_the_app() {
    let b = Bench::new(IN);
    b.installed("1.2.0", 4);
    let (go, slow) = std::sync::mpsc::channel();
    *b.addon.slow.lock().unwrap() = Some(slow);
    b.addon.raves();
    b.until("ended", |_| b.addon.running() == 0);
    b.manager.lock().rest_until = None;
    b.until("starting again", |_| b.manager.lock().starting && b.addon.started.lock().unwrap().len() == 2);
    let manager = b.manager.clone();
    let ending = std::thread::spawn(move || manager.shutdown());
    std::thread::sleep(Duration::from_millis(300));
    assert!(!ending.is_finished(), "the end waits for the start under way");
    go.send(()).unwrap();
    ending.join().unwrap();
    assert!(!b.manager.lock().starting && b.manager.lock().running.is_none());
    assert_eq!(b.addon.running(), 0, "what the start made was ended");
}

/// A newer one is offered beside the one that runs, and takes its place when the person says so; never a lower one.
#[test]
fn a_newer_one_takes_its_place_when_the_person_says_and_never_a_lower_one() {
    let b = Bench::new(IN);
    let first = b.installed("1.2.0", 4);
    let newer = b.package("1.3.0", 5);
    b.serving.offers(&b.policy(2, &[&first, &newer]), Some(&newer));
    b.ask_again();
    b.until("offered", |s| s.part == Part::Installed { version: "1.2.0".into(), run: Run::Running, update: Some("1.3.0".into()) });
    b.command(Command::Install);
    b.until("in its place", |s| s.part == Part::Installed { version: "1.3.0".into(), run: Run::Running, update: None } && b.addon.running() == 1);
    assert_eq!(b.addon.started.lock().unwrap().last(), Some(&newer.files[0]));
    let lower = b.package("1.2.5", 6);
    b.serving.offers(&b.policy(3, &[&newer, &lower]), Some(&lower));
    b.ask_again();
    b.looks();
    assert!(matches!(&b.status().part, Part::Installed { update: None, .. }));
    // Taken off: its files go, and nothing lower comes back.
    b.command(Command::Uninstall);
    b.until("taken off", |s| !s.part.installed() && b.addon.running() == 0);
    b.until("its files are gone", |_| {
        let _ = b.manager.lock().store.remove(&newer.digest);
        !b.kept(&newer).exists()
    });
    b.ask_again();
    b.looks();
    assert!(!matches!(b.status().part, Part::Offered { .. }), "{:?}", b.status().part);
    b.serving.offers(&b.policy(4, &[&newer]), Some(&newer));
    b.ask_again();
    b.until("the same again", |s| matches!(&s.part, Part::Offered { version, .. } if version == "1.3.0"));
}

/// What is kept, spoilt or gone: what is installed stays, and runs only by an answer of this session; nothing lower than it comes.
#[test]
fn what_is_kept_spoilt_fails_closed() {
    for spoil in [(|f| std::fs::write(f, b"{ not json").unwrap()) as fn(PathBuf), |f| std::fs::remove_file(f).unwrap(), |f| std::fs::write(f, br#"{"policy":null,"ended":false,"seen":0,"highest":null,"installed":null,"more":1}"#).unwrap()] {
        let mut b = Bench::new(IN);
        let package = b.installed("1.2.0", 4);
        b.manager.shutdown();
        spoil(b.dir.join("add-on/Dev/state.json"));
        b.serving.says(503);
        b.again();
        b.looks();
        assert!(matches!(&b.status().part, Part::Installed { version, .. } if version == "1.2.0") && b.addon.running() == 0);
        let lower = b.package("1.1.0", 3);
        b.serving.offers(&b.policy(1, &[&package, &lower]), Some(&lower));
        b.ask_again();
        b.until("running", |s| matches!(&s.part, Part::Installed { run: Run::Running, update: None, .. }));
        assert!(b.kept(&package).exists());
    }
}

// ---- without it ----

/// A first start, whatever an old settings file says: nothing listens, no keys are made, no agent's program is run, and an account
/// without it sees no card.
#[test]
fn a_fresh_computer_has_no_trace_of_it() {
    for enabled in [false, true] {
        let b = Bench::new(Authority { enabled, ..SIGNED_OUT });
        for _ in 0..3 {
            b.manager.tick();
        }
        assert_eq!((b.manager.door.port(), b.file().exists()), (None, false), "on: {enabled}");
        let shown = b.status();
        assert!(!shown.shown() && shown.part == Part::None && !shown.allowed, "{shown:?}");
        // Even a press an older window makes adds nothing.
        for command in [Command::CheckClients, Command::Client { client: Client::ClaudeCode, change: Change::Add }, Command::NewToken, Command::Pause, Command::Resume, Command::AllowScreenRecording, Command::Install, Command::Uninstall, Command::CancelInstall] {
            b.command(command);
        }
        b.looks();
        assert!(b.agent.asked.lock().unwrap().is_empty(), "no agent's program was run");
        assert!(b.serving.asked.lock().unwrap().is_empty() && !b.file().exists() && !b.dir.join("add-on").exists(), "signed out: the server is not asked");
        assert!(b.app.sessions.lock().unwrap().is_empty(), "no session of the host's is open");
    }
}

/// A computer it was on: the address the agents know answers at once, whoever is signed in; the keys, the agents' entries and their
/// settings are as they were. Stop closes it.
#[test]
fn an_agent_added_before_still_finds_its_address_until_it_is_turned_off() {
    let b = Bench::new(Authority { enabled: true, ..SIGNED_OUT });
    // A port that is free: the one a client was given.
    let port = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap().port();
    DoorKeys { port, token: "t0ken".into() }.save(&b.file()).unwrap();
    let before = std::fs::read(b.file()).unwrap();
    b.manager.tick();
    assert_eq!(b.manager.door.port(), Some(port));
    assert!(b.status().listening && b.status().shown() && !b.status().allowed && b.status().token.is_none());
    assert_eq!(std::fs::read(b.file()).unwrap(), before, "its keys are left as they are");
    assert_eq!(mcp_at(port, "t0ken", "tools/call", json!({ "name": "x", "arguments": {} })).1["result"]["structuredContent"]["code"], "bridge_not_installed");
    b.looks();
    assert!(b.agent.asked.lock().unwrap().is_empty(), "a start runs no agent's program");
    // Settings looks at the agents, and takes it away from one.
    *b.agent.entry.lock().unwrap() = Some(Entry { address: Some(address_of(port)), token: Some("t0ken".into()), ..Default::default() });
    b.command(Command::CheckClients);
    b.until("looked at", |s| s.clients.iter().any(|c| c.registration == Registration::Added && !c.busy));
    b.command(Command::Client { client: Client::ClaudeCode, change: Change::Add });
    b.command(Command::Client { client: Client::ClaudeCode, change: Change::Remove });
    b.until("taken away", |s| s.clients.iter().any(|c| c.registration == Registration::NotAdded && !c.busy));
    assert!(b.agent.entry.lock().unwrap().is_none() && !b.agent.asked.lock().unwrap().contains(&"add"));
    // The app turns the setting off, then says so.
    b.word(|w| w.enabled = false);
    b.command(Command::Stop);
    assert_eq!((b.manager.door.port(), b.status().listening), (None, false));
    assert!(b.status().shown() && b.status().saved, "its keys are still here: what a client has of it can be looked at and taken away");
    assert!(b.file().exists(), "the keys stay for when it is there again");
}

/// Installed, and it does not run (its policy disabled it; a no of the route would take it off): a client is told that, and not that
/// there is none.
#[test]
fn a_client_is_told_when_it_is_installed_and_does_not_run() {
    let b = Bench::new(IN);
    let package = b.installed("1.2.0", 4);
    let (port, token) = (b.manager.door.port().unwrap(), b.status().token.unwrap());
    b.serving.offers(&policy(2, &[&package], &b.key, |v| v["disabled"] = json!(true)), None);
    b.ask_again();
    b.until("ended", |s| b.addon.running() == 0 && s.address.is_none());
    assert_eq!(b.manager.door.port(), Some(port), "the same address");
    let (_, body) = mcp_at(port, &token, "tools/call", json!({ "name": "x", "arguments": {} }));
    assert_eq!(body["result"]["structuredContent"]["code"], "bridge_not_running");
    assert_eq!(mcp_at(port, &token, "tools/list", json!({})).1["result"]["tools"], json!([]));
}

/// The port taken meanwhile: another, kept, and only the agents that have it are told. A new token is told to them too.
#[test]
fn a_port_that_moved_and_a_new_token_are_told_to_the_agents_that_have_it() {
    let taken = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = taken.local_addr().unwrap().port();
    for has_it in [true, false] {
        let b = Bench::new(Authority { enabled: true, ..SIGNED_OUT });
        DoorKeys { port, token: "t0ken".into() }.save(&b.file()).unwrap();
        if has_it {
            *b.agent.entry.lock().unwrap() = Some(Entry { address: Some(address_of(port)), token: Some("t0ken".into()), ..Default::default() });
        }
        b.manager.tick();
        let moved = b.manager.door.port().expect("it answers on another");
        assert_ne!(moved, port);
        assert_eq!(DoorKeys::load(&b.file()).unwrap(), Some(DoorKeys { port: moved, token: "t0ken".into() }));
        b.until("told", |s| s.clients.iter().all(|c| c.registration == if has_it { Registration::Added } else { Registration::NotAdded } && !c.busy));
        let entry = b.agent.entry.lock().unwrap().clone();
        assert_eq!(entry.and_then(|e| e.address), has_it.then(|| address_of(moved)));
    }
    let b = Bench::new(IN);
    b.installed("1.2.0", 4);
    let token = b.status().token.unwrap();
    b.command(Command::Client { client: Client::ClaudeCode, change: Change::Add });
    b.until("added", |s| s.clients.iter().any(|c| c.registration == Registration::Added && !c.busy));
    b.command(Command::NewToken);
    let shown = b.until("a new token", |s| s.token.as_ref().is_some_and(|t| *t != token));
    assert_eq!(mcp_at(b.manager.door.port().unwrap(), &token, "tools/list", json!({})).0, 401);
    assert_eq!(mcp(&shown, "tools/list", json!({})).0, 200);
    b.until("told of it", |_| b.agent.entry.lock().unwrap().as_ref().and_then(|e| e.token.clone()) == shown.token);
}

/// A press that has nothing to reset makes nothing; keys that cannot be read are said, and reset only by the person.
#[test]
fn unreadable_keys_are_said_and_reset_only_by_the_person() {
    let b = Bench::new(Authority { enabled: true, ..SIGNED_OUT });
    b.manager.tick();
    b.command(Command::ResetToken);
    assert!(!b.file().exists(), "no keys are made where there were none");
    std::fs::write(b.file(), b"sealed by another user").unwrap();
    let mut b = b;
    b.again();
    b.manager.tick();
    let shown = b.status();
    assert!(shown.keys_unreadable && shown.problem.is_some() && shown.shown() && !shown.listening);
    assert_eq!(std::fs::read(b.file()).unwrap(), b"sealed by another user");
    b.command(Command::ResetToken);
    assert!(b.manager.door.port().is_some() && !b.status().keys_unreadable && b.status().problem.is_none());
    assert!(std::fs::read_dir(&b.dir).unwrap().flatten().any(|e| e.file_name().to_string_lossy().contains(".unreadable-")), "kept aside");
    // Read, there is nothing to reset.
    let token = DoorKeys::load(&b.file()).unwrap().unwrap().token;
    b.command(Command::ResetToken);
    assert_eq!(DoorKeys::load(&b.file()).unwrap().unwrap().token, token);
    // The app quitting closes it, and nothing opens it again.
    b.manager.shutdown();
    b.manager.tick();
    assert_eq!(b.manager.door.port(), None);
}

/// A stopped computer slept: what was answered before does not count after.
#[test]
fn a_sleep_asks_again_before_anything_goes_on() {
    let b = Bench::new(IN);
    b.installed("1.2.0", 4);
    b.serving.says(503);
    b.manager.lock().looked = Instant::now() - Duration::from_secs(60);
    b.until("asleep since", |_| b.addon.running() == 0);
}

/// Granted to the account, it is added to the installation by itself: fetched, checked, installed and started with no press; an update
/// takes its place the same way, and never a lower one.
#[test]
fn granted_it_is_added_and_updated_by_itself() {
    let b = Bench::automatic(IN);
    let first = b.package("1.2.0", 4);
    b.serving.offers(&b.policy(1, &[&first]), Some(&first));
    let shown = b.until("running", |s| matches!(&s.part, Part::Installed { run: Run::Running, .. }) && s.listening && s.token.is_some());
    assert_eq!(shown.part, Part::Installed { version: "1.2.0".into(), run: Run::Running, update: None });
    assert_eq!(b.addon.started.lock().unwrap().as_slice(), [first.files[0].clone()]);
    assert_eq!(mcp(&shown, "tools/call", json!({ "name": "x", "arguments": {} })).1["result"]["structuredContent"]["called"], "x");
    let newer = b.package("1.3.0", 5);
    b.serving.offers(&b.policy(2, &[&first, &newer]), Some(&newer));
    b.ask_again();
    b.until("updated", |s| s.part == Part::Installed { version: "1.3.0".into(), run: Run::Running, update: None } && b.addon.running() == 1);
    assert_eq!(b.addon.started.lock().unwrap().last(), Some(&newer.files[0]));
    b.until("the older one's files are gone", |_| !b.kept(&first).exists());
    assert!(b.kept(&newer).exists());
    let lower = b.package("1.2.5", 6);
    b.serving.offers(&b.policy(3, &[&newer, &lower]), Some(&lower));
    b.ask_again();
    b.looks();
    assert_eq!(b.status().part, Part::Installed { version: "1.3.0".into(), run: Run::Running, update: None });
    assert_eq!(b.addon.started.lock().unwrap().last(), Some(&newer.files[0]), "never a lower one");
}

/// One file of `folder`, opened as a running program's own file is: nobody removes it while it is held (on Windows).
fn hold(folder: &std::path::Path) -> Option<std::fs::File> {
    let file = std::fs::read_dir(folder).ok()?.flatten().map(|e| e.path()).find(|p| p.is_file())?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        // FILE_SHARE_READ only: no delete.
        std::fs::OpenOptions::new().read(true).share_mode(1).open(file).ok()
    }
    #[cfg(not(windows))]
    std::fs::File::open(file).ok()
}

/// Not granted to the account (as the app knows it), nothing is asked or fetched, whatever a server would offer.
#[test]
fn not_granted_nothing_is_asked_or_fetched() {
    let b = Bench::automatic(Authority { allowed: false, ..IN });
    let package = b.package("1.2.0", 4);
    b.serving.offers(&b.policy(1, &[&package]), Some(&package));
    b.looks();
    assert_eq!((b.serving.manifests(), b.serving.fetched(), b.addon.running()), (0, 0, 0));
    assert_eq!(b.status().part, Part::None);
}

/// Withdrawn (the feature taken back, the release called off: the route's one answer, a no), it ends and is taken off this computer,
/// whether the app still believed it granted or had heard the grant was gone.
#[test]
fn withdrawn_it_is_taken_off_this_computer() {
    for (what, status, granted) in [("the route says no", 404, true), ("not for this account", 403, true), ("the grant gone first", 404, false)] {
        let b = Bench::automatic(IN);
        let package = b.package("1.2.0", 4);
        b.serving.offers(&b.policy(1, &[&package]), Some(&package));
        b.until("running", |s| matches!(&s.part, Part::Installed { run: Run::Running, .. }));
        assert!(b.kept(&package).exists());
        if !granted {
            b.word(|w| w.allowed = false);
            b.until("ended", |_| b.addon.running() == 0);
        }
        // A program's own file cannot be removed while it runs: held here as Windows holds it, the folder outlives the taking off,
        // and goes by itself once let go (2026-12-04: the add-on's program was left on a computer after the grant was withdrawn).
        let held = hold(&b.kept(&package));
        b.serving.says(status);
        b.ask_again();
        b.until(what, |s| s.part == Part::None && s.address.is_none() && b.addon.running() == 0);
        b.looks();
        #[cfg(windows)]
        assert!(held.is_some() && b.kept(&package).exists(), "{what}: held, it is still there");
        drop(held);
        b.until("its files are gone", |_| !b.kept(&package).exists());
        // And it stays off: nothing comes back by itself while the answer is no.
        b.looks();
        assert_eq!((b.status().part, b.addon.started.lock().unwrap().len()), (Part::None, 1), "{what}");
        // Granted again later, it comes back.
        b.word(|w| w.allowed = true);
        b.serving.offers(&b.policy(2, &[&package]), Some(&package));
        b.ask_again();
        b.until("back", |s| matches!(&s.part, Part::Installed { run: Run::Running, .. }));
    }
}

/// What is offered and not taken is said, with why, and nothing of it is fetched or started: a package not signed by the key the app
/// believes, then (once one runs) a lower one.
#[test]
fn what_is_refused_is_said() {
    let b = Bench::automatic(IN);
    let stranger = package("1.2.0", 4, &pair(9), |_| {});
    b.serving.offers(&b.policy(1, &[&stranger]), Some(&stranger));
    let shown = b.until("said", |s| s.install_failed.is_some());
    assert!(shown.install_failed.unwrap().contains("not signed"));
    b.looks();
    assert_eq!((b.serving.fetched(), b.addon.started.lock().unwrap().len()), (0, 0));
    // A good one next: the refusal is no longer said, and it is installed.
    let good = b.package("1.2.0", 4);
    b.serving.offers(&b.policy(2, &[&good]), Some(&good));
    b.ask_again();
    b.until("installed", |s| matches!(&s.part, Part::Installed { run: Run::Running, .. }) && s.install_failed.is_none());
    let lower = b.package("1.1.0", 5);
    b.serving.offers(&b.policy(3, &[&good, &lower]), Some(&lower));
    b.ask_again();
    let shown = b.until("the lower one said", |s| s.install_failed.is_some());
    assert!(shown.install_failed.as_deref().unwrap().contains("not newer"), "{shown:?}");
    assert_eq!(shown.part, Part::Installed { version: "1.2.0".into(), run: Run::Running, update: None });
}
