//! The MIDI devices of this computer (batch 1237): opened while a route, a flow or a window that asks which pad was pressed needs one,
//! and each once, as Windows lets one program at a time open a device: what it says goes to all who asked for it. Without any of them
//! nothing is open, no thread runs, and the list of devices is not read.
//!
//! What a device says comes on a thread of its driver's, which is left at once ([`Hub`]'s own thread tells the rest).

use orbiters_core::locks::*;
use std::collections::{BTreeSet, HashMap};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{Arc, Mutex};

/// What a device said, before the hub's thread took it: more than a second of every knob turned at once.
const QUEUE: usize = 4_096;

/// Why a device cannot be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum No {
    /// It is not connected.
    Away,
    /// Another program has it.
    Held,
}

pub(super) type Hears = Arc<dyn Fn([u8; 3]) + Send + Sync>;
/// Who asked for devices is told the one that spoke and its message.
pub(super) type Tells = Arc<dyn Fn(&str, [u8; 3]) + Send + Sync>;

pub(super) trait Out: Send {
    /// One message; false: the device is gone.
    fn say(&self, message: [u8; 3]) -> bool;
}

/// Something open, for as long as it is kept.
pub(super) trait Open: Send {}

/// The devices: the system's, or a test's.
pub(super) trait Machine: Send + Sync {
    fn ins(&self) -> Vec<String>;
    fn outs(&self) -> Vec<String>;
    /// The one at that place of the list.
    fn open_in(&self, at: usize, hears: Hears) -> Result<Box<dyn Open>, No>;
    fn open_out(&self, at: usize) -> Result<Box<dyn Out>, No>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Who {
    Routes,
    Flows,
    /// A window asks which pad is pressed.
    Learns,
}

/// Which devices are asked for.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Which {
    These(BTreeSet<String>),
    All,
}

impl Which {
    fn has(&self, name: &str) -> bool {
        match self {
            Which::These(names) => names.contains(name),
            Which::All => true,
        }
    }
}

type Ears = Arc<Mutex<HashMap<Who, (Which, Tells)>>>;

#[derive(Default)]
struct Held {
    open: HashMap<String, Box<dyn Open>>,
    not: HashMap<String, No>,
    /// To the hub's thread, which ends once nothing is open and this is let go.
    says: Option<SyncSender<(Arc<str>, [u8; 3])>>,
}

pub(super) struct Hub {
    machine: Mutex<Arc<dyn Machine>>,
    held: Mutex<Held>,
    ears: Ears,
}

/// A second device of one name is "name (2)".
fn told_apart(names: Vec<String>) -> Vec<String> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    names
        .into_iter()
        .map(|n| {
            let n = n.trim().to_string();
            let count = seen.entry(n.clone()).or_default();
            *count += 1;
            if *count > 1 { format!("{n} ({count})") } else { n }
        })
        .collect()
}

/// Devices by name alone, for the pictures of the app: nothing of the computer's is listed or opened.
struct Named(Vec<String>, Vec<String>);

impl Machine for Named {
    fn ins(&self) -> Vec<String> {
        self.0.clone()
    }

    fn outs(&self) -> Vec<String> {
        self.1.clone()
    }

    fn open_in(&self, _: usize, _: Hears) -> Result<Box<dyn Open>, No> {
        Err(No::Away)
    }

    fn open_out(&self, _: usize) -> Result<Box<dyn Out>, No> {
        Err(No::Away)
    }
}

impl super::Controller {
    pub(crate) fn midi_stand_in(&self, ins: &[&str], outs: &[&str]) {
        let own = |names: &[&str]| names.iter().map(|n| n.to_string()).collect();
        *self.midi.machine.locked() = Arc::new(Named(own(ins), own(outs)));
    }
}

impl Hub {
    pub(super) fn new() -> Hub {
        // A test's computer has no device but the test's own.
        #[cfg(test)]
        let machine: Arc<dyn Machine> = tests::Made::new(&[], &[]);
        #[cfg(not(test))]
        let machine: Arc<dyn Machine> = Arc::new(Here);
        Hub { machine: Mutex::new(machine), held: Mutex::default(), ears: Ears::default() }
    }

    #[cfg(test)]
    pub(super) fn stand_in(&self, machine: Arc<dyn Machine>) {
        *self.machine.locked() = machine;
    }

    fn machine(&self) -> Arc<dyn Machine> {
        self.machine.locked().clone()
    }

    /// The devices connected: those that speak, those that can be spoken to.
    pub(super) fn devices(&self) -> (Vec<String>, Vec<String>) {
        let m = self.machine();
        (told_apart(m.ins()), told_apart(m.outs()))
    }

    /// `who` is told what `which` say from now on, in place of what it asked before; none: nothing any more. Why some cannot be heard.
    pub(super) fn hear(&self, who: Who, which: Option<(Which, Tells)>) -> HashMap<String, No> {
        {
            let mut ears = self.ears.locked();
            match which {
                Some(asked) => _ = ears.insert(who, asked),
                None if ears.remove(&who).is_none() => return HashMap::new(),
                None => {}
            }
        }
        self.look()
    }

    /// Opens what is asked for and was not there, lets go of what nobody asks for or is gone. Why some cannot be heard.
    pub(super) fn look(&self) -> HashMap<String, No> {
        let mut held = self.held.locked();
        let asked: Vec<Which> = self.ears.locked().values().map(|(w, _)| w.clone()).collect();
        if asked.is_empty() && held.open.is_empty() {
            held.not.clear();
            return HashMap::new();
        }
        let machine = self.machine();
        let there = if asked.is_empty() { Vec::new() } else { told_apart(machine.ins()) };
        held.open.retain(|name, _| there.contains(name) && asked.iter().any(|w| w.has(name)));
        held.not.clear();
        for (at, name) in there.iter().enumerate().filter(|(_, n)| asked.iter().any(|w| w.has(n))) {
            if held.open.contains_key(name) {
                continue;
            }
            let Some(says) = held.says.clone().or_else(|| self.thread()) else { continue };
            held.says = Some(says.clone());
            let speaker: Arc<str> = name.as_str().into();
            match machine.open_in(at, Arc::new(move |m| drop(says.try_send((speaker.clone(), m))))) {
                Ok(open) => _ = held.open.insert(name.clone(), open),
                Err(no) => _ = held.not.insert(name.clone(), no),
            }
        }
        for which in &asked {
            if let Which::These(names) = which {
                for name in names.iter().filter(|n| !there.contains(n)) {
                    held.not.insert(name.clone(), No::Away);
                }
            }
        }
        if held.open.is_empty() {
            held.says = None;
        }
        held.not.clone()
    }

    fn thread(&self) -> Option<SyncSender<(Arc<str>, [u8; 3])>> {
        let (says, said) = sync_channel::<(Arc<str>, [u8; 3])>(QUEUE);
        let ears = self.ears.clone();
        let tells = move || {
            while let Ok((name, message)) = said.recv() {
                let to: Vec<Tells> = ears.locked().values().filter(|(w, _)| w.has(&name)).map(|(_, t)| t.clone()).collect();
                to.iter().for_each(|t| t(&name, message));
            }
        };
        std::thread::Builder::new().name("midi".into()).spawn(tells).ok().map(|_| says)
    }

    pub(super) fn open_out(&self, name: &str) -> Result<Box<dyn Out>, No> {
        let machine = self.machine();
        let at = told_apart(machine.outs()).iter().position(|n| n == name).ok_or(No::Away)?;
        machine.open_out(at)
    }

    /// Whether any device is open to be heard.
    pub(super) fn open(&self) -> bool {
        !self.held.locked().open.is_empty()
    }

    pub(super) fn end(&self) {
        self.ears.locked().clear();
        self.look();
    }
}

/// This computer's devices, as Windows' own MIDI or a Mac's Core MIDI has them.
struct Here;

/// Whether MIDI devices can be used here at all.
pub(crate) const HERE: bool = cfg!(any(windows, target_os = "macos"));

#[cfg(target_os = "macos")]
#[path = "midi_mac.rs"]
mod mac;

#[cfg(not(any(windows, target_os = "macos")))]
impl Machine for Here {
    fn ins(&self) -> Vec<String> {
        Vec::new()
    }

    fn outs(&self) -> Vec<String> {
        Vec::new()
    }

    fn open_in(&self, _: usize, _: Hears) -> Result<Box<dyn Open>, No> {
        Err(No::Away)
    }

    fn open_out(&self, _: usize) -> Result<Box<dyn Out>, No> {
        Err(No::Away)
    }
}

#[cfg(windows)]
mod here {
    use super::{Hears, Here, Machine, No, Open, Out};
    use windows::Win32::Media::Audio::{
        midiInClose, midiInGetDevCapsW, midiInGetNumDevs, midiInOpen, midiInReset, midiInStart, midiOutClose, midiOutGetDevCapsW, midiOutGetNumDevs, midiOutOpen, midiOutShortMsg, CALLBACK_FUNCTION, CALLBACK_NULL, HMIDIIN, HMIDIOUT, MIDIINCAPSW, MIDIOUTCAPSW,
    };
    use windows::Win32::Media::MM_MIM_DATA;

    /// MMSYSERR_ALLOCATED, MMSYSERR_NOMEM: how Windows says that another program has a device.
    const ALLOCATED: [u32; 2] = [4, 7];

    fn no(code: u32) -> No {
        if ALLOCATED.contains(&code) { No::Held } else { No::Away }
    }

    fn name(raw: [u16; 32]) -> String {
        String::from_utf16_lossy(&raw[..raw.iter().position(|c| *c == 0).unwrap_or(raw.len())])
    }

    struct In {
        handle: HMIDIIN,
        /// What the driver's thread is given: let go once the device is closed.
        hears: *mut Hears,
    }

    // SAFETY: a handle and what its callback reads may be used from any thread; `hears` is only freed here, after the close.
    unsafe impl Send for In {}
    impl Open for In {}

    impl Drop for In {
        fn drop(&mut self) {
            // SAFETY: opened by `open_in` and closed once. A device unplugged meanwhile only refuses; after the close no callback comes.
            unsafe {
                midiInReset(self.handle);
                if midiInClose(self.handle) == 0 {
                    drop(Box::from_raw(self.hears));
                }
            }
        }
    }

    /// The driver's thread: takes a copy and is gone.
    unsafe extern "system" fn hears(_: HMIDIIN, what: u32, instance: usize, message: usize, _: usize) {
        if what == MM_MIM_DATA {
            let [status, a, b, _] = (message as u32).to_le_bytes();
            // SAFETY: `instance` is the box `open_in` made, alive until the device is closed.
            let hears = unsafe { &*(instance as *const Hears) };
            hears([status, a, b]);
        }
    }

    struct To(HMIDIOUT);

    // SAFETY: a handle of the system's, used from one thread at a time.
    unsafe impl Send for To {}

    impl Out for To {
        fn say(&self, [status, a, b]: [u8; 3]) -> bool {
            // SAFETY: an open handle and a message in a number.
            unsafe { midiOutShortMsg(self.0, u32::from_le_bytes([status, a, b, 0])) == 0 }
        }
    }

    impl Drop for To {
        fn drop(&mut self) {
            // SAFETY: opened by `open_out`, closed once.
            unsafe { midiOutClose(self.0) };
        }
    }

    impl Machine for Here {
        fn ins(&self) -> Vec<String> {
            // SAFETY: each device's description is read into a buffer of the size said.
            (0..unsafe { midiInGetNumDevs() } as usize)
                .map(|n| {
                    let mut caps = MIDIINCAPSW::default();
                    unsafe { midiInGetDevCapsW(n, &mut caps, size_of::<MIDIINCAPSW>() as u32) };
                    name(caps.szPname)
                })
                .collect()
        }

        fn outs(&self) -> Vec<String> {
            // SAFETY: as `ins`.
            (0..unsafe { midiOutGetNumDevs() } as usize)
                .map(|n| {
                    let mut caps = MIDIOUTCAPSW::default();
                    unsafe { midiOutGetDevCapsW(n, &mut caps, size_of::<MIDIOUTCAPSW>() as u32) };
                    name(caps.szPname)
                })
                .collect()
        }

        fn open_in(&self, at: usize, to: Hears) -> Result<Box<dyn Open>, No> {
            let to = Box::into_raw(Box::new(to));
            let mut handle = HMIDIIN::default();
            // SAFETY: the callback has the shape Windows calls it by, and `to` outlives the device (`In`).
            unsafe {
                let code = midiInOpen(&mut handle, at as u32, Some(hears as *const () as usize), Some(to as usize), CALLBACK_FUNCTION);
                if code != 0 {
                    drop(Box::from_raw(to));
                    return Err(no(code));
                }
                let open = In { handle, hears: to };
                match midiInStart(handle) {
                    0 => Ok(Box::new(open)),
                    code => Err(no(code)),
                }
            }
        }

        fn open_out(&self, at: usize) -> Result<Box<dyn Out>, No> {
            let mut handle = HMIDIOUT::default();
            // SAFETY: a handle for one device, closed by `To`.
            match unsafe { midiOutOpen(&mut handle, at as u32, None, None, CALLBACK_NULL) } {
                0 => Ok(Box::new(To(handle))),
                code => Err(no(code)),
            }
        }
    }
}

#[cfg(test)]
#[path = "midi_tests.rs"]
pub(in crate::controller) mod tests;
