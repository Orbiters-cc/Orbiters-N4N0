//! The hand player's place on the hand, kept per avatar (batch 1230): after an avatar or a world change the screen shows
//! at once where it was last seen on that avatar's hand, and the eye's search only confirms it.
//!
//! A kept place is the screen's pose in the carrying controller's space ([`Rest::Hand`]). It holds for one signed-in
//! member (pages' key, "production/42"), one avatar, one hand, one size and one kind of controller (each kind holds the
//! hand differently), at the avatar's scale it was seen at (its eye height, within [`EYE_TOLERANCE`]). The world does not
//! count: a place on the hand goes with the avatar. A screen resting in the room is never kept (it depends on the world and
//! where the avatar arrived in it).
//!
//! A kept place that the eye finds wrong moves to the seen place without a jump ([`Settle`]): a glide when it is near, a
//! fade out and in when it is far. Then the seen place is kept in its stead.

use super::hand_screen::Rest;
use crate::hand_player::screen_watch::apart;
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
/// A seen place this near the kept one is reached by a glide; farther, by a fade.
pub(super) const GLIDE_MAX_M: f32 = 0.06;
const GLIDE_MAX_DEG: f32 = 15.0;
pub(super) const GLIDE: Duration = Duration::from_millis(250);
pub(super) const FADE_OUT: Duration = Duration::from_millis(120);
pub(super) const FADE_IN: Duration = Duration::from_millis(120);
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

/// How a kept place that the eye finds elsewhere moves there: what is drawn, and how opaque.
#[derive(Default)]
pub(super) struct Settle {
    /// A kept place was shown since the place was last forgotten: every move of the anchor's place is glided or faded.
    active: bool,
    /// A kept place shows and no sighting has confirmed it yet.
    provisional: bool,
    /// The place the anchor gave at the last turn.
    last: Option<Rest>,
    /// What was drawn at the last turn.
    drawn: Option<Rest>,
    glide: Option<(Rest, Instant)>,
    fade: Option<(Rest, Instant)>,
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

impl Settle {
    /// A kept place shows from now.
    pub(super) fn seeded(&mut self, rest: Rest) {
        *self = Self { active: true, provisional: true, last: Some(rest), drawn: Some(rest), glide: None, fade: None };
    }

    /// A kept place shows, not yet confirmed by the eye.
    pub(super) fn provisional(&self) -> bool {
        self.provisional
    }

    /// The place to draw at `now` and its opacity, from the anchor's place `rest`. A move of the anchor's place while a kept
    /// place shows is a correction: glided or faded, never a jump. `agrees`: a sighting at this turn agreed with `rest`.
    pub(super) fn draw(&mut self, now: Instant, rest: Option<Rest>, agrees: bool) -> (Option<Rest>, f32) {
        if !self.active {
            self.last = rest;
            self.drawn = rest;
            return (rest, 1.);
        }
        let Some(to) = rest else {
            *self = Self::default();
            return (None, 1.);
        };
        if let Some(from) = self.last.filter(|from| from.same_kind(&to)) {
            let (m, deg) = apart(from.local(), to.local());
            if m > 0.0005 || deg > 0.05 {
                let start = self.drawn.filter(|d| d.same_kind(&to)).unwrap_or(from);
                let (gap, turn) = apart(start.local(), to.local());
                if self.fade.is_some() {
                    // Still fading: it comes in at the newest place.
                } else if gap <= GLIDE_MAX_M && turn <= GLIDE_MAX_DEG {
                    self.glide = Some((start, now));
                } else {
                    self.glide = None;
                    self.fade = Some((start, now));
                }
            }
        } else {
            // Another hand took it: the anchor's own hand-over applies.
            *self = Self::default();
            self.last = Some(to);
            self.drawn = Some(to);
            return (Some(to), 1.);
        }
        self.last = Some(to);
        if agrees && self.glide.is_none() && self.fade.is_none() {
            self.provisional = false;
        }
        let (drawn, alpha) = if let Some((old, start)) = self.fade {
            let t = now.saturating_duration_since(start);
            if t < FADE_OUT {
                (old, 1. - t.as_secs_f32() / FADE_OUT.as_secs_f32())
            } else if t < FADE_OUT + FADE_IN {
                (to, (t - FADE_OUT).as_secs_f32() / FADE_IN.as_secs_f32())
            } else {
                self.fade = None;
                (to, 1.)
            }
        } else if let Some((from, start)) = self.glide {
            let t = now.saturating_duration_since(start).as_secs_f32() / GLIDE.as_secs_f32();
            if t >= 1. {
                self.glide = None;
                (to, 1.)
            } else {
                (from.toward(&to, smooth(t)), 1.)
            }
        } else {
            (to, 1.)
        };
        self.drawn = Some(drawn);
        (Some(drawn), alpha)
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

    #[test]
    fn a_near_correction_glides_a_far_one_fades_and_neither_jumps() {
        let t0 = Instant::now();
        for (gap, fades) in [(0.02, false), (0.15, true)] {
            let mut s = Settle::default();
            s.seeded(Rest::Hand(1, pose(0.0)));
            let mut prev: Option<(Matrix34, f32)> = None;
            let mut max_step = 0f32;
            let mut faded = false;
            for i in 0..60 {
                let now = t0 + Duration::from_millis(11 * i);
                let rest = if i < 10 { pose(0.0) } else { pose(gap) };
                let (drawn, alpha) = s.draw(now, Some(Rest::Hand(1, rest)), i > 40);
                let drawn = *drawn.unwrap().local();
                faded |= alpha < 0.05;
                if let Some((p, a)) = prev {
                    // A move only counts where it is seen in both pictures.
                    if a > 0.05 && alpha > 0.05 { max_step = max_step.max(apart(&p, &drawn).0); }
                }
                prev = Some((drawn, alpha));
            }
            assert_eq!(faded, fades, "gap {gap}");
            assert!(max_step < 0.005, "gap {gap}: a step of {max_step} m in one picture");
            assert_eq!(prev.unwrap().0, pose(gap), "it ends at the seen place");
            assert!(!s.provisional(), "confirmed");
        }
    }

    #[test]
    fn without_a_kept_place_the_anchor_s_place_is_drawn_as_is() {
        let mut s = Settle::default();
        let now = Instant::now();
        assert_eq!(s.draw(now, Some(Rest::Hand(0, pose(0.0))), false), (Some(Rest::Hand(0, pose(0.0))), 1.));
        assert_eq!(s.draw(now, Some(Rest::Hand(0, pose(0.1))), false), (Some(Rest::Hand(0, pose(0.1))), 1.), "main's own correction");
    }
}
