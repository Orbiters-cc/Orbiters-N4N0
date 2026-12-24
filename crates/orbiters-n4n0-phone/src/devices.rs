//! My devices as the phone apps see it: the shared phone core's `devices` behind the phone's own key store
//! ([`crate::keys`]) and notifications, and its view flat and in words ([`DevicesView`]).

use crate::bridge::Device;
use orbiters_core::keystore::KeyStore;
use orbiters_n4n0_mobile::devices::{self as core, platform_name, Host, Notice, State, View};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// What the shared core asks of the phone for My devices.
pub struct PhoneHost {
    pub device: Arc<dyn Device>,
    pub dir: PathBuf,
    cache: PathBuf,
    documents: PathBuf,
    store: Arc<dyn KeyStore>,
}

impl PhoneHost {
    pub fn new(device: Arc<dyn Device>, store: Arc<dyn KeyStore>, files: &Path, cache: &Path) -> Self {
        let documents = PathBuf::from(device.documents_dir());
        Self { device, dir: files.join("devices"), cache: cache.to_path_buf(), documents, store }
    }
}

impl Host for PhoneHost {
    fn store(&self) -> Result<Arc<dyn KeyStore>, String> {
        Ok(self.store.clone())
    }

    fn dir(&self) -> PathBuf {
        self.dir.clone()
    }

    fn phone_name(&self) -> String {
        self.device.device_name()
    }

    fn platform(&self) -> &'static str {
        if cfg!(target_os = "android") {
            "android"
        } else {
            "ios"
        }
    }

    fn changed(&self) {
        self.device.changed();
    }

    fn notify(&self, notice: Notice) {
        self.device.notify(notice.id, notice.title, notice.body);
    }

    fn withdraw(&self, id: &str) {
        self.device.withdraw(id.to_string());
    }

    fn metered(&self) -> bool {
        self.device.metered()
    }

    /// Looking by multicast takes Apple's entitlement on an iPhone (`com.apple.developer.networking.multicast`), which this
    /// app does not have: there the other devices are found through their addresses in the mailbox. The Simulator uses
    /// the Mac's network, where it works; Android needs only the service's multicast lock.
    fn lan_discovery(&self) -> bool {
        cfg!(target_abi = "sim") || cfg!(not(target_os = "ios"))
    }

    /// The list, thumbnails and what was opened go in the app's cache (the system may empty it); what the person keeps goes in
    /// the folder the person sees of the app's.
    fn media_dirs(&self) -> (PathBuf, PathBuf) {
        (self.cache.join("my-devices"), self.documents.clone())
    }

    fn media_changed(&self) {
        self.device.media_changed();
    }
}

// ---- The view ---------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DevicesState {
    Off,
    Absent,
    SignedOut,
    Connecting,
    /// Signed in, and not one of the devices yet: one of them adds this phone by itself.
    Joining,
    Member,
    Removed,
    Mismatch,
    Replaced,
    Unavailable,
    Cloned,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DeviceRow {
    pub id: String,
    pub name: String,
    /// "Windows", "macOS", "iPhone"…
    pub platform: String,
    /// `windows`, `macos`, `linux`, `ios`, `android`: which picture stands for it.
    pub platform_id: String,
    /// How the direct link reaches it, in words; none while the link does not run.
    pub link: Option<String>,
    pub direct: bool,
}

/// An invite or a request another device received.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct InviteItem {
    pub id: String,
    pub request: bool,
    /// "Mira Vale invites you".
    pub title: String,
    /// The world and the message.
    pub detail: String,
    /// "5 min ago".
    pub when: String,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct AlertItem {
    pub source: String,
    pub name: String,
    /// "When they come online", "Every time they are on Join me".
    pub line: String,
}

/// Everything the interface shows of My devices.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DevicesView {
    pub state: DevicesState,
    /// Why, when it is unavailable.
    pub state_detail: Option<String>,
    /// Whether the app shows My devices at all: only when Orbiters offers it to the account.
    pub shown: bool,
    pub on: bool,
    /// One line for Settings ("Off", "This phone and 2 others").
    pub line: String,
    pub this_name: String,
    pub this_short_id: String,
    pub devices: Vec<DeviceRow>,
    pub not_synced: u32,
    pub busy: bool,
    pub trouble_id: u64,
    pub trouble: Option<String>,
    pub invites: Vec<InviteItem>,
    pub alerts: Vec<AlertItem>,
    pub put_away: u32,
    pub link_line: Option<String>,
    /// The computers' photos and videos may use mobile data.
    pub mobile_data: bool,
}

fn short(id: &str) -> String {
    id.chars().take(6).collect()
}

/// "5 min ago", from Unix milliseconds.
pub fn ago(at_ms: i64, now_ms: i64) -> String {
    let secs = (now_ms - at_ms) / 1000;
    match secs {
        i64::MIN..=59 => "Just now".into(),
        60..=3599 => format!("{} min ago", secs / 60),
        3600..=86_399 => format!("{} h ago", secs / 3600),
        86_400..=172_799 => "Yesterday".into(),
        _ => format!("{} days ago", secs / 86_400),
    }
}

fn line(v: &View) -> String {
    match &v.state {
        State::Off => "Off".into(),
        State::Absent => "Not available for this account".into(),
        State::SignedOut => "Sign in to Orbiters first".into(),
        State::Connecting => "Asking Orbiters…".into(),
        State::Joining => "Joining your devices…".into(),
        State::Member => match v.devices.len() {
            0 => "This phone only".into(),
            1 => "This phone and 1 other".into(),
            n => format!("This phone and {n} others"),
        },
        State::Removed => "Removed from your devices".into(),
        State::Mismatch | State::Replaced => "Stopped".into(),
        State::Unavailable(_) => "Not reachable right now".into(),
        State::Cloned => "Another copy of this phone is in use".into(),
    }
}

/// The view of `v`, at `now_ms` (Unix milliseconds).
pub fn view(v: &View, now_ms: u64) -> DevicesView {
    let state = match &v.state {
        State::Off => DevicesState::Off,
        State::Absent => DevicesState::Absent,
        State::SignedOut => DevicesState::SignedOut,
        State::Connecting => DevicesState::Connecting,
        State::Joining => DevicesState::Joining,
        State::Member => DevicesState::Member,
        State::Removed => DevicesState::Removed,
        State::Mismatch => DevicesState::Mismatch,
        State::Replaced => DevicesState::Replaced,
        State::Unavailable(_) => DevicesState::Unavailable,
        State::Cloned => DevicesState::Cloned,
    };
    DevicesView {
        state,
        state_detail: match &v.state {
            State::Unavailable(why) => Some(why.clone()),
            _ => None,
        },
        shown: v.offered == Some(true),
        on: v.on,
        line: line(v),
        this_name: v.this_name.clone(),
        this_short_id: short(&v.this_id),
        devices: v
            .devices
            .iter()
            .map(|d| DeviceRow { id: d.id.clone(), name: d.name.clone(), platform: platform_name(&d.platform).to_string(), platform_id: d.platform.clone(), link: d.link.clone(), direct: d.direct })
            .collect(),
        not_synced: v.not_synced as u32,
        busy: v.busy,
        trouble_id: v.trouble.as_ref().map(|t| t.0).unwrap_or(0),
        trouble: v.trouble.as_ref().map(|t| t.1.clone()),
        invites: v
            .invites
            .iter()
            .map(|i| {
                let mut detail = if i.request { String::new() } else { i.world.clone() };
                if !i.message.is_empty() {
                    if !detail.is_empty() {
                        detail.push_str(" · ");
                    }
                    detail.push_str(&format!("“{}”", i.message));
                }
                InviteItem { id: i.id.clone(), request: i.request, title: if i.request { format!("{} asks for an invite", i.from) } else { format!("{} invites you", i.from) }, detail, when: ago(i.received_at, now_ms as i64) }
            })
            .collect(),
        alerts: v.alerts.iter().map(|a| AlertItem { source: a.source.clone(), name: a.name.clone(), line: if a.every { format!("Every time {} {}", a.name, a.when) } else { format!("When {} {}", a.name, a.when) } }).collect(),
        put_away: v.put_away as u32,
        link_line: v.link_line.clone(),
        mobile_data: v.mobile_data,
    }
}

/// The computer an Android emulator runs on, as the emulator sees it.
const EMULATOR_HOST: &str = "http://10.0.2.2:";

/// A developer's identity for My devices (debug launches only: a simulator or emulator against a test server on the computer it runs on): only a
/// server on this machine, never one of Orbiters' environments.
pub fn developer_identity(api: &str, env: &str, member: u64, token: &str) -> Option<core::Identity> {
    let origin = orbiters_core::origin::of(api)?;
    let local = origin.starts_with("http://127.0.0.1:") || origin.starts_with("http://localhost:") || (cfg!(any(test, target_os = "android")) && origin.starts_with(EMULATOR_HOST));
    let token = token.trim();
    (local && !token.is_empty() && !env.trim().is_empty()).then(|| core::Identity { api: api.trim_end_matches('/').to_string(), env: env.trim().to_string(), member, token: token.to_string() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_n4n0_mobile::devices::{AlertRow, InviteRow, Shown};

    #[test]
    fn times_in_words() {
        assert_eq!(ago(1_000_000, 1_030_000), "Just now");
        assert_eq!(ago(0, 5 * 60_000), "5 min ago");
        assert_eq!(ago(0, 3 * 3_600_000), "3 h ago");
        assert_eq!(ago(0, 30 * 3_600_000), "Yesterday");
        assert_eq!(ago(0, 5 * 86_400_000), "5 days ago");
    }

    #[test]
    fn off_and_not_offered_is_not_shown() {
        let v = view(&View::default(), 0);
        assert_eq!((v.state, v.shown, v.on, v.line.as_str()), (DevicesState::Off, false, false, "Off"));
        let v = view(&View { offered: Some(true), ..Default::default() }, 0);
        assert!(v.shown && !v.on);
        // The offer withdrawn: nothing of it shows.
        let v = view(&View { offered: Some(false), on: true, state: State::Absent, ..Default::default() }, 0);
        assert!(!v.shown);
    }

    #[test]
    fn a_member_s_view_in_words() {
        let core = View {
            state: State::Member,
            offered: Some(true),
            on: true,
            this_id: "abcdefghijkl".into(),
            this_name: "Ada's iPhone".into(),
            devices: vec![Shown { id: "d1".into(), name: "Desk".into(), platform: "windows".into(), link: Some("On your network".into()), direct: true }, Shown { id: "d2".into(), name: "Laptop".into(), platform: "macos".into(), link: None, direct: false }],
            invites: vec![
                InviteRow { id: "i1".into(), request: false, from: "Mira Vale".into(), world: "Test Lounge".into(), message: "come over".into(), received_at: 0 },
                InviteRow { id: "i2".into(), request: true, from: "Jun Okabe".into(), world: String::new(), message: String::new(), received_at: 0 },
            ],
            alerts: vec![AlertRow { source: "a".into(), name: "Jun Okabe".into(), when: "comes online".into(), every: true }],
            trouble: Some((3, "Try again.".into())),
            ..Default::default()
        };
        let v = view(&core, 5 * 60_000);
        assert_eq!(v.line, "This phone and 2 others");
        assert_eq!(v.this_short_id, "abcdef");
        assert_eq!((v.devices[0].platform.as_str(), v.devices[1].platform.as_str()), ("Windows", "macOS"));
        assert_eq!((v.invites[0].title.as_str(), v.invites[0].detail.as_str(), v.invites[0].when.as_str()), ("Mira Vale invites you", "Test Lounge · “come over”", "5 min ago"));
        assert_eq!((v.invites[1].title.as_str(), v.invites[1].detail.as_str()), ("Jun Okabe asks for an invite", ""));
        assert_eq!(v.alerts[0].line, "Every time Jun Okabe comes online");
        assert_eq!((v.trouble_id, v.trouble.as_deref()), (3, Some("Try again.")));
        assert_eq!(view(&View { state: State::Joining, ..Default::default() }, 0).line, "Joining your devices…");
    }

    #[test]
    fn a_developer_identity_is_only_a_server_on_this_machine() {
        assert!(developer_identity("http://127.0.0.1:4417", "development", 3, "t").is_some());
        assert!(developer_identity("http://localhost:4417/", "development", 3, "t").is_some());
        assert!(developer_identity("http://10.0.2.2:4417", "development", 3, "t").is_some());
        assert!(developer_identity("http://10.0.2.20:4417", "development", 3, "t").is_none());
        assert!(developer_identity("https://api.orbiters.cc/", "production", 3, "t").is_none());
        assert!(developer_identity("http://127.0.0.1.evil.example:80", "development", 3, "t").is_none());
        assert!(developer_identity("http://192.168.1.2:4417", "development", 3, "t").is_none());
        assert!(developer_identity("http://127.0.0.1:4417", "development", 3, "  ").is_none());
    }
}
