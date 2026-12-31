//! Gallery assets on a project's avatars, and the newer releases My Avatar's asset gallery has of them (batch 1201 F: "when an
//! asset installed from the My Avatar asset gallery has a new available update, show it directly from the Unity Projects tab with
//! the changelog and a button Update & upload").
//!
//! What an avatar carries is read from the project ledger and the avatar manifest Orbiters Toolkit writes at each build (contracts' Docs/avatar-manifest.md):
//! `gallery` (from Toolkit 0.5.8: each asset and its version) and `n4n0.version` (N4N0's, from earlier Toolkits). It is what the
//! avatar was last built with, so what was uploaded. What the gallery offers now is asked of Orbiters, as My Avatar asks it
//! (`GET /avatar-assets/<id>?platform=pc`, without an account: a paid asset's releases need its buyer's sign-in, not sent here).
//! The update itself is My Avatar's own (a setup request, [`crate::setup`]), which replaces the asset on the avatar in place.
use std::collections::HashMap;
use std::path::Path;

/// A gallery asset an uploaded avatar of the project carries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Carried {
    pub avatar_id: String,
    pub avatar_name: String,
    /// The scene (path from the project) the avatar was built from.
    pub scene: String,
    pub asset_id: u64,
    pub name: String,
    pub version: String,
}

/// A published release of an asset.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Release {
    pub version: String,
    pub title: String,
    pub changelog: String,
}

/// What the gallery offers of an asset for a PC avatar: its newest release that fits, and every published release, newest first.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Offer {
    pub asset_id: u64,
    pub name: String,
    pub latest: String,
    pub releases: Vec<Release>,
    pub dependencies: Vec<(String, String)>,
}

/// An asset of an avatar with a newer release: the releases since the one it carries, newest first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Update {
    pub carried: Carried,
    pub latest: String,
    pub notes: Vec<Release>,
}

fn text(v: &serde_json::Value) -> Option<String> {
    v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned)
}

/// A build of a shared blueprint can replace its manifest. Only the matching project's
/// build and ledger can tell us what this project still has installed.
pub fn carried(dir: &Path, project: &Path, avatars: &[crate::avatars::Avatar], n4n0: Option<u64>) -> Vec<Carried> {
    let ledger = read_ledger(project);
    let theirs = Theirs::new(project, avatars);
    let mut out: Vec<Carried> = vec![];
    for avatar in avatars.iter().filter(|a| a.id.starts_with("avtr_")) {
        let avatar_id = avatar.id.clone();
        let manifest = read_manifest(dir, &avatar_id)
            .filter(|m| text(&m["project"]).is_some_and(|p| crate::discovery::same(Path::new(&p), project)))
            .unwrap_or_default();
        let written = manifest["written_utc"].as_str().and_then(net_ticks).unwrap_or_default();
        let avatar_name = text(&manifest["name"]).unwrap_or_else(|| avatar_id.clone());
        let scene = text(&manifest["scene"]).unwrap_or_default();
        let mut add = |asset_id: u64, name: String, version: String| {
            if asset_id > 0 && !out.iter().any(|c| c.avatar_id == avatar_id && c.asset_id == asset_id) {
                out.push(Carried { avatar_id: avatar_id.clone(), avatar_name: avatar_name.clone(), scene: scene.clone(), asset_id, name, version });
            }
        };
        for item in manifest["gallery"].as_array().into_iter().flatten() {
            if let (Some(id), Some(version)) = (item["asset_id"].as_u64(), text(&item["version"])) {
                add(id, text(&item["name"]).unwrap_or_else(|| format!("#{id}")), version);
            }
        }
        // `orb` is how Toolkits before 0.4.11 wrote it.
        let prop = if manifest["n4n0"].is_object() { &manifest["n4n0"] } else { &manifest["orb"] };
        if let (Some(id), Some(version)) = (n4n0, text(&prop["version"])) {
            add(id, "N4N0".into(), version);
        }
        let Some(id) = n4n0 else { continue };
        // An upload that stands in the project twice is insufficient to target a setup request from the ledger.
        if avatars.iter().filter(|a| a.id == avatar.id).count() != 1 {
            continue;
        }
        let Some((when, status)) = from_ledger(ledger.as_ref(), &theirs, avatar, &[id]) else { continue };
        if when == 0 || when < written {
            continue;
        }
        out.retain(|c| c.avatar_id != avatar_id || c.asset_id != id);
        if let N4n0On::Yes { version: Some(version) } = status {
            out.push(Carried { avatar_id, avatar_name: avatar.name.clone(), scene: avatar.scene.clone(), asset_id: id, name: "N4N0".into(), version });
        }
    }
    out.sort_by_key(|c| (c.avatar_name.to_lowercase(), c.name.to_lowercase()));
    out
}

/// Reads the gallery's answer for an asset (`GET /avatar-assets/<id>?platform=pc`): none when no release fits a PC avatar.
pub fn parse_offer(asset_id: u64, answer: &serde_json::Value) -> Option<Offer> {
    let fit = &answer["fit"];
    if fit["state"] != "compatible" {
        return None;
    }
    let latest = text(&fit["release"]["version"])?;
    let releases = answer["releases"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| r["status"].as_str().is_none_or(|s| s == "published"))
        .filter_map(|r| Some(Release { version: text(&r["version"])?, title: text(&r["title"]).unwrap_or_default(), changelog: text(&r["changelog"]).unwrap_or_default() }))
        .collect();
    let dependencies = fit["variants"].as_array().and_then(|v| v.first()).and_then(|v| v["dependencies"].as_array())
        .into_iter().flatten().filter(|d| d["optional"] != true)
        .map(|d| Some((text(&d["id"])?, text(&d["range"])?))).collect::<Option<Vec<_>>>()?;
    Some(Offer { asset_id, name: text(&answer["name"]).unwrap_or_default(), latest, releases, dependencies })
}

/// What the gallery of the server at `api` (its API's address) offers of `asset_id` now.
pub fn offer(api: &str, asset_id: u64) -> anyhow::Result<Option<Offer>> {
    let api = orbiters_core::account::Api::at(api);
    let answer: serde_json::Value = orbiters_core::account::Api::json(api.agent().get(api.url(&format!("avatar-assets/{asset_id}?platform=pc"))).call()?)?;
    Ok(parse_offer(asset_id, &answer))
}

/// Whether version `a` comes after `b` (as VPM orders them; a pre-release before its release). Unreadable ones are never newer.
pub fn newer(a: &str, b: &str) -> bool {
    use vrc_get_vpm::version::Version;
    match (a.trim().parse::<Version>(), b.trim().parse::<Version>()) {
        (Ok(a), Ok(b)) => a > b,
        _ => false,
    }
}

/// The assets of `carried` the gallery has a newer release of, with the notes of every release since.
pub fn updates(carried: &[Carried], offers: &HashMap<u64, Offer>) -> Vec<Update> {
    carried
        .iter()
        .filter_map(|c| {
            let offer = offers.get(&c.asset_id)?;
            newer(&offer.latest, &c.version).then(|| Update {
                carried: c.clone(),
                latest: offer.latest.clone(),
                notes: offer.releases.iter().filter(|r| newer(&r.version, &c.version) && !newer(&r.version, &offer.latest)).cloned().collect(),
            })
        })
        .collect()
}

/// The My Avatar from which a setup request for an asset the avatar carries updates it in place (earlier ones install a second copy).
pub const MY_AVATAR_UPDATES_IN_PLACE: &str = "0.10.2";

/// Whether the project's My Avatar (its `Packages/vpm-manifest.json`) updates an asset in place.
pub fn my_avatar_updates_in_place(project: &Path) -> bool {
    let Ok(bytes) = std::fs::read(project.join("Packages/vpm-manifest.json")) else { return false };
    let manifest: serde_json::Value = serde_json::from_slice(&bytes).unwrap_or_default();
    manifest["locked"]["orbiters.myavatar"]["version"].as_str().is_some_and(|v| !newer(MY_AVATAR_UPDATES_IN_PLACE, v))
}

/// Whether an avatar of a project carries N4N0, from the freshest record there is (batch 1203: every avatar was offered Add N4N0,
/// one that had it included).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum N4n0On {
    /// It has N4N0; its version when a record says it.
    Yes { version: Option<String> },
    /// The freshest record says it has none (My Avatar's ledger with it removed or never there, or a build without it).
    No,
    /// Nothing says: neither My Avatar's ledger nor an avatar manifest of it (the project not opened with them, or never built).
    Unknown,
}

/// .NET ticks (100 ns since 0001-01-01, UTC) of an RFC 3339 time.
fn net_ticks(utc: &str) -> Option<i64> {
    let t = time::OffsetDateTime::parse(utc, &time::format_description::well_known::Rfc3339).ok()?;
    Some((t.unix_timestamp_nanos() / 100) as i64 + 621_355_968_000_000_000)
}

/// One entry of My Avatar's ledger (`Library/OrbitersMyAvatar/gallery-ledger.json`): an installation and, once taken off, when.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct LedgerEntry {
    install_id: String,
    avatar: String,
    /// The gallery's server (My Avatar 0.11.22 and later).
    server: Option<String>,
    avatar_name: String,
    asset_name: String,
    asset_id: u64,
    version: String,
    installed_at: i64,
    removed_at: i64,
}

#[derive(Debug, Default, serde::Deserialize)]
#[serde(default)]
struct Ledger {
    entries: Vec<LedgerEntry>,
}

/// Whose the ledger's entries are, among a project's avatars: told by the id Unity gave the avatar, never by its name where that id says.
struct Theirs<'a> {
    project: &'a Path,
    avatars: &'a [crate::avatars::Avatar],
    /// Each one's scene, by the id Unity has for it.
    scenes: Vec<Option<String>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Whose {
    This,
    Another,
    /// The id does not say: a scene that was never saved or cannot be read, one that is no more, a copy of one.
    Unsaid,
}

impl<'a> Theirs<'a> {
    fn new(project: &'a Path, avatars: &'a [crate::avatars::Avatar]) -> Self {
        // (An avatar that is a prefab's alone stands in no scene.)
        let scene = |a: &crate::avatars::Avatar| Some(&a.scene).filter(|s| s.ends_with(".unity")).and_then(|s| crate::avatars::scene_guid(project, s));
        Self { project, avatars, scenes: avatars.iter().map(scene).collect() }
    }

    fn whose(&self, entry: &str, avatar: &crate::avatars::Avatar) -> Whose {
        let at = self.avatars.iter().position(|a| a.id == avatar.id && a.scene == avatar.scene);
        let Some(here) = at.and_then(|k| self.scenes[k].as_deref()) else { return Whose::Unsaid };
        let Some(there) = entry.split('-').nth(2).filter(|g| g.bytes().any(|b| b != b'0')) else { return Whose::Unsaid };
        // Whether it is the very object the avatar's scene has the upload on; none: the scene does not say.
        let same = crate::avatars::Holders::of(&self.project.join(&avatar.scene)).and_then(|h| h.upload(&avatar.id).map(|upload| h.global(entry) == Some(upload)));
        match same {
            Some(true) if there == here => Whose::This,
            // (A scene saved under another name, or its copy, has the same ids in it: which of the two the ledger's is on, or both, it cannot say.)
            Some(true) => Whose::Unsaid,
            Some(false) => Whose::Another,
            None if there != here && self.scenes.iter().any(|s| s.as_deref() == Some(there)) => Whose::Another,
            None => Whose::Unsaid,
        }
    }
}

/// What My Avatar's ledger says of N4N0 on `avatar`, and when it last changed (ticks); `Some((0, No))` when the ledger is there and never had
/// it on that avatar; none when there is no ledger, or it has one of the avatar's name and not whose.
fn from_ledger(ledger: Option<&Ledger>, theirs: &Theirs, avatar: &crate::avatars::Avatar, ids: &[u64]) -> Option<(i64, N4n0On)> {
    let ledger = ledger?;
    let alone = theirs.avatars.iter().all(|a| a.name != avatar.name || a.id == avatar.id);
    let (mut entries, mut unsaid) = (Vec::<&LedgerEntry>::new(), false);
    for e in ledger.entries.iter().filter(|e| ids.contains(&e.asset_id) && e.asset_name.eq_ignore_ascii_case("N4N0")) {
        match theirs.whose(&e.avatar, avatar) {
            Whose::This => entries.push(e),
            Whose::Unsaid if e.avatar_name == avatar.name && alone => entries.push(e),
            Whose::Unsaid if e.avatar_name == avatar.name => unsaid = true,
            Whose::Unsaid | Whose::Another => {}
        }
    }
    if entries.is_empty() && unsaid {
        return None;
    }
    let when = entries.iter().map(|e| e.installed_at.max(e.removed_at)).max().unwrap_or(0);
    let on = entries.iter().filter(|e| e.removed_at == 0).max_by_key(|e| e.installed_at);
    Some((when, on.map_or(N4n0On::No, |e| N4n0On::Yes { version: Some(e.version.clone()).filter(|v| !v.is_empty()) })))
}

/// What the avatar manifest of `id` (written by Orbiters Toolkit at each build) says, and when it was written; none without one.
fn read_manifest(dir: &Path, id: &str) -> Option<serde_json::Value> {
    let bytes = std::fs::read(dir.join(format!("{}.json", crate::avatars::filename(id)))).ok()?;
    let manifest: serde_json::Value = serde_json::from_slice(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes)).ok()?;
    (manifest["format"] == "orbiters.avatar" && manifest["avatar_id"] == id).then_some(manifest)
}

fn from_manifest(dir: &Path, project: &Path, id: &str, ids: &[u64]) -> Option<(i64, N4n0On)> {
    let manifest = read_manifest(dir, id)?;
    if text(&manifest["project"]).is_some_and(|p| !crate::discovery::same(Path::new(&p), project)) {
        return None;
    }
    let when = manifest["written_utc"].as_str().and_then(net_ticks).unwrap_or(0);
    let listed = manifest["gallery"].as_array().into_iter().flatten().find(|i| i["asset_id"].as_u64().is_some_and(|a| ids.contains(&a)));
    let prop = if manifest["n4n0"].is_object() { &manifest["n4n0"] } else { &manifest["orb"] };
    let on = if prop.is_object() || listed.is_some() {
        N4n0On::Yes { version: text(&prop["version"]).or_else(|| listed.and_then(|i| text(&i["version"]))) }
    } else {
        N4n0On::No
    };
    Some((when, on))
}

fn read_ledger(project: &Path) -> Option<Ledger> {
    std::fs::read(project.join("Library/OrbitersMyAvatar/gallery-ledger.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&b)).ok())
}

/// An installation My Avatar's ledger has.
pub(crate) struct Installed {
    pub id: String,
    /// The avatar's `GlobalObjectId` in Unity.
    pub avatar: String,
    pub version: String,
    /// On its avatar, not taken off again.
    pub on: bool,
}

/// The installations of `item` from the gallery at `server` since `since` (ticks), from My Avatar's ledger. Up to 0.11.21 it does not
/// say the server: the item's name tells it from another server's under the same number.
pub(crate) fn installed_since(project: &Path, item: &crate::setup::Item, server: &str, since: i64) -> Vec<Installed> {
    let entries = read_ledger(project).map(|l| l.entries).unwrap_or_default();
    let its = |e: &LedgerEntry| match e.server.as_deref().filter(|s| !s.is_empty()) {
        Some(s) => crate::setup::same_server(s, server),
        None => e.asset_name.eq_ignore_ascii_case(&item.name),
    };
    let found = entries.into_iter().filter(|e| e.asset_id == item.asset_id && e.installed_at >= since && its(e));
    found.map(|e| Installed { id: e.install_id, avatar: e.avatar, version: e.version, on: e.removed_at == 0 }).collect()
}

/// The version of `item` the avatar `id` in `scene` was built with since `since` (ticks), from its manifest in `dir`.
pub(crate) fn built_since(dir: &Path, project: &Path, id: &str, scene: &str, item: &crate::setup::Item, since: i64) -> Option<String> {
    let manifest = read_manifest(dir, id).filter(|m| text(&m["project"]).is_some_and(|p| crate::discovery::same(Path::new(&p), project)))?;
    text(&manifest["scene"]).filter(|s| s == scene)?;
    manifest["written_utc"].as_str().and_then(net_ticks).filter(|when| *when >= since)?;
    let listed = manifest["gallery"].as_array().into_iter().flatten().find(|i| i["asset_id"].as_u64() == Some(item.asset_id) && text(&i["name"]).is_some_and(|n| n.eq_ignore_ascii_case(&item.name)));
    // (N4N0 put on without the gallery is in no list of it.)
    listed.and_then(|i| text(&i["version"])).or_else(|| text(&manifest["n4n0"]["version"]).filter(|_| item.name == "N4N0"))
}

/// Whether each of `avatars` of the project at `project` carries N4N0 (`ids`: N4N0's gallery asset ids, both servers'),
/// from the freshest of My Avatar's ledger in the project and the avatar's manifest in `dir`. Unknown when neither says.
pub fn n4n0_on(dir: &Path, project: &Path, avatars: &[crate::avatars::Avatar], ids: &[u64]) -> HashMap<String, N4n0On> {
    let ledger = read_ledger(project);
    let theirs = Theirs::new(project, avatars);
    let mut out = HashMap::new();
    for avatar in avatars {
        let said = [from_ledger(ledger.as_ref(), &theirs, avatar, ids), from_manifest(dir, project, &avatar.id, ids)];
        // The newer record wins; at the same time (or both undated), the one that saw N4N0.
        let best = said.into_iter().flatten().max_by_key(|(when, on)| (*when, matches!(on, N4n0On::Yes { .. })));
        let on = best.map_or(N4n0On::Unknown, |(_, on)| on);
        // (An upload that stands in two scenes is one avatar here: it has it where either does.)
        if !matches!(out.get(&avatar.id), Some(N4n0On::Yes { .. })) {
            out.insert(avatar.id.clone(), on);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn put(dir: &Path, file: &str, value: serde_json::Value) {
        std::fs::write(dir.join(file), serde_json::to_vec(&value).unwrap()).unwrap();
    }

    /// The manifests of a project's avatars name what they carry: the gallery list (newer Toolkits) and N4N0's version (every one).
    #[test]
    fn what_a_projects_uploaded_avatars_carry_is_read_from_their_manifests() {
        let temp = tempfile::tempdir().unwrap();
        let (dir, project, other) = (temp.path().join("Avatars"), temp.path().join("Avatar project"), temp.path().join("Other"));
        std::fs::create_dir_all(&dir).unwrap();
        let path = |p: &Path| p.display().to_string();
        put(&dir, "avtr_a.json", json!({"format": "orbiters.avatar", "avatar_id": "avtr_a", "name": "Fennec", "project": path(&project), "scene": "Assets/Fennec.unity",
            "gallery": [{"asset_id": 41, "name": "Raincoat", "version": "1.2.0"}, {"asset_id": 30, "name": "N4N0", "version": "1.0.24"}],
            "n4n0": {"text_sync": 8, "version": "1.0.24"}}));
        // Before Toolkit 0.5.8: N4N0's version alone.
        put(&dir, "avtr_b.json", json!({"format": "orbiters.avatar", "avatar_id": "avtr_b", "name": "Arctic fox", "project": path(&project).to_uppercase().replace('\\', "/"), "n4n0": {"version": "1.0.20"}}));
        put(&dir, "avtr_c.json", json!({"format": "orbiters.avatar", "avatar_id": "avtr_c", "name": "Elsewhere", "project": path(&other), "n4n0": {"version": "1.0.1"}}));
        put(&dir, "local_sdk_Fennec.json", json!({"format": "orbiters.avatar", "avatar_id": "local:sdk_Fennec", "project": path(&project), "n4n0": {"version": "1.0.1"}}));
        put(&dir, "broken.json", json!("not a manifest"));
        std::fs::write(dir.join("avtr_a.png"), b"png").unwrap();
        let avatars = ["avtr_a", "avtr_b", "avtr_c", "local:sdk_Fennec", "broken"].map(|id| crate::avatars::Avatar { id: id.into(), ..Default::default() });
        let got = carried(&dir, &project, &avatars, Some(30));
        let seen: Vec<(&str, u64, &str)> = got.iter().map(|c| (c.avatar_name.as_str(), c.asset_id, c.version.as_str())).collect();
        if cfg!(any(windows, target_os = "macos")) {
            assert_eq!(seen, [("Arctic fox", 30, "1.0.20"), ("Fennec", 30, "1.0.24"), ("Fennec", 41, "1.2.0")]);
        } else {
            assert_eq!(seen, [("Fennec", 30, "1.0.24"), ("Fennec", 41, "1.2.0")], "another spelling is another folder here");
        }
        assert_eq!(got.iter().find(|c| c.asset_id == 41).unwrap().scene, "Assets/Fennec.unity");
        // Without N4N0 on that server, only the gallery list.
        assert!(carried(&dir, &project, &avatars, None).iter().all(|c| c.asset_id == 41 || c.avatar_id == "avtr_a"));
        assert!(carried(&temp.path().join("none"), &project, &avatars, Some(30)).is_empty());
    }

    /// The gallery's answer (as the development server gave it for N4N0, 2026-12-01): the newest release that fits, and the notes of
    /// every release since the one carried, newest first; nothing for an asset already up to date, or one that no longer fits.
    #[test]
    fn a_newer_release_comes_with_the_notes_since_the_one_carried() {
        let answer = json!({"id": 30, "name": "N4N0", "fit": {"state": "compatible", "release": {"version": "1.0.25", "changelog": ""}},
            "releases": [
                {"version": "1.0.26", "status": "draft", "changelog": "not out yet"},
                {"version": "1.0.25", "status": "published", "title": "N4N0", "changelog": "The world anchor."},
                {"version": "1.0.24", "status": "published", "changelog": "The avatar gun's receiver."},
                {"version": "1.0.23", "status": "published", "changelog": "Show N4N0 hides only the bot."}]});
        let offer = parse_offer(30, &answer).unwrap();
        assert_eq!((offer.latest.as_str(), offer.releases.len()), ("1.0.25", 3));
        let c = |version: &str| Carried { avatar_id: "avtr_a".into(), avatar_name: "Fennec".into(), scene: String::new(), asset_id: 30, name: "N4N0".into(), version: version.into() };
        let offers = HashMap::from([(30, offer)]);
        let found = updates(&[c("1.0.23"), c("1.0.25"), c("1.0.26-beta.1")], &offers);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].notes.iter().map(|r| r.changelog.as_str()).collect::<Vec<_>>(), ["The world anchor.", "The avatar gun's receiver."]);
        assert!(parse_offer(30, &json!({"fit": {"state": "platform"}})).is_none());
        assert!(newer("1.0.10", "1.0.9") && !newer("1.0.9", "1.0.10") && newer("1.0.0", "1.0.0-beta.2") && !newer("x", "1.0.0"));
    }

    #[test]
    fn my_avatar_from_its_minimum_updates_in_place() {
        let temp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(temp.path().join("Packages")).unwrap();
        let with = |v: &str| {
            std::fs::write(temp.path().join("Packages/vpm-manifest.json"), json!({"locked": {"orbiters.myavatar": {"version": v}}}).to_string()).unwrap();
            my_avatar_updates_in_place(temp.path())
        };
        assert!(!with("0.10.1") && with(MY_AVATAR_UPDATES_IN_PLACE) && with("0.11.0"));
        std::fs::remove_file(temp.path().join("Packages/vpm-manifest.json")).unwrap();
        assert!(!my_avatar_updates_in_place(temp.path()));
    }

    /// My Avatar's ledger as 0.10.x wrote it in the owner's project (2026-12-03, names and ids replaced): N4N0 1.0.19 on, taken off for
    /// 1.0.25, taken off for 1.0.26 by his own Update press.
    fn ledger(avatar: &str) -> serde_json::Value {
        let ticks = |utc: &str| net_ticks(utc).unwrap();
        let entry = |version: &str, on: &str, off: Option<&str>| {
            json!({"installId": format!("install-{version}"), "avatar": "GlobalObjectId_V1-2-00000000000000000000000000000000-1-0", "avatarName": avatar,
                "assetName": "N4N0", "assetId": 30, "releaseId": 1, "variantId": 1, "version": version,
                "installedAt": ticks(on), "removedAt": off.map_or(0, ticks), "files": [], "preexisting": []})
        };
        json!({"entries": [
            entry("1.0.19", "2026-11-02T02:39:53Z", Some("2026-12-01T16:18:17Z")),
            entry("1.0.25", "2026-12-01T16:18:17Z", Some("2026-12-02T21:29:33Z")),
            entry("1.0.26", "2026-12-02T21:29:33Z", None),
        ]})
    }

    #[test]
    fn updates_follow_the_project_even_when_another_copy_built_the_same_avatar_last() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("Avatars");
        let project = temp.path().join("Project");
        let ledger_dir = project.join("Library/OrbitersMyAvatar");
        std::fs::create_dir_all(&ledger_dir).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        let avatar = crate::avatars::Avatar { id: "avtr_fox".into(), name: "Fox".into(), scene: "Assets/Fox.unity".into(), ..Default::default() };
        put(&dir, "avtr_fox.json", json!({"format":"orbiters.avatar", "avatar_id":avatar.id, "project":temp.path().join("Copy"),
            "written_utc":"2026-12-05T00:00:00Z", "n4n0":{"version":"1.0.30"}}));
        put(&ledger_dir, "gallery-ledger.json", ledger("Fox"));
        let avatars = std::slice::from_ref(&avatar);
        assert!(carried(&dir, &project, avatars, Some(29)).is_empty());
        assert!(carried(&dir, &project, &[avatar.clone(), avatar.clone()], Some(30)).is_empty());
        let got = carried(&dir, &project, avatars, Some(30));
        assert_eq!(got.len(), 1);
        assert_eq!(n4n0_on(&dir, &project, avatars, &[30])[&avatar.id],
            N4n0On::Yes { version: Some("1.0.26".into()) });
        assert_eq!((&got[0].avatar_id, &got[0].scene, got[0].version.as_str()), (&avatar.id, &avatar.scene, "1.0.26"));
    }

    /// Unity's trial of 2026-12-31: with N4N0 on one of two avatars of the same name, the other lost its Add N4N0 as well. The id Unity gave the
    /// avatar decides; the name only where that cannot, and only for an avatar that has it alone.
    #[test]
    fn of_two_avatars_of_one_name_only_the_one_it_is_on_carries_it() {
        let temp = tempfile::tempdir().unwrap();
        let (dir, project) = (temp.path().join("Avatars"), temp.path().join("Project"));
        for d in [&dir, &project.join("Library/OrbitersMyAvatar"), &project.join("Assets")] {
            std::fs::create_dir_all(d).unwrap();
        }
        let upload = |n: u32| format!("avtr_00000000-0000-4000-8000-0000000000{n:02}");
        let avatar = |n: u32, name: &str, scene: &str| crate::avatars::Avatar { id: upload(n), name: name.into(), scene: format!("Assets/{scene}.unity"), ..Default::default() };
        // A scene of avatars, each an object (n), its upload (1000 + n) and its My Avatar (2000 + n).
        let scene = |name: &str, guid: &str, avatars: &[u32]| {
            let mut text = String::from("%YAML 1.1\n");
            for n in avatars {
                text += &format!("--- !u!1 &{n}\nGameObject:\n  m_Name: Trial\n--- !u!114 &{}\nMonoBehaviour:\n  m_GameObject: {{fileID: {n}}}\n  blueprintId: {}\n", 1000 + n, upload(*n));
                text += &format!("--- !u!114 &{}\nMonoBehaviour:\n  m_GameObject: {{fileID: {n}}}\n", 2000 + n);
            }
            std::fs::write(project.join(format!("Assets/{name}.unity")), text).unwrap();
            std::fs::write(project.join(format!("Assets/{name}.unity.meta")), format!("fileFormatVersion: 2\nguid: {guid}\n")).unwrap();
        };
        let (one, two, gone) = ("11".repeat(16), "22".repeat(16), "33".repeat(16));
        scene("One", &one, &[11, 12]);
        scene("Two", &two, &[13]);
        let on = |avatars: &[crate::avatars::Avatar], guid: &str, object: u32, name: &str| {
            let mut all = ledger(name);
            for e in all["entries"].as_array_mut().unwrap() {
                e["avatar"] = json!(format!("GlobalObjectId_V1-2-{guid}-{}-0", 2000 + object));
            }
            put(&project.join("Library/OrbitersMyAvatar"), "gallery-ledger.json", all);
            let on = n4n0_on(&dir, &project, avatars, &[30]);
            let short = avatars.iter().map(|a| match on[&a.id] { N4n0On::Yes { .. } => 'y', N4n0On::No => 'n', N4n0On::Unknown => '?' }).collect::<String>();
            let updates: Vec<String> = carried(&dir, &project, avatars, Some(30)).into_iter().map(|c| c.avatar_id).collect();
            let yes: Vec<String> = avatars.iter().zip(short.chars()).filter(|(_, s)| *s == 'y').map(|(a, _)| a.id.clone()).collect();
            assert_eq!(updates, yes, "an update is offered where it is");
            short
        };
        let trials = [avatar(11, "Trial", "One"), avatar(12, "Trial", "One"), avatar(13, "Trial", "Two")];
        assert_eq!(on(&trials, &one, 12, "Trial"), "nyn", "in one scene, and in another");
        assert_eq!(on(&trials, &two, 13, "Trial"), "nny");
        // Of the same name, on none of them: one that was never uploaded.
        assert_eq!(on(&trials, &one, 77, "Trial"), "nnn");
        // Renamed since: it is that one still.
        assert_eq!(on(&[avatar(11, "New name", "One"), avatar(12, "Trial", "One")], &one, 11, "Trial"), "yn");
        // What the ids cannot say (put on before the scene was saved, or in a scene that is no more) is the name's where only one has it, and else
        // is said not to be known.
        let never = "00".repeat(16);
        assert_eq!(on(&trials[..1], &never, 11, "Trial"), "y");
        assert_eq!(on(&trials, &never, 11, "Trial"), "???");
        assert_eq!(on(&trials[..1], &gone, 11, "Trial"), "y", "its scene has another name now");
        assert_eq!(on(&[trials[0].clone(), avatar(13, "Other", "Two")], &gone, 11, "Trial"), "yn");
        std::fs::remove_file(project.join("Assets/One.unity")).unwrap();
        assert_eq!(on(&trials, &one, 12, "Trial"), "??n", "a scene that cannot be read");
        assert_eq!(on(&trials[1..2], &one, 12, "Trial"), "y");
    }

    /// Batch 1203, the owner's case: three avatars in one project. The one that carries N4N0 1.0.26 (in the ledger, and in the manifest
    /// Toolkit 0.5.11 wrote at its upload) is never offered Add N4N0; the two never set up with My Avatar or Toolkit are. Without the
    /// ledger and without a manifest, nothing is known (the panel says so rather than guess).
    #[test]
    fn an_avatar_that_carries_n4n0_is_known_by_the_freshest_record() {
        let temp = tempfile::tempdir().unwrap();
        let (dir, project) = (temp.path().join("Avatars"), temp.path().join("Avatar project"));
        std::fs::create_dir_all(project.join("Library/OrbitersMyAvatar")).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        let fennec = "avtr_00000000-0000-4000-8000-00000000000f";
        let ledger_file = project.join("Library/OrbitersMyAvatar/gallery-ledger.json");
        let manifest = |written: &str, n4n0: Option<&str>| {
            let mut m = json!({"format": "orbiters.avatar", "version": 1, "avatar_id": fennec, "name": "Fennec", "written_utc": written,
                "generator": "Orbiters Toolkit 0.5.11", "project": project.display().to_string(), "scene": "Assets/Fennec.unity", "parameters": [], "controls": []});
            if let Some(v) = n4n0 {
                m["n4n0"] = json!({"text_sync": 8, "screen": 17, "version": v});
                m["gallery"] = json!([{"asset_id": 30, "name": "N4N0", "version": v, "setup": "default"}]);
            }
            put(&dir, &format!("{fennec}.json"), m);
        };
        std::fs::write(&ledger_file, ledger("Fennec").to_string()).unwrap();
        manifest("2026-12-03T14:18:28Z", Some("1.0.26"));
        let avatars = [(fennec, "Fennec"), ("avtr_00000000-0000-4000-8000-0000000000a1", "Low Poly Fox")].map(|(id, name)| crate::avatars::Avatar { id: id.into(), name: name.into(), ..Default::default() });
        let on = n4n0_on(&dir, &project, &avatars, &[30, 29]);
        assert_eq!(on[fennec], N4n0On::Yes { version: Some("1.0.26".into()) });
        assert_eq!(on["avtr_00000000-0000-4000-8000-0000000000a1"], N4n0On::No, "the ledger knows the project and never had it there");

        // The freshest record wins: taken off in Unity after the last upload, it has none; built again without it, none either.
        let mut off = ledger("Fennec");
        off["entries"][2]["removedAt"] = json!(net_ticks("2026-12-03T15:00:00Z").unwrap());
        std::fs::write(&ledger_file, off.to_string()).unwrap();
        assert_eq!(n4n0_on(&dir, &project, &avatars, &[30, 29])[fennec], N4n0On::No);
        std::fs::write(&ledger_file, ledger("Fennec").to_string()).unwrap();
        manifest("2026-12-03T16:00:00Z", None);
        assert_eq!(n4n0_on(&dir, &project, &avatars, &[30, 29])[fennec], N4n0On::No);

        // No ledger (a Library rebuilt): the manifest alone says, an older one in its n4n0 part only (before Toolkit 0.5.8).
        std::fs::remove_file(&ledger_file).unwrap();
        put(&dir, &format!("{fennec}.json"), json!({"format": "orbiters.avatar", "avatar_id": fennec, "name": "Fennec", "written_utc": "2026-11-20T10:00:00Z", "n4n0": {"text_sync": 8}}));
        assert_eq!(n4n0_on(&dir, &project, &avatars, &[30, 29])[fennec], N4n0On::Yes { version: None });
        // Nothing at all: not known.
        std::fs::remove_file(dir.join(format!("{fennec}.json"))).unwrap();
        let on = n4n0_on(&dir, &project, &avatars, &[30, 29]);
        assert!(on.values().all(|o| *o == N4n0On::Unknown), "{on:?}");
    }
}
