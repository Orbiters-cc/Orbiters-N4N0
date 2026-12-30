//! The computer's screen closes as a menu does (batch 1291): with the closing effect chosen, or New Year's Day's fireworks ([`closing`]), its
//! buttons with it. The screen is closed the moment it is closed (nothing points at it, its mouse and keys are let go); what plays is a copy of the
//! picture SteamVR was showing, no larger than the eyes make out ([`MOST_PX`]), and the capture ends as the first of the effect's pictures is there.
//!
//! It shows what is on the desktop, so it goes wherever the screen itself would ([`May`]), at once, and is kept out of the same pictures.

use super::{May, Screen, PLACED};
use crate::overlay::closing::{self, Closing, Look, Now};
use crate::overlay::floating::space::{self, Quad};
use crate::overlay::Presenter;
use orbiters_openvr::{self as vr, Matrix34};
use std::time::{Duration, Instant};

/// Over the screen and its buttons (5 and 6), under Orbiters' menus (10 to 16).
const SORT_ORDER: u32 = 7;
/// The copy is this long at most, and no finer than a headset shows an arm's length away (a 5K monitor's own picture is 59 MB, this one 8).
const MOST_PX: u32 = 1920;
const PX_PER_M: f32 = 4000.0;
/// It is this many of the effects' units across, as a page of a menu is: a screen two metres wide burns with larger flames, not with more of them.
/// None is smaller than half a menu's, for one that hangs on a hand.
const ACROSS: f32 = 1000.0;
const LEAST_UNIT_M: f32 = 0.0006;
/// What it needs is kept this long after the screen closed.
const KEPT: Duration = Duration::from_secs(20);

/// How fine a copy of a screen `width_m` wide is, and the effect's unit on it, in metres.
pub(super) fn sizes(width_m: f32) -> (u32, f32) {
    (((width_m * PX_PER_M) as u32).clamp(256, MOST_PX), (width_m / ACROSS).max(LEAST_UNIT_M))
}

/// The screen as it closes.
pub(in crate::overlay) struct Leaves {
    pub parts: Vec<closing::Part>,
    pub given: closing::Given,
    pub quad: Quad,
    /// The hand it hangs on or is held by.
    pub on: Option<(usize, Matrix34)>,
}

pub struct Leaving {
    closing: Closing,
    /// The hand it goes on with, and its parts in that hand's space.
    on: Option<(usize, Vec<Matrix34>)>,
    /// Where the screen was, or would be on its hand now.
    at: Option<Quad>,
    /// Its own overlays are gone: the place is ours to say ([`PLACED`]).
    alone: bool,
    covers: Option<Quad>,
    /// Since when the screen is closed; nothing is held any more.
    closed: Option<Instant>,
    empty: bool,
}

impl Leaving {
    pub fn new(key: &str) -> Self {
        Self { closing: Closing::new(&format!("{key}.computer-screen"), SORT_ORDER), on: None, at: None, alone: false, covers: None, closed: None, empty: true }
    }

    /// An effect shows, or is about to.
    pub fn playing(&self) -> bool {
        self.closing.playing()
    }

    pub(in crate::overlay) fn destroy(&mut self, overlay: &vr::Overlay) {
        self.closing.destroy(overlay);
        self.cover(None);
    }

    fn cover(&mut self, quad: Option<Quad>) {
        if self.covers != quad {
            self.covers = quad;
            *orbiters_core::locks::Locked::locked(&PLACED) = quad;
        }
    }

    /// One turn, after the screen's own ([`Screen::place`]): `hands` the controllers, `may` as the screen's.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::overlay) fn turn(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, steamvr: &vr::Client, mut screen: Option<&mut Screen>, hands: [Option<(u32, Matrix34)>; 2], may: May, look: Option<Look>, now: Instant) {
        if self.playing() {
            if may != May::Show {
                self.stop(overlay, presenter, screen.as_deref_mut());
            } else if let Some((on, (device, grip))) = self.on.as_ref().and_then(|(hand, on)| Some((on, hands[*hand]?))) {
                self.closing.follow(overlay, now, Some((device, grip)), |part| on.get(part).map(|on| space::compose(&grip, on)));
                if let (Some(at), Some(on)) = (self.at.as_mut(), on.first()) {
                    at.transform = space::compose(&grip, on);
                }
            }
        }
        if self.closing.step(overlay, presenter, now) == Now::HideParts {
            if let Some(screen) = screen.as_deref_mut().filter(|s| s.leaving()) {
                screen.went(overlay);
                self.alone = true;
            }
        }
        self.alone &= self.playing();
        self.cover(self.at.filter(|_| self.alone));
        match (screen, look) {
            (Some(screen), look) => {
                self.closed = None;
                if let Some(look) = look.filter(|_| !screen.closing()) {
                    self.empty = false;
                    self.closing.prepare_given(overlay, presenter, steamvr, look);
                }
            }
            (None, _) if !self.empty && now.saturating_duration_since(*self.closed.get_or_insert(now)) > KEPT => {
                self.closing.rest(overlay, presenter);
                self.empty = true;
            }
            _ => {}
        }
    }

    /// What the presses of this turn made of the screen, `was_closing` before them: closed, its effect begins; open again, the effect ends.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::overlay) fn pressed(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, screen: Option<&mut Screen>, was_closing: bool, may: May, look: Option<Look>, now: Instant) {
        let Some(screen) = screen else { return };
        if !screen.closing() {
            if self.playing() {
                self.stop(overlay, presenter, None);
            }
            return;
        }
        if was_closing || may != May::Show {
            return;
        }
        let (Some(look), Some(Leaves { parts, given, quad, on })) = (look, screen.leaves()) else { return };
        let (_, unit) = sizes(quad.width);
        self.on = on.map(|(hand, grip)| (hand, parts.iter().map(|p| space::compose(&space::inverse(&grip), &p.at)).collect()));
        (self.at, self.alone) = (Some(quad), false);
        if self.closing.begin_given(overlay, presenter, &parts, Some(given), unit, look, now) {
            screen.leave();
        }
    }

    /// Ends the effect at once; a screen that waited for its first picture fades as ever.
    fn stop(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, screen: Option<&mut Screen>) {
        self.closing.end(overlay, presenter);
        self.alone = false;
        self.cover(None);
        if let Some(screen) = screen {
            screen.fades();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_screen_is_copied_no_finer_than_it_is_seen_and_burns_as_a_menu_does() {
        assert_eq!(sizes(2.5), (1920, 0.0025));
        assert_eq!(sizes(1.0), (1920, 0.001));
        let (px, unit) = sizes(0.3);
        assert!(px == 1200 && unit == LEAST_UNIT_M, "on a hand: {px} {unit}");
    }

    #[cfg(windows)]
    mod played {
        use super::super::super::{stand_in::ONE_TEST, BENDS};
        use super::*;
        use orbiters_core::locks::*;
        use orbiters_core::settings::{ClosingEffect, VrScreenSettings};
        use orbiters_openvr::stand_in;

        const KEY: &str = "test.leaving";
        const PX: [u32; 2] = [2560, 1440];

        fn pose(x: f32, y: f32, z: f32) -> Matrix34 {
            Matrix34 { m: [[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, y], [0.0, 0.0, 1.0, z]] }
        }

        struct Room<'a> {
            client: &'a vr::Client,
            overlay: vr::Overlay<'a>,
            presenter: Presenter,
            leaving: Leaving,
            screen: Option<Screen>,
            hands: [Option<(u32, Matrix34)>; 2],
            look: Look,
        }

        impl<'a> Room<'a> {
            /// None without a graphics card.
            fn new(client: &'a vr::Client, look: Look) -> Option<Self> {
                let presenter = Presenter::new(client);
                presenter.gpu.as_ref().filter(|g| g.uncopied())?;
                Some(Self { client, overlay: client.overlay().unwrap(), presenter, leaving: Leaving::new(KEY), screen: None, hands: [Some((1, pose(-0.2, 1.1, -0.35))), Some((2, pose(0.2, 1.1, -0.35)))], look })
            }

            /// The screen open, showing a made picture: nothing of the computer it runs on is captured (the headset counts as taken off).
            fn open(&mut self, settings: &VrScreenSettings) {
                let mut screen = Screen::open(&self.overlay, KEY, settings).unwrap();
                screen.lend(&self.overlay, &mut self.presenter, PX);
                self.screen = Some(screen);
                // (Its buttons' picture is on its way for some turns.)
                (0..30).for_each(|_| self.turn(May::Show));
                assert!(self.up("computer-screen") && self.up("computer-screen.bar") && !self.leaving.playing());
            }

            fn turn(&mut self, may: May) {
                std::thread::sleep(Duration::from_millis(5));
                let (now, head) = (Instant::now(), pose(0.0, 1.6, 0.0));
                if let Some(s) = self.screen.as_mut() {
                    s.place(&self.overlay, &mut self.presenter, Some(&head), self.hands, may, false, 0.011, false, now);
                }
                self.leaving.turn(&self.overlay, &mut self.presenter, self.client, self.screen.as_mut(), self.hands, may, Some(self.look), now);
                if let Some(mut gone) = self.screen.take_if(|s| s.gone()) {
                    gone.destroy(&self.overlay, Some(&mut self.presenter));
                }
                if let Some(s) = self.screen.as_mut() {
                    s.paint(&self.overlay, &mut self.presenter, &mut None);
                }
                self.presenter.settle(&self.overlay);
            }

            /// The button on the wrist.
            fn press(&mut self) {
                let was = self.screen.as_ref().unwrap().closing();
                let screen = self.screen.as_mut().unwrap();
                if was { screen.stay() } else { screen.close() }
                self.leaving.pressed(&self.overlay, &mut self.presenter, self.screen.as_mut(), was, May::Show, Some(self.look), Instant::now());
            }

            fn until(&mut self, what: &str, within: f32, mut there: impl FnMut(&mut Self) -> bool) {
                let began = Instant::now();
                while !there(self) {
                    assert!(began.elapsed().as_secs_f32() < within, "{what}");
                    self.turn(May::Show);
                }
            }

            fn up(&self, key: &str) -> bool {
                stand_in::controls().overlays().iter().any(|(k, up, _)| *k == format!("{KEY}.{key}") && *up)
            }

            /// The effect's own overlays that are up, and where.
            fn effect(&self) -> Vec<Option<(Option<u32>, Matrix34)>> {
                let own = format!("{KEY}.computer-screen.closing");
                stand_in::controls().overlays().into_iter().filter(|(k, up, _)| k.starts_with(&own) && *up).map(|(_, _, at)| at).collect()
            }

            fn end(mut self) {
                if let Some(mut s) = self.screen.take() {
                    s.destroy(&self.overlay, None);
                }
                self.leaving.destroy(&self.overlay);
            }
        }

        const FIRE: Look = Look { effect: ClosingEffect::Fire, color: [255, 110, 28], fireworks: false, only: None };

        /// Closed from the wrist, the screen and its buttons stay until the effect's first picture is there and go then, for good; the effect ends by
        /// itself, and its place is kept out of what translation reads meanwhile. (Before, the screen faded: no effect was ever begun.)
        #[test]
        fn a_screen_that_closes_plays_the_effect_with_its_buttons() {
            let _one = ONE_TEST.locked();
            let client = vr::Client::connect_stand_in().unwrap();
            let Some(mut room) = Room::new(&client, FIRE) else { return };
            room.open(&VrScreenSettings { curved: true, bend: 2, ..Default::default() });
            room.press();
            assert!(room.leaving.playing() && room.up("computer-screen") && room.up("computer-screen.bar"), "its own stay until the first picture");
            room.until("the effect never came", 1.0, |r| r.screen.is_none());
            assert_eq!(room.effect().len(), 2, "the screen, and its buttons before it");
            assert!(!room.up("computer-screen") && PLACED.locked().is_some());
            room.until("it never ended", 2.0, |r| !r.leaving.playing());
            assert!(room.effect().is_empty() && PLACED.locked().is_none());
            // Pressed again while the effect plays, it opens at once in its place.
            room.open(&VrScreenSettings::default());
            room.press();
            room.until("the effect never came", 1.0, |r| r.screen.is_none());
            room.screen = Some(Screen::open(&room.overlay, KEY, &VrScreenSettings::default()).unwrap());
            room.leaving.pressed(&room.overlay, &mut room.presenter, room.screen.as_mut(), false, May::Show, Some(FIRE), Instant::now());
            assert!(!room.leaving.playing() && room.effect().is_empty());
            room.end();
        }

        /// It is the desktop's picture: a menu that comes, and a video that begins, end it at once, and before its first picture the screen fades as ever.
        #[test]
        fn what_the_screen_gives_way_to_ends_its_effect() {
            let _one = ONE_TEST.locked();
            let client = vr::Client::connect_stand_in().unwrap();
            let Some(mut room) = Room::new(&client, FIRE) else { return };
            for (may, shown) in [(May::Private, true), (May::GiveWay, true), (May::Private, false)] {
                room.open(&VrScreenSettings::default());
                room.press();
                if shown {
                    room.until("the effect never came", 1.0, |r| r.screen.is_none());
                }
                room.turn(may);
                room.turn(may);
                assert!(!room.leaving.playing() && room.effect().is_empty() && room.screen.is_none(), "{may:?}, shown {shown}");
                assert!(!room.up("computer-screen") && PLACED.locked().is_none());
            }
            room.end();
        }

        /// On a hand the effect goes on with that hand, as SteamVR moves what hangs on a controller.
        #[test]
        fn on_a_hand_the_effect_rides_it() {
            let _one = ONE_TEST.locked();
            let client = vr::Client::connect_stand_in().unwrap();
            let Some(mut room) = Room::new(&client, FIRE) else { return };
            room.open(&VrScreenSettings { hand: Some(orbiters_core::settings::Hand::Left), ..Default::default() });
            room.press();
            room.until("the effect never came", 1.0, |r| r.screen.is_none());
            let on = |r: &Room| r.effect()[0].unwrap();
            room.turn(May::Show);
            let (device, before) = on(&room);
            assert_eq!(device, Some(1));
            room.hands[0] = Some((1, pose(-0.5, 1.4, -0.35)));
            room.turn(May::Show);
            let (device, after) = on(&room);
            assert!(device == Some(1) && space::near(&before, &after, 0.001, 0.001), "it stays where it is on the hand");
            room.end();
        }

        /// New Year's Day: its fireworks are made of the copy, bent as the screen was, and end by themselves.
        #[test]
        fn on_new_year_s_day_it_becomes_fireworks() {
            let _one = ONE_TEST.locked();
            let client = vr::Client::connect_stand_in().unwrap();
            let look = Look { effect: ClosingEffect::None, fireworks: true, ..FIRE };
            let Some(mut room) = Room::new(&client, look) else { return };
            assert!(BENDS[2] > 0.0);
            room.open(&VrScreenSettings { curved: true, bend: 2, ..Default::default() });
            // (They take their time to be made; until then it fades.)
            let began = Instant::now();
            while !room.leaving.closing.fireworks_ready() {
                assert!(began.elapsed() < Duration::from_secs(30), "never ready");
                room.turn(May::Show);
            }
            room.press();
            assert!(room.leaving.playing() && room.up("computer-screen"));
            room.until("the fireworks never came", 1.0, |r| r.screen.is_none());
            assert!(!room.effect().is_empty(), "they took its place after {:?}", began.elapsed());
            room.until("they never end", 4.0, |r| !r.leaving.playing());
            room.end();
        }
    }
}
