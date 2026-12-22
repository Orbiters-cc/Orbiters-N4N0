//! What the person ticked among SteamVR's startup applications, kept by N4N0 itself.
//!
//! SteamVR keeps each application's startup switch in a file of its own, and until 0.3.17-nightly.37 that file was the only
//! place a tick lived: whatever wrote or lost it (a restored copy, a test tool, an application registered again) unticked the
//! tool without a word. And SteamVR reads the switch only while it starts, so a tool ticked beside a running SteamVR did not
//! start with the VRChat started next. Here the tick is N4N0's ([`Chosen`]): SteamVR's switch is put back when it was lost,
//! and what SteamVR did not start is started at Play.

use super::{with_switch, SteamVrApp, Switch, VrStartSettings};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// One of SteamVR's startup applications as the person set it, with what it takes to name it and start it when SteamVR does
/// not list it any more.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Chosen {
    pub key: String,
    pub name: String,
    pub binary: Option<PathBuf>,
    pub arguments: String,
    pub steam_app: Option<u32>,
    /// Starts with Play in VR.
    pub on: bool,
}

impl Chosen {
    fn of(app: &SteamVrApp, on: bool) -> Self {
        Chosen { key: app.key.clone(), name: app.name.clone(), binary: app.binary.clone(), arguments: app.arguments.clone(), steam_app: app.steam_app, on }
    }

    fn is(&self, key: &str) -> bool {
        self.key.eq_ignore_ascii_case(key)
    }

    /// As SteamVR's list showed it, for a tool it lists no more.
    pub fn as_app(&self) -> SteamVrApp {
        SteamVrApp { key: self.key.clone(), name: self.name.clone(), binary: self.binary.clone(), arguments: self.arguments.clone(), steam_app: self.steam_app, autolaunch: false }
    }
}

/// The choices with `app` set to `on`, in its place when it has one.
pub fn choose(chosen: &[Chosen], app: &SteamVrApp, on: bool) -> Vec<Chosen> {
    let mut out = chosen.to_vec();
    match out.iter_mut().find(|c| c.is(&app.key)) {
        Some(c) => *c = Chosen::of(app, on),
        None => out.push(Chosen::of(app, on)),
    }
    out
}

/// Whether `key` starts with Play in VR as the person set it: a switch on its way to SteamVR, else N4N0's own record.
/// `None`: never chosen here, SteamVR's switch says.
pub fn chosen_on(vr: &VrStartSettings, key: &str) -> Option<bool> {
    let waiting = vr.steamvr_pending.iter().rev().find(|s| s.key.eq_ignore_ascii_case(key)).map(|s| s.on);
    waiting.or_else(|| vr.chosen.iter().find(|c| c.is(key)).map(|c| c.on))
}

/// SteamVR's switches as read, by application.
pub type Seen = Vec<(String, bool)>;

pub fn seen(apps: &[SteamVrApp]) -> Seen {
    apps.iter().map(|a| (a.key.clone(), a.autolaunch)).collect()
}

/// The outcome of [`observe`]: the record to keep, and the switches SteamVR lost.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Observed {
    pub chosen: Vec<Chosen>,
    pub put_back: Vec<Switch>,
}

/// SteamVR's switches (`apps`, as read now) against the person's choices. `before`: the same switches as read earlier in the
/// same run of SteamVR.
/// - a switch on that N4N0 has no record of is taken as the person's choice;
/// - a switch that agreed with the record earlier in this run of SteamVR and does not now was changed in SteamVR's own
///   settings by the person: the record follows it;
/// - a tick whose switch is found off otherwise was lost: the tick stays and the switch is put back;
/// - a switch found on over an "off" is a choice made in SteamVR while N4N0 did not look: taken;
/// - an application not listed keeps its record untouched.
pub fn observe(vr: &VrStartSettings, apps: &[SteamVrApp], before: Option<&Seen>) -> Observed {
    let mut out = Observed { chosen: vr.chosen.clone(), put_back: Vec::new() };
    for app in apps {
        if vr.steamvr_pending.iter().any(|s| s.key.eq_ignore_ascii_case(&app.key)) {
            continue;
        }
        let Some(at) = out.chosen.iter().position(|c| c.is(&app.key)) else {
            if app.autolaunch {
                out.chosen.push(Chosen::of(app, true));
            }
            continue;
        };
        let was = out.chosen[at].on;
        let changed_in_steamvr = before.is_some_and(|b| b.iter().any(|(k, on)| k.eq_ignore_ascii_case(&app.key) && *on == was));
        let on = was && (app.autolaunch || !changed_in_steamvr) || !was && app.autolaunch;
        if on != app.autolaunch {
            out.put_back.push(Switch { key: app.key.clone(), on });
        }
        out.chosen[at] = Chosen::of(app, on);
    }
    out
}

impl Observed {
    /// Into the settings as they are now: a choice made since `was` was read stays.
    pub fn keep(self, was: &VrStartSettings, now: &mut VrStartSettings) {
        if now.chosen != was.chosen || now.steamvr_pending != was.steamvr_pending {
            return;
        }
        now.chosen = self.chosen;
        for s in self.put_back {
            now.steamvr_pending = with_switch(&now.steamvr_pending, &s.key, s.on);
        }
    }
}

/// SteamVR's applications to have running after Play in VR: everything ticked, listed or not, with whether SteamVR lists it.
pub fn steamvr_due(vr: &VrStartSettings, apps: &[SteamVrApp]) -> Vec<(SteamVrApp, bool)> {
    let listed = apps.iter().filter(|a| chosen_on(vr, &a.key).unwrap_or(a.autolaunch)).map(|a| (a.clone(), true));
    let gone = vr.chosen.iter().filter(|c| chosen_on(vr, &c.key) == Some(true) && !apps.iter().any(|a| c.is(&a.key))).map(|c| (c.as_app(), false));
    listed.chain(gone).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(key: &str, on: bool) -> SteamVrApp {
        SteamVrApp { key: key.into(), name: format!("{key} name"), binary: Some(PathBuf::from(format!("C:/{key}.exe"))), arguments: String::new(), steam_app: None, autolaunch: on }
    }

    fn after(vr: &VrStartSettings, apps: &[SteamVrApp], before: Option<&Seen>) -> VrStartSettings {
        let mut now = vr.clone();
        observe(vr, apps, before).keep(vr, &mut now);
        now
    }

    #[test]
    fn a_switch_lost_from_steamvrs_files_is_put_back_and_the_tick_stays() {
        let vr = after(&VrStartSettings::default(), &[app("a", true), app("b", false)], None);
        assert_eq!((chosen_on(&vr, "A"), chosen_on(&vr, "b")), (Some(true), None), "what SteamVR starts is kept as chosen");
        let lost = after(&vr, &[app("a", false), app("b", false)], None);
        assert_eq!(chosen_on(&lost, "a"), Some(true));
        assert_eq!(lost.steamvr_pending, [Switch { key: "a".into(), on: true }]);
    }

    #[test]
    fn a_switch_turned_off_in_steamvr_itself_is_the_persons() {
        let vr = after(&VrStartSettings::default(), &[app("a", true)], None);
        let now = after(&vr, &[app("a", false)], Some(&seen(&[app("a", true)])));
        assert_eq!(chosen_on(&now, "a"), Some(false));
        assert!(now.steamvr_pending.is_empty());
        let again = after(&now, &[app("a", true)], None);
        assert_eq!(chosen_on(&again, "a"), Some(true), "turned on there: taken too");
    }

    #[test]
    fn a_tool_not_listed_any_more_keeps_its_tick_and_is_still_due() {
        let vr = after(&VrStartSettings::default(), &[app("a", true), app("b", true)], None);
        let now = after(&vr, &[app("b", true)], None);
        assert_eq!(now.chosen, vr.chosen);
        let due: Vec<_> = steamvr_due(&now, &[app("b", true)]).into_iter().map(|(a, listed)| (a.name, listed)).collect();
        assert_eq!(due, [("b name".to_string(), true), ("a name".to_string(), false)]);
        assert_eq!(chosen_on(&after(&now, &[app("a", false), app("b", true)], None), "a"), Some(true), "back again, still ticked");
    }

    #[test]
    fn a_press_made_while_the_files_were_read_wins() {
        let was = after(&VrStartSettings::default(), &[app("a", true)], None);
        let found = observe(&was, &[app("a", false)], None);
        let mut now = was.clone();
        now.chosen = choose(&now.chosen, &app("a", true), false);
        now.steamvr_pending = with_switch(&[], "a", false);
        let pressed = now.clone();
        found.keep(&was, &mut now);
        assert_eq!(now, pressed);
        assert!(steamvr_due(&now, &[app("a", true)]).is_empty());
    }
}
