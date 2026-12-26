//! Made-up devices: no MIDI device of the computer is opened by a test, its synthesizer least of all.

use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// A computer with devices of the test's.
#[derive(Default)]
pub(in crate::controller) struct Made {
    pub ins: Mutex<Vec<String>>,
    pub outs: Mutex<Vec<String>>,
    /// Those another program has.
    pub held: Mutex<Vec<String>>,
    hears: Arc<Mutex<HashMap<String, Hears>>>,
    /// What each was told.
    pub told: Arc<Mutex<Vec<(String, [u8; 3])>>>,
    pub listed: AtomicUsize,
}

struct Closes(Arc<Mutex<HashMap<String, Hears>>>, String);

impl Open for Closes {}

impl Drop for Closes {
    fn drop(&mut self) {
        self.0.locked().remove(&self.1);
    }
}

struct Told(Arc<Mutex<Vec<(String, [u8; 3])>>>, String);

impl Out for Told {
    fn say(&self, message: [u8; 3]) -> bool {
        self.0.locked().push((self.1.clone(), message));
        true
    }
}

impl Machine for Made {
    fn ins(&self) -> Vec<String> {
        self.listed.fetch_add(1, Ordering::Relaxed);
        self.ins.locked().clone()
    }

    fn outs(&self) -> Vec<String> {
        self.outs.locked().clone()
    }

    fn open_in(&self, at: usize, hears: Hears) -> Result<Box<dyn Open>, No> {
        let name = self.ins.locked().get(at).cloned().ok_or(No::Away)?;
        if self.held.locked().contains(&name) {
            return Err(No::Held);
        }
        assert!(self.hears.locked().insert(name.clone(), hears).is_none(), "{name} opened twice");
        Ok(Box::new(Closes(self.hears.clone(), name)))
    }

    fn open_out(&self, at: usize) -> Result<Box<dyn Out>, No> {
        let name = self.outs.locked().get(at).cloned().ok_or(No::Away)?;
        if self.held.locked().contains(&name) {
            return Err(No::Held);
        }
        Ok(Box::new(Told(self.told.clone(), name)))
    }
}

impl Made {
    pub fn new(ins: &[&str], outs: &[&str]) -> Arc<Made> {
        let all = |n: &[&str]| Mutex::new(n.iter().map(|n| n.to_string()).collect());
        Arc::new(Made { ins: all(ins), outs: all(outs), ..Made::default() })
    }

    /// `name` says `message`, on a thread of its own; false: nobody opened it.
    pub fn says(&self, name: &str, message: [u8; 3]) -> bool {
        let hears = self.hears.locked().get(name).cloned();
        hears.map(|h| std::thread::spawn(move || h(message)).join().unwrap()).is_some()
    }

    pub fn opened(&self) -> Vec<String> {
        let mut all: Vec<String> = self.hears.locked().keys().cloned().collect();
        all.sort();
        all
    }
}

fn hears() -> (Tells, Arc<Mutex<Vec<(String, [u8; 3])>>>) {
    let got: Arc<Mutex<Vec<(String, [u8; 3])>>> = Arc::default();
    let to = got.clone();
    (Arc::new(move |name, m| to.locked().push((name.to_string(), m))), got)
}

fn these(names: &[&str]) -> Which {
    Which::These(names.iter().map(|n| n.to_string()).collect())
}

fn soon(f: impl Fn() -> bool) -> bool {
    let until = Instant::now() + Duration::from_secs(5);
    while Instant::now() < until && !f() {
        std::thread::sleep(Duration::from_millis(2));
    }
    f()
}

#[test]
fn a_device_is_opened_once_for_all_who_ask_and_closed_after_the_last() {
    let (hub, made) = (Hub::new(), Made::new(&["Pads", "Keys"], &[]));
    hub.stand_in(made.clone());
    assert!(hub.hear(Who::Routes, None).is_empty() && hub.look().is_empty());
    assert_eq!(made.listed.load(Ordering::Relaxed), 0, "nobody asks: the list is not read");
    let (routes, got) = hears();
    let (flows, other) = hears();
    assert!(hub.hear(Who::Routes, Some((these(&["Pads"]), routes))).is_empty());
    assert_eq!(made.opened(), ["Pads"]);
    assert!(hub.hear(Who::Flows, Some((these(&["Pads"]), flows))).is_empty());
    assert!(made.says("Pads", [0x90, 1, 2]) && !made.says("Keys", [0x90, 1, 2]));
    assert!(soon(|| got.locked().len() == 1 && other.locked().len() == 1));
    let (learns, all) = hears();
    hub.hear(Who::Learns, Some((Which::All, learns)));
    assert_eq!(made.opened(), ["Keys", "Pads"]);
    made.says("Keys", [0xb0, 7, 9]);
    assert!(soon(|| all.locked().len() == 1));
    assert_eq!(got.locked().len(), 1, "only what it asked for");
    hub.hear(Who::Learns, None);
    hub.hear(Who::Routes, None);
    assert_eq!(made.opened(), ["Pads"], "the flows still hear it");
    hub.hear(Who::Flows, None);
    assert!(made.opened().is_empty() && !hub.open());
}

#[test]
fn one_that_is_away_or_held_is_said_and_heard_once_it_is_there() {
    let (hub, made) = (Hub::new(), Made::new(&["Pads"], &["Pads"]));
    hub.stand_in(made.clone());
    made.held.locked().push("Pads".into());
    let (tells, got) = hears();
    let not = hub.hear(Who::Routes, Some((these(&["Pads", "Keys"]), tells)));
    assert_eq!((not.get("Pads"), not.get("Keys")), (Some(&No::Held), Some(&No::Away)));
    assert_eq!((hub.open_out("Pads").err(), hub.open_out("Keys").err()), (Some(No::Held), Some(No::Away)));
    made.held.locked().clear();
    made.ins.locked().push("Keys".into());
    assert!(hub.look().is_empty());
    made.says("Keys", [0x90, 1, 1]);
    assert!(soon(|| got.locked().len() == 1));
    // Unplugged, and back.
    made.ins.locked().retain(|n| n != "Keys");
    assert_eq!(hub.look().get("Keys"), Some(&No::Away));
    assert_eq!(made.opened(), ["Pads"]);
    made.ins.locked().push("Keys".into());
    assert!(hub.look().is_empty() && made.opened() == ["Keys", "Pads"]);
    assert!(hub.open_out("Pads").unwrap().say([0x90, 1, 1]));
    hub.end();
    assert!(made.opened().is_empty());
}

#[test]
fn two_of_one_name_are_told_apart() {
    assert_eq!(told_apart(["Pads", "Keys", "Pads ", "Pads"].map(str::to_string).into()), ["Pads", "Keys", "Pads (2)", "Pads (3)"]);
}

/// The system's own list can be read; nothing of it is opened.
#[cfg(any(windows, target_os = "macos"))]
#[test]
fn the_computers_devices_are_listed() {
    let (ins, outs) = Hub::new().devices();
    println!("{} that speak, {} that can be spoken to", ins.len(), outs.len());
    assert!(ins.iter().chain(&outs).all(|n| !n.is_empty()));
}
