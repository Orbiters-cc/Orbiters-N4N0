//! The Orbiters server Unity's own Orbiters tools (Toolkit, My Avatar) talk to: their Production / Development switch, one
//! for every Unity project of the person on this computer (Unity's EditorPrefs, `MCB_DevEnvironment`). A setup request for
//! the other server is refused in Unity after the person accepted it, with nothing done (batch 1236), so it is looked at
//! before anything is asked, and turned on the person's press only. Each server has its own account file in the tools:
//! turning the switch signs nobody out and removes nothing.
//!
//! Where the app's folders were given (tests, a harness, a sandboxed service: `paths::roots`) the switch is a file of those
//! folders: the person's own is neither read nor written there.
use anyhow::Context;
use orbiters_core::account::Server;
use orbiters_i18n::tr;
use std::path::{Path, PathBuf};

/// Whether every Unity has to be closed before the switch is turned. A Unity that is open never sees it turned by another
/// program, on Windows and on a Mac alike (2022.3.22f1, made-up keys, 2026-12-24): not in its next frames, nor on Windows after a
/// domain reload; only a Unity started afterwards does. The difference is what an open Unity does to it: on a Mac it writes its
/// own settings over it as it quits, so all are closed first; on Windows (the registry) it leaves it, so the switch is turned at
/// the press and counts from the next start of each Unity ([`unseen_by`]).
pub const WITH_UNITY_CLOSED: bool = cfg!(target_os = "macos");

/// Unity is open on some project, where the switch needs it closed ([`WITH_UNITY_CLOSED`]).
fn unity_in_the_way() -> bool {
    WITH_UNITY_CLOSED && !crate::editor::running().is_empty()
}

fn stand_in() -> Option<PathBuf> {
    orbiters_core::paths::roots().map(|r| r.local_data.join("Unity/orbiters-server.json"))
}

/// The server Unity's tools are on. None: not known (a system whose Unity settings are not read here), and then nothing is
/// said of it.
pub fn current() -> Option<Server> {
    let development = match stand_in() {
        Some(file) => std::fs::read(file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(false),
        None => system::read()?,
    };
    Some(if development { Server::Development } else { Server::Production })
}

/// Unity's server when it is another one than `wanted`.
pub fn other_than(wanted: Server) -> Option<Server> {
    current().filter(|s| *s != wanted)
}

/// Turns Unity's tools to `server`, and reads the switch back.
pub fn switch(server: Server) -> anyhow::Result<()> {
    let development = server == Server::Development;
    let before = current();
    if before == Some(server) {
        return Ok(());
    }
    match stand_in() {
        Some(file) => crate::write_json(&file, &development)?,
        None if unity_in_the_way() => anyhow::bail!("{}", tr("Unity is still open on a project, and would undo the change. Close every Unity, then try again.")),
        None => system::write(development).context(tr("Unity's Orbiters server could not be changed"))?,
    }
    anyhow::ensure!(current() == Some(server), "{}", tr("Unity's Orbiters server could not be changed"));
    if let Some(from) = before {
        note(from);
    }
    Ok(())
}

/// One turn of the switch by this app: when (seconds since the epoch), and the server it was on.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
struct Turned {
    at: u64,
    development: bool,
}

fn turns_file() -> PathBuf {
    crate::data_dir().join("unity-server-turned.json")
}
fn turns() -> Vec<Turned> {
    std::fs::read(turns_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}
/// Kept across starts of this app: the Unity that has not seen the switch may outlive it. Not kept, that Unity refuses the
/// request itself, as before.
fn note(from: Server) {
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let mut all = turns();
    all.push(Turned { at, development: from == Server::Development });
    let old = all.len().saturating_sub(20);
    if let Err(e) = crate::write_json(&turns_file(), &&all[old..]) {
        eprintln!("the turn of Unity's server was not noted: {e:#}"); // i18n: not shown (the log)
    }
}

/// The server a Unity started at `started` has read, when the switch was turned since: the one it was on before the first turn after.
fn read_by(started: u64, turns: &[Turned]) -> Option<Server> {
    turns.iter().find(|t| t.at > started).map(|t| if t.development { Server::Development } else { Server::Production })
}

/// The Unity that has `project` open started before the switch was turned to `wanted`: it still uses the other server, and would
/// refuse a request for this one. (Turned in that Unity itself since, it does not: opened again all the same.)
pub fn unseen_by(project: &Path, wanted: Server) -> bool {
    let turns = turns();
    if turns.is_empty() {
        return false;
    }
    let editors = crate::editor::running();
    let started = crate::editor::of(&editors, project, false).and_then(|e| crate::editor::started(e.pid));
    started.and_then(|at| read_by(at, &turns)).is_some_and(|server| server != wanted)
}

/// The first Toolkit whose own question in Unity turns the switch ("Switch and add"): what an open Unity can do and nobody
/// outside it (contracts, `Docs/project-setup.md`).
pub const TOOLKIT_SWITCHES: &str = "0.5.32";

/// `UserSettings/Orbiters/toolkit.json`: the Toolkit an editor has loaded, written at each of its loads by Toolkit 0.5.33 and
/// later (never among the setup requests: an older Toolkit takes any JSON there for one).
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Loaded {
    schema: u32,
    version: String,
    pid: u32,
    started_utc: String,
}

/// The version the editor `pid`, a process started at `started` (seconds since the epoch), says it has loaded. None when `record`
/// is not that editor's: another process, one before it that had its number, another schema, or not readable.
fn loaded_by(record: &[u8], pid: u32, started: u64) -> Option<String> {
    let said: Loaded = serde_json::from_slice(record.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(record)).ok()?;
    let at = time::OffsetDateTime::parse(&said.started_utc, &time::format_description::well_known::Rfc3339).ok()?.unix_timestamp();
    // (The system's start of a process and Unity's own clock differ by a moment.)
    (said.schema == 1 && said.pid == pid && at + 2 >= started as i64).then_some(said.version)
}

fn record_of(project: &Path) -> Option<Vec<u8>> {
    std::fs::read(project.join("UserSettings/Orbiters/toolkit.json")).ok()
}

/// An editor whose Toolkit refused a request the old way although a newer one is on disk, and what the project said of it then.
struct OldTools {
    project: PathBuf,
    pid: u32,
    record: Option<Vec<u8>>,
}
static OLD_TOOLS: std::sync::Mutex<Vec<OldTools>> = std::sync::Mutex::new(Vec::new());

/// The Unity `pid` of `project` still runs a Toolkit that does not turn the switch, whatever is installed.
pub fn note_old_tools(project: &Path, pid: u32) {
    let mut old = OLD_TOOLS.lock().unwrap_or_else(|e| e.into_inner());
    old.retain(|o| o.project != project);
    old.push(OldTools { project: project.into(), pid, record: record_of(project) });
}

/// Whether the Unity open on `project` turns the switch itself when a request needs it: by the Toolkit it says it has loaded, else
/// by the one installed. One that turns out older refuses, and is noted ([`note_old_tools`]).
pub fn switches_itself(project: &Path) -> bool {
    let editors = crate::editor::running();
    let editor = crate::editor::of(&editors, project, false).map(|e| (e.pid, crate::editor::started(e.pid)));
    switches_in(project, editor)
}

/// [`switches_itself`] for the editor open on `project`: its process, and when that started.
fn switches_in(project: &Path, editor: Option<(u32, Option<u64>)>) -> bool {
    let new_enough = |v: String| crate::photoshoot::lifecycle::version_at_least(&v, TOOLKIT_SWITCHES);
    let record = record_of(project);
    let loaded = editor.and_then(|(pid, started)| loaded_by(record.as_deref()?, pid, started?));
    if let Some(old) = OLD_TOOLS.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|o| o.project == project) {
        // Until another editor is open on it, or this one loaded its tools again and says which.
        let same = editor.is_none_or(|(pid, _)| pid == old.pid);
        if same && (loaded.is_none() || record == old.record) {
            return false;
        }
    }
    loaded.or_else(|| crate::photoshoot::lifecycle::toolkit_version(project)).is_some_and(new_enough)
}

/// The server whose API is `api`, as a result names it.
pub fn of_api(api: &str) -> Option<Server> {
    let same = |a: &str| a.trim().trim_end_matches('/').to_lowercase();
    [Server::Production, Server::Development].into_iter().find(|s| same(s.api()) == same(api))
}

/// The server Toolkit names as Unity's own when it refuses a request made for the other one: its answer's text, the only sign
/// of it in the versions people have (0.5: "Orbiters - N4N0 uses the production server but Unity's Orbiters tools use the
/// development one: …").
pub fn said_unity_server(message: &str) -> Option<Server> {
    let (ours, unity) = message.split_once("Orbiters tools use")?;
    let word = |text: &str| match (text.find("production"), text.find("development")) {
        (Some(p), Some(d)) => Some(if p < d { Server::Production } else { Server::Development }),
        (Some(_), None) => Some(Server::Production),
        (None, Some(_)) => Some(Server::Development),
        _ => None,
    };
    let (ours, unity) = (word(ours)?, word(unity)?);
    (ours != unity).then_some(unity)
}

#[cfg(windows)]
mod system {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_SET_VALUE};
    const KEY: &str = r"Software\Unity Technologies\Unity Editor 5.x";
    /// `MCB_DevEnvironment` as Unity names its values (`orbiters_core::account` has the hash and its test).
    const VALUE: &str = "MCB_DevEnvironment_h3740056980";

    pub fn read() -> Option<bool> {
        let key = winreg::RegKey::predef(HKEY_CURRENT_USER).open_subkey(KEY);
        // Never set: production.
        Some(key.and_then(|k| k.get_value::<u32, _>(VALUE)).unwrap_or(0) != 0)
    }
    pub fn write(development: bool) -> anyhow::Result<()> {
        let hkcu = winreg::RegKey::predef(HKEY_CURRENT_USER);
        let key = hkcu.open_subkey_with_flags(KEY, KEY_SET_VALUE).or_else(|_| hkcu.create_subkey(KEY).map(|(k, _)| k))?;
        key.set_value(VALUE, &u32::from(development))?;
        Ok(())
    }
}

#[cfg(target_os = "macos")]
mod system {
    use objc2_core_foundation::{CFNumber, CFPreferencesAppSynchronize, CFPreferencesGetAppIntegerValue, CFPreferencesSetAppValue, CFString};
    const DOMAIN: &str = "com.unity3d.UnityEditor5.x";
    const VALUE: &str = "MCB_DevEnvironment";

    pub fn read() -> Option<bool> {
        Some(read_in(DOMAIN, VALUE))
    }
    pub fn write(development: bool) -> anyhow::Result<()> {
        write_in(DOMAIN, VALUE, development)
    }
    fn read_in(domain: &str, value: &str) -> bool {
        let (domain, value) = (CFString::from_str(domain), CFString::from_str(value));
        // What another process wrote since.
        CFPreferencesAppSynchronize(&domain);
        let mut there = 0;
        // SAFETY: both strings live through the call and `there` is a Boolean of ours.
        let on = unsafe { CFPreferencesGetAppIntegerValue(&value, &domain, &mut there) };
        // Never set: production.
        there != 0 && on != 0
    }
    fn write_in(domain: &str, value: &str, on: bool) -> anyhow::Result<()> {
        let (domain, value) = (CFString::from_str(domain), CFString::from_str(value));
        // Unity keeps its booleans as numbers.
        let on = CFNumber::new_i32(i32::from(on));
        // SAFETY: a number is a property list value; everything lives through the call.
        unsafe { CFPreferencesSetAppValue(&value, Some(&on), &domain) };
        anyhow::ensure!(CFPreferencesAppSynchronize(&domain), "CFPreferencesAppSynchronize");
        Ok(())
    }

    /// The Mac's own settings, in a domain of the test's: never Unity's.
    #[test]
    fn a_number_is_written_and_read_back() {
        let domain = format!("cc.orbiters.tests.unity-server-{}", std::process::id());
        assert!(!read_in(&domain, VALUE), "never set");
        write_in(&domain, VALUE, true).unwrap();
        assert!(read_in(&domain, VALUE));
        write_in(&domain, VALUE, false).unwrap();
        assert!(!read_in(&domain, VALUE));
        let _ = std::process::Command::new("/usr/bin/defaults").args(["delete", &domain]).output();
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod system {
    pub fn read() -> Option<bool> {
        None
    }
    pub fn write(_development: bool) -> anyhow::Result<()> {
        anyhow::bail!("not known on this system") // i18n: not shown (never reached: nothing is offered where the switch is not read)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The two refusals of Toolkit 0.5, as it writes them, and what is not one.
    #[test]
    fn toolkits_refusal_names_unitys_server() {
        let production = "Orbiters - N4N0 uses the production server but Unity's Orbiters tools use the development one: switch them to production (Orbiters settings) and ask again.";
        let development = "Orbiters - N4N0 uses the development server but Unity's Orbiters tools use production: switch them to development (Orbiters settings) and ask again.";
        assert_eq!(said_unity_server(production), Some(Server::Development));
        assert_eq!(said_unity_server(development), Some(Server::Production));
        assert_eq!(said_unity_server("The avatar's scene has unsaved changes: save it in Unity, then try again."), None);
    }

    #[test]
    fn the_switch_is_turned_and_read_back_in_the_tests_own_folder() {
        assert!(stand_in().unwrap().starts_with(&orbiters_core::paths::roots().unwrap().local_data), "never the person's Unity");
        switch(Server::Development).unwrap();
        assert_eq!((current(), other_than(Server::Production), other_than(Server::Development)), (Some(Server::Development), Some(Server::Development), None));
        switch(Server::Production).unwrap();
        assert_eq!(other_than(Server::Production), None);
    }

    #[test]
    fn the_toolkit_installed_says_whether_unity_turns_the_switch() {
        let project = tempfile::tempdir().unwrap();
        let p = project.path();
        assert!(!switches_itself(p), "none");
        let toolkit = p.join("Packages/orbiters.toolkit");
        std::fs::create_dir_all(&toolkit).unwrap();
        for (package, yes) in [(r#"{"version":"0.5.31"}"#, false), (r#"{"version":"0.5.32-beta.1"}"#, false), ("{ half", false), (r#"{"version":"new"}"#, false), (r#"{"version":"0.5.32"}"#, true), (r#"{"version":"0.6.0"}"#, true)] {
            std::fs::write(toolkit.join("package.json"), package).unwrap();
            assert_eq!(switches_itself(p), yes, "{package}");
        }
        // It refused the old way: installed, not loaded.
        note_old_tools(p, 10);
        assert!(!switches_itself(p));
        assert_eq!(of_api("https://api.orbiters.cc"), Some(Server::Production));
        assert_eq!((of_api(Server::Development.api()), of_api("https://example.com")), (Some(Server::Development), None));
    }

    /// What the open Unity says it has loaded decides, when it is that Unity's word; else what is installed, as before.
    #[test]
    fn the_toolkit_an_open_unity_has_loaded_decides_over_the_one_installed() {
        const STARTED: u64 = 1_798_099_200; // 2026-12-24T08:00:00Z
        let temp = tempfile::tempdir().unwrap();
        let p = temp.path();
        let toolkit = p.join("Packages/orbiters.toolkit");
        std::fs::create_dir_all(&toolkit).unwrap();
        let install = |v: &str| std::fs::write(toolkit.join("package.json"), format!(r#"{{"version":"{v}"}}"#)).unwrap();
        let file = p.join("UserSettings/Orbiters/toolkit.json");
        std::fs::create_dir_all(p.join("UserSettings/Orbiters/SetupRequests")).unwrap();
        let say = |schema: u32, version: &str, pid: u32, at: &str| {
            std::fs::write(&file, serde_json::json!({"schema": schema, "version": version, "pid": pid, "startedUtc": at}).to_string()).unwrap()
        };
        let unity = Some((10, Some(STARTED)));
        let after = "2026-12-24T08:00:30.1234567Z";

        install("0.5.33");
        say(1, "0.5.31", 10, after);
        assert!(!switches_in(p, unity), "installed, not loaded: closed and opened again at once");
        install("0.5.31");
        say(1, "0.5.33", 10, after);
        assert!(switches_in(p, unity), "loaded, whatever is on disk by now");
        say(1, "0.5.33", 10, "2026-12-24T07:59:59Z");
        assert!(switches_in(p, unity), "the two clocks a moment apart");

        // Not that Unity's word, either way: by what is installed.
        for (installed, said, yes) in [("0.5.32", "0.5.31", true), ("0.5.31", "0.5.33", false)] {
            install(installed);
            let same = |why: &str, editor| assert_eq!(switches_in(p, editor), yes, "{installed}: {why}");
            say(1, said, 11, after);
            same("another process", unity);
            say(1, said, 10, "2026-12-24T07:00:00Z");
            same("a process before it that had its number", unity);
            say(2, said, 10, after);
            same("another schema", unity);
            say(1, said, 10, "this morning");
            same("no time", unity);
            say(1, said, 10, after);
            same("the start of the process not known", Some((10, None)));
            same("no Unity", None);
            std::fs::write(&file, "{ half").unwrap();
            same("not readable", unity);
            // Among the requests it is nobody's word.
            say(1, said, 10, after);
            std::fs::rename(&file, p.join("UserSettings/Orbiters/SetupRequests/toolkit.json")).unwrap();
            same("missing", unity);
        }

        // Refused the old way all the same: not asked again, until it loaded its tools again.
        install("0.5.33");
        say(1, "0.5.33", 10, after);
        note_old_tools(p, 10);
        assert!(!switches_in(p, unity));
        say(1, "0.5.33", 10, "2026-12-24T08:10:00Z");
        assert!(switches_in(p, unity), "loaded since");
        std::fs::remove_file(&file).unwrap();
        assert!(!switches_in(p, unity) && switches_in(p, Some((12, Some(STARTED)))), "another Unity");
    }

    #[test]
    fn an_open_unity_is_on_the_server_it_started_with() {
        let turn = |at, development| Turned { at, development };
        assert_eq!(read_by(100, &[]), None, "never turned: what the switch says");
        let once = [turn(200, true)];
        assert_eq!(read_by(100, &once), Some(Server::Development), "started before");
        assert_eq!((read_by(200, &once), read_by(300, &once)), (None, None), "started after");
        // Turned and turned back: one that started before the first never left its server.
        let twice = [turn(200, true), turn(300, false)];
        assert_eq!((read_by(100, &twice), read_by(250, &twice), read_by(301, &twice)), (Some(Server::Development), Some(Server::Production), None));
    }
}
