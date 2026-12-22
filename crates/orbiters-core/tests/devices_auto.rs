use orbiters_core::settings::Settings;
#[test]
fn devices_automatic_until_explicitly_disabled() {
    let mut s: Settings = serde_json::from_str(r#"{"devices":{"sync":false},"experimental":{"device_link":false,"device_pictures":false,"vrchat_devices":false}}"#).unwrap();
    assert!(Settings::default().devices.sync);
    assert!(s.devices.sync);
    s.devices.sync = false;
    let saved = serde_json::to_string(&s).unwrap();
    assert!(!saved.contains("device_link"));
    assert!(!serde_json::from_str::<Settings>(&saved).unwrap().devices.sync);
}

#[test]
fn the_device_switch_survives_disk_reload_and_a_malformed_choice_fails_closed() {
    let dir = std::env::temp_dir().join(format!("device-switch-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("settings.json");
    std::fs::write(&path, r#"{"devices":{"sync":false}}"#).unwrap();
    let current = Settings::load_from(&path);
    assert!(current.devices.sync);
    let (off, errors) = current.patched(&serde_json::json!({"devices":{"automatic_sync":false}}));
    assert!(errors.is_empty());
    off.save_to(&path).unwrap();
    assert!(!Settings::load_from(&path).devices.sync);
    std::fs::write(&path, r#"{"devices":{"automatic_sync":"disabled"}}"#).unwrap();
    let read = Settings::load_from(&path);
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(!read.devices.sync);
}


#[test]
fn an_older_version_rewriting_settings_cannot_reenable_devices() {
    let dir = std::env::temp_dir().join(format!("device-legacy-switch-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path=dir.join("settings.json");
    let mut s=Settings::load_from(&path);
    s.devices.sync=false;
    s.save_to(&path).unwrap();
    std::fs::write(&path, r#"{"devices":{"sync":false}}"#).unwrap();
    assert!(!Settings::load_from(&path).devices.sync);
    std::fs::remove_file(&path).unwrap();
    let mut s=Settings::load_from(&path);
    assert!(!s.devices.sync);
    s.devices.sync=true;
    s.save_to(&path).unwrap();
    assert!(Settings::load_from(&path).devices.sync);
    std::fs::remove_dir_all(dir).unwrap();
}
