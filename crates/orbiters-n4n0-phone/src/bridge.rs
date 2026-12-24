//! The core as Swift and Kotlin see it: [`start`] gives an [`N4n0`] to draw and press; [`Device`] is what the phone does
//! for it.

use crate::devices::{self, DevicesView, PhoneHost};
use crate::keys;
use crate::media::{self, MediaFilter, MediaItem, MediaStorage, MediaView};
use crate::view::{self, ViewState};
use orbiters_core::account::{self, CredentialStore, Server};
use orbiters_core::keystore::KeyStore;
use orbiters_core::locks::Locked as _;
use orbiters_core::osc::{Discovery, Sighting};
use orbiters_n4n0::status::StateAction;
use orbiters_n4n0_mobile::app::{AccountState, Action, Config, Core};
use orbiters_n4n0_mobile::devices::{self as my_devices, Devices};
use orbiters_n4n0_mobile::connection;
use orbiters_n4n0_mobile::phone::{Advertised, Phone};
use orbiters_n4n0_mobile::vrchat_service::{self, Health, Service};
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Once};
use time::OffsetDateTime;

/// What the iPhone app is to the shared core.
#[cfg(not(target_os = "android"))]
const CONFIG: Config = Config {
    service_name: "Orbiters - N4N0 iOS",
    client: "ios",
    prefs_file: "ios.json",
    // Multicast takes an entitlement on iOS, Bonjour does not: the system announces and browses.
    discovery: Discovery::Platform,
    // The app is suspended behind VRChat's back: back, it starts the services again where VRChat still sends.
    keep_ports: true,
};

/// What the Android app is to the shared core.
#[cfg(target_os = "android")]
const CONFIG: Config = Config {
    service_name: "Orbiters - N4N0 Android",
    client: "android",
    prefs_file: "android.json",
    // This process does mDNS itself (the service holds Wi-Fi's multicast lock).
    discovery: Discovery::Mdns,
    // The foreground service keeps the sockets: nothing to start again behind VRChat's back.
    keep_ports: false,
};

/// What only the phone's system can do. Calls come on any thread; none may block for long, the core's threads wait on them.
#[uniffi::export(with_foreign)]
pub trait Device: Send + Sync {
    /// The snapshot changed: ask for [`N4n0::view`] (on the main thread, at leisure; several may come as one).
    fn changed(&self);
    /// The photos and videos changed: ask for [`N4n0::media_view`], and again for the rows on screen when its `tick` is
    /// another one. Often while thumbnails come; several may come as one.
    fn media_changed(&self);
    fn open_url(&self, url: String) -> bool;
    fn copy_text(&self, text: String);
    /// The language and region (`fr-FR`).
    fn locale(&self) -> String;
    /// What the website calls this phone while it signs in.
    fn device_name(&self) -> String;
    /// Shows the sign-in page in a browser sheet over the app, so the app stays alive to hear the page's answer.
    fn open_sign_in(&self, url: String) -> bool;
    /// The sign-in ended: the sheet goes.
    fn close_sign_in(&self);
    /// iOS: Bonjour registers `_oscjson._tcp` on `query_port` and `_osc._udp` on `osc_port`, under `instance`.
    fn advertise(&self, instance: String, osc_port: u16, query_port: u16);
    fn stop_advertising(&self);
    /// iOS: Bonjour looks for `_oscjson._tcp`, what it finds coming to [`N4n0::vrchat_found`] and [`N4n0::vrchat_gone`].
    fn browse(&self, on: bool);
    /// Bytes sealed with this phone's own key (the Keychain's, the Android Keystore's), or none on failure.
    fn seal(&self, plain: Vec<u8>) -> Option<Vec<u8>>;
    /// The bytes, or none when they were not sealed by this phone (or were changed).
    fn unseal(&self, sealed: Vec<u8>) -> Option<Vec<u8>>;
    /// A line of the core's log.
    fn log(&self, line: String);
    /// A notification of the system, `id` its key (the same again replaces it).
    fn notify(&self, id: String, title: String, body: String);
    /// Takes the notification `id` away.
    fn withdraw(&self, id: String);
    /// The network costs the person money (cellular, a hotspot marked so).
    fn metered(&self) -> bool;
    /// The folder the person sees of the app's: where a photo or video they keep goes.
    fn documents_dir(&self) -> String;
    /// Android: whether the app runs without battery restrictions (none: cannot tell, or not Android).
    fn battery_unrestricted(&self) -> Option<bool>;
    /// Android: opens the battery optimisation settings.
    fn open_battery_settings(&self) -> bool;
    /// Android: ends the app, its service and its notification.
    fn quit(&self);
}

struct AppPhone(Arc<dyn Device>);

impl Phone for AppPhone {
    fn open_url(&self, url: &str) -> anyhow::Result<()> {
        anyhow::ensure!(self.0.open_url(url.to_string()), "No browser opened the page.");
        Ok(())
    }
    fn copy(&self, text: &str) -> anyhow::Result<()> {
        self.0.copy_text(text.to_string());
        Ok(())
    }
    fn locale(&self) -> String {
        self.0.locale()
    }
    fn device_name(&self) -> String {
        self.0.device_name()
    }
    fn open_sign_in(&self, url: &str) -> anyhow::Result<()> {
        anyhow::ensure!(self.0.open_sign_in(url.to_string()), "The sign-in page could not be shown.");
        Ok(())
    }
    fn close_sign_in(&self) {
        self.0.close_sign_in();
    }
    fn advertise(&self, services: Option<Advertised>) {
        match services {
            Some(s) => self.0.advertise(s.instance, s.osc_port, s.query_port),
            None => self.0.stop_advertising(),
        }
    }
    fn browse(&self, on: bool) {
        self.0.browse(on);
    }
    fn battery_unrestricted(&self) -> Option<bool> {
        self.0.battery_unrestricted()
    }
    fn open_battery_settings(&self) -> anyhow::Result<()> {
        anyhow::ensure!(self.0.open_battery_settings(), "Android has no battery settings to open.");
        Ok(())
    }
    fn quit(&self) {
        self.0.quit();
    }
}

/// The Orbiters credential in the app's own files, sealed with a key that stays on this phone.
struct AccountStore {
    dir: PathBuf,
    device: Arc<dyn Device>,
}

impl CredentialStore for AccountStore {
    fn path(&self, server: Server) -> Option<PathBuf> {
        Some(self.dir.join(match server {
            Server::Production => "account.dat",
            Server::Development => "account_dev.dat",
        }))
    }

    fn seal(&self, plain: &[u8]) -> anyhow::Result<Vec<u8>> {
        self.device.seal(plain.to_vec()).ok_or_else(|| anyhow::anyhow!("the phone could not seal the credential"))
    }

    fn open(&self, sealed: &[u8]) -> anyhow::Result<Vec<u8>> {
        self.device.unseal(sealed.to_vec()).ok_or_else(|| anyhow::anyhow!("the credential was not sealed by this phone"))
    }
}

/// Whether a line read back from standard error is one of this app's own log lines, coming round again.
fn is_our_own_log_line(line: &str) -> bool {
    line.contains("[cc.orbiters.n4n0:")
}

/// What the shared crates print (`eprintln!`, `println!`) goes to the app's logger a line at a time, and still to where it
/// went before.
///
/// Not when launched by Xcode or a test runner (`OS_ACTIVITY_DT_MODE`): there the console shows standard error already,
/// and the system copies every logger line to standard error. Through this pipe, that copy would be logged again, for
/// good, until the full pipe blocks every thread that writes to standard error, the main thread included.
#[cfg(unix)]
fn send_log_to(device: Arc<dyn Device>) {
    if std::env::var_os("OS_ACTIVITY_DT_MODE").is_some() {
        return;
    }
    let mut fds = [0i32; 2];
    // SAFETY: plain POSIX calls on descriptors this process owns; the pipe's read end and the copy of stderr move into
    // the thread below.
    let console = unsafe {
        if libc::pipe(fds.as_mut_ptr()) != 0 {
            return;
        }
        let console = libc::dup(2);
        libc::dup2(fds[1], 1);
        libc::dup2(fds[1], 2);
        console
    };
    let read = fds[0];
    let _ = std::thread::Builder::new().name("log".into()).spawn(move || {
        use std::io::{BufRead, Write};
        use std::os::fd::FromRawFd;
        // SAFETY: `read` and `console` are owned by this thread from here on.
        let file = unsafe { std::fs::File::from_raw_fd(read) };
        let mut console = (console >= 0).then(|| unsafe { std::fs::File::from_raw_fd(console) });
        for line in std::io::BufReader::new(file).lines() {
            let Ok(line) = line else { break };
            if let Some(console) = console.as_mut() {
                let _ = writeln!(console, "{line}");
            }
            // Should the system copy logger lines here some other way too, they stop at this.
            if !is_our_own_log_line(&line) {
                device.log(line);
            }
        }
    });
}

/// The workspace is built on Windows too; no phone app runs there.
#[cfg(not(unix))]
fn send_log_to(_: Arc<dyn Device>) {}

/// Once per process: the log, the app's folders, the credential's and VRChat's session's stores, the panic log.
fn set_up(device: &Arc<dyn Device>, store: &Arc<dyn KeyStore>, files: &Path, cache: &Path) {
    static SETUP: Once = Once::new();
    SETUP.call_once(|| {
        send_log_to(device.clone());
        let roots = orbiters_core::paths::Roots {
            config: files.join("config"),
            local_data: files.join("data"),
            cache: cache.to_path_buf(),
            documents: files.join("documents"),
        };
        if let Err(e) = orbiters_core::paths::set_roots(roots) {
            eprintln!("folders: {e}");
        }
        let account = AccountStore { dir: files.join("account"), device: device.clone() };
        if let Err(e) = orbiters_core::account::set_store(Box::new(account)) {
            eprintln!("account store: {e}");
        }
        #[cfg(any(target_os = "ios", target_os = "android"))]
        if let Err(e) = orbiters_core::set_phone_store(store.clone()) {
            eprintln!("session store: {e}");
        }
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        let _ = store;
        orbiters_core::panic_log::install();
        eprintln!("{} starting (core {})", CONFIG.service_name, orbiters_core::app_version());
    });
}

/// The Orbiters account of the phone as My devices needs it: the credential the core keeps, once it checked it.
fn identity_of(core: &Core) -> Option<my_devices::Identity> {
    if !matches!(core.snapshot().account, AccountState::SignedIn { .. }) {
        return None;
    }
    let server = Server::Production;
    let stored = account::read(server)?;
    let member = stored.user.as_deref()?.trim().parse().ok()?;
    Some(my_devices::Identity { api: server.api().trim_end_matches('/').to_string(), env: server.cache_name().to_string(), member, token: stored.token })
}

/// Starts the core (once per process) with the app's `files` and `cache` folders.
#[uniffi::export]
pub fn start(device: Arc<dyn Device>, files: String, cache: String) -> Arc<N4n0> {
    let store = keys::store(device.clone(), Path::new(&files));
    set_up(&device, &store, Path::new(&files), Path::new(&cache));
    let phone = device.clone();
    let core = Core::get_or_start(CONFIG, move || Arc::new(AppPhone(phone)));
    let host = Arc::new(PhoneHost::new(device.clone(), store, Path::new(&files), Path::new(&cache)));
    let my = Devices::start(host, Arc::new(my_devices::http::Orbiters), my_devices::Prefs::file());
    let developer = Arc::new(AtomicBool::new(false));
    // My devices follows who is signed in to Orbiters (unless a developer's launch gave it a test server's account).
    let last: Mutex<Option<Option<my_devices::Identity>>> = Mutex::new(None);
    let follow = {
        let (core, my, developer) = (Arc::downgrade(&core), my.clone(), developer.clone());
        move || {
            let Some(core) = core.upgrade() else { return };
            if developer.load(Ordering::SeqCst) {
                return;
            }
            let identity = identity_of(&core);
            let mut last = last.locked();
            if last.as_ref() != Some(&identity) {
                *last = Some(identity.clone());
                my.set_identity(identity);
            }
        }
    };
    follow();
    let service = {
        let device = device.clone();
        Service::start(move || device.changed())
    };
    let opener = device.clone();
    core.subscribe(move || {
        follow();
        device.changed();
    });
    Arc::new(N4n0 { core, devices: my, developer, service, device: opener })
}

/// The running core.
#[derive(uniffi::Object)]
pub struct N4n0 {
    core: Arc<Core>,
    devices: Arc<Devices>,
    /// A developer's launch gave My devices a test server's account: the phone's own account is not followed.
    developer: Arc<AtomicBool>,
    /// VRChat's own status page, read while the app is in front.
    service: Arc<Service>,
    device: Arc<dyn Device>,
}

/// VRChat's service as its status page says it.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct VrchatStatus {
    pub tone: view::Tone,
    /// Whether the page was read at all.
    pub known: bool,
    /// "Servers working", "Some problems"…
    pub line: String,
    /// The incidents not resolved, by their names on the status page (VRChat's words).
    pub incidents: Vec<String>,
}

pub(crate) fn vrchat_status(status: &vrchat_service::Status) -> VrchatStatus {
    VrchatStatus {
        tone: match status.health {
            Health::Operational => view::Tone::Good,
            Health::Unknown | Health::Maintenance | Health::Minor => view::Tone::Waiting,
            Health::Major | Health::Critical => view::Tone::Bad,
        },
        known: status.health != Health::Unknown,
        line: status.health.says().to_string(),
        incidents: status.incidents.clone(),
    }
}

fn unix_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn clean(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

#[uniffi::export]
impl N4n0 {
    /// What to draw, now. Quick: safe on the main thread.
    pub fn view(&self) -> ViewState {
        view::view(&self.core.snapshot(), OffsetDateTime::now_utc())
    }

    /// Saves how the avatar is, under `name` when one is typed.
    pub fn save_state(&self, name: String) {
        // Pose and size are the state's options, off until asked for, as on Android.
        self.core.act(Action::States(StateAction::Save { name: clean(&name), size: false, pose: false, default: false }));
    }

    pub fn apply_state(&self, id: String) {
        self.core.act(Action::States(StateAction::Apply { id }));
    }

    pub fn set_default_state(&self, id: String, on: bool) {
        self.core.act(Action::States(StateAction::Default { id: on.then_some(id) }));
    }

    pub fn set_state_options(&self, id: String, pose: bool, size: bool) {
        self.core.act(Action::States(StateAction::Options { id, pose, size }));
    }

    pub fn rename_state(&self, id: String, name: String) {
        if let Some(name) = clean(&name) {
            self.core.act(Action::States(StateAction::Rename { id, name }));
        }
    }

    pub fn delete_state(&self, id: String) {
        self.core.act(Action::States(StateAction::Delete { id }));
    }

    /// Talks with the VRChat at the address typed. Why not, in words, when it is not an address of the local network.
    pub fn set_quest(&self, text: String) -> Option<String> {
        match connection::parse_quest_address(&text) {
            Ok(ip) => {
                self.core.act(Action::QuestAddress(Some(ip)));
                None
            }
            Err(why) => Some(why),
        }
    }

    /// Finds the Quest on the Wi-Fi again, rather than at a typed address.
    pub fn find_quest(&self) {
        self.core.act(Action::QuestAddress(None));
    }

    /// How N4N0 stands with the Quest, in one line (Android's lasting notification).
    pub fn status_line(&self) -> String {
        self.core.status_line()
    }

    /// Android's battery optimisation settings.
    pub fn open_battery_settings(&self) {
        self.core.act(Action::OpenBatterySettings);
    }

    /// Stops the services and what runs with them: the app is ending.
    pub fn shut_down(&self) {
        self.devices.foreground(false);
        self.service.foreground(false);
        self.core.shutdown();
    }

    pub fn look_again(&self) {
        self.core.act(Action::LookAgain);
    }

    pub fn sign_in(&self) {
        self.core.act(Action::SignIn);
    }

    pub fn cancel_sign_in(&self) {
        self.core.act(Action::CancelSignIn);
    }

    pub fn sign_out(&self) {
        self.core.act(Action::SignOut);
    }

    pub fn set_carry(&self, on: bool) {
        self.core.act(Action::SetCarry(on));
    }

    /// The app left the screen. iOS suspends it a moment later; on Android the service goes on with the Quest, and only what
    /// is for the screen rests.
    pub fn went_away(&self) {
        if CONFIG.keep_ports {
            self.core.went_away();
        }
        self.devices.foreground(false);
        self.service.foreground(false);
    }

    /// The app is back in front.
    pub fn came_back(&self) {
        if CONFIG.keep_ports {
            self.core.came_back();
        }
        self.devices.foreground(true);
        self.service.foreground(true);
    }

    /// VRChat's service status, as last read from status.vrchat.com.
    pub fn vrchat_status(&self) -> VrchatStatus {
        vrchat_status(&self.service.status())
    }

    /// Opens VRChat's status page in the browser.
    pub fn open_vrchat_status(&self) {
        self.device.open_url(vrchat_service::PAGE.to_string());
    }

    // ---- My devices ----

    /// What to draw of My devices, now. Quick: safe on the main thread.
    pub fn devices_view(&self) -> DevicesView {
        devices::view(&self.devices.view(), unix_ms())
    }

    pub fn devices_switch(&self, on: bool) {
        self.devices.act(my_devices::Action::Switch(on));
    }

    pub fn devices_remove(&self, id: String) {
        self.devices.act(my_devices::Action::Remove(id));
    }

    pub fn devices_leave(&self) {
        self.devices.act(my_devices::Action::Leave);
    }

    /// Start again on this phone: a new key, nothing kept of this account here. It joins again as a new device.
    pub fn devices_forget(&self) {
        self.devices.act(my_devices::Action::Forget);
    }

    pub fn devices_rename(&self, name: String) {
        self.devices.act(my_devices::Action::Rename(name));
    }

    pub fn devices_retry(&self) {
        self.devices.act(my_devices::Action::Retry);
    }

    /// Puts an invite away on every device.
    pub fn devices_hide_invite(&self, id: String) {
        self.devices.act(my_devices::Action::HideInvite(id));
    }

    /// Stops a friend alert on every device.
    pub fn devices_stop_alert(&self, source: String) {
        self.devices.act(my_devices::Action::StopAlert(source));
    }

    // ---- Media: the computers' photos and videos ----
    //
    // Each of these reads a store on the phone: quick, but better off the main thread.

    /// What there is; none while this phone is not one of the member's devices.
    pub fn media_view(&self) -> Option<MediaView> {
        self.devices.media().map(|m| media::view(&m.summary()))
    }

    /// How many rows `filter` shows.
    pub fn media_count(&self, filter: MediaFilter) -> u32 {
        self.devices.media().map_or(0, |m| m.count(&filter.into()) as u32)
    }

    /// The rows from `offset`: a screen or two at a time (200 at most).
    pub fn media_page(&self, filter: MediaFilter, offset: u32, count: u32) -> Vec<MediaItem> {
        self.devices.media().map(|m| m.page(&filter.into(), offset as usize, count as usize).into_iter().map(media::item).collect()).unwrap_or_default()
    }

    /// Where an item is among `filter`'s rows now.
    pub fn media_index(&self, filter: MediaFilter, id: String) -> Option<u32> {
        self.devices.media()?.index_of(&filter.into(), &id).map(|n| n as u32)
    }

    /// The items on screen, all of them each time it changes: their thumbnails are fetched, and no others.
    pub fn media_visible(&self, ids: Vec<String>) {
        if let Some(m) = self.devices.media() {
            m.visible(&ids);
        }
    }

    /// The person looks at this item: it is fetched if it is not here. `sure`: they said yes to its question.
    pub fn media_open(&self, id: String, sure: bool) {
        if let Some(m) = self.devices.media() {
            m.open_item(&id, sure);
        }
    }

    /// They look at none now.
    pub fn media_close(&self) {
        if let Some(m) = self.devices.media() {
            m.close_item();
        }
    }

    /// Kept in the person's folder, fetched first if it is not here.
    pub fn media_keep(&self, id: String, sure: bool) {
        if let Some(m) = self.devices.media() {
            m.keep(&id, sure);
        }
    }

    /// Stops fetching it.
    pub fn media_cancel(&self, id: String) {
        if let Some(m) = self.devices.media() {
            m.cancel(&id);
        }
    }

    /// The space media takes on this phone.
    pub fn media_storage(&self) -> Option<MediaStorage> {
        self.devices.media().map(|m| media::storage(&m.storage()))
    }

    /// Frees the thumbnails and what was opened. What the person kept stays.
    pub fn media_clear(&self) {
        if let Some(m) = self.devices.media() {
            m.clear();
        }
    }

    pub fn media_set_mobile_data(&self, on: bool) {
        self.devices.act(my_devices::Action::MobileData(on));
    }

    /// A developer's launch (debug builds): My devices talks to a test server on the computer beside it as a test
    /// account, whatever the phone's own account is. Whether it was taken (only a server on this machine is).
    pub fn devices_developer_identity(&self, api: String, env: String, member: u64, token: String) -> bool {
        let Some(identity) = devices::developer_identity(&api, &env, member, &token) else { return false };
        self.developer.store(true, Ordering::SeqCst);
        self.devices.set_identity(Some(identity));
        true
    }

    /// Bonjour resolved a `VRChat-Client-*` service at `addresses` (dotted IPv4), on `port`.
    pub fn vrchat_found(&self, name: String, addresses: Vec<String>, port: u16) {
        let addresses: Vec<Ipv4Addr> = addresses.iter().filter_map(|a| a.parse().ok()).collect();
        self.core.saw(Sighting::Found { name, addresses, port });
    }

    /// Bonjour says the service called `name` went away.
    pub fn vrchat_gone(&self, name: String) {
        self.core.saw(Sighting::Gone { name });
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A phone whose own key is one byte: sealed is that byte, then every byte changed by it.
    pub struct FakeDevice {
        key: u8,
        pub refuse: AtomicBool,
    }

    impl FakeDevice {
        pub fn new(key: u8) -> Self {
            Self { key, refuse: AtomicBool::new(false) }
        }
    }

    impl Device for FakeDevice {
        fn changed(&self) {}
        fn media_changed(&self) {}
        fn open_url(&self, _: String) -> bool {
            false
        }
        fn copy_text(&self, _: String) {}
        fn locale(&self) -> String {
            "en-US".into()
        }
        fn device_name(&self) -> String {
            "Phone".into()
        }
        fn open_sign_in(&self, _: String) -> bool {
            false
        }
        fn close_sign_in(&self) {}
        fn advertise(&self, _: String, _: u16, _: u16) {}
        fn stop_advertising(&self) {}
        fn browse(&self, _: bool) {}
        fn seal(&self, plain: Vec<u8>) -> Option<Vec<u8>> {
            (!self.refuse.load(Ordering::SeqCst)).then(|| std::iter::once(self.key).chain(plain.iter().map(|b| b ^ self.key)).collect())
        }
        fn unseal(&self, sealed: Vec<u8>) -> Option<Vec<u8>> {
            let ours = !self.refuse.load(Ordering::SeqCst) && sealed.first() == Some(&self.key);
            ours.then(|| sealed[1..].iter().map(|b| b ^ self.key).collect())
        }
        fn log(&self, _: String) {}
        fn notify(&self, _: String, _: String, _: String) {}
        fn withdraw(&self, _: String) {}
        fn metered(&self) -> bool {
            false
        }
        fn documents_dir(&self) -> String {
            String::new()
        }
        fn battery_unrestricted(&self) -> Option<bool> {
            None
        }
        fn open_battery_settings(&self) -> bool {
            false
        }
        fn quit(&self) {}
    }

    #[test]
    fn the_logger_s_own_lines_do_not_go_round_again() {
        assert!(is_our_own_log_line("2026-11-05 01:27:00.758 N4N0[26417:2b19b] [cc.orbiters.n4n0:core] OSC: listening"));
        assert!(!is_our_own_log_line("OSC: listening on 192.168.1.20:41237 (en0), VRChat found on the Wi-Fi"));
    }

    #[test]
    fn vrchat_s_status_in_a_tone_and_a_line() {
        let s = vrchat_status(&vrchat_service::Status::default());
        assert_eq!((s.known, s.tone, s.line.as_str()), (false, view::Tone::Waiting, "Status unknown"));
        let s = vrchat_status(&vrchat_service::Status { health: Health::Operational, incidents: vec![] });
        assert_eq!((s.known, s.tone, s.line.as_str()), (true, view::Tone::Good, "Servers working"));
        let s = vrchat_status(&vrchat_service::Status { health: Health::Major, incidents: vec!["Slow friend lists".into()] });
        assert_eq!((s.tone, s.incidents.len()), (view::Tone::Bad, 1));
    }

    #[test]
    fn names_are_trimmed_and_empty_ones_are_none() {
        assert_eq!(clean("  Hoodie "), Some("Hoodie".to_string()));
        assert_eq!(clean("   "), None);
    }
}
