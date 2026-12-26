//! How many files a process of ours may have open on a Mac, and a guard for test runs on descriptor 0.

use std::ffi::c_int;

/// As many as the service takes. macOS gives an app it starts 256: a few followed projects, connections and databases come near it,
/// and what is refused then fails wherever it happens to be.
const ENOUGH: libc::rlim_t = 10240;

/// Raises how many files this process may have open to [`ENOUGH`], as far as the hard limit allows; never lowers it.
///
/// Called once, as the service starts: its own processes (window, menus, workers) have it from there. The programs of others it
/// starts have it too, and need nothing put back: the game's engine sets its own at each start (up to 65536), Unity and other apps
/// are opened by the system, with the system's limit, and for a helper program more room changes nothing. Putting it back would
/// mean `pre_exec`, which makes each start a fork of the whole service.
pub fn raise_limit() -> std::io::Result<()> {
    let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: plain calls with this function's own variable.
    unsafe {
        if libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) != 0 {
            return Err(std::io::Error::last_os_error());
        }
        let wanted = ENOUGH.min(limit.rlim_max);
        if limit.rlim_cur >= wanted {
            return Ok(());
        }
        limit.rlim_cur = wanted;
        if libc::setrlimit(libc::RLIMIT_NOFILE, &limit) != 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(())
}

/// Set in our own test runs only: whoever closes descriptor 0 ends the process, with a crash report that names it.
///
/// Not for people: a wrong close is seldom noticed, the end of the service always. While it is set, a program started without
/// a word about its input has none.
pub const GUARD: &str = "ORBITERS_GUARD_DESCRIPTOR_0";

/// Guards descriptor 0 when [`GUARD`] is set. (What a system framework closed by mistake was always 0: `folder_watch`.)
pub fn guard_zero() -> std::io::Result<()> {
    if std::env::var_os(GUARD).is_none() {
        return Ok(());
    }
    type Change = unsafe extern "C" fn(c_int, *const u64, u32, *const u64, u32, *mut c_int) -> c_int;
    /// `GUARD_CLOSE | GUARD_DUP`: the first alone is refused.
    const CLOSE_AND_DUP: u32 = 1 | 2;
    let guard: u64 = 0x4e34_4e30;
    // SAFETY: the system's own function, looked up by name so that the program does not depend on it (it is in no public header), with
    // the arguments of its declaration in xnu's `sys/guarded.h`; the pointers are to this function's own variable or null.
    let done = unsafe {
        let change = libc::dlsym(libc::RTLD_DEFAULT, c"change_fdguard_np".as_ptr());
        if change.is_null() {
            return Err(std::io::ErrorKind::Unsupported.into());
        }
        let change: Change = std::mem::transmute(change);
        // (a guarded descriptor has to be one that a started program does not get)
        libc::fcntl(0, libc::F_SETFD, libc::FD_CLOEXEC) != -1 && change(0, std::ptr::null(), 0, &guard, CLOSE_AND_DUP, std::ptr::null_mut()) == 0
    };
    if done {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

/// Runs the test `name` (its whole path in this crate) again in a process of its own, for what holds for a whole process: true in
/// that process, false in the one that started it, once the test passed there.
#[cfg(test)]
pub(crate) fn alone(name: &str) -> bool {
    const ALONE: &str = "ORBITERS_TEST_ALONE";
    if std::env::var_os(ALONE).is_some() {
        return true;
    }
    let run = std::process::Command::new(std::env::current_exe().unwrap()).args([name, "--exact", "--nocapture"]).env(ALONE, "1").output().unwrap();
    let said = String::from_utf8_lossy(&run.stdout);
    assert!(run.status.success() && said.contains("1 passed"), "{said}{}", String::from_utf8_lossy(&run.stderr));
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limit() -> libc::rlimit {
        let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
        assert_eq!(unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) }, 0);
        limit
    }

    fn set(rlim_cur: libc::rlim_t, rlim_max: libc::rlim_t) {
        assert_eq!(unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &libc::rlimit { rlim_cur, rlim_max }) }, 0);
    }

    #[test]
    fn the_limit_is_raised_as_far_as_allowed_and_never_lowered() {
        if !alone("mac_descriptors::tests::the_limit_is_raised_as_far_as_allowed_and_never_lowered") {
            return;
        }
        let hard = limit().rlim_max;
        set(256, hard);
        raise_limit().unwrap();
        assert_eq!(limit().rlim_cur, ENOUGH.min(hard));
        // A program started from here has it as well.
        let sh = std::process::Command::new("/bin/sh").args(["-c", "ulimit -Sn"]).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&sh.stdout).trim(), ENOUGH.min(hard).to_string());
        if hard > ENOUGH {
            set(ENOUGH + 1, hard);
            raise_limit().unwrap();
            assert_eq!(limit().rlim_cur, ENOUGH + 1, "more than enough stays");
        }
        // The hard limit last: it cannot be raised again.
        set(256, 1024);
        raise_limit().unwrap();
        assert_eq!((limit().rlim_cur, limit().rlim_max), (1024, 1024));
    }

    /// Asked for by hand: each run leaves a crash report of this test program in the person's Library.
    #[test]
    #[ignore]
    fn a_guarded_descriptor_0_ends_who_closes_it() {
        use std::os::unix::process::ExitStatusExt;
        if std::env::var_os(GUARD).is_some() {
            guard_zero().unwrap();
            unsafe { libc::close(0) };
            println!("still here"); // i18n: not shown (a test)
            return;
        }
        let run = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["mac_descriptors::tests::a_guarded_descriptor_0_ends_who_closes_it", "--exact", "--ignored", "--nocapture"])
            .env(GUARD, "1")
            .output()
            .unwrap();
        assert_eq!(run.status.signal(), Some(libc::SIGKILL), "{}", String::from_utf8_lossy(&run.stdout));
    }
}
