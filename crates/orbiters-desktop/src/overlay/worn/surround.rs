//! What is round the person in SteamVR, for the light on their avatar (`orbiters_character::light::Around`): a few rows of what the left eye
//! sees, looked at now and then on a thread of its own, turned into colours by where in the room they lie, and forgotten. SteamVR says nowhere what
//! it shows round somebody (its settings name no picture where it draws one of its own), so what it shows is looked at.
use orbiters_character::glam::{Quat, Vec2, Vec3};
use orbiters_character::wear::Pose;
use orbiters_openvr::compositor::{Eye, MirrorSource};
use orbiters_openvr::mirror::EyeReader;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
use std::time::{Duration, Instant};

/// Where the picture is had: SteamVR's, and the headset's graphics card.
pub type Sight = (MirrorSource, Option<u32>);

/// Where they looked that nobody saw yet is looked at so soon after the last look; and all of it again now and then, as what is there may change.
const SOON: Duration = Duration::from_secs(2);
const AGAIN: Duration = Duration::from_secs(30);
/// SteamVR had no picture to look at: until it has, the avatar keeps the light it has.
const LATER: Duration = Duration::from_secs(10);
/// SteamVR draws into a picture that is asked for from its next frames on.
const DRAWN_IN: Duration = Duration::from_millis(80);
/// The rows, shares of the picture's height from the top, and how many places of each.
const ROWS: [f32; 7] = [0.12, 0.24, 0.36, 0.48, 0.60, 0.72, 0.84];
const PLACES: u32 = 96;
/// So far beside our own pictures nothing is taken for the room, tangents and metres.
const BESIDE: f32 = 0.06;

/// Unity's space throughout.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub eye: Pose,
    /// Tangents: left, right, down, up.
    pub sides: [f32; 4],
    /// The person's own body: what it takes of the view, with the head turned so.
    pub body: Option<(Quat, [f32; 4])>,
    /// Their mirror: its middle, +Z going into it, and how large.
    pub glass: Option<(Pose, Vec2)>,
}

impl Look {
    /// Which way in the room this place of the picture lies (shares, from its top left); none where our own picture is before it.
    fn way(&self, x: f32, y: f32) -> Option<Vec3> {
        let [l, r, d, u] = self.sides;
        let way = self.eye.turn * Vec3::new(l + (r - l) * x, u + (d - u) * y, 1.0);
        let own = self.body.is_some_and(|(turn, [l, r, d, u])| {
            let w = turn.inverse() * way;
            let (x, y) = (w.x / w.z, w.y / w.z);
            w.z > 0.0 && x > l - BESIDE && x < r + BESIDE && y > d - BESIDE && y < u + BESIDE
        });
        let glass = self.glass.is_some_and(|(at, large)| {
            let back = at.turn.inverse();
            let (from, to) = (back * (self.eye.at - at.at), back * way);
            let far = -from.z / to.z;
            let on = from + to * far;
            far > 0.0 && on.x.abs() < 0.5 * large.x + BESIDE && on.y.abs() < 0.5 * large.y + BESIDE
        });
        (!own && !glass).then_some(way)
    }
}

type Seen = Vec<(Vec3, [u8; 3])>;

pub struct Surround {
    asks: Option<Sender<Look>>,
    looks: Receiver<Seen>,
    /// The last look found no picture.
    none: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    last: Option<Instant>,
}

/// So many looks in a row without a picture are worth a report; and if SteamVR says that it has none now, so long.
const UNSEEN_LOOKS: u32 = 3;
const NONE_FOR: Duration = Duration::from_secs(120);

/// The looks in a row that saw nothing.
#[derive(Default)]
struct Unseen {
    looks: u32,
    since: Option<Instant>,
    said: bool,
}

#[derive(Debug, PartialEq)]
enum Say {
    Nothing,
    /// SteamVR has no picture now: known in the log, no fault.
    NoneNow,
    Fault,
}

impl Unseen {
    /// One more, at `now`. `none_now`: SteamVR has no picture ([`orbiters_openvr::compositor::has_none_now`]).
    fn another(&mut self, none_now: bool, now: Instant) -> Say {
        self.looks += 1;
        let since = *self.since.get_or_insert(now);
        // (Right after its start SteamVR may have no picture yet: that is over by the next look.)
        let long = self.looks >= UNSEEN_LOOKS && (!none_now || now.saturating_duration_since(since) >= NONE_FOR);
        match () {
            _ if long && !std::mem::replace(&mut self.said, true) => Say::Fault,
            _ if none_now && self.looks == 1 => Say::NoneNow,
            _ => Say::Nothing,
        }
    }
}

/// Why the eyes could not be read ([`orbiters_openvr::mirror`]'s words), for the log: which call, and its code.
fn unseen(words: &str) -> orbiters_core::app_log::Reason<'_> {
    const PHRASES: &[&str] = &[
        // (Without its last word: whole, the log takes it for a key and hides it, 60550.)
        "GetMirrorTexture", "D3D11CreateDevice", "CreateTexture2D", "Map:", "mirror texture", // i18n: not shown (matched, for the log)
        "no mirror view", "no staging texture", "no device", "no context", // i18n: not shown (matched, for the log)
    ];
    orbiters_core::app_log::Reason { words, phrases: PHRASES }
}

/// So long after the last look comes the next one. `none`: that one found no picture.
fn after(new: bool, none: bool) -> Duration {
    match (new, none) {
        (_, true) => LATER,
        (true, _) => SOON,
        _ => AGAIN,
    }
}

impl Surround {
    pub fn start(from: Sight) -> std::io::Result<Self> {
        let ((asks, asked), (seen, looks)) = (channel::<Look>(), channel());
        let stop = Arc::new(AtomicBool::new(false));
        let stops = stop.clone();
        let none = Arc::new(AtomicBool::new(false));
        let nothing = none.clone();
        let thread = std::thread::Builder::new().name("worn-light".into()).spawn(move || {
            crate::controller::social::lower_priority();
            let (mut said, mut unseen_looks) = (false, Unseen::default());
            for look in asked {
                let began = Instant::now();
                let saw = see(from, &look, &stops);
                nothing.store(saw.is_err(), Ordering::Relaxed);
                match saw {
                    Ok(Some((all, waited))) => {
                        if !std::mem::replace(&mut said, true) {
                            log_info!("worn avatar: its light is of what is round the person, a look takes {ms} ms on a thread of its own, {waited} of them waiting for SteamVR to draw it", ms = began.elapsed().as_millis(), waited = waited.as_millis()); // i18n: not shown (the log)
                        }
                        unseen_looks = Unseen::default();
                        if seen.send(all).is_err() {
                            return;
                        }
                    }
                    Ok(None) => {}
                    Err(e) => match unseen_looks.another(orbiters_openvr::compositor::has_none_now(&e), Instant::now()) {
                        Say::Nothing => {}
                        Say::NoneNow => log_info!("worn avatar: SteamVR has no picture of what is round the person now: it keeps its light, and looks again"), // i18n: not shown (the log)
                        Say::Fault => log_warn!("worn avatar: what is round the person cannot be seen: {e}", e = unseen(&e)), // i18n: not shown (the log)
                    },
                }
            }
        })?;
        Ok(Self { asks: Some(asks), looks, none, stop, thread: Some(thread), last: None })
    }

    /// Now is the time for a look. `new`: they look where nobody saw anything yet.
    pub fn due(&self, new: bool, now: Instant) -> bool {
        self.last.is_none_or(|l| now.saturating_duration_since(l) >= after(new, self.none.load(Ordering::Relaxed)))
    }

    pub fn look(&mut self, look: Look, now: Instant) {
        self.last = Some(now);
        if let Some(a) = &self.asks {
            let _ = a.send(look);
        }
    }

    /// When the last look was asked for.
    pub fn since(&self) -> Option<Instant> {
        self.last
    }

    /// What was seen since.
    pub fn seen(&self) -> Option<Seen> {
        self.looks.try_recv().ok()
    }
}

/// SteamVR is there as long as this is: its thread ends first.
impl Drop for Surround {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.asks = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// None: there was nothing in the picture, or it is wanted no more. The picture SteamVR draws into for this is let go of again at once.
fn see(from: Sight, look: &Look, stop: &AtomicBool) -> Result<Option<(Seen, Duration)>, String> {
    let reader = EyeReader::new(from.1)?;
    let [w, h] = reader.read_part(from.0, Eye::Left, Some([0, 0, 16, 2]))?.whole;
    let began = Instant::now();
    for _ in 0..3 {
        let since = Instant::now();
        while since.elapsed() < DRAWN_IN {
            if stop.load(Ordering::Relaxed) {
                return Ok(None);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let waited = began.elapsed();
        let (mut all, mut light) = (Vec::with_capacity(ROWS.len() * PLACES as usize), false);
        for y in ROWS {
            let row = reader.read_part(from.0, Eye::Left, Some([0, (y * h as f32) as u32, w, 1]))?;
            for k in 0..PLACES {
                let x = (k * 2 + 1) * row.width / (PLACES * 2);
                let Some(&[r, g, b, _]) = row.rgba.get(4 * x as usize..).and_then(|p| p.first_chunk()) else { continue };
                light |= r.max(g).max(b) > 3;
                all.extend(look.way((x as f32 + 0.5) / row.width as f32, y).map(|way| (way, [r, g, b])));
            }
        }
        if light {
            return Ok(Some((all, waited)));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn why_the_eyes_were_not_read_is_in_the_log() {
        use orbiters_core::app_log::Plain;
        let told = orbiters_core::app_log::redacted(&unseen("GetMirrorTextureD3D11: compositor error 102").plain()); // i18n: not shown (a test)
        assert_eq!(told, "GetMirrorTexture 102");
    }

    /// 60595: SteamVR had no picture of the eye for a moment, and three looks within seconds were a report.
    #[test]
    fn a_moment_without_a_picture_is_no_fault_and_a_long_one_is() {
        use orbiters_openvr::compositor::has_none_now;
        let words = |code| format!("GetMirrorTextureD3D11: compositor error {code}"); // i18n: not shown (a test)
        assert!(has_none_now(&words(102)));
        assert!(!has_none_now(&words(1)) && !has_none_now(&words(1020)) && !has_none_now("Map: 102")); // i18n: not shown (a test)
        let begun = Instant::now();
        let at = |s| begun + Duration::from_secs(s);
        let mut none = Unseen::default();
        assert_eq!(none.another(true, at(0)), Say::NoneNow);
        for s in [10, 20, 30, 110] {
            assert_eq!(none.another(true, at(s)), Say::Nothing, "{s}");
        }
        assert_eq!(none.another(true, at(120)), Say::Fault, "it does not come back");
        assert_eq!(none.another(true, at(300)), Say::Nothing, "said once");
        // Anything else is a fault as before.
        let mut wrong = Unseen::default();
        assert_eq!([0, 2, 4, 6].map(|s| wrong.another(false, at(s))), [Say::Nothing, Say::Nothing, Say::Fault, Say::Nothing]);
        assert!(after(true, true) > after(true, false) && after(false, true) < after(false, false));
    }

    #[test]
    fn each_place_of_the_picture_lies_where_it_is_seen_and_our_own_pictures_are_not_the_room() {
        let turn = Quat::from_rotation_y(90f32.to_radians());
        let mut look = Look { eye: Pose::new(Vec3::new(1.0, 1.7, 2.0), turn), sides: [-1.0, 1.0, -1.2, 1.0], body: None, glass: None };
        // They look along +X: the middle is there, the left of it is +Z, and its top is up.
        let near = |a: Vec3, b: Vec3| a.normalize().distance(b.normalize()) < 1e-4;
        assert!(near(look.way(0.5, 1.0 / 2.2).unwrap(), Vec3::X));
        assert!(near(look.way(0.0, 1.0 / 2.2).unwrap(), Vec3::new(1.0, 0.0, 1.0)));
        assert!(near(look.way(0.5, 0.0).unwrap(), Vec3::new(1.0, 1.0, 0.0)));
        // The body below, a mirror straight ahead, two metres away and one wide.
        look.body = Some((turn, [-0.4, 0.4, -1.2, -0.6]));
        look.glass = Some((Pose::new(Vec3::new(3.0, 1.7, 2.0), turn), Vec2::new(1.0, 1.6)));
        assert!(look.way(0.5, 0.95).is_none() && look.way(0.05, 0.95).is_some());
        // (A place 0.62 across is 0.48 m beside its middle there, one 0.68 across 0.72 m: that is the room again.)
        assert!(look.way(0.68, 1.0 / 2.2).is_some());
        assert!(look.way(0.5, 1.0 / 2.2).is_none() && look.way(0.62, 1.0 / 2.2).is_none() && look.way(0.85, 1.0 / 2.2).is_some());
        // Behind them it is before nothing.
        look.glass = Some((Pose::new(Vec3::new(-1.0, 1.7, 2.0), turn), Vec2::new(1.0, 1.6)));
        assert!(look.way(0.5, 1.0 / 2.2).is_some());
    }
}
