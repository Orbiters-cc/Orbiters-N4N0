//! For how long a whole process has done nothing: used no processor and read or wrote nothing (batch 1318). A start that waits for
//! what does not come (a graphics driver) is told so from a slow one, which always does one or the other: seen from outside, so that a
//! process that does not answer is read as well.

use std::time::{Duration, Instant};

/// What a process did so far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Work {
    /// Its threads' processor time, in 100 ns.
    cpu: u64,
    /// The pages read from the disk for it.
    pages: u32,
    /// The bytes it read and wrote.
    bytes: u64,
    /// Its threads, and how many of them are held from outside.
    threads: (u32, u32),
}

/// A process that only waits still turns now and then: this much processor time is nothing (20 ms, in 100 ns), and as many bytes.
const NOTHING: u64 = 200_000;
const NO_BYTES: u64 = 64 << 10;
/// A thread's state: it waits; and why, when somebody holds it (`KTHREAD_STATE`, `KWAIT_REASON`: Suspended and WrSuspended).
const WAITING: u32 = 5;
const SUSPENDED: [u32; 2] = [5, 12];

impl Work {
    /// How many threads it has, and how many of them are suspended: by a debugger, or a program that stops others.
    pub fn threads(&self) -> (u32, u32) {
        self.threads
    }

    /// What the process `pid` did so far, `except` one of its threads (the one that asks); none once it is gone.
    pub fn of(pid: u32, except: Option<u32>) -> Option<Self> {
        use windows::Wdk::System::SystemInformation::{NtQuerySystemInformation, SystemProcessInformation};
        // SYSTEM_PROCESS_INFORMATION's fixed part is 256 bytes on 64-bit Windows; its SYSTEM_THREAD_INFORMATIONs follow, 80 bytes each.
        const PROCESS: usize = 256;
        const THREAD: usize = 80;
        let mut buffer = vec![0u64; 128 * 1024];
        for _ in 0..6 {
            let mut needed = 0u32;
            // SAFETY: the buffer is as large as said, and aligned for the system's own structures.
            let status = unsafe { NtQuerySystemInformation(SystemProcessInformation, buffer.as_mut_ptr().cast(), (buffer.len() * 8) as u32, &mut needed) };
            if status.is_ok() {
                break;
            }
            buffer = vec![0u64; (needed as usize / 8).max(buffer.len()) + 16 * 1024];
        }
        let word = |at: usize| buffer.get(at / 8).copied().unwrap_or_default();
        let half = |at: usize| (word(at & !7) >> ((at & 7) * 8)) as u32;
        let mut at = 0;
        loop {
            if word(at + 80) as u32 == pid && pid != 0 {
                let threads = (0..half(at + 4) as usize).map(|i| at + PROCESS + i * THREAD);
                let held = threads.clone().filter(|t| half(t + 68) == WAITING && SUSPENDED.contains(&half(t + 72))).count() as u32;
                let cpu = threads.filter(|t| Some(word(t + 48) as u32) != except).map(|t| word(t) + word(t + 8)).sum();
                return Some(Self { cpu, pages: half(at + 16), bytes: word(at + 232).wrapping_add(word(at + 240)), threads: (half(at + 4), held) });
            }
            match half(at) as usize {
                0 => return None,
                next => at += next,
            }
        }
    }

    fn is_nothing_since(&self, before: &Self) -> bool {
        // (a thread that ended took its time with it)
        self.cpu.abs_diff(before.cpu) <= NOTHING && self.pages == before.pages && self.bytes.wrapping_sub(before.bytes) < NO_BYTES
    }
}

/// Follows a process: looked at now and then, it says for how long nothing of it worked.
#[derive(Debug, Default)]
pub struct Idle {
    last: Option<(Work, Instant)>,
    /// When it was last asked of Windows, and what came of it: the question goes through every process of the computer.
    asked: Option<(u32, Instant, Duration)>,
}

impl Idle {
    /// For how long the process `pid` has done nothing, `except` one of its threads; looked at once a second at most.
    pub fn of(&mut self, pid: u32, except: Option<u32>) -> Duration {
        let now = Instant::now();
        match self.asked {
            Some((of, at, idle)) if of == pid && now.duration_since(at) < Duration::from_millis(900) => return idle,
            Some((of, ..)) if of != pid => self.last = None,
            _ => {}
        }
        let idle = self.seen(Work::of(pid, except), now);
        self.asked = Some((pid, now, idle));
        idle
    }

    /// It did `work` so far, seen `now`: for how long it has done nothing.
    fn seen(&mut self, work: Option<Work>, now: Instant) -> Duration {
        let Some(work) = work else {
            self.last = None;
            return Duration::ZERO;
        };
        match &self.last {
            Some((before, at)) if work.is_nothing_since(before) => now.saturating_duration_since(*at),
            _ => {
                self.last = Some((work, now));
                Duration::ZERO
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_counted_from_the_last_work_seen() {
        let begun = Instant::now();
        let at = |s| begun + Duration::from_secs(s);
        let done = |cpu, pages, bytes| Some(Work { cpu, pages, bytes, ..Work::default() });
        let mut idle = Idle::default();
        assert_eq!(idle.seen(done(5_000_000, 9, 1 << 20), at(0)), Duration::ZERO);
        // The little a waiting process turns is no work, however often it is looked at.
        assert_eq!(idle.seen(done(5_100_000, 9, (1 << 20) + 200), at(6)), Duration::from_secs(6));
        assert_eq!(idle.seen(done(5_150_000, 9, (1 << 20) + 900), at(12)), Duration::from_secs(12));
        // The processor, a page of the program read from the disk, a file: each is work.
        assert_eq!(idle.seen(done(5_900_000, 9, 1 << 20), at(13)), Duration::ZERO);
        assert_eq!(idle.seen(done(5_900_000, 10, 1 << 20), at(14)), Duration::ZERO);
        assert_eq!(idle.seen(done(5_900_000, 10, 2 << 20), at(15)), Duration::ZERO);
        assert_eq!(idle.seen(done(5_900_000, 10, 2 << 20), at(25)), Duration::from_secs(10));
        // Slow work adds up.
        assert_eq!(idle.seen(done(6_050_000, 10, 2 << 20), at(30)), Duration::from_secs(15));
        assert_eq!(idle.seen(done(6_200_000, 10, 2 << 20), at(35)), Duration::ZERO);
        assert_eq!(idle.seen(None, at(60)), Duration::ZERO, "gone");
    }

    #[test]
    fn this_process_is_read_and_one_that_is_gone_is_not() {
        let me = std::process::id();
        let before = Work::of(me, None).expect("this process");
        let until = Instant::now() + Duration::from_millis(120);
        let mut x = 1u64;
        while Instant::now() < until {
            x = std::hint::black_box(x.wrapping_mul(31));
        }
        let after = Work::of(me, None).expect("this process");
        assert!(!after.is_nothing_since(&before), "{before:?} {after:?}");
        assert!(Work::of(0xFFFF_FFF1, None).is_none());
    }
}
