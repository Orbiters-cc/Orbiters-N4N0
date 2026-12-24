//! The hand player's place on the hand, kept per avatar (batch 1230): after an avatar or a world change the screen shows
//! at once where it was last seen on that avatar's hand, and the eye's search only confirms it.
//!
//! A kept place is the screen's pose in the carrying controller's space ([`Rest::Hand`]). It holds for one signed-in
//! member (pages' key, "production/42"), one avatar, one hand, one size and one kind of controller (each kind holds the
//! hand differently), at the avatar's scale it was seen at (its eye height, within [`EYE_TOLERANCE`]). The world does not
//! count: a place on the hand goes with the avatar. A screen resting in the room is never kept (it depends on the world and
//! where the avatar arrived in it).
//!
//! A place that the eye finds wrong, kept or not, moves to the seen place without a jump ([`Settle`]). Then the seen place is
//! kept in its stead.

use super::hand_screen::Rest;
use crate::hand_player::screen_watch::apart;
use crate::overlay::floating::space;
use orbiters_openvr::Matrix34;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// A place kept for another avatar scale is not used: the avatar was scaled (VRChat's scaling moves the hand's screen).
pub(super) const EYE_TOLERANCE: f32 = 0.02;
/// Places kept per member, the least recently used dropped first.
const KEPT_MAX: usize = 64;
/// Kept places are written at most this often (and when the screen closes or its place is searched again).
const WRITE_EVERY: Duration = Duration::from_secs(5);
/// A corrected place is reached in about this long, starting and ending softly; one so small that it should not be noticed, in twice that.
pub(super) const GLIDE: Duration = Duration::from_millis(250);
const TINY_M: f32 = 0.006;
const TINY_DEG: f32 = 1.0;
/// A sighting this near the shown place confirms it (the anchor's own dead band is 5 mm / 0.8 degrees).
const AGREES_M: f32 = 0.005;
const AGREES_DEG: f32 = 1.0;

/// What a kept place holds for.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Key {
    pub avatar: String,
    pub hand: u8,
    pub size: u8,
    pub controller: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
struct Entry {
    avatar: String,
    hand: u8,
    size: u8,
    controller: String,
    pose: [[f32; 4]; 3],
    eye: Option<f32>,
    /// Seconds since 1970 it was last seen or used.
    used: u64,
}

impl Entry {
    fn holds(&self, key: &Key) -> bool {
        self.avatar == key.avatar && self.hand == key.hand && self.size == key.size && self.controller == key.controller
    }
}

#[derive(Default, Serialize, Deserialize)]
struct File {
    #[serde(default)]
    members: std::collections::BTreeMap<String, Vec<Entry>>,
}

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// The kept places, in `hand-player-places.json` of the app's local data (a test process's own folder in tests).
pub(super) struct Places {
    path: PathBuf,
    file: Option<File>,
    dirty: bool,
    written: Option<Instant>,
}

impl Default for Places {
    fn default() -> Self {
        Self::at(orbiters_core::paths::local_data_root().join("hand-player-places.json"))
    }
}

impl Places {
    pub(super) fn at(path: PathBuf) -> Self {
        Self { path, file: None, dirty: false, written: None }
    }

    fn file(&mut self) -> &mut File {
        let path = &self.path;
        self.file.get_or_insert_with(|| std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default())
    }

    /// The place kept for `key` by `member`, at the avatar's scale `eye` (eye height, metres).
    pub(super) fn find(&mut self, member: &str, key: &Key, eye: Option<f32>) -> Option<Matrix34> {
        let entries = self.file().members.get_mut(member)?;
        let e = entries.iter_mut().find(|e| e.holds(key))?;
        let same_scale = match (e.eye, eye) {
            (Some(a), Some(b)) => (a - b).abs() <= EYE_TOLERANCE * a.max(b),
            (None, None) => true,
            _ => false,
        };
        if !same_scale { return None; }
        e.used = unix_now();
        Some(Matrix34 { m: e.pose })
    }

    /// Keeps `pose` (seen on the hand) for `key`: whether that changed what was kept.
    pub(super) fn keep(&mut self, member: &str, key: &Key, pose: &Matrix34, eye: Option<f32>) -> bool {
        let entries = self.file().members.entry(member.to_string()).or_default();
        let entry = Entry { avatar: key.avatar.clone(), hand: key.hand, size: key.size, controller: key.controller.clone(), pose: pose.m, eye, used: unix_now() };
        match entries.iter_mut().find(|e| e.holds(key)) {
            Some(e) if e.pose == pose.m && e.eye == eye => return false,
            Some(e) => *e = entry,
            None => entries.push(entry),
        }
        if entries.len() > KEPT_MAX {
            entries.sort_by_key(|e| std::cmp::Reverse(e.used));
            entries.truncate(KEPT_MAX);
        }
        self.dirty = true;
        true
    }

    /// Writes what changed, at most every [`WRITE_EVERY`] unless `now_anyway`, on its own thread.
    pub(super) fn flush(&mut self, now: Instant, now_anyway: bool) {
        if !self.dirty || !now_anyway && self.written.is_some_and(|t| now.duration_since(t) < WRITE_EVERY) { return; }
        let Some(file) = self.file.as_ref() else { return };
        let Ok(bytes) = serde_json::to_vec(file) else { return };
        self.dirty = false;
        self.written = Some(now);
        let path = self.path.clone();
        let _ = std::thread::Builder::new().name("hand-places".into()).spawn(move || write(&path, &bytes));
    }

    #[cfg(test)]
    fn flush_here(&mut self) {
        if let Some(bytes) = self.file.as_ref().and_then(|f| serde_json::to_vec(f).ok()) {
            write(&self.path, &bytes);
            self.dirty = false;
        }
    }
}

fn write(path: &std::path::Path, bytes: &[u8]) {
    if let Some(dir) = path.parent() { let _ = std::fs::create_dir_all(dir); }
    let part = path.with_extension("json.part");
    if std::fs::write(&part, bytes).is_ok() {
        let _ = std::fs::rename(&part, path);
    }
}

/// How a corrected place is reached (batch 1235, row 16): the picture moves there softly in about a quarter of a second, never by a jump or by going away
/// and coming back. What is missing is kept in the screen's own space, so that the hand, or a step, still moves it at once.
#[derive(Default)]
pub(super) struct Settle {
    /// A kept place shows and no sighting has confirmed it yet.
    provisional: bool,
    /// From the place to what is drawn: meters, and a turn (an axis as long as its angle); and how fast each goes.
    off: [[f32; 3]; 2],
    speed: [[f32; 3]; 2],
    tiny: bool,
    at: Option<Instant>,
}

fn size(v: [f32; 3]) -> f32 {
    v.iter().map(|x| x * x).sum::<f32>().sqrt()
}

/// The turn of `m`, as an axis as long as its angle.
fn turn_of(m: &Matrix34) -> [f32; 3] {
    let r = &m.m;
    let axis = [r[2][1] - r[1][2], r[0][2] - r[2][0], r[1][0] - r[0][1]];
    let sin = size(axis) / 2.0;
    let cos = (r[0][0] + r[1][1] + r[2][2] - 1.0) / 2.0;
    if sin < 1e-6 {
        // None, or half a turn round: that is no correction but another screen, taken as it is.
        return [0.0; 3];
    }
    axis.map(|x| x / (2.0 * sin) * sin.atan2(cos))
}

fn placed(at: [f32; 3], turn: [f32; 3]) -> Matrix34 {
    let angle = size(turn);
    let mut m = Matrix34::IDENTITY;
    if angle > 1e-6 {
        let [x, y, z] = turn.map(|v| v / angle);
        let (s, c) = angle.sin_cos();
        let k = 1.0 - c;
        m.m[0] = [c + x * x * k, x * y * k - z * s, x * z * k + y * s, 0.0];
        m.m[1] = [y * x * k + z * s, c + y * y * k, y * z * k - x * s, 0.0];
        m.m[2] = [z * x * k - y * s, z * y * k + x * s, c + z * z * k, 0.0];
    }
    for i in 0..3 {
        m.m[i][3] = at[i];
    }
    m
}

impl Settle {
    /// A kept place shows from now.
    pub(super) fn seeded(&mut self) {
        *self = Self { provisional: true, ..Self::default() };
    }

    /// A kept place shows, not yet confirmed by the eye.
    pub(super) fn provisional(&self) -> bool {
        self.provisional
    }

    /// The place was corrected from `before` to `after`: what is drawn stays where it is for now, and goes there from there.
    pub(super) fn corrected(&mut self, before: &Rest, after: &Rest) {
        if !before.same_kind(after) {
            return;
        }
        let drawn = space::compose(before.local(), &placed(self.off[0], self.off[1]));
        let off = space::compose(&space::inverse(after.local()), &drawn);
        self.off = [space::position(&off), turn_of(&off)];
        self.tiny = size(self.off[0]) < TINY_M && size(self.off[1]).to_degrees() < TINY_DEG;
    }

    /// Whether it is still on its way.
    pub(super) fn moving(&self) -> bool {
        self.off != [[0.0; 3]; 2]
    }

    /// The place to draw at `now`, the anchor's place being `rest`. `agrees`: a sighting at this turn agreed with it.
    pub(super) fn draw(&mut self, now: Instant, rest: Option<Rest>, agrees: bool) -> Option<Rest> {
        let since = self.at.replace(now).map_or(0.0, |t| now.saturating_duration_since(t).as_secs_f32().min(0.05));
        let Some(to) = rest else {
            *self = Self { at: self.at, ..Self::default() };
            return None;
        };
        if agrees {
            self.provisional = false;
        }
        if !self.moving() {
            return Some(to);
        }
        // Drawn to it as by a spring that does not swing past: 95 % of the way in [`GLIDE`].
        let quick = 4.74 / GLIDE.as_secs_f32() * if self.tiny { 0.5 } else { 1.0 };
        let left = (-quick * since).exp();
        for (off, speed) in self.off.iter_mut().zip(&mut self.speed) {
            for (x, v) in off.iter_mut().zip(speed) {
                let pull = *v + quick * *x;
                (*x, *v) = ((*x + pull * since) * left, (*v - quick * pull * since) * left);
            }
        }
        if size(self.off[0]) < 0.0002 && size(self.off[1]).to_degrees() < 0.02 {
            self.off = [[0.0; 3]; 2];
            self.speed = [[0.0; 3]; 2];
            return Some(to);
        }
        let pose = space::compose(to.local(), &placed(self.off[0], self.off[1]));
        Some(match to {
            Rest::Room(_) => Rest::Room(pose),
            Rest::Hand(h, _) => Rest::Hand(h, pose),
        })
    }
}

/// A sighting `seen` agrees with the place `rest` (in the same space).
pub(super) fn agrees(rest: &Rest, seen: &Rest) -> bool {
    rest.same_kind(seen) && {
        let (m, deg) = apart(rest.local(), seen.local());
        m <= AGREES_M && deg <= AGREES_DEG
    }
}

#[cfg(test)]
#[path = "hand_place_bench.rs"]
mod bench;

#[cfg(test)]
mod tests {
    use super::*;

    fn pose(x: f32) -> Matrix34 {
        let mut m = Matrix34::IDENTITY;
        m.m[0][3] = x;
        m.m[1][3] = 0.1;
        m
    }

    fn key(avatar: &str) -> Key {
        Key { avatar: avatar.into(), hand: 1, size: 2, controller: "oculus_touch".into() }
    }

    fn temp_file(name: &str) -> PathBuf {
        let dir = orbiters_core::paths::local_data_root().join("hand-place-tests");
        let path = dir.join(format!("{name}-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        path
    }

    #[test]
    fn kept_places_are_the_member_s_and_survive_a_restart_in_a_test_folder() {
        let path = temp_file("restart");
        // Never the person's own folder: the test process's own (orbiters-tests-<pid>).
        assert!(path.to_string_lossy().contains("orbiters-tests-"), "{}", path.display());
        let mut places = Places::at(path.clone());
        places.keep("production/1", &key("avtr_a"), &pose(0.03), Some(1.6));
        places.flush_here();
        let mut again = Places::at(path.clone());
        assert_eq!(again.find("production/1", &key("avtr_a"), Some(1.6)), Some(pose(0.03)));
        assert_eq!(again.find("production/2", &key("avtr_a"), Some(1.6)), None, "another member's");
        assert_eq!(again.find("production/1", &key("avtr_b"), Some(1.6)), None, "another avatar");
        let mut other_hand = key("avtr_a");
        other_hand.hand = 0;
        assert_eq!(again.find("production/1", &other_hand, Some(1.6)), None);
        let mut other_size = key("avtr_a");
        other_size.size = 1;
        assert_eq!(again.find("production/1", &other_size, Some(1.6)), None);
        let mut other_controller = key("avtr_a");
        other_controller.controller = "knuckles".into();
        assert_eq!(again.find("production/1", &other_controller, Some(1.6)), None);
        assert_eq!(again.find("production/1", &key("avtr_a"), Some(1.61)), Some(pose(0.03)), "within the scale's tolerance");
        assert_eq!(again.find("production/1", &key("avtr_a"), Some(1.8)), None, "the avatar was scaled");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_seen_place_replaces_the_kept_one_and_the_oldest_go_first() {
        let path = temp_file("replace");
        let mut places = Places::at(path.clone());
        for i in 0..(KEPT_MAX + 5) {
            places.keep("m", &key(&format!("avtr_{i}")), &pose(0.01), None);
            places.file().members.get_mut("m").unwrap().last_mut().unwrap().used = i as u64;
        }
        assert_eq!(places.file().members["m"].len(), KEPT_MAX);
        assert_eq!(places.find("m", &key("avtr_0"), None), None, "the least recently used went");
        places.keep("m", &key("avtr_70"), &pose(0.05), None);
        assert_eq!(places.find("m", &key("avtr_70"), None), Some(pose(0.05)));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn an_unreadable_file_keeps_nothing_and_breaks_nothing() {
        let path = temp_file("broken");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"{not json").unwrap();
        let mut places = Places::at(path.clone());
        assert_eq!(places.find("m", &key("avtr_a"), None), None);
        places.keep("m", &key("avtr_a"), &pose(0.02), None);
        places.flush_here();
        assert_eq!(Places::at(path.clone()).find("m", &key("avtr_a"), None), Some(pose(0.02)));
        let _ = std::fs::remove_file(&path);
    }

    fn turned(deg: f32, x: f32) -> Matrix34 {
        placed([x, 0.1, 0.0], [0.0, deg.to_radians(), 0.0])
    }

    /// Near or far, by a kept place or not: it goes there in a quarter of a second, softly at both ends, and never past it.
    #[test]
    fn a_correction_moves_the_picture_there_and_never_jumps() {
        let t0 = Instant::now();
        for hz in [72.0f32, 90.0, 120.0] {
            for (gap, deg) in [(0.004, 0.5), (0.02, 2.0), (0.15, 0.0), (0.43, 6.0), (0.0, 19.0)] {
                let mut s = Settle::default();
                let (from, to) = (Rest::Hand(1, turned(deg, gap)), Rest::Hand(1, turned(0.0, 0.0)));
                assert_eq!(s.draw(t0, Some(from), false), Some(from));
                s.corrected(&from, &to);
                let mut last = *from.local();
                let (mut most, mut there) = ([0f32; 2], None);
                for i in 1..200u64 {
                    let after = i as f32 / hz;
                    let drawn = *s.draw(t0 + Duration::from_secs_f32(after), Some(to), false).unwrap().local();
                    let (step, turn) = apart(&last, &drawn);
                    most = [most[0].max(step), most[1].max(turn)];
                    if i == 1 {
                        assert!(step <= gap * 0.03 + 1e-5, "{gap} m at {hz} Hz: starts by {step} m");
                    }
                    let (m, d) = apart(&drawn, to.local());
                    if there.is_none() && m <= gap * 0.06 + 1e-4 && d <= deg * 0.06 + 0.05 {
                        there = Some((after * 1000.0) as u64);
                    }
                    last = drawn;
                }
                println!("{gap} m, {deg} deg at {hz} Hz: there after {there:?} ms, at most {:.1} mm and {:.2} deg a picture", most[0] * 1000.0, most[1]);
                assert!(most[0] <= gap * 0.11 + 1e-5 && most[1] <= deg * 0.11 + 0.05, "a jump of {most:?}");
                let within = if gap < TINY_M && deg < TINY_DEG { 300..=620 } else { 180..=300 };
                assert!(there.is_some_and(|t| within.contains(&t)), "{gap} m: {there:?} ms");
                assert_eq!(last, *to.local(), "it ends exactly there");
                assert!(!s.moving());
            }
        }
    }

    /// Corrected again on the way, and carried by a step meanwhile: no jump either, and the step is taken at once.
    #[test]
    fn a_second_correction_and_a_step_on_the_way() {
        let t0 = Instant::now();
        let mut s = Settle::default();
        let mut to = Rest::Room(turned(0.0, 0.0));
        s.draw(t0, Some(Rest::Room(turned(4.0, 0.2))), false);
        s.corrected(&Rest::Room(turned(4.0, 0.2)), &to);
        let mut last = turned(4.0, 0.2);
        for i in 1..100u64 {
            let mut step = 0.0;
            if i == 8 {
                let next = Rest::Room(turned(-1.0, 0.03));
                s.corrected(&to, &next);
                to = next;
            }
            if i == 12 {
                // A step of a metre: the room's place moves by it, not eased.
                let mut p = *to.local();
                p.m[2][3] += 1.0;
                to = Rest::Room(p);
                step = 1.0;
            }
            let drawn = *s.draw(t0 + Duration::from_millis(11 * i), Some(to), false).unwrap().local();
            let mut expected = last;
            expected.m[2][3] += step;
            assert!(apart(&expected, &drawn).0 < 0.025, "turn {i}: {} m", apart(&expected, &drawn).0);
            last = drawn;
        }
        assert_eq!(last, *to.local());
    }

    #[test]
    fn a_kept_place_is_confirmed_by_a_sighting_and_another_hand_s_is_taken_as_it_is() {
        let now = Instant::now();
        let mut s = Settle::default();
        s.seeded();
        assert!(s.provisional());
        assert_eq!(s.draw(now, Some(Rest::Hand(0, pose(0.0))), true), Some(Rest::Hand(0, pose(0.0))));
        assert!(!s.provisional(), "confirmed");
        s.corrected(&Rest::Hand(0, pose(0.0)), &Rest::Room(pose(0.4)));
        assert_eq!(s.draw(now, Some(Rest::Room(pose(0.4))), false), Some(Rest::Room(pose(0.4))));
        assert_eq!(s.draw(now, None, false), None);
    }
}
