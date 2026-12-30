//! Where the person in the headset stands, which says whose menus answer them. In no instance of VRChat's, from the overlay's first turn on, the
//! menus are ours ([`super::orbit::before`]), whether their avatar is worn here, on its way, off, or could not be made: until batch 1295 they waited
//! for it to be drawn, and for 12 to 65 seconds the controller's button did nothing and the watch opened an older menu. The rule is the avatar's own
//! ([`When`]) with nothing of the avatar in it.

use super::home_walk::{scene, Scene};
use super::worn::when::{Facts, Say, When};
use crate::state::Snapshot;
use orbiters_openvr as vr;
use std::time::{Duration, Instant};

/// The program that has the scene is looked at this often.
const LOOKS_EVERY: Duration = Duration::from_millis(200);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Place {
    /// In no instance of VRChat's: SteamVR's home, nothing at all, VRChat starting or loading. The menus are ours.
    Outside,
    /// In an instance, or VRChat is putting them into one or taking them out of it: its menus are there, and ours stand round them.
    #[default]
    VrChat,
    /// Another game has the scene, and its buttons: what is asked of us by itself shows, and nothing else.
    Elsewhere,
}

#[derive(Debug, Default)]
pub struct Outside {
    when: When,
    looked: Option<Instant>,
    looks: Looks,
}

/// Who has the headset's scene.
#[derive(Clone, Copy, Debug, Default)]
struct Looks {
    vrchat: bool,
    other: Option<Scene>,
}

impl Place {
    /// For the log: `asked`, their avatar is to be worn here; `there`, it stands.
    pub fn words(self, asked: bool, there: bool) -> String {
        let place = match self {
            Self::Outside => "ours, the person is in no instance of VRChat's", // i18n: not shown (the log)
            Self::VrChat => "round VRChat's, the person is in an instance or on the way", // i18n: not shown (the log)
            Self::Elsewhere => "only what is asked for, another game has the scene", // i18n: not shown (the log)
        };
        let avatar = match (asked, there) {
            (_, true) => "stands", // i18n: not shown (the log)
            (true, false) => "is on its way", // i18n: not shown (the log)
            _ => "is not worn here, or could not be made", // i18n: not shown (the log)
        };
        format!("{place}; their avatar {avatar}") // i18n: not shown (the log)
    }
}

impl Outside {
    /// Once a turn of the overlay's loop. `worn`: not known, it is.
    pub fn turn(&mut self, steamvr: &vr::Client, snap: &Snapshot, worn: Option<bool>, now: Instant) -> Place {
        if self.looked.is_none_or(|l| now.saturating_duration_since(l) >= LOOKS_EVERY) {
            self.looked = Some(now);
            let pid = steamvr.compositor().map_or(0, |c| c.scene_focus_process());
            self.looks = Looks { vrchat: pid != 0 && (cfg!(target_os = "macos") || Some(pid) == snap.vrchat.pid), other: scene(steamvr, snap, self.looks.other) };
        }
        self.place(snap, worn, now)
    }

    fn place(&mut self, snap: &Snapshot, worn: Option<bool>, now: Instant) -> Place {
        let world = &snap.vrchat.world;
        // VRChat on the computer's screen, its player in an instance there: who has the headset on is not in it.
        let on_the_desk = snap.n4n0.desktop_mode && !self.looks.vrchat;
        let game = self.looks.other.is_some_and(|s| s.game);
        let facts = Facts {
            on: true,
            worn: worn != Some(false),
            avatar: Some("whoever they are"), // i18n: not shown (nobody's)
            vrchat: snap.vrchat.running,
            arriving: !on_the_desk && world.in_world && (world.spawn_started || world.arrived),
            log: world.log_file.as_deref(),
            other_scene: game,
        };
        match self.when.step(&facts, now) {
            Say::Shows => Place::Outside,
            _ if game => Place::Elsewhere,
            _ => Place::VrChat,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap() -> Snapshot {
        let mut snap = Snapshot::new(orbiters_core::settings::Settings::default());
        snap.steamvr.running = true;
        snap
    }

    /// From the first turn on, whatever the avatar worn here does: the log of 2026-12-30 has 12 seconds, then 65, in which nothing was ours.
    #[test]
    fn the_menus_are_ours_from_the_first_turn_whether_an_avatar_is_worn_or_not() {
        for on in [true, false] {
            let mut snap = snap();
            snap.settings.avatar_in_vr = on;
            assert_eq!(Outside::default().place(&snap, None, Instant::now()), Place::Outside, "wear my avatar {on}");
            assert_eq!(Outside::default().place(&snap, Some(true), Instant::now()), Place::Outside);
        }
    }

    #[test]
    fn vrchat_has_its_own_once_it_puts_the_person_into_an_instance() {
        let (mut o, mut snap, t) = (Outside::default(), snap(), Instant::now());
        let mut at = |snap: &Snapshot, s: f32| o.place(snap, Some(true), t + Duration::from_secs_f32(s));
        assert_eq!(at(&snap, 0.0), Place::Outside);
        snap.vrchat.running = true;
        assert_eq!(at(&snap, 1.0), Place::Outside, "it loads");
        (snap.vrchat.world.in_world, snap.vrchat.world.spawn_started) = (true, true);
        assert_eq!(at(&snap, 20.0), Place::VrChat);
        // To another world: the one that is left is VRChat's still for a moment.
        (snap.vrchat.world.in_world, snap.vrchat.world.spawn_started) = (false, false);
        assert_eq!(at(&snap, 60.0), Place::VrChat);
        assert_eq!(at(&snap, 62.0), Place::Outside);
        // It ends: ours at once.
        (snap.vrchat.world.in_world, snap.vrchat.world.arrived) = (true, true);
        assert_eq!(at(&snap, 70.0), Place::VrChat);
        snap.vrchat.running = false;
        assert_eq!(at(&snap, 70.1), Place::Outside);
    }

    #[test]
    fn another_game_keeps_its_button_and_a_vrchat_on_the_desk_takes_none_of_ours() {
        let (t, mut snap) = (Instant::now(), snap());
        let with = |looks: Looks, snap: &Snapshot| Outside { looks, ..Default::default() }.place(snap, Some(true), t);
        let scene = |game| Some(Scene { pid: 7, game, turns: false });
        assert_eq!(with(Looks { vrchat: false, other: scene(true) }, &snap), Place::Elsewhere);
        assert_eq!(with(Looks { vrchat: false, other: scene(false) }, &snap), Place::Outside, "SteamVR's home is no game");
        (snap.vrchat.running, snap.vrchat.world.in_world, snap.vrchat.world.arrived, snap.n4n0.desktop_mode) = (true, true, true, true);
        assert_eq!(with(Looks { vrchat: false, other: scene(false) }, &snap), Place::Outside);
        assert_eq!(with(Looks::default(), &snap), Place::Outside, "with SteamVR's home off");
        // (What the last avatar said of the mode is not believed against the headset's own scene.)
        assert_eq!(with(Looks { vrchat: true, other: None }, &snap), Place::VrChat);
        snap.n4n0.desktop_mode = false;
        assert_eq!(with(Looks::default(), &snap), Place::VrChat);
    }
}
