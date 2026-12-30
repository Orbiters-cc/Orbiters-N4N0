//! Where N4N0 shows over VRChat (batch 1304): round VRChat's wheel, round its Quick Menu, on a wrist. Any of them, or none: each is a setting there
//! always was (`OrbitSettings::wheel` with its hands, `OrbitSettings::quick_menu`, `FloatingSettings::watch`). Their names, their drawings, and what is
//! left to open N4N0's menu with. The window's Settings and the VR settings in the headset both draw from here, each in its own layout.

use egui::{pos2, vec2, Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2};
use orbiters_core::here::HERE;
use orbiters_core::settings::Settings;
use orbiters_i18n::{mark, tr};

pub use crate::vr_space::Inks;

/// The group's name in Settings, and its page's in the VR settings.
pub const TITLE: &str = mark("Where N4N0 shows");
pub const WHY: &str = mark("Turn on any of them, or none");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Where {
    Wheel,
    QuickMenu,
    Wrist,
}

pub const WHEEL: &str = mark("Around VRChat's wheel");
pub const QUICK_MENU: &str = mark("Around the Quick Menu");
pub const WRIST: &str = mark("On your wrist");

/// What each is, as short as it can be said: on a Mac with how it is pointed at.
pub const WHEEL_WHY: &str = if cfg!(target_os = "macos") {
    mark("Orbiters around VRChat's own wheel, opened with R. Push the mouse past the wheel's edge to a tool, then scroll one notch or rest on it, or press its number: a click stays VRChat's.")
} else {
    mark("N4N0's tools around the round menu you open with R, or by holding the menu button in VR.")
};
pub const QUICK_MENU_WHY: &str = if cfg!(target_os = "macos") {
    mark("Orbiters beside VRChat's own Quick Menu, opened with Esc, in full screen or in a window. Point and click, with no key.")
} else {
    mark("N4N0's tools beside the menu you open with Esc, or with a short press of the menu button in VR.")
};
pub const WRIST_WHY: &str = mark("Only in VR: a small watch, shown as you turn your wrist. Point at it with the other hand and pull the trigger to open or close N4N0's menu. Grip it to move it.");

impl Where {
    pub const ALL: [Where; 3] = [Where::Wheel, Where::QuickMenu, Where::Wrist];

    pub fn name(self) -> &'static str {
        tr(match self {
            Where::Wheel => WHEEL,
            Where::QuickMenu => QUICK_MENU,
            Where::Wrist => WRIST,
        })
    }

    pub fn why(self) -> &'static str {
        tr(match self {
            Where::Wheel => WHEEL_WHY,
            Where::QuickMenu => QUICK_MENU_WHY,
            Where::Wrist => WRIST_WHY,
        })
    }

    /// Whether N4N0 shows there in a headset, by the settings.
    pub fn in_vr(self, settings: &Settings) -> bool {
        match self {
            Where::Wheel => settings.orbit.around_wheel_in_vr(),
            Where::QuickMenu => settings.orbit.around_quick_menu(),
            Where::Wrist => settings.floating.watch,
        }
    }

    /// Whether it shows over VRChat's window on the screen, by the settings.
    pub fn on_screen(self, settings: &Settings) -> bool {
        match self {
            Where::Wheel => settings.orbit.around_wheel(),
            Where::QuickMenu => settings.orbit.around_quick_menu(),
            Where::Wrist => false,
        }
    }

    /// What the headset's switch changes.
    pub fn patch(self, settings: &Settings, on: bool) -> serde_json::Value {
        match self {
            Where::Wheel => settings.orbit.wheel_in_vr_patch(on),
            Where::QuickMenu => serde_json::json!({ "orbit": { "quick_menu": on } }),
            Where::Wrist => serde_json::json!({ "floating": { "watch": on } }),
        }
    }
}

/// What the headset's page shows of the settings: what is on, the wheel's hands `[left, right]`, the wrist (`0` left), and what is said under them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    pub on: [bool; 3],
    pub hands: [bool; 2],
    pub wrist: usize,
    pub note: Option<String>,
}

impl Shown {
    pub fn of(settings: &Settings) -> Self {
        Self {
            on: Where::ALL.map(|place| place.in_vr(settings)),
            hands: settings.orbit.wheel_hands(),
            wrist: usize::from(settings.floating.watch_hand == orbiters_core::settings::Hand::Right),
            note: in_vr(settings),
        }
    }
}

const WATCH_OPENS: &str = mark("In VR, the watch on your wrist opens N4N0's menu in front of you, with every tool in it.");
const NOTHING: &str = mark("In VR, nothing of N4N0 shows by itself now.");
const BUTTON_OPENS: &str = mark("If you chose a button for N4N0 in SteamVR's controller settings, it opens the menu.");
const NANO_OPENS: &str = mark("Say \"Nano\" and the menu opens.");
const WINDOW_OPENS: &str = mark("To bring it back, open N4N0's window on your computer: Settings, then Overlay & VR.");
const SCREEN: &str = mark("On your computer's screen, N4N0's tools are in its own window.");
const HANDS_OFF: &str = mark("Both hands are off: in VR, nothing shows around the wheel.");

/// How N4N0's menu opens in the headset with nothing of it round VRChat's menus; `None` while there is.
pub fn in_vr(settings: &Settings) -> Option<String> {
    if settings.orbit.any_in_vr() {
        return None;
    }
    if settings.floating.watch {
        return Some(tr(WATCH_OPENS).to_string());
    }
    let mut said = vec![tr(NOTHING)];
    // (Nothing on a Mac binds one.)
    if HERE.steam_vr && settings.n4n0.menu.button {
        said.push(tr(BUTTON_OPENS));
    }
    if settings.n4n0.wake_word && settings.n4n0.menu.wake_word {
        said.push(tr(NANO_OPENS));
    }
    said.push(tr(WINDOW_OPENS));
    Some(said.join(" "))
}

/// The line under the choices in the window: what is left where one of the two, the headset and the screen, has nothing round VRChat's menus.
pub fn note(settings: &Settings) -> Option<String> {
    let mut said = Vec::new();
    if orbiters_core::here::vr_overlay() {
        // Off by its hands alone, which this page has too: that is what to look at.
        if settings.orbit.around_wheel() && !settings.orbit.around_wheel_in_vr() {
            said.push(tr(HANDS_OFF).to_string());
        }
        said.extend(in_vr(settings));
    }
    if HERE.desktop_panels && !settings.orbit.any() {
        said.push(tr(SCREEN).to_string());
    }
    (!said.is_empty()).then(|| said.join(" "))
}

/// A tile of N4N0's, wherever it lies.
fn tile(p: &Painter, at: Pos2, side: f32, ink: Color32) {
    p.rect_filled(Rect::from_center_size(at, Vec2::splat(side)), side * 0.28, ink);
}

/// Where it lies: VRChat's own menu, or the hand, in the quiet ink, and what is N4N0's in the accent. `on`: it shows there; off, only the outline of it.
pub fn paint(p: &Painter, rect: Rect, place: Where, on: bool, inks: Inks) {
    let c = rect.center();
    let r = rect.width().min(rect.height()) * 0.5;
    let line = Stroke::new((r * 0.045).max(1.2), inks.quiet);
    let ours = if on { inks.accent } else { inks.quiet.gamma_multiply(0.35) };
    match place {
        Where::Wheel => {
            // VRChat's wheel: its rim, its middle, its slices.
            p.circle_stroke(c, r * 0.56, line);
            p.circle_stroke(c, r * 0.2, line);
            for i in 0..6 {
                let a = (i as f32 + 0.5) / 6.0 * std::f32::consts::TAU;
                let d = vec2(a.cos(), a.sin());
                p.line_segment([c + d * r * 0.2, c + d * r * 0.56], Stroke::new(line.width * 0.7, inks.quiet.gamma_multiply(0.7)));
            }
            for i in 0..8 {
                let a = i as f32 / 8.0 * std::f32::consts::TAU;
                tile(p, c + vec2(a.cos(), a.sin()) * r * 0.82, r * 0.25, ours);
            }
        }
        Where::QuickMenu => {
            let menu = Rect::from_center_size(c + vec2(-r * 0.2, 0.0), vec2(r * 1.08, r * 1.36));
            p.rect_stroke(menu, r * 0.13, line, egui::StrokeKind::Middle);
            // Its head, its two columns of buttons, its row of tabs.
            let faint = inks.quiet.gamma_multiply(0.55);
            p.rect_filled(Rect::from_min_size(menu.min + vec2(r * 0.16, r * 0.17), vec2(r * 0.5, r * 0.1)), r * 0.05, faint);
            for row in 0..2 {
                for column in 0..2 {
                    let at = menu.min + vec2(r * (0.16 + 0.4 * column as f32), r * (0.4 + 0.32 * row as f32));
                    p.rect_filled(Rect::from_min_size(at, vec2(r * 0.34, r * 0.24)), r * 0.06, faint);
                }
            }
            for tab in 0..4 {
                p.circle_filled(pos2(menu.left() + r * (0.22 + 0.21 * tab as f32), menu.bottom() - r * 0.17), r * 0.055, faint);
            }
            for row in 0..4 {
                for column in 0..2 {
                    tile(p, pos2(menu.right() + r * (0.24 + 0.3 * column as f32), menu.top() + r * (0.2 + 0.32 * row as f32)), r * 0.24, ours);
                }
            }
        }
        Where::Wrist => {
            // A hand seen from its back, coming from the lower left, the watch round its wrist.
            let along = vec2(0.80, -0.60);
            let across = vec2(-along.y, along.x);
            let at = |x: f32, y: f32| c + (along * x + across * y) * r;
            let ink = over(inks.quiet.gamma_multiply(0.75), inks.ground);
            let limb = |from: Pos2, to: Pos2, wide: f32, ink: Color32| {
                p.line_segment([from, to], Stroke::new(r * wide, ink));
                p.circle_filled(from, r * wide * 0.5, ink);
                p.circle_filled(to, r * wide * 0.5, ink);
            };
            limb(at(-0.92, 0.0), at(-0.1, 0.0), 0.4, ink);
            limb(at(0.12, 0.0), at(0.3, 0.0), 0.56, ink);
            for (y, far) in [(-0.21, 0.78), (-0.07, 0.88), (0.07, 0.86), (0.21, 0.74)] {
                limb(at(0.3, y), at(far, y), 0.12, ink);
            }
            limb(at(0.06, 0.24), at(0.32, 0.5), 0.13, ink);
            // Its band, and N4N0's mark on it.
            let band = [at(-0.42, -0.24), at(-0.22, -0.24), at(-0.22, 0.24), at(-0.42, 0.24)];
            p.add(Shape::convex_polygon(band.to_vec(), inks.ground, Stroke::NONE));
            p.line_segment([at(-0.32, -0.24), at(-0.32, 0.24)], Stroke::new(r * 0.12, ours));
            p.circle_filled(at(-0.32, 0.0), r * 0.27, inks.ground);
            p.circle_filled(at(-0.32, 0.0), r * 0.215, ours);
            for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                tile(p, at(-0.32, 0.0) + vec2(x, y) * r * 0.07, r * 0.095, inks.ground);
            }
        }
    }
}

/// An ink as it looks over `ground`: overlapping shapes of it do not show their seams.
fn over(ink: Color32, ground: Color32) -> Color32 {
    let share = 1.0 - f32::from(ink.a()) / 255.0;
    let mixed = |ink: u8, ground: u8| (f32::from(ink) + f32::from(ground) * share).round().min(255.0) as u8;
    Color32::from_rgb(mixed(ink.r(), ground.r()), mixed(ink.g(), ground.g()), mixed(ink.b(), ground.b()))
}

/// The eight ways of having them, for the tests: `[wheel, Quick Menu, wrist]`.
#[cfg(test)]
pub(crate) fn eight() -> impl Iterator<Item = ([bool; 3], Settings)> {
    use orbiters_core::settings::{FloatingSettings, OrbitSettings};
    (0..8).map(|n| {
        let on = [n & 1 != 0, n & 2 != 0, n & 4 != 0];
        let settings = Settings {
            orbit: OrbitSettings { wheel: on[0], quick_menu: on[1], ..OrbitSettings::default() },
            floating: FloatingSettings { watch: on[2], ..FloatingSettings::default() },
            ..Settings::default()
        };
        (on, settings)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each is where it is chosen to be and nowhere else, in the headset and on the screen; the watch is the headset's alone.
    #[test]
    fn each_of_the_eight_ways_shows_exactly_what_is_on() {
        for (on, settings) in eight() {
            assert_eq!(Where::ALL.map(|w| w.in_vr(&settings)), on);
            assert_eq!(Where::ALL.map(|w| w.on_screen(&settings)), [on[0], on[1], false]);
            assert_eq!(Shown::of(&settings).on, on);
        }
    }

    /// As it was for everybody: all three on, whatever an older file says nothing of.
    #[test]
    fn all_three_are_on_at_first_and_in_a_file_from_before() {
        for settings in [Settings::default(), serde_json::from_str::<Settings>("{}").unwrap(), serde_json::from_value(serde_json::json!({ "orbit": { "wheel": true }, "floating": {} })).unwrap()] {
            assert_eq!(Shown::of(&settings).on, [true; 3]);
            assert_eq!(note(&settings), None, "nothing to explain");
        }
    }

    /// The headset's switches change the very fields the window's do, each its own and no other.
    #[test]
    fn the_headset_s_switches_change_the_same_settings() {
        for (on, settings) in eight() {
            for (i, place) in Where::ALL.into_iter().enumerate() {
                let (after, left_out) = settings.patched(&place.patch(&settings, !on[i]));
                assert!(left_out.is_empty(), "{left_out:?}");
                let mut expected = on;
                expected[i] = !on[i];
                assert_eq!(Shown::of(&after).on, expected, "{place:?} from {on:?}");
            }
        }
    }

    /// With nothing round VRChat's menus the page says what opens N4N0's, and only what does; with something it has nothing to say.
    #[test]
    fn what_opens_the_menu_is_said_exactly_where_nothing_shows() {
        orbiters_i18n::in_language(orbiters_i18n::Language::En, || {
            for (on, settings) in eight() {
                let said = in_vr(&settings);
                assert_eq!(said.is_none(), on[0] || on[1], "{on:?}");
                let Some(said) = said else { continue };
                assert_eq!(said.contains("watch"), on[2], "{on:?}: {said}");
                assert_eq!(said.contains("N4N0's window"), !on[2], "never a dead end: {said}");
            }
            let mut off = eight().next().unwrap().1;
            for (button, wake, menu) in (0..8).map(|n| (n & 1 != 0, n & 2 != 0, n & 4 != 0)) {
                (off.n4n0.menu.button, off.n4n0.wake_word, off.n4n0.menu.wake_word) = (button, wake, menu);
                let said = in_vr(&off).unwrap();
                assert_eq!(said.contains("chose a button"), button && HERE.steam_vr, "{said}");
                assert_eq!(said.contains("Nano"), wake && menu, "{said}");
            }
            // The wheel on, but on neither hand: the headset has nothing, the screen has the wheel.
            let mut hands = eight().nth(1).unwrap().1;
            (hands.orbit.wheel_left, hands.orbit.wheel_right) = (false, false);
            if HERE.vr_overlay {
                let said = note(&hands).unwrap();
                assert!(said.contains("Both hands are off") && !said.contains("screen"), "{said}");
            }
        });
    }
}
