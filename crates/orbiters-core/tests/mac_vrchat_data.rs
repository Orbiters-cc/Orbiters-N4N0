#![cfg(target_os = "macos")]

use orbiters_core::{obelisk, paths};

/// The OSC fallback, History and the cache reader all need the same VRChat folder.
/// Only the child uses the installed layout, under its private sandbox Home.
#[test]
fn the_mac_osc_and_history_folder_is_the_games_own() {
    const CHILD: &str = "ORBITERS_TEST_MAC_DATA";
    if let Some(root) = std::env::var_os(CHILD) {
        let home = std::path::PathBuf::from(root).join("Home");
        assert_eq!(obelisk::home(), home);
        let data = obelisk::vrchat_log_dir(&obelisk::library(&home));
        let avatar = "OSC/usr_standin/Avatars/avtr_standin.json";
        std::fs::create_dir_all(data.join(avatar).parent().unwrap()).unwrap();
        std::fs::write(data.join(avatar), "{}").unwrap();
        paths::allow_real_data();
        assert_eq!(paths::vrchat_log_dir(), Some(data));
        assert!(paths::vrchat_log_dir().unwrap().join(avatar).is_file());
        return;
    }
    let root = std::env::temp_dir().join(format!("orbiters-mac-data-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let result = std::process::Command::new(std::env::current_exe().unwrap())
        .env(CHILD, &root)
        .env(orbiters_home::SANDBOX_VARIABLE, &root)
        .env("HOME", root.join("Home"))
        .args(["--exact", "the_mac_osc_and_history_folder_is_the_games_own"])
        .status();
    std::fs::remove_dir_all(&root).unwrap();
    assert!(result.unwrap().success());
}
