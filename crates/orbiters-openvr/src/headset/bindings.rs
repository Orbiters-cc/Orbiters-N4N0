//! The overlay's own action manifest, read as SteamVR reads it, for Touch controllers: what is bound where is written once, in the file the overlay makes for SteamVR.
//! And what the hands do, told as `IVRInput` tells it.

use super::file::{self, Hand};
use crate::input::OVERLAY_GLOBAL_PRIORITY_MIN;
use std::collections::{HashMap, VecDeque};
use std::path::Path;

const CONTROLLER: &str = "oculus_touch"; // i18n: not shown (SteamVR's name of a kind of controller)
/// A control that is not what the events said for this long is put right.
const DIFFERS_NS: i64 = 100_000_000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Input {
    Click,
    Touch,
    /// How far it is pulled.
    Pull,
    /// Where the stick is.
    Position,
    /// The controller itself (its laser's pose, or its own).
    Tip,
    Raw,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bound {
    pub hand: usize,
    pub control: u32,
    pub input: Input,
}

/// `/user/hand/left/input/trigger` in its hand and its last word.
fn on_hand(path: &str) -> Option<(usize, &str)> {
    let path = path.strip_prefix("/user/hand/")?;
    let (hand, rest) = path.split_once('/')?;
    let hand = match hand {
        "left" => 0,
        "right" => 1,
        _ => return None,
    };
    Some((hand, rest.split_once('/')?.1))
}

fn control(name: &str) -> Option<u32> {
    Some(match name {
        "trigger" => file::TRIGGER,
        "grip" => file::GRIP,
        "x" | "a" => file::PRIMARY,
        "y" | "b" => file::SECONDARY,
        "joystick" | "thumbstick" => file::STICK,
        "system" | "application_menu" => file::MENU,
        _ => return None,
    })
}

/// Each action's sources in a binding file, by the action's name in small letters.
fn parse(bindings: &serde_json::Value) -> HashMap<String, Vec<Bound>> {
    let mut out: HashMap<String, Vec<Bound>> = HashMap::new();
    let mut add = |output: &serde_json::Value, bound: Bound| {
        if let Some(action) = output.as_str() {
            out.entry(action.to_lowercase()).or_default().push(bound);
        }
    };
    let list = |set: &serde_json::Value, name: &str| set[name].as_array().cloned().unwrap_or_default();
    for set in bindings["bindings"].as_object().into_iter().flat_map(|sets| sets.values()) {
        for source in list(set, "sources") {
            let Some((hand, control)) = source["path"].as_str().and_then(on_hand).and_then(|(hand, name)| Some((hand, control(name)?))) else { continue };
            for (input, to) in source["inputs"].as_object().into_iter().flatten() {
                let input = match input.as_str() {
                    "click" => Input::Click,
                    "touch" => Input::Touch,
                    "pull" => Input::Pull,
                    "position" => Input::Position,
                    _ => continue,
                };
                add(&to["output"], Bound { hand, control, input });
            }
        }
        for pose in list(set, "poses") {
            let Some((hand, name)) = pose["path"].as_str().and_then(on_hand) else { continue };
            add(&pose["output"], Bound { hand, control: 0, input: if name == "raw" { Input::Raw } else { Input::Tip } });
        }
    }
    out
}

fn load(manifest: &Path) -> Option<HashMap<String, Vec<Bound>>> {
    let json = |file: &Path| serde_json::from_slice::<serde_json::Value>(&std::fs::read(file).ok()?).ok();
    let ours = json(manifest)?;
    let url = ours["default_bindings"].as_array()?.iter().find(|b| b["controller_type"] == CONTROLLER)?["binding_url"].as_str()?.to_owned();
    Some(parse(&json(&manifest.parent()?.join(url))?))
}

/// A control as it was at the last update.
#[derive(Clone, Debug, Default)]
struct Control {
    down: bool,
    changed: bool,
    since_ns: i64,
    /// Presses and releases not told yet: one goes with each update, so that a short press between two of them is one all the same.
    next: VecDeque<(bool, i64)>,
    differs: Option<i64>,
}

impl Control {
    fn turn(&mut self, down: bool, at: i64) {
        (self.down, self.changed, self.since_ns) = (down, true, at);
    }

    fn update(&mut self, held: Option<bool>, now: i64) {
        self.changed = false;
        if let Some((down, at)) = self.next.pop_front() {
            self.differs = None;
            if down != self.down {
                self.turn(down, at);
            }
            return;
        }
        match held.filter(|held| *held != self.down) {
            None => self.differs = None,
            Some(held) => {
                if now - *self.differs.get_or_insert(now) >= DIFFERS_NS {
                    self.differs = None;
                    self.turn(held, now);
                }
            }
        }
    }
}

/// A set made active by the last update: for which hands, and at which priority.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Active {
    pub set: u64,
    pub device: u64,
    pub priority: i32,
}

#[derive(Debug, Default)]
pub struct Actions {
    /// Sets, actions and devices by the name a handle was asked for: handle `n` is the `n - 1`th.
    names: Vec<String>,
    sources: HashMap<String, Vec<Bound>>,
    active: Vec<Active>,
    pressed: [[Control; file::PRESSED]; 2],
    touched: [[Control; file::PRESSED]; 2],
    hands: [Hand; 2],
    /// The highest priority of an active set on each control of each hand, [`file::STICK_MOVE`] being the stick's own.
    highest: [[i32; file::PRESSED]; 2],
}

impl Actions {
    pub fn load(&mut self, manifest: &Path) -> bool {
        let Some(sources) = load(manifest) else { return false };
        self.sources = sources;
        true
    }

    pub fn handle(&mut self, name: &str) -> u64 {
        let name = name.to_lowercase();
        let i = self.names.iter().position(|n| *n == name).unwrap_or_else(|| {
            self.names.push(name);
            self.names.len() - 1
        });
        i as u64 + 1
    }

    fn name(&self, handle: u64) -> Option<&str> {
        self.names.get((handle as usize).checked_sub(1)?).map(String::as_str)
    }

    /// Whether `device` (none: any) is `hand`'s.
    fn is_of(&self, device: u64, hand: usize) -> bool {
        device == 0 || self.name(device) == Some(["/user/hand/left", "/user/hand/right"][hand])
    }

    /// The priority `set` is active at for `hand`.
    fn priority(&self, set: &str, hand: usize) -> Option<i32> {
        self.active.iter().filter(|a| self.name(a.set) == Some(set) && self.is_of(a.device, hand)).map(|a| a.priority).max()
    }

    /// The hands since the last update: `events` in order, none when some were lost; and the sets that count from now on.
    pub fn update(&mut self, sets: &[Active], events: Option<&[file::Event]>, hands: Option<[Hand; 2]>, now: i64) {
        if let Some(hands) = hands {
            self.hands = hands;
        }
        for e in events.into_iter().flatten().filter(|e| matches!(e.kind, file::DOWN | file::UP)) {
            if let Some(control) = self.pressed.get_mut(e.hand as usize).and_then(|hand| hand.get_mut(e.button as usize)) {
                control.next.push_back((e.kind == file::DOWN, e.at_ns.min(now)));
            }
        }
        for (hand, is) in self.hands.iter().enumerate() {
            for (n, control) in self.pressed[hand].iter_mut().enumerate() {
                let held = is.held & (1 << n) != 0;
                if events.is_none() {
                    // (Lost: as it is now, at once.)
                    control.next.clear();
                    if control.down != held {
                        control.next.push_back((held, now));
                    }
                }
                control.update(hands.is_some().then_some(held), now);
            }
            for (n, control) in self.touched[hand].iter_mut().enumerate() {
                let touched = is.touched & (1 << n) != 0;
                if touched != control.down {
                    control.next.push_back((touched, now));
                }
                control.update(None, now);
            }
        }
        self.active = sets.to_vec();
        let mut highest = [[i32::MIN; file::PRESSED]; 2];
        for (action, bounds) in &self.sources {
            for b in bounds.iter().filter(|b| !matches!(b.input, Input::Tip | Input::Raw)) {
                if let Some(priority) = self.priority(set_of(action), b.hand) {
                    let on = &mut highest[b.hand][b.control as usize];
                    *on = (*on).max(priority);
                }
            }
        }
        self.highest = highest;
    }

    /// The controls of each hand a set at SteamVR's overlay priority has: the game does not get them.
    pub fn taken(&self) -> [u32; 2] {
        self.highest.map(|hand| {
            (0..file::PRESSED as u32).filter(|&n| hand[n as usize] >= OVERLAY_GLOBAL_PRIORITY_MIN).fold(0, |bits, n| bits | 1 << n | if n == file::STICK { 1 << file::STICK_MOVE } else { 0 })
        })
    }

    /// What moves `action` now: its sources on a hand that is there, whose set is active and no higher one has the control.
    fn live(&self, action: u64, device: u64) -> impl Iterator<Item = Bound> + '_ {
        let name = self.name(action).unwrap_or_default();
        self.sources.get(name).into_iter().flatten().copied().filter(move |b| {
            self.hands[b.hand].active != 0
                && self.is_of(device, b.hand)
                && self.priority(set_of(name), b.hand).is_some_and(|p| matches!(b.input, Input::Tip | Input::Raw) || p >= self.highest[b.hand][b.control as usize])
        })
    }

    /// Down, changed and since when, of the source that moved last; none: nothing moves it.
    pub fn digital(&self, action: u64, device: u64) -> Option<(bool, bool, i64)> {
        let mut out: Option<(bool, bool, i64)> = None;
        for b in self.live(action, device) {
            let c = match b.input {
                Input::Click => &self.pressed[b.hand][b.control as usize],
                Input::Touch => &self.touched[b.hand][b.control as usize],
                _ => continue,
            };
            out = Some(out.map_or((c.down, c.changed, c.since_ns), |was| (was.0 || c.down, was.1 || c.changed, was.2.max(c.since_ns))));
        }
        out
    }

    pub fn analog(&self, action: u64, device: u64) -> Option<[f32; 2]> {
        let whole = |v: f32| if v.is_finite() { v.clamp(-1.0, 1.0) } else { 0.0 };
        self.live(action, device).find_map(|b| {
            let hand = &self.hands[b.hand];
            match (b.input, b.control) {
                (Input::Position, _) => Some(hand.stick.map(whole)),
                (Input::Pull, file::GRIP) => Some([whole(hand.grip), 0.0]),
                (Input::Pull, _) => Some([whole(hand.trigger), 0.0]),
                _ => None,
            }
        })
    }

    /// Whose pose `action` is, and which.
    pub fn pose(&self, action: u64, device: u64) -> Option<(usize, Input)> {
        self.live(action, device).find(|b| matches!(b.input, Input::Tip | Input::Raw)).map(|b| (b.hand, b.input))
    }

    /// The left controller's menu button went down with the last update.
    pub fn menu_pressed(&self) -> bool {
        let menu = &self.pressed[0][file::MENU as usize];
        menu.down && menu.changed
    }
}

/// `/actions/orbit/in/menu_left`'s set.
fn set_of(action: &str) -> &str {
    let end = action.match_indices('/').nth(2).map_or(action.len(), |(at, _)| at);
    &action[..end]
}
