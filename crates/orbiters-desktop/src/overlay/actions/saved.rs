//! What SteamVR keeps for this application's bindings, and how a person's own stays active and shown (batch 1235, row 42).
//!
//! SteamVR's bindings page shows a "Current Binding" only when the address in use is one of those it lists: the defaults our manifest names, the files in its
//! own `steamvr/input/exports` folder and Workshop items. Until batch 1235 a saved binding that lacked an action set was completed in a copy in our folder and
//! that copy's address became the saved one: every button worked, and the page showed no current binding and offered ours with "Activate" (Enzo, 2026-12-23).
//! So no address of ours is ever saved now:
//! - a saved binding that holds nothing a person chose (SteamVR's autosave copies our defaults) is let go: the default applies, and is the current one;
//! - one with choices of theirs that must be completed is kept in our folder as [`yours`], which the manifest then names as the default of that controller;
//! - one that is whole, wherever SteamVR has it, is left alone.
use super::*;
use serde_json::Value;
use std::collections::BTreeSet;

/// SteamVR's settings, as far as bindings go.
pub(super) trait Settings {
    fn text(&self, section: &str, key: &str) -> Option<String>;
    fn set_text(&self, section: &str, key: &str, value: &str);
    fn remove(&self, section: &str, key: &str);
}

impl Settings for vr::Client {
    fn text(&self, section: &str, key: &str) -> Option<String> {
        self.setting_string(&c(section)?, &c(key)?)
    }
    fn set_text(&self, section: &str, key: &str, value: &str) {
        if let (Some(section), Some(key), Some(value)) = (c(section), c(key), c(value)) {
            self.set_setting_string(&section, &key, &value);
        }
    }
    fn remove(&self, section: &str, key: &str) {
        if let (Some(section), Some(key)) = (c(section), c(key)) {
            self.remove_setting(&section, &key);
        }
    }
}

fn c(text: &str) -> Option<std::ffi::CString> {
    std::ffi::CString::new(text).ok()
}

/// The application's key, under which SteamVR keeps its settings.
const APP_KEY: &str = "cc.orbiters.n4n0";
/// The addresses SteamVR keeps for one controller: the one in use, what it saved by itself, and the one before.
const KEPT: [&str; 3] = ["CurrentURL", "AutosaveURL", "PreviousURL"];

fn setting(controller: &str, what: &str) -> String {
    format!("{controller}_250820_{what}_steamvrinput")
}

/// A person's own binding for `controller`, completed, in our folder: the manifest names it as that controller's default while it is there.
fn yours(dir: &Path, controller: &str) -> PathBuf {
    dir.join(format!("yours_{controller}.json"))
}

/// The action manifest, each controller's default being the person's own binding where there is one.
pub(super) fn manifest(dir: &Path) -> String {
    let others = unknown::written(dir);
    let more: String = others.iter().map(|c| format!(",\n    {{ \"controller_type\": \"{c}\", \"binding_url\": \"bindings_{c}.json\" }}")).collect(); // i18n: not shown (the manifest SteamVR reads)
    let text = ACTIONS.replacen("\n  ],\n  \"actions\"", &format!("{more}\n  ],\n  \"actions\""), 1); // i18n: not shown (the manifest SteamVR reads)
    controllers(&others).filter(|controller| yours(dir, controller).is_file()).fold(text, |text, controller| {
        text.replace(&format!("\"bindings_{controller}.json\""), &format!("\"yours_{controller}.json\""))
    })
}

/// Every controller with a binding of ours: those known, and `others` ([`unknown::written`]).
fn controllers(others: &[String]) -> impl Iterator<Item = &str> {
    CONTROLLERS.iter().map(|(c, _, _)| *c).chain(others.iter().map(String::as_str))
}

/// The binding SteamVR uses for this application's actions on `controller` (a controller type), for a menu mismatch report.
pub fn binding_in_use(steamvr: &vr::Client, controller: &str) -> String {
    in_use(steamvr, &manifest_dir(), controller)
}

fn in_use(settings: &impl Settings, dir: &Path, controller: &str) -> String {
    match settings.text(APP_KEY, &setting(controller, "CurrentURL")) {
        Some(url) if !url.is_empty() => format!("saved: {url}"), // i18n: not shown (a menu mismatch report's line)
        _ if yours(dir, controller).is_file() => format!("the person's, completed: yours_{controller}.json"), // i18n: not shown (a menu mismatch report's line)
        _ => format!("N4N0's own: bindings_{controller}.json"), // i18n: not shown (a menu mismatch report's line)
    }
}

/// Before the manifest is set, which is when SteamVR reads the bindings: see the top of this file.
pub(super) fn keep_saved_bindings_whole(steamvr: &vr::Client, dir: &Path) {
    // Every section SteamVR may read for this process: the application's, and its program's name, by which SteamVR knows a connection it does not take for the application.
    let program = std::env::current_exe().ok().and_then(|exe| exe.file_name().map(|name| format!("system.generated.{}", name.to_string_lossy().to_lowercase())));
    let mut sections = vec![APP_KEY.to_owned()];
    for name in steamvr.own_application_key().into_iter().chain(program) {
        if !sections.contains(&name) {
            sections.push(name);
        }
    }
    keep_whole(steamvr, dir, vr::runtime_dir().as_deref(), &sections);
}

fn keep_whole(settings: &impl Settings, dir: &Path, runtime: Option<&Path>, sections: &[String]) {
    let others = unknown::written(dir);
    for section in sections {
        for controller in controllers(&others) {
            let Some(ours) = std::fs::read_to_string(dir.join(format!("bindings_{controller}.json"))).ok() else { continue };
            keep_one(settings, dir, runtime, section, controller, &ours);
        }
    }
    let _ = std::fs::write(dir.join("actions.json"), manifest(dir));
}

/// Whether `url` is a file of our folder.
fn in_our_folder(dir: &Path, url: &str) -> bool {
    let plain = |p: &Path| p.to_string_lossy().replace('\\', "/").to_lowercase();
    local_file_path(url).is_some_and(|file| Path::new(&file).parent().is_some_and(|folder| plain(folder) == plain(dir)))
}

fn keep_one(settings: &impl Settings, dir: &Path, runtime: Option<&Path>, section: &str, controller: &str, ours: &str) {
    let ours_app = section == APP_KEY;
    let other = if ours_app { String::new() } else { format!("{}_", section.replace(|c: char| !c.is_ascii_alphanumeric(), "_")) };
    // The old default presses are taken out of a saved binding once: one bound again after that is the person's. With none saved, all to come are.
    let done = dir.join(format!("old_openers_gone_{other}{controller}"));
    let presses = !done.exists();
    // Addresses of our folder are never kept: SteamVR's page does not list them. The files they named go with them.
    let forget_ours = || {
        for what in KEPT {
            let key = setting(controller, what);
            if let Some(url) = settings.text(section, &key).filter(|url| in_our_folder(dir, url)) {
                settings.remove(section, &key);
                if let Some(file) = local_file_path(&url).map(PathBuf::from).filter(|f| f.file_name().is_some_and(|n| n.to_string_lossy().starts_with("merged_bindings_"))) {
                    let _ = std::fs::remove_file(file);
                }
            }
        }
    };
    let own = yours(dir, controller);
    let Some(url) = settings.text(section, &setting(controller, "CurrentURL")) else {
        if ours_app {
            forget_ours();
            // The person's own gets what a newer version of ours has more.
            if let Some(whole) = std::fs::read_to_string(&own).ok().and_then(|kept| whole_binding(&kept, ours, presses)) {
                let _ = std::fs::write(&own, whole);
            }
        }
        let _ = std::fs::write(&done, "");
        return;
    };
    let saved = saved_binding_file(&url, runtime).and_then(|file| std::fs::read_to_string(file).ok());
    let Some(saved) = saved else {
        // Only a file that is gone is let go (the default applies); one unreadable for now (a Workshop item not downloaded
        // yet, a drive not there, a file in use, an address of another kind) stays the person's choice (OVERLAY-3).
        let autosave = settings.text(section, &setting(controller, "AutosaveURL"));
        match unreadable_binding(&url, autosave.as_deref(), |p| std::fs::exists(p).ok()) {
            Unreadable::Gone { autosave_too } => {
                super::super::vr_log::line(&format!("bindings: SteamVR's saved binding for {controller} is a file that is gone: the default one applies")); // i18n: not shown (a log's line)
                settings.remove(section, &setting(controller, "CurrentURL"));
                if autosave_too {
                    settings.remove(section, &setting(controller, "AutosaveURL"));
                }
            }
            Unreadable::Kept(why) => super::super::vr_log::line(&format!("bindings: SteamVR's saved binding for {controller} cannot be read now ({why}): left as it is")), // i18n: not shown (a log's line)
        }
        return;
    };
    let completed = whole_binding(&saved, ours, presses);
    if nothing_chosen(completed.as_deref().unwrap_or(&saved), ours) {
        settings.remove(section, &setting(controller, "CurrentURL"));
        if ours_app {
            let _ = std::fs::remove_file(&own);
        }
        forget_ours();
        let _ = std::fs::write(&done, "");
        log_info!("SteamVR's saved binding for {controller} was a copy of this application's own: the default one applies", controller = controller); // i18n: not shown (a log's line)
        return;
    }
    if completed.is_none() && !in_our_folder(dir, &url) {
        let _ = std::fs::write(&done, "");
        return;
    }
    let whole = completed.unwrap_or(saved);
    if ours_app {
        if std::fs::write(&own, named_yours(whole)).is_err() {
            return;
        }
        settings.remove(section, &setting(controller, "CurrentURL"));
        forget_ours();
        log_info!("SteamVR's saved binding for {controller} lacked some of this application's actions: it is completed, and is this controller's default now", controller = controller); // i18n: not shown (a log's line)
    } else {
        // Not this application to SteamVR: its page shows none of ours for it, so the address is all there is.
        let file = dir.join(format!("merged_bindings_{other}{controller}.json"));
        if std::fs::write(&file, whole).is_err() {
            return;
        }
        let url = format!("file:///{}", file.to_string_lossy().replace('\\', "/"));
        settings.set_text(section, &setting(controller, "CurrentURL"), &url);
        settings.set_text(section, &setting(controller, "AutosaveURL"), &url);
    }
    let _ = std::fs::write(&done, "");
}

/// A person's binding says so on SteamVR's page, where it stands under the application's own name.
fn named_yours(binding: String) -> String {
    let Ok(mut value) = serde_json::from_str::<Value>(&binding) else { return binding };
    if value["name"].as_str().is_none_or(|name| name == "Orbiters") {
        value["name"] = "Orbiters (your buttons)".into(); // i18n: not shown (SteamVR's page, whose bindings have one name)
    }
    serde_json::to_string_pretty(&value).unwrap_or(binding)
}

/// Actions added to a set after people's bindings were saved: each set is only ever added whole, so these were in none of them.
const LATER: [&str; 4] = ["/actions/menu/in/pull_left", "/actions/menu/in/pull_right", "/actions/orbit_block/in/pull_left", "/actions/orbit_block/in/pull_right"];

/// The space was dragged by two presses of an action of its own (batch 1233) bound to each grip. The press is a setting now: the
/// grip's goes, and one bound to anything else still drags, held. True when it changed.
fn without_old_drags(binding: &mut Value) -> bool {
    let Some(sources) = binding["bindings"].get_mut("/actions/space").and_then(|s| s["sources"].as_array_mut()) else { return false };
    let mut changed = false;
    for source in sources.iter_mut() {
        let grip = source["path"].as_str().is_some_and(|p| p.ends_with("/input/grip"));
        let Some(inputs) = source["inputs"].as_object_mut() else { continue };
        let was = |to: &Value| to["output"].as_str().and_then(|o| o.strip_prefix("/actions/space/in/drag_twice_")).map(str::to_owned);
        let before = inputs.len();
        inputs.retain(|_, to| !grip || was(to).is_none());
        changed |= inputs.len() != before;
        for to in inputs.values_mut() {
            if let Some(hand) = was(to) {
                to["output"] = format!("/actions/space/in/drag_{hand}").into();
                changed = true;
            }
        }
    }
    if changed {
        sources.retain(|source| source["inputs"].as_object().is_none_or(|i| !i.is_empty()));
    }
    changed
}

/// `saved` with everything of `ours` it cannot have known ([`merged_binding`], [`LATER`]): `None` when nothing changes.
fn whole_binding(saved: &str, ours: &str, presses: bool) -> Option<String> {
    let merged = merged_binding(saved, ours, presses);
    let mut value: Value = serde_json::from_str(merged.as_deref().unwrap_or(saved)).ok()?;
    let ours: Value = serde_json::from_str(ours).ok()?;
    let mut added = without_old_drags(&mut value);
    for output in LATER {
        let set = output.split("/in/").next()?;
        let Some(theirs) = value["bindings"].get_mut(set).and_then(|s| s["sources"].as_array_mut()) else { continue };
        if theirs.iter().any(|source| outputs(source).any(|(_, o)| o == output)) {
            continue;
        }
        for source in ours["bindings"][set]["sources"].as_array().into_iter().flatten() {
            let Some((input, _)) = outputs(source).find(|(_, o)| *o == output) else { continue };
            let like = theirs.iter_mut().find(|t| t["path"] == source["path"] && t["mode"] == source["mode"] && t["inputs"].is_object());
            match like {
                Some(like) => like["inputs"][input] = source["inputs"][input].clone(),
                None => theirs.push(serde_json::json!({ "path": source["path"], "mode": source["mode"], "inputs": { input: source["inputs"][input] } })),
            }
            added = true;
        }
    }
    if added { serde_json::to_string_pretty(&value).ok() } else { merged }
}

/// A source's inputs and the action each goes to.
fn outputs(source: &Value) -> impl Iterator<Item = (&str, &str)> {
    source["inputs"].as_object().into_iter().flatten().filter_map(|(input, to)| Some((input.as_str(), to["output"].as_str()?)))
}

fn empty(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
        Value::String(s) => s.is_empty(),
        _ => false,
    }
}

/// Whether `saved` (completed) binds what `ours` binds and nothing else: SteamVR's copy of our defaults, of this version or an older one. Anything moved,
/// added, taken away or tuned is a person's choice. Actions that are gone bind nothing.
fn nothing_chosen(saved: &str, ours: &str) -> bool {
    let (Ok(saved), Ok(ours), Ok(actions)) = (serde_json::from_str::<Value>(saved), serde_json::from_str::<Value>(ours), serde_json::from_str::<Value>(ACTIONS)) else { return false };
    let known: BTreeSet<&str> = actions["actions"].as_array().into_iter().flatten().filter_map(|a| a["name"].as_str()).collect();
    let (Some(theirs), Some(defaults)) = (saved["bindings"].as_object(), ours["bindings"].as_object()) else { return false };
    if !["simulated_actions", "alias_info", "options"].iter().all(|k| empty(&saved[*k])) {
        return false;
    }
    theirs.iter().all(|(set, theirs)| {
        let Some(default) = defaults.get(set) else { return true };
        let Some(all) = theirs.as_object() else { return false };
        if all.iter().any(|(k, v)| k != "sources" && k != "poses" && !empty(v) && *v != default[k.as_str()]) {
            return false;
        }
        let poses = |b: &Value| -> BTreeSet<(String, String)> {
            b["poses"].as_array().into_iter().flatten().map(|p| (p["path"].to_string().to_lowercase(), p["output"].to_string())).collect()
        };
        if poses(theirs) != poses(default) {
            return false;
        }
        let bound = |b: &Value| -> BTreeSet<(String, String, String, String)> {
            b["sources"].as_array().into_iter().flatten()
                .flat_map(|s| outputs(s).map(|(input, to)| (s["path"].to_string().to_lowercase(), s["mode"].to_string(), input.to_owned(), to.to_owned())).collect::<Vec<_>>())
                .filter(|(_, _, _, to)| known.contains(to.as_str()))
                .collect()
        };
        let tuned = theirs["sources"].as_array().into_iter().flatten().any(|s| !empty(&s["parameters"]) && outputs(s).next().is_some());
        let (theirs, default) = (bound(theirs), bound(default));
        !tuned && theirs.is_subset(&default) && default.iter().all(|(_, _, _, to)| theirs.iter().any(|(_, _, _, t)| t == to))
    })
}

#[cfg(test)]
#[path = "saved_tests.rs"]
mod tests;
