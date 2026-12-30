//! What the person sees of their trackers and what follows from what they press: the list, the first time step by step, the resets. It
//! knows no server, no file and no clock: what happened comes in, what is to be done comes out ([`Do`]).

use super::keep::Kept;
use crate::body_trackers::{self as shown, Ask, Item, Setup, PLACES};
use orbiters_slimevr::{Event, Reset, Sensor, Step};
use orbiters_trackers::record::Word;
use orbiters_trackers::{Part, State};
use std::time::{Duration, Instant};

/// How high the eyes are in a person of height 1 (SlimeVR's own measure).
const EYES: f32 = 0.936;
/// To stand in the room and look ahead; to lean forward after it.
const TO_STAND: Duration = Duration::from_secs(5);
const TO_LEAN: Duration = Duration::from_secs(4);
/// A reset from the page: three, two, one.
const TO_RESET: Duration = Duration::from_secs(3);
/// No tracker more came for so long: those that are on are there.
const ALL_THERE: Duration = Duration::from_secs(5);
/// The server passes over a reset it would not do without a word.
const NO_WORD: Duration = Duration::from_secs(3);
const SAID_FOR: Duration = Duration::from_secs(4);
/// How long nobody answers before it is said: a tracker takes some seconds to find its computer.
const QUIET: Duration = Duration::from_secs(20);
/// A tracker that is away for so long is said in the game; a short gap is not.
const AWAY: Duration = Duration::from_secs(6);

/// The height a person with eyes there has, in centimetres.
pub fn height_of(eyes: f32) -> u16 {
    (eyes / EYES * 100.0).round() as u16
}

#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Accept(String),
    Ignore(String),
    Place(String, Option<Part>),
    Rename(String, String),
    /// Out of the server's folder too, which is changed only while it does not run.
    Remove(String),
    /// Metres, floor to eyes.
    Eyes(f32),
    Taps(bool),
    Reset(Reset, Duration),
    StopReset,
    /// Something in [`Kept`] is another.
    Keep,
}

/// A reset on its way.
struct Going {
    kind: Reset,
    asked: Instant,
    heard: bool,
}

pub struct Flow {
    /// The serials by the number they are shown under.
    ids: Vec<String>,
    pub sensors: Vec<Sensor>,
    calling: Vec<String>,
    setup: Option<Setup>,
    /// Places nobody wears one at, as said this time; and those placed this time.
    skipped: Vec<Part>,
    placed: Vec<(String, Part)>,
    going: Option<Going>,
    reset: Option<(shown::Reset, Instant)>,
    /// Since when the number of trackers that are on is what it is.
    steady: Instant,
    on: usize,
    /// In this game: which were said to be low or silent, and since when one is away.
    said: Vec<(String, bool)>,
    away: Vec<(String, Instant)>,
    seen_on: Vec<String>,
}

impl Flow {
    pub fn new(now: Instant) -> Self {
        Self {
            ids: Vec::new(),
            sensors: Vec::new(),
            calling: Vec::new(),
            setup: None,
            skipped: Vec::new(),
            placed: Vec::new(),
            going: None,
            reset: None,
            steady: now,
            on: 0,
            said: Vec::new(),
            away: Vec::new(),
            seen_on: Vec::new(),
        }
    }

    pub fn setup(&self) -> Option<Setup> {
        self.setup
    }

    fn serial(&self, id: u32) -> Option<String> {
        self.ids.get(id as usize).cloned()
    }

    fn on_now(&self) -> impl Iterator<Item = &Sensor> {
        self.sensors.iter().filter(|s| matches!(s.tracker.state, State::Good | State::Weak | State::NotPlaced))
    }

    /// The server went: what it said last holds no more.
    pub fn server_gone(&mut self) {
        self.sensors.clear();
        self.calling.clear();
        self.going = None;
        self.on = 0;
    }

    pub fn server_came(&mut self, now: Instant) -> Vec<Do> {
        self.steady = now;
        if matches!(self.setup, Some(Setup::Tap { .. })) { vec![Do::Taps(true)] } else { Vec::new() }
    }

    pub fn ask(&mut self, ask: Ask, kept: &mut Kept, now: Instant) -> Vec<Do> {
        let mut out = Vec::new();
        match ask {
            Ask::Look | Ask::TryAgain | Ask::Off => {}
            Ask::Add | Ask::SetUp => {
                (self.setup, self.steady) = (Some(Setup::Find { found: 0 }), now);
                self.skipped.clear();
                self.placed.clear();
                out.extend(self.take_calling());
            }
            Ask::Leave => {
                if self.going.take().is_some() {
                    out.push(Do::StopReset);
                }
                if matches!(self.setup.take(), Some(Setup::Tap { .. })) {
                    out.push(Do::Taps(false));
                }
                self.reset = None;
            }
            Ask::Skip => {
                if let Some(Setup::Tap { part, .. }) = self.setup {
                    self.skipped.push(part);
                    out.extend(self.next_place());
                }
            }
            Ask::Height(cm) => {
                let cm = cm.clamp(*shown::HEIGHTS.start(), *shown::HEIGHTS.end());
                let eyes = f32::from(cm) / 100.0 * EYES;
                kept.height(eyes);
                out.extend([Do::Eyes(eyes), Do::Keep]);
                if self.setup == Some(Setup::Height) {
                    self.setup = Some(Setup::Stand { again: false });
                }
            }
            Ask::Ready => {
                if matches!(self.setup, Some(Setup::Stand { .. })) {
                    out.push(self.go(Reset::Full, TO_STAND, now));
                }
            }
            Ask::Reset => {
                if self.setup.is_none() && self.going.is_none() {
                    out.push(self.go(Reset::Full, TO_RESET, now));
                }
            }
            Ask::StopReset => {
                if self.going.take().is_some() {
                    self.reset = None;
                    out.push(Do::StopReset);
                }
            }
            Ask::Place { id, part } => {
                if let Some(serial) = self.serial(id) {
                    kept.place(&serial, part);
                    out.extend([Do::Place(serial, part), Do::Keep]);
                }
            }
            Ask::Rename { id, name } => {
                if let Some(serial) = self.serial(id) {
                    let name: String = name.trim().chars().filter(|c| !c.is_control()).take(40).collect();
                    kept.change(&serial, |t| t.name = Some(name.clone()).filter(|n| !n.is_empty()));
                    out.extend([Do::Rename(serial, name), Do::Keep]);
                }
            }
            Ask::Remove { id } => {
                if let Some(serial) = self.serial(id) {
                    kept.remove(&serial);
                    self.sensors.retain(|s| s.tracker.serial != serial);
                    out.extend([Do::Remove(serial), Do::Keep]);
                }
            }
            Ask::Theirs(true) => out.extend(self.take_calling()),
            Ask::Theirs(false) => out.extend(self.calling.drain(..).map(Do::Ignore)),
        }
        out
    }

    fn take_calling(&mut self) -> Vec<Do> {
        self.calling.drain(..).map(Do::Accept).collect()
    }

    fn go(&mut self, kind: Reset, after: Duration, now: Instant) -> Do {
        self.going = Some(Going { kind, asked: now, heard: false });
        self.reset = Some((shown::Reset::Counting(after.as_secs() as u8), now + after + NO_WORD));
        Do::Reset(kind, after)
    }

    pub fn event(&mut self, event: &Event, kept: &mut Kept, now: Instant) -> Vec<Do> {
        match event {
            Event::Calling(calling) => {
                self.calling = calling.clone();
                // Whoever is asked to switch their trackers on means those.
                if matches!(self.setup, Some(Setup::Find { .. } | Setup::Tap { .. })) {
                    return self.take_calling();
                }
            }
            Event::Sensors(sensors) => {
                self.sensors = sensors.clone();
                let on = self.on_now().count();
                if on != self.on {
                    (self.on, self.steady) = (on, now);
                }
                let new: Vec<&String> = sensors.iter().map(|s| &s.tracker.serial).filter(|serial| kept.tracker(serial).is_none()).collect();
                for serial in &new {
                    kept.change(serial, |t| t.accepted = true);
                }
                match self.setup.as_mut() {
                    Some(Setup::Find { found } | Setup::Tap { found, .. }) => *found = on.min(99) as u8,
                    _ => {}
                }
                if !new.is_empty() {
                    return vec![Do::Keep];
                }
            }
            Event::Tapped(serial) => {
                let Some(Setup::Tap { part, .. }) = self.setup else { return Vec::new() };
                if self.placed.iter().any(|(s, _)| s == serial) {
                    return Vec::new();
                }
                kept.place(serial, Some(part));
                self.placed.push((serial.clone(), part));
                let mut out = vec![Do::Place(serial.clone(), Some(part)), Do::Keep];
                out.extend(self.next_place());
                return out;
            }
            Event::Reset { kind, step } => return self.reset_step(*kind, *step, now),
            Event::Ready | Event::CanReset { .. } | Event::Body(_) | Event::Ended(_) => {}
        }
        Vec::new()
    }

    /// The next place to be tapped, or on to the height. So many trackers are worn best at the first so many of these (SlimeVR's own
    /// sets); they are asked for from the head down.
    fn next_place(&mut self) -> Vec<Do> {
        use Part::*;
        const FIRST: [Part; 10] = [LeftLowerLeg, RightLowerLeg, LeftUpperLeg, RightUpperLeg, UpperChest, Hip, LeftFoot, RightFoot, LeftUpperArm, RightUpperArm];
        let before = self.setup;
        let asked: Vec<Part> = FIRST.into_iter().filter(|p| !self.skipped.contains(p)).take(self.on).collect();
        let next = PLACES.into_iter().find(|p| asked.contains(p) && !self.placed.iter().any(|(_, there)| there == p)).filter(|_| self.placed.len() < self.on);
        self.setup = Some(match next {
            Some(part) => Setup::Tap { part, placed: self.placed.len() as u8, found: self.on as u8 },
            None => Setup::Height,
        });
        match (matches!(before, Some(Setup::Tap { .. })), next.is_some()) {
            (false, true) => vec![Do::Taps(true)],
            (true, false) => vec![Do::Taps(false)],
            _ => Vec::new(),
        }
    }

    fn reset_step(&mut self, kind: Reset, step: Step, now: Instant) -> Vec<Do> {
        // (One by taps on the body itself is shown too, once it is done.)
        let ours = self.going.as_ref().is_some_and(|g| g.kind == kind);
        match step {
            Step::Counting { passed, of } => {
                if let Some(going) = self.going.as_mut().filter(|_| ours) {
                    going.heard = true;
                    let left = of.saturating_sub(passed);
                    self.reset = Some((shown::Reset::Counting(left.as_secs_f32().ceil() as u8), now + left + NO_WORD));
                }
                Vec::new()
            }
            Step::Done => {
                self.reset = Some((shown::Reset::Done, now + SAID_FOR));
                if !ours {
                    return Vec::new();
                }
                self.went(true, now)
            }
            Step::Cancelled | Step::Failed if ours => self.went(false, now),
            Step::Cancelled | Step::Failed => Vec::new(),
        }
    }

    /// The reset asked for is over; the first time goes on after it.
    fn went(&mut self, well: bool, now: Instant) -> Vec<Do> {
        let Some(going) = self.going.take() else { return Vec::new() };
        if !well {
            self.reset = Some((shown::Reset::Failed, now + SAID_FOR));
        }
        match (self.setup, going.kind) {
            (Some(Setup::Stand { .. }), Reset::Full) if well => {
                self.setup = Some(Setup::Lean);
                return vec![self.go(Reset::Mounting, TO_LEAN, now)];
            }
            (Some(Setup::Stand { .. } | Setup::Lean), _) if !well => self.setup = Some(Setup::Stand { again: true }),
            (Some(Setup::Lean), _) => self.setup = Some(Setup::Done),
            _ => {}
        }
        Vec::new()
    }

    /// What time brings. Asked some times a second while the server runs.
    pub fn tick(&mut self, now: Instant) -> Vec<Do> {
        if self.going.as_ref().is_some_and(|g| !g.heard && now > g.asked + NO_WORD) || (self.going.is_some() && self.reset.is_some_and(|(_, until)| now > until)) {
            return self.went(false, now);
        }
        if self.reset.is_some_and(|(_, until)| now > until) {
            self.reset = None;
        }
        if matches!(self.setup, Some(Setup::Find { .. })) && self.on > 0 && now > self.steady + ALL_THERE {
            return self.next_place();
        }
        Vec::new()
    }

    /// Nobody answers, and it is time to say so.
    pub fn quiet(&self, now: Instant) -> bool {
        self.on == 0 && now > self.steady + QUIET
    }

    /// The trackers, as they are shown: those worn first, from the head down.
    pub fn list(&mut self, kept: &Kept, server_on: bool) -> Vec<Item> {
        let mut all: Vec<Item> = Vec::new();
        for t in &kept.trackers {
            let sensor = self.sensors.iter().find(|s| s.tracker.serial == t.serial).map(|s| &s.tracker);
            let part = t.part.as_ref().and_then(Word::known);
            // (Accepted somewhere and never seen here: only its first sensor's name is made up, and it may have none.)
            if sensor.is_none() && part.is_none() && t.name.is_none() {
                continue;
            }
            let id = self.ids.iter().position(|s| *s == t.serial).unwrap_or_else(|| {
                self.ids.push(t.serial.clone());
                self.ids.len() - 1
            });
            let state = match sensor {
                // (The server says it half a second later.)
                Some(s) if s.state == State::NotPlaced && part.is_some() => Some(State::Good),
                Some(s) => Some(s.state),
                None => server_on.then_some(State::Off),
            };
            all.push(Item { id: id as u32, name: t.name.clone(), part, state, battery: sensor.and_then(|s| s.battery) });
        }
        all.sort_by_key(|i| (i.part.and_then(|p| PLACES.iter().position(|q| *q == p)).unwrap_or(PLACES.len()), i.id));
        all
    }

    pub fn calling(&self) -> u8 {
        self.calling.len().min(99) as u8
    }

    pub fn reset_shown(&self) -> Option<shown::Reset> {
        self.reset.map(|(reset, _)| reset)
    }

    /// A game in the headset began.
    pub fn game_began(&mut self) {
        self.said.clear();
        self.away.clear();
        self.seen_on.clear();
    }

    /// What is said in the game, each once: a battery that is low, a tracker that went silent.
    pub fn notices(&mut self, list: &[Item], now: Instant) -> Vec<String> {
        let mut out = Vec::new();
        for item in list.iter().filter(|i| i.part.is_some()) {
            let Some(serial) = self.serial(item.id) else { continue };
            if item.is_on() {
                self.away.retain(|(s, _)| *s != serial);
                if !self.seen_on.contains(&serial) {
                    self.seen_on.push(serial.clone());
                }
            } else if self.seen_on.contains(&serial) && !self.said.contains(&(serial.clone(), true)) {
                // (One that was off from the start is not missed.)
                match self.away.iter().find(|(s, _)| *s == serial) {
                    None => self.away.push((serial.clone(), now)),
                    Some((_, since)) if now > *since + AWAY => {
                        self.said.push((serial.clone(), true));
                        out.push(shown::silent_words(item));
                    }
                    Some(_) => {}
                }
            }
            if item.is_low() && !self.said.contains(&(serial.clone(), false)) {
                self.said.push((serial, false));
                out.push(shown::low_words(item));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_trackers::{Battery, Source, Tracker};

    fn sensors(states: &[State]) -> Event {
        let one = |(n, state): (usize, &State)| {
            let battery = Some(Battery { share: if n == 0 { 0.12 } else { 0.8 }, charging: false });
            Sensor::stand_in(Tracker { serial: format!("udp:{n}:0"), name: None, source: Source::Slime, part: None, state: *state, battery, pose: None })
        };
        Event::Sensors(states.iter().enumerate().map(one).collect())
    }

    #[test]
    fn the_first_time_from_the_first_call_to_done() {
        let (mut kept, start) = (Kept::default(), Instant::now());
        let mut flow = Flow::new(start);
        let at = |s: f32| start + Duration::from_secs_f32(s);
        // Nobody is taken in before the person said that they switch theirs on.
        let call = Event::Calling(vec!["a".into(), "b".into()]);
        assert!(flow.event(&call, &mut kept, at(0.0)).is_empty() && flow.calling() == 2);
        assert_eq!(flow.ask(Ask::Add, &mut kept, at(1.0)), [Do::Accept("a".into()), Do::Accept("b".into())]);
        assert_eq!(flow.event(&Event::Calling(vec!["c".into()]), &mut kept, at(1.5)), [Do::Accept("c".into())]);
        flow.event(&sensors(&[State::NotPlaced; 5]), &mut kept, at(2.0));
        assert!(flow.tick(at(6.0)).is_empty());
        flow.event(&sensors(&[State::NotPlaced; 6]), &mut kept, at(6.0));
        assert!(flow.tick(at(10.0)).is_empty(), "one more came: it waits for others");
        assert_eq!(flow.tick(at(11.5)), [Do::Taps(true)]);
        let asked = |flow: &Flow| match flow.setup() {
            Some(Setup::Tap { part, .. }) => part,
            other => panic!("{other:?}"),
        };
        // Six, and nothing on the chest: the next best place is asked for instead.
        assert_eq!(asked(&flow), Part::UpperChest);
        flow.ask(Ask::Skip, &mut kept, at(12.0));
        let mut worn = Vec::new();
        for n in [3, 0, 1, 2, 4, 5] {
            worn.push(asked(&flow));
            let out = flow.event(&Event::Tapped(format!("udp:{n}:0")), &mut kept, at(13.0));
            assert_eq!(out[0], Do::Place(format!("udp:{n}:0"), worn.last().copied()));
            assert!(n == 5 || flow.event(&Event::Tapped(format!("udp:{n}:0")), &mut kept, at(13.0)).is_empty(), "the same one again");
        }
        use Part::*;
        assert_eq!(worn, [Hip, LeftUpperLeg, RightUpperLeg, LeftLowerLeg, RightLowerLeg, LeftFoot]);
        assert_eq!(flow.setup(), Some(Setup::Height));
        assert!(matches!(flow.ask(Ask::Height(175), &mut kept, at(20.0))[0], Do::Eyes(e) if (e - 1.638).abs() < 1e-3));

        // The server passes over the reset without a word: it is asked for again, and not left counting.
        assert_eq!(flow.ask(Ask::Ready, &mut kept, at(21.0)), [Do::Reset(Reset::Full, TO_STAND)]);
        flow.tick(at(24.5));
        assert_eq!((flow.setup(), flow.reset_shown()), (Some(Setup::Stand { again: true }), Some(shown::Reset::Failed)));
        flow.ask(Ask::Ready, &mut kept, at(30.0));
        let step = |passed: f32| Step::Counting { passed: Duration::from_secs_f32(passed), of: TO_STAND };
        flow.event(&Event::Reset { kind: Reset::Full, step: step(2.0) }, &mut kept, at(32.0));
        assert_eq!(flow.reset_shown(), Some(shown::Reset::Counting(3)));
        assert_eq!(flow.event(&Event::Reset { kind: Reset::Full, step: Step::Done }, &mut kept, at(35.0)), [Do::Reset(Reset::Mounting, TO_LEAN)]);
        flow.event(&Event::Reset { kind: Reset::Mounting, step: Step::Counting { passed: TO_LEAN, of: TO_LEAN } }, &mut kept, at(39.0));
        flow.event(&Event::Reset { kind: Reset::Mounting, step: Step::Done }, &mut kept, at(39.1));
        assert_eq!(flow.setup(), Some(Setup::Done));
    }

    #[test]
    fn a_game_is_told_once_of_what_runs_low_and_what_goes_silent() {
        let (mut kept, start) = (Kept::default(), Instant::now());
        let mut flow = Flow::new(start);
        flow.event(&sensors(&[State::Good, State::Good, State::Off]), &mut kept, start);
        for (n, part) in [Part::Hip, Part::LeftFoot, Part::RightFoot].into_iter().enumerate() {
            kept.place(&format!("udp:{n}:0"), Some(part));
        }
        let mut look = |flow: &mut Flow, states: &[State], s: u64| {
            let now = start + Duration::from_secs(s);
            flow.event(&sensors(states), &mut kept, now);
            let list = flow.list(&kept, true);
            flow.notices(&list, now)
        };
        assert_eq!(look(&mut flow, &[State::Good, State::Good, State::Off], 0), ["Waist has 12 % battery left."]);
        assert!(look(&mut flow, &[State::Good, State::Lost, State::Off], 1).is_empty());
        assert!(look(&mut flow, &[State::Good, State::Good, State::Off], 5).is_empty());
        assert!(look(&mut flow, &[State::Good, State::Lost, State::Off], 6).is_empty(), "a new gap");
        assert_eq!(look(&mut flow, &[State::Good, State::Off, State::Off], 13), ["Left foot stopped answering."]);
        assert!(look(&mut flow, &[State::Good, State::Off, State::Off], 60).is_empty());
    }
}
