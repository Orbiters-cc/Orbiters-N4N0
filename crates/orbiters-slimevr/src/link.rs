//! One conversation with the server, as the headset's driver and as its window at once.

use crate::{
    server::Changed,
    wire::{self, Stream},
};
use orbiters_trackers::{point_serial, record::Mounting, Battery, Part, Pose, Quat, Source, Speed, State, Tracker, Vec3};
use solarxr_protocol::{
    data_feed::{server::ResetAvailability, DataFeedUpdate},
    datatypes::{math, BodyPart, Bone, DeviceOrigin, TrackerStatus},
    driver_protocol::*,
    rpc::*,
};
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::*};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{Arc, PoisonError};
use std::time::{Duration, Instant};

/// What the server tells.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The headset and the hands may be told ([`Link::place`]).
    Ready,
    /// Wi-Fi trackers that call and were never accepted, all of them each time: the answer is [`Link::accept`] or [`Link::ignore`].
    Calling(Vec<String>),
    /// The person's trackers, whenever something of them is another.
    Sensors(Vec<Sensor>),
    /// Which resets the server would do now. A full one it always does; one it would not do it passes over without a word.
    CanReset {
        direction: bool,
        mounting: bool,
    },
    Reset {
        kind: Reset,
        step: Step,
    },
    Body(Body),
    /// The last one.
    Ended(Ended),
}

/// The finished body at one moment: some 300 a second while the person moves, ten while they stand still.
#[derive(Clone, Debug, PartialEq)]
pub struct Body {
    /// What the game may get: a point for each place that a sensor speaks for, and no others.
    pub points: Vec<Tracker>,
    /// The top of the neck, which VRChat's OSC wants as the head.
    pub head: Option<Pose>,
}

/// One of SlimeVR's trackers as the person wears it. It only knows how it is turned, so it has no pose.
#[derive(Clone, Debug, PartialEq)]
pub struct Sensor {
    /// Its serial is the one of its record. (The server does not name the sensors of one device: they are counted in its order. The
    /// folder has them for certain.)
    pub tracker: Tracker,
    pub mounting: Mounting,
    /// The server's number for it until it ends.
    number: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reset {
    /// Standing straight, looking ahead.
    Full,
    /// Which way is ahead, alone.
    Direction,
    /// How each tracker sits on the body: leaning forward with bent knees, after a full one.
    Mounting,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Counting { passed: Duration, of: Duration },
    Done,
    Cancelled,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// The server went, or [`Link`] was dropped.
    Closed,
    /// It would not have us as its driver.
    Refused,
    /// It does not speak the version this was made for.
    Misread,
}

const HEADSET: [(&str, &str, BodyPart); 3] = [
    ("n4n0-head", "N4N0 Headset", BodyPart::HEAD),
    // (The server knows how a hand holds each controller by these names, and takes the Quest 3's for all it does not know.)
    ("n4n0-left", "Meta Quest 3 (Left Controller)", BodyPart::LEFT_HAND),
    ("n4n0-right", "Meta Quest 3 (Right Controller)", BodyPart::RIGHT_HAND),
];
/// The numbers of the requests that add them.
const ADDS: u32 = 10;

/// Each point for the game: the bone whose end it is, and the sensors that speak for it, the nearest first. SlimeVR's own rule
/// (`routing.kt`): a place no sensor speaks for is a guess, and VRChat does better without.
const POINTS: [(Part, BodyPart, &[Part]); 8] = {
    use Part::*;
    [
        (Hip, BodyPart::HIP, &[Hip, LowerWaist, UpperWaist, LowerChest, UpperChest]),
        (LeftFoot, BodyPart::LEFT_FOOT, &[LeftFoot, LeftLowerLeg, LeftUpperLeg]),
        (RightFoot, BodyPart::RIGHT_FOOT, &[RightFoot, RightLowerLeg, RightUpperLeg]),
        (LeftKnee, BodyPart::LEFT_UPPER_LEG, &[LeftUpperLeg]),
        (RightKnee, BodyPart::RIGHT_UPPER_LEG, &[RightUpperLeg]),
        (UpperChest, BodyPart::UPPER_CHEST, &[UpperChest, LowerChest]),
        (LeftElbow, BodyPart::LEFT_UPPER_ARM, &[LeftUpperArm, LeftLowerArm]),
        (RightElbow, BodyPart::RIGHT_UPPER_ARM, &[RightUpperArm, RightLowerArm]),
    ]
};

/// Ours for theirs, and back. SlimeVR's sensors are never worn on a joint: a joint is the bone above it.
pub(crate) fn part_of(part: Part) -> BodyPart {
    let name = match part {
        Part::LeftElbow => Part::LeftUpperArm,
        Part::RightElbow => Part::RightUpperArm,
        Part::LeftKnee => Part::LeftUpperLeg,
        Part::RightKnee => Part::RightUpperLeg,
        Part::LeftWrist => Part::LeftLowerArm,
        Part::RightWrist => Part::RightLowerArm,
        Part::LeftAnkle => Part::LeftLowerLeg,
        Part::RightAnkle => Part::RightLowerLeg,
        other => other,
    }
    .name();
    BodyPart::ENUM_VALUES.iter().copied().find(|b| b.variant_name().is_some_and(|n| n.eq_ignore_ascii_case(name))).unwrap_or(BodyPart::NONE)
}

fn part_from(part: BodyPart) -> Option<Part> {
    Part::named(&part.variant_name()?.to_lowercase())
}

/// The server's numbers of the headset and the hands; 0: not added yet.
type Numbers = Arc<[AtomicU32; 3]>;

/// Speaks to the server until it is dropped. Nothing here waits for an answer: what came of it is told as an [`Event`].
pub struct Link {
    out: SyncSender<Vec<u8>>,
    stream: Stream,
    numbers: Numbers,
    seen: [AtomicBool; 3],
    changed: Changed,
}

pub(crate) fn connect(
    stream: Stream,
    changed: Changed,
    clock: impl Fn() -> i64 + Send + 'static,
    tell: impl FnMut(Event) + Send + 'static,
) -> io::Result<Link> {
    let (out, waiting) = sync_channel::<Vec<u8>>(256);
    let numbers = Numbers::default();
    let (reading, mut writing) = (stream.try_clone()?, stream.try_clone()?);
    std::thread::Builder::new().name("slimevr-out".into()).spawn(move || {
        use std::io::Write;
        while let Ok(bytes) = waiting.recv() {
            if writing.write_all(&bytes).is_err() {
                return;
            }
        }
    })?;
    let mut reader =
        Reader { out: out.clone(), numbers: numbers.clone(), clock, tell, changed: changed.clone(), sensors: Vec::new(), calling: None, can: None, added: 0 };
    std::thread::Builder::new().name("slimevr-in".into()).spawn(move || {
        let ended = reader.run(&reading);
        let _ = reading.shutdown(std::net::Shutdown::Both);
        (reader.tell)(Event::Ended(ended));
    })?;
    Ok(Link { out, stream, numbers, seen: Default::default(), changed })
}

impl Drop for Link {
    fn drop(&mut self) {
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
    }
}

fn vector(v: Vec3) -> math::Vec3f {
    math::Vec3f::new(v.x, v.y, v.z)
}
fn quaternion(q: Quat) -> math::Quat {
    math::Quat::new(q.x, q.y, q.z, q.w)
}

impl Link {
    fn send(&self, bytes: Vec<u8>) -> bool {
        self.out.try_send(bytes).is_ok()
    }

    /// Something the server writes down.
    fn change(&self, bytes: Vec<u8>) -> bool {
        *self.changed.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
        self.send(bytes)
    }

    /// The headset and the hands (left, right) as the engine has them, each time they are new: about 90 a second. None: not seen now.
    /// One that finds the server behind is left out, for the next is better.
    pub fn place(&self, head: Option<&Pose>, hands: [Option<&Pose>; 2]) {
        for (i, pose) in [head, hands[0], hands[1]].into_iter().enumerate() {
            let number = self.numbers[i].load(Acquire) as u16;
            let pose = pose.filter(|p| p.sound());
            if number == 0 {
                continue;
            }
            if self.seen[i].load(Relaxed) != pose.is_some() {
                let status = if pose.is_some() { TrackerStatus::OK } else { TrackerStatus::OCCLUDED };
                let told = wire::driver(DriverMessage::UpdateTrackerStatus, None, |b| {
                    UpdateTrackerStatus::create(b, &UpdateTrackerStatusArgs { tracker_id: number, status }).as_union_value()
                });
                if !self.send(told) {
                    continue;
                }
                self.seen[i].store(pose.is_some(), Relaxed);
            }
            let Some(pose) = pose else { continue };
            self.send(wire::driver(DriverMessage::UpdateTrackerPosition, None, |b| {
                let (rotation, position) = (quaternion(pose.turn), vector(pose.place));
                let args = UpdateTrackerPositionArgs { tracker_id: number, rotation: Some(&rotation), position: Some(&position), ..Default::default() };
                UpdateTrackerPosition::create(b, &args).as_union_value()
            }));
        }
    }

    /// This tracker is the person's: it is answered from now on, on every computer its record reaches. False: the server is gone.
    pub fn accept(&self, calling: &str) -> bool {
        self.change(wire::rpc(RpcMessage::AddUnknownDeviceRequest, |b| {
            let id = Some(b.create_string(calling));
            AddUnknownDeviceRequest::create(b, &AddUnknownDeviceRequestArgs { hardware_id: id }).as_union_value()
        }))
    }

    /// It is somebody else's: not told again until the server starts anew.
    pub fn ignore(&self, calling: &str) -> bool {
        self.send(wire::rpc(RpcMessage::IgnoreUnknownDeviceRequest, |b| {
            let id = Some(b.create_string(calling));
            IgnoreUnknownDeviceRequest::create(b, &IgnoreUnknownDeviceRequestArgs { hardware_id: id }).as_union_value()
        }))
    }

    /// Where it is worn. Another one there is worn nowhere from now on. Its name and how it sits stay.
    pub fn assign(&self, sensor: &Sensor, part: Option<Part>) -> bool {
        self.set(sensor, part, None, None)
    }

    pub fn rename(&self, sensor: &Sensor, name: &str) -> bool {
        self.set(sensor, sensor.tracker.part, Some(name), None)
    }

    /// How it sits on the body, chosen by hand; `holds`: whatever a mounting reset finds.
    pub fn mount(&self, sensor: &Sensor, turn: Quat, holds: bool) -> bool {
        self.set(sensor, sensor.tracker.part, None, Some((turn, holds)))
    }

    /// The server takes part and `holds` as they are sent, each time: one that is not to change has to be told again.
    fn set(&self, sensor: &Sensor, part: Option<Part>, name: Option<&str>, mounting: Option<(Quat, bool)>) -> bool {
        self.change(wire::rpc(RpcMessage::UpdateTrackerRequest, |b| {
            let display_name = name.map(|n| b.create_string(n));
            let turn = mounting.map(|(turn, _)| quaternion(turn));
            let args = UpdateTrackerRequestArgs {
                tracker_id: sensor.number,
                body_position: part.map_or(BodyPart::NONE, part_of),
                mounting_orientation: turn.as_ref(),
                force_manual_mounting: mounting.map_or(sensor.mounting.by_hand, |(_, holds)| holds),
                display_name,
                ..Default::default()
            };
            UpdateTrackerRequest::create(b, &args).as_union_value()
        }))
    }

    /// `parts`: those alone; none named: all. `after`: time to get into the pose, told each second.
    pub fn reset(&self, kind: Reset, parts: &[Part], after: Duration) -> bool {
        self.change(wire::rpc(RpcMessage::ResetRequest, |b| {
            let parts: Vec<BodyPart> = parts.iter().map(|p| part_of(*p)).collect();
            let body_parts = (!parts.is_empty()).then(|| b.create_vector(&parts));
            let reset_type = match kind {
                Reset::Full => ResetType::FULL,
                Reset::Direction => ResetType::YAW,
                Reset::Mounting => ResetType::MOUNTING,
            };
            ResetRequest::create(b, &ResetRequestArgs { reset_type, body_parts, delay: Some(after.as_secs_f32()) }).as_union_value()
        }))
    }

    pub fn cancel_reset(&self) -> bool {
        self.send(wire::rpc(RpcMessage::CancelResetRequest, |b| CancelResetRequest::create(b, &CancelResetRequestArgs {}).as_union_value()))
    }
}

struct Reader<C, T> {
    out: SyncSender<Vec<u8>>,
    numbers: Numbers,
    clock: C,
    tell: T,
    changed: Changed,
    sensors: Vec<Sensor>,
    calling: Option<Vec<String>>,
    can: Option<(bool, bool)>,
    added: u32,
}

impl<C: Fn() -> i64, T: FnMut(Event)> Reader<C, T> {
    fn run(&mut self, stream: &Stream) -> Ended {
        let mut buffer = Vec::new();
        loop {
            match wire::next(stream, &mut buffer) {
                Err(e) if e.kind() == io::ErrorKind::InvalidData => return Ended::Misread,
                Err(_) => return Ended::Closed,
                Ok(()) => {}
            }
            let now = (self.clock)();
            let Some(bundle) = wire::read(&buffer) else { return Ended::Misread };
            for m in bundle.driver_msgs().into_iter().flatten() {
                if let Err(ended) = self.driver(&m, now) {
                    return ended;
                }
            }
            for m in bundle.rpc_msgs().into_iter().flatten() {
                self.answer(&m);
            }
            for m in bundle.data_feed_msgs().into_iter().flatten() {
                if let Some(update) = m.message_as_data_feed_update() {
                    self.feed(&update);
                }
            }
        }
    }

    fn send(&self, bytes: Vec<u8>) -> Result<(), Ended> {
        self.out.send(bytes).map_err(|_| Ended::Closed)
    }

    fn driver(&mut self, m: &DriverMessageHeader, now: i64) -> Result<(), Ended> {
        if let Some(body) = m.message_as_skeleton_update() {
            let body = self.body(&body, now);
            (self.tell)(Event::Body(body));
        } else if m.message_as_handshake_available().is_some() {
            self.send(wire::handshake())?;
        } else if let Some(answer) = m.message_as_handshake_response() {
            match answer.status() {
                HandshakeStatus::ACCEPTED => {
                    for (i, (id, name, part)) in HEADSET.into_iter().enumerate() {
                        self.send(wire::driver(DriverMessage::AddTrackerRequest, Some(ADDS + i as u32), |b| {
                            let (id, name, maker) = (b.create_string(id), b.create_string(name), b.create_string("N4N0"));
                            let args =
                                AddTrackerRequestArgs { hardware_identifier: Some(id), display_name: Some(name), manufacturer: Some(maker), body_part: part };
                            AddTrackerRequest::create(b, &args).as_union_value()
                        }))?;
                    }
                    self.send(wire::feed())?;
                }
                _ => return Err(Ended::Refused),
            }
        } else if let Some(answer) = m.message_as_add_tracker_response() {
            let which = m.reply_to().and_then(|n| n.checked_sub(ADDS)).and_then(|i| self.numbers.get(i as usize)).ok_or(Ended::Misread)?;
            // (There already: from an earlier conversation, and the server has forgotten how a hand holds its controller.)
            if answer.status() != AddTrackerStatus::CREATED {
                return Err(Ended::Refused);
            }
            which.store(answer.tracker_id().into(), Release);
            self.added += 1;
            if self.added == 3 {
                (self.tell)(Event::Ready);
            }
        }
        Ok(())
    }

    fn answer(&mut self, m: &RpcMessageHeader) {
        if let Some(unknown) = m.message_as_unknown_devices_response() {
            let waiting = unknown.devices().into_iter().flatten().filter(|d| d.status() == UnknownDeviceStatus::WAITING);
            let mut calling: Vec<String> = waiting.filter_map(|d| d.hardware_id().map(String::from)).collect();
            calling.sort();
            if self.calling.as_ref() != Some(&calling) && !(self.calling.is_none() && calling.is_empty()) {
                self.calling = Some(calling.clone());
                (self.tell)(Event::Calling(calling));
            }
        } else if let Some(reset) = m.message_as_reset_status_response() {
            let kind = match reset.reset_type() {
                ResetType::YAW => Reset::Direction,
                ResetType::MOUNTING => Reset::Mounting,
                _ => Reset::Full,
            };
            let step = match reset.lifecycle() {
                ResetLifecycle::RUNNING => {
                    let ms = |v: i32| Duration::from_millis(v.max(0) as u64);
                    let (passed, of) = reset.detail_as_countdown_detail().map_or((0, 0), |d| (d.progress(), d.duration()));
                    Step::Counting { passed: ms(passed), of: ms(of) }
                }
                ResetLifecycle::DONE => Step::Done,
                ResetLifecycle::CANCELED => Step::Cancelled,
                _ => Step::Failed,
            };
            if step == Step::Done {
                // What it found is written down from now on, not from when it was asked for.
                *self.changed.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
            }
            (self.tell)(Event::Reset { kind, step });
        }
    }

    fn feed(&mut self, update: &DataFeedUpdate) {
        if let Some(guards) = update.server_guards() {
            let free = |a| a == ResetAvailability::AVAILABLE;
            let can = (free(guards.yaw_reset()), free(guards.mounting_reset()));
            if self.can.replace(can) != Some(can) {
                (self.tell)(Event::CanReset { direction: can.0, mounting: can.1 });
            }
        }
        let Some(devices) = update.devices() else { return };
        let mut sensors = Vec::new();
        for device in devices.iter() {
            let kind = match device.origin() {
                DeviceOrigin::UDP => "udp",
                DeviceOrigin::HID => "hid",
                _ => continue,
            };
            let Some(id) = device.hardware_info().and_then(|i| i.hardware_identifier()) else { continue };
            let status = device.hardware_status();
            let battery = status.and_then(|s| {
                // (SlimeVR's own measure of a tracker on its cable.)
                let charging = s.battery_voltage().is_some_and(|v| v >= 4.3);
                Some(Battery { share: f32::from(s.battery_pct_estimate()?.min(100)) / 100.0, charging })
            });
            let faint = status.and_then(|s| s.rssi()).is_some_and(|dbm| dbm <= -80);
            let mut trackers: Vec<_> = device.trackers().into_iter().flatten().collect();
            trackers.sort_by_key(|t| t.tracker_id());
            for (n, t) in trackers.iter().enumerate() {
                let info = t.info();
                let part = info.and_then(|i| part_from(i.body_part()));
                let state = match t.status() {
                    TrackerStatus::OK | TrackerStatus::BUSY | TrackerStatus::SLEEPING if part.is_none() => State::NotPlaced,
                    TrackerStatus::OK | TrackerStatus::BUSY | TrackerStatus::SLEEPING if faint => State::Weak,
                    TrackerStatus::OK | TrackerStatus::BUSY | TrackerStatus::SLEEPING => State::Good,
                    TrackerStatus::TIMED_OUT | TrackerStatus::OCCLUDED => State::Lost,
                    TrackerStatus::ERROR => State::Broken,
                    TrackerStatus::UPDATE_REQUIRED => State::NeedsUpdate,
                    _ => State::Off,
                };
                let turn = |q: Option<&math::Quat>| q.map(|q| [q.x(), q.y(), q.z(), q.w()]);
                let mounting = Mounting {
                    turn: info.and_then(|i| turn(i.mounting_orientation())),
                    by_hand: info.is_some_and(|i| i.force_manual_mounting()),
                    found: info
                        .filter(|i| i.last_mounting_method() != solarxr_protocol::datatypes::MountingMethod::MANUAL)
                        .and_then(|i| turn(i.mounting_reset_orientation())),
                    more: Default::default(),
                };
                let serial = if kind == "udp" { format!("udp:{id}:{n}") } else { format!("hid:{id}") };
                let name = info.and_then(|i| i.custom_name()).map(String::from);
                let tracker = Tracker { serial, name, source: Source::Slime, part, state, battery, pose: None };
                sensors.push(Sensor { tracker, mounting, number: t.tracker_id() });
            }
        }
        sensors.sort_by(|a, b| a.tracker.serial.cmp(&b.tracker.serial));
        if self.sensors != sensors {
            self.sensors = sensors.clone();
            (self.tell)(Event::Sensors(sensors));
        }
    }

    fn body(&self, update: &SkeletonUpdate, now: i64) -> Body {
        let mut points = Vec::with_capacity(POINTS.len());
        let mut head = None;
        for bone in update.bones().into_iter().flatten() {
            if bone.body_part() == BodyPart::NECK {
                head = pose_of(&bone, now);
            }
            let Some((part, _, speaks)) = POINTS.iter().find(|(_, b, _)| *b == bone.body_part()) else { continue };
            // The nearest that tracks; else the one that did a moment ago; else, for one switched off, that it is gone.
            let find = |good: &[State]| speaks.iter().find_map(|p| self.sensors.iter().find(|s| s.tracker.part == Some(*p) && good.contains(&s.tracker.state)));
            let (sensor, state) = match (find(&[State::Good, State::Weak]), find(&[State::Lost]), find(&[State::Off])) {
                (Some(s), ..) => (s, s.tracker.state),
                (None, Some(s), _) => (s, State::Lost),
                (None, None, Some(s)) => (s, State::Off),
                _ => continue,
            };
            let pose = if matches!(state, State::Good | State::Weak) { pose_of(&bone, now) } else { None };
            points.push(Tracker {
                serial: point_serial(*part),
                name: None,
                source: Source::Slime,
                part: Some(*part),
                state,
                battery: sensor.tracker.battery,
                pose,
            });
        }
        Body { points, head }
    }
}

/// The end of a bone that is away from the head, which is where SlimeVR has its trackers for a game.
fn pose_of(bone: &Bone, at_ns: i64) -> Option<Pose> {
    let v = |v: &math::Vec3f| Vec3::new(v.x(), v.y(), v.z());
    let (q, place) = (bone.rotation()?, v(bone.tail_position()?));
    let turn = Quat::from_xyzw(q.x(), q.y(), q.z(), q.w());
    // Its turning speed is turned by the bone once too often (`VelocityComputedProcessor`: a difference in the room, "sandwiched" again).
    let speed = bone.linear_velocity().zip(bone.angular_velocity()).map(|(l, a)| Speed { linear: v(l), angular: turn.conjugate() * v(a) });
    Some(Pose { at_ns, place, turn, speed }).filter(Pose::sound)
}
