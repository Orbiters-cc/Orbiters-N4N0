//! Uses ALCOM's VPM resolver, in an environment of Orbiters' own ([`crate::repos`]): nothing of Creator Companion's or ALCOM's is
//! ever written. Never hand-edit a VPM manifest.
use orbiters_core::locks::*;
use anyhow::{bail, Context};
use orbiters_i18n::tr;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use vrc_get_vpm::environment::{self, PackageCollection, PackageInstaller, Settings};
use vrc_get_vpm::io::DefaultEnvironmentIo;
use vrc_get_vpm::{PackageCollection as _, UnityProject, VersionSelector};

pub const ORBITERS_REPOSITORY: &str = "https://orbiters.cc/vpm/orbiters/index.json";

/// One operation on the environment at a time, across this app's processes, until the guard is dropped.
#[cfg(windows)]
async fn named_lock(io: &DefaultEnvironmentIo, _root: &Path, name: &str) -> std::io::Result<Box<dyn Send + Sync>> {
    Ok(Box::new(io.new_mutex(name.as_ref()).await?))
}

/// Off Windows upstream's `new_mutex` ignores the name: it is one lock for the process. A file of our own does the job here.
#[cfg(not(windows))]
async fn named_lock(_io: &DefaultEnvironmentIo, root: &Path, name: &str) -> std::io::Result<std::fs::File> {
    let path = root.join(format!(".{}.lock", name.rsplit('\\').next().unwrap_or(name)));
    tokio::task::spawn_blocking(move || {
        crate::disk::create_dir_all(path.parent().unwrap_or(&path))?;
        let file = crate::disk::open(std::fs::File::options().create(true).write(true).truncate(false), &path)?;
        file.lock()?;
        Ok(file)
    })
    .await
    .map_err(std::io::Error::other)?
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Repository {
    pub name: String,
    pub url: String,
    pub id: String,
    pub enabled: bool,
    pub builtin: bool,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Package {
    pub name: String,
    pub display_name: String,
    pub installed: Option<String>,
    pub versions: Vec<String>,
    /// Where its icon comes from ([`crate::icons`]): the listing of its newest version (a listing Orbiters hosts has
    /// the logos creators set) and the websites its manifest names, its author's (`author.url`) and its own
    /// (`siteUrl`).
    pub repository: Option<String>,
    pub author_url: Option<String>,
    pub site_url: Option<String>,
}
impl Package {
    /// Fills the websites from a package manifest where none is known yet.
    pub(crate) fn websites_from(&mut self, manifest: &serde_json::Value) {
        let text = |v: &serde_json::Value| v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(ToOwned::to_owned);
        self.author_url = self.author_url.take().or_else(|| text(&manifest["author"]["url"]));
        self.site_url = self.site_url.take().or_else(|| text(&manifest["siteUrl"]));
    }
}
#[derive(Clone, Debug, Default)]
pub struct View {
    pub repos: Vec<Repository>,
    pub packages: Vec<Package>,
    pub default_path: PathBuf,
    pub warnings: Vec<String>,
}

fn http() -> anyhow::Result<reqwest::Client> {
    Ok(reqwest::Client::builder().user_agent(format!("Orbiters-N4N0/{}", orbiters_core::app_version())).timeout(std::time::Duration::from_secs(90)).build()?)
}
/// Whether VPM's project loader leaves the project as it is: vrc-get's `UnityProject::load` rewrites a manifest holding the
/// "3.2-3.8" range spelling an old vrc-get wrote.
pub(crate) fn loads_unchanged(path: &Path) -> std::io::Result<bool> {
    const REWRITTEN: &[u8] = br#""3.2-3.8""#;
    match std::fs::read(path.join("Packages/vpm-manifest.json")) {
        Ok(manifest) => Ok(!manifest.windows(REWRITTEN.len()).any(|w| w == REWRITTEN)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(true),
        Err(e) => Err(e),
    }
}

/// What the repositories' listings hold, read ([`crate::listings`]).
pub(crate) type Listed = PackageCollection;

pub(crate) struct EnabledCollection {
    pub(crate) inner: std::sync::Arc<crate::listings::Listings>,
    pub(crate) hidden: HashSet<String>,
}
impl EnabledCollection {
    fn enabled(&self, p: vrc_get_vpm::PackageInfo<'_>) -> bool {
        !p.repo().and_then(|r| r.id()).is_some_and(|id| self.hidden.contains(id))
    }
}
impl vrc_get_vpm::PackageCollection for EnabledCollection {
    fn get_all_packages(&self) -> impl Iterator<Item = vrc_get_vpm::PackageInfo<'_>> {
        self.inner.packages.get_all_packages().filter(|p| self.enabled(*p))
    }
    fn find_packages(&self, name: &str) -> impl Iterator<Item = vrc_get_vpm::PackageInfo<'_>> {
        self.inner.packages.find_packages(name).filter(|p| self.enabled(*p))
    }
    fn find_package_by_name(&self, name: &str, selector: VersionSelector) -> Option<vrc_get_vpm::PackageInfo<'_>> {
        self.find_packages(name).filter(|p| selector.satisfies(p.package_json())).max_by_key(|p| p.version())
    }
}
/// The predefined repositories VCC downloads itself, as cache files under `root`.
fn predefined_caches(root: &Path, settings: &Settings) -> Vec<PathBuf> {
    [
        (!settings.ignore_official_repository()).then_some("Repos/vrc-official.json"),
        (!settings.ignore_curated_repository()).then_some("Repos/vrc-curated.json"),
    ]
    .into_iter()
    .flatten()
    .map(|p| root.join(p))
    .collect()
}
/// Every cache of a repository that is downloaded from somewhere: VRChat's and the person's remote ones (a local
/// repository's file is the repository itself, nothing to download).
fn remote_caches(root: &Path, settings: &Settings) -> Vec<PathBuf> {
    let mut caches = predefined_caches(root, settings);
    caches.extend(settings.get_user_repos().iter().filter(|r| r.url().is_some()).map(|r| root.join(r.local_path())));
    caches
}
/// Every file the listings of the environment in `root` are read from.
fn listed_in(root: &Path, settings: &Settings) -> Vec<PathBuf> {
    let mut files = vec![root.join("settings.json"), root.join("vrc-get/settings.json")];
    files.extend(predefined_caches(root, settings));
    files.extend(settings.get_user_repos().iter().map(|r| root.join(r.local_path())));
    files.extend(settings.user_package_folders().iter().map(|p| p.join("package.json")));
    files
}
/// A cache file that is there but cannot be used: empty (written while its disk was full: vrc-get writes it in place),
/// cut short, or not a listing at all. vrc-get takes such a file for a repository never downloaded, and only a refresh
/// downloads it again: until then its packages have no versions and no updates.
pub(crate) fn unusable_cache(path: &Path) -> bool {
    crate::listings::unusable(path, || std::fs::read(path).is_ok_and(|bytes| !is_listing(&bytes)))
}
/// Whether these bytes are a whole listing.
pub(crate) fn is_listing(bytes: &[u8]) -> bool {
    let text = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    serde_json::from_slice::<serde_json::Value>(text).is_ok_and(|v| v.is_object())
}
/// The remote repositories' caches that are there and unusable ([`unusable_cache`]).
fn broken_caches(root: &Path, settings: &Settings) -> Vec<PathBuf> {
    remote_caches(root, settings).into_iter().filter(|p| unusable_cache(p)).collect()
}
/// The broken caches last downloaded again, and when: a repository whose server is down keeps its broken cache, and must
/// not hold every look at the packages with a download.
static BROKEN_TRIED: std::sync::Mutex<Vec<(PathBuf, std::time::Instant)>> = std::sync::Mutex::new(Vec::new());
const BROKEN_RETRY: std::time::Duration = std::time::Duration::from_secs(5 * 60);
/// Whether some of `broken` was not tried lately; those are counted as tried now.
fn retry_broken(broken: &[PathBuf]) -> bool {
    let mut tried = BROKEN_TRIED.locked();
    tried.retain(|(_, at)| at.elapsed() < BROKEN_RETRY);
    let due: Vec<&PathBuf> = broken.iter().filter(|p| !tried.iter().any(|(t, _)| t == *p)).collect();
    let any = !due.is_empty();
    for p in due {
        tried.push((p.clone(), std::time::Instant::now()));
    }
    any
}
/// VRChat's own repositories never downloaded: a computer without Creator Companion (or before its first start). A
/// person's repositories are downloaded when added (a dead one must not hold every look at the packages), but one whose
/// cache is broken counts as never downloaded (at most every few minutes each).
fn missing_cache(root: &Path, settings: &Settings) -> bool {
    predefined_caches(root, settings).iter().any(|p| !p.is_file()) || retry_broken(&broken_caches(root, settings))
}
/// The usable caches as they are now, to put back any that a download leaves broken.
fn usable_caches(root: &Path, settings: &Settings) -> Vec<(PathBuf, Vec<u8>)> {
    remote_caches(root, settings).into_iter().filter(|p| p.is_file() && !unusable_cache(p)).filter_map(|p| Some((p.clone(), std::fs::read(&p).ok()?))).collect()
}
/// Puts back each cache a download left unusable (vrc-get writes over the old file in place, so a full disk leaves it
/// empty): through a file beside it, renamed over it, so that a disk still full leaves it as it is (downloaded again
/// next time) rather than worse. The paths put back.
fn restore_usable(before: &[(PathBuf, Vec<u8>)]) -> Vec<PathBuf> {
    let mut restored = vec![];
    for (path, bytes) in before {
        if !unusable_cache(path) {
            continue;
        }
        let tmp = path.with_extension("json.restore");
        let put = crate::disk::write(&tmp, bytes).and_then(|()| crate::disk::rename(&tmp, path));
        match put {
            Ok(()) => restored.push(path.clone()),
            Err(e) => {
                let _ = crate::disk::remove_file(&tmp);
                eprintln!("the repository cache {} could not be put back: {e}", path.display()); // i18n: not shown (a log line)
            }
        }
    }
    restored
}
/// The environment vrc-get works in: Orbiters' own ([`crate::repos`]), never Creator Companion's folder. The one place one is made.
async fn environment(root: &Path) -> anyhow::Result<(DefaultEnvironmentIo, Settings)> {
    let io = crate::disk::environment_io(crate::repos::prepare(root)?)?;
    let settings = Settings::load(&io).await?;
    Ok((io, settings))
}
/// Before `changes` are made in the project at `path`: none of what they touch is in Creator Companion's or ALCOM's folder, through a
/// link either; and what those programs downloaded already of what is installed is taken.
fn ready(root: &Path, path: &Path, changes: &vrc_get_vpm::unity_project::PendingProjectChanges<'_>) -> anyhow::Result<()> {
    crate::disk::staging(path)?;
    for rel in affected(changes) {
        crate::disk::tree(&path.join(rel.0))?;
    }
    for p in changes.package_changes().values().filter_map(|c| c.as_install()?.install_package()) {
        crate::repos::archive(root, p.name(), &p.version().to_string());
    }
    Ok(())
}
pub(crate) async fn collection(root: &Path, refresh: bool) -> anyhow::Result<(Settings, EnabledCollection)> {
    read_collection(root, Some(refresh)).await
}

/// Never fetch a missing repository during a background check of the cached cards.
pub(crate) async fn cached_collection(root: &Path) -> anyhow::Result<EnabledCollection> {
    Ok(read_collection(root, None).await?.1)
}

async fn read_collection(root: &Path, refresh: Option<bool>) -> anyhow::Result<(Settings, EnabledCollection)> {
    let (io, settings) = environment(root).await?;
    // Repositories turned off remain in the settings; only the collection supplied to the resolver omits them.
    let hidden = crate::repos::hidden(root);
    let root = &crate::repos::dir(root);
    // Without a cache the repository's packages are unknown: download it, as ALCOM does on its first start. `load`
    // downloads every remote repository and writes its cache (its `update_cache`).
    let inner = if refresh.is_some_and(|force| force || missing_cache(root, &settings)) {
        let before = usable_caches(root, &settings);
        // Listings through the same rule as archives: a repository's headers to its own origin only, redirects included.
        let packages = PackageCollection::load(&settings, &io, Some(&crate::vpm_http::Client::new(http()?, &settings)?)).await?;
        restore_usable(&before);
        crate::listings::Listings::new(packages)
    } else {
        crate::listings::load(root, &listed_in(root, &settings), PackageCollection::load_cache(&settings, &io)).await?
    };
    Ok((settings, EnabledCollection { inner, hidden }))
}
/// Whether `url` is a listing Orbiters itself serves (`/vpm/<slug>/index.json` on orbiters.cc, or on either server's API).
pub fn is_orbiters_listing(url: &url::Url) -> bool {
    use orbiters_core::account::Server;
    let at = |base: &str| url::Url::parse(base).is_ok_and(|b| b.host_str() == url.host_str() && b.port_or_known_default() == url.port_or_known_default());
    url.path().starts_with("/vpm/") && (at(Server::Production.website()) || at(Server::Development.website()) || at(Server::Production.api()) || at(Server::Development.api()))
}
/// Asks Orbiters' own listings again ([`is_orbiters_listing`]), and no other: conditional requests while the Unity
/// projects tab is shown (a conditional request each; the server answers "not modified" until a version is published).
/// Whether one changed.
pub async fn refresh_orbiters(root: &Path) -> anyhow::Result<bool> {
    refresh_listings(root, is_orbiters_listing).await
}
/// Asks again the person's repositories `wanted` names, and no other; whether a listing of theirs changed (its cache was written).
pub async fn refresh_listings(root: &Path, wanted: impl Fn(&url::Url) -> bool + Sync) -> anyhow::Result<bool> {
    let (io, settings) = environment(root).await?;
    let repos = crate::repos::dir(root);
    let files: Vec<PathBuf> = settings.get_user_repos().iter().filter(|r| r.url().is_some_and(&wanted)).map(|r| repos.join(r.local_path())).collect();
    if files.is_empty() {
        return Ok(false);
    }
    let stamps = || files.iter().map(|p| crate::listings::stamp(p)).collect::<Vec<_>>();
    let before = stamps();
    let usable = usable_caches(&repos, &settings);
    let client = crate::vpm_http::Client::new(http()?, &settings)?;
    PackageCollection::load(&settings, &io, Some(&crate::vpm_http::Only { client: &client, wanted })).await?;
    restore_usable(&usable);
    Ok(stamps() != before)
}
/// Whether `action` in the project at `path` needs the repositories downloaded first (PRJ-21): not what removes, nor what asks for
/// exact versions the listings here have. The rest may take a version that came out since.
async fn wants_download(root: &Path, path: &Path, action: &Change) -> anyhow::Result<bool> {
    let exact: Vec<(String, String)> = match action {
        Change::Remove(_) => return Ok(false),
        Change::Plan { install, .. } => install.clone(),
        Change::Install { names, .. } => match names.iter().map(|(n, v)| Some((n.clone(), v.clone()?))).collect() {
            Some(exact) => exact,
            None => return Ok(true),
        },
        Change::Resolve => {
            let Ok(bytes) = std::fs::read(path.join("Packages/vpm-manifest.json")) else { return Ok(true) };
            let manifest: serde_json::Value = serde_json::from_slice(&bytes)?;
            let locked = manifest["locked"].as_object().cloned().unwrap_or_default();
            // A package asked for and not locked (a template's) takes the newest.
            if manifest["dependencies"].as_object().is_some_and(|d| d.keys().any(|name| !locked.contains_key(name))) {
                return Ok(true);
            }
            let missing = locked.iter().filter(|(name, _)| !path.join("Packages").join(name).join("package.json").is_file());
            missing.map(|(name, p)| (name.clone(), p["version"].as_str().unwrap_or_default().to_string())).collect()
        }
    };
    let (_, packages) = collection(root, false).await?;
    Ok(!exact.iter().all(|(name, version)| version.parse().is_ok_and(|v| packages.find_package_by_name(name, VersionSelector::specific_version(&v)).is_some())))
}
pub async fn view(root: &Path, project: Option<&Path>, refresh: bool) -> anyhow::Result<View> {
    let (settings, collection) = collection(root, refresh).await?;
    let hidden = crate::repos::hidden(root);
    let mut repos = vec![];
    let files = crate::repos::files(root);
    for r in settings.get_user_repos() {
        let id = r.id().unwrap_or_default().to_string();
        repos.push(Repository {
            name: r.name().unwrap_or(&id).into(),
            url: r.url().map(ToString::to_string).unwrap_or_else(|| files.get(r.local_path()).map_or(r.local_path(), PathBuf::as_path).display().to_string()),
            enabled: !hidden.contains(&id),
            id,
            builtin: false,
        });
    }
    for r in collection.inner.packages.get_remote() {
        let id = r.id().unwrap_or_default();
        if repos.iter().all(|r| r.id != id) {
            repos.push(Repository {
                name: r.name().unwrap_or(id).into(),
                url: r.url().map(ToString::to_string).unwrap_or_default(),
                id: id.into(),
                enabled: !hidden.contains(id),
                builtin: true,
            });
        }
    }
    let mut packages: BTreeMap<String, Package> = BTreeMap::new();
    // The iterator contains every version; sort with VPM's SemVer ordering before producing strings.
    let mut all: Vec<_> = collection.get_all_packages().collect();
    all.sort_by(|a, b| b.version().cmp(a.version()));
    for p in all {
        let row = packages.entry(p.name().into()).or_insert_with(|| {
            let mut row = Package {
                name: p.name().into(),
                display_name: p.package_json().display_name().unwrap_or(p.name()).into(),
                repository: p.repo().and_then(|r| r.url()).map(ToString::to_string),
                ..Default::default()
            };
            if let Some(sites) = collection.inner.websites(&p) {
                (row.author_url, row.site_url) = (sites.author_url, sites.site_url);
            }
            row
        });
        let v = p.version().to_string();
        if !row.versions.contains(&v) {
            row.versions.push(v);
        }
    }
    if let Some(project) = project {
        if let Ok(s) = std::fs::read_to_string(project.join("Packages/vpm-manifest.json")) {
            let v: serde_json::Value = serde_json::from_str(&s)?;
            if let Some(locked) = v["locked"].as_object() {
                for (name, p) in locked {
                    let row = packages.entry(name.clone()).or_insert_with(|| Package { name: name.clone(), display_name: name.clone(), ..Default::default() });
                    row.installed = p["version"].as_str().map(ToOwned::to_owned);
                    if let Ok(b) = std::fs::read(project.join("Packages").join(name).join("package.json")) {
                        if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&b) {
                            if let Some(n) = v["displayName"].as_str() {
                                row.display_name = n.into();
                            }
                            row.websites_from(&v);
                        }
                    }
                }
            }
        }
    }
    Ok(View {
        repos,
        packages: packages.into_values().collect(),
        default_path: settings
            .default_project_path()
            .map(PathBuf::from)
            .unwrap_or_else(|| orbiters_home::document_dir().unwrap_or_else(std::env::temp_dir).join("VRChat Projects")),
        warnings: vec![],
    })
}

/// Adds a repository to Orbiters' own: Creator Companion and ALCOM keep theirs as they are.
pub async fn add_repo(root: &Path, url: &str, headers: BTreeMap<String, String>) -> anyhow::Result<()> {
    let url = url::Url::parse(url)?;
    if !matches!(url.scheme(), "https" | "http") {
        bail!("{}", tr("A repository URL must use HTTPS or HTTP."));
    }
    // One of theirs that was removed here is there again.
    let id = crate::repos::their_repository(root, url.as_str());
    crate::repos::choose(root, |c| {
        c.removed.remove(url.as_str());
        if let Some(id) = &id {
            c.removed.remove(id);
        }
    })?;
    let (io, mut settings) = environment(root).await?;
    if settings.get_user_repos().iter().any(|r| r.url() == Some(&url)) {
        return Ok(());
    }
    let client = crate::vpm_http::Client::new(http()?, &settings)?.with_new_repository(&url, &headers);
    environment::add_remote_repo(&mut settings, url.clone(), None, headers.iter().map(|(k, v)| (k.as_str().into(), v.as_str().into())).collect(), &io, &client).await?;
    let new = settings.get_user_repos().iter().find(|r| r.url() == Some(&url)).context("no repository")?; // i18n: not shown (vrc-get just added it)
    let added = crate::repos::Added {
        url: url.to_string(),
        name: new.name().map(ToOwned::to_owned),
        id: new.id().map(ToOwned::to_owned),
        headers,
        file: new.local_path().file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
    };
    crate::repos::choose(root, |c| {
        c.added.retain(|a| a.url != added.url);
        c.added.push(added);
    })
}
/// Takes a repository out of Orbiters'; one of Creator Companion's or ALCOM's stays there.
pub async fn remove_repo(root: &Path, id: &str) -> anyhow::Result<()> {
    let (_, settings) = environment(root).await?;
    let found: Vec<(Option<String>, Option<String>)> =
        settings.get_user_repos().iter().filter(|r| r.id() == Some(id)).map(|r| (r.id().map(ToOwned::to_owned), r.url().map(ToString::to_string))).collect();
    let theirs = crate::repos::their_repositories(root);
    crate::repos::choose(root, |c| {
        for (id, url) in found {
            let own = |a: &crate::repos::Added| (url.is_some() && Some(&a.url) == url.as_ref()) || (a.id.is_some() && a.id == id);
            c.added.retain(|a| !own(a));
            // By its URL: another one that takes the same id later is another one.
            c.removed.extend(url.or(id).filter(|r| theirs.contains(r)));
        }
    })
}
/// Turns a repository on or off in Orbiters.
pub async fn set_enabled(root: &Path, id: &str, enabled: bool) -> anyhow::Result<()> {
    crate::repos::choose(root, |c| {
        let (to, from) = if enabled { (&mut c.on, &mut c.off) } else { (&mut c.off, &mut c.on) };
        from.remove(id);
        to.insert(id.into());
    })
}

const PACKAGES_LOCK: &str = "Global\\Orbiters.Vpm.Packages";

#[derive(Clone, Debug)]
pub enum Change {
    Install { names: Vec<(String, Option<String>)>, prerelease: bool },
    Remove(String),
    Resolve,
    /// A conflict's plan ([`crate::coherent`]), confirmed: `remove` first, then the exact versions of `install`.
    /// Any failure puts the project's manifest back and restores its packages.
    Plan { install: Vec<(String, String)>, remove: Vec<String>, prerelease: bool },
}
pub(crate) fn may_change(path: &Path) -> anyhow::Result<()> {
    use crate::unity6::authority::{allow, Action};
    allow(&crate::data_dir(), path, Action::Packages).map(|_| ()).map_err(|why| anyhow::anyhow!("{why}"))
}

pub async fn change(root: &Path, path: &Path, action: Change) -> anyhow::Result<()> {
    change_with(root, path, action, &crate::starting::Request::new(), &crate::starting::Here, crate::starting::here()).await
}

/// Unity has the project open, and the change was only for a closed one ([`change_while_closed`]): nothing was changed.
#[derive(Debug)]
pub struct OpenInUnity;
impl std::fmt::Display for OpenInUnity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(tr("The project is open in Unity: its packages were not changed."))
    }
}
impl std::error::Error for OpenInUnity {}

/// [`change`] for a project closed in Unity alone, one nobody asked for just now ([`crate::keep`]): refused with [`OpenInUnity`] as
/// soon as `open` says Unity has it, up to right before anything is changed (this app's own starts of Unity wait for its end). `stop`
/// ends it at its next safe point.
pub async fn change_while_closed(root: &Path, path: &Path, action: Change, open: &(dyn Fn(&Path) -> bool + Sync), stop: &crate::starting::Stop) -> anyhow::Result<()> {
    change_when(root, path, action, &crate::starting::Request::stopped_by(stop), &crate::starting::Here, crate::starting::here(), Some(open)).await
}
/// [`change`] whose waits end when `cancel` is set (a job of the bridge: `unity_cancel_job`).
pub async fn change_cancellable(root: &Path, path: &Path, action: Change, cancel: std::sync::Arc<std::sync::atomic::AtomicBool>) -> anyhow::Result<()> {
    change_with(root, path, action, &crate::starting::Request::with_cancel(cancel), &crate::starting::Here, crate::starting::here()).await
}

/// What a change was allowed on, as it began (REVIEW-2 F02): the project's folder itself (not another one put at its path, a
/// restore or a copy) and the packages its list names and locks. Checked again, with what may be done with the project, after
/// every wait: a change that waited never runs on a project that changed meanwhile.
pub(crate) struct Approved {
    folder: crate::owned::FileId,
    list: Option<serde_json::Value>,
}

impl Approved {
    pub(crate) fn list(path: &Path) -> Option<serde_json::Value> {
        Self::list_of(&path.join("Packages/vpm-manifest.json"))
    }

    fn list_of(file: &Path) -> Option<serde_json::Value> {
        let bytes = std::fs::read(file).ok()?;
        let text = String::from_utf8_lossy(&bytes);
        let v: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
        // What it asks for and locks; how it is written (spacing, order of keys) does not matter.
        Some(serde_json::json!({ "dependencies": v["dependencies"], "locked": v["locked"] }))
    }

    fn take(path: &Path) -> anyhow::Result<Self> {
        Ok(Self { folder: crate::owned::id_of(path)?, list: Self::list(path) })
    }

    fn still(&self, path: &Path) -> anyhow::Result<()> {
        may_change(path)?;
        anyhow::ensure!(
            crate::owned::is_same(path, self.folder) && Self::list(path) == self.list,
            "{}",
            tr!("{path} changed while this package change waited (another program, a restore or a copy): nothing was changed. Look at its packages again.", path = path.display())
        );
        Ok(())
    }
}

/// [`change`] with its request (one cancel, one deadline for all its waits) and, for tests, the computer and the openings it looks at.
pub(crate) async fn change_with(
    root: &Path,
    path: &Path,
    action: Change,
    request: &crate::starting::Request,
    system: &dyn crate::starting::System,
    openings: &crate::starting::Openings,
) -> anyhow::Result<()> {
    change_when(root, path, action, request, system, openings, None).await
}

/// `closed`: only while it says the project is not open in Unity.
async fn change_when(
    root: &Path,
    path: &Path,
    action: Change,
    request: &crate::starting::Request,
    system: &dyn crate::starting::System,
    openings: &crate::starting::Openings,
    closed: Option<&(dyn Fn(&Path) -> bool + Sync)>,
) -> anyhow::Result<()> {
    use crate::starting::{Making, Waiting};
    let still_closed = || match closed {
        Some(open) if open(path) || openings.opening(system, path) => Err(anyhow::Error::from(OpenInUnity)),
        _ => Ok(()),
    };
    still_closed()?;
    // A Unity 6 trial keeps its packages until Creator Companion migrated it, whoever asks (the page, the bridge, the
    // Toolkit's update).
    may_change(path)?;
    // Before anything is made, here or in Orbiters' own folder.
    crate::disk::staging(path)?;
    let approved = Approved::take(path)?;
    // The project's gate (`starting`): no start of Unity by this app until the change ended. Then, never while Unity is opening
    // the project: replaced under an editor loading their assemblies, its packages left it stuck on its splash (2026-12-01).
    let _gate = openings.gate_for_change(root, path, request).await?;
    openings.clear_of_opening(system, path, request).await?;
    let _packages = crate::package_lock::for_change(path, request).await?;
    // The same project, still to be changed so, before anything is put back or changed (REVIEW-2 F02).
    approved.still(path)?;
    still_closed()?;
    // Serialize mutations across this app's windows. VCC's database has its own upstream shared LiteDB mutex.
    let (io, _) = environment(root).await?;
    let mut lock = named_lock(&io, &crate::repos::dir(root), PACKAGES_LOCK).await?;
    // A plan an earlier run stopped halfway is said first, from its journal (kept outside the project), before any repository is
    // reached. Those of 0.3.8 and before are in a folder beside Creator Companion's files, and are only read.
    unfinished(path, &plan_journals(root), true)?;
    unfinished(path, &old_plan_journals(root), false)?;
    crate::installs::recover(root, path)?;
    // Downloaded without the lock: a host that does not answer must not hold every other window's change.
    let (settings, packages) = if wants_download(root, path, &action).await? {
        drop(lock);
        let downloaded = collection(root, true).await?;
        lock = named_lock(&io, &crate::repos::dir(root), PACKAGES_LOCK).await?;
        downloaded
    } else {
        collection(root, false).await?
    };
    let _lock = lock;
    // Unity started on it by another program (Unity Hub, Creator Companion) while this downloaded: waited for again, and what
    // was allowed checked again after.
    openings.clear_of_opening(system, path, request).await?;
    approved.still(path)?;
    still_closed()?;
    // A private repository's headers go to its own origin only, not to wherever its listing puts an archive (AS-11).
    let client = crate::vpm_http::Client::new(http()?, &settings)?;
    let mut project = UnityProject::load(crate::disk::project_io(path)?).await?;
    if let Change::Plan { install, remove, prerelease } = &action {
        let making = request.making().await;
        request.go_on(Waiting::ForUnity)?;
        let made = apply_plan(root, &io, &client, &packages, path, project, install, remove, *prerelease, &plan_journals(root), request, making).await;
        request.makes(Making::Nothing);
        return made;
    }
    let mut asked: Vec<(String, String)> = vec![];
    let changes = match &action {
        Change::Plan { .. } => unreachable!(),
        Change::Resolve => project.resolve_request(&packages).await?,
        Change::Remove(name) => project.remove_request(&[name.as_str()]).await?,
        Change::Install { names, prerelease } => {
            let mut requested = vec![];
            for (name, version) in names {
                let version = version.as_deref().map(str::parse).transpose()?;
                let selector = version
                    .as_ref()
                    .map(VersionSelector::specific_version)
                    .unwrap_or_else(|| VersionSelector::latest_for(Some(project.unity_version()), *prerelease));
                let p = packages
                    .find_package_by_name(name, selector)
                    .with_context(|| tr!("No compatible version of {name} is available in enabled repositories.", name = name))?;
                asked.push((p.name().to_string(), p.version().to_string()));
                requested.push(p);
            }
            project.add_package_request(&packages, &requested, vrc_get_vpm::unity_project::AddPackageOperation::AutoDetected, *prerelease).await?
        }
    };
    if crate::coherent::conflicts(&project, &changes) {
        // An install that conflicts: refused, with the plan that makes it coherent (the desktop shows it to confirm).
        if let Change::Install { prerelease, .. } = &action {
            let plan = crate::coherent::solve_with(&project, &packages, &asked, &[], *prerelease).await;
            return Err(crate::coherent::Conflicted { plan }.into());
        }
        bail!(
            "{}",
            tr!(
                "These package changes conflict with installed packages: {names}. No changes were applied.",
                names = changes.conflicts().keys().map(|s| s.as_ref()).collect::<Vec<_>>().join(", ")
            )
        );
    }
    ready(root, path, &changes)?;
    // Cancelled while it was being prepared: nothing is changed (REVIEW-2 F03).
    request.go_on(Waiting::ForUnity)?;
    let folders = changes.conflicts().values().flat_map(|c| c.unlocked_names()); // (ours, in no list: replaced)
    let names: std::collections::BTreeSet<&str> = changes.package_changes().keys().chain(folders).map(|name| name.as_ref()).collect();
    let making = crate::installs::Installing::begin(root, path, names.into_iter())?;
    let Err(e) = project.apply_pending_changes(&PackageInstaller::new(&io, Some(&client)), changes).await else {
        // apply_pending_changes has saved the manifests before reporting success.
        making.over();
        return Ok(());
    };
    // What vrc-get could not move back (its folder in use a moment ago) is tried once more, and said where it stays.
    drop(making);
    Err(match crate::installs::recover(root, path) {
        Ok(()) => anyhow::Error::from(e).context(tr("Nothing was changed: the project's packages are as they were")),
        Err(left) => anyhow::Error::from(e).context(left.to_string()),
    })
}

#[allow(clippy::too_many_arguments)]
async fn apply_plan(
    root: &Path,
    io: &DefaultEnvironmentIo,
    client: &crate::vpm_http::Client,
    packages: &EnabledCollection,
    path: &Path,
    project: UnityProject,
    install: &[(String, String)],
    remove: &[String],
    prerelease: bool,
    journals: &Path,
    request: &crate::starting::Request,
    making: tokio::sync::MutexGuard<'_, ()>,
) -> anyhow::Result<()> {
    use crate::starting::Making;
    let go_on = || request.go_on(crate::starting::Waiting::ForUnity);
    // Every version asked for is looked up before anything changes: one gone from the repositories changes nothing.
    let mut requested = vec![];
    for (name, version) in install {
        let v: vrc_get_vpm::version::Version = version.parse()?;
        requested.push(
            packages
                .find_package_by_name(name, VersionSelector::specific_version(&v))
                .with_context(|| tr!("{name} {version} is no longer in the enabled repositories.", name = name, version = version))?,
        );
    }
    // Everything the plan changes is kept as it is (local edits, bytes no repository has) until the whole plan has gone
    // through (PROJECTS-35): the manifest, then before each phase the folders and old assets VPM is about to remove or
    // replace there (packages removed only because nothing else needed them any more included). A journal beside them
    // lets the next package action finish putting them back if the app stops halfway.
    let mut kept = Kept::begin(path, journals)?;
    let installer = PackageInstaller::new(io, Some(client));
    // The long part of a change is what the library downloads and unpacks beside the packages, in `Temp`: it can be left at any moment.
    // What follows is a few renames and the package list, always finished.
    let stoppable = Stoppable { installer: &installer, request };
    let result: anyhow::Result<()> = async {
        let mut project = project;
        if !remove.is_empty() {
            let names: Vec<&str> = remove.iter().map(String::as_str).collect();
            let changes = project.remove_request(&names).await?;
            request.makes(Making::Copies);
            kept.take(&affected(&changes), &go_on)?;
            ready(root, path, &changes)?;
            request.makes(Making::Installs);
            project.apply_pending_changes(&stoppable, changes).await?;
            project.save().await?;
            project = UnityProject::load(crate::disk::project_io(path)?).await?;
        }
        let changes = project.add_package_request(packages, &requested, vrc_get_vpm::unity_project::AddPackageOperation::AutoDetected, prerelease).await?;
        if crate::coherent::conflicts(&project, &changes) {
            let names = crate::coherent::solve_with(&project, packages, install, &[], prerelease).await.who();
            bail!("{}", tr!("The plan conflicts again with: {names} (the repositories changed since it was made).", names = names));
        }
        request.makes(Making::Copies);
        kept.take(&affected(&changes), &go_on)?;
        kept.journal.last = true;
        kept.write()?;
        ready(root, path, &changes)?;
        go_on()?;
        request.makes(Making::Installs);
        project.apply_pending_changes(&stoppable, changes).await?;
        project.save().await?;
        Ok(())
    }
    .await;
    let Err(e) = result else {
        request.makes(Making::Clears);
        kept.closed()?;
        drop(making);
        kept.finish();
        return Ok(());
    };
    request.makes(Making::PutsBack);
    // Most often nothing of the project was touched, or the library moved it back: seen, not made again.
    let settled = kept.settle();
    if let Ok(Settled::AsBefore | Settled::WentThrough) = settled {
        // A quit waits no longer: copies it leaves behind go before the next change (60691: thousands of files, on a slow disk).
        drop(making);
        kept.finish();
    }
    match settled {
        Ok(Settled::AsBefore) => {
            go_on()?;
            return Err(e.context(tr("Nothing was changed: the project's packages are as they were")));
        }
        Ok(Settled::WentThrough) => return Ok(()),
        Ok(Settled::Unknown) | Err(_) => {}
    }
    // Rolled back: the manifest as it was, whatever else is missing restored by VPM, then the kept entries over what
    // the resolver put there (the exact bytes the project had win). Each step is tried whatever the others did.
    let mut problems: Vec<String> = vec![];
    if let Err(r) = kept.put_back_manifest() {
        problems.push(r.to_string());
    }
    let restored: anyhow::Result<()> = async {
        // (A quit waits for no download: everything the plan touches was kept, and goes back below.)
        if request.cancelled() {
            return Ok(());
        }
        let mut project = UnityProject::load(crate::disk::project_io(path)?).await?;
        let changes = project.resolve_request(packages).await?;
        ready(root, path, &changes)?;
        project.apply_pending_changes(&installer, changes).await?;
        project.save().await?;
        Ok(())
    }
    .await;
    problems.extend(kept.put_back());
    if problems.is_empty() {
        kept.finish();
    }
    let dir = kept.dir.clone();
    Err(match (restored, problems.is_empty()) {
        (Ok(()), true) => e.context(tr("Nothing was changed: the project's packages are as they were")),
        (Err(r), true) => e.context(tr!("The package list was put back, but restoring its packages failed ({why}): use Restore", why = format!("{r:#}"))),
        (_, false) => e.context(tr!(
            "Not everything could be put back: {problems}. What the project had is kept in {path}; the next package change puts it back.",
            problems = problems.join("; "),
            path = dir.display()
        )),
    })
}

/// What `changes` removes or replaces in the project, relative to it: each package's folder and each old asset (with
/// its `.meta`).
///
/// With the version each package it installs will have.
fn affected(changes: &vrc_get_vpm::unity_project::PendingProjectChanges<'_>) -> Vec<(PathBuf, Option<String>)> {
    let to = |change: &vrc_get_vpm::unity_project::pending_project_changes::PackageChange<'_>| Some(change.as_install()?.install_package()?.version().to_string());
    let mut paths: Vec<(PathBuf, Option<String>)> = changes.package_changes().iter().map(|(name, change)| (Path::new("Packages").join(name.as_ref()), to(change))).collect();
    // A folder in no list that one of them takes the place of, under another name.
    for folder in changes.conflicts().values().flat_map(|c| c.unlocked_names()).filter(|f| !changes.package_changes().contains_key(*f)) {
        paths.push((Path::new("Packages").join(folder.as_ref()), None));
    }
    for (p, _) in changes.remove_legacy_files().iter().chain(changes.remove_legacy_folders()) {
        paths.push((p.to_path_buf(), None));
        let mut meta = p.as_os_str().to_owned();
        meta.push(".meta");
        paths.push((PathBuf::from(meta), None));
    }
    paths
}

/// The library's installer, left as soon as its request is cancelled.
struct Stoppable<'a, I> {
    installer: &'a I,
    request: &'a crate::starting::Request,
}

impl<I: vrc_get_vpm::PackageInstaller> vrc_get_vpm::PackageInstaller for Stoppable<'_, I> {
    async fn install_package(&self, io: &crate::disk::ProjectIo, package: vrc_get_vpm::PackageInfo<'_>, dest_dir: &Path, abort: &vrc_get_vpm::AbortCheck) -> std::io::Result<()> {
        let stopped = async {
            while !self.request.cancelled() {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        };
        tokio::select! {
            done = self.installer.install_package(io, package, dest_dir, abort) => done,
            () = stopped => Err(std::io::ErrorKind::Interrupted.into()),
        }
    }
}

/// `bytes` written over `path` through a file beside it, renamed over it: never a half-written file.
pub(crate) fn replace_bytes(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension(format!("json.orbiters-{}", uuid::Uuid::new_v4().simple()));
    let written = (|| {
        use std::io::Write as _;
        let mut file = crate::disk::open(std::fs::File::options().write(true).create_new(true), &tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        crate::disk::rename(&tmp, path)
    })();
    if written.is_err() {
        let _ = crate::disk::remove_file(&tmp);
    }
    written
}

/// Where the journals of package plans are: in Orbiters' data folder, outside every project (verifier round 2). A journal found
/// anywhere else (in a project copied or imported from elsewhere) is never acted on.
fn plan_journals(root: &Path) -> PathBuf {
    crate::repos::dir(root).join("package-plans")
}
/// Where they were up to 0.3.8, in a folder beside Creator Companion's files: only read.
fn old_plan_journals(root: &Path) -> PathBuf {
    root.join("Orbiters").join("package-plans")
}
/// The manifest as it was, in the plan's folder of copies.
const MANIFEST_KEPT: &str = "vpm-manifest.json";

/// One thing a plan may change, as it was before.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Before {
    /// There, copied under `entries/`.
    Kept,
    /// Not there: what the plan puts there goes on a rollback.
    Absent,
    /// A link (a package folder linked from elsewhere) to this target: made again on a rollback.
    Link(PathBuf),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Item {
    path: PathBuf,
    before: Before,
    /// The version the plan puts there, of a package it installs.
    #[serde(default)]
    to: Option<String>,
    /// Put back already (a rollback that stopped halfway is finished from here, never redone).
    #[serde(default)]
    restored: bool,
}

/// A plan's journal: the project it was written for (by place and folder identity), its folder of copies (the same),
/// its state and items.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Journal {
    project: PathBuf,
    project_id: crate::owned::FileId,
    staging: PathBuf,
    staging_id: crate::owned::FileId,
    state: String,
    /// Its last part began: with all of `items` as that part leaves them, the plan went through.
    #[serde(default)]
    last: bool,
    items: Vec<Item>,
}

/// What is told of a plan that ended before its journal was closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Settled {
    /// The project is as it was before the plan.
    AsBefore,
    WentThrough,
    /// Not told for sure: nothing was touched.
    Unknown,
}

/// What is now where one thing of a plan was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stands {
    AsBefore,
    /// Nothing: moved away to be replaced.
    Gone,
    /// What the plan put there.
    ThePlans,
    Unknown,
}

/// What a plan changes, kept as it was: the manifest and each entry in a folder of the project this plan made
/// (`.orbiters-plan-<id>`, same disk for the moves back), described by a journal outside the project.
struct Kept {
    project: PathBuf,
    dir: PathBuf,
    journal_path: PathBuf,
    journal: Journal,
}

/// Whether `rel` is a place a plan may change: under the project's Packages or Assets, plain names only.
fn allowed(rel: &Path) -> bool {
    rel.components().all(|c| matches!(c, std::path::Component::Normal(_)))
        && rel.components().next().is_some_and(|c| c.as_os_str() == "Packages" || c.as_os_str() == "Assets") // i18n: not shown (folder names)
        && rel.components().count() >= 2
}

impl Kept {
    /// The folder, the manifest kept and the journal ("pending"): before anything changes.
    fn begin(project: &Path, journals: &Path) -> anyhow::Result<Kept> {
        let id = uuid::Uuid::new_v4().simple().to_string();
        let dir = project.join(format!(".orbiters-plan-{id}"));
        let started = (|| -> anyhow::Result<Kept> {
            crate::disk::create_dir_all(journals)?;
            crate::disk::create_dir(&dir)?;
            crate::disk::copy(project.join("Packages/vpm-manifest.json"), dir.join(MANIFEST_KEPT))?;
            let journal = Journal {
                project: project.to_path_buf(),
                project_id: crate::owned::id_of(project)?,
                staging: dir.clone(),
                staging_id: crate::owned::id_of(&dir)?,
                state: "pending".into(),
                last: false,
                items: vec![],
            };
            let kept = Kept { project: project.to_path_buf(), dir: dir.clone(), journal_path: journals.join(format!("{id}.json")), journal };
            kept.write()?;
            Ok(kept)
        })();
        started.map_err(|e| {
            let _ = crate::disk::remove_dir_all(&dir);
            e.context(tr("Could not keep a copy of the package list before changing it: nothing was changed"))
        })
    }
    fn write(&self) -> std::io::Result<()> {
        replace_bytes(&self.journal_path, &serde_json::to_vec_pretty(&self.journal).unwrap_or_default())
    }
    /// What `paths` (relative to the project) are now, before the phase that changes them, for those not kept yet: a
    /// copy, a link's target, or that nothing is there. Fails, changing nothing more, when one cannot be read or copied, or when
    /// `go_on` does (asked before each file).
    fn take(&mut self, paths: &[(PathBuf, Option<String>)], go_on: &dyn Fn() -> anyhow::Result<()>) -> anyhow::Result<()> {
        for (rel, version) in paths {
            go_on()?;
            if let Some(item) = self.journal.items.iter_mut().find(|i| &i.path == rel) {
                item.to = version.clone();
                continue;
            }
            if !allowed(rel) {
                continue;
            }
            let from = self.project.join(rel);
            let failed = |e: anyhow::Error| e.context(tr!("Could not keep a copy of {name} before changing it: nothing was changed", name = rel.display()));
            let before = match std::fs::symlink_metadata(&from) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Before::Absent,
                Err(e) => return Err(failed(e.into())),
                Ok(m) if m.file_type().is_symlink() || is_link(&from) => Before::Link(link_target(&from).map_err(|e| failed(e.into()))?),
                Ok(m) => {
                    let to = self.dir.join("entries").join(rel);
                    crate::disk::create_dir_all(to.parent().unwrap_or(&self.dir))
                        .map_err(anyhow::Error::from)
                        .and_then(|()| if m.is_dir() { copy_tree(&from, &to, go_on) } else { crate::disk::copy(&from, &to).map(drop).map_err(anyhow::Error::from) })
                        .map_err(failed)?;
                    Before::Kept
                }
            };
            self.journal.items.push(Item { path: rel.clone(), before, to: version.clone(), restored: false });
            self.write()?;
        }
        Ok(())
    }
    fn put_back_manifest(&self) -> anyhow::Result<()> {
        let bytes = std::fs::read(self.dir.join(MANIFEST_KEPT))?;
        replace_bytes(&self.project.join("Packages/vpm-manifest.json"), &bytes)
            .map_err(|r| anyhow::anyhow!("{}", tr!("The package list could not be put back ({why}): use Restore", why = r)))
    }
    /// Every item back as it was, in place of what the plan left there; each tried whatever the others did and marked
    /// done in the journal. What could not be put back, named (its copy stays).
    fn put_back(&mut self) -> Vec<String> {
        let mut problems = vec![];
        for i in 0..self.journal.items.len() {
            let item = self.journal.items[i].clone();
            if item.restored {
                continue;
            }
            let at = self.project.join(&item.path);
            let from = self.dir.join("entries").join(&item.path);
            let put = (|| -> std::io::Result<()> {
                // A copy that cannot be read is not taken as put back: the rollback stops there, the journal stays.
                if item.before == Before::Kept {
                    std::fs::symlink_metadata(&from)?;
                }
                match std::fs::symlink_metadata(&at) {
                    Ok(m) if m.file_type().is_symlink() || is_link(&at) => crate::disk::remove_dir(&at).or_else(|_| crate::disk::remove_file(&at))?,
                    // Out in one move, then removed with the copies: a process ended here leaves no half of a folder.
                    Ok(_) => crate::disk::rename(&at, self.dir.join(format!("replaced-{}", uuid::Uuid::new_v4().simple())))?,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e),
                }
                match &item.before {
                    Before::Absent => Ok(()),
                    Before::Kept => {
                        if let Some(parent) = at.parent() {
                            crate::disk::create_dir_all(parent)?;
                        }
                        crate::disk::rename(&from, &at)
                    }
                    Before::Link(target) => make_link(target, &at),
                }
            })();
            match put {
                Ok(()) => {
                    self.journal.items[i].restored = true;
                    let _ = self.write();
                }
                Err(e) => problems.push(tr!("{name} could not be put back ({why}): its copy is kept at {path}", name = item.path.display(), why = e, path = from.display())),
            }
        }
        problems
    }
    /// How `item` stands in the project now.
    fn stands(&self, item: &Item) -> std::io::Result<Stands> {
        let (at, copy) = (self.project.join(&item.path), self.dir.join("entries").join(&item.path));
        let is_there = match std::fs::symlink_metadata(&at) {
            Ok(_) => true,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
            Err(e) => return Err(e),
        };
        let as_before = match &item.before {
            Before::Absent => !is_there,
            _ if !is_there => return Ok(Stands::Gone),
            Before::Link(target) => is_link(&at) && link_target(&at).is_ok_and(|now| &now == target),
            // (The copy goes back by one rename: gone with something in its place, it was put back.)
            Before::Kept => !copy.try_exists()? || same_content(&copy, &at)?,
        };
        let the_plans = || item.to.is_some() && !is_link(&at) && crate::installs::version_in(&at) == item.to;
        Ok(if as_before { Stands::AsBefore } else if the_plans() { Stands::ThePlans } else { Stands::Unknown })
    }

    /// A plan that ended before its journal was closed, told from what is there: the library saves the package list last, in one piece,
    /// after moving whole folders. With the list as it was, what the plan had moved away is put back and what it had put there is
    /// set aside; with the list and the packages it was to leave, it went through. Anything else (the owner's work since) is not
    /// touched. Can be stopped anywhere and begun again. Settled, only its copies are left ([`Kept::finish`]).
    fn settle(&self) -> anyhow::Result<Settled> {
        let list = |file: &Path| Approved::list_of(file);
        let (Some(was), Some(now)) = (list(&self.dir.join(MANIFEST_KEPT)), list(&self.project.join("Packages/vpm-manifest.json"))) else { return Ok(Settled::Unknown) };
        let stands = self.journal.items.iter().map(|i| Ok((i, self.stands(i)?))).collect::<std::io::Result<Vec<_>>>()?;
        let settled = if was == now {
            if stands.iter().any(|(_, s)| *s == Stands::Unknown) {
                return Ok(Settled::Unknown);
            }
            for (item, stands) in &stands {
                let at = self.project.join(&item.path);
                if *stands == Stands::ThePlans {
                    self.set_aside(item)?;
                }
                match &item.before {
                    _ if *stands == Stands::AsBefore => {}
                    Before::Absent => {}
                    Before::Kept => crate::disk::rename(self.dir.join("entries").join(&item.path), &at)?,
                    Before::Link(target) => make_link(target, &at)?,
                }
            }
            Settled::AsBefore
        } else {
            // (The old assets a package replaces go after the list is saved: still there as they were, they go now.)
            let asset = |item: &Item| !item.path.starts_with("Packages"); // i18n: not shown (a folder's name)
            let left = |(item, stands): &(&Item, Stands)| {
                let listed = item.path.file_name().and_then(|name| now["locked"][name.to_string_lossy().as_ref()]["version"].as_str());
                match item.to {
                    Some(_) => listed == item.to.as_deref() && crate::installs::version_in(&self.project.join(&item.path)) == item.to,
                    None if asset(item) => *stands != Stands::Unknown,
                    None => listed.is_none() && (*stands == Stands::Gone || item.before == Before::Absent && *stands == Stands::AsBefore),
                }
            };
            if !self.journal.last || !stands.iter().all(left) {
                return Ok(Settled::Unknown);
            }
            for (item, _) in stands.iter().filter(|(i, s)| asset(i) && i.before != Before::Absent && *s == Stands::AsBefore) {
                self.set_aside(item)?;
            }
            Settled::WentThrough
        };
        self.closed()?;
        Ok(settled)
    }

    /// Moves what is at `item`'s place out of Unity's sight, beside the project's folders: never removed.
    fn set_aside(&self, item: &Item) -> std::io::Result<()> {
        let id = self.dir.file_name().unwrap_or_default().to_string_lossy().replace(".orbiters-plan-", ""); // i18n: not shown (a folder's name)
        let aside = self.project.join(format!(".orbiters-added-{id}")).join(&item.path);
        crate::disk::create_dir_all(aside.parent().unwrap_or(&self.project))?;
        crate::disk::rename(self.project.join(&item.path), aside)
    }

    /// Nothing is waiting in the copies any more: the journal says so (or goes) before they go, so that a stop between leaves no
    /// question. Should neither be possible, the next change could take the finished plan for a stopped one: that is an error, never ignored.
    fn closed(&self) -> anyhow::Result<()> {
        let closed = Journal { state: "committed".into(), ..self.journal.clone() };
        if replace_bytes(&self.journal_path, &serde_json::to_vec_pretty(&closed).unwrap_or_default()).is_err() && crate::disk::remove_file(&self.journal_path).is_err() {
            bail!("{}", tr!("The packages were changed, but the record of the change at {path} could not be closed: remove it before the next package change", path = self.journal_path.display()));
        }
        Ok(())
    }
    /// [`Kept::finish`], its folder only when it is the very one it made.
    fn finish_if(&self, there: bool) {
        if there {
            self.finish();
        } else {
            let _ = crate::disk::remove_file(&self.journal_path);
        }
    }
    /// The copies and the journal go (nothing is waiting in them any more).
    fn finish(&self) {
        if let Err(e) = crate::disk::remove_dir_all(&self.dir) {
            eprintln!("the copies kept for a package plan could not be removed from {}: {e}", self.dir.display()); // i18n: not shown (a log line)
        }
        let _ = crate::disk::remove_file(&self.journal_path);
    }
}

fn link_target(path: &Path) -> std::io::Result<PathBuf> {
    #[cfg(windows)]
    {
        junction::get_target(path).or_else(|_| std::fs::read_link(path))
    }
    #[cfg(not(windows))]
    {
        std::fs::read_link(path)
    }
}

fn make_link(target: &Path, at: &Path) -> std::io::Result<()> {
    crate::disk::link(target, at)
}

/// Before Unity opens `project`: a plan of this app's that was stopped, settled where that can be told ([`Kept::settle`]). Where it
/// cannot, the next package change says so.
pub(crate) fn settle_stopped(root: &Path, project: &Path) {
    let _ = unfinished(project, &plan_journals(root), true);
}

/// Whether every file of `copy` is in `at` as it is there; what `at` has more is not looked at. A file of the same length and time
/// ([`copy_tree`] keeps it) is the same and not read: a quit waits for this. But a `package.json` is always read: two releases packed with
/// the same fixed times differ in it at least, and one is never taken for the other.
fn same_content(copy: &Path, at: &Path) -> std::io::Result<bool> {
    let kind = |p: &Path| match std::fs::symlink_metadata(p) {
        Ok(m) => Ok(Some((m.is_dir() && !is_link(p), m.is_file(), m.len(), m.modified().ok()))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    };
    let (Some((dir, file, len, time)), Some(now)) = (kind(copy)?, kind(at)?) else { return Ok(false) };
    if dir {
        if !now.0 {
            return Ok(false);
        }
        for entry in std::fs::read_dir(copy)? {
            let name = entry?.file_name();
            if !same_content(&copy.join(&name), &at.join(&name))? {
                return Ok(false);
            }
        }
        return Ok(true);
    }
    Ok(file && now.1 && now.2 == len && (time.is_some() && now.3 == time && copy.file_name().is_none_or(|n| n != "package.json") || std::fs::read(copy)? == std::fs::read(at)?))
}

/// A plan of this app's stopped halfway in `project` (the app closed or crashed during it), as `journals` record one: settled when what
/// is there tells what became of it ([`Kept::settle`]), else never finished here. What the project has now may be newer than what was
/// kept, and nothing tells which is wanted: it is said, with where what was kept is, until that folder is put away. Only a journal written for this very project folder, whose folder of copies is the
/// very one it made, says so; anything else (a plan folder that came with a copied or imported project) is not looked at. `ours`:
/// the journals are in Orbiters' own folder, where one that has nothing left to say goes.
fn unfinished(project: &Path, journals: &Path, ours: bool) -> anyhow::Result<()> {
    // A journal, or their folder, that cannot be read now is not "none" (W1-2): the change it may say stopped halfway is not
    // known, and nothing more is changed until it is.
    let entries = match std::fs::read_dir(journals) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        entries => entries.map_err(|e| crate::installs::unreadable(journals, e))?,
    };
    for e in entries {
        let path = e.map_err(|e| crate::installs::unreadable(journals, e))?.path();
        // (Journals only: a write's own temporary file is not one yet.)
        if path.extension().is_none_or(|x| x != "json") {
            continue;
        }
        let bytes = crate::own::steady(&path).map_err(|e| crate::installs::unreadable(&path, e))?;
        let Some(journal) = bytes.and_then(|b| serde_json::from_slice::<Journal>(&b).ok()) else { continue };
        if crate::discovery::key(&journal.project) != crate::discovery::key(project) {
            continue;
        }
        // The same folder it was written for, and its own folder of copies inside it: by identity, not by name.
        let staging_inside = journal.staging.parent().is_some_and(|p| crate::discovery::key(p) == crate::discovery::key(project))
            && journal.staging.file_name().is_some_and(|n| n.to_string_lossy().starts_with(".orbiters-plan-"));
        if !staging_inside || !crate::owned::try_is_same(project, journal.project_id).map_err(|e| crate::installs::unreadable(project, e))? {
            continue;
        }
        let there = crate::owned::try_is_same(&journal.staging, journal.staging_id).map_err(|e| crate::installs::unreadable(&journal.staging, e))?;
        if journal.state == "committed" {
            // It went through: only its copies are left, this app's own.
            if ours {
                Kept { project: project.to_path_buf(), dir: journal.staging.clone(), journal_path: path.clone(), journal: journal.clone() }.finish_if(there);
            }
        } else if there {
            let kept = Kept { project: project.to_path_buf(), dir: journal.staging.clone(), journal_path: path.clone(), journal: journal.clone() };
            if ours && kept.settle().is_ok_and(|s| s != Settled::Unknown) {
                kept.finish();
                orbiters_core::log_info!("packages: a change that was stopped is settled"); // i18n: not shown (the log)
                continue;
            }
            bail!(
                "{}",
                tr!(
                    "A package change of this project stopped halfway (Orbiters closed during it). What the project had before it is kept in {path}. Orbiters puts nothing back by itself: what is in the project may be newer. Put back what you miss, then move that folder away to change packages here.",
                    path = journal.staging.display()
                )
            );
        } else if ours {
            let _ = crate::disk::remove_file(&path);
        }
    }
    Ok(())
}

/// Whether `path` is a junction or another reparse point (Windows), which `symlink_metadata` does not always call a link.
pub(crate) fn is_link(path: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const REPARSE_POINT: u32 = 0x400;
        std::fs::symlink_metadata(path).is_ok_and(|m| m.file_attributes() & REPARSE_POINT != 0)
    }
    #[cfg(not(windows))]
    {
        std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
    }
}

/// `from` copied to `to` (new) as it is, file times kept; a link inside is refused (it could not be put back as it was).
fn copy_tree(from: &Path, to: &Path, go_on: &dyn Fn() -> anyhow::Result<()>) -> anyhow::Result<()> {
    crate::disk::create_dir(to)?;
    for entry in std::fs::read_dir(from)? {
        go_on()?;
        let entry = entry?;
        let (source, target) = (entry.path(), to.join(entry.file_name()));
        let meta = std::fs::symlink_metadata(&source)?;
        if meta.file_type().is_symlink() || is_link(&source) {
            bail!("{}", tr!("{path} is a link", path = source.display()));
        } else if meta.is_dir() {
            copy_tree(&source, &target, go_on)?;
        } else {
            crate::disk::copy(&source, &target)?;
            if let Ok(modified) = meta.modified() {
                let _ = crate::disk::open(std::fs::File::options().write(true), &target).and_then(|f| f.set_modified(modified));
            }
        }
    }
    Ok(())
}
/// Installs the latest releases of `names` from the Orbiters repository, adding it (or turning it back on) first.
pub async fn install_orbiters(root: &Path, path: &Path, names: &[&str]) -> anyhow::Result<()> {
    // Before the repository is added or turned on for it.
    may_change(path)?;
    add_repo(root, ORBITERS_REPOSITORY, BTreeMap::new()).await?;
    // Ensure an existing disabled Orbiters repo is enabled before resolving its packages.
    let (_, settings) = environment(root).await?;
    if let Some(id) = settings.get_user_repos().iter().find(|r| r.url().is_some_and(|u| u.as_str() == ORBITERS_REPOSITORY)).and_then(|r| r.id()) {
        set_enabled(root, id, true).await?;
    }
    change(root, path, Change::Install { names: names.iter().map(|n| (n.to_string(), None)).collect(), prerelease: false }).await
}
pub async fn install_my_avatar(root: &Path, path: &Path) -> anyhow::Result<()> {
    install_orbiters(root, path, &["orbiters.toolkit", "orbiters.myavatar"]).await
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A project locking `com.a` 1.0.0 (and `more`), its folder there.
    fn locked_project(p: &Path, more: &[&str]) {
        std::fs::create_dir_all(p.join("ProjectSettings")).unwrap();
        std::fs::write(p.join("ProjectSettings/ProjectVersion.txt"), "m_EditorVersion: 2022.3.22f1\n").unwrap();
        let mut deps = serde_json::Map::new();
        let mut locked = serde_json::Map::new();
        for name in std::iter::once("com.a").chain(more.iter().copied()) {
            std::fs::create_dir_all(p.join("Packages").join(name)).unwrap();
            std::fs::write(p.join("Packages").join(name).join("package.json"), serde_json::json!({"name": name, "version": "1.0.0"}).to_string()).unwrap();
            deps.insert(name.into(), serde_json::json!({"version": "1.0.0"}));
            locked.insert(name.into(), serde_json::json!({"version": "1.0.0", "dependencies": {}}));
        }
        std::fs::write(p.join("Packages/vpm-manifest.json"), serde_json::json!({"dependencies": deps, "locked": locked}).to_string()).unwrap();
        std::fs::write(p.join("Packages/manifest.json"), r#"{"dependencies":{}}"#).unwrap();
    }

    /// REVIEW-2 F02: a Remove waits while Unity opens the project; meanwhile the project is replaced at its path (a restore, a copy)
    /// or its package list changes. After the wait it changes nothing, and says why. With nothing changed meanwhile the same
    /// Remove goes through, so the refusal is the check's.
    #[test]
    fn a_change_that_waited_never_runs_on_a_project_that_changed_meanwhile() {
        use crate::starting::{fake::Fake, Face, Openings, Request, Waiting};
        use std::sync::Arc;
        for meanwhile in ["replaced", "list changed", "nothing"] {
            let temp = tempfile::tempdir().unwrap();
            let (root, p) = (temp.path().join("vcc"), temp.path().join("Project"));
            crate::write_json(&root.join("vrc-get/settings.json"), &serde_json::json!({"ignoreOfficialRepository": true, "ignoreCuratedRepository": true})).unwrap();
            locked_project(&p, &[]);
            let (fake, openings) = (Arc::new(Fake::with(10, &p, Face::Splash)), Arc::new(Openings::default()));
            let change = {
                let (root, p, fake, openings) = (root.clone(), p.clone(), fake.clone(), openings.clone());
                std::thread::spawn(move || {
                    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(change_with(&root, &p, Change::Remove("com.a".into()), &Request::new(), &*fake, &openings))
                })
            };
            let began = std::time::Instant::now();
            while openings.waiting(&p) != Some(Waiting::ForUnity) {
                assert!(began.elapsed() < std::time::Duration::from_secs(10), "{meanwhile}: it waits");
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            match meanwhile {
                "replaced" => {
                    std::fs::rename(&p, temp.path().join("Before")).unwrap();
                    locked_project(&p, &[]);
                }
                "list changed" => locked_project(&p, &["com.b"]),
                _ => {}
            }
            fake.set(10, |l| l.face = Some(Face::Open));
            let done = change.join().unwrap();
            if meanwhile == "nothing" {
                done.unwrap_or_else(|e| panic!("{e:#}"));
                assert!(!p.join("Packages/com.a").exists(), "the same Remove goes through when nothing changed");
            } else {
                let said = format!("{:#}", done.unwrap_err());
                assert!(said.contains("changed while this package change waited"), "{meanwhile}: {said}");
                assert!(p.join("Packages/com.a/package.json").is_file(), "{meanwhile}: nothing removed");
            }
        }
    }

    fn plan_project(p: &Path) {
        std::fs::create_dir_all(p.join("Packages/com.a")).unwrap();
        std::fs::write(p.join("Packages/com.a/Mine.cs"), "mine").unwrap();
        std::fs::write(p.join("Packages/vpm-manifest.json"), r#"{"locked":{"com.a":{}}}"#).unwrap();
    }

    /// A plan stopped halfway (the app closed after a removal and an install) is said, with where what it kept is, and nothing of the
    /// project changes; one whose journal says it went through is only tidied away.
    #[test]
    fn a_plan_stopped_halfway_is_said_and_left_alone() {
        let temp = tempfile::tempdir().unwrap();
        let (p, journals) = (temp.path().join("Project"), temp.path().join("journals"));
        plan_project(&p);
        let mut kept = Kept::begin(&p, &journals).unwrap();
        kept.take(&[(PathBuf::from("Packages/com.a"), None), (PathBuf::from("Packages/com.new"), None)], &|| Ok(())).unwrap();
        // The removal happened, a new package came, the app stopped, and the owner worked on.
        std::fs::remove_dir_all(p.join("Packages/com.a")).unwrap();
        std::fs::create_dir_all(p.join("Packages/com.new")).unwrap();
        std::fs::write(p.join("Packages/com.new/Work.cs"), "newer").unwrap();
        std::fs::write(p.join("Packages/vpm-manifest.json"), "{}").unwrap();
        for ours in [true, false] {
            let said = unfinished(&p, &journals, ours).unwrap_err().to_string();
            assert!(said.contains(&kept.dir.display().to_string()), "{said}");
            assert!(!p.join("Packages/com.a").exists() && p.join("Packages/com.new/Work.cs").is_file());
            assert_eq!(std::fs::read_to_string(p.join("Packages/vpm-manifest.json")).unwrap(), "{}");
            assert!(kept.dir.join("entries/Packages/com.a/Mine.cs").is_file() && kept.journal_path.is_file());
        }
        // Put away by the owner: nothing left to say.
        std::fs::rename(&kept.dir, temp.path().join("put away")).unwrap();
        unfinished(&p, &journals, false).unwrap();
        assert!(kept.journal_path.is_file(), "not in Orbiters' folder: only read");
        unfinished(&p, &journals, true).unwrap();
        assert!(std::fs::read_dir(&journals).unwrap().next().is_none());
        // A plan that went through, its copies left by a failed tidy-up.
        for ours in [false, true] {
            let kept = Kept::begin(&p, &journals).unwrap();
            let mut done = kept.journal.clone();
            done.state = "committed".into();
            replace_bytes(&kept.journal_path, &serde_json::to_vec(&done).unwrap()).unwrap();
            std::fs::write(p.join("Packages/vpm-manifest.json"), r#"{"new":1}"#).unwrap();
            unfinished(&p, &journals, ours).unwrap();
            assert_eq!(std::fs::read_to_string(p.join("Packages/vpm-manifest.json")).unwrap(), r#"{"new":1}"#);
            assert_eq!((kept.dir.exists(), kept.journal_path.exists()), (!ours, !ours));
        }
    }

    /// 59693: the process that updates kept projects was ended at a quit. Wherever that came between two writes of a plan, the project
    /// has all its packages again before Unity opens it, local edits included, and its next change is not refused.
    #[test]
    fn a_plan_ended_between_two_writes_leaves_a_whole_project() {
        const NEW: &str = r#"{"dependencies":{},"locked":{"com.a":{"version":"1.1.0","dependencies":{}},"com.new":{"version":"2.0.0","dependencies":{}}}}"#;
        let package = |at: &Path, version: &str| {
            std::fs::create_dir_all(at).unwrap();
            std::fs::write(at.join("package.json"), serde_json::json!({ "version": version }).to_string()).unwrap();
        };
        // As the library goes: each old folder out, each new one in, the list, the old assets, then this app's journal.
        for ended_after in 0..=6 {
            let temp = tempfile::tempdir().unwrap();
            let (root, p) = (temp.path().join("vcc"), temp.path().join("Project"));
            locked_project(&p, &[]);
            std::fs::write(p.join("Packages/com.a/Mine.cs"), "mine").unwrap();
            std::fs::create_dir_all(p.join("Assets/Old")).unwrap();
            std::fs::write(p.join("Assets/Old/a.txt"), "old").unwrap();
            let list = std::fs::read_to_string(p.join("Packages/vpm-manifest.json")).unwrap();
            let mut kept = Kept::begin(&p, &plan_journals(&root)).unwrap();
            let items = [("Packages/com.a", Some("1.1.0")), ("Packages/com.new", Some("2.0.0")), ("Assets/Old", None)];
            kept.take(&items.map(|(at, to)| (PathBuf::from(at), to.map(String::from))), &|| Ok(())).unwrap();
            kept.journal.last = true;
            kept.write().unwrap();
            let steps: [&dyn Fn(); 6] = [
                &|| std::fs::rename(p.join("Packages/com.a"), temp.path().join("out")).unwrap(),
                &|| package(&p.join("Packages/com.a"), "1.1.0"),
                &|| package(&p.join("Packages/com.new"), "2.0.0"),
                &|| std::fs::write(p.join("Packages/vpm-manifest.json"), NEW).unwrap(),
                &|| std::fs::remove_dir_all(p.join("Assets/Old")).unwrap(),
                &|| kept.closed().unwrap(),
            ];
            steps[..ended_after].iter().for_each(|step| step());
            settle_stopped(&root, &p);
            let (a, new) = (crate::installs::version_in(&p.join("Packages/com.a")), crate::installs::version_in(&p.join("Packages/com.new")));
            let now = std::fs::read_to_string(p.join("Packages/vpm-manifest.json")).unwrap();
            if ended_after < 4 {
                assert_eq!((a.as_deref(), new, now), (Some("1.0.0"), None, list), "ended after {ended_after}");
                assert_eq!(std::fs::read_to_string(p.join("Packages/com.a/Mine.cs")).unwrap(), "mine", "ended after {ended_after}");
                assert!(p.join("Assets/Old/a.txt").is_file(), "ended after {ended_after}");
            } else {
                assert_eq!((a.as_deref(), new.as_deref(), now.as_str()), (Some("1.1.0"), Some("2.0.0"), NEW), "ended after {ended_after}");
                assert!(!p.join("Assets/Old").exists(), "ended after {ended_after}");
            }
            unfinished(&p, &plan_journals(&root), true).unwrap_or_else(|e| panic!("ended after {ended_after}: {e:#}"));
            assert!(!kept.dir.exists() && !kept.journal_path.exists(), "ended after {ended_after}");
        }
    }

    /// The computer went off after a quit's round had closed its journal and before its copies were gone: the next round removes them,
    /// with no change to make.
    #[test]
    fn a_round_removes_the_copies_an_ended_one_left() {
        let temp = tempfile::tempdir().unwrap();
        let (root, p) = (temp.path().join("vcc"), temp.path().join("Project"));
        locked_project(&p, &[]);
        let mut kept = Kept::begin(&p, &plan_journals(&root)).unwrap();
        kept.take(&[(PathBuf::from("Packages/com.a"), None)], &|| Ok(())).unwrap();
        kept.closed().unwrap();
        assert!(kept.dir.exists());
        let projects = [(p.clone(), "Project".to_string())];
        crate::runtime().unwrap().block_on(crate::keep::round(&root, &projects, &temp.path().join("done.json"), &|_: &Path| false, &Default::default()));
        assert!(!kept.dir.exists() && !kept.journal_path.exists());
        assert!(p.join("Packages/com.a/package.json").is_file());
    }

    /// 60691: what was kept is told apart by length and time, and read where the time differs: an edit of the same length is seen.
    #[test]
    fn an_edit_of_the_same_length_is_no_longer_the_kept_copy() {
        let temp = tempfile::tempdir().unwrap();
        let (p, copy) = (temp.path().join("com.a"), temp.path().join("copy"));
        let write = |text: &str, secs: u64| {
            std::fs::write(p.join("Mine.cs"), text).unwrap();
            let file = std::fs::File::options().write(true).open(p.join("Mine.cs")).unwrap();
            file.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs)).unwrap();
        };
        std::fs::create_dir_all(&p).unwrap();
        write("mine", 1_000_000_000);
        copy_tree(&p, &copy, &|| Ok(())).unwrap();
        assert!(same_content(&copy, &p).unwrap());
        write("mine", 1_000_000_100);
        assert!(same_content(&copy, &p).unwrap(), "touched, not changed");
        write("MINE", 1_000_000_100);
        assert!(!same_content(&copy, &p).unwrap());
        // Another release, packed with the same fixed times.
        let (old, new) = (temp.path().join("old"), temp.path().join("new"));
        for (at, version) in [(&old, "1.0.0"), (&new, "1.0.1")] {
            std::fs::create_dir_all(at).unwrap();
            std::fs::write(at.join("package.json"), version).unwrap();
            std::fs::File::options().write(true).open(at.join("package.json")).unwrap().set_modified(std::time::UNIX_EPOCH).unwrap();
        }
        assert!(!same_content(&old, &new).unwrap());
    }

    /// Verifier round 2: a plan folder that came with a copied or imported project (its old in-project journal, or a journal of this
    /// app's naming the same place but written for another folder) is not looked at.
    #[test]
    fn a_journal_not_written_for_this_very_folder_says_nothing() {
        let temp = tempfile::tempdir().unwrap();
        let (p, journals) = (temp.path().join("Project"), temp.path().join("journals"));
        plan_project(&p);
        // An older version's journal inside the project, with a destructive item.
        let foreign = p.join(".orbiters-plan-0000");
        std::fs::create_dir_all(foreign.join("entries/Assets")).unwrap();
        std::fs::write(foreign.join("plan.json"), r#"{"state":"pending","items":["Assets"]}"#).unwrap();
        std::fs::write(foreign.join("vpm-manifest.json"), "{}").unwrap();
        std::fs::create_dir_all(p.join("Assets")).unwrap();
        std::fs::write(p.join("Assets/work.txt"), "work").unwrap();
        unfinished(&p, &journals, true).unwrap();
        assert!(p.join("Assets/work.txt").is_file());
        // A journal of ours for a project that was at this place before, its folder since replaced by a copy.
        let mut kept = Kept::begin(&p, &journals).unwrap();
        kept.take(&[(PathBuf::from("Packages/com.a"), None)], &|| Ok(())).unwrap();
        let journal = kept.journal_path.clone();
        let moved = temp.path().join("Original");
        std::fs::rename(&p, &moved).unwrap();
        plan_project(&p);
        std::fs::write(p.join("Packages/com.a/Mine.cs"), "newer work").unwrap();
        unfinished(&p, &journals, true).unwrap();
        assert_eq!(std::fs::read_to_string(p.join("Packages/com.a/Mine.cs")).unwrap(), "newer work");
        assert!(journal.is_file(), "left for its own folder");
        // Its own folder again.
        std::fs::remove_dir_all(&p).unwrap();
        std::fs::rename(&moved, &p).unwrap();
        // (Nothing was moved yet: it is as it was, and nothing is left to say.)
        unfinished(&p, &journals, true).unwrap();
        assert_eq!(std::fs::read_to_string(p.join("Packages/com.a/Mine.cs")).unwrap(), "mine");
        assert!(!journal.exists() && !kept.dir.exists());
    }

    /// W1-2's sibling: a plan's journal held a moment by another program is not "no journal": nothing more is changed until it
    /// can be read; a write's temporary file is no journal.
    #[cfg(windows)]
    #[test]
    fn a_plan_journal_that_cannot_be_read_now_stops_the_change() {
        use std::os::windows::fs::OpenOptionsExt;
        let temp = tempfile::tempdir().unwrap();
        let (p, journals) = (temp.path().join("Project"), temp.path().join("plans"));
        std::fs::create_dir_all(&p).unwrap();
        std::fs::create_dir_all(&journals).unwrap();
        std::fs::write(journals.join("j.json"), b"{}").unwrap();
        std::fs::write(journals.join("j.json.1-0.tmp"), b"{").unwrap();
        let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(journals.join("j.json")).unwrap();
        let said = unfinished(&p, &journals, true).unwrap_err().to_string();
        drop(held);
        assert!(said.contains("j.json"), "{said}");
        unfinished(&p, &journals, true).unwrap();
    }

    /// A VCC folder with VRChat's caches and one remote repository of the person's, its cache holding `cache`.
    fn environment(cache: &[u8]) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("Repos")).unwrap();
        let listing = br#"{"name":"VRChat","url":"https://example.invalid/vrc.json","packages":{}}"#;
        std::fs::write(root.join("Repos/vrc-official.json"), listing).unwrap();
        std::fs::write(root.join("Repos/vrc-curated.json"), listing).unwrap();
        let mine = root.join("Repos/cc.orbiters.vpm-11a3a2f7.json");
        std::fs::write(&mine, cache).unwrap();
        let settings = serde_json::json!({ "userRepos": [{ "localPath": mine, "name": "Orbiters", "url": ORBITERS_REPOSITORY, "id": "cc.orbiters.vpm" }] });
        std::fs::write(root.join("settings.json"), serde_json::to_vec(&settings).unwrap()).unwrap();
        (dir, mine)
    }

    fn settings(root: &Path) -> Settings {
        runtime_for_tests().block_on(Settings::load(&DefaultEnvironmentIo::new(root.into()))).unwrap()
    }

    fn runtime_for_tests() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
    }

    /// 2026-11-09: the Orbiters repository's cache was a 0-byte file (written while C: was full), and orbiters.mcb showed
    /// no versions and no update. An empty, cut or foreign cache counts as missing, and is downloaded again.
    #[test]
    fn a_broken_cache_of_a_persons_repository_is_downloaded_again() {
        for broken in [&b""[..], b"  \r\n", b"{\"name\":\"Orbit", b"[]", b"\xEF\xBB\xBF"] {
            let (dir, mine) = environment(broken);
            let settings = settings(dir.path());
            assert_eq!(broken_caches(dir.path(), &settings), vec![mine.clone()], "{broken:?}");
            assert!(predefined_caches(dir.path(), &settings).iter().all(|p| p.is_file()));
        }
        let (dir, _) = environment(br#"{"name":"Orbiters","packages":{}}"#);
        assert!(broken_caches(dir.path(), &settings(dir.path())).is_empty(), "a good cache is left alone");
        // A local repository's file is the repository itself: nothing to download.
        let (dir, mine) = environment(b"");
        let local = serde_json::json!({ "userRepos": [{ "localPath": mine, "name": "Mine" }] });
        std::fs::write(dir.path().join("settings.json"), serde_json::to_vec(&local).unwrap()).unwrap();
        assert!(broken_caches(dir.path(), &settings(dir.path())).is_empty());
    }

    /// Asking again for the same broken cache waits a few minutes: a server that is down must not hold every look.
    #[test]
    fn a_broken_cache_is_tried_again_only_now_and_then() {
        let path = PathBuf::from(format!("Z:/no/such/{}.json", uuid::Uuid::new_v4()));
        assert!(retry_broken(std::slice::from_ref(&path)));
        assert!(!retry_broken(std::slice::from_ref(&path)));
        assert!(!retry_broken(&[]));
    }

    /// A download that leaves a cache empty (a full disk) never replaces a good one: the good one is put back.
    #[test]
    fn a_failed_write_never_replaces_a_good_cache() {
        let good = br#"{"name":"Orbiters","url":"https://orbiters.cc/vpm/orbiters/index.json","packages":{"orbiters.mcb":{"versions":{}}}}"#;
        let (dir, mine) = environment(good);
        let settings = settings(dir.path());
        let before = usable_caches(dir.path(), &settings);
        assert_eq!(before.len(), 3, "VRChat's two and the person's");
        std::fs::write(&mine, b"").unwrap();
        assert_eq!(restore_usable(&before), vec![mine.clone()]);
        assert_eq!(std::fs::read(&mine).unwrap(), good);
        assert!(!mine.with_extension("json.restore").exists());
        // A download that wrote a new good cache keeps it.
        let newer = br#"{"name":"Orbiters","packages":{}}"#;
        std::fs::write(&mine, newer).unwrap();
        assert!(restore_usable(&before).is_empty());
        assert_eq!(std::fs::read(&mine).unwrap(), newer);
    }
}
