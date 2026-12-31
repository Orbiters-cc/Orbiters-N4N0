//! N4N0 in the tray service: `orbiters_n4n0` runs it (the companion, its menu, states, link cards, its ears, its
//! assistant's turns); this is the service's side of it. The controller is N4N0's host (its settings, what the watchers
//! know of VRChat, the snapshot N4N0's state goes into, the account, the OSC action thread, calls, 3D pictures and the
//! walk boost) and its OSC (the service's own, on this computer's loopback, and the values VRChat sent), through
//! [`Link`], which holds the controller weakly: N4N0 lives inside it.

use orbiters_core::locks::*;
use super::rest::Part;
use super::{Controller, NoticeKind, Shared};
use crate::state::{CallsStatus, N4n0Status, ProcessUsage};
use orbiters_core::account::Api;
use orbiters_core::osc::OscValue;
use orbiters_core::settings::Settings;
use orbiters_core::vrchat_log::WorldState;
use orbiters_i18n::{mark, tr};
use orbiters_n4n0::{CallRequest, Files, Host, Osc, Scene};
use orbiters_n4n0_core::text::Message;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Weak;
use std::time::{Duration, Instant};

/// Where N4N0 keeps its files: the app's (its videos and the avatars' states beside the settings). Tests never touch the
/// person's: theirs go to a folder of their own.
pub(super) fn files() -> Files {
    if cfg!(test) {
        Files::in_dir(&std::env::temp_dir().join(format!("orbiters-desktop-n4n0-test-{}", std::process::id())))
    } else {
        Files::app()
    }
}

/// The controller as N4N0's host and OSC.
pub(super) struct Link(pub(super) Weak<Controller>);

impl Link {
    /// Runs `f` with the controller while it lives (it always does while N4N0 runs, which it holds).
    fn with<R>(&self, f: impl FnOnce(&Shared) -> R) -> Option<R> {
        self.0.upgrade().map(|c| f(&c))
    }
}

impl Host for Link {
    fn with_settings(&self, read: &mut dyn FnMut(&Settings)) {
        if let Some(c) = self.0.upgrade() {
            c.with_settings(|s| read(s));
        } else {
            read(&Settings::default());
        }
    }

    fn update_settings(&self, change: &mut dyn FnMut(&mut Settings)) {
        self.with(|c| c.update_settings(|s| change(s)));
    }

    /// `n4n0-watch`, below, and the tracking note.
    fn wakes(&self) -> bool {
        true
    }

    fn scene(&self) -> Scene {
        self.with(|c| {
            let s = c.snapshot.locked();
            Scene { vrchat: s.vrchat.running, vrchat_pid: s.vrchat.pid, steamvr: s.steamvr.running }
        })
        .unwrap_or_default()
    }

    fn world(&self) -> WorldState {
        self.with(|c| (*c.snapshot.locked().vrchat.world).clone()).unwrap_or_default()
    }

    fn microphone(&self, chosen: &str) -> Option<String> {
        self.with(|c| c.voice_microphone(chosen)).flatten()
    }

    fn capturing(&self) -> bool {
        self.with(|c| c.is_capturing()).unwrap_or(false)
    }

    /// Into the snapshot, with the calls' part (published by the calls themselves) and the avatar's name (VRChat's
    /// log's, when N4N0 has none: VRChat's OSCQuery, its states), and only when it changed. N4N0's lists come as the
    /// slices it keeps: one it did not change is the snapshot's own part still, and is neither compared nor replaced.
    fn publish(&self, mut status: N4n0Status) {
        self.with(|c| {
            let member = c.member_key();
            let mut microphone = None;
            c.update_if(|s| {
                microphone = super::notify_sounds::microphone_change(s.n4n0.listening, status.listening).map(|open| (open, s.settings.sounds.clone()));
                status.calls = s.n4n0.calls.clone();
                if status.states.avatar_name.is_none() {
                    status.states.avatar_name = s.vrchat.world.avatar_name.clone();
                }
                let changed = s.n4n0 != status;
                if changed {
                    s.n4n0 = status;
                }
                // With the epoch it is of.
                let moved = s.account.member != member;
                if moved {
                    s.account.member = member;
                }
                changed || moved
            });
            // Heard with the eyes elsewhere: N4N0's microphone opened or closed.
            if let Some((open, sounds)) = microphone {
                super::notify_sounds::play_microphone(open, &sounds);
            }
        });
    }

    fn notify(&self, kind: NoticeKind, message: String) {
        self.with(|c| c.notify(kind, message));
    }

    fn account(&self) -> Option<(Api, String)> {
        self.with(|c| c.account_api().map(|(api, token)| (c.n4n0_api(api), token))).flatten()
    }

    fn identity_epoch(&self) -> u64 {
        self.with(|c| c.identity_epoch()).unwrap_or(orbiters_n4n0::FIRST_EPOCH)
    }

    fn signed_as(&self) -> orbiters_n4n0::status::SignedAs {
        self.with(|c| c.signed_as()).unwrap_or_default()
    }

    fn account_for(&self, epoch: u64) -> Option<(Api, String)> {
        self.with(|c| c.account_api_of(epoch).map(|(api, token)| (c.n4n0_api(api), token))).flatten()
    }

    /// With the VRChat account connected in Settings, when there is one (REQUEST20 4).
    fn invite_self(&self, location: &str, account: &str) -> Option<orbiters_n4n0_core::menu::InviteAnswer> {
        self.with(|c| c.previous_instance_invite(location, account)).flatten()
    }

    fn invite_account(&self) -> Option<String> {
        self.with(|c| c.previous_instance_account()).flatten()
    }

    /// On the OSC action thread, in order with the record toggle.
    fn queue(&self, action: Box<dyn FnOnce() + Send>) -> bool {
        self.with(|c| c.osc_action(move |_| action())).unwrap_or(false)
    }

    fn calls(&self) -> CallsStatus {
        self.with(|c| (*c.snapshot.locked().n4n0.calls).clone()).unwrap_or_default()
    }

    fn ringing_in(&self) -> bool {
        self.with(|c| c.call_ringing_in()).unwrap_or(false)
    }

    fn call(&self, request: CallRequest) {
        self.with(|c| match request {
            CallRequest::Contact(id) => c.call_contact(id),
            CallRequest::Answer(call) => c.call_answer(call),
            CallRequest::End(call) => c.call_end(call),
            CallRequest::Mute { call, on } => c.call_mute(call, on),
            CallRequest::Menu => c.calls_menu(),
            CallRequest::Go => {
                c.calls_go();
            }
            CallRequest::Pick(value) => c.calls_pick(value),
        });
    }

    fn photo_3d(&self) -> anyhow::Result<()> {
        self.with(|c| c.take_3d_picture()).unwrap_or(Ok(()))
    }

    fn camera_open(&self) -> Option<bool> {
        self.with(|c| c.camera_open()).flatten()
    }

    fn camera_pose_known(&self) -> bool {
        self.with(|c| c.camera_pose_known()).unwrap_or(true)
    }

    /// A video's link opened in the default browser (http or https only).
    fn watch(&self, link: &str) -> Result<(), String> {
        super::open_url(link).map_err(|e| e.to_string())
    }

    /// N4N0's menu shows its keyboard: the computer's keyboard types there while VRChat is in front.
    fn keyboard(&self, on: bool, vrchat: Option<u32>) {
        crate::keys::capture(on, vrchat);
    }

    /// Tracking smoothing: what the driver does now (Windows only).
    fn smoothing(&self) -> Option<String> {
        if !cfg!(windows) {
            return None;
        }
        self.0.upgrade().map(|c| c.tracking_note())
    }

    /// N4N0's QR code scanner: VRChat's stream camera (or Settings' Spout sender) read on a thread of its own.
    fn qr_scan(&self, events: orbiters_n4n0::QrEvents) -> Result<Box<dyn orbiters_n4n0::QrScan>, String> {
        let wanted = self.with(|c| c.with_settings(|s| s.spout_sender.clone())).unwrap_or_default();
        crate::qr::start(wanted, events)
    }

    /// N4N0's menu opened History: the captures listed again (controller/menu_shares.rs).
    fn captures_list(&self) {
        self.with(|c| c.menu_captures_list());
    }

    /// A 3D capture shared from N4N0's menu, as Photos & captures shares it (asked under N4N0's fence: the identity is the
    /// one it was asked for).
    fn share_capture(&self, ask: orbiters_n4n0_core::captures::ShareAsk) -> Result<(), String> {
        self.with(|c| c.menu_capture_share(ask, c.identity_epoch())).unwrap_or(Ok(()))
    }

    fn friends_here(&self) -> Vec<orbiters_n4n0_core::captures::Friend> {
        self.with(|c| super::vrchat_data::friends_here(&c.view()).into_iter()
            .map(|f| orbiters_n4n0_core::captures::Friend { id: f.id.clone(), name: f.name.clone() })
            .collect()).unwrap_or_default()
    }

    /// The VRChat friends for N4N0's Share to … (the member's VRChat session, else VRCX's or VRCNext's).
    fn friends(&self) -> Result<Vec<orbiters_n4n0_core::captures::Friend>, String> {
        self.with(|c| c.menu_friends()).unwrap_or_else(|| Ok(Vec::new()))
    }

    /// World feedback N4N0's menu asked: read a world's, or send the player's like, label or comment (controller/
    /// world_feedback.rs).
    fn world_feedback(&self, ask: orbiters_n4n0_core::feedback::FeedbackAsk) {
        self.with(|c| c.world_feedback_ask(ask));
    }

    /// A capture's picture: its session's thumbnail.
    fn capture_picture(&self, key: &str) -> Option<orbiters_n4n0_core::picture::Rgb> {
        super::menu_shares::capture_picture(key)
    }

    /// N4N0's assistant's intents for the app's own features (controller/assistant.rs, REQUEST20 6).
    fn assistant_facts(&self) -> orbiters_n4n0_core::intents::Facts {
        self.with(|c| c.assistant_facts()).unwrap_or_default()
    }

    fn assistant_state(&self) -> serde_json::Value {
        self.with(|c| c.assistant_state()).unwrap_or_default()
    }

    fn assistant_target(&self, intent: &orbiters_n4n0_core::intents::Intent, item: Option<&serde_json::Value>) -> Result<serde_json::Value, String> {
        self.with(|c| c.assistant_target(intent, item)).unwrap_or_else(|| Err("Orbiters - N4N0 is closing.".into())) // i18n: not shown
    }

    fn assistant_intent(
        &self,
        intent: &orbiters_n4n0_core::intents::Intent,
        item: Option<&serde_json::Value>,
        target: &serde_json::Value,
    ) -> Result<serde_json::Value, String> {
        self.with(|c| c.assistant_intent(intent, item, target)).unwrap_or_else(|| Err("Orbiters - N4N0 is closing.".into())) // i18n: not shown
    }

    /// The avatar's Walk boost radial: kept, and not sent back to the radial.
    fn walk_boost(&self, strength: f32) {
        self.with(|c| c.set_walk_boost(strength, true));
    }

    /// VRChat's `InStation`, `Seated` or `VelocityMagnitude`: the SteamVR tab's walk boost carries only while VRChat
    /// walks the avatar. Published only when what they say changes ([`motion_news`]); a new avatar says it again.
    fn phrases(&self, said: Vec<String>) {
        self.with(|c| c.senses_heard(&said));
    }

    fn motion(&self, said: Option<(&str, &OscValue)>) {
        self.with(|c| match said {
            None => {
                c.update_if(|s| s.vrchat.motion.take().is_some());
            }
            Some((name, value)) => {
                c.update_if(|s| {
                    let mut motion = s.vrchat.motion.unwrap_or_default();
                    match (name, value) {
                        ("InStation", v) => motion.in_station = v.truthy(),
                        ("Seated", v) => motion.seated = v.truthy(),
                        ("VelocityMagnitude", OscValue::Float(v)) if v.is_finite() => {
                            motion.speed = v.abs();
                            motion.speed_at_ms = Some(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis() as u64);
                        },
                        _ => return false,
                    }
                    let news = motion_news(s.vrchat.motion, motion);
                    s.vrchat.motion = Some(motion);
                    news
                });
            }
        });
    }
}

impl Osc for Link {
    /// Under the OSC lock, every bundle to the same service.
    fn send(&self, bundles: &[&[Message]]) -> Option<Vec<anyhow::Result<()>>> {
        self.with(|c| {
            c.with_osc(|o| {
                bundles
                    .iter()
                    .map(|bundle| match bundle {
                        [(address, arg)] => o.send(address, vec![arg.clone()]),
                        _ => o.send_bundle(bundle.iter().map(|(address, arg)| (address.clone(), vec![arg.clone()])).collect()),
                    })
                    .collect()
            })
        })
        .flatten()
    }

    fn vrchat_query(&self) -> Option<Option<SocketAddr>> {
        self.with(|c| c.with_osc(|o| o.vrchat_query())).flatten()
    }

    fn latest(&self, addresses: &mut dyn Iterator<Item = String>) -> HashMap<String, OscValue> {
        self.with(|c| {
            let osc = c.osc_values.locked();
            addresses.filter_map(|a| osc.latest.first(&a).map(|v| (a, v))).collect()
        })
        .unwrap_or_default()
    }

    fn vrchat_values(&self) -> Vec<(String, OscValue)> {
        self.with(|c| c.vrchat_values()).unwrap_or_default()
    }
}

/// One process as the N4N0 page's footprint reads it: its program's file name, its process number, its share of one core,
/// and its memory in MB.
#[derive(Default)]
pub(crate) struct Seen<'a> {
    pub name: &'a str,
    pub pid: u32,
    pub cpu: f32,
    pub memory: f32,
    #[cfg(target_os = "macos")]
    pub threads: u32,
}

impl<'a> From<&'a crate::perf::ProcUse> for Seen<'a> {
    fn from(p: &'a crate::perf::ProcUse) -> Self {
        Self {
            name: &p.name, pid: p.pid, cpu: p.cpu, memory: p.private_working_mb,
            #[cfg(target_os = "macos")]
            threads: p.threads,
        }
    }
}

/// The N4N0 page's footprint rows (batch 1130 O: "almost 500 MB seems like a lot"). First Orbiters - N4N0 as a whole: this
/// process (`own`, the service) and every program it started that still runs (`started`, [`crate::children::running`]),
/// whatever their names, and nothing else (a second copy, a developer's bench); then each of those by what it is, under
/// it; then VRChat. The memory is what the system calls the process's own: on Windows Task Manager's "Memory", the private
/// working set. A whole working set (what the row showed before) also counts the pages of the system's DLLs and the GPU
/// driver every program shares, and read some 2.5 times the private one for the window (measured: 229 MB against 73).
///
/// Round 5: with `gpu` (a footprint panel shows), each row also says its share of the graphics card and its memory there.
///
/// Batch 1208: also the graphics card shown beside VRChat ([`crate::perf::gpu::GpuNow::shown`]: the one VRChat renders on) and
/// the shares there of N4N0's processes and of VRChat's, for the Live view; and how many VRChats run (their figures added).
fn footprint<'a>(processes: impl Iterator<Item = Seen<'a>>, own: u32, started: &[(u32, &str)], gpu: Option<&crate::perf::gpu::GpuNow>) -> Footprint {
    /// Each kind of process of ours as the footprint names it, in its order, and the role [`crate::children::start`] gave it
    /// (none: this process, the service); what is not here is a helper.
    const PARTS: [&str; 10] = [
        mark("Window"),
        mark("Background service"),
        mark("SteamVR overlay"),
        mark("Panels beside VRChat's menus"),
        mark("Capture worker"),
        mark("N4N0's ears"),
        mark("Calls"),
        mark("Reconstruction"),
        mark("Bridge add-on"),
        mark("Avatar on the desktop"),
    ];
    const ROLES: [&str; 10] = [
        "window",
        "",
        "overlay",
        "orbit-desktop",
        "capture worker", // i18n: not shown (a process's role, as children::start names it)
        "voice worker", // i18n: not shown (a process's role, as children::start names it)
        "call worker", // i18n: not shown (a process's role, as children::start names it)
        "reconstruction",
        crate::addon::run::ROLE,
        super::buddy::ROLE,
    ];
    let mut ours: Vec<(usize, u32, f32, f32)> = Vec::new();
    let mut vrchat: Vec<(u32, f32, f32)> = Vec::new();
    #[cfg(target_os = "macos")]
    let mut threads = std::collections::BTreeMap::new();
    for p in processes {
        #[cfg(target_os = "macos")]
        threads.insert(p.pid, p.threads);
        let role = if p.pid == own { Some("") } else { started.iter().find(|(pid, _)| *pid == p.pid).map(|(_, r)| *r) };
        match role {
            Some(role) => {
                let part = ROLES.iter().position(|r| *r == role).unwrap_or(PARTS.len());
                ours.push((part, p.pid, p.cpu, p.memory));
            }
            None if p.name.eq_ignore_ascii_case("vrchat.exe") || p.name.eq_ignore_ascii_case("vrchat") => vrchat.push((p.pid, p.cpu, p.memory)),
            None => {}
        }
    }
    // A row's share of the graphics card: its processes' together (none without the counters).
    let on_gpu = |pids: &[u32]| gpu.map(|g| (g.of(pids).0, g.memory_of(pids)));
    let on_shared = |pids: &[u32]| gpu.map(|g| g.shared_of(pids));
    let row = |name: String, role: &str, cpu: f32, memory: f32, part: bool, pids: &[u32]| {
        let gpu = on_gpu(pids);
        let shared = on_shared(pids);
        ProcessUsage {
            #[cfg(target_os = "macos")]
            threads: pids.iter().filter_map(|pid| threads.get(pid)).sum(),
            name, cpu_percent: cpu, memory_mb: memory, part, role: role.to_string(), gpu_percent: gpu.map(|g| g.0), gpu_mb: gpu.and_then(|g| g.1), gpu_shared_mb: shared,
        }
    };
    let mut usage = Vec::new();
    if !ours.is_empty() {
        let total = ours.iter().fold((0.0f32, 0.0f32), |(c, m), p| (c + p.2, m + p.3));
        let pids: Vec<u32> = ours.iter().map(|p| p.1).collect();
        usage.push(row("Orbiters - N4N0".to_string(), "orbiters", total.0, total.1, false, &pids));
        for i in 0..=PARTS.len() {
            let these: Vec<_> = ours.iter().filter(|p| p.0 == i).collect();
            if these.is_empty() {
                continue;
            }
            let (cpu, memory) = these.iter().fold((0.0f32, 0.0f32), |(c, m), p| (c + p.2, m + p.3));
            let name = PARTS.get(i).map_or_else(|| tr("Helpers"), |label| tr(label));
            let pids: Vec<u32> = these.iter().map(|p| p.1).collect();
            usage.push(row(name.to_string(), ROLES.get(i).copied().unwrap_or("helpers"), cpu, memory, true, &pids));
        }
    }
    if !vrchat.is_empty() {
        let (cpu, memory) = vrchat.iter().fold((0.0f32, 0.0f32), |(c, m), p| (c + p.1, m + p.2));
        let pids: Vec<u32> = vrchat.iter().map(|p| p.0).collect();
        // Several (a second account's, a test's): their figures together, and said.
        let name = if vrchat.len() > 1 { orbiters_i18n::tr!("VRChat ({count} together)", count = vrchat.len()) } else { "VRChat".to_string() };
        usage.push(row(name, "vrchat", cpu, memory, false, &pids));
    }
    let ours: Vec<u32> = ours.iter().map(|p| p.1).collect();
    let vrchats: Vec<u32> = vrchat.iter().map(|p| p.0).collect();
    Footprint { rows: usage, card: gpu.and_then(|g| g.shown(&vrchats, &ours)), vrchats: vrchat.len() }
}

/// What a reading of the processes gives ([`footprint`]).
#[derive(Clone, Debug, Default)]
struct Footprint {
    rows: Vec<ProcessUsage>,
    /// The graphics card shown beside VRChat, and the shares there (with the counters only).
    card: Option<crate::perf::gpu::ShownCard>,
    /// VRChat's processes running.
    vrchats: usize,
}

/// Until when (Unix ms) a footprint panel asked for the graphics card and the whole computer ([`Controller::watch_footprint`]).
static FOOTPRINT_WATCHED_UNTIL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn unix_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

/// A footprint panel shows (it asks every two seconds while it does).
fn footprint_watched() -> bool {
    FOOTPRINT_WATCHED_UNTIL.load(std::sync::atomic::Ordering::Relaxed) > unix_ms()
}

/// Until when (Unix ms) the Translation page asked for its model's memory line ([`Controller::watch_translation`]).
static TRANSLATION_WATCHED_UNTIL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The Translation page shows (it asks every second while it does): the same rows, every second, the graphics card with
/// them (batch 1203: "Translation model: N MB in memory", its processor and graphics card shares).
fn translation_watched() -> bool {
    TRANSLATION_WATCHED_UNTIL.load(std::sync::atomic::Ordering::Relaxed) > unix_ms()
}

/// Until when (Unix ms) the N4N0 page's Live view asked for its points ([`Controller::watch_live`]).
static LIVE_WATCHED_UNTIL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The Live view shows (it asks every second while it does): a point a second, the graphics card with it (`crate::perf::live`).
fn live_watched() -> bool {
    LIVE_WATCHED_UNTIL.load(std::sync::atomic::Ordering::Relaxed) > unix_ms()
}

/// Whether any panel that shows the processes' figures holds its lease: the footprint card or sheet, the Translation page, the
/// Live view. Nothing else shows them, so nothing else has them read (batch 1215: a window open on another page read and
/// published them every 3 s, 19 to 24 publishes a minute at rest).
fn resources_watched() -> bool {
    footprint_watched() || translation_watched() || live_watched()
}

/// The name of the loop that reads the processes' figures (its wake-ups are counted under it).
const RESOURCES: &str = "n4n0-resources";

/// The whole computer now: its processor since `times` (the last look's, kept for the next), memory, graphics card.
fn machine_now(times: &mut Option<(u64, u64)>, gpu: Option<&crate::perf::gpu::GpuNow>, gpu_missing: bool) -> crate::parts::footprint::Machine {
    let now = crate::perf::system_times();
    let cpu_percent = match (times.as_ref(), now) {
        (Some((busy0, total0)), Some((busy, total))) if total > *total0 => Some((busy.saturating_sub(*busy0)) as f32 / (total - total0) as f32 * 100.0),
        _ => None,
    };
    *times = now;
    let memory = crate::perf::memory_mb();
    crate::parts::footprint::Machine {
        cores: std::thread::available_parallelism().map_or(1, |n| n.get()) as u16,
        cpu_percent,
        memory_total_mb: memory.map(|m| m.0),
        memory_used_mb: memory.map(|m| m.0 - m.1),
        gpu_percent: gpu.map(|g| g.system),
        vram_used_mb: gpu.map(|g| g.vram_used_mb),
        watched: true,
        gpu_unavailable: gpu_missing,
        ..Default::default()
    }
}

impl Controller {
    /// A footprint panel shows (the window's card, the overlay's sheet): the graphics card and the whole computer are
    /// measured for the next six seconds; the panel asks again every two while it shows.
    pub fn watch_footprint(&self) {
        let was = resources_watched();
        FOOTPRINT_WATCHED_UNTIL.store(unix_ms() + 6_000, std::sync::atomic::Ordering::Relaxed);
        self.resources_asked(was);
    }

    /// A panel began to show the processes' figures: the loop that reads them, asleep while nobody looked, reads at once.
    fn resources_asked(&self, was: bool) {
        if !was {
            self.rests.wake(RESOURCES);
        }
    }

    /// The Translation page shows: its process rows are read every second for the next three seconds; the page asks again
    /// every second while it shows.
    pub fn watch_translation(&self) {
        let was = resources_watched();
        TRANSLATION_WATCHED_UNTIL.store(unix_ms() + 3_000, std::sync::atomic::Ordering::Relaxed);
        self.resources_asked(was);
    }

    /// The N4N0 page's Live view shows: the processes and the graphics card are read every second for the next three seconds,
    /// each reading a point of the view, and the loops send their seconds; the view asks again every second while it shows.
    pub fn watch_live(&self) {
        let was = resources_watched();
        LIVE_WATCHED_UNTIL.store(unix_ms() + 3_000, std::sync::atomic::Ordering::Relaxed);
        self.resources_asked(was);
    }

    /// A page that shows the graphs misses points: they are handed out at once, not at the next one.
    pub fn live_whole(&self) {
        self.recorder.locked().ask_whole();
        self.rests.wake(RESOURCES);
    }

    /// A loop's last second came (the overlay's, the desktop panels', the window's), for the recording's next point.
    pub fn live_turns(&self, turns: crate::perf::live::LiveTurns) {
        self.recorder.locked().note(Instant::now(), turns);
    }

    /// The points recorded since the start, and what one took on average (`--idle-service`).
    pub fn recording_cost(&self) -> (u32, Duration) {
        self.recorder.locked().cost_in_all()
    }

    /// The watchers looked at the processes, and no page shows the figures (their own loop records then): a point of the recording
    /// rides on that look when one is due (`crate::perf::recorder`).
    pub(super) fn record_unwatched(&self) {
        if !resources_watched() {
            self.record(self.unwatched_every());
        }
    }

    /// How often a point is recorded while nobody looks at the figures.
    pub(super) fn unwatched_every(&self) -> Duration {
        use crate::perf::recorder::{AT_REST, BESIDE};
        let beside = {
            let snap = self.view();
            snap.vrchat.running || snap.steamvr.running
        } || self.shown();
        if beside { BESIDE } else { AT_REST }
    }

    /// Whether the computer has heavy work to do for others, by the last points of the recording ([`crate::perf::load`]).
    pub(crate) fn heavy_load(&self) -> bool {
        self.recorder.locked().load.heavy()
    }

    /// A point of the recording when one is due at a cadence of `every`: the processes, the whole computer, the graphics card and the
    /// loops' frame times. What was read, for a page that shows it; none when none was due, or when this look is only the one to count
    /// the next from.
    fn record(&self, every: Duration) -> Option<(Footprint, crate::parts::footprint::Machine)> {
        let mut recorder = self.recorder.locked();
        let now = Instant::now();
        if !recorder.due(now, every) {
            return None;
        }
        let first = recorder.stale(now, every);
        let over = recorder.before.as_ref().map(|b| now.saturating_duration_since(b.at));
        let gpu = recorder.graphics(now);
        let missing = recorder.gpu_missing();
        let mut machine = machine_now(&mut recorder.times, gpu.as_ref(), missing);
        let read = self.read_processes(&mut recorder, first, gpu.as_ref())?;
        // What others ask of the computer: the avatar out on the desktop makes way for it. (Whichever card it is on: the one shown changes as
        // the avatar's own memory goes.)
        if let Some(over) = over {
            let avatar: Vec<u32> = crate::children::running().into_iter().filter(|(_, role)| *role == super::buddy::ROLE).map(|(pid, _)| pid).collect();
            let its = read.rows.iter().filter(|r| r.part && r.role == super::buddy::ROLE).map(|r| r.cpu_percent).sum::<f32>() / crate::perf::cores();
            recorder.load.point(machine.cpu_percent.map(|c| (c - its).max(0.0)), gpu.as_ref().map(|g| g.of_others(&avatar)), over);
        }
        // The whole card is the one shown beside VRChat, named (two cards are never added together).
        if let Some(card) = &read.card {
            machine.gpu_percent = Some(card.whole);
            machine.vram_used_mb = card.vram_mb.or(machine.vram_used_mb);
            machine.gpu_card = card.name.clone();
            machine.gpu_card_of_vrchat = card.of_vrchat;
        }
        machine.vrchats = read.vrchats as u16;
        machine.live_every_ms = every.as_millis() as u32;
        let turns = recorder.turns(now, || crate::perf::keeper().locked().loop_now(now));
        let point = crate::perf::live::point(recorder.next_seq(), unix_ms(), &read.rows, &machine, crate::perf::cores(), turns.as_ref(), read.card.as_ref(), every.as_millis() as u32);
        recorder.push(now, every, point);
        recorder.cost(now.elapsed());
        Some((read, machine))
    }
}

/// When a motion of VRChat's was last handed out only for its speed (milliseconds since 1970), see [`motion_news`].
static SPEED_HANDED_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Whether a motion VRChat said is worth handing the state out for (it is kept either way): a station or a seat, or the
/// speed crossing what Fast walk tells apart (still under 0.15 m/s, walking from 0.4), at once; another speed at most four
/// times a second. VRChat says `VelocityMagnitude` at its frame rate while the avatar moves, and each one, its time
/// changing, published the whole state (N-friend-lag).
fn motion_news(before: Option<crate::state::AvatarMotion>, now: crate::state::AvatarMotion) -> bool {
    use std::sync::atomic::Ordering;
    let Some(before) = before else { return true };
    if crate::perf::old_publishing() {
        return before != now;
    }
    let class = |speed: f32| if !speed.is_finite() { 3 } else if speed < 0.15 { 0 } else if speed < 0.4 { 1 } else { 2 };
    if before.in_station != now.in_station || before.seated != now.seated || class(before.speed) != class(now.speed) || before.speed_at_ms.is_some() != now.speed_at_ms.is_some() {
        if let Some(at) = now.speed_at_ms {
            SPEED_HANDED_MS.store(at, Ordering::Relaxed);
        }
        return true;
    }
    if before.speed == now.speed {
        return false;
    }
    let at = now.speed_at_ms.unwrap_or(0);
    if at.saturating_sub(SPEED_HANDED_MS.load(Ordering::Relaxed)) < 250 {
        return false;
    }
    SPEED_HANDED_MS.store(at, Ordering::Relaxed);
    true
}

/// How often the world performance summaries still waiting are looked at.
const PERFORMANCE_EVERY: Duration = Duration::from_secs(60);

impl Controller {
    /// The Orbiters N4N0's requests go to: the account's environment (`api`), or in a test the stand-in it named.
    fn n4n0_api(&self, api: Api) -> Api {
        #[cfg(test)]
        if let Some(base) = self.n4n0_orbiters.lock().unwrap().clone() {
            return Api::at(&base);
        }
        api
    }

    /// N4N0 starts, with the service's own watch beside it: the footprint of Orbiters' processes and VRChat's (the N4N0
    /// page's), the world performance summaries still waiting (VRChat closed before they were sent), and the 3D captures
    /// its menu shows.
    pub(super) fn start_n4n0(self: &Shared) {
        use super::scheduler::{Lane, Step};
        self.n4n0.start();
        self.schedule_with(
            Lane::Local,
            "n4n0-watch",
            |s| (Part::of(&s.settings), s.vrchat.running, s.vrchat.pid, s.steamvr.running, Part::of(&s.vrchat.world), Part::of(&s.n4n0.calls), Part::of(&s.account), Part::of(&s.mics)),
            false,
            move |ctl| {
                if ctl.n4n0.stopped() {
                    return Step::Done;
                }
                ctl.n4n0.look();
                Step::Wait(None)
            },
        );
        self.start_resources();
    }

    /// The microphone for N4N0 and its calls ([`Host::microphone`]): the one `chosen` while it is plugged in, else VRChat's own by the
    /// name its log gives, among those listed ([`crate::audio_devices::inputs`]).
    pub(super) fn voice_microphone(&self, chosen: &str) -> Option<String> {
        let vrchat = self.snapshot.locked().vrchat.world.microphone.clone();
        crate::audio_devices::voice_microphone(&crate::audio_devices::inputs(), chosen, vrchat.as_deref())
    }

    /// The microphones as Windows lists them, for the whole app (`Snapshot::mics`), as they come and go.
    #[cfg(windows)]
    pub(super) fn follow_microphones(self: &Shared) {
        let ctl = std::sync::Arc::downgrade(self);
        crate::audio_devices::on_inputs(move |inputs| {
            let Some(ctl) = ctl.upgrade() else { return };
            let mics = inputs.mics.iter().map(|m| orbiters_core::protocol::AudioDeviceInfo { id: m.id.clone(), name: m.name.clone(), default: inputs.default_id.as_deref() == Some(m.id.as_str()) }).collect();
            ctl.update_if(|s| s.mics.set(mics));
        });
        crate::audio_devices::keep_listed();
    }

    /// The footprint of Orbiters' processes and VRChat's while a panel shows it (nobody looking, the watchers record it:
    /// [`Controller::record_unwatched`]), and the world performance summaries.
    pub(super) fn start_resources(self: &Shared) {
        use super::scheduler::{Lane, Step};
        // Whether the figures stand in the state, and when the world performance summaries were last tried.
        let (mut published, mut sent): (bool, Option<Instant>) = (false, None);
        self.schedule(
            Lane::Local,
            RESOURCES,
            |s| {
                let games = (s.vrchat.running, s.steamvr.running);
                (games, Part::of(&s.capture), s.reconstruction.is_some(), Part::of(&s.reconstruct_queue), Part::of(&s.capture_shares), s.settings.world_performance)
            },
            move |ctl| {
                if ctl.n4n0.stopped() {
                    return Step::Done;
                }
                let live = live_watched();
                let fast = translation_watched() || live;
                let watched = footprint_watched() || fast;
                // Published only while a panel that shows the figures holds its lease (batch 1215); a window or an overlay linked is
                // not enough: on another page it showed none of them and still had them published every 3 s.
                if !watched && std::mem::take(&mut published) {
                    // Nobody looks any more: no figure is left to stand for later.
                    ctl.n4n0.set_resources(Vec::new());
                    ctl.update(|s| s.footprint = Default::default());
                }
                // A footprint panel: every two seconds. Beside a game on a Mac, as when nobody looks: a point takes 0.3 ms there (2026-12-27), publishing it more.
                let every = if ctl.game_on_this_mac() { crate::perf::recorder::BESIDE } else { Duration::from_secs(if fast { 1 } else { 2 }) };
                let mut primed = false;
                if watched {
                    if let Some((read, mut machine)) = ctl.record(every) {
                        published = true;
                        ctl.n4n0.set_resources(read.rows);
                        machine.live = true;
                        machine.tail = ctl.recorder.locked().handed();
                        ctl.update(|s| s.footprint = machine);
                    } else if ctl.recorder.locked().whole_asked() {
                        // A page just opened between two points: what was recorded, at once.
                        published = true;
                        let tail = ctl.recorder.locked().handed();
                        if !tail.is_empty() {
                            ctl.update(|s| {
                                s.footprint.live = true;
                                s.footprint.live_every_ms = every.as_millis() as u32;
                                s.footprint.tail = tail;
                            });
                        }
                    }
                    primed = !ctl.recorder.locked().made();
                }
                // Where the 3D captures N4N0's menu shows stand (their recording, 3D view and shares).
                let captures = ctl.menu_captures_tick();
                let snap = ctl.view();
                let busy = ctl.shown() || captures || snap.vrchat.running || snap.steamvr.running;
                let performance = snap.settings.world_performance;
                drop(snap);
                if performance && (!busy || sent.is_none_or(|at| at.elapsed() >= PERFORMANCE_EVERY)) {
                    sent = Some(Instant::now());
                    ctl.performance_send_if_due(false);
                }
                // A first look only takes the scan to compare with: the second follows soon, so a panel that just opened fills at once.
                Step::Wait(if fast || primed { Some(Duration::from_millis(250)) } else if busy { Some(Duration::from_secs(1)) } else { (performance && ctl.performance_waits()).then_some(PERFORMANCE_EVERY) })
            },
        );
    }

    /// What the window and the overlay ask of N4N0.
    pub fn n4n0_command(self: &Shared, command: crate::ipc::N4n0Command) {
        self.n4n0.command(command);
    }

    /// The Talk button of the window, or of the overlay (`overlay`), from the service's link with it.
    /// `press`: which press a release ends.
    pub fn n4n0_app_talk(self: &Shared, down: bool, overlay: bool, stamp: Option<orbiters_n4n0::Stamp>, press: Option<u64>) {
        self.n4n0.app_talk(down, overlay, stamp, press);
    }

    /// The window or the overlay went away: a Talk button it held is let go without its sentence, and the overlay's menu
    /// is closed.
    pub fn n4n0_link_closed(self: &Shared, overlay: bool) {
        self.n4n0.link_closed(overlay);
    }

    /// Shows `text` on N4N0's panel (nothing without the prop).
    pub(super) fn n4n0_say(&self, text: &str) {
        self.n4n0.say(text);
    }

    /// The panel shows `text` at once for the owner ([`orbiters_n4n0::runtime::N4n0::say_quick`]).
    pub(super) fn n4n0_say_quick(&self, text: &str) {
        self.n4n0.say_quick(text);
    }

    /// The processes since the last look, from one `NtQuerySystemInformation` call (`perf::scan_cached`, shared with the watchers and
    /// the self-check) instead of sysinfo's refresh, which opened every process: 8 ms a look instead of 61 ms with 494 processes on
    /// Enzo's PC (N-friend-lag, measured). None at a `first` look, which only takes the
    /// scan to compare with.
    #[cfg(any(windows, target_os = "macos"))]
    fn read_processes(&self, recorder: &mut crate::perf::recorder::Recorder, first: bool, gpu: Option<&crate::perf::gpu::GpuNow>) -> Option<Footprint> {
        use crate::perf::recorder::Look;
        let now = Instant::now();
        // The second sample comes after 250 ms. Reusing an 800 ms old scan would show zero CPU.
        #[cfg(target_os = "macos")]
        let scan = crate::perf::scan_fresh();
        #[cfg(windows)]
        let scan = crate::perf::scan_cached(Duration::from_millis(800));
        let before = recorder.before.replace(Look { at: now, scan: std::sync::Arc::clone(&scan) }).filter(|_| !first)?;
        let used = crate::perf::uses(&before.scan, &scan, now.duration_since(before.at).as_secs_f32());
        Some(footprint(used.iter().map(Seen::from), std::process::id(), &crate::children::running(), gpu))
    }

    /// CPU and memory of Orbiters' processes and VRChat's. sysinfo's memory is the resident set here.
    #[cfg(not(any(windows, target_os = "macos")))]
    fn read_processes(&self, recorder: &mut crate::perf::recorder::Recorder, _first: bool, _gpu: Option<&crate::perf::gpu::GpuNow>) -> Option<Footprint> {
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate};
        let system = recorder.system.get_or_insert_with(sysinfo::System::new);
        system.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing().without_tasks().with_cpu().with_memory()); // not on Windows
        let processes: Vec<(String, u32, f32, f32)> =
            system.processes().iter().map(|(pid, p)| (p.name().to_string_lossy().into_owned(), pid.as_u32(), p.cpu_usage(), p.memory() as f32 / (1024.0 * 1024.0))).collect();
        Some(footprint(processes.iter().map(|(n, pid, c, m)| Seen { name: n, pid: *pid, cpu: *c, memory: *m, ..Default::default() }), std::process::id(), &crate::children::running(), None))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_core::osc::{OscEvent, PARAMETERS_PREFIX};
    use std::time::Instant;

    /// Batch 1215 item 2: a window linked on a page that shows no figure of the processes has them neither read nor published (before:
    /// a scan and a publish every 3 s, 19 to 24 publishes a minute in publishes.log at rest); a panel that shows them gets its first
    /// figures within a second of asking. In its own process: the leases are the process's.
    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn processes_are_read_only_while_a_panel_shows_them() {
        const CHILD: &str = "ORBITERS_RESOURCES_TEST_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let result = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "controller::n4n0::tests::processes_are_read_only_while_a_panel_shows_them", "--nocapture"])
                .env(CHILD, "1")
                .output()
                .unwrap();
            println!("{}", String::from_utf8_lossy(&result.stdout));
            assert!(result.status.success(), "{} {}", String::from_utf8_lossy(&result.stdout), String::from_utf8_lossy(&result.stderr));
            return;
        }
        let mut settings = Settings::default();
        settings.osc.enabled = false;
        let ctl = Controller::new(settings);
        let window = crate::mailbox::Mailbox::new(true);
        ctl.subscribe(window.clone());
        assert!(ctl.shown(), "a window is linked");
        ctl.start_resources();
        let rows = || ctl.view().n4n0.resources.len();
        let turns = || ctl.wake_ups().get(RESOURCES).copied().unwrap_or(0);
        // Four turns of the loop, further apart than two looks: the first would take a look, the next publish the figures.
        for turn in 1..=4 {
            let since = Instant::now();
            while turns() < turn {
                assert!(since.elapsed() < Duration::from_secs(60), "the loop takes no turn");
                ctl.rests.wake(RESOURCES);
                std::thread::sleep(Duration::from_millis(20));
            }
            std::thread::sleep(Duration::from_millis(300));
        }
        assert_eq!(rows(), 0, "nothing read or published while no panel shows the figures");
        // "At once" is counted in the loop's turns, not in the computer's time (batch 1214 y14: no row within 5 s with the
        // desktop suite at twice its time): asking wakes the loop out of its rest, that turn takes the first look, the next
        // one (after its 250 ms) the second, and the figures are published. The panel asks again every two seconds while
        // it shows, as the card does; the clock is only against a hang.
        let (asked, before) = (Instant::now(), turns());
        ctl.watch_footprint();
        let mut renewed = Instant::now();
        while rows() == 0 {
            assert!(asked.elapsed() < Duration::from_secs(60), "the panel's figures never came ({} turns)", turns() - before);
            if renewed.elapsed() >= Duration::from_secs(2) {
                ctl.watch_footprint();
                renewed = Instant::now();
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        #[cfg(target_os = "macos")]
        {
            let snap = ctl.view();
            let service = snap.n4n0.resources.iter().find(|r| r.role.is_empty()).unwrap();
            assert!(service.memory_mb > 0.0 && service.threads > 0);
            assert!(service.gpu_mb.is_none() && service.gpu_shared_mb.is_none());
        }
        let took = turns() - before;
        println!("footprint card: {} rows after {:?}, {took} turns of the loop", rows(), asked.elapsed());
        assert!(took <= 4, "at once: the woken turn's look and the next turn's, not the loop's rest: {took} turns");
        ctl.n4n0.shutdown();
        ctl.rests.wake_all();
        window.close();
    }

    /// N4N0 lives in the controller: what VRChat sends reaches it, its state lands in the snapshot (the calls' part
    /// kept), and quitting closes N4N0's screen while OSC still runs.
    #[test]
    fn n4n0_runs_inside_the_controller() {
        let stand_in = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        stand_in.set_read_timeout(Some(Duration::from_millis(100))).unwrap();
        let mut settings = Settings::default();
        settings.osc.vrchat_port = stand_in.local_addr().unwrap().port();
        let ctl = Controller::new(settings);
        ctl.start_osc_with(false);
        // The calls' part of the snapshot stays the calls' own.
        ctl.update(|s| s.n4n0.calls.menu_open = true);
        ctl.n4n0.say("nothing to show: no prop");
        ctl.n4n0_command(crate::ipc::N4n0Command::TestFace { face: Some(crate::state::N4n0Face::Happy) });
        let n4n0 = ctl.view().n4n0.clone();
        assert_eq!(n4n0.test_face, Some(crate::state::N4n0Face::Happy), "published into the snapshot");
        assert!(n4n0.calls.menu_open, "the calls' part kept");
        // An avatar parameter and an avatar change go to N4N0, and the values VRChat sent are kept for it.
        let mut events = vec![
            OscEvent::Parameter { name: "AFK".into(), value: OscValue::Bool(true) },
            OscEvent::Parameter { name: "Seated".into(), value: OscValue::Bool(true) },
        ];
        ctl.on_osc_events(&mut events, 5, "OrbitersRecord");
        assert_eq!(ctl.view().vrchat.motion.map(|m| m.seated), Some(true), "the avatar's motion, the walk boost's");
        assert_eq!(Link(std::sync::Arc::downgrade(&ctl)).latest(&mut std::iter::once(format!("{PARAMETERS_PREFIX}AFK"))).len(), 1);
        let mut change = vec![OscEvent::AvatarChanged { id: "avtr_ctl".into() }];
        ctl.on_osc_events(&mut change, 6, "OrbitersRecord");
        assert!(ctl.view().vrchat.motion.is_none(), "a new avatar says how it moves again");
        // Quitting sends N4N0's screen off before OSC stops.
        let started = Instant::now();
        ctl.shutdown();
        let mut buf = [0u8; 1024];
        let mut offs = Vec::new();
        let screen = format!("{PARAMETERS_PREFIX}{}", orbiters_contracts::n4n0::params::SCREEN_OPEN);
        // Until the screen's off is in; the clock is only against a hang.
        while !offs.contains(&screen) && started.elapsed() < Duration::from_secs(10) {
            if let Ok(n) = orbiters_core::osc::hear(&stand_in, &mut buf) {
                if let Ok((_, rosc::OscPacket::Bundle(b))) = rosc::decoder::decode_udp(&buf[..n]) {
                    offs.extend(b.content.into_iter().filter_map(|p| match p {
                        rosc::OscPacket::Message(m) => Some(m.addr),
                        _ => None,
                    }));
                }
            }
        }
        assert!(offs.contains(&screen), "{offs:?}");
    }
}

#[cfg(test)]
mod motion_news_tests {
    use super::motion_news;
    use crate::state::AvatarMotion;

    /// N-friend-lag: VRChat says `VelocityMagnitude` every frame while walking; the state goes out four times a second
    /// for it, and at once when Fast walk's reading of it changes (still, between, walking) or a station or seat does.
    #[test]
    fn walking_hands_its_speed_out_four_times_a_second_not_at_vrchats_frame_rate() {
        let m = |speed: f32, at: u64| AvatarMotion { speed, speed_at_ms: Some(at), ..Default::default() };
        let base = 40_000_000_000u64;
        let mut before = Some(m(1.0, base));
        let mut handed = 0;
        for f in 1..=90u64 {
            let now = m(1.0 + f as f32 * 0.001, base + f * 11);
            handed += motion_news(before, now) as u32;
            before = Some(now);
        }
        assert!((3..=5).contains(&handed), "{handed} in a second at 90 Hz");
        let last = before.unwrap();
        assert!(motion_news(before, m(0.05, last.speed_at_ms.unwrap() + 1)), "stopping is said at once");
        assert!(motion_news(Some(m(0.05, 1)), AvatarMotion { in_station: true, ..m(0.05, 2) }), "a station at once");
        assert!(!motion_news(Some(m(0.05, 1)), m(0.05, 2)), "the same speed again is nothing new");
        assert!(motion_news(None, m(0.0, 1)), "the first is news");
    }
}

#[cfg(test)]
mod footprint_tests {
    use super::Seen;

    /// The N4N0 page's footprint (batch 1130 O): Orbiters - N4N0 is this process and every program it started, whatever their
    /// names, and only them (another copy of the program is not counted), each also on a row of its own by what it is, under
    /// it; VRChat after.
    #[test]
    fn the_footprint_counts_the_app_s_own_processes_by_what_they_are() {
        let seen = [
            Seen { name: "orbiters-desktop.exe", pid: 10, cpu: 1.5, memory: 40.0, ..Default::default() },
            Seen { name: "Orbiters-Desktop.exe", pid: 11, cpu: 0.5, memory: 150.0, ..Default::default() },
            Seen { name: "orbiters-capture.exe", pid: 12, cpu: 0.0, memory: 2.0, ..Default::default() },
            Seen { name: "orbiters-desktop.exe", pid: 13, cpu: 0.0, memory: 3.0, ..Default::default() },
            Seen { name: "orbiters-desktop.exe", pid: 99, cpu: 9.0, memory: 900.0, ..Default::default() },
            Seen { name: "VRChat.exe", pid: 20, cpu: 60.0, memory: 7000.0, ..Default::default() },
            Seen { name: "other.exe", pid: 21, cpu: 99.0, memory: 1.0, ..Default::default() },
        ];
        let rows = super::footprint(seen.into_iter(), 10, &[(11, "window"), (12, "capture worker"), (13, "input guard")], None).rows;
        let got: Vec<(String, f32, f32, bool)> = rows.iter().map(|r| (r.name.clone(), r.cpu_percent, r.memory_mb, r.part)).collect();
        assert_eq!(
            got,
            vec![
                ("Orbiters - N4N0".to_string(), 2.0, 195.0, false),
                ("Window".to_string(), 0.5, 150.0, true),
                ("Background service".to_string(), 1.5, 40.0, true),
                ("Capture worker".to_string(), 0.0, 2.0, true),
                ("Helpers".to_string(), 0.0, 3.0, true),
                ("VRChat".to_string(), 60.0, 7000.0, false),
            ]
        );
    }

    /// Round 5: with the graphics card's counters (a footprint panel shows), each row says its processes' share of the card and
    /// their memory there, VRChat's too; without them, nothing is made up. Each row also says what it is (the voice worker's
    /// row is the one that holds the speech models).
    #[test]
    fn the_footprint_says_the_graphics_card_only_when_it_was_measured() {
        let seen = || [
            Seen { name: "orbiters-desktop.exe", pid: 10, cpu: 1.0, memory: 40.0, ..Default::default() },
            Seen { name: "orbiters-desktop.exe", pid: 11, cpu: 1.0, memory: 150.0, ..Default::default() },
            Seen { name: "orbiters-voice.exe", pid: 14, cpu: 0.0, memory: 1000.0, ..Default::default() },
            Seen { name: "VRChat.exe", pid: 20, cpu: 60.0, memory: 7000.0, ..Default::default() },
        ];
        let started = [(11, "window"), (14, "voice worker")];
        let card = "luid_0x00000000_0x0000BBBB_phys_0";
        let engine = |pid: u32, percent: f32| (pid, format!("{card}_eng_0"), percent);
        let gpu = crate::perf::gpu::GpuNow {
            system: 70.0,
            vram_used_mb: 9000.0,
            by_pid: [(11, (3.0, 120.0)), (14, (0.5, 10.0)), (20, (55.0, 5000.0))].into_iter().collect(),
            engines: vec![engine(11, 3.0), engine(14, 0.5), engine(20, 55.0)],
            memory: vec![(20, card.to_string(), 5000.0)],
            ..Default::default()
        };
        let read = super::footprint(seen().into_iter(), 10, &started, Some(&gpu));
        let rows = read.rows;
        let got: Vec<(&str, &str, Option<f32>, Option<f32>)> = rows.iter().map(|r| (r.name.as_str(), r.role.as_str(), r.gpu_percent, r.gpu_mb)).collect();
        assert_eq!(
            got,
            vec![
                ("Orbiters - N4N0", "orbiters", Some(3.5), Some(130.0)),
                ("Window", "window", Some(3.0), Some(120.0)),
                ("Background service", "", Some(0.0), Some(0.0)),
                ("N4N0's ears", "voice worker", Some(0.5), Some(10.0)),
                ("VRChat", "vrchat", Some(55.0), Some(5000.0)),
            ]
        );
        assert_eq!(read.card.map(|c| (c.ours, c.vrchat, c.whole)), Some((Some(3.5), Some(55.0), 58.5)));
        // More than the card has: a wrong count, of that program and of the whole it is in, and the others' stand.
        let gpu = crate::perf::gpu::GpuNow {
            by_pid: [(11, (3.0, 408_000.0)), (14, (0.5, 10.0)), (20, (55.0, 5000.0))].into_iter().collect(),
            memory: vec![(11, card.to_string(), 408_000.0), (14, card.to_string(), 10.0), (20, card.to_string(), 5000.0)],
            totals_mb: vec![(card.to_string(), 16_000.0, 48_000.0)],
            ..gpu
        };
        let rows = super::footprint(seen().into_iter(), 10, &started, Some(&gpu)).rows;
        assert_eq!(rows.iter().map(|r| (r.gpu_percent.is_some(), r.gpu_mb)).collect::<Vec<_>>(), [(true, None), (true, None), (true, Some(0.0)), (true, Some(10.0)), (true, Some(5000.0))]);
        assert!(super::footprint(seen().into_iter(), 10, &started, None).rows.iter().all(|r| r.gpu_percent.is_none() && r.gpu_mb.is_none()));
    }

    /// The memory the footprint shows is Task Manager's: the process's private working set, not its whole working set.
    #[cfg(windows)]
    #[test]
    fn the_footprint_s_memory_is_task_manager_s() {
        let scan = crate::perf::scan();
        let me = scan.iter().find(|p| p.pid == std::process::id()).expect("this process");
        let used = crate::perf::uses(&scan, &scan, 1.0);
        let mine = used.iter().find(|p| p.pid == std::process::id()).expect("this process");
        assert!(me.private_working > 0 && me.private_working <= me.working, "{} of {}", me.private_working, me.working);
        assert_eq!(mine.private_working_mb, crate::perf::megabytes(me.private_working));
        let rows = super::footprint(used.iter().map(Seen::from), std::process::id(), &[], None).rows;
        assert_eq!(rows[0].memory_mb, mine.private_working_mb);
    }
    /// Every three seconds while VRChat runs or the window is open, also with nobody on the graphs; rarely only when neither is there.
    #[test]
    fn the_recording_is_slow_only_with_the_window_closed_and_no_vrchat() {
        use crate::perf::recorder::{AT_REST, BESIDE};
        let c = crate::controller::Controller::new(orbiters_core::settings::Settings::default());
        assert_eq!(c.unwatched_every(), AT_REST);
        c.update(|s| s.vrchat.running = true);
        assert_eq!(c.unwatched_every(), BESIDE);
        c.update(|s| s.vrchat.running = false);
        let window = crate::mailbox::Mailbox::new(true);
        c.subscribe(window.clone());
        assert_eq!(c.unwatched_every(), BESIDE);
    }
}
