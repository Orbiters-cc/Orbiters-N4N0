//! Rules of `vr_start` (notes-headset.md H1-H10, T1-T4), against SteamVR's own file layout: the settings below are this
//! computer's `steamvr.vrsettings` of 2026-12-14 as SteamVR wrote it (3-space indent, ` : `), cut to the blocks that
//! matter, serials and ids replaced.

use super::*;

const SETTINGS: &str = r#"{
   "DesktopUI" : {
      "settings_desktop" : "1112,424,800,600,1"
   },
   "LastKnown" : {
      "ActualHMDDriver" : "oculus_virtualdesktop",
      "HMDManufacturer" : "Oculus",
      "HMDModel" : "Meta Quest Pro",
      "HMDSerialNumber" : "QUESTPRO-1"
   },
   "audio" : {
      "enablePlaybackDeviceOverride_Pico_PICO 4" : false,
      "enableRecordingDeviceOverride_Oculus_Oculus Quest2" : false,
      "lastHmdPlaybackDeviceId_Valve_Index" : "{0.0.0.00000000}.{guid}"
   },
   "collisionBounds" : {
      "CollisionBoundsWallHeight" : 2.4956451910651651
   },
   "driver_SlimeVR" : {
      "enable" : false
   },
   "driver_lighthouse" : {
      "PowerManagedBaseStations2" : "LHB-1:BS2:1,LHB-2:BS2:1"
   },
   "driver_pico" : {
      "blocked_by_safe_mode" : true
   },
   "steamvr" : {
      "activateMultipleDrivers" : true,
      "preferredRefreshRate" : 120,
      "supersampleScale" : 1.5
   }
}
"#;

fn parsed(text: &str) -> serde_json::Value {
    serde_json::from_str(text).unwrap()
}

/// The file with empty driver blocks taken out: a block whose one key went is no setting at all.
fn without_empty_blocks(text: &str) -> serde_json::Value {
    let mut v = parsed(text);
    v.as_object_mut().unwrap().retain(|_, block| block.as_object().is_none_or(|b| !b.is_empty()));
    v
}

fn priority(text: &str, driver: &str) -> Option<i64> {
    parsed(text)[format!("driver_{driver}")]["loadPriority"].as_i64()
}

#[test]
fn h5_a_favourite_is_one_key_and_every_other_byte_stays() {
    let done = reconcile(SETTINGS, Some("oculus"), None).unwrap();
    let text = done.text.expect("written");
    assert_eq!(priority(&text, "oculus"), Some(FAVOURITE_PRIORITY));
    assert_eq!(done.applied, Some(Applied { driver: "oculus".into(), previous: None, wrote: FAVOURITE_PRIORITY }));
    assert_eq!(done.hold, None);
    // Nothing else moved: the original with that one key added is the result.
    let mut expected = parsed(SETTINGS);
    expected["driver_oculus"] = serde_json::json!({ "loadPriority": FAVOURITE_PRIORITY });
    assert_eq!(parsed(&text), expected);
    // SteamVR's own text of every other block, the long float among it, is still there byte for byte.
    assert!(text.contains("\"CollisionBoundsWallHeight\" : 2.4956451910651651"));
    assert!(text.contains("   \"steamvr\" : {\n      \"activateMultipleDrivers\" : true,"));
}

#[test]
fn h6_clearing_takes_the_key_away_again() {
    let set = reconcile(SETTINGS, Some("oculus"), None).unwrap();
    let cleared = reconcile(set.text.as_deref().unwrap(), None, set.applied.as_ref()).unwrap();
    let text = cleared.text.expect("written");
    assert_eq!(cleared.applied, None);
    assert_eq!(priority(&text, "oculus"), None);
    assert_eq!(without_empty_blocks(&text), parsed(SETTINGS));
}

#[test]
fn h6_a_value_there_before_comes_back_byte_for_byte() {
    let before = SETTINGS.replace("\"driver_pico\" : {\n      \"blocked_by_safe_mode\" : true\n   }", "\"driver_pico\" : {\n      \"blocked_by_safe_mode\" : true,\n      \"loadPriority\" : 50\n   }");
    let set = reconcile(&before, Some("pico"), None).unwrap();
    assert_eq!(set.applied.as_ref().unwrap().previous, Some(50));
    assert_eq!(priority(set.text.as_deref().unwrap(), "pico"), Some(FAVOURITE_PRIORITY));
    let cleared = reconcile(set.text.as_deref().unwrap(), None, set.applied.as_ref()).unwrap();
    assert_eq!(cleared.text.as_deref(), Some(before.as_str()));
}

#[test]
fn h6_a_value_someone_changed_since_is_theirs() {
    let set = reconcile(SETTINGS, Some("oculus"), None).unwrap();
    let theirs = set.text.unwrap().replace("\"loadPriority\" : 900", "\"loadPriority\" : 300");
    let cleared = reconcile(&theirs, None, set.applied.as_ref()).unwrap();
    assert_eq!(cleared.text, None, "left as they set it");
    assert_eq!(cleared.applied, None, "and no longer N4N0's");
}

#[test]
fn h3_changing_the_favourite_undoes_the_old_one_first() {
    let quest = reconcile(SETTINGS, Some("oculus"), None).unwrap();
    let index = reconcile(quest.text.as_deref().unwrap(), Some("lighthouse"), quest.applied.as_ref()).unwrap();
    let text = index.text.unwrap();
    assert_eq!(priority(&text, "oculus"), None);
    assert_eq!(priority(&text, "lighthouse"), Some(FAVOURITE_PRIORITY));
    // The lighthouse block's own key is still there.
    assert_eq!(parsed(&text)["driver_lighthouse"]["PowerManagedBaseStations2"], "LHB-1:BS2:1,LHB-2:BS2:1");
    assert_eq!(index.applied.unwrap().driver, "lighthouse");
}

#[test]
fn h7_a_file_that_lost_the_key_gets_it_again_and_one_that_has_it_is_left() {
    let set = reconcile(SETTINGS, Some("oculus"), None).unwrap();
    // As it was: nothing to write.
    let again = reconcile(set.text.as_deref().unwrap(), Some("oculus"), set.applied.as_ref()).unwrap();
    assert_eq!(again.text, None);
    assert_eq!(again.applied, set.applied);
    // The file restored to before (a test harness put its copy back): written again.
    let restored = reconcile(SETTINGS, Some("oculus"), set.applied.as_ref()).unwrap();
    assert_eq!(priority(restored.text.as_deref().unwrap(), "oculus"), Some(FAVOURITE_PRIORITY));
}

#[test]
fn h5_a_driver_already_loading_first_is_the_persons_own() {
    let high = SETTINGS.replace("\"driver_pico\" : {\n      \"blocked_by_safe_mode\" : true\n   }", "\"driver_pico\" : {\n      \"loadPriority\" : 2000\n   }");
    let done = reconcile(&high, Some("pico"), None).unwrap();
    assert_eq!(done.text, None);
    assert_eq!(done.applied, None, "nothing of N4N0's to undo later");
}

#[test]
fn h9_a_forced_driver_or_a_driver_switched_off_holds_the_favourite() {
    let forced = SETTINGS.replace("\"activateMultipleDrivers\" : true,", "\"activateMultipleDrivers\" : true,\n      \"forcedDriver\" : \"lighthouse\",");
    let done = reconcile(&forced, Some("oculus"), None).unwrap();
    assert_eq!((done.text, done.hold), (None, Some(Hold::Forced("lighthouse".into()))));
    let same = reconcile(&forced, Some("lighthouse"), None).unwrap();
    assert_eq!((same.text, same.hold), (None, None), "forced to the favourite's own driver: it is that headset already");
    let off = reconcile(SETTINGS, Some("SlimeVR"), None).unwrap();
    assert_eq!((off.text, off.hold), (None, Some(Hold::DriverOff)));
}

#[test]
fn h4_the_file_is_written_whole_with_a_copy_of_before_and_cleared_back() {
    let dir = std::env::temp_dir().join(format!("orbiters-vr-start-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("steamvr.vrsettings");
    let backup = dir.join("n4n0").join("steamvr.vrsettings.before");
    std::fs::write(&path, SETTINGS).unwrap();
    let set = reconcile_file(&path, &backup, Some("oculus"), None).unwrap();
    assert_eq!(std::fs::read_to_string(&backup).unwrap(), SETTINGS);
    assert_eq!(priority(&std::fs::read_to_string(&path).unwrap(), "oculus"), Some(FAVOURITE_PRIORITY));
    // Unchanged: not written again.
    let again = reconcile_file(&path, &backup, Some("oculus"), set.applied.as_ref()).unwrap();
    assert!(again.text.is_none());
    reconcile_file(&path, &backup, None, set.applied.as_ref()).unwrap();
    assert_eq!(without_empty_blocks(&std::fs::read_to_string(&path).unwrap()), parsed(SETTINGS));
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2, "the file and N4N0's folder, no temporary file left");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Two `vrserver` sessions of 2026-12-14 as SteamVR logged them (serials replaced): the Index taken and the Quest refused,
/// then the Quest alone.
const LOG: &str = "\
Mon Dec 14 2026 13:42:28.780 [Info] - lighthouse: HMD Model: Valve Index HMD
Mon Dec 14 2026 13:42:29.666 [Info] - Active HMD set to lighthouse.LHR-INDEX
Mon Dec 14 2026 13:42:29.962 [Warning] - Can't add device oculus.QUESTPRO-1: Can't add a second HMD
Mon Dec 14 2026 13:44:03.082 [Info] - Active HMD set to oculus.QUESTPRO-1
Mon Dec 14 2026 14:16:00.000 [Info] - the last line
";

/// 14:16 local time at UTC+1 is 13:16 UTC.
const LOG_WRITTEN: i64 = 1_797_254_160;

fn sources() -> Sources {
    let index = r#"{ "device_class" : "hmd", "manufacturer" : "Valve", "model_number" : "Utah MP" }"#;
    let tracker = r#"{ "device_class" : "generic_tracker", "model_number": "VIVE Tracker 3.0 MV" }"#;
    Sources {
        vrsettings: Some(SETTINGS.into()),
        logs: vec![(LOG.into(), LOG_WRITTEN)],
        lighthouse: vec![(index.into(), 1_700_000_000), (tracker.into(), 1_797_000_000)],
        seen: vec![],
        drivers: ["lighthouse", "oculus", "pico", "vrlink", "VirtualDesktop"].iter().map(|s| s.to_string()).collect(),
    }
}

#[test]
fn h1_one_choice_per_driver_from_every_record_newest_first() {
    let known = known_headsets(&sources());
    let drivers: Vec<&str> = known.iter().map(|k| k.driver.as_str()).collect();
    assert_eq!(drivers, ["oculus", "lighthouse", "pico"], "{known:#?}");
    let quest = &known[0];
    assert_eq!((quest.maker, quest.model.as_str()), (Maker::Meta, "Meta Quest Pro"));
    assert!(quest.models.contains(&"Meta Quest 2".to_string()));
    assert!(quest.virtual_desktop);
    let index = &known[1];
    assert_eq!((index.maker, index.model.as_str()), (Maker::Valve, "Valve Index"));
    assert_eq!((known[2].maker, known[2].model.as_str()), (Maker::Pico, "Pico 4"));
    assert_eq!(known[2].last_used, 0, "no record says when");
}

#[test]
fn h1_the_logs_local_times_come_back_to_unix_time() {
    let known = known_headsets(&sources());
    // 13:44:03 local = 12:44:03 UTC, the Quest's last start.
    assert_eq!(known[0].last_used, LOG_WRITTEN - (14 * 3600 + 16 * 60) + (13 * 3600 + 44 * 60 + 3));
    // The Index was refused at 13:42:29 but taken at 13:42:29.666: its time is the log's, newer than its folder's.
    assert_eq!(known[1].last_used, LOG_WRITTEN - (14 * 3600 + 16 * 60) + (13 * 3600 + 42 * 60 + 29));
}

#[test]
fn h1_drivers_not_installed_and_stand_ins_are_left_out() {
    let mut s = sources();
    s.drivers.retain(|d| d != "pico");
    s.seen.push(HeadsetSeen { driver: "orbiters_sandbox".into(), model: "Sandbox".into(), last_used: 1_900_000_000, ..Default::default() });
    let drivers: Vec<String> = known_headsets(&s).into_iter().map(|k| k.driver).collect();
    assert_eq!(drivers, ["oculus", "lighthouse"]);
}

#[test]
fn h1_n4n0s_own_record_is_a_source_and_is_kept_short() {
    let mut s = Sources::default();
    let seen = HeadsetSeen { driver: "lighthouse".into(), manufacturer: "HTC".into(), model: "VIVE_Pro MV".into(), serial: "LHR-1".into(), last_used: 10 };
    s.seen = record_seen(&[], seen.clone());
    let known = known_headsets(&s);
    assert_eq!((known[0].maker, known[0].driver.as_str()), (Maker::Htc, "lighthouse"));
    let again = record_seen(&s.seen, HeadsetSeen { last_used: 20, ..seen });
    assert_eq!(again.len(), 1);
    assert_eq!(again[0].last_used, 20);
    let many = (0..20).fold(Vec::new(), |acc, i| record_seen(&acc, HeadsetSeen { serial: i.to_string(), ..Default::default() }));
    assert_eq!(many.len(), 12);
}

#[test]
fn h1_makers_and_names() {
    assert_eq!(Maker::of("Oculus", "Meta Quest Pro", "oculus"), Maker::Meta);
    assert_eq!(Maker::of("", "", "oculus"), Maker::Meta);
    assert_eq!(Maker::of("Bigscreen", "Beyond", "bigscreen"), Maker::Bigscreen);
    assert_eq!(Maker::of("Varjo", "XR-4", "varjo"), Maker::Varjo);
    assert_eq!(Maker::of("", "", "monado"), Maker::Other);
    assert_eq!(model_name("Valve", "Utah MP", Maker::Valve), "Valve Index");
    assert_eq!(model_name("Oculus", "Oculus Quest2", Maker::Meta), "Meta Quest 2");
    assert_eq!(model_name("Pico", "PICO 4", Maker::Pico), "Pico 4");
    assert_eq!(driver_name("oculus_virtualdesktop"), "oculus");
}

#[cfg(windows)]
#[test]
fn files_come_from_openvrs_own_list() {
    let vrpath = r#"{ "config" : [ "C:\\Steam\\config" ], "external_drivers" : [ "C:\\VD\\OpenVRDriver" ], "log" : [ "C:\\Steam\\logs" ], "runtime" : [ "C:\\Steam\\steamapps\\common\\SteamVR" ], "version" : 1 }"#;
    let files = SteamFiles::from_vrpath(vrpath).unwrap();
    assert_eq!(files.settings(), Path::new("C:\\Steam\\config").join("steamvr.vrsettings"));
    assert_eq!(files.logs, PathBuf::from("C:\\Steam\\logs"));
    assert_eq!(files.external_drivers, [PathBuf::from("C:\\VD\\OpenVRDriver")]);
    assert_eq!(files.steam(), Some(Path::new("C:\\Steam")));
}

#[cfg(windows)]
const APPCONFIG: &str = r#"{
   "manifest_paths" : [
      "C:\\Tools\\OVR_AdvancedSettings\\manifest.vrmanifest",
      "C:\\Steam\\config\\steamapps.vrmanifest",
      "C:\\Steam\\steamapps\\common\\VRCFaceTracking\\app.vrmanifest",
      "C:\\Users\\x\\AppData\\Roaming\\Orbiters\\Desktop\\orbiters-n4n0.vrmanifest",
      "C:\\gone\\manifest.vrmanifest"
   ]
}"#;

#[cfg(windows)]
fn manifest(path: &Path) -> Option<String> {
    let name = path.to_string_lossy().replace('\\', "/");
    Some(match name.as_str() {
        "C:/Tools/OVR_AdvancedSettings/manifest.vrmanifest" => r#"{ "applications" : [ { "app_key" : "steam.overlay.1009850", "launch_type" : "binary", "binary_path_windows" : "AdvancedSettings.exe", "is_dashboard_overlay" : true, "strings" : { "en_us" : { "name" : "OVR Advanced Settings" } } } ] }"#,
        "C:/Steam/config/steamapps.vrmanifest" => r#"{ "applications" : [
            { "app_key" : "steam.app.438100", "launch_type" : "url", "url" : "steam://launch/438100/VR", "strings" : { "en_us" : { "name" : "VRChat" } } },
            { "app_key" : "steam.overlay.1009850", "launch_type" : "url", "is_dashboard_overlay" : 1, "strings" : { "en_us" : { "name" : "Duplicate" } } },
            { "app_key" : "steam.overlay.1173510", "launch_type" : "url", "url" : "steam://launch/1173510/openvroverlay", "is_dashboard_overlay" : 1, "strings" : { "en_us" : { "name" : "XSOverlay" } } } ] }"#,
        "C:/Steam/steamapps/common/VRCFaceTracking/app.vrmanifest" => r#"{ "source": "builtin", "applications": [ { "app_key": "benaclejames.vrcft", "launch_type": "binary", "binary_path_windows": "VRCFaceTracking.exe", "is_dashboard_overlay": true, "strings": { "en_us": { "name": "VRCFaceTracking" } } } ] }"#,
        "C:/Users/x/AppData/Roaming/Orbiters/Desktop/orbiters-n4n0.vrmanifest" => r#"{ "applications" : [ { "app_key" : "cc.orbiters.n4n0", "launch_type" : "binary", "binary_path_windows" : "C:\\N4N0\\orbiters-desktop.exe", "is_dashboard_overlay" : true } ] }"#,
        _ => return None,
    }.to_string())
}

#[cfg(windows)]
#[test]
fn t1_steamvrs_startup_apps_are_its_overlays_minus_n4n0_first_manifest_winning() {
    let apps = steamvr_apps(APPCONFIG, manifest, |key| key == "steam.overlay.1173510");
    let keys: Vec<&str> = apps.iter().map(|a| a.key.as_str()).collect();
    assert_eq!(keys, ["steam.overlay.1009850", "steam.overlay.1173510", "benaclejames.vrcft"]);
    assert_eq!(apps[0].name, "OVR Advanced Settings", "the first manifest's");
    assert_eq!(apps[0].binary.as_deref(), Some(Path::new("C:\\Tools\\OVR_AdvancedSettings").join("AdvancedSettings.exe").as_path()));
    assert_eq!(apps[0].steam_app, Some(1009850));
    assert_eq!((apps[1].binary.as_ref(), apps[1].autolaunch), (None, true));
    assert_eq!(apps[2].name, "VRCFaceTracking");
    assert!(!apps[2].autolaunch);
}

#[test]
fn t1_steamvrs_switch_is_its_own_file_and_only_autolaunch_changes() {
    let dir = std::env::temp_dir().join(format!("orbiters-vrappconfig-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // As SteamVR names it: the manifest's case.
    std::fs::write(dir.join("pushrax.SpaceCalibrator.vrappconfig"), "{\n   \"autolaunch\" : true,\n   \"last_launch_time\" : \"1792511158\"\n}\n").unwrap();
    assert!(autolaunch_in(&dir, "pushrax.spacecalibrator"));
    set_autolaunch_in(&dir, "pushrax.spacecalibrator", false).unwrap();
    assert!(!autolaunch_in(&dir, "pushrax.SpaceCalibrator"));
    let text = std::fs::read_to_string(dir.join("pushrax.SpaceCalibrator.vrappconfig")).unwrap();
    assert_eq!(parsed(&text)["last_launch_time"], "1792511158");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "the same file, no second one");
    // No file is off; switching on makes one.
    assert!(!autolaunch_in(&dir, "benaclejames.vrcft"));
    set_autolaunch_in(&dir, "benaclejames.vrcft", true).unwrap();
    assert!(autolaunch_in(&dir, "benaclejames.vrcft"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(windows)]
#[test]
fn t2_t3_own_tools_start_with_their_plays_and_once() {
    let face = OwnTool::at(Path::new("C:\\Steam\\steamapps\\common\\VRCFaceTracking\\VRCFaceTracking.exe"), vec![]);
    assert_eq!(face.name, "VRCFaceTracking");
    assert!(face.vr && face.desktop && !face.close_with_vrchat, "both plays, left running: the defaults");
    let vr_only = OwnTool { vr: true, desktop: false, ..OwnTool::at(Path::new("C:\\a\\b.exe"), vec![]) };
    let off = OwnTool { off: true, ..OwnTool::at(Path::new("C:\\a\\c.exe"), vec![]) };
    let tools = vec![face.clone(), vr_only.clone(), off];
    assert_eq!(due(&tools, false).len(), 2);
    assert_eq!(due(&tools, true), vec![&face]);
    // Already running (a path written another way): not started again.
    assert!(already_running(&face.path, &[PathBuf::from("c:/steam/steamapps/common/vrcfacetracking/VRCFaceTracking.exe")]));
    assert!(!already_running(&face.path, &[PathBuf::from("C:\\other\\VRCFaceTracking.exe")]));
}

#[test]
fn n4n0s_own_keys_are_never_tools() {
    assert!(is_own_key("cc.orbiters.n4n0") && is_own_key("cc.orbiters.desktop") && !is_own_key("benaclejames.vrcft"));
}

#[test]
fn t1_a_switch_chosen_again_replaces_the_one_waiting() {
    let pending = with_switch(&[], "benaclejames.vrcft", true);
    let pending = with_switch(&pending, "steam.overlay.1173510", false);
    let pending = with_switch(&pending, "BenAcleJames.VRCFT", false);
    assert_eq!(pending, vec![Switch { key: "steam.overlay.1173510".into(), on: false }, Switch { key: "BenAcleJames.VRCFT".into(), on: false }]);
}

// ------------------------------------------------------------------------------------- after the review (notes, R1-R8)

/// A made-up folder of a test's own.
fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("orbiters-vr-start-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn r1_writers_at_once_never_publish_a_mix_and_leave_no_temporary_file() {
    let dir = folder("r1");
    let path = dir.join("steamvr.vrsettings");
    std::fs::write(&path, SETTINGS).unwrap();
    let texts: Vec<String> = (0..8).map(|i| format!("{{\"driver_d{i}\":{{\"loadPriority\":900}}{}}}", " ".repeat(i * 37))).collect();
    let mut wrote = 0;
    // (Each write is flushed to the disk: a few rounds.)
    for _ in 0..4 {
        std::thread::scope(|scope| {
            let path = &path;
            // A writer that loses the race to the rename may be refused by Windows (the file is open): never a mix.
            let writers: Vec<_> = texts.iter().map(|t| scope.spawn(move || write_whole(path, t.as_bytes()).is_ok())).collect();
            wrote += writers.into_iter().map(|w| usize::from(w.join().unwrap())).sum::<usize>();
        });
        let now = std::fs::read_to_string(&path).unwrap();
        assert!(texts.contains(&now) || (wrote == 0 && now == SETTINGS), "a whole file, one writer's: {now:?}");
    }
    assert!(wrote > 0, "not every writer was refused");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "no temporary file left");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn r2_a_favourite_changed_before_its_record_was_kept_is_still_undone() {
    let dir = folder("r2");
    let (path, backup) = (dir.join("steamvr.vrsettings"), dir.join("n4n0").join("before"));
    std::fs::write(&path, SETTINGS).unwrap();
    // The Quest written, its record never kept; then the Index chosen, then cleared.
    reconcile_file(&path, &backup, Some("oculus"), None).unwrap();
    let index = reconcile_file(&path, &backup, Some("lighthouse"), None).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!((priority(&text, "oculus"), priority(&text, "lighthouse")), (None, Some(FAVOURITE_PRIORITY)));
    reconcile_file(&path, &backup, None, index.applied.as_ref()).unwrap();
    assert_eq!(without_empty_blocks(&std::fs::read_to_string(&path).unwrap()), parsed(SETTINGS));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn r3_a_record_lost_is_found_again_by_the_copy_of_before_and_without_it_the_key_is_the_persons() {
    let dir = folder("r3");
    let (path, backup) = (dir.join("steamvr.vrsettings"), dir.join("n4n0").join("before"));
    std::fs::write(&path, SETTINGS).unwrap();
    reconcile_file(&path, &backup, Some("oculus"), None).unwrap();
    // The settings lost: the favourite still chosen gets its record back; cleared, the key goes.
    let again = reconcile_file(&path, &backup, Some("oculus"), None).unwrap();
    assert_eq!((again.text.is_none(), again.applied.as_ref().map(|a| a.driver.as_str())), (true, Some("oculus")));
    reconcile_file(&path, &backup, None, None).unwrap();
    assert_eq!(without_empty_blocks(&std::fs::read_to_string(&path).unwrap()), parsed(SETTINGS));
    // Without N4N0's copy of before, a 900 is the person's own.
    let theirs = reconcile(&reconcile(SETTINGS, Some("oculus"), None).unwrap().text.unwrap(), None, None).unwrap();
    assert!(theirs.text.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn r4_text_in_a_key_n4n0_wrote_never_blocks_and_a_lower_number_is_raised_again() {
    let set = reconcile(SETTINGS, Some("oculus"), None).unwrap();
    let written = set.text.unwrap();
    let manual = written.replace(&format!("\"loadPriority\" : {FAVOURITE_PRIORITY}"), "\"loadPriority\" : \"manual\"");
    assert_ne!(manual, written);
    let cleared = reconcile(&manual, None, set.applied.as_ref()).unwrap();
    assert_eq!((cleared.text, cleared.applied), (None, None), "theirs: left, the record goes");
    let switched = reconcile(&manual, Some("lighthouse"), set.applied.as_ref()).unwrap();
    assert_eq!(priority(switched.text.as_deref().unwrap(), "lighthouse"), Some(FAVOURITE_PRIORITY));
    let kept = reconcile(&manual, Some("oculus"), set.applied.as_ref()).unwrap();
    assert_eq!((kept.text, kept.applied, kept.hold), (None, None, Some(Hold::Unreadable)));
    // A lower number while the favourite stays chosen: raised again, that number kept as the one before (D4).
    let lower = written.replace(&format!("\"loadPriority\" : {FAVOURITE_PRIORITY}"), "\"loadPriority\" : 7");
    let raised = reconcile(&lower, Some("oculus"), set.applied.as_ref()).unwrap();
    assert_eq!(raised.applied.as_ref().and_then(|a| a.previous), Some(7));
    let back = reconcile(raised.text.as_deref().unwrap(), None, raised.applied.as_ref()).unwrap();
    assert_eq!(priority(back.text.as_deref().unwrap(), "oculus"), Some(7));
}

#[test]
fn r5_a_forced_driver_writes_nothing_and_a_driver_switched_off_undoes_the_old_favourite_once() {
    let forced = SETTINGS.replace("\"activateMultipleDrivers\" : true,", "\"activateMultipleDrivers\" : true,\n      \"forcedDriver\" : \"oculus\",");
    let same = reconcile(&forced, Some("oculus"), None).unwrap();
    assert_eq!((same.text, same.applied, same.hold), (None, None, None));
    // The Quest was the favourite; the Index (switched off in SteamVR) is chosen: the Quest's key goes back, once.
    let quest = reconcile(SETTINGS, Some("oculus"), None).unwrap();
    let off = quest.text.unwrap().replace("\"driver_lighthouse\" : {", "\"driver_lighthouse\" : {\n      \"enable\" : false,");
    let held = reconcile(&off, Some("lighthouse"), quest.applied.as_ref()).unwrap();
    assert_eq!((held.hold.clone(), held.applied.clone()), (Some(Hold::DriverOff), None));
    assert_eq!(priority(held.text.as_deref().unwrap(), "oculus"), None);
    let next = reconcile(held.text.as_deref().unwrap(), Some("lighthouse"), held.applied.as_ref()).unwrap();
    assert_eq!((next.text, next.hold), (None, Some(Hold::DriverOff)));
}

#[test]
fn r6_a_switch_changes_only_autolaunch_byte_for_byte() {
    let dir = folder("r6");
    let file = dir.join("a.b.vrappconfig");
    let text = "\u{feff}{\r\n\t\"x\":1,\"x\":2,\"autolaunch\":false,\"val\":2.4956451910651651\r\n}";
    std::fs::write(&file, text).unwrap();
    set_autolaunch_in(&dir, "a.b", true).unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text.replace("false", "true"));
    let without = "{\n   \"last_launch_time\" : \"1792511158\"\n}\n";
    std::fs::write(&file, without).unwrap();
    set_autolaunch_in(&dir, "a.b", true).unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "{\n   \"autolaunch\" : true,\n   \"last_launch_time\" : \"1792511158\"\n}\n");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 60413, 60421, 60436: "was not changed: …", three times in a morning, the cause hidden. What failed is said to the log, the path is not.
#[test]
fn a_switch_left_as_it_was_says_why_to_the_log() {
    use crate::app_log::Plain as _;
    let dir = folder("autolaunch-why");
    let file = dir.join("a.b.vrappconfig");
    let why = |content: &[u8]| {
        std::fs::write(&file, content).unwrap();
        let e = set_autolaunch_in(&dir, "a.b", true).unwrap_err();
        assert_eq!(std::fs::read(&file).unwrap(), content, "left as it was");
        e.plain()
    };
    assert_eq!(why(b"\xff\xfe{"), "its file is not text");
    assert_eq!(why(b""), "its file is not JSON");
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    let e = set_autolaunch_in(&dir, "a.b", true).unwrap_err().plain();
    assert!(e.starts_with("its file was not read, os error ") && !e.contains("vrappconfig"), "{e}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn r7_one_program_named_by_two_tools_starts_once() {
    let (a, b) = (Path::new("C:\\Tools\\A.exe"), Path::new("C:\\Tools\\B.exe"));
    assert_eq!(to_start(&[a, Path::new("c:/tools/a.exe"), b], &[]), vec![0, 2]);
    assert_eq!(to_start(&[a, b], &[PathBuf::from("C:/Tools/B.exe")]), vec![0]);
}

#[test]
fn r8_arguments_are_read_as_windows_programs_read_them() {
    assert_eq!(split_args(r#"--config "D:\User Data\face.json""#), ["--config", r"D:\User Data\face.json"]);
    assert_eq!(split_args(r#"  a  "b c"d "" e"#), ["a", "b cd", "", "e"]);
    assert_eq!(split_args(r#"\"q\" C:\dir\ "end\\""#), [r#""q""#, r"C:\dir\", r"end\"]);
    assert!(split_args("   ").is_empty());
}

#[test]
fn verbatim_paths_do_not_launch_a_second_copy_of_a_running_tool() {
    let drive = Path::new(r"C:\Outils VR\Étoile\outil.exe");
    let share = Path::new(r"\\Serveur\VR Tools\計測.exe");
    let running = [PathBuf::from(r"\\?\C:\Outils VR\étoile\outil.exe"), PathBuf::from(r"\\?\UNC\serveur\VR Tools\計測.exe")];
    assert!(to_start(&[drive, share], &running).is_empty());
}
