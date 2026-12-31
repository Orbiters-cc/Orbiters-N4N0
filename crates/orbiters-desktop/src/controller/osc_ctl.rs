//! VRChat OSC / OSCQuery runtime, incoming event handling, locomotion/wrist/pose forwarding, and avatar/camera observations.

use super::*;

/// OSC values VRChat sent: the latest of every address (a session's initial values) and, while a session
/// records, the batch on its way to the worker.
#[derive(Default)]
pub(super) struct OscValues {
    pub(super) camera_received: Option<bool>,
    pub(super) camera_closed_at: Option<u64>,
    pub(super) camera_choice_epoch: u64,
    #[cfg(target_os = "macos")]
    pub(super) camera_close_choice: Option<u64>,
    #[cfg(target_os = "macos")]
    pub(super) video_after_close: Option<CameraState>,
    pub(super) camera_read_since: u64,
    pub(super) camera_command: Option<(i32,u64)>,
    /// The camera modes the app wrote on this connection, with when it last wrote each: a Mode received within
    /// [`CAMERA_ECHO_WINDOW_NS`] of the app writing it may be VRChat's echo, never proof of a camera opened.
    pub(super) camera_commanded: std::collections::HashMap<i32,u64>,
    /// The avatar worn's parameters (those of avatars worn before go when it changes), the poses, the camera.
    pub(super) latest: Latest,
    pub(super) forwarding: bool,
    pub(super) pending: Vec<OscSample>,
    pub(super) last_flush: Option<Instant>,
}

/// How long after the app wrote a camera Mode the same Mode received may still be VRChat's echo of it. VRChat answers an
/// OSC write within milliseconds; a person closes and opens the camera in seconds.
pub(super) const CAMERA_ECHO_WINDOW_NS: u64 = 2_000_000_000;

/// Addresses kept in [`OscValues::latest`] at most: an avatar's parameters, the poses and the camera are a few
/// hundred; past this, a new address is not kept.
#[cfg(test)]
pub(super) const MAX_LATEST: usize = Latest::MOST;

/// One sample per argument (`index` only for messages with several; the receiver passes at most 16).
pub(super) fn osc_samples<'a>(address: &'a str, values: &'a [OscValue], at_ns: u64, initial: bool) -> impl Iterator<Item = OscSample> + 'a {
    let several = values.len() > 1;
    values.iter().enumerate().filter_map(move |(i, value)| {
        Some(OscSample { at_ns, address: address.to_string(), index: if several { Some(u8::try_from(i).ok()?) } else { None }, value: value.clone(), initial })
    })
}

/// Face tracking's parameters (VRCFaceTracking's `v2/…`, and `FT/…`): hundreds a second that only the recording
/// reads, never a button of N4N0's.
pub(super) fn face_tracking(name: &str) -> bool {
    name.starts_with("v2/") || name.starts_with("FT/")
}

/// Initial values of a session: what VRChat's OSCQuery tree reported (fetched from `fetch_started_ns`), and the
/// values that arrived since or that the tree does not list (head and wrist poses).
pub(super) fn initial_samples(vrchat: Vec<(String, OscValue)>, latest: &HashMap<String, (Vec<OscValue>, u64)>, fetch_started_ns: u64) -> Vec<OscSample> {
    let mut merged: BTreeMap<String, Vec<OscValue>> = vrchat.into_iter().map(|(a, v)| (a, vec![v])).collect();
    for (address, (values, at)) in latest {
        if *at >= fetch_started_ns || !merged.contains_key(address) {
            merged.insert(address.clone(), values.clone());
        }
    }
    merged.iter().flat_map(|(address, values)| osc_samples(address, values, 0, true).collect::<Vec<_>>()).collect()
}


/// VRChat sent nothing for this long: it may not know the OSC service (`OscStatus::receiving` goes off, and VRChat is
/// asked to find it again).
pub(super) const OSC_QUIET: Duration = Duration::from_secs(60);
/// VRChat heard from this recently: it still sends to Orbiters (in VR its tracking comes every frame), for what claims a delivery (a Drop's card).
pub(crate) const OSC_HEARD_LATELY: Duration = Duration::from_secs(5);

/// How long a VRChat on this computer runs before its OSC may be called off (batch 1227 D): it advertises its OSCQuery service as
/// it starts, before any world loads, and lists its avatar's values from the first avatar on.
pub(crate) const OSC_SILENT_AFTER: Duration = Duration::from_secs(45);
/// How long nothing may come from VRChat before its OSC may be called off (batch 1227 round 5). Anything heard sooner says it is on.
pub(crate) const OSC_OFF_QUIET: Duration = Duration::from_secs(45);
/// VRChat's tree is read only once nothing came from it for this long, and then at most this often (a loopback request).
pub(crate) const OSC_TREE_LOOK_AFTER: Duration = Duration::from_secs(10);
pub(crate) const OSC_TREE_LOOK_EVERY: Duration = Duration::from_secs(10);
/// How long VRChat's tree must list no value before its OSC is called off: an avatar or a world loading empties it for a moment.
pub(crate) const OSC_NO_VALUES_FOR: Duration = Duration::from_secs(30);
/// VRChat answering that it has no avatar tree at all (404) is VRChat still loading until it has run this long.
pub(crate) const OSC_NO_TREE_AFTER: Duration = Duration::from_secs(120);

/// What VRChat's OSCQuery tree (`/avatar`) listed when read (batch 1227 round 5). Measured in the 2026-12-19 sandbox turn with
/// one VRChat build: with OSC on, `/avatar/parameters/Plain/Here` came with its `VALUE`; with OSC off, VRChat's OSCQuery service
/// still answered (`HOST_INFO`, port 9000) and `/avatar` still had the `Plain` node, but no node with a value ("OSC Path not found"
/// for the parameter itself). VRChat's own parameters (`VRMode`, `GestureLeft`, `Viseme`…) and `/avatar/change` are listed with a
/// value while OSC is on, so an avatar with no parameter of its own still shows values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TreeLook {
    /// At least one node with a value: OSC is on.
    Values,
    /// The tree answered with no node that has a value.
    NoValues,
    /// VRChat has no avatar tree yet (404): loading, or OSC off from the start.
    NoAvatarTree,
    /// No answer in time, or not readable: says nothing.
    Unanswered,
}

impl TreeLook {
    /// What one read of `/avatar` says.
    pub(crate) fn of(read: &anyhow::Result<Vec<(String, OscValue)>>) -> Self {
        match read {
            Ok(values) if !values.is_empty() => TreeLook::Values,
            Ok(_) => TreeLook::NoValues,
            Err(e) if orbiters_core::osc::no_avatar_tree(e) => TreeLook::NoAvatarTree,
            Err(_) => TreeLook::Unanswered,
        }
    }
}

/// Whether VRChat's OSC input port is held by a program other than VRChat and Orbiters: its `owner` (from the system's UDP table)
/// is none of the `vrchats` running here. Nobody holding it (VRChat with OSC off may let it go) is not another program.
pub(crate) fn port_held_by_another(owner: Option<u32>, vrchats: &[u32]) -> bool {
    owner.is_some_and(|pid| pid != 0 && pid != std::process::id() && !vrchats.contains(&pid))
}

/// VRChat's OSC as the camera tools' warning says it (batch 1227 round 5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VrchatOsc {
    /// On, or nothing tells it is off.
    NotOff,
    /// Off: nothing heard for [`OSC_OFF_QUIET`] and VRChat's tree lists no value for [`OSC_NO_VALUES_FOR`].
    Off,
    /// The same, and another program holds VRChat's OSC input port: VRChat may have OSC on and be unable to open it.
    PortTaken(u16),
}

/// What the watcher knows of VRChat's OSC this second.
#[derive(Clone, Copy, Debug)]
pub(crate) struct OscFacts {
    /// How long a VRChat runs on this computer (`None`: none does).
    pub running_for: Option<Duration>,
    /// Its OSCQuery service is found.
    pub found: bool,
    /// Since anything came from it ([`Duration::MAX`]: nothing yet).
    pub quiet: Duration,
    /// What its tree listed, when read this second ([`OscOffWatch::wants_look`]).
    pub tree: Option<TreeLook>,
    /// Its OSC input port, when a program other than VRChat holds it.
    pub port_taken: Option<u16>,
}

/// Whether VRChat's OSC is off, from what it lists and sends (batch 1227 round 5). Batch 1227 D looked only at whether its OSCQuery
/// service answers, and VRChat's keeps answering with OSC off (the sandbox turn: no warning in two minutes with OSC off).
#[derive(Debug, Default)]
pub(crate) struct OscOffWatch {
    no_values_since: Option<Instant>,
    looked: Option<Instant>,
    /// Since when its tree lists its avatar with no value (a tree not there yet, as while a world loads, does not count here).
    empty_since: Option<Instant>,
    /// VRChat's OSC turned on again while nothing was heard ([`OscOffWatch::came_back`]).
    back: bool,
}

/// How long VRChat's tree must have listed no value before values in it, with nothing heard, say its OSC was turned on again
/// (batch 1227 round 7): past a world change's empty tree (up to about 14 s in the sandbox turn's), short of the warning's 45 s, so
/// a quick off and on is caught too.
pub(crate) const OSC_BACK_AFTER_EMPTY: Duration = Duration::from_secs(20);

impl OscOffWatch {
    /// Whether VRChat's tree should be read now: a VRChat runs here, its service is found, and nothing came from it for a while.
    pub(crate) fn wants_look(&self, running_for: Option<Duration>, found: bool, quiet: Duration, now: Instant) -> bool {
        running_for.is_some() && found && quiet >= OSC_TREE_LOOK_AFTER && self.looked.is_none_or(|t| now.saturating_duration_since(t) >= OSC_TREE_LOOK_EVERY)
    }

    /// Once, right after VRChat's tree lists values again following [`OSC_BACK_AFTER_EMPTY`] without any, nothing heard: its OSC was
    /// turned on again and the OSC service must be found anew ([`crate::controller::Ctl::osc_found_anew`]).
    pub(crate) fn came_back(&mut self) -> bool {
        std::mem::take(&mut self.back)
    }

    /// This second's verdict. Never off while VRChat does not run here, while it starts, while its service is not found (then
    /// Orbiters cannot tell: VRChat advertises it with OSC on or off), or while anything came from it lately; values in its tree
    /// (a person standing still and silent) say on at once.
    pub(crate) fn step(&mut self, facts: OscFacts, now: Instant) -> VrchatOsc {
        if facts.tree.is_some() {
            self.looked = Some(now);
        }
        let Some(running_for) = facts.running_for else {
            *self = Self::default();
            return VrchatOsc::NotOff;
        };
        if !facts.found || facts.quiet < OSC_TREE_LOOK_AFTER {
            self.no_values_since = None;
            self.empty_since = None;
        }
        match facts.tree {
            Some(TreeLook::Values) => {
                // Values again after an empty tree with nothing heard: VRChat's OSC turned on again, and VRChat sends nothing to a service
                // it learnt of while its OSC was off (the sandbox turn of round 6, in an app running and in one started then).
                self.back |= self.empty_since.take().is_some_and(|t| now.saturating_duration_since(t) >= OSC_BACK_AFTER_EMPTY);
                self.no_values_since = None
            }
            Some(TreeLook::NoValues) => {
                self.no_values_since.get_or_insert(now);
                self.empty_since.get_or_insert(now);
            }
            Some(TreeLook::NoAvatarTree) if running_for >= OSC_NO_TREE_AFTER => _ = self.no_values_since.get_or_insert(now),
            Some(TreeLook::NoAvatarTree) | Some(TreeLook::Unanswered) | None => {}
        }
        let off = facts.found
            && running_for >= OSC_SILENT_AFTER
            && facts.quiet >= OSC_OFF_QUIET
            && self.no_values_since.is_some_and(|t| now.saturating_duration_since(t) >= OSC_NO_VALUES_FOR);
        match (off, facts.port_taken) {
            (false, _) => VrchatOsc::NotOff,
            (true, Some(port)) => VrchatOsc::PortTaken(port),
            (true, None) => VrchatOsc::Off,
        }
    }
}


pub(super) const CAMERA_MODE: &str = "/usercamera/Mode";
/// VRChat's camera while it is out (`/usercamera/Pose`, six values, forwarded as `<address>.0` to `.5`; `/usercamera/Mode`):
/// where it is in the world says how the play space moves through it (`orbiters_translate::replay`).
pub(super) const CAMERA_POSE: &str = "/usercamera/Pose";
/// VRChat's camera Auto Level options, read with its pose (`camera_reckon::PoseOptions`).
pub(super) const AUTO_LEVEL: [&str; 2] = ["/usercamera/AutoLevelRoll", "/usercamera/AutoLevelPitch"]; // i18n: not shown (VRChat's OSC addresses)
/// VRChat's avatar parameters that say how the player moves, forwarded to the overlay for live translation and the 3D
/// view that stays in VRChat's world ([`ToClient::Locomotion`]): the avatar's velocity in its own axes, world metres a
/// second; whether it stands on something, sits, is in a station (a bool as 0 or 1).
pub(super) const LOCOMOTION: [&str; 7] = ["AngularY", "VelocityX", "VelocityY", "VelocityZ", "Grounded", "Seated", "InStation"]; // i18n: not shown (VRChat's parameter names)
pub(super) const CAMERA_STREAMING: &str = "/usercamera/Streaming";
/// `/usercamera/Mode` for the Stream camera (0 off, 1 photo, 2 stream).
pub(super) const STREAM_MODE: i32 = 2;


/// How long VRChat's OSCQuery may go without answering before the log says so (batch 1209). The kit probe asks every
/// 2 s; VRChat does not answer while it loads a world, which takes up to about a minute for a large one, nor while it
/// quits. A minute of misses in a row while its service is still announced is past any of these.
pub(super) const OSC_MISSES_SAID_AFTER: Duration = Duration::from_secs(60);


/// When the service last handed out a wrist of VRChat's ([`wrist_said`]), each hand's, on the shared clock.
static WRISTS_HANDED: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];

/// VRChat's wrist pose for `hand` (it says both every frame over OSC, `/tracking/vrsystem/*wrist/pose`): kept in the state
/// always, and handed out (returns true: publish) at most 20 times a second, only while VRChat's camera is said open in
/// VR, the one time anything reads them (the camera's tools in the headset, `camera_reckon`). Handing the whole state out
/// for each, whatever showed, was 40 publishes a second with both hands, most of what the service published in VR (Enzo's
/// 0.3.5 session of 2026-11-15: 2,000 to 2,500 a minute for six hours, 20 a minute without VRChat; N-friend-lag). The
/// opening of the camera publishes the latest one with it.
pub(super) fn wrist_said(s: &mut Snapshot, hand: usize, pose: [f32; 6], now: u64) -> bool {
    s.vrchat_wrists[hand] = Some(pose);
    s.vrchat_wrists_ns[hand] = now;
    let wanted = (s.camera_open_said == Some(true) && s.steamvr.running) || crate::perf::old_publishing();
    if !wanted || now.saturating_sub(WRISTS_HANDED[hand].load(Ordering::Relaxed)) < 50_000_000 {
        return false;
    }
    WRISTS_HANDED[hand].store(now, Ordering::Relaxed);
    true
}

/// VRChat's player moving (`VelocityX/Y/Z` over 0.05 m/s, or `AngularY` not still), told to the overlay at most 10 times a second and only
/// while its camera or hand player is open in VR: the camera's re-sync then reads VRChat's world anew (batch 1201 G round 2).
pub(super) fn world_moved_said(s: &mut Snapshot, name: &str, value: f32, now: u64) -> bool {
    let moving = match name { "VelocityX" | "VelocityY" | "VelocityZ" => value.abs() > 0.05, "AngularY" => value.abs() > 0.01, _ => false }; // i18n: not shown (VRChat's parameter names)
    if !moving || (s.camera_open_said != Some(true) && s.n4n0.hand.is_none()) || !s.steamvr.running || now.saturating_sub(s.vrchat_world_moved_ns) < 100_000_000 {
        return false;
    }
    s.vrchat_world_moved_ns = now;
    true
}

/// When the service last handed out VRChat's pose of its camera ([`camera_pose_said`]).
static CAMERA_POSE_HANDED: AtomicU64 = AtomicU64::new(0);

/// When the camera's switches were last asked of VRChat's OSCQuery tree ([`Controller::ask_camera_switches`]), ns.
static CAMERA_SWITCHES_ASKED_NS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// VRChat's camera switches the copy of its panel needs (Smooth Movement, Auto Level), of what its OSCQuery tree says, to be kept as if
/// VRChat had sent them; only those not heard yet (`heard`).
pub(super) fn camera_switches_found(found: &[(String, OscValue)], heard: impl Fn(&str) -> bool) -> Vec<(String, OscValue)> {
    found.iter().filter(|(path, _)| (path == burst::SMOOTH || AUTO_LEVEL.contains(&path.as_str())) && !heard(path)).cloned().collect()
}

impl Controller {
    /// VRChat sends its camera's switches only when they change, so a person who never touched them never has them said (batch 1201 G round 5:
    /// Enzo's session had Auto Level unknown all day, taken as on, and the copy of the panel never learnt VRChat's world). They are read from
    /// VRChat's OSCQuery tree instead, off this thread, at most every 5 s while one is unknown.
    pub(super) fn ask_camera_switches(self: &Shared) {
        use std::sync::atomic::Ordering;
        let now = orbiters_core::clock::now_ns();
        let last = CAMERA_SWITCHES_ASKED_NS.load(Ordering::Relaxed);
        if now.saturating_sub(last) < 5_000_000_000 || CAMERA_SWITCHES_ASKED_NS.compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed).is_err() {
            return;
        }
        let ctl = self.clone();
        std::thread::Builder::new().name("camera-switches".into()).spawn(move || {
            let found = ctl.camera_values();
            let kept = {
                let mut osc = ctl.osc_values.locked();
                let kept = camera_switches_found(&found, |path| osc.latest.get(path).is_some());
                for (path, value) in &kept {
                    // Timestamped 1: older than anything VRChat sends, which replaces it.
                    osc.latest.record(path.clone(), vec![value.clone()], 1);
                }
                kept
            };
            static SAID_NONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if kept.is_empty() && SAID_NONE.swap(true, Ordering::Relaxed) {
                return;
            }
            let said: Vec<String> = kept.iter().map(|(path, value)| format!("{path} {}", u8::from(value.truthy()))).collect();
            log_info!("camera switches read from VRChat's OSCQuery tree ({} camera values): {}", found.len(), if said.is_empty() { "none of Smooth Movement or Auto Level" .to_string() } else { said.join(", ") }); // i18n: not shown (diagnostics)
        }).or_log("a thread could not be started");
    }
}

/// VRChat's pose of its camera panel (it sends it each frame the camera moves, `/usercamera/Pose`): kept in the state always, handed out at most
/// about 66 times a second (round 3: a take VRChat decided otherwise is seen at its next pose, not up to 40 ms later) and only as the wrists are (its camera said open in VR): the overlay's copy of the panel is put back on VRChat's with it
/// whenever they part (`camera_reckon::Resync`, batch 1201 G).
pub(super) fn camera_pose_said(s: &mut Snapshot, pose: [f32; 6], smooth: Option<bool>, level: Option<bool>, now: u64) -> bool {
    s.vrchat_camera_pose = Some(pose);
    s.camera_place_unknown = false;
    s.vrchat_camera_pose_ns = now;
    s.vrchat_camera_smooth = smooth;
    s.vrchat_camera_level = level;
    let wanted = (s.camera_open_said == Some(true) && s.steamvr.running) || crate::perf::old_publishing();
    if !wanted || now.saturating_sub(CAMERA_POSE_HANDED.load(Ordering::Relaxed)) < 15_000_000 {
        return false;
    }
    CAMERA_POSE_HANDED.store(now, Ordering::Relaxed);
    true
}


impl Controller {
    /// The overlay shows (or no longer shows) a 3D capture that follows VRChat's world: how the player moves is forwarded to it.
    pub fn set_world_motion(self: &Shared, on: bool) {
        self.world_motion.store(on, Ordering::Relaxed);
        self.world_anchor_wanted(on);
    }

    pub fn set_overlay_connected(self: &Shared, connected: bool) {
        self.update_if(|s| {
            let changed = s.steamvr.overlay != connected;
            s.steamvr.overlay = connected;
            changed
        });
        if !connected {
            self.want_camera_marks(false);
            self.set_headset(None);
            self.set_avatar_in_vr(false, Default::default());
            // It gave back what it carried, or the driver does.
            self.set_walk_left(None);
        }
    }

    /// Someone put the headset on or took it off (`None`: unknown). Put back on, a reconstruction that started because
    /// it was off pauses, to wait for VRChat to close (or the next break).
    pub fn set_headset(self: &Shared, in_use: Option<bool>) {
        self.update_if(|s| {
            let changed = s.steamvr.headset_in_use != in_use;
            s.steamvr.headset_in_use = in_use;
            changed
        });
        {
            let mut since = self.headset_off_since.locked();
            match in_use {
                Some(false) => {
                    since.get_or_insert_with(Instant::now);
                }
                _ => *since = None,
            }
        }
        if in_use != Some(true) {
            return;
        }
        if self.held_for_vrchat() {
            crate::upload_prep::pause();
        } else {
            crate::upload_prep::pause_if(self.preparing_waits());
        }
        self.follow_while_playing();
    }

    /// The headset has been off long enough for reconstructions held for VRChat to start ([`HEADSET_BREAK`]).
    pub(super) fn headset_on_break(&self) -> bool {
        self.headset_off_since.locked().is_some_and(|t| t.elapsed() >= HEADSET_BREAK)
    }

    /// Current values from VRChat's OSCQuery service (empty when it is not running or not found). The request runs
    /// without the OSC lock: camera and kit messages, and the watchers, never wait for VRChat's answer.
    pub(super) fn vrchat_values(&self) -> Vec<(String, OscValue)> {
        let (query, mut values) = self.vrchat_avatar_values();
        let Some(query) = query else { return values };
        // The camera's state, which recording changes and puts back: from VRChat's tree, else from what VRChat
        // sent when it last changed.
        let camera = query.map(|addr| orbiters_core::osc::vrchat_camera_values(addr, Duration::from_millis(500))).unwrap_or_default();
        if camera.iter().any(|(p, _)| p == CAMERA_MODE) {
            values.extend(camera);
        } else {
            let osc = self.osc_values.locked();
            for path in [CAMERA_MODE, CAMERA_STREAMING] {
                if let Some(value) = osc.latest.get(path).and_then(|(v, _)| v.first().cloned()) {
                    values.push((path.to_string(), value));
                }
            }
        }
        values
    }

    /// VRChat's `/avatar` tree alone, and where its OSCQuery answers (`None` outside: no OSC; `Some(None)`: not found).
    /// The kit probe asks only this: the camera's tree beside it was a second request every 2 s for nothing (CTL-10).
    pub(super) fn vrchat_avatar_values(&self) -> (Option<Option<std::net::SocketAddr>>, Vec<(String, OscValue)>) {
        let (query, tree) = self.vrchat_avatar_tree();
        (query, tree.unwrap_or_default())
    }

    /// [`Controller::vrchat_avatar_values`], with a miss told apart: `None` when VRChat was asked and did not answer (it
    /// loads a world, it quits), where what was known of the avatar is to be kept.
    pub(super) fn vrchat_avatar_tree(&self) -> (Option<Option<std::net::SocketAddr>>, Option<Vec<(String, OscValue)>>) {
        self.read_vrchat_avatar_tree(Instant::now(), |addr| orbiters_core::osc::vrchat_values(addr, Duration::from_secs(1)))
    }

    #[cfg(test)]
    pub(super) fn read_vrchat_avatar_values(
        &self,
        fetch: impl FnOnce(std::net::SocketAddr) -> anyhow::Result<Vec<(String, OscValue)>>,
    ) -> (Option<Option<std::net::SocketAddr>>, Vec<(String, OscValue)>) {
        let (query, tree) = self.read_vrchat_avatar_tree(Instant::now(), fetch);
        (query, tree.unwrap_or_default())
    }

    pub(super) fn read_vrchat_avatar_tree(
        &self,
        now: Instant,
        fetch: impl FnOnce(std::net::SocketAddr) -> anyhow::Result<Vec<(String, OscValue)>>,
    ) -> (Option<Option<std::net::SocketAddr>>, Option<Vec<(String, OscValue)>>) {
        let query = self.with_osc(|o| o.vrchat_query());
        let result = match query {
            // Not found (yet): VRChat announces its OSCQuery service some 20 s after it starts, and a VRChat with OSC off never
            // does. A state, said by the OSC page and the events "OSCQuery service found/lost", not a failure to warn of every
            // two seconds (production, 2026-12-02: a warning report from every start of VRChat).
            None | Some(None) => {
                self.osc_reads_ended(now, false);
                return (query, Some(Vec::new()));
            }
            Some(Some(addr)) => fetch(addr),
        };
        match result {
            Ok(values) => {
                self.osc_reads_ended(now, true);
                (query, Some(values))
            }
            // VRChat answered that it has no avatar tree (just started): it answers, and what was known stays.
            Err(e) if orbiters_core::osc::no_avatar_tree(&e) => {
                self.osc_reads_ended(now, true);
                (query, None)
            }
            Err(e) => {
                self.osc_read_failed(now, &e);
                (query, None)
            }
        }
    }

    /// A read of VRChat's tree that failed. VRChat does not answer while it loads a world or quits (production, batch 1209:
    /// "current OSC values: TimedOut" was the most common report, 27 from 9 people): a miss is a state, and only misses
    /// that went on for [`OSC_MISSES_SAID_AFTER`] are worth a warning, once per streak.
    fn osc_read_failed(&self, now: Instant, e: &anyhow::Error) {
        let say = self.osc_misses.locked().failed(now);
        if let streak::Say::Lasted { count, lasted } = say {
            log_warn!("current OSC values: VRChat has not answered for {lasted:?} ({count} reads in a row), the last: {e:#}", lasted = lasted, count = count, e = e);
        }
    }

    /// The end of a streak of misses: VRChat answered (`answered`), or it is no longer asked (its OSCQuery gone).
    fn osc_reads_ended(&self, now: Instant, answered: bool) {
        let say = self.osc_misses.locked().ended(now);
        if let streak::Say::Recovered { count, lasted } = say {
            match answered {
                true => log_info!("current OSC values: VRChat answers again, after {count} reads without an answer over {lasted:?}", count = count, lasted = lasted),
                false => log_info!("current OSC values: VRChat's OSCQuery went away after {count} reads without an answer over {lasted:?}", count = count, lasted = lasted),
            }
        }
    }

    /// Sends the waiting OSC samples to the worker. Callers hold the values lock, which keeps batches in order.
    pub(super) fn flush_osc(&self, osc: &mut OscValues) {
        osc.last_flush = Some(Instant::now());
        if osc.pending.is_empty() {
            return;
        }
        let samples = std::mem::take(&mut osc.pending);
        if let Err(e) = self.send_if_running(&WorkerCommand::Osc { samples }) {
            log_warn!("OSC values to the worker: {e:#}", e = e);
        }
    }

    /// Does what an OSC message asked for on the OSC action thread (started on first use), after what earlier
    /// messages asked for (N4N0's among them): a record toggle pressed twice stops what it started. Not on the receiving
    /// thread, which must keep reading (face tracking sends hundreds of values a second into a small socket buffer)
    /// while starting a capture or N4N0's ears takes a while. False when the action was dropped:
    /// [`orbiters_n4n0::Actions::MOST`] wait already (a flood of messages, which must not pile up work and memory without
    /// end). A waiting action holds the controller weakly: once it is gone, what waited does nothing.
    pub(super) fn osc_action(self: &Shared, action: impl FnOnce(&Shared) + Send + 'static) -> bool {
        let ctl = Arc::downgrade(self);
        self.osc_actions.run(Box::new(move || {
            if let Some(ctl) = ctl.upgrade() {
                action(&ctl);
            }
        }))
    }

    /// What one datagram from VRChat said, on the OSC receiving thread, which never waits for the OSC lock (see
    /// n4n0.rs): what it starts goes to the OSC action thread, what it says is kept, under one lock for the whole
    /// datagram.
    pub(super) fn on_osc_events(self: &Shared, events: &mut Vec<OscEvent>, at_ns: u64, record_parameter: &str) {
        let mut messages = Vec::with_capacity(events.len());
        let mut went_off = false;
        // The avatar this batch's events already invalidated the kit for: `on_osc` does not do it a second time.
        let mut invalidated: Option<String> = None;
        // How the player moves, for live translation in VR (the overlay keeps translations on the world as the person
        // walks with the stick): forwarded only while it is on.
        let mut locomotion: Vec<(String, f32)> = Vec::new();
        let translating = self.view().settings.translate.enabled
            || self.world_motion.load(Ordering::Relaxed)
            || ((cfg!(debug_assertions) || std::env::var_os("ORBITERS_VR_SANDBOX_ROOT").is_some()) && (std::env::var_os("ORBITERS_TRANSLATE_ON").is_some() || std::env::var_os("ORBITERS_TRANSLATE_ON_FILE").is_some()));
        for event in events.drain(..) {
            if translating {
                match &event {
                    OscEvent::Parameter { name, value: OscValue::Float(v) } if name.starts_with(orbiters_translate::motion::ANCHOR_PREFIX) => {
                        locomotion.push((name.clone(), *v));
                        self.world_anchor_reading(name, *v);
                    }
                    OscEvent::Parameter { name, value } if LOCOMOTION.contains(&name.as_str()) => match value {
                        OscValue::Float(v) => locomotion.push((name.clone(), *v)),
                        OscValue::Bool(b) => locomotion.push((name.clone(), *b as u8 as f32)),
                        _ => {}
                    },
                    OscEvent::Values { address, values } if address == orbiters_n4n0_core::states::EYE_HEIGHT => {
                        if let Some(OscValue::Float(v)) = values.first() {
                            locomotion.push((address.clone(), *v));
                        }
                    }
                    OscEvent::Values { address, values } if address == CAMERA_POSE && values.len() == 6 => {
                        for (i, v) in values.iter().enumerate() {
                            if let OscValue::Float(v) = v {
                                locomotion.push((format!("{address}.{i}"), *v));
                            }
                        }
                    }
                    OscEvent::Values { address, values } if address == CAMERA_MODE || address == "/usercamera/Flying" => match values.first() {
                        Some(OscValue::Int(v)) => locomotion.push((address.clone(), *v as f32)),
                        Some(OscValue::Bool(b)) => locomotion.push((address.clone(), *b as u8 as f32)),
                        Some(OscValue::Float(v)) => locomotion.push((address.clone(), *v)),
                        _ => {}
                    },
                    _ => {}
                }
            }
            // The flight recorder (batch 1207): VRChat's camera, tracking, motion and N4N0's anchor, as they came.
            if crate::flight::on() && crate::flight::in_vr() {
                let number = |v: &OscValue| match v { OscValue::Float(f) => Some(*f), OscValue::Int(i) => Some(*i as f32), OscValue::Bool(b) => Some(f32::from(u8::from(*b))), _ => None };
                match &event {
                    OscEvent::Parameter { name, value } => crate::flight::parameter(at_ns, name, number(value)),
                    OscEvent::Values { address, values } => crate::flight::osc(at_ns, false, address, values.iter().map(number)),
                    OscEvent::AvatarChanged { .. } => crate::flight::osc(at_ns, false, AVATAR_CHANGE, std::iter::empty()),
                    _ => {}
                }
            }
            match event {
                OscEvent::Parameter { name, value } => {
                    if let OscValue::Float(v) = value {
                        if matches!(name.as_str(), "VelocityX" | "VelocityY" | "VelocityZ" | "AngularY") { // i18n: not shown (VRChat's parameter names)
                            let now = orbiters_core::clock::now_ns();
                            self.update_if(|s| world_moved_said(s, &name, v, now));
                        }
                    }
                    // Face tracking's flood skips N4N0's buttons (none is one of its parameters).
                    if !face_tracking(&name) {
                        self.n4n0.on_parameter(&name, &value);
                        self.avatar_gun_parameter(&name, &value);
                    }
                    self.flows_parameter(&name, &value);
                    self.senses_parameter(&name, &value);
                    if name == record_parameter {
                        self.record_toggled(value.truthy());
                    }
                    messages.push((format!("{PARAMETERS_PREFIX}{name}"), vec![value]));
                }
                OscEvent::AvatarChanged { id } => {
                    // Public Avatars' "You wore": N4N0's own record of the avatars worn (batch 1201 E).
                    public_avatars::remember_worn(&id);
                    self.wears_in_game(&id);
                    // The account's history too, with how long it was worn: bound to the log VRChat writes now (batch 1214
                    // step 3, Astra W2).
                    social::worn_now(&id, orbiters_core::visited::now() as i64, self.view().vrchat.world.log_file.as_deref());
                    self.world_anchor_avatar_changed();
                    self.invalidate_kit(Some(id.clone()));
                    invalidated = Some(id.clone());
                    self.on_avatar_changed();
                    // N4N0 reads the parameters the last avatar held before they go (`on_osc`).
                    self.n4n0.on_avatar(id.clone());
                    self.avatar_gun_avatar(&id);
                    self.flows_avatar_loads();
                    self.senses_avatar_loads();
                    messages.push((AVATAR_CHANGE.to_string(), vec![OscValue::Text(id)]));
                }
                OscEvent::Values { address, values } => {
                    if crate::steamvr_start::sandbox_test_app()
                        // Not /tracking/vrsystem/*: VRChat sends those every frame, and they grew the sandbox's app-err.log by 2.7 MB a minute (227 MB in one session).
                        && (address=="/usercamera/Pose" || address=="/usercamera/Flying") {
                        log_info!("sandbox camera OSC {at_ns} {address} {values:?}", at_ns = at_ns, address = address, values = values); // i18n: not shown (developer diagnostics)
                    }
                    // Where VRChat's camera panel is, by VRChat: the overlay's copy of it is kept on it (`camera_reckon::Resync`).
                    if address == CAMERA_POSE && values.len() == 6 {
                        let floats: Vec<f32> = values.iter().filter_map(|v| if let OscValue::Float(f) = v { Some(*f) } else { None }).collect();
                        if let Ok(pose) = <[f32; 6]>::try_from(floats.as_slice()) {
                            let (smooth, level) = {
                                let osc = self.osc_values.locked();
                                let said = |address: &str| osc.latest.get(address).and_then(|(v, _)| v.first().map(OscValue::truthy));
                                let level = match (said(AUTO_LEVEL[0]), said(AUTO_LEVEL[1])) { (Some(a), Some(b)) => Some(a || b), (Some(true), _) | (_, Some(true)) => Some(true), _ => None };
                                (said(burst::SMOOTH), level)
                            };
                            if smooth.is_none() || level.is_none() {
                                self.ask_camera_switches();
                            }
                            let now = orbiters_core::clock::now_ns();
                            let flying = self.lens_away();
                            self.update_if(|s| {
                                let turned = std::mem::replace(&mut s.vrchat_camera_flying, flying) != flying;
                                camera_pose_said(s, pose, smooth, level, now) || turned
                            });
                        }
                    }
                    // Where VRChat's avatar's hands are: its camera panel opens by the left, and is grabbed from either (`camera_reckon`).
                    let wrist = match address.as_str() { "/tracking/vrsystem/leftwrist/pose" => Some(0), "/tracking/vrsystem/rightwrist/pose" => Some(1), _ => None };
                    if let Some(hand) = wrist.filter(|_| values.len() == 6) {
                        let floats: Vec<f32> = values.iter().filter_map(|v| if let OscValue::Float(f) = v { Some(*f) } else { None }).collect();
                        if let Ok(pose) = <[f32; 6]>::try_from(floats.as_slice()) {
                            let now = orbiters_core::clock::now_ns();
                            self.update_if(|s| wrist_said(s, hand, pose, now));
                        }
                    }
                    if address == orbiters_n4n0_core::states::EYE_HEIGHT {
                        if let Some(OscValue::Float(height)) = values.first() {
                            let h = *height;
                            self.update_if(|s| { let changed = s.vrchat_eye_height != Some(h); s.vrchat_eye_height = Some(h); changed });
                            self.n4n0.on_eye_height(*height);
                        }
                    }
                    let mask_off = address == hide_self::LOCAL_PLAYER && values.first().is_some_and(|v| !v.truthy());
                    messages.push((address, values));
                    if mask_off {
                        went_off = true;
                    }
                }
            }
        }
        if !locomotion.is_empty() {
            self.post_locomotion(locomotion);
        }
        self.osc_routes_hear(&messages);
        self.on_osc_after(messages, at_ns, invalidated);
        if went_off {
            let _ = self.osc_action(|c| c.local_user_went_off());
        }
    }

    /// Keeps what VRChat said (and passes it to a session recording it). An avatar change forgets the last avatar's
    /// parameters: a session started now lists the avatar worn, not every avatar worn before.
    pub(super) fn on_osc(self: &Shared, messages: Vec<(String, Vec<OscValue>)>, at_ns: u64) {
        self.on_osc_after(messages, at_ns, None);
    }

    /// [`Controller::on_osc`], for a batch whose events already invalidated the kit for the avatar `invalidated`
    /// ([`Controller::on_osc_events`]): one invalidation (an epoch, a publish) per avatar change, not two (CTL-11 c).
    pub(super) fn on_osc_after(self: &Shared, messages: Vec<(String, Vec<OscValue>)>, at_ns: u64, invalidated: Option<String>) {
        let avatar_changed = messages.iter().any(|(p,_)| p == AVATAR_CHANGE);
        if avatar_changed {
            let avatar=messages.iter().rev().find(|(p,_)| p==AVATAR_CHANGE).and_then(|(_,v)| match v.first() { Some(OscValue::Text(id))=>Some(id.clone()), _=>None });
            // Invalidate before the new id becomes observable to the demo completion watcher.
            if avatar.is_none() || avatar != invalidated {
                self.invalidate_kit(avatar);
            }
        }
        let camera = messages.iter().rev().find(|(p, _)| p == CAMERA_MODE).and_then(|(_, v)| match v.first() {
            Some(OscValue::Int(mode)) => Some(*mode != 0),
            _ => None,
        });
        let mut osc = self.osc_values.locked();
        let mode = messages.iter().rev().find(|(p,_)| p == CAMERA_MODE).and_then(|(_,v)| match v.first() { Some(OscValue::Int(m)) => Some(*m), _ => None });
        let echo = mode.is_some_and(|mode| osc.camera_command.is_some_and(|(written,_)| written == mode));
        if echo { log_info!("camera Mode app echo ignored at {at_ns}: {mode:?}", at_ns = at_ns, mode = mode); } // i18n: not shown (diagnostics)
        // Command provenance lasts for this connection; a close permits a real reopening.
        if mode == Some(0) { osc.camera_command=None; osc.camera_closed_at=Some(at_ns); }
        let camera = if echo { None } else { camera };
        if let Some(open) = camera {
            // Same-mode reopening is a visibility hint, but a previously commanded value
            // needs fresh visual evidence before authorizing a live start.
            // A Mode the app wrote is proof only once it cannot be VRChat's echo of that write any more: the person
            // closing the camera and opening it again in the mode a picture put back (2026-11-15 13:48, desktop: the
            // second picture said "Open VRChat's camera first" with the camera open) is a real opening.
            let independent=open && mode.is_none_or(|m| osc.camera_commanded.get(&m).is_none_or(|written| at_ns.saturating_sub(*written) > CAMERA_ECHO_WINDOW_NS));
            osc.camera_received=Some(independent);
            if independent { osc.camera_closed_at=None; }
        }
        let mut interrupted = None;
        for (address, values) in messages {
            if address == CAMERA_MODE && matches!(values.first(), Some(OscValue::Int(m)) if *m != STREAM_MODE) {
                #[cfg(target_os = "macos")]
                if matches!(values.first(), Some(OscValue::Int(0))) {
                    osc.camera_close_choice = Some(osc.camera_choice_epoch);
                }
                osc.camera_choice_epoch = osc.camera_choice_epoch.wrapping_add(1);
                if matches!(values.first(), Some(OscValue::Int(0))) { osc.camera_read_since = at_ns; }
                let snap = self.view();
                let video = &snap.video_rec;
                // A first-person video does not read VRChat's camera: its modes are the person's.
                if !video.window_mode && !video.first_person && (video.state == state::VideoRecState::Recording ||
                    (video.state == state::VideoRecState::Starting && (video.switched_stream || matches!(values.first(), Some(OscValue::Int(0)))))) {
                    interrupted = Some(video.session);
                }
            }
            if osc.forwarding {
                let samples: Vec<OscSample> = osc_samples(&address, &values, at_ns, false).collect();
                osc.pending.extend(samples);
            }
            osc.latest.record(address, values, at_ns);
        }
        #[cfg(target_os = "macos")]
        if camera == Some(true) {
            self.finish_video_camera_return(&mut osc);
        }
        if osc.forwarding && osc.last_flush.is_none_or(|t| t.elapsed() >= Duration::from_millis(50)) {
            self.flush_osc(&mut osc);
        }
        drop(osc);
        if camera == Some(true) && !self.osc_action(|c| c.flying_camera_opened()) {
            self.flying_camera_opened();
        }
        if let Some(session) = interrupted {
            self.video_indicator(session, 0);
        }
        if let Some(open) = camera {
            log_info!("camera Mode received at {at_ns}, publishing open={open}", at_ns = at_ns, open = open); // i18n: not shown (diagnostics)
            self.publish_camera_mode(open);
            if !open { self.end_camera_tools(); }
        }
    }

    pub(super) fn publish_camera_mode(&self, open: bool) {
        self.update_if(|s| {
            let changed = s.camera_open_said != Some(open);
            s.camera_open_said = Some(open);
            if !open {
                s.orbit.camera_panel_seen_ns = None;
                s.camera_tools.qr_generation += 1;
                s.camera_tools.qr = camera_tools::Qr::Off;
                s.camera_tools.links_generation += 1;
                s.camera_tools.links = camera_tools::Links::Off;
            }
            changed
        });
    }

    pub(super) fn end_camera_tools(self: &Shared) {
        self.camera_scan.locked().take();
        self.release_camera_stream(STREAM_OWNER_QR);
        self.release_camera_stream(STREAM_OWNER_LINKS);
        // Keep a slow end of translation off the OSC receiver.
        if !self.osc_action(|c| c.camera_translate_ends(false)) {
            self.camera_translate_ends(false);
        }
    }

    /// VRChat's camera closed, VRChat did, or the app starts: the camera's Translate tile goes off and Translation is put back as it was
    /// when the tile was pressed ([`camera_translate::CameraTranslate::settle`]).
    pub(super) fn camera_translate_ends(self: &Shared, at_start: bool) {
        if self.with_settings(|s| s.translate.camera) {
            log_info!("camera translation ends with VRChat's camera (or VRChat, or this run; at the start {})", at_start); // i18n: not shown (diagnostics)
            // Translation goes back as it was in the same change ([`camera_translate::CameraTranslate::settle`]); at the start nothing
            // remembers how it was, and the tile had turned it on.
            let patch = if at_start { serde_json::json!({ "translate": { "camera": false, "enabled": false } }) } else { serde_json::json!({ "translate": { "camera": false } }) };
            self.patch_settings(&patch);
        }
    }

    /// The record toggle VRChat sent, on the OSC receiving thread: acted on in order on the OSC action thread, the
    /// newest value when several came meanwhile.
    pub(super) fn record_toggled(self: &Shared, on: bool) {
        let before = self.record_toggle.swap(if on { TOGGLE_ON } else { TOGGLE_OFF }, Ordering::AcqRel);
        if before != TOGGLE_NONE {
            // An action waits already: it takes this value.
            return;
        }
        let queued = self.osc_action(|c| {
            let on = match c.record_toggle.swap(TOGGLE_NONE, Ordering::AcqRel) {
                TOGGLE_ON => true,
                TOGGLE_OFF => false,
                _ => return,
            };
            let parameter = RECORD_PARAMETER;
            c.update(|s| s.osc.last_event = Some(format!("{parameter} = {}", if on { "on" } else { "off" })));
            if !c.vrchat_agrees(parameter, on) {
                log_info!("{parameter} = {on} came over OSC, but VRChat's avatar does not say so: ignored", parameter = parameter, on = on);
                return;
            }
            c.on_record_toggle(on);
        });
        if !queued {
            self.record_toggle.store(TOGGLE_NONE, Ordering::Release);
        }
    }

    /// Whether VRChat's own OSCQuery tree says the avatar worn has the toggle `parameter` and that it is `on`; yes when
    /// VRChat cannot be asked. OSC comes over UDP, whose sender a host on the network can pose as (review DSK-13):
    /// such a datagram alone does not start or stop a recording. Asked twice, a moment apart, in case VRChat's tree
    /// had not caught up yet.
    pub(super) fn vrchat_agrees(&self, parameter: &str, on: bool) -> bool {
        let Some(Some(addr)) = self.with_osc(|o| o.vrchat_query()) else { return true };
        let path = format!("{PARAMETERS_PREFIX}{parameter}");
        let ask = || orbiters_core::osc::vrchat_value(addr, &path, Duration::from_millis(500));
        match ask() {
            Err(_) => true,
            Ok(Some(value)) if value.truthy() == on => true,
            Ok(_) => {
                std::thread::sleep(Duration::from_millis(300));
                match ask() {
                    Err(_) => true,
                    Ok(value) => value.is_some_and(|v| v.truthy() == on),
                }
            }
        }
    }


    pub(super) fn start_network(self: &Shared) {
        self.start_osc();
        self.start_lan();
    }

    pub(super) fn start_osc(self: &Shared) {
        let _one = self.osc_starting.locked();
        if !self.quitting.load(Ordering::Acquire) {
            self.start_osc_with(true);
        }
    }

    /// The three-second service watch repairs failed starts without waiting for a settings change.
    /// Keep a working pair of sockets when only discovery needs another try.
    pub(super) fn keep_osc(self: &Shared) {
        let _one = self.osc_starting.locked();
        if self.quitting.load(Ordering::Acquire) || !self.with_settings(|s| s.osc.enabled) { return; }
        let mut service = self.osc.locked();
        if let Some(osc) = service.as_mut().filter(|o| o.listening()) {
            osc.keep_discovery();
            return;
        }
        let lost = service.is_some();
        drop(service);
        // Some harnesses start the loops alone, with no request for sockets.
        if orbiters_core::osc::VRCHAT_RUNS_HERE && (lost || self.view().osc.error.is_some()) {
            self.start_osc_with(true);
        }
    }

    /// Runs `f` with the OSC service when it runs (tests point it at a stand-in VRChat).
    pub fn with_osc<R>(&self, f: impl FnOnce(&OscService) -> R) -> Option<R> {
        #[cfg(target_os = "macos")]
        let local_allowed = super::lan::loopback_allowed(&self.view().settings.osc.remote);
        let held = self.osc.locked();
        let service = held.as_ref()?;
        // A settings change replaces the service on another thread. Never send to the old
        // loopback or use its query while the chosen peer is already on the network.
        #[cfg(target_os = "macos")]
        if !local_allowed && service.vrchat_target().is_some_and(|to| to.ip().is_loopback()) {
            return None;
        }
        Some(f(service))
    }

    /// Makes VRChat find the OSC service again (the Reconnect button, or VRChat quiet for a while): without it VRChat
    /// sends no avatar parameter, so nothing on the avatar reaches N4N0 (Talk, a hand on N4N0, N4N0's screen).
    pub fn osc_rediscover(&self) {
        self.with_osc(|o| o.rediscover());
        self.lan.look_again();
    }

    /// VRChat's OSC turned on again while nothing was heard ([`OscOffWatch::came_back`], batch 1227 round 7). In the sandbox turn of round 6
    /// VRChat sent nothing after its OSC came back, neither to the service it knew from before nor to one started while its OSC was off,
    /// and [`Self::osc_rediscover`]'s answer under the same name changes nothing for a VRChat that knows it. The service starts again on new
    /// ports, so under a new name (its instance carries its OSC port): a goodbye for the old one, and the new one announced as at a start
    /// with VRChat's OSC on, the case that always worked.
    pub(super) fn osc_found_anew(self: &Shared) {
        // The Mac's keeper owns port 9001. Wake it to replace its service
        // without racing the LAN selection or changing VRChat's default port.
        #[cfg(target_os = "macos")]
        if self.own_osc_game() && !self.quitting.load(Ordering::Acquire) && self.with_settings(|s| s.osc.enabled) {
            self.lan.settings_changed();
            return;
        }
        if !orbiters_core::osc::VRCHAT_RUNS_HERE || self.quitting.load(Ordering::Acquire) || !self.with_settings(|s| s.osc.enabled) {
            return;
        }
        let _one = self.osc_starting.locked();
        self.start_osc_with(true);
    }

    /// Starts OSC; without `advertise` nothing listens beyond the loopback interface (tests).
    pub fn start_osc_with(self: &Shared, advertise: bool) {
        // The service before goes outside the lock: stopping it waits for its receiving thread, which may be calling in.
        let before = self.osc.locked().take();
        self.update_if(|s| {
            if !s.osc.listening { return false; }
            *s.osc = state::OscStatus { enabled: s.settings.osc.enabled, ..Default::default() };
            true
        });
        drop(before);
        // No VRChat is asked any more over the service that went: a camera answer of it is no one's now.
        self.camera_route_changed();
        let (enabled, vrchat_port) = self.with_settings(|s| (s.osc.enabled, s.osc.vrchat_port));
        if !enabled {
            self.update(|s| *s.osc = state::OscStatus { enabled: false, ..Default::default() });
            return;
        }
        // Where VRChat runs elsewhere, the network's keeper starts it, once it knows on which of this computer's networks
        // (`lan`); a change of settings reaches it there.
        if !orbiters_core::osc::VRCHAT_RUNS_HERE && advertise {
            self.lan.settings_changed();
            return;
        }
        let network = Network::Loopback { vrchat_port };
        let discovery = if advertise { orbiters_core::osc::Discovery::Mdns } else { orbiters_core::osc::Discovery::Off };
        self.start_osc_on(network, discovery, orbiters_core::osc::Ports::default());
    }

    /// Starts OSC for the VRChat `network` says, replacing any that runs.
    pub(super) fn apply_camera_seed(&self, generation:u64, route: u64, open:bool) -> bool {
        self.update_if(|s| {
            // The OSC start's seed: for its connection, and for the VRChat it asked (a followed VRChat may change
            // within one connection: verify-controller, C-8).
            if self.osc_generation.load(Ordering::Acquire)!=generation || self.camera_route.load(Ordering::Acquire) != route || s.camera_open_said.is_some() { return false; }
            s.camera_open_said=Some(open);
            true
        })
    }

    pub(super) fn start_osc_on(self: &Shared, network: Network, discovery: orbiters_core::osc::Discovery, ports: orbiters_core::osc::Ports) {
        let generation=self.osc_generation.fetch_add(1,Ordering::AcqRel)+1;
        self.camera_route_changed();
        self.camera_scan.locked().take();
        self.release_camera_stream(STREAM_OWNER_QR);
        self.release_camera_stream(STREAM_OWNER_LINKS);
        self.invalidate_kit(None);
        self.update(|s| { s.camera_tools.qr_generation+=1; s.camera_tools.qr=camera_tools::Qr::Off; s.camera_tools.links_generation+=1; s.camera_tools.links=camera_tools::Links::Off; s.camera_open_said = None; s.orbit.camera_panel_seen_ns = None; });
        { let mut osc=self.osc_values.locked(); osc.camera_received=None; osc.camera_closed_at=None; osc.camera_command=None; osc.camera_commanded.clear(); }
        let parameter = RECORD_PARAMETER.to_string();
        let ctl = self.clone();
        let wanted = vec![parameter.clone()];
        // Starting a recording reads VRChat's current values over HTTP: the record toggle is acted on on the action
        // thread, in order (`record_toggled`).
        let name = "Orbiters - N4N0";
        // A fixed port otherwise gives the same mDNS instance at every start.
        #[cfg(target_os = "macos")]
        let local_name;
        #[cfg(target_os = "macos")]
        let name = if matches!(network, Network::Loopback { .. }) && ports.osc != 0 {
            local_name = format!("{name}-{generation}");
            local_name.as_str()
        } else {
            name
        };
        #[cfg(target_os = "macos")]
        let loopback = matches!(network, Network::Loopback { .. });
        let result = OscService::start_with(name, &wanted, network, discovery, ports, move |events, at_ns| {
            #[cfg(target_os = "macos")]
            if loopback && !super::lan::loopback_allowed(&ctl.view().settings.osc.remote) {
                return;
            }
            ctl.on_osc_events(events, at_ns, &parameter);
        });
        match result {
            Ok(service) => {
                // Exercise a one-way connection in a leased, loopback-only
                // sandbox without changing VRChat, mDNS or Windows firewall.
                let one_way = std::env::var_os("ORBITERS_VR_SANDBOX_LEASE").is_some()
                    && std::env::var_os("ORBITERS_NO_NETWORK_LISTENING").as_deref() == Some(std::ffi::OsStr::new("1"))
                    && std::env::var_os("ORBITERS_SANDBOX_LOGS").is_some_and(|p| std::path::PathBuf::from(p).join("no-inbound-osc").is_file());
                if one_way {
                    log_info!("sandbox: discarding inbound OSC datagrams"); // i18n: not shown (diagnostics)
                    service.set_datagram_filter(Some(Arc::new(|_, _| false)));
                } else {
                    service.set_datagram_filter(Some(crate::roster::datagram_filter(self.sides.clone())));
                }
                if let Some(lent) = self.sides.lent() {
                    service.lend(lent.query.map(|q| (std::net::SocketAddr::from(([127, 0, 0, 1], lent.osc_in)), q)));
                }
                let (port, adv) = (service.osc_port, service.advertising());
                let replaced = self.osc.locked().replace(service);
                drop(replaced);
                self.update(|s| *s.osc = state::OscStatus { enabled: true, listening: true, advertising: adv, port: Some(port), ..Default::default() });
                let ctl = self.clone();
                orbiters_core::threads::start("osc-camera-seen", move || {
                    for _ in 0..100 {
                        if ctl.osc_generation.load(Ordering::Acquire)!=generation || ctl.view().camera_open_said.is_some() { break; }
                        let route = ctl.camera_route.load(Ordering::Acquire);
                        let camera = ctl.camera_values().into_iter().find_map(|(p,v)| match v {
                            OscValue::Int(mode) if p == CAMERA_MODE => Some(mode != 0),
                            _ => None,
                        });
                        if let Some(open) = camera {
                            if ctl.apply_camera_seed(generation, route, open) {
                                break;
                            }
                        }
                        std::thread::sleep(Duration::from_millis(100));
                    }
                });
            }
            Err(e) => self.update(|s| *s.osc = state::OscStatus { enabled: true, error: Some(e.to_string()), ..Default::default() }),
        }
    }

}

#[cfg(test)]
mod osc_off_tests {
    use super::*;

    /// One second of VRChat as the watcher sees it.
    #[derive(Clone, Copy)]
    struct Second {
        running: bool,
        found: bool,
        /// Something came from VRChat this second.
        heard: bool,
        /// What its tree lists if read.
        tree: TreeLook,
        port_taken: Option<u16>,
    }

    const ON_STILL: Second = Second { running: true, found: true, heard: false, tree: TreeLook::Values, port_taken: None };
    const ON_MOVING: Second = Second { heard: true, ..ON_STILL };
    const OFF: Second = Second { tree: TreeLook::NoValues, ..ON_STILL };

    /// Runs the watch second by second as the watcher does (reading the tree only when it asks), from the first second a VRChat
    /// is seen; the verdict of every second.
    fn run(seconds: impl IntoIterator<Item = Second>) -> Vec<VrchatOsc> {
        let t0 = Instant::now();
        let mut watch = OscOffWatch::default();
        let mut since: Option<Instant> = None;
        let mut heard: Option<Instant> = None;
        let mut out = Vec::new();
        for (i, s) in seconds.into_iter().enumerate() {
            let now = t0 + Duration::from_secs(i as u64);
            since = if s.running { since.or(Some(t0)) } else { None };
            if s.heard {
                heard = Some(now);
            }
            let running_for = since.map(|t| now - t);
            let quiet = heard.map_or(Duration::MAX, |t| now - t);
            let tree = watch.wants_look(running_for, s.found, quiet, now).then_some(s.tree);
            out.push(watch.step(OscFacts { running_for, found: s.found, quiet, tree, port_taken: s.port_taken }, now));
        }
        out
    }

    /// The seconds at which [`OscOffWatch::came_back`] says VRChat's OSC turned on again (the OSC service is then started anew).
    fn backs(seconds: impl IntoIterator<Item = Second>) -> Vec<usize> {
        let t0 = Instant::now();
        let mut watch = OscOffWatch::default();
        let (mut since, mut heard): (Option<Instant>, Option<Instant>) = (None, None);
        let mut out = Vec::new();
        for (i, s) in seconds.into_iter().enumerate() {
            let now = t0 + Duration::from_secs(i as u64);
            since = if s.running { since.or(Some(t0)) } else { None };
            if s.heard {
                heard = Some(now);
            }
            let running_for = since.map(|t| now - t);
            let quiet = heard.map_or(Duration::MAX, |t| now - t);
            let tree = watch.wants_look(running_for, s.found, quiet, now).then_some(s.tree);
            watch.step(OscFacts { running_for, found: s.found, quiet, tree, port_taken: s.port_taken }, now);
            if watch.came_back() {
                out.push(i);
            }
        }
        out
    }

    /// Batch 1227 round 7, the sandbox turn of round 6 as its log has it: OSC on and moving for 5 min (23:06:50), off for 82 s (23:11:53 to
    /// 23:13:15), then on and standing still, and VRChat sent nothing more. Said once, within 10 s of OSC on: the service starts anew there.
    #[test]
    fn osc_turned_on_again_with_nothing_heard_starts_the_service_anew_once() {
        let at = backs(std::iter::repeat_n(ON_MOVING, 300).chain(std::iter::repeat_n(OFF, 82)).chain(std::iter::repeat_n(ON_STILL, 300)));
        assert_eq!(at.len(), 1, "{at:?}");
        assert!((382..=382 + OSC_TREE_LOOK_EVERY.as_secs() as usize).contains(&at[0]), "{at:?}");
        // The app started again with OSC off (23:15:20), then OSC on (23:16:42): the same.
        let at = backs(std::iter::repeat_n(OFF, 82).chain(std::iter::repeat_n(ON_STILL, 300)));
        assert_eq!(at.len(), 1, "{at:?}");
        assert!((82..=92).contains(&at[0]), "{at:?}");
        // A quick off and on, before any warning showed: caught too.
        let at = backs(std::iter::repeat_n(ON_MOVING, 60).chain(std::iter::repeat_n(OFF, 35)).chain(std::iter::repeat_n(ON_STILL, 120)));
        assert_eq!(at.len(), 1, "{at:?}");
    }

    /// Not when VRChat sends again by itself (nothing to do), nor at a world change's short empty tree, nor while OSC stays on or off.
    #[test]
    fn nothing_is_started_anew_while_vrchat_sends_or_at_a_world_change() {
        assert_eq!(backs(std::iter::repeat_n(OFF, 90).chain(std::iter::repeat_n(ON_MOVING, 60))), Vec::<usize>::new());
        let empty = Second { tree: TreeLook::NoValues, ..ON_STILL };
        let gone = Second { tree: TreeLook::NoAvatarTree, ..ON_STILL };
        let world = std::iter::once(ON_MOVING).chain(std::iter::repeat_n(ON_STILL, 120)).chain(std::iter::repeat_n(gone, 14)).chain(std::iter::repeat_n(empty, 14)).chain(std::iter::repeat_n(ON_STILL, 120));
        assert_eq!(backs(world), Vec::<usize>::new());
        assert_eq!(backs(std::iter::once(ON_MOVING).chain(std::iter::repeat_n(ON_STILL, 600))), Vec::<usize>::new());
        assert_eq!(backs(std::iter::repeat_n(OFF, 600)), Vec::<usize>::new());
    }

    fn first_off(verdicts: &[VrchatOsc]) -> Option<usize> {
        verdicts.iter().position(|v| *v != VrchatOsc::NotOff)
    }

    /// OSC off from VRChat's start: said within about a minute, never in its first 45 s.
    #[test]
    fn osc_off_from_the_start_is_said_within_a_minute() {
        let v = run(std::iter::repeat_n(OFF, 120));
        let at = first_off(&v).expect("said");
        assert!((45..=60).contains(&at), "said at {at} s");
        assert!(v[at..].iter().all(|x| *x == VrchatOsc::Off), "and stays");
    }

    /// OSC turned off during play (the sandbox turn's case): said about 45 s after the last message, not before.
    #[test]
    fn osc_turned_off_while_playing_is_said_within_a_minute() {
        let v = run(std::iter::repeat_n(ON_MOVING, 90).chain(std::iter::repeat_n(OFF, 90)));
        let at = first_off(&v).expect("said") - 90;
        assert!((40..=60).contains(&at), "said {at} s after OSC went off");
    }

    /// Turning OSC on clears it within seconds: from the first message, or from the values its tree lists.
    #[test]
    fn turning_osc_on_clears_it_within_seconds() {
        let v = run(std::iter::repeat_n(OFF, 90).chain(std::iter::repeat_n(ON_MOVING, 10)));
        assert_eq!(v[89], VrchatOsc::Off);
        assert_eq!(v[90], VrchatOsc::NotOff, "at the first message");
        let v = run(std::iter::repeat_n(OFF, 90).chain(std::iter::repeat_n(ON_STILL, 30)));
        let cleared = v[90..].iter().position(|x| *x == VrchatOsc::NotOff).expect("cleared");
        assert!(cleared <= OSC_TREE_LOOK_EVERY.as_secs() as usize, "cleared {cleared} s after, from the tree alone");
        assert!(v[90 + cleared..].iter().all(|x| *x == VrchatOsc::NotOff));
    }

    /// Standing still and silent with OSC on: nothing comes for minutes, but the tree lists values. Never said.
    #[test]
    fn standing_still_and_silent_with_osc_on_is_never_called_off() {
        let v = run(std::iter::once(ON_MOVING).chain(std::iter::repeat_n(ON_STILL, 600)));
        assert_eq!(first_off(&v), None);
    }

    /// An avatar with no parameter of its own still lists VRChat's own (`VRMode`, `GestureLeft`…) and `/avatar/change` with values.
    #[test]
    fn an_avatar_with_no_parameter_of_its_own_still_reads_as_on() {
        let tree = serde_json::json!({ "FULL_PATH": "/avatar", "CONTENTS": {
            "change": { "FULL_PATH": "/avatar/change", "TYPE": "s", "ACCESS": 3, "VALUE": ["avtr_x"] },
            "parameters": { "FULL_PATH": "/avatar/parameters", "CONTENTS": {
                "VRMode": { "FULL_PATH": "/avatar/parameters/VRMode", "TYPE": "i", "ACCESS": 1, "VALUE": [0] },
            } },
        } });
        let mut values = Vec::new();
        orbiters_core::osc::tree_values(&tree, &mut values);
        assert_eq!(TreeLook::of(&Ok(values)), TreeLook::Values);
        // As measured with OSC off: the avatar's node kept, no value under it.
        let off = serde_json::json!({ "FULL_PATH": "/avatar", "ACCESS": 0, "CONTENTS": { "parameters": { "FULL_PATH": "/avatar/parameters", "ACCESS": 0, "CONTENTS": {
            "Plain": { "FULL_PATH": "/avatar/parameters/Plain", "ACCESS": 0, "CONTENTS": {} } } } } });
        let mut values = Vec::new();
        orbiters_core::osc::tree_values(&off, &mut values);
        assert_eq!(TreeLook::of(&Ok(values)), TreeLook::NoValues);
    }

    /// VRChat still loading: no avatar tree yet (404), nothing sent. Not said for two minutes; past them a 404 counts as no value.
    #[test]
    fn vrchat_still_loading_is_not_called_off() {
        let loading = Second { tree: TreeLook::NoAvatarTree, ..OFF };
        let v = run(std::iter::repeat_n(loading, 120));
        assert_eq!(first_off(&v), None);
        let v = run(std::iter::repeat_n(loading, 200));
        let at = first_off(&v).expect("said once loading is long past");
        assert!((120..=150).contains(&at), "said at {at} s");
        // A VRChat that does not answer in time says nothing either way.
        let v = run(std::iter::repeat_n(Second { tree: TreeLook::Unanswered, ..OFF }, 300));
        assert_eq!(first_off(&v), None);
    }

    /// A world change with OSC on: the avatar reloads, its tree empties for up to half a minute and nothing comes meanwhile. Not said.
    #[test]
    fn a_world_change_with_osc_on_is_not_called_off() {
        let empty = Second { tree: TreeLook::NoValues, ..ON_STILL };
        let gone = Second { tree: TreeLook::NoAvatarTree, ..ON_STILL };
        let seconds = std::iter::once(ON_MOVING)
            .chain(std::iter::repeat_n(ON_STILL, 120))
            .chain(std::iter::repeat_n(gone, 14))
            .chain(std::iter::repeat_n(empty, 14))
            .chain(std::iter::repeat_n(ON_STILL, 120));
        assert_eq!(first_off(&run(seconds)), None);
    }

    /// VRChat closed: nothing said, and a VRChat started later starts over.
    #[test]
    fn vrchat_closed_is_never_called_off() {
        let closed = Second { running: false, found: false, ..OFF };
        let v = run(std::iter::repeat_n(OFF, 90).chain(std::iter::repeat_n(closed, 30)).chain(std::iter::repeat_n(OFF, 30)));
        assert_eq!(v[89], VrchatOsc::Off);
        assert!(v[90..].iter().all(|x| *x == VrchatOsc::NotOff), "closed, then just started again");
    }

    /// N4N0 started after VRChat: the watch counts from N4N0's first look and reads the tree itself, needing no announcement it
    /// missed. Said within about a minute of N4N0's start with OSC off; never with OSC on and the person still.
    #[test]
    fn n4n0_started_after_vrchat_tells_within_a_minute() {
        let v = run(std::iter::repeat_n(OFF, 90));
        assert!(first_off(&v).is_some_and(|at| at <= 60));
        assert_eq!(first_off(&run(std::iter::repeat_n(ON_STILL, 300))), None);
    }

    /// Its OSCQuery service not found: Orbiters cannot tell (VRChat advertises it with OSC on or off). Not said.
    #[test]
    fn vrchat_s_service_not_found_says_nothing() {
        let v = run(std::iter::repeat_n(Second { found: false, ..OFF }, 300));
        assert_eq!(first_off(&v), None);
    }

    /// Who holds VRChat's port: another program is told apart from VRChat itself, Orbiters and nobody.
    #[test]
    fn only_another_program_holding_vrchat_s_port_counts() {
        assert!(port_held_by_another(Some(4242), &[1000, 1001]));
        assert!(!port_held_by_another(Some(1001), &[1000, 1001]), "VRChat itself");
        assert!(!port_held_by_another(Some(std::process::id()), &[1000]), "Orbiters");
        assert!(!port_held_by_another(None, &[1000]), "nobody");
    }

    /// Another program holds VRChat's OSC port: said as such once VRChat says nothing and lists no value; never while it is heard.
    #[test]
    fn another_program_on_vrchat_s_port_is_said_as_such() {
        let taken = Second { port_taken: Some(9000), ..OFF };
        let v = run(std::iter::repeat_n(taken, 90));
        assert_eq!(v[89], VrchatOsc::PortTaken(9000));
        let heard = Second { port_taken: Some(9000), ..ON_MOVING };
        assert_eq!(first_off(&run(std::iter::repeat_n(heard, 300))), None);
    }
}
