//! A SteamVR runtime that answers in this process (batch 1230, stream "idle"): the resource bench (`--vr-idle-bench`) runs the
//! overlay's real loop against it without SteamVR, a headset or VRChat, and reads how many calls each turn makes into SteamVR
//! ([`crate::calls::entries`]), how often the loop and its threads wake and what they cost. It answers what an overlay beside
//! VRChat sees with nothing of ours shown: a headset worn, two controllers, VRChat's scene in focus, no dashboard, no event;
//! the bench presses buttons and moves hands through [`controls`] to time the overlay's answers. Nothing here is ever used by
//! the app itself: only [`crate::Client::connect_stand_in`] reaches it.
//!
//! Every answer has the signature of the entry it stands for (Valve's `openvr_capi.h`); an entry with no answer of its own
//! returns zero, which every caller here reads as "no error", "false" or "none".

use crate::input::{AnalogData, DigitalData, PoseData};
use crate::{ClientCoreVtbl, Event, Matrix34, Pose, MAX_DEVICES};
use std::collections::HashMap;
use std::ffi::{c_char, c_void, CStr};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

const ENTRIES: usize = 128;

/// What the bench sets, and what it reads back.
pub struct Controls {
    /// The process SteamVR says has the scene (VRChat's, as the bench tells the service).
    pub scene_pid: AtomicU32,
    /// The headset worn (activity level "user interaction").
    pub worn: AtomicBool,
    /// SteamVR's dashboard up.
    pub dashboard: AtomicBool,
    /// Device poses: the headset, the left and the right controller.
    pub poses: Mutex<[Matrix34; 3]>,
    /// How far the play space has carried the person: raw poses are the standing ones less this. (A place stays in the standing space whatever it was told in, as in SteamVR.)
    pub carried: Mutex<[f32; 3]>,
    /// The headset as the scene application was given it for the frame it draws now.
    pub draws_from: Mutex<Option<Matrix34>>,
    /// How fast each goes, metres a second: asked for a pose ahead of now, the stand-in foresees it by that, as SteamVR does. At rest unless set.
    pub speeds: Mutex<[[f32; 3]; 3]>,
    /// How many frames a second the game that has the scene shows; 0: SteamVR has no record of any.
    pub game_hz: AtomicU32,
    /// The controllers' own poses answer the pose actions (their lasers), by the hand in the action's name; off: no such action is active.
    pub lasers: AtomicBool,
    /// Actions held down, by the name the overlay asked their handle for (`/actions/orbit/in/menu_left`...).
    pressed: Mutex<HashMap<String, Instant>>,
    /// Overlays shown now, and every show, hide and new picture with its time: the overlay's answers, timed.
    pub log: Mutex<Vec<(Instant, Answer, u64)>>,
    /// Overlays shown now.
    shown: Mutex<std::collections::HashSet<u64>>,
    /// Overlay keys by handle.
    pub keys: Mutex<HashMap<u64, String>>,
    /// Where each overlay was last placed: in the room, or on that device.
    places: Mutex<HashMap<u64, (Option<u32>, Matrix34)>>,
    names: Mutex<Vec<String>>,
    /// Reads of each action by handle (digital and analog), for the bench's breakdown.
    reads: Mutex<HashMap<u64, u64>>,
    next_handle: AtomicU64,
    started: Instant,
    /// The headset's refresh rate.
    pub hz: f32,
}

/// What the overlay did to one of its overlays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Shown,
    Hidden,
    Picture,
    Alpha,
    Placed,
}

impl Controls {
    /// `action` (its full name, or its name's end) held down or let go now.
    pub fn press(&self, action: &str, down: bool) {
        let names = self.names.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let mut pressed = self.pressed.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for name in names.iter().filter(|n| n.as_str() == action || n.ends_with(action)) {
            if down {
                pressed.insert(name.clone(), Instant::now());
            } else {
                pressed.remove(name);
            }
        }
    }

    /// Every action name the overlay asked a handle for.
    pub fn action_names(&self) -> Vec<String> {
        self.names.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// Reads of each action so far, by its name.
    pub fn action_reads(&self) -> Vec<(String, u64)> {
        let reads = self.reads.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let mut out: Vec<(String, u64)> = reads.into_iter().map(|(h, n)| (self.name_of(h).unwrap_or_else(|| format!("#{h}")), n)).collect();
        out.sort();
        out
    }

    /// Answers of ours (any kind) between `from` and `to`.
    pub fn answers_between(&self, from: Instant, to: Instant) -> usize {
        self.log.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().filter(|(at, _, _)| *at >= from && *at < to).count()
    }

    /// The poses `seconds` from now.
    fn ahead(&self, seconds: f32) -> [Matrix34; 3] {
        let mut at = *self.poses.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let speeds = *self.speeds.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for (at, speed) in at.iter_mut().zip(speeds) {
            (0..3).for_each(|i| at.m[i][3] += speed[i] * seconds);
        }
        at
    }

    fn read(&self, handle: u64) {
        *self.reads.lock().unwrap_or_else(std::sync::PoisonError::into_inner).entry(handle).or_default() += 1;
    }

    /// The first answer of `kind` after `since` (to any overlay), with when it came.
    pub fn first_after(&self, since: Instant, kind: Answer) -> Option<(Instant, u64)> {
        self.log.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().find(|(at, k, _)| *at >= since && *k == kind).map(|(at, _, h)| (*at, *h))
    }

    fn carry(&self, m: &mut Matrix34, way: f32) {
        let by = *self.carried.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        (0..3).for_each(|i| m.m[i][3] += way * by[i]);
    }

    /// Every overlay there is: its key, whether it shows, and where it is now (in the standing space, or on that device).
    pub fn overlays(&self) -> Vec<(String, bool, Option<(Option<u32>, Matrix34)>)> {
        let keys = self.keys.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let shown = self.shown.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let places = self.places.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        keys.into_iter().map(|(h, key)| {
            (key, shown.contains(&h), places.get(&h).copied())
        }).collect()
    }

    fn note(&self, kind: Answer, handle: u64) {
        let mut log = self.log.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if log.len() < 200_000 {
            log.push((Instant::now(), kind, handle));
        }
    }

    fn handle(&self) -> u64 {
        self.next_handle.fetch_add(1, Ordering::Relaxed)
    }

    fn named(&self, name: &str) -> u64 {
        let mut names = self.names.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(i) = names.iter().position(|n| n == name) {
            return i as u64 + 1;
        }
        names.push(name.to_string());
        names.len() as u64
    }

    fn name_of(&self, handle: u64) -> Option<String> {
        let names = self.names.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        names.get((handle as usize).checked_sub(1)?).cloned()
    }
}

/// The stand-in's controls (made at the first use).
pub fn controls() -> &'static Controls {
    static CONTROLS: OnceLock<Controls> = OnceLock::new();
    CONTROLS.get_or_init(|| {
        let at = |x: f32, y: f32, z: f32| Matrix34 { m: [[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, y], [0.0, 0.0, 1.0, z]] };
        Controls {
            scene_pid: AtomicU32::new(0),
            worn: AtomicBool::new(true),
            dashboard: AtomicBool::new(false),
            // Standing, the hands down at the sides, palms in: nothing of ours in view.
            carried: Mutex::new([0.0; 3]),
            draws_from: Mutex::new(None),
            poses: Mutex::new([at(0.0, 1.7, 0.0), at(-0.25, 0.9, -0.1), at(0.25, 0.9, -0.1)]),
            speeds: Mutex::new([[0.0; 3]; 3]),
            game_hz: AtomicU32::new(0),
            lasers: AtomicBool::new(false),
            pressed: Mutex::new(HashMap::new()),
            log: Mutex::new(Vec::new()),
            shown: Mutex::new(Default::default()),
            keys: Mutex::new(HashMap::new()),
            places: Mutex::new(HashMap::new()),
            names: Mutex::new(Vec::new()),
            reads: Mutex::new(HashMap::new()),
            next_handle: AtomicU64::new(0x1000),
            started: Instant::now(),
            hz: 90.0,
        }
    })
}

#[repr(C)]
struct Core {
    vtbl: *const ClientCoreVtbl,
}

static VTBL: ClientCoreVtbl = ClientCoreVtbl { init, cleanup, is_interface_version_valid: valid, get_generic_interface: interface };

/// The stand-in's `IVRClientCore`.
pub(crate) fn core() -> *mut c_void {
    struct Shared(*mut c_void);
    // SAFETY: a leaked object that only holds the address of a static table.
    unsafe impl Send for Shared {}
    unsafe impl Sync for Shared {}
    static CORE: OnceLock<Shared> = OnceLock::new();
    CORE.get_or_init(|| Shared(Box::into_raw(Box::new(Core { vtbl: &VTBL })).cast())).0
}

unsafe extern "system" fn init(_: *mut c_void, _: i32, _: *const c_char) -> i32 {
    0
}
unsafe extern "system" fn cleanup(_: *mut c_void) {}
unsafe extern "system" fn valid(_: *mut c_void, _: *const c_char) -> i32 {
    1
}
unsafe extern "system" fn interface(_: *mut c_void, name: *const c_char, error: *mut i32) -> *mut c_void {
    // SAFETY: a NUL-terminated name and a valid out-parameter, from `Client::interface`.
    let name = unsafe { CStr::from_ptr(name) }.to_string_lossy();
    let table = tables().iter().find(|(n, _)| name.strip_prefix("FnTable:") == Some(n)).map(|(_, t)| t.as_ptr());
    // SAFETY: as above.
    unsafe { *error = if table.is_some() { 0 } else { 105 } };
    table.map_or(std::ptr::null_mut(), |t| t.cast_mut().cast())
}

type Tables = Vec<(&'static str, Box<[usize; ENTRIES]>)>;

fn tables() -> &'static Tables {
    static TABLES: OnceLock<Tables> = OnceLock::new();
    TABLES.get_or_init(|| {
        let blank = || Box::new([zero as *const () as usize; ENTRIES]);
        let mut system = blank();
        system[0] = eye_size as *const () as usize;
        system[2] = eye_sides as *const () as usize;
        system[5] = eye_to_head as *const () as usize;
        system[6] = since_vsync as *const () as usize;
        system[12] = poses as *const () as usize;
        system[16] = activity as *const () as usize;
        system[18] = index_for_role as *const () as usize;
        system[19] = role_of as *const () as usize;
        system[20] = class_of as *const () as usize;
        system[21] = connected as *const () as usize;
        system[23] = float_property as *const () as usize;
        system[24] = int_property as *const () as usize;
        let mut overlay = blank();
        overlay[0] = find_overlay as *const () as usize;
        overlay[1] = create_overlay as *const () as usize;
        overlay[3] = destroy_overlay as *const () as usize;
        overlay[16] = set_alpha as *const () as usize;
        overlay[47] = wait_frame_sync as *const () as usize;
        overlay[33] = placed as *const () as usize;
        overlay[35] = placed_on as *const () as usize;
        overlay[41] = projected as *const () as usize;
        overlay[43] = show as *const () as usize;
        overlay[44] = hide as *const () as usize;
        overlay[45] = is_visible as *const () as usize;
        overlay[60] = picture as *const () as usize;
        overlay[62] = picture as *const () as usize;
        overlay[67] = create_dashboard as *const () as usize;
        overlay[68] = dashboard_visible as *const () as usize;
        let mut input = blank();
        input[1] = handle_of as *const () as usize;
        input[2] = handle_of as *const () as usize;
        input[3] = handle_of as *const () as usize;
        input[5] = digital as *const () as usize;
        input[6] = analog as *const () as usize;
        input[7] = pose_action as *const () as usize;
        let mut compositor = blank();
        compositor[1] = tracking_space as *const () as usize;
        compositor[3] = last_poses as *const () as usize;
        compositor[10] = frame_timing as *const () as usize;
        compositor[11] = frame_timings as *const () as usize;
        compositor[24] = scene_focus as *const () as usize;
        compositor[35] = no_mirror as *const () as usize;
        let mut settings = blank();
        settings[7] = get_float as *const () as usize;
        vec![
            (crate::SYSTEM_VERSION, system),
            (crate::OVERLAY_VERSION, overlay),
            (crate::input::INPUT_VERSION, input),
            (crate::compositor::COMPOSITOR_VERSION, compositor),
            ("IVRSettings_003", settings),
            (crate::applications::APPLICATIONS_VERSION, blank()),
            (crate::chaperone::CHAPERONE_SETUP_VERSION, blank()),
            ("IVRDriverManager_001", blank()),
        ]
    })
}

// Every entry with no answer of its own: zero (no error, false, none). Called with any arguments, which the platforms this builds
// for leave to the caller to clean up.
unsafe extern "system" fn zero() -> usize {
    0
}

unsafe extern "system" fn eye_size(w: *mut u32, h: *mut u32) {
    // SAFETY: valid out-parameters, from `Client::eye_size`.
    unsafe { (*w, *h) = (2000, 2040) };
}

/// A headset's eyes: each sees farther outwards than towards the nose, and farther down than up.
unsafe extern "system" fn eye_sides(eye: i32, l: *mut f32, r: *mut f32, a: *mut f32, b: *mut f32) {
    let (out, inner) = (1.2, 0.9);
    // SAFETY: valid out-parameters, from `Client::projection_raw`.
    unsafe {
        (*l, *r) = if eye == 0 { (-out, inner) } else { (-inner, out) };
        (*a, *b) = (-1.2, 0.95);
    }
}

unsafe extern "system" fn eye_to_head(eye: i32) -> Matrix34 {
    let x = if eye == 0 { -0.032 } else { 0.032 };
    Matrix34 { m: [[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]] }
}

unsafe extern "system" fn since_vsync(seconds: *mut f32, frame: *mut u64) -> bool {
    let c = controls();
    let elapsed = c.started.elapsed().as_secs_f64();
    let period = 1.0 / f64::from(c.hz);
    // SAFETY: valid out-parameters, from `Client::time_since_vsync`.
    unsafe {
        *seconds = (elapsed % period) as f32;
        *frame = (elapsed / period) as u64;
    }
    true
}

unsafe extern "system" fn poses(universe: i32, seconds: f32, out: *mut Pose, count: u32) {
    let mut at = controls().ahead(seconds);
    if universe == crate::Universe::Raw as i32 {
        at.iter_mut().for_each(|m| controls().carry(m, -1.0));
    }
    // SAFETY: `count` poses, from `Client::poses`.
    let out = unsafe { std::slice::from_raw_parts_mut(out, (count as usize).min(MAX_DEVICES)) };
    for (i, pose) in out.iter_mut().enumerate() {
        *pose = match at.get(i) {
            Some(m) => Pose { device_to_absolute: *m, tracking_result: 200, pose_is_valid: true, device_is_connected: true, ..Default::default() },
            None => Pose::default(),
        };
    }
}

unsafe extern "system" fn activity(device: u32) -> i32 {
    if device == 0 && !controls().worn.load(Ordering::Relaxed) { 0 } else { 1 }
}

unsafe extern "system" fn index_for_role(role: i32) -> u32 {
    match role {
        1 => 1,
        2 => 2,
        _ => u32::MAX,
    }
}

unsafe extern "system" fn role_of(device: u32) -> i32 {
    match device {
        1 => 1,
        2 => 2,
        _ => 0,
    }
}

unsafe extern "system" fn class_of(device: u32) -> i32 {
    match device {
        0 => 1,
        1 | 2 => 2,
        _ => 0,
    }
}

unsafe extern "system" fn connected(device: u32) -> bool {
    device < 3
}

unsafe extern "system" fn float_property(_: u32, property: i32, error: *mut i32) -> f32 {
    let (value, code) = match property {
        p if p == crate::prop::DISPLAY_FREQUENCY => (controls().hz, 0),
        p if p == crate::prop::SECONDS_FROM_VSYNC_TO_PHOTONS => (0.011, 0),
        _ => (0.0, 1),
    };
    // SAFETY: a valid out-parameter, from `Client::float_property`.
    unsafe { *error = code };
    value
}

unsafe extern "system" fn int_property(_: u32, _: i32, error: *mut i32) -> i32 {
    // SAFETY: a valid out-parameter.
    unsafe { *error = 1 };
    0
}

unsafe extern "system" fn find_overlay(key: *const c_char, handle: *mut u64) -> i32 {
    let keys = controls().keys.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    // SAFETY: a NUL-terminated key, from `Overlay::find`.
    let key = unsafe { CStr::from_ptr(key) }.to_string_lossy();
    match keys.iter().find(|(_, k)| **k == *key) {
        Some((h, _)) => {
            // SAFETY: a valid out-parameter, from the same.
            unsafe { *handle = *h };
            0
        }
        // VROverlayError_UnknownOverlay.
        None => 10,
    }
}

unsafe extern "system" fn create_overlay(key: *const c_char, _: *const c_char, handle: *mut u64) -> i32 {
    let c = controls();
    let h = c.handle();
    // SAFETY: a NUL-terminated key and a valid out-parameter, from `Overlay::create`.
    unsafe {
        c.keys.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(h, CStr::from_ptr(key).to_string_lossy().into_owned());
        *handle = h;
    }
    0
}

unsafe extern "system" fn create_dashboard(key: *const c_char, name: *const c_char, main: *mut u64, thumb: *mut u64) -> i32 {
    // SAFETY: as `create_overlay`, twice.
    unsafe {
        create_overlay(key, name, main);
        *thumb = controls().handle();
    }
    0
}

unsafe extern "system" fn set_alpha(handle: u64, _: f32) -> i32 {
    controls().note(Answer::Alpha, handle);
    0
}

unsafe extern "system" fn wait_frame_sync(_: u32) -> i32 {
    let c = controls();
    let period = 1.0 / f64::from(c.hz);
    let left = period - c.started.elapsed().as_secs_f64() % period;
    std::thread::sleep(std::time::Duration::from_secs_f64(left));
    0
}

unsafe extern "system" fn placed(handle: u64, universe: i32, at: *const Matrix34) -> i32 {
    // SAFETY: a valid matrix, from `Overlay::set_transform_absolute`.
    let mut at = unsafe { *at };
    if universe == crate::Universe::Raw as i32 {
        controls().carry(&mut at, 1.0);
    }
    put(handle, None, at)
}

unsafe extern "system" fn placed_on(handle: u64, device: u32, at: *const Matrix34) -> i32 {
    // SAFETY: a valid matrix, from `Overlay::set_transform_device_relative`.
    put(handle, Some(device), unsafe { *at })
}

unsafe extern "system" fn projected(handle: u64, _: i32, _: *const Matrix34, _: *const [f32; 4], _: i32) -> i32 {
    controls().note(Answer::Placed, handle);
    0
}

fn put(handle: u64, on: Option<u32>, at: Matrix34) -> i32 {
    let c = controls();
    c.places.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(handle, (on, at));
    c.note(Answer::Placed, handle);
    0
}

unsafe extern "system" fn destroy_overlay(handle: u64) -> i32 {
    let c = controls();
    c.keys.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&handle);
    c.shown.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&handle);
    c.places.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&handle);
    0
}

unsafe extern "system" fn show(handle: u64) -> i32 {
    let c = controls();
    c.shown.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(handle);
    c.note(Answer::Shown, handle);
    0
}

unsafe extern "system" fn hide(handle: u64) -> i32 {
    let c = controls();
    c.shown.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&handle);
    c.note(Answer::Hidden, handle);
    0
}

unsafe extern "system" fn is_visible(handle: u64) -> bool {
    controls().shown.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains(&handle)
}

unsafe extern "system" fn picture(handle: u64) -> i32 {
    controls().note(Answer::Picture, handle);
    0
}

unsafe extern "system" fn dashboard_visible() -> bool {
    controls().dashboard.load(Ordering::Relaxed)
}

unsafe extern "system" fn handle_of(name: *const c_char, handle: *mut u64) -> i32 {
    // SAFETY: a NUL-terminated name and a valid out-parameter, from `Input::action` and its kin.
    unsafe { *handle = controls().named(&CStr::from_ptr(name).to_string_lossy()) };
    0
}

unsafe extern "system" fn digital(action: u64, data: *mut DigitalData, _: u32, _: u64) -> i32 {
    let c = controls();
    c.read(action);
    let since = c.name_of(action).and_then(|n| c.pressed.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&n).copied());
    // SAFETY: a valid out-parameter, from `Input::digital_for`.
    unsafe {
        *data = DigitalData { active: true, active_origin: 1, state: since.is_some(), changed: false, update_time: -since.map_or(0.0, |s| s.elapsed().as_secs_f32()) };
    }
    0
}

unsafe extern "system" fn analog(action: u64, data: *mut AnalogData, _: u32, _: u64) -> i32 {
    controls().read(action);
    // SAFETY: a valid out-parameter, from `Input::analog`.
    unsafe { *data = AnalogData { active: true, active_origin: 1, ..Default::default() } };
    0
}

unsafe extern "system" fn pose_action(action: u64, _: i32, seconds: f32, data: *mut PoseData, _: u32, _: u64) -> i32 {
    let c = controls();
    let mut answer = PoseData::default();
    let hand = c.lasers.load(Ordering::Relaxed).then(|| c.name_of(action)).flatten().and_then(|n| if n.ends_with("left") { Some(1) } else if n.ends_with("right") { Some(2) } else { None });
    if let Some(hand) = hand {
        answer.active = true;
        answer.pose.device_to_absolute = c.ahead(seconds)[hand];
        (answer.pose.pose_is_valid, answer.pose.device_is_connected) = (true, true);
    }
    // SAFETY: a valid out-parameter, from `Input::pose`.
    unsafe { *data = answer };
    0
}

/// The newest frame's, as SteamVR has it; none while no game's frames are counted.
unsafe extern "system" fn tracking_space() -> i32 {
    crate::Universe::Standing as i32
}

unsafe extern "system" fn last_poses(_: *mut Pose, _: u32, game: *mut Pose, _: u32) -> i32 {
    let at = *controls().draws_from.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    // SAFETY: room for one pose, from `Compositor::draws_from`.
    unsafe { *game = Pose { device_to_absolute: at.unwrap_or(Matrix34::IDENTITY), pose_is_valid: at.is_some(), ..Pose::default() } };
    0
}

unsafe extern "system" fn frame_timing(out: *mut crate::compositor::FrameTiming, _: u32) -> bool {
    // SAFETY: one entry, from `Compositor::frame_timing`.
    unsafe { frame_timings(out, 1) == 1 }
}

unsafe extern "system" fn frame_timings(out: *mut crate::compositor::FrameTiming, count: u32) -> u32 {
    let c = controls();
    let hz = f64::from(c.game_hz.load(Ordering::Relaxed));
    let newest = (c.started.elapsed().as_secs_f64() * hz) as u32;
    let n = count.min(newest);
    for i in 0..n {
        let index = newest - n + 1 + i;
        // SAFETY: `count` entries, from `Compositor::frame_timings`.
        let timing = unsafe { &mut *out.add(i as usize) };
        timing.frame_index = index;
        timing.system_time_s = f64::from(index) / hz;
    }
    n
}

unsafe extern "system" fn scene_focus() -> u32 {
    controls().scene_pid.load(Ordering::Relaxed)
}

unsafe extern "system" fn no_mirror(_: i32, _: *mut c_void, _: *mut *mut c_void) -> i32 {
    // EVRCompositorError_SharedTexturesNotSupported: no eye pictures from a stand-in.
    106
}

unsafe extern "system" fn get_float(_: *const c_char, _: *const c_char, error: *mut i32) -> f32 {
    // SAFETY: a valid out-parameter.
    unsafe { *error = 0 };
    0.0
}

#[allow(dead_code)]
fn _event_size_is_known() -> usize {
    std::mem::size_of::<Event>()
}
