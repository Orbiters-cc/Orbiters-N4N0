//! "You could say" in N4N0's empty conversation: only what works now, on this avatar, with what is running (batch 1235, Enzo: "in the
//! suggestions, only suggest stuff the user can actually ask in his current setup"). Until then the same four always showed: "Pause the
//! music" with nothing playing, a light an avatar without N4N0 has not.
//!
//! Each suggestion carries what it needs ([`Say::needs`]); one is shown only while all of it is there ([`now`]). A new one is a variant,
//! its words and its needs: the tests hold that none goes without.

use crate::state::Snapshot;
use orbiters_i18n::tr;
use orbiters_ui::icons;

/// A sentence N4N0 can act on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Say {
    PauseMusic,
    PlayMusic,
    Picture,
    LightOn,
    LightOff,
    BackSoon,
    SaveVideo,
    WhoIsOnline,
    WhereYesterday,
    TranslateOn,
    WorldsLike,
    Youtube,
    OpenPictures,
    OpenMicrophones,
}

/// What a sentence needs to work.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Need {
    /// Signed in to Orbiters: the assistant answers.
    SignedIn,
    /// Something plays on this computer; something is paused.
    Playing,
    Paused,
    /// VRChat runs and takes what Orbiters sends it (its OSC is on).
    Vrchat,
    /// VRChat's camera can be used: open already, or VRChat is in a headset, where it is opened.
    Camera,
    /// The avatar worn has N4N0.
    N4n0,
    /// Its light is there, and off; or on.
    LightOff,
    LightOn,
    /// A world's player played a video here.
    WorldVideo,
    /// A VRChat account is connected here.
    VrchatAccount,
    /// Worlds visited before are known.
    Visits,
    /// This computer reads the game's picture, and live translation is off.
    TranslationOff,
}

/// What there is now, each need's answer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Now {
    pub signed_in: bool,
    /// What plays on this computer: playing, or paused.
    pub music: Option<bool>,
    pub vrchat: bool,
    pub camera: bool,
    pub n4n0: bool,
    pub light: Option<bool>,
    pub world_video: bool,
    pub vrchat_account: bool,
    pub visits: bool,
    pub translation_off: bool,
}

impl Now {
    pub fn of(snap: &Snapshot, music: Option<bool>, visits: bool) -> Self {
        let n = &snap.n4n0;
        // Running and answering: a VRChat with its OSC off hears nothing of what N4N0 would do there.
        let vrchat = snap.vrchat.running && snap.osc.receiving && !snap.osc.vrchat_silent;
        Self {
            signed_in: n.signed_as == orbiters_n4n0::status::SignedAs::Member,
            music,
            vrchat,
            camera: snap.camera_open_said == Some(true) || (snap.steamvr.running && !n.desktop_mode),
            n4n0: n.prop_sync.is_some(),
            light: n.light.map(|l| l.on),
            world_video: n.world_video.is_some(),
            vrchat_account: matches!(snap.launcher.source, orbiters_core::launcher::Source::SignedIn { .. }),
            visits,
            translation_off: orbiters_core::here::HERE.reads() && !snap.settings.translate.enabled,
        }
    }

    pub fn has(&self, need: Need) -> bool {
        match need {
            Need::SignedIn => self.signed_in,
            Need::Playing => self.music == Some(true),
            Need::Paused => self.music == Some(false),
            Need::Vrchat => self.vrchat,
            Need::Camera => self.camera,
            Need::N4n0 => self.n4n0,
            Need::LightOff => self.light == Some(false),
            Need::LightOn => self.light == Some(true),
            Need::WorldVideo => self.world_video,
            Need::VrchatAccount => self.vrchat_account,
            Need::Visits => self.visits,
            Need::TranslationOff => self.translation_off,
        }
    }
}

impl Say {
    /// In the order they are offered: what is particular to this moment first, what always works last.
    pub const ALL: [Say; 14] = [
        Say::PauseMusic,
        Say::PlayMusic,
        Say::LightOff,
        Say::Picture,
        Say::LightOn,
        Say::BackSoon,
        Say::SaveVideo,
        Say::WhoIsOnline,
        Say::WhereYesterday,
        Say::TranslateOn,
        Say::WorldsLike,
        Say::Youtube,
        Say::OpenPictures,
        Say::OpenMicrophones,
    ];

    /// What it needs, all of it.
    pub fn needs(self) -> &'static [Need] {
        match self {
            Say::PauseMusic => &[Need::SignedIn, Need::Playing],
            Say::PlayMusic => &[Need::SignedIn, Need::Paused],
            Say::Picture => &[Need::SignedIn, Need::Vrchat, Need::Camera],
            Say::LightOn => &[Need::SignedIn, Need::Vrchat, Need::N4n0, Need::LightOff],
            Say::LightOff => &[Need::SignedIn, Need::Vrchat, Need::N4n0, Need::LightOn],
            // N4N0's panel on the avatar shows it.
            Say::BackSoon => &[Need::SignedIn, Need::Vrchat, Need::N4n0],
            Say::SaveVideo => &[Need::SignedIn, Need::WorldVideo],
            Say::WhoIsOnline => &[Need::SignedIn, Need::VrchatAccount],
            Say::WhereYesterday => &[Need::SignedIn, Need::Visits],
            Say::TranslateOn => &[Need::SignedIn, Need::Vrchat, Need::TranslationOff],
            Say::WorldsLike | Say::Youtube | Say::OpenPictures | Say::OpenMicrophones => &[Need::SignedIn],
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Say::PauseMusic => icons::PAUSE,
            Say::PlayMusic => icons::PLAY,
            Say::Picture => icons::CAMERA,
            Say::LightOn | Say::LightOff => icons::LIGHTBULB,
            Say::BackSoon => icons::CHAT_TEARDROP_TEXT,
            Say::SaveVideo => icons::BOOKMARKS_SIMPLE,
            Say::WhoIsOnline => icons::USERS,
            Say::WhereYesterday => icons::CLOCK,
            Say::TranslateOn => icons::GLOBE,
            Say::WorldsLike => icons::GLOBE_HEMISPHERE_WEST,
            Say::Youtube => icons::YOUTUBE_LOGO,
            Say::OpenPictures => icons::IMAGES,
            Say::OpenMicrophones => icons::MICROPHONE,
        }
    }

    /// Its words, in the language now (the panel's fonts have Japanese: `tr_latin` is for VRChat's own panel).
    pub fn words(self) -> &'static str {
        match self {
            Say::PauseMusic => tr("\u{201c}Pause the music\u{201d}"),
            Say::PlayMusic => tr("\u{201c}Play the music\u{201d}"),
            Say::Picture => tr("\u{201c}Take a picture in five seconds\u{201d}"),
            Say::LightOn => tr("\u{201c}Turn your light on, in blue\u{201d}"),
            Say::LightOff => tr("\u{201c}Turn your light off\u{201d}"),
            Say::BackSoon => tr("\u{201c}Tell people I'll be back soon\u{201d}"),
            Say::SaveVideo => tr("\u{201c}Save the video playing here\u{201d}"),
            Say::WhoIsOnline => tr("\u{201c}Which of my friends are online?\u{201d}"),
            Say::WhereYesterday => tr("\u{201c}Where was I yesterday?\u{201d}"),
            Say::TranslateOn => tr("\u{201c}Turn translation on\u{201d}"),
            Say::WorldsLike => tr("\u{201c}Find a quiet world with rain\u{201d}"),
            Say::Youtube => tr("\u{201c}Find calm music on YouTube\u{201d}"),
            Say::OpenPictures => tr("\u{201c}Open my pictures\u{201d}"),
            Say::OpenMicrophones => tr("\u{201c}Show me my microphones\u{201d}"),
        }
    }
}

/// How many are shown at most.
pub const SHOWN: usize = 4;

/// What can be said now, the most particular first.
pub fn now(there: &Now) -> Vec<Say> {
    Say::ALL.into_iter().filter(|s| s.needs().iter().all(|n| there.has(*n))).take(SHOWN).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> Now {
        Now { signed_in: true, music: Some(true), vrchat: true, camera: true, n4n0: true, light: Some(false), world_video: true, vrchat_account: true, visits: true, translation_off: true }
    }

    fn without(need: Need) -> Now {
        let mut n = all();
        match need {
            Need::SignedIn => n.signed_in = false,
            Need::Playing | Need::Paused => n.music = None,
            Need::Vrchat => n.vrchat = false,
            Need::Camera => n.camera = false,
            Need::N4n0 => n.n4n0 = false,
            Need::LightOff | Need::LightOn => n.light = None,
            Need::WorldVideo => n.world_video = false,
            Need::VrchatAccount => n.vrchat_account = false,
            Need::Visits => n.visits = false,
            Need::TranslationOff => n.translation_off = false,
        }
        n
    }

    /// What works now, however many (not the first four only).
    fn work(there: &Now) -> Vec<Say> {
        Say::ALL.into_iter().filter(|s| s.needs().iter().all(|n| there.has(*n))).collect()
    }

    /// Batch 1235 (row 44): every suggestion says what it needs, and is gone as soon as any of it is.
    #[test]
    fn every_suggestion_declares_what_it_needs_and_goes_without_it() {
        for say in Say::ALL {
            assert!(say.needs().contains(&Need::SignedIn), "{say:?}: the assistant answers a signed-in member only");
            for need in say.needs() {
                assert!(!work(&without(*need)).contains(&say), "{say:?} is offered without {need:?}");
            }
        }
        // Each is there once all of it is: with the music playing or paused, the light on or off.
        let seen: Vec<Say> = [all(), Now { music: Some(false), light: Some(true), ..all() }].iter().flat_map(work).collect();
        for say in Say::ALL {
            assert!(seen.contains(&say), "{say:?} is never offered");
        }
    }

    /// Music playing never offers to play it, nor paused to pause it; a light on is turned off, never on again.
    #[test]
    fn what_is_done_already_is_not_offered() {
        assert!(work(&all()).contains(&Say::PauseMusic) && !work(&all()).contains(&Say::PlayMusic));
        let other = work(&Now { music: Some(false), light: Some(true), ..all() });
        assert!(other.contains(&Say::PlayMusic) && !other.contains(&Say::PauseMusic) && other.contains(&Say::LightOff) && !other.contains(&Say::LightOn));
    }

    /// Signed in with VRChat closed, nothing playing and an avatar without N4N0, there is still something to say, all of it true.
    #[test]
    fn something_true_always_shows() {
        let bare = Now { signed_in: true, ..Now::default() };
        let said = now(&bare);
        assert!(said.len() >= 3, "{said:?}");
        assert!(said.iter().all(|s| s.needs() == [Need::SignedIn]), "{said:?}");
        assert_eq!(now(&all()).len(), SHOWN);
        assert!(now(&Now::default()).is_empty(), "signed out, nothing would be answered");
    }

    /// As the state says it: VRChat with its OSC off is no VRChat for what N4N0 would do there.
    #[test]
    fn the_state_gives_each_answer() {
        let mut snap = Snapshot::new(Default::default());
        assert_eq!(Now::of(&snap, None, false).vrchat, false);
        snap.vrchat.running = true;
        snap.osc.receiving = true;
        assert!(Now::of(&snap, None, false).vrchat);
        snap.osc.vrchat_silent = true;
        assert!(!Now::of(&snap, None, false).vrchat);
        assert!(!Now::of(&snap, None, false).camera, "no headset, and the camera closed");
        snap.camera_open_said = Some(true);
        assert!(Now::of(&snap, Some(true), true).camera);
        assert!(!Now::of(&snap, None, false).n4n0);
        snap.n4n0.prop_sync = Some(1);
        assert!(Now::of(&snap, None, false).n4n0);
    }
}
