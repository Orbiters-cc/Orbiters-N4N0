//! Where the video of the hand player is seen, said only as far as it is known (batch 1292). A person in VRChat's desktop mode read "On your
//! avatar's screen" under a video that played in the window alone: the avatar's own screen carries a code there, and only the part of Orbiters
//! that runs in a headset lays the video over that code. So each place is told apart, the step that is missing is named, and where Orbiters can
//! do that step the button for it stands beside the words.

use crate::osc_off::{osc_off_of, osc_off_words, OscOff};
use crate::state::{AccountState, Snapshot};
use orbiters_i18n::{mark, tr, tr_n};
use orbiters_n4n0_core::youtube::{self, video_in_address};

/// Play on hand player, where VRChat does not run.
pub const PLAYS_IN_WINDOW: &str = mark("Plays it in Orbiters' window. VRChat is not running.");
/// Play on hand player, in VRChat's desktop mode.
pub const PLAYS_ON_DESKTOP: &str = mark("Plays it in Orbiters' window. On your avatar's screen, only people near you who are in VR with N4N0 see it.");
/// Play on hand player, in VR without SteamVR.
pub const PLAYS_WITHOUT_STEAMVR: &str = mark("Plays it in Orbiters' window. To see it on your avatar's screen in VR, SteamVR has to run.");
/// Play on hand player, in a headset.
pub const PLAYS_IN_VR: &str = mark("Plays it on your avatar's screen, for you and people near you who are in VR with N4N0");
/// Said once it was asked for in a headset: whether it plays is seen there.
pub const OPENING: &str = mark("Opening it on your avatar's screen.");
/// The menus' line for the results, in VRChat's desktop mode.
pub const RESULTS_ON_DESKTOP: &str = mark("Copy a link for the world's player, play it in Orbiters' window, or drop it in the world.");
/// The menus' line beside the results for Play on hand player, in VRChat's desktop mode.
pub const PLAY_ON_DESKTOP: &str = mark("Hand player: plays it in Orbiters' window");

/// Why Play on hand player is greyed while OSC is off: its name, and what to do.
pub const NEEDS_OSC: &str = mark("Hand player: needs OSC");
pub const NEEDS_ORBITERS_OSC: &str = mark("Orbiters cannot reach your avatar: OSC is off in Orbiters' Settings. Turn it on there.");
pub const NEEDS_VRCHAT_OSC: &str = mark("Orbiters cannot reach your avatar. Turn on OSC in VRChat: Action Menu, Options, OSC, Enabled.");

/// Whether what is asked for plays over the avatar's own screen: in VR through SteamVR, on an avatar with the hand player. The part of Orbiters
/// beside SteamVR lays it there; without it nothing would play anywhere.
pub fn in_headset(snap: &Snapshot) -> bool {
    !cfg!(target_os = "macos") && worn_in_vr(snap)
}

fn worn_in_vr(snap: &Snapshot) -> bool {
    snap.vrchat.running && snap.steamvr.running && !snap.n4n0.desktop_mode && snap.n4n0.player
}

/// What the person can do about where it is seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Unity projects, where N4N0 is added to an avatar or updated.
    Projects,
    /// Orbiters' own OSC, in Settings.
    Osc,
    /// The Orbiters account, in Settings: people near watch through Orbiters.
    SignIn,
    /// The avatar's screen shows what this world's video player plays.
    WorldVideo,
    /// The video's link, for the world's video player.
    CopyLink,
    /// The avatar's screen is this video's again.
    OwnVideo,
}

impl Step {
    pub fn label(self) -> &'static str {
        match self {
            Step::Projects => tr("Open Unity projects"),
            Step::Osc => tr("Open the OSC setting"),
            Step::SignIn => tr("Sign in"),
            Step::WorldVideo => tr("Show the world's video there"),
            Step::CopyLink => tr("Copy the video's link"),
            Step::OwnVideo => tr("Share this video again"),
        }
    }

    pub fn says(self) -> &'static str {
        match self {
            Step::Projects => tr("Add N4N0 to your avatar there, or update it, then upload the avatar."),
            Step::Osc => tr("Orbiters reaches your avatar through OSC."),
            Step::SignIn => tr("Sign in to Orbiters so that people around can watch with you."),
            Step::WorldVideo => tr("Your avatar's screen then shows what this world's video player plays. You and everyone near see it, in desktop mode too."),
            Step::CopyLink => tr("Paste it in this world's video player."),
            Step::OwnVideo => tr("People near you who are in VR with N4N0 see this video on your avatar's screen again."),
        }
    }
}

/// Where the video played in the window is seen, and what can be done about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub line: String,
    pub steps: Vec<Step>,
}

impl Place {
    fn only(line: impl Into<String>, steps: &[Step]) -> Self {
        Self { line: line.into(), steps: steps.to_vec() }
    }
}

fn staged_id() -> egui::Id {
    egui::Id::unique("hand-player-place-mac")
}

/// Said as on a Mac, or as on Windows, whatever this computer is (the screenshot review).
pub fn stage(ctx: &egui::Context, mac: bool) {
    ctx.data_mut(|d| d.insert_temp(staged_id(), mac));
}

/// Where `video`, played in Orbiters' window, is seen.
pub fn of(ctx: &egui::Context, snap: &Snapshot, video: &str) -> Place {
    on(snap, video, ctx.data(|d| d.get_temp(staged_id())).unwrap_or(cfg!(target_os = "macos")))
}

fn on(snap: &Snapshot, video: &str, mac: bool) -> Place {
    let n4n0 = &snap.n4n0;
    let running = if mac { snap.launcher.desktop_game.is_some() } else { snap.vrchat.running };
    if !running {
        return Place::only(tr("Plays in this window only: VRChat is not running."), &[]);
    }
    if let Some(off) = osc_off_of(snap) {
        let line = match off {
            OscOff::Vrchat => format!("{} {}", tr("Plays in this window."), tr(NEEDS_VRCHAT_OSC)),
            OscOff::Orbiters => format!("{} {}", tr("Plays in this window."), tr(NEEDS_ORBITERS_OSC)),
            OscOff::VrchatPortTaken(_) => format!("{} {}", tr("Plays in this window only: Orbiters cannot reach your avatar."), osc_off_words(off).1),
        };
        return Place::only(line, if off == OscOff::Orbiters { &[Step::Osc] } else { &[] });
    }
    if n4n0.avatar_id.is_none() || !n4n0.avatar_read {
        return Place::only(tr("Plays in this window only: VRChat has not said yet which avatar you wear."), &[]);
    }
    if n4n0.prop_sync.is_none() {
        return Place::only(tr("Plays in this window only: the avatar you wear does not have N4N0."), &[Step::Projects]);
    }
    if !n4n0.player {
        return Place::only(tr("Plays in this window only: the N4N0 on your avatar is from before the hand player."), &[Step::Projects]);
    }
    if mac {
        return Place::only(tr("Plays in this window only: on a Mac, Orbiters cannot show it on your avatar's screen yet."), &[]);
    }
    let Some(hand) = n4n0.hand.as_ref().filter(|h| h.video == video) else {
        return Place::only(tr("Plays in this window."), &[]);
    };
    if !n4n0.player_open {
        return Place::only(tr("Plays in this window only: your avatar's screen is closed. Open it in VRChat: Action Menu, N4N0, More, Hand player."), &[]);
    }
    if !hand.mine {
        let there = n4n0.world_video.as_ref().is_some_and(|(address, ..)| video_in_address(address).as_deref() == Some(video));
        return if there {
            Place::only(tr("This world's video player plays it. Your avatar's screen shows that player's picture to you and everyone near, in worlds that share it."), &[Step::OwnVideo])
        } else {
            Place::only(tr("Your avatar's screen shows what this world's video player plays, in worlds that share its picture. To see this video there, paste its link in that player."), &[Step::CopyLink, Step::OwnVideo])
        };
    }
    let first = if worn_in_vr(snap) {
        tr("Plays in this window and on your avatar's screen.")
    } else if n4n0.desktop_mode {
        tr("You see the video in this window. In desktop mode, the screen on your avatar shows you a code instead.")
    } else {
        tr("You see the video in this window. On your avatar's screen it shows in VR once SteamVR runs.")
    };
    let people = match (&hand.alone, hand.shared, hand.viewers) {
        (Some(why), ..) => why.clone(),
        (None, true, 0) => tr("People near you who are in VR with N4N0 can watch it there. Nobody does yet.").to_string(),
        (None, true, n) => tr_n("{count} person near you watches it there, in VR.", "{count} people near you watch it there, in VR.", u64::from(n)),
        (None, false, _) => tr("Connecting to Orbiters, so that people near you can watch it.").to_string(),
    };
    let mut place = Place::only(format!("{first} {people}"), if worn_in_vr(snap) { &[] } else { &[Step::WorldVideo] });
    if hand.alone.is_some() && matches!(snap.account.state, AccountState::SignedOut | AccountState::Expired { .. }) {
        place.steps.push(Step::SignIn);
    }
    place
}

/// The link of `video`, for a world's player.
pub fn link(video: &str) -> String {
    youtube::link(video)
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_n4n0::hand::HandStatus;

    const VIDEO: &str = "aqz-KE-bpKQ";

    /// VRChat in desktop mode, an avatar whose N4N0 has the hand player, its screen open on `VIDEO`.
    fn on_desktop() -> Snapshot {
        let mut s = Snapshot::new(orbiters_core::settings::Settings::default());
        s.settings.osc.enabled = true;
        s.vrchat.running = true;
        (s.n4n0.avatar_id, s.n4n0.avatar_read, s.n4n0.prop_sync) = (Some("avtr_x".into()), true, Some(8));
        (s.n4n0.player, s.n4n0.player_open, s.n4n0.desktop_mode) = (true, true, true);
        s.n4n0.hand = Some(HandStatus { video: VIDEO.into(), mine: true, shared: true, viewers: 0, ..Default::default() });
        s
    }

    /// Batch 1292: a person in desktop mode read that it played on their avatar's screen while it played in the window alone.
    #[test]
    fn in_desktop_mode_it_never_says_the_video_is_on_the_avatar_s_screen() {
        let mut s = on_desktop();
        for viewers in [0, 1, 3] {
            s.n4n0.hand.as_mut().unwrap().viewers = viewers;
            let place = on(&s, VIDEO, false);
            assert!(place.line.starts_with("You see the video in this window.") && place.line.contains("a code instead"), "{}", place.line);
            assert_eq!(place.steps, [Step::WorldVideo], "the way that shows a video there in desktop mode");
        }
        assert!(!worn_in_vr(&s));
        s.steamvr.running = true;
        assert!(!worn_in_vr(&s), "SteamVR open beside a desktop VRChat");
        // The world's video chosen: only what is known of it.
        s.n4n0.hand.as_mut().unwrap().mine = false;
        assert_eq!(on(&s, VIDEO, false).steps, [Step::CopyLink, Step::OwnVideo]);
        s.n4n0.world_video = Some((link(VIDEO), None, None));
        assert!(on(&s, VIDEO, false).line.starts_with("This world's video player plays it"));
        assert_eq!(on(&s, VIDEO, false).steps, [Step::OwnVideo]);
    }

    #[test]
    fn a_missing_step_is_named_with_its_button() {
        let ready = on_desktop();
        let with = |change: &dyn Fn(&mut Snapshot)| {
            let mut s = ready.clone();
            change(&mut s);
            on(&s, VIDEO, false)
        };
        assert!(with(&|s| s.vrchat.running = false).line.contains("VRChat is not running"));
        let osc = with(&|s| s.settings.osc.enabled = false);
        assert!(osc.line.contains("Settings") && osc.steps == [Step::Osc], "{osc:?}");
        let silent = with(&|s| s.osc.vrchat_silent = true);
        assert!(silent.line.contains("Turn on OSC in VRChat: Action Menu, Options, OSC") && silent.steps.is_empty(), "VRChat's own switch: said how, no button here can do it");
        assert!(with(&|s| s.n4n0.avatar_read = false).line.contains("which avatar"));
        assert_eq!(with(&|s| s.n4n0.prop_sync = None).steps, [Step::Projects]);
        assert_eq!(with(&|s| s.n4n0.player = false).steps, [Step::Projects]);
        assert!(with(&|s| s.n4n0.player_open = false).line.contains("Action Menu, N4N0, More, Hand player"));
        for change in [&(|s: &mut Snapshot| s.n4n0.prop_sync = None) as &dyn Fn(&mut Snapshot), &|s| s.n4n0.player = false, &|s| s.n4n0.player_open = false] {
            assert!(with(change).line.starts_with("Plays in this window only"), "{}", with(change).line);
        }
    }

    /// In VR the avatar's screen takes it only where the part beside SteamVR is there to lay it: otherwise nothing played at all.
    #[test]
    fn in_vr_it_goes_to_the_avatar_s_screen_only_with_steamvr() {
        let mut s = on_desktop();
        s.n4n0.desktop_mode = false;
        assert!(!worn_in_vr(&s) && on(&s, VIDEO, false).line.contains("SteamVR"));
        s.steamvr.running = true;
        assert!(worn_in_vr(&s));
        assert_eq!(on(&s, VIDEO, false).line, "Plays in this window and on your avatar's screen. People near you who are in VR with N4N0 can watch it there. Nobody does yet.");
        s.n4n0.player = false;
        assert!(!worn_in_vr(&s), "an avatar without the hand player");
    }
}
