//! Gallery assets on a project's avatars, and the newer releases My Avatar's asset gallery has of them (batch 1201 F: "when an
//! asset installed from the My Avatar asset gallery has a new available update, show it directly from the Unity Projects tab with
//! the changelog and a button Update & upload").
//!
//! What an avatar carries is read from the avatar manifest Orbiters Toolkit writes at each build (contracts' Docs/avatar-manifest.md):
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
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub title: String,
    pub changelog: String,
}

/// What the gallery offers of an asset for a PC avatar: its newest release that fits, and every published release, newest first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Offer {
    pub asset_id: u64,
    pub name: String,
    pub latest: String,
    pub releases: Vec<Release>,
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

/// The gallery assets the uploaded avatars of `project` carry, from the avatar manifests in `dir` (`n4n0`: N4N0's asset id on
/// the server in use, for manifests that name only its version). Test builds (`local:…`) and other projects' avatars are left out.
pub fn carried(dir: &Path, project: &Path, n4n0: Option<u64>) -> Vec<Carried> {
    let mut out: Vec<Carried> = vec![];
    let Ok(entries) = std::fs::read_dir(dir) else { return out };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let Some(manifest) = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()) else { continue };
        if manifest["format"] != "orbiters.avatar" {
            continue;
        }
        let Some(avatar_id) = text(&manifest["avatar_id"]).filter(|id| id.starts_with("avtr_")) else { continue };
        if !text(&manifest["project"]).is_some_and(|p| crate::discovery::same(Path::new(&p), project)) {
            continue;
        }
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
    Some(Offer { asset_id, name: text(&answer["name"]).unwrap_or_default(), latest, releases })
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
        let got = carried(&dir, &project, Some(30));
        let seen: Vec<(&str, u64, &str)> = got.iter().map(|c| (c.avatar_name.as_str(), c.asset_id, c.version.as_str())).collect();
        if cfg!(windows) {
            assert_eq!(seen, [("Arctic fox", 30, "1.0.20"), ("Fennec", 30, "1.0.24"), ("Fennec", 41, "1.2.0")]);
        } else {
            assert_eq!(seen, [("Fennec", 30, "1.0.24"), ("Fennec", 41, "1.2.0")], "another spelling is another folder here");
        }
        assert_eq!(got.iter().find(|c| c.asset_id == 41).unwrap().scene, "Assets/Fennec.unity");
        // Without N4N0 on that server, only the gallery list.
        assert!(carried(&dir, &project, None).iter().all(|c| c.asset_id == 41 || c.avatar_id == "avtr_a"));
        assert!(carried(&temp.path().join("none"), &project, Some(30)).is_empty());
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
}
