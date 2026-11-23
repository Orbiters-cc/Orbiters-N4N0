//! The VRChats running on this computer, from the system's own list of processes ([`crate::programs::scan`]): no process is
//! opened for it, VRChat's least of all.

/// FILETIME (100 ns since 1601) to Unix seconds.
const UNIX_FROM_1601_S: u64 = 11_644_473_600;

/// The processes running now: id, name (lower case), start (Unix seconds; 0 when unknown). One list of the system's, as Task
/// Manager reads it (review finding 3; sysinfo opened every process with memory-read rights, a few times a second).
pub fn processes() -> Vec<(u32, String, u64)> {
    crate::programs::scan().into_iter().map(|p| (p.pid, p.name.to_lowercase(), (p.created / 10_000_000).saturating_sub(UNIX_FROM_1601_S))).collect()
}

/// Whether a process of this name (lower case) is VRChat.
pub fn is_vrchat(name: &str) -> bool {
    matches!(name, "vrchat.exe" | "vrchat")
}

/// A VRChat process as the system's list has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Identity {
    /// Running, started at this time (Unix seconds; 0 when the system did not say).
    Running(u64),
    Gone,
    Unknown,
}

/// VRChat process `pid` as the system's list has it now: running since when, gone, or unknown (the list could not be read:
/// that proves no exit).
pub fn identity(pid: u32) -> Identity {
    identity_in(&processes(), pid)
}

fn identity_in(all: &[(u32, String, u64)], pid: u32) -> Identity {
    if all.is_empty() {
        return Identity::Unknown;
    }
    match all.iter().find(|(p, name, _)| *p == pid && is_vrchat(name)) {
        Some((_, _, start)) => Identity::Running(*start),
        None => Identity::Gone,
    }
}

/// The VRChats running now, by process id.
pub fn pids() -> Vec<u32> {
    starts().into_iter().map(|(pid, _)| pid).collect()
}

/// The VRChats running now with when each started (Unix seconds; 0 when Windows would not say).
pub fn starts() -> Vec<(u32, u64)> {
    processes().into_iter().filter(|(_, name, _)| is_vrchat(name)).map(|(pid, _, start)| (pid, start)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn processes_are_listed_without_opening_any() {
        // review finding 3: the system's own list, with names and start times (this test's process among them).
        let me = processes().into_iter().find(|(pid, _, _)| *pid == std::process::id()).expect("this process is listed");
        let now = std::time::SystemTime::now().duration_since(std::time::SystemTime::UNIX_EPOCH).unwrap().as_secs();
        assert!(me.1.ends_with(".exe") && me.2 > 0 && me.2 <= now && now - me.2 < 3600, "{me:?}");
    }

    #[test]
    fn a_vrchat_is_known_by_its_process_and_a_list_that_cannot_be_read_proves_nothing() {
        let all = vec![(5, "vrchat.exe".to_string(), 100), (6, "explorer.exe".to_string(), 50)];
        assert_eq!(identity_in(&all, 5), Identity::Running(100));
        assert_eq!(identity_in(&all, 6), Identity::Gone, "that number is another program's now");
        assert_eq!(identity_in(&all, 7), Identity::Gone);
        assert_eq!(identity_in(&[], 5), Identity::Unknown);
    }
}
