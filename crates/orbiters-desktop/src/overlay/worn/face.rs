//! The person's own face on the avatar worn, for its mirror: who tells it, and how the drawing asks. The drawing's thread has it for as long as the
//! avatar is worn, and lets go of it with the avatar.
//!
//! What the headset sees of a face goes first: from where its program leaves it in memory ([`sight`]), else as it is sent to a port of this
//! computer ([`ports`]: Steam Link's and others, and VRCFaceTracking's for every headset it knows); [`read`] has their words. Where nobody sees a
//! mouth, it follows the microphone ([`ear`]), as VRChat's does.
//! Nobody sees the head without a mirror, so that the microphone is open and the face worked out only while there is one.
mod ear;
mod ports;
mod read;
mod sight;

use super::Cx;
use ear::Listener;
use orbiters_character::face::Faces;
use orbiters_character::format::Character;
use orbiters_character::glam::Vec2;
use orbiters_character::pose::Face;
use orbiters_character::speech::{Mouth, VISEMES};
use orbiters_character::tracked::{Key, Told, Tracked, KEYS};
use orbiters_character::wear::FaceTold;
use orbiters_core::locks::*;
use ports::Ports;
use read::Seen;
use serde::{Deserialize, Serialize};
use sight::Sight;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

/// Tells the face, on the drawing's thread: it never waits for anything there (a picture of the headset waits for it).
pub trait Teller: Send {
    /// The avatar it is for: once, as it was read and before the first picture. Which blend shapes there are is asked here; the character itself is let
    /// go of after.
    fn avatar(&mut self, character: &Character);
    /// Once a picture, `dt` seconds after the last: writes into `face` what the face is now, or none for the avatar's own. `seen`: a mirror shows it;
    /// without one nobody sees the head, and nothing has to be worked out.
    fn now(&mut self, dt: f32, seen: bool, face: &mut Option<FaceTold>);
}

/// Who tells what the person's face does, for the settings to say.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FaceFrom {
    /// And what would help, if anything is known to.
    Nobody(FaceHelp),
    VirtualDesktop,
    SteamLink,
    PicoConnect,
    Alvr,
    Beyond,
    Babble,
    VrcFaceTracking,
    /// A program that sends VRChat what VRChat takes from anybody.
    Another,
}
impl Default for FaceFrom {
    fn default() -> Self {
        Self::Nobody(FaceHelp::Nothing)
    }
}
impl FaceFrom {
    /// All that tell one.
    pub const ALL: [Self; 8] =
        [Self::VirtualDesktop, Self::SteamLink, Self::PicoConnect, Self::Alvr, Self::Beyond, Self::Babble, Self::VrcFaceTracking, Self::Another];
}

/// Where a face could come from with the headset that is connected, while it does not.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FaceHelp {
    #[default]
    Nothing,
    VirtualDesktop,
    SteamLink,
    PicoConnect,
    Alvr,
    /// Any other headset: VRCFaceTracking knows most.
    VrcFaceTracking,
    /// VRCFaceTracking runs and says nothing.
    Silent,
}

impl FaceHelp {
    /// `system`: what SteamVR calls the headset's driver.
    fn of(system: &str, vrchat: bool, vrcft: bool) -> Self {
        if vrchat {
            // It takes the face from here on, and has it again in its first instance.
            return Self::Nothing;
        }
        let help = match crate::calcheck::driver_code(system) {
            _ if vrcft => Self::Silent,
            3 => Self::VirtualDesktop,
            4 => Self::SteamLink,
            5 => Self::Alvr,
            7 => Self::PicoConnect,
            _ => Self::VrcFaceTracking,
        };
        // (The others' advice ends at VRChat's port: while that is left alone, it would help nobody.)
        if ports::VRCHATS_PORT || matches!(help, Self::VirtualDesktop | Self::Alvr) { help } else { Self::Nothing }
    }
}

/// What the person wants of it, and who tells it now: between the overlay's turn and the drawing.
#[derive(Default)]
struct Shared {
    speaks: AtomicBool,
    sees: AtomicBool,
    microphone: Mutex<Option<String>>,
    /// VRChat runs.
    vrchat: Arc<AtomicBool>,
    /// Who tells it: a place in [`FaceFrom::ALL`], counted from one.
    told: AtomicU8,
}
impl Shared {
    fn tells(&self, who: Option<FaceFrom>) {
        let place = who.and_then(|w| FaceFrom::ALL.iter().position(|a| *a == w)).map_or(0, |i| i as u8 + 1);
        self.told.store(place, Ordering::Relaxed);
    }
}

#[derive(Default)]
pub struct Person {
    shared: Arc<Shared>,
    help: FaceHelp,
}

impl Person {
    /// Once a turn of the overlay's loop: the switches hold at once, another microphone the next time it is `due`.
    pub fn follow(&mut self, cx: &Cx, due: bool) {
        let (s, vrchat) = (&cx.snap.settings, cx.snap.vrchat.running);
        self.shared.speaks.store(s.avatar_in_vr_speaks, Ordering::Relaxed);
        self.shared.sees.store(s.avatar_in_vr_face, Ordering::Relaxed);
        self.shared.vrchat.store(vrchat, Ordering::Relaxed);
        if !due {
            return;
        }
        let system = cx.steamvr.string_property(0, orbiters_openvr::prop::TRACKING_SYSTEM_NAME).unwrap_or_default();
        self.help = FaceHelp::of(&system, vrchat, ports::vrcft_runs());
        // (The one N4N0 opens too: the person's choice, else VRChat's, else the system's.)
        let vrchat = cx.snap.vrchat.world.microphone.as_deref();
        let microphone = crate::audio_devices::voice_microphone(&crate::audio_devices::inputs(), &s.n4n0.mic_device, vrchat);
        let mut now = self.shared.microphone.locked();
        if *now != microphone {
            *now = microphone;
        }
    }

    pub fn from(&self) -> FaceFrom {
        let place = usize::from(self.shared.told.load(Ordering::Relaxed));
        place.checked_sub(1).and_then(|i| FaceFrom::ALL.get(i)).copied().unwrap_or(FaceFrom::Nobody(self.help))
    }

    /// Who tells the face of the avatar that is about to be worn.
    pub fn teller(&self) -> Option<Box<dyn Teller>> {
        let sights = [(FaceFrom::VirtualDesktop, Sight::virtual_desktop()), (FaceFrom::Beyond, Sight::beyond())];
        Some(Box::new(Own::new(self.shared.clone(), sights.into())))
    }
}

/// How long a part of the face takes to be mostly where it is told to be, seconds: the headset's own trembling goes in it. My Avatar's, for
/// the avatars it sets up; those that tremble most are slower.
const QUICK: f32 = 0.016;
const SLOW: f32 = 0.031;

fn slow(k: Key) -> bool {
    use Key::*;
    matches!(
        k,
        MouthCornerPullLeft
            | MouthCornerPullRight
            | MouthCornerSlantLeft
            | MouthCornerSlantRight
            | MouthFrownLeft
            | MouthFrownRight
            | MouthLowerDownLeft
            | MouthLowerDownRight
            | JawLeft
            | JawRight
            | JawForward
            | TongueOut
            | TongueUp
            | TongueDown
            | TongueLeft
            | TongueRight
            | TongueCurlUp
    )
}

/// One more who tells it: all of it where nobody does yet, else what is missing.
fn add(out: &mut Option<(FaceFrom, Seen)>, from: FaceFrom, seen: &Seen) {
    match out {
        Some((_, face)) => face.fill(seen),
        None => *out = Some((from, *seen)),
    }
}

struct Own {
    shared: Arc<Shared>,
    /// Best first.
    sights: Vec<(FaceFrom, Sight)>,
    ports: Ports,
    /// Since the headset's was looked at last, while no mirror shows it.
    waits: f32,
    ear: Option<Listener>,
    /// Until a microphone's thread that could not be begun is tried again.
    deaf: f32,
    tracked: Tracked,
    mouth: Mouth,
    /// Its lids.
    faces: Faces,
    /// Which of the words are slow, in [`KEYS`]' order.
    slow: Vec<bool>,
    now: Told,
    closed: [f32; 2],
    gaze: Option<[Vec2; 2]>,
}

impl Own {
    /// The settings say who tells it, a mirror or none.
    const GLANCE: f32 = 0.2;

    fn new(shared: Arc<Shared>, sights: Vec<(FaceFrom, Sight)>) -> Self {
        Self {
            ports: Ports::new(shared.vrchat.clone()),
            shared,
            sights,
            waits: 0.0,
            ear: None,
            deaf: 0.0,
            tracked: Tracked::default(),
            mouth: Mouth::default(),
            faces: Faces::default(),
            slow: KEYS.iter().map(|k| slow(k.0)).collect(),
            now: Told::default(),
            closed: [0.0; 2],
            gaze: None,
        }
    }

    /// What is seen of the face, whoever sees it: the first of them, and from the next what it does not see.
    fn look(&mut self, dt: f32, shown: bool) -> Option<Seen> {
        let mut out: Option<(FaceFrom, Seen)> = None;
        for (from, sight) in &mut self.sights {
            if let Some(seen) = sight.look(dt) {
                add(&mut out, *from, seen);
            }
        }
        let whole = out.as_ref().is_some_and(|o| o.1.whole());
        if let Some((from, seen)) = self.ports.follow(dt, whole, shown) {
            add(&mut out, *from, seen);
        }
        self.shared.tells(out.map(|o| o.0));
        out.map(|o| o.1)
    }

    fn listen(&mut self, dt: f32, wanted: bool) -> Option<[f32; VISEMES]> {
        self.deaf -= dt;
        if !wanted {
            self.ear = None;
            return None;
        }
        // (Whoever holds it only puts one word there: the next picture, then.)
        if let Some(m) = self.shared.microphone.try_lock().ok().filter(|_| self.deaf <= 0.0) {
            if self.ear.as_ref().is_none_or(|e| e.microphone != *m) {
                self.ear = Listener::new(m.clone());
                self.deaf = if self.ear.is_none() { 5.0 } else { 0.0 };
            }
        }
        self.ear.as_ref().and_then(Listener::heard)
    }

    /// The face for these: what the headset sees and what is heard.
    fn face(&mut self, dt: f32, seen: Option<Seen>, heard: Option<&[f32; VISEMES]>, f: &mut FaceTold) {
        let [quick, slow] = [QUICK, SLOW].map(|s| 1.0 - (-dt / s).exp());
        let s = seen.unwrap_or_default();
        for ((now, to), late) in self.now.0.iter_mut().zip(s.told.0).zip(&self.slow) {
            *now += (to - *now) * if *late { slow } else { quick };
        }
        for k in 0..2 {
            self.closed[k] += (s.closed[k] - self.closed[k]) * quick;
        }
        self.gaze = s.gaze.map(|g| {
            let from = self.gaze.unwrap_or(g);
            // (An eye behind its lid is guessed at: it stays where it was.)
            std::array::from_fn(|k| if s.closed[k] > 0.85 { from[k] } else { from[k].lerp(g[k], quick) })
        });
        for (k, [left, right, up, down]) in [
            [Key::EyeLookOutLeft, Key::EyeLookInLeft, Key::EyeLookUpLeft, Key::EyeLookDownLeft],
            [Key::EyeLookInRight, Key::EyeLookOutRight, Key::EyeLookUpRight, Key::EyeLookDownRight],
        ]
        .into_iter()
        .enumerate()
        {
            let g = self.gaze.map_or(Vec2::ZERO, |g| g[k]);
            // As VRCFaceTracking has it: one radian is all the way.
            let part = |d: f32| d.to_radians().clamp(0.0, 1.0);
            (self.now[left], self.now[right], self.now[up], self.now[down]) = (part(-g.x), part(g.x), part(g.y), part(-g.y));
        }
        f.shaped.clear();
        self.tracked.weights(&self.now, &mut f.shaped);
        // Seen or heard, never one on top of the other: an avatar with no shape for a jaw speaks by its visemes all the same.
        let heard = heard.filter(|_| !(s.mouth && self.tracked.speaks()));
        f.jaw = self.mouth.go(dt, heard, &mut f.shaped);
        f.lids = s.lids;
        if s.lids {
            self.faces.weights(&Face { blink_l: self.closed[0], blink_r: self.closed[1], ..Face::default() }, &mut f.shaped);
        }
        f.eyes = self.gaze;
    }
}

impl Teller for Own {
    fn avatar(&mut self, c: &Character) {
        self.tracked = Tracked::find(c);
        self.mouth = Mouth::find(c);
        self.faces = Faces::find(c).by_itself();
    }

    fn now(&mut self, dt: f32, seen: bool, face: &mut Option<FaceTold>) {
        let sees = self.shared.sees.load(Ordering::Relaxed);
        self.waits += dt;
        if !sees {
            self.sights.iter_mut().for_each(|s| s.1.let_go());
            self.ports.let_go();
            self.shared.tells(None);
        }
        let mut told = None;
        if sees && (seen || self.waits >= Self::GLANCE) {
            let since = std::mem::take(&mut self.waits);
            told = self.look(since, seen);
        }
        if !seen {
            (self.ear, *face) = (None, None);
            (self.now, self.closed, self.gaze) = (Told::default(), [0.0; 2], None);
            return;
        }
        let wanted = self.shared.speaks.load(Ordering::Relaxed) && self.mouth.moves();
        let heard = self.listen(dt, wanted);
        self.face(dt, told, heard.as_ref(), face.get_or_insert_default());
    }
}
impl Drop for Own {
    fn drop(&mut self) {
        self.shared.tells(None);
    }
}

#[cfg(test)]
mod tests;
