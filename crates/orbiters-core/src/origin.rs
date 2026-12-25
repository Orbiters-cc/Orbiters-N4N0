//! A credential goes to the origin it was issued by and to no other (verify3-r21 B2).
//!
//! Every Orbiters credential this process learns (read from an account file, handed out by a sign-in, confirmed by a
//! check) is noted here with the origin it belongs to ([`issued`]), and every HTTP client that may carry one refuses, in
//! the client itself and before anything is sent, a request whose bearer credential is not its destination's
//! ([`guard`]): whatever the callers paired. A credential nobody noted reaches no Orbiters environment at all.

use crate::locks::*;
use crate::account::Server;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

/// The origins each credential was issued by (a digest of it).
static ISSUED: Mutex<Option<HashMap<[u8; 32], HashSet<String>>>> = Mutex::new(None);

fn digest(token: &str) -> [u8; 32] {
    Sha256::digest(token.trim().as_bytes()).into()
}

/// `https://host:port` of `url` (its default port written out), `None` for what is not an http(s) address.
pub fn of(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    let default = match scheme.as_str() {
        "https" => 443,
        "http" => 80,
        _ => return None,
    };
    let authority = rest.split(['/', '?', '#']).next()?.rsplit('@').next()?.to_ascii_lowercase();
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) if !host.ends_with(':') && port.bytes().all(|c| c.is_ascii_digit()) && !port.is_empty() => (host.to_string(), port.parse::<u16>().ok()?),
        _ => (authority, default),
    };
    (!host.is_empty()).then(|| format!("{scheme}://{host}:{port}"))
}

/// `token` was issued by the server at `base`: it goes there only.
pub fn issued(token: &str, base: &str) {
    let (Some(origin), false) = (of(base), token.trim().is_empty()) else { return };
    ISSUED.locked().get_or_insert_default().entry(digest(token)).or_default().insert(origin);
}

/// The server at `base` gave or confirmed `token`: it is that environment's. (A stand-in's made-up ones belong to no
/// environment, and reach none.)
pub fn answered(token: &str, base: &str) {
    if of(base).is_some_and(|origin| is_environment(&origin)) {
        issued(token, base);
    }
}

/// Whether `origin` is one of Orbiters' environments.
fn is_environment(origin: &str) -> bool {
    [Server::Production, Server::Development].iter().any(|s| of(s.api()).as_deref() == Some(origin))
}

/// Whether a request to `url` may carry `token`.
pub fn allowed(token: &str, url: &str) -> bool {
    let Some(origin) = of(url) else { return false };
    match ISSUED.locked().as_ref().and_then(|all| all.get(&digest(token))) {
        Some(origins) => origins.contains(&origin),
        // Of unknown origin: never to an environment of Orbiters (a stand-in's own address takes its made-up ones).
        None => !is_environment(&origin),
    }
}

/// Why a request was not sent.
#[derive(Debug)]
pub struct OtherOrigin {
    /// Where it would have gone.
    pub origin: String,
}

impl std::fmt::Display for OtherOrigin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(orbiters_i18n::tr("This Orbiters account belongs to another environment: nothing was sent."))
    }
}

impl std::error::Error for OtherOrigin {}

/// The HTTP clients' middleware: a request whose bearer credential is not its destination's is refused here, before a
/// connection is made.
pub fn guard(request: ureq::http::Request<ureq::SendBody>, next: ureq::middleware::MiddlewareNext) -> Result<ureq::http::Response<ureq::Body>, ureq::Error> {
    let url = request.uri().to_string();
    for value in request.headers().get_all(ureq::http::header::AUTHORIZATION) {
        let Ok(value) = value.to_str() else { continue };
        let Some((scheme, token)) = value.split_once(' ') else { continue };
        if scheme.eq_ignore_ascii_case("bearer") && !allowed(token, &url) {
            return Err(ureq::Error::Other(Box::new(OtherOrigin { origin: of(&url).unwrap_or_default() })));
        }
    }
    next.handle(request)
}

/// A sandboxed run's stand-in for VRChat (`ORBITERS_SANDBOX_VRCHAT=http://127.0.0.1:<port>/`): read, as
/// `ORBITERS_SANDBOX_API` is, only where the app's folders were given (a harness, a sandboxed service), and only an address
/// of this machine's loopback, so that the person's app never follows it. What the memory bench signs in to
/// (`scripts/signed-in-stand-in.py`).
fn stand_in() -> Option<&'static str> {
    crate::paths::roots()?;
    static AT: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    AT.get_or_init(|| std::env::var("ORBITERS_SANDBOX_VRCHAT").ok().filter(|v| crate::account::on_the_loopback(v))).as_deref()
}

/// `ws://127.0.0.1:<port>/`: the stand-in's own live feed, when there is one.
#[cfg(not(target_os = "android"))]
pub(crate) fn stand_in_feed() -> Option<String> {
    stand_in().map(|at| at.replacen("http://", "ws://", 1))
}

/// Where `url` goes at the stand-in `at`: VRChat's hosts' addresses only, their host as the path's first part.
fn moved(url: &str, at: &str) -> Option<String> {
    let rest = url.strip_prefix("https://")?;
    let (host, path) = rest.split_once('/')?;
    matches!(host, "api.vrchat.cloud" | "files.vrchat.cloud" | "assets.vrchat.com").then(|| format!("{at}{host}/{path}"))
}

/// The middleware of the clients that ask VRChat: a request to it goes to the sandbox's stand-in where there is one.
pub fn to_the_stand_in(mut request: ureq::http::Request<ureq::SendBody>, next: ureq::middleware::MiddlewareNext) -> Result<ureq::http::Response<ureq::Body>, ureq::Error> {
    if let Some(uri) = stand_in().and_then(|at| moved(&request.uri().to_string(), at)).and_then(|u| u.parse().ok()) {
        *request.uri_mut() = uri;
    }
    next.handle(request)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::account::Api;
    use std::io::{BufRead as _, Write as _};
    use std::net::{SocketAddr, TcpListener, TcpStream};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::thread::JoinHandle;
    use std::time::Duration;

    struct Probe {
        address: SocketAddr,
        bytes: Arc<AtomicUsize>,
        stopped: Arc<AtomicBool>,
        worker: Option<JoinHandle<()>>,
    }

    impl Probe {
        fn new() -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap();
            let bytes = Arc::new(AtomicUsize::new(0));
            let stopped = Arc::new(AtomicBool::new(false));
            let worker = {
                let (bytes, stopped) = (bytes.clone(), stopped.clone());
                std::thread::spawn(move || {
                    for stream in listener.incoming() {
                        let mut stream = stream.unwrap();
                        if stopped.load(Ordering::Acquire) {
                            break;
                        }
                        stream.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
                        let mut reader = std::io::BufReader::new(&mut stream);
                        let mut header = Vec::new();
                        while let Ok(n) = reader.read_until(b'\n', &mut header) {
                            if n == 0 {
                                break;
                            }
                            bytes.fetch_add(n, Ordering::Relaxed);
                            if header.ends_with(b"\r\n\r\n") {
                                // The caller receives its acknowledgment after the fixture records the request.
                                let _ = stream.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n");
                                break;
                            }
                        }
                    }
                })
            };
            Self { address, bytes, stopped, worker: Some(worker) }
        }

        fn url(&self) -> String {
            format!("http://{}/", self.address)
        }
    }

    impl Drop for Probe {
        fn drop(&mut self) {
            self.stopped.store(true, Ordering::Release);
            // Wake the listener so the probe drops its socket when the test ends.
            let _ = TcpStream::connect(self.address);
            if let Some(worker) = self.worker.take() {
                let _ = worker.join();
            }
        }
    }

    #[test]
    fn only_vrchat_s_own_addresses_go_to_a_sandbox_s_stand_in() {
        let at = "http://127.0.0.1:4555/";
        assert_eq!(moved("https://api.vrchat.cloud/api/1/auth/user?n=1", at).as_deref(), Some("http://127.0.0.1:4555/api.vrchat.cloud/api/1/auth/user?n=1"));
        assert_eq!(moved("https://files.vrchat.cloud/a.png", at).as_deref(), Some("http://127.0.0.1:4555/files.vrchat.cloud/a.png"));
        for other in ["https://api.orbiters.cc/a", "https://api.vrchat.cloud.evil/a", "http://api.vrchat.cloud/a", "https://api.vrchat.cloud", "https://x@api.vrchat.cloud/a"] {
            assert_eq!(moved(other, at), None, "{other}");
        }
    }

    #[test]
    fn origins_are_compared_whole() {
        assert_eq!(of("https://api.orbiters.cc/x?y"), Some("https://api.orbiters.cc:443".into()));
        assert_eq!(of("HTTPS://API.Orbiters.cc:443"), Some("https://api.orbiters.cc:443".into()));
        assert_eq!(of("http://127.0.0.1:4100/a"), Some("http://127.0.0.1:4100".into()));
        assert_eq!(of("https://orbiters.cc@evil.example/"), Some("https://evil.example:443".into()));
        assert_eq!(of("http://[::1]:80/"), Some("http://[::1]:80".into()));
        for no in ["file:///x", "orbiters.cc", "ftp://a/", "https:///x"] {
            assert_eq!(of(no), None, "{no}");
        }
        assert_ne!(of("http://127.0.0.1:4100"), of("http://127.0.0.1:4101"));
        assert_ne!(of("http://api.orbiters.cc:443"), of("https://api.orbiters.cc:443"));
    }

    /// Every client that may carry a credential: not one byte leaves for another origin, whatever the request.
    #[test]
    fn not_a_byte_of_a_credential_leaves_for_another_origin() {
        let at_first = Probe::new();
        let at_second = Probe::new();
        let (first, second) = (at_first.url(), at_second.url());
        issued("orbit-of-first", &first);
        let api = Api::at(&second);
        assert!(api.check("orbit-of-first").is_err());
        assert!(api.member_feature("orbit-of-first", "x").is_err());
        assert!(api.set_language("orbit-of-first", Some("fr")).is_err());
        let guard = Some(Duration::from_secs(60));
        let auth = "Bearer orbit-of-first";
        for agent in [api.agent().clone(), crate::http_agent(guard, guard)] {
            assert!(agent.get(&second).header("Authorization", auth).call().is_err());
            assert!(agent.get(&second).header("authorization", "bearer  orbit-of-first ").call().is_err());
            assert!(agent.post(&second).header("Authorization", auth).send_json(serde_json::json!({ "a": 1 })).is_err());
            // A request with timeouts of its own is the same client's.
            assert!(agent.delete(&second).config().timeout_global(guard).build().header("Authorization", auth).call().is_err());
        }
        assert_eq!(at_second.bytes.load(Ordering::Acquire), 0, "bytes left for another origin");
        // Its own origin gets it and replies after recording what arrived.
        let response = Api::at(&first).agent().get(&first).config().timeout_global(guard).build().header("Authorization", auth).call().unwrap();
        assert_eq!(response.status(), 204);
        assert!(at_first.bytes.load(Ordering::Acquire) > 0);
        // The refusal says so.
        let refused = api.agent().get(&second).header("Authorization", auth).call().unwrap_err();
        assert!(matches!(&refused, ureq::Error::Other(e) if e.downcast_ref::<OtherOrigin>().is_some()), "{refused:?}");
    }

    /// A credential nobody noted goes to no environment; noted for one, not to the other.
    #[test]
    fn an_environment_gets_its_own_credentials_only() {
        for server in [Server::Production, Server::Development] {
            assert!(!allowed("orbit-nobody-knows", &format!("{}n4n0/assistant", server.api())));
        }
        issued("orbit-prod-only", Server::Production.api());
        assert!(allowed("orbit-prod-only", "https://api.orbiters.cc/unity-wizard/token"));
        assert!(!allowed("orbit-prod-only", "http://127.0.0.1:4100/unity-wizard/token"));
        assert!(!allowed("orbit-prod-only", "https://api.orbiters.cc.evil.example/"));
        assert!(!allowed("orbit-prod-only", "http://api.orbiters.cc/"));
    }

    /// Every HTTP client of the app that could carry a credential is guarded: a client is configured in these files only,
    /// and each that sends an Authorization header has the guard.
    #[test]
    fn every_client_that_may_carry_a_credential_is_guarded() {
        // Clients of other servers, which send no Orbiters credential (the speech models', updates, the translator's,
        // VRChat's own API, which has its own sign-in and hosts).
        const OTHERS: &[&str] = &["orbiters-voice/src/main.rs", "orbiters-update/src/net.rs", "orbiters-translate/src/provider.rs", "orbiters-core/src/vrchat_api.rs", "orbiters-core/src/origin.rs"];
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut wrong = Vec::new();
        let mut agents = 0;
        let folders: Vec<_> = std::fs::read_dir(&crates).unwrap().flatten().map(|c| c.path().join("src")).collect();
        for f in folders.iter().flat_map(|src| crate::source::files(src)) {
            let name = f.path.to_string_lossy().replace('\\', "/");
            // All of the app's code in it: tests' own clients, wherever they are, are not the app's.
            let app = f.text.as_str();
            if OTHERS.iter().any(|o| name.ends_with(o)) {
                assert!(!app.contains("\"Authorization\", &format!(\"Bearer") || name.ends_with("vrchat_api.rs"), "{name}");
                continue;
            }
            for (n, _) in app.match_indices("Agent::config_builder()") {
                let statement = app[n..].split(';').next().unwrap_or_default();
                agents += 1;
                if !statement.contains("origin::guard") {
                    wrong.push(format!("{name}: {}", statement.chars().take(120).collect::<String>()));
                }
            }
            for other in ["Agent::new_with_defaults", "Agent::new_with_config", "ureq::get(", "ureq::post(", "ureq::put(", "ureq::delete(", "ureq::patch(", "ureq::head(", "ureq::agent(", "ureq::run("] {
                if app.contains(other) {
                    wrong.push(format!("{name}: {other}"));
                }
            }
        }
        assert!(agents >= 3, "the app's clients are found: {agents}");
        assert!(wrong.is_empty(), "{wrong:#?}");
    }
}
