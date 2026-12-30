//! The avatar's thread is woken when it asked to be: while it is there it is one of Windows' multimedia threads, as the sound's are, and Windows keeps
//! this process's timers and its processors' speed as they are.
//!
//! A thread of ordinary priority waited behind whatever else the computer did, about 18 ms in one of eight turns of the first long sessions
//! (2026-12-30). And Windows 11 takes a process with no window in view for one nobody looks at: its timers may ring by the system's own clock then,
//! every 15.6 ms, and it may be given the slow processors. What is in the headset is no window.
use orbiters_core::locks::*;
use std::sync::Mutex;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, AvSetMmThreadPriority, GetCurrentProcess, GetCurrentThread, GetPriorityClass, ProcessPowerThrottling, SetProcessInformation,
    SetThreadPriority, AVRT_PRIORITY_HIGH, PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION,
    PROCESS_POWER_THROTTLING_STATE, THREAD_PRIORITY_HIGHEST,
};

/// How many threads are to be on time: the first asks Windows for it, and the last leaves it to Windows again.
static WATCHED: Mutex<u32> = Mutex::new(0);

/// For as long as this is there. For the thread that made it alone.
pub struct OnTime {
    task: Option<HANDLE>,
}

impl OnTime {
    pub fn new() -> Self {
        // SAFETY: this thread's own handle, and its own priority: what it has where Windows' multimedia service is off.
        let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
        let mut index = 0;
        // SAFETY: a task Windows has by itself, and a valid out parameter; given back in `Drop`, on this same thread (a `HANDLE` goes to no other).
        let task = unsafe { AvSetMmThreadCharacteristicsW(windows::core::w!("Games"), &mut index).ok() }; // i18n: not shown (Windows' name of the task)
        if let Some(task) = task {
            // SAFETY: the task of a moment ago.
            let _ = unsafe { AvSetMmThreadPriority(task, AVRT_PRIORITY_HIGH) };
        }
        let mut n = WATCHED.locked();
        *n += 1;
        let timers = *n > 1 || let_be();
        drop(n);
        log_info!(
            "worn avatar: its thread is a multimedia one: {task}, its process is of priority class {class}, and Windows lets its timers be: {timers}", // i18n: not shown (the log)
            task = task.is_some(),
            // SAFETY: this process's own handle.
            class = unsafe { GetPriorityClass(GetCurrentProcess()) },
            timers = timers
        );
        Self { task }
    }
}

impl Drop for OnTime {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            // SAFETY: its own, once.
            let _ = unsafe { AvRevertMmThreadCharacteristics(task) };
        }
        let mut n = WATCHED.locked();
        *n -= 1;
        if *n == 0 {
            throttling(0);
        }
    }
}

/// Neither slower processors nor coarser timers for this process. (Windows 10 does not know the timers' part, and leaves them be.)
fn let_be() -> bool {
    throttling(PROCESS_POWER_THROTTLING_EXECUTION_SPEED | PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION) || throttling(PROCESS_POWER_THROTTLING_EXECUTION_SPEED)
}

/// `control`: what is said for this process, and that is that it is off; the rest is Windows' to decide.
fn throttling(control: u32) -> bool {
    let state = PROCESS_POWER_THROTTLING_STATE { Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION, ControlMask: control, StateMask: 0 };
    // SAFETY: this process's own handle, and a structure of the size told.
    unsafe { SetProcessInformation(GetCurrentProcess(), ProcessPowerThrottling, (&raw const state).cast(), std::mem::size_of_val(&state) as u32) }.is_ok()
}
