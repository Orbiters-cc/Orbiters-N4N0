//! Package updates and missing packages' repositories against loopback repositories and disposable projects (no
//! request leaves the computer): which update each package can take (releases or pre-releases, the other packages'
//! ranges, never the VRChat SDK behind the person's back), Update all applied through `vpm::change`, and a project
//! needing packages no repository of the person lists: found in a catalog, the repository added, resolved again.
use orbiters_test_disk as _;
use orbiters_projects::{coherent, missing, updates, vpm};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

/// A ZIP with one stored `package.json`.
fn archive(manifest: &Value) -> Vec<u8> {
    let data = serde_json::to_vec(manifest).unwrap();
    let file = b"package.json";
    let mut crc = 0xffff_ffffu32;
    for b in &data {
        crc ^= *b as u32;
        for _ in 0..8 {
            crc = (crc >> 1) ^ if crc & 1 != 0 { 0xedb88320 } else { 0 };
        }
    }
    let crc = !crc;
    let mut out = vec![];
    let u16s = |out: &mut Vec<u8>, v: u16| out.extend(v.to_le_bytes());
    let u32s = |out: &mut Vec<u8>, v: u32| out.extend(v.to_le_bytes());
    u32s(&mut out, 0x04034b50);
    for n in [20, 0, 0, 0, 0] {
        u16s(&mut out, n);
    }
    for n in [crc, data.len() as u32, data.len() as u32] {
        u32s(&mut out, n);
    }
    u16s(&mut out, file.len() as u16);
    u16s(&mut out, 0);
    out.extend(file);
    out.extend(&data);
    let start = out.len();
    u32s(&mut out, 0x02014b50);
    for n in [20, 20, 0, 0, 0, 0] {
        u16s(&mut out, n);
    }
    for n in [crc, data.len() as u32, data.len() as u32] {
        u32s(&mut out, n);
    }
    for n in [file.len() as u16, 0, 0, 0, 0] {
        u16s(&mut out, n);
    }
    u32s(&mut out, 0);
    u32s(&mut out, 0);
    out.extend(file);
    let len = out.len() - start;
    u32s(&mut out, 0x06054b50);
    for n in [0, 0, 1, 1] {
        u16s(&mut out, n);
    }
    u32s(&mut out, len as u32);
    u32s(&mut out, start as u32);
    u16s(&mut out, 0);
    out
}

struct Server {
    base: String,
    /// A file answered as not found from then on.
    missing: Arc<std::sync::Mutex<Option<String>>>,
    /// A file asked for and never answered.
    silent: Arc<std::sync::Mutex<Option<String>>>,
    /// The files asked for.
    asked: Arc<std::sync::Mutex<Vec<String>>>,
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
/// Serves listings (`/<file>.json`) of `packages` (listing file → name → versions with their dependencies), and the
/// packages' archives.
fn serve(listings: Vec<(&'static str, &'static str, Vec<(&'static str, &'static str, Value)>)>) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let mut files: HashMap<String, Vec<u8>> = HashMap::new();
    for (file, id, packages) in listings {
        let mut by_name: serde_json::Map<String, Value> = Default::default();
        for (name, version, deps) in packages {
            let manifest = json!({"name":name,"version":version,"displayName":format!("{name} display"),"url":format!("{base}/zip/{name}/{version}.zip"),"vpmDependencies":deps});
            files.insert(format!("/zip/{name}/{version}.zip"), archive(&manifest));
            by_name.entry(name.to_string()).or_insert_with(|| json!({"versions":{}}))["versions"][version] = manifest;
        }
        let listing = json!({"id":id,"name":format!("{id} listing"),"url":format!("{base}/{file}"),"packages":by_name});
        files.insert(format!("/{file}"), serde_json::to_vec(&listing).unwrap());
    }
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    let missing: Arc<std::sync::Mutex<Option<String>>> = Arc::default();
    let gone = missing.clone();
    let (silent, asked): (Arc<std::sync::Mutex<Option<String>>>, Arc<std::sync::Mutex<Vec<String>>>) = Default::default();
    let (unanswered, noted) = (silent.clone(), asked.clone());
    let worker = std::thread::spawn(move || {
        let mut kept_waiting = vec![];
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
            let mut data = vec![];
            let mut buf = [0; 2048];
            while !data.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = stream.read(&mut buf).unwrap_or(0);
                if n == 0 {
                    break;
                }
                data.extend_from_slice(&buf[..n]);
            }
            let request = String::from_utf8_lossy(&data);
            let path = request.split_whitespace().nth(1).unwrap_or_default().to_string();
            noted.lock().unwrap().push(path.clone());
            if unanswered.lock().unwrap().as_ref() == Some(&path) {
                kept_waiting.push(stream);
                continue;
            }
            let (status, body) = match files.get(&path).filter(|_| gone.lock().unwrap().as_ref() != Some(&path)) {
                Some(b) => ("200 OK", b.clone()),
                None => ("404 Not Found", vec![]),
            };
            let header = format!("HTTP/1.0 {status}\r\nContent-Length: {}\r\nConnection: close\r\nContent-Type: application/octet-stream\r\n\r\n", body.len());
            let _ = stream.write_all(header.as_bytes());
            let _ = stream.write_all(&body);
            let _ = stream.flush();
            let _ = stream.shutdown(std::net::Shutdown::Write);
        }
    });
    Server { base, missing, silent, asked, stop, worker: Some(worker) }
}

fn vcc(root: &Path) {
    orbiters_projects::write_json(&root.join("vrc-get/settings.json"), &json!({"ignoreOfficialRepository":true,"ignoreCuratedRepository":true})).unwrap();
    orbiters_projects::write_json(&root.join("vrc-get/gui-config.json"), &json!({"guiHiddenRepositories":[]})).unwrap();
}
fn project(path: &Path) {
    std::fs::create_dir_all(path.join("ProjectSettings")).unwrap();
    std::fs::create_dir_all(path.join("Packages")).unwrap();
    std::fs::create_dir_all(path.join("Assets")).unwrap();
    std::fs::write(path.join("ProjectSettings/ProjectVersion.txt"), "m_EditorVersion: 2022.3.22f1\n").unwrap();
    std::fs::write(path.join("Packages/vpm-manifest.json"), r#"{"dependencies":{},"locked":{}}"#).unwrap();
    std::fs::write(path.join("Packages/manifest.json"), r#"{"dependencies":{}}"#).unwrap();
}
fn installed(path: &Path, name: &str) -> Option<String> {
    let v: Value = serde_json::from_slice(&std::fs::read(path.join("Packages/vpm-manifest.json")).unwrap()).unwrap();
    v["locked"][name]["version"].as_str().map(ToOwned::to_owned)
}
async fn install(root: &Path, path: &Path, names: &[(&str, &str)]) -> anyhow::Result<()> {
    let names = names.iter().map(|(n, v)| (n.to_string(), Some(v.to_string()))).collect();
    vpm::change(root, path, vpm::Change::Install { names, prerelease: false }).await
}

#[test]
fn updates_respect_releases_ranges_and_the_sdk_and_update_all_applies_them() {
    let none = json!({});
    let server = serve(vec![(
        "index.json",
        "test.repo",
        vec![
            ("com.vrchat.base", "3.8.0", none.clone()),
            ("com.vrchat.base", "3.9.0", none.clone()),
            ("test.toolkit", "0.4.10", none.clone()),
            ("test.toolkit", "0.4.11", none.clone()),
            ("test.toolkit", "0.5.0-beta.1", none.clone()),
            ("test.myavatar", "0.9.18", json!({"test.toolkit":">=0.4.10"})),
            // Needs the newer Toolkit: brought along.
            ("test.myavatar", "0.9.19", json!({"test.toolkit":">=0.4.11"})),
            // Needs a newer VRChat SDK: not offered, never moved behind the person's back.
            ("test.myavatar", "0.10.0", json!({"test.toolkit":">=0.4.11","com.vrchat.base":">=3.9.0"})),
            ("test.mixer", "0.2.3", none.clone()),
            ("test.mixer", "0.2.4", none.clone()),
            ("test.mixer", "0.3.0", none.clone()),
            // Holds Mixer under 0.3.
            ("test.addon", "1.0.0", json!({"test.mixer":">=0.2.0 <0.3.0"})),
            ("test.latest", "1.0.0", none.clone()),
        ],
    )]);
    let root = tempfile::tempdir().unwrap();
    let projects = tempfile::tempdir().unwrap();
    let source = projects.path().join("Avatar project");
    project(&source);
    vcc(root.path());
    let rt = orbiters_projects::runtime().unwrap();
    rt.block_on(async {
        vpm::add_repo(root.path(), &format!("{}/index.json", server.base), Default::default()).await.unwrap();
        install(
            root.path(),
            &source,
            &[("com.vrchat.base", "3.8.0"), ("test.toolkit", "0.4.10"), ("test.myavatar", "0.9.18"), ("test.mixer", "0.2.3"), ("test.addon", "1.0.0"), ("test.latest", "1.0.0")],
        )
        .await
        .unwrap();
        let cached = updates::Cached::read(root.path()).await.unwrap();
        let card = cached.project(&source).await.unwrap();
        assert!(card.has_update(false).await);
        assert!(card.fits(&[("test.toolkit".into(), ">=0.4.11".into()), ("test.mixer".into(), ">=0.2.4".into())]).await);
        assert!(!card.fits(&[("test.toolkit".into(), ">=0.5.22".into())]).await, "no feed offers the required version");
        assert!(!card.fits(&[("test.mixer".into(), ">=0.3.0".into())]).await, "the feed offers it but Add-on forbids it");
        let check = updates::check(root.path(), &source).await.unwrap();
        assert!(check.skipped.is_none());
        let stable = &check.stable;
        let to = |u: &updates::Updates, n: &str| u.of(n).map(|u| u.to.clone());
        assert_eq!(to(stable, "com.vrchat.base").as_deref(), Some("3.9.0"));
        assert!(stable.of("com.vrchat.base").unwrap().sdk);
        assert_eq!(to(stable, "test.toolkit").as_deref(), Some("0.4.11"), "no pre-release unless asked for");
        assert_eq!(to(stable, "test.myavatar").as_deref(), Some("0.9.19"), "0.10.0 would move the SDK");
        let my = stable.of("test.myavatar").unwrap();
        assert_eq!(my.also().map(|s| (s.name.as_str(), s.to.as_deref())).collect::<Vec<_>>(), [("test.toolkit", Some("0.4.11"))]);
        assert_eq!(to(stable, "test.mixer").as_deref(), Some("0.2.4"), "Add-on holds Mixer under 0.3");
        assert_eq!(to(stable, "test.latest"), None, "already the latest");
        assert_eq!(to(stable, "test.addon"), None);
        let held: Vec<(&str, &str)> = stable.held.iter().map(|h| (h.name.as_str(), h.version.as_str())).collect();
        assert!(held.contains(&("test.myavatar", "0.10.0")) && held.contains(&("test.mixer", "0.3.0")), "{held:?}");
        let why = |n: &str| stable.held.iter().find(|h| h.name == n).unwrap().why.clone();
        assert!(why("test.myavatar").contains("com.vrchat.base"), "{}", why("test.myavatar"));
        assert!(why("test.mixer").contains("conflicts"), "{}", why("test.mixer"));
        assert_eq!(to(&check.prerelease, "test.toolkit").as_deref(), Some("0.5.0-beta.1"));

        // Update all: everything but the SDK, at once.
        let plan = &stable.all;
        assert_eq!(plan.left_out, ["com.vrchat.base"]);
        let mut targets = plan.targets.clone();
        targets.sort();
        assert_eq!(targets, [("test.mixer".into(), "0.2.4".into()), ("test.myavatar".into(), "0.9.19".into()), ("test.toolkit".into(), "0.4.11".into())]);
        assert!(!plan.steps.iter().any(|s| updates::is_sdk(&s.name)));
        let names = plan.targets.iter().map(|(n, v)| (n.clone(), Some(v.clone()))).collect();
        vpm::change(root.path(), &source, vpm::Change::Install { names, prerelease: false }).await.unwrap();
        for (n, v) in [("test.toolkit", "0.4.11"), ("test.myavatar", "0.9.19"), ("test.mixer", "0.2.4"), ("com.vrchat.base", "3.8.0")] {
            assert_eq!(installed(&source, n).as_deref(), Some(v), "{n}");
        }
        let after = updates::check(root.path(), &source).await.unwrap();
        assert_eq!(after.stable.updates.iter().map(|u| u.name.as_str()).collect::<Vec<_>>(), ["com.vrchat.base"]);
        assert!(after.stable.all.targets.is_empty());
        // The SDK's own update, asked for from its row, may move the SDK.
        install(root.path(), &source, &[("com.vrchat.base", "3.9.0")]).await.unwrap();
        let last = updates::check(root.path(), &source).await.unwrap();
        assert_eq!(to(&last.stable, "test.myavatar").as_deref(), Some("0.10.0"));
    });
}

#[test]
fn missing_packages_repositories_are_added_and_the_project_resolves() {
    let server = serve(vec![
        ("index.json", "test.repo", vec![("test.base", "1.0.0", json!({}))]),
        ("extra.json", "test.extra", vec![("test.osc", "1.1.5", json!({})), ("test.osc", "1.2.0", json!({}))]),
    ]);
    let root = tempfile::tempdir().unwrap();
    let projects = tempfile::tempdir().unwrap();
    let source = projects.path().join("Copied project");
    project(&source);
    vcc(root.path());
    let extra = format!("{}/extra.json", server.base);
    let rt = orbiters_projects::runtime().unwrap();
    rt.block_on(async {
        vpm::add_repo(root.path(), &format!("{}/index.json", server.base), Default::default()).await.unwrap();
        // A project from another computer: it locks packages none of this computer's repositories list.
        std::fs::write(
            source.join("Packages/vpm-manifest.json"),
            json!({"dependencies":{"test.osc":{"version":"1.1.5"},"test.gone":{"version":"2.0.0"}},
                   "locked":{"test.osc":{"version":"1.1.5","dependencies":{}},"test.gone":{"version":"2.0.0","dependencies":{}}}})
            .to_string(),
        )
        .unwrap();
        let error = format!("{:#}", vpm::change(root.path(), &source, vpm::Change::Resolve).await.unwrap_err());
        let needed = missing::parse(&error);
        let mut names: Vec<(&str, &str)> = needed.iter().map(|m| (m.name.as_str(), m.range.as_str())).collect();
        names.sort();
        assert_eq!(names, [("test.gone", "=2.0.0"), ("test.osc", "=1.1.5")], "{error}");
        // The catalog keeps the newest version only; the repository itself lists 1.1.5.
        let catalog = json!({"packages":[{"id":"test.osc","displayName":"OSC","repositoryUrl":extra,"versions":[{"version":"1.2.0"}]}]});
        let names = [orbiters_projects::network::Listing { name: "Extra packages".into(), url: extra.clone(), ..Default::default() }];
        let sources = missing::known_sources(&catalog, &names);
        let read = |url: &str, package: &str| -> Option<Vec<String>> {
            let body = reqwest_blocking(url)?;
            missing::listing_versions(&serde_json::from_slice(&body).ok()?).remove(package)
        };
        let lookup = missing::find(&needed, &sources, read);
        assert_eq!(lookup.found.len(), 1);
        assert_eq!((lookup.found[0].package.name.as_str(), lookup.found[0].version.as_str()), ("test.osc", "1.1.5"));
        assert_eq!(lookup.not_provided.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["test.gone"]);
        let additions = lookup.additions();
        assert_eq!(additions.len(), 1);
        assert_eq!((additions[0].name.as_str(), additions[0].url.as_str()), ("Extra packages", extra.as_str()));
        missing::add(root.path(), &additions).await.unwrap();
        // Still missing what no repository has, and said so.
        let error = format!("{:#}", vpm::change(root.path(), &source, vpm::Change::Resolve).await.unwrap_err());
        assert_eq!(missing::parse(&error).iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["test.gone"]);
        // Without it, the retry resolves.
        std::fs::write(
            source.join("Packages/vpm-manifest.json"),
            json!({"dependencies":{"test.osc":{"version":"1.1.5"}},"locked":{"test.osc":{"version":"1.1.5","dependencies":{}}}}).to_string(),
        )
        .unwrap();
        vpm::change(root.path(), &source, vpm::Change::Resolve).await.unwrap();
        assert!(source.join("Packages/test.osc/package.json").is_file());
        assert_eq!(installed(&source, "test.osc").as_deref(), Some("1.1.5"), "the pinned version, not the newest");
        // Added twice (a second press): nothing changes.
        missing::add(root.path(), &additions).await.unwrap();
        let view = vpm::view(root.path(), None, false).await.unwrap();
        assert_eq!(view.repos.iter().filter(|r| missing::same_url(&r.url, &extra)).count(), 1);
        // A repository of the person's turned off: turned back on instead of added again.
        vpm::set_enabled(root.path(), "test.extra", false).await.unwrap();
        missing::add(root.path(), &[missing::Addition { name: "Extra".into(), url: extra.clone(), turn_on: None, packages: vec![] }]).await.unwrap();
        assert!(vpm::view(root.path(), None, false).await.unwrap().repos.iter().find(|r| r.id == "test.extra").unwrap().enabled);
    });
}

/// A plain GET on the loopback server (the test's own reader of a listing).
fn reqwest_blocking(url: &str) -> Option<Vec<u8>> {
    let rest = url.strip_prefix("http://")?;
    let (host, path) = rest.split_once('/')?;
    let mut s = std::net::TcpStream::connect(host).ok()?;
    write!(s, "GET /{path} HTTP/1.0\r\nHost: {host}\r\n\r\n").ok()?;
    let mut data = vec![];
    s.read_to_end(&mut data).ok()?;
    let at = data.windows(4).position(|w| w == b"\r\n\r\n")?;
    Some(data[at + 4..].to_vec())
}

/// The N4N0 sample avatar's packages: the VRChat SDK 3.7.5 and tools pinning it below 3.8.
fn sample_avatar(osc_update: bool) -> Server {
    let mut packages = vec![
        ("com.vrchat.base", "3.7.5", json!({})),
        ("com.vrchat.base", "3.9.0", json!({})),
        ("com.vrchat.avatars", "3.7.5", json!({"com.vrchat.base":"3.7.5"})),
        ("com.vrchat.avatars", "3.9.0", json!({"com.vrchat.base":"3.9.0"})),
        ("vrchat.blackstartx.gesture-manager", "3.9.3", json!({"com.vrchat.avatars":">=3.5.2 <3.8.X"})),
        ("vrchat.blackstartx.gesture-manager", "3.9.4", json!({"com.vrchat.avatars":">=3.5.2 <3.10.X"})),
        ("dev.vrlabs.av3manager", "2.0.34", json!({"com.vrchat.avatars":"3.2 - 3.7"})),
        ("dev.vrlabs.av3manager", "2.1.0", json!({"com.vrchat.avatars":"3.2 - 3.9"})),
        ("dev.hai-vr.fuck-osc-config", "1.1.5", json!({"com.vrchat.avatars":">=3.1.0 <3.8.0-a"})),
    ];
    if osc_update {
        packages.push(("dev.hai-vr.fuck-osc-config", "1.2.0", json!({"com.vrchat.avatars":">=3.1.0 <3.10.0-a"})));
    }
    serve(vec![("index.json", "test.repo", packages)])
}
async fn sample_project(root: &Path, server: &Server, path: &Path) {
    project(path);
    vcc(root);
    vpm::add_repo(root, &format!("{}/index.json", server.base), Default::default()).await.unwrap();
    install(
        root,
        path,
        &[("com.vrchat.avatars", "3.7.5"), ("vrchat.blackstartx.gesture-manager", "3.9.3"), ("dev.vrlabs.av3manager", "2.0.34"), ("dev.hai-vr.fuck-osc-config", "1.1.5")],
    )
    .await
    .unwrap();
    assert_eq!(installed(path, "com.vrchat.base").as_deref(), Some("3.7.5"));
}
fn conflicted(e: anyhow::Error) -> coherent::Plan {
    e.downcast::<coherent::Conflicted>().unwrap_or_else(|e| panic!("not a conflict: {e:#}")).plan
}

#[test]
fn a_conflicting_sdk_update_becomes_a_coherent_plan_applied_at_once() {
    let server = sample_avatar(true);
    let root = tempfile::tempdir().unwrap();
    let projects = tempfile::tempdir().unwrap();
    let source = projects.path().join("N4N0 sample avatar");
    let rt = orbiters_projects::runtime().unwrap();
    rt.block_on(async {
        sample_project(root.path(), &server, &source).await;
        // The version list's change: refused, not applied, with the plan.
        let e = install(root.path(), &source, &[("com.vrchat.avatars", "3.9.0")]).await.unwrap_err();
        assert!(e.to_string().contains("conflict"), "{e}");
        let plan = conflicted(e);
        assert_eq!(installed(&source, "com.vrchat.avatars").as_deref(), Some("3.7.5"), "nothing applied");
        assert!(plan.solved(), "{plan:#?}");
        let c = plan.conflicts.iter().find(|c| c.name == "com.vrchat.avatars").expect("the SDK's conflict");
        assert_eq!(c.version, "3.9.0");
        let needs: Vec<(&str, &str)> = c.needed_by.iter().map(|n| (n.name.as_str(), n.range.as_str())).collect();
        assert!(needs.contains(&("dev.vrlabs.av3manager", "3.2 - 3.7")), "{needs:?}");
        assert_eq!(needs.len(), 3, "{needs:?}");
        let steps: Vec<(&str, Option<&str>, Option<&str>)> = plan.steps.iter().map(|s| (s.name.as_str(), s.from.as_deref(), s.to.as_deref())).collect();
        assert_eq!(steps[0], ("com.vrchat.avatars", Some("3.7.5"), Some("3.9.0")), "what was asked for first");
        for step in [
            ("com.vrchat.base", Some("3.7.5"), Some("3.9.0")),
            ("vrchat.blackstartx.gesture-manager", Some("3.9.3"), Some("3.9.4")),
            ("dev.vrlabs.av3manager", Some("2.0.34"), Some("2.1.0")),
            ("dev.hai-vr.fuck-osc-config", Some("1.1.5"), Some("1.2.0")),
        ] {
            assert!(steps.contains(&step), "{step:?} in {steps:?}");
        }
        assert_eq!(steps.len(), 5);
        let why = |n: &str| plan.steps.iter().find(|s| s.name == n).unwrap().why.clone().unwrap_or_default();
        assert!(why("com.vrchat.base").contains("needed by"), "{}", why("com.vrchat.base"));
        assert!(why("dev.vrlabs.av3manager").contains("3.2 - 3.7"), "{}", why("dev.vrlabs.av3manager"));
        // One press: the whole plan.
        vpm::change(root.path(), &source, vpm::Change::Plan { install: plan.install.clone(), remove: plan.remove.clone(), prerelease: false }).await.unwrap();
        for (n, v) in [("com.vrchat.avatars", "3.9.0"), ("com.vrchat.base", "3.9.0"), ("vrchat.blackstartx.gesture-manager", "3.9.4"), ("dev.vrlabs.av3manager", "2.1.0"), ("dev.hai-vr.fuck-osc-config", "1.2.0")] {
            assert_eq!(installed(&source, n).as_deref(), Some(v), "{n}");
        }
    });
}

/// A package in development (a folder of the project's Packages no repository installed) that holds a change back is
/// named from its own package.json, with its version and range, and is never offered for removal nor removed.
#[test]
fn a_package_in_the_projects_own_folder_blocks_with_its_name_version_and_range_and_is_never_removed() {
    let server = sample_avatar(true);
    let root = tempfile::tempdir().unwrap();
    let projects = tempfile::tempdir().unwrap();
    let source = projects.path().join("N4N0 sample avatar");
    let rt = orbiters_projects::runtime().unwrap();
    rt.block_on(async {
        sample_project(root.path(), &server, &source).await;
        let folder = source.join("Packages/My tool in progress");
        std::fs::create_dir_all(&folder).unwrap();
        orbiters_projects::write_json(
            &folder.join("package.json"),
            &json!({"name":"my.tool","displayName":"My Tool","version":"0.1.0","vpmDependencies":{"com.vrchat.avatars":">=3.7.0 <3.8.0"}}),
        )
        .unwrap();
        let plan = conflicted(install(root.path(), &source, &[("com.vrchat.avatars", "3.9.0")]).await.unwrap_err());
        assert!(!plan.solved(), "{plan:#?}");
        let need = plan.conflicts.iter().flat_map(|c| &c.needed_by).find(|n| n.name == "my.tool").expect("named among who needs another version");
        assert_eq!((need.display_name.as_str(), need.version.as_str(), need.range.as_str()), ("My Tool", "0.1.0", ">=3.7.0 <3.8.0"));
        assert_eq!(plan.blockers.len(), 1, "{plan:#?}");
        let b = &plan.blockers[0];
        assert_eq!((b.name.as_str(), b.display_name.as_str(), b.version.as_str(), b.range.as_str(), b.wanted.as_str()), ("my.tool", "My Tool", "0.1.0", ">=3.7.0 <3.8.0", "3.9.0"));
        assert_eq!(b.embedded.as_deref(), Some("My tool in progress"));
        assert!(!b.removable);
        // Asked anyway (the bridge can): refused, and the folder is still there.
        let plan = coherent::solve(root.path(), &source, &plan.requested, &["my.tool".into()], false).await.unwrap();
        assert!(!plan.solved() && plan.error.as_deref().is_some_and(|e| e.contains("My Tool")), "{plan:#?}");
        assert!(folder.join("package.json").is_file());
        // Its range widened, as the dialog says: the same change now goes through with the others.
        orbiters_projects::write_json(
            &folder.join("package.json"),
            &json!({"name":"my.tool","displayName":"My Tool","version":"0.1.0","vpmDependencies":{"com.vrchat.avatars":">=3.7.0 <3.10.0"}}),
        )
        .unwrap();
        let plan = conflicted(install(root.path(), &source, &[("com.vrchat.avatars", "3.9.0")]).await.unwrap_err());
        assert!(plan.solved() && plan.blockers.is_empty(), "{plan:#?}");
        assert!(plan.steps.iter().all(|s| s.name != "my.tool"), "{plan:#?}");
    });
}

#[test]
fn a_tool_without_a_coherent_version_blocks_until_removed_and_failures_roll_back() {
    let server = sample_avatar(false);
    let root = tempfile::tempdir().unwrap();
    let projects = tempfile::tempdir().unwrap();
    let source = projects.path().join("N4N0 sample avatar");
    let rt = orbiters_projects::runtime().unwrap();
    rt.block_on(async {
        sample_project(root.path(), &server, &source).await;
        let plan = conflicted(install(root.path(), &source, &[("com.vrchat.avatars", "3.9.0")]).await.unwrap_err());
        assert!(!plan.solved());
        assert_eq!(plan.blockers.len(), 1, "{plan:#?}");
        let b = &plan.blockers[0];
        assert_eq!((b.name.as_str(), b.range.as_str(), b.wanted.as_str()), ("dev.hai-vr.fuck-osc-config", ">=3.1.0 <3.8.0-a", "3.9.0"));
        assert!(b.removable);
        // Removing it too, as the dialog offers.
        let plan = coherent::solve(root.path(), &source, &plan.requested, &["dev.hai-vr.fuck-osc-config".into()], false).await.unwrap();
        assert!(plan.solved(), "{plan:#?}");
        let removed = plan.steps.iter().find(|s| s.name == "dev.hai-vr.fuck-osc-config").unwrap();
        assert_eq!((removed.from.as_deref(), removed.to.as_deref()), (Some("1.1.5"), None));
        // A plan asking for a version gone from the repositories changes nothing at all: it is looked up first.
        let broken = vpm::Change::Plan { install: vec![("com.vrchat.avatars".into(), "9.9.9".into())], remove: plan.remove.clone(), prerelease: false };
        let e = vpm::change(root.path(), &source, broken).await.unwrap_err();
        assert!(format!("{e:#}").contains("no longer in the enabled repositories"), "{e:#}");
        assert_eq!(installed(&source, "dev.hai-vr.fuck-osc-config").as_deref(), Some("1.1.5"));
        assert!(source.join("Packages/dev.hai-vr.fuck-osc-config/package.json").is_file(), "the removed package restored");
        assert_eq!(installed(&source, "com.vrchat.avatars").as_deref(), Some("3.7.5"));
        vpm::change(root.path(), &source, vpm::Change::Plan { install: plan.install.clone(), remove: plan.remove.clone(), prerelease: false }).await.unwrap();
        assert_eq!(installed(&source, "com.vrchat.avatars").as_deref(), Some("3.9.0"));
        assert_eq!(installed(&source, "com.vrchat.base").as_deref(), Some("3.9.0"));
        assert_eq!(installed(&source, "dev.hai-vr.fuck-osc-config"), None);
        assert!(!source.join("Packages/dev.hai-vr.fuck-osc-config").exists());
    });
}

/// PROJECTS-35: a plan that fails after its removals (the repository gone mid-way) puts back the very folders it took
/// away, a local edit included, not a fresh download of the same version.
#[test]
fn a_failed_plan_puts_back_the_removed_package_with_its_local_edits() {
    let server = sample_avatar(false);
    let root = tempfile::tempdir().unwrap();
    let projects = tempfile::tempdir().unwrap();
    let source = projects.path().join("N4N0 sample avatar");
    let rt = orbiters_projects::runtime().unwrap();
    rt.block_on(async {
        sample_project(root.path(), &server, &source).await;
        let plan = conflicted(install(root.path(), &source, &[("com.vrchat.avatars", "3.9.0")]).await.unwrap_err());
        let plan = coherent::solve(root.path(), &source, &plan.requested, &["dev.hai-vr.fuck-osc-config".into()], false).await.unwrap();
        assert!(plan.solved(), "{plan:#?}");
        let edit = source.join("Packages/dev.hai-vr.fuck-osc-config/Mine.cs");
        std::fs::write(&edit, "// my own change").unwrap();
        let avatars_edit = source.join("Packages/com.vrchat.avatars/Mine.txt");
        std::fs::write(&avatars_edit, "kept").unwrap();
        // The repository goes away: the removal works, the 3.9.0 archives cannot be downloaded.
        drop(server);
        let e = vpm::change(root.path(), &source, vpm::Change::Plan { install: plan.install.clone(), remove: plan.remove.clone(), prerelease: false })
            .await
            .unwrap_err();
        assert!(format!("{e:#}").contains("as they were"), "{e:#}");
        assert_eq!(std::fs::read_to_string(&edit).unwrap(), "// my own change");
        assert_eq!(std::fs::read_to_string(&avatars_edit).unwrap(), "kept");
        assert_eq!(installed(&source, "dev.hai-vr.fuck-osc-config").as_deref(), Some("1.1.5"));
        assert_eq!(installed(&source, "com.vrchat.avatars").as_deref(), Some("3.7.5"));
        let left: Vec<_> = std::fs::read_dir(&source).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(".orbiters-plan-")).collect();
        assert!(left.is_empty(), "the kept copies are cleaned up");
    });
}

/// Verifier, point 4: a package the plan removes only because nothing needs it any more (a dependency of the one named)
/// keeps its local edits when the plan fails later; and so does a whole failed rollback, finished at the next change.
#[test]
fn a_failed_plan_puts_back_a_dependency_it_removed_on_the_way() {
    let server = serve(vec![(
        "index.json",
        "test.repo",
        vec![
            ("com.test.base", "1.0.0", json!({})),
            ("com.test.base", "2.0.0", json!({})),
            ("com.test.tool", "1.0.0", json!({"com.test.helper":"1.0.0"})),
            ("com.test.helper", "1.0.0", json!({})),
        ],
    )]);
    let root = tempfile::tempdir().unwrap();
    let projects = tempfile::tempdir().unwrap();
    let source = projects.path().join("Indirect");
    project(&source);
    vcc(root.path());
    let rt = orbiters_projects::runtime().unwrap();
    rt.block_on(async {
        vpm::add_repo(root.path(), &format!("{}/index.json", server.base), Default::default()).await.unwrap();
        install(root.path(), &source, &[("com.test.base", "1.0.0"), ("com.test.tool", "1.0.0")]).await.unwrap();
        assert_eq!(installed(&source, "com.test.helper").as_deref(), Some("1.0.0"));
        let edit = source.join("Packages/com.test.helper/Mine.cs");
        std::fs::write(&edit, "// my change to the helper").unwrap();
        // The repository goes away: removing the tool (and the helper with it) works, base 2.0.0 cannot be downloaded.
        drop(server);
        let plan = vpm::Change::Plan { install: vec![("com.test.base".into(), "2.0.0".into())], remove: vec!["com.test.tool".into()], prerelease: false };
        let e = vpm::change(root.path(), &source, plan).await.unwrap_err();
        assert!(format!("{e:#}").contains("as they were"), "{e:#}");
        assert_eq!(std::fs::read_to_string(&edit).unwrap(), "// my change to the helper");
        assert_eq!(installed(&source, "com.test.helper").as_deref(), Some("1.0.0"));
        assert!(source.join("Packages/com.test.tool/package.json").is_file());
    });
}

#[test]
fn batch_update_all_updates_multiple_projects_sequentially_and_isolates_failures() {
    let none = json!({});
    let server = serve(vec![(
        "index.json",
        "test.repo",
        vec![
            ("com.vrchat.base", "3.8.0", none.clone()),
            ("com.vrchat.base", "3.9.0", none.clone()),
            ("test.toolkit", "0.4.10", none.clone()),
            ("test.toolkit", "0.4.11", none.clone()),
            ("test.mixer", "0.2.3", none.clone()),
            ("test.mixer", "0.2.4", none.clone()),
        ],
    )]);
    let root = tempfile::tempdir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let proj_a = dir.path().join("Alpha");
    let proj_b = dir.path().join("SdkOnly");
    let proj_c = dir.path().join("Broken");
    let proj_d = dir.path().join("Delta");
    project(&proj_a);
    project(&proj_b);
    project(&proj_d);
    // proj_c has no Packages/vpm-manifest.json at all, so checking it fails cleanly.
    std::fs::create_dir_all(&proj_c).unwrap();
    vcc(root.path());

    let rt = orbiters_projects::runtime().unwrap();
    rt.block_on(async {
        vpm::add_repo(root.path(), &format!("{}/index.json", server.base), Default::default()).await.unwrap();
        install(root.path(), &proj_a, &[("com.vrchat.base", "3.8.0"), ("test.toolkit", "0.4.10")]).await.unwrap();
        install(root.path(), &proj_b, &[("com.vrchat.base", "3.8.0")]).await.unwrap();
        install(root.path(), &proj_d, &[("test.mixer", "0.2.3")]).await.unwrap();

        let cached = updates::Cached::read(root.path()).await.unwrap();
        assert_eq!(cached.project(&proj_a).await.unwrap().update_flags(false).await, (true, true));
        assert_eq!(cached.project(&proj_b).await.unwrap().update_flags(false).await, (true, false), "SDK-only is not batch-updated");
        assert_eq!(cached.project(&proj_d).await.unwrap().update_flags(false).await, (true, true));

        let targets = vec![
            (proj_a.clone(), "Alpha".to_string()),
            (proj_b.clone(), "SdkOnly".to_string()),
            (proj_c.clone(), "Broken".to_string()),
            (proj_d.clone(), "Delta".to_string()),
        ];
        let mut progress = Vec::new();
        let summary = updates::apply_all(root.path(), &targets, false, |p| progress.push((p.index, p.total, p.name))).await;
        assert_eq!(
            progress,
            vec![
                (1, 4, "Alpha".to_string()),
                (2, 4, "SdkOnly".to_string()),
                (3, 4, "Broken".to_string()),
                (4, 4, "Delta".to_string()),
            ]
        );
        assert_eq!(summary.updated, 2, "{summary:?}");
        assert_eq!(summary.skipped, 1, "SdkOnly skipped without touching SDK: {summary:?}");
        assert_eq!(summary.failed.len(), 1, "{summary:?}");
        assert_eq!(summary.failed[0].name, "Broken");

        assert_eq!(installed(&proj_a, "test.toolkit").as_deref(), Some("0.4.11"));
        assert_eq!(installed(&proj_a, "com.vrchat.base").as_deref(), Some("3.8.0"), "SDK kept untouched");
        assert_eq!(installed(&proj_b, "com.vrchat.base").as_deref(), Some("3.8.0"), "SDK kept untouched");
        assert_eq!(installed(&proj_d, "test.mixer").as_deref(), Some("0.2.4"), "Delta still updated after Broken failed");
    });
}

/// "Keep up to date" (batch 1235): a round installs the releases a project can take by itself, never a major version, a
/// pre-release or the VRChat SDK, only while Unity has the project closed; a failure puts everything back, is said, and is not
/// tried again at every round.
#[test]
fn kept_projects_are_updated_only_closed_never_to_a_major_version_and_a_failure_puts_everything_back() {
    let none = json!({});
    let server = serve(vec![(
        "index.json",
        "test.repo",
        vec![
            ("com.vrchat.base", "3.8.0", none.clone()),
            ("com.vrchat.base", "3.9.0", none.clone()),
            ("test.toolkit", "0.4.10", none.clone()),
            ("test.toolkit", "0.4.11", none.clone()),
            ("test.toolkit", "0.5.0-beta.1", none.clone()),
            ("test.mixer", "1.2.3", none.clone()),
            ("test.mixer", "1.3.0", none.clone()),
            ("test.mixer", "2.0.0", none.clone()),
            // Its update would bring the mixer's major version along.
            ("test.addon", "1.0.0", none.clone()),
            ("test.addon", "1.1.0", json!({"test.mixer": "2.x"})),
            ("test.gone", "1.0.0", none.clone()),
            ("test.gone", "1.0.1", none.clone()),
        ],
    )]);
    let root = tempfile::tempdir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let journal = dir.path().join("done.json");
    let (a, open, broken) = (dir.path().join("Alpha"), dir.path().join("Open"), dir.path().join("Broken"));
    for p in [&a, &open, &broken] {
        project(p);
    }
    vcc(root.path());
    let kept = [(broken.clone(), "Broken".to_string()), (a.clone(), "Alpha".to_string()), (open.clone(), "Open".to_string())];
    let in_unity = {
        let open = open.clone();
        move |p: &Path| p == open
    };
    let rt = orbiters_projects::runtime().unwrap();
    rt.block_on(async {
        vpm::add_repo(root.path(), &format!("{}/index.json", server.base), Default::default()).await.unwrap();
        install(root.path(), &a, &[("com.vrchat.base", "3.8.0"), ("test.toolkit", "0.4.10"), ("test.mixer", "1.2.3"), ("test.addon", "1.0.0")]).await.unwrap();
        install(root.path(), &open, &[("test.toolkit", "0.4.10")]).await.unwrap();
        install(root.path(), &broken, &[("test.toolkit", "0.4.10"), ("test.gone", "1.0.0")]).await.unwrap();
        // A file of the person's in a package, and an update whose download fails after the toolkit's went through.
        std::fs::write(broken.join("Packages/test.toolkit/mine.txt"), "mine").unwrap();
        *server.missing.lock().unwrap() = Some("/zip/test.gone/1.0.1.zip".into());
        let manifest = std::fs::read(broken.join("Packages/vpm-manifest.json")).unwrap();

        let done = orbiters_projects::keep::round(root.path(), &kept, &journal, &in_unity, &Default::default()).await;
        assert_eq!(done.iter().map(|d| (d.name.as_str(), d.failed.is_some())).collect::<Vec<_>>(), [("Broken", true), ("Alpha", false)], "{done:?}");
        // Why is said from the server's own answer.
        assert_eq!(done[0].reason, Some(orbiters_projects::keep_why::Why::Refused { site: Some("127.0.0.1".into()), status: 404 }), "{done:?}");
        let why = done[0].why().unwrap();
        assert!(why.starts_with("127.0.0.1 no longer has the download. Nothing was changed: ") && why.contains("tomorrow"), "{why}");
        // The one that failed is as it was, to the byte, and the others went on.
        assert_eq!(std::fs::read(broken.join("Packages/vpm-manifest.json")).unwrap(), manifest);
        assert_eq!(installed(&broken, "test.toolkit").as_deref(), Some("0.4.10"));
        assert_eq!(std::fs::read_to_string(broken.join("Packages/test.toolkit/mine.txt")).unwrap(), "mine");
        // Releases of the major version it has; what a person decides stays.
        assert_eq!(installed(&a, "test.toolkit").as_deref(), Some("0.4.11"), "no pre-release");
        assert_eq!(installed(&a, "test.mixer").as_deref(), Some("1.3.0"), "no major version");
        assert_eq!(installed(&a, "test.addon").as_deref(), Some("1.0.0"), "nor one brought along");
        assert_eq!(installed(&a, "com.vrchat.base").as_deref(), Some("3.8.0"), "nor the SDK");
        let moved: Vec<_> = done[1].moved.iter().map(|m| (m.name.as_str(), m.from.as_str(), m.to.as_str())).collect();
        assert_eq!(moved.len(), 2, "{moved:?}");
        assert!(moved.contains(&("test.mixer display", "1.2.3", "1.3.0")) && moved.contains(&("test.toolkit display", "0.4.10", "0.4.11")), "{moved:?}");
        let held = updates::check_for_keeping(root.path(), &a).await.unwrap().held;
        assert!(held.iter().any(|h| h.name == "test.mixer" && h.version == "2.0.0" && h.why.contains("major")), "said as left to the person: {held:?}");
        // Open in Unity: not touched.
        assert_eq!(installed(&open, "test.toolkit").as_deref(), Some("0.4.10"));

        // The next round: nothing left in Alpha, the failure not tried again, and the project closed meanwhile is updated.
        let done = orbiters_projects::keep::round(root.path(), &kept, &journal, &|_: &Path| false, &Default::default()).await;
        assert_eq!(done.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), ["Open"], "{done:?}");
        assert_eq!(installed(&open, "test.toolkit").as_deref(), Some("0.4.11"));
        let noted = orbiters_projects::keep::journal_from(&journal);
        assert!(noted.of(&broken).unwrap().failed.is_some(), "what failed is still said");
        assert_eq!(noted.of(&a).unwrap().moved.len(), 2);

        // Unity opened on it right as its change begins: refused with nothing changed.
        let unity = |_: &Path| true;
        let e = vpm::change_while_closed(root.path(), &broken, vpm::Change::Plan { install: vec![("test.toolkit".into(), "0.4.11".into())], remove: vec![], prerelease: false }, &unity, &Default::default()).await.unwrap_err();
        assert!(e.is::<vpm::OpenInUnity>(), "{e:#}");
        assert_eq!(installed(&broken, "test.toolkit").as_deref(), Some("0.4.10"));

        // A site that does not answer: said once, tried again at a later round and not at the very next look.
        drop(server);
        let journal = dir.path().join("silent.json");
        let kept = &kept[..1];
        let no_answer = Some(orbiters_projects::keep_why::Why::NoAnswer { site: Some("127.0.0.1".into()) });
        let closed = |_: &Path| false;
        let done = orbiters_projects::keep::round(root.path(), kept, &journal, &closed, &Default::default()).await;
        assert_eq!((done[0].reason.clone(), done[0].again), (no_answer.clone(), false), "{done:?}");
        assert!(done[0].why().unwrap().contains("Nothing was changed") && done[0].why().unwrap().contains("within the hour"), "{done:?}");
        assert_eq!(installed(&broken, "test.toolkit").as_deref(), Some("0.4.10"));
        assert!(orbiters_projects::keep::round(root.path(), kept, &journal, &closed, &Default::default()).await.is_empty());
        let mut earlier = orbiters_projects::keep::journal_from(&journal);
        earlier.projects.values_mut().for_each(|d| d.at -= 20 * 60);
        std::fs::write(&journal, serde_json::to_vec(&earlier).unwrap()).unwrap();
        let done = orbiters_projects::keep::round(root.path(), kept, &journal, &closed, &Default::default()).await;
        assert_eq!((done[0].reason.clone(), done[0].again), (no_answer, true), "{done:?}");
    });
}

/// 59693: the app quits while a kept project's updates are downloaded from a site that keeps it waiting. Told to stop, the round leaves
/// at once, the project is as it was to the byte with nothing left beside it, and the next round makes the update.
#[test]
fn a_round_told_to_stop_leaves_at_once_with_the_project_whole() {
    let none = json!({});
    let server = serve(vec![("index.json", "test.repo", vec![("test.toolkit", "0.4.10", none.clone()), ("test.toolkit", "0.4.11", none.clone())])]);
    let (root, dir) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (a, journal) = (dir.path().join("Alpha"), dir.path().join("done.json"));
    project(&a);
    vcc(root.path());
    let kept = [(a.clone(), "Alpha".to_string())];
    let closed = |_: &Path| false;
    orbiters_projects::runtime().unwrap().block_on(async {
        vpm::add_repo(root.path(), &format!("{}/index.json", server.base), Default::default()).await.unwrap();
        install(root.path(), &a, &[("test.toolkit", "0.4.10")]).await.unwrap();
        std::fs::write(a.join("Packages/test.toolkit/mine.txt"), "mine").unwrap();
        let manifest = std::fs::read(a.join("Packages/vpm-manifest.json")).unwrap();
        *server.silent.lock().unwrap() = Some("/zip/test.toolkit/0.4.11.zip".into());

        let stop = orbiters_projects::keep::Stop::default();
        let told = {
            let (stop, asked) = (stop.clone(), server.asked.clone());
            std::thread::spawn(move || {
                let began = std::time::Instant::now();
                while !asked.lock().unwrap().iter().any(|p| p.ends_with("0.4.11.zip")) {
                    assert!(began.elapsed() < std::time::Duration::from_secs(20), "it downloads");
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                let told = std::time::Instant::now();
                stop.safe();
                told.elapsed()
            })
        };
        let done = orbiters_projects::keep::round(root.path(), &kept, &journal, &closed, &stop).await;
        let took = told.join().unwrap();
        assert!(took < std::time::Duration::from_secs(2), "{took:?}");
        assert!(done.is_empty() && !journal.exists(), "no failed update: {done:?}");
        assert_eq!(std::fs::read(a.join("Packages/vpm-manifest.json")).unwrap(), manifest);
        assert_eq!(std::fs::read_to_string(a.join("Packages/test.toolkit/mine.txt")).unwrap(), "mine");
        let beside: Vec<_> = std::fs::read_dir(&a).unwrap().flatten().map(|e| e.file_name()).filter(|n| n.to_string_lossy().starts_with(".orbiters")).collect();
        assert!(beside.is_empty(), "{beside:?}");

        *server.silent.lock().unwrap() = None;
        let done = orbiters_projects::keep::round(root.path(), &kept, &journal, &closed, &Default::default()).await;
        assert!(done.len() == 1 && done[0].failed.is_none(), "{done:?}");
        assert_eq!(installed(&a, "test.toolkit").as_deref(), Some("0.4.11"));
    });
}

/// Batch 1236, the owner's report: the Orbiters tools hold each other back (each older one takes only the Toolkit it came
/// with), so none could be updated by itself: Update all offered nothing, and Add Mixer, which needs the newer Toolkit, was
/// refused. Together they fit: one press of Update all takes them all, leaves nothing, and Mixer goes in.
#[test]
fn update_all_takes_packages_that_only_fit_together_and_leaves_nothing_for_a_second_press() {
    let none = json!({});
    let server = serve(vec![(
        "index.json",
        "test.repo",
        vec![
            ("com.vrchat.base", "3.8.0", none.clone()),
            ("com.vrchat.base", "3.9.0", none.clone()),
            ("test.toolkit", "0.4.11", none.clone()),
            ("test.toolkit", "0.5.31", none.clone()),
            ("test.myavatar", "0.9.19", json!({"test.toolkit":">=0.4.10 <0.5.0"})),
            ("test.myavatar", "0.11.13", json!({"test.toolkit":">=0.5.20 <0.6.0"})),
            ("test.refit", "1.0.0", json!({"test.toolkit":">=0.4.0 <0.5.0"})),
            ("test.refit", "1.1.0", json!({"test.toolkit":">=0.5.0 <0.6.0"})),
            ("test.mixer", "0.3.5", json!({"test.toolkit":">=0.5.22 <0.6.0"})),
            // One update frees the next: with the newer add-on, the tool may go past 0.2.
            ("test.addon", "1.0.0", json!({"test.tool":">=0.2.0 <0.3.0"})),
            ("test.addon", "1.1.0", json!({"test.tool":">=0.2.0 <0.4.0"})),
            ("test.tool", "0.2.3", none.clone()),
            ("test.tool", "0.2.4", none.clone()),
            ("test.tool", "0.3.0", none.clone()),
        ],
    )]);
    let root = tempfile::tempdir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let (tools, freed) = (dir.path().join("Tools"), dir.path().join("Freed"));
    project(&tools);
    project(&freed);
    vcc(root.path());
    let rt = orbiters_projects::runtime().unwrap();
    rt.block_on(async {
        vpm::add_repo(root.path(), &format!("{}/index.json", server.base), Default::default()).await.unwrap();
        install(root.path(), &tools, &[("com.vrchat.base", "3.8.0"), ("test.toolkit", "0.4.11"), ("test.myavatar", "0.9.19"), ("test.refit", "1.0.0")]).await.unwrap();
        install(root.path(), &freed, &[("test.addon", "1.0.0"), ("test.tool", "0.2.3")]).await.unwrap();
        // What the first press of Add Mixer met.
        assert!(install(root.path(), &tools, &[("test.mixer", "0.3.5")]).await.is_err());

        // The gallery's cards and the panel offer it.
        let cached = updates::Cached::read(root.path()).await.unwrap();
        assert_eq!(cached.project(&tools).await.unwrap().update_flags(false).await, (true, true), "the card offers what only fits together");

        let all = [(tools.clone(), "Tools".to_string()), (freed.clone(), "Freed".to_string())];
        let summary = updates::apply_all(root.path(), &all, false, |_| {}).await;
        assert!(summary.failed.is_empty(), "{summary:?}");
        for (path, name, version) in [(&tools, "test.toolkit", "0.5.31"), (&tools, "test.myavatar", "0.11.13"), (&tools, "test.refit", "1.1.0"), (&freed, "test.addon", "1.1.0"), (&freed, "test.tool", "0.3.0")] {
            assert_eq!(installed(path, name).as_deref(), Some(version), "{name}");
        }
        assert_eq!(installed(&tools, "com.vrchat.base").as_deref(), Some("3.8.0"), "never the SDK behind the person's back");
        for path in [&tools, &freed] {
            let left = updates::check(root.path(), path).await.unwrap().stable;
            assert!(left.all.targets.is_empty() && left.updates.iter().all(|u| u.sdk), "nothing left for a second press: {left:#?}");
        }
        install(root.path(), &tools, &[("test.mixer", "0.3.5")]).await.unwrap();
        assert_eq!(installed(&tools, "test.mixer").as_deref(), Some("0.3.5"));
    });
}

/// Batch 1236: Add Mixer and Update all at the same moment, each on what the project was before the other. Both end done: the
/// plan the other change overtook is made again, never dropped.
#[test]
fn update_all_overtaken_by_another_change_plans_again() {
    let none = json!({});
    let server = serve(vec![(
        "index.json",
        "test.repo",
        vec![("test.toolkit", "0.5.30", none.clone()), ("test.toolkit", "0.5.31", none.clone()), ("test.addon", "1.0.0", none.clone()), ("test.addon", "1.1.0", none.clone()), ("test.mixer", "0.3.5", json!({"test.toolkit":">=0.5.22 <0.6.0"}))],
    )]);
    let root = tempfile::tempdir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("Both");
    project(&source);
    vcc(root.path());
    let rt = orbiters_projects::runtime().unwrap();
    rt.block_on(async {
        vpm::add_repo(root.path(), &format!("{}/index.json", server.base), Default::default()).await.unwrap();
        install(root.path(), &source, &[("test.toolkit", "0.5.30"), ("test.addon", "1.0.0")]).await.unwrap();
        let (mixer, all) = std::thread::scope(|s| {
            let mixer = s.spawn(|| orbiters_projects::runtime().unwrap().block_on(install(root.path(), &source, &[("test.mixer", "0.3.5")])));
            let all = s.spawn(|| orbiters_projects::runtime().unwrap().block_on(updates::update_all(root.path(), &source, false)));
            (mixer.join().unwrap(), all.join().unwrap())
        });
        // The version list's change is one exact version: overtaken, it says so. Update all is whatever there is, and plans again.
        assert_eq!(all.stopped, None);
        if let Err(e) = mixer {
            assert!(format!("{e:#}").contains("changed while"), "{e:#}");
            install(root.path(), &source, &[("test.mixer", "0.3.5")]).await.unwrap();
        }
        for (name, version) in [("test.toolkit", "0.5.31"), ("test.addon", "1.1.0"), ("test.mixer", "0.3.5")] {
            assert_eq!(installed(&source, name).as_deref(), Some(version), "{name}");
        }
    });
}

/// Our packages at two versions and somebody else's, in a repository.
fn ours_and_theirs() -> Server {
    serve(vec![(
        "index.json",
        "test.repo",
        vec![
            ("orbiters.toolkit", "0.5.0", json!({})),
            ("orbiters.myavatar", "1.0.0", json!({"orbiters.toolkit":">=0.5.0"})),
            ("their.tool", "2.0.0", json!({})),
        ],
    )])
}
/// A project whose folder has our packages from before (Toolkit half removed) and somebody else's, and whose list names none of them.
fn left_in_no_list(at: &Path) {
    project(at);
    for (package, deps) in [("orbiters.myavatar", json!({"orbiters.toolkit":">=0.4.0 <0.5.0"})), ("their.tool", json!({}))] {
        orbiters_projects::write_json(&at.join("Packages").join(package).join("package.json"), &json!({"name":package,"version":"0.9.0","vpmDependencies":deps})).unwrap();
    }
    std::fs::create_dir_all(at.join("Packages/orbiters.toolkit/Editor")).unwrap();
    std::fs::write(at.join("Packages/orbiters.toolkit/Editor/Left.dll"), "left").unwrap();
}
fn in_folder(at: &Path, name: &str) -> Value {
    serde_json::from_slice::<Value>(&std::fs::read(at.join("Packages").join(name).join("package.json")).unwrap()).unwrap()["version"].clone()
}
/// What Add N4N0 asks for.
fn add_n4n0() -> vpm::Change {
    vpm::Change::Install { names: vec![("orbiters.toolkit".into(), None), ("orbiters.myavatar".into(), None)], prerelease: false }
}

/// Add N4N0 on a project whose folder still has our packages while its list names none of them: they are replaced by the newest, by
/// the button and by the plan. Stopped between the old out and the new in, the old are back. Somebody else's is never replaced.
#[test]
fn our_packages_left_in_no_list_are_replaced_by_the_newest() {
    let server = ours_and_theirs();
    let (root, projects) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    vcc(root.path());
    orbiters_projects::runtime().unwrap().block_on(async {
        vpm::add_repo(root.path(), &format!("{}/index.json", server.base), Default::default()).await.unwrap();
        let plan = vpm::Change::Plan { install: vec![("orbiters.toolkit".into(), "0.5.0".into()), ("orbiters.myavatar".into(), "1.0.0".into())], remove: vec![], prerelease: false };
        for (name, change) in [("Plan", plan), ("Button", add_n4n0())] {
            let at = projects.path().join(name);
            left_in_no_list(&at);
            // My Avatar's folder cannot be moved: whichever of the two goes first (the order is the library's, by chance), all is back.
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let stuck = at.join("Packages/orbiters.myavatar");
                std::fs::set_permissions(&stuck, std::fs::Permissions::from_mode(0o555)).unwrap();
                for _ in 0..6 {
                    let e = vpm::change(root.path(), &at, change.clone()).await.unwrap_err();
                    assert!(format!("{e:#}").contains("as they were"), "{name}: {e:#}");
                    assert_eq!((in_folder(&at, "orbiters.myavatar"), installed(&at, "orbiters.toolkit")), (json!("0.9.0"), None), "{name}");
                    assert!(at.join("Packages/orbiters.toolkit/Editor/Left.dll").is_file(), "{name}: the old one is back");
                }
                std::fs::set_permissions(&stuck, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            vpm::change(root.path(), &at, change).await.unwrap_or_else(|e| panic!("{name}: {e:#}"));
            for (package, v) in [("orbiters.toolkit", "0.5.0"), ("orbiters.myavatar", "1.0.0")] {
                assert_eq!((installed(&at, package).as_deref(), in_folder(&at, package)), (Some(v), json!(v)), "{name}: {package}");
            }
            let plan = conflicted(install(root.path(), &at, &[("their.tool", "2.0.0")]).await.unwrap_err());
            assert!(!plan.solved() && plan.error.as_deref().is_some_and(|e| e.contains("their.tool")), "{plan:#?}");
            assert_eq!((installed(&at, "their.tool"), in_folder(&at, "their.tool")), (None, json!("0.9.0")), "{name}: not ours");
        }
    });
}

/// A copy of ours somebody works on stays, and the refusal names it: a git checkout, a link, a newer version, another package in a
/// folder of that name.
#[test]
fn a_copy_of_ours_somebody_works_on_is_left_alone() {
    let server = ours_and_theirs();
    let (root, projects) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    vcc(root.path());
    orbiters_projects::runtime().unwrap().block_on(async {
        vpm::add_repo(root.path(), &format!("{}/index.json", server.base), Default::default()).await.unwrap();
        for case in ["git", "newer", "another", #[cfg(unix)] "link"] {
            let at = projects.path().join(case);
            left_in_no_list(&at);
            let folder = at.join("Packages/orbiters.myavatar");
            let says = |name: &str, version: &str| orbiters_projects::write_json(&folder.join("package.json"), &json!({"name":name,"version":version})).unwrap();
            match case {
                "git" => std::fs::create_dir(folder.join(".git")).unwrap(),
                "newer" => says("orbiters.myavatar", "2.0.0"),
                "another" => says("someone.else", "0.1.0"),
                _ => {
                    std::fs::rename(&folder, projects.path().join("Work")).unwrap();
                    #[cfg(unix)]
                    std::os::unix::fs::symlink(projects.path().join("Work"), &folder).unwrap();
                }
            }
            let (before, link) = (in_folder(&at, "orbiters.myavatar"), std::fs::symlink_metadata(&folder).unwrap().is_symlink());
            let e = vpm::change(root.path(), &at, add_n4n0()).await.expect_err(case);
            assert!(e.to_string().contains("orbiters.myavatar"), "{case}: {e}");
            assert_eq!((in_folder(&at, "orbiters.myavatar"), std::fs::symlink_metadata(&folder).unwrap().is_symlink()), (before, link), "{case}");
            assert_eq!(installed(&at, "orbiters.toolkit"), None, "{case}: nothing half done");
        }
    });
}
