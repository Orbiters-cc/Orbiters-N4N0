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
use std::path::PathBuf;

/// A Unity open now does not see the switch turned from outside, and writes its own settings over it when it closes (Unity
/// 2022.3.22f1 on a Mac, tried 2026-12-24: a value written while it ran was never read, and gone after it quit; one written
/// with no Unity open was read by the next). There, every Unity is closed first. On Windows the settings are the registry's:
/// written while Unity runs, and a Unity that still refuses is opened again.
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
    match stand_in() {
        Some(file) => crate::write_json(&file, &development)?,
        None if unity_in_the_way() => anyhow::bail!("{}", tr("Unity is still open on a project, and would undo the change. Close every Unity, then try again.")),
        None => system::write(development).context(tr("Unity's Orbiters server could not be changed"))?,
    }
    anyhow::ensure!(current() == Some(server), "{}", tr("Unity's Orbiters server could not be changed"));
    Ok(())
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
}
