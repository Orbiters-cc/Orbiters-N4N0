//! When the avatar is worn in the headset: from SteamVR's start until the person stands in an instance of VRChat's, and again once VRChat has
//! ended. Decided from what the overlay knows, without a clock but the caller's.
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// It fades away, and in, over this.
pub const FADE: Duration = Duration::from_millis(350);
/// The headset lifted for a moment: what is there stays made, and is let go of after this.
pub const LIFTED_FOR: Duration = Duration::from_secs(60);
/// VRChat has opened a log of its own by then: whichever is read is this run's.
const OLD_FOR: Duration = Duration::from_secs(15);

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
    /// Made and not seen: the headset is off for a moment.
    Kept,
    Shows,
}

#[derive(Debug, Default)]
pub struct When {
    /// This run of VRChat's has had the person in an instance: VRChat's own avatar is theirs until it ends. (Between two worlds it shows its
    /// loading room again; a body that came and went at every door would be in the way.)
    been_in: bool,
    /// The log of the run before: for a moment after VRChat starts, it is still the one that is read, and its person was in an instance.
    old_log: Option<PathBuf>,
    /// Since when this run is there.
    runs: Option<Instant>,
    lifted: Option<Instant>,
    was: bool,
}

impl When {
    pub fn step(&mut self, f: &Facts, now: Instant) -> Say {
        if !f.vrchat && self.old_log.as_deref() != f.log {
            self.old_log = f.log.map(Path::to_path_buf);
        }
        self.runs = f.vrchat.then(|| self.runs.unwrap_or(now));
        // (Not for long: this avatar over VRChat's own would be worse than one that goes too soon.)
        let news = f.log.is_none() || f.log != self.old_log.as_deref() || self.runs.is_some_and(|r| now.saturating_duration_since(r) >= OLD_FOR);
        let arriving = f.arriving && news;
        self.been_in = f.vrchat && (self.been_in || arriving);
        if !f.on || f.avatar.is_none() || self.been_in || f.other_scene {
            (self.was, self.lifted) = (false, None);
            return Say::Nothing;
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
    fn it_is_worn_until_the_person_is_in_an_instance_and_again_after_vrchat() {
        let (mut w, t) = (When::default(), Instant::now());
        let mut step = |f: Facts| w.step(&f, t);
        assert_eq!(step(READY), Say::Shows);
        // VRChat starts and loads.
        assert_eq!(step(Facts { vrchat: true, ..READY }), Say::Shows);
        assert_eq!(step(Facts { vrchat: true, arriving: true, ..READY }), Say::Nothing);
        // From one world to the next: VRChat's own from then on.
        assert_eq!(step(Facts { vrchat: true, ..READY }), Say::Nothing);
        assert_eq!(step(READY), Say::Shows);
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
