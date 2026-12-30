//! The person's own face on the avatar worn, for its mirror: who tells it, and how the drawing asks. The drawing's thread has it for as long as the
//! avatar is worn, and lets go of it with the avatar.
//!
//! What the headset sees of a face goes first: from where its program leaves it in memory ([`sight`]), else as it is sent to a port of this
//! computer ([`ports`]: Steam Link's and others, and VRCFaceTracking's for every headset it knows); [`read`] has their words. Where nobody sees a
//! mouth that talks, it follows the microphone ([`ear`]), as VRChat's does.
//! Nobody sees the head without a mirror, so that the microphone is open and the face worked out only while there is one.
mod ear;
mod ports;
mod read;
mod sight;

use super::Cx;
pub use crate::worn_face::{FaceFrom, FaceHelp};
#[cfg(windows)]
pub use ports::vrchat_runs_for;
use ear::{Facts, Found, Listener, Shows};
use orbiters_character::face::Faces;
use orbiters_character::format::Character;
use orbiters_character::glam::Vec2;
use orbiters_character::pose::Face;
use orbiters_character::speech::{Mouth, RR, VISEMES};
use orbiters_character::tracked::{Key, Told, Tracked, KEYS};
use orbiters_character::wear::FaceTold;
use orbiters_core::locks::*;
use ports::Ports;
use read::Seen;
use sight::Sight;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

/// What of an avatar's face can be told: found as it is read, so that putting it on takes no time.
#[derive(Clone, Default)]
pub struct Shapes {
    tracked: Tracked,
    mouth: Mouth,
    /// Its lids.
    faces: Faces,
}

impl Shapes {
    pub fn of(c: &Character) -> Self {
        Self { tracked: Tracked::find(c), mouth: Mouth::find(c), faces: Faces::find(c).by_itself() }
    }
}

/// Tells the face, on the drawing's thread: it never waits for anything there (a picture of the headset waits for it).
pub trait Teller: Send {
    /// The avatar it is for from now on, by what of its face can be told. Answers the one's before.
    fn wears(&mut self, shapes: Shapes) -> Shapes;
    /// Once a picture, `dt` seconds after the last: writes into `face` what the face is now, or none for the avatar's own. `seen`: a mirror shows it;
    /// without one nobody sees the head, and nothing has to be worked out.
    fn now(&mut self, dt: f32, seen: bool, face: &mut Option<FaceTold>);
}

/// What would help with this headset. `system`: what SteamVR calls its driver.
fn help_with(system: &str, vrchat: bool, vrcft: bool) -> FaceHelp {
    if vrchat {
        // It takes the face from here on, and has it again in its first instance.
        return FaceHelp::Nothing;
    }
    let help = match crate::calcheck::driver_code(system) {
        _ if vrcft => FaceHelp::Silent,
        3 => FaceHelp::VirtualDesktop,
        4 => FaceHelp::SteamLink,
        5 => FaceHelp::Alvr,
        7 => FaceHelp::PicoConnect,
        _ => FaceHelp::VrcFaceTracking,
    };
    // (The others' advice ends at VRChat's port: while that is left alone, it would help nobody.)
    if ports::VRCHATS_PORT || matches!(help, FaceHelp::VirtualDesktop | FaceHelp::Alvr) { help } else { FaceHelp::Nothing }
}

/// What the person wants of it, and who tells it now: between the overlay's turn and the drawing.
#[derive(Default)]
struct Shared {
    speaks: AtomicBool,
    sees: AtomicBool,
    /// What says which microphone theirs is, and the one their voice came from last.
    microphone: Mutex<Facts>,
    found: Found,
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

/// Whether VRCFaceTracking runs, as it was a moment ago: Windows answers that in microseconds, and in half a second once in a while (2026-12-30), which
/// the menus would stand still for.
fn vrcft_runs() -> bool {
    static RUNS: AtomicBool = AtomicBool::new(false);
    static LOOKS: AtomicBool = AtomicBool::new(false);
    if !LOOKS.swap(true, Ordering::AcqRel) {
        let looks = std::thread::Builder::new().name("vrcft runs".into()).spawn(|| { // i18n: not shown (a thread's name)
            RUNS.store(ports::vrcft_runs(), Ordering::Relaxed);
            LOOKS.store(false, Ordering::Release);
        });
        if looks.is_err() {
            LOOKS.store(false, Ordering::Release);
        }
    }
    RUNS.load(Ordering::Relaxed)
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
        self.help = help_with(&system, vrchat, vrcft_runs());
        let microphone = Facts { chosen: s.n4n0.mic_device.clone(), vrchat: cx.snap.vrchat.world.microphone.clone(), driver: crate::calcheck::driver_code(&system) };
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
/// How far a jaw that is seen goes up and down for a word. Under the first of these it does not talk, whatever is said of it, and the voice has the
/// mouth; from the second on it does, and has it alone.
const TALKS: [f32; 2] = [0.04, 0.12];
/// So much less of it is remembered each second, from above and from below.
const FORGETS: f32 = 0.1;
/// A jaw that was seen to talk is believed from then on, in the pauses too: no breath opens the mouth beside it, and no first word opens it twice. Until
/// so many seconds of vowels are heard while it goes less than so far.
const DOUBTS: (f32, f32) = (1.0, 0.06);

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
    of: Shapes,
    /// How far down and up the jaw that is seen went of late; none while no mouth is seen.
    jaw: Option<[f32; 2]>,
    /// That jaw is the person's own, and for how long they talk already without it.
    real: bool,
    doubt: f32,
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
            of: Shapes::default(),
            jaw: None,
            real: false,
            doubt: 0.0,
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
            if self.ear.as_ref().is_none_or(|e| e.facts != *m) {
                let shows = Shows { shapes: self.of.mouth.shapes(), jaw: self.of.mouth.moves() && self.of.mouth.shapes() == 0 };
                self.ear = Listener::new(m.clone(), self.shared.found.clone(), shows);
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
        self.of.tracked.weights(&self.now, &mut f.shaped);
        // Who talks opens their mouth: a jaw that hardly moves has no camera behind it, or one that does not see it, whatever the headset says, and
        // however much the eyes and brows it sends beside it do (the mouth stood still for a whole talk, 2026-12-30). So the voice has the mouth until
        // the jaw is seen to talk, and never both in full. An avatar with no shape for a jaw speaks by its visemes all the same.
        let jaw = s.told[Key::JawOpen];
        self.jaw = s.mouth.then(|| {
            let [low, high] = self.jaw.unwrap_or([jaw; 2]);
            [jaw.min(low + FORGETS * dt), jaw.max(high - FORGETS * dt)]
        });
        let moves = self.jaw.filter(|_| self.of.tracked.speaks()).map(|[low, high]| high - low);
        if let Some(m) = moves {
            let vowels = heard.map_or(0.0, |h| h[RR..].iter().sum::<f32>());
            self.doubt = if m >= DOUBTS.1 || vowels == 0.0 && !self.real { 0.0 } else { self.doubt + vowels.min(1.0) * dt };
            self.real = m >= TALKS[1] || self.real && self.doubt < DOUBTS.0;
        }
        let talks = moves.map_or(0.0, |m| if self.real { 1.0 } else { ((m - TALKS[0]) / (TALKS[1] - TALKS[0])).clamp(0.0, 1.0) });
        let voice = heard.map(|h| h.map(|h| h * (1.0 - talks)));
        let seen = f.shaped.len();
        f.jaw = self.of.mouth.go(dt, voice.as_ref(), &mut f.shaped);
        if let Some(ear) = &self.ear {
            ear.shown(self.of.mouth.open(), f.shaped.len() - seen, moves.map(|m| (m, self.real)), self.shared.told.load(Ordering::Relaxed));
        }
        f.lids = s.lids;
        if s.lids {
            self.of.faces.weights(&Face { blink_l: self.closed[0], blink_r: self.closed[1], ..Face::default() }, &mut f.shaped);
        }
        f.eyes = self.gaze;
    }
}

impl Teller for Own {
    fn wears(&mut self, shapes: Shapes) -> Shapes {
        std::mem::replace(&mut self.of, shapes)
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
            (self.now, self.closed, self.gaze, self.jaw) = (Told::default(), [0.0; 2], None, None);
            return;
        }
        let wanted = self.shared.speaks.load(Ordering::Relaxed) && self.of.mouth.moves();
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
