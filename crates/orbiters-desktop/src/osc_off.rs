//! Whether OSC is off where the camera tools and the avatar's buttons need it, and the words that say so: read from the state alone, below
//! the overlay and the window's pages that both say it (`layers`).

use orbiters_i18n::tr;

/// Where OSC is off, for the camera tools' warning (`CameraNow::osc_off`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum OscOff {
    /// In VRChat (nothing heard from it and its OSCQuery tree listing no value while it runs here).
    Vrchat,
    /// The same, with another program holding VRChat's OSC input port (this one): VRChat may have OSC on and be unable to use it.
    VrchatPortTaken(u16),
    /// In Orbiters' own Settings.
    Orbiters,
}

/// Whether OSC is off where the camera tools need it, from the service's state: never while VRChat does not run here, never from VRChat's
/// camera being closed or still (the service's [`crate::state::OscStatus::vrchat_silent`] does not look at it).
pub fn osc_off_of(snap: &crate::state::Snapshot) -> Option<OscOff> {
    if !snap.vrchat.running {
        return None;
    }
    if !snap.settings.osc.enabled {
        return Some(OscOff::Orbiters);
    }
    snap.osc.vrchat_silent.then_some(snap.osc.vrchat_port_taken.map_or(OscOff::Vrchat, OscOff::VrchatPortTaken))
}

/// The OSC-off line's head, the same in every place it is said (batch 1227 round 7): with OSC off N4N0 neither learns that VRChat's camera is open
/// nor hears the avatar's buttons, nor reaches VRChat's chatbox, so the line names N4N0 and not only the camera tools.
fn osc_off_head(off: OscOff) -> String {
    match off {
        OscOff::Vrchat | OscOff::VrchatPortTaken(_) => tr("N4N0 needs VRChat's OSC").into(),
        OscOff::Orbiters => tr("N4N0 needs OSC").into(),
    }
}

/// The OSC-off line with its whole how-to, in the caption's two lines: where the line has room (under the camera tools, a sheet's head, the
/// Quick Menu's wing in a headset).
pub fn osc_off_words(off: OscOff) -> (String, String) {
    let line = match off {
        OscOff::Vrchat => tr("Turn it on in VRChat: Action Menu, Options, OSC, Enabled. Without it, camera tools and avatar buttons do nothing.").into(),
        OscOff::VrchatPortTaken(port) => tr!("Another program holds port {port}. Close it, then turn OSC off and on: Action Menu, Options, OSC.", port = port),
        OscOff::Orbiters => tr("OSC is off in Orbiters' Settings. Turn it on there and this goes away.").into(),
    };
    (osc_off_head(off), line)
}

/// [`osc_off_words`] where one short line fits (the wheel's caption, a narrow window's strip): the steps alone.
pub fn osc_off_short(off: OscOff) -> (String, String) {
    let line = match off {
        OscOff::Vrchat => tr("In VRChat: Action Menu › Options › OSC › Enabled").into(),
        OscOff::VrchatPortTaken(port) => tr!("Close the program on port {port}, then OSC off and on", port = port),
        OscOff::Orbiters => tr("Turn it on in Orbiters' Settings").into(),
    };
    (osc_off_head(off), line)
}

/// The OSC-off state alone, for the window's status rows ("Action Menu" in the sidebar and on Photos & captures): the how-to is in the
/// row's tip, and with the menus over VRChat.
pub fn osc_off_state(off: OscOff) -> String {
    match off {
        OscOff::Vrchat => tr("OSC off in VRChat").into(),
        OscOff::VrchatPortTaken(port) => tr!("Port {port} taken", port = port),
        OscOff::Orbiters => tr("OSC off").into(),
    }
}
