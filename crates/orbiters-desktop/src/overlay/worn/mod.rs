//! The avatar worn in SteamVR before VRChat runs, as VRChat wears it: each eye sees its body from inside, without its head, and a mirror
//! has it whole. Off unless turned on in Settings.
//!
//! [`when`] decides when it is worn; [`seen`] is what SteamVR tracks, as the body takes it; [`drawn`] is the thread that has the avatar and
//! draws it; [`view`] where its pictures belong. While it is not worn there is none of it: no thread, no avatar, nothing on the graphics
//! card. The body itself is `orbiters_character::wear`'s.
#[cfg_attr(not(windows), allow(dead_code))]
pub mod face;
pub mod lining_up;
pub mod seen;
pub mod view;
pub mod when;

#[cfg(windows)]
pub(in crate::overlay) mod drawn;

use crate::backend::Ctl;
use crate::state::Snapshot;
use orbiters_character::wear::{Calibration, HandInput};
use orbiters_openvr as vr;
use std::time::{Duration, Instant};
use when::{Facts, Say, When};

/// The window lets go of its own first: the avatar is never held twice.
const LETS_GO_IN: Duration = Duration::from_millis(700);
/// The hands' buttons are read this often: fingers take longer than that to close.
#[cfg(windows)]
const HANDS_EVERY: Duration = Duration::from_millis(25);

/// What of the overlay's turn it reads.
pub struct Cx<'a> {
    pub steamvr: &'a vr::Client,
    pub snap: &'a Snapshot,
    pub backend: &'a Ctl,
    pub actions: &'a super::actions::Actions,
    /// Someone wears the headset.
    pub worn: Option<bool>,
    /// The headset's rate.
    pub hz: Option<f32>,
}

/// It, for the overlay's loop.
#[derive(Default)]
pub struct WornHost {
    when: When,
    /// Whether a program that is not VRChat has the headset's scene: which one was looked at, and when.
    scene: Option<(u32, bool)>,
    looked: Option<Instant>,
    /// The avatar it is made of, and since when it is wanted.
    avatar: Option<(String, Instant)>,
    /// The person's own face.
    face: face::Person,
    /// It was told that it is worn here, and who tells its face.
    told: (bool, face::FaceFrom),
    mirror: bool,
    #[cfg(windows)]
    drawn: Option<drawn::Drawn>,
    /// Those that are fading away.
    #[cfg(windows)]
    going: Vec<drawn::Drawn>,
    /// It could not be made: not again until something is another.
    failed: bool,
    devices_read: Option<Instant>,
    hands_read: Option<Instant>,
}

/// What the wheel menu and the hand's menu ask of it: its mirror, and the trackers' line-up while the game loads (batch 1264, part C).
#[allow(dead_code)]
impl WornHost {
    /// It is worn, seen or about to be: the hands' buttons are read for its fingers.
    pub fn active(&self) -> bool {
        self.avatar.is_some() && !self.failed
    }

    /// It stands on the person now.
    pub fn stands(&self) -> bool {
        #[cfg(windows)]
        return self.drawn.as_ref().is_some_and(|d| d.told().stands);
        #[cfg(not(windows))]
        false
    }

    /// A mirror before the person, where they look as it opens; it closes with the avatar.
    pub fn mirror(&mut self, open: bool) {
        self.mirror = open;
    }

    pub fn mirror_open(&self) -> bool {
        self.mirror
    }

    /// The person begins to line their trackers up: the avatar stands straight under their head until [`Self::finish_calibrating`] takes
    /// the trackers as they are then, or [`Self::cancel_calibrating`] leaves them as they were.
    pub fn start_calibrating(&self) {
        #[cfg(windows)]
        self.calibrate(drawn::Calibrate::Start);
    }

    pub fn finish_calibrating(&self) {
        #[cfg(windows)]
        self.calibrate(drawn::Calibrate::Finish);
    }

    pub fn cancel_calibrating(&self) {
        #[cfg(windows)]
        self.calibrate(drawn::Calibrate::Cancel);
    }

    /// Which trackers are known, and where they are on the body.
    pub fn calibration(&self) -> Calibration {
        #[cfg(windows)]
        return self.drawn.as_ref().map(|d| d.told().calibration).unwrap_or_default();
        #[cfg(not(windows))]
        Calibration::default()
    }

    #[cfg(windows)]
    fn calibrate(&self, what: drawn::Calibrate) {
        if let Some(d) = &self.drawn {
            d.ask(|a| a.calibrate = Some(what));
        }
    }
}

impl WornHost {
    /// Once a turn of the overlay's loop.
    pub fn update(&mut self, cx: &Cx, now: Instant) {
        #[cfg(windows)]
        self.going.retain(|d| !d.ended());
        let on = cx.snap.settings.avatar_in_vr && cfg!(windows);
        if !on && self.avatar.is_none() && !self.told.0 {
            return;
        }
        let due = self.looked.is_none_or(|l| now.saturating_duration_since(l) >= Duration::from_secs(1));
        if on && due {
            self.looked = Some(now);
            self.scene = scene(cx, self.scene);
        }
        self.face.follow(cx, due);
        let world = &cx.snap.vrchat.world;
        let facts = Facts {
            on,
            worn: cx.worn == Some(true),
            avatar: wanted(cx.snap),
            vrchat: cx.snap.vrchat.running,
            arriving: world.in_world && (world.spawn_started || world.arrived),
            log: world.log_file.as_deref(),
            other_scene: self.scene.is_some_and(|s| s.1),
        };
        let say = self.when.step(&facts, now);
        let avatar = facts.avatar.filter(|_| say != Say::Nothing);
        if self.avatar.as_ref().map(|a| a.0.as_str()) != avatar {
            self.let_go();
            self.failed = false;
            self.avatar = avatar.map(|a| (a.to_string(), now));
        }
        #[cfg(windows)]
        self.draw(cx, say, now);
        // (Said while the last of it fades still: the window's own comes once this one's memory is free.)
        let here = (self.active() || self.fades(), self.face.from());
        if std::mem::replace(&mut self.told, here) != here {
            cx.backend.avatar_in_vr(here.0, here.1);
        }
    }

    fn fades(&self) -> bool {
        #[cfg(windows)]
        return !self.going.is_empty();
        #[cfg(not(windows))]
        false
    }

    /// The one worn fades away, and all it holds goes.
    fn let_go(&mut self) {
        self.mirror = false;
        #[cfg(windows)]
        if let Some(d) = self.drawn.take() {
            d.ask(|a| a.end = true);
            self.going.push(d);
        }
    }

    #[cfg(windows)]
    fn draw(&mut self, cx: &Cx, say: Say, now: Instant) {
        let Some((avatar, since)) = &self.avatar else { return };
        if self.drawn.as_ref().is_some_and(|d| d.ended()) {
            // (Why is in the log.)
            self.drawn = None;
            self.failed = true;
        }
        if self.failed {
            return;
        }
        if self.drawn.is_none() {
            if now.saturating_duration_since(*since) < LETS_GO_IN || !self.going.is_empty() {
                return;
            }
            let Some(overlays) = cx.steamvr.overlay_source() else { return };
            self.drawn = Some(drawn::Drawn::start(drawn::Start {
                overlays,
                poses: cx.steamvr.head_pose_source(),
                luid: cx.steamvr.dxgi_adapter_index().and_then(super::worlds::interop::luid_of_index),
                load: Box::new(crate::home_character::for_vr(cx.snap, avatar)),
                how: how(),
                face: self.face.teller(),
                key: super::KEY.to_string(),
            }));
            self.devices_read = None;
            self.mirror |= std::env::var_os("ORBITERS_WORN_MIRROR").is_some();
        }
        let Some(d) = &self.drawn else { return };
        let read = self.devices_read.is_none_or(|r| now.saturating_duration_since(r) >= Duration::from_secs(1)).then(|| {
            self.devices_read = Some(now);
            (seen::devices(cx.steamvr), headset(cx.steamvr, cx.hz))
        });
        let hands = self.hands_read.is_none_or(|r| now.saturating_duration_since(r) >= HANDS_EVERY).then(|| {
            self.hands_read = Some(now);
            hands(cx)
        });
        if hands.is_none() && read.is_none() {
            return;
        }
        d.ask(|a| {
            if let Some((devices, headset)) = read {
                (a.devices, a.headset) = (devices, Some(headset));
            }
            if let Some(hands) = hands {
                a.hands = hands;
            }
            (a.shows, a.mirror) = (say == Say::Shows, self.mirror);
        });
    }

    /// Now: the overlay ends.
    pub fn destroy(&mut self) {
        #[cfg(windows)]
        {
            self.drawn = None;
            self.going.clear();
        }
        self.avatar = None;
    }
}

/// The avatar selected, one that can be asked for (or a developer's file).
fn wanted(snap: &Snapshot) -> Option<&str> {
    static FILE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *FILE.get_or_init(|| std::env::var_os("ORBITERS_SHOW_CHARACTER").is_some()) {
        return Some("file");
    }
    crate::parts::public_avatars::worn_now(snap).filter(|id| orbiters_core::contracts::avatar_gun::is_avatar_id(id))
}

/// Which program has the scene, and whether that is a game of another's. `known`: the last answer.
fn scene(cx: &Cx, known: Option<(u32, bool)>) -> Option<(u32, bool)> {
    let pid = cx.steamvr.compositor().ok()?.scene_focus_process();
    if pid == 0 || Some(pid) == cx.snap.vrchat.pid {
        return None;
    }
    if let Some(k) = known.filter(|k| k.0 == pid) {
        return Some(k);
    }
    // (One whose name cannot be read is a game for all it is known.)
    Some((pid, !program(pid).is_some_and(|p| when::leaves_room(&p))))
}

#[cfg(windows)]
fn program(pid: u32) -> Option<String> {
    use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
    // SAFETY: a process opened to read its program's name only, closed at once.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buffer = [0u16; 512];
        let mut size = buffer.len() as u32;
        let read = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, windows::core::PWSTR(buffer.as_mut_ptr()), &mut size);
        let _ = windows::Win32::Foundation::CloseHandle(process);
        read.ok()?;
        Some(String::from_utf16_lossy(&buffer[..size as usize]))
    }
}

#[cfg(not(windows))]
fn program(_: u32) -> Option<String> {
    None
}

/// The person, as VRChat's own settings have them. Read only.
#[cfg(windows)]
fn how() -> orbiters_character::wear::How {
    use orbiters_character::wear::{How, Lock, Measure};
    let setting = super::orbit::vr::vrchat_setting;
    How {
        height: super::translate::vrchat_player_height().filter(|h| (0.5..2.8).contains(h)),
        measure: if setting("VRC_IK_AVATAR_MEASUREMENT_TYPE_h2850617027") == Some(1) { Measure::Arms } else { Measure::Height },
        lock: if setting("VRC_IK_FBT_SPINE_MODE_h4000002034") == Some(2) { Lock::Both } else { Lock::Head },
    }
}

/// How the headset sees, as its own settings have it now.
#[cfg(windows)]
pub(in crate::overlay) fn headset(steamvr: &vr::Client, hz: Option<f32>) -> drawn::Headset {
    use orbiters_openvr::compositor::Eye;
    let eyes = [Eye::Left, Eye::Right].map(|e| {
        let [l, r, a, b] = steamvr.projection_raw(e);
        view::Eye { at: seen::pose(&steamvr.eye_to_head(e)), sides: [l, r, a.min(b), a.max(b)] }
    });
    let [l, r, ..] = eyes[0].sides;
    let across = steamvr.eye_size()[0] as f32 / (r - l).max(0.5);
    drawn::Headset {
        eyes,
        hz: hz.unwrap_or(90.0),
        photons: steamvr.float_property(0, vr::prop::SECONDS_FROM_VSYNC_TO_PHOTONS).filter(|s| (0.0..0.1).contains(s)).unwrap_or(0.011),
        fine: if across > 1.0 { across.clamp(500.0, FINEST) } else { 900.0 },
    }
}

/// Finer than this a body of one's own gains nothing, whatever the headset is drawn at.
#[cfg(windows)]
const FINEST: f32 = 1100.0;

/// What each hand does on its controller: how far the grip and the trigger are pulled, and what the thumb rests on.
#[cfg(windows)]
fn hands(cx: &Cx) -> [HandInput; 2] {
    let (grips, pulls, held, pads) = (cx.actions.grip_pulls(cx.steamvr), cx.actions.shutter_pulls(cx.steamvr), cx.actions.triggers(), cx.actions.pads(cx.steamvr));
    let grabs = cx.actions.grabs(cx.steamvr);
    std::array::from_fn(|h| {
        let trigger = pulls[h].unwrap_or(if held[h] { 1.0 } else { 0.0 });
        HandInput {
            grip: grips[h].unwrap_or(if grabs[h] { 1.0 } else { 0.0 }).clamp(0.0, 1.0),
            trigger: trigger.clamp(0.0, 1.0),
            trigger_touched: trigger > 0.02,
            thumb_touched: pads.is_some_and(|p| p.sticks[h].touch || p.touchpads[h].touch),
            ..HandInput::default()
        }
    })
}
