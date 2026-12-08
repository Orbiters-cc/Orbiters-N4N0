//! What the desktop's panels are made of on every system: decided and drawn the same over VRChat's window on Windows ([`super::desktop`]) and on a Mac
//! ([`super::desktop_mac`]). No window, no key and no capture is here: those are each system's own.

use orbiters_core::app_log::OrLog as _;
use super::zones::{self, Around, Placed, Zone};
use super::{Panel, Panels};
use egui::{Pos2, Vec2};
use orbiters_i18n::mark;
use std::sync::Arc;

/// What the loop decides from VRChat's window and the keyboard's owner, each turn (REQUEST15 item 1): whether ours show at all, and whether VRChat has the keyboard.
/// Before, ours went the moment another program had the keyboard (`in_front` = VRChat in front): now they stay as long as VRChat's window is on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Presence {
    /// Ours show: VRChat's window is there, not minimised, not hidden, not in exclusive full screen.
    pub(crate) show: bool,
    /// The keyboard is VRChat's (or a window of ours has it): the keys of ours (Esc and R for its menus, 1 to 6 on the ring, Left Alt, Alt+F7 to F9) are read, the
    /// pointer's hook may take the mouse, and ours are topmost. Otherwise none of that: what is typed is for the program in front.
    pub(crate) keyboard: bool,
}

impl Presence {
    pub(crate) fn of(found: bool, on_screen: bool, exclusive: bool, front_is_game_or_ours: bool) -> Self {
        let show = found && on_screen && !exclusive;
        Self { show, keyboard: show && front_is_game_or_ours }
    }
}

/// Whether the scroll wheel picks a cell of the ring, with no key held (`desktop::scroll`). Off since dev.25: in dev.24 a scroll's click that opened a sheet froze the
/// panels once on the real game, and the cause is not proven yet. Left Alt and the number keys work as ever.
#[cfg_attr(not(windows), allow(dead_code))]
pub(super) const SCROLL_TO_PICK: bool = false;

/// What the caption says with nothing pointed at, which someone who has seen it often enough no longer needs in full.
#[derive(Default)]
pub(super) struct Hints {
    /// How often Left Alt was used on the ring, and how often the Quick Menu opened, since this started.
    pointed: u32,
    openings: u32,
    was_open: Option<Around>,
    was_pointing: bool,
}

impl Hints {
    /// How many times the full words show.
    const FULL: u32 = 3;

    pub(super) fn follow(&mut self, open: Option<Around>, pointing: bool) {
        if open != self.was_open && open == Some(Around::QuickMenu) {
            self.openings += 1;
        }
        if pointing && !self.was_pointing {
            self.pointed += 1;
        }
        (self.was_open, self.was_pointing) = (open, pointing);
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub(super) fn now(&self, open: Option<Around>, pointing: bool) -> Option<(&'static str, &'static str)> {
        match open {
            // Now the ring takes the mouse: it said so, it says so.
            Some(Around::Wheel) if pointing && self.pointed <= Self::FULL => Some((mark("Click a tool"), "")),
            Some(Around::Wheel) if pointing => None,
            // The scroll wheel first, where it is on: it needs no key (round 12's judges: Left Alt was the friction of the desktop's wheel).
            Some(Around::Wheel) if SCROLL_TO_PICK && self.pointed < Self::FULL => Some((mark("Scroll to pick a tool, then click"), mark("Or hold Left Alt to point; keys 1 to 6"))),
            Some(Around::Wheel) if SCROLL_TO_PICK => Some((mark("Scroll to pick, or hold Left Alt"), "")),
            Some(Around::Wheel) if self.pointed < Self::FULL => Some((mark("Hold Left Alt, then click a tool"), mark("Or press its number, 1 to 6, from the top clockwise"))),
            Some(Around::Wheel) => Some((mark("Left Alt to click, or a number"), "")),
            // Says what this is, and that it is not VRChat's.
            Some(Around::QuickMenu) if self.openings <= Self::FULL => Some((mark("Your tools"), mark("Worlds in 3D, videos, instances and 3D pictures."))),
            _ => None,
        }
    }

    /// The same on a Mac. `keyless`: its engine lets the mouse go in the Quick Menu, and the ring round the wheel is picked by pushing past the wheel's edge, opened as it says;
    /// `None`: an engine that holds the mouse for as long as VRChat is in front, its Quick Menu included, where nobody can guess the key that frees it. Its ring has as many
    /// cells as VRChat's camera gives it ([`super::Panels::on_a_mac`]).
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(super) fn now_on_a_mac(&self, open: Option<Around>, pointing: bool, keyless: Option<orbiters_core::settings::WheelPick>) -> Option<(&'static str, &'static str)> {
        use orbiters_core::settings::WheelPick;
        if let Some(pick) = keyless {
            let opens = match pick {
                WheelPick::Both => mark("Scroll one notch or rest on it to open it"),
                WheelPick::Scroll => mark("Scroll one notch to open it"),
                WheelPick::Rest => mark("Rest on it to open it"),
            };
            return match open {
                Some(Around::Wheel) if pointing && self.pointed <= Self::FULL => Some((opens, "")),
                Some(Around::Wheel) if pointing => None,
                Some(Around::Wheel) if self.pointed < Self::FULL => Some((mark("Push past the wheel's edge to a tool"), opens)),
                Some(Around::Wheel) => Some((mark("Push past the edge, or a number"), "")),
                Some(Around::QuickMenu) if self.openings <= Self::FULL => Some((mark("Your tools"), mark("Worlds in 3D, videos, instances and 3D pictures."))),
                _ => None,
            };
        }
        match open {
            Some(Around::Wheel | Around::QuickMenu) if pointing && self.pointed <= Self::FULL => Some((mark("Click a tool"), "")),
            Some(Around::Wheel | Around::QuickMenu) if pointing => None,
            Some(Around::Wheel) if self.pointed < Self::FULL => Some((mark("Hold Left Option, then click a tool"), mark("Or press its number, 1 to 5, from the top clockwise"))),
            Some(Around::Wheel) => Some((mark("Left Option to click, or a number"), "")),
            Some(Around::QuickMenu) if self.pointed < Self::FULL => Some((mark("Hold Left Option, then click a tool"), mark("Worlds in 3D, videos, instances and pictures."))),
            Some(Around::QuickMenu) => Some((mark("Left Option to click"), "")),
            _ => None,
        }
    }
}

/// Which panel the point (window pixels) is on: its index in [`Panels::all`] and where in it in its units. The takeover in front first. While the button holds a list
/// of the page ([`Panels::holds_list`]), the page wherever the pointer is, off it and over the other parts too, in its units beyond its edges: the list goes on with the
/// pointer as on an iPhone, and is let go only by the button (Enzo, with his own hands: "if I drag it by keeping the mouse pressed, it abruptly stops").
/// A part on its way in is pressed where its window is seen ([`off_its_place`]), not where it is going: measured from where it rests, a press beside a
/// control's edge while a sheet slid in went to its neighbour, or to nothing (review of 2b8b3f69).
pub(super) fn hit(panels: &Panels, p: Pos2) -> Option<(usize, Pos2)> {
    let all: Vec<&Panel> = panels.all().collect();
    let on = |panel: &Panel| {
        let p = p - off_its_place(panel);
        let uv = (p - panel.placed.rect.min) / panel.placed.rect.size();
        (p, panel.to_logical([uv.x, uv.y]))
    };
    if panels.holds_list() {
        if let Some((i, page)) = all.iter().enumerate().next_back().filter(|(_, page)| page.zone == Zone::Takeover && page.shown) {
            return Some((i, on(page).1));
        }
    }
    (0..all.len()).rev().find_map(|i| {
        let panel = all[i];
        let (p, logical) = on(panel);
        (panel.shown && panel.placed.contains(p)).then_some((i, logical))
    })
}

/// How far the panel's window is from where it rests, as its spring has it, in the pixels its place is in: it comes from the menu's side. What places the
/// window and what reads the pointer on it both go by this.
pub(super) fn off_its_place(panel: &Panel) -> Vec2 {
    let Placed { rect, center, unit, .. } = panel.placed;
    // A sheet a press opened comes from the side of what was pressed, every part of it the same way; any other part from the menu's side.
    let way = match panel.appear.morph() {
        Some((morph, _)) => morph.way(),
        None => panel.zone.ring().map_or((rect.center() - center).normalized(), |ring| zones::polar(1.0, ring.middle())),
    };
    way * panel.outward() * unit
}

/// Where the panel's window goes (its top left corner, in the pixels `origin` is in) and its alpha as its spring has them ([`off_its_place`]).
pub(super) fn spot(panel: &Panel, origin: Pos2) -> (Zone, [i32; 2], u8) {
    let at = origin + panel.placed.rect.min.to_vec2() + off_its_place(panel);
    (panel.zone, [at.x.round() as i32, at.y.round() as i32], (panel.appear.alpha() * 255.0) as u8)
}

/// The app's click, computed on a thread at the start, so that the first press already has it.
pub(super) struct Clicks {
    output: orbiters_sound::Output,
    click: Arc<std::sync::OnceLock<Arc<orbiters_sound::Sound>>>,
    /// A 3D picture's timer: a tick each second, a last beat at zero.
    timer: super::pose_timer::CountdownSounds,
}

impl Clicks {
    pub(super) fn start() -> Self {
        let click = Arc::new(std::sync::OnceLock::new());
        let slot = click.clone();
        std::thread::Builder::new().name("orbit-click".into()).spawn(move || {
            use orbiters_sound::{render, sounds, RATE};
            let _ = slot.set(Arc::new(render(&sounds::ROCKER, RATE)));
        }).or_log("a thread could not be started");
        Self { output: orbiters_sound::Output::new(), click, timer: super::pose_timer::CountdownSounds::start() }
    }

    /// Each turn, with the service's countdown of a 3D picture.
    pub(super) fn countdown(&mut self, countdown: Option<u32>) {
        self.timer.hear(countdown, &self.output);
    }

    pub(super) fn play(&self) {
        if let Some(s) = self.click.get() {
            self.output.play(s);
        }
    }
}

/// The pointer over ours on the desktop: VRChat's own shape (drawn here, not VRChat's picture), in the accent the person chose.
pub(crate) mod arrow {
    use egui::{pos2, Color32, Pos2};

    /// The arrow in a box of 24 units: its tip at the top left (the hotspot), its two wings, the notch between them at its back. Two triangles, as it is not
    /// convex.
    pub(crate) const TIP: Pos2 = pos2(2.0, 2.0);
    const WING_RIGHT: Pos2 = pos2(19.5, 9.0);
    const NOTCH: Pos2 = pos2(10.6, 10.6);
    const WING_DOWN: Pos2 = pos2(9.0, 19.5);

    /// The arrow in a square of `px` pixels at `scale` (1.0: the 24 units' box), RGBA premultiplied.
    pub(crate) fn picture(px: u32, scale: f32, colour: Color32) -> Vec<u8> {
        let mut canvas = crate::overlay::Canvas::new(px, px);
        canvas.paint(0.0, |p| {
            let at = |q: Pos2| pos2(q.x * scale, q.y * scale);
            let outline = vec![at(TIP), at(WING_RIGHT), at(NOTCH), at(WING_DOWN)];
            // The dark edge first, half of it outside the arrow, then the arrow over it.
            p.add(egui::Shape::closed_line(outline, egui::Stroke::new(2.4 * scale, Color32::from_black_alpha(200))));
            for tri in [[TIP, WING_RIGHT, NOTCH], [TIP, NOTCH, WING_DOWN]] {
                p.add(egui::Shape::convex_polygon(tri.iter().map(|q| at(*q)).collect(), colour, egui::Stroke::NONE));
            }
        });
        canvas.pixels().to_vec()
    }
}


/// Our menu while VRChat's window loses the keyboard and gets it back (batch 1202, Enzo: "When unfocusing and then coming back to the vrchat desktop window, the
/// menu overlay closes"). Why it closed: with another window in front VRChat stops sending new frames of its window (it is covered, or it slows down in the
/// background), so the watcher ([`super::detect::Watcher`]) saw no frame for [`super::detect::NO_FRAME`] and let the menu go; and coming back is no key, so
/// nothing looked again, and ours stayed closed over VRChat's open Quick Menu while the menu mismatch corner (always there) stayed. Now, while another window
/// has the keyboard, ours stay exactly as they were (page, scroll, what was chosen: nothing of them is let go), lying right above VRChat's window and under
/// the window in front (REQUEST15 item 1), and the watcher is not believed: no frame is no news. With the keyboard back, a look runs at once, as after a key,
/// and ours stay as they were while it does; VRChat's menu seen again, the watcher leads again; not seen within [`super::detect::LOOK_AFTER_KEY`] (VRChat
/// closed it meanwhile), ours close. A key pressed then is the person's own: the watcher decides at once.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) enum Refocus {
    /// VRChat's window has the keyboard: the watcher says what shows.
    #[default]
    Live,
    /// Another window has the keyboard while `menu` was up.
    Away { menu: Around },
    /// The keyboard came back: looking whether `menu` is still up, until then.
    Back { menu: Around, until: std::time::Instant },
}

#[cfg_attr(not(windows), allow(dead_code))]
impl Refocus {
    /// A turn: whether VRChat has the keyboard, whether a key of its menus was pressed this turn, what the watcher sees and what ours would follow from it.
    /// Returns what ours follow now, and whether a look should start now ([`super::detect::Watcher::refocused`]).
    pub(crate) fn turn(&mut self, keyboard: bool, key: bool, seen: super::detect::Seen, open: Option<Around>, now: std::time::Instant) -> (Option<Around>, bool) {
        use super::detect::Seen;
        let held = |menu: Around| matches!(menu, Around::QuickMenu | Around::Wheel);
        match *self {
            Refocus::Live => {
                if !keyboard {
                    if let Some(menu) = open.filter(|m| held(*m)) {
                        *self = Refocus::Away { menu };
                    }
                }
                (open, false)
            }
            Refocus::Away { menu } => {
                if keyboard {
                    *self = Refocus::Back { menu, until: now + super::detect::LOOK_AFTER_KEY };
                    return (Some(menu), true);
                }
                // What frames still come may show the other menu: that one, then.
                match (seen, open) {
                    (Seen::Open(other), Some(o)) if other != menu && o == other => {
                        *self = Refocus::Away { menu: other };
                        (Some(other), false)
                    }
                    _ => (Some(menu), false),
                }
            }
            Refocus::Back { menu, until } => {
                if !keyboard {
                    *self = Refocus::Away { menu };
                    return (Some(menu), false);
                }
                if key || matches!(seen, Seen::Open(_)) || now >= until {
                    *self = Refocus::Live;
                    return (open, false);
                }
                (Some(menu), false)
            }
        }
    }
}

/// Left Alt's pointer over VRChat's wheel, turn by turn (batch 1206). Enzo, on the desktop: "when I'm in the wheel menu and I press Alt to control the
/// overlay, after a few seconds, the cursor disappears like I released the key even though I'm still pressing it." It used to need VRChat's window in front
/// on every turn; his log of that afternoon has the keyboard leaving VRChat with the wheel up (`desk: keyboard false, ours Live -> Away { menu: Wheel }`,
/// 13:59:44 and 14:00:07 UTC), and the turn it did, the pointer stopped, Alt held or not. Now it starts as before (Alt held with VRChat in front and its
/// wheel open), then lasts as long as Left Alt is held and the wheel is ours to follow, whoever is in front meanwhile. It ends with Alt let go, the wheel
/// gone, or a key that changes windows pressed during the hold (Tab or Esc with Alt, a Windows key): that window is the person's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct AltPointer {
    on: bool,
    /// A key that changes windows was pressed during this hold: nothing more until Alt is let go.
    switched: bool,
}

/// What a turn of [`AltPointer`] knows.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct AltTurn {
    /// Left Alt is down.
    pub(crate) alt: bool,
    /// VRChat (or a window of ours) is in front.
    pub(crate) keyboard: bool,
    /// Ours follow VRChat's wheel.
    pub(crate) wheel: bool,
    /// A page of ours is up over the wheel: it keeps the pointer with no key held, while VRChat is in front.
    pub(crate) sheet_on_wheel: bool,
    /// Tab, Esc or a Windows key is down.
    pub(crate) switching: bool,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl AltPointer {
    /// Whether the pointer is wanted this turn.
    pub(crate) fn turn(&mut self, t: AltTurn) -> bool {
        if !t.wheel {
            *self = Self::default();
            return false;
        }
        if !t.alt {
            self.switched = false;
        } else if self.on && t.switching {
            self.switched = true;
        }
        self.on = t.alt && !self.switched && (self.on || t.keyboard);
        self.on || (t.sheet_on_wheel && t.keyboard)
    }

    /// Alt's hold has the pointer now: the hook keeps the mouse from the game whoever is in front for a moment.
    pub(crate) fn holds(&self) -> bool {
        self.on
    }
}

#[cfg(test)]
mod refocus_tests {
    use super::*;
    use crate::overlay::orbit::detect::{Seen, Watcher, LOOK_AFTER_KEY};
    use std::time::{Duration, Instant};

    /// Focus lost with the Quick Menu up, frames stopping, focus back with VRChat's menu still there: ours never close, and come back to the watcher once it
    /// sees the menu again. Faked focus events and frames: no window.
    #[test]
    fn the_menu_stays_through_a_focus_loss_and_comes_back_as_it_was() {
        let start = Instant::now();
        let mut watcher = Watcher::default();
        let mut refocus = Refocus::default();
        // The Quick Menu opened with Esc: two frames show it.
        watcher.pressed(super::super::detect::MenuKey::Esc, start);
        watcher.frame(Some(Around::QuickMenu), start + Duration::from_millis(10));
        let seen = watcher.frame(Some(Around::QuickMenu), start + Duration::from_millis(20));
        assert_eq!(seen, Seen::Open(Around::QuickMenu));
        let follow = |seen: Seen| match seen {
            Seen::Open(m) => Some(m),
            _ => None,
        };
        let mut at = start + Duration::from_millis(30);
        assert_eq!(refocus.turn(true, false, seen, follow(seen), at), (Some(Around::QuickMenu), false));
        // Another window in front: no frame comes; the watcher gives up after NO_FRAME, ours do not.
        for _ in 0..40 {
            at += Duration::from_millis(50);
            let seen = watcher.tick(at);
            assert_eq!(refocus.turn(false, false, seen, follow(seen), at).0, Some(Around::QuickMenu), "kept while away");
        }
        assert_eq!(watcher.seen(), Seen::Resting, "the watcher let it go: no frames");
        // VRChat's window in front again: a look starts, ours stay meanwhile.
        at += Duration::from_millis(50);
        let (open, look) = refocus.turn(true, false, watcher.seen(), None, at);
        assert_eq!((open, look), (Some(Around::QuickMenu), true));
        watcher.refocused(at);
        assert!(watcher.wants_frames(), "the capture runs again");
        at += Duration::from_millis(20);
        let seen = watcher.frame(Some(Around::QuickMenu), at);
        assert_eq!(refocus.turn(true, false, seen, follow(seen), at).0, Some(Around::QuickMenu), "still as it was while looking");
        at += Duration::from_millis(20);
        let seen = watcher.frame(Some(Around::QuickMenu), at);
        assert_eq!(seen, Seen::Open(Around::QuickMenu));
        assert_eq!(refocus.turn(true, false, seen, follow(seen), at), (Some(Around::QuickMenu), false));
        assert_eq!(refocus, Refocus::Live, "the watcher leads again");
    }

    /// VRChat's menu gone by the time the window is back (closed meanwhile): ours close once the look found nothing, not before.
    #[test]
    fn a_menu_closed_meanwhile_closes_ours_after_the_look() {
        let at = Instant::now();
        let mut refocus = Refocus::Away { menu: Around::Wheel };
        assert_eq!(refocus.turn(true, false, Seen::Resting, None, at), (Some(Around::Wheel), true));
        assert_eq!(refocus.turn(true, false, Seen::Looking, None, at + LOOK_AFTER_KEY / 2).0, Some(Around::Wheel));
        assert_eq!(refocus.turn(true, false, Seen::Resting, None, at + LOOK_AFTER_KEY), (None, false));
        assert_eq!(refocus, Refocus::Live);
    }

    /// A key pressed after coming back is the person's own: the watcher decides at once (Esc closing the menu closes ours).
    #[test]
    fn a_key_after_coming_back_is_followed_at_once() {
        let at = Instant::now();
        let mut refocus = Refocus::Back { menu: Around::QuickMenu, until: at + LOOK_AFTER_KEY };
        assert_eq!(refocus.turn(true, true, Seen::Looking, None, at), (None, false));
        // Losing the keyboard again while looking: away again, kept.
        let mut refocus = Refocus::Back { menu: Around::QuickMenu, until: at + LOOK_AFTER_KEY };
        assert_eq!(refocus.turn(false, false, Seen::Resting, None, at).0, Some(Around::QuickMenu));
        assert_eq!(refocus, Refocus::Away { menu: Around::QuickMenu });
        // Nothing up when the keyboard went: nothing kept.
        let mut refocus = Refocus::Live;
        assert_eq!(refocus.turn(false, false, Seen::Resting, None, at), (None, false));
        assert_eq!(refocus, Refocus::Live);
    }
}

#[cfg(test)]
mod alt_pointer_tests {
    use super::{AltPointer, AltTurn};

    /// Batch 1206: Left Alt held over VRChat's wheel keeps the pointer for as long as it is held, a minute of turns at 120 a second, with VRChat's window
    /// leaving the front now and then as his log has it; let go, it goes that very turn. Alt pressed while another program is in front starts nothing; Alt+Tab
    /// (or Esc, or a Windows key) during the hold gives the mouse back until Alt is let go; the wheel gone ends it.
    #[test]
    fn left_alt_held_keeps_the_pointer_for_any_duration() {
        let wheel = |alt: bool, keyboard: bool| AltTurn { alt, keyboard, wheel: true, sheet_on_wheel: false, switching: false };
        let mut pointer = AltPointer::default();
        assert!(!pointer.turn(wheel(false, true)), "no key, no pointer");
        assert!(pointer.turn(wheel(true, true)), "Alt held with VRChat in front");
        for turn in 0..120 * 60 {
            // Every few seconds another window comes in front for a while (8 s in his log), and goes.
            let front = (turn / 600) % 2 == 0 || turn % 600 > 480;
            assert!(pointer.turn(wheel(true, front)), "turn {turn}: Alt still held, VRChat in front {front}");
        }
        assert!(!pointer.turn(wheel(false, false)), "let go: gone at once");
        assert!(!pointer.turn(wheel(true, false)), "Alt pressed with another program in front is that program's");
        assert!(!pointer.turn(wheel(false, true)));
        assert!(pointer.turn(wheel(true, true)));
        assert!(!pointer.turn(AltTurn { switching: true, ..wheel(true, true) }), "Alt+Tab: the mouse is the switcher's");
        assert!(!pointer.turn(wheel(true, false)), "until Alt is let go");
        assert!(!pointer.turn(wheel(true, true)), "even with VRChat in front again");
        assert!(!pointer.turn(wheel(false, true)));
        assert!(pointer.turn(wheel(true, true)), "a new hold");
        assert!(!pointer.turn(AltTurn { wheel: false, ..wheel(true, true) }), "the wheel gone ends it");
        assert!(pointer.turn(wheel(true, true)), "the wheel back with Alt held and VRChat in front: a new start");
        // A page over the wheel keeps it with no key, only while VRChat is in front.
        let mut pointer = AltPointer::default();
        assert!(pointer.turn(AltTurn { sheet_on_wheel: true, ..wheel(false, true) }));
        assert!(!pointer.turn(AltTurn { sheet_on_wheel: true, ..wheel(false, false) }));
        assert!(!pointer.holds());
    }
}
