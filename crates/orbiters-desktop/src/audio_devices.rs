//! Windows' sound devices for "When SteamVR starts" (Settings, `controller/vr_audio.rs`): the outputs and inputs
//! (WASAPI's endpoints, `IMMDeviceEnumerator`), the defaults of each of Windows' roles, setting a default, and a test
//! sound played on one output.
//!
//! Windows has no public call that sets the default device. Its Sound settings use `IPolicyConfig` from
//! `CPolicyConfigClient`, undocumented but stable since Windows 7 and what SoundSwitch, EarTrumpet and nircmd call: it is
//! declared here by hand, slot by slot ([`PolicyConfigVtbl`]), and only `SetDefaultEndpoint` is called. The device's
//! name is read through its property store, declared the same way, so that no more of the `windows` crate is built.
//!
//! Each call opens COM on its thread (multithreaded) and blocks briefly (a few milliseconds; [`play_test`] about two
//! seconds): call them from a worker thread, never the interface's.
//!
//! The microphones are kept listed for the whole app ([`inputs`]) by one thread that Windows wakes when a device comes, goes
//! or becomes the default: a page has them at once, whatever a driver takes to answer.
//!
//! On macOS the devices are Core Audio's (`orbiters_sound::coreaudio`), for the microphone pickers and the tests of a
//! device. Nothing sets a default there: setting them is for SteamVR, which does not run on a Mac.

use orbiters_core::locks::*;
pub use orbiters_core::settings::AudioEndpoint;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Which way the sound goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    /// Speakers, headphones (render endpoints).
    Output,
    /// Microphones (capture endpoints).
    Input,
}

/// Windows' three default devices per flow: games and system sounds (console), music and videos (multimedia), calls
/// (communications). The Sound settings set the first two together; "Default communication device" is the third.
pub const ROLES: [Role; 3] = [Role::Console, Role::Multimedia, Role::Communications];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Console,
    Multimedia,
    Communications,
}

/// The devices of `flow` that are there and on (unplugged and turned-off ones are not), as Windows names them.
pub fn list(flow: Flow) -> Result<Vec<AudioEndpoint>, String> {
    if let Some((outputs, inputs)) = STAND_IN.get() {
        return Ok(if flow == Flow::Output { outputs.clone() } else { inputs.clone() });
    }
    imp::list(flow).map_err(|e| e.to_string())
}

/// Devices [`list`] gives instead of this computer's (screenshots).
static STAND_IN: OnceLock<(Vec<AudioEndpoint>, Vec<AudioEndpoint>)> = std::sync::OnceLock::new();

pub fn stand_in(outputs: Vec<AudioEndpoint>, inputs: Vec<AudioEndpoint>) {
    let _ = STAND_IN.set((outputs, inputs));
}

/// The default device of each of [`ROLES`] for `flow` (`None` where Windows has none).
pub fn defaults(flow: Flow) -> [Option<AudioEndpoint>; 3] {
    imp::defaults(flow)
}

/// It hangs on Bluetooth: opening its microphone makes what it plays sound like a telephone. Reads it from Windows: on a worker.
pub fn by_radio(id: &str) -> bool {
    #[cfg(windows)]
    return imp::by_radio(id);
    #[cfg(not(windows))]
    {
        let _ = id;
        false
    }
}

/// Makes the device `id` Windows' default for `role` (its flow is the device's own).
pub fn set_default(id: &str, role: Role) -> Result<(), String> {
    imp::set_default(id, role).map_err(|e| e.to_string())
}

/// The microphones of this computer, as last listed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Inputs {
    pub mics: Vec<AudioEndpoint>,
    /// Windows' default (games and system sounds, the one a program that asks for no particular one gets).
    pub default_id: Option<String>,
    /// They were listed at all yet.
    pub read: bool,
}

/// How long after a notice the list is read: a device that comes sends several at once.
const NOTICE_SETTLE: Duration = Duration::from_millis(120);
/// How often the list is read again where nothing tells of a change, and after a list that could not be read.
const LIST_EVERY: Duration = Duration::from_secs(2);
/// How often it is read again all the same where Windows tells of each change.
const LIST_AGAIN: Duration = Duration::from_secs(60);

type OnInputs = Box<dyn Fn(&Inputs) + Send>;

/// The list kept for the whole app, and who is told when it changes.
#[derive(Default)]
struct Listing {
    now: Mutex<Inputs>,
    told: Mutex<Vec<OnInputs>>,
}

static LISTING: OnceLock<Listing> = OnceLock::new();

/// The app's own thread for the list, started once: at the app's start, or by the first page that asks before it.
pub fn keep_listed() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let listing = LISTING.get_or_init(Listing::default);
        orbiters_core::threads::start("microphones listed", move || keep(listing)); // i18n: not shown (a thread's name)
    });
}

/// The microphones as last listed: at once, never waiting for a driver.
pub fn inputs() -> Inputs {
    LISTING.get().map(|l| l.now.locked().clone()).unwrap_or_default()
}

/// The microphone N4N0 opens: the one `chosen` for it while it is there (or the list not read yet), else the one VRChat has of
/// its own (`vrchat`, by the name its log gives). `None`: Windows' default.
pub fn voice_microphone(inputs: &Inputs, chosen: &str, vrchat: Option<&str>) -> Option<String> {
    if !chosen.is_empty() && (!inputs.read || inputs.mics.iter().any(|m| m.id == chosen)) {
        return Some(chosen.to_string());
    }
    let vrchat = vrchat?;
    inputs.mics.iter().find(|m| m.name == vrchat).map(|m| m.id.clone())
}

/// Calls `told` with the list now (once there is one) and each time it changes, on the list's own thread.
pub fn on_inputs(told: impl Fn(&Inputs) + Send + 'static) {
    let listing = LISTING.get_or_init(Listing::default);
    let mut all = listing.told.locked();
    let now = listing.now.locked().clone();
    if now.read {
        told(&now);
    }
    all.push(Box::new(told));
}

/// Reads the list again each time a device comes, goes or becomes the default.
fn keep(listing: &'static Listing) {
    let this = std::thread::current();
    let notices = imp::notices(move || this.unpark());
    loop {
        let read = list(Flow::Input).ok().map(|mics| Inputs { mics, default_id: defaults(Flow::Input)[0].as_ref().map(|d| d.id.clone()), read: true });
        let again = match (read.is_some(), notices.is_some()) {
            (true, true) => LIST_AGAIN,
            (true, false) => LIST_EVERY * 5,
            (false, _) => LIST_EVERY,
        };
        // One that could not be read (Windows' sound service starting again) leaves the last one.
        if let Some(read) = read {
            // Who is told holds the lock first: one that comes now is told once, by itself or here.
            let told = listing.told.locked();
            let changed = {
                let mut now = listing.now.locked();
                let changed = *now != read;
                if changed {
                    *now = read.clone();
                }
                changed
            };
            if changed {
                told.iter().for_each(|f| f(&read));
            }
        }
        std::thread::park_timeout(again);
        std::thread::sleep(NOTICE_SETTLE);
    }
}

/// One microphone and how loud it is now, 0 to 1 (`None`: it cannot be read now, held by another app for itself, say).
#[derive(Clone, Debug, PartialEq)]
pub struct MicLevel {
    pub endpoint: AudioEndpoint,
    pub peak: Option<f32>,
    /// Its driver has not answered yet: it is there, and its level comes.
    pub opening: bool,
}

/// Every microphone, which is Windows' default, and whether they were read at all yet.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MicLevels {
    pub mics: Vec<MicLevel>,
    pub default_id: Option<String>,
    pub read: bool,
}

/// How long nobody looked before the microphones close. A card off the screen, a page left, a window minimized: it is simply not drawn any more.
const METERS_CLOSE_AFTER: Duration = Duration::from_millis(1500);
/// How often a level is read.
const METERS_EVERY: Duration = Duration::from_millis(33);
/// How often one that cannot be read is tried again: another app lets it go.
const METERS_RETRY: Duration = Duration::from_secs(2);
/// How often a microphone that came is looked for while something looks.
const METERS_FOLLOW: Duration = Duration::from_millis(200);

/// Reads the level of a microphone that opened.
type Ear = Box<dyn FnMut() -> Option<f32>>;
/// Opens a microphone's meter, on the thread that reads it.
type OpenEar = Arc<dyn Fn(&str) -> Option<Ear> + Send + Sync>;
type ListInputs = Arc<dyn Fn() -> Inputs + Send + Sync>;

/// What the threads of the meters share.
struct Ears {
    /// Each microphone's level, by its id, while its thread lives: `None` until its driver answered.
    heard: Mutex<HashMap<String, Option<Option<f32>>>>,
    seen: Mutex<Instant>,
    stop: AtomicBool,
    list: ListInputs,
    open: OpenEar,
}

impl Ears {
    fn looked(&self) -> bool {
        !self.stop.load(Ordering::Relaxed) && self.seen.locked().elapsed() < METERS_CLOSE_AFTER
    }

    /// What microphone `id` hears, on a thread of its own: it opens it, reads it while something looks and it is there.
    fn listen(&self, id: &str) {
        let wanted = || self.looked() && (self.list)().mics.iter().any(|m| m.id == id);
        let say = |peak: Option<f32>| {
            self.heard.locked().insert(id.to_string(), Some(peak));
        };
        while wanted() {
            let mut listed = Instant::now();
            if let Some(mut ear) = (self.open)(id) {
                loop {
                    let peak = ear();
                    say(peak);
                    let due = listed.elapsed() >= METERS_FOLLOW;
                    if due {
                        listed = Instant::now();
                    }
                    if peak.is_none() || !self.looked() || (due && !wanted()) {
                        break;
                    }
                    std::thread::sleep(METERS_EVERY);
                }
            } else {
                say(None);
            }
            let failed = Instant::now();
            while wanted() && failed.elapsed() < METERS_RETRY {
                std::thread::sleep(METERS_FOLLOW);
            }
        }
        self.heard.locked().remove(id);
    }
}

/// Every microphone's level, each read on a thread of its own while something looks at them: they open together, and a
/// driver that takes its time holds up no other. Nothing heard is kept or goes anywhere: Windows' meter of each is all that is read.
pub struct Meters {
    ears: Arc<Ears>,
    /// Its thread, asleep while nothing looks (woken by a look or the end).
    thread: Option<std::thread::Thread>,
}

/// Renders show made-up microphones: none of this computer's opens to draw a picture.
static MADE_UP_MICS: AtomicBool = AtomicBool::new(false);

pub fn made_up_mics() {
    MADE_UP_MICS.store(true, Ordering::Relaxed);
}

/// The made-up microphones: a desk with a headset of its own, a streaming program's lines and a camera's, as many as such a
/// computer really lists.
const MADE_UP: [(&str, &str, Option<f32>); 14] = [
    ("a", "Microphone (Valve Index Headset)", Some(0.0)), // i18n: not shown (made up for renders)
    ("b", "Headset Microphone (Arctis 7 Chat)", Some(0.22)), // i18n: not shown (made up for renders)
    ("c", "Microphone (Realtek High Definition Audio)", Some(0.004)), // i18n: not shown (made up for renders)
    ("d", "Line In (USB Audio Device)", None), // i18n: not shown (made up for renders)
    ("e", "Microphone (Elgato Wave:3)", Some(0.0)), // i18n: not shown (made up for renders)
    ("f", "Webcam (C922 Pro Stream)", Some(0.006)), // i18n: not shown (made up for renders)
    ("g", "Mix 1 (Mixer Virtual Audio)", Some(0.0)), // i18n: not shown (made up for renders)
    ("h", "Mix 2 (Mixer Virtual Audio)", Some(0.0)), // i18n: not shown (made up for renders)
    ("i", "Mix 3 (Mixer Virtual Audio)", Some(0.0)), // i18n: not shown (made up for renders)
    ("j", "Stream Mix (Mixer Virtual Audio)", Some(0.0)), // i18n: not shown (made up for renders)
    ("k", "Microphone (Wireless Headset Audio)", Some(0.31)), // i18n: not shown (made up for renders)
    ("l", "Virtual line (Sample Audio)", Some(0.0)), // i18n: not shown (made up for renders)
    ("m", "Stereo Mix (Realtek High Definition Audio)", Some(0.0)), // i18n: not shown (made up for renders)
    ("n", "Digital Input (Capture Card)", Some(0.0)), // i18n: not shown (made up for renders)
];

fn made_up() -> Inputs {
    let mics = MADE_UP.iter().map(|(id, name, _)| AudioEndpoint { id: (*id).into(), name: (*name).into() }).collect();
    Inputs { mics, default_id: Some("a".into()), read: true }
}

impl Meters {
    pub fn start() -> Self {
        // A test opens none of this computer's either.
        if MADE_UP_MICS.load(Ordering::Relaxed) || cfg!(test) {
            let heard = MADE_UP.iter().map(|(id, _, peak)| (id.to_string(), Some(*peak))).collect();
            let ears = Ears { heard: Mutex::new(heard), seen: Mutex::new(Instant::now()), stop: AtomicBool::new(false), list: Arc::new(made_up), open: Arc::new(|_| None) };
            return Self { ears: Arc::new(ears), thread: None };
        }
        Self::real()
    }

    /// This computer's own.
    fn real() -> Self {
        keep_listed();
        Self::over(
            Arc::new(inputs),
            Arc::new(|id| {
                let meter = imp::Meter::open(id)?;
                Some(Box::new(move || meter.peak()) as Ear)
            }),
        )
    }

    /// The meters of what `list` says, opened by `open`.
    fn over(list: ListInputs, open: OpenEar) -> Self {
        let ears = Arc::new(Ears { heard: Default::default(), seen: Mutex::new(Instant::now()), stop: AtomicBool::new(false), list, open });
        let watched = ears.clone();
        let thread = std::thread::Builder::new().name("mic levels".into()).spawn(move || watch(&watched)).ok().map(|h| h.thread().clone()); // i18n: not shown (a thread's name)
        Self { ears, thread }
    }

    /// Something looks at them now.
    pub fn looked_at(&self) {
        let was = std::mem::replace(&mut *self.ears.seen.locked(), Instant::now());
        // Awake already otherwise: a page that shows them says so at each of its turns.
        if was.elapsed() >= METERS_CLOSE_AFTER {
            if let Some(thread) = &self.thread {
                thread.unpark();
            }
        }
    }

    /// Whether something looked at them in the last `within` (tests).
    #[cfg(test)]
    pub fn looked_within(&self, within: Duration) -> bool {
        self.ears.seen.locked().elapsed() < within
    }

    /// The microphones as listed now, each with what it hears as far as its driver answered.
    pub fn levels(&self) -> MicLevels {
        let Inputs { mics, default_id, read } = (self.ears.list)();
        let heard = self.ears.heard.locked();
        let mics = mics
            .into_iter()
            .map(|endpoint| {
                let said = heard.get(&endpoint.id).copied().flatten();
                MicLevel { peak: said.flatten(), opening: said.is_none(), endpoint }
            })
            .collect();
        MicLevels { mics, default_id, read }
    }
}

impl Drop for Meters {
    fn drop(&mut self) {
        self.ears.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = &self.thread {
            thread.unpark();
        }
    }
}

/// Gives each microphone listed a thread of its own while something looks.
fn watch(ears: &Arc<Ears>) {
    while !ears.stop.load(Ordering::Relaxed) {
        if !ears.looked() {
            // Asleep until something looks again (or it ends): no wake-ups while no page shows the meters (N4N0-12).
            std::thread::park_timeout(Duration::from_secs(60));
            continue;
        }
        let Inputs { mics, read, .. } = (ears.list)();
        for mic in mics {
            let new = {
                let mut heard = ears.heard.locked();
                let new = !heard.contains_key(&mic.id);
                if new {
                    heard.insert(mic.id.clone(), None);
                }
                new
            };
            if new {
                let own = ears.clone();
                let id = mic.id.clone();
                if std::thread::Builder::new().name("mic level".into()).spawn(move || own.listen(&id)).is_err() { // i18n: not shown (a thread's name)
                    ears.heard.locked().remove(&mic.id);
                }
            }
        }
        // The first list is a few milliseconds away: they open as soon as it is there.
        std::thread::park_timeout(if read { METERS_FOLLOW } else { Duration::from_millis(10) });
    }
}

/// Plays a short sound on the output `id` (whatever the default is), returning once it has played.
pub fn play_test(id: &str) -> Result<(), String> {
    imp::play_test(id).map_err(|e| e.to_string())
}

#[cfg(windows)]
mod imp {
    use super::{AudioEndpoint, Flow, Role, ROLES};
    use std::ffi::c_void;
    use std::time::{Duration, Instant};
    use windows::core::{implement, IUnknown, IUnknown_Vtbl, Interface, GUID, HRESULT, HSTRING, PCWSTR};
    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
    use windows::Win32::Media::Audio::{
        eCapture, eCommunications, eConsole, eMultimedia, eRender, EDataFlow, ERole, IAudioClient, IAudioRenderClient, IMMDevice,
        IMMDeviceEnumerator, IMMNotificationClient, IMMNotificationClient_Impl, MMDeviceEnumerator, AUDCLNT_SHAREMODE_SHARED,
        AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, DEVICE_STATE, DEVICE_STATE_ACTIVE, WAVEFORMATEX,
    };
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED};
    use windows::Win32::System::Variant::VT_LPWSTR;

    /// `CPolicyConfigClient`, the Sound settings' own object.
    const CLSID_POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

    /// `IPolicyConfig` (Windows 7 to 11; the one SoundSwitch and EarTrumpet use).
    #[repr(transparent)]
    #[derive(Clone)]
    struct PolicyConfig(IUnknown);

    unsafe impl Interface for PolicyConfig {
        type Vtable = PolicyConfigVtbl;
        const IID: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);
    }

    /// `IPolicyConfig`'s slots in order. Only `SetDefaultEndpoint` is called; the others hold their place.
    #[repr(C)]
    #[allow(non_snake_case)]
    struct PolicyConfigVtbl {
        base: IUnknown_Vtbl,
        GetMixFormat: usize,
        GetDeviceFormat: usize,
        ResetDeviceFormat: usize,
        SetDeviceFormat: usize,
        GetProcessingPeriod: usize,
        SetProcessingPeriod: usize,
        GetShareMode: usize,
        SetShareMode: usize,
        GetPropertyValue: usize,
        SetPropertyValue: usize,
        /// `HRESULT SetDefaultEndpoint(PCWSTR wszDeviceId, ERole eRole)`.
        SetDefaultEndpoint: unsafe extern "system" fn(this: *mut c_void, id: PCWSTR, role: ERole) -> HRESULT,
        SetEndpointVisibility: usize,
    }

    /// `IMMDevice` as far as its property store, declared here so that reading a name needs no more of the `windows`
    /// crate (its `OpenPropertyStore` comes with the Shell's property system).
    #[repr(transparent)]
    #[derive(Clone)]
    struct DeviceProperties(IUnknown);

    unsafe impl Interface for DeviceProperties {
        type Vtable = DevicePropertiesVtbl;
        const IID: GUID = IMMDevice::IID;
    }

    #[repr(C)]
    #[allow(non_snake_case)]
    struct DevicePropertiesVtbl {
        base: IUnknown_Vtbl,
        Activate: usize,
        /// `HRESULT OpenPropertyStore(DWORD stgmAccess, IPropertyStore **ppProperties)`.
        OpenPropertyStore: unsafe extern "system" fn(this: *mut c_void, access: u32, store: *mut *mut c_void) -> HRESULT,
        GetId: usize,
        GetState: usize,
    }

    /// `IPropertyStore`.
    #[repr(transparent)]
    #[derive(Clone)]
    struct PropertyStore(IUnknown);

    unsafe impl Interface for PropertyStore {
        type Vtable = PropertyStoreVtbl;
        const IID: GUID = GUID::from_u128(0x886d8eeb_8cf2_4446_8d02_cdba1dbdcf99);
    }

    #[repr(C)]
    #[allow(non_snake_case)]
    struct PropertyStoreVtbl {
        base: IUnknown_Vtbl,
        GetCount: usize,
        GetAt: usize,
        /// `HRESULT GetValue(REFPROPERTYKEY key, PROPVARIANT *pv)`.
        GetValue: unsafe extern "system" fn(this: *mut c_void, key: *const PROPERTYKEY, value: *mut PROPVARIANT) -> HRESULT,
        SetValue: usize,
        Commit: usize,
    }

    /// `PKEY_Device_EnumeratorName`: what it hangs on, "USB", "HDAUDIO", "BTHHFENUM".
    const PKEY_DEVICE_ENUMERATOR_NAME: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 24 };
    /// `PKEY_Device_FriendlyName`: "Speakers (Valve Index)".
    const PKEY_DEVICE_FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 14 };
    const STGM_READ: u32 = 0;

    fn data_flow(flow: Flow) -> EDataFlow {
        match flow {
            Flow::Output => eRender,
            Flow::Input => eCapture,
        }
    }

    fn role(role: Role) -> ERole {
        match role {
            Role::Console => eConsole,
            Role::Multimedia => eMultimedia,
            Role::Communications => eCommunications,
        }
    }

    fn enumerator() -> windows::core::Result<IMMDeviceEnumerator> {
        // SAFETY: COM for this thread, multithreaded (a thread already in another apartment keeps it, and the calls
        // below work there too); the enumerator is Windows' own.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        }
    }

    fn id(device: &IMMDevice) -> Option<String> {
        // SAFETY: `GetId` hands over a string this frees.
        unsafe {
            let id = device.GetId().ok()?;
            let text = id.to_string().ok();
            CoTaskMemFree(Some(id.0 as *const c_void));
            text
        }
    }

    fn name(device: &IMMDevice) -> Option<String> {
        said(device, &PKEY_DEVICE_FRIENDLY_NAME)
    }

    pub fn by_radio(id: &str) -> bool {
        let Ok(devices) = enumerator() else { return false };
        // SAFETY: a plain call on Windows' object with a string that lives through it.
        let device = unsafe { devices.GetDevice(&windows::core::HSTRING::from(id)) };
        device.ok().and_then(|d| said(&d, &PKEY_DEVICE_ENUMERATOR_NAME)).is_some_and(|n| n.starts_with("BTH"))
    }

    fn said(device: &IMMDevice, key: &PROPERTYKEY) -> Option<String> {
        let device: DeviceProperties = device.cast().ok()?;
        // SAFETY: the slots as declared above; the store is released when dropped, the value cleared when dropped.
        unsafe {
            let mut raw = std::ptr::null_mut();
            (device.vtable().OpenPropertyStore)(device.as_raw(), STGM_READ, &mut raw).ok().ok()?;
            if raw.is_null() {
                return None;
            }
            let store = PropertyStore::from_raw(raw);
            let mut value = PROPVARIANT::default();
            (store.vtable().GetValue)(store.as_raw(), key, &mut value).ok().ok()?;
            let inner = &value.Anonymous.Anonymous;
            if inner.vt == VT_LPWSTR {
                inner.Anonymous.pwszVal.to_string().ok()
            } else {
                None
            }
        }
    }

    fn endpoint(device: &IMMDevice) -> Option<AudioEndpoint> {
        let id = id(device)?;
        Some(AudioEndpoint { name: name(device).unwrap_or_else(|| id.clone()), id })
    }

    pub fn list(flow: Flow) -> windows::core::Result<Vec<AudioEndpoint>> {
        let devices = enumerator()?;
        // SAFETY: plain calls on Windows' objects.
        unsafe {
            let collection = devices.EnumAudioEndpoints(data_flow(flow), DEVICE_STATE_ACTIVE)?;
            let mut out = Vec::new();
            for i in 0..collection.GetCount()? {
                if let Some(e) = collection.Item(i).ok().as_ref().and_then(endpoint) {
                    out.push(e);
                }
            }
            Ok(out)
        }
    }

    pub fn defaults(flow: Flow) -> [Option<AudioEndpoint>; 3] {
        let Ok(devices) = enumerator() else { return Default::default() };
        // SAFETY: plain calls on Windows' objects; no default is an error, read as none.
        ROLES.map(|r| unsafe { devices.GetDefaultAudioEndpoint(data_flow(flow), role(r)).ok().as_ref().and_then(endpoint) })
    }

    /// What Windows calls when a device changes: only that something did, the list is read again.
    #[implement(IMMNotificationClient)]
    struct Told(Box<dyn Fn() + Send + Sync>);

    #[allow(non_snake_case)]
    impl IMMNotificationClient_Impl for Told_Impl {
        fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> windows::core::Result<()> {
            (self.0)();
            Ok(())
        }
        fn OnDeviceAdded(&self, _: &PCWSTR) -> windows::core::Result<()> {
            (self.0)();
            Ok(())
        }
        fn OnDeviceRemoved(&self, _: &PCWSTR) -> windows::core::Result<()> {
            (self.0)();
            Ok(())
        }
        fn OnDefaultDeviceChanged(&self, _: EDataFlow, _: ERole, _: &PCWSTR) -> windows::core::Result<()> {
            (self.0)();
            Ok(())
        }
        /// Volumes and formats come through here many times a second: only a new name counts.
        fn OnPropertyValueChanged(&self, _: &PCWSTR, key: &PROPERTYKEY) -> windows::core::Result<()> {
            if key.fmtid == PKEY_DEVICE_FRIENDLY_NAME.fmtid && key.pid == PKEY_DEVICE_FRIENDLY_NAME.pid {
                (self.0)();
            }
            Ok(())
        }
    }

    /// Windows' notices of its sound devices, until this is dropped.
    pub struct Notices {
        devices: IMMDeviceEnumerator,
        told: IMMNotificationClient,
    }

    /// `told` is called, on a thread of Windows', each time a device comes, goes, is renamed or becomes the default.
    pub fn notices(told: impl Fn() + Send + Sync + 'static) -> Option<Notices> {
        let devices = enumerator().ok()?;
        let told: IMMNotificationClient = Told(Box::new(told)).into();
        // SAFETY: the callback object lives as long as `Notices`, which takes it back first.
        unsafe { devices.RegisterEndpointNotificationCallback(&told).ok()? };
        Some(Notices { devices, told })
    }

    impl Drop for Notices {
        fn drop(&mut self) {
            // SAFETY: the object registered above.
            let _ = unsafe { self.devices.UnregisterEndpointNotificationCallback(&self.told) };
        }
    }

    /// One microphone's meter. Windows' meter of a capture device says nothing until something captures from it, so a stream runs that nobody reads: what comes in is dropped by
    /// Windows as its buffer fills, and only the level is read.
    pub struct Meter {
        meter: IAudioMeterInformation,
        client: IAudioClient,
    }

    // COM objects of a multithreaded apartment, used from the thread that opened them.
    impl Meter {
        pub fn open(id: &str) -> Option<Self> {
            let devices = enumerator().ok()?;
            let id = HSTRING::from(id);
            // SAFETY: plain calls on Windows' objects; the format is Windows' own and freed here once used.
            unsafe {
                let device = devices.GetDevice(PCWSTR(id.as_ptr())).ok()?;
                let meter: IAudioMeterInformation = device.Activate(CLSCTX_ALL, None).ok()?;
                let client: IAudioClient = device.Activate(CLSCTX_ALL, None).ok()?;
                let format = client.GetMixFormat().ok()?;
                let began = client.Initialize(AUDCLNT_SHAREMODE_SHARED, Default::default(), 1_000_000, 0, format, None);
                CoTaskMemFree(Some(format as *const c_void));
                began.ok()?;
                client.Start().ok()?;
                Some(Self { meter, client })
            }
        }

        pub fn peak(&self) -> Option<f32> {
            // SAFETY: a plain call.
            unsafe { self.meter.GetPeakValue().ok() }
        }
    }

    impl Drop for Meter {
        fn drop(&mut self) {
            // SAFETY: a plain call; a client not started says so, and that is fine.
            let _ = unsafe { self.client.Stop() };
        }
    }

    pub fn set_default(id: &str, r: Role) -> windows::core::Result<()> {
        // SAFETY: as `enumerator`; the policy object is Windows' own, called through the slot declared above with a
        // string that outlives the call.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let policy: PolicyConfig = CoCreateInstance(&CLSID_POLICY_CONFIG, None, CLSCTX_ALL)?;
            let id = HSTRING::from(id);
            (policy.vtable().SetDefaultEndpoint)(policy.as_raw(), PCWSTR(id.as_ptr()), role(r)).ok()
        }
    }

    const TEST_RATE: u32 = 48_000;

    pub fn play_test(id: &str) -> anyhow::Result<()> {
        let sound = orbiters_sound::render(&orbiters_sound::sounds::REVEAL, TEST_RATE);
        let devices = enumerator()?;
        // SAFETY: Windows' objects; the buffer it hands out is written within the frames it gave, then released.
        unsafe {
            let device = devices.GetDevice(&HSTRING::from(id))?;
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            let block = 2 * 4;
            let format = WAVEFORMATEX {
                wFormatTag: 3, // IEEE float
                nChannels: 2,
                nSamplesPerSec: TEST_RATE,
                nAvgBytesPerSec: TEST_RATE * block,
                nBlockAlign: block as u16,
                wBitsPerSample: 32,
                cbSize: 0,
            };
            // Converted to the device's own format by Windows; 200 ms of buffer, topped up every 20 ms.
            const SRC_DEFAULT_QUALITY: u32 = 0x0800_0000;
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | SRC_DEFAULT_QUALITY, 2_000_000, 0, &format, None)?;
            let render: IAudioRenderClient = client.GetService()?;
            let size = client.GetBufferSize()?;
            let mut at = 0usize;
            let mut started = false;
            let deadline = Instant::now() + Duration::from_secs_f64(sound.seconds() + 2.0);
            loop {
                let padding = client.GetCurrentPadding()?;
                if at >= sound.frames.len() {
                    if padding == 0 || Instant::now() > deadline {
                        break;
                    }
                } else {
                    let n = ((size - padding) as usize).min(sound.frames.len() - at);
                    if n > 0 {
                        let data = render.GetBuffer(n as u32)?.cast::<[f32; 2]>();
                        std::ptr::copy_nonoverlapping(sound.frames[at..].as_ptr(), data, n);
                        render.ReleaseBuffer(n as u32, 0)?;
                        at += n;
                    }
                    if !started {
                        client.Start()?;
                        started = true;
                    }
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            let _ = client.Stop();
            Ok(())
        }
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::{AudioEndpoint, Flow, Role};
    use orbiters_sound::coreaudio as ca;

    fn flow_of(flow: Flow) -> ca::Flow {
        match flow {
            Flow::Output => ca::Flow::Output,
            Flow::Input => ca::Flow::Input,
        }
    }

    fn endpoint(device: ca::DeviceInfo) -> AudioEndpoint {
        AudioEndpoint { id: device.uid, name: device.name }
    }

    pub fn list(flow: Flow) -> Result<Vec<AudioEndpoint>, &'static str> {
        Ok(ca::devices(flow_of(flow)).into_iter().map(endpoint).collect())
    }

    /// macOS has one default for each direction, whatever the role.
    pub fn defaults(flow: Flow) -> [Option<AudioEndpoint>; 3] {
        let default = ca::default_uid(flow_of(flow)).and_then(|uid| ca::device(&uid)).map(endpoint);
        [default.clone(), default.clone(), default]
    }

    pub fn set_default(_: &str, _: Role) -> Result<(), &'static str> {
        Err(orbiters_i18n::tr("the default devices change for SteamVR only, which does not run on a Mac"))
    }

    /// Nothing tells of a change here: the list is read again now and then.
    pub fn notices(_: impl Fn() + Send + Sync + 'static) -> Option<()> {
        None
    }

    pub struct Meter;

    impl Meter {
        pub fn open(_: &str) -> Option<Self> {
            None
        }

        pub fn peak(&self) -> Option<f32> {
            None
        }
    }

    pub fn play_test(id: &str) -> Result<(), String> {
        let sound = orbiters_sound::render(&orbiters_sound::sounds::REVEAL, orbiters_sound::RATE);
        ca::play_on(id, &sound)
    }
}

#[cfg(target_os = "linux")]
#[path = "linux/audio_devices.rs"]
mod imp;

#[cfg(test)]
mod tests {
    /// This computer's microphones really open and report a level, the default stays as it is. Opens them for a moment, so not with the rest.
    #[test]
    #[ignore = "opens this computer's microphones"]
    fn this_computers_microphones_report_a_level() {
        let before = defaults(Flow::Input)[0].clone();
        let meters = Meters::real();
        for _ in 0..20 {
            meters.looked_at();
            std::thread::sleep(Duration::from_millis(100));
        }
        let levels = meters.levels();
        assert!(levels.read, "it read them");
        for mic in &levels.mics {
            println!("{:?}: {:?}", mic.endpoint.name, mic.peak);
        }
        assert!(levels.mics.iter().any(|m| m.peak.is_some()), "at least one can be read");
        assert_eq!(defaults(Flow::Input)[0], before, "looking changes nothing");
    }

    use super::*;

    fn few(ids: &[&str]) -> Inputs {
        Inputs { mics: ids.iter().map(|id| AudioEndpoint { id: id.to_string(), name: id.to_string() }).collect(), default_id: ids.first().map(|s| s.to_string()), read: true }
    }

    fn until(what: &str, mut done: impl FnMut() -> bool) {
        let began = Instant::now();
        while !done() {
            assert!(began.elapsed() < Duration::from_secs(20), "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Enzo, 2026-12-23: the microphones took very long to show and none of their bars moved. They were opened one after another,
    /// and nothing showed before the last had answered: one slow driver held them all.
    #[test]
    fn one_slow_driver_holds_up_no_other_and_every_microphone_shows_at_once() {
        // The slow one answers when the test lets it.
        let (answer, wait) = std::sync::mpsc::channel::<()>();
        let wait = Mutex::new(wait);
        let meters = Meters::over(
            Arc::new(|| few(&["slow", "a", "b", "held"])),
            Arc::new(move |id| match id {
                "slow" => {
                    let _ = wait.locked().recv();
                    Some(Box::new(|| Some(0.1_f32)) as Ear)
                }
                "held" => None,
                _ => Some(Box::new(|| Some(0.5_f32)) as Ear),
            }),
        );
        let ids: Vec<String> = meters.levels().mics.iter().map(|m| m.endpoint.id.clone()).collect();
        assert_eq!(ids, ["slow", "a", "b", "held"], "all of them, before any driver answered");
        let level = |id: &str| meters.levels().mics.into_iter().find(|m| m.endpoint.id == id).unwrap();
        until("the others are heard", || {
            meters.looked_at();
            level("a").peak == Some(0.5) && level("b").peak == Some(0.5)
        });
        assert!(level("slow").opening && level("slow").peak.is_none(), "said to be opening, not that it cannot be read");
        until("the one another app holds says so", || {
            meters.looked_at();
            !level("held").opening && level("held").peak.is_none()
        });
        drop(answer);
        until("the slow one comes in the end", || {
            meters.looked_at();
            level("slow").peak == Some(0.1)
        });
    }

    /// A microphone plugged in while the page shows is heard; one that went is let go; nobody looking, they all close.
    #[test]
    fn they_follow_the_list_and_close_when_nobody_looks() {
        let list = Arc::new(Mutex::new(few(&["a"])));
        let open = Arc::new(std::sync::atomic::AtomicI32::new(0));
        struct Held(Arc<std::sync::atomic::AtomicI32>);
        impl Drop for Held {
            fn drop(&mut self) {
                self.0.fetch_sub(1, Ordering::SeqCst);
            }
        }
        let (its_list, count) = (list.clone(), open.clone());
        let meters = Meters::over(
            Arc::new(move || its_list.locked().clone()),
            Arc::new(move |_| {
                count.fetch_add(1, Ordering::SeqCst);
                let held = Held(count.clone());
                Some(Box::new(move || Some(held.0.load(Ordering::SeqCst) as f32 * 0.0 + 0.2)) as Ear)
            }),
        );
        let opened = || open.load(Ordering::SeqCst);
        let look = |n: i32| until("as many are open as are there", || {
            meters.looked_at();
            opened() == n
        });
        look(1);
        *list.locked() = few(&["a", "b", "c"]);
        look(3);
        *list.locked() = few(&["c"]);
        look(1);
        // The last look is as long ago as it takes.
        *meters.ears.seen.locked() -= METERS_CLOSE_AFTER;
        until("nobody looks: they close", || opened() == 0);
        assert_eq!(meters.levels().mics.len(), 1, "still listed");
        look(1);
        drop(meters);
        until("the page is gone: they close", || opened() == 0);
    }

    #[test]
    fn n4n0_listens_to_the_one_chosen_else_to_vrchat_s() {
        let list = few(&["default", "headset", "webcam"]);
        assert_eq!(voice_microphone(&list, "webcam", Some("headset")).as_deref(), Some("webcam"));
        assert_eq!(voice_microphone(&list, "", Some("headset")).as_deref(), Some("headset"));
        assert_eq!(voice_microphone(&list, "", None), None, "VRChat follows Windows' default: so does N4N0");
        assert_eq!(voice_microphone(&list, "unplugged", Some("headset")).as_deref(), Some("headset"), "never one that is not there");
        assert_eq!(voice_microphone(&list, "unplugged", Some("gone too")), None);
        assert_eq!(voice_microphone(&Inputs::default(), "webcam", None).as_deref(), Some("webcam"), "not listed yet: as chosen");
    }

    /// This computer's devices and defaults, read only (nothing is set):
    /// `cargo test -p orbiters-desktop --lib lists_this_computers -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn lists_this_computers_devices() {
        for flow in [Flow::Output, Flow::Input] {
            let devices = list(flow).unwrap();
            println!("{flow:?}: {devices:#?}");
            println!("defaults (console, multimedia, communications): {:#?}", defaults(flow));
            assert!(devices.iter().all(|d| !d.id.is_empty() && !d.name.is_empty()));
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_mac_changes_no_default_and_its_lists_read() {
        for flow in [Flow::Output, Flow::Input] {
            let devices = list(flow).unwrap();
            assert!(devices.iter().all(|d| !d.id.is_empty() && !d.name.is_empty()));
            let [console, multimedia, communications] = defaults(flow);
            assert_eq!(console, multimedia);
            assert_eq!(console, communications);
            if let Some(default) = console {
                assert!(devices.contains(&default), "the default is among the devices");
            }
        }
        assert!(set_default("anything", Role::Console).is_err());
        assert!(play_test("orbiters-no-such-device").is_err());
    }
}
