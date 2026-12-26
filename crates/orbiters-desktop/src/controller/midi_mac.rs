//! A Mac's MIDI devices, as Core MIDI has them: those that are plugged in, those of its networks and the ones programs make. Several
//! programs hear one device there at once, so none is ever another's. macOS asks the person nothing for them.

use super::{Hears, Here, Machine, No, Open, Out};
use objc2_core_foundation::{CFRetained, CFString};
use orbiters_core::locks::*;
use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

type Name = *const CFString;
type Reads = unsafe extern "C" fn(list: *const u8, port: *mut c_void, source: *mut c_void);

#[link(name = "CoreMIDI", kind = "framework")]
unsafe extern "C" {
    static kMIDIPropertyDisplayName: Name;
    static kMIDIPropertyOffline: Name;
    fn MIDIClientCreate(name: Name, notify: *const c_void, context: *mut c_void, client: *mut u32) -> i32;
    fn MIDIInputPortCreate(client: u32, name: Name, reads: Reads, context: *mut c_void, port: *mut u32) -> i32;
    fn MIDIOutputPortCreate(client: u32, name: Name, port: *mut u32) -> i32;
    fn MIDIPortConnectSource(port: u32, source: u32, context: *mut c_void) -> i32;
    fn MIDIPortDispose(port: u32) -> i32;
    fn MIDIGetNumberOfSources() -> usize;
    fn MIDIGetSource(at: usize) -> u32;
    fn MIDIGetNumberOfDestinations() -> usize;
    fn MIDIGetDestination(at: usize) -> u32;
    fn MIDIObjectGetStringProperty(object: u32, property: Name, value: *mut Name) -> i32;
    fn MIDIObjectGetIntegerProperty(object: u32, property: Name, value: *mut i32) -> i32;
    fn MIDISend(port: u32, to: u32, list: *const u8) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRunLoopRun();
}

/// This process at Core MIDI, made when a device is first looked for. Its list of devices is kept up to date on the run loop of the
/// thread that made it: a thread of its own, which sleeps.
pub(super) fn client() -> Option<u32> {
    static CLIENT: OnceLock<Option<u32>> = OnceLock::new();
    *CLIENT.get_or_init(|| {
        let (made, is) = std::sync::mpsc::channel();
        let runs = move || {
            let mut client = 0;
            // SAFETY: a name that lives through the call, no callback, and a number of ours to write to.
            let code = unsafe { MIDIClientCreate(&*CFString::from_static_str("Orbiters - N4N0"), std::ptr::null(), std::ptr::null_mut(), &mut client) };
            let _ = made.send((code == 0).then_some(client));
            if code == 0 {
                loop {
                    // SAFETY: this thread's own run loop. It comes back only with nothing to wait for.
                    unsafe { CFRunLoopRun() };
                    std::thread::sleep(std::time::Duration::from_secs(1));
                }
            }
        };
        std::thread::Builder::new().name("midi-devices".into()).spawn(runs).ok()?;
        is.recv().ok()?
    })
}

/// Whether a device of the list is still there: one that is unplugged is offline, one whose program ended is no more.
fn there(end: u32) -> bool {
    // One that programs make has no such thing as a plug: Core MIDI does not know the property. (Of one that is gone it says -50.)
    const NOT_KNOWN: i32 = -10835;
    let mut offline = 0;
    // SAFETY: a value of Core MIDI's read into a variable of ours.
    let code = unsafe { MIDIObjectGetIntegerProperty(end, kMIDIPropertyOffline, &mut offline) };
    code == NOT_KNOWN || (code == 0 && offline == 0)
}

fn name(end: u32) -> Option<String> {
    if !there(end) {
        return None;
    }
    let mut name: Name = std::ptr::null();
    // SAFETY: a value of Core MIDI's read into a variable of ours; the string it gives is ours to release.
    unsafe {
        MIDIObjectGetStringProperty(end, kMIDIPropertyDisplayName, &mut name);
        Some(CFRetained::from_raw(NonNull::new(name.cast_mut())?).to_string()).filter(|n| !n.trim().is_empty())
    }
}

/// The devices there now, as (Core MIDI's number, name).
fn ends(speak: bool) -> Vec<(u32, String)> {
    if client().is_none() {
        return Vec::new();
    }
    // SAFETY: plain queries; a place that is gone meanwhile gives none.
    unsafe {
        let count = if speak { MIDIGetNumberOfSources() } else { MIDIGetNumberOfDestinations() };
        (0..count).map(|at| if speak { MIDIGetSource(at) } else { MIDIGetDestination(at) }).filter_map(|end| Some((end, name(end)?))).collect()
    }
}

/// Who hears each device that is open, by a number that Core MIDI's thread gives back: one that is closed is no more in here.
static HEARD: Mutex<Option<HashMap<usize, Hears>>> = Mutex::new(None);

struct In {
    port: u32,
    id: usize,
}

impl Open for In {}

impl Drop for In {
    fn drop(&mut self) {
        // SAFETY: made by `open_in`, disposed of once.
        unsafe { MIDIPortDispose(self.port) };
        HEARD.locked().as_mut().and_then(|heard| heard.remove(&self.id));
    }
}

/// Core MIDI's thread: hands on what came and is gone.
unsafe extern "C" fn reads(list: *const u8, port: *mut c_void, _: *mut c_void) {
    let Some(hears) = HEARD.locked().as_ref().and_then(|heard| heard.get(&(port as usize)).cloned()) else { return };
    // SAFETY: Core MIDI's list of packets, alive for the call and read as <CoreMIDI/MIDIServices.h> lays it out: a count, then for each
    // packet its time (8 bytes), its length (2) and as many bytes, the next one at a multiple of 4.
    unsafe {
        let count = list.cast::<u32>().read_unaligned();
        let mut packet = list.add(4);
        for _ in 0..count {
            let length = usize::from(packet.add(8).cast::<u16>().read_unaligned());
            messages(std::slice::from_raw_parts(packet.add(10), length), |m| hears(m));
            let end = packet.add(10 + length);
            packet = if cfg!(target_arch = "aarch64") { end.add(end.align_offset(4)) } else { end };
        }
    }
}

/// The notes, knobs and the like in what a device said at one time; what is between them (a clock, a maker's own long message, or the
/// rest of one) is nobody's here.
fn messages(mut said: &[u8], mut each: impl FnMut([u8; 3])) {
    while let Some(&status) = said.first() {
        let length = match status {
            0x80..=0xBF | 0xE0..=0xEF | 0xF2 => 3,
            0xC0..=0xDF | 0xF1 | 0xF3 => 2,
            _ => 1,
        };
        let Some((message, rest)) = said.split_at_checked(length) else { return };
        if (0x80..0xF0).contains(&status) {
            each([status, message[1], message.get(2).copied().unwrap_or(0)]);
        }
        said = rest;
    }
}

struct To {
    port: u32,
    to: u32,
}

impl Out for To {
    fn say(&self, [status, a, b]: [u8; 3]) -> bool {
        let length: u16 = if (0xC0..0xE0).contains(&status) { 2 } else { 3 };
        // One packet, for now (a time of 0), laid out as in `reads`.
        #[repr(C, align(4))]
        struct List([u8; 20]);
        let mut list = List([0; 20]);
        list.0[..4].copy_from_slice(&1u32.to_ne_bytes());
        list.0[12..14].copy_from_slice(&length.to_ne_bytes());
        list.0[14..17].copy_from_slice(&[status, a, b]);
        // (Core MIDI takes a message for a device that is gone as for any other.)
        // SAFETY: an open port and a whole list of ours.
        there(self.to) && unsafe { MIDISend(self.port, self.to, list.0.as_ptr()) == 0 }
    }
}

impl Drop for To {
    fn drop(&mut self) {
        // SAFETY: made by `open_out`, disposed of once.
        unsafe { MIDIPortDispose(self.port) };
    }
}

impl Machine for Here {
    fn ins(&self) -> Vec<String> {
        ends(true).into_iter().map(|(_, name)| name).collect()
    }

    fn outs(&self) -> Vec<String> {
        ends(false).into_iter().map(|(_, name)| name).collect()
    }

    fn open_in(&self, at: usize, to: Hears) -> Result<Box<dyn Open>, No> {
        static NEXT: AtomicUsize = AtomicUsize::new(1);
        let client = client().ok_or(No::Away)?;
        let (source, _) = ends(true).into_iter().nth(at).ok_or(No::Away)?;
        let (id, mut port) = (NEXT.fetch_add(1, Ordering::Relaxed), 0);
        HEARD.locked().get_or_insert_default().insert(id, to);
        // SAFETY: a callback of the shape Core MIDI calls it by, given a number and no memory; the port is disposed of by `In`.
        let made = unsafe { MIDIInputPortCreate(client, &*CFString::from_static_str("in"), reads, id as *mut c_void, &mut port) } == 0;
        let open = In { port, id };
        // SAFETY: the port just made and a device of the list.
        if made && unsafe { MIDIPortConnectSource(port, source, std::ptr::null_mut()) } == 0 { Ok(Box::new(open)) } else { Err(No::Away) }
    }

    fn open_out(&self, at: usize) -> Result<Box<dyn Out>, No> {
        let client = client().ok_or(No::Away)?;
        let (to, _) = ends(false).into_iter().nth(at).ok_or(No::Away)?;
        let mut port = 0;
        // SAFETY: a port of ours, disposed of by `To`.
        if unsafe { MIDIOutputPortCreate(client, &*CFString::from_static_str("out"), &mut port) } == 0 { Ok(Box::new(To { port, to })) } else { Err(No::Away) }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Hub, Which, Who};
    use super::*;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    #[link(name = "CoreMIDI", kind = "framework")]
    unsafe extern "C" {
        fn MIDISourceCreate(client: u32, name: Name, source: *mut u32) -> i32;
        fn MIDIDestinationCreate(client: u32, name: Name, reads: Reads, context: *mut c_void, destination: *mut u32) -> i32;
        fn MIDIReceived(source: u32, list: *const u8) -> i32;
        fn MIDIEndpointDispose(end: u32) -> i32;
    }

    fn within(mut is: impl FnMut() -> bool) -> bool {
        let began = Instant::now();
        while began.elapsed() < Duration::from_secs(5) {
            if is() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }

    #[test]
    fn what_a_device_says_is_taken_apart() {
        let read = |said: &[u8]| {
            let mut out = Vec::new();
            messages(said, |m| out.push(m));
            out
        };
        assert_eq!(read(&[0x90, 60, 127, 0xF8, 0xC1, 5, 0xB2, 7, 90]), [[0x90, 60, 127], [0xC1, 5, 0], [0xB2, 7, 90]]);
        assert_eq!(read(&[0xF0, 1, 2, 3, 0xF7, 0x80, 1, 0]), [[0x80, 1, 0]], "a maker's own message is passed over");
        assert_eq!(read(&[9, 9, 0xF7, 0x90, 1]), [[0u8; 3]; 0], "the end of one, and half a note");
    }

    /// Devices made by this test (no program of the person's is one): heard, spoken to, gone, and there again.
    #[test]
    fn a_macs_devices_are_heard_and_spoken_to_and_come_and_go() {
        let own = format!("Orbiters test pads {}", std::process::id());
        let named = CFString::from_str(&own);
        let client = client().expect("Core MIDI");
        let hub = Hub::new();
        hub.stand_in(Arc::new(Here));
        let source = || {
            let mut source = 0;
            // SAFETY: a virtual device of this process.
            assert_eq!(unsafe { MIDISourceCreate(client, &*named, &mut source) }, 0);
            source
        };
        let pads = source();
        assert!(within(|| hub.devices().0.contains(&own)), "{:?}", hub.devices());
        let heard: Arc<Mutex<Vec<(String, [u8; 3])>>> = Arc::default();
        let tells = heard.clone();
        let which = Which::These([own.clone()].into());
        let not = hub.hear(Who::Routes, Some((which, Arc::new(move |name: &str, m| tells.lock().unwrap().push((name.into(), m))))));
        assert!(not.is_empty() && hub.open(), "{not:?}");
        // Two packets in one list: the second starts at a multiple of 4.
        let mut list = vec![0u8; 4];
        list[..4].copy_from_slice(&2u32.to_ne_bytes());
        for m in [[0x92u8, 36, 100], [0xB2, 7, 90]] {
            list.extend([0u8; 8]);
            list.extend(3u16.to_ne_bytes());
            list.extend(m);
            list.extend(std::iter::repeat_n(0, list.len().next_multiple_of(4) - list.len()));
        }
        let says = |from: u32| assert_eq!(unsafe { MIDIReceived(from, list.as_ptr()) }, 0);
        says(pads);
        assert!(within(|| heard.lock().unwrap().len() == 2), "{:?}", heard.lock().unwrap());
        assert_eq!(*heard.lock().unwrap(), [(own.clone(), [0x92, 36, 100]), (own.clone(), [0xB2, 7, 90])]);
        // Unplugged: said, and heard again once it is back.
        unsafe { MIDIEndpointDispose(pads) };
        assert!(within(|| hub.look().get(&own) == Some(&No::Away)) && !hub.open());
        let pads = source();
        assert!(within(|| hub.look().is_empty()) && hub.open());
        says(pads);
        assert!(within(|| heard.lock().unwrap().len() == 4));
        hub.end();
        says(pads);
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(heard.lock().unwrap().len(), 4, "nobody asks any more");
        unsafe { MIDIEndpointDispose(pads) };

        // One that is spoken to.
        static TOLD: Mutex<Vec<u8>> = Mutex::new(Vec::new());
        unsafe extern "C" fn told(list: *const u8, _: *mut c_void, _: *mut c_void) {
            // SAFETY: one packet of three bytes, as `say` sends it.
            TOLD.lock().unwrap().extend(unsafe { std::slice::from_raw_parts(list.add(14), 3) });
        }
        let mut lights = 0;
        // SAFETY: a virtual device of this process, disposed of below.
        assert_eq!(unsafe { MIDIDestinationCreate(client, &*named, told, std::ptr::null_mut(), &mut lights) }, 0);
        assert!(within(|| hub.devices().1.contains(&own)));
        let out = hub.open_out(&own).unwrap();
        assert!(out.say([0x90, 5, 64]) && within(|| *TOLD.lock().unwrap() == [0x90, 5, 64]));
        unsafe { MIDIEndpointDispose(lights) };
        assert!(within(|| hub.open_out(&own).is_err()));
        assert!(!out.say([0x90, 5, 64]), "it is gone");
        let began = Instant::now();
        let pads = source();
        (0..1_000).for_each(|_| assert!(there(pads)));
        assert!(began.elapsed() < Duration::from_millis(200), "asked before every message: {:?}", began.elapsed());
        unsafe { MIDIEndpointDispose(pads) };
    }
}
