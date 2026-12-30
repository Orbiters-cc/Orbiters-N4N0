//! What asks for N4N0's menu in the headset, and where each ask goes: the watch, the button chosen in SteamVR's bindings, and the service (the wake
//! word, a hand on N4N0, the Action Menu's Menu toggle, the assistant, the window's "Open the menu"). There is one menu: the one that stands before
//! the person ([`super::orbit::standalone`]). The older one, a panel of its own in the play space, is gone (batch 1295, the owner: "the old menu
//! shouldn't be accessible anymore"). In VRChat an avatar with N4N0's screen may show the menu on that instead, as Settings has it.

use super::orbit::standalone::Ask;
use crate::state::Snapshot;
use std::time::{Duration, Instant};

/// Whether N4N0's menu lives on the avatar's N4N0 screen: it has one, and Settings does not ask for it to float. Only in an instance: elsewhere
/// nobody has that avatar on, whatever was last heard of it ([`To::Avatar`]).
pub fn on_avatar_screen(snap: &Snapshot) -> bool {
    snap.n4n0.screen && snap.settings.orbit.display != orbiters_core::settings::MenuDisplay::Floating
}

/// Whether the SteamVR overlay answers the service's request for N4N0's menu: while VRChat is in VR. In VRChat's desktop mode the
/// desktop's overlay answers it ([`crate::overlay::orbit::desktop_serves_menu_request`]), with SteamVR running or not: one host, chosen
/// by VRChat's own mode (verify2-r15 S5).
pub fn serves_menu_request(snap: &Snapshot) -> bool {
    !snap.n4n0.desktop_mode
}

/// A toggling request this soon after the menu closed is the close it meant, already done.
const TOGGLE_AFTER_CLOSE: Duration = Duration::from_millis(500);

/// Where an ask goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum To {
    /// The menu before the person.
    Ours(Ask),
    /// The avatar's own screen: the service has it.
    Avatar,
}

/// What asked, this turn.
#[derive(Clone, Copy, Debug, Default)]
pub struct Asked {
    /// The button chosen for it was pressed; the watch was.
    pub button: bool,
    pub watch: bool,
    /// The person is in an instance of VRChat's.
    pub in_vrchat: bool,
    /// The menu is up.
    pub open: bool,
}

#[derive(Debug, Default)]
pub struct MenuAsks {
    /// The service's numbered requests seen so far (the first snapshot sets it).
    seen: Option<u32>,
    was_open: bool,
    closed: Option<Instant>,
}

impl MenuAsks {
    /// Once a turn, whether or not anything can show the menu: what was asked is asked once.
    pub fn turn(&mut self, snap: &Snapshot, asked: Asked, now: Instant) -> Option<To> {
        if std::mem::replace(&mut self.was_open, asked.open) && !asked.open {
            self.closed = Some(now);
        }
        let request = snap.n4n0.menu_request;
        let service = self.seen.replace(request).is_some_and(|seen| seen != request) && serves_menu_request(snap);
        let avatar = asked.in_vrchat && on_avatar_screen(snap);
        let bound = asked.button && snap.settings.n4n0.menu.button;
        let (source, to) = if bound || asked.watch {
            (if bound { "binding" } else { "watch" }, if avatar { To::Avatar } else { To::Ours(Ask::Toggle) }) // i18n: not shown (diagnostics)
        } else if service && !avatar {
            // One to close it, sent before the service heard that it had: it is not opened again.
            let closed = snap.n4n0.menu_toggle && !asked.open && self.closed.is_some_and(|at| now.saturating_duration_since(at) < TOGGLE_AFTER_CLOSE);
            if closed {
                return None;
            }
            ("service", To::Ours(if snap.n4n0.menu_toggle { Ask::Toggle } else { Ask::Open })) // i18n: not shown (diagnostics)
        } else {
            return None;
        };
        let service = (source == "service").then_some((snap.n4n0.menu_source, request, snap.n4n0.menu_toggle)); // i18n: not shown (diagnostics)
        crate::mismatch::menu_event(&request_line(source, service, asked.open, to == To::Avatar, asked.in_vrchat));
        Some(to)
    }
}

// Only fixed labels, enum variants and numbers. The log deliberately masks
// nonnumeric key=value pairs as potential credentials.
fn request_line(source: &'static str, service: Option<(orbiters_n4n0::status::MenuSource, u32, bool)>, prior: bool, avatar: bool, in_vrchat: bool) -> String {
    format!("menu request source {source} service {service:?} prior_open {prior} avatar's screen {avatar} in vrchat {in_vrchat}") // i18n: not shown (diagnostics)
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_core::settings::MenuDisplay;
    use orbiters_n4n0::status::MenuSource;

    fn snap() -> Snapshot {
        Snapshot::new(orbiters_core::settings::Settings::default())
    }

    fn service(snap: &mut Snapshot, source: MenuSource, toggle: bool) {
        (snap.n4n0.menu_request, snap.n4n0.menu_source, snap.n4n0.menu_toggle) = (snap.n4n0.menu_request.wrapping_add(1), source, toggle);
    }

    #[test]
    fn report_keeps_the_owning_input_and_previous_menu_state_after_masking() {
        let touch = Some((MenuSource::AvatarTouch, 7, true));
        for (origin, service) in [("binding", None), ("watch", None), ("service", touch)] {
            let line = request_line(origin, service, false, false, true);
            let logged = orbiters_core::app_log::redacted(&line);
            assert_eq!(logged, line);
            assert!(logged.contains(origin) && logged.contains("prior_open false"));
            if service.is_some() { assert!(logged.contains("AvatarTouch, 7, true")); }
        }
    }

    /// Whatever asks, whatever is known of an avatar's screen and however the menus round VRChat's are set: outside an instance it is the one menu.
    #[test]
    fn every_ask_outside_an_instance_is_for_the_menu_before_the_person() {
        let t = Instant::now();
        for worn in [true, false] {
            for screen in [true, false] {
                for panels in [true, false] {
                    let mut snap = snap();
                    snap.settings.avatar_in_vr = worn;
                    snap.settings.n4n0.menu.button = true;
                    snap.settings.orbit.display = MenuDisplay::AvatarScreen;
                    (snap.settings.orbit.wheel, snap.settings.orbit.quick_menu) = (panels, panels);
                    // (Left over from the last instance.)
                    snap.n4n0.screen = screen;
                    let mut asks = MenuAsks::default();
                    assert_eq!(asks.turn(&snap, Asked::default(), t), None);
                    assert_eq!(asks.turn(&snap, Asked { watch: true, ..Default::default() }, t), Some(To::Ours(Ask::Toggle)));
                    assert_eq!(asks.turn(&snap, Asked { button: true, ..Default::default() }, t), Some(To::Ours(Ask::Toggle)));
                    for source in [MenuSource::Command, MenuSource::AvatarTouch, MenuSource::AvatarMenu, MenuSource::WakeWord, MenuSource::WakeOffer, MenuSource::Assistant] {
                        for (toggle, want) in [(true, Ask::Toggle), (false, Ask::Open)] {
                            service(&mut snap, source, toggle);
                            assert_eq!(asks.turn(&snap, Asked::default(), t), Some(To::Ours(want)), "{source:?}");
                            assert_eq!(asks.turn(&snap, Asked::default(), t), None, "asked once");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn in_an_instance_an_avatar_s_screen_has_it_unless_it_is_to_float() {
        let t = Instant::now();
        let watch = Asked { watch: true, in_vrchat: true, ..Default::default() };
        for (screen, display, want) in [
            (true, MenuDisplay::AvatarScreen, To::Avatar),
            (true, MenuDisplay::Floating, To::Ours(Ask::Toggle)),
            (false, MenuDisplay::AvatarScreen, To::Ours(Ask::Toggle)),
        ] {
            let mut snap = snap();
            (snap.n4n0.screen, snap.settings.orbit.display) = (screen, display);
            let mut asks = MenuAsks::default();
            assert_eq!(asks.turn(&snap, watch, t), Some(want));
            // The service opened it on the screen itself.
            service(&mut snap, MenuSource::WakeWord, false);
            let service = Asked { in_vrchat: true, ..Default::default() };
            assert_eq!(asks.turn(&snap, service, t), (want != To::Avatar).then_some(To::Ours(Ask::Open)));
        }
    }

    #[test]
    fn a_button_not_chosen_asks_nothing_and_a_late_close_opens_nothing() {
        let (t, mut snap, mut asks) = (Instant::now(), snap(), MenuAsks::default());
        snap.settings.n4n0.menu.button = false;
        assert_eq!(asks.turn(&snap, Asked { button: true, open: true, ..Default::default() }, t), None);
        // Closed on the menu itself as the avatar's toggle went off.
        asks.turn(&snap, Asked::default(), t);
        service(&mut snap, MenuSource::Close, true);
        assert_eq!(asks.turn(&snap, Asked::default(), t + Duration::from_millis(100)), None);
        service(&mut snap, MenuSource::AvatarMenu, true);
        assert_eq!(asks.turn(&snap, Asked::default(), t + Duration::from_secs(2)), Some(To::Ours(Ask::Toggle)));
        // In VRChat's desktop mode the desktop's menu has it.
        snap.n4n0.desktop_mode = true;
        service(&mut snap, MenuSource::AvatarMenu, false);
        assert_eq!(asks.turn(&snap, Asked::default(), t + Duration::from_secs(4)), None);
    }
}
