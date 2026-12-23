//! The ghost of VRChat's hand Quick Menu (Enzo, 2026-12-23: "invisible hit areas" on its tiles, so that a press that opens the Main Menu is known at once).
//!
//! VRChat says nothing of its menus as they open. This knows where its Quick Menu stands on the hand that holds it, and what lies where on it ([`TILES`]);
//! VRChat's own laser ([`space::vrchat_touch_laser`]) is laid on it when its trigger goes down and when it is let go, and the tile under both is the one VRChat
//! pressed. Nothing here is an overlay: no laser is taken, no click is swallowed, and VRChat does not know of it.
//!
//! It is one voice of several (`docs/orbit-overlays.md`, "What we believe of VRChat's menus"): a press where the Main Menu is the likelier takes ours away on
//! the next turn, and VRChat's log and the looks at the eye's picture say within a second or so whether that was right.
//!
//! Where the menu stands ([`ON_HAND`]) comes from VRChat's own menu in a picture of the SteamVR sandbox, not from the eye as [`super::layout::QM_LEFT`] does:
//! that one puts our tiles beside VRChat's as Enzo sees them and leaves its depth free, which is what sent a laser one or two tiles wrong (2026-11-13).
//! VRChat has no setting for this menu's size or distance (its registry values read 2026-12-23), and keeps it the same to the person's eyes whatever the
//! avatar's size. VRChat's laser is known on Touch controllers only (Quest, Rift, Quest Pro): on others nothing is told.

use super::{Plane, Saved};
use crate::overlay::floating::space;
use orbiters_openvr::Matrix34;

/// What a press on a part of the Quick Menu does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Does {
    /// Its Main Menu comes up and the Quick Menu goes.
    MainMenu,
    /// It shows this page of the Quick Menu.
    Page(Page),
    /// It stays as it is.
    Stays,
}

/// Its pages, by the row of tabs at its foot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    LaunchPad,
    /// Any other: what lies on them is not in [`TILES`] and is not told.
    Other,
}

/// A part of it: on which page (`None`: on all of them), its left, top, right and foot in the menu's units ([`UNIT_M`]; x from the middle
/// of its panel, y down from the top of the row with Worlds), and what a press on it does.
pub struct Tile {
    pub name: &'static str,
    pub page: Option<Page>,
    pub at: [f32; 4],
    pub does: Does,
}

const fn tile(name: &'static str, page: Option<Page>, at: [f32; 4], does: Does) -> Tile {
    Tile { name, page, at, does }
}
const LAUNCH: Option<Page> = Some(Page::LaunchPad);
/// The Quick Menu, read off a flattened picture of it (the sandbox's left eye, 2026-12-20, `respawn-1-1-1`; its columns of tiles are 100 units apart). Its cards
/// (the carousel, the wing with Explore) open whatever VRChat puts there, so they stay out: what they open, VRChat's log tells.
pub const TILES: [Tile; 26] = [
    tile("Live Now", LAUNCH, [-144.0, 1.0, -56.0, 52.0], Does::MainMenu),
    tile("Worlds", LAUNCH, [-44.0, 1.0, 44.0, 52.0], Does::MainMenu),
    tile("Avatars", LAUNCH, [56.0, 1.0, 144.0, 52.0], Does::MainMenu),
    tile("Social", LAUNCH, [-144.0, 62.0, -56.0, 112.0], Does::MainMenu),
    tile("Groups", LAUNCH, [-44.0, 62.0, 44.0, 112.0], Does::MainMenu),
    tile("Shop", LAUNCH, [56.0, 62.0, 144.0, 112.0], Does::MainMenu),
    tile("the live instances", LAUNCH, [-144.0, -61.0, 58.0, -13.0], Does::MainMenu),
    tile("Explore", LAUNCH, [58.0, -61.0, 144.0, -13.0], Does::MainMenu),
    tile("Home", LAUNCH, [-145.0, 131.0, -78.0, 158.0], Does::Stays),
    tile("Respawn", LAUNCH, [-72.0, 131.0, -5.0, 158.0], Does::Stays),
    tile("Sit / Stand", LAUNCH, [2.0, 131.0, 72.0, 158.0], Does::Stays),
    tile("Safety", LAUNCH, [78.0, 131.0, 145.0, 158.0], Does::Stays),
    tile("the calendar", LAUNCH, [56.0, -191.0, 77.0, -170.0], Does::Stays),
    tile("the messages", LAUNCH, [87.0, -191.0, 109.0, -170.0], Does::Stays),
    tile("the report", LAUNCH, [120.0, -191.0, 139.0, -170.0], Does::Stays),
    tile("the profile", None, [-150.0, -225.0, -88.0, -202.0], Does::Stays),
    tile("the credits", None, [92.0, -222.0, 156.0, -202.0], Does::Stays),
    tile("the Launch Pad's tab", None, [-131.0, 164.0, -94.0, 196.0], Does::Page(Page::LaunchPad)),
    tile("the notifications' tab", None, [-94.0, 164.0, -56.0, 196.0], Does::Page(Page::Other)),
    tile("the Here tab", None, [-56.0, 164.0, -19.0, 196.0], Does::Page(Page::Other)),
    tile("the camera's tab", None, [-19.0, 164.0, 19.0, 196.0], Does::Page(Page::Other)),
    tile("the sound's tab", None, [19.0, 164.0, 56.0, 196.0], Does::Page(Page::Other)),
    tile("the chat's tab", None, [56.0, 164.0, 94.0, 196.0], Does::Page(Page::Other)),
    tile("the settings' tab", None, [94.0, 164.0, 131.0, 196.0], Does::Page(Page::Other)),
    tile("the microphone", None, [-205.0, 164.0, -174.0, 195.0], Does::Stays),
    tile("the safety shield", None, [174.0, 164.0, 205.0, 195.0], Does::Stays),
];

/// Metres to one unit of [`TILES`].
pub const UNIT_M: f32 = 0.000_86;
/// The plane of [`TILES`] on each controller (left, right: its mirror image). From the same picture, taken with the controllers at a known pose: its tilt within
/// a degree or so, its depth from how far along the eye's ray VRChat's laser pressed Respawn there (0.52 m; at 0.536 m it missed), so within 2 cm.
const ON_HAND: [Saved; 2] = [
    [0.969_4, -0.245_6, -0.006_3, 0.200_4, -0.035_3, -0.164_5, 0.985_7, 0.003_7, -0.243_1, -0.955_3, -0.168_1, -0.074_5],
    [0.969_4, 0.245_6, 0.006_3, -0.200_4, 0.035_3, -0.164_5, 0.985_7, 0.003_7, 0.243_1, -0.955_3, -0.168_1, -0.074_5],
];

/// How sure the place of a press is, one standard deviation in units: the sandbox's own error, and room for a hand that moves as it presses.
const SPREAD: f32 = 14.0;
/// Between the trigger's press and its release the laser may wander this far (units): further is a drag, a scroll or a slider, and presses no tile.
const WANDER: f32 = 60.0;
/// The Main Menu is believed from this chance on.
const LIKELY: f32 = 0.5;

/// A press VRChat got, on its Quick Menu.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Press {
    /// Where, in its units.
    pub at: [f32; 2],
    /// The likeliest tile there, if any is likelier than none.
    pub tile: Option<&'static str>,
    /// The chance that it opened the Main Menu.
    pub main_menu: f32,
    /// The page it turned to.
    page: Option<Page>,
}

impl Press {
    pub fn opens_main_menu(&self) -> bool {
        self.main_menu >= LIKELY
    }
}

/// The share of a bell of [`SPREAD`] round `x` that lies between `from` and `to` (its sum by the logistic curve, within 0.01 of the true one).
fn share(x: f32, from: f32, to: f32) -> f32 {
    let below = |edge: f32| 1.0 / (1.0 + (-1.702 * (edge - x) / SPREAD).exp());
    (below(to) - below(from)).max(0.0)
}

/// What a press at `at` was, with the Quick Menu on `page`.
pub fn press_at(at: [f32; 2], page: Page) -> Press {
    let mut press = Press { at, tile: None, main_menu: 0.0, page: None };
    let (mut best, mut inside) = (0.0, 0.0);
    for t in TILES.iter().filter(|t| t.page.is_none_or(|p| p == page)) {
        let chance = share(at[0], t.at[0], t.at[2]) * share(at[1], t.at[1], t.at[3]);
        inside += chance;
        match t.does {
            Does::MainMenu => press.main_menu += chance,
            Does::Page(_) | Does::Stays => {}
        }
        if chance > best {
            (best, press.tile) = (chance, Some(t.name));
            press.page = match t.does {
                Does::Page(p) => Some(p),
                _ => None,
            };
        }
    }
    // The likeliest names it when that is likelier than none; else the small one it is on, if any (an icon of the header is smaller than the error).
    if best < 1.0 - inside {
        let on = |t: &&Tile| t.page.is_none_or(|p| p == page) && (t.at[0]..=t.at[2]).contains(&at[0]) && (t.at[1]..=t.at[3]).contains(&at[1]);
        press.tile = TILES.iter().find(on).map(|t| t.name);
        press.page = None;
    }
    press
}

/// Where VRChat's Quick Menu stands, held by `grip` (0 left, 1 right).
pub fn plane(grip: &Matrix34, hand: usize) -> Plane {
    Plane { frame: space::compose(grip, &super::layout::from_saved(&ON_HAND[hand])), unit: UNIT_M }
}

/// Follows the presses VRChat gets on its Quick Menu.
#[derive(Clone, Copy, Debug)]
pub struct Ghost {
    page: Page,
    down: [Option<[f32; 2]>; 2],
    was: [bool; 2],
}

impl Default for Ghost {
    fn default() -> Self {
        Self { page: Page::LaunchPad, down: [None; 2], was: [true; 2] }
    }
}

impl Ghost {
    /// One turn: each hand's trigger, and where its laser is on the menu, asked only as a trigger goes down or up (`None`: off it, or not known).
    pub fn triggers(&mut self, trigger: [bool; 2], mut aim: impl FnMut(usize) -> Option<[f32; 2]>) {
        for hand in 0..2 {
            if trigger[hand] && !self.was[hand] {
                self.down[hand] = aim(hand);
            }
            self.was[hand] = trigger[hand];
        }
    }

    /// VRChat got a press of `hand`'s, let go now: what it was. The tile is the one it went down on.
    pub fn pressed(&mut self, hand: usize, up: Option<[f32; 2]>) -> Option<Press> {
        let (down, up) = (self.down[hand].take()?, up?);
        if (down[0] - up[0]).hypot(down[1] - up[1]) > WANDER {
            return None;
        }
        let press = press_at([(down[0] + up[0]) / 2.0, (down[1] + up[1]) / 2.0], self.page);
        if let Some(page) = press.page {
            self.page = page;
        }
        Some(press)
    }
}

#[cfg(test)]
mod tests {
    use super::super::layout::laser_at;
    use super::*;

    fn middle(t: &Tile) -> [f32; 2] {
        [(t.at[0] + t.at[2]) / 2.0, (t.at[1] + t.at[3]) / 2.0]
    }

    #[test]
    fn a_press_in_the_middle_of_a_tile_is_that_tile() {
        for (n, t) in TILES.iter().enumerate() {
            let page = t.page.unwrap_or(Page::Other);
            let press = press_at(middle(t), page);
            assert_eq!(press.tile, Some(t.name));
            assert_eq!(press.opens_main_menu(), t.does == Does::MainMenu, "{}: {press:?}", t.name);
            for other in TILES.iter().skip(n + 1).filter(|o| o.page.is_none() || t.page.is_none() || o.page == t.page) {
                let apart = t.at[2] <= other.at[0] || other.at[2] <= t.at[0] || t.at[3] <= other.at[1] || other.at[3] <= t.at[1];
                assert!(apart, "{} lies over {}", t.name, other.name);
            }
        }
    }

    /// Between two tiles that both open the Main Menu it does not matter which was pressed; between one that does and one that does not, only a press well on the
    /// first is believed; beside the menu, and on another page, none is.
    #[test]
    fn what_is_not_sure_opens_nothing() {
        assert!(press_at([50.0, 26.0], Page::LaunchPad).main_menu > 0.35, "between Worlds and Avatars");
        assert!(!press_at([50.0, 130.0], Page::LaunchPad).opens_main_menu(), "at Sit / Stand's top");
        assert!(!press_at([100.0, 150.0], Page::LaunchPad).opens_main_menu(), "Safety");
        assert!(!press_at([300.0, 26.0], Page::LaunchPad).opens_main_menu());
        assert_eq!(press_at([300.0, 26.0], Page::LaunchPad).tile, None);
        for t in TILES.iter().filter(|t| t.does == Does::MainMenu) {
            assert!(!press_at(middle(t), Page::Other).opens_main_menu(), "{} is not on the other pages", t.name);
        }
    }

    /// The whole way, on either hand, wherever the hands are: a laser through a tile's middle presses that tile.
    #[test]
    fn a_laser_through_a_tile_presses_it_on_either_hand() {
        for hand in 0..2 {
            let side = if hand == 0 { -1.0 } else { 1.0 };
            for (yaw, x) in [(0.0f32, 0.25f32), (0.4, 0.15), (-0.5, 0.3)] {
                let (s, c) = yaw.sin_cos();
                let grip = Matrix34 { m: [[c, 0.0, s, side * x], [0.0, 1.0, 0.0, 1.2], [-s, 0.0, c, -0.35]] };
                let menu = plane(&grip, hand);
                let mut ghost = Ghost::default();
                ghost.triggers([false; 2], |_| None);
                for t in TILES.iter().filter(|t| t.page == LAUNCH) {
                    let [mx, my] = middle(t);
                    let target = space::apply(&menu.frame, [mx * UNIT_M, -my * UNIT_M, 0.0]);
                    // From before the menu's face, 40 cm off it and 10 cm to the side.
                    let from = space::apply(&menu.frame, [0.1, -0.05, 0.4]);
                    let back = space::sub(from, target);
                    let len = back.iter().map(|v| v * v).sum::<f32>().sqrt();
                    let z = back.map(|v| v / len);
                    let laser = Matrix34 { m: std::array::from_fn(|i| [0.0, 0.0, z[i], from[i]]) };
                    let at = laser_at(&menu, &laser).expect("it meets the menu");
                    assert!((at[0] - mx).abs() < 0.5 && (at[1] - my).abs() < 0.5, "{}: {at:?}", t.name);
                    let mut trigger = [false; 2];
                    trigger[1 - hand] = true;
                    ghost.triggers(trigger, |_| Some(at));
                    ghost.triggers([false; 2], |_| panic!("asked only as a trigger goes down"));
                    assert_eq!(ghost.pressed(1 - hand, Some(at)).unwrap().tile, Some(t.name));
                }
            }
        }
    }

    #[test]
    fn a_drag_is_no_press_and_a_tab_turns_the_page() {
        let mut ghost = Ghost::default();
        let press = |ghost: &mut Ghost, down: [f32; 2], up: Option<[f32; 2]>| {
            ghost.triggers([false; 2], |_| None);
            ghost.triggers([false, true], |_| Some(down));
            ghost.triggers([false; 2], |_| None);
            ghost.pressed(1, up)
        };
        assert_eq!(press(&mut ghost, [0.0, 26.0], Some([80.0, 26.0])), None, "a drag");
        assert_eq!(press(&mut ghost, [0.0, 26.0], None), None, "let go off the menu");
        assert!(press(&mut ghost, [0.0, 26.0], Some([4.0, 28.0])).unwrap().opens_main_menu());
        assert_eq!(press(&mut ghost, [-75.0, 180.0], Some([-75.0, 180.0])).unwrap().tile, Some("the notifications' tab"));
        assert!(!press(&mut ghost, [0.0, 26.0], Some([0.0, 26.0])).unwrap().opens_main_menu(), "the notifications are there now");
        press(&mut ghost, [-112.0, 180.0], Some([-112.0, 180.0]));
        assert!(press(&mut ghost, [0.0, 26.0], Some([0.0, 26.0])).unwrap().opens_main_menu(), "the Launch Pad again");
    }
}
