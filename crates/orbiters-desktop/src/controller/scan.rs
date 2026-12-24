//! Scan: a recording during which VRChat's camera (`/usercamera/Pose`, as for a 3D picture) flies a path planned for
//! reconstruction, then comes back where it was. First a slow turn looking a little down, so the depth frames show what
//! is near; then three rings around where it started (scan/rings.rs) or, with `world_map::SCANS_BY_THE_MAP` on, by the live
//! map of the place: through free space joined to the player, to where the most is still unseen or was seen from one side
//! only, until little new is left. The reconstruction starts once the recording is saved.

use orbiters_core::locks::*;
use super::{world_map, NoticeKind, Shared};
use crate::state::CaptureState;
use orbiters_i18n::tr;
use orbiters_world_map::recording::{self, LiveDepth};
use orbiters_world_map::Limits;
use std::path::PathBuf;
use std::time::{Duration, Instant};

mod rings;

/// Poses a second.
const RATE_HZ: u32 = 90;
/// After the recording started, before the camera moves: Spout and the kit's first frames.
const SETTLE: Duration = Duration::from_millis(700);
/// Slow enough for sharp frames and many keyframes.
const MAX_SPEED: f32 = 1.0;
const MAX_TURN: f32 = 60.0;
/// How long the camera explores at most, seconds: it ends sooner once little new is left to see.
const EXPLORE_S: f32 = 45.0;
/// From a frame to its depth in the recording's folder.
const DEPTH_LATENCY: Duration = Duration::from_millis(300);

/// Eases in and out.
fn smooth(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

/// Poses are VRChat's: x, y, z in metres, then pitch, yaw, roll in degrees (Unity's conventions: +Y up, a positive
/// pitch looks down, yaw 0 looks along +Z and turns towards +X).
struct Flight {
    poses: Vec<[f32; 6]>,
}

impl Flight {
    fn last(&self) -> [f32; 6] {
        *self.poses.last().expect("starts with a pose")
    }

    /// To `to`, eased, no faster than [`MAX_SPEED`] and [`MAX_TURN`] (yaw as given: several turns are turned).
    fn move_to(&mut self, to: [f32; 6], at_least: f32) {
        let from = self.last();
        let distance = ((to[0] - from[0]).powi(2) + (to[1] - from[1]).powi(2) + (to[2] - from[2]).powi(2)).sqrt();
        let turn = (to[3] - from[3]).abs().max((to[4] - from[4]).abs());
        // Easing peaks at 1.5 × the mean speed.
        let seconds = (1.5 * distance / MAX_SPEED).max(1.5 * turn / MAX_TURN).max(at_least);
        let n = ((seconds * RATE_HZ as f32).round() as usize).max(1);
        for i in 1..=n {
            let t = smooth(i as f32 / n as f32);
            self.poses.push(std::array::from_fn(|k| from[k] + (to[k] - from[k]) * t));
        }
    }
}

/// The look-around before the scan: a slow turn from `start`, looking 22° down (with VRChat's 47° camera, the floor
/// from a metre and a half out to the horizon), back to the starting heading.
pub fn look_around(start: [f32; 6]) -> Vec<[f32; 6]> {
    let mut f = Flight { poses: vec![start] };
    let [x, y, z, _, yaw, roll] = start;
    f.move_to([x, y, z, 22.0, yaw, roll], 0.0);
    f.move_to([x, y, z, 22.0, yaw + 360.0, roll], 0.0);
    f.move_to([x, y, z, start[3], yaw + 360.0, roll], 0.0);
    f.poses
}

/// A scan waiting for its recording to be saved.
#[derive(Default)]
pub struct ScanRuntime {
    pub(super) recording: bool,
}

impl super::Controller {
    /// Scans the place around VRChat's camera where it stands now.
    pub fn take_scan(self: &Shared) -> anyhow::Result<()> {
        anyhow::ensure!(self.snapshot.locked().vrchat.running, "{}", tr("Start VRChat and open its camera first."));
        self.ensure_capture_idle()?;
        self.person_takes_camera();
        // A camera not moved since the app started has sent no pose: VRChat's tree has it.
        self.learn_camera_pose();
        let (pose, smooth, eye_height) = {
            let osc = self.osc_values.locked();
            let pose = osc.latest.get(super::burst::POSE).map(|(v, _)| super::burst::floats(v)).filter(|v| v.len() == 6 && v.iter().any(|f| *f != 0.0));
            let smooth = osc.latest.get(super::burst::SMOOTH).and_then(|(v, _)| v.first().map(orbiters_core::osc::OscValue::truthy));
            let eye_height = osc.latest.get("/avatar/eyeheight").and_then(|(v, _)| super::burst::floats(v).first().copied());
            (pose, smooth, eye_height)
        };
        let pose = self.pose_to_begin(pose)?;
        // The recording this scan started, its number issued with the start, its flag set under the start gate when the
        // start is accepted: everything the scan does later is for it alone (C-2, verify-controller).
        // Its flag taken back by the start itself if it fails once accepted (a refused request clears nothing).
        let owner = self.start_capture_owned(
            super::CapturePurpose::Short,
            || self.scan.locked().recording = true,
            || self.scan.locked().recording = false,
        )?;
        let ctl = self.clone();
        let flight = std::thread::Builder::new().name("scan".into()).spawn(move || {
            let started = Instant::now();
            while ctl.snapshot.locked().capture.state != CaptureState::Recording {
                if started.elapsed() > Duration::from_secs(8) || !ctl.owns_recording(owner) {
                    // Its flag, and a start still under way after 8 s (it would become a recording nobody flies or
                    // stops), only while no other recording began: that one may be a scan of its own.
                    ctl.give_up_start_of(owner, || ctl.scan.locked().recording = false);
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            let session = ctl.snapshot.locked().capture.session_dir.clone();
            let Some(pose) = pose.or_else(|| ctl.pose_of_recording(owner, session.as_deref(), super::burst::POSE_WAIT)) else {
                ctl.say_move_the_camera(owner);
                ctl.give_up_start_of(owner, || ctl.scan.locked().recording = false);
                return;
            };
            std::thread::sleep(SETTLE);
            let send = |address: &str, args: Vec<rosc::OscType>| {
                let _ = ctl.with_osc(|o| o.send(address, args));
            };
            let fly = |poses: &[[f32; 6]]| {
                let tick = Duration::from_secs_f32(1.0 / RATE_HZ as f32);
                let begin = Instant::now();
                for (i, p) in poses.iter().enumerate() {
                    {
                        // Checked and sent under the start gate: no other recording can begin in between.
                        let _gate = ctl.capture_start_gate.locked();
                        if !ctl.owns_recording(owner) {
                            return false;
                        }
                        // N4N0's camera rig follows in the same bundle (controller/rig.rs).
                        ctl.place_rig(Some((super::burst::POSE.to_string(), p.iter().map(|v| rosc::OscType::Float(*v)).collect())), p);
                    }
                    if let Some(wait) = (tick * (i as u32 + 1)).checked_sub(begin.elapsed()) {
                        std::thread::sleep(wait);
                    }
                }
                true
            };
            // Smoothing would trail the path behind.
            {
                let _gate = ctl.capture_start_gate.locked();
                if !ctl.owns_recording(owner) {
                    return;
                }
                send(super::burst::SMOOTH, vec![rosc::OscType::Bool(false)]);
            }
            let flown = ctl.flight_begins(owner);
            let mut done = fly(&look_around(pose));
            let session = ctl.snapshot.locked().capture.session_dir.clone();
            if done && !world_map::SCANS_BY_THE_MAP {
                // A coverage map with the look-around's depth in it (the worker sends one a second).
                std::thread::sleep(Duration::from_millis(1200));
                let map = ctl.snapshot.locked().capture.coverage.clone();
                done = fly(&rings::rings(pose, map.as_ref()));
            } else if let Some(dir) = session.filter(|_| done) {
                std::thread::sleep(DEPTH_LATENCY);
                let mut live = LiveDepth::new(&dir);
                let mut depth = Vec::new();
                live.each(|record, layout, codes| depth.extend(recording::depth_frame(record, layout, codes)));
                let mut explorer = world_map::explorer(pose, ctl.hips_now(), eye_height, Limits::scan(EXPLORE_S), RATE_HZ, &depth);
                done = world_map::run(&mut explorer, live, RATE_HZ, fly);
            }
            {
                // The camera goes back where it was, also after a scan stopped early, unless another recording
                // began since: that one's camera is not the scan's to move.
                let _gate = ctl.capture_start_gate.locked();
                if ctl.capture_serial.load(std::sync::atomic::Ordering::Acquire) == owner {
                    send(super::burst::POSE, pose.iter().map(|v| rosc::OscType::Float(*v)).collect());
                    if let Some(smooth) = smooth.filter(|s| *s) {
                        send(super::burst::SMOOTH, vec![rosc::OscType::Bool(smooth)]);
                    }
                }
            }
            // A moment after its last pose: VRChat's sticks walk again.
            drop(flown);
            if done {
                ctl.stop_recording_of(owner);
            }
        });
        if let Err(e) = flight {
            // The recording was accepted, but nothing would fly it or end it: it ends here, as an ordinary one (no
            // flight: nothing of it is a scan to reconstruct).
            self.give_up_start_of(owner, || self.scan.locked().recording = false);
            return Err(e.into());
        }
        Ok(())
    }

    /// A scan's recording was saved (the caller took its flag before the state went Idle): it goes on to its
    /// reconstruction.
    pub(super) fn scan_saved(self: &Shared, session: Option<PathBuf>) {
        let Some(dir) = session else { return };
        let made = self.make_fastest(dir, false);
        if let Ok(super::make_where::Goes::Away(computer)) = &made {
            return self.notify(NoticeKind::Success, super::make_where::taken(computer.as_deref()));
        }
        match made.map(|goes| goes == super::make_where::Goes::Waits) {
            Ok(false) => self.notify(NoticeKind::Success, tr("Scan recorded: it is being reconstructed.")),
            Ok(true) => self.notify(NoticeKind::Success, tr!("Scan recorded: its reconstruction starts {when}.", when = tr(self.reconstruction_waits_for()))),
            Err(e) => self.notify(NoticeKind::Warning, tr!("Scan recorded, not reconstructed: {error}", error = e)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Looking along +X (yaw 90) at eye height 1.6 m, slightly down.
    pub(super) const POSE: [f32; 6] = [1.0, 1.6, 0.0, 10.0, 90.0, 0.0];

    pub(super) fn smooth_all_along(poses: &[[f32; 6]]) {
        for w in poses.windows(2) {
            let d = ((w[1][0] - w[0][0]).powi(2) + (w[1][1] - w[0][1]).powi(2) + (w[1][2] - w[0][2]).powi(2)).sqrt();
            // 90 poses a second: at most 1.5 × the speed and turn limits.
            assert!(d <= 1.5 * MAX_SPEED / RATE_HZ as f32 + 1e-3, "{d} m between {w:?}");
            assert!(
                (w[1][4] - w[0][4]).abs() <= 1.5 * MAX_TURN / RATE_HZ as f32 + 0.2 && (w[1][3] - w[0][3]).abs() <= 1.5 * MAX_TURN / RATE_HZ as f32 + 0.2,
                "{w:?}"
            );
        }
    }

    #[test]
    fn look_around_turns_once_looking_down_and_comes_back() {
        let poses = look_around(POSE);
        smooth_all_along(&poses);
        let last = poses.last().unwrap();
        assert!((last[4] - POSE[4] - 360.0).abs() < 1e-3 && (last[3] - POSE[3]).abs() < 1e-3);
        assert!(poses.iter().all(|p| p[..3] == POSE[..3]));
        assert!(poses.iter().any(|p| (p[3] - 22.0).abs() < 1e-3));
    }

    /// C-2: a scan whose recording was stopped, followed by another recording, neither stops nor flies that one: its
    /// late Stop (after its last pose) is for its own recording only.
    #[test]
    fn an_old_scan_never_stops_the_next_recording() {
        use orbiters_core::protocol::WorkerCommand;
        use std::sync::atomic::Ordering;
        let ctl = super::super::Controller::new(orbiters_core::settings::Settings::default());
        *ctl.test_commands.lock().unwrap() = Some(Vec::new());
        let stops = |ctl: &super::super::Shared| ctl.test_commands.lock().unwrap().as_ref().unwrap().iter().filter(|c| matches!(c, WorkerCommand::Stop)).count();
        // The scan's recording.
        ctl.capture_serial.store(4, Ordering::Release);
        ctl.update(|s| s.capture.state = CaptureState::Recording);
        let old = ctl.capture_serial.load(Ordering::Acquire);
        assert!(ctl.owns_recording(old));
        // Stopped by the person, then another recording starts before the scan's thread wakes.
        ctl.update(|s| s.capture.state = CaptureState::Idle);
        assert!(!ctl.owns_recording(old), "an ended recording is no scan's");
        ctl.capture_serial.fetch_add(1, Ordering::AcqRel);
        ctl.update(|s| s.capture.state = CaptureState::Recording);
        let generation = ctl.stop_generation.load(Ordering::Acquire);
        ctl.stop_recording_of(old);
        assert_eq!(stops(&ctl), 0, "the old scan sent no Stop");
        assert_eq!(ctl.stop_generation.load(Ordering::Acquire), generation, "nor ended the new recording's generation");
        assert!(!ctl.owns_recording(old), "nor may it fly that recording's camera");
        // A scan stops its own recording.
        let new = ctl.capture_serial.load(Ordering::Acquire);
        ctl.stop_recording_of(new);
        assert_eq!(stops(&ctl), 1);
    }
}
