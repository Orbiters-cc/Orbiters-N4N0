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
