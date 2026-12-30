//! Our own menus where VRChat has none (batch 1264, part C): no instance is joined, the avatar worn in SteamVR or not, and VRChat's menu
//! buttons open a wheel and a Quick Menu of ours where the hand knows VRChat's. Which button opens which is [`super::vr::MenuButtons`]',
//! as with VRChat's own; here is what stands on them, what the thumb chooses, and how lining the trackers up begins and ends. Nothing
//! here draws, reads SteamVR or keeps a clock of its own.

use super::panels::Action;
use orbiters_n4n0_core::menu::Target;
use std::time::{Duration, Instant};

/// What there is of the avatar worn, each turn: with none worn, all of it is off, and the menus are there as ever. There is none of it once
/// VRChat has an instance.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Worn {
    /// It is worn, or on its way.
    pub avatar: bool,
    /// Its mirror is open.
    pub mirror: bool,
    /// The person wears trackers, so there is something to line up.
    pub trackers: bool,
    /// It stands straight, waiting for both triggers.
    pub calibrating: bool,
}

impl Worn {
    /// There is an avatar to look at, or a mirror left open to close.
    pub fn mirrors(&self) -> bool {
        self.avatar || self.mirror
    }
}

/// What the menus ask of the avatar worn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    Mirror(bool),
    Calibrate,
    /// Both triggers were pulled: the trackers are taken as they are.
    Done,
    /// The menu button: they stay as they were.
    Leave,
}

/// What stands on our wheel and beside our Quick Menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pick {
    Mirror,
    /// The avatar fitted to the trackers the person wears.
    Calibrate,
    /// What there is to calibrate, to choose from: that, and the two ways of calibrating the trackers' space.
    Trackers,
    VrSettings,
    Options,
    Back,
}

/// The wheel's pages. VRChat has its mirror under Options, and a hand that knows the way there finds ours the same way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    First,
    Options,
}

impl Page {
    /// How many places VRChat's own page has: evenly round the wheel, the first straight up.
    pub fn places(self) -> usize {
        match self {
            Page::First => 6,
            Page::Options => 9,
        }
    }

    /// How wide one place is, in degrees.
    pub fn wide(self) -> f32 {
        360.0 / self.places() as f32
    }

    /// What stands on it, each at its middle in degrees clockwise from straight up: where VRChat has Options, Back and Personal Mirror. The
    /// others lie where VRChat has a thing of its own that means nothing here. With no avatar there is nothing under Options: the VR settings stand there.
    pub fn picks(self, worn: &Worn) -> Vec<(f32, Pick)> {
        let at = |place: usize| place as f32 * self.wide();
        let all = match self {
            Page::First => [(at(0), if worn.trackers || worn.mirrors() { Pick::Options } else { Pick::VrSettings }), (at(2), Pick::Calibrate), (at(4), Pick::Mirror)],
            Page::Options => [(at(0), Pick::Back), (at(3), Pick::Calibrate), (at(7), Pick::Mirror)],
        };
        let there = |pick: Pick| match pick {
            Pick::Calibrate => worn.trackers,
            Pick::Mirror => worn.mirrors(),
            _ => true,
        };
        all.into_iter().filter(|(_, p)| there(*p)).collect()
    }
}

/// What the panels show of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    pub worn: Worn,
    pub page: Page,
    /// What the thumb is on.
    pub lit: Option<Pick>,
    /// The row under the page is there: our own Quick Menu, and not the wheel.
    pub row: bool,
    /// The trackers' space can be calibrated here, so there is something to choose.
    pub ways: bool,
}

impl Shown {
    /// What stands in the row under the page, on every page of it.
    pub fn row(&self) -> Vec<Pick> {
        let trackers = self.worn.trackers.then_some(if self.ways { Pick::Trackers } else { Pick::Calibrate });
        [self.worn.mirrors().then_some(Pick::Mirror), trackers, Some(Pick::VrSettings)].into_iter().flatten().collect()
    }
}

/// The thumb is on the wheel's middle until the stick goes this far.
const MIDDLE: f32 = 0.35;
/// A flick goes at least this far, is back in the middle within this long, and chooses what it went to.
const FLICKED: f32 = 0.8;
const FLICK: Duration = Duration::from_millis(280);

/// What the stick (x right, y up) is on: the nearest thing within one place of it, so that the empty places beside something help find it.
pub fn under_the_thumb(page: Page, worn: &Worn, [x, y]: [f32; 2]) -> Option<Pick> {
    if x.hypot(y) < MIDDLE {
        return None;
    }
    let angle = x.atan2(y).to_degrees();
    let off = |at: f32| ((angle - at + 540.0).rem_euclid(360.0) - 180.0).abs();
    page.picks(worn).into_iter().map(|(at, p)| (off(at), p)).filter(|(o, _)| *o <= page.wide()).min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, p)| p)
}

/// The wheel held open by a hand: its page, and what its thumb and its trigger choose.
#[derive(Clone, Copy, Debug, Default)]
pub struct Wheel {
    pub page: Page,
    pub lit: Option<Pick>,
    trigger: bool,
    /// The stick left the middle then, and what it was on where it went furthest.
    out: Option<(Instant, f32, Option<Pick>)>,
    /// Something was chosen with the stick out: the page under it is another one now, and the thumb comes back first.
    wait: bool,
}

impl Wheel {
    /// Opened by a hand whose trigger may be held already: that pull chooses nothing.
    pub fn opened(trigger: bool) -> Self {
        Self { trigger, wait: true, ..Self::default() }
    }

    /// A turn: where the thumb has the stick and whether that hand's trigger is pulled. `flick`: VRChat's own setting that a flick chooses.
    /// What was chosen, if anything was.
    pub fn step(&mut self, worn: &Worn, stick: [f32; 2], trigger: bool, flick: bool, now: Instant) -> Option<Pick> {
        let far = stick[0].hypot(stick[1]);
        let pulled = !std::mem::replace(&mut self.trigger, trigger) && trigger;
        if self.wait {
            self.wait = far >= MIDDLE;
            self.lit = None;
            self.out = None;
            return None;
        }
        self.lit = under_the_thumb(self.page, worn, stick);
        let mut chosen = self.lit.filter(|_| pulled);
        if far >= MIDDLE {
            let out = self.out.get_or_insert((now, far, self.lit));
            if far >= out.1 {
                (out.1, out.2) = (far, self.lit);
            }
        } else if let Some((since, furthest, on)) = self.out.take() {
            if flick && furthest >= FLICKED && now.saturating_duration_since(since) <= FLICK {
                chosen = on;
            }
        }
        if let Some(pick) = chosen {
            // Another page lies under a thumb still out: it comes back first. The rest can be chosen again where it is, by a pull.
            self.wait = far >= MIDDLE && matches!(pick, Pick::Options | Pick::Back);
            self.out = (far >= MIDDLE).then_some((now, f32::INFINITY, None));
        }
        self.chose(chosen)
    }

    /// Chosen by the thumb or by the other hand's laser: the pages turn here, the rest is the caller's.
    pub fn chose(&mut self, pick: Option<Pick>) -> Option<Pick> {
        match pick {
            Some(Pick::Options) => (self.page, self.lit) = (Page::Options, None),
            Some(Pick::Back) => (self.page, self.lit) = (Page::First, None),
            _ => {}
        }
        pick
    }
}

/// The person lines their trackers up. Its mirror opens with it when it was closed, and closes again after.
#[derive(Clone, Copy, Debug)]
pub struct LiningUp {
    mirror_was: bool,
    /// Both triggers have been let go since it began: the next pull is meant.
    armed: bool,
    buttons: [bool; 2],
    /// The avatar stood straight for it.
    stood: bool,
}

impl LiningUp {
    pub fn begin(worn: &Worn, buttons: [bool; 2]) -> (Self, Vec<Ask>) {
        let asks = if worn.mirror { vec![Ask::Calibrate] } else { vec![Ask::Calibrate, Ask::Mirror(true)] };
        (Self { mirror_was: worn.mirror, armed: false, buttons, stood: false }, asks)
    }

    /// A turn, with both hands' triggers and menu buttons, and whether the avatar stands straight for it. `None` while it goes on.
    pub fn step(&mut self, triggers: [bool; 2], buttons: [bool; 2], stands: bool) -> Option<Vec<Ask>> {
        self.armed |= triggers == [false; 2];
        let left = (0..2).any(|h| buttons[h] && !self.buttons[h]);
        self.buttons = buttons;
        self.stood |= stands;
        // (The body takes the same two triggers by itself, and may have them first.)
        let end = if self.armed && triggers == [true; 2] || self.stood && !stands {
            Ask::Done
        } else if left {
            Ask::Leave
        } else {
            return None;
        };
        Some(self.ends(end))
    }

    /// It ends where the person cannot see it any more: the trackers stay as they were.
    pub fn leave(self) -> Vec<Ask> {
        self.ends(Ask::Leave)
    }

    fn ends(&self, end: Ask) -> Vec<Ask> {
        if self.mirror_was { vec![end] } else { vec![end, Ask::Mirror(false)] }
    }
}

/// What does nothing without VRChat: not there. (Translation reads what VRChat's scene shows. YouTube finds a video and copies its link, and Instances
/// sends VRChat's own invite, which waits there: those are real before it. Fast walk's side tile is the mirror's meanwhile, or Public Avatars' with no avatar
/// worn.)
pub fn needs_vrchat(action: Action) -> bool {
    matches!(
        action,
        Action::FastWalk
            | Action::Picture(_)
            | Action::Record
            | Action::AvatarGun
            | Action::Translate
            | Action::Page(Target::WorldFeedback | Target::States | Target::Light)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: Worn = Worn { avatar: true, mirror: false, trackers: true, calibrating: false };
    const NO_TRACKERS: Worn = Worn { trackers: false, ..ALL };

    fn at(degrees: f32, far: f32) -> [f32; 2] {
        let (s, c) = degrees.to_radians().sin_cos();
        [s * far, c * far]
    }

    #[test]
    fn the_thumb_finds_what_stands_where_vrchat_has_it() {
        for (page, degrees, want) in [
            (Page::First, 0.0, Some(Pick::Options)),
            (Page::First, 120.0, Some(Pick::Calibrate)),
            (Page::First, 240.0, Some(Pick::Mirror)),
            (Page::Options, 0.0, Some(Pick::Back)),
            // VRChat's Personal Mirror: the eighth of its nine.
            (Page::Options, 280.0, Some(Pick::Mirror)),
            (Page::Options, 299.0, Some(Pick::Mirror)),
            (Page::Options, 120.0, Some(Pick::Calibrate)),
            (Page::Options, 200.0, None),
        ] {
            assert_eq!(under_the_thumb(page, &ALL, at(degrees, 1.0)), want, "{page:?} at {degrees}");
        }
        assert_eq!(under_the_thumb(Page::First, &ALL, at(240.0, 0.2)), None, "a thumb at rest is on nothing");
        assert_eq!(under_the_thumb(Page::First, &NO_TRACKERS, at(120.0, 1.0)), None, "nothing to line up, nothing there");
    }

    #[test]
    fn the_row_has_the_vr_settings_last_and_a_choice_only_where_there_is_one() {
        let row = |worn, ways| Shown { worn, ways, row: true, ..Shown::default() }.row();
        assert_eq!(row(ALL, true), [Pick::Mirror, Pick::Trackers, Pick::VrSettings]);
        assert_eq!(row(ALL, false), [Pick::Mirror, Pick::Calibrate, Pick::VrSettings]);
        assert_eq!(row(NO_TRACKERS, true), [Pick::Mirror, Pick::VrSettings]);
        assert_eq!(row(Worn::default(), true), [Pick::VrSettings]);
    }

    /// With no avatar worn the wheel has what there is without one, never a page with nothing in it, and a mirror left open can be closed.
    #[test]
    fn with_no_avatar_the_wheel_has_the_vr_settings_where_options_was() {
        let none = Worn::default();
        assert_eq!(Page::First.picks(&none), [(0.0, Pick::VrSettings)]);
        assert_eq!(under_the_thumb(Page::First, &none, at(0.0, 1.0)), Some(Pick::VrSettings));
        assert_eq!(under_the_thumb(Page::First, &none, at(240.0, 1.0)), None);
        let left_open = Worn { mirror: true, ..none };
        assert_eq!(under_the_thumb(Page::First, &left_open, at(240.0, 1.0)), Some(Pick::Mirror));
        assert!(Page::Options.picks(&left_open).iter().any(|(_, p)| *p == Pick::Mirror));
    }

    #[test]
    fn the_trigger_chooses_and_the_wheel_stays() {
        let now = Instant::now();
        let mut wheel = Wheel::opened(true);
        assert_eq!(wheel.step(&ALL, [0.0; 2], true, false, now), None, "a pull from before is none of the wheel's");
        wheel.step(&ALL, at(240.0, 1.0), false, false, now);
        assert_eq!(wheel.lit, Some(Pick::Mirror));
        assert_eq!(wheel.step(&ALL, at(240.0, 1.0), true, false, now), Some(Pick::Mirror));
        assert_eq!(wheel.step(&ALL, at(240.0, 1.0), true, false, now), None, "once a pull");
        // Again where it is: on, and off.
        wheel.step(&ALL, at(240.0, 1.0), false, false, now);
        assert_eq!(wheel.step(&ALL, at(240.0, 1.0), true, true, now), Some(Pick::Mirror));
        assert_eq!(wheel.step(&ALL, [0.0; 2], false, true, now), None, "the thumb going back after a pull is no flick");
    }

    #[test]
    fn the_way_to_vrchats_mirror_leads_to_ours() {
        let now = Instant::now();
        let mut wheel = Wheel::opened(false);
        wheel.step(&ALL, [0.0; 2], false, false, now);
        wheel.step(&ALL, at(0.0, 1.0), false, false, now);
        assert_eq!(wheel.step(&ALL, at(0.0, 1.0), true, false, now), Some(Pick::Options));
        assert_eq!(wheel.page, Page::Options);
        wheel.step(&ALL, at(0.0, 1.0), false, false, now);
        assert_eq!(wheel.lit, None, "Back lies under a thumb still up: it comes back first");
        wheel.step(&ALL, [0.0; 2], false, false, now);
        wheel.step(&ALL, at(280.0, 1.0), false, false, now);
        assert_eq!(wheel.step(&ALL, at(280.0, 1.0), true, false, now), Some(Pick::Mirror));
        assert_eq!(wheel.page, Page::Options, "the wheel stays where it is");
    }

    #[test]
    fn a_flick_chooses_only_where_vrchat_takes_one() {
        for (flick, slow, want) in [(true, false, Some(Pick::Mirror)), (false, false, None), (true, true, None)] {
            let start = Instant::now();
            let mut wheel = Wheel::opened(false);
            wheel.step(&ALL, [0.0; 2], false, flick, start);
            wheel.step(&ALL, at(240.0, 0.6), false, flick, start);
            wheel.step(&ALL, at(240.0, 1.0), false, flick, start + Duration::from_millis(60));
            wheel.step(&ALL, at(230.0, 0.5), false, flick, start + Duration::from_millis(90));
            let back = start + Duration::from_millis(if slow { 900 } else { 120 });
            assert_eq!(wheel.step(&ALL, [0.0; 2], false, flick, back), want, "flick {flick} slow {slow}");
        }
    }

    #[test]
    fn both_triggers_end_lining_up_and_the_mirror_goes_as_it_came() {
        let (mut line, asks) = LiningUp::begin(&ALL, [false; 2]);
        assert_eq!(asks, [Ask::Calibrate, Ask::Mirror(true)]);
        assert_eq!(line.step([true, false], [false; 2], false), None, "the pull that chose it");
        assert_eq!(line.step([true, true], [false; 2], false), None, "neither was let go yet");
        assert_eq!(line.step([false; 2], [false; 2], false), None);
        assert_eq!(line.step([true, false], [false; 2], false), None, "one is not both");
        assert_eq!(line.step([true, true], [false; 2], false), Some(vec![Ask::Done, Ask::Mirror(false)]));
        let (mut line, asks) = LiningUp::begin(&Worn { mirror: true, ..ALL }, [false; 2]);
        assert_eq!(asks, [Ask::Calibrate]);
        line.step([false; 2], [false; 2], false);
        assert_eq!(line.step([true, true], [false; 2], false), Some(vec![Ask::Done]), "a mirror that was open stays");
        let (mut line, _) = LiningUp::begin(&ALL, [false; 2]);
        assert_eq!(line.step([false; 2], [false; 2], true), None);
        assert_eq!(line.step([false; 2], [false; 2], false), Some(vec![Ask::Done, Ask::Mirror(false)]), "the body has taken them already");
    }

    #[test]
    fn the_menu_button_leaves_the_trackers_as_they_were() {
        let (mut line, _) = LiningUp::begin(&ALL, [true, false]);
        assert_eq!(line.step([false; 2], [true, false], false), None, "held from before");
        assert_eq!(line.step([false; 2], [false; 2], false), None);
        assert_eq!(line.step([false; 2], [false, true], false), Some(vec![Ask::Leave, Ask::Mirror(false)]));
    }
}
