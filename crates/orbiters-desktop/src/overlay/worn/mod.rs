//! The avatar worn in SteamVR before VRChat runs, as VRChat wears it: each eye sees its body from inside, without its head, and a mirror
//! has it whole. On unless turned off, and never while another game has the headset.
//!
//! [`when`] decides when it is worn; [`seen`] is what SteamVR tracks, as the body takes it; [`drawn`] is the thread that draws the avatar;
//! [`wardrobe`] has it ready, and those they are likely to change to; [`card`] is the graphics device all of them are drawn on, and stays from
//! SteamVR's start to its end; [`view`] where the pictures belong; [`glass`] is the mirror, and [`kept`] the calibrations of the person's trackers:
//! both outlive the avatar. While none is worn there is none of the rest: no thread, no avatar. The body itself is `orbiters_character::wear`'s.
#[cfg_attr(not(windows), allow(dead_code))]
pub mod face;
pub mod glass;
pub mod kept;
pub mod lining_up;
pub mod seen;
pub mod view;
pub mod when;

#[cfg(windows)]
mod card;
#[cfg(windows)]
pub(in crate::overlay) mod drawn;
#[cfg(windows)]
mod on_card;
#[cfg(windows)]
mod on_time;
#[cfg(windows)]
mod surround;
#[cfg(windows)]
mod since;
#[cfg(windows)]
mod timing;
#[cfg(windows)]
mod wardrobe;

use crate::backend::Ctl;
use crate::overlay::floating::input::HandIn;
use crate::state::Snapshot;
use orbiters_character::wear::{Calibration, HandInput};
use orbiters_openvr as vr;
use std::time::{Duration, Instant};
use when::{Facts, Say, When};

/// The avatars they are likely to change to are made ready once this one has stood for so long: at most so many, the one worn with them.
#[cfg(windows)]
const AHEAD_AFTER: Duration = Duration::from_secs(3);
#[cfg(windows)]
const AHEAD: usize = 4;
/// Made ready as the overlay began, and nobody put it on: it goes again.
#[cfg(windows)]
const FOR_NOBODY: Duration = Duration::from_secs(90);
/// The graphics card was reset: the avatar is back after this; and not again if it happens once more within so long.
#[cfg(windows)]
const AFTER_RESET: Duration = Duration::from_secs(2);
#[cfg(windows)]
const ONCE_IN: Duration = Duration::from_secs(60);
/// Who has the headset's scene is asked this often: another game is not to begin behind the avatar.
const LOOKS_EVERY: Duration = Duration::from_millis(200);
/// Another game has had it for so long: the graphics card's device goes too.
#[cfg(windows)]
const PLAYS_ON: Duration = Duration::from_secs(20);
/// The last of it went this long ago: what the graphics card holds of this process still is said, for the log.
#[cfg(windows)]
const SETTLES: Duration = Duration::from_secs(5);
/// The hands' buttons are read this often: fingers take longer than that to close.
#[cfg(windows)]
const HANDS_EVERY: Duration = Duration::from_millis(25);

/// What of the overlay's turn it reads.
pub struct Cx<'a> {
    pub steamvr: &'a vr::Client,
    pub snap: &'a Snapshot,
    pub backend: &'a Ctl,
    pub actions: &'a super::actions::Actions,
    /// Someone wears the headset.
    pub worn: Option<bool>,
    /// The headset's rate.
    pub hz: Option<f32>,
    /// Something of ours or SteamVR's is open that a laser is for.
    pub covered: bool,
    /// The menus of ours that are up, and SteamVR's own: the mirror is behind them.
    pub menus: &'a [super::floating::space::Quad],
    pub dashboard: bool,
    /// Which trackers the driver has lined up with the headset.
    pub lined: super::space_lines::LinedUp,
}

/// It, for the overlay's loop.
#[derive(Default)]
pub struct WornHost {
    when: When,
    /// Whether a program that is not VRChat has the headset's scene: which one was looked at, and when.
    scene: Option<(u32, bool)>,
    looked: Option<Instant>,
    /// When who tells its face was last asked.
    followed: Option<Instant>,
    /// Since when another game has the scene.
    #[cfg(windows)]
    plays: Option<Instant>,
    /// Something of it was on the graphics card then.
    #[cfg(windows)]
    held: Option<Instant>,
    /// The avatar it is made of, and since when it is wanted.
    avatar: Option<(String, Instant)>,
    /// The person's own face.
    face: face::Person,
    /// It was told that it is worn here, and who tells its face.
    told: (bool, face::FaceFrom),
    glass: glass::Glass,
    /// Read as the first avatar is made.
    calibrations: Option<kept::Calibrations>,
    turned: Option<Instant>,
    #[cfg(windows)]
    drawn: Option<drawn::Drawn>,
    #[cfg(windows)]
    wardrobe: Option<std::sync::Arc<wardrobe::Wardrobe>>,
    /// When the wardrobe was opened, and was told what is wanted last.
    #[cfg(windows)]
    opened: Option<Instant>,
    #[cfg(windows)]
    asked: Option<Instant>,
    /// Since when it stands there, and which ones were worn before, the last first.
    #[cfg(windows)]
    stood: Option<Instant>,
    #[cfg(windows)]
    worn_before: Vec<String>,
    /// When the graphics card was reset under it.
    #[cfg(windows)]
    reset: Option<Instant>,
    /// Those that are fading away.
    #[cfg(windows)]
    going: Vec<drawn::Drawn>,
    /// It could not be made: not again until something is another.
    failed: bool,
    devices_read: Option<Instant>,
    hands_read: Option<Instant>,
}

/// What the wheel menu and the hand's menu ask of it: its mirror, and the trackers' line-up while the game loads (batch 1264, part C).
#[allow(dead_code)]
impl WornHost {
    /// It is worn, seen or about to be: the hands' buttons are read for its fingers.
    pub fn active(&self) -> bool {
        self.avatar.is_some() && !self.failed
    }

    /// It stands on the person now.
    pub fn stands(&self) -> bool {
        #[cfg(windows)]
        return self.drawn.as_ref().is_some_and(|d| d.stands());
        #[cfg(not(windows))]
        false
    }

    /// A mirror before the person, where they look as it opens. It stays theirs until it is closed: with another avatar, and past a round of
    /// VRChat ([`glass`]).
    pub fn mirror(&mut self, open: bool) {
        self.glass.open(open);
    }

    pub fn mirror_open(&self) -> bool {
        self.glass.is_open()
    }

    /// The person begins to line their trackers up: the avatar stands straight under their head until [`Self::finish_calibrating`] takes
    /// the trackers as they are then, or [`Self::cancel_calibrating`] leaves them as they were.
    pub fn start_calibrating(&self) {
        #[cfg(windows)]
        self.calibrate(drawn::Calibrate::Start);
    }

    pub fn finish_calibrating(&self) {
        #[cfg(windows)]
        self.calibrate(drawn::Calibrate::Finish);
    }

    pub fn cancel_calibrating(&self) {
        #[cfg(windows)]
        self.calibrate(drawn::Calibrate::Cancel);
    }

    /// Which trackers are known, and where they are on the body.
    pub fn calibration(&self) -> Calibration {
        #[cfg(windows)]
        return self.drawn.as_ref().map(|d| d.calibration()).unwrap_or_default();
        #[cfg(not(windows))]
        Calibration::default()
    }

    #[cfg(windows)]
    fn calibrate(&self, what: drawn::Calibrate) {
        if let Some(d) = &self.drawn {
            d.ask(|a| a.calibrate = Some(what));
        }
    }
}

impl WornHost {
    /// Once a turn of the overlay's loop.
    pub(in crate::overlay) fn update(&mut self, cx: &Cx, overlay: &vr::Overlay, presenter: &mut super::Presenter, now: Instant) {
        #[cfg(windows)]
        {
            if self.avatar.is_none() && self.opened.is_some_and(|o| now.saturating_duration_since(o) > FOR_NOBODY) {
                self.close_wardrobe();
            }
            // (Which have ended first: what one says as it ends is heard before it goes.)
            let ended: Vec<bool> = self.going.iter().map(|d| d.ended()).collect();
            self.hear();
            let mut ended = ended.into_iter();
            self.going.retain(|_| !ended.next().unwrap_or(false));
        }
        let on = cx.snap.settings.avatar_in_vr && cfg!(windows);
        if !on && self.avatar.is_none() && !self.told.0 {
            self.glass.open(false);
            if !self.glass.idle() {
                self.mirrors(cx, overlay, presenter, false, now);
            }
            #[cfg(windows)]
            {
                self.close_wardrobe();
                self.plays = None;
                self.leaves_the_card(true, now);
            }
            return;
        }
        let due = self.followed.is_none_or(|l| now.saturating_duration_since(l) >= Duration::from_secs(1));
        if due {
            self.followed = Some(now);
        }
        if on && self.looked.is_none_or(|l| now.saturating_duration_since(l) >= LOOKS_EVERY) {
            self.looked = Some(now);
            self.scene = scene(cx, self.scene);
        }
        self.face.follow(cx, due);
        let world = &cx.snap.vrchat.world;
        let news = self.when.hears(cx.snap.vrchat.running, world.log_file.as_deref(), now);
        let facts = Facts {
            on,
            worn: cx.worn == Some(true),
            avatar: wanted(cx.snap, news),
            vrchat: cx.snap.vrchat.running,
            arriving: world.in_world && (world.spawn_started || world.arrived),
            log: world.log_file.as_deref(),
            other_scene: self.scene.is_some_and(|s| s.1),
        };
        let say = self.when.step(&facts, now);
        let avatar = facts.avatar.filter(|_| say != Say::Nothing);
        if self.avatar.as_ref().map(|a| a.0.as_str()) != avatar {
            self.failed = false;
            let had = std::mem::replace(&mut self.avatar, avatar.map(|a| (a.to_string(), now)));
            #[cfg(windows)]
            if let Some((had, _)) = had {
                self.worn_before.retain(|w| *w != had);
                self.worn_before.insert(0, had);
                self.worn_before.truncate(AHEAD);
            }
            #[cfg(not(windows))]
            drop(had);
            self.asks_for_it();
        }
        #[cfg(windows)]
        {
            if when::makes_room(say, &facts) {
                self.close_wardrobe();
            }
            self.plays = facts.other_scene.then(|| self.plays.unwrap_or(now));
            self.leaves_the_card(self.plays.is_some_and(|p| now.saturating_duration_since(p) >= PLAYS_ON), now);
        }
        self.mirrors(cx, overlay, presenter, say == Say::Shows && self.active(), now);
        #[cfg(windows)]
        self.draw(cx, say, now);
        // (Said while the last of it fades still: the window's own comes once this one's memory is free.)
        let here = (self.active() || self.fades(), self.face.from());
        if std::mem::replace(&mut self.told, here) != here {
            cx.backend.avatar_in_vr(here.0, here.1);
        }
    }

    /// With nothing of it left on the graphics card, what this process still has there is said once; and its device goes, if `all` of it is to.
    #[cfg(windows)]
    fn leaves_the_card(&mut self, all: bool, now: Instant) {
        if self.drawn.is_some() || !self.going.is_empty() || self.wardrobe.is_some() {
            self.held = Some(now);
            return;
        }
        if self.held.is_some_and(|h| now.saturating_duration_since(h) < SETTLES) {
            return;
        }
        let Some(card) = card::there() else { return };
        if self.held.take().is_some() {
            log_info!("worn avatar: all of it is gone, {mb} MB of graphics memory are this process's still", mb = drawn::held(&card.adapter) >> 20); // i18n: not shown (the log)
        }
        drop(card);
        if all {
            card::let_go();
        }
    }

    fn fades(&self) -> bool {
        #[cfg(windows)]
        return !self.going.is_empty();
        #[cfg(not(windows))]
        false
    }

    /// What the avatars say of their calibration, those that end too.
    #[cfg(windows)]
    fn hear(&mut self) {
        for news in self.drawn.iter().chain(&self.going).flat_map(|d| d.news()) {
            self.calibrations.get_or_insert_with(calibrations).hear(news);
        }
    }

    /// The mirror's turn, with the hands that may take it.
    fn mirrors(&mut self, cx: &Cx, overlay: &vr::Overlay, presenter: &mut super::Presenter, shown: bool, now: Instant) {
        let dt = self.turned.replace(now).map_or(0.0, |t| now.saturating_duration_since(t).as_secs_f32().min(0.1));
        if self.glass.idle() {
            return;
        }
        let mut poses = [vr::Pose::default(); vr::MAX_DEVICES];
        // (Where the hands are a frame from now: what is made of it is seen no sooner.)
        let ahead = cx.hz.filter(|hz| *hz > 1.0).map_or(0.0, f32::recip);
        cx.steamvr.predicted_poses(vr::Universe::Standing, ahead, &mut poses);
        let at = |d: u32| poses[d as usize].pose_is_valid.then_some(poses[d as usize].device_to_absolute);
        let devices = [vr::ControllerRole::LeftHand, vr::ControllerRole::RightHand].map(|r| cx.steamvr.controller_index(r));
        let (tips, triggers, grabs) = (cx.actions.lasers(cx.steamvr, ahead), cx.actions.triggers(), cx.actions.grabs(cx.steamvr));
        let hands = std::array::from_fn(|h| devices[h].and_then(at).map(|grip| HandIn { grip, tip: tips[h].unwrap_or(grip), trigger: triggers[h], grab: grabs[h] }));
        let sticks = if grabs.contains(&true) || triggers.contains(&true) { cx.actions.sticks(cx.steamvr) } else { None };
        let sticks = sticks.map_or([[0.0; 2]; 2], |p| std::array::from_fn(|h| [p.sticks[h].x, p.sticks[h].y]));
        let calibrates = self.calibration().known == orbiters_character::wear::Known::Calibrating;
        let screen = *orbiters_core::locks::Locked::locked(&super::floating::screen::PLACED);
        #[cfg(windows)]
        let carried = self.drawn.as_ref().is_some_and(|d| d.carries_mirror());
        #[cfg(not(windows))]
        let carried = false;
        let may = glass::May { shown, from_afar: !cx.covered, triggers: !calibrates, menus: cx.menus, least: if cx.dashboard { glass::DASHBOARD_M } else { 0.0 }, screen, carried };
        self.glass.update(overlay, presenter, at(0), hands, devices, sticks, may, dt);
    }

    /// A hand holds the mirror: its stick is the mirror's.
    pub fn mirror_held(&self) -> bool {
        self.glass.held()
    }

    /// Where its glass is, for what has to be before it.
    pub(in crate::overlay) fn mirror_at(&self) -> Option<super::floating::space::Quad> {
        self.glass.face()
    }

    /// The one that draws is told which one is worn now; without any it fades away, and all of them go.
    fn asks_for_it(&mut self) {
        #[cfg(windows)]
        {
            self.asked = None;
            if let (Some(d), Some((avatar, since))) = (self.drawn.as_ref().filter(|d| !d.ended()), &self.avatar) {
                d.ask(|a| (a.avatar, a.since) = (avatar.clone(), Some(*since)));
                return;
            }
        }
        self.let_go();
        #[cfg(windows)]
        if self.avatar.is_none() {
            self.close_wardrobe();
        }
    }

    #[cfg(windows)]
    fn close_wardrobe(&mut self) {
        if let Some(w) = self.wardrobe.take() {
            w.close();
        }
        (self.opened, self.asked, self.stood) = (None, None, None);
    }

    /// Once a second, and with every change: the avatar worn, and those they are likely to put on next.
    #[cfg(windows)]
    fn stocks(&mut self, luid: Option<u64>, snap: &Snapshot, avatar: &str, now: Instant) -> std::sync::Arc<wardrobe::Wardrobe> {
        let wardrobe = self.wardrobe.get_or_insert_with(|| wardrobe::Wardrobe::new(luid)).clone();
        self.opened.get_or_insert(now);
        if self.asked.is_some_and(|a| now.saturating_duration_since(a) < Duration::from_secs(1)) {
            return wardrobe;
        }
        self.asked = Some(now);
        let mut all = vec![avatar];
        if self.stood.is_some_and(|s| now.saturating_duration_since(s) > AHEAD_AFTER) {
            let account = crate::parts::public_avatars::wearer(snap).unwrap_or_default();
            let pins = snap.settings.home.pinned(&account).iter().map(|p| p.id.as_str());
            for id in self.worn_before.iter().map(String::as_str).chain(pins).filter(|id| orbiters_core::contracts::avatar_gun::is_avatar_id(id)) {
                if all.len() < AHEAD && !all.contains(&id) {
                    all.push(id);
                }
            }
        }
        wardrobe.want(&all, |id, stands_in| Box::new(crate::home_character::for_vr(snap, id, stands_in)));
        wardrobe
    }

    /// The one worn fades away, and all it holds goes.
    fn let_go(&mut self) {
        #[cfg(windows)]
        if let Some(d) = self.drawn.take() {
            d.ask(|a| a.end = true);
            self.going.push(d);
        }
    }

    #[cfg(windows)]
    fn draw(&mut self, cx: &Cx, say: Say, now: Instant) {
        let Some((avatar, _)) = self.avatar.clone() else { return };
        if let Some(d) = self.drawn.take_if(|d| d.ended()) {
            // (Why is in the log. One the graphics driver took away is made anew, once: a card that does that again and again is left alone.)
            let once = d.lost_its_card() && self.reset.is_none_or(|r| now.saturating_duration_since(r) > ONCE_IN);
            self.failed = !once;
            if once {
                self.reset = Some(now);
                log_info!("worn avatar: the graphics card was reset; it is made anew"); // i18n: not shown (the log)
            }
            self.going.push(d);
        }
        if self.failed || self.reset.is_some_and(|r| now.saturating_duration_since(r) < AFTER_RESET) {
            return;
        }
        let luid = card(cx.steamvr);
        let stands = self.stands();
        self.stood = stands.then(|| self.stood.unwrap_or(now));
        let wardrobe = self.stocks(luid, cx.snap, &avatar, now);
        if self.drawn.is_none() {
            // (Its overlays are the other's still.)
            if !self.going.is_empty() {
                return;
            }
            let Some(overlays) = cx.steamvr.overlay_source() else { return };
            self.drawn = Some(drawn::Drawn::start(drawn::Start {
                overlays,
                poses: cx.steamvr.head_pose_source(),
                luid,
                avatar,
                wardrobe,
                how: how(),
                recall: self.calibrations.get_or_insert_with(calibrations).all(),
                face: self.face.teller(),
                lined: cx.lined.clone(),
                key: super::KEY.to_string(),
                sight: cx.steamvr.compositor().ok().map(|c| (c.mirror_source(), cx.steamvr.dxgi_adapter_index())),
            }));
            self.devices_read = None;
            if std::env::var_os("ORBITERS_WORN_MIRROR").is_some() && !self.glass.is_open() {
                self.glass.open(true);
            }
        }
        let Some(d) = &self.drawn else { return };
        let read = self.devices_read.is_none_or(|r| now.saturating_duration_since(r) >= Duration::from_secs(1)).then(|| {
            self.devices_read = Some(now);
            (seen::devices(cx.steamvr), headset(cx.steamvr, cx.hz))
        });
        let hands = self.hands_read.is_none_or(|r| now.saturating_duration_since(r) >= HANDS_EVERY).then(|| {
            self.hands_read = Some(now);
            hands(cx)
        });
        let ink = super::orbit::panels::look::bright(super::orbit::panels::look::accent());
        d.ask(|a| {
            a.ink = orbiters_character::glam::Vec3::new(f32::from(ink.r()), f32::from(ink.g()), f32::from(ink.b())) / 255.0;
            // (A game has its own way of showing them, or none: they are not to be in it.)
            a.outlines = !cx.snap.vrchat.running;
            if let Some((devices, headset)) = read {
                (a.devices, a.headset) = (devices, Some(headset));
            }
            if let Some(hands) = hands {
                a.hands = hands;
            }
            a.covered = cx.covered;
            (a.shows, a.mirror, a.clear, a.hung) = (say == Say::Shows, self.glass.at(), self.glass.clear(), self.glass.hung());
        });
    }

    /// The overlay ends soon ([`Self::destroy`]): its threads leave off meanwhile.
    pub fn leaves(&self) {
        #[cfg(windows)]
        for d in self.drawn.iter().chain(&self.going) {
            d.leave();
        }
    }

    /// Now: the overlay ends.
    pub fn destroy(&mut self, overlay: &vr::Overlay) {
        self.glass.let_go(overlay, None);
        #[cfg(windows)]
        {
            self.leaves();
            // One that hangs in the graphics driver does not let its overlays go: they are taken from it, as the next overlay needs their keys.
            let all: Vec<&drawn::Drawn> = self.drawn.iter().chain(&self.going).collect();
            let since = Instant::now();
            while all.iter().any(|d| !d.ended()) && since.elapsed() < LEAVES_IN {
                std::thread::sleep(Duration::from_millis(2));
            }
            if all.iter().any(|d| !d.ended()) {
                for part in drawn::PARTS {
                    super::slots::give_back(overlay, &drawn::overlay_key(super::KEY, part));
                }
            }
            // (What it knows of the calibration last is said as it ends.)
            for d in self.drawn.iter().chain(&self.going) {
                d.stop();
            }
            self.hear();
            self.drawn = None;
            self.going.clear();
            self.close_wardrobe();
            // (SteamVR's next start begins with the last calibration there is.)
            self.calibrations = None;
        }
        self.avatar = None;
    }
}

/// A thread that is told to leave has let its overlays go by then.
#[cfg(windows)]
const LEAVES_IN: Duration = Duration::from_millis(150);

/// The calibrations of before, from their file; a test has none.
#[cfg(windows)]
fn calibrations() -> kept::Calibrations {
    kept::Calibrations::load((!cfg!(test)).then(|| orbiters_core::paths::config_dir().join("vr-calibrations.json")))
}

#[cfg(windows)]
fn card(steamvr: &vr::Client) -> Option<u64> {
    steamvr.dxgi_adapter_index().and_then(super::worlds::interop::luid_of_index)
}

/// What gets ready before SteamVR answers.
/// The card the avatars are drawn on, where the driver took it and nobody draws: for whoever needs another device of the same card.
#[cfg(windows)]
pub(in crate::overlay) fn let_go_of_a_lost_card() {
    card::let_go_if_lost();
}

#[derive(Default)]
pub(in crate::overlay) struct Early {
    /// The last worn avatar's, and the card it is for.
    #[cfg(windows)]
    wardrobe: Option<(Option<u64>, std::sync::Arc<wardrobe::Wardrobe>)>,
}

/// The overlay begins, and knows nothing yet: the graphics card is asked for its device already, which can take seconds, and the avatar worn last is
/// read and put on it. For whoever wears an avatar there and plays nothing.
pub(in crate::overlay) fn before_steamvr() -> Early {
    #[cfg(windows)]
    if orbiters_core::settings::Settings::load().avatar_in_vr && !face::vrchat_runs_for().is_some_and(|t| t > LOADS_FOR) {
        use orbiters_core::avatar_history as history;
        let luid = card_of_last();
        card::ahead(luid);
        // (A developer's file is worn in place of any.)
        if let Some(last) = history::last(&history::record_path()).filter(|_| std::env::var_os("ORBITERS_SHOW_CHARACTER").is_none()) {
            let wardrobe = wardrobe::Wardrobe::new(luid);
            wardrobe.want(&[last.avatar.as_str()], |id, _| Box::new(crate::home_character::for_vr_alone(id, last.user.clone())));
            return Early { wardrobe: Some((luid, wardrobe)) };
        }
    }
    Early::default()
}

/// The overlay is there for this SteamVR (its server's process), since `at`.
pub(in crate::overlay) fn noticed(server: u32, at: std::time::SystemTime) {
    #[cfg(windows)]
    {
        since::began(orbiters_core::start_trace::born_of(server));
        since::mark(since::Mark::Noticed, at);
    }
    #[cfg(not(windows))]
    let _ = (server, at);
}

/// A VRChat that has run no longer than this may have started SteamVR itself, and loads still.
#[cfg(windows)]
const LOADS_FOR: Duration = Duration::from_secs(120);

/// Which graphics card the headset was on last: SteamVR says it only once it answers.
#[cfg(windows)]
fn card_of_last() -> Option<u64> {
    let index = std::fs::read_to_string(card_file()).ok()?.trim().parse().ok()?;
    super::worlds::interop::luid_of_index(index)
}

#[cfg(windows)]
fn card_file() -> std::path::PathBuf {
    orbiters_core::paths::cache_dir().join("headset-card")
}

/// The service has said what there is, and SteamVR which card the headset is on: what got ready early is the avatar's from here on, and it is read
/// while the menus are made where it is another one.
pub(in crate::overlay) fn ahead(steamvr: &vr::Client, snap: &Snapshot, early: Early) -> WornHost {
    #[allow(unused_mut)]
    let mut host = WornHost::default();
    #[cfg(windows)]
    {
        let (luid, now, on) = (card(steamvr), Instant::now(), snap.settings.avatar_in_vr);
        if let Some(index) = steamvr.dxgi_adapter_index().filter(|_| on) {
            let said = index.to_string();
            if std::fs::read_to_string(card_file()).ok().as_deref() != Some(said.as_str()) {
                let _ = orbiters_core::paths::write_cache_file(&card_file(), said.as_bytes());
            }
        }
        if let Some((of, wardrobe)) = early.wardrobe {
            // (What was made on another card is no use to this headset.)
            if on && (luid.is_none() || of == luid) {
                (host.wardrobe, host.opened) = (Some(wardrobe), Some(now));
            } else {
                wardrobe.close();
            }
        }
        let loads = !snap.vrchat.running || !snap.vrchat.world.in_world;
        if let Some(avatar) = wanted(snap, false).filter(|_| on && loads) {
            // (By the wardrobe too, which waits for reading first.)
            card::ahead(luid);
            if let Some(w) = &host.wardrobe {
                w.or_else(avatar, Box::new(crate::home_character::for_vr(snap, avatar, true)));
            }
            host.stocks(luid, snap, avatar, now);
        }
    }
    #[cfg(not(windows))]
    let _ = (steamvr, snap, early);
    host
}

/// The avatar selected, one that can be asked for (or a developer's file). `news`: VRChat's log is of the VRChat that runs. Until it is, and until
/// that has said which avatar it loads, what the game is said to wear is what the last run ended with, however often it was changed since.
fn wanted(snap: &Snapshot, news: bool) -> Option<&str> {
    static FILE: std::sync::OnceLock<Option<std::path::PathBuf>> = std::sync::OnceLock::new();
    if let Some(file) = FILE.get_or_init(|| std::env::var_os("ORBITERS_SHOW_CHARACTER").map(|f| std::path::PathBuf::from(f).with_extension("again"))) {
        // (A file of that name beside it: another avatar is put on, for a trial of the change.)
        return Some(if file.exists() { "file again" } else { "file" }); // i18n: not shown (which file)
    }
    let of_this_run = !snap.vrchat.running || (news && snap.vrchat.world.local_avatar_id.is_some());
    let worn = || if of_this_run { crate::parts::public_avatars::worn_now(snap) } else { crate::parts::public_avatars::selected(snap) };
    // (One just pressed is put on before VRChat has said yes: the one before it waits in the wardrobe.)
    crate::parts::public_avatars::pressed(snap).or_else(worn).filter(|id| orbiters_core::contracts::avatar_gun::is_avatar_id(id))
}

/// Which program has the scene, and whether that is a game of another's. `known`: the last answer.
fn scene(cx: &Cx, known: Option<(u32, bool)>) -> Option<(u32, bool)> {
    when::scene(cx.steamvr.compositor().ok()?.scene_focus_process(), cx.snap.vrchat.pid, known, program)
}

#[cfg(windows)]
pub(in crate::overlay) fn program(pid: u32) -> Option<String> {
    use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
    // SAFETY: a process opened to read its program's name only, closed at once.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buffer = [0u16; 512];
        let mut size = buffer.len() as u32;
        let read = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, windows::core::PWSTR(buffer.as_mut_ptr()), &mut size);
        let _ = windows::Win32::Foundation::CloseHandle(process);
        read.ok()?;
        Some(String::from_utf16_lossy(&buffer[..size as usize]))
    }
}

#[cfg(not(windows))]
pub(in crate::overlay) fn program(_: u32) -> Option<String> {
    None
}

/// The person, as VRChat's own settings have them. Read only.
#[cfg(windows)]
fn how() -> orbiters_character::wear::How {
    use orbiters_character::wear::{How, Lock, Measure};
    let setting = super::orbit::vr::vrchat_setting;
    How {
        height: super::translate::vrchat_player_height().filter(|h| (0.5..2.8).contains(h)),
        measure: if setting("VRC_IK_AVATAR_MEASUREMENT_TYPE_h2850617027") == Some(1) { Measure::Arms } else { Measure::Height },
        lock: if setting("VRC_IK_FBT_SPINE_MODE_h4000002034") == Some(2) { Lock::Both } else { Lock::Head },
    }
}

/// How the headset sees, as its own settings have it now.
#[cfg(windows)]
pub(in crate::overlay) fn headset(steamvr: &vr::Client, hz: Option<f32>) -> drawn::Headset {
    use orbiters_openvr::compositor::Eye;
    let eyes = [Eye::Left, Eye::Right].map(|e| {
        let [l, r, a, b] = steamvr.projection_raw(e);
        view::Eye { at: seen::pose(&steamvr.eye_to_head(e)), sides: [l, r, a.min(b), a.max(b)] }
    });
    let [l, r, ..] = eyes[0].sides;
    let across = steamvr.eye_size()[0] as f32 / (r - l).max(0.5);
    drawn::Headset {
        eyes,
        hz: hz.unwrap_or(90.0),
        photons: steamvr.float_property(0, vr::prop::SECONDS_FROM_VSYNC_TO_PHOTONS).filter(|s| (0.0..0.1).contains(s)).unwrap_or(0.011),
        fine: if across > 1.0 { across.clamp(500.0, when::finest(memory(steamvr))) } else { 900.0 },
    }
}

/// How much memory the headset's graphics card has, asked for once each.
#[cfg(windows)]
fn memory(steamvr: &vr::Client) -> Option<u64> {
    static KNOWN: std::sync::Mutex<Option<(u64, Option<u64>)>> = std::sync::Mutex::new(None);
    let luid = card(steamvr)?;
    let mut known = orbiters_core::locks::Locked::locked(&KNOWN);
    let (_, memory) = known.filter(|k| k.0 == luid).unwrap_or_else(|| (luid, super::worlds::interop::memory_of(luid)));
    *known = Some((luid, memory));
    memory
}

/// What each hand does on its controller: how far the grip and the trigger are pulled, and what the thumb rests on.
#[cfg(windows)]
fn hands(cx: &Cx) -> [HandInput; 2] {
    let (grips, pulls, held, pads) = (cx.actions.grip_pulls(cx.steamvr), cx.actions.shutter_pulls(cx.steamvr), cx.actions.triggers(), cx.actions.pads(cx.steamvr));
    let grabs = cx.actions.grabs(cx.steamvr);
    std::array::from_fn(|h| {
        let trigger = pulls[h].unwrap_or(if held[h] { 1.0 } else { 0.0 });
        HandInput {
            grip: grips[h].unwrap_or(if grabs[h] { 1.0 } else { 0.0 }).clamp(0.0, 1.0),
            trigger: trigger.clamp(0.0, 1.0),
            trigger_touched: trigger > 0.02,
            thumb_touched: pads.is_some_and(|p| p.sticks[h].touch || p.touchpads[h].touch),
            ..HandInput::default()
        }
    })
}
