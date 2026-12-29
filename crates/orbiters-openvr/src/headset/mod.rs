//! SteamVR's part, played for the overlay on a Mac: the same tables of functions as SteamVR's client gives ([`crate::Client`]), answered from the memory shared with
//! obelisk-cli's `vrhost` ([`file`]), which shows the overlays in the headset and says what the head and the hands do. `docs/mac-vr-overlay.md` has the whole of it.
//!
//! An entry with no answer of its own returns zero, which every caller here reads as "no error", "false" or "none", as in [`crate::stand_in`].

pub mod bindings;
pub mod file;
pub mod home;
pub mod stand_in;
#[cfg(test)]
mod tests;

use crate::input::{AnalogData, DigitalData, PoseData};
use crate::{overlay_flag, ClientCoreVtbl, Event, Matrix34, Pose, MAX_DEVICES};
use bindings::{Actions, Active, Input};
use file::{Drawer, Place};
use std::collections::{BTreeMap, VecDeque};
use std::ffi::{c_char, c_void, CStr};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

const ENTRIES: usize = 128;
/// `EVROverlayError` of the refusals given here.
const UNKNOWN: i32 = 10;
const INVALID_HANDLE: i32 = 11;
const LIMIT: i32 = 13;
const KEY_IN_USE: i32 = 17;
const INVALID_DEVICE: i32 = 18;
const REFUSED: i32 = 23;
/// A pose older than this is none, and none is foreseen further than the second.
const STALE_NS: i64 = 500_000_000;
const AHEAD_NS: i64 = 100_000_000;
/// `vrhost` gone for this long: SteamVR quits. (Between the headset without a game and the game's own start there is none for a while.)
const GONE_NS: u64 = 60_000_000_000;
const HANDS: usize = 2;

/// Where the controller's own origin, which OpenVR's pose is of, lies in OpenXR's grip: what VRChat is given for a Touch controller, or every place kept on a hand would be
/// off. The numbers are those of Valve's model of it (`openxr_grip`: turned by 20.6 degrees, 10 cm behind).
pub fn raw_in_grip(hand: usize) -> Matrix34 {
    let (s, c) = 20.6f32.to_radians().sin_cos();
    let x = if hand == 0 { 0.007 } else { -0.007 };
    Matrix34 { m: [[1.0, 0.0, 0.0, x], [0.0, c, -s, -0.001_829_41], [0.0, s, c, 0.101_948_2]] }.inverse()
}

fn times(a: &Matrix34, b: &Matrix34) -> Matrix34 {
    Matrix34 { m: std::array::from_fn(|r| std::array::from_fn(|c| (0..3).map(|k| a.m[r][k] * b.m[k][c]).sum::<f32>() + if c == 3 { a.m[r][3] } else { 0.0 })) }
}

/// `a` turned by `b` first.
fn turned(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let ([ax, ay, az, aw], [bx, by, bz, bw]) = (a, b);
    [aw * bx + ax * bw + ay * bz - az * by, aw * by - ax * bz + ay * bw + az * bx, aw * bz + ax * by - ay * bx + az * bw, aw * bw - ax * bx - ay * by - az * bz]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// How something moves, in metres and radians a second.
type Speeds = ([f32; 3], [f32; 3]);

/// The speeds between two places `s` seconds apart.
fn speeds(from: &Place, to: &Place, s: f32) -> Speeds {
    let [x, y, z, w] = turned(to.q, [-from.q[0], -from.q[1], -from.q[2], from.q[3]]);
    // (The shorter way round.)
    let side = if w < 0.0 { -1.0 } else { 1.0 };
    let long = (x * x + y * y + z * z).sqrt();
    let by = if long > 1e-6 { 2.0 * long.atan2(w.abs()) / long * side / s } else { 0.0 };
    (std::array::from_fn(|i| (to.p[i] - from.p[i]) / s), [x * by, y * by, z * by])
}

/// `at`, carried on for `s` seconds.
fn carried(at: &Place, (linear, angular): Speeds, s: f32) -> Place {
    let rate = angular.iter().map(|x| x * x).sum::<f32>().sqrt();
    let q = if rate * s > 1e-6 {
        let (sin, cos) = (rate * s / 2.0).sin_cos();
        turned([angular[0] / rate * sin, angular[1] / rate * sin, angular[2] / rate * sin, cos], at.q)
    } else {
        at.q
    };
    Place { q, p: std::array::from_fn(|i| at.p[i] + linear[i] * s), pad: 0.0 }
}

fn between(a: &Place, b: &Place, part: f32) -> Place {
    let side = if (0..4).map(|i| a.q[i] * b.q[i]).sum::<f32>() < 0.0 { -1.0 } else { 1.0 };
    let q: [f32; 4] = std::array::from_fn(|i| a.q[i] * (1.0 - part) + b.q[i] * side * part);
    let long = q.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
    Place { q: q.map(|x| x / long), p: std::array::from_fn(|i| a.p[i] * (1.0 - part) + b.p[i] * part), pad: 0.0 }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum What {
    Head,
    Raw(usize),
    Tip(usize),
}

impl What {
    fn device(device: usize) -> Option<Self> {
        [Self::Head, Self::Raw(0), Self::Raw(1)].get(device).copied()
    }

    /// Its place in a sample and which of the sample's three it is.
    fn of(self, sample: &file::Sample) -> Option<(Place, usize)> {
        let (place, n) = match self {
            Self::Head => (sample.head, 0),
            Self::Raw(hand) => (sample.grip[hand], hand + 1),
            Self::Tip(hand) => (sample.aim[hand], hand + 1),
        };
        (sample.valid & (1 << n) != 0).then_some((place, n))
    }
}

/// Where `what` is `seconds` from now, or was; and how it moves.
fn pose_at(drawer: &Drawer, what: What, seconds: f32) -> Option<(Matrix34, Speeds)> {
    let now = file::now_ns() as i64;
    let wanted = now + (f64::from(seconds) * 1e9) as i64;
    let (sample, after) = drawer.sample_before(wanted, file::SAMPLES)?;
    if wanted.min(now) - sample.at_ns > STALE_NS {
        return None;
    }
    let (place, n) = what.of(&sample)?;
    // The grip's and the aim's speeds differ by less than anybody sees over a few milliseconds.
    let told = (sample.valid & (16 << n) != 0).then_some((sample.linear[n], sample.angular[n]));
    let moves = told
        .or_else(|| {
            let (before, _) = drawer.sample_before(sample.at_ns - 20_000_000, file::SAMPLES)?;
            let past = sample.at_ns - before.at_ns;
            (5_000_000..=60_000_000).contains(&past).then_some(())?;
            Some(speeds(&what.of(&before)?.0, &place, past as f32 / 1e9))
        })
        .unwrap_or_default();
    let place = match after.and_then(|after| Some((what.of(&after)?.0, after.at_ns - sample.at_ns))) {
        Some((next, gap)) if gap > 0 => between(&place, &next, ((wanted - sample.at_ns) as f32 / gap as f32).clamp(0.0, 1.0)),
        _ => carried(&place, moves, (wanted - sample.at_ns).clamp(0, AHEAD_NS) as f32 / 1e9),
    };
    let own = place.matrix();
    let What::Raw(hand) = what else { return Some((own, moves)) };
    let raw = times(&own, &raw_in_grip(hand));
    let arm: [f32; 3] = std::array::from_fn(|r| raw.m[r][3] - own.m[r][3]);
    let round = cross(moves.1, arm);
    Some((raw, (std::array::from_fn(|i| moves.0[i] + round[i]), moves.1)))
}

/// A picture that found no place yet.
struct Waits {
    rgba: Vec<u8>,
    px: [u32; 2],
}

/// One overlay, as OpenVR's calls made it; `slot` is its quad.
struct Shown {
    key: String,
    slot: usize,
    home: bool,
    visible: bool,
    anchor: u32,
    at: Matrix34,
    width_m: f32,
    texel_aspect: f32,
    side_by_side: bool,
    premultiplied: bool,
    px: [u32; 2],
    waits: Option<Waits>,
    mouse: [f32; 2],
    events: VecDeque<Event>,
}

struct Runtime {
    drawer: Drawer,
    overlays: BTreeMap<u64, Shown>,
    next: u64,
    actions: Actions,
    sets: Vec<Active>,
    home: home::Home,
    looked_ns: u64,
    /// `vrhost` was there at least once; the application was told to quit.
    host_seen: bool,
    quit: bool,
}

static RUNTIME: Mutex<Option<Runtime>> = Mutex::new(None);

fn runtime() -> MutexGuard<'static, Option<Runtime>> {
    RUNTIME.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether a game is on its way to the headset: Home gives way to the engine's own words there until the game's pictures come.
pub fn game_comes(on: bool) {
    if let Some(r) = runtime().as_mut() {
        if std::mem::replace(&mut r.home.away, on) != on {
            r.show_home();
        }
    }
}

/// Whether `vrhost` says a game's pictures come; none: no word from it.
pub fn game() -> Option<bool> {
    runtime().as_ref().and_then(|r| r.drawer.host_lives(1_000_000_000).then(|| r.drawer.headset() & file::GAME != 0))
}

/// A shown overlay `vrhost` leaves out, and why (its number for it): for the log.
pub fn refused() -> Option<(String, u32)> {
    let r = runtime();
    let r = r.as_ref()?;
    let (slot, why) = r.drawer.refused()?;
    Some((r.overlays.values().find(|o| o.slot == slot)?.key.clone(), why))
}

impl Runtime {
    fn open(name: &str) -> std::io::Result<Self> {
        Ok(Self {
            drawer: Drawer::open(name)?, overlays: BTreeMap::new(), next: 1, actions: Actions::default(), sets: Vec::new(), home: home::Home::default(), looked_ns: file::now_ns(),
            host_seen: false, quit: false,
        })
    }

    fn create(&mut self, key: String, home: bool) -> Result<u64, i32> {
        if self.overlays.values().any(|o| o.key == key) {
            return Err(KEY_IN_USE);
        }
        let slot = self.drawer.claim().ok_or(LIMIT)?;
        let handle = self.handle();
        self.overlays.insert(
            handle,
            Shown {
                key, slot, home, visible: false, anchor: if home { file::FRONT } else { file::ROOM }, at: Matrix34::IDENTITY, width_m: 1.0, texel_aspect: 1.0, side_by_side: false,
                premultiplied: false, px: [1; 2], waits: None, mouse: [1.0; 2], events: VecDeque::new(),
            },
        );
        self.lay(handle);
        Ok(handle)
    }

    fn handle(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    /// Changes an overlay and tells its quad.
    fn with(&mut self, handle: u64, change: impl FnOnce(&mut Shown)) -> i32 {
        let Some(o) = self.overlays.get_mut(&handle) else { return INVALID_HANDLE };
        change(o);
        self.lay(handle);
        0
    }

    /// The quad's own values, which OpenVR keeps as they are given.
    fn quad(&mut self, handle: u64, change: impl FnOnce(&mut file::Quad)) -> i32 {
        let Some(o) = self.overlays.get(&handle) else { return INVALID_HANDLE };
        self.drawer.set(o.slot, change);
        self.lay(handle);
        0
    }

    /// Where the quad is and how large: OpenVR gives a width, the picture's shape gives the height.
    fn lay(&mut self, handle: u64) {
        let Some(o) = self.overlays.get(&handle) else { return };
        let shows = if o.home { self.home.shows() } else { o.visible };
        self.drawer.set(o.slot, |quad| {
            let at = match o.anchor {
                file::LEFT => times(&raw_in_grip(0), &o.at),
                file::RIGHT => times(&raw_in_grip(1), &o.at),
                _ => o.at,
            };
            let (pose, stretch) = Place::of(&at);
            let [left, top, right, bottom] = quad.uv;
            let wide = o.px[0] as f32 * (right - left).abs() * if o.side_by_side { 0.5 } else { 1.0 };
            let high = o.px[1] as f32 * (bottom - top).abs();
            let width = if o.home { home::WIDTH_M } else { o.width_m };
            quad.anchor = o.anchor;
            quad.pose = if o.home { Place { p: [0.0, 0.0, -home::AWAY_M], ..Place::default() } } else { pose };
            quad.width_m = width * stretch[0];
            quad.height_m = if wide > 0.0 && o.texel_aspect > 0.0 { width * high / wide / o.texel_aspect * stretch[1] } else { 0.0 };
            quad.flags = [(shows, file::SHOWN), (o.side_by_side, file::SIDE_BY_SIDE), (o.home, file::POINTER)].into_iter().filter(|f| f.0).fold(0, |all, f| all | f.1);
        });
    }

    fn show_home(&mut self) {
        let homes: Vec<u64> = self.overlays.iter().filter(|(_, o)| o.home).map(|(h, _)| *h).collect();
        for handle in homes {
            self.lay(handle);
        }
        self.tell_taken();
    }

    fn tell_taken(&self) {
        let (sets, home) = (self.actions.taken(), if self.overlays.values().any(|o| o.home) { self.home.takes() } else { [0; 2] });
        self.drawer.take([sets[0] | home[0], sets[1] | home[1]]);
    }

    fn picture(&mut self, handle: u64, rgba: &[u8], px: [u32; 2]) -> i32 {
        let Some(o) = self.overlays.get_mut(&handle) else { return INVALID_HANDLE };
        // (The newest counts, whether an older one still waits or not.)
        o.waits = (!self.drawer.put(o.slot, rgba, px, o.premultiplied)).then(|| Waits { rgba: rgba.to_vec(), px });
        if o.waits.is_none() {
            o.px = px;
            self.lay(handle);
        }
        0
    }

    /// Hands over the pictures that waited, and says that the overlay lives.
    fn pump(&mut self) {
        self.drawer.beat();
        self.host_seen |= self.drawer.host_lives(GONE_NS);
        let waiting: Vec<u64> = self.overlays.iter().filter(|(_, o)| o.waits.is_some()).map(|(h, _)| *h).collect();
        for handle in waiting {
            if let Some(waits) = self.overlays.get_mut(&handle).and_then(|o| o.waits.take()) {
                let o = &self.overlays[&handle];
                if self.drawer.put(o.slot, &waits.rgba, waits.px, o.premultiplied) {
                    self.with(handle, |o| o.px = waits.px);
                } else if let Some(o) = self.overlays.get_mut(&handle) {
                    o.waits = Some(waits);
                }
            }
        }
    }

    /// A look at the hands: what they did since the last one goes to the actions and to Home.
    fn look(&mut self) {
        let now = file::now_ns();
        let past_s = now.saturating_sub(std::mem::replace(&mut self.looked_ns, now)) as f32 / 1e9;
        let (events, hands) = (self.drawer.events(), self.drawer.hands());
        self.actions.update(&self.sets, events.as_deref(), hands, now as i64);
        let shown = self.home.shows();
        if self.home.turn(self.drawer.headset() & file::GAME != 0, self.actions.menu_pressed()) {
            self.drawer.recenter();
        }
        if let Some(o) = self.overlays.values_mut().find(|o| o.home) {
            self.home.point(o.slot as u32, events.as_deref(), hands, o.mouse, past_s, &mut o.events);
        }
        if self.home.shows() != shown {
            self.show_home();
        }
        self.tell_taken();
        self.pump();
    }
}

/// Connects this process to the memory called `name`: every call of SteamVR's client is answered from it until [`crate::Client`] is dropped.
pub(crate) fn begin(name: &str) -> Result<*mut c_void, crate::Error> {
    let mut runtime = runtime();
    if runtime.is_some() {
        return Err(crate::Error::Load("the headset has an overlay of this process already".into())); // i18n: not shown (a program's error, for the log)
    }
    *runtime = Some(Runtime::open(name).map_err(|e| crate::Error::Load(e.to_string()))?);
    Ok(core())
}

#[repr(C)]
struct Core {
    vtbl: *const ClientCoreVtbl,
}

static VTBL: ClientCoreVtbl = ClientCoreVtbl { init, cleanup, is_interface_version_valid: valid, get_generic_interface: interface };

fn core() -> *mut c_void {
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
unsafe extern "system" fn cleanup(_: *mut c_void) {
    // (The list goes, and the game has its controls back: `Drawer`'s end.)
    *runtime() = None;
}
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
        let table = |entries: &[(usize, *const ())]| {
            let mut table = Box::new([zero as *const () as usize; ENTRIES]);
            for (n, f) in entries {
                table[*n] = *f as usize;
            }
            table
        };
        vec![
            (
                crate::SYSTEM_VERSION,
                table(&[
                    (0, eye_size as *const ()), (2, eye_sides as *const ()), (5, eye_to_head as *const ()), (6, since_vsync as *const ()), (12, poses as *const ()),
                    (16, activity as *const ()), (18, index_for_role as *const ()), (19, role_of as *const ()), (20, class_of as *const ()), (21, connected as *const ()),
                    (23, float_property as *const ()), (24, int_property as *const ()), (28, string_property as *const ()), (30, next_event as *const ()),
                ]),
            ),
            (
                crate::OVERLAY_VERSION,
                table(&[
                    (0, find_overlay as *const ()), (1, create_overlay as *const ()), (3, destroy_overlay as *const ()), (11, set_flag as *const ()), (14, set_color as *const ()),
                    (16, set_alpha as *const ()), (18, set_texel_aspect as *const ()), (20, set_order as *const ()), (21, order as *const ()), (22, set_width as *const ()),
                    (24, set_curvature as *const ()), (30, set_bounds as *const ()), (33, place_in_room as *const ()), (35, place_on as *const ()), (41, refuse as *const ()),
                    (43, show as *const ()), (44, hide as *const ()), (45, is_visible as *const ()), (47, wait_frame_sync as *const ()), (48, next_overlay_event as *const ()),
                    (52, set_mouse_scale as *const ()), (60, refuse as *const ()), (62, set_raw as *const ()), (67, create_dashboard as *const ()), (68, home_shows as *const ()),
                    (69, is_home as *const ()), (75, refuse as *const ()),
                ]),
            ),
            (
                crate::input::INPUT_VERSION,
                table(&[
                    (0, load_manifest as *const ()), (1, handle_of as *const ()), (2, handle_of as *const ()), (3, handle_of as *const ()), (4, update as *const ()),
                    (5, digital as *const ()), (6, analog as *const ()), (7, pose_action as *const ()),
                ]),
            ),
            (
                crate::compositor::COMPOSITOR_VERSION,
                table(&[(10, frame_timing as *const ()), (11, frame_timings as *const ()), (24, scene_focus as *const ()), (35, no_mirror as *const ())]),
            ),
            ("IVRSettings_003", table(&[(5, get_bool as *const ()), (6, unset_int as *const ()), (7, unset_float as *const ()), (8, unset_text as *const ())])),
            (crate::applications::APPLICATIONS_VERSION, table(&[])),
            (crate::chaperone::CHAPERONE_SETUP_VERSION, table(&[])),
            ("IVRDriverManager_001", table(&[])),
        ]
    })
}

// Every entry with no answer of its own: zero (no error, false, none), whatever its arguments, which the caller cleans up on every Mac.
unsafe extern "system" fn zero() -> usize {
    0
}

unsafe extern "system" fn refuse() -> i32 {
    REFUSED
}

/// `f` with the runtime, `none` without one.
fn ask<R>(none: R, f: impl FnOnce(&mut Runtime) -> R) -> R {
    match runtime().as_mut() {
        Some(r) => f(r),
        None => none,
    }
}

/// `f` with the overlays; "request failed" without a runtime.
fn on(f: impl FnOnce(&mut Runtime) -> i32) -> i32 {
    ask(REFUSED, f)
}

// ---------------------------------------------------------------------------------------------------------------- IVRSystem

unsafe extern "system" fn eye_size(w: *mut u32, h: *mut u32) {
    let [x, y] = ask([0; 2], |r| r.drawer.eyes().0);
    // SAFETY: valid out-parameters, from `Client::eye_size`.
    unsafe { (*w, *h) = (x, y) };
}

unsafe extern "system" fn eye_sides(eye: i32, l: *mut f32, r: *mut f32, a: *mut f32, b: *mut f32) {
    let [left, right, up, down] = ask([0.0; 4], |r| r.drawer.eyes().2[(eye & 1) as usize]).map(f32::tan);
    // SAFETY: valid out-parameters, from `Client::projection_raw`; what OpenVR calls the top is the side down.
    unsafe { (*l, *r, *a, *b) = (left, right, down, up) };
}

unsafe extern "system" fn eye_to_head(eye: i32) -> Matrix34 {
    ask(Matrix34::IDENTITY, |r| r.drawer.eyes().1[(eye & 1) as usize].matrix())
}

unsafe extern "system" fn since_vsync(seconds: *mut f32, frame: *mut u64) -> bool {
    let (step, grid, _) = ask((1, 0, 0), |r| r.drawer.grid());
    let past = file::now_ns() as i64 - grid;
    // SAFETY: valid out-parameters, from `Client::time_since_vsync`.
    unsafe { (*seconds, *frame) = (past.rem_euclid(step) as f32 / 1e9, past.div_euclid(step).max(0) as u64) };
    true
}

fn pose_of(r: &Runtime, what: What, seconds: f32) -> Pose {
    let connected = r.drawer.headset() & file::CONNECTED != 0;
    match pose_at(&r.drawer, what, seconds).filter(|_| connected) {
        Some((device_to_absolute, (velocity, angular_velocity))) => {
            Pose { device_to_absolute, velocity, angular_velocity, tracking_result: 200, pose_is_valid: true, device_is_connected: true }
        }
        None => Pose { device_is_connected: connected, tracking_result: 201, ..Default::default() },
    }
}

unsafe extern "system" fn poses(_: i32, seconds: f32, out: *mut Pose, count: u32) {
    // SAFETY: `count` poses, from `Client::poses` and its kin.
    let out = unsafe { std::slice::from_raw_parts_mut(out, (count as usize).min(MAX_DEVICES)) };
    out.fill(Pose::default());
    ask((), |r| {
        for (i, pose) in out.iter_mut().enumerate() {
            let Some(what) = What::device(i) else { break };
            *pose = pose_of(r, what, seconds);
        }
    });
}

unsafe extern "system" fn activity(device: u32) -> i32 {
    ask(0, |r| i32::from(device > 0 || r.drawer.headset() & file::WORN != 0))
}

unsafe extern "system" fn index_for_role(role: i32) -> u32 {
    if role == 1 || role == 2 { role as u32 } else { u32::MAX }
}

unsafe extern "system" fn role_of(device: u32) -> i32 {
    if device == 1 || device == 2 { device as i32 } else { 0 }
}

unsafe extern "system" fn class_of(device: u32) -> i32 {
    match device {
        0 => 1,
        1 | 2 => 2,
        _ => 0,
    }
}

unsafe extern "system" fn connected(device: u32) -> bool {
    ask(false, |r| {
        r.drawer.headset() & file::CONNECTED != 0 && (device == 0 || (device as usize <= HANDS && r.drawer.hands().is_none_or(|hands| hands[device as usize - 1].active != 0)))
    })
}

unsafe extern "system" fn float_property(device: u32, property: i32, error: *mut i32) -> f32 {
    let (step, _, photon) = ask((0, 0, 0), |r| r.drawer.grid());
    let value = match property {
        crate::prop::DISPLAY_FREQUENCY if device == 0 && step > 0 => Some(1e9 / step as f32),
        crate::prop::SECONDS_FROM_VSYNC_TO_PHOTONS if device == 0 && step > 0 => Some(photon as f32 / 1e9),
        _ => None,
    };
    // SAFETY: a valid out-parameter, from `Client::float_property`.
    unsafe { *error = i32::from(value.is_none()) };
    value.unwrap_or(0.0)
}

unsafe extern "system" fn int_property(_: u32, _: i32, error: *mut i32) -> i32 {
    // SAFETY: a valid out-parameter.
    unsafe { *error = 1 };
    0
}

unsafe extern "system" fn string_property(device: u32, property: i32, out: *mut c_char, len: u32, error: *mut i32) -> u32 {
    let value: &[u8] = if property == crate::prop::CONTROLLER_TYPE && (1..=2).contains(&device) { b"oculus_touch\0" } else { b"" };
    let fits = value.len() <= len as usize;
    // SAFETY: `len` bytes and a valid out-parameter, from `Client::string_property`.
    unsafe {
        if fits {
            std::ptr::copy_nonoverlapping(value.as_ptr(), out.cast(), value.len());
        }
        *error = if value.is_empty() { 1 } else if fits { 0 } else { 3 };
    }
    value.len() as u32
}

unsafe extern "system" fn next_event(out: *mut Event, _: u32) -> bool {
    let quit = ask(false, |r| {
        r.pump();
        r.host_seen && !r.drawer.host_lives(GONE_NS) && !std::mem::replace(&mut r.quit, true)
    });
    if quit {
        // SAFETY: a valid out-parameter, from `Client::poll_event`.
        unsafe { *out = Event { event_type: crate::event::QUIT, ..Default::default() } };
    }
    quit
}

// ---------------------------------------------------------------------------------------------------------------- IVROverlay

fn text(of: *const c_char) -> String {
    // SAFETY: every caller passes the NUL-terminated string `Overlay` or `Input` gave it.
    unsafe { CStr::from_ptr(of) }.to_string_lossy().into_owned()
}

unsafe extern "system" fn find_overlay(key: *const c_char, out: *mut u64) -> i32 {
    let key = text(key);
    let found = ask(None, |r| r.overlays.iter().find(|(_, o)| o.key == key).map(|(h, _)| *h));
    if let Some(handle) = found {
        // SAFETY: a valid out-parameter, from `Overlay::find`.
        unsafe { *out = handle };
    }
    if found.is_some() { 0 } else { UNKNOWN }
}

fn made(key: *const c_char, home: bool, out: *mut u64) -> i32 {
    match ask(Err(REFUSED), |r| r.create(text(key), home)) {
        Ok(handle) => {
            // SAFETY: a valid out-parameter, from `Overlay::create` and `Overlay::create_dashboard`.
            unsafe { *out = handle };
            0
        }
        Err(code) => code,
    }
}

unsafe extern "system" fn create_overlay(key: *const c_char, _: *const c_char, out: *mut u64) -> i32 {
    made(key, false, out)
}

unsafe extern "system" fn create_dashboard(key: *const c_char, _: *const c_char, main: *mut u64, thumb: *mut u64) -> i32 {
    // (There is no bar for its small picture: a handle nobody knows.)
    // SAFETY: a valid out-parameter, from `Overlay::create_dashboard`.
    unsafe { *thumb = ask(0, |r| r.handle()) };
    made(key, true, main)
}

unsafe extern "system" fn destroy_overlay(handle: u64) -> i32 {
    on(|r| match r.overlays.remove(&handle) {
        Some(o) => {
            r.drawer.release(o.slot);
            0
        }
        None => INVALID_HANDLE,
    })
}

unsafe extern "system" fn set_flag(handle: u64, flag: i32, is: bool) -> i32 {
    on(|r| {
        r.with(handle, |o| match flag {
            overlay_flag::SIDE_BY_SIDE_PARALLEL => o.side_by_side = is,
            overlay_flag::IS_PREMULTIPLIED => o.premultiplied = is,
            _ => {}
        })
    })
}

unsafe extern "system" fn set_color(handle: u64, r: f32, g: f32, b: f32) -> i32 {
    on(|runtime| runtime.quad(handle, |quad| quad.tint = [r, g, b]))
}

unsafe extern "system" fn set_alpha(handle: u64, alpha: f32) -> i32 {
    on(|r| r.quad(handle, |quad| quad.alpha = alpha.clamp(0.0, 1.0)))
}

unsafe extern "system" fn set_texel_aspect(handle: u64, aspect: f32) -> i32 {
    on(|r| r.with(handle, |o| o.texel_aspect = aspect))
}

unsafe extern "system" fn set_order(handle: u64, order: u32) -> i32 {
    on(|r| r.quad(handle, |quad| quad.order = order))
}

unsafe extern "system" fn order(handle: u64, out: *mut u32) -> i32 {
    on(|r| {
        let Some(o) = r.overlays.get(&handle) else { return INVALID_HANDLE };
        // SAFETY: a valid out-parameter, from `Overlay::sort_order`.
        unsafe { *out = r.drawer.quad(o.slot).order };
        0
    })
}

unsafe extern "system" fn set_width(handle: u64, width: f32) -> i32 {
    on(|r| r.with(handle, |o| o.width_m = width))
}

unsafe extern "system" fn set_curvature(handle: u64, curvature: f32) -> i32 {
    on(|r| r.quad(handle, |quad| quad.curvature = curvature.clamp(0.0, 1.0)))
}

unsafe extern "system" fn set_bounds(handle: u64, uv: *const [f32; 4]) -> i32 {
    // SAFETY: valid bounds, from `Overlay::set_texture_bounds`.
    let uv = unsafe { *uv };
    on(|r| r.quad(handle, |quad| quad.uv = uv))
}

unsafe extern "system" fn place_in_room(handle: u64, _: i32, at: *const Matrix34) -> i32 {
    // SAFETY: a valid matrix, from `Overlay::set_transform_absolute`.
    let at = unsafe { *at };
    on(|r| r.with(handle, |o| (o.anchor, o.at) = (file::ROOM, at)))
}

unsafe extern "system" fn place_on(handle: u64, device: u32, at: *const Matrix34) -> i32 {
    let Some(anchor) = [file::HEAD, file::LEFT, file::RIGHT].get(device as usize).copied() else { return INVALID_DEVICE };
    // SAFETY: a valid matrix, from `Overlay::set_transform_device_relative`.
    let at = unsafe { *at };
    on(|r| r.with(handle, |o| (o.anchor, o.at) = (anchor, at)))
}

unsafe extern "system" fn show(handle: u64) -> i32 {
    on(|r| r.with(handle, |o| o.visible = true))
}

unsafe extern "system" fn hide(handle: u64) -> i32 {
    on(|r| r.with(handle, |o| o.visible = false))
}

unsafe extern "system" fn is_visible(handle: u64) -> bool {
    ask(false, |r| r.overlays.get(&handle).is_some_and(|o| if o.home { r.home.shows() } else { o.visible }))
}

unsafe extern "system" fn wait_frame_sync(timeout_ms: u32) -> i32 {
    let grid = ask(None, |r| {
        r.pump();
        Some(r.drawer.grid())
    });
    // (Slept without the lock: the thread that reads the hands goes on.)
    let Some((step, grid, _)) = grid else { return REFUSED };
    let left = step - (file::now_ns() as i64 - grid).rem_euclid(step);
    std::thread::sleep(Duration::from_nanos(left as u64).min(Duration::from_millis(u64::from(timeout_ms))));
    0
}

unsafe extern "system" fn next_overlay_event(handle: u64, out: *mut Event, _: u32) -> bool {
    let Some(event) = ask(None, |r| r.overlays.get_mut(&handle)?.events.pop_front()) else { return false };
    // SAFETY: a valid out-parameter, from `Overlay::poll_event`.
    unsafe { *out = event };
    true
}

unsafe extern "system" fn set_mouse_scale(handle: u64, scale: *const [f32; 2]) -> i32 {
    // SAFETY: a valid size, from `Overlay::set_mouse_scale`.
    let scale = unsafe { *scale };
    on(|r| r.with(handle, |o| o.mouse = scale))
}

unsafe extern "system" fn set_raw(handle: u64, rgba: *mut c_void, width: u32, height: u32, _: u32) -> i32 {
    // SAFETY: `width` by `height` pixels of four bytes, which `Overlay::set_raw` has counted.
    let rgba = unsafe { std::slice::from_raw_parts(rgba.cast::<u8>().cast_const(), width as usize * height as usize * 4) };
    on(|r| r.picture(handle, rgba, [width, height]))
}

unsafe extern "system" fn home_shows() -> bool {
    ask(false, |r| r.home.shows())
}

unsafe extern "system" fn is_home(handle: u64) -> bool {
    ask(false, |r| r.home.shows() && r.overlays.get(&handle).is_some_and(|o| o.home))
}

// ------------------------------------------------------------------------------------------------------------------ IVRInput

unsafe extern "system" fn load_manifest(path: *const c_char) -> i32 {
    // EVRInputError_InvalidParam: a manifest that cannot be read, or one with nothing for these controllers.
    ask(4, |r| if r.actions.load(text(path).as_ref()) { 0 } else { 4 })
}

unsafe extern "system" fn handle_of(name: *const c_char, out: *mut u64) -> i32 {
    // SAFETY: a valid out-parameter, from `Input::action` and its kin.
    unsafe { *out = ask(0, |r| r.actions.handle(&text(name))) };
    0
}

/// `VRActiveActionSet_t`.
#[repr(C)]
struct AskedSet {
    set: u64,
    device: u64,
    secondary: u64,
    padding: u32,
    priority: i32,
}

unsafe extern "system" fn update(sets: *const AskedSet, _: u32, count: u32) -> i32 {
    // SAFETY: `count` sets of this layout, from `Input::update_active`.
    let sets = unsafe { std::slice::from_raw_parts(sets, count as usize) };
    ask((), |r| {
        r.sets.clear();
        r.sets.extend(sets.iter().map(|s| Active { set: s.set, device: s.device, priority: s.priority }));
        r.look();
    });
    0
}

unsafe extern "system" fn digital(action: u64, out: *mut DigitalData, _: u32, device: u64) -> i32 {
    let read = ask(None, |r| r.actions.digital(action, device));
    let data = read.map_or_else(DigitalData::default, |(state, changed, since)| DigitalData {
        active: true,
        active_origin: 1,
        state,
        changed,
        update_time: (since - file::now_ns() as i64).min(0) as f32 / 1e9,
    });
    // SAFETY: a valid out-parameter, from `Input::digital_for`.
    unsafe { *out = data };
    0
}

unsafe extern "system" fn analog(action: u64, out: *mut AnalogData, _: u32, device: u64) -> i32 {
    let read = ask(None, |r| r.actions.analog(action, device));
    // SAFETY: a valid out-parameter, from `Input::analog`.
    unsafe { *out = read.map_or_else(AnalogData::default, |[x, y]| AnalogData { active: true, active_origin: 1, x, y, ..Default::default() }) };
    0
}

unsafe extern "system" fn pose_action(action: u64, _: i32, seconds: f32, out: *mut PoseData, _: u32, device: u64) -> i32 {
    let data = ask(None, |r| {
        let (hand, input) = r.actions.pose(action, device)?;
        Some(PoseData { active: true, active_origin: 1, pose: pose_of(r, if input == Input::Raw { What::Raw(hand) } else { What::Tip(hand) }, seconds) })
    });
    // SAFETY: a valid out-parameter, from `Input::pose`.
    unsafe { *out = data.unwrap_or_default() };
    0
}

// ------------------------------------------------------------------------------------------------------------- IVRCompositor

unsafe extern "system" fn frame_timing(out: *mut crate::compositor::FrameTiming, _: u32) -> bool {
    // SAFETY: one entry, from `MirrorSource::frame_timing`.
    unsafe { frame_timings(out, 1) == 1 }
}

unsafe extern "system" fn frame_timings(out: *mut crate::compositor::FrameTiming, count: u32) -> u32 {
    // One more than asked for: the time between two pictures is of both.
    let (frames, heads) = ask(Default::default(), |r| {
        let frames = r.drawer.frames(u64::from(count) + 1);
        let now = file::now_ns() as i64;
        let heads: Vec<Pose> = frames.iter().map(|f| pose_of(r, What::Head, (f.sampled_ns - now).min(0) as f32 / 1e9)).collect();
        (frames, heads)
    });
    let n = frames.len().min(count as usize);
    let first = frames.len() - n;
    for i in 0..n {
        let frame = frames[first + i];
        // SAFETY: `count` entries, from `Compositor::frame_timings`.
        let timing = unsafe { &mut *out.add(i) };
        timing.frame_index = frame.number as u32;
        timing.num_frame_presents = 1;
        timing.system_time_s = frame.shown_ns as f64 / 1e9;
        timing.total_render_gpu_ms = frame.gpu_ms.max(0.0);
        timing.pre_submit_gpu_ms = frame.gpu_ms.max(0.0);
        timing.client_frame_interval_ms = (first + i).checked_sub(1).map_or(0.0, |before| (frame.shown_ns - frames[before].shown_ns) as f32 / 1e6);
        timing.hmd_pose = heads[first + i];
    }
    n as u32
}

/// A game has the headset, or none: which process it is stays the engine's.
unsafe extern "system" fn scene_focus() -> u32 {
    ask(0, |r| u32::from(r.drawer.headset() & file::GAME != 0))
}

unsafe extern "system" fn no_mirror(_: i32, _: *mut c_void, _: *mut *mut c_void) -> i32 {
    // EVRCompositorError_SharedTexturesNotSupported.
    106
}

// --------------------------------------------------------------------------------------------------------------- IVRSettings

unsafe extern "system" fn get_bool(section: *const c_char, key: *const c_char, error: *mut i32) -> bool {
    // What SteamVR asks a switch for is a matter of course here: a set at overlay priority keeps its controls from the game.
    let ours = (text(section), text(key)) == (crate::STEAMVR_SECTION.to_string_lossy().into_owned(), crate::GLOBAL_PRIORITY_KEY.to_string_lossy().into_owned());
    // SAFETY: a valid out-parameter.
    unsafe { *error = if ours { 0 } else { crate::settings_error::UNSET_HAS_NO_DEFAULT } };
    ours
}

unsafe extern "system" fn unset_int(_: *const c_char, _: *const c_char, error: *mut i32) -> i32 {
    // SAFETY: a valid out-parameter.
    unsafe { *error = crate::settings_error::UNSET_HAS_NO_DEFAULT };
    0
}

unsafe extern "system" fn unset_float(_: *const c_char, _: *const c_char, error: *mut i32) -> f32 {
    // SAFETY: a valid out-parameter.
    unsafe { *error = crate::settings_error::UNSET_HAS_NO_DEFAULT };
    0.0
}

unsafe extern "system" fn unset_text(_: *const c_char, _: *const c_char, _: *mut c_char, _: u32, error: *mut i32) {
    // SAFETY: a valid out-parameter.
    unsafe { *error = crate::settings_error::UNSET_HAS_NO_DEFAULT };
}
