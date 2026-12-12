//! The system's own notifications (batch 1130 K: a friend alert reaches the person with the window closed): on Windows a
//! toast under the app's own name, an AppUserModelID registered for this user as unpackaged apps register theirs
//! (`HKCU\Software\Classes\AppUserModelId\<id>`, its name and icon: no shortcut, no package). Where the system gives none
//! to this app yet (`orbiters_core::here::Here::system_notifications`), nothing is shown here and the caller says so. A Mac
//! shows them in its Notification Center (AppleScript's `display notification`), Linux through `notify-send` where it is
//! installed (batch 1201 C); a failure there falls back to the window's own notice, as everywhere.
//! Tests never reach the system: what would be shown is kept for them to read.

/// This app's id for Windows' notifications.
pub const APP_ID: &str = "Orbiters.N4N0";

/// Whether this system shows them.
pub fn here() -> bool {
    orbiters_core::here::HERE.system_notifications
}

#[cfg(test)]
static SHOWN: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());

/// What tests would have had shown, taken.
#[cfg(test)]
pub fn take_shown() -> Vec<(String, String)> {
    std::mem::take(&mut *SHOWN.lock().unwrap())
}

/// `title` over `body`, as a notification of the system's.
pub fn show(title: &str, body: &str) -> Result<(), String> {
    #[cfg(test)]
    {
        SHOWN.lock().unwrap().push((title.to_string(), body.to_string()));
        Ok(())
    }
    #[cfg(all(windows, not(test)))]
    {
        win::show(title, body)
    }
    // macOS: Notification Center through AppleScript's `display notification` (batch 1201 C), the words passed as arguments, never inside the script.
    #[cfg(all(target_os = "macos", not(test)))]
    {
        let script = ["on run argv", "display notification (item 2 of argv) with title (item 1 of argv)", "end run"]; // i18n: not shown (a script)
        let mut command = std::process::Command::new("osascript");
        for line in script {
            command.arg("-e").arg(line);
        }
        let status = command.arg("--").arg(title).arg(body).status().map_err(|e| e.to_string())?;
        if status.success() { Ok(()) } else { Err(format!("osascript ended with {status}")) } // i18n: not shown (the log)
    }
    // Linux: the desktop's notifications through `notify-send` (libnotify), where it is installed; else the window's.
    #[cfg(all(target_os = "linux", not(test)))]
    {
        let status = std::process::Command::new("notify-send").arg("--app-name=Orbiters - N4N0").arg("--").arg(title).arg(body).status().map_err(|e| e.to_string())?; // i18n: not shown (a command)
        if status.success() { Ok(()) } else { Err(format!("notify-send ended with {status}")) } // i18n: not shown (the log)
    }
    #[cfg(all(not(any(windows, target_os = "macos", target_os = "linux")), not(test)))]
    {
        let _ = (title, body);
        Err("This system shows no notifications of Orbiters - N4N0 yet.".into()) // i18n: not shown (the log)
    }
}

/// `text` inside an XML element.
#[cfg_attr(not(windows), allow(dead_code))]
fn escaped(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .map(|c| match c {
            '&' => "&amp;".to_string(),
            '<' => "&lt;".to_string(),
            '>' => "&gt;".to_string(),
            '"' => "&quot;".to_string(),
            '\'' => "&apos;".to_string(),
            c => c.to_string(),
        })
        .collect()
}

/// The toast's XML: its title, its line.
#[cfg_attr(not(windows), allow(dead_code))]
fn toast_xml(title: &str, body: &str) -> String {
    format!(r#"<toast><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text></binding></visual></toast>"#, escaped(title), escaped(body))
}

#[cfg(all(windows, not(test)))]
mod win {
    use super::APP_ID;
    use windows::core::HSTRING;
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
    use windows::Win32::System::Registry::{RegCloseKey, RegCreateKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ};

    /// The app's id, with its name and icon, for this user: once a run (what a toast shows above its words).
    fn register() {
        static DONE: std::sync::Once = std::sync::Once::new();
        DONE.call_once(|| {
            let icon = icon_file();
            let key = format!(r"Software\Classes\AppUserModelId\{APP_ID}");
            let mut hkey = HKEY::default();
            let opened = unsafe { RegCreateKeyExW(HKEY_CURRENT_USER, &HSTRING::from(key), None, windows::core::PCWSTR::null(), REG_OPTION_NON_VOLATILE, KEY_SET_VALUE, None, &mut hkey, None) };
            if opened.is_err() {
                orbiters_core::log_warn!("notifications: the app's name could not be registered ({opened:?})", opened = opened); // i18n: not shown (the log)
                return;
            }
            let set = |name: &str, value: &str| {
                let wide: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
                let bytes = unsafe { std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2) };
                unsafe { RegSetValueExW(hkey, &HSTRING::from(name), None, REG_SZ, Some(bytes)) }
            };
            let _ = set("DisplayName", "Orbiters - N4N0");
            if let Some(icon) = icon {
                let _ = set("IconUri", &icon.to_string_lossy());
            }
            let _ = unsafe { RegCloseKey(hkey) };
        });
    }

    /// The app's mark as a picture file, for the toast (written once beside the settings).
    fn icon_file() -> Option<std::path::PathBuf> {
        let path = orbiters_core::paths::config_dir().join("notification-icon.png");
        let icon: &[u8] = include_bytes!("../assets/128x128@2x.png");
        // Written again when the app's icon changed (batch 1213: an older copy kept the icon of before).
        if std::fs::read(&path).is_ok_and(|kept| kept == icon) {
            return Some(path);
        }
        std::fs::write(&path, icon).ok()?;
        Some(path)
    }

    pub fn show(title: &str, body: &str) -> Result<(), String> {
        register();
        let shown = || -> windows::core::Result<()> {
            let doc = XmlDocument::new()?;
            doc.LoadXml(&HSTRING::from(super::toast_xml(title, body)))?;
            let toast = ToastNotification::CreateToastNotification(&doc)?;
            ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_ID))?.Show(&toast)
        };
        shown().map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_toast_says_its_words_as_text_only() {
        let xml = toast_xml("Kira <3 & co", "is in blue \"now\"");
        assert!(xml.contains("<text>Kira &lt;3 &amp; co</text>") && xml.contains("<text>is in blue &quot;now&quot;</text>"), "{xml}");
        assert!(!toast_xml("a\u{7}b", "").contains('\u{7}'));
        assert!(here() == cfg!(windows), "Windows shows them; macOS and Linux not yet");
    }
}
