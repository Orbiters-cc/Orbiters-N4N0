//! What the update button says and does, for both that have one: beside the app's name in the window (`App::update_button`) and in the
//! head of the Quick Menu's tiles (`overlay::orbit`, `Zone::QmUpdate`). One reading of the service's state ([`now`]); each has the words
//! for where it is.

use crate::state::{Snapshot, UpdateState, UpdateStatus};
use crate::update_pending::PendingUpdate;
use orbiters_i18n::{mark, tr, tr_ctx};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Restarting into it.
    Restarting,
    Downloading,
    /// It installs by itself once the running work ends.
    Waiting,
    /// Windows would not run its setup.
    SetupBlocked,
    /// The app is where no update can replace it ([`crate::state::UpdateStatus::to_move`]).
    ToMove,
    Ready,
    /// Nothing to install: Windows blocks a part of the app (the window alone says it).
    PartBlocked,
    /// Its download stopped on an error (the menus alone say it: the window has it in Settings, About).
    DownloadFailed,
}

/// The button, as it is now.
#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    pub kind: Kind,
    pub label: &'static str,
    /// What pointing at it says.
    pub tip: String,
    /// How far its download is (0 to 1).
    pub fraction: Option<f32>,
}

impl Offer {
    /// It leads to the trouble rather than to the update: the warning's tone.
    pub fn warns(&self) -> bool {
        matches!(self.kind, Kind::PartBlocked | Kind::DownloadFailed | Kind::ToMove)
    }
}

/// The update as the service has it, with what was just asked of it (`pending`): its kind and its version. None when there is none.
pub fn now<'a>(update: &'a UpdateStatus, pending: Option<&'a PendingUpdate>) -> Option<(Kind, &'a str)> {
    Some(match (&update.state, pending) {
        (UpdateState::Restarting { version, .. }, _) | (_, Some(PendingUpdate::Restarting { version, .. })) => (Kind::Restarting, version),
        (UpdateState::Downloading { version, .. }, _) => (Kind::Downloading, version),
        (UpdateState::Ready { version, .. }, _) if update.to_move => (Kind::ToMove, version),
        (UpdateState::Ready { version, .. }, _) if update.restart_when_idle => (Kind::Waiting, version),
        (_, Some(PendingUpdate::Deferring { version, .. })) => (Kind::Waiting, version),
        (UpdateState::Ready { version, blocked: true, .. }, _) => (Kind::SetupBlocked, version),
        (UpdateState::Ready { version, .. }, _) => (Kind::Ready, version),
        _ => return None,
    })
}

/// What a press on a ready update asks for right now, shown at once: a restart, or to wait for the running work.
pub fn pressed(snap: &Snapshot, version: &str) -> PendingUpdate {
    let (version, since) = (version.to_string(), std::time::Instant::now());
    if snap.busy_with().is_some() { PendingUpdate::Deferring { version, since } } else { PendingUpdate::Restarting { version, since } }
}

/// The words both have for `kind`.
fn shared(snap: &Snapshot, kind: Kind, version: &str) -> (&'static str, String) {
    match kind {
        Kind::Restarting => (tr("Updating…"), tr!("Starting update {version}…", version = version)),
        Kind::Downloading => (tr("Update"), tr!("Downloading version {version}: {percent} %", version = version, percent = format!("{:.0}", fraction(snap).unwrap_or(0.0) * 100.0))),
        Kind::Waiting => {
            let work = tr(snap.busy_with().unwrap_or(mark("the running work")));
            (tr("Waiting"), tr!("Version {version} installs once {work} ends (Settings, About)", version = version, work = work))
        }
        Kind::SetupBlocked => (tr("Update"), tr!("Windows blocked the setup of version {version}: Settings, About says what can be done", version = version)),
        Kind::ToMove => (tr("Update"), crate::controller::update::to_move_notice(version)),
        Kind::Ready => {
            let first = notes(snap).lines().map(str::trim).find(|l| !l.is_empty()).map(|l| format!("\n{l}")).unwrap_or_default();
            (tr("Update"), match snap.busy_with() {
                Some(work) => tr!("Version {version} is ready: it installs once {work} ends{first}", version = version, work = tr(work), first = first),
                None => tr!("Version {version} is ready: Orbiters - N4N0 restarts to install it{first}", version = version, first = first),
            })
        }
        Kind::PartBlocked | Kind::DownloadFailed => ("", String::new()),
    }
}

fn fraction(snap: &Snapshot) -> Option<f32> {
    if let UpdateState::Downloading { fraction, .. } = snap.update.state { Some(fraction) } else { None }
}

fn notes(snap: &Snapshot) -> &str {
    if let UpdateState::Ready { notes, .. } = &snap.update.state { notes } else { "" }
}

/// The window's button. Up to date, a part of the app that Windows blocks is said in the same place.
pub fn in_the_window(snap: &Snapshot, pending: Option<&PendingUpdate>) -> Option<Offer> {
    let Some((kind, version)) = now(&snap.update, pending) else {
        let parts = &snap.update.blocked_parts;
        return (!parts.is_empty()).then(|| Offer { kind: Kind::PartBlocked, label: tr("Blocked"), tip: blocked_tip(parts), fraction: None });
    };
    let (label, tip) = shared(snap, kind, version);
    Some(Offer { kind, label, tip, fraction: fraction(snap).filter(|_| kind == Kind::Downloading) })
}

pub fn blocked_tip(parts: &[crate::state::BlockedPart]) -> String {
    let lines: Vec<String> = parts.iter().map(|p| p.means()).collect();
    tr!("Windows blocked parts of Orbiters - N4N0:\n{parts}\nSettings, About says what can be done.", parts = lines.join("\n"))
}

/// How coarsely the menus say a download's progress: they are painted again at each step.
const STEPS: f32 = 20.0;

/// The menus' button; `armed`: pressed once, waiting for its second press. In a game no single press may take N4N0 away.
pub fn in_the_menus(snap: &Snapshot, pending: Option<&PendingUpdate>, armed: bool) -> Option<Offer> {
    let Some((kind, version)) = now(&snap.update, pending) else {
        let version = snap.update.download_failed.as_ref().filter(|_| matches!(snap.update.state, UpdateState::Failed { .. } | UpdateState::Checking))?;
        let tip = tr!("Version {version} was not downloaded: see Settings, About", version = version);
        return Some(Offer { kind: Kind::DownloadFailed, label: tr_ctx("update button", "Update failed"), tip, fraction: None });
    };
    let (mut label, mut tip) = shared(snap, kind, version);
    let mut far = None;
    match kind {
        Kind::Downloading => {
            let step = (fraction(snap).unwrap_or(0.0).clamp(0.0, 1.0) * STEPS).floor() / STEPS;
            tip = tr!("Downloading version {version}: {percent} %", version = version, percent = format!("{:.0}", step * 100.0));
            far = Some(step);
        }
        // (Shorter than the window's where a language needs it: the tiles are narrow.)
        Kind::Restarting => label = tr_ctx("update button", "Updating…"),
        Kind::SetupBlocked => {
            label = tr("Update blocked");
            tip = tr!("Windows blocked version {version}: see Settings, About", version = version);
        }
        Kind::ToMove => tip = tr!("Version {version} is ready: see Settings, About", version = version),
        Kind::Waiting => tip = tr!("Version {version} installs once {work} ends", version = version, work = tr(snap.busy_with().unwrap_or(mark("the running work")))),
        Kind::Ready => {
            if armed {
                label = tr("Update now?");
            }
            tip = match snap.busy_with() {
                Some(work) => tr!("Version {version} is ready: it installs once {work} ends{first}", version = version, work = tr(work), first = String::new()),
                None => tr!("Version {version}: N4N0 closes and is back here in a few seconds", version = version),
            };
        }
        _ => {}
    }
    Some(Offer { kind, label, tip, fraction: far })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn with(state: UpdateState) -> Snapshot {
        let mut snap = Snapshot::new(orbiters_core::settings::Settings::default());
        snap.update.enabled = true;
        snap.update.state = state;
        snap
    }

    fn ready(blocked: bool) -> UpdateState {
        UpdateState::Ready { version: "0.4.0".into(), notes: "First line\nSecond".into(), older: false, blocked }
    }

    #[test]
    fn the_window_and_the_menus_read_the_same_update() {
        let restarting = PendingUpdate::Restarting { version: "0.4.0".into(), since: Instant::now() };
        let deferring = PendingUpdate::Deferring { version: "0.4.0".into(), since: Instant::now() };
        let mut waits = with(ready(false));
        waits.update.restart_when_idle = true;
        let downloading = with(UpdateState::Downloading { version: "0.4.0".into(), fraction: 0.437 });
        for (snap, pending, kind) in [
            (&with(ready(false)), None, Kind::Ready),
            (&with(ready(true)), None, Kind::SetupBlocked),
            (&with(ready(false)), Some(&restarting), Kind::Restarting),
            (&with(ready(false)), Some(&deferring), Kind::Waiting),
            (&waits, None, Kind::Waiting),
            (&downloading, None, Kind::Downloading),
            (&with(UpdateState::Restarting { version: "0.4.0".into(), notes: String::new(), older: false }), None, Kind::Restarting),
        ] {
            let (window, menus) = (in_the_window(snap, pending).unwrap(), in_the_menus(snap, pending, false).unwrap());
            assert_eq!((window.kind, menus.kind), (kind, kind));
            assert!(window.tip.contains("0.4.0") && menus.tip.contains("0.4.0"), "{window:?} {menus:?}");
        }
        for state in [UpdateState::Idle, UpdateState::Checking, UpdateState::Failed { message: "no feed".into() }] {
            let snap = with(state);
            assert_eq!((in_the_window(&snap, None), in_the_menus(&snap, None, true)), (None, None), "nothing where there is no update");
        }
    }

    #[test]
    fn a_part_windows_blocks_is_the_window_s_and_a_failed_download_the_menus() {
        let mut snap = with(UpdateState::Idle);
        snap.update.blocked_parts = vec![crate::state::BlockedPart::Voice];
        assert_eq!(in_the_window(&snap, None).unwrap().kind, Kind::PartBlocked);
        assert_eq!(in_the_menus(&snap, None, false), None);
        let mut snap = with(UpdateState::Failed { message: "timed out".into() });
        snap.update.download_failed = Some("0.4.0".into());
        assert_eq!(in_the_window(&snap, None), None);
        let failed = in_the_menus(&snap, None, false).unwrap();
        assert!(failed.kind == Kind::DownloadFailed && failed.warns() && failed.tip.contains("0.4.0"));
    }

    /// The menus are painted again only as what they say changes: a download takes at most twenty-one looks, whatever the service tells.
    #[test]
    fn a_download_is_said_in_coarse_steps_in_the_menus() {
        let mut said: Vec<Offer> = Vec::new();
        for i in 0..=1000 {
            let snap = with(UpdateState::Downloading { version: "0.4.0".into(), fraction: i as f32 / 1000.0 });
            let offer = in_the_menus(&snap, None, false).unwrap();
            if said.last() != Some(&offer) {
                said.push(offer);
            }
        }
        assert_eq!(said.len(), 21);
        assert_eq!((said[0].fraction, said[20].fraction), (Some(0.0), Some(1.0)));
    }

    #[test]
    fn the_first_press_asks_and_running_work_is_waited_for() {
        let mut snap = with(ready(false));
        let asks = in_the_menus(&snap, None, true).unwrap();
        assert_ne!(asks.label, in_the_menus(&snap, None, false).unwrap().label);
        assert!(matches!(pressed(&snap, "0.4.0"), PendingUpdate::Restarting { .. }));
        snap.capture.state = crate::state::CaptureState::Recording;
        assert!(matches!(pressed(&snap, "0.4.0"), PendingUpdate::Deferring { .. }));
        let waits = in_the_menus(&snap, None, false).unwrap();
        assert!(waits.tip.contains(tr("the recording")), "{waits:?}");
    }
}
