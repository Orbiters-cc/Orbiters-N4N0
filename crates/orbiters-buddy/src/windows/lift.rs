//! A graphics device is made and let go of with the help of threads Direct3D and the card's driver start in this process at the lowest
//! priority there is. With every core busy, which is just when the avatar makes way, they get their turn after seconds: letting go took
//! 5 seconds and coming back 14. For as long as this lives, those of this process have the priority of any other thread.

use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::Duration;
use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next};
use windows_sys::Win32::System::Threading::{GetCurrentProcessId, GetThreadPriority, OpenThread, SetThreadPriority, THREAD_PRIORITY_IDLE, THREAD_PRIORITY_NORMAL, THREAD_QUERY_LIMITED_INFORMATION, THREAD_SET_LIMITED_INFORMATION};

/// They come one by one while the device is made: so often it looks for new ones.
const EVERY: Duration = Duration::from_millis(20);

pub struct Lift(Option<(Sender<()>, std::thread::JoinHandle<()>)>);

impl Lift {
    pub fn new() -> Self {
        let (tx, rx) = channel::<()>();
        let begun = std::thread::Builder::new().name("buddy-lifts".into()).spawn(move || {
            let mut lifted = vec![];
            loop {
                lifted.extend(of_this_process().into_iter().filter(|t| turn(*t, THREAD_PRIORITY_IDLE, THREAD_PRIORITY_NORMAL)));
                if rx.recv_timeout(EVERY) != Err(RecvTimeoutError::Timeout) {
                    break;
                }
            }
            // (What they do for themselves later is to be in nobody's way.)
            let left = of_this_process();
            lifted.into_iter().filter(|t| left.contains(t)).for_each(|t| _ = turn(t, THREAD_PRIORITY_NORMAL, THREAD_PRIORITY_IDLE));
        });
        Self(begun.ok().map(|t| (tx, t)))
    }
}

impl Drop for Lift {
    fn drop(&mut self) {
        if let Some((tx, thread)) = self.0.take() {
            drop(tx);
            let _ = thread.join();
        }
    }
}

/// The threads of this process. (A list Windows makes: nothing of another process is opened.)
fn of_this_process() -> Vec<u32> {
    let mut all = vec![];
    // SAFETY: the entry says how large it is, and the list is closed after it was read.
    unsafe {
        let list = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        if list == INVALID_HANDLE_VALUE {
            return all;
        }
        let mut e = THREADENTRY32 { dwSize: size_of::<THREADENTRY32>() as u32, ..std::mem::zeroed() };
        let mut more = Thread32First(list, &mut e) != 0;
        while more {
            if e.th32OwnerProcessID == GetCurrentProcessId() {
                all.push(e.th32ThreadID);
            }
            more = Thread32Next(list, &mut e) != 0;
        }
        CloseHandle(list);
    }
    all
}

/// The thread `id` goes from the priority `from` to `to`; whether it was at `from`.
fn turn(id: u32, from: i32, to: i32) -> bool {
    // SAFETY: the handle is this function's own, and closed.
    unsafe {
        let t = OpenThread(THREAD_QUERY_LIMITED_INFORMATION | THREAD_SET_LIMITED_INFORMATION, 0, id);
        if t.is_null() {
            return false;
        }
        let was = GetThreadPriority(t) == from && SetThreadPriority(t, to) != 0;
        CloseHandle(t);
        was
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Threading::{GetCurrentThread, GetCurrentThreadId};

    /// A thread that began at the lowest priority has any other's meanwhile, and its own again after it; the others stay as they are.
    #[test]
    fn the_idle_ones_are_lifted_for_a_while() {
        let ((said, says), (go, goes)) = (channel(), channel::<()>());
        let idle = std::thread::spawn(move || {
            unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_IDLE) };
            said.send(unsafe { GetCurrentThreadId() }).unwrap();
            let _ = goes.recv();
        });
        let id = says.recv().unwrap();
        let is = |p: i32| {
            // (Asked by turning it to what it is.)
            (0..200).any(|_| turn(id, p, p) || { std::thread::sleep(Duration::from_millis(10)); false })
        };
        assert!(is(THREAD_PRIORITY_IDLE));
        let lift = Lift::new();
        assert!(is(THREAD_PRIORITY_NORMAL));
        drop(lift);
        assert!(turn(id, THREAD_PRIORITY_IDLE, THREAD_PRIORITY_IDLE));
        drop(go);
        idle.join().unwrap();
    }
}
