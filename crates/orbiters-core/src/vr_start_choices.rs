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

/// `keys` without `key`.
pub fn without(keys: &[String], key: &str) -> Vec<String> {
    keys.iter().filter(|k| !k.eq_ignore_ascii_case(key)).cloned().collect()
}

/// The choices once the program behind `key` (at `program`) is off this computer: no tick and no start of it is left, for
/// any entry of the same program (`apps`: SteamVR's list). SteamVR's own switch is asked to be off: it outlives the program.
pub fn forget(vr: &VrStartSettings, apps: &[SteamVrApp], key: &str, program: Option<&std::path::Path>) -> VrStartSettings {
    let is = |p: Option<&std::path::Path>| p.zip(program).is_some_and(|(a, b)| crate::tool_origin::same(a, b));
    let mut keys: Vec<String> = apps.iter().map(|a| (&a.key, a.binary.as_deref())).chain(vr.chosen.iter().map(|c| (&c.key, c.binary.as_deref()))).filter(|(k, p)| k.eq_ignore_ascii_case(key) || is(*p)).map(|(k, _)| k.clone()).collect();
    keys.dedup();
    let mut out = vr.clone();
    out.tools.retain(|t| t.id != key && !is(Some(&t.path)));
    for k in &keys {
        out.chosen.retain(|c| !c.is(k));
        out.desktop_too = without(&out.desktop_too, k);
        out.restored = without(&out.restored, k);
        out.steamvr_pending = with_switch(&out.steamvr_pending, k, false);
    }
    out
}

/// The ticked applications that ran at some time in one run of SteamVR: one of them that does not run any more was closed,
/// and Play in VR does not bring it back in that run.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ran {
    /// SteamVR's server: its PID and its start (Unix seconds).
    pub pid: u32,
    pub since: u64,
    /// When N4N0 first looked in this run.
    pub from: u64,
    pub keys: Vec<String>,
}

/// SteamVR starts its applications within about five seconds; N4N0 looking later than this after SteamVR's start may have
/// missed one that was opened and closed.
const WATCHED_FROM_THE_START: u64 = 30;

/// `ran` with the applications `up` now, in the run of SteamVR `(pid, since)`.
pub fn ran_with(ran: Option<&Ran>, (pid, since): (u32, u64), now: u64, up: &[String]) -> Ran {
    let mut out = ran.filter(|r| (r.pid, r.since) == (pid, since)).cloned().unwrap_or(Ran { pid, since, from: now, keys: Vec::new() });
    for key in up {
        if !out.keys.iter().any(|k| k.eq_ignore_ascii_case(key)) {
            out.keys.push(key.clone());
        }
    }
    out
}

/// Whether Play in VR may start `key` in the run of SteamVR `(pid, since)`: not when it ran in it (it runs, or the person
/// closed it), nor when SteamVR started it by itself (`steamvr_started`: its switch was on before SteamVR started) at a
/// time N4N0 did not look, so that it may have been closed since.
pub fn may_start(ran: Option<&Ran>, run: (u32, u64), key: &str, steamvr_started: bool) -> bool {
    let ran = ran.filter(|r| (r.pid, r.since) == run);
    let watched = ran.is_some_and(|r| r.from <= r.since + WATCHED_FROM_THE_START);
    !ran.is_some_and(|r| r.keys.iter().any(|k| k.eq_ignore_ascii_case(key))) && (watched || !steamvr_started)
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
/// same run of SteamVR. `itself`: applications that opened a moment ago: one that sets its own switch as it opens
/// (VRCVideoCacher does, from a setting of its own) is not the person choosing, and the record stands.
/// - a switch on that N4N0 has no record of is taken as the person's choice;
/// - a switch that agreed with the record earlier in this run of SteamVR and does not now was changed in SteamVR's own
///   settings by the person: the record follows it;
/// - a tick whose switch is found off otherwise was lost: the tick stays and the switch is put back;
/// - a switch found on over an "off" is a choice made in SteamVR while N4N0 did not look: taken;
/// - an application not listed keeps its record untouched.
pub fn observe(vr: &VrStartSettings, apps: &[SteamVrApp], before: Option<&Seen>, itself: &[String]) -> Observed {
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
        let itself = itself.iter().any(|k| k.eq_ignore_ascii_case(&app.key));
        let changed_in_steamvr = !itself && before.is_some_and(|b| b.iter().any(|(k, on)| k.eq_ignore_ascii_case(&app.key) && *on == was));
        let on = was && (app.autolaunch || !changed_in_steamvr) || !was && app.autolaunch && !itself;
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
        // Turned off in SteamVR while N4N0 looked: nothing is left to say about it.
        now.restored = now.restored.iter().filter(|k| now.chosen.iter().any(|c| c.is(k) && c.on)).cloned().collect();
        for s in self.put_back {
            if s.on {
                now.restored = without(&now.restored, &s.key);
                now.restored.push(s.key.clone());
            }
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
        observe(vr, apps, before, &[]).keep(vr, &mut now);
        now
    }

    #[test]
    fn a_switch_lost_from_steamvrs_files_is_put_back_and_the_tick_stays() {
        let vr = after(&VrStartSettings::default(), &[app("a", true), app("b", false)], None);
        assert_eq!((chosen_on(&vr, "A"), chosen_on(&vr, "b")), (Some(true), None), "what SteamVR starts is kept as chosen");
        let lost = after(&vr, &[app("a", false), app("b", false)], None);
        assert_eq!(chosen_on(&lost, "a"), Some(true));
        assert_eq!(lost.steamvr_pending, [Switch { key: "a".into(), on: true }]);
        assert_eq!(lost.restored, ["a"], "said to the person: it may have been turned off in SteamVR");
        let told = VrStartSettings { steamvr_pending: vec![], ..lost };
        assert_eq!(after(&told, &[app("a", true)], None).restored, ["a"], "until they answer");
        let off = after(&told, &[app("a", false)], Some(&seen(&[app("a", true)])));
        assert_eq!((chosen_on(&off, "a"), off.restored.len(), off.steamvr_pending.len()), (Some(false), 0, 0), "turned off in SteamVR while N4N0 looks: followed");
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
    fn a_tool_that_sets_its_own_switch_as_it_opens_changes_no_choice() {
        let mut vr = VrStartSettings { chosen: choose(&[], &app("a", false), false), ..Default::default() };
        observe(&vr.clone(), &[app("a", true)], Some(&seen(&[app("a", false)])), &["A".into()]).keep(&vr.clone(), &mut vr);
        assert_eq!((chosen_on(&vr, "a"), vr.restored.len()), (Some(false), 0), "unticked stays unticked");
        assert_eq!(vr.steamvr_pending, [Switch { key: "a".into(), on: false }]);
        let mut vr = VrStartSettings { chosen: choose(&[], &app("a", true), true), ..Default::default() };
        observe(&vr.clone(), &[app("a", false)], Some(&seen(&[app("a", true)])), &["a".into()]).keep(&vr.clone(), &mut vr);
        assert_eq!(chosen_on(&vr, "a"), Some(true));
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
    fn a_tool_closed_by_hand_is_not_brought_back_in_the_same_run_of_steamvr() {
        let run = (7, 1000);
        // Watched from SteamVR's start: "a" came up and was closed since, "late" never came up.
        let ran = ran_with(None, run, 1010, &[]);
        assert!(may_start(Some(&ran), run, "late", true), "SteamVR did not start it although its switch was on");
        let ran = ran_with(Some(&ran), run, 1025, &["a".into()]);
        let ran = ran_with(Some(&ran), run, 1040, &[]);
        assert!(!may_start(Some(&ran), run, "A", true) && !may_start(Some(&ran), run, "a", false));
        assert!(may_start(Some(&ran), run, "late", false));
        // The next run of SteamVR forgets it.
        let next = (8, 5000);
        assert!(may_start(Some(&ran), next, "a", false));
        assert_eq!(ran_with(Some(&ran), next, 5001, &[]).keys.len(), 0);
        // N4N0 opened an hour into SteamVR's run: what SteamVR started may have been closed since; what was ticked later was not started.
        let ran = ran_with(None, run, 4600, &[]);
        assert!(!may_start(Some(&ran), run, "a", true) && may_start(Some(&ran), run, "a", false));
        assert!(!may_start(None, run, "a", true));
    }

    #[test]
    fn a_program_uninstalled_leaves_no_tick_and_no_neighbour_loses_one() {
        let mut vr = after(&VrStartSettings::default(), &[app("a", true), app("b", true)], None);
        vr.restored = vec!["a".into(), "b".into()];
        vr.desktop_too = vec!["A".into()];
        vr.tools = vec![super::super::OwnTool::at(std::path::Path::new("C:/a.exe"), vec![]), super::super::OwnTool::at(std::path::Path::new("C:/other.exe"), vec![])];
        // By its own entry, and by N4N0's entry of the same program.
        let own = vr.tools[0].id.clone();
        for key in ["a", own.as_str()] {
            let now = forget(&vr, &[app("a", true), app("b", true)], key, Some(std::path::Path::new("C:/a.exe")));
            assert_eq!((chosen_on(&now, "a"), chosen_on(&now, "b")), (Some(false), Some(true)));
            assert_eq!((now.chosen.len(), now.tools.len(), now.desktop_too.len(), now.restored.clone()), (1, 1, 0, vec!["b".to_string()]));
            // SteamVR still lists it for a while: its old switch does not bring the tick back.
            let told = VrStartSettings { steamvr_pending: vec![], ..now };
            assert_eq!(chosen_on(&after(&told, &[app("a", false), app("b", true)], None), "a"), None);
        }
    }

    #[test]
    fn a_press_made_while_the_files_were_read_wins() {
        let was = after(&VrStartSettings::default(), &[app("a", true)], None);
        let found = observe(&was, &[app("a", false)], None, &[]);
        let mut now = was.clone();
        now.chosen = choose(&now.chosen, &app("a", true), false);
        now.steamvr_pending = with_switch(&[], "a", false);
        let pressed = now.clone();
        found.keep(&was, &mut now);
        assert_eq!(now, pressed);
        assert!(steamvr_due(&now, &[app("a", true)]).is_empty());
    }
}
