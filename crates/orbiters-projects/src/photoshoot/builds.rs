//! Where the instant studio finds an avatar's build, in this order:
//!
//! 1. the copy the Orbiters Toolkit keeps of each build that succeeds in the project (`Library/Orbiters/Studio`, Toolkit
//!    0.5.16), with what it was built from, so the studio can say whether the project changed since;
//! 2. the VRChat SDK's last build, in the project's temporary folder (`%TEMP%\<company>\<product>`), only when its avatar
//!    is this one (the studio player confirms it: [`AvatarBuild::confirm`]);
//! 3. the VRChat SDK's Build & Test folder (`LocalLow\VRChat\VRChat\Avatars`), the same;
//! 4. the avatar's Windows build downloaded from VRChat before (the account's own avatars only), in N4N0's cache.
//!
//! Nothing here writes; nothing is opened in Unity.

use super::worker::AvatarTarget;
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Where a build came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildFrom {
    /// The Toolkit's copy of a build made in the project.
    Kept,
    /// The VRChat SDK's last build of the project.
    SdkLast,
    /// The VRChat SDK's Build & Test copy.
    SdkTest,
    /// The version uploaded to VRChat, downloaded.
    Uploaded,
}

/// Whether the project changed after the build.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Changed {
    /// Not known (the build says nothing of what it was made from).
    Unknown,
    No,
    /// This file of the project is not as it was (its project path).
    Yes(String),
}

/// One build of an avatar the studio can open.
#[derive(Clone, Debug, PartialEq)]
pub struct AvatarBuild {
    pub bundle: PathBuf,
    pub from: BuildFrom,
    pub built: Option<SystemTime>,
    pub unity_version: String,
    /// The avatar's object in its scene, as the photoshoot keeps its setup (empty when the build does not say).
    pub object_id: String,
    pub changed: Changed,
    /// Its avatar is this one only if the studio player finds the avatar's id in it.
    pub unconfirmed: bool,
}

impl AvatarBuild {
    /// Whether the asset names the player read in the bundle are this avatar's (its blueprint id is in one of them).
    pub fn confirm(blueprint_id: &str, asset_names: &[String]) -> bool {
        let id = blueprint_id.trim().to_ascii_lowercase();
        !id.is_empty() && asset_names.iter().any(|n| n.to_ascii_lowercase().contains(&id))
    }
}

/// The folders builds are looked for in, besides the project's own.
#[derive(Clone, Debug, Default)]
pub struct BuildPlaces {
    /// The system's temporary folder (`%TEMP%`).
    pub temp: Option<PathBuf>,
    /// VRChat's Build & Test avatars (`…\LocalLow\VRChat\VRChat\Avatars`).
    pub test_avatars: Option<PathBuf>,
    /// N4N0's downloads of uploaded builds.
    pub downloads: Option<PathBuf>,
}

impl BuildPlaces {
    /// This computer's.
    pub fn here() -> Self {
        let test_avatars = std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .map(|home| home.join("AppData").join("LocalLow").join("VRChat").join("VRChat").join("Avatars"));
        Self { temp: Some(std::env::temp_dir()), test_avatars, downloads: Some(downloads_dir()) }
    }
}

/// Where uploaded builds are kept once downloaded.
pub fn downloads_dir() -> PathBuf {
    crate::data_dir().join("Studio").join("downloads")
}

/// The file a download of `avatar`'s `file` at `version` is kept as.
pub fn download_path(downloads: &Path, avatar: &str, file: &str, version: u64) -> PathBuf {
    let safe = |s: &str| s.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-').collect::<String>();
    downloads.join(format!("{}-{}-{version}.vrca", safe(avatar), safe(file)))
}

/// The builds of `target` found, best first. A build older than one of the same avatar before it is left out.
pub fn find(target: &AvatarTarget, places: &BuildPlaces) -> Vec<AvatarBuild> {
    let mut found = Vec::new();
    found.extend(kept(&target.project, target));
    // The SDK's two folders, newest first: the studio shows the avatar's latest build.
    let mut sdk: Vec<AvatarBuild> = Vec::new();
    if let Some(temp) = &places.temp {
        sdk.extend(sdk_last(temp, &target.project));
    }
    if let Some(dir) = &places.test_avatars {
        sdk.extend(sdk_test(dir, &target.name));
    }
    sdk.sort_by(|a, b| b.built.cmp(&a.built));
    found.extend(sdk);
    if let Some(dir) = &places.downloads {
        found.extend(downloaded(dir, &target.blueprint_id));
    }
    // An SDK build that is not newer than the Toolkit's copy adds nothing.
    if let Some(first) = found.first().filter(|b| b.from == BuildFrom::Kept).and_then(|b| b.built) {
        found.retain(|b| b.from == BuildFrom::Kept || b.from == BuildFrom::Uploaded || b.built.is_some_and(|t| t > first + Duration::from_secs(2)));
    }
    found
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct KeptEntry {
    format: u32,
    avatar_name: String,
    blueprint_id: String,
    object_id: String,
    scene: String,
    path: String,
    platform: String,
    unity_version: String,
    built: String,
    bundle: String,
    bundle_bytes: u64,
    sources: Vec<KeptSource>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct KeptSource {
    path: String,
    full: String,
    bytes: u64,
    modified: i64,
    /// Its content's SHA-256 (Toolkit 0.5.16 and later; empty for large files).
    sha256: String,
}

/// The Toolkit's copy of `target`'s newest Windows build in `project`.
pub fn kept(project: &Path, target: &AvatarTarget) -> Option<AvatarBuild> {
    let folder = project.join("Library").join("Orbiters").join("Studio");
    let mut best: Option<(String, AvatarBuild)> = None;
    for item in std::fs::read_dir(&folder).ok()?.flatten() {
        let path = item.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        let Ok(entry) = serde_json::from_str::<KeptEntry>(&text) else { continue };
        if entry.format != 1 || !entry.platform.eq_ignore_ascii_case("pc") || !is_plain_name(&entry.bundle) {
            continue;
        }
        let same = if !target.blueprint_id.is_empty() && !entry.blueprint_id.is_empty() {
            entry.blueprint_id == target.blueprint_id
        } else {
            entry.scene == target.scene && entry.path == target.path
        };
        let bundle = folder.join(&entry.bundle);
        if !same || std::fs::metadata(&bundle).map(|m| m.len()).ok() != Some(entry.bundle_bytes) {
            continue;
        }
        if best.as_ref().is_some_and(|(built, _)| *built >= entry.built) {
            continue;
        }
        let _ = &entry.avatar_name;
        let build = AvatarBuild {
            bundle,
            from: BuildFrom::Kept,
            built: parse_utc(&entry.built),
            unity_version: entry.unity_version.clone(),
            object_id: entry.object_id.clone(),
            changed: changed_since(project, &entry.sources),
            unconfirmed: false,
        };
        best = Some((entry.built, build));
    }
    best.map(|(_, b)| b)
}

/// The first of `sources` that is not as it was, by its size and time.
fn changed_since(project: &Path, sources: &[KeptSource]) -> Changed {
    if sources.is_empty() {
        return Changed::Unknown;
    }
    for s in sources {
        let full = if s.full.is_empty() { project.join(&s.path) } else { PathBuf::from(&s.full) };
        let now = std::fs::metadata(&full).ok().map(|m| (m.len(), m.modified().ok().map(millis)));
        let same_size = now.is_some_and(|(bytes, _)| bytes == s.bytes);
        let same_time = now.is_some_and(|(_, modified)| modified.is_some_and(|m| (m - s.modified).abs() <= 2));
        // Saved again with the same bytes (Unity does it to some assets right after a build): its content says it is the same.
        let same_content = || !s.sha256.is_empty() && orbiters_update::sha256_file(&full).is_ok_and(|h| h.eq_ignore_ascii_case(&s.sha256));
        if !(same_size && (same_time || same_content())) {
            return Changed::Yes(s.path.clone());
        }
    }
    Changed::No
}

/// The project's product folder in the temporary folder, where the VRChat SDK builds (`Application.temporaryCachePath`).
pub fn sdk_temp_folder(temp: &Path, project: &Path) -> Option<PathBuf> {
    let settings = std::fs::read_to_string(project.join("ProjectSettings").join("ProjectSettings.asset")).ok()?;
    let value = |key: &str| {
        settings
            .lines()
            .find_map(|l| l.trim_start().strip_prefix(key).map(|v| v.trim().trim_matches('"').to_string()))
            .filter(|v| !v.is_empty() && is_plain_folder(v))
    };
    let company = value("companyName:").unwrap_or_else(|| "DefaultCompany".into()); // i18n: not shown (Unity's default)
    let product = value("productName:")?;
    Some(temp.join(company).join(product))
}

fn sdk_last(temp: &Path, project: &Path) -> Option<AvatarBuild> {
    let folder = sdk_temp_folder(temp, project)?;
    newest_vrca(&folder, |_| true).map(|(bundle, built)| AvatarBuild {
        bundle,
        from: BuildFrom::SdkLast,
        built: Some(built),
        unity_version: String::new(),
        object_id: String::new(),
        changed: Changed::Unknown,
        unconfirmed: true,
    })
}

/// Build & Test names its file after the avatar: `name` with what a file name can't hold left out.
fn sdk_test(folder: &Path, name: &str) -> Option<AvatarBuild> {
    let wanted = name.trim().to_lowercase();
    if wanted.is_empty() {
        return None;
    }
    newest_vrca(folder, |stem| {
        let stem = stem.to_lowercase();
        stem == wanted || stem.trim_end_matches(|c: char| c.is_ascii_digit() || c == '_' || c == ' ') == wanted
    })
    .map(|(bundle, built)| AvatarBuild {
        bundle,
        from: BuildFrom::SdkTest,
        built: Some(built),
        unity_version: String::new(),
        object_id: String::new(),
        changed: Changed::Unknown,
        unconfirmed: true,
    })
}

fn downloaded(folder: &Path, blueprint_id: &str) -> Option<AvatarBuild> {
    if blueprint_id.is_empty() {
        return None;
    }
    let prefix = format!("{}-", blueprint_id.to_ascii_lowercase());
    newest_vrca(folder, |stem| stem.to_ascii_lowercase().starts_with(&prefix)).map(|(bundle, built)| AvatarBuild {
        bundle,
        from: BuildFrom::Uploaded,
        built: Some(built),
        unity_version: String::new(),
        object_id: String::new(),
        changed: Changed::Unknown,
        unconfirmed: false,
    })
}

fn newest_vrca(folder: &Path, wanted: impl Fn(&str) -> bool) -> Option<(PathBuf, SystemTime)> {
    std::fs::read_dir(folder)
        .ok()?
        .flatten()
        .filter_map(|item| {
            let path = item.path();
            let ext = path.extension()?.to_str()?.to_ascii_lowercase();
            let stem = path.file_stem()?.to_str()?.to_string();
            let meta = item.metadata().ok()?;
            let modified = meta.modified().ok()?;
            (ext == "vrca" && meta.is_file() && meta.len() > 0 && wanted(&stem)).then_some((path, modified))
        })
        .max_by_key(|(_, t)| *t)
}

fn is_plain_name(name: &str) -> bool {
    !name.is_empty() && !name.contains(['/', '\\', ':']) && name != "." && name != ".."
}

fn is_plain_folder(name: &str) -> bool {
    is_plain_name(name) && !name.contains(['*', '?', '<', '>', '|'])
}

fn millis(t: SystemTime) -> i64 {
    t.duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// `2026-12-10T19:04:05.123Z` as a time.
fn parse_utc(text: &str) -> Option<SystemTime> {
    let t = time::OffsetDateTime::parse(text, &time::format_description::well_known::Rfc3339).ok()?;
    let nanos = t.unix_timestamp_nanos();
    (nanos >= 0).then(|| UNIX_EPOCH + Duration::from_nanos(nanos as u64))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("orbiters-studio-builds-{name}-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    fn target(project: &Path, blueprint: &str) -> AvatarTarget {
        AvatarTarget {
            project: project.into(),
            project_name: "Test".into(),
            blueprint_id: blueprint.into(),
            scene: "Assets/Scenes/A.unity".into(),
            path: "Avatar".into(),
            name: "Pebble".into(),
            player: None,
            background_unity: false,
        }
    }
    fn keep(project: &Path, key: &str, blueprint: &str, platform: &str, built: &str, sources: serde_json::Value) {
        let folder = project.join("Library/Orbiters/Studio");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(format!("{key}.vrca")), b"UnityFS bytes").unwrap();
        let entry = serde_json::json!({
            "format": 1, "avatarName": "Pebble", "blueprintId": blueprint, "objectId": "GlobalObjectId_V1-2-abc-1-0",
            "scene": "Assets/Scenes/A.unity", "path": "Avatar", "platform": platform, "unityVersion": "2022.3.22f1",
            "built": built, "bundle": format!("{key}.vrca"), "bundleBytes": 13, "bundleSha256": "", "sources": sources,
        });
        std::fs::write(folder.join(format!("{key}.json")), entry.to_string()).unwrap();
    }

    #[test]
    fn an_asset_saved_again_with_the_same_bytes_is_not_a_change() {
        let project = dir("resaved");
        std::fs::create_dir_all(project.join("Assets")).unwrap();
        let mesh = project.join("Assets/N4N0 screen mesh.asset");
        std::fs::write(&mesh, b"mesh bytes").unwrap();
        let modified = millis(std::fs::metadata(&mesh).unwrap().modified().unwrap());
        let sha = orbiters_update::sha256_file(&mesh).unwrap();
        let full = mesh.to_string_lossy().replace('\\', "/");
        let sources = serde_json::json!([{"path": "Assets/N4N0 screen mesh.asset", "full": full, "bytes": 10, "modified": modified, "sha256": sha}]);
        keep(&project, "avtr_a-pc", "avtr_a", "pc", "2026-12-10T10:00:00.000Z", sources);
        // Unity saves it again a moment after the build: same bytes, a new time.
        let later = std::fs::OpenOptions::new().write(true).open(&mesh).unwrap();
        later.set_modified(SystemTime::now() + Duration::from_secs(30)).unwrap();
        drop(later);
        assert_eq!(kept(&project, &target(&project, "avtr_a")).unwrap().changed, Changed::No);
        // The same size, other bytes: a change.
        std::fs::write(&mesh, b"MESH BYTES").unwrap();
        assert_eq!(kept(&project, &target(&project, "avtr_a")).unwrap().changed, Changed::Yes("Assets/N4N0 screen mesh.asset".into()));
        // Without a hash (an older Toolkit), a new time is a change, as before.
        std::fs::write(&mesh, b"mesh bytes").unwrap();
        let sources = serde_json::json!([{"path": "Assets/N4N0 screen mesh.asset", "full": full, "bytes": 10, "modified": modified}]);
        keep(&project, "avtr_a-pc", "avtr_a", "pc", "2026-12-10T10:00:00.000Z", sources);
        assert_eq!(kept(&project, &target(&project, "avtr_a")).unwrap().changed, Changed::Yes("Assets/N4N0 screen mesh.asset".into()));
        let _ = std::fs::remove_dir_all(project);
    }

    #[test]
    fn the_toolkits_copy_says_whether_the_project_changed_since() {
        let project = dir("kept");
        std::fs::create_dir_all(project.join("Assets")).unwrap();
        let mat = project.join("Assets/Body.mat");
        std::fs::write(&mat, b"material").unwrap();
        let modified = millis(std::fs::metadata(&mat).unwrap().modified().unwrap());
        let sources = serde_json::json!([{"path": "Assets/Body.mat", "full": mat.to_string_lossy().replace('\\', "/"), "bytes": 8, "modified": modified}]);
        keep(&project, "avtr_a-pc", "avtr_a", "pc", "2026-12-10T10:00:00.000Z", sources);
        keep(&project, "avtr_a-android", "avtr_a", "android", "2026-12-10T11:00:00.000Z", serde_json::json!([]));
        keep(&project, "avtr_b-pc", "avtr_b", "pc", "2026-12-10T12:00:00.000Z", serde_json::json!([]));

        let found = kept(&project, &target(&project, "avtr_a")).unwrap();
        assert!(found.bundle.ends_with("avtr_a-pc.vrca"), "the Windows build, not Quest's: {:?}", found.bundle);
        assert_eq!((found.from, &found.object_id, found.changed.clone()), (BuildFrom::Kept, &"GlobalObjectId_V1-2-abc-1-0".to_string(), Changed::No));
        assert_eq!(found.unity_version, "2022.3.22f1");

        std::fs::write(&mat, b"material changed").unwrap();
        assert_eq!(kept(&project, &target(&project, "avtr_a")).unwrap().changed, Changed::Yes("Assets/Body.mat".into()));
        std::fs::remove_file(&mat).unwrap();
        assert_eq!(kept(&project, &target(&project, "avtr_a")).unwrap().changed, Changed::Yes("Assets/Body.mat".into()));
        // An avatar never uploaded is matched by its place in the scene.
        assert!(kept(&project, &target(&project, "")).is_some());
        assert!(kept(&project, &target(&project, "avtr_c")).is_none());
        // A bundle cut short (its size is not the one written) is not a build.
        std::fs::write(project.join("Library/Orbiters/Studio/avtr_a-pc.vrca"), b"Unity").unwrap();
        assert!(kept(&project, &target(&project, "avtr_a")).is_none());
        let _ = std::fs::remove_dir_all(project);
    }

    #[test]
    fn the_sdks_builds_are_found_and_wait_for_the_player_to_confirm_them() {
        let project = dir("sdk");
        let temp = dir("temp");
        let tests = dir("tests");
        std::fs::create_dir_all(project.join("ProjectSettings")).unwrap();
        std::fs::write(project.join("ProjectSettings/ProjectSettings.asset"), "PlayerSettings:\n  companyName: DefaultCompany\n  productName: My Avatars\n").unwrap();
        std::fs::create_dir_all(temp.join("DefaultCompany/My Avatars")).unwrap();
        std::fs::write(temp.join("DefaultCompany/My Avatars/custom.vrca"), b"UnityFS").unwrap();
        std::fs::write(tests.join("Pebble.vrca"), b"UnityFS").unwrap();
        std::fs::write(tests.join("Other.vrca"), b"UnityFS").unwrap();
        let places = BuildPlaces { temp: Some(temp.clone()), test_avatars: Some(tests.clone()), downloads: None };
        let aged = |path: PathBuf, secs: u64| {
            let file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
            file.set_modified(SystemTime::now() - Duration::from_secs(secs)).unwrap();
        };
        aged(temp.join("DefaultCompany/My Avatars/custom.vrca"), 600);
        aged(tests.join("Pebble.vrca"), 60);
        let found = find(&target(&project, "avtr_a"), &places);
        let from: Vec<_> = found.iter().map(|b| (b.from, b.unconfirmed)).collect();
        assert_eq!(from, [(BuildFrom::SdkTest, true), (BuildFrom::SdkLast, true)], "the newest build first");
        assert!(found[0].bundle.ends_with("Pebble.vrca"));
        aged(temp.join("DefaultCompany/My Avatars/custom.vrca"), 5);
        let from: Vec<_> = find(&target(&project, "avtr_a"), &places).iter().map(|b| b.from).collect();
        assert_eq!(from, [BuildFrom::SdkLast, BuildFrom::SdkTest]);
        assert!(AvatarBuild::confirm("avtr_A", &["assets/prefab-id-v1_avtr_a_123.prefab".into()]));
        assert!(!AvatarBuild::confirm("avtr_a", &["assets/prefab-id-v1_avtr_b_123.prefab".into()]));
        assert!(!AvatarBuild::confirm("", &["assets/x.prefab".into()]), "an avatar with no id is never confirmed");
        for d in [project, temp, tests] {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    #[test]
    fn a_downloaded_build_is_found_by_the_avatars_id() {
        let downloads = dir("downloads");
        let file = download_path(&downloads, "avtr_a", "file_x", 4);
        assert_eq!(file.file_name().unwrap(), "avtr_a-file_x-4.vrca");
        std::fs::write(&file, b"UnityFS").unwrap();
        let places = BuildPlaces { downloads: Some(downloads.clone()), ..Default::default() };
        let project = dir("none");
        let found = find(&target(&project, "avtr_a"), &places);
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].from, found[0].unconfirmed), (BuildFrom::Uploaded, false));
        assert!(find(&target(&project, "avtr_b"), &places).is_empty());
        assert!(download_path(&downloads, "../x", "file_x", 1).starts_with(&downloads));
        let _ = std::fs::remove_dir_all(downloads);
        let _ = std::fs::remove_dir_all(project);
    }
}
