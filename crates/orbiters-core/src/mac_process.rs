//! One process of this Mac as macOS tells it, asked without opening it.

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
