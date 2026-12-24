//! The ghost of VRChat's hand Quick Menu (Enzo, 2026-12-23: "invisible hit areas" on its tiles, so that a press that opens the Main Menu is known at once).
//!
//! VRChat says nothing of its menus as they open. This knows where its Quick Menu stands on the hand that holds it, and what lies where on it ([`TILES`]);
//! VRChat's own laser ([`space::vrchat_touch_laser`]) is laid on it when its trigger goes down and when it is let go, and the tile under both is the one VRChat
//! pressed. Nothing here is an overlay: no laser is taken, no click is swallowed, and VRChat does not know of it.
//!
//! It is one voice of several (`docs/orbit-overlays.md`, "What we believe of VRChat's menus"): a press where the Main Menu is the likelier takes ours away on
//! the next turn, and VRChat's log and the looks at the eye's picture say within a second or so whether that was right. It has to earn that, hand by hand:
//! until VRChat's log has borne out one of a hand's presses it only watches, and it goes back to watching when the log says otherwise ([`Ghost::told`]). A
//! controller, a headset or a new VRChat where the measured place is wrong then costs nothing but the second it takes the log to tell.
//!
//! Where the menu stands ([`ON_HAND`]) is measured in the SteamVR sandbox (2026-12-23): VRChat's own menu matched in both eyes' pictures, nine poses over the two
//! hands within 0.3 mm of each other, so it is fixed to the controller. [`super::layout::QM_LEFT`], where Enzo laid our tiles on VRChat's in his headset, lies within
//! 1 cm of that plane and is turned less than 1 degree from it, but it says where our parts go, not where VRChat's tiles are.
//! VRChat has no setting for this menu's size or distance (its registry values read 2026-12-23), and keeps it the same to the person's eyes whatever the
//! avatar's size. VRChat's laser is known on Touch controllers only (Quest, Rift, Quest Pro): on others nothing is told.

use super::{Plane, Saved};
use crate::overlay::floating::space;
use orbiters_openvr::Matrix34;
use std::time::Instant;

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
pub const UNIT_M: f32 = 0.000_962;
/// The plane of [`TILES`] on each controller, left and right, each measured (they mirror each other within 1 cm).
const ON_HAND: [Saved; 2] = [
    [0.970_04, -0.242_77, -0.008_75, 0.199_8, -0.030_89, -0.158_99, 0.986_80, -0.017_4, -0.240_96, -0.956_97, -0.161_72, -0.098_7],
    [0.970_21, 0.242_07, -0.010_00, -0.196_6, 0.048_93, -0.155_37, 0.986_64, -0.024_6, 0.237_28, -0.957_74, -0.162_59, -0.103_3],
];

/// How sure the place of a press is, one standard deviation in units: mostly room for a hand that moves as it presses (the sandbox's own error is a unit or two).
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
    /// A press VRChat's log has not answered yet: which hand's, what it was, when.
    waits: Option<(usize, Press, Instant)>,
    /// Whether the last of each hand's presses the log could judge was what it was taken for.
    borne_out: [bool; 2],
}

impl Default for Ghost {
    fn default() -> Self {
        Self { page: Page::LaunchPad, down: [None; 2], was: [true; 2], waits: None, borne_out: [false; 2] }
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

    /// A press of `hand`'s on the Quick Menu, taken as up: whether it is to be acted on. VRChat's log is waited for either way.
    pub fn decides(&mut self, hand: usize, press: Press, now: Instant) -> bool {
        self.waits = Some((hand, press, now));
        self.borne_out[hand] && press.opens_main_menu()
    }

    /// Each turn: whether VRChat's Main Menu is up by its log, and whether that log would tell (`MenuButtons::log_silent`).
    pub fn told(&mut self, up: bool, tells: bool, now: Instant) {
        let Some((hand, press, at)) = self.waits else { return };
        if up {
            // Beside the tiles it may have been a card, which says nothing against the place.
            if press.opens_main_menu() || press.tile.is_some() {
                self.borne_out[hand] = press.opens_main_menu();
            }
        } else if now.saturating_duration_since(at) < super::buttons::LOG_WOULD_SAY {
            return;
        } else if tells && press.opens_main_menu() {
            self.borne_out[hand] = false;
        }
        self.waits = None;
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

    /// The presses VRChat really got in the sandbox on 2026-12-23: the hand with the menu, its controller's and the pointing one's place and turn (w, x, y, z), the tile
    /// VRChat took it for where its log or its picture says so, and whether its Main Menu came up. The first eight were aimed with a wrong plane, so none hit
    /// the tile it was meant for: what VRChat opened tells the place.
    #[test]
    fn presses_vrchat_got_are_the_tiles_it_opened() {
        type Held = ([f32; 3], [f32; 4]);
        let grip = |(p, [w, x, y, z]): Held| Matrix34 {
            m: [
                [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - w * z), 2.0 * (x * z + w * y), p[0]],
                [2.0 * (x * y + w * z), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - w * x), p[1]],
                [2.0 * (x * z - w * y), 2.0 * (y * z + w * x), 1.0 - 2.0 * (x * x + y * y), p[2]],
            ],
        };
        #[rustfmt::skip]
        let presses: &[(usize, [f32; 3], [f32; 4], [f32; 3], [f32; 4], Option<&str>, bool)] = &[
            (0, [-0.1673, 1.1940, -0.3595], [0.9990, 0.0258, -0.0072, 0.0364], [0.2621, 1.1285, -0.1487], [0.8015, 0.4892, 0.2935, -0.1792], Some("Groups"), true),
            (0, [-0.1712, 1.2235, -0.3645], [0.9902, 0.1225, 0.0203, 0.0639], [0.1929, 1.1034, -0.0733], [0.8017, 0.5570, 0.1780, -0.1236], Some("Groups"), true),
            (0, [-0.1788, 1.1763, -0.3919], [0.9869, 0.1595, -0.0241, 0.0073], [0.2202, 1.0983, -0.1400], [0.8185, 0.5083, 0.2275, -0.1413], None, true),
            (0, [-0.2067, 1.2122, -0.3975], [0.9975, 0.0235, -0.0141, 0.0653], [0.2568, 1.0861, -0.1518], [0.7799, 0.5607, 0.2258, -0.1623], Some("Shop"), true),
            (0, [-0.1801, 1.1606, -0.3621], [0.9998, 0.0026, 0.0212, 0.0052], [0.2154, 1.0576, -0.0777], [0.8480, 0.5158, 0.1040, -0.0632], Some("Shop"), true),
            (0, [-0.1881, 1.2300, -0.3988], [0.9860, 0.1639, -0.0317, 0.0029], [0.2659, 1.0909, -0.1599], [0.7718, 0.5794, 0.2096, -0.1573], Some("Shop"), true),
            (0, [-0.1973, 1.2347, -0.3532], [0.9892, 0.1159, 0.0841, 0.0315], [0.2066, 1.1248, -0.1582], [0.7222, 0.4966, 0.3968, -0.2729], Some("Home"), false),
            (0, [-0.2050, 1.2027, -0.3598], [0.9961, 0.0192, -0.0579, -0.0634], [0.2085, 1.0834, -0.1700], [0.7185, 0.4932, 0.4043, -0.2775], None, false),
            (0, [-0.1673, 1.1940, -0.3595], [0.9990, 0.0258, -0.0072, 0.0364], [0.2621, 1.1285, -0.1487], [0.8447, 0.5006, 0.1628, -0.0965], Some("Avatars"), true),
            (0, [-0.1712, 1.2235, -0.3645], [0.9902, 0.1225, 0.0203, 0.0639], [0.1929, 1.1034, -0.0733], [0.8249, 0.5585, 0.0719, -0.0487], Some("Avatars"), true),
            (0, [-0.1788, 1.1763, -0.3919], [0.9869, 0.1595, -0.0241, 0.0073], [0.2202, 1.0983, -0.1400], [0.8501, 0.5131, 0.1018, -0.0614], None, true),
            (0, [-0.2067, 1.2122, -0.3975], [0.9975, 0.0235, -0.0141, 0.0653], [0.2568, 1.0861, -0.1518], [0.8024, 0.5419, 0.2071, -0.1399], None, true),
            (0, [-0.1673, 1.1940, -0.3595], [0.9990, 0.0258, -0.0072, 0.0364], [0.2621, 1.1285, -0.1487], [0.7685, 0.4350, 0.4083, -0.2311], Some("Social"), true),
            (0, [-0.1712, 1.2235, -0.3645], [0.9902, 0.1225, 0.0203, 0.0639], [0.1929, 1.1034, -0.0733], [0.7904, 0.5142, 0.2791, -0.1815], Some("Social"), true),
            (0, [-0.1788, 1.1763, -0.3919], [0.9869, 0.1595, -0.0241, 0.0073], [0.2202, 1.0983, -0.1400], [0.8013, 0.4542, 0.3388, -0.1921], Some("Social"), true),
            (1, [0.2288, 1.2235, -0.3645], [0.9902, 0.1225, 0.0203, 0.0639], [-0.2871, 1.1034, -0.0733], [0.8031, 0.4246, -0.3696, 0.1954], Some("Avatars"), true),
            (1, [0.2212, 1.1763, -0.3919], [0.9869, 0.1595, -0.0241, 0.0073], [-0.2598, 1.0983, -0.1400], [0.8425, 0.4702, -0.2296, 0.1282], Some("Social"), true),
            (1, [0.1933, 1.2122, -0.3975], [0.9975, 0.0235, -0.0141, 0.0653], [-0.2232, 1.0861, -0.1518], [0.8574, 0.4937, -0.1258, 0.0725], Some("Social"), true),
        ];
        for &(hand, menu, menu_turn, pointer, pointer_turn, tile, main_menu) in presses {
            let laser = space::vrchat_touch_laser(&grip((pointer, pointer_turn)));
            let at = laser_at(&plane(&grip((menu, menu_turn)), hand), &laser).expect("it meets the menu");
            let press = press_at(at, Page::LaunchPad);
            assert_eq!(press.opens_main_menu(), main_menu, "{press:?}");
            if tile.is_some() {
                assert_eq!(press.tile, tile, "{press:?}");
            }
        }
    }

    /// Sandbox, 2026-12-23: of 107 presses taken for the Main Menu, VRChat ignored one, the first of the session with that hand, its laser on Worlds.
    #[test]
    fn it_decides_only_for_a_hand_whose_presses_the_log_bears_out() {
        use std::time::Duration;
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let (worlds, tab, card) = (press_at([0.0, 26.0], Page::LaunchPad), press_at([112.0, 180.0], Page::LaunchPad), press_at([0.0, -120.0], Page::LaunchPad));
        let mut ghost = Ghost::default();
        assert!(!ghost.decides(1, worlds, at(0)), "nothing has borne it out");
        ghost.told(false, true, at(600));
        ghost.told(true, true, at(800));
        assert!(ghost.decides(1, worlds, at(5000)));
        assert!(!ghost.decides(0, worlds, at(6000)), "the other hand has its own to show");
        ghost.told(false, true, at(7600));
        assert!(ghost.decides(1, worlds, at(8000)), "the other hand's miss is not this one's");
        // Ignored by VRChat: it watches again, until the next that comes true.
        ghost.told(false, true, at(9600));
        assert!(!ghost.decides(1, worlds, at(10_000)));
        ghost.told(true, true, at(10_300));
        // A tab opens nothing, and a card may open what it likes.
        assert!(!ghost.decides(1, tab, at(11_000)));
        ghost.told(false, true, at(13_000));
        assert!(!ghost.decides(1, card, at(14_000)));
        ghost.told(true, true, at(14_300));
        assert!(ghost.decides(1, worlds, at(15_000)));
        // Its log cannot tell: that is no word against it.
        ghost.told(false, false, at(17_000));
        assert!(ghost.decides(1, worlds, at(18_000)));
        ghost.told(true, true, at(18_300));
        // The Main Menu came where it saw a tab: the place is wrong.
        ghost.decides(1, tab, at(20_000));
        ghost.told(true, true, at(20_300));
        assert!(!ghost.decides(1, worlds, at(21_000)));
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
