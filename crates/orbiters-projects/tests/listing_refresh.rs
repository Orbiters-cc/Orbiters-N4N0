//! Orbiters' own listings asked again on their own (batch 1201 F: a Toolkit release did not show in the Unity projects tab for up
//! to half an hour): one conditional request per listing, "not modified" costing nothing, and the person's other repositories
//! left as they are. Against loopback repositories (no request leaves the computer).
use orbiters_test_disk as _;
use orbiters_projects::vpm;
use serde_json::json;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Listings by path: (their ETag, their body), and how many times each was asked for.
#[derive(Default)]
struct Files {
    served: HashMap<String, (String, Vec<u8>)>,
    asked: HashMap<String, usize>,
}

struct Server {
    base: String,
    files: Arc<Mutex<Files>>,
    stop: Arc<AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(w) = self.worker.take() {
            w.join().unwrap();
        }
    }
}

impl Server {
    /// Puts a listing with `id`'s package `name` at these versions at `/<file>`, under a new ETag.
    fn put(&self, file: &str, id: &str, name: &str, versions: &[&str]) {
        let mut by_version = serde_json::Map::new();
        for v in versions {
            by_version.insert(v.to_string(), json!({"name": name, "version": v, "displayName": name, "url": format!("{}/zip/{name}/{v}.zip", self.base)}));
        }
        let listing = json!({"id": id, "name": id, "url": format!("{}/{file}", self.base), "packages": {name: {"versions": by_version}}});
        let mut files = self.files.lock().unwrap();
        let etag = format!("\"{}-{}\"", file, versions.join("-"));
        files.served.insert(format!("/{file}"), (etag, serde_json::to_vec(&listing).unwrap()));
    }
    fn asked(&self, file: &str) -> usize {
        self.files.lock().unwrap().asked.get(&format!("/{file}")).copied().unwrap_or(0)
    }
}

/// Answers `If-None-Match` with 304 when the listing did not change, as Orbiters' server does.
fn serve() -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (files, stop) = (Arc::new(Mutex::new(Files::default())), Arc::new(AtomicBool::new(false)));
    let (shared, stopped) = (files.clone(), stop.clone());
    let worker = std::thread::spawn(move || {
        while !stopped.load(Ordering::Relaxed) {
            let (mut stream, _) = match listener.accept() {
                Ok(v) => v,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                    continue;
                }
                Err(e) => panic!("{e}"),
            };
            stream.set_nonblocking(false).unwrap();
            stream.set_read_timeout(Some(std::time::Duration::from_secs(3))).unwrap();
            let (mut data, mut buf) = (vec![], [0; 2048]);
            while !data.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = stream.read(&mut buf).unwrap_or(0);
                if n == 0 {
                    break;
                }
                data.extend_from_slice(&buf[..n]);
            }
            let request = String::from_utf8_lossy(&data).to_string();
            let path = request.split_whitespace().nth(1).unwrap_or_default().to_string();
            let since = request.lines().find_map(|l| l.split_once(':').filter(|(k, _)| k.trim().eq_ignore_ascii_case("if-none-match")).map(|(_, v)| v.trim().to_string()));
            let answer = {
                let mut files = shared.lock().unwrap();
                *files.asked.entry(path.clone()).or_default() += 1;
                match files.served.get(&path) {
                    Some((etag, _)) if since.as_deref() == Some(etag.as_str()) => format!("HTTP/1.0 304 Not Modified\r\nETag: {etag}\r\nConnection: close\r\n\r\n").into_bytes(),
                    Some((etag, body)) => {
                        let mut out = format!("HTTP/1.0 200 OK\r\nETag: {etag}\r\nContent-Length: {}\r\nConnection: close\r\nContent-Type: application/json\r\n\r\n", body.len()).into_bytes();
                        out.extend_from_slice(body);
                        out
                    }
                    None => b"HTTP/1.0 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
                }
            };
            let _ = stream.write_all(&answer);
            let _ = stream.flush();
            let _ = stream.shutdown(std::net::Shutdown::Write);
        }
    });
    Server { base, files, stop, worker: Some(worker) }
}

fn vcc(root: &Path) {
    orbiters_projects::write_json(&root.join("vrc-get/settings.json"), &json!({"ignoreOfficialRepository":true,"ignoreCuratedRepository":true})).unwrap();
    orbiters_projects::write_json(&root.join("vrc-get/gui-config.json"), &json!({"guiHiddenRepositories":[]})).unwrap();
}

fn versions(view: &vpm::View, name: &str) -> Vec<String> {
    view.packages.iter().find(|p| p.name == name).map(|p| p.versions.clone()).unwrap_or_default()
}

#[test]
fn only_the_wanted_listings_are_asked_again_and_a_new_version_shows_at_once() {
    let server = serve();
    server.put("ours.json", "test.ours", "test.toolkit", &["0.5.6"]);
    server.put("theirs.json", "test.theirs", "test.other", &["1.0.0"]);
    let root = tempfile::tempdir().unwrap();
    vcc(root.path());
    let ours = |url: &url::Url| url.path() == "/ours.json";
    let rt = orbiters_projects::runtime().unwrap();
    rt.block_on(async {
        vpm::add_repo(root.path(), &format!("{}/ours.json", server.base), Default::default()).await.unwrap();
        vpm::add_repo(root.path(), &format!("{}/theirs.json", server.base), Default::default()).await.unwrap();
        let (ours_before, theirs_before) = (server.asked("ours.json"), server.asked("theirs.json"));

        // Nothing published since: "not modified", nothing written.
        assert!(!vpm::refresh_listings(root.path(), ours).await.unwrap());
        assert_eq!(server.asked("ours.json"), ours_before + 1);

        // A release of ours and one of theirs: ours shows at the next look, theirs keeps its own interval.
        server.put("ours.json", "test.ours", "test.toolkit", &["0.5.6", "0.5.7"]);
        server.put("theirs.json", "test.theirs", "test.other", &["1.0.0", "1.1.0"]);
        assert!(vpm::refresh_listings(root.path(), ours).await.unwrap());
        assert_eq!(server.asked("theirs.json"), theirs_before, "another repository is never asked by this look");
        let view = vpm::view(root.path(), None, false).await.unwrap();
        assert_eq!(versions(&view, "test.toolkit"), ["0.5.7", "0.5.6"]);
        assert_eq!(versions(&view, "test.other"), ["1.0.0"], "theirs as it was cached");

        // The whole refresh (Check for updates, the half hour) still asks every repository.
        let view = vpm::view(root.path(), None, true).await.unwrap();
        assert_eq!(versions(&view, "test.other"), ["1.1.0", "1.0.0"]);

        // A computer without Orbiters' repository: nothing asked.
        let none = tempfile::tempdir().unwrap();
        vcc(none.path());
        assert!(!vpm::refresh_orbiters(none.path()).await.unwrap());
    });
}

#[test]
fn orbiters_listings_are_told_from_others() {
    let is = |u: &str| vpm::is_orbiters_listing(&url::Url::parse(u).unwrap());
    assert!(is(vpm::ORBITERS_REPOSITORY));
    assert!(is("https://orbiters.cc/vpm/artist/index.json"));
    assert!(is("https://api.orbiters.cc/vpm/orbiters/index.json"));
    assert!(is("http://127.0.0.1:4100/vpm/orbiters/index.json"));
    assert!(!is("https://vrchat.github.io/packages/index.json"));
    assert!(!is("https://orbiters.cc.example.com/vpm/x/index.json"));
    assert!(!is("http://127.0.0.1:4101/vpm/orbiters/index.json"));
    assert!(!is("https://orbiters.cc/files/index.json"));
}
