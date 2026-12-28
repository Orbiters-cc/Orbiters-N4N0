//! The uninstaller on temporary folders and a pretend machine: no real registry, process, SteamVR or folder of the person's
//! is ever looked at.

use super::*;
use crate::install::tests::{junction, record, scratch};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

/// A machine that only records: its registry is a map, SteamVR and VRChat run for as many looks as asked.
#[derive(Default)]
struct Pretend {
    values: RefCell<BTreeMap<(String, String), String>>,
    keys: RefCell<BTreeSet<String>>,
    /// How many more looks find SteamVR (and VRChat) running.
    others_for: RefCell<usize>,
    others: Vec<Other>,
    closed: RefCell<u32>,
    cleanups: RefCell<u32>,
    steamvr_forgotten: RefCell<bool>,
    driver_removed: RefCell<bool>,
    settings: Option<PathBuf>,
    /// The programs it was asked to end.
    ended: RefCell<Vec<PathBuf>>,
    /// They are ended for real (this computer's way: each process whose whole path is one of them, by its id).
    really_ends: bool,
}

impl Pretend {
    fn with_key(self, key: &str) -> Self {
        self.keys.borrow_mut().insert(key.to_string());
        self
    }
    fn with_value(self, key: &str, value: &str, text: &str) -> Self {
        self.keys.borrow_mut().insert(key.to_string());
        self.values.borrow_mut().insert((key.to_string(), value.to_string()), text.to_string());
        self
    }
    fn has_value(&self, key: &str, value: &str) -> bool {
        self.values.borrow().contains_key(&(key.to_string(), value.to_string()))
    }
}

impl Machine for Pretend {
    fn registry_text(&self, key: &str, value: &str) -> Option<String> {
        self.values.borrow().get(&(key.to_string(), value.to_string())).cloned()
    }
    fn registry_has_key(&self, key: &str) -> bool {
        self.keys.borrow().contains(key)
    }
    fn registry_delete_value(&self, key: &str, value: &str) -> bool {
        self.values.borrow_mut().remove(&(key.to_string(), value.to_string())).is_some()
    }
    fn registry_delete_key(&self, key: &str) -> bool {
        self.values.borrow_mut().retain(|(k, _), _| k != key);
        self.keys.borrow_mut().remove(key)
    }
    fn others_running(&self) -> Vec<Other> {
        let mut left = self.others_for.borrow_mut();
        if *left == 0 {
            return Vec::new();
        }
        *left -= 1;
        self.others.clone()
    }
    fn close_app(&self, _: &Path, _: &[PathBuf], _: &Progress, _: bool) -> anyhow::Result<()> {
        *self.closed.borrow_mut() += 1;
        Ok(())
    }
    fn finish_booster(&self, _: &Progress, _: bool) {}
    fn forget_steamvr_app(&self) {
        *self.steamvr_forgotten.borrow_mut() = true;
    }
    fn remove_driver(&self) -> Result<(), String> {
        *self.driver_removed.borrow_mut() = true;
        Ok(())
    }
    fn steamvr_settings(&self) -> Option<PathBuf> {
        self.settings.clone()
    }
    fn app_cleanup(&self, _: &Path) -> Result<Vec<String>, String> {
        *self.cleanups.borrow_mut() += 1;
        Ok(vec!["removed\tthe VRChat bridge in Claude Code".into(), "kept\tthe VRChat bridge in Codex\tit leads to another computer".into()])
    }
    fn end_programs(&self, programs: &[PathBuf]) -> bool {
        self.ended.borrow_mut().extend(programs.iter().cloned());
        !self.really_ends || Windows.end_programs(programs)
    }
}

/// A whole pretend account: its folders, an install with its manifest, and everything N4N0 leaves around it.
struct Account {
    base: PathBuf,
    roots: Roots,
    dir: PathBuf,
}

const STEAMVR_SETTINGS: &str = r#"{"steamvr":{"supersampleScale":1.0},"cc.orbiters.n4n0":{"knuckles_250820_CurrentURL_steamvrinput":"file:///x"},"system.generated.orbiters-desktop.exe":{"a":1},"driver_orbiters_smooth":{"enable":true},"another.app":{"b":2}}"#;

fn write(path: PathBuf) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, b"x").unwrap();
}

impl Account {
    fn new(name: &str) -> Self {
        let base = scratch(&format!("uninstall-{name}"));
        let roots = Roots {
            local: base.join("Local"),
            config: base.join("Roaming"),
            temp: base.join("Temp"),
            start_menu: Some(base.join("Start")),
            desktop: Some(base.join("Desktop")),
            documents: Some(base.join("Documents")),
            pictures: Some(base.join("Pictures")),
            home: Some(base.join("Home")),
            other_disks: vec![base.join("D")],
        };
        for d in [&roots.local, &roots.config, &roots.temp, roots.start_menu.as_ref().unwrap(), roots.desktop.as_ref().unwrap(), roots.documents.as_ref().unwrap()] {
            std::fs::create_dir_all(d).unwrap();
        }
        let dir = base.join("Programs").join(DISPLAY_NAME);
        Self { base, roots, dir }
    }

    /// The install, as a setup of this version leaves it (`manifest`) or as an older one did.
    fn install(&self, manifest: bool) -> InstallRecord {
        for f in [APP_EXE, "orbiters-setup.exe", "sub/b.dll"] {
            write(self.dir.join(f));
        }
        let mut r = record(&[APP_EXE, "orbiters-setup.exe", "sub/b.dll"]);
        let start = self.roots.start_menu.as_ref().unwrap().join(format!("{DISPLAY_NAME}.lnk"));
        let desktop = self.roots.desktop.as_ref().unwrap().join(format!("{DISPLAY_NAME}.lnk"));
        write(start.clone());
        write(desktop.clone());
        if manifest {
            r.made = vec![Made::RegistryKey(UNINSTALL_KEY.into()), Made::Shortcut(start.display().to_string()), Made::Shortcut(desktop.display().to_string())];
            r.app_cleanup = true;
        }
        r.write(&self.dir).unwrap();
        r
    }

    /// What the app keeps: settings and sign-ins, caches, models, updates, leftovers in the temporary folder, the person's
    /// captures, and another tool's files beside them.
    fn fill(&self) {
        let shared = self.roots.shared();
        for f in ["Orbiters/Desktop/settings.json", "Orbiters/Desktop/session-key", "Orbiters/Desktop/devices-v2-a.bin"] {
            write(self.roots.config.join(f));
        }
        for f in [
            "Desktop/cache/thumbs/a.png",
            "Desktop/Backgrounds/mine.png",
            "Desktop/Home/drawing.json",
            "Desktop/Sounds/bell.wav",
            "Desktop/updates/OrbitersSetup-9.9.9.exe",
            "Models/asr/model.onnx",
            "vrchat-session.bin",
            "orbit-vr-tune.json",
            "avatars-worn.json",
            "other-tools-backups/vrcx-first-2026-12-23.sqlite3",
            "hidden-projects.json",
            "world-thumbnails/wrld_a.image",
            "World captures/requests/a.json",
            "logs/perf.jsonl",
            "logs/orbiters-desktop.log",
            "Avatars/avtr_a.json",
            "Mixer/inbox.json",
            "logs/toolkit.log",
        ] {
            write(shared.join(f));
        }
        for f in ["orbiters-share/a.png", "orbiters-n4n0-dolly-1.json", "someone-else.tmp"] {
            write(self.roots.temp.join(f));
        }
        let documents = self.roots.documents.as_ref().unwrap();
        for f in ["Orbiters/Sessions/Home 1/bundle.json", "Orbiters/Downloaded pictures/a.png", "Mine/letter.txt"] {
            write(documents.join(f));
        }
    }

    /// The registry an install of `dir` makes, and what the app wrote there.
    fn machine(&self) -> Pretend {
        let exe = self.dir.join(APP_EXE).display().to_string();
        Pretend::default()
            .with_value(UNINSTALL_KEY, "InstallLocation", &self.dir.display().to_string())
            .with_value(RUN_KEY, RUN_VALUE, &format!("\"{exe}\" --hidden"))
            .with_value(RUN_KEY, "SomeoneElse", r"C:\Other\other.exe")
            .with_value(RUN_ONCE, "OrbitersN4N0UpdateRetry", "x")
            .with_key(NOTIFICATION_KEY)
            .with_key(orbiters_update::AUTOMATION_KEY)
            .with_key(orbiters_update::LINK_KEY)
            .with_value(orbiters_update::AUTOMATION_END, "", orbiters_update::AUTOMATION_CLASS)
    }

    fn steamvr_settings(&self) -> PathBuf {
        let file = self.base.join("Steam").join("steamvr.vrsettings");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, STEAMVR_SETTINGS).unwrap();
        file
    }

    fn there(&self, path: PathBuf) -> bool {
        std::fs::symlink_metadata(path).is_ok()
    }
}

impl Drop for Account {
    fn drop(&mut self) {
        install::remove_tree(&self.base);
    }
}

const ALL_BUT_PERSONAL: Choices = Choices { settings: true, caches: true, models: true, personal: false };

/// The install's manifest and the inventory, round trip: what the install made and what the app left goes, the person's
/// captures and other tools' files stay, and the summary and log say so.
#[test]
fn an_install_and_its_traces_go_and_nothing_else() {
    let account = Account::new("round-trip");
    account.install(true);
    account.fill();
    let mut machine = account.machine();
    machine.settings = Some(account.steamvr_settings());
    let progress = Progress::default();
    let summary = uninstall_with(Some(&account.dir), ALL_BUT_PERSONAL, &progress, true, &account.roots, &machine).unwrap();

    assert!(!account.there(account.dir.clone()), "the install folder goes");
    assert!(!machine.registry_has_key(UNINSTALL_KEY) && !machine.has_value(RUN_KEY, RUN_VALUE) && !machine.registry_has_key(NOTIFICATION_KEY));
    assert!(!machine.has_value(RUN_ONCE, "OrbitersN4N0UpdateRetry"));
    assert!(!machine.registry_has_key(orbiters_update::AUTOMATION_KEY) && !machine.registry_has_key(orbiters_update::AUTOMATION_END), "its files are nobody's again");
    assert!(!machine.registry_has_key(orbiters_update::LINK_KEY), "nor are its links");
    assert!(machine.has_value(RUN_KEY, "SomeoneElse"), "another program's start stays");
    assert!(*machine.steamvr_forgotten.borrow() && *machine.driver_removed.borrow());
    assert_eq!(*machine.cleanups.borrow(), 1, "the app took its entries out of other tools");
    for link in [account.roots.start_menu.as_ref().unwrap(), account.roots.desktop.as_ref().unwrap()] {
        assert!(!link.join(format!("{DISPLAY_NAME}.lnk")).exists());
    }
    let shared = account.roots.shared();
    for gone in ["Desktop", "Models", "vrchat-session.bin", "orbit-vr-tune.json", "avatars-worn.json", "other-tools-backups", "hidden-projects.json", "world-thumbnails", "World captures", "logs/perf.jsonl", "logs/orbiters-desktop.log"] {
        assert!(!account.there(shared.join(gone)), "{gone} left");
    }
    assert!(!account.there(account.roots.config.join("Orbiters")), "the settings folder and its empty parent go");
    for kept in ["Avatars/avtr_a.json", "Mixer/inbox.json", "logs/toolkit.log"] {
        assert!(shared.join(kept).is_file(), "{kept}: the Unity tools' own");
    }
    assert!(!account.there(account.roots.temp.join("orbiters-share")) && !account.there(account.roots.temp.join("orbiters-n4n0-dolly-1.json")));
    assert!(account.roots.temp.join("someone-else.tmp").is_file());
    let documents = account.roots.documents.as_ref().unwrap();
    assert!(documents.join("Orbiters/Sessions/Home 1/bundle.json").is_file(), "captures stay unless chosen");
    let settings: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(machine.settings.as_ref().unwrap()).unwrap()).unwrap();
    assert!(settings.get("cc.orbiters.n4n0").is_none() && settings.get("driver_orbiters_smooth").is_none() && settings.get("system.generated.orbiters-desktop.exe").is_none());
    assert_eq!(settings["another.app"]["b"], 2, "another app's SteamVR settings stay");
    assert!(summary.left.is_empty(), "{:?}", summary.left);
    assert!(summary.removed.iter().any(|r| r == "The VRChat bridge's entry in Claude Code"), "{:?}", summary.removed);
    assert!(summary.kept.iter().any(|k| k.what.contains("Codex")), "an entry the app did not make is said");
    assert!(summary.kept.iter().any(|k| k.path.as_deref() == Some(&documents.join("Orbiters"))), "where the captures are kept: {:?}", summary.kept);
    let log = std::fs::read_to_string(summary.log.as_ref().unwrap()).unwrap();
    assert!(log.contains("removed") && log.contains("kept"), "{log}");
    assert_eq!(exit_code(&Ok(summary)), 0);
    let _ = std::fs::remove_file(account.roots.temp.join("x"));
}

/// The safe defaults (Windows' Uninstall with `/quiet`): settings and sign-ins and the person's captures stay, what can be
/// made or downloaded again goes. Each choice alone removes its own part only.
#[test]
fn each_choice_removes_its_own_part_only() {
    let shared_of = |a: &Account| a.roots.shared();
    for (name, choices) in [
        ("safe", Choices::SAFE),
        ("settings", Choices { settings: true, caches: false, models: false, personal: false }),
        ("models", Choices { settings: false, caches: false, models: true, personal: false }),
        ("personal", Choices { settings: false, caches: false, models: false, personal: true }),
    ] {
        let account = Account::new(&format!("choice-{name}"));
        account.install(true);
        account.fill();
        let machine = account.machine();
        uninstall_with(Some(&account.dir), choices, &Progress::default(), true, &account.roots, &machine).unwrap();
        let shared = shared_of(&account);
        assert_eq!(!account.there(account.roots.config.join("Orbiters/Desktop/settings.json")), choices.settings, "{name}: settings");
        assert_eq!(!account.there(shared.join("vrchat-session.bin")), choices.settings, "{name}: sign-in");
        assert_eq!(!account.there(shared.join("other-tools-backups/vrcx-first-2026-12-23.sqlite3")), choices.settings, "{name}: other tools' copies");
        assert_eq!(!account.there(shared.join("Desktop/Backgrounds/mine.png")), choices.settings, "{name}: background");
        assert_eq!(!account.there(shared.join("Desktop/Home/drawing.json")), choices.settings, "{name}: drawn on Home");
        assert_eq!(!account.there(shared.join("Desktop/Sounds/bell.wav")), choices.settings, "{name}: automations' sounds");
        assert_eq!(!account.there(shared.join("Desktop/cache/thumbs/a.png")), choices.caches, "{name}: cache");
        assert_eq!(!account.there(shared.join("world-thumbnails")), choices.caches, "{name}: thumbnails");
        assert_eq!(!account.there(shared.join("Models/asr/model.onnx")), choices.models, "{name}: models");
        let documents = account.roots.documents.as_ref().unwrap();
        assert_eq!(!account.there(documents.join("Orbiters/Sessions")), choices.personal, "{name}: captures");
        assert_eq!(!account.there(documents.join("Orbiters/Downloaded pictures")), choices.personal, "{name}: pictures");
        assert!(documents.join("Mine/letter.txt").is_file(), "{name}: the person's other documents never go");
        assert!(!account.there(shared.join("Desktop/updates")), "{name}: downloaded updates always go");
        assert!(!account.there(account.dir.clone()), "{name}: the program always goes");
    }
}

/// A Unity project whose Library is a link into Orbiters' cache keeps that cache, and the summary names the project; a cache
/// no project leads to goes, and one whose record is gone stays.
#[test]
fn a_projects_linked_library_keeps_its_cache() {
    let account = Account::new("unity-cache");
    account.install(true);
    let caches = account.roots.shared().join("UnityCache");
    let (linked, orphan, unknown) = (caches.join("aaaa"), caches.join("bbbb"), caches.join("cccc"));
    for c in [&linked, &orphan, &unknown] {
        write(c.join("Artifacts/x.bin"));
    }
    let project = account.base.join("Projects").join("My Avatar");
    let other = account.base.join("Projects").join("Another");
    write(project.join("Assets/a.prefab"));
    write(other.join("Library/real.bin"));
    junction(&project.join("Library"), &linked);
    let record = |p: &Path, cache: &Path| std::fs::write(cache.with_extension("json"), serde_json::json!({"project": p, "library": cache, "phase": "switched"}).to_string()).unwrap();
    record(&project, &linked);
    record(&other, &orphan);
    // On another disk too.
    let elsewhere = account.roots.other_disks[0].join("Orbiters").join("UnityCache").join("dddd");
    write(elsewhere.join("x.bin"));
    record(&other, &elsewhere);

    let machine = account.machine();
    let summary = uninstall_with(Some(&account.dir), ALL_BUT_PERSONAL, &Progress::default(), true, &account.roots, &machine).unwrap();
    assert!(linked.join("Artifacts/x.bin").is_file(), "the cache a project's Library leads to stays");
    assert!(project.join("Library/Artifacts/x.bin").is_file(), "and the project still opens its Library");
    assert!(summary.kept.iter().any(|k| k.what.contains("My Avatar") && k.path.as_deref() == Some(linked.as_path())), "{:?}", summary.kept);
    assert!(!account.there(orphan.clone()) && !account.there(orphan.with_extension("json")), "a cache nothing leads to goes");
    assert!(unknown.join("Artifacts/x.bin").is_file(), "a cache without a record stays");
    assert!(!account.there(elsewhere.clone()), "another disk's orphan goes too");
    assert!(other.join("Library/real.bin").is_file(), "a project's own Library is never touched");
    let _ = std::fs::remove_dir(project.join("Library"));
}

/// With SteamVR and VRChat running, the window's uninstall waits for them to close before it takes anything; cancelled
/// while it waits, nothing was removed. A quiet one goes on, and leaves SteamVR's settings while SteamVR runs.
#[test]
fn running_steamvr_and_vrchat_are_waited_for() {
    let account = Account::new("others");
    account.install(true);
    account.fill();
    let mut machine = account.machine();
    machine.others = vec![Other::SteamVr, Other::VrChat];
    *machine.others_for.borrow_mut() = 3;
    machine.settings = Some(account.steamvr_settings());
    let summary = uninstall_with(Some(&account.dir), Choices::SAFE, &Progress::default(), false, &account.roots, &machine).unwrap();
    assert_eq!(*machine.others_for.borrow(), 0, "it waited until they had closed");
    assert!(!std::fs::read_to_string(machine.settings.as_ref().unwrap()).unwrap().contains("cc.orbiters.n4n0"), "closed by then: SteamVR's sections go");
    assert!(summary.left.is_empty());

    // Cancelled while waiting: the person's Cancel, nothing removed.
    let account = Account::new("others-cancel");
    account.install(true);
    let mut machine = account.machine();
    machine.others = vec![Other::SteamVr];
    *machine.others_for.borrow_mut() = 1000;
    let progress = Progress::default();
    progress.cancel();
    let result = uninstall_with(Some(&account.dir), Choices::SAFE, &progress, false, &account.roots, &machine);
    assert_eq!(exit_code(&result), 2);
    assert!(account.dir.join(APP_EXE).is_file() && machine.registry_has_key(UNINSTALL_KEY), "nothing removed");

    // Quiet, SteamVR running: it goes on; SteamVR's own settings for the app wait for a run while it is closed.
    let account = Account::new("others-quiet");
    account.install(true);
    let mut machine = account.machine();
    machine.others = vec![Other::SteamVr];
    *machine.others_for.borrow_mut() = 1000;
    machine.settings = Some(account.steamvr_settings());
    let summary = uninstall_with(Some(&account.dir), Choices::SAFE, &Progress::default(), true, &account.roots, &machine).unwrap();
    assert!(!account.there(account.dir.clone()));
    assert!(std::fs::read_to_string(machine.settings.as_ref().unwrap()).unwrap().contains("cc.orbiters.n4n0"), "never written while SteamVR runs");
    assert!(summary.kept.iter().any(|k| k.path.as_ref() == machine.settings.as_ref()), "and said: {:?}", summary.kept);

    // "Go on now" in the window.
    let account = Account::new("others-go-on");
    account.install(true);
    let mut machine = account.machine();
    machine.others = vec![Other::VrChat];
    *machine.others_for.borrow_mut() = 1000;
    let progress = Progress::default();
    progress.go_on();
    uninstall_with(Some(&account.dir), Choices::SAFE, &progress, false, &account.roots, &machine).unwrap();
    assert!(!account.there(account.dir.clone()));
}

/// Running it twice, or after a run that was cut, finishes cleanly: the second finds what is left, or says nothing is.
#[test]
fn a_second_run_and_a_cut_run_finish_cleanly() {
    let account = Account::new("twice");
    account.install(true);
    account.fill();
    let machine = account.machine();
    let everything = Choices { personal: true, ..ALL_BUT_PERSONAL };
    uninstall_with(Some(&account.dir), everything, &Progress::default(), true, &account.roots, &machine).unwrap();
    let again = uninstall_with(Some(&account.dir), everything, &Progress::default(), true, &account.roots, &machine).unwrap();
    assert!(again.nothing_found, "{again:?}");
    assert_eq!(exit_code(&Ok(again)), 0);

    // Cut after Windows' entries went and before the files: the record is still there, the run finishes it.
    let account = Account::new("cut-before-files");
    account.install(true);
    account.fill();
    let machine = account.machine();
    machine.registry_delete_key(UNINSTALL_KEY);
    machine.registry_delete_value(RUN_KEY, RUN_VALUE);
    uninstall_with(Some(&account.dir), ALL_BUT_PERSONAL, &Progress::default(), true, &account.roots, &machine).unwrap();
    assert!(!account.there(account.dir.clone()) && !account.there(account.roots.shared().join("Models")));

    // Cut after the program files: no install any more, but its data and an entry are left; they go by the inventory.
    let account = Account::new("cut-after-files");
    account.fill();
    let machine = account.machine();
    write(account.roots.start_menu.as_ref().unwrap().join(format!("{DISPLAY_NAME}.lnk")));
    let summary = uninstall_with(None, ALL_BUT_PERSONAL, &Progress::default(), true, &account.roots, &machine).unwrap();
    assert!(!summary.nothing_found);
    assert!(!machine.registry_has_key(UNINSTALL_KEY) && !machine.has_value(RUN_KEY, RUN_VALUE), "an entry naming the app's program goes");
    assert!(!account.there(account.roots.config.join("Orbiters")) && !account.there(account.roots.shared().join("Desktop")));
    assert!(!account.roots.start_menu.as_ref().unwrap().join(format!("{DISPLAY_NAME}.lnk")).exists());
    assert_eq!(*machine.cleanups.borrow(), 0, "no program left to ask");
}

/// An install by a setup from before the manifest: its shortcuts and entries go by the inventory, and its app, which does not
/// know `--uninstall-cleanup`, is never started with it.
#[test]
fn an_old_install_without_a_manifest_is_uninstalled_by_the_inventory() {
    let account = Account::new("old");
    account.install(false);
    let machine = account.machine();
    let summary = uninstall_with(Some(&account.dir), Choices::SAFE, &Progress::default(), true, &account.roots, &machine).unwrap();
    assert_eq!(*machine.cleanups.borrow(), 0, "the old app is not started with an argument it does not know");
    assert!(!account.roots.start_menu.as_ref().unwrap().join(format!("{DISPLAY_NAME}.lnk")).exists());
    assert!(!account.roots.desktop.as_ref().unwrap().join(format!("{DISPLAY_NAME}.lnk")).exists());
    assert!(!machine.registry_has_key(UNINSTALL_KEY) && !account.there(account.dir.clone()));
    assert!(summary.left.is_empty());
}

/// Another install's entry (another folder that still holds an install) is never removed by a run for this one.
#[test]
fn another_folders_install_keeps_its_entries() {
    let account = Account::new("another");
    account.install(true);
    let other = account.base.join("Elsewhere").join(DISPLAY_NAME);
    record(&[APP_EXE]).write(&{
        std::fs::create_dir_all(&other).unwrap();
        other.clone()
    })
    .unwrap();
    let machine = Pretend::default()
        .with_value(UNINSTALL_KEY, "InstallLocation", &other.display().to_string())
        .with_value(RUN_KEY, RUN_VALUE, &format!("\"{}\" --hidden", other.join(APP_EXE).display()));
    uninstall_with(Some(&account.dir), Choices::SAFE, &Progress::default(), true, &account.roots, &machine).unwrap();
    assert!(machine.registry_has_key(UNINSTALL_KEY) && machine.has_value(RUN_KEY, RUN_VALUE), "the other install's entries stay");
}

/// A setting that names one of Windows' own folders (a drive, Documents, the home folder) is never a folder of captures
/// to remove.
#[test]
fn the_persons_own_folders_are_never_taken_for_captures() {
    let account = Account::new("protected");
    let documents = account.roots.documents.clone().unwrap();
    let home = account.roots.home.clone().unwrap();
    std::fs::create_dir_all(&home).unwrap();
    let chosen = account.base.join("Captures");
    std::fs::create_dir_all(&chosen).unwrap();
    for (sessions, raw) in [(documents.clone(), home.clone()), (PathBuf::from("C:\\"), chosen.clone())] {
        let settings = account.roots.settings_file();
        std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
        std::fs::write(&settings, serde_json::json!({"sessions_dir": sessions, "raw_captures_dir": raw}).to_string()).unwrap();
        let folders = personal_folders(&account.roots);
        assert!(!folders.iter().any(|f| f == &documents || f == &home || f == Path::new("C:\\")), "{folders:?}");
    }
    assert_eq!(personal_folders(&account.roots), vec![chosen], "a folder the person chose is theirs");
}

/// Only the app's sections of SteamVR's settings go.
#[test]
fn steamvr_settings_lose_only_the_apps_sections() {
    let left: serde_json::Value = serde_json::from_str(&without_steamvr_sections(STEAMVR_SETTINGS).unwrap()).unwrap();
    // (Whether the order of the file stays depends on what else is built with it.)
    let names: std::collections::BTreeSet<&str> = left.as_object().unwrap().keys().map(String::as_str).collect();
    assert_eq!(names, ["another.app", "steamvr"].into());
    assert_eq!(without_steamvr_sections(r#"{"steamvr":{}}"#), None, "nothing of the app's: not written");
    assert_eq!(without_steamvr_sections("not json"), None);
}

#[test]
fn exit_codes_say_what_happened() {
    assert_eq!(exit_code(&Ok(Summary::default())), 0);
    assert_eq!(exit_code(&Ok(Summary { left: vec!["x".into()], ..Default::default() })), 3);
    assert_eq!(exit_code(&Err(Cancelled.into())), 2);
    assert_eq!(exit_code(&Err(anyhow::anyhow!("no"))), 1);
}

/// The window shows an error as it came, and the setup speaks the language the app saved: the failure is worded when it happens.
#[test]
fn a_failed_uninstall_speaks_the_language_of_the_person() {
    use orbiters_i18n::{in_language, Language};
    let account = Account::new("unreadable");
    std::fs::create_dir_all(account.dir.join(RECORD_FILE)).unwrap();
    let machine = account.machine();
    let said = |language| in_language(language, || format!("{:#}", uninstall_with(Some(&account.dir), Choices::SAFE, &Progress::default(), true, &account.roots, &machine).unwrap_err()));
    assert!(said(Language::En).contains("install.json"));
    assert_ne!(said(Language::Fr), said(Language::En));
}

/// Review #6: the VRChat bridge add-on's folder goes with every uninstall, the safe defaults included, for either environment, its
/// program ended first; a folder beside it stays. One reached through a link is not emptied and nothing found through it is ended; a
/// file in use is said.
#[test]
fn the_bridge_add_on_always_goes() {
    const DIGEST: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    for env in ["dev", "prod"] {
        let account = Account::new(&format!("addon-{env}"));
        account.install(true);
        account.fill();
        let shared = account.roots.shared();
        let addon = shared.join(ADDON_FOLDER);
        let package = addon.join(env).join("packages").join(DIGEST);
        for f in ["orbiters-bridge.exe", "manifest.json", "THIRD-PARTY.txt"] {
            write(package.join(f));
        }
        write(addon.join(env).join("state.json"));
        write(shared.join("N4N0 add-on beside").join("keep.txt"));
        let machine = account.machine();
        let summary = uninstall_with(Some(&account.dir), Choices::SAFE, &Progress::default(), true, &account.roots, &machine).unwrap();
        assert!(!account.there(addon.clone()), "{env}: the add-on's folder goes");
        assert_eq!(machine.ended.borrow().as_slice(), [package.join("orbiters-bridge.exe")], "{env}: its program is ended first");
        assert!(shared.join("N4N0 add-on beside").join("keep.txt").is_file(), "{env}: a folder beside it stays");
        assert!(summary.removed.iter().any(|r| r == "The VRChat bridge add-on"), "{env}: {:?}", summary.removed);
        assert!(summary.left.is_empty(), "{env}: {:?}", summary.left);
    }

    // Reached through a junction: the link goes, never what it leads to.
    let account = Account::new("addon-redirected");
    account.install(true);
    let outside = account.base.join("Elsewhere");
    write(outside.join("dev").join("packages").join(DIGEST).join("orbiters-bridge.exe"));
    std::fs::create_dir_all(account.roots.shared()).unwrap();
    junction(&account.roots.shared().join(ADDON_FOLDER), &outside);
    let machine = account.machine();
    uninstall_with(Some(&account.dir), Choices::SAFE, &Progress::default(), true, &account.roots, &machine).unwrap();
    assert!(outside.join("dev").join("packages").join(DIGEST).join("orbiters-bridge.exe").is_file(), "nothing through a link");
    assert!(machine.ended.borrow().is_empty(), "nothing found through a link is ended");
    assert!(!account.there(account.roots.shared().join(ADDON_FOLDER)), "the link itself goes");

    // A file still in use: said, and the uninstall says something is left.
    let account = Account::new("addon-in-use");
    account.install(true);
    let program = account.roots.shared().join(ADDON_FOLDER).join("dev").join("packages").join(DIGEST).join("orbiters-bridge.exe");
    write(program.clone());
    let held = {
        use std::os::windows::fs::OpenOptionsExt as _;
        std::fs::OpenOptions::new().read(true).share_mode(1).open(&program).unwrap()
    };
    let machine = account.machine();
    let summary = uninstall_with(Some(&account.dir), Choices::SAFE, &Progress::default(), true, &account.roots, &machine).unwrap();
    assert!(summary.left.iter().any(|l| l.contains(ADDON_FOLDER)), "{:?}", summary.left);
    assert_ne!(exit_code(&Ok(summary)), 0);
    drop(held);
}

/// Review #6, end to end (run by hand: `ORBITERS_E2E_ADDON=<a copy of a real add-on folder> cargo test -p orbiters-setup --
/// --ignored the_real_add_on_goes`): the add-on folder as the app installed it, its program running from it (started here, waiting on
/// its pipes, as the app's child does), goes with an uninstall's safe defaults: the program ended by this computer's own way, then
/// every file. Nothing else of this computer is touched (the machine is a pretend one but for ending that program).
#[test]
#[ignore = "end to end: needs ORBITERS_E2E_ADDON"]
fn the_real_add_on_goes() {
    let Some(from) = std::env::var_os("ORBITERS_E2E_ADDON").map(PathBuf::from) else { return };
    let account = Account::new("addon-e2e");
    account.install(true);
    let addon = account.roots.shared().join(ADDON_FOLDER);
    let copied = std::process::Command::new("robocopy").arg(&from).arg(&addon).args(["/E", "/NFL", "/NDL", "/NJH", "/NJS"]).status().unwrap();
    assert!(copied.code().is_some_and(|c| c < 8), "robocopy {copied:?}");
    let program = addon_programs(&account.roots.local, &addon).into_iter().next().expect("a program in the copy");
    let mut running = std::process::Command::new(&program).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert!(running.try_wait().unwrap().is_none(), "the program runs from the add-on's folder");
    let machine = Pretend { really_ends: true, ..account.machine() };
    let summary = uninstall_with(Some(&account.dir), Choices::SAFE, &Progress::default(), true, &account.roots, &machine).unwrap();
    let ended = running.try_wait().unwrap();
    if ended.is_none() {
        let _ = running.kill();
    }
    assert!(ended.is_some(), "its program was ended");
    assert!(!account.there(addon.clone()), "the add-on's folder is gone: {:?}", summary.left);
    assert!(summary.removed.iter().any(|r| r == "The VRChat bridge add-on"), "{:?}", summary.removed);
    println!("e2e: {} ended, {} gone, left {:?}", program.display(), addon.display(), summary.left);
}

