//! The processes of this Mac as macOS tells them, asked without opening them.

use std::time::{Duration, Instant};

/// A process as macOS tells it: its parent, and when it was born (seconds, microseconds), as the engine records it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Process {
    pub parent: u32,
    pub birth: (u64, u32),
}

/// Process `pid` while it runs.
pub fn process(pid: u32) -> Option<Process> {
    if pid <= 1 {
        return None;
    }
    // SAFETY: a plain query into a structure of ours, its size passed.
    unsafe {
        let mut info: libc::proc_bsdinfo = std::mem::zeroed();
        let size = std::mem::size_of::<libc::proc_bsdinfo>() as i32;
        let got = libc::proc_pidinfo(pid as i32, libc::PROC_PIDTBSDINFO, 0, &mut info as *mut _ as *mut libc::c_void, size);
        // A zombie (SZOMB, 5) is gone.
        (got == size && info.pbi_status != 5).then_some(Process { parent: info.pbi_ppid, birth: (info.pbi_start_tvsec, info.pbi_start_tvusec as u32) })
    }
}

/// When process `pid` was born (seconds, microseconds) while it runs: what the engine records of its game.
pub fn born(pid: u32) -> Option<(u64, u32)> {
    process(pid).map(|p| p.birth)
}

/// The executable of process `pid` while it runs.
pub fn executable(pid: u32) -> Option<String> {
    process(pid)?;
    let mut buf = vec![0u8; 4 * libc::PATH_MAX as usize];
    // SAFETY: the buffer and its length are ours.
    let n = unsafe { libc::proc_pidpath(pid as i32, buf.as_mut_ptr() as *mut libc::c_void, buf.len() as u32) };
    (n > 0).then(|| String::from_utf8_lossy(&buf[..n as usize]).into_owned())
}

/// The engine's window server the launcher `launcher` started (its child `wsd`), with its birth.
pub fn window_server(launcher: u32) -> Option<(u32, (u64, u32))> {
    let named = |pid: &u32| executable(*pid).is_some_and(|exe| exe.rsplit('/').next() == Some("wsd"));
    pids().into_iter().filter(|pid| process(*pid).is_some_and(|p| p.parent == launcher)).find(named).and_then(|pid| Some((pid, process(pid).filter(|p| p.parent == launcher)?.birth)))
}

/// A process of this user's, as [`processes`] lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    pub pid: u32,
    pub ppid: u32,
    /// When it began (seconds, microseconds).
    pub birth: (u64, u32),
    pub cpu: f32,
    pub rss_kb: u64,
    pub state: String,
    /// The executable's whole path.
    pub exe: String,
}

/// The processes of this user, each read whole as one occupant of its number: its birth is the same before and after the
/// rest of it was read (one that changed hands meanwhile is left out). Its processor share is over a short moment.
pub fn processes() -> Vec<Listed> {
    let first: Vec<(u32, Process, Option<Task>)> = pids().into_iter().filter_map(|pid| Some((pid, process(pid)?, task(pid)))).collect();
    let began = Instant::now();
    std::thread::sleep(Duration::from_millis(300));
    let elapsed = began.elapsed().as_nanos() as f64;
    let mut all: Vec<Listed> = first
        .into_iter()
        .filter_map(|(pid, known, before)| {
            let exe = executable(pid)?;
            let after = task(pid);
            // A process the kernel calls runnable sleeps while none of its threads runs.
            let state = match state(pid).unwrap_or("?") {
                "R" if after.is_some_and(|t| t.running == 0) => "S".to_string(),
                state => state.to_string(),
            };
            let cpu = match (before, after) {
                (Some(a), Some(b)) => (b.nanoseconds.saturating_sub(a.nanoseconds) as f64 / elapsed * 100.0) as f32,
                _ => 0.0,
            };
            // Read last: everything above is of the process first seen, or nothing of it is kept.
            let still = process(pid)?;
            (still.birth == known.birth).then_some(Listed {
                pid,
                ppid: still.parent,
                birth: known.birth,
                cpu,
                rss_kb: after.or(before).map_or(0, |t| t.resident / 1024),
                state,
                exe,
            })
        })
        .collect();
    all.sort_by_key(|p| p.pid);
    all
}

/// The names of the programs running for anyone on this computer (none: the system would not say): only names are read.
pub(crate) fn programs() -> Option<Vec<String>> {
    let names: Vec<String> = pids()
        .into_iter()
        .filter_map(|pid| {
            let mut name = [0u8; 256];
            // SAFETY: the buffer and its length are ours.
            let n = unsafe { libc::proc_name(pid as i32, name.as_mut_ptr().cast(), name.len() as u32) };
            let n = usize::try_from(n).ok().filter(|n| *n > 0)?;
            Some(String::from_utf8_lossy(&name[..n.min(name.len())]).into_owned())
        })
        .collect();
    (!names.is_empty()).then_some(names)
}

/// Every process number in use.
fn pids() -> Vec<u32> {
    // SAFETY: the buffer and its length are ours; a null one asks how many there are.
    unsafe {
        let count = libc::proc_listallpids(std::ptr::null_mut(), 0).max(0) as usize;
        let mut list = vec![0i32; count + 256];
        let got = libc::proc_listallpids(list.as_mut_ptr() as *mut libc::c_void, (list.len() * std::mem::size_of::<i32>()) as i32).max(0) as usize;
        list.truncate(got.min(count + 256));
        list.into_iter().filter_map(|pid| u32::try_from(pid).ok()).filter(|pid| *pid > 1).collect()
    }
}

#[derive(Clone, Copy)]
pub struct Task {
    pub resident: u64,
    pub threads: u32,
    pub priority: i32,
    /// The processor time it used, in nanoseconds.
    pub nanoseconds: u64,
    /// How many of its threads run.
    running: i32,
}

#[allow(deprecated)] // the timebase, which libc tells another crate to be taken from
pub fn task(pid: u32) -> Option<Task> {
    // SAFETY: plain queries into structures of ours, their sizes passed.
    unsafe {
        let mut info: libc::proc_taskinfo = std::mem::zeroed();
        let size = std::mem::size_of::<libc::proc_taskinfo>() as i32;
        let got = libc::proc_pidinfo(pid as i32, libc::PROC_PIDTASKINFO, 0, &mut info as *mut _ as *mut libc::c_void, size);
        if got != size {
            return None;
        }
        // Counted in the processor's own ticks (125/3 of a nanosecond on Apple silicon).
        let mut base = libc::mach_timebase_info { numer: 0, denom: 0 };
        let known = libc::mach_timebase_info(&mut base) == 0 && base.denom != 0;
        let ticks = info.pti_total_user as u128 + info.pti_total_system as u128;
        let nanoseconds = if known { ticks * base.numer as u128 / base.denom as u128 } else { ticks };
        Some(Task { resident: info.pti_resident_size, threads: info.pti_threadnum as u32, priority: info.pti_priority, nanoseconds: nanoseconds as u64, running: info.pti_numrunning })
    }
}

/// A process's state, as `ps` names it.
fn state(pid: u32) -> Option<&'static str> {
    // SAFETY: a plain query into a structure of ours, its size passed.
    unsafe {
        let mut info: libc::proc_bsdinfo = std::mem::zeroed();
        let size = std::mem::size_of::<libc::proc_bsdinfo>() as i32;
        let got = libc::proc_pidinfo(pid as i32, libc::PROC_PIDTBSDINFO, 0, &mut info as *mut _ as *mut libc::c_void, size);
        (got == size).then_some(match info.pbi_status {
            1 => "I",
            2 => "R",
            3 => "S",
            4 => "T",
            _ => "Z",
        })
    }
}

/// What process `pid`, born at `birth`, was started with (its arguments, its own name first, and its environment): `None`
/// when it is another process by now, or will not say.
pub fn started_with(pid: u32, birth: (u64, u32)) -> Option<(Vec<String>, Vec<String>)> {
    if born(pid) != Some(birth) {
        return None;
    }
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid as i32];
    let mut bytes = vec![0u8; 1 << 20];
    let mut size = bytes.len();
    // SAFETY: the buffer and its length are ours, and the kernel writes at most that many bytes.
    let failed = unsafe { libc::sysctl(mib.as_mut_ptr(), mib.len() as u32, bytes.as_mut_ptr() as *mut libc::c_void, &mut size, std::ptr::null_mut(), 0) };
    if failed != 0 || born(pid) != Some(birth) {
        return None;
    }
    bytes.truncate(size);
    arguments_and_environment(&bytes)
}

/// Reads `KERN_PROCARGS2`: how many arguments, the executable's path, zeros, the arguments, then the environment, each ended
/// by a zero.
fn arguments_and_environment(bytes: &[u8]) -> Option<(Vec<String>, Vec<String>)> {
    let count = usize::try_from(i32::from_ne_bytes(bytes.get(..4)?.try_into().ok()?)).ok()?;
    let rest = &bytes[4..];
    let path = rest.iter().position(|b| *b == 0)?;
    let rest = &rest[path..];
    let first = rest.iter().position(|b| *b != 0)?;
    let mut words = rest[first..].split(|b| *b == 0).map(|w| String::from_utf8_lossy(w).into_owned());
    let args: Vec<String> = words.by_ref().take(count).collect();
    (args.len() == count).then(|| (args, words.take_while(|w| !w.is_empty()).collect()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What an incident decides a process's session from, on processes of this test's own.
    #[test]
    fn a_process_is_read_whole_with_what_it_was_started_with() {
        let mut child = std::process::Command::new("/bin/sleep").arg("30").env_clear().env("FEXDARWIN_SUPERVISOR_PID", "92600").env("OTHER", "a b").spawn().unwrap();
        let pid = child.id();
        // Its image may not be its own for a moment after the spawn.
        for _ in 0..100 {
            if executable(pid).as_deref() == Some("/bin/sleep") {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let all = processes();
        let one = all.iter().find(|p| p.pid == pid).expect("listed");
        assert_eq!((one.ppid, one.exe.as_str(), one.birth), (std::process::id(), "/bin/sleep", born(pid).unwrap()));
        assert!(one.rss_kb > 0 && one.cpu < 50.0);
        assert!(all.iter().any(|p| p.pid == std::process::id()));
        // (macOS gives a system program's arguments, and its environment only to itself.)
        let (args, _) = started_with(pid, one.birth).unwrap();
        assert_eq!(args[1], "30");
        assert_eq!(started_with(pid, (one.birth.0, one.birth.1 + 1)), None, "another occupant of its number");
        let birth = one.birth;
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!(started_with(pid, birth), None, "gone");
        // As the kernel lays it out: a count, the path, padding, the arguments (one empty), the environment.
        let mut bytes = 3i32.to_ne_bytes().to_vec();
        bytes.extend_from_slice(b"/L/engine/wsd\0\0\0\0wsd\0--dir\0\0A=1\0B=two words\0\0junk");
        let read = arguments_and_environment(&bytes).unwrap();
        assert_eq!(read, (vec!["wsd".into(), "--dir".into(), String::new()], vec!["A=1".into(), "B=two words".into()]));
        assert_eq!(arguments_and_environment(b"\x01\0"), None);
        assert_eq!(arguments_and_environment(&9i32.to_ne_bytes()), None);
    }
}
