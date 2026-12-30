//! When the avatar is worn in the headset: whenever the person does not stand in an instance of VRChat's. From SteamVR's start until the first one
//! puts its players there, while VRChat loads the next one, and once it has ended. Decided from what the overlay knows, without a clock but the
//! caller's.
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// It fades away, and in, over this.
pub const FADE: Duration = Duration::from_millis(350);
/// The headset lifted for a moment: what is there stays made, and is let go of after this.
pub const LIFTED_FOR: Duration = Duration::from_secs(60);
/// VRChat has opened a log of its own by then: whichever is read is this run's.
const OLD_FOR: Duration = Duration::from_secs(15);
/// VRChat says that the person has left an instance, and shows it for this much longer, with its own avatar in it (2 s on 2026-12-29). Ours is made
/// meanwhile.
const LEAVES: Duration = Duration::from_millis(1800);

#[derive(Clone, Copy, Debug, Default)]
pub struct Facts<'a> {
    /// Its switch.
    pub on: bool,
    /// Someone wears the headset.
    pub worn: bool,
    /// The avatar selected, one that can be asked for.
    pub avatar: Option<&'a str>,
    pub vrchat: bool,
    /// VRChat has begun to put players into the instance it joined, or this one is there.
    pub arriving: bool,
    /// The log of VRChat's that says so: each run has one of its own.
    pub log: Option<&'a Path>,
    /// Another program than VRChat has the headset's scene.
    pub other_scene: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Say {
    /// Nothing of it is to be here.
    Nothing,
    /// Made and not seen: the headset is off for a moment, or VRChat shows the instance the person leaves still.
    Kept,
    Shows,
}

#[derive(Debug, Default)]
pub struct When {
    /// The person was in an instance of this run's, and when they left it: until then, and a little longer, VRChat's own avatar is theirs.
    been_in: bool,
    left: Option<Instant>,
    /// The log of the run before: for a moment after VRChat starts, it is still the one that is read, and its person was in an instance.
    old_log: Option<PathBuf>,
    /// Since when this run is there.
    runs: Option<Instant>,
    lifted: Option<Instant>,
    was: bool,
}

impl When {
    /// Whether what VRChat's log says is of the VRChat that runs. Asked before anything of that log is believed, each turn.
    pub fn hears(&mut self, vrchat: bool, log: Option<&Path>, now: Instant) -> bool {
        if !vrchat && self.old_log.as_deref() != log {
            self.old_log = log.map(Path::to_path_buf);
        }
        self.runs = vrchat.then(|| self.runs.unwrap_or(now));
        // (Not for long: this avatar over VRChat's own would be worse than one that goes too soon.)
        log.is_none() || log != self.old_log.as_deref() || self.runs.is_some_and(|r| now.saturating_duration_since(r) >= OLD_FOR)
    }

    pub fn step(&mut self, f: &Facts, now: Instant) -> Say {
        let arriving = self.hears(f.vrchat, f.log, now) && f.arriving && f.vrchat;
        if !f.on || f.avatar.is_none() || arriving || f.other_scene {
            (self.was, self.lifted, self.left) = (false, None, None);
            self.been_in = arriving;
            return Say::Nothing;
        }
        if std::mem::take(&mut self.been_in) && f.vrchat {
            self.left = Some(now);
        }
        // (VRChat that ends is gone at once.)
        self.left = self.left.filter(|l| f.vrchat && now.saturating_duration_since(*l) < LEAVES);
        if f.worn && self.left.is_some() {
            (self.was, self.lifted) = (true, None);
            return Say::Kept;
        }
        if f.worn {
            (self.was, self.lifted) = (true, None);
            return Say::Shows;
        }
        // Never made for a headset that lies on the desk.
        if self.was && now.saturating_duration_since(*self.lifted.get_or_insert(now)) < LIFTED_FOR {
            return Say::Kept;
        }
        self.was = false;
        Say::Nothing
    }
}

/// Nothing of it is wanted now, and will not be in a moment: another game has the headset, or VRChat has the person in an instance. What is ready for
/// it goes at once: the game needs the graphics card's memory.
pub fn makes_room(say: Say, f: &Facts) -> bool {
    say == Say::Nothing && (f.other_scene || f.vrchat && f.arriving)
}

/// Which program has the headset's scene (0: none), and whether that is another's game; none where nobody has it, or VRChat. `known`: the last answer.
/// One whose name cannot be read is a game for all it is known.
pub fn scene(pid: u32, vrchat: Option<u32>, known: Option<(u32, bool)>, name: impl FnOnce(u32) -> Option<String>) -> Option<(u32, bool)> {
    if pid == 0 || Some(pid) == vrchat {
        return None;
    }
    known.filter(|k| k.0 == pid).or_else(|| Some((pid, !name(pid).is_some_and(|p| leaves_room(&p)))))
}

/// How fine its pictures are at most, pixels for a tangent of 1, on a graphics card with so much memory: they are most of what it takes there (1.7 GB
/// before a large mirror on 2026-12-30), and VRChat loads its world beside them. Finer than the first a body of one's own gains nothing.
pub fn finest(memory: Option<u64>) -> f32 {
    const GB: u64 = 1 << 30;
    match memory {
        // (A card says a little less than what is written on its box.)
        Some(m) if m < 7 * GB => 700.0,
        Some(m) if m < 10 * GB => 900.0,
        _ => 1100.0,
    }
}

/// Whether the program of this name leaves the headset free for it: VRChat, and what SteamVR itself shows while no game runs.
pub fn leaves_room(program: &str) -> bool {
    let name = program.rsplit(['\\', '/']).next().unwrap_or(program).to_ascii_lowercase();
    matches!(name.trim_end_matches(".exe"), "vrchat" | "steamtours" | "steamtourscfg" | "vrcompositor" | "vrmonitor" | "vrserver" | "vrdashboard")
}

#[cfg(test)]
mod tests {
    use super::*;

    const READY: Facts = Facts { on: true, worn: true, avatar: Some("avtr_1"), vrchat: false, arriving: false, log: None, other_scene: false };

    #[test]
    fn it_is_worn_while_the_person_is_in_no_instance() {
        let (mut w, t) = (When::default(), Instant::now());
        let mut step = |f: Facts, s: f32| w.step(&f, t + Duration::from_secs_f32(s));
        let (loads, there) = (Facts { vrchat: true, ..READY }, Facts { vrchat: true, arriving: true, ..READY });
        assert_eq!(step(READY, 0.0), Say::Shows);
        // VRChat starts and loads.
        assert_eq!(step(loads, 10.0), Say::Shows);
        assert_eq!(step(there, 20.0), Say::Nothing);
        // From one world to the next: VRChat's own until it has let go of the old one, made meanwhile, then this one while it loads, and gone as
        // the new one puts its players there.
        assert_eq!(step(there, 60.0), Say::Nothing);
        assert_eq!(step(loads, 60.1), Say::Kept);
        assert_eq!(step(loads, 61.0), Say::Kept);
        assert_eq!(step(loads, 62.0), Say::Shows);
        assert_eq!(step(loads, 70.0), Say::Shows);
        assert_eq!(step(there, 71.0), Say::Nothing);
        // VRChat ends: at once.
        assert_eq!(step(READY, 90.0), Say::Shows);
        // N4N0 starts while the person is in an instance.
        let mut late = When::default();
        assert_eq!(late.step(&Facts { vrchat: true, arriving: true, ..READY }, t), Say::Nothing);
    }

    /// VRChat starts again: until its new log is there, the last run's says that the person is in an instance.
    #[test]
    fn the_log_of_the_run_before_says_nothing_of_this_one() {
        let (mut w, t) = (When::default(), Instant::now());
        let (old, new) = (Some(Path::new("output_log_1.txt")), Some(Path::new("output_log_2.txt")));
        assert_eq!(w.step(&Facts { log: old, ..READY }, t), Say::Shows);
        let runs = Facts { vrchat: true, ..READY };
        assert_eq!(w.step(&Facts { arriving: true, log: old, ..runs }, t), Say::Shows);
        // (Nor which avatar they wear.)
        assert!(!w.hears(true, old, t) && w.hears(true, new, t));
        assert_eq!(w.step(&Facts { log: new, ..runs }, t), Say::Shows);
        assert_eq!(w.step(&Facts { arriving: true, log: new, ..runs }, t), Say::Nothing);

        // No other log ever comes: it is this run's after all, and the avatar does not stay over VRChat's own.
        let mut w = When::default();
        assert_eq!(w.step(&Facts { log: old, ..READY }, t), Say::Shows);
        let there = Facts { arriving: true, log: old, ..runs };
        assert_eq!(w.step(&there, t), Say::Shows);
        assert_eq!(w.step(&there, t + OLD_FOR / 2), Say::Shows);
        assert_eq!(w.step(&there, t + OLD_FOR), Say::Nothing);
    }

    #[test]
    fn nothing_of_it_where_it_is_not_wanted() {
        let t = Instant::now();
        for f in [Facts { on: false, ..READY }, Facts { avatar: None, ..READY }, Facts { other_scene: true, ..READY }, Facts { worn: false, ..READY }] {
            assert_eq!(When::default().step(&f, t), Say::Nothing, "{f:?}");
        }
    }

    /// Beat Saber, and whatever else is played by SteamVR: from the turn it has the headset nothing of the avatar is there, nor waits for it on the
    /// graphics card; and it is back in SteamVR's home.
    #[test]
    fn another_game_never_has_it_in_front() {
        let (mut w, t, mut known) = (When::default(), Instant::now(), None);
        let mut names = 0;
        let mut at = |pid: u32, s: f32| {
            known = scene(pid, Some(7), known, |pid| {
                names += 1;
                [(20, "C:\\SteamVR\\tools\\steamvr_environments\\game\\bin\\win64\\steamtours.exe"), (30, "D:\\Games\\Beat Saber\\Beat Saber.exe")].into_iter().find(|n| n.0 == pid).map(|n| n.1.to_string())
            });
            let f = Facts { other_scene: known.is_some_and(|k| k.1), ..READY };
            let say = w.step(&f, t + Duration::from_secs_f32(s));
            (say, makes_room(say, &f))
        };
        assert_eq!(at(20, 0.0), (Say::Shows, false), "SteamVR's home");
        assert_eq!(at(0, 9.0), (Say::Shows, false), "nobody has it");
        for s in 0..20 {
            assert_eq!(at(30, 10.0 + s as f32), (Say::Nothing, true));
        }
        // (One that Windows says nothing of.)
        assert_eq!(at(40, 40.0), (Say::Nothing, true));
        assert_eq!(at(7, 50.0), (Say::Shows, false), "VRChat");
        assert_eq!(at(20, 60.0), (Say::Shows, false));
        assert_eq!(names, 4, "a program is asked for its name once");
        // Theirs in an instance: what is ready goes as well. A headset lifted, or no avatar known yet: it does not.
        let there = Facts { vrchat: true, arriving: true, ..READY };
        assert!(makes_room(Say::Nothing, &there) && !makes_room(Say::Nothing, &Facts { avatar: None, ..READY }) && !makes_room(Say::Kept, &there));
    }

    #[test]
    fn a_smaller_card_has_smaller_pictures() {
        let gb = |g: f64| Some((g * f64::from(1 << 30)) as u64);
        assert_eq!([gb(5.9), gb(7.8), gb(11.8), gb(16.0), None].map(finest), [700.0, 900.0, 1100.0, 1100.0, 1100.0]);
    }

    #[test]
    fn a_headset_lifted_for_a_moment_keeps_it() {
        let (mut w, t) = (When::default(), Instant::now());
        assert_eq!(w.step(&READY, t), Say::Shows);
        let off = Facts { worn: false, ..READY };
        assert_eq!(w.step(&off, t), Say::Kept);
        assert_eq!(w.step(&off, t + Duration::from_secs(30)), Say::Kept);
        assert_eq!(w.step(&READY, t + Duration::from_secs(31)), Say::Shows);
        assert_eq!(w.step(&off, t + Duration::from_secs(32)), Say::Kept);
        assert_eq!(w.step(&off, t + Duration::from_secs(93)), Say::Nothing);
        assert_eq!(w.step(&off, t + Duration::from_secs(94)), Say::Nothing);
    }

    #[test]
    fn what_steamvr_shows_by_itself_is_no_game() {
        for name in ["C:\\Games\\VRChat\\VRChat.exe", "D:\\steamtours.exe", "/usr/bin/vrcompositor"] {
            assert!(leaves_room(name), "{name}");
        }
        assert!(!leaves_room("C:\\Games\\Beat Saber.exe"));
    }
}
