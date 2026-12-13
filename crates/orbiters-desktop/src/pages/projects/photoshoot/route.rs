//! How the studio reaches an avatar. Never by starting Unity unasked:
//!
//! - the project open in Unity: the studio uses that editor (attach);
//! - else the avatar's build (the Toolkit's copy, the VRChat SDK's last build or Build & Test copy, a download of the
//!   version uploaded to VRChat) shown by N4N0's own studio player, downloaded the first time;
//! - else the person chooses: open the project in Unity (the studio then uses it), build the avatar once in Unity, use
//!   the version uploaded to VRChat (their own avatars), or, only by asking, Unity hidden in the background (slow).
//!
//! macOS and Linux have no studio player: there the studio uses the open editor, or Unity in the background on request.

use crate::studio_player;
use orbiters_i18n::tr;
use orbiters_projects::avatars::Avatar;
use orbiters_projects::discovery::Project;
use orbiters_projects::photoshoot::builds::{self, AvatarBuild, BuildFrom, BuildPlaces, Changed};
use orbiters_projects::photoshoot::{AvatarTarget, PlayerRoute};
use std::time::{SystemTime, UNIX_EPOCH};

/// What the studio does to reach the avatar.
#[derive(Clone, Debug)]
pub(super) enum Choice {
    /// Unity has the project open: the studio uses it.
    Editor,
    /// The avatar's build, shown by the player (readied).
    Player { route: PlayerRoute, build: AvatarBuild },
    /// A build is there, the player is not installed yet.
    Install,
    /// No build to show: the person chooses. `why` says what was found and could not be used; `old_toolkit`, that the
    /// project's Orbiters Toolkit keeps no build for the studio (older than 0.5.16).
    NoBuild { why: Option<String>, old_toolkit: bool },
}

pub(super) fn target(project: &Project, avatar: &Avatar) -> AvatarTarget {
    AvatarTarget {
        project: project.path.clone(),
        project_name: project.name.clone(),
        blueprint_id: avatar.id.clone(),
        scene: avatar.scene.clone(),
        path: avatar.path.clone(),
        name: avatar.name.clone(),
        player: None,
        background_unity: false,
    }
}

/// Whether Unity has the project open now.
pub(super) fn editor_open(project: &Project) -> bool {
    let locked = orbiters_projects::unity_open(&project.path);
    orbiters_projects::editor::of(&orbiters_projects::editor::running(), &project.path, locked).is_some()
}

/// Decides, off the interface's thread (it reads folders and may ready a build in the player).
pub(super) fn choose(project: &Project, avatar: &Avatar) -> Choice {
    if editor_open(project) {
        return Choice::Editor;
    }
    if !studio_player::SUPPORTED {
        return Choice::NoBuild { why: None, old_toolkit: false };
    }
    let found = builds::find(&target(project, avatar), &BuildPlaces::here());
    match choose_among(found, &avatar.id, studio_player::config(), &|config, bundle| studio_player::ready_now(config, bundle)) {
        Choice::NoBuild { why, .. } => Choice::NoBuild { why, old_toolkit: !keeps_builds(&project.path) },
        chosen => chosen,
    }
}

/// Whether the project's Orbiters Toolkit keeps each avatar build for the studio (0.5.16 and later: its build keeper).
pub(super) fn keeps_builds(project: &std::path::Path) -> bool {
    use orbiters_projects::photoshoot::lifecycle::{check_toolkit_package, version_at_least, PackageStatus};
    let toolkit = project.join("Packages").join("orbiters.toolkit");
    toolkit.join("Editor").join("VRChat").join("StudioBuildKeeper.cs").is_file()
        || matches!(check_toolkit_package(project), PackageStatus::Ready { version } if version_at_least(&version, "0.5.16"))
}

type Ready<'a> = &'a dyn Fn(&orbiters_projects::photoshoot::PlayerConfig, &std::path::Path) -> Result<Vec<String>, String>;

/// The first of `found` the player can show as this avatar; why none could, else.
pub(super) fn choose_among(found: Vec<AvatarBuild>, blueprint_id: &str, config: Option<orbiters_projects::photoshoot::PlayerConfig>, ready: Ready) -> Choice {
    if found.is_empty() {
        return Choice::NoBuild { why: None, old_toolkit: false };
    }
    let Some(config) = config else { return Choice::Install };
    let mut why = None;
    for build in found {
        match ready(&config, &build.bundle) {
            Ok(names) if !build.unconfirmed || AvatarBuild::confirm(blueprint_id, &names) => {
                let route = PlayerRoute { config: config.clone(), bundle: build.bundle.clone(), object_id: build.object_id.clone() };
                return Choice::Player { route, build };
            }
            // Another avatar's build: not said, it is simply not this one's.
            Ok(_) => {}
            Err(e) => why = Some(player_words(&e)),
        }
    }
    Choice::NoBuild { why, old_toolkit: false }
}

/// Which build the picture comes from, for the studio's header: a short label, and what more it says on hover.
pub(super) fn build_line(build: &AvatarBuild) -> (String, String, bool) {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let when = build.built.and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| orbiters_ui::format::relative_time(d.as_secs(), now));
    let label = match (build.from, when) {
        (BuildFrom::Uploaded, _) => tr("From the version on VRChat").to_string(),
        (_, Some(when)) => tr!("From the build of {when}", when = when),
        (_, None) => tr("From the avatar's last build").to_string(),
    };
    let source = match build.from {
        BuildFrom::Kept => tr("The picture is made from the last build of this avatar in Unity (kept by Orbiters Toolkit), without opening the project."),
        BuildFrom::SdkLast => tr("The picture is made from the VRChat SDK's last build of this avatar, without opening the project."),
        BuildFrom::SdkTest => tr("The picture is made from this avatar's Build & Test copy, without opening the project."),
        BuildFrom::Uploaded => tr("The picture is made from the version of this avatar uploaded to VRChat, without opening the project."),
    };
    let (changed, more) = match &build.changed {
        Changed::No => (false, tr("The project has not changed since.").to_string()),
        Changed::Yes(file) => (true, tr!("The project changed since ({file}). Build the avatar again in Unity to see the changes here.", file = file)),
        Changed::Unknown => (false, tr("Changes made in the project since that build are not shown.").to_string()),
    };
    let label = if changed { tr!("{label} · changed since", label = label) } else { label };
    (label, format!("{source} {more}"), changed)
}

/// The studio player's own words (English, from its program), in the app's language.
pub(super) fn player_words(said: &str) -> String {
    let fixed: [(&str, &str); 11] = [
        ("This build can't be opened here: it was made for another platform (such as Quest) or it is damaged. Build the avatar for Windows in Unity.", tr("This build can't be opened here: it was made for another platform (such as Quest) or it is damaged. Build the avatar for Windows in Unity.")), // i18n: not shown (the player's English, matched)
        ("The avatar's build is not there any more. Build it again in Unity.", tr("The avatar's build is not there any more. Build it again in Unity.")), // i18n: not shown (the player's English, matched)
        ("The avatar's build could not be prepared.", tr("The avatar's build could not be prepared.")), // i18n: not shown (the player's English, matched)
        ("This build holds no avatar.", tr("This build holds no avatar.")), // i18n: not shown (the player's English, matched)
        ("No avatar is open in the studio.", tr("No avatar is open in the studio.")), // i18n: not shown (the player's English, matched)
        ("Poses from a model's animations are added with the project open in Unity. Choose an .anim file, or open Unity.", tr("Poses from a model's animations are added with the project open in Unity. Choose an .anim file, or open Unity.")), // i18n: not shown (the player's English, matched)
        ("Choose a PNG or JPEG picture.", tr("Choose a PNG or JPEG picture.")), // i18n: not shown (the player's English, matched)
        ("Only your own poses and backgrounds can be removed.", tr("Only your own poses and backgrounds can be removed.")), // i18n: not shown (the player's English, matched)
        ("The arrangement is kept with the project, and this avatar's project is not known.", tr("The arrangement is kept with the project, and this avatar's project is not known.")), // i18n: not shown (the player's English, matched)
        ("This avatar was built with a Unity too old for the studio.", tr("This avatar was built with a Unity too old for the studio.")), // i18n: not shown (the player's English, matched)
        ("This file is not an avatar build.", tr("This file is not an avatar build.")), // i18n: not shown (the player's English, matched)
    ];
    if let Some((_, words)) = fixed.iter().find(|(english, _)| *english == said) {
        return (*words).to_string();
    }
    if let Some(rest) = said.strip_prefix("This avatar was built with Unity ") { // i18n: not shown (the player's English, matched)
        if let Some((built, studio)) = rest.split_once(", newer than the studio's Unity ") { // i18n: not shown (the player's English, matched)
            let studio = studio.trim_end_matches(". Update Orbiters - N4N0 to see it here."); // i18n: not shown (the player's English, matched)
            return tr!("This avatar was built with Unity {built}, newer than the studio's Unity {studio}. Update Orbiters - N4N0 to see it here.", built = built, studio = studio);
        }
    }
    if let Some(why) = said.strip_prefix("The avatar's build could not be read: ") { // i18n: not shown (the player's English, matched)
        return tr!("The avatar's build could not be read: {why}", why = why);
    }
    if let Some(why) = said.strip_prefix("The avatar's build could not be prepared ") { // i18n: not shown (the player's English, matched)
        return tr!("The avatar's build could not be prepared {why}", why = why);
    }
    if let Some(why) = said.strip_prefix("The avatar's build could not be kept: ") { // i18n: not shown (the player's English, matched)
        return tr!("The avatar's build could not be kept: {why}", why = why);
    }
    if let Some(why) = said.strip_prefix("The photoshoot arrangement could not be saved: ") { // i18n: not shown (the player's English, matched)
        return tr!("The photoshoot arrangement could not be saved: {why}", why = why);
    }
    if let Some(name) = said.strip_suffix(" is not a humanoid animation (a model's needs its rig set to Humanoid).") { // i18n: not shown (the player's English, matched)
        return tr!("{name} is not a humanoid animation (a model's needs its rig set to Humanoid).", name = name);
    }
    if let Some(name) = said.strip_suffix(" is saved in binary: set the project's Asset Serialization to Force Text, or add it with Unity open.") { // i18n: not shown (the player's English, matched)
        return tr!("{name} is saved in binary: set the project's Asset Serialization to Force Text, or add it with Unity open.", name = name);
    }
    said.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_projects::photoshoot::PlayerConfig;
    use std::path::PathBuf;
    use std::time::Duration;

    fn build(name: &str, from: BuildFrom, unconfirmed: bool) -> AvatarBuild {
        AvatarBuild {
            bundle: PathBuf::from(name),
            from,
            built: Some(SystemTime::now() - Duration::from_secs(7200)),
            unity_version: String::new(),
            object_id: String::new(),
            changed: Changed::Unknown,
            unconfirmed,
        }
    }
    fn config() -> Option<PlayerConfig> {
        Some(PlayerConfig { exe: "p.exe".into(), cache: "c".into(), idle_quit: Duration::from_secs(1) })
    }

    #[test]
    fn the_first_build_that_is_this_avatar_is_shown() {
        let ready: Ready = &|_, bundle| match bundle.to_str().unwrap() {
            "quest" => Err("made for another platform".into()),
            "other" => Ok(vec!["assets/prefab-id-v1_avtr_b_1.prefab".into()]),
            _ => Ok(vec!["assets/prefab-id-v1_avtr_a_1.prefab".into()]),
        };
        let found = vec![build("quest", BuildFrom::Kept, false), build("other", BuildFrom::SdkLast, true), build("mine", BuildFrom::SdkTest, true)];
        match choose_among(found, "avtr_a", config(), ready) {
            Choice::Player { build, .. } => assert_eq!(build.bundle, PathBuf::from("mine")),
            other => panic!("{other:?}"),
        }
        // Only builds of other avatars and one that can't be opened: nothing to show, and why.
        let found = vec![build("other", BuildFrom::SdkLast, true), build("quest", BuildFrom::Kept, false)];
        assert!(matches!(choose_among(found, "avtr_a", config(), ready), Choice::NoBuild { why: Some(w), .. } if w.contains("another platform")));
        assert!(matches!(choose_among(vec![], "avtr_a", config(), ready), Choice::NoBuild { why: None, .. }));
        assert!(matches!(choose_among(vec![build("mine", BuildFrom::Kept, false)], "avtr_a", None, ready), Choice::Install));
    }

    /// The no-build card tells to update the Toolkit only where it keeps no build: a Build & Test there would not open
    /// the studio for an avatar never uploaded.
    #[test]
    fn a_project_whose_toolkit_keeps_no_build_is_told_so() {
        let dir = std::env::temp_dir().join(format!("orbiters-route-keeper-{}", uuid::Uuid::new_v4().simple()));
        let toolkit = dir.join("Packages/orbiters.toolkit");
        std::fs::create_dir_all(&toolkit).unwrap();
        std::fs::write(toolkit.join("package.json"), r#"{"name":"orbiters.toolkit","version":"0.5.15"}"#).unwrap();
        assert!(!keeps_builds(&dir), "0.5.15 keeps no build");
        std::fs::write(toolkit.join("package.json"), r#"{"name":"orbiters.toolkit","version":"0.5.16"}"#).unwrap();
        assert!(keeps_builds(&dir));
        std::fs::write(toolkit.join("package.json"), r#"{"name":"orbiters.toolkit","version":"0.5.15"}"#).unwrap();
        std::fs::create_dir_all(toolkit.join("Editor/VRChat")).unwrap();
        std::fs::write(toolkit.join("Editor/VRChat/StudioBuildKeeper.cs"), "// keeper").unwrap();
        assert!(keeps_builds(&dir), "a development copy with the keeper");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_players_words_are_said_in_the_apps_language() {
        assert_eq!(player_words("This file is not an avatar build."), "This file is not an avatar build.");
        assert!(player_words("This avatar was built with Unity 6000.0.1f1, newer than the studio's Unity 2022.3.22f1. Update Orbiters - N4N0 to see it here.").contains("6000.0.1f1"));
        assert_eq!(player_words("Pose.anim is not a humanoid animation (a model's needs its rig set to Humanoid)."), "Pose.anim is not a humanoid animation (a model's needs its rig set to Humanoid).");
        assert_eq!(player_words("something else"), "something else");
    }

    #[test]
    fn the_header_says_which_build_and_whether_the_project_changed() {
        let mut b = build("x", BuildFrom::Kept, false);
        let (label, more, changed) = build_line(&b);
        assert!(label.contains("2 h ago") && !changed, "{label}");
        assert!(more.contains("not shown"));
        b.changed = Changed::Yes("Assets/Body.mat".into());
        let (label, more, changed) = build_line(&b);
        assert!(changed && label.contains("changed since") && more.contains("Assets/Body.mat"));
        b.from = BuildFrom::Uploaded;
        assert!(build_line(&b).0.contains("VRChat"));
    }
}
